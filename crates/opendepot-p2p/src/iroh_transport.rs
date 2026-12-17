use std::collections::{HashMap, VecDeque};
use std::io::{Cursor, Read, SeekFrom};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use iroh::address_lookup::memory::MemoryLookup;
use iroh::endpoint::{Connection, ConnectionError, RecvStream, SendStream, presets};
use iroh::protocol::{AcceptError, ProtocolHandler, Router};
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayMode, SecretKey};
use opendepot_spec::validate_safe_relative_path;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::fs::OpenOptions;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::{RwLock, Semaphore};
use tokio::task::JoinSet;
use tracing::{debug, warn};

use crate::error::P2pError;
use crate::sync::HybridCatalogSync;
use crate::types::FetchedSourceBundle;

pub const OPENDEPOT_IROH_ALPN: &[u8] = b"/opendepot/v1";

const MAX_REQUEST_BYTES: usize = 64 * 1024;
const MAX_RESPONSE_HEADER_BYTES: usize = 16 * 1024 * 1024;
const MAX_CATALOG_BUNDLE_BYTES: usize = 64 * 1024 * 1024;
const STREAM_CHUNK_SIZE: usize = 256 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const ONLINE_WAIT_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_CONCURRENT_FILE_STREAMS: usize = 6;
const PROGRESS_EMIT_INTERVAL: Duration = Duration::from_millis(250);
const SPEED_WINDOW_DURATION: Duration = Duration::from_secs(3);
const ZSTD_BUNDLE_LEVEL: i32 = 3;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IrohFileEntry {
    pub rel_path: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IrohDownloadProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub speed_bps: u64,
    pub completed_files: usize,
    pub total_files: usize,
    pub current_file: String,
}

#[derive(Debug, Serialize, Deserialize)]
enum IrohRequest {
    GetCatalogBundle,
    GetFileList {
        game_id: String,
        version: String,
    },
    FetchFile {
        game_id: String,
        version: String,
        rel_path: String,
        offset: u64,
    },
}

#[derive(Debug, Serialize, Deserialize)]
enum IrohResponse {
    CatalogBundle { zstd_bytes_len: u64 },
    FileList { files: Vec<IrohFileEntry>, total_bytes: u64 },
    FileStream { total_size: u64, send_bytes: u64 },
    Error { message: String },
}

#[derive(Debug, Default)]
struct IrohShareRegistry {
    catalog_source_dir: Option<PathBuf>,
    shared_games: HashMap<(String, String), PathBuf>,
}

#[derive(Debug, Clone)]
struct OpenDepotProtocolHandler {
    registry: Arc<RwLock<IrohShareRegistry>>,
}

struct IrohNodeInner {
    endpoint: Endpoint,
    router: Router,
    memory_lookup: MemoryLookup,
    registry: Arc<RwLock<IrohShareRegistry>>,
}

#[derive(Clone)]
pub struct IrohNode {
    inner: Arc<IrohNodeInner>,
}

struct SpeedTracker {
    samples: VecDeque<(Instant, u64)>,
    last_emit: Option<Instant>,
}

impl SpeedTracker {
    fn new(now: Instant, initial_bytes: u64) -> Self {
        let mut samples = VecDeque::with_capacity(16);
        samples.push_back((now, initial_bytes));
        Self {
            samples,
            last_emit: None,
        }
    }

    fn record_and_speed(&mut self, now: Instant, total_downloaded: u64) -> u64 {
        self.samples.push_back((now, total_downloaded));
        while self.samples.len() > 2 {
            if let Some((oldest_time, _)) = self.samples.front()
                && now.saturating_duration_since(*oldest_time) > SPEED_WINDOW_DURATION
            {
                self.samples.pop_front();
            } else {
                break;
            }
        }
        if let Some((start_time, start_bytes)) = self.samples.front() {
            let elapsed = now.saturating_duration_since(*start_time).as_secs_f64();
            let delta = total_downloaded.saturating_sub(*start_bytes);
            if elapsed > 0.001 {
                return (delta as f64 / elapsed) as u64;
            }
        }
        0
    }

