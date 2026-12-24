use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use sysinfo::{CpuRefreshKind, Disks, MemoryRefreshKind, RefreshKind, System};

static CACHED_GPU_NAME: OnceLock<String> = OnceLock::new();

const BYTES_PER_GIB: f64 = 1024.0 * 1024.0 * 1024.0;
const MAX_DISPLAY_REQ_CHARS: usize = 96;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SystemHardwareSpecs {
    pub cpu_brand: String,
    pub cpu_cores: usize,
    pub total_ram_gb: f64,
    pub gpu_name: String,
    pub os_name: String,
    pub os_arch: String,
    pub is_64bit: bool,
    pub max_free_disk_gb: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HardwareCheckItem {
    pub label: String,
    pub required: String,
    pub yours: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HardwareCompatibilityReport {
    pub verdict: String,
    pub summary: String,
    pub checks: Vec<HardwareCheckItem>,
    pub specs: SystemHardwareSpecs,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParsedRequirements {
    pub ram_gb: Option<f64>,
    pub storage_gb: Option<f64>,
    pub requires_64bit: Option<bool>,
    pub processor_text: Option<String>,
    pub graphics_text: Option<String>,
}

fn round_one_decimal(val: f64) -> f64 {
    (val * 10.0).round() / 10.0
}

pub fn detect_system_hardware_specs() -> SystemHardwareSpecs {
    let refresh = RefreshKind::nothing()
        .with_memory(MemoryRefreshKind::everything())
        .with_cpu(CpuRefreshKind::nothing());
    let sys = System::new_with_specifics(refresh);

    let cpus = sys.cpus();
    let cpu_brand = cpus
        .first()
        .map(|c| {
            let brand = c.brand().trim();
            if !brand.is_empty() {
                brand.to_string()
            } else {
                c.name().trim().to_string()
            }
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Unknown CPU".to_string());

    let cpu_cores = if !cpus.is_empty() {
        cpus.len()
    } else {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
    };

    let total_ram_gb = round_one_decimal(sys.total_memory() as f64 / BYTES_PER_GIB);

    let disks = Disks::new_with_refreshed_list();
    let max_free_bytes = disks
        .list()
        .iter()
        .map(|d| d.available_space())
        .max()
        .unwrap_or(0);
    let max_free_disk_gb = round_one_decimal(max_free_bytes as f64 / BYTES_PER_GIB);

    let os_name = System::long_os_version()
        .or_else(System::name)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| std::env::consts::OS.to_string());

    let os_arch = std::env::consts::ARCH.to_string();
    let is_64bit = cfg!(target_pointer_width = "64")
        || matches!(
            std::env::consts::ARCH,
            "x86_64" | "aarch64" | "powerpc64" | "riscv64" | "s390x"
        );

    let gpu_name = detect_gpu_name_cached().to_string();

    SystemHardwareSpecs {
        cpu_brand,
        cpu_cores,
        total_ram_gb,
        gpu_name,
        os_name,
        os_arch,
        is_64bit,
        max_free_disk_gb,
    }
}

pub fn detect_gpu_name_cached() -> &'static str {
    CACHED_GPU_NAME.get_or_init(detect_gpu_name_once).as_str()
}

#[cfg(target_os = "macos")]
fn detect_gpu_name_once() -> String {
    if let Ok(output) = std::process::Command::new("ioreg")
        .args(["-rc", "IOAccelerator"])
        .output()
        && output.status.success()
    {
        let stdout = String::from_utf8_lossy(&output.stdout);
        if let Some(model) = parse_macos_ioreg_gpu(&stdout) {
            return model;
        }
    }

    if let Ok(output) = std::process::Command::new("system_profiler")
        .arg("SPDisplaysDataType")
        .output()
        && output.status.success()
    {
        let stdout = String::from_utf8_lossy(&output.stdout);
        if let Some(model) = parse_macos_system_profiler_gpu(&stdout) {
            return model;
        }
    }

    if cfg!(target_arch = "aarch64") {
        "Apple Silicon GPU".to_string()
    } else {
        "Integrated GPU".to_string()
    }
}

#[cfg(any(target_os = "macos", test))]
fn parse_macos_ioreg_gpu(stdout: &str) -> Option<String> {
    for line in stdout.lines() {
        let trimmed = line.trim();
        if !trimmed.contains("\"model\"") {
            continue;
        }
        if let Some((_, rhs)) = trimmed.split_once('=') {
            let candidate = rhs
                .trim()
                .trim_start_matches('<')
                .trim_end_matches('>')
                .trim()
                .trim_matches('"')
                .trim();
            if !candidate.is_empty() && candidate.chars().all(|c| !c.is_control()) {
                return Some(candidate.to_string());
            }
        }
    }
    None
}

#[cfg(any(target_os = "macos", test))]
fn parse_macos_system_profiler_gpu(stdout: &str) -> Option<String> {
    for line in stdout.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Chipset Model:") {
            let model = rest.trim();
            if !model.is_empty() {
                return Some(model.to_string());
            }
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn detect_gpu_name_once() -> String {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let output = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-WindowStyle",
            "Hidden",
            "-Command",
            "(Get-CimInstance Win32_VideoController | Select-Object -ExpandProperty Name) -join ', '",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    if let Ok(out) = output
        && out.status.success()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        let names: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect();
        if !names.is_empty() {
            return names.join(", ");
        }
    }

    "DirectX GPU".to_string()
}

#[cfg(all(unix, not(target_os = "macos")))]
fn detect_gpu_name_once() -> String {
    if let Ok(output) = std::process::Command::new("lspci").output()
        && output.status.success()
    {
        let stdout = String::from_utf8_lossy(&output.stdout);
        if let Some(gpu) = parse_linux_lspci_gpu(&stdout) {
            return gpu;
        }
    }

    if let Ok(entries) = std::fs::read_dir("/sys/class/drm") {
        let mut drivers = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.starts_with("card") || name.contains('-') {
                continue;
            }
            let uevent_path = entry.path().join("device").join("uevent");
            if let Ok(content) = std::fs::read_to_string(uevent_path) {
                for line in content.lines() {
                    if let Some(driver) = line.strip_prefix("DRIVER=") {
                        let clean = driver.trim();
                        if !clean.is_empty() && !drivers.iter().any(|d| d == clean) {
                            drivers.push(clean.to_string());
                        }
                    }
                }
            }
        }
        if !drivers.is_empty() {
            return format!("{} GPU", drivers.join(", "));
        }
    }

    "Vulkan/OpenGL GPU".to_string()
}

#[cfg(any(all(unix, not(target_os = "macos")), test))]
fn parse_linux_lspci_gpu(stdout: &str) -> Option<String> {
    let mut gpus = Vec::new();
    for line in stdout.lines() {
        let lower = line.to_ascii_lowercase();
        let marker = if lower.contains("vga compatible controller:") {
            "vga compatible controller:"
        } else if lower.contains("3d controller:") {
            "3d controller:"
        } else if lower.contains("display controller:") {
            "display controller:"
        } else {
            continue;
        };
        if let Some(idx) = lower.find(marker) {
            let desc = line[idx + marker.len()..].trim();
            if !desc.is_empty() && !gpus.iter().any(|g| g == desc) {
                gpus.push(desc.to_string());
            }
        }
    }
    if gpus.is_empty() {
        None
    } else {
        Some(gpus.join(", "))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SectionKind {
    Os,
    Processor,
    Memory,
    Graphics,
    Storage,
    Other,
}

const SECTION_PATTERNS: &[(&str, SectionKind)] = &[
    ("operating system:", SectionKind::Os),
    ("os *:", SectionKind::Os),
    ("os:", SectionKind::Os),
    ("processor:", SectionKind::Processor),
    ("cpu:", SectionKind::Processor),
    ("memory:", SectionKind::Memory),
    ("ram:", SectionKind::Memory),
    ("graphics:", SectionKind::Graphics),
    ("video card:", SectionKind::Graphics),
    ("video:", SectionKind::Graphics),
    ("gpu:", SectionKind::Graphics),
    ("hard disk space:", SectionKind::Storage),
    ("hard drive:", SectionKind::Storage),
    ("hard disk:", SectionKind::Storage),
    ("disk space:", SectionKind::Storage),
    ("storage:", SectionKind::Storage),
    ("directx:", SectionKind::Other),
    ("network:", SectionKind::Other),
    ("sound card:", SectionKind::Other),
    ("sound:", SectionKind::Other),
    ("additional notes:", SectionKind::Other),
    ("vr support:", SectionKind::Other),
    ("minimum:", SectionKind::Other),
    ("recommended:", SectionKind::Other),
];

fn is_word_boundary_before(lower: &str, pos: usize) -> bool {
    if pos == 0 {
        return true;
    }
    lower[..pos]
        .chars()
        .next_back()
        .is_none_or(|ch| !ch.is_ascii_alphanumeric())
}

fn extract_sections(text: &str) -> Vec<(SectionKind, String)> {
    let lower = text.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut markers: Vec<(usize, usize, SectionKind)> = Vec::new();
    let mut i = 0usize;

    while i < bytes.len() {
        if !lower.is_char_boundary(i) {
            i += 1;
            continue;
        }
        let mut matched: Option<(usize, SectionKind)> = None;
        if is_word_boundary_before(&lower, i) {
            let slice = &lower[i..];
            for &(pat, kind) in SECTION_PATTERNS {
                if slice.starts_with(pat) {
                    matched = Some((pat.len(), kind));
                    break;
                }
            }
        }
        if let Some((pat_len, kind)) = matched {
            markers.push((i, i + pat_len, kind));
            i += pat_len;
        } else {
            i += 1;
        }
    }

    let mut sections = Vec::with_capacity(markers.len());
    for idx in 0..markers.len() {
        let (_, val_start, kind) = markers[idx];
        let val_end = markers
            .get(idx + 1)
            .map(|(next_start, _, _)| *next_start)
            .unwrap_or(text.len());
        if val_start <= val_end && text.is_char_boundary(val_start) && text.is_char_boundary(val_end)
        {
            let value = text[val_start..val_end]
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if !value.is_empty() {
                sections.push((kind, value));
            }
        }
    }
    sections
}

fn parse_size_gb_from_slice(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            let mut has_dot = false;
            while i < bytes.len() {
                let b = bytes[i];
                if b.is_ascii_digit() {
                    i += 1;
                } else if b == b'.' && !has_dot && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
                    has_dot = true;
                    i += 1;
                } else if b == b',' && i + 3 < bytes.len() && bytes[i + 1..i + 4].iter().all(u8::is_ascii_digit) {
                    i += 1;
                } else {
                    break;
                }
            }
            let num_raw: String = text[start..i].chars().filter(|&c| c != ',').collect();
            let Ok(num) = num_raw.parse::<f64>() else {
                continue;
            };
            let mut j = i;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            let unit_start = j;
            while j < bytes.len() && bytes[j].is_ascii_alphabetic() {
                j += 1;
            }
            let unit = text[unit_start..j].to_ascii_lowercase();
            let gb = match unit.as_str() {
                "tb" | "tib" => Some(num * 1024.0),
                "gb" | "gib" => Some(num),
                "mb" | "mib" => Some(num / 1024.0),
                _ => None,
            };
            if let Some(val) = gb
                && val > 0.0
                && val.is_finite()
            {
                return Some(round_one_decimal(val));
            }
        } else {
            i += 1;
        }
    }
    None
}

fn scan_contextual_size_gb(text: &str, keywords: &[&str]) -> Option<f64> {
    let lower = text.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            let mut has_dot = false;
            while i < bytes.len() {
                let b = bytes[i];
                if b.is_ascii_digit() {
                    i += 1;
                } else if b == b'.' && !has_dot && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
                    has_dot = true;
                    i += 1;
                } else if b == b',' && i + 3 < bytes.len() && bytes[i + 1..i + 4].iter().all(u8::is_ascii_digit) {
                    i += 1;
                } else {
                    break;
                }
            }
            let num_raw: String = lower[start..i].chars().filter(|&c| c != ',').collect();
            let Ok(num) = num_raw.parse::<f64>() else {
                continue;
            };
            let mut j = i;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            let unit_start = j;
            while j < bytes.len() && bytes[j].is_ascii_alphabetic() {
                j += 1;
            }
            let unit = &lower[unit_start..j];
            let gb = match unit {
                "tb" | "tib" => Some(num * 1024.0),
                "gb" | "gib" => Some(num),
                "mb" | "mib" => Some(num / 1024.0),
                _ => None,
            };
            if let Some(val) = gb
                && val > 0.0
                && val.is_finite()
            {
                let mut window_end = j;
                let max_end = (j + 32).min(bytes.len());
                while window_end < max_end {
                    let b = bytes[window_end];
                    if b.is_ascii_digit() || matches!(b, b',' | b';' | b'\n' | b'\r') {
                        break;
                    }
                    window_end += 1;
                }
                while window_end > j && !lower.is_char_boundary(window_end) {
                    window_end -= 1;
                }
                let after_window = &lower[j..window_end];
                if keywords.iter().any(|kw| after_window.contains(kw)) {
                    return Some(round_one_decimal(val));
                }
            }
        } else {
            i += 1;
        }
    }
    None
}

