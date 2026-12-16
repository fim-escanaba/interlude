//! [`Ducking`]: the handle the scheduler, commands and shutdown use.

use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::Duration;

use serde::Serialize;
use sqlx::SqlitePool;
use tokio::sync::{OwnedMutexGuard, oneshot, watch};

use super::restore::{Resume, Step};
use super::settings::{DuckMode, DuckingSettings};
use super::store::{self, NewRow, RowMode};
use super::system::AudioSystem;
use super::worker::{self, Cmd, Outcome, PauseFound};
use super::{Ducker, DuckingStatus, ramp};

/// How long a ducking test holds the duck.
pub const TEST_HOLD: Duration = Duration::from_secs(3);
/// How long a shutdown or panic waits for the ducking thread.
const RESTORE_NOW_TIMEOUT: Duration = Duration::from_secs(2);

/// The ducking thread's channel, for the panic hook.
static PANIC_RESTORE: OnceLock<mpsc::Sender<Cmd>> = OnceLock::new();

/// An audio session, for the "add as target" picker.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    pub process_name: String,
    pub pid: u32,
    pub device: String,
    pub volume: f32,
    pub is_target: bool,
}

#[derive(Clone)]
pub struct Ducking {
    inner: Arc<Inner>,
}

struct Inner {
    tx: mpsc::Sender<Cmd>,
    pool: SqlitePool,
    settings: Mutex<DuckingSettings>,
    status: watch::Sender<DuckingStatus>,
    /// Held from duck to restore, so a test and a break never overlap.
    busy: Arc<tokio::sync::Mutex<()>>,
    active: Mutex<Option<Active>>,
    /// The ramp of the last duck, for [`Ducker::ramp`].
    ramp: Mutex<Duration>,
}

