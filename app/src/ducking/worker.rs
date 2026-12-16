//! The ducking thread. It owns the audio system and every session it finds,
//! runs the volume ramps in [`STEP`] ticks, and takes commands over a channel,
//! so a restore can cut into a ramp that's still going down. It also pauses
//! and resumes media sessions for pause mode.

use std::collections::VecDeque;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Instant;

use tokio::sync::{oneshot, watch};

use super::ramp::{self, STEP};
use super::restore::{self, LiveMedia, LiveSession, Planned, PlannedResume, Resume, Step};
use super::store::{Row, RowMode};
use super::system::{AudioSession, AudioSystem, MediaSession, Playback, SessionInfo};
use super::{Affected, AffectedKind, DuckState, DuckingStatus};

/// A target session found at the start of a break.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub process_name: String,
    pub pid: u32,
    pub volume: f32,
}

/// What pause mode found at the start of a break.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PauseFound {
    /// Media sessions of the target apps, playing or not.
    pub matched: usize,
    /// The app ids of those playing, which it's holding to pause.
    pub playing: Vec<String>,
}

/// Leftover rows, undone.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Leftovers {
    pub volumes: Vec<Planned>,
    pub resumes: Vec<PlannedResume>,
    /// Why media sessions couldn't be checked, if they couldn't.
    pub media_error: Option<String>,
}

/// How restoring one session went.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Restored { process_name: String },
    /// Someone changed its volume during the break.
    LeftAlone { process_name: String, volume: f32 },
    /// It went away or stopped answering.
    Gone { process_name: String, error: String },
    /// A paused media session, played again.
    Resumed { app_id: String },
    /// A paused media session left as it is (playing again, new track, stopped).
    NotResumed { app_id: String, why: String },
}

pub enum Cmd {
    /// Finds the target sessions and holds them, changing nothing.
    Prepare { targets: Vec<String>, reply: oneshot::Sender<Result<Vec<Found>, String>> },
    /// Finds the target apps' playing media sessions and holds them.
    PreparePause { targets: Vec<String>, reply: oneshot::Sender<Result<PauseFound, String>> },
    /// Pauses the held media sessions.
    Pause,
    /// Lets go of prepared sessions without touching them.
    Release,
    /// Ramps the prepared sessions down.
    Duck { duck_db: f32, ramp_ms: u32 },
    /// Ramps them back up; replies once done.
    Restore { ramp_ms: u32, reply: oneshot::Sender<Vec<Outcome>> },
    /// Puts them back at once (shutdown, panic).
    RestoreNow { reply: mpsc::Sender<Vec<Outcome>> },
    /// Every session with its volume.
    Sessions { reply: oneshot::Sender<Result<Vec<(SessionInfo, f32)>, String>> },
    /// Undoes rows a crash left behind.
    RestoreLeftovers { rows: Vec<Row>, reply: oneshot::Sender<Result<Leftovers, String>> },
}

struct Held<S> {
    session: S,
    original: f32,
    last_set: f32,
    /// Volumes still to set, one per step.
    plan: VecDeque<f32>,
    left_alone: Option<f32>,
    gone: Option<String>,
}

impl<S: AudioSession> Held<S> {
    fn name(&self) -> &str {
        &self.session.info().process_name
    }

    fn settled(&self) -> bool {
        self.left_alone.is_some() || self.gone.is_some()
    }

    fn outcome(&self) -> Outcome {
        let process_name = self.name().to_string();
        match (&self.gone, self.left_alone) {
            (Some(error), _) => Outcome::Gone { process_name, error: error.clone() },
            (None, Some(volume)) => Outcome::LeftAlone { process_name, volume },
            (None, None) => Outcome::Restored { process_name },
        }
    }

