use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use opendepot_p2p::{
    ContentEngine, HttpsCatalogTransport, HybridCatalogSync, IrohDownloadProgress, IrohNode,
    P2pError, TorrentFileEntry, scrape_magnet_health, select_smart_repack_indices,
};
use opendepot_runner::{
    CompatRunnerInfo, DownloadScheduleSettings, LaunchOverrides, RunnerError,
    detect_installed_compat_runners, launch_and_track_with_overrides, resolve_safe_path,
    uninstall_game_dir, validate_moonlight_app_name, validate_moonlight_host,
    verify_installed_files,
};
use opendepot_saves::{
    DEFAULT_MAX_BACKUPS, TrophyUnlockedEvent, create_save_snapshot, store_rolling_backup,
    sync_local_emulator_trophies,
};
use opendepot_social::PresenceActivity;
use opendepot_spec::{
    CatalogEntry, DistributionInfo, ExternalIds, GameMetadata, LaunchConfig, ManifestDocument,
    ManifestPayload, RevocationList, SCHEMA_VERSION, TrustStatus, TrustSummary,
};
use opendepot_store::{
    DownloadRecord, ExternalSourceRecord, GamePropertiesRecord, InstalledGameRecord, Store,
    StoreSearchFilter, SwarmPeerRecord, WishlistEntryRecord, clamp_personal_rating,
    clean_release_title, is_instant_play_release_title, normalize_game_title,
    parse_upload_or_release_date, validate_play_status,
};
use opendepot_trust::{evaluate_manifest, sha256_bytes, verify_source};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tracing::{error, info, warn};

use crate::autostart;
use crate::commands_social_saves::{
    collect_online_social_peers, resolve_save_dir_for_game, sync_game_saves_inner,
};
use crate::commands_storage::{
    parse_launch_args, resolve_target_install_root, validate_and_normalize_schedule,
};
use crate::external_sources::{
    MAX_LOCAL_JSON_BYTES, fetch_game_completion_time, fetch_hydra_source_json,
    fetch_steam_game_news, hydrate_batch_metadata, hydrate_missing_artwork_batch,
    hydrate_rich_game_details, normalize_external_source_urls, parse_hydra_source_json_bytes,
};
use crate::installer::{
    compute_working_dir_for_executable, detect_best_game_executable, is_installer_executable,
    spawn_http_external_download,
};
use crate::local_host::probe_lan_peers;
use crate::metadata::validate_artwork_url;
use crate::models::{
    ActivityFeedItemView, AppSettings, AttestationView, BackupImportSummaryView,
    BulkSourceImportResult, CatalogEntryView, DaemonStatus, DailyPlaytimePointView,
    DeepLinkPayloadView, DownloadOptionView, DownloadView, GameCompletionTimeView, GameDetailView,
    GameNewsItemView, GameSessionHistoryView, GameSwarmStatusView, GameUpdateNoticeView,
    GameUpdateStartResult, GamingActivitySummaryView, HydratedMetadataView, InstalledGameView,
    LaunchResult, LocalTorrentInspectView, MagnetHealthView, NetworkDiagnosticsView,
    NetworkProbeResultView, PlaySessionRecordView, PlaySessionView, PlaytimeAnalyticsView,
    PostExitSyncStatusEvent, RefreshArtworkResultView, SourceReputationView, SourceView,
    StoreGameGroupView, StoreReleaseOptionView, StoreSearchPageView, SyncResult,
    TopPlayedGameSummaryView, VerifyResult, WishlistEntryView,
};
use crate::souvenirs::capture_souvenir_screenshot_blocking;
use crate::state::{
    AppState, DEFAULT_GAMEPAD_DEADZONE, PendingGameUpdate, TrackedDownload, build_dht_config,
    catalog_entry_to_view, current_os_name, emit_game_update_progress, emit_if_window_exists,
    expand_tilde_path, external_source_to_view, find_revocation_reason,
    is_external_like_source_id, is_iroh_transport_label, map_connection_type,
    normalize_dht_public_key, sanitize_controller_glyph_style, sanitize_gamepad_deadzone,
    sanitize_max_seeding_ratio, source_to_view, trust_status_to_string, validate_safe_id_segment,
};
use crate::swarm::{SwarmRpcRequest, announce_to_peers, collect_social_peer_ids};
use crate::trophies_sync::{
    emit_trophy_unlocked_events, push_trophies_to_social_peers, resolve_local_steam_app_id,
    sync_trophies_with_social_peers_detailed,
};

const MAX_BACKUP_JSON_BYTES: usize = 4 * 1024 * 1024;
const MAX_BACKUP_SOURCES: usize = 100;
const MAX_BACKUP_EXTERNAL_SOURCE_URLS: usize = 50;
const MAX_BACKUP_WISHLIST_ENTRIES: usize = 2_000;
const POST_EXIT_SAVE_SYNC_TIMEOUT: Duration = Duration::from_secs(10);
const SOUVENIR_COOLDOWN_SECS: i64 = 10;
const MAX_PROBE_MAGNET_URIS: usize = 8;
const MAX_PROBE_MAGNET_CONCURRENCY: usize = 4;
const MAX_BULK_SOURCE_IMPORT_URLS: usize = 25;
pub const MAX_TORRENT_FILE_BYTES: usize = 10 * 1024 * 1024;
const LOCAL_TORRENT_SOURCE_ID: &str = "local-torrent";
const MAX_WISHLIST_TEXT_CHARS: usize = 256;
const MAX_WISHLIST_URL_BYTES: usize = 2048;
const MAX_ALTERNATIVE_MIRRORS: usize = 12;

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

fn looks_like_peerdeck_source_manifest_url(raw: &str) -> bool {
    let path_lower = reqwest::Url::parse(raw)
        .map(|u| u.path().to_ascii_lowercase())
        .unwrap_or_else(|_| {
            raw.split(['?', '#'])
                .next()
                .unwrap_or(raw)
                .to_ascii_lowercase()
        });
    path_lower.ends_with("/source.json") || path_lower == "source.json"
}

