use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::{Local, Timelike, Utc};
use directories::UserDirs;
use opendepot_runner::{
    DownloadScheduleSettings, InstalledModManifest, LauncherGameEntry, PowerActionMode,
    RunnerError, SystemHardwareSpecs, detect_battery_status, detect_controller_batteries,
    detect_moonlight_client, detect_system_hardware_specs, discover_multi_launcher_games,
    discover_steam_installed_apps, evaluate_requirements, inspect_drive_space,
    inspect_gog_game_dir, install_mod_from_path, move_game_installation, open_in_file_manager,
    reapply_mods_in_order, scan_executable_safety, spawn_moonlight_stream, uninstall_mod,
    validate_moonlight_app_name, validate_moonlight_host, verify_all_files,
};
use opendepot_store::{
    GamePropertiesRecord, InstalledModRecord, LibraryFolderRecord, ModProfileRecord, Store,
    WishlistEntryRecord, clamp_personal_rating, clean_release_title, normalize_game_title,
    validate_play_status,
};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use walkdir::WalkDir;

use crate::autostart;
use crate::commands_social_saves::resolve_save_dir_by_game_id;
use crate::installer::detect_best_game_executable;
use crate::models::{
    AppSettings, CacheCleanupResultView, CollectionExportResult, CollectionImportResult,
    ControllerBatteryView, DatabaseOptimizeResult, DiscoveredPcGameView, DiskSpaceCheckView,
    ExecutableSafetyReportView, GameProperties, HardwareCheckItem, HardwareCompatibilityView,
    InstalledGameView, InstalledModView, LibraryFolderView, ModConflictReportView,
    ModFileConflictView, ModProfileView, MoonlightLaunchResult, MoonlightStatusView,
    PowerActionCountdownEvent, RuntimeMetricsView, StorageDiagnosticsView, SystemHardwareSpecsView,
    SystemPowerStatusView, UploadPeerView, VerifyResult, WindowChromeInfoView,
};
use crate::state::{
    AppState, effective_download_limit_for_settings, emit_if_window_exists, expand_tilde_path,
    map_connection_type, validate_safe_id_segment,
};
use crate::trophies_sync::resolve_local_steam_app_id;

const MAX_DISCOVERED_PC_GAMES: usize = 150;
const MAX_DISCOVERY_SIZE_FILES: usize = 5_000;
const MAX_MOD_ID_PREFIX_LEN: usize = 48;
const MAX_STORAGE_DIAG_ENTRIES: usize = 25_000;
const MAX_STORAGE_DIAG_DEPTH: usize = 6;
const EXTRACT_STAGING_DIR_NAME: &str = ".peerdeck-extract";
const METADATA_CACHE_RETENTION_DAYS: i64 = 14;
const MAX_BATCH_UPDATE_GAMES: usize = 500;
const MAX_BATCH_COLLECTION_NAME_LEN: usize = 64;
const MAX_MOD_PROFILE_NAME_LEN: usize = 64;
const MAX_MOD_PROFILES_PER_GAME: usize = 30;

static LOCAL_MOD_ID_SEQ: AtomicU64 = AtomicU64::new(1);

#[tauri::command]
pub async fn list_library_folders(
    state: State<'_, AppState>,
) -> Result<Vec<LibraryFolderView>, String> {
    state.build_library_folder_views()
}

#[tauri::command]
pub async fn add_library_folder(
    state: State<'_, AppState>,
    label: String,
    path: String,
) -> Result<LibraryFolderView, String> {
    let trimmed_path = path.trim().to_string();
    if trimmed_path.is_empty() {
        return Err("library folder path cannot be empty".to_string());
    }
    let expanded = expand_tilde_path(&trimmed_path);
    std::fs::create_dir_all(&expanded)
        .map_err(|e| format!("unable to create library folder {}: {e}", expanded.display()))?;

    let existing = state
        .store
        .list_library_folders()
        .map_err(|e| e.to_string())?;
    let folder_id = format!("folder-{}", Utc::now().timestamp_millis());
    let clean_label = if label.trim().is_empty() {
        expanded
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| trimmed_path.clone())
    } else {
        label.trim().to_string()
    };

    let record = LibraryFolderRecord {
        folder_id: folder_id.clone(),
        label: clean_label,
        path: expanded.to_string_lossy().to_string(),
        is_default: existing.is_empty(),
        added_at: Utc::now(),
    };
    state
        .store
        .upsert_library_folder(&record)
        .map_err(|e| e.to_string())?;

    let views = state.build_library_folder_views()?;
    views
        .into_iter()
        .find(|v| v.folder_id == folder_id)
        .ok_or_else(|| "newly added library folder not found".to_string())
}

#[tauri::command]
pub async fn remove_library_folder(
    state: State<'_, AppState>,
    folder_id: String,
) -> Result<(), String> {
    let existing = state
        .store
        .list_library_folders()
        .map_err(|e| e.to_string())?;
    if existing.len() <= 1 {
        return Err("cannot remove the last remaining library folder".to_string());
    }
    state
        .store
        .remove_library_folder(&folder_id)
        .map_err(|e| e.to_string())?;
    let remaining = state
        .store
        .list_library_folders()
        .map_err(|e| e.to_string())?;
    if !remaining.iter().any(|f| f.is_default)
        && let Some(first) = remaining.first()
    {
        let _ = state.store.set_default_library_folder(&first.folder_id);
    }
    Ok(())
}

#[tauri::command]
pub async fn set_default_library_folder(
    state: State<'_, AppState>,
    folder_id: String,
) -> Result<Vec<LibraryFolderView>, String> {
    let updated = state
        .store
        .set_default_library_folder(&folder_id)
        .map_err(|e| e.to_string())?;
    if !updated {
        return Err(format!("library folder not found: {folder_id}"));
    }
    let folders = state
        .store
        .list_library_folders()
        .map_err(|e| e.to_string())?;
    if let Some(chosen) = folders.iter().find(|f| f.folder_id == folder_id) {
        let mut cfg = state.settings.read().await.clone();
        cfg.install_dir = chosen.path.clone();
        let _ = state.save_settings(cfg).await;
    }
    state.build_library_folder_views()
}

#[tauri::command]
pub async fn move_installed_game(
    app: AppHandle,
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
    target_folder_id: String,
) -> Result<InstalledGameView, String> {
    let installed = state
        .store
        .get_installed_game(&source_id, &game_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("game is not installed: {game_id}"))?;

    let folders = state
        .store
        .list_library_folders()
        .map_err(|e| e.to_string())?;
    let target_folder = folders
        .into_iter()
        .find(|f| f.folder_id == target_folder_id)
        .ok_or_else(|| format!("target library folder not found: {target_folder_id}"))?;

    validate_safe_id_segment(&installed.game_id)?;
    let src_path = expand_tilde_path(&installed.install_path);
    let dst_path = expand_tilde_path(&target_folder.path).join(&installed.game_id);

    let move_result = tokio::task::spawn_blocking(move || {
        move_game_installation(&src_path, &dst_path)
    })
    .await
    .map_err(|e| format!("move task failed: {e}"))?
    .map_err(|e| format!("failed to move game files: {e}"))?;

    let new_path_str = move_result.new_path.to_string_lossy().to_string();
    state
        .store
        .update_installed_game_path(&source_id, &game_id, &new_path_str)
        .map_err(|e| e.to_string())?;

    let views = state.build_installed_views()?;
    emit_if_window_exists(&app, "library-updated", views.clone());
    views
        .into_iter()
        .find(|v| v.source_id == source_id && v.game_id == game_id)
        .ok_or_else(|| "moved game not found in installed library".to_string())
}

#[tauri::command]
pub async fn open_game_folder(
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
) -> Result<(), String> {
    let installed = state
        .store
        .get_installed_game(&source_id, &game_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("game is not installed: {game_id}"))?;
    let path = expand_tilde_path(&installed.install_path);
    open_in_file_manager(&path).map_err(|e| format!("failed to open game folder: {e}"))
}

#[tauri::command]
pub async fn verify_all_game_files(
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
) -> Result<VerifyResult, String> {
    let installed = state
        .store
        .get_installed_game(&source_id, &game_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("game is not installed: {game_id}"))?;

    let manifest = state
        .store
        .get_manifest(
            &installed.source_id,
            &installed.game_id,
            &installed.version,
            &installed.platform,
        )
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("manifest not found for {game_id}"))?;

    let revocations = state
        .store
        .get_revocations(&source_id)
        .map_err(|e| e.to_string())?;

    let install_path = expand_tilde_path(&installed.install_path);
    let title = installed.title.clone();
    let gid = game_id.clone();

    let result = tokio::task::spawn_blocking(move || {
        verify_all_files(&install_path, &manifest, revocations.as_ref())
    })
    .await
    .map_err(|e| format!("verify task failed: {e}"))?;

    match result {
        Ok(res) => {
            if let Some(reason) = res.revocation_reason {
                return Ok(VerifyResult {
                    game_id: gid,
                    ok: false,
                    files_checked: res.total_files,
                    corrupted_files: Vec::new(),
                    missing_files: Vec::new(),
                    message: format!("Release is revoked: {reason}"),
                });
            }
            let message = if res.ok {
                format!(
                    "Full integrity check verified {} files for {}. All hashes match.",
                    res.verified_files, title
                )
            } else {
                format!(
                    "Verification failed: {} corrupted, {} missing",
                    res.corrupted_files.len(),
                    res.missing_files.len()
                )
            };
            Ok(VerifyResult {
                game_id: gid,
                ok: res.ok,
                files_checked: res.total_files,
                corrupted_files: res.corrupted_files,
                missing_files: res.missing_files,
                message,
            })
        }
        Err(RunnerError::ExecutableNotFound(exec)) => Ok(VerifyResult {
            game_id: gid,
            ok: false,
            files_checked: 0,
            corrupted_files: Vec::new(),
            missing_files: vec![exec.clone()],
            message: format!("Missing game executable: {exec}"),
        }),
        Err(err) => Err(format!("full file verification error: {err}")),
    }
}

#[tauri::command]
pub async fn get_game_properties(
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
) -> Result<GameProperties, String> {
    let installed = state
        .store
        .get_installed_game(&source_id, &game_id)
        .map_err(|e| e.to_string())?;

    let catalog_entry = state
        .store
        .search_catalog("", Some(&source_id), None)
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|item| item.entry.game_id == game_id)
        .map(|item| item.entry);

    let manifest = if let Some(ref inst) = installed {
        state
            .store
            .get_manifest(&source_id, &game_id, &inst.version, &inst.platform)
            .map_err(|e| e.to_string())?
    } else if let Some(ref cat) = catalog_entry {
        state
            .store
            .get_manifest(&source_id, &game_id, &cat.version, &cat.platform)
            .map_err(|e| e.to_string())?
    } else {
        None
    };

    let stored_props = state
        .store
        .get_game_properties(&source_id, &game_id)
        .map_err(|e| e.to_string())?
        .unwrap_or_else(|| GamePropertiesRecord {
            source_id: source_id.clone(),
            game_id: game_id.clone(),
            ..Default::default()
        });

    let title = installed
        .as_ref()
        .map(|g| g.title.clone())
        .or_else(|| manifest.as_ref().map(|m| m.payload.title.clone()))
        .or_else(|| catalog_entry.as_ref().map(|c| c.title.clone()))
        .unwrap_or_else(|| game_id.clone());

    let version = installed
        .as_ref()
        .map(|g| g.version.clone())
        .or_else(|| manifest.as_ref().map(|m| m.payload.version.clone()))
        .or_else(|| catalog_entry.as_ref().map(|c| c.version.clone()))
        .unwrap_or_else(|| "1.0.0".to_string());

    let summary = manifest
        .as_ref()
        .map(|m| m.payload.metadata.summary.clone())
        .or_else(|| catalog_entry.as_ref().map(|c| c.summary.clone()))
        .unwrap_or_default();

    let executable = manifest
        .as_ref()
        .map(|m| m.payload.launch.executable.clone())
        .unwrap_or_default();

    let default_save_folder = stored_props
        .save_dir_override
        .clone()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            manifest.as_ref().and_then(|m| {
                let paths =
                    opendepot_runner::resolve_save_paths(m, crate::state::current_os_name());
                paths.first().map(|p| p.to_string_lossy().to_string())
            })
        })
        .or_else(|| {
            let steam_app_id =
                resolve_local_steam_app_id(&state.store, &source_id, &game_id, &title);
            opendepot_saves::auto_detect_save_folder(
                &game_id,
                &title,
                crate::state::current_os_name(),
                steam_app_id,
            )
            .map(|p| p.to_string_lossy().to_string())
        })
        .unwrap_or_default();

    let raw_cover = stored_props
        .custom_cover_path
        .as_deref()
        .or_else(|| manifest.as_ref().and_then(|m| m.payload.metadata.cover_url.as_deref()))
        .or_else(|| catalog_entry.as_ref().and_then(|c| c.cover_url.as_deref()));

    let raw_hero = stored_props
        .custom_hero_path
        .as_deref()
        .or_else(|| manifest.as_ref().and_then(|m| m.payload.metadata.hero_url.as_deref()))
        .or_else(|| catalog_entry.as_ref().and_then(|c| c.hero_url.as_deref()));

    let source_mirrors: Vec<String> = state
        .store
        .get_source(&source_id)
        .ok()
        .flatten()
        .map(|s| s.document.payload.transports.https_mirrors)
        .unwrap_or_default();

    let is_local_share = state
        .local_host
        .load_local_games()
        .map(|list| list.iter().any(|g| g.game_id == game_id))
        .unwrap_or(false);

    Ok(GameProperties {
        source_id,
        game_id,
        title,
        version,
        summary,
        executable,
        custom_executable: stored_props.custom_executable,
        launch_options: stored_props.launch_args,
        env_vars: format_env_map(&stored_props.env),
        proton_version: stored_props.proton_version,
        save_folder_path: default_save_folder,
        notes: stored_props.note_markdown,
        favorite: stored_props.favorite,
        collections: stored_props.collections,
        cover_url: state.resolve_artwork_display_url_with_mirrors(raw_cover, &source_mirrors),
        hero_url: state.resolve_artwork_display_url_with_mirrors(raw_hero, &source_mirrors),
        is_local_share,
        moonlight_app_name: stored_props.moonlight_app_name,
        play_status: stored_props.play_status,
        personal_rating: stored_props.personal_rating,
    })
}

#[tauri::command]
pub async fn update_game_properties(
    app: AppHandle,
    state: State<'_, AppState>,
    properties: GameProperties,
) -> Result<GameProperties, String> {
    let existing = state
        .store
        .get_game_properties(&properties.source_id, &properties.game_id)
        .map_err(|e| e.to_string())?
        .unwrap_or_else(|| GamePropertiesRecord {
            source_id: properties.source_id.clone(),
            game_id: properties.game_id.clone(),
            ..Default::default()
        });

    let save_dir_override = {
        let trimmed = properties.save_folder_path.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    };

    let custom_executable = properties
        .custom_executable
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    let proton_version = properties
        .proton_version
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string);

    let moonlight_app_name = match properties
        .moonlight_app_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => Some(validate_moonlight_app_name(raw)?),
        None => None,
    };

    let play_status = validate_play_status(&properties.play_status).map_err(|e| e.to_string())?;
    let personal_rating = clamp_personal_rating(properties.personal_rating);

    let record = GamePropertiesRecord {
        source_id: properties.source_id.clone(),
        game_id: properties.game_id.clone(),
        launch_args: properties.launch_options.trim().to_string(),
        env: parse_env_vars(&properties.env_vars),
        custom_executable,
        custom_cover_path: existing.custom_cover_path,
        custom_hero_path: existing.custom_hero_path,
        proton_version,
        save_dir_override,
        favorite: properties.favorite,
        hidden: existing.hidden,
        collections: properties
            .collections
            .iter()
            .map(|c| c.trim().to_string())
            .filter(|c| !c.is_empty())
            .collect(),
        note_markdown: properties.notes.clone(),
        moonlight_app_name,
        play_status,
        personal_rating,
    };

    state
        .store
        .upsert_game_properties(&record)
        .map_err(|e| e.to_string())?;

    let trimmed_title = properties.title.trim();
    if !trimmed_title.is_empty()
        && let Ok(Some(mut inst)) = state
            .store
            .get_installed_game(&properties.source_id, &properties.game_id)
        && inst.title != trimmed_title
    {
        inst.title = trimmed_title.to_string();
        state
            .store
            .upsert_installed_game(&inst)
            .map_err(|e| e.to_string())?;
    }

    if let Ok(views) = state.build_installed_views() {
        emit_if_window_exists(&app, "library-updated", views);
    }

    get_game_properties(state, properties.source_id, properties.game_id).await
}

fn validate_batch_collection_name(raw: Option<String>) -> Result<Option<String>, String> {
    match raw {
        None => Ok(None),
        Some(value) => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return Err("collection name cannot be empty".to_string());
            }
            if trimmed.chars().count() > MAX_BATCH_COLLECTION_NAME_LEN {
                return Err(format!(
                    "collection name cannot exceed {MAX_BATCH_COLLECTION_NAME_LEN} characters"
                ));
            }
            if trimmed.chars().any(char::is_control) {
                return Err("collection name cannot contain control characters".to_string());
            }
            Ok(Some(trimmed.to_string()))
        }
    }
}

pub(crate) fn batch_update_games_in_store(
    store: &Store,
    game_ids: Vec<String>,
    add_collection: Option<String>,
    remove_collection: Option<String>,
    play_status: Option<String>,
    favorite: Option<bool>,
) -> Result<u32, String> {
    if game_ids.len() > MAX_BATCH_UPDATE_GAMES {
        return Err(format!(
            "cannot update more than {MAX_BATCH_UPDATE_GAMES} games in a single batch"
        ));
    }

    let add_col = validate_batch_collection_name(add_collection)?;
    let remove_col = validate_batch_collection_name(remove_collection)?;
    let validated_status = match play_status {
        Some(raw) => Some(validate_play_status(&raw).map_err(|e| e.to_string())?),
        None => None,
    };

    let installed = store.list_installed_games().map_err(|e| e.to_string())?;
    let installed_ids: HashSet<&str> = installed.iter().map(|g| g.game_id.as_str()).collect();

    let mut target_ids = HashSet::with_capacity(game_ids.len());
    for raw_id in game_ids {
        let trimmed = raw_id.trim();
        if trimmed.is_empty() {
            return Err("game_id cannot be empty".to_string());
        }
        if !installed_ids.contains(trimmed) {
            validate_safe_id_segment(trimmed)?;
        }
        target_ids.insert(trimmed.to_string());
    }

    if target_ids.is_empty()
        || (add_col.is_none()
            && remove_col.is_none()
            && validated_status.is_none()
            && favorite.is_none())
    {
        return Ok(0);
    }

    let mut updated_count = 0u32;
    for inst in installed {
        if !target_ids.contains(&inst.game_id) {
            continue;
        }
        let mut props = store
            .get_game_properties(&inst.source_id, &inst.game_id)
            .map_err(|e| e.to_string())?
            .unwrap_or_else(|| GamePropertiesRecord {
                source_id: inst.source_id.clone(),
                game_id: inst.game_id.clone(),
                ..Default::default()
            });

        if let Some(ref col) = add_col
            && !props
                .collections
                .iter()
                .any(|existing| existing.trim().eq_ignore_ascii_case(col))
        {
            props.collections.push(col.clone());
        }
        if let Some(ref col) = remove_col {
            props
                .collections
                .retain(|existing| !existing.trim().eq_ignore_ascii_case(col));
        }
        if let Some(ref status) = validated_status {
            props.play_status = status.clone();
        }
        if let Some(fav) = favorite {
            props.favorite = fav;
        }

        store
            .upsert_game_properties(&props)
            .map_err(|e| e.to_string())?;
        updated_count = updated_count.saturating_add(1);
    }

    Ok(updated_count)
}

