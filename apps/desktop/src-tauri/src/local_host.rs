use std::collections::BTreeMap;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use axum::Router;
use axum::extract::{Path as AxumPath, State as AxumState};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Json};
use axum::routing::get;
use chrono::{Duration as ChronoDuration, Utc};
use opendepot_p2p::{
    ContentEngine, DownloadProgress, FetchedSourceBundle, HybridCatalogSync, RqbitEngine,
    compress_catalog, create_torrent_from_path,
};
use opendepot_spec::{
    AttestationPayload, CatalogDocument, CatalogEntry, CatalogPayload, CheckRecord, CriticalFile,
    CuratorKey, DistributionInfo, ExternalIds, GameMetadata, LaunchConfig, ManifestDocument,
    ManifestPayload, QuorumPolicy, RootKey, SCHEMA_VERSION, SourceDocument, SourcePayload,
    TransportsConfig, TrustSummary, validate_safe_relative_path,
};
use opendepot_trust::{
    KeyPairFile, create_attestation, generate_keypair, sha256_bytes, sha256_file, sign_catalog,
    sign_source, signing_key_from_hex,
};
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tokio::sync::Mutex as AsyncMutex;
use tracing::{error, info};

use crate::models::{AddLocalGameRequest, FolderScanResult, ShareInfo};

const PREFERRED_HTTP_PORT: u16 = 19420;
const ROOT_KEY_ID: &str = "local-root-1";
const CURATOR_KEY_ID: &str = "local-curator-1";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalSharedGame {
    pub game_id: String,
    pub version: String,
    pub platform: String,
    pub title: String,
    pub folder_path: String,
    pub torrent_rel_path: String,
    pub manifest_rel_path: String,
    pub infohash: String,
    pub total_size_bytes: u64,
    #[serde(default)]
    pub cover_url: Option<String>,
    #[serde(default)]
    pub hero_url: Option<String>,
    #[serde(default = "default_true")]
    pub local_seeding: bool,
}

fn default_true() -> bool {
    true
}

pub struct LocalGameMetadataPatch {
    pub title: Option<String>,
    pub version: Option<String>,
    pub executable: Option<String>,
    pub genres: Option<Vec<String>>,
    pub summary: Option<String>,
    pub cover_url: Option<Option<String>>,
    pub hero_url: Option<Option<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PeerPortResponse {
    port: u16,
}

#[derive(Clone)]
struct HttpHostState {
    source_dir: Arc<PathBuf>,
    p2p_port: Arc<AtomicU16>,
}

pub struct LocalHost {
    base_dir: PathBuf,
    source_dir: PathBuf,
    keys_dir: PathBuf,
    lan_ip: String,
    http_port: AtomicU16,
    p2p_port: Arc<AtomicU16>,
    iroh_node_id: StdMutex<Option<String>>,
    started: AtomicBool,
    start_lock: AsyncMutex<()>,
}

impl LocalHost {
    pub fn new(app_data_dir: &Path) -> Self {
        let base_dir = app_data_dir.join("local-source");
        let source_dir = base_dir.join("source");
        let keys_dir = base_dir.join("keys");
        let lan_ip = detect_lan_ip();
        Self {
            base_dir,
            source_dir,
            keys_dir,
            lan_ip,
            http_port: AtomicU16::new(0),
            p2p_port: Arc::new(AtomicU16::new(0)),
            iroh_node_id: StdMutex::new(None),
            started: AtomicBool::new(false),
            start_lock: AsyncMutex::new(()),
        }
    }

    pub fn source_dir(&self) -> &Path {
        &self.source_dir
    }

    pub fn from_dirs(source_dir: PathBuf, keys_dir: PathBuf, iroh_node_id: Option<String>) -> Self {
        let base_dir = source_dir
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| source_dir.clone());
        Self {
            base_dir,
            source_dir,
            keys_dir,
            lan_ip: "127.0.0.1".to_string(),
            http_port: AtomicU16::new(0),
            p2p_port: Arc::new(AtomicU16::new(0)),
            iroh_node_id: StdMutex::new(iroh_node_id),
            started: AtomicBool::new(false),
            start_lock: AsyncMutex::new(()),
        }
    }

    pub fn keys_dir(&self) -> &Path {
        &self.keys_dir
    }

    pub fn set_p2p_port(&self, port: u16) {
        if port > 0 {
            self.p2p_port.store(port, Ordering::SeqCst);
        }
    }

    pub fn set_iroh_node_id(&self, id: String) {
        if let Ok(mut guard) = self.iroh_node_id.lock() {
            *guard = Some(id);
        }
    }

    pub fn iroh_node_id(&self) -> Option<String> {
        self.iroh_node_id.lock().ok().and_then(|g| g.clone())
    }

    pub fn load_local_games(&self) -> Result<Vec<LocalSharedGame>, String> {
        let path = self.base_dir.join("local_games.json");
        if !path.exists() {
            return Ok(Vec::new());
        }
        let bytes = fs::read(&path).map_err(|e| format!("failed to read local_games.json: {e}"))?;
        serde_json::from_slice(&bytes)
            .map_err(|e| format!("failed to parse local_games.json: {e}"))
    }

