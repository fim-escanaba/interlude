//! Interlude's backend. The logic lives in plain-Rust modules that know nothing
//! about Tauri (`core`, `storage`, `audio`, `ads`, `scheduler`, `plays`,
//! `ducking`, `xair`); `ipc` and `shell` connect them to the window.

pub mod ads;
pub mod audio;
pub mod core;
pub mod ducking;
pub mod ipc;
pub mod plays;
pub mod scheduler;
pub mod shell;
pub mod storage;
pub mod xair;

use tauri::Manager;
use tauri::webview::PageLoadEvent;

use crate::audio::engine::Engine;
use crate::audio::settings::AudioSettings;
use crate::core::config::Config;
use crate::core::state::AppState;
use crate::ducking::{Ducking, DuckingSettings};
use crate::scheduler::settings::ScheduleSettings;
use crate::scheduler::{Scheduler, Setup, SqliteLibrary, SystemClock};
use crate::ipc::events::{self, Hello};
use crate::xair::{Mixer, MixerSettings, Timing};

pub fn run() {
    let config = Config::from_env();
    if let Err(err) = config.create_dirs() {
        eprintln!("couldn't create {}: {err}", config.data_dir.display());
    }
    if let Err(err) = core::logging::init(&config.log_path()) {
        eprintln!("couldn't start logging to {}: {err}", config.log_path().display());
    }
    tracing::info!(version = env!("CARGO_PKG_VERSION"), data_dir = %config.data_dir.display(), "starting");

    // At logon the HKLM Run entry starts the app with --minimized: tray only.
    let minimized = std::env::args().skip(1).any(|arg| arg == "--minimized");

    let app = tauri::Builder::default()
        // Must be the first plugin. A second launch exits and shows this one's window.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            shell::window::show_main(app);
        }))
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            ipc::commands::app::app_info,
            ipc::commands::app::status_get,
            ipc::commands::audio::audio_get,
            ipc::commands::audio::audio_set,
            ipc::commands::audio::audio_devices,
            ipc::commands::audio::audio_test_tone,
            ipc::commands::ads::ads_list,
            ipc::commands::ads::ads_add,
            ipc::commands::ads::ads_update,
            ipc::commands::ads::ads_remove,
            ipc::commands::control::control_break,
            ipc::commands::control::control_play_ad,
            ipc::commands::control::control_skip,
            ipc::commands::control::control_stop,
            ipc::commands::control::control_pause,
            ipc::commands::control::control_resume,
            ipc::commands::schedule::schedule_get,
            ipc::commands::schedule::schedule_set,
            ipc::commands::plays::plays_list,
            ipc::commands::plays::plays_export_csv,
            ipc::commands::ducking::ducking_get,
            ipc::commands::ducking::ducking_set,
            ipc::commands::ducking::ducking_sessions,
            ipc::commands::ducking::ducking_test,
            ipc::commands::mixer::mixer_get,
            ipc::commands::mixer::mixer_set,
            ipc::commands::mixer::mixer_discover,
            ipc::commands::mixer::mixer_set_pc_channel,
            ipc::commands::mixer::mixer_ducking_check,
            ipc::commands::mixer::mixer_names,
            ipc::commands::mixer::mixer_ducking_plan,
            ipc::commands::mixer::mixer_ducking_apply,
        ])
        .setup(move |app| {
            let (pool, audio, schedule, enabled_ads, ducking, mixer) = tauri::async_runtime::block_on(async {
                let pool = storage::db::connect(&config.database_path()).await?;
                let audio: AudioSettings = storage::settings::get(&pool).await?;
                let schedule: ScheduleSettings = storage::settings::get(&pool).await?;
                let enabled_ads = ads::enabled_ids(&pool).await?;
                let ducking_settings: DuckingSettings = storage::settings::get(&pool).await?;
                let ducking = Ducking::start(pool.clone(), ducking_settings, ducking::system);
                // Before the scheduler can start a break: undo what a crash left ducked.
                ducking.restore_leftovers().await;
                let mixer: MixerSettings = storage::settings::get(&pool).await?;
                anyhow::Ok((pool, audio, schedule, enabled_ads, ducking, mixer))
            })?;
            ducking::install_panic_hook();
            // The webview may load ad files (preview) from the ads folder and
            // nowhere else; tauri.conf.json's asset protocol scope is empty.
            app.asset_protocol_scope().allow_directory(config.ads_dir(), false)?;
            let engine = Engine::start(audio.device);
            let (scheduler, scheduler_task) = Scheduler::new(Setup {
                library: SqliteLibrary(pool.clone()),
                ads_dir: config.ads_dir(),
                player: engine.clone(),
                ducker: ducking.clone(),
                clock: SystemClock,
                settings: schedule,
                enabled_ads,
            });
            tauri::async_runtime::spawn(scheduler_task);
            // Its own task: a missing mixer never holds up anything else.
            let (mixer, mixer_task) = Mixer::new(mixer, Timing::default());
            tauri::async_runtime::spawn(mixer_task);
            app.manage(AppState::new(config, pool, engine, scheduler, ducking, mixer));
            ipc::status::spawn_hub(app.handle().clone());
            shell::tray::create(app.handle())?;
            // The window starts hidden (tauri.conf.json), so --minimized never flashes it.
            if !minimized {
                shell::window::show_main(app.handle());
            }
            Ok(())
        })
        .on_window_event(shell::lifecycle::on_window_event)
        .on_page_load(|webview, payload| {
            if payload.event() == PageLoadEvent::Finished {
                events::emit(webview.app_handle(), &Hello::new());
            }
        })
        .build(tauri::generate_context!());

    match app {
        Ok(app) => app.run(shell::lifecycle::on_run_event),
        Err(err) => {
            tracing::error!(%err, "couldn't start");
            std::process::exit(1);
        }
    }
}
