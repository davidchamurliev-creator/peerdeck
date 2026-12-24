use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use flate2::read::GzDecoder;
use opendepot_store::{
    CachedGameMetadata, ExternalDownloadRecord, Store, clean_release_title, normalize_game_title,
    parse_human_file_size,
};
use opendepot_trust::sha256_bytes;
use reqwest::header::{ACCEPT, ACCEPT_ENCODING, CONTENT_ENCODING, HeaderMap, HeaderValue};
use reqwest::redirect::Policy;
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::metadata::{
    ArtworkCandidate, SafePublicDnsResolver, is_disallowed_ip, search_artwork_candidates,
    validate_artwork_url,
};
use crate::models::{GameCompletionTimeView, GameNewsItemView, HydratedMetadataView};

pub const MAX_EXTERNAL_JSON_BYTES: usize = 200 * 1024 * 1024;
pub const MAX_LOCAL_JSON_BYTES: usize = 200 * 1024 * 1024;
const MAX_EXTERNAL_ENTRIES: usize = 250_000;
const MAX_HYDRATE_BATCH: usize = 12;
const MAX_HYDRATE_SCAN: usize = 200;
const MAX_HYDRATE_CONCURRENCY: usize = 4;
const MAX_STEAM_APPDETAILS_BYTES: usize = 4 * 1024 * 1024;
const MAX_STEAM_APPREVIEWS_BYTES: usize = 512 * 1024;
const MAX_STEAM_NEWS_BYTES: usize = 256 * 1024;
const MAX_STEAMSPY_BYTES: usize = 128 * 1024;
const MAX_PROTONDB_BYTES: usize = 32 * 1024;
const MAX_STEAM_SCREENSHOTS: usize = 8;
const MAX_REQUIREMENTS_CHARS: usize = 600;
const MAX_STEAM_NEWS_CONTENT_CHARS: usize = 420;
const MAX_STEAM_NEWS_CACHE_ENTRIES: usize = 200;
const STEAM_NEWS_CACHE_TTL: Duration = Duration::from_secs(30 * 60);
const MAX_COMPLETION_TIME_CACHE_ENTRIES: usize = 256;
const COMPLETION_TIME_CACHE_TTL: Duration = Duration::from_secs(24 * 3600);
const USER_AGENT: &str = "PeerDeck/0.1";
const EXTERNAL_SOURCE_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

type SteamNewsCacheMap = HashMap<u64, (Instant, Vec<GameNewsItemView>)>;
type CompletionTimeCacheMap = HashMap<String, (Instant, GameCompletionTimeView)>;

static STEAM_NEWS_CACHE: OnceLock<Mutex<SteamNewsCacheMap>> = OnceLock::new();
static COMPLETION_TIME_CACHE: OnceLock<Mutex<CompletionTimeCacheMap>> = OnceLock::new();

#[derive(Debug, Deserialize)]
struct SteamAppDetailsEnvelope {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    data: Option<SteamAppDetailsData>,
}

#[derive(Debug, Deserialize)]
struct SteamAppDetailsData {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    short_description: Option<String>,
    #[serde(default)]
    header_image: Option<String>,
    #[serde(default)]
    genres: Vec<SteamGenreItem>,
    #[serde(default)]
    screenshots: Vec<SteamScreenshotItem>,
    #[serde(default)]
    release_date: Option<SteamReleaseDate>,
    #[serde(default)]
    developers: Vec<String>,
    #[serde(default)]
    metacritic: Option<SteamMetacritic>,
    #[serde(default)]
    controller_support: Option<String>,
    #[serde(default)]
    movies: Vec<SteamMovieItem>,
    #[serde(default)]
    pc_requirements: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct SteamMovieItem {
    #[serde(default)]
    mp4: Option<serde_json::Value>,
    #[serde(default)]
    webm: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct SteamAppReviewsEnvelope {
    #[serde(default)]
    success: u8,
    #[serde(default)]
    query_summary: Option<SteamReviewQuerySummary>,
}

#[derive(Debug, Deserialize)]
struct SteamReviewQuerySummary {
    #[serde(default)]
    review_score_desc: Option<String>,
    #[serde(default)]
    total_positive: u64,
    #[serde(default)]
    total_reviews: u64,
}

#[derive(Debug, Deserialize)]
struct SteamGenreItem {
    description: String,
}

#[derive(Debug, Deserialize)]
struct SteamScreenshotItem {
    #[serde(default)]
    path_full: Option<String>,
    #[serde(default)]
    path_thumbnail: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SteamReleaseDate {
    #[serde(default)]
    date: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SteamMetacritic {
    #[serde(default)]
    score: Option<u32>,
}

#[derive(Debug, Deserialize)]
struct ProtonDbSummary {
    #[serde(default)]
    tier: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SteamNewsEnvelope {
    #[serde(default)]
    appnews: Option<SteamAppNews>,
}

#[derive(Debug, Deserialize)]
struct SteamAppNews {
    #[serde(default)]
    newsitems: Vec<SteamNewsItemRaw>,
}

#[derive(Debug, Deserialize)]
struct SteamNewsItemRaw {
    #[serde(default)]
    gid: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    feedlabel: String,
    #[serde(default)]
    contents: String,
    #[serde(default)]
    date: i64,
}

#[derive(Debug, Deserialize)]
struct SteamSpyAppDetails {
    #[serde(default)]
    median_forever: u64,
    #[serde(default)]
    average_forever: u64,
    #[serde(default)]
    positive: u64,
    #[serde(default)]
    negative: u64,
}

pub fn compute_external_source_id(url: &str) -> String {
    let trimmed = url.trim();
    let hash = sha256_bytes(trimmed.as_bytes());
    format!("ext-{}", &hash[..12])
}

pub fn is_valid_external_uri(uri: &str) -> bool {
    let trimmed = uri.trim();
    trimmed.starts_with("magnet:?")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("http://")
}

fn strip_ascii_prefix_ci<'a>(input: &'a str, prefix: &str) -> Option<&'a str> {
    let head = input.as_bytes().get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix.as_bytes()) {
        input.get(prefix.len()..)
    } else {
        None
    }
}

fn normalize_external_download_uri(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = strip_ascii_prefix_ci(trimmed, "magnet:?") {
        if rest.trim().is_empty() {
            return None;
        }
        return Some(format!("magnet:?{rest}"));
    }
    if let Some(rest) = strip_ascii_prefix_ci(trimmed, "https://") {
        if rest.trim().is_empty() {
            return None;
        }
        return Some(format!("https://{rest}"));
    }
    if let Some(rest) = strip_ascii_prefix_ci(trimmed, "http://") {
        if rest.trim().is_empty() {
            return None;
        }
        return Some(format!("http://{rest}"));
    }
    let is_hex40 = trimmed.len() == 40 && trimmed.bytes().all(|b| b.is_ascii_hexdigit());
    let is_base32_32 = trimmed.len() == 32
        && trimmed
            .bytes()
            .all(|b| matches!(b, b'A'..=b'Z' | b'a'..=b'z' | b'2'..=b'7'));
    if is_hex40 || is_base32_32 {
        return Some(format!("magnet:?xt=urn:btih:{trimmed}"));
    }
    None
}

fn unwrap_markdown_and_quotes(raw: &str) -> String {
    let mut current = raw.trim().to_string();
    loop {
        let before = current.clone();
        if current.starts_with('[')
            && current.ends_with(')')
            && let Some(mid) = current.rfind("](")
        {
            let inner = current[mid + 2..current.len() - 1].trim();
            if !inner.is_empty() {
                current = inner.to_string();
            }
        }
        for (open, close) in [('"', '"'), ('\'', '\''), ('`', '`'), ('<', '>')] {
            if current.len() >= 2 && current.starts_with(open) && current.ends_with(close) {
                current = current[open.len_utf8()..current.len() - close.len_utf8()]
                    .trim()
                    .to_string();
            }
        }
        if current == before {
            break;
        }
    }
    current
}

fn split_comma_urls(value: &str) -> Vec<String> {
    let mut results = Vec::new();
    let mut current = String::new();
    for part in value.split(',') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        let starts_url = strip_ascii_prefix_ci(trimmed, "https://").is_some()
            || strip_ascii_prefix_ci(trimmed, "http://").is_some();
        if starts_url && !current.is_empty() {
            results.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push(',');
        }
        current.push_str(trimmed);
    }
    if !current.is_empty() {
        results.push(current);
    }
    results
}

fn rewrite_web_page_url_to_raw(raw: &str) -> String {
    let Ok(mut parsed) = reqwest::Url::parse(raw) else {
        return raw.to_string();
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return raw.to_string();
    }
    let Some(host) = parsed.host_str().map(str::to_ascii_lowercase) else {
        return raw.to_string();
    };

    if host == "github.com" || host == "www.github.com" {
        let segments: Vec<&str> = parsed
            .path_segments()
            .map(|s| s.filter(|seg| !seg.is_empty()).collect())
            .unwrap_or_default();
        if segments.len() >= 4 && segments[2] == "blob" {
            let owner = segments[0];
            let repo = segments[1];
            let rest = segments[3..].join("/");
            return format!("https://raw.githubusercontent.com/{owner}/{repo}/{rest}");
        }
    } else if host == "gitlab.com" || host == "www.gitlab.com" {
        let path = parsed.path().to_string();
        if path.contains("/-/blob/") {
            let new_path = path.replacen("/-/blob/", "/-/raw/", 1);
            parsed.set_path(&new_path);
            parsed.set_query(None);
            parsed.set_fragment(None);
            return parsed.to_string();
        }
    } else if host == "gist.github.com" {
        let segments: Vec<&str> = parsed
            .path_segments()
            .map(|s| s.filter(|seg| !seg.is_empty()).collect())
            .unwrap_or_default();
        if segments.len() == 2 {
            return format!(
                "https://gist.githubusercontent.com/{}/{}/raw",
                segments[0], segments[1]
            );
        }
        if segments.len() == 3 && segments[2] != "raw" {
            return format!(
                "https://gist.githubusercontent.com/{}/{}/raw/{}",
                segments[0], segments[1], segments[2]
            );
        }
    } else if host == "pastebin.com" || host == "www.pastebin.com" {
        let segments: Vec<&str> = parsed
            .path_segments()
            .map(|s| s.filter(|seg| !seg.is_empty()).collect())
            .unwrap_or_default();
        if segments.len() == 1 {
            let id = segments[0];
            let lower = id.to_ascii_lowercase();
            if !matches!(lower.as_str(), "raw" | "archive" | "api" | "login" | "signup") {
                return format!("https://pastebin.com/raw/{id}");
            }
        }
    }

    raw.to_string()
}

pub fn normalize_external_source_urls(raw: &str) -> Vec<String> {
    let cleaned = unwrap_markdown_and_quotes(raw);
    if cleaned.is_empty() {
        return Vec::new();
    }

    if strip_ascii_prefix_ci(&cleaned, "hydralauncher://").is_some()
        || strip_ascii_prefix_ci(&cleaned, "hydra://").is_some()
    {
        let mut extracted_values = Vec::new();
        if let Ok(parsed) = reqwest::Url::parse(&cleaned) {
            for (k, v) in parsed.query_pairs() {
                let key_lower = k.to_ascii_lowercase();
                if matches!(key_lower.as_str(), "urls" | "url" | "urls[]") {
                    extracted_values.push(v.into_owned());
                }
            }
        } else if let Some((_, query_with_frag)) = cleaned.split_once('?') {
            let query = query_with_frag.split('#').next().unwrap_or(query_with_frag);
            for pair in query.split('&') {
                if let Some((k, v)) = pair.split_once('=') {
                    let key_lower = k.trim().to_ascii_lowercase();
                    if matches!(key_lower.as_str(), "urls" | "url" | "urls[]") {
                        let decoded = crate::deep_links::percent_decode_utf8(v)
                            .unwrap_or_else(|_| v.to_string());
                        extracted_values.push(decoded);
                    }
                }
            }
        }

        let mut results = Vec::new();
        let mut seen = HashSet::new();
        for val in extracted_values {
            let maybe_decoded = if strip_ascii_prefix_ci(&val, "https%3a%2f%2f").is_some()
                || strip_ascii_prefix_ci(&val, "http%3a%2f%2f").is_some()
            {
                crate::deep_links::percent_decode_utf8(&val).unwrap_or(val)
            } else {
                val
            };
            for part in split_comma_urls(&maybe_decoded) {
                let inner = unwrap_markdown_and_quotes(&part);
                if inner.is_empty() {
                    continue;
                }
                let rewritten = rewrite_web_page_url_to_raw(&inner);
                if !rewritten.is_empty() && seen.insert(rewritten.clone()) {
                    results.push(rewritten);
                }
            }
        }
        return results;
    }

    let rewritten = rewrite_web_page_url_to_raw(&cleaned);
    if rewritten.is_empty() {
        Vec::new()
    } else {
        vec![rewritten]
    }
}

fn is_disallowed_external_source_ipv4(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();
    let is_this_network = octets[0] == 0;
    is_this_network
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
}

fn is_disallowed_external_source_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_disallowed_external_source_ipv4(v4);
    }
    let first = ip.segments()[0];
    let is_unique_local = (first & 0xFE00) == 0xFC00;
    let is_link_local = (first & 0xFFC0) == 0xFE80;
    ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() || is_unique_local || is_link_local
}

