use crate::RunnerError;
use opendepot_spec::validate_safe_relative_path;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use walkdir::WalkDir;
use zip::ZipArchive;

const MODS_METADATA_DIR: &str = ".peerdeck-mods";
const STAGING_SUBDIR: &str = "staging";
const BACKUPS_SUBDIR: &str = "backups";
const MANIFESTS_SUBDIR: &str = "manifests";
const MAX_MOD_ID_LEN: usize = 64;
const MAX_MOD_FILES: usize = 20_000;
const MAX_MOD_TOTAL_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const MAX_MOD_CONFLICTS_REPORTED: usize = 200;

static TEMP_FILE_COUNTER: AtomicU64 = AtomicU64::new(1);

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstalledModManifest {
    pub mod_id: String,
    pub name: String,
    pub target_subdir: String,
    pub files: Vec<String>,
    pub backed_up_files: Vec<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModFileConflict {
    pub rel_path: String,
    pub mod_ids: Vec<String>,
    pub mod_names: Vec<String>,
    pub winning_mod_id: String,
    pub winning_mod_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModConflictReport {
    pub total_conflicts: usize,
    pub conflicting_mod_ids: Vec<String>,
    pub conflicts: Vec<ModFileConflict>,
}

pub fn install_mod_from_path(
    game_install_dir: &Path,
    mod_source: &Path,
    mod_id: &str,
    name: &str,
    target_subdir: &str,
) -> Result<InstalledModManifest, RunnerError> {
    validate_mod_id(mod_id)?;
    let normalized_subdir = validate_and_normalize_target_subdir(target_subdir)?;
    let canonical_game_root = resolve_canonical_game_root(game_install_dir)?;

    let source_meta = fs::symlink_metadata(mod_source).map_err(|err| {
        if err.kind() == ErrorKind::NotFound {
            RunnerError::ModError(format!(
                "mod source does not exist: {}",
                mod_source.display()
            ))
        } else {
            RunnerError::Io(err)
        }
    })?;
    if source_meta.file_type().is_symlink() {
        return Err(RunnerError::PathEscape(mod_source.display().to_string()));
    }

    if !normalized_subdir.is_empty() {
        ensure_no_symlink_under(&canonical_game_root, &normalized_subdir)?;
    }

    let staging_base = ensure_dir_no_symlink(
        &canonical_game_root,
        &format!("{MODS_METADATA_DIR}/{STAGING_SUBDIR}"),
    )?;
    let backups_base = ensure_dir_no_symlink(
        &canonical_game_root,
        &format!("{MODS_METADATA_DIR}/{BACKUPS_SUBDIR}"),
    )?;
    let manifests_base = ensure_dir_no_symlink(
        &canonical_game_root,
        &format!("{MODS_METADATA_DIR}/{MANIFESTS_SUBDIR}"),
    )?;

    let temp_staging_name = format!(
        ".tmp-{mod_id}-{}-{}",
        std::process::id(),
        TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    let temp_staging_dir = staging_base.join(&temp_staging_name);
    if temp_staging_dir.exists() {
        let _ = fs::remove_dir_all(&temp_staging_dir);
    }
    fs::create_dir_all(&temp_staging_dir)?;
    let canonical_temp_staging = fs::canonicalize(&temp_staging_dir)?;

    let stage_result = if source_meta.file_type().is_dir() {
        stage_from_directory(mod_source, &canonical_temp_staging, &normalized_subdir)
    } else if source_meta.file_type().is_file() {
        stage_from_zip(mod_source, &canonical_temp_staging, &normalized_subdir)
    } else {
        Err(RunnerError::ModError(format!(
            "unsupported mod source type: {}",
            mod_source.display()
        )))
    };

    let staged_files = match stage_result {
        Ok(files) => files,
        Err(err) => {
            let _ = fs::remove_dir_all(&temp_staging_dir);
            return Err(err);
        }
    };

    let manifest_path = manifests_base.join(format!("{mod_id}.json"));
    if symlink_exists_non_symlink(&manifest_path)?
        && let Err(err) = set_mod_enabled(&canonical_game_root, mod_id, false)
    {
        let _ = fs::remove_dir_all(&temp_staging_dir);
        return Err(err);
    }

    let final_staging_dir = staging_base.join(mod_id);
    remove_dir_if_exists_safe(&final_staging_dir)?;
    if let Err(err) = fs::rename(&temp_staging_dir, &final_staging_dir) {
        let _ = fs::remove_dir_all(&temp_staging_dir);
        return Err(RunnerError::Io(err));
    }

    let mod_backup_dir = backups_base.join(mod_id);
    remove_dir_if_exists_safe(&mod_backup_dir)?;

    let mut applied_files: Vec<String> = Vec::new();
    let mut backed_up_files: Vec<String> = Vec::new();

    let apply_result: Result<(), RunnerError> = (|| {
        for rel_path in &staged_files {
            let target_rel = join_rel(&normalized_subdir, rel_path);
            let target_path = ensure_no_symlink_under(&canonical_game_root, &target_rel)?;

            match fs::symlink_metadata(&target_path) {
                Ok(meta) => {
                    if meta.file_type().is_symlink() {
                        return Err(RunnerError::PathEscape(target_rel));
                    }
                    if meta.file_type().is_dir() {
                        return Err(RunnerError::ModError(format!(
                            "cannot overwrite directory with mod file: {target_rel}"
                        )));
                    }
                    if meta.file_type().is_file() {
                        let backup_rel =
                            format!("{MODS_METADATA_DIR}/{BACKUPS_SUBDIR}/{mod_id}/{rel_path}");
                        let backup_path =
                            ensure_no_symlink_under(&canonical_game_root, &backup_rel)?;
                        if !backup_path.exists() {
                            if let Some(parent_rel) = parent_rel_str(&backup_rel) {
                                ensure_dir_no_symlink(&canonical_game_root, parent_rel)?;
                            }
                            atomic_copy_file(&target_path, &backup_path, &canonical_game_root)?;
                        }
                        if !backed_up_files.iter().any(|p| p == rel_path) {
                            backed_up_files.push(rel_path.clone());
                        }
                    }
                }
                Err(err) if err.kind() == ErrorKind::NotFound => {}
                Err(err) => return Err(RunnerError::Io(err)),
            }

            if let Some(parent_rel) = parent_rel_str(&target_rel) {
                ensure_dir_no_symlink(&canonical_game_root, parent_rel)?;
            }

            let staged_path = final_staging_dir.join(rel_path);
            atomic_copy_file(&staged_path, &target_path, &canonical_game_root)?;
            applied_files.push(rel_path.clone());
        }
        Ok(())
    })();

    if let Err(err) = apply_result {
        rollback_partial_apply(
            &canonical_game_root,
            &normalized_subdir,
            &mod_backup_dir,
            &applied_files,
            &backed_up_files,
        );
        let _ = remove_dir_if_exists_safe(&final_staging_dir);
        let _ = remove_dir_if_exists_safe(&mod_backup_dir);
        return Err(err);
    }

    let manifest = InstalledModManifest {
        mod_id: mod_id.to_string(),
        name: name.to_string(),
        target_subdir: normalized_subdir.clone(),
        files: staged_files,
        backed_up_files: backed_up_files.clone(),
        enabled: true,
    };

    if let Err(err) = write_manifest_atomic(&canonical_game_root, &manifest_path, &manifest) {
        rollback_partial_apply(
            &canonical_game_root,
            &normalized_subdir,
            &mod_backup_dir,
            &applied_files,
            &backed_up_files,
        );
        let _ = remove_dir_if_exists_safe(&final_staging_dir);
        let _ = remove_dir_if_exists_safe(&mod_backup_dir);
        return Err(err);
    }

    Ok(manifest)
}

pub fn set_mod_enabled(
    game_install_dir: &Path,
    mod_id: &str,
    enabled: bool,
) -> Result<(), RunnerError> {
    validate_mod_id(mod_id)?;
    let canonical_game_root = resolve_canonical_game_root(game_install_dir)?;

    let manifest_rel = format!("{MODS_METADATA_DIR}/{MANIFESTS_SUBDIR}/{mod_id}.json");
    let manifest_path = ensure_no_symlink_under(&canonical_game_root, &manifest_rel)?;
    let mut manifest = read_and_validate_manifest(&manifest_path, mod_id)?;
    if manifest.enabled == enabled {
        return Ok(());
    }

    let staging_rel_base = format!("{MODS_METADATA_DIR}/{STAGING_SUBDIR}/{mod_id}");
    let backup_rel_base = format!("{MODS_METADATA_DIR}/{BACKUPS_SUBDIR}/{mod_id}");

    if !enabled {
        let mut removed_target_paths: Vec<PathBuf> = Vec::new();
        for rel_path in &manifest.files {
            let target_rel = join_rel(&manifest.target_subdir, rel_path);
            let target_path = ensure_no_symlink_under(&canonical_game_root, &target_rel)?;
            match fs::symlink_metadata(&target_path) {
                Ok(meta) => {
                    if meta.file_type().is_symlink() {
                        return Err(RunnerError::PathEscape(target_rel));
                    }
                    if meta.file_type().is_file() {
                        fs::remove_file(&target_path)?;
                        removed_target_paths.push(target_path);
                    }
                }
                Err(err) if err.kind() == ErrorKind::NotFound => {
                    removed_target_paths.push(target_path);
                }
                Err(err) => return Err(RunnerError::Io(err)),
            }
        }

        for rel_path in &manifest.backed_up_files {
            let backup_rel = format!("{backup_rel_base}/{rel_path}");
            let backup_path = ensure_no_symlink_under(&canonical_game_root, &backup_rel)?;
            match fs::symlink_metadata(&backup_path) {
                Ok(meta) if meta.file_type().is_symlink() => {
                    return Err(RunnerError::PathEscape(backup_rel));
                }
                Ok(meta) if meta.file_type().is_file() => {
                    let target_rel = join_rel(&manifest.target_subdir, rel_path);
                    let target_path = ensure_no_symlink_under(&canonical_game_root, &target_rel)?;
                    if let Some(parent_rel) = parent_rel_str(&target_rel) {
                        ensure_dir_no_symlink(&canonical_game_root, parent_rel)?;
                    }
                    atomic_copy_file(&backup_path, &target_path, &canonical_game_root)?;
                }
                Ok(_) => {}
                Err(err) if err.kind() == ErrorKind::NotFound => {}
                Err(err) => return Err(RunnerError::Io(err)),
            }
        }

        cleanup_empty_dirs(&canonical_game_root, &removed_target_paths);
        manifest.enabled = false;
        write_manifest_atomic(&canonical_game_root, &manifest_path, &manifest)?;
        return Ok(());
    }

    let mod_backup_dir = ensure_no_symlink_under(&canonical_game_root, &backup_rel_base)?;
    let mut applied_files: Vec<String> = Vec::new();
    let mut newly_backed_up: Vec<String> = Vec::new();

    let apply_result: Result<(), RunnerError> = (|| {
        for rel_path in &manifest.files {
            let staged_rel = format!("{staging_rel_base}/{rel_path}");
            let staged_path = ensure_no_symlink_under(&canonical_game_root, &staged_rel)?;
            let staged_meta = fs::symlink_metadata(&staged_path).map_err(|err| {
                if err.kind() == ErrorKind::NotFound {
                    RunnerError::ModError(format!("missing staged mod file: {rel_path}"))
                } else {
                    RunnerError::Io(err)
                }
            })?;
            if staged_meta.file_type().is_symlink() {
                return Err(RunnerError::PathEscape(staged_rel));
            }
            if !staged_meta.file_type().is_file() {
                return Err(RunnerError::ModError(format!(
                    "staged mod entry is not a regular file: {rel_path}"
                )));
            }

            let target_rel = join_rel(&manifest.target_subdir, rel_path);
            let target_path = ensure_no_symlink_under(&canonical_game_root, &target_rel)?;

            match fs::symlink_metadata(&target_path) {
                Ok(meta) => {
                    if meta.file_type().is_symlink() {
                        return Err(RunnerError::PathEscape(target_rel));
                    }
                    if meta.file_type().is_dir() {
                        return Err(RunnerError::ModError(format!(
                            "cannot overwrite directory with mod file: {target_rel}"
                        )));
                    }
                    if meta.file_type().is_file() {
                        let backup_rel = format!("{backup_rel_base}/{rel_path}");
                        let backup_path =
                            ensure_no_symlink_under(&canonical_game_root, &backup_rel)?;
                        if !backup_path.exists() {
                            if let Some(parent_rel) = parent_rel_str(&backup_rel) {
                                ensure_dir_no_symlink(&canonical_game_root, parent_rel)?;
                            }
                            atomic_copy_file(&target_path, &backup_path, &canonical_game_root)?;
                        }
                        if !newly_backed_up.iter().any(|p| p == rel_path) {
                            newly_backed_up.push(rel_path.clone());
                        }
                    }
                }
                Err(err) if err.kind() == ErrorKind::NotFound => {}
                Err(err) => return Err(RunnerError::Io(err)),
            }

            if let Some(parent_rel) = parent_rel_str(&target_rel) {
                ensure_dir_no_symlink(&canonical_game_root, parent_rel)?;
            }
            atomic_copy_file(&staged_path, &target_path, &canonical_game_root)?;
            applied_files.push(rel_path.clone());
        }
        Ok(())
    })();

    if let Err(err) = apply_result {
        let mut restore_list = manifest.backed_up_files.clone();
        for item in &newly_backed_up {
            if !restore_list.iter().any(|p| p == item) {
                restore_list.push(item.clone());
            }
        }
        rollback_partial_apply(
            &canonical_game_root,
            &manifest.target_subdir,
            &mod_backup_dir,
            &applied_files,
            &restore_list,
        );
        return Err(err);
    }

    for item in newly_backed_up {
        if !manifest.backed_up_files.iter().any(|p| p == &item) {
            manifest.backed_up_files.push(item);
        }
    }
    manifest.enabled = true;
    write_manifest_atomic(&canonical_game_root, &manifest_path, &manifest)?;

    Ok(())
}

pub fn uninstall_mod(game_install_dir: &Path, mod_id: &str) -> Result<(), RunnerError> {
    validate_mod_id(mod_id)?;
    let canonical_game_root = resolve_canonical_game_root(game_install_dir)?;

    let manifest_rel = format!("{MODS_METADATA_DIR}/{MANIFESTS_SUBDIR}/{mod_id}.json");
    let manifest_path = ensure_no_symlink_under(&canonical_game_root, &manifest_rel)?;
    if symlink_exists_non_symlink(&manifest_path)? {
        set_mod_enabled(&canonical_game_root, mod_id, false)?;
    }

    let staging_rel = format!("{MODS_METADATA_DIR}/{STAGING_SUBDIR}/{mod_id}");
    let staging_dir = ensure_no_symlink_under(&canonical_game_root, &staging_rel)?;
    remove_dir_if_exists_safe(&staging_dir)?;

    let backups_rel = format!("{MODS_METADATA_DIR}/{BACKUPS_SUBDIR}/{mod_id}");
    let backups_dir = ensure_no_symlink_under(&canonical_game_root, &backups_rel)?;
    remove_dir_if_exists_safe(&backups_dir)?;

    remove_file_if_exists_safe(&manifest_path)?;
    Ok(())
}

pub fn detect_mod_conflicts(
    game_install_dir: &Path,
    ordered_mods: &[(String, String, bool)],
) -> Result<ModConflictReport, RunnerError> {
    let canonical_game_root = resolve_canonical_game_root(game_install_dir)?;
    let mut file_owners: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();

    for (mod_id, name, enabled) in ordered_mods {
        if !*enabled {
            continue;
        }
        validate_mod_id(mod_id)?;
        let manifest_rel = format!("{MODS_METADATA_DIR}/{MANIFESTS_SUBDIR}/{mod_id}.json");
        let manifest_path = ensure_no_symlink_under(&canonical_game_root, &manifest_rel)?;
        if !symlink_exists_non_symlink(&manifest_path)? {
            continue;
        }
        let manifest = match read_and_validate_manifest(&manifest_path, mod_id) {
            Ok(m) => m,
            Err(RunnerError::Io(err)) if err.kind() == ErrorKind::NotFound => continue,
            Err(err) => return Err(err),
        };
        let display_name = if name.trim().is_empty() {
            manifest.name.clone()
        } else {
            name.clone()
        };
        for rel_path in &manifest.files {
            let target_rel = join_rel(&manifest.target_subdir, rel_path);
            let owners = file_owners.entry(target_rel).or_default();
            if !owners.iter().any(|(existing_id, _)| existing_id == mod_id) {
                owners.push((mod_id.clone(), display_name.clone()));
            }
        }
    }

    let mut total_conflicts = 0usize;
    let mut conflicting_ids_set: BTreeSet<String> = BTreeSet::new();
    let mut conflicts: Vec<ModFileConflict> = Vec::new();

    for (rel_path, owners) in file_owners {
        if owners.len() < 2 {
            continue;
        }
        total_conflicts += 1;
        for (mod_id, _) in &owners {
            conflicting_ids_set.insert(mod_id.clone());
        }
        if conflicts.len() < MAX_MOD_CONFLICTS_REPORTED
            && let Some((winning_mod_id, winning_mod_name)) = owners.last().cloned()
        {
            let mod_ids = owners.iter().map(|(id, _)| id.clone()).collect();
            let mod_names = owners.iter().map(|(_, n)| n.clone()).collect();
            conflicts.push(ModFileConflict {
                rel_path,
                mod_ids,
                mod_names,
                winning_mod_id,
                winning_mod_name,
            });
        }
    }

    Ok(ModConflictReport {
        total_conflicts,
        conflicting_mod_ids: conflicting_ids_set.into_iter().collect(),
        conflicts,
    })
}

pub fn reapply_mods_in_order(
    game_install_dir: &Path,
    prev_enabled_in_order: &[String],
    next_enabled_in_order: &[String],
) -> Result<(), RunnerError> {
    let canonical_game_root = resolve_canonical_game_root(game_install_dir)?;
    for mod_id in prev_enabled_in_order
        .iter()
        .chain(next_enabled_in_order.iter())
    {
        validate_mod_id(mod_id)?;
    }

    let mut disabled_prev: Vec<String> = Vec::new();
    for mod_id in prev_enabled_in_order.iter().rev() {
        match disable_mod_and_clear_backup(&canonical_game_root, mod_id) {
            Ok(true) => disabled_prev.push(mod_id.clone()),
            Ok(false) => {}
            Err(err) => {
                for restore_id in disabled_prev.iter().rev() {
                    let _ = clear_disabled_mod_backups(&canonical_game_root, restore_id);
                    let _ = set_mod_enabled(&canonical_game_root, restore_id, true);
                }
                return Err(err);
            }
        }
    }

    let mut applied_next: Vec<String> = Vec::new();
    for mod_id in next_enabled_in_order {
        let enable_step = clear_disabled_mod_backups(&canonical_game_root, mod_id)
            .and_then(|()| set_mod_enabled(&canonical_game_root, mod_id, true));
        match enable_step {
            Ok(()) => applied_next.push(mod_id.clone()),
            Err(err) => {
                for applied_id in applied_next.iter().rev() {
                    let _ = disable_mod_and_clear_backup(&canonical_game_root, applied_id);
                }
                for prev_id in prev_enabled_in_order {
                    let _ = clear_disabled_mod_backups(&canonical_game_root, prev_id);
                    let _ = set_mod_enabled(&canonical_game_root, prev_id, true);
                }
                return Err(err);
            }
        }
    }

    Ok(())
}

fn disable_mod_and_clear_backup(
    canonical_game_root: &Path,
    mod_id: &str,
) -> Result<bool, RunnerError> {
    let manifest_rel = format!("{MODS_METADATA_DIR}/{MANIFESTS_SUBDIR}/{mod_id}.json");
    let manifest_path = ensure_no_symlink_under(canonical_game_root, &manifest_rel)?;
    if !symlink_exists_non_symlink(&manifest_path)? {
        return Ok(false);
    }

    set_mod_enabled(canonical_game_root, mod_id, false)?;

    let backup_rel = format!("{MODS_METADATA_DIR}/{BACKUPS_SUBDIR}/{mod_id}");
    let backup_dir = ensure_no_symlink_under(canonical_game_root, &backup_rel)?;
    remove_dir_if_exists_safe(&backup_dir)?;

    let mut manifest = read_and_validate_manifest(&manifest_path, mod_id)?;
    if !manifest.backed_up_files.is_empty() {
        manifest.backed_up_files.clear();
        write_manifest_atomic(canonical_game_root, &manifest_path, &manifest)?;
    }

    Ok(true)
}

fn clear_disabled_mod_backups(
    canonical_game_root: &Path,
    mod_id: &str,
) -> Result<(), RunnerError> {
    let manifest_rel = format!("{MODS_METADATA_DIR}/{MANIFESTS_SUBDIR}/{mod_id}.json");
    let manifest_path = ensure_no_symlink_under(canonical_game_root, &manifest_rel)?;
    if !symlink_exists_non_symlink(&manifest_path)? {
        return Ok(());
    }
    let mut manifest = read_and_validate_manifest(&manifest_path, mod_id)?;
    if !manifest.enabled {
        let backup_rel = format!("{MODS_METADATA_DIR}/{BACKUPS_SUBDIR}/{mod_id}");
        let backup_dir = ensure_no_symlink_under(canonical_game_root, &backup_rel)?;
        remove_dir_if_exists_safe(&backup_dir)?;
        if !manifest.backed_up_files.is_empty() {
            manifest.backed_up_files.clear();
            write_manifest_atomic(canonical_game_root, &manifest_path, &manifest)?;
        }
    }
    Ok(())
}

fn validate_mod_id(mod_id: &str) -> Result<(), RunnerError> {
    if mod_id.is_empty() || mod_id.len() > MAX_MOD_ID_LEN {
        return Err(RunnerError::ModError(format!(
            "invalid mod_id length: {mod_id}"
        )));
    }
    if !mod_id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(RunnerError::ModError(format!("invalid mod_id: {mod_id}")));
    }
    Ok(())
}

fn validate_and_normalize_target_subdir(target_subdir: &str) -> Result<String, RunnerError> {
    if target_subdir.is_empty() {
        return Ok(String::new());
    }
    if target_subdir.contains('\0')
        || target_subdir.contains('\\')
        || target_subdir.contains(':')
        || target_subdir.starts_with('/')
    {
        return Err(RunnerError::PathEscape(target_subdir.to_string()));
    }
    let path = Path::new(target_subdir);
    if path.is_absolute() {
        return Err(RunnerError::PathEscape(target_subdir.to_string()));
    }
    let mut parts: Vec<String> = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg
                    .to_str()
                    .ok_or_else(|| RunnerError::PathEscape(target_subdir.to_string()))?;
                if s.is_empty() || s == "." || s == ".." {
                    return Err(RunnerError::PathEscape(target_subdir.to_string()));
                }
                parts.push(s.to_string());
            }
            Component::CurDir
            | Component::ParentDir
            | Component::RootDir
            | Component::Prefix(_) => {
                return Err(RunnerError::PathEscape(target_subdir.to_string()));
            }
        }
    }
    if parts.is_empty() {
        return Err(RunnerError::PathEscape(target_subdir.to_string()));
    }
    if parts[0].eq_ignore_ascii_case(MODS_METADATA_DIR) {
        return Err(RunnerError::PathEscape(target_subdir.to_string()));
    }
    let normalized = parts.join("/");
    validate_safe_relative_path(&normalized)
        .map_err(|_| RunnerError::PathEscape(target_subdir.to_string()))?;
    Ok(normalized)
}