#[tauri::command]
pub async fn batch_update_games(
    app: AppHandle,
    state: State<'_, AppState>,
    game_ids: Vec<String>,
    add_collection: Option<String>,
    remove_collection: Option<String>,
    play_status: Option<String>,
    favorite: Option<bool>,
) -> Result<u32, String> {
    let updated = batch_update_games_in_store(
        &state.store,
        game_ids,
        add_collection,
        remove_collection,
        play_status,
        favorite,
    )?;
    if updated > 0
        && let Ok(views) = state.build_installed_views()
    {
        emit_if_window_exists(&app, "library-updated", views);
    }
    Ok(updated)
}

#[tauri::command]
pub async fn list_active_upload_peers(
    state: State<'_, AppState>,
) -> Result<Vec<UploadPeerView>, String> {
    let maybe_node = state.iroh.lock().await.clone();
    let Some(node) = maybe_node else {
        return Ok(Vec::new());
    };
    let active = node.active_upload_peers().await;
    let friends = {
        let social = state.social_store.lock().await;
        social.list_friends()
    };
    let local_games = state.local_host.load_local_games().unwrap_or_default();

    let views = active
        .into_iter()
        .map(|peer| {
            let display_name = friends
                .iter()
                .find(|f| f.node_id == peer.peer_node_id)
                .map(|f| f.display_name.clone())
                .unwrap_or_else(|| {
                    let prefix: String = peer.peer_node_id.chars().take(10).collect();
                    format!("Peer {prefix}")
                });
            let game_title = local_games
                .iter()
                .find(|g| g.game_id == peer.game_id)
                .map(|g| g.title.clone())
                .unwrap_or_else(|| peer.game_id.clone());
            UploadPeerView {
                peer_id: format!("iroh:{}", peer.peer_node_id),
                display_name,
                game_id: peer.game_id,
                game_title,
                connection_type: map_connection_type(&peer.connection_kind),
                upload_speed_bps: peer.speed_bps,
                uploaded_bytes: peer.bytes_sent,
            }
        })
        .collect();
    Ok(views)
}

#[tauri::command]
pub async fn set_bandwidth_limits(
    state: State<'_, AppState>,
    download_kbps: u64,
    upload_kbps: u64,
) -> Result<AppSettings, String> {
    let mut cfg = state.settings.read().await.clone();
    cfg.download_limit_kbps = download_kbps;
    cfg.upload_limit_kbps = upload_kbps;
    state.save_settings(cfg).await
}

#[tauri::command]
pub async fn get_autostart_enabled() -> Result<bool, String> {
    Ok(autostart::is_autostart_enabled())
}

#[tauri::command]
pub async fn set_autostart_enabled(
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<bool, String> {
    autostart::set_autostart_enabled(enabled, true)?;
    let mut cfg = state.settings.read().await.clone();
    cfg.autostart_minimized = enabled;
    let _ = state.save_settings(cfg).await;
    Ok(autostart::is_autostart_enabled())
}

pub fn parse_env_vars(raw: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for part in raw.split(['\n', ';']) {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            let key = k.trim();
            if !key.is_empty() {
                map.insert(key.to_string(), v.trim().to_string());
            }
        }
    }
    map
}

pub fn format_env_map(env: &BTreeMap<String, String>) -> String {
    env.iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn parse_launch_args(raw: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;

    for ch in raw.chars() {
        match quote {
            Some(q) if ch == q => {
                quote = None;
            }
            Some(_) => current.push(ch),
            None if ch == '"' || ch == '\'' => {
                quote = Some(ch);
            }
            None if ch.is_whitespace() => {
                if !current.is_empty() {
                    args.push(std::mem::take(&mut current));
                }
            }
            None => current.push(ch),
        }
    }
    if !current.is_empty() {
        args.push(current);
    }
    args
}

pub fn compute_required_disk_headroom(
    required_bytes: u64,
    needs_extraction_headroom: bool,
) -> u64 {
    if needs_extraction_headroom {
        required_bytes.saturating_add(required_bytes / 4)
    } else {
        required_bytes
    }
}

fn normalize_comparable_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let expanded = expand_tilde_path(trimmed);
    let replaced = expanded.to_string_lossy().replace('\\', "/");
    let stripped = replaced.trim_end_matches('/');
    if stripped.is_empty() {
        "/".to_string()
    } else {
        stripped.to_ascii_lowercase()
    }
}

pub fn select_suggested_library_folder<'a>(
    folders: &'a [LibraryFolderView],
    target_dir: &str,
    target_folder_id: Option<&str>,
    headroom_bytes: u64,
) -> Option<&'a LibraryFolderView> {
    let target_norm = normalize_comparable_path(target_dir);
    folders
        .iter()
        .filter(|folder| {
            if let Some(tid) = target_folder_id
                && folder.folder_id == tid
            {
                return false;
            }
            let folder_norm = normalize_comparable_path(&folder.path);
            if !target_norm.is_empty() && folder_norm == target_norm {
                return false;
            }
            folder.free_bytes >= headroom_bytes
        })
        .max_by(|a, b| {
            a.free_bytes
                .cmp(&b.free_bytes)
                .then_with(|| b.folder_id.cmp(&a.folder_id))
        })
}

#[tauri::command]
pub async fn check_install_disk_space(
    state: State<'_, AppState>,
    target_folder_id: Option<String>,
    target_dir: Option<String>,
    required_bytes: u64,
    needs_extraction_headroom: Option<bool>,
) -> Result<DiskSpaceCheckView, String> {
    let default_install_dir = {
        let cfg = state.settings.read().await;
        cfg.install_dir.clone()
    };
    let install_root = match target_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw_dir) => expand_tilde_path(raw_dir),
        None => resolve_target_install_root(
            &state,
            &default_install_dir,
            target_folder_id.as_deref(),
        ),
    };
    let target_dir_str = install_root.to_string_lossy().to_string();
    let root_for_probe = install_root.clone();
    let (total_bytes, free_bytes) =
        tokio::task::spawn_blocking(move || inspect_drive_space(&root_for_probe))
            .await
            .map_err(|e| format!("disk space check task failed: {e}"))?;

    let headroom_bytes =
        compute_required_disk_headroom(required_bytes, needs_extraction_headroom.unwrap_or(false));
    let recommended_bytes = required_bytes
        .saturating_add(required_bytes / 3)
        .max(headroom_bytes);
    if total_bytes == 0 {
        return Ok(DiskSpaceCheckView {
            free_bytes: 0,
            required_bytes,
            recommended_bytes,
            has_enough_space: true,
            warning_message: None,
            headroom_bytes,
            suggested_folder_id: None,
            suggested_folder_label: None,
            suggested_folder_free_bytes: None,
        });
    }

    let sufficient = free_bytes >= headroom_bytes;
    let shortfall_bytes = headroom_bytes.saturating_sub(free_bytes);
    let (suggested_folder_id, suggested_folder_label, suggested_folder_free_bytes) =
        if !sufficient {
            let folders = state.build_library_folder_views().unwrap_or_default();
            match select_suggested_library_folder(
                &folders,
                &target_dir_str,
                target_folder_id.as_deref(),
                headroom_bytes,
            ) {
                Some(best) => (
                    Some(best.folder_id.clone()),
                    Some(best.label.clone()),
                    Some(best.free_bytes),
                ),
                None => (None, None, None),
            }
        } else {
            (None, None, None)
        };

    let warning_message = if !sufficient {
        if let (Some(label), Some(alt_free)) =
            (&suggested_folder_label, suggested_folder_free_bytes)
        {
            Some(format!(
                "Not enough free disk space: {} available, {} required ({} short). {} has {} free.",
                format_storage_bytes(free_bytes),
                format_storage_bytes(headroom_bytes),
                format_storage_bytes(shortfall_bytes),
                label,
                format_storage_bytes(alt_free),
            ))
        } else {
            Some(format!(
                "Not enough free disk space: {} available, {} required ({} short).",
                format_storage_bytes(free_bytes),
                format_storage_bytes(headroom_bytes),
                format_storage_bytes(shortfall_bytes),
            ))
        }
    } else if free_bytes < recommended_bytes {
        Some(format!(
            "Low disk space headroom: {} available, {} recommended for archive extraction and temporary files.",
            format_storage_bytes(free_bytes),
            format_storage_bytes(recommended_bytes),
        ))
    } else {
        None
    };

    Ok(DiskSpaceCheckView {
        free_bytes,
        required_bytes,
        recommended_bytes,
        has_enough_space: sufficient,
        warning_message,
        headroom_bytes,
        suggested_folder_id,
        suggested_folder_label,
        suggested_folder_free_bytes,
    })
}

fn format_storage_bytes(bytes: u64) -> String {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    if bytes as f64 >= GIB {
        format!("{:.2} GB", bytes as f64 / GIB)
    } else if bytes as f64 >= MIB {
        format!("{:.1} MB", bytes as f64 / MIB)
    } else {
        format!("{} B", bytes)
    }
}

pub fn resolve_target_install_root(
    state: &AppState,
    default_install_dir: &str,
    target_folder_id: Option<&str>,
) -> std::path::PathBuf {
    if let Some(folder_id) = target_folder_id
        && let Ok(folders) = state.store.list_library_folders()
        && let Some(folder) = folders.into_iter().find(|f| f.folder_id == folder_id)
    {
        return expand_tilde_path(&folder.path);
    }
    if let Ok(folders) = state.store.list_library_folders()
        && let Some(default_folder) = folders.into_iter().find(|f| f.is_default)
    {
        return expand_tilde_path(&default_folder.path);
    }
    let _ = Path::new(default_install_dir);
    expand_tilde_path(default_install_dir)
}

fn add_existing_discovery_root(
    roots: &mut Vec<(PathBuf, String)>,
    seen: &mut HashSet<PathBuf>,
    path: PathBuf,
    hint: &str,
) {
    let is_real_dir = std::fs::symlink_metadata(&path)
        .map(|m| m.is_dir() && !m.file_type().is_symlink())
        .unwrap_or(false);
    if !is_real_dir {
        return;
    }
    let canonical = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    if seen.insert(canonical) {
        roots.push((path, hint.to_string()));
    }
}

fn collect_pc_game_library_roots(library_folders: &[LibraryFolderRecord]) -> Vec<(PathBuf, String)> {
    let mut roots = Vec::new();
    let mut seen = HashSet::new();

    #[cfg(target_os = "windows")]
    {
        for drive in 'C'..='Z' {
            let drive_root = PathBuf::from(format!("{drive}:\\"));
            if !drive_root.exists() {
                continue;
            }
            add_existing_discovery_root(
                &mut roots,
                &mut seen,
                drive_root.join("Games"),
                "Games Folder",
            );
            add_existing_discovery_root(
                &mut roots,
                &mut seen,
                drive_root.join("PC Games"),
                "Games Folder",
            );
            add_existing_discovery_root(
                &mut roots,
                &mut seen,
                drive_root
                    .join("SteamLibrary")
                    .join("steamapps")
                    .join("common"),
                "Steam",
            );
            add_existing_discovery_root(
                &mut roots,
                &mut seen,
                drive_root
                    .join("Program Files (x86)")
                    .join("Steam")
                    .join("steamapps")
                    .join("common"),
                "Steam",
            );
            add_existing_discovery_root(
                &mut roots,
                &mut seen,
                drive_root.join("GOG Games"),
                "GOG",
            );
            add_existing_discovery_root(
                &mut roots,
                &mut seen,
                drive_root.join("Program Files").join("Epic Games"),
                "Epic",
            );
            add_existing_discovery_root(
                &mut roots,
                &mut seen,
                drive_root.join("Epic Games"),
                "Epic",
            );
        }
    }

    #[cfg(target_os = "macos")]
    {
        add_existing_discovery_root(
            &mut roots,
            &mut seen,
            expand_tilde_path("~/Games"),
            "Games Folder",
        );
        add_existing_discovery_root(
            &mut roots,
            &mut seen,
            expand_tilde_path("~/Library/Application Support/Steam/steamapps/common"),
            "Steam",
        );
    }

    #[cfg(target_os = "linux")]
    {
        add_existing_discovery_root(
            &mut roots,
            &mut seen,
            expand_tilde_path("~/Games"),
            "Games Folder",
        );
        add_existing_discovery_root(
            &mut roots,
            &mut seen,
            expand_tilde_path("~/.steam/steam/steamapps/common"),
            "Steam",
        );
        add_existing_discovery_root(
            &mut roots,
            &mut seen,
            expand_tilde_path("~/.local/share/Steam/steamapps/common"),
            "Steam",
        );
    }

    for folder in library_folders {
        add_existing_discovery_root(
            &mut roots,
            &mut seen,
            expand_tilde_path(&folder.path),
            "Games Folder",
        );
    }

    roots
}

fn is_skipped_discovery_folder(dir_name: &str) -> bool {
    let trimmed = dir_name.trim();
    if trimmed.is_empty() || trimmed.starts_with('.') {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "steamworks shared"
            | "_commonredist"
            | "commonredist"
            | "directx"
            | "vcredist"
            | "redist"
            | "steam controller configs"
    ) || lower.starts_with("proton")
        || lower.starts_with("steamlinuxruntime")
        || lower.starts_with("steam linux runtime")
}

fn compute_bounded_dir_size(dir: &Path, max_files: usize) -> u64 {
    let mut total_bytes = 0u64;
    let mut file_count = 0usize;
    for entry in WalkDir::new(dir)
        .follow_links(false)
        .into_iter()
        .flatten()
    {
        if entry.path_is_symlink() || !entry.file_type().is_file() {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            total_bytes = total_bytes.saturating_add(meta.len());
        }
        file_count += 1;
        if file_count >= max_files {
            break;
        }
    }
    total_bytes
}

fn add_existing_steam_root(roots: &mut Vec<PathBuf>, seen: &mut HashSet<PathBuf>, path: PathBuf) {
    let is_real_dir = std::fs::symlink_metadata(&path)
        .map(|m| m.is_dir() && !m.file_type().is_symlink())
        .unwrap_or(false);
    if !is_real_dir {
        return;
    }
    let canonical = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    if seen.insert(canonical) {
        roots.push(path);
    }
}

pub(crate) fn collect_steam_vdf_roots(library_folders: &[LibraryFolderRecord]) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut seen = HashSet::new();

    #[cfg(target_os = "windows")]
    {
        for drive in 'C'..='Z' {
            let drive_root = PathBuf::from(format!("{drive}:\\"));
            if !drive_root.exists() {
                continue;
            }
            add_existing_steam_root(
                &mut roots,
                &mut seen,
                drive_root.join("Program Files (x86)").join("Steam"),
            );
            add_existing_steam_root(
                &mut roots,
                &mut seen,
                drive_root.join("Program Files").join("Steam"),
            );
            add_existing_steam_root(&mut roots, &mut seen, drive_root.join("Steam"));
            add_existing_steam_root(&mut roots, &mut seen, drive_root.join("SteamLibrary"));
        }
    }

    #[cfg(target_os = "macos")]
    {
        add_existing_steam_root(
            &mut roots,
            &mut seen,
            expand_tilde_path("~/Library/Application Support/Steam"),
        );
    }

    #[cfg(target_os = "linux")]
    {
        add_existing_steam_root(&mut roots, &mut seen, expand_tilde_path("~/.steam/steam"));
        add_existing_steam_root(
            &mut roots,
            &mut seen,
            expand_tilde_path("~/.local/share/Steam"),
        );
        add_existing_steam_root(
            &mut roots,
            &mut seen,
            expand_tilde_path("~/.var/app/com.valvesoftware.Steam/.local/share/Steam"),
        );
    }

    for folder in library_folders {
        let expanded = expand_tilde_path(&folder.path);
        if expanded.join("steamapps").is_dir() {
            add_existing_steam_root(&mut roots, &mut seen, expanded);
        }
    }

    roots
}

fn resolve_verified_rel_executable(
    install_dir: &Path,
    canonical_dir: &Path,
    rel_opt: Option<&str>,
) -> Option<String> {
    let rel = rel_opt?.trim();
    if rel.is_empty() {
        return None;
    }
    let candidate = install_dir.join(rel);
    let meta = std::fs::symlink_metadata(&candidate).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return None;
    }
    let canonical_candidate = std::fs::canonicalize(&candidate).ok()?;
    if !canonical_candidate.starts_with(canonical_dir) {
        return None;
    }
    Some(rel.to_string())
}

fn normalize_launcher_source_label(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "steam" => "Steam".to_string(),
        "epic" => "Epic".to_string(),
        "gog" => "GOG".to_string(),
        "heroic" => "Heroic".to_string(),
        "lutris" => "Lutris".to_string(),
        _ => "Local".to_string(),
    }
}

#[cfg(test)]
fn discover_pc_game_folders_with_steam(
    steam_roots: &[PathBuf],
    roots: Vec<(PathBuf, String)>,
    installed_canonical_paths: &HashSet<PathBuf>,
) -> Vec<DiscoveredPcGameView> {
    discover_pc_game_folders_with_launchers(steam_roots, &[], roots, installed_canonical_paths)
}

