//! Now Playing's buttons (and the tray's).

use tauri::State;

use crate::core::state::AppState;
use crate::ipc::error::CommandResult;

/// The longest timed pause, in minutes.
const MAX_PAUSE_MINUTES: u32 = 24 * 60;

/// `control_break`: plays a full break from the bag now.
#[tauri::command]
pub async fn control_break(state: State<'_, AppState>) -> CommandResult<()> {
    Ok(state.scheduler.play_break().await?)
}

/// `control_play_ad`: plays one ad as its own break.
#[tauri::command]
pub async fn control_play_ad(state: State<'_, AppState>, id: i64) -> CommandResult<()> {
    Ok(state.scheduler.play_ad(id).await?)
}

/// `control_skip`: the next ad, or the end of the break.
#[tauri::command]
pub async fn control_skip(state: State<'_, AppState>) -> CommandResult<()> {
    Ok(state.scheduler.skip().await?)
}

/// `control_stop`: ends the break; other apps are still restored.
#[tauri::command]
pub async fn control_stop(state: State<'_, AppState>) -> CommandResult<()> {
    Ok(state.scheduler.stop().await?)
}

/// `control_pause`: pauses the timer for `minutes`, or until resumed (`null`).
#[tauri::command]
pub fn control_pause(state: State<'_, AppState>, minutes: Option<u32>) -> CommandResult<()> {
    if let Some(m) = minutes
        && !(1..=MAX_PAUSE_MINUTES).contains(&m)
    {
        return Err(format!("A pause can be 1 to {MAX_PAUSE_MINUTES} minutes.").into());
    }
    state.scheduler.pause(minutes);
    Ok(())
}

/// `control_resume`: the timer runs again.
#[tauri::command]
pub fn control_resume(state: State<'_, AppState>) {
    state.scheduler.resume();
}
