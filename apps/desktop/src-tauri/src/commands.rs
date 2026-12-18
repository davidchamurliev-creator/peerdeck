use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chrono::Utc;
use opendepot_p2p::{
    ContentEngine, HttpsCatalogTransport, HybridCatalogSync, IrohDownloadProgress, IrohNode,
    P2pError,
};
use opendepot_runner::{
    LaunchOverrides, RunnerError, launch_and_track_with_overrides, uninstall_game_dir,
    verify_installed_files,
};
use opendepot_saves::{DEFAULT_MAX_BACKUPS, create_save_snapshot, store_rolling_backup};
use opendepot_social::PresenceActivity;
use opendepot_spec::{CatalogEntry, ManifestDocument, RevocationList, TrustStatus, TrustSummary};
use opendepot_store::{DownloadRecord, InstalledGameRecord, SwarmPeerRecord};
use opendepot_trust::evaluate_manifest;
use tauri::{AppHandle, Manager, State};
use tracing::{error, info, warn};

use crate::autostart;
use crate::commands_social_saves::resolve_save_dir_for_game;
use crate::commands_storage::{parse_launch_args, resolve_target_install_root};
use crate::local_host::probe_lan_peers;
use crate::models::{
    AppSettings, AttestationView, CatalogEntryView, DaemonStatus, DownloadView, GameDetailView,
    GameSwarmStatusView, InstalledGameView, LaunchResult, SourceView, SyncResult, VerifyResult,
};
use crate::state::{
    AppState, TrackedDownload, build_dht_config, catalog_entry_to_view, emit_if_window_exists,
    is_iroh_transport_label, map_connection_type, normalize_dht_public_key, source_to_view,
    validate_safe_id_segment,
};
use crate::swarm::{SwarmRpcRequest, announce_to_peers, collect_social_peer_ids};

#[tauri::command]
pub async fn list_sources(state: State<'_, AppState>) -> Result<Vec<SourceView>, String> {
    state.build_source_views()
}

#[tauri::command]
pub async fn add_source_iroh(
    app: AppHandle,
    state: State<'_, AppState>,
    code: String,
) -> Result<SourceView, String> {
    let parsed = IrohNode::parse_share_code(&code)
        .map_err(|e| format!("invalid Internet Share Code: {e}"))?;
    let iroh_node = state.ensure_iroh_node().await?;
    let pinned_keys = parsed
        .dht_public_key
        .as_deref()
        .map(|pk| vec![normalize_dht_public_key(pk)]);
    let (bundle, responder_peer) = state
        .fetch_catalog_with_swarm_fallback(
            Some(parsed.node_id.as_str()),
            parsed.source_id.as_deref(),
            parsed.dht_public_key.as_deref(),
            pinned_keys.as_deref(),
            &parsed.bootstrap_peers,
        )
        .await
        .map_err(|e| format!("failed to connect over Internet P2P: {e}"))?;

    if let Some(ref expected_sid) = parsed.source_id
        && bundle.source.payload.source_id != *expected_sid
    {
        return Err(format!(
            "source_id mismatch: expected {expected_sid}, got {}",
            bundle.source.payload.source_id
        ));
    }
    if responder_peer.as_deref() != Some(parsed.node_id.as_str()) {
        let already_stored = state
            .store
            .get_source(&bundle.source.payload.source_id)
            .map_err(|e| e.to_string())?
            .is_some();
        if pinned_keys.is_none() && !already_stored {
            return Err(
                "cannot accept unpinned catalog from a third-party swarm peer; use a Swarm Link with a root key"
                    .to_string(),
            );
        }
    }

    let origin_node_id = bundle.source.payload.transports.iroh_node_id.clone();
    let sync = state.verify_and_ingest_bundle(bundle, pinned_keys.as_deref())?;
    state
        .register_replicated_source_if_ready(&sync.source_id, origin_node_id.clone())
        .await;

    let now = Utc::now();
    let mut announce_targets = parsed.bootstrap_peers.clone();
    announce_targets.push(parsed.node_id.clone());
    if let Some(ref responder) = responder_peer {
        announce_targets.push(responder.clone());
    }
    for peer in &announce_targets {
        if let Ok(clean) = IrohNode::parse_node_id(peer)
            && clean != iroh_node.node_id()
        {
            let _ = state.store.upsert_swarm_peer(&SwarmPeerRecord {
                source_id: sync.source_id.clone(),
                game_id: "*".to_string(),
                version: "*".to_string(),
                peer_node_id: clean,
                has_catalog: true,
                has_game: false,
                last_seen_at: now,
            });
        }
    }

    let mut bg_targets = announce_targets;
    bg_targets.extend(collect_social_peer_ids(&state.social_store).await);
    let bg_node = iroh_node.clone();
    let bg_store = Arc::clone(&state.store);
    let bg_req = SwarmRpcRequest::Announce {
        source_id: sync.source_id.clone(),
        origin_node_id,
        game_id: "*".to_string(),
        version: "*".to_string(),
        has_catalog: true,
        has_game: false,
    };
    tauri::async_runtime::spawn(async move {
        announce_to_peers(bg_node, bg_store, bg_targets, bg_req).await;
    });

    let stored = state
        .store
        .get_source(&sync.source_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "source was not persisted after verification".to_string())?;

    if let Ok(views) = state.build_source_views() {
        emit_if_window_exists(&app, "sources-updated", views);
    }

    Ok(source_to_view(&stored, sync.entry_count))
}

#[tauri::command]
pub async fn add_source_https(
    app: AppHandle,
    state: State<'_, AppState>,
    url: String,
) -> Result<SourceView, String> {
    let trimmed = url.trim().to_string();
    if !trimmed.starts_with("https://") && !trimmed.starts_with("http://") {
        return Err("source URL must start with https:// or http://".to_string());
    }

    let bundle = HttpsCatalogTransport::fetch_bundle(&trimmed)
        .await
        .map_err(|e| format!("failed to fetch HTTPS source: {e}"))?;

    let sync = state.verify_and_ingest_bundle(bundle, None)?;
    let stored = state
        .store
        .get_source(&sync.source_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "source was not persisted after verification".to_string())?;

    if let Ok(views) = state.build_source_views() {
        emit_if_window_exists(&app, "sources-updated", views);
    }

    Ok(source_to_view(&stored, sync.entry_count))
}

#[tauri::command]
pub async fn add_source_dht(
    app: AppHandle,
    state: State<'_, AppState>,
    public_key: String,
    salt: Option<String>,
) -> Result<SourceView, String> {
    let dht_config = build_dht_config(&public_key, salt.as_deref());
    let dht_client = state
        .ensure_dht_client()
        .ok_or_else(|| "DHT client is unavailable".to_string())?;
    let engine = state.ensure_engine().await?;

    let bundle = HybridCatalogSync::sync_source(
        &[],
        Some(&dht_client),
        Some(&dht_config),
        Some(&engine),
        &state.catalog_cache_dir,
        &[],
        true,
    )
    .await
    .map_err(|e| format!("failed to fetch DHT BEP 44 source: {e}"))?;

    let sync = state.verify_and_ingest_bundle(bundle, None)?;
    let stored = state
        .store
        .get_source(&sync.source_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "DHT source was not persisted after verification".to_string())?;

    if let Ok(views) = state.build_source_views() {
        emit_if_window_exists(&app, "sources-updated", views);
    }

    Ok(source_to_view(&stored, sync.entry_count))
}

