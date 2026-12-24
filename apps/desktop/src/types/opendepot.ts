export type TrustStatus =
  | "verified"
  | "external"
  | "insufficient_quorum"
  | "revoked"
  | "expired"
  | "invalid_signature"
  | "rollback_detected";

export type DownloadState =
  | "queued"
  | "downloading"
  | "verifying"
  | "installing"
  | "seeding"
  | "paused"
  | "completed"
  | "error";

export type ConnectionType =
  | "lan_direct"
  | "internet_direct"
  | "encrypted_relay"
  | "http_seed";

export interface SourceView {
  source_id: string;
  name: string;
  description: string;
  seq: number;
  expires_at: string;
  https_mirrors: string[];
  dht_public_key: string | null;
  iroh_node_id: string | null;
  quorum_required: number;
  curators_total: number;
  last_synced_at: string | null;
  transport_used: string;
  entry_count: number;
  source_kind?: "peerdeck" | "external_json" | string;
}

export interface StoreGameGroupView {
  normalized_title: string;
  title: string;
  cover_url: string | null;
  hero_url: string | null;
  summary: string | null;
  genres: string[];
  steam_app_id: number | null;
  installed: boolean;
  best_trust_status: TrustStatus;
  option_count: number;
  source_count?: number;
  best_size_bytes: number;
  latest_upload_date: string | null;
  primary_source_id: string;
  primary_game_id: string | null;
  primary_download_key: string | null;
  primary_source_name: string;
  has_instant_play?: boolean;
}

export interface RefreshArtworkResultView {
  scanned: number;
  updated: number;
  remaining_missing: number;
}

export interface StoreSearchPageView {
  total_count: number;
  items: StoreGameGroupView[];
}

export interface StoreSearchParams {
  query?: string;
  sourceId?: string | null;
  genre?: string | null;
  sort?: string;
  limit?: number;
  offset?: number;
  min_size_bytes?: number;
  max_size_bytes?: number;
  controller_only?: boolean;
  trust_filter?: "verified" | "external" | null;
  instantPlayOnly?: boolean;
  instant_play_only?: boolean;
}

export interface DownloadOptionView {
  option_id: string;
  source_id: string;
  source_name: string;
  game_id: string | null;
  download_key: string | null;
  raw_title: string;
  trust_status: TrustStatus;
  protocol: "peerdeck_swarm" | "magnet" | "http";
  uri: string | null;
  uri_index: number;
  file_size_text: string;
  file_size_bytes: number;
  upload_date: string | null;
}

export type StoreReleaseOptionView = DownloadOptionView;

export interface HydratedMetadataView {
  normalized_title: string;
  steam_app_id: number | null;
  resolved_title: string;
  cover_url: string | null;
  hero_url: string | null;
  summary: string | null;
  genres: string[];
  screenshots?: string[];
  release_date?: string | null;
  developer?: string | null;
  metacritic_score?: number | null;
  review_score_percent?: number | null;
  review_summary?: string | null;
  review_count?: number | null;
  controller_support?: string | null;
  protondb_tier?: string | null;
  trailer_url?: string | null;
  min_requirements?: string | null;
  rec_requirements?: string | null;
}

export interface MagnetHealthView {
  uri: string;
  infohash: string;
  seeders: number;
  leechers: number;
  completed: number;
  trackers_responded: number;
}

export interface TorrentFileEntry {
  index: number;
  path: string;
  size_bytes: number;
  is_optional_repack: boolean;
  detected_language: string | null;
  recommended_selected: boolean;
}

export interface LocalTorrentInspectView {
  name: string;
  infohash: string;
  total_size_bytes: number;
  files: TorrentFileEntry[];
}

export interface CompatRunnerInfo {
  id: string;
  name: string;
  kind: string;
  executable_path: string;
  platform: string;
}

export interface BulkSourceImportResult {
  added: number;
  skipped: number;
  failed: string[];
}

