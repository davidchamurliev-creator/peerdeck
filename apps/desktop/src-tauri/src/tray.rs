use std::sync::atomic::Ordering;

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::window::Color;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tracing::{error, info};

use crate::state::{AppState, emit_if_window_exists};

const MENU_OPEN: &str = "open";
const MENU_SYNC: &str = "sync";
const MENU_QUIT: &str = "quit";

pub fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let open_item = MenuItem::with_id(app, MENU_OPEN, "Open Peerdeck", true, None::<&str>)?;
    let sync_item = MenuItem::with_id(app, MENU_SYNC, "Sync All Sources", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, MENU_QUIT, "Quit Peerdeck", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open_item, &sync_item, &quit_item])?;

    let mut builder = TrayIconBuilder::with_id("peerdeck-tray")
        .menu(&menu)
        .tooltip("Peerdeck")
        .show_menu_on_left_click(false)
        .on_menu_event(|app_handle, event| match event.id.as_ref() {
            MENU_OPEN => {
                open_or_focus_main_window(app_handle);
            }
            MENU_SYNC => {
                let handle = app_handle.clone();
                tauri::async_runtime::spawn(async move {
                    let state = handle.state::<AppState>();
                    match state.sync_all_stored_sources().await {
                        Ok(results) => {
                            info!(count = results.len(), "tray sync completed");
                            if let Ok(views) = state.build_source_views() {
                                emit_if_window_exists(&handle, "sources-updated", views);
                            }
                        }
                        Err(err) => {
                            error!(error = %err, "tray sync failed");
                        }
                    }
                });
            }
            MENU_QUIT => {
                let state = app_handle.state::<AppState>();
                state.allow_exit.store(true, Ordering::SeqCst);
                app_handle.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                open_or_focus_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }

    let _tray = builder.build(app)?;
    let state = app.state::<AppState>();
    state.tray_active.store(true, Ordering::SeqCst);
    Ok(())
}

pub fn configure_main_window_chrome(main_win: &WebviewWindow) {
    let _ = main_win;
    #[cfg(not(target_os = "macos"))]
    {
        let _ = main_win.set_decorations(false);
    }
    #[cfg(target_os = "windows")]
    {
        let _ = main_win.set_shadow(true);
    }
}

pub fn open_or_focus_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        configure_main_window_chrome(&window);
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return;
    }

    let mut builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("Peerdeck")
        .inner_size(1280.0, 820.0)
        .min_inner_size(960.0, 640.0)
        .resizable(true)
        .background_color(Color(0x0a, 0x0b, 0x0e, 0xff));

    #[cfg(target_os = "macos")]
    {
        builder = builder
            .title_bar_style(tauri::TitleBarStyle::Overlay)
            .hidden_title(true);
    }
    #[cfg(not(target_os = "macos"))]
    {
        builder = builder.decorations(false);
    }
    #[cfg(target_os = "windows")]
    {
        builder = builder.shadow(true);
    }

    match builder.build() {
        Ok(window) => {
            configure_main_window_chrome(&window);
            let _ = window.set_focus();
        }
        Err(err) => {
            error!(error = %err, "failed to recreate main window");
        }
    }
}
