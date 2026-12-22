//! System tray icon and its menu.

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let settings_item = MenuItem::with_id(app, "settings", "Settings", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", "Quit Saysee", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&settings_item, &quit_item])?;

    let mut builder = TrayIconBuilder::with_id("main")
        .tooltip("Saysee")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "settings" => show_settings(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_settings(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    builder.build(app)?;
    Ok(())
}

pub fn show_settings(app: &AppHandle) {
    let Some(window) = app.get_webview_window("settings") else {
        crate::log_warn!("settings window not found");
        return;
    };
    if let Err(e) = window.show() {
        crate::log_warn!("couldn't show settings window: {e}");
    }
    if let Err(e) = window.unminimize() {
        crate::log_warn!("couldn't unminimize settings window: {e}");
    }
    if let Err(e) = window.set_focus() {
        crate::log_warn!("couldn't focus settings window: {e}");
    }
}
