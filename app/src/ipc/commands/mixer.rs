use std::time::Duration;

use tauri::State;

use crate::core::state::AppState;
use crate::ipc::error::CommandResult;
use crate::storage::settings;
use crate::xair::{self, Found, MixerSettings};

/// `mixer_get`: the mixer settings.
#[tauri::command]
pub async fn mixer_get(state: State<'_, AppState>) -> CommandResult<MixerSettings> {
    Ok(state.mixer.settings())
}

/// `mixer_set`: validates (against the connected model), saves and applies.
#[tauri::command]
pub async fn mixer_set(state: State<'_, AppState>, settings: MixerSettings) -> CommandResult<MixerSettings> {
    let mut settings = settings;
    settings.host = settings.host.trim().to_string();
    settings.mic_channels.sort_unstable();
    settings.mic_channels.dedup();
    settings.validate(state.mixer.model())?;
    settings::put(&state.pool, &settings).await?;
    state.mixer.set_settings(settings.clone());
    Ok(settings)
}

/// `mixer_discover`: broadcasts `/xinfo` for 2 s; the mixers that answered.
#[tauri::command]
pub async fn mixer_discover() -> CommandResult<Vec<Found>> {
    xair::discover(Duration::from_secs(2))
        .await
        .map_err(|err| format!("Couldn't search the network: {err}").into())
}

/// `mixer_set_pc_channel`: moves the PC channel's fader (dB; −90 or below,
/// or `null`, is −∞) and/or mutes it. Leave a field out to keep it.
#[tauri::command]
pub async fn mixer_set_pc_channel(
    state: State<'_, AppState>,
    fader_db: Option<serde_json::Value>,
    muted: Option<bool>,
) -> CommandResult<()> {
    let fader_db = match fader_db {
        None => None,
        Some(serde_json::Value::Null) => Some(None),
        Some(v) => Some(Some(v.as_f64().ok_or("The fader level must be a number.")? as f32)),
    };
    Ok(state.mixer.set_pc_channel(fader_db, muted).await?)
}
