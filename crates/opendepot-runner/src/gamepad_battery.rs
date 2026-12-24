use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

const CONTROLLER_BATTERY_CACHE_TTL: Duration = Duration::from_secs(20);

static CONTROLLER_BATTERY_CACHE: Mutex<Option<(Instant, Vec<ControllerBatteryInfo>)>> =
    Mutex::new(None);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ControllerBatteryInfo {
    pub id: String,
    pub name: String,
    pub controller_type: String,
    pub battery_percent: Option<u8>,
    pub is_charging: bool,
    pub is_wired: bool,
}

pub fn classify_controller_type(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    if lower.contains("dualsense") {
        "dualsense"
    } else if lower.contains("dualshock") {
        "dualshock4"
    } else if lower.contains("xbox") || lower.contains("xinput") {
        "xbox"
    } else if lower.contains("wireless controller") {
        "dualshock4"
    } else {
        "generic"
    }
}

fn is_controller_product_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let excluded = ["keyboard", "mouse", "trackpad", "headset", "headphones", "earbuds"];
    if excluded.iter().any(|word| lower.contains(word)) {
        return false;
    }
    let included = [
        "dualsense",
        "dualshock",
        "xbox",
        "controller",
        "gamepad",
        "xinput",
        "joy-con",
    ];
    included.iter().any(|word| lower.contains(word))
}

fn parse_ioreg_quoted_string(value: &str) -> Option<String> {
    let trimmed = value.trim();
    let inner = trimmed.strip_prefix('"')?.strip_suffix('"')?;
    Some(inner.trim().to_string())
}

fn parse_ioreg_u8(value: &str) -> Option<u8> {
    value.trim().parse::<u16>().ok().map(|v| v.min(100) as u8)
}

fn parse_ioreg_bool(value: &str) -> bool {
    let lower = value.trim().trim_matches('"').to_ascii_lowercase();
    matches!(lower.as_str(), "yes" | "true" | "1" | "charging")
}

#[derive(Default)]
struct IoregDeviceBlock {
    product: Option<String>,
    battery_percent: Option<u8>,
    transport: Option<String>,
    serial_or_addr: Option<String>,
    is_charging: bool,
}

impl IoregDeviceBlock {
    fn into_controller_info(self, index: usize) -> Option<ControllerBatteryInfo> {
        let name = self.product.filter(|p| !p.is_empty())?;
        if !is_controller_product_name(&name) {
            return None;
        }
        let controller_type = classify_controller_type(&name).to_string();
        let is_wired = self
            .transport
            .as_deref()
            .is_some_and(|t| t.to_ascii_lowercase().contains("usb"));
        let id = self
            .serial_or_addr
            .filter(|s| !s.is_empty())
            .map(|s| format!("macos-{controller_type}-{s}"))
            .unwrap_or_else(|| format!("macos-{controller_type}-{index}"));
        Some(ControllerBatteryInfo {
            id,
            name,
            controller_type,
            battery_percent: self.battery_percent,
            is_charging: self.is_charging,
            is_wired,
        })
    }
}