#[tauri::command]
pub async fn remove_source(
    app: AppHandle,
    state: State<'_, AppState>,
    source_id: String,
) -> Result<(), String> {
    state
        .store
        .remove_source(&source_id)
        .map_err(|e| e.to_string())?;
    if let Ok(views) = state.build_source_views() {
        emit_if_window_exists(&app, "sources-updated", views);
    }
    Ok(())
}

#[tauri::command]
pub async fn sync_source(
    app: AppHandle,
    state: State<'_, AppState>,
    source_id: String,
) -> Result<SyncResult, String> {
    let stored = state
        .store
        .get_source(&source_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("source not found: {source_id}"))?;

    let result = state.sync_stored_source(&stored).await?;
    if let Ok(views) = state.build_source_views() {
        emit_if_window_exists(&app, "sources-updated", views);
    }
    Ok(result)
}

#[tauri::command]
pub async fn sync_all_sources(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<SyncResult>, String> {
    let results = state.sync_all_stored_sources().await?;
    if let Ok(views) = state.build_source_views() {
        emit_if_window_exists(&app, "sources-updated", views);
    }
    Ok(results)
}

#[tauri::command]
pub async fn list_catalog(
    state: State<'_, AppState>,
    query: Option<String>,
    genre: Option<String>,
    source_id: Option<String>,
) -> Result<Vec<CatalogEntryView>, String> {
    let entries = state
        .store
        .search_catalog(
            query.as_deref().unwrap_or(""),
            source_id.as_deref(),
            genre.as_deref(),
        )
        .map_err(|e| e.to_string())?;

    let sources = state.store.list_sources().map_err(|e| e.to_string())?;
    let source_map: HashMap<String, _> = sources
        .into_iter()
        .map(|s| (s.source_id.clone(), s))
        .collect();

    let installed = state
        .store
        .list_installed_games()
        .map_err(|e| e.to_string())?;
    let installed_keys: HashSet<(String, String)> = installed
        .into_iter()
        .map(|g| (g.source_id, g.game_id))
        .collect();

    let mut rev_cache = HashMap::new();
    let mut views = Vec::with_capacity(entries.len());

    for stored_entry in entries {
        let Some(stored_source) = source_map.get(&stored_entry.source_id) else {
            continue;
        };

        if !rev_cache.contains_key(&stored_entry.source_id) {
            let rev = state
                .store
                .get_revocations(&stored_entry.source_id)
                .map_err(|e| e.to_string())?;
            rev_cache.insert(stored_entry.source_id.clone(), rev);
        }
        let revocations = rev_cache
            .get(&stored_entry.source_id)
            .and_then(|opt| opt.as_ref());

        let manifest = state
            .store
            .get_manifest(
                &stored_entry.source_id,
                &stored_entry.entry.game_id,
                &stored_entry.entry.version,
                &stored_entry.entry.platform,
            )
            .map_err(|e| e.to_string())?;

        views.push(catalog_entry_to_view(
            &state,
            &stored_source.document,
            &stored_entry.entry,
            manifest.as_ref(),
            revocations,
            &installed_keys,
        ));
    }

    Ok(views)
}

#[tauri::command]
pub async fn get_game_detail(
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
) -> Result<GameDetailView, String> {
    let stored_source = state
        .store
        .get_source(&source_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("source not found: {source_id}"))?;

    let installed_record = state
        .store
        .get_installed_game(&source_id, &game_id)
        .map_err(|e| e.to_string())?;

    let (catalog_entry, manifest) = match find_catalog_entry(&state, &source_id, &game_id) {
        Ok(entry) => {
            let manifest = state
                .store
                .get_manifest(&source_id, &entry.game_id, &entry.version, &entry.platform)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("manifest not found for {game_id}"))?;
            (entry, manifest)
        }
        Err(catalog_err) => {
            let inst = installed_record.as_ref().ok_or(catalog_err)?;
            let manifest = state
                .store
                .get_manifest(&source_id, &inst.game_id, &inst.version, &inst.platform)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("manifest not found for {game_id}"))?;
            let payload = &manifest.payload;
            let synthesized = CatalogEntry {
                game_id: payload.game_id.clone(),
                title: payload.title.clone(),
                version: payload.version.clone(),
                platform: payload.platform.clone(),
                summary: payload.metadata.summary.clone(),
                genres: payload.metadata.genres.clone(),
                license: payload.metadata.license.clone(),
                cover_url: payload.metadata.cover_url.clone(),
                hero_url: payload.metadata.hero_url.clone(),
                total_size_bytes: payload.distribution.total_size_bytes,
                manifest_path: format!(
                    "manifests/{}/{}/{}.json",
                    payload.game_id, payload.version, payload.platform
                ),
                manifest_sha256: String::new(),
                trust_summary: TrustSummary {
                    quorum_met: false,
                    valid_attestations: manifest.attestations.len(),
                    required_attestations: stored_source.document.payload.quorum.manifest_required,
                    revoked: false,
                    curators: Vec::new(),
                },
            };
            (synthesized, manifest)
        }
    };

    let revocations = state
        .store
        .get_revocations(&source_id)
        .map_err(|e| e.to_string())?;

    let installed = installed_record.is_some();
    let mut installed_keys = HashSet::new();
    if installed {
        installed_keys.insert((source_id.clone(), game_id.clone()));
    }

    let entry_view = catalog_entry_to_view(
        &state,
        &stored_source.document,
        &catalog_entry,
        Some(&manifest),
        revocations.as_ref(),
        &installed_keys,
    );

    let report = evaluate_manifest(
        &stored_source.document,
        &manifest,
        revocations.as_ref(),
        Utc::now(),
    );

    let curator_labels: HashMap<&str, &str> = stored_source
        .document
        .payload
        .curator_keys
        .iter()
        .map(|k| (k.key_id.as_str(), k.label.as_str()))
        .collect();

    let attestations = manifest
        .attestations
        .iter()
        .map(|att| {
            let label = curator_labels
                .get(att.payload.key_id.as_str())
                .map(|v| (*v).to_string())
                .unwrap_or_else(|| att.payload.key_id.clone());
            let checks = att
                .payload
                .checks
                .iter()
                .map(|c| match &c.version {
                    Some(ver) if !ver.is_empty() => format!("{} {}: {}", c.tool, ver, c.result),
                    _ => format!("{}: {}", c.tool, c.result),
                })
                .collect();
            AttestationView {
                key_id: att.payload.key_id.clone(),
                curator_label: label,
                checked_at: att.payload.checked_at.to_rfc3339(),
                checks,
                notes: att.payload.notes.clone(),
            }
        })
        .collect();

    let infohash = manifest
        .payload
        .distribution
        .infohash_v1
        .clone()
        .or_else(|| manifest.payload.distribution.infohash_v2.clone())
        .or_else(|| {
            manifest
                .payload
                .distribution
                .iroh_node_id
                .as_ref()
                .map(|id| format!("iroh:{id}"))
        })
        .or_else(|| manifest.payload.distribution.magnet_uri.clone())
        .unwrap_or_default();

    let save_paths = manifest
        .payload
        .launch
        .save_paths
        .iter()
        .map(|rule| format!("{}: {}", rule.os, rule.path))
        .collect();

    Ok(GameDetailView {
        entry: entry_view,
        release_date: manifest.payload.release_date.to_rfc3339(),
        executable: manifest.payload.launch.executable.clone(),
        infohash,
        web_seeds: manifest.payload.distribution.web_seeds.clone(),
        save_paths,
        attestations,
        revocation_reason: report.revocation_reason,
        warnings: report.warnings,
    })
}

