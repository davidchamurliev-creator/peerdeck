use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

const MAX_VDF_DEPTH: usize = 32;
const MAX_STEAM_MANIFESTS: usize = 500;
const MAX_VDF_FILE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_ACF_FILE_BYTES: u64 = 1024 * 1024;
const MAX_LOCALCONFIG_VDF_BYTES: u64 = 16 * 1024 * 1024;
const MAX_STEAM_USERDATA_PROFILES: usize = 16;
const MAX_STEAM_ARTWORK_BYTES: u64 = 20 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SteamLibraryApp {
    pub app_id: u64,
    pub name: String,
    pub install_dir_name: String,
    pub full_install_path: String,
    pub size_on_disk: u64,
    pub last_played_unix: Option<i64>,
    #[serde(default)]
    pub playtime_seconds: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum VdfToken {
    Str(String),
    LBrace,
    RBrace,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum VdfValue {
    Str(String),
    Map(Vec<(String, VdfValue)>),
}

fn tokenize_vdf(content: &str) -> Vec<VdfToken> {
    let input = content.strip_prefix('\u{feff}').unwrap_or(content);
    let chars: Vec<char> = input.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0usize;

    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if ch == '/' && chars.get(i + 1) == Some(&'/') {
            i += 2;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if ch == '{' {
            tokens.push(VdfToken::LBrace);
            i += 1;
            continue;
        }
        if ch == '}' {
            tokens.push(VdfToken::RBrace);
            i += 1;
            continue;
        }
        if ch == '"' {
            i += 1;
            let mut value = String::new();
            while i < chars.len() {
                let c = chars[i];
                if c == '"' {
                    i += 1;
                    break;
                }
                if c == '\\' && i + 1 < chars.len() {
                    let next = chars[i + 1];
                    match next {
                        '\\' => value.push('\\'),
                        '"' => value.push('"'),
                        'n' => value.push('\n'),
                        'r' => value.push('\r'),
                        't' => value.push('\t'),
                        other => value.push(other),
                    }
                    i += 2;
                    continue;
                }
                value.push(c);
                i += 1;
            }
            tokens.push(VdfToken::Str(value));
            continue;
        }

        let mut word = String::new();
        while i < chars.len() {
            let c = chars[i];
            if c.is_whitespace() || c == '{' || c == '}' || c == '"' {
                break;
            }
            if c == '/' && chars.get(i + 1) == Some(&'/') {
                break;
            }
            word.push(c);
            i += 1;
        }
        if !word.is_empty() {
            tokens.push(VdfToken::Str(word));
        }
    }

    tokens
}

fn parse_vdf_entries(
    tokens: &[VdfToken],
    pos: &mut usize,
    depth: usize,
) -> Option<Vec<(String, VdfValue)>> {
    if depth > MAX_VDF_DEPTH {
        return None;
    }
    let mut entries = Vec::new();
    while *pos < tokens.len() {
        match &tokens[*pos] {
            VdfToken::RBrace => {
                *pos += 1;
                return Some(entries);
            }
            VdfToken::Str(key) => {
                let key = key.clone();
                *pos += 1;
                if *pos >= tokens.len() {
                    break;
                }
                match &tokens[*pos] {
                    VdfToken::Str(val) => {
                        entries.push((key, VdfValue::Str(val.clone())));
                        *pos += 1;
                    }
                    VdfToken::LBrace => {
                        *pos += 1;
                        let nested = parse_vdf_entries(tokens, pos, depth + 1)?;
                        entries.push((key, VdfValue::Map(nested)));
                    }
                    VdfToken::RBrace => {
                        break;
                    }
                }
            }
            VdfToken::LBrace => {
                *pos += 1;
                let _ = parse_vdf_entries(tokens, pos, depth + 1)?;
            }
        }
    }
    Some(entries)
}

fn parse_vdf_document(content: &str) -> Vec<(String, VdfValue)> {
    let tokens = tokenize_vdf(content);
    let mut pos = 0usize;
    parse_vdf_entries(&tokens, &mut pos, 0).unwrap_or_default()
}

fn push_unique_path(paths: &mut Vec<PathBuf>, seen: &mut HashSet<String>, raw: &str) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return;
    }
    if seen.insert(trimmed.to_string()) {
        paths.push(PathBuf::from(trimmed));
    }
}

