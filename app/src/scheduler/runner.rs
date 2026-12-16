//! The scheduler task. One loop owns all the state, so there are no locks:
//! between breaks it sleeps until the next break (or a command); during a
//! break it handles commands as they come (skip, stop, pause...) and turns
//! away new triggers.

use std::path::PathBuf;
use std::time::Duration;

use chrono::{DateTime, Utc};
use rand::SeedableRng;
use rand::rngs::SmallRng;
use tokio::sync::{mpsc, watch};

use super::{BreakStatus, Clock, Command, Library, Phase, Player, Reply, ScheduleStatus, Setup};
use crate::audio::engine::{PlayEnd, PlayRequest};
use crate::audio::gain::playback_gain_db;
use crate::ducking::Ducker;
use crate::plays::{NewPlay, Outcome, Trigger};
use crate::scheduler::bag::ShuffleBag;
use crate::scheduler::hours;
use crate::scheduler::settings::ScheduleSettings;

/// Extra wait after the duck ramp, before the first ad.
const AFTER_RAMP: Duration = Duration::from_millis(250);
/// The longest the idle loop sleeps before looking at the clock again, so a
/// wall-clock jump (sleep, hibernation, a time change) is noticed promptly.
const MAX_SLEEP: Duration = Duration::from_secs(30);
const BUSY: &str = "A break is already playing. Stop it or wait for it to finish.";

enum Pause {
    UntilResumed,
    Until(DateTime<Utc>),
}

/// Why a wait during a break ended early.
enum Interrupt {
    Skip,
    Stop,
    Shutdown(Reply<()>),
}

pub(super) struct Runner<P, D, C, L> {
    library: L,
    ads_dir: PathBuf,
    player: P,
    ducker: D,
    clock: C,
    settings: ScheduleSettings,
    bag: ShuffleBag,
    rng: SmallRng,
    /// The timer counts one interval from here: the end of the last break, or
    /// when it became able to play breaks.
    anchor: DateTime<Utc>,
    /// Whether the timer could play breaks at the last look (enabled, ads, not paused).
    eligible: bool,
    pause: Option<Pause>,
    phase: Phase,
    current_break: Option<BreakStatus>,
    rx: mpsc::UnboundedReceiver<Command>,
    status_tx: watch::Sender<ScheduleStatus>,
}

impl<P: Player, D: Ducker, C: Clock, L: Library> Runner<P, D, C, L> {
    pub(super) fn new(
        setup: Setup<P, D, C, L>,
        rx: mpsc::UnboundedReceiver<Command>,
        status_tx: watch::Sender<ScheduleStatus>,
    ) -> Self {
        let anchor = setup.clock.now();
        let mut runner = Self {
            library: setup.library,
            ads_dir: setup.ads_dir,
            player: setup.player,
            ducker: setup.ducker,
            clock: setup.clock,
            settings: setup.settings,
            bag: ShuffleBag::new(setup.enabled_ads),
            rng: SmallRng::from_rng(&mut rand::rng()),
            anchor,
            eligible: false,
            pause: None,
            phase: Phase::Idle,
            current_break: None,
            rx,
            status_tx,
        };
        runner.eligible = runner.timer_eligible();
        runner
    }

    pub(super) async fn run(mut self) {
        self.publish();
        loop {
            let sleep = self.idle_sleep();
            tokio::select! {
                command = self.rx.recv() => {
                    let Some(command) = command else { break };
                    if let Some(reply) = self.handle_idle(command).await {
                        let _ = reply.send(());
                        break;
                    }
                }
                _ = tokio::time::sleep(sleep) => {
                    if let Some(reply) = self.on_wake().await {
                        let _ = reply.send(());
                        break;
                    }
                }
            }
            self.publish();
        }
        tracing::info!("scheduler stopped");
    }

    // ---- The timer -------------------------------------------------------

    fn interval(&self) -> chrono::Duration {
        chrono::Duration::minutes(i64::from(self.settings.interval_minutes))
    }

    fn timer_eligible(&self) -> bool {
        self.settings.enabled && !self.bag.is_empty() && self.pause.is_none()
    }