    fn should_emit(&mut self, now: Instant, force: bool) -> bool {
        if force {
            self.last_emit = Some(now);
            return true;
        }
        match self.last_emit {
            None => {
                self.last_emit = Some(now);
                true
            }
            Some(prev) if now.saturating_duration_since(prev) >= PROGRESS_EMIT_INTERVAL => {
                self.last_emit = Some(now);
                true
            }
            Some(_) => false,
        }
    }
}

fn load_or_create_secret_key(secret_key_path: Option<&Path>) -> Result<SecretKey, P2pError> {
    if let Some(path) = secret_key_path
        && path.exists()
    {
        let raw_hex = std::fs::read_to_string(path)?;
        let bytes = hex::decode(raw_hex.trim())?;
        let arr: [u8; 32] = bytes
            .try_into()
            .map_err(|_| P2pError::Iroh("invalid secret key length in file".to_string()))?;
        return Ok(SecretKey::from_bytes(&arr));
    }

    let secret_key = SecretKey::generate();

    if let Some(path) = secret_key_path {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let hex_str = hex::encode(secret_key.to_bytes());
        std::fs::write(path, hex_str)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let perms = std::fs::Permissions::from_mode(0o600);
            std::fs::set_permissions(path, perms)?;
        }
    }

    Ok(secret_key)
}

async fn write_frame<T: Serialize>(send: &mut SendStream, msg: &T) -> Result<(), P2pError> {
    let payload = serde_json::to_vec(msg)?;
    let len = u32::try_from(payload.len())
        .map_err(|_| P2pError::Iroh("frame exceeds maximum size".to_string()))?;
    send.write_all(&len.to_be_bytes())
        .await
        .map_err(|e| P2pError::Iroh(e.to_string()))?;
    send.write_all(&payload)
        .await
        .map_err(|e| P2pError::Iroh(e.to_string()))?;
    Ok(())
}

async fn read_frame<T: DeserializeOwned>(
    recv: &mut RecvStream,
    max_len: usize,
) -> Result<T, P2pError> {
    let mut len_buf = [0u8; 4];
    recv.read_exact(&mut len_buf)
        .await
        .map_err(|e| P2pError::Iroh(e.to_string()))?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len > max_len {
        return Err(P2pError::Iroh(format!(
            "frame size {len} exceeds maximum {max_len}"
        )));
    }
    let mut payload = vec![0u8; len];
    recv.read_exact(&mut payload)
        .await
        .map_err(|e| P2pError::Iroh(e.to_string()))?;
    let decoded = serde_json::from_slice(&payload)?;
    Ok(decoded)
}

fn collect_shared_files(root_dir: &Path) -> Result<(Vec<IrohFileEntry>, u64), P2pError> {
    let canonical_root = std::fs::canonicalize(root_dir)?;
    let mut files = Vec::new();
    let mut total_bytes = 0u64;
    let mut stack = vec![canonical_root.clone()];

    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            if file_type.is_symlink() {
                continue;
            }
            let path = entry.path();
            if file_type.is_dir() {
                stack.push(path);
            } else if file_type.is_file() {
                let rel = path
                    .strip_prefix(&canonical_root)
                    .map_err(|e| P2pError::InvalidPath(e.to_string()))?;
                let mut parts = Vec::new();
                for comp in rel.components() {
                    let s = comp
                        .as_os_str()
                        .to_str()
                        .ok_or_else(|| P2pError::InvalidPath(rel.display().to_string()))?;
                    parts.push(s);
                }
                let rel_path = parts.join("/");
                validate_safe_relative_path(&rel_path)?;
                let size = entry.metadata()?.len();
                total_bytes = total_bytes.saturating_add(size);
                files.push(IrohFileEntry { rel_path, size });
            }
        }
    }

    files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    Ok((files, total_bytes))
}

fn resolve_safe_shared_file(root_dir: &Path, rel_path: &str) -> Result<PathBuf, P2pError> {
    validate_safe_relative_path(rel_path)?;
    let canonical_root = std::fs::canonicalize(root_dir)?;
    let candidate = canonical_root.join(rel_path);
    let canonical_file = std::fs::canonicalize(&candidate)?;
    if !canonical_file.starts_with(&canonical_root) {
        return Err(P2pError::InvalidPath(format!(
            "path escapes shared root: {rel_path}"
        )));
    }
    if !canonical_file.is_file() {
        return Err(P2pError::InvalidPath(format!(
            "target is not a regular file: {rel_path}"
        )));
    }
    Ok(canonical_file)
}

