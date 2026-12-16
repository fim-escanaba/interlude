//! Plays ad breaks: on a timer within active hours, or on demand.
//!
//! [`Scheduler`] is a handle; the work happens in one task (`runner`), which
//! owns the shuffle bag and runs each break as a small state machine:
//! `Idle → PreBreak (duck, wait ramp + 250 ms) → Playing → Gap → … →
//! PostBreak (restore) → Idle`. The handle sends it commands, and a `watch`
//! carries its [`ScheduleStatus`] back out.

pub mod bag;
pub mod hours;
mod runner;
pub mod settings;

use std::future::Future;
use std::path::PathBuf;

use chrono::{DateTime, Local, TimeZone, Utc};
use serde::Serialize;
use sqlx::SqlitePool;
use tokio::sync::{mpsc, oneshot, watch};

use crate::ads::{self, Ad};
use crate::audio::engine::{Engine, PlayEnd, PlayRequest};
use crate::audio::settings::AudioSettings;
use crate::ducking::Ducker;
use crate::plays::{self, NewPlay, Trigger};
use crate::scheduler::settings::ScheduleSettings;
use crate::storage::settings as stored;

/// Wall-clock time and the local time zone. Tests use a fake.
pub trait Clock: Send + Sync + 'static {
    type Tz: TimeZone + Send + Sync;
    fn now(&self) -> DateTime<Utc>;
    fn tz(&self) -> Self::Tz;
}

pub struct SystemClock;

impl Clock for SystemClock {
    type Tz = Local;

    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }

    fn tz(&self) -> Local {
        Local
    }
}

/// What plays the ads: the audio engine, or a fake in tests.
pub trait Player: Send + Sync + 'static {
    fn play(&self, request: PlayRequest) -> impl Future<Output = Result<oneshot::Receiver<PlayEnd>, String>> + Send;
    fn stop(&self);
    fn check_device(&self) -> impl Future<Output = ()> + Send;
}

impl Player for Engine {
    fn play(&self, request: PlayRequest) -> impl Future<Output = Result<oneshot::Receiver<PlayEnd>, String>> + Send {
        Engine::play(self, request)
    }

    fn stop(&self) {
        Engine::stop(self)
    }

    fn check_device(&self) -> impl Future<Output = ()> + Send {
        Engine::check_device(self)
    }
}

/// The ad library and play log as the scheduler sees them: the database, or a
/// fake in tests (a paused test clock and SQLite's worker threads don't mix).
pub trait Library: Send + Sync + 'static {
    fn ad(&self, id: i64) -> impl Future<Output = Result<Option<Ad>, String>> + Send;
    fn enabled_ads(&self) -> impl Future<Output = Result<Vec<i64>, String>> + Send;
    /// The global ad trim, in dB.
    fn ad_trim_db(&self) -> impl Future<Output = f64> + Send;
    fn record_play(&self, play: NewPlay) -> impl Future<Output = ()> + Send;
}

pub struct SqliteLibrary(pub SqlitePool);

impl Library for SqliteLibrary {
    async fn ad(&self, id: i64) -> Result<Option<Ad>, String> {
        ads::get(&self.0, id).await.map_err(|err| {
            tracing::error!(%err, "couldn't look up an ad");
            "Couldn't read the ad library.".to_string()
        })
    }

    async fn enabled_ads(&self) -> Result<Vec<i64>, String> {
        ads::enabled_ids(&self.0).await.map_err(|err| err.to_string())
    }

    async fn ad_trim_db(&self) -> f64 {
        match stored::get::<AudioSettings>(&self.0).await {
            Ok(audio) => audio.ad_trim_db,
            Err(err) => {
                tracing::error!(%err, "couldn't read audio settings; no ad trim");
                0.0
            }
        }
    }