    /// When the timer becomes able to play breaks again (enabled, an ad
    /// added, resumed), the count starts now if a break would already be due,
    /// rather than playing one at once.
    fn refresh_eligibility(&mut self) {
        let eligible = self.timer_eligible();
        if eligible && !self.eligible {
            let now = self.clock.now();
            if self.anchor + self.interval() < now {
                self.anchor = now;
            }
        }
        self.eligible = eligible;
    }

    /// The next timer break, and why there isn't one soon.
    fn timer(&self) -> (Option<DateTime<Utc>>, Option<String>) {
        if !self.settings.enabled {
            return (None, Some("Disabled".into()));
        }
        if self.bag.is_empty() {
            return (None, Some("No enabled ads".into()));
        }
        match &self.pause {
            Some(Pause::UntilResumed) => return (None, Some("Paused".into())),
            Some(Pause::Until(until)) => {
                let local = until.with_timezone(&self.clock.tz());
                return (None, Some(format!("Paused until {}", local.naive_local().format("%H:%M"))));
            }
            None => {}
        }
        let tz = self.clock.tz();
        let hours = &self.settings.active_hours;
        let next = hours::next_break_at(&tz, hours, self.anchor, self.interval());
        let outside = !hours::is_active(&tz, hours, self.clock.now());
        (next, (outside || next.is_none()).then(|| "Outside active hours".into()))
    }

    fn idle_sleep(&self) -> Duration {
        let now = self.clock.now();
        let pause_end = match self.pause {
            Some(Pause::Until(t)) => Some(t),
            _ => None,
        };
        let wake = [self.timer().0, pause_end].into_iter().flatten().min();
        wake.map_or(MAX_SLEEP, |w| (w - now).to_std().unwrap_or(Duration::ZERO).min(MAX_SLEEP))
    }

    async fn on_wake(&mut self) -> Option<Reply<()>> {
        let now = self.clock.now();
        if let Some(Pause::Until(until)) = self.pause
            && now >= until
        {
            tracing::info!("schedule resumed");
            self.pause = None;
            self.refresh_eligibility();
        }
        if let (Some(due), _) = self.timer()
            && due <= now
        {
            return self.run_break(Trigger::Schedule, None).await;
        }
        None
    }

    // ---- Commands --------------------------------------------------------

    /// Handles a command between breaks. Returns the reply to send if it was
    /// a shutdown.
    async fn handle_idle(&mut self, command: Command) -> Option<Reply<()>> {
        match command {
            Command::PlayBreak(reply) => {
                if self.bag.is_empty() {
                    let _ = reply.send(Err("There are no enabled ads to play.".into()));
                    return None;
                }
                let _ = reply.send(Ok(()));
                return self.run_break(Trigger::ManualBreak, None).await;
            }
            Command::PlayAd(id, reply) => match self.library.ad(id).await {
                Ok(Some(_)) => {
                    let _ = reply.send(Ok(()));
                    return self.run_break(Trigger::ManualAd, Some(id)).await;
                }
                Ok(None) => {
                    let _ = reply.send(Err("That ad no longer exists.".into()));
                }
                Err(error) => {
                    let _ = reply.send(Err(error));
                }
            },
            Command::Skip(reply) | Command::Stop(reply) => {
                let _ = reply.send(Err("No break is playing.".into()));
            }
            Command::Shutdown(reply) => return Some(reply),
            other => self.handle_anytime(other).await,
        }
        None
    }

    /// Commands that mean the same during a break and between breaks.
    async fn handle_anytime(&mut self, command: Command) {
        match command {
            Command::Pause(minutes) => {
                self.pause = Some(match minutes {
                    Some(m) => Pause::Until(self.clock.now() + chrono::Duration::minutes(i64::from(m))),
                    None => Pause::UntilResumed,
                });
                tracing::info!(minutes, "schedule paused");
            }
            Command::Resume => {
                if self.pause.take().is_some() {
                    tracing::info!("schedule resumed");
                }
            }
            Command::Settings(settings) => self.settings = *settings,
            Command::AdsChanged => match self.library.enabled_ads().await {
                Ok(ids) => self.bag.set_enabled(ids, &mut self.rng),
                Err(error) => tracing::error!(error, "couldn't reload enabled ads"),
            },
            // Handled by the caller.
            Command::PlayBreak(_) | Command::PlayAd(..) | Command::Skip(_) | Command::Stop(_) | Command::Shutdown(_) => {}
        }
        self.refresh_eligibility();
    }