fn is_disallowed_external_source_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_disallowed_external_source_ipv4(v4),
        IpAddr::V6(v6) => is_disallowed_external_source_ipv6(v6),
    }
}

pub fn validate_external_source_url(raw: &str) -> Result<reqwest::Url, String> {
    let parsed =
        reqwest::Url::parse(raw).map_err(|e| format!("invalid external source URL: {e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("external source URL must use http:// or https://".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("external source URL must not contain embedded credentials".to_string());
    }
    let Some(host_raw) = parsed.host_str() else {
        return Err("external source URL is missing a host".to_string());
    };
    let host_unbracketed = host_raw.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = host_unbracketed.parse::<IpAddr>() {
        if is_disallowed_external_source_ip(ip) {
            return Err("external source URL host is not an allowed IP address".to_string());
        }
        return Ok(parsed);
    }

    let domain = host_unbracketed.trim_end_matches('.').to_ascii_lowercase();
    if domain.is_empty()
        || domain == "localhost"
        || domain.ends_with(".localhost")
        || domain == "metadata.google.internal"
    {
        return Err("external source URL host is not allowed".to_string());
    }
    Ok(parsed)
}

fn maybe_decompress_gzip<'a>(
    bytes: &'a [u8],
    force_gzip: bool,
    max_bytes: usize,
) -> Result<Cow<'a, [u8]>, String> {
    let has_magic = bytes.len() >= 2 && bytes[0] == 0x1f && bytes[1] == 0x8b;
    if !has_magic && !force_gzip {
        return Ok(Cow::Borrowed(bytes));
    }
    let decoder = GzDecoder::new(bytes);
    let limit = (max_bytes as u64).saturating_add(1);
    let mut out = Vec::new();
    decoder
        .take(limit)
        .read_to_end(&mut out)
        .map_err(|e| format!("failed to decompress gzip external source: {e}"))?;
    if out.len() > max_bytes {
        return Err(format!(
            "decompressed external source payload exceeds maximum size of {} bytes",
            max_bytes
        ));
    }
    Ok(Cow::Owned(out))
}

fn strip_bom_and_leading_ws(bytes: &[u8]) -> &[u8] {
    let mut slice = bytes;
    loop {
        if let Some(rest) = slice.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
            slice = rest;
            continue;
        }
        let trimmed = slice.trim_ascii_start();
        if trimmed.len() == slice.len() {
            break;
        }
        slice = trimmed;
    }
    slice
}

fn looks_like_html_payload(bytes: &[u8]) -> bool {
    let clean = strip_bom_and_leading_ws(bytes);
    let prefix_len = clean.len().min(64);
    let head = String::from_utf8_lossy(&clean[..prefix_len]).to_ascii_lowercase();
    head.starts_with("<!doctype html") || head.starts_with("<html")
}

