use chrono::{DateTime, NaiveDate, SecondsFormat, Utc};
use opendepot_spec::{CatalogEntry, ManifestDocument, RevocationList, SourceDocument, TrustSummary};
use rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("store lock poisoned")]
    LockPoisoned,
    #[error("invalid timestamp: {0}")]
    InvalidTimestamp(String),
    #[error("invalid play status: {0}")]
    InvalidPlayStatus(String),
}

pub const VALID_PLAY_STATUSES: &[&str] = &[
    "",
    "playing",
    "backlog",
    "completed",
    "perfect",
    "dropped",
];

pub fn validate_play_status(status: &str) -> Result<String, StoreError> {
    let normalized = status.trim().to_ascii_lowercase();
    if VALID_PLAY_STATUSES.contains(&normalized.as_str()) {
        Ok(normalized)
    } else {
        Err(StoreError::InvalidPlayStatus(status.to_string()))
    }
}

pub fn clamp_personal_rating(rating: u8) -> u8 {
    rating.min(5)
}

pub const INSTANT_PLAY_KEYWORDS: &[&str] = &[
    "portable",
    "pre-installed",
    "preinstalled",
    "pre installed",
    "steamrip",
    "steam rip",
    "insaneramzes",
    "0xdeadc0de",
    "unpacked",
    "no-install",
    "no install",
    "direct play",
    "распакован",
    "портатив",
    "без установк",
];

pub fn is_instant_play_release_title(raw_title: &str) -> bool {
    let lower = raw_title.to_lowercase();
    INSTANT_PLAY_KEYWORDS.iter().any(|kw| lower.contains(kw))
}

