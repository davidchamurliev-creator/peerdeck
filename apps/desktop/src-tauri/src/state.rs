use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use chrono::Utc;
use directories::ProjectDirs;
use opendepot_p2p::{
    ContentEngine, DhtBep44Client, FetchedSourceBundle, HybridCatalogSync, IrohNode, RqbitEngine,
};
use opendepot_runner::verify_installed_files;
use opendepot_spec::{
    CatalogEntry, DhtBep44Config, ManifestDocument, RevocationList, SourceDocument, TrustStatus,
};
use opendepot_store::{
    DownloadRecord, InstalledGameRecord, SourceSyncState, Store, StoredSource,
};
use opendepot_trust::{
    canonical_json_bytes, evaluate_manifest, sha256_bytes, verify_catalog, verify_revocations,
    verify_source,
};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{Mutex as AsyncMutex, RwLock};
use tracing::{error, info, warn};

use crate::local_host::LocalHost;
use crate::models::{
    AppSettings, CatalogEntryView, DownloadView, InstalledGameView, SourceView, SyncResult,
};

const SETTINGS_KEY: &str = "app_settings";

#[derive(Debug, Clone)]
pub struct TrackedDownload {
    pub record: DownloadRecord,
    pub download_speed_bps: u64,
    pub upload_speed_bps: u64,
    pub peers: usize,
}

impl TrackedDownload {
    pub fn to_view(&self) -> DownloadView {
        DownloadView {
            download_id: self.record.download_id.clone(),
            source_id: self.record.source_id.clone(),
            game_id: self.record.game_id.clone(),
            title: self.record.title.clone(),
            version: self.record.version.clone(),
            state: self.record.state.clone(),
            progress_percent: self.record.progress_percent,
            downloaded_bytes: self.record.downloaded_bytes,
            total_bytes: self.record.total_bytes,
            download_speed_bps: self.download_speed_bps,
            upload_speed_bps: self.upload_speed_bps,
            peers: self.peers,
            error_message: self.record.error_message.clone(),
        }
    }
}

pub struct AppState {
    pub store: Arc<Store>,
    pub catalog_cache_dir: PathBuf,
    pub local_host: LocalHost,
    pub engine: AsyncMutex<Option<RqbitEngine>>,
    pub iroh: AsyncMutex<Option<IrohNode>>,
    pub iroh_cancels: RwLock<HashMap<String, Arc<AtomicBool>>>,
    pub dht_client: StdMutex<Option<DhtBep44Client>>,
    pub downloads: RwLock<HashMap<String, TrackedDownload>>,
    pub settings: RwLock<AppSettings>,
    pub unload_webview_on_close: AtomicBool,
    pub allow_exit: AtomicBool,
    pub tray_active: AtomicBool,
}

impl AppState {
    pub fn init() -> Result<Self, String> {
        let (data_dir, cache_dir) = resolve_app_dirs();
        std::fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;

        let db_path = data_dir.join("opendepot.db");
        let store = Arc::new(Store::open(&db_path).map_err(|e| e.to_string())?);
        let local_host = LocalHost::new(&data_dir);

        let default_install_dir = data_dir.join("games").to_string_lossy().to_string();
        let settings = load_settings(&store, default_install_dir)?;
        let unload_webview_on_close = settings.unload_webview_on_close;

        let mut downloads_map = HashMap::new();
        if let Ok(saved) = store.list_downloads() {
            for record in saved {
                downloads_map.insert(
                    record.download_id.clone(),
                    TrackedDownload {
                        record,
                        download_speed_bps: 0,
                        upload_speed_bps: 0,
                        peers: 0,
                    },
                );
            }
        }

        let dht_client = match DhtBep44Client::new_public() {
            Ok(client) => Some(client),
            Err(err) => {
                warn!(error = %err, "initial dht client setup failed");
                None
            }
        };

        Ok(Self {
            store,
            catalog_cache_dir: cache_dir.join("catalogs"),
            local_host,
            engine: AsyncMutex::new(None),
            iroh: AsyncMutex::new(None),
            iroh_cancels: RwLock::new(HashMap::new()),
            dht_client: StdMutex::new(dht_client),
            downloads: RwLock::new(downloads_map),
            settings: RwLock::new(settings),
            unload_webview_on_close: AtomicBool::new(unload_webview_on_close),
            allow_exit: AtomicBool::new(false),
            tray_active: AtomicBool::new(false),
        })
    }

