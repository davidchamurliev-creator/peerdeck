use std::collections::{BTreeMap, HashSet};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{BufReader, Read, Write};
#[cfg(any(target_os = "windows", test))]
use std::io::{Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use chrono::Utc;
use flate2::read::GzDecoder;
use opendepot_p2p::ContentEngine;
use opendepot_spec::{
    DistributionInfo, ExternalIds, GameMetadata, LaunchConfig, ManifestDocument, ManifestPayload,
    SCHEMA_VERSION, validate_safe_relative_path,
};
use opendepot_store::{
    DownloadRecord, ExternalDownloadRecord, InstalledGameRecord, normalize_game_title,
};
use reqwest::StatusCode;
use reqwest::header::{CONTENT_RANGE, RANGE};
use reqwest::redirect::Policy;
use tar::{Archive as TarArchive, EntryType};
use tauri::{AppHandle, Manager};
use tokio::io::AsyncWriteExt;
use tracing::{error, info, warn};
use walkdir::WalkDir;
use zip::ZipArchive;
use zstd::stream::read::Decoder as ZstdDecoder;

use crate::metadata::{SafePublicDnsResolver, is_disallowed_ip, validate_artwork_url};
use crate::state::{AppState, emit_if_window_exists};

const MAX_ARCHIVE_EXTRACTED_BYTES: u64 = 64 * 1024 * 1024 * 1024;
const MAX_ARCHIVE_FILES: usize = 100_000;
const EXTRACT_STAGING_DIR_NAME: &str = ".peerdeck-extract";
const EXTERNAL_PROCESS_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const SFX_PROBE_BYTES: usize = 2 * 1024 * 1024;
const SEVEN_ZIP_SFX_MAGIC: &[u8] = &[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C];
const WINRAR_SFX_MAGIC: &[u8] = &[0x52, 0x61, 0x72, 0x21, 0x1A, 0x07];
#[cfg(any(target_os = "windows", test))]
const SILENT_PROBE_HEAD_BYTES: usize = 8 * 1024 * 1024;
#[cfg(any(target_os = "windows", test))]
const SILENT_PROBE_TAIL_BYTES: usize = 2 * 1024 * 1024;
#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const USER_AGENT: &str = "PeerDeck/0.1";

const HELPER_EXE_BLACKLIST: &[&str] = &[
    "unins",
    "uninstall",
    "vcredist",
    "vc_redist",
    "dxsetup",
    "directx",
    "dotnet",
    "redist",
    "crashhandler",
    "unitycrashhandler",
    "ue4prereq",
    "ueprereq",
    "easyanticheat",
    "battleye",
    "steam_api",
    "7z",
    "quicksfv",
    "md5",
    "ndp4",
    "openal",
    "physx",
    "oalinst",
    "createdump",
    "crashreport",
    "crashpad",
    "cefprocess",
    "webhelper",
];

const HELPER_DIR_BLACKLIST: &[&str] = &[
    "_commonredist",
    "redist",
    "directx",
    "vcredist",
    "dotnet",
    "prerequisites",
    "support",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedExecutable {
    pub relative_path: Option<String>,
    pub is_installer: bool,
}

pub fn is_installer_executable(rel_path: &str) -> bool {
    let lower_name = Path::new(rel_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if lower_name.ends_with(".msi") {
        return true;
    }
    let stem = Path::new(&lower_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    matches!(
        lower_name.as_str(),
        "setup.exe" | "install.exe" | "installer.exe" | "setup.sh" | "install.sh"
    ) || matches!(stem, "setup" | "install" | "installer")
        || stem.starts_with("setup_")
        || stem.starts_with("setup-")
        || stem.starts_with("install_")
        || stem.starts_with("install-")
        || stem.ends_with("_setup")
        || stem.ends_with("-setup")
        || stem.ends_with("_installer")
        || stem.ends_with("-installer")
}

fn is_blacklisted_helper(rel_path: &str) -> bool {
    let path = Path::new(rel_path);
    for component in path.parent().into_iter().flat_map(|p| p.components()) {
        let seg = component.as_os_str().to_string_lossy().to_ascii_lowercase();
        if HELPER_DIR_BLACKLIST.iter().any(|bad| seg.contains(bad)) {
            return true;
        }
    }
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    HELPER_EXE_BLACKLIST
        .iter()
        .any(|bad| file_name.contains(bad))
}

fn is_candidate_executable_file(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    if ext == "exe" || ext == "msi" {
        return true;
    }

    #[cfg(not(target_os = "windows"))]
    {
        if matches!(ext.as_str(), "sh" | "appimage" | "command") {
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
                | "xml"
                | "ini"
                | "cfg"
                | "yaml"
                | "yml"
                | "zip"
                | "rar"
                | "7z"
                | "tar"
                | "gz"
                | "tgz"
                | "zst"
                | "iso"
                | "bin"
                | "pak"
                | "dat"
                | "png"
                | "jpg"
                | "jpeg"
                | "webp"
                | "bmp"
                | "svg"
                | "mp3"
                | "wav"
                | "ogg"
                | "mp4"
                | "webm"
                | "pdf"
                | "html"
                | "css"
                | "js"
                | "bat"
                | "cmd"
                | "ps1"
        ) {
            return false;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(meta) = fs::metadata(path)
                && (meta.permissions().mode() & 0o111) != 0
            {
                return true;
            }
        }
    }

    false
}

pub fn detect_best_game_executable(dir: &Path, title_hint: &str) -> DetectedExecutable {
    if !dir.is_dir() {
        return DetectedExecutable {
            relative_path: None,
            is_installer: false,
        };
    }

    let title_norm = normalize_game_title(title_hint);
    let title_tokens: HashSet<String> = title_norm
        .split_whitespace()
        .filter(|t| t.len() >= 2)
        .map(str::to_string)
        .collect();
    let compact_title: String = title_norm.chars().filter(|c| !c.is_whitespace()).collect();

    let mut game_candidates: Vec<(i64, usize, u64, String)> = Vec::new();
    let mut installer_candidates: Vec<(usize, u64, String)> = Vec::new();

    for entry in WalkDir::new(dir)
        .max_depth(6)
        .follow_links(false)
        .into_iter()
        .flatten()
    {
        if entry.path_is_symlink() || entry.file_type().is_symlink() || !entry.file_type().is_file()
        {
            continue;
        }
        let path = entry.path();
        if !is_candidate_executable_file(path) {
            continue;
        }
        let Ok(rel) = path.strip_prefix(dir) else {
            continue;
        };
        if rel.components().any(|c| {
            c.as_os_str()
                .to_str()
                .is_some_and(|s| s.eq_ignore_ascii_case(EXTRACT_STAGING_DIR_NAME))
        }) {
            continue;
        }
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if validate_safe_relative_path(&rel_str).is_err() {
            continue;
        }
        if is_blacklisted_helper(&rel_str) {
            continue;
        }

        let depth = entry.depth();
        let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);

        if is_installer_executable(&rel_str) {
            installer_candidates.push((depth, size_bytes, rel_str));
            continue;
        }

        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let stem_norm = normalize_game_title(&stem);
        let stem_compact: String = stem_norm.chars().filter(|c| !c.is_whitespace()).collect();
        let stem_tokens: HashSet<String> = stem_norm
            .split_whitespace()
            .filter(|t| t.len() >= 2)
            .map(str::to_string)
            .collect();

        let mut score = 0i64;
        if !compact_title.is_empty() && !stem_compact.is_empty() {
            if stem_compact == compact_title {
                score += 140;
            } else if stem_compact.contains(&compact_title) || compact_title.contains(&stem_compact)
            {
                score += 75;
            }
        }
        let overlap = title_tokens.intersection(&stem_tokens).count() as i64;
        score += overlap * 40;

        score += (6usize.saturating_sub(depth.min(6)) as i64) * 15;

        let size_mb = (size_bytes / (1024 * 1024)).min(50) as i64;
        score += size_mb * 2;
        if size_bytes > 0 {
            score += ((size_bytes.min(10_000_000)) / 100_000) as i64;
        }

        if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
        {
            score += 10;
        }

        if stem.contains("launcher")
            || stem.contains("config")
            || stem.contains("settings")
            || stem.contains("editor")
            || stem.contains("server")
            || stem.contains("dedicated")
        {
            score -= 25;
        }

        game_candidates.push((score, depth, size_bytes, rel_str));
    }

    if !game_candidates.is_empty() {
        game_candidates.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| b.2.cmp(&a.2))
                .then_with(|| a.3.cmp(&b.3))
        });
        return DetectedExecutable {
            relative_path: Some(game_candidates[0].3.clone()),
            is_installer: false,
        };
    }

    if !installer_candidates.is_empty() {
        installer_candidates.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| b.1.cmp(&a.1))
                .then_with(|| a.2.cmp(&b.2))
        });
        return DetectedExecutable {
            relative_path: Some(installer_candidates[0].2.clone()),
            is_installer: true,
        };
    }

    DetectedExecutable {
        relative_path: None,
        is_installer: false,
    }
}

pub fn extract_zip_archives_in_dir(dir: &Path) -> Result<usize, String> {
    if !dir.is_dir() {
        return Err(format!("install directory does not exist: {}", dir.display()));
    }

    let existing = detect_best_game_executable(dir, "");
    if existing.relative_path.is_some() && !existing.is_installer {
        return Ok(0);
    }

    let mut zip_paths: Vec<PathBuf> = Vec::new();
    for entry in WalkDir::new(dir)
        .max_depth(2)
        .follow_links(false)
        .into_iter()
        .flatten()
    {
        if entry.path_is_symlink() || entry.file_type().is_symlink() || !entry.file_type().is_file()
        {
            continue;
        }
        if is_inside_staging_dir(dir, entry.path()) {
            continue;
        }
        if entry
            .path()
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
        {
            zip_paths.push(entry.path().to_path_buf());
        }
    }

    if zip_paths.is_empty() {
        return Ok(0);
    }
    zip_paths.sort();

    let canonical_root = fs::canonicalize(dir)
        .map_err(|e| format!("failed to resolve install directory {}: {e}", dir.display()))?;

    let mut extracted_archives = 0usize;
    let mut total_bytes = 0u64;
    let mut total_files = 0usize;

    for zip_path in zip_paths {
        extract_single_zip_archive(
            &zip_path,
            &canonical_root,
            &mut total_bytes,
            &mut total_files,
        )?;
        fs::remove_file(&zip_path).map_err(|e| {
            format!(
                "failed to remove extracted archive {}: {e}",
                zip_path.display()
            )
        })?;
        extracted_archives += 1;
    }

    Ok(extracted_archives)
}

fn extract_single_zip_archive(
    zip_path: &Path,
    canonical_root: &Path,
    total_bytes: &mut u64,
    total_files: &mut usize,
) -> Result<(), String> {
    let file = File::open(zip_path)
        .map_err(|e| format!("failed to open archive {}: {e}", zip_path.display()))?;
    let mut archive = ZipArchive::new(file)
        .map_err(|e| format!("invalid zip archive {}: {e}", zip_path.display()))?;

    let mut buf = [0u8; 64 * 1024];

    for idx in 0..archive.len() {
        let mut entry = archive
            .by_index(idx)
            .map_err(|e| format!("failed reading zip entry #{idx}: {e}"))?;

        if entry.is_symlink() {
            continue;
        }

        let raw_name = entry
            .name()
            .map_err(|e| format!("invalid zip entry name #{idx}: {e}"))?
            .into_owned();
        if raw_name.is_empty()
            || raw_name.starts_with('/')
            || raw_name.starts_with('\\')
            || raw_name.contains("..")
            || raw_name.contains(':')
        {
            return Err(format!("unsafe zip entry path rejected: {raw_name}"));
        }

        let enclosed = entry
            .enclosed_name()
            .ok_or_else(|| format!("unsafe zip entry path rejected: {raw_name}"))?;

        let rel_normalized = enclosed.to_string_lossy().replace('\\', "/");
        if rel_normalized.is_empty() {
            continue;
        }
        validate_safe_relative_path(&rel_normalized)
            .map_err(|e| format!("unsafe zip entry path {raw_name}: {e}"))?;

        let dest_path = canonical_root.join(&enclosed);
        ensure_no_symlink_components(canonical_root, &enclosed)?;

        if entry.is_dir() {
            fs::create_dir_all(&dest_path).map_err(|e| {
                format!(
                    "failed to create directory {}: {e}",
                    dest_path.display()
                )
            })?;
            continue;
        }

        *total_files += 1;
        if *total_files > MAX_ARCHIVE_FILES {
            return Err(format!(
                "zip archive exceeds maximum file count of {MAX_ARCHIVE_FILES}"
            ));
        }

        if let Some(parent) = dest_path.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                format!("failed to create parent directory {}: {e}", parent.display())
            })?;
            let canonical_parent = fs::canonicalize(parent).map_err(|e| {
                format!("failed to resolve parent directory {}: {e}", parent.display())
            })?;
            if !canonical_parent.starts_with(canonical_root) {
                return Err(format!(
                    "zip entry escapes target directory: {raw_name}"
                ));
            }
        }

        if let Ok(meta) = fs::symlink_metadata(&dest_path)
            && meta.file_type().is_symlink()
        {
            return Err(format!(
                "refusing to overwrite symlink destination: {}",
                dest_path.display()
            ));
        }

        let mut out = File::create(&dest_path)
            .map_err(|e| format!("failed to create extracted file {}: {e}", dest_path.display()))?;

        loop {
            let n = entry
                .read(&mut buf)
                .map_err(|e| format!("failed reading zip entry {raw_name}: {e}"))?;
            if n == 0 {
                break;
            }
            *total_bytes = total_bytes.saturating_add(n as u64);
            if *total_bytes > MAX_ARCHIVE_EXTRACTED_BYTES {
                drop(out);
                let _ = fs::remove_file(&dest_path);
                return Err(format!(
                    "zip extraction exceeded maximum allowed size of {MAX_ARCHIVE_EXTRACTED_BYTES} bytes"
                ));
            }
            out.write_all(&buf[..n])
                .map_err(|e| format!("failed writing extracted file {}: {e}", dest_path.display()))?;
        }

        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode()
            && (mode & 0o111) != 0
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&dest_path, fs::Permissions::from_mode(0o755));
        }
    }

    Ok(())
}

