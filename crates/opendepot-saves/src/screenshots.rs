use crate::saves::{SavesError, atomic_write_file, is_safe_single_filename, validate_game_id};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

const INDEX_FILENAME: &str = "index.json";
const MAX_SCREENSHOT_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScreenshotEntry {
    pub id: String,
    pub game_id: String,
    pub file_path: String,
    pub filename: String,
    pub captured_at: DateTime<Utc>,
    pub size_bytes: u64,
    #[serde(default)]
    pub caption: Option<String>,
}

fn normalized_image_extension(path: &Path) -> Option<String> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "avif" => Some(ext),
        _ => None,
    }
}

fn read_game_index(game_dir: &Path) -> Result<Vec<ScreenshotEntry>, SavesError> {
    let index_path = game_dir.join(INDEX_FILENAME);
    if !index_path.is_file() {
        return Ok(Vec::new());
    }
    let raw = fs::read(&index_path)?;
    let entries: Vec<ScreenshotEntry> = serde_json::from_slice(&raw)?;
    Ok(entries)
}

fn write_game_index(game_dir: &Path, entries: &[ScreenshotEntry]) -> Result<(), SavesError> {
    fs::create_dir_all(game_dir)?;
    let index_path = game_dir.join(INDEX_FILENAME);
    atomic_write_file(&index_path, &serde_json::to_vec_pretty(entries)?)?;
    Ok(())
}

fn sort_screenshots_newest_first(entries: &mut [ScreenshotEntry]) {
    entries.sort_by(|a, b| {
        b.captured_at
            .cmp(&a.captured_at)
            .then_with(|| b.id.cmp(&a.id))
    });
}

fn build_screenshot_entry(
    game_dir: &Path,
    game_id: &str,
    source_path: &Path,
    bytes: &[u8],
    ext: &str,
    caption: Option<String>,
) -> Result<ScreenshotEntry, SavesError> {
    let hash = blake3::hash(bytes).to_hex().to_string();
    let id = hash[..16].to_string();
    let filename = format!("{id}.{ext}");
    let dest_path = game_dir.join(&filename);

    fs::create_dir_all(game_dir)?;
    atomic_write_file(&dest_path, bytes)?;

    let captured_at = fs::symlink_metadata(source_path)
        .ok()
        .and_then(|m| m.modified().ok())
        .map(DateTime::<Utc>::from)
        .unwrap_or_else(Utc::now);

    Ok(ScreenshotEntry {
        id,
        game_id: game_id.to_string(),
        file_path: dest_path.to_string_lossy().into_owned(),
        filename,
        captured_at,
        size_bytes: bytes.len() as u64,
        caption,
    })
}

pub fn import_screenshot(
    gallery_root: &Path,
    game_id: &str,
    source_path: &Path,
    caption: Option<String>,
) -> Result<ScreenshotEntry, SavesError> {
    validate_game_id(game_id)?;

    let src_meta = fs::symlink_metadata(source_path)?;
    if src_meta.file_type().is_symlink() {
        return Err(SavesError::SymlinkRejected(
            source_path.display().to_string(),
        ));
    }
    if !src_meta.is_file() {
        return Err(SavesError::InvalidDirectory(
            source_path.display().to_string(),
        ));
    }
    if src_meta.len() > MAX_SCREENSHOT_BYTES {
        return Err(SavesError::ArchiveTooLarge {
            limit_bytes: MAX_SCREENSHOT_BYTES,
        });
    }

    let ext = normalized_image_extension(source_path)
        .ok_or_else(|| SavesError::UnsupportedImageFormat(source_path.display().to_string()))?;

    let bytes = fs::read(source_path)?;
    let hash = blake3::hash(&bytes).to_hex().to_string();
    let id = hash[..16].to_string();

    let game_dir = gallery_root.join(game_id);
    let mut entries = read_game_index(&game_dir)?;

    if let Some(existing) = entries.iter_mut().find(|e| e.id == id) {
        if caption.is_some() {
            existing.caption = caption;
        }
        let result = existing.clone();
        write_game_index(&game_dir, &entries)?;
        return Ok(result);
    }

    let entry = build_screenshot_entry(&game_dir, game_id, source_path, &bytes, &ext, caption)?;
    entries.push(entry.clone());
    sort_screenshots_newest_first(&mut entries);
    write_game_index(&game_dir, &entries)?;

    Ok(entry)
}

