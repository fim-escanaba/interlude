use tauri::State;

use crate::ads;
use crate::audio::devices;
use crate::audio::settings::AudioSettings;
use crate::core::state::AppState;
use crate::ipc::error::CommandResult;
use crate::storage::settings;

/// `audio_get`: the output settings.
#[tauri::command]
pub async fn audio_get(state: State<'_, AppState>) -> CommandResult<AudioSettings> {
    Ok(settings::get(&state.pool).await?)
}

/// `audio_set`: saves the output settings and applies them.
#[tauri::command]
pub async fn audio_set(state: State<'_, AppState>, settings: AudioSettings) -> CommandResult<AudioSettings> {
    settings.validate()?;
    let previous: AudioSettings = settings::get(&state.pool).await?;
    settings::put(&state.pool, &settings).await?;
    if previous.device != settings.device {
        state.engine.set_device(settings.device.clone());
    }
    if previous.target_lufs != settings.target_lufs {
        ads::recompute_gains(&state.pool, settings.target_lufs).await?;
    }
    Ok(settings)
}

/// `audio_devices`: every output device's friendly name. "System default" is
/// the frontend's own option (a `null` device).
#[tauri::command]
pub async fn audio_devices() -> CommandResult<Vec<String>> {
    tauri::async_runtime::spawn_blocking(devices::output_device_names)
        .await
        .map_err(|e| anyhow::anyhow!(e).into())
}

/// `audio_test_tone`: 1 s of 1 kHz at −20 dBFS on the output device.
#[tauri::command]
pub async fn audio_test_tone(state: State<'_, AppState>) -> CommandResult<()> {
    Ok(state.engine.test_tone().await?)
}