/// A duck in progress.
struct Active {
    rows: Vec<i64>,
    ramp_up_ms: u32,
    _busy: OwnedMutexGuard<()>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Ducking {
    /// Starts the ducking thread; `make` opens the audio system on it.
    pub fn start<A, F>(pool: SqlitePool, settings: DuckingSettings, make: F) -> Self
    where
        A: AudioSystem,
        F: FnOnce() -> anyhow::Result<A> + Send + 'static,
    {
        let (status, _) = watch::channel(DuckingStatus { mode: settings.mode, ..Default::default() });
        let tx = worker::spawn(make, status.clone());
        let _ = PANIC_RESTORE.set(tx.clone());
        Self {
            inner: Arc::new(Inner {
                tx,
                pool,
                settings: Mutex::new(settings),
                status,
                busy: Arc::default(),
                active: Mutex::new(None),
                ramp: Mutex::new(Duration::ZERO),
            }),
        }
    }

    pub fn settings(&self) -> DuckingSettings {
        lock(&self.inner.settings).clone()
    }

    /// Takes effect from the next break.
    pub fn set_settings(&self, settings: DuckingSettings) {
        let mode = settings.mode;
        *lock(&self.inner.settings) = settings;
        self.inner.status.send_modify(|s| s.mode = mode);
    }

    pub fn status(&self) -> watch::Receiver<DuckingStatus> {
        self.inner.status.subscribe()
    }

    async fn ask<T>(&self, cmd: impl FnOnce(oneshot::Sender<T>) -> Cmd) -> Option<T> {
        let (reply, rx) = oneshot::channel();
        self.inner.tx.send(cmd(reply)).ok()?;
        rx.await.ok()
    }

    /// Every audio session on every output device.
    pub async fn sessions(&self) -> Result<Vec<SessionView>, String> {
        let settings = self.settings();
        let sessions = self
            .ask(|reply| Cmd::Sessions { reply })
            .await
            .ok_or("The ducking thread stopped.")??;
        let mut views: Vec<SessionView> = sessions
            .into_iter()
            .map(|(info, volume)| SessionView {
                is_target: settings.is_target(&info.process_name),
                process_name: info.process_name,
                pid: info.pid,
                device: info.device,
                volume,
            })
            .collect();
        views.sort_by(|a, b| a.process_name.to_lowercase().cmp(&b.process_name.to_lowercase()).then(a.pid.cmp(&b.pid)));
        Ok(views)
    }

    /// Ducks or pauses the targets: finds them, records them, then changes
    /// them. Returns how many sessions it's turning down or pausing.
    async fn begin(&self, busy: OwnedMutexGuard<()>) -> Result<usize, String> {
        let settings = self.settings();
        *lock(&self.inner.ramp) = Duration::ZERO;
        if settings.mode == DuckMode::Off || settings.targets.is_empty() {
            return Ok(0);
        }
        if settings.mode == DuckMode::Pause {
            match self.ask(|reply| Cmd::PreparePause { targets: settings.targets.clone(), reply }).await {
                Some(Ok(PauseFound { matched, playing })) if matched > 0 => {
                    if playing.is_empty() {
                        tracing::debug!("no target app is playing; nothing to pause");
                        return Ok(0);
                    }
                    return self.pause(busy, &settings, playing).await;
                }
                Some(Ok(_)) => tracing::info!("no target app has media controls; ducking this break instead"),
                Some(Err(err)) => tracing::info!(%err, "media controls unavailable; ducking this break instead"),
                None => return Err("The ducking thread stopped.".into()),
            }
        }
        self.duck_volumes(busy, &settings).await
    }

    async fn pause(&self, busy: OwnedMutexGuard<()>, settings: &DuckingSettings, playing: Vec<String>) -> Result<usize, String> {
        let rows: Vec<NewRow> = playing
            .iter()
            .map(|app_id| NewRow {
                mode: RowMode::Pause,
                process_name: app_id.clone(),
                pid: None,
                smtc_app_id: Some(app_id.clone()),
                original_volume: None,
                set_volume: None,
            })
            .collect();
        let ids = self.record(&rows).await?;
        let _ = self.inner.tx.send(Cmd::Pause);
        *lock(&self.inner.active) = Some(Active { rows: ids, ramp_up_ms: settings.ramp_up_ms, _busy: busy });
        tracing::info!(apps = ?playing, "pausing");
        Ok(playing.len())
    }

    /// Records changes before making them; if that fails nothing is changed.
    async fn record(&self, rows: &[NewRow]) -> Result<Vec<i64>, String> {
        store::insert(&self.inner.pool, rows).await.map_err(|err| {
            let _ = self.inner.tx.send(Cmd::Release);
            format!("Couldn't record what the break changes, so nothing was changed: {err}")
        })
    }

    async fn duck_volumes(&self, busy: OwnedMutexGuard<()>, settings: &DuckingSettings) -> Result<usize, String> {
        let found = self
            .ask(|reply| Cmd::Prepare { targets: settings.targets.clone(), reply })
            .await
            .ok_or("The ducking thread stopped.")??;
        if found.is_empty() {
            tracing::debug!(targets = ?settings.targets, "no target app has an audio session");
            return Ok(0);
        }
        let factor = ramp::db_to_linear(settings.duck_db);
        let rows: Vec<NewRow> = found
            .iter()
            .map(|f| NewRow {
                mode: RowMode::Duck,
                process_name: f.process_name.clone(),
                pid: Some(f.pid),
                smtc_app_id: None,
                original_volume: Some(f.volume),
                set_volume: Some(f.volume * factor),
            })
            .collect();
        let ids = self.record(&rows).await?;
        let _ = self.inner.tx.send(Cmd::Duck { duck_db: settings.duck_db, ramp_ms: settings.ramp_down_ms });
        *lock(&self.inner.ramp) = Duration::from_millis(u64::from(settings.ramp_down_ms));
        *lock(&self.inner.active) = Some(Active { rows: ids, ramp_up_ms: settings.ramp_up_ms, _busy: busy });
        tracing::info!(
            apps = ?found.iter().map(|f| &f.process_name).collect::<Vec<_>>(),
            db = settings.duck_db,
            "ducking"
        );
        Ok(found.len())
    }

    /// Brings back whatever [`begin`](Self::begin) turned down.
    async fn end(&self) {
        let Some(active) = lock(&self.inner.active).take() else { return };
        let ramp_ms = active.ramp_up_ms;
        let outcomes = self.ask(|reply| Cmd::Restore { ramp_ms, reply }).await.unwrap_or_default();
        log_outcomes(&outcomes);
        if let Err(err) = store::delete(&self.inner.pool, &active.rows).await {
            tracing::warn!(%err, "couldn't clear duck_state; the next start will check it again");
        }
    }

    /// `ducking_test`: duck, hold [`TEST_HOLD`], restore.
    pub async fn test(&self) -> Result<(), String> {
        let Ok(busy) = self.inner.busy.clone().try_lock_owned() else {
            return Err("A break is playing right now.".into());
        };
        match self.settings().mode {
            DuckMode::Off => return Err("Ducking is off.".into()),
            _ if self.settings().targets.is_empty() => return Err("Add an app first.".into()),
            _ => {}
        }
        if self.begin(busy).await? == 0 {
            return Err("None of the apps are playing right now.".into());
        }
        tokio::time::sleep(self.ramp() + TEST_HOLD).await;
        self.end().await;
        Ok(())
    }

    /// At startup, before the scheduler: undoes what a crash left turned down.
    pub async fn restore_leftovers(&self) {
        let rows = match store::list(&self.inner.pool).await {
            Ok(rows) if rows.is_empty() => return,
            Ok(rows) => rows,
            Err(err) => return tracing::warn!(%err, "couldn't read duck_state"),
        };
        tracing::info!(rows = rows.len(), "the last run ended mid-break; restoring other apps");
        match self.ask(|reply| Cmd::RestoreLeftovers { rows, reply }).await {
            Some(Ok(leftovers)) => {
                for p in leftovers.resumes {
                    match p.resume {
                        Resume::Play { .. } => tracing::info!(app = p.app_id, "resumed"),
                        Resume::NotPaused => tracing::info!(app = p.app_id, "not paused any more; left alone"),
                        Resume::NotRunning => tracing::info!(app = p.app_id, "not running; nothing to resume"),
                    }
                }
                if let Some(err) = leftovers.media_error {
                    tracing::warn!(%err, "media controls unavailable; couldn't resume paused apps");
                }
                for p in leftovers.volumes {
                    match p.step {
                        Step::SetVolume { volume, .. } => tracing::info!(app = p.process_name, volume, "restored volume"),
                        Step::AlreadyRestored { .. } => tracing::info!(app = p.process_name, "volume was already back"),
                        Step::UserChanged { volume, .. } => {
                            tracing::info!(app = p.process_name, volume, "volume was changed since; left alone")
                        }
                        Step::NotRunning => tracing::info!(app = p.process_name, "not running; nothing to restore"),
                        Step::Invalid => tracing::warn!(row = p.row_id, "unusable duck_state row"),
                    }
                }
            }
            Some(Err(err)) => return tracing::warn!(%err, "couldn't restore other apps; will try at the next start"),
            None => return,
        }
        if let Err(err) = store::clear(&self.inner.pool).await {
            tracing::warn!(%err, "couldn't clear duck_state");
        }
    }

    /// Shutdown hook: puts everything back at once (no ramp) and clears its rows.
    pub async fn shutdown(&self) {
        let active = lock(&self.inner.active).take();
        let tx = self.inner.tx.clone();
        let outcomes = tokio::task::spawn_blocking(move || restore_now(&tx)).await.ok().flatten();
        match (outcomes, active) {
            (Some(outcomes), Some(active)) => {
                log_outcomes(&outcomes);
                let _ = store::delete(&self.inner.pool, &active.rows).await;
            }
            (None, Some(_)) => tracing::warn!("couldn't restore other apps in time; the next start will"),
            _ => {}
        }
    }
}

fn restore_now(tx: &mpsc::Sender<Cmd>) -> Option<Vec<Outcome>> {
    let (reply, rx) = mpsc::channel();
    tx.send(Cmd::RestoreNow { reply }).ok()?;
    rx.recv_timeout(RESTORE_NOW_TIMEOUT).ok()
}

fn log_outcomes(outcomes: &[Outcome]) {
    for outcome in outcomes {
        match outcome {
            Outcome::Restored { process_name } => tracing::info!(app = process_name, "restored"),
            Outcome::LeftAlone { process_name, volume } => {
                tracing::info!(app = process_name, volume, "volume changed during the break; left as is")
            }
            Outcome::Gone { process_name, error } => tracing::info!(app = process_name, error, "session gone"),
            Outcome::Resumed { app_id } => tracing::info!(app = app_id, "resumed"),
            Outcome::NotResumed { app_id, why } => tracing::info!(app = app_id, why, "left as is"),
        }
    }
}

/// Restores ducked apps when anything panics, then runs the previous hook.
/// Best effort, bounded by a short timeout; the duck_state rows stay, so the
/// next start checks again.
pub fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let on_worker = std::thread::current().name() == Some(worker::THREAD_NAME);
        if !on_worker && let Some(tx) = PANIC_RESTORE.get() {
            let _ = restore_now(tx);
        }
        previous(info);
    }));
}