    fn save_local_games(&self, games: &[LocalSharedGame]) -> Result<(), String> {
        fs::create_dir_all(&self.base_dir).map_err(|e| e.to_string())?;
        let path = self.base_dir.join("local_games.json");
        let bytes = serde_json::to_vec_pretty(games).map_err(|e| e.to_string())?;
        fs::write(&path, bytes).map_err(|e| format!("failed to write local_games.json: {e}"))
    }

    pub fn torrent_path(&self, rel: &str) -> PathBuf {
        self.source_dir.join(rel)
    }

    pub fn share_info(&self) -> ShareInfo {
        let active = self.started.load(Ordering::SeqCst);
        let http_port = self.http_port.load(Ordering::SeqCst);
        let p2p_port = self.p2p_port.load(Ordering::SeqCst);
        let display_port = if http_port > 0 {
            http_port
        } else {
            PREFERRED_HTTP_PORT
        };
        let share_url = format!("http://{}:{display_port}", self.lan_ip);
        let iroh_id = self.iroh_node_id();
        let iroh_online = iroh_id.is_some();
        let internet_share_code = iroh_id
            .as_ref()
            .map(|id| format!("iroh:{id}"))
            .unwrap_or_default();
        let source_id = self.read_existing_source_id().unwrap_or_default();
        let root_pk = self.root_public_key_hex();
        let swarm_share_code = iroh_id
            .as_deref()
            .map(|id| {
                opendepot_p2p::IrohNode::format_swarm_share_code(
                    id,
                    root_pk.as_deref(),
                    &[],
                    if source_id.is_empty() {
                        None
                    } else {
                        Some(source_id.as_str())
                    },
                )
            })
            .unwrap_or_default();
        let shared_games_count = self.load_local_games().map(|g| g.len()).unwrap_or(0);
        ShareInfo {
            active,
            share_url,
            internet_share_code,
            swarm_share_code,
            iroh_online,
            lan_ip: self.lan_ip.clone(),
            http_port,
            p2p_port,
            source_id,
            shared_games_count,
        }
    }

    pub fn root_public_key_hex(&self) -> Option<String> {
        let root_path = self.keys_dir.join("root.json");
        let bytes = fs::read(root_path).ok()?;
        let kp: KeyPairFile = serde_json::from_slice(&bytes).ok()?;
        Some(kp.public_key)
    }

    pub fn publish_dht_swarm_pointer(
        &self,
        dht: &opendepot_p2p::DhtBep44Client,
        swarm_peers: Vec<String>,
    ) -> Result<(), String> {
        let source_path = self.source_dir.join("source.json");
        let catalog_path = self.source_dir.join("catalog.json");
        if !source_path.is_file() || !catalog_path.is_file() {
            return Ok(());
        }
        let (root_kp, _) = self.load_or_create_keys()?;
        let root_sk = signing_key_from_hex(&root_kp.secret_key)
            .map_err(|e| format!("invalid root signing key: {e}"))?;
        let source_bytes = fs::read(&source_path).map_err(|e| e.to_string())?;
        let catalog_bytes = fs::read(&catalog_path).map_err(|e| e.to_string())?;
        let catalog: CatalogDocument =
            serde_json::from_slice(&catalog_bytes).map_err(|e| e.to_string())?;
        let src_sha = opendepot_trust::sha256_bytes(&source_bytes);
        let mut peers = Vec::new();
        if let Some(self_id) = self.iroh_node_id() {
            peers.push(self_id);
        }
        for p in swarm_peers {
            if !peers.contains(&p) && peers.len() < 10 {
                peers.push(p);
            }
        }
        let pointer = opendepot_spec::DhtCatalogPointer {
            v: 1,
            seq: catalog.payload.seq.max(1),
            ih: String::new(),
            src_sha,
            peers,
        };
        dht.publish_catalog_pointer(&root_sk, opendepot_spec::DEFAULT_DHT_SALT, &pointer)
            .map_err(|e| format!("failed to publish dht swarm pointer: {e}"))
    }

    pub fn stop_seeding_local_game(
        &self,
        game_id: &str,
    ) -> Result<Option<LocalSharedGame>, String> {
        let mut local_games = self.load_local_games()?;
        let Some(entry) = local_games.iter_mut().find(|g| g.game_id == game_id) else {
            return Ok(None);
        };
        entry.local_seeding = false;
        let updated = entry.clone();
        self.save_local_games(&local_games)?;
        Ok(Some(updated))
    }

    pub fn read_existing_source_id(&self) -> Option<String> {
        let path = self.source_dir.join("source.json");
        let bytes = fs::read(path).ok()?;
        let doc: SourceDocument = serde_json::from_slice(&bytes).ok()?;
        Some(doc.payload.source_id)
    }