fn validate_and_normalize_entry_rel_path(
    raw: &str,
    target_subdir: &str,
    allow_trailing_slash: bool,
) -> Result<String, RunnerError> {
    if raw.is_empty()
        || raw.contains('\0')
        || raw.contains(':')
        || raw.starts_with('/')
        || raw.starts_with('\\')
    {
        return Err(RunnerError::PathEscape(raw.to_string()));
    }
    let trimmed = if allow_trailing_slash {
        raw.trim_end_matches(['/', '\\'])
    } else {
        if raw.ends_with('/') || raw.ends_with('\\') {
            return Err(RunnerError::PathEscape(raw.to_string()));
        }
        raw
    };
    if trimmed.is_empty() {
        return Err(RunnerError::PathEscape(raw.to_string()));
    }
    let mut parts: Vec<&str> = Vec::new();
    for segment in trimmed.split(['/', '\\']) {
        if segment.is_empty() || segment == ".." {
            return Err(RunnerError::PathEscape(raw.to_string()));
        }
        if segment == "." {
            continue;
        }
        parts.push(segment);
    }
    if parts.is_empty() {
        return Err(RunnerError::PathEscape(raw.to_string()));
    }
    if target_subdir.is_empty() && parts[0].eq_ignore_ascii_case(MODS_METADATA_DIR) {
        return Err(RunnerError::PathEscape(raw.to_string()));
    }
    let normalized = parts.join("/");
    validate_safe_relative_path(&normalized)
        .map_err(|_| RunnerError::PathEscape(raw.to_string()))?;
    Ok(normalized)
}