#[tauri::command]
pub async fn list_installed_games(
    state: State<'_, AppState>,
) -> Result<Vec<InstalledGameView>, String> {
    state.build_installed_views()
}

#[tauri::command]
pub async fn install_game(
    app: AppHandle,
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
    target_folder_id: Option<String>,
) -> Result<DownloadView, String> {
    let stored_source = state
        .store
        .get_source(&source_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("source not found: {source_id}"))?;

    let catalog_entry = find_catalog_entry(&state, &source_id, &game_id)?;
    let manifest = state
        .store
        .get_manifest(
            &source_id,
            &catalog_entry.game_id,
            &catalog_entry.version,
            &catalog_entry.platform,
        )
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("manifest not found for {game_id}"))?;

    let revocations = state
        .store
        .get_revocations(&source_id)
        .map_err(|e| e.to_string())?;

    let report = evaluate_manifest(
        &stored_source.document,
        &manifest,
        revocations.as_ref(),
        Utc::now(),
    );

    if report.status != TrustStatus::Verified {
        return Err(match report.status {
            TrustStatus::Revoked => format!(
                "Cannot install revoked release: {}",
                report
                    .revocation_reason
                    .unwrap_or_else(|| "revoked by source curators".to_string())
            ),
            TrustStatus::InsufficientQuorum => format!(
                "Cannot install release with insufficient curator quorum ({}/{})",
                report.valid_curators.len(),
                report.required_quorum
            ),
            TrustStatus::Expired => "Cannot install release from an expired source".to_string(),
            TrustStatus::InvalidSignature => {
                "Cannot install release with invalid manifest signatures".to_string()
            }
            TrustStatus::RollbackDetected => {
                "Cannot install release because a rollback was detected".to_string()
            }
            TrustStatus::Verified => unreachable!(),
        });
    }

    let existing_download = {
        let guard = state.downloads.read().await;
        guard
            .values()
            .find(|d| {
                d.record.source_id == source_id
                    && d.record.game_id == game_id
                    && d.record.state != "error"
                    && d.record.state != "completed"
            })
            .map(|d| d.to_view())
    };
    if let Some(existing) = existing_download {
        return Ok(existing);
    }

    let existing_installed = state
        .store
        .get_installed_game(&source_id, &game_id)
        .map_err(|e| e.to_string())?;

    let default_install_dir = {
        let cfg = state.settings.read().await;
        cfg.install_dir.clone()
    };
    let install_root = resolve_target_install_root(
        &state,
        &default_install_dir,
        target_folder_id.as_deref(),
    );
    validate_safe_id_segment(&manifest.payload.game_id)?;
    let install_dir = if target_folder_id.is_none()
        && let Some(ref existing) = existing_installed
    {
        PathBuf::from(&existing.install_path)
    } else {
        install_root.join(&manifest.payload.game_id)
    };
    let use_delta = existing_installed.is_some() || dir_has_any_file(&install_dir);

    tokio::fs::create_dir_all(&install_dir)
        .await
        .map_err(|e| format!("failed to create install directory: {e}"))?;

    let mirrors = &stored_source.document.payload.transports.https_mirrors;
    let source_used_iroh =
        is_iroh_transport_label(stored_source.sync_state.transport_used.as_deref());
    let iroh_target = manifest
        .payload
        .distribution
        .iroh_node_id
        .clone()
        .or_else(|| stored_source.document.payload.transports.iroh_node_id.clone());

    let initial_peers = if source_used_iroh || mirrors.is_empty() {
        Vec::new()
    } else {
        probe_lan_peers(mirrors).await
    };

    if let Some(node_id) = iroh_target
        && (source_used_iroh || initial_peers.is_empty())
    {
        let iroh_node = state.ensure_iroh_node().await?;
        let candidate_peers = state
            .collect_swarm_peers_for_game(
                &manifest.payload.source_id,
                &manifest.payload.game_id,
                &manifest.payload.version,
                Some(node_id.as_str()),
            )
            .await;
        let download_id = format!(
            "dl-{}-{}-{}",
            manifest.payload.game_id,
            manifest.payload.version,
            Utc::now().timestamp_millis()
        );
        let record = DownloadRecord {
            download_id: download_id.clone(),
            source_id: manifest.payload.source_id.clone(),
            game_id: manifest.payload.game_id.clone(),
            title: manifest.payload.title.clone(),
            version: manifest.payload.version.clone(),
            platform: manifest.payload.platform.clone(),
            infohash: format!("iroh:{node_id}"),
            state: "downloading".to_string(),
            progress_percent: 0.0,
            downloaded_bytes: 0,
            total_bytes: manifest.payload.distribution.total_size_bytes,
            install_path: install_dir.to_string_lossy().to_string(),
            error_message: None,
            updated_at: Utc::now(),
        };
        state
            .store
            .upsert_download(&record)
            .map_err(|e| e.to_string())?;

        let initial_conn = Some(map_connection_type(
            &iroh_node.connection_kind_for_peer(&node_id),
        ));

        let tracked = TrackedDownload {
            record: record.clone(),
            download_speed_bps: 0,
            upload_speed_bps: 0,
            peers: candidate_peers.len().max(1),
            connection_type: initial_conn,
            target_folder_id: target_folder_id.clone(),
        };
        let view = tracked.to_view();

        {
            let mut guard = state.downloads.write().await;
            guard.insert(download_id.clone(), tracked);
        }

        spawn_iroh_download(
            app.clone(),
            iroh_node,
            candidate_peers,
            record,
            manifest,
            revocations,
            mirrors.clone(),
            use_delta,
        )
        .await;

        let all_views = state.build_download_views().await;
        emit_if_window_exists(&app, "downloads-updated", all_views);

        return Ok(view);
    }

    if !initial_peers.is_empty() {
        info!(peers = ?initial_peers, "discovered LAN P2P peers from source mirror");
    }

    let connection_type = if !initial_peers.is_empty() {
        Some("lan_direct".to_string())
    } else if !manifest.payload.distribution.web_seeds.is_empty() {
        Some("http_seed".to_string())
    } else {
        Some("internet_direct".to_string())
    };

    let engine = state.ensure_engine().await?;
    let progress =
        start_manifest_download(&engine, &manifest, mirrors, install_dir.clone(), initial_peers)
            .await?;

    let download_id = format!(
        "dl-{}-{}-{}",
        manifest.payload.game_id,
        manifest.payload.version,
        Utc::now().timestamp_millis()
    );
    let total_bytes = if progress.total_bytes > 0 {
        progress.total_bytes
    } else {
        manifest.payload.distribution.total_size_bytes
    };

    let record = DownloadRecord {
        download_id: download_id.clone(),
        source_id: manifest.payload.source_id.clone(),
        game_id: manifest.payload.game_id.clone(),
        title: manifest.payload.title.clone(),
        version: manifest.payload.version.clone(),
        platform: manifest.payload.platform.clone(),
        infohash: progress.infohash.clone(),
        state: "downloading".to_string(),
        progress_percent: progress.progress_percent,
        downloaded_bytes: progress.downloaded_bytes,
        total_bytes,
        install_path: install_dir.to_string_lossy().to_string(),
        error_message: None,
        updated_at: Utc::now(),
    };

    state
        .store
        .upsert_download(&record)
        .map_err(|e| e.to_string())?;

    let tracked = TrackedDownload {
        record,
        download_speed_bps: progress.download_speed_bps,
        upload_speed_bps: progress.upload_speed_bps,
        peers: progress.peers,
        connection_type,
        target_folder_id,
    };
    let view = tracked.to_view();

    {
        let mut guard = state.downloads.write().await;
        guard.insert(download_id, tracked);
    }

    let all_views = state.build_download_views().await;
    emit_if_window_exists(&app, "downloads-updated", all_views);

    Ok(view)
}

