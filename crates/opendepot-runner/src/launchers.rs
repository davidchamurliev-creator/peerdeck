use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;
const MAX_ENTRIES_PER_LAUNCHER: usize = 500;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LauncherGameEntry {
    pub title: String,
    pub install_dir: PathBuf,
    pub executable_rel: Option<String>,
    pub version: Option<String>,
    pub launcher_source: String,
    pub external_id: Option<String>,
}

fn is_safe_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| !m.file_type().is_symlink() && m.is_dir())
        .unwrap_or(false)
}

fn read_bounded_bytes(path: &Path, max_bytes: u64) -> Option<Vec<u8>> {
    let meta = fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink()
        || !meta.file_type().is_file()
        || meta.len() == 0
        || meta.len() > max_bytes
    {
        return None;
    }
    let file = fs::File::open(path).ok()?;
    let mut bytes = Vec::with_capacity(meta.len().min(max_bytes) as usize);
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.is_empty() || bytes.len() as u64 > max_bytes {
        return None;
    }
    Some(bytes)
}

fn sanitize_install_dir(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return None;
    }
    let normalized = trimmed.replace('\\', "/");
    if Path::new(&normalized)
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return None;
    }
    Some(PathBuf::from(trimmed))
}

fn sanitize_rel_executable(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return None;
    }
    let normalized = trimmed.replace('\\', "/");
    let stripped = normalized.trim_start_matches("./");
    if stripped.is_empty() || stripped.starts_with('/') || stripped.contains(':') {
        return None;
    }
    let mut parts = Vec::new();
    for comp in Path::new(stripped).components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_string_lossy();
                if s.is_empty() || s == "." || s == ".." {
                    return None;
                }
                parts.push(s.into_owned());
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if parts.is_empty() {
        return None;
    }
    Some(parts.join("/"))
}

fn extract_executable_rel(raw_exe: &str, install_dir: &Path) -> Option<String> {
    let trimmed = raw_exe.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return None;
    }
    if let Some(rel) = sanitize_rel_executable(trimmed) {
        return Some(rel);
    }
    let exe_norm = trimmed.replace('\\', "/");
    let dir_norm = install_dir
        .to_string_lossy()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_string();
    if dir_norm.is_empty() {
        return None;
    }
    let rest = if exe_norm.starts_with(&dir_norm) {
        &exe_norm[dir_norm.len()..]
    } else {
        let exe_lower = exe_norm.to_ascii_lowercase();
        let dir_lower = dir_norm.to_ascii_lowercase();
        if exe_lower.starts_with(&dir_lower) && exe_norm.is_char_boundary(dir_norm.len()) {
            &exe_norm[dir_norm.len()..]
        } else {
            return None;
        }
    };
    let rest = rest.strip_prefix('/')?;
    sanitize_rel_executable(rest)
}

fn non_empty_json_string(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

pub fn parse_epic_manifest_bytes(bytes: &[u8]) -> Option<LauncherGameEntry> {
    if bytes.is_empty() || bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return None;
    }
    let root: Value = serde_json::from_slice(bytes).ok()?;
    let obj = root.as_object()?;

    if obj
        .get("bIsIncompleteInstall")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return None;
    }

    let app_name = non_empty_json_string(obj.get("AppName"));
    let main_game_app_name = non_empty_json_string(obj.get("MainGameAppName"));
    if let (Some(app), Some(main_app)) = (app_name.as_deref(), main_game_app_name.as_deref())
        && app != main_app
    {
        return None;
    }

    let title = non_empty_json_string(obj.get("DisplayName"))?;
    let install_location = non_empty_json_string(obj.get("InstallLocation"))?;
    let install_dir = sanitize_install_dir(&install_location)?;
    let executable_rel = non_empty_json_string(obj.get("LaunchExecutable"))
        .and_then(|raw| extract_executable_rel(&raw, &install_dir));
    let version = non_empty_json_string(obj.get("AppVersionString"));
    let external_id = non_empty_json_string(obj.get("CatalogItemId"));

    Some(LauncherGameEntry {
        title,
        install_dir,
        executable_rel,
        version,
        launcher_source: "Epic".to_string(),
        external_id,
    })
}