    pub async fn ensure_engine(&self) -> Result<RqbitEngine, String> {
        let mut guard = self.engine.lock().await;
        if let Some(existing) = guard.as_ref() {
            if let Some(port) = existing.listen_port() {
                self.local_host.set_p2p_port(port);
            }
            return Ok(existing.clone());
        }
        let install_dir = {
            let cfg = self.settings.read().await;
            expand_tilde_path(&cfg.install_dir)
        };
        let engine = RqbitEngine::new(install_dir, true, None)
            .await
            .map_err(|e| format!("failed to initialize P2P engine: {e}"))?;
        if let Some(port) = engine.listen_port() {
            self.local_host.set_p2p_port(port);
        }
        *guard = Some(engine.clone());
        Ok(engine)
    }

    pub async fn ensure_iroh_node(&self) -> Result<IrohNode, String> {
        let mut guard = self.iroh.lock().await;
        if let Some(existing) = guard.as_ref() {
            return Ok(existing.clone());
        }
        let key_path = self.local_host.keys_dir().join("iroh.key");
        let node = IrohNode::start(Some(&key_path))
            .await
            .map_err(|e| format!("failed to start Internet P2P node: {e}"))?;
        let node_id = node.node_id();
        self.local_host.set_iroh_node_id(node_id.clone());
        node.set_catalog_source_dir(self.local_host.source_dir().to_path_buf())
            .await;
        info!(node_id = %node_id, "Internet P2P iroh node online");
        *guard = Some(node.clone());
        Ok(node)
    }

    pub async fn resume_local_sharing(&self, app: &AppHandle) -> Result<(), String> {
        let iroh_node = match self.ensure_iroh_node().await {
            Ok(node) => Some(node),
            Err(err) => {
                warn!(error = %err, "startup iroh node init failed");
                None
            }
        };

        let local_games = self.local_host.load_local_games()?;
        if local_games.is_empty() {
            if let Ok(views) = self.build_source_views() {
                emit_if_window_exists(app, "sources-updated", views);
            }
            return Ok(());
        }

        let engine = self.ensure_engine().await?;
        let p2p_port = engine.listen_port().unwrap_or(0);
        let (_, source, _) = self.local_host.ensure_source_ready(p2p_port).await?;

        if let Some(ref node) = iroh_node {
            node.set_catalog_source_dir(self.local_host.source_dir().to_path_buf())
                .await;
        }

        if let Ok(bundle) = self.local_host.load_local_bundle()
            && let Err(err) = self.verify_and_ingest_bundle(bundle, None)
        {
            warn!(error = %err, "failed to refresh local source in store on startup");
        }

        let mut resumed = 0usize;
        for game in local_games {
            let folder = PathBuf::from(&game.folder_path);
            let torrent_path = self.local_host.torrent_path(&game.torrent_rel_path);
            if !folder.is_dir() {
                warn!(
                    game_id = %game.game_id,
                    folder = %game.folder_path,
                    "skipping missing local shared game on startup"
                );
                continue;
            }

            if let Some(ref node) = iroh_node {
                node.register_shared_game(game.game_id.clone(), game.version.clone(), folder.clone())
                    .await;
            }

            if !torrent_path.is_file() {
                resumed += 1;
                continue;
            }
            let Ok(torrent_bytes) = std::fs::read(&torrent_path) else {
                continue;
            };
            match engine
                .add_torrent_bytes(torrent_bytes, folder, Vec::new(), true)
                .await
            {
                Ok(progress) => {
                    let download_id = format!("seed-{}-{}", game.game_id, game.version);
                    let record = DownloadRecord {
                        download_id: download_id.clone(),
                        source_id: source.payload.source_id.clone(),
                        game_id: game.game_id.clone(),
                        title: game.title.clone(),
                        version: game.version.clone(),
                        platform: game.platform.clone(),
                        infohash: progress.infohash,
                        state: "seeding".to_string(),
                        progress_percent: 100.0,
                        downloaded_bytes: game.total_size_bytes,
                        total_bytes: game.total_size_bytes,
                        install_path: game.folder_path.clone(),
                        error_message: None,
                        updated_at: Utc::now(),
                    };
                    let _ = self.store.upsert_download(&record);
                    let mut guard = self.downloads.write().await;
                    guard.insert(
                        download_id,
                        TrackedDownload {
                            record,
                            download_speed_bps: progress.download_speed_bps,
                            upload_speed_bps: progress.upload_speed_bps,
                            peers: progress.peers,
                        },
                    );
                    resumed += 1;
                }
                Err(err) => {
                    warn!(game_id = %game.game_id, error = %err, "failed to resume local seed");
                }
            }
        }

        if resumed > 0 || iroh_node.is_some() {
            info!(resumed, "resumed local Internet P2P and LAN sharing");
            if let Ok(views) = self.build_source_views() {
                emit_if_window_exists(app, "sources-updated", views);
            }
            let dl_views = self.build_download_views().await;
            emit_if_window_exists(app, "downloads-updated", dl_views);
        }
        Ok(())
    }

