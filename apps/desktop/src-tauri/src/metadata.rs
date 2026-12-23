use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use opendepot_spec::validate_safe_relative_path;
use reqwest::StatusCode;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderValue};
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};

const MAX_DOWNLOAD_ARTWORK_BYTES: usize = 10 * 1024 * 1024;
const MAX_IMPORT_ARTWORK_BYTES: u64 = 15 * 1024 * 1024;
const USER_AGENT: &str = "PeerDeck/0.1";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtworkCandidate {
    pub provider: String,
    pub external_id: String,
    pub title: String,
    pub cover_url: String,
    pub hero_url: Option<String>,
    pub logo_url: Option<String>,
    pub summary: Option<String>,
    pub genres: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedArtwork {
    pub cover_rel_path: Option<String>,
    pub hero_rel_path: Option<String>,
    pub cover_data_url: Option<String>,
    pub hero_data_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BulkScanItem {
    pub folder_path: String,
    pub suggested_title: String,
    pub suggested_game_id: String,
    pub platform: String,
    pub total_size_bytes: u64,
    pub file_count: usize,
    pub executables: Vec<String>,
    pub already_shared: bool,
}

#[derive(Debug, Deserialize)]
struct SteamStoreSearchResponse {
    #[serde(default)]
    items: Vec<SteamStoreItem>,
}

#[derive(Debug, Deserialize)]
struct SteamStoreItem {
    id: u64,
    name: String,
    #[serde(default)]
    tiny_image: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SgdbAutocompleteResponse {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    data: Vec<SgdbGame>,
    #[serde(default)]
    errors: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct SgdbGame {
    id: u64,
    name: String,
}

#[derive(Debug, Deserialize)]
struct SgdbMediaResponse {
    #[serde(default)]
    success: bool,
    #[serde(default)]
    data: Vec<SgdbMediaItem>,
}

#[derive(Debug, Deserialize)]
struct SgdbMediaItem {
    url: String,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SafePublicDnsResolver;

impl reqwest::dns::Resolve for SafePublicDnsResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            let lookup = tokio::net::lookup_host((host.as_str(), 0)).await?;
            let addrs: Vec<SocketAddr> = lookup.collect();
            if addrs.is_empty() {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::AddrNotAvailable,
                    "DNS lookup returned no addresses",
                )) as Box<dyn std::error::Error + Send + Sync>);
            }
            for addr in &addrs {
                if is_disallowed_ip(addr.ip()) {
                    return Err(Box::new(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        format!("resolved address {} is not a public IP", addr.ip()),
                    )) as Box<dyn std::error::Error + Send + Sync>);
                }
            }
            let iter: reqwest::dns::Addrs = Box::new(addrs.into_iter());
            Ok(iter)
        })
    }
}

fn build_http_client(timeout_secs: u64) -> Result<reqwest::Client, String> {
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
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(timeout_secs))
        .dns_resolver(Arc::new(SafePublicDnsResolver))
        .redirect(redirect_policy)
        .build()
        .map_err(|e| format!("failed to build HTTP client: {e}"))
}

pub async fn search_artwork_candidates(
    query: &str,
    steamgriddb_api_key: Option<&str>,
) -> Result<Vec<ArtworkCandidate>, String> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }

    let client = build_http_client(10)?;
    let sgdb_key = steamgriddb_api_key
        .map(str::trim)
        .filter(|key| !key.is_empty());

    let steam_fut = search_steam_store(&client, trimmed);
    let sgdb_fut = async {
        match sgdb_key {
            Some(key) => search_steamgriddb(&client, trimmed, key).await,
            None => Ok(Vec::new()),
        }
    };

    let (steam_res, sgdb_res) = tokio::join!(steam_fut, sgdb_fut);

    let mut combined = Vec::new();
    let mut errors = Vec::new();

    match sgdb_res {
        Ok(items) => combined.extend(items),
        Err(err) => errors.push(err),
    }

    match steam_res {
        Ok(items) => combined.extend(items),
        Err(err) => errors.push(err),
    }

    if combined.is_empty() && !errors.is_empty() {
        return Err(errors.join("; "));
    }

    Ok(combined)
}