fn external_release_is_instant_play(raw_title: &str, source_name: &str) -> bool {
    is_instant_play_release_title(raw_title) || is_instant_play_release_title(source_name)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct SourceSyncState {
    pub max_source_seq: u64,
    pub max_catalog_seq: u64,
    pub max_revocation_seq: u64,
    pub last_synced_at: Option<DateTime<Utc>>,
    pub transport_used: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StoredSource {
    pub source_id: String,
    pub name: String,
    pub description: String,
    pub document: SourceDocument,
    pub sync_state: SourceSyncState,
    pub added_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StoredCatalogEntry {
    pub source_id: String,
    #[serde(flatten)]
    pub entry: CatalogEntry,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstalledGameRecord {
    pub source_id: String,
    pub game_id: String,
    pub version: String,
    pub platform: String,
    pub title: String,
    pub install_path: String,
    pub size_bytes: u64,
    pub playtime_seconds: u64,
    pub last_played_at: Option<DateTime<Utc>>,
    pub installed_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DownloadRecord {
    pub download_id: String,
    pub source_id: String,
    pub game_id: String,
    pub title: String,
    pub version: String,
    pub platform: String,
    pub infohash: String,
    pub state: String,
    pub progress_percent: f64,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub install_path: String,
    pub error_message: Option<String>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LibraryFolderRecord {
    pub folder_id: String,
    pub label: String,
    pub path: String,
    pub is_default: bool,
    pub added_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct GamePropertiesRecord {
    pub source_id: String,
    pub game_id: String,
    #[serde(default)]
    pub launch_args: String,
    #[serde(default, alias = "env_vars")]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub custom_executable: Option<String>,
    #[serde(default)]
    pub custom_cover_path: Option<String>,
    #[serde(default)]
    pub custom_hero_path: Option<String>,
    #[serde(default)]
    pub proton_version: Option<String>,
    #[serde(default)]
    pub save_dir_override: Option<String>,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub collections: Vec<String>,
    #[serde(default, alias = "notes")]
    pub note_markdown: String,
    #[serde(default)]
    pub moonlight_app_name: Option<String>,
    #[serde(default)]
    pub play_status: String,
    #[serde(default)]
    pub personal_rating: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstalledModRecord {
    pub source_id: String,
    pub game_id: String,
    pub mod_id: String,
    pub name: String,
    pub version: String,
    pub target_subdir: String,
    pub enabled: bool,
    pub install_path: String,
    #[serde(default)]
    pub load_order: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModProfileRecord {
    pub profile_id: String,
    pub source_id: String,
    pub game_id: String,
    pub name: String,
    pub enabled_mod_ids: Vec<String>,
    pub mod_order: Vec<String>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SwarmPeerRecord {
    pub source_id: String,
    pub game_id: String,
    pub version: String,
    pub peer_node_id: String,
    pub has_catalog: bool,
    pub has_game: bool,
    pub last_seen_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ExternalSourceRecord {
    pub source_id: String,
    pub name: String,
    pub url: String,
    pub entry_count: usize,
    pub last_synced_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ExternalDownloadRecord {
    pub download_key: String,
    pub source_id: String,
    pub source_name: String,
    pub raw_title: String,
    pub clean_title: String,
    pub normalized_title: String,
    pub file_size_text: String,
    pub file_size_bytes: u64,
    pub uris: Vec<String>,
    pub upload_date: Option<String>,
    pub steam_app_id: Option<u64>,
    pub cover_url: Option<String>,
    pub hero_url: Option<String>,
    pub summary: Option<String>,
    pub genres: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlaySessionRecord {
    pub session_id: i64,
    pub source_id: String,
    pub game_id: String,
    pub started_at: DateTime<Utc>,
    pub ended_at: DateTime<Utc>,
    pub duration_seconds: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GameSessionRecord {
    pub id: i64,
    pub game_id: String,
    pub game_title: String,
    pub started_at: String,
    pub ended_at: String,
    pub duration_seconds: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GameSessionHistorySummary {
    pub sessions: Vec<GameSessionRecord>,
    pub total_sessions: u32,
    pub average_session_seconds: u64,
    pub longest_session_seconds: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DailyPlaytimePoint {
    pub date: String,
    pub seconds: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TopPlayedGameSummary {
    pub source_id: String,
    pub game_id: String,
    pub title: String,
    pub seconds: u64,
    pub sessions: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GamingActivitySummary {
    pub total_seconds_30d: u64,
    pub sessions_count_30d: u32,
    pub current_streak_days: u32,
    pub longest_streak_days: u32,
    pub top_games: Vec<TopPlayedGameSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct CachedGameMetadata {
    pub normalized_title: String,
    pub steam_app_id: Option<u64>,
    pub resolved_title: String,
    pub cover_url: Option<String>,
    pub hero_url: Option<String>,
    pub summary: Option<String>,
    pub genres: Vec<String>,
    pub fetched_at: DateTime<Utc>,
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StoreGroupSummary {
    pub normalized_title: String,
    pub title: String,
    pub cover_url: Option<String>,
    pub hero_url: Option<String>,
    pub summary: Option<String>,
    pub genres: Vec<String>,
    pub steam_app_id: Option<u64>,
    pub option_count: usize,
    #[serde(default)]
    pub source_count: u32,
    pub best_size_bytes: u64,
    pub latest_upload_date: Option<String>,
    pub primary_download_key: String,
    pub primary_source_id: String,
    pub primary_source_name: String,
    #[serde(default)]
    pub has_instant_play: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FeaturedStoreCandidate {
    pub summary: StoreGroupSummary,
    pub distinct_source_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ExternalSearchPage {
    pub total_count: usize,
    pub items: Vec<StoreGroupSummary>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct StoreSearchFilter {
    pub query: Option<String>,
    pub source_id: Option<String>,
    pub genre: Option<String>,
    pub sort: String,
    pub min_size_bytes: Option<u64>,
    pub max_size_bytes: Option<u64>,
    pub controller_only: bool,
    #[serde(default)]
    pub instant_play_only: bool,
    pub limit: usize,
    pub offset: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WishlistEntryRecord {
    pub normalized_title: String,
    pub title: String,
    pub cover_url: Option<String>,
    pub steam_app_id: Option<u64>,
    pub added_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GameUpdateNoticeRecord {
    pub source_id: String,
    pub game_id: String,
    pub title: String,
    pub installed_at: DateTime<Utc>,
    pub latest_source_name: String,
    pub latest_raw_title: String,
    pub latest_upload_date: String,
    pub normalized_title: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ExternalSourceHealthStats {
    pub total_releases: usize,
    pub fresh_releases_90d: usize,
    pub valid_uri_releases: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct NativeSourceHealthStats {
    pub total_releases: usize,
    pub fresh_releases_90d: usize,
    pub verified_releases: usize,
    pub swarm_peers_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ActivityEventRecord {
    pub id: i64,
    pub event_kind: String,
    pub game_id: Option<String>,
    pub game_title: String,
    pub detail: String,
    pub created_at: String,
}

const MAX_ACTIVITY_EVENTS: i64 = 200;
const GAME_PLAYED_DEDUP_MINUTES: i64 = 30;
const MAX_PLAY_SESSIONS: i64 = 1000;

pub struct Store {
    conn: Mutex<Connection>,
    db_path: Option<PathBuf>,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        let store = Self {
            conn: Mutex::new(conn),
            db_path: Some(path.to_path_buf()),
        };
        store.init_schema()?;
        Ok(store)
    }

    pub fn open_in_memory() -> Result<Self, StoreError> {
        let conn = Connection::open_in_memory()?;
        let store = Self {
            conn: Mutex::new(conn),
            db_path: None,
        };
        store.init_schema()?;
        Ok(store)
    }

    pub fn database_file_sizes(&self) -> (u64, u64) {
        let Some(ref path) = self.db_path else {
            return (0, 0);
        };
        let db_bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let mut wal_os = path.as_os_str().to_os_string();
        wal_os.push("-wal");
        let wal_path = PathBuf::from(wal_os);
        let wal_bytes = std::fs::metadata(&wal_path).map(|m| m.len()).unwrap_or(0);
        (db_bytes, wal_bytes)
    }

    pub fn optimize_database(&self) -> Result<(u64, u64), StoreError> {
        let (before_db, before_wal) = self.database_file_sizes();
        let before_total = before_db.saturating_add(before_wal);
        {
            let conn = self.lock_conn()?;
            conn.execute_batch(
                "PRAGMA wal_checkpoint(TRUNCATE);
                PRAGMA optimize;
                VACUUM;
                PRAGMA wal_checkpoint(TRUNCATE);",
            )?;
        }
        let (after_db, after_wal) = self.database_file_sizes();
        let after_total = after_db.saturating_add(after_wal);
        Ok((before_total, after_total))
    }

    pub fn count_installed_games(&self) -> Result<u32, StoreError> {
        let conn = self.lock_conn()?;
        let count: i64 =
            conn.query_row("SELECT COUNT(*) FROM installed_games", [], |row| row.get(0))?;
        Ok(count.max(0) as u32)
    }

    pub fn count_catalog_releases(&self) -> Result<u64, StoreError> {
        let conn = self.lock_conn()?;
        let count: i64 = conn.query_row(
            "SELECT (SELECT COUNT(*) FROM catalog_entries) + (SELECT COUNT(*) FROM external_downloads)",
            [],
            |row| row.get(0),
        )?;
        Ok(i64_to_u64(count))
    }

    fn lock_conn(&self) -> Result<std::sync::MutexGuard<'_, Connection>, StoreError> {
        self.conn.lock().map_err(|_| StoreError::LockPoisoned)
    }

    fn init_schema(&self) -> Result<(), StoreError> {
        let conn = self.lock_conn()?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA temp_store = MEMORY;
            PRAGMA cache_size = -32000;
            PRAGMA busy_timeout = 5000;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS sources (
                source_id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                description TEXT NOT NULL,
                source_json TEXT NOT NULL,
                max_source_seq INTEGER NOT NULL DEFAULT 0,
                max_catalog_seq INTEGER NOT NULL DEFAULT 0,
                max_revocation_seq INTEGER NOT NULL DEFAULT 0,
                last_synced_at TEXT,
                transport_used TEXT,
                added_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS revocations (
                source_id TEXT PRIMARY KEY,
                revocations_json TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS catalog_entries (
                source_id TEXT NOT NULL,
                game_id TEXT NOT NULL,
                version TEXT NOT NULL,
                platform TEXT NOT NULL,
                title TEXT NOT NULL,
                summary TEXT NOT NULL,
                genres_json TEXT NOT NULL,
                license TEXT NOT NULL,
                cover_url TEXT,
                hero_url TEXT,
                total_size_bytes INTEGER NOT NULL,
                manifest_path TEXT NOT NULL,
                manifest_sha256 TEXT NOT NULL,
                trust_summary_json TEXT NOT NULL,
                PRIMARY KEY (source_id, game_id, version, platform)
            );

            CREATE VIRTUAL TABLE IF NOT EXISTS catalog_fts USING fts5(
                source_id UNINDEXED,
                game_id UNINDEXED,
                version UNINDEXED,
                platform UNINDEXED,
                title,
                summary,
                genres
            );

            CREATE TABLE IF NOT EXISTS manifests (
                source_id TEXT NOT NULL,
                game_id TEXT NOT NULL,
                version TEXT NOT NULL,
                platform TEXT NOT NULL,
                manifest_json TEXT NOT NULL,
                PRIMARY KEY (source_id, game_id, version, platform)
            );

            CREATE TABLE IF NOT EXISTS installed_games (
                source_id TEXT NOT NULL,
                game_id TEXT NOT NULL,
                version TEXT NOT NULL,
                platform TEXT NOT NULL,
                title TEXT NOT NULL,
                install_path TEXT NOT NULL,
                size_bytes INTEGER NOT NULL,
                playtime_seconds INTEGER NOT NULL DEFAULT 0,
                last_played_at TEXT,
                installed_at TEXT NOT NULL,
                PRIMARY KEY (source_id, game_id)
            );

            CREATE TABLE IF NOT EXISTS downloads (
                download_id TEXT PRIMARY KEY,
                source_id TEXT NOT NULL,
                game_id TEXT NOT NULL,
                title TEXT NOT NULL,
                version TEXT NOT NULL,
                platform TEXT NOT NULL,
                infohash TEXT NOT NULL,
                state TEXT NOT NULL,
                progress_percent REAL NOT NULL,
                downloaded_bytes INTEGER NOT NULL,
                total_bytes INTEGER NOT NULL,
                install_path TEXT NOT NULL,
                error_message TEXT,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS library_folders (
                folder_id TEXT PRIMARY KEY,
                label TEXT NOT NULL,
                path TEXT NOT NULL UNIQUE,
                is_default INTEGER NOT NULL DEFAULT 0,
                added_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS game_properties (
                source_id TEXT NOT NULL,
                game_id TEXT NOT NULL,
                launch_args TEXT NOT NULL DEFAULT '',
                env_json TEXT NOT NULL DEFAULT '{}',
                custom_executable TEXT,
                custom_cover_path TEXT,
                custom_hero_path TEXT,
                proton_version TEXT,
                save_dir_override TEXT,
                favorite INTEGER NOT NULL DEFAULT 0,
                hidden INTEGER NOT NULL DEFAULT 0,
                collections_json TEXT NOT NULL DEFAULT '[]',
                note_markdown TEXT NOT NULL DEFAULT '',
                moonlight_app_name TEXT,
                play_status TEXT NOT NULL DEFAULT '',
                personal_rating INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (source_id, game_id)
            );

            CREATE TABLE IF NOT EXISTS installed_mods (
                source_id TEXT NOT NULL,
                game_id TEXT NOT NULL,
                mod_id TEXT NOT NULL,
                name TEXT NOT NULL,
                version TEXT NOT NULL,
                target_subdir TEXT NOT NULL,
                enabled INTEGER NOT NULL DEFAULT 1,
                install_path TEXT NOT NULL,
                load_order INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (source_id, game_id, mod_id)
            );

            CREATE TABLE IF NOT EXISTS mod_profiles (
                profile_id TEXT PRIMARY KEY,
                source_id TEXT NOT NULL,
                game_id TEXT NOT NULL,
                name TEXT NOT NULL,
                enabled_mod_ids_json TEXT NOT NULL,
                mod_order_json TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_mod_profiles_game
                ON mod_profiles (source_id, game_id);

            CREATE TABLE IF NOT EXISTS swarm_peers (
                source_id TEXT NOT NULL,
                game_id TEXT NOT NULL,
                version TEXT NOT NULL,
                peer_node_id TEXT NOT NULL,
                has_catalog INTEGER NOT NULL DEFAULT 1,
                has_game INTEGER NOT NULL DEFAULT 0,
                last_seen_at TEXT NOT NULL,
                PRIMARY KEY (source_id, game_id, version, peer_node_id)
            );

            CREATE INDEX IF NOT EXISTS idx_swarm_peers_game
                ON swarm_peers (source_id, game_id, version, has_game, last_seen_at DESC);

            CREATE INDEX IF NOT EXISTS idx_swarm_peers_source
                ON swarm_peers (source_id, last_seen_at DESC);

            CREATE INDEX IF NOT EXISTS idx_swarm_peers_last_seen
                ON swarm_peers (last_seen_at);

            CREATE TABLE IF NOT EXISTS external_sources (
                source_id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                url TEXT NOT NULL,
                entry_count INTEGER NOT NULL DEFAULT 0,
                last_synced_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS external_downloads (
                download_key TEXT PRIMARY KEY,
                source_id TEXT NOT NULL,
                source_name TEXT NOT NULL,
                raw_title TEXT NOT NULL,
                clean_title TEXT NOT NULL,
                normalized_title TEXT NOT NULL,
                file_size_text TEXT NOT NULL,
                file_size_bytes INTEGER NOT NULL DEFAULT 0,
                uris_json TEXT NOT NULL,
                upload_date TEXT,
                steam_app_id INTEGER,
                cover_url TEXT,
                hero_url TEXT,
                summary TEXT,
                genres_json TEXT NOT NULL DEFAULT '[]',
                is_instant_play INTEGER NOT NULL DEFAULT 0,
                FOREIGN KEY (source_id) REFERENCES external_sources(source_id) ON DELETE CASCADE
            );

            CREATE INDEX IF NOT EXISTS idx_ext_dl_source ON external_downloads(source_id);
            CREATE INDEX IF NOT EXISTS idx_ext_dl_norm ON external_downloads(normalized_title);
            CREATE INDEX IF NOT EXISTS idx_ext_dl_upload ON external_downloads(upload_date DESC);
            CREATE INDEX IF NOT EXISTS idx_ext_dl_size ON external_downloads(file_size_bytes);
            CREATE INDEX IF NOT EXISTS idx_ext_dl_source_size ON external_downloads(source_id, file_size_bytes);
            CREATE INDEX IF NOT EXISTS idx_ext_dl_norm_size ON external_downloads(normalized_title, file_size_bytes DESC);

            CREATE VIRTUAL TABLE IF NOT EXISTS external_downloads_fts USING fts5(
                download_key UNINDEXED,
                source_id UNINDEXED,
                clean_title,
                raw_title,
                source_name
            );

            CREATE TABLE IF NOT EXISTS metadata_cache (
                normalized_title TEXT PRIMARY KEY,
                steam_app_id INTEGER,
                resolved_title TEXT NOT NULL,
                cover_url TEXT,
                hero_url TEXT,
                summary TEXT,
                genres_json TEXT NOT NULL DEFAULT '[]',
                fetched_at TEXT NOT NULL,
                screenshots_json TEXT NOT NULL DEFAULT '[]',
                release_date TEXT,
                developer TEXT,
                metacritic_score INTEGER,
                review_score_percent INTEGER,
                review_summary TEXT,
                review_count INTEGER,
                controller_support TEXT,
                trailer_url TEXT,
                min_requirements TEXT,
                rec_requirements TEXT,
                protondb_tier TEXT
            );

            CREATE TABLE IF NOT EXISTS play_sessions (
                session_id INTEGER PRIMARY KEY AUTOINCREMENT,
                source_id TEXT NOT NULL DEFAULT '',
                game_id TEXT NOT NULL,
                game_title TEXT NOT NULL DEFAULT '',
                started_at TEXT NOT NULL,
                ended_at TEXT NOT NULL,
                duration_seconds INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_play_sessions_game ON play_sessions(source_id, game_id, ended_at DESC);
            CREATE INDEX IF NOT EXISTS idx_play_sessions_game_ended ON play_sessions(game_id, ended_at DESC);
            CREATE INDEX IF NOT EXISTS idx_play_sessions_ended ON play_sessions(ended_at DESC);

            CREATE TABLE IF NOT EXISTS wishlist (
                normalized_title TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                cover_url TEXT,
                steam_app_id INTEGER,
                added_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_wishlist_added_at ON wishlist(added_at DESC);

            CREATE TABLE IF NOT EXISTS activity_events (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                event_kind TEXT NOT NULL,
                game_id TEXT,
                game_title TEXT NOT NULL,
                detail TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_activity_events_created_at
                ON activity_events(created_at DESC);",
        )?;
        ensure_column_exists(&conn, "catalog_entries", "hero_url", "TEXT")?;
        ensure_column_exists(&conn, "game_properties", "moonlight_app_name", "TEXT")?;
        ensure_column_exists(
            &conn,
            "game_properties",
            "play_status",
            "TEXT NOT NULL DEFAULT ''",
        )?;
        ensure_column_exists(
            &conn,
            "game_properties",
            "personal_rating",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
        ensure_column_exists(
            &conn,
            "metadata_cache",
            "screenshots_json",
            "TEXT NOT NULL DEFAULT '[]'",
        )?;
        ensure_column_exists(&conn, "metadata_cache", "release_date", "TEXT")?;
        ensure_column_exists(&conn, "metadata_cache", "developer", "TEXT")?;
        ensure_column_exists(&conn, "metadata_cache", "metacritic_score", "INTEGER")?;
        ensure_column_exists(&conn, "metadata_cache", "review_score_percent", "INTEGER")?;
        ensure_column_exists(&conn, "metadata_cache", "review_summary", "TEXT")?;
        ensure_column_exists(&conn, "metadata_cache", "review_count", "INTEGER")?;
        ensure_column_exists(&conn, "metadata_cache", "controller_support", "TEXT")?;
        ensure_column_exists(&conn, "metadata_cache", "trailer_url", "TEXT")?;
        ensure_column_exists(&conn, "metadata_cache", "min_requirements", "TEXT")?;
        ensure_column_exists(&conn, "metadata_cache", "rec_requirements", "TEXT")?;
        ensure_column_exists(&conn, "metadata_cache", "protondb_tier", "TEXT")?;
        ensure_column_exists(
            &conn,
            "play_sessions",
            "game_title",
            "TEXT NOT NULL DEFAULT ''",
        )?;
        ensure_column_exists(
            &conn,
            "installed_mods",
            "load_order",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
        if ensure_column_exists_added(
            &conn,
            "external_downloads",
            "is_instant_play",
            "INTEGER NOT NULL DEFAULT 0",
        )? {
            backfill_external_instant_play(&conn)?;
        }
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_metadata_cache_controller
                ON metadata_cache(normalized_title)
                WHERE controller_support IS NOT NULL AND TRIM(controller_support) != '';
            CREATE INDEX IF NOT EXISTS idx_ext_dl_instant_play
                ON external_downloads(normalized_title)
                WHERE is_instant_play = 1;",
        )?;
        Ok(())
    }

    pub fn upsert_source(&self, doc: &SourceDocument) -> Result<(), StoreError> {
        let conn = self.lock_conn()?;
        let source_json = serde_json::to_string(doc)?;
        let now = Utc::now().to_rfc3339();
        let seq = u64_to_i64(doc.payload.seq);
        conn.execute(
            "INSERT INTO sources (
                source_id, name, description, source_json,
                max_source_seq, max_catalog_seq, max_revocation_seq,
                last_synced_at, transport_used, added_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, 0, 0, NULL, NULL, ?6)
            ON CONFLICT(source_id) DO UPDATE SET
                name = excluded.name,
                description = excluded.description,
                source_json = excluded.source_json,
                max_source_seq = MAX(sources.max_source_seq, excluded.max_source_seq)",
            params![
                doc.payload.source_id,
                doc.payload.name,
                doc.payload.description,
                source_json,
                seq,
                now
            ],
        )?;
        Ok(())
    }

    pub fn list_sources(&self) -> Result<Vec<StoredSource>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT source_id, name, description, source_json,
                    max_source_seq, max_catalog_seq, max_revocation_seq,
                    last_synced_at, transport_used, added_at
             FROM sources
             ORDER BY name COLLATE NOCASE ASC, source_id ASC",
        )?;
        let rows = stmt.query_map([], map_source_row)?;
        let mut result = Vec::new();
        for row in rows {
            result.push(row??);
        }
        Ok(result)
    }

    pub fn get_source(&self, source_id: &str) -> Result<Option<StoredSource>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT source_id, name, description, source_json,
                    max_source_seq, max_catalog_seq, max_revocation_seq,
                    last_synced_at, transport_used, added_at
             FROM sources
             WHERE source_id = ?1",
        )?;
        let row = stmt.query_row(params![source_id], map_source_row).optional()?;
        match row {
            Some(parsed) => Ok(Some(parsed?)),
            None => Ok(None),
        }
    }

    pub fn remove_source(&self, source_id: &str) -> Result<bool, StoreError> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM catalog_fts WHERE source_id = ?1",
            params![source_id],
        )?;
        tx.execute(
            "DELETE FROM catalog_entries WHERE source_id = ?1",
            params![source_id],
        )?;
        tx.execute(
            "DELETE FROM manifests WHERE source_id = ?1",
            params![source_id],
        )?;
        tx.execute(
            "DELETE FROM revocations WHERE source_id = ?1",
            params![source_id],
        )?;
        tx.execute(
            "DELETE FROM swarm_peers WHERE source_id = ?1",
            params![source_id],
        )?;
        let deleted = tx.execute(
            "DELETE FROM sources WHERE source_id = ?1",
            params![source_id],
        )?;
        tx.commit()?;
        Ok(deleted > 0)
    }

    pub fn get_source_state(&self, source_id: &str) -> Result<Option<SourceSyncState>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT max_source_seq, max_catalog_seq, max_revocation_seq,
                    last_synced_at, transport_used
             FROM sources
             WHERE source_id = ?1",
        )?;
        let row = stmt
            .query_row(params![source_id], |row| {
                let max_source_seq: i64 = row.get(0)?;
                let max_catalog_seq: i64 = row.get(1)?;
                let max_revocation_seq: i64 = row.get(2)?;
                let last_synced_at: Option<String> = row.get(3)?;
                let transport_used: Option<String> = row.get(4)?;
                Ok((
                    max_source_seq,
                    max_catalog_seq,
                    max_revocation_seq,
                    last_synced_at,
                    transport_used,
                ))
            })
            .optional()?;
        match row {
            Some((
                max_source_seq,
                max_catalog_seq,
                max_revocation_seq,
                last_synced_at,
                transport_used,
            )) => Ok(Some(SourceSyncState {
                max_source_seq: i64_to_u64(max_source_seq),
                max_catalog_seq: i64_to_u64(max_catalog_seq),
                max_revocation_seq: i64_to_u64(max_revocation_seq),
                last_synced_at: parse_opt_timestamp(last_synced_at)?,
                transport_used,
            })),
            None => Ok(None),
        }
    }

    pub fn update_source_state(
        &self,
        source_id: &str,
        state: &SourceSyncState,
    ) -> Result<bool, StoreError> {
        let conn = self.lock_conn()?;
        let last_synced_at = state.last_synced_at.map(|dt| dt.to_rfc3339());
        let updated = conn.execute(
            "UPDATE sources
             SET max_source_seq = MAX(max_source_seq, ?1),
                 max_catalog_seq = MAX(max_catalog_seq, ?2),
                 max_revocation_seq = MAX(max_revocation_seq, ?3),
                 last_synced_at = ?4,
                 transport_used = ?5
             WHERE source_id = ?6",
            params![
                u64_to_i64(state.max_source_seq),
                u64_to_i64(state.max_catalog_seq),
                u64_to_i64(state.max_revocation_seq),
                last_synced_at,
                state.transport_used,
                source_id
            ],
        )?;
        Ok(updated > 0)
    }

    pub fn save_revocations(
        &self,
        source_id: &str,
        revocations: &RevocationList,
    ) -> Result<(), StoreError> {
        let mut conn = self.lock_conn()?;
        let json = serde_json::to_string(revocations)?;
        let now = Utc::now().to_rfc3339();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO revocations (source_id, revocations_json, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(source_id) DO UPDATE SET
                 revocations_json = excluded.revocations_json,
                 updated_at = excluded.updated_at",
            params![source_id, json, now],
        )?;
        tx.execute(
            "UPDATE sources
             SET max_revocation_seq = MAX(max_revocation_seq, ?1)
             WHERE source_id = ?2",
            params![u64_to_i64(revocations.payload.seq), source_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn get_revocations(&self, source_id: &str) -> Result<Option<RevocationList>, StoreError> {
        let conn = self.lock_conn()?;
        let json: Option<String> = conn
            .query_row(
                "SELECT revocations_json FROM revocations WHERE source_id = ?1",
                params![source_id],
                |row| row.get(0),
            )
            .optional()?;
        match json {
            Some(raw) => Ok(Some(serde_json::from_str(&raw)?)),
            None => Ok(None),
        }
    }

    pub fn save_manifest(&self, manifest: &ManifestDocument) -> Result<(), StoreError> {
        let conn = self.lock_conn()?;
        let json = serde_json::to_string(manifest)?;
        conn.execute(
            "INSERT INTO manifests (source_id, game_id, version, platform, manifest_json)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(source_id, game_id, version, platform) DO UPDATE SET
                 manifest_json = excluded.manifest_json",
            params![
                manifest.payload.source_id,
                manifest.payload.game_id,
                manifest.payload.version,
                manifest.payload.platform,
                json
            ],
        )?;
        Ok(())
    }

    pub fn get_manifest(
        &self,
        source_id: &str,
        game_id: &str,
        version: &str,
        platform: &str,
    ) -> Result<Option<ManifestDocument>, StoreError> {
        let conn = self.lock_conn()?;
        let json: Option<String> = conn
            .query_row(
                "SELECT manifest_json
                 FROM manifests
                 WHERE source_id = ?1 AND game_id = ?2 AND version = ?3 AND platform = ?4",
                params![source_id, game_id, version, platform],
                |row| row.get(0),
            )
            .optional()?;
        match json {
            Some(raw) => Ok(Some(serde_json::from_str(&raw)?)),
            None => Ok(None),
        }
    }

    pub fn replace_catalog_entries(
        &self,
        source_id: &str,
        entries: &[CatalogEntry],
    ) -> Result<(), StoreError> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM catalog_entries WHERE source_id = ?1",
            params![source_id],
        )?;
        tx.execute(
            "DELETE FROM catalog_fts WHERE source_id = ?1",
            params![source_id],
        )?;
        {
            let mut insert_entry = tx.prepare(
                "INSERT INTO catalog_entries (
                    source_id, game_id, version, platform, title, summary,
                    genres_json, license, cover_url, hero_url, total_size_bytes,
                    manifest_path, manifest_sha256, trust_summary_json
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            )?;
            let mut insert_fts = tx.prepare(
                "INSERT INTO catalog_fts (
                    source_id, game_id, version, platform, title, summary, genres
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for entry in entries {
                let genres_json = serde_json::to_string(&entry.genres)?;
                let trust_summary_json = serde_json::to_string(&entry.trust_summary)?;
                let genres_text = entry.genres.join(" ");
                insert_entry.execute(params![
                    source_id,
                    entry.game_id,
                    entry.version,
                    entry.platform,
                    entry.title,
                    entry.summary,
                    genres_json,
                    entry.license,
                    entry.cover_url,
                    entry.hero_url,
                    u64_to_i64(entry.total_size_bytes),
                    entry.manifest_path,
                    entry.manifest_sha256,
                    trust_summary_json
                ])?;
                insert_fts.execute(params![
                    source_id,
                    entry.game_id,
                    entry.version,
                    entry.platform,
                    entry.title,
                    entry.summary,
                    genres_text
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn search_catalog(
        &self,
        query: &str,
        source_id: Option<&str>,
        genre: Option<&str>,
    ) -> Result<Vec<StoredCatalogEntry>, StoreError> {
        let conn = self.lock_conn()?;
        let trimmed = query.trim();
        let mut results = if trimmed.is_empty() {
            let mut stmt = conn.prepare(
                "SELECT source_id, game_id, version, platform, title, summary,
                        genres_json, license, cover_url, hero_url, total_size_bytes,
                        manifest_path, manifest_sha256, trust_summary_json
                 FROM catalog_entries
                 WHERE (?1 IS NULL OR source_id = ?1)
                 ORDER BY title COLLATE NOCASE ASC, game_id ASC, version DESC",
            )?;
            let rows = stmt.query_map(params![source_id], map_catalog_row)?;
            collect_rows(rows)?
        } else {
            let use_like = contains_special_search_chars(trimmed);
            if !use_like {
                if let Some(fts_query) = build_fts5_prefix_query(trimmed) {
                    let fts_attempt = run_fts5_query(&conn, &fts_query, source_id);
                    match fts_attempt {
                        Ok(items) => items,
                        Err(_) => run_like_query(&conn, trimmed, source_id)?,
                    }
                } else {
                    run_like_query(&conn, trimmed, source_id)?
                }
            } else {
                run_like_query(&conn, trimmed, source_id)?
            }
        };

        if let Some(target_genre) = genre.map(str::trim).filter(|g| !g.is_empty()) {
            results.retain(|item| {
                item.entry
                    .genres
                    .iter()
                    .any(|g| g.eq_ignore_ascii_case(target_genre))
            });
        }

        Ok(results)
    }

    pub fn upsert_installed_game(&self, record: &InstalledGameRecord) -> Result<(), StoreError> {
        let conn = self.lock_conn()?;
        let last_played_at = record.last_played_at.map(|dt| dt.to_rfc3339());
        let installed_at = record.installed_at.to_rfc3339();
        conn.execute(
            "INSERT INTO installed_games (
                source_id, game_id, version, platform, title,
                install_path, size_bytes, playtime_seconds,
                last_played_at, installed_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
            ON CONFLICT(source_id, game_id) DO UPDATE SET
                version = excluded.version,
                platform = excluded.platform,
                title = excluded.title,
                install_path = excluded.install_path,
                size_bytes = excluded.size_bytes,
                playtime_seconds = excluded.playtime_seconds,
                last_played_at = excluded.last_played_at,
                installed_at = excluded.installed_at",
            params![
                record.source_id,
                record.game_id,
                record.version,
                record.platform,
                record.title,
                record.install_path,
                u64_to_i64(record.size_bytes),
                u64_to_i64(record.playtime_seconds),
                last_played_at,
                installed_at
            ],
        )?;
        Ok(())
    }

    pub fn list_installed_games(&self) -> Result<Vec<InstalledGameRecord>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT source_id, game_id, version, platform, title,
                    install_path, size_bytes, playtime_seconds,
                    last_played_at, installed_at
             FROM installed_games
             ORDER BY title COLLATE NOCASE ASC, game_id ASC",
        )?;
        let rows = stmt.query_map([], map_installed_game_row)?;
        collect_rows(rows)
    }

    pub fn get_installed_game(
        &self,
        source_id: &str,
        game_id: &str,
    ) -> Result<Option<InstalledGameRecord>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT source_id, game_id, version, platform, title,
                    install_path, size_bytes, playtime_seconds,
                    last_played_at, installed_at
             FROM installed_games
             WHERE source_id = ?1 AND game_id = ?2",
        )?;
        let row = stmt
            .query_row(params![source_id, game_id], map_installed_game_row)
            .optional()?;
        match row {
            Some(parsed) => Ok(Some(parsed?)),
            None => Ok(None),
        }
    }

    pub fn add_playtime(
        &self,
        source_id: &str,
        game_id: &str,
        delta_seconds: u64,
        played_at: DateTime<Utc>,
    ) -> Result<bool, StoreError> {
        let conn = self.lock_conn()?;
        let updated = conn.execute(
            "UPDATE installed_games
             SET playtime_seconds = playtime_seconds + ?1,
                 last_played_at = ?2
             WHERE source_id = ?3 AND game_id = ?4",
            params![
                u64_to_i64(delta_seconds),
                played_at.to_rfc3339(),
                source_id,
                game_id
            ],
        )?;
        Ok(updated > 0)
    }

    pub fn update_installed_game_path(
        &self,
        source_id: &str,
        game_id: &str,
        new_path: &str,
    ) -> Result<bool, StoreError> {
        let conn = self.lock_conn()?;
        let updated = conn.execute(
            "UPDATE installed_games
             SET install_path = ?1
             WHERE source_id = ?2 AND game_id = ?3",
            params![new_path, source_id, game_id],
        )?;
        Ok(updated > 0)
    }

    pub fn remove_installed_game(
        &self,
        source_id: &str,
        game_id: &str,
    ) -> Result<bool, StoreError> {
        let conn = self.lock_conn()?;
        let deleted = conn.execute(
            "DELETE FROM installed_games WHERE source_id = ?1 AND game_id = ?2",
            params![source_id, game_id],
        )?;
        Ok(deleted > 0)
    }

    pub fn upsert_download(&self, record: &DownloadRecord) -> Result<(), StoreError> {
        let conn = self.lock_conn()?;
        let updated_at = record.updated_at.to_rfc3339();
        conn.execute(
            "INSERT INTO downloads (
                download_id, source_id, game_id, title, version, platform,
                infohash, state, progress_percent, downloaded_bytes,
                total_bytes, install_path, error_message, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
            ON CONFLICT(download_id) DO UPDATE SET
                source_id = excluded.source_id,
                game_id = excluded.game_id,
                title = excluded.title,
                version = excluded.version,
                platform = excluded.platform,
                infohash = excluded.infohash,
                state = excluded.state,
                progress_percent = excluded.progress_percent,
                downloaded_bytes = excluded.downloaded_bytes,
                total_bytes = excluded.total_bytes,
                install_path = excluded.install_path,
                error_message = excluded.error_message,
                updated_at = excluded.updated_at",
            params![
                record.download_id,
                record.source_id,
                record.game_id,
                record.title,
                record.version,
                record.platform,
                record.infohash,
                record.state,
                record.progress_percent,
                u64_to_i64(record.downloaded_bytes),
                u64_to_i64(record.total_bytes),
                record.install_path,
                record.error_message,
                updated_at
            ],
        )?;
        Ok(())
    }

    pub fn list_downloads(&self) -> Result<Vec<DownloadRecord>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT download_id, source_id, game_id, title, version, platform,
                    infohash, state, progress_percent, downloaded_bytes,
                    total_bytes, install_path, error_message, updated_at
             FROM downloads
             ORDER BY updated_at DESC, download_id ASC",
        )?;
        let rows = stmt.query_map([], map_download_row)?;
        collect_rows(rows)
    }

    pub fn get_download(&self, download_id: &str) -> Result<Option<DownloadRecord>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT download_id, source_id, game_id, title, version, platform,
                    infohash, state, progress_percent, downloaded_bytes,
                    total_bytes, install_path, error_message, updated_at
             FROM downloads
             WHERE download_id = ?1",
        )?;
        let row = stmt
            .query_row(params![download_id], map_download_row)
            .optional()?;
        match row {
            Some(parsed) => Ok(Some(parsed?)),
            None => Ok(None),
        }
    }

    pub fn remove_download(&self, download_id: &str) -> Result<bool, StoreError> {
        let conn = self.lock_conn()?;
        let deleted = conn.execute(
            "DELETE FROM downloads WHERE download_id = ?1",
            params![download_id],
        )?;
        Ok(deleted > 0)
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>, StoreError> {
        let conn = self.lock_conn()?;
        let val = conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()?;
        Ok(val)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), StoreError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn upsert_library_folder(&self, record: &LibraryFolderRecord) -> Result<(), StoreError> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;
        if record.is_default {
            tx.execute(
                "UPDATE library_folders SET is_default = 0 WHERE folder_id != ?1",
                params![record.folder_id],
            )?;
        }
        tx.execute(
            "INSERT INTO library_folders (folder_id, label, path, is_default, added_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(folder_id) DO UPDATE SET
                 label = excluded.label,
                 path = excluded.path,
                 is_default = excluded.is_default",
            params![
                record.folder_id,
                record.label,
                record.path,
                bool_to_i64(record.is_default),
                record.added_at.to_rfc3339()
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn list_library_folders(&self) -> Result<Vec<LibraryFolderRecord>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT folder_id, label, path, is_default, added_at
             FROM library_folders
             ORDER BY is_default DESC, label COLLATE NOCASE ASC, folder_id ASC",
        )?;
        let rows = stmt.query_map([], map_library_folder_row)?;
        collect_rows(rows)
    }

    pub fn remove_library_folder(&self, folder_id: &str) -> Result<bool, StoreError> {
        let conn = self.lock_conn()?;
        let deleted = conn.execute(
            "DELETE FROM library_folders WHERE folder_id = ?1",
            params![folder_id],
        )?;
        Ok(deleted > 0)
    }

    pub fn set_default_library_folder(&self, folder_id: &str) -> Result<bool, StoreError> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;
        let exists: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM library_folders WHERE folder_id = ?1",
                params![folder_id],
                |row| row.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Ok(false);
        }
        tx.execute("UPDATE library_folders SET is_default = 0", [])?;
        tx.execute(
            "UPDATE library_folders SET is_default = 1 WHERE folder_id = ?1",
            params![folder_id],
        )?;
        tx.commit()?;
        Ok(true)
    }

    pub fn upsert_game_properties(&self, record: &GamePropertiesRecord) -> Result<(), StoreError> {
        let play_status = validate_play_status(&record.play_status)?;
        let personal_rating = i64::from(clamp_personal_rating(record.personal_rating));
        let conn = self.lock_conn()?;
        let env_json = serde_json::to_string(&record.env)?;
        let collections_json = serde_json::to_string(&record.collections)?;
        conn.execute(
            "INSERT INTO game_properties (
                source_id, game_id, launch_args, env_json, custom_executable,
                custom_cover_path, custom_hero_path, proton_version, save_dir_override,
                favorite, hidden, collections_json, note_markdown, moonlight_app_name,
                play_status, personal_rating
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
            ON CONFLICT(source_id, game_id) DO UPDATE SET
                launch_args = excluded.launch_args,
                env_json = excluded.env_json,
                custom_executable = excluded.custom_executable,
                custom_cover_path = excluded.custom_cover_path,
                custom_hero_path = excluded.custom_hero_path,
                proton_version = excluded.proton_version,
                save_dir_override = excluded.save_dir_override,
                favorite = excluded.favorite,
                hidden = excluded.hidden,
                collections_json = excluded.collections_json,
                note_markdown = excluded.note_markdown,
                moonlight_app_name = excluded.moonlight_app_name,
                play_status = excluded.play_status,
                personal_rating = excluded.personal_rating",
            params![
                record.source_id,
                record.game_id,
                record.launch_args,
                env_json,
                record.custom_executable,
                record.custom_cover_path,
                record.custom_hero_path,
                record.proton_version,
                record.save_dir_override,
                bool_to_i64(record.favorite),
                bool_to_i64(record.hidden),
                collections_json,
                record.note_markdown,
                record.moonlight_app_name,
                play_status,
                personal_rating
            ],
        )?;
        Ok(())
    }

    pub fn get_game_properties(
        &self,
        source_id: &str,
        game_id: &str,
    ) -> Result<Option<GamePropertiesRecord>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT source_id, game_id, launch_args, env_json, custom_executable,
                    custom_cover_path, custom_hero_path, proton_version, save_dir_override,
                    favorite, hidden, collections_json, note_markdown, moonlight_app_name,
                    play_status, personal_rating
             FROM game_properties
             WHERE source_id = ?1 AND game_id = ?2",
        )?;
        let row = stmt
            .query_row(params![source_id, game_id], map_game_properties_row)
            .optional()?;
        match row {
            Some(parsed) => Ok(Some(parsed?)),
            None => Ok(None),
        }
    }

    pub fn list_all_game_properties(&self) -> Result<Vec<GamePropertiesRecord>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT source_id, game_id, launch_args, env_json, custom_executable,
                    custom_cover_path, custom_hero_path, proton_version, save_dir_override,
                    favorite, hidden, collections_json, note_markdown, moonlight_app_name,
                    play_status, personal_rating
             FROM game_properties
             ORDER BY source_id ASC, game_id ASC",
        )?;
        let rows = stmt.query_map([], map_game_properties_row)?;
        collect_rows(rows)
    }

    pub fn upsert_installed_mod(&self, record: &InstalledModRecord) -> Result<(), StoreError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO installed_mods (
                source_id, game_id, mod_id, name, version,
                target_subdir, enabled, install_path, load_order
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
            ON CONFLICT(source_id, game_id, mod_id) DO UPDATE SET
                name = excluded.name,
                version = excluded.version,
                target_subdir = excluded.target_subdir,
                enabled = excluded.enabled,
                install_path = excluded.install_path,
                load_order = excluded.load_order",
            params![
                record.source_id,
                record.game_id,
                record.mod_id,
                record.name,
                record.version,
                record.target_subdir,
                bool_to_i64(record.enabled),
                record.install_path,
                i64::from(record.load_order)
            ],
        )?;
        Ok(())
    }

    pub fn list_installed_mods(
        &self,
        source_id: &str,
        game_id: &str,
    ) -> Result<Vec<InstalledModRecord>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT source_id, game_id, mod_id, name, version,
                    target_subdir, enabled, install_path, load_order
             FROM installed_mods
             WHERE source_id = ?1 AND game_id = ?2
             ORDER BY load_order ASC, LOWER(name) ASC, mod_id ASC",
        )?;
        let rows = stmt.query_map(params![source_id, game_id], map_installed_mod_row)?;
        collect_rows(rows)
    }

    pub fn update_installed_mod_order(
        &self,
        source_id: &str,
        game_id: &str,
        ordered_mod_ids: &[String],
    ) -> Result<(), StoreError> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "UPDATE installed_mods
                 SET load_order = ?1
                 WHERE source_id = ?2 AND game_id = ?3 AND mod_id = ?4",
            )?;
            for (idx, mod_id) in ordered_mod_ids.iter().enumerate() {
                let order = i32::try_from(idx).unwrap_or(i32::MAX);
                stmt.execute(params![i64::from(order), source_id, game_id, mod_id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn list_mod_profiles(
        &self,
        source_id: &str,
        game_id: &str,
    ) -> Result<Vec<ModProfileRecord>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT profile_id, source_id, game_id, name,
                    enabled_mod_ids_json, mod_order_json, updated_at
             FROM mod_profiles
             WHERE source_id = ?1 AND game_id = ?2
             ORDER BY LOWER(name) ASC, profile_id ASC",
        )?;
        let rows = stmt.query_map(params![source_id, game_id], map_mod_profile_row)?;
        collect_rows(rows)
    }

    pub fn upsert_mod_profile(&self, record: &ModProfileRecord) -> Result<(), StoreError> {
        let conn = self.lock_conn()?;
        let enabled_json = serde_json::to_string(&record.enabled_mod_ids)?;
        let order_json = serde_json::to_string(&record.mod_order)?;
        let updated_at = format_sortable_timestamp(record.updated_at);
        conn.execute(
            "INSERT INTO mod_profiles (
                profile_id, source_id, game_id, name,
                enabled_mod_ids_json, mod_order_json, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ON CONFLICT(profile_id) DO UPDATE SET
                source_id = excluded.source_id,
                game_id = excluded.game_id,
                name = excluded.name,
                enabled_mod_ids_json = excluded.enabled_mod_ids_json,
                mod_order_json = excluded.mod_order_json,
                updated_at = excluded.updated_at",
            params![
                record.profile_id,
                record.source_id,
                record.game_id,
                record.name,
                enabled_json,
                order_json,
                updated_at
            ],
        )?;
        Ok(())
    }

    pub fn get_mod_profile(
        &self,
        source_id: &str,
        game_id: &str,
        profile_id: &str,
    ) -> Result<Option<ModProfileRecord>, StoreError> {
        let conn = self.lock_conn()?;
        let row = conn
            .query_row(
                "SELECT profile_id, source_id, game_id, name,
                        enabled_mod_ids_json, mod_order_json, updated_at
                 FROM mod_profiles
                 WHERE source_id = ?1 AND game_id = ?2 AND profile_id = ?3",
                params![source_id, game_id, profile_id],
                map_mod_profile_row,
            )
            .optional()?;
        match row {
            Some(parsed) => Ok(Some(parsed?)),
            None => Ok(None),
        }
    }

    pub fn delete_mod_profile(
        &self,
        source_id: &str,
        game_id: &str,
        profile_id: &str,
    ) -> Result<bool, StoreError> {
        let conn = self.lock_conn()?;
        let deleted = conn.execute(
            "DELETE FROM mod_profiles
             WHERE source_id = ?1 AND game_id = ?2 AND profile_id = ?3",
            params![source_id, game_id, profile_id],
        )?;
        Ok(deleted > 0)
    }

    pub fn count_installed_mods_by_game(
        &self,
    ) -> Result<BTreeMap<(String, String), u32>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT source_id, game_id, COUNT(*)
             FROM installed_mods
             GROUP BY source_id, game_id",
        )?;
        let rows = stmt.query_map([], |row| {
            let source_id: String = row.get(0)?;
            let game_id: String = row.get(1)?;
            let count: i64 = row.get(2)?;
            Ok(((source_id, game_id), count.max(0) as u32))
        })?;
        let mut counts = BTreeMap::new();
        for row in rows {
            let (key, count) = row?;
            counts.insert(key, count);
        }
        Ok(counts)
    }

    pub fn set_mod_enabled(
        &self,
        source_id: &str,
        game_id: &str,
        mod_id: &str,
        enabled: bool,
    ) -> Result<bool, StoreError> {
        let conn = self.lock_conn()?;
        let updated = conn.execute(
            "UPDATE installed_mods
             SET enabled = ?1
             WHERE source_id = ?2 AND game_id = ?3 AND mod_id = ?4",
            params![bool_to_i64(enabled), source_id, game_id, mod_id],
        )?;
        Ok(updated > 0)
    }

    pub fn remove_installed_mod(
        &self,
        source_id: &str,
        game_id: &str,
        mod_id: &str,
    ) -> Result<bool, StoreError> {
        let conn = self.lock_conn()?;
        let deleted = conn.execute(
            "DELETE FROM installed_mods
             WHERE source_id = ?1 AND game_id = ?2 AND mod_id = ?3",
            params![source_id, game_id, mod_id],
        )?;
        Ok(deleted > 0)
    }

    pub fn upsert_swarm_peer(&self, record: &SwarmPeerRecord) -> Result<(), StoreError> {
        let conn = self.lock_conn()?;
        let last_seen_at = format_sortable_timestamp(record.last_seen_at);
        conn.execute(
            "INSERT INTO swarm_peers (
                source_id, game_id, version, peer_node_id,
                has_catalog, has_game, last_seen_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ON CONFLICT(source_id, game_id, version, peer_node_id) DO UPDATE SET
                has_catalog = excluded.has_catalog,
                has_game = excluded.has_game,
                last_seen_at = excluded.last_seen_at",
            params![
                record.source_id,
                record.game_id,
                record.version,
                record.peer_node_id,
                bool_to_i64(record.has_catalog),
                bool_to_i64(record.has_game),
                last_seen_at
            ],
        )?;
        Ok(())
    }

    pub fn list_swarm_peers_for_game(
        &self,
        source_id: &str,
        game_id: &str,
        version: &str,
    ) -> Result<Vec<SwarmPeerRecord>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT source_id, game_id, version, peer_node_id,
                    has_catalog, has_game, last_seen_at
             FROM swarm_peers
             WHERE source_id = ?1 AND game_id = ?2 AND version = ?3 AND has_game = 1
             ORDER BY last_seen_at DESC, peer_node_id ASC
             LIMIT 64",
        )?;
        let rows = stmt.query_map(params![source_id, game_id, version], map_swarm_peer_row)?;
        collect_rows(rows)
    }

    pub fn list_swarm_peers_for_source(
        &self,
        source_id: &str,
    ) -> Result<Vec<SwarmPeerRecord>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT source_id, '' AS game_id, '' AS version, peer_node_id,
                    MAX(has_catalog) AS has_catalog,
                    MAX(has_game) AS has_game,
                    MAX(last_seen_at) AS last_seen_at
             FROM swarm_peers
             WHERE source_id = ?1 AND (has_catalog = 1 OR has_game = 1)
             GROUP BY source_id, peer_node_id
             ORDER BY MAX(last_seen_at) DESC, peer_node_id ASC
             LIMIT 64",
        )?;
        let rows = stmt.query_map(params![source_id], map_swarm_peer_row)?;
        collect_rows(rows)
    }

    pub fn count_swarm_peers_for_game(
        &self,
        source_id: &str,
        game_id: &str,
        version: &str,
    ) -> Result<usize, StoreError> {
        let conn = self.lock_conn()?;
        let count: i64 = conn.query_row(
            "SELECT COUNT(*)
             FROM swarm_peers
             WHERE source_id = ?1 AND game_id = ?2 AND version = ?3 AND has_game = 1",
            params![source_id, game_id, version],
            |row| row.get(0),
        )?;
        Ok(usize::try_from(count).unwrap_or(0))
    }

    pub fn remove_swarm_peer(
        &self,
        source_id: &str,
        game_id: &str,
        version: &str,
        peer_node_id: &str,
    ) -> Result<(), StoreError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "DELETE FROM swarm_peers
             WHERE source_id = ?1 AND game_id = ?2 AND version = ?3 AND peer_node_id = ?4",
            params![source_id, game_id, version, peer_node_id],
        )?;
        Ok(())
    }

    pub fn prune_stale_swarm_peers(&self, older_than: DateTime<Utc>) -> Result<usize, StoreError> {
        let conn = self.lock_conn()?;
        let cutoff = format_sortable_timestamp(older_than);
        let deleted = conn.execute(
            "DELETE FROM swarm_peers WHERE last_seen_at < ?1",
            params![cutoff],
        )?;
        Ok(deleted)
    }

    pub fn upsert_external_source(&self, record: &ExternalSourceRecord) -> Result<(), StoreError> {
        let conn = self.lock_conn()?;
        let last_synced_at = format_sortable_timestamp(record.last_synced_at);
        conn.execute(
            "INSERT INTO external_sources (
                source_id, name, url, entry_count, last_synced_at
            ) VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT(source_id) DO UPDATE SET
                name = excluded.name,
                url = excluded.url,
                entry_count = excluded.entry_count,
                last_synced_at = excluded.last_synced_at",
            params![
                record.source_id,
                record.name,
                record.url,
                u64_to_i64(record.entry_count as u64),
                last_synced_at
            ],
        )?;
        Ok(())
    }

    pub fn list_external_sources(&self) -> Result<Vec<ExternalSourceRecord>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT source_id, name, url, entry_count, last_synced_at
             FROM external_sources
             ORDER BY name COLLATE NOCASE ASC, source_id ASC",
        )?;
        let rows = stmt.query_map([], map_external_source_row)?;
        collect_rows(rows)
    }

    pub fn get_external_source(
        &self,
        source_id: &str,
    ) -> Result<Option<ExternalSourceRecord>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT source_id, name, url, entry_count, last_synced_at
             FROM external_sources
             WHERE source_id = ?1",
        )?;
        let row = stmt
            .query_row(params![source_id], map_external_source_row)
            .optional()?;
        match row {
            Some(parsed) => Ok(Some(parsed?)),
            None => Ok(None),
        }
    }

    pub fn remove_external_source(&self, source_id: &str) -> Result<(), StoreError> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM external_downloads_fts WHERE source_id = ?1",
            params![source_id],
        )?;
        tx.execute(
            "DELETE FROM external_downloads WHERE source_id = ?1",
            params![source_id],
        )?;
        tx.execute(
            "DELETE FROM external_sources WHERE source_id = ?1",
            params![source_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn replace_external_downloads(
        &self,
        source_id: &str,
        entries: &[ExternalDownloadRecord],
    ) -> Result<usize, StoreError> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM external_downloads_fts WHERE source_id = ?1",
            params![source_id],
        )?;
        tx.execute(
            "DELETE FROM external_downloads WHERE source_id = ?1",
            params![source_id],
        )?;

        let mut inserted = 0usize;
        {
            let mut insert_dl = tx.prepare(
                "INSERT INTO external_downloads (
                    download_key, source_id, source_name, raw_title, clean_title,
                    normalized_title, file_size_text, file_size_bytes, uris_json,
                    upload_date, steam_app_id, cover_url, hero_url, summary, genres_json,
                    is_instant_play
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
                ON CONFLICT(download_key) DO UPDATE SET
                    source_id = excluded.source_id,
                    source_name = excluded.source_name,
                    raw_title = excluded.raw_title,
                    clean_title = excluded.clean_title,
                    normalized_title = excluded.normalized_title,
                    file_size_text = excluded.file_size_text,
                    file_size_bytes = excluded.file_size_bytes,
                    uris_json = excluded.uris_json,
                    upload_date = excluded.upload_date,
                    steam_app_id = excluded.steam_app_id,
                    cover_url = excluded.cover_url,
                    hero_url = excluded.hero_url,
                    summary = excluded.summary,
                    genres_json = excluded.genres_json,
                    is_instant_play = excluded.is_instant_play",
            )?;
            let mut insert_fts = tx.prepare(
                "INSERT INTO external_downloads_fts (
                    download_key, source_id, clean_title, raw_title, source_name
                ) VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;

            let mut seen_keys = HashSet::with_capacity(entries.len());
            for entry in entries {
                if !seen_keys.insert(entry.download_key.as_str()) {
                    continue;
                }
                let uris_json = serde_json::to_string(&entry.uris)?;
                let genres_json = if entry.genres.is_empty() {
                    "[]".to_string()
                } else {
                    serde_json::to_string(&entry.genres)?
                };
                let is_instant_play = if external_release_is_instant_play(
                    &entry.raw_title,
                    &entry.source_name,
                ) {
                    1i64
                } else {
                    0i64
                };
                insert_dl.execute(params![
                    entry.download_key,
                    source_id,
                    entry.source_name,
                    entry.raw_title,
                    entry.clean_title,
                    entry.normalized_title,
                    entry.file_size_text,
                    u64_to_i64(entry.file_size_bytes),
                    uris_json,
                    entry.upload_date,
                    entry.steam_app_id.map(u64_to_i64),
                    entry.cover_url,
                    entry.hero_url,
                    entry.summary,
                    genres_json,
                    is_instant_play
                ])?;
                insert_fts.execute(params![
                    entry.download_key,
                    source_id,
                    entry.clean_title,
                    entry.raw_title,
                    entry.source_name
                ])?;
                inserted += 1;
            }
        }

        tx.execute(
            "UPDATE external_downloads
             SET steam_app_id = COALESCE(m.steam_app_id, external_downloads.steam_app_id),
                 cover_url = COALESCE(m.cover_url, external_downloads.cover_url),
                 hero_url = COALESCE(m.hero_url, external_downloads.hero_url),
                 summary = COALESCE(m.summary, external_downloads.summary),
                 genres_json = CASE
                     WHEN m.genres_json != '[]' AND m.genres_json != '' THEN m.genres_json
                     ELSE external_downloads.genres_json
                 END
             FROM metadata_cache AS m
             WHERE external_downloads.source_id = ?1
               AND external_downloads.normalized_title = m.normalized_title",
            params![source_id],
        )?;

        tx.execute(
            "UPDATE external_sources SET entry_count = ?1 WHERE source_id = ?2",
            params![u64_to_i64(inserted as u64), source_id],
        )?;

        tx.commit()?;
        Ok(inserted)
    }

    pub fn search_store_groups_filtered(
        &self,
        filter: &StoreSearchFilter,
    ) -> Result<(Vec<StoreGroupSummary>, usize), StoreError> {
        let page = self.run_store_groups_filtered(filter, &[])?;
        Ok((page.items, page.total_count))
    }

    pub fn search_external_grouped(
        &self,
        query: &str,
        source_id: Option<&str>,
        genre: Option<&str>,
        sort: &str,
        limit: usize,
        offset: usize,
    ) -> Result<ExternalSearchPage, StoreError> {
        let filter = StoreSearchFilter {
            query: (!query.trim().is_empty()).then(|| query.to_string()),
            source_id: source_id.map(str::to_string),
            genre: genre.map(str::to_string),
            sort: sort.to_string(),
            min_size_bytes: None,
            max_size_bytes: None,
            controller_only: false,
            instant_play_only: false,
            limit,
            offset,
        };
        let (items, total_count) = self.search_store_groups_filtered(&filter)?;
        Ok(ExternalSearchPage { total_count, items })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn search_external_grouped_excluding(
        &self,
        query: &str,
        source_id: Option<&str>,
        genre: Option<&str>,
        sort: &str,
        limit: usize,
        offset: usize,
        exclude_normalized_titles: &[String],
    ) -> Result<ExternalSearchPage, StoreError> {
        let filter = StoreSearchFilter {
            query: (!query.trim().is_empty()).then(|| query.to_string()),
            source_id: source_id.map(str::to_string),
            genre: genre.map(str::to_string),
            sort: sort.to_string(),
            min_size_bytes: None,
            max_size_bytes: None,
            controller_only: false,
            instant_play_only: false,
            limit,
            offset,
        };
        self.run_store_groups_filtered(&filter, exclude_normalized_titles)
    }

    fn run_store_groups_filtered(
        &self,
        filter: &StoreSearchFilter,
        exclude_normalized_titles: &[String],
    ) -> Result<ExternalSearchPage, StoreError> {
        if let (Some(min_bytes), Some(max_bytes)) = (filter.min_size_bytes, filter.max_size_bytes)
            && min_bytes > max_bytes
        {
            return Ok(ExternalSearchPage {
                total_count: 0,
                items: Vec::new(),
            });
        }

        let conn = self.lock_conn()?;
        let trimmed = filter.query.as_deref().unwrap_or("").trim();
        let source_filter = filter
            .source_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let genre_filter = filter
            .genre
            .as_deref()
            .map(str::trim)
            .filter(|g| !g.is_empty());
        let clamped_limit = filter.limit.clamp(1, 200);
        let order_clause = external_group_order_clause(&filter.sort);
        let exclude_json = if exclude_normalized_titles.is_empty() {
            None
        } else {
            Some(serde_json::to_string(exclude_normalized_titles)?)
        };

        if trimmed.is_empty() {
            return execute_external_grouped_query(
                &conn,
                ExternalQueryMode::All,
                source_filter,
                genre_filter,
                filter.min_size_bytes,
                filter.max_size_bytes,
                filter.controller_only,
                filter.instant_play_only,
                exclude_json.as_deref(),
                order_clause,
                clamped_limit,
                filter.offset,
            );
        }

        let use_like = contains_special_search_chars(trimmed);
        if !use_like
            && let Some(fts_query) = build_fts5_prefix_query(trimmed)
            && let Ok(page) = execute_external_grouped_query(
                &conn,
                ExternalQueryMode::Fts(&fts_query),
                source_filter,
                genre_filter,
                filter.min_size_bytes,
                filter.max_size_bytes,
                filter.controller_only,
                filter.instant_play_only,
                exclude_json.as_deref(),
                order_clause,
                clamped_limit,
                filter.offset,
            )
        {
            return Ok(page);
        }

        let escaped = escape_like_pattern(&trimmed.to_lowercase());
        let pattern = format!("%{escaped}%");
        execute_external_grouped_query(
            &conn,
            ExternalQueryMode::Like(pattern),
            source_filter,
            genre_filter,
            filter.min_size_bytes,
            filter.max_size_bytes,
            filter.controller_only,
            filter.instant_play_only,
            exclude_json.as_deref(),
            order_clause,
            clamped_limit,
            filter.offset,
        )
    }

    pub fn list_featured_external_candidates(
        &self,
        limit: usize,
    ) -> Result<Vec<FeaturedStoreCandidate>, StoreError> {
        self.list_featured_external_candidates_at(limit, Utc::now())
    }

    pub fn list_featured_external_candidates_at(
        &self,
        limit: usize,
        now: DateTime<Utc>,
    ) -> Result<Vec<FeaturedStoreCandidate>, StoreError> {
        let conn = self.lock_conn()?;
        let clamped_limit = limit.clamp(1, 128);
        let cutoff_30d = (now - chrono::Duration::days(30))
            .format("%Y-%m-%d")
            .to_string();
        let cutoff_180d = (now - chrono::Duration::days(180))
            .format("%Y-%m-%d")
            .to_string();
        let mut stmt = conn.prepare(
            "WITH source_stats AS (
                SELECT
                    normalized_title,
                    COUNT(DISTINCT source_id) AS distinct_source_count
                FROM external_downloads
                GROUP BY normalized_title
            ),
            ranked AS (
                SELECT
                    d.normalized_title,
                    d.clean_title,
                    d.download_key,
                    d.source_id,
                    d.source_name,
                    d.cover_url,
                    d.hero_url,
                    d.summary,
                    d.genres_json,
                    d.steam_app_id,
                    COUNT(*) OVER (PARTITION BY d.normalized_title) AS option_count,
                    MAX(d.file_size_bytes) OVER (PARTITION BY d.normalized_title) AS best_size_bytes,
                    MAX(d.upload_date) OVER (PARTITION BY d.normalized_title) AS latest_upload_date,
                    MAX(NULLIF(d.cover_url, '')) OVER (PARTITION BY d.normalized_title) AS any_cover_url,
                    MAX(NULLIF(d.hero_url, '')) OVER (PARTITION BY d.normalized_title) AS any_hero_url,
                    MAX(NULLIF(d.summary, '')) OVER (PARTITION BY d.normalized_title) AS any_summary,
                    MAX(d.steam_app_id) OVER (PARTITION BY d.normalized_title) AS any_steam_app_id,
                    MAX(CASE WHEN d.genres_json != '[]' AND d.genres_json != '' THEN d.genres_json END)
                        OVER (PARTITION BY d.normalized_title) AS any_genres_json,
                    MAX(d.is_instant_play) OVER (PARTITION BY d.normalized_title) AS has_instant_play,
                    ROW_NUMBER() OVER (
                        PARTITION BY d.normalized_title
                        ORDER BY
                            CASE WHEN d.hero_url IS NOT NULL AND TRIM(d.hero_url) != '' THEN 0 ELSE 1 END ASC,
                            CASE WHEN d.cover_url IS NOT NULL AND TRIM(d.cover_url) != '' THEN 0 ELSE 1 END ASC,
                            CASE WHEN d.upload_date IS NOT NULL THEN 0 ELSE 1 END ASC,
                            d.upload_date DESC,
                            d.file_size_bytes DESC,
                            d.download_key ASC
                    ) AS rn
                FROM external_downloads d
            ),
            grouped AS (
                SELECT
                    r.normalized_title,
                    COALESCE(NULLIF(mc.resolved_title, ''), r.clean_title) AS title,
                    COALESCE(NULLIF(r.cover_url, ''), r.any_cover_url, NULLIF(mc.cover_url, '')) AS cover_url,
                    COALESCE(NULLIF(r.hero_url, ''), r.any_hero_url, NULLIF(mc.hero_url, '')) AS hero_url,
                    COALESCE(NULLIF(r.summary, ''), r.any_summary, NULLIF(mc.summary, '')) AS summary,
                    COALESCE(
                        CASE WHEN r.genres_json != '[]' AND r.genres_json != '' THEN r.genres_json END,
                        r.any_genres_json,
                        CASE WHEN mc.genres_json != '[]' AND mc.genres_json != '' THEN mc.genres_json END,
                        '[]'
                    ) AS genres_json,
                    COALESCE(r.steam_app_id, r.any_steam_app_id, mc.steam_app_id) AS steam_app_id,
                    r.option_count,
                    COALESCE(ss.distinct_source_count, 1) AS distinct_source_count,
                    r.best_size_bytes,
                    r.latest_upload_date,
                    r.download_key AS primary_download_key,
                    r.source_id AS primary_source_id,
                    r.source_name AS primary_source_name,
                    r.has_instant_play
                FROM ranked r
                LEFT JOIN metadata_cache mc ON mc.normalized_title = r.normalized_title
                LEFT JOIN source_stats ss ON ss.normalized_title = r.normalized_title
                WHERE r.rn = 1
            )
            SELECT
                normalized_title,
                title,
                cover_url,
                hero_url,
                summary,
                genres_json,
                steam_app_id,
                option_count,
                distinct_source_count,
                best_size_bytes,
                latest_upload_date,
                primary_download_key,
                primary_source_id,
                primary_source_name,
                has_instant_play
            FROM grouped
            ORDER BY
                (CASE WHEN hero_url IS NOT NULL AND TRIM(hero_url) != '' THEN 400 ELSE 0 END)
                + (CASE WHEN cover_url IS NOT NULL AND TRIM(cover_url) != '' THEN 200 ELSE 0 END)
                + (CASE WHEN summary IS NOT NULL AND TRIM(summary) != '' THEN 25 ELSE 0 END)
                + (CASE
                    WHEN distinct_source_count > 7 THEN 270
                    WHEN distinct_source_count > 1 THEN (distinct_source_count - 1) * 45
                    ELSE 0
                  END)
                + (CASE
                    WHEN option_count > 11 THEN 180
                    WHEN option_count > 1 THEN (option_count - 1) * 18
                    ELSE 0
                  END)
                + (CASE
                    WHEN latest_upload_date IS NOT NULL AND latest_upload_date >= ?2 THEN 120
                    WHEN latest_upload_date IS NOT NULL AND latest_upload_date >= ?3 THEN 60
                    WHEN latest_upload_date IS NOT NULL AND TRIM(latest_upload_date) != '' THEN 15
                    ELSE 0
                  END) DESC,
                latest_upload_date DESC,
                option_count DESC,
                title COLLATE NOCASE ASC,
                normalized_title ASC
            LIMIT ?1",
        )?;
        let rows = stmt.query_map(
            params![u64_to_i64(clamped_limit as u64), cutoff_30d, cutoff_180d],
            map_featured_store_candidate_row,
        )?;
        collect_rows(rows)
    }

    pub fn list_external_titles_missing_cover(
        &self,
        limit: usize,
    ) -> Result<Vec<(String, String)>, StoreError> {
        let conn = self.lock_conn()?;
        let clamped_limit = limit.clamp(1, 10_000);
        let mut stmt = conn.prepare(
            "SELECT
                d.normalized_title,
                MIN(d.clean_title) AS clean_title
             FROM external_downloads d
             LEFT JOIN metadata_cache mc ON mc.normalized_title = d.normalized_title
             GROUP BY d.normalized_title
             HAVING MAX(CASE WHEN d.cover_url IS NOT NULL AND TRIM(d.cover_url) != '' THEN 1 ELSE 0 END) = 0
                AND MAX(CASE WHEN mc.cover_url IS NOT NULL AND TRIM(mc.cover_url) != '' THEN 1 ELSE 0 END) = 0
             ORDER BY
                MAX(d.upload_date) DESC,
                COUNT(*) DESC,
                MIN(d.clean_title) COLLATE NOCASE ASC,
                d.normalized_title ASC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![u64_to_i64(clamped_limit as u64)], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn list_external_options_for_title(
        &self,
        normalized_title: &str,
    ) -> Result<Vec<ExternalDownloadRecord>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT download_key, source_id, source_name, raw_title, clean_title,
                    normalized_title, file_size_text, file_size_bytes, uris_json,
                    upload_date, steam_app_id, cover_url, hero_url, summary, genres_json
             FROM external_downloads
             WHERE normalized_title = ?1
             ORDER BY upload_date DESC, file_size_bytes DESC, download_key ASC
             LIMIT 100",
        )?;
        let rows = stmt.query_map(params![normalized_title], map_external_download_row)?;
        collect_rows(rows)
    }

    pub fn get_external_download_by_key(
        &self,
        download_key: &str,
    ) -> Result<Option<ExternalDownloadRecord>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT download_key, source_id, source_name, raw_title, clean_title,
                    normalized_title, file_size_text, file_size_bytes, uris_json,
                    upload_date, steam_app_id, cover_url, hero_url, summary, genres_json
             FROM external_downloads
             WHERE download_key = ?1",
        )?;
        let row = stmt
            .query_row(params![download_key], map_external_download_row)
            .optional()?;
        match row {
            Some(parsed) => Ok(Some(parsed?)),
            None => Ok(None),
        }
    }

    pub fn get_cached_metadata(
        &self,
        normalized_title: &str,
    ) -> Result<Option<CachedGameMetadata>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT normalized_title, steam_app_id, resolved_title,
                    cover_url, hero_url, summary, genres_json, fetched_at,
                    screenshots_json, release_date, developer, metacritic_score,
                    review_score_percent, review_summary, review_count,
                    controller_support, trailer_url, min_requirements, rec_requirements,
                    protondb_tier
             FROM metadata_cache
             WHERE normalized_title = ?1",
        )?;
        let row = stmt
            .query_row(params![normalized_title], map_cached_metadata_row)
            .optional()?;
        match row {
            Some(parsed) => Ok(Some(parsed?)),
            None => Ok(None),
        }
    }

    pub fn list_cached_metadata(&self) -> Result<Vec<CachedGameMetadata>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT normalized_title, steam_app_id, resolved_title,
                    cover_url, hero_url, summary, genres_json, fetched_at,
                    screenshots_json, release_date, developer, metacritic_score,
                    review_score_percent, review_summary, review_count,
                    controller_support, trailer_url, min_requirements, rec_requirements,
                    protondb_tier
             FROM metadata_cache
             ORDER BY fetched_at DESC, normalized_title ASC",
        )?;
        let rows = stmt.query_map([], map_cached_metadata_row)?;
        collect_rows(rows)
    }

    pub fn upsert_cached_metadata(&self, meta: &CachedGameMetadata) -> Result<(), StoreError> {
        let mut conn = self.lock_conn()?;
        let genres_json = if meta.genres.is_empty() {
            "[]".to_string()
        } else {
            serde_json::to_string(&meta.genres)?
        };
        let screenshots_json = if meta.screenshots.is_empty() {
            "[]".to_string()
        } else {
            serde_json::to_string(&meta.screenshots)?
        };
        let fetched_at = format_sortable_timestamp(meta.fetched_at);
        let steam_app_id = meta.steam_app_id.map(u64_to_i64);
        let metacritic_score = meta.metacritic_score.map(i64::from);
        let review_score_percent = meta.review_score_percent.map(i64::from);
        let review_count = meta.review_count.map(i64::from);

        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO metadata_cache (
                normalized_title, steam_app_id, resolved_title,
                cover_url, hero_url, summary, genres_json, fetched_at,
                screenshots_json, release_date, developer, metacritic_score,
                review_score_percent, review_summary, review_count,
                controller_support, trailer_url, min_requirements, rec_requirements,
                protondb_tier
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20)
            ON CONFLICT(normalized_title) DO UPDATE SET
                steam_app_id = excluded.steam_app_id,
                resolved_title = excluded.resolved_title,
                cover_url = excluded.cover_url,
                hero_url = excluded.hero_url,
                summary = excluded.summary,
                genres_json = excluded.genres_json,
                fetched_at = excluded.fetched_at,
                screenshots_json = excluded.screenshots_json,
                release_date = excluded.release_date,
                developer = excluded.developer,
                metacritic_score = excluded.metacritic_score,
                review_score_percent = excluded.review_score_percent,
                review_summary = excluded.review_summary,
                review_count = excluded.review_count,
                controller_support = excluded.controller_support,
                trailer_url = excluded.trailer_url,
                min_requirements = excluded.min_requirements,
                rec_requirements = excluded.rec_requirements,
                protondb_tier = excluded.protondb_tier",
            params![
                meta.normalized_title,
                steam_app_id,
                meta.resolved_title,
                meta.cover_url,
                meta.hero_url,
                meta.summary,
                genres_json,
                fetched_at,
                screenshots_json,
                meta.release_date,
                meta.developer,
                metacritic_score,
                review_score_percent,
                meta.review_summary,
                review_count,
                meta.controller_support,
                meta.trailer_url,
                meta.min_requirements,
                meta.rec_requirements,
                meta.protondb_tier
            ],
        )?;
        tx.execute(
            "UPDATE external_downloads
             SET steam_app_id = COALESCE(?2, steam_app_id),
                 cover_url = COALESCE(?3, cover_url),
                 hero_url = COALESCE(?4, hero_url),
                 summary = COALESCE(?5, summary),
                 genres_json = CASE
                     WHEN ?6 != '[]' AND ?6 != '' THEN ?6
                     ELSE genres_json
                 END
             WHERE normalized_title = ?1",
            params![
                meta.normalized_title,
                steam_app_id,
                meta.cover_url,
                meta.hero_url,
                meta.summary,
                genres_json
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn prune_stale_metadata_cache(&self, older_than_days: i64) -> Result<usize, StoreError> {
        let conn = self.lock_conn()?;
        let clamped_days = older_than_days.max(0);
        let cutoff = format_sortable_timestamp(Utc::now() - chrono::Duration::days(clamped_days));
        let deleted = conn.execute(
            "DELETE FROM metadata_cache WHERE fetched_at < ?1",
            params![cutoff],
        )?;
        Ok(deleted)
    }

    pub fn record_play_session(
        &self,
        source_id: &str,
        game_id: &str,
        started_at: DateTime<Utc>,
        ended_at: DateTime<Utc>,
        duration_seconds: u64,
    ) -> Result<i64, StoreError> {
        self.record_play_session_with_title(
            source_id,
            game_id,
            "",
            started_at,
            ended_at,
            duration_seconds,
        )
    }

    pub fn record_play_session_with_title(
        &self,
        source_id: &str,
        game_id: &str,
        game_title: &str,
        started_at: DateTime<Utc>,
        ended_at: DateTime<Utc>,
        duration_seconds: u64,
    ) -> Result<i64, StoreError> {
        if duration_seconds == 0 {
            return Ok(0);
        }
        let clean_source_id = source_id.trim();
        let clean_game_id = game_id.trim();
        if clean_game_id.is_empty() {
            return Ok(0);
        }
        let clean_title = game_title.trim();
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO play_sessions (
                source_id, game_id, game_title, started_at, ended_at, duration_seconds
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                clean_source_id,
                clean_game_id,
                clean_title,
                format_sortable_timestamp(started_at),
                format_sortable_timestamp(ended_at),
                u64_to_i64(duration_seconds)
            ],
        )?;
        let inserted_id = conn.last_insert_rowid();
        conn.execute(
            "DELETE FROM play_sessions
             WHERE session_id NOT IN (
                 SELECT session_id
                 FROM play_sessions
                 ORDER BY ended_at DESC, session_id DESC
                 LIMIT ?1
             )",
            params![MAX_PLAY_SESSIONS],
        )?;
        Ok(inserted_id)
    }

    pub fn list_game_sessions(
        &self,
        game_id: Option<&str>,
        limit: usize,
    ) -> Result<GameSessionHistorySummary, StoreError> {
        let effective_limit = if limit == 0 {
            20usize
        } else {
            limit.clamp(1, 100)
        };
        let clean_game_id = game_id.map(str::trim).filter(|s| !s.is_empty());
        let conn = self.lock_conn()?;

        let (total_i64, avg_i64, longest_i64): (i64, i64, i64) = conn.query_row(
            "SELECT
                COUNT(*),
                COALESCE(CAST(ROUND(AVG(duration_seconds)) AS INTEGER), 0),
                COALESCE(MAX(duration_seconds), 0)
             FROM play_sessions
             WHERE (?1 IS NULL OR game_id = ?1)",
            params![clean_game_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;

        let mut stmt = conn.prepare(
            "SELECT
                ps.session_id,
                ps.game_id,
                COALESCE(NULLIF(TRIM(ps.game_title), ''), NULLIF(TRIM(ig.title), ''), ps.game_id) AS resolved_title,
                ps.started_at,
                ps.ended_at,
                ps.duration_seconds
             FROM play_sessions ps
             LEFT JOIN installed_games ig
               ON ig.source_id = ps.source_id AND ig.game_id = ps.game_id
             WHERE (?1 IS NULL OR ps.game_id = ?1)
             ORDER BY ps.ended_at DESC, ps.session_id DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(
            params![clean_game_id, u64_to_i64(effective_limit as u64)],
            |row| {
                let id: i64 = row.get(0)?;
                let game_id: String = row.get(1)?;
                let game_title: String = row.get(2)?;
                let started_at: String = row.get(3)?;
                let ended_at: String = row.get(4)?;
                let duration_seconds: i64 = row.get(5)?;
                Ok(GameSessionRecord {
                    id,
                    game_id,
                    game_title,
                    started_at,
                    ended_at,
                    duration_seconds: i64_to_u64(duration_seconds),
                })
            },
        )?;
        let mut sessions = Vec::new();
        for row in rows {
            sessions.push(row?);
        }

        Ok(GameSessionHistorySummary {
            sessions,
            total_sessions: u32::try_from(total_i64.max(0)).unwrap_or(0),
            average_session_seconds: i64_to_u64(avg_i64),
            longest_session_seconds: i64_to_u64(longest_i64),
        })
    }

    pub fn list_play_sessions(
        &self,
        source_id: &str,
        game_id: &str,
        limit: usize,
    ) -> Result<Vec<PlaySessionRecord>, StoreError> {
        let conn = self.lock_conn()?;
        let clamped_limit = limit.clamp(1, 100);
        let mut stmt = conn.prepare(
            "SELECT session_id, source_id, game_id, started_at, ended_at, duration_seconds
             FROM play_sessions
             WHERE source_id = ?1 AND game_id = ?2
             ORDER BY ended_at DESC, session_id DESC
             LIMIT ?3",
        )?;
        let rows = stmt.query_map(
            params![source_id, game_id, u64_to_i64(clamped_limit as u64)],
            map_play_session_row,
        )?;
        collect_rows(rows)
    }

    pub fn get_daily_playtime(
        &self,
        source_id: Option<&str>,
        game_id: Option<&str>,
        days: usize,
    ) -> Result<Vec<DailyPlaytimePoint>, StoreError> {
        let conn = self.lock_conn()?;
        let clamped_days = days.clamp(1, 90);
        let today = Utc::now().date_naive();
        let start_date = today - chrono::Duration::days((clamped_days - 1) as i64);
        let end_exclusive_date = today + chrono::Duration::days(1);
        let start_bound = format!("{}T00:00:00", start_date.format("%Y-%m-%d"));
        let end_bound = format!("{}T00:00:00", end_exclusive_date.format("%Y-%m-%d"));

        let mut stmt = conn.prepare(
            "SELECT SUBSTR(ended_at, 1, 10) AS day, COALESCE(SUM(duration_seconds), 0)
             FROM play_sessions
             WHERE (?1 IS NULL OR source_id = ?1)
               AND (?2 IS NULL OR game_id = ?2)
               AND ended_at >= ?3
               AND ended_at < ?4
             GROUP BY day",
        )?;
        let mut totals: BTreeMap<String, u64> = BTreeMap::new();
        let rows = stmt.query_map(
            params![source_id, game_id, start_bound, end_bound],
            |row| {
                let day: String = row.get(0)?;
                let seconds: i64 = row.get(1)?;
                Ok((day, i64_to_u64(seconds)))
            },
        )?;
        for row in rows {
            let (day, seconds) = row?;
            totals.insert(day, seconds);
        }

        let mut points = Vec::with_capacity(clamped_days);
        for offset in 0..clamped_days {
            let date = (start_date + chrono::Duration::days(offset as i64))
                .format("%Y-%m-%d")
                .to_string();
            let seconds = totals.get(&date).copied().unwrap_or(0);
            points.push(DailyPlaytimePoint { date, seconds });
        }
        Ok(points)
    }

    pub fn get_gaming_activity_summary(
        &self,
        days: u32,
    ) -> Result<GamingActivitySummary, StoreError> {
        let conn = self.lock_conn()?;
        let clamped_days = days.clamp(1, 365);
        let today = Utc::now().date_naive();
        let start_date = today - chrono::Duration::days((clamped_days - 1) as i64);
        let end_exclusive_date = today + chrono::Duration::days(1);
        let start_bound = format!("{}T00:00:00", start_date.format("%Y-%m-%d"));
        let end_bound = format!("{}T00:00:00", end_exclusive_date.format("%Y-%m-%d"));

        let (total_seconds_i64, sessions_count_i64): (i64, i64) = conn.query_row(
            "SELECT COALESCE(SUM(duration_seconds), 0), COUNT(*)
             FROM play_sessions
             WHERE started_at >= ?1 AND started_at < ?2",
            params![start_bound, end_bound],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;

        let mut top_stmt = conn.prepare(
            "SELECT ps.source_id,
                    ps.game_id,
                    COALESCE(NULLIF(TRIM(ig.title), ''), NULLIF(TRIM(ps.game_title), ''), ps.game_id) AS title,
                    COALESCE(SUM(ps.duration_seconds), 0) AS total_sec,
                    COUNT(*) AS session_count
             FROM play_sessions ps
             LEFT JOIN installed_games ig
               ON ig.source_id = ps.source_id AND ig.game_id = ps.game_id
             WHERE ps.started_at >= ?1 AND ps.started_at < ?2
             GROUP BY ps.source_id, ps.game_id
             ORDER BY total_sec DESC, session_count DESC, ps.source_id ASC, ps.game_id ASC
             LIMIT 5",
        )?;
        let top_rows = top_stmt.query_map(params![start_bound, end_bound], |row| {
            let source_id: String = row.get(0)?;
            let game_id: String = row.get(1)?;
            let title: String = row.get(2)?;
            let seconds: i64 = row.get(3)?;
            let sessions: i64 = row.get(4)?;
            Ok(TopPlayedGameSummary {
                source_id,
                game_id,
                title,
                seconds: i64_to_u64(seconds),
                sessions: u32::try_from(sessions).unwrap_or(0),
            })
        })?;
        let mut top_games = Vec::new();
        for row in top_rows {
            top_games.push(row?);
        }

        let mut days_stmt = conn.prepare(
            "SELECT DISTINCT SUBSTR(started_at, 1, 10) AS day
             FROM play_sessions
             ORDER BY day DESC",
        )?;
        let day_rows = days_stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut distinct_dates: Vec<NaiveDate> = Vec::new();
        for row in day_rows {
            let raw = row?;
            if let Ok(parsed) = NaiveDate::parse_from_str(&raw, "%Y-%m-%d")
                && distinct_dates.last() != Some(&parsed)
            {
                distinct_dates.push(parsed);
            }
        }

        let (current_streak_days, longest_streak_days) =
            compute_play_streaks(&distinct_dates, today);

        Ok(GamingActivitySummary {
            total_seconds_30d: i64_to_u64(total_seconds_i64),
            sessions_count_30d: u32::try_from(sessions_count_i64).unwrap_or(0),
            current_streak_days,
            longest_streak_days,
            top_games,
        })
    }

    pub fn upsert_wishlist(&self, record: &WishlistEntryRecord) -> Result<(), StoreError> {
        let conn = self.lock_conn()?;
        let steam_app_id = record.steam_app_id.map(u64_to_i64);
        let added_at = format_sortable_timestamp(record.added_at);
        conn.execute(
            "INSERT INTO wishlist (
                normalized_title, title, cover_url, steam_app_id, added_at
            ) VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT(normalized_title) DO UPDATE SET
                title = excluded.title,
                cover_url = excluded.cover_url,
                steam_app_id = excluded.steam_app_id,
                added_at = excluded.added_at",
            params![
                record.normalized_title,
                record.title,
                record.cover_url,
                steam_app_id,
                added_at
            ],
        )?;
        Ok(())
    }

    pub fn remove_wishlist(&self, normalized_title: &str) -> Result<bool, StoreError> {
        let conn = self.lock_conn()?;
        let deleted = conn.execute(
            "DELETE FROM wishlist WHERE normalized_title = ?1",
            params![normalized_title],
        )?;
        Ok(deleted > 0)
    }

    pub fn list_wishlist(&self) -> Result<Vec<WishlistEntryRecord>, StoreError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT normalized_title, title, cover_url, steam_app_id, added_at
             FROM wishlist
             ORDER BY added_at DESC, normalized_title ASC",
        )?;
        let rows = stmt.query_map([], map_wishlist_row)?;
        collect_rows(rows)
    }

    pub fn detect_installed_game_updates(&self) -> Result<Vec<GameUpdateNoticeRecord>, StoreError> {
        let installed_games = self.list_installed_games()?;
        if installed_games.is_empty() {
            return Ok(Vec::new());
        }

        let conn = self.lock_conn()?;
        let mut ext_stmt = conn.prepare(
            "SELECT source_name, raw_title, upload_date
             FROM external_downloads
             WHERE normalized_title = ?1
               AND upload_date IS NOT NULL
               AND TRIM(upload_date) != ''",
        )?;
        let mut cat_stmt = conn.prepare(
            "SELECT c.version, c.title, m.manifest_json, COALESCE(s.name, c.source_id)
             FROM catalog_entries c
             JOIN manifests m
               ON m.source_id = c.source_id
              AND m.game_id = c.game_id
              AND m.version = c.version
              AND m.platform = c.platform
             LEFT JOIN sources s
               ON s.source_id = c.source_id
             WHERE c.source_id = ?1
               AND c.game_id = ?2
               AND c.version != ?3",
        )?;

        let mut seen_games: HashSet<(String, String)> = HashSet::new();
        let mut candidates: Vec<(DateTime<Utc>, GameUpdateNoticeRecord)> = Vec::new();

        for game in installed_games {
            let norm = normalize_game_title(&game.title);
            if norm.is_empty() {
                continue;
            }
            if !seen_games.insert((game.source_id.clone(), game.game_id.clone())) {
                continue;
            }

            let min_external_dt = game.installed_at + chrono::Duration::hours(24);
            let mut best: Option<(DateTime<Utc>, String, String, String)> = None;

            let ext_rows = ext_stmt.query_map(params![&norm], |row| {
                let source_name: String = row.get(0)?;
                let raw_title: String = row.get(1)?;
                let upload_date: String = row.get(2)?;
                Ok((source_name, raw_title, upload_date))
            })?;
            for row in ext_rows {
                let (source_name, raw_title, upload_date) = row?;
                let trimmed_date = upload_date.trim();
                let Some(parsed_dt) = parse_upload_or_release_date(trimmed_date) else {
                    continue;
                };
                if parsed_dt < min_external_dt {
                    continue;
                }
                let is_newer = best.as_ref().is_none_or(|(cur_dt, _, _, _)| parsed_dt > *cur_dt);
                if is_newer {
                    best = Some((
                        parsed_dt,
                        source_name,
                        raw_title,
                        trimmed_date.to_string(),
                    ));
                }
            }

            let cat_rows = cat_stmt.query_map(
                params![&game.source_id, &game.game_id, &game.version],
                |row| {
                    let version: String = row.get(0)?;
                    let title: String = row.get(1)?;
                    let manifest_json: String = row.get(2)?;
                    let source_name: String = row.get(3)?;
                    Ok((version, title, manifest_json, source_name))
                },
            )?;
            for row in cat_rows {
                let (version, entry_title, manifest_json, source_name) = row?;
                let Ok(manifest) = serde_json::from_str::<ManifestDocument>(&manifest_json) else {
                    continue;
                };
                let release_dt = manifest.payload.release_date;
                if release_dt <= game.installed_at {
                    continue;
                }
                let is_newer = best.as_ref().is_none_or(|(cur_dt, _, _, _)| release_dt > *cur_dt);
                if is_newer {
                    let display_title = if entry_title.trim().is_empty() {
                        format!("{} v{}", game.title, version)
                    } else {
                        format!("{} v{}", entry_title.trim(), version)
                    };
                    best = Some((
                        release_dt,
                        source_name,
                        display_title,
                        release_dt.to_rfc3339(),
                    ));
                }
            }

            if let Some((latest_dt, latest_source_name, latest_raw_title, latest_upload_date)) = best
            {
                candidates.push((
                    latest_dt,
                    GameUpdateNoticeRecord {
                        source_id: game.source_id,
                        game_id: game.game_id,
                        title: game.title,
                        installed_at: game.installed_at,
                        latest_source_name,
                        latest_raw_title,
                        latest_upload_date,
                        normalized_title: norm,
                    },
                ));
            }
        }

        candidates.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| a.1.title.to_lowercase().cmp(&b.1.title.to_lowercase()))
        });
        candidates.truncate(50);

        Ok(candidates.into_iter().map(|(_, rec)| rec).collect())
    }

    pub fn get_external_source_health_stats(
        &self,
        source_id: &str,
        now: DateTime<Utc>,
    ) -> Result<ExternalSourceHealthStats, StoreError> {
        let conn = self.lock_conn()?;
        let cutoff_90d = now - chrono::Duration::days(90);
        let max_future = now + chrono::Duration::days(7);
        let mut stmt = conn.prepare(
            "SELECT uris_json, upload_date
             FROM external_downloads
             WHERE source_id = ?1",
        )?;
        let rows = stmt.query_map(params![source_id], |row| {
            let uris_json: String = row.get(0)?;
            let upload_date: Option<String> = row.get(1)?;
            Ok((uris_json, upload_date))
        })?;

        let mut stats = ExternalSourceHealthStats::default();
        for row in rows {
            let (uris_json, upload_date) = row?;
            stats.total_releases += 1;

            let uris: Vec<String> = serde_json::from_str(&uris_json).unwrap_or_default();
            if uris.iter().any(|u| is_supported_download_uri(u)) {
                stats.valid_uri_releases += 1;
            }

            if let Some(raw_date) = upload_date.as_deref()
                && let Some(dt) = parse_upload_or_release_date(raw_date)
                && dt >= cutoff_90d
                && dt <= max_future
            {
                stats.fresh_releases_90d += 1;
            }
        }
        Ok(stats)
    }

    pub fn get_native_source_health_stats(
        &self,
        source_id: &str,
        now: DateTime<Utc>,
    ) -> Result<NativeSourceHealthStats, StoreError> {
        let conn = self.lock_conn()?;
        let cutoff_90d = now - chrono::Duration::days(90);
        let max_future = now + chrono::Duration::days(7);

        let mut stats = NativeSourceHealthStats::default();

        let mut entry_stmt = conn.prepare(
            "SELECT trust_summary_json
             FROM catalog_entries
             WHERE source_id = ?1",
        )?;
        let entry_rows = entry_stmt.query_map(params![source_id], |row| row.get::<_, String>(0))?;
        for row in entry_rows {
            let trust_json = row?;
            stats.total_releases += 1;
            if let Ok(summary) = serde_json::from_str::<TrustSummary>(&trust_json)
                && summary.quorum_met
                && !summary.revoked
            {
                stats.verified_releases += 1;
            }
        }

        let mut manifest_stmt = conn.prepare(
            "SELECT manifest_json
             FROM manifests
             WHERE source_id = ?1",
        )?;
        let manifest_rows =
            manifest_stmt.query_map(params![source_id], |row| row.get::<_, String>(0))?;
        for row in manifest_rows {
            let raw = row?;
            if let Ok(doc) = serde_json::from_str::<ManifestDocument>(&raw)
                && doc.payload.release_date >= cutoff_90d
                && doc.payload.release_date <= max_future
            {
                stats.fresh_releases_90d += 1;
            }
        }

        let swarm_count: i64 = conn.query_row(
            "SELECT COUNT(DISTINCT peer_node_id)
             FROM swarm_peers
             WHERE source_id = ?1 AND (has_catalog = 1 OR has_game = 1)",
            params![source_id],
            |row| row.get(0),
        )?;
        stats.swarm_peers_count = usize::try_from(swarm_count).unwrap_or(0);

        Ok(stats)
    }

    pub fn record_activity_event(
        &self,
        event_kind: &str,
        game_id: Option<&str>,
        game_title: &str,
        detail: &str,
    ) -> Result<i64, StoreError> {
        self.record_activity_event_at(event_kind, game_id, game_title, detail, Utc::now())
    }

    fn record_activity_event_at(
        &self,
        event_kind: &str,
        game_id: Option<&str>,
        game_title: &str,
        detail: &str,
        now: DateTime<Utc>,
    ) -> Result<i64, StoreError> {
        let clean_kind = event_kind.trim();
        let clean_game_id = game_id.map(str::trim).filter(|s| !s.is_empty());
        let clean_title = game_title.trim();
        let clean_detail = detail.trim();

        let conn = self.lock_conn()?;

        if clean_kind == "game_played"
            && let Some(gid) = clean_game_id
        {
            let latest: Option<(i64, String)> = conn
                .query_row(
                    "SELECT id, created_at
                     FROM activity_events
                     WHERE event_kind = 'game_played' AND game_id = ?1
                     ORDER BY created_at DESC, id DESC
                     LIMIT 1",
                    params![gid],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;

            if let Some((existing_id, prev_created_raw)) = latest
                && let Ok(prev_dt) = parse_timestamp(&prev_created_raw)
            {
                let elapsed = now.signed_duration_since(prev_dt);
                if elapsed >= chrono::Duration::zero()
                    && elapsed < chrono::Duration::minutes(GAME_PLAYED_DEDUP_MINUTES)
                {
                    return Ok(existing_id);
                }
            }
        }

        let created_at = now.to_rfc3339_opts(SecondsFormat::Millis, true);
        conn.execute(
            "INSERT INTO activity_events (event_kind, game_id, game_title, detail, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![clean_kind, clean_game_id, clean_title, clean_detail, created_at],
        )?;
        let inserted_id = conn.last_insert_rowid();

        conn.execute(
            "DELETE FROM activity_events
             WHERE id NOT IN (
                 SELECT id
                 FROM activity_events
                 ORDER BY created_at DESC, id DESC
                 LIMIT ?1
             )",
            params![MAX_ACTIVITY_EVENTS],
        )?;

        Ok(inserted_id)
    }

    pub fn list_activity_events(&self, limit: usize) -> Result<Vec<ActivityEventRecord>, StoreError> {
        let effective_limit = if limit == 0 {
            30usize
        } else {
            limit.clamp(1, 100)
        };
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, event_kind, game_id, game_title, detail, created_at
             FROM activity_events
             ORDER BY created_at DESC, id DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![effective_limit as i64], |row| {
            Ok(ActivityEventRecord {
                id: row.get(0)?,
                event_kind: row.get(1)?,
                game_id: row.get(2)?,
                game_title: row.get(3)?,
                detail: row.get(4)?,
                created_at: row.get(5)?,
            })
        })?;
        let mut result = Vec::new();
        for row in rows {
            result.push(row?);
        }
        Ok(result)
    }
}