#[tauri::command]
pub async fn uninstall_game(
    app: AppHandle,
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
) -> Result<(), String> {
    let installed = state
        .store
        .get_installed_game(&source_id, &game_id)
        .map_err(|e| e.to_string())?;

    let is_local_source = state
        .local_host
        .read_existing_source_id()
        .as_deref()
        == Some(source_id.as_str());

    let matching_downloads: Vec<(String, String)> = {
        let guard = state.downloads.read().await;
        guard
            .values()
            .filter(|d| d.record.source_id == source_id && d.record.game_id == game_id)
            .map(|d| (d.record.download_id.clone(), d.record.infohash.clone()))
            .collect()
    };

    if !matching_downloads.is_empty() {
        let maybe_engine = { state.engine.lock().await.clone() };
        let mut guard = state.downloads.write().await;
        let mut cancels = state.iroh_cancels.write().await;
        for (dl_id, infohash) in matching_downloads {
            if let Some(flag) = cancels.remove(&dl_id) {
                flag.store(true, Ordering::SeqCst);
            }
            if !infohash.starts_with("iroh:")
                && let Some(ref engine) = maybe_engine
            {
                let _ = engine.remove(&infohash, false).await;
            }
            guard.remove(&dl_id);
            let _ = state.store.remove_download(&dl_id);
        }
    }

    if is_local_source {
        let (removed, maybe_bundle) = state.local_host.unshare_game(&game_id).await?;
        if let Some(shared) = removed {
            if let Some(node) = state.iroh.lock().await.clone() {
                node.unregister_shared_game(&shared.game_id, &shared.version)
                    .await;
            }
            if let Some(engine) = state.engine.lock().await.clone() {
                let _ = engine.remove(&shared.infohash, false).await;
            }
        } else if let Some(ref record) = installed
            && let Some(node) = state.iroh.lock().await.clone()
        {
            node.unregister_shared_game(&record.game_id, &record.version)
                .await;
        }
        if let Some(bundle) = maybe_bundle
            && let Err(err) = state.verify_and_ingest_bundle(bundle, None)
        {
            warn!(game_id = %game_id, error = %err, "failed to ingest updated local catalog during uninstall");
        }
        state
            .store
            .remove_installed_game(&source_id, &game_id)
            .map_err(|e| e.to_string())?;
        if let Ok(views) = state.build_source_views() {
            emit_if_window_exists(&app, "sources-updated", views);
        }
    } else if let Some(record) = installed {
        if let Some(node) = state.iroh.lock().await.clone() {
            node.unregister_shared_game(&record.game_id, &record.version)
                .await;
            let origin_id = state
                .store
                .get_source(&source_id)
                .ok()
                .flatten()
                .and_then(|s| s.document.payload.transports.iroh_node_id);
            let mut targets = collect_social_peer_ids(&state.social_store).await;
            if let Some(ref oid) = origin_id {
                targets.push(oid.clone());
            }
            if let Ok(known) = state.store.list_swarm_peers_for_source(&source_id) {
                targets.extend(known.into_iter().map(|p| p.peer_node_id));
            }
            let bg_store = Arc::clone(&state.store);
            let req = SwarmRpcRequest::Announce {
                source_id: source_id.clone(),
                origin_node_id: origin_id,
                game_id: record.game_id.clone(),
                version: record.version.clone(),
                has_catalog: true,
                has_game: false,
            };
            tauri::async_runtime::spawn(async move {
                announce_to_peers(node, bg_store, targets, req).await;
            });
        }
        uninstall_game_dir(Path::new(&record.install_path))
            .map_err(|e| format!("failed to remove install directory: {e}"))?;
        state
            .store
            .remove_installed_game(&source_id, &game_id)
            .map_err(|e| e.to_string())?;
    }

    if let Ok(views) = state.build_installed_views() {
        emit_if_window_exists(&app, "library-updated", views);
    }
    let dl_views = state.build_download_views().await;
    emit_if_window_exists(&app, "downloads-updated", dl_views);
    Ok(())
}

#[tauri::command]
pub async fn launch_game(
    app: AppHandle,
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
) -> Result<LaunchResult, String> {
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
        .ok_or_else(|| format!("manifest not found for installed game {game_id}"))?;

    let revocations = state
        .store
        .get_revocations(&source_id)
        .map_err(|e| e.to_string())?;

    let install_path = Path::new(&installed.install_path).to_path_buf();
    let verification = match verify_installed_files(&install_path, &manifest, revocations.as_ref())
    {
        Ok(res) => res,
        Err(RunnerError::Revoked(reason)) => {
            return Ok(LaunchResult {
                game_id,
                launched: false,
                pid: None,
                message: format!("Launch blocked because release is revoked: {reason}"),
            });
        }
        Err(err) => {
            return Ok(LaunchResult {
                game_id,
                launched: false,
                pid: None,
                message: format!("Launch verification failed: {err}"),
            });
        }
    };

    if let Some(reason) = verification.revocation_reason {
        return Ok(LaunchResult {
            game_id,
            launched: false,
            pid: None,
            message: format!("Launch blocked because release is revoked: {reason}"),
        });
    }

    if !verification.ok {
        return Ok(LaunchResult {
            game_id,
            launched: false,
            pid: None,
            message: format!(
                "Launch blocked due to modified or missing files: {}",
                verification.failed_files.join(", ")
            ),
        });
    }

    let props = state
        .store
        .get_game_properties(&source_id, &game_id)
        .map_err(|e| e.to_string())?;
    let overrides = match props {
        Some(p) => LaunchOverrides {
            extra_args: parse_launch_args(&p.launch_args),
            extra_env: p.env,
            custom_executable: p.custom_executable,
            proton_version: p.proton_version,
        },
        None => LaunchOverrides::default(),
    };

    let pause_during_play = state.settings.read().await.pause_downloads_while_playing;
    if pause_during_play {
        pause_active_downloads_for_gameplay(&app, &state).await;
    }

    state
        .broadcast_presence(PresenceActivity::Playing {
            game_id: game_id.clone(),
            game_title: installed.title.clone(),
            started_at: Utc::now(),
        })
        .await;

    let _ = state
        .store
        .add_playtime(&source_id, &game_id, 0, Utc::now());
    if let Ok(views) = state.build_installed_views() {
        emit_if_window_exists(&app, "library-updated", views);
    }

    let app_handle = app.clone();
    let src_for_task = source_id.clone();
    let game_for_task = game_id.clone();
    let title_for_msg = installed.title.clone();
    let version_for_msg = installed.version.clone();

    tauri::async_runtime::spawn(async move {
        let outcome = launch_and_track_with_overrides(
            &install_path,
            &manifest,
            revocations.as_ref(),
            &overrides,
        )
        .await;

        let st = app_handle.state::<AppState>();
        match outcome {
            Ok(elapsed_secs) => {
                if let Err(err) =
                    st.store
                        .add_playtime(&src_for_task, &game_for_task, elapsed_secs, Utc::now())
                {
                    error!(error = %err, "failed to record playtime");
                }
                if let Ok(views) = st.build_installed_views() {
                    emit_if_window_exists(&app_handle, "library-updated", views);
                }
                info!(
                    game_id = %game_for_task,
                    elapsed_secs,
                    "game session ended and playtime recorded"
                );
                auto_backup_game_saves(&st, &src_for_task, &game_for_task).await;
            }
            Err(err) => {
                error!(game_id = %game_for_task, error = %err, "game execution failed");
            }
        }

        st.broadcast_presence(PresenceActivity::Online).await;
        resume_downloads_after_gameplay(&app_handle, &st).await;
    });

    Ok(LaunchResult {
        game_id,
        launched: true,
        pid: None,
        message: format!("Launched {title_for_msg} ({version_for_msg})"),
    })
}

