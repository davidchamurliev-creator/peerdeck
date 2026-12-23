use serde::{Deserialize, Serialize};
#[cfg(any(target_os = "macos", target_os = "linux", test))]
use std::collections::HashSet;
#[cfg(any(target_os = "macos", target_os = "linux", test))]
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CompatRunnerInfo {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub executable_path: String,
    pub platform: String,
}

pub fn detect_installed_compat_runners() -> Vec<CompatRunnerInfo> {
    #[cfg(target_os = "macos")]
    {
        let home = current_home_dir();
        detect_macos_compat_runners(
            home.as_deref(),
            Path::new("/Applications"),
            &[Path::new("/opt/homebrew/bin"), Path::new("/usr/local/bin")],
        )
    }
    #[cfg(target_os = "linux")]
    {
        let home = current_home_dir();
        detect_linux_compat_runners(home.as_deref(), Path::new("/usr/bin"))
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        Vec::new()
    }
}

pub fn resolve_compat_command(
    executable: &Path,
    args: &[String],
    runner_id: Option<&str>,
    available_runners: &[CompatRunnerInfo],
) -> (PathBuf, Vec<String>, Vec<(String, String)>) {
    resolve_compat_command_for_platform(
        executable,
        args,
        runner_id,
        available_runners,
        cfg!(target_os = "windows"),
    )
}

pub(crate) fn is_windows_executable(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
}

fn resolve_compat_command_for_platform(
    executable: &Path,
    args: &[String],
    runner_id: Option<&str>,
    available_runners: &[CompatRunnerInfo],
    is_windows: bool,
) -> (PathBuf, Vec<String>, Vec<(String, String)>) {
    let trimmed = runner_id.map(str::trim).unwrap_or("");
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("native") {
        return (executable.to_path_buf(), args.to_vec(), Vec::new());
    }

    let selected = if trimmed.eq_ignore_ascii_case("auto") {
        if is_windows || !is_windows_executable(executable) {
            return (executable.to_path_buf(), args.to_vec(), Vec::new());
        }
        pick_auto_runner(available_runners)
    } else {
        available_runners.iter().find(|runner| {
            runner.id.eq_ignore_ascii_case(trimmed) || runner.name.eq_ignore_ascii_case(trimmed)
        })
    };

    let Some(runner) = selected else {
        return (executable.to_path_buf(), args.to_vec(), Vec::new());
    };

    wrap_command_for_runner(executable, args, runner)
}

fn pick_auto_runner(available_runners: &[CompatRunnerInfo]) -> Option<&CompatRunnerInfo> {
    available_runners
        .iter()
        .min_by_key(|runner| runner_auto_priority(&runner.kind))
}

fn runner_auto_priority(kind: &str) -> u8 {
    match kind.to_ascii_lowercase().as_str() {
        "ge-proton" => 0,
        "proton" => 1,
        "crossover" => 2,
        "whisky" => 3,
        "kegworks" => 4,
        "wineskin" => 5,
        "wine" => 6,
        _ => 7,
    }
}

fn wrap_command_for_runner(
    executable: &Path,
    args: &[String],
    runner: &CompatRunnerInfo,
) -> (PathBuf, Vec<String>, Vec<(String, String)>) {
    let program = PathBuf::from(&runner.executable_path);
    let exe_str = executable.to_string_lossy().into_owned();
    let kind_lower = runner.kind.to_ascii_lowercase();

    match kind_lower.as_str() {
        "proton" | "ge-proton" => {
            let mut wrapped_args = Vec::with_capacity(args.len() + 2);
            wrapped_args.push("run".to_string());
            wrapped_args.push(exe_str);
            wrapped_args.extend(args.iter().cloned());

            let mut extra_env = Vec::new();
            if std::env::var_os("STEAM_COMPAT_CLIENT_INSTALL_PATH").is_none() {
                extra_env.push((
                    "STEAM_COMPAT_CLIENT_INSTALL_PATH".to_string(),
                    infer_steam_client_path(&runner.executable_path),
                ));
            }
            if std::env::var_os("STEAM_COMPAT_DATA_PATH").is_none() {
                extra_env.push((
                    "STEAM_COMPAT_DATA_PATH".to_string(),
                    infer_compat_data_path(executable),
                ));
            }
            (program, wrapped_args, extra_env)
        }
        _ => {
            let mut wrapped_args = Vec::with_capacity(args.len() + 1);
            wrapped_args.push(exe_str);
            wrapped_args.extend(args.iter().cloned());
            (program, wrapped_args, Vec::new())
        }
    }
}