fn detects_64bit_requirement(text: &str) -> Option<bool> {
    let lower = text.to_ascii_lowercase();
    if lower.contains("64-bit")
        || lower.contains("64 bit")
        || lower.contains("64bit")
        || lower.contains("x86_64")
        || lower.contains("x64")
    {
        return Some(true);
    }
    if lower.contains("32-bit") || lower.contains("32 bit") || lower.contains("32bit") {
        return Some(false);
    }
    None
}

fn truncate_req_text(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches([',', ';']);
    if trimmed.chars().count() <= MAX_DISPLAY_REQ_CHARS {
        trimmed.to_string()
    } else {
        let mut out: String = trimmed.chars().take(MAX_DISPLAY_REQ_CHARS - 3).collect();
        out.push_str("...");
        out
    }
}

pub fn parse_requirements_text(raw: &str) -> ParsedRequirements {
    let cleaned = raw.trim();
    if cleaned.is_empty() {
        return ParsedRequirements::default();
    }

    let sections = extract_sections(cleaned);
    let mut parsed = ParsedRequirements {
        requires_64bit: detects_64bit_requirement(cleaned),
        ..Default::default()
    };

    for (kind, value) in &sections {
        match kind {
            SectionKind::Memory => {
                if parsed.ram_gb.is_none() {
                    parsed.ram_gb = parse_size_gb_from_slice(value);
                }
            }
            SectionKind::Storage => {
                if parsed.storage_gb.is_none() {
                    parsed.storage_gb = parse_size_gb_from_slice(value);
                }
            }
            SectionKind::Processor => {
                if parsed.processor_text.is_none() {
                    parsed.processor_text = Some(truncate_req_text(value));
                }
            }
            SectionKind::Graphics => {
                if parsed.graphics_text.is_none() {
                    parsed.graphics_text = Some(truncate_req_text(value));
                }
            }
            SectionKind::Os => {
                if parsed.requires_64bit.is_none() {
                    parsed.requires_64bit = detects_64bit_requirement(value);
                }
            }
            SectionKind::Other => {}
        }
    }

    if parsed.ram_gb.is_none() {
        parsed.ram_gb = scan_contextual_size_gb(cleaned, &["ram", "memory"]);
    }
    if parsed.storage_gb.is_none() {
        parsed.storage_gb = scan_contextual_size_gb(
            cleaned,
            &["available", "free", "hd space", "hard", "disk", "storage", "space", "ssd"],
        );
    }

    parsed
}

