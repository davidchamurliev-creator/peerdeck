pub mod compat;
pub mod gamepad_battery;
pub mod launchers;
pub mod mods;
pub mod power;
pub mod safety;
pub mod steam_vdf;
pub mod streaming;
pub mod sys_specs;

pub use compat::{CompatRunnerInfo, detect_installed_compat_runners, resolve_compat_command};
pub use gamepad_battery::{
    ControllerBatteryInfo, classify_controller_type, detect_controller_batteries,
    parse_linux_sysfs_power_entries, parse_macos_ioreg_controllers,
};
pub use launchers::{
    LauncherGameEntry, discover_multi_launcher_games, inspect_gog_game_dir,
    parse_epic_manifest_bytes, parse_gog_info_bytes, parse_heroic_installed_bytes,
    parse_lutris_yml_str,
};
pub use mods::{
    InstalledModManifest, ModConflictReport, ModFileConflict, detect_mod_conflicts,
    install_mod_from_path, reapply_mods_in_order, set_mod_enabled, uninstall_mod,
};
pub use power::{
    DownloadScheduleSettings, PowerActionMode, detect_battery_status, is_hour_in_window,
    parse_macos_pmset_batt, trigger_system_power_action,
};
pub use safety::{ExecutableSafetyReport, scan_executable_safety};
pub use steam_vdf::{
    SteamLibraryApp, discover_steam_installed_apps, discover_steam_playtime_seconds,
    find_local_steam_artwork, parse_steam_appmanifest_acf, parse_steam_library_folders_vdf,
    parse_steam_localconfig_playtime_minutes,
};
pub use streaming::{
    MoonlightBinary, build_moonlight_stream_args, detect_moonlight_client, spawn_moonlight_stream,
    validate_moonlight_app_name, validate_moonlight_host,
};
pub use sys_specs::{
    HardwareCheckItem, HardwareCompatibilityReport, ParsedRequirements, SystemHardwareSpecs,
    detect_gpu_name_cached, detect_system_hardware_specs, evaluate_requirements,
    parse_requirements_text,
};

use chrono::{DateTime, Utc};
use opendepot_spec::{ManifestDocument, RevocationList, SpecError, validate_safe_relative_path};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::{Component, Path, PathBuf};
use std::process::Command as StdCommand;
use std::time::Instant;
use sysinfo::Disks;
use thiserror::Error;
use tokio::process::Command as TokioCommand;
use walkdir::WalkDir;

