use chrono::{DateTime, Utc};
use opendepot_spec::{SpecError, validate_safe_relative_path};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::env;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use tar::{Archive, Builder, EntryType, Header};
use thiserror::Error;
use walkdir::WalkDir;

pub const DEFAULT_MAX_BACKUPS: usize = 5;
pub const MAX_SNAPSHOT_UNCOMPRESSED_BYTES: u64 = 256 * 1024 * 1024;
pub const MAX_SNAPSHOT_FILES: usize = 10_000;
const MAX_DIFF_FILES: usize = 5_000;
const MAX_DIFF_TOTAL_BYTES: u64 = 256 * 1024 * 1024;
const MAX_DIFF_REPORTED_FILES: usize = 200;
const MAX_GAME_ID_LEN: usize = 128;
const MAX_ZSTD_WINDOW_LOG: u32 = 27;
const MAX_LOCALLOW_DEV_FOLDERS: usize = 150;

static BACKUP_SEQUENCE: AtomicU64 = AtomicU64::new(0);
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Error)]
pub enum SavesError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("spec error: {0}")]
    Spec(#[from] SpecError),
    #[error("directory traversal error: {0}")]
    WalkDir(#[from] walkdir::Error),
    #[error("file watcher error: {0}")]
    Notify(#[from] notify::Error),
    #[error("symlink rejected: {0}")]
    SymlinkRejected(String),
    #[error("unsafe archive path: {0}")]
    UnsafeArchivePath(String),
    #[error("unsupported archive entry type for path: {0}")]
    UnsupportedArchiveEntry(String),
    #[error("archive exceeds maximum uncompressed size limit of {limit_bytes} bytes")]
    ArchiveTooLarge { limit_bytes: u64 },
    #[error("archive exceeds maximum file count limit of {limit}")]
    TooManyArchiveEntries { limit: usize },
    #[error("snapshot blake3 hash mismatch: expected {expected}, got {actual}")]
    HashMismatch { expected: String, actual: String },
    #[error("invalid game id: {0}")]
    InvalidGameId(String),
    #[error("invalid directory: {0}")]
    InvalidDirectory(String),
    #[error("trophy not found: {0}")]
    TrophyNotFound(String),
    #[error("screenshot not found: {0}")]
    ScreenshotNotFound(String),
    #[error("unsupported image format: {0}")]
    UnsupportedImageFormat(String),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SaveSnapshotMeta {
    pub game_id: String,
    pub device_id: String,
    pub device_name: String,
    pub updated_at: DateTime<Utc>,
    pub blake3: String,
    pub file_count: usize,
    pub uncompressed_bytes: u64,
    pub compressed_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SaveSnapshotBundle {
    pub meta: SaveSnapshotMeta,
    pub archive_tar_zst: Vec<u8>,
}

#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SaveSyncDecision {
    UpToDate,
    PushLocal,
    PullRemote,
    Conflict {
        local: SaveSnapshotMeta,
        remote: SaveSnapshotMeta,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BackupEntry {
    pub backup_id: String,
    pub created_at: DateTime<Utc>,
    pub file_path: PathBuf,
    pub size_bytes: u64,
    pub blake3: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SaveDiffStatus {
    Added,
    Modified,
    Removed,
    Unchanged,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SaveDiffFile {
    pub rel_path: String,
    pub status: SaveDiffStatus,
    pub backup_size_bytes: u64,
    pub current_size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SaveBackupDiff {
    pub backup_files_count: usize,
    pub current_files_count: usize,
    pub backup_total_bytes: u64,
    pub current_total_bytes: u64,
    pub added_count: usize,
    pub modified_count: usize,
    pub removed_count: usize,
    pub unchanged_count: usize,
    pub files: Vec<SaveDiffFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct BackupSidecar {
    backup_id: String,
    created_at: DateTime<Utc>,
    size_bytes: u64,
    blake3: String,
    game_id: String,
    device_id: String,
    device_name: String,
}

fn is_windows_reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name);
    matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

pub(crate) fn is_safe_single_filename(name: &str) -> bool {
    if name.is_empty()
        || name.len() > 255
        || name == "."
        || name == ".."
        || name.starts_with(char::is_whitespace)
        || name.ends_with(char::is_whitespace)
        || name.ends_with('.')
        || is_windows_reserved_name(name)
        || name.chars().any(|c| {
            c.is_control()
                || matches!(
                    c,
                    '/' | '\\' | '\0' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
                )
        })
    {
        return false;
    }
    validate_safe_relative_path(name).is_ok()
}

pub(crate) fn validate_game_id(game_id: &str) -> Result<(), SavesError> {
    if game_id.len() > MAX_GAME_ID_LEN || !is_safe_single_filename(game_id) {
        return Err(SavesError::InvalidGameId(game_id.to_string()));
    }
    Ok(())
}

pub(crate) fn parent_dir_for_sibling(path: &Path) -> Result<PathBuf, SavesError> {
    if path.file_name().is_none() {
        return Err(SavesError::InvalidDirectory(path.display().to_string()));
    }
    let parent = path
        .parent()
        .ok_or_else(|| SavesError::InvalidDirectory(path.display().to_string()))?;
    if parent.as_os_str().is_empty() {
        Ok(PathBuf::from("."))
    } else {
        Ok(parent.to_path_buf())
    }
}

pub(crate) fn atomic_write_file(dest: &Path, data: &[u8]) -> Result<(), SavesError> {
    let parent = parent_dir_for_sibling(dest)?;
    fs::create_dir_all(&parent)?;
    let seq = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let tmp_path = parent.join(format!(".peerdeck-tmp-{pid}-{seq}"));

    let write_res = (|| -> std::io::Result<()> {
        let mut file = fs::File::create(&tmp_path)?;
        file.write_all(data)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(SavesError::Io(err));
    }

    if let Err(rename_err) = fs::rename(&tmp_path, dest) {
        if fs::symlink_metadata(dest).is_ok() {
            let backup_tmp = parent.join(format!(".peerdeck-prev-{pid}-{seq}"));
            if fs::rename(dest, &backup_tmp).is_ok() {
                match fs::rename(&tmp_path, dest) {
                    Ok(()) => {
                        let _ = fs::remove_file(&backup_tmp);
                        return Ok(());
                    }
                    Err(second_err) => {
                        let _ = fs::rename(&backup_tmp, dest);
                        let _ = fs::remove_file(&tmp_path);
                        return Err(SavesError::Io(second_err));
                    }
                }
            }
        }
        let _ = fs::remove_file(&tmp_path);
        return Err(SavesError::Io(rename_err));
    }

    Ok(())
}

fn has_windows_drive_prefix(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn normalize_relative_path(rel: &Path) -> Result<String, SavesError> {
    let mut parts = Vec::new();
    for comp in rel.components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg
                    .to_str()
                    .ok_or_else(|| SavesError::UnsafeArchivePath(rel.display().to_string()))?;
                if has_windows_drive_prefix(s) || s.contains(':') || s.chars().any(char::is_control)
                {
                    return Err(SavesError::UnsafeArchivePath(rel.display().to_string()));
                }
                parts.push(s);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(SavesError::UnsafeArchivePath(rel.display().to_string()));
            }
        }
    }
    let joined = parts.join("/");
    validate_safe_relative_path(&joined)?;
    Ok(joined)
}

fn inspect_existing_save_dir(dir: &Path) -> Result<Option<bool>, SavesError> {
    let root_meta = match fs::symlink_metadata(dir) {
        Ok(meta) => meta,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(SavesError::Io(err)),
    };
    if root_meta.file_type().is_symlink() {
        return Err(SavesError::SymlinkRejected(dir.display().to_string()));
    }
    if !root_meta.is_dir() {
        return Err(SavesError::InvalidDirectory(dir.display().to_string()));
    }

    let mut has_files = false;
    for entry in WalkDir::new(dir).follow_links(false) {
        let entry = entry?;
        if entry.path() == dir {
            continue;
        }
        if entry.path_is_symlink() {
            return Err(SavesError::SymlinkRejected(
                entry.path().display().to_string(),
            ));
        }
        if entry.file_type().is_file() {
            has_files = true;
        }
    }
    Ok(Some(has_files))
}

pub fn create_save_snapshot(
    game_id: &str,
    save_dir: &Path,
    device_id: &str,
    device_name: &str,
) -> Result<SaveSnapshotBundle, SavesError> {
    validate_game_id(game_id)?;
    let root_meta = fs::symlink_metadata(save_dir)
        .map_err(|_| SavesError::InvalidDirectory(save_dir.display().to_string()))?;
    if root_meta.file_type().is_symlink() {
        return Err(SavesError::SymlinkRejected(save_dir.display().to_string()));
    }
    if !root_meta.is_dir() {
        return Err(SavesError::InvalidDirectory(save_dir.display().to_string()));
    }

    let mut files: Vec<(String, PathBuf, u64)> = Vec::new();
    let mut planned_bytes: u64 = 0;
    for entry in WalkDir::new(save_dir).follow_links(false) {
        let entry = entry?;
        if entry.path() == save_dir {
            continue;
        }
        if entry.path_is_symlink() {
            return Err(SavesError::SymlinkRejected(
                entry.path().display().to_string(),
            ));
        }
        if entry.file_type().is_file() {
            if files.len() >= MAX_SNAPSHOT_FILES {
                return Err(SavesError::TooManyArchiveEntries {
                    limit: MAX_SNAPSHOT_FILES,
                });
            }
            let file_len = entry.metadata()?.len();
            planned_bytes = planned_bytes.saturating_add(file_len);
            if planned_bytes > MAX_SNAPSHOT_UNCOMPRESSED_BYTES {
                return Err(SavesError::ArchiveTooLarge {
                    limit_bytes: MAX_SNAPSHOT_UNCOMPRESSED_BYTES,
                });
            }
            let rel = entry
                .path()
                .strip_prefix(save_dir)
                .map_err(|_| SavesError::UnsafeArchivePath(entry.path().display().to_string()))?;
            let normalized = normalize_relative_path(rel)?;
            files.push((normalized, entry.path().to_path_buf(), file_len));
        }
    }

    files.sort_by(|a, b| a.0.cmp(&b.0));

    let mut builder = Builder::new(Vec::new());
    let mut uncompressed_bytes: u64 = 0;

    for (rel_path, full_path, _) in &files {
        let data = fs::read(full_path)?;
        uncompressed_bytes = uncompressed_bytes.saturating_add(data.len() as u64);
        if uncompressed_bytes > MAX_SNAPSHOT_UNCOMPRESSED_BYTES {
            return Err(SavesError::ArchiveTooLarge {
                limit_bytes: MAX_SNAPSHOT_UNCOMPRESSED_BYTES,
            });
        }

        let mut header = Header::new_gnu();
        header.set_entry_type(EntryType::Regular);
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_mtime(0);
        header.set_uid(0);
        header.set_gid(0);
        header.set_cksum();

        builder.append_data(&mut header, rel_path, data.as_slice())?;
    }

    let tar_bytes = builder.into_inner()?;
    let blake3_hash = blake3::hash(&tar_bytes).to_hex().to_string();
    let archive_tar_zst = zstd::stream::encode_all(tar_bytes.as_slice(), 3)?;
    let compressed_bytes = archive_tar_zst.len() as u64;

    let meta = SaveSnapshotMeta {
        game_id: game_id.to_string(),
        device_id: device_id.to_string(),
        device_name: device_name.to_string(),
        updated_at: Utc::now(),
        blake3: blake3_hash,
        file_count: files.len(),
        uncompressed_bytes,
        compressed_bytes,
    };

    Ok(SaveSnapshotBundle {
        meta,
        archive_tar_zst,
    })
}

pub fn store_rolling_backup(
    backup_root: &Path,
    game_id: &str,
    bundle: &SaveSnapshotBundle,
    max_backups: usize,
) -> Result<BackupEntry, SavesError> {
    validate_game_id(game_id)?;
    let game_backup_dir = backup_root.join(game_id);
    fs::create_dir_all(&game_backup_dir)?;

    let created_at = Utc::now();
    let seq = BACKUP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let sanitized_prefix: String = bundle
        .meta
        .blake3
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .take(8)
        .collect();
    let hash_prefix = if sanitized_prefix.is_empty() {
        "00000000".to_string()
    } else {
        sanitized_prefix
    };
    let backup_id = format!(
        "{}-{:016}-{}",
        created_at.format("%Y%m%dT%H%M%S%.9fZ"),
        seq,
        hash_prefix
    );

    let archive_path = game_backup_dir.join(format!("{backup_id}.tar.zst"));
    let sidecar_path = game_backup_dir.join(format!("{backup_id}.meta.json"));

    atomic_write_file(&archive_path, &bundle.archive_tar_zst)?;

    let size_bytes = bundle.archive_tar_zst.len() as u64;
    let sidecar = BackupSidecar {
        backup_id: backup_id.clone(),
        created_at,
        size_bytes,
        blake3: bundle.meta.blake3.clone(),
        game_id: game_id.to_string(),
        device_id: bundle.meta.device_id.clone(),
        device_name: bundle.meta.device_name.clone(),
    };
    atomic_write_file(&sidecar_path, &serde_json::to_vec_pretty(&sidecar)?)?;

    let keep_limit = max_backups.max(1);
    let mut all_backups = list_backups(backup_root, game_id)?;
    all_backups.sort_by(|a, b| {
        a.created_at
            .cmp(&b.created_at)
            .then_with(|| a.backup_id.cmp(&b.backup_id))
    });

    if all_backups.len() > keep_limit {
        let to_prune = all_backups.len() - keep_limit;
        for old in all_backups.into_iter().take(to_prune) {
            if !is_safe_single_filename(&old.backup_id) {
                continue;
            }
            let old_archive = game_backup_dir.join(format!("{}.tar.zst", old.backup_id));
            if let Ok(meta) = fs::symlink_metadata(&old_archive)
                && !meta.file_type().is_symlink()
                && meta.is_file()
            {
                let _ = fs::remove_file(&old_archive);
            }
            let old_sidecar = game_backup_dir.join(format!("{}.meta.json", old.backup_id));
            if let Ok(meta) = fs::symlink_metadata(&old_sidecar)
                && !meta.file_type().is_symlink()
                && meta.is_file()
            {
                let _ = fs::remove_file(&old_sidecar);
            }
        }
    }

    Ok(BackupEntry {
        backup_id,
        created_at,
        file_path: archive_path,
        size_bytes,
        blake3: bundle.meta.blake3.clone(),
    })
}

pub fn list_backups(backup_root: &Path, game_id: &str) -> Result<Vec<BackupEntry>, SavesError> {
    validate_game_id(game_id)?;
    let game_backup_dir = backup_root.join(game_id);
    if !game_backup_dir.exists() {
        return Ok(Vec::new());
    }

    let mut entries = Vec::new();
    for dir_entry in fs::read_dir(&game_backup_dir)? {
        let dir_entry = dir_entry?;
        let path = dir_entry.path();
        let file_type = dir_entry.file_type()?;
        if file_type.is_symlink() || !file_type.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(expected_id) = name.strip_suffix(".meta.json") else {
            continue;
        };
        if !is_safe_single_filename(expected_id) {
            continue;
        }
        let raw = fs::read(&path)?;
        let sidecar: BackupSidecar = serde_json::from_slice(&raw)?;
        if sidecar.backup_id != expected_id || !is_safe_single_filename(&sidecar.backup_id) {
            continue;
        }
        let archive_path = game_backup_dir.join(format!("{}.tar.zst", sidecar.backup_id));
        let Ok(archive_meta) = fs::symlink_metadata(&archive_path) else {
            continue;
        };
        if archive_meta.file_type().is_symlink() || !archive_meta.is_file() {
            continue;
        }
        entries.push(BackupEntry {
            backup_id: sidecar.backup_id,
            created_at: sidecar.created_at,
            file_path: archive_path,
            size_bytes: sidecar.size_bytes,
            blake3: sidecar.blake3,
        });
    }

    entries.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| b.backup_id.cmp(&a.backup_id))
    });
    Ok(entries)
}

fn validate_tar_file_path(raw_path: &str) -> Result<(PathBuf, String), SavesError> {
    validate_safe_relative_path(raw_path)
        .map_err(|_| SavesError::UnsafeArchivePath(raw_path.to_string()))?;
    let mut normalized = PathBuf::new();
    let mut parts = Vec::new();
    for comp in Path::new(raw_path).components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg
                    .to_str()
                    .ok_or_else(|| SavesError::UnsafeArchivePath(raw_path.to_string()))?;
                if has_windows_drive_prefix(s) || s.contains(':') || s.chars().any(char::is_control)
                {
                    return Err(SavesError::UnsafeArchivePath(raw_path.to_string()));
                }
                parts.push(s);
                normalized.push(s);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(SavesError::UnsafeArchivePath(raw_path.to_string()));
            }
        }
    }
    if parts.is_empty() {
        return Err(SavesError::UnsafeArchivePath(raw_path.to_string()));
    }
    Ok((normalized, parts.join("/")))
}

fn validate_tar_dir_path(raw_path: &str) -> Result<(), SavesError> {
    validate_safe_relative_path(raw_path)
        .map_err(|_| SavesError::UnsafeArchivePath(raw_path.to_string()))?;
    for comp in Path::new(raw_path).components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg
                    .to_str()
                    .ok_or_else(|| SavesError::UnsafeArchivePath(raw_path.to_string()))?;
                if has_windows_drive_prefix(s) || s.contains(':') || s.chars().any(char::is_control)
                {
                    return Err(SavesError::UnsafeArchivePath(raw_path.to_string()));
                }
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(SavesError::UnsafeArchivePath(raw_path.to_string()));
            }
        }
    }
    Ok(())
}