pub fn parse_macos_ioreg_controllers(output: &str) -> Vec<ControllerBatteryInfo> {
    let mut controllers = Vec::new();
    let mut current: Option<IoregDeviceBlock> = None;

    for raw_line in output.lines() {
        let trimmed = raw_line.trim();
        let stripped = trimmed.trim_start_matches(['|', ' ', '\t']);

        if stripped.starts_with("+-o ") {
            if let Some(block) = current.take()
                && let Some(info) = block.into_controller_info(controllers.len())
            {
                controllers.push(info);
            }
            current = Some(IoregDeviceBlock::default());
            continue;
        }

        if stripped == "{" {
            if current.is_none() {
                current = Some(IoregDeviceBlock::default());
            }
            continue;
        }

        if stripped == "}" {
            if let Some(block) = current.take()
                && let Some(info) = block.into_controller_info(controllers.len())
            {
                controllers.push(info);
            }
            continue;
        }

        let Some(block) = current.as_mut() else {
            continue;
        };

        let Some((raw_key, raw_val)) = stripped.split_once('=') else {
            continue;
        };
        let Some(key) = parse_ioreg_quoted_string(raw_key) else {
            continue;
        };

        match key.as_str() {
            "Product" => {
                if let Some(val) = parse_ioreg_quoted_string(raw_val) {
                    block.product = Some(val);
                }
            }
            "BatteryPercent" => {
                if let Some(pct) = parse_ioreg_u8(raw_val) {
                    block.battery_percent = Some(pct);
                }
            }
            "Transport" => {
                if let Some(val) = parse_ioreg_quoted_string(raw_val) {
                    block.transport = Some(val);
                }
            }
            "SerialNumber" | "DeviceAddress" => {
                if block.serial_or_addr.is_none()
                    && let Some(val) = parse_ioreg_quoted_string(raw_val)
                    && !val.is_empty()
                {
                    block.serial_or_addr = Some(val);
                }
            }
            "BatteryCharging" | "IsCharging" | "Charging" | "BatteryStatus"
                if parse_ioreg_bool(raw_val) =>
            {
                block.is_charging = true;
            }
            "BatteryStatusFlags"
                if raw_val
                    .trim()
                    .parse::<u32>()
                    .ok()
                    .is_some_and(|flags| (flags & 1) != 0) =>
            {
                block.is_charging = true;
            }
            _ => {}
        }
    }

    if let Some(block) = current
        && let Some(info) = block.into_controller_info(controllers.len())
    {
        controllers.push(info);
    }

    controllers
}

fn classify_linux_sysfs_entry(dir_name: &str) -> Option<(&'static str, &'static str)> {
    let lower = dir_name.trim().to_ascii_lowercase();
    if lower.starts_with("ps-controller-battery-") {
        Some(("dualsense", "DualSense Wireless Controller"))
    } else if lower.starts_with("sony_controller_battery_") {
        Some(("dualshock4", "DualShock 4 Wireless Controller"))
    } else if lower.starts_with("xbox") {
        Some(("xbox", "Xbox Wireless Controller"))
    } else if lower.starts_with("hid-") {
        let kind = classify_controller_type(&lower);
        let label = match kind {
            "dualsense" => "DualSense Wireless Controller",
            "dualshock4" => "DualShock 4 Wireless Controller",
            "xbox" => "Xbox Wireless Controller",
            _ => "Wireless Gamepad",
        };
        Some((kind, label))
    } else {
        None
    }
}

pub fn parse_linux_sysfs_power_entries(entries: &[(&str, &str, &str)]) -> Vec<ControllerBatteryInfo> {
    let mut controllers = Vec::new();
    for &(dir_name, capacity_raw, status_raw) in entries {
        let Some((controller_type, display_name)) = classify_linux_sysfs_entry(dir_name) else {
            continue;
        };
        let battery_percent = capacity_raw
            .trim()
            .parse::<u16>()
            .ok()
            .map(|v| v.min(100) as u8);
        let status_lower = status_raw.trim().to_ascii_lowercase();
        let is_charging = status_lower == "charging";
        let is_wired = dir_name.to_ascii_lowercase().contains("usb");
        controllers.push(ControllerBatteryInfo {
            id: format!("linux:{dir_name}"),
            name: display_name.to_string(),
            controller_type: controller_type.to_string(),
            battery_percent,
            is_charging,
            is_wired,
        });
    }
    controllers
}

