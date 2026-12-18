use std::collections::HashSet;
use std::path::PathBuf;

use chrono::Utc;
use opendepot_p2p::ContentEngine;
use opendepot_store::{DownloadRecord, GamePropertiesRecord, InstalledGameRecord};
use tauri::{AppHandle, State};
use tracing::warn;

use crate::local_host::{LocalGameMetadataPatch, scan_game_folder_blocking};
use crate::metadata::{
    download_and_cache_artwork, import_custom_artwork, scan_root_games_folder_blocking,
    search_artwork_candidates,
};
use crate::models::{
    AddLocalGameRequest, ArtworkCandidateView, ArtworkUrlsResult, BulkScanGameCandidate,
    BulkScanResult, CatalogEntryView, FolderScanResult, InstalledGameView, ShareInfo,
    UpdateLocalGameRequest,
};
use crate::state::{
    AppState, TrackedDownload, catalog_entry_to_view, emit_if_window_exists, expand_tilde_path,
};

#[tauri::command]
pub async fn pick_folder() -> Result<Option<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let output = tokio::process::Command::new("osascript")
            .args([
                "-e",
                "POSIX path of (choose folder with prompt \"Select game folder\")",
            ])
            .output()
            .await
            .map_err(|e| format!("failed to open macOS folder picker: {e}"))?;
        if !output.status.success() {
            return Ok(None);
        }
        let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if raw.is_empty() {
            return Ok(None);
        }
        let cleaned = if raw.len() > 1 {
            raw.trim_end_matches('/').to_string()
        } else {
            raw
        };
        Ok(Some(cleaned))
    }

    #[cfg(target_os = "windows")]
    {
        let script = "[System.Reflection.Assembly]::LoadWithPartialName('System.windows.forms') | Out-Null; $f = New-Object System.Windows.Forms.FolderBrowserDialog; $f.Description = 'Select game folder'; if ($f.ShowDialog() -eq 'OK') { Write-Output $f.SelectedPath }";
        let output = tokio::process::Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", script])
            .output()
            .await
            .map_err(|e| format!("failed to open Windows folder picker: {e}"))?;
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
                "--directory",
                "--title=Select game folder",
            ])
            .output()
            .await
            .map_err(|e| format!("failed to open Linux folder picker: {e}"))?;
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
pub async fn pick_image_file() -> Result<Option<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let output = tokio::process::Command::new("osascript")
            .args([
                "-e",
                "POSIX path of (choose file with prompt \"Select image\" of type {\"public.png\", \"public.jpeg\", \"org.webmproject.webp\"})",
            ])
            .output()
            .await
            .map_err(|e| format!("failed to open macOS image picker: {e}"))?;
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
        let script = "[System.Reflection.Assembly]::LoadWithPartialName('System.windows.forms') | Out-Null; $f = New-Object System.Windows.Forms.OpenFileDialog; $f.Filter = 'Images (*.png;*.jpg;*.jpeg;*.webp)|*.png;*.jpg;*.jpeg;*.webp'; $f.Title = 'Select image'; if ($f.ShowDialog() -eq 'OK') { Write-Output $f.FileName }";
        let output = tokio::process::Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", script])
            .output()
            .await
            .map_err(|e| format!("failed to open Windows image picker: {e}"))?;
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
                "--title=Select image",
                "--file-filter=Images | *.png *.jpg *.jpeg *.webp",
            ])
            .output()
            .await
            .map_err(|e| format!("failed to open Linux image picker: {e}"))?;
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
pub async fn scan_game_folder(folder_path: String) -> Result<FolderScanResult, String> {
    let trimmed = folder_path.trim().to_string();
    if trimmed.is_empty() {
        return Err("folder path cannot be empty".to_string());
    }
    let path = expand_tilde_path(&trimmed);
    tokio::task::spawn_blocking(move || scan_game_folder_blocking(&path))
        .await
        .map_err(|e| format!("folder scan task failed: {e}"))?
}