fn format_human_file_size(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    const TIB: f64 = 1024.0 * 1024.0 * 1024.0 * 1024.0;
    if bytes == 0 {
        return String::new();
    }
    let b = bytes as f64;
    if b >= TIB {
        format!("{:.2} TB", b / TIB)
    } else if b >= GIB {
        format!("{:.1} GB", b / GIB)
    } else if b >= MIB {
        format!("{:.0} MB", b / MIB)
    } else if b >= KIB {
        format!("{:.0} KB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

fn extract_entry_file_size(entry: &serde_json::Map<String, Value>) -> (String, u64) {
    for key in [
        "fileSize",
        "file_size",
        "size",
        "fileSizeBytes",
        "file_size_bytes",
    ] {
        let Some(val) = entry.get(key) else {
            continue;
        };
        match val {
            Value::String(s) => {
                let text = s.trim().to_string();
                let bytes = parse_human_file_size(&text);
                return (text, bytes);
            }
            Value::Number(n) => {
                let bytes = n
                    .as_u64()
                    .or_else(|| {
                        n.as_f64()
                            .filter(|f| f.is_finite() && *f > 0.0)
                            .map(|f| f.round() as u64)
                    })
                    .unwrap_or(0);
                let text = format_human_file_size(bytes);
                return (text, bytes);
            }
            Value::Null => continue,
            _ => continue,
        }
    }
    (String::new(), 0)
}

fn extract_entry_upload_date(entry: &serde_json::Map<String, Value>) -> Option<String> {
    for key in ["uploadDate", "upload_date", "date", "created_at"] {
        let Some(val) = entry.get(key) else {
            continue;
        };
        match val {
            Value::String(s) => {
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
            Value::Number(n) => {
                let raw_ts = n
                    .as_i64()
                    .or_else(|| n.as_f64().filter(|f| f.is_finite()).map(|f| f as i64));
                if let Some(ts) = raw_ts
                    && ts > 0
                {
                    let dt = if ts > 1_000_000_000_000 {
                        DateTime::from_timestamp_millis(ts)
                    } else {
                        DateTime::from_timestamp(ts, 0)
                    };
                    if let Some(parsed) = dt {
                        return Some(parsed.to_rfc3339());
                    }
                }
            }
            Value::Null => continue,
            _ => continue,
        }
    }
    None
}

fn collect_entry_uris(entry: &serde_json::Map<String, Value>) -> Vec<String> {
    let mut valid_uris = Vec::new();
    let mut push_uri = |raw: &str| {
        if let Some(normalized) = normalize_external_download_uri(raw)
            && is_valid_external_uri(&normalized)
            && !valid_uris.contains(&normalized)
        {
            valid_uris.push(normalized);
        }
    };

    for key in ["uris", "urls", "links"] {
        if let Some(val) = entry.get(key) {
            match val {
                Value::Array(arr) => {
                    for item in arr {
                        if let Some(s) = item.as_str() {
                            push_uri(s);
                        }
                    }
                }
                Value::String(s) => {
                    push_uri(s);
                }
                _ => {}
            }
        }
    }

    for key in ["uri", "url", "magnet", "magnet_uri", "download_url"] {
        if let Some(Value::String(s)) = entry.get(key) {
            push_uri(s);
        }
    }

    valid_uris
}

#[cfg(test)]
pub fn parse_hydra_source_bytes(
    source_id: &str,
    bytes: &[u8],
) -> Result<(String, Vec<ExternalDownloadRecord>), String> {
    parse_hydra_source_inner(source_id, bytes, MAX_EXTERNAL_JSON_BYTES, None)
}

pub fn parse_hydra_source_json_bytes(
    name_hint: Option<&str>,
    bytes: &[u8],
    origin_label: &str,
) -> Result<(String, String, Vec<ExternalDownloadRecord>), String> {
    if bytes.len() > MAX_LOCAL_JSON_BYTES {
        return Err(format!(
            "local JSON source payload exceeds maximum size of {} bytes",
            MAX_LOCAL_JSON_BYTES
        ));
    }
    let content_hash = sha256_bytes(bytes);
    let label = origin_label.trim();
    let id_seed = format!("local:{}:{}", label, &content_hash[..16]);
    let source_id = compute_external_source_id(&id_seed);
    let (name, records) =
        parse_hydra_source_inner(&source_id, bytes, MAX_LOCAL_JSON_BYTES, name_hint)?;
    Ok((source_id, name, records))
}

fn parse_hydra_source_inner(
    source_id: &str,
    bytes: &[u8],
    max_bytes: usize,
    name_fallback: Option<&str>,
) -> Result<(String, Vec<ExternalDownloadRecord>), String> {
    if bytes.len() > max_bytes {
        return Err(format!(
            "external source payload exceeds maximum size of {} bytes",
            max_bytes
        ));
    }

    let decompressed = maybe_decompress_gzip(bytes, false, max_bytes)?;
    let clean_bytes = strip_bom_and_leading_ws(&decompressed);

    let root: Value = serde_json::from_slice(clean_bytes)
        .map_err(|e| format!("invalid external source JSON: {e}"))?;

    let fallback_name = name_fallback
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Imported Catalog");

    let (source_name, downloads) = match root {
        Value::Object(mut map) => {
            let has_non_empty_downloads = map
                .get("downloads")
                .and_then(Value::as_array)
                .is_some_and(|arr| !arr.is_empty());
            if map.get("root_keys").is_some() && !has_non_empty_downloads {
                return Err(
                    "document is a Peerdeck source manifest, not an external JSON feed".to_string(),
                );
            }

            let resolved_name = ["name", "source_name", "title"]
                .iter()
                .find_map(|key| {
                    map.get(*key)
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                })
                .unwrap_or(fallback_name)
                .to_string();

            let mut extracted_downloads = None;
            for key in ["downloads", "games", "items", "entries", "data"] {
                if map.get(key).is_some_and(Value::is_array)
                    && let Some(Value::Array(arr)) = map.remove(key)
                {
                    extracted_downloads = Some(arr);
                    break;
                }
            }
            let Some(arr) = extracted_downloads else {
                return Err("external source JSON is missing a downloads array".to_string());
            };
            (resolved_name, arr)
        }
        Value::Array(arr) => (fallback_name.to_string(), arr),
        _ => {
            return Err("external source JSON root must be an object or array".to_string());
        }
    };

    let downloads_len = downloads.len();
    let mut records = Vec::with_capacity(downloads_len.min(MAX_EXTERNAL_ENTRIES));
    for item in downloads {
        if records.len() >= MAX_EXTERNAL_ENTRIES {
            break;
        }
        let Value::Object(entry) = item else {
            continue;
        };

        let Some(raw_title) = ["title", "name"]
            .iter()
            .find_map(|key| {
                entry
                    .get(*key)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
            .map(str::to_string)
        else {
            continue;
        };

        let valid_uris = collect_entry_uris(&entry);
        if valid_uris.is_empty() {
            continue;
        }

        let clean_title = clean_release_title(&raw_title);
        let normalized_title = normalize_game_title(&raw_title);
        if normalized_title.is_empty() {
            continue;
        }

        let (file_size_text, file_size_bytes) = extract_entry_file_size(&entry);
        let upload_date = extract_entry_upload_date(&entry);

        let key_material = format!("{raw_title}|{}", valid_uris[0]);
        let key_hash = sha256_bytes(key_material.as_bytes());
        let download_key = format!("{source_id}:{}", &key_hash[..16]);

        records.push(ExternalDownloadRecord {
            download_key,
            source_id: source_id.to_string(),
            source_name: source_name.clone(),
            raw_title,
            clean_title,
            normalized_title,
            file_size_text,
            file_size_bytes,
            uris: valid_uris,
            upload_date,
            steam_app_id: None,
            cover_url: None,
            hero_url: None,
            summary: None,
            genres: Vec::new(),
        });
    }

    if downloads_len > 0 && records.is_empty() {
        return Err(format!(
            "Parsed {downloads_len} items from {source_name}, but none contained valid magnet or HTTP(S) download URIs."
        ));
    }

    Ok((source_name, records))
}

fn build_safe_http_client(timeout_secs: u64) -> Result<reqwest::Client, String> {
    build_safe_http_client_with_timeout(Duration::from_secs(timeout_secs))
}

fn build_safe_http_client_with_timeout(timeout: Duration) -> Result<reqwest::Client, String> {
    let redirect_policy = Policy::custom(|attempt| {
        if attempt.previous().len() >= 5 {
            return attempt.error("too many redirects");
        }
        if let Err(msg) = validate_artwork_url(attempt.url().as_str()) {
            return attempt.error(msg);
        }
        attempt.follow()
    });
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(timeout.min(Duration::from_secs(10)))
        .timeout(timeout)
        .dns_resolver(Arc::new(SafePublicDnsResolver))
        .redirect(redirect_policy)
        .build()
        .map_err(|e| format!("failed to build HTTP client: {e}"))
}

fn build_external_source_http_client(timeout_secs: u64) -> Result<reqwest::Client, String> {
    let redirect_policy = Policy::custom(|attempt| {
        if attempt.previous().len() >= 10 {
            return attempt.error("too many redirects");
        }
        if let Err(msg) = validate_external_source_url(attempt.url().as_str()) {
            return attempt.error(msg);
        }
        attempt.follow()
    });
    let mut headers = HeaderMap::new();
    headers.insert(
        ACCEPT,
        HeaderValue::from_static("application/json, text/plain, */*"),
    );
    headers.insert(ACCEPT_ENCODING, HeaderValue::from_static("gzip, identity"));

    let timeout = Duration::from_secs(timeout_secs);
    reqwest::Client::builder()
        .user_agent(EXTERNAL_SOURCE_USER_AGENT)
        .default_headers(headers)
        .connect_timeout(timeout.min(Duration::from_secs(20)))
        .timeout(timeout)
        .redirect(redirect_policy)
        .build()
        .map_err(|e| format!("failed to build external source HTTP client: {e}"))
}

fn derive_source_name_from_url(url: &reqwest::Url) -> Option<String> {
    if let Some(segments) = url.path_segments() {
        for raw_seg in segments.rev() {
            let trimmed = raw_seg.trim();
            if trimmed.is_empty() {
                continue;
            }
            let lower = trimmed.to_ascii_lowercase();
            if matches!(lower.as_str(), "raw" | "download" | "index" | "latest") {
                continue;
            }
            let decoded = crate::deep_links::percent_decode_utf8(trimmed)
                .unwrap_or_else(|_| trimmed.to_string());
            let mut stem = decoded.as_str();
            for suffix in [".json.gz", ".json", ".gz", ".txt"] {
                if stem.len() > suffix.len()
                    && stem[stem.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
                {
                    stem = &stem[..stem.len() - suffix.len()];
                    break;
                }
            }
            let cleaned = stem.trim().replace(['_', '-'], " ");
            let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
            if !collapsed.is_empty() {
                return Some(collapsed);
            }
        }
    }
    url.host_str()
        .map(|h| h.trim_start_matches("www.").trim().to_string())
        .filter(|h| !h.is_empty())
}

pub async fn fetch_hydra_source_json(
    url: &str,
) -> Result<(String, String, Vec<ExternalDownloadRecord>), String> {
    let normalized_url = normalize_external_source_urls(url)
        .into_iter()
        .next()
        .ok_or_else(|| "external source URL cannot be empty".to_string())?;
    let parsed_url = validate_external_source_url(&normalized_url)?;
    let url_name_fallback = derive_source_name_from_url(&parsed_url);
    let client = build_external_source_http_client(120)?;

    let mut resp = client
        .get(parsed_url)
        .send()
        .await
        .map_err(|e| format!("failed to fetch external JSON source: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!(
            "external source request returned HTTP {}",
            resp.status()
        ));
    }

    if let Some(content_len) = resp.content_length()
        && content_len > MAX_EXTERNAL_JSON_BYTES as u64
    {
        return Err(format!(
            "external source payload exceeds maximum size of {} bytes",
            MAX_EXTERNAL_JSON_BYTES
        ));
    }

    let has_gzip_encoding = resp
        .headers()
        .get(CONTENT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.to_ascii_lowercase().contains("gzip"));

    let mut buf = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("failed reading external source body: {e}"))?
    {
        if buf.len().saturating_add(chunk.len()) > MAX_EXTERNAL_JSON_BYTES {
            return Err(format!(
                "external source payload exceeds maximum size of {} bytes",
                MAX_EXTERNAL_JSON_BYTES
            ));
        }
        buf.extend_from_slice(&chunk);
    }

    let source_id = compute_external_source_id(&normalized_url);
    let sid_clone = source_id.clone();
    let (name, records) = tokio::task::spawn_blocking(move || {
        let decompressed = maybe_decompress_gzip(&buf, has_gzip_encoding, MAX_EXTERNAL_JSON_BYTES)?;
        if looks_like_html_payload(&decompressed) {
            return Err(
                "URL returned an HTML web page instead of JSON (if this is a GitHub link, use the raw JSON URL)."
                    .to_string(),
            );
        }
        parse_hydra_source_inner(
            &sid_clone,
            &decompressed,
            MAX_EXTERNAL_JSON_BYTES,
            url_name_fallback.as_deref(),
        )
    })
    .await
    .map_err(|e| format!("external source parse task failed: {e}"))??;

    Ok((source_id, name, records))
}

pub struct InFlightHydrationGuard<'a> {
    in_flight: &'a Mutex<HashSet<String>>,
    keys: HashSet<String>,
}

impl InFlightHydrationGuard<'_> {
    pub fn release_key(&mut self, key: &str) {
        if self.keys.remove(key) {
            let mut guard = self
                .in_flight
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.remove(key);
        }
    }

    #[cfg(test)]
    pub fn active_count(&self) -> usize {
        self.keys.len()
    }
}

impl Drop for InFlightHydrationGuard<'_> {
    fn drop(&mut self) {
        if self.keys.is_empty() {
            return;
        }
        let mut guard = self
            .in_flight
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for key in self.keys.drain() {
            guard.remove(&key);
        }
    }
}

pub fn claim_in_flight_hydration_keys<'a>(
    in_flight: &'a Mutex<HashSet<String>>,
    candidates: Vec<(String, String)>,
    max_batch: usize,
) -> (Vec<(String, String)>, InFlightHydrationGuard<'a>) {
    let mut claimed = Vec::with_capacity(candidates.len().min(max_batch));
    let mut claimed_keys = HashSet::with_capacity(candidates.len().min(max_batch));
    if max_batch > 0 {
        let mut guard = in_flight
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for (norm, query_title) in candidates {
            if claimed.len() >= max_batch {
                break;
            }
            if guard.insert(norm.clone()) {
                claimed_keys.insert(norm.clone());
                claimed.push((norm, query_title));
            }
        }
    }
    (
        claimed,
        InFlightHydrationGuard {
            in_flight,
            keys: claimed_keys,
        },
    )
}

pub async fn hydrate_batch_metadata(
    store: &Arc<Store>,
    in_flight_keys: &Mutex<HashSet<String>>,
    titles: &[String],
    sgdb_key: Option<&str>,
) -> Vec<HydratedMetadataView> {
    let mut seen = HashSet::new();
    let mut unique_items: Vec<(String, String)> = Vec::new();
    for raw in titles {
        let norm = normalize_game_title(raw);
        if norm.is_empty() || !seen.insert(norm.clone()) {
            continue;
        }
        let clean = clean_release_title(raw);
        let query_title = if clean.is_empty() {
            norm.clone()
        } else {
            clean
        };
        unique_items.push((norm, query_title));
        if unique_items.len() >= MAX_HYDRATE_SCAN {
            break;
        }
    }

    hydrate_metadata_batch_inner(
        store,
        in_flight_keys,
        unique_items,
        MAX_HYDRATE_BATCH,
        false,
        sgdb_key,
    )
    .await
}

pub async fn hydrate_missing_artwork_batch(
    store: &Arc<Store>,
    in_flight_keys: &Mutex<HashSet<String>>,
    items: &[(String, String)],
    sgdb_key: Option<&str>,
) -> Vec<HydratedMetadataView> {
    let mut seen = HashSet::new();
    let mut unique_items: Vec<(String, String)> = Vec::new();
    for (raw_norm, raw_query) in items {
        let norm = normalize_game_title(raw_norm);
        if norm.is_empty() || !seen.insert(norm.clone()) {
            continue;
        }
        let trimmed = raw_query.trim();
        let query_title = if trimmed.is_empty() {
            norm.clone()
        } else {
            trimmed.to_string()
        };
        unique_items.push((norm, query_title));
    }

    let max_batch = unique_items.len().min(24);
    hydrate_metadata_batch_inner(
        store,
        in_flight_keys,
        unique_items,
        max_batch,
        true,
        sgdb_key,
    )
    .await
}

fn cached_metadata_satisfies(cached: &CachedGameMetadata, require_cover: bool) -> bool {
    if !require_cover {
        return true;
    }
    cached
        .cover_url
        .as_deref()
        .is_some_and(|u| !u.trim().is_empty())
}

async fn hydrate_metadata_batch_inner(
    store: &Arc<Store>,
    in_flight_keys: &Mutex<HashSet<String>>,
    unique_items: Vec<(String, String)>,
    max_batch: usize,
    require_cover: bool,
    sgdb_key: Option<&str>,
) -> Vec<HydratedMetadataView> {
    let mut results = Vec::with_capacity(unique_items.len());
    let mut uncached_candidates = Vec::new();

    for (norm, query_title) in unique_items {
        match store.get_cached_metadata(&norm) {
            Ok(Some(cached)) if cached_metadata_satisfies(&cached, require_cover) => {
                results.push(cached_to_view(cached));
            }
            _ => {
                uncached_candidates.push((norm, query_title));
            }
        }
    }

    if uncached_candidates.is_empty() {
        return results;
    }

    let (claimed, mut in_flight_guard) =
        claim_in_flight_hydration_keys(in_flight_keys, uncached_candidates, max_batch);
    if claimed.is_empty() {
        return results;
    }

    let mut misses = Vec::with_capacity(claimed.len());
    for (norm, query_title) in claimed {
        match store.get_cached_metadata(&norm) {
            Ok(Some(cached)) if cached_metadata_satisfies(&cached, require_cover) => {
                in_flight_guard.release_key(&norm);
                results.push(cached_to_view(cached));
            }
            _ => {
                misses.push((norm, query_title));
            }
        }
    }

    if misses.is_empty() {
        return results;
    }

    let semaphore = Arc::new(Semaphore::new(MAX_HYDRATE_CONCURRENCY));
    let sgdb_owned = sgdb_key.map(str::to_string);
    let http_client = build_safe_http_client(8).ok();
    let mut join_set = JoinSet::new();

    for (norm, query_title) in misses {
        let sem = Arc::clone(&semaphore);
        let store_clone = Arc::clone(store);
        let sgdb_for_task = sgdb_owned.clone();
        let client_for_task = http_client.clone();

        join_set.spawn(async move {
            let Ok(_permit) = sem.acquire_owned().await else {
                return (norm, None);
            };
            let meta = fetch_and_cache_single_metadata(
                &store_clone,
                client_for_task.as_ref(),
                &norm,
                &query_title,
                sgdb_for_task.as_deref(),
            )
            .await;
            (norm, Some(cached_to_view(meta)))
        });
    }

    while let Some(joined) = join_set.join_next().await {
        if let Ok((norm, maybe_view)) = joined {
            in_flight_guard.release_key(&norm);
            if let Some(view) = maybe_view {
                results.push(view);
            }
        }
    }

    results
}

pub async fn hydrate_rich_game_details(
    store: &Arc<Store>,
    normalized_title: &str,
    sgdb_key: Option<&str>,
) -> Result<HydratedMetadataView, String> {
    let norm = normalize_game_title(normalized_title);
    if norm.is_empty() {
        return Err("normalized_title cannot be empty".to_string());
    }

    if let Ok(Some(mut cached)) = store.get_cached_metadata(&norm) {
        if let Some(app_id) = cached.steam_app_id {
            let needs_details = cached.screenshots.is_empty()
                || (cached.controller_support.is_none()
                    && cached.trailer_url.is_none()
                    && cached.min_requirements.is_none()
                    && cached.rec_requirements.is_none());
            let needs_reviews = cached.review_score_percent.is_none()
                && cached.review_summary.is_none()
                && cached.review_count.is_none();
            let needs_protondb = cached.protondb_tier.is_none();

            if needs_details || needs_reviews || needs_protondb {
                let details_client = build_safe_http_client(8).ok();
                let reviews_client = build_safe_http_client(4).ok();

                let details_fut = async {
                    if needs_details {
                        match details_client.as_ref() {
                            Some(http) => fetch_steam_app_details(http, app_id).await,
                            None => None,
                        }
                    } else {
                        None
                    }
                };
                let reviews_fut = async {
                    if needs_reviews {
                        match reviews_client.as_ref() {
                            Some(http) => fetch_steam_review_summary(http, app_id).await,
                            None => None,
                        }
                    } else {
                        None
                    }
                };
                let protondb_fut = async {
                    if needs_protondb {
                        fetch_protondb_tier(app_id).await
                    } else {
                        None
                    }
                };

                let (details_opt, reviews_opt, protondb_opt) =
                    tokio::join!(details_fut, reviews_fut, protondb_fut);
                let mut updated = false;
                if let Some(details) = details_opt {
                    apply_steam_details_to_cached(&mut cached, app_id, details);
                    updated = true;
                }
                if let Some(reviews) = reviews_opt {
                    apply_steam_reviews_to_cached(&mut cached, reviews);
                    updated = true;
                }
                if let Some(tier) = protondb_opt {
                    cached.protondb_tier = Some(tier);
                    updated = true;
                }
                if updated {
                    cached.fetched_at = Utc::now();
                    let _ = store.upsert_cached_metadata(&cached);
                }
            }
        }
        return Ok(cached_to_view(cached));
    }

    let query_title = store
        .list_external_options_for_title(&norm)
        .ok()
        .and_then(|opts| opts.into_iter().next().map(|o| o.clean_title))
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| {
            let clean = clean_release_title(normalized_title);
            if clean.is_empty() {
                norm.clone()
            } else {
                clean
            }
        });

    let http_client = build_safe_http_client(8).ok();
    let mut meta = fetch_and_cache_single_metadata(
        store,
        http_client.as_ref(),
        &norm,
        &query_title,
        sgdb_key,
    )
    .await;

    if let Some(app_id) = meta.steam_app_id {
        let review_client = build_safe_http_client(4).ok();
        let reviews_fut = async {
            match review_client.as_ref() {
                Some(http) => fetch_steam_review_summary(http, app_id).await,
                None => None,
            }
        };
        let protondb_fut = fetch_protondb_tier(app_id);
        let (reviews_opt, protondb_opt) = tokio::join!(reviews_fut, protondb_fut);
        let mut updated = false;
        if let Some(reviews) = reviews_opt {
            apply_steam_reviews_to_cached(&mut meta, reviews);
            updated = true;
        }
        if let Some(tier) = protondb_opt {
            meta.protondb_tier = Some(tier);
            updated = true;
        }
        if updated {
            meta.fetched_at = Utc::now();
            let _ = store.upsert_cached_metadata(&meta);
        }
    }

    Ok(cached_to_view(meta))
}