async fn send_error_and_finish(send: &mut SendStream, message: String) {
    let _ = write_frame(send, &IrohResponse::Error { message }).await;
    let _ = send.finish();
}

async fn handle_bi_stream(
    registry: Arc<RwLock<IrohShareRegistry>>,
    mut send: SendStream,
    mut recv: RecvStream,
) {
    let request: IrohRequest = match read_frame(&mut recv, MAX_REQUEST_BYTES).await {
        Ok(req) => req,
        Err(err) => {
            send_error_and_finish(&mut send, err.to_string()).await;
            return;
        }
    };

    match request {
        IrohRequest::GetCatalogBundle => {
            let source_dir = {
                let guard = registry.read().await;
                guard.catalog_source_dir.clone()
            };
            let Some(source_dir) = source_dir else {
                send_error_and_finish(
                    &mut send,
                    "catalog source directory is not configured".to_string(),
                )
                .await;
                return;
            };

            let compressed_res = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, P2pError> {
                let bundle = HybridCatalogSync::fetch_from_local_bundle_dir(
                    &source_dir,
                    "iroh_quic",
                )?;
                let json = serde_json::to_vec(&bundle)?;
                let compressed = zstd::encode_all(Cursor::new(json), ZSTD_BUNDLE_LEVEL)?;
                Ok(compressed)
            })
            .await;

            let compressed = match compressed_res {
                Ok(Ok(bytes)) => bytes,
                Ok(Err(err)) => {
                    send_error_and_finish(&mut send, err.to_string()).await;
                    return;
                }
                Err(err) => {
                    send_error_and_finish(&mut send, err.to_string()).await;
                    return;
                }
            };

            let header = IrohResponse::CatalogBundle {
                zstd_bytes_len: compressed.len() as u64,
            };
            if write_frame(&mut send, &header).await.is_err() {
                return;
            }
            for chunk in compressed.chunks(STREAM_CHUNK_SIZE) {
                if send.write_all(chunk).await.is_err() {
                    return;
                }
            }
            let _ = send.finish();
        }
        IrohRequest::GetFileList { game_id, version } => {
            let folder = {
                let guard = registry.read().await;
                guard.shared_games.get(&(game_id, version)).cloned()
            };
            let Some(folder) = folder else {
                send_error_and_finish(&mut send, "shared game not found".to_string()).await;
                return;
            };

            let list_res = tokio::task::spawn_blocking(move || collect_shared_files(&folder)).await;
            match list_res {
                Ok(Ok((files, total_bytes))) => {
                    let _ = write_frame(&mut send, &IrohResponse::FileList { files, total_bytes })
                        .await;
                    let _ = send.finish();
                }
                Ok(Err(err)) => {
                    send_error_and_finish(&mut send, err.to_string()).await;
                }
                Err(err) => {
                    send_error_and_finish(&mut send, err.to_string()).await;
                }
            }
        }
        IrohRequest::FetchFile {
            game_id,
            version,
            rel_path,
            offset,
        } => {
            if let Err(err) = validate_safe_relative_path(&rel_path) {
                send_error_and_finish(&mut send, err.to_string()).await;
                return;
            }
            let folder = {
                let guard = registry.read().await;
                guard.shared_games.get(&(game_id, version)).cloned()
            };
            let Some(folder) = folder else {
                send_error_and_finish(&mut send, "shared game not found".to_string()).await;
                return;
            };

            let rel_for_resolve = rel_path.clone();
            let resolved = tokio::task::spawn_blocking(move || {
                resolve_safe_shared_file(&folder, &rel_for_resolve)
            })
            .await;

            let file_path = match resolved {
                Ok(Ok(path)) => path,
                Ok(Err(err)) => {
                    send_error_and_finish(&mut send, err.to_string()).await;
                    return;
                }
                Err(err) => {
                    send_error_and_finish(&mut send, err.to_string()).await;
                    return;
                }
            };

            let mut file = match tokio::fs::File::open(&file_path).await {
                Ok(f) => f,
                Err(err) => {
                    send_error_and_finish(&mut send, err.to_string()).await;
                    return;
                }
            };

            let total_size = match file.metadata().await {
                Ok(meta) => meta.len(),
                Err(err) => {
                    send_error_and_finish(&mut send, err.to_string()).await;
                    return;
                }
            };

            if offset > total_size {
                send_error_and_finish(
                    &mut send,
                    format!("offset {offset} exceeds file size {total_size}"),
                )
                .await;
                return;
            }

            if offset > 0
                && let Err(err) = file.seek(SeekFrom::Start(offset)).await
            {
                send_error_and_finish(&mut send, err.to_string()).await;
                return;
            }

            let send_bytes = total_size - offset;
            let header = IrohResponse::FileStream {
                total_size,
                send_bytes,
            };
            if write_frame(&mut send, &header).await.is_err() {
                return;
            }

            let mut remaining = send_bytes;
            let mut buf = vec![0u8; STREAM_CHUNK_SIZE];
            while remaining > 0 {
                let to_read = remaining.min(STREAM_CHUNK_SIZE as u64) as usize;
                match file.read(&mut buf[..to_read]).await {
                    Ok(0) => {
                        return;
                    }
                    Ok(n) => {
                        if send.write_all(&buf[..n]).await.is_err() {
                            return;
                        }
                        remaining -= n as u64;
                    }
                    Err(err) => {
                        warn!(error = %err, "error reading shared file during stream");
                        return;
                    }
                }
            }
            let _ = send.finish();
        }
    }
}