fn collect_library_paths(
    entries: &[(String, VdfValue)],
    inside_library_folders_root: bool,
    paths: &mut Vec<PathBuf>,
    seen: &mut HashSet<String>,
) {
    for (key, value) in entries {
        match value {
            VdfValue::Str(val) => {
                if key.eq_ignore_ascii_case("path")
                    || (inside_library_folders_root
                        && !key.is_empty()
                        && key.bytes().all(|b| b.is_ascii_digit()))
                {
                    push_unique_path(paths, seen, val);
                }
            }
            VdfValue::Map(children) => {
                if key.eq_ignore_ascii_case("apps") {
                    continue;
                }
                let is_root = key.eq_ignore_ascii_case("libraryfolders");
                collect_library_paths(children, is_root, paths, seen);
            }
        }
    }
}

pub fn parse_steam_library_folders_vdf(content: &str) -> Vec<PathBuf> {
    let doc = parse_vdf_document(content);
    let mut paths = Vec::new();
    let mut seen = HashSet::new();
    collect_library_paths(&doc, false, &mut paths, &mut seen);
    paths
}

fn is_steam_runtime_or_tool(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower == "steamworks common redistributables"
        || lower.starts_with("proton")
        || lower.starts_with("steam linux runtime")
}

fn is_safe_install_dir_name(raw: &str) -> bool {
    if raw.is_empty()
        || raw.contains('\0')
        || raw.contains('\\')
        || raw.contains(':')
        || raw.starts_with('/')
    {
        return false;
    }
    let path = Path::new(raw);
    if path.is_absolute() {
        return false;
    }
    let mut has_normal = false;
    for comp in path.components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_string_lossy();
                if s.is_empty() || s == "." || s == ".." {
                    return false;
                }
                has_normal = true;
            }
            Component::CurDir
            | Component::ParentDir
            | Component::RootDir
            | Component::Prefix(_) => return false,
        }
    }
    has_normal
}

fn find_app_state_entries(doc: &[(String, VdfValue)]) -> &[(String, VdfValue)] {
    for (key, value) in doc {
        if key.eq_ignore_ascii_case("appstate")
            && let VdfValue::Map(entries) = value
        {
            return entries.as_slice();
        }
    }
    doc
}

pub fn parse_steam_appmanifest_acf(content: &str, steamapps_dir: &Path) -> Option<SteamLibraryApp> {
    let doc = parse_vdf_document(content);
    let entries = find_app_state_entries(&doc);

    let mut app_id: Option<u64> = None;
    let mut name: Option<String> = None;
    let mut install_dir_name: Option<String> = None;
    let mut size_on_disk: u64 = 0;
    let mut last_played_unix: Option<i64> = None;

    for (key, value) in entries {
        let VdfValue::Str(val) = value else {
            continue;
        };
        if key.eq_ignore_ascii_case("appid") {
            app_id = val.trim().parse::<u64>().ok().filter(|id| *id > 0);
        } else if key.eq_ignore_ascii_case("name") {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                name = Some(trimmed.to_string());
            }
        } else if key.eq_ignore_ascii_case("installdir") {
            let trimmed = val.trim();
            if is_safe_install_dir_name(trimmed) {
                install_dir_name = Some(trimmed.to_string());
            }
        } else if key.eq_ignore_ascii_case("sizeondisk") {
            if let Ok(parsed) = val.trim().parse::<u64>() {
                size_on_disk = parsed;
            }
        } else if key.eq_ignore_ascii_case("lastplayed")
            && let Ok(parsed) = val.trim().parse::<i64>()
            && parsed > 0
        {
            last_played_unix = Some(parsed);
        }
    }

    let app_id = app_id?;
    let name = name?;
    if is_steam_runtime_or_tool(&name) {
        return None;
    }
    let install_dir_name = install_dir_name?;
    let full_install_path = steamapps_dir
        .join("common")
        .join(&install_dir_name)
        .to_string_lossy()
        .into_owned();

    Some(SteamLibraryApp {
        app_id,
        name,
        install_dir_name,
        full_install_path,
        size_on_disk,
        last_played_unix,
        playtime_seconds: None,
    })
}