fn discover_pc_game_folders_with_launchers(
    steam_roots: &[PathBuf],
    multi_launcher_games: &[LauncherGameEntry],
    roots: Vec<(PathBuf, String)>,
    installed_canonical_paths: &HashSet<PathBuf>,
) -> Vec<DiscoveredPcGameView> {
    let mut seen_game_dirs: HashSet<PathBuf> = installed_canonical_paths.clone();
    let mut discovered = Vec::new();

    if !steam_roots.is_empty() {
        let steam_apps = discover_steam_installed_apps(steam_roots);
        for app in steam_apps {
            if discovered.len() >= MAX_DISCOVERED_PC_GAMES {
                break;
            }
            let install_dir = PathBuf::from(&app.full_install_path);
            let is_real_dir = std::fs::symlink_metadata(&install_dir)
                .map(|m| m.is_dir() && !m.file_type().is_symlink())
                .unwrap_or(false);
            if !is_real_dir {
                continue;
            }
            let canonical_dir =
                std::fs::canonicalize(&install_dir).unwrap_or_else(|_| install_dir.clone());
            if !seen_game_dirs.insert(canonical_dir) {
                continue;
            }
            let detected = detect_best_game_executable(&install_dir, &app.name);
            let Some(executable) = detected.relative_path.filter(|_| !detected.is_installer) else {
                continue;
            };
            let size_bytes = if app.size_on_disk > 0 {
                app.size_on_disk
            } else {
                compute_bounded_dir_size(&install_dir, MAX_DISCOVERY_SIZE_FILES)
            };
            discovered.push(DiscoveredPcGameView {
                title: app.name,
                folder_path: app.full_install_path,
                executable,
                size_bytes,
                launcher_hint: "Steam".to_string(),
                launcher_source: "Steam".to_string(),
                steam_app_id: Some(app.app_id),
                playtime_seconds: app.playtime_seconds,
            });
        }
    }

    for entry in multi_launcher_games {
        if discovered.len() >= MAX_DISCOVERED_PC_GAMES {
            break;
        }
        let is_real_dir = std::fs::symlink_metadata(&entry.install_dir)
            .map(|m| m.is_dir() && !m.file_type().is_symlink())
            .unwrap_or(false);
        if !is_real_dir {
            continue;
        }
        let canonical_dir =
            std::fs::canonicalize(&entry.install_dir).unwrap_or_else(|_| entry.install_dir.clone());
        if !seen_game_dirs.insert(canonical_dir.clone()) {
            continue;
        }
        let executable = resolve_verified_rel_executable(
            &entry.install_dir,
            &canonical_dir,
            entry.executable_rel.as_deref(),
        )
        .or_else(|| {
            let detected = detect_best_game_executable(&entry.install_dir, &entry.title);
            detected.relative_path.filter(|_| !detected.is_installer)
        });
        let Some(executable) = executable else {
            continue;
        };
        let size_bytes = compute_bounded_dir_size(&entry.install_dir, MAX_DISCOVERY_SIZE_FILES);
        let source_label = normalize_launcher_source_label(&entry.launcher_source);
        discovered.push(DiscoveredPcGameView {
            title: entry.title.clone(),
            folder_path: entry.install_dir.to_string_lossy().to_string(),
            executable,
            size_bytes,
            launcher_hint: source_label.clone(),
            launcher_source: source_label,
            steam_app_id: None,
            playtime_seconds: None,
        });
    }

    for (root, launcher_hint) in roots {
        if discovered.len() >= MAX_DISCOVERED_PC_GAMES {
            break;
        }
        let Ok(read_dir) = std::fs::read_dir(&root) else {
            continue;
        };
        let mut subdirs: Vec<PathBuf> = read_dir
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| {
                std::fs::symlink_metadata(p)
                    .map(|m| m.is_dir() && !m.file_type().is_symlink())
                    .unwrap_or(false)
            })
            .collect();
        subdirs.sort();

        for subdir in subdirs {
            if discovered.len() >= MAX_DISCOVERED_PC_GAMES {
                break;
            }
            let Some(dir_name) = subdir
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_string)
            else {
                continue;
            };
            if is_skipped_discovery_folder(&dir_name) {
                continue;
            }
            let canonical_subdir =
                std::fs::canonicalize(&subdir).unwrap_or_else(|_| subdir.clone());
            if !seen_game_dirs.insert(canonical_subdir.clone()) {
                continue;
            }

            if let Some(gog_entry) = inspect_gog_game_dir(&subdir) {
                let executable = resolve_verified_rel_executable(
                    &subdir,
                    &canonical_subdir,
                    gog_entry.executable_rel.as_deref(),
                )
                .or_else(|| {
                    let detected = detect_best_game_executable(&subdir, &gog_entry.title);
                    detected.relative_path.filter(|_| !detected.is_installer)
                });
                let Some(executable) = executable else {
                    continue;
                };
                let size_bytes = compute_bounded_dir_size(&subdir, MAX_DISCOVERY_SIZE_FILES);
                discovered.push(DiscoveredPcGameView {
                    title: gog_entry.title,
                    folder_path: subdir.to_string_lossy().to_string(),
                    executable,
                    size_bytes,
                    launcher_hint: "GOG".to_string(),
                    launcher_source: "GOG".to_string(),
                    steam_app_id: None,
                    playtime_seconds: None,
                });
                continue;
            }

            let detected = detect_best_game_executable(&subdir, &dir_name);
            let Some(executable) = detected.relative_path.filter(|_| !detected.is_installer) else {
                continue;
            };
            let size_bytes = compute_bounded_dir_size(&subdir, MAX_DISCOVERY_SIZE_FILES);
            let cleaned = clean_release_title(&dir_name);
            let title = if cleaned.is_empty() {
                dir_name
            } else {
                cleaned
            };
            discovered.push(DiscoveredPcGameView {
                title,
                folder_path: subdir.to_string_lossy().to_string(),
                executable,
                size_bytes,
                launcher_hint: launcher_hint.clone(),
                launcher_source: "Local".to_string(),
                steam_app_id: None,
                playtime_seconds: None,
            });
        }
    }

    discovered.sort_by(|a, b| {
        a.title
            .to_ascii_lowercase()
            .cmp(&b.title.to_ascii_lowercase())
            .then_with(|| a.folder_path.cmp(&b.folder_path))
    });
    discovered
}

#[tauri::command]
pub async fn auto_discover_pc_game_folders(
    state: State<'_, AppState>,
) -> Result<Vec<DiscoveredPcGameView>, String> {
    let library_folders = state
        .store
        .list_library_folders()
        .map_err(|e| e.to_string())?;
    let installed_games = state
        .store
        .list_installed_games()
        .map_err(|e| e.to_string())?;

    let installed_paths: HashSet<PathBuf> = installed_games
        .into_iter()
        .map(|g| {
            let expanded = expand_tilde_path(&g.install_path);
            std::fs::canonicalize(&expanded).unwrap_or(expanded)
        })
        .collect();

    tokio::task::spawn_blocking(move || {
        let steam_roots = collect_steam_vdf_roots(&library_folders);
        let multi_launcher_games = discover_multi_launcher_games();
        let roots = collect_pc_game_library_roots(&library_folders);
        discover_pc_game_folders_with_launchers(
            &steam_roots,
            &multi_launcher_games,
            roots,
            &installed_paths,
        )
    })
    .await
    .map_err(|e| format!("pc game auto-discovery task failed: {e}"))
}

fn derive_clean_mod_id(name: &str) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
        if slug.len() >= MAX_MOD_ID_PREFIX_LEN {
            break;
        }
    }
    let trimmed = slug.trim_matches('-');
    let prefix = if trimmed.is_empty() { "mod" } else { trimmed };
    let seq = LOCAL_MOD_ID_SEQ.fetch_add(1, Ordering::Relaxed);
    let now_nanos = Utc::now().timestamp_nanos_opt().unwrap_or(0);
    let seed = format!("{prefix}:{now_nanos}:{seq}:{}", std::process::id());
    let digest = blake3::hash(seed.as_bytes()).to_hex();
    let suffix = &digest.as_str()[..8];
    format!("{prefix}-{suffix}")
}

fn read_mod_file_count(install_dir: Option<&Path>, mod_id: &str) -> usize {
    let Some(root) = install_dir else {
        return 0;
    };
    let manifest_path = root
        .join(".peerdeck-mods")
        .join("manifests")
        .join(format!("{mod_id}.json"));
    let Ok(raw) = std::fs::read(&manifest_path) else {
        return 0;
    };
    serde_json::from_slice::<InstalledModManifest>(&raw)
        .map(|m| m.files.len())
        .unwrap_or(0)
}

fn build_installed_mod_views(
    state: &AppState,
    source_id: &str,
    game_id: &str,
) -> Result<Vec<InstalledModView>, String> {
    let records = state
        .store
        .list_installed_mods(source_id, game_id)
        .map_err(|e| e.to_string())?;
    let install_dir = state
        .store
        .get_installed_game(source_id, game_id)
        .ok()
        .flatten()
        .map(|g| expand_tilde_path(&g.install_path));

    let mut views: Vec<InstalledModView> = records
        .into_iter()
        .map(|rec| {
            let file_count = read_mod_file_count(install_dir.as_deref(), &rec.mod_id);
            InstalledModView {
                source_id: rec.source_id,
                game_id: rec.game_id,
                mod_id: rec.mod_id,
                name: rec.name,
                version: rec.version,
                target_subdir: rec.target_subdir,
                enabled: rec.enabled,
                install_path: rec.install_path,
                file_count,
                load_order: rec.load_order,
            }
        })
        .collect();
    views.sort_by(|a, b| {
        a.load_order
            .cmp(&b.load_order)
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
            .then_with(|| a.mod_id.cmp(&b.mod_id))
    });
    Ok(views)
}

#[tauri::command]
pub async fn list_installed_mods(
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
) -> Result<Vec<InstalledModView>, String> {
    build_installed_mod_views(&state, &source_id, &game_id)
}

#[tauri::command]
pub async fn install_local_mod(
    app: AppHandle,
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
    mod_path: String,
    name: Option<String>,
    target_subdir: Option<String>,
) -> Result<InstalledModView, String> {
    let trimmed_path = mod_path.trim();
    if trimmed_path.is_empty() {
        return Err("mod path cannot be empty".to_string());
    }
    let installed = state
        .store
        .get_installed_game(&source_id, &game_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("game is not installed: {game_id}"))?;

    let install_dir = expand_tilde_path(&installed.install_path);
    let source_path = expand_tilde_path(trimmed_path);

    let mod_name = name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            source_path
                .file_stem()
                .and_then(|s| s.to_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
        .unwrap_or_else(|| "Local Mod".to_string());

    let mod_id = derive_clean_mod_id(&mod_name);
    let subdir = target_subdir
        .as_deref()
        .map(str::trim)
        .unwrap_or("")
        .replace('\\', "/");

    let install_dir_for_task = install_dir.clone();
    let mod_id_for_task = mod_id.clone();
    let mod_name_for_task = mod_name.clone();
    let subdir_for_task = subdir.clone();

    let manifest = tokio::task::spawn_blocking(move || {
        install_mod_from_path(
            &install_dir_for_task,
            &source_path,
            &mod_id_for_task,
            &mod_name_for_task,
            &subdir_for_task,
        )
    })
    .await
    .map_err(|e| format!("mod install task failed: {e}"))?
    .map_err(|e| format!("failed to install mod: {e}"))?;

    let target_install_path = if manifest.target_subdir.is_empty() {
        install_dir
    } else {
        install_dir.join(&manifest.target_subdir)
    }
    .to_string_lossy()
    .to_string();

    let existing_mods = state
        .store
        .list_installed_mods(&source_id, &game_id)
        .map_err(|e| e.to_string())?;
    let load_order = existing_mods
        .iter()
        .map(|m| m.load_order)
        .max()
        .map(|max_order| max_order.saturating_add(1))
        .unwrap_or(0);

    let record = InstalledModRecord {
        source_id: source_id.clone(),
        game_id: game_id.clone(),
        mod_id: manifest.mod_id.clone(),
        name: manifest.name.clone(),
        version: "local".to_string(),
        target_subdir: manifest.target_subdir.clone(),
        enabled: true,
        install_path: target_install_path.clone(),
        load_order,
    };
    state
        .store
        .upsert_installed_mod(&record)
        .map_err(|e| e.to_string())?;
    let _ = state.store.record_activity_event(
        "mod_installed",
        Some(&game_id),
        &installed.title,
        &format!("Installed mod {}", manifest.name),
    );
    if let Ok(views) = state.build_installed_views() {
        emit_if_window_exists(&app, "library-updated", views);
    }

    Ok(InstalledModView {
        source_id,
        game_id,
        mod_id: manifest.mod_id,
        name: manifest.name,
        version: record.version,
        target_subdir: manifest.target_subdir,
        enabled: true,
        install_path: target_install_path,
        file_count: manifest.files.len(),
        load_order,
    })
}

#[tauri::command]
pub async fn set_local_mod_enabled(
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
    mod_id: String,
    enabled: bool,
) -> Result<Vec<InstalledModView>, String> {
    let installed = state
        .store
        .get_installed_game(&source_id, &game_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("game is not installed: {game_id}"))?;

    let mods = state
        .store
        .list_installed_mods(&source_id, &game_id)
        .map_err(|e| e.to_string())?;
    if !mods.iter().any(|m| m.mod_id == mod_id) {
        return Err(format!("mod not found: {mod_id}"));
    }

    let prev_enabled_in_order: Vec<String> = mods
        .iter()
        .filter(|m| m.enabled)
        .map(|m| m.mod_id.clone())
        .collect();
    let next_enabled_in_order: Vec<String> = mods
        .iter()
        .filter(|m| if m.mod_id == mod_id { enabled } else { m.enabled })
        .map(|m| m.mod_id.clone())
        .collect();

    if prev_enabled_in_order != next_enabled_in_order {
        let install_dir = expand_tilde_path(&installed.install_path);
        tokio::task::spawn_blocking(move || {
            reapply_mods_in_order(&install_dir, &prev_enabled_in_order, &next_enabled_in_order)
        })
        .await
        .map_err(|e| format!("mod toggle task failed: {e}"))?
        .map_err(|e| format!("failed to toggle mod: {e}"))?;
    }

    state
        .store
        .set_mod_enabled(&source_id, &game_id, &mod_id, enabled)
        .map_err(|e| e.to_string())?;

    build_installed_mod_views(&state, &source_id, &game_id)
}

#[tauri::command]
pub async fn uninstall_local_mod(
    app: AppHandle,
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
    mod_id: String,
) -> Result<Vec<InstalledModView>, String> {
    let installed = state
        .store
        .get_installed_game(&source_id, &game_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("game is not installed: {game_id}"))?;

    let mods = state
        .store
        .list_installed_mods(&source_id, &game_id)
        .map_err(|e| e.to_string())?;
    let prev_enabled_in_order: Vec<String> = mods
        .iter()
        .filter(|m| m.enabled)
        .map(|m| m.mod_id.clone())
        .collect();
    let needs_reapply =
        prev_enabled_in_order.len() > 1 && prev_enabled_in_order.iter().any(|id| id == &mod_id);
    let next_enabled_in_order: Vec<String> = prev_enabled_in_order
        .iter()
        .filter(|id| id.as_str() != mod_id)
        .cloned()
        .collect();

    let install_dir = expand_tilde_path(&installed.install_path);
    let mod_id_for_task = mod_id.clone();

    tokio::task::spawn_blocking(move || {
        if needs_reapply {
            reapply_mods_in_order(&install_dir, &prev_enabled_in_order, &next_enabled_in_order)?;
        }
        uninstall_mod(&install_dir, &mod_id_for_task)
    })
    .await
    .map_err(|e| format!("mod uninstall task failed: {e}"))?
    .map_err(|e| format!("failed to uninstall mod: {e}"))?;

    state
        .store
        .remove_installed_mod(&source_id, &game_id, &mod_id)
        .map_err(|e| e.to_string())?;
    if let Ok(views) = state.build_installed_views() {
        emit_if_window_exists(&app, "library-updated", views);
    }

    build_installed_mod_views(&state, &source_id, &game_id)
}

fn compute_reordered_mod_ids(
    current_order: &[String],
    mod_id: &str,
    direction: &str,
) -> Result<(Vec<String>, bool), String> {
    let dir = direction.trim().to_ascii_lowercase();
    if dir != "up" && dir != "down" {
        return Err(format!(
            "invalid reorder direction '{direction}': expected 'up' or 'down'"
        ));
    }
    let Some(idx) = current_order.iter().position(|id| id == mod_id) else {
        return Err(format!("mod not found: {mod_id}"));
    };
    let mut next = current_order.to_vec();
    if dir == "up" {
        if idx == 0 {
            return Ok((next, false));
        }
        next.swap(idx - 1, idx);
        Ok((next, true))
    } else {
        if idx + 1 >= next.len() {
            return Ok((next, false));
        }
        next.swap(idx, idx + 1);
        Ok((next, true))
    }
}

fn validate_mod_profile_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("mod profile name cannot be empty".to_string());
    }
    if trimmed.chars().count() > MAX_MOD_PROFILE_NAME_LEN {
        return Err(format!(
            "mod profile name cannot exceed {MAX_MOD_PROFILE_NAME_LEN} characters"
        ));
    }
    if trimmed.chars().any(char::is_control) {
        return Err("mod profile name cannot contain control characters".to_string());
    }
    Ok(trimmed.to_string())
}

fn derive_mod_profile_id(name: &str) -> String {
    let mut prefix = String::new();
    let mut prev_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            prefix.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !prefix.is_empty() {
            prefix.push('-');
            prev_dash = true;
        }
        if prefix.len() >= 36 {
            break;
        }
    }
    let prefix = prefix.trim_matches('-');
    let prefix = if prefix.is_empty() { "profile" } else { prefix };
    let seq = LOCAL_MOD_ID_SEQ.fetch_add(1, Ordering::Relaxed);
    let now_nanos = Utc::now().timestamp_nanos_opt().unwrap_or(0);
    let seed = format!("{prefix}:{now_nanos}:{seq}:{}", std::process::id());
    let digest = blake3::hash(seed.as_bytes()).to_hex();
    let suffix = &digest.as_str()[..8];
    format!("prof-{prefix}-{suffix}")
}

fn mod_profile_to_view(record: ModProfileRecord) -> ModProfileView {
    ModProfileView {
        profile_id: record.profile_id,
        source_id: record.source_id,
        game_id: record.game_id,
        name: record.name,
        enabled_mod_ids: record.enabled_mod_ids,
        mod_order: record.mod_order,
        updated_at: record.updated_at.to_rfc3339(),
    }
}