export interface DiskSpaceCheckView {
  free_bytes: number;
  required_bytes: number;
  recommended_bytes: number;
  has_enough_space: boolean;
  warning_message: string | null;
  sufficient?: boolean;
  shortfall_bytes?: number;
  headroom_bytes?: number;
  suggested_folder_id?: string | null;
  suggested_folder_label?: string | null;
  suggested_folder_free_bytes?: number | null;
}

export interface CatalogEntryView {
  source_id: string;
  source_name: string;
  game_id: string;
  title: string;
  version: string;
  platform: string;
  summary: string;
  genres: string[];
  license: string;
  cover_url: string | null;
  hero_url?: string | null;
  total_size_bytes: number;
  trust_status: TrustStatus;
  valid_attestations: number;
  required_attestations: number;
  curators: string[];
  revoked: boolean;
  installed: boolean;
}

export interface AttestationView {
  key_id: string;
  curator_label: string;
  checked_at: string;
  checks: string[];
  notes: string | null;
}

export interface GameDetailView extends CatalogEntryView {
  release_date: string;
  executable: string;
  infohash: string;
  web_seeds: string[];
  save_paths: string[];
  attestations: AttestationView[];
  revocation_reason: string | null;
  warnings: string[];
}

export type PlayStatus =
  | ""
  | "playing"
  | "backlog"
  | "completed"
  | "perfect"
  | "dropped";

export interface BatchUpdateGamesParams {
  gameIds: string[];
  addCollection?: string | null;
  removeCollection?: string | null;
  playStatus?: PlayStatus | null;
  favorite?: boolean | null;
}

export interface InstalledGameView {
  source_id: string;
  game_id: string;
  title: string;
  version: string;
  install_path: string;
  size_bytes: number;
  playtime_seconds: number;
  last_played_at: string | null;
  trust_status: TrustStatus;
  revocation_reason: string | null;
  cover_url: string | null;
  hero_url?: string | null;
  platform?: string;
  folder_id?: string | null;
  is_local_share?: boolean;
  trophies_unlocked?: number;
  trophies_total?: number;
  favorite?: boolean;
  collections?: string[];
  play_status?: PlayStatus;
  personal_rating?: number;
  installed_mods_count?: number;
}

export interface DownloadView {
  download_id: string;
  source_id: string;
  game_id: string;
  title: string;
  version: string;
  state: DownloadState;
  progress_percent: number;
  downloaded_bytes: number;
  total_bytes: number;
  download_speed_bps: number;
  upload_speed_bps: number;
  peers: number;
  error_message: string | null;
  connection_type?: ConnectionType;
  target_folder_id?: string | null;
  priority?: number;
}

export type ControllerGlyphStyle = "auto" | "playstation" | "xbox" | "nintendo";

export interface AppSettings {
  install_dir: string;
  seed_after_download: boolean;
  upload_limit_kbps: number;
  download_limit_kbps?: number;
  max_seeding_ratio?: number;
  pause_downloads_while_playing?: boolean;
  steamgriddb_api_key?: string | null;
  autostart_minimized?: boolean;
  unload_webview_on_close: boolean;
  prefer_dht_fallback: boolean;
  auto_capture_souvenirs?: boolean;
  smart_repack_filter?: boolean;
  preferred_repack_languages?: string[];
  ui_language?: string;
  auto_sync_external_sources?: boolean;
  auto_sync_saves_on_exit?: boolean;
  download_schedule?: DownloadScheduleSettings;
  default_moonlight_host?: string;
  controller_glyph_style?: ControllerGlyphStyle;
  gamepad_deadzone?: number;
  gamepad_swap_confirm_cancel?: boolean;
}

export interface SyncResult {
  source_id: string;
  source_name: string;
  seq: number;
  transport_used: string;
  entry_count: number;
  updated: boolean;
  message: string;
}

export interface LaunchResult {
  game_id: string;
  launched: boolean;
  pid: number | null;
  message: string;
}

