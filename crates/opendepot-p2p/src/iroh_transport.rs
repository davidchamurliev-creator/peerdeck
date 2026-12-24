use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::future::Future;
use std::io::{Cursor, Read, SeekFrom, Write};
use std::net::IpAddr;
use std::path::{Component, Path, PathBuf};
use std::pin::Pin;
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Utc;
use iroh::address_lookup::memory::MemoryLookup;
use iroh::endpoint::{
    Connection, ConnectionError, RecvStream, SendStream, WeakConnectionHandle, presets,
};
use iroh::protocol::{AcceptError, ProtocolHandler, Router};
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayMode, SecretKey, TransportAddr};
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

const MAX_RESPONSE_HEADER_BYTES: usize = 16 * 1024 * 1024;
const MAX_CATALOG_BUNDLE_BYTES: usize = 64 * 1024 * 1024;
const MAX_APP_RPC_PAYLOAD_BYTES: usize = 64 * 1024 * 1024;
const MAX_APP_RPC_FRAME_BYTES: usize = MAX_APP_RPC_PAYLOAD_BYTES * 2 + 64 * 1024;
const STREAM_CHUNK_SIZE: usize = 256 * 1024;
const HASH_READ_CHUNK_SIZE: usize = 64 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const SWARM_PROBE_TIMEOUT: Duration = Duration::from_secs(8);
const SWARM_EXTRA_PROBE_WINDOW: Duration = Duration::from_secs(4);
const SWARM_MAX_EXTRA_PROBES: usize = 3;
const SWARM_STREAM_STALL_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_SHARE_CODE_PEERS: usize = 16;
const MAX_FORMATTED_SHARE_CODE_PEERS: usize = 8;
const ONLINE_WAIT_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_CONCURRENT_FILE_STREAMS: usize = 6;
const MAX_CONCURRENT_INBOUND_STREAMS: usize = 64;
const PROGRESS_EMIT_INTERVAL: Duration = Duration::from_millis(250);
const SPEED_WINDOW_DURATION: Duration = Duration::from_secs(3);
const ZSTD_BUNDLE_LEVEL: i32 = 3;
const PACE_WAKE_STEP: Duration = Duration::from_millis(50);
const READ_CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(200);

pub type AppChannelHandler = Arc<
    dyn Fn(String, Vec<u8>) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + Send>>
        + Send
        + Sync,
>;

mod hex_bytes {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&hex::encode(bytes))
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Vec<u8>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let encoded = String::deserialize(deserializer)?;
        hex::decode(&encoded).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IrohFileEntry {
    pub rel_path: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IrohHashedFileEntry {
    pub rel_path: String,
    pub size: u64,
    pub blake3: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IrohDeltaSummary {
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub skipped_unchanged_files: usize,
    pub saved_bytes: u64,
    pub connection_kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ActiveUploadPeer {
    pub peer_node_id: String,
    pub game_id: String,
    pub bytes_sent: u64,
    pub speed_bps: u64,
    pub connection_kind: String,
    pub started_at_unix: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IrohDownloadProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub speed_bps: u64,
    pub completed_files: usize,
    pub total_files: usize,
    pub current_file: String,
    pub connection_kind: String,
    pub skipped_unchanged_files: usize,
    pub saved_delta_bytes: u64,
    #[serde(default)]
    pub active_peers: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParsedShareCode {
    pub node_id: String,
    pub dht_public_key: Option<String>,
    pub bootstrap_peers: Vec<String>,
    pub source_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SwarmDownloadSummary {
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub skipped_unchanged_files: usize,
    pub saved_bytes: u64,
    pub connection_kind: String,
    pub used_peers: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
enum IrohRequest {
    GetCatalogBundle,
    GetFileList {
        game_id: String,
        version: String,
    },
    GetFileHashes {
        game_id: String,
        version: String,
    },
    FetchFile {
        game_id: String,
        version: String,
        rel_path: String,
        offset: u64,
    },
    AppRpc {
        channel: String,
        #[serde(with = "hex_bytes")]
        payload: Vec<u8>,
    },
}

#[derive(Debug, Serialize, Deserialize)]
enum IrohResponse {
    CatalogBundle {
        zstd_bytes_len: u64,
    },
    FileList {
        files: Vec<IrohFileEntry>,
        total_bytes: u64,
    },
    FileHashes {
        files: Vec<IrohHashedFileEntry>,
        total_bytes: u64,
    },
    FileStream {
        total_size: u64,
        send_bytes: u64,
    },
    AppRpcReply {
        #[serde(with = "hex_bytes")]
        payload: Vec<u8>,
    },
    Error {
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SharedGameEntry {
    folder: PathBuf,
    generation: u64,
}

#[derive(Debug, Default)]
struct IrohShareRegistry {
    catalog_source_dir: Option<PathBuf>,
    replicated_sources: HashMap<String, PathBuf>,
    replicated_by_origin: HashMap<String, String>,
    next_generation: u64,
    shared_games: HashMap<(String, String), SharedGameEntry>,
    file_hashes_cache: HashMap<(String, String), (Vec<IrohHashedFileEntry>, u64)>,
}

impl IrohShareRegistry {
    fn register_game(&mut self, game_id: String, version: String, folder_path: PathBuf) -> u64 {
        let key = (game_id, version);
        self.next_generation = self.next_generation.wrapping_add(1);
        let generation = self.next_generation;
        self.file_hashes_cache.remove(&key);
        self.shared_games.insert(
            key,
            SharedGameEntry {
                folder: folder_path,
                generation,
            },
        );
        generation
    }

    fn unregister_game(&mut self, game_id: &str, version: &str) {
        let key = (game_id.to_string(), version.to_string());
        self.next_generation = self.next_generation.wrapping_add(1);
        self.shared_games.remove(&key);
        self.file_hashes_cache.remove(&key);
    }
}

struct BandwidthLimiter {
    limit_kbps: AtomicU64,
    generation: AtomicU64,
    next_slot: Mutex<Instant>,
}

impl BandwidthLimiter {
    fn new() -> Self {
        Self {
            limit_kbps: AtomicU64::new(0),
            generation: AtomicU64::new(0),
            next_slot: Mutex::new(Instant::now()),
        }
    }

    fn set_limit_kbps(&self, kbps: u64) {
        self.limit_kbps.store(kbps, Ordering::SeqCst);
        self.generation.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut slot) = self.next_slot.lock() {
            *slot = Instant::now();
        }
    }

    fn limit_kbps(&self) -> u64 {
        self.limit_kbps.load(Ordering::SeqCst)
    }

    fn chunk_size(&self) -> usize {
        let kbps = self.limit_kbps.load(Ordering::SeqCst);
        if kbps == 0 {
            STREAM_CHUNK_SIZE
        } else {
            let bytes_per_sec = kbps.saturating_mul(1024);
            (bytes_per_sec / 20).clamp(4096, STREAM_CHUNK_SIZE as u64) as usize
        }
    }

    async fn pace(&self, bytes: usize, cancelled: Option<&AtomicBool>) {
        if bytes == 0 {
            return;
        }
        if let Some(flag) = cancelled
            && flag.load(Ordering::SeqCst)
        {
            return;
        }
        let gen_start = self.generation.load(Ordering::SeqCst);
        let kbps = self.limit_kbps.load(Ordering::SeqCst);
        if kbps == 0 {
            return;
        }
        let bytes_per_sec = kbps.saturating_mul(1024).max(1);
        let chunk_duration =
            Duration::try_from_secs_f64(bytes as f64 / bytes_per_sec as f64)
                .unwrap_or(Duration::from_secs(60));
        let sleep_until = {
            let Ok(mut slot) = self.next_slot.lock() else {
                return;
            };
            let now = Instant::now();
            if *slot < now {
                *slot = now;
            }
            *slot += chunk_duration;
            *slot
        };
        let mut now = Instant::now();
        while sleep_until > now {
            if self.limit_kbps.load(Ordering::SeqCst) == 0
                || self.generation.load(Ordering::SeqCst) != gen_start
            {
                return;
            }
            if let Some(flag) = cancelled
                && flag.load(Ordering::SeqCst)
            {
                return;
            }
            let remaining = sleep_until.saturating_duration_since(now);
            tokio::time::sleep(remaining.min(PACE_WAKE_STEP)).await;
            now = Instant::now();
        }
    }
}

struct PeerConnectionEntry {
    weak: Option<WeakConnectionHandle>,
    last_kind: String,
}

struct ActiveUploadState {
    active_streams: usize,
    bytes_sent: u64,
    speed_tracker: SpeedTracker,
    connection_kind: String,
    started_at_unix: i64,
}

struct UploadSessionGuard {
    active_uploads: Arc<Mutex<HashMap<(String, String), ActiveUploadState>>>,
    key: (String, String),
}

impl UploadSessionGuard {
    fn enter(
        active_uploads: Arc<Mutex<HashMap<(String, String), ActiveUploadState>>>,
        peer_node_id: String,
        game_id: String,
        connection_kind: String,
    ) -> Self {
        let key = (peer_node_id, game_id);
        if let Ok(mut guard) = active_uploads.lock() {
            let now = Instant::now();
            guard
                .entry(key.clone())
                .and_modify(|state| {
                    state.active_streams += 1;
                    state.connection_kind = connection_kind.clone();
                })
                .or_insert_with(|| ActiveUploadState {
                    active_streams: 1,
                    bytes_sent: 0,
                    speed_tracker: SpeedTracker::new(now, 0),
                    connection_kind,
                    started_at_unix: Utc::now().timestamp(),
                });
        }
        Self {
            active_uploads,
            key,
        }
    }

    fn record_sent(&self, bytes: u64, connection_kind: String) {
        if let Ok(mut guard) = self.active_uploads.lock()
            && let Some(state) = guard.get_mut(&self.key)
        {
            state.bytes_sent = state.bytes_sent.saturating_add(bytes);
            state
                .speed_tracker
                .record_and_speed(Instant::now(), state.bytes_sent);
            state.connection_kind = connection_kind;
        }
    }
}

impl Drop for UploadSessionGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.active_uploads.lock()
            && let Some(state) = guard.get_mut(&self.key)
        {
            state.active_streams = state.active_streams.saturating_sub(1);
            if state.active_streams == 0 {
                guard.remove(&self.key);
            }
        }
    }
}

#[derive(Clone)]
struct OpenDepotProtocolHandler {
    registry: Arc<RwLock<IrohShareRegistry>>,
    upload_limiter: Arc<BandwidthLimiter>,
    active_uploads: Arc<Mutex<HashMap<(String, String), ActiveUploadState>>>,
    total_bytes_uploaded: Arc<AtomicU64>,
    peer_connections: Arc<Mutex<HashMap<String, PeerConnectionEntry>>>,
    channel_handlers: Arc<RwLock<HashMap<String, AppChannelHandler>>>,
}

impl fmt::Debug for OpenDepotProtocolHandler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenDepotProtocolHandler").finish()
    }
}

struct IrohNodeInner {
    endpoint: Endpoint,
    router: Router,
    memory_lookup: MemoryLookup,
    registry: Arc<RwLock<IrohShareRegistry>>,
    download_limiter: Arc<BandwidthLimiter>,
    upload_limiter: Arc<BandwidthLimiter>,
    active_uploads: Arc<Mutex<HashMap<(String, String), ActiveUploadState>>>,
    total_bytes_uploaded: Arc<AtomicU64>,
    peer_connections: Arc<Mutex<HashMap<String, PeerConnectionEntry>>>,
    channel_handlers: Arc<RwLock<HashMap<String, AppChannelHandler>>>,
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

    fn record_and_speed(&mut self, now: Instant, total_transferred: u64) -> u64 {
        self.samples.push_back((now, total_transferred));
        while self.samples.len() > 2 {
            if let Some((oldest_time, _)) = self.samples.front()
                && now.saturating_duration_since(*oldest_time) > SPEED_WINDOW_DURATION
            {
                self.samples.pop_front();
            } else {
                break;
            }
        }
        self.current_speed(now, total_transferred)
    }

    fn current_speed(&self, now: Instant, total_transferred: u64) -> u64 {
        if let Some((start_time, start_bytes)) = self.samples.front() {
            let elapsed = now.saturating_duration_since(*start_time).as_secs_f64();
            let delta = total_transferred.saturating_sub(*start_bytes);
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

struct DownloadTransferState<F> {
    conn: Connection,
    game_id: String,
    version: String,
    total_bytes: u64,
    total_files: usize,
    skipped_unchanged_files: usize,
    saved_delta_bytes: u64,
    cancelled: Arc<AtomicBool>,
    downloaded_bytes: Arc<AtomicU64>,
    network_downloaded_bytes: Arc<AtomicU64>,
    completed_files: Arc<AtomicUsize>,
    current_file: Arc<Mutex<String>>,
    speed_tracker: Arc<Mutex<SpeedTracker>>,
    download_limiter: Arc<BandwidthLimiter>,
    peer_connections: Arc<Mutex<HashMap<String, PeerConnectionEntry>>>,
    on_progress: Arc<F>,
}

fn is_lan_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return v4.is_loopback() || v4.is_private() || v4.is_link_local();
            }
            let seg0 = v6.segments()[0];
            v6.is_loopback() || (seg0 & 0xfe00) == 0xfc00 || (seg0 & 0xffc0) == 0xfe80
        }
    }
}

fn classify_transport_addr(addr: &TransportAddr) -> &'static str {
    match addr {
        TransportAddr::Ip(sock) => {
            if is_lan_ip(sock.ip()) {
                "lan_direct"
            } else {
                "internet_direct"
            }
        }
        TransportAddr::Relay(_) => "encrypted_relay",
        _ => "connecting",
    }
}

fn connection_kind_from_conn(conn: &Connection) -> String {
    let paths = conn.paths();
    if let Some(selected) = paths.iter().find(|p| p.is_selected()) {
        return classify_transport_addr(selected.remote_addr()).to_string();
    }
    let mut saw_internet = false;
    let mut saw_relay = false;
    for path in paths.iter() {
        match classify_transport_addr(path.remote_addr()) {
            "lan_direct" => return "lan_direct".to_string(),
            "internet_direct" => saw_internet = true,
            "encrypted_relay" => saw_relay = true,
            _ => {}
        }
    }
    if saw_internet {
        "internet_direct".to_string()
    } else if saw_relay {
        "encrypted_relay".to_string()
    } else {
        "connecting".to_string()
    }
}

fn record_peer_connection(
    peer_connections: &Mutex<HashMap<String, PeerConnectionEntry>>,
    conn: &Connection,
) -> String {
    let kind = connection_kind_from_conn(conn);
    let peer_id = conn.remote_id().to_string();
    if let Ok(mut guard) = peer_connections.lock() {
        guard.insert(
            peer_id,
            PeerConnectionEntry {
                weak: Some(conn.weak_handle()),
                last_kind: kind.clone(),
            },
        );
    }
    kind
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
        #[cfg(unix)]
        {
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .mode(0o600)
                .open(path)?;
            file.write_all(hex_str.as_bytes())?;
            file.flush()?;
            let perms = std::fs::Permissions::from_mode(0o600);
            std::fs::set_permissions(path, perms)?;
        }
        #[cfg(not(unix))]
        {
            std::fs::write(path, hex_str)?;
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

async fn read_exact_bounded(recv: &mut RecvStream, len: usize) -> Result<Vec<u8>, P2pError> {
    let mut payload = Vec::with_capacity(len.min(STREAM_CHUNK_SIZE));
    let mut remaining = len;
    let mut buf = vec![0u8; remaining.min(HASH_READ_CHUNK_SIZE)];
    while remaining > 0 {
        let to_read = remaining.min(buf.len());
        let maybe_n = recv
            .read(&mut buf[..to_read])
            .await
            .map_err(|e| P2pError::Iroh(e.to_string()))?;
        let Some(n) = maybe_n else {
            return Err(P2pError::Iroh(format!(
                "unexpected end of stream: expected {len} bytes, got {}",
                payload.len()
            )));
        };
        payload.extend_from_slice(&buf[..n]);
        remaining -= n;
    }
    Ok(payload)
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
    let payload = read_exact_bounded(recv, len).await?;
    let decoded = serde_json::from_slice(&payload)?;
    Ok(decoded)
}

fn percent_encode_query_value(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        let is_unreserved = byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'_' | b'.' | b'~');
        if is_unreserved {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn percent_decode_query_value(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2]))
        {
            decoded.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        decoded.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(decoded).unwrap_or_else(|_| input.to_string())
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub fn encode_catalog_bundle_dir_zstd(source_dir: &Path) -> Result<Vec<u8>, P2pError> {
    let bundle = HybridCatalogSync::fetch_from_local_bundle_dir(source_dir, "iroh_quic")?;
    let json = serde_json::to_vec(&bundle)?;
    if json.len() > MAX_CATALOG_BUNDLE_BYTES {
        return Err(P2pError::CatalogTooLarge(MAX_CATALOG_BUNDLE_BYTES));
    }
    let compressed = zstd::encode_all(Cursor::new(json), ZSTD_BUNDLE_LEVEL)?;
    if compressed.len() > MAX_CATALOG_BUNDLE_BYTES {
        return Err(P2pError::CatalogTooLarge(MAX_CATALOG_BUNDLE_BYTES));
    }
    Ok(compressed)
}

pub fn decode_catalog_bundle_zstd(
    zstd_bytes: &[u8],
    transport_label: &str,
) -> Result<FetchedSourceBundle, P2pError> {
    if zstd_bytes.len() > MAX_CATALOG_BUNDLE_BYTES {
        return Err(P2pError::CatalogTooLarge(MAX_CATALOG_BUNDLE_BYTES));
    }
    let decoder = zstd::stream::Decoder::new(Cursor::new(zstd_bytes))?;
    let mut limited = decoder.take((MAX_CATALOG_BUNDLE_BYTES + 1) as u64);
    let mut raw = Vec::new();
    limited.read_to_end(&mut raw)?;
    if raw.len() > MAX_CATALOG_BUNDLE_BYTES {
        return Err(P2pError::CatalogTooLarge(MAX_CATALOG_BUNDLE_BYTES));
    }
    let mut bundle: FetchedSourceBundle = serde_json::from_slice(&raw)?;
    for entry in &bundle.catalog.payload.entries {
        validate_safe_relative_path(&entry.manifest_path)?;
    }
    for (manifest_path, _) in &bundle.manifests {
        validate_safe_relative_path(manifest_path)?;
    }
    bundle.transport_used = transport_label.to_string();
    Ok(bundle)
}

fn validate_safe_file_rel_path(rel_path: &str) -> Result<(), P2pError> {
    validate_safe_relative_path(rel_path)?;
    let mut saw_normal = false;
    for comp in Path::new(rel_path).components() {
        match comp {
            Component::Normal(_) => saw_normal = true,
            _ => {
                return Err(P2pError::InvalidPath(format!(
                    "invalid file relative path: {rel_path}"
                )));
            }
        }
    }
    if !saw_normal {
        return Err(P2pError::InvalidPath(format!(
            "invalid file relative path: {rel_path}"
        )));
    }
    Ok(())
}

fn hash_file_blake3(path: &Path) -> Result<(String, u64), P2pError> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; HASH_READ_CHUNK_SIZE];
    let mut hashed_bytes = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        hashed_bytes = hashed_bytes.saturating_add(n as u64);
    }
    Ok((hasher.finalize().to_hex().to_string(), hashed_bytes))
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
                validate_safe_file_rel_path(&rel_path)?;
                let size = entry.metadata()?.len();
                total_bytes = total_bytes.saturating_add(size);
                files.push(IrohFileEntry { rel_path, size });
            }
        }
    }

    files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    Ok((files, total_bytes))
}