    pub async fn ensure_server_started(&self, p2p_port: u16) -> Result<String, String> {
        self.set_p2p_port(p2p_port);
        let _guard = self.start_lock.lock().await;
        if self.started.load(Ordering::SeqCst) {
            let port = self.http_port.load(Ordering::SeqCst);
            return Ok(format!("http://{}:{port}", self.lan_ip));
        }

        fs::create_dir_all(self.source_dir.join("manifests")).map_err(|e| e.to_string())?;
        fs::create_dir_all(self.source_dir.join("torrents")).map_err(|e| e.to_string())?;
        fs::create_dir_all(self.source_dir.join("assets")).map_err(|e| e.to_string())?;
        fs::create_dir_all(&self.keys_dir).map_err(|e| e.to_string())?;

        let listener = match TcpListener::bind((Ipv4Addr::UNSPECIFIED, PREFERRED_HTTP_PORT)).await {
            Ok(listener) => listener,
            Err(_) => TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0))
                .await
                .map_err(|e| format!("failed to bind local share HTTP server: {e}"))?,
        };
        let bound_port = listener
            .local_addr()
            .map_err(|e| e.to_string())?
            .port();

        let host_state = HttpHostState {
            source_dir: Arc::new(self.source_dir.clone()),
            p2p_port: Arc::clone(&self.p2p_port),
        };

        let router = Router::new()
            .route("/p2p-peer", get(p2p_peer_handler))
            .route("/{*path}", get(serve_static_file))
            .with_state(host_state);

        self.http_port.store(bound_port, Ordering::SeqCst);
        self.started.store(true, Ordering::SeqCst);

        let lan_ip_log = self.lan_ip.clone();
        tauri::async_runtime::spawn(async move {
            info!(
                url = %format!("http://{lan_ip_log}:{bound_port}"),
                "started embedded LAN catalog host"
            );
            if let Err(err) = axum::serve(listener, router).await {
                error!(error = %err, "embedded LAN catalog host exited with error");
            }
        });

        Ok(format!("http://{}:{bound_port}", self.lan_ip))
    }

    pub async fn ensure_source_ready(
        &self,
        p2p_port: u16,
    ) -> Result<(String, SourceDocument, KeyPairFile), String> {
        let share_url = self.ensure_server_started(p2p_port).await?;
        let (root_kp, curator_kp) = self.load_or_create_keys()?;
        let source = self.ensure_source_document(&root_kp, &curator_kp, &share_url)?;
        if !self.source_dir.join("catalog.json").exists() {
            let _ = self.rebuild_and_sign_catalog(&source, &curator_kp)?;
        }
        Ok((share_url, source, curator_kp))
    }

    pub async fn add_and_share_game(
        &self,
        engine: &RqbitEngine,
        request: &AddLocalGameRequest,
        cover_url_override: Option<String>,
        hero_url_override: Option<String>,
    ) -> Result<(FetchedSourceBundle, LocalSharedGame, DownloadProgress), String> {
        let p2p_port = engine.listen_port().unwrap_or(0);
        let (share_url, source, curator_kp) = self.ensure_source_ready(p2p_port).await?;

        let folder_path = fs::canonicalize(Path::new(request.folder_path.trim()))
            .map_err(|e| format!("invalid game folder: {e}"))?;
        if !folder_path.is_dir() {
            return Err("selected path is not a directory".to_string());
        }

        let clean_title = request.title.trim().to_string();
        if clean_title.is_empty() {
            return Err("game title cannot be empty".to_string());
        }

        let clean_game_id = slugify_game_id(if request.game_id.trim().is_empty() {
            &clean_title
        } else {
            request.game_id.trim()
        });

        let clean_version = if request.version.trim().is_empty() {
            "1.0.0".to_string()
        } else {
            request.version.trim().to_string()
        };

        let clean_executable = request.executable.trim().replace('\\', "/");
        validate_safe_relative_path(&clean_executable)
            .map_err(|e| format!("invalid executable path: {e}"))?;

        let exec_full = fs::canonicalize(folder_path.join(&clean_executable))
            .map_err(|_| format!("executable not found inside folder: {clean_executable}"))?;
        if !exec_full.starts_with(&folder_path) || !exec_full.is_file() {
            return Err("executable must be a file inside the selected game folder".to_string());
        }

        let exec_for_hash = exec_full.clone();
        let exec_sha256 = tokio::task::spawn_blocking(move || sha256_file(&exec_for_hash))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| format!("failed to hash executable: {e}"))?;

        let created = create_torrent_from_path(&folder_path, Some(&clean_game_id), &[])
            .await
            .map_err(|e| format!("failed to create torrent: {e}"))?;

        let platform = detect_current_platform().to_string();
        let torrent_filename = format!("{clean_game_id}-{clean_version}-{platform}.torrent");
        let torrent_rel_path = format!("torrents/{torrent_filename}");
        let torrent_abs_path = self.source_dir.join(&torrent_rel_path);
        fs::create_dir_all(self.source_dir.join("torrents")).map_err(|e| e.to_string())?;
        fs::write(&torrent_abs_path, &created.torrent_bytes)
            .map_err(|e| format!("failed to write torrent file: {e}"))?;

        let genres: Vec<String> = request
            .genres
            .iter()
            .map(|g| g.trim().to_string())
            .filter(|g| !g.is_empty())
            .collect();
        let genres = if genres.is_empty() {
            vec!["Local".to_string()]
        } else {
            genres
        };
        let summary = if request.summary.trim().is_empty() {
            format!("Shared from local library on {}", self.lan_ip)
        } else {
            request.summary.trim().to_string()
        };

        let cover_url = cover_url_override.or_else(|| request.cover_url.clone());
        let hero_url = hero_url_override.or_else(|| request.hero_url.clone());

        let now = Utc::now();
        let manifest_payload = ManifestPayload {
            schema_version: SCHEMA_VERSION,
            source_id: source.payload.source_id.clone(),
            game_id: clean_game_id.clone(),
            title: clean_title.clone(),
            version: clean_version.clone(),
            platform: platform.clone(),
            release_date: now,
            metadata: GameMetadata {
                summary,
                genres,
                license: "Local Share".to_string(),
                external_ids: ExternalIds {
                    steam: request.steam_app_id.filter(|&id| id > 0),
                    ..ExternalIds::default()
                },
                cover_url: cover_url.clone(),
                hero_url: hero_url.clone(),
                logo_url: None,
            },
            distribution: DistributionInfo {
                protocol: "bittorrent".to_string(),
                infohash_v1: Some(created.infohash_v1.clone()),
                infohash_v2: None,
                torrent_url: Some(format!("{share_url}/{torrent_rel_path}")),
                magnet_uri: Some(created.magnet_uri.clone()),
                iroh_node_id: self.iroh_node_id(),
                web_seeds: Vec::new(),
                total_size_bytes: created.total_size_bytes,
                critical_files: vec![CriticalFile {
                    path: clean_executable.clone(),
                    sha256: exec_sha256,
                }],
                files_manifest: Vec::new(),
            },
            launch: LaunchConfig {
                executable: clean_executable,
                args: Vec::new(),
                working_dir: ".".to_string(),
                env: BTreeMap::new(),
                prerequisites: Vec::new(),
                linux_compat: None,
                save_paths: Vec::new(),
            },
            mods: Vec::new(),
        };

        let curator_sk = signing_key_from_hex(&curator_kp.secret_key)
            .map_err(|e| format!("invalid curator signing key: {e}"))?;
        let attestation = create_attestation(
            &manifest_payload,
            AttestationPayload {
                key_id: curator_kp.key_id.clone(),
                checked_at: now,
                checks: vec![CheckRecord {
                    tool: "opendepot-local-sha256".to_string(),
                    version: Some("0.1.0".to_string()),
                    result: "verified".to_string(),
                }],
                notes: Some("Signed automatically from local library".to_string()),
            },
            &curator_sk,
        )
        .map_err(|e| format!("failed to sign manifest attestation: {e}"))?;

        let manifest = ManifestDocument {
            payload: manifest_payload,
            attestations: vec![attestation],
        };

        let manifest_rel_path = format!("manifests/{clean_game_id}/{clean_version}.json");
        let manifest_abs_path = self.source_dir.join(&manifest_rel_path);
        if let Some(parent) = manifest_abs_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
        fs::write(&manifest_abs_path, &manifest_bytes)
            .map_err(|e| format!("failed to write manifest: {e}"))?;

        let shared_record = LocalSharedGame {
            game_id: clean_game_id.clone(),
            version: clean_version.clone(),
            platform: platform.clone(),
            title: clean_title,
            folder_path: folder_path.to_string_lossy().to_string(),
            torrent_rel_path,
            manifest_rel_path,
            infohash: created.infohash_v1.clone(),
            total_size_bytes: created.total_size_bytes,
            cover_url,
            hero_url,
            local_seeding: true,
        };

        let mut local_games = self.load_local_games()?;
        local_games.retain(|g| {
            !(g.game_id == shared_record.game_id
                && g.version == shared_record.version
                && g.platform == shared_record.platform)
        });
        local_games.push(shared_record.clone());
        self.save_local_games(&local_games)?;

        self.rebuild_and_sign_catalog(&source, &curator_kp)?;

        let progress = engine
            .add_torrent_bytes(created.torrent_bytes, folder_path, Vec::new(), true)
            .await
            .map_err(|e| format!("failed to start seeding torrent: {e}"))?;

        let bundle =
            HybridCatalogSync::fetch_from_local_bundle_dir(&self.source_dir, "https")
                .map_err(|e| format!("failed to read local catalog bundle: {e}"))?;

        Ok((bundle, shared_record, progress))
    }

    pub async fn unshare_game(
        &self,
        game_id: &str,
    ) -> Result<(Option<LocalSharedGame>, Option<FetchedSourceBundle>), String> {
        let mut local_games = self.load_local_games()?;
        let pos = local_games.iter().position(|g| g.game_id == game_id);
        let Some(idx) = pos else {
            return Ok((None, None));
        };
        let removed = local_games.remove(idx);
        self.save_local_games(&local_games)?;

        let source_path = self.source_dir.join("source.json");
        if source_path.exists() {
            let (root_kp, curator_kp) = self.load_or_create_keys()?;
            let p2p_port = self.p2p_port.load(Ordering::SeqCst);
            let share_url = self.ensure_server_started(p2p_port).await?;
            let source = self.ensure_source_document(&root_kp, &curator_kp, &share_url)?;
            self.rebuild_and_sign_catalog(&source, &curator_kp)?;
            let bundle = self.load_local_bundle()?;
            return Ok((Some(removed), Some(bundle)));
        }

        Ok((Some(removed), None))
    }

    pub async fn update_game_metadata(
        &self,
        game_id: &str,
        patch: LocalGameMetadataPatch,
    ) -> Result<Option<(FetchedSourceBundle, LocalSharedGame)>, String> {
        let mut local_games = self.load_local_games()?;
        let Some(idx) = local_games.iter().position(|g| g.game_id == game_id) else {
            return Ok(None);
        };

        let existing = local_games[idx].clone();
        let manifest_abs = self.source_dir.join(&existing.manifest_rel_path);
        let raw = fs::read(&manifest_abs)
            .map_err(|e| format!("failed to read local manifest: {e}"))?;
        let mut manifest: ManifestDocument = serde_json::from_slice(&raw)
            .map_err(|e| format!("failed to parse local manifest: {e}"))?;

        if let Some(title) = patch.title.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
            manifest.payload.title = title;
        }
        if let Some(version) = patch.version.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
            manifest.payload.version = version;
        }
        if let Some(exec_raw) = patch.executable.map(|s| s.trim().replace('\\', "/")).filter(|s| !s.is_empty()) {
            validate_safe_relative_path(&exec_raw)
                .map_err(|e| format!("invalid executable path: {e}"))?;
            let folder = PathBuf::from(&existing.folder_path);
            let exec_full = fs::canonicalize(folder.join(&exec_raw))
                .map_err(|_| format!("executable not found inside folder: {exec_raw}"))?;
            let canonical_folder = fs::canonicalize(&folder)
                .map_err(|e| format!("invalid game folder: {e}"))?;
            if !exec_full.starts_with(&canonical_folder) || !exec_full.is_file() {
                return Err("executable must be a file inside the game folder".to_string());
            }
            let hash_target = exec_full.clone();
            let sha = tokio::task::spawn_blocking(move || sha256_file(&hash_target))
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| format!("failed to hash executable: {e}"))?;
            manifest.payload.launch.executable = exec_raw.clone();
            manifest.payload.distribution.critical_files = vec![CriticalFile {
                path: exec_raw,
                sha256: sha,
            }];
        }
        if let Some(genres) = patch.genres {
            let cleaned: Vec<String> = genres
                .into_iter()
                .map(|g| g.trim().to_string())
                .filter(|g| !g.is_empty())
                .collect();
            if !cleaned.is_empty() {
                manifest.payload.metadata.genres = cleaned;
            }
        }
        if let Some(summary) = patch.summary {
            let trimmed = summary.trim();
            if !trimmed.is_empty() {
                manifest.payload.metadata.summary = trimmed.to_string();
            }
        }
        if let Some(cover_opt) = patch.cover_url {
            manifest.payload.metadata.cover_url = cover_opt;
        }
        if let Some(hero_opt) = patch.hero_url {
            manifest.payload.metadata.hero_url = hero_opt;
        }
        if manifest.payload.distribution.iroh_node_id.is_none() {
            manifest.payload.distribution.iroh_node_id = self.iroh_node_id();
        }

        let (root_kp, curator_kp) = self.load_or_create_keys()?;
        let curator_sk = signing_key_from_hex(&curator_kp.secret_key)
            .map_err(|e| format!("invalid curator signing key: {e}"))?;
        let attestation = create_attestation(
            &manifest.payload,
            AttestationPayload {
                key_id: curator_kp.key_id.clone(),
                checked_at: Utc::now(),
                checks: vec![CheckRecord {
                    tool: "opendepot-local-sha256".to_string(),
                    version: Some("0.1.0".to_string()),
                    result: "verified".to_string(),
                }],
                notes: Some("Updated from local library".to_string()),
            },
            &curator_sk,
        )
        .map_err(|e| format!("failed to sign updated manifest: {e}"))?;
        manifest.attestations = vec![attestation];

        let new_manifest_rel = format!(
            "manifests/{}/{}.json",
            manifest.payload.game_id, manifest.payload.version
        );
        let new_manifest_abs = self.source_dir.join(&new_manifest_rel);
        if let Some(parent) = new_manifest_abs.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
        fs::write(&new_manifest_abs, &manifest_bytes)
            .map_err(|e| format!("failed to write updated manifest: {e}"))?;

        let updated_shared = LocalSharedGame {
            game_id: manifest.payload.game_id.clone(),
            version: manifest.payload.version.clone(),
            platform: manifest.payload.platform.clone(),
            title: manifest.payload.title.clone(),
            folder_path: existing.folder_path,
            torrent_rel_path: existing.torrent_rel_path,
            manifest_rel_path: new_manifest_rel,
            infohash: existing.infohash,
            total_size_bytes: existing.total_size_bytes,
            cover_url: manifest.payload.metadata.cover_url.clone(),
            hero_url: manifest.payload.metadata.hero_url.clone(),
            local_seeding: existing.local_seeding,
        };
        local_games[idx] = updated_shared.clone();
        self.save_local_games(&local_games)?;

        let p2p_port = self.p2p_port.load(Ordering::SeqCst);
        let share_url = self.ensure_server_started(p2p_port).await?;
        let source = self.ensure_source_document(&root_kp, &curator_kp, &share_url)?;
        self.rebuild_and_sign_catalog(&source, &curator_kp)?;

        let bundle = self.load_local_bundle()?;
        Ok(Some((bundle, updated_shared)))
    }

    pub fn load_local_bundle(&self) -> Result<FetchedSourceBundle, String> {
        HybridCatalogSync::fetch_from_local_bundle_dir(&self.source_dir, "https")
            .map_err(|e| format!("failed to read local catalog bundle: {e}"))
    }

    fn load_or_create_keys(&self) -> Result<(KeyPairFile, KeyPairFile), String> {
        fs::create_dir_all(&self.keys_dir).map_err(|e| e.to_string())?;
        let root_path = self.keys_dir.join("root.json");
        let curator_path = self.keys_dir.join("curator.json");

        let root_kp = if root_path.exists() {
            let bytes = fs::read(&root_path).map_err(|e| e.to_string())?;
            serde_json::from_slice(&bytes).map_err(|e| e.to_string())?
        } else {
            let generated = generate_keypair(ROOT_KEY_ID, "root");
            let bytes = serde_json::to_vec_pretty(&generated).map_err(|e| e.to_string())?;
            fs::write(&root_path, bytes).map_err(|e| e.to_string())?;
            generated
        };

        let curator_kp = if curator_path.exists() {
            let bytes = fs::read(&curator_path).map_err(|e| e.to_string())?;
            serde_json::from_slice(&bytes).map_err(|e| e.to_string())?
        } else {
            let generated = generate_keypair(CURATOR_KEY_ID, "curator");
            let bytes = serde_json::to_vec_pretty(&generated).map_err(|e| e.to_string())?;
            fs::write(&curator_path, bytes).map_err(|e| e.to_string())?;
            generated
        };

        Ok((root_kp, curator_kp))
    }

    fn ensure_source_document(
        &self,
        root_kp: &KeyPairFile,
        curator_kp: &KeyPairFile,
        share_url: &str,
    ) -> Result<SourceDocument, String> {
        let source_path = self.source_dir.join("source.json");
        let now = Utc::now();
        let current_iroh_id = self.iroh_node_id();
        let existing: Option<SourceDocument> = if source_path.exists() {
            fs::read(&source_path)
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        } else {
            None
        };

        if let Some(ref doc) = existing
            && doc.payload.transports.https_mirrors == vec![share_url.to_string()]
            && doc.payload.transports.iroh_node_id == current_iroh_id
            && doc.payload.transports.dht_bep44.is_some()
            && doc.payload.expires_at > now + ChronoDuration::days(30)
        {
            return Ok(doc.clone());
        }

        let next_seq = existing
            .as_ref()
            .map(|d| d.payload.seq.saturating_add(1))
            .unwrap_or(1);

        let key_prefix: String = root_kp.public_key.chars().take(12).collect();
        let source_id = existing
            .as_ref()
            .map(|d| d.payload.source_id.clone())
            .unwrap_or_else(|| format!("local-{key_prefix}"));

        let host_label = std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .unwrap_or_else(|_| self.lan_ip.clone());

        let payload = SourcePayload {
            schema_version: SCHEMA_VERSION,
            source_id,
            name: format!("Local Share ({host_label})"),
            description: format!(
                "Personal Peerdeck library shared over Internet P2P and LAN from {}",
                self.lan_ip
            ),
            seq: next_seq,
            expires_at: now + ChronoDuration::days(365),
            quorum: QuorumPolicy {
                manifest_required: 1,
                revocation_required: 1,
                catalog_required: 1,
            },
            root_keys: vec![RootKey {
                key_id: root_kp.key_id.clone(),
                algorithm: root_kp.algorithm.clone(),
                public_key: root_kp.public_key.clone(),
            }],
            curator_keys: vec![CuratorKey {
                key_id: curator_kp.key_id.clone(),
                label: format!("Local Owner ({host_label})"),
                algorithm: curator_kp.algorithm.clone(),
                public_key: curator_kp.public_key.clone(),
            }],
            transports: TransportsConfig {
                https_mirrors: vec![share_url.to_string()],
                dht_bep44: Some(opendepot_spec::DhtBep44Config {
                    public_key: root_kp.public_key.clone(),
                    salt: opendepot_spec::DEFAULT_DHT_SALT.to_string(),
                }),
                iroh_node_id: current_iroh_id,
            },
        };

        let root_sk = signing_key_from_hex(&root_kp.secret_key)
            .map_err(|e| format!("invalid root signing key: {e}"))?;
        let signed = sign_source(payload, &root_kp.key_id, &root_sk)
            .map_err(|e| format!("failed to sign source.json: {e}"))?;

        let bytes = serde_json::to_vec_pretty(&signed).map_err(|e| e.to_string())?;
        fs::write(&source_path, bytes).map_err(|e| format!("failed to write source.json: {e}"))?;
        Ok(signed)
    }

    fn rebuild_and_sign_catalog(
        &self,
        source: &SourceDocument,
        curator_kp: &KeyPairFile,
    ) -> Result<CatalogDocument, String> {
        let catalog_path = self.source_dir.join("catalog.json");
        let prev_seq = if catalog_path.exists() {
            fs::read(&catalog_path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<CatalogDocument>(&bytes).ok())
                .map(|c| c.payload.seq)
                .unwrap_or(0)
        } else {
            0
        };

        let local_games = self.load_local_games()?;
        let mut entries = Vec::with_capacity(local_games.len());

        for item in &local_games {
            let manifest_abs = self.source_dir.join(&item.manifest_rel_path);
            let Ok(manifest_bytes) = fs::read(&manifest_abs) else {
                continue;
            };
            let Ok(manifest) = serde_json::from_slice::<ManifestDocument>(&manifest_bytes) else {
                continue;
            };
            let manifest_sha256 = sha256_bytes(&manifest_bytes);

            entries.push(CatalogEntry {
                game_id: manifest.payload.game_id,
                title: manifest.payload.title,
                version: manifest.payload.version,
                platform: manifest.payload.platform,
                summary: manifest.payload.metadata.summary,
                genres: manifest.payload.metadata.genres,
                license: manifest.payload.metadata.license,
                cover_url: manifest.payload.metadata.cover_url,
                hero_url: manifest.payload.metadata.hero_url,
                total_size_bytes: manifest.payload.distribution.total_size_bytes,
                manifest_path: item.manifest_rel_path.clone(),
                manifest_sha256,
                trust_summary: TrustSummary {
                    quorum_met: true,
                    valid_attestations: 1,
                    required_attestations: 1,
                    revoked: false,
                    curators: vec![curator_kp.key_id.clone()],
                },
            });
        }

        let payload = CatalogPayload {
            schema_version: SCHEMA_VERSION,
            source_id: source.payload.source_id.clone(),
            seq: prev_seq.saturating_add(1),
            expires_at: Utc::now() + ChronoDuration::days(365),
            entries,
        };

        let curator_sk = signing_key_from_hex(&curator_kp.secret_key)
            .map_err(|e| format!("invalid curator signing key: {e}"))?;
        let signed = sign_catalog(payload, &curator_kp.key_id, &curator_sk)
            .map_err(|e| format!("failed to sign catalog: {e}"))?;

        let raw_bytes = serde_json::to_vec_pretty(&signed).map_err(|e| e.to_string())?;
        fs::write(&catalog_path, &raw_bytes)
            .map_err(|e| format!("failed to write catalog.json: {e}"))?;

        let compressed =
            compress_catalog(&signed).map_err(|e| format!("failed to compress catalog: {e}"))?;
        fs::write(self.source_dir.join("catalog.json.zst"), compressed)
            .map_err(|e| format!("failed to write catalog.json.zst: {e}"))?;

        Ok(signed)
    }
}