fn save_mod_profile_in_store(
    store: &Store,
    source_id: &str,
    game_id: &str,
    name: &str,
) -> Result<ModProfileView, String> {
    let clean_name = validate_mod_profile_name(name)?;
    let existing_profiles = store
        .list_mod_profiles(source_id, game_id)
        .map_err(|e| e.to_string())?;
    let existing_match = existing_profiles
        .iter()
        .find(|p| p.name.trim().eq_ignore_ascii_case(&clean_name));

    if existing_match.is_none() && existing_profiles.len() >= MAX_MOD_PROFILES_PER_GAME {
        return Err(format!(
            "maximum of {MAX_MOD_PROFILES_PER_GAME} mod profiles per game reached"
        ));
    }

    let mods = store
        .list_installed_mods(source_id, game_id)
        .map_err(|e| e.to_string())?;
    let mod_order: Vec<String> = mods.iter().map(|m| m.mod_id.clone()).collect();
    let enabled_mod_ids: Vec<String> = mods
        .iter()
        .filter(|m| m.enabled)
        .map(|m| m.mod_id.clone())
        .collect();

    let profile_id = existing_match
        .map(|p| p.profile_id.clone())
        .unwrap_or_else(|| derive_mod_profile_id(&clean_name));

    let record = ModProfileRecord {
        profile_id,
        source_id: source_id.to_string(),
        game_id: game_id.to_string(),
        name: clean_name,
        enabled_mod_ids,
        mod_order,
        updated_at: Utc::now(),
    };

    store
        .upsert_mod_profile(&record)
        .map_err(|e| e.to_string())?;

    Ok(mod_profile_to_view(record))
}

#[tauri::command]
pub async fn detect_mod_conflicts(
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
) -> Result<ModConflictReportView, String> {
    let installed = state
        .store
        .get_installed_game(&source_id, &game_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("game is not installed: {game_id}"))?;

    let mods = state
        .store
        .list_installed_mods(&source_id, &game_id)
        .map_err(|e| e.to_string())?;
    let ordered_mods: Vec<(String, String, bool)> = mods
        .into_iter()
        .map(|m| (m.mod_id, m.name, m.enabled))
        .collect();

    let install_dir = expand_tilde_path(&installed.install_path);
    let report = tokio::task::spawn_blocking(move || {
        opendepot_runner::detect_mod_conflicts(&install_dir, &ordered_mods)
    })
    .await
    .map_err(|e| format!("mod conflict detection task failed: {e}"))?
    .map_err(|e| format!("failed to detect mod conflicts: {e}"))?;

    Ok(ModConflictReportView {
        source_id,
        game_id,
        total_conflicts: report.total_conflicts,
        conflicting_mod_ids: report.conflicting_mod_ids,
        conflicts: report
            .conflicts
            .into_iter()
            .map(|c| ModFileConflictView {
                rel_path: c.rel_path,
                mod_ids: c.mod_ids,
                mod_names: c.mod_names,
                winning_mod_id: c.winning_mod_id,
                winning_mod_name: c.winning_mod_name,
            })
            .collect(),
    })
}

#[tauri::command]
pub async fn reorder_local_mod(
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
    mod_id: String,
    direction: String,
) -> Result<Vec<InstalledModView>, String> {
    let installed = state
        .store
        .get_installed_game(&source_id, &game_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("game is not installed: {game_id}"))?;

    let mods = state
        .store
        .list_installed_mods(&source_id, &game_id)
        .map_err(|e| e.to_string())?;
    let current_order: Vec<String> = mods.iter().map(|m| m.mod_id.clone()).collect();
    let (next_order, changed) = compute_reordered_mod_ids(&current_order, &mod_id, &direction)?;

    if changed {
        let enabled_set: HashSet<&str> = mods
            .iter()
            .filter(|m| m.enabled)
            .map(|m| m.mod_id.as_str())
            .collect();
        let prev_enabled_in_order: Vec<String> = mods
            .iter()
            .filter(|m| m.enabled)
            .map(|m| m.mod_id.clone())
            .collect();
        let next_enabled_in_order: Vec<String> = next_order
            .iter()
            .filter(|id| enabled_set.contains(id.as_str()))
            .cloned()
            .collect();

        if prev_enabled_in_order != next_enabled_in_order {
            let install_dir = expand_tilde_path(&installed.install_path);
            tokio::task::spawn_blocking(move || {
                reapply_mods_in_order(
                    &install_dir,
                    &prev_enabled_in_order,
                    &next_enabled_in_order,
                )
            })
            .await
            .map_err(|e| format!("mod reorder task failed: {e}"))?
            .map_err(|e| format!("failed to reorder mods on disk: {e}"))?;
        }

        state
            .store
            .update_installed_mod_order(&source_id, &game_id, &next_order)
            .map_err(|e| e.to_string())?;
    }

    build_installed_mod_views(&state, &source_id, &game_id)
}

#[tauri::command]
pub async fn list_mod_profiles(
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
) -> Result<Vec<ModProfileView>, String> {
    let profiles = state
        .store
        .list_mod_profiles(&source_id, &game_id)
        .map_err(|e| e.to_string())?;
    Ok(profiles.into_iter().map(mod_profile_to_view).collect())
}

#[tauri::command]
pub async fn save_mod_profile(
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
    name: String,
) -> Result<ModProfileView, String> {
    save_mod_profile_in_store(&state.store, &source_id, &game_id, &name)
}

#[tauri::command]
pub async fn apply_mod_profile(
    app: AppHandle,
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
    profile_id: String,
) -> Result<Vec<InstalledModView>, String> {
    let installed = state
        .store
        .get_installed_game(&source_id, &game_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("game is not installed: {game_id}"))?;

    let profile = state
        .store
        .get_mod_profile(&source_id, &game_id, &profile_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("mod profile not found: {profile_id}"))?;

    let mods = state
        .store
        .list_installed_mods(&source_id, &game_id)
        .map_err(|e| e.to_string())?;
    let installed_ids: HashSet<&str> = mods.iter().map(|m| m.mod_id.as_str()).collect();

    let mut next_order: Vec<String> = Vec::with_capacity(mods.len());
    let mut seen: HashSet<String> = HashSet::with_capacity(mods.len());
    for id in &profile.mod_order {
        if installed_ids.contains(id.as_str()) && seen.insert(id.clone()) {
            next_order.push(id.clone());
        }
    }
    for m in &mods {
        if seen.insert(m.mod_id.clone()) {
            next_order.push(m.mod_id.clone());
        }
    }

    let enabled_set: HashSet<&str> = profile.enabled_mod_ids.iter().map(String::as_str).collect();
    let prev_enabled_in_order: Vec<String> = mods
        .iter()
        .filter(|m| m.enabled)
        .map(|m| m.mod_id.clone())
        .collect();
    let next_enabled_in_order: Vec<String> = next_order
        .iter()
        .filter(|id| enabled_set.contains(id.as_str()))
        .cloned()
        .collect();

    if prev_enabled_in_order != next_enabled_in_order {
        let install_dir = expand_tilde_path(&installed.install_path);
        tokio::task::spawn_blocking(move || {
            reapply_mods_in_order(
                &install_dir,
                &prev_enabled_in_order,
                &next_enabled_in_order,
            )
        })
        .await
        .map_err(|e| format!("mod profile apply task failed: {e}"))?
        .map_err(|e| format!("failed to apply mod profile on disk: {e}"))?;
    }

    state
        .store
        .update_installed_mod_order(&source_id, &game_id, &next_order)
        .map_err(|e| e.to_string())?;
    for m in &mods {
        let should_enable = enabled_set.contains(m.mod_id.as_str());
        if m.enabled != should_enable {
            state
                .store
                .set_mod_enabled(&source_id, &game_id, &m.mod_id, should_enable)
                .map_err(|e| e.to_string())?;
        }
    }

    if let Ok(views) = state.build_installed_views() {
        emit_if_window_exists(&app, "library-updated", views);
    }

    build_installed_mod_views(&state, &source_id, &game_id)
}

#[tauri::command]
pub async fn delete_mod_profile(
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
    profile_id: String,
) -> Result<Vec<ModProfileView>, String> {
    let deleted = state
        .store
        .delete_mod_profile(&source_id, &game_id, &profile_id)
        .map_err(|e| e.to_string())?;
    if !deleted {
        return Err(format!("mod profile not found: {profile_id}"));
    }
    let remaining = state
        .store
        .list_mod_profiles(&source_id, &game_id)
        .map_err(|e| e.to_string())?;
    Ok(remaining.into_iter().map(mod_profile_to_view).collect())
}

#[tauri::command]
pub async fn pick_mod_file_or_folder(pick_folder: Option<bool>) -> Result<Option<String>, String> {
    if pick_folder == Some(true) {
        return crate::commands_artwork::pick_folder().await;
    }

    #[cfg(target_os = "macos")]
    {
        let output = tokio::process::Command::new("osascript")
            .args([
                "-e",
                "POSIX path of (choose file with prompt \"Select mod archive\" of type {\"public.zip-archive\"})",
            ])
            .output()
            .await
            .map_err(|e| format!("failed to open macOS mod archive picker: {e}"))?;
        if !output.status.success() {
            return Ok(None);
        }
        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            return Ok(None);
        }
        Ok(Some(raw))
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const SCRIPT: &str = concat!(
            "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; ",
            "Add-Type -AssemblyName System.Windows.Forms; ",
            "[System.Windows.Forms.Application]::EnableVisualStyles(); ",
            "$d = New-Object System.Windows.Forms.OpenFileDialog; ",
            "$d.AutoUpgradeEnabled = $true; ",
            "$d.Filter = 'Mod Archives (*.zip)|*.zip'; ",
            "$d.Title = 'Select mod archive'; ",
            "if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { Write-Output $d.FileName }"
        );
        let output = tokio::task::spawn_blocking(move || {
            std::process::Command::new("powershell")
                .creation_flags(CREATE_NO_WINDOW)
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-WindowStyle",
                    "Hidden",
                    "-STA",
                    "-Command",
                    SCRIPT,
                ])
                .output()
        })
        .await
        .map_err(|e| format!("failed to join Windows mod archive picker task: {e}"))?
        .map_err(|e| format!("failed to open Windows mod archive picker: {e}"))?;
        if !output.status.success() {
            return Ok(None);
        }
        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            return Ok(None);
        }
        Ok(Some(raw))
    }

    #[cfg(target_os = "linux")]
    {
        let output = tokio::process::Command::new("zenity")
            .args([
                "--file-selection",
                "--title=Select mod archive",
                "--file-filter=Mod Archives | *.zip",
            ])
            .output()
            .await
            .map_err(|e| format!("failed to open Linux mod archive picker: {e}"))?;
        if !output.status.success() {
            return Ok(None);
        }
        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            return Ok(None);
        }
        Ok(Some(raw))
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        Ok(None)
    }
}

#[tauri::command]
pub async fn pick_torrent_file() -> Result<Option<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let output = tokio::process::Command::new("osascript")
            .args([
                "-e",
                "POSIX path of (choose file with prompt \"Select torrent file\" of type {\"torrent\", \"org.bittorrent.torrent\"})",
            ])
            .output()
            .await
            .map_err(|e| format!("failed to open macOS torrent file picker: {e}"))?;
        if !output.status.success() {
            return Ok(None);
        }
        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            return Ok(None);
        }
        Ok(Some(raw))
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const SCRIPT: &str = concat!(
            "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; ",
            "Add-Type -AssemblyName System.Windows.Forms; ",
            "[System.Windows.Forms.Application]::EnableVisualStyles(); ",
            "$d = New-Object System.Windows.Forms.OpenFileDialog; ",
            "$d.AutoUpgradeEnabled = $true; ",
            "$d.Filter = 'Torrent Files (*.torrent)|*.torrent'; ",
            "$d.Title = 'Select torrent file'; ",
            "if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { Write-Output $d.FileName }"
        );
        let output = tokio::task::spawn_blocking(move || {
            std::process::Command::new("powershell")
                .creation_flags(CREATE_NO_WINDOW)
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-WindowStyle",
                    "Hidden",
                    "-STA",
                    "-Command",
                    SCRIPT,
                ])
                .output()
        })
        .await
        .map_err(|e| format!("failed to join Windows torrent file picker task: {e}"))?
        .map_err(|e| format!("failed to open Windows torrent file picker: {e}"))?;
        if !output.status.success() {
            return Ok(None);
        }
        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            return Ok(None);
        }
        Ok(Some(raw))
    }

    #[cfg(target_os = "linux")]
    {
        let zenity_res = tokio::process::Command::new("zenity")
            .args([
                "--file-selection",
                "--title=Select torrent file",
                "--file-filter=Torrent Files | *.torrent",
            ])
            .output()
            .await;

        let output = match zenity_res {
            Ok(out) => out,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                tokio::process::Command::new("kdialog")
                    .args([
                        "--getopenfilename",
                        ".",
                        "*.torrent",
                        "--title",
                        "Select torrent file",
                    ])
                    .output()
                    .await
                    .map_err(|e| format!("failed to open Linux torrent file picker: {e}"))?
            }
            Err(err) => {
                return Err(format!("failed to open Linux torrent file picker: {err}"));
            }
        };

        if !output.status.success() {
            return Ok(None);
        }
        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            return Ok(None);
        }
        Ok(Some(raw))
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        Ok(None)
    }
}

fn dir_size_and_file_count_bounded(root: &Path) -> (u64, usize) {
    let is_real_dir = std::fs::symlink_metadata(root)
        .map(|m| m.is_dir() && !m.file_type().is_symlink())
        .unwrap_or(false);
    if !is_real_dir {
        return (0, 0);
    }
    let mut total_bytes = 0u64;
    let mut file_count = 0usize;
    let mut visited = 0usize;
    for entry in WalkDir::new(root)
        .follow_links(false)
        .max_depth(MAX_STORAGE_DIAG_DEPTH)
        .into_iter()
        .filter_map(Result::ok)
    {
        visited += 1;
        if visited > MAX_STORAGE_DIAG_ENTRIES {
            break;
        }
        if entry.file_type().is_symlink() {
            continue;
        }
        if entry.file_type().is_file()
            && let Ok(meta) = entry.metadata()
        {
            total_bytes = total_bytes.saturating_add(meta.len());
            file_count = file_count.saturating_add(1);
        }
    }
    (total_bytes, file_count)
}

fn sqlite_db_files_bytes(db_path: &Path) -> u64 {
    let base = db_path.as_os_str();
    let mut wal = base.to_os_string();
    wal.push("-wal");
    let mut shm = base.to_os_string();
    shm.push("-shm");
    let candidates = [db_path.to_path_buf(), PathBuf::from(wal), PathBuf::from(shm)];
    let mut total = 0u64;
    for candidate in candidates {
        if let Ok(meta) = std::fs::symlink_metadata(&candidate)
            && meta.is_file()
            && !meta.file_type().is_symlink()
        {
            total = total.saturating_add(meta.len());
        }
    }
    total
}

fn canonical_or_raw(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn is_under_any_protected_dir(path: &Path, protected_dirs: &[PathBuf]) -> bool {
    if protected_dirs.is_empty() {
        return false;
    }
    let candidate = canonical_or_raw(path);
    protected_dirs
        .iter()
        .any(|dir| candidate == *dir || candidate.starts_with(dir))
}

fn is_part_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("part"))
}

struct TempArtifactsScan {
    stale_extract_dirs: Vec<(PathBuf, u64, usize)>,
    orphaned_part_files: Vec<(PathBuf, u64)>,
    total_bytes: u64,
}

fn scan_library_temp_artifacts(
    library_roots: &[PathBuf],
    active_download_dirs: &[PathBuf],
) -> TempArtifactsScan {
    let mut seen_roots = HashSet::new();
    let mut unique_roots = Vec::new();
    for root in library_roots {
        let is_real_dir = std::fs::symlink_metadata(root)
            .map(|m| m.is_dir() && !m.file_type().is_symlink())
            .unwrap_or(false);
        if !is_real_dir {
            continue;
        }
        let canon = canonical_or_raw(root);
        if seen_roots.insert(canon) {
            unique_roots.push(root.clone());
        }
    }

    let protected_dirs: Vec<PathBuf> = active_download_dirs
        .iter()
        .map(|p| canonical_or_raw(p))
        .collect();

    let mut stale_extract_dirs = Vec::new();
    let mut orphaned_part_files = Vec::new();
    let mut total_bytes = 0u64;
    let mut visited = 0usize;

    for root in unique_roots {
        let mut it = WalkDir::new(&root)
            .follow_links(false)
            .max_depth(MAX_STORAGE_DIAG_DEPTH)
            .into_iter();
        while let Some(next_entry) = it.next() {
            visited += 1;
            if visited > MAX_STORAGE_DIAG_ENTRIES {
                break;
            }
            let Ok(entry) = next_entry else {
                continue;
            };
            if entry.file_type().is_symlink() {
                continue;
            }
            if entry.file_type().is_dir()
                && entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.eq_ignore_ascii_case(".peerdeck-mods"))
            {
                it.skip_current_dir();
                continue;
            }
            if entry.file_type().is_dir()
                && entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.eq_ignore_ascii_case(EXTRACT_STAGING_DIR_NAME))
            {
                let dir_path = entry.path().to_path_buf();
                if !is_under_any_protected_dir(&dir_path, &protected_dirs) {
                    let (bytes, files) = dir_size_and_file_count_bounded(&dir_path);
                    total_bytes = total_bytes.saturating_add(bytes);
                    stale_extract_dirs.push((dir_path, bytes, files));
                }
                it.skip_current_dir();
                continue;
            }
            if entry.file_type().is_file() && is_part_file(entry.path()) {
                let file_path = entry.path().to_path_buf();
                if !is_under_any_protected_dir(&file_path, &protected_dirs) {
                    let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                    total_bytes = total_bytes.saturating_add(size);
                    orphaned_part_files.push((file_path, size));
                }
            }
        }
    }

    TempArtifactsScan {
        stale_extract_dirs,
        orphaned_part_files,
        total_bytes,
    }
}

fn cleanup_library_temp_artifacts(
    library_roots: &[PathBuf],
    active_download_dirs: &[PathBuf],
) -> CacheCleanupResultView {
    let scan = scan_library_temp_artifacts(library_roots, active_download_dirs);
    let mut freed_bytes = 0u64;
    let mut removed_files = 0usize;

    for (dir, bytes, files) in scan.stale_extract_dirs {
        let safe_target = dir
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case(EXTRACT_STAGING_DIR_NAME))
            && std::fs::symlink_metadata(&dir)
                .map(|m| m.is_dir() && !m.file_type().is_symlink())
                .unwrap_or(false);
        if safe_target && std::fs::remove_dir_all(&dir).is_ok() {
            freed_bytes = freed_bytes.saturating_add(bytes);
            removed_files = removed_files.saturating_add(files);
        }
    }

    for (file, bytes) in scan.orphaned_part_files {
        let safe_target = is_part_file(&file)
            && std::fs::symlink_metadata(&file)
                .map(|m| m.is_file() && !m.file_type().is_symlink())
                .unwrap_or(false);
        if safe_target && std::fs::remove_file(&file).is_ok() {
            freed_bytes = freed_bytes.saturating_add(bytes);
            removed_files = removed_files.saturating_add(1);
        }
    }

    CacheCleanupResultView {
        freed_bytes,
        removed_files,
    }
}