#[tauri::command]
pub async fn scan_games_root(
    state: State<'_, AppState>,
    root_path: String,
) -> Result<BulkScanResult, String> {
    let trimmed = root_path.trim().to_string();
    if trimmed.is_empty() {
        return Err("root folder path cannot be empty".to_string());
    }
    let expanded = expand_tilde_path(&trimmed);
    let existing_folders: Vec<String> = state
        .local_host
        .load_local_games()
        .unwrap_or_default()
        .into_iter()
        .map(|g| g.folder_path)
        .collect();

    let scan_root = expanded.clone();
    let items = tokio::task::spawn_blocking(move || {
        scan_root_games_folder_blocking(&scan_root, &existing_folders)
    })
    .await
    .map_err(|e| format!("bulk scan task failed: {e}"))??;

    let games = items
        .into_iter()
        .filter(|item| !item.already_shared)
        .map(|item| BulkScanGameCandidate {
            folder_path: item.folder_path,
            suggested_title: item.suggested_title,
            suggested_game_id: item.suggested_game_id,
            platform: item.platform,
            total_size_bytes: item.total_size_bytes,
            file_count: item.file_count,
            executables: item.executables,
        })
        .collect();

    Ok(BulkScanResult {
        root_path: expanded.to_string_lossy().to_string(),
        games,
    })
}