#[cfg(any(target_os = "windows", test))]
const XINPUT_BATTERY_TYPE_DISCONNECTED: u8 = 0x00;
#[cfg(any(target_os = "windows", test))]
const XINPUT_BATTERY_TYPE_WIRED: u8 = 0x01;
#[cfg(any(target_os = "windows", test))]
const XINPUT_BATTERY_LEVEL_EMPTY: u8 = 0x00;
#[cfg(any(target_os = "windows", test))]
const XINPUT_BATTERY_LEVEL_LOW: u8 = 0x01;
#[cfg(any(target_os = "windows", test))]
const XINPUT_BATTERY_LEVEL_MEDIUM: u8 = 0x02;
#[cfg(any(target_os = "windows", test))]
const XINPUT_BATTERY_LEVEL_FULL: u8 = 0x03;

#[cfg(any(target_os = "windows", test))]
fn map_xinput_battery_info(
    slot: u32,
    battery_type: u8,
    battery_level: u8,
) -> Option<ControllerBatteryInfo> {
    if battery_type == XINPUT_BATTERY_TYPE_DISCONNECTED {
        return None;
    }
    let is_wired = battery_type == XINPUT_BATTERY_TYPE_WIRED;
    let battery_percent = if is_wired {
        None
    } else {
        match battery_level {
            XINPUT_BATTERY_LEVEL_EMPTY => Some(10),
            XINPUT_BATTERY_LEVEL_LOW => Some(35),
            XINPUT_BATTERY_LEVEL_MEDIUM => Some(70),
            XINPUT_BATTERY_LEVEL_FULL => Some(100),
            _ => None,
        }
    };
    Some(ControllerBatteryInfo {
        id: format!("xinput-{slot}"),
        name: format!("Xbox Controller {}", slot + 1),
        controller_type: "xbox".to_string(),
        battery_percent,
        is_charging: false,
        is_wired,
    })
}

pub fn detect_controller_batteries() -> Vec<ControllerBatteryInfo> {
    if let Ok(guard) = CONTROLLER_BATTERY_CACHE.lock()
        && let Some((captured_at, ref cached)) = *guard
        && captured_at.elapsed() < CONTROLLER_BATTERY_CACHE_TTL
    {
        return cached.clone();
    }

    let measured = detect_controller_batteries_uncached();

    if let Ok(mut guard) = CONTROLLER_BATTERY_CACHE.lock() {
        *guard = Some((Instant::now(), measured.clone()));
    }
    measured
}