    /// Reads the volume and checks it's still what we set. False (and settled)
    /// if the session is gone or someone else moved it.
    fn still_ours(&mut self) -> bool {
        match self.session.volume() {
            Err(err) => self.gone = Some(err.to_string()),
            Ok(current) if ramp::user_changed(current, self.last_set) => {
                tracing::info!(
                    app = self.name(),
                    set = self.last_set,
                    now = current,
                    "volume changed during the break; leaving it"
                );
                self.left_alone = Some(current);
            }
            Ok(_) => return true,
        }
        self.plan.clear();
        false
    }

    fn set(&mut self, volume: f32) {
        match self.session.set_volume(volume) {
            Ok(()) => self.last_set = volume,
            Err(err) => {
                self.gone = Some(err.to_string());
                self.plan.clear();
            }
        }
    }
}

/// A media session pause mode paused, and what it was playing.
struct PausedMedia<M> {
    session: M,
    track: Option<String>,
}

impl<M: MediaSession> PausedMedia<M> {
    /// Plays it again if it's still paused on the same track.
    fn resume(&self) -> Outcome {
        let app_id = self.session.app_id().to_string();
        let why = |why: &str| Outcome::NotResumed { app_id: app_id.clone(), why: why.into() };
        match self.session.playback() {
            Ok(Playback::Paused) if self.session.track() != self.track => why("the track changed"),
            Ok(Playback::Paused) => match self.session.play() {
                Ok(()) => Outcome::Resumed { app_id },
                Err(err) => Outcome::Gone { process_name: app_id, error: err.to_string() },
            },
            Ok(Playback::Playing) => why("already playing"),
            Ok(Playback::Other) => why("stopped"),
            Err(err) => Outcome::Gone { process_name: app_id, error: err.to_string() },
        }
    }
}

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Prepared,
    Ducking,
    Ducked,
    Restoring(Option<oneshot::Sender<Vec<Outcome>>>),
}

struct Worker<A: AudioSystem> {
    system: Result<A, String>,
    held: Vec<Held<A::Session>>,
    /// Media sessions held by pause mode.
    media: Vec<PausedMedia<A::Media>>,
    /// Outcomes of media resumed by a restore whose ramp is still running.
    resumed: Vec<Outcome>,
    phase: Phase,
    status: watch::Sender<DuckingStatus>,
}

/// Starts the ducking thread. `make` runs on it, so it can set up COM there.
pub fn spawn<A, F>(make: F, status: watch::Sender<DuckingStatus>) -> mpsc::Sender<Cmd>
where
    A: AudioSystem,
    F: FnOnce() -> anyhow::Result<A> + Send + 'static,
{
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name(THREAD_NAME.into())
        .spawn(move || {
            let system = make().map_err(|err| {
                tracing::error!(%err, "couldn't open Windows audio sessions; ducking is off");
                err.to_string()
            });
            Worker { system, held: Vec::new(), media: Vec::new(), resumed: Vec::new(), phase: Phase::Idle, status }.run(rx);
        })
        .expect("couldn't start the ducking thread");
    tx
}

pub const THREAD_NAME: &str = "ducking";