#[tauri::command]
pub async fn add_local_game(
    app: AppHandle,
    state: State<'_, AppState>,
    request: AddLocalGameRequest,
) -> Result<CatalogEntryView, String> {
    let expanded_folder = expand_tilde_path(request.folder_path.trim());
    let normalized_request = AddLocalGameRequest {
        folder_path: expanded_folder.to_string_lossy().to_string(),
        ..request
    };

    let iroh_node = match state.ensure_iroh_node().await {
        Ok(node) => Some(node),
        Err(err) => {
            warn!(error = %err, "iroh node unavailable while adding local game");
            None
        }
    };

    let mut resolved_cover = normalized_request.cover_url.clone();
    let mut resolved_hero = normalized_request.hero_url.clone();
    let slug_id = crate::local_host::slugify_game_id(
        if normalized_request.game_id.trim().is_empty() {
            normalized_request.title.trim()
        } else {
            normalized_request.game_id.trim()
        },
    );

    if resolved_cover.is_none() && normalized_request.auto_fetch_artwork.unwrap_or(true) {
        let sgdb_key = state.settings.read().await.steamgriddb_api_key.clone();
        if let Ok(candidates) =
            search_artwork_candidates(&normalized_request.title, sgdb_key.as_deref()).await
            && let Some(best) = candidates.first()
        {
            if let Ok(cached) = download_and_cache_artwork(
                state.local_host.source_dir(),
                &slug_id,
                Some(&best.cover_url),
                best.hero_url.as_deref(),
            )
            .await
            {
                resolved_cover = cached.cover_rel_path.or_else(|| Some(best.cover_url.clone()));
                resolved_hero = cached.hero_rel_path.or_else(|| best.hero_url.clone());
            } else {
                resolved_cover = Some(best.cover_url.clone());
                resolved_hero = best.hero_url.clone();
            }
        }
    }

    let engine = state.ensure_engine().await?;
    let (bundle, shared_game, progress) = state
        .local_host
        .add_and_share_game(&engine, &normalized_request, resolved_cover, resolved_hero)
        .await?;

    if let Some(ref node) = iroh_node {
        node.set_catalog_source_dir(state.local_host.source_dir().to_path_buf())
            .await;
        node.register_shared_game(
            shared_game.game_id.clone(),
            shared_game.version.clone(),
            PathBuf::from(&shared_game.folder_path),
        )
        .await;
    }

    let source_doc = bundle.source.clone();
    let sync_result = state.verify_and_ingest_bundle(bundle, None)?;

    let installed_record = InstalledGameRecord {
        source_id: sync_result.source_id.clone(),
        game_id: shared_game.game_id.clone(),
        version: shared_game.version.clone(),
        platform: shared_game.platform.clone(),
        title: shared_game.title.clone(),
        install_path: shared_game.folder_path.clone(),
        size_bytes: shared_game.total_size_bytes,
        playtime_seconds: 0,
        last_played_at: None,
        installed_at: Utc::now(),
    };
    state
        .store
        .upsert_installed_game(&installed_record)
        .map_err(|e| e.to_string())?;

    let download_id = format!("seed-{}-{}", shared_game.game_id, shared_game.version);
    let download_record = DownloadRecord {
        download_id: download_id.clone(),
        source_id: sync_result.source_id.clone(),
        game_id: shared_game.game_id.clone(),
        title: shared_game.title.clone(),
        version: shared_game.version.clone(),
        platform: shared_game.platform.clone(),
        infohash: progress.infohash,
        state: "seeding".to_string(),
        progress_percent: 100.0,
        downloaded_bytes: shared_game.total_size_bytes,
        total_bytes: shared_game.total_size_bytes,
        install_path: shared_game.folder_path.clone(),
        error_message: None,
        updated_at: Utc::now(),
    };
    state
        .store
        .upsert_download(&download_record)
        .map_err(|e| e.to_string())?;

    {
        let mut guard = state.downloads.write().await;
        guard.insert(
            download_id,
            TrackedDownload {
                record: download_record,
                download_speed_bps: progress.download_speed_bps,
                upload_speed_bps: progress.upload_speed_bps,
                peers: progress.peers,
                connection_type: Some("lan_direct".to_string()),
                target_folder_id: None,
            },
        );
    }

    if let Ok(source_views) = state.build_source_views() {
        emit_if_window_exists(&app, "sources-updated", source_views);
    }
    if let Ok(installed_views) = state.build_installed_views() {
        emit_if_window_exists(&app, "library-updated", installed_views);
    }
    let dl_views = state.build_download_views().await;
    emit_if_window_exists(&app, "downloads-updated", dl_views);

    if let Some(dht) = state.ensure_dht_client() {
        let peers_for_dht: Vec<String> = state
            .store
            .list_swarm_peers_for_source(&sync_result.source_id)
            .unwrap_or_default()
            .into_iter()
            .map(|p| p.peer_node_id)
            .collect();
        let source_dir = state.local_host.source_dir().to_path_buf();
        let keys_dir = state.local_host.keys_dir().to_path_buf();
        let self_iroh = state.local_host.iroh_node_id();
        drop(tokio::task::spawn_blocking(move || {
            let temp_host = crate::local_host::LocalHost::from_dirs(source_dir, keys_dir, self_iroh);
            let _ = temp_host.publish_dht_swarm_pointer(&dht, peers_for_dht);
        }));
    }

    let entries = state
        .store
        .search_catalog("", Some(&sync_result.source_id), None)
        .map_err(|e| e.to_string())?;
    let entry = entries
        .into_iter()
        .find(|item| item.entry.game_id == shared_game.game_id)
        .map(|item| item.entry)
        .ok_or_else(|| "added local game missing from catalog".to_string())?;
    let manifest = state
        .store
        .get_manifest(
            &sync_result.source_id,
            &entry.game_id,
            &entry.version,
            &entry.platform,
        )
        .map_err(|e| e.to_string())?;
    let mut installed_keys = HashSet::new();
    installed_keys.insert((sync_result.source_id.clone(), shared_game.game_id.clone()));

    Ok(catalog_entry_to_view(
        &state,
        &source_doc,
        &entry,
        manifest.as_ref(),
        None,
        &installed_keys,
    ))
}

