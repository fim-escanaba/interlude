//! Interlude's backend. The logic lives in plain-Rust modules that know nothing
//! about Tauri (`core`, `storage`, `audio`, and later `scheduler`, `ducking`,
//! `xair`); `ipc` and `shell` connect them to the window.

pub mod ads;
pub mod audio;
pub mod core;
pub mod ipc;
pub mod shell;
pub mod storage;

use tauri::Manager;
use tauri::webview::PageLoadEvent;

use crate::audio::engine::Engine;
use crate::audio::settings::AudioSettings;
use crate::core::config::Config;
use crate::core::state::AppState;
use crate::ipc::events::{self, Hello};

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
        ])
        .setup(move |app| {
            let (pool, audio) = tauri::async_runtime::block_on(async {
                let pool = storage::db::connect(&config.database_path()).await?;
                let audio: AudioSettings = storage::settings::get(&pool).await?;
                anyhow::Ok((pool, audio))
            })?;
            // The webview may load ad files (preview) from the ads folder and
            // nowhere else; tauri.conf.json's asset protocol scope is empty.
            app.asset_protocol_scope().allow_directory(config.ads_dir(), false)?;
            let engine = Engine::start(audio.device);
            app.manage(AppState::new(config, pool, engine));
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