fn apply_steam_details_to_cached(
    cached: &mut CachedGameMetadata,
    app_id: u64,
    details: ParsedSteamDetails,
) {
    if let Some(name) = details.name.filter(|s| !s.trim().is_empty()) {
        cached.resolved_title = name;
    }
    if let Some(desc) = details.short_description.filter(|s| !s.trim().is_empty()) {
        cached.summary = Some(desc);
    }
    if !details.genres.is_empty() {
        cached.genres = details.genres;
    }
    if !details.screenshots.is_empty() {
        cached.screenshots = details.screenshots;
    }
    if let Some(date) = details.release_date {
        cached.release_date = Some(date);
    }
    if let Some(dev) = details.developer {
        cached.developer = Some(dev);
    }
    if let Some(score) = details.metacritic_score {
        cached.metacritic_score = Some(score);
    }
    if let Some(ctrl) = details.controller_support {
        cached.controller_support = Some(ctrl);
    }
    if let Some(trailer) = details.trailer_url {
        cached.trailer_url = Some(trailer);
    }
    if let Some(min_req) = details.min_requirements {
        cached.min_requirements = Some(min_req);
    }
    if let Some(rec_req) = details.rec_requirements {
        cached.rec_requirements = Some(rec_req);
    }
    if cached.cover_url.is_none() {
        cached.cover_url = Some(format!(
            "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{app_id}/library_600x900_2x.jpg"
        ))
        .or(details.header_image);
    }
    if cached.hero_url.is_none() {
        cached.hero_url = Some(format!(
            "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{app_id}/library_hero.jpg"
        ));
    }
}

fn apply_steam_reviews_to_cached(cached: &mut CachedGameMetadata, reviews: ParsedSteamReviews) {
    if let Some(pct) = reviews.review_score_percent {
        cached.review_score_percent = Some(pct);
    }
    if let Some(summary) = reviews.review_summary {
        cached.review_summary = Some(summary);
    }
    if let Some(count) = reviews.review_count {
        cached.review_count = Some(count);
    }
}

async fn fetch_and_cache_single_metadata(
    store: &Store,
    client: Option<&reqwest::Client>,
    norm: &str,
    query_title: &str,
    sgdb_key: Option<&str>,
) -> CachedGameMetadata {
    let candidates = search_artwork_candidates(query_title, sgdb_key)
        .await
        .unwrap_or_default();

    let best = pick_best_candidate(&candidates, norm);
    let steam_candidate = best
        .filter(|c| c.provider == "steam")
        .or_else(|| pick_best_steam_candidate(&candidates, norm));
    let steam_app_id = steam_candidate.and_then(|c| c.external_id.parse::<u64>().ok());

    let mut meta = CachedGameMetadata {
        normalized_title: norm.to_string(),
        steam_app_id,
        resolved_title: best
            .map(|c| c.title.clone())
            .unwrap_or_else(|| query_title.to_string()),
        cover_url: best.map(|c| c.cover_url.clone()),
        hero_url: best.and_then(|c| c.hero_url.clone()),
        summary: best.and_then(|c| c.summary.clone()),
        genres: best.map(|c| c.genres.clone()).unwrap_or_default(),
        fetched_at: Utc::now(),
        screenshots: Vec::new(),
        release_date: None,
        developer: None,
        metacritic_score: None,
        review_score_percent: None,
        review_summary: None,
        review_count: None,
        controller_support: None,
        trailer_url: None,
        min_requirements: None,
        rec_requirements: None,
        protondb_tier: None,
    };

    if let Some(app_id) = steam_app_id
        && let Some(http) = client
        && let Some(details) = fetch_steam_app_details(http, app_id).await
    {
        apply_steam_details_to_cached(&mut meta, app_id, details);
    }

    if meta.cover_url.is_some()
        || meta.hero_url.is_some()
        || meta.steam_app_id.is_some()
        || !meta.screenshots.is_empty()
    {
        let _ = store.upsert_cached_metadata(&meta);
    }
    meta
}

struct ParsedSteamDetails {
    name: Option<String>,
    short_description: Option<String>,
    header_image: Option<String>,
    genres: Vec<String>,
    screenshots: Vec<String>,
    release_date: Option<String>,
    developer: Option<String>,
    metacritic_score: Option<u32>,
    controller_support: Option<String>,
    trailer_url: Option<String>,
    min_requirements: Option<String>,
    rec_requirements: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedSteamReviews {
    review_score_percent: Option<u32>,
    review_summary: Option<String>,
    review_count: Option<u32>,
}

fn validate_https_media_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = validate_artwork_url(trimmed).ok()?;
    if parsed.scheme() != "https" {
        return None;
    }
    Some(parsed.to_string())
}

fn normalize_controller_support(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.eq_ignore_ascii_case("full") {
        Some("Full Controller Support".to_string())
    } else if trimmed.eq_ignore_ascii_case("partial") {
        Some("Partial Controller Support".to_string())
    } else {
        Some(trimmed.to_string())
    }
}

fn extract_trailer_url(movies: &[SteamMovieItem]) -> Option<String> {
    for movie in movies {
        let candidates = [
            movie
                .mp4
                .as_ref()
                .and_then(|v| v.get("480"))
                .and_then(|v| v.as_str()),
            movie
                .mp4
                .as_ref()
                .and_then(|v| v.get("max"))
                .and_then(|v| v.as_str()),
            movie
                .webm
                .as_ref()
                .and_then(|v| v.get("480"))
                .and_then(|v| v.as_str()),
        ];
        for raw in candidates.into_iter().flatten() {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(mut valid) = validate_artwork_url(trimmed) {
                if valid.scheme() == "http" {
                    let _ = valid.set_scheme("https");
                }
                if valid.scheme() == "https" && validate_artwork_url(valid.as_str()).is_ok() {
                    return Some(valid.to_string());
                }
            }
        }
    }
    None
}

fn strip_html_requirements(raw: &str) -> Option<String> {
    let mut stripped = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '<' {
            let mut tag = String::new();
            for inner in chars.by_ref() {
                if inner == '>' {
                    break;
                }
                tag.push(inner);
            }
            let lower = tag.trim().to_ascii_lowercase();
            let name = lower
                .split(|c: char| c.is_whitespace() || c == '/')
                .find(|part| !part.is_empty())
                .unwrap_or("");
            if matches!(name, "br" | "li" | "p" | "div" | "tr")
                || lower.starts_with("/li")
                || lower.starts_with("/p")
                || lower.starts_with("/div")
            {
                stripped.push('\n');
            }
        } else {
            stripped.push(ch);
        }
    }

    let decoded = stripped
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&reg;", "\u{00AE}")
        .replace("&trade;", "\u{2122}")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&");

    let mut lines = Vec::new();
    for line in decoded.lines() {
        let collapsed = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if !collapsed.is_empty() {
            lines.push(collapsed);
        }
    }
    let joined = lines.join("\n");
    if joined.is_empty() {
        return None;
    }

    let truncated = if joined.chars().count() > MAX_REQUIREMENTS_CHARS {
        joined
            .chars()
            .take(MAX_REQUIREMENTS_CHARS)
            .collect::<String>()
            .trim_end()
            .to_string()
    } else {
        joined
    };

    if truncated.is_empty() {
        None
    } else {
        Some(truncated)
    }
}