    /// Handles a command during a break: triggers are turned away; skip, stop
    /// and shutdown end the current wait.
    async fn handle_busy(&mut self, command: Command) -> Option<Interrupt> {
        match command {
            Command::PlayBreak(reply) | Command::PlayAd(_, reply) => {
                let _ = reply.send(Err(BUSY.into()));
            }
            Command::Skip(reply) => {
                let _ = reply.send(Ok(()));
                return Some(Interrupt::Skip);
            }
            Command::Stop(reply) => {
                let _ = reply.send(Ok(()));
                return Some(Interrupt::Stop);
            }
            Command::Shutdown(reply) => return Some(Interrupt::Shutdown(reply)),
            other => {
                self.handle_anytime(other).await;
                self.publish();
            }
        }
        None
    }

    /// Waits, handling commands, until `duration` passes or one interrupts.
    async fn wait(&mut self, duration: Duration) -> Option<Interrupt> {
        let deadline = tokio::time::Instant::now() + duration;
        loop {
            tokio::select! {
                _ = tokio::time::sleep_until(deadline) => return None,
                command = self.rx.recv() => match command {
                    Some(command) => if let Some(interrupt) = self.handle_busy(command).await { return Some(interrupt) },
                    None => return Some(Interrupt::Stop),
                },
            }
        }
    }

    // ---- A break ---------------------------------------------------------

    /// Plays a break: `only` for "Play this ad", otherwise drawn from the bag.
    /// Returns the shutdown reply if a shutdown arrived during it.
    async fn run_break(&mut self, trigger: Trigger, only: Option<i64>) -> Option<Reply<()>> {
        let ids: Vec<i64> = match only {
            Some(id) => vec![id],
            None => {
                let count = usize::from(self.settings.ads_per_break).min(self.bag.len());
                (0..count).filter_map(|_| self.bag.draw(&mut self.rng)).collect()
            }
        };
        if ids.is_empty() {
            return None;
        }
        tracing::info!(?trigger, ads = ids.len(), "break starting");

        // The saved output device may be back.
        self.player.check_device().await;
        self.current_break = Some(BreakStatus {
            trigger,
            ad_count: ids.len(),
            ad_index: 0,
            ad_id: None,
            ad_title: None,
        });
        self.set_phase(Phase::PreBreak);
        self.ducker.duck().await;

        let mut shutdown = None;
        let mut stopped = false;
        match self.wait(self.ducker.ramp() + AFTER_RAMP).await {
            Some(Interrupt::Stop) => stopped = true,
            Some(Interrupt::Shutdown(reply)) => (stopped, shutdown) = (true, Some(reply)),
            Some(Interrupt::Skip) | None => {}
        }

        for (i, id) in ids.iter().copied().enumerate() {
            if stopped {
                break;
            }
            if i > 0 {
                if let Some(b) = &mut self.current_break {
                    b.ad_index = i + 1;
                    b.ad_id = None;
                    b.ad_title = None;
                }
                self.set_phase(Phase::Gap);
                match self.wait(Duration::from_millis(u64::from(self.settings.gap_ms))).await {
                    Some(Interrupt::Stop) => stopped = true,
                    Some(Interrupt::Shutdown(reply)) => (stopped, shutdown) = (true, Some(reply)),
                    Some(Interrupt::Skip) | None => {}
                }
                if stopped {
                    break;
                }
            }
            match self.play_one(id, i, trigger).await {
                Some(Interrupt::Stop) => stopped = true,
                Some(Interrupt::Shutdown(reply)) => (stopped, shutdown) = (true, Some(reply)),
                Some(Interrupt::Skip) | None => {}
            }
        }

        self.set_phase(Phase::PostBreak);
        self.ducker.restore().await;
        self.anchor = self.clock.now();
        self.current_break = None;
        self.set_phase(Phase::Idle);
        tracing::info!(stopped, "break ended");
        shutdown
    }