async fn p2p_peer_handler(AxumState(state): AxumState<HttpHostState>) -> Json<PeerPortResponse> {
    Json(PeerPortResponse {
        port: state.p2p_port.load(Ordering::SeqCst),
    })
}

async fn serve_static_file(
    AxumState(state): AxumState<HttpHostState>,
    AxumPath(raw_path): AxumPath<String>,
) -> impl IntoResponse {
    let rel = raw_path.trim_start_matches('/');
    if validate_safe_relative_path(rel).is_err() {
        return (StatusCode::BAD_REQUEST, Vec::new()).into_response();
    }

    let Ok(canonical_root) = fs::canonicalize(state.source_dir.as_ref()) else {
        return (StatusCode::INTERNAL_SERVER_ERROR, Vec::new()).into_response();
    };
    let candidate = canonical_root.join(rel);
    let Ok(canonical_target) = fs::canonicalize(&candidate) else {
        return (StatusCode::NOT_FOUND, Vec::new()).into_response();
    };
    if !canonical_target.starts_with(&canonical_root) || !canonical_target.is_file() {
        return (StatusCode::FORBIDDEN, Vec::new()).into_response();
    }

    match tokio::fs::read(&canonical_target).await {
        Ok(bytes) => {
            let mime = content_type_for_path(rel);
            let mut response = (StatusCode::OK, bytes).into_response();
            if let Ok(value) = HeaderValue::from_str(mime) {
                response.headers_mut().insert(header::CONTENT_TYPE, value);
            }
            response
        }
        Err(_) => (StatusCode::NOT_FOUND, Vec::new()).into_response(),
    }
}