fn parse_steam_review_summary_bytes(bytes: &[u8]) -> Option<ParsedSteamReviews> {
    let parsed: SteamAppReviewsEnvelope = serde_json::from_slice(bytes).ok()?;
    if parsed.success != 1 {
        return None;
    }
    let summary = parsed.query_summary?;
    let total_reviews = summary.total_reviews;
    let review_score_percent = summary
        .total_positive
        .saturating_mul(100)
        .checked_div(total_reviews)
        .map(|pct| pct.min(100) as u32);
    let review_count = if total_reviews > 0 {
        Some(total_reviews.min(u32::MAX as u64) as u32)
    } else {
        None
    };
    let review_summary = summary
        .review_score_desc
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    if review_score_percent.is_none() && review_summary.is_none() && review_count.is_none() {
        return None;
    }

    Some(ParsedSteamReviews {
        review_score_percent,
        review_summary,
        review_count,
    })
}

async fn fetch_steam_review_summary(
    client: &reqwest::Client,
    app_id: u64,
) -> Option<ParsedSteamReviews> {
    let url = format!(
        "https://store.steampowered.com/appreviews/{app_id}?json=1&language=all&purchase_type=all&num_per_page=0"
    );
    let mut resp = client.get(&url).send().await.ok()?;
    if let Some(remote) = resp.remote_addr()
        && is_disallowed_ip(remote.ip())
    {
        return None;
    }
    if !resp.status().is_success() {
        return None;
    }
    if let Some(content_len) = resp.content_length()
        && content_len > MAX_STEAM_APPREVIEWS_BYTES as u64
    {
        return None;
    }
    let mut buf = Vec::new();
    while let Some(chunk) = resp.chunk().await.ok()? {
        if buf.len().saturating_add(chunk.len()) > MAX_STEAM_APPREVIEWS_BYTES {
            return None;
        }
        buf.extend_from_slice(&chunk);
    }
    parse_steam_review_summary_bytes(&buf)
}

pub fn parse_protondb_tier_bytes(bytes: &[u8]) -> Option<String> {
    let parsed: ProtonDbSummary = serde_json::from_slice(bytes).ok()?;
    let tier = parsed.tier?.trim().to_ascii_lowercase();
    match tier.as_str() {
        "platinum" => Some("Platinum".to_string()),
        "gold" => Some("Gold".to_string()),
        "silver" => Some("Silver".to_string()),
        "bronze" => Some("Bronze".to_string()),
        "native" => Some("Native".to_string()),
        "borked" => Some("Borked".to_string()),
        _ => None,
    }
}

pub async fn fetch_protondb_tier(app_id: u64) -> Option<String> {
    let client = build_safe_http_client_with_timeout(Duration::from_millis(3500)).ok()?;
    let url = format!("https://www.protondb.com/api/v1/reports/summaries/{app_id}.json");
    let mut resp = client.get(&url).send().await.ok()?;
    if let Some(remote) = resp.remote_addr()
        && is_disallowed_ip(remote.ip())
    {
        return None;
    }
    if !resp.status().is_success() {
        return None;
    }
    if let Some(content_len) = resp.content_length()
        && content_len > MAX_PROTONDB_BYTES as u64
    {
        return None;
    }
    let mut buf = Vec::new();
    while let Some(chunk) = resp.chunk().await.ok()? {
        if buf.len().saturating_add(chunk.len()) > MAX_PROTONDB_BYTES {
            return None;
        }
        buf.extend_from_slice(&chunk);
    }
    parse_protondb_tier_bytes(&buf)
}

fn validate_steam_news_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let Ok(mut parsed) = validate_artwork_url(trimmed) else {
        return String::new();
    };
    if parsed.scheme() == "http" {
        let _ = parsed.set_scheme("https");
    }
    if parsed.scheme() != "https" {
        return String::new();
    }
    if validate_artwork_url(parsed.as_str()).is_err() {
        return String::new();
    }
    parsed.to_string()
}

fn find_ascii_case_insensitive(haystack: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    let h_bytes = haystack.as_bytes();
    let n_bytes = needle.as_bytes();
    for start in 0..=(h_bytes.len() - n_bytes.len()) {
        if h_bytes[start..start + n_bytes.len()].eq_ignore_ascii_case(n_bytes) {
            return Some(start);
        }
    }
    None
}

fn parse_bbcode_tag_at(slice: &str) -> Option<(usize, String, bool)> {
    let bytes = slice.as_bytes();
    if bytes.first() != Some(&b'[') {
        return None;
    }
    let close_rel = slice.find(']')?;
    let inner = &slice[1..close_rel];
    if inner.is_empty() {
        return None;
    }
    let (is_closing, rest) = match inner.strip_prefix('/') {
        Some(r) => (true, r),
        None => (false, inner),
    };
    if rest == "*" && !is_closing {
        return Some((close_rel + 1, "*".to_string(), false));
    }
    let mut name_end = 0usize;
    for (idx, ch) in rest.char_indices() {
        if ch.is_ascii_alphabetic() || (idx > 0 && (ch.is_ascii_digit() || ch == '_')) {
            name_end = idx + ch.len_utf8();
        } else {
            break;
        }
    }
    if name_end == 0 {
        return None;
    }
    let tag_name = rest[..name_end].to_ascii_lowercase();
    let trailing = &rest[name_end..];
    if is_closing {
        if !trailing.trim().is_empty() {
            return None;
        }
    } else if !trailing.is_empty()
        && !trailing.starts_with('=')
        && !trailing.starts_with(char::is_whitespace)
    {
        return None;
    }
    Some((close_rel + 1, tag_name, is_closing))
}

fn sanitize_steam_news_contents(raw: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len());
    let mut idx = 0usize;
    let len = raw.len();

    while idx < len {
        let rest = &raw[idx..];
        if rest.starts_with("{STEAM_CLAN_IMAGE}") || rest.starts_with("{STEAM_CLAN_LOC_IMAGE}") {
            let mut end = idx;
            for (rel, ch) in rest.char_indices() {
                if ch.is_whitespace() || matches!(ch, '[' | ']' | '<' | '>' | '"' | '\'') {
                    break;
                }
                end = idx + rel + ch.len_utf8();
            }
            cleaned.push(' ');
            idx = end.max(idx + 1);
            continue;
        }

        if rest.starts_with('[')
            && let Some((tag_len, tag_name, is_closing)) = parse_bbcode_tag_at(rest)
        {
            if !is_closing && (tag_name == "img" || tag_name == "previewyoutube") {
                let closing_marker = format!("[/{tag_name}]");
                let after_open = idx + tag_len;
                if let Some(close_pos) =
                    find_ascii_case_insensitive(&raw[after_open..], &closing_marker)
                {
                    cleaned.push(' ');
                    idx = after_open + close_pos + closing_marker.len();
                    continue;
                }
            }
            cleaned.push(' ');
            idx += tag_len;
            continue;
        }

        if rest.starts_with('<') {
            if let Some(close_rel) = rest.find('>') {
                cleaned.push(' ');
                idx += close_rel + 1;
                continue;
            }
            idx += 1;
            continue;
        }

        let ch = rest.chars().next().unwrap_or(' ');
        cleaned.push(ch);
        idx += ch.len_utf8();
    }

    let decoded = cleaned
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&reg;", "\u{00AE}")
        .replace("&trade;", "\u{2122}")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&");

    let collapsed = decoded.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() > MAX_STEAM_NEWS_CONTENT_CHARS {
        collapsed
            .chars()
            .take(MAX_STEAM_NEWS_CONTENT_CHARS)
            .collect::<String>()
            .trim_end()
            .to_string()
    } else {
        collapsed
    }
}

pub fn parse_steam_news_bytes(bytes: &[u8]) -> Vec<GameNewsItemView> {
    let Ok(parsed) = serde_json::from_slice::<SteamNewsEnvelope>(bytes) else {
        return Vec::new();
    };
    let Some(appnews) = parsed.appnews else {
        return Vec::new();
    };

    let mut out = Vec::with_capacity(appnews.newsitems.len().min(6));
    for item in appnews.newsitems.into_iter().take(6) {
        let title = item.title.split_whitespace().collect::<Vec<_>>().join(" ");
        if title.is_empty() {
            continue;
        }
        let gid = item.gid.trim().to_string();
        let url = validate_steam_news_url(&item.url);
        let author = item.author.split_whitespace().collect::<Vec<_>>().join(" ");
        let feed_label = item
            .feedlabel
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let contents = sanitize_steam_news_contents(&item.contents);
        out.push(GameNewsItemView {
            gid,
            title,
            url,
            author,
            feed_label,
            contents,
            date_unix: item.date,
        });
    }
    out
}

fn get_cached_steam_news(app_id: u64) -> Option<Vec<GameNewsItemView>> {
    let cache = STEAM_NEWS_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = cache.lock().ok()?;
    let now = Instant::now();
    if let Some((fetched_at, items)) = guard.get(&app_id) {
        if now.saturating_duration_since(*fetched_at) < STEAM_NEWS_CACHE_TTL {
            return Some(items.clone());
        }
        guard.remove(&app_id);
    }
    None
}

fn store_cached_steam_news(app_id: u64, items: &[GameNewsItemView]) {
    let cache = STEAM_NEWS_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let Ok(mut guard) = cache.lock() else {
        return;
    };
    let now = Instant::now();
    if guard.len() >= MAX_STEAM_NEWS_CACHE_ENTRIES && !guard.contains_key(&app_id) {
        guard.retain(|_, (ts, _)| now.saturating_duration_since(*ts) < STEAM_NEWS_CACHE_TTL);
        if guard.len() >= MAX_STEAM_NEWS_CACHE_ENTRIES
            && let Some(oldest_key) = guard
                .iter()
                .min_by_key(|(_, (ts, _))| *ts)
                .map(|(k, _)| *k)
        {
            guard.remove(&oldest_key);
        }
    }
    guard.insert(app_id, (now, items.to_vec()));
}

pub async fn fetch_steam_game_news(app_id: u64) -> Vec<GameNewsItemView> {
    if app_id == 0 {
        return Vec::new();
    }
    if let Some(cached) = get_cached_steam_news(app_id) {
        return cached;
    }

    let url = format!(
        "https://api.steampowered.com/ISteamNews/GetNewsForApp/v2/?appid={app_id}&count=6&maxlength=360&format=json"
    );
    let Ok(parsed_url) = validate_artwork_url(&url) else {
        return Vec::new();
    };
    let Ok(client) = build_safe_http_client_with_timeout(Duration::from_secs(4)) else {
        return Vec::new();
    };
    let Ok(mut resp) = client.get(parsed_url).send().await else {
        return Vec::new();
    };
    if let Some(remote) = resp.remote_addr()
        && is_disallowed_ip(remote.ip())
    {
        return Vec::new();
    }
    if !resp.status().is_success() {
        return Vec::new();
    }
    if let Some(content_len) = resp.content_length()
        && content_len > MAX_STEAM_NEWS_BYTES as u64
    {
        return Vec::new();
    }

    let mut buf = Vec::new();
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                if buf.len().saturating_add(chunk.len()) > MAX_STEAM_NEWS_BYTES {
                    return Vec::new();
                }
                buf.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            Err(_) => return Vec::new(),
        }
    }

    let items = parse_steam_news_bytes(&buf);
    store_cached_steam_news(app_id, &items);
    items
}

