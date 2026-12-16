//! The notification-area icon: left-click opens the window, right-click shows
//! the menu. Later phases add "Play ad break now" and "Pause/Resume schedule".

use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Runtime};

use crate::shell::{lifecycle, window};

const OPEN: &str = "open";
const QUIT: &str = "quit";

/// Drawn at 32 px by scripts/make-icons.py. Windows scales it to the tray's
/// 16–32 px; the 256 px window icon would come out blurrier.
const ICON: Image<'static> = tauri::include_image!("icons/32x32.png");

pub fn create<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, OPEN, "Open", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, QUIT, "Quit", true, None::<&str>)?,
        ],
    )?;

    // Tauri keeps the tray alive after the builder's handle is dropped.
    TrayIconBuilder::with_id("main")
        .icon(ICON)
        .tooltip("Interlude")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            OPEN => window::show_main(app),
            QUIT => lifecycle::quit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                window::show_main(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}
