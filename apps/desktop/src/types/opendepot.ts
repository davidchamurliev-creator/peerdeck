export type TrustStatus =
  | "verified"
  | "insufficient_quorum"
  | "revoked"
  | "expired"
  | "invalid_signature"
  | "rollback_detected";

export type DownloadState =
  | "queued"
  | "downloading"
  | "verifying"
  | "seeding"
  | "paused"
  | "completed"
  | "error";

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
}

export interface AppSettings {
  install_dir: string;
  seed_after_download: boolean;
  upload_limit_kbps: number;
  unload_webview_on_close: boolean;
  prefer_dht_fallback: boolean;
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
}

export interface ShareInfo {
  active: boolean;
  share_url: string;
  internet_share_code: string;
  iroh_online: boolean;
  lan_ip: string;
  http_port: number;
  p2p_port: number;
  source_id: string;
  shared_games_count: number;
}

export type NavSection =
  | "discover"
  | "library"
  | "downloads"
  | "sources"
  | "settings";