impl<A: AudioSystem> Worker<A> {
    fn run(mut self, rx: mpsc::Receiver<Cmd>) {
        let mut next = Instant::now();
        loop {
            let ramping = self.held.iter().any(|h| !h.plan.is_empty());
            let cmd = if ramping {
                match rx.recv_timeout(next.saturating_duration_since(Instant::now())) {
                    Ok(cmd) => Some(cmd),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            } else {
                match rx.recv() {
                    Ok(cmd) => Some(cmd),
                    Err(_) => break,
                }
            };
            match cmd {
                Some(cmd) => {
                    if self.handle(cmd) {
                        next = Instant::now();
                    }
                }
                None => {
                    self.step();
                    next = (next + STEP).max(Instant::now());
                }
            }
        }
        // Everyone hung up (the app is exiting): leave nothing turned down.
        self.restore_now();
    }

    /// Handles a command. True if it started a ramp.
    fn handle(&mut self, cmd: Cmd) -> bool {
        match cmd {
            Cmd::Prepare { targets, reply } => {
                if !matches!(self.phase, Phase::Idle) || !self.media.is_empty() {
                    tracing::warn!("ducking again before the last break was restored");
                    self.restore_now();
                }
                let _ = reply.send(self.prepare(&targets));
                false
            }
            Cmd::PreparePause { targets, reply } => {
                if !matches!(self.phase, Phase::Idle) || !self.media.is_empty() {
                    tracing::warn!("pausing again before the last break was restored");
                    self.restore_now();
                }
                let _ = reply.send(self.prepare_pause(&targets));
                false
            }
            Cmd::Pause => {
                self.media.retain(|m| match m.session.pause() {
                    Ok(()) => true,
                    Err(err) => {
                        tracing::warn!(app = m.session.app_id(), %err, "couldn't pause");
                        false
                    }
                });
                self.publish(DuckState::Ducked, None);
                false
            }
            Cmd::Release => {
                if matches!(self.phase, Phase::Prepared) {
                    self.held.clear();
                    self.phase = Phase::Idle;
                }
                self.media.clear();
                false
            }
            Cmd::Duck { duck_db, ramp_ms } => {
                if !matches!(self.phase, Phase::Prepared) {
                    return false;
                }
                for h in &mut self.held {
                    h.plan = ramp::volumes(h.original, 0.0, duck_db, ramp_ms).into();
                }
                self.phase = Phase::Ducking;
                self.publish(DuckState::Ducking, Some(duck_db));
                true
            }
            Cmd::Restore { ramp_ms, reply } => {
                // Media first: pressing play is instant, the volume ramp isn't.
                self.resumed = self.media.drain(..).map(|m| m.resume()).collect();
                if matches!(self.phase, Phase::Idle | Phase::Prepared) {
                    self.held.clear();
                    let _ = reply.send(self.finish());
                    return false;
                }
                for h in self.held.iter_mut().filter(|h| !h.settled()) {
                    let from = ramp::relative_db(h.last_set, h.original);
                    h.plan = ramp::volumes(h.original, from, 0.0, ramp_ms).into();
                }
                self.phase = Phase::Restoring(Some(reply));
                self.publish(DuckState::Restoring, None);
                // Nothing left to ramp (all settled) finishes straight away.
                self.step();
                true
            }
            Cmd::RestoreNow { reply } => {
                let _ = reply.send(self.restore_now());
                false
            }
            Cmd::Sessions { reply } => {
                let _ = reply.send(self.sessions());
                false
            }
            Cmd::RestoreLeftovers { rows, reply } => {
                let _ = reply.send(self.restore_leftovers(&rows));
                false
            }
        }
    }

    fn prepare(&mut self, targets: &[String]) -> Result<Vec<Found>, String> {
        let system = self.system.as_mut().map_err(|e| e.clone())?;
        let sessions = system.sessions().map_err(|e| e.to_string())?;
        self.held = sessions
            .into_iter()
            .filter(|s| targets.iter().any(|t| t.eq_ignore_ascii_case(&s.info().process_name)))
            .filter_map(|session| {
                let volume = session.volume().ok()?;
                Some(Held { session, original: volume, last_set: volume, plan: VecDeque::new(), left_alone: None, gone: None })
            })
            .collect();
        self.phase = if self.held.is_empty() { Phase::Idle } else { Phase::Prepared };
        Ok(self
            .held
            .iter()
            .map(|h| Found { process_name: h.name().to_string(), pid: h.session.info().pid, volume: h.original })
            .collect())
    }

    fn prepare_pause(&mut self, targets: &[String]) -> Result<PauseFound, String> {
        let system = self.system.as_mut().map_err(|e| e.clone())?;
        let sessions = system.media_sessions().map_err(|e| e.to_string())?;
        for s in &sessions {
            // So other apps' ids can be found and added as targets.
            tracing::debug!(app_id = s.app_id(), playback = ?s.playback().ok(), "media session");
        }
        let mut found = PauseFound::default();
        for session in sessions {
            if !targets.iter().any(|t| t.eq_ignore_ascii_case(session.app_id())) {
                continue;
            }
            found.matched += 1;
            if matches!(session.playback(), Ok(Playback::Playing)) {
                found.playing.push(session.app_id().to_string());
                let track = session.track();
                self.media.push(PausedMedia { session, track });
            }
        }
        Ok(found)
    }

    /// One ramp tick: every session with steps left moves one step, unless
    /// someone else changed it.
    fn step(&mut self) {
        for h in self.held.iter_mut().filter(|h| !h.plan.is_empty()) {
            if h.still_ours()
                && let Some(volume) = h.plan.pop_front()
            {
                h.set(volume);
            }
        }
        if self.held.iter().any(|h| !h.plan.is_empty()) {
            return;
        }
        match std::mem::take(&mut self.phase) {
            Phase::Ducking => {
                self.phase = Phase::Ducked;
                let db = self.status.borrow().affected.first().and_then(|a| a.db);
                self.publish(DuckState::Ducked, db);
            }
            Phase::Restoring(reply) => {
                let outcomes = self.finish();
                if let Some(reply) = reply {
                    let _ = reply.send(outcomes);
                }
            }
            other => self.phase = other,
        }
    }

    /// Puts every held session back at its original volume now, unless
    /// someone changed it.
    fn restore_now(&mut self) -> Vec<Outcome> {
        let resumed: Vec<Outcome> = self.media.drain(..).map(|m| m.resume()).collect();
        self.resumed.extend(resumed);
        for h in self.held.iter_mut().filter(|h| !h.settled()) {
            h.plan.clear();
            if h.still_ours() {
                let original = h.original;
                h.set(original);
            }
        }
        let waiting = std::mem::take(&mut self.phase);
        let outcomes = self.finish();
        if let Phase::Restoring(Some(reply)) = waiting {
            let _ = reply.send(outcomes.clone());
        }
        outcomes
    }

    fn finish(&mut self) -> Vec<Outcome> {
        let mut outcomes = std::mem::take(&mut self.resumed);
        outcomes.extend(self.held.drain(..).map(|h| h.outcome()));
        self.phase = Phase::Idle;
        self.publish(DuckState::Idle, None);
        outcomes
    }

    fn publish(&self, state: DuckState, db: Option<f32>) {
        let mut affected: Vec<Affected> = Vec::new();
        if state != DuckState::Idle {
            for h in &self.held {
                if !affected.iter().any(|a| a.name.eq_ignore_ascii_case(h.name())) {
                    affected.push(Affected { name: h.name().to_string(), kind: AffectedKind::Duck, db });
                }
            }
            for m in &self.media {
                if !affected.iter().any(|a| a.name.eq_ignore_ascii_case(m.session.app_id())) {
                    affected.push(Affected { name: m.session.app_id().to_string(), kind: AffectedKind::Pause, db: None });
                }
            }
        }
        self.status.send_modify(|s| {
            s.state = state;
            s.affected = affected;
        });
    }

    fn sessions(&mut self) -> Result<Vec<(SessionInfo, f32)>, String> {
        let system = self.system.as_mut().map_err(|e| e.clone())?;
        let sessions = system.sessions().map_err(|e| e.to_string())?;
        Ok(sessions
            .iter()
            .filter_map(|s| Some((s.info().clone(), s.volume().ok()?)))
            .collect())
    }

    fn restore_leftovers(&mut self, rows: &[Row]) -> Result<Leftovers, String> {
        let system = self.system.as_mut().map_err(|e| e.clone())?;
        let sessions = system.sessions().map_err(|e| e.to_string())?;
        let mut live = Vec::new();
        let mut handles = Vec::new();
        for s in sessions {
            if let Ok(volume) = s.volume() {
                live.push(LiveSession { process_name: s.info().process_name.clone(), pid: s.info().pid, volume });
                handles.push(s);
            }
        }
        let volumes = restore::plan(rows, &live);
        for p in &volumes {
            if let Step::SetVolume { session, volume } = p.step
                && let Err(err) = handles[session].set_volume(volume)
            {
                tracing::warn!(app = p.process_name, %err, "couldn't restore volume");
            }
        }

        let mut leftovers = Leftovers { volumes, ..Default::default() };
        if rows.iter().any(|r| r.mode == RowMode::Pause) {
            match system.media_sessions() {
                Err(err) => leftovers.media_error = Some(err.to_string()),
                Ok(media) => {
                    let live: Vec<LiveMedia> = media
                        .iter()
                        .map(|m| LiveMedia {
                            app_id: m.app_id().to_string(),
                            paused: matches!(m.playback(), Ok(Playback::Paused)),
                        })
                        .collect();
                    leftovers.resumes = restore::plan_resume(rows, &live);
                    for p in &leftovers.resumes {
                        if let Resume::Play { session } = p.resume
                            && let Err(err) = media[session].play()
                        {
                            tracing::warn!(app = p.app_id, %err, "couldn't resume");
                        }
                    }
                }
            }
        }
        Ok(leftovers)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use super::*;

    /// Sessions whose volumes live in a shared table, so a test can play the
    /// user and move one mid-ramp. Shared through the channel, so `Send`.
    #[derive(Clone, Default)]
    struct Volumes(std::sync::Arc<std::sync::Mutex<Vec<Entry>>>);

    /// A session, its volume, and every volume set on it.
    type Entry = (SessionInfo, f32, Vec<f32>);

    impl Volumes {
        fn add(&self, name: &str, pid: u32, volume: f32) {
            let info = SessionInfo { process_name: name.into(), pid, device: "Speakers".into() };
            self.0.lock().unwrap().push((info, volume, Vec::new()));
        }
        fn get(&self, i: usize) -> f32 {
            self.0.lock().unwrap()[i].1
        }
        fn set(&self, i: usize, v: f32) {
            self.0.lock().unwrap()[i].1 = v;
        }
        fn history(&self, i: usize) -> Vec<f32> {
            self.0.lock().unwrap()[i].2.clone()
        }
    }

    struct FakeSession {
        info: SessionInfo,
        index: usize,
        volumes: Volumes,
        _not_send: Rc<RefCell<()>>,
    }

    impl AudioSession for FakeSession {
        fn info(&self) -> &SessionInfo {
            &self.info
        }
        fn volume(&self) -> anyhow::Result<f32> {
            Ok(self.volumes.get(self.index))
        }
        fn set_volume(&self, volume: f32) -> anyhow::Result<()> {
            let mut all = self.volumes.0.lock().unwrap();
            all[self.index].1 = volume;
            all[self.index].2.push(volume);
            Ok(())
        }
    }

    /// Media sessions: app id, playback, track, and every call made.
    #[derive(Clone, Default)]
    struct Media(std::sync::Arc<std::sync::Mutex<Vec<MediaEntry>>>);

    struct MediaEntry {
        app_id: String,
        playback: Playback,
        track: String,
        calls: Vec<&'static str>,
    }

    impl Media {
        fn add(&self, app_id: &str, playback: Playback) {
            let entry = MediaEntry { app_id: app_id.into(), playback, track: "a".into(), calls: Vec::new() };
            self.0.lock().unwrap().push(entry);
        }
        fn set(&self, i: usize, playback: Playback, track: &str) {
            let mut all = self.0.lock().unwrap();
            all[i].playback = playback;
            all[i].track = track.into();
        }
        fn calls(&self, i: usize) -> Vec<&'static str> {
            self.0.lock().unwrap()[i].calls.clone()
        }
        fn playback(&self, i: usize) -> Playback {
            self.0.lock().unwrap()[i].playback
        }
    }

    struct FakeMedia {
        index: usize,
        app_id: String,
        media: Media,
    }

    impl MediaSession for FakeMedia {
        fn app_id(&self) -> &str {
            &self.app_id
        }
        fn playback(&self) -> anyhow::Result<Playback> {
            Ok(self.media.playback(self.index))
        }
        fn track(&self) -> Option<String> {
            Some(self.media.0.lock().unwrap()[self.index].track.clone())
        }
        fn pause(&self) -> anyhow::Result<()> {
            let mut all = self.media.0.lock().unwrap();
            all[self.index].playback = Playback::Paused;
            all[self.index].calls.push("pause");
            Ok(())
        }
        fn play(&self) -> anyhow::Result<()> {
            let mut all = self.media.0.lock().unwrap();
            all[self.index].playback = Playback::Playing;
            all[self.index].calls.push("play");
            Ok(())
        }
    }

    struct FakeAudio(Volumes, Option<Media>);

    impl AudioSystem for FakeAudio {
        type Session = FakeSession;
        type Media = FakeMedia;

        fn media_sessions(&mut self) -> anyhow::Result<Vec<FakeMedia>> {
            let Some(media) = &self.1 else { anyhow::bail!("no media controls") };
            let all = media.0.lock().unwrap();
            Ok(all
                .iter()
                .enumerate()
                .map(|(index, e)| FakeMedia { index, app_id: e.app_id.clone(), media: media.clone() })
                .collect())
        }
        fn sessions(&mut self) -> anyhow::Result<Vec<FakeSession>> {
            let all = self.0.0.lock().unwrap();
            Ok(all
                .iter()
                .enumerate()
                .map(|(index, (info, _, _))| FakeSession {
                    info: info.clone(),
                    index,
                    volumes: self.0.clone(),
                    _not_send: Rc::default(),
                })
                .collect())
        }
    }

    fn start(volumes: &Volumes) -> (mpsc::Sender<Cmd>, watch::Receiver<DuckingStatus>) {
        start_with(volumes, None)
    }

    fn start_with(volumes: &Volumes, media: Option<&Media>) -> (mpsc::Sender<Cmd>, watch::Receiver<DuckingStatus>) {
        let (status, rx) = watch::channel(DuckingStatus::default());
        let (v, m) = (volumes.clone(), media.cloned());
        (spawn(move || Ok(FakeAudio(v, m)), status), rx)
    }

    fn prepare_pause(tx: &mpsc::Sender<Cmd>, targets: &[&str]) -> Result<PauseFound, String> {
        let (reply, rx) = oneshot::channel();
        let targets = targets.iter().map(|t| t.to_string()).collect();
        tx.send(Cmd::PreparePause { targets, reply }).unwrap();
        rx.blocking_recv().unwrap()
    }

    #[test]
    fn pauses_playing_targets_and_resumes_them() {
        let media = Media::default();
        media.add("Spotify.exe", Playback::Playing);
        media.add("Chrome", Playback::Playing);
        media.add("spotify.exe", Playback::Paused);
        let (tx, status) = start_with(&Volumes::default(), Some(&media));

        let found = prepare_pause(&tx, &["Spotify.exe"]).unwrap();
        assert_eq!(found, PauseFound { matched: 2, playing: vec!["Spotify.exe".into()] });
        tx.send(Cmd::Pause).unwrap();
        wait_for(&status, DuckState::Ducked);
        assert_eq!(status.borrow().affected[0].kind, AffectedKind::Pause);
        assert_eq!(media.calls(0), ["pause"]);
        assert!(media.calls(1).is_empty(), "not a target");
        assert!(media.calls(2).is_empty(), "wasn't playing");

        assert_eq!(restore(&tx, 0), [Outcome::Resumed { app_id: "Spotify.exe".into() }]);
        assert_eq!(media.calls(0), ["pause", "play"]);
        assert_eq!(status.borrow().state, DuckState::Idle);
    }

    #[test]
    fn leaves_media_the_user_played_or_changed() {
        let media = Media::default();
        media.add("Spotify.exe", Playback::Playing);
        media.add("Spotify.exe", Playback::Playing);
        let (tx, status) = start_with(&Volumes::default(), Some(&media));
        prepare_pause(&tx, &["Spotify.exe"]).unwrap();
        tx.send(Cmd::Pause).unwrap();
        wait_for(&status, DuckState::Ducked);

        media.set(0, Playback::Playing, "a");
        media.set(1, Playback::Paused, "b");
        let outcomes = restore(&tx, 0);
        assert!(matches!(&outcomes[0], Outcome::NotResumed { why, .. } if why == "already playing"));
        assert!(matches!(&outcomes[1], Outcome::NotResumed { why, .. } if why == "the track changed"));
        assert_eq!(media.calls(0), ["pause"]);
        assert_eq!(media.calls(1), ["pause"]);
    }

    #[test]
    fn missing_media_controls_are_an_error() {
        let (tx, _status) = start(&Volumes::default());
        assert!(prepare_pause(&tx, &["Spotify.exe"]).is_err());
    }

    #[test]
    fn restores_leftover_pauses() {
        let media = Media::default();
        media.add("Spotify.exe", Playback::Paused);
        let (tx, _status) = start_with(&Volumes::default(), Some(&media));
        let row = Row {
            id: 1,
            mode: RowMode::Pause,
            process_name: "Spotify.exe".into(),
            pid: None,
            smtc_app_id: Some("Spotify.exe".into()),
            original_volume: None,
            set_volume: None,
        };
        let (reply, rx) = oneshot::channel();
        tx.send(Cmd::RestoreLeftovers { rows: vec![row], reply }).unwrap();
        let leftovers = rx.blocking_recv().unwrap().unwrap();
        assert_eq!(leftovers.resumes[0].resume, Resume::Play { session: 0 });
        assert_eq!(media.playback(0), Playback::Playing);
    }

    fn prepare(tx: &mpsc::Sender<Cmd>, targets: &[&str]) -> Vec<Found> {
        let (reply, rx) = oneshot::channel();
        let targets = targets.iter().map(|t| t.to_string()).collect();
        tx.send(Cmd::Prepare { targets, reply }).unwrap();
        rx.blocking_recv().unwrap().unwrap()
    }

    fn restore(tx: &mpsc::Sender<Cmd>, ramp_ms: u32) -> Vec<Outcome> {
        let (reply, rx) = oneshot::channel();
        tx.send(Cmd::Restore { ramp_ms, reply }).unwrap();
        rx.blocking_recv().unwrap()
    }

    fn wait_for(status: &watch::Receiver<DuckingStatus>, state: DuckState) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while status.borrow().state != state {
            assert!(Instant::now() < deadline, "never reached {state:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn ducks_targets_only_and_restores_exactly() {
        let volumes = Volumes::default();
        volumes.add("Spotify.exe", 42, 0.8);
        volumes.add("chrome.exe", 7, 0.6);
        let (tx, status) = start(&volumes);

        let found = prepare(&tx, &["spotify.EXE"]);
        assert_eq!(found, [Found { process_name: "Spotify.exe".into(), pid: 42, volume: 0.8 }]);
        tx.send(Cmd::Duck { duck_db: -20.0, ramp_ms: 100 }).unwrap();
        wait_for(&status, DuckState::Ducked);
        assert!((volumes.get(0) - 0.08).abs() < 1e-6);
        assert_eq!(volumes.get(1), 0.6, "not a target");
        let down = volumes.history(0);
        assert_eq!(down.len(), 5);
        assert!(down.windows(2).all(|w| w[1] < w[0]));
        assert_eq!(status.borrow().affected[0].name, "Spotify.exe");

        let outcomes = restore(&tx, 100);
        assert_eq!(outcomes, [Outcome::Restored { process_name: "Spotify.exe".into() }]);
        assert_eq!(volumes.get(0), 0.8);
        assert_eq!(status.borrow().state, DuckState::Idle);
    }

    #[test]
    fn leaves_a_volume_the_user_changed() {
        let volumes = Volumes::default();
        volumes.add("Spotify.exe", 42, 0.8);
        let (tx, status) = start(&volumes);
        prepare(&tx, &["Spotify.exe"]);
        tx.send(Cmd::Duck { duck_db: -15.0, ramp_ms: 0 }).unwrap();
        wait_for(&status, DuckState::Ducked);

        volumes.set(0, 0.5);
        let outcomes = restore(&tx, 100);
        assert_eq!(outcomes, [Outcome::LeftAlone { process_name: "Spotify.exe".into(), volume: 0.5 }]);
        assert_eq!(volumes.get(0), 0.5);
    }

    #[test]
    fn restore_cuts_into_a_ramp_and_restore_now_skips_the_ramp() {
        let volumes = Volumes::default();
        volumes.add("Spotify.exe", 42, 1.0);
        let (tx, status) = start(&volumes);
        prepare(&tx, &["Spotify.exe"]);
        tx.send(Cmd::Duck { duck_db: -30.0, ramp_ms: 2000 }).unwrap();
        wait_for(&status, DuckState::Ducking);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(restore(&tx, 60), [Outcome::Restored { process_name: "Spotify.exe".into() }]);
        assert_eq!(volumes.get(0), 1.0);

        prepare(&tx, &["Spotify.exe"]);
        tx.send(Cmd::Duck { duck_db: -30.0, ramp_ms: 0 }).unwrap();
        wait_for(&status, DuckState::Ducked);
        let (reply, rx) = mpsc::channel();
        tx.send(Cmd::RestoreNow { reply }).unwrap();
        assert_eq!(rx.recv().unwrap().len(), 1);
        assert_eq!(volumes.get(0), 1.0);
    }

    #[test]
    fn sessions_that_appear_mid_break_are_left_alone() {
        let volumes = Volumes::default();
        volumes.add("Spotify.exe", 42, 0.8);
        let (tx, status) = start(&volumes);
        prepare(&tx, &["Spotify.exe"]);
        tx.send(Cmd::Duck { duck_db: -15.0, ramp_ms: 0 }).unwrap();
        wait_for(&status, DuckState::Ducked);
        volumes.add("Spotify.exe", 43, 0.7);
        restore(&tx, 0);
        assert_eq!(volumes.get(1), 0.7);
        assert!(volumes.history(1).is_empty());
    }

    #[test]
    fn hanging_up_restores() {
        let volumes = Volumes::default();
        volumes.add("Spotify.exe", 42, 0.8);
        let (tx, status) = start(&volumes);
        prepare(&tx, &["Spotify.exe"]);
        tx.send(Cmd::Duck { duck_db: -15.0, ramp_ms: 0 }).unwrap();
        wait_for(&status, DuckState::Ducked);
        drop(tx);
        wait_for(&status, DuckState::Idle);
        assert_eq!(volumes.get(0), 0.8);
    }

    #[test]
    fn restores_leftover_rows() {
        let volumes = Volumes::default();
        volumes.add("Spotify.exe", 42, 0.16);
        let (tx, _status) = start(&volumes);
        let row = Row {
            id: 1,
            mode: RowMode::Duck,
            process_name: "Spotify.exe".into(),
            pid: Some(42),
            smtc_app_id: None,
            original_volume: Some(0.9),
            set_volume: Some(0.16),
        };
        let (reply, rx) = oneshot::channel();
        tx.send(Cmd::RestoreLeftovers { rows: vec![row], reply }).unwrap();
        let leftovers = rx.blocking_recv().unwrap().unwrap();
        assert_eq!(leftovers.volumes[0].step, Step::SetVolume { session: 0, volume: 0.9 });
        assert_eq!(volumes.get(0), 0.9);
    }
}
