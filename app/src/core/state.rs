use std::sync::Arc;

use sqlx::SqlitePool;

use crate::core::config::Config;
use crate::core::shutdown::Shutdown;

/// Everything the app shares, managed by Tauri (`app.state::<AppState>()`).
/// Later phases add the audio engine, scheduler, ducker and mixer handles.
pub struct AppState {
    pub config: Config,
    pub pool: SqlitePool,
    pub shutdown: Arc<Shutdown>,
    /// When this run of the app started.
    pub started_at: chrono::DateTime<chrono::Utc>,
}

impl AppState {
    pub fn new(config: Config, pool: SqlitePool) -> Self {
        let shutdown = Arc::new(Shutdown::default());
        // Registered first, so it runs last: the other hooks may still use the database.
        let closing = pool.clone();
        shutdown.register("database", move || async move { closing.close().await });
        Self {
            config,
            pool,
            shutdown,
            started_at: chrono::Utc::now(),
        }
    }
}
