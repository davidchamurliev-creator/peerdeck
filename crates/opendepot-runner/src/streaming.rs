use std::path::PathBuf;
use std::process::{Command, Stdio};

const MAX_MOONLIGHT_HOST_LEN: usize = 253;
const MAX_MOONLIGHT_APP_NAME_CHARS: usize = 200;
#[cfg(target_os = "linux")]
const FLATPAK_MOONLIGHT_APP_ID: &str = "com.moonlight_stream.Moonlight";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoonlightBinary {
    pub path: PathBuf,
    pub is_flatpak: bool,
}

fn find_binary_in_path(binary_name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(binary_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(target_os = "macos")]
pub fn detect_moonlight_client() -> Option<MoonlightBinary> {
    let system_app = PathBuf::from("/Applications/Moonlight.app/Contents/MacOS/Moonlight");
    if system_app.is_file() {
        return Some(MoonlightBinary {
            path: system_app,
            is_flatpak: false,
        });
    }

    if let Some(home) = std::env::var_os("HOME") {
        let user_app =
            PathBuf::from(home).join("Applications/Moonlight.app/Contents/MacOS/Moonlight");
        if user_app.is_file() {
            return Some(MoonlightBinary {
                path: user_app,
                is_flatpak: false,
            });
        }
    }

    find_binary_in_path("moonlight").map(|path| MoonlightBinary {
        path,
        is_flatpak: false,
    })
}

#[cfg(target_os = "windows")]
pub fn detect_moonlight_client() -> Option<MoonlightBinary> {
    let mut candidates = vec![
        PathBuf::from(r"C:\Program Files\Moonlight Game Streaming\Moonlight.exe"),
        PathBuf::from(r"C:\Program Files (x86)\Moonlight Game Streaming\Moonlight.exe"),
    ];
    if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
        candidates.push(
            PathBuf::from(local_app_data)
                .join("Programs")
                .join("Moonlight")
                .join("Moonlight.exe"),
        );
    }

    for candidate in candidates {
        if candidate.is_file() {
            return Some(MoonlightBinary {
                path: candidate,
                is_flatpak: false,
            });
        }
    }

    find_binary_in_path("moonlight.exe").map(|path| MoonlightBinary {
        path,
        is_flatpak: false,
    })
}

#[cfg(target_os = "linux")]
pub fn detect_moonlight_client() -> Option<MoonlightBinary> {
    for name in ["moonlight-qt", "moonlight"] {
        if let Some(path) = find_binary_in_path(name) {
            return Some(MoonlightBinary {
                path,
                is_flatpak: false,
            });
        }
    }

    let usr_bin = PathBuf::from("/usr/bin/moonlight-qt");
    if usr_bin.is_file() {
        return Some(MoonlightBinary {
            path: usr_bin,
            is_flatpak: false,
        });
    }

    let flatpak_path = find_binary_in_path("flatpak").or_else(|| {
        let fallback = PathBuf::from("/usr/bin/flatpak");
        fallback.is_file().then_some(fallback)
    });
    if let Some(flatpak) = flatpak_path {
        let installed = Command::new(&flatpak)
            .arg("info")
            .arg(FLATPAK_MOONLIGHT_APP_ID)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false);
        if installed {
            return Some(MoonlightBinary {
                path: flatpak,
                is_flatpak: true,
            });
        }
    }

    None
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
pub fn detect_moonlight_client() -> Option<MoonlightBinary> {
    find_binary_in_path("moonlight").map(|path| MoonlightBinary {
        path,
        is_flatpak: false,
    })
}

pub fn validate_moonlight_host(host: &str) -> Result<String, String> {
    if host.is_empty() {
        return Err("Moonlight host cannot be empty".to_string());
    }
    if host.len() > MAX_MOONLIGHT_HOST_LEN {
        return Err(format!(
            "Moonlight host exceeds maximum length of {MAX_MOONLIGHT_HOST_LEN} characters"
        ));
    }
    if host.starts_with('-') {
        return Err("Moonlight host cannot start with '-'".to_string());
    }
    for ch in host.chars() {
        if ch.is_control() || ch.is_whitespace() {
            return Err("Moonlight host cannot contain whitespace or control characters".to_string());
        }
        let allowed =
            ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | ':' | '-' | '[' | ']');
        if !allowed {
            return Err(format!(
                "Moonlight host contains unsupported character '{ch}'"
            ));
        }
    }
    Ok(host.to_string())
}

pub fn validate_moonlight_app_name(name: &str) -> Result<String, String> {
    if name.chars().any(char::is_control) {
        return Err("Moonlight app name cannot contain control characters".to_string());
    }
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("Moonlight app name cannot be empty".to_string());
    }
    if trimmed.chars().count() > MAX_MOONLIGHT_APP_NAME_CHARS {
        return Err(format!(
            "Moonlight app name exceeds maximum length of {MAX_MOONLIGHT_APP_NAME_CHARS} characters"
        ));
    }
    if trimmed.starts_with('-') {
        return Err("Moonlight app name cannot start with '-'".to_string());
    }
    Ok(trimmed.to_string())
}