fn is_supported_download_uri(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("magnet:?") {
        return lower.contains("xt=urn:btih:") || lower.len() > 20;
    }
    if lower.starts_with("https://") || lower.starts_with("http://") {
        return lower.len() > 10 && !lower.contains(' ');
    }
    lower.starts_with("iroh://") || lower.starts_with("peerdeck://")
}

fn map_wishlist_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<Result<WishlistEntryRecord, StoreError>> {
    let normalized_title: String = row.get(0)?;
    let title: String = row.get(1)?;
    let cover_url: Option<String> = row.get(2)?;
    let steam_app_id: Option<i64> = row.get(3)?;
    let added_at: String = row.get(4)?;

    Ok((|| {
        Ok(WishlistEntryRecord {
            normalized_title,
            title,
            cover_url,
            steam_app_id: steam_app_id.and_then(|v| u64::try_from(v).ok().filter(|&id| id > 0)),
            added_at: parse_timestamp(&added_at)?,
        })
    })())
}

pub fn parse_upload_or_release_date(raw: &str) -> Option<DateTime<Utc>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return Some(dt.with_timezone(&Utc));
    }
    if let Ok(date) = NaiveDate::parse_from_str(trimmed, "%Y-%m-%d") {
        return date.and_hms_opt(0, 0, 0).map(|ndt| ndt.and_utc());
    }
    if trimmed.len() >= 10
        && trimmed.is_char_boundary(10)
        && let Ok(date) = NaiveDate::parse_from_str(&trimmed[..10], "%Y-%m-%d")
    {
        return date.and_hms_opt(0, 0, 0).map(|ndt| ndt.and_utc());
    }
    None
}

fn compute_play_streaks(descending_dates: &[NaiveDate], today: NaiveDate) -> (u32, u32) {
    if descending_dates.is_empty() {
        return (0, 0);
    }

    let mut longest: u32 = 0;
    let mut run: u32 = 0;
    let mut prev: Option<NaiveDate> = None;
    for &date in descending_dates {
        if let Some(p) = prev {
            let diff = p.signed_duration_since(date).num_days();
            if diff == 1 {
                run = run.saturating_add(1);
            } else if diff > 1 {
                run = 1;
            }
        } else {
            run = 1;
        }
        if run > longest {
            longest = run;
        }
        prev = Some(date);
    }

    let yesterday = today - chrono::Duration::days(1);
    let mut past_or_today = descending_dates.iter().copied().filter(|&d| d <= today);
    let Some(first) = past_or_today.next() else {
        return (0, longest);
    };
    if first != today && first != yesterday {
        return (0, longest);
    }

    let mut current: u32 = 1;
    let mut prev_cur = first;
    for date in past_or_today {
        let diff = prev_cur.signed_duration_since(date).num_days();
        if diff == 1 {
            current = current.saturating_add(1);
            prev_cur = date;
        } else if diff > 1 {
            break;
        }
    }

    (current, longest)
}

fn ensure_column_exists(
    conn: &Connection,
    table: &str,
    column: &str,
    column_def: &str,
) -> Result<(), StoreError> {
    let _ = ensure_column_exists_added(conn, table, column, column_def)?;
    Ok(())
}

fn ensure_column_exists_added(
    conn: &Connection,
    table: &str,
    column: &str,
    column_def: &str,
) -> Result<bool, StoreError> {
    let exists = {
        let pragma = format!("PRAGMA table_info({table})");
        let mut stmt = conn.prepare(&pragma)?;
        let mut rows = stmt.query([])?;
        let mut found = false;
        while let Some(row) = rows.next()? {
            let name: String = row.get(1)?;
            if name.eq_ignore_ascii_case(column) {
                found = true;
                break;
            }
        }
        found
    };
    if exists {
        return Ok(false);
    }
    let alter = format!("ALTER TABLE {table} ADD COLUMN {column} {column_def}");
    conn.execute(&alter, [])?;
    Ok(true)
}

fn backfill_external_instant_play(conn: &Connection) -> Result<(), StoreError> {
    let rows: Vec<(String, String, String)> = {
        let mut stmt = conn.prepare(
            "SELECT download_key, raw_title, source_name FROM external_downloads",
        )?;
        let mapped = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for item in mapped {
            out.push(item?);
        }
        out
    };
    let mut update_stmt = conn.prepare(
        "UPDATE external_downloads SET is_instant_play = 1 WHERE download_key = ?1",
    )?;
    for (download_key, raw_title, source_name) in rows {
        if external_release_is_instant_play(&raw_title, &source_name) {
            update_stmt.execute(params![download_key])?;
        }
    }
    Ok(())
}

