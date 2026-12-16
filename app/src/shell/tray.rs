//! The notification-area icon: left-click opens the window, right-click shows
//! the menu.

use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Runtime};

use crate::core::state::AppState;
use crate::shell::{lifecycle, window};

const OPEN: &str = "open";
const PLAY_BREAK: &str = "play-break";
const PAUSE: &str = "pause";
const QUIT: &str = "quit";

/// Drawn at 32 px by scripts/make-icons.py. Windows scales it to the tray's
/// 16–32 px; the 256 px window icon would come out blurrier.
const ICON: Image<'static> = tauri::include_image!("icons/32x32.png");

/// Creates the tray. Call after `AppState` is managed.
pub fn create<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let pause = MenuItem::with_id(app, PAUSE, pause_label(false), true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, OPEN, "Open", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, PLAY_BREAK, "Play ad break now", true, None::<&str>)?,
            &pause,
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
            PLAY_BREAK => play_break(app),
            PAUSE => toggle_pause(app),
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

    // The pause item's label follows the schedule's state.
    let mut status = app.state::<AppState>().scheduler.status();
    tauri::async_runtime::spawn(async move {
        let mut shown = false;
        loop {
            let paused = status.borrow_and_update().paused;
            if paused != shown {
                let _ = pause.set_text(pause_label(paused));
                shown = paused;
            }
            if status.changed().await.is_err() {
                break;
            }
        }
    });
    Ok(())
}

fn pause_label(paused: bool) -> &'static str {
    if paused { "Resume schedule" } else { "Pause schedule" }
}

fn play_break<R: Runtime>(app: &AppHandle<R>) {
    let scheduler = app.state::<AppState>().scheduler.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = scheduler.play_break().await {
            tracing::warn!(error, "tray: couldn't play a break");
        }
    });
}

fn toggle_pause<R: Runtime>(app: &AppHandle<R>) {
    let scheduler = &app.state::<AppState>().scheduler;
    if scheduler.status().borrow().paused {
        scheduler.resume();
    } else {
        scheduler.pause(None);
    }
}