fn infer_steam_client_path(runner_executable: &str) -> String {
    let path = Path::new(runner_executable);
    for ancestor in path.ancestors() {
        if let Some(name) = ancestor.file_name().and_then(|n| n.to_str())
            && (name.eq_ignore_ascii_case("steamapps")
                || name.eq_ignore_ascii_case("compatibilitytools.d"))
            && let Some(parent) = ancestor.parent()
            && !parent.as_os_str().is_empty()
        {
            return parent.to_string_lossy().into_owned();
        }
    }
    if let Some(home) = current_home_dir() {
        return home
            .join(".local")
            .join("share")
            .join("Steam")
            .to_string_lossy()
            .into_owned();
    }
    "/usr/share/steam".to_string()
}

fn infer_compat_data_path(executable: &Path) -> String {
    let raw_label = executable
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .or_else(|| executable.file_stem().and_then(|n| n.to_str()))
        .unwrap_or("default");
    let slug = slugify_id(raw_label);
    let final_slug = if slug.is_empty() {
        "default".to_string()
    } else {
        slug
    };
    if let Some(home) = current_home_dir() {
        return home
            .join(".local")
            .join("share")
            .join("opendepot")
            .join("compatdata")
            .join(final_slug)
            .to_string_lossy()
            .into_owned();
    }
    executable
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(".compatdata")
        .to_string_lossy()
        .into_owned()
}

fn current_home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn slugify_id(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut last_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    out.trim_end_matches('-').to_string()
}