fn format_gb_value(gb: f64) -> String {
    if (gb - gb.round()).abs() < 0.05 && gb >= 1.0 {
        format!("{} GB", gb.round() as u64)
    } else if gb < 1.0 {
        format!("{} MB", (gb * 1024.0).round() as u64)
    } else {
        format!("{gb:.1} GB")
    }
}

fn format_min_rec_gb(min_gb: Option<f64>, rec_gb: Option<f64>) -> String {
    match (min_gb, rec_gb) {
        (Some(min_v), Some(rec_v)) if (rec_v - min_v).abs() >= 0.05 => {
            format!("{} min, {} rec", format_gb_value(min_v), format_gb_value(rec_v))
        }
        (Some(min_v), _) => format_gb_value(min_v),
        (None, Some(rec_v)) => format!("{} rec", format_gb_value(rec_v)),
        (None, None) => "Not specified".to_string(),
    }
}

fn evaluate_numeric_check(
    actual_gb: f64,
    min_gb: Option<f64>,
    rec_gb: Option<f64>,
) -> (&'static str, bool, bool) {
    const EPSILON: f64 = 0.05;
    match (min_gb, rec_gb) {
        (Some(min_v), Some(rec_v)) => {
            if actual_gb + EPSILON < min_v {
                ("fail", false, false)
            } else if actual_gb + EPSILON < rec_v {
                ("warn", true, false)
            } else {
                ("pass", true, true)
            }
        }
        (Some(min_v), None) => {
            if actual_gb + EPSILON < min_v {
                ("fail", false, false)
            } else {
                ("pass", true, true)
            }
        }
        (None, Some(rec_v)) => {
            if actual_gb + EPSILON < rec_v {
                ("warn", true, false)
            } else {
                ("pass", true, true)
            }
        }
        (None, None) => ("unknown", true, true),
    }
}

