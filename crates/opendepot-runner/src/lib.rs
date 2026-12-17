use chrono::{DateTime, Utc};
use opendepot_spec::{ManifestDocument, RevocationList, SpecError, validate_safe_relative_path};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;
use std::time::Instant;
use thiserror::Error;
use tokio::process::Command as TokioCommand;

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
    let (executable, working_dir) = prepare_verified_launch(install_dir, manifest, revocations)?;
    let started = Instant::now();
    let mut child = TokioCommand::new(&executable)
        .current_dir(&working_dir)
        .args(&manifest.payload.launch.args)
        .envs(&manifest.payload.launch.env)
        .spawn()?;
    let _status = child.wait().await?;
    Ok(started.elapsed().as_secs())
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
    if install_dir == Path::new("/") {
        return Err(RunnerError::PathEscape(install_dir.display().to_string()));
    }

    let home = current_home_dir();
    if let Some(ref home_dir) = home
        && install_dir == home_dir
    {
        return Err(RunnerError::PathEscape(install_dir.display().to_string()));
    }

    let canonical = match fs::canonicalize(install_dir) {
        Ok(p) => p,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(RunnerError::Io(err)),
    };

    if canonical.parent().is_none() {
        return Err(RunnerError::PathEscape(canonical.display().to_string()));
    }

    if let Some(home_dir) = home
        && let Ok(canonical_home) = fs::canonicalize(&home_dir)
        && canonical_home.starts_with(&canonical)
    {
        return Err(RunnerError::PathEscape(canonical.display().to_string()));
    }

    if let Ok(canonical_tmp) = fs::canonicalize(std::env::temp_dir())
        && canonical == canonical_tmp
    {
        return Err(RunnerError::PathEscape(canonical.display().to_string()));
    }

    fs::remove_dir_all(&canonical)?;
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
        if let Some(rest) = raw.strip_prefix("~/") {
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
        CriticalFile, DistributionInfo, ExternalIds, GameMetadata, LaunchConfig, ManifestPayload,
        RevocationPayload, RevokedRelease, SCHEMA_VERSION, SavePathRule,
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
}