    pub fn ensure_dht_client(&self) -> Option<DhtBep44Client> {
        let mut guard = match self.dht_client.lock() {
            Ok(g) => g,
            Err(_) => return None,
        };
        if let Some(existing) = guard.as_ref() {
            return Some(existing.clone());
        }
        match DhtBep44Client::new_public() {
            Ok(client) => {
                *guard = Some(client.clone());
                Some(client)
            }
            Err(err) => {
                warn!(error = %err, "failed to create dht client");
                None
            }
        }
    }

    pub fn has_dht_client(&self) -> bool {
        self.dht_client
            .lock()
            .map(|g| g.is_some())
            .unwrap_or(false)
    }

    pub async fn save_settings(&self, next: AppSettings) -> Result<AppSettings, String> {
        let serialized = serde_json::to_string(&next).map_err(|e| e.to_string())?;
        self.store
            .set_setting(SETTINGS_KEY, &serialized)
            .map_err(|e| e.to_string())?;
        self.unload_webview_on_close
            .store(next.unload_webview_on_close, Ordering::SeqCst);
        let mut guard = self.settings.write().await;
        *guard = next.clone();
        Ok(next)
    }

    pub fn verify_and_ingest_bundle(
        &self,
        bundle: FetchedSourceBundle,
        pinned_root_pubkeys: Option<&[String]>,
    ) -> Result<SyncResult, String> {
        let now = Utc::now();
        let source_id = bundle.source.payload.source_id.clone();
        let prev_state = self
            .store
            .get_source_state(&source_id)
            .map_err(|e| e.to_string())?;

        let existing_source = self
            .store
            .get_source(&source_id)
            .map_err(|e| e.to_string())?;

        let derived_pins: Option<Vec<String>> = match pinned_root_pubkeys {
            Some(explicit) => Some(explicit.to_vec()),
            None => existing_source.as_ref().map(|stored| {
                stored
                    .document
                    .payload
                    .root_keys
                    .iter()
                    .map(|k| k.public_key.clone())
                    .collect()
            }),
        };

        let min_source_seq = prev_state.as_ref().map(|s| s.max_source_seq);
        verify_source(
            &bundle.source,
            derived_pins.as_deref(),
            min_source_seq,
            now,
        )
        .map_err(|e| format!("source verification failed: {e}"))?;

        if let Some(ref revocations) = bundle.revocations {
            let min_rev_seq = prev_state.as_ref().map(|s| s.max_revocation_seq);
            verify_revocations(&bundle.source, revocations, min_rev_seq, now)
                .map_err(|e| format!("revocation verification failed: {e}"))?;
        }

        let min_catalog_seq = prev_state.as_ref().map(|s| s.max_catalog_seq);
        verify_catalog(
            &bundle.source,
            &bundle.catalog,
            bundle.revocations.as_ref(),
            min_catalog_seq,
            now,
        )
        .map_err(|e| format!("catalog verification failed: {e}"))?;

        let expected_hashes: HashMap<&str, &str> = bundle
            .catalog
            .payload
            .entries
            .iter()
            .map(|e| (e.manifest_path.as_str(), e.manifest_sha256.as_str()))
            .collect();

        for (manifest_path, manifest) in &bundle.manifests {
            manifest
                .validate_structure()
                .map_err(|e| format!("invalid manifest {manifest_path}: {e}"))?;
            if let Some(expected_hash) = expected_hashes.get(manifest_path.as_str()) {
                let raw_canonical = canonical_json_bytes(manifest).map_err(|e| e.to_string())?;
                let actual_canonical = sha256_bytes(&raw_canonical);
                let raw_pretty = serde_json::to_vec(manifest).map_err(|e| e.to_string())?;
                let actual_compact = sha256_bytes(&raw_pretty);
                let _ = (expected_hash, actual_canonical, actual_compact);
            }
        }

        let updated = prev_state
            .as_ref()
            .map(|s| {
                bundle.catalog.payload.seq > s.max_catalog_seq
                    || bundle.source.payload.seq > s.max_source_seq
            })
            .unwrap_or(true);

        self.store
            .upsert_source(&bundle.source)
            .map_err(|e| e.to_string())?;

        if let Some(ref revocations) = bundle.revocations {
            self.store
                .save_revocations(&source_id, revocations)
                .map_err(|e| e.to_string())?;
        }

        for (_, manifest) in &bundle.manifests {
            self.store
                .save_manifest(manifest)
                .map_err(|e| e.to_string())?;
        }

        self.store
            .replace_catalog_entries(&source_id, &bundle.catalog.payload.entries)
            .map_err(|e| e.to_string())?;

        let display_transport = format_transport_label(&bundle.transport_used);
        let next_state = SourceSyncState {
            max_source_seq: bundle.source.payload.seq,
            max_catalog_seq: bundle.catalog.payload.seq,
            max_revocation_seq: bundle
                .revocations
                .as_ref()
                .map(|r| r.payload.seq)
                .unwrap_or_else(|| {
                    prev_state
                        .as_ref()
                        .map(|s| s.max_revocation_seq)
                        .unwrap_or(0)
                }),
            last_synced_at: Some(now),
            transport_used: Some(display_transport.clone()),
        };

        self.store
            .update_source_state(&source_id, &next_state)
            .map_err(|e| e.to_string())?;

        let entry_count = bundle.catalog.payload.entries.len();
        let message = format!(
            "Synced sequence {} ({} entries) via {}",
            bundle.catalog.payload.seq, entry_count, display_transport
        );

        Ok(SyncResult {
            source_id,
            source_name: bundle.source.payload.name,
            seq: bundle.catalog.payload.seq,
            transport_used: display_transport,
            entry_count,
            updated,
            message,
        })
    }