pub fn build_moonlight_stream_args(host: &str, app_name: &str) -> Result<Vec<String>, String> {
    let validated_host = validate_moonlight_host(host)?;
    let validated_app_name = validate_moonlight_app_name(app_name)?;
    Ok(vec![
        "stream".to_string(),
        validated_host,
        validated_app_name,
    ])
}

pub fn spawn_moonlight_stream(
    binary: &MoonlightBinary,
    host: &str,
    app_name: &str,
) -> Result<(), String> {
    let stream_args = build_moonlight_stream_args(host, app_name)?;
    let mut cmd = Command::new(&binary.path);
    if binary.is_flatpak {
        cmd.arg("run").arg("com.moonlight_stream.Moonlight");
    }
    cmd.args(&stream_args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd.spawn()
        .map(|_| ())
        .map_err(|err| format!("failed to launch Moonlight client: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_moonlight_host_accepts_ipv4_ipv6_and_hostnames() {
        assert_eq!(
            validate_moonlight_host("192.168.1.42").unwrap(),
            "192.168.1.42"
        );
        assert_eq!(
            validate_moonlight_host("192.168.1.42:47989").unwrap(),
            "192.168.1.42:47989"
        );
        assert_eq!(validate_moonlight_host("::1").unwrap(), "::1");
        assert_eq!(
            validate_moonlight_host("[2001:db8::1]").unwrap(),
            "[2001:db8::1]"
        );
        assert_eq!(
            validate_moonlight_host("[fe80::1]:47989").unwrap(),
            "[fe80::1]:47989"
        );
        assert_eq!(
            validate_moonlight_host("gaming-pc.local").unwrap(),
            "gaming-pc.local"
        );
        assert_eq!(
            validate_moonlight_host("living_room-host01.lan").unwrap(),
            "living_room-host01.lan"
        );
        let max_host = "a".repeat(253);
        assert_eq!(validate_moonlight_host(&max_host).unwrap(), max_host);
    }

    #[test]
    fn validate_moonlight_host_rejects_injection_whitespace_control_and_oversized() {
        assert!(validate_moonlight_host("").is_err());
        assert!(validate_moonlight_host("-host").is_err());
        assert!(validate_moonlight_host("--fullscreen").is_err());
        assert!(validate_moonlight_host("192.168.1.1; rm -rf /").is_err());
        assert!(validate_moonlight_host("192.168.1.1|whoami").is_err());
        assert!(validate_moonlight_host("host$(id)").is_err());
        assert!(validate_moonlight_host("host`id`").is_err());
        assert!(validate_moonlight_host("host&calc").is_err());
        assert!(validate_moonlight_host("192.168.1.1 192.168.1.2").is_err());
        assert!(validate_moonlight_host(" 192.168.1.1").is_err());
        assert!(validate_moonlight_host("192.168.1.1\n").is_err());
        assert!(validate_moonlight_host("192.168.1.1\r").is_err());
        assert!(validate_moonlight_host("192.168.1.1\0").is_err());
        assert!(validate_moonlight_host("host/path").is_err());
        let too_long = "a".repeat(254);
        assert!(validate_moonlight_host(&too_long).is_err());
    }

    #[test]
    fn validate_moonlight_app_name_accepts_titles_and_rejects_invalid() {
        assert_eq!(validate_moonlight_app_name("Desktop").unwrap(), "Desktop");
        assert_eq!(
            validate_moonlight_app_name("  Hollow Knight: Silksong  ").unwrap(),
            "Hollow Knight: Silksong"
        );
        let max_name = "G".repeat(200);
        assert_eq!(validate_moonlight_app_name(&max_name).unwrap(), max_name);

        assert!(validate_moonlight_app_name("").is_err());
        assert!(validate_moonlight_app_name("   ").is_err());
        assert!(validate_moonlight_app_name("-flag").is_err());
        assert!(validate_moonlight_app_name(" --quit").is_err());
        assert!(validate_moonlight_app_name("Game\nName").is_err());
        assert!(validate_moonlight_app_name("Game\0Name").is_err());
        assert!(validate_moonlight_app_name("Game\tName").is_err());
        let too_long = "G".repeat(201);
        assert!(validate_moonlight_app_name(&too_long).is_err());
    }

    #[test]
    fn build_moonlight_stream_args_constructs_and_validates() {
        let args = build_moonlight_stream_args("192.168.1.10", "Steam Big Picture").unwrap();
        assert_eq!(
            args,
            vec![
                "stream".to_string(),
                "192.168.1.10".to_string(),
                "Steam Big Picture".to_string()
            ]
        );

        assert!(build_moonlight_stream_args("-badhost", "Desktop").is_err());
        assert!(build_moonlight_stream_args("192.168.1.10; rm", "Desktop").is_err());
        assert!(build_moonlight_stream_args("192.168.1.10", "-badapp").is_err());
        assert!(build_moonlight_stream_args("192.168.1.10", "Bad\nApp").is_err());
    }
}