impl ProtocolHandler for OpenDepotProtocolHandler {
    async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
        let mut tasks = JoinSet::new();
        loop {
            match connection.accept_bi().await {
                Ok((send, recv)) => {
                    let registry = self.registry.clone();
                    tasks.spawn(async move {
                        handle_bi_stream(registry, send, recv).await;
                    });
                }
                Err(ConnectionError::ApplicationClosed(_)) | Err(ConnectionError::LocallyClosed) => {
                    break;
                }
                Err(err) => {
                    debug!(error = %err, "iroh connection accept_bi ended");
                    break;
                }
            }
        }
        while tasks.join_next().await.is_some() {}
        Ok(())
    }
}

impl IrohNode {
    pub async fn start(secret_key_path: Option<&Path>) -> Result<Self, P2pError> {
        let secret_key = load_or_create_secret_key(secret_key_path)?;
        let memory_lookup = MemoryLookup::new();
        let endpoint = Endpoint::builder(presets::N0)
            .secret_key(secret_key)
            .address_lookup(memory_lookup.clone())
            .bind()
            .await
            .map_err(|e| P2pError::Iroh(e.to_string()))?;

        let registry = Arc::new(RwLock::new(IrohShareRegistry::default()));
        let handler = OpenDepotProtocolHandler {
            registry: registry.clone(),
        };
        let router = Router::builder(endpoint.clone())
            .accept(OPENDEPOT_IROH_ALPN, handler)
            .spawn();

        let _ = tokio::time::timeout(ONLINE_WAIT_TIMEOUT, endpoint.online()).await;

        Ok(Self {
            inner: Arc::new(IrohNodeInner {
                endpoint,
                router,
                memory_lookup,
                registry,
            }),
        })
    }

    pub async fn start_local(secret_key_path: Option<&Path>) -> Result<Self, P2pError> {
        let secret_key = load_or_create_secret_key(secret_key_path)?;
        let memory_lookup = MemoryLookup::new();
        let endpoint = Endpoint::builder(presets::Minimal)
            .relay_mode(RelayMode::Disabled)
            .secret_key(secret_key)
            .address_lookup(memory_lookup.clone())
            .bind()
            .await
            .map_err(|e| P2pError::Iroh(e.to_string()))?;

        let registry = Arc::new(RwLock::new(IrohShareRegistry::default()));
        let handler = OpenDepotProtocolHandler {
            registry: registry.clone(),
        };
        let router = Router::builder(endpoint.clone())
            .accept(OPENDEPOT_IROH_ALPN, handler)
            .spawn();

        Ok(Self {
            inner: Arc::new(IrohNodeInner {
                endpoint,
                router,
                memory_lookup,
                registry,
            }),
        })
    }