#[derive(Debug, Error)]
pub enum RunnerError {
    #[error("spec validation failed: {0}")]
    Spec(#[from] SpecError),
    #[error("release is revoked: {0}")]
    Revoked(String),
    #[error("file integrity mismatch: {}", .0.join(", "))]
    HashMismatch(Vec<String>),
    #[error("executable not found: {0}")]
    ExecutableNotFound(String),
    #[error("path escapes allowed directory: {0}")]
    PathEscape(String),
    #[error("invalid move target: {0}")]
    InvalidMoveTarget(String),
    #[error("insufficient disk space: required {required_bytes} bytes, available {available_bytes} bytes")]
    InsufficientSpace {
        required_bytes: u64,
        available_bytes: u64,
    },
    #[error("mod error: {0}")]
    ModError(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VerifyFilesResult {
    pub ok: bool,
    pub checked_files: usize,
    pub failed_files: Vec<String>,
    pub revocation_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FullVerifyResult {
    pub ok: bool,
    pub total_files: usize,
    pub verified_files: usize,
    pub missing_files: Vec<String>,
    pub corrupted_files: Vec<String>,
    pub revocation_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DriveSpaceInfo {
    pub folder_id: String,
    pub label: String,
    pub path: String,
    pub is_default: bool,
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub used_by_games_bytes: u64,
    pub game_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MoveGameResult {
    pub old_path: PathBuf,
    pub new_path: PathBuf,
    pub moved_bytes: u64,
    pub file_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct LaunchOverrides {
    pub extra_args: Vec<String>,
    pub extra_env: BTreeMap<String, String>,
    pub custom_executable: Option<String>,
    pub proton_version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LaunchOutcome {
    pub pid: u32,
    pub executable: PathBuf,
    pub started_at: DateTime<Utc>,
}

pub fn resolve_safe_path(install_dir: &Path, rel: &str) -> Result<PathBuf, RunnerError> {
    validate_safe_relative_path(rel)?;
    let canonical_root = fs::canonicalize(install_dir)?;
    let candidate = canonical_root.join(rel);
    let canonical_target = fs::canonicalize(&candidate)?;
    if !canonical_target.starts_with(&canonical_root) {
        return Err(RunnerError::PathEscape(rel.to_string()));
    }
    Ok(canonical_target)
}

pub fn check_revocation(
    manifest: &ManifestDocument,
    revocations: Option<&RevocationList>,
) -> Option<String> {
    let list = revocations?;
    if list.payload.source_id != manifest.payload.source_id {
        return None;
    }
    for revoked in &list.payload.revoked_releases {
        let version_matches =
            revoked.version == manifest.payload.version || revoked.version == "*";
        let platform_matches =
            revoked.platform == manifest.payload.platform || revoked.platform == "*";
        if revoked.game_id == manifest.payload.game_id && version_matches && platform_matches {
            return Some(revoked.reason.clone());
        }
    }
    None
}

pub fn verify_installed_files(
    install_dir: &Path,
    manifest: &ManifestDocument,
    revocations: Option<&RevocationList>,
) -> Result<VerifyFilesResult, RunnerError> {
    manifest.validate_structure()?;

    if let Some(reason) = check_revocation(manifest, revocations) {
        return Ok(VerifyFilesResult {
            ok: false,
            checked_files: 0,
            failed_files: Vec::new(),
            revocation_reason: Some(reason),
        });
    }

    let mut checked_files = 0usize;
    let mut failed_files = Vec::new();

    for critical in &manifest.payload.distribution.critical_files {
        checked_files += 1;
        match resolve_safe_path(install_dir, &critical.path) {
            Ok(resolved) => {
                if !resolved.is_file() {
                    failed_files.push(critical.path.clone());
                    continue;
                }
                let actual = sha256_file(&resolved)?;
                if !actual.eq_ignore_ascii_case(&critical.sha256) {
                    failed_files.push(critical.path.clone());
                }
            }
            Err(RunnerError::Io(err)) if err.kind() == ErrorKind::NotFound => {
                failed_files.push(critical.path.clone());
            }
            Err(err) => return Err(err),
        }
    }

    let executable = match resolve_safe_path(install_dir, &manifest.payload.launch.executable) {
        Ok(path) if path.is_file() => path,
        Ok(_) => {
            return Err(RunnerError::ExecutableNotFound(
                manifest.payload.launch.executable.clone(),
            ));
        }
        Err(RunnerError::Io(err)) if err.kind() == ErrorKind::NotFound => {
            return Err(RunnerError::ExecutableNotFound(
                manifest.payload.launch.executable.clone(),
            ));
        }
        Err(err) => return Err(err),
    };
    let _ = executable;

    let working_dir = resolve_safe_path(install_dir, &manifest.payload.launch.working_dir)?;
    if !working_dir.is_dir() {
        return Err(RunnerError::PathEscape(
            manifest.payload.launch.working_dir.clone(),
        ));
    }

    Ok(VerifyFilesResult {
        ok: failed_files.is_empty(),
        checked_files,
        failed_files,
        revocation_reason: None,
    })
}

pub fn verify_all_files(
    install_dir: &Path,
    manifest: &ManifestDocument,
    revocations: Option<&RevocationList>,
) -> Result<FullVerifyResult, RunnerError> {
    manifest.validate_structure()?;

    if let Some(reason) = check_revocation(manifest, revocations) {
        return Ok(FullVerifyResult {
            ok: false,
            total_files: 0,
            verified_files: 0,
            missing_files: Vec::new(),
            corrupted_files: Vec::new(),
            revocation_reason: Some(reason),
        });
    }

    let mut total_files = 0usize;
    let mut verified_files = 0usize;
    let mut missing_files = Vec::new();
    let mut corrupted_files = Vec::new();
    let mut manifest_paths = HashSet::new();

    for entry in &manifest.payload.distribution.files_manifest {
        manifest_paths.insert(entry.path.as_str());
        total_files += 1;
        match resolve_safe_path(install_dir, &entry.path) {
            Ok(resolved) => {
                if !resolved.is_file() {
                    push_unique(&mut missing_files, &entry.path);
                    continue;
                }
                let metadata = fs::metadata(&resolved)?;
                if metadata.len() != entry.size {
                    push_unique(&mut corrupted_files, &entry.path);
                    continue;
                }
                let actual_blake3 = blake3_file(&resolved)?;
                if !actual_blake3.eq_ignore_ascii_case(&entry.blake3) {
                    push_unique(&mut corrupted_files, &entry.path);
                } else {
                    verified_files += 1;
                }
            }
            Err(RunnerError::Io(err)) if err.kind() == ErrorKind::NotFound => {
                push_unique(&mut missing_files, &entry.path);
            }
            Err(err) => return Err(err),
        }
    }

    for critical in &manifest.payload.distribution.critical_files {
        let already_in_manifest = manifest_paths.contains(critical.path.as_str());
        if !already_in_manifest {
            total_files += 1;
        }
        match resolve_safe_path(install_dir, &critical.path) {
            Ok(resolved) => {
                if !resolved.is_file() {
                    if already_in_manifest
                        && !missing_files.contains(&critical.path)
                        && !corrupted_files.contains(&critical.path)
                    {
                        verified_files = verified_files.saturating_sub(1);
                    }
                    push_unique(&mut missing_files, &critical.path);
                    continue;
                }
                let actual_sha256 = sha256_file(&resolved)?;
                if !actual_sha256.eq_ignore_ascii_case(&critical.sha256) {
                    if already_in_manifest
                        && !missing_files.contains(&critical.path)
                        && !corrupted_files.contains(&critical.path)
                    {
                        verified_files = verified_files.saturating_sub(1);
                    }
                    push_unique(&mut corrupted_files, &critical.path);
                } else if !already_in_manifest {
                    verified_files += 1;
                }
            }
            Err(RunnerError::Io(err)) if err.kind() == ErrorKind::NotFound => {
                if already_in_manifest
                    && !missing_files.contains(&critical.path)
                    && !corrupted_files.contains(&critical.path)
                {
                    verified_files = verified_files.saturating_sub(1);
                }
                push_unique(&mut missing_files, &critical.path);
            }
            Err(err) => return Err(err),
        }
    }

    let ok = missing_files.is_empty() && corrupted_files.is_empty();
    Ok(FullVerifyResult {
        ok,
        total_files,
        verified_files,
        missing_files,
        corrupted_files,
        revocation_reason: None,
    })
}

fn prepare_verified_launch(
    install_dir: &Path,
    manifest: &ManifestDocument,
    revocations: Option<&RevocationList>,
) -> Result<(PathBuf, PathBuf), RunnerError> {
    let verification = verify_installed_files(install_dir, manifest, revocations)?;
    if let Some(reason) = verification.revocation_reason {
        return Err(RunnerError::Revoked(reason));
    }
    if !verification.ok {
        return Err(RunnerError::HashMismatch(verification.failed_files));
    }
    let executable = resolve_safe_path(install_dir, &manifest.payload.launch.executable)?;
    let working_dir = resolve_safe_path(install_dir, &manifest.payload.launch.working_dir)?;
    Ok((executable, working_dir))
}

pub fn launch_game(
    install_dir: &Path,
    manifest: &ManifestDocument,
    revocations: Option<&RevocationList>,
) -> Result<LaunchOutcome, RunnerError> {
    let (executable, working_dir) = prepare_verified_launch(install_dir, manifest, revocations)?;
    let started_at = Utc::now();
    let child = StdCommand::new(&executable)
        .current_dir(&working_dir)
        .args(&manifest.payload.launch.args)
        .envs(&manifest.payload.launch.env)
        .spawn()?;
    Ok(LaunchOutcome {
        pid: child.id(),
        executable,
        started_at,
    })
}

pub async fn launch_and_track_playtime(
    install_dir: &Path,
    manifest: &ManifestDocument,
    revocations: Option<&RevocationList>,
) -> Result<u64, RunnerError> {
    launch_and_track_with_overrides(install_dir, manifest, revocations, &LaunchOverrides::default())
        .await
}

pub async fn launch_and_track_with_overrides(
    install_dir: &Path,
    manifest: &ManifestDocument,
    revocations: Option<&RevocationList>,
    overrides: &LaunchOverrides,
) -> Result<u64, RunnerError> {
    let (default_executable, working_dir) =
        prepare_verified_launch(install_dir, manifest, revocations)?;
    let executable = match overrides
        .custom_executable
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(custom) => resolve_override_executable(install_dir, custom)?,
        None => default_executable,
    };

    let mut combined_args = manifest.payload.launch.args.clone();
    combined_args.extend(overrides.extra_args.iter().cloned());

    let mut combined_env = manifest.payload.launch.env.clone();
    for (key, value) in &overrides.extra_env {
        combined_env.insert(key.clone(), value.clone());
    }

    let mut cmd = build_tokio_launch_command(
        &executable,
        &working_dir,
        &combined_args,
        &combined_env,
        manifest,
        overrides,
    );

    let started = Instant::now();
    let mut child = cmd.spawn()?;
    let _status = child.wait().await?;
    Ok(started.elapsed().as_secs())
}

pub fn inspect_drive_space(path: &Path) -> (u64, u64) {
    let resolved = strip_windows_verbatim_path(&resolve_existing_ancestor(path));
    let disks = Disks::new_with_refreshed_list();
    let mut best_len = 0usize;
    let mut best_space: Option<(u64, u64)> = None;

    for disk in disks.list() {
        let mount_raw = disk.mount_point();
        let mount_canonical = fs::canonicalize(mount_raw)
            .map(|p| strip_windows_verbatim_path(&p))
            .unwrap_or_else(|_| strip_windows_verbatim_path(mount_raw));
        let matched_len = mount_match_len(&resolved, &mount_canonical)
            .or_else(|| mount_match_len(&resolved, mount_raw));
        if let Some(mount_len) = matched_len
            && (best_space.is_none() || mount_len > best_len)
        {
            best_len = mount_len;
            best_space = Some((disk.total_space(), disk.available_space()));
        }
    }

    best_space.unwrap_or((0, 0))
}

pub fn move_game_installation(
    src_dir: &Path,
    dst_dir: &Path,
) -> Result<MoveGameResult, RunnerError> {
    move_game_installation_with_options(src_dir, dst_dir, true, None, copy_and_verify_file)
}

fn move_game_installation_with_options(
    src_dir: &Path,
    dst_dir: &Path,
    allow_rename: bool,
    available_space_override: Option<(u64, u64)>,
    copy_file_fn: fn(&Path, &Path, &Path) -> Result<u64, RunnerError>,
) -> Result<MoveGameResult, RunnerError> {
    if dst_dir.as_os_str().is_empty() {
        return Err(RunnerError::InvalidMoveTarget(
            "destination path is empty".to_string(),
        ));
    }

    if !src_dir.exists() || !src_dir.is_dir() {
        return Err(RunnerError::Io(std::io::Error::new(
            ErrorKind::NotFound,
            format!("source directory does not exist: {}", src_dir.display()),
        )));
    }

    let canonical_src = strip_windows_verbatim_path(&fs::canonicalize(src_dir)?);
    let resolved_dst = resolve_path_for_prefix_check(dst_dir)?;

    if path_is_same_or_under(&resolved_dst, &canonical_src)
        || path_is_same_or_under(&canonical_src, &resolved_dst)
    {
        return Err(RunnerError::InvalidMoveTarget(format!(
            "cannot move {} into {}",
            canonical_src.display(),
            dst_dir.display()
        )));
    }

    validate_move_destination_path(dst_dir)?;
    let dst_existed_empty = validate_move_destination_path(&resolved_dst)?;

    let (total_bytes, file_count) = measure_dir_stats(&canonical_src)?;
    let (drive_total, drive_available) =
        available_space_override.unwrap_or_else(|| inspect_drive_space(&resolved_dst));
    if drive_total > 0 && drive_available < total_bytes {
        return Err(RunnerError::InsufficientSpace {
            required_bytes: total_bytes,
            available_bytes: drive_available,
        });
    }

    if let Some(parent) = resolved_dst.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    if allow_rename && fs::rename(&canonical_src, &resolved_dst).is_ok() {
        let new_path = fs::canonicalize(&resolved_dst)
            .map(|p| strip_windows_verbatim_path(&p))
            .unwrap_or_else(|_| resolved_dst.clone());
        return Ok(MoveGameResult {
            old_path: canonical_src,
            new_path,
            moved_bytes: total_bytes,
            file_count,
        });
    }

    let copy_result = copy_and_verify_dir(&canonical_src, &resolved_dst, copy_file_fn);
    match copy_result {
        Ok((copied_bytes, copied_files)) => {
            fs::remove_dir_all(&canonical_src)?;
            let new_path = fs::canonicalize(&resolved_dst)
                .map(|p| strip_windows_verbatim_path(&p))
                .unwrap_or(resolved_dst);
            Ok(MoveGameResult {
                old_path: canonical_src,
                new_path,
                moved_bytes: copied_bytes,
                file_count: copied_files,
            })
        }
        Err(err) => {
            cleanup_partial_destination(&resolved_dst, dst_existed_empty);
            Err(err)
        }
    }
}

pub fn open_in_file_manager(path: &Path) -> Result<(), RunnerError> {
    if !path.exists() {
        return Err(RunnerError::Io(std::io::Error::new(
            ErrorKind::NotFound,
            format!("path does not exist: {}", path.display()),
        )));
    }
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut command = StdCommand::new("open");
        command.arg(path);
        command
    };
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut command = StdCommand::new("explorer");
        command.arg(strip_windows_verbatim_path(path));
        command
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let mut command = StdCommand::new("xdg-open");
        command.arg(path);
        command
    };
    cmd.spawn()?;
    Ok(())
}

pub fn resolve_save_paths(manifest: &ManifestDocument, current_os: &str) -> Vec<PathBuf> {
    let home = current_home_dir();
    manifest
        .payload
        .launch
        .save_paths
        .iter()
        .filter(|rule| rule.os.eq_ignore_ascii_case(current_os))
        .map(|rule| expand_tilde(&rule.path, home.as_deref()))
        .collect()
}

pub fn uninstall_game_dir(install_dir: &Path) -> Result<(), RunnerError> {
    if install_dir.as_os_str().is_empty() {
        return Err(RunnerError::PathEscape("empty path".to_string()));
    }
    if install_dir == Path::new("/")
        || install_dir == Path::new(".")
        || install_dir == Path::new("..")
    {
        return Err(RunnerError::PathEscape(install_dir.display().to_string()));
    }

    let home = current_home_dir();
    if let Some(ref home_dir) = home
        && path_is_same_or_under(home_dir, install_dir)
    {
        return Err(RunnerError::PathEscape(install_dir.display().to_string()));
    }

    let meta = match fs::symlink_metadata(install_dir) {
        Ok(m) => m,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(RunnerError::Io(err)),
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return Err(RunnerError::PathEscape(install_dir.display().to_string()));
    }

    let raw_canonical = match fs::canonicalize(install_dir) {
        Ok(p) => p,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(RunnerError::Io(err)),
    };
    let canonical = strip_windows_verbatim_path(&raw_canonical);

    if canonical.parent().is_none() {
        return Err(RunnerError::PathEscape(canonical.display().to_string()));
    }

    if let Some(home_dir) = home
        && let Ok(canonical_home) = fs::canonicalize(&home_dir)
        && path_is_same_or_under(&canonical_home, &canonical)
    {
        return Err(RunnerError::PathEscape(canonical.display().to_string()));
    }

    if let Ok(canonical_tmp) = fs::canonicalize(std::env::temp_dir())
        && path_is_same_or_under(&canonical_tmp, &canonical)
    {
        return Err(RunnerError::PathEscape(canonical.display().to_string()));
    }

    if let Ok(canonical_cwd) = std::env::current_dir().and_then(fs::canonicalize)
        && path_is_same_or_under(&canonical_cwd, &canonical)
    {
        return Err(RunnerError::PathEscape(canonical.display().to_string()));
    }

    fs::remove_dir_all(&raw_canonical)?;
    Ok(())
}

fn sha256_file(path: &Path) -> Result<String, RunnerError> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        let read = file.read(&mut buf)?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn blake3_file(path: &Path) -> Result<String, RunnerError> {
    let mut file = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = [0u8; 65536];
    loop {
        let read = file.read(&mut buf)?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

fn push_unique(list: &mut Vec<String>, item: &str) {
    if !list.iter().any(|existing| existing == item) {
        list.push(item.to_string());
    }
}

fn resolve_override_executable(install_dir: &Path, custom: &str) -> Result<PathBuf, RunnerError> {
    let resolved = match resolve_safe_path(install_dir, custom) {
        Ok(path) => path,
        Err(RunnerError::Io(err)) if err.kind() == ErrorKind::NotFound => {
            return Err(RunnerError::ExecutableNotFound(custom.to_string()));
        }
        Err(err) => return Err(err),
    };
    if !resolved.is_file() {
        return Err(RunnerError::ExecutableNotFound(custom.to_string()));
    }
    Ok(resolved)
}

#[cfg(any(target_os = "linux", test))]
fn wants_proton(manifest: &ManifestDocument, overrides: &LaunchOverrides) -> bool {
    if let Some(version) = overrides
        .proton_version
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        return !version.eq_ignore_ascii_case("native");
    }
    manifest
        .payload
        .launch
        .linux_compat
        .as_ref()
        .is_some_and(|compat| compat.runtime.eq_ignore_ascii_case("proton"))
}

#[cfg(any(target_os = "linux", test))]
fn resolved_proton_path(manifest: &ManifestDocument, overrides: &LaunchOverrides) -> Option<String> {
    if let Some(version) = overrides
        .proton_version
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        return Some(version.to_string());
    }
    manifest
        .payload
        .launch
        .linux_compat
        .as_ref()
        .and_then(|compat| compat.min_proton.as_deref())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(ToString::to_string)
}

#[cfg(target_os = "linux")]
fn find_executable_in_path(binary: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(binary);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(not(target_os = "windows"))]
fn effective_compat_runner_id(
    manifest: &ManifestDocument,
    overrides: &LaunchOverrides,
) -> Option<String> {
    if let Some(version) = overrides
        .proton_version
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        return Some(version.to_string());
    }
    #[cfg(target_os = "linux")]
    if wants_proton(manifest, overrides) {
        return resolved_proton_path(manifest, overrides).or_else(|| Some("auto".to_string()));
    }
    #[cfg(not(target_os = "linux"))]
    let _ = manifest;
    Some("auto".to_string())
}

#[cfg(not(target_os = "windows"))]
fn build_tokio_launch_command_with_runners(
    executable: &Path,
    working_dir: &Path,
    args: &[String],
    env: &BTreeMap<String, String>,
    manifest: &ManifestDocument,
    overrides: &LaunchOverrides,
    available_runners: &[CompatRunnerInfo],
) -> TokioCommand {
    let requested_runner = effective_compat_runner_id(manifest, overrides);
    let (program, resolved_args, compat_env) = resolve_compat_command(
        executable,
        args,
        requested_runner.as_deref(),
        available_runners,
    );

    if program != executable {
        let mut cmd = TokioCommand::new(&program);
        cmd.current_dir(working_dir).args(&resolved_args);
        for (key, value) in compat_env {
            if !env.contains_key(&key) {
                cmd.env(key, value);
            }
        }
        cmd.envs(env);
        return cmd;
    }

    #[cfg(target_os = "linux")]
    if wants_proton(manifest, overrides)
        && let Some(umu_bin) = find_executable_in_path("umu-run")
    {
        let mut cmd = TokioCommand::new(umu_bin);
        cmd.current_dir(working_dir)
            .arg(executable)
            .args(args)
            .envs(env);
        if let Some(proton_path) = resolved_proton_path(manifest, overrides) {
            cmd.env("PROTONPATH", proton_path);
        }
        return cmd;
    }

    if requested_runner
        .as_deref()
        .is_some_and(|r| !r.eq_ignore_ascii_case("native") && !r.eq_ignore_ascii_case("auto"))
        && overrides
            .proton_version
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .is_none()
    {
        let (fallback_program, fallback_args, fallback_env) =
            resolve_compat_command(executable, args, Some("auto"), available_runners);
        if fallback_program != executable {
            let mut cmd = TokioCommand::new(&fallback_program);
            cmd.current_dir(working_dir).args(&fallback_args);
            for (key, value) in fallback_env {
                if !env.contains_key(&key) {
                    cmd.env(key, value);
                }
            }
            cmd.envs(env);
            return cmd;
        }
    }

    let mut cmd = TokioCommand::new(executable);
    cmd.current_dir(working_dir).args(args).envs(env);
    cmd
}

#[cfg(not(target_os = "windows"))]
fn build_tokio_launch_command(
    executable: &Path,
    working_dir: &Path,
    args: &[String],
    env: &BTreeMap<String, String>,
    manifest: &ManifestDocument,
    overrides: &LaunchOverrides,
) -> TokioCommand {
    let available_runners = detect_installed_compat_runners();
    build_tokio_launch_command_with_runners(
        executable,
        working_dir,
        args,
        env,
        manifest,
        overrides,
        &available_runners,
    )
}

#[cfg(target_os = "windows")]
fn build_tokio_launch_command(
    executable: &Path,
    working_dir: &Path,
    args: &[String],
    env: &BTreeMap<String, String>,
    _manifest: &ManifestDocument,
    _overrides: &LaunchOverrides,
) -> TokioCommand {
    let mut cmd = TokioCommand::new(executable);
    cmd.current_dir(working_dir).args(args).envs(env);
    cmd
}

fn strip_windows_verbatim_str(raw: &str) -> String {
    if let Some(rest) = raw
        .strip_prefix(r"\\?\UNC\")
        .or_else(|| raw.strip_prefix(r"\\?\unc\"))
    {
        return format!(r"\\{rest}");
    }
    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        return rest.to_string();
    }
    raw.to_string()
}

fn strip_windows_verbatim_path(path: &Path) -> PathBuf {
    match path.to_str() {
        Some(raw) => PathBuf::from(strip_windows_verbatim_str(raw)),
        None => path.to_path_buf(),
    }
}

fn normalize_path_for_comparison(path: &Path) -> PathBuf {
    let stripped = strip_windows_verbatim_path(path);
    #[cfg(windows)]
    {
        match stripped.to_str() {
            Some(raw) => PathBuf::from(raw.to_ascii_lowercase()),
            None => stripped,
        }
    }
    #[cfg(not(windows))]
    {
        stripped
    }
}

fn path_is_same_or_under(candidate: &Path, root: &Path) -> bool {
    let norm_candidate = normalize_path_for_comparison(candidate);
    let norm_root = normalize_path_for_comparison(root);
    norm_candidate == norm_root || norm_candidate.starts_with(&norm_root)
}

#[cfg(any(windows, test))]
fn windows_mount_match_len(resolved: &str, mount: &str) -> Option<usize> {
    let resolved_norm = strip_windows_verbatim_str(resolved)
        .replace('/', "\\")
        .to_ascii_lowercase();
    let mount_norm = strip_windows_verbatim_str(mount)
        .replace('/', "\\")
        .to_ascii_lowercase();
    if mount_norm.is_empty() {
        return None;
    }
    let trimmed = mount_norm.trim_end_matches('\\');
    if trimmed.is_empty() {
        return resolved_norm.starts_with('\\').then_some(1);
    }
    let remainder = resolved_norm.strip_prefix(trimmed)?;
    if remainder.is_empty() || remainder.starts_with('\\') {
        Some(mount_norm.len())
    } else {
        None
    }
}

fn mount_match_len(resolved: &Path, mount: &Path) -> Option<usize> {
    #[cfg(windows)]
    {
        if let (Some(resolved_str), Some(mount_str)) = (resolved.to_str(), mount.to_str()) {
            return windows_mount_match_len(resolved_str, mount_str);
        }
    }
    let norm_resolved = normalize_path_for_comparison(resolved);
    let norm_mount = normalize_path_for_comparison(mount);
    if norm_resolved.starts_with(&norm_mount) {
        Some(norm_mount.as_os_str().len())
    } else {
        None
    }
}

fn validate_move_destination_path(path: &Path) -> Result<bool, RunnerError> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(RunnerError::InvalidMoveTarget(format!(
                    "destination is a symlink: {}",
                    path.display()
                )));
            }
            if !meta.file_type().is_dir() {
                return Err(RunnerError::InvalidMoveTarget(format!(
                    "destination already exists and is not a directory: {}",
                    path.display()
                )));
            }
            if fs::read_dir(path)?.next().is_some() {
                return Err(RunnerError::InvalidMoveTarget(format!(
                    "destination already exists and is not empty: {}",
                    path.display()
                )));
            }
            Ok(true)
        }
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(false),
        Err(err) => Err(RunnerError::Io(err)),
    }
}

fn cleanup_partial_destination(dst_dir: &Path, dst_existed_empty: bool) {
    if !dst_existed_empty {
        let _ = fs::remove_dir_all(dst_dir);
        return;
    }
    if let Ok(entries) = fs::read_dir(dst_dir) {
        for entry in entries.flatten() {
            let entry_path = entry.path();
            if entry
                .file_type()
                .map(|ft| ft.is_dir() && !ft.is_symlink())
                .unwrap_or(false)
            {
                let _ = fs::remove_dir_all(&entry_path);
            } else {
                let _ = fs::remove_file(&entry_path);
            }
        }
    }
}

fn resolve_existing_ancestor(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        strip_windows_verbatim_path(path)
    } else {
        std::env::current_dir()
            .map(|cwd| strip_windows_verbatim_path(&cwd.join(path)))
            .unwrap_or_else(|_| strip_windows_verbatim_path(path))
    };
    for ancestor in abs.ancestors() {
        if ancestor.exists()
            && let Ok(canonical) = fs::canonicalize(ancestor)
        {
            return strip_windows_verbatim_path(&canonical);
        }
    }
    abs
}

fn normalize_lexical_components(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(
                    normalized.components().next_back(),
                    Some(Component::RootDir | Component::Prefix(_)) | None
                ) {
                    normalized.pop();
                }
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

fn canonicalize_deepest_existing_prefix(path: &Path) -> Result<PathBuf, RunnerError> {
    let mut remaining: Vec<Component<'_>> = path.components().collect();
    let mut missing_tail: Vec<Component<'_>> = Vec::new();
    while !remaining.is_empty() {
        let probe: PathBuf = remaining.iter().collect();
        if probe.exists() {
            break;
        }
        if let Some(last) = remaining.pop() {
            missing_tail.push(last);
        }
    }
    let mut base = if remaining.is_empty() {
        PathBuf::new()
    } else {
        let existing: PathBuf = remaining.iter().collect();
        strip_windows_verbatim_path(&fs::canonicalize(existing)?)
    };
    for component in missing_tail.into_iter().rev() {
        base.push(component.as_os_str());
    }
    Ok(normalize_lexical_components(&base))
}

fn resolve_path_for_prefix_check(path: &Path) -> Result<PathBuf, RunnerError> {
    let abs = if path.is_absolute() {
        strip_windows_verbatim_path(path)
    } else {
        strip_windows_verbatim_path(&std::env::current_dir()?.join(path))
    };
    let pass_one = canonicalize_deepest_existing_prefix(&abs)?;
    canonicalize_deepest_existing_prefix(&pass_one)
}

fn measure_dir_stats(dir: &Path) -> Result<(u64, usize), RunnerError> {
    let mut total_bytes = 0u64;
    let mut file_count = 0usize;
    for entry in WalkDir::new(dir) {
        let entry = entry.map_err(|err| {
            RunnerError::Io(
                err.into_io_error()
                    .unwrap_or_else(|| std::io::Error::other("walkdir error")),
            )
        })?;
        if entry.file_type().is_file() {
            let meta = entry.metadata().map_err(|err| {
                RunnerError::Io(
                    err.into_io_error()
                        .unwrap_or_else(|| std::io::Error::other("walkdir metadata error")),
                )
            })?;
            total_bytes = total_bytes.saturating_add(meta.len());
            file_count += 1;
        }
    }
    Ok((total_bytes, file_count))
}

fn copy_and_verify_file(
    src_file: &Path,
    dst_file: &Path,
    rel: &Path,
) -> Result<u64, RunnerError> {
    let src_hash = blake3_file(src_file)?;
    let copied = fs::copy(src_file, dst_file)?;
    let dst_hash = blake3_file(dst_file)?;
    if src_hash != dst_hash {
        return Err(RunnerError::HashMismatch(vec![rel.display().to_string()]));
    }
    Ok(copied)
}

fn copy_and_verify_dir(
    src_dir: &Path,
    dst_dir: &Path,
    copy_file_fn: fn(&Path, &Path, &Path) -> Result<u64, RunnerError>,
) -> Result<(u64, usize), RunnerError> {
    fs::create_dir_all(dst_dir)?;
    let mut moved_bytes = 0u64;
    let mut file_count = 0usize;

    for entry in WalkDir::new(src_dir) {
        let entry = entry.map_err(|err| {
            RunnerError::Io(
                err.into_io_error()
                    .unwrap_or_else(|| std::io::Error::other("walkdir error")),
            )
        })?;
        let rel = entry
            .path()
            .strip_prefix(src_dir)
            .map_err(|_| RunnerError::PathEscape(entry.path().display().to_string()))?;
        if rel.as_os_str().is_empty() {
            continue;
        }
        let target_path = dst_dir.join(rel);

        if entry.file_type().is_dir() {
            fs::create_dir_all(&target_path)?;
        } else if entry.file_type().is_symlink() {
            let link_target = fs::read_link(entry.path())?;
            if let Some(parent) = target_path.parent() {
                fs::create_dir_all(parent)?;
            }
            #[cfg(unix)]
            std::os::unix::fs::symlink(&link_target, &target_path)?;
            #[cfg(windows)]
            {
                if entry.path().is_dir() {
                    std::os::windows::fs::symlink_dir(&link_target, &target_path)?;
                } else {
                    std::os::windows::fs::symlink_file(&link_target, &target_path)?;
                }
            }
        } else if entry.file_type().is_file() {
            if let Some(parent) = target_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let copied = copy_file_fn(entry.path(), &target_path, rel)?;
            moved_bytes = moved_bytes.saturating_add(copied);
            file_count += 1;
        } else {
            return Err(RunnerError::Io(std::io::Error::new(
                ErrorKind::Unsupported,
                format!("unsupported file type: {}", entry.path().display()),
            )));
        }
    }

    Ok((moved_bytes, file_count))
}

fn current_home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn expand_tilde(raw: &str, home: Option<&Path>) -> PathBuf {
    if let Some(home_dir) = home {
        if raw == "~" {
            return home_dir.to_path_buf();
        }
        if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
            return home_dir.join(rest);
        }
    }
    PathBuf::from(raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    use opendepot_spec::{
        CriticalFile, DistributionInfo, ExternalIds, FileHashEntry, GameMetadata, LaunchConfig,
        LinuxCompat, ManifestPayload, RevocationPayload, RevokedRelease, SCHEMA_VERSION,
        SavePathRule,
    };
    use std::collections::BTreeMap;
    use std::io::Write;
    use tempfile::tempdir;

    #[cfg(unix)]
    fn make_executable(path: &Path) {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(path, perms).unwrap();
    }

    fn sha256_bytes(data: &[u8]) -> String {
        let mut hasher = Sha256::new();
        hasher.update(data);
        hex::encode(hasher.finalize())
    }

    fn blake3_bytes(data: &[u8]) -> String {
        blake3::hash(data).to_hex().to_string()
    }

    fn build_manifest(
        executable: &str,
        working_dir: &str,
        critical_files: Vec<CriticalFile>,
        args: Vec<String>,
        env: BTreeMap<String, String>,
    ) -> ManifestDocument {
        ManifestDocument {
            payload: ManifestPayload {
                schema_version: SCHEMA_VERSION,
                source_id: "depot-main".to_string(),
                game_id: "tiny-game".to_string(),
                title: "Tiny Game".to_string(),
                version: "1.0.0".to_string(),
                platform: "macos-aarch64".to_string(),
                release_date: Utc::now(),
                metadata: GameMetadata {
                    summary: "Tiny test binary".to_string(),
                    genres: vec!["Test".to_string()],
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
                    total_size_bytes: 128,
                    critical_files,
                    files_manifest: vec![],
                },
                launch: LaunchConfig {
                    executable: executable.to_string(),
                    args,
                    working_dir: working_dir.to_string(),
                    env,
                    prerequisites: vec![],
                    linux_compat: None,
                    save_paths: vec![
                        SavePathRule {
                            os: "macos".to_string(),
                            path: "~/Library/Application Support/TinyGame".to_string(),
                        },
                        SavePathRule {
                            os: "linux".to_string(),
                            path: "~/.local/share/tiny-game".to_string(),
                        },
                    ],
                },
                mods: vec![],
            },
            attestations: vec![],
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn launch_and_track_playtime_executes_verified_script() {
        let dir = tempdir().unwrap();
        let bin_dir = dir.path().join("bin");
        fs::create_dir_all(&bin_dir).unwrap();
        let script_path = bin_dir.join("run.sh");
        let marker_path = dir.path().join("ran.txt");
        let script_body = b"#!/bin/sh\necho \"$TEST_TOKEN:$1\" > ran.txt\nexit 0\n";
        fs::write(&script_path, script_body).unwrap();
        make_executable(&script_path);

        let mut env = BTreeMap::new();
        env.insert("TEST_TOKEN".to_string(), "ok-env".to_string());

        let manifest = build_manifest(
            "bin/run.sh",
            ".",
            vec![CriticalFile {
                path: "bin/run.sh".to_string(),
                sha256: sha256_bytes(script_body),
            }],
            vec!["arg-1".to_string()],
            env,
        );

        let verified = verify_installed_files(dir.path(), &manifest, None).unwrap();
        assert!(verified.ok);
        assert_eq!(verified.checked_files, 1);
        assert!(verified.failed_files.is_empty());

        let elapsed = launch_and_track_playtime(dir.path(), &manifest, None)
            .await
            .unwrap();
        assert!(elapsed < 10);
        assert_eq!(
            fs::read_to_string(&marker_path).unwrap().trim(),
            "ok-env:arg-1"
        );

        fs::remove_file(&marker_path).unwrap();
        let outcome = launch_game(dir.path(), &manifest, None).unwrap();
        assert!(outcome.pid > 0);
        assert!(outcome.executable.ends_with("bin/run.sh"));
        let mut observed = false;
        for _ in 0..50 {
            if let Ok(content) = fs::read_to_string(&marker_path)
                && content.trim() == "ok-env:arg-1"
            {
                observed = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert!(observed);
    }

    #[test]
    fn reports_missing_executable() {
        let dir = tempdir().unwrap();
        let manifest = build_manifest("bin/missing.sh", ".", vec![], vec![], BTreeMap::new());
        let err = verify_installed_files(dir.path(), &manifest, None).unwrap_err();
        assert!(matches!(err, RunnerError::ExecutableNotFound(_)));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn blocks_launch_when_single_byte_is_tampered() {
        let dir = tempdir().unwrap();
        let script_path = dir.path().join("game.sh");
        let original = b"#!/bin/sh\nexit 0\n";
        fs::write(&script_path, original).unwrap();
        make_executable(&script_path);

        let manifest = build_manifest(
            "game.sh",
            ".",
            vec![CriticalFile {
                path: "game.sh".to_string(),
                sha256: sha256_bytes(original),
            }],
            vec![],
            BTreeMap::new(),
        );

        let mut tampered = original.to_vec();
        tampered[original.len() - 2] = b'1';
        let mut f = File::create(&script_path).unwrap();
        f.write_all(&tampered).unwrap();
        drop(f);
        make_executable(&script_path);

        let verify = verify_installed_files(dir.path(), &manifest, None).unwrap();
        assert!(!verify.ok);
        assert_eq!(verify.failed_files, vec!["game.sh".to_string()]);

        let launch_err = launch_game(dir.path(), &manifest, None).unwrap_err();
        assert!(matches!(launch_err, RunnerError::HashMismatch(_)));

        let async_err = launch_and_track_playtime(dir.path(), &manifest, None)
            .await
            .unwrap_err();
        assert!(matches!(async_err, RunnerError::HashMismatch(_)));
    }

    #[cfg(unix)]
    #[test]
    fn blocks_launch_when_release_is_revoked() {
        let dir = tempdir().unwrap();
        let script_path = dir.path().join("game.sh");
        let body = b"#!/bin/sh\nexit 0\n";
        fs::write(&script_path, body).unwrap();
        make_executable(&script_path);

        let manifest = build_manifest(
            "game.sh",
            ".",
            vec![CriticalFile {
                path: "game.sh".to_string(),
                sha256: sha256_bytes(body),
            }],
            vec![],
            BTreeMap::new(),
        );

        let revocations = RevocationList {
            payload: RevocationPayload {
                schema_version: SCHEMA_VERSION,
                source_id: "depot-main".to_string(),
                seq: 1,
                expires_at: Utc::now() + Duration::days(1),
                revoked_releases: vec![RevokedRelease {
                    game_id: "tiny-game".to_string(),
                    version: "1.0.0".to_string(),
                    platform: "macos-aarch64".to_string(),
                    reason: "critical security defect".to_string(),
                    revoked_at: Utc::now(),
                }],
                revoked_keys: vec![],
            },
            signatures: vec![],
        };

        let verify = verify_installed_files(dir.path(), &manifest, Some(&revocations)).unwrap();
        assert!(!verify.ok);
        assert_eq!(
            verify.revocation_reason.as_deref(),
            Some("critical security defect")
        );

        let err = launch_game(dir.path(), &manifest, Some(&revocations)).unwrap_err();
        assert!(matches!(err, RunnerError::Revoked(ref r) if r == "critical security defect"));
    }

    #[test]
    fn rejects_parent_traversal_and_symlink_escape() {
        let outer = tempdir().unwrap();
        let install_dir = outer.path().join("game");
        fs::create_dir_all(&install_dir).unwrap();
        let secret = outer.path().join("secret.txt");
        fs::write(&secret, b"top-secret").unwrap();

        let traversal = resolve_safe_path(&install_dir, "../secret.txt");
        assert!(matches!(
            traversal,
            Err(RunnerError::Spec(SpecError::UnsafePath(_)))
        ));

        #[cfg(unix)]
        {
            let link_path = install_dir.join("escape_link");
            std::os::unix::fs::symlink(&secret, &link_path).unwrap();
            let escaped = resolve_safe_path(&install_dir, "escape_link");
            assert!(matches!(escaped, Err(RunnerError::PathEscape(_))));
        }
    }

    #[test]
    fn resolves_save_paths_and_safely_uninstalls() {
        let manifest = build_manifest("game.sh", ".", vec![], vec![], BTreeMap::new());
        let mac_paths = resolve_save_paths(&manifest, "macos");
        assert_eq!(mac_paths.len(), 1);
        assert!(mac_paths[0].ends_with("Library/Application Support/TinyGame"));

        assert!(matches!(
            uninstall_game_dir(Path::new("/")),
            Err(RunnerError::PathEscape(_))
        ));

        if let Some(home) = current_home_dir() {
            assert!(matches!(
                uninstall_game_dir(&home),
                Err(RunnerError::PathEscape(_))
            ));
        }

        let dir = tempdir().unwrap();
        let game_dir = dir.path().join("install-target");
        fs::create_dir_all(&game_dir).unwrap();
        fs::write(game_dir.join("data.bin"), b"1234").unwrap();
        uninstall_game_dir(&game_dir).unwrap();
        assert!(!game_dir.exists());
    }

    #[test]
    fn inspect_drive_space_reports_capacity_for_existing_and_pending_paths() {
        let dir = tempdir().unwrap();
        let (total, available) = inspect_drive_space(dir.path());
        assert!(total > 0);
        assert!(available <= total);

        let nested_missing = dir.path().join("future").join("library");
        let (nested_total, nested_available) = inspect_drive_space(&nested_missing);
        assert_eq!(nested_total, total);
        assert!(nested_available <= nested_total);
    }

    #[test]
    fn move_game_installation_validates_target_and_copies_with_blake3_verification() {
        let root = tempdir().unwrap();
        let src_dir = root.path().join("source-game");
        fs::create_dir_all(src_dir.join("assets").join("textures")).unwrap();
        let payload_a = b"executable-payload-content";
        let payload_b = b"texture-atlas-binary-data-1234567890";
        fs::write(src_dir.join("game.bin"), payload_a).unwrap();
        fs::write(
            src_dir.join("assets").join("textures").join("atlas.pak"),
            payload_b,
        )
        .unwrap();

        let self_sub = src_dir.join("nested").join("moved");
        assert!(matches!(
            move_game_installation(&src_dir, &self_sub),
            Err(RunnerError::InvalidMoveTarget(_))
        ));
        assert!(matches!(
            move_game_installation(&src_dir, &src_dir),
            Err(RunnerError::InvalidMoveTarget(_))
        ));

        let copy_dst = root.path().join("drive-b").join("game-copy-verified");
        let copied = move_game_installation_with_options(
            &src_dir,
            &copy_dst,
            false,
            None,
            copy_and_verify_file,
        )
        .unwrap();
        assert_eq!(copied.file_count, 2);
        assert_eq!(
            copied.moved_bytes,
            (payload_a.len() + payload_b.len()) as u64
        );
        assert!(!src_dir.exists());
        assert_eq!(fs::read(copy_dst.join("game.bin")).unwrap(), payload_a);
        assert_eq!(
            fs::read(copy_dst.join("assets").join("textures").join("atlas.pak")).unwrap(),
            payload_b
        );

        let renamed_dst = root.path().join("drive-c").join("game-renamed");
        let moved = move_game_installation(&copy_dst, &renamed_dst).unwrap();
        assert_eq!(moved.file_count, 2);
        assert_eq!(
            moved.moved_bytes,
            (payload_a.len() + payload_b.len()) as u64
        );
        assert!(!copy_dst.exists());
        assert!(renamed_dst.join("game.bin").is_file());
    }

    #[test]
    fn verify_all_files_checks_blake3_manifest_and_sha256_critical_files() {
        let dir = tempdir().unwrap();
        fs::create_dir_all(dir.path().join("data")).unwrap();

        let bin_bytes = b"main-game-binary";
        let pack_bytes = b"level-data-archive";
        let cfg_bytes = b"settings=default";

        fs::write(dir.path().join("game.bin"), bin_bytes).unwrap();
        fs::write(dir.path().join("data/level.pak"), pack_bytes).unwrap();
        fs::write(dir.path().join("data/config.ini"), cfg_bytes).unwrap();

        let mut manifest = build_manifest(
            "game.bin",
            ".",
            vec![CriticalFile {
                path: "game.bin".to_string(),
                sha256: sha256_bytes(bin_bytes),
            }],
            vec![],
            BTreeMap::new(),
        );
        manifest.payload.distribution.files_manifest = vec![
            FileHashEntry {
                path: "game.bin".to_string(),
                size: bin_bytes.len() as u64,
                blake3: blake3_bytes(bin_bytes),
            },
            FileHashEntry {
                path: "data/level.pak".to_string(),
                size: pack_bytes.len() as u64,
                blake3: blake3_bytes(pack_bytes),
            },
            FileHashEntry {
                path: "data/config.ini".to_string(),
                size: cfg_bytes.len() as u64,
                blake3: blake3_bytes(cfg_bytes),
            },
        ];

        let clean = verify_all_files(dir.path(), &manifest, None).unwrap();
        assert!(clean.ok);
        assert_eq!(clean.total_files, 3);
        assert_eq!(clean.verified_files, 3);
        assert!(clean.missing_files.is_empty());
        assert!(clean.corrupted_files.is_empty());
        assert!(clean.revocation_reason.is_none());

        fs::write(dir.path().join("data/level.pak"), b"level-data-archivX").unwrap();
        fs::remove_file(dir.path().join("data/config.ini")).unwrap();

        let damaged = verify_all_files(dir.path(), &manifest, None).unwrap();
        assert!(!damaged.ok);
        assert_eq!(damaged.total_files, 3);
        assert_eq!(damaged.verified_files, 1);
        assert_eq!(damaged.corrupted_files, vec!["data/level.pak".to_string()]);
        assert_eq!(damaged.missing_files, vec!["data/config.ini".to_string()]);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn launch_and_track_with_overrides_applies_extra_args_env_and_custom_executable() {
        let dir = tempdir().unwrap();
        let default_script = dir.path().join("default.sh");
        let custom_script = dir.path().join("custom.sh");
        let output_file = dir.path().join("out.txt");

        let default_body = b"#!/bin/sh\necho \"default:$MODE:$1:$2\" > out.txt\nexit 0\n";
        let custom_body = b"#!/bin/sh\necho \"custom:$MODE:$EXTRA:$1:$2\" > out.txt\nexit 0\n";

        fs::write(&default_script, default_body).unwrap();
        fs::write(&custom_script, custom_body).unwrap();
        make_executable(&default_script);
        make_executable(&custom_script);

        let mut base_env = BTreeMap::new();
        base_env.insert("MODE".to_string(), "base".to_string());

        let mut manifest = build_manifest(
            "default.sh",
            ".",
            vec![CriticalFile {
                path: "default.sh".to_string(),
                sha256: sha256_bytes(default_body),
            }],
            vec!["base-arg".to_string()],
            base_env,
        );

        let mut extra_env = BTreeMap::new();
        extra_env.insert("MODE".to_string(), "overridden".to_string());
        extra_env.insert("EXTRA".to_string(), "yes".to_string());

        let overrides = LaunchOverrides {
            extra_args: vec!["user-arg".to_string()],
            extra_env,
            custom_executable: Some("custom.sh".to_string()),
            proton_version: None,
        };

        let elapsed = launch_and_track_with_overrides(dir.path(), &manifest, None, &overrides)
            .await
            .unwrap();
        assert!(elapsed < 10);
        assert_eq!(
            fs::read_to_string(&output_file).unwrap().trim(),
            "custom:overridden:yes:base-arg:user-arg"
        );

        manifest.payload.launch.linux_compat = Some(LinuxCompat {
            runtime: "proton".to_string(),
            min_proton: Some("Proton-9".to_string()),
        });
        assert!(wants_proton(&manifest, &LaunchOverrides::default()));
        assert_eq!(
            resolved_proton_path(&manifest, &LaunchOverrides::default()).as_deref(),
            Some("Proton-9")
        );
        let proton_override = LaunchOverrides {
            proton_version: Some("GE-Proton9-12".to_string()),
            ..LaunchOverrides::default()
        };
        assert_eq!(
            resolved_proton_path(&manifest, &proton_override).as_deref(),
            Some("GE-Proton9-12")
        );
    }

    #[test]
    fn move_game_installation_rejects_nonempty_target_traversal_and_preserves_source_on_failure() {
        let root = tempdir().unwrap();
        let src_dir = root.path().join("game-src");
        fs::create_dir_all(src_dir.join("sub")).unwrap();
        fs::write(src_dir.join("a.bin"), b"alpha-data").unwrap();
        fs::write(src_dir.join("sub").join("b.bin"), b"beta-data").unwrap();

        let existing_non_empty = root.path().join("occupied");
        fs::create_dir_all(&existing_non_empty).unwrap();
        fs::write(existing_non_empty.join("keep.txt"), b"important").unwrap();
        assert!(matches!(
            move_game_installation(&src_dir, &existing_non_empty),
            Err(RunnerError::InvalidMoveTarget(_))
        ));
        assert!(src_dir.join("a.bin").is_file());
        assert_eq!(
            fs::read(existing_non_empty.join("keep.txt")).unwrap(),
            b"important"
        );

        let existing_file = root.path().join("plain-file");
        fs::write(&existing_file, b"file").unwrap();
        assert!(matches!(
            move_game_installation(&src_dir, &existing_file),
            Err(RunnerError::InvalidMoveTarget(_))
        ));

        let parent_traversal_into_child = root
            .path()
            .join("nonexistent-branch")
            .join("..")
            .join("game-src")
            .join("child");
        assert!(matches!(
            move_game_installation(&src_dir, &parent_traversal_into_child),
            Err(RunnerError::InvalidMoveTarget(_))
        ));

        let insufficient_dst = root.path().join("tiny-disk").join("game");
        assert!(matches!(
            move_game_installation_with_options(
                &src_dir,
                &insufficient_dst,
                false,
                Some((1_000, 4)),
                copy_and_verify_file,
            ),
            Err(RunnerError::InsufficientSpace { .. })
        ));
        assert!(src_dir.join("a.bin").is_file());
        assert!(!insufficient_dst.exists());

        fn fail_on_beta(src: &Path, dst: &Path, rel: &Path) -> Result<u64, RunnerError> {
            if rel.to_string_lossy().contains("b.bin") {
                fs::write(dst, b"corrupted")?;
                return Err(RunnerError::HashMismatch(vec![rel.display().to_string()]));
            }
            copy_and_verify_file(src, dst, rel)
        }

        let failed_dst = root.path().join("failed-copy").join("game");
        assert!(matches!(
            move_game_installation_with_options(
                &src_dir,
                &failed_dst,
                false,
                None,
                fail_on_beta,
            ),
            Err(RunnerError::HashMismatch(_))
        ));
        assert!(src_dir.join("a.bin").is_file());
        assert!(src_dir.join("sub").join("b.bin").is_file());
        assert!(!failed_dst.exists());
    }

    #[test]
    fn windows_verbatim_prefix_normalization_and_mount_matching() {
        assert_eq!(
            strip_windows_verbatim_str(r"\\?\C:\Users\Alice\Games"),
            r"C:\Users\Alice\Games"
        );
        assert_eq!(
            strip_windows_verbatim_str(r"\\?\UNC\fileserver\depot\Game"),
            r"\\fileserver\depot\Game"
        );
        assert_eq!(strip_windows_verbatim_str("/games/depot"), "/games/depot");

        let root_match = windows_mount_match_len(r"\\?\C:\Users\Alice\Games", r"C:\");
        let sub_match = windows_mount_match_len(r"\\?\C:\Users\Alice\Games", r"c:\users\alice");
        assert!(root_match.is_some());
        assert!(sub_match.is_some());
        assert!(sub_match.unwrap() > root_match.unwrap());

        assert!(windows_mount_match_len(r"\\?\D:\Games", r"C:\").is_none());
        assert!(windows_mount_match_len(r"\\?\C:\Games2\Title", r"C:\Games").is_none());
        assert!(
            windows_mount_match_len(r"\\?\UNC\fileserver\depot\Title", r"\\fileserver\depot")
                .is_some()
        );
        assert!(
            windows_mount_match_len(r"\\?\UNC\fileserver\depot2\Title", r"\\fileserver\depot")
                .is_none()
        );
    }

    #[test]
    fn verify_all_files_rejects_path_traversal_and_escaping_symlinks() {
        let outer = tempdir().unwrap();
        let install_dir = outer.path().join("install");
        fs::create_dir_all(&install_dir).unwrap();
        let secret = outer.path().join("outside.txt");
        fs::write(&secret, b"secret-content").unwrap();
        fs::write(install_dir.join("game.bin"), b"ok").unwrap();

        let mut traversal_manifest = build_manifest("game.bin", ".", vec![], vec![], BTreeMap::new());
        traversal_manifest.payload.distribution.files_manifest = vec![FileHashEntry {
            path: "../outside.txt".to_string(),
            size: 14,
            blake3: blake3_bytes(b"secret-content"),
        }];
        assert!(matches!(
            verify_all_files(&install_dir, &traversal_manifest, None),
            Err(RunnerError::Spec(SpecError::UnsafePath(_)))
        ));

        #[cfg(unix)]
        {
            let escape_link = install_dir.join("linked.txt");
            std::os::unix::fs::symlink(&secret, &escape_link).unwrap();
            let mut symlink_manifest =
                build_manifest("game.bin", ".", vec![], vec![], BTreeMap::new());
            symlink_manifest.payload.distribution.files_manifest = vec![FileHashEntry {
                path: "linked.txt".to_string(),
                size: 14,
                blake3: blake3_bytes(b"secret-content"),
            }];
            assert!(matches!(
                verify_all_files(&install_dir, &symlink_manifest, None),
                Err(RunnerError::PathEscape(_))
            ));
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn launch_and_track_with_overrides_enforces_revocations_and_safe_custom_executable() {
        let outer = tempdir().unwrap();
        let install_dir = outer.path().join("game");
        fs::create_dir_all(&install_dir).unwrap();

        let default_script = install_dir.join("default.sh");
        let marker = install_dir.join("ran.txt");
        let default_body = b"#!/bin/sh\necho ran > ran.txt\nexit 0\n";
        fs::write(&default_script, default_body).unwrap();
        make_executable(&default_script);

        let outside_script = outer.path().join("outside.sh");
        fs::write(&outside_script, default_body).unwrap();
        make_executable(&outside_script);

        let escape_link = install_dir.join("escape.sh");
        std::os::unix::fs::symlink(&outside_script, &escape_link).unwrap();

        let manifest = build_manifest(
            "default.sh",
            ".",
            vec![CriticalFile {
                path: "default.sh".to_string(),
                sha256: sha256_bytes(default_body),
            }],
            vec![],
            BTreeMap::new(),
        );

        let revocations = RevocationList {
            payload: RevocationPayload {
                schema_version: SCHEMA_VERSION,
                source_id: "depot-main".to_string(),
                seq: 2,
                expires_at: Utc::now() + Duration::days(1),
                revoked_releases: vec![RevokedRelease {
                    game_id: "tiny-game".to_string(),
                    version: "*".to_string(),
                    platform: "*".to_string(),
                    reason: "revoked before launch".to_string(),
                    revoked_at: Utc::now(),
                }],
                revoked_keys: vec![],
            },
            signatures: vec![],
        };

        let revoked_err = launch_and_track_with_overrides(
            &install_dir,
            &manifest,
            Some(&revocations),
            &LaunchOverrides::default(),
        )
        .await
        .unwrap_err();
        assert!(matches!(revoked_err, RunnerError::Revoked(ref r) if r == "revoked before launch"));
        assert!(!marker.exists());

        let abs_override = LaunchOverrides {
            custom_executable: Some(outside_script.to_string_lossy().into_owned()),
            ..LaunchOverrides::default()
        };
        assert!(matches!(
            launch_and_track_with_overrides(&install_dir, &manifest, None, &abs_override).await,
            Err(RunnerError::Spec(SpecError::UnsafePath(_)))
        ));

        let traversal_override = LaunchOverrides {
            custom_executable: Some("../outside.sh".to_string()),
            ..LaunchOverrides::default()
        };
        assert!(matches!(
            launch_and_track_with_overrides(&install_dir, &manifest, None, &traversal_override)
                .await,
            Err(RunnerError::Spec(SpecError::UnsafePath(_)))
        ));

        let symlink_override = LaunchOverrides {
            custom_executable: Some("escape.sh".to_string()),
            ..LaunchOverrides::default()
        };
        assert!(matches!(
            launch_and_track_with_overrides(&install_dir, &manifest, None, &symlink_override).await,
            Err(RunnerError::PathEscape(_))
        ));
        assert!(!marker.exists());
    }

    #[test]
    fn uninstall_game_dir_blocks_temp_cwd_empty_and_symlinks() {
        assert!(matches!(
            uninstall_game_dir(Path::new("")),
            Err(RunnerError::PathEscape(_))
        ));
        assert!(matches!(
            uninstall_game_dir(Path::new(".")),
            Err(RunnerError::PathEscape(_))
        ));
        assert!(matches!(
            uninstall_game_dir(&std::env::temp_dir()),
            Err(RunnerError::PathEscape(_))
        ));
        if let Ok(cwd) = std::env::current_dir() {
            assert!(matches!(
                uninstall_game_dir(&cwd),
                Err(RunnerError::PathEscape(_))
            ));
        }

        #[cfg(unix)]
        {
            let dir = tempdir().unwrap();
            let real_dir = dir.path().join("real");
            fs::create_dir_all(&real_dir).unwrap();
            let link_dir = dir.path().join("link-to-real");
            std::os::unix::fs::symlink(&real_dir, &link_dir).unwrap();
            assert!(matches!(
                uninstall_game_dir(&link_dir),
                Err(RunnerError::PathEscape(_))
            ));
            assert!(real_dir.exists());
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn build_tokio_launch_command_wraps_windows_exe_with_mock_compat_runner() {
        let dir = tempdir().unwrap();
        let fake_exe = dir.path().join("game.exe");
        fs::write(&fake_exe, b"MZ").unwrap();

        let fake_wine = dir.path().join("mock-wine.sh");
        let wine_out = dir.path().join("wine_out.txt");
        fs::write(&fake_wine, b"#!/bin/sh\necho \"$1|$2|$USER_FLAG\" > wine_out.txt\nexit 0\n")
            .unwrap();
        make_executable(&fake_wine);

        let fake_proton = dir.path().join("mock-proton.sh");
        let proton_out = dir.path().join("proton_out.txt");
        fs::write(
            &fake_proton,
            b"#!/bin/sh\necho \"$1|$2|$3|$STEAM_COMPAT_DATA_PATH\" > proton_out.txt\nexit 0\n",
        )
        .unwrap();
        make_executable(&fake_proton);

        let runners = vec![
            CompatRunnerInfo {
                id: "crossover".to_string(),
                name: "CrossOver".to_string(),
                kind: "crossover".to_string(),
                executable_path: fake_wine.to_string_lossy().into_owned(),
                platform: "macos".to_string(),
            },
            CompatRunnerInfo {
                id: "ge-proton9-20".to_string(),
                name: "GE-Proton9-20".to_string(),
                kind: "ge-proton".to_string(),
                executable_path: fake_proton.to_string_lossy().into_owned(),
                platform: "linux".to_string(),
            },
        ];

        let manifest = build_manifest("game.exe", ".", vec![], vec![], BTreeMap::new());
        let mut env = BTreeMap::new();
        env.insert("USER_FLAG".to_string(), "hi".to_string());

        let cx_overrides = LaunchOverrides {
            proton_version: Some("CrossOver".to_string()),
            ..LaunchOverrides::default()
        };
        let mut cx_cmd = build_tokio_launch_command_with_runners(
            &fake_exe,
            dir.path(),
            &["--safe".to_string()],
            &env,
            &manifest,
            &cx_overrides,
            &runners,
        );
        let status = cx_cmd.status().await.unwrap();
        assert!(status.success());
        assert_eq!(
            fs::read_to_string(&wine_out).unwrap().trim(),
            format!("{}|--safe|hi", fake_exe.display())
        );

        let mut proton_env = BTreeMap::new();
        proton_env.insert(
            "STEAM_COMPAT_DATA_PATH".to_string(),
            "/custom/compat/prefix".to_string(),
        );
        let proton_overrides = LaunchOverrides {
            proton_version: Some("ge-proton9-20".to_string()),
            ..LaunchOverrides::default()
        };
        let mut proton_cmd = build_tokio_launch_command_with_runners(
            &fake_exe,
            dir.path(),
            &["--dx12".to_string()],
            &proton_env,
            &manifest,
            &proton_overrides,
            &runners,
        );
        let proton_status = proton_cmd.status().await.unwrap();
        assert!(proton_status.success());
        assert_eq!(
            fs::read_to_string(&proton_out).unwrap().trim(),
            format!("run|{}|--dx12|/custom/compat/prefix", fake_exe.display())
        );
    }
}