fn resolve_canonical_game_root(game_install_dir: &Path) -> Result<PathBuf, RunnerError> {
    let meta = fs::symlink_metadata(game_install_dir)?;
    if meta.file_type().is_symlink() {
        return Err(RunnerError::PathEscape(
            game_install_dir.display().to_string(),
        ));
    }
    if !meta.file_type().is_dir() {
        return Err(RunnerError::ModError(format!(
            "game install path is not a directory: {}",
            game_install_dir.display()
        )));
    }
    Ok(fs::canonicalize(game_install_dir)?)
}

fn ensure_no_symlink_under(canonical_root: &Path, rel: &str) -> Result<PathBuf, RunnerError> {
    let mut current = canonical_root.to_path_buf();
    if rel.is_empty() {
        return Ok(current);
    }
    for segment in rel.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(RunnerError::PathEscape(rel.to_string()));
        }
        current.push(segment);
        match fs::symlink_metadata(&current) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(RunnerError::PathEscape(rel.to_string()));
                }
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => return Err(RunnerError::Io(err)),
        }
    }
    Ok(current)
}

fn ensure_dir_no_symlink(canonical_root: &Path, rel_dir: &str) -> Result<PathBuf, RunnerError> {
    let mut current = canonical_root.to_path_buf();
    if rel_dir.is_empty() {
        return Ok(current);
    }
    for segment in rel_dir.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(RunnerError::PathEscape(rel_dir.to_string()));
        }
        current.push(segment);
        match fs::symlink_metadata(&current) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(RunnerError::PathEscape(rel_dir.to_string()));
                }
                if !meta.file_type().is_dir() {
                    return Err(RunnerError::ModError(format!(
                        "expected directory at {}",
                        current.display()
                    )));
                }
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {
                fs::create_dir(&current)?;
            }
            Err(err) => return Err(RunnerError::Io(err)),
        }
    }
    let canonical = fs::canonicalize(&current)?;
    if !canonical.starts_with(canonical_root) {
        return Err(RunnerError::PathEscape(rel_dir.to_string()));
    }
    Ok(canonical)
}

