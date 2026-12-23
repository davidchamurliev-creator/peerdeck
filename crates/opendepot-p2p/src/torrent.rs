use std::path::Path;

use librqbit::spawn_utils::BlockingSpawner;
use librqbit::{CreateTorrentOptions, create_torrent};

use crate::error::P2pError;
use crate::types::{CreatedTorrent, TorrentFileEntry};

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

const LANGUAGE_FULL_NAMES: &[(&str, &[&str])] = &[
    ("brazilian", &["brazilian", "brazil"]),
    ("english", &["english"]),
    ("french", &["french", "francais"]),
    ("german", &["german", "deutsch"]),
    ("spanish", &["spanish", "espanol", "castilian", "mexican", "latam"]),
    ("italian", &["italian", "italiano"]),
    ("japanese", &["japanese"]),
    ("chinese", &["chinese", "mandarin", "cantonese"]),
    ("korean", &["korean"]),
    ("polish", &["polish", "polski"]),
    ("portuguese", &["portuguese", "portugues"]),
    ("turkish", &["turkish", "turkce"]),
    ("arabic", &["arabic"]),
    ("russian", &["russian"]),
    ("dutch", &["dutch"]),
    ("czech", &["czech"]),
    ("hungarian", &["hungarian"]),
    ("swedish", &["swedish"]),
    ("thai", &["thai"]),
    ("ukrainian", &["ukrainian"]),
    ("vietnamese", &["vietnamese"]),
];

const LANGUAGE_SHORT_CODES: &[(&str, &[&str])] = &[
    ("brazilian", &["ptbr", "br"]),
    ("english", &["en", "eng", "enus", "engb"]),
    ("french", &["fr", "fra", "fre"]),
    ("german", &["de", "ger", "deu"]),
    ("spanish", &["es", "spa", "esp", "esmx", "esla", "eses"]),
    ("italian", &["it", "ita"]),
    ("japanese", &["ja", "jp", "jpn", "jap"]),
    ("chinese", &["zh", "cn", "chs", "cht", "chi", "zho", "zhcn", "zhtw"]),
    ("korean", &["ko", "kr", "kor"]),
    ("polish", &["pl", "pol"]),
    ("portuguese", &["pt", "por", "ptpt"]),
    ("turkish", &["tr", "tur"]),
    ("arabic", &["ar", "ara"]),
    ("russian", &["ru", "rus"]),
    ("dutch", &["nl", "nld", "dut"]),
    ("czech", &["cs", "cz", "ces"]),
    ("hungarian", &["hu", "hun"]),
    ("swedish", &["sv", "swe"]),
    ("thai", &["th", "tha"]),
    ("ukrainian", &["uk", "ua", "ukr"]),
    ("vietnamese", &["vi", "vie"]),
];

const OPTIONAL_DIR_NAMES: &[&str] = &[
    "optional",
    "optional files",
    "optional content",
    "optional videos",
    "optional languages",
    "optional voiceovers",
    "selective",
    "selective download",
    "selective files",
    "selective languages",
    "bonus",
    "bonus content",
    "bonus soundtrack",
    "bonus tracks",
    "bonus artbook",
    "bonus videos",
    "extras",
    "extra",
    "extra content",
    "soundtrack",
    "original soundtrack",
    "digital soundtrack",
    "ost",
    "artbook",
    "digital artbook",
    "art book",
    "wallpapers",
    "wallpaper",
    "languages",
    "language packs",
    "voiceovers",
    "voiceover",
    "voice packs",
    "voices",
    "speech",
];

const REPACK_ARCHIVE_EXTENSIONS: &[&str] = &[
    "bin", "doi", "arc", "xtool", "rar", "7z", "zip", "cab",
];

const LANG_PACK_QUALIFIERS: &[&str] = &[
    "vo",
    "voice",
    "voices",
    "voiceover",
    "voiceovers",
    "speech",
    "audio",
    "lang",
    "language",
    "languages",
    "sub",
    "subs",
    "subtitle",
    "subtitles",
    "text",
    "loc",
    "pack",
    "selective",
    "optional",
    "fg",
    "dodi",
    "latin",
    "simplified",
    "traditional",
];