    pub fn node_id(&self) -> String {
        self.inner.endpoint.id().to_string()
    }

    pub fn share_code(&self) -> String {
        format!("iroh:{}", self.node_id())
    }

    pub fn endpoint_addr(&self) -> EndpointAddr {
        self.inner.endpoint.addr()
    }

    pub fn add_peer_addr(&self, addr: EndpointAddr) {
        self.inner.memory_lookup.add_endpoint_info(addr);
    }

    pub fn parse_node_id(input: &str) -> Result<String, P2pError> {
        let trimmed = input.trim();
        let stripped = trimmed
            .strip_prefix("opendepot://")
            .unwrap_or(trimmed);
        let stripped = stripped
            .strip_prefix("iroh:")
            .unwrap_or(stripped)
            .trim_end_matches('/');
        let endpoint_id = EndpointId::from_str(stripped)
            .map_err(|_| P2pError::InvalidIrohNodeId(input.to_string()))?;
        Ok(endpoint_id.to_string())
    }

    pub async fn set_catalog_source_dir(&self, source_dir: PathBuf) {
        let mut guard = self.inner.registry.write().await;
        guard.catalog_source_dir = Some(source_dir);
    }

    pub async fn register_shared_game(
        &self,
        game_id: String,
        version: String,
        folder_path: PathBuf,
    ) {
        let mut guard = self.inner.registry.write().await;
        guard.shared_games.insert((game_id, version), folder_path);
    }

    pub async fn unregister_shared_game(&self, game_id: &str, version: &str) {
        let mut guard = self.inner.registry.write().await;
        guard
            .shared_games
            .remove(&(game_id.to_string(), version.to_string()));
    }

    async fn connect_remote(&self, remote_code: &str) -> Result<Connection, P2pError> {
        let normalized = Self::parse_node_id(remote_code)?;
        let endpoint_id = EndpointId::from_str(&normalized)
            .map_err(|_| P2pError::InvalidIrohNodeId(remote_code.to_string()))?;

        let conn = tokio::time::timeout(
            CONNECT_TIMEOUT,
            self.inner.endpoint.connect(endpoint_id, OPENDEPOT_IROH_ALPN),
        )
        .await
        .map_err(|_| P2pError::Iroh(format!("connection timed out to {normalized}")))?
        .map_err(|e| P2pError::Iroh(e.to_string()))?;

        Ok(conn)
    }

    pub async fn fetch_catalog_bundle(
        &self,
        remote_code: &str,
    ) -> Result<FetchedSourceBundle, P2pError> {
        let conn = self.connect_remote(remote_code).await?;
        let result = async {
            let (mut send, mut recv) = conn
                .open_bi()
                .await
                .map_err(|e| P2pError::Iroh(e.to_string()))?;
            write_frame(&mut send, &IrohRequest::GetCatalogBundle).await?;
            send.finish().map_err(|e| P2pError::Iroh(e.to_string()))?;

            let response: IrohResponse = read_frame(&mut recv, MAX_RESPONSE_HEADER_BYTES).await?;
            match response {
                IrohResponse::CatalogBundle { zstd_bytes_len } => {
                    if zstd_bytes_len > MAX_CATALOG_BUNDLE_BYTES as u64 {
                        return Err(P2pError::CatalogTooLarge(MAX_CATALOG_BUNDLE_BYTES));
                    }
                    let mut compressed = vec![0u8; zstd_bytes_len as usize];
                    recv.read_exact(&mut compressed)
                        .await
                        .map_err(|e| P2pError::Iroh(e.to_string()))?;

                    let mut bundle = tokio::task::spawn_blocking(move || {
                        let decoder = zstd::stream::Decoder::new(Cursor::new(compressed))?;
                        let mut limited = decoder.take((MAX_CATALOG_BUNDLE_BYTES + 1) as u64);
                        let mut raw = Vec::new();
                        limited.read_to_end(&mut raw)?;
                        if raw.len() > MAX_CATALOG_BUNDLE_BYTES {
                            return Err(P2pError::CatalogTooLarge(MAX_CATALOG_BUNDLE_BYTES));
                        }
                        let bundle: FetchedSourceBundle = serde_json::from_slice(&raw)?;
                        Ok(bundle)
                    })
                    .await
                    .map_err(|e| P2pError::Iroh(e.to_string()))??;

                    bundle.transport_used = "iroh_quic".to_string();
                    Ok(bundle)
                }
                IrohResponse::Error { message } => Err(P2pError::Iroh(message)),
                _ => Err(P2pError::Iroh(
                    "unexpected response for catalog bundle request".to_string(),
                )),
            }
        }
        .await;

        conn.close(0u32.into(), b"done");
        result
    }