pub fn parse_gog_info_bytes(bytes: &[u8], game_dir: &Path) -> Option<LauncherGameEntry> {
    if bytes.is_empty() || bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return None;
    }
    let root: Value = serde_json::from_slice(bytes).ok()?;
    let obj = root.as_object()?;

    let title = non_empty_json_string(obj.get("name"))?;
    let external_id = non_empty_json_string(obj.get("gameId"));
    let version = non_empty_json_string(obj.get("version"))
        .or_else(|| non_empty_json_string(obj.get("buildId")));

    let mut primary_exe: Option<String> = None;
    let mut first_file_task_exe: Option<String> = None;
    let mut first_any_exe: Option<String> = None;

    if let Some(tasks) = obj.get("playTasks").and_then(Value::as_array) {
        for task in tasks {
            let Some(task_obj) = task.as_object() else {
                continue;
            };
            let task_type = task_obj
                .get("type")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            let is_file_task = task_type.is_empty() || task_type.eq_ignore_ascii_case("FileTask");
            let is_primary = task_obj
                .get("isPrimary")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let candidate_path = non_empty_json_string(task_obj.get("path"))
                .and_then(|raw| extract_executable_rel(&raw, game_dir));
            let Some(rel_exe) = candidate_path else {
                continue;
            };
            if first_any_exe.is_none() {
                first_any_exe = Some(rel_exe.clone());
            }
            if is_file_task && first_file_task_exe.is_none() {
                first_file_task_exe = Some(rel_exe.clone());
            }
            if is_primary && is_file_task && primary_exe.is_none() {
                primary_exe = Some(rel_exe);
                break;
            }
        }
    }

    let executable_rel = primary_exe.or(first_file_task_exe).or(first_any_exe);

    Some(LauncherGameEntry {
        title,
        install_dir: game_dir.to_path_buf(),
        executable_rel,
        version,
        launcher_source: "GOG".to_string(),
        external_id,
    })
}

pub fn inspect_gog_game_dir(game_dir: &Path) -> Option<LauncherGameEntry> {
    if !is_safe_real_dir(game_dir) {
        return None;
    }
    let Ok(read_dir) = fs::read_dir(game_dir) else {
        return None;
    };
    let mut info_files: Vec<PathBuf> = read_dir
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let name_str = name.to_str()?;
            let lower = name_str.to_ascii_lowercase();
            if lower.starts_with("goggame-") && lower.ends_with(".info") {
                Some(entry.path())
            } else {
                None
            }
        })
        .collect();
    info_files.sort();

    for info_path in info_files {
        let Some(bytes) = read_bounded_bytes(&info_path, MAX_MANIFEST_BYTES) else {
            continue;
        };
        if let Some(entry) = parse_gog_info_bytes(&bytes, game_dir) {
            return Some(entry);
        }
    }
    None
}

fn parse_heroic_entry_object(
    obj: &serde_json::Map<String, Value>,
    fallback_id: Option<&str>,
) -> Option<LauncherGameEntry> {
    if obj.get("is_dlc").and_then(Value::as_bool).unwrap_or(false)
        || obj.get("isDlc").and_then(Value::as_bool).unwrap_or(false)
    {
        return None;
    }
    let install_path = non_empty_json_string(obj.get("install_path"))
        .or_else(|| non_empty_json_string(obj.get("installPath")))?;
    let install_dir = sanitize_install_dir(&install_path)?;

    let external_id = non_empty_json_string(obj.get("app_name"))
        .or_else(|| non_empty_json_string(obj.get("appName")))
        .or_else(|| {
            fallback_id
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        });

    let title = non_empty_json_string(obj.get("title"))
        .or_else(|| non_empty_json_string(obj.get("name")))
        .or_else(|| {
            external_id.as_ref()?;
            install_dir
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })?;

    let executable_rel = non_empty_json_string(obj.get("executable"))
        .and_then(|raw| extract_executable_rel(&raw, &install_dir));
    let version = non_empty_json_string(obj.get("version"));

    Some(LauncherGameEntry {
        title,
        install_dir,
        executable_rel,
        version,
        launcher_source: "Heroic".to_string(),
        external_id,
    })
}

