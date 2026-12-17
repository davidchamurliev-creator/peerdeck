use chrono::{DateTime, Utc};
use opendepot_spec::{CatalogEntry, ManifestDocument, RevocationList, SourceDocument, TrustSummary};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::path::Path;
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

pub struct Store {
    conn: Mutex<Connection>,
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
        };
        store.init_schema()?;
        Ok(store)
    }

    pub fn open_in_memory() -> Result<Self, StoreError> {
        let conn = Connection::open_in_memory()?;
        let store = Self {
            conn: Mutex::new(conn),
        };
        store.init_schema()?;
        Ok(store)
    }

    fn lock_conn(&self) -> Result<std::sync::MutexGuard<'_, Connection>, StoreError> {
        self.conn.lock().map_err(|_| StoreError::LockPoisoned)
    }

    fn init_schema(&self) -> Result<(), StoreError> {
        let conn = self.lock_conn()?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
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
            );",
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
                    genres_json, license, cover_url, total_size_bytes,
                    manifest_path, manifest_sha256, trust_summary_json
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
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
                        genres_json, license, cover_url, total_size_bytes,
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
}

fn run_fts5_query(
    conn: &Connection,
    fts_query: &str,
    source_id: Option<&str>,
) -> Result<Vec<StoredCatalogEntry>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT e.source_id, e.game_id, e.version, e.platform, e.title, e.summary,
                e.genres_json, e.license, e.cover_url, e.total_size_bytes,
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
                genres_json, license, cover_url, total_size_bytes,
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
    let total_size_bytes: i64 = row.get(9)?;
    let manifest_path: String = row.get(10)?;
    let manifest_sha256: String = row.get(11)?;
    let trust_summary_json: String = row.get(12)?;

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
}
