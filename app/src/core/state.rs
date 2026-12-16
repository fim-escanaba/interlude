use sqlx::SqlitePool;

use crate::core::config::Config;

/// Everything the app shares, managed by Tauri (`app.state::<AppState>()`).
/// Later phases add the audio engine, scheduler, ducker and mixer handles.
pub struct AppState {
    pub config: Config,
    pub pool: SqlitePool,
    /// When this run of the app started.
    pub started_at: chrono::DateTime<chrono::Utc>,
}

impl AppState {
    pub fn new(config: Config, pool: SqlitePool) -> Self {
        Self {
            config,
            pool,
            started_at: chrono::Utc::now(),
        }
    }
}
