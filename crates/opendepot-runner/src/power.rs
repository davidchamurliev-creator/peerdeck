use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

const BATTERY_CACHE_TTL: Duration = Duration::from_secs(45);

type BatteryStatus = (bool, Option<u8>);

static BATTERY_STATUS_CACHE: Mutex<Option<(Instant, BatteryStatus)>> = Mutex::new(None);

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum PowerActionMode {
    #[default]
    None,
    Sleep,
    Shutdown,
}

impl PowerActionMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Sleep => "sleep",
            Self::Shutdown => "shutdown",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "none" | "" => Some(Self::None),
            "sleep" => Some(Self::Sleep),
            "shutdown" => Some(Self::Shutdown),
            _ => None,
        }
    }
}

fn default_start_hour() -> u8 {
    1
}

fn default_end_hour() -> u8 {
    7
}

fn default_after_queue_action() -> String {
    "none".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DownloadScheduleSettings {
    #[serde(default)]
    pub schedule_enabled: bool,
    #[serde(default = "default_start_hour")]
    pub start_hour: u8,
    #[serde(default = "default_end_hour")]
    pub end_hour: u8,
    #[serde(default)]
    pub off_peak_download_kbps: u64,
    #[serde(default)]
    pub pause_on_battery: bool,
    #[serde(default = "default_after_queue_action")]
    pub after_queue_action: String,
}

impl Default for DownloadScheduleSettings {
    fn default() -> Self {
        Self {
            schedule_enabled: false,
            start_hour: default_start_hour(),
            end_hour: default_end_hour(),
            off_peak_download_kbps: 0,
            pause_on_battery: false,
            after_queue_action: default_after_queue_action(),
        }
    }
}

pub fn is_hour_in_window(current_hour: u8, start_hour: u8, end_hour: u8) -> bool {
    if current_hour >= 24 || start_hour >= 24 || end_hour >= 24 {
        return false;
    }
    if start_hour == end_hour {
        return true;
    }
    if start_hour < end_hour {
        current_hour >= start_hour && current_hour < end_hour
    } else {
        current_hour >= start_hour || current_hour < end_hour
    }
}

pub fn parse_macos_pmset_batt(output: &str) -> (bool, Option<u8>) {
    let lower = output.to_ascii_lowercase();
    let on_battery = lower.contains("battery power")
        || (!lower.contains("ac power") && lower.contains("discharging"));

    let mut battery_percent: Option<u8> = None;
    for token in output.split_whitespace() {
        let cleaned = token.trim_matches(|c: char| !c.is_ascii_digit() && c != '%');
        if let Some(num_part) = cleaned.strip_suffix('%')
            && !num_part.is_empty()
            && num_part.bytes().all(|b| b.is_ascii_digit())
            && let Ok(val) = num_part.parse::<u8>()
        {
            battery_percent = Some(val.min(100));
            break;
        }
    }

    (on_battery, battery_percent)
}

pub fn detect_battery_status() -> (bool, Option<u8>) {
    if let Ok(guard) = BATTERY_STATUS_CACHE.lock()
        && let Some((captured_at, cached)) = *guard
        && captured_at.elapsed() < BATTERY_CACHE_TTL
    {
        return cached;
    }

    let measured = detect_battery_status_uncached();

    if let Ok(mut guard) = BATTERY_STATUS_CACHE.lock() {
        *guard = Some((Instant::now(), measured));
    }
    measured
}

#[cfg(target_os = "macos")]
fn detect_battery_status_uncached() -> (bool, Option<u8>) {
    let Ok(output) = std::process::Command::new("pmset")
        .args(["-g", "batt"])
        .output()
    else {
        return (false, None);
    };
    if !output.status.success() {
        return (false, None);
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_macos_pmset_batt(&stdout)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn detect_battery_status_uncached() -> (bool, Option<u8>) {
    let Ok(entries) = std::fs::read_dir("/sys/class/power_supply") else {
        return (false, None);
    };

    let mut found_battery = false;
    let mut any_discharging = false;
    let mut best_capacity: Option<u8> = None;

    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let supply_type = std::fs::read_to_string(path.join("type"))
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let is_battery = supply_type == "battery" || name.starts_with("BAT");
        if !is_battery {
            continue;
        }
        found_battery = true;
        if let Ok(status) = std::fs::read_to_string(path.join("status"))
            && status.trim().eq_ignore_ascii_case("discharging")
        {
            any_discharging = true;
        }
        if let Ok(cap_raw) = std::fs::read_to_string(path.join("capacity"))
            && let Ok(cap) = cap_raw.trim().parse::<u8>()
        {
            let clamped = cap.min(100);
            best_capacity = Some(best_capacity.map_or(clamped, |prev| prev.max(clamped)));
        }
    }

    if !found_battery {
        return (false, None);
    }
    (any_discharging, best_capacity)
}

#[cfg(target_os = "windows")]
fn detect_battery_status_uncached() -> (bool, Option<u8>) {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let output = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-WindowStyle",
            "Hidden",
            "-Command",
            "$b = Get-CimInstance -ClassName Win32_Battery -ErrorAction SilentlyContinue | Select-Object -First 1; if ($b) { Write-Output \"$($b.BatteryStatus)|$($b.EstimatedChargeRemaining)\" }",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    let Ok(out) = output else {
        return (false, None);
    };
    if !out.status.success() {
        return (false, None);
    }
    let text = String::from_utf8_lossy(&out.stdout);
    parse_windows_battery_line(text.trim())
}

#[cfg(not(any(target_os = "macos", target_os = "windows", unix)))]
fn detect_battery_status_uncached() -> (bool, Option<u8>) {
    (false, None)
}

#[cfg(any(target_os = "windows", test))]
fn parse_windows_battery_line(line: &str) -> (bool, Option<u8>) {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return (false, None);
    }
    let Some((status_raw, pct_raw)) = trimmed.split_once('|') else {
        return (false, None);
    };
    let on_battery = status_raw.trim().parse::<u32>().ok() == Some(1);
    let pct = pct_raw.trim().parse::<u8>().ok().map(|v| v.min(100));
    (on_battery, pct)
}

pub fn trigger_system_power_action(action: &str) -> Result<(), String> {
    let mode = PowerActionMode::parse(action)
        .ok_or_else(|| format!("invalid power action: {action}"))?;

    match mode {
        PowerActionMode::None => Ok(()),
        PowerActionMode::Sleep => trigger_platform_sleep(),
        PowerActionMode::Shutdown => trigger_platform_shutdown(),
    }
}

#[cfg(target_os = "macos")]
fn trigger_platform_sleep() -> Result<(), String> {
    let status = std::process::Command::new("pmset")
        .arg("sleepnow")
        .status()
        .map_err(|e| format!("failed to execute pmset sleepnow: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("pmset sleepnow exited with status {status}"))
    }
}

#[cfg(target_os = "macos")]
fn trigger_platform_shutdown() -> Result<(), String> {
    let status = std::process::Command::new("osascript")
        .args(["-e", "tell app \"System Events\" to shut down"])
        .status()
        .map_err(|e| format!("failed to execute macOS shutdown command: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("macOS shutdown command exited with status {status}"))
    }
}

#[cfg(target_os = "windows")]
fn trigger_platform_sleep() -> Result<(), String> {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let status = std::process::Command::new("rundll32.exe")
        .args(["powrprof.dll,SetSuspendState", "0,1,0"])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|e| format!("failed to execute Windows sleep command: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("Windows sleep command exited with status {status}"))
    }
}

#[cfg(target_os = "windows")]
fn trigger_platform_shutdown() -> Result<(), String> {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let status = std::process::Command::new("shutdown")
        .args(["/s", "/t", "5"])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|e| format!("failed to execute Windows shutdown command: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("Windows shutdown command exited with status {status}"))
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn trigger_platform_sleep() -> Result<(), String> {
    let status = std::process::Command::new("systemctl")
        .arg("suspend")
        .status()
        .map_err(|e| format!("failed to execute systemctl suspend: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("systemctl suspend exited with status {status}"))
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn trigger_platform_shutdown() -> Result<(), String> {
    let status = std::process::Command::new("systemctl")
        .arg("poweroff")
        .status()
        .map_err(|e| format!("failed to execute systemctl poweroff: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("systemctl poweroff exited with status {status}"))
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", unix)))]
fn trigger_platform_sleep() -> Result<(), String> {
    Err("sleep action is not supported on this operating system".to_string())
}

#[cfg(not(any(target_os = "macos", target_os = "windows", unix)))]
fn trigger_platform_shutdown() -> Result<(), String> {
    Err("shutdown action is not supported on this operating system".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedule_window_handles_normal_overnight_and_all_day_ranges() {
        assert!(!is_hour_in_window(0, 1, 6));
        assert!(is_hour_in_window(1, 1, 6));
        assert!(is_hour_in_window(5, 1, 6));
        assert!(!is_hour_in_window(6, 1, 6));
        assert!(!is_hour_in_window(23, 1, 6));

        assert!(is_hour_in_window(23, 23, 7));
        assert!(is_hour_in_window(0, 23, 7));
        assert!(is_hour_in_window(6, 23, 7));
        assert!(!is_hour_in_window(7, 23, 7));
        assert!(!is_hour_in_window(15, 23, 7));
        assert!(!is_hour_in_window(22, 23, 7));

        for hour in 0..24 {
            assert!(is_hour_in_window(hour, 0, 0));
            assert!(is_hour_in_window(hour, 12, 12));
        }

        assert!(!is_hour_in_window(24, 0, 0));
        assert!(!is_hour_in_window(10, 25, 6));
    }

    #[test]
    fn parses_macos_pmset_charging_discharging_and_ac_only_outputs() {
        let charging = "Now drawing from 'AC Power'\n -InternalBattery-0 (id=999)\t82%; charging; 0:42 remaining present: true\n";
        assert_eq!(parse_macos_pmset_batt(charging), (false, Some(82)));

        let discharging = "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=999)\t64%; discharging; 3:10 remaining present: true\n";
        assert_eq!(parse_macos_pmset_batt(discharging), (true, Some(64)));

        let ac_desktop = "Now drawing from 'AC Power'\n";
        assert_eq!(parse_macos_pmset_batt(ac_desktop), (false, None));

        let charged = "Now drawing from 'AC Power'\n -InternalBattery-0 (id=999)\t100%; charged; 0:00 remaining present: true\n";
        assert_eq!(parse_macos_pmset_batt(charged), (false, Some(100)));

        assert_eq!(parse_windows_battery_line("1|58"), (true, Some(58)));
        assert_eq!(parse_windows_battery_line("2|95"), (false, Some(95)));
        assert_eq!(parse_windows_battery_line(""), (false, None));
    }

    #[test]
    fn rejects_invalid_power_actions_and_accepts_none() {
        assert!(trigger_system_power_action("none").is_ok());
        assert!(trigger_system_power_action("NONE").is_ok());
        assert!(trigger_system_power_action("reboot").is_err());
        assert!(trigger_system_power_action("hibernate; rm -rf /").is_err());
        assert_eq!(PowerActionMode::parse("sleep"), Some(PowerActionMode::Sleep));
        assert_eq!(
            PowerActionMode::parse("SHUTDOWN"),
            Some(PowerActionMode::Shutdown)
        );
        assert_eq!(PowerActionMode::parse("bogus"), None);
    }

    #[test]
    fn download_schedule_settings_serde_defaults_remain_backwards_compatible() {
        let parsed: DownloadScheduleSettings = serde_json::from_str("{}").unwrap();
        assert!(!parsed.schedule_enabled);
        assert_eq!(parsed.start_hour, 1);
        assert_eq!(parsed.end_hour, 7);
        assert_eq!(parsed.off_peak_download_kbps, 0);
        assert!(!parsed.pause_on_battery);
        assert_eq!(parsed.after_queue_action, "none");
    }
}