pub fn list_screenshots(
    gallery_root: &Path,
    game_id: Option<&str>,
) -> Result<Vec<ScreenshotEntry>, SavesError> {
    if let Some(gid) = game_id {
        validate_game_id(gid)?;
        let game_dir = gallery_root.join(gid);
        let mut entries = read_game_index(&game_dir)?;
        sort_screenshots_newest_first(&mut entries);
        return Ok(entries);
    }

    if !gallery_root.exists() {
        return Ok(Vec::new());
    }

    let mut all_entries = Vec::new();
    for dir_entry in fs::read_dir(gallery_root)? {
        let dir_entry = dir_entry?;
        let file_type = dir_entry.file_type()?;
        if file_type.is_symlink() || !file_type.is_dir() {
            continue;
        }
        let path = dir_entry.path();
        let mut entries = read_game_index(&path)?;
        all_entries.append(&mut entries);
    }

    sort_screenshots_newest_first(&mut all_entries);
    Ok(all_entries)
}

pub fn delete_screenshot(
    gallery_root: &Path,
    game_id: &str,
    screenshot_id: &str,
) -> Result<(), SavesError> {
    validate_game_id(game_id)?;
    let game_dir = gallery_root.join(game_id);
    let mut entries = read_game_index(&game_dir)?;

    let Some(pos) = entries.iter().position(|e| e.id == screenshot_id) else {
        return Err(SavesError::ScreenshotNotFound(screenshot_id.to_string()));
    };

    let removed = entries.remove(pos);
    if removed.filename != INDEX_FILENAME && is_safe_single_filename(&removed.filename) {
        let image_path = game_dir.join(&removed.filename);
        if let Ok(meta) = fs::symlink_metadata(&image_path)
            && !meta.file_type().is_symlink()
            && meta.is_file()
        {
            fs::remove_file(&image_path)?;
        }
    }

    write_game_index(&game_dir, &entries)?;
    Ok(())
}