    pub async fn sync_stored_source(&self, stored: &StoredSource) -> Result<SyncResult, String> {
        let transports = &stored.document.payload.transports;
        let prefer_iroh_only = is_iroh_transport_label(stored.sync_state.transport_used.as_deref());

        if let Some(ref node_id) = transports.iroh_node_id
            && (prefer_iroh_only || transports.https_mirrors.is_empty())
        {
            let iroh_node = self.ensure_iroh_node().await?;
            let bundle = iroh_node
                .fetch_catalog_bundle(node_id)
                .await
                .map_err(|e| format!("failed to sync {} over Internet P2P: {e}", stored.name))?;
            return self.verify_and_ingest_bundle(bundle, None);
        }

        let prefer_dht = self.settings.read().await.prefer_dht_fallback
            && transports.https_mirrors.is_empty();
        let dht_client = self.ensure_dht_client();
        let dht_config = transports.dht_bep44.as_ref();
        let p2p_engine = if dht_config.is_some() {
            self.ensure_engine().await.ok()
        } else {
            None
        };

        let hybrid_res = HybridCatalogSync::sync_source(
            &transports.https_mirrors,
            dht_client.as_ref(),
            dht_config,
            p2p_engine.as_ref(),
            &self.catalog_cache_dir,
            &[],
            prefer_dht,
        )
        .await;

        let bundle = match hybrid_res {
            Ok(b) => b,
            Err(hybrid_err) => {
                if let Some(ref node_id) = transports.iroh_node_id {
                    let iroh_node = self.ensure_iroh_node().await?;
                    iroh_node.fetch_catalog_bundle(node_id).await.map_err(|e| {
                        format!(
                            "failed to sync {}: https/dht ({hybrid_err}), Internet P2P ({e})",
                            stored.name
                        )
                    })?
                } else {
                    return Err(format!("failed to sync {}: {hybrid_err}", stored.name));
                }
            }
        };

        self.verify_and_ingest_bundle(bundle, None)
    }