fn tokenize_ascii_lower(input: &str) -> Vec<String> {
    input
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(|part| part.to_ascii_lowercase())
        .collect()
}

fn normalize_dir_label(segment: &str) -> String {
    tokenize_ascii_lower(segment).join(" ")
}

fn canonicalize_language(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    let compact: String = trimmed
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    if compact == "ptbr" || compact == "brazilianportuguese" {
        return "brazilian".to_string();
    }
    if compact == "esmx" || compact == "esla" || compact == "latinspanish" {
        return "spanish".to_string();
    }
    if compact == "zhcn"
        || compact == "zhtw"
        || compact == "simplifiedchinese"
        || compact == "traditionalchinese"
    {
        return "chinese".to_string();
    }
    for (canonical, aliases) in LANGUAGE_FULL_NAMES {
        if aliases.iter().any(|alias| *alias == trimmed || *alias == compact) {
            return (*canonical).to_string();
        }
    }
    for (canonical, aliases) in LANGUAGE_SHORT_CODES {
        if aliases.iter().any(|alias| *alias == trimmed || *alias == compact) {
            return (*canonical).to_string();
        }
    }
    trimmed
}

fn detect_language_in_tokens(tokens: &[String], allow_short_codes: bool) -> Option<String> {
    for idx in 0..tokens.len() {
        if tokens[idx] == "pt" && tokens.get(idx + 1).is_some_and(|next| next == "br") {
            return Some("brazilian".to_string());
        }
        if tokens[idx] == "es"
            && tokens
                .get(idx + 1)
                .is_some_and(|next| next == "mx" || next == "la" || next == "es")
        {
            return Some("spanish".to_string());
        }
        if tokens[idx] == "zh"
            && tokens
                .get(idx + 1)
                .is_some_and(|next| next == "cn" || next == "tw")
        {
            return Some("chinese".to_string());
        }
    }

    for (canonical, aliases) in LANGUAGE_FULL_NAMES {
        if tokens
            .iter()
            .any(|tok| aliases.iter().any(|alias| tok == alias))
        {
            return Some((*canonical).to_string());
        }
    }

    if allow_short_codes {
        for (canonical, aliases) in LANGUAGE_SHORT_CODES {
            if tokens
                .iter()
                .any(|tok| aliases.iter().any(|alias| tok == alias))
            {
                return Some((*canonical).to_string());
            }
        }
    }

    None
}

fn is_optional_dir_segment(segment: &str) -> bool {
    let label = normalize_dir_label(segment);
    if label.is_empty() {
        return false;
    }
    if OPTIONAL_DIR_NAMES.iter().any(|known| *known == label) {
        return true;
    }
    label.starts_with("optional ")
        || label.starts_with("selective ")
        || label.starts_with("bonus ")
}

fn is_bonus_media_dir_segment(segment: &str) -> bool {
    let label = normalize_dir_label(segment);
    matches!(
        label.as_str(),
        "bonus"
            | "bonus content"
            | "bonus soundtrack"
            | "bonus tracks"
            | "bonus artbook"
            | "bonus videos"
            | "extras"
            | "extra"
            | "extra content"
            | "soundtrack"
            | "original soundtrack"
            | "digital soundtrack"
            | "ost"
            | "artbook"
            | "digital artbook"
            | "art book"
            | "wallpapers"
            | "wallpaper"
            | "optional videos"
    ) || label.starts_with("bonus ")
}