    pub async fn download_game<F>(
        &self,
        remote_code: &str,
        game_id: &str,
        version: &str,
        dest_dir: &Path,
        cancelled: Arc<AtomicBool>,
        on_progress: F,
    ) -> Result<u64, P2pError>
    where
        F: Fn(IrohDownloadProgress) + Send + Sync + 'static,
    {
        if cancelled.load(Ordering::SeqCst) {
            return Err(P2pError::Cancelled);
        }

        let conn = self.connect_remote(remote_code).await?;

        let list_res = async {
            let (mut send, mut recv) = conn
                .open_bi()
                .await
                .map_err(|e| P2pError::Iroh(e.to_string()))?;
            write_frame(
                &mut send,
                &IrohRequest::GetFileList {
                    game_id: game_id.to_string(),
                    version: version.to_string(),
                },
            )
            .await?;
            send.finish().map_err(|e| P2pError::Iroh(e.to_string()))?;

            let response: IrohResponse = read_frame(&mut recv, MAX_RESPONSE_HEADER_BYTES).await?;
            match response {
                IrohResponse::FileList { files, total_bytes } => Ok((files, total_bytes)),
                IrohResponse::Error { message } => Err(P2pError::Iroh(message)),
                _ => Err(P2pError::Iroh(
                    "unexpected response for file list request".to_string(),
                )),
            }
        }
        .await;

        let (files, total_bytes) = match list_res {
            Ok(data) => data,
            Err(err) => {
                conn.close(1u32.into(), b"error");
                return Err(err);
            }
        };

        for entry in &files {
            if let Err(err) = validate_safe_relative_path(&entry.rel_path) {
                conn.close(1u32.into(), b"invalid path");
                return Err(P2pError::Spec(err));
            }
        }

        tokio::fs::create_dir_all(dest_dir).await?;

        let total_files = files.len();
        let downloaded_bytes = Arc::new(AtomicU64::new(0));
        let completed_files = Arc::new(AtomicUsize::new(0));
        let current_file = Arc::new(Mutex::new(String::new()));
        let on_progress = Arc::new(on_progress);

        let mut pending: Vec<(IrohFileEntry, PathBuf, u64)> = Vec::new();
        for entry in files {
            if cancelled.load(Ordering::SeqCst) {
                conn.close(2u32.into(), b"cancelled");
                return Err(P2pError::Cancelled);
            }
            let target_path = dest_dir.join(&entry.rel_path);
            if let Some(parent) = target_path.parent() {
                tokio::fs::create_dir_all(parent).await?;
            }
            let offset = match tokio::fs::metadata(&target_path).await {
                Ok(meta) if meta.is_file() => {
                    let disk_len = meta.len();
                    if disk_len == entry.size {
                        downloaded_bytes.fetch_add(entry.size, Ordering::SeqCst);
                        completed_files.fetch_add(1, Ordering::SeqCst);
                        continue;
                    } else if disk_len < entry.size {
                        downloaded_bytes.fetch_add(disk_len, Ordering::SeqCst);
                        disk_len
                    } else {
                        0
                    }
                }
                _ => 0,
            };
            pending.push((entry, target_path, offset));
        }

        let initial_bytes = downloaded_bytes.load(Ordering::SeqCst);
        let speed_tracker = Arc::new(Mutex::new(SpeedTracker::new(Instant::now(), initial_bytes)));

        let emit_progress = |force: bool, file_name: Option<&str>| {
            let now = Instant::now();
            let dl = downloaded_bytes.load(Ordering::SeqCst);
            if let Some(name) = file_name
                && let Ok(mut guard) = current_file.lock()
            {
                *guard = name.to_string();
            }
            let should_and_speed = if let Ok(mut tracker) = speed_tracker.lock() {
                let speed = tracker.record_and_speed(now, dl);
                if tracker.should_emit(now, force) {
                    Some(speed)
                } else {
                    None
                }
            } else {
                None
            };
            if let Some(speed_bps) = should_and_speed {
                let current = current_file
                    .lock()
                    .map(|g| g.clone())
                    .unwrap_or_default();
                on_progress(IrohDownloadProgress {
                    downloaded_bytes: dl,
                    total_bytes,
                    speed_bps,
                    completed_files: completed_files.load(Ordering::SeqCst),
                    total_files,
                    current_file: current,
                });
            }
        };

        emit_progress(true, None);

        let semaphore = Arc::new(Semaphore::new(MAX_CONCURRENT_FILE_STREAMS));
        let mut join_set = JoinSet::new();

        for (entry, target_path, offset) in pending {
            let permit = semaphore
                .clone()
                .acquire_owned()
                .await
                .map_err(|e| P2pError::Iroh(e.to_string()))?;

            if cancelled.load(Ordering::SeqCst) {
                drop(permit);
                join_set.abort_all();
                conn.close(2u32.into(), b"cancelled");
                return Err(P2pError::Cancelled);
            }

            let conn = conn.clone();
            let game_id = game_id.to_string();
            let version = version.to_string();
            let cancelled = cancelled.clone();
            let downloaded_bytes = downloaded_bytes.clone();
            let completed_files = completed_files.clone();
            let current_file = current_file.clone();
            let speed_tracker = speed_tracker.clone();
            let on_progress = on_progress.clone();

            join_set.spawn(async move {
                let _permit = permit;
                if cancelled.load(Ordering::SeqCst) {
                    return Err(P2pError::Cancelled);
                }

                let (mut send, mut recv) = conn
                    .open_bi()
                    .await
                    .map_err(|e| P2pError::Iroh(e.to_string()))?;

                write_frame(
                    &mut send,
                    &IrohRequest::FetchFile {
                        game_id,
                        version,
                        rel_path: entry.rel_path.clone(),
                        offset,
                    },
                )
                .await?;
                send.finish().map_err(|e| P2pError::Iroh(e.to_string()))?;

                let response: IrohResponse =
                    read_frame(&mut recv, MAX_RESPONSE_HEADER_BYTES).await?;
                let send_bytes = match response {
                    IrohResponse::FileStream {
                        total_size,
                        send_bytes,
                    } => {
                        if total_size != entry.size || offset + send_bytes != entry.size {
                            return Err(P2pError::Iroh(format!(
                                "file size mismatch for {}: expected {}, got {} (send_bytes {})",
                                entry.rel_path, entry.size, total_size, send_bytes
                            )));
                        }
                        send_bytes
                    }
                    IrohResponse::Error { message } => return Err(P2pError::Iroh(message)),
                    _ => {
                        return Err(P2pError::Iroh(
                            "unexpected response for file stream request".to_string(),
                        ));
                    }
                };

                let mut file = if offset > 0 {
                    let mut f = OpenOptions::new().write(true).open(&target_path).await?;
                    f.seek(SeekFrom::Start(offset)).await?;
                    f
                } else {
                    OpenOptions::new()
                        .create(true)
                        .write(true)
                        .truncate(true)
                        .open(&target_path)
                        .await?
                };

                let mut remaining = send_bytes;
                let mut buf = vec![0u8; STREAM_CHUNK_SIZE];
                while remaining > 0 {
                    if cancelled.load(Ordering::SeqCst) {
                        let _ = file.flush().await;
                        return Err(P2pError::Cancelled);
                    }
                    let to_read = remaining.min(STREAM_CHUNK_SIZE as u64) as usize;
                    let maybe_n = recv
                        .read(&mut buf[..to_read])
                        .await
                        .map_err(|e| P2pError::Iroh(e.to_string()))?;
                    let Some(n) = maybe_n else {
                        return Err(P2pError::Iroh(format!(
                            "unexpected end of stream for {}",
                            entry.rel_path
                        )));
                    };
                    file.write_all(&buf[..n]).await?;
                    remaining -= n as u64;

                    let dl = downloaded_bytes.fetch_add(n as u64, Ordering::SeqCst) + n as u64;
                    if let Ok(mut guard) = current_file.lock() {
                        *guard = entry.rel_path.clone();
                    }
                    let now = Instant::now();
                    let should_and_speed = if let Ok(mut tracker) = speed_tracker.lock() {
                        let speed = tracker.record_and_speed(now, dl);
                        if tracker.should_emit(now, false) {
                            Some(speed)
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    if let Some(speed_bps) = should_and_speed {
                        on_progress(IrohDownloadProgress {
                            downloaded_bytes: dl,
                            total_bytes,
                            speed_bps,
                            completed_files: completed_files.load(Ordering::SeqCst),
                            total_files,
                            current_file: entry.rel_path.clone(),
                        });
                    }
                }

                file.flush().await?;
                completed_files.fetch_add(1, Ordering::SeqCst);
                Ok::<(), P2pError>(())
            });
        }

        let mut first_err: Option<P2pError> = None;
        while let Some(res) = join_set.join_next().await {
            match res {
                Ok(Ok(())) => {}
                Ok(Err(err)) => {
                    first_err = Some(err);
                    join_set.abort_all();
                    break;
                }
                Err(join_err) => {
                    first_err = Some(P2pError::Iroh(join_err.to_string()));
                    join_set.abort_all();
                    break;
                }
            }
        }

        if let Some(err) = first_err {
            conn.close(1u32.into(), b"aborted");
            return Err(err);
        }

        emit_progress(true, None);
        conn.close(0u32.into(), b"done");
        Ok(total_bytes)
    }

    pub async fn shutdown(&self) {
        let _ = self.inner.router.shutdown().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn resolve_safe_shared_file_rejects_traversal_and_symlink_escape() {
        let outer = TempDir::new().unwrap();
        let shared = outer.path().join("game");
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::write(outer.path().join("secret.txt"), b"top-secret").unwrap();
        std::fs::write(shared.join("ok.bin"), b"ok").unwrap();

        assert!(resolve_safe_shared_file(&shared, "ok.bin").is_ok());
        assert!(resolve_safe_shared_file(&shared, "../secret.txt").is_err());
        assert!(resolve_safe_shared_file(&shared, "/etc/passwd").is_err());

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(
                outer.path().join("secret.txt"),
                shared.join("escape_link.txt"),
            )
            .unwrap();
            assert!(resolve_safe_shared_file(&shared, "escape_link.txt").is_err());
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn wire_protocol_rejects_path_traversal_request() {
        let outer = TempDir::new().unwrap();
        let shared = outer.path().join("game");
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::write(outer.path().join("secret.txt"), b"top-secret").unwrap();
        std::fs::write(shared.join("ok.bin"), b"ok").unwrap();

        let provider = IrohNode::start_local(None).await.unwrap();
        provider
            .register_shared_game("test-game".to_string(), "1.0.0".to_string(), shared)
            .await;

        let client = IrohNode::start_local(None).await.unwrap();
        client.add_peer_addr(provider.endpoint_addr());

        let conn = client.connect_remote(&provider.share_code()).await.unwrap();
        let (mut send, mut recv) = conn.open_bi().await.unwrap();
        write_frame(
            &mut send,
            &IrohRequest::FetchFile {
                game_id: "test-game".to_string(),
                version: "1.0.0".to_string(),
                rel_path: "../secret.txt".to_string(),
                offset: 0,
            },
        )
        .await
        .unwrap();
        send.finish().unwrap();

        let resp: IrohResponse = read_frame(&mut recv, MAX_RESPONSE_HEADER_BYTES)
            .await
            .unwrap();
        assert!(matches!(resp, IrohResponse::Error { .. }));

        conn.close(0u32.into(), b"done");
        client.shutdown().await;
        provider.shutdown().await;
    }
}