    async fn record_play(&self, play: NewPlay) {
        // An ad removed meanwhile can't be referenced; keep the row anyway.
        let result = match plays::record(&self.0, &play).await {
            Err(_) => plays::record(&self.0, &NewPlay { ad_id: None, ..play }).await,
            ok => ok,
        };
        if let Err(err) = result {
            tracing::error!(%err, "couldn't log a play");
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Idle,
    PreBreak,
    Playing,
    Gap,
    PostBreak,
}

/// The break in progress.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BreakStatus {
    pub trigger: Trigger,
    /// How many ads the break has.
    pub ad_count: usize,
    /// 1-based position of the ad playing (or next, in a gap); 0 before the first.
    pub ad_index: usize,
    pub ad_id: Option<i64>,
    pub ad_title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleStatus {
    pub phase: Phase,
    pub current_break: Option<BreakStatus>,
    /// When the timer plays the next break, for the countdown.
    pub next_break_at: Option<DateTime<Utc>>,
    /// Why the timer isn't counting down to a break soon: "Disabled",
    /// "No enabled ads", "Paused until 14:30", "Outside active hours".
    pub reason: Option<String>,
    pub paused: bool,
    /// `None` while paused means until resumed.
    pub paused_until: Option<DateTime<Utc>>,
    pub enabled_ads: usize,
}

impl Default for ScheduleStatus {
    fn default() -> Self {
        Self {
            phase: Phase::Idle,
            current_break: None,
            next_break_at: None,
            reason: None,
            paused: false,
            paused_until: None,
            enabled_ads: 0,
        }
    }
}

type Reply<T> = oneshot::Sender<T>;

enum Command {
    PlayBreak(Reply<Result<(), String>>),
    PlayAd(i64, Reply<Result<(), String>>),
    Skip(Reply<Result<(), String>>),
    Stop(Reply<Result<(), String>>),
    Pause(Option<u32>),
    Resume,
    Settings(Box<ScheduleSettings>),
    AdsChanged,
    Shutdown(Reply<()>),
}

/// A handle to the scheduler task. Cheap to clone.
#[derive(Clone)]
pub struct Scheduler {
    tx: mpsc::UnboundedSender<Command>,
    status: watch::Receiver<ScheduleStatus>,
}

/// What the scheduler needs to start.
pub struct Setup<P, D, C, L> {
    pub library: L,
    pub ads_dir: PathBuf,
    pub player: P,
    pub ducker: D,
    pub clock: C,
    pub settings: ScheduleSettings,
    pub enabled_ads: Vec<i64>,
}

const GONE: &str = "The scheduler has stopped.";

impl Scheduler {
    /// The handle, and the task to spawn (on the caller's runtime).
    pub fn new<P: Player, D: Ducker, C: Clock, L: Library>(
        setup: Setup<P, D, C, L>,
    ) -> (Self, impl Future<Output = ()> + Send) {
        let (tx, rx) = mpsc::unbounded_channel();
        let (status_tx, status) = watch::channel(ScheduleStatus::default());
        let task = runner::Runner::new(setup, rx, status_tx).run();
        (Self { tx, status }, task)
    }

    pub fn status(&self) -> watch::Receiver<ScheduleStatus> {
        self.status.clone()
    }

    async fn ask<T>(&self, command: impl FnOnce(Reply<T>) -> Command, gone: T) -> T {
        let (reply, response) = oneshot::channel();
        if self.tx.send(command(reply)).is_err() {
            return gone;
        }
        response.await.unwrap_or(gone)
    }

    /// Plays a full break from the bag now. Fails if a break is playing.
    pub async fn play_break(&self) -> Result<(), String> {
        self.ask(Command::PlayBreak, Err(GONE.into())).await
    }

    /// Plays one ad as its own break, leaving the bag alone.
    pub async fn play_ad(&self, id: i64) -> Result<(), String> {
        self.ask(|r| Command::PlayAd(id, r), Err(GONE.into())).await
    }

    /// Moves on to the next ad, or ends the break after the last.
    pub async fn skip(&self) -> Result<(), String> {
        self.ask(Command::Skip, Err(GONE.into())).await
    }

    /// Ends the break (other apps are still restored).
    pub async fn stop(&self) -> Result<(), String> {
        self.ask(Command::Stop, Err(GONE.into())).await
    }

    /// Pauses the timer for `minutes`, or until resumed. Manual breaks still play.
    pub fn pause(&self, minutes: Option<u32>) {
        let _ = self.tx.send(Command::Pause(minutes));
    }

    pub fn resume(&self) {
        let _ = self.tx.send(Command::Resume);
    }

    pub fn set_settings(&self, settings: ScheduleSettings) {
        let _ = self.tx.send(Command::Settings(Box::new(settings)));
    }

    /// Ads were added, removed, enabled or disabled.
    pub fn ads_changed(&self) {
        let _ = self.tx.send(Command::AdsChanged);
    }

    /// Ends any break (restoring other apps) and stops the task.
    pub async fn shutdown(&self) {
        self.ask(Command::Shutdown, ()).await
    }
}