pub fn evaluate_requirements(
    specs: &SystemHardwareSpecs,
    min_req: Option<&str>,
    rec_req: Option<&str>,
    required_bytes: Option<u64>,
) -> HardwareCompatibilityReport {
    let min_parsed = min_req.map(parse_requirements_text).unwrap_or_default();
    let rec_parsed = rec_req.map(parse_requirements_text).unwrap_or_default();

    let required_bytes_gb = required_bytes
        .filter(|&b| b > 0)
        .map(|b| round_one_decimal((b as f64 / BYTES_PER_GIB).max(0.1)));

    let min_storage_gb = match (min_parsed.storage_gb, required_bytes_gb) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };
    let rec_storage_gb = rec_parsed.storage_gb;

    let (ram_status, _, ram_meets_rec) =
        evaluate_numeric_check(specs.total_ram_gb, min_parsed.ram_gb, rec_parsed.ram_gb);
    let ram_check = HardwareCheckItem {
        label: "Memory (RAM)".to_string(),
        required: format_min_rec_gb(min_parsed.ram_gb, rec_parsed.ram_gb),
        yours: format!("{:.1} GB", specs.total_ram_gb),
        status: ram_status.to_string(),
    };

    let (storage_status, _, storage_meets_rec) =
        evaluate_numeric_check(specs.max_free_disk_gb, min_storage_gb, rec_storage_gb);
    let storage_check = HardwareCheckItem {
        label: "Storage Space".to_string(),
        required: format_min_rec_gb(min_storage_gb, rec_storage_gb),
        yours: format!("{:.1} GB free", specs.max_free_disk_gb),
        status: storage_status.to_string(),
    };

    let requires_64bit = min_parsed.requires_64bit.or(rec_parsed.requires_64bit);
    let (arch_status, arch_required) = match requires_64bit {
        Some(true) => {
            if specs.is_64bit {
                ("pass", "64-bit OS".to_string())
            } else {
                ("fail", "64-bit OS".to_string())
            }
        }
        Some(false) => ("pass", "32-bit or 64-bit OS".to_string()),
        None => ("unknown", "Not specified".to_string()),
    };
    let arch_yours = if specs.is_64bit {
        format!("64-bit ({})", specs.os_arch)
    } else {
        format!("32-bit ({})", specs.os_arch)
    };
    let arch_check = HardwareCheckItem {
        label: "Architecture".to_string(),
        required: arch_required,
        yours: arch_yours,
        status: arch_status.to_string(),
    };

    let proc_required = min_parsed
        .processor_text
        .clone()
        .or_else(|| rec_parsed.processor_text.clone())
        .unwrap_or_else(|| "Not specified".to_string());
    let proc_check = HardwareCheckItem {
        label: "Processor".to_string(),
        required: proc_required,
        yours: format!("{} ({} threads)", specs.cpu_brand, specs.cpu_cores),
        status: "unknown".to_string(),
    };

    let gpu_required = min_parsed
        .graphics_text
        .clone()
        .or_else(|| rec_parsed.graphics_text.clone())
        .unwrap_or_else(|| "Not specified".to_string());
    let gpu_check = HardwareCheckItem {
        label: "Graphics".to_string(),
        required: gpu_required,
        yours: specs.gpu_name.clone(),
        status: "unknown".to_string(),
    };

    let checks = vec![ram_check, storage_check, arch_check, proc_check, gpu_check];

    let failed_labels: Vec<&str> = checks
        .iter()
        .filter(|c| c.status == "fail")
        .map(|c| c.label.as_str())
        .collect();
    let has_measurable_check = checks
        .iter()
        .any(|c| matches!(c.status.as_str(), "pass" | "warn" | "fail"));
    let has_rec_metrics = rec_parsed.ram_gb.is_some() || rec_parsed.storage_gb.is_some();
    let has_warn = checks.iter().any(|c| c.status == "warn");

    let (verdict, summary) = if !failed_labels.is_empty() {
        (
            "below".to_string(),
            format!(
                "Below minimum requirements: {}.",
                failed_labels.join(", ")
            ),
        )
    } else if !has_measurable_check {
        (
            "unknown".to_string(),
            "No structured system requirements available for automated comparison.".to_string(),
        )
    } else if has_warn || !ram_meets_rec || !storage_meets_rec {
        (
            "minimum".to_string(),
            "Meets minimum requirements, but below recommended memory or storage.".to_string(),
        )
    } else if has_rec_metrics {
        (
            "recommended".to_string(),
            "Meets recommended memory, storage, and OS architecture requirements.".to_string(),
        )
    } else {
        (
            "minimum".to_string(),
            "Meets minimum memory, storage, and OS architecture requirements.".to_string(),
        )
    };

    HardwareCompatibilityReport {
        verdict,
        summary,
        checks,
        specs: specs.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_specs(ram_gb: f64, free_disk_gb: f64, is_64bit: bool) -> SystemHardwareSpecs {
        SystemHardwareSpecs {
            cpu_brand: "AMD Ryzen 7 7800X3D".to_string(),
            cpu_cores: 16,
            total_ram_gb: ram_gb,
            gpu_name: "NVIDIA GeForce RTX 4070".to_string(),
            os_name: "Windows 11".to_string(),
            os_arch: if is_64bit { "x86_64" } else { "x86" }.to_string(),
            is_64bit,
            max_free_disk_gb: free_disk_gb,
        }
    }

    #[test]
    fn parses_real_steam_requirements_for_ram_storage_cpu_gpu_and_os() {
        let min_text = "Minimum: Requires a 64-bit processor and operating system OS: Windows 10 64-bit Processor: Intel Core i5-8400 or AMD Ryzen 5 2600 Memory: 12 GB RAM Graphics: NVIDIA GeForce GTX 1060 3GB or AMD Radeon RX 580 4GB DirectX: Version 12 Storage: 60 GB available space";
        let parsed = parse_requirements_text(min_text);
        assert_eq!(parsed.ram_gb, Some(12.0));
        assert_eq!(parsed.storage_gb, Some(60.0));
        assert_eq!(parsed.requires_64bit, Some(true));
        assert_eq!(
            parsed.processor_text.as_deref(),
            Some("Intel Core i5-8400 or AMD Ryzen 5 2600")
        );
        assert_eq!(
            parsed.graphics_text.as_deref(),
            Some("NVIDIA GeForce GTX 1060 3GB or AMD Radeon RX 580 4GB")
        );
    }

    #[test]
    fn parses_mb_and_tb_and_unlabeled_steam_snippets() {
        let legacy = "OS *: Windows 7 Processor: Dual Core 2.0 GHz Memory: 8192 MB RAM Graphics: OpenGL 3.0 Hard Drive: 1500 MB available space";
        let parsed_legacy = parse_requirements_text(legacy);
        assert_eq!(parsed_legacy.ram_gb, Some(8.0));
        assert_eq!(parsed_legacy.storage_gb, Some(1.5));
        assert_eq!(parsed_legacy.requires_64bit, None);

        let unlabeled = "Requires 16GB RAM and 1.5 TB available space on a 64 bit system";
        let parsed_unlabeled = parse_requirements_text(unlabeled);
        assert_eq!(parsed_unlabeled.ram_gb, Some(16.0));
        assert_eq!(parsed_unlabeled.storage_gb, Some(1536.0));
        assert_eq!(parsed_unlabeled.requires_64bit, Some(true));
    }

    #[test]
    fn evaluates_recommended_minimum_below_and_unknown_verdicts() {
        let min_req = "OS: Windows 10 64-bit Processor: Intel i5-8400 Memory: 8 GB RAM Graphics: GTX 1060 Storage: 50 GB available space";
        let rec_req = "OS: Windows 11 64-bit Processor: Intel i7-12700 Memory: 16 GB RAM Graphics: RTX 3060 Storage: 50 GB available space";

        let strong = evaluate_requirements(&sample_specs(32.0, 200.0, true), Some(min_req), Some(rec_req), None);
        assert_eq!(strong.verdict, "recommended");
        assert_eq!(strong.checks.len(), 5);
        assert_eq!(strong.checks[0].label, "Memory (RAM)");
        assert_eq!(strong.checks[0].status, "pass");
        assert_eq!(strong.checks[1].label, "Storage Space");
        assert_eq!(strong.checks[1].status, "pass");
        assert_eq!(strong.checks[2].label, "Architecture");
        assert_eq!(strong.checks[2].status, "pass");

        let mid = evaluate_requirements(&sample_specs(12.0, 100.0, true), Some(min_req), Some(rec_req), None);
        assert_eq!(mid.verdict, "minimum");
        assert_eq!(mid.checks[0].status, "warn");
        assert_eq!(mid.checks[1].status, "pass");

        let weak = evaluate_requirements(&sample_specs(4.0, 20.0, false), Some(min_req), Some(rec_req), None);
        assert_eq!(weak.verdict, "below");
        assert_eq!(weak.checks[0].status, "fail");
        assert_eq!(weak.checks[1].status, "fail");
        assert_eq!(weak.checks[2].status, "fail");
        assert!(weak.summary.contains("Memory (RAM)"));
        assert!(weak.summary.contains("Storage Space"));
        assert!(weak.summary.contains("Architecture"));

        let empty = evaluate_requirements(&sample_specs(16.0, 100.0, true), None, None, None);
        assert_eq!(empty.verdict, "unknown");
    }

    #[test]
    fn evaluates_required_bytes_even_without_text_requirements() {
        let thirty_gb: u64 = 30 * 1024 * 1024 * 1024;
        let report_ok = evaluate_requirements(&sample_specs(16.0, 80.0, true), None, None, Some(thirty_gb));
        assert_eq!(report_ok.verdict, "minimum");
        assert_eq!(report_ok.checks[1].status, "pass");

        let report_low = evaluate_requirements(&sample_specs(16.0, 10.0, true), None, None, Some(thirty_gb));
        assert_eq!(report_low.verdict, "below");
        assert_eq!(report_low.checks[1].status, "fail");
    }

    #[test]
    fn parses_platform_gpu_outputs() {
        let ioreg = "  | |   \"model\" = <\"Apple M3 Max\">\n";
        assert_eq!(parse_macos_ioreg_gpu(ioreg).as_deref(), Some("Apple M3 Max"));

        let profiler = "Graphics/Displays:\n    Apple M2 Pro:\n      Chipset Model: Apple M2 Pro\n";
        assert_eq!(
            parse_macos_system_profiler_gpu(profiler).as_deref(),
            Some("Apple M2 Pro")
        );

        let lspci = "01:00.0 VGA compatible controller: NVIDIA Corporation AD104 [GeForce RTX 4070] (rev a1)\n";
        assert_eq!(
            parse_linux_lspci_gpu(lspci).as_deref(),
            Some("NVIDIA Corporation AD104 [GeForce RTX 4070] (rev a1)")
        );
    }
}
