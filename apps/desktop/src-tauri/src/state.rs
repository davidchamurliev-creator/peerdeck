use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use chrono::{Local, Timelike, Utc};
use directories::ProjectDirs;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use opendepot_p2p::{
    ContentEngine, DhtBep44Client, FetchedSourceBundle, HybridCatalogSync, IrohNode,
    LanDiscoveryService, RqbitEngine,
};
use opendepot_runner::{
    PowerActionMode, detect_battery_status, inspect_drive_space, is_hour_in_window,
    trigger_system_power_action, verify_installed_files,
};
use opendepot_saves::{SaveSnapshotBundle, load_game_trophies, summarize_trophies};
use opendepot_social::{
    PresenceActivity, PresenceHeartbeatPayload, SocialStore, generate_signing_key, sign_presence,
    signing_key_from_hex,
};
use opendepot_spec::{
    CatalogEntry, DhtBep44Config, ManifestDocument, RevocationList, SourceDocument, TrustStatus,
    validate_safe_relative_path,
};
use opendepot_store::{
    DownloadRecord, ExternalSourceRecord, InstalledGameRecord, LibraryFolderRecord,
    SourceSyncState, Store, StoredSource, SwarmPeerRecord, normalize_game_title,
};
use opendepot_trust::{
    canonical_json_bytes, evaluate_manifest, sha256_bytes, verify_catalog, verify_revocations,
    verify_source,
};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{Mutex as AsyncMutex, RwLock};
use tracing::{error, info, warn};

use crate::commands_social_saves::{
    CHANNEL_CHAT, CHANNEL_PRESENCE, CHANNEL_SAVES, CHANNEL_TRANSFER_OFFER,
    make_chat_channel_handler, make_presence_channel_handler, make_saves_channel_handler,
    make_transfer_offer_channel_handler,
};
use crate::local_host::LocalHost;
use crate::models::{
    AppSettings, CatalogEntryView, DeepLinkPayloadView, DownloadView, GameUpdateProgressEvent,
    InstalledGameView, LibraryFolderView, PowerActionCountdownEvent, SourceView, SyncResult,
    TransferOfferView,
};
use crate::swarm::{
    CHANNEL_SWARM, SwarmRpcRequest, announce_to_peers, collect_social_peer_ids,
    fetch_replicated_catalog_from_peer, make_swarm_channel_handler, persist_replicated_bundle,
    query_swarm_peers_from_peer, replicated_sources_root, restore_replicated_bundles_from_disk,
};
use crate::trophies_sync::{CHANNEL_TROPHIES, make_trophies_channel_handler};

const SETTINGS_KEY: &str = "app_settings";
pub const DEFAULT_GAMEPAD_DEADZONE: f32 = 0.24;
pub const MIN_GAMEPAD_DEADZONE: f32 = 0.10;
pub const MAX_GAMEPAD_DEADZONE: f32 = 0.50;

#[derive(Debug, Clone)]
pub struct TrackedDownload {
    pub record: DownloadRecord,
    pub download_speed_bps: u64,
    pub upload_speed_bps: u64,
    pub peers: usize,
    pub connection_type: Option<String>,
    pub target_folder_id: Option<String>,
    pub external_download_key: Option<String>,
    pub finalizing: bool,
}

impl TrackedDownload {
    pub fn to_view(&self) -> DownloadView {
        self.to_view_with_priority(0)
    }