pub fn parse_heroic_installed_bytes(bytes: &[u8]) -> Vec<LauncherGameEntry> {
    if bytes.is_empty() || bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return Vec::new();
    }
    let Ok(root) = serde_json::from_slice::<Value>(bytes) else {
        return Vec::new();
    };

    let mut entries = Vec::new();
    match root {
        Value::Object(map) => {
            if let Some(Value::Array(installed_list)) = map.get("installed") {
                for item in installed_list {
                    if entries.len() >= MAX_ENTRIES_PER_LAUNCHER {
                        break;
                    }
                    if let Some(obj) = item.as_object()
                        && let Some(parsed) = parse_heroic_entry_object(obj, None)
                    {
                        entries.push(parsed);
                    }
                }
            } else {
                let mut keys: Vec<String> = map.keys().cloned().collect();
                keys.sort();
                for key in keys {
                    if entries.len() >= MAX_ENTRIES_PER_LAUNCHER {
                        break;
                    }
                    if let Some(obj) = map.get(&key).and_then(Value::as_object)
                        && let Some(parsed) = parse_heroic_entry_object(obj, Some(&key))
                    {
                        entries.push(parsed);
                    }
                }
            }
        }
        Value::Array(list) => {
            for item in list {
                if entries.len() >= MAX_ENTRIES_PER_LAUNCHER {
                    break;
                }
                if let Some(obj) = item.as_object()
                    && let Some(parsed) = parse_heroic_entry_object(obj, None)
                {
                    entries.push(parsed);
                }
            }
        }
        _ => {}
    }

    entries
}

fn unquote_yaml_scalar(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('\'') && trimmed.ends_with('\'') {
        return trimmed[1..trimmed.len() - 1].replace("''", "'");
    }
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        let inner = &trimmed[1..trimmed.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(ch);
            }
        }
        return out;
    }
    let stripped = match trimmed.find(" #") {
        Some(idx) => trimmed[..idx].trim_end(),
        None => trimmed,
    };
    stripped.to_string()
}

pub fn parse_lutris_yml_str(content: &str) -> Option<LauncherGameEntry> {
    if content.is_empty() || content.len() as u64 > MAX_MANIFEST_BYTES {
        return None;
    }

    let mut current_section: Option<String> = None;
    let mut name: Option<String> = None;
    let mut game_slug: Option<String> = None;
    let mut top_directory: Option<String> = None;
    let mut game_directory: Option<String> = None;
    let mut game_exe: Option<String> = None;
    let mut fallback_exe: Option<String> = None;
    let mut version: Option<String> = None;

    for raw_line in content.lines() {
        let line = raw_line.trim_end_matches('\r');
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
        let Some((raw_key, raw_val)) = trimmed.split_once(':') else {
            continue;
        };
        let key = raw_key.trim();
        if key.is_empty() {
            continue;
        }
        let val_trimmed = raw_val.trim();

        if indent == 0 && val_trimmed.is_empty() {
            current_section = Some(key.to_ascii_lowercase());
            continue;
        }
        if indent == 0 {
            current_section = None;
        }

        let value = unquote_yaml_scalar(val_trimmed);
        if value.is_empty() || value.eq_ignore_ascii_case("null") || value == "~" {
            continue;
        }

        let section = current_section.as_deref();
        match key {
            "name" if section.is_none() && name.is_none() => {
                name = Some(value);
            }
            "game_slug" if section.is_none() && game_slug.is_none() => {
                game_slug = Some(value);
            }
            "slug" if section.is_none() && game_slug.is_none() => {
                game_slug = Some(value);
            }
            "version" if section.is_none() && version.is_none() => {
                version = Some(value);
            }
            "directory" => {
                if section.is_none() && top_directory.is_none() {
                    top_directory = Some(value);
                } else if section == Some("game") && game_directory.is_none() {
                    game_directory = Some(value);
                }
            }
            "exe" => {
                if section == Some("game") && game_exe.is_none() {
                    game_exe = Some(value);
                } else if section.is_none() && fallback_exe.is_none() {
                    fallback_exe = Some(value);
                }
            }
            _ => {}
        }
    }

    let title = name?;
    let directory = top_directory.or(game_directory)?;
    let install_dir = sanitize_install_dir(&directory)?;
    let executable_rel = game_exe
        .or(fallback_exe)
        .and_then(|raw| extract_executable_rel(&raw, &install_dir));

    Some(LauncherGameEntry {
        title,
        install_dir,
        executable_rel,
        version,
        launcher_source: "Lutris".to_string(),
        external_id: game_slug,
    })
}

