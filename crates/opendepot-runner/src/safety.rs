use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const STREAM_CHUNK_BYTES: usize = 64 * 1024;
const MAX_SCAN_FILE_BYTES: u64 = 1024 * 1024 * 1024;
const TINY_NATIVE_BINARY_THRESHOLD_BYTES: u64 = 16 * 1024;

const SCRIPT_FORMAT_EXTENSIONS: &[&str] = &["bat", "cmd", "ps1", "sh", "vbs", "js", "jse", "wsf"];
const SCRIPT_LAUNCHER_EXTENSIONS: &[&str] = &["vbs", "js", "jse", "wsf", "ps1", "bat", "cmd"];
const DISGUISED_SINGLE_EXTENSIONS: &[&str] = &["scr", "pif", "com"];
const EXECUTABLE_FINAL_EXTENSIONS: &[&str] = &[
    "exe", "scr", "pif", "com", "bat", "cmd", "vbs", "js", "jse", "wsf", "ps1", "msi",
];
const DECOY_DOCUMENT_EXTENSIONS: &[&str] = &[
    "pdf", "jpg", "jpeg", "png", "gif", "bmp", "webp", "txt", "doc", "docx", "xls", "xlsx", "ppt",
    "pptx", "mp4", "mp3", "avi", "mkv", "mov", "wav", "rtf", "csv", "html", "htm",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ExecutableSafetyReport {
    pub exe_path: String,
    pub file_name: String,
    pub file_size_bytes: u64,
    pub sha256: String,
    pub binary_format: String,
    pub risk_level: String,
    pub flags: Vec<String>,
    pub scanned_at: String,
}

fn strip_windows_verbatim_prefix(path: &Path) -> String {
    let raw = path.to_string_lossy();
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        raw.into_owned()
    }
}

fn lower_extension(file_name: &str) -> Option<String> {
    Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
}

fn detect_binary_format(header: &[u8], ext_lower: Option<&str>) -> &'static str {
    if header.len() >= 2 && &header[0..2] == b"MZ" {
        return "Windows PE";
    }
    if header.len() >= 4 && &header[0..4] == b"\x7fELF" {
        return "Linux ELF";
    }
    if header.len() >= 4 {
        let magic = [header[0], header[1], header[2], header[3]];
        if matches!(
            magic,
            [0xFE, 0xED, 0xFA, 0xCE]
                | [0xFE, 0xED, 0xFA, 0xCF]
                | [0xCE, 0xFA, 0xED, 0xFE]
                | [0xCF, 0xFA, 0xED, 0xFE]
                | [0xCA, 0xFE, 0xBA, 0xBE]
        ) {
            return "macOS Mach-O";
        }
    }
    if (header.len() >= 2 && &header[0..2] == b"#!")
        || ext_lower.is_some_and(|ext| SCRIPT_FORMAT_EXTENSIONS.contains(&ext))
    {
        return "Script";
    }
    "Unknown Binary"
}

fn has_double_extension_or_disguised_name(file_name: &str, ext_lower: Option<&str>) -> bool {
    let Some(final_ext) = ext_lower else {
        return false;
    };
    if DISGUISED_SINGLE_EXTENSIONS.contains(&final_ext) {
        return true;
    }
    if !EXECUTABLE_FINAL_EXTENSIONS.contains(&final_ext) {
        return false;
    }
    let stem = match Path::new(file_name).file_stem().and_then(|s| s.to_str()) {
        Some(s) => s,
        None => return false,
    };
    let prev_ext = Path::new(stem)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    prev_ext
        .as_deref()
        .is_some_and(|prev| DECOY_DOCUMENT_EXTENSIONS.contains(&prev))
}

fn is_macos_app_target(path: &Path, ext_lower: Option<&str>) -> bool {
    if ext_lower == Some("app") {
        return true;
    }
    path.components().any(|comp| {
        comp.as_os_str()
            .to_str()
            .is_some_and(|segment| segment.to_ascii_lowercase().ends_with(".app"))
    })
}