pub fn unavailable_completion_time() -> GameCompletionTimeView {
    GameCompletionTimeView {
        source: "Unavailable".to_string(),
        main_hours: None,
        main_extra_hours: None,
        completionist_hours: None,
        sample_count: 0,
    }
}

fn round_hours_one_decimal(hours: f64) -> f64 {
    (hours * 10.0).round() / 10.0
}

pub fn parse_steamspy_completion_time_bytes(bytes: &[u8]) -> Option<GameCompletionTimeView> {
    let parsed: SteamSpyAppDetails = serde_json::from_slice(bytes).ok()?;
    if parsed.median_forever == 0 {
        return Some(unavailable_completion_time());
    }

    let median_hours = parsed.median_forever as f64 / 60.0;
    let average_hours = if parsed.average_forever > 0 {
        parsed.average_forever as f64 / 60.0
    } else {
        median_hours
    };

    let main_hours = round_hours_one_decimal((median_hours * 0.85).max(0.5));
    let main_extra_hours = round_hours_one_decimal(
        median_hours
            .max(average_hours)
            .max(main_hours * 1.25),
    );
    let completionist_hours = round_hours_one_decimal(
        (main_extra_hours * 1.5).max(average_hours * 1.75),
    );
    let sample_count = parsed.positive.saturating_add(parsed.negative);

    Some(GameCompletionTimeView {
        source: "SteamSpy Playtime".to_string(),
        main_hours: Some(main_hours),
        main_extra_hours: Some(main_extra_hours),
        completionist_hours: Some(completionist_hours),
        sample_count,
    })
}

fn get_cached_completion_time(key: &str) -> Option<GameCompletionTimeView> {
    let cache = COMPLETION_TIME_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = cache.lock().ok()?;
    let now = Instant::now();
    if let Some((fetched_at, item)) = guard.get(key) {
        if now.saturating_duration_since(*fetched_at) < COMPLETION_TIME_CACHE_TTL {
            return Some(item.clone());
        }
        guard.remove(key);
    }
    None
}

fn store_cached_completion_time(key: String, item: &GameCompletionTimeView) {
    let cache = COMPLETION_TIME_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let Ok(mut guard) = cache.lock() else {
        return;
    };
    let now = Instant::now();
    if guard.len() >= MAX_COMPLETION_TIME_CACHE_ENTRIES && !guard.contains_key(&key) {
        guard.retain(|_, (ts, _)| now.saturating_duration_since(*ts) < COMPLETION_TIME_CACHE_TTL);
        if guard.len() >= MAX_COMPLETION_TIME_CACHE_ENTRIES
            && let Some(oldest_key) = guard
                .iter()
                .min_by_key(|(_, (ts, _))| *ts)
                .map(|(k, _)| k.clone())
        {
            guard.remove(&oldest_key);
        }
    }
    guard.insert(key, (now, item.clone()));
}

pub async fn fetch_game_completion_time(
    title: &str,
    steam_app_id: Option<u64>,
) -> GameCompletionTimeView {
    let Some(app_id) = steam_app_id.filter(|&id| id > 0) else {
        let _ = title;
        return unavailable_completion_time();
    };

    let cache_key = format!("steam:{app_id}");
    if let Some(cached) = get_cached_completion_time(&cache_key) {
        return cached;
    }

    let url = format!("https://steamspy.com/api.php?request=appdetails&appid={app_id}");
    let Ok(parsed_url) = validate_artwork_url(&url) else {
        return unavailable_completion_time();
    };
    let Ok(client) = build_safe_http_client_with_timeout(Duration::from_secs(4)) else {
        return unavailable_completion_time();
    };
    let Ok(mut resp) = client.get(parsed_url).send().await else {
        return unavailable_completion_time();
    };
    if let Some(remote) = resp.remote_addr()
        && is_disallowed_ip(remote.ip())
    {
        return unavailable_completion_time();
    }
    if !resp.status().is_success() {
        return unavailable_completion_time();
    }
    if let Some(content_len) = resp.content_length()
        && content_len > MAX_STEAMSPY_BYTES as u64
    {
        return unavailable_completion_time();
    }

    let mut buf = Vec::new();
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                if buf.len().saturating_add(chunk.len()) > MAX_STEAMSPY_BYTES {
                    return unavailable_completion_time();
                }
                buf.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            Err(_) => return unavailable_completion_time(),
        }
    }

    let Some(parsed) = parse_steamspy_completion_time_bytes(&buf) else {
        return unavailable_completion_time();
    };
    store_cached_completion_time(cache_key, &parsed);
    parsed
}

async fn fetch_steam_app_details(
    client: &reqwest::Client,
    app_id: u64,
) -> Option<ParsedSteamDetails> {
    let url = format!(
        "https://store.steampowered.com/api/appdetails?appids={app_id}&l=english"
    );
    let mut resp = client.get(&url).send().await.ok()?;
    if let Some(remote) = resp.remote_addr()
        && is_disallowed_ip(remote.ip())
    {
        return None;
    }
    if !resp.status().is_success() {
        return None;
    }
    if let Some(content_len) = resp.content_length()
        && content_len > MAX_STEAM_APPDETAILS_BYTES as u64
    {
        return None;
    }
    let mut buf = Vec::new();
    while let Some(chunk) = resp.chunk().await.ok()? {
        if buf.len().saturating_add(chunk.len()) > MAX_STEAM_APPDETAILS_BYTES {
            return None;
        }
        buf.extend_from_slice(&chunk);
    }
    let map: HashMap<String, SteamAppDetailsEnvelope> = serde_json::from_slice(&buf).ok()?;
    let env = map.get(&app_id.to_string())?;
    if !env.success {
        return None;
    }
    let data = env.data.as_ref()?;
    let genres: Vec<String> = data
        .genres
        .iter()
        .map(|g| g.description.trim().to_string())
        .filter(|g| !g.is_empty())
        .collect();
    let header_image = data
        .header_image
        .as_deref()
        .and_then(validate_https_media_url);
    let mut seen_shots = HashSet::new();
    let mut screenshots = Vec::new();
    for shot in &data.screenshots {
        if screenshots.len() >= MAX_STEAM_SCREENSHOTS {
            break;
        }
        let candidate = shot
            .path_full
            .as_deref()
            .and_then(validate_https_media_url)
            .or_else(|| {
                shot.path_thumbnail
                    .as_deref()
                    .and_then(validate_https_media_url)
            });
        if let Some(valid_url) = candidate
            && seen_shots.insert(valid_url.clone())
        {
            screenshots.push(valid_url);
        }
    }
    let release_date = data
        .release_date
        .as_ref()
        .and_then(|r| r.date.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let developer = data
        .developers
        .iter()
        .map(|d| d.trim())
        .find(|d| !d.is_empty())
        .map(str::to_string);
    let metacritic_score = data
        .metacritic
        .as_ref()
        .and_then(|m| m.score)
        .filter(|&s| s <= 100);
    let controller_support = normalize_controller_support(data.controller_support.as_deref());
    let trailer_url = extract_trailer_url(&data.movies);
    let min_requirements = data
        .pc_requirements
        .as_ref()
        .and_then(|v| v.get("minimum"))
        .and_then(|v| v.as_str())
        .and_then(strip_html_requirements);
    let rec_requirements = data
        .pc_requirements
        .as_ref()
        .and_then(|v| v.get("recommended"))
        .and_then(|v| v.as_str())
        .and_then(strip_html_requirements);
    Some(ParsedSteamDetails {
        name: data.name.clone(),
        short_description: data.short_description.clone(),
        header_image,
        genres,
        screenshots,
        release_date,
        developer,
        metacritic_score,
        controller_support,
        trailer_url,
        min_requirements,
        rec_requirements,
    })
}

fn pick_best_candidate<'a>(
    candidates: &'a [ArtworkCandidate],
    target_norm: &str,
) -> Option<&'a ArtworkCandidate> {
    candidates
        .iter()
        .max_by_key(|c| candidate_match_score(c, target_norm))
}

fn pick_best_steam_candidate<'a>(
    candidates: &'a [ArtworkCandidate],
    target_norm: &str,
) -> Option<&'a ArtworkCandidate> {
    candidates
        .iter()
        .filter(|c| c.provider == "steam")
        .max_by_key(|c| candidate_match_score(c, target_norm))
}

fn candidate_match_score(candidate: &ArtworkCandidate, target_norm: &str) -> i32 {
    let cand_norm = normalize_game_title(&candidate.title);
    let mut score = 0i32;
    if cand_norm == target_norm {
        score += 200;
    } else if cand_norm.starts_with(target_norm) || target_norm.starts_with(&cand_norm) {
        score += 100;
    }
    let target_tokens: HashSet<&str> = target_norm.split_whitespace().collect();
    let cand_tokens: HashSet<&str> = cand_norm.split_whitespace().collect();
    let overlap = target_tokens.intersection(&cand_tokens).count() as i32;
    score += overlap * 25;
    if candidate.provider == "steam" {
        score += 10;
    }
    score
}