    /// Plays one ad and logs it. Returns what interrupted it, if anything.
    async fn play_one(&mut self, id: i64, index: usize, trigger: Trigger) -> Option<Interrupt> {
        let started_at = self.clock.now();
        let ad = match self.library.ad(id).await {
            Ok(Some(ad)) => ad,
            Ok(None) => {
                self.log(id, "(removed ad)", started_at, Outcome::Failed, trigger, Some("The ad was removed.")).await;
                return None;
            }
            Err(error) => {
                self.log(id, "(unknown ad)", started_at, Outcome::Failed, trigger, Some(&error)).await;
                return None;
            }
        };
        let trim = self.library.ad_trim_db().await;

        if let Some(b) = &mut self.current_break {
            b.ad_index = index + 1;
            b.ad_id = Some(ad.id);
            b.ad_title = Some(ad.title.clone());
        }
        self.set_phase(Phase::Playing);

        let request = PlayRequest {
            ad_id: ad.id,
            path: ad.path(&self.ads_dir),
            gain_db: playback_gain_db(ad.gain_db, trim, ad.true_peak_dbtp),
            duration_ms: u64::try_from(ad.duration_ms).unwrap_or(0),
        };
        let mut ended = match self.player.play(request).await {
            Ok(ended) => ended,
            Err(error) => {
                self.log(ad.id, &ad.title, started_at, Outcome::Failed, trigger, Some(&error)).await;
                return None;
            }
        };

        let mut interrupt = None;
        let end = loop {
            tokio::select! {
                end = &mut ended => break end.unwrap_or(PlayEnd::Failed("The audio engine stopped.".into())),
                command = self.rx.recv(), if interrupt.is_none() => {
                    let next = match command {
                        Some(command) => self.handle_busy(command).await,
                        None => Some(Interrupt::Stop),
                    };
                    if next.is_some() {
                        // The engine reports the end once it has stopped.
                        self.player.stop();
                        interrupt = next;
                    }
                }
            }
        };

        let (outcome, error) = match (&interrupt, end) {
            (Some(Interrupt::Skip), _) => (Outcome::Skipped, None),
            (Some(Interrupt::Stop | Interrupt::Shutdown(_)), _) => (Outcome::Stopped, None),
            (None, PlayEnd::Completed) => (Outcome::Completed, None),
            (None, PlayEnd::Stopped) => (Outcome::Stopped, None),
            (None, PlayEnd::Failed(error)) => (Outcome::Failed, Some(error)),
        };
        self.log(ad.id, &ad.title, started_at, outcome, trigger, error.as_deref()).await;
        interrupt
    }

    async fn log(
        &self,
        ad_id: i64,
        title: &str,
        started_at: DateTime<Utc>,
        outcome: Outcome,
        trigger: Trigger,
        error: Option<&str>,
    ) {
        let play = NewPlay {
            ad_id: Some(ad_id),
            ad_title: title.to_string(),
            started_at,
            ended_at: self.clock.now(),
            outcome,
            trigger,
            error: error.map(str::to_string),
        };
        self.library.record_play(play).await;
    }

    fn set_phase(&mut self, phase: Phase) {
        self.phase = phase;
        self.publish();
    }