fn ensure_no_symlink_components(root: &Path, rel: &Path) -> Result<(), String> {
    let mut current = root.to_path_buf();
    for comp in rel.components() {
        current.push(comp);
        if let Ok(meta) = fs::symlink_metadata(&current)
            && meta.file_type().is_symlink()
        {
            return Err(format!(
                "archive extraction target contains symlink component: {}",
                current.display()
            ));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TarCompression {
    Gzip,
    Zstd,
}

fn classify_tar_archive(path: &Path) -> Option<TarCompression> {
    let lower = path.file_name()?.to_str()?.to_ascii_lowercase();
    if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        Some(TarCompression::Gzip)
    } else if lower.ends_with(".tar.zst") {
        Some(TarCompression::Zstd)
    } else {
        None
    }
}

pub fn extract_tar_archives_in_dir(dir: &Path) -> Result<usize, String> {
    if !dir.is_dir() {
        return Err(format!("install directory does not exist: {}", dir.display()));
    }

    let existing = detect_best_game_executable(dir, "");
    if existing.relative_path.is_some() && !existing.is_installer {
        return Ok(0);
    }

    let mut tar_paths: Vec<(PathBuf, TarCompression)> = Vec::new();
    for entry in WalkDir::new(dir)
        .max_depth(2)
        .follow_links(false)
        .into_iter()
        .flatten()
    {
        if entry.path_is_symlink() || entry.file_type().is_symlink() || !entry.file_type().is_file()
        {
            continue;
        }
        if is_inside_staging_dir(dir, entry.path()) {
            continue;
        }
        if let Some(kind) = classify_tar_archive(entry.path()) {
            tar_paths.push((entry.path().to_path_buf(), kind));
        }
    }

    if tar_paths.is_empty() {
        return Ok(0);
    }
    tar_paths.sort_by(|a, b| a.0.cmp(&b.0));

    let canonical_root = fs::canonicalize(dir)
        .map_err(|e| format!("failed to resolve install directory {}: {e}", dir.display()))?;

    let mut extracted_archives = 0usize;
    let mut total_bytes = 0u64;
    let mut total_files = 0usize;

    for (tar_path, compression) in tar_paths {
        extract_single_tar_archive(
            &tar_path,
            compression,
            &canonical_root,
            &mut total_bytes,
            &mut total_files,
        )?;
        fs::remove_file(&tar_path).map_err(|e| {
            format!(
                "failed to remove extracted tar archive {}: {e}",
                tar_path.display()
            )
        })?;
        extracted_archives += 1;
    }

    Ok(extracted_archives)
}

fn extract_single_tar_archive(
    tar_path: &Path,
    compression: TarCompression,
    canonical_root: &Path,
    total_bytes: &mut u64,
    total_files: &mut usize,
) -> Result<(), String> {
    let file = File::open(tar_path)
        .map_err(|e| format!("failed to open tar archive {}: {e}", tar_path.display()))?;
    let reader = BufReader::new(file);

    match compression {
        TarCompression::Gzip => {
            let decoder = GzDecoder::new(reader);
            let mut archive = TarArchive::new(decoder);
            extract_tar_entries(&mut archive, canonical_root, total_bytes, total_files)
        }
        TarCompression::Zstd => {
            let decoder = ZstdDecoder::new(reader)
                .map_err(|e| format!("invalid zstd archive {}: {e}", tar_path.display()))?;
            let mut archive = TarArchive::new(decoder);
            extract_tar_entries(&mut archive, canonical_root, total_bytes, total_files)
        }
    }
}

fn extract_tar_entries<R: Read>(
    archive: &mut TarArchive<R>,
    canonical_root: &Path,
    total_bytes: &mut u64,
    total_files: &mut usize,
) -> Result<(), String> {
    let entries = archive
        .entries()
        .map_err(|e| format!("failed reading tar archive entries: {e}"))?;
    let mut buf = [0u8; 64 * 1024];

    for entry_res in entries {
        let mut entry = entry_res.map_err(|e| format!("failed reading tar entry: {e}"))?;
        let entry_type = entry.header().entry_type();

        if entry_type.is_pax_global_extensions() || entry_type.is_pax_local_extensions() {
            continue;
        }

        if entry_type.is_symlink()
            || entry_type.is_hard_link()
            || entry_type.is_character_special()
            || entry_type.is_block_special()
            || entry_type.is_fifo()
            || !matches!(
                entry_type,
                EntryType::Regular | EntryType::Continuous | EntryType::Directory
            )
        {
            return Err(format!(
                "unsafe tar entry type rejected: {entry_type:?}"
            ));
        }

        let raw_bytes = entry.path_bytes();
        let raw_name = String::from_utf8_lossy(&raw_bytes).into_owned();
        if raw_name.is_empty()
            || raw_name.starts_with('/')
            || raw_name.starts_with('\\')
            || raw_name.contains('\0')
            || raw_name.contains(':')
        {
            return Err(format!("unsafe tar entry path rejected: {raw_name}"));
        }

        let replaced = raw_name.replace('\\', "/");
        if replaced.split('/').any(|seg| seg == "..") {
            return Err(format!("unsafe tar entry traversal rejected: {raw_name}"));
        }

        let mut cleaned = replaced.as_str();
        while let Some(rest) = cleaned.strip_prefix("./") {
            cleaned = rest;
        }
        cleaned = cleaned.trim_end_matches('/');

        if cleaned.is_empty() || cleaned == "." {
            if entry_type.is_dir() {
                continue;
            }
            return Err(format!("unsafe tar entry path rejected: {raw_name}"));
        }

        validate_safe_relative_path(cleaned)
            .map_err(|e| format!("unsafe tar entry path {raw_name}: {e}"))?;

        let rel_path = Path::new(cleaned);
        if rel_path
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
        {
            return Err(format!("unsafe tar entry path rejected: {raw_name}"));
        }

        let dest_path = canonical_root.join(rel_path);
        ensure_no_symlink_components(canonical_root, rel_path)?;

        if entry_type.is_dir() {
            fs::create_dir_all(&dest_path).map_err(|e| {
                format!(
                    "failed to create directory {}: {e}",
                    dest_path.display()
                )
            })?;
            continue;
        }

        *total_files += 1;
        if *total_files > MAX_ARCHIVE_FILES {
            return Err(format!(
                "tar archive exceeds maximum file count of {MAX_ARCHIVE_FILES}"
            ));
        }

        if let Some(parent) = dest_path.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                format!("failed to create parent directory {}: {e}", parent.display())
            })?;
            let canonical_parent = fs::canonicalize(parent).map_err(|e| {
                format!("failed to resolve parent directory {}: {e}", parent.display())
            })?;
            if !canonical_parent.starts_with(canonical_root) {
                return Err(format!(
                    "tar entry escapes target directory: {raw_name}"
                ));
            }
        }

        if let Ok(meta) = fs::symlink_metadata(&dest_path)
            && meta.file_type().is_symlink()
        {
            return Err(format!(
                "refusing to overwrite symlink destination: {}",
                dest_path.display()
            ));
        }

        let mut out = File::create(&dest_path)
            .map_err(|e| format!("failed to create extracted file {}: {e}", dest_path.display()))?;

        loop {
            let n = entry
                .read(&mut buf)
                .map_err(|e| format!("failed reading tar entry {raw_name}: {e}"))?;
            if n == 0 {
                break;
            }
            *total_bytes = total_bytes.saturating_add(n as u64);
            if *total_bytes > MAX_ARCHIVE_EXTRACTED_BYTES {
                drop(out);
                let _ = fs::remove_file(&dest_path);
                return Err(format!(
                    "tar extraction exceeded maximum allowed size of {MAX_ARCHIVE_EXTRACTED_BYTES} bytes"
                ));
            }
            out.write_all(&buf[..n])
                .map_err(|e| format!("failed writing extracted file {}: {e}", dest_path.display()))?;
        }

        #[cfg(unix)]
        if let Ok(mode) = entry.header().mode()
            && (mode & 0o111) != 0
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&dest_path, fs::Permissions::from_mode(0o755));
        }
    }

    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalArchiveKind {
    SevenZip,
    Rar,
    Iso,
}

#[derive(Debug, Clone)]
enum ExternalExtractor {
    SevenZip(PathBuf),
    #[cfg(target_os = "windows")]
    Unrar(PathBuf),
    #[cfg(not(target_os = "windows"))]
    Unar(PathBuf),
    Tar(PathBuf),
}

pub fn classify_external_archive_entrypoint(path: &Path) -> Option<ExternalArchiveKind> {
    let lower = path.file_name()?.to_str()?.to_ascii_lowercase();

    if let Some(dot_idx) = lower.rfind(".7z.") {
        let suffix = &lower[dot_idx + 4..];
        if !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()) {
            return match suffix.parse::<u32>().ok() {
                Some(1) => Some(ExternalArchiveKind::SevenZip),
                _ => None,
            };
        }
    }

    if let Some(without_rar) = lower.strip_suffix(".rar") {
        if let Some(part_idx) = without_rar.rfind(".part") {
            let digits = &without_rar[part_idx + 5..];
            if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
                return match digits.parse::<u32>().ok() {
                    Some(1) => Some(ExternalArchiveKind::Rar),
                    _ => None,
                };
            }
        }
        return Some(ExternalArchiveKind::Rar);
    }

    if lower.ends_with(".7z") {
        return Some(ExternalArchiveKind::SevenZip);
    }

    if lower.ends_with(".iso") {
        return Some(ExternalArchiveKind::Iso);
    }

    None
}

pub fn filter_external_archive_entrypoints(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = paths
        .iter()
        .filter(|p| classify_external_archive_entrypoint(p).is_some())
        .cloned()
        .collect();
    out.sort();
    out
}

fn is_inside_staging_dir(root: &Path, path: &Path) -> bool {
    path.strip_prefix(root).ok().is_some_and(|rel| {
        rel.components().any(|c| {
            c.as_os_str()
                .to_str()
                .is_some_and(|s| s.eq_ignore_ascii_case(EXTRACT_STAGING_DIR_NAME))
        })
    })
}

fn collect_archive_volume_files(entrypoint: &Path) -> Vec<PathBuf> {
    let mut files = vec![entrypoint.to_path_buf()];
    let Some(parent) = entrypoint.parent() else {
        return files;
    };
    let Some(lower) = entrypoint
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_ascii_lowercase())
    else {
        return files;
    };

    let Ok(entries) = fs::read_dir(parent) else {
        return files;
    };

    if let Some(dot_idx) = lower.rfind(".7z.") {
        let prefix = &lower[..dot_idx + 4];
        let suffix = &lower[dot_idx + 4..];
        if !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p == entrypoint || !p.is_file() {
                    continue;
                }
                if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                    let cand = name.to_ascii_lowercase();
                    if let Some(rest) = cand.strip_prefix(prefix)
                        && !rest.is_empty()
                        && rest.bytes().all(|b| b.is_ascii_digit())
                    {
                        files.push(p);
                    }
                }
            }
            return files;
        }
    }

    if let Some(without_rar) = lower.strip_suffix(".rar") {
        if let Some(part_idx) = without_rar.rfind(".part") {
            let digits = &without_rar[part_idx + 5..];
            if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
                let prefix = &without_rar[..part_idx + 5];
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p == entrypoint || !p.is_file() {
                        continue;
                    }
                    if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                        let cand = name.to_ascii_lowercase();
                        if let Some(cand_no_rar) = cand.strip_suffix(".rar")
                            && let Some(cand_digits) = cand_no_rar.strip_prefix(prefix)
                            && !cand_digits.is_empty()
                            && cand_digits.bytes().all(|b| b.is_ascii_digit())
                        {
                            files.push(p);
                        }
                    }
                }
                return files;
            }
        }

        let old_prefix = format!("{without_rar}.r");
        for entry in entries.flatten() {
            let p = entry.path();
            if p == entrypoint || !p.is_file() {
                continue;
            }
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                let cand = name.to_ascii_lowercase();
                if let Some(rest) = cand.strip_prefix(&old_prefix)
                    && rest.len() == 2
                    && rest.bytes().all(|b| b.is_ascii_digit())
                {
                    files.push(p);
                }
            }
        }
    }

    files
}

