#[cfg(target_os = "windows")]
const WINDOWS_RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(target_os = "windows")]
const WINDOWS_VALUE_NAME: &str = "Peerdeck";

pub fn is_autostart_enabled() -> bool {
    #[cfg(target_os = "windows")]
    {
        windows_is_enabled()
    }
    #[cfg(target_os = "macos")]
    {
        macos_plist_path().is_some_and(|p| p.is_file())
    }
    #[cfg(target_os = "linux")]
    {
        linux_desktop_path().is_some_and(|p| p.is_file())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        false
    }
}

pub fn set_autostart_enabled(enabled: bool, minimized_to_tray: bool) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        windows_set_enabled(enabled, minimized_to_tray)
    }
    #[cfg(target_os = "macos")]
    {
        macos_set_enabled(enabled, minimized_to_tray)
    }
    #[cfg(target_os = "linux")]
    {
        linux_set_enabled(enabled, minimized_to_tray)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = (enabled, minimized_to_tray);
        Err("OS autostart is not supported on this platform".to_string())
    }
}

#[cfg(target_os = "windows")]
fn windows_reg_exe() -> std::path::PathBuf {
    if let Some(root) = std::env::var_os("SystemRoot") {
        let candidate = std::path::PathBuf::from(root)
            .join("System32")
            .join("reg.exe");
        if candidate.is_file() {
            return candidate;
        }
    }
    std::path::PathBuf::from("reg.exe")
}

#[cfg(target_os = "windows")]
fn windows_is_enabled() -> bool {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    Command::new(windows_reg_exe())
        .args(["query", WINDOWS_RUN_KEY, "/v", WINDOWS_VALUE_NAME])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[cfg(target_os = "windows")]
fn windows_set_enabled(enabled: bool, minimized_to_tray: bool) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    if enabled {
        let exe = std::env::current_exe()
            .map_err(|e| format!("failed to locate current executable: {e}"))?;
        let exe_str = exe.to_string_lossy();
        let command_value = build_windows_run_command(&exe_str, minimized_to_tray)?;
        let output = Command::new(windows_reg_exe())
            .args([
                "add",
                WINDOWS_RUN_KEY,
                "/v",
                WINDOWS_VALUE_NAME,
                "/t",
                "REG_SZ",
                "/d",
                &command_value,
                "/f",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("failed to invoke reg.exe: {e}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(format!("failed to enable Windows autostart: {stderr}"));
        }
        Ok(())
    } else {
        if !windows_is_enabled() {
            return Ok(());
        }
        let output = Command::new(windows_reg_exe())
            .args(["delete", WINDOWS_RUN_KEY, "/v", WINDOWS_VALUE_NAME, "/f"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("failed to invoke reg.exe: {e}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(format!("failed to disable Windows autostart: {stderr}"));
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
fn macos_plist_path() -> Option<std::path::PathBuf> {
    let home = directories::BaseDirs::new()
        .map(|d| d.home_dir().to_path_buf())
        .or_else(|| std::env::var_os("HOME").map(std::path::PathBuf::from))?;
    Some(
        home.join("Library")
            .join("LaunchAgents")
            .join("io.peerdeck.app.plist"),
    )
}

#[cfg(target_os = "macos")]
fn macos_set_enabled(enabled: bool, minimized_to_tray: bool) -> Result<(), String> {
    use std::fs;
    use std::io::ErrorKind;

    let plist_path = macos_plist_path()
        .ok_or_else(|| "unable to resolve macOS LaunchAgents path".to_string())?;
    if enabled {
        if let Some(parent) = plist_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create LaunchAgents directory: {e}"))?;
        }
        let exe = std::env::current_exe()
            .map_err(|e| format!("failed to locate current executable: {e}"))?;
        let exe_str = exe.to_string_lossy();
        let content = build_macos_plist(&exe_str, minimized_to_tray)?;
        fs::write(&plist_path, content)
            .map_err(|e| format!("failed to write LaunchAgent plist: {e}"))?;
        Ok(())
    } else {
        match fs::remove_file(&plist_path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("failed to remove LaunchAgent plist: {e}")),
        }
    }
}

#[cfg(target_os = "linux")]
fn linux_desktop_path() -> Option<std::path::PathBuf> {
    let config_dir = directories::BaseDirs::new()
        .map(|d| d.config_dir().to_path_buf())
        .or_else(|| {
            std::env::var_os("XDG_CONFIG_HOME")
                .map(std::path::PathBuf::from)
                .or_else(|| {
                    std::env::var_os("HOME")
                        .map(|h| std::path::PathBuf::from(h).join(".config"))
                })
        })?;
    Some(config_dir.join("autostart").join("peerdeck.desktop"))
}

#[cfg(target_os = "linux")]
fn linux_set_enabled(enabled: bool, minimized_to_tray: bool) -> Result<(), String> {
    use std::fs;
    use std::io::ErrorKind;

    let desktop_path = linux_desktop_path()
        .ok_or_else(|| "unable to resolve Linux autostart path".to_string())?;
    if enabled {
        if let Some(parent) = desktop_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create autostart directory: {e}"))?;
        }
        let exe = std::env::current_exe()
            .map_err(|e| format!("failed to locate current executable: {e}"))?;
        let exe_str = exe.to_string_lossy();
        let content = build_linux_desktop_entry(&exe_str, minimized_to_tray)?;
        fs::write(&desktop_path, content)
            .map_err(|e| format!("failed to write autostart desktop entry: {e}"))?;
        Ok(())
    } else {
        match fs::remove_file(&desktop_path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("failed to remove autostart desktop entry: {e}")),
        }
    }
}

#[cfg(any(target_os = "windows", test))]
fn strip_windows_verbatim(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        if rest.len() >= 4 && rest[..4].eq_ignore_ascii_case(r"UNC\") {
            return format!(r"\\{}", &rest[4..]);
        }
        return rest.to_string();
    }
    raw.to_string()
}

#[cfg(any(target_os = "windows", test))]
fn build_windows_run_command(exe_path: &str, minimized_to_tray: bool) -> Result<String, String> {
    let cleaned = strip_windows_verbatim(exe_path);
    if cleaned.is_empty()
        || cleaned.ends_with('\\')
        || cleaned.contains('"')
        || cleaned.chars().any(char::is_control)
    {
        return Err("invalid executable path for Windows autostart".to_string());
    }
    if minimized_to_tray {
        Ok(format!("\"{cleaned}\" --minimized"))
    } else {
        Ok(format!("\"{cleaned}\""))
    }
}

#[cfg(any(target_os = "macos", test))]
fn build_macos_plist(exe_path: &str, minimized_to_tray: bool) -> Result<String, String> {
    if exe_path.is_empty() || exe_path.chars().any(char::is_control) {
        return Err("invalid executable path for macOS LaunchAgent".to_string());
    }
    let escaped_exe = escape_xml(exe_path);
    let extra_arg = if minimized_to_tray {
        "\n        <string>--minimized</string>"
    } else {
        ""
    };
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
<plist version=\"1.0\">\n\
<dict>\n\
    <key>Label</key>\n\
    <string>io.peerdeck.app</string>\n\
    <key>ProgramArguments</key>\n\
    <array>\n\
        <string>{escaped_exe}</string>{extra_arg}\n\
    </array>\n\
    <key>RunAtLoad</key>\n\
    <true/>\n\
    <key>KeepAlive</key>\n\
    <false/>\n\
</dict>\n\
</plist>\n"
    ))
}