    pub fn to_view_with_priority(&self, priority: i32) -> DownloadView {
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
            connection_type: self.connection_type.clone(),
            target_folder_id: self.target_folder_id.clone(),
            priority,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PendingSaveConflict {
    pub game_title: String,
    pub save_dir: PathBuf,
    pub remote_node_id: Option<String>,
    pub local_bundle: SaveSnapshotBundle,
    pub remote_bundle: SaveSnapshotBundle,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingGameUpdate {
    pub source_id: String,
    pub game_id: String,
    pub install_dir: String,
    pub mods_install_dir: String,
    pub target_version: String,
    pub paused_mod_ids: Vec<String>,
}

const MAX_PENDING_DEEP_LINKS: usize = 64;

pub struct AppState {
    pub store: Arc<Store>,
    pub db_path: PathBuf,
    pub catalog_cache_dir: PathBuf,
    pub saves_backup_dir: PathBuf,
    pub trophies_dir: PathBuf,
    pub screenshots_dir: PathBuf,
    pub local_host: LocalHost,
    pub engine: AsyncMutex<Option<RqbitEngine>>,
    pub iroh: AsyncMutex<Option<IrohNode>>,
    pub lan_discovery: Arc<LanDiscoveryService>,
    pub iroh_cancels: RwLock<HashMap<String, Arc<AtomicBool>>>,
    pub dht_client: StdMutex<Option<DhtBep44Client>>,
    pub downloads: RwLock<HashMap<String, TrackedDownload>>,
    pub download_priorities: StdMutex<HashMap<String, i32>>,
    pub settings: RwLock<AppSettings>,
    pub social_store: Arc<AsyncMutex<SocialStore>>,
    pub social_signing_key: opendepot_social::SigningKey,
    pub current_activity: Arc<RwLock<PresenceActivity>>,
    pub pending_save_conflicts: Arc<RwLock<HashMap<String, PendingSaveConflict>>>,
    pub pending_transfer_offers: Arc<AsyncMutex<Vec<TransferOfferView>>>,
    pub pending_game_updates: StdMutex<HashMap<String, PendingGameUpdate>>,
    pub pending_deep_links: StdMutex<Vec<DeepLinkPayloadView>>,
    pub paused_for_gameplay: RwLock<Vec<String>>,
    pub power_countdown_cancel: Arc<AtomicBool>,
    pub power_countdown_remaining: Arc<AtomicU32>,
    pub power_countdown_gen: Arc<AtomicU64>,
    pub paused_by_battery: Arc<AtomicBool>,
    pub paused_by_battery_ids: RwLock<Vec<String>>,
    pub prev_active_downloads_for_power: StdMutex<usize>,
    pub last_applied_schedule_limit_kbps: StdMutex<Option<u64>>,
    pub source_sync_errors: StdMutex<HashMap<String, String>>,
    pub hydrating_store_keys: StdMutex<HashSet<String>>,
    pub last_tracker_probe: StdMutex<Option<(bool, Option<u64>)>>,
    pub unload_webview_on_close: AtomicBool,
    pub gamepad_deadzone_milli: AtomicU32,
    pub gamepad_swap_confirm_cancel: AtomicBool,
    pub allow_exit: AtomicBool,
    pub tray_active: AtomicBool,
    pub tray_recent_games: StdMutex<Vec<(String, String)>>,
    pub started_at: Instant,
    pub metrics_system: StdMutex<System>,
    pub app_handle: Arc<StdMutex<Option<AppHandle>>>,
}

impl AppState {
    pub fn init() -> Result<Self, String> {
        let (data_dir, cache_dir) = resolve_app_dirs();
        fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;
        fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;

        let saves_backup_dir = data_dir.join("saves-backups");
        let trophies_dir = data_dir.join("trophies");
        let screenshots_dir = data_dir.join("screenshots");
        fs::create_dir_all(&saves_backup_dir).map_err(|e| e.to_string())?;
        fs::create_dir_all(&trophies_dir).map_err(|e| e.to_string())?;
        fs::create_dir_all(&screenshots_dir).map_err(|e| e.to_string())?;

        let db_path = data_dir.join("opendepot.db");
        let store = Arc::new(Store::open(&db_path).map_err(|e| e.to_string())?);
        let local_host = LocalHost::new(&data_dir);

        let default_install_dir = data_dir.join("games").to_string_lossy().to_string();
        let settings = load_settings(&store, default_install_dir)?;
        let unload_webview_on_close = settings.unload_webview_on_close;
        let gamepad_deadzone_milli = gamepad_deadzone_to_milli(settings.gamepad_deadzone);
        let gamepad_swap_confirm_cancel = settings.gamepad_swap_confirm_cancel;

        ensure_default_library_folder_in_store(&store, &settings.install_dir)?;

        let mut downloads_map = HashMap::new();
        if let Err(err) = normalize_interrupted_downloads(&store, &mut downloads_map) {
            warn!(error = %err, "failed to restore interrupted downloads on startup");
        }

        let dht_client = match DhtBep44Client::new_public() {
            Ok(client) => Some(client),
            Err(err) => {
                warn!(error = %err, "initial dht client setup failed");
                None
            }
        };

        let social_signing_key = load_or_create_social_key(&local_host.keys_dir().join("iroh.key"))?;
        let default_node_id = hex::encode(social_signing_key.verifying_key().to_bytes());
        let default_display_name = std::env::var("USER")
            .or_else(|_| std::env::var("USERNAME"))
            .or_else(|_| std::env::var("COMPUTERNAME"))
            .unwrap_or_else(|_| "Player".to_string());
        let social_path = data_dir.join("social_state.json");
        let social_store = SocialStore::load_or_init(&social_path, &default_node_id, &default_display_name)
            .map_err(|e| format!("failed to initialize social store: {e}"))?;
        let initial_lan_name = social_store.self_profile().display_name.clone();
        let initial_shared_count = local_host
            .load_local_games()
            .map(|g| g.len() as u32)
            .unwrap_or(0);
        let lan_discovery = Arc::new(LanDiscoveryService::new(
            default_node_id,
            initial_lan_name,
            current_os_name().to_string(),
            initial_shared_count,
        ));

        let mut metrics_system = System::new();
        let self_pid = Pid::from_u32(std::process::id());
        metrics_system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[self_pid]),
            true,
            ProcessRefreshKind::nothing().with_memory().with_cpu(),
        );

        Ok(Self {
            store,
            db_path,
            catalog_cache_dir: cache_dir.join("catalogs"),
            saves_backup_dir,
            trophies_dir,
            screenshots_dir,
            local_host,
            engine: AsyncMutex::new(None),
            iroh: AsyncMutex::new(None),
            lan_discovery,
            iroh_cancels: RwLock::new(HashMap::new()),
            dht_client: StdMutex::new(dht_client),
            downloads: RwLock::new(downloads_map),
            download_priorities: StdMutex::new(HashMap::new()),
            settings: RwLock::new(settings),
            social_store: Arc::new(AsyncMutex::new(social_store)),
            social_signing_key,
            current_activity: Arc::new(RwLock::new(PresenceActivity::Online)),
            pending_save_conflicts: Arc::new(RwLock::new(HashMap::new())),
            pending_transfer_offers: Arc::new(AsyncMutex::new(Vec::new())),
            pending_game_updates: StdMutex::new(HashMap::new()),
            pending_deep_links: StdMutex::new(Vec::new()),
            paused_for_gameplay: RwLock::new(Vec::new()),
            power_countdown_cancel: Arc::new(AtomicBool::new(false)),
            power_countdown_remaining: Arc::new(AtomicU32::new(0)),
            power_countdown_gen: Arc::new(AtomicU64::new(0)),
            paused_by_battery: Arc::new(AtomicBool::new(false)),
            paused_by_battery_ids: RwLock::new(Vec::new()),
            prev_active_downloads_for_power: StdMutex::new(0),
            last_applied_schedule_limit_kbps: StdMutex::new(None),
            source_sync_errors: StdMutex::new(HashMap::new()),
            hydrating_store_keys: StdMutex::new(HashSet::new()),
            last_tracker_probe: StdMutex::new(None),
            unload_webview_on_close: AtomicBool::new(unload_webview_on_close),
            gamepad_deadzone_milli: AtomicU32::new(gamepad_deadzone_milli),
            gamepad_swap_confirm_cancel: AtomicBool::new(gamepad_swap_confirm_cancel),
            allow_exit: AtomicBool::new(false),
            tray_active: AtomicBool::new(false),
            tray_recent_games: StdMutex::new(Vec::new()),
            started_at: Instant::now(),
            metrics_system: StdMutex::new(metrics_system),
            app_handle: Arc::new(StdMutex::new(None)),
        })
    }

    pub fn sample_process_metrics(&self) -> (u64, f32) {
        let self_pid = Pid::from_u32(std::process::id());
        let Ok(mut sys) = self.metrics_system.lock() else {
            return (0, 0.0);
        };
        sys.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[self_pid]),
            true,
            ProcessRefreshKind::nothing().with_memory().with_cpu(),
        );
        match sys.process(self_pid) {
            Some(proc_info) => {
                let mem = proc_info.memory();
                let raw_cpu = proc_info.cpu_usage();
                let cpu = if raw_cpu.is_finite() {
                    raw_cpu.max(0.0)
                } else {
                    0.0
                };
                (mem, cpu)
            }
            None => (0, 0.0),
        }
    }

    pub fn record_source_sync_result(&self, source_id: &str, result: &Result<SyncResult, String>) {
        if let Ok(mut guard) = self.source_sync_errors.lock() {
            match result {
                Ok(_) => {
                    guard.remove(source_id);
                }
                Err(err) => {
                    guard.insert(source_id.to_string(), err.clone());
                }
            }
        }
    }

    pub fn snapshot_source_sync_errors(&self) -> HashSet<String> {
        self.source_sync_errors
            .lock()
            .map(|guard| guard.keys().cloned().collect())
            .unwrap_or_default()
    }

    pub fn set_app_handle(&self, handle: AppHandle) {
        if let Ok(mut guard) = self.app_handle.lock() {
            *guard = Some(handle);
        }
    }

    pub fn push_pending_deep_link(&self, payload: DeepLinkPayloadView) {
        if let Ok(mut guard) = self.pending_deep_links.lock() {
            if guard.len() >= MAX_PENDING_DEEP_LINKS {
                let excess = guard.len() + 1 - MAX_PENDING_DEEP_LINKS;
                guard.drain(0..excess);
            }
            guard.push(payload);
        }
    }

    pub fn take_pending_deep_links(&self) -> Vec<DeepLinkPayloadView> {
        match self.pending_deep_links.lock() {
            Ok(mut guard) => std::mem::take(&mut *guard),
            Err(_) => Vec::new(),
        }
    }

    pub fn insert_pending_game_update(&self, download_id: String, update: PendingGameUpdate) {
        if let Ok(mut guard) = self.pending_game_updates.lock() {
            guard.insert(download_id, update);
        }
    }

    pub fn take_pending_game_update(&self, download_id: &str) -> Option<PendingGameUpdate> {
        self.pending_game_updates
            .lock()
            .ok()
            .and_then(|mut guard| guard.remove(download_id))
    }

    pub fn has_pending_game_update(&self, download_id: &str) -> bool {
        self.pending_game_updates
            .lock()
            .map(|guard| guard.contains_key(download_id))
            .unwrap_or(false)
    }

    pub async fn complete_pending_game_update(
        &self,
        app: &AppHandle,
        pending: PendingGameUpdate,
    ) {
        if let Err(err) = apply_game_update_version_in_store(&self.store, &pending) {
            warn!(
                game_id = %pending.game_id,
                target_version = %pending.target_version,
                error = %err,
                "failed to persist updated game version in store"
            );
        }

        let restored_count = if pending.paused_mod_ids.is_empty() {
            0usize
        } else {
            emit_game_update_progress(
                app,
                &pending.game_id,
                "restoring_mods",
                format!(
                    "Restoring {} paused mod(s)",
                    pending.paused_mod_ids.len()
                ),
            );
            let store = Arc::clone(&self.store);
            let source_id = pending.source_id.clone();
            let game_id = pending.game_id.clone();
            let install_dir = expand_tilde_path(&pending.install_dir);
            let mod_ids = pending.paused_mod_ids.clone();
            tokio::task::spawn_blocking(move || {
                restore_paused_mods_blocking(&store, &source_id, &game_id, &install_dir, &mod_ids)
            })
            .await
            .unwrap_or(0)
        };

        let completion_msg = if pending.paused_mod_ids.is_empty() {
            format!("Updated to {}", pending.target_version)
        } else {
            format!(
                "Updated to {}, restored {}/{} mod(s)",
                pending.target_version,
                restored_count,
                pending.paused_mod_ids.len()
            )
        };
        let updated_title = self
            .store
            .get_installed_game(&pending.source_id, &pending.game_id)
            .ok()
            .flatten()
            .map(|g| g.title)
            .unwrap_or_else(|| pending.game_id.clone());
        let _ = self.store.record_activity_event(
            "game_updated",
            Some(&pending.game_id),
            &updated_title,
            &format!("Updated to {}", pending.target_version),
        );
        emit_game_update_progress(app, &pending.game_id, "completed", completion_msg);
        if let Ok(installed_views) = self.build_installed_views() {
            emit_if_window_exists(app, "library-updated", installed_views);
        }
    }

    pub async fn fail_pending_game_update(
        &self,
        app: &AppHandle,
        download_id: &str,
        reason: &str,
    ) -> bool {
        let Some(pending) = self.take_pending_game_update(download_id) else {
            return false;
        };
        self.restore_mods_and_emit_failed(app, &pending, reason).await;
        true
    }

    pub async fn restore_mods_and_emit_failed(
        &self,
        app: &AppHandle,
        pending: &PendingGameUpdate,
        reason: &str,
    ) {
        if !pending.paused_mod_ids.is_empty() {
            let store = Arc::clone(&self.store);
            let source_id = pending.source_id.clone();
            let game_id = pending.game_id.clone();
            let install_dir = expand_tilde_path(&pending.mods_install_dir);
            let mod_ids = pending.paused_mod_ids.clone();
            let _ = tokio::task::spawn_blocking(move || {
                restore_paused_mods_blocking(&store, &source_id, &game_id, &install_dir, &mod_ids)
            })
            .await;
        }
        emit_game_update_progress(app, &pending.game_id, "failed", reason.to_string());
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

        let (dl_limit, ul_limit) = {
            let cfg = self.settings.read().await;
            let (_, effective_dl) =
                effective_download_limit_for_settings(&cfg, Local::now().hour() as u8);
            (effective_dl, cfg.upload_limit_kbps)
        };
        node.set_download_limit_kbps(dl_limit);
        node.set_upload_limit_kbps(ul_limit);
        if let Ok(mut applied) = self.last_applied_schedule_limit_kbps.lock() {
            *applied = Some(dl_limit);
        }

        let presence_handler = make_presence_channel_handler(Arc::clone(&self.social_store));
        node.register_channel_handler(CHANNEL_PRESENCE.to_string(), presence_handler)
            .await;

        let saves_handler = make_saves_channel_handler(
            Arc::clone(&self.store),
            self.saves_backup_dir.clone(),
            Arc::clone(&self.social_store),
            node_id.clone(),
        );
        node.register_channel_handler(CHANNEL_SAVES.to_string(), saves_handler)
            .await;

        let swarm_handler = make_swarm_channel_handler(
            Arc::clone(&self.store),
            node.clone(),
            self.local_host.source_dir().to_path_buf(),
            self.local_host.keys_dir().to_path_buf(),
            self.ensure_dht_client(),
            node_id.clone(),
        );
        node.register_channel_handler(CHANNEL_SWARM.to_string(), swarm_handler)
            .await;

        let trophies_handler = make_trophies_channel_handler(
            Arc::clone(&self.store),
            self.trophies_dir.clone(),
            Arc::clone(&self.social_store),
        );
        node.register_channel_handler(CHANNEL_TROPHIES.to_string(), trophies_handler)
            .await;

        let chat_handler = make_chat_channel_handler(
            Arc::clone(&self.social_store),
            node_id.clone(),
            Arc::clone(&self.app_handle),
        );
        node.register_channel_handler(CHANNEL_CHAT.to_string(), chat_handler)
            .await;

        let transfer_offer_handler = make_transfer_offer_channel_handler(
            Arc::clone(&self.social_store),
            Arc::clone(&self.lan_discovery),
            Arc::clone(&self.pending_transfer_offers),
            node_id.clone(),
            Arc::clone(&self.app_handle),
        );
        node.register_channel_handler(
            CHANNEL_TRANSFER_OFFER.to_string(),
            transfer_offer_handler,
        )
        .await;

        for (sid, origin, dir) in restore_replicated_bundles_from_disk(&self.catalog_cache_dir) {
            node.register_replicated_source(sid, origin, dir).await;
        }

        info!(node_id = %node_id, "Internet P2P iroh node online");
        *guard = Some(node.clone());
        drop(guard);
        self.refresh_lan_discovery_info().await;
        Ok(node)
    }

    pub async fn refresh_lan_discovery_info(&self) {
        let display_name = {
            let guard = self.social_store.lock().await;
            guard.self_profile().display_name.clone()
        };
        let node_id = self
            .local_host
            .iroh_node_id()
            .unwrap_or_else(|| hex::encode(self.social_signing_key.verifying_key().to_bytes()));
        let shared_games_count = self
            .local_host
            .load_local_games()
            .map(|g| g.len() as u32)
            .unwrap_or(0);
        self.lan_discovery
            .update_local_info(node_id, display_name, shared_games_count)
            .await;
    }

    pub async fn apply_bandwidth_limits_live(&self, download_kbps: u64, upload_kbps: u64) {
        let maybe_node = self.iroh.lock().await.clone();
        if let Some(node) = maybe_node {
            node.set_download_limit_kbps(download_kbps);
            node.set_upload_limit_kbps(upload_kbps);
        }
    }

    pub async fn broadcast_presence(&self, activity: PresenceActivity) {
        {
            let mut act_guard = self.current_activity.write().await;
            *act_guard = activity.clone();
        }
        let maybe_node = self.iroh.lock().await.clone();
        let Some(node) = maybe_node else {
            return;
        };
        let (display_name, friend_node_ids) = {
            let social = self.social_store.lock().await;
            let name = social.self_profile().display_name.clone();
            let ids: Vec<String> = social
                .list_friends()
                .into_iter()
                .map(|f| f.node_id)
                .collect();
            (name, ids)
        };
        if friend_node_ids.is_empty() {
            return;
        }
        let shared_count = self
            .local_host
            .load_local_games()
            .map(|g| g.len())
            .unwrap_or(0);
        let payload = PresenceHeartbeatPayload {
            node_id: node.node_id(),
            display_name,
            activity,
            shared_games_count: shared_count,
            timestamp: Utc::now(),
        };
        let Ok(signed) = sign_presence(payload, &self.social_signing_key) else {
            return;
        };
        let Ok(bytes) = serde_json::to_vec(&signed) else {
            return;
        };
        for friend_id in friend_node_ids {
            let node_clone = node.clone();
            let payload_bytes = bytes.clone();
            tauri::async_runtime::spawn(async move {
                let _ = node_clone
                    .send_channel_rpc(&friend_id, CHANNEL_PRESENCE, payload_bytes)
                    .await;
            });
        }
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
        let stopped_local_games: HashSet<(String, String)> = local_games
            .iter()
            .filter(|g| !g.local_seeding)
            .map(|g| (g.game_id.clone(), g.version.clone()))
            .collect();
        let mut resumed = 0usize;
        if !local_games.is_empty() {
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

            for game in local_games {
                if !game.local_seeding {
                    continue;
                }
                let folder = PathBuf::from(&game.folder_path);
                let torrent_path = self.local_host.torrent_path(&game.torrent_rel_path);
                if !folder.is_dir() {
                    warn!(
                        game_id = %game.game_id,
                        folder = %game.folder_path,
                        "local game folder missing on disk; keeping catalog entry for swarm peers"
                    );
                    continue;
                }

                if let Some(ref node) = iroh_node {
                    node.register_shared_game(
                        game.game_id.clone(),
                        game.version.clone(),
                        folder.clone(),
                    )
                    .await;
                }

                if !torrent_path.is_file() {
                    resumed += 1;
                    continue;
                }
                let Ok(torrent_bytes) = fs::read(&torrent_path) else {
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
                                connection_type: Some("lan_direct".to_string()),
                                target_folder_id: None,
                                external_download_key: None,
                                finalizing: false,
                            },
                        );
                        resumed += 1;
                    }
                    Err(err) => {
                        warn!(game_id = %game.game_id, error = %err, "failed to resume local seed");
                    }
                }
            }

            if let Some(dht) = self.ensure_dht_client() {
                let peers_for_dht: Vec<String> = self
                    .store
                    .list_swarm_peers_for_source(&source.payload.source_id)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|p| p.peer_node_id)
                    .collect();
                let source_dir = self.local_host.source_dir().to_path_buf();
                let keys_dir = self.local_host.keys_dir().to_path_buf();
                let self_iroh = self.local_host.iroh_node_id();
                drop(tokio::task::spawn_blocking(move || {
                    let temp_host = LocalHost::from_dirs(source_dir, keys_dir, self_iroh);
                    if let Err(err) = temp_host.publish_dht_swarm_pointer(&dht, peers_for_dht) {
                        warn!(error = %err, "startup dht swarm pointer publish skipped");
                    }
                }));
            }
        }

        let seed_after_download = self.settings.read().await.seed_after_download;
        if seed_after_download && let Some(ref node) = iroh_node {
            let installed_games = self.store.list_installed_games().unwrap_or_default();
            let social_peers = collect_social_peer_ids(&self.social_store).await;
            for game in installed_games {
                if stopped_local_games.contains(&(game.game_id.clone(), game.version.clone())) {
                    continue;
                }
                let install_dir = PathBuf::from(&game.install_path);
                if !install_dir.is_dir() {
                    continue;
                }
                let revocations = self.store.get_revocations(&game.source_id).ok().flatten();
                if find_revocation_reason(
                    revocations.as_ref(),
                    &game.game_id,
                    &game.version,
                    &game.platform,
                )
                .is_some()
                {
                    continue;
                }
                if !node.has_shared_game(&game.game_id, &game.version).await {
                    node.register_shared_game(
                        game.game_id.clone(),
                        game.version.clone(),
                        install_dir,
                    )
                    .await;
                    resumed += 1;
                }
                let origin_id = self
                    .store
                    .get_source(&game.source_id)
                    .ok()
                    .flatten()
                    .and_then(|s| s.document.payload.transports.iroh_node_id);
                let mut targets = social_peers.clone();
                if let Some(ref oid) = origin_id {
                    targets.push(oid.clone());
                }
                if let Ok(known) = self.store.list_swarm_peers_for_source(&game.source_id) {
                    targets.extend(known.into_iter().map(|p| p.peer_node_id));
                }
                let req = SwarmRpcRequest::Announce {
                    source_id: game.source_id.clone(),
                    origin_node_id: origin_id,
                    game_id: game.game_id.clone(),
                    version: game.version.clone(),
                    has_catalog: true,
                    has_game: true,
                };
                let node_bg = node.clone();
                let store_bg = Arc::clone(&self.store);
                tauri::async_runtime::spawn(async move {
                    announce_to_peers(node_bg, store_bg, targets, req).await;
                });
            }
        }

        if resumed > 0 || iroh_node.is_some() {
            info!(resumed, "resumed local Internet P2P and swarm seeding");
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

    pub async fn save_settings(&self, mut next: AppSettings) -> Result<AppSettings, String> {
        next.controller_glyph_style = sanitize_controller_glyph_style(&next.controller_glyph_style);
        next.gamepad_deadzone =
            sanitize_gamepad_deadzone(next.gamepad_deadzone).unwrap_or(DEFAULT_GAMEPAD_DEADZONE);
        let serialized = serde_json::to_string(&next).map_err(|e| e.to_string())?;
        self.store
            .set_setting(SETTINGS_KEY, &serialized)
            .map_err(|e| e.to_string())?;
        self.unload_webview_on_close
            .store(next.unload_webview_on_close, Ordering::SeqCst);
        self.gamepad_deadzone_milli.store(
            gamepad_deadzone_to_milli(next.gamepad_deadzone),
            Ordering::Relaxed,
        );
        self.gamepad_swap_confirm_cancel
            .store(next.gamepad_swap_confirm_cancel, Ordering::Relaxed);
        let (_, effective_dl) =
            effective_download_limit_for_settings(&next, Local::now().hour() as u8);
        self.apply_bandwidth_limits_live(effective_dl, next.upload_limit_kbps)
            .await;
        if let Ok(mut applied) = self.last_applied_schedule_limit_kbps.lock() {
            *applied = Some(effective_dl);
        }
        let mut guard = self.settings.write().await;
        *guard = next.clone();
        Ok(next)
    }

    pub fn resolve_artwork_display_url(&self, raw: Option<&str>) -> Option<String> {
        self.resolve_artwork_display_url_with_mirrors(raw, &[])
    }

    pub fn resolve_artwork_display_url_with_mirrors(
        &self,
        raw: Option<&str>,
        mirrors: &[String],
    ) -> Option<String> {
        resolve_artwork_display_url_for_dir(self.local_host.source_dir(), raw, mirrors)
    }

    pub fn verify_and_ingest_bundle(
        &self,
        bundle: FetchedSourceBundle,
        pinned_root_pubkeys: Option<&[String]>,
    ) -> Result<SyncResult, String> {
        let now = Utc::now();
        let source_id = bundle.source.payload.source_id.clone();
        validate_safe_id_segment(&source_id)?;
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
            if manifest.payload.source_id != source_id {
                return Err(format!(
                    "manifest {manifest_path} source_id mismatch: expected {source_id}"
                ));
            }
            validate_safe_id_segment(&manifest.payload.game_id)?;
            validate_safe_id_segment(&manifest.payload.version)?;
            let expected_hash = expected_hashes
                .get(manifest_path.as_str())
                .ok_or_else(|| format!("unexpected manifest not in catalog: {manifest_path}"))?;
            let raw_canonical = canonical_json_bytes(manifest).map_err(|e| e.to_string())?;
            let actual_canonical = sha256_bytes(&raw_canonical);
            let raw_compact = serde_json::to_vec(manifest).map_err(|e| e.to_string())?;
            let actual_compact = sha256_bytes(&raw_compact);
            let raw_pretty = serde_json::to_vec_pretty(manifest).map_err(|e| e.to_string())?;
            let actual_pretty = sha256_bytes(&raw_pretty);
            let expected_clean = expected_hash.trim().to_ascii_lowercase();
            if expected_clean != actual_canonical
                && expected_clean != actual_compact
                && expected_clean != actual_pretty
            {
                return Err(format!(
                    "manifest hash mismatch for {manifest_path}: expected {expected_clean}"
                ));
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

        if let Err(err) = persist_replicated_bundle(&self.catalog_cache_dir, &bundle) {
            warn!(source_id = %source_id, error = %err, "failed to cache replicated source bundle");
        }
        if let Some(ref origin_id) = bundle.source.payload.transports.iroh_node_id
            && let Ok(clean_origin) = IrohNode::parse_node_id(origin_id)
        {
            let _ = self.store.upsert_swarm_peer(&SwarmPeerRecord {
                source_id: source_id.clone(),
                game_id: "*".to_string(),
                version: "*".to_string(),
                peer_node_id: clean_origin,
                has_catalog: true,
                has_game: false,
                last_seen_at: now,
            });
        }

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

    pub async fn register_replicated_source_if_ready(
        &self,
        source_id: &str,
        origin_node_id: Option<String>,
    ) {
        if validate_safe_id_segment(source_id).is_err() {
            return;
        }
        let dir = replicated_sources_root(&self.catalog_cache_dir).join(source_id);
        if !dir.join("source.json").is_file() {
            return;
        }
        if let Some(node) = self.iroh.lock().await.clone() {
            node.register_replicated_source(source_id.to_string(), origin_node_id, dir)
                .await;
        }
    }

    pub async fn query_dht_swarm_peers(
        &self,
        public_key: &str,
        salt: &str,
    ) -> Vec<String> {
        let Some(dht) = self.ensure_dht_client() else {
            return Vec::new();
        };
        let pk = normalize_dht_public_key(public_key);
        let salt_owned = salt.to_string();
        let res = tokio::time::timeout(
            Duration::from_secs(5),
            tokio::task::spawn_blocking(move || dht.fetch_catalog_pointer(&pk, &salt_owned)),
        )
        .await;
        match res {
            Ok(Ok(Ok(Some(pointer)))) => pointer.peers,
            _ => Vec::new(),
        }
    }

    pub async fn fetch_catalog_with_swarm_fallback(
        &self,
        primary_node_id: Option<&str>,
        source_id: Option<&str>,
        dht_public_key: Option<&str>,
        pinned_root_pubkeys: Option<&[String]>,
        bootstrap_peers: &[String],
    ) -> Result<(FetchedSourceBundle, Option<String>), String> {
        let iroh_node = self.ensure_iroh_node().await?;
        let self_id = iroh_node.node_id();

        let mut primary_err: Option<String> = None;
        if let Some(primary) = primary_node_id
            && primary != self_id
        {
            match tokio::time::timeout(
                Duration::from_secs(10),
                iroh_node.fetch_catalog_bundle(primary),
            )
            .await
            {
                Ok(Ok(bundle)) => return Ok((bundle, Some(primary.to_string()))),
                Ok(Err(err)) => {
                    primary_err = Some(err.to_string());
                }
                Err(_) => {
                    primary_err = Some("primary host timed out".to_string());
                }
            }
        }

        let mut fallback_peers = Vec::new();
        fallback_peers.extend(bootstrap_peers.iter().cloned());

        if let Some(pk) = dht_public_key {
            let dht_peers = self
                .query_dht_swarm_peers(pk, opendepot_spec::DEFAULT_DHT_SALT)
                .await;
            fallback_peers.extend(dht_peers);
        }

        if let Some(sid) = source_id
            && let Ok(known) = self.store.list_swarm_peers_for_source(sid)
        {
            fallback_peers.extend(known.into_iter().map(|p| p.peer_node_id));
        }

        fallback_peers.extend(collect_social_peer_ids(&self.social_store).await);

        let mut seen = HashSet::new();
        if let Some(primary) = primary_node_id {
            seen.insert(primary.to_string());
        }
        seen.insert(self_id);

        let mut candidates = Vec::new();
        for peer in fallback_peers {
            let Ok(clean) = IrohNode::parse_node_id(&peer) else {
                continue;
            };
            if !seen.insert(clean.clone()) {
                continue;
            }
            candidates.push(clean);
            if candidates.len() >= 8 {
                break;
            }
        }

        let deadline = tokio::time::Instant::now() + Duration::from_secs(25);
        for clean in candidates {
            if tokio::time::Instant::now() >= deadline {
                break;
            }
            match fetch_replicated_catalog_from_peer(
                &iroh_node,
                &clean,
                source_id.map(str::to_string),
                primary_node_id.map(str::to_string),
            )
            .await
            {
                Ok(bundle) => {
                    if let Some(expected_sid) = source_id
                        && bundle.source.payload.source_id != expected_sid
                    {
                        warn!(peer = %clean, "swarm fallback peer returned mismatched source_id");
                        continue;
                    }
                    let existing_stored = self
                        .store
                        .get_source(&bundle.source.payload.source_id)
                        .ok()
                        .flatten();
                    let effective_pins: Option<Vec<String>> = match pinned_root_pubkeys {
                        Some(explicit) => Some(explicit.to_vec()),
                        None => existing_stored.as_ref().map(|stored| {
                            stored
                                .document
                                .payload
                                .root_keys
                                .iter()
                                .map(|k| k.public_key.clone())
                                .collect()
                        }),
                    };
                    let Some(pins) = effective_pins else {
                        warn!(
                            peer = %clean,
                            "skipping unpinned replicated catalog from third-party swarm peer"
                        );
                        continue;
                    };
                    if let Err(err) = verify_source(&bundle.source, Some(&pins), None, Utc::now()) {
                        warn!(peer = %clean, error = %err, "swarm fallback peer failed source signature check");
                        continue;
                    }
                    info!(peer = %clean, "fetched verified signed catalog from swarm peer");
                    return Ok((bundle, Some(clean)));
                }
                Err(err) => {
                    warn!(peer = %clean, error = %err, "swarm catalog fallback peer skipped");
                }
            }
        }

        Err(primary_err.unwrap_or_else(|| {
            "host is offline and no verified swarm peers with this catalog were reachable"
                .to_string()
        }))
    }

    pub async fn collect_swarm_peers_for_game(
        &self,
        source_id: &str,
        game_id: &str,
        version: &str,
        origin_node_id: Option<&str>,
    ) -> Vec<String> {
        let mut candidates = Vec::new();
        if let Some(origin) = origin_node_id {
            candidates.push(origin.to_string());
        }

        if let Some(node) = self.iroh.lock().await.clone()
            && let Some(origin) = origin_node_id
            && origin != node.node_id()
        {
            let queried = query_swarm_peers_from_peer(
                &node,
                origin,
                SwarmRpcRequest::QueryPeers {
                    source_id: source_id.to_string(),
                    origin_node_id: Some(origin.to_string()),
                    game_id: Some(game_id.to_string()),
                    version: Some(version.to_string()),
                },
            )
            .await;
            for p in &queried {
                let _ = self.store.upsert_swarm_peer(&SwarmPeerRecord {
                    source_id: source_id.to_string(),
                    game_id: game_id.to_string(),
                    version: version.to_string(),
                    peer_node_id: p.clone(),
                    has_catalog: true,
                    has_game: true,
                    last_seen_at: Utc::now(),
                });
            }
            candidates.extend(queried);
        }

        if let Ok(game_peers) = self
            .store
            .list_swarm_peers_for_game(source_id, game_id, version)
        {
            candidates.extend(game_peers.into_iter().map(|p| p.peer_node_id));
        }

        if let Ok(Some(stored)) = self.store.get_source(source_id)
            && let Some(ref dht_cfg) = stored.document.payload.transports.dht_bep44
        {
            let dht_peers = self
                .query_dht_swarm_peers(&dht_cfg.public_key, &dht_cfg.salt)
                .await;
            candidates.extend(dht_peers);
        }

        if let Ok(src_peers) = self.store.list_swarm_peers_for_source(source_id) {
            candidates.extend(src_peers.into_iter().map(|p| p.peer_node_id));
        }

        candidates.extend(collect_social_peer_ids(&self.social_store).await);

        let self_id = self.local_host.iroh_node_id().unwrap_or_default();
        let mut seen = HashSet::new();
        let mut unique = Vec::new();
        for peer in candidates {
            let Ok(clean) = IrohNode::parse_node_id(&peer) else {
                continue;
            };
            if clean == self_id || !seen.insert(clean.clone()) {
                continue;
            }
            unique.push(clean);
            if unique.len() >= 24 {
                break;
            }
        }
        unique
    }

    pub async fn sync_stored_source(&self, stored: &StoredSource) -> Result<SyncResult, String> {
        let result = self.sync_stored_source_inner(stored).await;
        self.record_source_sync_result(&stored.source_id, &result);
        result
    }

    async fn sync_stored_source_inner(&self, stored: &StoredSource) -> Result<SyncResult, String> {
        let transports = &stored.document.payload.transports;
        let prefer_iroh_only = is_iroh_transport_label(stored.sync_state.transport_used.as_deref());
        let pinned_keys: Vec<String> = stored
            .document
            .payload
            .root_keys
            .iter()
            .map(|k| k.public_key.clone())
            .collect();
        let dht_pk = transports
            .dht_bep44
            .as_ref()
            .map(|d| d.public_key.as_str())
            .or_else(|| pinned_keys.first().map(String::as_str));

        if let Some(ref node_id) = transports.iroh_node_id
            && (prefer_iroh_only || transports.https_mirrors.is_empty())
        {
            let (bundle, _) = self
                .fetch_catalog_with_swarm_fallback(
                    Some(node_id.as_str()),
                    Some(&stored.source_id),
                    dht_pk,
                    Some(&pinned_keys),
                    &[],
                )
                .await
                .map_err(|e| format!("failed to sync {} over Internet P2P: {e}", stored.name))?;
            if bundle.source.payload.source_id != stored.source_id {
                return Err(format!(
                    "source_id mismatch while syncing {}: got {}",
                    stored.source_id, bundle.source.payload.source_id
                ));
            }
            let origin = bundle.source.payload.transports.iroh_node_id.clone();
            let res = self.verify_and_ingest_bundle(bundle, Some(&pinned_keys))?;
            self.register_replicated_source_if_ready(&res.source_id, origin)
                .await;
            return Ok(res);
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
                    self.fetch_catalog_with_swarm_fallback(
                        Some(node_id.as_str()),
                        Some(&stored.source_id),
                        dht_pk,
                        Some(&pinned_keys),
                        &[],
                    )
                    .await
                    .map(|(b, _)| b)
                    .map_err(|e| {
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

        if bundle.source.payload.source_id != stored.source_id {
            return Err(format!(
                "source_id mismatch while syncing {}: got {}",
                stored.source_id, bundle.source.payload.source_id
            ));
        }
        let origin = bundle.source.payload.transports.iroh_node_id.clone();
        let res = self.verify_and_ingest_bundle(bundle, Some(&pinned_keys))?;
        self.register_replicated_source_if_ready(&res.source_id, origin)
            .await;
        Ok(res)
    }

    pub async fn sync_external_source_record(
        &self,
        ext: &ExternalSourceRecord,
    ) -> Result<SyncResult, String> {
        let result = self.sync_external_source_record_inner(ext).await;
        self.record_source_sync_result(&ext.source_id, &result);
        result
    }

    async fn sync_external_source_record_inner(
        &self,
        ext: &ExternalSourceRecord,
    ) -> Result<SyncResult, String> {
        if ext.url.starts_with("local://") {
            return Ok(SyncResult {
                source_id: ext.source_id.clone(),
                source_name: ext.name.clone(),
                seq: 1,
                transport_used: "Local JSON".to_string(),
                entry_count: ext.entry_count,
                updated: false,
                message: format!("Local JSON catalog ({} entries)", ext.entry_count),
            });
        }
        let (_, name, records) = crate::external_sources::fetch_hydra_source_json(&ext.url).await?;
        let source_id = ext.source_id.clone();
        let store_clone = Arc::clone(&self.store);
        let url_clone = ext.url.clone();
        let name_clone = name.clone();
        let inserted = tokio::task::spawn_blocking(move || {
            let updated_rec = ExternalSourceRecord {
                source_id: source_id.clone(),
                name: name_clone,
                url: url_clone,
                entry_count: records.len(),
                last_synced_at: Utc::now(),
            };
            store_clone
                .upsert_external_source(&updated_rec)
                .map_err(|e| e.to_string())?;
            store_clone
                .replace_external_downloads(&source_id, &records)
                .map_err(|e| e.to_string())
        })
        .await
        .map_err(|e| format!("external source store task failed: {e}"))??;

        Ok(SyncResult {
            source_id: ext.source_id.clone(),
            source_name: name,
            seq: 1,
            transport_used: "External JSON".to_string(),
            entry_count: inserted,
            updated: true,
            message: format!("Synced {} entries via External JSON", inserted),
        })
    }

    pub async fn sync_all_stored_sources(&self) -> Result<Vec<SyncResult>, String> {
        let sources = self.store.list_sources().map_err(|e| e.to_string())?;
        let ext_sources = self
            .store
            .list_external_sources()
            .map_err(|e| e.to_string())?;
        let mut results = Vec::with_capacity(sources.len() + ext_sources.len());
        let mut errors = Vec::new();
        for source in &sources {
            match self.sync_stored_source(source).await {
                Ok(res) => results.push(res),
                Err(err) => errors.push(err),
            }
        }
        for ext in &ext_sources {
            match self.sync_external_source_record(ext).await {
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
        let ext_sources = self
            .store
            .list_external_sources()
            .map_err(|e| e.to_string())?;
        let mut views = Vec::with_capacity(sources.len() + ext_sources.len());
        for source in sources {
            let entries = self
                .store
                .search_catalog("", Some(&source.source_id), None)
                .map_err(|e| e.to_string())?;
            views.push(source_to_view(&source, entries.len()));
        }
        for ext in ext_sources {
            views.push(external_source_to_view(&ext));
        }
        Ok(views)
    }

    pub fn build_library_folder_views(&self) -> Result<Vec<LibraryFolderView>, String> {
        let folders = self
            .store
            .list_library_folders()
            .map_err(|e| e.to_string())?;
        let installed = self
            .store
            .list_installed_games()
            .map_err(|e| e.to_string())?;

        let mut views = Vec::with_capacity(folders.len());
        for folder in folders {
            let folder_path = expand_tilde_path(&folder.path);
            let (total_bytes, free_bytes) = inspect_drive_space(&folder_path);
            let mut peerdeck_bytes = 0u64;
            let mut game_count = 0usize;
            for game in &installed {
                if is_path_under_folder(&game.install_path, &folder.path) {
                    peerdeck_bytes = peerdeck_bytes.saturating_add(game.size_bytes);
                    game_count += 1;
                }
            }
            let used_bytes = total_bytes.saturating_sub(free_bytes);
            let other_bytes = used_bytes.saturating_sub(peerdeck_bytes);
            views.push(LibraryFolderView {
                folder_id: folder.folder_id,
                label: folder.label,
                path: folder.path,
                is_default: folder.is_default,
                total_bytes,
                free_bytes,
                peerdeck_bytes,
                other_bytes,
                game_count,
            });
        }
        Ok(views)
    }

    pub fn build_installed_views(&self) -> Result<Vec<InstalledGameView>, String> {
        let records = self
            .store
            .list_installed_games()
            .map_err(|e| e.to_string())?;
        let folders = self
            .store
            .list_library_folders()
            .unwrap_or_default();
        let all_props = self
            .store
            .list_all_game_properties()
            .unwrap_or_default();
        let props_map: HashMap<(String, String), _> = all_props
            .into_iter()
            .map(|p| ((p.source_id.clone(), p.game_id.clone()), p))
            .collect();
        let mod_counts = self
            .store
            .count_installed_mods_by_game()
            .unwrap_or_default();
        let shared_ids: HashSet<String> = self
            .local_host
            .load_local_games()
            .unwrap_or_default()
            .into_iter()
            .map(|g| g.game_id)
            .collect();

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

            let source_mirrors: Vec<String> = source
                .as_ref()
                .map(|s| s.document.payload.transports.https_mirrors.clone())
                .unwrap_or_default();

            let (trust_status, revocation_reason, manifest_cover, manifest_hero) =
                if is_external_like_source_id(&rec.source_id) {
                    let cached_meta = self
                        .store
                        .get_cached_metadata(&normalize_game_title(&rec.title))
                        .ok()
                        .flatten();
                    let cover = manifest
                        .as_ref()
                        .and_then(|doc| doc.payload.metadata.cover_url.clone())
                        .filter(|u| !u.trim().is_empty())
                        .or_else(|| {
                            cached_meta
                                .as_ref()
                                .and_then(|c| c.cover_url.clone())
                                .filter(|u| !u.trim().is_empty())
                        });
                    let hero = manifest
                        .as_ref()
                        .and_then(|doc| doc.payload.metadata.hero_url.clone())
                        .filter(|u| !u.trim().is_empty())
                        .or_else(|| {
                            cached_meta
                                .as_ref()
                                .and_then(|c| c.hero_url.clone())
                                .filter(|u| !u.trim().is_empty())
                        });
                    ("external".to_string(), None, cover, hero)
                } else {
                    let (status_str, rev_reason, mut cover, mut hero) = match (source, manifest) {
                        (Some(src), Some(doc)) => {
                            let report =
                                evaluate_manifest(&src.document, &doc, revocations.as_ref(), now);
                            (
                                trust_status_to_string(report.status),
                                report.revocation_reason,
                                doc.payload.metadata.cover_url,
                                doc.payload.metadata.hero_url,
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
                            (trust_status_to_string(status), rev_reason, None, None)
                        }
                    };
                    let needs_cover = cover.as_deref().is_none_or(|u| u.trim().is_empty());
                    let needs_hero = hero.as_deref().is_none_or(|u| u.trim().is_empty());
                    if (needs_cover || needs_hero)
                        && let Ok(Some(cached_meta)) = self
                            .store
                            .get_cached_metadata(&normalize_game_title(&rec.title))
                    {
                        if needs_cover {
                            cover = cached_meta.cover_url.filter(|u| !u.trim().is_empty());
                        }
                        if needs_hero {
                            hero = cached_meta.hero_url.filter(|u| !u.trim().is_empty());
                        }
                    }
                    (status_str, rev_reason, cover, hero)
                };

            let props = props_map.get(&(rec.source_id.clone(), rec.game_id.clone()));
            let raw_cover = props
                .and_then(|p| p.custom_cover_path.as_deref())
                .filter(|u| !u.trim().is_empty())
                .or(manifest_cover.as_deref());
            let raw_hero = props
                .and_then(|p| p.custom_hero_path.as_deref())
                .filter(|u| !u.trim().is_empty())
                .or(manifest_hero.as_deref());

            let cover_url =
                self.resolve_artwork_display_url_with_mirrors(raw_cover, &source_mirrors);
            let hero_url =
                self.resolve_artwork_display_url_with_mirrors(raw_hero, &source_mirrors);

            let folder_id = folders
                .iter()
                .find(|f| is_path_under_folder(&rec.install_path, &f.path))
                .map(|f| f.folder_id.clone());

            let (trophies_unlocked, trophies_total) = load_game_trophies(
                Path::new(&rec.install_path),
                &self.trophies_dir,
                &rec.game_id,
            )
            .map(|st| {
                let sum = summarize_trophies(&st);
                (sum.unlocked, sum.total)
            })
            .unwrap_or((0, 0));

            let is_local_share = shared_ids.contains(&rec.game_id);
            let installed_mods_count = mod_counts
                .get(&(rec.source_id.clone(), rec.game_id.clone()))
                .copied()
                .unwrap_or(0);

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
                hero_url,
                platform: Some(rec.platform),
                folder_id,
                is_local_share,
                trophies_unlocked,
                trophies_total,
                favorite: props.map(|p| p.favorite).unwrap_or(false),
                collections: props.map(|p| p.collections.clone()).unwrap_or_default(),
                play_status: props.map(|p| p.play_status.clone()).unwrap_or_default(),
                personal_rating: props.map(|p| p.personal_rating).unwrap_or(0),
                installed_mods_count,
            });
        }

        Ok(views)
    }

    pub fn get_download_priority(&self, download_id: &str) -> i32 {
        self.download_priorities
            .lock()
            .ok()
            .and_then(|guard| guard.get(download_id).copied())
            .unwrap_or(0)
    }

    pub fn set_download_priority_value(&self, download_id: &str, priority: i32) {
        if let Ok(mut guard) = self.download_priorities.lock() {
            if priority == 0 {
                guard.remove(download_id);
            } else {
                guard.insert(download_id.to_string(), priority);
            }
        }
    }

    pub fn remove_download_priority(&self, download_id: &str) {
        if let Ok(mut guard) = self.download_priorities.lock() {
            guard.remove(download_id);
        }
    }

    pub fn snapshot_download_priorities(&self) -> HashMap<String, i32> {
        self.download_priorities
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    pub async fn build_download_views(&self) -> Vec<DownloadView> {
        let priorities = self.snapshot_download_priorities();
        let guard = self.downloads.read().await;
        let mut items: Vec<(chrono::DateTime<Utc>, DownloadView)> = guard
            .values()
            .map(|t| {
                let prio = priorities.get(&t.record.download_id).copied().unwrap_or(0);
                (t.record.updated_at, t.to_view_with_priority(prio))
            })
            .collect();
        sort_download_views(&mut items);
        items.into_iter().map(|(_, v)| v).collect()
    }
}

pub fn sanitize_max_seeding_ratio(raw: f64) -> Result<f64, String> {
    if !raw.is_finite() {
        return Err("max_seeding_ratio must be a finite number".to_string());
    }
    let clamped = raw.clamp(0.0, 100.0);
    Ok(if clamped == 0.0 { 0.0 } else { clamped })
}

pub fn sanitize_controller_glyph_style(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "auto" => "auto".to_string(),
        "playstation" => "playstation".to_string(),
        "xbox" => "xbox".to_string(),
        "nintendo" => "nintendo".to_string(),
        _ => "auto".to_string(),
    }
}

pub fn sanitize_gamepad_deadzone(raw: f32) -> Result<f32, String> {
    if !raw.is_finite() {
        return Err("gamepad_deadzone must be a finite number".to_string());
    }
    Ok(raw.clamp(MIN_GAMEPAD_DEADZONE, MAX_GAMEPAD_DEADZONE))
}

pub fn gamepad_deadzone_to_milli(deadzone: f32) -> u32 {
    let clamped = sanitize_gamepad_deadzone(deadzone).unwrap_or(DEFAULT_GAMEPAD_DEADZONE);
    (clamped * 1000.0).round() as u32
}

pub fn exceeds_seeding_ratio(
    uploaded_bytes: u64,
    total_bytes: u64,
    max_seeding_ratio: f64,
) -> bool {
    if !max_seeding_ratio.is_finite() || max_seeding_ratio <= 0.0 || total_bytes == 0 {
        return false;
    }
    let threshold = (total_bytes as f64) * max_seeding_ratio;
    if !threshold.is_finite() || threshold <= 0.0 {
        return false;
    }
    (uploaded_bytes as f64) >= threshold
}

fn download_sort_tier(view: &DownloadView) -> u8 {
    let is_active_or_queued = matches!(
        view.state.as_str(),
        "downloading" | "queued" | "verifying" | "installing"
    );
    match (is_active_or_queued, view.priority > 0) {
        (true, true) => 0,
        (true, false) => 1,
        (false, true) => 2,
        (false, false) => 3,
    }
}

pub fn sort_download_views(items: &mut [(chrono::DateTime<Utc>, DownloadView)]) {
    items.sort_by(|(updated_a, view_a), (updated_b, view_b)| {
        download_sort_tier(view_a)
            .cmp(&download_sort_tier(view_b))
            .then_with(|| view_b.priority.cmp(&view_a.priority))
            .then_with(|| updated_b.cmp(updated_a))
            .then_with(|| view_a.download_id.cmp(&view_b.download_id))
    });
}

pub fn map_connection_type(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("lan") {
        "lan_direct".to_string()
    } else if lower.contains("relay") {
        "encrypted_relay".to_string()
    } else if lower.contains("http") {
        "http_seed".to_string()
    } else {
        "internet_direct".to_string()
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

pub fn is_path_under_folder(install_path: &str, folder_path: &str) -> bool {
    let inst = expand_tilde_path(install_path);
    let fold = expand_tilde_path(folder_path);
    if inst.starts_with(&fold) {
        return true;
    }
    let inst_norm = inst.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
    let fold_norm = fold
        .to_string_lossy()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase();
    !fold_norm.is_empty()
        && (inst_norm == fold_norm || inst_norm.starts_with(&format!("{fold_norm}/")))
}

pub fn trust_status_to_string(status: TrustStatus) -> String {
    match status {
        TrustStatus::Verified => "verified".to_string(),
        TrustStatus::InsufficientQuorum => "insufficient_quorum".to_string(),
        TrustStatus::Revoked => "revoked".to_string(),
        TrustStatus::Expired => "expired".to_string(),
        TrustStatus::InvalidSignature => "invalid_signature".to_string(),
        TrustStatus::RollbackDetected => "rollback_detected".to_string(),
    }
}

pub fn external_source_to_view(ext: &ExternalSourceRecord) -> SourceView {
    SourceView {
        source_id: ext.source_id.clone(),
        name: ext.name.clone(),
        description: format!("External JSON catalog ({} releases)", ext.entry_count),
        seq: 1,
        expires_at: String::new(),
        https_mirrors: vec![ext.url.clone()],
        dht_public_key: None,
        iroh_node_id: None,
        quorum_required: 0,
        curators_total: 0,
        last_synced_at: Some(ext.last_synced_at.to_rfc3339()),
        transport_used: "External JSON".to_string(),
        entry_count: ext.entry_count,
        source_kind: "external_json".to_string(),
    }
}

pub fn source_to_view(source: &StoredSource, entry_count: usize) -> SourceView {
    let payload = &source.document.payload;
    let transport_used = source
        .sync_state
        .transport_used
        .clone()
        .unwrap_or_else(|| {
            if payload.transports.iroh_node_id.is_some()
                && payload.transports.https_mirrors.is_empty()
            {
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
        source_kind: "peerdeck".to_string(),
    }
}

pub fn catalog_entry_to_view(
    state: &AppState,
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

    let raw_cover = manifest
        .and_then(|m| m.payload.metadata.cover_url.as_deref())
        .or(entry.cover_url.as_deref());
    let raw_hero = manifest
        .and_then(|m| m.payload.metadata.hero_url.as_deref())
        .or(entry.hero_url.as_deref());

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
        cover_url: state.resolve_artwork_display_url_with_mirrors(
            raw_cover,
            &source.payload.transports.https_mirrors,
        ),
        hero_url: state.resolve_artwork_display_url_with_mirrors(
            raw_hero,
            &source.payload.transports.https_mirrors,
        ),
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

pub fn current_os_name() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "macos"
    }
    #[cfg(target_os = "windows")]
    {
        "windows"
    }
    #[cfg(target_os = "linux")]
    {
        "linux"
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        "unknown"
    }
}

pub fn is_external_like_source_id(source_id: &str) -> bool {
    source_id.starts_with("ext-") || source_id == "local-torrent"
}

pub fn validate_safe_id_segment(value: &str) -> Result<(), String> {
    let trimmed = value.trim();
    if trimmed.is_empty()
        || trimmed != value
        || trimmed.len() > 128
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains("..")
        || trimmed.ends_with('.')
        || trimmed.chars().any(|ch| {
            ch.is_control()
                || matches!(
                    ch,
                    '/' | '\\' | '\0' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
                )
        })
    {
        return Err(format!("invalid game_id path segment: {value}"));
    }
    validate_safe_relative_path(trimmed)
        .map_err(|_| format!("invalid game_id path segment: {value}"))?;
    Ok(())
}

pub fn resolve_artwork_display_url_for_dir(
    local_source_dir: &Path,
    raw: Option<&str>,
    mirrors: &[String],
) -> Option<String> {
    let value = raw.map(str::trim).filter(|s| !s.is_empty())?;
    if value.starts_with("http://")
        || value.starts_with("https://")
        || value.starts_with("data:")
    {
        return Some(value.to_string());
    }
    let expanded = expand_tilde_path(value);
    let candidate = if expanded.is_absolute() {
        expanded
    } else {
        local_source_dir.join(value)
    };
    if candidate.is_file() {
        return file_to_data_url(&candidate);
    }
    if !Path::new(value).is_absolute() && validate_safe_relative_path(value).is_ok() {
        for mirror in mirrors {
            let base = mirror.trim().trim_end_matches('/');
            if base.starts_with("http://") || base.starts_with("https://") {
                let rel = value.trim_start_matches('/');
                return Some(format!("{base}/{rel}"));
            }
        }
    }
    None
}

pub fn file_to_data_url(path: &Path) -> Option<String> {
    file_to_data_url_and_dimensions(path).map(|(url, _, _)| url)
}

pub fn file_to_data_url_and_dimensions(path: &Path) -> Option<(String, u32, u32)> {
    const MAX_IMAGE_BYTES: u64 = 20 * 1024 * 1024;
    let meta = fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink()
        || !meta.is_file()
        || meta.len() == 0
        || meta.len() > MAX_IMAGE_BYTES
    {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_IMAGE_BYTES {
        return None;
    }
    let mime = if bytes.len() >= 8
        && bytes[0..8] == [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]
    {
        "image/png"
    } else if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        "image/jpeg"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "webp" => "image/webp",
            "bmp" => "image/bmp",
            "avif" => "image/avif",
            _ => return None,
        }
    };
    let (width, height) = probe_image_dimensions(&bytes).unwrap_or((0, 0));
    Some((
        format!("data:{mime};base64,{}", encode_base64(&bytes)),
        width,
        height,
    ))
}

pub fn probe_image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() >= 24
        && bytes[0..8] == [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]
        && &bytes[12..16] == b"IHDR"
    {
        let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return Some((width, height));
    }

    if bytes.len() >= 4 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        let mut idx = 2usize;
        while idx + 4 <= bytes.len() {
            if bytes[idx] != 0xFF {
                idx += 1;
                continue;
            }
            while idx < bytes.len() && bytes[idx] == 0xFF {
                idx += 1;
            }
            if idx >= bytes.len() {
                break;
            }
            let marker = bytes[idx];
            idx += 1;
            if marker == 0xD9 || marker == 0xDA {
                break;
            }
            if matches!(marker, 0x01 | 0xD0..=0xD8) {
                continue;
            }
            if idx + 2 > bytes.len() {
                break;
            }
            let seg_len = u16::from_be_bytes([bytes[idx], bytes[idx + 1]]) as usize;
            if seg_len < 2 || idx + seg_len > bytes.len() {
                break;
            }
            if matches!(
                marker,
                0xC0 | 0xC1
                    | 0xC2
                    | 0xC3
                    | 0xC5
                    | 0xC6
                    | 0xC7
                    | 0xC9
                    | 0xCA
                    | 0xCB
                    | 0xCD
                    | 0xCE
                    | 0xCF
            ) && seg_len >= 7
            {
                let height = u16::from_be_bytes([bytes[idx + 3], bytes[idx + 4]]) as u32;
                let width = u16::from_be_bytes([bytes[idx + 5], bytes[idx + 6]]) as u32;
                return Some((width, height));
            }
            idx += seg_len;
        }
    }

    if bytes.len() >= 30 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        match &bytes[12..16] {
            b"VP8X" => {
                let width =
                    1 + (bytes[24] as u32 | ((bytes[25] as u32) << 8) | ((bytes[26] as u32) << 16));
                let height =
                    1 + (bytes[27] as u32 | ((bytes[28] as u32) << 8) | ((bytes[29] as u32) << 16));
                return Some((width, height));
            }
            b"VP8 " if bytes[23] == 0x9D && bytes[24] == 0x01 && bytes[25] == 0x2A => {
                let width = (u16::from_le_bytes([bytes[26], bytes[27]]) & 0x3FFF) as u32;
                let height = (u16::from_le_bytes([bytes[28], bytes[29]]) & 0x3FFF) as u32;
                return Some((width, height));
            }
            b"VP8L" if bytes[20] == 0x2F => {
                let bits = u32::from_le_bytes([bytes[21], bytes[22], bytes[23], bytes[24]]);
                let width = (bits & 0x3FFF) + 1;
                let height = ((bits >> 14) & 0x3FFF) + 1;
                return Some((width, height));
            }
            _ => {}
        }
    }

    None
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut i = 0;
    while i < input.len() {
        let b0 = input[i];
        let b1 = if i + 1 < input.len() { input[i + 1] } else { 0 };
        let b2 = if i + 2 < input.len() { input[i + 2] } else { 0 };
        let triple = ((b0 as u32) << 16) | ((b1 as u32) << 8) | (b2 as u32);
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if i + 1 < input.len() {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if i + 2 < input.len() {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        i += 3;
    }
    out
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

pub fn emit_game_update_progress(
    app: &AppHandle,
    game_id: &str,
    stage: &str,
    message: impl Into<String>,
) {
    emit_if_window_exists(
        app,
        "game-update-progress",
        GameUpdateProgressEvent {
            game_id: game_id.to_string(),
            stage: stage.to_string(),
            message: message.into(),
        },
    );
}

pub fn restore_paused_mods_blocking(
    store: &Store,
    source_id: &str,
    game_id: &str,
    install_dir: &Path,
    paused_mod_ids: &[String],
) -> usize {
    let mut restored = 0usize;
    for mod_id in paused_mod_ids {
        match opendepot_runner::mods::set_mod_enabled(install_dir, mod_id, true) {
            Ok(()) => {
                if let Err(err) = store.set_mod_enabled(source_id, game_id, mod_id, true) {
                    warn!(
                        game_id = %game_id,
                        mod_id = %mod_id,
                        error = %err,
                        "failed to persist restored mod state in store"
                    );
                } else {
                    restored += 1;
                }
            }
            Err(err) => {
                warn!(
                    game_id = %game_id,
                    mod_id = %mod_id,
                    error = %err,
                    "failed to re-enable paused mod after game update"
                );
            }
        }
    }
    restored
}

pub fn apply_game_update_version_in_store(
    store: &Store,
    pending: &PendingGameUpdate,
) -> Result<bool, String> {
    let existing = match store
        .get_installed_game(&pending.source_id, &pending.game_id)
        .map_err(|e| e.to_string())?
    {
        Some(found) => Some(found),
        None => store
            .list_installed_games()
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|g| g.game_id == pending.game_id),
    };
    let Some(mut rec) = existing else {
        return Ok(false);
    };
    rec.version = pending.target_version.clone();
    rec.install_path = pending.install_dir.clone();
    rec.installed_at = Utc::now();
    store
        .upsert_installed_game(&rec)
        .map_err(|e| e.to_string())?;
    Ok(true)
}

pub fn effective_download_limit_for_settings(settings: &AppSettings, current_hour: u8) -> (bool, u64) {
    let schedule = &settings.download_schedule;
    let schedule_active = schedule.schedule_enabled
        && is_hour_in_window(current_hour, schedule.start_hour, schedule.end_hour);
    let effective_limit = if schedule_active {
        schedule.off_peak_download_kbps
    } else {
        settings.download_limit_kbps
    };
    (schedule_active, effective_limit)
}

fn spawn_power_action_countdown(app: AppHandle, action: String) {
    let state = app.state::<AppState>();
    let cancel_flag = Arc::clone(&state.power_countdown_cancel);
    let remaining_counter = Arc::clone(&state.power_countdown_remaining);
    let gen_counter = Arc::clone(&state.power_countdown_gen);
    if remaining_counter
        .compare_exchange(0, 30, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    let my_gen = gen_counter.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
    cancel_flag.store(false, Ordering::SeqCst);

    tauri::async_runtime::spawn(async move {
        for remaining in (1..=30u32).rev() {
            if cancel_flag.load(Ordering::SeqCst) || gen_counter.load(Ordering::SeqCst) != my_gen {
                if gen_counter.load(Ordering::SeqCst) == my_gen {
                    remaining_counter.store(0, Ordering::SeqCst);
                    emit_if_window_exists(
                        &app,
                        "power-action-countdown",
                        PowerActionCountdownEvent {
                            action: "none".to_string(),
                            remaining_secs: 0,
                        },
                    );
                }
                return;
            }
            remaining_counter.store(remaining, Ordering::SeqCst);
            emit_if_window_exists(
                &app,
                "power-action-countdown",
                PowerActionCountdownEvent {
                    action: action.clone(),
                    remaining_secs: remaining,
                },
            );
            tokio::time::sleep(Duration::from_secs(1)).await;
        }

        if cancel_flag.load(Ordering::SeqCst) || gen_counter.load(Ordering::SeqCst) != my_gen {
            if gen_counter.load(Ordering::SeqCst) == my_gen {
                remaining_counter.store(0, Ordering::SeqCst);
                emit_if_window_exists(
                    &app,
                    "power-action-countdown",
                    PowerActionCountdownEvent {
                        action: "none".to_string(),
                        remaining_secs: 0,
                    },
                );
            }
            return;
        }

        remaining_counter.store(0, Ordering::SeqCst);
        emit_if_window_exists(
            &app,
            "power-action-countdown",
            PowerActionCountdownEvent {
                action: action.clone(),
                remaining_secs: 0,
            },
        );

        let st = app.state::<AppState>();
        let mut cfg = st.settings.read().await.clone();
        cfg.download_schedule.after_queue_action = "none".to_string();
        if let Err(err) = st.save_settings(cfg).await {
            warn!(error = %err, "failed to reset after_queue_action before power trigger");
        }

        let action_for_exec = action.clone();
        match tokio::task::spawn_blocking(move || trigger_system_power_action(&action_for_exec))
            .await
        {
            Ok(Ok(())) => {
                info!(action = %action, "triggered post-queue system power action");
            }
            Ok(Err(err)) => {
                warn!(action = %action, error = %err, "post-queue system power action failed");
            }
            Err(err) => {
                warn!(action = %action, error = %err, "post-queue system power task failed");
            }
        }
    });
}

pub fn spawn_download_poller(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(500));
        let mut tick_count: u64 = 0;
        let mut seen_completed_ids: HashSet<String> = HashSet::new();
        let mut initialized_completed_tracker = false;
        let mut batch_had_completion = false;

        loop {
            interval.tick().await;
            tick_count = tick_count.wrapping_add(1);
            let state = app.state::<AppState>();

            let active_ids: Vec<(String, String)> = {
                let guard = state.downloads.read().await;
                guard
                    .values()
                    .filter(|d| {
                        !d.record.infohash.starts_with("iroh:")
                            && !d.record.infohash.starts_with("http:")
                            && matches!(
                                d.record.state.as_str(),
                                "queued" | "downloading" | "verifying" | "seeding"
                            )
                    })
                    .map(|d| (d.record.download_id.clone(), d.record.infohash.clone()))
                    .collect()
            };

            if !active_ids.is_empty() {
                let maybe_engine = {
                    let guard = state.engine.lock().await;
                    guard.clone()
                };
                if let Some(engine) = maybe_engine {
                    let (seed_after_download, max_seeding_ratio) = {
                        let cfg = state.settings.read().await;
                        (cfg.seed_after_download, cfg.max_seeding_ratio)
                    };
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
                        let mut engine_errored = false;
                        let mut ratio_stop: Option<(String, u64, u64)> = None;

                        {
                            let mut guard = state.downloads.write().await;
                            let Some(tracked) = guard.get_mut(&download_id) else {
                                continue;
                            };

                            let already_done_or_finalizing = tracked.finalizing
                                || matches!(
                                    tracked.record.state.as_str(),
                                    "seeding" | "completed"
                                );
                            tracked.download_speed_bps = status.download_speed_bps;
                            tracked.upload_speed_bps = status.upload_speed_bps;
                            tracked.peers = status.peers;
                            tracked.record.progress_percent = status.progress_percent;
                            tracked.record.downloaded_bytes = status.downloaded_bytes;
                            if status.total_bytes > 0 {
                                tracked.record.total_bytes = status.total_bytes;
                            }
                            tracked.record.updated_at = Utc::now();

                            if status.finished && !already_done_or_finalizing {
                                tracked.finalizing = true;
                                tracked.record.state = "verifying".to_string();
                                tracked.record.progress_percent = 100.0;
                                completion_candidate = Some(tracked.record.clone());
                            } else if status.finished
                                && tracked.record.state == "seeding"
                                && exceeds_seeding_ratio(
                                    status.uploaded_bytes,
                                    tracked.record.total_bytes,
                                    max_seeding_ratio,
                                )
                            {
                                ratio_stop = Some((
                                    infohash.clone(),
                                    status.uploaded_bytes,
                                    tracked.record.total_bytes,
                                ));
                            } else if !status.finished && !tracked.finalizing {
                                let normalized = normalize_engine_state(&status.state);
                                if normalized == "error" {
                                    engine_errored = true;
                                }
                                tracked.record.state = normalized;
                            }

                            if let Err(err) = state.store.upsert_download(&tracked.record) {
                                error!(error = %err, "failed to persist download progress");
                            }
                            downloads_changed = true;
                        }

                        if let Some((stop_hash, uploaded, total)) = ratio_stop {
                            if let Err(err) = engine.pause(&stop_hash).await {
                                warn!(
                                    download_id = %download_id,
                                    infohash = %stop_hash,
                                    error = %err,
                                    "failed to pause seeding torrent at max seeding ratio"
                                );
                            } else {
                                info!(
                                    download_id = %download_id,
                                    uploaded_bytes = uploaded,
                                    total_bytes = total,
                                    max_seeding_ratio,
                                    "paused seeding torrent after reaching max seeding ratio"
                                );
                            }
                            let mut guard = state.downloads.write().await;
                            if let Some(tracked) = guard.get_mut(&download_id) {
                                tracked.record.state = "completed".to_string();
                                tracked.download_speed_bps = 0;
                                tracked.upload_speed_bps = 0;
                                tracked.peers = 0;
                                tracked.record.updated_at = Utc::now();
                                if let Err(err) = state.store.upsert_download(&tracked.record) {
                                    warn!(
                                        download_id = %download_id,
                                        error = %err,
                                        "failed to persist completed state after seeding ratio stop"
                                    );
                                }
                                downloads_changed = true;
                            }
                        }

                        if engine_errored {
                            state
                                .fail_pending_game_update(
                                    &app,
                                    &download_id,
                                    "Update download failed in BitTorrent engine",
                                )
                                .await;
                        }

                        if let Some(record) = completion_candidate {
                            if is_external_like_source_id(&record.source_id)
                                || state.has_pending_game_update(&download_id)
                            {
                                let app_clone = app.clone();
                                let dl_id_clone = download_id.clone();
                                tauri::async_runtime::spawn(async move {
                                    let st = app_clone.state::<AppState>();
                                    crate::installer::finalize_external_download(
                                        &app_clone,
                                        &st,
                                        &dl_id_clone,
                                        &record,
                                        None,
                                        true,
                                    )
                                    .await;
                                });
                                continue;
                            }
                            let verify_outcome = verify_completed_download(&state.store, &record);
                            let mut guard = state.downloads.write().await;
                            if let Some(tracked) = guard.get_mut(&download_id) {
                                tracked.finalizing = false;
                                match verify_outcome {
                                    Ok(()) => {
                                        let existing = state
                                            .store
                                            .get_installed_game(&record.source_id, &record.game_id)
                                            .ok()
                                            .flatten();
                                        let was_installed = existing.is_some();
                                        let installed_rec = InstalledGameRecord {
                                            source_id: record.source_id.clone(),
                                            game_id: record.game_id.clone(),
                                            version: record.version.clone(),
                                            platform: record.platform.clone(),
                                            title: record.title.clone(),
                                            install_path: record.install_path.clone(),
                                            size_bytes: record.total_bytes,
                                            playtime_seconds: existing
                                                .as_ref()
                                                .map(|g| g.playtime_seconds)
                                                .unwrap_or(0),
                                            last_played_at: existing
                                                .and_then(|g| g.last_played_at),
                                            installed_at: Utc::now(),
                                        };
                                        if let Err(err) =
                                            state.store.upsert_installed_game(&installed_rec)
                                        {
                                            error!(
                                                error = %err,
                                                "failed to persist installed game"
                                            );
                                        } else {
                                            library_changed = true;
                                            let (kind, detail) = if was_installed {
                                                (
                                                    "game_updated",
                                                    format!("Updated to {}", record.version),
                                                )
                                            } else {
                                                (
                                                    "game_installed",
                                                    format!("Installed v{}", record.version),
                                                )
                                            };
                                            let _ = state.store.record_activity_event(
                                                kind,
                                                Some(&record.game_id),
                                                &record.title,
                                                &detail,
                                            );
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
            }

            let active_download_count = {
                let guard = state.downloads.read().await;
                let mut active = 0usize;
                for tracked in guard.values() {
                    match tracked.record.state.as_str() {
                        "queued" | "downloading" | "verifying" | "installing" => {
                            active += 1;
                        }
                        "completed" | "seeding" => {
                            if !initialized_completed_tracker {
                                seen_completed_ids.insert(tracked.record.download_id.clone());
                            } else if seen_completed_ids.insert(tracked.record.download_id.clone())
                            {
                                batch_had_completion = true;
                            }
                        }
                        _ => {}
                    }
                }
                initialized_completed_tracker = true;
                active
            };

            let prev_active = match state.prev_active_downloads_for_power.lock() {
                Ok(mut guard) => {
                    let prev = *guard;
                    *guard = active_download_count;
                    prev
                }
                Err(_) => 0,
            };

            if tick_count.is_multiple_of(4) {
                let cfg = state.settings.read().await.clone();
                let (_, effective_dl) =
                    effective_download_limit_for_settings(&cfg, Local::now().hour() as u8);
                let limit_changed = state
                    .last_applied_schedule_limit_kbps
                    .lock()
                    .map(|mut guard| {
                        if *guard != Some(effective_dl) {
                            *guard = Some(effective_dl);
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);
                if limit_changed {
                    state
                        .apply_bandwidth_limits_live(effective_dl, cfg.upload_limit_kbps)
                        .await;
                }
                if cfg.max_seeding_ratio > 0.0
                    && let Some(node) = state.iroh.lock().await.clone()
                {
                    let uploads = node.active_upload_peers().await;
                    if !uploads.is_empty() {
                        let mut uploaded_by_game: HashMap<String, u64> = HashMap::new();
                        for peer in uploads {
                            let entry = uploaded_by_game.entry(peer.game_id).or_insert(0);
                            *entry = entry.saturating_add(peer.bytes_sent);
                        }
                        let mut iroh_downloads_changed = false;
                        if let Ok(installed_list) = state.store.list_installed_games() {
                            for game in installed_list {
                                let uploaded =
                                    uploaded_by_game.get(&game.game_id).copied().unwrap_or(0);
                                if exceeds_seeding_ratio(
                                    uploaded,
                                    game.size_bytes,
                                    cfg.max_seeding_ratio,
                                ) && node.has_shared_game(&game.game_id, &game.version).await
                                {
                                    node.unregister_shared_game(&game.game_id, &game.version)
                                        .await;
                                    info!(
                                        game_id = %game.game_id,
                                        version = %game.version,
                                        uploaded_bytes = uploaded,
                                        total_bytes = game.size_bytes,
                                        max_seeding_ratio = cfg.max_seeding_ratio,
                                        "stopped iroh game seeding after reaching max seeding ratio"
                                    );
                                    let mut guard = state.downloads.write().await;
                                    for tracked in guard.values_mut() {
                                        if tracked.record.game_id == game.game_id
                                            && tracked.record.state == "seeding"
                                        {
                                            tracked.record.state = "completed".to_string();
                                            tracked.upload_speed_bps = 0;
                                            tracked.peers = 0;
                                            tracked.record.updated_at = Utc::now();
                                            let _ = state.store.upsert_download(&tracked.record);
                                            iroh_downloads_changed = true;
                                        }
                                    }
                                }
                            }
                        }
                        if iroh_downloads_changed {
                            let views = state.build_download_views().await;
                            emit_if_window_exists(&app, "downloads-updated", views);
                        }
                    }
                }
            }

            if tick_count.is_multiple_of(10) {
                let pause_on_battery = state.settings.read().await.download_schedule.pause_on_battery;
                if pause_on_battery {
                    let (on_battery, _) = tokio::task::spawn_blocking(detect_battery_status)
                        .await
                        .unwrap_or((false, None));
                    if on_battery
                        && active_download_count > 0
                        && !state.paused_by_battery.load(Ordering::SeqCst)
                    {
                        crate::commands::pause_active_downloads_for_battery(&app, &state).await;
                    } else if !on_battery && state.paused_by_battery.load(Ordering::SeqCst) {
                        crate::commands::resume_downloads_after_battery(&app, &state).await;
                    }
                } else if state.paused_by_battery.load(Ordering::SeqCst) {
                    state.paused_by_battery.store(false, Ordering::SeqCst);
                    state.paused_by_battery_ids.write().await.clear();
                }
            }

            if prev_active > 0 && active_download_count == 0 {
                let should_trigger =
                    batch_had_completion && !state.paused_by_battery.load(Ordering::SeqCst);
                batch_had_completion = false;
                if should_trigger {
                    let action = state
                        .settings
                        .read()
                        .await
                        .download_schedule
                        .after_queue_action
                        .clone();
                    if matches!(
                        PowerActionMode::parse(&action),
                        Some(PowerActionMode::Sleep | PowerActionMode::Shutdown)
                    ) && state.power_countdown_remaining.load(Ordering::SeqCst) == 0
                    {
                        spawn_power_action_countdown(app.clone(), action.to_ascii_lowercase());
                    }
                }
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
        "queued".to_string()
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

fn ensure_default_library_folder_in_store(
    store: &Store,
    default_install_dir: &str,
) -> Result<(), String> {
    let existing = store.list_library_folders().map_err(|e| e.to_string())?;
    if !existing.is_empty() {
        return Ok(());
    }
    let record = LibraryFolderRecord {
        folder_id: "folder-default".to_string(),
        label: "Primary Library".to_string(),
        path: default_install_dir.to_string(),
        is_default: true,
        added_at: Utc::now(),
    };
    store
        .upsert_library_folder(&record)
        .map_err(|e| e.to_string())
}

fn load_or_create_social_key(path: &Path) -> Result<opendepot_social::SigningKey, String> {
    if path.is_file() {
        let raw = fs::read_to_string(path).map_err(|e| e.to_string())?;
        return signing_key_from_hex(&raw).map_err(|e| e.to_string());
    }
    let key = generate_signing_key();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let hex_str = hex::encode(key.to_bytes());
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut file = fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| e.to_string())?;
        file.write_all(hex_str.as_bytes()).map_err(|e| e.to_string())?;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    {
        fs::write(path, hex_str).map_err(|e| e.to_string())?;
    }
    Ok(key)
}

pub(crate) fn load_settings(
    store: &Store,
    default_install_dir: String,
) -> Result<AppSettings, String> {
    if let Some(raw) = store
        .get_setting(SETTINGS_KEY)
        .map_err(|e| e.to_string())?
        && let Ok(mut parsed) = serde_json::from_str::<AppSettings>(&raw)
    {
        parsed.max_seeding_ratio = sanitize_max_seeding_ratio(parsed.max_seeding_ratio)
            .unwrap_or(0.0);
        parsed.controller_glyph_style =
            sanitize_controller_glyph_style(&parsed.controller_glyph_style);
        parsed.gamepad_deadzone = sanitize_gamepad_deadzone(parsed.gamepad_deadzone)
            .unwrap_or(DEFAULT_GAMEPAD_DEADZONE);
        return Ok(parsed);
    }
    Ok(AppSettings {
        install_dir: default_install_dir,
        ..AppSettings::default()
    })
}

pub fn normalize_interrupted_downloads(
    store: &Store,
    downloads: &mut HashMap<String, TrackedDownload>,
) -> Result<usize, String> {
    let saved = store.list_downloads().map_err(|e| e.to_string())?;
    let mut transitioned = 0usize;
    for mut record in saved {
        let is_active = matches!(
            record.state.as_str(),
            "downloading" | "queued" | "verifying" | "installing"
        );
        if is_active {
            record.state = "paused".to_string();
            record.updated_at = Utc::now();
            store.upsert_download(&record).map_err(|e| e.to_string())?;
            transitioned += 1;
        }
        let is_resumable = is_active || record.state == "paused";
        let connection_type = if record.infohash.starts_with("http:") {
            Some("http_seed".to_string())
        } else {
            None
        };
        if is_resumable || !downloads.contains_key(&record.download_id) {
            downloads.insert(
                record.download_id.clone(),
                TrackedDownload {
                    record,
                    download_speed_bps: 0,
                    upload_speed_bps: 0,
                    peers: 0,
                    connection_type,
                    target_folder_id: None,
                    external_download_key: None,
                    finalizing: false,
                },
            );
        }
    }
    Ok(transitioned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_download(id: &str, infohash: &str, state: &str, progress: f64) -> DownloadRecord {
        DownloadRecord {
            download_id: id.to_string(),
            source_id: "ext-src".to_string(),
            game_id: format!("game-{id}"),
            title: format!("Title {id}"),
            version: "external".to_string(),
            platform: "windows".to_string(),
            infohash: infohash.to_string(),
            state: state.to_string(),
            progress_percent: progress,
            downloaded_bytes: 512_000,
            total_bytes: 1_024_000,
            install_path: format!("/tmp/peerdeck/{id}"),
            error_message: None,
            updated_at: Utc::now(),
        }
    }

    #[test]
    fn restore_interrupted_downloads_transitions_active_to_paused_and_preserves_completed() {
        let store = Store::open_in_memory().unwrap();
        let active_http = sample_download(
            "dl-http",
            "http:https://cdn.example.com/game.zip",
            "downloading",
            45.0,
        );
        let queued_bt = sample_download("dl-queued", &"a".repeat(40), "queued", 0.0);
        let verifying_iroh = sample_download("dl-verify", "iroh:node123", "verifying", 99.0);
        let already_paused = sample_download("dl-paused", &"b".repeat(40), "paused", 30.0);
        let completed = sample_download("dl-done", &"c".repeat(40), "completed", 100.0);
        let mut errored = sample_download("dl-err", &"d".repeat(40), "error", 10.0);
        errored.error_message = Some("disk full".to_string());

        for rec in [
            &active_http,
            &queued_bt,
            &verifying_iroh,
            &already_paused,
            &completed,
            &errored,
        ] {
            store.upsert_download(rec).unwrap();
        }

        let mut downloads = HashMap::new();
        let transitioned = normalize_interrupted_downloads(&store, &mut downloads).unwrap();
        assert_eq!(transitioned, 3);

        for id in ["dl-http", "dl-queued", "dl-verify", "dl-paused"] {
            let mem = downloads.get(id).unwrap();
            assert_eq!(mem.record.state, "paused");
            assert_eq!(mem.download_speed_bps, 0);
            assert_eq!(mem.upload_speed_bps, 0);
            assert_eq!(mem.peers, 0);
            assert!(!mem.finalizing);
            let stored = store.get_download(id).unwrap().unwrap();
            assert_eq!(stored.state, "paused");
        }

        assert_eq!(
            downloads.get("dl-http").unwrap().connection_type.as_deref(),
            Some("http_seed")
        );
        assert_eq!(downloads.get("dl-done").unwrap().record.state, "completed");
        assert_eq!(
            store.get_download("dl-done").unwrap().unwrap().state,
            "completed"
        );
        assert_eq!(downloads.get("dl-err").unwrap().record.state, "error");
        assert_eq!(
            store.get_download("dl-err").unwrap().unwrap().state,
            "error"
        );

        let second_pass = normalize_interrupted_downloads(&store, &mut downloads).unwrap();
        assert_eq!(second_pass, 0);
    }
}
