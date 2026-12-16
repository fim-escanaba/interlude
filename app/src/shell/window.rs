use tauri::{AppHandle, Manager, Runtime};

/// The main window's label in `tauri.conf.json`.
pub const MAIN: &str = "main";

/// Shows the main window and brings it to the front.
pub fn show_main<R: Runtime>(app: &AppHandle<R>) {
    let Some(window) = app.get_webview_window(MAIN) else {
        tracing::warn!("main window is missing");
        return;
    };
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}