fn join_rel(prefix: &str, rel: &str) -> String {
    if prefix.is_empty() {
        rel.to_string()
    } else {
        format!("{prefix}/{rel}")
    }
}

fn parent_rel_str(rel: &str) -> Option<&str> {
    rel.rfind('/').map(|idx| &rel[..idx])
}

fn symlink_exists_non_symlink(path: &Path) -> Result<bool, RunnerError> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(RunnerError::PathEscape(path.display().to_string()));
            }
            Ok(true)
        }
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(false),
        Err(err) => Err(RunnerError::Io(err)),
    }
}

fn remove_dir_if_exists_safe(path: &Path) -> Result<(), RunnerError> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(RunnerError::PathEscape(path.display().to_string()));
            }
            if meta.file_type().is_dir() {
                fs::remove_dir_all(path)?;
            } else {
                fs::remove_file(path)?;
            }
            Ok(())
        }
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(RunnerError::Io(err)),
    }
}

fn remove_file_if_exists_safe(path: &Path) -> Result<(), RunnerError> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(RunnerError::PathEscape(path.display().to_string()));
            }
            fs::remove_file(path)?;
            Ok(())
        }
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(RunnerError::Io(err)),
    }
}

fn stage_from_directory(
    mod_source: &Path,
    canonical_staging_dir: &Path,
    target_subdir: &str,
) -> Result<Vec<String>, RunnerError> {
    let mut staged_files: BTreeSet<String> = BTreeSet::new();
    let mut total_files = 0usize;
    let mut total_bytes = 0u64;
    let mut buf = [0u8; 64 * 1024];

    for entry in WalkDir::new(mod_source)
        .follow_links(false)
        .sort_by_file_name()
    {
        let entry = entry.map_err(|err| {
            RunnerError::Io(
                err.into_io_error()
                    .unwrap_or_else(|| std::io::Error::other("walkdir error")),
            )
        })?;
        if entry.depth() == 0 {
            continue;
        }
        let file_type = entry.file_type();
        if file_type.is_symlink() {
            return Err(RunnerError::PathEscape(entry.path().display().to_string()));
        }

        let rel_path_raw = entry
            .path()
            .strip_prefix(mod_source)
            .map_err(|_| RunnerError::PathEscape(entry.path().display().to_string()))?;
        let mut raw_parts: Vec<String> = Vec::new();
        for comp in rel_path_raw.components() {
            match comp {
                Component::Normal(s) => {
                    let s_str = s.to_str().ok_or_else(|| {
                        RunnerError::PathEscape(entry.path().display().to_string())
                    })?;
                    raw_parts.push(s_str.to_string());
                }
                _ => {
                    return Err(RunnerError::PathEscape(entry.path().display().to_string()));
                }
            }
        }
        let joined = raw_parts.join("/");

        if file_type.is_dir() {
            let _ = validate_and_normalize_entry_rel_path(&joined, target_subdir, true)?;
            continue;
        }
        if !file_type.is_file() {
            return Err(RunnerError::ModError(format!(
                "unsupported non-regular file in mod directory: {}",
                entry.path().display()
            )));
        }

        let rel_normalized = validate_and_normalize_entry_rel_path(&joined, target_subdir, false)?;

        total_files += 1;
        if total_files > MAX_MOD_FILES {
            return Err(RunnerError::ModError(format!(
                "mod exceeds maximum file count of {MAX_MOD_FILES}"
            )));
        }

        if let Some(parent_rel) = parent_rel_str(&rel_normalized) {
            ensure_dir_no_symlink(canonical_staging_dir, parent_rel)?;
        }
        let dest_path = ensure_no_symlink_under(canonical_staging_dir, &rel_normalized)?;

        let mut src_file = File::open(entry.path())?;
        let mut dst_file = File::create(&dest_path)?;
        loop {
            let n = src_file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            total_bytes = total_bytes.checked_add(n as u64).ok_or_else(|| {
                RunnerError::ModError(format!(
                    "mod exceeds maximum size of {MAX_MOD_TOTAL_BYTES} bytes"
                ))
            })?;
            if total_bytes > MAX_MOD_TOTAL_BYTES {
                return Err(RunnerError::ModError(format!(
                    "mod exceeds maximum size of {MAX_MOD_TOTAL_BYTES} bytes"
                )));
            }
            dst_file.write_all(&buf[..n])?;
        }
        dst_file.flush()?;
        staged_files.insert(rel_normalized);
    }

    Ok(staged_files.into_iter().collect())
}