#[cfg(any(target_os = "macos", target_os = "linux", test))]
fn canonical_or_owned(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

#[cfg(any(target_os = "macos", target_os = "linux", test))]
fn make_unique_id(base: &str, seen_ids: &mut HashSet<String>) -> String {
    let normalized = if base.is_empty() { "runner" } else { base };
    if seen_ids.insert(normalized.to_string()) {
        return normalized.to_string();
    }
    let mut counter = 2usize;
    loop {
        let candidate = format!("{normalized}-{counter}");
        if seen_ids.insert(candidate.clone()) {
            return candidate;
        }
        counter += 1;
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", test))]
#[derive(Default)]
struct RunnerCollector {
    runners: Vec<CompatRunnerInfo>,
    seen_paths: HashSet<PathBuf>,
    seen_ids: HashSet<String>,
}

#[cfg(any(target_os = "macos", target_os = "linux", test))]
impl RunnerCollector {
    fn push(
        &mut self,
        base_id: &str,
        name: String,
        kind: &str,
        executable: &Path,
        platform: &str,
    ) {
        let key = canonical_or_owned(executable);
        if !self.seen_paths.insert(key) {
            return;
        }
        let id = make_unique_id(base_id, &mut self.seen_ids);
        self.runners.push(CompatRunnerInfo {
            id,
            name,
            kind: kind.to_string(),
            executable_path: executable.to_string_lossy().into_owned(),
            platform: platform.to_string(),
        });
    }
}

#[cfg(any(target_os = "macos", test))]
fn first_existing_file(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates.iter().find(|path| path.is_file()).cloned()
}

#[cfg(any(target_os = "macos", test))]
fn detect_macos_compat_runners(
    home: Option<&Path>,
    system_applications: &Path,
    homebrew_bins: &[&Path],
) -> Vec<CompatRunnerInfo> {
    let mut collector = RunnerCollector::default();

    let mut crossover_roots = vec![(
        system_applications.join("CrossOver.app"),
        "crossover",
        "CrossOver",
    )];
    if let Some(home_dir) = home {
        crossover_roots.push((
            home_dir.join("Applications").join("CrossOver.app"),
            "crossover-user",
            "CrossOver (User)",
        ));
    }
    for (app_path, base_id, label) in crossover_roots {
        let bin_dir = app_path
            .join("Contents")
            .join("SharedSupport")
            .join("CrossOver")
            .join("bin");
        if let Some(wine_bin) = first_existing_file(&[bin_dir.join("wine"), bin_dir.join("wine64")])
        {
            collector.push(base_id, label.to_string(), "crossover", &wine_bin, "macos");
        }
    }

    let whisky_wine = home.and_then(|home_dir| {
        let bin_dir = home_dir
            .join("Library")
            .join("Application Support")
            .join("com.isaacmarovitz.Whisky")
            .join("Libraries")
            .join("Wine")
            .join("bin");
        first_existing_file(&[bin_dir.join("wine64"), bin_dir.join("wine")])
    });
    if let Some(whisky_bin) = whisky_wine {
        collector.push("whisky", "Whisky".to_string(), "whisky", &whisky_bin, "macos");
    } else {
        let mut whisky_apps = vec![system_applications.join("Whisky.app")];
        if let Some(home_dir) = home {
            whisky_apps.push(home_dir.join("Applications").join("Whisky.app"));
        }
        for app in whisky_apps {
            if !app.exists() {
                continue;
            }
            if let Some(target) = first_existing_file(&[
                app.join("Contents").join("Resources").join("WhiskyCmd"),
                app.join("Contents").join("MacOS").join("Whisky"),
            ]) {
                collector.push("whisky", "Whisky".to_string(), "whisky", &target, "macos");
                break;
            }
        }
    }

    if let Some(home_dir) = home {
        let engine_roots = [
            (
                home_dir
                    .join("Library")
                    .join("Application Support")
                    .join("Kegworks")
                    .join("Engines"),
                "kegworks",
                "Kegworks",
            ),
            (
                home_dir
                    .join("Library")
                    .join("Application Support")
                    .join("Wineskin")
                    .join("Engines"),
                "wineskin",
                "Wineskin",
            ),
        ];
        for (engines_dir, kind, label_prefix) in engine_roots {
            if let Ok(entries) = fs::read_dir(&engines_dir) {
                let mut subdirs: Vec<(String, PathBuf)> = entries
                    .flatten()
                    .filter_map(|entry| {
                        let path = entry.path();
                        if !path.is_dir() {
                            return None;
                        }
                        let name = entry.file_name().to_string_lossy().into_owned();
                        Some((name, path))
                    })
                    .collect();
                subdirs.sort_by(|a, b| b.0.cmp(&a.0));
                for (engine_name, engine_dir) in subdirs {
                    let candidates = [
                        engine_dir.join("wswine.bundle").join("bin").join("wine64"),
                        engine_dir.join("wswine.bundle").join("bin").join("wine"),
                        engine_dir.join("bin").join("wine64"),
                        engine_dir.join("bin").join("wine"),
                    ];
                    if let Some(wine_bin) = first_existing_file(&candidates) {
                        let slug = slugify_id(&engine_name);
                        let base_id = if slug.is_empty() {
                            kind.to_string()
                        } else {
                            format!("{kind}-{slug}")
                        };
                        collector.push(
                            &base_id,
                            format!("{label_prefix} ({engine_name})"),
                            kind,
                            &wine_bin,
                            "macos",
                        );
                    }
                }
            }
        }
    }

    let mut winery_bundles = vec![
        (
            system_applications.join("Kegworks Winery.app"),
            "kegworks",
            "Kegworks Winery",
        ),
        (
            system_applications.join("Wineskin Winery.app"),
            "wineskin",
            "Wineskin Winery",
        ),
    ];
    if let Some(home_dir) = home {
        winery_bundles.push((
            home_dir.join("Applications").join("Kegworks Winery.app"),
            "kegworks",
            "Kegworks Winery",
        ));
        winery_bundles.push((
            home_dir.join("Applications").join("Wineskin Winery.app"),
            "wineskin",
            "Wineskin Winery",
        ));
    }
    for (bundle, kind, label) in winery_bundles {
        let bin_dir = bundle.join("Contents").join("SharedSupport").join("wine").join("bin");
        if let Some(wine_bin) = first_existing_file(&[bin_dir.join("wine64"), bin_dir.join("wine")])
        {
            collector.push(kind, label.to_string(), kind, &wine_bin, "macos");
        }
    }

    for bin_dir in homebrew_bins {
        if let Some(wine_bin) = first_existing_file(&[bin_dir.join("wine64"), bin_dir.join("wine")])
        {
            collector.push(
                "homebrew-wine",
                "Homebrew Wine".to_string(),
                "wine",
                &wine_bin,
                "macos",
            );
        }
    }

    collector.runners
}

#[cfg(any(target_os = "linux", test))]
fn detect_linux_compat_runners(home: Option<&Path>, system_bin_dir: &Path) -> Vec<CompatRunnerInfo> {
    let mut collector = RunnerCollector::default();

    if let Some(home_dir) = home {
        let compat_dirs = [
            home_dir
                .join(".steam")
                .join("root")
                .join("compatibilitytools.d"),
            home_dir
                .join(".local")
                .join("share")
                .join("Steam")
                .join("compatibilitytools.d"),
        ];
        for dir in compat_dirs {
            scan_linux_proton_dir(&dir, false, "ge-proton", &mut collector);
        }

        let steam_common_dirs = [
            home_dir
                .join(".steam")
                .join("steam")
                .join("steamapps")
                .join("common"),
            home_dir
                .join(".local")
                .join("share")
                .join("Steam")
                .join("steamapps")
                .join("common"),
        ];
        for dir in steam_common_dirs {
            scan_linux_proton_dir(&dir, true, "proton", &mut collector);
        }
    }

    for candidate in [system_bin_dir.join("wine64"), system_bin_dir.join("wine")] {
        if candidate.is_file() {
            collector.push("system-wine", "Wine".to_string(), "wine", &candidate, "linux");
            break;
        }
    }

    collector.runners
}

#[cfg(any(target_os = "linux", test))]
fn scan_linux_proton_dir(
    root: &Path,
    require_proton_prefix: bool,
    kind: &str,
    collector: &mut RunnerCollector,
) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let mut subdirs: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !path.is_dir() {
                return None;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if require_proton_prefix && !name.to_ascii_lowercase().starts_with("proton") {
                return None;
            }
            Some((name, path))
        })
        .collect();
    subdirs.sort_by(|a, b| b.0.cmp(&a.0));

    for (dir_name, dir_path) in subdirs {
        let proton_script = dir_path.join("proton");
        if proton_script.is_file() {
            let base_id = slugify_id(&dir_name);
            collector.push(&base_id, dir_name, kind, &proton_script, "linux");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn sample_runners() -> Vec<CompatRunnerInfo> {
        vec![
            CompatRunnerInfo {
                id: "ge-proton9-20".to_string(),
                name: "GE-Proton9-20".to_string(),
                kind: "ge-proton".to_string(),
                executable_path: "/home/tester/.steam/root/compatibilitytools.d/GE-Proton9-20/proton"
                    .to_string(),
                platform: "linux".to_string(),
            },
            CompatRunnerInfo {
                id: "proton-9-0".to_string(),
                name: "Proton 9.0".to_string(),
                kind: "proton".to_string(),
                executable_path:
                    "/home/tester/.local/share/Steam/steamapps/common/Proton 9.0/proton".to_string(),
                platform: "linux".to_string(),
            },
            CompatRunnerInfo {
                id: "crossover".to_string(),
                name: "CrossOver".to_string(),
                kind: "crossover".to_string(),
                executable_path:
                    "/Applications/CrossOver.app/Contents/SharedSupport/CrossOver/bin/wine"
                        .to_string(),
                platform: "macos".to_string(),
            },
            CompatRunnerInfo {
                id: "whisky".to_string(),
                name: "Whisky".to_string(),
                kind: "whisky".to_string(),
                executable_path: "/Users/tester/Library/Application Support/com.isaacmarovitz.Whisky/Libraries/Wine/bin/wine64"
                    .to_string(),
                platform: "macos".to_string(),
            },
            CompatRunnerInfo {
                id: "homebrew-wine".to_string(),
                name: "Homebrew Wine".to_string(),
                kind: "wine".to_string(),
                executable_path: "/opt/homebrew/bin/wine64".to_string(),
                platform: "macos".to_string(),
            },
        ]
    }

    #[test]
    fn resolve_compat_command_handles_native_none_and_empty() {
        let runners = sample_runners();
        let exe = Path::new("/games/Hades/Hades.exe");
        let args = vec!["--windowed".to_string(), "--fps=120".to_string()];

        for runner_id in [None, Some(""), Some("   "), Some("Native"), Some("native")] {
            let (prog, resolved_args, env) =
                resolve_compat_command_for_platform(exe, &args, runner_id, &runners, false);
            assert_eq!(prog, PathBuf::from("/games/Hades/Hades.exe"));
            assert_eq!(resolved_args, args);
            assert!(env.is_empty());
        }
    }

    #[test]
    fn resolve_compat_command_auto_wraps_exe_on_non_windows_and_skips_native_or_windows() {
        let mac_runners = vec![
            CompatRunnerInfo {
                id: "homebrew-wine".to_string(),
                name: "Homebrew Wine".to_string(),
                kind: "wine".to_string(),
                executable_path: "/opt/homebrew/bin/wine64".to_string(),
                platform: "macos".to_string(),
            },
            CompatRunnerInfo {
                id: "crossover".to_string(),
                name: "CrossOver".to_string(),
                kind: "crossover".to_string(),
                executable_path:
                    "/Applications/CrossOver.app/Contents/SharedSupport/CrossOver/bin/wine"
                        .to_string(),
                platform: "macos".to_string(),
            },
        ];
        let exe = Path::new("/games/HollowKnight/hollow_knight.EXE");
        let args = vec!["-fullscreen".to_string()];

        let (prog, resolved_args, env) =
            resolve_compat_command_for_platform(exe, &args, Some("auto"), &mac_runners, false);
        assert_eq!(
            prog,
            PathBuf::from("/Applications/CrossOver.app/Contents/SharedSupport/CrossOver/bin/wine")
        );
        assert_eq!(
            resolved_args,
            vec![
                "/games/HollowKnight/hollow_knight.EXE".to_string(),
                "-fullscreen".to_string()
            ]
        );
        assert!(env.is_empty());

        let (win_prog, win_args, win_env) =
            resolve_compat_command_for_platform(exe, &args, Some("auto"), &mac_runners, true);
        assert_eq!(win_prog, PathBuf::from(exe));
        assert_eq!(win_args, args);
        assert!(win_env.is_empty());

        let native_bin = Path::new("/games/HollowKnight/run.sh");
        let (sh_prog, sh_args, sh_env) =
            resolve_compat_command_for_platform(native_bin, &args, Some("auto"), &mac_runners, false);
        assert_eq!(sh_prog, PathBuf::from(native_bin));
        assert_eq!(sh_args, args);
        assert!(sh_env.is_empty());
    }

    #[test]
    fn resolve_compat_command_wraps_proton_and_ge_proton_with_steam_env() {
        let runners = sample_runners();
        let exe = Path::new("/games/EldenRing/eldenring.exe");
        let args = vec!["-eac-nop-loaded".to_string()];

        let (proton_prog, proton_args, proton_env) =
            resolve_compat_command_for_platform(exe, &args, Some("Proton 9.0"), &runners, false);
        assert_eq!(
            proton_prog,
            PathBuf::from("/home/tester/.local/share/Steam/steamapps/common/Proton 9.0/proton")
        );
        assert_eq!(
            proton_args,
            vec![
                "run".to_string(),
                "/games/EldenRing/eldenring.exe".to_string(),
                "-eac-nop-loaded".to_string()
            ]
        );
        if std::env::var_os("STEAM_COMPAT_CLIENT_INSTALL_PATH").is_none() {
            assert_eq!(
                proton_env
                    .iter()
                    .find(|(k, _)| k == "STEAM_COMPAT_CLIENT_INSTALL_PATH")
                    .map(|(_, v)| v.as_str()),
                Some("/home/tester/.local/share/Steam")
            );
        }
        if std::env::var_os("STEAM_COMPAT_DATA_PATH").is_none() {
            assert!(
                proton_env
                    .iter()
                    .find(|(k, _)| k == "STEAM_COMPAT_DATA_PATH")
                    .is_some_and(|(_, v)| v.ends_with("eldenring"))
            );
        }

        let (ge_prog, ge_args, ge_env) = resolve_compat_command_for_platform(
            exe,
            &args,
            Some("ge-proton9-20"),
            &runners,
            false,
        );
        assert_eq!(
            ge_prog,
            PathBuf::from("/home/tester/.steam/root/compatibilitytools.d/GE-Proton9-20/proton")
        );
        assert_eq!(
            ge_args,
            vec![
                "run".to_string(),
                "/games/EldenRing/eldenring.exe".to_string(),
                "-eac-nop-loaded".to_string()
            ]
        );
        if std::env::var_os("STEAM_COMPAT_CLIENT_INSTALL_PATH").is_none() {
            assert_eq!(
                ge_env
                    .iter()
                    .find(|(k, _)| k == "STEAM_COMPAT_CLIENT_INSTALL_PATH")
                    .map(|(_, v)| v.as_str()),
                Some("/home/tester/.steam/root")
            );
        }
    }

    #[test]
    fn resolve_compat_command_wraps_crossover_whisky_and_wine() {
        let runners = sample_runners();
        let exe = Path::new("/games/Cyberpunk/bin/Cyberpunk2077.exe");
        let args = vec!["--launcher-skip".to_string()];

        let (cx_prog, cx_args, cx_env) =
            resolve_compat_command_for_platform(exe, &args, Some("CrossOver"), &runners, false);
        assert_eq!(
            cx_prog,
            PathBuf::from("/Applications/CrossOver.app/Contents/SharedSupport/CrossOver/bin/wine")
        );
        assert_eq!(
            cx_args,
            vec![
                "/games/Cyberpunk/bin/Cyberpunk2077.exe".to_string(),
                "--launcher-skip".to_string()
            ]
        );
        assert!(cx_env.is_empty());

        let (whisky_prog, whisky_args, whisky_env) =
            resolve_compat_command_for_platform(exe, &args, Some("whisky"), &runners, false);
        assert_eq!(
            whisky_prog,
            PathBuf::from(
                "/Users/tester/Library/Application Support/com.isaacmarovitz.Whisky/Libraries/Wine/bin/wine64"
            )
        );
        assert_eq!(
            whisky_args,
            vec![
                "/games/Cyberpunk/bin/Cyberpunk2077.exe".to_string(),
                "--launcher-skip".to_string()
            ]
        );
        assert!(whisky_env.is_empty());

        let (wine_prog, wine_args, wine_env) = resolve_compat_command_for_platform(
            exe,
            &args,
            Some("Homebrew Wine"),
            &runners,
            false,
        );
        assert_eq!(wine_prog, PathBuf::from("/opt/homebrew/bin/wine64"));
        assert_eq!(
            wine_args,
            vec![
                "/games/Cyberpunk/bin/Cyberpunk2077.exe".to_string(),
                "--launcher-skip".to_string()
            ]
        );
        assert!(wine_env.is_empty());

        let (unknown_prog, unknown_args, unknown_env) = resolve_compat_command_for_platform(
            exe,
            &args,
            Some("NonExistentRunner"),
            &runners,
            false,
        );
        assert_eq!(unknown_prog, PathBuf::from(exe));
        assert_eq!(unknown_args, args);
        assert!(unknown_env.is_empty());
    }

    #[test]
    fn detect_macos_and_linux_runners_probes_expected_layouts() {
        let dir = tempdir().unwrap();
        let mac_home = dir.path().join("mac_home");
        let mac_apps = dir.path().join("Applications");
        let brew_arm = dir.path().join("homebrew_arm");
        let brew_intel = dir.path().join("homebrew_intel");

        let crossover_wine = mac_apps
            .join("CrossOver.app")
            .join("Contents")
            .join("SharedSupport")
            .join("CrossOver")
            .join("bin")
            .join("wine");
        fs::create_dir_all(crossover_wine.parent().unwrap()).unwrap();
        fs::write(&crossover_wine, b"cx").unwrap();

        let whisky_wine64 = mac_home
            .join("Library")
            .join("Application Support")
            .join("com.isaacmarovitz.Whisky")
            .join("Libraries")
            .join("Wine")
            .join("bin")
            .join("wine64");
        fs::create_dir_all(whisky_wine64.parent().unwrap()).unwrap();
        fs::write(&whisky_wine64, b"whisky").unwrap();

        let kegworks_wine = mac_home
            .join("Library")
            .join("Application Support")
            .join("Kegworks")
            .join("Engines")
            .join("WS12WineCX24")
            .join("wswine.bundle")
            .join("bin")
            .join("wine64");
        fs::create_dir_all(kegworks_wine.parent().unwrap()).unwrap();
        fs::write(&kegworks_wine, b"keg").unwrap();

        fs::create_dir_all(&brew_arm).unwrap();
        fs::write(brew_arm.join("wine64"), b"brew64").unwrap();
        fs::write(brew_arm.join("wine"), b"brew32").unwrap();
        fs::create_dir_all(&brew_intel).unwrap();

        let mac_found = detect_macos_compat_runners(
            Some(&mac_home),
            &mac_apps,
            &[brew_arm.as_path(), brew_intel.as_path()],
        );
        assert_eq!(mac_found.len(), 4);
        assert_eq!(mac_found[0].kind, "crossover");
        assert_eq!(mac_found[1].kind, "whisky");
        assert_eq!(mac_found[2].kind, "kegworks");
        assert_eq!(mac_found[3].kind, "wine");
        assert!(mac_found[3].executable_path.ends_with("wine64"));

        let linux_home = dir.path().join("linux_home");
        let sys_bin = dir.path().join("usr_bin");
        let ge_proton = linux_home
            .join(".steam")
            .join("root")
            .join("compatibilitytools.d")
            .join("GE-Proton9-22")
            .join("proton");
        fs::create_dir_all(ge_proton.parent().unwrap()).unwrap();
        fs::write(&ge_proton, b"#!/usr/bin/env python3\n").unwrap();

        let steam_proton = linux_home
            .join(".local")
            .join("share")
            .join("Steam")
            .join("steamapps")
            .join("common")
            .join("Proton 9.0")
            .join("proton");
        fs::create_dir_all(steam_proton.parent().unwrap()).unwrap();
        fs::write(&steam_proton, b"#!/usr/bin/env python3\n").unwrap();

        fs::create_dir_all(&sys_bin).unwrap();
        fs::write(sys_bin.join("wine64"), b"wine").unwrap();

        let linux_found = detect_linux_compat_runners(Some(&linux_home), &sys_bin);
        assert_eq!(linux_found.len(), 3);
        assert_eq!(linux_found[0].kind, "ge-proton");
        assert_eq!(linux_found[0].name, "GE-Proton9-22");
        assert_eq!(linux_found[1].kind, "proton");
        assert_eq!(linux_found[1].name, "Proton 9.0");
        assert_eq!(linux_found[2].kind, "wine");
        assert_eq!(linux_found[2].id, "system-wine");
    }
}
