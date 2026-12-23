use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use opendepot_store::{
    CachedGameMetadata, ExternalDownloadRecord, Store, clean_release_title, normalize_game_title,
    parse_human_file_size,
};
use opendepot_trust::sha256_bytes;
use reqwest::redirect::Policy;
use serde::Deserialize;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::metadata::{
    ArtworkCandidate, SafePublicDnsResolver, is_disallowed_ip, search_artwork_candidates,
    validate_artwork_url,
};
use crate::models::HydratedMetadataView;

pub const MAX_EXTERNAL_JSON_BYTES: usize = 50 * 1024 * 1024;
const MAX_EXTERNAL_ENTRIES: usize = 50_000;
const MAX_HYDRATE_BATCH: usize = 12;
const MAX_HYDRATE_CONCURRENCY: usize = 4;
const MAX_STEAM_APPDETAILS_BYTES: usize = 4 * 1024 * 1024;
const MAX_STEAM_SCREENSHOTS: usize = 8;
const USER_AGENT: &str = "PeerDeck/0.1";

#[derive(Debug, Deserialize)]
pub struct HydraSourceJson {
    pub name: String,
    #[serde(default)]
    pub downloads: Vec<HydraDownloadJson>,
    #[serde(default)]
    pub root_keys: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
pub struct HydraDownloadJson {
    pub title: String,
    #[serde(default)]
    pub file_size: Option<String>,
    #[serde(default, rename = "fileSize")]
    pub file_size_camel: Option<String>,
    #[serde(default)]
    pub uris: Vec<String>,
    #[serde(default)]
    pub upload_date: Option<String>,
    #[serde(default, rename = "uploadDate")]
    pub upload_date_camel: Option<String>,
}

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

pub fn parse_hydra_source_bytes(
    source_id: &str,
    bytes: &[u8],
) -> Result<(String, Vec<ExternalDownloadRecord>), String> {
    if bytes.len() > MAX_EXTERNAL_JSON_BYTES {
        return Err(format!(
            "external source payload exceeds maximum size of {} bytes",
            MAX_EXTERNAL_JSON_BYTES
        ));
    }

    let parsed: HydraSourceJson = serde_json::from_slice(bytes)
        .map_err(|e| format!("invalid external source JSON: {e}"))?;

    if parsed.root_keys.is_some() {
        return Err("document is a Peerdeck source manifest, not an external JSON feed".to_string());
    }

    let source_name = parsed.name.trim().to_string();
    if source_name.is_empty() {
        return Err("external source JSON is missing a non-empty name".to_string());
    }

    let mut records = Vec::with_capacity(parsed.downloads.len().min(MAX_EXTERNAL_ENTRIES));
    for entry in parsed.downloads {
        if records.len() >= MAX_EXTERNAL_ENTRIES {
            break;
        }
        let raw_title = entry.title.trim().to_string();
        if raw_title.is_empty() {
            continue;
        }
        let valid_uris: Vec<String> = entry
            .uris
            .into_iter()
            .map(|u| u.trim().to_string())
            .filter(|u| is_valid_external_uri(u))
            .collect();
        if valid_uris.is_empty() {
            continue;
        }

        let clean_title = clean_release_title(&raw_title);
        let normalized_title = normalize_game_title(&raw_title);
        if normalized_title.is_empty() {
            continue;
        }

        let file_size_text = entry
            .file_size
            .or(entry.file_size_camel)
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let file_size_bytes = parse_human_file_size(&file_size_text);
        let upload_date = entry
            .upload_date
            .or(entry.upload_date_camel)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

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

    Ok((source_name, records))
}

fn build_safe_http_client(timeout_secs: u64) -> Result<reqwest::Client, String> {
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
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(timeout_secs))
        .dns_resolver(Arc::new(SafePublicDnsResolver))
        .redirect(redirect_policy)
        .build()
        .map_err(|e| format!("failed to build HTTP client: {e}"))
}

pub async fn fetch_hydra_source_json(
    url: &str,
) -> Result<(String, String, Vec<ExternalDownloadRecord>), String> {
    let trimmed = url.trim();
    let parsed_url = validate_artwork_url(trimmed)?;
    let client = build_safe_http_client(60)?;

    let mut resp = client
        .get(parsed_url)
        .send()
        .await
        .map_err(|e| format!("failed to fetch external JSON source: {e}"))?;

    if let Some(remote) = resp.remote_addr()
        && is_disallowed_ip(remote.ip())
    {
        return Err("external source host resolved to a disallowed address".to_string());
    }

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

    let source_id = compute_external_source_id(trimmed);
    let sid_clone = source_id.clone();
    let (name, records) =
        tokio::task::spawn_blocking(move || parse_hydra_source_bytes(&sid_clone, &buf))
            .await
            .map_err(|e| format!("external source parse task failed: {e}"))??;

    Ok((source_id, name, records))
}

pub async fn hydrate_batch_metadata(
    store: &Arc<Store>,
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
        if unique_items.len() >= MAX_HYDRATE_BATCH {
            break;
        }
    }

    let mut results = Vec::with_capacity(unique_items.len());
    let mut misses = Vec::new();

    for (norm, query_title) in unique_items {
        match store.get_cached_metadata(&norm) {
            Ok(Some(cached)) => {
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
            let _permit = sem.acquire_owned().await.ok()?;
            let meta = fetch_and_cache_single_metadata(
                &store_clone,
                client_for_task.as_ref(),
                &norm,
                &query_title,
                sgdb_for_task.as_deref(),
            )
            .await;
            Some(cached_to_view(meta))
        });
    }

    while let Some(joined) = join_set.join_next().await {
        if let Ok(Some(view)) = joined {
            results.push(view);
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
        if cached.screenshots.is_empty()
            && let Some(app_id) = cached.steam_app_id
            && let Ok(http) = build_safe_http_client(8)
            && let Some(details) = fetch_steam_app_details(&http, app_id).await
        {
            apply_steam_details_to_cached(&mut cached, app_id, details);
            cached.fetched_at = Utc::now();
            let _ = store.upsert_cached_metadata(&cached);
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
    let meta = fetch_and_cache_single_metadata(
        store,
        http_client.as_ref(),
        &norm,
        &query_title,
        sgdb_key,
    )
    .await;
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
    Some(ParsedSteamDetails {
        name: data.name.clone(),
        short_description: data.short_description.clone(),
        header_image,
        genres,
        screenshots,
        release_date,
        developer,
        metacritic_score,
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
    fn parse_hydra_json_rejects_empty_name() {
        let bad = br#"{"name": "   ", "downloads": []}"#;
        let err = parse_hydra_source_bytes("ext-test003", bad).unwrap_err();
        assert!(err.contains("name"));
    }
}
