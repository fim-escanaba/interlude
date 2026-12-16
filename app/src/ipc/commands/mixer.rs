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