async fn search_steam_store(
    client: &reqwest::Client,
    query: &str,
) -> Result<Vec<ArtworkCandidate>, String> {
    let url = reqwest::Url::parse_with_params(
        "https://store.steampowered.com/api/storesearch/",
        &[("term", query), ("l", "english"), ("cc", "US")],
    )
    .map_err(|e| format!("failed to build Steam search URL: {e}"))?;

    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Steam search request failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("Steam search returned HTTP {}", resp.status()));
    }

    let payload: SteamStoreSearchResponse = resp
        .json()
        .await
        .map_err(|e| format!("invalid Steam search response: {e}"))?;

    let mut candidates = Vec::new();
    for item in payload.items.into_iter().take(12) {
        let (cover_url, hero_url, logo_url) = if item.id > 0 {
            (
                format!(
                    "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{}/library_600x900_2x.jpg",
                    item.id
                ),
                Some(format!(
                    "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{}/library_hero.jpg",
                    item.id
                )),
                Some(format!(
                    "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{}/logo.png",
                    item.id
                )),
            )
        } else if let Some(tiny) = item
            .tiny_image
            .map(|s| s.trim().to_string())
            .filter(|s| validate_artwork_url(s).is_ok())
        {
            (tiny, None, None)
        } else {
            continue;
        };

        candidates.push(ArtworkCandidate {
            provider: "steam".to_string(),
            external_id: item.id.to_string(),
            title: item.name,
            cover_url,
            hero_url,
            logo_url,
            summary: None,
            genres: Vec::new(),
        });
    }

    Ok(candidates)
}

async fn search_steamgriddb(
    client: &reqwest::Client,
    query: &str,
    api_key: &str,
) -> Result<Vec<ArtworkCandidate>, String> {
    let encoded = encode_path_segment(query);
    let url = format!("https://www.steamgriddb.com/api/v2/search/autocomplete/{encoded}");
    let auth_header = HeaderValue::from_str(&format!("Bearer {api_key}"))
        .map_err(|_| "invalid SteamGridDB API key format".to_string())?;

    let resp = client
        .get(&url)
        .header(AUTHORIZATION, auth_header.clone())
        .send()
        .await
        .map_err(|e| format!("SteamGridDB search request failed: {e}"))?;

    let status = resp.status();
    if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
        return Err(format!(
            "SteamGridDB authentication failed (HTTP {status}): verify API key"
        ));
    }
    if !status.is_success() {
        return Err(format!("SteamGridDB search returned HTTP {status}"));
    }

    let payload: SgdbAutocompleteResponse = resp
        .json()
        .await
        .map_err(|e| format!("invalid SteamGridDB search response: {e}"))?;

    if !payload.success {
        if !payload.errors.is_empty() {
            return Err(format!("SteamGridDB error: {}", payload.errors.join(", ")));
        }
        return Ok(Vec::new());
    }

    let mut candidates = Vec::new();
    for game in payload.data.into_iter().take(5) {
        let grid_portrait_url = format!(
            "https://www.steamgriddb.com/api/v2/grids/game/{}?dimensions=600x900",
            game.id
        );
        let grid_any_url = format!("https://www.steamgriddb.com/api/v2/grids/game/{}", game.id);
        let hero_endpoint = format!("https://www.steamgriddb.com/api/v2/heroes/game/{}", game.id);
        let logo_endpoint = format!("https://www.steamgriddb.com/api/v2/logos/game/{}", game.id);

        let (portrait_res, hero_res, logo_res) = tokio::join!(
            fetch_sgdb_first_media(client, &grid_portrait_url, &auth_header),
            fetch_sgdb_first_media(client, &hero_endpoint, &auth_header),
            fetch_sgdb_first_media(client, &logo_endpoint, &auth_header),
        );

        let cover = match portrait_res {
            Some(url) => Some(url),
            None => fetch_sgdb_first_media(client, &grid_any_url, &auth_header).await,
        };

        let Some(cover_url) = cover else {
            continue;
        };

        candidates.push(ArtworkCandidate {
            provider: "steamgriddb".to_string(),
            external_id: game.id.to_string(),
            title: game.name,
            cover_url,
            hero_url: hero_res,
            logo_url: logo_res,
            summary: None,
            genres: Vec::new(),
        });
    }

    Ok(candidates)
}

async fn fetch_sgdb_first_media(
    client: &reqwest::Client,
    url: &str,
    auth_header: &HeaderValue,
) -> Option<String> {
    let resp = client
        .get(url)
        .header(AUTHORIZATION, auth_header.clone())
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let payload: SgdbMediaResponse = resp.json().await.ok()?;
    if !payload.success {
        return None;
    }
    payload
        .data
        .into_iter()
        .map(|item| item.url)
        .find(|candidate| validate_artwork_url(candidate).is_ok())
}