fn current_home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        if let Some(profile) = std::env::var_os("USERPROFILE")
            && !profile.is_empty()
        {
            return Some(PathBuf::from(profile));
        }
    }
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

#[cfg(any(target_os = "windows", target_os = "macos", test))]
fn scan_epic_manifests_dir(manifests_dir: &Path) -> Vec<LauncherGameEntry> {
    if !is_safe_real_dir(manifests_dir) {
        return Vec::new();
    }
    let Ok(read_dir) = fs::read_dir(manifests_dir) else {
        return Vec::new();
    };
    let mut item_files: Vec<PathBuf> = read_dir
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let name_str = name.to_str()?;
            if name_str.to_ascii_lowercase().ends_with(".item") {
                Some(entry.path())
            } else {
                None
            }
        })
        .collect();
    item_files.sort();

    let mut results = Vec::new();
    for path in item_files {
        if results.len() >= MAX_ENTRIES_PER_LAUNCHER {
            break;
        }
        let Some(bytes) = read_bounded_bytes(&path, MAX_MANIFEST_BYTES) else {
            continue;
        };
        let Some(entry) = parse_epic_manifest_bytes(&bytes) else {
            continue;
        };
        if !is_safe_real_dir(&entry.install_dir) {
            continue;
        }
        results.push(entry);
    }
    results
}

fn discover_epic_games() -> Vec<LauncherGameEntry> {
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        Vec::new()
    }
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        let mut dirs: Vec<PathBuf> = Vec::new();
        #[cfg(target_os = "windows")]
        {
            let program_data = std::env::var_os("ProgramData")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
            dirs.push(
                program_data
                    .join("Epic")
                    .join("EpicGamesLauncher")
                    .join("Data")
                    .join("Manifests"),
            );
        }
        #[cfg(target_os = "macos")]
        {
            if let Some(home) = current_home_dir() {
                dirs.push(
                    home.join("Library")
                        .join("Application Support")
                        .join("Epic")
                        .join("EpicGamesLauncher")
                        .join("Data")
                        .join("Manifests"),
                );
            }
        }

        let mut results = Vec::new();
        for dir in dirs {
            for entry in scan_epic_manifests_dir(&dir) {
                if results.len() >= MAX_ENTRIES_PER_LAUNCHER {
                    break;
                }
                results.push(entry);
            }
        }
        results
    }
}

fn scan_gog_games_root(root: &Path) -> Vec<LauncherGameEntry> {
    if !is_safe_real_dir(root) {
        return Vec::new();
    }
    let Ok(read_dir) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut subdirs: Vec<PathBuf> = read_dir
        .flatten()
        .map(|e| e.path())
        .filter(|p| is_safe_real_dir(p))
        .collect();
    subdirs.sort();

    let mut results = Vec::new();
    for subdir in subdirs {
        if results.len() >= MAX_ENTRIES_PER_LAUNCHER {
            break;
        }
        if let Some(entry) = inspect_gog_game_dir(&subdir) {
            results.push(entry);
        }
    }
    results
}

fn discover_gog_games() -> Vec<LauncherGameEntry> {
    let mut roots = Vec::new();
    #[cfg(target_os = "windows")]
    {
        roots.push(PathBuf::from(r"C:\GOG Games"));
        roots.push(PathBuf::from(r"D:\GOG Games"));
    }
    if let Some(home) = current_home_dir() {
        roots.push(home.join("GOG Games"));
    }

    let mut results = Vec::new();
    let mut seen_roots = HashSet::new();
    for root in roots {
        let canonical = fs::canonicalize(&root).unwrap_or_else(|_| root.clone());
        if !seen_roots.insert(canonical) {
            continue;
        }
        for entry in scan_gog_games_root(&root) {
            if results.len() >= MAX_ENTRIES_PER_LAUNCHER {
                break;
            }
            results.push(entry);
        }
    }
    results
}