fn find_vdf_map<'a>(
    entries: &'a [(String, VdfValue)],
    key: &str,
) -> Option<&'a [(String, VdfValue)]> {
    for (k, v) in entries {
        if k.eq_ignore_ascii_case(key)
            && let VdfValue::Map(children) = v
        {
            return Some(children.as_slice());
        }
    }
    None
}

pub fn parse_steam_localconfig_playtime_minutes(content: &str) -> HashMap<u64, u64> {
    if content.len() > MAX_LOCALCONFIG_VDF_BYTES as usize {
        return HashMap::new();
    }
    let doc = parse_vdf_document(content);
    let Some(root) = find_vdf_map(&doc, "UserLocalConfigStore") else {
        return HashMap::new();
    };
    let Some(software) = find_vdf_map(root, "Software") else {
        return HashMap::new();
    };
    let Some(valve) = find_vdf_map(software, "Valve") else {
        return HashMap::new();
    };
    let Some(steam) = find_vdf_map(valve, "Steam") else {
        return HashMap::new();
    };
    let Some(apps) = find_vdf_map(steam, "apps") else {
        return HashMap::new();
    };

    let mut result: HashMap<u64, u64> = HashMap::new();
    for (app_key, app_val) in apps {
        let Ok(app_id) = app_key.trim().parse::<u64>() else {
            continue;
        };
        if app_id == 0 {
            continue;
        }
        let VdfValue::Map(fields) = app_val else {
            continue;
        };
        for (field_key, field_val) in fields {
            if field_key.eq_ignore_ascii_case("playtime")
                && let VdfValue::Str(raw_minutes) = field_val
                && let Ok(minutes) = raw_minutes.trim().parse::<u64>()
                && minutes > 0
            {
                result
                    .entry(app_id)
                    .and_modify(|cur| *cur = (*cur).max(minutes))
                    .or_insert(minutes);
            }
        }
    }
    result
}

pub fn discover_steam_playtime_seconds(steam_roots: &[PathBuf]) -> HashMap<u64, u64> {
    let mut playtimes: HashMap<u64, u64> = HashMap::new();
    let mut scanned_profiles = 0usize;

    for root in steam_roots {
        if scanned_profiles >= MAX_STEAM_USERDATA_PROFILES {
            break;
        }
        let userdata_dir = root.join("userdata");
        let is_real_dir = fs::symlink_metadata(&userdata_dir)
            .map(|m| m.is_dir() && !m.file_type().is_symlink())
            .unwrap_or(false);
        if !is_real_dir {
            continue;
        }
        let Ok(read_dir) = fs::read_dir(&userdata_dir) else {
            continue;
        };
        let mut profile_dirs: Vec<PathBuf> = read_dir
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                fs::symlink_metadata(path)
                    .map(|m| m.is_dir() && !m.file_type().is_symlink())
                    .unwrap_or(false)
            })
            .collect();
        profile_dirs.sort();

        for profile_dir in profile_dirs {
            if scanned_profiles >= MAX_STEAM_USERDATA_PROFILES {
                break;
            }
            scanned_profiles += 1;

            let localconfig_path = profile_dir.join("config").join("localconfig.vdf");
            let Some(content) = read_bounded_text(&localconfig_path, MAX_LOCALCONFIG_VDF_BYTES)
            else {
                continue;
            };
            for (app_id, minutes) in parse_steam_localconfig_playtime_minutes(&content) {
                let seconds = minutes.saturating_mul(60);
                playtimes
                    .entry(app_id)
                    .and_modify(|cur| *cur = (*cur).max(seconds))
                    .or_insert(seconds);
            }
        }
    }

    playtimes
}