export interface VerifyResult {
  game_id: string;
  ok: boolean;
  files_checked: number;
  corrupted_files: string[];
  missing_files: string[];
  message: string;
}

export interface DaemonStatus {
  running: boolean;
  tray_active: boolean;
  unload_webview_on_close: boolean;
  dht_nodes: number;
}

export interface FolderScanResult {
  folder_path: string;
  suggested_title: string;
  suggested_game_id: string;
  platform: string;
  total_size_bytes: number;
  file_count: number;
  executables: string[];
}

export interface AddLocalGameRequest {
  folder_path: string;
  title: string;
  game_id: string;
  version: string;
  executable: string;
  genres: string[];
  summary: string;
  auto_fetch_artwork?: boolean;
  cover_url?: string | null;
  hero_url?: string | null;
  steam_app_id?: number | null;
  playtime_seconds?: number | null;
}

export type AddLocalGameInput = AddLocalGameRequest;

export interface UpdateLocalGameRequest {
  game_id: string;
  title: string;
  version: string;
  executable: string;
  genres: string[];
  summary: string;
}

export interface BulkScanGameCandidate {
  folder_path: string;
  suggested_title: string;
  suggested_game_id: string;
  platform: string;
  total_size_bytes: number;
  file_count: number;
  executables: string[];
}

export interface BulkScanResult {
  root_path: string;
  games: BulkScanGameCandidate[];
}

export interface DiscoveredPcGameView {
  title: string;
  folder_path: string;
  executable: string;
  size_bytes: number;
  launcher_hint: string;
  launcher_source?: string;
  steam_app_id?: number | null;
  playtime_seconds?: number | null;
}

export type DiscoveredGameFolderView = DiscoveredPcGameView;

export interface ShareInfo {
  active: boolean;
  share_url: string;
  internet_share_code: string;
  swarm_share_code?: string;
  iroh_online: boolean;
  lan_ip: string;
  http_port: number;
  p2p_port: number;
  source_id: string;
  shared_games_count: number;
}

export interface GameSwarmStatusView {
  source_id: string;
  game_id: string;
  version: string;
  swarm_peers_count: number;
  peer_node_ids: string[];
  self_seeding: boolean;
  local_host_seeding: boolean;
  origin_node_id: string | null;
}

export interface LibraryFolderView {
  folder_id: string;
  label: string;
  path: string;
  is_default: boolean;
  total_bytes: number;
  free_bytes: number;
  peerdeck_bytes: number;
  other_bytes: number;
  game_count: number;
}

export interface GameProperties {
  source_id: string;
  game_id: string;
  title: string;
  version: string;
  summary: string;
  executable: string;
  custom_executable: string | null;
  launch_options: string;
  env_vars: string;
  proton_version: string | null;
  save_folder_path: string;
  notes: string;
  favorite: boolean;
  collections: string[];
  cover_url: string | null;
  hero_url: string | null;
  is_local_share: boolean;
  moonlight_app_name?: string | null;
  play_status?: PlayStatus;
  personal_rating?: number;
}

export type GamePropertiesView = GameProperties;
export type UpdateGamePropertiesRequest = GameProperties;

export interface ArtworkCandidate {
  id: string;
  title: string;
  provider: string;
  cover_url: string;
  hero_url: string | null;
  source_label: string;
}

export interface UploadPeerView {
  peer_id: string;
  display_name: string;
  game_id: string;
  game_title: string;
  connection_type: ConnectionType;
  upload_speed_bps: number;
  uploaded_bytes: number;
}

export interface SaveBackupView {
  backup_id: string;
  game_id: string;
  created_at: string;
  size_bytes: number;
  device_name: string;
  file_count: number;
}

export type SaveDiffStatus = "added" | "modified" | "removed" | "unchanged";

export interface SaveDiffFileView {
  rel_path: string;
  status: SaveDiffStatus;
  backup_size_bytes: number;
  current_size_bytes: number;
}

