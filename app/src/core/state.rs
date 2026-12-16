use std::sync::Arc;

use sqlx::SqlitePool;

use crate::audio::engine::Engine;
use crate::core::config::Config;
use crate::core::shutdown::Shutdown;
use crate::ducking::Ducking;
use crate::scheduler::Scheduler;
use crate::xair::Mixer;

/// Everything the app shares, managed by Tauri (`app.state::<AppState>()`).
pub struct AppState {
    pub config: Config,
    pub pool: SqlitePool,
    pub engine: Engine,
    pub scheduler: Scheduler,
    pub ducking: Ducking,
    pub mixer: Mixer,
    pub shutdown: Arc<Shutdown>,
    /// When this run of the app started.
    pub started_at: chrono::DateTime<chrono::Utc>,
}

impl AppState {
    pub fn new(config: Config, pool: SqlitePool, engine: Engine, scheduler: Scheduler, ducking: Ducking, mixer: Mixer) -> Self {
        let shutdown = Arc::new(Shutdown::default());
        // Hooks run newest first, so the database, registered first, closes last.
        let closing = pool.clone();
        shutdown.register("database", move || async move { closing.close().await });
        let stopping = engine.clone();
        shutdown.register("audio", move || async move { stopping.shutdown() });
        // After the scheduler's restore: puts back at once anything still
        // turned down (a ducking test, or a restore that ran out of time).
        let restoring = ducking.clone();
        shutdown.register("ducking", move || async move { restoring.shutdown().await });
        // Runs before the engine stops: ends a break and restores other apps.
        let ending = scheduler.clone();
        shutdown.register("scheduler", move || async move { ending.shutdown().await });
        Self {
            config,
            pool,
            engine,
            scheduler,
            ducking,
            mixer,
            shutdown,
            started_at: chrono::Utc::now(),
        }
    }
}