fn read_bounded_text(path: &Path, max_bytes: u64) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() || meta.len() > max_bytes {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn push_unique_steamapps_dir(
    dirs: &mut Vec<PathBuf>,
    seen: &mut HashSet<PathBuf>,
    candidate: PathBuf,
) {
    let key = fs::canonicalize(&candidate).unwrap_or_else(|_| candidate.clone());
    if seen.insert(key) {
        dirs.push(candidate);
    }
}

fn is_appmanifest_filename(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("appmanifest_") && lower.ends_with(".acf")
}

pub fn discover_steam_installed_apps(steam_roots: &[PathBuf]) -> Vec<SteamLibraryApp> {
    let mut steamapps_dirs: Vec<PathBuf> = Vec::new();
    let mut seen_dirs: HashSet<PathBuf> = HashSet::new();

    for root in steam_roots {
        let root_steamapps = root.join("steamapps");
        push_unique_steamapps_dir(&mut steamapps_dirs, &mut seen_dirs, root_steamapps.clone());

        let vdf_candidates = [
            root_steamapps.join("libraryfolders.vdf"),
            root.join("config").join("libraryfolders.vdf"),
        ];
        for vdf_path in &vdf_candidates {
            if let Some(content) = read_bounded_text(vdf_path, MAX_VDF_FILE_BYTES) {
                for folder in parse_steam_library_folders_vdf(&content) {
                    push_unique_steamapps_dir(
                        &mut steamapps_dirs,
                        &mut seen_dirs,
                        folder.join("steamapps"),
                    );
                }
            }
        }
    }

    let playtimes = discover_steam_playtime_seconds(steam_roots);
    let mut discovered: Vec<SteamLibraryApp> = Vec::new();
    let mut seen_app_ids: HashSet<u64> = HashSet::new();
    let mut scanned_manifests = 0usize;

    for steamapps_dir in steamapps_dirs {
        if scanned_manifests >= MAX_STEAM_MANIFESTS {
            break;
        }
        let Ok(read_dir) = fs::read_dir(&steamapps_dir) else {
            continue;
        };
        let mut manifest_paths: Vec<PathBuf> = read_dir
            .flatten()
            .filter_map(|entry| {
                let file_name = entry.file_name();
                let name_str = file_name.to_str()?;
                if is_appmanifest_filename(name_str) {
                    Some(entry.path())
                } else {
                    None
                }
            })
            .collect();
        manifest_paths.sort();

        for manifest_path in manifest_paths {
            if scanned_manifests >= MAX_STEAM_MANIFESTS {
                break;
            }
            scanned_manifests += 1;

            let Some(content) = read_bounded_text(&manifest_path, MAX_ACF_FILE_BYTES) else {
                continue;
            };
            let Some(mut app) = parse_steam_appmanifest_acf(&content, &steamapps_dir) else {
                continue;
            };
            if !Path::new(&app.full_install_path).exists() {
                continue;
            }
            app.playtime_seconds = playtimes.get(&app.app_id).copied();
            if seen_app_ids.insert(app.app_id) {
                discovered.push(app);
            }
        }
    }

    discovered.sort_by_key(|app| app.app_id);
    discovered
}

fn is_safe_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| !m.file_type().is_symlink() && m.is_dir())
        .unwrap_or(false)
}

fn is_safe_artwork_file(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| {
            !m.file_type().is_symlink()
                && m.file_type().is_file()
                && m.len() > 0
                && m.len() <= MAX_STEAM_ARTWORK_BYTES
        })
        .unwrap_or(false)
}