fn content_type_for_path(rel: &str) -> &'static str {
    let lower = rel.to_ascii_lowercase();
    if lower.ends_with(".json") {
        "application/json"
    } else if lower.ends_with(".zst") {
        "application/zstd"
    } else if lower.ends_with(".torrent") {
        "application/x-bittorrent"
    } else if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else {
        "application/octet-stream"
    }
}

pub fn detect_lan_ip() -> String {
    for target in ["8.8.8.8:80", "192.168.1.1:80"] {
        if let Ok(socket) = UdpSocket::bind("0.0.0.0:0")
            && socket.connect(target).is_ok()
            && let Ok(local_addr) = socket.local_addr()
        {
            let ip = local_addr.ip();
            if !ip.is_unspecified() && !ip.is_loopback() {
                return ip.to_string();
            }
        }
    }
    "127.0.0.1".to_string()
}

pub fn detect_current_platform() -> &'static str {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        "macos-arm64"
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        "macos-x64"
    }
    #[cfg(target_os = "windows")]
    {
        "windows-x64"
    }
    #[cfg(target_os = "linux")]
    {
        "linux-x64"
    }
    #[cfg(not(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        target_os = "windows",
        target_os = "linux"
    )))]
    {
        "unknown"
    }
}

pub fn slugify_game_id(raw: &str) -> String {
    let mut slug = String::with_capacity(raw.len());
    let mut last_hyphen = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_hyphen = false;
        } else if !last_hyphen && !slug.is_empty() {
            slug.push('-');
            last_hyphen = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        "local-game".to_string()
    } else {
        slug
    }
}

