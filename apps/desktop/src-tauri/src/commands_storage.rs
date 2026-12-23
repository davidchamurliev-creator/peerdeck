use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use chrono::Utc;
use opendepot_runner::{
    RunnerError, inspect_drive_space, move_game_installation, open_in_file_manager,
    verify_all_files,
};
use opendepot_store::{GamePropertiesRecord, LibraryFolderRecord, clean_release_title};
use tauri::{AppHandle, State};
use walkdir::WalkDir;

use crate::autostart;
use crate::installer::detect_best_game_executable;
use crate::models::{
    AppSettings, DiscoveredPcGameView, DiskSpaceCheckView, GameProperties, InstalledGameView,
    LibraryFolderView, UploadPeerView, VerifyResult,
};
use crate::state::{
    AppState, emit_if_window_exists, expand_tilde_path, map_connection_type,
    validate_safe_id_segment,
};
use crate::trophies_sync::resolve_local_steam_app_id;

const MAX_DISCOVERED_PC_GAMES: usize = 150;
const MAX_DISCOVERY_SIZE_FILES: usize = 5_000;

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

#[tauri::command]
pub async fn check_install_disk_space(
    state: State<'_, AppState>,
    target_folder_id: Option<String>,
    required_bytes: u64,
) -> Result<DiskSpaceCheckView, String> {
    let default_install_dir = {
        let cfg = state.settings.read().await;
        cfg.install_dir.clone()
    };
    let install_root = resolve_target_install_root(
        &state,
        &default_install_dir,
        target_folder_id.as_deref(),
    );
    let (total_bytes, free_bytes) =
        tokio::task::spawn_blocking(move || inspect_drive_space(&install_root))
            .await
            .map_err(|e| format!("disk space check task failed: {e}"))?;

    let recommended_bytes = required_bytes.saturating_add(required_bytes / 3);
    if total_bytes == 0 {
        return Ok(DiskSpaceCheckView {
            free_bytes: 0,
            required_bytes,
            recommended_bytes,
            has_enough_space: true,
            warning_message: None,
        });
    }
    let has_enough_space = free_bytes >= required_bytes;
    let warning_message = if !has_enough_space {
        Some(format!(
            "Not enough free disk space: {} available, {} required ({} recommended for extraction).",
            format_storage_bytes(free_bytes),
            format_storage_bytes(required_bytes),
            format_storage_bytes(recommended_bytes),
        ))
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
        has_enough_space,
        warning_message,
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

fn discover_pc_game_folders_in_roots(
    roots: Vec<(PathBuf, String)>,
    installed_canonical_paths: &HashSet<PathBuf>,
) -> Vec<DiscoveredPcGameView> {
    let mut seen_game_dirs: HashSet<PathBuf> = installed_canonical_paths.clone();
    let mut discovered = Vec::new();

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
            if !seen_game_dirs.insert(canonical_subdir) {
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
        let roots = collect_pc_game_library_roots(&library_folders);
        discover_pc_game_folders_in_roots(roots, &installed_paths)
    })
    .await
    .map_err(|e| format!("pc game auto-discovery task failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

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

        let discovered = discover_pc_game_folders_in_roots(
            vec![(games_root.clone(), "Games Folder".to_string())],
            &installed_set,
        );

        assert_eq!(discovered.len(), 1);
        assert_eq!(discovered[0].title, "Hollywood Animal");
        assert_eq!(discovered[0].executable, "HollywoodAnimal.exe");
        assert_eq!(discovered[0].size_bytes, 6144);
        assert_eq!(discovered[0].launcher_hint, "Games Folder");
        assert_eq!(
            PathBuf::from(&discovered[0].folder_path),
            hollywood_dir
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}