pub async fn download_and_cache_artwork(
    assets_root: &Path,
    game_id: &str,
    cover_url: Option<&str>,
    hero_url: Option<&str>,
) -> Result<CachedArtwork, String> {
    validate_game_id_segment(game_id)?;

    let cover_clean = cover_url.map(str::trim).filter(|s| !s.is_empty());
    let hero_clean = hero_url.map(str::trim).filter(|s| !s.is_empty());
    if cover_clean.is_none() && hero_clean.is_none() {
        return Ok(CachedArtwork {
            cover_rel_path: None,
            hero_rel_path: None,
            cover_data_url: None,
            hero_data_url: None,
        });
    }

    let client = build_http_client(15)?;
    let target_dir = resolve_game_assets_dir(assets_root, game_id);

    let mut result = CachedArtwork {
        cover_rel_path: None,
        hero_rel_path: None,
        cover_data_url: None,
        hero_data_url: None,
    };
    let mut cover_err: Option<String> = None;
    let mut hero_err: Option<String> = None;

    if let Some(url) = cover_clean {
        match download_image_with_fallbacks(&client, url).await {
            Ok((bytes, mime, ext)) => {
                let rel_path = write_cached_image(&target_dir, game_id, "cover", ext, &bytes)?;
                result.cover_rel_path = Some(rel_path);
                result.cover_data_url = Some(to_data_url(mime, &bytes));
            }
            Err(err) => {
                cover_err = Some(err);
            }
        }
    }

    if let Some(url) = hero_clean {
        match download_image_with_fallbacks(&client, url).await {
            Ok((bytes, mime, ext)) => {
                let rel_path = write_cached_image(&target_dir, game_id, "hero", ext, &bytes)?;
                result.hero_rel_path = Some(rel_path);
                result.hero_data_url = Some(to_data_url(mime, &bytes));
            }
            Err(err) => {
                hero_err = Some(err);
            }
        }
    }

    if result.cover_rel_path.is_none() && result.hero_rel_path.is_none() {
        let mut errs = Vec::new();
        if let Some(e) = cover_err {
            errs.push(format!("cover: {e}"));
        }
        if let Some(e) = hero_err {
            errs.push(format!("hero: {e}"));
        }
        return Err(errs.join("; "));
    }

    Ok(result)
}

async fn download_image_with_fallbacks(
    client: &reqwest::Client,
    primary_url: &str,
) -> Result<(Vec<u8>, &'static str, &'static str), String> {
    let urls = steam_fallback_urls(primary_url);
    let mut last_err = String::new();

    for url in urls {
        match download_single_image(client, &url).await {
            Ok(data) => return Ok(data),
            Err(err) => last_err = err,
        }
    }

    Err(last_err)
}

fn steam_fallback_urls(primary_url: &str) -> Vec<String> {
    let mut urls = vec![primary_url.to_string()];
    if let Some(prefix) = primary_url.strip_suffix("/library_600x900_2x.jpg") {
        urls.push(format!("{prefix}/library_600x900.jpg"));
        urls.push(format!("{prefix}/header.jpg"));
    } else if let Some(prefix) = primary_url.strip_suffix("/library_600x900.jpg") {
        urls.push(format!("{prefix}/header.jpg"));
    } else if let Some(prefix) = primary_url.strip_suffix("/library_hero.jpg") {
        urls.push(format!("{prefix}/header.jpg"));
    }
    urls
}

pub fn validate_artwork_url(raw: &str) -> Result<reqwest::Url, String> {
    let parsed = reqwest::Url::parse(raw).map_err(|e| format!("invalid artwork URL: {e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("artwork URL must use http:// or https://".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("artwork URL must not contain embedded credentials".to_string());
    }
    let Some(host_raw) = parsed.host_str() else {
        return Err("artwork URL is missing a host".to_string());
    };
    let host_unbracketed = host_raw.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = host_unbracketed.parse::<IpAddr>() {
        if is_disallowed_ip(ip) {
            return Err("artwork URL host is not a public address".to_string());
        }
        return Ok(parsed);
    }

    let domain = host_unbracketed.trim_end_matches('.').to_ascii_lowercase();
    if domain.is_empty()
        || domain == "localhost"
        || domain.ends_with(".localhost")
        || domain == "metadata.google.internal"
    {
        return Err("artwork URL host is not allowed".to_string());
    }
    Ok(parsed)
}

pub fn is_disallowed_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_disallowed_ipv4(v4),
        IpAddr::V6(v6) => is_disallowed_ipv6(v6),
    }
}

fn is_disallowed_ipv4(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();
    let is_cgnat = octets[0] == 100 && (octets[1] & 0xC0) == 64;
    let is_this_network = octets[0] == 0;
    is_this_network
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        || is_cgnat
}