#[tauri::command]
pub async fn unshare_local_game(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: String,
) -> Result<(), String> {
    let (removed, maybe_bundle) = state.local_host.unshare_game(&game_id).await?;
    if let Some(shared) = removed {
        if let Some(node) = state.iroh.lock().await.clone() {
            node.unregister_shared_game(&shared.game_id, &shared.version)
                .await;
        }
        if let Some(engine) = state.engine.lock().await.clone() {
            let _ = engine.remove(&shared.infohash, false).await;
        }
        let seed_ids: Vec<String> = {
            let guard = state.downloads.read().await;
            guard
                .values()
                .filter(|d| d.record.game_id == shared.game_id && d.record.state == "seeding")
                .map(|d| d.record.download_id.clone())
                .collect()
        };
        if !seed_ids.is_empty() {
            let mut guard = state.downloads.write().await;
            for dl_id in seed_ids {
                guard.remove(&dl_id);
                let _ = state.store.remove_download(&dl_id);
            }
        }
    }

    if let Some(bundle) = maybe_bundle {
        let _ = state.verify_and_ingest_bundle(bundle, None);
    }

    if let Ok(views) = state.build_source_views() {
        emit_if_window_exists(&app, "sources-updated", views);
    }
    if let Ok(views) = state.build_installed_views() {
        emit_if_window_exists(&app, "library-updated", views);
    }
    let dl_views = state.build_download_views().await;
    emit_if_window_exists(&app, "downloads-updated", dl_views);

    if let Some(dht) = state.ensure_dht_client()
        && let Some(source_id) = state.local_host.read_existing_source_id()
    {
        let peers_for_dht: Vec<String> = state
            .store
            .list_swarm_peers_for_source(&source_id)
            .unwrap_or_default()
            .into_iter()
            .map(|p| p.peer_node_id)
            .collect();
        let source_dir = state.local_host.source_dir().to_path_buf();
        let keys_dir = state.local_host.keys_dir().to_path_buf();
        let self_iroh = state.local_host.iroh_node_id();
        drop(tokio::task::spawn_blocking(move || {
            let temp_host =
                crate::local_host::LocalHost::from_dirs(source_dir, keys_dir, self_iroh);
            let _ = temp_host.publish_dht_swarm_pointer(&dht, peers_for_dht);
        }));
    }
    Ok(())
}

#[tauri::command]
pub async fn update_local_game(
    app: AppHandle,
    state: State<'_, AppState>,
    request: UpdateLocalGameRequest,
) -> Result<CatalogEntryView, String> {
    let patch = LocalGameMetadataPatch {
        title: Some(request.title.clone()),
        version: Some(request.version.clone()),
        executable: Some(request.executable.clone()),
        genres: Some(request.genres.clone()),
        summary: Some(request.summary.clone()),
        cover_url: None,
        hero_url: None,
    };

    let updated = state
        .local_host
        .update_game_metadata(&request.game_id, patch)
        .await?
        .ok_or_else(|| format!("local shared game not found: {}", request.game_id))?;

    let (bundle, shared_game) = updated;
    let source_doc = bundle.source.clone();
    let sync = state.verify_and_ingest_bundle(bundle, None)?;

    if let Ok(Some(mut inst)) = state
        .store
        .get_installed_game(&sync.source_id, &shared_game.game_id)
    {
        inst.title = shared_game.title.clone();
        inst.version = shared_game.version.clone();
        let _ = state.store.upsert_installed_game(&inst);
    }

    if let Ok(views) = state.build_source_views() {
        emit_if_window_exists(&app, "sources-updated", views);
    }
    if let Ok(views) = state.build_installed_views() {
        emit_if_window_exists(&app, "library-updated", views);
    }

    let entry = state
        .store
        .search_catalog("", Some(&sync.source_id), None)
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|item| item.entry.game_id == shared_game.game_id)
        .map(|item| item.entry)
        .ok_or_else(|| "updated game missing from catalog".to_string())?;
    let manifest = state
        .store
        .get_manifest(
            &sync.source_id,
            &entry.game_id,
            &entry.version,
            &entry.platform,
        )
        .map_err(|e| e.to_string())?;
    let mut installed_keys = HashSet::new();
    installed_keys.insert((sync.source_id, shared_game.game_id));

    Ok(catalog_entry_to_view(
        &state,
        &source_doc,
        &entry,
        manifest.as_ref(),
        None,
        &installed_keys,
    ))
}

