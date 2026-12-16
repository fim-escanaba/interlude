use std::time::Duration;

use tauri::State;

use crate::core::state::AppState;
use crate::ipc::error::CommandResult;
use crate::storage::settings;
use crate::xair::{self, Found, MixerSettings, addr, apply, check};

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

/// `mixer_ducking_check`: reads the PC channel's gate and the sends, and
/// returns the checklist.
#[tauri::command]
pub async fn mixer_ducking_check(state: State<'_, AppState>) -> CommandResult<check::DuckingCheck> {
    Ok(check::run(&state.mixer).await?)
}

/// A channel or bus name, as the mixer has it.
#[derive(serde::Serialize)]
pub struct NameView {
    kind: &'static str,
    number: u8,
    name: Option<String>,
}

/// `mixer_names`: the mixer's names for channels and buses, so the Mixer page
/// can show "05 · PC" beside the numbers. Unanswered names are `null`.
#[tauri::command]
pub async fn mixer_names(state: State<'_, AppState>, channels: Vec<u8>, buses: Vec<u8>) -> CommandResult<Vec<NameView>> {
    let model = state.mixer.model();
    let mut handles = Vec::new();
    let wanted = channels
        .into_iter()
        .filter(|c| (1..=model.channels).contains(c))
        .map(|c| ("channel", c, addr::ch_name(c)))
        .chain(buses.into_iter().filter(|b| (1..=model.buses).contains(b)).map(|b| ("bus", b, addr::bus_name(b))));
    for (kind, number, address) in wanted {
        let mixer = state.mixer.clone();
        handles.push((kind, number, tokio::spawn(async move { mixer.get(address).await.ok() })));
    }
    let mut names = Vec::new();
    for (kind, number, handle) in handles {
        let name = handle.await.ok().flatten().and_then(|m| m.string(0).map(str::to_string));
        names.push(NameView { kind, number, name });
    }
    Ok(names)
}

/// `mixer_ducking_plan`: the writes Apply would make, from → to.
#[tauri::command]
pub async fn mixer_ducking_plan(state: State<'_, AppState>) -> CommandResult<Vec<apply::Change>> {
    Ok(apply::current_plan(&state.mixer).await?)
}

/// `mixer_ducking_apply`: makes those writes (each logged) and reruns the
/// check. Refused until `addr::WRITES_CONFIRMED`.
#[tauri::command]
pub async fn mixer_ducking_apply(state: State<'_, AppState>) -> CommandResult<apply::Applied> {
    Ok(apply::apply(&state.mixer, addr::WRITES_CONFIRMED).await?)
}