fn scan_heroic_config_dir(config_dir: &Path) -> Vec<LauncherGameEntry> {
    if !is_safe_real_dir(config_dir) {
        return Vec::new();
    }
    let mut candidates = Vec::new();
    let legendary_cfg = config_dir.join("legendaryConfig");
    let legendary_sub = legendary_cfg.join("legendary");
    if is_safe_real_dir(&legendary_cfg) && is_safe_real_dir(&legendary_sub) {
        candidates.push(legendary_sub.join("installed.json"));
    }
    let gog_store = config_dir.join("gog_store");
    if is_safe_real_dir(&gog_store) {
        candidates.push(gog_store.join("installed.json"));
    }

    let mut results = Vec::new();
    for path in candidates {
        let Some(bytes) = read_bounded_bytes(&path, MAX_MANIFEST_BYTES) else {
            continue;
        };
        for entry in parse_heroic_installed_bytes(&bytes) {
            if results.len() >= MAX_ENTRIES_PER_LAUNCHER {
                break;
            }
            if !is_safe_real_dir(&entry.install_dir) {
                continue;
            }
            results.push(entry);
        }
    }
    results
}

fn discover_heroic_games() -> Vec<LauncherGameEntry> {
    let mut config_dirs: Vec<PathBuf> = Vec::new();
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = current_home_dir() {
            config_dirs.push(home.join("Library").join("Application Support").join("heroic"));
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Some(home) = current_home_dir() {
            config_dirs.push(home.join(".config").join("heroic"));
            config_dirs.push(
                home.join(".var")
                    .join("app")
                    .join("com.heroicgameslauncher.hgl")
                    .join("config")
                    .join("heroic"),
            );
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
            config_dirs.push(PathBuf::from(appdata).join("heroic"));
        }
    }

    let mut results = Vec::new();
    for dir in config_dirs {
        for entry in scan_heroic_config_dir(&dir) {
            if results.len() >= MAX_ENTRIES_PER_LAUNCHER {
                break;
            }
            results.push(entry);
        }
    }
    results
}

#[cfg(any(target_os = "linux", test))]
fn scan_lutris_games_dir(games_dir: &Path) -> Vec<LauncherGameEntry> {
    if !is_safe_real_dir(games_dir) {
        return Vec::new();
    }
    let Ok(read_dir) = fs::read_dir(games_dir) else {
        return Vec::new();
    };
    let mut yml_files: Vec<PathBuf> = read_dir
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let name_str = name.to_str()?;
            let lower = name_str.to_ascii_lowercase();
            if lower.ends_with(".yml") || lower.ends_with(".yaml") {
                Some(entry.path())
            } else {
                None
            }
        })
        .collect();
    yml_files.sort();

    let mut results = Vec::new();
    for path in yml_files {
        if results.len() >= MAX_ENTRIES_PER_LAUNCHER {
            break;
        }
        let Some(bytes) = read_bounded_bytes(&path, MAX_MANIFEST_BYTES) else {
            continue;
        };
        let content = String::from_utf8_lossy(&bytes);
        let Some(entry) = parse_lutris_yml_str(&content) else {
            continue;
        };
        if !is_safe_real_dir(&entry.install_dir) {
            continue;
        }
        results.push(entry);
    }
    results
}

fn discover_lutris_games() -> Vec<LauncherGameEntry> {
    #[cfg(target_os = "linux")]
    {
        if let Some(home) = current_home_dir() {
            return scan_lutris_games_dir(&home.join(".config").join("lutris").join("games"));
        }
    }
    Vec::new()
}