#[tauri::command]
pub async fn stop_seeding_local_game(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: String,
) -> Result<(), String> {
    let maybe_updated = state.local_host.stop_seeding_local_game(&game_id)?;
    if let Some(shared) = maybe_updated {
        if let Some(node) = state.iroh.lock().await.clone() {
            node.unregister_shared_game(&shared.game_id, &shared.version)
                .await;
        }
        if let Some(engine) = state.engine.lock().await.clone() {
            let _ = engine.remove(&shared.infohash, false).await;
        }
        let seed_ids: Vec<String> = {
            let guard = state.downloads.read().await;
            guard
                .values()
                .filter(|d| d.record.game_id == shared.game_id && d.record.state == "seeding")
                .map(|d| d.record.download_id.clone())
                .collect()
        };
        if !seed_ids.is_empty() {
            let mut guard = state.downloads.write().await;
            for dl_id in seed_ids {
                guard.remove(&dl_id);
                let _ = state.store.remove_download(&dl_id);
            }
        }
    }

    let dl_views = state.build_download_views().await;
    emit_if_window_exists(&app, "downloads-updated", dl_views);

    if let Some(dht) = state.ensure_dht_client()
        && let Some(source_id) = state.local_host.read_existing_source_id()
    {
        let peers_for_dht: Vec<String> = state
            .store
            .list_swarm_peers_for_source(&source_id)
            .unwrap_or_default()
            .into_iter()
            .map(|p| p.peer_node_id)
            .collect();
        let source_dir = state.local_host.source_dir().to_path_buf();
        let keys_dir = state.local_host.keys_dir().to_path_buf();
        let self_iroh = state.local_host.iroh_node_id();
        drop(tokio::task::spawn_blocking(move || {
            let temp_host =
                crate::local_host::LocalHost::from_dirs(source_dir, keys_dir, self_iroh);
            let _ = temp_host.publish_dht_swarm_pointer(&dht, peers_for_dht);
        }));
    }
    Ok(())
}

fn enrich_share_info_with_swarm(state: &AppState, mut info: ShareInfo) -> ShareInfo {
    if let Some(origin) = state.local_host.iroh_node_id() {
        let root_pk = state.local_host.root_public_key_hex();
        let peers: Vec<String> = if info.source_id.is_empty() {
            Vec::new()
        } else {
            state
                .store
                .list_swarm_peers_for_source(&info.source_id)
                .unwrap_or_default()
                .into_iter()
                .map(|p| p.peer_node_id)
                .collect()
        };
        let sid = if info.source_id.is_empty() {
            None
        } else {
            Some(info.source_id.as_str())
        };
        info.swarm_share_code = opendepot_p2p::IrohNode::format_swarm_share_code(
            &origin,
            root_pk.as_deref(),
            &peers,
            sid,
        );
    }
    info
}

#[tauri::command]
pub async fn get_share_info(state: State<'_, AppState>) -> Result<ShareInfo, String> {
    let info = state.local_host.share_info();
    Ok(enrich_share_info_with_swarm(&state, info))
}