pub fn scan_and_import_folder(
    gallery_root: &Path,
    game_id: &str,
    source_folder: &Path,
) -> Result<Vec<ScreenshotEntry>, SavesError> {
    validate_game_id(game_id)?;

    let folder_meta = fs::symlink_metadata(source_folder)
        .map_err(|_| SavesError::InvalidDirectory(source_folder.display().to_string()))?;
    if folder_meta.file_type().is_symlink() {
        return Err(SavesError::SymlinkRejected(
            source_folder.display().to_string(),
        ));
    }
    if !folder_meta.is_dir() {
        return Err(SavesError::InvalidDirectory(
            source_folder.display().to_string(),
        ));
    }

    let game_dir = gallery_root.join(game_id);
    let mut entries = read_game_index(&game_dir)?;
    let mut known_ids: HashSet<String> = entries.iter().map(|e| e.id.clone()).collect();

    let mut image_paths: Vec<(PathBuf, String)> = Vec::new();
    for entry in WalkDir::new(source_folder).follow_links(false) {
        let entry = entry?;
        if entry.path_is_symlink() || !entry.file_type().is_file() {
            continue;
        }
        if entry.metadata()?.len() > MAX_SCREENSHOT_BYTES {
            continue;
        }
        if let Some(ext) = normalized_image_extension(entry.path()) {
            image_paths.push((entry.path().to_path_buf(), ext));
        }
    }
    image_paths.sort_by(|a, b| a.0.cmp(&b.0));

    let mut newly_imported = Vec::new();
    for (path, ext) in image_paths {
        let bytes = fs::read(&path)?;
        let hash = blake3::hash(&bytes).to_hex().to_string();
        let id = hash[..16].to_string();
        if !known_ids.insert(id) {
            continue;
        }
        let imported = build_screenshot_entry(&game_dir, game_id, &path, &bytes, &ext, None)?;
        entries.push(imported.clone());
        newly_imported.push(imported);
    }

    if !newly_imported.is_empty() {
        sort_screenshots_newest_first(&mut entries);
        write_game_index(&game_dir, &entries)?;
    }

    Ok(newly_imported)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn import_list_and_delete_screenshots() {
        let dir = tempdir().unwrap();
        let gallery = dir.path().join("gallery");
        let src = dir.path().join("captures");
        fs::create_dir_all(&src).unwrap();

        let img1 = src.join("boss_fight.png");
        let img2 = src.join("ending.jpg");
        fs::write(&img1, b"fake-png-bytes-1").unwrap();
        fs::write(&img2, b"fake-jpg-bytes-2").unwrap();

        let e1 = import_screenshot(
            &gallery,
            "hollow-knight",
            &img1,
            Some("Defeated Radiance".to_string()),
        )
        .unwrap();
        let e2 = import_screenshot(&gallery, "hollow-knight", &img2, None).unwrap();

        assert_eq!(e1.game_id, "hollow-knight");
        assert_eq!(e1.caption.as_deref(), Some("Defeated Radiance"));
        assert_eq!(e1.size_bytes, 16);
        assert!(Path::new(&e1.file_path).is_file());
        assert!(Path::new(&e2.file_path).is_file());

        let list = list_screenshots(&gallery, Some("hollow-knight")).unwrap();
        assert_eq!(list.len(), 2);

        let all = list_screenshots(&gallery, None).unwrap();
        assert_eq!(all.len(), 2);

        delete_screenshot(&gallery, "hollow-knight", &e1.id).unwrap();
        assert!(!Path::new(&e1.file_path).exists());

        let after_delete = list_screenshots(&gallery, Some("hollow-knight")).unwrap();
        assert_eq!(after_delete.len(), 1);
        assert_eq!(after_delete[0].id, e2.id);

        let missing = delete_screenshot(&gallery, "hollow-knight", &e1.id).unwrap_err();
        assert!(matches!(missing, SavesError::ScreenshotNotFound(_)));
    }

    #[test]
    fn import_rejects_unsupported_extension() {
        let dir = tempdir().unwrap();
        let gallery = dir.path().join("gallery");
        let bad_file = dir.path().join("notes.txt");
        fs::write(&bad_file, b"not an image").unwrap();

        let err = import_screenshot(&gallery, "celeste", &bad_file, None).unwrap_err();
        assert!(matches!(err, SavesError::UnsupportedImageFormat(_)));
    }

    #[test]
    fn scan_and_import_folder_is_idempotent_and_ignores_non_images() {
        let dir = tempdir().unwrap();
        let gallery = dir.path().join("gallery");
        let folder = dir.path().join("game_shots");
        fs::create_dir_all(folder.join("nested")).unwrap();

        fs::write(folder.join("shot1.PNG"), b"image-one").unwrap();
        fs::write(folder.join("nested/shot2.webp"), b"image-two").unwrap();
        fs::write(folder.join("readme.txt"), b"ignore me").unwrap();

        let first = scan_and_import_folder(&gallery, "hades", &folder).unwrap();
        assert_eq!(first.len(), 2);

        let second = scan_and_import_folder(&gallery, "hades", &folder).unwrap();
        assert!(second.is_empty());

        let listed = list_screenshots(&gallery, Some("hades")).unwrap();
        assert_eq!(listed.len(), 2);
    }

    #[test]
    fn screenshots_reject_unsafe_game_id_and_tampered_index_filename() {
        let dir = tempdir().unwrap();
        let gallery = dir.path().join("gallery");
        let img = dir.path().join("shot.png");
        fs::write(&img, b"png-bytes").unwrap();

        assert!(matches!(
            import_screenshot(&gallery, "../escape", &img, None).unwrap_err(),
            SavesError::InvalidGameId(_)
        ));
        assert!(matches!(
            list_screenshots(&gallery, Some("CON")).unwrap_err(),
            SavesError::InvalidGameId(_)
        ));

        let game_dir = gallery.join("safe-game");
        fs::create_dir_all(&game_dir).unwrap();
        let victim = dir.path().join("victim.png");
        fs::write(&victim, b"do-not-delete").unwrap();

        let tampered = vec![ScreenshotEntry {
            id: "bad-id".to_string(),
            game_id: "safe-game".to_string(),
            file_path: victim.to_string_lossy().into_owned(),
            filename: "../victim.png".to_string(),
            captured_at: Utc::now(),
            size_bytes: 13,
            caption: None,
        }];
        write_game_index(&game_dir, &tampered).unwrap();

        delete_screenshot(&gallery, "safe-game", "bad-id").unwrap();
        assert!(victim.exists());
    }
}