fn decode_zstd_bounded(compressed: &[u8], max_bytes: u64) -> Result<Vec<u8>, SavesError> {
    let mut decoder = zstd::stream::read::Decoder::new(compressed)?;
    decoder.window_log_max(MAX_ZSTD_WINDOW_LOG)?;
    let mut bounded = decoder.take(max_bytes.saturating_add(1));
    let mut out = Vec::new();
    bounded.read_to_end(&mut out)?;
    if (out.len() as u64) > max_bytes {
        return Err(SavesError::ArchiveTooLarge {
            limit_bytes: max_bytes,
        });
    }
    Ok(out)
}

fn swap_staged_directory(staging_dir: &Path, target_dir: &Path) -> Result<(), SavesError> {
    let parent = parent_dir_for_sibling(target_dir)?;
    let target_exists = match fs::symlink_metadata(target_dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(SavesError::SymlinkRejected(
                    target_dir.display().to_string(),
                ));
            }
            if !meta.is_dir() {
                return Err(SavesError::InvalidDirectory(
                    target_dir.display().to_string(),
                ));
            }
            true
        }
        Err(err) if err.kind() == ErrorKind::NotFound => false,
        Err(err) => return Err(SavesError::Io(err)),
    };

    if !target_exists {
        fs::rename(staging_dir, target_dir)?;
        return Ok(());
    }

    let seq = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let old_dir = parent.join(format!(".peerdeck-old-{pid}-{seq}"));
    fs::rename(target_dir, &old_dir)?;

    if let Err(err) = fs::rename(staging_dir, target_dir) {
        let _ = fs::rename(&old_dir, target_dir);
        return Err(SavesError::Io(err));
    }

    if let Err(err) = fs::remove_dir_all(&old_dir) {
        tracing::warn!(
            error = %err,
            path = %old_dir.display(),
            "failed to remove previous save directory after restore"
        );
    }

    Ok(())
}