fn collect_library_root_paths(state: &AppState, default_install_dir: &str) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = state
        .store
        .list_library_folders()
        .unwrap_or_default()
        .into_iter()
        .map(|f| expand_tilde_path(&f.path))
        .collect();
    if !default_install_dir.trim().is_empty() {
        roots.push(expand_tilde_path(default_install_dir));
    }
    roots
}

async fn collect_active_download_dirs(state: &AppState) -> Vec<PathBuf> {
    let guard = state.downloads.read().await;
    guard
        .values()
        .filter(|d| {
            d.finalizing
                || matches!(
                    d.record.state.as_str(),
                    "downloading" | "queued" | "verifying" | "installing" | "paused"
                )
        })
        .map(|d| expand_tilde_path(&d.record.install_path))
        .collect()
}

#[tauri::command]
pub async fn get_storage_diagnostics(
    state: State<'_, AppState>,
) -> Result<StorageDiagnosticsView, String> {
    let default_install_dir = state.settings.read().await.install_dir.clone();
    let library_roots = collect_library_root_paths(&state, &default_install_dir);
    let active_download_dirs = collect_active_download_dirs(&state).await;
    let db_path = state.db_path.clone();
    let catalog_cache_dir = state.catalog_cache_dir.clone();
    let artwork_cache_dir = state.local_host.source_dir().join("assets");
    let saves_backup_dir = state.saves_backup_dir.clone();
    let screenshots_dir = state.screenshots_dir.clone();

    tokio::task::spawn_blocking(move || {
        let db_bytes = sqlite_db_files_bytes(&db_path);
        let (catalog_bytes, _) = dir_size_and_file_count_bounded(&catalog_cache_dir);
        let (artwork_bytes, _) = dir_size_and_file_count_bounded(&artwork_cache_dir);
        let cache_bytes = db_bytes
            .saturating_add(catalog_bytes)
            .saturating_add(artwork_bytes);
        let (saves_bytes, _) = dir_size_and_file_count_bounded(&saves_backup_dir);
        let (screenshots_bytes, _) = dir_size_and_file_count_bounded(&screenshots_dir);
        let temp_scan = scan_library_temp_artifacts(&library_roots, &active_download_dirs);
        let temp_bytes = temp_scan.total_bytes;
        let total_overhead_bytes = cache_bytes
            .saturating_add(saves_bytes)
            .saturating_add(screenshots_bytes)
            .saturating_add(temp_bytes);

        StorageDiagnosticsView {
            cache_bytes,
            saves_bytes,
            screenshots_bytes,
            temp_bytes,
            total_overhead_bytes,
        }
    })
    .await
    .map_err(|e| format!("storage diagnostics task failed: {e}"))
}

#[tauri::command]
pub async fn clear_peerdeck_temp_cache(
    state: State<'_, AppState>,
) -> Result<CacheCleanupResultView, String> {
    let default_install_dir = state.settings.read().await.install_dir.clone();
    let library_roots = collect_library_root_paths(&state, &default_install_dir);
    let active_download_dirs = collect_active_download_dirs(&state).await;

    let result = tokio::task::spawn_blocking(move || {
        cleanup_library_temp_artifacts(&library_roots, &active_download_dirs)
    })
    .await
    .map_err(|e| format!("temp cache cleanup task failed: {e}"))?;

    let _ = state
        .store
        .prune_stale_metadata_cache(METADATA_CACHE_RETENTION_DAYS);

    Ok(result)
}

fn hardware_specs_to_view(specs: SystemHardwareSpecs) -> SystemHardwareSpecsView {
    SystemHardwareSpecsView {
        cpu_brand: specs.cpu_brand,
        cpu_cores: specs.cpu_cores,
        total_ram_gb: specs.total_ram_gb,
        gpu_name: specs.gpu_name,
        os_name: specs.os_name,
        os_arch: specs.os_arch,
        is_64bit: specs.is_64bit,
        max_free_disk_gb: specs.max_free_disk_gb,
    }
}

#[tauri::command]
pub async fn get_system_hardware_specs() -> Result<SystemHardwareSpecsView, String> {
    let specs = tokio::task::spawn_blocking(detect_system_hardware_specs)
        .await
        .map_err(|e| format!("hardware specs task failed: {e}"))?;
    Ok(hardware_specs_to_view(specs))
}

#[tauri::command]
pub async fn evaluate_game_requirements(
    min_requirements: Option<String>,
    rec_requirements: Option<String>,
    required_bytes: Option<u64>,
) -> Result<HardwareCompatibilityView, String> {
    let report = tokio::task::spawn_blocking(move || {
        let specs = detect_system_hardware_specs();
        evaluate_requirements(
            &specs,
            min_requirements.as_deref(),
            rec_requirements.as_deref(),
            required_bytes,
        )
    })
    .await
    .map_err(|e| format!("hardware compatibility evaluation task failed: {e}"))?;

    Ok(HardwareCompatibilityView {
        verdict: report.verdict,
        summary: report.summary,
        checks: report
            .checks
            .into_iter()
            .map(|c| HardwareCheckItem {
                label: c.label,
                required: c.required,
                yours: c.yours,
                status: c.status,
            })
            .collect(),
        specs: hardware_specs_to_view(report.specs),
    })
}

const COLLECTION_SCHEMA_V1: &str = "peerdeck-collection-v1";
const MAX_COLLECTION_JSON_BYTES: usize = 5 * 1024 * 1024;
const MAX_COLLECTION_GAMES: usize = 2000;
const MAX_COLLECTION_NAME_CHARS: usize = 128;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CollectionExportGameEntry {
    game_id: String,
    title: String,
    steam_app_id: Option<u64>,
    version: String,
    source_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CollectionExportDocument {
    schema: String,
    name: String,
    exported_at: String,
    games: Vec<CollectionExportGameEntry>,
}

fn collection_filename_slug(name: &str) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
        if slug.len() >= 64 {
            break;
        }
    }
    let trimmed = slug.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "collection".to_string()
    } else {
        trimmed
    }
}

fn build_collection_export_document(
    store: &Store,
    collection_name: &str,
) -> Result<CollectionExportDocument, String> {
    let raw = collection_name.trim();
    if raw.is_empty() {
        return Err("collection name cannot be empty".to_string());
    }
    let is_favorites_key = raw == "__favorites__";
    let resolved_name = if is_favorites_key {
        "Favorites".to_string()
    } else {
        raw.to_string()
    };

    let installed = store.list_installed_games().map_err(|e| e.to_string())?;
    let all_props = store
        .list_all_game_properties()
        .map_err(|e| e.to_string())?;
    let props_map: HashMap<(String, String), GamePropertiesRecord> = all_props
        .into_iter()
        .map(|p| ((p.source_id.clone(), p.game_id.clone()), p))
        .collect();

    let mut games = Vec::new();
    for rec in installed {
        let Some(props) = props_map.get(&(rec.source_id.clone(), rec.game_id.clone())) else {
            continue;
        };
        let matches = if is_favorites_key {
            props.favorite
                || props
                    .collections
                    .iter()
                    .any(|c| c.trim().eq_ignore_ascii_case("Favorites"))
        } else {
            props
                .collections
                .iter()
                .any(|c| c.trim().eq_ignore_ascii_case(&resolved_name))
        };
        if !matches {
            continue;
        }
        let steam_app_id = resolve_local_steam_app_id(store, &rec.source_id, &rec.game_id, &rec.title);
        games.push(CollectionExportGameEntry {
            game_id: rec.game_id,
            title: rec.title,
            steam_app_id,
            version: rec.version,
            source_id: rec.source_id,
        });
    }

    Ok(CollectionExportDocument {
        schema: COLLECTION_SCHEMA_V1.to_string(),
        name: resolved_name,
        exported_at: Utc::now().to_rfc3339(),
        games,
    })
}

fn fallback_collection_export_path(default_filename: &str) -> PathBuf {
    if let Some(dirs) = UserDirs::new() {
        if let Some(dl) = dirs.download_dir() {
            return dl.join(default_filename);
        }
        if let Some(desktop) = dirs.desktop_dir() {
            return desktop.join(default_filename);
        }
        return dirs.home_dir().join(default_filename);
    }
    std::env::temp_dir().join(default_filename)
}

enum SaveDialogOutcome {
    Selected(PathBuf),
    Cancelled,
    Unavailable,
}

async fn open_collection_save_dialog(default_filename: &str) -> SaveDialogOutcome {
    #[cfg(target_os = "macos")]
    {
        let script = format!(
            "POSIX path of (choose file name with prompt \"Export Peerdeck Collection\" default name \"{default_filename}\")"
        );
        let output = match tokio::process::Command::new("osascript")
            .args(["-e", &script])
            .output()
            .await
        {
            Ok(out) => out,
            Err(_) => return SaveDialogOutcome::Unavailable,
        };
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if stderr.contains("-128") || stderr.to_ascii_lowercase().contains("cancel") {
                return SaveDialogOutcome::Cancelled;
            }
            return SaveDialogOutcome::Unavailable;
        }
        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            return SaveDialogOutcome::Cancelled;
        }
        SaveDialogOutcome::Selected(PathBuf::from(raw))
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let script = format!(
            concat!(
                "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; ",
                "Add-Type -AssemblyName System.Windows.Forms; ",
                "[System.Windows.Forms.Application]::EnableVisualStyles(); ",
                "$d = New-Object System.Windows.Forms.SaveFileDialog; ",
                "$d.AutoUpgradeEnabled = $true; ",
                "$d.Filter = 'JSON Files (*.json)|*.json'; ",
                "$d.DefaultExt = 'json'; ",
                "$d.FileName = '{}'; ",
                "$d.Title = 'Export Peerdeck Collection'; ",
                "if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{ Write-Output $d.FileName }}"
            ),
            default_filename
        );
        let output = match tokio::task::spawn_blocking(move || {
            std::process::Command::new("powershell")
                .creation_flags(CREATE_NO_WINDOW)
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-WindowStyle",
                    "Hidden",
                    "-STA",
                    "-Command",
                    &script,
                ])
                .output()
        })
        .await
        {
            Ok(Ok(out)) => out,
            _ => return SaveDialogOutcome::Unavailable,
        };
        if !output.status.success() {
            return SaveDialogOutcome::Unavailable;
        }
        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            return SaveDialogOutcome::Cancelled;
        }
        SaveDialogOutcome::Selected(PathBuf::from(raw))
    }

    #[cfg(target_os = "linux")]
    {
        let has_display =
            std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some();
        if !has_display {
            return SaveDialogOutcome::Unavailable;
        }
        let filename_arg = format!("--filename={default_filename}");
        let zenity_res = tokio::process::Command::new("zenity")
            .args([
                "--file-selection",
                "--save",
                "--confirm-overwrite",
                "--title=Export Peerdeck Collection",
                &filename_arg,
                "--file-filter=JSON Files | *.json",
            ])
            .output()
            .await;

        let output = match zenity_res {
            Ok(out) => out,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                match tokio::process::Command::new("kdialog")
                    .args([
                        "--getsavefilename",
                        default_filename,
                        "*.json",
                        "--title",
                        "Export Peerdeck Collection",
                    ])
                    .output()
                    .await
                {
                    Ok(out) => out,
                    Err(_) => return SaveDialogOutcome::Unavailable,
                }
            }
            Err(_) => return SaveDialogOutcome::Unavailable,
        };

        if !output.status.success() {
            return SaveDialogOutcome::Cancelled;
        }
        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            return SaveDialogOutcome::Cancelled;
        }
        SaveDialogOutcome::Selected(PathBuf::from(raw))
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        let _ = default_filename;
        SaveDialogOutcome::Unavailable
    }
}

async fn pick_collection_json_file() -> Result<Option<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let output = tokio::process::Command::new("osascript")
            .args([
                "-e",
                "POSIX path of (choose file with prompt \"Import Peerdeck Collection\" of type {\"public.json\", \"json\"})",
            ])
            .output()
            .await
            .map_err(|e| format!("failed to open macOS JSON file picker: {e}"))?;
        if !output.status.success() {
            return Ok(None);
        }
        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            return Ok(None);
        }
        Ok(Some(raw))
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;

        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const SCRIPT: &str = concat!(
            "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; ",
            "Add-Type -AssemblyName System.Windows.Forms; ",
            "[System.Windows.Forms.Application]::EnableVisualStyles(); ",
            "$d = New-Object System.Windows.Forms.OpenFileDialog; ",
            "$d.AutoUpgradeEnabled = $true; ",
            "$d.Filter = 'JSON Files (*.json)|*.json'; ",
            "$d.Title = 'Import Peerdeck Collection'; ",
            "if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { Write-Output $d.FileName }"
        );
        let output = tokio::task::spawn_blocking(move || {
            std::process::Command::new("powershell")
                .creation_flags(CREATE_NO_WINDOW)
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-WindowStyle",
                    "Hidden",
                    "-STA",
                    "-Command",
                    SCRIPT,
                ])
                .output()
        })
        .await
        .map_err(|e| format!("failed to join Windows JSON file picker task: {e}"))?
        .map_err(|e| format!("failed to open Windows JSON file picker: {e}"))?;
        if !output.status.success() {
            return Ok(None);
        }
        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            return Ok(None);
        }
        Ok(Some(raw))
    }

    #[cfg(target_os = "linux")]
    {
        let zenity_res = tokio::process::Command::new("zenity")
            .args([
                "--file-selection",
                "--title=Import Peerdeck Collection",
                "--file-filter=JSON Files | *.json",
            ])
            .output()
            .await;

        let output = match zenity_res {
            Ok(out) => out,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                tokio::process::Command::new("kdialog")
                    .args([
                        "--getopenfilename",
                        ".",
                        "*.json",
                        "--title",
                        "Import Peerdeck Collection",
                    ])
                    .output()
                    .await
                    .map_err(|e| format!("failed to open Linux JSON file picker: {e}"))?
            }
            Err(err) => {
                return Err(format!("failed to open Linux JSON file picker: {err}"));
            }
        };

        if !output.status.success() {
            return Ok(None);
        }
        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            return Ok(None);
        }
        Ok(Some(raw))
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        Ok(None)
    }
}

fn read_validated_collection_json_file(path: &Path) -> Result<Vec<u8>, String> {
    let meta = std::fs::symlink_metadata(path)
        .map_err(|e| format!("unable to access collection file {}: {e}", path.display()))?;
    if meta.file_type().is_symlink() {
        return Err("symlinks are not allowed for collection JSON files".to_string());
    }
    if !meta.file_type().is_file() {
        return Err("selected collection path is not a regular file".to_string());
    }
    if meta.len() == 0 {
        return Err("selected collection file is empty".to_string());
    }
    if meta.len() > MAX_COLLECTION_JSON_BYTES as u64 {
        return Err(format!(
            "collection file exceeds maximum allowed size of {} bytes",
            MAX_COLLECTION_JSON_BYTES
        ));
    }
    let bytes = std::fs::read(path)
        .map_err(|e| format!("failed to read collection file {}: {e}", path.display()))?;
    if bytes.is_empty() {
        return Err("selected collection file is empty".to_string());
    }
    if bytes.len() > MAX_COLLECTION_JSON_BYTES {
        return Err(format!(
            "collection file exceeds maximum allowed size of {} bytes",
            MAX_COLLECTION_JSON_BYTES
        ));
    }
    Ok(bytes)
}

fn import_collection_json_bytes(
    store: &Store,
    bytes: &[u8],
) -> Result<CollectionImportResult, String> {
    if bytes.is_empty() {
        return Err("collection JSON payload is empty".to_string());
    }
    if bytes.len() > MAX_COLLECTION_JSON_BYTES {
        return Err(format!(
            "collection JSON exceeds maximum allowed size of {} bytes",
            MAX_COLLECTION_JSON_BYTES
        ));
    }
    let doc: CollectionExportDocument = serde_json::from_slice(bytes)
        .map_err(|e| format!("invalid collection JSON format: {e}"))?;

    if doc.schema.trim() != COLLECTION_SCHEMA_V1 {
        return Err(format!(
            "unsupported collection schema: expected {COLLECTION_SCHEMA_V1}"
        ));
    }

    let collection_name = doc.name.trim().to_string();
    if collection_name.is_empty()
        || collection_name.chars().count() > MAX_COLLECTION_NAME_CHARS
        || collection_name.chars().any(|c| c.is_control())
    {
        return Err("collection name is missing or invalid".to_string());
    }

    if doc.games.len() > MAX_COLLECTION_GAMES {
        return Err(format!(
            "collection contains {} entries, exceeding maximum of {}",
            doc.games.len(),
            MAX_COLLECTION_GAMES
        ));
    }

    let installed = store.list_installed_games().map_err(|e| e.to_string())?;
    let total_entries = doc.games.len() as u32;
    let mut matched_installed = 0u32;
    let mut added_to_wishlist = 0u32;
    let is_favorites_collection = collection_name.eq_ignore_ascii_case("Favorites");

    for entry in doc.games {
        let entry_game_id = entry.game_id.trim();
        let entry_source_id = entry.source_id.trim();
        let entry_title = entry.title.trim();

        let matched_game = installed
            .iter()
            .find(|g| {
                !entry_game_id.is_empty()
                    && g.game_id == entry_game_id
                    && !entry_source_id.is_empty()
                    && g.source_id == entry_source_id
            })
            .or_else(|| {
                installed
                    .iter()
                    .find(|g| !entry_game_id.is_empty() && g.game_id == entry_game_id)
            })
            .or_else(|| {
                installed.iter().find(|g| {
                    !entry_title.is_empty() && g.title.trim().eq_ignore_ascii_case(entry_title)
                })
            });

        if let Some(inst) = matched_game {
            let mut props = store
                .get_game_properties(&inst.source_id, &inst.game_id)
                .map_err(|e| e.to_string())?
                .unwrap_or_else(|| GamePropertiesRecord {
                    source_id: inst.source_id.clone(),
                    game_id: inst.game_id.clone(),
                    launch_args: String::new(),
                    env: BTreeMap::new(),
                    custom_executable: None,
                    custom_cover_path: None,
                    custom_hero_path: None,
                    proton_version: None,
                    save_dir_override: None,
                    favorite: false,
                    hidden: false,
                    collections: Vec::new(),
                    note_markdown: String::new(),
                    moonlight_app_name: None,
                    play_status: String::new(),
                    personal_rating: 0,
                });
            if !props
                .collections
                .iter()
                .any(|c| c.trim().eq_ignore_ascii_case(&collection_name))
            {
                props.collections.push(collection_name.clone());
            }
            if is_favorites_collection {
                props.favorite = true;
            }
            store
                .upsert_game_properties(&props)
                .map_err(|e| e.to_string())?;
            matched_installed = matched_installed.saturating_add(1);
        } else {
            let fallback_title = if !entry_title.is_empty() {
                entry_title
            } else {
                entry_game_id
            };
            let clean_title: String = fallback_title.chars().take(256).collect();
            let norm_raw = normalize_game_title(&clean_title);
            let norm: String = if norm_raw.is_empty() {
                normalize_game_title(entry_game_id)
            } else {
                norm_raw
            }
            .chars()
            .take(256)
            .collect();
            if !norm.is_empty() && !clean_title.is_empty() {
                let wish = WishlistEntryRecord {
                    normalized_title: norm,
                    title: clean_title,
                    cover_url: None,
                    steam_app_id: entry.steam_app_id.filter(|&id| id > 0),
                    added_at: Utc::now(),
                };
                store.upsert_wishlist(&wish).map_err(|e| e.to_string())?;
                added_to_wishlist = added_to_wishlist.saturating_add(1);
            }
        }
    }

    Ok(CollectionImportResult {
        collection_name,
        matched_installed,
        added_to_wishlist,
        total_entries,
    })
}

