#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod commands;
mod commands_artwork;
mod commands_social_saves;
mod commands_storage;
mod deep_links;
mod dev_control;
mod external_sources;
mod gamepad;
mod installer;
mod local_host;
mod metadata;
mod models;
mod souvenirs;
mod state;
mod swarm;
mod tray;
mod trophies_sync;

use std::sync::atomic::Ordering;
use std::time::Duration;

use tauri::{Manager, RunEvent, WindowEvent};
use tracing::warn;
use tracing_subscriber::EnvFilter;

use crate::state::{AppState, emit_if_window_exists, spawn_download_poller};

fn main() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();

    let start_minimized = std::env::args().any(|arg| arg == "--minimized");
    let app_state = AppState::init().expect("failed to initialize Peerdeck application state");
    for arg in std::env::args().skip(1) {
        if let Some(payload) = deep_links::parse_deep_link_arg(&arg) {
            app_state.push_pending_deep_link(payload);
        }
    }

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_process::init())
        .manage(app_state)
        .setup(move |app| {
            app.state::<AppState>().set_app_handle(app.handle().clone());
            app.handle()
                .plugin(tauri_plugin_updater::Builder::new().build())?;
            tray::setup_tray(app.handle())?;
            tray::refresh_tray_recent_games(app.handle());

            if let Some(main_win) = app.get_webview_window("main") {
                tray::configure_main_window_chrome(&main_win);
                if start_minimized {
                    let state = app.state::<AppState>();
                    if state.unload_webview_on_close.load(Ordering::SeqCst) {
                        let _ = main_win.close();
                    } else {
                        let _ = main_win.hide();
                    }
                }
            }

            spawn_download_poller(app.handle().clone());
            gamepad::spawn_gamepad_poller(app.handle().clone());
            dev_control::spawn_if_enabled(app.handle().clone());
            let lan_service = std::sync::Arc::clone(&app.state::<AppState>().lan_discovery);
            tauri::async_runtime::spawn(async move {
                lan_service.run_loop().await;
            });
            let lan_refresh_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let mut interval = tokio::time::interval(Duration::from_secs(15));
                loop {
                    interval.tick().await;
                    let state = lan_refresh_handle.state::<AppState>();
                    state.refresh_lan_discovery_info().await;
                }
            });
            let resume_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let state = resume_handle.state::<AppState>();
                if let Err(err) = state.resume_local_sharing(&resume_handle).await {
                    warn!(error = %err, "startup local sharing resume skipped");
                }
            });
            let auto_sync_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let interval = Duration::from_secs(6 * 3600);
                loop {
                    tokio::time::sleep(interval).await;
                    let state = auto_sync_handle.state::<AppState>();
                    let enabled = state.settings.read().await.auto_sync_external_sources;
                    if !enabled {
                        continue;
                    }
                    let ext_sources = match state.store.list_external_sources() {
                        Ok(list) => list,
                        Err(err) => {
                            warn!(error = %err, "background external source listing failed");
                            continue;
                        }
                    };
                    let mut refreshed_any = false;
                    for ext in ext_sources {
                        if ext.url.starts_with("local://") {
                            continue;
                        }
                        match state.sync_external_source_record(&ext).await {
                            Ok(res) if res.updated => {
                                refreshed_any = true;
                            }
                            Ok(_) => {}
                            Err(err) => {
                                warn!(
                                    source_id = %ext.source_id,
                                    error = %err,
                                    "background external source sync failed"
                                );
                            }
                        }
                    }
                    if refreshed_any && let Ok(views) = state.build_source_views() {
                        emit_if_window_exists(&auto_sync_handle, "sources-updated", views);
                    }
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
            commands_artwork::pick_folder,
            commands_artwork::pick_image_file,
            commands_artwork::pick_json_file,
            commands_artwork::scan_game_folder,
            commands_artwork::scan_games_root,
            commands_artwork::add_local_game,
            commands_artwork::unshare_local_game,
            commands_artwork::stop_seeding_local_game,
            commands_artwork::update_local_game,
            commands_artwork::get_share_info,
            commands_artwork::start_local_sharing,
            commands_artwork::search_artwork,
            commands_artwork::apply_game_artwork,
            commands_artwork::upload_custom_artwork,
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
            commands::set_download_priority,
            commands::get_alternative_mirrors,
            commands::switch_download_mirror,
            commands::pause_download,
            commands::resume_download,
            commands::pause_all_downloads,
            commands::resume_all_downloads,
            commands::move_download_in_queue,
            commands::cancel_download,
            commands::cancel_and_remove_download,
            commands::get_settings,
            commands::update_settings,
            commands::get_daemon_status,
            commands::get_source_swarm_link,
            commands::get_game_swarm_status,
            commands::search_store_catalog,
            commands::get_store_featured_highlights,
            commands::get_store_game_options,
            commands::hydrate_store_metadata,
            commands::refresh_missing_artwork,
            commands::get_store_game_rich_details,
            commands::get_playtime_analytics,
            commands::get_gaming_activity_summary,
            commands::export_peerdeck_backup,
            commands::import_peerdeck_backup,
            commands::install_external_game,
            commands::rescan_installed_game_executable,
            commands::probe_magnet_health,
            commands::inspect_external_torrent_files,
            commands::inspect_local_torrent_file,
            commands::install_local_torrent_file,
            commands::list_compat_runners,
            commands::add_external_sources_bulk,
            commands::import_local_json_source,
            commands::import_local_json_file,
            commands::list_wishlist,
            commands::add_to_wishlist,
            commands::remove_from_wishlist,
            commands::check_game_updates,
            commands::start_game_update,
            commands::take_pending_deep_links,
            commands::get_game_news,
            commands::get_game_completion_time,
            commands::get_source_reputation_report,
            commands::list_activity_feed,
            commands::list_game_sessions,
            commands::get_network_diagnostics,
            commands::run_network_reachability_probe,
            commands_storage::check_install_disk_space,
            commands_storage::get_system_hardware_specs,
            commands_storage::evaluate_game_requirements,
            commands_storage::get_storage_diagnostics,
            commands_storage::clear_peerdeck_temp_cache,
            commands_storage::auto_discover_pc_game_folders,
            commands_storage::list_library_folders,
            commands_storage::add_library_folder,
            commands_storage::remove_library_folder,
            commands_storage::set_default_library_folder,
            commands_storage::move_installed_game,
            commands_storage::open_game_folder,
            commands_storage::verify_all_game_files,
            commands_storage::get_game_properties,
            commands_storage::update_game_properties,
            commands_storage::batch_update_games,
            commands_storage::list_active_upload_peers,
            commands_storage::set_bandwidth_limits,
            commands_storage::get_autostart_enabled,
            commands_storage::set_autostart_enabled,
            commands_storage::list_installed_mods,
            commands_storage::install_local_mod,
            commands_storage::set_local_mod_enabled,
            commands_storage::uninstall_local_mod,
            commands_storage::detect_mod_conflicts,
            commands_storage::reorder_local_mod,
            commands_storage::list_mod_profiles,
            commands_storage::save_mod_profile,
            commands_storage::apply_mod_profile,
            commands_storage::delete_mod_profile,
            commands_storage::pick_mod_file_or_folder,
            commands_storage::pick_torrent_file,
            commands_storage::export_collection_json,
            commands_storage::import_collection_json,
            commands_storage::scan_game_executable_safety,
            commands_storage::get_download_schedule,
            commands_storage::update_download_schedule,
            commands_storage::get_system_power_status,
            commands_storage::cancel_power_action_countdown,
            commands_storage::get_moonlight_status,
            commands_storage::set_default_moonlight_host,
            commands_storage::launch_moonlight_stream,
            commands_storage::get_runtime_metrics,
            commands_storage::optimize_database,
            commands_storage::get_controller_battery_list,
            commands_storage::open_save_folder,
            commands_storage::get_window_chrome_info,
            commands_social_saves::list_save_backups,
            commands_social_saves::sync_game_saves,
            commands_social_saves::list_pending_save_conflicts,
            commands_social_saves::resolve_save_conflict,
            commands_social_saves::restore_save_backup,
            commands_social_saves::inspect_save_backup_diff,
            commands_social_saves::auto_detect_save_folder,
            commands_social_saves::get_game_trophies,
            commands_social_saves::sync_game_trophies,
            commands_social_saves::get_trophy_showcase,
            commands_social_saves::get_friend_trophy_summary,
            commands_social_saves::list_screenshots,
            commands_social_saves::import_screenshot,
            commands_social_saves::delete_screenshot,
            commands_social_saves::list_all_media_gallery,
            commands_social_saves::open_media_item_folder,
            commands_social_saves::list_game_mods,
            commands_social_saves::toggle_game_mod,
            commands_social_saves::get_social_state,
            commands_social_saves::set_display_name,
            commands_social_saves::add_friend,
            commands_social_saves::remove_friend,
            commands_social_saves::create_circle,
            commands_social_saves::join_circle,
            commands_social_saves::leave_circle,
            commands_social_saves::create_circle_invite,
            commands_social_saves::list_friend_chat_messages,
            commands_social_saves::send_friend_chat_message,
            commands_social_saves::mark_friend_chat_read,
            commands_social_saves::get_unread_chat_counts,
            commands_social_saves::list_lan_peers,
            commands_social_saves::connect_lan_peer,
            commands_social_saves::send_game_to_lan_peer,
            commands_social_saves::list_pending_transfer_offers,
            commands_social_saves::accept_transfer_offer,
            commands_social_saves::decline_transfer_offer,
            gamepad::get_gamepad_status,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Peerdeck Tauri application");

    app.run(|app_handle, event| {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        if let RunEvent::Opened { urls } = &event {
            let state = app_handle.state::<AppState>();
            for url in urls {
                if let Some(payload) = deep_links::parse_deep_link_arg(url.as_str()) {
                    state.push_pending_deep_link(payload.clone());
                    emit_if_window_exists(app_handle, "peerdeck-deep-link", payload);
                }
            }
        }
        if let RunEvent::ExitRequested { api, .. } = event {
            let state = app_handle.state::<AppState>();
            if !state.allow_exit.load(Ordering::SeqCst) {
                api.prevent_exit();
            }
        }
    });
}