#[tauri::command]
pub async fn verify_game_files(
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

    let install_path = Path::new(&installed.install_path);
    match verify_installed_files(install_path, &manifest, revocations.as_ref()) {
        Ok(res) => {
            if let Some(reason) = res.revocation_reason {
                return Ok(VerifyResult {
                    game_id,
                    ok: false,
                    files_checked: res.checked_files,
                    corrupted_files: Vec::new(),
                    missing_files: Vec::new(),
                    message: format!("Release is revoked: {reason}"),
                });
            }

            let mut missing_files = Vec::new();
            let mut corrupted_files = Vec::new();
            for rel in res.failed_files {
                if install_path.join(&rel).exists() {
                    corrupted_files.push(rel);
                } else {
                    missing_files.push(rel);
                }
            }

            let ok = res.ok;
            let message = if ok {
                format!(
                    "Verified {} critical files for {}. All hashes match.",
                    res.checked_files, installed.title
                )
            } else {
                format!(
                    "Verification failed: {} corrupted, {} missing",
                    corrupted_files.len(),
                    missing_files.len()
                )
            };

            Ok(VerifyResult {
                game_id,
                ok,
                files_checked: res.checked_files,
                corrupted_files,
                missing_files,
                message,
            })
        }
        Err(RunnerError::ExecutableNotFound(exec)) => Ok(VerifyResult {
            game_id,
            ok: false,
            files_checked: manifest.payload.distribution.critical_files.len(),
            corrupted_files: Vec::new(),
            missing_files: vec![exec.clone()],
            message: format!("Missing game executable: {exec}"),
        }),
        Err(err) => Err(format!("file verification error: {err}")),
    }
}

#[tauri::command]
pub async fn list_downloads(state: State<'_, AppState>) -> Result<Vec<DownloadView>, String> {
    Ok(state.build_download_views().await)
}

#[tauri::command]
pub async fn pause_download(
    app: AppHandle,
    state: State<'_, AppState>,
    download_id: String,
) -> Result<DownloadView, String> {
    let infohash = {
        let guard = state.downloads.read().await;
        guard
            .get(&download_id)
            .map(|d| d.record.infohash.clone())
            .ok_or_else(|| format!("download not found: {download_id}"))?
    };

    if infohash.starts_with("iroh:") {
        let mut cancels = state.iroh_cancels.write().await;
        if let Some(flag) = cancels.remove(&download_id) {
            flag.store(true, Ordering::SeqCst);
        }
    } else if let Some(engine) = state.engine.lock().await.clone() {
        let _ = engine.pause(&infohash).await;
    }

    let view = {
        let mut guard = state.downloads.write().await;
        let tracked = guard
            .get_mut(&download_id)
            .ok_or_else(|| format!("download not found: {download_id}"))?;
        tracked.record.state = "paused".to_string();
        tracked.download_speed_bps = 0;
        tracked.upload_speed_bps = 0;
        tracked.peers = 0;
        tracked.record.updated_at = Utc::now();
        let _ = state.store.upsert_download(&tracked.record);
        tracked.to_view()
    };

    let all_views = state.build_download_views().await;
    emit_if_window_exists(&app, "downloads-updated", all_views);
    Ok(view)
}

#[tauri::command]
pub async fn resume_download(
    app: AppHandle,
    state: State<'_, AppState>,
    download_id: String,
) -> Result<DownloadView, String> {
    let record = {
        let guard = state.downloads.read().await;
        guard
            .get(&download_id)
            .map(|d| d.record.clone())
            .ok_or_else(|| format!("download not found: {download_id}"))?
    };

    if let Some(node_id) = record.infohash.strip_prefix("iroh:").map(str::to_string) {
        let manifest = state
            .store
            .get_manifest(
                &record.source_id,
                &record.game_id,
                &record.version,
                &record.platform,
            )
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("manifest not found for {}", record.game_id))?;
        let revocations = state
            .store
            .get_revocations(&record.source_id)
            .map_err(|e| e.to_string())?;
        let iroh_node = state.ensure_iroh_node().await?;
        let candidate_peers = state
            .collect_swarm_peers_for_game(
                &record.source_id,
                &record.game_id,
                &record.version,
                Some(node_id.as_str()),
            )
            .await;
        let mirrors = state
            .store
            .get_source(&record.source_id)
            .ok()
            .flatten()
            .map(|s| s.document.payload.transports.https_mirrors)
            .unwrap_or_default();

        let (updated_record, view) = {
            let mut guard = state.downloads.write().await;
            let tracked = guard
                .get_mut(&download_id)
                .ok_or_else(|| format!("download not found: {download_id}"))?;
            tracked.record.state = "downloading".to_string();
            tracked.record.error_message = None;
            tracked.peers = candidate_peers.len().max(1);
            tracked.record.updated_at = Utc::now();
            let _ = state.store.upsert_download(&tracked.record);
            (tracked.record.clone(), tracked.to_view())
        };

        spawn_iroh_download(
            app.clone(),
            iroh_node,
            candidate_peers,
            updated_record,
            manifest,
            revocations,
            mirrors,
            false,
        )
        .await;

        let all_views = state.build_download_views().await;
        emit_if_window_exists(&app, "downloads-updated", all_views);
        return Ok(view);
    }

    let engine = state.ensure_engine().await?;
    engine
        .resume(&record.infohash)
        .await
        .map_err(|e| format!("failed to resume download: {e}"))?;

    let view = {
        let mut guard = state.downloads.write().await;
        let tracked = guard
            .get_mut(&download_id)
            .ok_or_else(|| format!("download not found: {download_id}"))?;
        tracked.record.state = if record.progress_percent >= 100.0 {
            "seeding".to_string()
        } else {
            "downloading".to_string()
        };
        tracked.record.error_message = None;
        tracked.record.updated_at = Utc::now();
        let _ = state.store.upsert_download(&tracked.record);
        tracked.to_view()
    };

    let all_views = state.build_download_views().await;
    emit_if_window_exists(&app, "downloads-updated", all_views);
    Ok(view)
}

#[tauri::command]
pub async fn cancel_download(
    app: AppHandle,
    state: State<'_, AppState>,
    download_id: String,
) -> Result<(), String> {
    let removed = {
        let mut guard = state.downloads.write().await;
        guard.remove(&download_id)
    };

    if let Some(tracked) = removed {
        let delete_files = tracked.record.state != "seeding" && tracked.record.state != "completed";
        if tracked.record.infohash.starts_with("iroh:") {
            let mut cancels = state.iroh_cancels.write().await;
            if let Some(flag) = cancels.remove(&download_id) {
                flag.store(true, Ordering::SeqCst);
            }
            if delete_files {
                let _ = uninstall_game_dir(Path::new(&tracked.record.install_path));
            }
        } else if let Some(engine) = state.engine.lock().await.clone() {
            let _ = engine.remove(&tracked.record.infohash, delete_files).await;
        }
    }

    state
        .store
        .remove_download(&download_id)
        .map_err(|e| e.to_string())?;

    let all_views = state.build_download_views().await;
    emit_if_window_exists(&app, "downloads-updated", all_views);
    Ok(())
}

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, String> {
    Ok(state.settings.read().await.clone())
}