pub fn scan_game_folder_blocking(folder_path: &Path) -> Result<FolderScanResult, String> {
    let canonical = fs::canonicalize(folder_path)
        .map_err(|e| format!("unable to access folder {}: {e}", folder_path.display()))?;
    if !canonical.is_dir() {
        return Err("selected path is not a directory".to_string());
    }

    let suggested_title = canonical
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Local Game".to_string());
    let suggested_game_id = slugify_game_id(&suggested_title);

    let mut total_size_bytes = 0u64;
    let mut file_count = 0u64;
    let mut candidates: Vec<(usize, String)> = Vec::new();
    let mut stack: Vec<(PathBuf, usize)> = vec![(canonical.clone(), 0)];

    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                let inside_app = path
                    .file_name()
                    .map(|n| n.to_string_lossy().ends_with(".app"))
                    .unwrap_or(false);
                if inside_app {
                    collect_macos_app_executables(&canonical, &path, &mut candidates);
                }
                stack.push((path, depth + 1));
            } else if file_type.is_file() {
                file_count = file_count.saturating_add(1);
                if let Ok(meta) = entry.metadata() {
                    total_size_bytes = total_size_bytes.saturating_add(meta.len());
                    if depth <= 3
                        && is_candidate_executable(&path, &meta)
                        && let Ok(rel) = path.strip_prefix(&canonical)
                    {
                        let rel_str = rel.to_string_lossy().replace('\\', "/");
                        if validate_safe_relative_path(&rel_str).is_ok() {
                            candidates.push((depth, rel_str));
                        }
                    }
                }
            }
        }
    }

    let title_lower = suggested_title.to_ascii_lowercase();
    candidates.sort_by_key(|(depth, rel)| {
        let lower = rel.to_ascii_lowercase();
        let file_name = Path::new(&lower)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let deprioritize = is_helper_or_uninstaller(&file_name);
        let matches_title = !title_lower.is_empty() && file_name.contains(&title_lower);
        let is_exe = lower.ends_with(".exe");
        (deprioritize, !matches_title, !is_exe, *depth, rel.clone())
    });

    let mut executables = Vec::new();
    for (_, rel) in candidates {
        if !executables.contains(&rel) {
            executables.push(rel);
        }
    }

    Ok(FolderScanResult {
        folder_path: canonical.to_string_lossy().to_string(),
        suggested_title,
        suggested_game_id,
        platform: detect_current_platform().to_string(),
        total_size_bytes,
        file_count,
        executables,
    })
}