#[tauri::command]
pub async fn start_local_sharing(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<ShareInfo, String> {
    let _ = state.ensure_iroh_node().await;
    let engine = state.ensure_engine().await?;
    let p2p_port = engine.listen_port().unwrap_or(0);
    let _ = state.local_host.ensure_source_ready(p2p_port).await?;
    let _ = state.resume_local_sharing(&app).await;
    let info = state.local_host.share_info();
    Ok(enrich_share_info_with_swarm(&state, info))
}

#[tauri::command]
pub async fn search_artwork(
    state: State<'_, AppState>,
    query: String,
) -> Result<Vec<ArtworkCandidateView>, String> {
    let sgdb_key = state.settings.read().await.steamgriddb_api_key.clone();
    let candidates = search_artwork_candidates(&query, sgdb_key.as_deref()).await?;
    let views = candidates
        .into_iter()
        .map(|item| {
            let (provider_label, source_label) = if item.provider == "steamgriddb" {
                ("SteamGridDB".to_string(), "SteamGridDB Community".to_string())
            } else {
                ("Steam Store".to_string(), "Steam Store HD".to_string())
            };
            ArtworkCandidateView {
                id: format!("{}-{}", item.provider, item.external_id),
                title: item.title,
                provider: provider_label,
                cover_url: item.cover_url,
                hero_url: item.hero_url,
                source_label,
            }
        })
        .collect();
    Ok(views)
}

#[tauri::command]
pub async fn apply_game_artwork(
    app: AppHandle,
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
    cover_url: Option<String>,
    hero_url: Option<String>,
) -> Result<Option<InstalledGameView>, String> {
    let cached = download_and_cache_artwork(
        state.local_host.source_dir(),
        &game_id,
        cover_url.as_deref(),
        hero_url.as_deref(),
    )
    .await?;

    let mut props = state
        .store
        .get_game_properties(&source_id, &game_id)
        .map_err(|e| e.to_string())?
        .unwrap_or_else(|| GamePropertiesRecord {
            source_id: source_id.clone(),
            game_id: game_id.clone(),
            ..Default::default()
        });

    if let Some(ref rel) = cached.cover_rel_path {
        props.custom_cover_path = Some(rel.clone());
    }
    if let Some(ref rel) = cached.hero_rel_path {
        props.custom_hero_path = Some(rel.clone());
    }
    state
        .store
        .upsert_game_properties(&props)
        .map_err(|e| e.to_string())?;

    if cached.cover_rel_path.is_some() || cached.hero_rel_path.is_some() {
        let patch = LocalGameMetadataPatch {
            title: None,
            version: None,
            executable: None,
            genres: None,
            summary: None,
            cover_url: cached.cover_rel_path.map(Some),
            hero_url: cached.hero_rel_path.map(Some),
        };
        if let Ok(Some((bundle, _))) = state.local_host.update_game_metadata(&game_id, patch).await {
            let _ = state.verify_and_ingest_bundle(bundle, None);
            if let Ok(src_views) = state.build_source_views() {
                emit_if_window_exists(&app, "sources-updated", src_views);
            }
        }
    }

    let views = state.build_installed_views()?;
    emit_if_window_exists(&app, "library-updated", views.clone());
    Ok(views
        .into_iter()
        .find(|v| v.source_id == source_id && v.game_id == game_id))
}

#[tauri::command]
pub async fn upload_custom_artwork(
    app: AppHandle,
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
    kind: String,
    file_path: String,
) -> Result<ArtworkUrlsResult, String> {
    let source_dir = state.local_host.source_dir().to_path_buf();
    let gid = game_id.clone();
    let k = kind.clone();
    let src = expand_tilde_path(file_path.trim());

    let rel_path = tokio::task::spawn_blocking(move || {
        import_custom_artwork(&source_dir, &gid, &k, &src)
    })
    .await
    .map_err(|e| format!("artwork import task failed: {e}"))??;

    let mut props = state
        .store
        .get_game_properties(&source_id, &game_id)
        .map_err(|e| e.to_string())?
        .unwrap_or_else(|| GamePropertiesRecord {
            source_id: source_id.clone(),
            game_id: game_id.clone(),
            ..Default::default()
        });

    if kind == "cover" {
        props.custom_cover_path = Some(rel_path.clone());
    } else if kind == "hero" {
        props.custom_hero_path = Some(rel_path.clone());
    }
    state
        .store
        .upsert_game_properties(&props)
        .map_err(|e| e.to_string())?;

    let patch = LocalGameMetadataPatch {
        title: None,
        version: None,
        executable: None,
        genres: None,
        summary: None,
        cover_url: if kind == "cover" {
            Some(Some(rel_path.clone()))
        } else {
            None
        },
        hero_url: if kind == "hero" {
            Some(Some(rel_path))
        } else {
            None
        },
    };
    if let Ok(Some((bundle, _))) = state.local_host.update_game_metadata(&game_id, patch).await {
        let _ = state.verify_and_ingest_bundle(bundle, None);
        if let Ok(src_views) = state.build_source_views() {
            emit_if_window_exists(&app, "sources-updated", src_views);
        }
    }

    if let Ok(views) = state.build_installed_views() {
        emit_if_window_exists(&app, "library-updated", views);
    }

    Ok(ArtworkUrlsResult {
        cover_url: state.resolve_artwork_display_url(props.custom_cover_path.as_deref()),
        hero_url: state.resolve_artwork_display_url(props.custom_hero_path.as_deref()),
    })
}