fn is_disallowed_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_disallowed_ipv4(v4);
    }
    let first = ip.segments()[0];
    let is_unique_local = (first & 0xFE00) == 0xFC00;
    let is_link_local = (first & 0xFFC0) == 0xFE80;
    ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() || is_unique_local || is_link_local
}

async fn download_single_image(
    client: &reqwest::Client,
    url: &str,
) -> Result<(Vec<u8>, &'static str, &'static str), String> {
    let parsed_url = validate_artwork_url(url)?;

    let mut resp = client
        .get(parsed_url)
        .send()
        .await
        .map_err(|e| format!("failed to download artwork from {url}: {e}"))?;

    if let Some(remote) = resp.remote_addr()
        && is_disallowed_ip(remote.ip())
    {
        return Err("artwork host resolved to a disallowed address".to_string());
    }

    if !resp.status().is_success() {
        return Err(format!("artwork request returned HTTP {}", resp.status()));
    }

    if let Some(content_len) = resp.content_length()
        && content_len > MAX_DOWNLOAD_ARTWORK_BYTES as u64
    {
        return Err(format!(
            "artwork exceeds maximum size of {} bytes",
            MAX_DOWNLOAD_ARTWORK_BYTES
        ));
    }

    let header_mime = resp
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.split(';').next().unwrap_or("").trim().to_ascii_lowercase());

    if let Some(ref mime) = header_mime
        && !mime.is_empty()
        && !mime.starts_with("image/")
        && mime != "application/octet-stream"
    {
        return Err(format!("unsupported artwork content-type: {mime}"));
    }

    let mut buf = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("failed reading artwork body: {e}"))?
    {
        if buf.len().saturating_add(chunk.len()) > MAX_DOWNLOAD_ARTWORK_BYTES {
            return Err(format!(
                "artwork exceeds maximum size of {} bytes",
                MAX_DOWNLOAD_ARTWORK_BYTES
            ));
        }
        buf.extend_from_slice(&chunk);
    }

    if buf.is_empty() {
        return Err("artwork response body is empty".to_string());
    }

    let (mime, ext) = detect_image_magic(&buf)
        .ok_or_else(|| "downloaded file is not a supported image (jpeg, png, webp)".to_string())?;

    Ok((buf, mime, ext))
}

fn detect_image_magic(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Some(("image/jpeg", "jpg"));
    }
    if bytes.len() >= 8
        && bytes[0..8] == [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]
    {
        return Some(("image/png", "png"));
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(("image/webp", "webp"));
    }
    None
}

fn write_cached_image(
    target_dir: &Path,
    game_id: &str,
    kind: &str,
    ext: &str,
    bytes: &[u8],
) -> Result<String, String> {
    if let Some(parent) = target_dir.parent()
        && let Ok(meta) = fs::symlink_metadata(parent)
        && meta.file_type().is_symlink()
    {
        return Err("artwork assets directory must not be a symlink".to_string());
    }
    if let Ok(meta) = fs::symlink_metadata(target_dir)
        && meta.file_type().is_symlink()
    {
        return Err("game artwork directory must not be a symlink".to_string());
    }
    fs::create_dir_all(target_dir)
        .map_err(|e| format!("failed to create artwork directory: {e}"))?;
    clear_existing_variants(target_dir, kind);
    let filename = format!("{kind}.{ext}");
    let rel = format!("assets/{game_id}/{filename}");
    validate_safe_relative_path(&rel).map_err(|e| e.to_string())?;
    let dest = target_dir.join(&filename);
    if let Ok(meta) = fs::symlink_metadata(&dest)
        && meta.file_type().is_symlink()
    {
        return Err("artwork destination path must not be a symlink".to_string());
    }
    fs::write(&dest, bytes)
        .map_err(|e| format!("failed to write cached artwork {}: {e}", dest.display()))?;
    Ok(rel)
}