export interface SaveBackupDiffView {
  game_id: string;
  backup_id: string;
  backup_created_at: string;
  backup_device_name: string;
  backup_files_count: number;
  current_files_count: number;
  backup_total_bytes: number;
  current_total_bytes: number;
  added_count: number;
  modified_count: number;
  removed_count: number;
  unchanged_count: number;
  files: SaveDiffFileView[];
}

export interface SaveConflictView {
  game_id: string;
  game_title?: string;
  local_updated_at: string;
  local_size_bytes: number;
  local_file_count?: number;
  local_blake3?: string;
  remote_updated_at: string;
  remote_size_bytes: number;
  remote_file_count?: number;
  remote_blake3?: string;
  remote_device_name: string;
}

export interface SaveSyncResult {
  game_id: string;
  status: "synced" | "conflict" | "no_changes" | "error";
  message: string;
  conflict: SaveConflictView | null;
  backups: SaveBackupView[];
}

export type TrophyTier = "bronze" | "silver" | "gold" | "platinum";

export interface TrophyView {
  trophy_id: string;
  title: string;
  description: string;
  tier: TrophyTier;
  unlocked: boolean;
  unlocked_at: string | null;
  progress_current: number;
  progress_target: number;
  rarity_percent: number;
  icon_url?: string | null;
  icon_gray_url?: string | null;
  hidden?: boolean;
}

export type TrophyItemView = TrophyView;

export interface GameTrophiesView {
  game_id: string;
  unlocked_count: number;
  total_count: number;
  trophies: TrophyView[];
}

export interface ScreenshotView {
  screenshot_id: string;
  game_id: string;
  file_path: string;
  preview_url: string;
  captured_at: string;
  width: number;
  height: number;
  size_bytes: number;
  caption: string;
}

export interface MediaGalleryItemView {
  id: string;
  game_id: string;
  game_title: string;
  file_path: string;
  file_name: string;
  data_url: string;
  width: number;
  height: number;
  size_bytes: number;
  captured_at: string;
  is_trophy_souvenir: boolean;
  trophy_name: string | null;
}

export interface GameModView {
  mod_id: string;
  name: string;
  version: string;
  author: string;
  description: string;
  size_bytes: number;
  enabled: boolean;
  installed: boolean;
  updated_at: string;
}

export interface InstalledModView {
  source_id: string;
  game_id: string;
  mod_id: string;
  name: string;
  version: string;
  target_subdir: string;
  enabled: boolean;
  install_path: string;
  file_count?: number;
  load_order: number;
}

export interface ModFileConflictView {
  rel_path: string;
  mod_ids: string[];
  mod_names: string[];
  winning_mod_id: string;
  winning_mod_name: string;
}

export interface ModConflictReportView {
  source_id: string;
  game_id: string;
  total_conflicts: number;
  conflicting_mod_ids: string[];
  conflicts: ModFileConflictView[];
}

export interface ModProfileView {
  profile_id: string;
  source_id: string;
  game_id: string;
  name: string;
  enabled_mod_ids: string[];
  mod_order: string[];
  updated_at: string;
}

export interface ChatGameCardView {
  source_id: string;
  game_id: string;
  title: string;
  share_code: string;
  cover_url: string | null;
}

export interface ChatMessageView {
  message_id: string;
  sender_node_id: string;
  recipient_node_id: string;
  sender_display_name: string;
  body: string;
  game_card: ChatGameCardView | null;
  sent_at: string;
  is_self: boolean;
  delivered: boolean;
}

export interface UnreadChatCountsView {
  total: number;
  by_peer: Record<string, number>;
}

export type FriendPresenceStatus = "online" | "playing" | "away" | "offline";

export interface FriendView {
  node_id: string;
  display_name: string;
  share_code: string;
  status: FriendPresenceStatus;
  current_game: string | null;
  last_seen_at: string | null;
  shared_games_count: number;
  connection_type: ConnectionType;
}