fn has_bonus_media_tokens(tokens: &[String]) -> bool {
    let has_token = |needle: &str| tokens.iter().any(|t| t == needle);
    if has_token("soundtrack")
        || has_token("ost")
        || has_token("artbook")
        || has_token("bonus")
        || has_token("wallpaper")
        || has_token("wallpapers")
        || has_token("commentary")
        || has_token("credits")
        || has_token("extras")
    {
        return true;
    }
    let has_video = has_token("video") || has_token("videos") || has_token("cutscenes");
    if has_video
        && (has_token("4k")
            || has_token("hq")
            || has_token("lossless")
            || has_token("attract")
            || has_token("unused")
            || has_token("demo")
            || has_token("recap"))
    {
        return true;
    }
    let has_textures = has_token("textures") || has_token("texture");
    if has_textures
        && (has_token("4k")
            || has_token("hd")
            || has_token("uhd")
            || has_token("ultra")
            || has_token("high")
            || has_token("highres"))
    {
        return true;
    }
    has_token("making") && has_token("of")
}

fn has_bonus_media_path(path: &str) -> bool {
    let segments: Vec<&str> = path
        .split(['/', '\\'])
        .filter(|s| !s.is_empty())
        .collect();
    let Some((file_name, dir_segments)) = segments.split_last() else {
        return false;
    };
    if dir_segments.iter().any(|seg| is_bonus_media_dir_segment(seg)) {
        return true;
    }
    let stem = file_name
        .rsplit_once('.')
        .map(|(s, _)| s)
        .unwrap_or(file_name);
    let stem_tokens = tokenize_ascii_lower(stem);
    has_bonus_media_tokens(&stem_tokens)
}

fn is_standalone_language_archive(stem_tokens: &[String], ext: &str) -> bool {
    if !REPACK_ARCHIVE_EXTENSIONS.contains(&ext) || stem_tokens.is_empty() {
        return false;
    }
    if detect_language_in_tokens(stem_tokens, false).is_none() {
        return false;
    }
    stem_tokens.iter().all(|tok| {
        tok.bytes().all(|b| b.is_ascii_digit())
            || LANG_PACK_QUALIFIERS.contains(&tok.as_str())
            || LANGUAGE_FULL_NAMES
                .iter()
                .any(|(_, aliases)| aliases.contains(&tok.as_str()))
            || LANGUAGE_SHORT_CODES
                .iter()
                .any(|(_, aliases)| aliases.contains(&tok.as_str()))
    })
}

fn language_matches_keep(detected_language: &str, keep_languages: &[&str]) -> bool {
    let normalized_detected = canonicalize_language(detected_language);
    keep_languages
        .iter()
        .any(|keep| canonicalize_language(keep) == normalized_detected)
}

pub fn classify_repack_file(path: &str, keep_languages: &[&str]) -> (bool, Option<String>, bool) {
    let segments: Vec<&str> = path
        .split(['/', '\\'])
        .filter(|s| !s.is_empty())
        .collect();
    let Some((file_name, dir_segments)) = segments.split_last() else {
        return (false, None, true);
    };

    let lower_name = file_name.to_ascii_lowercase();
    let (stem, ext) = lower_name
        .rsplit_once('.')
        .unwrap_or((lower_name.as_str(), ""));
    let stem_tokens = tokenize_ascii_lower(stem);

    let explicit_optional_name = lower_name.starts_with("fg-selective-")
        || lower_name.starts_with("fg_selective_")
        || lower_name.starts_with("fg-optional-")
        || lower_name.starts_with("fg_optional_")
        || lower_name.starts_with("selective-")
        || lower_name.starts_with("selective_")
        || lower_name.starts_with("selective ")
        || lower_name.starts_with("optional-")
        || lower_name.starts_with("optional_")
        || lower_name.starts_with("optional ")
        || stem_tokens.iter().any(|t| t == "selective" || t == "optional");

    let in_optional_dir = dir_segments.iter().any(|seg| is_optional_dir_segment(seg));
    let bonus_media_file =
        REPACK_ARCHIVE_EXTENSIONS.contains(&ext) && has_bonus_media_tokens(&stem_tokens);
    let standalone_lang_archive = is_standalone_language_archive(&stem_tokens, ext);

    let is_optional_repack =
        explicit_optional_name || in_optional_dir || bonus_media_file || standalone_lang_archive;

    if !is_optional_repack {
        return (false, None, true);
    }

    let is_bonus_media = has_bonus_media_tokens(&stem_tokens)
        || dir_segments.iter().any(|seg| is_bonus_media_dir_segment(seg));

    let allow_short = explicit_optional_name || in_optional_dir;
    let detected_language = detect_language_in_tokens(&stem_tokens, allow_short).or_else(|| {
        dir_segments
            .iter()
            .rev()
            .filter(|seg| is_optional_dir_segment(seg))
            .find_map(|seg| detect_language_in_tokens(&tokenize_ascii_lower(seg), false))
    });

    let recommended_selected = if is_bonus_media {
        false
    } else if let Some(ref lang) = detected_language {
        language_matches_keep(lang, keep_languages)
    } else {
        false
    };

    (true, detected_language, recommended_selected)
}