pub fn import_custom_artwork(
    assets_root: &Path,
    game_id: &str,
    kind: &str,
    source_file: &Path,
) -> Result<String, String> {
    validate_game_id_segment(game_id)?;

    let normalized_kind = match kind {
        "cover" | "hero" => kind,
        other => {
            return Err(format!(
                "unsupported artwork kind '{other}': expected 'cover' or 'hero'"
            ));
        }
    };

    let ext = source_file
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .ok_or_else(|| "artwork file must have a valid image extension".to_string())?;

    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
        return Err(format!(
            "unsupported artwork extension '.{ext}': allowed .png, .jpg, .jpeg, .webp"
        ));
    }

    let file = fs::File::open(source_file)
        .map_err(|e| format!("unable to open artwork file {}: {e}", source_file.display()))?;
    let meta = file
        .metadata()
        .map_err(|e| format!("unable to access artwork file {}: {e}", source_file.display()))?;
    if !meta.is_file() {
        return Err("selected artwork path is not a regular file".to_string());
    }
    if meta.len() == 0 {
        return Err("selected artwork file is empty".to_string());
    }
    if meta.len() > MAX_IMPORT_ARTWORK_BYTES {
        return Err(format!(
            "artwork file exceeds maximum size of {} bytes",
            MAX_IMPORT_ARTWORK_BYTES
        ));
    }

    let mut bytes = Vec::with_capacity(meta.len().min(MAX_IMPORT_ARTWORK_BYTES) as usize);
    file.take(MAX_IMPORT_ARTWORK_BYTES.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| format!("failed to read artwork file {}: {e}", source_file.display()))?;
    if bytes.is_empty() {
        return Err("selected artwork file is empty".to_string());
    }
    if bytes.len() as u64 > MAX_IMPORT_ARTWORK_BYTES {
        return Err(format!(
            "artwork file exceeds maximum size of {} bytes",
            MAX_IMPORT_ARTWORK_BYTES
        ));
    }

    let (_, detected_ext) = detect_image_magic(&bytes)
        .ok_or_else(|| "selected artwork file is not a valid image (jpeg, png, webp)".to_string())?;

    let target_dir = resolve_game_assets_dir(assets_root, game_id);
    write_cached_image(&target_dir, game_id, normalized_kind, detected_ext, &bytes)
}

fn clear_existing_variants(target_dir: &Path, kind: &str) {
    for ext in ["jpg", "jpeg", "png", "webp"] {
        let candidate = target_dir.join(format!("{kind}.{ext}"));
        if fs::symlink_metadata(&candidate).is_ok_and(|m| m.file_type().is_file()) {
            let _ = fs::remove_file(candidate);
        }
    }
}

fn resolve_game_assets_dir(assets_root: &Path, game_id: &str) -> PathBuf {
    if assets_root.file_name().is_some_and(|n| n == "assets") {
        assets_root.join(game_id)
    } else {
        assets_root.join("assets").join(game_id)
    }
}

fn validate_game_id_segment(game_id: &str) -> Result<(), String> {
    if game_id.is_empty()
        || game_id.len() > 128
        || game_id.trim() != game_id
        || game_id == "."
        || game_id == ".."
        || game_id.contains("..")
        || game_id.ends_with('.')
        || game_id.chars().any(|ch| {
            ch.is_control()
                || matches!(
                    ch,
                    '/' | '\\' | '\0' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
                )
        })
    {
        return Err(format!("invalid game_id for artwork path: {game_id}"));
    }

    let stem = game_id
        .split('.')
        .next()
        .unwrap_or("")
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    ) {
        return Err(format!("invalid game_id for artwork path: {game_id}"));
    }

    validate_safe_relative_path(&format!("assets/{game_id}/cover.jpg"))
        .map_err(|_| format!("invalid game_id for artwork path: {game_id}"))?;
    Ok(())
}

pub fn scan_root_games_folder_blocking(
    root_dir: &Path,
    existing_shared_folders: &[String],
) -> Result<Vec<BulkScanItem>, String> {
    let canonical_root = fs::canonicalize(root_dir)
        .map_err(|e| format!("unable to access root folder {}: {e}", root_dir.display()))?;
    if !canonical_root.is_dir() {
        return Err("selected root path is not a directory".to_string());
    }

    let mut shared_keys: HashSet<String> = HashSet::new();
    for raw in existing_shared_folders {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        shared_keys.insert(normalize_path_key(trimmed));
        if let Ok(canon) = fs::canonicalize(trimmed) {
            let clean = strip_windows_verbatim_prefix(&canon.to_string_lossy());
            shared_keys.insert(normalize_path_key(&clean));
        }
    }

    let entries = fs::read_dir(&canonical_root)
        .map_err(|e| format!("failed to read root folder {}: {e}", canonical_root.display()))?;

    let mut items = Vec::new();
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_dir() {
            continue;
        }

        let dir_name = entry.file_name().to_string_lossy().to_string();
        if should_skip_root_subdir(&dir_name) {
            continue;
        }

        let Ok(child_canonical) = fs::canonicalize(entry.path()) else {
            continue;
        };
        if !child_canonical.is_dir() {
            continue;
        }

        if let Some(scanned) = scan_child_game_dir(&child_canonical, &dir_name, &shared_keys) {
            items.push(scanned);
        }
    }

    items.sort_by(|a, b| {
        a.suggested_title
            .to_ascii_lowercase()
            .cmp(&b.suggested_title.to_ascii_lowercase())
    });

    Ok(items)
}