fn find_executable_in_path(binary_name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(binary_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn discover_external_extractors(kind: ExternalArchiveKind) -> Vec<ExternalExtractor> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();

    let seven_zip_candidates = [
        find_executable_in_path("7z.exe"),
        Some(PathBuf::from(r"C:\Program Files\7-Zip\7z.exe")),
        Some(PathBuf::from(r"C:\Program Files (x86)\7-Zip\7z.exe")),
    ];
    for candidate in seven_zip_candidates.into_iter().flatten() {
        if candidate.is_file() && seen.insert(candidate.clone()) {
            found.push(ExternalExtractor::SevenZip(candidate));
            break;
        }
    }

    if kind == ExternalArchiveKind::Rar {
        let unrar_candidates = [
            find_executable_in_path("UnRAR.exe"),
            Some(PathBuf::from(r"C:\Program Files\WinRAR\UnRAR.exe")),
            Some(PathBuf::from(r"C:\Program Files (x86)\WinRAR\UnRAR.exe")),
        ];
        for candidate in unrar_candidates.into_iter().flatten() {
            if candidate.is_file() && seen.insert(candidate.clone()) {
                found.push(ExternalExtractor::Unrar(candidate));
                break;
            }
        }
    }

    let tar_candidates = [
        Some(PathBuf::from(r"C:\Windows\System32\tar.exe")),
        find_executable_in_path("tar.exe"),
    ];
    for candidate in tar_candidates.into_iter().flatten() {
        if candidate.is_file() && seen.insert(candidate.clone()) {
            found.push(ExternalExtractor::Tar(candidate));
            break;
        }
    }

    found
}

#[cfg(not(target_os = "windows"))]
fn discover_external_extractors(_kind: ExternalArchiveKind) -> Vec<ExternalExtractor> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();

    let seven_zz_candidates = [
        find_executable_in_path("7zz"),
        Some(PathBuf::from("/opt/homebrew/bin/7zz")),
        Some(PathBuf::from("/usr/local/bin/7zz")),
    ];
    for candidate in seven_zz_candidates.into_iter().flatten() {
        if candidate.is_file() && seen.insert(candidate.clone()) {
            found.push(ExternalExtractor::SevenZip(candidate));
            break;
        }
    }

    let seven_z_candidates = [
        find_executable_in_path("7z"),
        Some(PathBuf::from("/opt/homebrew/bin/7z")),
        Some(PathBuf::from("/usr/local/bin/7z")),
    ];
    for candidate in seven_z_candidates.into_iter().flatten() {
        if candidate.is_file() && seen.insert(candidate.clone()) {
            found.push(ExternalExtractor::SevenZip(candidate));
            break;
        }
    }

    let unar_candidates = [
        find_executable_in_path("unar"),
        Some(PathBuf::from("/opt/homebrew/bin/unar")),
        Some(PathBuf::from("/usr/local/bin/unar")),
    ];
    for candidate in unar_candidates.into_iter().flatten() {
        if candidate.is_file() && seen.insert(candidate.clone()) {
            found.push(ExternalExtractor::Unar(candidate));
            break;
        }
    }

    if let Some(candidate) = find_executable_in_path("bsdtar")
        && seen.insert(candidate.clone())
    {
        found.push(ExternalExtractor::Tar(candidate));
    }

    if let Some(candidate) = find_executable_in_path("tar")
        && seen.insert(candidate.clone())
    {
        found.push(ExternalExtractor::Tar(candidate));
    }

    found
}

fn wait_child_with_timeout(child: &mut Child, timeout: Duration) -> Result<ExitStatus, String> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("helper process timed out".to_string());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => return Err(format!("failed waiting for helper process: {e}")),
        }
    }
}

fn run_external_extractor(
    extractor: &ExternalExtractor,
    archive_path: &Path,
    staging_dir: &Path,
) -> Result<(), String> {
    let mut cmd = match extractor {
        ExternalExtractor::SevenZip(bin) => {
            let mut c = Command::new(bin);
            let mut out_arg = OsString::from("-o");
            out_arg.push(staging_dir.as_os_str());
            c.arg("x")
                .arg("-y")
                .arg("-aoa")
                .arg("-bd")
                .arg("-p")
                .arg(out_arg)
                .arg(archive_path);
            c
        }
        #[cfg(target_os = "windows")]
        ExternalExtractor::Unrar(bin) => {
            let mut c = Command::new(bin);
            let mut dest_arg = OsString::from(staging_dir.as_os_str());
            dest_arg.push(std::path::MAIN_SEPARATOR.to_string());
            c.arg("x")
                .arg("-y")
                .arg("-o+")
                .arg("-p-")
                .arg(archive_path)
                .arg(dest_arg);
            c
        }
        #[cfg(not(target_os = "windows"))]
        ExternalExtractor::Unar(bin) => {
            let mut c = Command::new(bin);
            c.arg("-f")
                .arg("-q")
                .arg("-D")
                .arg("-o")
                .arg(staging_dir)
                .arg(archive_path);
            c
        }
        ExternalExtractor::Tar(bin) => {
            let mut c = Command::new(bin);
            c.arg("-xf").arg(archive_path).arg("-C").arg(staging_dir);
            c
        }
    };

    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to spawn archive extractor: {e}"))?;
    let status = wait_child_with_timeout(&mut child, EXTERNAL_PROCESS_TIMEOUT)?;
    if !status.success() {
        return Err(format!(
            "archive extractor exited with status {:?}",
            status.code()
        ));
    }

    let has_entries = fs::read_dir(staging_dir)
        .map(|mut it| it.next().is_some())
        .unwrap_or(false);
    if !has_entries {
        return Err("archive extractor completed without extracting any files".to_string());
    }

    Ok(())
}

pub fn audit_and_move_extracted_tree(staging_dir: &Path, target_dir: &Path) -> Result<(), String> {
    let canonical_staging = fs::canonicalize(staging_dir)
        .map_err(|e| format!("failed to resolve staging directory {}: {e}", staging_dir.display()))?;
    let canonical_target = fs::canonicalize(target_dir)
        .map_err(|e| format!("failed to resolve target directory {}: {e}", target_dir.display()))?;

    let mut dirs_to_create: Vec<PathBuf> = Vec::new();
    let mut files_to_move: Vec<PathBuf> = Vec::new();
    let mut total_files = 0usize;
    let mut total_bytes = 0u64;

    let audit_result: Result<(), String> = (|| {
        for entry_res in WalkDir::new(&canonical_staging).follow_links(false) {
            let entry =
                entry_res.map_err(|e| format!("failed scanning extracted staging directory: {e}"))?;
            if entry.depth() == 0 {
                continue;
            }
            let entry_path = entry.path();
            let sym_meta = fs::symlink_metadata(entry_path).map_err(|e| {
                format!(
                    "failed inspecting extracted entry {}: {e}",
                    entry_path.display()
                )
            })?;
            if entry.path_is_symlink()
                || entry.file_type().is_symlink()
                || sym_meta.file_type().is_symlink()
            {
                return Err(format!(
                    "rejected symlink in extracted archive: {}",
                    entry_path.display()
                ));
            }

            let rel = entry_path.strip_prefix(&canonical_staging).map_err(|_| {
                format!(
                    "extracted entry escaped staging root: {}",
                    entry_path.display()
                )
            })?;
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            validate_safe_relative_path(&rel_str)
                .map_err(|e| format!("unsafe extracted archive path {rel_str}: {e}"))?;
            if rel
                .components()
                .any(|c| !matches!(c, Component::Normal(_)))
            {
                return Err(format!("unsafe extracted archive path rejected: {rel_str}"));
            }

            ensure_no_symlink_components(&canonical_target, rel)?;

            let canonical_entry = fs::canonicalize(entry_path).map_err(|e| {
                format!(
                    "failed resolving extracted entry {}: {e}",
                    entry_path.display()
                )
            })?;
            if !canonical_entry.starts_with(&canonical_staging) {
                return Err(format!(
                    "extracted entry resolved outside staging directory: {rel_str}"
                ));
            }

            if sym_meta.is_dir() {
                dirs_to_create.push(rel.to_path_buf());
            } else if sym_meta.is_file() {
                total_files += 1;
                if total_files > MAX_ARCHIVE_FILES {
                    return Err(format!(
                        "extracted archive exceeds maximum file count of {MAX_ARCHIVE_FILES}"
                    ));
                }
                total_bytes = total_bytes.saturating_add(sym_meta.len());
                if total_bytes > MAX_ARCHIVE_EXTRACTED_BYTES {
                    return Err(format!(
                        "extracted archive exceeded maximum allowed size of {MAX_ARCHIVE_EXTRACTED_BYTES} bytes"
                    ));
                }
                files_to_move.push(rel.to_path_buf());
            } else {
                return Err(format!(
                    "rejected special file in extracted archive: {rel_str}"
                ));
            }
        }
        Ok(())
    })();

    if let Err(err) = audit_result {
        let _ = fs::remove_dir_all(&canonical_staging);
        return Err(err);
    }

    for rel_dir in dirs_to_create {
        let dst = canonical_target.join(&rel_dir);
        if let Ok(meta) = fs::symlink_metadata(&dst)
            && meta.file_type().is_symlink()
        {
            let _ = fs::remove_dir_all(&canonical_staging);
            return Err(format!(
                "refusing to write into symlink directory: {}",
                dst.display()
            ));
        }
        if let Err(err) = fs::create_dir_all(&dst) {
            let _ = fs::remove_dir_all(&canonical_staging);
            return Err(format!("failed creating directory {}: {err}", dst.display()));
        }
    }

    for rel_file in files_to_move {
        let src = canonical_staging.join(&rel_file);
        let dst = canonical_target.join(&rel_file);
        if let Some(parent) = dst.parent() {
            if let Err(err) = fs::create_dir_all(parent) {
                let _ = fs::remove_dir_all(&canonical_staging);
                return Err(format!(
                    "failed creating parent directory {}: {err}",
                    parent.display()
                ));
            }
            let canonical_parent = match fs::canonicalize(parent) {
                Ok(p) => p,
                Err(err) => {
                    let _ = fs::remove_dir_all(&canonical_staging);
                    return Err(format!(
                        "failed resolving parent directory {}: {err}",
                        parent.display()
                    ));
                }
            };
            if !canonical_parent.starts_with(&canonical_target) {
                let _ = fs::remove_dir_all(&canonical_staging);
                return Err(format!(
                    "extracted file destination escaped target directory: {}",
                    dst.display()
                ));
            }
        }

        if let Ok(meta) = fs::symlink_metadata(&dst) {
            if meta.file_type().is_symlink() {
                let _ = fs::remove_dir_all(&canonical_staging);
                return Err(format!(
                    "refusing to overwrite symlink destination: {}",
                    dst.display()
                ));
            }
            if meta.is_file() {
                let _ = fs::remove_file(&dst);
            }
        }

        if fs::rename(&src, &dst).is_err() {
            if let Err(err) = fs::copy(&src, &dst) {
                let _ = fs::remove_dir_all(&canonical_staging);
                return Err(format!(
                    "failed moving extracted file {} to {}: {err}",
                    src.display(),
                    dst.display()
                ));
            }
            let _ = fs::remove_file(&src);
        }
    }

    let _ = fs::remove_dir_all(&canonical_staging);
    Ok(())
}