fn stage_from_zip(
    zip_path: &Path,
    canonical_staging_dir: &Path,
    target_subdir: &str,
) -> Result<Vec<String>, RunnerError> {
    let file = File::open(zip_path)?;
    let mut archive = ZipArchive::new(file)
        .map_err(|err| RunnerError::ModError(format!("invalid zip archive: {err}")))?;

    let mut staged_files: BTreeSet<String> = BTreeSet::new();
    let mut total_files = 0usize;
    let mut total_bytes = 0u64;
    let mut buf = [0u8; 64 * 1024];

    for idx in 0..archive.len() {
        let mut entry = archive
            .by_index(idx)
            .map_err(|err| RunnerError::ModError(format!("failed reading zip entry #{idx}: {err}")))?;

        if entry.is_symlink()
            || entry
                .unix_mode()
                .is_some_and(|mode| (mode & 0o170000) == 0o120000)
        {
            return Err(RunnerError::PathEscape(format!(
                "symlink entry rejected in zip archive at index {idx}"
            )));
        }

        let raw_name = entry
            .name()
            .map_err(|err| RunnerError::ModError(format!("invalid zip entry name #{idx}: {err}")))?
            .into_owned();

        if entry.enclosed_name().is_none() {
            return Err(RunnerError::PathEscape(raw_name));
        }

        if entry.is_dir() {
            let trimmed = raw_name.trim_end_matches(['/', '\\']);
            if !trimmed.is_empty() && trimmed != "." {
                let _ = validate_and_normalize_entry_rel_path(&raw_name, target_subdir, true)?;
            }
            continue;
        }

        let rel_normalized = validate_and_normalize_entry_rel_path(&raw_name, target_subdir, false)?;

        if entry.size() > MAX_MOD_TOTAL_BYTES {
            return Err(RunnerError::ModError(format!(
                "mod exceeds maximum size of {MAX_MOD_TOTAL_BYTES} bytes"
            )));
        }

        total_files += 1;
        if total_files > MAX_MOD_FILES {
            return Err(RunnerError::ModError(format!(
                "mod exceeds maximum file count of {MAX_MOD_FILES}"
            )));
        }

        if let Some(parent_rel) = parent_rel_str(&rel_normalized) {
            ensure_dir_no_symlink(canonical_staging_dir, parent_rel)?;
        }
        let dest_path = ensure_no_symlink_under(canonical_staging_dir, &rel_normalized)?;

        let mut out = File::create(&dest_path)?;
        loop {
            let n = entry.read(&mut buf)?;
            if n == 0 {
                break;
            }
            total_bytes = total_bytes.checked_add(n as u64).ok_or_else(|| {
                RunnerError::ModError(format!(
                    "mod exceeds maximum size of {MAX_MOD_TOTAL_BYTES} bytes"
                ))
            })?;
            if total_bytes > MAX_MOD_TOTAL_BYTES {
                return Err(RunnerError::ModError(format!(
                    "mod exceeds maximum size of {MAX_MOD_TOTAL_BYTES} bytes"
                )));
            }
            out.write_all(&buf[..n])?;
        }
        out.flush()?;
        staged_files.insert(rel_normalized);
    }

    Ok(staged_files.into_iter().collect())
}

fn atomic_copy_file(src: &Path, dst: &Path, canonical_root: &Path) -> Result<(), RunnerError> {
    let parent = dst.parent().ok_or_else(|| {
        RunnerError::PathEscape(dst.display().to_string())
    })?;
    let canonical_parent = fs::canonicalize(parent)?;
    if !canonical_parent.starts_with(canonical_root) {
        return Err(RunnerError::PathEscape(dst.display().to_string()));
    }
    if let Ok(meta) = fs::symlink_metadata(dst) {
        if meta.file_type().is_symlink() {
            return Err(RunnerError::PathEscape(dst.display().to_string()));
        }
        if meta.file_type().is_dir() {
            return Err(RunnerError::ModError(format!(
                "destination is a directory: {}",
                dst.display()
            )));
        }
    }

    let tmp_name = format!(
        ".peerdeck-mod-tmp-{}-{}",
        std::process::id(),
        TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    let tmp_path = canonical_parent.join(tmp_name);

    let copy_result: Result<(), RunnerError> = (|| {
        let mut reader = File::open(src)?;
        let mut writer = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)?;
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            writer.write_all(&buf[..n])?;
        }
        writer.flush()?;
        Ok(())
    })();

    if let Err(err) = copy_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp_path, dst) {
        let _ = fs::remove_file(&tmp_path);
        return Err(RunnerError::Io(err));
    }

    Ok(())
}