export interface CircleMemberView {
  node_id: string;
  display_name: string;
  role: "host" | "member";
  status: FriendPresenceStatus;
  current_game: string | null;
  joined_at: string;
}

export interface PeerdeckCircleView {
  circle_id: string;
  name: string;
  invite_code: string;
  max_members: number;
  members: CircleMemberView[];
}

export interface SocialStateView {
  display_name: string;
  node_id: string;
  friend_code: string;
  friends: FriendView[];
  circle: PeerdeckCircleView | null;
}

export interface PlaySessionView {
  session_id: number;
  source_id: string;
  game_id: string;
  started_at: string;
  ended_at: string;
  duration_seconds: number;
}

export interface DailyPlaytimePointView {
  date: string;
  seconds: number;
}

export interface PlaySessionRecordView {
  id: number;
  game_id: string;
  game_title: string;
  started_at: string;
  ended_at: string;
  duration_seconds: number;
}

export interface GameSessionHistoryView {
  sessions: PlaySessionRecordView[];
  total_sessions: number;
  average_session_seconds: number;
  longest_session_seconds: number;
}

export interface PlaytimeAnalyticsView {
  total_seconds: number;
  last_14_days_seconds: number;
  session_count: number;
  sessions: PlaySessionView[];
  daily: DailyPlaytimePointView[];
}

export interface GameTrophyProgressRow {
  source_id: string;
  game_id: string;
  title: string;
  cover_url: string | null;
  unlocked_count: number;
  total_count: number;
  completion_percent: number;
  bronze_count: number;
  silver_count: number;
  gold_count: number;
  has_platinum: boolean;
  last_unlocked_at: string | null;
}

export interface RecentTrophyUnlockView {
  source_id: string;
  game_id: string;
  game_title: string;
  trophy_id: string;
  title: string;
  description: string;
  tier: TrophyTier | string;
  unlocked_at: string;
  rarity_percent: number;
  icon_url?: string | null;
  hidden?: boolean;
  unlocked?: boolean;
}

export interface TrophyShowcaseView {
  level: number;
  level_progress_percent: number;
  total_points: number;
  total_unlocked: number;
  total_available: number;
  bronze_count: number;
  silver_count: number;
  gold_count: number;
  platinum_count: number;
  games: GameTrophyProgressRow[];
  recent_unlocks: RecentTrophyUnlockView[];
}

export interface FriendTrophySummaryView {
  node_id: string;
  display_name: string;
  reachable: boolean;
  level: number;
  total_points: number;
  total_unlocked: number;
  platinum_count: number;
  gold_count: number;
  silver_count: number;
  bronze_count: number;
}

export interface BackupImportSummaryView {
  sources_restored: number;
  external_sources_restored: number;
  properties_restored: number;
  settings_restored: boolean;
  wishlist_imported?: number;
  external_sources_imported?: number;
}

export type BackupImportSummary = BackupImportSummaryView;
export type PeerdeckBackupImportResult = BackupImportSummaryView;

export interface TopPlayedGameSummaryView {
  source_id: string;
  game_id: string;
  title: string;
  seconds: number;
  sessions: number;
}

export interface GamingActivitySummaryView {
  total_seconds_30d: number;
  sessions_count_30d: number;
  current_streak_days: number;
  longest_streak_days: number;
  top_games: TopPlayedGameSummaryView[];
}

export interface StorageDiagnosticsView {
  cache_bytes: number;
  saves_bytes: number;
  screenshots_bytes: number;
  temp_bytes: number;
  total_overhead_bytes: number;
}

export interface CacheCleanupResultView {
  freed_bytes: number;
  removed_files: number;
}

export interface WishlistEntryView {
  normalized_title: string;
  title: string;
  cover_url: string | null;
  steam_app_id: number | null;
  added_at: string;
}

export interface GameUpdateNoticeView {
  source_id: string;
  game_id: string;
  title: string;
  installed_at: string;
  latest_source_name: string;
  latest_raw_title: string;
  latest_upload_date: string;
  normalized_title: string;
}