#[tauri::command]
pub async fn export_collection_json(
    state: State<'_, AppState>,
    collection_name: String,
) -> Result<CollectionExportResult, String> {
    let doc = build_collection_export_document(&state.store, &collection_name)?;
    let slug = collection_filename_slug(&doc.name);
    let default_filename = format!("peerdeck-collection-{slug}.json");

    let mut dest_path = match open_collection_save_dialog(&default_filename).await {
        SaveDialogOutcome::Selected(p) => p,
        SaveDialogOutcome::Cancelled => return Err("collection export cancelled".to_string()),
        SaveDialogOutcome::Unavailable => fallback_collection_export_path(&default_filename),
    };
    if dest_path.extension().is_none() {
        dest_path.set_extension("json");
    }

    let payload = serde_json::to_string_pretty(&doc)
        .map_err(|e| format!("failed to serialize collection JSON: {e}"))?;
    let write_path = dest_path.clone();
    tokio::task::spawn_blocking(move || {
        if let Some(parent) = write_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create export directory: {e}"))?;
        }
        std::fs::write(&write_path, payload.as_bytes())
            .map_err(|e| format!("failed to write collection file: {e}"))
    })
    .await
    .map_err(|e| format!("collection export task failed: {e}"))??;

    Ok(CollectionExportResult {
        path: dest_path.to_string_lossy().to_string(),
        collection_name: doc.name,
        game_count: doc.games.len() as u32,
    })
}

#[tauri::command]
pub async fn import_collection_json(
    app: AppHandle,
    state: State<'_, AppState>,
    path: Option<String>,
) -> Result<CollectionImportResult, String> {
    let raw_path = match path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(provided) => provided.to_string(),
        None => match pick_collection_json_file().await? {
            Some(chosen) => chosen,
            None => return Err("collection import cancelled".to_string()),
        },
    };

    let expanded = expand_tilde_path(&raw_path);
    let bytes = tokio::task::spawn_blocking(move || read_validated_collection_json_file(&expanded))
        .await
        .map_err(|e| format!("collection file read task failed: {e}"))??;

    let result = import_collection_json_bytes(&state.store, &bytes)?;
    if result.matched_installed > 0
        && let Ok(installed_views) = state.build_installed_views()
    {
        emit_if_window_exists(&app, "library-updated", installed_views);
    }

    Ok(result)
}

fn resolve_macos_app_bundle_binary(candidate: &Path) -> PathBuf {
    let is_app_bundle = candidate.is_dir()
        && candidate
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"));
    if !is_app_bundle {
        return candidate.to_path_buf();
    }
    let macos_dir = candidate.join("Contents").join("MacOS");
    if let Ok(entries) = std::fs::read_dir(&macos_dir) {
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .collect();
        files.sort();
        if let Some(first) = files.into_iter().next() {
            return first;
        }
    }
    candidate.to_path_buf()
}

pub(crate) fn validate_and_normalize_schedule(
    schedule: DownloadScheduleSettings,
) -> Result<DownloadScheduleSettings, String> {
    if schedule.start_hour > 23 {
        return Err(format!(
            "invalid schedule start_hour {}: must be between 0 and 23",
            schedule.start_hour
        ));
    }
    if schedule.end_hour > 23 {
        return Err(format!(
            "invalid schedule end_hour {}: must be between 0 and 23",
            schedule.end_hour
        ));
    }
    let mode = PowerActionMode::parse(&schedule.after_queue_action).ok_or_else(|| {
        format!(
            "invalid after_queue_action '{}': expected none, sleep, or shutdown",
            schedule.after_queue_action
        )
    })?;
    Ok(DownloadScheduleSettings {
        schedule_enabled: schedule.schedule_enabled,
        start_hour: schedule.start_hour,
        end_hour: schedule.end_hour,
        off_peak_download_kbps: schedule.off_peak_download_kbps,
        pause_on_battery: schedule.pause_on_battery,
        after_queue_action: mode.as_str().to_string(),
    })
}

#[tauri::command]
pub async fn scan_game_executable_safety(
    state: State<'_, AppState>,
    game_id: String,
) -> Result<ExecutableSafetyReportView, String> {
    let trimmed_game_id = game_id.trim().to_string();
    if trimmed_game_id.is_empty() {
        return Err("game_id cannot be empty".to_string());
    }

    let installed = state
        .store
        .list_installed_games()
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|g| g.game_id == trimmed_game_id)
        .ok_or_else(|| format!("installed game not found: {trimmed_game_id}"))?;

    let install_dir = expand_tilde_path(&installed.install_path);
    let custom_exec = state
        .store
        .get_game_properties(&installed.source_id, &installed.game_id)
        .ok()
        .flatten()
        .and_then(|p| p.custom_executable)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let manifest_exec = state
        .store
        .get_manifest(
            &installed.source_id,
            &installed.game_id,
            &installed.version,
            &installed.platform,
        )
        .ok()
        .flatten()
        .map(|m| m.payload.launch.executable.trim().to_string())
        .filter(|s| !s.is_empty());

    let title_for_detect = installed.title.clone();
    let report = tokio::task::spawn_blocking(move || {
        let configured_exec = custom_exec.or(manifest_exec);
        let initial_path = configured_exec.as_deref().map(|raw| {
            let expanded = expand_tilde_path(raw);
            if expanded.is_absolute() {
                expanded
            } else {
                install_dir.join(expanded)
            }
        });

        let candidate_path = match initial_path {
            Some(ref path) if path.exists() => resolve_macos_app_bundle_binary(path),
            Some(path) => {
                let detected = detect_best_game_executable(&install_dir, &title_for_detect);
                match detected.relative_path {
                    Some(rel) => resolve_macos_app_bundle_binary(&install_dir.join(rel)),
                    None => path,
                }
            }
            None => {
                let detected = detect_best_game_executable(&install_dir, &title_for_detect);
                let rel = detected.relative_path.ok_or_else(|| {
                    format!(
                        "no executable found in install folder {}",
                        install_dir.display()
                    )
                })?;
                resolve_macos_app_bundle_binary(&install_dir.join(rel))
            }
        };

        scan_executable_safety(&install_dir, &candidate_path)
    })
    .await
    .map_err(|e| format!("executable safety scan task failed: {e}"))??;

    Ok(ExecutableSafetyReportView {
        game_id: installed.game_id,
        exe_path: report.exe_path,
        file_name: report.file_name,
        file_size_bytes: report.file_size_bytes,
        sha256: report.sha256,
        binary_format: report.binary_format,
        risk_level: report.risk_level,
        flags: report.flags,
        scanned_at: report.scanned_at,
    })
}

#[tauri::command]
pub async fn get_download_schedule(
    state: State<'_, AppState>,
) -> Result<DownloadScheduleSettings, String> {
    Ok(state.settings.read().await.download_schedule.clone())
}

#[tauri::command]
pub async fn update_download_schedule(
    app: AppHandle,
    state: State<'_, AppState>,
    schedule: DownloadScheduleSettings,
) -> Result<DownloadScheduleSettings, String> {
    let normalized = validate_and_normalize_schedule(schedule)?;
    let mut cfg = state.settings.read().await.clone();
    cfg.download_schedule = normalized.clone();
    let saved = state.save_settings(cfg).await?;

    if saved.download_schedule.after_queue_action == "none"
        && state.power_countdown_remaining.load(Ordering::SeqCst) > 0
    {
        state.power_countdown_gen.fetch_add(1, Ordering::SeqCst);
        state.power_countdown_cancel.store(true, Ordering::SeqCst);
        state.power_countdown_remaining.store(0, Ordering::SeqCst);
        emit_if_window_exists(
            &app,
            "power-action-countdown",
            PowerActionCountdownEvent {
                action: "none".to_string(),
                remaining_secs: 0,
            },
        );
    }

    Ok(saved.download_schedule)
}

#[tauri::command]
pub async fn get_system_power_status(
    state: State<'_, AppState>,
) -> Result<SystemPowerStatusView, String> {
    let (on_battery, battery_percent) = tokio::task::spawn_blocking(detect_battery_status)
        .await
        .map_err(|e| format!("battery status detection task failed: {e}"))?;

    let cfg = state.settings.read().await.clone();
    let (schedule_active_now, effective_speed_limit_kbps) =
        effective_download_limit_for_settings(&cfg, Local::now().hour() as u8);
    let remaining = state.power_countdown_remaining.load(Ordering::SeqCst);
    let pending_countdown_secs = (remaining > 0).then_some(remaining);

    Ok(SystemPowerStatusView {
        on_battery,
        battery_percent,
        schedule_active_now,
        effective_speed_limit_kbps,
        after_queue_action: cfg.download_schedule.after_queue_action,
        pending_countdown_secs,
    })
}

#[tauri::command]
pub async fn cancel_power_action_countdown(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<bool, String> {
    state.power_countdown_gen.fetch_add(1, Ordering::SeqCst);
    let was_active = state.power_countdown_remaining.swap(0, Ordering::SeqCst) > 0;
    state.power_countdown_cancel.store(true, Ordering::SeqCst);
    if was_active {
        emit_if_window_exists(
            &app,
            "power-action-countdown",
            PowerActionCountdownEvent {
                action: "none".to_string(),
                remaining_secs: 0,
            },
        );
    }
    Ok(was_active)
}

fn resolve_moonlight_app_name_for_game(
    store: &Store,
    game_id: &str,
    explicit_app_name: Option<&str>,
) -> Result<String, String> {
    if let Some(explicit) = explicit_app_name
        && !explicit.trim().is_empty()
    {
        return validate_moonlight_app_name(explicit);
    }

    let trimmed_game_id = game_id.trim();
    if let Ok(installed_list) = store.list_installed_games()
        && let Some(installed) = installed_list
            .into_iter()
            .find(|g| g.game_id == trimmed_game_id)
    {
        if let Ok(Some(props)) = store.get_game_properties(&installed.source_id, &installed.game_id)
            && let Some(override_name) = props
                .moonlight_app_name
                .as_deref()
                .filter(|s| !s.trim().is_empty())
        {
            return validate_moonlight_app_name(override_name);
        }
        return validate_moonlight_app_name(&installed.title);
    }

    if !trimmed_game_id.is_empty() {
        if let Ok(all_props) = store.list_all_game_properties()
            && let Some(override_name) = all_props
                .into_iter()
                .find(|p| p.game_id == trimmed_game_id)
                .and_then(|p| p.moonlight_app_name)
                .filter(|s| !s.trim().is_empty())
        {
            return validate_moonlight_app_name(&override_name);
        }

        if let Ok(entries) = store.search_catalog("", None, None)
            && let Some(entry) = entries
                .into_iter()
                .find(|e| e.entry.game_id == trimmed_game_id)
        {
            return validate_moonlight_app_name(&entry.entry.title);
        }

        return validate_moonlight_app_name(trimmed_game_id);
    }

    Err("Moonlight app name or game_id is required".to_string())
}

#[tauri::command]
pub async fn get_moonlight_status(
    state: State<'_, AppState>,
) -> Result<MoonlightStatusView, String> {
    let binary = tokio::task::spawn_blocking(detect_moonlight_client)
        .await
        .map_err(|e| format!("Moonlight detection task failed: {e}"))?;
    let default_host = state.settings.read().await.default_moonlight_host.clone();
    Ok(MoonlightStatusView {
        installed: binary.is_some(),
        executable_path: binary.map(|b| b.path.to_string_lossy().to_string()),
        default_host,
    })
}

#[tauri::command]
pub async fn set_default_moonlight_host(
    state: State<'_, AppState>,
    host: String,
) -> Result<MoonlightStatusView, String> {
    let trimmed = host.trim();
    let validated_host = if trimmed.is_empty() {
        String::new()
    } else {
        validate_moonlight_host(trimmed)?
    };
    let mut cfg = state.settings.read().await.clone();
    cfg.default_moonlight_host = validated_host.clone();
    state.save_settings(cfg).await?;

    let binary = tokio::task::spawn_blocking(detect_moonlight_client)
        .await
        .map_err(|e| format!("Moonlight detection task failed: {e}"))?;
    Ok(MoonlightStatusView {
        installed: binary.is_some(),
        executable_path: binary.map(|b| b.path.to_string_lossy().to_string()),
        default_host: validated_host,
    })
}

#[tauri::command]
pub async fn launch_moonlight_stream(
    state: State<'_, AppState>,
    game_id: Option<String>,
    host: Option<String>,
    app_name: Option<String>,
) -> Result<MoonlightLaunchResult, String> {
    let default_host = state.settings.read().await.default_moonlight_host.clone();
    let raw_host = host
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            let trimmed = default_host.trim();
            (!trimmed.is_empty()).then_some(trimmed)
        })
        .ok_or_else(|| {
            "Moonlight host is not configured. Set a default Moonlight host IP or hostname first."
                .to_string()
        })?;
    let validated_host = validate_moonlight_host(raw_host)?;
    let validated_app_name = resolve_moonlight_app_name_for_game(
        &state.store,
        game_id.as_deref().unwrap_or(""),
        app_name.as_deref(),
    )?;

    let binary = tokio::task::spawn_blocking(detect_moonlight_client)
        .await
        .map_err(|e| format!("Moonlight detection task failed: {e}"))?
        .ok_or_else(|| {
            "Moonlight client is not installed. Install Moonlight Game Streaming to stream games."
                .to_string()
        })?;

    let host_for_spawn = validated_host.clone();
    let app_for_spawn = validated_app_name.clone();
    tokio::task::spawn_blocking(move || {
        spawn_moonlight_stream(&binary, &host_for_spawn, &app_for_spawn)
    })
    .await
    .map_err(|e| format!("Moonlight launch task failed: {e}"))??;

    Ok(MoonlightLaunchResult {
        launched: true,
        host: validated_host.clone(),
        app_name: validated_app_name.clone(),
        message: format!("Launched Moonlight stream for {validated_app_name} on {validated_host}"),
    })
}

#[tauri::command]
pub async fn get_runtime_metrics(
    state: State<'_, AppState>,
) -> Result<RuntimeMetricsView, String> {
    let (process_memory_bytes, process_cpu_percent) = state.sample_process_metrics();
    let uptime_secs = state.started_at.elapsed().as_secs();
    let (sqlite_db_bytes, sqlite_wal_bytes) = state.store.database_file_sizes();
    let installed_games_count = state.store.count_installed_games().unwrap_or(0);
    let catalog_releases_count = state.store.count_catalog_releases().unwrap_or(0);
    let active_downloads_count = {
        let guard = state.downloads.read().await;
        guard
            .values()
            .filter(|d| {
                d.finalizing
                    || matches!(
                        d.record.state.as_str(),
                        "downloading" | "queued" | "verifying" | "installing"
                    )
            })
            .count() as u32
    };
    let lan_peers_count = state.lan_discovery.list_peers().await.len() as u32;

    Ok(RuntimeMetricsView {
        process_memory_bytes,
        process_cpu_percent,
        uptime_secs,
        sqlite_db_bytes,
        sqlite_wal_bytes,
        installed_games_count,
        catalog_releases_count,
        active_downloads_count,
        lan_peers_count,
    })
}

#[tauri::command]
pub async fn optimize_database(
    state: State<'_, AppState>,
) -> Result<DatabaseOptimizeResult, String> {
    let store = Arc::clone(&state.store);
    let (before_bytes, after_bytes) =
        tokio::task::spawn_blocking(move || store.optimize_database())
            .await
            .map_err(|e| format!("database optimization task failed: {e}"))?
            .map_err(|e| format!("failed to optimize database: {e}"))?;
    let reclaimed_bytes = before_bytes.saturating_sub(after_bytes);
    Ok(DatabaseOptimizeResult {
        before_bytes,
        after_bytes,
        reclaimed_bytes,
        wal_checkpointed: true,
    })
}

#[tauri::command]
pub async fn get_controller_battery_list() -> Result<Vec<ControllerBatteryView>, String> {
    let detected = tokio::task::spawn_blocking(detect_controller_batteries)
        .await
        .map_err(|e| format!("controller battery detection task failed: {e}"))?;
    Ok(detected
        .into_iter()
        .map(|item| ControllerBatteryView {
            id: item.id,
            name: item.name,
            controller_type: item.controller_type,
            battery_percent: item.battery_percent,
            is_charging: item.is_charging,
            is_wired: item.is_wired,
        })
        .collect())
}

fn validate_openable_save_dir(path: &Path) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty() || path.to_string_lossy().contains('\0') {
        return Err("Save folder path is empty".to_string());
    }
    let meta = std::fs::symlink_metadata(path)
        .map_err(|_| format!("Save folder does not exist: {}", path.display()))?;
    if meta.file_type().is_symlink() {
        return Err("Refusing to open symlinked save folder".to_string());
    }
    if !meta.file_type().is_dir() {
        return Err(format!("Save path is not a directory: {}", path.display()));
    }
    let canonical = std::fs::canonicalize(path)
        .map_err(|e| format!("Failed to resolve save folder path: {e}"))?;
    if !canonical.is_dir() {
        return Err(format!("Save path is not a directory: {}", canonical.display()));
    }
    Ok(canonical)
}

#[tauri::command]
pub async fn open_save_folder(
    state: State<'_, AppState>,
    game_id: String,
) -> Result<(), String> {
    let trimmed = game_id.trim().to_string();
    if trimmed.is_empty() {
        return Err("game_id cannot be empty".to_string());
    }
    let store = Arc::clone(&state.store);
    tokio::task::spawn_blocking(move || {
        let resolved = resolve_save_dir_by_game_id(&store, &trimmed)
            .ok_or_else(|| format!("No save folder configured or detected for {trimmed}"))?;
        let valid_dir = validate_openable_save_dir(&resolved)?;
        open_in_file_manager(&valid_dir).map_err(|e| format!("failed to open save folder: {e}"))
    })
    .await
    .map_err(|e| format!("save folder open task failed: {e}"))?
}

