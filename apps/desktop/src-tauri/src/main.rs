#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod dev_control;
mod local_host;
mod models;
mod state;
mod tray;

use std::sync::atomic::Ordering;

use tauri::{Manager, RunEvent, WindowEvent};
use tracing::warn;
use tracing_subscriber::EnvFilter;

use crate::state::{AppState, spawn_download_poller};

fn main() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();

    let app_state = AppState::init().expect("failed to initialize Peerdeck application state");

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_process::init())
        .manage(app_state)
        .setup(|app| {
            app.handle()
                .plugin(tauri_plugin_updater::Builder::new().build())?;
            tray::setup_tray(app.handle())?;
            spawn_download_poller(app.handle().clone());
            dev_control::spawn_if_enabled(app.handle().clone());
            let resume_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let state = resume_handle.state::<AppState>();
                if let Err(err) = state.resume_local_sharing(&resume_handle).await {
                    warn!(error = %err, "startup local sharing resume skipped");
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main"
                && let WindowEvent::CloseRequested { api, .. } = event
            {
                let state = window.state::<AppState>();
                if !state.unload_webview_on_close.load(Ordering::SeqCst) {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::pick_folder,
            commands::scan_game_folder,
            commands::add_local_game,
            commands::get_share_info,
            commands::start_local_sharing,
            commands::list_sources,
            commands::add_source_iroh,
            commands::add_source_https,
            commands::add_source_dht,
            commands::remove_source,
            commands::sync_source,
            commands::sync_all_sources,
            commands::list_catalog,
            commands::get_game_detail,
            commands::list_installed_games,
            commands::install_game,
            commands::uninstall_game,
            commands::launch_game,
            commands::verify_game_files,
            commands::list_downloads,
            commands::pause_download,
            commands::resume_download,
            commands::cancel_download,
            commands::get_settings,
            commands::update_settings,
            commands::get_daemon_status,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Peerdeck Tauri application");

    app.run(|app_handle, event| {
        if let RunEvent::ExitRequested { api, .. } = event {
            let state = app_handle.state::<AppState>();
            if !state.allow_exit.load(Ordering::SeqCst) {
                api.prevent_exit();
            }
        }
    });
}