#[tauri::command]
pub async fn update_settings(
    state: State<'_, AppState>,
    settings: AppSettings,
) -> Result<AppSettings, String> {
    let prev_autostart = state.settings.read().await.autostart_minimized;
    if settings.autostart_minimized != prev_autostart
        && let Err(err) = autostart::set_autostart_enabled(settings.autostart_minimized, true)
    {
        warn!(error = %err, "failed to update OS autostart setting");
    }
    state.save_settings(settings).await
}

#[tauri::command]
pub async fn get_daemon_status(state: State<'_, AppState>) -> Result<DaemonStatus, String> {
    let unload_webview_on_close = state.unload_webview_on_close.load(Ordering::SeqCst);
    let tray_active = state.tray_active.load(Ordering::SeqCst);
    let dht_nodes = if state.has_dht_client() { 1 } else { 0 };
    Ok(DaemonStatus {
        running: true,
        tray_active,
        unload_webview_on_close,
        dht_nodes,
    })
}

async fn pause_active_downloads_for_gameplay(app: &AppHandle, state: &AppState) {
    let active_ids: Vec<(String, String)> = {
        let guard = state.downloads.read().await;
        guard
            .values()
            .filter(|d| d.record.state == "downloading")
            .map(|d| (d.record.download_id.clone(), d.record.infohash.clone()))
            .collect()
    };
    if active_ids.is_empty() {
        return;
    }

    let maybe_engine = state.engine.lock().await.clone();
    let mut paused_ids = Vec::new();
    for (dl_id, infohash) in active_ids {
        if infohash.starts_with("iroh:") {
            let mut cancels = state.iroh_cancels.write().await;
            if let Some(flag) = cancels.remove(&dl_id) {
                flag.store(true, Ordering::SeqCst);
            }
        } else if let Some(ref engine) = maybe_engine {
            let _ = engine.pause(&infohash).await;
        }
        {
            let mut guard = state.downloads.write().await;
            if let Some(tracked) = guard.get_mut(&dl_id) {
                tracked.record.state = "paused".to_string();
                tracked.download_speed_bps = 0;
                tracked.peers = 0;
                tracked.record.updated_at = Utc::now();
                let _ = state.store.upsert_download(&tracked.record);
            }
        }
        paused_ids.push(dl_id);
    }

    {
        let mut paused_guard = state.paused_for_gameplay.write().await;
        paused_guard.extend(paused_ids);
    }
    let views = state.build_download_views().await;
    emit_if_window_exists(app, "downloads-updated", views);
}

async fn resume_downloads_after_gameplay(app: &AppHandle, state: &AppState) {
    let ids_to_resume: Vec<String> = {
        let mut guard = state.paused_for_gameplay.write().await;
        std::mem::take(&mut *guard)
    };
    if ids_to_resume.is_empty() {
        return;
    }

    for dl_id in ids_to_resume {
        let maybe_record = {
            let guard = state.downloads.read().await;
            guard
                .get(&dl_id)
                .filter(|d| d.record.state == "paused")
                .map(|d| d.record.clone())
        };
        let Some(record) = maybe_record else {
            continue;
        };

        if let Some(node_id) = record.infohash.strip_prefix("iroh:").map(str::to_string) {
            let Ok(Some(manifest)) = state.store.get_manifest(
                &record.source_id,
                &record.game_id,
                &record.version,
                &record.platform,
            ) else {
                continue;
            };
            let revocations = state.store.get_revocations(&record.source_id).ok().flatten();
            let Ok(iroh_node) = state.ensure_iroh_node().await else {
                continue;
            };
            let candidate_peers = state
                .collect_swarm_peers_for_game(
                    &record.source_id,
                    &record.game_id,
                    &record.version,
                    Some(node_id.as_str()),
                )
                .await;
            let mirrors = state
                .store
                .get_source(&record.source_id)
                .ok()
                .flatten()
                .map(|s| s.document.payload.transports.https_mirrors)
                .unwrap_or_default();
            let updated_rec = {
                let mut guard = state.downloads.write().await;
                if let Some(tracked) = guard.get_mut(&dl_id) {
                    tracked.record.state = "downloading".to_string();
                    tracked.peers = candidate_peers.len().max(1);
                    tracked.record.updated_at = Utc::now();
                    let _ = state.store.upsert_download(&tracked.record);
                    tracked.record.clone()
                } else {
                    continue;
                }
            };
            spawn_iroh_download(
                app.clone(),
                iroh_node,
                candidate_peers,
                updated_rec,
                manifest,
                revocations,
                mirrors,
                false,
            )
            .await;
        } else if let Ok(engine) = state.ensure_engine().await
            && engine.resume(&record.infohash).await.is_ok()
        {
            let mut guard = state.downloads.write().await;
            if let Some(tracked) = guard.get_mut(&dl_id) {
                tracked.record.state = "downloading".to_string();
                tracked.record.updated_at = Utc::now();
                let _ = state.store.upsert_download(&tracked.record);
            }
        }
    }

    let views = state.build_download_views().await;
    emit_if_window_exists(app, "downloads-updated", views);
}

async fn auto_backup_game_saves(state: &AppState, source_id: &str, game_id: &str) {
    let Some(save_dir) = resolve_save_dir_for_game(&state.store, source_id, game_id) else {
        return;
    };
    if !save_dir.is_dir() {
        return;
    }
    let device_id = state
        .local_host
        .iroh_node_id()
        .unwrap_or_else(|| hex::encode(state.social_signing_key.verifying_key().to_bytes()));
    let device_name = {
        let guard = state.social_store.lock().await;
        guard.self_profile().display_name.clone()
    };
    let backup_root = state.saves_backup_dir.clone();
    let gid = game_id.to_string();

    let res = tokio::task::spawn_blocking(move || {
        let snap = create_save_snapshot(&gid, &save_dir, &device_id, &device_name)?;
        if snap.meta.file_count > 0 {
            let _ = store_rolling_backup(&backup_root, &gid, &snap, DEFAULT_MAX_BACKUPS)?;
        }
        Ok::<(), opendepot_saves::SavesError>(())
    })
    .await;

    if let Ok(Err(err)) = res {
        warn!(game_id = %game_id, error = %err, "auto save snapshot after gameplay skipped");
    }
}

#[tauri::command]
pub async fn get_source_swarm_link(
    state: State<'_, AppState>,
    source_id: String,
) -> Result<String, String> {
    let stored = state
        .store
        .get_source(&source_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("source not found: {source_id}"))?;
    let iroh_node = state.ensure_iroh_node().await?;
    let self_id = iroh_node.node_id();
    let origin = stored
        .document
        .payload
        .transports
        .iroh_node_id
        .clone()
        .unwrap_or_else(|| self_id.clone());
    let dht_pk = stored
        .document
        .payload
        .transports
        .dht_bep44
        .as_ref()
        .map(|d| d.public_key.as_str())
        .or_else(|| {
            stored
                .document
                .payload
                .root_keys
                .first()
                .map(|k| k.public_key.as_str())
        });
    let mut peers = Vec::new();
    if self_id != origin {
        peers.push(self_id);
    }
    if let Ok(known) = state.store.list_swarm_peers_for_source(&source_id) {
        peers.extend(known.into_iter().map(|p| p.peer_node_id));
    }
    Ok(IrohNode::format_swarm_share_code(
        &origin,
        dht_pk,
        &peers,
        Some(&source_id),
    ))
}

