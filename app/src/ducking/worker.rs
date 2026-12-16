//! The ducking thread. It owns the audio system and every session it finds,
//! runs the volume ramps in [`STEP`] ticks, and takes commands over a channel,
//! so a restore can cut into a ramp that's still going down.

use std::collections::VecDeque;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Instant;

use tokio::sync::{oneshot, watch};

use super::ramp::{self, STEP};
use super::restore::{self, LiveSession, Planned, Step};
use super::store::Row;
use super::system::{AudioSession, AudioSystem, SessionInfo};
use super::{Affected, AffectedKind, DuckState, DuckingStatus};

/// A target session found at the start of a break.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub process_name: String,
    pub pid: u32,
    pub volume: f32,
}

/// How restoring one session went.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Restored { process_name: String },
    /// Someone changed its volume during the break.
    LeftAlone { process_name: String, volume: f32 },
    /// It went away or stopped answering.
    Gone { process_name: String, error: String },
}

pub enum Cmd {
    /// Finds the target sessions and holds them, changing nothing.
    Prepare { targets: Vec<String>, reply: oneshot::Sender<Result<Vec<Found>, String>> },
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
    RestoreLeftovers { rows: Vec<Row>, reply: oneshot::Sender<Result<Vec<Planned>, String>> },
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
            Worker { system, held: Vec::new(), phase: Phase::Idle, status }.run(rx);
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
                if !matches!(self.phase, Phase::Idle) {
                    tracing::warn!("ducking again before the last break was restored");
                    self.restore_now();
                }
                let _ = reply.send(self.prepare(&targets));
                false
            }
            Cmd::Release => {
                if matches!(self.phase, Phase::Prepared) {
                    self.held.clear();
                    self.phase = Phase::Idle;
                }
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
                if matches!(self.phase, Phase::Idle | Phase::Prepared) {
                    self.held.clear();
                    self.phase = Phase::Idle;
                    let _ = reply.send(Vec::new());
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
        for h in self.held.iter_mut().filter(|h| !h.settled()) {
            h.plan.clear();
            if h.still_ours() {
                let original = h.original;
                h.set(original);
            }
        }
        let outcomes = self.finish();
        if let Phase::Restoring(Some(reply)) = std::mem::take(&mut self.phase) {
            let _ = reply.send(outcomes.clone());
        }
        outcomes
    }

    fn finish(&mut self) -> Vec<Outcome> {
        let outcomes = self.held.drain(..).map(|h| h.outcome()).collect();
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

    fn restore_leftovers(&mut self, rows: &[Row]) -> Result<Vec<Planned>, String> {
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
        let planned = restore::plan(rows, &live);
        for p in &planned {
            if let Step::SetVolume { session, volume } = p.step
                && let Err(err) = handles[session].set_volume(volume)
            {
                tracing::warn!(app = p.process_name, %err, "couldn't restore volume");
            }
        }
        Ok(planned)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    use super::*;
    use crate::ducking::store::RowMode;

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

    struct FakeAudio(Volumes);

    impl AudioSystem for FakeAudio {
        type Session = FakeSession;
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
        let (status, rx) = watch::channel(DuckingStatus::default());
        let v = volumes.clone();
        (spawn(move || Ok(FakeAudio(v)), status), rx)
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
        let planned = rx.blocking_recv().unwrap().unwrap();
        assert_eq!(planned[0].step, Step::SetVolume { session: 0, volume: 0.9 });
        assert_eq!(volumes.get(0), 0.9);
    }
}
