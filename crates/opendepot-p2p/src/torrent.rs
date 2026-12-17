use std::path::Path;

use librqbit::spawn_utils::BlockingSpawner;
use librqbit::{CreateTorrentOptions, create_torrent};

use crate::error::P2pError;
use crate::types::CreatedTorrent;

const DEFAULT_PIECE_LENGTH: u32 = 2 * 1024 * 1024;
const MAX_FALLBACK_PIECE_LENGTH: u32 = 16 * 1024 * 1024;

fn compute_path_total_size(path: &Path) -> Result<u64, P2pError> {
    let metadata = std::fs::metadata(path)?;
    if metadata.is_file() {
        return Ok(metadata.len());
    }
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            if file_type.is_dir() {
                stack.push(entry.path());
            } else if file_type.is_file() {
                total = total.saturating_add(entry.metadata()?.len());
            }
        }
    }
    Ok(total)
}

fn select_safe_piece_length(total_size: u64) -> Option<u32> {
    if total_size == 0 || !total_size.is_multiple_of(DEFAULT_PIECE_LENGTH as u64) {
        return None;
    }
    let mut candidate = DEFAULT_PIECE_LENGTH.saturating_mul(2);
    while candidate <= MAX_FALLBACK_PIECE_LENGTH {
        if !total_size.is_multiple_of(candidate as u64) {
            return Some(candidate);
        }
        candidate = candidate.saturating_mul(2);
    }
    Some(DEFAULT_PIECE_LENGTH + 16384)
}

fn percent_encode_query_value(input: &str) -> String {
    let mut encoded = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push('%');
            let hi = (byte >> 4) & 0x0f;
            let lo = byte & 0x0f;
            encoded.push(char::from_digit(hi as u32, 16).unwrap_or('0').to_ascii_uppercase());
            encoded.push(char::from_digit(lo as u32, 16).unwrap_or('0').to_ascii_uppercase());
        }
    }
    encoded
}

pub async fn create_torrent_from_path(
    path: &Path,
    name: Option<&str>,
    web_seeds: &[String],
) -> Result<CreatedTorrent, P2pError> {
    if !path.exists() {
        return Err(P2pError::InvalidPath(format!(
            "path does not exist: {}",
            path.display()
        )));
    }

    let path_for_size = path.to_path_buf();
    let expected_size = tokio::task::spawn_blocking(move || compute_path_total_size(&path_for_size))
        .await
        .map_err(|e| P2pError::TorrentCreation(e.to_string()))??;
    let piece_length = select_safe_piece_length(expected_size);

    let options = CreateTorrentOptions {
        name,
        trackers: Vec::new(),
        piece_length,
    };

    let spawner = BlockingSpawner::new(1);
    let created = create_torrent(path, options, &spawner)
        .await
        .map_err(|e| P2pError::TorrentCreation(e.to_string()))?;

    let infohash_v1 = created.info_hash().as_string();
    let torrent_bytes = created
        .as_bytes()
        .map_err(|e| P2pError::TorrentCreation(e.to_string()))?
        .to_vec();

    let total_size_bytes = if let Some(len) = created.meta.info.data.length {
        len
    } else if let Some(files) = &created.meta.info.data.files {
        files.iter().map(|f| f.length).sum()
    } else {
        0
    };

    let mut magnet_uri = created.as_magnet().to_string();
    if let Some(display_name) = name
        && !display_name.is_empty()
    {
        magnet_uri.push_str("&dn=");
        magnet_uri.push_str(&percent_encode_query_value(display_name));
    }
    for seed in web_seeds {
        if !seed.is_empty() {
            magnet_uri.push_str("&ws=");
            magnet_uri.push_str(&percent_encode_query_value(seed));
        }
    }

    Ok(CreatedTorrent {
        infohash_v1,
        torrent_bytes,
        magnet_uri,
        total_size_bytes,
    })
}