fn collect_shared_file_hashes(
    root_dir: &Path,
) -> Result<(Vec<IrohHashedFileEntry>, u64), P2pError> {
    let canonical_root = std::fs::canonicalize(root_dir)?;
    let (entries, _) = collect_shared_files(&canonical_root)?;
    let mut hashed = Vec::with_capacity(entries.len());
    let mut total_bytes = 0u64;
    for entry in entries {
        let full_path = resolve_safe_shared_file(&canonical_root, &entry.rel_path)?;
        let (blake3, size) = hash_file_blake3(&full_path)?;
        total_bytes = total_bytes.saturating_add(size);
        hashed.push(IrohHashedFileEntry {
            rel_path: entry.rel_path,
            size,
            blake3,
        });
    }
    Ok((hashed, total_bytes))
}

fn resolve_safe_shared_file(root_dir: &Path, rel_path: &str) -> Result<PathBuf, P2pError> {
    validate_safe_file_rel_path(rel_path)?;
    let canonical_root = std::fs::canonicalize(root_dir)?;
    let mut current = canonical_root.clone();
    for comp in Path::new(rel_path).components() {
        let Component::Normal(segment) = comp else {
            return Err(P2pError::InvalidPath(format!(
                "invalid file relative path: {rel_path}"
            )));
        };
        current.push(segment);
        let meta = std::fs::symlink_metadata(&current)?;
        if meta.file_type().is_symlink() {
            return Err(P2pError::InvalidPath(format!(
                "symlink is not allowed in shared path: {rel_path}"
            )));
        }
    }
    let canonical_file = std::fs::canonicalize(&current)?;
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

fn resolve_safe_dest_path(canonical_dest: &Path, rel_path: &str) -> Result<PathBuf, P2pError> {
    validate_safe_file_rel_path(rel_path)?;
    let segments: Vec<&std::ffi::OsStr> = Path::new(rel_path)
        .components()
        .map(|c| match c {
            Component::Normal(seg) => Ok(seg),
            _ => Err(P2pError::InvalidPath(format!(
                "invalid file relative path: {rel_path}"
            ))),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let (file_name, parent_dirs) = segments
        .split_last()
        .ok_or_else(|| P2pError::InvalidPath(format!("empty destination path: {rel_path}")))?;

    let mut current = canonical_dest.to_path_buf();
    for dir_seg in parent_dirs {
        current.push(dir_seg);
        match std::fs::symlink_metadata(&current) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(P2pError::InvalidPath(format!(
                        "destination parent is a symlink: {rel_path}"
                    )));
                }
                if !meta.is_dir() {
                    return Err(P2pError::InvalidPath(format!(
                        "destination parent is not a directory: {rel_path}"
                    )));
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                std::fs::create_dir(&current)?;
            }
            Err(err) => return Err(P2pError::Io(err)),
        }
        let canonical_dir = std::fs::canonicalize(&current)?;
        if !canonical_dir.starts_with(canonical_dest) {
            return Err(P2pError::InvalidPath(format!(
                "destination parent escapes target directory: {rel_path}"
            )));
        }
    }

    current.push(file_name);
    match std::fs::symlink_metadata(&current) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(P2pError::InvalidPath(format!(
                    "destination target is a symlink: {rel_path}"
                )));
            }
            if meta.is_dir() {
                return Err(P2pError::InvalidPath(format!(
                    "destination target is a directory: {rel_path}"
                )));
            }
            let canonical_target = std::fs::canonicalize(&current)?;
            if !canonical_target.starts_with(canonical_dest) {
                return Err(P2pError::InvalidPath(format!(
                    "destination target escapes target directory: {rel_path}"
                )));
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(P2pError::Io(err)),
    }

    Ok(current)
}

async fn send_error_and_finish(send: &mut SendStream, message: String) {
    let _ = write_frame(send, &IrohResponse::Error { message }).await;
    let _ = send.finish();
}

