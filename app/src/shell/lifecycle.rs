//! How Interlude stays running and how it stops.
//!
//! - Closing the window only hides it; the app keeps running in the tray.
//! - Tray → Quit runs [`Shutdown`](crate::core::shutdown::Shutdown), then exits.
//! - Any other exit (`app.exit` elsewhere, Windows logoff or shutdown) still runs
//!   it: `ExitRequested` is held until shutdown finishes, and `Exit` runs it as
//!   a last resort. On logoff/shutdown, tao turns `WM_ENDSESSION` into
//!   `RunEvent::Exit` and ends the process as soon as the handler returns, so
//!   that path blocks on shutdown, bounded by [`SESSION_END_TIMEOUT`].
//! - A forced kill (Task Manager, the installer's taskkill) skips all of this;
//!   whatever needs restoring is restored from the database on the next start.

use std::time::Duration;

use tauri::{AppHandle, Manager, RunEvent, Runtime, Window, WindowEvent};

use crate::core::state::AppState;
use crate::shell::window::MAIN;

/// Windows ends a process a few seconds after `WM_ENDSESSION`; finish first.
pub const SESSION_END_TIMEOUT: Duration = Duration::from_secs(4);

/// Runs shutdown, then exits. Returns at once; the work happens in the background.
pub fn quit<R: Runtime>(app: &AppHandle<R>) {
    tracing::info!("quit requested");
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Some(state) = app.try_state::<AppState>() {
            state.shutdown.run().await;
        }
        app.exit(0);
    });
}

pub fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    if let WindowEvent::CloseRequested { api, .. } = event
        && window.label() == MAIN
    {
        api.prevent_close();
        let _ = window.hide();
    }
}

pub fn on_run_event<R: Runtime>(app: &AppHandle<R>, event: RunEvent) {
    match event {
        // No windows left. The main window only hides, so this shouldn't happen,
        // but if it does the app belongs in the tray, not gone.
        RunEvent::ExitRequested { code: None, api, .. } => api.prevent_exit(),
        // An exit that didn't come through `quit`: clean up first, then exit.
        RunEvent::ExitRequested { code: Some(_), api, .. } if !shutdown_done(app) => {
            api.prevent_exit();
            quit(app);
        }
        RunEvent::Exit => {
            if let Some(state) = app.try_state::<AppState>()
                && !state.shutdown.is_done()
            {
                let shutdown = state.shutdown.clone();
                let finished = tauri::async_runtime::block_on(async move {
                    tokio::time::timeout(SESSION_END_TIMEOUT, shutdown.run()).await
                });
                if finished.is_err() {
                    tracing::warn!("shutdown didn't finish before exit");
                }
            }
            tracing::info!("exited");
        }
        _ => {}
    }
}

fn shutdown_done<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.try_state::<AppState>().is_none_or(|state| state.shutdown.is_done())
}