pub fn extract_external_archives_in_dir(dir: &Path) -> Result<usize, String> {
    if !dir.is_dir() {
        return Err(format!("install directory does not exist: {}", dir.display()));
    }

    let existing = detect_best_game_executable(dir, "");
    if existing.relative_path.is_some() && !existing.is_installer {
        return Ok(0);
    }

    let mut all_files: Vec<PathBuf> = Vec::new();
    for entry in WalkDir::new(dir)
        .max_depth(2)
        .follow_links(false)
        .into_iter()
        .flatten()
    {
        if entry.path_is_symlink() || entry.file_type().is_symlink() || !entry.file_type().is_file()
        {
            continue;
        }
        if is_inside_staging_dir(dir, entry.path()) {
            continue;
        }
        all_files.push(entry.path().to_path_buf());
    }

    let entrypoints = filter_external_archive_entrypoints(&all_files);
    if entrypoints.is_empty() {
        return Ok(0);
    }

    let canonical_root = fs::canonicalize(dir)
        .map_err(|e| format!("failed to resolve install directory {}: {e}", dir.display()))?;
    let staging_dir = canonical_root.join(EXTRACT_STAGING_DIR_NAME);

    let mut extracted_archives = 0usize;

    for archive_path in entrypoints {
        let Some(kind) = classify_external_archive_entrypoint(&archive_path) else {
            continue;
        };
        let extractors = discover_external_extractors(kind);
        if extractors.is_empty() {
            if existing.relative_path.is_some() {
                warn!(
                    archive = %archive_path.display(),
                    "skipping external archive because no system extractor is installed"
                );
                continue;
            }
            return Err(format!(
                "no supported archive extractor found for {}; install 7-Zip or WinRAR",
                archive_path.display()
            ));
        }

        let mut last_err = String::new();
        let mut extracted_ok = false;
        for extractor in &extractors {
            let _ = fs::remove_dir_all(&staging_dir);
            fs::create_dir_all(&staging_dir).map_err(|e| {
                format!(
                    "failed to create extraction staging directory {}: {e}",
                    staging_dir.display()
                )
            })?;
            match run_external_extractor(extractor, &archive_path, &staging_dir) {
                Ok(()) => {
                    extracted_ok = true;
                    break;
                }
                Err(err) => {
                    last_err = err;
                    let _ = fs::remove_dir_all(&staging_dir);
                }
            }
        }

        if !extracted_ok {
            let _ = fs::remove_dir_all(&staging_dir);
            if existing.relative_path.is_some() {
                warn!(
                    archive = %archive_path.display(),
                    error = %last_err,
                    "external archive extraction failed while installer already exists"
                );
                continue;
            }
            return Err(format!(
                "failed to extract archive {}: {last_err}",
                archive_path.display()
            ));
        }

        audit_and_move_extracted_tree(&staging_dir, &canonical_root)?;

        for volume_path in collect_archive_volume_files(&archive_path) {
            if volume_path.is_file() {
                fs::remove_file(&volume_path).map_err(|e| {
                    format!(
                        "failed to remove extracted archive volume {}: {e}",
                        volume_path.display()
                    )
                })?;
            }
        }

        extracted_archives += 1;
    }

    Ok(extracted_archives)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SfxArchiveKind {
    SevenZip,
    WinRar,
}

fn contains_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    let first = needle[0];
    let last_start = haystack.len() - needle.len();
    let mut i = 0;
    while i <= last_start {
        if haystack[i] == first && &haystack[i..i + needle.len()] == needle {
            return true;
        }
        i += 1;
    }
    false
}

fn read_bounded(file: &mut File, limit: usize) -> std::io::Result<Vec<u8>> {
    let mut buf = Vec::with_capacity(limit.min(256 * 1024));
    let mut limited = file.take(limit as u64);
    limited.read_to_end(&mut buf)?;
    Ok(buf)
}

pub fn detect_sfx_kind(exe_path: &Path) -> Option<SfxArchiveKind> {
    if !exe_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    {
        return None;
    }
    let mut file = File::open(exe_path).ok()?;
    let meta = file.metadata().ok()?;
    let file_len = meta.len();
    if file_len == 0 {
        return None;
    }
    let probe_len = file_len.min(SFX_PROBE_BYTES as u64) as usize;
    let head = read_bounded(&mut file, probe_len).ok()?;
    if contains_subslice(&head, SEVEN_ZIP_SFX_MAGIC) {
        Some(SfxArchiveKind::SevenZip)
    } else if contains_subslice(&head, WINRAR_SFX_MAGIC) {
        Some(SfxArchiveKind::WinRar)
    } else {
        None
    }
}

pub fn extract_sfx_executables_in_dir(dir: &Path, title_hint: &str) -> Result<usize, String> {
    if !dir.is_dir() {
        return Err(format!("install directory does not exist: {}", dir.display()));
    }

    let existing = detect_best_game_executable(dir, title_hint);
    if existing.relative_path.is_some() && !existing.is_installer {
        return Ok(0);
    }

    let mut sfx_candidates: Vec<(PathBuf, SfxArchiveKind)> = Vec::new();
    for entry in WalkDir::new(dir)
        .max_depth(2)
        .follow_links(false)
        .into_iter()
        .flatten()
    {
        if entry.path_is_symlink() || entry.file_type().is_symlink() || !entry.file_type().is_file()
        {
            continue;
        }
        if is_inside_staging_dir(dir, entry.path()) {
            continue;
        }
        let path = entry.path();
        if let Some(sfx_kind) = detect_sfx_kind(path) {
            sfx_candidates.push((path.to_path_buf(), sfx_kind));
        }
    }

    if sfx_candidates.is_empty() {
        return Ok(0);
    }
    sfx_candidates.sort_by(|a, b| a.0.cmp(&b.0));

    let canonical_root = fs::canonicalize(dir)
        .map_err(|e| format!("failed to resolve install directory {}: {e}", dir.display()))?;
    let staging_dir = canonical_root.join(EXTRACT_STAGING_DIR_NAME);

    let mut extracted_count = 0usize;

    for (sfx_path, sfx_kind) in sfx_candidates {
        let ext_kind = match sfx_kind {
            SfxArchiveKind::SevenZip => ExternalArchiveKind::SevenZip,
            SfxArchiveKind::WinRar => ExternalArchiveKind::Rar,
        };
        let extractors: Vec<ExternalExtractor> = discover_external_extractors(ext_kind)
            .into_iter()
            .filter(|e| !matches!(e, ExternalExtractor::Tar(_)))
            .collect();
        if extractors.is_empty() {
            warn!(
                sfx = %sfx_path.display(),
                "skipping SFX extraction because no compatible extractor is installed"
            );
            continue;
        }

        let mut last_err = String::new();
        let mut extracted_ok = false;
        for extractor in &extractors {
            let _ = fs::remove_dir_all(&staging_dir);
            fs::create_dir_all(&staging_dir).map_err(|e| {
                format!(
                    "failed to create extraction staging directory {}: {e}",
                    staging_dir.display()
                )
            })?;
            match run_external_extractor(extractor, &sfx_path, &staging_dir) {
                Ok(()) => {
                    extracted_ok = true;
                    break;
                }
                Err(err) => {
                    last_err = err;
                    let _ = fs::remove_dir_all(&staging_dir);
                }
            }
        }

        if !extracted_ok {
            let _ = fs::remove_dir_all(&staging_dir);
            warn!(
                sfx = %sfx_path.display(),
                error = %last_err,
                "SFX executable extraction did not succeed"
            );
            continue;
        }

        audit_and_move_extracted_tree(&staging_dir, &canonical_root)?;
        if sfx_path.is_file() {
            fs::remove_file(&sfx_path).map_err(|e| {
                format!(
                    "failed to remove extracted SFX archive {}: {e}",
                    sfx_path.display()
                )
            })?;
        }
        extracted_count += 1;
    }

    Ok(extracted_count)
}

pub fn extract_all_archives_in_dir(dir: &Path, title_hint: &str) -> Result<usize, String> {
    let mut total = 0usize;
    for _ in 0..2 {
        let existing = detect_best_game_executable(dir, title_hint);
        if existing.relative_path.is_some() && !existing.is_installer {
            break;
        }
        let mut pass_extracted = 0usize;
        pass_extracted += extract_zip_archives_in_dir(dir)?;
        pass_extracted += extract_tar_archives_in_dir(dir)?;
        pass_extracted += extract_external_archives_in_dir(dir)?;
        pass_extracted += extract_sfx_executables_in_dir(dir, title_hint)?;
        total += pass_extracted;
        if pass_extracted == 0 {
            break;
        }
    }
    Ok(total)
}

#[cfg(any(target_os = "windows", test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SilentInstallerKind {
    InnoSetup,
    Nsis,
    Msi,
    InstallShield,
    Unknown,
}

#[cfg(any(target_os = "windows", test))]
fn detect_silent_marker_in_slice(slice: &[u8]) -> SilentInstallerKind {
    if contains_subslice(slice, b"Inno Setup Setup Data")
        || contains_subslice(slice, b"JR.Inno.Setup")
        || contains_subslice(slice, b"Inno Setup Messages")
        || contains_subslice(slice, b"InnoSetupLdrWindow")
    {
        return SilentInstallerKind::InnoSetup;
    }
    if contains_subslice(slice, b"NullsoftInst") || contains_subslice(slice, b"Nullsoft.NSIS") {
        return SilentInstallerKind::Nsis;
    }
    if contains_subslice(slice, b"InstallShield")
        || contains_subslice(slice, b"ISSetup.dll")
        || contains_subslice(slice, b"InstallShield Wizard")
    {
        return SilentInstallerKind::InstallShield;
    }
    SilentInstallerKind::Unknown
}

#[cfg(any(target_os = "windows", test))]
fn has_sibling_inno_repack_files(exe_path: &Path) -> bool {
    let Some(parent) = exe_path.parent() else {
        return false;
    };
    let exe_name = exe_path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let is_setup_exe = exe_name.starts_with("setup") && exe_name.ends_with(".exe");

    let Ok(entries) = fs::read_dir(parent) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path == exe_path || !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "setup-1.bin" | "setup-1a.bin" | "fg-01.bin" | "data1.bin" | "data-1.bin"
        ) || lower.starts_with("goggame-")
        {
            return true;
        }
        if is_setup_exe && lower.ends_with(".bin") {
            return true;
        }
    }
    false
}

#[cfg(any(target_os = "windows", test))]
pub fn detect_silent_installer_kind(exe_path: &Path) -> SilentInstallerKind {
    if !exe_path.is_file() {
        return SilentInstallerKind::Unknown;
    }
    if exe_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("msi"))
    {
        return SilentInstallerKind::Msi;
    }

    let Ok(mut file) = File::open(exe_path) else {
        return SilentInstallerKind::Unknown;
    };
    let Ok(meta) = file.metadata() else {
        return SilentInstallerKind::Unknown;
    };
    let file_len = meta.len();
    if file_len > 0 {
        let head_len = file_len.min(SILENT_PROBE_HEAD_BYTES as u64) as usize;
        if let Ok(head) = read_bounded(&mut file, head_len) {
            let head_kind = detect_silent_marker_in_slice(&head);
            if head_kind != SilentInstallerKind::Unknown {
                return head_kind;
            }
        }

        if file_len > head_len as u64 {
            let overlap = 64u64;
            let tail_start = file_len
                .saturating_sub(SILENT_PROBE_TAIL_BYTES as u64)
                .max((head_len as u64).saturating_sub(overlap));
            if file.seek(SeekFrom::Start(tail_start)).is_ok()
                && let Ok(tail) =
                    read_bounded(&mut file, SILENT_PROBE_TAIL_BYTES + overlap as usize)
            {
                let tail_kind = detect_silent_marker_in_slice(&tail);
                if tail_kind != SilentInstallerKind::Unknown {
                    return tail_kind;
                }
            }
        }
    }

    if has_sibling_inno_repack_files(exe_path) {
        return SilentInstallerKind::InnoSetup;
    }

    SilentInstallerKind::Unknown
}

