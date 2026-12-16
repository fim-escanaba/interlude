//! Interlude's backend. The logic lives in plain-Rust modules that know nothing
//! about Tauri (`core`, `storage`, and later `audio`, `scheduler`, `ducking`,
//! `xair`); `ipc` and `shell` connect them to the window.

pub mod core;
pub mod ipc;
pub mod shell;
pub mod storage;

use tauri::Manager;
use tauri::webview::PageLoadEvent;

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

    let app = tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            ipc::commands::app_info,
            ipc::commands::get_status,
        ])
        .setup(move |app| {
            let pool = tauri::async_runtime::block_on(storage::db::connect(&config.database_path()))?;
            app.manage(AppState::new(config, pool));
            shell::window::show_main(app.handle());
            Ok(())
        })
        .on_page_load(|webview, payload| {
            if payload.event() == PageLoadEvent::Finished {
                events::emit(webview.app_handle(), &Hello::new());
            }
        })
        .build(tauri::generate_context!());

    match app {
        Ok(app) => app.run(|_, _| {}),
        Err(err) => {
            tracing::error!(%err, "couldn't start");
            std::process::exit(1);
        }
    }
}