#[tauri::command]
pub async fn get_game_swarm_status(
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
) -> Result<GameSwarmStatusView, String> {
    let entry = find_catalog_entry(&state, &source_id, &game_id)?;
    let stored_source = state
        .store
        .get_source(&source_id)
        .map_err(|e| e.to_string())?;
    let origin_node_id = stored_source
        .as_ref()
        .and_then(|s| s.document.payload.transports.iroh_node_id.clone());
    let records = state
        .store
        .list_swarm_peers_for_game(&source_id, &entry.game_id, &entry.version)
        .unwrap_or_default();
    let peer_node_ids: Vec<String> = records.into_iter().map(|r| r.peer_node_id).collect();
    let self_seeding = if let Some(node) = state.iroh.lock().await.clone() {
        node.has_shared_game(&entry.game_id, &entry.version).await
    } else {
        false
    };
    let local_host_seeding = state
        .local_host
        .load_local_games()
        .unwrap_or_default()
        .iter()
        .find(|g| g.game_id == entry.game_id)
        .map(|g| g.local_seeding)
        .unwrap_or(false);
    let swarm_peers_count = peer_node_ids.len() + usize::from(self_seeding);
    Ok(GameSwarmStatusView {
        source_id,
        game_id: entry.game_id,
        version: entry.version,
        swarm_peers_count,
        peer_node_ids,
        self_seeding,
        local_host_seeding,
        origin_node_id,
    })
}

#[allow(clippy::too_many_arguments)]
async fn spawn_iroh_download(
    app: AppHandle,
    iroh_node: IrohNode,
    candidate_peers: Vec<String>,
    record: DownloadRecord,
    manifest: ManifestDocument,
    revocations: Option<RevocationList>,
    mirrors: Vec<String>,
    use_delta: bool,
) {
    let download_id = record.download_id.clone();
    let cancel_flag = Arc::new(AtomicBool::new(false));
    {
        let state = app.state::<AppState>();
        let mut cancels = state.iroh_cancels.write().await;
        if let Some(old) = cancels.insert(download_id.clone(), Arc::clone(&cancel_flag)) {
            old.store(true, Ordering::SeqCst);
        }
    }

    let app_for_progress = app.clone();
    let dl_id_for_progress = download_id.clone();
    let progress_cb = move |prog: IrohDownloadProgress| {
        let handle = app_for_progress.clone();
        let dl_id = dl_id_for_progress.clone();
        tauri::async_runtime::spawn(async move {
            let state = handle.state::<AppState>();
            let mut updated = false;
            {
                let mut guard = state.downloads.write().await;
                if let Some(tracked) = guard.get_mut(&dl_id)
                    && tracked.record.state == "downloading"
                {
                    let total = if prog.total_bytes > 0 {
                        prog.total_bytes
                    } else {
                        tracked.record.total_bytes
                    };
                    let pct = if total > 0 {
                        ((prog.downloaded_bytes as f64 / total as f64) * 100.0).min(100.0)
                    } else {
                        0.0
                    };
                    tracked.record.downloaded_bytes = prog.downloaded_bytes;
                    tracked.record.total_bytes = total;
                    tracked.record.progress_percent = pct;
                    tracked.download_speed_bps = prog.speed_bps;
                    tracked.peers = prog.active_peers.max(1);
                    tracked.connection_type = Some(map_connection_type(&prog.connection_kind));
                    tracked.record.updated_at = Utc::now();
                    updated = true;
                }
            }
            if updated {
                let views = state.build_download_views().await;
                emit_if_window_exists(&handle, "downloads-updated", views);
            }
        });
    };

    tauri::async_runtime::spawn(async move {
        let install_dir = PathBuf::from(&record.install_path);
        let outcome = iroh_node
            .download_game_from_swarm(
                &candidate_peers,
                &record.game_id,
                &record.version,
                &install_dir,
                use_delta,
                Arc::clone(&cancel_flag),
                progress_cb,
            )
            .await;

        let state = app.state::<AppState>();
        {
            let mut cancels = state.iroh_cancels.write().await;
            cancels.remove(&download_id);
        }

        match outcome {
            Ok(summary) => {
                let final_bytes = summary.total_bytes;
                let conn_kind = summary.connection_kind.clone();
                let used_peers = summary.used_peers.clone();
                {
                    let mut guard = state.downloads.write().await;
                    if let Some(tracked) = guard.get_mut(&download_id) {
                        tracked.record.state = "verifying".to_string();
                        tracked.record.downloaded_bytes = final_bytes;
                        if final_bytes > 0 {
                            tracked.record.total_bytes = final_bytes;
                        }
                        tracked.connection_type = Some(map_connection_type(&conn_kind));
                        tracked.record.progress_percent = 100.0;
                        tracked.download_speed_bps = 0;
                        tracked.record.updated_at = Utc::now();
                    }
                }
                let views = state.build_download_views().await;
                emit_if_window_exists(&app, "downloads-updated", views);

                let verify_dir = install_dir.clone();
                let manifest_for_verify = manifest.clone();
                let rev_for_verify = revocations.clone();
                let verify_res = tokio::task::spawn_blocking(move || {
                    verify_installed_files(&verify_dir, &manifest_for_verify, rev_for_verify.as_ref())
                })
                .await;

                let verify_outcome: Result<(), String> = match verify_res {
                    Ok(Ok(check)) => {
                        if let Some(reason) = check.revocation_reason {
                            Err(format!("release revoked during download: {reason}"))
                        } else if !check.ok {
                            Err(format!(
                                "critical file verification failed for: {}",
                                check.failed_files.join(", ")
                            ))
                        } else {
                            Ok(())
                        }
                    }
                    Ok(Err(err)) => Err(format!("post-download verification failed: {err}")),
                    Err(err) => Err(format!("verification task failed: {err}")),
                };

                let seed_after_download = state.settings.read().await.seed_after_download;
                let mut library_changed = false;
                let mut verified_ok = false;
                {
                    let mut guard = state.downloads.write().await;
                    if let Some(tracked) = guard.get_mut(&download_id) {
                        match verify_outcome {
                            Ok(()) => {
                                verified_ok = true;
                                let installed_rec = InstalledGameRecord {
                                    source_id: record.source_id.clone(),
                                    game_id: record.game_id.clone(),
                                    version: record.version.clone(),
                                    platform: record.platform.clone(),
                                    title: record.title.clone(),
                                    install_path: record.install_path.clone(),
                                    size_bytes: tracked.record.total_bytes,
                                    playtime_seconds: 0,
                                    last_played_at: None,
                                    installed_at: Utc::now(),
                                };
                                if let Err(err) = state.store.upsert_installed_game(&installed_rec) {
                                    error!(error = %err, "failed to persist installed game");
                                } else {
                                    library_changed = true;
                                }
                                tracked.record.state = if seed_after_download {
                                    "seeding".to_string()
                                } else {
                                    "completed".to_string()
                                };
                                tracked.record.progress_percent = 100.0;
                                tracked.record.error_message = None;
                                tracked.download_speed_bps = 0;
                                tracked.peers = used_peers.len();
                            }
                            Err(err_msg) => {
                                tracked.record.state = "error".to_string();
                                tracked.record.error_message = Some(err_msg);
                                tracked.download_speed_bps = 0;
                                tracked.peers = 0;
                            }
                        }
                        tracked.record.updated_at = Utc::now();
                        let _ = state.store.upsert_download(&tracked.record);
                    }
                }

                if verified_ok {
                    for peer in &used_peers {
                        let _ = state.store.upsert_swarm_peer(&SwarmPeerRecord {
                            source_id: record.source_id.clone(),
                            game_id: record.game_id.clone(),
                            version: record.version.clone(),
                            peer_node_id: peer.clone(),
                            has_catalog: true,
                            has_game: true,
                            last_seen_at: Utc::now(),
                        });
                    }
                    if seed_after_download {
                        iroh_node
                            .register_shared_game(
                                record.game_id.clone(),
                                record.version.clone(),
                                install_dir.clone(),
                            )
                            .await;
                        let origin_id = manifest.payload.distribution.iroh_node_id.clone().or_else(
                            || {
                                state
                                    .store
                                    .get_source(&record.source_id)
                                    .ok()
                                    .flatten()
                                    .and_then(|s| s.document.payload.transports.iroh_node_id)
                            },
                        );
                        let mut targets = candidate_peers.clone();
                        targets.extend(used_peers.clone());
                        if let Some(ref oid) = origin_id {
                            targets.push(oid.clone());
                        }
                        targets.extend(collect_social_peer_ids(&state.social_store).await);
                        let announce_node = iroh_node.clone();
                        let announce_store = Arc::clone(&state.store);
                        let announce_req = SwarmRpcRequest::Announce {
                            source_id: record.source_id.clone(),
                            origin_node_id: origin_id,
                            game_id: record.game_id.clone(),
                            version: record.version.clone(),
                            has_catalog: true,
                            has_game: true,
                        };
                        tauri::async_runtime::spawn(async move {
                            announce_to_peers(
                                announce_node,
                                announce_store,
                                targets,
                                announce_req,
                            )
                            .await;
                        });
                    }
                }

                let views = state.build_download_views().await;
                emit_if_window_exists(&app, "downloads-updated", views);
                if library_changed && let Ok(installed) = state.build_installed_views() {
                    emit_if_window_exists(&app, "library-updated", installed);
                }
            }
            Err(P2pError::Cancelled) => {
                let mut changed = false;
                {
                    let mut guard = state.downloads.write().await;
                    if let Some(tracked) = guard.get_mut(&download_id) {
                        tracked.record.state = "paused".to_string();
                        tracked.download_speed_bps = 0;
                        tracked.peers = 0;
                        tracked.record.updated_at = Utc::now();
                        let _ = state.store.upsert_download(&tracked.record);
                        changed = true;
                    }
                }
                if changed {
                    let views = state.build_download_views().await;
                    emit_if_window_exists(&app, "downloads-updated", views);
                }
            }
            Err(err) => {
                let has_bt_fallback = manifest.payload.distribution.infohash_v1.is_some()
                    || manifest.payload.distribution.magnet_uri.is_some();
                let mut fell_back_to_bt = false;
                if has_bt_fallback
                    && let Ok(engine) = state.ensure_engine().await
                    && let Ok(progress) = start_manifest_download(
                        &engine,
                        &manifest,
                        &mirrors,
                        install_dir.clone(),
                        Vec::new(),
                    )
                    .await
                {
                    info!(
                        game_id = %record.game_id,
                        infohash = %progress.infohash,
                        "iroh swarm peers unreachable, fell back to BitTorrent DHT"
                    );
                    let mut guard = state.downloads.write().await;
                    if let Some(tracked) = guard.get_mut(&download_id) {
                        tracked.record.infohash = progress.infohash;
                        tracked.record.state = "downloading".to_string();
                        tracked.record.error_message = None;
                        tracked.peers = progress.peers;
                        tracked.connection_type = Some("internet_direct".to_string());
                        tracked.record.updated_at = Utc::now();
                        let _ = state.store.upsert_download(&tracked.record);
                        fell_back_to_bt = true;
                    }
                }

                if !fell_back_to_bt {
                    let mut guard = state.downloads.write().await;
                    if let Some(tracked) = guard.get_mut(&download_id) {
                        tracked.record.state = "error".to_string();
                        tracked.record.error_message = Some(err.to_string());
                        tracked.download_speed_bps = 0;
                        tracked.peers = 0;
                        tracked.record.updated_at = Utc::now();
                        let _ = state.store.upsert_download(&tracked.record);
                    }
                }
                let views = state.build_download_views().await;
                emit_if_window_exists(&app, "downloads-updated", views);
            }
        }
    });
}