pub fn scan_executable_safety(
    install_dir: &Path,
    exe_path: &Path,
) -> Result<ExecutableSafetyReport, String> {
    let metadata = fs::metadata(exe_path)
        .map_err(|e| format!("unable to access executable {}: {e}", exe_path.display()))?;
    if !metadata.is_file() {
        return Err(format!(
            "target executable is not a regular file: {}",
            exe_path.display()
        ));
    }

    let file_size_bytes = metadata.len();
    if file_size_bytes > MAX_SCAN_FILE_BYTES {
        return Err(format!(
            "executable exceeds safety scan limit of {} bytes",
            MAX_SCAN_FILE_BYTES
        ));
    }

    let canonical_exe = fs::canonicalize(exe_path)
        .map_err(|e| format!("unable to canonicalize executable {}: {e}", exe_path.display()))?;

    let mut file = File::open(&canonical_exe)
        .map_err(|e| format!("unable to open executable {}: {e}", canonical_exe.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; STREAM_CHUNK_BYTES];
    let mut header = [0u8; 16];
    let mut header_len = 0usize;
    let mut total_read = 0u64;

    loop {
        let read = file
            .read(&mut buf)
            .map_err(|e| format!("failed reading executable {}: {e}", canonical_exe.display()))?;
        if read == 0 {
            break;
        }
        total_read = total_read.saturating_add(read as u64);
        if total_read > MAX_SCAN_FILE_BYTES {
            return Err(format!(
                "executable exceeds safety scan limit of {} bytes",
                MAX_SCAN_FILE_BYTES
            ));
        }
        if header_len < header.len() {
            let take = (header.len() - header_len).min(read);
            header[header_len..header_len + take].copy_from_slice(&buf[..take]);
            header_len += take;
        }
        hasher.update(&buf[..read]);
    }

    let sha256 = hex::encode(hasher.finalize());
    let file_name = exe_path
        .file_name()
        .or_else(|| canonical_exe.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext_lower = lower_extension(&file_name);
    let binary_format = detect_binary_format(&header[..header_len], ext_lower.as_deref());

    let mut flags = Vec::new();
    let mut has_warning = false;
    let mut has_caution = false;

    let path_inside_install_dir = fs::canonicalize(install_dir)
        .map(|canonical_root| canonical_exe.starts_with(&canonical_root))
        .unwrap_or(false);
    if !path_inside_install_dir {
        flags.push("Executable path is outside the game install folder".to_string());
        has_warning = true;
    }

    if has_double_extension_or_disguised_name(&file_name, ext_lower.as_deref()) {
        flags.push("Suspicious double extension or disguised executable".to_string());
        has_warning = true;
    }

    if ext_lower
        .as_deref()
        .is_some_and(|ext| SCRIPT_LAUNCHER_EXTENSIONS.contains(&ext))
    {
        flags.push("Launcher uses a script file instead of a native binary".to_string());
        has_caution = true;
    }

    let is_native_binary = matches!(
        binary_format,
        "Windows PE" | "Linux ELF" | "macOS Mach-O"
    );
    if is_native_binary && total_read < TINY_NATIVE_BINARY_THRESHOLD_BYTES {
        flags.push("Unusually small binary stub (< 16 KiB)".to_string());
        has_caution = true;
    }

    if binary_format == "Unknown Binary" && !is_macos_app_target(exe_path, ext_lower.as_deref()) {
        flags.push("Unrecognized binary header".to_string());
        has_caution = true;
    }

    let risk_level = if has_warning {
        "warning"
    } else if has_caution {
        "caution"
    } else {
        "clean"
    };

    Ok(ExecutableSafetyReport {
        exe_path: strip_windows_verbatim_prefix(&canonical_exe),
        file_name,
        file_size_bytes: total_read,
        sha256,
        binary_format: binary_format.to_string(),
        risk_level: risk_level.to_string(),
        flags,
        scanned_at: Utc::now().to_rfc3339(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn make_payload(magic: &[u8], total_len: usize) -> Vec<u8> {
        let mut data = vec![0x41u8; total_len];
        let copy_len = magic.len().min(total_len);
        data[..copy_len].copy_from_slice(&magic[..copy_len]);
        data
    }

    fn expected_sha256(bytes: &[u8]) -> String {
        let mut h = Sha256::new();
        h.update(bytes);
        hex::encode(h.finalize())
    }

    #[test]
    fn clean_pe_elf_and_macho_binaries_report_clean() {
        let dir = tempdir().unwrap();

        let pe_bytes = make_payload(b"MZ\x90\x00", 32 * 1024);
        let pe_path = dir.path().join("game.exe");
        fs::write(&pe_path, &pe_bytes).unwrap();
        let pe_report = scan_executable_safety(dir.path(), &pe_path).unwrap();
        assert_eq!(pe_report.binary_format, "Windows PE");
        assert_eq!(pe_report.risk_level, "clean");
        assert!(pe_report.flags.is_empty());
        assert_eq!(pe_report.file_size_bytes, pe_bytes.len() as u64);
        assert_eq!(pe_report.sha256, expected_sha256(&pe_bytes));
        assert_eq!(pe_report.file_name, "game.exe");

        let elf_bytes = make_payload(b"\x7fELF\x02\x01\x01\x00", 24 * 1024);
        let elf_path = dir.path().join("game.x86_64");
        fs::write(&elf_path, &elf_bytes).unwrap();
        let elf_report = scan_executable_safety(dir.path(), &elf_path).unwrap();
        assert_eq!(elf_report.binary_format, "Linux ELF");
        assert_eq!(elf_report.risk_level, "clean");
        assert!(elf_report.flags.is_empty());

        for (name, magic) in [
            ("macho64_le", &[0xCF, 0xFA, 0xED, 0xFE][..]),
            ("macho32_le", &[0xCE, 0xFA, 0xED, 0xFE][..]),
            ("macho64_be", &[0xFE, 0xED, 0xFA, 0xCF][..]),
            ("macho32_be", &[0xFE, 0xED, 0xFA, 0xCE][..]),
            ("macho_fat", &[0xCA, 0xFE, 0xBA, 0xBE][..]),
        ] {
            let bytes = make_payload(magic, 20 * 1024);
            let path = dir.path().join(name);
            fs::write(&path, &bytes).unwrap();
            let report = scan_executable_safety(dir.path(), &path).unwrap();
            assert_eq!(report.binary_format, "macOS Mach-O");
            assert_eq!(report.risk_level, "clean");
            assert!(report.flags.is_empty());
        }
    }

    #[test]
    fn double_extension_and_disguised_executables_flag_warning() {
        let dir = tempdir().unwrap();

        let pdf_exe = dir.path().join("manual.pdf.exe");
        fs::write(&pdf_exe, make_payload(b"MZ\x90\x00", 32 * 1024)).unwrap();
        let report = scan_executable_safety(dir.path(), &pdf_exe).unwrap();
        assert_eq!(report.risk_level, "warning");
        assert!(
            report
                .flags
                .iter()
                .any(|f| f == "Suspicious double extension or disguised executable")
        );

        let scr_file = dir.path().join("launcher.scr");
        fs::write(&scr_file, make_payload(b"MZ\x90\x00", 32 * 1024)).unwrap();
        let scr_report = scan_executable_safety(dir.path(), &scr_file).unwrap();
        assert_eq!(scr_report.risk_level, "warning");
        assert!(
            scr_report
                .flags
                .iter()
                .any(|f| f == "Suspicious double extension or disguised executable")
        );
    }

    #[test]
    fn script_launcher_bat_flags_caution() {
        let dir = tempdir().unwrap();
        let bat_path = dir.path().join("start.bat");
        fs::write(&bat_path, b"@echo off\r\nstart game.exe\r\n").unwrap();

        let report = scan_executable_safety(dir.path(), &bat_path).unwrap();
        assert_eq!(report.binary_format, "Script");
        assert_eq!(report.risk_level, "caution");
        assert_eq!(
            report.flags,
            vec!["Launcher uses a script file instead of a native binary".to_string()]
        );
    }

    #[test]
    fn tiny_pe_stub_flags_caution() {
        let dir = tempdir().unwrap();
        let tiny_pe = dir.path().join("stub.exe");
        fs::write(&tiny_pe, make_payload(b"MZ\x90\x00", 4096)).unwrap();

        let report = scan_executable_safety(dir.path(), &tiny_pe).unwrap();
        assert_eq!(report.binary_format, "Windows PE");
        assert_eq!(report.risk_level, "caution");
        assert_eq!(
            report.flags,
            vec!["Unusually small binary stub (< 16 KiB)".to_string()]
        );
    }

    #[test]
    fn path_traversal_outside_install_dir_flags_warning() {
        let parent = tempdir().unwrap();
        let install_dir = parent.path().join("game_install");
        fs::create_dir_all(&install_dir).unwrap();

        let outside_exe = parent.path().join("outside.exe");
        fs::write(&outside_exe, make_payload(b"MZ\x90\x00", 32 * 1024)).unwrap();

        let traversed = install_dir.join("..").join("outside.exe");
        let report = scan_executable_safety(&install_dir, &traversed).unwrap();
        assert_eq!(report.risk_level, "warning");
        assert!(
            report
                .flags
                .iter()
                .any(|f| f == "Executable path is outside the game install folder")
        );
    }

    #[test]
    fn rejects_directory_and_flags_unknown_binary() {
        let dir = tempdir().unwrap();
        let sub = dir.path().join("subdir");
        fs::create_dir_all(&sub).unwrap();
        assert!(scan_executable_safety(dir.path(), &sub).is_err());

        let unknown = dir.path().join("mystery.bin");
        fs::write(&unknown, make_payload(b"NOPE", 20 * 1024)).unwrap();
        let report = scan_executable_safety(dir.path(), &unknown).unwrap();
        assert_eq!(report.binary_format, "Unknown Binary");
        assert_eq!(report.risk_level, "caution");
        assert_eq!(report.flags, vec!["Unrecognized binary header".to_string()]);
    }
}
