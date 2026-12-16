use std::sync::Arc;

use sqlx::SqlitePool;

use crate::audio::engine::Engine;
use crate::core::config::Config;
use crate::core::shutdown::Shutdown;

/// Everything the app shares, managed by Tauri (`app.state::<AppState>()`).
/// Later phases add the ducker and mixer handles.
pub struct AppState {
    pub config: Config,
    pub pool: SqlitePool,
    pub engine: Engine,
    pub shutdown: Arc<Shutdown>,
    /// When this run of the app started.
    pub started_at: chrono::DateTime<chrono::Utc>,
}

impl AppState {
    pub fn new(config: Config, pool: SqlitePool, engine: Engine) -> Self {
        let shutdown = Arc::new(Shutdown::default());
        // Hooks run newest first, so the database, registered first, closes last.
        let closing = pool.clone();
        shutdown.register("database", move || async move { closing.close().await });
        let stopping = engine.clone();
        shutdown.register("audio", move || async move { stopping.shutdown() });
        Self {
            config,
            pool,
            engine,
            shutdown,
            started_at: chrono::Utc::now(),
        }
    }
}