fn should_skip_root_subdir(name: &str) -> bool {
    if name.is_empty() || name.starts_with('.') {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "$recycle.bin"
            | "system volume information"
            | "_commonredist"
            | "node_modules"
            | "__macosx"
            | "lost+found"
    )
}

fn scan_child_game_dir(
    canonical: &Path,
    dir_name: &str,
    shared_keys: &HashSet<String>,
) -> Option<BulkScanItem> {
    let suggested_title = if dir_name.trim().is_empty() {
        "Local Game".to_string()
    } else {
        dir_name.to_string()
    };
    let suggested_game_id = slugify_game_id(&suggested_title);

    let mut total_size_bytes = 0u64;
    let mut file_count = 0usize;
    let mut candidates: Vec<(usize, String)> = Vec::new();
    let mut stack: Vec<(PathBuf, usize)> = vec![(canonical.to_path_buf(), 0)];

    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                let inside_app = path
                    .file_name()
                    .map(|n| n.to_string_lossy().ends_with(".app"))
                    .unwrap_or(false);
                if inside_app && depth <= 3 {
                    collect_macos_app_executables(canonical, &path, &mut candidates);
                }
                stack.push((path, depth.saturating_add(1)));
            } else if file_type.is_file() {
                file_count = file_count.saturating_add(1);
                if let Ok(meta) = entry.metadata() {
                    total_size_bytes = total_size_bytes.saturating_add(meta.len());
                    if depth <= 3
                        && is_candidate_executable(&path, &meta)
                        && let Ok(rel) = path.strip_prefix(canonical)
                    {
                        let rel_str = rel.to_string_lossy().replace('\\', "/");
                        if validate_safe_relative_path(&rel_str).is_ok() {
                            candidates.push((depth, rel_str));
                        }
                    }
                }
            }
        }
    }

    if candidates.is_empty() {
        return None;
    }

    let title_lower = suggested_title.to_ascii_lowercase();
    let title_compact: String = title_lower
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();

    candidates.sort_by_key(|(depth, rel)| {
        let lower = rel.to_ascii_lowercase();
        let file_name = Path::new(&lower)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let file_compact: String = file_name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        let deprioritize = is_helper_or_uninstaller(&file_name) || has_redist_path_segment(&lower);
        let matches_title = (!title_lower.is_empty() && file_name.contains(&title_lower))
            || (!title_compact.is_empty() && file_compact.contains(&title_compact));
        let is_exe = lower.ends_with(".exe");
        (deprioritize, !matches_title, !is_exe, *depth, rel.clone())
    });

    let mut executables = Vec::new();
    for (_, rel) in candidates {
        if !executables.contains(&rel) {
            executables.push(rel);
        }
    }

    let folder_path = strip_windows_verbatim_prefix(&canonical.to_string_lossy());
    let already_shared = shared_keys.contains(&normalize_path_key(&folder_path));

    Some(BulkScanItem {
        folder_path,
        suggested_title,
        suggested_game_id,
        platform: detect_current_platform().to_string(),
        total_size_bytes,
        file_count,
        executables,
        already_shared,
    })
}

fn strip_windows_verbatim_prefix(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        if rest.len() >= 4 && rest[..4].eq_ignore_ascii_case(r"UNC\") {
            return format!(r"\\{}", &rest[4..]);
        }
        return rest.to_string();
    }
    raw.to_string()
}

fn normalize_path_key(raw: &str) -> String {
    let stripped = strip_windows_verbatim_prefix(raw.trim());
    #[cfg(target_os = "windows")]
    {
        stripped
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    }
    #[cfg(target_os = "macos")]
    {
        stripped.trim_end_matches('/').to_lowercase()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        stripped.trim_end_matches('/').to_string()
    }
}

fn collect_macos_app_executables(
    root: &Path,
    app_bundle: &Path,
    candidates: &mut Vec<(usize, String)>,
) {
    let macos_dir = app_bundle.join("Contents").join("MacOS");
    let Ok(entries) = fs::read_dir(macos_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(resolved) = fs::canonicalize(&path) else {
            continue;
        };
        if resolved.is_file()
            && resolved.starts_with(root)
            && let Ok(rel) = path.strip_prefix(root)
        {
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            if validate_safe_relative_path(&rel_str).is_ok() {
                candidates.push((0, rel_str));
            }
        }
    }
}

