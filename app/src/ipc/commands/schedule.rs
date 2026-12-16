use tauri::State;

use crate::core::state::AppState;
use crate::ipc::error::CommandResult;
use crate::scheduler::settings::ScheduleSettings;
use crate::storage::settings;

/// `schedule_get`: the schedule settings.
#[tauri::command]
pub async fn schedule_get(state: State<'_, AppState>) -> CommandResult<ScheduleSettings> {
    Ok(settings::get(&state.pool).await?)
}

/// `schedule_set`: validates, saves and applies the schedule settings.
#[tauri::command]
pub async fn schedule_set(state: State<'_, AppState>, settings: ScheduleSettings) -> CommandResult<ScheduleSettings> {
    settings.validate()?;
    settings::put(&state.pool, &settings).await?;
    state.scheduler.set_settings(settings.clone());
    Ok(settings)
}