#[cfg(any(target_os = "windows", test))]
pub fn cleanup_installer_files_after_silent_install(
    install_dir: &Path,
    target: &Path,
    inner_rel_exe: &str,
) -> Result<DetectedExecutable, String> {
    let normalized_inner = inner_rel_exe.replace('\\', "/");
    validate_safe_relative_path(&normalized_inner)
        .map_err(|e| format!("unsafe inner executable path {normalized_inner}: {e}"))?;
    if is_installer_executable(&normalized_inner) {
        return Err(format!(
            "refusing cleanup for installer executable {normalized_inner}"
        ));
    }

    let canonical_install = fs::canonicalize(install_dir).map_err(|e| {
        format!(
            "failed to resolve install directory {}: {e}",
            install_dir.display()
        )
    })?;
    let canonical_target = fs::canonicalize(target).map_err(|e| {
        format!(
            "failed to resolve silent install target {}: {e}",
            target.display()
        )
    })?;

    if canonical_target.parent() != Some(canonical_install.as_path()) {
        return Err("silent install target is not a direct child of install directory".to_string());
    }
    if !canonical_target.join(&normalized_inner).is_file() {
        return Err(format!(
            "verified game executable missing from silent install target: {normalized_inner}"
        ));
    }

    let target_dir_name = canonical_target
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "invalid silent install target directory name".to_string())?
        .to_string();

    let mut entries_to_remove: Vec<PathBuf> = Vec::new();
    for entry_res in fs::read_dir(&canonical_install)
        .map_err(|e| format!("failed listing install directory: {e}"))?
    {
        let entry = entry_res.map_err(|e| format!("failed reading install dir entry: {e}"))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.eq_ignore_ascii_case(&target_dir_name)
            || name.to_ascii_lowercase().starts_with(".peerdeck-")
        {
            continue;
        }
        entries_to_remove.push(entry.path());
    }

    for path in entries_to_remove {
        let meta = fs::symlink_metadata(&path).map_err(|e| {
            format!(
                "failed inspecting installer artifact {}: {e}",
                path.display()
            )
        })?;
        if meta.file_type().is_symlink() || meta.is_file() {
            fs::remove_file(&path).map_err(|e| {
                format!(
                    "failed removing installer artifact {}: {e}",
                    path.display()
                )
            })?;
        } else if meta.is_dir() {
            fs::remove_dir_all(&path).map_err(|e| {
                format!(
                    "failed removing installer directory {}: {e}",
                    path.display()
                )
            })?;
        }
    }

    let mut target_entries: Vec<(OsString, PathBuf)> = Vec::new();
    for entry_res in fs::read_dir(&canonical_target)
        .map_err(|e| format!("failed listing silent install target: {e}"))?
    {
        let entry = entry_res.map_err(|e| format!("failed reading target entry: {e}"))?;
        target_entries.push((entry.file_name(), entry.path()));
    }
    target_entries.sort_by(|a, b| a.0.cmp(&b.0));

    for (name, src) in target_entries {
        let dst = canonical_install.join(&name);
        if let Ok(existing_meta) = fs::symlink_metadata(&dst) {
            if existing_meta.file_type().is_symlink() {
                return Err(format!(
                    "refusing to overwrite symlink destination {}",
                    dst.display()
                ));
            }
            if name
                .to_string_lossy()
                .to_ascii_lowercase()
                .starts_with(".peerdeck-")
            {
                continue;
            }
            if existing_meta.is_file() {
                let _ = fs::remove_file(&dst);
            }
        }
        if let Err(rename_err) = fs::rename(&src, &dst) {
            let src_meta = fs::symlink_metadata(&src).map_err(|e| {
                format!(
                    "failed inspecting installed entry {} after rename error ({rename_err}): {e}",
                    src.display()
                )
            })?;
            if src_meta.is_file() {
                fs::copy(&src, &dst).map_err(|e| {
                    format!(
                        "failed copying installed file {} to {}: {e}",
                        src.display(),
                        dst.display()
                    )
                })?;
                let _ = fs::remove_file(&src);
            } else {
                return Err(format!(
                    "failed moving installed entry {} to {}: {rename_err}",
                    src.display(),
                    dst.display()
                ));
            }
        }
    }

    let _ = fs::remove_dir(&canonical_target);

    let new_exe_path = canonical_install.join(&normalized_inner);
    if new_exe_path.is_file() && validate_safe_relative_path(&normalized_inner).is_ok() {
        Ok(DetectedExecutable {
            relative_path: Some(normalized_inner),
            is_installer: false,
        })
    } else {
        Err(format!(
            "game executable not found at root after cleanup: {normalized_inner}"
        ))
    }
}