fn restore_save_snapshot_with_limits(
    bundle: &SaveSnapshotBundle,
    target_save_dir: &Path,
    backup_root: &Path,
    device_id: &str,
    device_name: &str,
    max_uncompressed_bytes: u64,
    max_files: usize,
) -> Result<usize, SavesError> {
    validate_game_id(&bundle.meta.game_id)?;
    let target_parent = parent_dir_for_sibling(target_save_dir)?;
    let existing_state = inspect_existing_save_dir(target_save_dir)?;

    let tar_bytes = decode_zstd_bounded(bundle.archive_tar_zst.as_slice(), max_uncompressed_bytes)?;
    let actual_hash = blake3::hash(&tar_bytes).to_hex().to_string();
    if actual_hash != bundle.meta.blake3 {
        return Err(SavesError::HashMismatch {
            expected: bundle.meta.blake3.clone(),
            actual: actual_hash,
        });
    }

    let mut archive = Archive::new(tar_bytes.as_slice());
    let mut validated_files: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    let mut seen_files: HashSet<String> = HashSet::new();
    let mut dir_prefixes: HashSet<String> = HashSet::new();
    let mut total_extracted_bytes: u64 = 0;

    for entry_res in archive.entries()? {
        let entry = entry_res?;
        let raw_bytes = entry.path_bytes();
        let raw_path = std::str::from_utf8(raw_bytes.as_ref())
            .map_err(|_| SavesError::UnsafeArchivePath("<non-utf8>".to_string()))?
            .to_string();

        if entry.link_name_bytes().is_some() {
            return Err(SavesError::SymlinkRejected(raw_path));
        }

        let entry_type = entry.header().entry_type();
        if entry_type.is_symlink() || entry_type.is_hard_link() {
            return Err(SavesError::SymlinkRejected(raw_path));
        }

        match entry_type {
            EntryType::Directory => {
                validate_tar_dir_path(&raw_path)?;
                continue;
            }
            EntryType::Regular => {
                if validated_files.len() >= max_files {
                    return Err(SavesError::TooManyArchiveEntries { limit: max_files });
                }
                let (rel_path, canonical_key) = validate_tar_file_path(&raw_path)?;
                if dir_prefixes.contains(&canonical_key) || !seen_files.insert(canonical_key.clone())
                {
                    return Err(SavesError::UnsafeArchivePath(raw_path));
                }
                let mut prefix = String::new();
                let mut segments = canonical_key.split('/').peekable();
                while let Some(seg) = segments.next() {
                    if segments.peek().is_none() {
                        break;
                    }
                    if !prefix.is_empty() {
                        prefix.push('/');
                    }
                    prefix.push_str(seg);
                    if seen_files.contains(&prefix) {
                        return Err(SavesError::UnsafeArchivePath(raw_path));
                    }
                    dir_prefixes.insert(prefix.clone());
                }

                let remaining = max_uncompressed_bytes.saturating_sub(total_extracted_bytes);
                let declared_size = entry.header().size()?;
                if declared_size > remaining {
                    return Err(SavesError::ArchiveTooLarge {
                        limit_bytes: max_uncompressed_bytes,
                    });
                }

                let mut contents = Vec::new();
                let mut bounded_entry = entry.take(remaining.saturating_add(1));
                bounded_entry.read_to_end(&mut contents)?;
                total_extracted_bytes = total_extracted_bytes.saturating_add(contents.len() as u64);
                if total_extracted_bytes > max_uncompressed_bytes {
                    return Err(SavesError::ArchiveTooLarge {
                        limit_bytes: max_uncompressed_bytes,
                    });
                }
                validated_files.push((rel_path, contents));
            }
            _ => {
                return Err(SavesError::UnsupportedArchiveEntry(raw_path));
            }
        }
    }

    if existing_state == Some(true) {
        let existing = create_save_snapshot(
            &bundle.meta.game_id,
            target_save_dir,
            device_id,
            device_name,
        )?;
        store_rolling_backup(
            backup_root,
            &bundle.meta.game_id,
            &existing,
            DEFAULT_MAX_BACKUPS,
        )?;
    }

    fs::create_dir_all(&target_parent)?;
    let seq = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let staging_dir = target_parent.join(format!(".peerdeck-stage-{pid}-{seq}"));
    fs::create_dir_all(&staging_dir)?;

    let stage_result = (|| -> Result<(), SavesError> {
        for (rel_path, contents) in &validated_files {
            let dest = staging_dir.join(rel_path);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&dest, contents)?;
        }
        swap_staged_directory(&staging_dir, target_save_dir)
    })();

    if let Err(err) = stage_result {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(err);
    }

    Ok(validated_files.len())
}

pub fn restore_save_snapshot(
    bundle: &SaveSnapshotBundle,
    target_save_dir: &Path,
    backup_root: &Path,
    device_id: &str,
    device_name: &str,
) -> Result<usize, SavesError> {
    restore_save_snapshot_with_limits(
        bundle,
        target_save_dir,
        backup_root,
        device_id,
        device_name,
        MAX_SNAPSHOT_UNCOMPRESSED_BYTES,
        MAX_SNAPSHOT_FILES,
    )
}

fn diff_status_rank(status: SaveDiffStatus) -> u8 {
    match status {
        SaveDiffStatus::Modified => 0,
        SaveDiffStatus::Added => 1,
        SaveDiffStatus::Removed => 2,
        SaveDiffStatus::Unchanged => 3,
    }
}

fn should_descend_current_save_entry(entry: &walkdir::DirEntry, root: &Path) -> bool {
    if entry.path() == root {
        return true;
    }
    if entry.path_is_symlink() {
        return false;
    }
    if entry.file_type().is_dir()
        && let Some(name) = entry.file_name().to_str()
        && name.starts_with(".peerdeck")
    {
        return false;
    }
    true
}

type IndexedSaveFiles = BTreeMap<String, (u64, [u8; 32])>;

fn index_backup_archive(
    bundle: &SaveSnapshotBundle,
    max_total_bytes: u64,
    max_files: usize,
) -> Result<(IndexedSaveFiles, u64), SavesError> {
    validate_game_id(&bundle.meta.game_id)?;
    let tar_bytes = decode_zstd_bounded(bundle.archive_tar_zst.as_slice(), max_total_bytes)?;
    let actual_hash = blake3::hash(&tar_bytes).to_hex().to_string();
    if actual_hash != bundle.meta.blake3 {
        return Err(SavesError::HashMismatch {
            expected: bundle.meta.blake3.clone(),
            actual: actual_hash,
        });
    }

    let mut archive = Archive::new(tar_bytes.as_slice());
    let mut files: IndexedSaveFiles = BTreeMap::new();
    let mut dir_prefixes: HashSet<String> = HashSet::new();
    let mut total_bytes: u64 = 0;
    let mut buf = [0u8; 16 * 1024];

    for entry_res in archive.entries()? {
        let entry = entry_res?;
        let raw_bytes = entry.path_bytes();
        let raw_path = std::str::from_utf8(raw_bytes.as_ref())
            .map_err(|_| SavesError::UnsafeArchivePath("<non-utf8>".to_string()))?
            .to_string();

        if entry.link_name_bytes().is_some() {
            return Err(SavesError::SymlinkRejected(raw_path));
        }

        let entry_type = entry.header().entry_type();
        if entry_type.is_symlink() || entry_type.is_hard_link() {
            return Err(SavesError::SymlinkRejected(raw_path));
        }

        match entry_type {
            EntryType::Directory => {
                validate_tar_dir_path(&raw_path)?;
                continue;
            }
            EntryType::Regular => {
                if files.len() >= max_files {
                    return Err(SavesError::TooManyArchiveEntries { limit: max_files });
                }
                let (_, canonical_key) = validate_tar_file_path(&raw_path)?;
                if dir_prefixes.contains(&canonical_key) || files.contains_key(&canonical_key) {
                    return Err(SavesError::UnsafeArchivePath(raw_path));
                }
                let mut prefix = String::new();
                let mut segments = canonical_key.split('/').peekable();
                while let Some(seg) = segments.next() {
                    if segments.peek().is_none() {
                        break;
                    }
                    if !prefix.is_empty() {
                        prefix.push('/');
                    }
                    prefix.push_str(seg);
                    if files.contains_key(&prefix) {
                        return Err(SavesError::UnsafeArchivePath(raw_path));
                    }
                    dir_prefixes.insert(prefix.clone());
                }

                let remaining = max_total_bytes.saturating_sub(total_bytes);
                let declared_size = entry.header().size()?;
                if declared_size > remaining {
                    return Err(SavesError::ArchiveTooLarge {
                        limit_bytes: max_total_bytes,
                    });
                }

                let mut hasher = blake3::Hasher::new();
                let mut entry_bytes: u64 = 0;
                let mut bounded_entry = entry.take(remaining.saturating_add(1));
                loop {
                    let read_len = bounded_entry.read(&mut buf)?;
                    if read_len == 0 {
                        break;
                    }
                    entry_bytes = entry_bytes.saturating_add(read_len as u64);
                    total_bytes = total_bytes.saturating_add(read_len as u64);
                    if total_bytes > max_total_bytes {
                        return Err(SavesError::ArchiveTooLarge {
                            limit_bytes: max_total_bytes,
                        });
                    }
                    hasher.update(&buf[..read_len]);
                }
                files.insert(canonical_key, (entry_bytes, *hasher.finalize().as_bytes()));
            }
            _ => {
                return Err(SavesError::UnsupportedArchiveEntry(raw_path));
            }
        }
    }

    Ok((files, total_bytes))
}