pub fn discover_multi_launcher_games() -> Vec<LauncherGameEntry> {
    let mut all = Vec::new();
    let mut seen_dirs: HashSet<PathBuf> = HashSet::new();

    let batches = [
        discover_epic_games(),
        discover_gog_games(),
        discover_heroic_games(),
        discover_lutris_games(),
    ];

    for batch in batches {
        for entry in batch {
            let canonical =
                fs::canonicalize(&entry.install_dir).unwrap_or_else(|_| entry.install_dir.clone());
            if seen_dirs.insert(canonical) {
                all.push(entry);
            }
        }
    }

    all.sort_by(|a, b| {
        a.title
            .to_ascii_lowercase()
            .cmp(&b.title.to_ascii_lowercase())
            .then_with(|| a.install_dir.cmp(&b.install_dir))
    });
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn parses_epic_manifest_and_rejects_incomplete_dlc_and_malformed() {
        let valid = br#"{
            "FormatVersion": 0,
            "bIsIncompleteInstall": false,
            "AppName": "Sugar",
            "MainGameAppName": "Sugar",
            "DisplayName": "Alan Wake 2",
            "InstallLocation": "C:\\Program Files\\Epic Games\\AlanWake2",
            "LaunchExecutable": "AlanWake2.exe",
            "AppVersionString": "1.2.5",
            "CatalogItemId": "abc123def456"
        }"#;
        let parsed = parse_epic_manifest_bytes(valid).expect("valid Epic manifest");
        assert_eq!(parsed.title, "Alan Wake 2");
        assert_eq!(
            parsed.install_dir,
            PathBuf::from(r"C:\Program Files\Epic Games\AlanWake2")
        );
        assert_eq!(parsed.executable_rel.as_deref(), Some("AlanWake2.exe"));
        assert_eq!(parsed.version.as_deref(), Some("1.2.5"));
        assert_eq!(parsed.launcher_source, "Epic");
        assert_eq!(parsed.external_id.as_deref(), Some("abc123def456"));

        let incomplete = br#"{
            "bIsIncompleteInstall": true,
            "AppName": "Sugar",
            "MainGameAppName": "Sugar",
            "DisplayName": "Alan Wake 2",
            "InstallLocation": "C:\\Epic\\AW2"
        }"#;
        assert!(parse_epic_manifest_bytes(incomplete).is_none());

        let dlc = br#"{
            "bIsIncompleteInstall": false,
            "AppName": "SugarDLC1",
            "MainGameAppName": "Sugar",
            "DisplayName": "Night Springs DLC",
            "InstallLocation": "C:\\Epic\\AW2"
        }"#;
        assert!(parse_epic_manifest_bytes(dlc).is_none());

        let missing_dir = br#"{"DisplayName": "Broken"}"#;
        assert!(parse_epic_manifest_bytes(missing_dir).is_none());
        assert!(parse_epic_manifest_bytes(b"{not valid json").is_none());
        assert!(parse_epic_manifest_bytes(b"").is_none());
    }

    #[test]
    fn parses_gog_info_primary_and_fallback_playtasks() {
        let game_dir = Path::new("/Games/Witcher3");
        let gog_primary = br#"{
            "gameId": "1207658924",
            "name": "The Witcher 3: Wild Hunt",
            "buildId": "54873920",
            "playTasks": [
                {
                    "category": "document",
                    "name": "Manual",
                    "path": "manual.pdf",
                    "type": "URLTask"
                },
                {
                    "category": "game",
                    "isPrimary": true,
                    "name": "Launch Witcher 3",
                    "path": "bin\\x64\\witcher3.exe",
                    "type": "FileTask"
                }
            ]
        }"#;
        let parsed = parse_gog_info_bytes(gog_primary, game_dir).expect("valid GOG info");
        assert_eq!(parsed.title, "The Witcher 3: Wild Hunt");
        assert_eq!(parsed.install_dir, game_dir);
        assert_eq!(parsed.executable_rel.as_deref(), Some("bin/x64/witcher3.exe"));
        assert_eq!(parsed.version.as_deref(), Some("54873920"));
        assert_eq!(parsed.launcher_source, "GOG");
        assert_eq!(parsed.external_id.as_deref(), Some("1207658924"));

        let gog_first_file = br#"{
            "gameId": 1441974651,
            "name": "Cyberpunk 2077",
            "playTasks": [
                {
                    "path": "REDprelauncher.exe",
                    "type": "FileTask"
                }
            ]
        }"#;
        let parsed_fallback =
            parse_gog_info_bytes(gog_first_file, game_dir).expect("valid GOG fallback");
        assert_eq!(parsed_fallback.title, "Cyberpunk 2077");
        assert_eq!(parsed_fallback.external_id.as_deref(), Some("1441974651"));
        assert_eq!(
            parsed_fallback.executable_rel.as_deref(),
            Some("REDprelauncher.exe")
        );

        let gog_escape = br#"{
            "gameId": "999",
            "name": "Escape Test",
            "playTasks": [
                {
                    "isPrimary": true,
                    "path": "../../evil.exe",
                    "type": "FileTask"
                }
            ]
        }"#;
        let escaped = parse_gog_info_bytes(gog_escape, game_dir).expect("parsed with safe none");
        assert_eq!(escaped.executable_rel, None);

        assert!(parse_gog_info_bytes(b"{}", game_dir).is_none());
        assert!(parse_gog_info_bytes(b"not-json", game_dir).is_none());
    }

    #[test]
    fn parses_heroic_legendary_and_gog_installed_json() {
        let legendary_json = br#"{
            "CelesteApp": {
                "app_name": "CelesteApp",
                "title": "Celeste",
                "install_path": "/Users/alice/Games/Heroic/Celeste",
                "executable": "Celeste.exe",
                "version": "1.4.0.0",
                "is_dlc": false
            },
            "CelesteOST": {
                "app_name": "CelesteOST",
                "title": "Celeste Soundtrack",
                "install_path": "/Users/alice/Games/Heroic/CelesteOST",
                "is_dlc": true
            }
        }"#;
        let leg = parse_heroic_installed_bytes(legendary_json);
        assert_eq!(leg.len(), 1);
        assert_eq!(leg[0].title, "Celeste");
        assert_eq!(leg[0].launcher_source, "Heroic");
        assert_eq!(leg[0].executable_rel.as_deref(), Some("Celeste.exe"));
        assert_eq!(leg[0].external_id.as_deref(), Some("CelesteApp"));

        let heroic_gog_json = br#"{
            "installed": [
                {
                    "appName": "1207658924",
                    "title": "Baldur's Gate 3",
                    "install_path": "/home/bob/Games/Heroic/BG3",
                    "executable": "bin/bg3.exe",
                    "version": "4.1.1",
                    "is_dlc": false
                },
                {
                    "appName": "999",
                    "install_path": "/home/bob/Games/Heroic/DLC",
                    "is_dlc": true
                }
            ]
        }"#;
        let gog = parse_heroic_installed_bytes(heroic_gog_json);
        assert_eq!(gog.len(), 1);
        assert_eq!(gog[0].title, "Baldur's Gate 3");
        assert_eq!(gog[0].launcher_source, "Heroic");
        assert_eq!(gog[0].executable_rel.as_deref(), Some("bin/bg3.exe"));
        assert_eq!(gog[0].version.as_deref(), Some("4.1.1"));

        assert!(parse_heroic_installed_bytes(b"{broken").is_empty());
        assert!(parse_heroic_installed_bytes(b"").is_empty());
    }

    #[test]
    fn parses_lutris_yml_and_rejects_incomplete_configs() {
        let yml = "\
name: 'Elden Ring'
game_slug: elden-ring
directory: /home/gamer/Games/elden-ring
game:
  exe: /home/gamer/Games/elden-ring/Game/eldenring.exe
  prefix: /home/gamer/Games/elden-ring
wine:
  exe: /usr/bin/wine
";
        let parsed = parse_lutris_yml_str(yml).expect("valid Lutris yml");
        assert_eq!(parsed.title, "Elden Ring");
        assert_eq!(parsed.external_id.as_deref(), Some("elden-ring"));
        assert_eq!(
            parsed.install_dir,
            PathBuf::from("/home/gamer/Games/elden-ring")
        );
        assert_eq!(
            parsed.executable_rel.as_deref(),
            Some("Game/eldenring.exe")
        );
        assert_eq!(parsed.launcher_source, "Lutris");

        let rel_yml = "\
name: \"Hades II\"
game_slug: hades-ii
directory: /home/gamer/Games/Hades2
game:
  exe: Ship/Hades2.exe
";
        let parsed_rel = parse_lutris_yml_str(rel_yml).expect("valid relative exe Lutris yml");
        assert_eq!(parsed_rel.title, "Hades II");
        assert_eq!(
            parsed_rel.executable_rel.as_deref(),
            Some("Ship/Hades2.exe")
        );

        let missing_dir = "name: No Directory\ngame_slug: no-dir\n";
        assert!(parse_lutris_yml_str(missing_dir).is_none());

        let missing_name = "game_slug: only-slug\ndirectory: /tmp/foo\n";
        assert!(parse_lutris_yml_str(missing_name).is_none());

        assert!(parse_lutris_yml_str("").is_none());
    }

    #[test]
    fn scans_epic_gog_heroic_and_lutris_directories_safely() {
        let dir = tempdir().unwrap();

        let epic_game_dir = dir.path().join("EpicGames").join("Control");
        fs::create_dir_all(&epic_game_dir).unwrap();
        let epic_manifests = dir.path().join("EpicManifests");
        fs::create_dir_all(&epic_manifests).unwrap();
        let epic_json = serde_json::json!({
            "bIsIncompleteInstall": false,
            "AppName": "ControlApp",
            "MainGameAppName": "ControlApp",
            "DisplayName": "Control Ultimate Edition",
            "InstallLocation": epic_game_dir.to_string_lossy(),
            "LaunchExecutable": "Control_DX12.exe",
            "AppVersionString": "1.30",
            "CatalogItemId": "cat-control"
        });
        fs::write(
            epic_manifests.join("control.item"),
            serde_json::to_vec(&epic_json).unwrap(),
        )
        .unwrap();

        let epic_found = scan_epic_manifests_dir(&epic_manifests);
        assert_eq!(epic_found.len(), 1);
        assert_eq!(epic_found[0].title, "Control Ultimate Edition");
        assert_eq!(epic_found[0].launcher_source, "Epic");

        let gog_root = dir.path().join("GOG Games");
        let gog_game_dir = gog_root.join("Hollow Knight");
        fs::create_dir_all(&gog_game_dir).unwrap();
        fs::write(
            gog_game_dir.join("goggame-1308320804.info"),
            br#"{"gameId":"1308320804","name":"Hollow Knight","playTasks":[{"isPrimary":true,"path":"hollow_knight.exe","type":"FileTask"}]}"#,
        )
        .unwrap();
        let gog_found = scan_gog_games_root(&gog_root);
        assert_eq!(gog_found.len(), 1);
        assert_eq!(gog_found[0].title, "Hollow Knight");
        assert_eq!(gog_found[0].launcher_source, "GOG");

        let heroic_cfg = dir.path().join("heroic");
        let heroic_game_dir = dir.path().join("HeroicGames").join("Sifu");
        fs::create_dir_all(&heroic_game_dir).unwrap();
        fs::create_dir_all(heroic_cfg.join("legendaryConfig").join("legendary")).unwrap();
        let heroic_json = serde_json::json!({
            "SifuApp": {
                "app_name": "SifuApp",
                "title": "Sifu",
                "install_path": heroic_game_dir.to_string_lossy(),
                "executable": "Sifu.exe",
                "is_dlc": false
            }
        });
        fs::write(
            heroic_cfg
                .join("legendaryConfig")
                .join("legendary")
                .join("installed.json"),
            serde_json::to_vec(&heroic_json).unwrap(),
        )
        .unwrap();
        let heroic_found = scan_heroic_config_dir(&heroic_cfg);
        assert_eq!(heroic_found.len(), 1);
        assert_eq!(heroic_found[0].title, "Sifu");
        assert_eq!(heroic_found[0].launcher_source, "Heroic");

        let lutris_games = dir.path().join("lutris_games");
        let lutris_game_dir = dir.path().join("LutrisGames").join("Stardew");
        fs::create_dir_all(&lutris_games).unwrap();
        fs::create_dir_all(&lutris_game_dir).unwrap();
        let lutris_yml = format!(
            "name: Stardew Valley\ngame_slug: stardew-valley\ndirectory: {}\ngame:\n  exe: StardewValley.exe\n",
            lutris_game_dir.display()
        );
        fs::write(lutris_games.join("stardew.yml"), lutris_yml).unwrap();
        let lutris_found = scan_lutris_games_dir(&lutris_games);
        assert_eq!(lutris_found.len(), 1);
        assert_eq!(lutris_found[0].title, "Stardew Valley");
        assert_eq!(lutris_found[0].launcher_source, "Lutris");
    }
}