#[cfg(target_os = "macos")]
fn detect_controller_batteries_uncached() -> Vec<ControllerBatteryInfo> {
    let Ok(output) = std::process::Command::new("ioreg")
        .args(["-r", "-c", "AppleDeviceManagementHIDEventService"])
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_macos_ioreg_controllers(&stdout)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn detect_controller_batteries_uncached() -> Vec<ControllerBatteryInfo> {
    let Ok(read_dir) = std::fs::read_dir("/sys/class/power_supply") else {
        return Vec::new();
    };
    let mut owned_entries: Vec<(String, String, String)> = Vec::new();
    for entry in read_dir.flatten() {
        let dir_name = entry.file_name().to_string_lossy().to_string();
        if classify_linux_sysfs_entry(&dir_name).is_none() {
            continue;
        }
        let path = entry.path();
        let capacity = std::fs::read_to_string(path.join("capacity")).unwrap_or_default();
        let status = std::fs::read_to_string(path.join("status")).unwrap_or_default();
        owned_entries.push((dir_name, capacity, status));
    }
    let borrowed: Vec<(&str, &str, &str)> = owned_entries
        .iter()
        .map(|(n, c, s)| (n.as_str(), c.as_str(), s.as_str()))
        .collect();
    parse_linux_sysfs_power_entries(&borrowed)
}

#[cfg(target_os = "windows")]
fn detect_controller_batteries_uncached() -> Vec<ControllerBatteryInfo> {
    use std::ffi::{CStr, c_char, c_void};
    use std::mem::transmute;

    const BATTERY_DEVTYPE_GAMEPAD: u8 = 0x00;
    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

    #[repr(C)]
    #[derive(Default)]
    struct XInputBatteryInformation {
        battery_type: u8,
        battery_level: u8,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryExA(
            lp_lib_file_name: *const c_char,
            h_file: *mut c_void,
            dw_flags: u32,
        ) -> *mut c_void;
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const c_char) -> *const c_void;
        fn FreeLibrary(h_lib_module: *mut c_void) -> i32;
    }

    type XInputGetBatteryInfoFn =
        unsafe extern "system" fn(u32, u8, *mut XInputBatteryInformation) -> u32;

    let candidates: [&CStr; 2] = [c"xinput1_4.dll", c"xinput1_3.dll"];
    let mut loaded: Option<(*mut c_void, XInputGetBatteryInfoFn)> = None;

    for dll in candidates {
        let handle = unsafe {
            LoadLibraryExA(
                dll.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        if handle.is_null() {
            continue;
        }
        let proc_ptr =
            unsafe { GetProcAddress(handle, c"XInputGetBatteryInformation".as_ptr()) };
        if proc_ptr.is_null() {
            unsafe {
                FreeLibrary(handle);
            }
            continue;
        }
        let func: XInputGetBatteryInfoFn = unsafe { transmute(proc_ptr) };
        loaded = Some((handle, func));
        break;
    }

    let Some((handle, get_battery_info)) = loaded else {
        return Vec::new();
    };

    let mut result = Vec::new();
    for slot in 0..4u32 {
        let mut info = XInputBatteryInformation::default();
        let status = unsafe { get_battery_info(slot, BATTERY_DEVTYPE_GAMEPAD, &mut info) };
        if status == 0
            && let Some(controller) =
                map_xinput_battery_info(slot, info.battery_type, info.battery_level)
        {
            result.push(controller);
        }
    }

    unsafe {
        FreeLibrary(handle);
    }

    result
}

#[cfg(not(any(target_os = "macos", target_os = "windows", unix)))]
fn detect_controller_batteries_uncached() -> Vec<ControllerBatteryInfo> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_controller_types_accurately() {
        assert_eq!(
            classify_controller_type("DualSense Wireless Controller"),
            "dualsense"
        );
        assert_eq!(
            classify_controller_type("DualSense Edge Wireless Controller"),
            "dualsense"
        );
        assert_eq!(
            classify_controller_type("DualShock 4 Wireless Controller"),
            "dualshock4"
        );
        assert_eq!(
            classify_controller_type("Wireless Controller"),
            "dualshock4"
        );
        assert_eq!(
            classify_controller_type("Xbox Wireless Controller"),
            "xbox"
        );
        assert_eq!(
            classify_controller_type("XInput Compatible Gamepad"),
            "xbox"
        );
        assert_eq!(
            classify_controller_type("8BitDo Pro 2 Gamepad"),
            "generic"
        );
    }

    #[test]
    fn parses_macos_ioreg_controllers_and_filters_non_controllers() {
        let sample = r#"
+-o AppleDeviceManagementHIDEventService  <class AppleDeviceManagementHIDEventService, id 0x100001>
    {
      "Product" = "Magic Keyboard with Touch ID"
      "Transport" = "Bluetooth"
      "BatteryPercent" = 94
      "SerialNumber" = "KB-123"
    }
+-o AppleDeviceManagementHIDEventService  <class AppleDeviceManagementHIDEventService, id 0x100002>
    {
      "Product" = "DualSense Wireless Controller"
      "Transport" = "Bluetooth"
      "BatteryPercent" = 78
      "BatteryCharging" = Yes
      "DeviceAddress" = "aa-bb-cc-dd-ee-ff"
    }
+-o AppleDeviceManagementHIDEventService  <class AppleDeviceManagementHIDEventService, id 0x100003>
    {
      "Product" = "Xbox Wireless Controller"
      "Transport" = "USB"
      "BatteryPercent" = 100
      "BatteryCharging" = No
      "SerialNumber" = "XBOX-99"
    }
+-o AppleDeviceManagementHIDEventService  <class AppleDeviceManagementHIDEventService, id 0x100004>
    {
      "Product" = "Magic Mouse"
      "Transport" = "Bluetooth"
      "BatteryPercent" = 61
    }
"#;
        let parsed = parse_macos_ioreg_controllers(sample);
        assert_eq!(parsed.len(), 2);

        assert_eq!(parsed[0].name, "DualSense Wireless Controller");
        assert_eq!(parsed[0].controller_type, "dualsense");
        assert_eq!(parsed[0].battery_percent, Some(78));
        assert!(parsed[0].is_charging);
        assert!(!parsed[0].is_wired);
        assert_eq!(parsed[0].id, "macos-dualsense-aa-bb-cc-dd-ee-ff");

        assert_eq!(parsed[1].name, "Xbox Wireless Controller");
        assert_eq!(parsed[1].controller_type, "xbox");
        assert_eq!(parsed[1].battery_percent, Some(100));
        assert!(!parsed[1].is_charging);
        assert!(parsed[1].is_wired);
        assert_eq!(parsed[1].id, "macos-xbox-XBOX-99");
    }

    #[test]
    fn parses_linux_sysfs_dualsense_ds4_xbox_and_skips_system_batteries() {
        let entries = [
            ("BAT0", "88", "Discharging"),
            ("AC", "100", "Full"),
            ("ps-controller-battery-1c:a0:b8:11:22:33", "65\n", "Discharging\n"),
            ("sony_controller_battery_dc:0c:2d:44:55:66", "40", "Charging"),
            ("xbox_controller_0", "90", "Discharging"),
            ("hid-aa:bb:cc-battery", "55", "Full"),
        ];
        let parsed = parse_linux_sysfs_power_entries(&entries);
        assert_eq!(parsed.len(), 4);

        assert_eq!(parsed[0].controller_type, "dualsense");
        assert_eq!(parsed[0].battery_percent, Some(65));
        assert!(!parsed[0].is_charging);
        assert!(!parsed[0].is_wired);

        assert_eq!(parsed[1].controller_type, "dualshock4");
        assert_eq!(parsed[1].battery_percent, Some(40));
        assert!(parsed[1].is_charging);

        assert_eq!(parsed[2].controller_type, "xbox");
        assert_eq!(parsed[2].battery_percent, Some(90));
        assert!(!parsed[2].is_charging);

        assert_eq!(parsed[3].controller_type, "generic");
        assert_eq!(parsed[3].battery_percent, Some(55));
        assert!(!parsed[3].is_charging);
    }

    #[test]
    fn maps_windows_xinput_battery_levels_and_wired_state() {
        assert!(map_xinput_battery_info(0, XINPUT_BATTERY_TYPE_DISCONNECTED, 0).is_none());

        let wired = map_xinput_battery_info(0, XINPUT_BATTERY_TYPE_WIRED, XINPUT_BATTERY_LEVEL_FULL)
            .expect("wired controller");
        assert!(wired.is_wired);
        assert_eq!(wired.battery_percent, None);
        assert_eq!(wired.controller_type, "xbox");

        assert_eq!(
            map_xinput_battery_info(1, 0x02, XINPUT_BATTERY_LEVEL_EMPTY)
                .unwrap()
                .battery_percent,
            Some(10)
        );
        assert_eq!(
            map_xinput_battery_info(1, 0x02, XINPUT_BATTERY_LEVEL_LOW)
                .unwrap()
                .battery_percent,
            Some(35)
        );
        assert_eq!(
            map_xinput_battery_info(1, 0x03, XINPUT_BATTERY_LEVEL_MEDIUM)
                .unwrap()
                .battery_percent,
            Some(70)
        );
        assert_eq!(
            map_xinput_battery_info(1, 0x03, XINPUT_BATTERY_LEVEL_FULL)
                .unwrap()
                .battery_percent,
            Some(100)
        );
    }
}