fn run_fts5_query(
    conn: &Connection,
    fts_query: &str,
    source_id: Option<&str>,
) -> Result<Vec<StoredCatalogEntry>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT e.source_id, e.game_id, e.version, e.platform, e.title, e.summary,
                e.genres_json, e.license, e.cover_url, e.hero_url, e.total_size_bytes,
                e.manifest_path, e.manifest_sha256, e.trust_summary_json
         FROM catalog_fts f
         JOIN catalog_entries e
           ON e.source_id = f.source_id
          AND e.game_id = f.game_id
          AND e.version = f.version
          AND e.platform = f.platform
         WHERE catalog_fts MATCH ?1
           AND (?2 IS NULL OR e.source_id = ?2)
         ORDER BY bm25(catalog_fts), e.title COLLATE NOCASE ASC",
    )?;
    let rows = stmt.query_map(params![fts_query, source_id], map_catalog_row)?;
    collect_rows(rows)
}

fn run_like_query(
    conn: &Connection,
    query: &str,
    source_id: Option<&str>,
) -> Result<Vec<StoredCatalogEntry>, StoreError> {
    let escaped = escape_like_pattern(&query.to_lowercase());
    let pattern = format!("%{escaped}%");
    let mut stmt = conn.prepare(
        "SELECT source_id, game_id, version, platform, title, summary,
                genres_json, license, cover_url, hero_url, total_size_bytes,
                manifest_path, manifest_sha256, trust_summary_json
         FROM catalog_entries
         WHERE (
             LOWER(title) LIKE ?1 ESCAPE '\\'
             OR LOWER(summary) LIKE ?1 ESCAPE '\\'
             OR LOWER(genres_json) LIKE ?1 ESCAPE '\\'
         )
           AND (?2 IS NULL OR source_id = ?2)
         ORDER BY title COLLATE NOCASE ASC, game_id ASC",
    )?;
    let rows = stmt.query_map(params![pattern, source_id], map_catalog_row)?;
    collect_rows(rows)
}

fn contains_special_search_chars(input: &str) -> bool {
    input
        .chars()
        .any(|c| !c.is_alphanumeric() && !c.is_whitespace() && c != '-' && c != '\'')
}

fn build_fts5_prefix_query(input: &str) -> Option<String> {
    let tokens: Vec<String> = input
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(|token| format!("\"{token}\"*"))
        .collect();
    if tokens.is_empty() {
        None
    } else {
        Some(tokens.join(" "))
    }
}

fn escape_like_pattern(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' | '%' | '_' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

fn collect_rows<T, I>(rows: I) -> Result<Vec<T>, StoreError>
where
    I: Iterator<Item = rusqlite::Result<Result<T, StoreError>>>,
{
    let mut out = Vec::new();
    for row in rows {
        out.push(row??);
    }
    Ok(out)
}

fn map_source_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Result<StoredSource, StoreError>> {
    let source_id: String = row.get(0)?;
    let name: String = row.get(1)?;
    let description: String = row.get(2)?;
    let source_json: String = row.get(3)?;
    let max_source_seq: i64 = row.get(4)?;
    let max_catalog_seq: i64 = row.get(5)?;
    let max_revocation_seq: i64 = row.get(6)?;
    let last_synced_at: Option<String> = row.get(7)?;
    let transport_used: Option<String> = row.get(8)?;
    let added_at: String = row.get(9)?;

    Ok((|| {
        let document: SourceDocument = serde_json::from_str(&source_json)?;
        let sync_state = SourceSyncState {
            max_source_seq: i64_to_u64(max_source_seq),
            max_catalog_seq: i64_to_u64(max_catalog_seq),
            max_revocation_seq: i64_to_u64(max_revocation_seq),
            last_synced_at: parse_opt_timestamp(last_synced_at)?,
            transport_used,
        };
        let added_at = parse_timestamp(&added_at)?;
        Ok(StoredSource {
            source_id,
            name,
            description,
            document,
            sync_state,
            added_at,
        })
    })())
}

fn map_catalog_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<Result<StoredCatalogEntry, StoreError>> {
    let source_id: String = row.get(0)?;
    let game_id: String = row.get(1)?;
    let version: String = row.get(2)?;
    let platform: String = row.get(3)?;
    let title: String = row.get(4)?;
    let summary: String = row.get(5)?;
    let genres_json: String = row.get(6)?;
    let license: String = row.get(7)?;
    let cover_url: Option<String> = row.get(8)?;
    let hero_url: Option<String> = row.get(9)?;
    let total_size_bytes: i64 = row.get(10)?;
    let manifest_path: String = row.get(11)?;
    let manifest_sha256: String = row.get(12)?;
    let trust_summary_json: String = row.get(13)?;

    Ok((|| {
        let genres: Vec<String> = serde_json::from_str(&genres_json)?;
        let trust_summary: TrustSummary = serde_json::from_str(&trust_summary_json)?;
        Ok(StoredCatalogEntry {
            source_id,
            entry: CatalogEntry {
                game_id,
                title,
                version,
                platform,
                summary,
                genres,
                license,
                cover_url,
                hero_url,
                total_size_bytes: i64_to_u64(total_size_bytes),
                manifest_path,
                manifest_sha256,
                trust_summary,
            },
        })
    })())
}

fn map_installed_game_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<Result<InstalledGameRecord, StoreError>> {
    let source_id: String = row.get(0)?;
    let game_id: String = row.get(1)?;
    let version: String = row.get(2)?;
    let platform: String = row.get(3)?;
    let title: String = row.get(4)?;
    let install_path: String = row.get(5)?;
    let size_bytes: i64 = row.get(6)?;
    let playtime_seconds: i64 = row.get(7)?;
    let last_played_at: Option<String> = row.get(8)?;
    let installed_at: String = row.get(9)?;

    Ok((|| {
        Ok(InstalledGameRecord {
            source_id,
            game_id,
            version,
            platform,
            title,
            install_path,
            size_bytes: i64_to_u64(size_bytes),
            playtime_seconds: i64_to_u64(playtime_seconds),
            last_played_at: parse_opt_timestamp(last_played_at)?,
            installed_at: parse_timestamp(&installed_at)?,
        })
    })())
}

fn map_download_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<Result<DownloadRecord, StoreError>> {
    let download_id: String = row.get(0)?;
    let source_id: String = row.get(1)?;
    let game_id: String = row.get(2)?;
    let title: String = row.get(3)?;
    let version: String = row.get(4)?;
    let platform: String = row.get(5)?;
    let infohash: String = row.get(6)?;
    let state: String = row.get(7)?;
    let progress_percent: f64 = row.get(8)?;
    let downloaded_bytes: i64 = row.get(9)?;
    let total_bytes: i64 = row.get(10)?;
    let install_path: String = row.get(11)?;
    let error_message: Option<String> = row.get(12)?;
    let updated_at: String = row.get(13)?;

    Ok((|| {
        Ok(DownloadRecord {
            download_id,
            source_id,
            game_id,
            title,
            version,
            platform,
            infohash,
            state,
            progress_percent,
            downloaded_bytes: i64_to_u64(downloaded_bytes),
            total_bytes: i64_to_u64(total_bytes),
            install_path,
            error_message,
            updated_at: parse_timestamp(&updated_at)?,
        })
    })())
}

fn map_library_folder_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<Result<LibraryFolderRecord, StoreError>> {
    let folder_id: String = row.get(0)?;
    let label: String = row.get(1)?;
    let path: String = row.get(2)?;
    let is_default: i64 = row.get(3)?;
    let added_at: String = row.get(4)?;

    Ok((|| {
        Ok(LibraryFolderRecord {
            folder_id,
            label,
            path,
            is_default: i64_to_bool(is_default),
            added_at: parse_timestamp(&added_at)?,
        })
    })())
}

fn map_game_properties_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<Result<GamePropertiesRecord, StoreError>> {
    let source_id: String = row.get(0)?;
    let game_id: String = row.get(1)?;
    let launch_args: String = row.get(2)?;
    let env_json: String = row.get(3)?;
    let custom_executable: Option<String> = row.get(4)?;
    let custom_cover_path: Option<String> = row.get(5)?;
    let custom_hero_path: Option<String> = row.get(6)?;
    let proton_version: Option<String> = row.get(7)?;
    let save_dir_override: Option<String> = row.get(8)?;
    let favorite: i64 = row.get(9)?;
    let hidden: i64 = row.get(10)?;
    let collections_json: String = row.get(11)?;
    let note_markdown: String = row.get(12)?;
    let moonlight_app_name: Option<String> = row.get(13)?;
    let raw_play_status: String = row.get(14)?;
    let raw_personal_rating: i64 = row.get(15)?;

    Ok((|| {
        let env: BTreeMap<String, String> = serde_json::from_str(&env_json)?;
        let collections: Vec<String> = serde_json::from_str(&collections_json)?;
        let play_status = validate_play_status(&raw_play_status).unwrap_or_default();
        let personal_rating = raw_personal_rating.clamp(0, 5) as u8;
        Ok(GamePropertiesRecord {
            source_id,
            game_id,
            launch_args,
            env,
            custom_executable,
            custom_cover_path,
            custom_hero_path,
            proton_version,
            save_dir_override,
            favorite: i64_to_bool(favorite),
            hidden: i64_to_bool(hidden),
            collections,
            note_markdown,
            moonlight_app_name,
            play_status,
            personal_rating,
        })
    })())
}

fn map_installed_mod_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<Result<InstalledModRecord, StoreError>> {
    let source_id: String = row.get(0)?;
    let game_id: String = row.get(1)?;
    let mod_id: String = row.get(2)?;
    let name: String = row.get(3)?;
    let version: String = row.get(4)?;
    let target_subdir: String = row.get(5)?;
    let enabled: i64 = row.get(6)?;
    let install_path: String = row.get(7)?;
    let load_order: i64 = row.get(8)?;

    Ok(Ok(InstalledModRecord {
        source_id,
        game_id,
        mod_id,
        name,
        version,
        target_subdir,
        enabled: i64_to_bool(enabled),
        install_path,
        load_order: load_order.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
    }))
}

fn map_mod_profile_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<Result<ModProfileRecord, StoreError>> {
    let profile_id: String = row.get(0)?;
    let source_id: String = row.get(1)?;
    let game_id: String = row.get(2)?;
    let name: String = row.get(3)?;
    let enabled_mod_ids_json: String = row.get(4)?;
    let mod_order_json: String = row.get(5)?;
    let updated_at_raw: String = row.get(6)?;

    Ok((|| {
        let enabled_mod_ids: Vec<String> = serde_json::from_str(&enabled_mod_ids_json)?;
        let mod_order: Vec<String> = serde_json::from_str(&mod_order_json)?;
        let updated_at = parse_timestamp(&updated_at_raw)?;
        Ok(ModProfileRecord {
            profile_id,
            source_id,
            game_id,
            name,
            enabled_mod_ids,
            mod_order,
            updated_at,
        })
    })())
}

fn map_swarm_peer_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<Result<SwarmPeerRecord, StoreError>> {
    let source_id: String = row.get(0)?;
    let game_id: String = row.get(1)?;
    let version: String = row.get(2)?;
    let peer_node_id: String = row.get(3)?;
    let has_catalog: i64 = row.get(4)?;
    let has_game: i64 = row.get(5)?;
    let last_seen_at: String = row.get(6)?;

    Ok((|| {
        Ok(SwarmPeerRecord {
            source_id,
            game_id,
            version,
            peer_node_id,
            has_catalog: i64_to_bool(has_catalog),
            has_game: i64_to_bool(has_game),
            last_seen_at: parse_timestamp(&last_seen_at)?,
        })
    })())
}

fn format_sortable_timestamp(dt: DateTime<Utc>) -> String {
    dt.to_rfc3339_opts(SecondsFormat::Nanos, true)
}

fn bool_to_i64(val: bool) -> i64 {
    i64::from(val)
}

fn i64_to_bool(val: i64) -> bool {
    val != 0
}

fn u64_to_i64(val: u64) -> i64 {
    i64::try_from(val).unwrap_or(i64::MAX)
}

fn i64_to_u64(val: i64) -> u64 {
    u64::try_from(val).unwrap_or(0)
}

fn parse_timestamp(raw: &str) -> Result<DateTime<Utc>, StoreError> {
    DateTime::parse_from_rfc3339(raw)
        .map(|dt| dt.with_timezone(&Utc))
        .map_err(|_| StoreError::InvalidTimestamp(raw.to_string()))
}

fn parse_opt_timestamp(raw: Option<String>) -> Result<Option<DateTime<Utc>>, StoreError> {
    match raw {
        Some(s) => Ok(Some(parse_timestamp(&s)?)),
        None => Ok(None),
    }
}

pub fn clean_release_title(raw: &str) -> String {
    let trimmed_raw = raw.trim();
    if trimmed_raw.is_empty() {
        return String::new();
    }

    let without_brackets = strip_bracket_groups(trimmed_raw);
    let without_parens = strip_release_paren_groups(&without_brackets);
    let stripped = strip_trailing_release_metadata(&without_parens);
    let cleaned = collapse_spaces(&trim_title_edges(&stripped));

    if cleaned.is_empty() {
        trimmed_raw.to_string()
    } else {
        cleaned
    }
}

pub fn normalize_game_title(raw: &str) -> String {
    let cleaned = clean_release_title(raw);
    let mut out = String::with_capacity(cleaned.len() + 8);
    for ch in cleaned.to_lowercase().chars() {
        if ch == '&' {
            out.push_str(" and ");
        } else if ch.is_alphanumeric() {
            out.push(ch);
        } else {
            out.push(' ');
        }
    }
    collapse_spaces(&out)
}

pub fn parse_human_file_size(raw: &str) -> u64 {
    let trimmed = raw.trim().trim_start_matches('~').trim();
    if trimmed.is_empty() {
        return 0;
    }

    let mut num_end = 0;
    for (idx, ch) in trimmed.char_indices() {
        if ch.is_ascii_digit() || ch == '.' || ch == ',' {
            num_end = idx + ch.len_utf8();
        } else {
            break;
        }
    }
    if num_end == 0 {
        return 0;
    }

    let num_part = &trimmed[..num_end];
    let unit_part = trimmed[num_end..].trim().to_lowercase();
    let normalized_num = if num_part.contains('.') && num_part.contains(',') {
        num_part.replace(',', "")
    } else if num_part.contains(',') {
        num_part.replace(',', ".")
    } else {
        num_part.to_string()
    };

    let value: f64 = match normalized_num.parse::<f64>() {
        Ok(v) if v.is_finite() && v >= 0.0 => v,
        _ => return 0,
    };

    let multiplier: f64 = match unit_part.as_str() {
        "" | "b" | "byte" | "bytes" => 1.0,
        "k" | "kb" | "kib" | "кб" => 1024.0,
        "m" | "mb" | "mib" | "мб" => 1024.0 * 1024.0,
        "g" | "gb" | "gib" | "гб" => 1024.0 * 1024.0 * 1024.0,
        "t" | "tb" | "tib" | "тб" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return 0,
    };

    let bytes = value * multiplier;
    if !bytes.is_finite() || bytes <= 0.0 {
        return 0;
    }
    if bytes >= u64::MAX as f64 {
        u64::MAX
    } else {
        bytes.round() as u64
    }
}

fn strip_bracket_groups(input: &str) -> String {
    let mut current = input.to_string();
    loop {
        let mut found: Option<(usize, usize)> = None;
        let mut open_idx: Option<usize> = None;
        for (idx, ch) in current.char_indices() {
            if ch == '[' {
                open_idx = Some(idx);
            } else if ch == ']'
                && let Some(start) = open_idx
            {
                let inner = &current[start + 1..idx];
                let remove = start > 0 || is_release_group_noise(inner);
                if remove {
                    found = Some((start, idx + 1));
                    break;
                }
                open_idx = None;
            }
        }
        if let Some((start, end)) = found {
            let mut next = String::with_capacity(current.len());
            next.push_str(&current[..start]);
            next.push(' ');
            next.push_str(&current[end..]);
            current = next;
        } else {
            break;
        }
    }
    current
}

fn strip_release_paren_groups(input: &str) -> String {
    let mut current = input.to_string();
    loop {
        let mut found: Option<(usize, usize)> = None;
        let mut open_idx: Option<usize> = None;
        for (idx, ch) in current.char_indices() {
            if ch == '(' {
                open_idx = Some(idx);
            } else if ch == ')'
                && let Some(start) = open_idx
            {
                let inner = &current[start + 1..idx];
                if is_release_group_noise(inner) {
                    found = Some((start, idx + 1));
                    break;
                }
                open_idx = None;
            }
        }
        if let Some((start, end)) = found {
            let mut next = String::with_capacity(current.len());
            next.push_str(&current[..start]);
            next.push(' ');
            next.push_str(&current[end..]);
            current = next;
        } else {
            break;
        }
    }
    current
}

fn is_release_group_noise(inner: &str) -> bool {
    let trimmed = inner.trim();
    if trimmed.is_empty() {
        return true;
    }
    let lower = trimmed.to_lowercase();
    if starts_with_version_token(&lower)
        || is_pure_version(&lower)
        || starts_with_build_token(&lower)
    {
        return true;
    }

    let noise_phrases = [
        "repack",
        "fitgirl",
        "dodi",
        "xatab",
        "chovka",
        "elamigos",
        "steam-rip",
        "steamrip",
        "steam rip",
        "portable",
        "drm-free",
        "drm free",
        "pre-installed",
        "preinstalled",
        "all dlcs",
        "all dlc",
        "online-fix",
        "crackfix",
        "early access",
        "репак",
    ];
    if noise_phrases
        .iter()
        .any(|phrase| contains_word_phrase(&lower, phrase))
    {
        return true;
    }

    let tokens: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric() && c != '-' && c != '+')
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.is_empty() {
        return true;
    }

    let strong_tokens = [
        "gog", "dlc", "dlcs", "rus", "eng", "build", "codex", "rune", "flt", "tenoke", "empress",
        "skidrow", "plaza", "hoodlum", "goldberg",
    ];
    if tokens.iter().any(|t| {
        strong_tokens.contains(t)
            || (t.starts_with("multi")
                && t.len() > 5
                && t[5..].chars().all(|c| c.is_ascii_digit()))
            || is_version_word(t)
    }) {
        return true;
    }

    let weak_tokens = [
        "gog", "dlc", "dlcs", "rip", "rus", "eng", "ru", "en", "multi", "p", "l", "u", "build",
        "update", "hotfix", "patch", "crack", "x64", "x86", "64-bit", "32-bit", "win64", "bonus",
        "ost", "by", "from", "incl", "with", "and", "+",
    ];
    tokens
        .iter()
        .all(|t| weak_tokens.contains(t) || is_pure_version(t))
}

fn strip_trailing_release_metadata(input: &str) -> String {
    let mut current = collapse_spaces(&trim_title_edges(input));
    loop {
        let mut changed = false;

        if let Some(cut) = find_repack_credit_start(&current) {
            current.truncate(cut);
            current = collapse_spaces(&trim_title_edges(&current));
            changed = true;
        }

        if let Some(next) = strip_trailing_paren_year(&current) {
            current = collapse_spaces(&trim_title_edges(next));
            changed = true;
        }

        if let Some(next) = strip_trailing_plus_dlc(&current) {
            current = collapse_spaces(&trim_title_edges(next));
            changed = true;
        }

        if let Some(next) = strip_trailing_build(&current) {
            current = collapse_spaces(&trim_title_edges(next));
            changed = true;
        }

        if let Some(next) = strip_trailing_version(&current) {
            current = collapse_spaces(&trim_title_edges(next));
            changed = true;
        }

        if let Some(next) = strip_trailing_release_tag(&current) {
            current = collapse_spaces(&trim_title_edges(next));
            changed = true;
        }

        if !changed {
            break;
        }
    }
    current
}

fn find_repack_credit_start(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    for (idx, _) in s.char_indices() {
        let prev_ok = idx == 0
            || matches!(
                bytes.get(idx - 1),
                Some(b' ' | b'\t' | b'-' | b':' | b'/' | b'|' | b',' | b'+')
            );
        if !prev_ok {
            continue;
        }
        let rest = &s[idx..];
        let after_repack = if rest.len() >= 6 && rest[..6].eq_ignore_ascii_case("repack") {
            &rest[6..]
        } else {
            continue;
        };
        if after_repack.is_empty()
            || !after_repack
                .chars()
                .next()
                .is_some_and(char::is_whitespace)
        {
            continue;
        }
        let after_ws = after_repack.trim_start();
        let credit_match = starts_with_keyword_followed_by_boundary(after_ws, "by")
            || starts_with_keyword_followed_by_boundary(after_ws, "from")
            || starts_with_keyword_followed_by_boundary(after_ws, "от");
        if credit_match {
            return Some(idx);
        }
    }
    None
}

fn starts_with_keyword_followed_by_boundary(s: &str, keyword: &str) -> bool {
    let mut s_chars = s.chars();
    for k_ch in keyword.chars() {
        let Some(c) = s_chars.next() else {
            return false;
        };
        if c.to_lowercase().to_string() != k_ch.to_lowercase().to_string() {
            return false;
        }
    }
    match s_chars.next() {
        None => true,
        Some(next) => next.is_whitespace() || next == ':',
    }
}

fn strip_trailing_paren_year(s: &str) -> Option<&str> {
    if !s.ends_with(')') {
        return None;
    }
    let open = s.rfind('(')?;
    let inner = s[open + 1..s.len() - 1].trim();
    if inner.len() == 4
        && inner.chars().all(|c| c.is_ascii_digit())
        && let Ok(year) = inner.parse::<u16>()
        && (1970..=2099).contains(&year)
    {
        return Some(&s[..open]);
    }
    None
}

fn strip_trailing_plus_dlc(s: &str) -> Option<&str> {
    let plus_idx = s.rfind('+')?;
    let after = s[plus_idx + 1..].trim().to_lowercase();
    if after.is_empty() {
        return Some(&s[..plus_idx]);
    }
    let words: Vec<&str> = after.split_whitespace().collect();
    let is_dlc_tail = match words.as_slice() {
        ["dlc"] | ["dlcs"] | ["bonus"] | ["bonuses"] => true,
        ["all", "dlc"] | ["all", "dlcs"] | ["all", "bonus"] | ["all", "bonuses"] => true,
        [num, "dlc"] | [num, "dlcs"] | [num, "bonus"] | [num, "bonuses"]
            if num.chars().all(|c| c.is_ascii_digit()) =>
        {
            true
        }
        ["all", num, "dlc"] | ["all", num, "dlcs"] if num.chars().all(|c| c.is_ascii_digit()) => {
            true
        }
        _ => false,
    };
    if is_dlc_tail {
        Some(&s[..plus_idx])
    } else {
        None
    }
}

fn strip_trailing_build(s: &str) -> Option<&str> {
    let (prefix, last) = s.rsplit_once(char::is_whitespace)?;
    let last_trimmed = last.trim();
    if !last_trimmed
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_digit())
    {
        return None;
    }
    let prefix_trimmed = prefix.trim_end();
    if let Some((before_build, maybe_build)) = prefix_trimmed.rsplit_once(char::is_whitespace) {
        if maybe_build.eq_ignore_ascii_case("build") {
            return Some(before_build);
        }
    } else if prefix_trimmed.eq_ignore_ascii_case("build") {
        return Some("");
    }
    None
}

fn strip_trailing_version(s: &str) -> Option<&str> {
    let (prefix, last) = match s.rsplit_once(char::is_whitespace) {
        Some((p, l)) => (p, l),
        None => ("", s),
    };
    let last_lower = last.to_lowercase();
    if is_version_word(&last_lower) {
        return Some(prefix);
    }
    if is_pure_version(&last_lower) {
        let prefix_trimmed = prefix.trim_end();
        if let Some((before_v, maybe_v)) = prefix_trimmed.rsplit_once(char::is_whitespace) {
            if matches!(maybe_v.to_lowercase().as_str(), "v" | "ver" | "ver.") {
                return Some(before_v);
            }
        } else if matches!(prefix_trimmed.to_lowercase().as_str(), "v" | "ver" | "ver.") {
            return Some("");
        }
    }
    None
}

fn strip_trailing_release_tag(s: &str) -> Option<&str> {
    let suffixes = [
        "fitgirl repack",
        "dodi repack",
        "xatab repack",
        "pre-installed",
        "preinstalled",
        "steam-rip",
        "steamrip",
        "steam rip",
        "drm-free",
        "drm free",
        "portable",
        "all dlcs",
        "all dlc",
        "gog-rip",
        "gog rip",
        "rus/eng",
        "eng/rus",
        "rus+eng",
        "eng+rus",
        "repack",
        "gog",
    ];
    for suffix in suffixes {
        if s.len() >= suffix.len() {
            let cut = s.len() - suffix.len();
            if s.is_char_boundary(cut) && s[cut..].eq_ignore_ascii_case(suffix) {
                let boundary_ok = cut == 0
                    || s[..cut]
                        .chars()
                        .next_back()
                        .is_some_and(|c| c.is_whitespace() || matches!(c, '-' | ':' | '/' | '|' | ',' | '+'));
                if boundary_ok {
                    return Some(&s[..cut]);
                }
            }
        }
    }
    None
}

fn starts_with_version_token(lower: &str) -> bool {
    let rest = if let Some(r) = lower.strip_prefix("version") {
        r
    } else if let Some(r) = lower.strip_prefix("ver.") {
        r
    } else if let Some(r) = lower.strip_prefix("ver") {
        r
    } else if let Some(r) = lower.strip_prefix('v') {
        r
    } else {
        return false;
    };
    let rest = rest.trim_start_matches([' ', '.']);
    let token = rest
        .split(|c: char| c.is_whitespace() || matches!(c, '+' | '/' | '|' | ',' | ';'))
        .next()
        .unwrap_or("");
    has_dotted_digits_prefix(token)
}

fn starts_with_build_token(lower: &str) -> bool {
    let Some(rest) = lower.strip_prefix("build") else {
        return false;
    };
    let rest = rest.trim_start_matches([' ', '.', ':', '#']);
    rest.chars().next().is_some_and(|c| c.is_ascii_digit())
}

fn is_version_word(lower: &str) -> bool {
    let Some(rest) = lower.strip_prefix('v') else {
        return false;
    };
    has_dotted_digits_prefix(rest)
}

fn has_dotted_digits_prefix(s: &str) -> bool {
    let mut chars = s.chars().peekable();
    let mut first_digits = 0;
    while chars.peek().is_some_and(char::is_ascii_digit) {
        chars.next();
        first_digits += 1;
    }
    if first_digits == 0 || chars.next() != Some('.') {
        return false;
    }
    chars.peek().is_some_and(char::is_ascii_digit)
}

fn is_pure_version(lower: &str) -> bool {
    if !lower.contains('.') {
        return false;
    }
    let mut parts = lower.split('.');
    parts.all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

fn contains_word_phrase(haystack: &str, phrase: &str) -> bool {
    let mut start = 0;
    while let Some(pos) = haystack[start..].find(phrase) {
        let abs = start + pos;
        let before_ok = abs == 0
            || !haystack[..abs]
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric);
        let after_idx = abs + phrase.len();
        let after_ok = after_idx == haystack.len()
            || !haystack[after_idx..]
                .chars()
                .next()
                .is_some_and(char::is_alphanumeric);
        if before_ok && after_ok {
            return true;
        }
        start = abs + phrase.len();
    }
    false
}

fn trim_title_edges(s: &str) -> String {
    s.trim_matches(|c: char| {
        c.is_whitespace() || matches!(c, '-' | ':' | '/' | '|' | ',' | '+')
    })
    .to_string()
}

fn collapse_spaces(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn external_group_order_clause(sort: &str) -> &'static str {
    match sort {
        "title" => "title COLLATE NOCASE ASC, normalized_title ASC",
        "size" => "best_size_bytes DESC, title COLLATE NOCASE ASC, normalized_title ASC",
        "sources" | "options" => "option_count DESC, title COLLATE NOCASE ASC, normalized_title ASC",
        _ => "latest_upload_date DESC, title COLLATE NOCASE ASC, normalized_title ASC",
    }
}

fn build_external_grouped_sql(
    from_where: &str,
    order_clause: &str,
    limit_param: &str,
    offset_param: &str,
) -> String {
    format!(
        "WITH ranked AS (
            SELECT
                d.normalized_title,
                d.clean_title,
                d.download_key,
                d.source_id,
                d.source_name,
                d.cover_url,
                d.hero_url,
                d.summary,
                d.genres_json,
                d.steam_app_id,
                COUNT(*) OVER (PARTITION BY d.normalized_title) AS option_count,
                MAX(d.file_size_bytes) OVER (PARTITION BY d.normalized_title) AS best_size_bytes,
                MAX(d.upload_date) OVER (PARTITION BY d.normalized_title) AS latest_upload_date,
                MAX(NULLIF(d.cover_url, '')) OVER (PARTITION BY d.normalized_title) AS any_cover_url,
                MAX(NULLIF(d.hero_url, '')) OVER (PARTITION BY d.normalized_title) AS any_hero_url,
                MAX(NULLIF(d.summary, '')) OVER (PARTITION BY d.normalized_title) AS any_summary,
                MAX(d.steam_app_id) OVER (PARTITION BY d.normalized_title) AS any_steam_app_id,
                MAX(CASE WHEN d.genres_json != '[]' AND d.genres_json != '' THEN d.genres_json END)
                    OVER (PARTITION BY d.normalized_title) AS any_genres_json,
                MAX(d.is_instant_play) OVER (PARTITION BY d.normalized_title) AS has_instant_play,
                ROW_NUMBER() OVER (
                    PARTITION BY d.normalized_title
                    ORDER BY
                        CASE WHEN d.cover_url IS NOT NULL AND d.cover_url != '' THEN 0 ELSE 1 END ASC,
                        CASE WHEN d.hero_url IS NOT NULL AND d.hero_url != '' THEN 0 ELSE 1 END ASC,
                        CASE WHEN d.upload_date IS NOT NULL THEN 0 ELSE 1 END ASC,
                        d.upload_date DESC,
                        d.file_size_bytes DESC,
                        d.download_key ASC
                ) AS rn
            {from_where}
        ),
        source_stats AS (
            SELECT
                normalized_title,
                COUNT(DISTINCT source_id) AS distinct_source_count
            FROM ranked
            GROUP BY normalized_title
        ),
        grouped AS (
            SELECT
                r.normalized_title,
                COALESCE(NULLIF(mc.resolved_title, ''), r.clean_title) AS title,
                COALESCE(NULLIF(r.cover_url, ''), r.any_cover_url, NULLIF(mc.cover_url, '')) AS cover_url,
                COALESCE(NULLIF(r.hero_url, ''), r.any_hero_url, NULLIF(mc.hero_url, '')) AS hero_url,
                COALESCE(NULLIF(r.summary, ''), r.any_summary, NULLIF(mc.summary, '')) AS summary,
                COALESCE(
                    CASE WHEN r.genres_json != '[]' AND r.genres_json != '' THEN r.genres_json END,
                    r.any_genres_json,
                    CASE WHEN mc.genres_json != '[]' AND mc.genres_json != '' THEN mc.genres_json END,
                    '[]'
                ) AS genres_json,
                COALESCE(r.steam_app_id, r.any_steam_app_id, mc.steam_app_id) AS steam_app_id,
                r.option_count,
                COALESCE(ss.distinct_source_count, 1) AS source_count,
                r.best_size_bytes,
                r.latest_upload_date,
                r.download_key AS primary_download_key,
                r.source_id AS primary_source_id,
                r.source_name AS primary_source_name,
                r.has_instant_play
            FROM ranked r
            LEFT JOIN metadata_cache mc ON mc.normalized_title = r.normalized_title
            LEFT JOIN source_stats ss ON ss.normalized_title = r.normalized_title
            WHERE r.rn = 1
        )
        SELECT
            normalized_title,
            title,
            cover_url,
            hero_url,
            summary,
            genres_json,
            steam_app_id,
            option_count,
            source_count,
            best_size_bytes,
            latest_upload_date,
            primary_download_key,
            primary_source_id,
            primary_source_name,
            has_instant_play,
            COUNT(*) OVER() AS total_count
        FROM grouped
        ORDER BY {order_clause}
        LIMIT {limit_param} OFFSET {offset_param}"
    )
}

enum ExternalQueryMode<'a> {
    All,
    Fts(&'a str),
    Like(String),
}