fn index_current_save_dir(
    current_save_dir: &Path,
    max_total_bytes: u64,
    max_files: usize,
) -> Result<(IndexedSaveFiles, u64), SavesError> {
    let mut files: IndexedSaveFiles = BTreeMap::new();
    let mut total_bytes: u64 = 0;

    let root_meta = match fs::symlink_metadata(current_save_dir) {
        Ok(meta) => meta,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok((files, total_bytes)),
        Err(err) => return Err(SavesError::Io(err)),
    };
    if root_meta.file_type().is_symlink() || !root_meta.is_dir() {
        return Ok((files, total_bytes));
    }

    let mut buf = [0u8; 16 * 1024];
    for entry_res in WalkDir::new(current_save_dir)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| should_descend_current_save_entry(entry, current_save_dir))
    {
        let entry = entry_res?;
        if entry.path() == current_save_dir || entry.path_is_symlink() || !entry.file_type().is_file()
        {
            continue;
        }
        let Ok(file_meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if file_meta.file_type().is_symlink() || !file_meta.is_file() {
            continue;
        }
        if files.len() >= max_files {
            return Err(SavesError::TooManyArchiveEntries { limit: max_files });
        }

        let rel = entry
            .path()
            .strip_prefix(current_save_dir)
            .map_err(|_| SavesError::UnsafeArchivePath(entry.path().display().to_string()))?;
        let normalized = normalize_relative_path(rel)?;

        let remaining = max_total_bytes.saturating_sub(total_bytes);
        if file_meta.len() > remaining {
            return Err(SavesError::ArchiveTooLarge {
                limit_bytes: max_total_bytes,
            });
        }

        let file = fs::File::open(entry.path())?;
        let mut bounded = file.take(remaining.saturating_add(1));
        let mut hasher = blake3::Hasher::new();
        let mut entry_bytes: u64 = 0;
        loop {
            let read_len = bounded.read(&mut buf)?;
            if read_len == 0 {
                break;
            }
            entry_bytes = entry_bytes.saturating_add(read_len as u64);
            total_bytes = total_bytes.saturating_add(read_len as u64);
            if total_bytes > max_total_bytes {
                return Err(SavesError::ArchiveTooLarge {
                    limit_bytes: max_total_bytes,
                });
            }
            hasher.update(&buf[..read_len]);
        }

        files.insert(normalized, (entry_bytes, *hasher.finalize().as_bytes()));
    }

    Ok((files, total_bytes))
}

pub fn diff_save_bundle_against_dir(
    bundle: &SaveSnapshotBundle,
    current_save_dir: &Path,
) -> Result<SaveBackupDiff, SavesError> {
    let (backup_map, backup_total_bytes) =
        index_backup_archive(bundle, MAX_DIFF_TOTAL_BYTES, MAX_DIFF_FILES)?;
    let (current_map, current_total_bytes) =
        index_current_save_dir(current_save_dir, MAX_DIFF_TOTAL_BYTES, MAX_DIFF_FILES)?;

    let mut all_paths: BTreeSet<&str> = BTreeSet::new();
    for key in backup_map.keys() {
        all_paths.insert(key.as_str());
    }
    for key in current_map.keys() {
        all_paths.insert(key.as_str());
    }

    let mut added_count: usize = 0;
    let mut modified_count: usize = 0;
    let mut removed_count: usize = 0;
    let mut unchanged_count: usize = 0;
    let mut files: Vec<SaveDiffFile> = Vec::new();

    for rel_path in all_paths {
        match (backup_map.get(rel_path), current_map.get(rel_path)) {
            (Some(&(b_size, _)), None) => {
                added_count += 1;
                files.push(SaveDiffFile {
                    rel_path: rel_path.to_string(),
                    status: SaveDiffStatus::Added,
                    backup_size_bytes: b_size,
                    current_size_bytes: 0,
                });
            }
            (None, Some(&(c_size, _))) => {
                removed_count += 1;
                files.push(SaveDiffFile {
                    rel_path: rel_path.to_string(),
                    status: SaveDiffStatus::Removed,
                    backup_size_bytes: 0,
                    current_size_bytes: c_size,
                });
            }
            (Some(&(b_size, b_hash)), Some(&(c_size, c_hash))) => {
                if b_hash == c_hash {
                    unchanged_count += 1;
                } else {
                    modified_count += 1;
                    files.push(SaveDiffFile {
                        rel_path: rel_path.to_string(),
                        status: SaveDiffStatus::Modified,
                        backup_size_bytes: b_size,
                        current_size_bytes: c_size,
                    });
                }
            }
            (None, None) => {}
        }
    }

    files.sort_by(|a, b| {
        diff_status_rank(a.status)
            .cmp(&diff_status_rank(b.status))
            .then_with(|| a.rel_path.cmp(&b.rel_path))
    });
    files.truncate(MAX_DIFF_REPORTED_FILES);

    Ok(SaveBackupDiff {
        backup_files_count: backup_map.len(),
        current_files_count: current_map.len(),
        backup_total_bytes,
        current_total_bytes,
        added_count,
        modified_count,
        removed_count,
        unchanged_count,
        files,
    })
}

pub fn compare_snapshots(
    local: Option<&SaveSnapshotMeta>,
    remote: Option<&SaveSnapshotMeta>,
    last_synced_hash: Option<&str>,
) -> SaveSyncDecision {
    let base_hash = last_synced_hash.filter(|h| !h.is_empty());
    match (local, remote) {
        (None, None) => SaveSyncDecision::UpToDate,
        (Some(_), None) => SaveSyncDecision::PushLocal,
        (None, Some(_)) => SaveSyncDecision::PullRemote,
        (Some(l), Some(r)) => {
            if l.blake3 == r.blake3 {
                return SaveSyncDecision::UpToDate;
            }
            match base_hash {
                Some(base) if l.blake3 == base => SaveSyncDecision::PullRemote,
                Some(base) if r.blake3 == base => SaveSyncDecision::PushLocal,
                _ => SaveSyncDecision::Conflict {
                    local: l.clone(),
                    remote: r.clone(),
                },
            }
        }
    }
}

fn sanitize_title_folder(title: &str) -> String {
    title
        .chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
        })
        .collect::<String>()
        .trim()
        .trim_end_matches('.')
        .trim()
        .to_string()
}

