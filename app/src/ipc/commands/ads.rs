use serde::Serialize;
use tauri::{AppHandle, State};

use crate::ads::import::{self, ImportProgress, ImportResult};
use crate::ads::{self, Ad, UpdateError};
use crate::audio::engine::EngineState;
use crate::audio::gain::{limiting_db, playback_gain_db};
use crate::audio::settings::AudioSettings;
use crate::core::state::AppState;
use crate::ipc::error::{CommandError, CommandResult};
use crate::ipc::events::{self, Event};
use crate::storage::settings;

/// An ad as the Ads page shows it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdView {
    #[serde(flatten)]
    pub ad: Ad,
    /// The gain it plays at: its own, plus the ad trim.
    pub applied_gain_db: f64,
    /// About how far the limiter turns its loudest peak down, in dB (0: none).
    pub limiting_db: f64,
    /// Where the file is, for `convertFileSrc` (preview).
    pub file_path: String,
}

impl Event for ImportProgress {
    const NAME: &'static str = "ads_progress";
}

impl From<UpdateError> for CommandError {
    fn from(err: UpdateError) -> Self {
        match err {
            UpdateError::Db(err) => err.into(),
            other => CommandError(other.to_string()),
        }
    }
}

async fn view(state: &AppState, ads: Vec<Ad>) -> CommandResult<Vec<AdView>> {
    let audio: AudioSettings = settings::get(&state.pool).await?;
    let dir = state.config.ads_dir();
    Ok(ads
        .into_iter()
        .map(|ad| AdView {
            applied_gain_db: playback_gain_db(ad.gain_db, audio.ad_trim_db),
            limiting_db: limiting_db(playback_gain_db(ad.gain_db, audio.ad_trim_db), ad.true_peak_dbtp),
            file_path: ad.path(&dir).display().to_string(),
            ad,
        })
        .collect())
}

/// `ads_list`: every ad, newest first.
#[tauri::command]
pub async fn ads_list(state: State<'_, AppState>) -> CommandResult<Vec<AdView>> {
    let ads = ads::list(&state.pool).await?;
    view(&state, ads).await
}

/// `ads_add`: measures and adds files; `ads_progress` events report each one.
#[tauri::command]
pub async fn ads_add(app: AppHandle, state: State<'_, AppState>, paths: Vec<String>) -> CommandResult<Vec<ImportResult>> {
    let audio: AudioSettings = settings::get(&state.pool).await?;
    let results = import::import(&state.pool, &state.config.ads_dir(), &paths, audio.target_lufs, |progress| {
        events::emit(&app, &progress)
    })
    .await;
    if results.iter().any(|r| r.ad.is_some()) {
        state.scheduler.ads_changed();
    }
    Ok(results)
}

/// `ads_update`: renames, enables or disables an ad.
#[tauri::command]
pub async fn ads_update(
    state: State<'_, AppState>,
    id: i64,
    title: Option<String>,
    enabled: Option<bool>,
) -> CommandResult<AdView> {
    let ad = ads::update(&state.pool, id, title.as_deref(), enabled).await?;
    if enabled.is_some() {
        state.scheduler.ads_changed();
    }
    Ok(view(&state, vec![ad]).await?.remove(0))
}

/// `ads_remove`: stops the ad if it's playing (the break goes on to its next
/// ad), then deletes it and its file.
#[tauri::command]
pub async fn ads_remove(state: State<'_, AppState>, id: i64) -> CommandResult<()> {
    let playing = matches!(*state.engine.state().borrow(), EngineState::Playing { ad_id, .. } if ad_id == id);
    if playing {
        state.engine.stop();
    }
    ads::remove(&state.pool, &state.config.ads_dir(), id).await?;
    state.scheduler.ads_changed();
    Ok(())
}