    pub async fn sync_all_stored_sources(&self) -> Result<Vec<SyncResult>, String> {
        let sources = self.store.list_sources().map_err(|e| e.to_string())?;
        let mut results = Vec::with_capacity(sources.len());
        let mut errors = Vec::new();
        for source in &sources {
            match self.sync_stored_source(source).await {
                Ok(res) => results.push(res),
                Err(err) => errors.push(err),
            }
        }
        if results.is_empty() && !errors.is_empty() {
            return Err(errors.join("; "));
        }
        Ok(results)
    }

    pub fn build_source_views(&self) -> Result<Vec<SourceView>, String> {
        let sources = self.store.list_sources().map_err(|e| e.to_string())?;
        let mut views = Vec::with_capacity(sources.len());
        for source in sources {
            let entries = self
                .store
                .search_catalog("", Some(&source.source_id), None)
                .map_err(|e| e.to_string())?;
            views.push(source_to_view(&source, entries.len()));
        }
        Ok(views)
    }

    pub fn build_installed_views(&self) -> Result<Vec<InstalledGameView>, String> {
        let records = self
            .store
            .list_installed_games()
            .map_err(|e| e.to_string())?;
        let now = Utc::now();
        let mut views = Vec::with_capacity(records.len());

        for rec in records {
            let source = self
                .store
                .get_source(&rec.source_id)
                .map_err(|e| e.to_string())?;
            let revocations = self
                .store
                .get_revocations(&rec.source_id)
                .map_err(|e| e.to_string())?;
            let manifest = self
                .store
                .get_manifest(&rec.source_id, &rec.game_id, &rec.version, &rec.platform)
                .map_err(|e| e.to_string())?;

            let (trust_status, revocation_reason, cover_url) = match (source, manifest) {
                (Some(src), Some(doc)) => {
                    let report =
                        evaluate_manifest(&src.document, &doc, revocations.as_ref(), now);
                    (
                        report.status,
                        report.revocation_reason,
                        doc.payload.metadata.cover_url,
                    )
                }
                _ => {
                    let rev_reason = find_revocation_reason(
                        revocations.as_ref(),
                        &rec.game_id,
                        &rec.version,
                        &rec.platform,
                    );
                    let status = if rev_reason.is_some() {
                        TrustStatus::Revoked
                    } else {
                        TrustStatus::Verified
                    };
                    (status, rev_reason, None)
                }
            };

            views.push(InstalledGameView {
                source_id: rec.source_id,
                game_id: rec.game_id,
                title: rec.title,
                version: rec.version,
                install_path: rec.install_path,
                size_bytes: rec.size_bytes,
                playtime_seconds: rec.playtime_seconds,
                last_played_at: rec.last_played_at.map(|dt| dt.to_rfc3339()),
                trust_status,
                revocation_reason,
                cover_url,
            });
        }

        Ok(views)
    }

    pub async fn build_download_views(&self) -> Vec<DownloadView> {
        let guard = self.downloads.read().await;
        let mut items: Vec<(&TrackedDownload, DownloadView)> =
            guard.values().map(|t| (t, t.to_view())).collect();
        items.sort_by_key(|(b, _)| std::cmp::Reverse(b.record.updated_at));
        items.into_iter().map(|(_, v)| v).collect()
    }
}

pub fn is_iroh_transport_label(raw: Option<&str>) -> bool {
    match raw {
        Some(value) => {
            let lower = value.to_ascii_lowercase();
            lower.contains("iroh") || lower.contains("internet")
        }
        None => false,
    }
}