#[cfg(target_os = "windows")]
fn maybe_run_silent_repack_installer(
    install_dir: &Path,
    rel_exe: &str,
    title_hint: &str,
    cleanup_installer_files: bool,
) -> Option<DetectedExecutable> {
    let full_exe = install_dir.join(rel_exe);
    if !full_exe.is_file() {
        return None;
    }
    let kind = detect_silent_installer_kind(&full_exe);
    if kind == SilentInstallerKind::Unknown {
        return None;
    }

    let target = install_dir.join("installed");
    if let Err(err) = fs::create_dir_all(&target) {
        warn!(error = %err, "failed to create silent install target directory");
        return None;
    }

    use std::os::windows::process::CommandExt;
    let mut cmd = match kind {
        SilentInstallerKind::InnoSetup => {
            let mut c = Command::new(&full_exe);
            let mut dir_arg = OsString::from("/DIR=");
            dir_arg.push(target.as_os_str());
            c.args([
                "/VERYSILENT",
                "/SUPPRESSMSGBOXES",
                "/NORESTART",
                "/SP-",
                "/NOCANCEL",
            ])
            .arg(dir_arg);
            c
        }
        SilentInstallerKind::Nsis => {
            let target_str = target.to_string_lossy();
            if target_str.contains('"')
                || target_str.contains('\r')
                || target_str.contains('\n')
                || target_str.contains('\0')
            {
                return None;
            }
            let mut c = Command::new(&full_exe);
            c.arg("/S");
            c.raw_arg(format!("/D={target_str}"));
            c
        }
        SilentInstallerKind::Msi => {
            let mut c = Command::new("msiexec.exe");
            let mut target_dir_arg = OsString::from("TARGETDIR=");
            target_dir_arg.push(target.as_os_str());
            let mut install_dir_arg = OsString::from("INSTALLDIR=");
            install_dir_arg.push(target.as_os_str());
            c.arg("/i")
                .arg(&full_exe)
                .arg("/qn")
                .arg("/norestart")
                .arg(target_dir_arg)
                .arg(install_dir_arg);
            c
        }
        SilentInstallerKind::InstallShield => {
            let target_str = target.to_string_lossy();
            if target_str.contains('"')
                || target_str.contains('\r')
                || target_str.contains('\n')
                || target_str.contains('\0')
            {
                return None;
            }
            let mut c = Command::new(&full_exe);
            c.arg("/s");
            c.raw_arg(format!("/v\"/qn /norestart INSTALLDIR=\\\"{target_str}\\\"\""));
            c
        }
        SilentInstallerKind::Unknown => return None,
    };

    cmd.current_dir(full_exe.parent().unwrap_or(install_dir))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) => {
            warn!(error = %err, exe = %full_exe.display(), "failed to spawn silent installer");
            return None;
        }
    };

    match wait_child_with_timeout(&mut child, EXTERNAL_PROCESS_TIMEOUT) {
        Ok(status) if status.success() => {
            let installed_detected = detect_best_game_executable(&target, title_hint);
            if !installed_detected.is_installer
                && let Some(inner_rel) = installed_detected.relative_path
            {
                let normalized_inner = inner_rel.replace('\\', "/");
                let combined = format!("installed/{normalized_inner}");
                if validate_safe_relative_path(&combined).is_ok()
                    && install_dir.join(&combined).is_file()
                {
                    let final_detected = if cleanup_installer_files {
                        match cleanup_installer_files_after_silent_install(
                            install_dir,
                            &target,
                            &normalized_inner,
                        ) {
                            Ok(cleaned) => cleaned,
                            Err(err) => {
                                warn!(
                                    installer = %rel_exe,
                                    error = %err,
                                    "installer bloat cleanup skipped; keeping available game executable path"
                                );
                                if install_dir.join(&normalized_inner).is_file()
                                    && validate_safe_relative_path(&normalized_inner).is_ok()
                                {
                                    DetectedExecutable {
                                        relative_path: Some(normalized_inner),
                                        is_installer: false,
                                    }
                                } else {
                                    DetectedExecutable {
                                        relative_path: Some(combined),
                                        is_installer: false,
                                    }
                                }
                            }
                        }
                    } else {
                        DetectedExecutable {
                            relative_path: Some(combined),
                            is_installer: false,
                        }
                    };
                    info!(
                        installer = %rel_exe,
                        executable = ?final_detected.relative_path,
                        "silent repack installation completed"
                    );
                    return Some(final_detected);
                }
            }
            warn!(
                installer = %rel_exe,
                "silent installer finished without producing a game executable"
            );
            None
        }
        Ok(status) => {
            warn!(
                installer = %rel_exe,
                code = ?status.code(),
                "silent installer exited with non-zero status"
            );
            None
        }
        Err(err) => {
            warn!(
                installer = %rel_exe,
                error = %err,
                "silent installer failed or timed out"
            );
            None
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn maybe_run_silent_repack_installer(
    _install_dir: &Path,
    _rel_exe: &str,
    _title_hint: &str,
    _cleanup_installer_files: bool,
) -> Option<DetectedExecutable> {
    None
}

pub fn compute_working_dir_for_executable(rel_executable: &str) -> String {
    let normalized = rel_executable.trim().replace('\\', "/");
    let mut trimmed = normalized.as_str();
    while let Some(rest) = trimmed.strip_prefix("./") {
        trimmed = rest;
    }
    match trimmed.rsplit_once('/') {
        Some((parent, _)) => {
            let clean_parent = parent.trim_end_matches('/');
            if !clean_parent.is_empty() && validate_safe_relative_path(clean_parent).is_ok() {
                clean_parent.to_string()
            } else {
                ".".to_string()
            }
        }
        None => ".".to_string(),
    }
}

fn measure_directory_size(dir: &Path) -> u64 {
    let mut total = 0u64;
    for entry in WalkDir::new(dir).follow_links(false).into_iter().flatten() {
        if entry.file_type().is_file()
            && let Ok(meta) = entry.metadata()
        {
            total = total.saturating_add(meta.len());
        }
    }
    total
}

pub async fn finalize_external_download(
    app: &AppHandle,
    state: &AppState,
    download_id: &str,
    record: &DownloadRecord,
    ext_meta: Option<ExternalDownloadRecord>,
    is_bittorrent: bool,
) {
    {
        let mut guard = state.downloads.write().await;
        if let Some(tracked) = guard.get_mut(download_id) {
            tracked.finalizing = true;
            tracked.record.state = "installing".to_string();
            tracked.record.progress_percent = 100.0;
            tracked.download_speed_bps = 0;
            tracked.record.updated_at = Utc::now();
            let _ = state.store.upsert_download(&tracked.record);
        }
    }
    let installing_views = state.build_download_views().await;
    emit_if_window_exists(app, "downloads-updated", installing_views);

    let seed_after_download_initial = state.settings.read().await.seed_after_download;
    let cleanup_installer_files = !is_bittorrent || !seed_after_download_initial;
    if is_bittorrent
        && !seed_after_download_initial
        && let Some(engine) = state.engine.lock().await.clone()
    {
        let _ = engine.pause(&record.infohash).await;
    }

    let install_dir = PathBuf::from(&record.install_path);
    let title_hint = record.title.clone();
    let prep_dir = install_dir.clone();

    let prep_result = tokio::task::spawn_blocking(move || {
        let extracted = extract_all_archives_in_dir(&prep_dir, &title_hint)?;
        let mut detected = detect_best_game_executable(&prep_dir, &title_hint);
        if detected.is_installer
            && let Some(ref rel_exe) = detected.relative_path
            && let Some(silent_detected) = maybe_run_silent_repack_installer(
                &prep_dir,
                rel_exe,
                &title_hint,
                cleanup_installer_files,
            )
        {
            detected = silent_detected;
        }
        let measured_size = measure_directory_size(&prep_dir);
        Ok::<(usize, DetectedExecutable, u64), String>((extracted, detected, measured_size))
    })
    .await;

    let (extracted_count, detected, measured_size) = match prep_result {
        Ok(Ok(val)) => val,
        Ok(Err(err_msg)) => {
            mark_download_error(app, state, download_id, err_msg).await;
            return;
        }
        Err(err) => {
            mark_download_error(
                app,
                state,
                download_id,
                format!("post-download task failed: {err}"),
            )
            .await;
            return;
        }
    };

    if extracted_count > 0 {
        info!(
            download_id = %download_id,
            extracted_count,
            "auto-extracted archive(s) in external game directory"
        );
    }

    if detected.is_installer || detected.relative_path.is_none() {
        let err_msg = if detected.is_installer {
            "Automatic setup could not complete for installer-only release (setup.exe). Use Switch Mirror to pick a Portable or Pre-installed build for 1-click play.".to_string()
        } else {
            "No playable game executable was found after extraction. Use Switch Mirror to choose another release.".to_string()
        };
        mark_download_error(app, state, download_id, err_msg).await;
        return;
    }

    let Some(executable) = detected.relative_path else {
        mark_download_error(
            app,
            state,
            download_id,
            "No playable game executable was found after extraction. Use Switch Mirror to choose another release.".to_string(),
        )
        .await;
        return;
    };

    let resolved_ext = match ext_meta {
        Some(meta) => Some(meta),
        None => {
            let ext_key = {
                let guard = state.downloads.read().await;
                guard
                    .get(download_id)
                    .and_then(|t| t.external_download_key.clone())
            };
            if let Some(key) = ext_key {
                state.store.get_external_download_by_key(&key).ok().flatten()
            } else {
                None
            }
        }
    };

    let norm_title = resolved_ext
        .as_ref()
        .map(|m| m.normalized_title.clone())
        .unwrap_or_else(|| normalize_game_title(&record.title));
    let cached_meta = state
        .store
        .get_cached_metadata(&norm_title)
        .ok()
        .flatten();

    let working_dir = compute_working_dir_for_executable(&executable);
    let final_size = if measured_size > 0 {
        measured_size
    } else {
        record.total_bytes
    };

    let cover_url = resolved_ext
        .as_ref()
        .and_then(|m| m.cover_url.clone())
        .or_else(|| cached_meta.as_ref().and_then(|c| c.cover_url.clone()));
    let hero_url = resolved_ext
        .as_ref()
        .and_then(|m| m.hero_url.clone())
        .or_else(|| cached_meta.as_ref().and_then(|c| c.hero_url.clone()));
    let summary = resolved_ext
        .as_ref()
        .and_then(|m| m.summary.clone())
        .or_else(|| cached_meta.as_ref().and_then(|c| c.summary.clone()))
        .unwrap_or_default();
    let genres = resolved_ext
        .as_ref()
        .map(|m| m.genres.clone())
        .filter(|g| !g.is_empty())
        .or_else(|| {
            cached_meta
                .as_ref()
                .map(|c| c.genres.clone())
                .filter(|g| !g.is_empty())
        })
        .unwrap_or_default();
    let steam_app_id = resolved_ext
        .as_ref()
        .and_then(|m| m.steam_app_id)
        .or_else(|| cached_meta.as_ref().and_then(|c| c.steam_app_id));

    let magnet_uri = resolved_ext
        .as_ref()
        .and_then(|m| m.uris.iter().find(|u| u.starts_with("magnet:?")).cloned());
    let web_seeds: Vec<String> = resolved_ext
        .as_ref()
        .map(|m| {
            m.uris
                .iter()
                .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
                .cloned()
                .collect()
        })
        .unwrap_or_default();

    let pending_update = state.take_pending_game_update(download_id);
    let effective_source_id = pending_update
        .as_ref()
        .map(|p| p.source_id.clone())
        .unwrap_or_else(|| record.source_id.clone());
    let effective_game_id = pending_update
        .as_ref()
        .map(|p| p.game_id.clone())
        .unwrap_or_else(|| record.game_id.clone());
    let effective_version = pending_update
        .as_ref()
        .map(|p| p.target_version.clone())
        .unwrap_or_else(|| record.version.clone());
    let effective_install_path = pending_update
        .as_ref()
        .map(|p| p.install_dir.clone())
        .unwrap_or_else(|| record.install_path.clone());

    let existing_installed = state
        .store
        .get_installed_game(&effective_source_id, &effective_game_id)
        .ok()
        .flatten();

    let display_title = if pending_update.is_some()
        && let Some(ref prev) = existing_installed
        && !prev.title.trim().is_empty()
    {
        prev.title.clone()
    } else {
        cached_meta
            .as_ref()
            .map(|c| c.resolved_title.clone())
            .filter(|t| !t.trim().is_empty())
            .or_else(|| resolved_ext.as_ref().map(|m| m.clean_title.clone()))
            .unwrap_or_else(|| record.title.clone())
    };

    let manifest = ManifestDocument {
        payload: ManifestPayload {
            schema_version: SCHEMA_VERSION,
            source_id: effective_source_id.clone(),
            game_id: effective_game_id.clone(),
            title: display_title.clone(),
            version: effective_version.clone(),
            platform: record.platform.clone(),
            release_date: Utc::now(),
            metadata: GameMetadata {
                summary,
                genres,
                license: "External".to_string(),
                external_ids: ExternalIds {
                    igdb: None,
                    steam: steam_app_id,
                },
                cover_url,
                hero_url,
                logo_url: None,
            },
            distribution: DistributionInfo {
                protocol: "external".to_string(),
                infohash_v1: Some(record.infohash.clone()),
                infohash_v2: None,
                torrent_url: None,
                magnet_uri,
                iroh_node_id: None,
                web_seeds,
                total_size_bytes: final_size,
                critical_files: Vec::new(),
                files_manifest: Vec::new(),
            },
            launch: LaunchConfig {
                executable,
                args: Vec::new(),
                working_dir,
                env: BTreeMap::new(),
                prerequisites: Vec::new(),
                linux_compat: None,
                save_paths: Vec::new(),
            },
            mods: Vec::new(),
        },
        attestations: Vec::new(),
    };

    if let Err(err) = state.store.save_manifest(&manifest) {
        error!(error = %err, "failed to save synthesized external manifest");
    }

    let was_installed = existing_installed.is_some();
    let installed_rec = InstalledGameRecord {
        source_id: effective_source_id,
        game_id: effective_game_id,
        version: effective_version,
        platform: record.platform.clone(),
        title: display_title,
        install_path: effective_install_path,
        size_bytes: final_size,
        playtime_seconds: existing_installed
            .as_ref()
            .map(|g| g.playtime_seconds)
            .unwrap_or(0),
        last_played_at: existing_installed.and_then(|g| g.last_played_at),
        installed_at: Utc::now(),
    };

    let mut library_changed = false;
    if let Err(err) = state.store.upsert_installed_game(&installed_rec) {
        error!(error = %err, "failed to persist external installed game");
    } else {
        library_changed = true;
    }

    let seed_after_download = state.settings.read().await.seed_after_download;
    if is_bittorrent
        && !seed_after_download
        && let Some(engine) = state.engine.lock().await.clone()
    {
        let _ = engine.pause(&record.infohash).await;
    }

    {
        let mut guard = state.downloads.write().await;
        if let Some(tracked) = guard.get_mut(download_id) {
            tracked.finalizing = false;
            tracked.record.state = if is_bittorrent && seed_after_download {
                "seeding".to_string()
            } else {
                "completed".to_string()
            };
            tracked.record.progress_percent = 100.0;
            tracked.record.downloaded_bytes = final_size.max(tracked.record.downloaded_bytes);
            tracked.record.total_bytes = final_size.max(tracked.record.total_bytes);
            tracked.record.error_message = None;
            tracked.download_speed_bps = 0;
            if !is_bittorrent || !seed_after_download {
                tracked.upload_speed_bps = 0;
            }
            tracked.record.updated_at = Utc::now();
            let _ = state.store.upsert_download(&tracked.record);
        }
    }

    let dl_views = state.build_download_views().await;
    emit_if_window_exists(app, "downloads-updated", dl_views);
    if let Some(pending) = pending_update {
        state.complete_pending_game_update(app, pending).await;
    } else if library_changed {
        let (kind, detail) = if was_installed {
            ("game_updated", format!("Updated to {}", installed_rec.version))
        } else {
            ("game_installed", "Installed to library".to_string())
        };
        let _ = state.store.record_activity_event(
            kind,
            Some(&installed_rec.game_id),
            &installed_rec.title,
            &detail,
        );
        if let Ok(installed_views) = state.build_installed_views() {
            emit_if_window_exists(app, "library-updated", installed_views);
        }
    }
}

async fn mark_download_error(
    app: &AppHandle,
    state: &AppState,
    download_id: &str,
    err_msg: String,
) {
    {
        let mut guard = state.downloads.write().await;
        if let Some(tracked) = guard.get_mut(download_id) {
            tracked.finalizing = false;
            tracked.record.state = "error".to_string();
            tracked.record.error_message = Some(err_msg.clone());
            tracked.download_speed_bps = 0;
            tracked.upload_speed_bps = 0;
            tracked.peers = 0;
            tracked.record.updated_at = Utc::now();
            let _ = state.store.upsert_download(&tracked.record);
        }
    }
    let views = state.build_download_views().await;
    emit_if_window_exists(app, "downloads-updated", views);
    state
        .fail_pending_game_update(app, download_id, &err_msg)
        .await;
}

fn derive_safe_download_filename(url: &reqwest::Url) -> String {
    let raw_segment = url
        .path_segments()
        .and_then(|mut segs| segs.next_back())
        .unwrap_or("")
        .trim();
    let cleaned: String = raw_segment
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('.');
    if trimmed.is_empty()
        || trimmed.len() > 120
        || trimmed.contains("..")
        || validate_safe_relative_path(trimmed).is_err()
    {
        "download.zip".to_string()
    } else {
        trimmed.to_string()
    }
}

fn parse_total_from_content_range(header_value: &str) -> Option<u64> {
    let total_part = header_value.rsplit('/').next()?.trim();
    if total_part == "*" {
        return None;
    }
    total_part.parse::<u64>().ok()
}

pub async fn spawn_http_external_download(
    app: AppHandle,
    url: String,
    record: DownloadRecord,
    ext_meta: Option<ExternalDownloadRecord>,
) {
    let download_id = record.download_id.clone();
    let cancel_flag = Arc::new(AtomicBool::new(false));
    {
        let state = app.state::<AppState>();
        let mut cancels = state.iroh_cancels.write().await;
        if let Some(old) = cancels.insert(download_id.clone(), Arc::clone(&cancel_flag)) {
            old.store(true, Ordering::SeqCst);
        }
    }

    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let parsed_url = match validate_artwork_url(&url) {
            Ok(u) => u,
            Err(err) => {
                remove_cancel_flag(&state, &download_id, &cancel_flag).await;
                mark_download_error(&app, &state, &download_id, err).await;
                return;
            }
        };

        let install_dir = PathBuf::from(&record.install_path);
        if let Err(err) = tokio::fs::create_dir_all(&install_dir).await {
            remove_cancel_flag(&state, &download_id, &cancel_flag).await;
            mark_download_error(
                &app,
                &state,
                &download_id,
                format!("failed to create install directory: {err}"),
            )
            .await;
            return;
        }

        let filename = derive_safe_download_filename(&parsed_url);
        let dest_path = install_dir.join(&filename);
        let existing_len = tokio::fs::metadata(&dest_path)
            .await
            .map(|m| m.len())
            .unwrap_or(0);

        let redirect_policy = Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.error("too many redirects");
            }
            if let Err(msg) = validate_artwork_url(attempt.url().as_str()) {
                return attempt.error(msg);
            }
            attempt.follow()
        });
        let client = match reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(Duration::from_secs(15))
            .dns_resolver(Arc::new(SafePublicDnsResolver))
            .redirect(redirect_policy)
            .build()
        {
            Ok(c) => c,
            Err(err) => {
                remove_cancel_flag(&state, &download_id, &cancel_flag).await;
                mark_download_error(
                    &app,
                    &state,
                    &download_id,
                    format!("failed to build HTTP download client: {err}"),
                )
                .await;
                return;
            }
        };

        let mut req = client.get(parsed_url.clone());
        if existing_len > 0 {
            req = req.header(RANGE, format!("bytes={existing_len}-"));
        }

        let mut resp = match req.send().await {
            Ok(r) => r,
            Err(err) => {
                remove_cancel_flag(&state, &download_id, &cancel_flag).await;
                if cancel_flag.load(Ordering::SeqCst) {
                    mark_download_paused_if_present(&app, &state, &download_id).await;
                } else {
                    mark_download_error(
                        &app,
                        &state,
                        &download_id,
                        format!("direct HTTPS download request failed: {err}"),
                    )
                    .await;
                }
                return;
            }
        };

        if cancel_flag.load(Ordering::SeqCst) {
            remove_cancel_flag(&state, &download_id, &cancel_flag).await;
            mark_download_paused_if_present(&app, &state, &download_id).await;
            return;
        }

        if let Some(remote) = resp.remote_addr()
            && is_disallowed_ip(remote.ip())
        {
            remove_cancel_flag(&state, &download_id, &cancel_flag).await;
            mark_download_error(
                &app,
                &state,
                &download_id,
                "download host resolved to a disallowed address".to_string(),
            )
            .await;
            return;
        }

        let status = resp.status();
        if status == StatusCode::RANGE_NOT_SATISFIABLE && existing_len > 0 {
            if cancel_flag.load(Ordering::SeqCst) {
                remove_cancel_flag(&state, &download_id, &cancel_flag).await;
                mark_download_paused_if_present(&app, &state, &download_id).await;
                return;
            }
            remove_cancel_flag(&state, &download_id, &cancel_flag).await;
            let mut completed_record = record.clone();
            completed_record.downloaded_bytes = existing_len;
            completed_record.total_bytes = existing_len.max(record.total_bytes);
            finalize_external_download(
                &app,
                &state,
                &download_id,
                &completed_record,
                ext_meta,
                false,
            )
            .await;
            return;
        }

        if !status.is_success() {
            remove_cancel_flag(&state, &download_id, &cancel_flag).await;
            mark_download_error(
                &app,
                &state,
                &download_id,
                format!("direct HTTPS download returned HTTP {status}"),
            )
            .await;
            return;
        }

        let is_resume = status == StatusCode::PARTIAL_CONTENT && existing_len > 0;
        let mut downloaded_bytes = if is_resume { existing_len } else { 0 };
        let total_bytes = if is_resume {
            resp.headers()
                .get(CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(parse_total_from_content_range)
                .or_else(|| resp.content_length().map(|len| existing_len.saturating_add(len)))
                .unwrap_or(record.total_bytes)
        } else {
            resp.content_length().unwrap_or(record.total_bytes)
        };

        let mut file = match if is_resume {
            tokio::fs::OpenOptions::new()
                .append(true)
                .open(&dest_path)
                .await
        } else {
            tokio::fs::File::create(&dest_path).await
        } {
            Ok(f) => f,
            Err(err) => {
                remove_cancel_flag(&state, &download_id, &cancel_flag).await;
                mark_download_error(
                    &app,
                    &state,
                    &download_id,
                    format!("failed to open download file {}: {err}", dest_path.display()),
                )
                .await;
                return;
            }
        };

        let mut last_tick = Instant::now();
        let mut bytes_since_tick = 0u64;

        loop {
            if cancel_flag.load(Ordering::SeqCst) {
                let _ = file.flush().await;
                remove_cancel_flag(&state, &download_id, &cancel_flag).await;
                mark_download_paused_if_present(&app, &state, &download_id).await;
                return;
            }

            let chunk = match resp.chunk().await {
                Ok(Some(c)) => c,
                Ok(None) => break,
                Err(err) => {
                    let _ = file.flush().await;
                    remove_cancel_flag(&state, &download_id, &cancel_flag).await;
                    if cancel_flag.load(Ordering::SeqCst) {
                        mark_download_paused_if_present(&app, &state, &download_id).await;
                    } else {
                        mark_download_error(
                            &app,
                            &state,
                            &download_id,
                            format!("direct HTTPS stream failed: {err}"),
                        )
                        .await;
                    }
                    return;
                }
            };

            if cancel_flag.load(Ordering::SeqCst) {
                let _ = file.flush().await;
                remove_cancel_flag(&state, &download_id, &cancel_flag).await;
                mark_download_paused_if_present(&app, &state, &download_id).await;
                return;
            }

            if let Err(err) = file.write_all(&chunk).await {
                remove_cancel_flag(&state, &download_id, &cancel_flag).await;
                mark_download_error(
                    &app,
                    &state,
                    &download_id,
                    format!("failed writing download data: {err}"),
                )
                .await;
                return;
            }

            let chunk_len = chunk.len() as u64;
            downloaded_bytes = downloaded_bytes.saturating_add(chunk_len);
            bytes_since_tick = bytes_since_tick.saturating_add(chunk_len);

            let elapsed = last_tick.elapsed();
            if elapsed >= Duration::from_millis(250) {
                let secs = elapsed.as_secs_f64().max(0.001);
                let speed_bps = (bytes_since_tick as f64 / secs).round() as u64;
                let effective_total = total_bytes.max(downloaded_bytes);
                let pct = if effective_total > 0 {
                    ((downloaded_bytes as f64 / effective_total as f64) * 100.0).min(100.0)
                } else {
                    0.0
                };

                {
                    let mut guard = state.downloads.write().await;
                    if let Some(tracked) = guard.get_mut(&download_id)
                        && tracked.record.state == "downloading"
                    {
                        tracked.record.downloaded_bytes = downloaded_bytes;
                        tracked.record.total_bytes = effective_total;
                        tracked.record.progress_percent = pct;
                        tracked.download_speed_bps = speed_bps;
                        tracked.peers = 1;
                        tracked.connection_type = Some("http_seed".to_string());
                        tracked.record.updated_at = Utc::now();
                        let _ = state.store.upsert_download(&tracked.record);
                    }
                }
                let views = state.build_download_views().await;
                emit_if_window_exists(&app, "downloads-updated", views);

                last_tick = Instant::now();
                bytes_since_tick = 0;
            }
        }

        if let Err(err) = file.flush().await {
            warn!(download_id = %download_id, error = %err, "flush warning after HTTP download");
        }
        drop(file);

        if cancel_flag.load(Ordering::SeqCst) {
            remove_cancel_flag(&state, &download_id, &cancel_flag).await;
            mark_download_paused_if_present(&app, &state, &download_id).await;
            return;
        }
        remove_cancel_flag(&state, &download_id, &cancel_flag).await;

        let mut updated_record = record.clone();
        updated_record.downloaded_bytes = downloaded_bytes;
        updated_record.total_bytes = total_bytes.max(downloaded_bytes);
        finalize_external_download(
            &app,
            &state,
            &download_id,
            &updated_record,
            ext_meta,
            false,
        )
        .await;
    });
}