impl Ducker for Ducking {
    async fn duck(&self) {
        let busy = self.inner.busy.clone().lock_owned().await;
        if let Err(err) = self.begin(busy).await {
            tracing::warn!(%err, "couldn't duck other apps");
        }
    }

    async fn restore(&self) {
        self.end().await;
    }

    fn ramp(&self) -> Duration {
        *lock(&self.inner.ramp)
    }
}

#[cfg(all(test, windows))]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::ducking::system::{AudioSession, AudioSystem};
    use crate::storage::db::test_pool;

    /// The whole test path on real Windows audio, against this test process's
    /// own silent audio session: rows written, volume ducked, restored, rows gone.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs Windows audio devices"]
    async fn test_ducks_its_own_session_end_to_end() {
        use rodio::{DeviceSinkBuilder, Player, Source};

        let device = crate::audio::devices::default_output_device().expect("an output device");
        let sink = DeviceSinkBuilder::from_device(device).unwrap().open_sink_or_fallback().unwrap();
        let player = Player::connect_new(sink.mixer());
        player.append(rodio::source::SineWave::new(440.0).amplify(0.0));
        tokio::time::sleep(Duration::from_millis(500)).await;

        let me = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().into_owned();
        let (_tmp, pool) = test_pool().await;
        let settings = DuckingSettings { targets: vec![me.clone()], ramp_down_ms: 200, ramp_up_ms: 200, ..Default::default() };
        let ducking = Ducking::start(pool.clone(), settings, crate::ducking::system);

        let volume = || {
            let pid = std::process::id();
            std::thread::spawn(move || {
                let mut audio = crate::ducking::system().unwrap();
                audio.sessions().unwrap().into_iter().find(|s| s.info().pid == pid).unwrap().volume().unwrap()
            })
            .join()
            .unwrap()
        };
        let before = volume();
        let testing = tokio::spawn({
            let ducking = ducking.clone();
            async move { ducking.test().await }
        });
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let during = volume();
        assert!((during - before * ramp::db_to_linear(-15.0)).abs() < 1e-3, "{before} → {during}");
        assert_eq!(store::list(&pool).await.unwrap().len(), 1);
        assert_eq!(ducking.status().borrow().state, super::super::DuckState::Ducked);

        testing.await.unwrap().unwrap();
        assert!((volume() - before).abs() < 1e-6);
        assert!(store::list(&pool).await.unwrap().is_empty());
        drop(player);
    }
}
