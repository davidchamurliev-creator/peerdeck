use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::Utc;
use opendepot_saves::{ScreenshotEntry, import_screenshot};

use crate::state::validate_safe_id_segment;

static SOUVENIR_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn capture_souvenir_screenshot_blocking(
    screenshots_dir: &Path,
    game_id: &str,
    caption: &str,
) -> Result<ScreenshotEntry, String> {
    validate_safe_id_segment(game_id)?;

    let seq = SOUVENIR_SEQ.fetch_add(1, Ordering::Relaxed);
    let stamp = Utc::now().timestamp_nanos_opt().unwrap_or(0);
    let tmp_path = std::env::temp_dir().join(format!(
        "peerdeck-souvenir-{}-{}-{}.png",
        std::process::id(),
        stamp,
        seq
    ));

    let capture_res = capture_screen_to_png(&tmp_path);
    if let Err(err) = capture_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    let valid_file = fs::symlink_metadata(&tmp_path)
        .map(|meta| !meta.file_type().is_symlink() && meta.is_file() && meta.len() > 0)
        .unwrap_or(false);

    if !valid_file {
        let _ = fs::remove_file(&tmp_path);
        return Err("captured souvenir screenshot file is missing or empty".to_string());
    }

    let trimmed_caption = caption.trim();
    let caption_opt = if trimmed_caption.is_empty() {
        None
    } else {
        Some(trimmed_caption.to_string())
    };

    let import_res = import_screenshot(screenshots_dir, game_id, &tmp_path, caption_opt)
        .map_err(|e| format!("failed to import souvenir screenshot: {e}"));

    let _ = fs::remove_file(&tmp_path);
    import_res
}

#[cfg(target_os = "macos")]
fn capture_screen_to_png(dest: &Path) -> Result<(), String> {
    let status = std::process::Command::new("screencapture")
        .args(["-x", "-t", "png"])
        .arg(dest)
        .status()
        .map_err(|e| format!("failed to run screencapture: {e}"))?;
    if !status.success() {
        return Err(format!("screencapture exited with status {status}"));
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn capture_screen_to_png(dest: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let escaped = dest.to_string_lossy().replace('\'', "''");
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms; \
         Add-Type -AssemblyName System.Drawing; \
         $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds; \
         $bmp = New-Object System.Drawing.Bitmap($b.Width, $b.Height); \
         $g = [System.Drawing.Graphics]::FromImage($bmp); \
         $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size); \
         $bmp.Save('{escaped}', [System.Drawing.Imaging.ImageFormat]::Png); \
         $g.Dispose(); \
         $bmp.Dispose();"
    );

    let status = std::process::Command::new("powershell")
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            &script,
        ])
        .status()
        .map_err(|e| format!("failed to launch powershell screenshot capture: {e}"))?;
    if !status.success() {
        return Err(format!(
            "powershell screenshot capture exited with status {status}"
        ));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn capture_screen_to_png(dest: &Path) -> Result<(), String> {
    let dest_os = dest.as_os_str();
    let attempts: [(&str, Vec<&std::ffi::OsStr>); 3] = [
        ("grim", vec![dest_os]),
        ("scrot", vec![dest_os]),
        ("gnome-screenshot", vec![std::ffi::OsStr::new("-f"), dest_os]),
    ];

    for (program, args) in attempts {
        if let Ok(status) = std::process::Command::new(program).args(&args).status()
            && status.success()
        {
            return Ok(());
        }
    }

    Err("no supported Linux screenshot utility succeeded (tried grim, scrot, gnome-screenshot)".to_string())
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn capture_screen_to_png(_dest: &Path) -> Result<(), String> {
    Err("native souvenir screenshot capture is unsupported on this operating system".to_string())
}