async fn remove_cancel_flag(
    state: &AppState,
    download_id: &str,
    expected: &Arc<AtomicBool>,
) {
    let mut cancels = state.iroh_cancels.write().await;
    if let Some(existing) = cancels.get(download_id)
        && Arc::ptr_eq(existing, expected)
    {
        cancels.remove(download_id);
    }
}

async fn mark_download_paused_if_present(app: &AppHandle, state: &AppState, download_id: &str) {
    let mut changed = false;
    {
        let mut guard = state.downloads.write().await;
        if let Some(tracked) = guard.get_mut(download_id) {
            tracked.record.state = "paused".to_string();
            tracked.download_speed_bps = 0;
            tracked.peers = 0;
            tracked.record.updated_at = Utc::now();
            let _ = state.store.upsert_download(&tracked.record);
            changed = true;
        }
    }
    if changed {
        let views = state.build_download_views().await;
        emit_if_window_exists(app, "downloads-updated", views);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::CompressionMethod;
    use zip::write::SimpleFileOptions;

    fn make_temp_dir(prefix: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "peerdeck-installer-test-{prefix}-{}",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn detect_best_game_executable_filters_helpers_and_picks_game() {
        let dir = make_temp_dir("detect-game");
        fs::write(dir.join("unins000.exe"), vec![0u8; 500_000]).unwrap();
        fs::write(dir.join("UnityCrashHandler64.exe"), vec![0u8; 400_000]).unwrap();
        fs::create_dir_all(dir.join("_CommonRedist")).unwrap();
        fs::write(
            dir.join("_CommonRedist").join("vcredist_x64.exe"),
            vec![0u8; 900_000],
        )
        .unwrap();
        fs::write(dir.join("setup.exe"), vec![0u8; 300_000]).unwrap();
        fs::write(dir.join("HollowKnight.exe"), vec![0u8; 150_000]).unwrap();

        let detected = detect_best_game_executable(&dir, "Hollow Knight");
        assert_eq!(detected.relative_path.as_deref(), Some("HollowKnight.exe"));
        assert!(!detected.is_installer);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn detect_best_game_executable_identifies_installer_when_no_game_binary() {
        let dir = make_temp_dir("detect-installer");
        fs::write(dir.join("unins000.exe"), vec![0u8; 100_000]).unwrap();
        fs::write(dir.join("vcredist_x64.exe"), vec![0u8; 200_000]).unwrap();
        fs::write(dir.join("setup.exe"), vec![0u8; 500_000]).unwrap();

        let detected = detect_best_game_executable(&dir, "Some Game");
        assert_eq!(detected.relative_path.as_deref(), Some("setup.exe"));
        assert!(detected.is_installer);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_zip_extracts_valid_archive_and_deletes_zip() {
        let dir = make_temp_dir("zip-valid");
        let zip_path = dir.join("bundle.zip");
        {
            let file = File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            writer.start_file("GameFolder/MyGame.exe", opts).unwrap();
            writer.write_all(b"MZ-fake-game-binary").unwrap();
            writer.start_file("GameFolder/readme.txt", opts).unwrap();
            writer.write_all(b"hello world").unwrap();
            writer.finish().unwrap();
        }

        let count = extract_zip_archives_in_dir(&dir).unwrap();
        assert_eq!(count, 1);
        assert!(!zip_path.exists());
        assert!(dir.join("GameFolder").join("MyGame.exe").is_file());
        assert_eq!(
            fs::read(dir.join("GameFolder").join("MyGame.exe")).unwrap(),
            b"MZ-fake-game-binary"
        );

        let detected = detect_best_game_executable(&dir, "My Game");
        assert_eq!(
            detected.relative_path.as_deref(),
            Some("GameFolder/MyGame.exe")
        );
        assert!(!detected.is_installer);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_zip_rejects_zip_slip_traversal() {
        let parent = make_temp_dir("zip-slip-parent");
        let target = parent.join("install");
        fs::create_dir_all(&target).unwrap();
        let zip_path = target.join("malicious.zip");
        {
            let file = File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            writer.start_file("../evil.exe", opts).unwrap();
            writer.write_all(b"evil").unwrap();
            writer.finish().unwrap();
        }

        let res = extract_zip_archives_in_dir(&target);
        assert!(res.is_err());
        assert!(!parent.join("evil.exe").exists());
        assert!(zip_path.exists());

        let _ = fs::remove_dir_all(&parent);
    }

    fn build_raw_tar_bytes(entries: &[(&str, u8, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        for (name, typeflag, payload) in entries {
            let mut header = [0u8; 512];
            let name_bytes = name.as_bytes();
            let copy_len = name_bytes.len().min(100);
            header[..copy_len].copy_from_slice(&name_bytes[..copy_len]);
            header[100..108].copy_from_slice(b"0000755\0");
            header[108..116].copy_from_slice(b"0000000\0");
            header[116..124].copy_from_slice(b"0000000\0");
            let size_octal = format!("{:011o}\0", payload.len());
            header[124..136].copy_from_slice(size_octal.as_bytes());
            header[136..148].copy_from_slice(b"00000000000\0");
            header[148..156].copy_from_slice(b"        ");
            header[156] = *typeflag;
            header[257..263].copy_from_slice(b"ustar\0");
            header[263..265].copy_from_slice(b"00");
            let chksum: u32 = header.iter().map(|b| *b as u32).sum();
            let chk_str = format!("{chksum:06o}\0 ");
            header[148..156].copy_from_slice(chk_str.as_bytes());
            out.extend_from_slice(&header);
            out.extend_from_slice(payload);
            let rem = payload.len() % 512;
            if rem != 0 {
                out.resize(out.len() + (512 - rem), 0);
            }
        }
        out.resize(out.len() + 1024, 0);
        out
    }

    fn write_gzip_file(path: &Path, raw: &[u8]) {
        use flate2::Compression;
        use flate2::write::GzEncoder;

        let file = File::create(path).unwrap();
        let mut enc = GzEncoder::new(file, Compression::default());
        enc.write_all(raw).unwrap();
        enc.finish().unwrap();
    }

    fn write_zstd_file(path: &Path, raw: &[u8]) {
        let file = File::create(path).unwrap();
        let mut enc = zstd::stream::write::Encoder::new(file, 1).unwrap();
        enc.write_all(raw).unwrap();
        enc.finish().unwrap();
    }

    #[test]
    fn extract_tar_gz_and_zst_valid_and_rejects_traversal() {
        let gz_dir = make_temp_dir("tar-gz-valid");
        let gz_path = gz_dir.join("game.tar.gz");
        let raw_valid = build_raw_tar_bytes(&[
            ("./GameDir/Bin/Play.exe", b'0', b"MZ-tar-gz-game"),
            ("./GameDir/readme.txt", b'0', b"tar gz ok"),
        ]);
        write_gzip_file(&gz_path, &raw_valid);

        let gz_count = extract_tar_archives_in_dir(&gz_dir).unwrap();
        assert_eq!(gz_count, 1);
        assert!(!gz_path.exists());
        assert_eq!(
            fs::read(gz_dir.join("GameDir").join("Bin").join("Play.exe")).unwrap(),
            b"MZ-tar-gz-game"
        );
        let _ = fs::remove_dir_all(&gz_dir);

        let zst_dir = make_temp_dir("tar-zst-valid");
        let zst_path = zst_dir.join("game.tar.zst");
        let raw_zst = build_raw_tar_bytes(&[("ZstGame/Hero.exe", b'0', b"MZ-tar-zst-game")]);
        write_zstd_file(&zst_path, &raw_zst);

        let zst_count = extract_tar_archives_in_dir(&zst_dir).unwrap();
        assert_eq!(zst_count, 1);
        assert!(!zst_path.exists());
        assert_eq!(
            fs::read(zst_dir.join("ZstGame").join("Hero.exe")).unwrap(),
            b"MZ-tar-zst-game"
        );
        let _ = fs::remove_dir_all(&zst_dir);

        let parent = make_temp_dir("tar-slip-parent");
        let target = parent.join("install");
        fs::create_dir_all(&target).unwrap();
        let malicious_gz = target.join("bad.tar.gz");
        let raw_evil = build_raw_tar_bytes(&[("../evil.exe", b'0', b"evil")]);
        write_gzip_file(&malicious_gz, &raw_evil);

        assert!(extract_tar_archives_in_dir(&target).is_err());
        assert!(!parent.join("evil.exe").exists());
        assert!(malicious_gz.exists());

        let _ = fs::remove_file(&malicious_gz);
        let malicious_zst = target.join("bad.tar.zst");
        write_zstd_file(&malicious_zst, &raw_evil);

        assert!(extract_tar_archives_in_dir(&target).is_err());
        assert!(!parent.join("evil.exe").exists());
        assert!(malicious_zst.exists());

        let _ = fs::remove_file(&malicious_zst);
        let symlink_tar = target.join("symlink.tgz");
        let raw_sym = build_raw_tar_bytes(&[("escape_link", b'2', b"")]);
        write_gzip_file(&symlink_tar, &raw_sym);
        assert!(extract_tar_archives_in_dir(&target).is_err());
        assert!(symlink_tar.exists());

        let _ = fs::remove_dir_all(&parent);
    }

    #[test]
    fn detect_silent_installer_kind_identifies_inno_nsis_and_unknown() {
        let dir = make_temp_dir("silent-detect");

        let inno_head = dir.join("inno_head.exe");
        let mut head_bytes = vec![0u8; 4096];
        head_bytes[512..533].copy_from_slice(b"Inno Setup Setup Data");
        fs::write(&inno_head, &head_bytes).unwrap();
        assert_eq!(
            detect_silent_installer_kind(&inno_head),
            SilentInstallerKind::InnoSetup
        );

        let inno_tail = dir.join("inno_tail.exe");
        {
            let mut f = File::create(&inno_tail).unwrap();
            let zero_block = vec![0u8; 1024 * 1024];
            for _ in 0..5 {
                f.write_all(&zero_block).unwrap();
            }
            f.write_all(b"padding-JR.Inno.Setup-footer").unwrap();
        }
        assert_eq!(
            detect_silent_installer_kind(&inno_tail),
            SilentInstallerKind::InnoSetup
        );

        let nsis_bin = dir.join("nsis_setup.exe");
        fs::write(&nsis_bin, b"MZ...header...NullsoftInst...payload").unwrap();
        assert_eq!(
            detect_silent_installer_kind(&nsis_bin),
            SilentInstallerKind::Nsis
        );

        let normal_bin = dir.join("normal_game.exe");
        fs::write(&normal_bin, b"MZ...ordinary-game-executable-bytes").unwrap();
        assert_eq!(
            detect_silent_installer_kind(&normal_bin),
            SilentInstallerKind::Unknown
        );

        assert_eq!(
            detect_silent_installer_kind(&dir.join("missing.exe")),
            SilentInstallerKind::Unknown
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn compute_working_dir_for_executable_handles_root_and_nested_paths() {
        assert_eq!(compute_working_dir_for_executable("Game.exe"), ".");
        assert_eq!(compute_working_dir_for_executable("./Game.exe"), ".");
        assert_eq!(
            compute_working_dir_for_executable("SubDir/Binaries/Win64/Game.exe"),
            "SubDir/Binaries/Win64"
        );
        assert_eq!(
            compute_working_dir_for_executable("SubDir\\Binaries\\Win64\\Game.exe"),
            "SubDir/Binaries/Win64"
        );
        assert_eq!(
            compute_working_dir_for_executable("../escape/Game.exe"),
            "."
        );
    }

    #[test]
    fn multipart_archive_filter_only_picks_first_volume() {
        let candidates = vec![
            PathBuf::from("/dl/foo.part1.rar"),
            PathBuf::from("/dl/foo.part2.rar"),
            PathBuf::from("/dl/foo.part10.rar"),
            PathBuf::from("/dl/alpha.part01.rar"),
            PathBuf::from("/dl/alpha.part02.rar"),
            PathBuf::from("/dl/bar.7z.001"),
            PathBuf::from("/dl/bar.7z.002"),
            PathBuf::from("/dl/bar.7z.003"),
            PathBuf::from("/dl/single.rar"),
            PathBuf::from("/dl/single.7z"),
            PathBuf::from("/dl/disc.iso"),
            PathBuf::from("/dl/notes.txt"),
            PathBuf::from("/dl/bundle.zip"),
        ];

        let filtered = filter_external_archive_entrypoints(&candidates);
        assert_eq!(
            filtered,
            vec![
                PathBuf::from("/dl/alpha.part01.rar"),
                PathBuf::from("/dl/bar.7z.001"),
                PathBuf::from("/dl/disc.iso"),
                PathBuf::from("/dl/foo.part1.rar"),
                PathBuf::from("/dl/single.7z"),
                PathBuf::from("/dl/single.rar"),
            ]
        );
    }

    #[test]
    fn audit_and_move_extracted_tree_moves_safe_files_and_rejects_symlinks() {
        let dir = make_temp_dir("audit-move");
        let staging = dir.join(EXTRACT_STAGING_DIR_NAME);
        fs::create_dir_all(staging.join("Game/Bin")).unwrap();
        fs::write(staging.join("Game/Bin/Play.exe"), b"MZ-safe").unwrap();

        audit_and_move_extracted_tree(&staging, &dir).unwrap();
        assert!(!staging.exists());
        assert_eq!(
            fs::read(dir.join("Game/Bin/Play.exe")).unwrap(),
            b"MZ-safe"
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let bad_staging = dir.join(EXTRACT_STAGING_DIR_NAME);
            fs::create_dir_all(&bad_staging).unwrap();
            fs::write(bad_staging.join("legit.txt"), b"ok").unwrap();
            symlink("/etc/passwd", bad_staging.join("escape_link")).unwrap();

            assert!(audit_and_move_extracted_tree(&bad_staging, &dir).is_err());
            assert!(!bad_staging.exists());
            assert!(!dir.join("escape_link").exists());
            assert!(!dir.join("legit.txt").exists());
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn detect_silent_installer_kind_supports_msi_installshield_and_repack_siblings() {
        let dir = make_temp_dir("silent-expanded");

        let msi_path = dir.join("game_setup.msi");
        fs::write(&msi_path, b"MSI-package-bytes").unwrap();
        assert_eq!(detect_silent_installer_kind(&msi_path), SilentInstallerKind::Msi);

        let is_bin = dir.join("is_setup.exe");
        fs::write(&is_bin, b"MZ...header...ISSetup.dll...payload").unwrap();
        assert_eq!(
            detect_silent_installer_kind(&is_bin),
            SilentInstallerKind::InstallShield
        );

        let inno_ldr = dir.join("inno_ldr.exe");
        fs::write(&inno_ldr, b"MZ...InnoSetupLdrWindow...").unwrap();
        assert_eq!(
            detect_silent_installer_kind(&inno_ldr),
            SilentInstallerKind::InnoSetup
        );

        let fg_dir = make_temp_dir("silent-repack-fg");
        let fg_setup = fg_dir.join("setup.exe");
        fs::write(&fg_setup, b"MZ...UPX0...UPX1...packed").unwrap();
        fs::write(fg_dir.join("fg-01.bin"), b"repack-bin-data").unwrap();
        assert_eq!(
            detect_silent_installer_kind(&fg_setup),
            SilentInstallerKind::InnoSetup
        );
        let _ = fs::remove_dir_all(&fg_dir);

        let inno_bin_dir = make_temp_dir("silent-repack-setup1");
        let setup_exe = inno_bin_dir.join("setup_game.exe");
        fs::write(&setup_exe, b"MZ...packed-stub").unwrap();
        fs::write(inno_bin_dir.join("setup-1.bin"), b"inno-split-data").unwrap();
        assert_eq!(
            detect_silent_installer_kind(&setup_exe),
            SilentInstallerKind::InnoSetup
        );
        let _ = fs::remove_dir_all(&inno_bin_dir);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn detect_sfx_kind_identifies_7z_and_winrar_sfx_executables() {
        let dir = make_temp_dir("sfx-detect");

        let sfx_7z = dir.join("setup_7z.exe");
        let mut bytes_7z = vec![0u8; 4096];
        bytes_7z[0..2].copy_from_slice(b"MZ");
        bytes_7z[1024..1030].copy_from_slice(SEVEN_ZIP_SFX_MAGIC);
        fs::write(&sfx_7z, &bytes_7z).unwrap();
        assert_eq!(detect_sfx_kind(&sfx_7z), Some(SfxArchiveKind::SevenZip));

        let sfx_rar = dir.join("setup_rar.exe");
        let mut bytes_rar = vec![0u8; 4096];
        bytes_rar[0..2].copy_from_slice(b"MZ");
        bytes_rar[2048..2054].copy_from_slice(WINRAR_SFX_MAGIC);
        fs::write(&sfx_rar, &bytes_rar).unwrap();
        assert_eq!(detect_sfx_kind(&sfx_rar), Some(SfxArchiveKind::WinRar));

        let regular_exe = dir.join("normal.exe");
        fs::write(&regular_exe, b"MZ-regular-pe-binary").unwrap();
        assert_eq!(detect_sfx_kind(&regular_exe), None);

        let non_exe = dir.join("archive.bin");
        fs::write(&non_exe, SEVEN_ZIP_SFX_MAGIC).unwrap();
        assert_eq!(detect_sfx_kind(&non_exe), None);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cleanup_installer_files_moves_game_to_root_and_preserves_peerdeck_metadata() {
        let dir = make_temp_dir("cleanup-silent");
        fs::write(dir.join("setup.exe"), b"MZ-setup-installer").unwrap();
        fs::write(dir.join("fg-01.bin"), b"repack-archive-blob").unwrap();
        fs::create_dir_all(dir.join("MD5")).unwrap();
        fs::write(dir.join("MD5").join("check.md5"), b"abc123").unwrap();
        fs::create_dir_all(dir.join(".peerdeck-mods")).unwrap();
        fs::write(dir.join(".peerdeck-mods").join("mod.json"), b"{}").unwrap();

        let target = dir.join("installed");
        fs::create_dir_all(target.join("Data")).unwrap();
        fs::write(target.join("Game.exe"), b"MZ-real-game").unwrap();
        fs::write(target.join("Data").join("assets.pak"), b"pak-bytes").unwrap();

        let cleaned =
            cleanup_installer_files_after_silent_install(&dir, &target, "Game.exe").unwrap();
        assert_eq!(cleaned.relative_path.as_deref(), Some("Game.exe"));
        assert!(!cleaned.is_installer);

        assert!(!dir.join("setup.exe").exists());
        assert!(!dir.join("fg-01.bin").exists());
        assert!(!dir.join("MD5").exists());
        assert!(!target.exists());
        assert!(dir.join("Game.exe").is_file());
        assert_eq!(
            fs::read(dir.join("Data").join("assets.pak")).unwrap(),
            b"pak-bytes"
        );
        assert!(dir.join(".peerdeck-mods").join("mod.json").is_file());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn is_installer_executable_recognizes_msi_and_detect_routes_as_installer() {
        assert!(is_installer_executable("GameSetup.msi"));
        assert!(is_installer_executable("sub/installer_x64.MSI"));
        assert!(!is_installer_executable("MyGame.exe"));

        let dir = make_temp_dir("msi-detect");
        fs::write(dir.join("Package.msi"), vec![0u8; 256_000]).unwrap();
        let detected = detect_best_game_executable(&dir, "Package");
        assert_eq!(detected.relative_path.as_deref(), Some("Package.msi"));
        assert!(detected.is_installer);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_all_archives_performs_two_passes_for_nested_archives() {
        let dir = make_temp_dir("nested-two-pass");
        let inner_zip_path = dir.join("inner_tmp.zip");
        {
            let file = File::create(&inner_zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            writer.start_file("NestedGame/Play.exe", opts).unwrap();
            writer.write_all(b"MZ-nested-game").unwrap();
            writer.finish().unwrap();
        }
        let inner_bytes = fs::read(&inner_zip_path).unwrap();
        fs::remove_file(&inner_zip_path).unwrap();

        let outer_zip_path = dir.join("outer.zip");
        {
            let file = File::create(&outer_zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            writer.start_file("inner.zip", opts).unwrap();
            writer.write_all(&inner_bytes).unwrap();
            writer.finish().unwrap();
        }

        let extracted = extract_all_archives_in_dir(&dir, "Nested Game").unwrap();
        assert_eq!(extracted, 2);
        assert!(!outer_zip_path.exists());
        assert!(!dir.join("inner.zip").exists());
        assert!(dir.join("NestedGame").join("Play.exe").is_file());

        let _ = fs::remove_dir_all(&dir);
    }
}