fn is_candidate_executable(path: &Path, metadata: &fs::Metadata) -> bool {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if matches!(ext.as_str(), "exe" | "bat" | "cmd" | "sh" | "appimage") {
        return true;
    }
    if matches!(
        ext.as_str(),
        "dll"
            | "so"
            | "dylib"
            | "txt"
            | "md"
            | "json"
            | "ini"
            | "cfg"
            | "png"
            | "jpg"
            | "jpeg"
            | "webp"
            | "pak"
            | "dat"
            | "zip"
            | "log"
            | "xml"
            | "ico"
            | "pdf"
            | "html"
            | "css"
            | "js"
    ) {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        false
    }
}

fn is_helper_or_uninstaller(file_name_lower: &str) -> bool {
    const IGNORE_TOKENS: &[&str] = &[
        "unins",
        "uninstall",
        "crash",
        "crashhandler",
        "reporter",
        "updater",
        "vcredist",
        "redist",
        "dxsetup",
        "prereq",
        "cleanup",
        "helper",
        "unitycrashhandler",
        "ue4prereq",
        "ueprereq",
        "easyanticheat_setup",
        "vc_redist",
    ];
    IGNORE_TOKENS
        .iter()
        .any(|token| file_name_lower.contains(token))
}

fn has_redist_path_segment(rel_lower: &str) -> bool {
    rel_lower.split('/').any(|seg| {
        matches!(
            seg,
            "_commonredist" | "redist" | "redistributables" | "directx" | "vcredist" | "dotnet"
        )
    })
}

fn slugify_game_id(raw: &str) -> String {
    let mut slug = String::with_capacity(raw.len());
    let mut last_hyphen = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            last_hyphen = false;
        } else if !last_hyphen && !slug.is_empty() {
            slug.push('-');
            last_hyphen = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        "local-game".to_string()
    } else {
        slug
    }
}

fn detect_current_platform() -> &'static str {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        "macos-arm64"
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        "macos-x64"
    }
    #[cfg(target_os = "windows")]
    {
        "windows-x64"
    }
    #[cfg(target_os = "linux")]
    {
        "linux-x64"
    }
    #[cfg(not(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        target_os = "windows",
        target_os = "linux"
    )))]
    {
        "unknown"
    }
}