    fn publish(&self) {
        let (next_break_at, reason) = self.timer();
        let status = ScheduleStatus {
            phase: self.phase,
            current_break: self.current_break.clone(),
            next_break_at,
            reason,
            paused: self.pause.is_some(),
            paused_until: match self.pause {
                Some(Pause::Until(t)) => Some(t),
                _ => None,
            },
            enabled_ads: self.bag.len(),
        };
        self.status_tx.send_if_modified(|current| {
            let changed = *current != status;
            *current = status;
            changed
        });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use chrono::TimeZone;

    use tokio::sync::oneshot;

    use super::*;
    use crate::ads::Ad;
    use crate::scheduler::Scheduler;

    /// The ad library and play log, in memory.
    #[derive(Clone, Default)]
    struct FakeLibrary {
        ads: Arc<Mutex<Vec<Ad>>>,
        plays: Arc<Mutex<Vec<NewPlay>>>,
    }

    impl Library for FakeLibrary {
        async fn ad(&self, id: i64) -> Result<Option<Ad>, String> {
            Ok(self.ads.lock().unwrap().iter().find(|a| a.id == id).cloned())
        }
        async fn enabled_ads(&self) -> Result<Vec<i64>, String> {
            Ok(self.ads.lock().unwrap().iter().filter(|a| a.enabled).map(|a| a.id).collect())
        }
        async fn ad_trim_db(&self) -> f64 {
            0.0
        }
        async fn record_play(&self, play: NewPlay) {
            self.plays.lock().unwrap().push(play);
        }
    }

    /// Wall time that moves with tokio's (paused, auto-advancing) clock.
    struct FakeClock {
        base: DateTime<Utc>,
        start: tokio::time::Instant,
    }

    impl Clock for FakeClock {
        type Tz = Utc;
        fn now(&self) -> DateTime<Utc> {
            self.base + chrono::Duration::from_std(self.start.elapsed()).unwrap()
        }
        fn tz(&self) -> Utc {
            Utc
        }
    }

    /// The play in progress: its number, and how to end it.
    type Current = Arc<Mutex<Option<(u64, oneshot::Sender<PlayEnd>)>>>;

    /// Every ad "plays" for 30 s.
    #[derive(Clone, Default)]
    struct FakePlayer {
        played: Arc<Mutex<Vec<i64>>>,
        current: Current,
        plays: Arc<Mutex<u64>>,
    }

    const AD_LENGTH: Duration = Duration::from_secs(30);

    impl Player for FakePlayer {
        async fn play(&self, request: PlayRequest) -> Result<oneshot::Receiver<PlayEnd>, String> {
            self.played.lock().unwrap().push(request.ad_id);
            let (tx, rx) = oneshot::channel();
            let n = {
                let mut plays = self.plays.lock().unwrap();
                *plays += 1;
                *plays
            };
            *self.current.lock().unwrap() = Some((n, tx));
            let current = self.current.clone();
            tokio::spawn(async move {
                tokio::time::sleep(AD_LENGTH).await;
                let mut current = current.lock().unwrap();
                if current.as_ref().is_some_and(|(m, _)| *m == n) {
                    let (_, tx) = current.take().unwrap();
                    let _ = tx.send(PlayEnd::Completed);
                }
            });
            Ok(rx)
        }

        fn stop(&self) {
            if let Some((_, tx)) = self.current.lock().unwrap().take() {
                let _ = tx.send(PlayEnd::Stopped);
            }
        }

        async fn check_device(&self) {}
    }

    #[derive(Clone, Default)]
    struct FakeDucker(Arc<Mutex<Vec<&'static str>>>);

    impl Ducker for FakeDucker {
        async fn duck(&self) {
            self.0.lock().unwrap().push("duck");
        }
        async fn restore(&self) {
            self.0.lock().unwrap().push("restore");
        }
        fn ramp(&self) -> Duration {
            Duration::from_millis(500)
        }
    }

    struct Harness {
        library: FakeLibrary,
        scheduler: Scheduler,
        player: FakePlayer,
        ducker: FakeDucker,
        ads: Vec<i64>,
    }

    fn base() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 6, 1, 12, 0, 0).unwrap()
    }

