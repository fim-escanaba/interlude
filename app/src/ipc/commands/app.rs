use serde::Serialize;
use tauri::State;

use crate::core::state::AppState;
use crate::ipc::status::Status;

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

/// `status_get`: the current status snapshot; `status` events keep it current.
#[tauri::command]
pub fn status_get(state: State<'_, AppState>) -> Status {
    Status::current(&state)
}
