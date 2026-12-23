use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use chrono::Utc;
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
use tauri::{AppHandle, Manager};
use tokio::io::AsyncWriteExt;
use tracing::{error, info, warn};
use walkdir::WalkDir;
use zip::ZipArchive;

use crate::metadata::{SafePublicDnsResolver, is_disallowed_ip, validate_artwork_url};
use crate::state::{AppState, emit_if_window_exists};

const MAX_ZIP_EXTRACTED_BYTES: u64 = 64 * 1024 * 1024 * 1024;
const MAX_ZIP_FILES: usize = 100_000;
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

    if ext == "exe" {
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
        .max_depth(4)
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

        score += (5usize.saturating_sub(depth.min(5)) as i64) * 15;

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
        if *total_files > MAX_ZIP_FILES {
            return Err(format!(
                "zip archive exceeds maximum file count of {MAX_ZIP_FILES}"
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
            if *total_bytes > MAX_ZIP_EXTRACTED_BYTES {
                drop(out);
                let _ = fs::remove_file(&dest_path);
                return Err(format!(
                    "zip extraction exceeded maximum allowed size of {MAX_ZIP_EXTRACTED_BYTES} bytes"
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
                "zip extraction target contains symlink component: {}",
                current.display()
            ));
        }
    }
    Ok(())
}

pub fn working_dir_for_executable(executable_rel: &str) -> String {
    Path::new(executable_rel)
        .parent()
        .and_then(|p| p.to_str())
        .map(|s| s.replace('\\', "/"))
        .filter(|s| !s.is_empty() && validate_safe_relative_path(s).is_ok())
        .unwrap_or_else(|| ".".to_string())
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
            tracked.record.state = "verifying".to_string();
            tracked.record.progress_percent = 100.0;
            tracked.download_speed_bps = 0;
            tracked.record.updated_at = Utc::now();
            let _ = state.store.upsert_download(&tracked.record);
        }
    }
    let verifying_views = state.build_download_views().await;
    emit_if_window_exists(app, "downloads-updated", verifying_views);

    let install_dir = PathBuf::from(&record.install_path);
    let title_hint = record.title.clone();
    let prep_dir = install_dir.clone();

    let prep_result = tokio::task::spawn_blocking(move || {
        let extracted = extract_zip_archives_in_dir(&prep_dir)?;
        let detected = detect_best_game_executable(&prep_dir, &title_hint);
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
            "auto-extracted zip archive(s) in external game directory"
        );
    }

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

    let executable = detected
        .relative_path
        .unwrap_or_else(|| "game.exe".to_string());
    let working_dir = working_dir_for_executable(&executable);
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

    let display_title = cached_meta
        .as_ref()
        .map(|c| c.resolved_title.clone())
        .filter(|t| !t.trim().is_empty())
        .or_else(|| resolved_ext.as_ref().map(|m| m.clean_title.clone()))
        .unwrap_or_else(|| record.title.clone());

    let manifest = ManifestDocument {
        payload: ManifestPayload {
            schema_version: SCHEMA_VERSION,
            source_id: record.source_id.clone(),
            game_id: record.game_id.clone(),
            title: display_title.clone(),
            version: record.version.clone(),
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

    let installed_rec = InstalledGameRecord {
        source_id: record.source_id.clone(),
        game_id: record.game_id.clone(),
        version: record.version.clone(),
        platform: record.platform.clone(),
        title: display_title,
        install_path: record.install_path.clone(),
        size_bytes: final_size,
        playtime_seconds: 0,
        last_played_at: None,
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
    if library_changed && let Ok(installed_views) = state.build_installed_views() {
        emit_if_window_exists(app, "library-updated", installed_views);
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
            tracked.record.error_message = Some(err_msg);
            tracked.download_speed_bps = 0;
            tracked.upload_speed_bps = 0;
            tracked.peers = 0;
            tracked.record.updated_at = Utc::now();
            let _ = state.store.upsert_download(&tracked.record);
        }
    }
    let views = state.build_download_views().await;
    emit_if_window_exists(app, "downloads-updated", views);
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
}