fn compact_sanitized_title(title: &str) -> String {
    title
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

fn candidate_names(game_id: &str, title: &str) -> Vec<String> {
    let mut names = Vec::new();
    let trimmed_title = title.trim();
    if is_safe_single_filename(trimmed_title) {
        names.push(trimmed_title.to_string());
    }
    let sanitized = sanitize_title_folder(title);
    if is_safe_single_filename(&sanitized) && !names.iter().any(|n| n == &sanitized) {
        names.push(sanitized);
    }
    let compact = compact_sanitized_title(title);
    if is_safe_single_filename(&compact) && !names.iter().any(|n| n == &compact) {
        names.push(compact);
    }
    if validate_game_id(game_id).is_ok() && !names.iter().any(|n| n == game_id) {
        names.push(game_id.to_string());
    }
    names
}

#[derive(Debug, Clone, Default)]
pub struct SaveSearchRoots {
    pub home: Option<PathBuf>,
    pub appdata: Option<PathBuf>,
    pub local_appdata: Option<PathBuf>,
    pub public_dir: Option<PathBuf>,
    pub xdg_data_home: Option<PathBuf>,
    pub xdg_config_home: Option<PathBuf>,
}

fn push_emulator_app_candidates(candidates: &mut Vec<PathBuf>, base: PathBuf, app_str: &str) {
    let app_dir = base.join(app_str);
    candidates.push(app_dir.join("remote"));
    candidates.push(app_dir);
}

fn push_unique_path(paths: &mut Vec<PathBuf>, candidate: PathBuf) {
    if !paths.iter().any(|p| p == &candidate) {
        paths.push(candidate);
    }
}

pub fn auto_detect_save_folder_in(
    game_id: &str,
    title: &str,
    current_os: &str,
    steam_app_id: Option<u64>,
    roots: &SaveSearchRoots,
) -> Option<PathBuf> {
    let names = candidate_names(game_id, title);
    let valid_app_id = steam_app_id.filter(|id| *id > 0);
    if names.is_empty() && valid_app_id.is_none() {
        return None;
    }

    let os = current_os.to_ascii_lowercase();
    let mut candidates: Vec<PathBuf> = Vec::new();

    if let Some(app_id) = valid_app_id {
        let app_str = app_id.to_string();
        match os.as_str() {
            "windows" => {
                let mut roaming_dirs = Vec::new();
                if let Some(appdata) = &roots.appdata {
                    push_unique_path(&mut roaming_dirs, appdata.clone());
                }
                if let Some(home) = &roots.home {
                    push_unique_path(&mut roaming_dirs, home.join("AppData").join("Roaming"));
                }
                for roaming in &roaming_dirs {
                    push_emulator_app_candidates(
                        &mut candidates,
                        roaming.join("Goldberg SteamEmu Saves"),
                        &app_str,
                    );
                    push_emulator_app_candidates(
                        &mut candidates,
                        roaming.join("GSE Saves"),
                        &app_str,
                    );
                    push_emulator_app_candidates(
                        &mut candidates,
                        roaming.join("Steam").join("CODEX"),
                        &app_str,
                    );
                    push_emulator_app_candidates(
                        &mut candidates,
                        roaming.join("Steam").join("RUNE"),
                        &app_str,
                    );
                }
                if let Some(public_dir) = &roots.public_dir {
                    let public_steam = public_dir.join("Documents").join("Steam");
                    push_emulator_app_candidates(
                        &mut candidates,
                        public_steam.join("CODEX"),
                        &app_str,
                    );
                    push_emulator_app_candidates(
                        &mut candidates,
                        public_steam.join("RUNE"),
                        &app_str,
                    );
                }
                if let Some(home) = &roots.home {
                    let user_steam = home.join("Documents").join("Steam");
                    push_emulator_app_candidates(
                        &mut candidates,
                        user_steam.join("RUNE"),
                        &app_str,
                    );
                    push_emulator_app_candidates(
                        &mut candidates,
                        user_steam.join("CODEX"),
                        &app_str,
                    );
                }
            }
            "macos" | "darwin" => {
                if let Some(home) = &roots.home {
                    let app_support = home.join("Library").join("Application Support");
                    push_emulator_app_candidates(
                        &mut candidates,
                        app_support.join("Goldberg SteamEmu Saves"),
                        &app_str,
                    );
                    push_emulator_app_candidates(
                        &mut candidates,
                        app_support.join("GSE Saves"),
                        &app_str,
                    );
                    let local_share = home.join(".local").join("share");
                    push_emulator_app_candidates(
                        &mut candidates,
                        local_share.join("Goldberg SteamEmu Saves"),
                        &app_str,
                    );
                    push_emulator_app_candidates(
                        &mut candidates,
                        local_share.join("GSE Saves"),
                        &app_str,
                    );
                }
            }
            "linux" => {
                if let Some(xdg_data) = &roots.xdg_data_home {
                    push_emulator_app_candidates(
                        &mut candidates,
                        xdg_data.join("Goldberg SteamEmu Saves"),
                        &app_str,
                    );
                    push_emulator_app_candidates(
                        &mut candidates,
                        xdg_data.join("GSE Saves"),
                        &app_str,
                    );
                }
                if let Some(home) = &roots.home {
                    let local_share = home.join(".local").join("share");
                    push_emulator_app_candidates(
                        &mut candidates,
                        local_share.join("Goldberg SteamEmu Saves"),
                        &app_str,
                    );
                    push_emulator_app_candidates(
                        &mut candidates,
                        local_share.join("GSE Saves"),
                        &app_str,
                    );
                }
            }
            _ => {}
        }
    }

    if !names.is_empty() {
        match os.as_str() {
            "windows" => {
                let mut local_dirs = Vec::new();
                if let Some(local_appdata) = &roots.local_appdata {
                    push_unique_path(&mut local_dirs, local_appdata.clone());
                }
                if let Some(home) = &roots.home {
                    push_unique_path(&mut local_dirs, home.join("AppData").join("Local"));
                }

                for local_appdata in &local_dirs {
                    for name in &names {
                        candidates.push(local_appdata.join(name).join("Saved").join("SaveGames"));
                    }
                }

                let mut local_low_dirs = Vec::new();
                if let Some(home) = &roots.home {
                    push_unique_path(&mut local_low_dirs, home.join("AppData").join("LocalLow"));
                }
                if let Some(local_appdata) = &roots.local_appdata
                    && let Some(appdata_parent) = local_appdata.parent()
                {
                    push_unique_path(&mut local_low_dirs, appdata_parent.join("LocalLow"));
                }

                for local_low in &local_low_dirs {
                    for name in &names {
                        candidates.push(local_low.join(name));
                    }
                    if let Ok(read_dir) = fs::read_dir(local_low) {
                        let mut publishers: Vec<PathBuf> = read_dir
                            .filter_map(|e| e.ok())
                            .filter(|de| {
                                de.file_type()
                                    .map(|ft| ft.is_dir() && !ft.is_symlink())
                                    .unwrap_or(false)
                            })
                            .take(MAX_LOCALLOW_DEV_FOLDERS)
                            .map(|de| de.path())
                            .collect();
                        publishers.sort();
                        for pub_dir in publishers {
                            for name in &names {
                                candidates.push(pub_dir.join(name));
                            }
                        }
                    }
                }

                if let Some(home) = &roots.home {
                    let docs = home.join("Documents");
                    for name in &names {
                        candidates.push(docs.join("My Games").join(name));
                        candidates.push(docs.join(name));
                    }
                    let saved_games = home.join("Saved Games");
                    for name in &names {
                        candidates.push(saved_games.join(name));
                    }
                }

                let mut roaming_dirs = Vec::new();
                if let Some(appdata) = &roots.appdata {
                    push_unique_path(&mut roaming_dirs, appdata.clone());
                }
                if let Some(home) = &roots.home {
                    push_unique_path(&mut roaming_dirs, home.join("AppData").join("Roaming"));
                }
                for roaming in &roaming_dirs {
                    for name in &names {
                        candidates.push(roaming.join(name));
                    }
                }

                for local_appdata in &local_dirs {
                    for name in &names {
                        candidates.push(local_appdata.join(name));
                    }
                }
            }
            "macos" | "darwin" => {
                if let Some(home) = &roots.home {
                    let app_support = home.join("Library").join("Application Support");
                    for name in &names {
                        candidates.push(app_support.join(name).join("Saved").join("SaveGames"));
                    }
                    for name in &names {
                        candidates.push(app_support.join(name));
                    }
                    let docs = home.join("Documents");
                    for name in &names {
                        candidates.push(docs.join(name));
                    }
                    let local_share = home.join(".local").join("share");
                    for name in &names {
                        candidates.push(local_share.join(name));
                    }
                }
            }
            "linux" => {
                if let Some(xdg_data) = &roots.xdg_data_home {
                    for name in &names {
                        candidates.push(xdg_data.join(name));
                    }
                }
                if let Some(xdg_config) = &roots.xdg_config_home {
                    for name in &names {
                        candidates.push(xdg_config.join(name));
                    }
                }
                if let Some(home) = &roots.home {
                    let local_share = home.join(".local").join("share");
                    for name in &names {
                        candidates.push(local_share.join(name));
                    }
                    let config = home.join(".config");
                    for name in &names {
                        candidates.push(config.join(name));
                    }
                    let docs = home.join("Documents");
                    for name in &names {
                        candidates.push(docs.join(name));
                    }
                }
            }
            _ => {
                if let Some(home) = &roots.home {
                    let docs = home.join("Documents");
                    for name in &names {
                        candidates.push(docs.join(name));
                    }
                }
            }
        }
    }

    candidates.into_iter().find(|p| {
        fs::symlink_metadata(p)
            .map(|m| m.is_dir() && !m.file_type().is_symlink())
            .unwrap_or(false)
    })
}

pub fn auto_detect_save_folder(
    game_id: &str,
    title: &str,
    current_os: &str,
    steam_app_id: Option<u64>,
) -> Option<PathBuf> {
    let home = if current_os.eq_ignore_ascii_case("windows") {
        env::var_os("USERPROFILE")
            .or_else(|| env::var_os("HOME"))
            .map(PathBuf::from)
    } else {
        env::var_os("HOME")
            .or_else(|| env::var_os("USERPROFILE"))
            .map(PathBuf::from)
    };
    let roots = SaveSearchRoots {
        home,
        appdata: env::var_os("APPDATA").map(PathBuf::from),
        local_appdata: env::var_os("LOCALAPPDATA").map(PathBuf::from),
        public_dir: env::var_os("PUBLIC").map(PathBuf::from),
        xdg_data_home: env::var_os("XDG_DATA_HOME").map(PathBuf::from),
        xdg_config_home: env::var_os("XDG_CONFIG_HOME").map(PathBuf::from),
    };
    auto_detect_save_folder_in(game_id, title, current_os, steam_app_id, &roots)
}

pub fn detect_known_save_dir(game_id: &str, title: &str, current_os: &str) -> Option<PathBuf> {
    auto_detect_save_folder(game_id, title, current_os, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn build_raw_tar_with_path(raw_path: &str, content: &[u8]) -> Vec<u8> {
        let mut header = [0u8; 512];
        let path_bytes = raw_path.as_bytes();
        header[..path_bytes.len()].copy_from_slice(path_bytes);
        header[100..108].copy_from_slice(b"0000644\0");
        header[108..116].copy_from_slice(b"0000000\0");
        header[116..124].copy_from_slice(b"0000000\0");
        let size_oct = format!("{:011o}\0", content.len());
        header[124..136].copy_from_slice(size_oct.as_bytes());
        header[136..148].copy_from_slice(b"00000000000\0");
        header[148..156].copy_from_slice(b"        ");
        header[156] = b'0';
        header[257..263].copy_from_slice(b"ustar\0");
        header[263..265].copy_from_slice(b"00");

        let checksum: u32 = header.iter().map(|&b| b as u32).sum();
        let chk_oct = format!("{checksum:06o}\0 ");
        header[148..156].copy_from_slice(chk_oct.as_bytes());

        let mut tar_data = Vec::new();
        tar_data.extend_from_slice(&header);
        tar_data.extend_from_slice(content);
        let rem = content.len() % 512;
        if rem != 0 {
            tar_data.extend(std::iter::repeat_n(0u8, 512 - rem));
        }
        tar_data.extend(std::iter::repeat_n(0u8, 1024));
        tar_data
    }

    fn make_meta(game_id: &str, hash: &str) -> SaveSnapshotMeta {
        SaveSnapshotMeta {
            game_id: game_id.to_string(),
            device_id: "dev-1".to_string(),
            device_name: "Deck".to_string(),
            updated_at: Utc::now(),
            blake3: hash.to_string(),
            file_count: 1,
            uncompressed_bytes: 16,
            compressed_bytes: 16,
        }
    }

    #[test]
    fn deterministic_snapshot_hash_and_roundtrip() {
        let dir = tempdir().unwrap();
        let save_dir = dir.path().join("save");
        let restore_dir = dir.path().join("restored");
        let backup_root = dir.path().join("backups");

        fs::create_dir_all(save_dir.join("slots")).unwrap();
        fs::write(save_dir.join("profile.dat"), b"hero-level-42").unwrap();
        fs::write(save_dir.join("slots/slot1.sav"), b"dungeon-floor-9").unwrap();

        let snap1 = create_save_snapshot("celeste", &save_dir, "dev-a", "Laptop").unwrap();
        let snap2 = create_save_snapshot("celeste", &save_dir, "dev-b", "Desktop").unwrap();

        assert_eq!(snap1.meta.blake3, snap2.meta.blake3);
        assert_eq!(snap1.meta.file_count, 2);
        assert_eq!(snap1.meta.uncompressed_bytes, 28);

        let restored_count =
            restore_save_snapshot(&snap1, &restore_dir, &backup_root, "dev-b", "Desktop").unwrap();
        assert_eq!(restored_count, 2);
        assert_eq!(
            fs::read(restore_dir.join("profile.dat")).unwrap(),
            b"hero-level-42"
        );
        assert_eq!(
            fs::read(restore_dir.join("slots/slot1.sav")).unwrap(),
            b"dungeon-floor-9"
        );

        let snap_after = create_save_snapshot("celeste", &restore_dir, "dev-b", "Desktop").unwrap();
        assert_eq!(snap_after.meta.blake3, snap1.meta.blake3);
    }

    #[test]
    fn rolling_backups_prune_oldest_beyond_limit() {
        let dir = tempdir().unwrap();
        let save_dir = dir.path().join("save");
        let backup_root = dir.path().join("backups");
        fs::create_dir_all(&save_dir).unwrap();

        let mut created_ids = Vec::new();
        for i in 0..8 {
            fs::write(save_dir.join("slot.sav"), format!("state-{i}")).unwrap();
            let snap = create_save_snapshot("hades", &save_dir, "dev-1", "PC").unwrap();
            let entry = store_rolling_backup(&backup_root, "hades", &snap, 5).unwrap();
            created_ids.push(entry.backup_id);
        }

        let listed = list_backups(&backup_root, "hades").unwrap();
        assert_eq!(listed.len(), 5);

        let kept_ids: Vec<&str> = listed.iter().map(|b| b.backup_id.as_str()).collect();
        for old_id in &created_ids[..3] {
            assert!(!kept_ids.contains(&old_id.as_str()));
            assert!(!backup_root.join("hades").join(format!("{old_id}.tar.zst")).exists());
            assert!(!backup_root.join("hades").join(format!("{old_id}.meta.json")).exists());
        }
        for recent_id in &created_ids[3..] {
            assert!(kept_ids.contains(&recent_id.as_str()));
        }
        assert_eq!(listed[0].backup_id, created_ids[7]);
    }

    #[test]
    fn restore_creates_safety_backup_of_existing_save() {
        let dir = tempdir().unwrap();
        let target_dir = dir.path().join("active-save");
        let incoming_dir = dir.path().join("incoming-save");
        let backup_root = dir.path().join("backups");

        fs::create_dir_all(&target_dir).unwrap();
        fs::create_dir_all(&incoming_dir).unwrap();
        fs::write(target_dir.join("progress.sav"), b"local-precious-data").unwrap();
        fs::write(incoming_dir.join("progress.sav"), b"remote-new-data").unwrap();

        let original_snap =
            create_save_snapshot("hollow", &target_dir, "dev-1", "Deck").unwrap();
        let incoming_snap =
            create_save_snapshot("hollow", &incoming_dir, "dev-2", "PC").unwrap();

        let count = restore_save_snapshot(
            &incoming_snap,
            &target_dir,
            &backup_root,
            "dev-1",
            "Deck",
        )
        .unwrap();
        assert_eq!(count, 1);
        assert_eq!(
            fs::read(target_dir.join("progress.sav")).unwrap(),
            b"remote-new-data"
        );

        let backups = list_backups(&backup_root, "hollow").unwrap();
        assert_eq!(backups.len(), 1);
        assert_eq!(backups[0].blake3, original_snap.meta.blake3);
        assert!(backups[0].file_path.exists());
    }

    #[test]
    fn restore_rejects_path_traversal_and_absolute_paths() {
        let dir = tempdir().unwrap();
        let target_dir = dir.path().join("target");
        let backup_root = dir.path().join("backups");
        fs::create_dir_all(&target_dir).unwrap();
        fs::write(target_dir.join("safe.sav"), b"untouched").unwrap();

        for malicious_path in ["../escape.txt", "nested/../../escape.txt", "/tmp/evil.txt"] {
            let raw_tar = build_raw_tar_with_path(malicious_path, b"pwned");
            let hash = blake3::hash(&raw_tar).to_hex().to_string();
            let compressed = zstd::stream::encode_all(raw_tar.as_slice(), 1).unwrap();
            let bundle = SaveSnapshotBundle {
                meta: make_meta("game-sec", &hash),
                archive_tar_zst: compressed,
            };

            let err = restore_save_snapshot(&bundle, &target_dir, &backup_root, "dev", "PC")
                .unwrap_err();
            assert!(matches!(err, SavesError::UnsafeArchivePath(_)));
            assert_eq!(fs::read(target_dir.join("safe.sav")).unwrap(), b"untouched");
            assert!(!dir.path().join("escape.txt").exists());
        }
    }

    #[test]
    fn restore_rejects_symlink_in_tar() {
        let dir = tempdir().unwrap();
        let target_dir = dir.path().join("target");
        let backup_root = dir.path().join("backups");

        let mut builder = Builder::new(Vec::new());
        let mut header = Header::new_gnu();
        header.set_entry_type(EntryType::Symlink);
        header.set_size(0);
        header.set_mode(0o777);
        header.set_mtime(0);
        header.set_cksum();
        builder
            .append_link(&mut header, "evil_link", "/etc/passwd")
            .unwrap();
        let tar_bytes = builder.into_inner().unwrap();
        let hash = blake3::hash(&tar_bytes).to_hex().to_string();
        let compressed = zstd::stream::encode_all(tar_bytes.as_slice(), 1).unwrap();

        let bundle = SaveSnapshotBundle {
            meta: make_meta("game-sym", &hash),
            archive_tar_zst: compressed,
        };

        let err =
            restore_save_snapshot(&bundle, &target_dir, &backup_root, "dev", "PC").unwrap_err();
        assert!(matches!(err, SavesError::SymlinkRejected(_)));
    }

    #[test]
    fn restore_rejects_corrupted_hash() {
        let dir = tempdir().unwrap();
        let save_dir = dir.path().join("save");
        let target_dir = dir.path().join("target");
        let backup_root = dir.path().join("backups");
        fs::create_dir_all(&save_dir).unwrap();
        fs::write(save_dir.join("a.sav"), b"hello").unwrap();

        let mut bundle = create_save_snapshot("game-hash", &save_dir, "d1", "PC").unwrap();
        bundle.meta.blake3 = "deadbeef".to_string();

        let err =
            restore_save_snapshot(&bundle, &target_dir, &backup_root, "d1", "PC").unwrap_err();
        assert!(matches!(err, SavesError::HashMismatch { .. }));
    }

    #[cfg(unix)]
    #[test]
    fn create_snapshot_rejects_symlink_in_save_dir() {
        use std::os::unix::fs::symlink;

        let dir = tempdir().unwrap();
        let save_dir = dir.path().join("save");
        fs::create_dir_all(&save_dir).unwrap();
        let outside = dir.path().join("secret.txt");
        fs::write(&outside, b"secret").unwrap();
        symlink(&outside, save_dir.join("link.sav")).unwrap();

        let err = create_save_snapshot("sym-test", &save_dir, "d1", "PC").unwrap_err();
        assert!(matches!(err, SavesError::SymlinkRejected(_)));
    }

    #[test]
    fn three_way_compare_snapshots_all_cases() {
        let a = make_meta("g", "hash-a");
        let b = make_meta("g", "hash-b");
        let a_copy = make_meta("g", "hash-a");

        assert_eq!(compare_snapshots(None, None, None), SaveSyncDecision::UpToDate);
        assert_eq!(
            compare_snapshots(Some(&a), None, None),
            SaveSyncDecision::PushLocal
        );
        assert_eq!(
            compare_snapshots(None, Some(&b), None),
            SaveSyncDecision::PullRemote
        );
        assert_eq!(
            compare_snapshots(Some(&a), Some(&a_copy), Some("hash-old")),
            SaveSyncDecision::UpToDate
        );
        assert_eq!(
            compare_snapshots(Some(&a), Some(&b), Some("hash-a")),
            SaveSyncDecision::PullRemote
        );
        assert_eq!(
            compare_snapshots(Some(&a), Some(&b), Some("hash-b")),
            SaveSyncDecision::PushLocal
        );
        assert_eq!(
            compare_snapshots(Some(&a), Some(&b), Some("hash-base")),
            SaveSyncDecision::Conflict {
                local: a.clone(),
                remote: b.clone(),
            }
        );
        assert_eq!(
            compare_snapshots(Some(&a), Some(&b), None),
            SaveSyncDecision::Conflict {
                local: a,
                remote: b,
            }
        );
    }

    #[test]
    fn detect_known_save_dir_resolves_os_patterns() {
        let dir = tempdir().unwrap();
        let fake_home = dir.path().join("home");
        let win_low = fake_home
            .join("AppData")
            .join("LocalLow")
            .join("TeamCherry")
            .join("Hollow Knight");
        fs::create_dir_all(&win_low).unwrap();

        let roots = SaveSearchRoots {
            home: Some(fake_home.clone()),
            appdata: Some(fake_home.join("AppData").join("Roaming")),
            local_appdata: Some(fake_home.join("AppData").join("Local")),
            public_dir: Some(dir.path().join("public")),
            xdg_data_home: None,
            xdg_config_home: None,
        };

        let found_win = auto_detect_save_folder_in(
            "hollow-knight",
            "Hollow Knight",
            "windows",
            None,
            &roots,
        );
        assert_eq!(found_win, Some(win_low));

        let mac_docs = fake_home.join("Documents").join("Celeste");
        fs::create_dir_all(&mac_docs).unwrap();
        let found_mac =
            auto_detect_save_folder_in("celeste", "Celeste", "macos", None, &roots);
        assert_eq!(found_mac, Some(mac_docs));

        let linux_share = fake_home.join(".local").join("share").join("stardew");
        fs::create_dir_all(&linux_share).unwrap();
        let found_linux = auto_detect_save_folder_in(
            "stardew",
            "Stardew Valley",
            "linux",
            None,
            &roots,
        );
        assert_eq!(found_linux, Some(linux_share));
    }

    #[test]
    fn auto_detect_save_folder_discovers_unreal_engine_saved_savegames() {
        let dir = tempdir().unwrap();
        let fake_home = dir.path().join("home");
        let local_appdata = fake_home.join("AppData").join("Local");
        let ue_saves = local_appdata
            .join("HollywoodAnimal")
            .join("Saved")
            .join("SaveGames");
        fs::create_dir_all(&ue_saves).unwrap();

        let roots = SaveSearchRoots {
            home: Some(fake_home),
            appdata: None,
            local_appdata: Some(local_appdata),
            public_dir: None,
            xdg_data_home: None,
            xdg_config_home: None,
        };

        let found = auto_detect_save_folder_in(
            "hollywood-animal",
            "Hollywood Animal",
            "windows",
            None,
            &roots,
        );
        assert_eq!(found, Some(ue_saves));
    }

    #[test]
    fn auto_detect_save_folder_discovers_unity_locallow_dev_game() {
        let dir = tempdir().unwrap();
        let fake_home = dir.path().join("home");
        let unity_saves = fake_home
            .join("AppData")
            .join("LocalLow")
            .join("Weappy")
            .join("Hollywood Animal");
        fs::create_dir_all(&unity_saves).unwrap();

        let roots = SaveSearchRoots {
            home: Some(fake_home.clone()),
            appdata: Some(fake_home.join("AppData").join("Roaming")),
            local_appdata: Some(fake_home.join("AppData").join("Local")),
            public_dir: None,
            xdg_data_home: None,
            xdg_config_home: None,
        };

        let found = auto_detect_save_folder_in(
            "hollywood-animal",
            "Hollywood Animal",
            "windows",
            None,
            &roots,
        );
        assert_eq!(found, Some(unity_saves));
    }

    #[test]
    fn auto_detect_save_folder_discovers_emulator_app_id_dirs() {
        let dir = tempdir().unwrap();
        let fake_home = dir.path().join("home");
        let appdata = fake_home.join("AppData").join("Roaming");
        let public_dir = dir.path().join("public");

        let gse_dir = appdata.join("GSE Saves").join("2680550");
        fs::create_dir_all(&gse_dir).unwrap();

        let roots = SaveSearchRoots {
            home: Some(fake_home.clone()),
            appdata: Some(appdata.clone()),
            local_appdata: Some(fake_home.join("AppData").join("Local")),
            public_dir: Some(public_dir.clone()),
            xdg_data_home: None,
            xdg_config_home: None,
        };

        let found_gse = auto_detect_save_folder_in(
            "hollywood-animal",
            "Hollywood Animal",
            "windows",
            Some(2680550),
            &roots,
        );
        assert_eq!(found_gse, Some(gse_dir));

        let codex_public = public_dir
            .join("Documents")
            .join("Steam")
            .join("CODEX")
            .join("1091500");
        fs::create_dir_all(&codex_public).unwrap();
        let found_codex = auto_detect_save_folder_in(
            "cyberpunk-2077",
            "Cyberpunk 2077",
            "windows",
            Some(1091500),
            &roots,
        );
        assert_eq!(found_codex, Some(codex_public));

        let rune_user = fake_home
            .join("Documents")
            .join("Steam")
            .join("RUNE")
            .join("1245620");
        fs::create_dir_all(&rune_user).unwrap();
        let found_rune = auto_detect_save_folder_in(
            "elden-ring",
            "Elden Ring",
            "windows",
            Some(1245620),
            &roots,
        );
        assert_eq!(found_rune, Some(rune_user));
    }

    #[test]
    fn restore_rejects_zstd_decompression_bomb() {
        let dir = tempdir().unwrap();
        let target_dir = dir.path().join("target");
        let backup_root = dir.path().join("backups");
        fs::create_dir_all(&target_dir).unwrap();
        fs::write(target_dir.join("safe.sav"), b"intact").unwrap();

        let mut encoder = zstd::stream::write::Encoder::new(Vec::new(), 1).unwrap();
        let chunk = vec![0u8; 1024 * 1024];
        let total_chunks = (MAX_SNAPSHOT_UNCOMPRESSED_BYTES / (1024 * 1024)) + 2;
        for _ in 0..total_chunks {
            encoder.write_all(&chunk).unwrap();
        }
        let bomb_bytes = encoder.finish().unwrap();

        let bundle = SaveSnapshotBundle {
            meta: make_meta("bomb-game", "ignored-because-bomb-fails-before-hash"),
            archive_tar_zst: bomb_bytes,
        };

        let err =
            restore_save_snapshot(&bundle, &target_dir, &backup_root, "dev", "PC").unwrap_err();
        assert!(matches!(err, SavesError::ArchiveTooLarge { .. }));
        assert_eq!(fs::read(target_dir.join("safe.sav")).unwrap(), b"intact");
        assert!(list_backups(&backup_root, "bomb-game").unwrap().is_empty());
    }

    #[test]
    fn restore_rejects_hardlink_in_tar() {
        let dir = tempdir().unwrap();
        let target_dir = dir.path().join("target");
        let backup_root = dir.path().join("backups");

        let mut builder = Builder::new(Vec::new());
        let mut header = Header::new_gnu();
        header.set_entry_type(EntryType::Link);
        header.set_size(0);
        header.set_mode(0o644);
        header.set_mtime(0);
        header.set_cksum();
        builder
            .append_link(&mut header, "evil_hardlink", "/etc/passwd")
            .unwrap();
        let tar_bytes = builder.into_inner().unwrap();
        let hash = blake3::hash(&tar_bytes).to_hex().to_string();
        let compressed = zstd::stream::encode_all(tar_bytes.as_slice(), 1).unwrap();

        let bundle = SaveSnapshotBundle {
            meta: make_meta("game-hardlink", &hash),
            archive_tar_zst: compressed,
        };

        let err =
            restore_save_snapshot(&bundle, &target_dir, &backup_root, "dev", "PC").unwrap_err();
        assert!(matches!(err, SavesError::SymlinkRejected(_)));
    }

    #[test]
    fn restore_rejects_windows_drive_prefix_backslash_and_collisions() {
        let dir = tempdir().unwrap();
        let target_dir = dir.path().join("target");
        let backup_root = dir.path().join("backups");
        fs::create_dir_all(&target_dir).unwrap();
        fs::write(target_dir.join("safe.sav"), b"untouched").unwrap();

        for malicious_path in ["C:evil.txt", "C:/evil.txt", "..\\evil.txt", "a:b.sav"] {
            let raw_tar = build_raw_tar_with_path(malicious_path, b"bad");
            let hash = blake3::hash(&raw_tar).to_hex().to_string();
            let compressed = zstd::stream::encode_all(raw_tar.as_slice(), 1).unwrap();
            let bundle = SaveSnapshotBundle {
                meta: make_meta("game-win", &hash),
                archive_tar_zst: compressed,
            };

            let err = restore_save_snapshot(&bundle, &target_dir, &backup_root, "dev", "PC")
                .unwrap_err();
            assert!(matches!(err, SavesError::UnsafeArchivePath(_)));
            assert_eq!(fs::read(target_dir.join("safe.sav")).unwrap(), b"untouched");
        }

        let mut builder = Builder::new(Vec::new());
        for (path, data) in [("slot", b"file-a".as_slice()), ("slot/child.sav", b"file-b".as_slice())] {
            let mut header = Header::new_gnu();
            header.set_entry_type(EntryType::Regular);
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_mtime(0);
            header.set_cksum();
            builder.append_data(&mut header, path, data).unwrap();
        }
        let tar_bytes = builder.into_inner().unwrap();
        let hash = blake3::hash(&tar_bytes).to_hex().to_string();
        let compressed = zstd::stream::encode_all(tar_bytes.as_slice(), 1).unwrap();
        let bundle = SaveSnapshotBundle {
            meta: make_meta("game-collide", &hash),
            archive_tar_zst: compressed,
        };
        let err =
            restore_save_snapshot(&bundle, &target_dir, &backup_root, "dev", "PC").unwrap_err();
        assert!(matches!(err, SavesError::UnsafeArchivePath(_)));
        assert_eq!(fs::read(target_dir.join("safe.sav")).unwrap(), b"untouched");
    }

    #[test]
    fn restore_rejects_too_many_entries() {
        let dir = tempdir().unwrap();
        let target_dir = dir.path().join("target");
        let backup_root = dir.path().join("backups");

        let mut builder = Builder::new(Vec::new());
        for i in 0..4 {
            let mut header = Header::new_gnu();
            header.set_entry_type(EntryType::Regular);
            header.set_size(1);
            header.set_mode(0o644);
            header.set_mtime(0);
            header.set_cksum();
            builder
                .append_data(&mut header, format!("f{i}.sav"), b"x".as_slice())
                .unwrap();
        }
        let tar_bytes = builder.into_inner().unwrap();
        let hash = blake3::hash(&tar_bytes).to_hex().to_string();
        let compressed = zstd::stream::encode_all(tar_bytes.as_slice(), 1).unwrap();
        let bundle = SaveSnapshotBundle {
            meta: make_meta("game-many", &hash),
            archive_tar_zst: compressed,
        };

        let err = restore_save_snapshot_with_limits(
            &bundle,
            &target_dir,
            &backup_root,
            "dev",
            "PC",
            MAX_SNAPSHOT_UNCOMPRESSED_BYTES,
            2,
        )
        .unwrap_err();
        assert!(matches!(err, SavesError::TooManyArchiveEntries { limit: 2 }));
    }

    #[cfg(unix)]
    #[test]
    fn restore_rejects_dangling_symlink_target_dir() {
        use std::os::unix::fs::symlink;

        let dir = tempdir().unwrap();
        let save_dir = dir.path().join("save");
        let backup_root = dir.path().join("backups");
        fs::create_dir_all(&save_dir).unwrap();
        fs::write(save_dir.join("a.sav"), b"data").unwrap();
        let bundle = create_save_snapshot("dangling", &save_dir, "d1", "PC").unwrap();

        let dangling_target = dir.path().join("dangling_target");
        symlink(dir.path().join("does-not-exist"), &dangling_target).unwrap();

        let err = restore_save_snapshot(&bundle, &dangling_target, &backup_root, "d1", "PC")
            .unwrap_err();
        assert!(matches!(err, SavesError::SymlinkRejected(_)));
    }

    #[test]
    fn validate_game_id_rejects_unsafe_cross_platform_names() {
        for bad in [
            "",
            ".",
            "..",
            "../escape",
            "a/b",
            "a\\b",
            "C:",
            "C:foo",
            "CON",
            "con.json",
            "NUL",
            "lpt1",
            "game.",
            " game",
            "game ",
            "game\0id",
            "game:id",
        ] {
            assert!(
                validate_game_id(bad).is_err(),
                "expected invalid game_id: {bad:?}"
            );
        }
        assert!(validate_game_id("hollow-knight_1.2").is_ok());
        assert!(candidate_names("..", "../").is_empty());
    }

    #[test]
    fn list_backups_ignores_malicious_sidecar_backup_id() {
        let dir = tempdir().unwrap();
        let backup_root = dir.path().join("backups");
        let game_dir = backup_root.join("safe-game");
        fs::create_dir_all(&game_dir).unwrap();

        let victim = dir.path().join("victim.tar.zst");
        fs::write(&victim, b"precious").unwrap();

        let malicious_sidecar = BackupSidecar {
            backup_id: "../../victim".to_string(),
            created_at: Utc::now(),
            size_bytes: 8,
            blake3: "deadbeef".to_string(),
            game_id: "safe-game".to_string(),
            device_id: "d1".to_string(),
            device_name: "PC".to_string(),
        };
        fs::write(
            game_dir.join("evil.meta.json"),
            serde_json::to_vec(&malicious_sidecar).unwrap(),
        )
        .unwrap();

        let listed = list_backups(&backup_root, "safe-game").unwrap();
        assert!(listed.is_empty());
        assert!(victim.exists());
    }

    #[test]
    fn compare_snapshots_treats_empty_base_hash_as_conflict() {
        let a = make_meta("g", "hash-a");
        let b = make_meta("g", "hash-b");
        assert_eq!(
            compare_snapshots(Some(&a), Some(&b), Some("")),
            SaveSyncDecision::Conflict {
                local: a,
                remote: b,
            }
        );
    }

    #[test]
    fn diff_save_bundle_detects_added_modified_removed_unchanged_and_totals() {
        let dir = tempdir().unwrap();
        let backup_src = dir.path().join("backup_src");
        let current_dir = dir.path().join("current");
        fs::create_dir_all(backup_src.join("slots")).unwrap();
        fs::create_dir_all(current_dir.join("slots")).unwrap();
        fs::create_dir_all(current_dir.join(".peerdeck-meta")).unwrap();

        fs::write(backup_src.join("unchanged.dat"), b"same-content").unwrap();
        fs::write(backup_src.join("modified.sav"), b"old-save-v1").unwrap();
        fs::write(backup_src.join("slots/added_only.sav"), b"backup-only-slot").unwrap();

        let bundle = create_save_snapshot("hollow", &backup_src, "dev-1", "Deck").unwrap();

        fs::write(current_dir.join("unchanged.dat"), b"same-content").unwrap();
        fs::write(current_dir.join("modified.sav"), b"newer-save-version-2").unwrap();
        fs::write(current_dir.join("removed_only.sav"), b"local-extra").unwrap();
        fs::write(
            current_dir.join(".peerdeck-meta/internal.json"),
            b"should-be-skipped",
        )
        .unwrap();

        let diff = diff_save_bundle_against_dir(&bundle, &current_dir).unwrap();
        assert_eq!(diff.backup_files_count, 3);
        assert_eq!(diff.current_files_count, 3);
        assert_eq!(
            diff.backup_total_bytes,
            (b"same-content".len() + b"old-save-v1".len() + b"backup-only-slot".len()) as u64
        );
        assert_eq!(
            diff.current_total_bytes,
            (b"same-content".len() + b"newer-save-version-2".len() + b"local-extra".len()) as u64
        );
        assert_eq!(diff.added_count, 1);
        assert_eq!(diff.modified_count, 1);
        assert_eq!(diff.removed_count, 1);
        assert_eq!(diff.unchanged_count, 1);
        assert_eq!(diff.files.len(), 3);

        assert_eq!(
            diff.files[0],
            SaveDiffFile {
                rel_path: "modified.sav".to_string(),
                status: SaveDiffStatus::Modified,
                backup_size_bytes: b"old-save-v1".len() as u64,
                current_size_bytes: b"newer-save-version-2".len() as u64,
            }
        );
        assert_eq!(
            diff.files[1],
            SaveDiffFile {
                rel_path: "slots/added_only.sav".to_string(),
                status: SaveDiffStatus::Added,
                backup_size_bytes: b"backup-only-slot".len() as u64,
                current_size_bytes: 0,
            }
        );
        assert_eq!(
            diff.files[2],
            SaveDiffFile {
                rel_path: "removed_only.sav".to_string(),
                status: SaveDiffStatus::Removed,
                backup_size_bytes: 0,
                current_size_bytes: b"local-extra".len() as u64,
            }
        );
    }

    #[test]
    fn diff_save_bundle_handles_missing_current_dir_and_caps_reported_files() {
        let dir = tempdir().unwrap();
        let backup_src = dir.path().join("backup_src");
        fs::create_dir_all(&backup_src).unwrap();
        for idx in 0..210usize {
            fs::write(
                backup_src.join(format!("slot_{idx:03}.sav")),
                format!("payload-{idx:03}"),
            )
            .unwrap();
        }
        let bundle = create_save_snapshot("celeste", &backup_src, "dev-1", "PC").unwrap();

        let missing_dir = dir.path().join("does-not-exist");
        let diff = diff_save_bundle_against_dir(&bundle, &missing_dir).unwrap();
        assert_eq!(diff.backup_files_count, 210);
        assert_eq!(diff.current_files_count, 0);
        assert_eq!(diff.current_total_bytes, 0);
        assert_eq!(diff.backup_total_bytes, bundle.meta.uncompressed_bytes);
        assert_eq!(diff.added_count, 210);
        assert_eq!(diff.modified_count, 0);
        assert_eq!(diff.removed_count, 0);
        assert_eq!(diff.unchanged_count, 0);
        assert_eq!(diff.files.len(), 200);
        assert_eq!(diff.files[0].rel_path, "slot_000.sav");
        assert_eq!(diff.files[0].status, SaveDiffStatus::Added);
        assert_eq!(diff.files[199].rel_path, "slot_199.sav");
    }

    #[cfg(unix)]
    #[test]
    fn diff_save_bundle_skips_symlinks_in_current_dir() {
        use std::os::unix::fs::symlink;

        let dir = tempdir().unwrap();
        let backup_src = dir.path().join("backup_src");
        let current_dir = dir.path().join("current");
        let outside_dir = dir.path().join("outside");
        fs::create_dir_all(&backup_src).unwrap();
        fs::create_dir_all(&current_dir).unwrap();
        fs::create_dir_all(&outside_dir).unwrap();

        fs::write(backup_src.join("profile.sav"), b"same-data").unwrap();
        let bundle = create_save_snapshot("sym-diff", &backup_src, "dev-1", "PC").unwrap();

        fs::write(current_dir.join("profile.sav"), b"same-data").unwrap();
        let secret_file = outside_dir.join("secret.txt");
        fs::write(&secret_file, b"outside-secret").unwrap();
        symlink(&secret_file, current_dir.join("escape_file.sav")).unwrap();
        symlink(&outside_dir, current_dir.join("escape_dir")).unwrap();

        let diff = diff_save_bundle_against_dir(&bundle, &current_dir).unwrap();
        assert_eq!(diff.backup_files_count, 1);
        assert_eq!(diff.current_files_count, 1);
        assert_eq!(diff.unchanged_count, 1);
        assert_eq!(diff.removed_count, 0);
        assert_eq!(diff.added_count, 0);
        assert_eq!(diff.modified_count, 0);
        assert!(diff.files.is_empty());

        let symlink_root = dir.path().join("symlink_root");
        symlink(&current_dir, &symlink_root).unwrap();
        let root_sym_diff = diff_save_bundle_against_dir(&bundle, &symlink_root).unwrap();
        assert_eq!(root_sym_diff.current_files_count, 0);
        assert_eq!(root_sym_diff.added_count, 1);
    }

    #[test]
    fn diff_save_bundle_rejects_unsafe_paths_and_symlinks_in_archive() {
        let dir = tempdir().unwrap();
        let current_dir = dir.path().join("current");
        fs::create_dir_all(&current_dir).unwrap();

        let raw_tar = build_raw_tar_with_path("../escape.sav", b"evil");
        let hash = blake3::hash(&raw_tar).to_hex().to_string();
        let compressed = zstd::stream::encode_all(raw_tar.as_slice(), 1).unwrap();
        let bad_bundle = SaveSnapshotBundle {
            meta: make_meta("game-sec", &hash),
            archive_tar_zst: compressed,
        };
        let err = diff_save_bundle_against_dir(&bad_bundle, &current_dir).unwrap_err();
        assert!(matches!(err, SavesError::UnsafeArchivePath(_)));

        let mut builder = Builder::new(Vec::new());
        let mut header = Header::new_gnu();
        header.set_entry_type(EntryType::Symlink);
        header.set_size(0);
        header.set_mode(0o777);
        header.set_mtime(0);
        header.set_cksum();
        builder
            .append_link(&mut header, "evil_link", "/etc/passwd")
            .unwrap();
        let sym_tar = builder.into_inner().unwrap();
        let sym_hash = blake3::hash(&sym_tar).to_hex().to_string();
        let sym_compressed = zstd::stream::encode_all(sym_tar.as_slice(), 1).unwrap();
        let sym_bundle = SaveSnapshotBundle {
            meta: make_meta("game-sym", &sym_hash),
            archive_tar_zst: sym_compressed,
        };
        let sym_err = diff_save_bundle_against_dir(&sym_bundle, &current_dir).unwrap_err();
        assert!(matches!(sym_err, SavesError::SymlinkRejected(_)));
    }
}