async fn add_external_json_source_quiet(
    state: &AppState,
    url: &str,
) -> Result<SourceView, String> {
    let (source_id, name, records) = fetch_hydra_source_json(url).await?;
    let now = Utc::now();
    let store_clone = Arc::clone(&state.store);
    let sid_clone = source_id.clone();
    let name_clone = name.clone();
    let url_clone = url.to_string();

    let inserted = tokio::task::spawn_blocking(move || {
        let rec = ExternalSourceRecord {
            source_id: sid_clone.clone(),
            name: name_clone,
            url: url_clone,
            entry_count: records.len(),
            last_synced_at: now,
        };
        store_clone
            .upsert_external_source(&rec)
            .map_err(|e| e.to_string())?;
        store_clone
            .replace_external_downloads(&sid_clone, &records)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("external source persistence failed: {e}"))??;

    let stored_ext = ExternalSourceRecord {
        source_id,
        name,
        url: url.to_string(),
        entry_count: inserted,
        last_synced_at: now,
    };

    Ok(external_source_to_view(&stored_ext))
}

async fn add_external_json_source(
    app: &AppHandle,
    state: &AppState,
    url: &str,
) -> Result<SourceView, String> {
    let view = add_external_json_source_quiet(state, url).await?;
    if let Ok(views) = state.build_source_views() {
        emit_if_window_exists(app, "sources-updated", views);
    }
    Ok(view)
}

async fn add_peerdeck_https_source(
    app: &AppHandle,
    state: &AppState,
    url: &str,
) -> Result<SourceView, String> {
    let bundle = HttpsCatalogTransport::fetch_bundle(url)
        .await
        .map_err(|e| e.to_string())?;
    let sync = state.verify_and_ingest_bundle(bundle, None)?;
    let stored = state
        .store
        .get_source(&sync.source_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "source was not persisted after verification".to_string())?;

    if let Ok(views) = state.build_source_views() {
        emit_if_window_exists(app, "sources-updated", views);
    }

    Ok(source_to_view(&stored, sync.entry_count))
}

#[tauri::command]
pub async fn add_source_https(
    app: AppHandle,
    state: State<'_, AppState>,
    url: String,
) -> Result<SourceView, String> {
    let trimmed = url.trim();
    let normalized = normalize_external_source_urls(trimmed);
    let Some(target_url) = normalized.into_iter().next() else {
        return Err("source URL cannot be empty or contain no valid URL".to_string());
    };
    if !target_url.starts_with("https://") && !target_url.starts_with("http://") {
        return Err("source URL must start with https:// or http://".to_string());
    }

    if looks_like_peerdeck_source_manifest_url(&target_url) {
        match add_peerdeck_https_source(&app, &state, &target_url).await {
            Ok(view) => return Ok(view),
            Err(pd_err) => match add_external_json_source(&app, &state, &target_url).await {
                Ok(view) => return Ok(view),
                Err(ext_err) => {
                    return Err(format!(
                        "failed to fetch Peerdeck catalog ({pd_err}) or external JSON source ({ext_err})"
                    ));
                }
            },
        }
    }

    match add_external_json_source(&app, &state, &target_url).await {
        Ok(view) => Ok(view),
        Err(ext_err) => match add_peerdeck_https_source(&app, &state, &target_url).await {
            Ok(view) => Ok(view),
            Err(_) => Err(ext_err),
        },
    }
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
    let removed = state
        .store
        .remove_source(&source_id)
        .map_err(|e| e.to_string())?;
    if !removed {
        state
            .store
            .remove_external_source(&source_id)
            .map_err(|e| e.to_string())?;
    }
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
    let result = if let Some(stored) = state
        .store
        .get_source(&source_id)
        .map_err(|e| e.to_string())?
    {
        state.sync_stored_source(&stored).await?
    } else if let Some(ext) = state
        .store
        .get_external_source(&source_id)
        .map_err(|e| e.to_string())?
    {
        state.sync_external_source_record(&ext).await?
    } else {
        return Err(format!("source not found: {source_id}"));
    };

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
    start_game_install_internal(&app, &state, source_id, game_id, target_folder_id, None).await
}

pub(crate) async fn start_game_install_internal(
    app: &AppHandle,
    state: &AppState,
    source_id: String,
    game_id: String,
    target_folder_id: Option<String>,
    preferred_iroh_peer: Option<String>,
) -> Result<DownloadView, String> {
    let stored_source = state
        .store
        .get_source(&source_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("source not found: {source_id}"))?;

    let catalog_entry = find_catalog_entry(state, &source_id, &game_id)?;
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
        state,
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
    let force_iroh = preferred_iroh_peer.is_some();
    let iroh_target = preferred_iroh_peer
        .or_else(|| manifest.payload.distribution.iroh_node_id.clone())
        .or_else(|| stored_source.document.payload.transports.iroh_node_id.clone());

    let initial_peers = if force_iroh || source_used_iroh || mirrors.is_empty() {
        Vec::new()
    } else {
        probe_lan_peers(mirrors).await
    };

    if let Some(node_id) = iroh_target
        && (force_iroh || source_used_iroh || initial_peers.is_empty())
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
            external_download_key: None,
            finalizing: false,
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
        emit_if_window_exists(app, "downloads-updated", all_views);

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
        external_download_key: None,
        finalizing: false,
    };
    let view = tracked.to_view();

    {
        let mut guard = state.downloads.write().await;
        guard.insert(download_id, tracked);
    }

    let all_views = state.build_download_views().await;
    emit_if_window_exists(app, "downloads-updated", all_views);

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
                && !infohash.starts_with("http:")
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
    crate::tray::refresh_tray_recent_games(&app);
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

    let is_external = is_external_like_source_id(&source_id);
    let install_path = Path::new(&installed.install_path).to_path_buf();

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

    let (mut manifest, revocations, launched_was_installer) = if is_external {
        let mut doc = match state
            .store
            .get_manifest(
                &installed.source_id,
                &installed.game_id,
                &installed.version,
                &installed.platform,
            )
            .map_err(|e| e.to_string())?
        {
            Some(existing) => existing,
            None => ManifestDocument {
                payload: ManifestPayload {
                    schema_version: SCHEMA_VERSION,
                    source_id: installed.source_id.clone(),
                    game_id: installed.game_id.clone(),
                    title: installed.title.clone(),
                    version: installed.version.clone(),
                    platform: installed.platform.clone(),
                    release_date: installed.installed_at,
                    metadata: GameMetadata {
                        summary: String::new(),
                        genres: Vec::new(),
                        license: "External".to_string(),
                        external_ids: ExternalIds::default(),
                        cover_url: None,
                        hero_url: None,
                        logo_url: None,
                    },
                    distribution: DistributionInfo {
                        protocol: "external".to_string(),
                        infohash_v1: Some(installed.game_id.clone()),
                        infohash_v2: None,
                        torrent_url: None,
                        magnet_uri: None,
                        iroh_node_id: None,
                        web_seeds: Vec::new(),
                        total_size_bytes: installed.size_bytes,
                        critical_files: Vec::new(),
                        files_manifest: Vec::new(),
                    },
                    launch: LaunchConfig {
                        executable: "game.exe".to_string(),
                        args: Vec::new(),
                        working_dir: ".".to_string(),
                        env: BTreeMap::new(),
                        prerequisites: Vec::new(),
                        linux_compat: None,
                        save_paths: Vec::new(),
                    },
                    mods: Vec::new(),
                },
                attestations: Vec::new(),
            },
        };

        let custom_exec = overrides
            .custom_executable
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let mut effective_exec = custom_exec
            .clone()
            .unwrap_or_else(|| doc.payload.launch.executable.clone());

        let needs_rescan = custom_exec.is_none()
            && (is_installer_executable(&effective_exec)
                || resolve_safe_path(&install_path, &effective_exec)
                    .map(|p| !p.is_file())
                    .unwrap_or(true));

        if needs_rescan {
            let scan_dir = install_path.clone();
            let scan_title = installed.title.clone();
            if let Ok(detected) = tokio::task::spawn_blocking(move || {
                detect_best_game_executable(&scan_dir, &scan_title)
            })
            .await
                && let Some(found) = detected.relative_path
            {
                effective_exec = found.clone();
                doc.payload.launch.executable = found.clone();
                doc.payload.launch.working_dir = compute_working_dir_for_executable(&found);
                let _ = state.store.save_manifest(&doc);
            }
        }

        match resolve_safe_path(&install_path, &effective_exec) {
            Ok(path) if path.is_file() => {}
            Ok(_) => {
                return Ok(LaunchResult {
                    game_id,
                    launched: false,
                    pid: None,
                    message: format!("Executable is not a regular file: {effective_exec}"),
                });
            }
            Err(err) => {
                return Ok(LaunchResult {
                    game_id,
                    launched: false,
                    pid: None,
                    message: format!("Launch blocked: executable path validation failed ({err})"),
                });
            }
        }

        if custom_exec.is_none() && is_installer_executable(&effective_exec) {
            return Ok(LaunchResult {
                game_id,
                launched: false,
                pid: None,
                message: "Only an installer executable was found instead of the game. Choose a Portable or Pre-installed release via Switch Mirror, or set the game executable in Properties.".to_string(),
            });
        }

        doc.payload.launch.executable = effective_exec.clone();
        doc.payload.launch.working_dir = compute_working_dir_for_executable(&effective_exec);
        let was_installer = is_installer_executable(&effective_exec);
        (doc, None, was_installer)
    } else {
        let doc = state
            .store
            .get_manifest(
                &installed.source_id,
                &installed.game_id,
                &installed.version,
                &installed.platform,
            )
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("manifest not found for installed game {game_id}"))?;

        let rev = state
            .store
            .get_revocations(&source_id)
            .map_err(|e| e.to_string())?;

        let verification = match verify_installed_files(&install_path, &doc, rev.as_ref()) {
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

        (doc, rev, false)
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
    let _ = state.store.record_activity_event(
        "game_played",
        Some(&game_id),
        &installed.title,
        "Launched game",
    );
    if let Ok(views) = state.build_installed_views() {
        emit_if_window_exists(&app, "library-updated", views);
    }
    crate::tray::refresh_tray_recent_games(&app);

    let session_started_at = Utc::now();
    let app_handle = app.clone();
    let src_for_task = source_id.clone();
    let game_for_task = game_id.clone();
    let title_for_msg = installed.title.clone();
    let version_for_msg = installed.version.clone();
    let title_for_rescan = installed.title.clone();
    let title_for_trophies = installed.title.clone();
    let title_for_session = installed.title.clone();
    let steam_app_id = manifest
        .payload
        .metadata
        .external_ids
        .steam
        .filter(|id| *id > 0)
        .or_else(|| resolve_local_steam_app_id(&state.store, &source_id, &game_id, &installed.title));
    let exit_notify = Arc::new(tokio::sync::Notify::new());
    let last_souvenir_unix = Arc::new(AtomicI64::new(0));

    let watcher_notify = Arc::clone(&exit_notify);
    let watcher_last_souvenir = Arc::clone(&last_souvenir_unix);
    let watcher_app = app.clone();
    let watcher_install_dir = install_path.clone();
    let watcher_trophies_dir = state.trophies_dir.clone();
    let watcher_game_id = game_id.clone();
    let watcher_title = installed.title.clone();

    let watcher_handle = tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(5));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        interval.tick().await;
        loop {
            tokio::select! {
                _ = watcher_notify.notified() => break,
                _ = interval.tick() => {}
            }
            let dir = watcher_install_dir.clone();
            let tdir = watcher_trophies_dir.clone();
            let gid = watcher_game_id.clone();
            if let Ok(Ok(events)) = tokio::task::spawn_blocking(move || {
                sync_local_emulator_trophies(&dir, &tdir, &gid, steam_app_id)
            })
            .await
                && !events.is_empty()
            {
                emit_trophy_unlocked_events(&watcher_app, &watcher_title, &events);
                let st = watcher_app.state::<AppState>();
                maybe_spawn_souvenir_capture(
                    &st,
                    &watcher_last_souvenir,
                    &watcher_game_id,
                    &events,
                )
                .await;
                if let Ok(views) = st.build_installed_views() {
                    emit_if_window_exists(&watcher_app, "library-updated", views);
                }
            }
        }
    });

    tauri::async_runtime::spawn(async move {
        {
            let st_pre = app_handle.state::<AppState>();
            if tokio::time::timeout(
                Duration::from_secs(5),
                auto_backup_game_saves(&st_pre, &src_for_task, &game_for_task, "pre-launch"),
            )
            .await
            .is_err()
            {
                warn!(
                    game_id = %game_for_task,
                    "pre-launch save snapshot timed out, continuing game launch"
                );
            }
        }
        let outcome = launch_and_track_with_overrides(
            &install_path,
            &manifest,
            revocations.as_ref(),
            &overrides,
        )
        .await;
        exit_notify.notify_one();
        let _ = watcher_handle.await;

        let st = app_handle.state::<AppState>();
        let final_dir = install_path.clone();
        let final_tdir = st.trophies_dir.clone();
        let final_gid = game_for_task.clone();
        let mut unlocked_on_exit = false;
        if let Ok(Ok(events)) = tokio::task::spawn_blocking(move || {
            sync_local_emulator_trophies(&final_dir, &final_tdir, &final_gid, steam_app_id)
        })
        .await
            && !events.is_empty()
        {
            emit_trophy_unlocked_events(&app_handle, &title_for_trophies, &events);
            maybe_spawn_souvenir_capture(&st, &last_souvenir_unix, &game_for_task, &events).await;
            unlocked_on_exit = true;
        }

        let auto_sync_enabled = st.settings.read().await.auto_sync_saves_on_exit;

        if !auto_sync_enabled
            && let Some(iroh_node) = st.iroh.lock().await.clone()
        {
            let social_bg = Arc::clone(&st.social_store);
            let tdir_bg = st.trophies_dir.clone();
            let gid_bg = game_for_task.clone();
            tauri::async_runtime::spawn(async move {
                push_trophies_to_social_peers(iroh_node, social_bg, tdir_bg, gid_bg).await;
            });
        }

        match outcome {
            Ok(elapsed_secs) => {
                let ended_at = Utc::now();
                if let Err(err) =
                    st.store
                        .add_playtime(&src_for_task, &game_for_task, elapsed_secs, ended_at)
                {
                    error!(error = %err, "failed to record playtime");
                }
                if elapsed_secs > 0
                    && let Err(err) = st.store.record_play_session_with_title(
                        &src_for_task,
                        &game_for_task,
                        &title_for_session,
                        session_started_at,
                        ended_at,
                        elapsed_secs,
                    )
                {
                    error!(error = %err, "failed to record play session");
                }
                if is_external && launched_was_installer {
                    let rescan_dir = install_path.clone();
                    let rescan_title = title_for_rescan.clone();
                    if let Ok(detected) = tokio::task::spawn_blocking(move || {
                        detect_best_game_executable(&rescan_dir, &rescan_title)
                    })
                    .await
                        && !detected.is_installer
                        && let Some(new_exec) = detected.relative_path
                        && resolve_safe_path(&install_path, &new_exec)
                            .map(|p| p.is_file())
                            .unwrap_or(false)
                    {
                        manifest.payload.launch.executable = new_exec.clone();
                        manifest.payload.launch.working_dir = compute_working_dir_for_executable(&new_exec);
                        let _ = st.store.save_manifest(&manifest);
                    }
                }
                if let Ok(views) = st.build_installed_views() {
                    emit_if_window_exists(&app_handle, "library-updated", views);
                }
                crate::tray::refresh_tray_recent_games(&app_handle);
                info!(
                    game_id = %game_for_task,
                    elapsed_secs,
                    "game session ended and playtime recorded"
                );
                if auto_sync_enabled {
                    let sync_app = app_handle.clone();
                    let sync_src = src_for_task.clone();
                    let sync_gid = game_for_task.clone();
                    let sync_title = title_for_session.clone();
                    let sync_install_dir = install_path.clone();
                    tokio::spawn(async move {
                        run_post_exit_auto_sync(
                            sync_app,
                            sync_src,
                            sync_gid,
                            sync_title,
                            sync_install_dir,
                        )
                        .await;
                    });
                } else {
                    auto_backup_game_saves(&st, &src_for_task, &game_for_task, "post-gameplay").await;
                }
            }
            Err(err) => {
                if unlocked_on_exit && let Ok(views) = st.build_installed_views() {
                    emit_if_window_exists(&app_handle, "library-updated", views);
                }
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

async fn run_post_exit_auto_sync(
    app: AppHandle,
    source_id: String,
    game_id: String,
    game_title: String,
    install_dir: PathBuf,
) {
    let st = app.state::<AppState>();
    let mut saves_synced = false;
    let mut conflict_detected = false;
    let mut synced_with_peer = false;
    let mut trophies_synced = false;

    let maybe_iroh = st.iroh.lock().await.clone();
    let online_peers = if maybe_iroh.is_some() {
        collect_online_social_peers(&st).await
    } else {
        Vec::new()
    };

    if maybe_iroh.is_some() && !online_peers.is_empty() {
        let mut any_peer_reached = false;
        for peer_id in &online_peers {
            match tokio::time::timeout(
                POST_EXIT_SAVE_SYNC_TIMEOUT,
                sync_game_saves_inner(&app, &st, &source_id, &game_id, Some(peer_id.clone())),
            )
            .await
            {
                Ok(Ok(res)) => {
                    any_peer_reached = true;
                    if res.status == "conflict" {
                        conflict_detected = true;
                        break;
                    }
                    if res.status == "synced" {
                        saves_synced = true;
                        synced_with_peer = true;
                    }
                }
                Ok(Err(err)) => {
                    warn!(
                        game_id = %game_id,
                        peer_id = %peer_id,
                        error = %err,
                        "post-exit peer save sync skipped"
                    );
                }
                Err(_) => {
                    warn!(
                        game_id = %game_id,
                        peer_id = %peer_id,
                        "post-exit peer save sync timed out"
                    );
                }
            }
        }
        if !any_peer_reached
            && !conflict_detected
            && let Ok(res) = sync_game_saves_inner(&app, &st, &source_id, &game_id, None).await
            && res.status == "synced"
        {
            saves_synced = true;
        }
    } else if let Ok(res) = sync_game_saves_inner(&app, &st, &source_id, &game_id, None).await
        && res.status == "synced"
    {
        saves_synced = true;
    }

    if let Some(iroh_node) = maybe_iroh {
        let (remote_events, synced_any) = sync_trophies_with_social_peers_detailed(
            &iroh_node,
            &st.social_store,
            &install_dir,
            &st.trophies_dir,
            &game_id,
        )
        .await;
        if !remote_events.is_empty() {
            emit_trophy_unlocked_events(&app, &game_title, &remote_events);
            if let Ok(views) = st.build_installed_views() {
                emit_if_window_exists(&app, "library-updated", views);
            }
        }
        if synced_any || !remote_events.is_empty() {
            trophies_synced = true;
        }
    }

    if saves_synced || trophies_synced || conflict_detected {
        let message = if conflict_detected {
            format!(
                "Save conflict detected for {game_title}. Choose which version to keep."
            )
        } else if saves_synced && trophies_synced {
            format!("Synced saves and trophies for {game_title}.")
        } else if saves_synced {
            if synced_with_peer {
                format!("Synced saves with peers for {game_title}.")
            } else {
                format!("Backed up local saves for {game_title}.")
            }
        } else {
            format!("Synced trophies with peers for {game_title}.")
        };

        emit_if_window_exists(
            &app,
            "post-exit-sync-status",
            PostExitSyncStatusEvent {
                game_id,
                game_title,
                saves_synced,
                trophies_synced,
                conflict_detected,
                message,
            },
        );
    }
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

pub fn parse_download_priority_level(raw: &str) -> Result<i32, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "high" => Ok(10),
        "normal" => Ok(0),
        other => Err(format!(
            "invalid download priority '{other}': expected 'high' or 'normal'"
        )),
    }
}

#[tauri::command]
pub async fn set_download_priority(
    app: AppHandle,
    state: State<'_, AppState>,
    download_id: String,
    priority: String,
) -> Result<Vec<DownloadView>, String> {
    let base_level = parse_download_priority_level(&priority)?;
    let exists = state.downloads.read().await.contains_key(&download_id);
    if !exists {
        return Err(format!("download not found: {download_id}"));
    }
    let level = if base_level > 0 {
        let current_views = state.build_download_views().await;
        let max_prio = current_views
            .iter()
            .filter(|v| v.download_id != download_id)
            .map(|v| v.priority)
            .max()
            .unwrap_or(0);
        max_prio.max(0).saturating_add(10)
    } else {
        0
    };
    state.set_download_priority_value(&download_id, level);
    let all_views = state.build_download_views().await;
    emit_if_window_exists(&app, "downloads-updated", all_views.clone());
    Ok(all_views)
}

fn download_queue_bucket(view: &DownloadView) -> Option<(bool, bool)> {
    let is_active = match view.state.as_str() {
        "downloading" | "queued" => true,
        "paused" => false,
        _ => return None,
    };
    Some((is_active, view.priority > 0))
}

pub fn compute_reordered_download_queue(
    ordered_ids: &[String],
    download_id: &str,
    direction: &str,
    is_high_tier: bool,
) -> Result<Vec<(String, i32)>, String> {
    let normalized_dir = direction.trim().to_ascii_lowercase();
    let move_up = match normalized_dir.as_str() {
        "up" => true,
        "down" => false,
        other => {
            return Err(format!(
                "invalid queue direction '{other}': expected 'up' or 'down'"
            ));
        }
    };

    let Some(idx) = ordered_ids.iter().position(|id| id == download_id) else {
        return Err(format!("download not found in queue: {download_id}"));
    };

    let mut reordered = ordered_ids.to_vec();
    if move_up {
        if idx > 0 {
            reordered.swap(idx, idx - 1);
        }
    } else if idx + 1 < reordered.len() {
        reordered.swap(idx, idx + 1);
    }

    let total = reordered.len();
    let priorities = reordered
        .into_iter()
        .enumerate()
        .map(|(pos, id)| {
            let prio = if is_high_tier {
                i32::try_from((total - pos).saturating_mul(10)).unwrap_or(i32::MAX)
            } else {
                -(i32::try_from(pos).unwrap_or(i32::MAX - 1))
            };
            (id, prio)
        })
        .collect();

    Ok(priorities)
}

async fn pause_single_download(
    state: &AppState,
    download_id: &str,
    allowed_states: Option<&[&str]>,
) -> Result<Option<DownloadView>, String> {
    let infohash = {
        let guard = state.downloads.read().await;
        let tracked = guard
            .get(download_id)
            .ok_or_else(|| format!("download not found: {download_id}"))?;
        if let Some(states) = allowed_states
            && !states.contains(&tracked.record.state.as_str())
        {
            return Ok(None);
        }
        tracked.record.infohash.clone()
    };

    if infohash.starts_with("iroh:") || infohash.starts_with("http:") {
        let mut cancels = state.iroh_cancels.write().await;
        if let Some(flag) = cancels.remove(download_id) {
            flag.store(true, Ordering::SeqCst);
        }
    } else if let Some(engine) = state.engine.lock().await.clone() {
        let _ = engine.pause(&infohash).await;
    }

    let view = {
        let mut guard = state.downloads.write().await;
        let tracked = guard
            .get_mut(download_id)
            .ok_or_else(|| format!("download not found: {download_id}"))?;
        if let Some(states) = allowed_states
            && !states.contains(&tracked.record.state.as_str())
        {
            return Ok(None);
        }
        tracked.finalizing = false;
        tracked.record.state = "paused".to_string();
        tracked.download_speed_bps = 0;
        tracked.upload_speed_bps = 0;
        tracked.peers = 0;
        tracked.record.updated_at = Utc::now();
        let _ = state.store.upsert_download(&tracked.record);
        tracked.to_view_with_priority(state.get_download_priority(download_id))
    };

    Ok(Some(view))
}

#[tauri::command]
pub async fn pause_download(
    app: AppHandle,
    state: State<'_, AppState>,
    download_id: String,
) -> Result<DownloadView, String> {
    let view = pause_single_download(&state, &download_id, None)
        .await?
        .ok_or_else(|| format!("download not found: {download_id}"))?;
    let all_views = state.build_download_views().await;
    emit_if_window_exists(&app, "downloads-updated", all_views);
    Ok(view)
}

async fn resume_single_download(
    app: &AppHandle,
    state: &AppState,
    download_id: &str,
) -> Result<DownloadView, String> {
    let (record, ext_download_key) = {
        let guard = state.downloads.read().await;
        guard
            .get(download_id)
            .map(|d| (d.record.clone(), d.external_download_key.clone()))
            .ok_or_else(|| format!("download not found: {download_id}"))?
    };

    if let Some(url) = record.infohash.strip_prefix("http:").map(str::to_string) {
        validate_artwork_url(&url)?;
        let ext_meta = ext_download_key
            .as_deref()
            .and_then(|k| state.store.get_external_download_by_key(k).ok().flatten());
        let (updated_record, view) = {
            let mut guard = state.downloads.write().await;
            let tracked = guard
                .get_mut(download_id)
                .ok_or_else(|| format!("download not found: {download_id}"))?;
            tracked.finalizing = false;
            tracked.record.state = "downloading".to_string();
            tracked.record.error_message = None;
            tracked.peers = 1;
            tracked.connection_type = Some("http_seed".to_string());
            tracked.record.updated_at = Utc::now();
            let _ = state.store.upsert_download(&tracked.record);
            (
                tracked.record.clone(),
                tracked.to_view_with_priority(state.get_download_priority(download_id)),
            )
        };
        spawn_http_external_download(app.clone(), url, updated_record, ext_meta).await;
        return Ok(view);
    }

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
                .get_mut(download_id)
                .ok_or_else(|| format!("download not found: {download_id}"))?;
            tracked.record.state = "downloading".to_string();
            tracked.record.error_message = None;
            tracked.peers = candidate_peers.len().max(1);
            tracked.record.updated_at = Utc::now();
            let _ = state.store.upsert_download(&tracked.record);
            (
                tracked.record.clone(),
                tracked.to_view_with_priority(state.get_download_priority(download_id)),
            )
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

        return Ok(view);
    }

    let engine = state.ensure_engine().await?;
    let in_engine = engine
        .status(&record.infohash)
        .await
        .ok()
        .flatten()
        .is_some();

    let mut refreshed_infohash: Option<String> = None;
    if in_engine {
        engine
            .resume(&record.infohash)
            .await
            .map_err(|e| format!("failed to resume download: {e}"))?;
    } else {
        let install_dir = PathBuf::from(&record.install_path);
        let maybe_manifest = state
            .store
            .get_manifest(
                &record.source_id,
                &record.game_id,
                &record.version,
                &record.platform,
            )
            .ok()
            .flatten();

        let readd_result = if let Some(manifest) = maybe_manifest {
            let mirrors = state
                .store
                .get_source(&record.source_id)
                .ok()
                .flatten()
                .map(|s| s.document.payload.transports.https_mirrors)
                .unwrap_or_default();
            start_manifest_download(&engine, &manifest, &mirrors, install_dir, Vec::new()).await
        } else if let Some(magnet_uri) =
            recover_magnet_uri_for_download(&state.store, &record, ext_download_key.as_deref())
        {
            engine
                .add_magnet(&magnet_uri, install_dir, Vec::new())
                .await
                .map_err(|e| format!("failed to re-add torrent download: {e}"))
        } else {
            Err("Unable to resume torrent after restart: magnet metadata is missing. Please restart the download from the store.".to_string())
        };

        match readd_result {
            Ok(progress) => {
                if !progress.infohash.trim().is_empty() {
                    refreshed_infohash = Some(progress.infohash);
                }
            }
            Err(err_msg) => {
                {
                    let mut guard = state.downloads.write().await;
                    if let Some(tracked) = guard.get_mut(download_id) {
                        tracked.finalizing = false;
                        tracked.record.state = "paused".to_string();
                        tracked.record.error_message = Some(err_msg.clone());
                        tracked.download_speed_bps = 0;
                        tracked.upload_speed_bps = 0;
                        tracked.peers = 0;
                        tracked.record.updated_at = Utc::now();
                        let _ = state.store.upsert_download(&tracked.record);
                    }
                }
                return Err(err_msg);
            }
        }
    }

    let view = {
        let mut guard = state.downloads.write().await;
        let tracked = guard
            .get_mut(download_id)
            .ok_or_else(|| format!("download not found: {download_id}"))?;
        if let Some(new_hash) = refreshed_infohash {
            tracked.record.infohash = new_hash;
        }
        tracked.finalizing = false;
        tracked.record.state = if record.progress_percent >= 100.0 {
            "seeding".to_string()
        } else {
            "downloading".to_string()
        };
        tracked.record.error_message = None;
        tracked.record.updated_at = Utc::now();
        let _ = state.store.upsert_download(&tracked.record);
        tracked.to_view_with_priority(state.get_download_priority(download_id))
    };

    Ok(view)
}

#[tauri::command]
pub async fn resume_download(
    app: AppHandle,
    state: State<'_, AppState>,
    download_id: String,
) -> Result<DownloadView, String> {
    let result = resume_single_download(&app, &state, &download_id).await;
    let all_views = state.build_download_views().await;
    emit_if_window_exists(&app, "downloads-updated", all_views);
    result
}

#[tauri::command]
pub async fn pause_all_downloads(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<DownloadView>, String> {
    let target_ids: Vec<String> = {
        let guard = state.downloads.read().await;
        guard
            .values()
            .filter(|d| matches!(d.record.state.as_str(), "downloading" | "queued"))
            .map(|d| d.record.download_id.clone())
            .collect()
    };
    for dl_id in target_ids {
        if let Err(err) =
            pause_single_download(&state, &dl_id, Some(&["downloading", "queued"])).await
        {
            warn!(download_id = %dl_id, error = %err, "pause_all_downloads skipped download");
        }
    }
    let all_views = state.build_download_views().await;
    emit_if_window_exists(&app, "downloads-updated", all_views.clone());
    Ok(all_views)
}

#[tauri::command]
pub async fn resume_all_downloads(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<DownloadView>, String> {
    let paused_ids: Vec<String> = state
        .build_download_views()
        .await
        .into_iter()
        .filter(|v| v.state == "paused")
        .map(|v| v.download_id)
        .collect();
    for dl_id in paused_ids {
        let still_paused = {
            let guard = state.downloads.read().await;
            guard
                .get(&dl_id)
                .map(|d| d.record.state == "paused")
                .unwrap_or(false)
        };
        if !still_paused {
            continue;
        }
        if let Err(err) = resume_single_download(&app, &state, &dl_id).await {
            warn!(download_id = %dl_id, error = %err, "resume_all_downloads skipped download");
        }
    }
    let all_views = state.build_download_views().await;
    emit_if_window_exists(&app, "downloads-updated", all_views.clone());
    Ok(all_views)
}

#[tauri::command]
pub async fn move_download_in_queue(
    app: AppHandle,
    state: State<'_, AppState>,
    download_id: String,
    direction: String,
) -> Result<Vec<DownloadView>, String> {
    let current_views = state.build_download_views().await;
    let target_bucket = current_views
        .iter()
        .find(|v| v.download_id == download_id)
        .and_then(download_queue_bucket)
        .ok_or_else(|| format!("download is not reorderable in queue: {download_id}"))?;
    let queue_ids: Vec<String> = current_views
        .into_iter()
        .filter(|v| download_queue_bucket(v) == Some(target_bucket))
        .map(|v| v.download_id)
        .collect();
    let reordered =
        compute_reordered_download_queue(&queue_ids, &download_id, &direction, target_bucket.1)?;
    for (id, prio) in reordered {
        state.set_download_priority_value(&id, prio);
    }
    let all_views = state.build_download_views().await;
    emit_if_window_exists(&app, "downloads-updated", all_views.clone());
    Ok(all_views)
}

fn is_valid_btih_infohash(raw: &str) -> bool {
    let trimmed = raw.trim();
    (trimmed.len() == 40 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()))
        || (trimmed.len() == 32
            && trimmed
                .bytes()
                .all(|b| matches!(b, b'A'..=b'Z' | b'a'..=b'z' | b'2'..=b'7')))
}

fn pick_matching_magnet_uri(uris: &[String], infohash: &str) -> Option<String> {
    let target = infohash.trim().to_ascii_lowercase();
    if !target.is_empty()
        && let Some(exact) = uris.iter().find(|uri| {
            uri.starts_with("magnet:?") && uri.to_ascii_lowercase().contains(&target)
        })
    {
        return Some(exact.clone());
    }
    uris.iter().find(|uri| uri.starts_with("magnet:?")).cloned()
}

fn recover_magnet_uri_for_download(
    store: &Store,
    record: &DownloadRecord,
    ext_download_key: Option<&str>,
) -> Option<String> {
    if record.infohash.starts_with("magnet:?") {
        return Some(record.infohash.clone());
    }
    if let Some(key) = ext_download_key
        && let Ok(Some(ext)) = store.get_external_download_by_key(key)
        && let Some(uri) = pick_matching_magnet_uri(&ext.uris, &record.infohash)
    {
        return Some(uri);
    }

    let normalized = normalize_game_title(&record.title);
    if !normalized.is_empty()
        && let Ok(options) = store.list_external_options_for_title(&normalized)
    {
        let target = record.infohash.trim().to_ascii_lowercase();
        if !target.is_empty() {
            for opt in options.iter().filter(|o| o.source_id == record.source_id) {
                if let Some(uri) = opt
                    .uris
                    .iter()
                    .find(|u| u.starts_with("magnet:?") && u.to_ascii_lowercase().contains(&target))
                {
                    return Some(uri.clone());
                }
            }
            for opt in &options {
                if let Some(uri) = opt
                    .uris
                    .iter()
                    .find(|u| u.starts_with("magnet:?") && u.to_ascii_lowercase().contains(&target))
                {
                    return Some(uri.clone());
                }
            }
        }
    }

    if is_valid_btih_infohash(&record.infohash) {
        return Some(format!("magnet:?xt=urn:btih:{}", record.infohash.trim()));
    }

    None
}

#[tauri::command]
pub async fn cancel_download(
    app: AppHandle,
    state: State<'_, AppState>,
    download_id: String,
) -> Result<(), String> {
    let pending_update = state.take_pending_game_update(&download_id);
    state.remove_download_priority(&download_id);
    let removed = {
        let mut guard = state.downloads.write().await;
        guard.remove(&download_id)
    };

    if let Some(tracked) = removed {
        let delete_files = pending_update.is_none()
            && tracked.record.state != "seeding"
            && tracked.record.state != "completed";
        if tracked.record.infohash.starts_with("iroh:")
            || tracked.record.infohash.starts_with("http:")
        {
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

    if let Some(pending) = pending_update {
        state
            .restore_mods_and_emit_failed(&app, &pending, "Update download cancelled")
            .await;
    }

    let all_views = state.build_download_views().await;
    emit_if_window_exists(&app, "downloads-updated", all_views);
    Ok(())
}

#[tauri::command]
pub async fn cancel_and_remove_download(
    app: AppHandle,
    state: State<'_, AppState>,
    download_id: String,
) -> Result<(), String> {
    let pending_update = state.take_pending_game_update(&download_id);
    state.remove_download_priority(&download_id);
    let removed = {
        let mut guard = state.downloads.write().await;
        guard.remove(&download_id)
    };

    if let Some(tracked) = removed {
        if tracked.record.infohash.starts_with("iroh:")
            || tracked.record.infohash.starts_with("http:")
        {
            let mut cancels = state.iroh_cancels.write().await;
            if let Some(flag) = cancels.remove(&download_id) {
                flag.store(true, Ordering::SeqCst);
            }
        } else if let Some(engine) = state.engine.lock().await.clone() {
            let _ = engine.pause(&tracked.record.infohash).await;
            let _ = engine.remove(&tracked.record.infohash, false).await;
        }
    }

    state
        .store
        .remove_download(&download_id)
        .map_err(|e| e.to_string())?;

    if let Some(pending) = pending_update {
        state
            .restore_mods_and_emit_failed(&app, &pending, "Update download cancelled")
            .await;
    }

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
    mut settings: AppSettings,
) -> Result<AppSettings, String> {
    let prev = state.settings.read().await.clone();
    settings.download_schedule = prev.download_schedule;
    settings.default_moonlight_host = prev.default_moonlight_host;
    settings.max_seeding_ratio = sanitize_max_seeding_ratio(settings.max_seeding_ratio)?;
    settings.controller_glyph_style =
        sanitize_controller_glyph_style(&settings.controller_glyph_style);
    settings.gamepad_deadzone = sanitize_gamepad_deadzone(settings.gamepad_deadzone)?;
    if settings.autostart_minimized != prev.autostart_minimized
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

async fn pause_active_downloads_collect_ids(
    app: &AppHandle,
    state: &AppState,
    include_queued: bool,
) -> Vec<String> {
    let active_ids: Vec<(String, String)> = {
        let guard = state.downloads.read().await;
        guard
            .values()
            .filter(|d| {
                d.record.state == "downloading" || (include_queued && d.record.state == "queued")
            })
            .map(|d| (d.record.download_id.clone(), d.record.infohash.clone()))
            .collect()
    };
    if active_ids.is_empty() {
        return Vec::new();
    }

    let maybe_engine = state.engine.lock().await.clone();
    let mut paused_ids = Vec::new();
    for (dl_id, infohash) in active_ids {
        if infohash.starts_with("iroh:") || infohash.starts_with("http:") {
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
                tracked.finalizing = false;
                tracked.record.state = "paused".to_string();
                tracked.download_speed_bps = 0;
                tracked.peers = 0;
                tracked.record.updated_at = Utc::now();
                let _ = state.store.upsert_download(&tracked.record);
            }
        }
        paused_ids.push(dl_id);
    }

    let views = state.build_download_views().await;
    emit_if_window_exists(app, "downloads-updated", views);
    paused_ids
}

async fn resume_paused_downloads_by_ids(
    app: &AppHandle,
    state: &AppState,
    ids_to_resume: Vec<String>,
) {
    if ids_to_resume.is_empty() {
        return;
    }

    for dl_id in ids_to_resume {
        let maybe_record = {
            let guard = state.downloads.read().await;
            guard
                .get(&dl_id)
                .filter(|d| d.record.state == "paused")
                .map(|d| (d.record.clone(), d.external_download_key.clone()))
        };
        let Some((record, ext_key)) = maybe_record else {
            continue;
        };

        if let Some(url) = record.infohash.strip_prefix("http:").map(str::to_string) {
            if validate_artwork_url(&url).is_err() {
                continue;
            }
            let ext_meta = ext_key
                .as_deref()
                .and_then(|k| state.store.get_external_download_by_key(k).ok().flatten());
            let updated_rec = {
                let mut guard = state.downloads.write().await;
                if let Some(tracked) = guard.get_mut(&dl_id) {
                    tracked.record.state = "downloading".to_string();
                    tracked.peers = 1;
                    tracked.record.updated_at = Utc::now();
                    let _ = state.store.upsert_download(&tracked.record);
                    tracked.record.clone()
                } else {
                    continue;
                }
            };
            spawn_http_external_download(app.clone(), url, updated_rec, ext_meta).await;
        } else if let Some(node_id) = record.infohash.strip_prefix("iroh:").map(str::to_string) {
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

async fn pause_active_downloads_for_gameplay(app: &AppHandle, state: &AppState) {
    let paused_ids = pause_active_downloads_collect_ids(app, state, false).await;
    if !paused_ids.is_empty() {
        let mut paused_guard = state.paused_for_gameplay.write().await;
        paused_guard.extend(paused_ids);
    }
}

async fn resume_downloads_after_gameplay(app: &AppHandle, state: &AppState) {
    let ids_to_resume: Vec<String> = {
        let mut guard = state.paused_for_gameplay.write().await;
        std::mem::take(&mut *guard)
    };
    resume_paused_downloads_by_ids(app, state, ids_to_resume).await;
}

pub(crate) async fn pause_active_downloads_for_battery(app: &AppHandle, state: &AppState) {
    let paused_ids = pause_active_downloads_collect_ids(app, state, true).await;
    if !paused_ids.is_empty() {
        state.paused_by_battery.store(true, Ordering::SeqCst);
        let mut paused_guard = state.paused_by_battery_ids.write().await;
        paused_guard.extend(paused_ids);
    }
}

pub(crate) async fn resume_downloads_after_battery(app: &AppHandle, state: &AppState) {
    state.paused_by_battery.store(false, Ordering::SeqCst);
    let ids_to_resume: Vec<String> = {
        let mut guard = state.paused_by_battery_ids.write().await;
        std::mem::take(&mut *guard)
    };
    resume_paused_downloads_by_ids(app, state, ids_to_resume).await;
}

fn dir_has_regular_file(dir: &Path) -> bool {
    walkdir::WalkDir::new(dir)
        .follow_links(false)
        .into_iter()
        .filter_map(|e| e.ok())
        .any(|e| !e.path_is_symlink() && e.file_type().is_file())
}

async fn auto_backup_game_saves(state: &AppState, source_id: &str, game_id: &str, phase: &str) {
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
        if !dir_has_regular_file(&save_dir) {
            return Ok::<(), opendepot_saves::SavesError>(());
        }
        let snap = create_save_snapshot(&gid, &save_dir, &device_id, &device_name)?;
        if snap.meta.file_count > 0 {
            let _ = store_rolling_backup(&backup_root, &gid, &snap, DEFAULT_MAX_BACKUPS)?;
        }
        Ok::<(), opendepot_saves::SavesError>(())
    })
    .await;

    match res {
        Ok(Ok(())) => {}
        Ok(Err(err)) => {
            warn!(game_id = %game_id, phase, error = %err, "auto save snapshot skipped");
        }
        Err(err) => {
            warn!(game_id = %game_id, phase, error = %err, "auto save snapshot task failed");
        }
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
                let mut was_previously_installed = false;
                let mut verified_ok = false;
                let mut verify_err_msg: Option<String> = None;
                {
                    let mut guard = state.downloads.write().await;
                    if let Some(tracked) = guard.get_mut(&download_id) {
                        match verify_outcome {
                            Ok(()) => {
                                verified_ok = true;
                                let existing = state
                                    .store
                                    .get_installed_game(&record.source_id, &record.game_id)
                                    .ok()
                                    .flatten();
                                was_previously_installed = existing.is_some();
                                let installed_rec = InstalledGameRecord {
                                    source_id: record.source_id.clone(),
                                    game_id: record.game_id.clone(),
                                    version: record.version.clone(),
                                    platform: record.platform.clone(),
                                    title: record.title.clone(),
                                    install_path: record.install_path.clone(),
                                    size_bytes: tracked.record.total_bytes,
                                    playtime_seconds: existing
                                        .as_ref()
                                        .map(|g| g.playtime_seconds)
                                        .unwrap_or(0),
                                    last_played_at: existing.and_then(|g| g.last_played_at),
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
                                verify_err_msg = Some(err_msg.clone());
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
                if verified_ok {
                    if let Some(pending) = state.take_pending_game_update(&download_id) {
                        state.complete_pending_game_update(&app, pending).await;
                    } else if library_changed {
                        let (kind, detail) = if was_previously_installed {
                            ("game_updated", format!("Updated to {}", record.version))
                        } else {
                            ("game_installed", format!("Installed v{}", record.version))
                        };
                        let _ = state.store.record_activity_event(
                            kind,
                            Some(&record.game_id),
                            &record.title,
                            &detail,
                        );
                        if let Ok(installed) = state.build_installed_views() {
                            emit_if_window_exists(&app, "library-updated", installed);
                        }
                    }
                } else if let Some(ref err_msg) = verify_err_msg {
                    state
                        .fail_pending_game_update(&app, &download_id, err_msg)
                        .await;
                }
            }
            Err(P2pError::Cancelled) => {
                let mut changed = false;
                {
                    let mut guard = state.downloads.write().await;
                    if let Some(tracked) = guard.get_mut(&download_id) {
                        tracked.finalizing = false;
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
                    let err_text = err.to_string();
                    let mut guard = state.downloads.write().await;
                    if let Some(tracked) = guard.get_mut(&download_id) {
                        tracked.record.state = "error".to_string();
                        tracked.record.error_message = Some(err_text.clone());
                        tracked.download_speed_bps = 0;
                        tracked.peers = 0;
                        tracked.record.updated_at = Utc::now();
                        let _ = state.store.upsert_download(&tracked.record);
                    }
                    drop(guard);
                    state
                        .fail_pending_game_update(&app, &download_id, &err_text)
                        .await;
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

fn format_human_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let val = bytes as f64;
    if val >= GB {
        format!("{:.2} GB", val / GB)
    } else if val >= MB {
        format!("{:.1} MB", val / MB)
    } else if val >= KB {
        format!("{:.0} KB", val / KB)
    } else {
        format!("{bytes} B")
    }
}

fn sanitize_external_game_id(normalized_title: &str, download_key: &str) -> Result<String, String> {
    let mut slug = String::with_capacity(64);
    for ch in normalized_title.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
        if slug.len() >= 48 {
            break;
        }
    }
    let trimmed = slug.trim_matches('-');
    let suffix = &sha256_bytes(download_key.as_bytes())[..8];
    let candidate = if trimmed.is_empty() {
        format!("ext-game-{suffix}")
    } else {
        format!("{trimmed}-{suffix}")
    };
    validate_safe_id_segment(&candidate)?;
    Ok(candidate)
}

fn sort_store_game_groups(list: &mut [StoreGameGroupView], sort_key: &str) {
    match sort_key {
        "title" => list.sort_by_key(|a| a.title.to_lowercase()),
        "size" => list.sort_by(|a, b| {
            b.best_size_bytes
                .cmp(&a.best_size_bytes)
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        }),
        "sources" | "options" => list.sort_by(|a, b| {
            b.option_count
                .cmp(&a.option_count)
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        }),
        _ => list.sort_by(|a, b| {
            b.latest_upload_date
                .cmp(&a.latest_upload_date)
                .then_with(|| {
                    let a_verified = a.best_trust_status == "verified";
                    let b_verified = b.best_trust_status == "verified";
                    b_verified.cmp(&a_verified)
                })
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        }),
    }
}

type StoreGroupSourceSets = HashMap<String, HashSet<String>>;

fn build_peerdeck_store_groups_with_sources(
    state: &AppState,
    query: &str,
    source_id: Option<&str>,
    genre: Option<&str>,
    sort_key: &str,
    installed_keys: &HashSet<(String, String)>,
    installed_norm_titles: &HashSet<String>,
) -> Result<(Vec<StoreGameGroupView>, StoreGroupSourceSets), String> {
    let entries = state
        .store
        .search_catalog(query, source_id, genre)
        .map_err(|e| e.to_string())?;
    if entries.is_empty() {
        return Ok((Vec::new(), HashMap::new()));
    }

    let sources = state.store.list_sources().map_err(|e| e.to_string())?;
    let source_map: HashMap<String, _> = sources
        .into_iter()
        .map(|s| (s.source_id.clone(), s))
        .collect();

    let mut rev_cache = HashMap::new();
    let mut grouped: HashMap<String, StoreGameGroupView> = HashMap::new();
    let mut source_sets: HashMap<String, HashSet<String>> = HashMap::new();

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
        let view = catalog_entry_to_view(
            state,
            &stored_source.document,
            &stored_entry.entry,
            manifest.as_ref(),
            revocations,
            installed_keys,
        );
        let norm = normalize_game_title(&view.title);
        if norm.is_empty() {
            continue;
        }
        let trust_str = trust_status_to_string(view.trust_status.clone());
        let upload_date = manifest
            .as_ref()
            .map(|m| m.payload.release_date.to_rfc3339());
        let steam_app_id = manifest
            .as_ref()
            .and_then(|m| m.payload.metadata.external_ids.steam);
        let is_installed = view.installed || installed_norm_titles.contains(&norm);

        source_sets
            .entry(norm.clone())
            .or_default()
            .insert(stored_entry.source_id.clone());
        let distinct_count = u32::try_from(source_sets.get(&norm).map_or(1, HashSet::len))
            .unwrap_or(u32::MAX)
            .max(1);

        match grouped.get_mut(&norm) {
            Some(existing) => {
                existing.option_count += 1;
                existing.source_count = distinct_count;
                existing.installed = existing.installed || is_installed;
                if existing.cover_url.is_none() && view.cover_url.is_some() {
                    existing.cover_url = view.cover_url;
                }
                if existing.hero_url.is_none() && view.hero_url.is_some() {
                    existing.hero_url = view.hero_url;
                }
                if upload_date > existing.latest_upload_date {
                    existing.latest_upload_date = upload_date;
                }
                if existing.best_trust_status != "verified" && trust_str == "verified" {
                    existing.best_trust_status = trust_str;
                    existing.primary_source_id = view.source_id;
                    existing.primary_game_id = Some(view.game_id);
                    existing.primary_source_name = view.source_name;
                    existing.best_size_bytes = view.total_size_bytes;
                }
            }
            None => {
                let summary = if view.summary.trim().is_empty() {
                    None
                } else {
                    Some(view.summary)
                };
                grouped.insert(
                    norm.clone(),
                    StoreGameGroupView {
                        normalized_title: norm,
                        title: view.title,
                        cover_url: view.cover_url,
                        hero_url: view.hero_url,
                        summary,
                        genres: view.genres,
                        steam_app_id,
                        installed: is_installed,
                        best_trust_status: trust_str,
                        option_count: 1,
                        source_count: distinct_count,
                        best_size_bytes: view.total_size_bytes,
                        latest_upload_date: upload_date,
                        primary_source_id: view.source_id,
                        primary_game_id: Some(view.game_id),
                        primary_download_key: None,
                        primary_source_name: view.source_name,
                        has_instant_play: true,
                    },
                );
            }
        }
    }

    let mut list: Vec<StoreGameGroupView> = grouped.into_values().collect();
    sort_store_game_groups(&mut list, sort_key);
    Ok((list, source_sets))
}

#[allow(clippy::too_many_arguments)]
fn merge_external_options_into_peerdeck_groups(
    store: &Store,
    peerdeck_groups: &mut [StoreGameGroupView],
    peerdeck_source_sets: &mut HashMap<String, HashSet<String>>,
    genre_filter: Option<&str>,
    min_size_bytes: Option<u64>,
    max_size_bytes: Option<u64>,
    instant_play_only: bool,
) -> (HashSet<String>, usize) {
    let mut peerdeck_titles = HashSet::with_capacity(peerdeck_groups.len());
    let mut overlap_count = 0usize;
    for group in peerdeck_groups {
        peerdeck_titles.insert(group.normalized_title.clone());
        let src_set = peerdeck_source_sets
            .entry(group.normalized_title.clone())
            .or_default();
        if src_set.is_empty() && !group.primary_source_id.trim().is_empty() {
            src_set.insert(group.primary_source_id.clone());
        }
        if let Ok(ext_opts) = store.list_external_options_for_title(&group.normalized_title) {
            let matching_opts: Vec<_> = ext_opts
                .into_iter()
                .filter(|opt| {
                    if let Some(target_genre) = genre_filter
                        && !opt
                            .genres
                            .iter()
                            .any(|g| g.eq_ignore_ascii_case(target_genre))
                    {
                        return false;
                    }
                    if let Some(min_b) = min_size_bytes
                        && opt.file_size_bytes < min_b
                    {
                        return false;
                    }
                    if let Some(max_b) = max_size_bytes
                        && opt.file_size_bytes > max_b
                    {
                        return false;
                    }
                    if instant_play_only
                        && !(is_instant_play_release_title(&opt.raw_title)
                            || is_instant_play_release_title(&opt.source_name))
                    {
                        return false;
                    }
                    true
                })
                .collect();
            if !matching_opts.is_empty() {
                overlap_count += 1;
                group.option_count = group.option_count.saturating_add(matching_opts.len());
                if group.primary_download_key.is_none() {
                    group.primary_download_key = Some(matching_opts[0].download_key.clone());
                }
                for opt in &matching_opts {
                    src_set.insert(opt.source_id.clone());
                }
            }
        }
        group.source_count = if group.option_count > 0 {
            u32::try_from(src_set.len()).unwrap_or(u32::MAX).max(1)
        } else {
            0
        };
    }
    (peerdeck_titles, overlap_count)
}

#[allow(clippy::too_many_arguments)]
fn filter_peerdeck_store_groups(
    store: &Store,
    groups: Vec<StoreGameGroupView>,
    min_size_bytes: Option<u64>,
    max_size_bytes: Option<u64>,
    controller_only: bool,
    trust_mode: Option<&str>,
    instant_play_only: bool,
) -> Vec<StoreGameGroupView> {
    groups
        .into_iter()
        .filter(|group| {
            if instant_play_only && !group.has_instant_play {
                return false;
            }
            if let Some(min_b) = min_size_bytes
                && group.best_size_bytes < min_b
            {
                return false;
            }
            if let Some(max_b) = max_size_bytes
                && group.best_size_bytes > max_b
            {
                return false;
            }
            if let Some(mode) = trust_mode {
                if mode.eq_ignore_ascii_case("verified")
                    && !group.best_trust_status.eq_ignore_ascii_case("verified")
                {
                    return false;
                }
                if mode.eq_ignore_ascii_case("external") {
                    return false;
                }
            }
            if controller_only {
                let has_ctrl = store
                    .get_cached_metadata(&group.normalized_title)
                    .ok()
                    .flatten()
                    .and_then(|m| m.controller_support)
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false);
                if !has_ctrl {
                    return false;
                }
            }
            true
        })
        .collect()
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn search_store_catalog(
    state: State<'_, AppState>,
    query: Option<String>,
    source_id: Option<String>,
    genre: Option<String>,
    sort: Option<String>,
    limit: Option<usize>,
    offset: Option<usize>,
    min_size_bytes: Option<u64>,
    max_size_bytes: Option<u64>,
    controller_only: Option<bool>,
    trust_filter: Option<String>,
    instant_play_only: Option<bool>,
) -> Result<StoreSearchPageView, String> {
    let q = query.as_deref().unwrap_or("").trim();
    let src_filter = source_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let genre_filter = genre.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let sort_key = sort
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("recent");
    let page_limit = limit.unwrap_or(48).clamp(1, 200);
    let page_offset = offset.unwrap_or(0);
    let ctrl_only = controller_only.unwrap_or(false);
    let instant_only = instant_play_only.unwrap_or(false);
    let trust_mode = trust_filter
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"));

    if let (Some(min_b), Some(max_b)) = (min_size_bytes, max_size_bytes)
        && min_b > max_b
    {
        return Ok(StoreSearchPageView {
            total_count: 0,
            items: Vec::new(),
        });
    }

    let make_ext_filter = |ext_src: Option<&str>, lim: usize, off: usize| StoreSearchFilter {
        query: (!q.is_empty()).then(|| q.to_string()),
        source_id: ext_src.map(str::to_string),
        genre: genre_filter.map(str::to_string),
        sort: sort_key.to_string(),
        min_size_bytes,
        max_size_bytes,
        controller_only: ctrl_only,
        instant_play_only: instant_only,
        limit: lim,
        offset: off,
    };

    let installed = state
        .store
        .list_installed_games()
        .map_err(|e| e.to_string())?;
    let installed_keys: HashSet<(String, String)> = installed
        .iter()
        .map(|g| (g.source_id.clone(), g.game_id.clone()))
        .collect();
    let installed_norm_titles: HashSet<String> = installed
        .iter()
        .map(|g| normalize_game_title(&g.title))
        .filter(|t| !t.is_empty())
        .collect();

    if let Some(sid) = src_filter {
        if sid.starts_with("ext-") {
            if trust_mode.is_some_and(|m| m.eq_ignore_ascii_case("verified")) {
                return Ok(StoreSearchPageView {
                    total_count: 0,
                    items: Vec::new(),
                });
            }
            let (ext_items, total_count) = state
                .store
                .search_store_groups_filtered(&make_ext_filter(Some(sid), page_limit, page_offset))
                .map_err(|e| e.to_string())?;
            let items = ext_items
                .into_iter()
                .map(|g| external_group_to_view(g, &installed_norm_titles))
                .collect();
            return Ok(StoreSearchPageView { total_count, items });
        }

        if trust_mode.is_some_and(|m| m.eq_ignore_ascii_case("external")) {
            return Ok(StoreSearchPageView {
                total_count: 0,
                items: Vec::new(),
            });
        }
        let (raw_peerdeck_groups, _) = build_peerdeck_store_groups_with_sources(
            &state,
            q,
            Some(sid),
            genre_filter,
            sort_key,
            &installed_keys,
            &installed_norm_titles,
        )?;
        let peerdeck_groups = filter_peerdeck_store_groups(
            &state.store,
            raw_peerdeck_groups,
            min_size_bytes,
            max_size_bytes,
            ctrl_only,
            trust_mode,
            instant_only,
        );
        let total_count = peerdeck_groups.len();
        let items = peerdeck_groups
            .into_iter()
            .skip(page_offset)
            .take(page_limit)
            .collect();
        return Ok(StoreSearchPageView { total_count, items });
    }

    if trust_mode.is_some_and(|m| m.eq_ignore_ascii_case("external")) {
        let (ext_items, total_count) = state
            .store
            .search_store_groups_filtered(&make_ext_filter(None, page_limit, page_offset))
            .map_err(|e| e.to_string())?;
        let items = ext_items
            .into_iter()
            .map(|g| external_group_to_view(g, &installed_norm_titles))
            .collect();
        return Ok(StoreSearchPageView { total_count, items });
    }

    let (raw_peerdeck_groups, mut peerdeck_source_sets) = build_peerdeck_store_groups_with_sources(
        &state,
        q,
        None,
        genre_filter,
        sort_key,
        &installed_keys,
        &installed_norm_titles,
    )?;
    let mut peerdeck_groups = filter_peerdeck_store_groups(
        &state.store,
        raw_peerdeck_groups,
        min_size_bytes,
        max_size_bytes,
        ctrl_only,
        trust_mode,
        instant_only,
    );

    if trust_mode.is_some_and(|m| m.eq_ignore_ascii_case("verified")) {
        let total_count = peerdeck_groups.len();
        let items = peerdeck_groups
            .into_iter()
            .skip(page_offset)
            .take(page_limit)
            .collect();
        return Ok(StoreSearchPageView { total_count, items });
    }

    if peerdeck_groups.is_empty() {
        let (ext_items, total_count) = state
            .store
            .search_store_groups_filtered(&make_ext_filter(None, page_limit, page_offset))
            .map_err(|e| e.to_string())?;
        let items = ext_items
            .into_iter()
            .map(|g| external_group_to_view(g, &installed_norm_titles))
            .collect();
        return Ok(StoreSearchPageView { total_count, items });
    }

    let (peerdeck_titles, overlap_count) = merge_external_options_into_peerdeck_groups(
        &state.store,
        &mut peerdeck_groups,
        &mut peerdeck_source_sets,
        genre_filter,
        min_size_bytes,
        max_size_bytes,
        instant_only,
    );
    sort_store_game_groups(&mut peerdeck_groups, sort_key);

    let pd_len = peerdeck_groups.len();
    let mut items = Vec::with_capacity(page_limit);
    if page_offset < pd_len {
        let take_pd = page_limit.min(pd_len - page_offset);
        items.extend(
            peerdeck_groups
                .into_iter()
                .skip(page_offset)
                .take(take_pd),
        );
    }

    let remaining = page_limit.saturating_sub(items.len());
    let ext_skip_target = page_offset.saturating_sub(pd_len);

    let ext_total = if remaining == 0 {
        state
            .store
            .search_store_groups_filtered(&make_ext_filter(None, 1, 0))
            .map_err(|e| e.to_string())?
            .1
    } else if overlap_count == 0 {
        let (ext_items, ext_total) = state
            .store
            .search_store_groups_filtered(&make_ext_filter(None, remaining, ext_skip_target))
            .map_err(|e| e.to_string())?;
        for ext_group in ext_items {
            items.push(external_group_to_view(ext_group, &installed_norm_titles));
        }
        ext_total
    } else {
        let mut raw_cursor = 0usize;
        let mut non_overlap_skipped = 0usize;
        let chunk_size = 200usize;
        loop {
            let (ext_items, known_total) = state
                .store
                .search_store_groups_filtered(&make_ext_filter(None, chunk_size, raw_cursor))
                .map_err(|e| e.to_string())?;
            let fetched_len = ext_items.len();
            if fetched_len == 0 {
                break known_total;
            }
            for ext_group in ext_items {
                if peerdeck_titles.contains(&ext_group.normalized_title) {
                    continue;
                }
                if non_overlap_skipped < ext_skip_target {
                    non_overlap_skipped += 1;
                    continue;
                }
                items.push(external_group_to_view(ext_group, &installed_norm_titles));
                if items.len() >= page_limit {
                    break;
                }
            }
            raw_cursor = raw_cursor.saturating_add(fetched_len);
            if items.len() >= page_limit || raw_cursor >= known_total {
                break known_total;
            }
        }
    };

    let effective_overlap = overlap_count.min(ext_total);
    let total_count = pd_len.saturating_add(ext_total.saturating_sub(effective_overlap));
    Ok(StoreSearchPageView { total_count, items })
}

fn external_group_to_view(
    group: opendepot_store::StoreGroupSummary,
    installed_norm_titles: &HashSet<String>,
) -> StoreGameGroupView {
    let installed = installed_norm_titles.contains(&group.normalized_title);
    let source_count = if group.option_count > 0 {
        group.source_count.max(1)
    } else {
        0
    };
    StoreGameGroupView {
        normalized_title: group.normalized_title,
        title: group.title,
        cover_url: group.cover_url,
        hero_url: group.hero_url,
        summary: group.summary,
        genres: group.genres,
        steam_app_id: group.steam_app_id,
        installed,
        best_trust_status: "external".to_string(),
        option_count: group.option_count,
        source_count,
        best_size_bytes: group.best_size_bytes,
        latest_upload_date: group.latest_upload_date,
        primary_source_id: group.primary_source_id,
        primary_game_id: None,
        primary_download_key: Some(group.primary_download_key),
        primary_source_name: group.primary_source_name,
        has_instant_play: group.has_instant_play,
    }
}

#[tauri::command]
pub async fn get_store_game_options(
    state: State<'_, AppState>,
    normalized_title: String,
) -> Result<Vec<DownloadOptionView>, String> {
    let target_norm = normalize_game_title(&normalized_title);
    if target_norm.is_empty() {
        return Ok(Vec::new());
    }

    let mut options = Vec::new();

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

    let catalog_entries = state
        .store
        .search_catalog("", None, None)
        .map_err(|e| e.to_string())?;
    let mut rev_cache = HashMap::new();

    for stored_entry in catalog_entries {
        if normalize_game_title(&stored_entry.entry.title) != target_norm {
            continue;
        }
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
        let view = catalog_entry_to_view(
            &state,
            &stored_source.document,
            &stored_entry.entry,
            manifest.as_ref(),
            revocations,
            &installed_keys,
        );
        options.push(DownloadOptionView {
            option_id: format!("pd:{}:{}:{}", view.source_id, view.game_id, view.version),
            source_id: view.source_id,
            source_name: view.source_name,
            game_id: Some(view.game_id),
            download_key: None,
            uri_index: 0,
            raw_title: format!("{} ({})", view.title, view.version),
            trust_status: trust_status_to_string(view.trust_status),
            protocol: "peerdeck_swarm".to_string(),
            uri: None,
            file_size_text: format_human_bytes(view.total_size_bytes),
            file_size_bytes: view.total_size_bytes,
            upload_date: manifest
                .as_ref()
                .map(|m| m.payload.release_date.to_rfc3339()),
        });
    }

    let ext_records = state
        .store
        .list_external_options_for_title(&target_norm)
        .map_err(|e| e.to_string())?;
    for ext in ext_records {
        for (idx, uri) in ext.uris.iter().enumerate() {
            let protocol = if uri.starts_with("magnet:?") {
                "magnet"
            } else if uri.starts_with("https://") || uri.starts_with("http://") {
                "http"
            } else {
                continue;
            };
            options.push(DownloadOptionView {
                option_id: format!("ext:{}:{idx}", ext.download_key),
                source_id: ext.source_id.clone(),
                source_name: ext.source_name.clone(),
                game_id: None,
                download_key: Some(ext.download_key.clone()),
                uri_index: idx,
                raw_title: ext.raw_title.clone(),
                trust_status: "external".to_string(),
                protocol: protocol.to_string(),
                uri: Some(uri.clone()),
                file_size_text: if ext.file_size_text.is_empty() && ext.file_size_bytes > 0 {
                    format_human_bytes(ext.file_size_bytes)
                } else {
                    ext.file_size_text.clone()
                },
                file_size_bytes: ext.file_size_bytes,
                upload_date: ext.upload_date.clone(),
            });
        }
    }

    Ok(options)
}

pub fn validate_mirror_download_uri(raw_uri: &str) -> Result<String, String> {
    let clean_uri = raw_uri.trim();
    if clean_uri.is_empty() {
        return Err("mirror download URI cannot be empty".to_string());
    }
    if clean_uri.len() > 8192 || clean_uri.chars().any(|c| c.is_control()) {
        return Err("mirror download URI is invalid or too long".to_string());
    }

    if let Some(rest) = clean_uri.strip_prefix("magnet:?") {
        if rest.trim().is_empty() {
            return Err("magnet URI is missing query parameters".to_string());
        }
        return Ok(clean_uri.to_string());
    }

    if clean_uri.starts_with("https://") || clean_uri.starts_with("http://") {
        validate_artwork_url(clean_uri)?;
        return Ok(clean_uri.to_string());
    }

    if let Some(raw_node) = clean_uri.strip_prefix("iroh:") {
        let node_id = IrohNode::parse_node_id(raw_node)
            .map_err(|e| format!("invalid iroh mirror URI: {e}"))?;
        return Ok(format!("iroh:{node_id}"));
    }

    Err(
        "unsupported mirror URI: expected magnet:?, https://, http://, or iroh:"
            .to_string(),
    )
}

fn extract_magnet_btih(uri: &str) -> Option<String> {
    let query = uri.trim().strip_prefix("magnet:?")?;
    for part in query.split('&') {
        if let Some((key, value)) = part.split_once('=')
            && key.eq_ignore_ascii_case("xt")
        {
            let trimmed = value.trim();
            if trimmed.len() > 9 && trimmed[..9].eq_ignore_ascii_case("urn:btih:") {
                let hash = trimmed[9..].trim().to_ascii_lowercase();
                if !hash.is_empty() {
                    return Some(hash);
                }
            }
        }
    }
    None
}

fn mirror_trust_rank(trust_status: &str) -> u8 {
    if trust_status.eq_ignore_ascii_case("verified") {
        0
    } else if trust_status.eq_ignore_ascii_case("external") {
        2
    } else if trust_status.eq_ignore_ascii_case("revoked") {
        4
    } else {
        1
    }
}

fn mirror_protocol_rank(protocol: &str) -> u8 {
    if protocol.eq_ignore_ascii_case("peerdeck_swarm") {
        0
    } else if protocol.eq_ignore_ascii_case("magnet") {
        1
    } else if protocol.eq_ignore_ascii_case("http") {
        2
    } else {
        3
    }
}

fn mirror_delivery_rank(opt: &StoreReleaseOptionView) -> u8 {
    if opt.protocol.eq_ignore_ascii_case("peerdeck_swarm") {
        return 0;
    }
    let haystack = format!("{} {}", opt.source_name, opt.raw_title);
    if is_instant_play_release_title(&haystack) {
        return 0;
    }
    let lower = haystack.to_ascii_lowercase();
    if lower.contains("repack")
        || lower.contains("fitgirl")
        || lower.contains("dodi")
        || lower.contains("xatab")
        || lower.contains("elamigos")
        || lower.contains("installer")
        || lower
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|tok| matches!(tok, "setup" | "iso"))
    {
        return 2;
    }
    1
}

pub fn filter_and_rank_alternative_mirrors(
    options: Vec<StoreReleaseOptionView>,
    current_uri: Option<&str>,
    current_infohash: Option<&str>,
    max_results: usize,
) -> Vec<StoreReleaseOptionView> {
    let current_uri_trimmed = current_uri.map(str::trim).filter(|s| !s.is_empty());
    let current_iroh_norm = current_uri_trimmed
        .and_then(|u| u.strip_prefix("iroh:"))
        .map(|id| id.trim().to_ascii_lowercase());
    let current_btih = current_infohash
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| !h.is_empty() && !h.starts_with("http:") && !h.starts_with("iroh:"))
        .or_else(|| current_uri_trimmed.and_then(extract_magnet_btih));

    let mut candidates: Vec<(StoreReleaseOptionView, String, Option<String>)> = Vec::new();
    for mut opt in options {
        if opt.trust_status.eq_ignore_ascii_case("revoked") {
            continue;
        }
        let Some(raw_uri) = opt.uri.as_deref() else {
            continue;
        };
        let Ok(validated_uri) = validate_mirror_download_uri(raw_uri) else {
            continue;
        };
        if let Some(cur) = current_uri_trimmed
            && validated_uri == cur
        {
            continue;
        }
        if let Some(ref cur_iroh) = current_iroh_norm
            && let Some(cand_iroh) = validated_uri.strip_prefix("iroh:")
            && cand_iroh.trim().eq_ignore_ascii_case(cur_iroh)
        {
            continue;
        }
        let cand_btih = extract_magnet_btih(&validated_uri);
        if let (Some(cur_h), Some(cand_h)) = (current_btih.as_deref(), cand_btih.as_deref())
            && cur_h == cand_h
        {
            continue;
        }
        opt.uri = Some(validated_uri.clone());
        candidates.push((opt, validated_uri, cand_btih));
    }

    candidates.sort_by(|(a, _, _), (b, _, _)| {
        mirror_trust_rank(&a.trust_status)
            .cmp(&mirror_trust_rank(&b.trust_status))
            .then_with(|| mirror_delivery_rank(a).cmp(&mirror_delivery_rank(b)))
            .then_with(|| mirror_protocol_rank(&a.protocol).cmp(&mirror_protocol_rank(&b.protocol)))
            .then_with(|| b.upload_date.cmp(&a.upload_date))
            .then_with(|| b.file_size_bytes.cmp(&a.file_size_bytes))
            .then_with(|| a.source_name.to_lowercase().cmp(&b.source_name.to_lowercase()))
            .then_with(|| a.option_id.cmp(&b.option_id))
    });

    let mut seen_uris: HashSet<String> = HashSet::new();
    let mut seen_btih: HashSet<String> = HashSet::new();
    let mut result = Vec::with_capacity(max_results.min(candidates.len()));

    for (opt, uri_key, btih) in candidates {
        if let Some(ref hash) = btih
            && !seen_btih.insert(hash.clone())
        {
            continue;
        }
        if !seen_uris.insert(uri_key) {
            continue;
        }
        result.push(opt);
        if result.len() >= max_results {
            break;
        }
    }

    result
}

fn collect_store_game_options_for_mirrors(
    store: &Store,
    normalized_title: &str,
) -> Result<Vec<StoreReleaseOptionView>, String> {
    let target_norm = normalize_game_title(normalized_title);
    if target_norm.is_empty() {
        return Ok(Vec::new());
    }

    let now = Utc::now();
    let mut options = Vec::new();
    let sources = store.list_sources().map_err(|e| e.to_string())?;
    let source_map: HashMap<String, _> = sources
        .into_iter()
        .map(|s| (s.source_id.clone(), s))
        .collect();
    let catalog_entries = store
        .search_catalog("", None, None)
        .map_err(|e| e.to_string())?;
    let mut rev_cache = HashMap::new();

    for stored_entry in catalog_entries {
        if normalize_game_title(&stored_entry.entry.title) != target_norm {
            continue;
        }
        let Some(stored_source) = source_map.get(&stored_entry.source_id) else {
            continue;
        };
        if !rev_cache.contains_key(&stored_entry.source_id) {
            let rev = store
                .get_revocations(&stored_entry.source_id)
                .map_err(|e| e.to_string())?;
            rev_cache.insert(stored_entry.source_id.clone(), rev);
        }
        let revocations = rev_cache
            .get(&stored_entry.source_id)
            .and_then(|opt| opt.as_ref());
        let manifest = store
            .get_manifest(
                &stored_entry.source_id,
                &stored_entry.entry.game_id,
                &stored_entry.entry.version,
                &stored_entry.entry.platform,
            )
            .map_err(|e| e.to_string())?;

        let trust_status = if let Some(doc) = manifest.as_ref() {
            evaluate_manifest(&stored_source.document, doc, revocations, now).status
        } else {
            let rev_reason = find_revocation_reason(
                revocations,
                &stored_entry.entry.game_id,
                &stored_entry.entry.version,
                &stored_entry.entry.platform,
            );
            if rev_reason.is_some() || stored_entry.entry.trust_summary.revoked {
                TrustStatus::Revoked
            } else if stored_source.document.payload.expires_at <= now {
                TrustStatus::Expired
            } else if stored_entry.entry.trust_summary.quorum_met {
                TrustStatus::Verified
            } else {
                TrustStatus::InsufficientQuorum
            }
        };

        if trust_status == TrustStatus::Revoked {
            continue;
        }

        let mirror_uri = manifest
            .as_ref()
            .and_then(|m| m.payload.distribution.iroh_node_id.as_deref())
            .or(stored_source.document.payload.transports.iroh_node_id.as_deref())
            .and_then(|raw| IrohNode::parse_node_id(raw).ok())
            .map(|id| format!("iroh:{id}"))
            .or_else(|| {
                manifest
                    .as_ref()
                    .and_then(|m| m.payload.distribution.magnet_uri.clone())
                    .filter(|u| validate_mirror_download_uri(u).is_ok())
            })
            .or_else(|| {
                manifest
                    .as_ref()
                    .and_then(|m| m.payload.distribution.infohash_v1.as_deref())
                    .filter(|h| is_valid_btih_infohash(h))
                    .map(|h| format!("magnet:?xt=urn:btih:{}", h.trim()))
            });

        let Some(uri) = mirror_uri else {
            continue;
        };

        let protocol = if uri.starts_with("iroh:") {
            "peerdeck_swarm"
        } else if uri.starts_with("magnet:?") {
            "magnet"
        } else {
            "http"
        };

        options.push(StoreReleaseOptionView {
            option_id: format!(
                "pd:{}:{}:{}",
                stored_entry.source_id, stored_entry.entry.game_id, stored_entry.entry.version
            ),
            source_id: stored_entry.source_id,
            source_name: stored_source.name.clone(),
            game_id: Some(stored_entry.entry.game_id),
            download_key: None,
            uri_index: 0,
            raw_title: format!(
                "{} ({})",
                stored_entry.entry.title, stored_entry.entry.version
            ),
            trust_status: trust_status_to_string(trust_status),
            protocol: protocol.to_string(),
            uri: Some(uri),
            file_size_text: format_human_bytes(stored_entry.entry.total_size_bytes),
            file_size_bytes: stored_entry.entry.total_size_bytes,
            upload_date: manifest
                .as_ref()
                .map(|m| m.payload.release_date.to_rfc3339()),
        });
    }

    let ext_records = store
        .list_external_options_for_title(&target_norm)
        .map_err(|e| e.to_string())?;
    for ext in ext_records {
        for (idx, uri) in ext.uris.iter().enumerate() {
            let protocol = if uri.starts_with("magnet:?") {
                "magnet"
            } else if uri.starts_with("https://") || uri.starts_with("http://") {
                "http"
            } else if uri.starts_with("iroh:") {
                "peerdeck_swarm"
            } else {
                continue;
            };
            options.push(StoreReleaseOptionView {
                option_id: format!("ext:{}:{idx}", ext.download_key),
                source_id: ext.source_id.clone(),
                source_name: ext.source_name.clone(),
                game_id: None,
                download_key: Some(ext.download_key.clone()),
                uri_index: idx,
                raw_title: ext.raw_title.clone(),
                trust_status: "external".to_string(),
                protocol: protocol.to_string(),
                uri: Some(uri.clone()),
                file_size_text: if ext.file_size_text.is_empty() && ext.file_size_bytes > 0 {
                    format_human_bytes(ext.file_size_bytes)
                } else {
                    ext.file_size_text.clone()
                },
                file_size_bytes: ext.file_size_bytes,
                upload_date: ext.upload_date.clone(),
            });
        }
    }

    Ok(options)
}

fn extract_current_uri_and_infohash(
    store: &Store,
    record: &DownloadRecord,
    ext_download_key: Option<&str>,
) -> (Option<String>, Option<String>) {
    if let Some(http_url) = record.infohash.strip_prefix("http:") {
        return (Some(http_url.to_string()), None);
    }
    if record.infohash.starts_with("iroh:") {
        return (Some(record.infohash.clone()), None);
    }
    let infohash = if record.infohash.trim().is_empty() {
        None
    } else {
        Some(record.infohash.trim().to_ascii_lowercase())
    };
    let uri = recover_magnet_uri_for_download(store, record, ext_download_key);
    (uri, infohash)
}

#[tauri::command]
pub async fn get_alternative_mirrors(
    state: State<'_, AppState>,
    download_id: String,
) -> Result<Vec<StoreReleaseOptionView>, String> {
    let found = {
        let guard = state.downloads.read().await;
        guard
            .get(&download_id)
            .map(|d| (d.record.clone(), d.external_download_key.clone()))
    };
    let (record, ext_key) = match found {
        Some(pair) => pair,
        None => {
            let stored = state
                .store
                .list_downloads()
                .map_err(|e| e.to_string())?
                .into_iter()
                .find(|d| d.download_id == download_id)
                .ok_or_else(|| format!("download not found: {download_id}"))?;
            (stored, None)
        }
    };

    let normalized_title = normalize_game_title(&record.title);
    if normalized_title.is_empty() {
        return Ok(Vec::new());
    }

    let (current_uri, current_infohash) =
        extract_current_uri_and_infohash(&state.store, &record, ext_key.as_deref());
    let options = collect_store_game_options_for_mirrors(&state.store, &normalized_title)?;

    Ok(filter_and_rank_alternative_mirrors(
        options,
        current_uri.as_deref(),
        current_infohash.as_deref(),
        MAX_ALTERNATIVE_MIRRORS,
    ))
}

#[tauri::command]
pub async fn switch_download_mirror(
    app: AppHandle,
    state: State<'_, AppState>,
    download_id: String,
    new_uri: String,
    new_source_id: Option<String>,
    new_source_name: Option<String>,
) -> Result<DownloadView, String> {
    let validated_uri = validate_mirror_download_uri(&new_uri)?;

    let (old_record, old_target_folder_id, old_ext_key) = {
        let guard = state.downloads.read().await;
        guard
            .get(&download_id)
            .map(|d| {
                (
                    d.record.clone(),
                    d.target_folder_id.clone(),
                    d.external_download_key.clone(),
                )
            })
            .ok_or_else(|| format!("download not found: {download_id}"))?
    };
    let old_priority = state.get_download_priority(&download_id);

    let target_dir = if old_record.install_path.trim().is_empty() {
        let default_install_dir = state.settings.read().await.install_dir.clone();
        resolve_target_install_root(&state, &default_install_dir, old_target_folder_id.as_deref())
            .join(&old_record.game_id)
    } else {
        expand_tilde_path(&old_record.install_path)
    };

    let effective_source_id = match new_source_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => {
            validate_safe_id_segment(raw)?;
            raw.to_string()
        }
        None => old_record.source_id.clone(),
    };
    let source_label = new_source_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(effective_source_id.as_str())
        .to_string();

    let norm_title = normalize_game_title(&old_record.title);
    let matched_ext = if !norm_title.is_empty() {
        state
            .store
            .list_external_options_for_title(&norm_title)
            .ok()
            .and_then(|list| {
                list.iter()
                    .find(|e| {
                        e.source_id == effective_source_id
                            && e.uris.iter().any(|u| u.trim() == validated_uri)
                    })
                    .or_else(|| {
                        list.iter()
                            .find(|e| e.uris.iter().any(|u| u.trim() == validated_uri))
                    })
                    .cloned()
            })
    } else {
        None
    };

    let pending_update = state.take_pending_game_update(&download_id);
    state.remove_download_priority(&download_id);
    {
        let mut guard = state.downloads.write().await;
        guard.remove(&download_id);
    }

    let delete_partial = pending_update.is_none()
        && old_record.state != "seeding"
        && old_record.state != "completed";
    if old_record.infohash.starts_with("iroh:") || old_record.infohash.starts_with("http:") {
        let mut cancels = state.iroh_cancels.write().await;
        if let Some(flag) = cancels.remove(&download_id) {
            flag.store(true, Ordering::SeqCst);
        }
        if delete_partial {
            let _ = uninstall_game_dir(&target_dir);
        }
    } else if let Some(engine) = state.engine.lock().await.clone() {
        let _ = engine.pause(&old_record.infohash).await;
        let _ = engine.remove(&old_record.infohash, delete_partial).await;
    }

    state
        .store
        .remove_download(&download_id)
        .map_err(|e| e.to_string())?;

    let mut new_download_id = format!(
        "dl-mir-{}-{}",
        old_record.game_id,
        Utc::now().timestamp_millis()
    );
    if new_download_id == download_id {
        new_download_id.push_str("-2");
    }

    if let Err(err) = tokio::fs::create_dir_all(&target_dir).await {
        let msg = format!("failed to prepare mirror download directory: {err}");
        if let Some(pending) = pending_update {
            state.restore_mods_and_emit_failed(&app, &pending, &msg).await;
        }
        let all_views = state.build_download_views().await;
        emit_if_window_exists(&app, "downloads-updated", all_views);
        return Err(msg);
    }

    let expected_total_bytes = matched_ext
        .as_ref()
        .map(|e| e.file_size_bytes)
        .filter(|&b| b > 0)
        .unwrap_or(old_record.total_bytes);
    let new_ext_key = matched_ext
        .as_ref()
        .map(|e| e.download_key.clone())
        .or(old_ext_key);

    let start_result: Result<DownloadView, String> = if validated_uri.starts_with("magnet:?") {
        match state.ensure_engine().await {
            Ok(engine) => {
                let smart_filter = state.settings.read().await.smart_repack_filter;
                let selected_files = if smart_filter {
                    let languages = resolve_repack_languages(&state, None).await;
                    let lang_refs: Vec<&str> = languages.iter().map(String::as_str).collect();
                    match engine
                        .inspect_magnet_files(&validated_uri, &lang_refs, Duration::from_secs(5))
                        .await
                    {
                        Ok(files) if files.iter().any(|f| f.is_optional_repack) => {
                            let chosen = select_smart_repack_indices(&files, &lang_refs);
                            if chosen.is_empty() {
                                None
                            } else {
                                Some(chosen)
                            }
                        }
                        _ => None,
                    }
                } else {
                    None
                };

                match engine
                    .add_magnet_with_files(
                        &validated_uri,
                        target_dir.clone(),
                        Vec::new(),
                        selected_files,
                    )
                    .await
                {
                    Ok(progress) => {
                        let total_bytes = if progress.total_bytes > 0 {
                            progress.total_bytes
                        } else {
                            expected_total_bytes
                        };
                        let record = DownloadRecord {
                            download_id: new_download_id.clone(),
                            source_id: effective_source_id.clone(),
                            game_id: old_record.game_id.clone(),
                            title: old_record.title.clone(),
                            version: old_record.version.clone(),
                            platform: old_record.platform.clone(),
                            infohash: progress.infohash,
                            state: "downloading".to_string(),
                            progress_percent: progress.progress_percent,
                            downloaded_bytes: progress.downloaded_bytes,
                            total_bytes,
                            install_path: target_dir.to_string_lossy().to_string(),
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
                            connection_type: Some("internet_direct".to_string()),
                            target_folder_id: old_target_folder_id,
                            external_download_key: new_ext_key,
                            finalizing: false,
                        };
                        let view = tracked.to_view_with_priority(old_priority);
                        {
                            let mut guard = state.downloads.write().await;
                            guard.insert(new_download_id.clone(), tracked);
                        }
                        Ok(view)
                    }
                    Err(e) => Err(format!("failed to start mirror magnet download: {e}")),
                }
            }
            Err(e) => Err(e),
        }
    } else if validated_uri.starts_with("https://") || validated_uri.starts_with("http://") {
        let record = DownloadRecord {
            download_id: new_download_id.clone(),
            source_id: effective_source_id.clone(),
            game_id: old_record.game_id.clone(),
            title: old_record.title.clone(),
            version: old_record.version.clone(),
            platform: old_record.platform.clone(),
            infohash: format!("http:{validated_uri}"),
            state: "downloading".to_string(),
            progress_percent: 0.0,
            downloaded_bytes: 0,
            total_bytes: expected_total_bytes,
            install_path: target_dir.to_string_lossy().to_string(),
            error_message: None,
            updated_at: Utc::now(),
        };
        state
            .store
            .upsert_download(&record)
            .map_err(|e| e.to_string())?;
        let tracked = TrackedDownload {
            record: record.clone(),
            download_speed_bps: 0,
            upload_speed_bps: 0,
            peers: 1,
            connection_type: Some("http_seed".to_string()),
            target_folder_id: old_target_folder_id,
            external_download_key: new_ext_key,
            finalizing: false,
        };
        let view = tracked.to_view_with_priority(old_priority);
        {
            let mut guard = state.downloads.write().await;
            guard.insert(new_download_id.clone(), tracked);
        }
        spawn_http_external_download(app.clone(), validated_uri, record, matched_ext).await;
        Ok(view)
    } else if let Some(raw_node_id) = validated_uri.strip_prefix("iroh:") {
        let node_id = raw_node_id.to_string();
        match state.ensure_iroh_node().await {
            Ok(iroh_node) => {
                let manifest = state
                    .store
                    .get_manifest(
                        &effective_source_id,
                        &old_record.game_id,
                        &old_record.version,
                        &old_record.platform,
                    )
                    .ok()
                    .flatten()
                    .unwrap_or_else(|| ManifestDocument {
                        payload: ManifestPayload {
                            schema_version: SCHEMA_VERSION,
                            source_id: effective_source_id.clone(),
                            game_id: old_record.game_id.clone(),
                            title: old_record.title.clone(),
                            version: old_record.version.clone(),
                            platform: old_record.platform.clone(),
                            release_date: Utc::now(),
                            metadata: GameMetadata {
                                summary: String::new(),
                                genres: Vec::new(),
                                license: "External".to_string(),
                                external_ids: ExternalIds {
                                    igdb: None,
                                    steam: None,
                                },
                                cover_url: None,
                                hero_url: None,
                                logo_url: None,
                            },
                            distribution: DistributionInfo {
                                protocol: "iroh".to_string(),
                                infohash_v1: None,
                                infohash_v2: None,
                                torrent_url: None,
                                magnet_uri: None,
                                iroh_node_id: Some(node_id.clone()),
                                web_seeds: Vec::new(),
                                total_size_bytes: expected_total_bytes,
                                critical_files: Vec::new(),
                                files_manifest: Vec::new(),
                            },
                            launch: LaunchConfig {
                                executable: "game.exe".to_string(),
                                args: Vec::new(),
                                working_dir: ".".to_string(),
                                env: BTreeMap::new(),
                                prerequisites: Vec::new(),
                                linux_compat: None,
                                save_paths: Vec::new(),
                            },
                            mods: Vec::new(),
                        },
                        attestations: Vec::new(),
                    });
                let revocations = state
                    .store
                    .get_revocations(&effective_source_id)
                    .ok()
                    .flatten();
                let mirrors = state
                    .store
                    .get_source(&effective_source_id)
                    .ok()
                    .flatten()
                    .map(|s| s.document.payload.transports.https_mirrors)
                    .unwrap_or_default();
                let record = DownloadRecord {
                    download_id: new_download_id.clone(),
                    source_id: effective_source_id.clone(),
                    game_id: old_record.game_id.clone(),
                    title: old_record.title.clone(),
                    version: old_record.version.clone(),
                    platform: old_record.platform.clone(),
                    infohash: format!("iroh:{node_id}"),
                    state: "downloading".to_string(),
                    progress_percent: 0.0,
                    downloaded_bytes: 0,
                    total_bytes: manifest.payload.distribution.total_size_bytes,
                    install_path: target_dir.to_string_lossy().to_string(),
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
                    peers: 1,
                    connection_type: initial_conn,
                    target_folder_id: old_target_folder_id,
                    external_download_key: new_ext_key,
                    finalizing: false,
                };
                let view = tracked.to_view_with_priority(old_priority);
                {
                    let mut guard = state.downloads.write().await;
                    guard.insert(new_download_id.clone(), tracked);
                }
                let is_update = pending_update.is_some();
                spawn_iroh_download(
                    app.clone(),
                    iroh_node,
                    vec![node_id],
                    record,
                    manifest,
                    revocations,
                    mirrors,
                    is_update,
                )
                .await;
                Ok(view)
            }
            Err(e) => Err(e),
        }
    } else {
        Err("unsupported mirror download URI scheme".to_string())
    };

    match start_result {
        Ok(view) => {
            state.set_download_priority_value(&new_download_id, old_priority);
            if let Some(pending) = pending_update {
                state.insert_pending_game_update(new_download_id.clone(), pending);
            }
            info!(
                old_download_id = %download_id,
                new_download_id = %new_download_id,
                mirror_source = %source_label,
                priority = old_priority,
                "switched download to alternative mirror"
            );
            let all_views = state.build_download_views().await;
            emit_if_window_exists(&app, "downloads-updated", all_views);
            Ok(view)
        }
        Err(err) => {
            if let Some(pending) = pending_update {
                state.restore_mods_and_emit_failed(&app, &pending, &err).await;
            }
            let all_views = state.build_download_views().await;
            emit_if_window_exists(&app, "downloads-updated", all_views);
            Err(err)
        }
    }
}

const DEFAULT_FEATURED_HIGHLIGHTS_LIMIT: u32 = 6;
const MIN_FEATURED_HIGHLIGHTS_LIMIT: u32 = 1;
const MAX_FEATURED_HIGHLIGHTS_LIMIT: u32 = 12;

#[derive(Debug, Clone)]
struct FeaturedHighlightCandidate {
    group: StoreGameGroupView,
    distinct_source_count: usize,
    swarm_peer_count: usize,
}

fn has_non_empty_text(value: Option<&str>) -> bool {
    value.is_some_and(|v| !v.trim().is_empty())
}

fn featured_recency_score(latest_upload_date: Option<&str>, now: DateTime<Utc>) -> u64 {
    let Some(raw) = latest_upload_date else {
        return 0;
    };
    let Some(dt) = parse_upload_or_release_date(raw) else {
        return 0;
    };
    let age_days = now.signed_duration_since(dt).num_days().max(0) as u64;
    if age_days <= 7 {
        150u64.saturating_sub(age_days * 3)
    } else if age_days <= 30 {
        120u64.saturating_sub((age_days - 8) * 2)
    } else if age_days <= 90 {
        75u64.saturating_sub((age_days - 31) / 2)
    } else if age_days <= 365 {
        45u64.saturating_sub((age_days - 91) / 9)
    } else {
        10
    }
}

fn score_featured_highlight(candidate: &FeaturedHighlightCandidate, now: DateTime<Utc>) -> u64 {
    let mut score = 0u64;
    if has_non_empty_text(candidate.group.hero_url.as_deref()) {
        score = score.saturating_add(400);
    }
    if has_non_empty_text(candidate.group.cover_url.as_deref()) {
        score = score.saturating_add(200);
    }
    if has_non_empty_text(candidate.group.summary.as_deref()) {
        score = score.saturating_add(25);
    }
    if candidate
        .group
        .best_trust_status
        .eq_ignore_ascii_case("verified")
    {
        score = score.saturating_add(220);
    }
    score = score.saturating_add((candidate.swarm_peer_count.min(5) as u64) * 10);
    score = score.saturating_add((candidate.distinct_source_count.saturating_sub(1).min(6) as u64) * 45);
    score = score.saturating_add((candidate.group.option_count.saturating_sub(1).min(10) as u64) * 18);
    score = score.saturating_add(featured_recency_score(
        candidate.group.latest_upload_date.as_deref(),
        now,
    ));
    score
}

fn rank_featured_highlights(
    candidates: Vec<FeaturedHighlightCandidate>,
    limit: usize,
    now: DateTime<Utc>,
) -> Vec<StoreGameGroupView> {
    let mut scored: Vec<(u64, StoreGameGroupView)> = candidates
        .into_iter()
        .filter(|c| !c.group.best_trust_status.eq_ignore_ascii_case("revoked"))
        .map(|c| {
            let score = score_featured_highlight(&c, now);
            (score, c.group)
        })
        .collect();

    scored.sort_by(|(score_a, a), (score_b, b)| {
        score_b
            .cmp(score_a)
            .then_with(|| b.latest_upload_date.cmp(&a.latest_upload_date))
            .then_with(|| b.option_count.cmp(&a.option_count))
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
            .then_with(|| a.normalized_title.cmp(&b.normalized_title))
    });

    scored
        .into_iter()
        .take(limit)
        .map(|(_, group)| group)
        .collect()
}

fn build_store_featured_highlights_from_store<F>(
    store: &Store,
    limit: Option<u32>,
    now: DateTime<Utc>,
    resolve_artwork: F,
) -> Result<Vec<StoreGameGroupView>, String>
where
    F: Fn(Option<&str>, &[String]) -> Option<String>,
{
    let clamped_limit = limit
        .unwrap_or(DEFAULT_FEATURED_HIGHLIGHTS_LIMIT)
        .clamp(MIN_FEATURED_HIGHLIGHTS_LIMIT, MAX_FEATURED_HIGHLIGHTS_LIMIT)
        as usize;

    let installed = store.list_installed_games().map_err(|e| e.to_string())?;
    let installed_keys: HashSet<(String, String)> = installed
        .iter()
        .map(|g| (g.source_id.clone(), g.game_id.clone()))
        .collect();
    let installed_norm_titles: HashSet<String> = installed
        .iter()
        .map(|g| normalize_game_title(&g.title))
        .filter(|t| !t.is_empty())
        .collect();

    let entries = store
        .search_catalog("", None, None)
        .map_err(|e| e.to_string())?;
    let sources = store.list_sources().map_err(|e| e.to_string())?;
    let source_map: HashMap<String, _> = sources
        .into_iter()
        .map(|s| (s.source_id.clone(), s))
        .collect();

    let mut rev_cache = HashMap::new();
    let mut candidates: HashMap<String, FeaturedHighlightCandidate> = HashMap::new();
    let mut source_sets: HashMap<String, HashSet<String>> = HashMap::new();
    let mut revoked_titles: HashSet<String> = HashSet::new();
    let mut valid_peerdeck_titles: HashSet<String> = HashSet::new();

    for stored_entry in entries {
        let Some(stored_source) = source_map.get(&stored_entry.source_id) else {
            continue;
        };
        if !rev_cache.contains_key(&stored_entry.source_id) {
            let rev = store
                .get_revocations(&stored_entry.source_id)
                .map_err(|e| e.to_string())?;
            rev_cache.insert(stored_entry.source_id.clone(), rev);
        }
        let revocations = rev_cache
            .get(&stored_entry.source_id)
            .and_then(|opt| opt.as_ref());
        let manifest = store
            .get_manifest(
                &stored_entry.source_id,
                &stored_entry.entry.game_id,
                &stored_entry.entry.version,
                &stored_entry.entry.platform,
            )
            .map_err(|e| e.to_string())?;

        let trust_status = if let Some(doc) = manifest.as_ref() {
            evaluate_manifest(&stored_source.document, doc, revocations, now).status
        } else {
            let rev_reason = find_revocation_reason(
                revocations,
                &stored_entry.entry.game_id,
                &stored_entry.entry.version,
                &stored_entry.entry.platform,
            );
            if rev_reason.is_some() || stored_entry.entry.trust_summary.revoked {
                TrustStatus::Revoked
            } else if stored_source.document.payload.expires_at <= now {
                TrustStatus::Expired
            } else if stored_entry.entry.trust_summary.quorum_met {
                TrustStatus::Verified
            } else {
                TrustStatus::InsufficientQuorum
            }
        };

        let norm = normalize_game_title(&stored_entry.entry.title);
        if norm.is_empty() {
            continue;
        }
        if trust_status == TrustStatus::Revoked {
            revoked_titles.insert(norm);
            continue;
        }
        valid_peerdeck_titles.insert(norm.clone());

        let trust_str = trust_status_to_string(trust_status);
        let mirrors = &stored_source.document.payload.transports.https_mirrors;
        let raw_cover = manifest
            .as_ref()
            .and_then(|m| m.payload.metadata.cover_url.as_deref())
            .or(stored_entry.entry.cover_url.as_deref());
        let raw_hero = manifest
            .as_ref()
            .and_then(|m| m.payload.metadata.hero_url.as_deref())
            .or(stored_entry.entry.hero_url.as_deref());
        let cover_url = resolve_artwork(raw_cover, mirrors);
        let hero_url = resolve_artwork(raw_hero, mirrors);
        let upload_date = manifest
            .as_ref()
            .map(|m| m.payload.release_date.to_rfc3339())
            .or_else(|| {
                Some(
                    stored_source
                        .sync_state
                        .last_synced_at
                        .unwrap_or(stored_source.added_at)
                        .to_rfc3339(),
                )
            });
        let steam_app_id = manifest
            .as_ref()
            .and_then(|m| m.payload.metadata.external_ids.steam);
        let is_installed = installed_keys
            .contains(&(stored_entry.source_id.clone(), stored_entry.entry.game_id.clone()))
            || installed_norm_titles.contains(&norm);
        let swarm_peers = store
            .count_swarm_peers_for_game(
                &stored_entry.source_id,
                &stored_entry.entry.game_id,
                &stored_entry.entry.version,
            )
            .unwrap_or(0);

        source_sets
            .entry(norm.clone())
            .or_default()
            .insert(stored_entry.source_id.clone());

        match candidates.get_mut(&norm) {
            Some(existing) => {
                existing.group.option_count = existing.group.option_count.saturating_add(1);
                existing.group.installed = existing.group.installed || is_installed;
                existing.swarm_peer_count = existing.swarm_peer_count.saturating_add(swarm_peers);
                if !has_non_empty_text(existing.group.cover_url.as_deref())
                    && has_non_empty_text(cover_url.as_deref())
                {
                    existing.group.cover_url = cover_url;
                }
                if !has_non_empty_text(existing.group.hero_url.as_deref())
                    && has_non_empty_text(hero_url.as_deref())
                {
                    existing.group.hero_url = hero_url;
                }
                if !has_non_empty_text(existing.group.summary.as_deref())
                    && !stored_entry.entry.summary.trim().is_empty()
                {
                    existing.group.summary = Some(stored_entry.entry.summary.clone());
                }
                if existing.group.genres.is_empty() && !stored_entry.entry.genres.is_empty() {
                    existing.group.genres = stored_entry.entry.genres.clone();
                }
                if existing.group.steam_app_id.is_none() && steam_app_id.is_some() {
                    existing.group.steam_app_id = steam_app_id;
                }
                if upload_date > existing.group.latest_upload_date {
                    existing.group.latest_upload_date = upload_date;
                }
                if existing.group.best_trust_status != "verified" && trust_str == "verified" {
                    existing.group.best_trust_status = trust_str;
                    existing.group.primary_source_id = stored_entry.source_id.clone();
                    existing.group.primary_game_id = Some(stored_entry.entry.game_id.clone());
                    existing.group.primary_source_name = stored_source.name.clone();
                    existing.group.best_size_bytes = stored_entry.entry.total_size_bytes;
                }
            }
            None => {
                let summary = if stored_entry.entry.summary.trim().is_empty() {
                    None
                } else {
                    Some(stored_entry.entry.summary.clone())
                };
                candidates.insert(
                    norm.clone(),
                    FeaturedHighlightCandidate {
                        group: StoreGameGroupView {
                            normalized_title: norm,
                            title: stored_entry.entry.title.clone(),
                            cover_url,
                            hero_url,
                            summary,
                            genres: stored_entry.entry.genres.clone(),
                            steam_app_id,
                            installed: is_installed,
                            best_trust_status: trust_str,
                            option_count: 1,
                            source_count: 1,
                            best_size_bytes: stored_entry.entry.total_size_bytes,
                            latest_upload_date: upload_date,
                            primary_source_id: stored_entry.source_id.clone(),
                            primary_game_id: Some(stored_entry.entry.game_id.clone()),
                            primary_download_key: None,
                            primary_source_name: stored_source.name.clone(),
                            has_instant_play: true,
                        },
                        distinct_source_count: 1,
                        swarm_peer_count: swarm_peers,
                    },
                );
            }
        }
    }

    for (norm, candidate) in &mut candidates {
        if let Ok(Some(cached)) = store.get_cached_metadata(norm) {
            if !has_non_empty_text(candidate.group.cover_url.as_deref())
                && has_non_empty_text(cached.cover_url.as_deref())
            {
                candidate.group.cover_url = cached.cover_url;
            }
            if !has_non_empty_text(candidate.group.hero_url.as_deref())
                && has_non_empty_text(cached.hero_url.as_deref())
            {
                candidate.group.hero_url = cached.hero_url;
            }
            if !has_non_empty_text(candidate.group.summary.as_deref())
                && has_non_empty_text(cached.summary.as_deref())
            {
                candidate.group.summary = cached.summary;
            }
            if candidate.group.genres.is_empty() && !cached.genres.is_empty() {
                candidate.group.genres = cached.genres;
            }
            if candidate.group.steam_app_id.is_none() && cached.steam_app_id.is_some() {
                candidate.group.steam_app_id = cached.steam_app_id;
            }
        }
        if let Ok(ext_opts) = store.list_external_options_for_title(norm)
            && !ext_opts.is_empty()
        {
            candidate.group.option_count =
                candidate.group.option_count.saturating_add(ext_opts.len());
            if candidate.group.primary_download_key.is_none() {
                candidate.group.primary_download_key = Some(ext_opts[0].download_key.clone());
            }
            let src_set = source_sets.entry(norm.clone()).or_default();
            for opt in ext_opts {
                src_set.insert(opt.source_id);
                if !has_non_empty_text(candidate.group.cover_url.as_deref())
                    && has_non_empty_text(opt.cover_url.as_deref())
                {
                    candidate.group.cover_url = opt.cover_url;
                }
                if !has_non_empty_text(candidate.group.hero_url.as_deref())
                    && has_non_empty_text(opt.hero_url.as_deref())
                {
                    candidate.group.hero_url = opt.hero_url;
                }
                if !has_non_empty_text(candidate.group.summary.as_deref())
                    && has_non_empty_text(opt.summary.as_deref())
                {
                    candidate.group.summary = opt.summary;
                }
                if candidate.group.genres.is_empty() && !opt.genres.is_empty() {
                    candidate.group.genres = opt.genres;
                }
                if candidate.group.steam_app_id.is_none() && opt.steam_app_id.is_some() {
                    candidate.group.steam_app_id = opt.steam_app_id;
                }
                if opt.upload_date > candidate.group.latest_upload_date {
                    candidate.group.latest_upload_date = opt.upload_date;
                }
            }
        }
        let distinct_sources = source_sets.get(norm).map_or(1, HashSet::len).max(1);
        candidate.distinct_source_count = distinct_sources;
        candidate.group.source_count = if candidate.group.option_count > 0 {
            u32::try_from(distinct_sources).unwrap_or(u32::MAX).max(1)
        } else {
            0
        };
    }

    let strictly_revoked_titles: HashSet<String> = revoked_titles
        .into_iter()
        .filter(|norm| !valid_peerdeck_titles.contains(norm))
        .collect();

    let ext_fetch_limit = (clamped_limit * 6).clamp(36, 72);
    let ext_candidates = store
        .list_featured_external_candidates_at(ext_fetch_limit, now)
        .map_err(|e| e.to_string())?;
    for ext in ext_candidates {
        let norm = ext.summary.normalized_title.clone();
        if strictly_revoked_titles.contains(&norm) || candidates.contains_key(&norm) {
            continue;
        }
        let distinct_sources = ext.distinct_source_count.max(1);
        let mut group = external_group_to_view(ext.summary, &installed_norm_titles);
        if group.option_count > 0 {
            group.source_count = u32::try_from(distinct_sources).unwrap_or(u32::MAX).max(1);
        }
        candidates.insert(
            norm,
            FeaturedHighlightCandidate {
                group,
                distinct_source_count: distinct_sources,
                swarm_peer_count: 0,
            },
        );
    }

    Ok(rank_featured_highlights(
        candidates.into_values().collect(),
        clamped_limit,
        now,
    ))
}

#[tauri::command]
pub async fn get_store_featured_highlights(
    state: State<'_, AppState>,
    limit: Option<u32>,
) -> Result<Vec<StoreGameGroupView>, String> {
    build_store_featured_highlights_from_store(&state.store, limit, Utc::now(), |raw, mirrors| {
        state.resolve_artwork_display_url_with_mirrors(raw, mirrors)
    })
}

#[tauri::command]
pub async fn hydrate_store_metadata(
    state: State<'_, AppState>,
    titles: Vec<String>,
) -> Result<Vec<HydratedMetadataView>, String> {
    let sgdb_key = state.settings.read().await.steamgriddb_api_key.clone();
    Ok(hydrate_batch_metadata(
        &state.store,
        &state.hydrating_store_keys,
        &titles,
        sgdb_key.as_deref(),
    )
    .await)
}

fn clamp_refresh_artwork_limit(limit: Option<usize>) -> usize {
    limit.unwrap_or(12).clamp(1, 24)
}

fn collect_missing_artwork_candidates(store: &Store) -> Result<Vec<(String, String)>, String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut candidates: Vec<(String, String)> = Vec::new();

    let installed = store.list_installed_games().map_err(|e| e.to_string())?;
    let all_props = store.list_all_game_properties().unwrap_or_default();
    let props_map: HashMap<(String, String), GamePropertiesRecord> = all_props
        .into_iter()
        .map(|p| ((p.source_id.clone(), p.game_id.clone()), p))
        .collect();

    for rec in installed {
        let has_custom_cover = props_map
            .get(&(rec.source_id.clone(), rec.game_id.clone()))
            .and_then(|p| p.custom_cover_path.as_deref())
            .is_some_and(|u| !u.trim().is_empty());
        if has_custom_cover {
            continue;
        }
        let has_manifest_cover = store
            .get_manifest(&rec.source_id, &rec.game_id, &rec.version, &rec.platform)
            .ok()
            .flatten()
            .and_then(|m| m.payload.metadata.cover_url)
            .is_some_and(|u| !u.trim().is_empty());
        if has_manifest_cover {
            continue;
        }
        let norm = normalize_game_title(&rec.title);
        if norm.is_empty() {
            continue;
        }
        let has_cached_cover = store
            .get_cached_metadata(&norm)
            .ok()
            .flatten()
            .and_then(|m| m.cover_url)
            .is_some_and(|u| !u.trim().is_empty());
        if has_cached_cover {
            continue;
        }
        if seen.insert(norm.clone()) {
            let clean = clean_release_title(&rec.title);
            let query_title = if clean.is_empty() {
                rec.title.trim().to_string()
            } else {
                clean
            };
            candidates.push((norm, query_title));
        }
    }

    let ext_missing = store
        .list_external_titles_missing_cover(10_000)
        .map_err(|e| e.to_string())?;
    for (norm, clean_title) in ext_missing {
        if norm.is_empty() || !seen.insert(norm.clone()) {
            continue;
        }
        let query_title = if clean_title.trim().is_empty() {
            norm.clone()
        } else {
            clean_title
        };
        candidates.push((norm, query_title));
    }

    Ok(candidates)
}

#[tauri::command]
pub async fn refresh_missing_artwork(
    app: AppHandle,
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Result<RefreshArtworkResultView, String> {
    let batch_limit = clamp_refresh_artwork_limit(limit);
    let candidates = collect_missing_artwork_candidates(&state.store)?;
    let total_missing = candidates.len();
    if total_missing == 0 {
        return Ok(RefreshArtworkResultView {
            scanned: 0,
            updated: 0,
            remaining_missing: 0,
        });
    }

    let batch: Vec<(String, String)> = candidates.into_iter().take(batch_limit).collect();
    let scanned = batch.len();
    let sgdb_key = state.settings.read().await.steamgriddb_api_key.clone();

    let hydrated = hydrate_missing_artwork_batch(
        &state.store,
        &state.hydrating_store_keys,
        &batch,
        sgdb_key.as_deref(),
    )
    .await;

    let updated = batch
        .iter()
        .filter(|(norm, _)| {
            hydrated.iter().any(|item| {
                item.normalized_title == *norm && has_non_empty_text(item.cover_url.as_deref())
            }) || state
                .store
                .get_cached_metadata(norm)
                .ok()
                .flatten()
                .and_then(|m| m.cover_url)
                .is_some_and(|u| !u.trim().is_empty())
        })
        .count();

    let remaining_missing = total_missing.saturating_sub(updated);

    if updated > 0
        && let Ok(views) = state.build_installed_views()
    {
        emit_if_window_exists(&app, "library-updated", views);
    }

    Ok(RefreshArtworkResultView {
        scanned,
        updated,
        remaining_missing,
    })
}

#[tauri::command]
pub async fn get_store_game_rich_details(
    state: State<'_, AppState>,
    normalized_title: String,
) -> Result<HydratedMetadataView, String> {
    let sgdb_key = state.settings.read().await.steamgriddb_api_key.clone();
    hydrate_rich_game_details(&state.store, &normalized_title, sgdb_key.as_deref()).await
}

#[tauri::command]
pub async fn get_playtime_analytics(
    state: State<'_, AppState>,
    source_id: Option<String>,
    game_id: Option<String>,
    days: Option<usize>,
) -> Result<PlaytimeAnalyticsView, String> {
    let src_ref = source_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let game_ref = game_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let window_days = days.unwrap_or(14).clamp(1, 90);

    let daily_records = state
        .store
        .get_daily_playtime(src_ref, game_ref, window_days)
        .map_err(|e| e.to_string())?;
    let last_14_days_seconds: u64 = daily_records
        .iter()
        .fold(0u64, |acc, pt| acc.saturating_add(pt.seconds));
    let daily: Vec<DailyPlaytimePointView> = daily_records
        .into_iter()
        .map(|pt| DailyPlaytimePointView {
            date: pt.date,
            seconds: pt.seconds,
        })
        .collect();

    let sessions: Vec<PlaySessionView> = if let (Some(sid), Some(gid)) = (src_ref, game_ref) {
        state
            .store
            .list_play_sessions(sid, gid, 50)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|rec| PlaySessionView {
                session_id: rec.session_id,
                source_id: rec.source_id,
                game_id: rec.game_id,
                started_at: rec.started_at.to_rfc3339(),
                ended_at: rec.ended_at.to_rfc3339(),
                duration_seconds: rec.duration_seconds,
            })
            .collect()
    } else {
        Vec::new()
    };

    let total_seconds = if let (Some(sid), Some(gid)) = (src_ref, game_ref) {
        state
            .store
            .get_installed_game(sid, gid)
            .map_err(|e| e.to_string())?
            .map(|g| g.playtime_seconds)
            .unwrap_or(0)
    } else {
        state
            .store
            .list_installed_games()
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(|g| src_ref.is_none_or(|sid| g.source_id == sid))
            .filter(|g| game_ref.is_none_or(|gid| g.game_id == gid))
            .fold(0u64, |acc, g| acc.saturating_add(g.playtime_seconds))
    };

    Ok(PlaytimeAnalyticsView {
        total_seconds,
        last_14_days_seconds,
        session_count: sessions.len(),
        sessions,
        daily,
    })
}

#[tauri::command]
pub async fn get_gaming_activity_summary(
    state: State<'_, AppState>,
    days: Option<u32>,
) -> Result<GamingActivitySummaryView, String> {
    let window_days = days.unwrap_or(30).clamp(1, 365);
    let summary = state
        .store
        .get_gaming_activity_summary(window_days)
        .map_err(|e| e.to_string())?;
    Ok(GamingActivitySummaryView {
        total_seconds_30d: summary.total_seconds_30d,
        sessions_count_30d: summary.sessions_count_30d,
        current_streak_days: summary.current_streak_days,
        longest_streak_days: summary.longest_streak_days,
        top_games: summary
            .top_games
            .into_iter()
            .map(|g| TopPlayedGameSummaryView {
                source_id: g.source_id,
                game_id: g.game_id,
                title: g.title,
                seconds: g.seconds,
                sessions: g.sessions,
            })
            .collect(),
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BackupExternalSource {
    name: String,
    url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BackupWishlistEntry {
    #[serde(alias = "normalized_title")]
    normalized_key: String,
    title: String,
    #[serde(default)]
    cover_url: Option<String>,
    #[serde(default)]
    steam_app_id: Option<u64>,
    #[serde(default)]
    added_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PeerdeckBackupDocument {
    #[serde(default)]
    version: Option<u32>,
    #[serde(default)]
    schema_version: Option<u32>,
    exported_at: String,
    #[serde(default)]
    settings: Option<serde_json::Value>,
    #[serde(default)]
    peerdeck_sources: Vec<String>,
    #[serde(default)]
    external_sources: Vec<BackupExternalSource>,
    #[serde(default)]
    external_source_urls: Vec<String>,
    #[serde(default)]
    game_properties: Vec<GamePropertiesRecord>,
    #[serde(default)]
    wishlist: Vec<BackupWishlistEntry>,
    #[serde(default)]
    download_schedule: Option<DownloadScheduleSettings>,
    #[serde(default)]
    default_moonlight_host: Option<String>,
    #[serde(default)]
    max_seeding_ratio: Option<f64>,
    #[serde(default)]
    auto_sync_saves_on_exit: Option<bool>,
    #[serde(default)]
    controller_glyph_style: Option<String>,
    #[serde(default)]
    gamepad_deadzone: Option<f32>,
    #[serde(default)]
    gamepad_swap_confirm_cancel: Option<bool>,
}

fn resolve_backup_schema_version(doc: &PeerdeckBackupDocument) -> Result<u32, String> {
    if let (Some(sv), Some(v)) = (doc.schema_version, doc.version)
        && sv != v
    {
        return Err(format!(
            "conflicting backup version fields: schema_version={sv}, version={v}"
        ));
    }
    let resolved = doc.schema_version.or(doc.version).unwrap_or(0);
    if matches!(resolved, 1 | 2) {
        Ok(resolved)
    } else {
        Err(format!("unsupported backup version: {resolved}"))
    }
}

fn is_http_or_https_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed.starts_with("https://") || trimmed.starts_with("http://")
}

fn sanitize_restored_game_properties(prop: &GamePropertiesRecord) -> GamePropertiesRecord {
    let play_status = validate_play_status(&prop.play_status).unwrap_or_default();
    let personal_rating = clamp_personal_rating(prop.personal_rating);
    let moonlight_app_name = prop
        .moonlight_app_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|s| validate_moonlight_app_name(s).ok());

    GamePropertiesRecord {
        source_id: prop.source_id.clone(),
        game_id: prop.game_id.clone(),
        launch_args: prop.launch_args.clone(),
        env: prop.env.clone(),
        custom_executable: prop.custom_executable.clone(),
        custom_cover_path: prop.custom_cover_path.clone(),
        custom_hero_path: prop.custom_hero_path.clone(),
        proton_version: prop.proton_version.clone(),
        save_dir_override: prop.save_dir_override.clone(),
        favorite: prop.favorite,
        hidden: prop.hidden,
        collections: prop.collections.clone(),
        note_markdown: prop.note_markdown.clone(),
        moonlight_app_name,
        play_status,
        personal_rating,
    }
}

fn merge_restored_settings(
    current: &AppSettings,
    doc: &PeerdeckBackupDocument,
) -> Option<AppSettings> {
    let has_any = doc.settings.is_some()
        || doc.download_schedule.is_some()
        || doc.default_moonlight_host.is_some()
        || doc.max_seeding_ratio.is_some()
        || doc.auto_sync_saves_on_exit.is_some()
        || doc.controller_glyph_style.is_some()
        || doc.gamepad_deadzone.is_some()
        || doc.gamepad_swap_confirm_cancel.is_some();
    if !has_any {
        return None;
    }

    let mut next = if let Some(ref raw_settings) = doc.settings {
        if let Some(incoming_map) = raw_settings.as_object() {
            let mut merged_val =
                serde_json::to_value(current).unwrap_or_else(|_| serde_json::json!({}));
            if let Some(merged_map) = merged_val.as_object_mut() {
                for (key, val) in incoming_map {
                    if key == "steamgriddb_api_key" {
                        continue;
                    }
                    if key == "install_dir"
                        && val.as_str().map(|s| s.trim().is_empty()).unwrap_or(true)
                    {
                        continue;
                    }
                    merged_map.insert(key.clone(), val.clone());
                }
            }
            serde_json::from_value::<AppSettings>(merged_val).unwrap_or_else(|_| current.clone())
        } else {
            current.clone()
        }
    } else {
        current.clone()
    };
    if next.install_dir.trim().is_empty() {
        next.install_dir = current.install_dir.clone();
    }
    next.steamgriddb_api_key = current.steamgriddb_api_key.clone();

    if let Some(ref sched) = doc.download_schedule {
        next.download_schedule = sched.clone();
    }
    if let Some(ref host) = doc.default_moonlight_host {
        next.default_moonlight_host = host.clone();
    }
    if let Some(ratio) = doc.max_seeding_ratio {
        next.max_seeding_ratio = ratio;
    }
    if let Some(auto_sync) = doc.auto_sync_saves_on_exit {
        next.auto_sync_saves_on_exit = auto_sync;
    }
    if let Some(ref glyph_style) = doc.controller_glyph_style {
        next.controller_glyph_style = glyph_style.clone();
    }
    if let Some(deadzone) = doc.gamepad_deadzone {
        next.gamepad_deadzone = deadzone;
    }
    if let Some(swap) = doc.gamepad_swap_confirm_cancel {
        next.gamepad_swap_confirm_cancel = swap;
    }

    next.download_schedule = validate_and_normalize_schedule(next.download_schedule)
        .unwrap_or_else(|_| current.download_schedule.clone());

    let trimmed_host = next.default_moonlight_host.trim().to_string();
    next.default_moonlight_host = if trimmed_host.is_empty() {
        String::new()
    } else {
        validate_moonlight_host(&trimmed_host)
            .unwrap_or_else(|_| current.default_moonlight_host.clone())
    };

    next.max_seeding_ratio = sanitize_max_seeding_ratio(next.max_seeding_ratio)
        .unwrap_or(current.max_seeding_ratio);
    next.controller_glyph_style = sanitize_controller_glyph_style(&next.controller_glyph_style);
    next.gamepad_deadzone =
        sanitize_gamepad_deadzone(next.gamepad_deadzone).unwrap_or(current.gamepad_deadzone);

    Some(next)
}

fn collect_valid_backup_external_urls(
    doc: &PeerdeckBackupDocument,
    existing_urls: &HashSet<String>,
) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let candidates = doc
        .external_source_urls
        .iter()
        .map(String::as_str)
        .chain(doc.external_sources.iter().map(|ext| ext.url.as_str()));

    for raw in candidates {
        let trimmed = raw.trim();
        if !is_http_or_https_url(trimmed)
            || existing_urls.contains(trimmed)
            || !seen.insert(trimmed.to_string())
            || validate_artwork_url(trimmed).is_err()
        {
            continue;
        }
        out.push(trimmed.to_string());
        if out.len() >= MAX_BACKUP_EXTERNAL_SOURCE_URLS {
            break;
        }
    }
    out
}

fn build_backup_json_from_store(
    store: &Store,
    settings: &AppSettings,
    self_iroh_id: Option<&str>,
) -> Result<String, String> {
    let sources = store.list_sources().map_err(|e| e.to_string())?;
    let mut peerdeck_sources = Vec::new();
    for stored in sources {
        if let Some(ref origin) = stored.document.payload.transports.iroh_node_id {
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
            if let Some(self_id) = self_iroh_id
                && self_id != origin
            {
                peers.push(self_id.to_string());
            }
            if let Ok(known) = store.list_swarm_peers_for_source(&stored.source_id) {
                peers.extend(known.into_iter().map(|p| p.peer_node_id));
            }
            peerdeck_sources.push(IrohNode::format_swarm_share_code(
                origin,
                dht_pk,
                &peers,
                Some(&stored.source_id),
            ));
        } else if let Some(mirror) = stored
            .document
            .payload
            .transports
            .https_mirrors
            .first()
            .map(|m| m.trim())
            .filter(|m| !m.is_empty())
        {
            peerdeck_sources.push(mirror.to_string());
        }
    }

    let stored_external_sources = store
        .list_external_sources()
        .map_err(|e| e.to_string())?;
    let mut external_sources = Vec::new();
    let mut external_source_urls = Vec::new();
    let mut seen_ext_urls = HashSet::new();
    for ext in stored_external_sources {
        let trimmed_url = ext.url.trim();
        if !is_http_or_https_url(trimmed_url) {
            continue;
        }
        external_sources.push(BackupExternalSource {
            name: ext.name,
            url: trimmed_url.to_string(),
        });
        if seen_ext_urls.insert(trimmed_url.to_string())
            && external_source_urls.len() < MAX_BACKUP_EXTERNAL_SOURCE_URLS
        {
            external_source_urls.push(trimmed_url.to_string());
        }
    }

    let game_properties = store
        .list_all_game_properties()
        .map_err(|e| e.to_string())?;

    let wishlist: Vec<BackupWishlistEntry> = store
        .list_wishlist()
        .map_err(|e| e.to_string())?
        .into_iter()
        .take(MAX_BACKUP_WISHLIST_ENTRIES)
        .map(|entry| BackupWishlistEntry {
            normalized_key: entry.normalized_title,
            title: entry.title,
            cover_url: entry.cover_url,
            steam_app_id: entry.steam_app_id,
            added_at: entry.added_at.to_rfc3339(),
        })
        .collect();

    let mut sanitized_settings = settings.clone();
    sanitized_settings.steamgriddb_api_key = None;
    sanitized_settings.controller_glyph_style =
        sanitize_controller_glyph_style(&sanitized_settings.controller_glyph_style);
    sanitized_settings.gamepad_deadzone =
        sanitize_gamepad_deadzone(sanitized_settings.gamepad_deadzone)
            .unwrap_or(DEFAULT_GAMEPAD_DEADZONE);

    let doc = PeerdeckBackupDocument {
        version: Some(2),
        schema_version: Some(2),
        exported_at: Utc::now().to_rfc3339(),
        download_schedule: Some(sanitized_settings.download_schedule.clone()),
        default_moonlight_host: Some(sanitized_settings.default_moonlight_host.clone()),
        max_seeding_ratio: Some(sanitized_settings.max_seeding_ratio),
        auto_sync_saves_on_exit: Some(sanitized_settings.auto_sync_saves_on_exit),
        controller_glyph_style: Some(sanitized_settings.controller_glyph_style.clone()),
        gamepad_deadzone: Some(sanitized_settings.gamepad_deadzone),
        gamepad_swap_confirm_cancel: Some(sanitized_settings.gamepad_swap_confirm_cancel),
        settings: Some(
            serde_json::to_value(&sanitized_settings)
                .map_err(|e| format!("failed to serialize backup settings: {e}"))?,
        ),
        peerdeck_sources,
        external_sources,
        external_source_urls,
        game_properties,
        wishlist,
    };

    serde_json::to_string_pretty(&doc).map_err(|e| format!("failed to serialize backup: {e}"))
}

fn parse_and_restore_backup_local(
    store: &Store,
    backup_json: &str,
) -> Result<(PeerdeckBackupDocument, usize, u32), String> {
    if backup_json.len() > MAX_BACKUP_JSON_BYTES {
        return Err(format!(
            "backup payload exceeds maximum size of {} bytes",
            MAX_BACKUP_JSON_BYTES
        ));
    }

    let doc: PeerdeckBackupDocument = serde_json::from_str(backup_json)
        .map_err(|e| format!("invalid backup JSON format: {e}"))?;
    let _version = resolve_backup_schema_version(&doc)?;

    let mut properties_restored = 0usize;
    for prop in &doc.game_properties {
        if validate_safe_id_segment(&prop.source_id).is_err()
            || validate_safe_id_segment(&prop.game_id).is_err()
        {
            continue;
        }
        let sanitized = sanitize_restored_game_properties(prop);
        store
            .upsert_game_properties(&sanitized)
            .map_err(|e| format!("failed to restore game properties: {e}"))?;
        properties_restored += 1;
    }

    let mut wishlist_imported = 0u32;
    for entry in doc.wishlist.iter().take(MAX_BACKUP_WISHLIST_ENTRIES) {
        let trimmed_title = entry.title.trim();
        if trimmed_title.is_empty() {
            continue;
        }
        let clean_title: String = trimmed_title
            .chars()
            .take(MAX_WISHLIST_TEXT_CHARS)
            .collect();
        let norm_seed = if entry.normalized_key.trim().is_empty() {
            trimmed_title
        } else {
            entry.normalized_key.trim()
        };
        let norm_raw = normalize_game_title(norm_seed);
        if norm_raw.is_empty() {
            continue;
        }
        let norm: String = norm_raw.chars().take(MAX_WISHLIST_TEXT_CHARS).collect();
        let safe_cover_url = entry
            .cover_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= MAX_WISHLIST_URL_BYTES)
            .and_then(|raw| {
                let parsed = validate_artwork_url(raw).ok()?;
                if parsed.scheme() == "https" {
                    Some(parsed.to_string())
                } else {
                    None
                }
            });
        let added_at = DateTime::parse_from_rfc3339(entry.added_at.trim())
            .map(|dt| dt.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now());
        let record = WishlistEntryRecord {
            normalized_title: norm,
            title: clean_title,
            cover_url: safe_cover_url,
            steam_app_id: entry.steam_app_id.filter(|&id| id > 0),
            added_at,
        };
        store
            .upsert_wishlist(&record)
            .map_err(|e| format!("failed to restore wishlist entry: {e}"))?;
        wishlist_imported = wishlist_imported.saturating_add(1);
    }

    Ok((doc, properties_restored, wishlist_imported))
}

#[tauri::command]
pub async fn export_peerdeck_backup(state: State<'_, AppState>) -> Result<String, String> {
    let settings = state.settings.read().await.clone();
    let self_iroh_id = state.local_host.iroh_node_id();
    build_backup_json_from_store(&state.store, &settings, self_iroh_id.as_deref())
}

#[tauri::command]
pub async fn import_peerdeck_backup(
    app: AppHandle,
    state: State<'_, AppState>,
    backup_json: String,
) -> Result<BackupImportSummaryView, String> {
    let (doc, properties_restored, wishlist_imported) =
        parse_and_restore_backup_local(&state.store, &backup_json)?;

    let current_settings = state.settings.read().await.clone();
    let settings_restored = if let Some(merged_settings) =
        merge_restored_settings(&current_settings, &doc)
    {
        state.save_settings(merged_settings).await?;
        true
    } else {
        false
    };

    let existing_ext_urls: HashSet<String> = state
        .store
        .list_external_sources()
        .unwrap_or_default()
        .into_iter()
        .map(|s| s.url.trim().to_string())
        .collect();

    let external_urls_to_add = collect_valid_backup_external_urls(&doc, &existing_ext_urls);
    let mut external_sources_restored = 0usize;
    for url in external_urls_to_add {
        match add_external_json_source(&app, &state, &url).await {
            Ok(_) => external_sources_restored += 1,
            Err(err) => {
                warn!(url = %url, error = %err, "failed to restore external source from backup");
            }
        }
    }

    let existing_sources = state.store.list_sources().unwrap_or_default();
    let existing_source_ids: HashSet<String> = existing_sources
        .iter()
        .map(|s| s.source_id.clone())
        .collect();
    let existing_mirrors: HashSet<String> = existing_sources
        .iter()
        .flat_map(|s| s.document.payload.transports.https_mirrors.iter())
        .map(|m| m.trim().to_string())
        .collect();

    let mut sources_restored = 0usize;
    for link in doc.peerdeck_sources.into_iter().take(MAX_BACKUP_SOURCES) {
        let trimmed = link.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
            if existing_mirrors.contains(trimmed) || validate_artwork_url(trimmed).is_err() {
                continue;
            }
            match HttpsCatalogTransport::fetch_bundle(trimmed).await {
                Ok(bundle) => {
                    if !existing_source_ids.contains(&bundle.source.payload.source_id)
                        && state.verify_and_ingest_bundle(bundle, None).is_ok()
                    {
                        sources_restored += 1;
                    }
                }
                Err(err) => {
                    warn!(url = %trimmed, error = %err, "failed to restore HTTPS source from backup");
                }
            }
        } else if let Ok(parsed) = IrohNode::parse_share_code(trimmed) {
            if let Some(ref expected_sid) = parsed.source_id
                && existing_source_ids.contains(expected_sid)
            {
                continue;
            }
            let pinned_keys = parsed
                .dht_public_key
                .as_deref()
                .map(|pk| vec![normalize_dht_public_key(pk)]);
            match state
                .fetch_catalog_with_swarm_fallback(
                    Some(parsed.node_id.as_str()),
                    parsed.source_id.as_deref(),
                    parsed.dht_public_key.as_deref(),
                    pinned_keys.as_deref(),
                    &parsed.bootstrap_peers,
                )
                .await
            {
                Ok((bundle, _)) => {
                    if state
                        .verify_and_ingest_bundle(bundle, pinned_keys.as_deref())
                        .is_ok()
                    {
                        sources_restored += 1;
                    }
                }
                Err(err) => {
                    warn!(error = %err, "failed to restore swarm source from backup");
                }
            }
        }
    }

    if let Ok(views) = state.build_source_views() {
        emit_if_window_exists(&app, "sources-updated", views);
    }
    if let Ok(views) = state.build_installed_views() {
        emit_if_window_exists(&app, "library-updated", views);
    }

    Ok(BackupImportSummaryView {
        sources_restored,
        external_sources_restored,
        properties_restored,
        settings_restored,
        wishlist_imported,
        external_sources_imported: u32::try_from(external_sources_restored).unwrap_or(u32::MAX),
    })
}

async fn maybe_spawn_souvenir_capture(
    state: &AppState,
    last_souvenir_unix: &AtomicI64,
    game_id: &str,
    events: &[TrophyUnlockedEvent],
) {
    let Some(first) = events.first() else {
        return;
    };
    if !state.settings.read().await.auto_capture_souvenirs {
        return;
    }
    let now_unix = Utc::now().timestamp();
    let prev = last_souvenir_unix.load(Ordering::Relaxed);
    if prev > 0 && now_unix.saturating_sub(prev) < SOUVENIR_COOLDOWN_SECS {
        return;
    }
    if last_souvenir_unix
        .compare_exchange(prev, now_unix, Ordering::SeqCst, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    let screenshots_dir = state.screenshots_dir.clone();
    let gid = game_id.to_string();
    let caption = format!("Trophy Unlocked: {}", first.trophy.title);
    drop(tokio::task::spawn_blocking(move || {
        if let Err(err) = capture_souvenir_screenshot_blocking(&screenshots_dir, &gid, &caption) {
            warn!(game_id = %gid, error = %err, "auto trophy souvenir capture skipped");
        }
    }));
}

#[tauri::command]
pub async fn probe_magnet_health(uris: Vec<String>) -> Result<Vec<MagnetHealthView>, String> {
    let mut seen = HashSet::new();
    let mut targets = Vec::new();
    for raw in uris {
        let trimmed = raw.trim();
        if !trimmed.starts_with("magnet:?") {
            continue;
        }
        if seen.insert(trimmed.to_string()) {
            targets.push(trimmed.to_string());
            if targets.len() >= MAX_PROBE_MAGNET_URIS {
                break;
            }
        }
    }

    if targets.is_empty() {
        return Ok(Vec::new());
    }

    let semaphore = Arc::new(Semaphore::new(MAX_PROBE_MAGNET_CONCURRENCY));
    let mut join_set = JoinSet::new();
    for uri in targets {
        let sem = Arc::clone(&semaphore);
        join_set.spawn(async move {
            let _permit = sem.acquire_owned().await.ok()?;
            let health = scrape_magnet_health(&uri).await?;
            Some(MagnetHealthView {
                uri,
                infohash: health.infohash,
                seeders: health.seeders,
                leechers: health.leechers,
                completed: health.completed,
                trackers_responded: health.trackers_responded,
            })
        });
    }

    let mut results = Vec::new();
    while let Some(joined) = join_set.join_next().await {
        if let Ok(Some(view)) = joined {
            results.push(view);
        }
    }
    Ok(results)
}

#[tauri::command]
pub async fn inspect_external_torrent_files(
    state: State<'_, AppState>,
    download_key: String,
    uri_index: Option<usize>,
    keep_languages: Option<Vec<String>>,
) -> Result<Vec<TorrentFileEntry>, String> {
    let ext = state
        .store
        .get_external_download_by_key(&download_key)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("external release not found: {download_key}"))?;

    if ext.uris.is_empty() {
        return Err("external release has no download URIs".to_string());
    }
    let idx = uri_index.unwrap_or(0);
    let uri = ext
        .uris
        .get(idx)
        .or_else(|| ext.uris.first())
        .cloned()
        .ok_or_else(|| "external release has no selectable URI".to_string())?;

    if !uri.starts_with("magnet:?") {
        return Err("selected URI is not a magnet link".to_string());
    }

    let engine = state.ensure_engine().await?;
    let languages = resolve_repack_languages(&state, keep_languages).await;
    let lang_refs: Vec<&str> = languages.iter().map(String::as_str).collect();
    engine
        .inspect_magnet_files(&uri, &lang_refs, Duration::from_secs(12))
        .await
        .map_err(|e| format!("failed to inspect magnet files: {e}"))
}

#[tauri::command]
pub async fn list_compat_runners() -> Result<Vec<CompatRunnerInfo>, String> {
    tokio::task::spawn_blocking(detect_installed_compat_runners)
        .await
        .map_err(|e| format!("compatibility runner detection task failed: {e}"))
}

#[tauri::command]
pub async fn add_external_sources_bulk(
    app: AppHandle,
    state: State<'_, AppState>,
    urls: Vec<String>,
) -> Result<BulkSourceImportResult, String> {
    let mut existing_urls: HashSet<String> = state
        .store
        .list_external_sources()
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|s| s.url.trim().to_string())
        .collect();

    let mut seen = HashSet::new();
    let mut unique_urls = Vec::new();
    let mut skipped = 0usize;
    let mut failed = Vec::new();
    for raw in urls {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let expanded = normalize_external_source_urls(trimmed);
        if expanded.is_empty() {
            failed.push(format!("{trimmed}: no valid source URLs found"));
            continue;
        }
        for candidate in expanded {
            if !seen.insert(candidate.clone()) {
                skipped += 1;
                continue;
            }
            unique_urls.push(candidate);
            if unique_urls.len() >= MAX_BULK_SOURCE_IMPORT_URLS {
                break;
            }
        }
        if unique_urls.len() >= MAX_BULK_SOURCE_IMPORT_URLS {
            break;
        }
    }

    let mut added = 0usize;
    for url in unique_urls {
        if !url.starts_with("https://") && !url.starts_with("http://") {
            failed.push(format!("{url}: URL must start with https:// or http://"));
            continue;
        }
        if existing_urls.contains(&url) {
            skipped += 1;
            continue;
        }
        match add_external_json_source_quiet(&state, &url).await {
            Ok(_) => {
                added += 1;
                existing_urls.insert(url);
            }
            Err(err) => {
                failed.push(format!("{url}: {err}"));
            }
        }
    }

    if let Ok(views) = state.build_source_views() {
        emit_if_window_exists(&app, "sources-updated", views);
    }

    Ok(BulkSourceImportResult {
        added,
        skipped,
        failed,
    })
}

async fn persist_local_external_source(
    app: &AppHandle,
    state: &AppState,
    source_id: String,
    resolved_name: String,
    records: Vec<opendepot_store::ExternalDownloadRecord>,
) -> Result<SourceView, String> {
    let now = Utc::now();
    let local_url = format!("local://{source_id}");
    let store_clone = Arc::clone(&state.store);
    let sid_clone = source_id.clone();
    let name_clone = resolved_name.clone();
    let url_clone = local_url.clone();

    let inserted = tokio::task::spawn_blocking(move || {
        let rec = ExternalSourceRecord {
            source_id: sid_clone.clone(),
            name: name_clone,
            url: url_clone,
            entry_count: records.len(),
            last_synced_at: now,
        };
        store_clone
            .upsert_external_source(&rec)
            .map_err(|e| e.to_string())?;
        store_clone
            .replace_external_downloads(&sid_clone, &records)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("local JSON source persistence failed: {e}"))??;

    let stored_ext = ExternalSourceRecord {
        source_id,
        name: resolved_name,
        url: local_url,
        entry_count: inserted,
        last_synced_at: now,
    };

    if let Ok(views) = state.build_source_views() {
        emit_if_window_exists(app, "sources-updated", views);
    }

    Ok(external_source_to_view(&stored_ext))
}

#[tauri::command]
pub async fn import_local_json_source(
    app: AppHandle,
    state: State<'_, AppState>,
    name: Option<String>,
    json_content: String,
) -> Result<SourceView, String> {
    if json_content.len() > MAX_LOCAL_JSON_BYTES {
        return Err(format!(
            "local JSON source payload exceeds maximum size of {} bytes",
            MAX_LOCAL_JSON_BYTES
        ));
    }

    let name_hint = name.clone();
    let raw_bytes = json_content.into_bytes();
    let (source_id, resolved_name, records) = tokio::task::spawn_blocking(move || {
        parse_hydra_source_json_bytes(name_hint.as_deref(), &raw_bytes, "local-import")
    })
    .await
    .map_err(|e| format!("local JSON source parse task failed: {e}"))??;

    persist_local_external_source(&app, &state, source_id, resolved_name, records).await
}

#[tauri::command]
pub async fn import_local_json_file(
    app: AppHandle,
    state: State<'_, AppState>,
    file_path: String,
) -> Result<SourceView, String> {
    let trimmed = file_path.trim().to_string();
    if trimmed.is_empty() {
        return Err("JSON file path cannot be empty".to_string());
    }
    let path = expand_tilde_path(&trimmed);

    let (source_id, resolved_name, records) = tokio::task::spawn_blocking(move || {
        let meta = std::fs::symlink_metadata(&path)
            .map_err(|e| format!("failed to inspect local JSON file: {e}"))?;
        if meta.file_type().is_symlink() {
            return Err("symlinks are not supported for local JSON import".to_string());
        }
        if !meta.file_type().is_file() {
            return Err("selected path is not a regular file".to_string());
        }
        if meta.len() > MAX_LOCAL_JSON_BYTES as u64 {
            return Err(format!(
                "local JSON file exceeds maximum size of {} bytes",
                MAX_LOCAL_JSON_BYTES
            ));
        }

        let name_hint = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let origin_label = path
            .file_name()
            .and_then(|s| s.to_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("local-file")
            .to_string();

        let bytes = std::fs::read(&path)
            .map_err(|e| format!("failed to read local JSON file: {e}"))?;
        if bytes.len() > MAX_LOCAL_JSON_BYTES {
            return Err(format!(
                "local JSON file exceeds maximum size of {} bytes",
                MAX_LOCAL_JSON_BYTES
            ));
        }
        parse_hydra_source_json_bytes(name_hint.as_deref(), &bytes, &origin_label)
    })
    .await
    .map_err(|e| format!("local JSON file import task failed: {e}"))??;

    persist_local_external_source(&app, &state, source_id, resolved_name, records).await
}

async fn resolve_repack_languages(
    state: &AppState,
    override_langs: Option<Vec<String>>,
) -> Vec<String> {
    let cleaned_override: Vec<String> = override_langs
        .unwrap_or_default()
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if !cleaned_override.is_empty() {
        return cleaned_override;
    }
    let from_settings: Vec<String> = state
        .settings
        .read()
        .await
        .preferred_repack_languages
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if !from_settings.is_empty() {
        return from_settings;
    }
    vec!["english".to_string(), "russian".to_string()]
}

#[tauri::command]
pub async fn install_external_game(
    app: AppHandle,
    state: State<'_, AppState>,
    download_key: String,
    uri_index: Option<usize>,
    target_folder_id: Option<String>,
    only_files: Option<Vec<usize>>,
) -> Result<DownloadView, String> {
    let ext = state
        .store
        .get_external_download_by_key(&download_key)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("external release not found: {download_key}"))?;

    if ext.uris.is_empty() {
        return Err("external release has no download URIs".to_string());
    }
    let idx = uri_index.unwrap_or(0);
    let uri = ext
        .uris
        .get(idx)
        .or_else(|| ext.uris.first())
        .cloned()
        .ok_or_else(|| "external release has no selectable URI".to_string())?;

    let game_id = sanitize_external_game_id(&ext.normalized_title, &ext.download_key)?;

    let existing_download = {
        let guard = state.downloads.read().await;
        guard
            .values()
            .find(|d| {
                d.record.source_id == ext.source_id
                    && d.record.game_id == game_id
                    && d.record.state != "error"
                    && d.record.state != "completed"
            })
            .map(|d| d.to_view())
    };
    if let Some(existing) = existing_download {
        return Ok(existing);
    }

    let default_install_dir = {
        let cfg = state.settings.read().await;
        cfg.install_dir.clone()
    };
    let install_root = resolve_target_install_root(
        &state,
        &default_install_dir,
        target_folder_id.as_deref(),
    );
    let install_dir = install_root.join(&game_id);
    tokio::fs::create_dir_all(&install_dir)
        .await
        .map_err(|e| format!("failed to create install directory: {e}"))?;

    let download_id = format!("dl-ext-{}-{}", game_id, Utc::now().timestamp_millis());
    let platform = current_os_name().to_string();

    if uri.starts_with("magnet:?") {
        let engine = state.ensure_engine().await?;
        let selected_files = if let Some(indices) = only_files.filter(|v| !v.is_empty()) {
            Some(indices)
        } else {
            let smart_filter = state.settings.read().await.smart_repack_filter;
            if smart_filter {
                let languages = resolve_repack_languages(&state, None).await;
                let lang_refs: Vec<&str> = languages.iter().map(String::as_str).collect();
                match engine
                    .inspect_magnet_files(&uri, &lang_refs, Duration::from_secs(5))
                    .await
                {
                    Ok(files) if files.iter().any(|f| f.is_optional_repack) => {
                        let chosen = select_smart_repack_indices(&files, &lang_refs);
                        if chosen.is_empty() {
                            None
                        } else {
                            Some(chosen)
                        }
                    }
                    _ => None,
                }
            } else {
                None
            }
        };

        let progress = engine
            .add_magnet_with_files(&uri, install_dir.clone(), Vec::new(), selected_files)
            .await
            .map_err(|e| format!("failed to start external magnet download: {e}"))?;

        let total_bytes = if progress.total_bytes > 0 {
            progress.total_bytes
        } else {
            ext.file_size_bytes
        };

        let record = DownloadRecord {
            download_id: download_id.clone(),
            source_id: ext.source_id.clone(),
            game_id,
            title: ext.clean_title.clone(),
            version: "external".to_string(),
            platform,
            infohash: progress.infohash,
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
            connection_type: Some("internet_direct".to_string()),
            target_folder_id,
            external_download_key: Some(ext.download_key),
            finalizing: false,
        };
        let view = tracked.to_view();
        {
            let mut guard = state.downloads.write().await;
            guard.insert(download_id, tracked);
        }

        let all_views = state.build_download_views().await;
        emit_if_window_exists(&app, "downloads-updated", all_views);
        return Ok(view);
    }

    if uri.starts_with("https://") || uri.starts_with("http://") {
        validate_artwork_url(&uri)?;

        let record = DownloadRecord {
            download_id: download_id.clone(),
            source_id: ext.source_id.clone(),
            game_id,
            title: ext.clean_title.clone(),
            version: "external".to_string(),
            platform,
            infohash: format!("http:{uri}"),
            state: "downloading".to_string(),
            progress_percent: 0.0,
            downloaded_bytes: 0,
            total_bytes: ext.file_size_bytes,
            install_path: install_dir.to_string_lossy().to_string(),
            error_message: None,
            updated_at: Utc::now(),
        };

        state
            .store
            .upsert_download(&record)
            .map_err(|e| e.to_string())?;

        let tracked = TrackedDownload {
            record: record.clone(),
            download_speed_bps: 0,
            upload_speed_bps: 0,
            peers: 1,
            connection_type: Some("http_seed".to_string()),
            target_folder_id,
            external_download_key: Some(ext.download_key.clone()),
            finalizing: false,
        };
        let view = tracked.to_view();
        {
            let mut guard = state.downloads.write().await;
            guard.insert(download_id, tracked);
        }

        spawn_http_external_download(app.clone(), uri, record, Some(ext)).await;

        let all_views = state.build_download_views().await;
        emit_if_window_exists(&app, "downloads-updated", all_views);
        return Ok(view);
    }

    Err("unsupported download URI scheme: expected magnet:? or https:// or http://".to_string())
}

fn read_validated_local_torrent_bytes(raw_path: &str) -> Result<Vec<u8>, String> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err("torrent file path cannot be empty".to_string());
    }
    let expanded = expand_tilde_path(trimmed);
    let meta = std::fs::symlink_metadata(&expanded)
        .map_err(|e| format!("unable to access torrent file {}: {e}", expanded.display()))?;
    if meta.file_type().is_symlink() {
        return Err("symlinks are not allowed for local torrent files".to_string());
    }
    if !meta.file_type().is_file() {
        return Err("selected torrent path is not a regular file".to_string());
    }
    if meta.len() == 0 {
        return Err("selected torrent file is empty".to_string());
    }
    if meta.len() > MAX_TORRENT_FILE_BYTES as u64 {
        return Err(format!(
            "torrent file exceeds maximum allowed size of {} bytes",
            MAX_TORRENT_FILE_BYTES
        ));
    }
    let bytes = std::fs::read(&expanded)
        .map_err(|e| format!("failed to read torrent file {}: {e}", expanded.display()))?;
    if bytes.is_empty() {
        return Err("selected torrent file is empty".to_string());
    }
    if bytes.len() > MAX_TORRENT_FILE_BYTES {
        return Err(format!(
            "torrent file exceeds maximum allowed size of {} bytes",
            MAX_TORRENT_FILE_BYTES
        ));
    }
    Ok(bytes)
}

#[tauri::command]
pub async fn inspect_local_torrent_file(
    state: State<'_, AppState>,
    path: String,
    keep_languages: Option<Vec<String>>,
) -> Result<LocalTorrentInspectView, String> {
    let torrent_bytes =
        tokio::task::spawn_blocking(move || read_validated_local_torrent_bytes(&path))
            .await
            .map_err(|e| format!("torrent file read task failed: {e}"))??;

    let engine = state.ensure_engine().await?;
    let languages = resolve_repack_languages(&state, keep_languages).await;
    let lang_refs: Vec<&str> = languages.iter().map(String::as_str).collect();
    let inspection = engine
        .inspect_torrent_bytes(torrent_bytes, &lang_refs)
        .await
        .map_err(|e| format!("failed to inspect local torrent file: {e}"))?;

    Ok(LocalTorrentInspectView {
        name: inspection.name,
        infohash: inspection.infohash,
        total_size_bytes: inspection.total_size_bytes,
        files: inspection.files,
    })
}

#[tauri::command]
pub async fn install_local_torrent_file(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
    title: Option<String>,
    target_folder_id: Option<String>,
    only_files: Option<Vec<usize>>,
) -> Result<DownloadView, String> {
    let torrent_bytes =
        tokio::task::spawn_blocking(move || read_validated_local_torrent_bytes(&path))
            .await
            .map_err(|e| format!("torrent file read task failed: {e}"))??;

    let engine = state.ensure_engine().await?;
    let languages = resolve_repack_languages(&state, None).await;
    let lang_refs: Vec<&str> = languages.iter().map(String::as_str).collect();
    let inspection = engine
        .inspect_torrent_bytes(torrent_bytes.clone(), &lang_refs)
        .await
        .map_err(|e| format!("failed to inspect local torrent file: {e}"))?;

    let selected_files = if let Some(indices) = only_files.filter(|v| !v.is_empty()) {
        Some(indices)
    } else {
        let smart_filter = state.settings.read().await.smart_repack_filter;
        if smart_filter && inspection.files.iter().any(|f| f.is_optional_repack) {
            let chosen = select_smart_repack_indices(&inspection.files, &lang_refs);
            if chosen.is_empty() {
                None
            } else {
                Some(chosen)
            }
        } else {
            None
        }
    };

    let display_title = title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            let cleaned = clean_release_title(&inspection.name);
            if cleaned.is_empty() {
                inspection.name.clone()
            } else {
                cleaned
            }
        });

    let normalized_title = normalize_game_title(&display_title);
    let game_id = sanitize_external_game_id(&normalized_title, &inspection.infohash)?;

    let existing_download = {
        let guard = state.downloads.read().await;
        guard
            .values()
            .find(|d| {
                d.record.source_id == LOCAL_TORRENT_SOURCE_ID
                    && d.record.game_id == game_id
                    && d.record.state != "error"
                    && d.record.state != "completed"
            })
            .map(|d| d.to_view())
    };
    if let Some(existing) = existing_download {
        return Ok(existing);
    }

    let default_install_dir = {
        let cfg = state.settings.read().await;
        cfg.install_dir.clone()
    };
    let install_root = resolve_target_install_root(
        &state,
        &default_install_dir,
        target_folder_id.as_deref(),
    );
    let install_dir = install_root.join(&game_id);
    tokio::fs::create_dir_all(&install_dir)
        .await
        .map_err(|e| format!("failed to create install directory: {e}"))?;

    let selected_size_bytes: u64 = match selected_files.as_ref() {
        Some(indices) => {
            let wanted: HashSet<usize> = indices.iter().copied().collect();
            inspection
                .files
                .iter()
                .filter(|f| wanted.contains(&f.index))
                .fold(0u64, |acc, f| acc.saturating_add(f.size_bytes))
        }
        None => inspection.total_size_bytes,
    };

    let progress = engine
        .add_torrent_bytes_with_files(torrent_bytes, install_dir.clone(), selected_files)
        .await
        .map_err(|e| format!("failed to start local torrent download: {e}"))?;

    let total_bytes = if progress.total_bytes > 0 {
        progress.total_bytes
    } else if selected_size_bytes > 0 {
        selected_size_bytes
    } else {
        inspection.total_size_bytes
    };

    let download_id = format!("dl-torrent-{}-{}", game_id, Utc::now().timestamp_millis());
    let platform = current_os_name().to_string();

    let record = DownloadRecord {
        download_id: download_id.clone(),
        source_id: LOCAL_TORRENT_SOURCE_ID.to_string(),
        game_id,
        title: display_title,
        version: "torrent".to_string(),
        platform,
        infohash: progress.infohash,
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
        connection_type: Some("internet_direct".to_string()),
        target_folder_id,
        external_download_key: None,
        finalizing: false,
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
pub async fn rescan_installed_game_executable(
    app: AppHandle,
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
) -> Result<String, String> {
    let installed = state
        .store
        .get_installed_game(&source_id, &game_id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("game is not installed: {game_id}"))?;

    let install_path = PathBuf::from(&installed.install_path);
    let scan_dir = install_path.clone();
    let title_hint = installed.title.clone();

    let detected = tokio::task::spawn_blocking(move || {
        detect_best_game_executable(&scan_dir, &title_hint)
    })
    .await
    .map_err(|e| format!("executable scan task failed: {e}"))?;

    if detected.is_installer {
        return Err(
            "Only an installer executable was found instead of the game. Choose a Portable or Pre-installed release via Switch Mirror, or set the game executable in Properties."
                .to_string(),
        );
    }

    let rel_exec = detected
        .relative_path
        .ok_or_else(|| "no game executable found in install folder".to_string())?;

    let resolved = resolve_safe_path(&install_path, &rel_exec)
        .map_err(|e| format!("detected executable failed path safety check: {e}"))?;
    if !resolved.is_file() {
        return Err(format!("detected executable is not a regular file: {rel_exec}"));
    }

    let mut manifest = match state
        .store
        .get_manifest(
            &installed.source_id,
            &installed.game_id,
            &installed.version,
            &installed.platform,
        )
        .map_err(|e| e.to_string())?
    {
        Some(existing) => existing,
        None => ManifestDocument {
            payload: ManifestPayload {
                schema_version: SCHEMA_VERSION,
                source_id: installed.source_id.clone(),
                game_id: installed.game_id.clone(),
                title: installed.title.clone(),
                version: installed.version.clone(),
                platform: installed.platform.clone(),
                release_date: installed.installed_at,
                metadata: GameMetadata {
                    summary: String::new(),
                    genres: Vec::new(),
                    license: "External".to_string(),
                    external_ids: ExternalIds::default(),
                    cover_url: None,
                    hero_url: None,
                    logo_url: None,
                },
                distribution: DistributionInfo {
                    protocol: "external".to_string(),
                    infohash_v1: Some(installed.game_id.clone()),
                    infohash_v2: None,
                    torrent_url: None,
                    magnet_uri: None,
                    iroh_node_id: None,
                    web_seeds: Vec::new(),
                    total_size_bytes: installed.size_bytes,
                    critical_files: Vec::new(),
                    files_manifest: Vec::new(),
                },
                launch: LaunchConfig {
                    executable: rel_exec.clone(),
                    args: Vec::new(),
                    working_dir: compute_working_dir_for_executable(&rel_exec),
                    env: BTreeMap::new(),
                    prerequisites: Vec::new(),
                    linux_compat: None,
                    save_paths: Vec::new(),
                },
                mods: Vec::new(),
            },
            attestations: Vec::new(),
        },
    };

    manifest.payload.launch.executable = rel_exec.clone();
    manifest.payload.launch.working_dir = compute_working_dir_for_executable(&rel_exec);

    state
        .store
        .save_manifest(&manifest)
        .map_err(|e| e.to_string())?;

    if let Some(mut props) = state
        .store
        .get_game_properties(&source_id, &game_id)
        .map_err(|e| e.to_string())?
        && props.custom_executable.is_some()
    {
        props.custom_executable = None;
        state
            .store
            .upsert_game_properties(&props)
            .map_err(|e| e.to_string())?;
    }

    if let Ok(views) = state.build_installed_views() {
        emit_if_window_exists(&app, "library-updated", views);
    }

    Ok(rel_exec)
}

fn list_wishlist_views(store: &Store) -> Result<Vec<WishlistEntryView>, String> {
    let records = store.list_wishlist().map_err(|e| e.to_string())?;
    Ok(records
        .into_iter()
        .map(|rec| WishlistEntryView {
            normalized_title: rec.normalized_title,
            title: rec.title,
            cover_url: rec.cover_url,
            steam_app_id: rec.steam_app_id,
            added_at: rec.added_at.to_rfc3339(),
        })
        .collect())
}

#[tauri::command]
pub async fn list_wishlist(state: State<'_, AppState>) -> Result<Vec<WishlistEntryView>, String> {
    list_wishlist_views(&state.store)
}

#[tauri::command]
pub async fn add_to_wishlist(
    state: State<'_, AppState>,
    normalized_title: String,
    title: String,
    cover_url: Option<String>,
    steam_app_id: Option<u64>,
) -> Result<Vec<WishlistEntryView>, String> {
    let trimmed_title = title.trim();
    if trimmed_title.is_empty() {
        return Err("wishlist title cannot be empty".to_string());
    }
    let clean_title: String = trimmed_title
        .chars()
        .take(MAX_WISHLIST_TEXT_CHARS)
        .collect();

    let norm_raw = normalize_game_title(normalized_title.trim());
    if norm_raw.is_empty() {
        return Err("wishlist normalized_title cannot be empty".to_string());
    }
    let norm: String = norm_raw.chars().take(MAX_WISHLIST_TEXT_CHARS).collect();

    let safe_cover_url = cover_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= MAX_WISHLIST_URL_BYTES)
        .and_then(|raw| {
            let parsed = validate_artwork_url(raw).ok()?;
            if parsed.scheme() == "https" {
                Some(parsed.to_string())
            } else {
                None
            }
        });

    let record = WishlistEntryRecord {
        normalized_title: norm,
        title: clean_title,
        cover_url: safe_cover_url,
        steam_app_id: steam_app_id.filter(|&id| id > 0),
        added_at: Utc::now(),
    };
    state
        .store
        .upsert_wishlist(&record)
        .map_err(|e| e.to_string())?;
    list_wishlist_views(&state.store)
}

#[tauri::command]
pub async fn remove_from_wishlist(
    state: State<'_, AppState>,
    normalized_title: String,
) -> Result<Vec<WishlistEntryView>, String> {
    let trimmed = normalized_title.trim();
    if !trimmed.is_empty() {
        let norm: String = normalize_game_title(trimmed)
            .chars()
            .take(MAX_WISHLIST_TEXT_CHARS)
            .collect();
        let removed = if !norm.is_empty() {
            state
                .store
                .remove_wishlist(&norm)
                .map_err(|e| e.to_string())?
        } else {
            false
        };
        if !removed && trimmed != norm {
            let _ = state
                .store
                .remove_wishlist(trimmed)
                .map_err(|e| e.to_string())?;
        }
    }
    list_wishlist_views(&state.store)
}

#[tauri::command]
pub async fn check_game_updates(
    state: State<'_, AppState>,
) -> Result<Vec<GameUpdateNoticeView>, String> {
    let notices = state
        .store
        .detect_installed_game_updates()
        .map_err(|e| e.to_string())?;
    Ok(notices
        .into_iter()
        .map(|rec| GameUpdateNoticeView {
            source_id: rec.source_id,
            game_id: rec.game_id,
            title: rec.title,
            installed_at: rec.installed_at.to_rfc3339(),
            latest_source_name: rec.latest_source_name,
            latest_raw_title: rec.latest_raw_title,
            latest_upload_date: rec.latest_upload_date,
            normalized_title: rec.normalized_title,
        })
        .collect())
}

fn resolve_news_steam_app_id(
    state: &AppState,
    source_id: &str,
    game_id: &str,
) -> Option<u64> {
    let installed = state
        .store
        .get_installed_game(source_id, game_id)
        .ok()
        .flatten();
    let catalog_entry = find_catalog_entry(state, source_id, game_id).ok();

    let title = installed
        .as_ref()
        .map(|g| g.title.as_str())
        .or_else(|| catalog_entry.as_ref().map(|c| c.title.as_str()))
        .unwrap_or(game_id);

    if let Some(app_id) = resolve_local_steam_app_id(&state.store, source_id, game_id, title) {
        return Some(app_id);
    }

    if let Some(cat) = catalog_entry
        && let Ok(Some(manifest)) = state
            .store
            .get_manifest(source_id, game_id, &cat.version, &cat.platform)
        && let Some(app_id) = manifest.payload.metadata.external_ids.steam
        && app_id > 0
    {
        return Some(app_id);
    }

    None
}

#[tauri::command]
pub async fn get_game_news(
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
    steam_app_id: Option<u64>,
) -> Result<Vec<GameNewsItemView>, String> {
    let resolved_app_id = steam_app_id
        .filter(|&id| id > 0)
        .or_else(|| resolve_news_steam_app_id(&state, &source_id, &game_id));
    let Some(app_id) = resolved_app_id else {
        return Ok(Vec::new());
    };
    Ok(fetch_steam_game_news(app_id).await)
}

#[tauri::command]
pub async fn get_game_completion_time(
    state: State<'_, AppState>,
    title: String,
    steam_app_id: Option<u64>,
) -> Result<GameCompletionTimeView, String> {
    let resolved_app_id = steam_app_id.filter(|&id| id > 0).or_else(|| {
        let norm = normalize_game_title(title.trim());
        if norm.is_empty() {
            return None;
        }
        state
            .store
            .get_cached_metadata(&norm)
            .ok()
            .flatten()
            .and_then(|meta| meta.steam_app_id)
            .filter(|&id| id > 0)
    });
    Ok(fetch_game_completion_time(&title, resolved_app_id).await)
}

pub fn validate_game_update_input(
    download_uri: &str,
    new_version: &str,
) -> Result<(String, String), String> {
    let clean_version = new_version.trim();
    if clean_version.is_empty() {
        return Err("target version cannot be empty".to_string());
    }
    if clean_version.chars().count() > 128 || clean_version.chars().any(|c| c.is_control()) {
        return Err("target version is invalid".to_string());
    }

    let clean_uri = download_uri.trim();
    if clean_uri.is_empty() {
        return Err("download URI cannot be empty".to_string());
    }
    if clean_uri.len() > 8192 || clean_uri.chars().any(|c| c.is_control()) {
        return Err("download URI is invalid or too long".to_string());
    }

    if let Some(rest) = clean_uri.strip_prefix("magnet:?") {
        if rest.trim().is_empty() {
            return Err("magnet URI is missing query parameters".to_string());
        }
        return Ok((clean_uri.to_string(), clean_version.to_string()));
    }

    if clean_uri.starts_with("https://") || clean_uri.starts_with("http://") {
        validate_artwork_url(clean_uri)?;
        return Ok((clean_uri.to_string(), clean_version.to_string()));
    }

    if let Some(raw_node) = clean_uri.strip_prefix("iroh:") {
        let node_id = IrohNode::parse_node_id(raw_node)
            .map_err(|e| format!("invalid iroh update URI: {e}"))?;
        return Ok((format!("iroh:{node_id}"), clean_version.to_string()));
    }

    Err(
        "unsupported update download URI: expected magnet:?, https://, http://, or iroh:"
            .to_string(),
    )
}

fn pause_enabled_mods_blocking(
    store: &Store,
    source_id: &str,
    game_id: &str,
    install_dir: &Path,
) -> Vec<String> {
    let mods = match store.list_installed_mods(source_id, game_id) {
        Ok(list) => list,
        Err(err) => {
            warn!(
                game_id = %game_id,
                error = %err,
                "failed to list installed mods before game update"
            );
            return Vec::new();
        }
    };
    let mut paused = Vec::new();
    for item in mods {
        if !item.enabled {
            continue;
        }
        match opendepot_runner::mods::set_mod_enabled(install_dir, &item.mod_id, false) {
            Ok(()) => {
                if let Err(err) = store.set_mod_enabled(source_id, game_id, &item.mod_id, false) {
                    warn!(
                        game_id = %game_id,
                        mod_id = %item.mod_id,
                        error = %err,
                        "failed to persist disabled mod state before game update"
                    );
                } else {
                    paused.push(item.mod_id);
                }
            }
            Err(err) => {
                warn!(
                    game_id = %game_id,
                    mod_id = %item.mod_id,
                    error = %err,
                    "failed to pause mod before game update"
                );
            }
        }
    }
    paused
}

#[allow(clippy::too_many_arguments)]
async fn start_game_update_download(
    app: &AppHandle,
    state: &AppState,
    installed: &InstalledGameRecord,
    uri: &str,
    target_version: &str,
    install_dir: &Path,
    selected_files: Option<Vec<usize>>,
    pending: PendingGameUpdate,
) -> Result<String, String> {
    tokio::fs::create_dir_all(install_dir)
        .await
        .map_err(|e| format!("failed to prepare update directory: {e}"))?;

    let download_id = format!(
        "dl-upd-{}-{}",
        installed.game_id,
        Utc::now().timestamp_millis()
    );

    if uri.starts_with("magnet:?") {
        let engine = state.ensure_engine().await?;
        let chosen_files = if let Some(indices) = selected_files.filter(|v| !v.is_empty()) {
            Some(indices)
        } else {
            let smart_filter = state.settings.read().await.smart_repack_filter;
            if smart_filter {
                let languages = resolve_repack_languages(state, None).await;
                let lang_refs: Vec<&str> = languages.iter().map(String::as_str).collect();
                match engine
                    .inspect_magnet_files(uri, &lang_refs, Duration::from_secs(5))
                    .await
                {
                    Ok(files) if files.iter().any(|f| f.is_optional_repack) => {
                        let chosen = select_smart_repack_indices(&files, &lang_refs);
                        if chosen.is_empty() {
                            None
                        } else {
                            Some(chosen)
                        }
                    }
                    _ => None,
                }
            } else {
                None
            }
        };

        let progress = engine
            .add_magnet_with_files(uri, install_dir.to_path_buf(), Vec::new(), chosen_files)
            .await
            .map_err(|e| format!("failed to start update magnet download: {e}"))?;

        let record = DownloadRecord {
            download_id: download_id.clone(),
            source_id: installed.source_id.clone(),
            game_id: installed.game_id.clone(),
            title: installed.title.clone(),
            version: target_version.to_string(),
            platform: installed.platform.clone(),
            infohash: progress.infohash,
            state: "downloading".to_string(),
            progress_percent: progress.progress_percent,
            downloaded_bytes: progress.downloaded_bytes,
            total_bytes: progress.total_bytes,
            install_path: install_dir.to_string_lossy().to_string(),
            error_message: None,
            updated_at: Utc::now(),
        };

        state
            .store
            .upsert_download(&record)
            .map_err(|e| e.to_string())?;

        state.insert_pending_game_update(download_id.clone(), pending);

        let tracked = TrackedDownload {
            record,
            download_speed_bps: progress.download_speed_bps,
            upload_speed_bps: progress.upload_speed_bps,
            peers: progress.peers,
            connection_type: Some("internet_direct".to_string()),
            target_folder_id: None,
            external_download_key: None,
            finalizing: false,
        };
        {
            let mut guard = state.downloads.write().await;
            guard.insert(download_id.clone(), tracked);
        }

        let all_views = state.build_download_views().await;
        emit_if_window_exists(app, "downloads-updated", all_views);
        return Ok(download_id);
    }

    if uri.starts_with("https://") || uri.starts_with("http://") {
        let record = DownloadRecord {
            download_id: download_id.clone(),
            source_id: installed.source_id.clone(),
            game_id: installed.game_id.clone(),
            title: installed.title.clone(),
            version: target_version.to_string(),
            platform: installed.platform.clone(),
            infohash: format!("http:{uri}"),
            state: "downloading".to_string(),
            progress_percent: 0.0,
            downloaded_bytes: 0,
            total_bytes: 0,
            install_path: install_dir.to_string_lossy().to_string(),
            error_message: None,
            updated_at: Utc::now(),
        };

        state
            .store
            .upsert_download(&record)
            .map_err(|e| e.to_string())?;

        state.insert_pending_game_update(download_id.clone(), pending);

        let tracked = TrackedDownload {
            record: record.clone(),
            download_speed_bps: 0,
            upload_speed_bps: 0,
            peers: 1,
            connection_type: Some("http_seed".to_string()),
            target_folder_id: None,
            external_download_key: None,
            finalizing: false,
        };
        {
            let mut guard = state.downloads.write().await;
            guard.insert(download_id.clone(), tracked);
        }

        spawn_http_external_download(app.clone(), uri.to_string(), record, None).await;

        let all_views = state.build_download_views().await;
        emit_if_window_exists(app, "downloads-updated", all_views);
        return Ok(download_id);
    }

    if let Some(raw_node_id) = uri.strip_prefix("iroh:") {
        let node_id = IrohNode::parse_node_id(raw_node_id)
            .map_err(|e| format!("invalid iroh update URI: {e}"))?;
        let iroh_node = state.ensure_iroh_node().await?;
        let manifest = state
            .store
            .get_manifest(
                &installed.source_id,
                &installed.game_id,
                target_version,
                &installed.platform,
            )
            .ok()
            .flatten()
            .unwrap_or_else(|| ManifestDocument {
                payload: ManifestPayload {
                    schema_version: SCHEMA_VERSION,
                    source_id: installed.source_id.clone(),
                    game_id: installed.game_id.clone(),
                    title: installed.title.clone(),
                    version: target_version.to_string(),
                    platform: installed.platform.clone(),
                    release_date: Utc::now(),
                    metadata: GameMetadata {
                        summary: String::new(),
                        genres: Vec::new(),
                        license: "External".to_string(),
                        external_ids: ExternalIds {
                            igdb: None,
                            steam: None,
                        },
                        cover_url: None,
                        hero_url: None,
                        logo_url: None,
                    },
                    distribution: DistributionInfo {
                        protocol: "iroh".to_string(),
                        infohash_v1: None,
                        infohash_v2: None,
                        torrent_url: None,
                        magnet_uri: None,
                        iroh_node_id: Some(node_id.clone()),
                        web_seeds: Vec::new(),
                        total_size_bytes: installed.size_bytes,
                        critical_files: Vec::new(),
                        files_manifest: Vec::new(),
                    },
                    launch: LaunchConfig {
                        executable: "game.exe".to_string(),
                        args: Vec::new(),
                        working_dir: ".".to_string(),
                        env: BTreeMap::new(),
                        prerequisites: Vec::new(),
                        linux_compat: None,
                        save_paths: Vec::new(),
                    },
                    mods: Vec::new(),
                },
                attestations: Vec::new(),
            });

        let revocations = state
            .store
            .get_revocations(&installed.source_id)
            .ok()
            .flatten();

        let record = DownloadRecord {
            download_id: download_id.clone(),
            source_id: installed.source_id.clone(),
            game_id: installed.game_id.clone(),
            title: installed.title.clone(),
            version: target_version.to_string(),
            platform: installed.platform.clone(),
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

        state.insert_pending_game_update(download_id.clone(), pending);

        let initial_conn = Some(map_connection_type(
            &iroh_node.connection_kind_for_peer(&node_id),
        ));
        let tracked = TrackedDownload {
            record: record.clone(),
            download_speed_bps: 0,
            upload_speed_bps: 0,
            peers: 1,
            connection_type: initial_conn,
            target_folder_id: None,
            external_download_key: None,
            finalizing: false,
        };
        {
            let mut guard = state.downloads.write().await;
            guard.insert(download_id.clone(), tracked);
        }

        spawn_iroh_download(
            app.clone(),
            iroh_node,
            vec![node_id],
            record,
            manifest,
            revocations,
            Vec::new(),
            true,
        )
        .await;

        let all_views = state.build_download_views().await;
        emit_if_window_exists(app, "downloads-updated", all_views);
        return Ok(download_id);
    }

    Err("unsupported update download URI scheme".to_string())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn start_game_update(
    app: AppHandle,
    state: State<'_, AppState>,
    game_id: String,
    download_uri: String,
    new_version: String,
    source_id: Option<String>,
    source_name: Option<String>,
    target_dir: Option<String>,
    selected_files: Option<Vec<usize>>,
) -> Result<GameUpdateStartResult, String> {
    let clean_game_id = game_id.trim();
    if clean_game_id.is_empty() {
        return Err("game_id cannot be empty".to_string());
    }

    let installed = {
        let by_source = source_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(|sid| {
                state
                    .store
                    .get_installed_game(sid, clean_game_id)
                    .ok()
                    .flatten()
            });
        match by_source {
            Some(found) => found,
            None => state
                .store
                .list_installed_games()
                .map_err(|e| e.to_string())?
                .into_iter()
                .find(|g| g.game_id == clean_game_id)
                .ok_or_else(|| format!("game is not installed: {clean_game_id}"))?,
        }
    };

    let (clean_uri, clean_version) = validate_game_update_input(&download_uri, &new_version)?;
    let existing_install_dir = expand_tilde_path(&installed.install_path);
    let effective_install_dir = target_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(expand_tilde_path)
        .unwrap_or_else(|| existing_install_dir.clone());

    let previous_version = installed.version.clone();

    emit_game_update_progress(
        &app,
        &installed.game_id,
        "backup_saves",
        "Backing up save files before update",
    );

    let saves_backed_up = {
        let save_dir =
            resolve_save_dir_for_game(&state.store, &installed.source_id, &installed.game_id);
        if let Some(dir) = save_dir
            && dir.is_dir()
        {
            let device_id = state
                .local_host
                .iroh_node_id()
                .unwrap_or_else(|| hex::encode(state.social_signing_key.verifying_key().to_bytes()));
            let device_name = {
                let guard = state.social_store.lock().await;
                guard.self_profile().display_name.clone()
            };
            let gid = installed.game_id.clone();
            let backup_root = state.saves_backup_dir.clone();
            match tokio::task::spawn_blocking(move || {
                let snap = create_save_snapshot(&gid, &dir, &device_id, &device_name)
                    .map_err(|e| e.to_string())?;
                if snap.meta.file_count == 0 {
                    return Ok::<bool, String>(false);
                }
                store_rolling_backup(&backup_root, &gid, &snap, DEFAULT_MAX_BACKUPS)
                    .map_err(|e| e.to_string())?;
                Ok(true)
            })
            .await
            {
                Ok(Ok(backed_up)) => backed_up,
                Ok(Err(err)) => {
                    warn!(
                        game_id = %installed.game_id,
                        error = %err,
                        "pre-update save backup skipped"
                    );
                    false
                }
                Err(err) => {
                    warn!(
                        game_id = %installed.game_id,
                        error = %err,
                        "pre-update save backup task failed"
                    );
                    false
                }
            }
        } else {
            false
        }
    };

    emit_game_update_progress(
        &app,
        &installed.game_id,
        "pause_mods",
        "Pausing enabled local mods before update",
    );

    let paused_mod_ids = {
        let store = Arc::clone(&state.store);
        let sid = installed.source_id.clone();
        let gid = installed.game_id.clone();
        let dir = existing_install_dir.clone();
        tokio::task::spawn_blocking(move || pause_enabled_mods_blocking(&store, &sid, &gid, &dir))
            .await
            .unwrap_or_default()
    };

    let pending = PendingGameUpdate {
        source_id: installed.source_id.clone(),
        game_id: installed.game_id.clone(),
        install_dir: effective_install_dir.to_string_lossy().to_string(),
        mods_install_dir: existing_install_dir.to_string_lossy().to_string(),
        target_version: clean_version.clone(),
        paused_mod_ids: paused_mod_ids.clone(),
    };

    let download_id = match start_game_update_download(
        &app,
        &state,
        &installed,
        &clean_uri,
        &clean_version,
        &effective_install_dir,
        selected_files,
        pending.clone(),
    )
    .await
    {
        Ok(id) => id,
        Err(err) => {
            state
                .restore_mods_and_emit_failed(
                    &app,
                    &pending,
                    &format!("Failed to start update download: {err}"),
                )
                .await;
            return Err(err);
        }
    };

    let download_msg = match source_name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) => format!("Downloading update {clean_version} from {name}"),
        None => format!("Downloading update {clean_version}"),
    };
    emit_game_update_progress(&app, &installed.game_id, "downloading", download_msg);

    Ok(GameUpdateStartResult {
        download_id,
        game_id: installed.game_id,
        previous_version,
        target_version: clean_version,
        saves_backed_up,
        mods_paused_count: paused_mod_ids.len() as u32,
        paused_mod_ids,
    })
}

#[tauri::command]
pub async fn take_pending_deep_links(
    state: State<'_, AppState>,
) -> Result<Vec<DeepLinkPayloadView>, String> {
    Ok(state.take_pending_deep_links())
}

pub fn reputation_badge_for_score(trust_score: u8) -> &'static str {
    if trust_score >= 80 {
        "excellent"
    } else if trust_score >= 55 {
        "good"
    } else if trust_score >= 30 {
        "caution"
    } else {
        "unverified"
    }
}

pub fn score_external_source(
    total_releases: usize,
    fresh_releases_90d: usize,
    valid_uri_releases: usize,
    last_sync_ok: bool,
) -> (u8, u8) {
    if total_releases == 0 {
        let score = if last_sync_ok { 20 } else { 0 };
        return (0, score);
    }

    let healthy_ratio = (valid_uri_releases as f64 / total_releases as f64).clamp(0.0, 1.0);
    let healthy_ratio_pct = (healthy_ratio * 100.0).round() as u8;

    let sync_pts: u8 = if last_sync_ok { 35 } else { 0 };
    let uri_pts: u8 = (healthy_ratio * 35.0).round() as u8;
    let fresh_ratio = (fresh_releases_90d as f64 / total_releases as f64).clamp(0.0, 1.0);
    let fresh_pts: u8 = (fresh_ratio * 20.0).round() as u8;
    let catalog_bonus: u8 = if total_releases >= 25 {
        10
    } else if total_releases >= 5 {
        7
    } else {
        5
    };

    let trust_score = sync_pts
        .saturating_add(uri_pts)
        .saturating_add(fresh_pts)
        .saturating_add(catalog_bonus)
        .min(100);
    (healthy_ratio_pct, trust_score)
}

pub fn score_peerdeck_source(
    total_releases: usize,
    fresh_releases_90d: usize,
    verified_releases: usize,
    ed25519_verified: bool,
    last_sync_ok: bool,
    swarm_peers_count: usize,
) -> (u8, u8) {
    let healthy_ratio_pct = if total_releases == 0 {
        if ed25519_verified && last_sync_ok {
            100
        } else {
            0
        }
    } else {
        ((verified_releases as f64 / total_releases as f64).clamp(0.0, 1.0) * 100.0).round() as u8
    };

    let trust_score = if ed25519_verified && last_sync_ok {
        let verified_bonus = ((healthy_ratio_pct as f64 / 100.0) * 8.0).round() as u8;
        let fresh_bonus = if total_releases > 0 {
            ((fresh_releases_90d as f64 / total_releases as f64).clamp(0.0, 1.0) * 4.0).round()
                as u8
        } else {
            0
        };
        let swarm_bonus = swarm_peers_count.min(3) as u8;
        85u8.saturating_add(verified_bonus)
            .saturating_add(fresh_bonus)
            .saturating_add(swarm_bonus)
            .min(100)
    } else if ed25519_verified {
        let verified_bonus = ((healthy_ratio_pct as f64 / 100.0) * 15.0).round() as u8;
        55u8.saturating_add(verified_bonus).min(79)
    } else {
        let base = if last_sync_ok { 25u8 } else { 10u8 };
        let verified_bonus = ((healthy_ratio_pct as f64 / 100.0) * 20.0).round() as u8;
        base.saturating_add(verified_bonus).min(54)
    };

    (healthy_ratio_pct, trust_score)
}

pub fn build_source_reputation_report<F>(
    store: &Store,
    has_sync_error: F,
    now: chrono::DateTime<Utc>,
) -> Result<Vec<SourceReputationView>, String>
where
    F: Fn(&str) -> bool,
{
    let native_sources = store.list_sources().map_err(|e| e.to_string())?;
    let external_sources = store.list_external_sources().map_err(|e| e.to_string())?;
    let mut report = Vec::with_capacity(native_sources.len() + external_sources.len());

    for source in native_sources {
        let stats = store
            .get_native_source_health_stats(&source.source_id, now)
            .map_err(|e| e.to_string())?;
        let ed25519_verified = verify_source(&source.document, None, None, now).is_ok();
        let last_sync_ok = !has_sync_error(&source.source_id)
            && source.sync_state.last_synced_at.is_some()
            && source.document.payload.expires_at > now;
        let (healthy_ratio_pct, trust_score) = score_peerdeck_source(
            stats.total_releases,
            stats.fresh_releases_90d,
            stats.verified_releases,
            ed25519_verified,
            last_sync_ok,
            stats.swarm_peers_count,
        );
        let avg_seeders = if stats.swarm_peers_count > 0 {
            Some(stats.swarm_peers_count as u32)
        } else {
            None
        };
        report.push(SourceReputationView {
            source_id: source.source_id,
            source_name: source.name,
            source_kind: "peerdeck".to_string(),
            total_releases: stats.total_releases,
            fresh_releases_90d: stats.fresh_releases_90d,
            healthy_ratio_pct,
            avg_seeders,
            last_sync_ok,
            trust_score,
            badge: reputation_badge_for_score(trust_score).to_string(),
        });
    }

    for ext in external_sources {
        let stats = store
            .get_external_source_health_stats(&ext.source_id, now)
            .map_err(|e| e.to_string())?;
        let last_sync_ok = !has_sync_error(&ext.source_id);
        let (healthy_ratio_pct, trust_score) = score_external_source(
            stats.total_releases,
            stats.fresh_releases_90d,
            stats.valid_uri_releases,
            last_sync_ok,
        );
        report.push(SourceReputationView {
            source_id: ext.source_id,
            source_name: ext.name,
            source_kind: "external_json".to_string(),
            total_releases: stats.total_releases,
            fresh_releases_90d: stats.fresh_releases_90d,
            healthy_ratio_pct,
            avg_seeders: None,
            last_sync_ok,
            trust_score,
            badge: reputation_badge_for_score(trust_score).to_string(),
        });
    }

    report.sort_by(|a, b| {
        b.trust_score
            .cmp(&a.trust_score)
            .then_with(|| a.source_name.to_lowercase().cmp(&b.source_name.to_lowercase()))
            .then_with(|| a.source_id.cmp(&b.source_id))
    });

    Ok(report)
}

#[tauri::command]
pub async fn get_source_reputation_report(
    state: State<'_, AppState>,
) -> Result<Vec<SourceReputationView>, String> {
    let store = Arc::clone(&state.store);
    let sync_errors = state.snapshot_source_sync_errors();
    tokio::task::spawn_blocking(move || {
        build_source_reputation_report(&store, |sid| sync_errors.contains(sid), Utc::now())
    })
    .await
    .map_err(|e| format!("source reputation task failed: {e}"))?
}

#[tauri::command]
pub async fn list_activity_feed(
    state: State<'_, AppState>,
    limit: Option<u32>,
) -> Result<Vec<ActivityFeedItemView>, String> {
    let effective_limit = limit.unwrap_or(30) as usize;
    let store = Arc::clone(&state.store);
    let records = tokio::task::spawn_blocking(move || store.list_activity_events(effective_limit))
        .await
        .map_err(|e| format!("activity feed query task failed: {e}"))?
        .map_err(|e| format!("failed to load activity feed: {e}"))?;

    Ok(records
        .into_iter()
        .map(|rec| ActivityFeedItemView {
            id: rec.id,
            event_kind: rec.event_kind,
            game_id: rec.game_id,
            game_title: rec.game_title,
            detail: rec.detail,
            created_at: rec.created_at,
        })
        .collect())
}

#[tauri::command]
pub async fn list_game_sessions(
    state: State<'_, AppState>,
    game_id: Option<String>,
    limit: Option<u32>,
) -> Result<GameSessionHistoryView, String> {
    let effective_limit = limit.unwrap_or(20) as usize;
    let store = Arc::clone(&state.store);
    let summary = tokio::task::spawn_blocking(move || {
        store.list_game_sessions(game_id.as_deref(), effective_limit)
    })
    .await
    .map_err(|e| format!("game session history query task failed: {e}"))?
    .map_err(|e| format!("failed to load game session history: {e}"))?;

    Ok(GameSessionHistoryView {
        sessions: summary
            .sessions
            .into_iter()
            .map(|rec| PlaySessionRecordView {
                id: rec.id,
                game_id: rec.game_id,
                game_title: rec.game_title,
                started_at: rec.started_at,
                ended_at: rec.ended_at,
                duration_seconds: rec.duration_seconds,
            })
            .collect(),
        total_sessions: summary.total_sessions,
        average_session_seconds: summary.average_session_seconds,
        longest_session_seconds: summary.longest_session_seconds,
    })
}

#[tauri::command]
pub async fn get_network_diagnostics(
    state: State<'_, AppState>,
) -> Result<NetworkDiagnosticsView, String> {
    let maybe_node = state.iroh.lock().await.clone();
    let (node_id, iroh_online, nat_mode, relay_url, active_upload_count, total_uploaded_bytes) =
        if let Some(node) = maybe_node {
            let (relay, nat) = node.diagnostics_summary();
            let uploads = node.active_upload_peers().await;
            let unique_upload_peers: HashSet<String> =
                uploads.into_iter().map(|u| u.peer_node_id).collect();
            (
                node.node_id(),
                true,
                nat,
                relay,
                unique_upload_peers.len(),
                node.total_bytes_uploaded(),
            )
        } else {
            let fallback_id = state
                .local_host
                .iroh_node_id()
                .unwrap_or_else(|| hex::encode(state.social_signing_key.verifying_key().to_bytes()));
            (fallback_id, false, "offline".to_string(), None, 0, 0)
        };

    let lan_discovery_active = state.lan_discovery.is_active();
    let lan_peers_count = state.lan_discovery.list_peers().await.len() as u32;

    let store_clone = Arc::clone(&state.store);
    let (connected_sources_count, external_sources_count, persisted_downloads) =
        tokio::task::spawn_blocking(move || {
            let native_count = store_clone
                .list_sources()
                .map(|v| v.len() as u32)
                .unwrap_or(0);
            let ext_count = store_clone
                .list_external_sources()
                .map(|v| v.len() as u32)
                .unwrap_or(0);
            let dls = store_clone.list_downloads().unwrap_or_default();
            (native_count, ext_count, dls)
        })
        .await
        .map_err(|e| format!("network diagnostics store task failed: {e}"))?;

    let mut downloaded_by_id: HashMap<String, u64> = HashMap::new();
    for rec in persisted_downloads {
        downloaded_by_id.insert(rec.download_id, rec.downloaded_bytes);
    }

    let mut active_download_peers: usize = 0;
    {
        let guard = state.downloads.read().await;
        for (id, tracked) in guard.iter() {
            let entry = downloaded_by_id.entry(id.clone()).or_insert(0);
            *entry = (*entry).max(tracked.record.downloaded_bytes);
            if matches!(
                tracked.record.state.as_str(),
                "downloading" | "seeding" | "verifying" | "installing"
            ) {
                active_download_peers = active_download_peers.saturating_add(tracked.peers);
            }
        }
    }

    let total_downloaded_bytes: u64 = downloaded_by_id
        .values()
        .copied()
        .fold(0u64, u64::saturating_add);
    let active_swarm_peers =
        active_download_peers.saturating_add(active_upload_count).min(u32::MAX as usize) as u32;

    let (tracker_probe_ok, tracker_probe_ms) = state
        .last_tracker_probe
        .lock()
        .ok()
        .and_then(|guard| *guard)
        .map(|(ok, ms)| (Some(ok), ms))
        .unwrap_or((None, None));

    Ok(NetworkDiagnosticsView {
        node_id,
        iroh_online,
        nat_mode,
        relay_url,
        lan_discovery_active,
        lan_peers_count,
        active_swarm_peers,
        connected_sources_count,
        external_sources_count,
        total_downloaded_bytes,
        total_uploaded_bytes,
        tracker_probe_ok,
        tracker_probe_ms,
    })
}

async fn probe_udp_tracker_connect(host_port: &str, timeout: Duration) -> (bool, Option<u64>) {
    let started = Instant::now();
    let work = async {
        let mut addrs = tokio::net::lookup_host(host_port).await.ok()?;
        let target: SocketAddr = addrs.next()?;
        let bind_addr = if target.is_ipv6() {
            "[::]:0"
        } else {
            "0.0.0.0:0"
        };
        let socket = tokio::net::UdpSocket::bind(bind_addr).await.ok()?;
        socket.connect(target).await.ok()?;

        let tx_id: u32 = (Utc::now().timestamp_subsec_nanos() ^ std::process::id()).max(1);
        let mut req = [0u8; 16];
        req[0..8].copy_from_slice(&0x0000_0417_2710_1980u64.to_be_bytes());
        req[8..12].copy_from_slice(&0u32.to_be_bytes());
        req[12..16].copy_from_slice(&tx_id.to_be_bytes());

        socket.send(&req).await.ok()?;

        let mut resp = [0u8; 32];
        let n = socket.recv(&mut resp).await.ok()?;
        if n < 16 {
            return None;
        }
        let action = u32::from_be_bytes([resp[0], resp[1], resp[2], resp[3]]);
        let resp_tx = u32::from_be_bytes([resp[4], resp[5], resp[6], resp[7]]);
        if action == 0 && resp_tx == tx_id {
            Some(started.elapsed().as_millis() as u64)
        } else {
            None
        }
    };

    match tokio::time::timeout(timeout, work).await {
        Ok(Some(ms)) => (true, Some(ms)),
        _ => (false, None),
    }
}

async fn probe_https_metadata_head(url: &str, timeout: Duration) -> (bool, Option<u64>) {
    let started = Instant::now();
    let Ok(client) = reqwest::Client::builder()
        .user_agent("PeerDeck/2.2")
        .connect_timeout(timeout)
        .timeout(timeout)
        .build()
    else {
        return (false, None);
    };

    match tokio::time::timeout(timeout, client.head(url).send()).await {
        Ok(Ok(resp)) if !resp.status().is_server_error() => {
            (true, Some(started.elapsed().as_millis() as u64))
        }
        _ => (false, None),
    }
}

#[tauri::command]
pub async fn run_network_reachability_probe(
    state: State<'_, AppState>,
) -> Result<NetworkProbeResultView, String> {
    let probe_timeout = Duration::from_millis(2500);
    let iroh_ready = state.iroh.lock().await.is_some();
    let lan_udp_ready = state.lan_discovery.is_active();

    let ((udp_tracker_ok, udp_tracker_ms), (https_metadata_ok, https_metadata_ms)) = tokio::join!(
        probe_udp_tracker_connect("tracker.opentrackr.org:1337", probe_timeout),
        probe_https_metadata_head("https://store.steampowered.com", probe_timeout),
    );

    if let Ok(mut guard) = state.last_tracker_probe.lock() {
        *guard = Some((udp_tracker_ok, udp_tracker_ms));
    }

    Ok(NetworkProbeResultView {
        iroh_ready,
        lan_udp_ready,
        udp_tracker_ok,
        udp_tracker_ms,
        https_metadata_ok,
        https_metadata_ms,
        checked_at: Utc::now().to_rfc3339(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_export_excludes_private_keys_and_import_rejects_oversized_payloads() {
        let store = Store::open_in_memory().unwrap();
        store
            .upsert_external_source(&ExternalSourceRecord {
                source_id: "ext-demo001".to_string(),
                name: "Demo Feed".to_string(),
                url: "https://example.org/feed.json".to_string(),
                entry_count: 10,
                last_synced_at: Utc::now(),
            })
            .unwrap();
        store
            .upsert_external_source(&ExternalSourceRecord {
                source_id: "ext-local001".to_string(),
                name: "Local Feed".to_string(),
                url: "local://ext-local001".to_string(),
                entry_count: 3,
                last_synced_at: Utc::now(),
            })
            .unwrap();
        store
            .upsert_game_properties(&GamePropertiesRecord {
                source_id: "src-local".to_string(),
                game_id: "celeste".to_string(),
                launch_args: "--fullscreen".to_string(),
                favorite: true,
                collections: vec!["Favorites".to_string()],
                note_markdown: "Great platformer".to_string(),
                ..Default::default()
            })
            .unwrap();

        let settings = AppSettings {
            install_dir: "/games".to_string(),
            auto_capture_souvenirs: true,
            steamgriddb_api_key: Some("super-secret-sgdb-token".to_string()),
            ..AppSettings::default()
        };

        let exported = build_backup_json_from_store(&store, &settings, Some("node-public-id"))
            .unwrap();
        assert!(!exported.contains("private_key"));
        assert!(!exported.contains("signing_key"));
        assert!(!exported.contains("secret_key"));
        assert!(!exported.contains("iroh.key"));
        assert!(!exported.contains("super-secret-sgdb-token"));
        assert!(!exported.contains("local://ext-local001"));
        assert!(exported.contains("\"schema_version\": 2"));
        assert!(exported.contains("https://example.org/feed.json"));
        assert!(exported.contains("celeste"));

        let oversized = "x".repeat(MAX_BACKUP_JSON_BYTES + 1);
        let err = parse_and_restore_backup_local(&store, &oversized).unwrap_err();
        assert!(err.contains("exceeds maximum size"));

        let target_store = Store::open_in_memory().unwrap();
        let (parsed_doc, restored_props, wishlist_imported) =
            parse_and_restore_backup_local(&target_store, &exported).unwrap();
        assert_eq!(resolve_backup_schema_version(&parsed_doc).unwrap(), 2);
        assert_eq!(restored_props, 1);
        assert_eq!(wishlist_imported, 0);
        let restored = target_store
            .get_game_properties("src-local", "celeste")
            .unwrap()
            .unwrap();
        assert_eq!(restored.launch_args, "--fullscreen");
        assert!(restored.favorite);
        assert_eq!(restored.collections, vec!["Favorites".to_string()]);
    }

    #[test]
    fn backup_import_skips_unsafe_property_ids() {
        let store = Store::open_in_memory().unwrap();
        let malicious = serde_json::json!({
            "version": 1,
            "exported_at": "2026-01-01T00:00:00Z",
            "settings": null,
            "peerdeck_sources": [],
            "external_sources": [],
            "game_properties": [
                {
                    "source_id": "../escape",
                    "game_id": "bad",
                    "launch_args": "",
                    "env": {},
                    "favorite": false,
                    "hidden": false,
                    "collections": [],
                    "note_markdown": ""
                },
                {
                    "source_id": "src-ok",
                    "game_id": "good-game",
                    "launch_args": "-novid",
                    "env": {},
                    "favorite": true,
                    "hidden": false,
                    "collections": [],
                    "note_markdown": ""
                }
            ]
        })
        .to_string();

        let (_, restored, _) = parse_and_restore_backup_local(&store, &malicious).unwrap();
        assert_eq!(restored, 1);
        assert!(
            store
                .get_game_properties("../escape", "bad")
                .unwrap()
                .is_none()
        );
        assert!(
            store
                .get_game_properties("src-ok", "good-game")
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn backup_v2_roundtrip_restores_wishlist_properties_schedule_and_external_urls() {
        let store = Store::open_in_memory().unwrap();
        let now = Utc::now();

        store
            .upsert_wishlist(&WishlistEntryRecord {
                normalized_title: "hollow knight".to_string(),
                title: "Hollow Knight".to_string(),
                cover_url: Some("https://cdn.example.com/hk.jpg".to_string()),
                steam_app_id: Some(367520),
                added_at: now,
            })
            .unwrap();
        store
            .upsert_wishlist(&WishlistEntryRecord {
                normalized_title: "hades".to_string(),
                title: "Hades".to_string(),
                cover_url: None,
                steam_app_id: Some(1145360),
                added_at: now,
            })
            .unwrap();

        let mut env_map = BTreeMap::new();
        env_map.insert("DXVK_HUD".to_string(), "fps".to_string());
        store
            .upsert_game_properties(&GamePropertiesRecord {
                source_id: "src-curated".to_string(),
                game_id: "elden-ring".to_string(),
                launch_args: "--offline".to_string(),
                env: env_map.clone(),
                favorite: true,
                collections: vec!["RPG".to_string(), "Co-op".to_string()],
                note_markdown: "Finished DLC".to_string(),
                moonlight_app_name: Some("Elden Ring Desktop".to_string()),
                play_status: "completed".to_string(),
                personal_rating: 5,
                ..Default::default()
            })
            .unwrap();

        store
            .upsert_external_source(&ExternalSourceRecord {
                source_id: "ext-https".to_string(),
                name: "Curated JSON".to_string(),
                url: "https://feeds.example.org/games.json".to_string(),
                entry_count: 50,
                last_synced_at: now,
            })
            .unwrap();
        store
            .upsert_external_source(&ExternalSourceRecord {
                source_id: "ext-local".to_string(),
                name: "Local Import".to_string(),
                url: "local://ext-local".to_string(),
                entry_count: 5,
                last_synced_at: now,
            })
            .unwrap();

        let exported_settings = AppSettings {
            install_dir: "/portable/games".to_string(),
            steamgriddb_api_key: Some("do-not-export-secret".to_string()),
            download_schedule: DownloadScheduleSettings {
                schedule_enabled: true,
                start_hour: 1,
                end_hour: 7,
                off_peak_download_kbps: 2048,
                pause_on_battery: true,
                after_queue_action: "sleep".to_string(),
            },
            default_moonlight_host: "192.168.1.42".to_string(),
            max_seeding_ratio: 2.5,
            auto_sync_saves_on_exit: false,
            controller_glyph_style: "nintendo".to_string(),
            gamepad_deadzone: 0.32,
            gamepad_swap_confirm_cancel: true,
            ..AppSettings::default()
        };

        let exported =
            build_backup_json_from_store(&store, &exported_settings, Some("node-pub-1")).unwrap();
        assert!(exported.contains("\"schema_version\": 2"));
        assert!(exported.contains("\"normalized_key\": \"hollow knight\""));
        assert!(exported.contains("\"external_source_urls\""));
        assert!(exported.contains("https://feeds.example.org/games.json"));
        assert!(!exported.contains("local://ext-local"));
        assert!(!exported.contains("do-not-export-secret"));

        let target_store = Store::open_in_memory().unwrap();
        let (doc, props_restored, wishlist_imported) =
            parse_and_restore_backup_local(&target_store, &exported).unwrap();
        assert_eq!(resolve_backup_schema_version(&doc).unwrap(), 2);
        assert_eq!(props_restored, 1);
        assert_eq!(wishlist_imported, 2);

        let restored_wishlist = target_store.list_wishlist().unwrap();
        assert_eq!(restored_wishlist.len(), 2);
        let hk = restored_wishlist
            .iter()
            .find(|w| w.normalized_title == "hollow knight")
            .unwrap();
        assert_eq!(hk.title, "Hollow Knight");
        assert_eq!(hk.steam_app_id, Some(367520));
        assert_eq!(hk.cover_url.as_deref(), Some("https://cdn.example.com/hk.jpg"));

        let restored_prop = target_store
            .get_game_properties("src-curated", "elden-ring")
            .unwrap()
            .unwrap();
        assert_eq!(restored_prop.play_status, "completed");
        assert_eq!(restored_prop.personal_rating, 5);
        assert_eq!(
            restored_prop.moonlight_app_name.as_deref(),
            Some("Elden Ring Desktop")
        );
        assert_eq!(restored_prop.launch_args, "--offline");
        assert_eq!(restored_prop.env, env_map);
        assert_eq!(restored_prop.collections, vec!["RPG", "Co-op"]);
        assert_eq!(restored_prop.note_markdown, "Finished DLC");
        assert!(restored_prop.favorite);

        let current_settings = AppSettings {
            install_dir: "/current/games".to_string(),
            steamgriddb_api_key: Some("existing-local-secret".to_string()),
            ..AppSettings::default()
        };
        let merged = merge_restored_settings(&current_settings, &doc).unwrap();
        assert_eq!(
            merged.steamgriddb_api_key.as_deref(),
            Some("existing-local-secret")
        );
        assert!(merged.download_schedule.schedule_enabled);
        assert_eq!(merged.download_schedule.start_hour, 1);
        assert_eq!(merged.download_schedule.end_hour, 7);
        assert_eq!(merged.download_schedule.off_peak_download_kbps, 2048);
        assert!(merged.download_schedule.pause_on_battery);
        assert_eq!(merged.download_schedule.after_queue_action, "sleep");
        assert_eq!(merged.default_moonlight_host, "192.168.1.42");
        assert_eq!(merged.max_seeding_ratio, 2.5);
        assert!(!merged.auto_sync_saves_on_exit);
        assert_eq!(merged.controller_glyph_style, "nintendo");
        assert!((merged.gamepad_deadzone - 0.32).abs() < 1e-6);
        assert!(merged.gamepad_swap_confirm_cancel);

        let mut noisy_doc = doc.clone();
        noisy_doc.external_source_urls = vec![
            "http://127.0.0.1/ssrf.json".to_string(),
            "http://169.254.169.254/latest/meta-data".to_string(),
            "http://192.168.1.10/lan.json".to_string(),
            "local://skip-me".to_string(),
            "file:///etc/passwd".to_string(),
        ];
        for idx in 0..65 {
            noisy_doc
                .external_source_urls
                .push(format!("https://mirror{idx}.example.org/feed.json"));
        }
        let valid_urls = collect_valid_backup_external_urls(&noisy_doc, &HashSet::new());
        assert_eq!(valid_urls.len(), MAX_BACKUP_EXTERNAL_SOURCE_URLS);
        assert!(valid_urls.iter().all(|u| u.starts_with("https://mirror")));
    }

    #[test]
    fn backup_v1_legacy_import_compat_and_property_sanitization() {
        let store = Store::open_in_memory().unwrap();
        let legacy_v1 = serde_json::json!({
            "version": 1,
            "exported_at": "2025-12-01T00:00:00Z",
            "settings": {
                "install_dir": "",
                "seed_after_download": true,
                "upload_limit_kbps": 2048,
                "unload_webview_on_close": true,
                "prefer_dht_fallback": true
            },
            "peerdeck_sources": [],
            "external_sources": [
                { "name": "Legacy Feed", "url": "https://legacy.example.org/source.json" },
                { "name": "Unsafe Feed", "url": "http://127.0.0.1:8080/internal.json" }
            ],
            "game_properties": [
                {
                    "source_id": "src-legacy",
                    "game_id": "portal-2",
                    "launch_args": "-console",
                    "env": {},
                    "favorite": true,
                    "hidden": false,
                    "collections": ["Classics"],
                    "note_markdown": "Still great",
                    "play_status": "not-a-valid-status",
                    "personal_rating": 99,
                    "moonlight_app_name": "Bad\nName"
                }
            ]
        })
        .to_string();

        let (doc, restored_props, wishlist_imported) =
            parse_and_restore_backup_local(&store, &legacy_v1).unwrap();
        assert_eq!(resolve_backup_schema_version(&doc).unwrap(), 1);
        assert_eq!(restored_props, 1);
        assert_eq!(wishlist_imported, 0);

        let prop = store
            .get_game_properties("src-legacy", "portal-2")
            .unwrap()
            .unwrap();
        assert_eq!(prop.play_status, "");
        assert_eq!(prop.personal_rating, 5);
        assert_eq!(prop.moonlight_app_name, None);
        assert!(prop.favorite);

        let current_settings = AppSettings {
            install_dir: "/keep-existing-dir".to_string(),
            steamgriddb_api_key: Some("keep-my-key".to_string()),
            ..AppSettings::default()
        };
        let merged = merge_restored_settings(&current_settings, &doc).unwrap();
        assert_eq!(merged.install_dir, "/keep-existing-dir");
        assert_eq!(merged.steamgriddb_api_key.as_deref(), Some("keep-my-key"));
        assert!(merged.auto_sync_saves_on_exit);
        assert_eq!(merged.controller_glyph_style, "auto");
        assert!((merged.gamepad_deadzone - 0.24).abs() < 1e-6);
        assert!(!merged.gamepad_swap_confirm_cancel);

        let valid_ext = collect_valid_backup_external_urls(&doc, &HashSet::new());
        assert_eq!(
            valid_ext,
            vec!["https://legacy.example.org/source.json".to_string()]
        );
    }

    #[test]
    fn validates_local_torrent_file_size_and_type() {
        let base = std::env::temp_dir().join(format!(
            "peerdeck-torrent-validate-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let missing = base.join("does-not-exist.torrent");
        assert!(read_validated_local_torrent_bytes(missing.to_str().unwrap()).is_err());

        let valid = base.join("valid.torrent");
        std::fs::write(&valid, b"d8:announce0:e").unwrap();
        let bytes = read_validated_local_torrent_bytes(valid.to_str().unwrap()).unwrap();
        assert_eq!(bytes, b"d8:announce0:e");

        let oversized = base.join("oversized.torrent");
        let file = std::fs::File::create(&oversized).unwrap();
        file.set_len((MAX_TORRENT_FILE_BYTES as u64) + 1).unwrap();
        drop(file);
        let err = read_validated_local_torrent_bytes(oversized.to_str().unwrap()).unwrap_err();
        assert!(err.contains("exceeds maximum"));

        #[cfg(unix)]
        {
            let link = base.join("link.torrent");
            std::os::unix::fs::symlink(&valid, &link).unwrap();
            let err = read_validated_local_torrent_bytes(link.to_str().unwrap()).unwrap_err();
            assert!(err.contains("symlinks"));
        }

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn validates_game_update_uri_and_version_safely() {
        let (uri, ver) = validate_game_update_input(
            "  magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567  ",
            "  v2.1.0  ",
        )
        .unwrap();
        assert_eq!(
            uri,
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567"
        );
        assert_eq!(ver, "v2.1.0");

        let (https_uri, https_ver) = validate_game_update_input(
            "https://cdn.example.org/releases/game-v2.zip",
            "2.0.1",
        )
        .unwrap();
        assert_eq!(https_uri, "https://cdn.example.org/releases/game-v2.zip");
        assert_eq!(https_ver, "2.0.1");

        assert!(validate_game_update_input("https://cdn.example.org/g.zip", "   ").is_err());
        assert!(validate_game_update_input("http://127.0.0.1:8080/patch.zip", "1.2").is_err());
        assert!(validate_game_update_input("http://169.254.169.254/latest", "1.2").is_err());
        assert!(validate_game_update_input("file:///etc/passwd", "1.2").is_err());
        assert!(validate_game_update_input("ftp://example.org/patch.zip", "1.2").is_err());
        assert!(validate_game_update_input("magnet:?", "1.2").is_err());
        assert!(validate_game_update_input("iroh:not-a-valid-node-id", "1.2").is_err());
    }

    #[test]
    fn pending_game_update_lifecycle_pauses_restores_mods_and_updates_version() {
        let base = std::env::temp_dir().join(format!(
            "peerdeck-update-lifecycle-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let game_dir = base.join("game");
        let mod_src = base.join("mod-src");
        std::fs::create_dir_all(&game_dir).unwrap();
        std::fs::create_dir_all(&mod_src).unwrap();
        std::fs::write(mod_src.join("textures.pak"), b"hd-textures-v1").unwrap();

        let store = Store::open_in_memory().unwrap();
        let initial_played = Utc::now();
        store
            .upsert_installed_game(&InstalledGameRecord {
                source_id: "ext-fitgirl".to_string(),
                game_id: "hades-ii".to_string(),
                version: "1.0.0".to_string(),
                platform: "windows".to_string(),
                title: "Hades II".to_string(),
                install_path: game_dir.to_string_lossy().to_string(),
                size_bytes: 4096,
                playtime_seconds: 7200,
                last_played_at: Some(initial_played),
                installed_at: initial_played,
            })
            .unwrap();

        let manifest = opendepot_runner::mods::install_mod_from_path(
            &game_dir,
            &mod_src,
            "hd-pack",
            "HD Pack",
            "mods",
        )
        .unwrap();
        assert!(game_dir.join("mods").join("textures.pak").is_file());

        store
            .upsert_installed_mod(&opendepot_store::InstalledModRecord {
                source_id: "ext-fitgirl".to_string(),
                game_id: "hades-ii".to_string(),
                mod_id: manifest.mod_id.clone(),
                name: manifest.name.clone(),
                version: "local".to_string(),
                target_subdir: manifest.target_subdir.clone(),
                enabled: true,
                install_path: game_dir.join("mods").to_string_lossy().to_string(),
                load_order: 0,
            })
            .unwrap();

        let paused = pause_enabled_mods_blocking(&store, "ext-fitgirl", "hades-ii", &game_dir);
        assert_eq!(paused, vec!["hd-pack".to_string()]);
        assert!(!game_dir.join("mods").join("textures.pak").exists());
        let mods_while_updating = store.list_installed_mods("ext-fitgirl", "hades-ii").unwrap();
        assert!(!mods_while_updating[0].enabled);

        let pending_map: std::sync::Mutex<HashMap<String, PendingGameUpdate>> =
            std::sync::Mutex::new(HashMap::new());
        let pending = PendingGameUpdate {
            source_id: "ext-fitgirl".to_string(),
            game_id: "hades-ii".to_string(),
            install_dir: game_dir.to_string_lossy().to_string(),
            mods_install_dir: game_dir.to_string_lossy().to_string(),
            target_version: "1.2.0".to_string(),
            paused_mod_ids: paused,
        };
        pending_map
            .lock()
            .unwrap()
            .insert("dl-upd-1".to_string(), pending);

        let taken = pending_map.lock().unwrap().remove("dl-upd-1").unwrap();
        assert!(pending_map.lock().unwrap().is_empty());

        let updated =
            crate::state::apply_game_update_version_in_store(&store, &taken).unwrap();
        assert!(updated);
        let refreshed = store
            .get_installed_game("ext-fitgirl", "hades-ii")
            .unwrap()
            .unwrap();
        assert_eq!(refreshed.version, "1.2.0");
        assert_eq!(refreshed.playtime_seconds, 7200);
        assert!(refreshed.last_played_at.is_some());

        let mut mod_ids_with_missing = taken.paused_mod_ids.clone();
        mod_ids_with_missing.push("nonexistent-mod".to_string());
        let restored = crate::state::restore_paused_mods_blocking(
            &store,
            &taken.source_id,
            &taken.game_id,
            &game_dir,
            &mod_ids_with_missing,
        );
        assert_eq!(restored, 1);
        assert!(game_dir.join("mods").join("textures.pak").is_file());
        let mods_after = store.list_installed_mods("ext-fitgirl", "hades-ii").unwrap();
        assert!(mods_after[0].enabled);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn source_reputation_scoring_thresholds_and_edge_cases() {
        assert_eq!(reputation_badge_for_score(100), "excellent");
        assert_eq!(reputation_badge_for_score(80), "excellent");
        assert_eq!(reputation_badge_for_score(79), "good");
        assert_eq!(reputation_badge_for_score(55), "good");
        assert_eq!(reputation_badge_for_score(54), "caution");
        assert_eq!(reputation_badge_for_score(30), "caution");
        assert_eq!(reputation_badge_for_score(29), "unverified");
        assert_eq!(reputation_badge_for_score(0), "unverified");

        let (empty_ratio, empty_score) = score_external_source(0, 0, 0, true);
        assert_eq!(empty_ratio, 0);
        assert!(empty_score < 30);
        assert_eq!(reputation_badge_for_score(empty_score), "unverified");

        let (stale_ratio, stale_score) = score_external_source(30, 0, 30, true);
        assert_eq!(stale_ratio, 100);
        assert_eq!(stale_score, 80);
        assert_eq!(reputation_badge_for_score(stale_score), "excellent");

        let (stale_partial_ratio, stale_partial_score) = score_external_source(30, 0, 24, true);
        assert_eq!(stale_partial_ratio, 80);
        assert!((55..80).contains(&stale_partial_score));
        assert_eq!(reputation_badge_for_score(stale_partial_score), "good");

        let (broken_ratio, broken_score) = score_external_source(10, 0, 2, false);
        assert_eq!(broken_ratio, 20);
        assert_eq!(reputation_badge_for_score(broken_score), "unverified");

        let (p2p_ratio, p2p_score) = score_peerdeck_source(10, 8, 10, true, true, 3);
        assert_eq!(p2p_ratio, 100);
        assert!((85..=100).contains(&p2p_score));
        assert_eq!(reputation_badge_for_score(p2p_score), "excellent");

        let (_, unverified_p2p_score) = score_peerdeck_source(5, 0, 0, false, false, 0);
        assert!(unverified_p2p_score < 30);
        assert_eq!(reputation_badge_for_score(unverified_p2p_score), "unverified");
    }

    #[test]
    fn build_source_reputation_report_scores_p2p_empty_and_stale_sources_from_sqlite() {
        let store = Store::open_in_memory().unwrap();
        let now = Utc::now();

        let root_kp = opendepot_trust::generate_keypair("root-1", "root");
        let root_sk = opendepot_trust::signing_key_from_hex(&root_kp.secret_key).unwrap();
        let root_pub_hex = root_kp.public_key;
        let source_payload = opendepot_spec::SourcePayload {
            schema_version: SCHEMA_VERSION,
            source_id: "peerdeck-verified".to_string(),
            name: "Verified Friends Swarm".to_string(),
            description: "Signed P2P source".to_string(),
            seq: 1,
            expires_at: now + chrono::Duration::days(30),
            quorum: opendepot_spec::QuorumPolicy {
                manifest_required: 1,
                revocation_required: 1,
                catalog_required: 1,
            },
            root_keys: vec![opendepot_spec::RootKey {
                key_id: "root-1".to_string(),
                algorithm: opendepot_trust::ALGORITHM_ED25519.to_string(),
                public_key: root_pub_hex.clone(),
            }],
            curator_keys: vec![opendepot_spec::CuratorKey {
                key_id: "cur-1".to_string(),
                label: "Curator".to_string(),
                algorithm: opendepot_trust::ALGORITHM_ED25519.to_string(),
                public_key: root_pub_hex,
            }],
            transports: opendepot_spec::TransportsConfig {
                https_mirrors: Vec::new(),
                dht_bep44: None,
                iroh_node_id: Some("peer-node-1".to_string()),
            },
        };
        let signed_doc =
            opendepot_trust::sign_source(source_payload, "root-1", &root_sk).unwrap();
        store.upsert_source(&signed_doc).unwrap();
        store
            .update_source_state(
                "peerdeck-verified",
                &opendepot_store::SourceSyncState {
                    max_source_seq: 1,
                    max_catalog_seq: 1,
                    max_revocation_seq: 0,
                    last_synced_at: Some(now),
                    transport_used: Some("Internet P2P".to_string()),
                },
            )
            .unwrap();
        store
            .replace_catalog_entries(
                "peerdeck-verified",
                &[CatalogEntry {
                    game_id: "hades".to_string(),
                    title: "Hades".to_string(),
                    version: "1.0.0".to_string(),
                    platform: "windows".to_string(),
                    summary: "Roguelike".to_string(),
                    genres: vec!["Action".to_string()],
                    license: "MIT".to_string(),
                    cover_url: None,
                    hero_url: None,
                    total_size_bytes: 1024,
                    manifest_path: "manifests/hades.json".to_string(),
                    manifest_sha256: "a".repeat(64),
                    trust_summary: TrustSummary {
                        quorum_met: true,
                        valid_attestations: 1,
                        required_attestations: 1,
                        revoked: false,
                        curators: vec!["Curator".to_string()],
                    },
                }],
            )
            .unwrap();
        store
            .upsert_swarm_peer(&SwarmPeerRecord {
                source_id: "peerdeck-verified".to_string(),
                game_id: "hades".to_string(),
                version: "1.0.0".to_string(),
                peer_node_id: "peer-a".to_string(),
                has_catalog: true,
                has_game: true,
                last_seen_at: now,
            })
            .unwrap();

        store
            .upsert_external_source(&ExternalSourceRecord {
                source_id: "ext-empty".to_string(),
                name: "Empty Feed".to_string(),
                url: "https://example.org/empty.json".to_string(),
                entry_count: 0,
                last_synced_at: now,
            })
            .unwrap();

        store
            .upsert_external_source(&ExternalSourceRecord {
                source_id: "ext-stale".to_string(),
                name: "Stale Feed".to_string(),
                url: "https://example.org/stale.json".to_string(),
                entry_count: 2,
                last_synced_at: now,
            })
            .unwrap();
        let old_date = (now - chrono::Duration::days(240)).format("%Y-%m-%d").to_string();
        store
            .replace_external_downloads(
                "ext-stale",
                &[
                    opendepot_store::ExternalDownloadRecord {
                        download_key: "k1".to_string(),
                        source_id: "ext-stale".to_string(),
                        source_name: "Stale Feed".to_string(),
                        raw_title: "Old Game 1".to_string(),
                        clean_title: "Old Game 1".to_string(),
                        normalized_title: "old game 1".to_string(),
                        file_size_text: "2 GB".to_string(),
                        file_size_bytes: 2_000_000_000,
                        uris: vec!["magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".to_string()],
                        upload_date: Some(old_date.clone()),
                        steam_app_id: None,
                        cover_url: None,
                        hero_url: None,
                        summary: None,
                        genres: Vec::new(),
                    },
                    opendepot_store::ExternalDownloadRecord {
                        download_key: "k2".to_string(),
                        source_id: "ext-stale".to_string(),
                        source_name: "Stale Feed".to_string(),
                        raw_title: "Broken Entry".to_string(),
                        clean_title: "Broken Entry".to_string(),
                        normalized_title: "broken entry".to_string(),
                        file_size_text: "1 GB".to_string(),
                        file_size_bytes: 1_000_000_000,
                        uris: vec!["not-a-valid-uri".to_string()],
                        upload_date: Some(old_date),
                        steam_app_id: None,
                        cover_url: None,
                        hero_url: None,
                        summary: None,
                        genres: Vec::new(),
                    },
                ],
            )
            .unwrap();

        let report = build_source_reputation_report(&store, |_| false, now).unwrap();
        assert_eq!(report.len(), 3);

        let p2p = report
            .iter()
            .find(|r| r.source_id == "peerdeck-verified")
            .unwrap();
        assert_eq!(p2p.source_kind, "peerdeck");
        assert_eq!(p2p.badge, "excellent");
        assert!(p2p.trust_score >= 85);
        assert_eq!(p2p.avg_seeders, Some(1));
        assert!(p2p.last_sync_ok);

        let stale = report.iter().find(|r| r.source_id == "ext-stale").unwrap();
        assert_eq!(stale.source_kind, "external_json");
        assert_eq!(stale.total_releases, 2);
        assert_eq!(stale.fresh_releases_90d, 0);
        assert_eq!(stale.healthy_ratio_pct, 50);
        assert_eq!(stale.badge, "good");

        let empty = report.iter().find(|r| r.source_id == "ext-empty").unwrap();
        assert_eq!(empty.total_releases, 0);
        assert_eq!(empty.badge, "unverified");
    }

    #[test]
    fn featured_highlights_ranking_prioritizes_artwork_verified_multi_source_recency_and_skips_revoked() {
        let now = DateTime::parse_from_rfc3339("2026-12-20T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);

        let make_candidate = |norm: &str,
                              title: &str,
                              hero: Option<&str>,
                              cover: Option<&str>,
                              trust: &str,
                              options: usize,
                              sources: usize,
                              peers: usize,
                              date: Option<&str>| FeaturedHighlightCandidate {
            group: StoreGameGroupView {
                normalized_title: norm.to_string(),
                title: title.to_string(),
                cover_url: cover.map(str::to_string),
                hero_url: hero.map(str::to_string),
                summary: Some("Summary".to_string()),
                genres: vec!["Action".to_string()],
                steam_app_id: Some(123),
                installed: false,
                best_trust_status: trust.to_string(),
                option_count: options,
                source_count: u32::try_from(sources.max(1)).unwrap_or(u32::MAX),
                best_size_bytes: 10_000_000_000,
                latest_upload_date: date.map(str::to_string),
                primary_source_id: "src".to_string(),
                primary_game_id: None,
                primary_download_key: Some("k".to_string()),
                primary_source_name: "Source".to_string(),
                has_instant_play: false,
            },
            distinct_source_count: sources,
            swarm_peer_count: peers,
        };

        let candidates = vec![
            make_candidate(
                "revoked-hero",
                "Revoked Hero",
                Some("https://cdn.example.org/rev-hero.jpg"),
                Some("https://cdn.example.org/rev-cover.jpg"),
                "revoked",
                8,
                4,
                5,
                Some("2026-12-20T11:00:00Z"),
            ),
            make_candidate(
                "plain-no-art",
                "Plain No Art",
                None,
                None,
                "external",
                3,
                2,
                0,
                Some("2026-12-19"),
            ),
            make_candidate(
                "art-single-old",
                "Art Single Old",
                Some("https://cdn.example.org/old-hero.jpg"),
                Some("https://cdn.example.org/old-cover.jpg"),
                "external",
                1,
                1,
                0,
                Some("2025-02-01"),
            ),
            make_candidate(
                "art-single-recent",
                "Art Single Recent",
                Some("https://cdn.example.org/recent-hero.jpg"),
                Some("https://cdn.example.org/recent-cover.jpg"),
                "external",
                1,
                1,
                0,
                Some("2026-12-19"),
            ),
            make_candidate(
                "art-multi-source",
                "Art Multi Source",
                Some("https://cdn.example.org/multi-hero.jpg"),
                Some("https://cdn.example.org/multi-cover.jpg"),
                "external",
                4,
                3,
                0,
                Some("2026-12-19"),
            ),
            make_candidate(
                "verified-swarm",
                "Verified Swarm",
                Some("https://cdn.example.org/swarm-hero.jpg"),
                Some("https://cdn.example.org/swarm-cover.jpg"),
                "verified",
                2,
                2,
                3,
                Some("2026-12-19T08:00:00Z"),
            ),
        ];

        let ranked = rank_featured_highlights(candidates, 6, now);
        let titles: Vec<&str> = ranked.iter().map(|g| g.normalized_title.as_str()).collect();
        assert_eq!(
            titles,
            vec![
                "verified-swarm",
                "art-multi-source",
                "art-single-recent",
                "art-single-old",
                "plain-no-art",
            ]
        );
        assert!(!titles.contains(&"revoked-hero"));
    }

    #[test]
    fn build_store_featured_highlights_from_store_merges_p2p_and_external_skips_revoked_and_clamps_limit() {
        let store = Store::open_in_memory().unwrap();
        let now = DateTime::parse_from_rfc3339("2026-12-20T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);

        let root_kp = opendepot_trust::generate_keypair("root-1", "root");
        let root_sk = opendepot_trust::signing_key_from_hex(&root_kp.secret_key).unwrap();
        let root_pub_hex = root_kp.public_key;
        let source_payload = opendepot_spec::SourcePayload {
            schema_version: SCHEMA_VERSION,
            source_id: "peerdeck-featured".to_string(),
            name: "Featured Swarm".to_string(),
            description: "Signed P2P source".to_string(),
            seq: 1,
            expires_at: now + chrono::Duration::days(30),
            quorum: opendepot_spec::QuorumPolicy {
                manifest_required: 1,
                revocation_required: 1,
                catalog_required: 1,
            },
            root_keys: vec![opendepot_spec::RootKey {
                key_id: "root-1".to_string(),
                algorithm: opendepot_trust::ALGORITHM_ED25519.to_string(),
                public_key: root_pub_hex.clone(),
            }],
            curator_keys: vec![opendepot_spec::CuratorKey {
                key_id: "cur-1".to_string(),
                label: "Curator".to_string(),
                algorithm: opendepot_trust::ALGORITHM_ED25519.to_string(),
                public_key: root_pub_hex,
            }],
            transports: opendepot_spec::TransportsConfig {
                https_mirrors: Vec::new(),
                dht_bep44: None,
                iroh_node_id: Some("peer-node-1".to_string()),
            },
        };
        let signed_doc =
            opendepot_trust::sign_source(source_payload, "root-1", &root_sk).unwrap();
        store.upsert_source(&signed_doc).unwrap();
        store
            .update_source_state(
                "peerdeck-featured",
                &opendepot_store::SourceSyncState {
                    max_source_seq: 1,
                    max_catalog_seq: 1,
                    max_revocation_seq: 1,
                    last_synced_at: Some(now),
                    transport_used: Some("Internet P2P".to_string()),
                },
            )
            .unwrap();

        let make_catalog_entry = |game_id: &str,
                                  title: &str,
                                  hero: Option<&str>,
                                  cover: Option<&str>,
                                  revoked: bool| CatalogEntry {
            game_id: game_id.to_string(),
            title: title.to_string(),
            version: "1.0.0".to_string(),
            platform: "windows".to_string(),
            summary: format!("{title} summary"),
            genres: vec!["Action".to_string()],
            license: "MIT".to_string(),
            cover_url: cover.map(str::to_string),
            hero_url: hero.map(str::to_string),
            total_size_bytes: 5_000_000_000,
            manifest_path: format!("manifests/{game_id}.json"),
            manifest_sha256: "a".repeat(64),
            trust_summary: TrustSummary {
                quorum_met: true,
                valid_attestations: 1,
                required_attestations: 1,
                revoked,
                curators: vec!["Curator".to_string()],
            },
        };

        store
            .replace_catalog_entries(
                "peerdeck-featured",
                &[
                    make_catalog_entry(
                        "hades-2",
                        "Hades II",
                        Some("https://cdn.example.org/hades2-hero.jpg"),
                        Some("https://cdn.example.org/hades2-cover.jpg"),
                        false,
                    ),
                    make_catalog_entry(
                        "bad-release",
                        "Bad Release",
                        Some("https://cdn.example.org/bad-hero.jpg"),
                        Some("https://cdn.example.org/bad-cover.jpg"),
                        true,
                    ),
                ],
            )
            .unwrap();

        store
            .upsert_swarm_peer(&SwarmPeerRecord {
                source_id: "peerdeck-featured".to_string(),
                game_id: "hades-2".to_string(),
                version: "1.0.0".to_string(),
                peer_node_id: "peer-1".to_string(),
                has_catalog: true,
                has_game: true,
                last_seen_at: now,
            })
            .unwrap();

        store
            .upsert_external_source(&ExternalSourceRecord {
                source_id: "ext-hydra-a".to_string(),
                name: "Hydra A".to_string(),
                url: "https://example.org/hydra-a.json".to_string(),
                entry_count: 15,
                last_synced_at: now,
            })
            .unwrap();
        store
            .upsert_external_source(&ExternalSourceRecord {
                source_id: "ext-hydra-b".to_string(),
                name: "Hydra B".to_string(),
                url: "https://example.org/hydra-b.json".to_string(),
                entry_count: 2,
                last_synced_at: now,
            })
            .unwrap();

        let make_ext = |key: &str,
                        source_id: &str,
                        source_name: &str,
                        title: &str,
                        date: &str,
                        hero: Option<&str>,
                        cover: Option<&str>| opendepot_store::ExternalDownloadRecord {
            download_key: key.to_string(),
            source_id: source_id.to_string(),
            source_name: source_name.to_string(),
            raw_title: title.to_string(),
            clean_title: title.to_string(),
            normalized_title: normalize_game_title(title),
            file_size_text: "8 GB".to_string(),
            file_size_bytes: 8_000_000_000,
            uris: vec!["magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".to_string()],
            upload_date: Some(date.to_string()),
            steam_app_id: None,
            cover_url: cover.map(str::to_string),
            hero_url: hero.map(str::to_string),
            summary: None,
            genres: vec!["RPG".to_string()],
        };

        let mut ext_a_records = vec![
            make_ext(
                "k-hades-ext",
                "ext-hydra-a",
                "Hydra A",
                "Hades II",
                "2026-12-19",
                None,
                None,
            ),
            make_ext(
                "k-bad-ext",
                "ext-hydra-a",
                "Hydra A",
                "Bad Release",
                "2026-12-20",
                Some("https://cdn.example.org/bad-hero.jpg"),
                Some("https://cdn.example.org/bad-cover.jpg"),
            ),
            make_ext(
                "k-multi-a",
                "ext-hydra-a",
                "Hydra A",
                "Cyber Runner",
                "2026-12-18",
                Some("https://cdn.example.org/cyber-hero.jpg"),
                Some("https://cdn.example.org/cyber-cover.jpg"),
            ),
            make_ext(
                "k-old-art",
                "ext-hydra-a",
                "Hydra A",
                "Old Classic",
                "2024-05-01",
                Some("https://cdn.example.org/old-hero.jpg"),
                Some("https://cdn.example.org/old-cover.jpg"),
            ),
        ];
        for idx in 0..12 {
            ext_a_records.push(make_ext(
                &format!("k-filler-{idx}"),
                "ext-hydra-a",
                "Hydra A",
                &format!("Filler Game {idx:02}"),
                "2026-11-01",
                None,
                None,
            ));
        }
        store
            .replace_external_downloads("ext-hydra-a", &ext_a_records)
            .unwrap();
        store
            .replace_external_downloads(
                "ext-hydra-b",
                &[make_ext(
                    "k-multi-b",
                    "ext-hydra-b",
                    "Hydra B",
                    "Cyber Runner",
                    "2026-12-19",
                    None,
                    None,
                )],
            )
            .unwrap();

        let default_res = build_store_featured_highlights_from_store(
            &store,
            None,
            now,
            |raw, _| raw.map(str::to_string),
        )
        .unwrap();
        assert_eq!(default_res.len(), 6);
        assert_eq!(default_res[0].normalized_title, "hades ii");
        assert_eq!(default_res[0].best_trust_status, "verified");
        assert_eq!(default_res[0].option_count, 2);
        assert_eq!(default_res[0].source_count, 2);
        assert_eq!(default_res[1].normalized_title, "cyber runner");
        assert_eq!(default_res[1].option_count, 2);
        assert_eq!(default_res[1].source_count, 2);
        assert_eq!(default_res[2].normalized_title, "old classic");
        assert_eq!(default_res[2].source_count, 1);
        assert!(default_res.iter().all(|g| g.normalized_title != "bad release"));

        let clamped_min = build_store_featured_highlights_from_store(
            &store,
            Some(0),
            now,
            |raw, _| raw.map(str::to_string),
        )
        .unwrap();
        assert_eq!(clamped_min.len(), 1);
        assert_eq!(clamped_min[0].normalized_title, "hades ii");
        assert_eq!(clamped_min[0].source_count, 2);

        let clamped_max = build_store_featured_highlights_from_store(
            &store,
            Some(99),
            now,
            |raw, _| raw.map(str::to_string),
        )
        .unwrap();
        assert_eq!(clamped_max.len(), 12);
        assert!(clamped_max.iter().all(|g| g.normalized_title != "bad release"));
    }

    #[test]
    fn multi_source_merge_counts_distinct_native_and_external_sources() {
        let store = Store::open_in_memory().unwrap();
        let now = Utc::now();

        for (sid, name) in [("ext-fitgirl", "FitGirl"), ("ext-dodi", "DODI")] {
            store
                .upsert_external_source(&ExternalSourceRecord {
                    source_id: sid.to_string(),
                    name: name.to_string(),
                    url: format!("https://example.org/{sid}.json"),
                    entry_count: 0,
                    last_synced_at: now,
                })
                .unwrap();
        }

        let make_ext = |key: &str, sid: &str, sname: &str, title: &str| {
            opendepot_store::ExternalDownloadRecord {
                download_key: key.to_string(),
                source_id: sid.to_string(),
                source_name: sname.to_string(),
                raw_title: title.to_string(),
                clean_title: title.to_string(),
                normalized_title: normalize_game_title(title),
                file_size_text: "40 GB".to_string(),
                file_size_bytes: 40_000_000_000,
                uris: vec![
                    "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".to_string(),
                ],
                upload_date: Some("2026-12-20".to_string()),
                steam_app_id: None,
                cover_url: None,
                hero_url: None,
                summary: None,
                genres: vec!["RPG".to_string()],
            }
        };

        store
            .replace_external_downloads(
                "ext-fitgirl",
                &[
                    make_ext("k-fg-1", "ext-fitgirl", "FitGirl", "Elden Ring"),
                    make_ext("k-fg-2", "ext-fitgirl", "FitGirl", "Elden Ring"),
                ],
            )
            .unwrap();
        store
            .replace_external_downloads(
                "ext-dodi",
                &[make_ext("k-dodi-1", "ext-dodi", "DODI", "Elden Ring")],
            )
            .unwrap();

        let mut peerdeck_groups = vec![StoreGameGroupView {
            normalized_title: "elden ring".to_string(),
            title: "Elden Ring".to_string(),
            cover_url: None,
            hero_url: None,
            summary: None,
            genres: vec!["RPG".to_string()],
            steam_app_id: Some(1245620),
            installed: false,
            best_trust_status: "verified".to_string(),
            option_count: 2,
            source_count: 2,
            best_size_bytes: 50_000_000_000,
            latest_upload_date: Some("2026-12-19".to_string()),
            primary_source_id: "pd-src-1".to_string(),
            primary_game_id: Some("elden-ring".to_string()),
            primary_download_key: None,
            primary_source_name: "Peerdeck Alpha".to_string(),
            has_instant_play: true,
        }];
        let mut source_sets: HashMap<String, HashSet<String>> = HashMap::new();
        source_sets.insert(
            "elden ring".to_string(),
            HashSet::from(["pd-src-1".to_string(), "pd-src-2".to_string()]),
        );

        let (titles, overlaps) = merge_external_options_into_peerdeck_groups(
            &store,
            &mut peerdeck_groups,
            &mut source_sets,
            None,
            None,
            None,
            false,
        );
        assert!(titles.contains("elden ring"));
        assert_eq!(overlaps, 1);
        assert_eq!(peerdeck_groups[0].option_count, 5);
        assert_eq!(peerdeck_groups[0].source_count, 4);
    }

    #[test]
    fn download_priority_parsing_and_queue_sorting_orders_high_before_normal() {
        assert_eq!(parse_download_priority_level("high").unwrap(), 10);
        assert_eq!(parse_download_priority_level("HIGH").unwrap(), 10);
        assert_eq!(parse_download_priority_level("normal").unwrap(), 0);
        assert_eq!(parse_download_priority_level(" Normal ").unwrap(), 0);
        assert!(parse_download_priority_level("urgent").is_err());

        let base = DateTime::parse_from_rfc3339("2026-12-20T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let make_view = |id: &str, state: &str, priority: i32, offset_secs: i64| {
            let ts = base + chrono::Duration::seconds(offset_secs);
            (
                ts,
                DownloadView {
                    download_id: id.to_string(),
                    source_id: "src-a".to_string(),
                    game_id: id.to_string(),
                    title: id.to_string(),
                    version: "1.0".to_string(),
                    state: state.to_string(),
                    progress_percent: 25.0,
                    downloaded_bytes: 250,
                    total_bytes: 1000,
                    download_speed_bps: 100,
                    upload_speed_bps: 0,
                    peers: 2,
                    error_message: None,
                    connection_type: None,
                    target_folder_id: None,
                    priority,
                },
            )
        };

        let mut items = vec![
            make_view("dl-completed-newest", "completed", 0, 100),
            make_view("dl-normal-active", "downloading", 0, 80),
            make_view("dl-high-queued-older", "queued", 10, 10),
            make_view("dl-high-active-newer", "downloading", 10, 50),
            make_view("dl-paused-high", "paused", 10, 90),
        ];

        crate::state::sort_download_views(&mut items);
        let ordered_ids: Vec<&str> = items
            .iter()
            .map(|(_, v)| v.download_id.as_str())
            .collect();
        assert_eq!(
            ordered_ids,
            vec![
                "dl-high-active-newer",
                "dl-high-queued-older",
                "dl-normal-active",
                "dl-paused-high",
                "dl-completed-newest",
            ]
        );
    }

    #[test]
    fn max_seeding_ratio_clamping_rejection_threshold_and_legacy_json() {
        assert_eq!(sanitize_max_seeding_ratio(0.0).unwrap(), 0.0);
        assert_eq!(sanitize_max_seeding_ratio(-5.5).unwrap(), 0.0);
        assert_eq!(sanitize_max_seeding_ratio(2.5).unwrap(), 2.5);
        assert_eq!(sanitize_max_seeding_ratio(150.0).unwrap(), 100.0);
        assert!(sanitize_max_seeding_ratio(f64::NAN).is_err());
        assert!(sanitize_max_seeding_ratio(f64::INFINITY).is_err());
        assert!(sanitize_max_seeding_ratio(f64::NEG_INFINITY).is_err());

        assert!(!crate::state::exceeds_seeding_ratio(5000, 1000, 0.0));
        assert!(!crate::state::exceeds_seeding_ratio(5000, 0, 1.5));
        assert!(!crate::state::exceeds_seeding_ratio(1499, 1000, 1.5));
        assert!(crate::state::exceeds_seeding_ratio(1500, 1000, 1.5));
        assert!(crate::state::exceeds_seeding_ratio(2500, 1000, 2.0));

        let legacy_json = r#"{
            "install_dir": "/games",
            "seed_after_download": true,
            "upload_limit_kbps": 4096,
            "unload_webview_on_close": true,
            "prefer_dht_fallback": true
        }"#;
        let parsed: AppSettings = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(parsed.max_seeding_ratio, 0.0);
    }

    #[test]
    fn alternative_mirror_filtering_excludes_current_revoked_invalid_and_sorts_by_quality() {
        let current_hash = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let current_magnet = format!("magnet:?xt=urn:btih:{current_hash}&dn=Game");
        let alt_magnet_1 =
            "magnet:?xt=urn:btih:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb&dn=GameAlt1";
        let alt_magnet_2 =
            "magnet:?xt=urn:btih:cccccccccccccccccccccccccccccccccccccccc&dn=GameAlt2";
        let alt_https = "https://cdn.example.org/releases/game.zip";
        let ssrf_http = "http://127.0.0.1:8080/internal.zip";

        assert!(validate_mirror_download_uri(alt_magnet_1).is_ok());
        assert!(validate_mirror_download_uri(alt_https).is_ok());
        assert!(validate_mirror_download_uri(ssrf_http).is_err());
        assert!(validate_mirror_download_uri("ftp://example.org/game.zip").is_err());
        assert!(validate_mirror_download_uri("magnet:?").is_err());
        assert!(validate_mirror_download_uri("iroh:invalid-node").is_err());

        let make_opt = |id: &str,
                        src: &str,
                        trust: &str,
                        protocol: &str,
                        uri: Option<&str>,
                        date: Option<&str>| StoreReleaseOptionView {
            option_id: id.to_string(),
            source_id: src.to_string(),
            source_name: src.to_string(),
            game_id: None,
            download_key: Some(id.to_string()),
            uri_index: 0,
            raw_title: "Test Game".to_string(),
            trust_status: trust.to_string(),
            protocol: protocol.to_string(),
            uri: uri.map(str::to_string),
            file_size_text: "10 GB".to_string(),
            file_size_bytes: 10_000_000_000,
            upload_date: date.map(str::to_string),
        };

        let options = vec![
            make_opt(
                "cur-same-uri",
                "SourceA",
                "external",
                "magnet",
                Some(&current_magnet),
                Some("2026-12-21"),
            ),
            make_opt(
                "cur-same-hash-diff-trackers",
                "SourceB",
                "external",
                "magnet",
                Some(&format!("magnet:?xt=urn:btih:{current_hash}&tr=udp://t.example.org:80")),
                Some("2026-12-22"),
            ),
            make_opt(
                "revoked-opt",
                "SourceRev",
                "revoked",
                "magnet",
                Some(alt_magnet_1),
                Some("2026-12-23"),
            ),
            make_opt(
                "ssrf-opt",
                "SourceLocal",
                "external",
                "http",
                Some(ssrf_http),
                Some("2026-12-23"),
            ),
            make_opt(
                "invalid-scheme",
                "SourceBad",
                "external",
                "http",
                Some("file:///etc/passwd"),
                Some("2026-12-23"),
            ),
            make_opt(
                "missing-uri",
                "SourceNone",
                "external",
                "magnet",
                None,
                Some("2026-12-23"),
            ),
            make_opt(
                "ext-http-newer",
                "SourceHttp",
                "external",
                "http",
                Some(alt_https),
                Some("2026-12-22"),
            ),
            make_opt(
                "ext-magnet-older",
                "SourceOld",
                "external",
                "magnet",
                Some(alt_magnet_2),
                Some("2026-12-10"),
            ),
            make_opt(
                "verified-magnet",
                "PeerdeckVerified",
                "verified",
                "magnet",
                Some(alt_magnet_1),
                Some("2026-12-15"),
            ),
            make_opt(
                "dup-magnet-1",
                "SourceDup",
                "external",
                "magnet",
                Some(alt_magnet_1),
                Some("2026-12-20"),
            ),
        ];

        let ranked = filter_and_rank_alternative_mirrors(
            options,
            Some(&current_magnet),
            Some(current_hash),
            12,
        );
        let ids: Vec<&str> = ranked.iter().map(|o| o.option_id.as_str()).collect();
        assert_eq!(ids, vec!["verified-magnet", "ext-magnet-older", "ext-http-newer"]);
    }

    #[test]
    fn controller_profile_sanitization_load_settings_and_legacy_defaults() {
        assert_eq!(sanitize_controller_glyph_style("auto"), "auto");
        assert_eq!(sanitize_controller_glyph_style(" PlayStation "), "playstation");
        assert_eq!(sanitize_controller_glyph_style("XBOX"), "xbox");
        assert_eq!(sanitize_controller_glyph_style("Nintendo"), "nintendo");
        assert_eq!(sanitize_controller_glyph_style("unknown-pad"), "auto");
        assert_eq!(sanitize_controller_glyph_style(""), "auto");

        assert!((sanitize_gamepad_deadzone(0.01).unwrap() - 0.10).abs() < 1e-6);
        assert!((sanitize_gamepad_deadzone(0.10).unwrap() - 0.10).abs() < 1e-6);
        assert!((sanitize_gamepad_deadzone(0.24).unwrap() - 0.24).abs() < 1e-6);
        assert!((sanitize_gamepad_deadzone(0.50).unwrap() - 0.50).abs() < 1e-6);
        assert!((sanitize_gamepad_deadzone(0.95).unwrap() - 0.50).abs() < 1e-6);
        assert!(sanitize_gamepad_deadzone(f32::NAN).is_err());
        assert!(sanitize_gamepad_deadzone(f32::INFINITY).is_err());
        assert!(sanitize_gamepad_deadzone(f32::NEG_INFINITY).is_err());

        assert_eq!(crate::state::gamepad_deadzone_to_milli(0.24), 240);
        assert_eq!(crate::state::gamepad_deadzone_to_milli(0.01), 100);
        assert_eq!(crate::state::gamepad_deadzone_to_milli(0.99), 500);
        assert_eq!(crate::state::gamepad_deadzone_to_milli(f32::NAN), 240);

        let legacy_json = r#"{
            "install_dir": "/legacy/games",
            "seed_after_download": true,
            "upload_limit_kbps": 4096,
            "unload_webview_on_close": true,
            "prefer_dht_fallback": true
        }"#;
        let parsed: AppSettings = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(parsed.controller_glyph_style, "auto");
        assert!((parsed.gamepad_deadzone - 0.24).abs() < 1e-6);
        assert!(!parsed.gamepad_swap_confirm_cancel);

        let store = Store::open_in_memory().unwrap();
        let stored_json = serde_json::json!({
            "install_dir": "/stored/games",
            "seed_after_download": true,
            "upload_limit_kbps": 2048,
            "unload_webview_on_close": false,
            "prefer_dht_fallback": true,
            "download_schedule": {
                "schedule_enabled": true,
                "start_hour": 2,
                "end_hour": 6,
                "off_peak_download_kbps": 1024,
                "pause_on_battery": true,
                "after_queue_action": "sleep"
            },
            "default_moonlight_host": "10.0.0.5",
            "max_seeding_ratio": 3.5,
            "auto_sync_saves_on_exit": false,
            "controller_glyph_style": "INVALID_STYLE",
            "gamepad_deadzone": 0.99,
            "gamepad_swap_confirm_cancel": true
        })
        .to_string();
        store.set_setting("app_settings", &stored_json).unwrap();

        let loaded = crate::state::load_settings(&store, "/fallback".to_string()).unwrap();
        assert_eq!(loaded.controller_glyph_style, "auto");
        assert!((loaded.gamepad_deadzone - 0.50).abs() < 1e-6);
        assert!(loaded.gamepad_swap_confirm_cancel);
        assert!(loaded.download_schedule.schedule_enabled);
        assert_eq!(loaded.download_schedule.start_hour, 2);
        assert_eq!(loaded.download_schedule.end_hour, 6);
        assert_eq!(loaded.default_moonlight_host, "10.0.0.5");
        assert_eq!(loaded.max_seeding_ratio, 3.5);
        assert!(!loaded.auto_sync_saves_on_exit);

        let backup_with_invalid_controller = serde_json::json!({
            "version": 2,
            "schema_version": 2,
            "exported_at": "2026-12-24T00:00:00Z",
            "controller_glyph_style": "PlayStation",
            "gamepad_deadzone": 0.02,
            "gamepad_swap_confirm_cancel": true
        })
        .to_string();
        let (doc, _, _) =
            parse_and_restore_backup_local(&store, &backup_with_invalid_controller).unwrap();
        let merged = merge_restored_settings(&loaded, &doc).unwrap();
        assert_eq!(merged.controller_glyph_style, "playstation");
        assert!((merged.gamepad_deadzone - 0.10).abs() < 1e-6);
        assert!(merged.gamepad_swap_confirm_cancel);
        assert_eq!(merged.default_moonlight_host, "10.0.0.5");
        assert_eq!(merged.max_seeding_ratio, 3.5);
        assert!(!merged.auto_sync_saves_on_exit);

        let legacy_v1_backup = serde_json::json!({
            "version": 1,
            "exported_at": "2026-12-20T00:00:00Z",
            "settings": {
                "install_dir": "/restored/v1/games",
                "seed_after_download": false,
                "upload_limit_kbps": 1024,
                "unload_webview_on_close": true,
                "prefer_dht_fallback": false
            }
        })
        .to_string();
        let (v1_doc, _, _) =
            parse_and_restore_backup_local(&store, &legacy_v1_backup).unwrap();
        let merged_v1 = merge_restored_settings(&merged, &v1_doc).unwrap();
        assert_eq!(merged_v1.install_dir, "/restored/v1/games");
        assert!(!merged_v1.seed_after_download);
        assert_eq!(merged_v1.upload_limit_kbps, 1024);
        assert!(merged_v1.download_schedule.schedule_enabled);
        assert_eq!(merged_v1.download_schedule.start_hour, 2);
        assert_eq!(merged_v1.download_schedule.end_hour, 6);
        assert_eq!(merged_v1.default_moonlight_host, "10.0.0.5");
        assert_eq!(merged_v1.max_seeding_ratio, 3.5);
        assert!(!merged_v1.auto_sync_saves_on_exit);
        assert_eq!(merged_v1.controller_glyph_style, "playstation");
        assert!((merged_v1.gamepad_deadzone - 0.10).abs() < 1e-6);
        assert!(merged_v1.gamepad_swap_confirm_cancel);
    }

    #[test]
    fn filter_and_rank_alternative_mirrors_ranks_portable_above_repack() {
        let make_opt = |id: &str,
                        src: &str,
                        title: &str,
                        protocol: &str,
                        uri: &str,
                        date: &str| StoreReleaseOptionView {
            option_id: id.to_string(),
            source_id: src.to_string(),
            source_name: src.to_string(),
            game_id: None,
            download_key: Some(id.to_string()),
            uri_index: 0,
            raw_title: title.to_string(),
            trust_status: "external".to_string(),
            protocol: protocol.to_string(),
            uri: Some(uri.to_string()),
            file_size_text: "25 GB".to_string(),
            file_size_bytes: 25_000_000_000,
            upload_date: Some(date.to_string()),
        };

        let options = vec![
            make_opt(
                "repack-magnet",
                "FitGirl Repacks",
                "Hollow Knight [FitGirl Repack]",
                "magnet",
                "magnet:?xt=urn:btih:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                "2026-12-24",
            ),
            make_opt(
                "iso-magnet",
                "SceneRelease",
                "Hollow Knight [ISO]",
                "magnet",
                "magnet:?xt=urn:btih:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                "2026-12-23",
            ),
            make_opt(
                "neutral-magnet",
                "Community",
                "Hollow Knight v1.5",
                "magnet",
                "magnet:?xt=urn:btih:cccccccccccccccccccccccccccccccccccccccc",
                "2026-12-20",
            ),
            make_opt(
                "portable-http",
                "SteamRIP",
                "Hollow Knight Pre-installed",
                "http",
                "https://cdn.example.org/hollow-knight-portable.zip",
                "2026-12-18",
            ),
            make_opt(
                "portable-magnet",
                "PortableMirror",
                "Hollow Knight [Portable]",
                "magnet",
                "magnet:?xt=urn:btih:dddddddddddddddddddddddddddddddddddddddd",
                "2026-12-15",
            ),
        ];

        let ranked = filter_and_rank_alternative_mirrors(options, None, None, 10);
        let ids: Vec<&str> = ranked.iter().map(|o| o.option_id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "portable-magnet",
                "portable-http",
                "neutral-magnet",
                "repack-magnet",
                "iso-magnet",
            ]
        );
    }

    #[test]
    fn compute_reordered_download_queue_validates_direction_clamps_bounds_and_assigns_descending_priorities()
    {
        let initial = vec![
            "dl-1".to_string(),
            "dl-2".to_string(),
            "dl-3".to_string(),
        ];

        assert!(compute_reordered_download_queue(&initial, "dl-2", "left", true).is_err());
        assert!(compute_reordered_download_queue(&initial, "dl-2", "", true).is_err());
        assert!(compute_reordered_download_queue(&initial, "dl-missing", "up", true).is_err());

        let top_clamped = compute_reordered_download_queue(&initial, "dl-1", "up", true).unwrap();
        assert_eq!(
            top_clamped,
            vec![
                ("dl-1".to_string(), 30),
                ("dl-2".to_string(), 20),
                ("dl-3".to_string(), 10),
            ]
        );

        let bottom_clamped =
            compute_reordered_download_queue(&initial, "dl-3", "down", true).unwrap();
        assert_eq!(
            bottom_clamped,
            vec![
                ("dl-1".to_string(), 30),
                ("dl-2".to_string(), 20),
                ("dl-3".to_string(), 10),
            ]
        );

        let moved_up = compute_reordered_download_queue(&initial, "dl-2", " UP ", true).unwrap();
        assert_eq!(
            moved_up,
            vec![
                ("dl-2".to_string(), 30),
                ("dl-1".to_string(), 20),
                ("dl-3".to_string(), 10),
            ]
        );

        let moved_down = compute_reordered_download_queue(&initial, "dl-2", "down", true).unwrap();
        assert_eq!(
            moved_down,
            vec![
                ("dl-1".to_string(), 30),
                ("dl-3".to_string(), 20),
                ("dl-2".to_string(), 10),
            ]
        );

        let normal_moved_up =
            compute_reordered_download_queue(&initial, "dl-2", "up", false).unwrap();
        assert_eq!(
            normal_moved_up,
            vec![
                ("dl-2".to_string(), 0),
                ("dl-1".to_string(), -1),
                ("dl-3".to_string(), -2),
            ]
        );

        let base = DateTime::parse_from_rfc3339("2026-12-24T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let prio_map: HashMap<String, i32> = moved_up.into_iter().collect();
        let mut items: Vec<(DateTime<Utc>, DownloadView)> = [
            ("dl-1", 100i64),
            ("dl-2", 10i64),
            ("dl-3", 200i64),
        ]
        .into_iter()
        .map(|(id, offset)| {
            (
                base + chrono::Duration::seconds(offset),
                DownloadView {
                    download_id: id.to_string(),
                    source_id: "src-a".to_string(),
                    game_id: id.to_string(),
                    title: id.to_string(),
                    version: "1.0".to_string(),
                    state: "queued".to_string(),
                    progress_percent: 0.0,
                    downloaded_bytes: 0,
                    total_bytes: 1000,
                    download_speed_bps: 0,
                    upload_speed_bps: 0,
                    peers: 0,
                    error_message: None,
                    connection_type: None,
                    target_folder_id: None,
                    priority: *prio_map.get(id).unwrap(),
                },
            )
        })
        .collect();
        crate::state::sort_download_views(&mut items);
        let sorted_ids: Vec<&str> = items.iter().map(|(_, v)| v.download_id.as_str()).collect();
        assert_eq!(sorted_ids, vec!["dl-2", "dl-1", "dl-3"]);
    }

    #[test]
    fn is_instant_play_release_title_matches_en_and_ru_keywords_and_rejects_repacks() {
        let positive_cases = [
            "Hollow Knight [Portable]",
            "Cyberpunk 2077 Pre-Installed v2.1",
            "Hades II Preinstalled Edition",
            "Celeste (Pre Installed)",
            "Elden Ring SteamRIP Free Download",
            "Balatro [Steam Rip]",
            "Alan Wake 2 [InsaneRamZes]",
            "Starfield [0xdeadc0de]",
            "Witcher 3 Unpacked Build",
            "Ori [No-Install]",
            "Subnautica No Install",
            "Slay the Spire Direct Play",
            "Metro Exodus [Распакованная версия]",
            "STALKER 2 [РАСПАКОВАННАЯ]",
            "Factorio [Портативная сборка]",
            "Control (Без установки)",
        ];
        for title in positive_cases {
            assert!(
                is_instant_play_release_title(title),
                "expected instant-play match for: {title}"
            );
        }

        let negative_cases = [
            "Hollow Knight [FitGirl Repack]",
            "Elden Ring [DODI Repack]",
            "Cyberpunk 2077 Setup.exe v2.1",
            "The Witcher 3 [ElAmigos ISO]",
            "Stardew Valley GOG Installer",
            "Baldur's Gate 3 RePack by xatab",
            "Hades v1.38",
        ];
        for title in negative_cases {
            assert!(
                !is_instant_play_release_title(title),
                "expected non-instant-play for: {title}"
            );
        }
    }

    #[test]
    fn refresh_missing_artwork_limit_clamping_and_candidate_selection() {
        assert_eq!(clamp_refresh_artwork_limit(None), 12);
        assert_eq!(clamp_refresh_artwork_limit(Some(0)), 1);
        assert_eq!(clamp_refresh_artwork_limit(Some(1)), 1);
        assert_eq!(clamp_refresh_artwork_limit(Some(15)), 15);
        assert_eq!(clamp_refresh_artwork_limit(Some(24)), 24);
        assert_eq!(clamp_refresh_artwork_limit(Some(999)), 24);

        let store = Store::open_in_memory().unwrap();
        let now = Utc::now();

        let insert_installed = |source_id: &str, game_id: &str, title: &str| {
            store
                .upsert_installed_game(&InstalledGameRecord {
                    source_id: source_id.to_string(),
                    game_id: game_id.to_string(),
                    version: "1.0".to_string(),
                    platform: "windows".to_string(),
                    title: title.to_string(),
                    install_path: format!("/games/{game_id}"),
                    size_bytes: 1_000_000,
                    playtime_seconds: 0,
                    last_played_at: None,
                    installed_at: now,
                })
                .unwrap();
        };

        insert_installed("local-share", "missing-installed", "Alpha Missing");
        insert_installed("local-share", "empty-cache-installed", "Beta Retry");
        insert_installed("local-share", "custom-cover-installed", "Gamma Custom");
        insert_installed("local-share", "cached-cover-installed", "Delta Cached");
        insert_installed("local-share", "manifest-cover-installed", "Epsilon Manifest");

        store
            .upsert_game_properties(&GamePropertiesRecord {
                source_id: "local-share".to_string(),
                game_id: "custom-cover-installed".to_string(),
                custom_cover_path: Some("/covers/gamma.png".to_string()),
                ..GamePropertiesRecord::default()
            })
            .unwrap();

        store
            .upsert_cached_metadata(&opendepot_store::CachedGameMetadata {
                normalized_title: "beta retry".to_string(),
                resolved_title: "Beta Retry".to_string(),
                cover_url: Some("   ".to_string()),
                fetched_at: now,
                ..opendepot_store::CachedGameMetadata::default()
            })
            .unwrap();

        store
            .upsert_cached_metadata(&opendepot_store::CachedGameMetadata {
                normalized_title: "delta cached".to_string(),
                resolved_title: "Delta Cached".to_string(),
                cover_url: Some("https://cdn.example.org/delta.jpg".to_string()),
                fetched_at: now,
                ..opendepot_store::CachedGameMetadata::default()
            })
            .unwrap();

        let manifest_with_cover = ManifestDocument {
            payload: ManifestPayload {
                schema_version: SCHEMA_VERSION,
                source_id: "local-share".to_string(),
                game_id: "manifest-cover-installed".to_string(),
                version: "1.0".to_string(),
                platform: "windows".to_string(),
                title: "Epsilon Manifest".to_string(),
                release_date: now,
                metadata: GameMetadata {
                    summary: "Summary".to_string(),
                    genres: vec!["Action".to_string()],
                    license: "MIT".to_string(),
                    cover_url: Some("https://cdn.example.org/epsilon.jpg".to_string()),
                    hero_url: None,
                    logo_url: None,
                    external_ids: ExternalIds::default(),
                },
                distribution: DistributionInfo {
                    protocol: "local".to_string(),
                    torrent_url: None,
                    magnet_uri: None,
                    infohash_v1: None,
                    infohash_v2: None,
                    iroh_node_id: None,
                    web_seeds: Vec::new(),
                    total_size_bytes: 1_000_000,
                    critical_files: Vec::new(),
                    files_manifest: Vec::new(),
                },
                launch: LaunchConfig {
                    executable: "game.exe".to_string(),
                    args: Vec::new(),
                    working_dir: ".".to_string(),
                    env: BTreeMap::new(),
                    prerequisites: Vec::new(),
                    linux_compat: None,
                    save_paths: Vec::new(),
                },
                mods: Vec::new(),
            },
            attestations: Vec::new(),
        };
        store.save_manifest(&manifest_with_cover).unwrap();

        store
            .upsert_external_source(&ExternalSourceRecord {
                source_id: "ext-src".to_string(),
                name: "ExtSrc".to_string(),
                url: "https://example.org/ext.json".to_string(),
                entry_count: 3,
                last_synced_at: now,
            })
            .unwrap();

        let make_ext = |key: &str, title: &str, cover: Option<&str>, date: &str| {
            opendepot_store::ExternalDownloadRecord {
                download_key: key.to_string(),
                source_id: "ext-src".to_string(),
                source_name: "ExtSrc".to_string(),
                raw_title: title.to_string(),
                clean_title: title.to_string(),
                normalized_title: normalize_game_title(title),
                file_size_text: "5 GB".to_string(),
                file_size_bytes: 5_000_000_000,
                uris: vec![
                    "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".to_string(),
                ],
                upload_date: Some(date.to_string()),
                steam_app_id: None,
                cover_url: cover.map(str::to_string),
                hero_url: None,
                summary: None,
                genres: vec![],
            }
        };

        store
            .replace_external_downloads(
                "ext-src",
                &[
                    make_ext("k-dup", "Alpha Missing", None, "2026-12-24"),
                    make_ext("k-ext-miss", "Zeta External Missing", None, "2026-12-23"),
                    make_ext(
                        "k-ext-has",
                        "Eta External Covered",
                        Some("https://cdn.example.org/eta.jpg"),
                        "2026-12-22",
                    ),
                ],
            )
            .unwrap();

        let candidates = collect_missing_artwork_candidates(&store).unwrap();
        let norms: Vec<&str> = candidates.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(norms.len(), 3);
        assert!(norms[0..2].contains(&"alpha missing"));
        assert!(norms[0..2].contains(&"beta retry"));
        assert_eq!(norms[2], "zeta external missing");
        assert!(!norms.contains(&"gamma custom"));
        assert!(!norms.contains(&"delta cached"));
        assert!(!norms.contains(&"epsilon manifest"));
        assert!(!norms.contains(&"eta external covered"));
    }
}
