use tauri::State;

use crate::core::state::AppState;
use crate::ducking::{DuckingSettings, SessionView};
use crate::ipc::error::CommandResult;
use crate::scheduler::Phase;
use crate::storage::settings;

/// `ducking_get`: the ducking settings.
#[tauri::command]
pub async fn ducking_get(state: State<'_, AppState>) -> CommandResult<DuckingSettings> {
    Ok(state.ducking.settings())
}

/// `ducking_set`: validates, saves and applies them, from the next break.
#[tauri::command]
pub async fn ducking_set(state: State<'_, AppState>, settings: DuckingSettings) -> CommandResult<DuckingSettings> {
    settings.validate()?;
    let settings = settings.normalized();
    settings::put(&state.pool, &settings).await?;
    state.ducking.set_settings(settings.clone());
    Ok(settings)
}

/// `ducking_sessions`: every app's audio session on every output device.
#[tauri::command]
pub async fn ducking_sessions(state: State<'_, AppState>) -> CommandResult<Vec<SessionView>> {
    Ok(state.ducking.sessions().await?)
}

/// `ducking_test`: ducks (or pauses) the targets, holds 3 s, restores. No ad plays.
#[tauri::command]
pub async fn ducking_test(state: State<'_, AppState>) -> CommandResult<()> {
    if state.scheduler.status().borrow().phase != Phase::Idle {
        return Err("A break is playing right now.".into());
    }
    Ok(state.ducking.test().await?)
}
