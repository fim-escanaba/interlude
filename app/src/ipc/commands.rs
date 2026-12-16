//! Commands the frontend calls (`invoke(name, args)` in `web/src/lib/ipc.ts`).
//! Keep these thin: read the state, call into a plain-Rust module, return.

use serde::Serialize;
use tauri::State;

use crate::core::state::AppState;
use crate::ipc::events::Status;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub name: &'static str,
    pub version: &'static str,
    pub data_dir: String,
}

/// `app_info`: the app's name, version and data folder.
#[tauri::command]
pub fn app_info(state: State<'_, AppState>) -> AppInfo {
    AppInfo {
        name: "Interlude",
        version: env!("CARGO_PKG_VERSION"),
        data_dir: state.config.data_dir.display().to_string(),
    }
}

/// `get_status`: the current status snapshot; `status` events keep it current.
#[tauri::command]
pub fn get_status(state: State<'_, AppState>) -> Status {
    status(&state)
}

/// Builds the status snapshot from the app state.
pub fn status(state: &AppState) -> Status {
    Status {
        started_at: state.started_at,
    }
}