export interface GameNewsItemView {
  gid: string;
  title: string;
  url: string;
  author: string;
  feed_label: string;
  contents: string;
  date_unix: number;
}

export type LanConnectMode = "friend" | "source" | "both";

export interface LanPeerView {
  node_id: string;
  display_name: string;
  device_os: string;
  lan_addr: string;
  shared_games_count: number;
  last_seen_at: string;
  is_friend: boolean;
  is_source_connected: boolean;
}

export interface LanConnectResult {
  node_id: string;
  display_name: string;
  added_friend: boolean;
  added_source: boolean;
  synced_games: number;
}

export interface TransferOfferView {
  offer_id: string;
  sender_node_id: string;
  sender_name: string;
  source_id: string;
  game_id: string;
  title: string;
  version: string;
  size_bytes: number;
  cover_url: string | null;
  received_at: string;
}

export interface SendTransferOfferResult {
  offer_id: string;
  target_node_id: string;
  target_name: string;
  game_id: string;
  title: string;
}

export interface SystemHardwareSpecsView {
  cpu_brand: string;
  cpu_cores: number;
  total_ram_gb: number;
  gpu_name: string;
  os_name: string;
  os_arch: string;
  is_64bit: boolean;
  max_free_disk_gb: number;
}

export type HardwareCheckStatus = "pass" | "warn" | "fail" | "unknown";

export type HardwareCompatibilityVerdict =
  | "recommended"
  | "minimum"
  | "below"
  | "unknown";

export interface HardwareCheckItemView {
  label: string;
  required: string;
  yours: string;
  status: HardwareCheckStatus;
}

export interface HardwareCompatibilityView {
  verdict: HardwareCompatibilityVerdict;
  summary: string;
  checks: HardwareCheckItemView[];
  specs: SystemHardwareSpecsView;
}

export interface GameCompletionTimeView {
  source: string;
  main_hours: number | null;
  main_extra_hours: number | null;
  completionist_hours: number | null;
  sample_count: number;
}

export interface GameUpdateStartParams {
  gameId: string;
  downloadUri: string;
  newVersion: string;
  sourceId?: string | null;
  sourceName?: string | null;
  targetDir?: string | null;
  selectedFiles?: number[] | null;
}

export interface GameUpdateStartResult {
  download_id: string;
  game_id: string;
  previous_version: string;
  target_version: string;
  saves_backed_up: boolean;
  mods_paused_count: number;
  paused_mod_ids: string[];
}

export type GameUpdateStage =
  | "backup_saves"
  | "pause_mods"
  | "downloading"
  | "restoring_mods"
  | "completed"
  | "failed";

export interface GameUpdateProgressEvent {
  game_id: string;
  stage: GameUpdateStage;
  message: string;
}

export type DeepLinkKind =
  | "connect_peer"
  | "add_source"
  | "magnet"
  | "torrent_file"
  | "json_source";

export interface DeepLinkPayloadView {
  kind: DeepLinkKind;
  value: string;
  raw: string;
}

export interface CollectionExportResult {
  path: string;
  collection_name: string;
  game_count: number;
}

export interface CollectionImportResult {
  collection_name: string;
  matched_installed: number;
  added_to_wishlist: number;
  total_entries: number;
}

export type SourceReputationBadge =
  | "excellent"
  | "good"
  | "caution"
  | "unverified";

export interface SourceReputationView {
  source_id: string;
  source_name: string;
  source_kind: string;
  total_releases: number;
  fresh_releases_90d: number;
  healthy_ratio_pct: number;
  avg_seeders: number | null;
  last_sync_ok: boolean;
  trust_score: number;
  badge: SourceReputationBadge;
}

export type ExecutableRiskLevel = "clean" | "caution" | "warning";