fn write_manifest_atomic(
    canonical_root: &Path,
    manifest_path: &Path,
    manifest: &InstalledModManifest,
) -> Result<(), RunnerError> {
    let parent = manifest_path
        .parent()
        .ok_or_else(|| RunnerError::PathEscape(manifest_path.display().to_string()))?;
    let canonical_parent = fs::canonicalize(parent)?;
    if !canonical_parent.starts_with(canonical_root) {
        return Err(RunnerError::PathEscape(manifest_path.display().to_string()));
    }

    let json = serde_json::to_vec_pretty(manifest)
        .map_err(|err| RunnerError::ModError(format!("failed serializing mod manifest: {err}")))?;

    let tmp_name = format!(
        ".manifest-tmp-{}-{}",
        std::process::id(),
        TEMP_FILE_COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    let tmp_path = canonical_parent.join(tmp_name);

    let write_result: Result<(), RunnerError> = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)?;
        file.write_all(&json)?;
        file.flush()?;
        Ok(())
    })();

    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp_path, manifest_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(RunnerError::Io(err));
    }

    Ok(())
}

fn read_and_validate_manifest(
    manifest_path: &Path,
    expected_mod_id: &str,
) -> Result<InstalledModManifest, RunnerError> {
    let bytes = fs::read(manifest_path)?;
    let manifest: InstalledModManifest = serde_json::from_slice(&bytes)
        .map_err(|err| RunnerError::ModError(format!("invalid mod manifest json: {err}")))?;
    if manifest.mod_id != expected_mod_id {
        return Err(RunnerError::ModError(format!(
            "manifest mod_id mismatch: expected {expected_mod_id}, found {}",
            manifest.mod_id
        )));
    }
    let normalized_subdir = validate_and_normalize_target_subdir(&manifest.target_subdir)?;
    for rel in &manifest.files {
        let normalized = validate_and_normalize_entry_rel_path(rel, &normalized_subdir, false)?;
        if normalized != *rel {
            return Err(RunnerError::PathEscape(rel.clone()));
        }
    }
    for rel in &manifest.backed_up_files {
        let normalized = validate_and_normalize_entry_rel_path(rel, &normalized_subdir, false)?;
        if normalized != *rel {
            return Err(RunnerError::PathEscape(rel.clone()));
        }
    }
    Ok(manifest)
}

fn rollback_partial_apply(
    canonical_game_root: &Path,
    normalized_subdir: &str,
    mod_backup_dir: &Path,
    applied_files: &[String],
    backed_up_files: &[String],
) {
    let mut removed_paths: Vec<PathBuf> = Vec::new();
    for rel_path in applied_files {
        let target_rel = join_rel(normalized_subdir, rel_path);
        if let Ok(target_path) = ensure_no_symlink_under(canonical_game_root, &target_rel) {
            let _ = remove_file_if_exists_safe(&target_path);
            removed_paths.push(target_path);
        }
    }
    for rel_path in backed_up_files {
        let backup_path = mod_backup_dir.join(rel_path);
        if backup_path.is_file() {
            let target_rel = join_rel(normalized_subdir, rel_path);
            if let Ok(target_path) = ensure_no_symlink_under(canonical_game_root, &target_rel) {
                if let Some(parent_rel) = parent_rel_str(&target_rel) {
                    let _ = ensure_dir_no_symlink(canonical_game_root, parent_rel);
                }
                let _ = atomic_copy_file(&backup_path, &target_path, canonical_game_root);
            }
        }
    }
    cleanup_empty_dirs(canonical_game_root, &removed_paths);
}