#[cfg(any(target_os = "macos", test))]
fn escape_xml(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(any(target_os = "linux", test))]
fn escape_linux_desktop_exec_arg(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\\\\\"),
            '"' => out.push_str("\\\\\""),
            '`' => out.push_str("\\\\`"),
            '$' => out.push_str("\\\\$"),
            '%' => out.push_str("%%"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(any(target_os = "linux", test))]
fn build_linux_desktop_entry(exe_path: &str, minimized_to_tray: bool) -> Result<String, String> {
    if exe_path.is_empty() || exe_path.chars().any(char::is_control) {
        return Err("invalid executable path for Linux desktop entry".to_string());
    }
    let escaped = escape_linux_desktop_exec_arg(exe_path);
    let exec_line = if minimized_to_tray {
        format!("\"{escaped}\" --minimized")
    } else {
        format!("\"{escaped}\"")
    };
    Ok(format!(
        "[Desktop Entry]\n\
Type=Application\n\
Version=1.0\n\
Name=PeerDeck\n\
Comment=PeerDeck P2P Game Launcher\n\
Exec={exec_line}\n\
Terminal=false\n\
StartupNotify=false\n\
X-GNOME-Autostart-enabled=true\n"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_windows_run_command_with_optional_minimized_flag() {
        assert_eq!(
            build_windows_run_command(r"C:\Program Files\PeerDeck\peerdeck.exe", true).unwrap(),
            r#""C:\Program Files\PeerDeck\peerdeck.exe" --minimized"#
        );
        assert_eq!(
            build_windows_run_command(r"\\?\C:\PeerDeck\peerdeck.exe", false).unwrap(),
            r#""C:\PeerDeck\peerdeck.exe""#
        );
        assert!(build_windows_run_command(r#"C:\PeerDeck\a" & calc.exe"#, false).is_err());
        assert!(build_windows_run_command("C:\\PeerDeck\\a\ncalc.exe", false).is_err());
        assert!(build_windows_run_command(r"C:\PeerDeck\", false).is_err());
    }

    #[test]
    fn builds_macos_plist_with_escaped_path() {
        let plist =
            build_macos_plist("/Applications/Peer & <Deck>.app/Contents/MacOS/peerdeck", true)
                .unwrap();
        assert!(plist.contains("<string>io.peerdeck.app</string>"));
        assert!(plist.contains("Peer &amp; &lt;Deck&gt;.app"));
        assert!(plist.contains("<string>--minimized</string>"));
        assert!(plist.contains("<key>RunAtLoad</key>"));

        let plist_normal =
            build_macos_plist("/Applications/PeerDeck.app/Contents/MacOS/peerdeck", false).unwrap();
        assert!(!plist_normal.contains("--minimized"));
        assert!(build_macos_plist("/Applications/bad\0path", false).is_err());
    }

    #[test]
    fn builds_linux_desktop_entry_properly() {
        let entry = build_linux_desktop_entry("/opt/Peer Deck/peerdeck", true).unwrap();
        assert!(entry.contains("Exec=\"/opt/Peer Deck/peerdeck\" --minimized"));
        assert!(entry.contains("X-GNOME-Autostart-enabled=true"));

        let entry_normal = build_linux_desktop_entry("/usr/bin/peerdeck", false).unwrap();
        assert!(entry_normal.contains("Exec=\"/usr/bin/peerdeck\"\n"));

        let entry_special = build_linux_desktop_entry("/opt/$HOME/%u/peerdeck", false).unwrap();
        assert!(entry_special.contains("Exec=\"/opt/\\\\$HOME/%%u/peerdeck\"\n"));
        assert!(build_linux_desktop_entry("/opt/peerdeck\nExec=evil", false).is_err());
    }
}