    async fn harness(settings: ScheduleSettings, ad_count: usize) -> Harness {
        let library = FakeLibrary::default();
        let ads: Vec<i64> = (1..=ad_count as i64).collect();
        *library.ads.lock().unwrap() = ads
            .iter()
            .map(|&id| Ad {
                id,
                title: format!("Ad {id}"),
                original_filename: format!("ad{id}.wav"),
                stored_name: format!("ad{id}.wav"),
                duration_ms: 30_000,
                loudness_lufs: -16.0,
                true_peak_dbtp: -3.0,
                gain_db: 0.0,
                enabled: true,
                created_at: String::new(),
            })
            .collect();
        let player = FakePlayer::default();
        let ducker = FakeDucker::default();
        let (scheduler, task) = Scheduler::new(Setup {
            library: library.clone(),
            ads_dir: "ads".into(),
            player: player.clone(),
            ducker: ducker.clone(),
            clock: FakeClock { base: base(), start: tokio::time::Instant::now() },
            settings,
            enabled_ads: ads.clone(),
        });
        tokio::spawn(task);
        Harness { library, scheduler, player, ducker, ads }
    }

    impl Harness {
        async fn wait_for(&self, what: &str, f: impl Fn(&ScheduleStatus) -> bool) -> ScheduleStatus {
            let mut status = self.scheduler.status();
            tokio::time::timeout(Duration::from_secs(3600), status.wait_for(|s| f(s)))
                .await
                .unwrap_or_else(|_| panic!("timed out waiting for {what}"))
                .unwrap()
                .clone()
        }

        async fn plays(&self) -> Vec<NewPlay> {
            self.library.plays.lock().unwrap().clone()
        }