export interface ExecutableSafetyReportView {
  game_id: string;
  exe_path: string;
  file_name: string;
  file_size_bytes: number;
  sha256: string;
  binary_format: string;
  risk_level: ExecutableRiskLevel;
  flags: string[];
  scanned_at: string;
}

export type AfterQueueAction = "none" | "sleep" | "shutdown";

export interface DownloadScheduleSettings {
  schedule_enabled: boolean;
  start_hour: number;
  end_hour: number;
  off_peak_download_kbps: number;
  pause_on_battery: boolean;
  after_queue_action: AfterQueueAction;
}

export interface SystemPowerStatusView {
  on_battery: boolean;
  battery_percent: number | null;
  schedule_active_now: boolean;
  effective_speed_limit_kbps: number;
  after_queue_action: AfterQueueAction;
  pending_countdown_secs: number | null;
}

export interface PowerActionCountdownEvent {
  action: "sleep" | "shutdown";
  remaining_secs: number;
}

export interface MoonlightStatusView {
  installed: boolean;
  executable_path: string | null;
  default_host: string;
}

export interface MoonlightLaunchResult {
  launched: boolean;
  host: string;
  app_name: string;
  message: string;
}

export interface RuntimeMetricsView {
  process_memory_bytes: number;
  process_cpu_percent: number;
  uptime_secs: number;
  sqlite_db_bytes: number;
  sqlite_wal_bytes: number;
  installed_games_count: number;
  catalog_releases_count: number;
  active_downloads_count: number;
  lan_peers_count: number;
}

export interface DatabaseOptimizeResult {
  before_bytes: number;
  after_bytes: number;
  reclaimed_bytes: number;
  wal_checkpointed: boolean;
}

export type ControllerHardwareType =
  | "dualsense"
  | "dualshock4"
  | "xbox"
  | "generic";

export interface ControllerBatteryView {
  id: string;
  name: string;
  controller_type: ControllerHardwareType;
  battery_percent: number | null;
  is_charging: boolean;
  is_wired: boolean;
}

export type ActivityFeedEventKind =
  | "game_installed"
  | "game_updated"
  | "game_played"
  | "trophy_unlocked"
  | "mod_installed"
  | "friend_added"
  | "lan_transfer_sent";

export interface ActivityFeedItemView {
  id: number;
  event_kind: ActivityFeedEventKind;
  game_id: string | null;
  game_title: string;
  detail: string;
  created_at: string;
}

export type NetworkNatMode =
  | "direct"
  | "nat_relay"
  | "relay_only"
  | "lan_only"
  | "offline";

export interface NetworkDiagnosticsView {
  node_id: string;
  iroh_online: boolean;
  nat_mode: NetworkNatMode;
  relay_url: string | null;
  lan_discovery_active: boolean;
  lan_peers_count: number;
  active_swarm_peers: number;
  connected_sources_count: number;
  external_sources_count: number;
  total_downloaded_bytes: number;
  total_uploaded_bytes: number;
  tracker_probe_ok: boolean | null;
  tracker_probe_ms: number | null;
}

export interface NetworkProbeResultView {
  iroh_ready: boolean;
  lan_udp_ready: boolean;
  udp_tracker_ok: boolean;
  udp_tracker_ms: number | null;
  https_metadata_ok: boolean;
  https_metadata_ms: number | null;
  checked_at: string;
}

export interface WindowChromeInfoView {
  platform: string;
  custom_controls: boolean;
  macos_overlay_inset: boolean;
}

export interface PostExitSyncStatusEvent {
  game_id: string;
  game_title: string;
  saves_synced: boolean;
  trophies_synced: boolean;
  conflict_detected: boolean;
  message: string;
}

export interface TrayLaunchGameEvent {
  source_id: string;
  game_id: string;
}

export type NavSection = "games" | "host";

export type SettingsSection = "storage" | "downloads" | "updates" | "system";

export type PropertiesTab =
  | "general"
  | "artwork"
  | "saves"
  | "trophies"
  | "screenshots"
  | "mods"
  | "notes";
