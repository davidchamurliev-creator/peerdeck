use opendepot_spec::TrustStatus;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceView {
    pub source_id: String,
    pub name: String,
    pub description: String,
    pub seq: u64,
    pub expires_at: String,
    pub https_mirrors: Vec<String>,
    pub dht_public_key: Option<String>,
    pub iroh_node_id: Option<String>,
    pub quorum_required: usize,
    pub curators_total: usize,
    pub last_synced_at: Option<String>,
    pub transport_used: String,
    pub entry_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogEntryView {
    pub source_id: String,
    pub source_name: String,
    pub game_id: String,
    pub title: String,
    pub version: String,
    pub platform: String,
    pub summary: String,
    pub genres: Vec<String>,
    pub license: String,
    pub cover_url: Option<String>,
    pub total_size_bytes: u64,
    pub trust_status: TrustStatus,
    pub valid_attestations: usize,
    pub required_attestations: usize,
    pub curators: Vec<String>,
    pub revoked: bool,
    pub installed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttestationView {
    pub key_id: String,
    pub curator_label: String,
    pub checked_at: String,
    pub checks: Vec<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameDetailView {
    #[serde(flatten)]
    pub entry: CatalogEntryView,
    pub release_date: String,
    pub executable: String,
    pub infohash: String,
    pub web_seeds: Vec<String>,
    pub save_paths: Vec<String>,
    pub attestations: Vec<AttestationView>,
    pub revocation_reason: Option<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledGameView {
    pub source_id: String,
    pub game_id: String,
    pub title: String,
    pub version: String,
    pub install_path: String,
    pub size_bytes: u64,
    pub playtime_seconds: u64,
    pub last_played_at: Option<String>,
    pub trust_status: TrustStatus,
    pub revocation_reason: Option<String>,
    pub cover_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadView {
    pub download_id: String,
    pub source_id: String,
    pub game_id: String,
    pub title: String,
    pub version: String,
    pub state: String,
    pub progress_percent: f64,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub download_speed_bps: u64,
    pub upload_speed_bps: u64,
    pub peers: usize,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub install_dir: String,
    pub seed_after_download: bool,
    pub upload_limit_kbps: u64,
    pub unload_webview_on_close: bool,
    pub prefer_dht_fallback: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncResult {
    pub source_id: String,
    pub source_name: String,
    pub seq: u64,
    pub transport_used: String,
    pub entry_count: usize,
    pub updated: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchResult {
    pub game_id: String,
    pub launched: bool,
    pub pid: Option<u32>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifyResult {
    pub game_id: String,
    pub ok: bool,
    pub files_checked: usize,
    pub corrupted_files: Vec<String>,
    pub missing_files: Vec<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonStatus {
    pub running: bool,
    pub tray_active: bool,
    pub unload_webview_on_close: bool,
    pub dht_nodes: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderScanResult {
    pub folder_path: String,
    pub suggested_title: String,
    pub suggested_game_id: String,
    pub platform: String,
    pub total_size_bytes: u64,
    pub file_count: u64,
    pub executables: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddLocalGameRequest {
    pub folder_path: String,
    pub title: String,
    pub game_id: String,
    pub version: String,
    pub executable: String,
    pub genres: Vec<String>,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShareInfo {
    pub active: bool,
    pub share_url: String,
    pub internet_share_code: String,
    pub iroh_online: bool,
    pub lan_ip: String,
    pub http_port: u16,
    pub p2p_port: u16,
    pub source_id: String,
    pub shared_games_count: usize,
}