        fn ducks(&self) -> Vec<&'static str> {
            self.ducker.0.lock().unwrap().clone()
        }
    }

    fn timer(interval: u32, per_break: u8) -> ScheduleSettings {
        ScheduleSettings { enabled: true, interval_minutes: interval, ads_per_break: per_break, ..Default::default() }
    }

    #[tokio::test(start_paused = true)]
    async fn a_timer_break_plays_distinct_ads_and_logs_them() {
        let h = harness(timer(1, 2), 3).await;
        let first = h.wait_for("a countdown", |s| s.next_break_at.is_some()).await;
        assert_eq!(first.next_break_at, Some(base() + chrono::Duration::minutes(1)));
        assert_eq!(first.reason, None);

        h.wait_for("the break", |s| s.phase == Phase::Playing).await;
        let after = h.wait_for("the break to end", |s| s.phase == Phase::Idle).await;

        let plays = h.plays().await;
        assert_eq!(plays.len(), 2);
        assert_ne!(plays[0].ad_id, plays[1].ad_id, "no repeat within a break");
        assert!(plays.iter().all(|p| p.outcome == Outcome::Completed && p.trigger == Trigger::Schedule));
        // Starts at 1 min + 0.5 s ramp + 0.25 s; the second after 30 s + 1.5 s gap.
        assert_eq!(plays[0].started_at, base() + chrono::Duration::milliseconds(60_750));
        assert_eq!(plays[1].started_at, base() + chrono::Duration::milliseconds(60_750 + 30_000 + 1_500));
        assert_eq!(h.ducks(), ["duck", "restore"]);
        // The next one is an interval after this one ended.
        let ended = plays[1].ended_at;
        assert_eq!(after.next_break_at, Some(ended + chrono::Duration::minutes(1)));

        // Over the next breaks, no ad plays twice in a row.
        for _ in 0..4 {
            h.wait_for("a break", |s| s.phase == Phase::Playing).await;
            h.wait_for("its end", |s| s.phase == Phase::Idle).await;
        }
        let ids: Vec<Option<i64>> = h.plays().await.iter().map(|p| p.ad_id).collect();
        assert_eq!(ids.len(), 10);
        assert!(ids.windows(2).all(|w| w[0] != w[1]), "{ids:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn skip_moves_on_and_stop_ends_the_break_but_restores() {
        let h = harness(ScheduleSettings { ads_per_break: 3, ..Default::default() }, 3).await;
        assert_eq!(h.scheduler.skip().await, Err("No break is playing.".into()));

        h.scheduler.play_break().await.unwrap();
        h.wait_for("the first ad", |s| s.current_break.as_ref().is_some_and(|b| b.ad_index == 1 && b.ad_id.is_some())).await;
        tokio::time::sleep(Duration::from_secs(5)).await;
        h.scheduler.skip().await.unwrap();
        h.wait_for("the second ad", |s| s.phase == Phase::Playing && s.current_break.as_ref().unwrap().ad_index == 2).await;
        h.scheduler.stop().await.unwrap();
        h.wait_for("the end", |s| s.phase == Phase::Idle).await;

        let plays = h.plays().await;
        assert_eq!(plays.iter().map(|p| p.outcome).collect::<Vec<_>>(), [Outcome::Skipped, Outcome::Stopped]);
        assert!(plays.iter().all(|p| p.trigger == Trigger::ManualBreak));
        assert_eq!(plays[0].ended_at - plays[0].started_at, chrono::Duration::seconds(5));
        assert_eq!(h.ducks(), ["duck", "restore"], "stop still restores");
        assert_eq!(h.player.played.lock().unwrap().len(), 2, "the third never played");
    }

    #[tokio::test(start_paused = true)]
    async fn manual_triggers_are_turned_away_while_busy() {
        let h = harness(ScheduleSettings::default(), 2).await;
        h.scheduler.play_ad(h.ads[1]).await.unwrap();
        h.wait_for("the ad", |s| s.phase == Phase::Playing).await;
        assert_eq!(h.scheduler.play_break().await, Err(BUSY.into()));
        assert_eq!(h.scheduler.play_ad(h.ads[0]).await, Err(BUSY.into()));
        h.wait_for("the end", |s| s.phase == Phase::Idle).await;

        let plays = h.plays().await;
        assert_eq!(plays.len(), 1);
        assert_eq!(plays[0].ad_id, Some(h.ads[1]));
        assert_eq!(plays[0].trigger, Trigger::ManualAd);
        assert_eq!(h.scheduler.play_ad(9999).await, Err("That ad no longer exists.".into()));
    }

    #[tokio::test(start_paused = true)]
    async fn pause_holds_the_timer_and_resumes_on_its_own() {
        let h = harness(timer(1, 1), 2).await;
        h.wait_for("a countdown", |s| s.next_break_at.is_some()).await;
        h.scheduler.pause(Some(5));
        let paused = h.wait_for("the pause", |s| s.paused).await;
        assert_eq!(paused.next_break_at, None);
        assert_eq!(paused.reason.as_deref(), Some("Paused until 12:05"));
        assert_eq!(paused.paused_until, Some(base() + chrono::Duration::minutes(5)));

        // Manual breaks still play while paused.
        h.scheduler.play_break().await.unwrap();
        h.wait_for("the manual break", |s| s.phase == Phase::Playing).await;
        h.wait_for("its end", |s| s.phase == Phase::Idle).await;

        let resumed = h.wait_for("the resume", |s| !s.paused).await;
        // The manual break ended at 12:00:30.75, so the next timer break would
        // have been 12:01:30.75; that passed during the pause, so the count
        // starts again at the resume (12:05).
        assert_eq!(resumed.next_break_at, Some(base() + chrono::Duration::minutes(6)));
        assert_eq!(resumed.reason, None);
        assert_eq!(h.plays().await.len(), 1, "no timer break during the pause");

        h.scheduler.pause(None);
        assert_eq!(h.wait_for("an open-ended pause", |s| s.paused).await.reason.as_deref(), Some("Paused"));
        h.scheduler.resume();
        h.wait_for("the resume", |s| !s.paused).await;
    }

    #[tokio::test(start_paused = true)]
    async fn reasons_when_there_is_no_timer_break() {
        let h = harness(ScheduleSettings::default(), 0).await;
        assert_eq!(h.wait_for("status", |s| s.reason.is_some()).await.reason.as_deref(), Some("Disabled"));
        h.scheduler.set_settings(timer(15, 1));
        assert_eq!(h.wait_for("no ads", |s| s.reason.as_deref() != Some("Disabled")).await.reason.as_deref(), Some("No enabled ads"));
        assert_eq!(h.scheduler.play_break().await, Err("There are no enabled ads to play.".into()));
    }
}