pub fn find_local_steam_artwork(
    steam_roots: &[PathBuf],
    app_id: u64,
) -> (Option<PathBuf>, Option<PathBuf>) {
    if app_id == 0 {
        return (None, None);
    }

    let mut cover: Option<PathBuf> = None;
    let mut hero: Option<PathBuf> = None;

    for root in steam_roots {
        if !is_safe_real_dir(root) {
            continue;
        }
        let appcache_dir = root.join("appcache");
        if !is_safe_real_dir(&appcache_dir) {
            continue;
        }
        let cache_dir = appcache_dir.join("librarycache");
        if !is_safe_real_dir(&cache_dir) {
            continue;
        }

        let app_subdir = cache_dir.join(app_id.to_string());
        let subdir_ok = is_safe_real_dir(&app_subdir);

        if cover.is_none() {
            let mut cover_candidates = vec![
                cache_dir.join(format!("{app_id}_library_600x900.jpg")),
                cache_dir.join(format!("{app_id}_library_600x900.png")),
            ];
            if subdir_ok {
                cover_candidates.push(app_subdir.join("library_600x900.jpg"));
                cover_candidates.push(app_subdir.join("library_capsule.jpg"));
            }
            cover_candidates.push(cache_dir.join(format!("{app_id}_header.jpg")));

            cover = cover_candidates
                .into_iter()
                .find(|candidate| is_safe_artwork_file(candidate));
        }

        if hero.is_none() {
            let mut hero_candidates = vec![
                cache_dir.join(format!("{app_id}_library_hero.jpg")),
                cache_dir.join(format!("{app_id}_library_hero.png")),
            ];
            if subdir_ok {
                hero_candidates.push(app_subdir.join("library_hero.jpg"));
            }

            hero = hero_candidates
                .into_iter()
                .find(|candidate| is_safe_artwork_file(candidate));
        }

        if cover.is_some() && hero.is_some() {
            break;
        }
    }

    (cover, hero)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn parses_modern_and_windows_escaped_libraryfolders_vdf() {
        let vdf = r#"
"libraryfolders"
{
    "0"
    {
        "path"      "/Users/alice/Library/Application Support/Steam"
        "label"     ""
        "contentid" "123456789"
        "apps"
        {
            "730"   "34567890"
        }
    }
    "1"
    {
        "path"      "D:\\SteamLibrary"
        "label"     "Games SSD"
        "apps"
        {
            "1245620"   "60000000000"
        }
    }
    "2"
    {
        "path"      "E:\\Games\\Steam Library"
    }
}
"#;
        let folders = parse_steam_library_folders_vdf(vdf);
        assert_eq!(
            folders,
            vec![
                PathBuf::from("/Users/alice/Library/Application Support/Steam"),
                PathBuf::from(r"D:\SteamLibrary"),
                PathBuf::from(r"E:\Games\Steam Library"),
            ]
        );
    }

    #[test]
    fn parses_legacy_libraryfolders_vdf() {
        let vdf = r#"
"LibraryFolders"
{
    "TimeNextStatsReport"   "1700000000"
    "ContentStatsID"        "-999999"
    "1"                     "D:\\SteamLibrary"
    "2"                     "/mnt/games/steam"
}
"#;
        let folders = parse_steam_library_folders_vdf(vdf);
        assert_eq!(
            folders,
            vec![
                PathBuf::from(r"D:\SteamLibrary"),
                PathBuf::from("/mnt/games/steam"),
            ]
        );
    }

    #[test]
    fn parses_appmanifest_acf_and_filters_steam_tools() {
        let steamapps = Path::new("/opt/steam/steamapps");

        let hollow_knight_acf = r#"
"AppState"
{
    "appid"         "367520"
    "Universe"      "1"
    "name"          "Hollow Knight"
    "StateFlags"    "4"
    "installdir"    "Hollow Knight"
    "LastUpdated"   "1701234567"
    "SizeOnDisk"    "8589934592"
    "LastPlayed"    "1710000123"
}
"#;
        let app = parse_steam_appmanifest_acf(hollow_knight_acf, steamapps).unwrap();
        assert_eq!(
            app,
            SteamLibraryApp {
                app_id: 367520,
                name: "Hollow Knight".to_string(),
                install_dir_name: "Hollow Knight".to_string(),
                full_install_path: steamapps
                    .join("common")
                    .join("Hollow Knight")
                    .to_string_lossy()
                    .into_owned(),
                size_on_disk: 8_589_934_592,
                last_played_unix: Some(1_710_000_123),
                playtime_seconds: None,
            }
        );

        let never_played_acf = r#"
"AppState"
{
    "appid"         "504230"
    "name"          "Celeste"
    "installdir"    "Celeste"
    "SizeOnDisk"    "1200000000"
    "LastPlayed"    "0"
}
"#;
        let celeste = parse_steam_appmanifest_acf(never_played_acf, steamapps).unwrap();
        assert_eq!(celeste.last_played_unix, None);

        let proton_acf = r#"
"AppState"
{
    "appid"         "1493710"
    "name"          "Proton Experimental"
    "installdir"    "Proton - Experimental"
    "SizeOnDisk"    "1000000000"
}
"#;
        assert!(parse_steam_appmanifest_acf(proton_acf, steamapps).is_none());

        let redist_acf = r#"
"AppState"
{
    "appid"         "228980"
    "name"          "Steamworks Common Redistributables"
    "installdir"    "Steamworks Shared"
    "SizeOnDisk"    "500000000"
}
"#;
        assert!(parse_steam_appmanifest_acf(redist_acf, steamapps).is_none());

        let runtime_acf = r#"
"AppState"
{
    "appid"         "1628350"
    "name"          "Steam Linux Runtime 3.0 (sniper)"
    "installdir"    "SteamLinuxRuntime_sniper"
    "SizeOnDisk"    "700000000"
}
"#;
        assert!(parse_steam_appmanifest_acf(runtime_acf, steamapps).is_none());
    }

    #[test]
    fn discovers_installed_apps_across_root_and_linked_libraries() {
        let temp = tempdir().unwrap();
        let primary_root = temp.path().join("steam_primary");
        let secondary_lib = temp.path().join("steam_secondary");

        let primary_steamapps = primary_root.join("steamapps");
        let secondary_steamapps = secondary_lib.join("steamapps");

        fs::create_dir_all(primary_steamapps.join("common/Hades")).unwrap();
        fs::create_dir_all(primary_steamapps.join("common/Proton - Experimental")).unwrap();
        fs::create_dir_all(secondary_steamapps.join("common/EldenRing")).unwrap();

        let escaped_secondary = secondary_lib
            .to_string_lossy()
            .replace('\\', "\\\\");
        let vdf = format!(
            "\"libraryfolders\"\n{{\n    \"0\"\n    {{\n        \"path\" \"{escaped_secondary}\"\n    }}\n}}\n"
        );
        fs::write(primary_steamapps.join("libraryfolders.vdf"), vdf).unwrap();

        fs::write(
            primary_steamapps.join("appmanifest_1145360.acf"),
            r#"
"AppState"
{
    "appid"         "1145360"
    "name"          "Hades"
    "installdir"    "Hades"
    "SizeOnDisk"    "12000000000"
    "LastPlayed"    "1705000000"
}
"#,
        )
        .unwrap();

        fs::write(
            primary_steamapps.join("appmanifest_1493710.acf"),
            r#"
"AppState"
{
    "appid"         "1493710"
    "name"          "Proton Experimental"
    "installdir"    "Proton - Experimental"
    "SizeOnDisk"    "1000000000"
}
"#,
        )
        .unwrap();

        fs::write(
            primary_steamapps.join("appmanifest_999999.acf"),
            r#"
"AppState"
{
    "appid"         "999999"
    "name"          "Missing Game"
    "installdir"    "DoesNotExistOnDisk"
    "SizeOnDisk"    "500000"
}
"#,
        )
        .unwrap();

        fs::write(
            secondary_steamapps.join("appmanifest_1245620.acf"),
            r#"
"AppState"
{
    "appid"         "1245620"
    "name"          "ELDEN RING"
    "installdir"    "EldenRing"
    "SizeOnDisk"    "60000000000"
    "LastPlayed"    "1712000000"
}
"#,
        )
        .unwrap();

        let apps = discover_steam_installed_apps(&[primary_root]);
        assert_eq!(apps.len(), 2);

        assert_eq!(apps[0].app_id, 1_145_360);
        assert_eq!(apps[0].name, "Hades");
        assert_eq!(apps[0].install_dir_name, "Hades");
        assert_eq!(
            apps[0].full_install_path,
            primary_steamapps
                .join("common/Hades")
                .to_string_lossy()
                .into_owned()
        );
        assert_eq!(apps[0].size_on_disk, 12_000_000_000);
        assert_eq!(apps[0].last_played_unix, Some(1_705_000_000));

        assert_eq!(apps[1].app_id, 1_245_620);
        assert_eq!(apps[1].name, "ELDEN RING");
        assert_eq!(apps[1].install_dir_name, "EldenRing");
        assert_eq!(
            apps[1].full_install_path,
            secondary_steamapps
                .join("common/EldenRing")
                .to_string_lossy()
                .into_owned()
        );
        assert_eq!(apps[1].size_on_disk, 60_000_000_000);
        assert_eq!(apps[1].last_played_unix, Some(1_712_000_000));
        assert_eq!(apps[1].playtime_seconds, None);
    }

    #[test]
    fn parses_localconfig_playtime_minutes_and_hydrates_installed_apps() {
        let localconfig_a = r#"
"userlocalconfigstore"
{
    "software"
    {
        "valve"
        {
            "steam"
            {
                "Apps"
                {
                    "1145360"
                    {
                        "LastPlayed"    "1705000000"
                        "playtime"      "120"
                    }
                    "1245620"
                    {
                        "Playtime"      "90"
                    }
                    "504230"
                    {
                        "Playtime"      "0"
                    }
                }
            }
        }
    }
}
"#;
        let minutes = parse_steam_localconfig_playtime_minutes(localconfig_a);
        assert_eq!(minutes.get(&1_145_360), Some(&120));
        assert_eq!(minutes.get(&1_245_620), Some(&90));
        assert_eq!(minutes.get(&504_230), None);

        let localconfig_b = r#"
"UserLocalConfigStore"
{
    "Software"
    {
        "Valve"
        {
            "Steam"
            {
                "apps"
                {
                    "1145360"
                    {
                        "Playtime"      "45"
                    }
                    "1245620"
                    {
                        "Playtime"      "300"
                    }
                }
            }
        }
    }
}
"#;

        let temp = tempdir().unwrap();
        let steam_root = temp.path().join("Steam");
        let steamapps = steam_root.join("steamapps");
        fs::create_dir_all(steamapps.join("common/Hades")).unwrap();
        fs::create_dir_all(steamapps.join("common/EldenRing")).unwrap();

        fs::write(
            steamapps.join("appmanifest_1145360.acf"),
            r#"
"AppState"
{
    "appid"         "1145360"
    "name"          "Hades"
    "installdir"    "Hades"
    "SizeOnDisk"    "12000000000"
}
"#,
        )
        .unwrap();
        fs::write(
            steamapps.join("appmanifest_1245620.acf"),
            r#"
"AppState"
{
    "appid"         "1245620"
    "name"          "ELDEN RING"
    "installdir"    "EldenRing"
    "SizeOnDisk"    "60000000000"
}
"#,
        )
        .unwrap();

        let profile_1_cfg = steam_root.join("userdata/111111/config");
        let profile_2_cfg = steam_root.join("userdata/222222/config");
        fs::create_dir_all(&profile_1_cfg).unwrap();
        fs::create_dir_all(&profile_2_cfg).unwrap();
        fs::write(profile_1_cfg.join("localconfig.vdf"), localconfig_a).unwrap();
        fs::write(profile_2_cfg.join("localconfig.vdf"), localconfig_b).unwrap();

        let apps = discover_steam_installed_apps(&[steam_root]);
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].app_id, 1_145_360);
        assert_eq!(apps[0].playtime_seconds, Some(120 * 60));
        assert_eq!(apps[1].app_id, 1_245_620);
        assert_eq!(apps[1].playtime_seconds, Some(300 * 60));
    }

    #[test]
    fn finds_local_steam_artwork_in_flat_and_subfolder_layouts_and_rejects_symlinks() {
        let temp = tempdir().unwrap();

        let flat_root = temp.path().join("steam_flat");
        let flat_cache = flat_root.join("appcache/librarycache");
        fs::create_dir_all(&flat_cache).unwrap();
        let flat_cover = flat_cache.join("367520_library_600x900.jpg");
        let flat_hero = flat_cache.join("367520_library_hero.png");
        fs::write(&flat_cover, b"\xFF\xD8\xFF\xE0fakejpg").unwrap();
        fs::write(&flat_hero, b"\x89PNG\r\n\x1A\nfakepng").unwrap();

        let (found_cover, found_hero) = find_local_steam_artwork(&[flat_root], 367520);
        assert_eq!(found_cover, Some(flat_cover));
        assert_eq!(found_hero, Some(flat_hero));

        let sub_root = temp.path().join("steam_sub");
        let sub_app_dir = sub_root.join("appcache/librarycache/1245620");
        fs::create_dir_all(&sub_app_dir).unwrap();
        let sub_cover = sub_app_dir.join("library_capsule.jpg");
        let sub_hero = sub_app_dir.join("library_hero.jpg");
        fs::write(&sub_cover, b"\xFF\xD8\xFF\xE0subjpg").unwrap();
        fs::write(&sub_hero, b"\xFF\xD8\xFF\xE0herojpg").unwrap();

        let (found_sub_cover, found_sub_hero) = find_local_steam_artwork(&[sub_root], 1_245_620);
        assert_eq!(found_sub_cover, Some(sub_cover));
        assert_eq!(found_sub_hero, Some(sub_hero));

        let empty_root = temp.path().join("steam_empty");
        let empty_cache = empty_root.join("appcache/librarycache");
        fs::create_dir_all(&empty_cache).unwrap();
        fs::write(empty_cache.join("504230_library_600x900.jpg"), b"").unwrap();
        let (empty_cover, empty_hero) = find_local_steam_artwork(&[empty_root], 504_230);
        assert_eq!(empty_cover, None);
        assert_eq!(empty_hero, None);

        #[cfg(unix)]
        {
            let outside = temp.path().join("outside.jpg");
            fs::write(&outside, b"\xFF\xD8\xFF\xE0secret").unwrap();

            let sym_root = temp.path().join("steam_sym");
            let sym_cache = sym_root.join("appcache/librarycache");
            fs::create_dir_all(&sym_cache).unwrap();
            std::os::unix::fs::symlink(&outside, sym_cache.join("730_library_600x900.jpg"))
                .unwrap();
            std::os::unix::fs::symlink(&outside, sym_cache.join("730_library_hero.jpg")).unwrap();

            let (sym_cover, sym_hero) = find_local_steam_artwork(&[sym_root], 730);
            assert_eq!(sym_cover, None);
            assert_eq!(sym_hero, None);
        }

        assert_eq!(find_local_steam_artwork(&[], 0), (None, None));
    }
}