fn cached_to_view(meta: CachedGameMetadata) -> HydratedMetadataView {
    HydratedMetadataView {
        normalized_title: meta.normalized_title,
        steam_app_id: meta.steam_app_id,
        resolved_title: meta.resolved_title,
        cover_url: meta.cover_url,
        hero_url: meta.hero_url,
        summary: meta.summary,
        genres: meta.genres,
        screenshots: meta.screenshots,
        release_date: meta.release_date,
        developer: meta.developer,
        metacritic_score: meta.metacritic_score,
        review_score_percent: meta.review_score_percent,
        review_summary: meta.review_summary,
        review_count: meta.review_count,
        controller_support: meta.controller_support,
        trailer_url: meta.trailer_url,
        min_requirements: meta.min_requirements,
        rec_requirements: meta.rec_requirements,
        protondb_tier: meta.protondb_tier,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_hydra_json_handles_camel_and_snake_case_and_filters_invalid_uris() {
        let payload = br#"{
            "name": "Example Generic Feed",
            "downloads": [
                {
                    "title": "Hollow Knight [v1.5.78] (2024)",
                    "fileSize": "9.2 GB",
                    "uploadDate": "2024-06-15T12:00:00Z",
                    "uris": [
                        "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567",
                        "ftp://unsupported.example/file.zip",
                        "https://files.example.org/hollow-knight.zip"
                    ]
                },
                {
                    "title": "Celeste Classic Build",
                    "file_size": "512 MB",
                    "upload_date": "2024-05-01",
                    "uris": ["https://files.example.org/celeste.zip"]
                },
                {
                    "title": "Invalid URI Only",
                    "fileSize": "1 GB",
                    "uris": ["javascript:alert(1)", "file:///etc/passwd"]
                },
                {
                    "title": "   ",
                    "fileSize": "1 GB",
                    "uris": ["https://files.example.org/empty.zip"]
                }
            ]
        }"#;

        let (name, records) = parse_hydra_source_bytes("ext-test001", payload).unwrap();
        assert_eq!(name, "Example Generic Feed");
        assert_eq!(records.len(), 2);

        let first = &records[0];
        assert_eq!(first.clean_title, "Hollow Knight");
        assert_eq!(first.normalized_title, "hollow knight");
        assert_eq!(first.uris.len(), 2);
        assert!(first.uris[0].starts_with("magnet:?"));
        assert!(first.uris[1].starts_with("https://"));
        assert_eq!(first.upload_date.as_deref(), Some("2024-06-15T12:00:00Z"));
        assert!(first.file_size_bytes > 9_000_000_000);
        assert!(first.download_key.starts_with("ext-test001:"));

        let second = &records[1];
        assert_eq!(second.clean_title, "Celeste Classic Build");
        assert_eq!(second.file_size_text, "512 MB");
        assert_eq!(second.upload_date.as_deref(), Some("2024-05-01"));
        assert_eq!(second.file_size_bytes, 512 * 1024 * 1024);
    }

    #[test]
    fn parse_hydra_json_rejects_peerdeck_source_document() {
        let peerdeck_source = br#"{
            "schema_version": 1,
            "source_id": "community-test",
            "name": "Peerdeck Source",
            "root_keys": [{"key_id": "root-1", "algorithm": "ed25519", "public_key": "abc"}],
            "downloads": []
        }"#;
        let err = parse_hydra_source_bytes("ext-test002", peerdeck_source).unwrap_err();
        assert!(err.contains("Peerdeck"));
    }

    #[test]
    fn parse_hydra_json_falls_back_when_name_is_empty() {
        let doc = br#"{"name": "   ", "downloads": []}"#;
        let (name, records) = parse_hydra_source_bytes("ext-test003", doc).unwrap();
        assert_eq!(name, "Imported Catalog");
        assert!(records.is_empty());
    }

    #[test]
    fn parse_hydra_json_handles_bom_gzip_messy_fields_and_bare_infohash() {
        use flate2::Compression;
        use flate2::write::GzEncoder;
        use std::io::Write;

        let raw_json = r#"{
            "source_name": "Messy RuTracker Feed",
            "downloads": [
                null,
                "not-an-object",
                {
                    "title": null,
                    "uris": ["magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567"]
                },
                {
                    "title": "No Valid URIs Game",
                    "uris": null
                },
                {
                    "title": "Elden Ring [v1.12]",
                    "fileSize": 15400000000,
                    "uploadDate": 1700000000,
                    "uris": [null, 42, "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567"]
                },
                {
                    "name": "Cyberpunk 2077",
                    "fileSize": null,
                    "uploadDate": null,
                    "magnet": "abcdef0123456789abcdef0123456789abcdef01"
                },
                {
                    "title": "Baldur's Gate 3",
                    "size": 850000000,
                    "created_at": 1700000000000,
                    "download_url": "MFRGGZDFMY2TQLLGMEZTKOBRGI4TENBQ"
                }
            ]
        }"#;

        let mut with_bom = vec![0xEF, 0xBB, 0xBF, b' ', b'\n'];
        with_bom.extend_from_slice(raw_json.as_bytes());

        let (name, records) = parse_hydra_source_bytes("ext-messy", &with_bom).unwrap();
        assert_eq!(name, "Messy RuTracker Feed");
        assert_eq!(records.len(), 3);

        assert_eq!(records[0].clean_title, "Elden Ring");
        assert_eq!(records[0].file_size_bytes, 15_400_000_000);
        assert!(records[0].file_size_text.ends_with(" GB"));
        assert_eq!(
            records[0].upload_date.as_deref(),
            Some("2023-11-14T22:13:20+00:00")
        );
        assert_eq!(records[0].uris.len(), 1);
        assert!(records[0].uris[0].starts_with("magnet:?xt=urn:btih:012345"));

        assert_eq!(records[1].clean_title, "Cyberpunk 2077");
        assert_eq!(records[1].file_size_bytes, 0);
        assert_eq!(records[1].file_size_text, "");
        assert_eq!(records[1].upload_date, None);
        assert_eq!(
            records[1].uris,
            vec!["magnet:?xt=urn:btih:abcdef0123456789abcdef0123456789abcdef01"]
        );

        assert_eq!(records[2].clean_title, "Baldur's Gate 3");
        assert_eq!(records[2].file_size_bytes, 850_000_000);
        assert!(records[2].file_size_text.ends_with(" MB"));
        assert_eq!(
            records[2].upload_date.as_deref(),
            Some("2023-11-14T22:13:20+00:00")
        );
        assert_eq!(
            records[2].uris,
            vec!["magnet:?xt=urn:btih:MFRGGZDFMY2TQLLGMEZTKOBRGI4TENBQ"]
        );

        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&with_bom).unwrap();
        let gzipped = encoder.finish().unwrap();
        assert!(gzipped.starts_with(&[0x1f, 0x8b]));

        let (gz_name, gz_records) = parse_hydra_source_bytes("ext-gz", &gzipped).unwrap();
        assert_eq!(gz_name, "Messy RuTracker Feed");
        assert_eq!(gz_records.len(), 3);

        let err = maybe_decompress_gzip(&gzipped, true, 64).unwrap_err();
        assert!(err.contains("exceeds maximum size"));
    }

    #[test]
    fn parse_hydra_json_handles_top_level_array_and_empty_valid_uris_error() {
        let array_payload = br#"[
            {
                "title": "Stardew Valley [v1.6]",
                "fileSize": "600 MB",
                "uris": ["https://files.example.org/stardew.zip"]
            }
        ]"#;
        let (_sid, name, records) =
            parse_hydra_source_json_bytes(Some("My Local Array"), array_payload, "stardew.json")
                .unwrap();
        assert_eq!(name, "My Local Array");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].clean_title, "Stardew Valley");

        let (fallback_name, _) = parse_hydra_source_bytes("ext-arr", array_payload).unwrap();
        assert_eq!(fallback_name, "Imported Catalog");

        let all_invalid = br#"{
            "name": "Broken Feed",
            "downloads": [
                {"title": "Game A", "uris": ["ftp://bad.example/a.zip"]},
                {"title": "Game B", "uris": []}
            ]
        }"#;
        let err = parse_hydra_source_bytes("ext-bad", all_invalid).unwrap_err();
        assert!(err.contains("Parsed 2 items from Broken Feed"));
        assert!(err.contains("valid magnet or HTTP(S)"));
    }

    #[test]
    fn normalize_external_source_urls_handles_hydra_schemes_markdown_and_raw_rewrites() {
        assert_eq!(
            normalize_external_source_urls(
                "hydralauncher://install-source?urls=https%3A%2F%2Fhydralinks.cloud%2Fsources%2Ffitgirl.json"
            ),
            vec!["https://hydralinks.cloud/sources/fitgirl.json"]
        );

        assert_eq!(
            normalize_external_source_urls(
                "hydralauncher://install-source?urls=https%3A%2F%2Fgithub.com%2Ffoo%2Fbar%2Fblob%2Fmain%2Fa.json,https%3A%2F%2Fpastebin.com%2FXyZ12345"
            ),
            vec![
                "https://raw.githubusercontent.com/foo/bar/main/a.json",
                "https://pastebin.com/raw/XyZ12345"
            ]
        );

        assert_eq!(
            normalize_external_source_urls(
                "hydra://install-source?url=https%3A%2F%2Fgitlab.com%2Fteam%2Fcatalog%2F-%2Fblob%2Fmain%2Fgames.json"
            ),
            vec!["https://gitlab.com/team/catalog/-/raw/main/games.json"]
        );

        assert_eq!(
            normalize_external_source_urls(
                "https://github.com/owner/repo/blob/main/sources/rutracker.json"
            ),
            vec!["https://raw.githubusercontent.com/owner/repo/main/sources/rutracker.json"]
        );

        assert_eq!(
            normalize_external_source_urls(
                "https://gitlab.com/owner/repo/-/blob/main/sources/list.json"
            ),
            vec!["https://gitlab.com/owner/repo/-/raw/main/sources/list.json"]
        );

        assert_eq!(
            normalize_external_source_urls("https://gist.github.com/alice/0123456789abcdef"),
            vec!["https://gist.githubusercontent.com/alice/0123456789abcdef/raw"]
        );

        assert_eq!(
            normalize_external_source_urls("https://gist.github.com/alice/0123456789abcdef/raw"),
            vec!["https://gist.github.com/alice/0123456789abcdef/raw"]
        );

        assert_eq!(
            normalize_external_source_urls("https://pastebin.com/AbCdEf12"),
            vec!["https://pastebin.com/raw/AbCdEf12"]
        );

        assert_eq!(
            normalize_external_source_urls("https://pastebin.com/raw/AbCdEf12"),
            vec!["https://pastebin.com/raw/AbCdEf12"]
        );

        assert_eq!(
            normalize_external_source_urls(
                "[FitGirl Feed](https://github.com/owner/repo/blob/main/fitgirl.json)"
            ),
            vec!["https://raw.githubusercontent.com/owner/repo/main/fitgirl.json"]
        );

        assert_eq!(
            normalize_external_source_urls("  `\"<https://hydralinks.cloud/sources/steamrip.json>\"`  "),
            vec!["https://hydralinks.cloud/sources/steamrip.json"]
        );

        assert!(validate_external_source_url("https://hydralinks.cloud/sources/fitgirl.json").is_ok());
        assert!(validate_external_source_url("http://127.0.0.1/a.json").is_err());
        assert!(validate_external_source_url("http://10.0.0.1/a.json").is_err());
        assert!(validate_external_source_url("http://172.16.0.5/a.json").is_err());
        assert!(validate_external_source_url("http://192.168.1.5/a.json").is_err());
        assert!(validate_external_source_url("http://169.254.169.254/latest").is_err());
        assert!(validate_external_source_url("http://[::1]/a.json").is_err());
        assert!(validate_external_source_url("http://localhost/a.json").is_err());
        assert!(validate_external_source_url("https://user:pass@example.com/a.json").is_err());

        assert!(looks_like_html_payload(b"\xEF\xBB\xBF  <!DOCTYPE html><html></html>"));
        assert!(looks_like_html_payload(b"<html><body>403</body></html>"));
        assert!(!looks_like_html_payload(b"{\"name\":\"ok\",\"downloads\":[]}"));
    }

    #[test]
    fn strip_html_requirements_cleans_tags_entities_and_truncates() {
        let html = "<strong>Minimum:</strong><br><ul class=\"bb_ul\"><li><strong>OS:</strong> Windows&reg; 10&nbsp;&nbsp;64-bit<br/></li><li><strong>CPU:</strong> Intel&reg; Core&trade; i5 &amp; &quot;Ryzen&quot; 5</li></ul>";
        let cleaned = strip_html_requirements(html).expect("non-empty requirements");
        assert!(!cleaned.contains('<'));
        assert!(!cleaned.contains('>'));
        assert!(cleaned.contains("Minimum:"));
        assert!(cleaned.contains("Windows\u{00AE} 10 64-bit"));
        assert!(cleaned.contains("Intel\u{00AE} Core\u{2122} i5 & \"Ryzen\" 5"));
        assert!(!cleaned.contains("  "));

        let long_html = format!("<p>{}</p>", "A".repeat(900));
        let truncated = strip_html_requirements(&long_html).expect("truncated text");
        assert_eq!(truncated.chars().count(), MAX_REQUIREMENTS_CHARS);
        assert!(strip_html_requirements("<div>   <br/>  </div>").is_none());
    }

    #[test]
    fn parse_steam_review_summary_computes_percentage_and_handles_zero() {
        let payload = br#"{
            "success": 1,
            "query_summary": {
                "review_score_desc": "Overwhelmingly Positive",
                "total_positive": 9650,
                "total_reviews": 10000
            }
        }"#;
        let parsed = parse_steam_review_summary_bytes(payload).expect("valid review summary");
        assert_eq!(parsed.review_score_percent, Some(96));
        assert_eq!(
            parsed.review_summary.as_deref(),
            Some("Overwhelmingly Positive")
        );
        assert_eq!(parsed.review_count, Some(10000));

        let zero_payload = br#"{
            "success": 1,
            "query_summary": {
                "review_score_desc": "No user reviews",
                "total_positive": 0,
                "total_reviews": 0
            }
        }"#;
        let zero_parsed =
            parse_steam_review_summary_bytes(zero_payload).expect("zero summary still parses");
        assert_eq!(zero_parsed.review_score_percent, None);
        assert_eq!(zero_parsed.review_count, None);
        assert_eq!(
            zero_parsed.review_summary.as_deref(),
            Some("No user reviews")
        );

        let failed = br#"{"success": 0}"#;
        assert!(parse_steam_review_summary_bytes(failed).is_none());
    }

    #[test]
    fn parse_hydra_source_json_bytes_supports_name_hint_and_size_limit() {
        let payload = br#"{
            "downloads": [
                {
                    "title": "Hades II [v1.0]",
                    "fileSize": "4.5 GB",
                    "uris": ["magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567"]
                }
            ]
        }"#;
        let (sid, name, records) =
            parse_hydra_source_json_bytes(Some("Local Repacks"), payload, "local-import").unwrap();
        assert!(sid.starts_with("ext-"));
        assert_eq!(name, "Local Repacks");
        assert_eq!(records.len(), 1);
    }

    #[test]
    fn parse_protondb_tier_bytes_normalizes_valid_tiers_and_ignores_unknown() {
        assert_eq!(
            parse_protondb_tier_bytes(br#"{"tier":"platinum","score":0.95}"#).as_deref(),
            Some("Platinum")
        );
        assert_eq!(
            parse_protondb_tier_bytes(br#"{"tier":" GOLD "}"#).as_deref(),
            Some("Gold")
        );
        assert_eq!(
            parse_protondb_tier_bytes(br#"{"tier":"Silver"}"#).as_deref(),
            Some("Silver")
        );
        assert_eq!(
            parse_protondb_tier_bytes(br#"{"tier":"bronze"}"#).as_deref(),
            Some("Bronze")
        );
        assert_eq!(
            parse_protondb_tier_bytes(br#"{"tier":"native"}"#).as_deref(),
            Some("Native")
        );
        assert_eq!(
            parse_protondb_tier_bytes(br#"{"tier":"borked"}"#).as_deref(),
            Some("Borked")
        );
        assert_eq!(parse_protondb_tier_bytes(br#"{"tier":"pending"}"#), None);
        assert_eq!(parse_protondb_tier_bytes(br#"{}"#), None);
        assert_eq!(parse_protondb_tier_bytes(b"not-json"), None);
    }

    #[test]
    fn parse_steam_news_bytes_strips_bbcode_html_upgrades_https_and_handles_empty() {
        let payload = br#"{
            "appnews": {
                "appid": 367520,
                "newsitems": [
                    {
                        "gid": "1001",
                        "title": "  Patch 1.5.78  Notes ",
                        "url": "http://store.steampowered.com/news/app/367520/view/1001",
                        "author": "Team Cherry",
                        "feedlabel": "Community Announcements",
                        "contents": "[b]Highlights[/b] {STEAM_CLAN_IMAGE}/367520/banner.png [img]https://cdn.example.org/shot.jpg[/img] <p>Fixed [url=https://example.org/notes]crash &amp; audio[/url] in [v1.5]!</p><br/>[list][*]Improved FPS[/list]",
                        "date": 1715000000
                    },
                    {
                        "gid": "1002",
                        "title": "Bad Link Post",
                        "url": "http://127.0.0.1/internal",
                        "author": "Dev",
                        "feedlabel": "Blog",
                        "contents": "Plain update",
                        "date": 1714000000
                    },
                    {
                        "gid": "1003",
                        "title": "   ",
                        "url": "https://store.steampowered.com/news/empty",
                        "author": "Dev",
                        "feedlabel": "Blog",
                        "contents": "Skipped empty title",
                        "date": 1713000000
                    }
                ]
            }
        }"#;

        let items = parse_steam_news_bytes(payload);
        assert_eq!(items.len(), 2);

        let first = &items[0];
        assert_eq!(first.gid, "1001");
        assert_eq!(first.title, "Patch 1.5.78 Notes");
        assert_eq!(
            first.url,
            "https://store.steampowered.com/news/app/367520/view/1001"
        );
        assert_eq!(first.author, "Team Cherry");
        assert_eq!(first.feed_label, "Community Announcements");
        assert_eq!(first.date_unix, 1_715_000_000);
        assert!(!first.contents.contains("[b]"));
        assert!(!first.contents.contains("[/b]"));
        assert!(!first.contents.contains("[url="));
        assert!(!first.contents.contains("[img]"));
        assert!(!first.contents.contains("shot.jpg"));
        assert!(!first.contents.contains("STEAM_CLAN_IMAGE"));
        assert!(!first.contents.contains("<p>"));
        assert!(first.contents.contains("Highlights"));
        assert!(first.contents.contains("Fixed crash & audio in [v1.5]!"));
        assert!(first.contents.contains("Improved FPS"));

        let second = &items[1];
        assert_eq!(second.gid, "1002");
        assert_eq!(second.url, "");
        assert_eq!(second.contents, "Plain update");

        let long_contents = format!(
            r#"{{"appnews":{{"newsitems":[{{"gid":"2","title":"Long","url":"https://store.steampowered.com/a","author":"A","feedlabel":"F","contents":"{}","date":1}}]}}}}"#,
            "X".repeat(600)
        );
        let long_items = parse_steam_news_bytes(long_contents.as_bytes());
        assert_eq!(long_items.len(), 1);
        assert_eq!(
            long_items[0].contents.chars().count(),
            MAX_STEAM_NEWS_CONTENT_CHARS
        );

        assert!(parse_steam_news_bytes(b"{}").is_empty());
        assert!(parse_steam_news_bytes(b"invalid json").is_empty());
    }

    #[test]
    fn parse_steamspy_completion_time_converts_playtime_and_handles_invalid_payloads() {
        let valid = br#"{
            "appid": 367520,
            "name": "Hollow Knight",
            "median_forever": 1800,
            "average_forever": 2400,
            "positive": 320000,
            "negative": 9500
        }"#;
        let parsed = parse_steamspy_completion_time_bytes(valid).expect("valid SteamSpy JSON");
        assert_eq!(parsed.source, "SteamSpy Playtime");
        assert_eq!(parsed.sample_count, 329_500);
        let main = parsed.main_hours.expect("main_hours present");
        let main_extra = parsed.main_extra_hours.expect("main_extra_hours present");
        let completionist = parsed
            .completionist_hours
            .expect("completionist_hours present");
        assert_eq!(main, 25.5);
        assert_eq!(main_extra, 40.0);
        assert_eq!(completionist, 70.0);
        assert!(main <= main_extra);
        assert!(main_extra <= completionist);

        let zero_playtime = br#"{
            "appid": 999999,
            "median_forever": 0,
            "average_forever": 0,
            "positive": 0,
            "negative": 0
        }"#;
        let unavailable =
            parse_steamspy_completion_time_bytes(zero_playtime).expect("zero median parses cleanly");
        assert_eq!(unavailable.source, "Unavailable");
        assert_eq!(unavailable.main_hours, None);
        assert_eq!(unavailable.main_extra_hours, None);
        assert_eq!(unavailable.completionist_hours, None);
        assert_eq!(unavailable.sample_count, 0);

        assert!(parse_steamspy_completion_time_bytes(b"not valid json").is_none());
        assert!(parse_steamspy_completion_time_bytes(b"").is_none());
    }

    #[test]
    fn in_flight_hydration_deduplicates_caps_batch_and_cleans_up_on_drop() {
        let in_flight = Mutex::new(HashSet::new());

        let batch_one_candidates: Vec<(String, String)> = (0..15)
            .map(|i| (format!("game {i}"), format!("Game {i}")))
            .collect();
        let (claimed_one, mut guard_one) =
            claim_in_flight_hydration_keys(&in_flight, batch_one_candidates, MAX_HYDRATE_BATCH);
        assert_eq!(claimed_one.len(), MAX_HYDRATE_BATCH);
        assert_eq!(guard_one.active_count(), MAX_HYDRATE_BATCH);
        assert_eq!(in_flight.lock().unwrap().len(), MAX_HYDRATE_BATCH);

        let overlapping_candidates = vec![
            ("game 0".to_string(), "Game 0".to_string()),
            ("game 1".to_string(), "Game 1".to_string()),
            ("game 12".to_string(), "Game 12".to_string()),
            ("game 13".to_string(), "Game 13".to_string()),
        ];
        let (claimed_two, guard_two) =
            claim_in_flight_hydration_keys(&in_flight, overlapping_candidates, MAX_HYDRATE_BATCH);
        let claimed_two_keys: Vec<String> = claimed_two.into_iter().map(|(k, _)| k).collect();
        assert_eq!(
            claimed_two_keys,
            vec!["game 12".to_string(), "game 13".to_string()]
        );
        assert_eq!(in_flight.lock().unwrap().len(), MAX_HYDRATE_BATCH + 2);

        guard_one.release_key("game 0");
        assert_eq!(guard_one.active_count(), MAX_HYDRATE_BATCH - 1);
        assert!(!in_flight.lock().unwrap().contains("game 0"));

        drop(guard_two);
        assert!(!in_flight.lock().unwrap().contains("game 12"));
        assert!(!in_flight.lock().unwrap().contains("game 13"));
        assert_eq!(in_flight.lock().unwrap().len(), MAX_HYDRATE_BATCH - 1);

        drop(guard_one);
        assert!(in_flight.lock().unwrap().is_empty());

        let (reclaimed, guard_three) = claim_in_flight_hydration_keys(
            &in_flight,
            vec![("game 0".to_string(), "Game 0".to_string())],
            MAX_HYDRATE_BATCH,
        );
        assert_eq!(reclaimed.len(), 1);
        drop(guard_three);
        assert!(in_flight.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn hydrate_batch_metadata_returns_cached_entries_and_skips_in_flight_keys() {
        let store = Arc::new(Store::open_in_memory().unwrap());
        let now = Utc::now();
        store
            .upsert_cached_metadata(&CachedGameMetadata {
                normalized_title: "hades".to_string(),
                steam_app_id: Some(1145360),
                resolved_title: "Hades".to_string(),
                cover_url: Some("https://cdn.example.org/hades-cover.jpg".to_string()),
                hero_url: Some("https://cdn.example.org/hades-hero.jpg".to_string()),
                summary: Some("God-like rogue-like".to_string()),
                genres: vec!["Action".to_string()],
                fetched_at: now,
                ..Default::default()
            })
            .unwrap();

        let in_flight = Mutex::new(HashSet::new());
        in_flight
            .lock()
            .unwrap()
            .insert("hollow knight".to_string());

        let titles = vec![
            "Hades [FitGirl Repack]".to_string(),
            "Hades".to_string(),
            "Hollow Knight".to_string(),
        ];
        let results = hydrate_batch_metadata(&store, &in_flight, &titles, None).await;
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].normalized_title, "hades");
        assert_eq!(results[0].resolved_title, "Hades");
        assert!(in_flight.lock().unwrap().contains("hollow knight"));
        assert_eq!(in_flight.lock().unwrap().len(), 1);
    }
}