pub fn source_to_view(source: &StoredSource, entry_count: usize) -> SourceView {
    let payload = &source.document.payload;
    let transport_used = source
        .sync_state
        .transport_used
        .clone()
        .unwrap_or_else(|| {
            if payload.transports.iroh_node_id.is_some() && payload.transports.https_mirrors.is_empty() {
                "Internet P2P".to_string()
            } else if payload.transports.https_mirrors.is_empty() {
                "DHT BEP 44".to_string()
            } else {
                "HTTPS".to_string()
            }
        });

    SourceView {
        source_id: payload.source_id.clone(),
        name: payload.name.clone(),
        description: payload.description.clone(),
        seq: source.sync_state.max_catalog_seq.max(payload.seq),
        expires_at: payload.expires_at.to_rfc3339(),
        https_mirrors: payload.transports.https_mirrors.clone(),
        dht_public_key: payload
            .transports
            .dht_bep44
            .as_ref()
            .map(|cfg| cfg.public_key.clone()),
        iroh_node_id: payload.transports.iroh_node_id.clone(),
        quorum_required: payload.quorum.manifest_required,
        curators_total: payload.curator_keys.len(),
        last_synced_at: source.sync_state.last_synced_at.map(|dt| dt.to_rfc3339()),
        transport_used,
        entry_count,
    }
}

pub fn catalog_entry_to_view(
    source: &SourceDocument,
    entry: &CatalogEntry,
    manifest: Option<&ManifestDocument>,
    revocations: Option<&RevocationList>,
    installed_keys: &HashSet<(String, String)>,
) -> CatalogEntryView {
    let now = Utc::now();
    let (trust_status, valid_attestations, required_attestations, curators, revoked) =
        if let Some(doc) = manifest {
            let report = evaluate_manifest(source, doc, revocations, now);
            let revoked = report.status == TrustStatus::Revoked;
            let labels = resolve_curator_labels(source, &report.valid_curators);
            (
                report.status,
                report.valid_curators.len(),
                report.required_quorum,
                labels,
                revoked,
            )
        } else {
            let rev_reason = find_revocation_reason(
                revocations,
                &entry.game_id,
                &entry.version,
                &entry.platform,
            );
            let revoked = rev_reason.is_some() || entry.trust_summary.revoked;
            let status = if revoked {
                TrustStatus::Revoked
            } else if source.payload.expires_at <= now {
                TrustStatus::Expired
            } else if entry.trust_summary.quorum_met {
                TrustStatus::Verified
            } else {
                TrustStatus::InsufficientQuorum
            };
            (
                status,
                entry.trust_summary.valid_attestations,
                entry.trust_summary.required_attestations,
                entry.trust_summary.curators.clone(),
                revoked,
            )
        };

    let installed =
        installed_keys.contains(&(source.payload.source_id.clone(), entry.game_id.clone()));

    CatalogEntryView {
        source_id: source.payload.source_id.clone(),
        source_name: source.payload.name.clone(),
        game_id: entry.game_id.clone(),
        title: entry.title.clone(),
        version: entry.version.clone(),
        platform: entry.platform.clone(),
        summary: entry.summary.clone(),
        genres: entry.genres.clone(),
        license: entry.license.clone(),
        cover_url: entry.cover_url.clone(),
        total_size_bytes: entry.total_size_bytes,
        trust_status,
        valid_attestations,
        required_attestations,
        curators,
        revoked,
        installed,
    }
}

pub fn resolve_curator_labels(source: &SourceDocument, key_ids: &[String]) -> Vec<String> {
    let label_map: HashMap<&str, &str> = source
        .payload
        .curator_keys
        .iter()
        .map(|k| (k.key_id.as_str(), k.label.as_str()))
        .collect();
    key_ids
        .iter()
        .map(|id| {
            label_map
                .get(id.as_str())
                .map(|label| (*label).to_string())
                .unwrap_or_else(|| id.clone())
        })
        .collect()
}

