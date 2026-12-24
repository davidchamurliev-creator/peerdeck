use std::collections::HashMap;

use opendepot_runner::DownloadScheduleSettings;
use opendepot_spec::TrustStatus;
use serde::{Deserialize, Serialize};

fn default_peerdeck_kind() -> String {
    "peerdeck".to_string()
}

fn default_true() -> bool {
    true
}

fn default_repack_languages() -> Vec<String> {
    vec!["english".to_string(), "russian".to_string()]
}

fn default_ui_language() -> String {
    "auto".to_string()
}

fn default_controller_glyph_style() -> String {
    "auto".to_string()
}

fn default_gamepad_deadzone() -> f32 {
    0.24
}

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
    #[serde(default = "default_peerdeck_kind")]
    pub source_kind: String,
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
    pub hero_url: Option<String>,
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
    pub trust_status: String,
    pub revocation_reason: Option<String>,
    pub cover_url: Option<String>,
    pub hero_url: Option<String>,
    pub platform: Option<String>,
    pub folder_id: Option<String>,
    pub is_local_share: bool,
    pub trophies_unlocked: usize,
    pub trophies_total: usize,
    pub favorite: bool,
    pub collections: Vec<String>,
    #[serde(default)]
    pub play_status: String,
    #[serde(default)]
    pub personal_rating: u8,
    #[serde(default)]
    pub installed_mods_count: u32,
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
    pub connection_type: Option<String>,
    pub target_folder_id: Option<String>,
    #[serde(default)]
    pub priority: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub install_dir: String,
    pub seed_after_download: bool,
    pub upload_limit_kbps: u64,
    #[serde(default)]
    pub download_limit_kbps: u64,
    #[serde(default)]
    pub pause_downloads_while_playing: bool,
    #[serde(default)]
    pub steamgriddb_api_key: Option<String>,
    #[serde(default)]
    pub autostart_minimized: bool,
    pub unload_webview_on_close: bool,
    pub prefer_dht_fallback: bool,
    #[serde(default = "default_true")]
    pub auto_capture_souvenirs: bool,
    #[serde(default = "default_true")]
    pub smart_repack_filter: bool,
    #[serde(default = "default_repack_languages")]
    pub preferred_repack_languages: Vec<String>,
    #[serde(default = "default_ui_language")]
    pub ui_language: String,
    #[serde(default = "default_true")]
    pub auto_sync_external_sources: bool,
    #[serde(default)]
    pub download_schedule: DownloadScheduleSettings,
    #[serde(default)]
    pub default_moonlight_host: String,
    #[serde(default)]
    pub max_seeding_ratio: f64,
    #[serde(default = "default_true")]
    pub auto_sync_saves_on_exit: bool,
    #[serde(default = "default_controller_glyph_style")]
    pub controller_glyph_style: String,
    #[serde(default = "default_gamepad_deadzone")]
    pub gamepad_deadzone: f32,
    #[serde(default)]
    pub gamepad_swap_confirm_cancel: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            install_dir: String::new(),
            seed_after_download: true,
            upload_limit_kbps: 4096,
            download_limit_kbps: 0,
            pause_downloads_while_playing: true,
            steamgriddb_api_key: None,
            autostart_minimized: false,
            unload_webview_on_close: true,
            prefer_dht_fallback: true,
            auto_capture_souvenirs: true,
            smart_repack_filter: true,
            preferred_repack_languages: default_repack_languages(),
            ui_language: default_ui_language(),
            auto_sync_external_sources: true,
            download_schedule: DownloadScheduleSettings::default(),
            default_moonlight_host: String::new(),
            max_seeding_ratio: 0.0,
            auto_sync_saves_on_exit: true,
            controller_glyph_style: default_controller_glyph_style(),
            gamepad_deadzone: default_gamepad_deadzone(),
            gamepad_swap_confirm_cancel: false,
        }
    }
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
    #[serde(default)]
    pub auto_fetch_artwork: Option<bool>,
    #[serde(default)]
    pub cover_url: Option<String>,
    #[serde(default)]
    pub hero_url: Option<String>,
    #[serde(default)]
    pub steam_app_id: Option<u64>,
    #[serde(default)]
    pub playtime_seconds: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateLocalGameRequest {
    pub game_id: String,
    pub title: String,
    pub version: String,
    pub executable: String,
    pub genres: Vec<String>,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BulkScanGameCandidate {
    pub folder_path: String,
    pub suggested_title: String,
    pub suggested_game_id: String,
    pub platform: String,
    pub total_size_bytes: u64,
    pub file_count: usize,
    pub executables: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BulkScanResult {
    pub root_path: String,
    pub games: Vec<BulkScanGameCandidate>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShareInfo {
    pub active: bool,
    pub share_url: String,
    pub internet_share_code: String,
    #[serde(default)]
    pub swarm_share_code: String,
    pub iroh_online: bool,
    pub lan_ip: String,
    pub http_port: u16,
    pub p2p_port: u16,
    pub source_id: String,
    pub shared_games_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameSwarmStatusView {
    pub source_id: String,
    pub game_id: String,
    pub version: String,
    pub swarm_peers_count: usize,
    pub peer_node_ids: Vec<String>,
    pub self_seeding: bool,
    pub local_host_seeding: bool,
    pub origin_node_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryFolderView {
    pub folder_id: String,
    pub label: String,
    pub path: String,
    pub is_default: bool,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub peerdeck_bytes: u64,
    pub other_bytes: u64,
    pub game_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameProperties {
    pub source_id: String,
    pub game_id: String,
    pub title: String,
    pub version: String,
    pub summary: String,
    pub executable: String,
    pub custom_executable: Option<String>,
    pub launch_options: String,
    pub env_vars: String,
    pub proton_version: Option<String>,
    pub save_folder_path: String,
    pub notes: String,
    pub favorite: bool,
    pub collections: Vec<String>,
    pub cover_url: Option<String>,
    pub hero_url: Option<String>,
    pub is_local_share: bool,
    #[serde(default)]
    pub moonlight_app_name: Option<String>,
    #[serde(default)]
    pub play_status: String,
    #[serde(default)]
    pub personal_rating: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtworkCandidateView {
    pub id: String,
    pub title: String,
    pub provider: String,
    pub cover_url: String,
    pub hero_url: Option<String>,
    pub source_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtworkUrlsResult {
    pub cover_url: Option<String>,
    pub hero_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UploadPeerView {
    pub peer_id: String,
    pub display_name: String,
    pub game_id: String,
    pub game_title: String,
    pub connection_type: String,
    pub upload_speed_bps: u64,
    pub uploaded_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveBackupView {
    pub backup_id: String,
    pub game_id: String,
    pub created_at: String,
    pub size_bytes: u64,
    pub device_name: String,
    pub file_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveConflictView {
    pub game_id: String,
    pub local_updated_at: String,
    pub local_size_bytes: u64,
    pub remote_updated_at: String,
    pub remote_size_bytes: u64,
    pub remote_device_name: String,
    #[serde(default)]
    pub game_title: String,
    #[serde(default)]
    pub local_file_count: u32,
    #[serde(default)]
    pub remote_file_count: u32,
    #[serde(default)]
    pub local_blake3: String,
    #[serde(default)]
    pub remote_blake3: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveSyncResult {
    pub game_id: String,
    pub status: String,
    pub message: String,
    pub conflict: Option<SaveConflictView>,
    pub backups: Vec<SaveBackupView>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveDiffFileView {
    pub rel_path: String,
    pub status: String,
    pub backup_size_bytes: u64,
    pub current_size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveBackupDiffView {
    pub game_id: String,
    pub backup_id: String,
    pub backup_created_at: String,
    pub backup_device_name: String,
    pub backup_files_count: usize,
    pub current_files_count: usize,
    pub backup_total_bytes: u64,
    pub current_total_bytes: u64,
    pub added_count: usize,
    pub modified_count: usize,
    pub removed_count: usize,
    pub unchanged_count: usize,
    pub files: Vec<SaveDiffFileView>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrophyView {
    pub trophy_id: String,
    pub title: String,
    pub description: String,
    pub tier: String,
    pub unlocked: bool,
    pub unlocked_at: Option<String>,
    pub progress_current: u64,
    pub progress_target: u64,
    pub rarity_percent: f64,
    #[serde(default)]
    pub icon_url: Option<String>,
    #[serde(default)]
    pub icon_gray_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameTrophiesView {
    pub game_id: String,
    pub unlocked_count: usize,
    pub total_count: usize,
    pub trophies: Vec<TrophyView>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScreenshotView {
    pub screenshot_id: String,
    pub game_id: String,
    pub file_path: String,
    pub preview_url: String,
    pub captured_at: String,
    pub width: u32,
    pub height: u32,
    pub size_bytes: u64,
    pub caption: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaGalleryItemView {
    pub id: String,
    pub game_id: String,
    pub game_title: String,
    pub file_path: String,
    pub file_name: String,
    pub data_url: String,
    pub width: u32,
    pub height: u32,
    pub size_bytes: u64,
    pub captured_at: String,
    pub is_trophy_souvenir: bool,
    pub trophy_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameModView {
    pub mod_id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub size_bytes: u64,
    pub enabled: bool,
    pub installed: bool,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FriendView {
    pub node_id: String,
    pub display_name: String,
    pub share_code: String,
    pub status: String,
    pub current_game: Option<String>,
    pub last_seen_at: Option<String>,
    pub shared_games_count: usize,
    pub connection_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CircleMemberView {
    pub node_id: String,
    pub display_name: String,
    pub role: String,
    pub status: String,
    pub current_game: Option<String>,
    pub joined_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerdeckCircleView {
    pub circle_id: String,
    pub name: String,
    pub invite_code: String,
    pub max_members: usize,
    pub members: Vec<CircleMemberView>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocialStateView {
    pub display_name: String,
    pub node_id: String,
    pub friend_code: String,
    pub friends: Vec<FriendView>,
    pub circle: Option<PeerdeckCircleView>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoreGameGroupView {
    pub normalized_title: String,
    pub title: String,
    pub cover_url: Option<String>,
    pub hero_url: Option<String>,
    pub summary: Option<String>,
    pub genres: Vec<String>,
    pub steam_app_id: Option<u64>,
    pub installed: bool,
    pub best_trust_status: String,
    pub option_count: usize,
    #[serde(default)]
    pub source_count: u32,
    pub best_size_bytes: u64,
    pub latest_upload_date: Option<String>,
    pub primary_source_id: String,
    pub primary_game_id: Option<String>,
    pub primary_download_key: Option<String>,
    pub primary_source_name: String,
    #[serde(default)]
    pub has_instant_play: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RefreshArtworkResultView {
    pub scanned: usize,
    pub updated: usize,
    pub remaining_missing: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoreSearchPageView {
    pub total_count: usize,
    pub items: Vec<StoreGameGroupView>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadOptionView {
    pub option_id: String,
    pub source_id: String,
    pub source_name: String,
    pub game_id: Option<String>,
    pub download_key: Option<String>,
    pub uri_index: usize,
    pub raw_title: String,
    pub trust_status: String,
    pub protocol: String,
    pub uri: Option<String>,
    pub file_size_text: String,
    pub file_size_bytes: u64,
    pub upload_date: Option<String>,
}

pub type StoreReleaseOptionView = DownloadOptionView;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HydratedMetadataView {
    pub normalized_title: String,
    pub steam_app_id: Option<u64>,
    pub resolved_title: String,
    pub cover_url: Option<String>,
    pub hero_url: Option<String>,
    pub summary: Option<String>,
    pub genres: Vec<String>,
    #[serde(default)]
    pub screenshots: Vec<String>,
    #[serde(default)]
    pub release_date: Option<String>,
    #[serde(default)]
    pub developer: Option<String>,
    #[serde(default)]
    pub metacritic_score: Option<u32>,
    #[serde(default)]
    pub review_score_percent: Option<u32>,
    #[serde(default)]
    pub review_summary: Option<String>,
    #[serde(default)]
    pub review_count: Option<u32>,
    #[serde(default)]
    pub controller_support: Option<String>,
    #[serde(default)]
    pub trailer_url: Option<String>,
    #[serde(default)]
    pub min_requirements: Option<String>,
    #[serde(default)]
    pub rec_requirements: Option<String>,
    #[serde(default)]
    pub protondb_tier: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaySessionView {
    pub session_id: i64,
    pub source_id: String,
    pub game_id: String,
    pub started_at: String,
    pub ended_at: String,
    pub duration_seconds: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DailyPlaytimePointView {
    pub date: String,
    pub seconds: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaytimeAnalyticsView {
    pub total_seconds: u64,
    pub last_14_days_seconds: u64,
    pub session_count: usize,
    pub sessions: Vec<PlaySessionView>,
    pub daily: Vec<DailyPlaytimePointView>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameTrophyProgressRow {
    pub source_id: String,
    pub game_id: String,
    pub title: String,
    pub cover_url: Option<String>,
    pub unlocked_count: usize,
    pub total_count: usize,
    pub completion_percent: f64,
    pub bronze_count: usize,
    pub silver_count: usize,
    pub gold_count: usize,
    pub has_platinum: bool,
    pub last_unlocked_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecentTrophyUnlockView {
    pub source_id: String,
    pub game_id: String,
    pub game_title: String,
    pub trophy_id: String,
    pub title: String,
    pub description: String,
    pub tier: String,
    pub unlocked_at: String,
    pub rarity_percent: f64,
    #[serde(default)]
    pub icon_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrophyShowcaseView {
    pub level: u32,
    pub level_progress_percent: f64,
    pub total_points: u64,
    pub total_unlocked: usize,
    pub total_available: usize,
    pub bronze_count: usize,
    pub silver_count: usize,
    pub gold_count: usize,
    pub platinum_count: usize,
    pub games: Vec<GameTrophyProgressRow>,
    pub recent_unlocks: Vec<RecentTrophyUnlockView>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FriendTrophySummaryView {
    pub node_id: String,
    pub display_name: String,
    pub reachable: bool,
    pub level: u32,
    pub total_points: u64,
    pub total_unlocked: usize,
    pub platinum_count: usize,
    pub gold_count: usize,
    pub silver_count: usize,
    pub bronze_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupImportSummaryView {
    pub sources_restored: usize,
    pub external_sources_restored: usize,
    pub properties_restored: usize,
    pub settings_restored: bool,
    #[serde(default)]
    pub wishlist_imported: u32,
    #[serde(default)]
    pub external_sources_imported: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MagnetHealthView {
    pub uri: String,
    pub infohash: String,
    pub seeders: u32,
    pub leechers: u32,
    pub completed: u32,
    pub trackers_responded: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BulkSourceImportResult {
    pub added: usize,
    pub skipped: usize,
    pub failed: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskSpaceCheckView {
    pub free_bytes: u64,
    pub required_bytes: u64,
    pub recommended_bytes: u64,
    pub has_enough_space: bool,
    pub warning_message: Option<String>,
    #[serde(default)]
    pub headroom_bytes: u64,
    #[serde(default)]
    pub suggested_folder_id: Option<String>,
    #[serde(default)]
    pub suggested_folder_label: Option<String>,
    #[serde(default)]
    pub suggested_folder_free_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredPcGameView {
    pub title: String,
    pub folder_path: String,
    pub executable: String,
    pub size_bytes: u64,
    pub launcher_hint: String,
    #[serde(default)]
    pub launcher_source: String,
    #[serde(default)]
    pub steam_app_id: Option<u64>,
    #[serde(default)]
    pub playtime_seconds: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledModView {
    pub source_id: String,
    pub game_id: String,
    pub mod_id: String,
    pub name: String,
    pub version: String,
    pub target_subdir: String,
    pub enabled: bool,
    pub install_path: String,
    #[serde(default)]
    pub file_count: usize,
    #[serde(default)]
    pub load_order: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModFileConflictView {
    pub rel_path: String,
    pub mod_ids: Vec<String>,
    pub mod_names: Vec<String>,
    pub winning_mod_id: String,
    pub winning_mod_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModConflictReportView {
    pub source_id: String,
    pub game_id: String,
    pub total_conflicts: usize,
    pub conflicting_mod_ids: Vec<String>,
    pub conflicts: Vec<ModFileConflictView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModProfileView {
    pub profile_id: String,
    pub source_id: String,
    pub game_id: String,
    pub name: String,
    pub enabled_mod_ids: Vec<String>,
    pub mod_order: Vec<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatGameCardView {
    pub source_id: String,
    pub game_id: String,
    pub title: String,
    pub share_code: String,
    pub cover_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessageView {
    pub message_id: String,
    pub sender_node_id: String,
    pub recipient_node_id: String,
    pub sender_display_name: String,
    pub body: String,
    pub game_card: Option<ChatGameCardView>,
    pub sent_at: String,
    pub is_self: bool,
    pub delivered: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnreadChatCountsView {
    pub total: u32,
    pub by_peer: HashMap<String, u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopPlayedGameSummaryView {
    pub source_id: String,
    pub game_id: String,
    pub title: String,
    pub seconds: u64,
    pub sessions: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GamingActivitySummaryView {
    pub total_seconds_30d: u64,
    pub sessions_count_30d: u32,
    pub current_streak_days: u32,
    pub longest_streak_days: u32,
    pub top_games: Vec<TopPlayedGameSummaryView>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageDiagnosticsView {
    pub cache_bytes: u64,
    pub saves_bytes: u64,
    pub screenshots_bytes: u64,
    pub temp_bytes: u64,
    pub total_overhead_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheCleanupResultView {
    pub freed_bytes: u64,
    pub removed_files: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalTorrentInspectView {
    pub name: String,
    pub infohash: String,
    pub total_size_bytes: u64,
    pub files: Vec<opendepot_p2p::TorrentFileEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WishlistEntryView {
    pub normalized_title: String,
    pub title: String,
    pub cover_url: Option<String>,
    pub steam_app_id: Option<u64>,
    pub added_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameUpdateNoticeView {
    pub source_id: String,
    pub game_id: String,
    pub title: String,
    pub installed_at: String,
    pub latest_source_name: String,
    pub latest_raw_title: String,
    pub latest_upload_date: String,
    pub normalized_title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameNewsItemView {
    pub gid: String,
    pub title: String,
    pub url: String,
    pub author: String,
    pub feed_label: String,
    pub contents: String,
    pub date_unix: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LanPeerView {
    pub node_id: String,
    pub display_name: String,
    pub device_os: String,
    pub lan_addr: String,
    pub shared_games_count: u32,
    pub last_seen_at: String,
    pub is_friend: bool,
    pub is_source_connected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LanConnectResult {
    pub node_id: String,
    pub display_name: String,
    pub added_friend: bool,
    pub added_source: bool,
    pub synced_games: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemHardwareSpecsView {
    pub cpu_brand: String,
    pub cpu_cores: usize,
    pub total_ram_gb: f64,
    pub gpu_name: String,
    pub os_name: String,
    pub os_arch: String,
    pub is_64bit: bool,
    pub max_free_disk_gb: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareCheckItem {
    pub label: String,
    pub required: String,
    pub yours: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareCompatibilityView {
    pub verdict: String,
    pub summary: String,
    pub checks: Vec<HardwareCheckItem>,
    pub specs: SystemHardwareSpecsView,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GameCompletionTimeView {
    pub source: String,
    pub main_hours: Option<f64>,
    pub main_extra_hours: Option<f64>,
    pub completionist_hours: Option<f64>,
    pub sample_count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameUpdateStartResult {
    pub download_id: String,
    pub game_id: String,
    pub previous_version: String,
    pub target_version: String,
    pub saves_backed_up: bool,
    pub mods_paused_count: u32,
    pub paused_mod_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameUpdateProgressEvent {
    pub game_id: String,
    pub stage: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollectionExportResult {
    pub path: String,
    pub collection_name: String,
    pub game_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollectionImportResult {
    pub collection_name: String,
    pub matched_installed: u32,
    pub added_to_wishlist: u32,
    pub total_entries: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutableSafetyReportView {
    pub game_id: String,
    pub exe_path: String,
    pub file_name: String,
    pub file_size_bytes: u64,
    pub sha256: String,
    pub binary_format: String,
    pub risk_level: String,
    pub flags: Vec<String>,
    pub scanned_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SourceReputationView {
    pub source_id: String,
    pub source_name: String,
    pub source_kind: String,
    pub total_releases: usize,
    pub fresh_releases_90d: usize,
    pub healthy_ratio_pct: u8,
    pub avg_seeders: Option<u32>,
    pub last_sync_ok: bool,
    pub trust_score: u8,
    pub badge: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemPowerStatusView {
    pub on_battery: bool,
    pub battery_percent: Option<u8>,
    pub schedule_active_now: bool,
    pub effective_speed_limit_kbps: u64,
    pub after_queue_action: String,
    pub pending_countdown_secs: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PowerActionCountdownEvent {
    pub action: String,
    pub remaining_secs: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoonlightStatusView {
    pub installed: bool,
    pub executable_path: Option<String>,
    pub default_host: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoonlightLaunchResult {
    pub launched: bool,
    pub host: String,
    pub app_name: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeMetricsView {
    pub process_memory_bytes: u64,
    pub process_cpu_percent: f32,
    pub uptime_secs: u64,
    pub sqlite_db_bytes: u64,
    pub sqlite_wal_bytes: u64,
    pub installed_games_count: u32,
    pub catalog_releases_count: u64,
    pub active_downloads_count: u32,
    pub lan_peers_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatabaseOptimizeResult {
    pub before_bytes: u64,
    pub after_bytes: u64,
    pub reclaimed_bytes: u64,
    pub wal_checkpointed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ControllerBatteryView {
    pub id: String,
    pub name: String,
    pub controller_type: String,
    pub battery_percent: Option<u8>,
    pub is_charging: bool,
    pub is_wired: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ActivityFeedItemView {
    pub id: i64,
    pub event_kind: String,
    pub game_id: Option<String>,
    pub game_title: String,
    pub detail: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkDiagnosticsView {
    pub node_id: String,
    pub iroh_online: bool,
    pub nat_mode: String,
    pub relay_url: Option<String>,
    pub lan_discovery_active: bool,
    pub lan_peers_count: u32,
    pub active_swarm_peers: u32,
    pub connected_sources_count: u32,
    pub external_sources_count: u32,
    pub total_downloaded_bytes: u64,
    pub total_uploaded_bytes: u64,
    pub tracker_probe_ok: Option<bool>,
    pub tracker_probe_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkProbeResultView {
    pub iroh_ready: bool,
    pub lan_udp_ready: bool,
    pub udp_tracker_ok: bool,
    pub udp_tracker_ms: Option<u64>,
    pub https_metadata_ok: bool,
    pub https_metadata_ms: Option<u64>,
    pub checked_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WindowChromeInfoView {
    pub platform: String,
    pub custom_controls: bool,
    pub macos_overlay_inset: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlaySessionRecordView {
    pub id: i64,
    pub game_id: String,
    pub game_title: String,
    pub started_at: String,
    pub ended_at: String,
    pub duration_seconds: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GameSessionHistoryView {
    pub sessions: Vec<PlaySessionRecordView>,
    pub total_sessions: u32,
    pub average_session_seconds: u64,
    pub longest_session_seconds: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostExitSyncStatusEvent {
    pub game_id: String,
    pub game_title: String,
    pub saves_synced: bool,
    pub trophies_synced: bool,
    pub conflict_detected: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrayLaunchGameEvent {
    pub source_id: String,
    pub game_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransferOfferView {
    pub offer_id: String,
    pub sender_node_id: String,
    pub sender_name: String,
    pub source_id: String,
    pub game_id: String,
    pub title: String,
    pub version: String,
    pub size_bytes: u64,
    pub cover_url: Option<String>,
    pub received_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SendTransferOfferResult {
    pub offer_id: String,
    pub target_node_id: String,
    pub target_name: String,
    pub game_id: String,
    pub title: String,
}

pub use crate::deep_links::DeepLinkPayloadView;