pub fn window_chrome_info_for_platform(os: &str) -> WindowChromeInfoView {
    match os {
        "macos" => WindowChromeInfoView {
            platform: "macos".to_string(),
            custom_controls: false,
            macos_overlay_inset: true,
        },
        "windows" => WindowChromeInfoView {
            platform: "windows".to_string(),
            custom_controls: true,
            macos_overlay_inset: false,
        },
        _ => WindowChromeInfoView {
            platform: "linux".to_string(),
            custom_controls: true,
            macos_overlay_inset: false,
        },
    }
}

#[tauri::command]
pub async fn get_window_chrome_info() -> Result<WindowChromeInfoView, String> {
    Ok(window_chrome_info_for_platform(std::env::consts::OS))
}

#[cfg(test)]
mod tests {
    use super::*;

    static DISCOVERY_TEST_SEQ: AtomicU64 = AtomicU64::new(0);

    fn unique_test_dir(prefix: &str) -> PathBuf {
        let seq = DISCOVERY_TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "peerdeck-{prefix}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn discover_pc_game_folders_finds_games_and_skips_system_and_installed() {
        let root = unique_test_dir("pc-discover");
        let games_root = root.join("Games");

        let hollywood_dir = games_root.join("Hollywood Animal");
        std::fs::create_dir_all(&hollywood_dir).unwrap();
        std::fs::write(hollywood_dir.join("HollywoodAnimal.exe"), vec![0u8; 2048]).unwrap();
        std::fs::write(hollywood_dir.join("data.pak"), vec![1u8; 4096]).unwrap();

        let steamworks_dir = games_root.join("Steamworks Shared");
        std::fs::create_dir_all(&steamworks_dir).unwrap();
        std::fs::write(steamworks_dir.join("helper.exe"), vec![0u8; 512]).unwrap();

        let proton_dir = games_root.join("Proton 9.0");
        std::fs::create_dir_all(&proton_dir).unwrap();
        std::fs::write(proton_dir.join("proton.exe"), vec![0u8; 512]).unwrap();

        let already_installed_dir = games_root.join("Already Installed");
        std::fs::create_dir_all(&already_installed_dir).unwrap();
        std::fs::write(
            already_installed_dir.join("AlreadyInstalled.exe"),
            vec![0u8; 1024],
        )
        .unwrap();

        let mut installed_set = HashSet::new();
        installed_set.insert(
            std::fs::canonicalize(&already_installed_dir)
                .unwrap_or_else(|_| already_installed_dir.clone()),
        );

        let discovered = discover_pc_game_folders_with_steam(
            &[],
            vec![(games_root.clone(), "Games Folder".to_string())],
            &installed_set,
        );

        assert_eq!(discovered.len(), 1);
        assert_eq!(discovered[0].title, "Hollywood Animal");
        assert_eq!(discovered[0].executable, "HollywoodAnimal.exe");
        assert_eq!(discovered[0].size_bytes, 6144);
        assert_eq!(discovered[0].launcher_hint, "Games Folder");
        assert_eq!(discovered[0].launcher_source, "Local");
        assert_eq!(discovered[0].steam_app_id, None);
        assert_eq!(
            PathBuf::from(&discovered[0].folder_path),
            hollywood_dir
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn discover_pc_game_folders_uses_steam_vdf_first_without_duplicates() {
        let root = unique_test_dir("steam-vdf-discover");
        let steam_root = root.join("Steam");
        let steamapps = steam_root.join("steamapps");
        let common = steamapps.join("common");
        let game_dir = common.join("HollowKnight");
        std::fs::create_dir_all(&game_dir).unwrap();
        std::fs::write(game_dir.join("hollow_knight.exe"), vec![0u8; 4096]).unwrap();

        let acf = r#"
"AppState"
{
    "appid" "367520"
    "name" "Hollow Knight"
    "installdir" "HollowKnight"
    "SizeOnDisk" "9500000000"
}
"#;
        std::fs::write(steamapps.join("appmanifest_367520.acf"), acf).unwrap();

        let userdata_cfg = steam_root.join("userdata").join("424242").join("config");
        std::fs::create_dir_all(&userdata_cfg).unwrap();
        let localconfig = r#"
"UserLocalConfigStore"
{
    "Software"
    {
        "Valve"
        {
            "Steam"
            {
                "apps"
                {
                    "367520"
                    {
                        "Playtime" "185"
                    }
                }
            }
        }
    }
}
"#;
        std::fs::write(userdata_cfg.join("localconfig.vdf"), localconfig).unwrap();

        let other_dir = common.join("Other Indie");
        std::fs::create_dir_all(&other_dir).unwrap();
        std::fs::write(other_dir.join("OtherIndie.exe"), vec![0u8; 2048]).unwrap();

        let discovered = discover_pc_game_folders_with_steam(
            std::slice::from_ref(&steam_root),
            vec![(common.clone(), "Steam".to_string())],
            &HashSet::new(),
        );

        assert_eq!(discovered.len(), 2);
        let hk = discovered
            .iter()
            .find(|g| g.steam_app_id == Some(367520))
            .expect("Steam VDF game discovered");
        assert_eq!(hk.title, "Hollow Knight");
        assert_eq!(hk.launcher_hint, "Steam");
        assert_eq!(hk.launcher_source, "Steam");
        assert_eq!(hk.size_bytes, 9_500_000_000);
        assert_eq!(hk.executable, "hollow_knight.exe");
        assert_eq!(hk.playtime_seconds, Some(185 * 60));

        let other = discovered
            .iter()
            .find(|g| g.steam_app_id.is_none())
            .expect("generic fallback game discovered");
        assert_eq!(other.title, "Other Indie");
        assert_eq!(other.launcher_source, "Local");
        assert_eq!(other.playtime_seconds, None);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn discover_pc_game_folders_merges_multi_launchers_dedupes_and_detects_gog_info() {
        let root = unique_test_dir("multi-launcher-discover");
        let games_root = root.join("Games");

        let epic_dir = games_root.join("AlanWake2");
        std::fs::create_dir_all(&epic_dir).unwrap();
        std::fs::write(epic_dir.join("AlanWake2.exe"), vec![0u8; 2048]).unwrap();

        let heroic_dir = root.join("Heroic").join("Sifu");
        std::fs::create_dir_all(&heroic_dir).unwrap();
        std::fs::write(heroic_dir.join("Sifu.exe"), vec![0u8; 2048]).unwrap();

        let lutris_installed_dir = root.join("Lutris").join("AlreadyOwned");
        std::fs::create_dir_all(&lutris_installed_dir).unwrap();
        std::fs::write(lutris_installed_dir.join("Owned.exe"), vec![0u8; 1024]).unwrap();

        let gog_folder_dir = games_root.join("witcher3_folder");
        std::fs::create_dir_all(gog_folder_dir.join("bin").join("x64")).unwrap();
        std::fs::write(
            gog_folder_dir.join("bin").join("x64").join("witcher3.exe"),
            vec![0u8; 4096],
        )
        .unwrap();
        std::fs::write(
            gog_folder_dir.join("goggame-1207658924.info"),
            br#"{"gameId":"1207658924","name":"The Witcher 3: Wild Hunt","playTasks":[{"isPrimary":true,"path":"bin\\x64\\witcher3.exe","type":"FileTask"}]}"#,
        )
        .unwrap();

        let local_dir = games_root.join("Plain Indie");
        std::fs::create_dir_all(&local_dir).unwrap();
        std::fs::write(local_dir.join("PlainIndie.exe"), vec![0u8; 1024]).unwrap();

        let mut installed_set = HashSet::new();
        installed_set.insert(
            std::fs::canonicalize(&lutris_installed_dir)
                .unwrap_or_else(|_| lutris_installed_dir.clone()),
        );

        let launcher_entries = vec![
            LauncherGameEntry {
                title: "Alan Wake 2".to_string(),
                install_dir: epic_dir.clone(),
                executable_rel: Some("AlanWake2.exe".to_string()),
                version: Some("1.2.5".to_string()),
                launcher_source: "Epic".to_string(),
                external_id: Some("cat-aw2".to_string()),
            },
            LauncherGameEntry {
                title: "Alan Wake 2 Duplicate".to_string(),
                install_dir: epic_dir.clone(),
                executable_rel: Some("AlanWake2.exe".to_string()),
                version: None,
                launcher_source: "Heroic".to_string(),
                external_id: None,
            },
            LauncherGameEntry {
                title: "Sifu".to_string(),
                install_dir: heroic_dir.clone(),
                executable_rel: Some("Sifu.exe".to_string()),
                version: Some("1.0".to_string()),
                launcher_source: "Heroic".to_string(),
                external_id: Some("sifu".to_string()),
            },
            LauncherGameEntry {
                title: "Already Owned".to_string(),
                install_dir: lutris_installed_dir.clone(),
                executable_rel: Some("Owned.exe".to_string()),
                version: None,
                launcher_source: "Lutris".to_string(),
                external_id: None,
            },
        ];

        let discovered = discover_pc_game_folders_with_launchers(
            &[],
            &launcher_entries,
            vec![(games_root.clone(), "Games Folder".to_string())],
            &installed_set,
        );

        assert_eq!(discovered.len(), 4);

        let aw2 = discovered
            .iter()
            .find(|g| g.title == "Alan Wake 2")
            .expect("Epic entry discovered once");
        assert_eq!(aw2.launcher_source, "Epic");
        assert_eq!(aw2.executable, "AlanWake2.exe");

        let sifu = discovered
            .iter()
            .find(|g| g.title == "Sifu")
            .expect("Heroic entry discovered");
        assert_eq!(sifu.launcher_source, "Heroic");

        let witcher = discovered
            .iter()
            .find(|g| g.title == "The Witcher 3: Wild Hunt")
            .expect("GOG folder entry detected via goggame-*.info");
        assert_eq!(witcher.launcher_source, "GOG");
        assert_eq!(witcher.launcher_hint, "GOG");
        assert_eq!(witcher.executable, "bin/x64/witcher3.exe");

        let plain = discovered
            .iter()
            .find(|g| g.title == "Plain Indie")
            .expect("Local folder entry discovered");
        assert_eq!(plain.launcher_source, "Local");

        assert!(discovered.iter().all(|g| g.title != "Already Owned"));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn derive_clean_mod_id_is_valid_bounded_and_unique() {
        let long_name = "Super Ultra HD Textures Pack!!! (v2.5) ".repeat(4);
        let id1 = derive_clean_mod_id(&long_name);
        let id2 = derive_clean_mod_id(&long_name);
        assert_ne!(id1, id2);
        assert!(id1.len() <= 64);
        assert!(id1.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));

        let empty_id = derive_clean_mod_id("!!!   ");
        assert!(empty_id.starts_with("mod-"));
        assert!(empty_id.len() <= 64);
    }

    #[test]
    fn temp_cache_cleanup_removes_stale_extract_and_orphan_parts_preserving_active_and_games() {
        let root = unique_test_dir("temp-cache-cleanup");
        let library_root = root.join("Library");

        let installed_game = library_root.join("hollow-knight");
        let stale_extract = installed_game.join(EXTRACT_STAGING_DIR_NAME);
        std::fs::create_dir_all(&stale_extract).unwrap();
        std::fs::write(installed_game.join("game.exe"), vec![1u8; 4096]).unwrap();
        std::fs::write(installed_game.join("archive.part1.rar"), vec![2u8; 2048]).unwrap();
        std::fs::write(stale_extract.join("leftover.bin"), vec![3u8; 1500]).unwrap();
        std::fs::write(installed_game.join("orphan.zip.part"), vec![4u8; 1000]).unwrap();

        let active_dl = library_root.join("active-download");
        let active_extract = active_dl.join(EXTRACT_STAGING_DIR_NAME);
        std::fs::create_dir_all(&active_extract).unwrap();
        std::fs::write(active_extract.join("extracting.bin"), vec![5u8; 3000]).unwrap();
        std::fs::write(active_dl.join("inprogress.zip.part"), vec![6u8; 2500]).unwrap();

        let scan_before = scan_library_temp_artifacts(
            std::slice::from_ref(&library_root),
            std::slice::from_ref(&active_dl),
        );
        assert_eq!(scan_before.total_bytes, 2500);

        let cleaned = cleanup_library_temp_artifacts(
            std::slice::from_ref(&library_root),
            std::slice::from_ref(&active_dl),
        );
        assert_eq!(cleaned.freed_bytes, 2500);
        assert_eq!(cleaned.removed_files, 2);

        assert!(!stale_extract.exists());
        assert!(!installed_game.join("orphan.zip.part").exists());
        assert!(installed_game.join("game.exe").is_file());
        assert!(installed_game.join("archive.part1.rar").is_file());
        assert!(active_extract.join("extracting.bin").is_file());
        assert!(active_dl.join("inprogress.zip.part").is_file());

        let scan_after = scan_library_temp_artifacts(
            std::slice::from_ref(&library_root),
            std::slice::from_ref(&active_dl),
        );
        assert_eq!(scan_after.total_bytes, 0);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn collection_export_import_roundtrip_matches_installed_and_wishlists_missing() {
        let src_store = Store::open_in_memory().unwrap();
        let now = Utc::now();
        src_store
            .upsert_installed_game(&opendepot_store::InstalledGameRecord {
                source_id: "src-a".to_string(),
                game_id: "hollow-knight".to_string(),
                version: "1.5.78".to_string(),
                platform: "windows".to_string(),
                title: "Hollow Knight".to_string(),
                install_path: "/games/hollow-knight".to_string(),
                size_bytes: 1024,
                playtime_seconds: 100,
                last_played_at: None,
                installed_at: now,
            })
            .unwrap();
        src_store
            .upsert_installed_game(&opendepot_store::InstalledGameRecord {
                source_id: "src-a".to_string(),
                game_id: "celeste-orig".to_string(),
                version: "1.4.0".to_string(),
                platform: "windows".to_string(),
                title: "Celeste".to_string(),
                install_path: "/games/celeste".to_string(),
                size_bytes: 512,
                playtime_seconds: 50,
                last_played_at: None,
                installed_at: now,
            })
            .unwrap();
        src_store
            .upsert_installed_game(&opendepot_store::InstalledGameRecord {
                source_id: "src-a".to_string(),
                game_id: "silksong".to_string(),
                version: "1.0.0".to_string(),
                platform: "windows".to_string(),
                title: "Hollow Knight: Silksong".to_string(),
                install_path: "/games/silksong".to_string(),
                size_bytes: 2048,
                playtime_seconds: 0,
                last_played_at: None,
                installed_at: now,
            })
            .unwrap();

        for (gid, fav, cols) in [
            ("hollow-knight", true, vec!["Indie Gems".to_string()]),
            ("celeste-orig", false, vec!["indie gems".to_string()]),
            ("silksong", true, vec!["Indie Gems".to_string()]),
        ] {
            src_store
                .upsert_game_properties(&GamePropertiesRecord {
                    source_id: "src-a".to_string(),
                    game_id: gid.to_string(),
                    launch_args: String::new(),
                    env: BTreeMap::new(),
                    custom_executable: None,
                    custom_cover_path: None,
                    custom_hero_path: None,
                    proton_version: None,
                    save_dir_override: None,
                    favorite: fav,
                    hidden: false,
                    collections: cols,
                    note_markdown: String::new(),
                    moonlight_app_name: None,
                    play_status: String::new(),
                    personal_rating: 0,
                })
                .unwrap();
        }

        let fav_doc = build_collection_export_document(&src_store, "__favorites__").unwrap();
        assert_eq!(fav_doc.name, "Favorites");
        assert_eq!(fav_doc.games.len(), 2);

        let exported_doc = build_collection_export_document(&src_store, "Indie Gems").unwrap();
        assert_eq!(exported_doc.schema, COLLECTION_SCHEMA_V1);
        assert_eq!(exported_doc.name, "Indie Gems");
        assert_eq!(exported_doc.games.len(), 3);
        let serialized = serde_json::to_vec_pretty(&exported_doc).unwrap();

        let dst_store = Store::open_in_memory().unwrap();
        dst_store
            .upsert_installed_game(&opendepot_store::InstalledGameRecord {
                source_id: "src-a".to_string(),
                game_id: "hollow-knight".to_string(),
                version: "1.5.78".to_string(),
                platform: "windows".to_string(),
                title: "Hollow Knight".to_string(),
                install_path: "/dst/hk".to_string(),
                size_bytes: 1024,
                playtime_seconds: 0,
                last_played_at: None,
                installed_at: now,
            })
            .unwrap();
        dst_store
            .upsert_installed_game(&opendepot_store::InstalledGameRecord {
                source_id: "ext-other".to_string(),
                game_id: "celeste-repack".to_string(),
                version: "1.4.0".to_string(),
                platform: "windows".to_string(),
                title: "celeste".to_string(),
                install_path: "/dst/celeste".to_string(),
                size_bytes: 512,
                playtime_seconds: 0,
                last_played_at: None,
                installed_at: now,
            })
            .unwrap();

        let result = import_collection_json_bytes(&dst_store, &serialized).unwrap();
        assert_eq!(result.collection_name, "Indie Gems");
        assert_eq!(result.total_entries, 3);
        assert_eq!(result.matched_installed, 2);
        assert_eq!(result.added_to_wishlist, 1);

        let hk_props = dst_store
            .get_game_properties("src-a", "hollow-knight")
            .unwrap()
            .unwrap();
        assert_eq!(hk_props.collections, vec!["Indie Gems".to_string()]);
        let celeste_props = dst_store
            .get_game_properties("ext-other", "celeste-repack")
            .unwrap()
            .unwrap();
        assert_eq!(celeste_props.collections, vec!["Indie Gems".to_string()]);

        let wishlist = dst_store.list_wishlist().unwrap();
        assert_eq!(wishlist.len(), 1);
        assert_eq!(wishlist[0].title, "Hollow Knight: Silksong");
    }

    #[test]
    fn collection_import_rejects_oversized_invalid_schema_symlinks_and_too_many_games() {
        let store = Store::open_in_memory().unwrap();

        assert!(import_collection_json_bytes(&store, b"").is_err());
        assert!(import_collection_json_bytes(&store, b"{not json").is_err());

        let wrong_schema = serde_json::json!({
            "schema": "other-v2",
            "name": "Bad",
            "exported_at": "2026-01-01T00:00:00Z",
            "games": []
        })
        .to_string();
        assert!(import_collection_json_bytes(&store, wrong_schema.as_bytes()).is_err());

        let oversized = vec![b' '; MAX_COLLECTION_JSON_BYTES + 1];
        assert!(import_collection_json_bytes(&store, &oversized).is_err());

        let too_many_games: Vec<CollectionExportGameEntry> = (0..=MAX_COLLECTION_GAMES)
            .map(|i| CollectionExportGameEntry {
                game_id: format!("g-{i}"),
                title: format!("Game {i}"),
                steam_app_id: None,
                version: "1.0".to_string(),
                source_id: "src".to_string(),
            })
            .collect();
        let big_doc = CollectionExportDocument {
            schema: COLLECTION_SCHEMA_V1.to_string(),
            name: "Huge".to_string(),
            exported_at: "2026-01-01T00:00:00Z".to_string(),
            games: too_many_games,
        };
        let big_bytes = serde_json::to_vec(&big_doc).unwrap();
        assert!(import_collection_json_bytes(&store, &big_bytes).is_err());

        let dir = unique_test_dir("collection-file-validate");
        let valid_file = dir.join("valid.json");
        std::fs::write(&valid_file, b"{}").unwrap();
        assert_eq!(
            read_validated_collection_json_file(&valid_file).unwrap(),
            b"{}"
        );

        let oversized_file = dir.join("huge.json");
        let f = std::fs::File::create(&oversized_file).unwrap();
        f.set_len((MAX_COLLECTION_JSON_BYTES as u64) + 1).unwrap();
        drop(f);
        assert!(read_validated_collection_json_file(&oversized_file).is_err());

        #[cfg(unix)]
        {
            let link = dir.join("link.json");
            std::os::unix::fs::symlink(&valid_file, &link).unwrap();
            let err = read_validated_collection_json_file(&link).unwrap_err();
            assert!(err.contains("symlinks"));
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_schedule_validation_and_legacy_settings_compatibility() {
        let valid = validate_and_normalize_schedule(DownloadScheduleSettings {
            schedule_enabled: true,
            start_hour: 23,
            end_hour: 7,
            off_peak_download_kbps: 20480,
            pause_on_battery: true,
            after_queue_action: "SLEEP".to_string(),
        })
        .unwrap();
        assert_eq!(valid.after_queue_action, "sleep");

        assert!(
            validate_and_normalize_schedule(DownloadScheduleSettings {
                start_hour: 24,
                ..DownloadScheduleSettings::default()
            })
            .is_err()
        );
        assert!(
            validate_and_normalize_schedule(DownloadScheduleSettings {
                end_hour: 25,
                ..DownloadScheduleSettings::default()
            })
            .is_err()
        );
        assert!(
            validate_and_normalize_schedule(DownloadScheduleSettings {
                after_queue_action: "reboot".to_string(),
                ..DownloadScheduleSettings::default()
            })
            .is_err()
        );

        let legacy_json = r#"{
            "install_dir": "/games",
            "seed_after_download": true,
            "upload_limit_kbps": 4096,
            "unload_webview_on_close": true,
            "prefer_dht_fallback": true
        }"#;
        let parsed: AppSettings = serde_json::from_str(legacy_json).unwrap();
        assert!(!parsed.download_schedule.schedule_enabled);
        assert_eq!(parsed.download_schedule.after_queue_action, "none");

        let mut cfg = parsed;
        cfg.download_limit_kbps = 2000;
        cfg.download_schedule = valid;
        assert_eq!(effective_download_limit_for_settings(&cfg, 23), (true, 20480));
        assert_eq!(effective_download_limit_for_settings(&cfg, 3), (true, 20480));
        assert_eq!(effective_download_limit_for_settings(&cfg, 14), (false, 2000));
        assert_eq!(cfg.default_moonlight_host, "");
        assert_eq!(cfg.max_seeding_ratio, 0.0);
    }

    #[test]
    fn moonlight_app_name_resolution_prefers_explicit_then_override_then_title() {
        let store = Store::open_in_memory().unwrap();
        let now = Utc::now();
        store
            .upsert_installed_game(&opendepot_store::InstalledGameRecord {
                source_id: "src-a".to_string(),
                game_id: "hollow-knight".to_string(),
                version: "1.5.78".to_string(),
                platform: "windows".to_string(),
                title: "Hollow Knight".to_string(),
                install_path: "/games/hk".to_string(),
                size_bytes: 1024,
                playtime_seconds: 0,
                last_played_at: None,
                installed_at: now,
            })
            .unwrap();

        assert_eq!(
            resolve_moonlight_app_name_for_game(&store, "hollow-knight", None).unwrap(),
            "Hollow Knight"
        );

        store
            .upsert_game_properties(&GamePropertiesRecord {
                source_id: "src-a".to_string(),
                game_id: "hollow-knight".to_string(),
                moonlight_app_name: Some("Hollow Knight Sunshine".to_string()),
                ..Default::default()
            })
            .unwrap();

        assert_eq!(
            resolve_moonlight_app_name_for_game(&store, "hollow-knight", None).unwrap(),
            "Hollow Knight Sunshine"
        );
        assert_eq!(
            resolve_moonlight_app_name_for_game(&store, "hollow-knight", Some("Desktop")).unwrap(),
            "Desktop"
        );
    }

    #[test]
    fn validate_openable_save_dir_checks_exists_directory_and_rejects_symlinks() {
        assert!(validate_openable_save_dir(Path::new("")).is_err());

        let dir = unique_test_dir("open-save-folder");
        std::fs::create_dir_all(&dir).unwrap();
        let save_dir = dir.join("saves");
        std::fs::create_dir_all(&save_dir).unwrap();
        let file_path = dir.join("not-a-dir.sav");
        std::fs::write(&file_path, b"data").unwrap();

        assert!(validate_openable_save_dir(&save_dir).is_ok());
        assert!(validate_openable_save_dir(&file_path).is_err());
        assert!(validate_openable_save_dir(&dir.join("missing")).is_err());

        #[cfg(unix)]
        {
            let link_path = dir.join("symlink-saves");
            std::os::unix::fs::symlink(&save_dir, &link_path).unwrap();
            assert!(validate_openable_save_dir(&link_path).is_err());
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn window_chrome_info_maps_platforms_consistently() {
        assert_eq!(
            window_chrome_info_for_platform("macos"),
            WindowChromeInfoView {
                platform: "macos".to_string(),
                custom_controls: false,
                macos_overlay_inset: true,
            }
        );
        assert_eq!(
            window_chrome_info_for_platform("windows"),
            WindowChromeInfoView {
                platform: "windows".to_string(),
                custom_controls: true,
                macos_overlay_inset: false,
            }
        );
        assert_eq!(
            window_chrome_info_for_platform("linux"),
            WindowChromeInfoView {
                platform: "linux".to_string(),
                custom_controls: true,
                macos_overlay_inset: false,
            }
        );
        assert_eq!(
            window_chrome_info_for_platform("freebsd"),
            WindowChromeInfoView {
                platform: "linux".to_string(),
                custom_controls: true,
                macos_overlay_inset: false,
            }
        );
    }

    #[test]
    fn batch_update_games_applies_collections_status_favorite_and_validates_inputs() {
        let store = Store::open_in_memory().unwrap();
        let now = Utc::now();
        for (src, gid, title) in [
            ("src-a", "hollow-knight", "Hollow Knight"),
            ("src-a", "celeste", "Celeste"),
            ("src-b", "hades", "Hades"),
        ] {
            store
                .upsert_installed_game(&opendepot_store::InstalledGameRecord {
                    source_id: src.to_string(),
                    game_id: gid.to_string(),
                    version: "1.0.0".to_string(),
                    platform: "windows".to_string(),
                    title: title.to_string(),
                    install_path: format!("/games/{gid}"),
                    size_bytes: 1024,
                    playtime_seconds: 0,
                    last_played_at: None,
                    installed_at: now,
                })
                .unwrap();
        }

        store
            .upsert_game_properties(&GamePropertiesRecord {
                source_id: "src-a".to_string(),
                game_id: "hollow-knight".to_string(),
                collections: vec!["Indie".to_string(), "Keep".to_string()],
                note_markdown: "Existing note".to_string(),
                personal_rating: 5,
                ..Default::default()
            })
            .unwrap();

        let updated = batch_update_games_in_store(
            &store,
            vec![
                "hollow-knight".to_string(),
                "celeste".to_string(),
                "hollow-knight".to_string(),
                "not-installed-game".to_string(),
            ],
            Some("  indie ".to_string()),
            None,
            Some("PLAYING".to_string()),
            Some(true),
        )
        .unwrap();
        assert_eq!(updated, 2);

        let hk = store
            .get_game_properties("src-a", "hollow-knight")
            .unwrap()
            .unwrap();
        assert_eq!(hk.collections, vec!["Indie".to_string(), "Keep".to_string()]);
        assert_eq!(hk.play_status, "playing");
        assert!(hk.favorite);
        assert_eq!(hk.note_markdown, "Existing note");
        assert_eq!(hk.personal_rating, 5);

        let celeste = store
            .get_game_properties("src-a", "celeste")
            .unwrap()
            .unwrap();
        assert_eq!(celeste.collections, vec!["indie".to_string()]);
        assert_eq!(celeste.play_status, "playing");
        assert!(celeste.favorite);

        assert!(store.get_game_properties("src-b", "hades").unwrap().is_none());

        let updated_second = batch_update_games_in_store(
            &store,
            vec!["hollow-knight".to_string(), "celeste".to_string()],
            Some("Completed Shelf".to_string()),
            Some("INDIE".to_string()),
            Some("completed".to_string()),
            Some(false),
        )
        .unwrap();
        assert_eq!(updated_second, 2);

        let hk_after = store
            .get_game_properties("src-a", "hollow-knight")
            .unwrap()
            .unwrap();
        assert_eq!(
            hk_after.collections,
            vec!["Keep".to_string(), "Completed Shelf".to_string()]
        );
        assert_eq!(hk_after.play_status, "completed");
        assert!(!hk_after.favorite);

        let celeste_after = store
            .get_game_properties("src-a", "celeste")
            .unwrap()
            .unwrap();
        assert_eq!(celeste_after.collections, vec!["Completed Shelf".to_string()]);
        assert_eq!(celeste_after.play_status, "completed");
        assert!(!celeste_after.favorite);

        let cleared = batch_update_games_in_store(
            &store,
            vec!["celeste".to_string()],
            None,
            None,
            Some("".to_string()),
            None,
        )
        .unwrap();
        assert_eq!(cleared, 1);
        assert_eq!(
            store
                .get_game_properties("src-a", "celeste")
                .unwrap()
                .unwrap()
                .play_status,
            ""
        );

        assert!(
            batch_update_games_in_store(
                &store,
                vec!["hollow-knight".to_string()],
                None,
                None,
                Some("invalid-status".to_string()),
                None,
            )
            .is_err()
        );

        assert!(
            batch_update_games_in_store(
                &store,
                vec!["hollow-knight".to_string()],
                Some("   ".to_string()),
                None,
                None,
                None,
            )
            .is_err()
        );

        assert!(
            batch_update_games_in_store(
                &store,
                vec!["hollow-knight".to_string()],
                Some("a".repeat(MAX_BATCH_COLLECTION_NAME_LEN + 1)),
                None,
                None,
                None,
            )
            .is_err()
        );

        assert!(
            batch_update_games_in_store(
                &store,
                vec!["../escape".to_string()],
                None,
                None,
                None,
                Some(true),
            )
            .is_err()
        );

        let too_many: Vec<String> = (0..=MAX_BATCH_UPDATE_GAMES)
            .map(|idx| format!("game-{idx}"))
            .collect();
        assert!(
            batch_update_games_in_store(&store, too_many, None, None, None, Some(true)).is_err()
        );
    }

    #[test]
    fn compute_reordered_mod_ids_validates_direction_and_boundaries() {
        let initial = vec![
            "mod-a".to_string(),
            "mod-b".to_string(),
            "mod-c".to_string(),
        ];

        assert!(compute_reordered_mod_ids(&initial, "mod-b", "left").is_err());
        assert!(compute_reordered_mod_ids(&initial, "mod-missing", "up").is_err());

        let (top_up, changed_top) = compute_reordered_mod_ids(&initial, "mod-a", "up").unwrap();
        assert!(!changed_top);
        assert_eq!(top_up, initial);

        let (bottom_down, changed_bottom) =
            compute_reordered_mod_ids(&initial, "mod-c", "down").unwrap();
        assert!(!changed_bottom);
        assert_eq!(bottom_down, initial);

        let (moved_up, changed_up) = compute_reordered_mod_ids(&initial, "mod-b", "UP").unwrap();
        assert!(changed_up);
        assert_eq!(
            moved_up,
            vec!["mod-b".to_string(), "mod-a".to_string(), "mod-c".to_string()]
        );

        let (moved_down, changed_down) =
            compute_reordered_mod_ids(&initial, "mod-b", "down").unwrap();
        assert!(changed_down);
        assert_eq!(
            moved_down,
            vec!["mod-a".to_string(), "mod-c".to_string(), "mod-b".to_string()]
        );
    }

    #[test]
    fn mod_profile_name_validation_case_insensitive_upsert_and_cap() {
        let store = Store::open_in_memory().unwrap();
        store
            .upsert_installed_mod(&InstalledModRecord {
                source_id: "src-1".to_string(),
                game_id: "elden-ring".to_string(),
                mod_id: "mod-1".to_string(),
                name: "Seamless Coop".to_string(),
                version: "local".to_string(),
                target_subdir: String::new(),
                enabled: true,
                install_path: "/games/elden-ring".to_string(),
                load_order: 0,
            })
            .unwrap();

        assert!(validate_mod_profile_name("").is_err());
        assert!(validate_mod_profile_name("   ").is_err());
        assert!(validate_mod_profile_name(&"x".repeat(MAX_MOD_PROFILE_NAME_LEN + 1)).is_err());
        assert!(validate_mod_profile_name("bad\nname").is_err());
        assert_eq!(
            validate_mod_profile_name(&"a".repeat(MAX_MOD_PROFILE_NAME_LEN)).unwrap().len(),
            MAX_MOD_PROFILE_NAME_LEN
        );

        let first =
            save_mod_profile_in_store(&store, "src-1", "elden-ring", "  Co-op Preset ").unwrap();
        assert_eq!(first.name, "Co-op Preset");
        assert_eq!(first.enabled_mod_ids, vec!["mod-1".to_string()]);
        assert_eq!(first.mod_order, vec!["mod-1".to_string()]);

        let updated =
            save_mod_profile_in_store(&store, "src-1", "elden-ring", "co-op preset").unwrap();
        assert_eq!(updated.profile_id, first.profile_id);
        assert_eq!(updated.name, "co-op preset");
        assert_eq!(
            store.list_mod_profiles("src-1", "elden-ring").unwrap().len(),
            1
        );

        for idx in 1..MAX_MOD_PROFILES_PER_GAME {
            save_mod_profile_in_store(
                &store,
                "src-1",
                "elden-ring",
                &format!("Profile {idx:02}"),
            )
            .unwrap();
        }
        assert_eq!(
            store.list_mod_profiles("src-1", "elden-ring").unwrap().len(),
            MAX_MOD_PROFILES_PER_GAME
        );

        let cap_err =
            save_mod_profile_in_store(&store, "src-1", "elden-ring", "One Too Many").unwrap_err();
        assert!(cap_err.contains("maximum"));

        let update_at_cap =
            save_mod_profile_in_store(&store, "src-1", "elden-ring", "PROFILE 01").unwrap();
        assert_eq!(update_at_cap.name, "PROFILE 01");
        assert_eq!(
            store.list_mod_profiles("src-1", "elden-ring").unwrap().len(),
            MAX_MOD_PROFILES_PER_GAME
        );
    }

    #[test]
    fn compute_required_disk_headroom_applies_extraction_margin_and_saturates() {
        assert_eq!(compute_required_disk_headroom(0, false), 0);
        assert_eq!(compute_required_disk_headroom(0, true), 0);
        assert_eq!(
            compute_required_disk_headroom(1_000_000_000, false),
            1_000_000_000
        );
        assert_eq!(
            compute_required_disk_headroom(1_000_000_000, true),
            1_250_000_000
        );
        assert_eq!(compute_required_disk_headroom(u64::MAX, false), u64::MAX);
        assert_eq!(compute_required_disk_headroom(u64::MAX, true), u64::MAX);
        assert_eq!(
            compute_required_disk_headroom(u64::MAX - 10, true),
            u64::MAX
        );
    }

    #[test]
    fn select_suggested_library_folder_picks_highest_qualifying_alternate_drive() {
        let gib = 1024u64 * 1024 * 1024;
        let folders = vec![
            LibraryFolderView {
                folder_id: "drive-c".to_string(),
                label: "System SSD".to_string(),
                path: "/mnt/drive-c".to_string(),
                is_default: true,
                total_bytes: 500 * gib,
                free_bytes: 20 * gib,
                peerdeck_bytes: 100 * gib,
                other_bytes: 380 * gib,
                game_count: 3,
            },
            LibraryFolderView {
                folder_id: "drive-d".to_string(),
                label: "Games NVMe".to_string(),
                path: "/mnt/drive-d".to_string(),
                is_default: false,
                total_bytes: 1000 * gib,
                free_bytes: 80 * gib,
                peerdeck_bytes: 200 * gib,
                other_bytes: 720 * gib,
                game_count: 5,
            },
            LibraryFolderView {
                folder_id: "drive-e".to_string(),
                label: "Archive HDD".to_string(),
                path: "/mnt/drive-e".to_string(),
                is_default: false,
                total_bytes: 2000 * gib,
                free_bytes: 250 * gib,
                peerdeck_bytes: 50 * gib,
                other_bytes: 1700 * gib,
                game_count: 1,
            },
        ];

        let best = select_suggested_library_folder(&folders, "/mnt/drive-c/", None, 50 * gib)
            .expect("expected alternate folder suggestion");
        assert_eq!(best.folder_id, "drive-e");
        assert_eq!(best.label, "Archive HDD");
        assert_eq!(best.free_bytes, 250 * gib);

        let exclude_by_path =
            select_suggested_library_folder(&folders, "/mnt/drive-e", None, 50 * gib)
                .expect("expected drive-d when drive-e is target");
        assert_eq!(exclude_by_path.folder_id, "drive-d");

        let exclude_by_id =
            select_suggested_library_folder(&folders, "", Some("drive-e"), 50 * gib)
                .expect("expected drive-d when drive-e excluded by id");
        assert_eq!(exclude_by_id.folder_id, "drive-d");

        assert!(select_suggested_library_folder(&folders, "/mnt/drive-c", None, 300 * gib).is_none());
        assert!(select_suggested_library_folder(&folders, "/mnt/drive-e/", None, 100 * gib).is_none());
    }
}