fn dir_has_any_file(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    std::fs::read_dir(dir)
        .map(|mut it| it.next().is_some())
        .unwrap_or(false)
}

fn find_catalog_entry(
    state: &AppState,
    source_id: &str,
    game_id: &str,
) -> Result<CatalogEntry, String> {
    let entries = state
        .store
        .search_catalog("", Some(source_id), None)
        .map_err(|e| e.to_string())?;
    entries
        .into_iter()
        .find(|item| item.entry.game_id == game_id)
        .map(|item| item.entry)
        .ok_or_else(|| format!("game {game_id} not found in source {source_id}"))
}

async fn start_manifest_download(
    engine: &opendepot_p2p::RqbitEngine,
    manifest: &ManifestDocument,
    mirrors: &[String],
    install_dir: PathBuf,
    initial_peers: Vec<std::net::SocketAddr>,
) -> Result<opendepot_p2p::DownloadProgress, String> {
    let dist = &manifest.payload.distribution;

    let mut torrent_urls = Vec::new();
    if let Some(ref torrent_url) = dist.torrent_url {
        torrent_urls.push(torrent_url.clone());
        if let Some(idx) = torrent_url.find("/torrents/") {
            let suffix = &torrent_url[idx..];
            for mirror in mirrors {
                let candidate = format!("{}{}", mirror.trim_end_matches('/'), suffix);
                if !torrent_urls.contains(&candidate) {
                    torrent_urls.push(candidate);
                }
            }
        }
    }

    if !torrent_urls.is_empty()
        && let Ok(client) = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(20))
            .build()
    {
        for url in torrent_urls {
            if let Ok(resp) = client.get(&url).send().await
                && resp.status().is_success()
                && let Ok(bytes) = resp.bytes().await
            {
                return engine
                    .add_torrent_bytes(bytes.to_vec(), install_dir, initial_peers, true)
                    .await
                    .map_err(|e| format!("failed to start torrent download: {e}"));
            }
        }
    }

    if let Some(ref magnet) = dist.magnet_uri {
        return engine
            .add_magnet(magnet, install_dir, initial_peers)
            .await
            .map_err(|e| format!("failed to start magnet download: {e}"));
    }

    if let Some(ref ih) = dist.infohash_v1 {
        let mut magnet = format!("magnet:?xt=urn:btih:{}", ih.trim());
        for seed in &dist.web_seeds {
            magnet.push_str("&ws=");
            magnet.push_str(seed.trim());
        }
        return engine
            .add_magnet(&magnet, install_dir, initial_peers)
            .await
            .map_err(|e| format!("failed to start infohash download: {e}"));
    }

    Err("manifest has no supported torrent_url, magnet_uri, or infohash_v1".to_string())
}