async fn handle_bi_stream(
    handler: OpenDepotProtocolHandler,
    conn: Connection,
    mut send: SendStream,
    mut recv: RecvStream,
) {
    let request: IrohRequest = match read_frame(&mut recv, MAX_APP_RPC_FRAME_BYTES).await {
        Ok(req) => req,
        Err(err) => {
            send_error_and_finish(&mut send, err.to_string()).await;
            return;
        }
    };

    match request {
        IrohRequest::GetCatalogBundle => {
            let source_dir = {
                let guard = handler.registry.read().await;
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

            let compressed_res = tokio::task::spawn_blocking(move || {
                encode_catalog_bundle_dir_zstd(&source_dir)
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
                let guard = handler.registry.read().await;
                guard
                    .shared_games
                    .get(&(game_id, version))
                    .map(|entry| entry.folder.clone())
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
        IrohRequest::GetFileHashes { game_id, version } => {
            let key = (game_id, version);
            let cached = {
                let guard = handler.registry.read().await;
                guard.file_hashes_cache.get(&key).cloned()
            };
            if let Some((files, total_bytes)) = cached {
                let _ = write_frame(
                    &mut send,
                    &IrohResponse::FileHashes { files, total_bytes },
                )
                .await;
                let _ = send.finish();
                return;
            }

            let shared_entry = {
                let guard = handler.registry.read().await;
                guard.shared_games.get(&key).cloned()
            };
            let Some(shared_entry) = shared_entry else {
                send_error_and_finish(&mut send, "shared game not found".to_string()).await;
                return;
            };

            let folder_for_hash = shared_entry.folder.clone();
            let hash_res =
                tokio::task::spawn_blocking(move || collect_shared_file_hashes(&folder_for_hash))
                    .await;
            match hash_res {
                Ok(Ok((files, total_bytes))) => {
                    {
                        let mut guard = handler.registry.write().await;
                        if guard.shared_games.get(&key) == Some(&shared_entry) {
                            guard
                                .file_hashes_cache
                                .insert(key, (files.clone(), total_bytes));
                        }
                    }
                    let _ = write_frame(
                        &mut send,
                        &IrohResponse::FileHashes { files, total_bytes },
                    )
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
            if let Err(err) = validate_safe_file_rel_path(&rel_path) {
                send_error_and_finish(&mut send, err.to_string()).await;
                return;
            }
            let folder = {
                let guard = handler.registry.read().await;
                guard
                    .shared_games
                    .get(&(game_id.clone(), version))
                    .map(|entry| entry.folder.clone())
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
                Ok(meta) => {
                    if !meta.is_file() {
                        send_error_and_finish(
                            &mut send,
                            format!("target is not a regular file: {rel_path}"),
                        )
                        .await;
                        return;
                    }
                    meta.len()
                }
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

            let peer_node_id = conn.remote_id().to_string();
            let initial_kind = record_peer_connection(&handler.peer_connections, &conn);
            let upload_guard = UploadSessionGuard::enter(
                handler.active_uploads.clone(),
                peer_node_id,
                game_id,
                initial_kind,
            );

            let mut remaining = send_bytes;
            let mut buf = vec![0u8; STREAM_CHUNK_SIZE];
            while remaining > 0 {
                let chunk_limit = handler.upload_limiter.chunk_size() as u64;
                let to_read = remaining.min(chunk_limit) as usize;
                match file.read(&mut buf[..to_read]).await {
                    Ok(0) => {
                        return;
                    }
                    Ok(n) => {
                        if send.write_all(&buf[..n]).await.is_err() {
                            return;
                        }
                        remaining -= n as u64;
                        handler
                            .total_bytes_uploaded
                            .fetch_add(n as u64, Ordering::Relaxed);
                        let kind = record_peer_connection(&handler.peer_connections, &conn);
                        upload_guard.record_sent(n as u64, kind);
                        tokio::select! {
                            _ = handler.upload_limiter.pace(n, None) => {}
                            _ = conn.closed() => {
                                return;
                            }
                        }
                    }
                    Err(err) => {
                        warn!(error = %err, "error reading shared file during stream");
                        return;
                    }
                }
            }
            let _ = send.finish();
        }
        IrohRequest::AppRpc { channel, payload } => {
            if payload.len() > MAX_APP_RPC_PAYLOAD_BYTES {
                send_error_and_finish(
                    &mut send,
                    format!(
                        "app rpc payload exceeds maximum size of {MAX_APP_RPC_PAYLOAD_BYTES} bytes"
                    ),
                )
                .await;
                return;
            }
            let app_handler = {
                let guard = handler.channel_handlers.read().await;
                guard.get(&channel).cloned()
            };
            let Some(app_handler) = app_handler else {
                send_error_and_finish(&mut send, format!("unknown app channel: {channel}")).await;
                return;
            };
            let peer_node_id = conn.remote_id().to_string();
            match (app_handler)(peer_node_id, payload).await {
                Ok(reply_payload) => {
                    if reply_payload.len() > MAX_APP_RPC_PAYLOAD_BYTES {
                        send_error_and_finish(
                            &mut send,
                            format!(
                                "app rpc reply exceeds maximum size of {MAX_APP_RPC_PAYLOAD_BYTES} bytes"
                            ),
                        )
                        .await;
                        return;
                    }
                    let _ = write_frame(
                        &mut send,
                        &IrohResponse::AppRpcReply {
                            payload: reply_payload,
                        },
                    )
                    .await;
                    let _ = send.finish();
                }
                Err(message) => {
                    send_error_and_finish(&mut send, message).await;
                }
            }
        }
    }
}

impl ProtocolHandler for OpenDepotProtocolHandler {
    async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
        record_peer_connection(&self.peer_connections, &connection);
        let stream_semaphore = Arc::new(Semaphore::new(MAX_CONCURRENT_INBOUND_STREAMS));
        let mut tasks = JoinSet::new();
        loop {
            while tasks.try_join_next().is_some() {}
            let Ok(permit) = stream_semaphore.clone().acquire_owned().await else {
                break;
            };
            match connection.accept_bi().await {
                Ok((send, recv)) => {
                    let handler = self.clone();
                    let conn = connection.clone();
                    tasks.spawn(async move {
                        let _permit = permit;
                        handle_bi_stream(handler, conn, send, recv).await;
                    });
                }
                Err(ConnectionError::ApplicationClosed(_)) | Err(ConnectionError::LocallyClosed) => {
                    drop(permit);
                    break;
                }
                Err(err) => {
                    drop(permit);
                    debug!(error = %err, "iroh connection accept_bi ended");
                    break;
                }
            }
        }
        while tasks.join_next().await.is_some() {}
        Ok(())
    }
}

async fn download_single_file<F>(
    state: Arc<DownloadTransferState<F>>,
    entry: IrohFileEntry,
    target_path: PathBuf,
    offset: u64,
) -> Result<(), P2pError>
where
    F: Fn(IrohDownloadProgress) + Send + Sync + 'static,
{
    if state.cancelled.load(Ordering::SeqCst) {
        return Err(P2pError::Cancelled);
    }

    let (mut send, mut recv) = state
        .conn
        .open_bi()
        .await
        .map_err(|e| P2pError::Iroh(e.to_string()))?;

    write_frame(
        &mut send,
        &IrohRequest::FetchFile {
            game_id: state.game_id.clone(),
            version: state.version.clone(),
            rel_path: entry.rel_path.clone(),
            offset,
        },
    )
    .await?;
    send.finish().map_err(|e| P2pError::Iroh(e.to_string()))?;

    let response: IrohResponse = read_frame(&mut recv, MAX_RESPONSE_HEADER_BYTES).await?;
    let send_bytes = match response {
        IrohResponse::FileStream {
            total_size,
            send_bytes,
        } => {
            if total_size != entry.size || offset.checked_add(send_bytes) != Some(entry.size) {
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
        if state.cancelled.load(Ordering::SeqCst) {
            let _ = file.flush().await;
            return Err(P2pError::Cancelled);
        }
        let chunk_limit = state.download_limiter.chunk_size() as u64;
        let to_read = remaining.min(chunk_limit) as usize;
        let maybe_n = match tokio::time::timeout(
            READ_CANCEL_POLL_INTERVAL,
            recv.read(&mut buf[..to_read]),
        )
        .await
        {
            Ok(read_res) => read_res.map_err(|e| P2pError::Iroh(e.to_string()))?,
            Err(_) => continue,
        };
        let Some(n) = maybe_n else {
            return Err(P2pError::Iroh(format!(
                "unexpected end of stream for {}",
                entry.rel_path
            )));
        };
        file.write_all(&buf[..n]).await?;
        remaining -= n as u64;

        let dl = state
            .downloaded_bytes
            .fetch_add(n as u64, Ordering::SeqCst)
            + n as u64;
        state
            .network_downloaded_bytes
            .fetch_add(n as u64, Ordering::SeqCst);
        if let Ok(mut guard) = state.current_file.lock() {
            *guard = entry.rel_path.clone();
        }
        let now = Instant::now();
        let should_and_speed = if let Ok(mut tracker) = state.speed_tracker.lock() {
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
            let connection_kind = record_peer_connection(&state.peer_connections, &state.conn);
            (state.on_progress)(IrohDownloadProgress {
                downloaded_bytes: dl,
                total_bytes: state.total_bytes,
                speed_bps,
                completed_files: state.completed_files.load(Ordering::SeqCst),
                total_files: state.total_files,
                current_file: entry.rel_path.clone(),
                connection_kind,
                skipped_unchanged_files: state.skipped_unchanged_files,
                saved_delta_bytes: state.saved_delta_bytes,
                active_peers: 1,
            });
        }
        state
            .download_limiter
            .pace(n, Some(state.cancelled.as_ref()))
            .await;
    }

    file.flush().await?;
    state.completed_files.fetch_add(1, Ordering::SeqCst);
    Ok(())
}

fn validate_plain_file_list(
    files: &mut [IrohFileEntry],
    total_bytes: u64,
) -> Result<(), P2pError> {
    let mut seen_paths = HashSet::with_capacity(files.len());
    let mut computed_total = 0u64;
    for entry in files.iter() {
        validate_safe_file_rel_path(&entry.rel_path)?;
        if !seen_paths.insert(entry.rel_path.as_str()) {
            return Err(P2pError::InvalidPath(format!(
                "duplicate file path in file list: {}",
                entry.rel_path
            )));
        }
        computed_total = computed_total.saturating_add(entry.size);
    }
    if computed_total != total_bytes {
        return Err(P2pError::Iroh(format!(
            "file list total size mismatch: header {total_bytes}, sum {computed_total}"
        )));
    }
    files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    Ok(())
}

fn validate_hashed_file_list(
    files: &mut [IrohHashedFileEntry],
    total_bytes: u64,
) -> Result<(), P2pError> {
    let mut seen_paths = HashSet::with_capacity(files.len());
    let mut computed_total = 0u64;
    for entry in files.iter() {
        validate_safe_file_rel_path(&entry.rel_path)?;
        if !seen_paths.insert(entry.rel_path.as_str()) {
            return Err(P2pError::InvalidPath(format!(
                "duplicate file path in file hashes: {}",
                entry.rel_path
            )));
        }
        computed_total = computed_total.saturating_add(entry.size);
    }
    if computed_total != total_bytes {
        return Err(P2pError::Iroh(format!(
            "file hashes total size mismatch: header {total_bytes}, sum {computed_total}"
        )));
    }
    files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ProbedManifest {
    Plain {
        files: Vec<IrohFileEntry>,
        total_bytes: u64,
    },
    Hashed {
        files: Vec<IrohHashedFileEntry>,
        total_bytes: u64,
    },
}

fn connection_kind_rank(kind: &str) -> u8 {
    match kind {
        "lan_direct" => 3,
        "internet_direct" => 2,
        "encrypted_relay" => 1,
        _ => 0,
    }
}

struct SwarmPeerHandle {
    peer_id: String,
    conn: Connection,
    healthy: bool,
    used: bool,
}

struct SwarmPool {
    peers: Vec<SwarmPeerHandle>,
    next_peer_idx: usize,
}

impl SwarmPool {
    fn new(peers: Vec<(String, Connection)>) -> Self {
        let handles = peers
            .into_iter()
            .map(|(peer_id, conn)| SwarmPeerHandle {
                peer_id,
                conn,
                healthy: true,
                used: false,
            })
            .collect();
        Self {
            peers: handles,
            next_peer_idx: 0,
        }
    }

    fn pick_next_peer(&mut self) -> Option<(usize, Connection)> {
        let len = self.peers.len();
        if len == 0 {
            return None;
        }
        for offset in 0..len {
            let idx = (self.next_peer_idx + offset) % len;
            if self.peers[idx].healthy {
                self.next_peer_idx = (idx + 1) % len;
                return Some((idx, self.peers[idx].conn.clone()));
            }
        }
        None
    }

    fn mark_unhealthy(&mut self, idx: usize) {
        if let Some(peer) = self.peers.get_mut(idx)
            && peer.healthy
        {
            peer.healthy = false;
            peer.conn.close(1u32.into(), b"unhealthy");
        }
    }

    fn mark_used(&mut self, idx: usize) {
        if let Some(peer) = self.peers.get_mut(idx) {
            peer.used = true;
        }
    }

    fn active_peer_count(&self) -> usize {
        self.peers.iter().filter(|p| p.healthy).count()
    }

    fn used_peer_ids(&self) -> Vec<String> {
        self.peers
            .iter()
            .filter(|p| p.used)
            .map(|p| p.peer_id.clone())
            .collect()
    }

    fn best_connection_kind(
        &self,
        peer_connections: &Mutex<HashMap<String, PeerConnectionEntry>>,
    ) -> String {
        let mut best = "connecting".to_string();
        let mut best_rank = 0u8;
        for peer in &self.peers {
            if !peer.used && !peer.healthy {
                continue;
            }
            let kind = record_peer_connection(peer_connections, &peer.conn);
            let rank = connection_kind_rank(&kind);
            if rank > best_rank {
                best_rank = rank;
                best = kind;
            }
        }
        best
    }

    fn close_all(&self, code: u32, reason: &[u8]) {
        for peer in &self.peers {
            peer.conn.close(code.into(), reason);
        }
    }
}

struct SwarmTransferState<F> {
    pool: Arc<Mutex<SwarmPool>>,
    queue: Arc<Mutex<VecDeque<(IrohFileEntry, PathBuf, u64)>>>,
    game_id: String,
    version: String,
    total_bytes: u64,
    total_files: usize,
    skipped_unchanged_files: usize,
    saved_delta_bytes: u64,
    cancelled: Arc<AtomicBool>,
    downloaded_bytes: Arc<AtomicU64>,
    network_downloaded_bytes: Arc<AtomicU64>,
    completed_files: Arc<AtomicUsize>,
    current_file: Arc<Mutex<String>>,
    speed_tracker: Arc<Mutex<SpeedTracker>>,
    download_limiter: Arc<BandwidthLimiter>,
    peer_connections: Arc<Mutex<HashMap<String, PeerConnectionEntry>>>,
    on_progress: Arc<F>,
}

impl<F> SwarmTransferState<F>
where
    F: Fn(IrohDownloadProgress) + Send + Sync + 'static,
{
    fn active_peers(&self) -> usize {
        self.pool
            .lock()
            .map(|pool| pool.active_peer_count())
            .unwrap_or(0)
    }

    fn emit_snapshot(&self, force: bool, conn_hint: Option<&Connection>) {
        let now = Instant::now();
        let dl = self.downloaded_bytes.load(Ordering::SeqCst);
        let should_and_speed = if let Ok(mut tracker) = self.speed_tracker.lock() {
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
            let current = self
                .current_file
                .lock()
                .map(|g| g.clone())
                .unwrap_or_default();
            let connection_kind = match conn_hint {
                Some(conn) => record_peer_connection(&self.peer_connections, conn),
                None => self
                    .pool
                    .lock()
                    .map(|pool| pool.best_connection_kind(&self.peer_connections))
                    .unwrap_or_else(|_| "connecting".to_string()),
            };
            let active_peers = self.active_peers();
            (self.on_progress)(IrohDownloadProgress {
                downloaded_bytes: dl,
                total_bytes: self.total_bytes,
                speed_bps,
                completed_files: self.completed_files.load(Ordering::SeqCst),
                total_files: self.total_files,
                current_file: current,
                connection_kind,
                skipped_unchanged_files: self.skipped_unchanged_files,
                saved_delta_bytes: self.saved_delta_bytes,
                active_peers,
            });
        }
    }
}

async fn download_file_attempt_from_peer<F>(
    state: &SwarmTransferState<F>,
    conn: &Connection,
    entry: &IrohFileEntry,
    target_path: &Path,
    offset: u64,
) -> Result<u64, (P2pError, u64)>
where
    F: Fn(IrohDownloadProgress) + Send + Sync + 'static,
{
    if state.cancelled.load(Ordering::SeqCst) {
        return Err((P2pError::Cancelled, 0));
    }

    let (mut send, mut recv) = match tokio::time::timeout(SWARM_PROBE_TIMEOUT, conn.open_bi()).await
    {
        Ok(Ok(pair)) => pair,
        Ok(Err(e)) => return Err((P2pError::Iroh(e.to_string()), 0)),
        Err(_) => {
            return Err((
                P2pError::Iroh(format!("timed out opening stream for {}", entry.rel_path)),
                0,
            ));
        }
    };

    let send_header_res = tokio::time::timeout(SWARM_PROBE_TIMEOUT, async {
        write_frame(
            &mut send,
            &IrohRequest::FetchFile {
                game_id: state.game_id.clone(),
                version: state.version.clone(),
                rel_path: entry.rel_path.clone(),
                offset,
            },
        )
        .await?;
        send.finish().map_err(|e| P2pError::Iroh(e.to_string()))?;
        read_frame::<IrohResponse>(&mut recv, MAX_RESPONSE_HEADER_BYTES).await
    })
    .await;

    let response = match send_header_res {
        Ok(Ok(resp)) => resp,
        Ok(Err(err)) => return Err((err, 0)),
        Err(_) => {
            return Err((
                P2pError::Iroh(format!("timed out waiting for header on {}", entry.rel_path)),
                0,
            ));
        }
    };

    let send_bytes = match response {
        IrohResponse::FileStream {
            total_size,
            send_bytes,
        } => {
            if total_size != entry.size || offset.checked_add(send_bytes) != Some(entry.size) {
                return Err((
                    P2pError::Iroh(format!(
                        "file size mismatch for {}: expected {}, got {} (send_bytes {})",
                        entry.rel_path, entry.size, total_size, send_bytes
                    )),
                    0,
                ));
            }
            send_bytes
        }
        IrohResponse::Error { message } => return Err((P2pError::Iroh(message), 0)),
        _ => {
            return Err((
                P2pError::Iroh("unexpected response for file stream request".to_string()),
                0,
            ));
        }
    };

    let mut file = if offset > 0 {
        let mut f = OpenOptions::new()
            .write(true)
            .open(target_path)
            .await
            .map_err(|e| (P2pError::Io(e), 0))?;
        f.seek(SeekFrom::Start(offset))
            .await
            .map_err(|e| (P2pError::Io(e), 0))?;
        f
    } else {
        OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(target_path)
            .await
            .map_err(|e| (P2pError::Io(e), 0))?
    };

    let mut written = 0u64;
    let mut remaining = send_bytes;
    let mut buf = vec![0u8; STREAM_CHUNK_SIZE];
    let mut stall_since = Instant::now();

    while remaining > 0 {
        if state.cancelled.load(Ordering::SeqCst) {
            let _ = file.flush().await;
            return Err((P2pError::Cancelled, written));
        }
        let chunk_limit = state.download_limiter.chunk_size() as u64;
        let to_read = remaining.min(chunk_limit) as usize;
        let maybe_n = match tokio::time::timeout(
            READ_CANCEL_POLL_INTERVAL,
            recv.read(&mut buf[..to_read]),
        )
        .await
        {
            Ok(Ok(n)) => n,
            Ok(Err(e)) => {
                let _ = file.flush().await;
                return Err((P2pError::Iroh(e.to_string()), written));
            }
            Err(_) => {
                if stall_since.elapsed() >= SWARM_STREAM_STALL_TIMEOUT {
                    let _ = file.flush().await;
                    return Err((
                        P2pError::Iroh(format!("peer stream stalled for {}", entry.rel_path)),
                        written,
                    ));
                }
                continue;
            }
        };
        let Some(n) = maybe_n else {
            let _ = file.flush().await;
            return Err((
                P2pError::Iroh(format!("unexpected end of stream for {}", entry.rel_path)),
                written,
            ));
        };
        if let Err(err) = file.write_all(&buf[..n]).await {
            let _ = file.flush().await;
            return Err((P2pError::Io(err), written));
        }
        written = written.saturating_add(n as u64);
        remaining -= n as u64;

        state
            .downloaded_bytes
            .fetch_add(n as u64, Ordering::SeqCst);
        state
            .network_downloaded_bytes
            .fetch_add(n as u64, Ordering::SeqCst);
        if let Ok(mut guard) = state.current_file.lock() {
            *guard = entry.rel_path.clone();
        }
        state.emit_snapshot(false, Some(conn));
        state
            .download_limiter
            .pace(n, Some(state.cancelled.as_ref()))
            .await;
        stall_since = Instant::now();
    }

    file.flush().await.map_err(|e| (P2pError::Io(e), written))?;
    state.completed_files.fetch_add(1, Ordering::SeqCst);
    Ok(written)
}

async fn run_swarm_worker<F>(state: Arc<SwarmTransferState<F>>) -> Result<(), P2pError>
where
    F: Fn(IrohDownloadProgress) + Send + Sync + 'static,
{
    loop {
        if state.cancelled.load(Ordering::SeqCst) {
            return Err(P2pError::Cancelled);
        }

        let item = {
            let Ok(mut queue) = state.queue.lock() else {
                return Err(P2pError::Iroh("swarm queue lock poisoned".to_string()));
            };
            queue.pop_front()
        };

        let Some((entry, target_path, offset)) = item else {
            return Ok(());
        };

        let picked = {
            let Ok(mut pool) = state.pool.lock() else {
                return Err(P2pError::Iroh("swarm pool lock poisoned".to_string()));
            };
            pool.pick_next_peer()
        };

        let Some((peer_idx, conn)) = picked else {
            return Err(P2pError::Iroh(
                "all healthy swarm peers disconnected during download".to_string(),
            ));
        };

        match download_file_attempt_from_peer(&state, &conn, &entry, &target_path, offset).await {
            Ok(_) => {
                if let Ok(mut pool) = state.pool.lock() {
                    pool.mark_used(peer_idx);
                }
            }
            Err((P2pError::Iroh(err_msg), written)) => {
                let remaining_peers = {
                    let Ok(mut pool) = state.pool.lock() else {
                        return Err(P2pError::Iroh("swarm pool lock poisoned".to_string()));
                    };
                    if written > 0 {
                        pool.mark_used(peer_idx);
                    }
                    pool.mark_unhealthy(peer_idx);
                    pool.active_peer_count()
                };
                if remaining_peers == 0 {
                    return Err(P2pError::Iroh(err_msg));
                }
                let next_offset = offset.saturating_add(written);
                if let Ok(mut queue) = state.queue.lock() {
                    queue.push_front((entry, target_path, next_offset));
                }
                state.emit_snapshot(false, None);
            }
            Err((other_err, _)) => {
                return Err(other_err);
            }
        }
    }
}

impl IrohNode {
    fn build_from_endpoint(endpoint: Endpoint, memory_lookup: MemoryLookup) -> Self {
        let registry = Arc::new(RwLock::new(IrohShareRegistry::default()));
        let download_limiter = Arc::new(BandwidthLimiter::new());
        let upload_limiter = Arc::new(BandwidthLimiter::new());
        let active_uploads = Arc::new(Mutex::new(HashMap::new()));
        let total_bytes_uploaded = Arc::new(AtomicU64::new(0));
        let peer_connections = Arc::new(Mutex::new(HashMap::new()));
        let channel_handlers = Arc::new(RwLock::new(HashMap::new()));

        let handler = OpenDepotProtocolHandler {
            registry: registry.clone(),
            upload_limiter: upload_limiter.clone(),
            active_uploads: active_uploads.clone(),
            total_bytes_uploaded: total_bytes_uploaded.clone(),
            peer_connections: peer_connections.clone(),
            channel_handlers: channel_handlers.clone(),
        };
        let router = Router::builder(endpoint.clone())
            .accept(OPENDEPOT_IROH_ALPN, handler)
            .spawn();

        Self {
            inner: Arc::new(IrohNodeInner {
                endpoint,
                router,
                memory_lookup,
                registry,
                download_limiter,
                upload_limiter,
                active_uploads,
                total_bytes_uploaded,
                peer_connections,
                channel_handlers,
            }),
        }
    }

    pub async fn start(secret_key_path: Option<&Path>) -> Result<Self, P2pError> {
        let key_path = secret_key_path.map(Path::to_path_buf);
        let secret_key =
            tokio::task::spawn_blocking(move || load_or_create_secret_key(key_path.as_deref()))
                .await
                .map_err(|e| P2pError::Iroh(e.to_string()))??;
        let memory_lookup = MemoryLookup::new();
        let endpoint = Endpoint::builder(presets::N0)
            .secret_key(secret_key)
            .address_lookup(memory_lookup.clone())
            .bind()
            .await
            .map_err(|e| P2pError::Iroh(e.to_string()))?;

        let node = Self::build_from_endpoint(endpoint.clone(), memory_lookup);
        let _ = tokio::time::timeout(ONLINE_WAIT_TIMEOUT, endpoint.online()).await;
        Ok(node)
    }

    pub async fn start_local(secret_key_path: Option<&Path>) -> Result<Self, P2pError> {
        let key_path = secret_key_path.map(Path::to_path_buf);
        let secret_key =
            tokio::task::spawn_blocking(move || load_or_create_secret_key(key_path.as_deref()))
                .await
                .map_err(|e| P2pError::Iroh(e.to_string()))??;
        let memory_lookup = MemoryLookup::new();
        let endpoint = Endpoint::builder(presets::Minimal)
            .relay_mode(RelayMode::Disabled)
            .secret_key(secret_key)
            .address_lookup(memory_lookup.clone())
            .bind()
            .await
            .map_err(|e| P2pError::Iroh(e.to_string()))?;

        Ok(Self::build_from_endpoint(endpoint, memory_lookup))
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

    pub fn total_bytes_uploaded(&self) -> u64 {
        self.inner.total_bytes_uploaded.load(Ordering::Relaxed)
    }

    pub fn diagnostics_summary(&self) -> (Option<String>, String) {
        let addr = self.inner.endpoint.addr();
        let mut relay_url: Option<String> = None;
        let mut has_public_ip = false;
        let mut has_lan_ip = false;

        for transport in &addr.addrs {
            match transport {
                TransportAddr::Relay(url) => {
                    if relay_url.is_none() {
                        relay_url = Some(url.to_string());
                    }
                }
                TransportAddr::Ip(sock) => {
                    if is_lan_ip(sock.ip()) {
                        has_lan_ip = true;
                    } else {
                        has_public_ip = true;
                    }
                }
                _ => {}
            }
        }

        let nat_mode = if has_public_ip {
            "direct".to_string()
        } else if has_lan_ip && relay_url.is_some() {
            "nat_relay".to_string()
        } else if relay_url.is_some() {
            "relay_only".to_string()
        } else if has_lan_ip {
            "lan_only".to_string()
        } else {
            "offline".to_string()
        };

        (relay_url, nat_mode)
    }

    pub fn add_peer_addr(&self, addr: EndpointAddr) {
        self.inner.memory_lookup.add_endpoint_info(addr);
    }

    pub fn set_download_limit_kbps(&self, kbps: u64) {
        self.inner.download_limiter.set_limit_kbps(kbps);
    }

    pub fn set_upload_limit_kbps(&self, kbps: u64) {
        self.inner.upload_limiter.set_limit_kbps(kbps);
    }

    pub fn download_limit_kbps(&self) -> u64 {
        self.inner.download_limiter.limit_kbps()
    }

    pub fn upload_limit_kbps(&self) -> u64 {
        self.inner.upload_limiter.limit_kbps()
    }

    pub fn connection_kind_for_peer(&self, remote_code: &str) -> String {
        let Ok(peer_id) = Self::parse_node_id(remote_code) else {
            return "connecting".to_string();
        };
        if let Ok(mut guard) = self.inner.peer_connections.lock()
            && let Some(entry) = guard.get_mut(&peer_id)
        {
            if let Some(conn) = entry.weak.as_ref().and_then(|w| w.upgrade()) {
                let kind = connection_kind_from_conn(&conn);
                entry.last_kind = kind.clone();
                return kind;
            }
            if !entry.last_kind.is_empty() {
                return entry.last_kind.clone();
            }
        }
        "connecting".to_string()
    }

    pub async fn active_upload_peers(&self) -> Vec<ActiveUploadPeer> {
        let now = Instant::now();
        let mut peers = Vec::new();
        if let Ok(guard) = self.inner.active_uploads.lock() {
            for ((peer_node_id, game_id), state) in guard.iter() {
                if state.active_streams == 0 {
                    continue;
                }
                let speed_bps = state.speed_tracker.current_speed(now, state.bytes_sent);
                peers.push(ActiveUploadPeer {
                    peer_node_id: peer_node_id.clone(),
                    game_id: game_id.clone(),
                    bytes_sent: state.bytes_sent,
                    speed_bps,
                    connection_kind: state.connection_kind.clone(),
                    started_at_unix: state.started_at_unix,
                });
            }
        }
        peers.sort_by(|a, b| {
            a.peer_node_id
                .cmp(&b.peer_node_id)
                .then_with(|| a.game_id.cmp(&b.game_id))
        });
        peers
    }

    pub async fn register_channel_handler(&self, channel: String, handler: AppChannelHandler) {
        let mut guard = self.inner.channel_handlers.write().await;
        guard.insert(channel, handler);
    }

    pub async fn send_channel_rpc(
        &self,
        remote_code: &str,
        channel: &str,
        payload: Vec<u8>,
    ) -> Result<Vec<u8>, P2pError> {
        if payload.len() > MAX_APP_RPC_PAYLOAD_BYTES {
            return Err(P2pError::Iroh(format!(
                "app rpc payload exceeds maximum size of {MAX_APP_RPC_PAYLOAD_BYTES} bytes"
            )));
        }
        let conn = self.connect_remote(remote_code).await?;
        let result = async {
            let (mut send, mut recv) = conn
                .open_bi()
                .await
                .map_err(|e| P2pError::Iroh(e.to_string()))?;
            write_frame(
                &mut send,
                &IrohRequest::AppRpc {
                    channel: channel.to_string(),
                    payload,
                },
            )
            .await?;
            send.finish().map_err(|e| P2pError::Iroh(e.to_string()))?;

            let response: IrohResponse = read_frame(&mut recv, MAX_APP_RPC_FRAME_BYTES).await?;
            match response {
                IrohResponse::AppRpcReply { payload } => {
                    if payload.len() > MAX_APP_RPC_PAYLOAD_BYTES {
                        return Err(P2pError::Iroh(format!(
                            "app rpc reply exceeds maximum size of {MAX_APP_RPC_PAYLOAD_BYTES} bytes"
                        )));
                    }
                    Ok(payload)
                }
                IrohResponse::Error { message } => Err(P2pError::Iroh(message)),
                _ => Err(P2pError::Iroh(
                    "unexpected response for app rpc request".to_string(),
                )),
            }
        }
        .await;

        conn.close(0u32.into(), b"done");
        result
    }

    pub fn parse_node_id(input: &str) -> Result<String, P2pError> {
        let trimmed = input.trim();
        let stripped = trimmed.strip_prefix("opendepot://").unwrap_or(trimmed);
        let stripped = stripped
            .strip_prefix("iroh:")
            .unwrap_or(stripped)
            .trim_end_matches('/');
        let endpoint_id = EndpointId::from_str(stripped)
            .map_err(|_| P2pError::InvalidIrohNodeId(input.to_string()))?;
        Ok(endpoint_id.to_string())
    }

    pub fn parse_share_code(input: &str) -> Result<ParsedShareCode, P2pError> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(P2pError::InvalidIrohNodeId(input.to_string()));
        }
        let (base, query_opt) = match trimmed.split_once('?') {
            Some((b, q)) => (b.trim(), Some(q)),
            None => (trimmed, None),
        };
        let node_part = if let Some(rest) = base.strip_prefix("peerdeck://swarm/") {
            rest.trim_end_matches('/')
        } else {
            base
        };
        let node_id = Self::parse_node_id(node_part)?;

        let mut dht_public_key = None;
        let mut source_id = None;
        let mut bootstrap_peers = Vec::new();
        let mut seen_peers = HashSet::new();

        if let Some(query) = query_opt {
            for pair in query.split('&') {
                if pair.is_empty() {
                    continue;
                }
                let Some((raw_key, raw_val)) = pair.split_once('=') else {
                    continue;
                };
                let key = raw_key.trim();
                let val = raw_val.trim();
                if val.is_empty() {
                    continue;
                }
                match key {
                    "dht" => {
                        let decoded = percent_decode_query_value(val);
                        let trimmed_val = decoded.trim();
                        if !trimmed_val.is_empty() {
                            dht_public_key = Some(trimmed_val.to_string());
                        }
                    }
                    "src" => {
                        let decoded = percent_decode_query_value(val);
                        let trimmed_val = decoded.trim();
                        if !trimmed_val.is_empty() {
                            source_id = Some(trimmed_val.to_string());
                        }
                    }
                    "peers" => {
                        let decoded = percent_decode_query_value(val);
                        for raw_peer in decoded.split(',') {
                            let peer_token = raw_peer.trim();
                            if peer_token.is_empty() {
                                continue;
                            }
                            let validated = Self::parse_node_id(peer_token)?;
                            if seen_peers.insert(validated.clone())
                                && bootstrap_peers.len() < MAX_SHARE_CODE_PEERS
                            {
                                bootstrap_peers.push(validated);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        Ok(ParsedShareCode {
            node_id,
            dht_public_key,
            bootstrap_peers,
            source_id,
        })
    }

    pub fn format_swarm_share_code(
        origin_node_id: &str,
        dht_public_key: Option<&str>,
        peers: &[String],
        source_id: Option<&str>,
    ) -> String {
        let origin = Self::parse_node_id(origin_node_id)
            .unwrap_or_else(|_| origin_node_id.trim().to_string());
        let dht = dht_public_key.map(str::trim).filter(|s| !s.is_empty());
        let src = source_id.map(str::trim).filter(|s| !s.is_empty());

        let mut unique_peers = Vec::new();
        let mut seen = HashSet::new();
        seen.insert(origin.clone());
        for raw_peer in peers {
            if let Ok(validated) = Self::parse_node_id(raw_peer)
                && seen.insert(validated.clone())
            {
                unique_peers.push(validated);
                if unique_peers.len() >= MAX_FORMATTED_SHARE_CODE_PEERS {
                    break;
                }
            }
        }

        if dht.is_none() && unique_peers.is_empty() && src.is_none() {
            return format!("iroh:{origin}");
        }

        let mut params = Vec::new();
        if let Some(pk) = dht {
            params.push(format!("dht={}", percent_encode_query_value(pk)));
        }
        if !unique_peers.is_empty() {
            params.push(format!("peers={}", unique_peers.join(",")));
        }
        if let Some(sid) = src {
            params.push(format!("src={}", percent_encode_query_value(sid)));
        }

        format!("peerdeck://swarm/{origin}?{}", params.join("&"))
    }

    pub async fn set_catalog_source_dir(&self, source_dir: PathBuf) {
        let mut guard = self.inner.registry.write().await;
        guard.catalog_source_dir = Some(source_dir);
    }

    pub async fn register_replicated_source(
        &self,
        source_id: String,
        origin_node_id: Option<String>,
        bundle_dir: PathBuf,
    ) {
        let mut guard = self.inner.registry.write().await;
        guard.replicated_sources.insert(source_id.clone(), bundle_dir);
        if let Some(origin) = origin_node_id {
            let normalized = Self::parse_node_id(&origin)
                .unwrap_or_else(|_| origin.trim().to_string());
            if !normalized.is_empty() {
                guard.replicated_by_origin.retain(|_, sid| sid != &source_id);
                guard.replicated_by_origin.insert(normalized, source_id);
            }
        }
    }

    pub async fn unregister_replicated_source(&self, source_id: &str) {
        let mut guard = self.inner.registry.write().await;
        guard.replicated_sources.remove(source_id);
        guard.replicated_by_origin.retain(|_, sid| sid != source_id);
    }

    pub async fn get_replicated_source_dir(
        &self,
        source_id: Option<&str>,
        origin_node_id: Option<&str>,
    ) -> Option<PathBuf> {
        let guard = self.inner.registry.read().await;
        if let Some(sid) = source_id
            && let Some(dir) = guard.replicated_sources.get(sid)
        {
            return Some(dir.clone());
        }
        if let Some(origin) = origin_node_id {
            let normalized = Self::parse_node_id(origin)
                .unwrap_or_else(|_| origin.trim().to_string());
            if let Some(sid) = guard
                .replicated_by_origin
                .get(&normalized)
                .or_else(|| guard.replicated_by_origin.get(origin))
                && let Some(dir) = guard.replicated_sources.get(sid)
            {
                return Some(dir.clone());
            }
        }
        None
    }

    pub async fn has_shared_game(&self, game_id: &str, version: &str) -> bool {
        let guard = self.inner.registry.read().await;
        guard
            .shared_games
            .contains_key(&(game_id.to_string(), version.to_string()))
    }

    pub async fn register_shared_game(
        &self,
        game_id: String,
        version: String,
        folder_path: PathBuf,
    ) {
        let mut guard = self.inner.registry.write().await;
        guard.register_game(game_id, version, folder_path);
    }

    pub async fn unregister_shared_game(&self, game_id: &str, version: &str) {
        let mut guard = self.inner.registry.write().await;
        guard.unregister_game(game_id, version);
    }

    async fn connect_remote_with_timeout(
        &self,
        remote_code: &str,
        timeout: Duration,
    ) -> Result<Connection, P2pError> {
        let normalized = Self::parse_node_id(remote_code)?;
        let endpoint_id = EndpointId::from_str(&normalized)
            .map_err(|_| P2pError::InvalidIrohNodeId(remote_code.to_string()))?;

        let conn = tokio::time::timeout(
            timeout,
            self.inner.endpoint.connect(endpoint_id, OPENDEPOT_IROH_ALPN),
        )
        .await
        .map_err(|_| P2pError::Iroh(format!("connection timed out to {normalized}")))?
        .map_err(|e| P2pError::Iroh(e.to_string()))?;

        record_peer_connection(&self.inner.peer_connections, &conn);
        Ok(conn)
    }

    async fn connect_remote(&self, remote_code: &str) -> Result<Connection, P2pError> {
        self.connect_remote_with_timeout(remote_code, CONNECT_TIMEOUT)
            .await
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
                    let compressed = read_exact_bounded(&mut recv, zstd_bytes_len as usize).await?;

                    let bundle = tokio::task::spawn_blocking(move || {
                        decode_catalog_bundle_zstd(&compressed, "iroh_quic")
                    })
                    .await
                    .map_err(|e| P2pError::Iroh(e.to_string()))??;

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

    async fn execute_pending_downloads<F>(
        &self,
        state: Arc<DownloadTransferState<F>>,
        pending: Vec<(IrohFileEntry, PathBuf, u64)>,
    ) -> Result<(), P2pError>
    where
        F: Fn(IrohDownloadProgress) + Send + Sync + 'static,
    {
        let emit_snapshot = |force: bool| {
            let now = Instant::now();
            let dl = state.downloaded_bytes.load(Ordering::SeqCst);
            let should_and_speed = if let Ok(mut tracker) = state.speed_tracker.lock() {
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
                let current = state
                    .current_file
                    .lock()
                    .map(|g| g.clone())
                    .unwrap_or_default();
                let connection_kind =
                    record_peer_connection(&state.peer_connections, &state.conn);
                (state.on_progress)(IrohDownloadProgress {
                    downloaded_bytes: dl,
                    total_bytes: state.total_bytes,
                    speed_bps,
                    completed_files: state.completed_files.load(Ordering::SeqCst),
                    total_files: state.total_files,
                    current_file: current,
                    connection_kind,
                    skipped_unchanged_files: state.skipped_unchanged_files,
                    saved_delta_bytes: state.saved_delta_bytes,
                    active_peers: 1,
                });
            }
        };

        emit_snapshot(true);

        let semaphore = Arc::new(Semaphore::new(MAX_CONCURRENT_FILE_STREAMS));
        let mut join_set = JoinSet::new();

        for (entry, target_path, offset) in pending {
            let permit = semaphore
                .clone()
                .acquire_owned()
                .await
                .map_err(|e| P2pError::Iroh(e.to_string()))?;

            if state.cancelled.load(Ordering::SeqCst) {
                drop(permit);
                join_set.abort_all();
                return Err(P2pError::Cancelled);
            }

            let task_state = state.clone();
            join_set.spawn(async move {
                let _permit = permit;
                download_single_file(task_state, entry, target_path, offset).await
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
            return Err(err);
        }

        emit_snapshot(true);
        Ok(())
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

        let mut seen_paths = HashSet::with_capacity(files.len());
        let mut computed_total = 0u64;
        for entry in &files {
            if let Err(err) = validate_safe_file_rel_path(&entry.rel_path) {
                conn.close(1u32.into(), b"invalid path");
                return Err(err);
            }
            if !seen_paths.insert(entry.rel_path.as_str()) {
                conn.close(1u32.into(), b"duplicate path");
                return Err(P2pError::InvalidPath(format!(
                    "duplicate file path in file list: {}",
                    entry.rel_path
                )));
            }
            computed_total = computed_total.saturating_add(entry.size);
        }
        if computed_total != total_bytes {
            conn.close(1u32.into(), b"size mismatch");
            return Err(P2pError::Iroh(format!(
                "file list total size mismatch: header {total_bytes}, sum {computed_total}"
            )));
        }

        if let Err(err) = tokio::fs::create_dir_all(dest_dir).await {
            conn.close(1u32.into(), b"error");
            return Err(P2pError::Io(err));
        }
        let canonical_dest = match tokio::fs::canonicalize(dest_dir).await {
            Ok(path) => path,
            Err(err) => {
                conn.close(1u32.into(), b"error");
                return Err(P2pError::Io(err));
            }
        };

        let total_files = files.len();
        let downloaded_bytes = Arc::new(AtomicU64::new(0));
        let network_downloaded_bytes = Arc::new(AtomicU64::new(0));
        let completed_files = Arc::new(AtomicUsize::new(0));

        let mut pending: Vec<(IrohFileEntry, PathBuf, u64)> = Vec::new();
        for entry in files {
            if cancelled.load(Ordering::SeqCst) {
                conn.close(2u32.into(), b"cancelled");
                return Err(P2pError::Cancelled);
            }
            let dest_for_resolve = canonical_dest.clone();
            let rel_for_resolve = entry.rel_path.clone();
            let target_path = match tokio::task::spawn_blocking(move || {
                resolve_safe_dest_path(&dest_for_resolve, &rel_for_resolve)
            })
            .await
            {
                Ok(Ok(path)) => path,
                Ok(Err(err)) => {
                    conn.close(1u32.into(), b"invalid path");
                    return Err(err);
                }
                Err(err) => {
                    conn.close(1u32.into(), b"error");
                    return Err(P2pError::Iroh(err.to_string()));
                }
            };
            let offset = match tokio::fs::symlink_metadata(&target_path).await {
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
        let state = Arc::new(DownloadTransferState {
            conn: conn.clone(),
            game_id: game_id.to_string(),
            version: version.to_string(),
            total_bytes,
            total_files,
            skipped_unchanged_files: 0,
            saved_delta_bytes: 0,
            cancelled,
            downloaded_bytes,
            network_downloaded_bytes,
            completed_files,
            current_file: Arc::new(Mutex::new(String::new())),
            speed_tracker: Arc::new(Mutex::new(SpeedTracker::new(
                Instant::now(),
                initial_bytes,
            ))),
            download_limiter: self.inner.download_limiter.clone(),
            peer_connections: self.inner.peer_connections.clone(),
            on_progress: Arc::new(on_progress),
        });

        match self.execute_pending_downloads(state, pending).await {
            Ok(()) => {
                conn.close(0u32.into(), b"done");
                Ok(total_bytes)
            }
            Err(P2pError::Cancelled) => {
                conn.close(2u32.into(), b"cancelled");
                Err(P2pError::Cancelled)
            }
            Err(err) => {
                conn.close(1u32.into(), b"aborted");
                Err(err)
            }
        }
    }

    pub async fn download_game_delta<F>(
        &self,
        remote_code: &str,
        game_id: &str,
        version: &str,
        dest_dir: &Path,
        cancelled: Arc<AtomicBool>,
        on_progress: F,
    ) -> Result<IrohDeltaSummary, P2pError>
    where
        F: Fn(IrohDownloadProgress) + Send + Sync + 'static,
    {
        if cancelled.load(Ordering::SeqCst) {
            return Err(P2pError::Cancelled);
        }

        let conn = self.connect_remote(remote_code).await?;

        let hashes_res = async {
            let (mut send, mut recv) = conn
                .open_bi()
                .await
                .map_err(|e| P2pError::Iroh(e.to_string()))?;
            write_frame(
                &mut send,
                &IrohRequest::GetFileHashes {
                    game_id: game_id.to_string(),
                    version: version.to_string(),
                },
            )
            .await?;
            send.finish().map_err(|e| P2pError::Iroh(e.to_string()))?;

            let response: IrohResponse = read_frame(&mut recv, MAX_RESPONSE_HEADER_BYTES).await?;
            match response {
                IrohResponse::FileHashes { files, total_bytes } => Ok((files, total_bytes)),
                IrohResponse::Error { message } => Err(P2pError::Iroh(message)),
                _ => Err(P2pError::Iroh(
                    "unexpected response for file hashes request".to_string(),
                )),
            }
        }
        .await;

        let (files, total_bytes) = match hashes_res {
            Ok(data) => data,
            Err(err) => {
                conn.close(1u32.into(), b"error");
                return Err(err);
            }
        };

        let mut seen_paths = HashSet::with_capacity(files.len());
        let mut computed_total = 0u64;
        for entry in &files {
            if let Err(err) = validate_safe_file_rel_path(&entry.rel_path) {
                conn.close(1u32.into(), b"invalid path");
                return Err(err);
            }
            if !seen_paths.insert(entry.rel_path.as_str()) {
                conn.close(1u32.into(), b"duplicate path");
                return Err(P2pError::InvalidPath(format!(
                    "duplicate file path in file hashes: {}",
                    entry.rel_path
                )));
            }
            computed_total = computed_total.saturating_add(entry.size);
        }
        if computed_total != total_bytes {
            conn.close(1u32.into(), b"size mismatch");
            return Err(P2pError::Iroh(format!(
                "file hashes total size mismatch: header {total_bytes}, sum {computed_total}"
            )));
        }

        if let Err(err) = tokio::fs::create_dir_all(dest_dir).await {
            conn.close(1u32.into(), b"error");
            return Err(P2pError::Io(err));
        }
        let canonical_dest = match tokio::fs::canonicalize(dest_dir).await {
            Ok(path) => path,
            Err(err) => {
                conn.close(1u32.into(), b"error");
                return Err(P2pError::Io(err));
            }
        };

        let total_files = files.len();
        let downloaded_bytes = Arc::new(AtomicU64::new(0));
        let network_downloaded_bytes = Arc::new(AtomicU64::new(0));
        let completed_files = Arc::new(AtomicUsize::new(0));
        let mut skipped_unchanged_files = 0usize;
        let mut saved_bytes = 0u64;

        let mut pending: Vec<(IrohFileEntry, PathBuf, u64)> = Vec::new();
        for entry in files {
            if cancelled.load(Ordering::SeqCst) {
                conn.close(2u32.into(), b"cancelled");
                return Err(P2pError::Cancelled);
            }
            let dest_for_resolve = canonical_dest.clone();
            let rel_for_resolve = entry.rel_path.clone();
            let target_path = match tokio::task::spawn_blocking(move || {
                resolve_safe_dest_path(&dest_for_resolve, &rel_for_resolve)
            })
            .await
            {
                Ok(Ok(path)) => path,
                Ok(Err(err)) => {
                    conn.close(1u32.into(), b"invalid path");
                    return Err(err);
                }
                Err(err) => {
                    conn.close(1u32.into(), b"error");
                    return Err(P2pError::Iroh(err.to_string()));
                }
            };
            let is_unchanged = match tokio::fs::symlink_metadata(&target_path).await {
                Ok(meta) if meta.is_file() && meta.len() == entry.size => {
                    let path_for_hash = target_path.clone();
                    let hash_res =
                        tokio::task::spawn_blocking(move || hash_file_blake3(&path_for_hash)).await;
                    match hash_res {
                        Ok(Ok((local_hash, hashed_len))) => {
                            hashed_len == entry.size && local_hash == entry.blake3
                        }
                        Ok(Err(err)) => {
                            conn.close(1u32.into(), b"error");
                            return Err(err);
                        }
                        Err(err) => {
                            conn.close(1u32.into(), b"error");
                            return Err(P2pError::Iroh(err.to_string()));
                        }
                    }
                }
                _ => false,
            };

            if is_unchanged {
                skipped_unchanged_files += 1;
                saved_bytes = saved_bytes.saturating_add(entry.size);
                downloaded_bytes.fetch_add(entry.size, Ordering::SeqCst);
                completed_files.fetch_add(1, Ordering::SeqCst);
                continue;
            }

            pending.push((
                IrohFileEntry {
                    rel_path: entry.rel_path,
                    size: entry.size,
                },
                target_path,
                0,
            ));
        }

        let initial_bytes = downloaded_bytes.load(Ordering::SeqCst);
        let state = Arc::new(DownloadTransferState {
            conn: conn.clone(),
            game_id: game_id.to_string(),
            version: version.to_string(),
            total_bytes,
            total_files,
            skipped_unchanged_files,
            saved_delta_bytes: saved_bytes,
            cancelled,
            downloaded_bytes,
            network_downloaded_bytes: network_downloaded_bytes.clone(),
            completed_files,
            current_file: Arc::new(Mutex::new(String::new())),
            speed_tracker: Arc::new(Mutex::new(SpeedTracker::new(
                Instant::now(),
                initial_bytes,
            ))),
            download_limiter: self.inner.download_limiter.clone(),
            peer_connections: self.inner.peer_connections.clone(),
            on_progress: Arc::new(on_progress),
        });

        match self.execute_pending_downloads(state, pending).await {
            Ok(()) => {
                let connection_kind =
                    record_peer_connection(&self.inner.peer_connections, &conn);
                conn.close(0u32.into(), b"done");
                Ok(IrohDeltaSummary {
                    total_bytes,
                    downloaded_bytes: network_downloaded_bytes.load(Ordering::SeqCst),
                    skipped_unchanged_files,
                    saved_bytes,
                    connection_kind,
                })
            }
            Err(P2pError::Cancelled) => {
                conn.close(2u32.into(), b"cancelled");
                Err(P2pError::Cancelled)
            }
            Err(err) => {
                conn.close(1u32.into(), b"aborted");
                Err(err)
            }
        }
    }

    async fn probe_swarm_peer(
        &self,
        peer_id: String,
        game_id: String,
        version: String,
        use_delta: bool,
    ) -> Result<(String, Connection, ProbedManifest), P2pError> {
        let probe_future = async {
            let conn = self
                .connect_remote_with_timeout(&peer_id, SWARM_PROBE_TIMEOUT)
                .await?;
            let rpc_res = async {
                let (mut send, mut recv) = conn
                    .open_bi()
                    .await
                    .map_err(|e| P2pError::Iroh(e.to_string()))?;
                if use_delta {
                    write_frame(
                        &mut send,
                        &IrohRequest::GetFileHashes { game_id, version },
                    )
                    .await?;
                } else {
                    write_frame(&mut send, &IrohRequest::GetFileList { game_id, version }).await?;
                }
                send.finish().map_err(|e| P2pError::Iroh(e.to_string()))?;

                let response: IrohResponse =
                    read_frame(&mut recv, MAX_RESPONSE_HEADER_BYTES).await?;
                match (use_delta, response) {
                    (false, IrohResponse::FileList { mut files, total_bytes }) => {
                        validate_plain_file_list(&mut files, total_bytes)?;
                        Ok(ProbedManifest::Plain { files, total_bytes })
                    }
                    (true, IrohResponse::FileHashes { mut files, total_bytes }) => {
                        validate_hashed_file_list(&mut files, total_bytes)?;
                        Ok(ProbedManifest::Hashed { files, total_bytes })
                    }
                    (_, IrohResponse::Error { message }) => Err(P2pError::Iroh(message)),
                    _ => Err(P2pError::Iroh(
                        "unexpected response during swarm peer probe".to_string(),
                    )),
                }
            }
            .await;

            match rpc_res {
                Ok(manifest) => Ok((peer_id, conn, manifest)),
                Err(err) => {
                    conn.close(1u32.into(), b"probe failed");
                    Err(err)
                }
            }
        };

        tokio::time::timeout(SWARM_PROBE_TIMEOUT, probe_future)
            .await
            .map_err(|_| P2pError::Iroh("swarm peer probe timed out".to_string()))?
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn download_game_from_swarm<F>(
        &self,
        candidate_peers: &[String],
        game_id: &str,
        version: &str,
        dest_dir: &Path,
        use_delta: bool,
        cancel: Arc<AtomicBool>,
        on_progress: F,
    ) -> Result<SwarmDownloadSummary, P2pError>
    where
        F: Fn(IrohDownloadProgress) + Send + Sync + 'static,
    {
        if cancel.load(Ordering::SeqCst) {
            return Err(P2pError::Cancelled);
        }

        let self_id = self.node_id();
        let mut candidates = Vec::new();
        let mut seen = HashSet::new();
        for raw_peer in candidate_peers {
            let parsed_id = Self::parse_share_code(raw_peer)
                .map(|p| p.node_id)
                .or_else(|_| Self::parse_node_id(raw_peer));
            if let Ok(peer_id) = parsed_id
                && peer_id != self_id
                && seen.insert(peer_id.clone())
            {
                candidates.push(peer_id);
            }
        }

        if candidates.is_empty() {
            return Err(P2pError::Iroh(
                "no valid swarm candidate peers available".to_string(),
            ));
        }

        let max_initial_probes = 1 + SWARM_MAX_EXTRA_PROBES;
        let mut next_candidate_idx = 0usize;
        let mut probe_set = JoinSet::new();
        let mut probe_errors: Vec<String> = Vec::new();

        let mut authoritative_manifest: Option<ProbedManifest> = None;
        let mut healthy_peers: Vec<(String, Connection)> = Vec::new();

        while authoritative_manifest.is_none() {
            if cancel.load(Ordering::SeqCst) {
                probe_set.abort_all();
                return Err(P2pError::Cancelled);
            }
            while probe_set.len() < max_initial_probes && next_candidate_idx < candidates.len() {
                let peer_id = candidates[next_candidate_idx].clone();
                next_candidate_idx += 1;
                let node = self.clone();
                let gid = game_id.to_string();
                let ver = version.to_string();
                probe_set.spawn(async move {
                    node.probe_swarm_peer(peer_id, gid, ver, use_delta).await
                });
            }
            if probe_set.is_empty() {
                break;
            }
            match tokio::time::timeout(READ_CANCEL_POLL_INTERVAL, probe_set.join_next()).await {
                Err(_) => continue,
                Ok(None) => break,
                Ok(Some(Ok(Ok((peer_id, conn, manifest))))) => {
                    authoritative_manifest = Some(manifest);
                    healthy_peers.push((peer_id, conn));
                }
                Ok(Some(Ok(Err(err)))) => {
                    probe_errors.push(err.to_string());
                }
                Ok(Some(Err(join_err))) => {
                    probe_errors.push(join_err.to_string());
                }
            }
        }

        let Some(manifest) = authoritative_manifest else {
            return Err(P2pError::AllTransportsFailed(if probe_errors.is_empty() {
                "no swarm peers responded".to_string()
            } else {
                probe_errors.join("; ")
            }));
        };

        let mut extra_spawned = probe_set.len();
        while extra_spawned < SWARM_MAX_EXTRA_PROBES && next_candidate_idx < candidates.len() {
            let peer_id = candidates[next_candidate_idx].clone();
            next_candidate_idx += 1;
            extra_spawned += 1;
            let node = self.clone();
            let gid = game_id.to_string();
            let ver = version.to_string();
            probe_set.spawn(async move {
                node.probe_swarm_peer(peer_id, gid, ver, use_delta).await
            });
        }

        let extra_deadline = Instant::now() + SWARM_EXTRA_PROBE_WINDOW;
        while !probe_set.is_empty() && healthy_peers.len() < max_initial_probes {
            if cancel.load(Ordering::SeqCst) {
                probe_set.abort_all();
                for (_, conn) in &healthy_peers {
                    conn.close(2u32.into(), b"cancelled");
                }
                return Err(P2pError::Cancelled);
            }
            let now = Instant::now();
            if now >= extra_deadline {
                break;
            }
            let wait_for = extra_deadline
                .saturating_duration_since(now)
                .min(READ_CANCEL_POLL_INTERVAL);
            match tokio::time::timeout(wait_for, probe_set.join_next()).await {
                Err(_) => continue,
                Ok(None) => break,
                Ok(Some(Ok(Ok((peer_id, conn, other_manifest))))) => {
                    if other_manifest == manifest {
                        healthy_peers.push((peer_id, conn));
                    } else {
                        conn.close(1u32.into(), b"manifest mismatch");
                    }
                }
                Ok(Some(Ok(Err(_)))) | Ok(Some(Err(_))) => {}
            }
        }
        probe_set.abort_all();

        let pool = Arc::new(Mutex::new(SwarmPool::new(healthy_peers)));

        let close_pool_on_err = |code: u32, reason: &[u8]| {
            if let Ok(guard) = pool.lock() {
                guard.close_all(code, reason);
            }
        };

        if let Err(err) = tokio::fs::create_dir_all(dest_dir).await {
            close_pool_on_err(1, b"error");
            return Err(P2pError::Io(err));
        }
        let canonical_dest = match tokio::fs::canonicalize(dest_dir).await {
            Ok(path) => path,
            Err(err) => {
                close_pool_on_err(1, b"error");
                return Err(P2pError::Io(err));
            }
        };

        let downloaded_bytes = Arc::new(AtomicU64::new(0));
        let network_downloaded_bytes = Arc::new(AtomicU64::new(0));
        let completed_files = Arc::new(AtomicUsize::new(0));
        let mut skipped_unchanged_files = 0usize;
        let mut saved_bytes = 0u64;
        let mut pending: VecDeque<(IrohFileEntry, PathBuf, u64)> = VecDeque::new();

        let (total_bytes, total_files) = match manifest {
            ProbedManifest::Plain { files, total_bytes } => {
                let total_files = files.len();
                for entry in files {
                    if cancel.load(Ordering::SeqCst) {
                        close_pool_on_err(2, b"cancelled");
                        return Err(P2pError::Cancelled);
                    }
                    let dest_for_resolve = canonical_dest.clone();
                    let rel_for_resolve = entry.rel_path.clone();
                    let target_path = match tokio::task::spawn_blocking(move || {
                        resolve_safe_dest_path(&dest_for_resolve, &rel_for_resolve)
                    })
                    .await
                    {
                        Ok(Ok(path)) => path,
                        Ok(Err(err)) => {
                            close_pool_on_err(1, b"invalid path");
                            return Err(err);
                        }
                        Err(err) => {
                            close_pool_on_err(1, b"error");
                            return Err(P2pError::Iroh(err.to_string()));
                        }
                    };
                    let offset = match tokio::fs::symlink_metadata(&target_path).await {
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
                    pending.push_back((entry, target_path, offset));
                }
                (total_bytes, total_files)
            }
            ProbedManifest::Hashed { files, total_bytes } => {
                let total_files = files.len();
                for entry in files {
                    if cancel.load(Ordering::SeqCst) {
                        close_pool_on_err(2, b"cancelled");
                        return Err(P2pError::Cancelled);
                    }
                    let dest_for_resolve = canonical_dest.clone();
                    let rel_for_resolve = entry.rel_path.clone();
                    let target_path = match tokio::task::spawn_blocking(move || {
                        resolve_safe_dest_path(&dest_for_resolve, &rel_for_resolve)
                    })
                    .await
                    {
                        Ok(Ok(path)) => path,
                        Ok(Err(err)) => {
                            close_pool_on_err(1, b"invalid path");
                            return Err(err);
                        }
                        Err(err) => {
                            close_pool_on_err(1, b"error");
                            return Err(P2pError::Iroh(err.to_string()));
                        }
                    };
                    let is_unchanged = match tokio::fs::symlink_metadata(&target_path).await {
                        Ok(meta) if meta.is_file() && meta.len() == entry.size => {
                            let path_for_hash = target_path.clone();
                            let hash_res = tokio::task::spawn_blocking(move || {
                                hash_file_blake3(&path_for_hash)
                            })
                            .await;
                            match hash_res {
                                Ok(Ok((local_hash, hashed_len))) => {
                                    hashed_len == entry.size && local_hash == entry.blake3
                                }
                                Ok(Err(err)) => {
                                    close_pool_on_err(1, b"error");
                                    return Err(err);
                                }
                                Err(err) => {
                                    close_pool_on_err(1, b"error");
                                    return Err(P2pError::Iroh(err.to_string()));
                                }
                            }
                        }
                        _ => false,
                    };

                    if is_unchanged {
                        skipped_unchanged_files += 1;
                        saved_bytes = saved_bytes.saturating_add(entry.size);
                        downloaded_bytes.fetch_add(entry.size, Ordering::SeqCst);
                        completed_files.fetch_add(1, Ordering::SeqCst);
                        continue;
                    }

                    pending.push_back((
                        IrohFileEntry {
                            rel_path: entry.rel_path,
                            size: entry.size,
                        },
                        target_path,
                        0,
                    ));
                }
                (total_bytes, total_files)
            }
        };

        let pending_count = pending.len();
        if pending_count == 0
            && let Ok(mut guard) = pool.lock()
        {
            guard.mark_used(0);
        }

        let initial_bytes = downloaded_bytes.load(Ordering::SeqCst);
        let state = Arc::new(SwarmTransferState {
            pool: pool.clone(),
            queue: Arc::new(Mutex::new(pending)),
            game_id: game_id.to_string(),
            version: version.to_string(),
            total_bytes,
            total_files,
            skipped_unchanged_files,
            saved_delta_bytes: saved_bytes,
            cancelled: cancel,
            downloaded_bytes,
            network_downloaded_bytes: network_downloaded_bytes.clone(),
            completed_files,
            current_file: Arc::new(Mutex::new(String::new())),
            speed_tracker: Arc::new(Mutex::new(SpeedTracker::new(
                Instant::now(),
                initial_bytes,
            ))),
            download_limiter: self.inner.download_limiter.clone(),
            peer_connections: self.inner.peer_connections.clone(),
            on_progress: Arc::new(on_progress),
        });

        state.emit_snapshot(true, None);

        let worker_count = pending_count.min(MAX_CONCURRENT_FILE_STREAMS);
        let mut workers = JoinSet::new();
        for _ in 0..worker_count {
            let worker_state = state.clone();
            workers.spawn(async move { run_swarm_worker(worker_state).await });
        }

        let mut first_err: Option<P2pError> = None;
        while let Some(res) = workers.join_next().await {
            match res {
                Ok(Ok(())) => {}
                Ok(Err(err)) => {
                    first_err = Some(err);
                    workers.abort_all();
                    break;
                }
                Err(join_err) => {
                    first_err = Some(P2pError::Iroh(join_err.to_string()));
                    workers.abort_all();
                    break;
                }
            }
        }

        if let Some(err) = first_err {
            match err {
                P2pError::Cancelled => close_pool_on_err(2, b"cancelled"),
                _ => close_pool_on_err(1, b"aborted"),
            }
            return Err(err);
        }

        state.emit_snapshot(true, None);

        let (connection_kind, used_peers) = match pool.lock() {
            Ok(guard) => {
                let kind = guard.best_connection_kind(&self.inner.peer_connections);
                let used = guard.used_peer_ids();
                guard.close_all(0, b"done");
                (kind, used)
            }
            Err(_) => ("connecting".to_string(), Vec::new()),
        };

        Ok(SwarmDownloadSummary {
            total_bytes,
            downloaded_bytes: network_downloaded_bytes.load(Ordering::SeqCst),
            skipped_unchanged_files,
            saved_bytes,
            connection_kind,
            used_peers,
        })
    }

    pub async fn shutdown(&self) {
        let _ = self.inner.router.shutdown().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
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

    #[test]
    fn classify_transport_addr_distinguishes_lan_and_internet() {
        let lan_v4 = TransportAddr::Ip(SocketAddr::from((Ipv4Addr::new(192, 168, 1, 10), 4433)));
        let loop_v4 = TransportAddr::Ip(SocketAddr::from((Ipv4Addr::LOCALHOST, 4433)));
        let pub_v4 = TransportAddr::Ip(SocketAddr::from((Ipv4Addr::new(8, 8, 8, 8), 4433)));
        let loop_v6 = TransportAddr::Ip(SocketAddr::from((Ipv6Addr::LOCALHOST, 4433)));
        let pub_v6 = TransportAddr::Ip(SocketAddr::from((
            Ipv6Addr::new(0x2001, 0x4860, 0x4860, 0, 0, 0, 0, 0x8888),
            4433,
        )));

        assert_eq!(classify_transport_addr(&lan_v4), "lan_direct");
        assert_eq!(classify_transport_addr(&loop_v4), "lan_direct");
        assert_eq!(classify_transport_addr(&pub_v4), "internet_direct");
        assert_eq!(classify_transport_addr(&loop_v6), "lan_direct");
        assert_eq!(classify_transport_addr(&pub_v6), "internet_direct");
    }

    #[test]
    fn collect_shared_file_hashes_computes_deterministic_blake3() {
        let dir = TempDir::new().unwrap();
        std::fs::create_dir_all(dir.path().join("sub")).unwrap();
        let data_a = b"alpha payload".to_vec();
        let data_b = b"beta payload 12345".to_vec();
        std::fs::write(dir.path().join("a.bin"), &data_a).unwrap();
        std::fs::write(dir.path().join("sub").join("b.bin"), &data_b).unwrap();

        let (entries, total) = collect_shared_file_hashes(dir.path()).unwrap();
        assert_eq!(total, (data_a.len() + data_b.len()) as u64);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].rel_path, "a.bin");
        assert_eq!(entries[0].size, data_a.len() as u64);
        assert_eq!(entries[0].blake3, blake3::hash(&data_a).to_hex().to_string());
        assert_eq!(entries[1].rel_path, "sub/b.bin");
        assert_eq!(entries[1].size, data_b.len() as u64);
        assert_eq!(entries[1].blake3, blake3::hash(&data_b).to_hex().to_string());
    }

    #[test]
    fn app_rpc_frame_serde_roundtrip() {
        let payload = vec![0u8, 1, 2, 127, 128, 254, 255];
        let req = IrohRequest::AppRpc {
            channel: "saves-sync".to_string(),
            payload: payload.clone(),
        };
        let encoded_req = serde_json::to_vec(&req).unwrap();
        let decoded_req: IrohRequest = serde_json::from_slice(&encoded_req).unwrap();
        match decoded_req {
            IrohRequest::AppRpc {
                channel,
                payload: decoded_payload,
            } => {
                assert_eq!(channel, "saves-sync");
                assert_eq!(decoded_payload, payload);
            }
            _ => panic!("unexpected variant"),
        }

        let resp = IrohResponse::AppRpcReply {
            payload: payload.clone(),
        };
        let encoded_resp = serde_json::to_vec(&resp).unwrap();
        let decoded_resp: IrohResponse = serde_json::from_slice(&encoded_resp).unwrap();
        match decoded_resp {
            IrohResponse::AppRpcReply {
                payload: decoded_payload,
            } => {
                assert_eq!(decoded_payload, payload);
            }
            _ => panic!("unexpected variant"),
        }
    }

    #[tokio::test]
    async fn bandwidth_limiter_paces_and_updates_immediately() {
        let limiter = Arc::new(BandwidthLimiter::new());
        assert_eq!(limiter.limit_kbps(), 0);
        assert_eq!(limiter.chunk_size(), STREAM_CHUNK_SIZE);

        limiter.set_limit_kbps(100);
        assert_eq!(limiter.limit_kbps(), 100);
        assert!(limiter.chunk_size() < STREAM_CHUNK_SIZE);

        let start = Instant::now();
        limiter.pace(10_240, None).await;
        assert!(start.elapsed() >= Duration::from_millis(70));

        let cancelled = AtomicBool::new(true);
        let cancel_start = Instant::now();
        limiter.pace(102_400, Some(&cancelled)).await;
        assert!(cancel_start.elapsed() < Duration::from_millis(100));

        limiter.set_limit_kbps(0);
        assert_eq!(limiter.limit_kbps(), 0);
        assert_eq!(limiter.chunk_size(), STREAM_CHUNK_SIZE);
    }

    #[test]
    fn upload_session_guard_tracks_and_cleans_up() {
        let map = Arc::new(Mutex::new(HashMap::new()));
        let g1 = UploadSessionGuard::enter(
            map.clone(),
            "peer-a".to_string(),
            "game-1".to_string(),
            "lan_direct".to_string(),
        );
        let g2 = UploadSessionGuard::enter(
            map.clone(),
            "peer-a".to_string(),
            "game-1".to_string(),
            "lan_direct".to_string(),
        );
        g1.record_sent(4096, "lan_direct".to_string());
        g2.record_sent(2048, "lan_direct".to_string());
        {
            let guard = map.lock().unwrap();
            let state = guard
                .get(&("peer-a".to_string(), "game-1".to_string()))
                .unwrap();
            assert_eq!(state.active_streams, 2);
            assert_eq!(state.bytes_sent, 6144);
        }
        drop(g1);
        assert_eq!(map.lock().unwrap().len(), 1);
        drop(g2);
        assert!(map.lock().unwrap().is_empty());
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

    #[test]
    fn resolve_safe_dest_path_rejects_traversal_dot_and_symlinks() {
        let outer = TempDir::new().unwrap();
        let dest = outer.path().join("dest");
        std::fs::create_dir_all(&dest).unwrap();
        let canonical_dest = std::fs::canonicalize(&dest).unwrap();
        let outside_dir = outer.path().join("outside_dir");
        std::fs::create_dir_all(&outside_dir).unwrap();
        let outside_file = outer.path().join("outside.txt");
        std::fs::write(&outside_file, b"outside").unwrap();

        let ok_path = resolve_safe_dest_path(&canonical_dest, "nested/dir/file.bin").unwrap();
        assert!(ok_path.starts_with(&canonical_dest));

        assert!(resolve_safe_dest_path(&canonical_dest, ".").is_err());
        assert!(resolve_safe_dest_path(&canonical_dest, "./file.bin").is_err());
        assert!(resolve_safe_dest_path(&canonical_dest, "../outside.txt").is_err());
        assert!(resolve_safe_dest_path(&canonical_dest, "/etc/passwd").is_err());

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside_file, dest.join("link_file.bin")).unwrap();
            assert!(resolve_safe_dest_path(&canonical_dest, "link_file.bin").is_err());

            std::os::unix::fs::symlink(&outside_dir, dest.join("link_dir")).unwrap();
            assert!(resolve_safe_dest_path(&canonical_dest, "link_dir/pwn.txt").is_err());
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn wire_protocol_rejects_oversized_frame_before_body_read() {
        let provider = IrohNode::start_local(None).await.unwrap();
        let client = IrohNode::start_local(None).await.unwrap();
        client.add_peer_addr(provider.endpoint_addr());

        let conn = client.connect_remote(&provider.share_code()).await.unwrap();
        let (mut send, mut recv) = conn.open_bi().await.unwrap();
        let oversized_len = (MAX_APP_RPC_FRAME_BYTES as u32).saturating_add(1024);
        send.write_all(&oversized_len.to_be_bytes()).await.unwrap();
        send.finish().unwrap();

        let resp: IrohResponse = read_frame(&mut recv, MAX_RESPONSE_HEADER_BYTES)
            .await
            .unwrap();
        assert!(matches!(resp, IrohResponse::Error { .. }));

        conn.close(0u32.into(), b"done");
        client.shutdown().await;
        provider.shutdown().await;
    }

    #[tokio::test]
    async fn bandwidth_limiter_cancels_promptly_at_very_low_limit() {
        let limiter = Arc::new(BandwidthLimiter::new());
        limiter.set_limit_kbps(1);
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancel_trigger = cancelled.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(40)).await;
            cancel_trigger.store(true, Ordering::SeqCst);
        });

        let start = Instant::now();
        limiter.pace(65_536, Some(cancelled.as_ref())).await;
        assert!(start.elapsed() < Duration::from_millis(250));
    }

    #[test]
    fn register_shared_game_same_path_bumps_generation_and_clears_cache() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().to_path_buf();
        let key = ("g1".to_string(), "1.0".to_string());
        let mut registry = IrohShareRegistry::default();

        let gen1 = registry.register_game("g1".to_string(), "1.0".to_string(), path.clone());
        registry.file_hashes_cache.insert(key.clone(), (Vec::new(), 0));
        assert!(registry.file_hashes_cache.contains_key(&key));

        let gen2 = registry.register_game("g1".to_string(), "1.0".to_string(), path);
        assert!(gen2 > gen1);
        assert!(!registry.file_hashes_cache.contains_key(&key));
        assert_eq!(registry.shared_games.get(&key).unwrap().generation, gen2);
    }

    fn test_node_id(seed: u8) -> String {
        SecretKey::from_bytes(&[seed; 32]).public().to_string()
    }

    #[test]
    fn parse_share_code_supports_all_formats_dedups_and_caps() {
        let origin = test_node_id(1);
        let p1 = test_node_id(2);
        let p2 = test_node_id(3);

        let bare = IrohNode::parse_share_code(&origin).unwrap();
        assert_eq!(
            bare,
            ParsedShareCode {
                node_id: origin.clone(),
                dht_public_key: None,
                bootstrap_peers: vec![],
                source_id: None,
            }
        );

        let iroh_plain = IrohNode::parse_share_code(&format!("iroh:{origin}")).unwrap();
        assert_eq!(iroh_plain, bare);

        let opendepot = IrohNode::parse_share_code(&format!("opendepot://{origin}/")).unwrap();
        assert_eq!(opendepot, bare);

        let swarm_url = format!(
            "peerdeck://swarm/{origin}?dht=deadbeef&peers={p1},{p2},{p1},&src=my-source&empty=&unknown=1"
        );
        let parsed_swarm = IrohNode::parse_share_code(&swarm_url).unwrap();
        assert_eq!(parsed_swarm.node_id, origin);
        assert_eq!(parsed_swarm.dht_public_key.as_deref(), Some("deadbeef"));
        assert_eq!(parsed_swarm.bootstrap_peers, vec![p1.clone(), p2.clone()]);
        assert_eq!(parsed_swarm.source_id.as_deref(), Some("my-source"));

        let iroh_query = format!("iroh:{origin}?dht=&peers=iroh:{p2}&src=src-2");
        let parsed_iroh_query = IrohNode::parse_share_code(&iroh_query).unwrap();
        assert_eq!(parsed_iroh_query.node_id, origin);
        assert_eq!(parsed_iroh_query.dht_public_key, None);
        assert_eq!(parsed_iroh_query.bootstrap_peers, vec![p2]);
        assert_eq!(parsed_iroh_query.source_id.as_deref(), Some("src-2"));

        let many_peers: Vec<String> = (10u8..30u8).map(test_node_id).collect();
        let capped_url = format!(
            "peerdeck://swarm/{origin}?peers={}",
            many_peers.join(",")
        );
        let parsed_capped = IrohNode::parse_share_code(&capped_url).unwrap();
        assert_eq!(parsed_capped.bootstrap_peers.len(), MAX_SHARE_CODE_PEERS);
        assert_eq!(parsed_capped.bootstrap_peers, many_peers[..MAX_SHARE_CODE_PEERS]);

        assert!(IrohNode::parse_share_code("").is_err());
        assert!(IrohNode::parse_share_code("peerdeck://swarm/not-a-valid-node").is_err());
        assert!(
            IrohNode::parse_share_code(&format!(
                "peerdeck://swarm/{origin}?peers={p1},not-valid-peer"
            ))
            .is_err()
        );
    }

    #[test]
    fn format_swarm_share_code_formats_plain_and_swarm_codes() {
        let origin = test_node_id(1);
        let plain = IrohNode::format_swarm_share_code(&origin, None, &[], None);
        assert_eq!(plain, format!("iroh:{origin}"));

        let only_origin_and_invalid = IrohNode::format_swarm_share_code(
            &format!("iroh:{origin}"),
            Some("  "),
            &[origin.clone(), "invalid-peer".to_string()],
            Some(""),
        );
        assert_eq!(only_origin_and_invalid, format!("iroh:{origin}"));

        let mut peers = vec![origin.clone(), "bad-peer".to_string()];
        let valid_peers: Vec<String> = (2u8..14u8).map(test_node_id).collect();
        peers.push(valid_peers[0].clone());
        peers.extend(valid_peers.iter().cloned());

        let formatted = IrohNode::format_swarm_share_code(
            &origin,
            Some("ab12cd34"),
            &peers,
            Some("community-depot"),
        );
        assert!(formatted.starts_with(&format!("peerdeck://swarm/{origin}?")));

        let reparsed = IrohNode::parse_share_code(&formatted).unwrap();
        assert_eq!(reparsed.node_id, origin);
        assert_eq!(reparsed.dht_public_key.as_deref(), Some("ab12cd34"));
        assert_eq!(reparsed.source_id.as_deref(), Some("community-depot"));
        assert_eq!(reparsed.bootstrap_peers.len(), MAX_FORMATTED_SHARE_CODE_PEERS);
        assert_eq!(
            reparsed.bootstrap_peers,
            valid_peers[..MAX_FORMATTED_SHARE_CODE_PEERS]
        );
        assert!(!reparsed.bootstrap_peers.contains(&origin));
    }
}