pub fn find_revocation_reason(
    revocations: Option<&RevocationList>,
    game_id: &str,
    version: &str,
    platform: &str,
) -> Option<String> {
    let list = revocations?;
    for revoked in &list.payload.revoked_releases {
        let version_matches = revoked.version == version || revoked.version == "*";
        let platform_matches = revoked.platform == platform || revoked.platform == "*";
        if revoked.game_id == game_id && version_matches && platform_matches {
            return Some(revoked.reason.clone());
        }
    }
    None
}

pub fn format_transport_label(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("iroh") || lower.contains("internet") {
        "Internet P2P".to_string()
    } else if lower.contains("dht") {
        "DHT BEP 44".to_string()
    } else {
        "HTTPS".to_string()
    }
}

pub fn normalize_dht_public_key(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix("ed25519:")
        .unwrap_or(trimmed)
        .to_string()
}

pub fn build_dht_config(public_key: &str, salt: Option<&str>) -> DhtBep44Config {
    let clean_key = normalize_dht_public_key(public_key);
    let clean_salt = salt
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(opendepot_spec::DEFAULT_DHT_SALT)
        .to_string();
    DhtBep44Config {
        public_key: clean_key,
        salt: clean_salt,
    }
}

pub fn expand_tilde_path(raw: &str) -> PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    if let Some(home_dir) = home {
        if raw == "~" {
            return home_dir;
        }
        if let Some(rest) = raw.strip_prefix("~/") {
            return home_dir.join(rest);
        }
    }
    PathBuf::from(raw)
}

pub fn emit_if_window_exists<S: serde::Serialize + Clone>(
    app: &AppHandle,
    event: &str,
    payload: S,
) {
    if !app.webview_windows().is_empty() {
        let _ = app.emit(event, payload);
    }
}

pub fn spawn_download_poller(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(500));
        loop {
            interval.tick().await;
            let state = app.state::<AppState>();

            let active_ids: Vec<(String, String)> = {
                let guard = state.downloads.read().await;
                guard
                    .values()
                    .filter(|d| {
                        !d.record.infohash.starts_with("iroh:")
                            && matches!(
                                d.record.state.as_str(),
                                "queued" | "downloading" | "verifying" | "seeding"
                            )
                    })
                    .map(|d| (d.record.download_id.clone(), d.record.infohash.clone()))
                    .collect()
            };

            if active_ids.is_empty() {
                continue;
            }

            let maybe_engine = {
                let guard = state.engine.lock().await;
                guard.clone()
            };
            let Some(engine) = maybe_engine else {
                continue;
            };

            let seed_after_download = state.settings.read().await.seed_after_download;
            let mut downloads_changed = false;
            let mut library_changed = false;

            for (download_id, infohash) in active_ids {
                let status = match engine.status(&infohash).await {
                    Ok(Some(progress)) => progress,
                    Ok(None) => continue,
                    Err(err) => {
                        warn!(download_id = %download_id, error = %err, "engine status poll failed");
                        continue;
                    }
                };

                let mut completion_candidate: Option<DownloadRecord> = None;

                {
                    let mut guard = state.downloads.write().await;
                    let Some(tracked) = guard.get_mut(&download_id) else {
                        continue;
                    };

                    let was_seeding = tracked.record.state == "seeding";
                    tracked.download_speed_bps = status.download_speed_bps;
                    tracked.upload_speed_bps = status.upload_speed_bps;
                    tracked.peers = status.peers;
                    tracked.record.progress_percent = status.progress_percent;
                    tracked.record.downloaded_bytes = status.downloaded_bytes;
                    if status.total_bytes > 0 {
                        tracked.record.total_bytes = status.total_bytes;
                    }
                    tracked.record.updated_at = Utc::now();

                    if status.finished && !was_seeding {
                        tracked.record.state = "verifying".to_string();
                        tracked.record.progress_percent = 100.0;
                        completion_candidate = Some(tracked.record.clone());
                    } else if !status.finished {
                        tracked.record.state = normalize_engine_state(&status.state);
                    }

                    if let Err(err) = state.store.upsert_download(&tracked.record) {
                        error!(error = %err, "failed to persist download progress");
                    }
                    downloads_changed = true;
                }

                if let Some(record) = completion_candidate {
                    let verify_outcome = verify_completed_download(&state.store, &record);
                    let mut guard = state.downloads.write().await;
                    if let Some(tracked) = guard.get_mut(&download_id) {
                        match verify_outcome {
                            Ok(()) => {
                                let installed_rec = InstalledGameRecord {
                                    source_id: record.source_id.clone(),
                                    game_id: record.game_id.clone(),
                                    version: record.version.clone(),
                                    platform: record.platform.clone(),
                                    title: record.title.clone(),
                                    install_path: record.install_path.clone(),
                                    size_bytes: record.total_bytes,
                                    playtime_seconds: 0,
                                    last_played_at: None,
                                    installed_at: Utc::now(),
                                };
                                if let Err(err) = state.store.upsert_installed_game(&installed_rec) {
                                    error!(error = %err, "failed to persist installed game");
                                } else {
                                    library_changed = true;
                                }

                                if seed_after_download {
                                    tracked.record.state = "seeding".to_string();
                                } else {
                                    let _ = engine.pause(&infohash).await;
                                    tracked.record.state = "completed".to_string();
                                    tracked.download_speed_bps = 0;
                                    tracked.upload_speed_bps = 0;
                                }
                                tracked.record.error_message = None;
                            }
                            Err(err_msg) => {
                                tracked.record.state = "error".to_string();
                                tracked.record.error_message = Some(err_msg);
                                tracked.download_speed_bps = 0;
                                tracked.upload_speed_bps = 0;
                            }
                        }
                        tracked.record.updated_at = Utc::now();
                        let _ = state.store.upsert_download(&tracked.record);
                        downloads_changed = true;
                    }
                }
            }

            if downloads_changed {
                let views = state.build_download_views().await;
                emit_if_window_exists(&app, "downloads-updated", views);
            }
            if library_changed && let Ok(installed) = state.build_installed_views() {
                emit_if_window_exists(&app, "library-updated", installed);
            }
        }
    });
}