fn cleanup_empty_dirs(canonical_game_root: &Path, removed_file_paths: &[PathBuf]) {
    let mods_root = canonical_game_root.join(MODS_METADATA_DIR);
    let mut candidate_dirs: BTreeSet<PathBuf> = BTreeSet::new();
    for path in removed_file_paths {
        let mut cursor = path.parent();
        while let Some(dir) = cursor {
            if dir == canonical_game_root || !dir.starts_with(canonical_game_root) {
                break;
            }
            if dir == mods_root || dir.starts_with(&mods_root) {
                break;
            }
            candidate_dirs.insert(dir.to_path_buf());
            cursor = dir.parent();
        }
    }

    let mut ordered_dirs: Vec<PathBuf> = candidate_dirs.into_iter().collect();
    ordered_dirs.sort_by(|a, b| {
        b.components()
            .count()
            .cmp(&a.components().count())
            .then_with(|| b.cmp(a))
    });

    for dir in ordered_dirs {
        match fs::symlink_metadata(&dir) {
            Ok(meta) if meta.file_type().is_dir() && !meta.file_type().is_symlink() => {
                let _ = fs::remove_dir(&dir);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::tempdir;
    use zip::CompressionMethod;
    use zip::write::SimpleFileOptions;

    fn write_file_bytes(path: &Path, bytes: &[u8]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, bytes).unwrap();
    }

    fn create_zip_with_entries(zip_path: &Path, entries: &[(&str, &[u8])]) {
        let file = File::create(zip_path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for (name, content) in entries {
            writer.start_file(*name, options).unwrap();
            writer.write_all(content).unwrap();
        }
        writer.finish().unwrap();
    }

    #[test]
    fn install_disable_reenable_uninstall_from_folder() {
        let temp = tempdir().unwrap();
        let game_dir = temp.path().join("game");
        let mod_src = temp.path().join("mod_src");

        let original_bytes = b"ORIGINAL_GAME_CONFIG_BYTES\x00\x01\x02";
        let modded_bytes = b"MODDED_GAME_CONFIG_BYTES_V2";
        let added_bytes = b"NEW_TEXTURE_ASSET";

        write_file_bytes(&game_dir.join("data/config.ini"), original_bytes);
        write_file_bytes(&mod_src.join("data/config.ini"), modded_bytes);
        write_file_bytes(&mod_src.join("data/textures/hd/hero.dds"), added_bytes);

        let manifest =
            install_mod_from_path(&game_dir, &mod_src, "hd_pack-1", "HD Texture Pack", "")
                .unwrap();

        assert_eq!(manifest.mod_id, "hd_pack-1");
        assert_eq!(manifest.name, "HD Texture Pack");
        assert_eq!(manifest.target_subdir, "");
        assert_eq!(
            manifest.files,
            vec![
                "data/config.ini".to_string(),
                "data/textures/hd/hero.dds".to_string()
            ]
        );
        assert_eq!(manifest.backed_up_files, vec!["data/config.ini".to_string()]);

        assert_eq!(
            fs::read(game_dir.join("data/config.ini")).unwrap(),
            modded_bytes
        );
        assert_eq!(
            fs::read(game_dir.join("data/textures/hd/hero.dds")).unwrap(),
            added_bytes
        );
        assert!(
            game_dir
                .join(".peerdeck-mods/manifests/hd_pack-1.json")
                .is_file()
        );
        assert!(
            game_dir
                .join(".peerdeck-mods/staging/hd_pack-1/data/config.ini")
                .is_file()
        );
        assert_eq!(
            fs::read(game_dir.join(".peerdeck-mods/backups/hd_pack-1/data/config.ini")).unwrap(),
            original_bytes
        );

        set_mod_enabled(&game_dir, "hd_pack-1", false).unwrap();
        assert_eq!(
            fs::read(game_dir.join("data/config.ini")).unwrap(),
            original_bytes
        );
        assert!(!game_dir.join("data/textures/hd/hero.dds").exists());
        assert!(!game_dir.join("data/textures/hd").exists());
        assert!(!game_dir.join("data/textures").exists());
        assert!(game_dir.join("data").is_dir());

        set_mod_enabled(&game_dir, "hd_pack-1", true).unwrap();
        assert_eq!(
            fs::read(game_dir.join("data/config.ini")).unwrap(),
            modded_bytes
        );
        assert_eq!(
            fs::read(game_dir.join("data/textures/hd/hero.dds")).unwrap(),
            added_bytes
        );

        uninstall_mod(&game_dir, "hd_pack-1").unwrap();
        assert_eq!(
            fs::read(game_dir.join("data/config.ini")).unwrap(),
            original_bytes
        );
        assert!(!game_dir.join("data/textures/hd/hero.dds").exists());
        assert!(!game_dir.join(".peerdeck-mods/staging/hd_pack-1").exists());
        assert!(!game_dir.join(".peerdeck-mods/backups/hd_pack-1").exists());
        assert!(
            !game_dir
                .join(".peerdeck-mods/manifests/hd_pack-1.json")
                .exists()
        );
    }

    #[test]
    fn install_and_rollback_from_zip_archive() {
        let temp = tempdir().unwrap();
        let game_dir = temp.path().join("game");
        let zip_path = temp.path().join("my_mod.zip");

        let original_script = b"return { speed = 1.0 }";
        let modded_script = b"return { speed = 2.5 }";
        let extra_file = b"extra mod readme";

        write_file_bytes(&game_dir.join("mods/scripts/main.lua"), original_script);
        create_zip_with_entries(
            &zip_path,
            &[
                ("scripts/main.lua", modded_script),
                ("docs/info.txt", extra_file),
            ],
        );

        let manifest =
            install_mod_from_path(&game_dir, &zip_path, "speed_mod", "Speed Mod", "mods").unwrap();

        assert_eq!(manifest.target_subdir, "mods");
        assert_eq!(
            manifest.files,
            vec!["docs/info.txt".to_string(), "scripts/main.lua".to_string()]
        );
        assert_eq!(
            manifest.backed_up_files,
            vec!["scripts/main.lua".to_string()]
        );
        assert_eq!(
            fs::read(game_dir.join("mods/scripts/main.lua")).unwrap(),
            modded_script
        );
        assert_eq!(
            fs::read(game_dir.join("mods/docs/info.txt")).unwrap(),
            extra_file
        );

        set_mod_enabled(&game_dir, "speed_mod", false).unwrap();
        assert_eq!(
            fs::read(game_dir.join("mods/scripts/main.lua")).unwrap(),
            original_script
        );
        assert!(!game_dir.join("mods/docs/info.txt").exists());
        assert!(!game_dir.join("mods/docs").exists());

        uninstall_mod(&game_dir, "speed_mod").unwrap();
        assert_eq!(
            fs::read(game_dir.join("mods/scripts/main.lua")).unwrap(),
            original_script
        );
        assert!(!game_dir.join(".peerdeck-mods/staging/speed_mod").exists());
        assert!(!game_dir.join(".peerdeck-mods/backups/speed_mod").exists());
        assert!(
            !game_dir
                .join(".peerdeck-mods/manifests/speed_mod.json")
                .exists()
        );
    }

    #[test]
    fn rejects_zip_slip_and_invalid_mod_ids_and_unsafe_target_subdir() {
        let temp = tempdir().unwrap();
        let game_dir = temp.path().join("game");
        fs::create_dir_all(&game_dir).unwrap();

        let evil_zip = temp.path().join("evil.zip");
        create_zip_with_entries(&evil_zip, &[("../escape.txt", b"pwned")]);

        let zip_slip_err =
            install_mod_from_path(&game_dir, &evil_zip, "evil_mod", "Evil Mod", "").unwrap_err();
        assert!(matches!(zip_slip_err, RunnerError::PathEscape(_)));
        assert!(!temp.path().join("escape.txt").exists());
        assert!(!game_dir.join(".peerdeck-mods/staging/evil_mod").exists());

        let safe_zip = temp.path().join("safe.zip");
        create_zip_with_entries(&safe_zip, &[("ok.txt", b"safe")]);

        for bad_id in ["../bad", "bad/id", "bad\\id", "bad.id", "", "has space"] {
            let err = install_mod_from_path(&game_dir, &safe_zip, bad_id, "Bad", "").unwrap_err();
            assert!(matches!(err, RunnerError::ModError(_)));
        }

        let too_long_id = "a".repeat(MAX_MOD_ID_LEN + 1);
        let err = install_mod_from_path(&game_dir, &safe_zip, &too_long_id, "Long", "").unwrap_err();
        assert!(matches!(err, RunnerError::ModError(_)));

        for bad_subdir in ["../outside", "/abs/path", "sub/../escape", ".peerdeck-mods"] {
            let err =
                install_mod_from_path(&game_dir, &safe_zip, "valid_id", "Valid", bad_subdir)
                    .unwrap_err();
            assert!(matches!(err, RunnerError::PathEscape(_)));
        }
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinks_in_mod_source_and_zip() {
        use std::os::unix::fs::symlink;

        let temp = tempdir().unwrap();
        let game_dir = temp.path().join("game");
        fs::create_dir_all(&game_dir).unwrap();

        let outside_file = temp.path().join("secret.txt");
        fs::write(&outside_file, b"secret").unwrap();

        let mod_dir = temp.path().join("symlink_mod");
        fs::create_dir_all(&mod_dir).unwrap();
        symlink(&outside_file, mod_dir.join("link.txt")).unwrap();

        let dir_err =
            install_mod_from_path(&game_dir, &mod_dir, "sym_dir", "Sym Dir", "").unwrap_err();
        assert!(matches!(dir_err, RunnerError::PathEscape(_)));

        let sym_zip = temp.path().join("symlink.zip");
        {
            let file = File::create(&sym_zip).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            writer
                .add_symlink("link.txt", "../secret.txt", options)
                .unwrap();
            writer.finish().unwrap();
        }
        let zip_err =
            install_mod_from_path(&game_dir, &sym_zip, "sym_zip", "Sym Zip", "").unwrap_err();
        assert!(matches!(zip_err, RunnerError::PathEscape(_)));
    }

    #[test]
    fn detect_mod_conflicts_reports_overlaps_and_flips_winner_on_reorder() {
        let temp = tempdir().unwrap();
        let game_dir = temp.path().join("game");
        let mod_a_src = temp.path().join("mod_a");
        let mod_b_src = temp.path().join("mod_b");
        let mod_c_src = temp.path().join("mod_c");

        write_file_bytes(&game_dir.join("data/shared.ini"), b"vanilla");
        write_file_bytes(&mod_a_src.join("shared.ini"), b"from_a");
        write_file_bytes(&mod_a_src.join("only_a.txt"), b"a");
        write_file_bytes(&mod_b_src.join("shared.ini"), b"from_b");
        write_file_bytes(&mod_b_src.join("only_b.txt"), b"b");
        write_file_bytes(&mod_c_src.join("shared.ini"), b"from_c");

        install_mod_from_path(&game_dir, &mod_a_src, "mod_a", "Mod A", "data").unwrap();
        install_mod_from_path(&game_dir, &mod_b_src, "mod_b", "Mod B", "data").unwrap();
        install_mod_from_path(&game_dir, &mod_c_src, "mod_c", "Mod C", "data").unwrap();

        let report_ab = detect_mod_conflicts(
            &game_dir,
            &[
                ("mod_a".to_string(), "Mod A".to_string(), true),
                ("mod_b".to_string(), "Mod B".to_string(), true),
                ("mod_c".to_string(), "Mod C".to_string(), false),
                ("missing_mod".to_string(), "Missing".to_string(), true),
            ],
        )
        .unwrap();

        assert_eq!(report_ab.total_conflicts, 1);
        assert_eq!(
            report_ab.conflicting_mod_ids,
            vec!["mod_a".to_string(), "mod_b".to_string()]
        );
        assert_eq!(report_ab.conflicts.len(), 1);
        assert_eq!(report_ab.conflicts[0].rel_path, "data/shared.ini");
        assert_eq!(
            report_ab.conflicts[0].mod_ids,
            vec!["mod_a".to_string(), "mod_b".to_string()]
        );
        assert_eq!(report_ab.conflicts[0].winning_mod_id, "mod_b");
        assert_eq!(report_ab.conflicts[0].winning_mod_name, "Mod B");

        let report_ba = detect_mod_conflicts(
            &game_dir,
            &[
                ("mod_b".to_string(), "Mod B".to_string(), true),
                ("mod_a".to_string(), "Mod A".to_string(), true),
            ],
        )
        .unwrap();

        assert_eq!(report_ba.total_conflicts, 1);
        assert_eq!(report_ba.conflicts[0].winning_mod_id, "mod_a");
        assert_eq!(report_ba.conflicts[0].winning_mod_name, "Mod A");
    }

    #[test]
    fn detect_mod_conflicts_caps_reported_list_at_200() {
        let temp = tempdir().unwrap();
        let game_dir = temp.path().join("game");
        let mod_a_src = temp.path().join("cap_a");
        let mod_b_src = temp.path().join("cap_b");
        fs::create_dir_all(&game_dir).unwrap();

        for idx in 0..215 {
            let rel = format!("file_{idx:03}.txt");
            write_file_bytes(&mod_a_src.join(&rel), b"a");
            write_file_bytes(&mod_b_src.join(&rel), b"b");
        }

        install_mod_from_path(&game_dir, &mod_a_src, "cap_a", "Cap A", "").unwrap();
        install_mod_from_path(&game_dir, &mod_b_src, "cap_b", "Cap B", "").unwrap();

        let report = detect_mod_conflicts(
            &game_dir,
            &[
                ("cap_a".to_string(), "Cap A".to_string(), true),
                ("cap_b".to_string(), "Cap B".to_string(), true),
            ],
        )
        .unwrap();

        assert_eq!(report.total_conflicts, 215);
        assert_eq!(report.conflicts.len(), MAX_MOD_CONFLICTS_REPORTED);
        assert_eq!(report.conflicts[0].rel_path, "file_000.txt");
        assert_eq!(report.conflicts[199].rel_path, "file_199.txt");
    }

    #[test]
    fn reapply_mods_in_order_preserves_vanilla_and_switches_priority() {
        let temp = tempdir().unwrap();
        let game_dir = temp.path().join("game");
        let mod_a_src = temp.path().join("mod_a");
        let mod_b_src = temp.path().join("mod_b");

        let vanilla = b"VANILLA_ORIGINAL_CONTENT_01";
        let mod_a_bytes = b"MOD_A_OVERRIDE_CONTENT";
        let mod_b_bytes = b"MOD_B_OVERRIDE_CONTENT";

        write_file_bytes(&game_dir.join("data/balance.ini"), vanilla);
        write_file_bytes(&mod_a_src.join("data/balance.ini"), mod_a_bytes);
        write_file_bytes(&mod_a_src.join("data/a_only.txt"), b"only_a");
        write_file_bytes(&mod_b_src.join("data/balance.ini"), mod_b_bytes);
        write_file_bytes(&mod_b_src.join("data/b_only.txt"), b"only_b");

        install_mod_from_path(&game_dir, &mod_a_src, "mod_a", "Mod A", "").unwrap();
        assert_eq!(
            fs::read(game_dir.join(".peerdeck-mods/backups/mod_a/data/balance.ini")).unwrap(),
            vanilla
        );
        assert_eq!(
            fs::read(game_dir.join("data/balance.ini")).unwrap(),
            mod_a_bytes
        );

        install_mod_from_path(&game_dir, &mod_b_src, "mod_b", "Mod B", "").unwrap();
        assert_eq!(
            fs::read(game_dir.join("data/balance.ini")).unwrap(),
            mod_b_bytes
        );

        reapply_mods_in_order(
            &game_dir,
            &["mod_a".to_string(), "mod_b".to_string()],
            &["mod_b".to_string(), "mod_a".to_string()],
        )
        .unwrap();

        assert_eq!(
            fs::read(game_dir.join("data/balance.ini")).unwrap(),
            mod_a_bytes
        );
        assert!(game_dir.join("data/a_only.txt").is_file());
        assert!(game_dir.join("data/b_only.txt").is_file());
        assert_eq!(
            fs::read(game_dir.join(".peerdeck-mods/backups/mod_b/data/balance.ini")).unwrap(),
            vanilla
        );
        assert_eq!(
            fs::read(game_dir.join(".peerdeck-mods/backups/mod_a/data/balance.ini")).unwrap(),
            mod_b_bytes
        );

        reapply_mods_in_order(
            &game_dir,
            &["mod_b".to_string(), "mod_a".to_string()],
            &[],
        )
        .unwrap();

        assert_eq!(
            fs::read(game_dir.join("data/balance.ini")).unwrap(),
            vanilla
        );
        assert!(!game_dir.join("data/a_only.txt").exists());
        assert!(!game_dir.join("data/b_only.txt").exists());
        assert!(!game_dir.join(".peerdeck-mods/backups/mod_a").exists());
        assert!(!game_dir.join(".peerdeck-mods/backups/mod_b").exists());

        reapply_mods_in_order(
            &game_dir,
            &[],
            &["mod_a".to_string(), "mod_b".to_string()],
        )
        .unwrap();
        assert_eq!(
            fs::read(game_dir.join("data/balance.ini")).unwrap(),
            mod_b_bytes
        );

        let rollback_err = reapply_mods_in_order(
            &game_dir,
            &["mod_a".to_string(), "mod_b".to_string()],
            &["mod_b".to_string(), "nonexistent_mod".to_string()],
        );
        assert!(rollback_err.is_err());
        assert_eq!(
            fs::read(game_dir.join("data/balance.ini")).unwrap(),
            mod_b_bytes
        );
    }
}
