use std::path::PathBuf;

use chrono::{DateTime, Utc};
use tauri::State;

use crate::core::state::AppState;
use crate::ipc::error::CommandResult;
use crate::plays::{self, Play};

/// `plays_list`: plays that started in `[from, to)`, newest first.
#[tauri::command]
pub async fn plays_list(
    state: State<'_, AppState>,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
    limit: Option<u32>,
) -> CommandResult<Vec<Play>> {
    Ok(plays::list(&state.pool, from, to, limit).await?)
}

/// `plays_export_csv`: writes plays in `[from, to)` to `path` (from the save
/// dialog). Returns how many it wrote.
#[tauri::command]
pub async fn plays_export_csv(
    state: State<'_, AppState>,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
    path: PathBuf,
) -> CommandResult<usize> {
    plays::export_csv(&state.pool, from, to, &path)
        .await
        .map_err(|err| format!("Couldn't write {}: {err}", path.display()).into())
}