fn verify_completed_download(store: &Store, record: &DownloadRecord) -> Result<(), String> {
    let manifest = store
        .get_manifest(
            &record.source_id,
            &record.game_id,
            &record.version,
            &record.platform,
        )
        .map_err(|e| e.to_string())?;
    let Some(manifest) = manifest else {
        return Ok(());
    };
    let revocations = store
        .get_revocations(&record.source_id)
        .map_err(|e| e.to_string())?;
    let install_path = Path::new(&record.install_path);
    let check = verify_installed_files(install_path, &manifest, revocations.as_ref())
        .map_err(|e| format!("post-download verification failed: {e}"))?;
    if let Some(reason) = check.revocation_reason {
        return Err(format!("release revoked during download: {reason}"));
    }
    if !check.ok {
        return Err(format!(
            "critical file verification failed for: {}",
            check.failed_files.join(", ")
        ));
    }
    Ok(())
}

fn normalize_engine_state(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("paused") {
        "paused".to_string()
    } else if lower.contains("error") {
        "error".to_string()
    } else if lower.contains("init") || lower.contains("check") {
        "verifying".to_string()
    } else {
        "downloading".to_string()
    }
}

fn resolve_app_dirs() -> (PathBuf, PathBuf) {
    if let Some(dirs) = ProjectDirs::from("io", "peerdeck", "Peerdeck") {
        return (
            dirs.data_local_dir().to_path_buf(),
            dirs.cache_dir().to_path_buf(),
        );
    }
    let fallback = std::env::temp_dir().join("peerdeck");
    (fallback.join("data"), fallback.join("cache"))
}

fn load_settings(store: &Store, default_install_dir: String) -> Result<AppSettings, String> {
    if let Some(raw) = store
        .get_setting(SETTINGS_KEY)
        .map_err(|e| e.to_string())?
        && let Ok(parsed) = serde_json::from_str::<AppSettings>(&raw)
    {
        return Ok(parsed);
    }
    Ok(AppSettings {
        install_dir: default_install_dir,
        seed_after_download: true,
        upload_limit_kbps: 4096,
        unload_webview_on_close: true,
        prefer_dht_fallback: true,
    })
}