pub fn select_smart_repack_indices(
    files: &[TorrentFileEntry],
    keep_languages: &[&str],
) -> Vec<usize> {
    if files.is_empty() {
        return Vec::new();
    }
    let selected: Vec<usize> = files
        .iter()
        .filter(|entry| {
            if !entry.is_optional_repack {
                return true;
            }
            if has_bonus_media_path(&entry.path) {
                return false;
            }
            match entry.detected_language.as_deref() {
                Some(lang) => language_matches_keep(lang, keep_languages),
                None => false,
            }
        })
        .map(|entry| entry.index)
        .collect();

    if selected.is_empty() {
        files.iter().map(|entry| entry.index).collect()
    } else {
        selected
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_required_and_fitgirl_repack_files() {
        assert_eq!(
            classify_repack_file("Cyberpunk 2077 [FitGirl Repack]/setup.exe", &["english"]),
            (false, None, true)
        );
        assert_eq!(
            classify_repack_file("Cyberpunk 2077 [FitGirl Repack]/fg-01.bin", &["english"]),
            (false, None, true)
        );
        assert_eq!(
            classify_repack_file(
                "Russian Fishing 4 [FitGirl Repack]/fg-02.bin",
                &["english"]
            ),
            (false, None, true)
        );
        assert_eq!(
            classify_repack_file("Game [Bonus Edition]/data1.doi", &["english"]),
            (false, None, true)
        );

        assert_eq!(
            classify_repack_file(
                "Cyberpunk 2077/fg-selective-english.bin",
                &["english"]
            ),
            (true, Some("english".to_string()), true)
        );
        assert_eq!(
            classify_repack_file(
                "Cyberpunk 2077/fg-selective-french.bin",
                &["english"]
            ),
            (true, Some("french".to_string()), false)
        );
        assert_eq!(
            classify_repack_file(
                "Cyberpunk 2077/fg-selective-brazilian.bin",
                &["english", "pt-br"]
            ),
            (true, Some("brazilian".to_string()), true)
        );
        assert_eq!(
            classify_repack_file(
                "Cyberpunk 2077/fg-selective-latin-spanish.bin",
                &["es"]
            ),
            (true, Some("spanish".to_string()), true)
        );
        assert_eq!(
            classify_repack_file(
                "Cyberpunk 2077/fg-optional-japanese.bin",
                &["english", "japanese"]
            ),
            (true, Some("japanese".to_string()), true)
        );
        assert_eq!(
            classify_repack_file(
                "Cyberpunk 2077/fg-optional-bonus-soundtrack.bin",
                &["english"]
            ),
            (true, None, false)
        );
        assert_eq!(
            classify_repack_file("Cyberpunk 2077/fg-optional-artbook.bin", &["english"]),
            (true, None, false)
        );
        assert_eq!(
            classify_repack_file("Cyberpunk 2077/fg-optional-credits.bin", &["english"]),
            (true, None, false)
        );
        assert_eq!(
            classify_repack_file("Cyberpunk 2077/fg-optional-4k-videos.bin", &["english"]),
            (true, None, false)
        );
    }

    #[test]
    fn classifies_dodi_language_packs_and_optional_directories() {
        assert_eq!(
            classify_repack_file("Game [DODI Repack]/selective-german.doi", &["english"]),
            (true, Some("german".to_string()), false)
        );
        assert_eq!(
            classify_repack_file("Game [DODI Repack]/optional-soundtrack.bin", &["english"]),
            (true, None, false)
        );
        assert_eq!(
            classify_repack_file("Game [DODI Repack]/russian.doi", &["english", "ru"]),
            (true, Some("russian".to_string()), true)
        );
        assert_eq!(
            classify_repack_file("Game [DODI Repack]/italian.doi", &["english"]),
            (true, Some("italian".to_string()), false)
        );
        assert_eq!(
            classify_repack_file("Game [DODI Repack]/korean.bin", &["english"]),
            (true, Some("korean".to_string()), false)
        );
        assert_eq!(
            classify_repack_file("Game [DODI Repack]/chinese.doi", &["chinese"]),
            (true, Some("chinese".to_string()), true)
        );
        assert_eq!(
            classify_repack_file("Game [DODI Repack]/polish-voice.bin", &["english"]),
            (true, Some("polish".to_string()), false)
        );
        assert_eq!(
            classify_repack_file("Game [DODI Repack]/portuguese.doi", &["portuguese"]),
            (true, Some("portuguese".to_string()), true)
        );
        assert_eq!(
            classify_repack_file("Game [DODI Repack]/turkish_vo.doi", &["english"]),
            (true, Some("turkish".to_string()), false)
        );
        assert_eq!(
            classify_repack_file("Game [DODI Repack]/arabic.doi", &["arabic"]),
            (true, Some("arabic".to_string()), true)
        );
        assert_eq!(
            classify_repack_file("Game/Bonus Soundtrack/01_main_theme.mp3", &["english"]),
            (true, None, false)
        );
        assert_eq!(
            classify_repack_file("Game/Artbook/digital_artbook.pdf", &["english"]),
            (true, None, false)
        );
        assert_eq!(
            classify_repack_file("Game/Optional/4K_Videos.bin", &["english"]),
            (true, None, false)
        );
    }

    #[test]
    fn selects_smart_repack_indices_and_falls_back_when_all_filtered() {
        let paths = [
            "Game/setup.exe",
            "Game/fg-01.bin",
            "Game/fg-selective-english.bin",
            "Game/fg-selective-french.bin",
            "Game/fg-selective-russian.bin",
            "Game/fg-optional-4k-videos.bin",
            "Game/fg-optional-bonus-soundtrack.bin",
        ];
        let entries: Vec<TorrentFileEntry> = paths
            .iter()
            .enumerate()
            .map(|(index, path)| {
                let (is_optional_repack, detected_language, recommended_selected) =
                    classify_repack_file(path, &["english"]);
                TorrentFileEntry {
                    index,
                    path: (*path).to_string(),
                    size_bytes: 1024,
                    is_optional_repack,
                    detected_language,
                    recommended_selected,
                }
            })
            .collect();

        assert_eq!(select_smart_repack_indices(&entries, &["english"]), vec![0, 1, 2]);
        assert_eq!(
            select_smart_repack_indices(&entries, &["english", "russian"]),
            vec![0, 1, 2, 4]
        );
        assert_eq!(select_smart_repack_indices(&entries, &["fr"]), vec![0, 1, 3]);

        let all_optional = vec![
            TorrentFileEntry {
                index: 0,
                path: "Game/fg-selective-french.bin".to_string(),
                size_bytes: 512,
                is_optional_repack: true,
                detected_language: Some("french".to_string()),
                recommended_selected: false,
            },
            TorrentFileEntry {
                index: 1,
                path: "Game/fg-optional-4k-videos.bin".to_string(),
                size_bytes: 512,
                is_optional_repack: true,
                detected_language: None,
                recommended_selected: false,
            },
        ];
        assert_eq!(
            select_smart_repack_indices(&all_optional, &["english"]),
            vec![0, 1]
        );
    }
}