fn encode_path_segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn to_data_url(mime: &str, bytes: &[u8]) -> String {
    format!("data:{mime};base64,{}", encode_base64(bytes))
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut i = 0;
    while i < input.len() {
        let b0 = input[i];
        let b1 = if i + 1 < input.len() { input[i + 1] } else { 0 };
        let b2 = if i + 2 < input.len() { input[i + 2] } else { 0 };
        let triple = ((b0 as u32) << 16) | ((b1 as u32) << 8) | (b2 as u32);

        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if i + 1 < input.len() {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if i + 2 < input.len() {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        i += 3;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_encodes_rfc4648_vectors() {
        assert_eq!(encode_base64(b""), "");
        assert_eq!(encode_base64(b"f"), "Zg==");
        assert_eq!(encode_base64(b"fo"), "Zm8=");
        assert_eq!(encode_base64(b"foo"), "Zm9v");
        assert_eq!(encode_base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn encodes_path_segment_safely() {
        assert_eq!(encode_path_segment("Half-Life 2: EP1"), "Half-Life%202%3A%20EP1");
    }

    #[test]
    fn steam_cover_url_falls_back_to_header() {
        let urls = steam_fallback_urls(
            "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/440/library_600x900_2x.jpg",
        );
        assert_eq!(urls.len(), 3);
        assert!(urls[1].ends_with("/library_600x900.jpg"));
        assert!(urls[2].ends_with("/header.jpg"));
    }

    #[test]
    fn import_custom_artwork_validates_and_copies() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!("peerdeck-meta-test-{stamp}"));
        let source_root = base.join("source");
        fs::create_dir_all(&source_root).unwrap();

        let src_png = base.join("custom.png");
        fs::write(&src_png, [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]).unwrap();

        let rel = import_custom_artwork(&source_root, "hollow-knight", "cover", &src_png).unwrap();
        assert_eq!(rel, "assets/hollow-knight/cover.png");
        assert!(source_root.join(&rel).is_file());

        let bad_kind = import_custom_artwork(&source_root, "hollow-knight", "banner", &src_png);
        assert!(bad_kind.is_err());

        let bad_id = import_custom_artwork(&source_root, "../escape", "cover", &src_png);
        assert!(bad_id.is_err());

        let bad_ext_file = base.join("notes.txt");
        fs::write(&bad_ext_file, b"hello").unwrap();
        let bad_ext = import_custom_artwork(&source_root, "hollow-knight", "hero", &bad_ext_file);
        assert!(bad_ext.is_err());

        let spoofed_png = base.join("spoofed.png");
        fs::write(&spoofed_png, b"<html>not an image</html>").unwrap();
        let bad_magic = import_custom_artwork(&source_root, "hollow-knight", "hero", &spoofed_png);
        assert!(bad_magic.is_err());

        let reserved_id = import_custom_artwork(&source_root, "CON", "cover", &src_png);
        assert!(reserved_id.is_err());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn validates_artwork_urls_against_ssrf_and_bad_schemes() {
        assert!(
            validate_artwork_url(
                "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/440/header.jpg"
            )
            .is_ok()
        );
        assert!(validate_artwork_url("file:///etc/passwd").is_err());
        assert!(validate_artwork_url("ftp://example.com/a.jpg").is_err());
        assert!(validate_artwork_url("http://127.0.0.1/secret.png").is_err());
        assert!(validate_artwork_url("http://0.0.0.1/this-net.png").is_err());
        assert!(validate_artwork_url("http://[::ffff:0.0.0.1]/this-net.png").is_err());
        assert!(validate_artwork_url("http://localhost:8080/a.png").is_err());
        assert!(validate_artwork_url("http://169.254.169.254/latest/meta-data/").is_err());
        assert!(validate_artwork_url("http://10.0.0.1/internal.jpg").is_err());
        assert!(validate_artwork_url("http://192.168.1.10/internal.jpg").is_err());
        assert!(validate_artwork_url("http://[::1]/local.jpg").is_err());
        assert!(validate_artwork_url("http://[::ffff:127.0.0.1]/local.jpg").is_err());
        assert!(validate_artwork_url("https://user:pass@example.com/a.jpg").is_err());
    }

    #[test]
    fn detects_only_valid_image_magic_bytes() {
        assert_eq!(
            detect_image_magic(&[0xFF, 0xD8, 0xFF, 0xE0]),
            Some(("image/jpeg", "jpg"))
        );
        assert_eq!(
            detect_image_magic(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]),
            Some(("image/png", "png"))
        );
        assert_eq!(
            detect_image_magic(b"RIFF\x00\x00\x00\x00WEBP"),
            Some(("image/webp", "webp"))
        );
        assert_eq!(detect_image_magic(b"<html>not image</html>"), None);
        assert_eq!(detect_image_magic(b""), None);
    }

    #[test]
    fn strips_windows_verbatim_prefixes() {
        assert_eq!(
            strip_windows_verbatim_prefix(r"\\?\C:\Games\Space Miner"),
            r"C:\Games\Space Miner"
        );
        assert_eq!(
            strip_windows_verbatim_prefix(r"\\?\UNC\nas\Games\Space Miner"),
            r"\\nas\Games\Space Miner"
        );
        assert_eq!(
            strip_windows_verbatim_prefix("/Users/alex/Games/Space Miner"),
            "/Users/alex/Games/Space Miner"
        );
    }

    #[test]
    fn bulk_scanner_filters_and_ranks_games() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("peerdeck-bulk-test-{stamp}"));
        fs::create_dir_all(root.join(".hidden-game")).unwrap();
        fs::write(root.join(".hidden-game/run.exe"), b"bin").unwrap();

        fs::create_dir_all(root.join("_CommonRedist")).unwrap();
        fs::write(root.join("_CommonRedist/vcredist.exe"), b"bin").unwrap();

        fs::create_dir_all(root.join("EmptyFolder")).unwrap();
        fs::write(root.join("EmptyFolder/readme.txt"), b"docs").unwrap();

        let game_a = root.join("Space Miner");
        fs::create_dir_all(game_a.join("bin")).unwrap();
        fs::write(game_a.join("unins000.exe"), b"unins").unwrap();
        fs::write(game_a.join("UnityCrashHandler64.exe"), b"crash").unwrap();
        fs::write(game_a.join("bin/SpaceMiner.exe"), b"game-binary").unwrap();
        fs::write(game_a.join("data.pak"), vec![1u8; 512]).unwrap();

        let shared = vec![game_a.to_string_lossy().to_string()];
        let results = scan_root_games_folder_blocking(&root, &shared).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].suggested_title, "Space Miner");
        assert_eq!(results[0].suggested_game_id, "space-miner");
        assert_eq!(results[0].executables[0], "bin/SpaceMiner.exe");
        assert_eq!(results[0].file_count, 4);
        assert!(results[0].already_shared);

        let _ = fs::remove_dir_all(&root);
    }
}