#[allow(clippy::too_many_arguments)]
fn execute_external_grouped_query(
    conn: &Connection,
    mode: ExternalQueryMode<'_>,
    source_id: Option<&str>,
    genre: Option<&str>,
    min_size_bytes: Option<u64>,
    max_size_bytes: Option<u64>,
    controller_only: bool,
    instant_play_only: bool,
    exclude_json: Option<&str>,
    order_clause: &str,
    limit: usize,
    offset: usize,
) -> Result<ExternalSearchPage, StoreError> {
    let mut from_sql = match &mode {
        ExternalQueryMode::Fts(_) => {
            "FROM external_downloads_fts f JOIN external_downloads d ON d.download_key = f.download_key"
                .to_string()
        }
        ExternalQueryMode::All | ExternalQueryMode::Like(_) => {
            "FROM external_downloads d".to_string()
        }
    };
    if controller_only {
        from_sql.push_str(" JOIN metadata_cache mc_ctrl ON mc_ctrl.normalized_title = d.normalized_title");
    }

    let mut filter_params: Vec<Value> = Vec::new();
    let mut where_clauses: Vec<String> = Vec::new();

    match mode {
        ExternalQueryMode::All => {}
        ExternalQueryMode::Fts(fts_query) => {
            filter_params.push(Value::Text(fts_query.to_string()));
            where_clauses.push(format!("external_downloads_fts MATCH ?{}", filter_params.len()));
        }
        ExternalQueryMode::Like(pattern) => {
            filter_params.push(Value::Text(pattern));
            let idx = filter_params.len();
            where_clauses.push(format!(
                "(LOWER(d.clean_title) LIKE ?{idx} ESCAPE '\\' OR LOWER(d.raw_title) LIKE ?{idx} ESCAPE '\\' OR LOWER(d.source_name) LIKE ?{idx} ESCAPE '\\')"
            ));
        }
    }

    if controller_only {
        where_clauses.push(
            "mc_ctrl.controller_support IS NOT NULL AND TRIM(mc_ctrl.controller_support) != ''"
                .to_string(),
        );
    }
    if instant_play_only {
        where_clauses.push("d.is_instant_play = 1".to_string());
    }
    if let Some(sid) = source_id {
        filter_params.push(Value::Text(sid.to_string()));
        where_clauses.push(format!("d.source_id = ?{}", filter_params.len()));
    }
    if let Some(target_genre) = genre {
        filter_params.push(Value::Text(target_genre.to_string()));
        let idx = filter_params.len();
        where_clauses.push(format!(
            "EXISTS (SELECT 1 FROM json_each(d.genres_json) WHERE LOWER(json_each.value) = LOWER(?{idx}))"
        ));
    }
    if let Some(min_bytes) = min_size_bytes {
        filter_params.push(Value::Integer(u64_to_i64(min_bytes)));
        where_clauses.push(format!("d.file_size_bytes >= ?{}", filter_params.len()));
    }
    if let Some(max_bytes) = max_size_bytes {
        filter_params.push(Value::Integer(u64_to_i64(max_bytes)));
        where_clauses.push(format!("d.file_size_bytes <= ?{}", filter_params.len()));
    }
    if let Some(excl) = exclude_json {
        filter_params.push(Value::Text(excl.to_string()));
        where_clauses.push(format!(
            "d.normalized_title NOT IN (SELECT value FROM json_each(?{}))",
            filter_params.len()
        ));
    }

    let from_where = if where_clauses.is_empty() {
        from_sql
    } else {
        format!("{from_sql} WHERE {}", where_clauses.join(" AND "))
    };

    let mut query_params = filter_params.clone();
    query_params.push(Value::Integer(u64_to_i64(limit as u64)));
    let limit_param = format!("?{}", query_params.len());
    query_params.push(Value::Integer(u64_to_i64(offset as u64)));
    let offset_param = format!("?{}", query_params.len());

    let sql = build_external_grouped_sql(&from_where, order_clause, &limit_param, &offset_param);
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(
        params_from_iter(query_params.iter()),
        map_store_group_summary_row,
    )?;
    let parsed = collect_rows(rows)?;
    let total_count = if let Some((_, count)) = parsed.first() {
        *count
    } else if offset > 0 {
        let count_sql = format!("SELECT COUNT(DISTINCT d.normalized_title) {from_where}");
        let count: i64 =
            conn.query_row(&count_sql, params_from_iter(filter_params.iter()), |row| {
                row.get(0)
            })?;
        usize::try_from(count).unwrap_or(0)
    } else {
        0
    };
    let items = parsed.into_iter().map(|(item, _)| item).collect();
    Ok(ExternalSearchPage { total_count, items })
}

fn map_external_source_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<Result<ExternalSourceRecord, StoreError>> {
    let source_id: String = row.get(0)?;
    let name: String = row.get(1)?;
    let url: String = row.get(2)?;
    let entry_count: i64 = row.get(3)?;
    let last_synced_at: String = row.get(4)?;

    Ok((|| {
        Ok(ExternalSourceRecord {
            source_id,
            name,
            url,
            entry_count: usize::try_from(entry_count).unwrap_or(0),
            last_synced_at: parse_timestamp(&last_synced_at)?,
        })
    })())
}

fn map_external_download_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<Result<ExternalDownloadRecord, StoreError>> {
    let download_key: String = row.get(0)?;
    let source_id: String = row.get(1)?;
    let source_name: String = row.get(2)?;
    let raw_title: String = row.get(3)?;
    let clean_title: String = row.get(4)?;
    let normalized_title: String = row.get(5)?;
    let file_size_text: String = row.get(6)?;
    let file_size_bytes: i64 = row.get(7)?;
    let uris_json: String = row.get(8)?;
    let upload_date: Option<String> = row.get(9)?;
    let steam_app_id: Option<i64> = row.get(10)?;
    let cover_url: Option<String> = row.get(11)?;
    let hero_url: Option<String> = row.get(12)?;
    let summary: Option<String> = row.get(13)?;
    let genres_json: String = row.get(14)?;

    Ok((|| {
        let uris: Vec<String> = serde_json::from_str(&uris_json)?;
        let genres: Vec<String> = serde_json::from_str(&genres_json)?;
        Ok(ExternalDownloadRecord {
            download_key,
            source_id,
            source_name,
            raw_title,
            clean_title,
            normalized_title,
            file_size_text,
            file_size_bytes: i64_to_u64(file_size_bytes),
            uris,
            upload_date,
            steam_app_id: steam_app_id.map(i64_to_u64),
            cover_url,
            hero_url,
            summary,
            genres,
        })
    })())
}

fn map_cached_metadata_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<Result<CachedGameMetadata, StoreError>> {
    let normalized_title: String = row.get(0)?;
    let steam_app_id: Option<i64> = row.get(1)?;
    let resolved_title: String = row.get(2)?;
    let cover_url: Option<String> = row.get(3)?;
    let hero_url: Option<String> = row.get(4)?;
    let summary: Option<String> = row.get(5)?;
    let genres_json: String = row.get(6)?;
    let fetched_at: String = row.get(7)?;
    let screenshots_json: String = row.get(8)?;
    let release_date: Option<String> = row.get(9)?;
    let developer: Option<String> = row.get(10)?;
    let metacritic_score: Option<i64> = row.get(11)?;
    let review_score_percent: Option<i64> = row.get(12)?;
    let review_summary: Option<String> = row.get(13)?;
    let review_count: Option<i64> = row.get(14)?;
    let controller_support: Option<String> = row.get(15)?;
    let trailer_url: Option<String> = row.get(16)?;
    let min_requirements: Option<String> = row.get(17)?;
    let rec_requirements: Option<String> = row.get(18)?;
    let protondb_tier: Option<String> = row.get(19)?;

    Ok((|| {
        let genres: Vec<String> = serde_json::from_str(&genres_json)?;
        let screenshots: Vec<String> = serde_json::from_str(&screenshots_json)?;
        Ok(CachedGameMetadata {
            normalized_title,
            steam_app_id: steam_app_id.map(i64_to_u64),
            resolved_title,
            cover_url,
            hero_url,
            summary,
            genres,
            fetched_at: parse_timestamp(&fetched_at)?,
            screenshots,
            release_date,
            developer,
            metacritic_score: metacritic_score.and_then(|v| u32::try_from(v).ok()),
            review_score_percent: review_score_percent.and_then(|v| u32::try_from(v).ok()),
            review_summary,
            review_count: review_count.and_then(|v| u32::try_from(v).ok()),
            controller_support,
            trailer_url,
            min_requirements,
            rec_requirements,
            protondb_tier,
        })
    })())
}

fn map_play_session_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<Result<PlaySessionRecord, StoreError>> {
    let session_id: i64 = row.get(0)?;
    let source_id: String = row.get(1)?;
    let game_id: String = row.get(2)?;
    let started_at: String = row.get(3)?;
    let ended_at: String = row.get(4)?;
    let duration_seconds: i64 = row.get(5)?;

    Ok((|| {
        Ok(PlaySessionRecord {
            session_id,
            source_id,
            game_id,
            started_at: parse_timestamp(&started_at)?,
            ended_at: parse_timestamp(&ended_at)?,
            duration_seconds: i64_to_u64(duration_seconds),
        })
    })())
}

fn map_store_group_summary_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<Result<(StoreGroupSummary, usize), StoreError>> {
    let normalized_title: String = row.get(0)?;
    let title: String = row.get(1)?;
    let cover_url: Option<String> = row.get(2)?;
    let hero_url: Option<String> = row.get(3)?;
    let summary: Option<String> = row.get(4)?;
    let genres_json: String = row.get(5)?;
    let steam_app_id: Option<i64> = row.get(6)?;
    let option_count: i64 = row.get(7)?;
    let source_count: i64 = row.get(8)?;
    let best_size_bytes: i64 = row.get(9)?;
    let latest_upload_date: Option<String> = row.get(10)?;
    let primary_download_key: String = row.get(11)?;
    let primary_source_id: String = row.get(12)?;
    let primary_source_name: String = row.get(13)?;
    let has_instant_play: i64 = row.get(14)?;
    let total_count: i64 = row.get(15)?;

    Ok((|| {
        let genres: Vec<String> = serde_json::from_str(&genres_json)?;
        let parsed_option_count = usize::try_from(option_count).unwrap_or(0);
        let parsed_source_count = if parsed_option_count > 0 {
            u32::try_from(source_count).unwrap_or(1).max(1)
        } else {
            0
        };
        Ok((
            StoreGroupSummary {
                normalized_title,
                title,
                cover_url,
                hero_url,
                summary,
                genres,
                steam_app_id: steam_app_id.map(i64_to_u64),
                option_count: parsed_option_count,
                source_count: parsed_source_count,
                best_size_bytes: i64_to_u64(best_size_bytes),
                latest_upload_date,
                primary_download_key,
                primary_source_id,
                primary_source_name,
                has_instant_play: has_instant_play != 0,
            },
            usize::try_from(total_count).unwrap_or(0),
        ))
    })())
}