fn collect_macos_app_executables(
    root: &Path,
    app_bundle: &Path,
    candidates: &mut Vec<(usize, String)>,
) {
    let macos_dir = app_bundle.join("Contents").join("MacOS");
    let Ok(entries) = fs::read_dir(macos_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file()
            && let Ok(rel) = path.strip_prefix(root)
        {
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            if validate_safe_relative_path(&rel_str).is_ok() {
                candidates.push((0, rel_str));
            }
        }
    }
}

fn is_candidate_executable(path: &Path, metadata: &fs::Metadata) -> bool {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if matches!(ext.as_str(), "exe" | "bat" | "cmd" | "sh" | "appimage") {
        return true;
    }
    if matches!(
        ext.as_str(),
        "dll"
            | "so"
            | "dylib"
            | "txt"
            | "md"
            | "json"
            | "ini"
            | "cfg"
            | "png"
            | "jpg"
            | "pak"
            | "dat"
            | "zip"
            | "log"
    ) {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        false
    }
}

fn is_helper_or_uninstaller(file_name_lower: &str) -> bool {
    const IGNORE_TOKENS: &[&str] = &[
        "unins",
        "uninstall",
        "crash",
        "reporter",
        "updater",
        "vcredist",
        "redist",
        "dxsetup",
        "prereq",
        "cleanup",
        "helper",
        "unitycrashhandler",
        "ue4prereq",
    ];
    IGNORE_TOKENS
        .iter()
        .any(|token| file_name_lower.contains(token))
}

pub async fn probe_lan_peers(mirrors: &[String]) -> Vec<SocketAddr> {
    let Ok(client) = reqwest::Client::builder()
        .connect_timeout(Duration::from_millis(1200))
        .timeout(Duration::from_millis(1500))
        .build()
    else {
        return Vec::new();
    };

    let mut peers = Vec::new();
    for mirror in mirrors {
        let base = mirror.trim().trim_end_matches('/');
        let Ok(parsed_url) = reqwest::Url::parse(base) else {
            continue;
        };
        let Some(host) = parsed_url.host_str() else {
            continue;
        };

        let peer_url = format!("{base}/p2p-peer");
        let Ok(resp) = client.get(&peer_url).send().await else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(body) = resp.json::<PeerPortResponse>().await else {
            continue;
        };
        if body.port == 0 {
            continue;
        }

        if let Ok(ip) = host.parse::<IpAddr>() {
            let addr = SocketAddr::new(ip, body.port);
            if !peers.contains(&addr) {
                peers.push(addr);
            }
        } else if let Ok(mut resolved) = tokio::net::lookup_host((host, body.port)).await
            && let Some(addr) = resolved.next()
            && !peers.contains(&addr)
        {
            peers.push(addr);
        }
    }
    peers
}