fn map_featured_store_candidate_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<Result<FeaturedStoreCandidate, StoreError>> {
    let normalized_title: String = row.get(0)?;
    let title: String = row.get(1)?;
    let cover_url: Option<String> = row.get(2)?;
    let hero_url: Option<String> = row.get(3)?;
    let summary: Option<String> = row.get(4)?;
    let genres_json: String = row.get(5)?;
    let steam_app_id: Option<i64> = row.get(6)?;
    let option_count: i64 = row.get(7)?;
    let distinct_source_count: i64 = row.get(8)?;
    let best_size_bytes: i64 = row.get(9)?;
    let latest_upload_date: Option<String> = row.get(10)?;
    let primary_download_key: String = row.get(11)?;
    let primary_source_id: String = row.get(12)?;
    let primary_source_name: String = row.get(13)?;
    let has_instant_play: i64 = row.get(14)?;

    Ok((|| {
        let genres: Vec<String> = serde_json::from_str(&genres_json)?;
        let parsed_option_count = usize::try_from(option_count).unwrap_or(0);
        let parsed_distinct = usize::try_from(distinct_source_count).unwrap_or(1).max(1);
        let parsed_source_count = if parsed_option_count > 0 {
            u32::try_from(parsed_distinct).unwrap_or(u32::MAX).max(1)
        } else {
            0
        };
        Ok(FeaturedStoreCandidate {
            summary: StoreGroupSummary {
                normalized_title,
                title,
                cover_url,
                hero_url,
                summary,
                genres,
                steam_app_id: steam_app_id.map(i64_to_u64),
                option_count: parsed_option_count,
                source_count: parsed_source_count,
                best_size_bytes: i64_to_u64(best_size_bytes),
                latest_upload_date,
                primary_download_key,
                primary_source_id,
                primary_source_name,
                has_instant_play: has_instant_play != 0,
            },
            distinct_source_count: parsed_distinct,
        })
    })())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    use opendepot_spec::{
        CriticalFile, DistributionInfo, ExternalIds, GameMetadata, LaunchConfig, ManifestPayload,
        QuorumPolicy, RevocationPayload, RevokedRelease, RootKey, SCHEMA_VERSION, SourcePayload,
        TransportsConfig,
    };
    use std::collections::BTreeMap;
    use tempfile::tempdir;

    fn sample_source(source_id: &str, name: &str, seq: u64) -> SourceDocument {
        SourceDocument {
            payload: SourcePayload {
                schema_version: SCHEMA_VERSION,
                source_id: source_id.to_string(),
                name: name.to_string(),
                description: format!("Description for {name}"),
                seq,
                expires_at: Utc::now() + Duration::days(30),
                quorum: QuorumPolicy {
                    manifest_required: 2,
                    revocation_required: 2,
                    catalog_required: 1,
                },
                root_keys: vec![RootKey {
                    key_id: "root-1".to_string(),
                    algorithm: "ed25519".to_string(),
                    public_key: "abcd".to_string(),
                }],
                curator_keys: vec![],
                transports: TransportsConfig {
                    https_mirrors: vec!["https://mirror.example".to_string()],
                    dht_bep44: None,
                    iroh_node_id: None,
                },
            },
            signatures: vec![],
        }
    }

    fn sample_catalog_entry(
        game_id: &str,
        title: &str,
        summary: &str,
        genres: &[&str],
    ) -> CatalogEntry {
        CatalogEntry {
            game_id: game_id.to_string(),
            title: title.to_string(),
            version: "1.0.0".to_string(),
            platform: "linux-x86_64".to_string(),
            summary: summary.to_string(),
            genres: genres.iter().map(|s| s.to_string()).collect(),
            license: "MIT".to_string(),
            cover_url: Some("https://mirror.example/cover.png".to_string()),
            hero_url: Some("https://mirror.example/hero.png".to_string()),
            total_size_bytes: 1_048_576,
            manifest_path: format!("manifests/{game_id}.json"),
            manifest_sha256: "0123456789abcdef".to_string(),
            trust_summary: TrustSummary {
                quorum_met: true,
                valid_attestations: 2,
                required_attestations: 2,
                revoked: false,
                curators: vec!["curator-a".to_string(), "curator-b".to_string()],
            },
        }
    }

    fn sample_manifest(source_id: &str, game_id: &str) -> ManifestDocument {
        ManifestDocument {
            payload: ManifestPayload {
                schema_version: SCHEMA_VERSION,
                source_id: source_id.to_string(),
                game_id: game_id.to_string(),
                title: "Sample Game".to_string(),
                version: "1.0.0".to_string(),
                platform: "linux-x86_64".to_string(),
                release_date: Utc::now(),
                metadata: GameMetadata {
                    summary: "A test game".to_string(),
                    genres: vec!["Action".to_string()],
                    license: "MIT".to_string(),
                    external_ids: ExternalIds::default(),
                    cover_url: None,
                    hero_url: None,
                    logo_url: None,
                },
                distribution: DistributionInfo {
                    protocol: "bittorrent".to_string(),
                    infohash_v1: Some("a".repeat(40)),
                    infohash_v2: None,
                    torrent_url: None,
                    magnet_uri: None,
                    iroh_node_id: None,
                    web_seeds: vec![],
                    total_size_bytes: 2048,
                    critical_files: vec![CriticalFile {
                        path: "bin/game".to_string(),
                        sha256: "b".repeat(64),
                    }],
                    files_manifest: vec![],
                },
                launch: LaunchConfig {
                    executable: "bin/game".to_string(),
                    args: vec![],
                    working_dir: ".".to_string(),
                    env: BTreeMap::new(),
                    prerequisites: vec![],
                    linux_compat: None,
                    save_paths: vec![],
                },
                mods: vec![],
            },
            attestations: vec![],
        }
    }

    #[test]
    fn open_file_store_and_settings_roundtrip() {
        let dir = tempdir().unwrap();
        let db_path = dir.path().join("nested").join("opendepot.db");
        let store = Store::open(&db_path).unwrap();
        assert_eq!(store.get_setting("theme").unwrap(), None);
        store.set_setting("theme", "dark").unwrap();
        assert_eq!(store.get_setting("theme").unwrap().as_deref(), Some("dark"));
        store.set_setting("theme", "light").unwrap();
        assert_eq!(
            store.get_setting("theme").unwrap().as_deref(),
            Some("light")
        );
    }

    #[test]
    fn source_crud_max_seen_seq_and_cascade_delete() {
        let store = Store::open_in_memory().unwrap();
        let src = sample_source("src-alpha", "Alpha Depot", 5);
        store.upsert_source(&src).unwrap();

        let loaded = store.get_source("src-alpha").unwrap().unwrap();
        assert_eq!(loaded.name, "Alpha Depot");
        assert_eq!(loaded.sync_state.max_source_seq, 5);

        let now = Utc::now();
        store
            .update_source_state(
                "src-alpha",
                &SourceSyncState {
                    max_source_seq: 3,
                    max_catalog_seq: 12,
                    max_revocation_seq: 7,
                    last_synced_at: Some(now),
                    transport_used: Some("https".to_string()),
                },
            )
            .unwrap();

        let state = store.get_source_state("src-alpha").unwrap().unwrap();
        assert_eq!(state.max_source_seq, 5);
        assert_eq!(state.max_catalog_seq, 12);
        assert_eq!(state.max_revocation_seq, 7);
        assert_eq!(state.transport_used.as_deref(), Some("https"));

        let older_src = sample_source("src-alpha", "Alpha Depot Renamed", 2);
        store.upsert_source(&older_src).unwrap();
        let state_after = store.get_source_state("src-alpha").unwrap().unwrap();
        assert_eq!(state_after.max_source_seq, 5);
        assert_eq!(state_after.max_catalog_seq, 12);
        assert_eq!(state_after.max_revocation_seq, 7);

        store
            .replace_catalog_entries(
                "src-alpha",
                &[sample_catalog_entry(
                    "star-runner",
                    "Star Runner",
                    "Fast arcade space racer",
                    &["Arcade", "Racing"],
                )],
            )
            .unwrap();
        store
            .save_manifest(&sample_manifest("src-alpha", "star-runner"))
            .unwrap();
        store
            .save_revocations(
                "src-alpha",
                &RevocationList {
                    payload: RevocationPayload {
                        schema_version: SCHEMA_VERSION,
                        source_id: "src-alpha".to_string(),
                        seq: 9,
                        expires_at: Utc::now() + Duration::days(7),
                        revoked_releases: vec![RevokedRelease {
                            game_id: "old-game".to_string(),
                            version: "0.1.0".to_string(),
                            platform: "linux-x86_64".to_string(),
                            reason: "compromised build".to_string(),
                            revoked_at: Utc::now(),
                        }],
                        revoked_keys: vec![],
                    },
                    signatures: vec![],
                },
            )
            .unwrap();

        assert_eq!(
            store.get_source_state("src-alpha").unwrap().unwrap().max_revocation_seq,
            9
        );
        assert!(store.get_revocations("src-alpha").unwrap().is_some());
        assert!(
            store
                .get_manifest("src-alpha", "star-runner", "1.0.0", "linux-x86_64")
                .unwrap()
                .is_some()
        );
        assert_eq!(store.search_catalog("Star", None, None).unwrap().len(), 1);

        assert!(store.remove_source("src-alpha").unwrap());
        assert!(!store.remove_source("src-alpha").unwrap());
        assert!(store.get_source("src-alpha").unwrap().is_none());
        assert!(store.get_revocations("src-alpha").unwrap().is_none());
        assert!(
            store
                .get_manifest("src-alpha", "star-runner", "1.0.0", "linux-x86_64")
                .unwrap()
                .is_none()
        );
        assert!(store.search_catalog("", None, None).unwrap().is_empty());
        assert!(store.search_catalog("Star", None, None).unwrap().is_empty());
    }

    #[test]
    fn fts5_search_filters_and_special_char_fallback() {
        let store = Store::open_in_memory().unwrap();
        store
            .upsert_source(&sample_source("src-1", "One", 1))
            .unwrap();
        store
            .upsert_source(&sample_source("src-2", "Two", 1))
            .unwrap();

        store
            .replace_catalog_entries(
                "src-1",
                &[
                    sample_catalog_entry(
                        "nebula",
                        "Nebula Tactics",
                        "Turn based space strategy with C++ mod tools",
                        &["Strategy", "Sci-Fi"],
                    ),
                    sample_catalog_entry(
                        "cavern",
                        "Cavern Drifter",
                        "Procedural underground roguelike adventure",
                        &["Roguelike", "Action"],
                    ),
                ],
            )
            .unwrap();
        store
            .replace_catalog_entries(
                "src-2",
                &[sample_catalog_entry(
                    "nebula-zero",
                    "Nebula Zero",
                    "High speed arena shooter",
                    &["Action", "Sci-Fi"],
                )],
            )
            .unwrap();

        let all = store.search_catalog("", None, None).unwrap();
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].entry.title, "Cavern Drifter");
        assert_eq!(all[1].entry.title, "Nebula Tactics");
        assert_eq!(all[2].entry.title, "Nebula Zero");

        let prefix = store.search_catalog("Neb", None, None).unwrap();
        assert_eq!(prefix.len(), 2);

        let by_source = store.search_catalog("Neb", Some("src-1"), None).unwrap();
        assert_eq!(by_source.len(), 1);
        assert_eq!(by_source[0].entry.game_id, "nebula");

        let by_genre = store.search_catalog("", None, Some("action")).unwrap();
        assert_eq!(by_genre.len(), 2);

        let special = store.search_catalog("C++", None, None).unwrap();
        assert_eq!(special.len(), 1);
        assert_eq!(special[0].entry.game_id, "nebula");

        let punctuation = store.search_catalog("foo:bar*\"()", None, None).unwrap();
        assert!(punctuation.is_empty());

        store
            .replace_catalog_entries(
                "src-1",
                &[sample_catalog_entry(
                    "replaced",
                    "Replaced Title",
                    "Only entry remaining for src-1",
                    &["Puzzle"],
                )],
            )
            .unwrap();
        let after_replace = store.search_catalog("Cavern", None, None).unwrap();
        assert!(after_replace.is_empty());
        let found_new = store.search_catalog("Repl", Some("src-1"), None).unwrap();
        assert_eq!(found_new.len(), 1);
    }

    #[test]
    fn installed_games_and_playtime_tracking() {
        let store = Store::open_in_memory().unwrap();
        let installed_at = Utc::now();
        let rec = InstalledGameRecord {
            source_id: "src-1".to_string(),
            game_id: "game-a".to_string(),
            version: "1.2.0".to_string(),
            platform: "linux-x86_64".to_string(),
            title: "Game A".to_string(),
            install_path: "/games/game-a".to_string(),
            size_bytes: 500_000,
            playtime_seconds: 120,
            last_played_at: None,
            installed_at,
        };
        store.upsert_installed_game(&rec).unwrap();

        let list = store.list_installed_games().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].playtime_seconds, 120);

        let played_at = Utc::now();
        assert!(store.add_playtime("src-1", "game-a", 300, played_at).unwrap());
        let updated = store
            .get_installed_game("src-1", "game-a")
            .unwrap()
            .unwrap();
        assert_eq!(updated.playtime_seconds, 420);
        assert!(updated.last_played_at.is_some());

        assert!(store.remove_installed_game("src-1", "game-a").unwrap());
        assert!(
            store
                .get_installed_game("src-1", "game-a")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn downloads_crud() {
        let store = Store::open_in_memory().unwrap();
        let now = Utc::now();
        let dl = DownloadRecord {
            download_id: "dl-1".to_string(),
            source_id: "src-1".to_string(),
            game_id: "game-a".to_string(),
            title: "Game A".to_string(),
            version: "1.0.0".to_string(),
            platform: "macos-aarch64".to_string(),
            infohash: "deadbeef".to_string(),
            state: "downloading".to_string(),
            progress_percent: 42.5,
            downloaded_bytes: 425,
            total_bytes: 1000,
            install_path: "/games/game-a".to_string(),
            error_message: None,
            updated_at: now,
        };
        store.upsert_download(&dl).unwrap();

        let fetched = store.get_download("dl-1").unwrap().unwrap();
        assert_eq!(fetched.progress_percent, 42.5);
        assert_eq!(fetched.state, "downloading");

        let mut completed = dl.clone();
        completed.state = "completed".to_string();
        completed.progress_percent = 100.0;
        completed.downloaded_bytes = 1000;
        completed.updated_at = now + Duration::seconds(10);
        store.upsert_download(&completed).unwrap();

        let list = store.list_downloads().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].state, "completed");

        assert!(store.remove_download("dl-1").unwrap());
        assert!(store.get_download("dl-1").unwrap().is_none());
    }

    #[test]
    fn hero_url_persistence_and_legacy_migration() {
        let dir = tempdir().unwrap();
        let db_path = dir.path().join("legacy.db");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE catalog_entries (
                    source_id TEXT NOT NULL,
                    game_id TEXT NOT NULL,
                    version TEXT NOT NULL,
                    platform TEXT NOT NULL,
                    title TEXT NOT NULL,
                    summary TEXT NOT NULL,
                    genres_json TEXT NOT NULL,
                    license TEXT NOT NULL,
                    cover_url TEXT,
                    total_size_bytes INTEGER NOT NULL,
                    manifest_path TEXT NOT NULL,
                    manifest_sha256 TEXT NOT NULL,
                    trust_summary_json TEXT NOT NULL,
                    PRIMARY KEY (source_id, game_id, version, platform)
                );",
            )
            .unwrap();
        }

        let store = Store::open(&db_path).unwrap();
        store
            .replace_catalog_entries(
                "src-1",
                &[sample_catalog_entry(
                    "hero-game",
                    "Hero Game",
                    "Has hero banner art",
                    &["Adventure"],
                )],
            )
            .unwrap();

        let listed = store.search_catalog("", None, None).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(
            listed[0].entry.hero_url.as_deref(),
            Some("https://mirror.example/hero.png")
        );

        let fts_found = store.search_catalog("Hero", None, None).unwrap();
        assert_eq!(fts_found.len(), 1);
        assert_eq!(
            fts_found[0].entry.hero_url.as_deref(),
            Some("https://mirror.example/hero.png")
        );
    }

    #[test]
    fn library_folders_crud_and_default_selection() {
        let store = Store::open_in_memory().unwrap();
        let now = Utc::now();
        let primary = LibraryFolderRecord {
            folder_id: "folder-main".to_string(),
            label: "Main SSD".to_string(),
            path: "/games/ssd".to_string(),
            is_default: true,
            added_at: now,
        };
        let secondary = LibraryFolderRecord {
            folder_id: "folder-hdd".to_string(),
            label: "Archive HDD".to_string(),
            path: "/games/hdd".to_string(),
            is_default: false,
            added_at: now + Duration::seconds(5),
        };

        store.upsert_library_folder(&primary).unwrap();
        store.upsert_library_folder(&secondary).unwrap();

        let folders = store.list_library_folders().unwrap();
        assert_eq!(folders.len(), 2);
        assert_eq!(folders[0].folder_id, "folder-main");
        assert!(folders[0].is_default);
        assert!(!folders[1].is_default);

        assert!(!store.set_default_library_folder("missing").unwrap());
        assert!(store.set_default_library_folder("folder-hdd").unwrap());

        let switched = store.list_library_folders().unwrap();
        assert_eq!(switched[0].folder_id, "folder-hdd");
        assert!(switched[0].is_default);
        assert_eq!(switched[1].folder_id, "folder-main");
        assert!(!switched[1].is_default);

        assert!(store.remove_library_folder("folder-main").unwrap());
        assert!(!store.remove_library_folder("folder-main").unwrap());
        assert_eq!(store.list_library_folders().unwrap().len(), 1);
    }

    #[test]
    fn game_properties_crud_and_list_all() {
        let store = Store::open_in_memory().unwrap();
        assert!(
            store
                .get_game_properties("src-1", "game-a")
                .unwrap()
                .is_none()
        );

        let mut env = BTreeMap::new();
        env.insert("MANGOHUD".to_string(), "1".to_string());
        env.insert("DXVK_HUD".to_string(), "fps".to_string());

        let props = GamePropertiesRecord {
            source_id: "src-1".to_string(),
            game_id: "game-a".to_string(),
            launch_args: "--fullscreen --skip-intro".to_string(),
            env: env.clone(),
            custom_executable: Some("bin/custom-launch".to_string()),
            custom_cover_path: Some("/art/cover.jpg".to_string()),
            custom_hero_path: Some("/art/hero.jpg".to_string()),
            proton_version: Some("GE-Proton9-10".to_string()),
            save_dir_override: Some("/saves/game-a".to_string()),
            favorite: true,
            hidden: false,
            collections: vec!["RPG".to_string(), "Co-op".to_string()],
            note_markdown: "Finished act 1".to_string(),
            moonlight_app_name: Some("Game A Desktop".to_string()),
            play_status: "playing".to_string(),
            personal_rating: 5,
        };
        store.upsert_game_properties(&props).unwrap();

        let fetched = store
            .get_game_properties("src-1", "game-a")
            .unwrap()
            .unwrap();
        assert_eq!(fetched, props);

        let second = GamePropertiesRecord {
            source_id: "src-2".to_string(),
            game_id: "game-b".to_string(),
            hidden: true,
            ..GamePropertiesRecord::default()
        };
        store.upsert_game_properties(&second).unwrap();

        let all = store.list_all_game_properties().unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].game_id, "game-a");
        assert_eq!(all[0].play_status, "playing");
        assert_eq!(all[0].personal_rating, 5);
        assert_eq!(all[1].game_id, "game-b");
        assert!(all[1].hidden);
        assert_eq!(all[1].play_status, "");
        assert_eq!(all[1].personal_rating, 0);
    }

    #[test]
    fn play_status_and_personal_rating_validation_clamping_and_migration() {
        let store = Store::open_in_memory().unwrap();
        for status in VALID_PLAY_STATUSES {
            let rec = GamePropertiesRecord {
                source_id: "src-1".to_string(),
                game_id: "game-status".to_string(),
                play_status: (*status).to_string(),
                personal_rating: 3,
                ..GamePropertiesRecord::default()
            };
            store.upsert_game_properties(&rec).unwrap();
            let loaded = store
                .get_game_properties("src-1", "game-status")
                .unwrap()
                .unwrap();
            assert_eq!(loaded.play_status, *status);
            assert_eq!(loaded.personal_rating, 3);
        }

        let normalized_and_clamped = GamePropertiesRecord {
            source_id: "src-1".to_string(),
            game_id: "game-clamped".to_string(),
            play_status: "  PERFECT ".to_string(),
            personal_rating: 99,
            ..GamePropertiesRecord::default()
        };
        store
            .upsert_game_properties(&normalized_and_clamped)
            .unwrap();
        let loaded = store
            .get_game_properties("src-1", "game-clamped")
            .unwrap()
            .unwrap();
        assert_eq!(loaded.play_status, "perfect");
        assert_eq!(loaded.personal_rating, 5);

        let invalid = GamePropertiesRecord {
            source_id: "src-1".to_string(),
            game_id: "game-invalid".to_string(),
            play_status: "invalid_status".to_string(),
            personal_rating: 4,
            ..GamePropertiesRecord::default()
        };
        assert!(matches!(
            store.upsert_game_properties(&invalid),
            Err(StoreError::InvalidPlayStatus(_))
        ));

        let legacy_json = r#"{
            "source_id": "src-1",
            "game_id": "legacy-json",
            "launch_args": "",
            "env": {},
            "custom_executable": null,
            "custom_cover_path": null,
            "custom_hero_path": null,
            "proton_version": null,
            "save_dir_override": null,
            "favorite": false,
            "hidden": false,
            "collections": [],
            "note_markdown": ""
        }"#;
        let parsed: GamePropertiesRecord = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(parsed.play_status, "");
        assert_eq!(parsed.personal_rating, 0);

        let unique = format!(
            "peerdeck-store-migration-{}-{}.db",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        );
        let db_path = std::env::temp_dir().join(unique);
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE game_properties (
                    source_id TEXT NOT NULL,
                    game_id TEXT NOT NULL,
                    launch_args TEXT NOT NULL DEFAULT '',
                    env_json TEXT NOT NULL DEFAULT '{}',
                    custom_executable TEXT,
                    custom_cover_path TEXT,
                    custom_hero_path TEXT,
                    proton_version TEXT,
                    save_dir_override TEXT,
                    favorite INTEGER NOT NULL DEFAULT 0,
                    hidden INTEGER NOT NULL DEFAULT 0,
                    collections_json TEXT NOT NULL DEFAULT '[]',
                    note_markdown TEXT NOT NULL DEFAULT '',
                    PRIMARY KEY (source_id, game_id)
                );
                INSERT INTO game_properties (source_id, game_id, favorite, note_markdown)
                VALUES ('src-legacy', 'old-game', 1, 'migrated note');",
            )
            .unwrap();
        }

        let migrated_store = Store::open(&db_path).unwrap();
        let migrated = migrated_store
            .get_game_properties("src-legacy", "old-game")
            .unwrap()
            .unwrap();
        assert!(migrated.favorite);
        assert_eq!(migrated.note_markdown, "migrated note");
        assert_eq!(migrated.play_status, "");
        assert_eq!(migrated.personal_rating, 0);

        let mut updated = migrated;
        updated.play_status = "completed".to_string();
        updated.personal_rating = 4;
        migrated_store.upsert_game_properties(&updated).unwrap();
        let reloaded = migrated_store
            .get_game_properties("src-legacy", "old-game")
            .unwrap()
            .unwrap();
        assert_eq!(reloaded.play_status, "completed");
        assert_eq!(reloaded.personal_rating, 4);

        drop(migrated_store);
        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(format!("{}-wal", db_path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", db_path.display()));
    }

    #[test]
    fn count_installed_mods_by_game_aggregates_counts() {
        let store = Store::open_in_memory().unwrap();
        assert!(store.count_installed_mods_by_game().unwrap().is_empty());

        for (src, gid, mid, enabled) in [
            ("src-1", "game-a", "mod-1", true),
            ("src-1", "game-a", "mod-2", false),
            ("src-2", "game-b", "mod-1", true),
        ] {
            store
                .upsert_installed_mod(&InstalledModRecord {
                    source_id: src.to_string(),
                    game_id: gid.to_string(),
                    mod_id: mid.to_string(),
                    name: mid.to_string(),
                    version: "1.0.0".to_string(),
                    target_subdir: "mods".to_string(),
                    enabled,
                    install_path: "/games/mods".to_string(),
                    load_order: 0,
                })
                .unwrap();
        }

        let counts = store.count_installed_mods_by_game().unwrap();
        assert_eq!(
            counts.get(&("src-1".to_string(), "game-a".to_string())),
            Some(&2)
        );
        assert_eq!(
            counts.get(&("src-2".to_string(), "game-b".to_string())),
            Some(&1)
        );
    }

    #[test]
    fn installed_mods_crud_and_toggle() {
        let store = Store::open_in_memory().unwrap();
        let mod_a = InstalledModRecord {
            source_id: "src-1".to_string(),
            game_id: "game-a".to_string(),
            mod_id: "hd-textures".to_string(),
            name: "HD Textures".to_string(),
            version: "2.1.0".to_string(),
            target_subdir: "mods/textures".to_string(),
            enabled: true,
            install_path: "/games/game-a/mods/textures".to_string(),
            load_order: 0,
        };
        let mod_b = InstalledModRecord {
            source_id: "src-1".to_string(),
            game_id: "game-a".to_string(),
            mod_id: "ai-overhaul".to_string(),
            name: "AI Overhaul".to_string(),
            version: "1.0.0".to_string(),
            target_subdir: "mods/ai".to_string(),
            enabled: true,
            install_path: "/games/game-a/mods/ai".to_string(),
            load_order: 0,
        };

        store.upsert_installed_mod(&mod_a).unwrap();
        store.upsert_installed_mod(&mod_b).unwrap();

        let list = store.list_installed_mods("src-1", "game-a").unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].mod_id, "ai-overhaul");
        assert_eq!(list[1].mod_id, "hd-textures");

        assert!(
            store
                .set_mod_enabled("src-1", "game-a", "hd-textures", false)
                .unwrap()
        );
        assert!(
            !store
                .set_mod_enabled("src-1", "game-a", "missing-mod", false)
                .unwrap()
        );

        let updated = store.list_installed_mods("src-1", "game-a").unwrap();
        let hd = updated.iter().find(|m| m.mod_id == "hd-textures").unwrap();
        assert!(!hd.enabled);

        assert!(
            store
                .remove_installed_mod("src-1", "game-a", "ai-overhaul")
                .unwrap()
        );
        assert!(
            !store
                .remove_installed_mod("src-1", "game-a", "ai-overhaul")
                .unwrap()
        );
        assert_eq!(store.list_installed_mods("src-1", "game-a").unwrap().len(), 1);
    }

    #[test]
    fn installed_mods_load_order_persistence_and_reordering() {
        let store = Store::open_in_memory().unwrap();
        for (mod_id, name, load_order) in [
            ("mod-z", "Zeta Pack", 0),
            ("mod-a", "Alpha Pack", 1),
            ("mod-m", "Mid Pack", 2),
        ] {
            store
                .upsert_installed_mod(&InstalledModRecord {
                    source_id: "src-1".to_string(),
                    game_id: "game-order".to_string(),
                    mod_id: mod_id.to_string(),
                    name: name.to_string(),
                    version: "local".to_string(),
                    target_subdir: String::new(),
                    enabled: true,
                    install_path: "/games/order".to_string(),
                    load_order,
                })
                .unwrap();
        }

        let initial = store.list_installed_mods("src-1", "game-order").unwrap();
        let initial_ids: Vec<&str> = initial.iter().map(|m| m.mod_id.as_str()).collect();
        assert_eq!(initial_ids, vec!["mod-z", "mod-a", "mod-m"]);

        store
            .update_installed_mod_order(
                "src-1",
                "game-order",
                &[
                    "mod-m".to_string(),
                    "mod-z".to_string(),
                    "mod-a".to_string(),
                ],
            )
            .unwrap();

        let reordered = store.list_installed_mods("src-1", "game-order").unwrap();
        let reordered_pairs: Vec<(&str, i32)> = reordered
            .iter()
            .map(|m| (m.mod_id.as_str(), m.load_order))
            .collect();
        assert_eq!(
            reordered_pairs,
            vec![("mod-m", 0), ("mod-z", 1), ("mod-a", 2)]
        );
    }

    #[test]
    fn mod_profiles_crud_and_scoping() {
        let store = Store::open_in_memory().unwrap();
        let now = Utc::now();
        let profile_a = ModProfileRecord {
            profile_id: "prof-vanilla-plus".to_string(),
            source_id: "src-1".to_string(),
            game_id: "skyrim".to_string(),
            name: "Vanilla Plus".to_string(),
            enabled_mod_ids: vec!["mod-1".to_string()],
            mod_order: vec!["mod-1".to_string(), "mod-2".to_string()],
            updated_at: now,
        };
        let profile_b = ModProfileRecord {
            profile_id: "prof-hardcore".to_string(),
            source_id: "src-1".to_string(),
            game_id: "skyrim".to_string(),
            name: "Hardcore".to_string(),
            enabled_mod_ids: vec!["mod-2".to_string(), "mod-1".to_string()],
            mod_order: vec!["mod-2".to_string(), "mod-1".to_string()],
            updated_at: now,
        };
        let other_game = ModProfileRecord {
            profile_id: "prof-other".to_string(),
            source_id: "src-1".to_string(),
            game_id: "fallout".to_string(),
            name: "Default".to_string(),
            enabled_mod_ids: vec![],
            mod_order: vec![],
            updated_at: now,
        };

        store.upsert_mod_profile(&profile_a).unwrap();
        store.upsert_mod_profile(&profile_b).unwrap();
        store.upsert_mod_profile(&other_game).unwrap();

        let listed = store.list_mod_profiles("src-1", "skyrim").unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].profile_id, "prof-hardcore");
        assert_eq!(listed[1].profile_id, "prof-vanilla-plus");

        let fetched = store
            .get_mod_profile("src-1", "skyrim", "prof-hardcore")
            .unwrap()
            .unwrap();
        assert_eq!(fetched.name, "Hardcore");
        assert_eq!(
            fetched.enabled_mod_ids,
            vec!["mod-2".to_string(), "mod-1".to_string()]
        );
        assert!(
            store
                .get_mod_profile("src-1", "fallout", "prof-hardcore")
                .unwrap()
                .is_none()
        );

        let mut updated_b = profile_b.clone();
        updated_b.enabled_mod_ids = vec!["mod-1".to_string()];
        store.upsert_mod_profile(&updated_b).unwrap();
        let refetched = store
            .get_mod_profile("src-1", "skyrim", "prof-hardcore")
            .unwrap()
            .unwrap();
        assert_eq!(refetched.enabled_mod_ids, vec!["mod-1".to_string()]);

        assert!(
            !store
                .delete_mod_profile("src-1", "fallout", "prof-hardcore")
                .unwrap()
        );
        assert!(
            store
                .delete_mod_profile("src-1", "skyrim", "prof-hardcore")
                .unwrap()
        );
        assert!(
            !store
                .delete_mod_profile("src-1", "skyrim", "prof-hardcore")
                .unwrap()
        );
        assert_eq!(store.list_mod_profiles("src-1", "skyrim").unwrap().len(), 1);
    }

    #[test]
    fn installed_game_path_update() {
        let store = Store::open_in_memory().unwrap();
        let rec = InstalledGameRecord {
            source_id: "src-1".to_string(),
            game_id: "game-move".to_string(),
            version: "1.0.0".to_string(),
            platform: "linux-x86_64".to_string(),
            title: "Moveable Game".to_string(),
            install_path: "/drive-a/game-move".to_string(),
            size_bytes: 1024,
            playtime_seconds: 60,
            last_played_at: None,
            installed_at: Utc::now(),
        };
        store.upsert_installed_game(&rec).unwrap();

        assert!(
            store
                .update_installed_game_path("src-1", "game-move", "/drive-b/game-move")
                .unwrap()
        );
        assert!(
            !store
                .update_installed_game_path("src-1", "nonexistent", "/drive-b/none")
                .unwrap()
        );

        let loaded = store
            .get_installed_game("src-1", "game-move")
            .unwrap()
            .unwrap();
        assert_eq!(loaded.install_path, "/drive-b/game-move");
        assert_eq!(loaded.playtime_seconds, 60);
    }

    #[test]
    fn legacy_migration_is_idempotent_across_reopens() {
        let dir = tempdir().unwrap();
        let db_path = dir.path().join("legacy-reopen.db");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE catalog_entries (
                    source_id TEXT NOT NULL,
                    game_id TEXT NOT NULL,
                    version TEXT NOT NULL,
                    platform TEXT NOT NULL,
                    title TEXT NOT NULL,
                    summary TEXT NOT NULL,
                    genres_json TEXT NOT NULL,
                    license TEXT NOT NULL,
                    cover_url TEXT,
                    total_size_bytes INTEGER NOT NULL,
                    manifest_path TEXT NOT NULL,
                    manifest_sha256 TEXT NOT NULL,
                    trust_summary_json TEXT NOT NULL,
                    PRIMARY KEY (source_id, game_id, version, platform)
                );",
            )
            .unwrap();
        }

        let first = Store::open(&db_path).unwrap();
        first
            .replace_catalog_entries(
                "src-1",
                &[sample_catalog_entry(
                    "reopen-game",
                    "Reopen Game",
                    "Migration idempotency test",
                    &["RPG"],
                )],
            )
            .unwrap();
        drop(first);

        let second = Store::open(&db_path).unwrap();
        let listed = second.search_catalog("Reopen", None, None).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(
            listed[0].entry.hero_url.as_deref(),
            Some("https://mirror.example/hero.png")
        );
    }

    #[test]
    fn replace_catalog_entries_rolls_back_on_error() {
        let store = Store::open_in_memory().unwrap();
        store
            .replace_catalog_entries(
                "src-1",
                &[sample_catalog_entry(
                    "original",
                    "Original Game",
                    "Must survive failed replacement",
                    &["Strategy"],
                )],
            )
            .unwrap();

        let dup_a = sample_catalog_entry("dup", "Duplicate A", "First copy", &["Action"]);
        let dup_b = sample_catalog_entry("dup", "Duplicate B", "Second copy", &["Action"]);
        let err = store.replace_catalog_entries("src-1", &[dup_a, dup_b]);
        assert!(err.is_err());

        let remaining = store.search_catalog("Original", Some("src-1"), None).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].entry.game_id, "original");

        let leaked = store.search_catalog("Duplicate", Some("src-1"), None).unwrap();
        assert!(leaked.is_empty());
    }

    #[test]
    fn library_folder_transactions_preserve_existing_default_on_failure() {
        let store = Store::open_in_memory().unwrap();
        let now = Utc::now();
        let primary = LibraryFolderRecord {
            folder_id: "folder-1".to_string(),
            label: "Primary".to_string(),
            path: "/games/primary".to_string(),
            is_default: true,
            added_at: now,
        };
        store.upsert_library_folder(&primary).unwrap();

        assert!(!store.set_default_library_folder("does-not-exist").unwrap());
        let after_missing = store.list_library_folders().unwrap();
        assert_eq!(after_missing.len(), 1);
        assert!(after_missing[0].is_default);

        let conflicting = LibraryFolderRecord {
            folder_id: "folder-2".to_string(),
            label: "Conflicting Path".to_string(),
            path: "/games/primary".to_string(),
            is_default: true,
            added_at: now,
        };
        assert!(store.upsert_library_folder(&conflicting).is_err());

        let after_conflict = store.list_library_folders().unwrap();
        assert_eq!(after_conflict.len(), 1);
        assert_eq!(after_conflict[0].folder_id, "folder-1");
        assert!(after_conflict[0].is_default);
    }

    #[test]
    fn swarm_peers_upsert_lookup_count_remove_and_prune() {
        let store = Store::open_in_memory().unwrap();
        let now = Utc::now();
        let older = now - Duration::hours(5);
        let newest = now + Duration::minutes(10);

        let peer_a_catalog = SwarmPeerRecord {
            source_id: "src-swarm".to_string(),
            game_id: "".to_string(),
            version: "".to_string(),
            peer_node_id: "peer-a".to_string(),
            has_catalog: true,
            has_game: false,
            last_seen_at: older,
        };
        let peer_a_game = SwarmPeerRecord {
            source_id: "src-swarm".to_string(),
            game_id: "game-1".to_string(),
            version: "1.0.0".to_string(),
            peer_node_id: "peer-a".to_string(),
            has_catalog: true,
            has_game: true,
            last_seen_at: now,
        };
        let peer_b_game = SwarmPeerRecord {
            source_id: "src-swarm".to_string(),
            game_id: "game-1".to_string(),
            version: "1.0.0".to_string(),
            peer_node_id: "peer-b".to_string(),
            has_catalog: false,
            has_game: true,
            last_seen_at: newest,
        };
        let peer_c_no_game = SwarmPeerRecord {
            source_id: "src-swarm".to_string(),
            game_id: "game-1".to_string(),
            version: "1.0.0".to_string(),
            peer_node_id: "peer-c".to_string(),
            has_catalog: true,
            has_game: false,
            last_seen_at: older,
        };
        let other_src_peer = SwarmPeerRecord {
            source_id: "src-other".to_string(),
            game_id: "game-1".to_string(),
            version: "1.0.0".to_string(),
            peer_node_id: "peer-d".to_string(),
            has_catalog: true,
            has_game: true,
            last_seen_at: newest,
        };

        store.upsert_swarm_peer(&peer_a_catalog).unwrap();
        store.upsert_swarm_peer(&peer_a_game).unwrap();
        store.upsert_swarm_peer(&peer_b_game).unwrap();
        store.upsert_swarm_peer(&peer_c_no_game).unwrap();
        store.upsert_swarm_peer(&other_src_peer).unwrap();

        assert_eq!(
            store
                .count_swarm_peers_for_game("src-swarm", "game-1", "1.0.0")
                .unwrap(),
            2
        );

        let game_peers = store
            .list_swarm_peers_for_game("src-swarm", "game-1", "1.0.0")
            .unwrap();
        assert_eq!(game_peers.len(), 2);
        assert_eq!(game_peers[0].peer_node_id, "peer-b");
        assert_eq!(game_peers[1].peer_node_id, "peer-a");

        let source_peers = store.list_swarm_peers_for_source("src-swarm").unwrap();
        assert_eq!(source_peers.len(), 3);
        assert_eq!(source_peers[0].peer_node_id, "peer-b");
        assert!(!source_peers[0].has_catalog);
        assert!(source_peers[0].has_game);
        assert_eq!(source_peers[1].peer_node_id, "peer-a");
        assert!(source_peers[1].has_catalog);
        assert!(source_peers[1].has_game);
        assert_eq!(source_peers[2].peer_node_id, "peer-c");
        assert!(source_peers[2].has_catalog);
        assert!(!source_peers[2].has_game);

        let mut updated_peer_a = peer_a_game.clone();
        updated_peer_a.has_game = false;
        updated_peer_a.last_seen_at = newest + Duration::minutes(5);
        store.upsert_swarm_peer(&updated_peer_a).unwrap();
        assert_eq!(
            store
                .count_swarm_peers_for_game("src-swarm", "game-1", "1.0.0")
                .unwrap(),
            1
        );

        store
            .remove_swarm_peer("src-swarm", "game-1", "1.0.0", "peer-b")
            .unwrap();
        assert_eq!(
            store
                .count_swarm_peers_for_game("src-swarm", "game-1", "1.0.0")
                .unwrap(),
            0
        );

        let pruned = store
            .prune_stale_swarm_peers(now - Duration::hours(1))
            .unwrap();
        assert_eq!(pruned, 2);

        let remaining_source = store.list_swarm_peers_for_source("src-swarm").unwrap();
        assert_eq!(remaining_source.len(), 1);
        assert_eq!(remaining_source[0].peer_node_id, "peer-a");

        let remaining_other = store.list_swarm_peers_for_source("src-other").unwrap();
        assert_eq!(remaining_other.len(), 1);
        assert_eq!(remaining_other[0].peer_node_id, "peer-d");
    }

    #[test]
    fn clean_and_normalize_release_titles_and_sizes() {
        assert_eq!(
            clean_release_title("Hollow Knight [Build 12345] [RePack by FitGirl] [RUS/ENG]"),
            "Hollow Knight"
        );
        assert_eq!(
            clean_release_title("Cyberpunk 2077 (v2.12 + Phantom Liberty) [GOG]"),
            "Cyberpunk 2077"
        );
        assert_eq!(
            clean_release_title("The Witcher 3: Wild Hunt [P] [L] (2015) [Portable] [DLC]"),
            "The Witcher 3: Wild Hunt"
        );
        assert_eq!(
            clean_release_title("Baldur's Gate 3 - v4.1.1.5022 + All DLCs RePack by FitGirl"),
            "Baldur's Gate 3"
        );
        assert_eq!(
            clean_release_title("Factorio Build 145678 + DLC Steam-Rip"),
            "Factorio"
        );
        assert_eq!(
            clean_release_title("Hades II (Repack) (GOG) (2024)"),
            "Hades II"
        );
        assert_eq!(
            clean_release_title("Elden Ring (Steam-Rip) Repack from DODI"),
            "Elden Ring"
        );
        assert_eq!(
            clean_release_title("Stardew Valley Portable GOG"),
            "Stardew Valley"
        );
        assert_eq!(clean_release_title("Grand Theft Auto V"), "Grand Theft Auto V");
        assert_eq!(clean_release_title("[GOG]"), "[GOG]");

        assert_eq!(
            normalize_game_title("Hollow Knight [Build 12345] [RePack by FitGirl] [RUS/ENG]"),
            "hollow knight"
        );
        assert_eq!(
            normalize_game_title("Mount & Blade II: Bannerlord [v1.2.9]"),
            "mount and blade ii bannerlord"
        );
        assert_eq!(
            normalize_game_title("Cyberpunk 2077 (v2.12 + Phantom Liberty) [GOG]"),
            "cyberpunk 2077"
        );
        assert_eq!(
            normalize_game_title("Half-Life 2: Episode Two (2007) [Portable]"),
            "half life 2 episode two"
        );

        let six_ninety_eight_dot = parse_human_file_size("6.98 GB");
        let six_ninety_eight_comma = parse_human_file_size("6,98 GB");
        assert_eq!(six_ninety_eight_dot, six_ninety_eight_comma);
        assert_eq!(six_ninety_eight_dot, (6.98 * 1024.0 * 1024.0 * 1024.0_f64).round() as u64);

        let fifteen_four = parse_human_file_size("15,4 GB");
        assert_eq!(fifteen_four, parse_human_file_size("15.4 GB"));
        assert_eq!(fifteen_four, (15.4 * 1024.0 * 1024.0 * 1024.0_f64).round() as u64);

        assert_eq!(parse_human_file_size("850 MB"), 850 * 1024 * 1024);
        assert_eq!(parse_human_file_size("420000 KB"), 420_000 * 1024);
        assert_eq!(
            parse_human_file_size("12.5 GiB"),
            (12.5 * 1024.0 * 1024.0 * 1024.0_f64).round() as u64
        );
        assert_eq!(
            parse_human_file_size("1.2 TB"),
            (1.2 * 1024.0 * 1024.0 * 1024.0 * 1024.0_f64).round() as u64
        );
        assert_eq!(parse_human_file_size("unknown"), 0);
        assert_eq!(parse_human_file_size(""), 0);
        assert_eq!(parse_human_file_size("-4.5 GB"), 0);
    }

    #[test]
    fn external_sources_crud_grouping_metadata_cache_and_cascade_delete() {
        let store = Store::open_in_memory().unwrap();
        let now = Utc::now();

        let src_a = ExternalSourceRecord {
            source_id: "fitgirl".to_string(),
            name: "FitGirl Repacks".to_string(),
            url: "https://example.invalid/fitgirl.json".to_string(),
            entry_count: 0,
            last_synced_at: now,
        };
        let src_b = ExternalSourceRecord {
            source_id: "dodi".to_string(),
            name: "DODI Repacks".to_string(),
            url: "https://example.invalid/dodi.json".to_string(),
            entry_count: 0,
            last_synced_at: now + Duration::seconds(5),
        };

        store.upsert_external_source(&src_a).unwrap();
        store.upsert_external_source(&src_b).unwrap();

        let sources = store.list_external_sources().unwrap();
        assert_eq!(sources.len(), 2);
        assert_eq!(sources[0].source_id, "dodi");
        assert_eq!(sources[1].source_id, "fitgirl");

        let hollow_norm = normalize_game_title("Hollow Knight [Build 12345] [RePack by FitGirl]");
        let cyber_norm = normalize_game_title("Cyberpunk 2077 (v2.12 + Phantom Liberty) [GOG]");
        let cpp_norm = normalize_game_title("C++ Engine Sandbox [Portable]");

        let cached_cyber = CachedGameMetadata {
            normalized_title: cyber_norm.clone(),
            steam_app_id: Some(1_091_500),
            resolved_title: "Cyberpunk 2077".to_string(),
            cover_url: Some("https://cdn.example/cyber-cover.jpg".to_string()),
            hero_url: Some("https://cdn.example/cyber-hero.jpg".to_string()),
            summary: Some("Open world sci-fi RPG".to_string()),
            genres: vec!["RPG".to_string(), "Action".to_string()],
            fetched_at: now,
            ..CachedGameMetadata::default()
        };
        store.upsert_cached_metadata(&cached_cyber).unwrap();
        assert_eq!(
            store.get_cached_metadata(&cyber_norm).unwrap(),
            Some(cached_cyber.clone())
        );

        let inserted_a = store
            .replace_external_downloads(
                "fitgirl",
                &[
                    ExternalDownloadRecord {
                        download_key: "fitgirl:hk".to_string(),
                        source_id: "fitgirl".to_string(),
                        source_name: "FitGirl Repacks".to_string(),
                        raw_title: "Hollow Knight [Build 12345] [RePack by FitGirl] [RUS/ENG]"
                            .to_string(),
                        clean_title: clean_release_title(
                            "Hollow Knight [Build 12345] [RePack by FitGirl] [RUS/ENG]",
                        ),
                        normalized_title: hollow_norm.clone(),
                        file_size_text: "6.98 GB".to_string(),
                        file_size_bytes: parse_human_file_size("6.98 GB"),
                        uris: vec!["magnet:?xt=urn:btih:1111".to_string()],
                        upload_date: Some("2025-02-01T10:00:00Z".to_string()),
                        steam_app_id: None,
                        cover_url: None,
                        hero_url: None,
                        summary: None,
                        genres: vec![],
                    },
                    ExternalDownloadRecord {
                        download_key: "fitgirl:cp".to_string(),
                        source_id: "fitgirl".to_string(),
                        source_name: "FitGirl Repacks".to_string(),
                        raw_title: "Cyberpunk 2077 (v2.12 + Phantom Liberty) [GOG]".to_string(),
                        clean_title: clean_release_title(
                            "Cyberpunk 2077 (v2.12 + Phantom Liberty) [GOG]",
                        ),
                        normalized_title: cyber_norm.clone(),
                        file_size_text: "65.5 GB".to_string(),
                        file_size_bytes: parse_human_file_size("65.5 GB"),
                        uris: vec!["magnet:?xt=urn:btih:2222".to_string()],
                        upload_date: Some("2025-03-10T12:00:00Z".to_string()),
                        steam_app_id: None,
                        cover_url: None,
                        hero_url: None,
                        summary: None,
                        genres: vec![],
                    },
                ],
            )
            .unwrap();
        assert_eq!(inserted_a, 2);
        assert_eq!(
            store.get_external_source("fitgirl").unwrap().unwrap().entry_count,
            2
        );

        let cyber_dl = store
            .get_external_download_by_key("fitgirl:cp")
            .unwrap()
            .unwrap();
        assert_eq!(cyber_dl.steam_app_id, Some(1_091_500));
        assert_eq!(
            cyber_dl.cover_url.as_deref(),
            Some("https://cdn.example/cyber-cover.jpg")
        );
        assert_eq!(cyber_dl.genres, vec!["RPG".to_string(), "Action".to_string()]);

        let inserted_b = store
            .replace_external_downloads(
                "dodi",
                &[
                    ExternalDownloadRecord {
                        download_key: "dodi:hk".to_string(),
                        source_id: "dodi".to_string(),
                        source_name: "DODI Repacks".to_string(),
                        raw_title: "Hollow Knight [v1.5.78] [RePack from DODI]".to_string(),
                        clean_title: clean_release_title(
                            "Hollow Knight [v1.5.78] [RePack from DODI]",
                        ),
                        normalized_title: hollow_norm.clone(),
                        file_size_text: "7.50 GB".to_string(),
                        file_size_bytes: parse_human_file_size("7.50 GB"),
                        uris: vec!["magnet:?xt=urn:btih:3333".to_string()],
                        upload_date: Some("2025-04-01T15:00:00Z".to_string()),
                        steam_app_id: None,
                        cover_url: Some("https://cdn.example/hk-dodi-cover.jpg".to_string()),
                        hero_url: None,
                        summary: None,
                        genres: vec![],
                    },
                    ExternalDownloadRecord {
                        download_key: "dodi:cpp".to_string(),
                        source_id: "dodi".to_string(),
                        source_name: "DODI Repacks".to_string(),
                        raw_title: "C++ Engine Sandbox [Portable]".to_string(),
                        clean_title: clean_release_title("C++ Engine Sandbox [Portable]"),
                        normalized_title: cpp_norm.clone(),
                        file_size_text: "850 MB".to_string(),
                        file_size_bytes: parse_human_file_size("850 MB"),
                        uris: vec!["magnet:?xt=urn:btih:4444".to_string()],
                        upload_date: Some("2025-01-05T08:00:00Z".to_string()),
                        steam_app_id: None,
                        cover_url: None,
                        hero_url: None,
                        summary: None,
                        genres: vec!["Simulation".to_string()],
                    },
                ],
            )
            .unwrap();
        assert_eq!(inserted_b, 2);

        let grouped = store
            .search_external_grouped("", None, None, "recent", 50, 0)
            .unwrap();
        assert_eq!(grouped.total_count, 3);
        assert_eq!(grouped.items.len(), 3);
        assert_eq!(grouped.items[0].normalized_title, hollow_norm);
        assert_eq!(grouped.items[0].option_count, 2);
        assert_eq!(grouped.items[0].best_size_bytes, parse_human_file_size("7.50 GB"));
        assert_eq!(
            grouped.items[0].latest_upload_date.as_deref(),
            Some("2025-04-01T15:00:00Z")
        );
        assert_eq!(
            grouped.items[0].cover_url.as_deref(),
            Some("https://cdn.example/hk-dodi-cover.jpg")
        );
        assert_eq!(grouped.items[0].primary_download_key, "dodi:hk");

        let by_options = store
            .search_external_grouped("", None, None, "options", 50, 0)
            .unwrap();
        assert_eq!(by_options.items[0].normalized_title, hollow_norm);
        assert_eq!(by_options.items[0].option_count, 2);

        let by_sources = store
            .search_external_grouped("", None, None, "sources", 50, 0)
            .unwrap();
        assert_eq!(by_sources, by_options);

        let excluded_list = vec![hollow_norm.clone()];
        let excluded_page_1 = store
            .search_external_grouped_excluding("", None, None, "title", 1, 0, &excluded_list)
            .unwrap();
        assert_eq!(excluded_page_1.total_count, 2);
        assert_eq!(excluded_page_1.items.len(), 1);
        assert_eq!(excluded_page_1.items[0].normalized_title, cpp_norm);

        let excluded_page_2 = store
            .search_external_grouped_excluding("", None, None, "title", 1, 1, &excluded_list)
            .unwrap();
        assert_eq!(excluded_page_2.total_count, 2);
        assert_eq!(excluded_page_2.items.len(), 1);
        assert_eq!(excluded_page_2.items[0].normalized_title, cyber_norm);

        let excluded_past_end = store
            .search_external_grouped_excluding("", None, None, "title", 1, 5, &excluded_list)
            .unwrap();
        assert_eq!(excluded_past_end.total_count, 2);
        assert!(excluded_past_end.items.is_empty());

        let excluded_fts = store
            .search_external_grouped_excluding("Hollow", None, None, "recent", 50, 0, &excluded_list)
            .unwrap();
        assert_eq!(excluded_fts.total_count, 0);
        assert!(excluded_fts.items.is_empty());

        let excluded_like = store
            .search_external_grouped_excluding(
                "C++",
                None,
                None,
                "recent",
                50,
                0,
                std::slice::from_ref(&cpp_norm),
            )
            .unwrap();
        assert_eq!(excluded_like.total_count, 0);
        assert!(excluded_like.items.is_empty());

        let by_size = store
            .search_external_grouped("", None, None, "size", 50, 0)
            .unwrap();
        assert_eq!(by_size.items[0].normalized_title, cyber_norm);

        let by_title = store
            .search_external_grouped("", None, None, "title", 50, 0)
            .unwrap();
        assert_eq!(by_title.items[0].normalized_title, cpp_norm);
        assert_eq!(by_title.items[1].normalized_title, cyber_norm);
        assert_eq!(by_title.items[2].normalized_title, hollow_norm);

        let by_genre = store
            .search_external_grouped("", None, Some("rpg"), "recent", 50, 0)
            .unwrap();
        assert_eq!(by_genre.total_count, 1);
        assert_eq!(by_genre.items[0].normalized_title, cyber_norm);

        let special_search = store
            .search_external_grouped("C++", None, None, "recent", 50, 0)
            .unwrap();
        assert_eq!(special_search.total_count, 1);
        assert_eq!(special_search.items[0].normalized_title, cpp_norm);

        let past_end = store
            .search_external_grouped("", None, None, "recent", 10, 100)
            .unwrap();
        assert_eq!(past_end.total_count, 3);
        assert!(past_end.items.is_empty());

        let hk_options = store.list_external_options_for_title(&hollow_norm).unwrap();
        assert_eq!(hk_options.len(), 2);
        assert_eq!(hk_options[0].download_key, "dodi:hk");
        assert_eq!(hk_options[1].download_key, "fitgirl:hk");

        let hk_meta = CachedGameMetadata {
            normalized_title: hollow_norm.clone(),
            steam_app_id: Some(367_520),
            resolved_title: "Hollow Knight".to_string(),
            cover_url: Some("https://cdn.example/hk-steam-cover.jpg".to_string()),
            hero_url: Some("https://cdn.example/hk-steam-hero.jpg".to_string()),
            summary: Some("Hand-drawn metroidvania".to_string()),
            genres: vec!["Metroidvania".to_string(), "Indie".to_string()],
            fetched_at: now + Duration::seconds(10),
            ..CachedGameMetadata::default()
        };
        store.upsert_cached_metadata(&hk_meta).unwrap();

        let hk_options_after = store.list_external_options_for_title(&hollow_norm).unwrap();
        assert!(
            hk_options_after
                .iter()
                .all(|opt| opt.steam_app_id == Some(367_520)
                    && opt.cover_url.as_deref() == Some("https://cdn.example/hk-steam-cover.jpg")
                    && opt.hero_url.as_deref() == Some("https://cdn.example/hk-steam-hero.jpg")
                    && opt.summary.as_deref() == Some("Hand-drawn metroidvania")
                    && opt.genres == vec!["Metroidvania".to_string(), "Indie".to_string()])
        );

        let by_new_genre = store
            .search_external_grouped("Hollow", None, Some("metroidvania"), "recent", 50, 0)
            .unwrap();
        assert_eq!(by_new_genre.total_count, 1);
        assert_eq!(by_new_genre.items[0].steam_app_id, Some(367_520));

        store.remove_external_source("fitgirl").unwrap();
        assert!(store.get_external_source("fitgirl").unwrap().is_none());
        assert!(store.get_external_download_by_key("fitgirl:cp").unwrap().is_none());
        assert!(store.get_external_download_by_key("fitgirl:hk").unwrap().is_none());

        let after_remove = store
            .search_external_grouped("Cyberpunk", None, None, "recent", 50, 0)
            .unwrap();
        assert_eq!(after_remove.total_count, 0);
        assert!(after_remove.items.is_empty());

        let hk_remaining = store.list_external_options_for_title(&hollow_norm).unwrap();
        assert_eq!(hk_remaining.len(), 1);
        assert_eq!(hk_remaining[0].source_id, "dodi");
    }

    #[test]
    fn external_downloads_10k_batch_ingest_and_fts_search_speed() {
        let store = Store::open_in_memory().unwrap();
        let now = Utc::now();

        store
            .upsert_external_source(&ExternalSourceRecord {
                source_id: "mega-feed".to_string(),
                name: "Mega Community Feed".to_string(),
                url: "https://example.invalid/mega.json".to_string(),
                entry_count: 0,
                last_synced_at: now,
            })
            .unwrap();

        let mut entries = Vec::with_capacity(10_000);
        for idx in 0..10_000usize {
            let raw_title = if idx == 7_777 {
                "Hyperion Quantum Drift [Build 99999] [RePack by FitGirl] [RUS/ENG]".to_string()
            } else {
                format!("Chronicle Sector {idx:05} [Build {idx}] [RePack]")
            };
            let clean_title = clean_release_title(&raw_title);
            let normalized_title = normalize_game_title(&raw_title);
            let day = (idx % 28) + 1;
            let month = ((idx / 28) % 12) + 1;
            entries.push(ExternalDownloadRecord {
                download_key: format!("mega-feed:{idx}"),
                source_id: "mega-feed".to_string(),
                source_name: "Mega Community Feed".to_string(),
                raw_title,
                clean_title,
                normalized_title,
                file_size_text: "4.5 GB".to_string(),
                file_size_bytes: 4_831_838_208 + (idx as u64),
                uris: vec![format!("magnet:?xt=urn:btih:{idx:040x}")],
                upload_date: Some(format!("2025-{month:02}-{day:02}T00:00:00Z")),
                steam_app_id: None,
                cover_url: None,
                hero_url: None,
                summary: None,
                genres: vec![],
            });
        }

        let ingested = store
            .replace_external_downloads("mega-feed", &entries)
            .unwrap();
        assert_eq!(ingested, 10_000);
        assert_eq!(
            store
                .get_external_source("mega-feed")
                .unwrap()
                .unwrap()
                .entry_count,
            10_000
        );

        let search_start = std::time::Instant::now();
        let needle = store
            .search_external_grouped("Hyperion Quantum", None, None, "recent", 20, 0)
            .unwrap();
        let elapsed = search_start.elapsed();

        assert_eq!(needle.total_count, 1);
        assert_eq!(needle.items.len(), 1);
        assert_eq!(needle.items[0].title, "Hyperion Quantum Drift");
        assert_eq!(needle.items[0].primary_download_key, "mega-feed:7777");
        assert!(
            elapsed < std::time::Duration::from_millis(100),
            "FTS grouped search took {elapsed:?}"
        );

        let page_1 = store
            .search_external_grouped("Chronicle Sector 001", None, None, "title", 25, 0)
            .unwrap();
        assert_eq!(page_1.total_count, 100);
        assert_eq!(page_1.items.len(), 25);

        let page_2 = store
            .search_external_grouped("Chronicle Sector 001", None, None, "title", 25, 25)
            .unwrap();
        assert_eq!(page_2.total_count, 100);
        assert_eq!(page_2.items.len(), 25);
        assert_ne!(page_1.items[0].normalized_title, page_2.items[0].normalized_title);

        let page_end = store
            .search_external_grouped("Chronicle Sector 001", None, None, "title", 25, 200)
            .unwrap();
        assert_eq!(page_end.total_count, 100);
        assert!(page_end.items.is_empty());
    }

    #[test]
    fn play_sessions_record_list_and_daily_rollup() {
        let store = Store::open_in_memory().unwrap();
        let today = Utc::now().date_naive();
        let at_day = |days_ago: i64, hour: u32, minute: u32| {
            (today - Duration::days(days_ago))
                .and_hms_opt(hour, minute, 0)
                .unwrap()
                .and_utc()
        };

        let s1 = store
            .record_play_session("src-a", "game-1", at_day(13, 10, 0), at_day(13, 10, 30), 1800)
            .unwrap();
        let s2 = store
            .record_play_session("src-a", "game-1", at_day(5, 14, 0), at_day(5, 14, 20), 1200)
            .unwrap();
        let s3 = store
            .record_play_session("src-a", "game-1", at_day(0, 9, 0), at_day(0, 9, 15), 900)
            .unwrap();
        let s4 = store
            .record_play_session("src-a", "game-1", at_day(0, 15, 0), at_day(0, 15, 10), 600)
            .unwrap();
        let s5 = store
            .record_play_session("src-a", "game-2", at_day(2, 11, 0), at_day(2, 11, 45), 2700)
            .unwrap();
        let s6 = store
            .record_play_session("src-b", "game-1", at_day(0, 16, 0), at_day(0, 16, 5), 300)
            .unwrap();
        let s_old = store
            .record_play_session("src-a", "game-1", at_day(20, 12, 0), at_day(20, 13, 0), 3600)
            .unwrap();

        assert!(s1 > 0 && s2 > s1 && s3 > s2 && s4 > s3 && s5 > s4 && s6 > s5 && s_old > s6);

        let all_game1 = store.list_play_sessions("src-a", "game-1", 50).unwrap();
        assert_eq!(all_game1.len(), 5);
        assert_eq!(all_game1[0].session_id, s4);
        assert_eq!(all_game1[0].duration_seconds, 600);
        assert_eq!(all_game1[1].session_id, s3);
        assert_eq!(all_game1[2].session_id, s2);
        assert_eq!(all_game1[3].session_id, s1);
        assert_eq!(all_game1[4].session_id, s_old);

        let limited = store.list_play_sessions("src-a", "game-1", 2).unwrap();
        assert_eq!(limited.len(), 2);
        assert_eq!(limited[0].session_id, s4);
        assert_eq!(limited[1].session_id, s3);

        let clamped_min = store.list_play_sessions("src-a", "game-1", 0).unwrap();
        assert_eq!(clamped_min.len(), 1);
        assert_eq!(clamped_min[0].session_id, s4);

        let daily_all = store.get_daily_playtime(None, None, 14).unwrap();
        assert_eq!(daily_all.len(), 14);
        assert_eq!(
            daily_all.first().unwrap().date,
            (today - Duration::days(13)).format("%Y-%m-%d").to_string()
        );
        assert_eq!(
            daily_all.last().unwrap().date,
            today.format("%Y-%m-%d").to_string()
        );
        for (idx, point) in daily_all.iter().enumerate() {
            let expected_date = (today - Duration::days((13 - idx) as i64))
                .format("%Y-%m-%d")
                .to_string();
            assert_eq!(point.date, expected_date);
        }
        assert_eq!(daily_all[0].seconds, 1800);
        assert_eq!(daily_all[1].seconds, 0);
        assert_eq!(daily_all[8].seconds, 1200);
        assert_eq!(daily_all[11].seconds, 2700);
        assert_eq!(daily_all[12].seconds, 0);
        assert_eq!(daily_all[13].seconds, 1800);
        assert_eq!(
            daily_all.iter().map(|p| p.seconds).sum::<u64>(),
            1800 + 1200 + 2700 + 900 + 600 + 300
        );

        let daily_src_a = store.get_daily_playtime(Some("src-a"), None, 14).unwrap();
        assert_eq!(daily_src_a.len(), 14);
        assert_eq!(daily_src_a[13].seconds, 1500);
        assert_eq!(daily_src_a[11].seconds, 2700);

        let daily_game1 = store
            .get_daily_playtime(Some("src-a"), Some("game-1"), 14)
            .unwrap();
        assert_eq!(daily_game1.len(), 14);
        assert_eq!(daily_game1[0].seconds, 1800);
        assert_eq!(daily_game1[8].seconds, 1200);
        assert_eq!(daily_game1[11].seconds, 0);
        assert_eq!(daily_game1[13].seconds, 1500);

        let clamped_one = store.get_daily_playtime(None, None, 0).unwrap();
        assert_eq!(clamped_one.len(), 1);
        assert_eq!(clamped_one[0].date, today.format("%Y-%m-%d").to_string());
        assert_eq!(clamped_one[0].seconds, 1800);

        let clamped_max = store.get_daily_playtime(None, None, 200).unwrap();
        assert_eq!(clamped_max.len(), 90);
        assert_eq!(
            clamped_max.last().unwrap().date,
            today.format("%Y-%m-%d").to_string()
        );
    }

    #[test]
    fn metadata_cache_rich_steam_fields_and_migration_idempotency() {
        let dir = tempdir().unwrap();
        let db_path = dir.path().join("legacy-metadata.db");
        let legacy_fetched_at = Utc::now() - Duration::hours(2);
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE metadata_cache (
                    normalized_title TEXT PRIMARY KEY,
                    steam_app_id INTEGER,
                    resolved_title TEXT NOT NULL,
                    cover_url TEXT,
                    hero_url TEXT,
                    summary TEXT,
                    genres_json TEXT NOT NULL DEFAULT '[]',
                    fetched_at TEXT NOT NULL
                );",
            )
            .unwrap();
            conn.execute(
                "INSERT INTO metadata_cache (
                    normalized_title, steam_app_id, resolved_title,
                    cover_url, hero_url, summary, genres_json, fetched_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    "hades",
                    1_145_360i64,
                    "Hades",
                    Some("https://cdn.example/hades-cover.jpg"),
                    Some("https://cdn.example/hades-hero.jpg"),
                    Some("Rogue-like dungeon crawler"),
                    "[\"Action\",\"Indie\"]",
                    format_sortable_timestamp(legacy_fetched_at)
                ],
            )
            .unwrap();
        }

        let store = Store::open(&db_path).unwrap();
        let migrated_legacy = store.get_cached_metadata("hades").unwrap().unwrap();
        assert_eq!(migrated_legacy.normalized_title, "hades");
        assert_eq!(migrated_legacy.steam_app_id, Some(1_145_360));
        assert_eq!(migrated_legacy.resolved_title, "Hades");
        assert!(migrated_legacy.screenshots.is_empty());
        assert_eq!(migrated_legacy.release_date, None);
        assert_eq!(migrated_legacy.developer, None);
        assert_eq!(migrated_legacy.metacritic_score, None);
        assert_eq!(migrated_legacy.review_score_percent, None);
        assert_eq!(migrated_legacy.review_summary, None);
        assert_eq!(migrated_legacy.review_count, None);
        assert_eq!(migrated_legacy.controller_support, None);
        assert_eq!(migrated_legacy.trailer_url, None);
        assert_eq!(migrated_legacy.min_requirements, None);
        assert_eq!(migrated_legacy.rec_requirements, None);
        assert_eq!(migrated_legacy.protondb_tier, None);

        let now = Utc::now();
        let rich = CachedGameMetadata {
            normalized_title: "baldurs gate 3".to_string(),
            steam_app_id: Some(1_086_940),
            resolved_title: "Baldur's Gate 3".to_string(),
            cover_url: Some("https://cdn.example/bg3-cover.jpg".to_string()),
            hero_url: Some("https://cdn.example/bg3-hero.jpg".to_string()),
            summary: Some("Party-based RPG set in the Forgotten Realms".to_string()),
            genres: vec!["RPG".to_string(), "Strategy".to_string()],
            fetched_at: now,
            screenshots: vec![
                "https://cdn.example/bg3-s1.jpg".to_string(),
                "https://cdn.example/bg3-s2.jpg".to_string(),
            ],
            release_date: Some("3 Aug, 2023".to_string()),
            developer: Some("Larian Studios".to_string()),
            metacritic_score: Some(96),
            review_score_percent: Some(96),
            review_summary: Some("Overwhelmingly Positive".to_string()),
            review_count: Some(612_450),
            controller_support: Some("full".to_string()),
            trailer_url: Some("https://cdn.example/bg3-trailer.mp4".to_string()),
            min_requirements: Some("Intel I5 4690 / 8 GB RAM / GTX 970".to_string()),
            rec_requirements: Some("Intel i7 8700K / 16 GB RAM / RTX 2060 Super".to_string()),
            protondb_tier: Some("platinum".to_string()),
        };
        store.upsert_cached_metadata(&rich).unwrap();
        assert_eq!(
            store.get_cached_metadata("baldurs gate 3").unwrap(),
            Some(rich.clone())
        );

        let listed = store.list_cached_metadata().unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0], rich);
        assert_eq!(listed[1].normalized_title, "hades");

        let updated = CachedGameMetadata {
            screenshots: vec!["https://cdn.example/bg3-s3.jpg".to_string()],
            metacritic_score: Some(97),
            review_score_percent: Some(97),
            review_count: Some(625_000),
            controller_support: Some("full-xbox-ps".to_string()),
            trailer_url: Some("https://cdn.example/bg3-launch-trailer.mp4".to_string()),
            min_requirements: Some("Intel I5 4690 / 8 GB RAM / GTX 970 / 150 GB SSD".to_string()),
            rec_requirements: Some("Intel i7 8700K / 16 GB RAM / RTX 2060 Super / 150 GB SSD".to_string()),
            ..rich.clone()
        };
        store.upsert_cached_metadata(&updated).unwrap();
        assert_eq!(
            store.get_cached_metadata("baldurs gate 3").unwrap(),
            Some(updated.clone())
        );
        drop(store);

        let reopened = Store::open(&db_path).unwrap();
        assert_eq!(
            reopened.get_cached_metadata("baldurs gate 3").unwrap(),
            Some(updated.clone())
        );
        let reopened_listed = reopened.list_cached_metadata().unwrap();
        assert_eq!(reopened_listed.len(), 2);
        assert_eq!(reopened_listed[0], updated);
        let legacy_after_reopen = reopened.get_cached_metadata("hades").unwrap().unwrap();
        assert!(legacy_after_reopen.screenshots.is_empty());
        assert_eq!(legacy_after_reopen.developer, None);
        assert_eq!(legacy_after_reopen.review_score_percent, None);
        assert_eq!(legacy_after_reopen.review_summary, None);
        assert_eq!(legacy_after_reopen.review_count, None);
        assert_eq!(legacy_after_reopen.controller_support, None);
        assert_eq!(legacy_after_reopen.trailer_url, None);
        assert_eq!(legacy_after_reopen.min_requirements, None);
        assert_eq!(legacy_after_reopen.rec_requirements, None);

        let legacy_json = serde_json::json!({
            "normalized_title": "celeste",
            "steam_app_id": 504230,
            "resolved_title": "Celeste",
            "cover_url": null,
            "hero_url": null,
            "summary": "Precision platformer",
            "genres": ["Indie", "Platformer"],
            "fetched_at": now
        });
        let deserialized: CachedGameMetadata = serde_json::from_value(legacy_json).unwrap();
        assert_eq!(deserialized.normalized_title, "celeste");
        assert!(deserialized.screenshots.is_empty());
        assert_eq!(deserialized.release_date, None);
        assert_eq!(deserialized.developer, None);
        assert_eq!(deserialized.metacritic_score, None);
        assert_eq!(deserialized.review_score_percent, None);
        assert_eq!(deserialized.review_summary, None);
        assert_eq!(deserialized.review_count, None);
        assert_eq!(deserialized.controller_support, None);
        assert_eq!(deserialized.trailer_url, None);
        assert_eq!(deserialized.min_requirements, None);
        assert_eq!(deserialized.rec_requirements, None);
    }

    #[test]
    fn metadata_cache_migrates_from_twelve_column_table_idempotently() {
        let dir = tempdir().unwrap();
        let db_path = dir.path().join("pre-intelligence.db");
        let fetched_at = Utc::now() - Duration::minutes(30);
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE metadata_cache (
                    normalized_title TEXT PRIMARY KEY,
                    steam_app_id INTEGER,
                    resolved_title TEXT NOT NULL,
                    cover_url TEXT,
                    hero_url TEXT,
                    summary TEXT,
                    genres_json TEXT NOT NULL DEFAULT '[]',
                    fetched_at TEXT NOT NULL,
                    screenshots_json TEXT NOT NULL DEFAULT '[]',
                    release_date TEXT,
                    developer TEXT,
                    metacritic_score INTEGER
                );",
            )
            .unwrap();
            conn.execute(
                "INSERT INTO metadata_cache (
                    normalized_title, steam_app_id, resolved_title,
                    cover_url, hero_url, summary, genres_json, fetched_at,
                    screenshots_json, release_date, developer, metacritic_score
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    "hollow knight",
                    367_520i64,
                    "Hollow Knight",
                    Some("https://cdn.example/hk-cover.jpg"),
                    Some("https://cdn.example/hk-hero.jpg"),
                    Some("Action adventure through Hallownest"),
                    "[\"Metroidvania\",\"Indie\"]",
                    format_sortable_timestamp(fetched_at),
                    "[\"https://cdn.example/hk-1.jpg\"]",
                    Some("24 Feb, 2017"),
                    Some("Team Cherry"),
                    Some(87i64)
                ],
            )
            .unwrap();
        }

        let store = Store::open(&db_path).unwrap();
        let row = store.get_cached_metadata("hollow knight").unwrap().unwrap();
        assert_eq!(row.developer.as_deref(), Some("Team Cherry"));
        assert_eq!(row.metacritic_score, Some(87));
        assert_eq!(row.review_score_percent, None);
        assert_eq!(row.review_summary, None);
        assert_eq!(row.review_count, None);
        assert_eq!(row.controller_support, None);
        assert_eq!(row.trailer_url, None);
        assert_eq!(row.min_requirements, None);
        assert_eq!(row.rec_requirements, None);

        let enriched = CachedGameMetadata {
            review_score_percent: Some(97),
            review_summary: Some("Overwhelmingly Positive".to_string()),
            review_count: Some(340_000),
            controller_support: Some("full".to_string()),
            trailer_url: Some("https://cdn.example/hk-trailer.mp4".to_string()),
            min_requirements: Some("Intel Core 2 Duo E5200 / 4 GB RAM".to_string()),
            rec_requirements: Some("Intel Core i5 / 8 GB RAM".to_string()),
            ..row
        };
        store.upsert_cached_metadata(&enriched).unwrap();
        drop(store);

        let reopened = Store::open(&db_path).unwrap();
        assert_eq!(
            reopened.get_cached_metadata("hollow knight").unwrap(),
            Some(enriched.clone())
        );
        assert_eq!(reopened.list_cached_metadata().unwrap(), vec![enriched]);
    }

    #[test]
    fn metadata_cache_protondb_tier_persistence_and_legacy_migration() {
        let dir = tempdir().unwrap();
        let db_path = dir.path().join("legacy-pre-protondb.db");
        let fetched_at = Utc::now() - Duration::minutes(45);
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE metadata_cache (
                    normalized_title TEXT PRIMARY KEY,
                    steam_app_id INTEGER,
                    resolved_title TEXT NOT NULL,
                    cover_url TEXT,
                    hero_url TEXT,
                    summary TEXT,
                    genres_json TEXT NOT NULL DEFAULT '[]',
                    fetched_at TEXT NOT NULL,
                    screenshots_json TEXT NOT NULL DEFAULT '[]',
                    release_date TEXT,
                    developer TEXT,
                    metacritic_score INTEGER,
                    review_score_percent INTEGER,
                    review_summary TEXT,
                    review_count INTEGER,
                    controller_support TEXT,
                    trailer_url TEXT,
                    min_requirements TEXT,
                    rec_requirements TEXT
                );",
            )
            .unwrap();
            conn.execute(
                "INSERT INTO metadata_cache (
                    normalized_title, steam_app_id, resolved_title,
                    cover_url, hero_url, summary, genres_json, fetched_at,
                    screenshots_json, release_date, developer, metacritic_score,
                    review_score_percent, review_summary, review_count,
                    controller_support, trailer_url, min_requirements, rec_requirements
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)",
                params![
                    "elden ring",
                    1_245_620i64,
                    "Elden Ring",
                    Some("https://cdn.example/er-cover.jpg"),
                    Some("https://cdn.example/er-hero.jpg"),
                    Some("Action RPG in the Lands Between"),
                    "[\"Action\",\"RPG\"]",
                    format_sortable_timestamp(fetched_at),
                    "[\"https://cdn.example/er-1.jpg\"]",
                    Some("25 Feb, 2022"),
                    Some("FromSoftware"),
                    Some(96i64),
                    Some(93i64),
                    Some("Very Positive"),
                    Some(750_000i64),
                    Some("full"),
                    Some("https://cdn.example/er-trailer.mp4"),
                    Some("Intel Core i5-8400 / 12 GB RAM"),
                    Some("Intel Core i7-8700K / 16 GB RAM")
                ],
            )
            .unwrap();
        }

        let store = Store::open(&db_path).unwrap();
        {
            let conn = store.lock_conn().unwrap();
            let synchronous: i64 = conn
                .query_row("PRAGMA synchronous", [], |row| row.get(0))
                .unwrap();
            let temp_store: i64 = conn
                .query_row("PRAGMA temp_store", [], |row| row.get(0))
                .unwrap();
            let cache_size: i64 = conn
                .query_row("PRAGMA cache_size", [], |row| row.get(0))
                .unwrap();
            assert_eq!(synchronous, 1);
            assert_eq!(temp_store, 2);
            assert_eq!(cache_size, -32000);
        }

        let migrated = store.get_cached_metadata("elden ring").unwrap().unwrap();
        assert_eq!(migrated.protondb_tier, None);
        assert_eq!(migrated.controller_support.as_deref(), Some("full"));

        let with_tier = CachedGameMetadata {
            protondb_tier: Some("gold".to_string()),
            ..migrated
        };
        store.upsert_cached_metadata(&with_tier).unwrap();
        assert_eq!(
            store.get_cached_metadata("elden ring").unwrap(),
            Some(with_tier.clone())
        );

        let updated_tier = CachedGameMetadata {
            protondb_tier: Some("platinum".to_string()),
            ..with_tier
        };
        store.upsert_cached_metadata(&updated_tier).unwrap();
        drop(store);

        let reopened = Store::open(&db_path).unwrap();
        assert_eq!(
            reopened.get_cached_metadata("elden ring").unwrap(),
            Some(updated_tier.clone())
        );
        assert_eq!(reopened.list_cached_metadata().unwrap(), vec![updated_tier]);

        let legacy_json = serde_json::json!({
            "normalized_title": "hades ii",
            "steam_app_id": 1145350,
            "resolved_title": "Hades II",
            "cover_url": null,
            "hero_url": null,
            "summary": "Sequel dungeon crawler",
            "genres": ["Action"],
            "fetched_at": Utc::now()
        });
        let parsed: CachedGameMetadata = serde_json::from_value(legacy_json).unwrap();
        assert_eq!(parsed.protondb_tier, None);
    }

    #[test]
    fn search_store_groups_filtered_size_range_and_controller_support() {
        let store = Store::open_in_memory().unwrap();
        let now = Utc::now();

        store
            .upsert_external_source(&ExternalSourceRecord {
                source_id: "src-a".to_string(),
                name: "Source A".to_string(),
                url: "https://example.invalid/a.json".to_string(),
                entry_count: 0,
                last_synced_at: now,
            })
            .unwrap();
        store
            .upsert_external_source(&ExternalSourceRecord {
                source_id: "src-b".to_string(),
                name: "Source B".to_string(),
                url: "https://example.invalid/b.json".to_string(),
                entry_count: 0,
                last_synced_at: now,
            })
            .unwrap();

        let small_norm = normalize_game_title("Celeste [RePack]");
        let medium_norm = normalize_game_title("Hades [RePack]");
        let large_norm = normalize_game_title("Starfield [RePack]");
        let blank_ctrl_norm = normalize_game_title("Factorio [RePack]");

        let entries_a = vec![
            ExternalDownloadRecord {
                download_key: "src-a:celeste".to_string(),
                source_id: "src-a".to_string(),
                source_name: "Source A".to_string(),
                raw_title: "Celeste [RePack]".to_string(),
                clean_title: "Celeste".to_string(),
                normalized_title: small_norm.clone(),
                file_size_text: "1.2 GB".to_string(),
                file_size_bytes: 1_200_000_000,
                uris: vec!["magnet:?xt=urn:btih:1".to_string()],
                upload_date: Some("2025-01-10T00:00:00Z".to_string()),
                steam_app_id: None,
                cover_url: None,
                hero_url: None,
                summary: None,
                genres: vec!["Indie".to_string()],
            },
            ExternalDownloadRecord {
                download_key: "src-a:hades".to_string(),
                source_id: "src-a".to_string(),
                source_name: "Source A".to_string(),
                raw_title: "Hades [RePack]".to_string(),
                clean_title: "Hades".to_string(),
                normalized_title: medium_norm.clone(),
                file_size_text: "8.0 GB".to_string(),
                file_size_bytes: 8_000_000_000,
                uris: vec!["magnet:?xt=urn:btih:2".to_string()],
                upload_date: Some("2025-02-10T00:00:00Z".to_string()),
                steam_app_id: None,
                cover_url: None,
                hero_url: None,
                summary: None,
                genres: vec!["Action".to_string()],
            },
            ExternalDownloadRecord {
                download_key: "src-a:starfield".to_string(),
                source_id: "src-a".to_string(),
                source_name: "Source A".to_string(),
                raw_title: "Starfield [RePack]".to_string(),
                clean_title: "Starfield".to_string(),
                normalized_title: large_norm.clone(),
                file_size_text: "95.0 GB".to_string(),
                file_size_bytes: 95_000_000_000,
                uris: vec!["magnet:?xt=urn:btih:3".to_string()],
                upload_date: Some("2025-03-10T00:00:00Z".to_string()),
                steam_app_id: None,
                cover_url: None,
                hero_url: None,
                summary: None,
                genres: vec!["RPG".to_string()],
            },
        ];
        let entries_b = vec![
            ExternalDownloadRecord {
                download_key: "src-b:hades".to_string(),
                source_id: "src-b".to_string(),
                source_name: "Source B".to_string(),
                raw_title: "Hades [GOG]".to_string(),
                clean_title: "Hades".to_string(),
                normalized_title: medium_norm.clone(),
                file_size_text: "12.0 GB".to_string(),
                file_size_bytes: 12_000_000_000,
                uris: vec!["magnet:?xt=urn:btih:4".to_string()],
                upload_date: Some("2025-02-20T00:00:00Z".to_string()),
                steam_app_id: None,
                cover_url: None,
                hero_url: None,
                summary: None,
                genres: vec!["Action".to_string()],
            },
            ExternalDownloadRecord {
                download_key: "src-b:factorio".to_string(),
                source_id: "src-b".to_string(),
                source_name: "Source B".to_string(),
                raw_title: "Factorio [RePack]".to_string(),
                clean_title: "Factorio".to_string(),
                normalized_title: blank_ctrl_norm.clone(),
                file_size_text: "5.0 GB".to_string(),
                file_size_bytes: 5_000_000_000,
                uris: vec!["magnet:?xt=urn:btih:5".to_string()],
                upload_date: Some("2025-04-01T00:00:00Z".to_string()),
                steam_app_id: None,
                cover_url: None,
                hero_url: None,
                summary: None,
                genres: vec!["Simulation".to_string()],
            },
        ];
        store.replace_external_downloads("src-a", &entries_a).unwrap();
        store.replace_external_downloads("src-b", &entries_b).unwrap();

        store
            .upsert_cached_metadata(&CachedGameMetadata {
                normalized_title: small_norm.clone(),
                resolved_title: "Celeste".to_string(),
                fetched_at: now,
                controller_support: Some("full".to_string()),
                ..CachedGameMetadata::default()
            })
            .unwrap();
        store
            .upsert_cached_metadata(&CachedGameMetadata {
                normalized_title: medium_norm.clone(),
                resolved_title: "Hades".to_string(),
                fetched_at: now,
                controller_support: Some("partial".to_string()),
                ..CachedGameMetadata::default()
            })
            .unwrap();
        store
            .upsert_cached_metadata(&CachedGameMetadata {
                normalized_title: blank_ctrl_norm.clone(),
                resolved_title: "Factorio".to_string(),
                fetched_at: now,
                controller_support: Some("   ".to_string()),
                ..CachedGameMetadata::default()
            })
            .unwrap();

        let (ctrl_items, ctrl_total) = store
            .search_store_groups_filtered(&StoreSearchFilter {
                controller_only: true,
                sort: "title".to_string(),
                limit: 20,
                ..StoreSearchFilter::default()
            })
            .unwrap();
        assert_eq!(ctrl_total, 2);
        assert_eq!(ctrl_items[0].normalized_title, small_norm);
        assert_eq!(ctrl_items[1].normalized_title, medium_norm);
        assert_eq!(ctrl_items[1].option_count, 2);

        let (mid_items, mid_total) = store
            .search_store_groups_filtered(&StoreSearchFilter {
                min_size_bytes: Some(2_000_000_000),
                max_size_bytes: Some(10_000_000_000),
                sort: "title".to_string(),
                limit: 20,
                ..StoreSearchFilter::default()
            })
            .unwrap();
        assert_eq!(mid_total, 2);
        assert_eq!(mid_items[0].normalized_title, blank_ctrl_norm);
        assert_eq!(mid_items[1].normalized_title, medium_norm);
        assert_eq!(mid_items[1].option_count, 1);
        assert_eq!(mid_items[1].best_size_bytes, 8_000_000_000);

        let (combo_items, combo_total) = store
            .search_store_groups_filtered(&StoreSearchFilter {
                min_size_bytes: Some(2_000_000_000),
                max_size_bytes: Some(10_000_000_000),
                controller_only: true,
                sort: "title".to_string(),
                limit: 20,
                ..StoreSearchFilter::default()
            })
            .unwrap();
        assert_eq!(combo_total, 1);
        assert_eq!(combo_items[0].normalized_title, medium_norm);

        let (empty_items, empty_total) = store
            .search_store_groups_filtered(&StoreSearchFilter {
                min_size_bytes: Some(20_000_000_000),
                max_size_bytes: Some(10_000_000_000),
                limit: 20,
                ..StoreSearchFilter::default()
            })
            .unwrap();
        assert_eq!(empty_total, 0);
        assert!(empty_items.is_empty());

        let (past_end_items, past_end_total) = store
            .search_store_groups_filtered(&StoreSearchFilter {
                controller_only: true,
                sort: "title".to_string(),
                limit: 10,
                offset: 50,
                ..StoreSearchFilter::default()
            })
            .unwrap();
        assert_eq!(past_end_total, 2);
        assert!(past_end_items.is_empty());
    }

    #[test]
    fn external_downloads_50k_stress_ingest_and_filtered_fts_search() {
        let store = Store::open_in_memory().unwrap();
        let now = Utc::now();

        let source_count = 5usize;
        let per_source = 10_000usize;
        let mut total_ingested = 0usize;

        for s in 0..source_count {
            let source_id = format!("hydra-src-{s}");
            let source_name = format!("Hydra Source {s}");
            store
                .upsert_external_source(&ExternalSourceRecord {
                    source_id: source_id.clone(),
                    name: source_name.clone(),
                    url: format!("https://example.invalid/{source_id}.json"),
                    entry_count: 0,
                    last_synced_at: now + Duration::seconds(s as i64),
                })
                .unwrap();

            let mut entries = Vec::with_capacity(per_source);
            for i in 0..per_source {
                let day = ((i + s) % 28) + 1;
                let month = (((i + s) / 28) % 12) + 1;
                let (raw_title, clean_title, normalized_title, file_size_bytes) = if i < 20 {
                    let raw = format!("Valkyrie Nebula {i:02} [Build {s}{i:02}] [RePack]");
                    let clean = format!("Valkyrie Nebula {i:02}");
                    let norm = format!("valkyrie nebula {i:02}");
                    let size = (i as u64 + 1) * 1_000_000_000 + (s as u64) * 50_000_000;
                    (raw, clean, norm, size)
                } else {
                    let raw = format!("Atlas Frontier {s} {i:05} [Build {i}] [RePack]");
                    let clean = format!("Atlas Frontier {s} {i:05}");
                    let norm = format!("atlas frontier {s} {i:05}");
                    let size = ((i % 80) as u64 + 1) * 1_000_000_000;
                    (raw, clean, norm, size)
                };

                entries.push(ExternalDownloadRecord {
                    download_key: format!("{source_id}:{i}"),
                    source_id: source_id.clone(),
                    source_name: source_name.clone(),
                    raw_title,
                    clean_title,
                    normalized_title,
                    file_size_text: format!("{:.1} GB", file_size_bytes as f64 / 1_000_000_000.0),
                    file_size_bytes,
                    uris: vec![format!("magnet:?xt=urn:btih:{s:02x}{i:038x}")],
                    upload_date: Some(format!("2025-{month:02}-{day:02}T00:00:00Z")),
                    steam_app_id: None,
                    cover_url: None,
                    hero_url: None,
                    summary: None,
                    genres: vec![],
                });
            }

            let count = store
                .replace_external_downloads(&source_id, &entries)
                .unwrap();
            assert_eq!(count, per_source);
            total_ingested += count;
        }

        assert_eq!(total_ingested, 50_000);
        let stored_sum: usize = store
            .list_external_sources()
            .unwrap()
            .into_iter()
            .map(|src| src.entry_count)
            .sum();
        assert_eq!(stored_sum, 50_000);

        for i in 0..20usize {
            let controller_support = if i % 2 == 0 {
                Some("full".to_string())
            } else if i == 5 {
                Some("   ".to_string())
            } else {
                None
            };
            store
                .upsert_cached_metadata(&CachedGameMetadata {
                    normalized_title: format!("valkyrie nebula {i:02}"),
                    steam_app_id: Some(900_000 + i as u64),
                    resolved_title: format!("Valkyrie Nebula {i:02}"),
                    fetched_at: now,
                    controller_support,
                    protondb_tier: Some("platinum".to_string()),
                    ..CachedGameMetadata::default()
                })
                .unwrap();
        }

        let min_bytes = 5_000_000_000u64;
        let max_bytes = 15_000_000_000u64;

        let fts_start = std::time::Instant::now();
        let (fts_items, fts_total) = store
            .search_store_groups_filtered(&StoreSearchFilter {
                query: Some("Valkyrie Nebula".to_string()),
                source_id: None,
                genre: None,
                sort: "title".to_string(),
                min_size_bytes: Some(min_bytes),
                max_size_bytes: Some(max_bytes),
                controller_only: true,
                instant_play_only: false,
                limit: 20,
                offset: 0,
            })
            .unwrap();
        let fts_elapsed = fts_start.elapsed();

        assert!(
            fts_elapsed < std::time::Duration::from_secs(1),
            "50k filtered FTS search took {fts_elapsed:?}"
        );
        assert_eq!(fts_total, 6);
        assert_eq!(fts_items.len(), 6);

        let expected_indices = [4usize, 6, 8, 10, 12, 14];
        for (item, expected_idx) in fts_items.iter().zip(expected_indices.iter()) {
            assert_eq!(
                item.normalized_title,
                format!("valkyrie nebula {expected_idx:02}")
            );
            assert!(item.best_size_bytes >= min_bytes && item.best_size_bytes <= max_bytes);
            if *expected_idx == 14 {
                assert_eq!(item.option_count, 1);
                assert_eq!(item.best_size_bytes, 15_000_000_000);
            } else {
                assert_eq!(item.option_count, 5);
            }
        }

        let browse_start = std::time::Instant::now();
        let (browse_items, browse_total) = store
            .search_store_groups_filtered(&StoreSearchFilter {
                query: None,
                source_id: None,
                genre: None,
                sort: "title".to_string(),
                min_size_bytes: Some(min_bytes),
                max_size_bytes: Some(max_bytes),
                controller_only: true,
                instant_play_only: false,
                limit: 20,
                offset: 0,
            })
            .unwrap();
        let browse_elapsed = browse_start.elapsed();

        assert!(
            browse_elapsed < std::time::Duration::from_secs(1),
            "50k filtered controller browse took {browse_elapsed:?}"
        );
        assert_eq!(browse_total, 6);
        assert_eq!(browse_items, fts_items);
    }

    #[test]
    fn gaming_activity_summary_tracks_streaks_gaps_and_top_games() {
        let store = Store::open_in_memory().unwrap();
        let empty = store.get_gaming_activity_summary(30).unwrap();
        assert_eq!(empty.total_seconds_30d, 0);
        assert_eq!(empty.sessions_count_30d, 0);
        assert_eq!(empty.current_streak_days, 0);
        assert_eq!(empty.longest_streak_days, 0);
        assert!(empty.top_games.is_empty());

        let now = Utc::now();
        let today = now.date_naive();
        let day_dt = |days_ago: i64, hour: u32| -> DateTime<Utc> {
            (today - chrono::Duration::days(days_ago))
                .and_hms_opt(hour, 0, 0)
                .unwrap()
                .and_utc()
        };

        store
            .upsert_installed_game(&InstalledGameRecord {
                source_id: "src-1".to_string(),
                game_id: "hollow-knight".to_string(),
                version: "1.5".to_string(),
                platform: "windows".to_string(),
                title: "Hollow Knight".to_string(),
                install_path: "/games/hollow-knight".to_string(),
                size_bytes: 1000,
                playtime_seconds: 0,
                last_played_at: None,
                installed_at: now,
            })
            .unwrap();
        store
            .upsert_installed_game(&InstalledGameRecord {
                source_id: "src-1".to_string(),
                game_id: "hades".to_string(),
                version: "1.0".to_string(),
                platform: "windows".to_string(),
                title: "Hades".to_string(),
                install_path: "/games/hades".to_string(),
                size_bytes: 1000,
                playtime_seconds: 0,
                last_played_at: None,
                installed_at: now,
            })
            .unwrap();

        store
            .record_play_session("src-1", "hollow-knight", day_dt(0, 10), day_dt(0, 11), 3600)
            .unwrap();
        store
            .record_play_session("src-1", "hollow-knight", day_dt(0, 14), day_dt(0, 15), 2400)
            .unwrap();
        store
            .record_play_session("src-1", "hades", day_dt(1, 12), day_dt(1, 13), 2400)
            .unwrap();
        store
            .record_play_session("src-1", "uninstalled-rpg", day_dt(2, 12), day_dt(2, 13), 900)
            .unwrap();

        for offset in 10..=14 {
            store
                .record_play_session(
                    "src-1",
                    "hades",
                    day_dt(offset, 12),
                    day_dt(offset, 13),
                    600,
                )
                .unwrap();
        }

        store
            .record_play_session("src-1", "ancient-game", day_dt(45, 12), day_dt(45, 13), 9999)
            .unwrap();

        let summary = store.get_gaming_activity_summary(30).unwrap();
        assert_eq!(summary.current_streak_days, 3);
        assert_eq!(summary.longest_streak_days, 5);
        assert_eq!(summary.sessions_count_30d, 9);
        assert_eq!(summary.total_seconds_30d, 3600 + 2400 + 2400 + 900 + 5 * 600);
        assert_eq!(summary.top_games.len(), 3);
        assert_eq!(summary.top_games[0].game_id, "hollow-knight");
        assert_eq!(summary.top_games[0].title, "Hollow Knight");
        assert_eq!(summary.top_games[0].seconds, 6000);
        assert_eq!(summary.top_games[0].sessions, 2);
        assert_eq!(summary.top_games[1].game_id, "hades");
        assert_eq!(summary.top_games[1].title, "Hades");
        assert_eq!(summary.top_games[1].seconds, 5400);
        assert_eq!(summary.top_games[1].sessions, 6);
        assert_eq!(summary.top_games[2].game_id, "uninstalled-rpg");
        assert_eq!(summary.top_games[2].title, "uninstalled-rpg");
        assert_eq!(summary.top_games[2].seconds, 900);

        let yesterday_streak = compute_play_streaks(
            &[
                today - chrono::Duration::days(1),
                today - chrono::Duration::days(2),
                today - chrono::Duration::days(3),
            ],
            today,
        );
        assert_eq!(yesterday_streak, (3, 3));

        let broken_streak = compute_play_streaks(
            &[
                today - chrono::Duration::days(2),
                today - chrono::Duration::days(3),
                today - chrono::Duration::days(4),
                today - chrono::Duration::days(5),
            ],
            today,
        );
        assert_eq!(broken_streak, (0, 4));
    }

    #[test]
    fn prune_stale_metadata_cache_removes_only_expired_rows() {
        let store = Store::open_in_memory().unwrap();
        let now = Utc::now();

        store
            .upsert_cached_metadata(&CachedGameMetadata {
                normalized_title: "fresh game".to_string(),
                resolved_title: "Fresh Game".to_string(),
                fetched_at: now - chrono::Duration::days(2),
                ..CachedGameMetadata::default()
            })
            .unwrap();
        store
            .upsert_cached_metadata(&CachedGameMetadata {
                normalized_title: "stale game".to_string(),
                resolved_title: "Stale Game".to_string(),
                fetched_at: now - chrono::Duration::days(20),
                ..CachedGameMetadata::default()
            })
            .unwrap();

        let deleted = store.prune_stale_metadata_cache(14).unwrap();
        assert_eq!(deleted, 1);
        assert!(store.get_cached_metadata("fresh game").unwrap().is_some());
        assert!(store.get_cached_metadata("stale game").unwrap().is_none());
    }

    #[test]
    fn wishlist_crud_upserts_lists_desc_and_removes() {
        let store = Store::open_in_memory().unwrap();
        assert!(store.list_wishlist().unwrap().is_empty());

        let base = Utc::now();
        let older = WishlistEntryRecord {
            normalized_title: "hollow knight".to_string(),
            title: "Hollow Knight".to_string(),
            cover_url: Some("https://cdn.example.org/hk.jpg".to_string()),
            steam_app_id: Some(367520),
            added_at: base - Duration::hours(5),
        };
        let newer = WishlistEntryRecord {
            normalized_title: "silksong".to_string(),
            title: "Hollow Knight: Silksong".to_string(),
            cover_url: None,
            steam_app_id: Some(1030300),
            added_at: base,
        };

        store.upsert_wishlist(&older).unwrap();
        store.upsert_wishlist(&newer).unwrap();

        let listed = store.list_wishlist().unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].normalized_title, "silksong");
        assert_eq!(listed[1].normalized_title, "hollow knight");
        assert_eq!(listed[1].steam_app_id, Some(367520));

        let updated_older = WishlistEntryRecord {
            normalized_title: "hollow knight".to_string(),
            title: "Hollow Knight Voidheart".to_string(),
            cover_url: Some("https://cdn.example.org/hk-v2.jpg".to_string()),
            steam_app_id: Some(367520),
            added_at: base + Duration::hours(2),
        };
        store.upsert_wishlist(&updated_older).unwrap();

        let after_update = store.list_wishlist().unwrap();
        assert_eq!(after_update.len(), 2);
        assert_eq!(after_update[0].normalized_title, "hollow knight");
        assert_eq!(after_update[0].title, "Hollow Knight Voidheart");
        assert_eq!(
            after_update[0].cover_url.as_deref(),
            Some("https://cdn.example.org/hk-v2.jpg")
        );

        assert!(store.remove_wishlist("silksong").unwrap());
        assert!(!store.remove_wishlist("silksong").unwrap());
        let remaining = store.list_wishlist().unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].normalized_title, "hollow knight");
    }

    #[test]
    fn detect_installed_game_updates_detects_newer_and_ignores_older_or_same_day() {
        let store = Store::open_in_memory().unwrap();
        let installed_at = DateTime::parse_from_rfc3339("2026-03-10T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);

        store
            .upsert_external_source(&ExternalSourceRecord {
                source_id: "ext-repacks".to_string(),
                name: "Community Repacks".to_string(),
                url: "https://example.org/repacks.json".to_string(),
                entry_count: 0,
                last_synced_at: installed_at,
            })
            .unwrap();
        store
            .upsert_external_source(&ExternalSourceRecord {
                source_id: "ext-gog".to_string(),
                name: "GOG Releases".to_string(),
                url: "https://example.org/gog.json".to_string(),
                entry_count: 0,
                last_synced_at: installed_at,
            })
            .unwrap();

        store
            .upsert_installed_game(&InstalledGameRecord {
                source_id: "ext-repacks".to_string(),
                game_id: "hollow-knight".to_string(),
                version: "1.4.0".to_string(),
                platform: "windows".to_string(),
                title: "Hollow Knight".to_string(),
                install_path: "/games/hollow-knight".to_string(),
                size_bytes: 5_000_000_000,
                playtime_seconds: 1200,
                last_played_at: None,
                installed_at,
            })
            .unwrap();

        store
            .upsert_installed_game(&InstalledGameRecord {
                source_id: "ext-repacks".to_string(),
                game_id: "celeste".to_string(),
                version: "1.4.0".to_string(),
                platform: "windows".to_string(),
                title: "Celeste".to_string(),
                install_path: "/games/celeste".to_string(),
                size_bytes: 1_200_000_000,
                playtime_seconds: 600,
                last_played_at: None,
                installed_at,
            })
            .unwrap();

        store
            .upsert_installed_game(&InstalledGameRecord {
                source_id: "src-peer".to_string(),
                game_id: "hades".to_string(),
                version: "1.0.0".to_string(),
                platform: "linux-x86_64".to_string(),
                title: "Hades".to_string(),
                install_path: "/games/hades".to_string(),
                size_bytes: 8_000_000_000,
                playtime_seconds: 300,
                last_played_at: None,
                installed_at,
            })
            .unwrap();

        store
            .replace_external_downloads(
                "ext-repacks",
                &[
                    ExternalDownloadRecord {
                        download_key: "ext-repacks:hk-old".to_string(),
                        source_id: "ext-repacks".to_string(),
                        source_name: "Community Repacks".to_string(),
                        raw_title: "Hollow Knight v1.3".to_string(),
                        clean_title: "Hollow Knight".to_string(),
                        normalized_title: normalize_game_title("Hollow Knight"),
                        file_size_text: "5 GB".to_string(),
                        file_size_bytes: 5_000_000_000,
                        uris: vec!["magnet:?xt=urn:btih:1".to_string()],
                        upload_date: Some("2026-03-01".to_string()),
                        steam_app_id: None,
                        cover_url: None,
                        hero_url: None,
                        summary: None,
                        genres: vec![],
                    },
                    ExternalDownloadRecord {
                        download_key: "ext-repacks:hk-mid".to_string(),
                        source_id: "ext-repacks".to_string(),
                        source_name: "Community Repacks".to_string(),
                        raw_title: "Hollow Knight v1.5".to_string(),
                        clean_title: "Hollow Knight".to_string(),
                        normalized_title: normalize_game_title("Hollow Knight"),
                        file_size_text: "5.2 GB".to_string(),
                        file_size_bytes: 5_200_000_000,
                        uris: vec!["magnet:?xt=urn:btih:2".to_string()],
                        upload_date: Some("2026-03-14".to_string()),
                        steam_app_id: None,
                        cover_url: None,
                        hero_url: None,
                        summary: None,
                        genres: vec![],
                    },
                    ExternalDownloadRecord {
                        download_key: "ext-repacks:celeste-sameday".to_string(),
                        source_id: "ext-repacks".to_string(),
                        source_name: "Community Repacks".to_string(),
                        raw_title: "Celeste v1.4.1".to_string(),
                        clean_title: "Celeste".to_string(),
                        normalized_title: normalize_game_title("Celeste"),
                        file_size_text: "1.2 GB".to_string(),
                        file_size_bytes: 1_200_000_000,
                        uris: vec!["magnet:?xt=urn:btih:3".to_string()],
                        upload_date: Some("2026-03-10T22:00:00Z".to_string()),
                        steam_app_id: None,
                        cover_url: None,
                        hero_url: None,
                        summary: None,
                        genres: vec![],
                    },
                    ExternalDownloadRecord {
                        download_key: "ext-repacks:celeste-within-24h".to_string(),
                        source_id: "ext-repacks".to_string(),
                        source_name: "Community Repacks".to_string(),
                        raw_title: "Celeste v1.4.2".to_string(),
                        clean_title: "Celeste".to_string(),
                        normalized_title: normalize_game_title("Celeste"),
                        file_size_text: "1.2 GB".to_string(),
                        file_size_bytes: 1_200_000_000,
                        uris: vec!["magnet:?xt=urn:btih:4".to_string()],
                        upload_date: Some("2026-03-11T06:00:00Z".to_string()),
                        steam_app_id: None,
                        cover_url: None,
                        hero_url: None,
                        summary: None,
                        genres: vec![],
                    },
                ],
            )
            .unwrap();

        store
            .replace_external_downloads(
                "ext-gog",
                &[ExternalDownloadRecord {
                    download_key: "ext-gog:hk-newest".to_string(),
                    source_id: "ext-gog".to_string(),
                    source_name: "GOG Releases".to_string(),
                    raw_title: "Hollow Knight v1.5.78 [GOG]".to_string(),
                    clean_title: "Hollow Knight".to_string(),
                    normalized_title: normalize_game_title("Hollow Knight"),
                    file_size_text: "5.5 GB".to_string(),
                    file_size_bytes: 5_500_000_000,
                    uris: vec!["magnet:?xt=urn:btih:5".to_string()],
                    upload_date: Some("2026-03-20T08:00:00Z".to_string()),
                    steam_app_id: None,
                    cover_url: None,
                    hero_url: None,
                    summary: None,
                    genres: vec![],
                }],
            )
            .unwrap();

        store
            .upsert_source(&sample_source("src-peer", "Friend Peer Source", 1))
            .unwrap();
        let mut hades_cat = sample_catalog_entry("hades", "Hades", "Roguelike", &["Action"]);
        hades_cat.version = "1.1.0".to_string();
        store
            .replace_catalog_entries("src-peer", &[hades_cat])
            .unwrap();
        let mut hades_manifest = sample_manifest("src-peer", "hades");
        hades_manifest.payload.title = "Hades".to_string();
        hades_manifest.payload.version = "1.1.0".to_string();
        hades_manifest.payload.release_date = installed_at + Duration::days(3);
        store.save_manifest(&hades_manifest).unwrap();

        let notices = store.detect_installed_game_updates().unwrap();
        assert_eq!(notices.len(), 2);

        let hk_notice = notices
            .iter()
            .find(|n| n.game_id == "hollow-knight")
            .expect("hollow knight update detected");
        assert_eq!(hk_notice.latest_source_name, "GOG Releases");
        assert_eq!(hk_notice.latest_raw_title, "Hollow Knight v1.5.78 [GOG]");
        assert_eq!(hk_notice.latest_upload_date, "2026-03-20T08:00:00Z");
        assert_eq!(hk_notice.normalized_title, "hollow knight");

        let hades_notice = notices
            .iter()
            .find(|n| n.game_id == "hades")
            .expect("hades catalog update detected");
        assert_eq!(hades_notice.latest_source_name, "Friend Peer Source");
        assert_eq!(hades_notice.latest_raw_title, "Hades v1.1.0");
        assert_eq!(hades_notice.normalized_title, "hades");

        assert!(notices.iter().all(|n| n.game_id != "celeste"));
    }

    #[test]
    fn optimize_database_checkpoints_wal_and_returns_valid_sizes() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("peerdeck-metrics.db");
        let store = Store::open(&db_path).unwrap();

        let big_payload = "x".repeat(4096);
        for i in 0..80 {
            store
                .set_setting(&format!("temp-key-{i}"), &big_payload)
                .unwrap();
        }
        let (db_before, wal_before) = store.database_file_sizes();
        assert!(db_before > 0);
        let total_before = db_before + wal_before;
        assert!(total_before > 0);

        {
            let conn = store.lock_conn().unwrap();
            conn.execute("DELETE FROM settings WHERE key LIKE 'temp-key-%'", [])
                .unwrap();
        }

        let (before_bytes, after_bytes) = store.optimize_database().unwrap();
        assert!(before_bytes > 0);
        assert!(after_bytes > 0);
        assert!(after_bytes <= before_bytes);

        let (db_after, wal_after) = store.database_file_sizes();
        assert_eq!(db_after + wal_after, after_bytes);
        assert_eq!(wal_after, 0);

        assert_eq!(store.count_installed_games().unwrap(), 0);
        assert_eq!(store.count_catalog_releases().unwrap(), 0);
    }

    #[test]
    fn activity_events_record_dedup_order_and_prune_to_200_rows() {
        let store = Store::open_in_memory().unwrap();
        let t0 = DateTime::parse_from_rfc3339("2026-06-01T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);

        let id1 = store
            .record_activity_event_at("game_played", Some("hades"), "Hades", "Launched game", t0)
            .unwrap();
        let id_dup = store
            .record_activity_event_at(
                "game_played",
                Some("hades"),
                "Hades",
                "Launched again",
                t0 + Duration::minutes(15),
            )
            .unwrap();
        assert_eq!(id1, id_dup);

        let id_other_game = store
            .record_activity_event_at(
                "game_played",
                Some("celeste"),
                "Celeste",
                "Launched game",
                t0 + Duration::minutes(16),
            )
            .unwrap();
        assert_ne!(id_other_game, id1);

        let id_after_window = store
            .record_activity_event_at(
                "game_played",
                Some("hades"),
                "Hades",
                "Second session",
                t0 + Duration::minutes(31),
            )
            .unwrap();
        assert_ne!(id_after_window, id1);

        let id_friend = store
            .record_activity_event_at(
                "friend_added",
                None,
                "Alex",
                "Added Alex to friends",
                t0 + Duration::minutes(32),
            )
            .unwrap();

        let listed = store.list_activity_events(10).unwrap();
        assert_eq!(listed.len(), 4);
        assert_eq!(listed[0].id, id_friend);
        assert_eq!(listed[0].event_kind, "friend_added");
        assert_eq!(listed[0].game_id, None);
        assert_eq!(listed[1].id, id_after_window);
        assert_eq!(listed[2].id, id_other_game);
        assert_eq!(listed[3].id, id1);

        let store_prune = Store::open_in_memory().unwrap();
        for i in 0..225 {
            store_prune
                .record_activity_event_at(
                    "trophy_unlocked",
                    Some("elden-ring"),
                    "Elden Ring",
                    &format!("Trophy {i}"),
                    t0 + Duration::seconds(i),
                )
                .unwrap();
        }
        let total_rows: i64 = {
            let conn = store_prune.lock_conn().unwrap();
            conn.query_row("SELECT COUNT(*) FROM activity_events", [], |row| row.get(0))
                .unwrap()
        };
        assert_eq!(total_rows, 200);

        let capped = store_prune.list_activity_events(500).unwrap();
        assert_eq!(capped.len(), 100);
        assert_eq!(capped[0].detail, "Trophy 224");
        assert_eq!(capped[99].detail, "Trophy 125");

        let default_limit = store_prune.list_activity_events(0).unwrap();
        assert_eq!(default_limit.len(), 30);
    }

    #[test]
    fn list_featured_external_candidates_prioritizes_artwork_multi_source_and_recency() {
        let store = Store::open_in_memory().unwrap();
        let now = DateTime::parse_from_rfc3339("2026-12-20T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);

        store
            .upsert_external_source(&ExternalSourceRecord {
                source_id: "ext-alpha".to_string(),
                name: "Alpha Feed".to_string(),
                url: "https://example.org/alpha.json".to_string(),
                entry_count: 3,
                last_synced_at: now,
            })
            .unwrap();
        store
            .upsert_external_source(&ExternalSourceRecord {
                source_id: "ext-beta".to_string(),
                name: "Beta Feed".to_string(),
                url: "https://example.org/beta.json".to_string(),
                entry_count: 1,
                last_synced_at: now,
            })
            .unwrap();

        let make_ext = |key: &str,
                        source_id: &str,
                        source_name: &str,
                        title: &str,
                        upload_date: &str| ExternalDownloadRecord {
            download_key: key.to_string(),
            source_id: source_id.to_string(),
            source_name: source_name.to_string(),
            raw_title: title.to_string(),
            clean_title: title.to_string(),
            normalized_title: normalize_game_title(title),
            file_size_text: "10 GB".to_string(),
            file_size_bytes: 10_000_000_000,
            uris: vec!["magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".to_string()],
            upload_date: Some(upload_date.to_string()),
            steam_app_id: None,
            cover_url: None,
            hero_url: None,
            summary: None,
            genres: Vec::new(),
        };

        store
            .replace_external_downloads(
                "ext-alpha",
                &[
                    make_ext("k-art-multi-1", "ext-alpha", "Alpha Feed", "Stellar Odyssey", "2026-12-18"),
                    make_ext("k-art-old", "ext-alpha", "Alpha Feed", "Ancient Relics", "2025-01-10"),
                    make_ext("k-noart-new", "ext-alpha", "Alpha Feed", "Plain Recent", "2026-12-19"),
                ],
            )
            .unwrap();
        store
            .replace_external_downloads(
                "ext-beta",
                &[make_ext(
                    "k-art-multi-2",
                    "ext-beta",
                    "Beta Feed",
                    "Stellar Odyssey",
                    "2026-12-19",
                )],
            )
            .unwrap();

        store
            .upsert_cached_metadata(&CachedGameMetadata {
                normalized_title: "stellar odyssey".to_string(),
                steam_app_id: Some(1001),
                resolved_title: "Stellar Odyssey".to_string(),
                cover_url: Some("https://cdn.example.org/stellar-cover.jpg".to_string()),
                hero_url: Some("https://cdn.example.org/stellar-hero.jpg".to_string()),
                summary: Some("Epic sci-fi RPG".to_string()),
                genres: vec!["RPG".to_string()],
                fetched_at: now,
                ..Default::default()
            })
            .unwrap();
        store
            .upsert_cached_metadata(&CachedGameMetadata {
                normalized_title: "ancient relics".to_string(),
                steam_app_id: Some(1002),
                resolved_title: "Ancient Relics".to_string(),
                cover_url: Some("https://cdn.example.org/ancient-cover.jpg".to_string()),
                hero_url: Some("https://cdn.example.org/ancient-hero.jpg".to_string()),
                summary: None,
                genres: vec!["Adventure".to_string()],
                fetched_at: now,
                ..Default::default()
            })
            .unwrap();

        let ranked = store.list_featured_external_candidates_at(10, now).unwrap();
        assert_eq!(ranked.len(), 3);
        assert_eq!(ranked[0].summary.normalized_title, "stellar odyssey");
        assert_eq!(ranked[0].summary.option_count, 2);
        assert_eq!(ranked[0].distinct_source_count, 2);
        assert_eq!(ranked[1].summary.normalized_title, "ancient relics");
        assert_eq!(ranked[1].distinct_source_count, 1);
        assert_eq!(ranked[2].summary.normalized_title, "plain recent");

        let top_one = store.list_featured_external_candidates_at(1, now).unwrap();
        assert_eq!(top_one.len(), 1);
        assert_eq!(top_one[0].summary.normalized_title, "stellar odyssey");
        assert_eq!(top_one[0].summary.source_count, 2);
    }

    #[test]
    fn external_store_group_summary_counts_distinct_sources_accurately() {
        let store = Store::open_in_memory().unwrap();
        let now = Utc::now();
        for (sid, name) in [
            ("ext-a", "Source A"),
            ("ext-b", "Source B"),
            ("ext-c", "Source C"),
        ] {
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

        let make_release = |key: &str, sid: &str, sname: &str, raw: &str, clean: &str| {
            ExternalDownloadRecord {
                download_key: key.to_string(),
                source_id: sid.to_string(),
                source_name: sname.to_string(),
                raw_title: raw.to_string(),
                clean_title: clean.to_string(),
                normalized_title: normalize_game_title(clean),
                file_size_text: "20 GB".to_string(),
                file_size_bytes: 20_000_000_000,
                uris: vec![
                    "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".to_string(),
                ],
                upload_date: Some("2026-12-20".to_string()),
                steam_app_id: None,
                cover_url: None,
                hero_url: None,
                summary: None,
                genres: vec!["Action".to_string()],
            }
        };

        store
            .replace_external_downloads(
                "ext-a",
                &[
                    make_release("k-a1", "ext-a", "Source A", "Cyber Quest v1.0", "Cyber Quest"),
                    make_release("k-a2", "ext-a", "Source A", "Cyber Quest v1.1", "Cyber Quest"),
                    make_release("k-a3", "ext-a", "Source A", "Solo Indie", "Solo Indie"),
                ],
            )
            .unwrap();
        store
            .replace_external_downloads(
                "ext-b",
                &[make_release(
                    "k-b1",
                    "ext-b",
                    "Source B",
                    "Cyber Quest Repack",
                    "Cyber Quest",
                )],
            )
            .unwrap();
        store
            .replace_external_downloads(
                "ext-c",
                &[make_release(
                    "k-c1",
                    "ext-c",
                    "Source C",
                    "Cyber Quest Portable",
                    "Cyber Quest",
                )],
            )
            .unwrap();

        let page = store
            .search_external_grouped("", None, None, "title", 50, 0)
            .unwrap();
        assert_eq!(page.total_count, 2);

        let cyber = page
            .items
            .iter()
            .find(|g| g.normalized_title == "cyber quest")
            .unwrap();
        assert_eq!(cyber.option_count, 4);
        assert_eq!(cyber.source_count, 3);

        let solo = page
            .items
            .iter()
            .find(|g| g.normalized_title == "solo indie")
            .unwrap();
        assert_eq!(solo.option_count, 1);
        assert_eq!(solo.source_count, 1);

        let filtered_single = store
            .search_external_grouped("Cyber", Some("ext-a"), None, "title", 50, 0)
            .unwrap();
        assert_eq!(filtered_single.items.len(), 1);
        assert_eq!(filtered_single.items[0].option_count, 2);
        assert_eq!(filtered_single.items[0].source_count, 1);
    }

    #[test]
    fn list_game_sessions_filters_aggregates_orders_and_prunes() {
        let store = Store::open_in_memory().unwrap();
        let empty = store.list_game_sessions(None, 20).unwrap();
        assert!(empty.sessions.is_empty());
        assert_eq!(empty.total_sessions, 0);
        assert_eq!(empty.average_session_seconds, 0);
        assert_eq!(empty.longest_session_seconds, 0);

        let base = Utc::now() - Duration::hours(20);
        let at_min = |mins: i64| base + Duration::minutes(mins);

        let skipped = store
            .record_play_session_with_title(
                "src-1",
                "hades",
                "Hades",
                at_min(0),
                at_min(0),
                0,
            )
            .unwrap();
        assert_eq!(skipped, 0);

        let h1 = store
            .record_play_session_with_title(
                "src-1",
                "hades",
                "Hades",
                at_min(10),
                at_min(20),
                600,
            )
            .unwrap();
        let c1 = store
            .record_play_session_with_title(
                "src-1",
                "celeste",
                "Celeste",
                at_min(30),
                at_min(60),
                1800,
            )
            .unwrap();
        let h2 = store
            .record_play_session_with_title(
                "src-1",
                "hades",
                "Hades",
                at_min(70),
                at_min(100),
                1800,
            )
            .unwrap();
        let h3 = store
            .record_play_session_with_title(
                "src-1",
                "hades",
                "Hades",
                at_min(110),
                at_min(125),
                900,
            )
            .unwrap();

        assert!(h1 > 0 && c1 > h1 && h2 > c1 && h3 > h2);

        let hades_limited = store.list_game_sessions(Some("hades"), 2).unwrap();
        assert_eq!(hades_limited.total_sessions, 3);
        assert_eq!(hades_limited.average_session_seconds, 1100);
        assert_eq!(hades_limited.longest_session_seconds, 1800);
        assert_eq!(hades_limited.sessions.len(), 2);
        assert_eq!(hades_limited.sessions[0].id, h3);
        assert_eq!(hades_limited.sessions[0].game_title, "Hades");
        assert_eq!(hades_limited.sessions[0].duration_seconds, 900);
        assert_eq!(hades_limited.sessions[1].id, h2);
        assert_eq!(hades_limited.sessions[1].duration_seconds, 1800);

        let global_all = store.list_game_sessions(None, 0).unwrap();
        assert_eq!(global_all.total_sessions, 4);
        assert_eq!(global_all.average_session_seconds, 1275);
        assert_eq!(global_all.longest_session_seconds, 1800);
        assert_eq!(global_all.sessions.len(), 4);
        assert_eq!(global_all.sessions[0].id, h3);
        assert_eq!(global_all.sessions[1].id, h2);
        assert_eq!(global_all.sessions[2].id, c1);
        assert_eq!(global_all.sessions[2].game_title, "Celeste");
        assert_eq!(global_all.sessions[3].id, h1);

        store
            .upsert_installed_game(&InstalledGameRecord {
                source_id: "src-legacy".to_string(),
                game_id: "legacy-rpg".to_string(),
                version: "1.0".to_string(),
                platform: "windows".to_string(),
                title: "Legacy RPG".to_string(),
                install_path: "/games/legacy-rpg".to_string(),
                size_bytes: 1000,
                playtime_seconds: 0,
                last_played_at: None,
                installed_at: Utc::now(),
            })
            .unwrap();
        store
            .record_play_session("src-legacy", "legacy-rpg", at_min(130), at_min(140), 600)
            .unwrap();
        let legacy = store.list_game_sessions(Some("legacy-rpg"), 10).unwrap();
        assert_eq!(legacy.sessions.len(), 1);
        assert_eq!(legacy.sessions[0].game_title, "Legacy RPG");

        let store_prune = Store::open_in_memory().unwrap();
        let prune_base = Utc::now() - Duration::minutes(2000);
        for idx in 0..1015i64 {
            store_prune
                .record_play_session_with_title(
                    "src-1",
                    "endless",
                    "Endless",
                    prune_base + Duration::seconds(idx * 60),
                    prune_base + Duration::seconds(idx * 60 + 30),
                    (idx as u64) + 1,
                )
                .unwrap();
        }
        let capped = store_prune.list_game_sessions(Some("endless"), 500).unwrap();
        assert_eq!(capped.total_sessions, 1000);
        assert_eq!(capped.sessions.len(), 100);
        assert_eq!(capped.longest_session_seconds, 1015);
        assert_eq!(capped.sessions[0].duration_seconds, 1015);

        let default_capped = store_prune.list_game_sessions(None, 0).unwrap();
        assert_eq!(default_capped.sessions.len(), 20);
    }

    #[test]
    fn search_store_groups_filtered_instant_play_detection_and_exact_count() {
        let store = Store::open_in_memory().unwrap();
        let now = Utc::now();

        for (sid, name) in [
            ("ext-fitgirl", "FitGirl Repacks"),
            ("ext-steamrip", "SteamRIP"),
            ("ext-community", "Community"),
        ] {
            store
                .upsert_external_source(&ExternalSourceRecord {
                    source_id: sid.to_string(),
                    name: name.to_string(),
                    url: format!("https://example.org/{sid}.json"),
                    entry_count: 1,
                    last_synced_at: now,
                })
                .unwrap();
        }

        let make_entry = |key: &str,
                          sid: &str,
                          sname: &str,
                          raw: &str,
                          clean: &str,
                          date: &str,
                          cover: Option<&str>| ExternalDownloadRecord {
            download_key: key.to_string(),
            source_id: sid.to_string(),
            source_name: sname.to_string(),
            raw_title: raw.to_string(),
            clean_title: clean.to_string(),
            normalized_title: normalize_game_title(clean),
            file_size_text: "10 GB".to_string(),
            file_size_bytes: 10_000_000_000,
            uris: vec!["magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".to_string()],
            upload_date: Some(date.to_string()),
            steam_app_id: None,
            cover_url: cover.map(str::to_string),
            hero_url: None,
            summary: None,
            genres: vec!["Action".to_string()],
        };

        store
            .replace_external_downloads(
                "ext-fitgirl",
                &[
                    make_entry(
                        "k-repack-only",
                        "ext-fitgirl",
                        "FitGirl Repacks",
                        "Repack Only Saga [FitGirl Repack]",
                        "Repack Only Saga",
                        "2026-12-24",
                        None,
                    ),
                    make_entry(
                        "k-mixed-repack",
                        "ext-fitgirl",
                        "FitGirl Repacks",
                        "Hybrid Quest [FitGirl Repack]",
                        "Hybrid Quest",
                        "2026-12-23",
                        Some("https://cdn.example.org/hybrid.jpg"),
                    ),
                ],
            )
            .unwrap();

        store
            .replace_external_downloads(
                "ext-steamrip",
                &[make_entry(
                    "k-steamrip",
                    "ext-steamrip",
                    "SteamRIP",
                    "SteamRip Runner v1.2",
                    "SteamRip Runner",
                    "2026-12-22",
                    None,
                )],
            )
            .unwrap();

        store
            .replace_external_downloads(
                "ext-community",
                &[
                    make_entry(
                        "k-portable",
                        "ext-community",
                        "Community",
                        "Portable Blade [Portable]",
                        "Portable Blade",
                        "2026-12-21",
                        None,
                    ),
                    make_entry(
                        "k-ru",
                        "ext-community",
                        "Community",
                        "Ru Horizon [Распакованная версия]",
                        "Ru Horizon",
                        "2026-12-20",
                        None,
                    ),
                    make_entry(
                        "k-mixed-portable",
                        "ext-community",
                        "Community",
                        "Hybrid Quest [Pre-Installed]",
                        "Hybrid Quest",
                        "2026-12-19",
                        None,
                    ),
                ],
            )
            .unwrap();

        let (all_items, all_total) = store
            .search_store_groups_filtered(&StoreSearchFilter {
                sort: "title".to_string(),
                limit: 20,
                offset: 0,
                ..StoreSearchFilter::default()
            })
            .unwrap();
        assert_eq!(all_total, 5);
        assert_eq!(all_items.len(), 5);

        let by_norm: BTreeMap<String, bool> = all_items
            .iter()
            .map(|g| (g.normalized_title.clone(), g.has_instant_play))
            .collect();
        assert_eq!(by_norm.get("repack only saga"), Some(&false));
        assert_eq!(by_norm.get("hybrid quest"), Some(&true));
        assert_eq!(by_norm.get("steamrip runner"), Some(&true));
        assert_eq!(by_norm.get("portable blade"), Some(&true));
        assert_eq!(by_norm.get("ru horizon"), Some(&true));

        let (ip_page1, ip_total1) = store
            .search_store_groups_filtered(&StoreSearchFilter {
                sort: "title".to_string(),
                instant_play_only: true,
                limit: 2,
                offset: 0,
                ..StoreSearchFilter::default()
            })
            .unwrap();
        assert_eq!(ip_total1, 4);
        assert_eq!(ip_page1.len(), 2);
        assert!(ip_page1.iter().all(|g| g.has_instant_play));
        assert!(ip_page1.iter().all(|g| g.normalized_title != "repack only saga"));

        let (ip_page2, ip_total2) = store
            .search_store_groups_filtered(&StoreSearchFilter {
                sort: "title".to_string(),
                instant_play_only: true,
                limit: 2,
                offset: 2,
                ..StoreSearchFilter::default()
            })
            .unwrap();
        assert_eq!(ip_total2, 4);
        assert_eq!(ip_page2.len(), 2);
        assert!(ip_page2.iter().all(|g| g.has_instant_play));

        let (ip_empty_page, ip_total_oob) = store
            .search_store_groups_filtered(&StoreSearchFilter {
                sort: "title".to_string(),
                instant_play_only: true,
                limit: 2,
                offset: 10,
                ..StoreSearchFilter::default()
            })
            .unwrap();
        assert_eq!(ip_total_oob, 4);
        assert!(ip_empty_page.is_empty());

        let missing = store.list_external_titles_missing_cover(50).unwrap();
        let missing_norms: Vec<&str> = missing.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(missing_norms.len(), 4);
        assert!(!missing_norms.contains(&"hybrid quest"));
        assert!(missing_norms.contains(&"repack only saga"));
        assert!(missing_norms.contains(&"steamrip runner"));
        assert!(missing_norms.contains(&"portable blade"));
        assert!(missing_norms.contains(&"ru horizon"));

        store
            .upsert_cached_metadata(&CachedGameMetadata {
                normalized_title: "portable blade".to_string(),
                resolved_title: "Portable Blade".to_string(),
                cover_url: Some("https://cdn.example.org/portable.jpg".to_string()),
                fetched_at: now,
                ..CachedGameMetadata::default()
            })
            .unwrap();
        let missing_after = store.list_external_titles_missing_cover(50).unwrap();
        assert_eq!(missing_after.len(), 3);
        assert!(missing_after.iter().all(|(n, _)| n != "portable blade"));
    }
}
