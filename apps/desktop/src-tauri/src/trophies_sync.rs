use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use opendepot_p2p::{AppChannelHandler, IrohNode};
use opendepot_saves::{
    GameTrophyState, MAX_TROPHY_WIRE_BYTES, TrophyDefinition, TrophyTier, TrophyUnlockedEvent,
    export_trophy_progress_bytes, import_and_merge_trophy_progress, load_game_trophies,
    summarize_trophies, tier_from_rarity,
};
use opendepot_social::{PresenceActivity, SocialStore};
use opendepot_store::{CachedGameMetadata, Store, clean_release_title, normalize_game_title};
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};
use tokio::sync::Mutex as AsyncMutex;
use tokio::task::JoinSet;
use tracing::debug;
use walkdir::WalkDir;

use crate::commands_social_saves::is_authorized_save_peer;
use crate::metadata::{SafePublicDnsResolver, is_disallowed_ip, validate_artwork_url};
use crate::models::{
    GameTrophiesView, GameTrophyProgressRow, RecentTrophyUnlockView, TrophyShowcaseView, TrophyView,
};
use crate::state::{
    AppState, emit_if_window_exists, resolve_artwork_display_url_for_dir, validate_safe_id_segment,
};

pub const CHANNEL_TROPHIES: &str = "peerdeck/trophies/v1";

const MAX_TROPHY_RPC_PAYLOAD_BYTES: usize = 8 * 1024 * 1024;
const MAX_TROPHY_RESPONSE_BYTES: usize = 8 * 1024 * 1024 + 4096;
const MAX_STEAM_HTTP_BODY_BYTES: usize = 4 * 1024 * 1024;
const TROPHY_RPC_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_TROPHY_SYNC_PEERS: usize = 8;
const DEFAULT_RARITY_PERCENT: f64 = 25.0;
const USER_AGENT: &str = "PeerDeck/0.1";
const MAX_SAVE_SCAN_DEPTH: usize = 4;
const MAX_SAVE_SCAN_ENTRIES: usize = 512;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum TrophyRpcRequest {
    Pull {
        game_id: String,
    },
    Push {
        game_id: String,
        progress_hex: String,
    },
    Summary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum TrophyRpcResponse {
    Progress {
        progress_hex: String,
    },
    Ack,
    Summary {
        level: u32,
        total_points: u64,
        total_unlocked: usize,
        platinum_count: usize,
        gold_count: usize,
        silver_count: usize,
        bronze_count: usize,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct TrophyUnlockedPayload {
    #[serde(rename = "gameTitle")]
    pub game_title: String,
    pub trophy: TrophyView,
}

#[derive(Debug, Deserialize)]
struct SteamGlobalPercentagesEnvelope {
    #[serde(default)]
    achievementpercentages: Option<SteamGlobalPercentagesInner>,
}

#[derive(Debug, Deserialize)]
struct SteamGlobalPercentagesInner {
    #[serde(default)]
    achievements: Vec<SteamGlobalPercentageItem>,
}

#[derive(Debug, Deserialize)]
struct SteamGlobalPercentageItem {
    name: String,
    percent: serde_json::Value,
}

#[derive(Debug, Deserialize)]
struct SteamStoreSearchEnvelope {
    #[serde(default)]
    items: Vec<SteamStoreSearchItem>,
}

#[derive(Debug, Deserialize)]
struct SteamStoreSearchItem {
    id: u64,
    name: String,
}

pub fn make_trophies_channel_handler(
    store: Arc<Store>,
    trophies_dir: PathBuf,
    social_store: Arc<AsyncMutex<SocialStore>>,
) -> AppChannelHandler {
    Arc::new(move |remote_peer_id: String, payload: Vec<u8>| {
        let store = Arc::clone(&store);
        let trophies_dir = trophies_dir.clone();
        let social_store = Arc::clone(&social_store);

        Box::pin(async move {
            if payload.len() > MAX_TROPHY_RPC_PAYLOAD_BYTES {
                return Err("trophy rpc payload exceeds size limit".to_string());
            }

            let authorized = {
                let guard = social_store.lock().await;
                is_authorized_save_peer(&guard, &remote_peer_id, "")
            };
            if !authorized {
                return Err("unauthorized peer for trophy sync".to_string());
            }

            let request: TrophyRpcRequest = serde_json::from_slice(&payload)
                .map_err(|e| format!("invalid trophy rpc payload: {e}"))?;

            match request {
                TrophyRpcRequest::Pull { game_id } => {
                    validate_safe_id_segment(&game_id)?;
                    let dir = trophies_dir.clone();
                    let gid = game_id.clone();
                    let progress_bytes = tokio::task::spawn_blocking(move || {
                        export_trophy_progress_bytes(&dir, &gid)
                    })
                    .await
                    .map_err(|e| format!("trophy export task failed: {e}"))?
                    .map_err(|e| format!("failed to export trophy progress: {e}"))?;

                    let response = TrophyRpcResponse::Progress {
                        progress_hex: hex::encode(progress_bytes),
                    };
                    serde_json::to_vec(&response)
                        .map_err(|e| format!("failed to serialize trophy response: {e}"))
                }
                TrophyRpcRequest::Push {
                    game_id,
                    progress_hex,
                } => {
                    validate_safe_id_segment(&game_id)?;
                    if progress_hex.len() > MAX_TROPHY_WIRE_BYTES * 2 {
                        return Err("trophy progress payload exceeds size limit".to_string());
                    }
                    let progress_bytes = hex::decode(&progress_hex)
                        .map_err(|e| format!("invalid trophy progress hex: {e}"))?;
                    if progress_bytes.len() > MAX_TROPHY_WIRE_BYTES {
                        return Err("trophy progress bytes exceed size limit".to_string());
                    }

                    let install_dir = resolve_install_dir_by_game_id(&store, &trophies_dir, &game_id);
                    let dir = trophies_dir.clone();
                    let gid = game_id.clone();
                    tokio::task::spawn_blocking(move || {
                        import_and_merge_trophy_progress(&install_dir, &dir, &gid, &progress_bytes)
                    })
                    .await
                    .map_err(|e| format!("trophy merge task failed: {e}"))?
                    .map_err(|e| format!("failed to merge incoming trophy progress: {e}"))?;

                    serde_json::to_vec(&TrophyRpcResponse::Ack)
                        .map_err(|e| format!("failed to serialize trophy ack: {e}"))
                }
                TrophyRpcRequest::Summary => {
                    let store_for_task = Arc::clone(&store);
                    let dir = trophies_dir.clone();
                    let summary_resp = tokio::task::spawn_blocking(move || {
                        compute_local_trophy_summary_blocking(&store_for_task, &dir)
                    })
                    .await
                    .map_err(|e| format!("trophy summary task failed: {e}"))??;

                    serde_json::to_vec(&summary_resp)
                        .map_err(|e| format!("failed to serialize trophy summary: {e}"))
                }
            }
        })
    })
}

fn resolve_install_dir_by_game_id(
    store: &Store,
    trophies_dir: &Path,
    game_id: &str,
) -> PathBuf {
    if let Ok(installed_list) = store.list_installed_games()
        && let Some(found) = installed_list.into_iter().find(|g| g.game_id == game_id)
    {
        return PathBuf::from(found.install_path);
    }
    trophies_dir.join("_uninstalled")
}

fn build_steam_http_client() -> Result<reqwest::Client, String> {
    let redirect_policy = Policy::custom(|attempt| {
        if attempt.previous().len() >= 5 {
            return attempt.error("too many redirects");
        }
        if attempt.url().scheme() != "https" {
            return attempt.error("redirect must use https://");
        }
        if let Err(msg) = validate_artwork_url(attempt.url().as_str()) {
            return attempt.error(msg);
        }
        attempt.follow()
    });
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(10))
        .dns_resolver(Arc::new(SafePublicDnsResolver))
        .redirect(redirect_policy)
        .build()
        .map_err(|e| format!("failed to build Steam HTTP client: {e}"))
}

async fn fetch_bounded_https_bytes(
    client: &reqwest::Client,
    url: &str,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    let parsed = validate_artwork_url(url)?;
    if parsed.scheme() != "https" {
        return Err("Steam endpoint URL must use https://".to_string());
    }

    let mut resp = client
        .get(parsed)
        .send()
        .await
        .map_err(|e| format!("HTTP request failed: {e}"))?;

    if let Some(remote) = resp.remote_addr()
        && is_disallowed_ip(remote.ip())
    {
        return Err("remote host resolved to a disallowed IP address".to_string());
    }

    if !resp.status().is_success() {
        return Err(format!("HTTP request returned status {}", resp.status()));
    }

    if let Some(content_len) = resp.content_length()
        && content_len > max_bytes as u64
    {
        return Err(format!("response exceeds maximum size of {max_bytes} bytes"));
    }

    let mut buf = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("failed reading HTTP body: {e}"))?
    {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err(format!("response exceeds maximum size of {max_bytes} bytes"));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

async fn fetch_steam_global_rarities(
    client: &reqwest::Client,
    app_id: u64,
) -> HashMap<String, f64> {
    let url = format!(
        "https://api.steampowered.com/ISteamUserStats/GetGlobalAchievementPercentagesForApp/v2/?gameid={app_id}"
    );
    let Ok(bytes) = fetch_bounded_https_bytes(client, &url, MAX_STEAM_HTTP_BODY_BYTES).await else {
        return HashMap::new();
    };
    let Ok(envelope) = serde_json::from_slice::<SteamGlobalPercentagesEnvelope>(&bytes) else {
        return HashMap::new();
    };
    let Some(inner) = envelope.achievementpercentages else {
        return HashMap::new();
    };

    let mut map = HashMap::with_capacity(inner.achievements.len());
    for item in inner.achievements {
        let name = item.name.trim();
        if name.is_empty() {
            continue;
        }
        let parsed_pct = match &item.percent {
            serde_json::Value::Number(n) => n.as_f64(),
            serde_json::Value::String(s) => s.trim().parse::<f64>().ok(),
            _ => None,
        };
        if let Some(pct) = parsed_pct.filter(|v| v.is_finite()) {
            map.insert(name.to_string(), pct.clamp(0.0, 100.0));
        }
    }
    map
}

pub async fn hydrate_steam_trophy_schema(app_id: u64) -> Result<Vec<TrophyDefinition>, String> {
    if app_id == 0 {
        return Ok(Vec::new());
    }
    let client = build_steam_http_client()?;
    let xml_url = format!("https://steamcommunity.com/stats/{app_id}/achievements/?xml=1");

    let (rarity_map, xml_res) = tokio::join!(
        fetch_steam_global_rarities(&client, app_id),
        fetch_bounded_https_bytes(&client, &xml_url, MAX_STEAM_HTTP_BODY_BYTES),
    );

    let xml_bytes = match xml_res {
        Ok(bytes) => bytes,
        Err(err) => {
            debug!(app_id, error = %err, "steam achievement XML unavailable");
            return Ok(Vec::new());
        }
    };
    let xml_text = String::from_utf8_lossy(&xml_bytes);
    Ok(parse_steam_achievements_xml(&xml_text, &rarity_map))
}

pub fn parse_steam_achievements_xml(
    xml: &str,
    rarity_map: &HashMap<String, f64>,
) -> Vec<TrophyDefinition> {
    let lower_rarity: HashMap<String, f64> = rarity_map
        .iter()
        .map(|(k, v)| (k.to_ascii_lowercase(), *v))
        .collect();

    let xml_lower = xml.to_ascii_lowercase();
    let mut definitions = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut cursor = 0usize;

    while let Some(rel_start) = xml_lower[cursor..].find("<achievement") {
        let tag_start = cursor + rel_start;
        let after_name = tag_start + "<achievement".len();
        let next_byte = xml_lower.as_bytes().get(after_name).copied();
        if !matches!(next_byte, Some(b'>' | b' ' | b'\t' | b'\r' | b'\n' | b'/')) {
            cursor = after_name;
            continue;
        }
        let Some(rel_open_end) = xml_lower[after_name..].find('>') else {
            break;
        };
        let open_end = after_name + rel_open_end;
        if xml_lower[after_name..open_end].trim_end().ends_with('/') {
            cursor = open_end + 1;
            continue;
        }
        let body_start = open_end + 1;
        let Some(rel_close) = xml_lower[body_start..].find("</achievement>") else {
            break;
        };
        let body_end = body_start + rel_close;
        let block = &xml[body_start..body_end];
        let block_lower = &xml_lower[body_start..body_end];
        cursor = body_end + "</achievement>".len();

        let apiname = extract_xml_tag_value(block, block_lower, "apiname")
            .unwrap_or_default()
            .trim()
            .to_string();
        if apiname.is_empty() || !seen_ids.insert(apiname.clone()) {
            continue;
        }

        let name = extract_xml_tag_value(block, block_lower, "name")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| apiname.clone());

        let description = extract_xml_tag_value(block, block_lower, "description")
            .map(|s| s.trim().to_string())
            .unwrap_or_default();

        let icon_url = extract_xml_tag_value(block, block_lower, "iconclosed")
            .and_then(|raw| validate_https_icon_url(&raw));
        let icon_gray_url = extract_xml_tag_value(block, block_lower, "iconopen")
            .and_then(|raw| validate_https_icon_url(&raw));

        let rarity_percent = rarity_map
            .get(&apiname)
            .copied()
            .or_else(|| lower_rarity.get(&apiname.to_ascii_lowercase()).copied())
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(0.0, 100.0))
            .unwrap_or(DEFAULT_RARITY_PERCENT);

        definitions.push(TrophyDefinition {
            id: apiname,
            title: name,
            hidden: description.trim().is_empty(),
            description,
            tier: tier_from_rarity(rarity_percent),
            icon_path: None,
            icon_url,
            icon_gray_url,
            global_rarity_percent: Some(rarity_percent),
        });
    }

    definitions
}

fn extract_xml_tag_value(block: &str, block_lower: &str, tag_lower: &str) -> Option<String> {
    let open_pattern = format!("<{tag_lower}");
    let close_pattern = format!("</{tag_lower}>");
    let mut search_from = 0usize;

    while let Some(rel) = block_lower[search_from..].find(&open_pattern) {
        let start = search_from + rel;
        let after_tag = start + open_pattern.len();
        let next_byte = block_lower.as_bytes().get(after_tag).copied();
        if !matches!(next_byte, Some(b'>' | b' ' | b'\t' | b'\r' | b'\n' | b'/')) {
            search_from = after_tag;
            continue;
        }
        let rel_gt = block_lower[after_tag..].find('>')?;
        let gt_pos = after_tag + rel_gt;
        if block_lower[after_tag..gt_pos].trim_end().ends_with('/') {
            return Some(String::new());
        }
        let content_start = gt_pos + 1;
        let trimmed_after = block[content_start..].trim_start();
        if let Some(after_cdata_open) = trimmed_after.strip_prefix("<![CDATA[")
            && let Some(cdata_end) = after_cdata_open.find("]]>")
        {
            let inner = &after_cdata_open[..cdata_end];
            return Some(decode_xml_entities(inner.trim()));
        }

        let rel_close = block_lower[content_start..].find(&close_pattern)?;
        let raw_inner = &block[content_start..content_start + rel_close];
        let cleaned = strip_cdata(raw_inner);
        return Some(decode_xml_entities(cleaned.trim()));
    }
    None
}

fn strip_cdata(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("<![CDATA[")
        && let Some(inner) = rest.strip_suffix("]]>")
    {
        return inner.to_string();
    }
    trimmed.to_string()
}

fn decode_xml_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp_idx) = rest.find('&') {
        out.push_str(&rest[..amp_idx]);
        let after_amp = &rest[amp_idx + 1..];
        if let Some(semi_idx) = after_amp.find(';') {
            let entity = &after_amp[..semi_idx];
            if let Some(decoded) = decode_single_entity(entity) {
                out.push_str(&decoded);
                rest = &after_amp[semi_idx + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after_amp;
    }
    out.push_str(rest);
    out
}

fn decode_single_entity(entity: &str) -> Option<String> {
    match entity {
        "amp" => Some("&".to_string()),
        "lt" => Some("<".to_string()),
        "gt" => Some(">".to_string()),
        "quot" => Some("\"".to_string()),
        "apos" => Some("'".to_string()),
        "nbsp" => Some(" ".to_string()),
        _ => {
            let num_part = entity.strip_prefix('#')?;
            let code_point = if let Some(hex_str) = num_part
                .strip_prefix('x')
                .or_else(|| num_part.strip_prefix('X'))
            {
                u32::from_str_radix(hex_str, 16).ok()?
            } else {
                num_part.parse::<u32>().ok()?
            };
            let ch = char::from_u32(code_point)?;
            Some(ch.to_string())
        }
    }
}

fn validate_https_icon_url(raw: &str) -> Option<String> {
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

pub fn auto_detect_save_dir_blocking(
    install_dir: &Path,
    title: &str,
    steam_app_id: Option<u64>,
) -> Option<PathBuf> {
    if is_real_dir(install_dir) {
        for sub in [
            "saves",
            "Saves",
            "SaveData",
            "savedata",
            "Profile",
            "Profiles",
            "UserData",
            "steam_settings",
        ] {
            let candidate = install_dir.join(sub);
            if is_non_empty_real_dir(&candidate) {
                return Some(candidate);
            }
        }
    }

    if let Some(app_id) = steam_app_id {
        let app_str = app_id.to_string();
        for candidate in steam_emulator_save_candidates(&app_str) {
            if is_non_empty_real_dir(&candidate) {
                return Some(candidate);
            }
        }
    }

    let clean_candidates = clean_title_folder_candidates(title);
    for folder_name in clean_candidates {
        for candidate in os_user_save_candidates(&folder_name) {
            if is_non_empty_real_dir(&candidate) {
                return Some(candidate);
            }
        }
    }

    None
}

fn is_real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| !m.file_type().is_symlink() && m.is_dir())
        .unwrap_or(false)
}

fn is_non_empty_real_dir(path: &Path) -> bool {
    if !is_real_dir(path) {
        return false;
    }
    let iter = WalkDir::new(path)
        .max_depth(MAX_SAVE_SCAN_DEPTH)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| !entry.path_is_symlink());

    for (inspected, entry) in iter.flatten().enumerate() {
        if inspected >= MAX_SAVE_SCAN_ENTRIES {
            break;
        }
        if entry.path() == path {
            continue;
        }
        if !entry.path_is_symlink() && entry.file_type().is_file() {
            return true;
        }
    }
    false
}

fn steam_emulator_save_candidates(app_str: &str) -> Vec<PathBuf> {
    let mut candidates = Vec::new();

    for env_key in ["APPDATA", "LOCALAPPDATA"] {
        if let Some(base) = env::var_os(env_key).map(PathBuf::from) {
            candidates.push(
                base.join("Goldberg SteamEmu Saves")
                    .join(app_str)
                    .join("remote"),
            );
            candidates.push(base.join("GSE Saves").join(app_str).join("remote"));
            candidates.push(base.join("Steam").join("CODEX").join(app_str).join("remote"));
            candidates.push(base.join("Steam").join("RUNE").join(app_str).join("remote"));
            candidates.push(base.join("OnlineFix").join(app_str).join("Saves"));
        }
    }

    if let Some(public_dir) = env::var_os("PUBLIC").map(PathBuf::from) {
        let docs = public_dir.join("Documents");
        candidates.push(docs.join("Steam").join("CODEX").join(app_str).join("remote"));
        candidates.push(docs.join("Steam").join("RUNE").join(app_str).join("remote"));
        candidates.push(docs.join("OnlineFix").join(app_str).join("Saves"));
    }

    if let Some(xdg) = env::var_os("XDG_DATA_HOME").map(PathBuf::from) {
        candidates.push(
            xdg.join("Goldberg SteamEmu Saves")
                .join(app_str)
                .join("remote"),
        );
        candidates.push(xdg.join("GSE Saves").join(app_str).join("remote"));
    }

    for home_key in ["HOME", "USERPROFILE"] {
        if let Some(home) = env::var_os(home_key).map(PathBuf::from) {
            candidates.push(
                home.join(".local")
                    .join("share")
                    .join("Goldberg SteamEmu Saves")
                    .join(app_str)
                    .join("remote"),
            );
            candidates.push(
                home.join(".local")
                    .join("share")
                    .join("GSE Saves")
                    .join(app_str)
                    .join("remote"),
            );
            candidates.push(
                home.join("Library")
                    .join("Application Support")
                    .join("Goldberg SteamEmu Saves")
                    .join(app_str)
                    .join("remote"),
            );
            candidates.push(
                home.join("Library")
                    .join("Application Support")
                    .join("GSE Saves")
                    .join(app_str)
                    .join("remote"),
            );
            candidates.push(
                home.join("Documents")
                    .join("Steam")
                    .join("CODEX")
                    .join(app_str)
                    .join("remote"),
            );
            candidates.push(
                home.join("Documents")
                    .join("Steam")
                    .join("RUNE")
                    .join(app_str)
                    .join("remote"),
            );
        }
    }

    candidates
}

fn sanitize_folder_title(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .filter(|ch| {
            !ch.is_control()
                && !matches!(
                    ch,
                    '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
                )
        })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." || trimmed.contains("..") {
        return None;
    }
    Some(trimmed.to_string())
}

fn clean_title_folder_candidates(title: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let cleaned_release = clean_release_title(title);
    for candidate in [cleaned_release.as_str(), title] {
        if let Some(safe) = sanitize_folder_title(candidate)
            && seen.insert(safe.to_ascii_lowercase())
        {
            out.push(safe);
        }
    }
    out
}

fn os_user_save_candidates(clean_title: &str) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let compact: String = clean_title
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();

    if let Some(local_appdata) = env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        candidates.push(local_appdata.join(clean_title).join("Saved").join("SaveGames"));
        if !compact.is_empty() && compact != clean_title {
            candidates.push(local_appdata.join(&compact).join("Saved").join("SaveGames"));
        }
    }

    for home_key in ["HOME", "USERPROFILE"] {
        if let Some(home) = env::var_os(home_key).map(PathBuf::from) {
            candidates.push(home.join("Documents").join("My Games").join(clean_title));
            candidates.push(home.join("Saved Games").join(clean_title));
        }
    }

    if let Some(appdata) = env::var_os("APPDATA").map(PathBuf::from) {
        candidates.push(appdata.join(clean_title));
    }

    if let Some(local_appdata) = env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        candidates.push(local_appdata.join(clean_title));
    }

    if let Some(home) = env::var_os("HOME").map(PathBuf::from) {
        candidates.push(
            home.join("Library")
                .join("Application Support")
                .join(clean_title),
        );
        candidates.push(home.join(".local").join("share").join(clean_title));
    }

    if let Some(xdg) = env::var_os("XDG_DATA_HOME").map(PathBuf::from) {
        candidates.push(xdg.join(clean_title));
    }

    candidates
}

pub fn has_local_trophy_schema(install_dir: &Path, trophies_dir: &Path, game_id: &str) -> bool {
    if validate_safe_id_segment(game_id).is_err() {
        return false;
    }
    let schema_cache = trophies_dir.join(format!("{game_id}.schema.json"));
    if fs::symlink_metadata(&schema_cache)
        .is_ok_and(|m| !m.file_type().is_symlink() && m.is_file())
    {
        return true;
    }
    for name in ["peerdeck_trophies.json", "peerdeck-trophies.json"] {
        let p = install_dir.join(name);
        if fs::symlink_metadata(&p).is_ok_and(|m| !m.file_type().is_symlink() && m.is_file()) {
            return true;
        }
    }
    false
}

pub fn resolve_local_steam_app_id(
    store: &Store,
    source_id: &str,
    game_id: &str,
    title: &str,
) -> Option<u64> {
    if let Ok(Some(installed)) = store.get_installed_game(source_id, game_id)
        && let Ok(Some(manifest)) = store.get_manifest(
            &installed.source_id,
            &installed.game_id,
            &installed.version,
            &installed.platform,
        )
        && let Some(steam_id) = manifest.payload.metadata.external_ids.steam
        && steam_id > 0
    {
        return Some(steam_id);
    }

    let norm = normalize_game_title(title);
    if !norm.is_empty()
        && let Ok(Some(cached)) = store.get_cached_metadata(&norm)
        && let Some(steam_id) = cached.steam_app_id
        && steam_id > 0
    {
        return Some(steam_id);
    }

    None
}

pub async fn resolve_steam_app_id(
    store: &Store,
    source_id: &str,
    game_id: &str,
    title: &str,
    allow_network_lookup: bool,
) -> Option<u64> {
    if let Some(local) = resolve_local_steam_app_id(store, source_id, game_id, title) {
        return Some(local);
    }
    if !allow_network_lookup {
        return None;
    }

    let clean = clean_release_title(title);
    let query = if clean.trim().is_empty() {
        title.trim().to_string()
    } else {
        clean
    };
    if query.is_empty() {
        return None;
    }

    let client = build_steam_http_client().ok()?;
    let url = reqwest::Url::parse_with_params(
        "https://store.steampowered.com/api/storesearch/",
        &[("term", query.as_str()), ("l", "english"), ("cc", "US")],
    )
    .ok()?;
    let bytes = fetch_bounded_https_bytes(&client, url.as_str(), MAX_STEAM_HTTP_BODY_BYTES)
        .await
        .ok()?;
    let parsed: SteamStoreSearchEnvelope = serde_json::from_slice(&bytes).ok()?;
    let target_norm = normalize_game_title(&query);

    let best = parsed
        .items
        .into_iter()
        .filter(|item| item.id > 0)
        .max_by_key(|item| {
            let cand_norm = normalize_game_title(&item.name);
            if cand_norm == target_norm {
                100usize
            } else if cand_norm.contains(&target_norm) || target_norm.contains(&cand_norm) {
                60usize
            } else {
                let target_words: HashSet<&str> = target_norm.split_whitespace().collect();
                let cand_words: HashSet<&str> = cand_norm.split_whitespace().collect();
                target_words.intersection(&cand_words).count() * 10
            }
        })?;

    let app_id = best.id;
    let norm_key = normalize_game_title(title);
    if !norm_key.is_empty() {
        let mut meta = store
            .get_cached_metadata(&norm_key)
            .ok()
            .flatten()
            .unwrap_or(CachedGameMetadata {
                normalized_title: norm_key.clone(),
                steam_app_id: Some(app_id),
                resolved_title: best.name,
                cover_url: Some(format!(
                    "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{app_id}/library_600x900_2x.jpg"
                )),
                hero_url: Some(format!(
                    "https://shared.fastly.steamstatic.com/store_item_assets/steam/apps/{app_id}/library_hero.jpg"
                )),
                summary: None,
                genres: Vec::new(),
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
            });
        meta.steam_app_id = Some(app_id);
        let _ = store.upsert_cached_metadata(&meta);
    }

    Some(app_id)
}

pub fn tier_to_str(tier: TrophyTier) -> &'static str {
    match tier {
        TrophyTier::Bronze => "bronze",
        TrophyTier::Silver => "silver",
        TrophyTier::Gold => "gold",
        TrophyTier::Platinum => "platinum",
    }
}

pub fn fallback_rarity_for_tier(tier: TrophyTier) -> f64 {
    match tier {
        TrophyTier::Bronze => 48.0,
        TrophyTier::Silver => 24.0,
        TrophyTier::Gold => 11.0,
        TrophyTier::Platinum => 3.5,
    }
}

pub fn trophy_state_to_view(trophy_state: GameTrophyState) -> GameTrophiesView {
    let progress_map: HashMap<String, _> = trophy_state
        .progress
        .into_iter()
        .map(|p| (p.id.clone(), p))
        .collect();

    let mut trophies = Vec::with_capacity(trophy_state.definitions.len());
    let mut unlocked_count = 0usize;

    for def in trophy_state.definitions {
        let prog = progress_map.get(&def.id);
        let unlocked = prog.map(|p| p.unlocked).unwrap_or(false);
        if unlocked {
            unlocked_count += 1;
        }
        let rarity_percent = def
            .global_rarity_percent
            .filter(|v| v.is_finite())
            .unwrap_or_else(|| fallback_rarity_for_tier(def.tier));
        trophies.push(TrophyView {
            trophy_id: def.id,
            title: def.title,
            description: def.description,
            tier: tier_to_str(def.tier).to_string(),
            unlocked,
            unlocked_at: prog.and_then(|p| p.unlocked_at.map(|ts| ts.to_rfc3339())),
            progress_current: prog
                .and_then(|p| p.progress_current)
                .unwrap_or(if unlocked { 1 } else { 0 }),
            progress_target: prog.and_then(|p| p.progress_target).unwrap_or(1),
            rarity_percent,
            icon_url: def.icon_url.as_deref().and_then(validate_https_icon_url),
            icon_gray_url: def
                .icon_gray_url
                .as_deref()
                .and_then(validate_https_icon_url),
        });
    }

    let total_count = trophies.len();
    GameTrophiesView {
        game_id: trophy_state.game_id,
        unlocked_count,
        total_count,
        trophies,
    }
}

pub fn unlocked_event_to_view(event: &TrophyUnlockedEvent) -> TrophyView {
    let rarity_percent = event
        .trophy
        .global_rarity_percent
        .filter(|v| v.is_finite())
        .unwrap_or_else(|| fallback_rarity_for_tier(event.trophy.tier));
    TrophyView {
        trophy_id: event.trophy.id.clone(),
        title: event.trophy.title.clone(),
        description: event.trophy.description.clone(),
        tier: tier_to_str(event.trophy.tier).to_string(),
        unlocked: true,
        unlocked_at: Some(event.unlocked_at.to_rfc3339()),
        progress_current: 1,
        progress_target: 1,
        rarity_percent,
        icon_url: event
            .trophy
            .icon_url
            .as_deref()
            .and_then(validate_https_icon_url),
        icon_gray_url: event
            .trophy
            .icon_gray_url
            .as_deref()
            .and_then(validate_https_icon_url),
    }
}

pub fn emit_trophy_unlocked_events(
    app: &AppHandle,
    game_title: &str,
    events: &[TrophyUnlockedEvent],
) {
    let maybe_state = app.try_state::<AppState>();
    for event in events {
        if let Some(ref state) = maybe_state {
            let _ = state.store.record_activity_event(
                "trophy_unlocked",
                Some(&event.game_id),
                game_title,
                &format!("Unlocked {}", event.trophy.title),
            );
        }
        emit_if_window_exists(
            app,
            "trophy-unlocked",
            TrophyUnlockedPayload {
                game_title: game_title.to_string(),
                trophy: unlocked_event_to_view(event),
            },
        );
    }
}

async fn collect_trophy_sync_peers(
    social_store: &Arc<AsyncMutex<SocialStore>>,
    self_node_id: &str,
) -> Vec<String> {
    let guard = social_store.lock().await;
    let profile_node_id = guard.self_profile().node_id.clone();
    let mut prioritized = Vec::new();
    let mut offline_friends = Vec::new();

    for friend in guard.list_friends() {
        if matches!(friend.activity, PresenceActivity::Offline) {
            offline_friends.push(friend.node_id);
        } else {
            prioritized.push(friend.node_id);
        }
    }

    for circle in guard.list_circles() {
        prioritized.push(circle.owner_node_id);
        for member in circle.members {
            prioritized.push(member.node_id);
        }
    }

    prioritized.extend(offline_friends);

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in prioritized {
        let Ok(clean) = IrohNode::parse_node_id(&raw) else {
            continue;
        };
        if clean.eq_ignore_ascii_case(self_node_id)
            || clean.eq_ignore_ascii_case(&profile_node_id)
            || !seen.insert(clean.clone())
        {
            continue;
        }
        out.push(clean);
        if out.len() >= MAX_TROPHY_SYNC_PEERS {
            break;
        }
    }
    out
}

pub async fn sync_trophies_with_social_peers(
    iroh_node: &IrohNode,
    social_store: &Arc<AsyncMutex<SocialStore>>,
    install_dir: &Path,
    trophies_dir: &Path,
    game_id: &str,
) -> Vec<TrophyUnlockedEvent> {
    sync_trophies_with_social_peers_detailed(iroh_node, social_store, install_dir, trophies_dir, game_id)
        .await
        .0
}

pub async fn sync_trophies_with_social_peers_detailed(
    iroh_node: &IrohNode,
    social_store: &Arc<AsyncMutex<SocialStore>>,
    install_dir: &Path,
    trophies_dir: &Path,
    game_id: &str,
) -> (Vec<TrophyUnlockedEvent>, bool) {
    if validate_safe_id_segment(game_id).is_err() {
        return (Vec::new(), false);
    }

    let peers = collect_trophy_sync_peers(social_store, &iroh_node.node_id()).await;
    if peers.is_empty() {
        return (Vec::new(), false);
    }

    let Ok(pull_payload) = serde_json::to_vec(&TrophyRpcRequest::Pull {
        game_id: game_id.to_string(),
    }) else {
        return (Vec::new(), false);
    };

    let mut pull_set = JoinSet::new();
    for peer_id in &peers {
        let node = iroh_node.clone();
        let peer = peer_id.clone();
        let req = pull_payload.clone();
        pull_set.spawn(async move {
            let res = tokio::time::timeout(
                TROPHY_RPC_TIMEOUT,
                node.send_channel_rpc(&peer, CHANNEL_TROPHIES, req),
            )
            .await;
            match res {
                Ok(Ok(reply_bytes)) if reply_bytes.len() <= MAX_TROPHY_RESPONSE_BYTES => {
                    match serde_json::from_slice::<TrophyRpcResponse>(&reply_bytes) {
                        Ok(TrophyRpcResponse::Progress { progress_hex })
                            if progress_hex.len() <= MAX_TROPHY_WIRE_BYTES * 2 =>
                        {
                            hex::decode(&progress_hex).ok()
                        }
                        _ => None,
                    }
                }
                _ => None,
            }
        });
    }

    let mut remote_blobs = Vec::new();
    while let Some(joined) = pull_set.join_next().await {
        if let Ok(Some(bytes)) = joined
            && !bytes.is_empty()
            && bytes.len() <= MAX_TROPHY_WIRE_BYTES
        {
            remote_blobs.push(bytes);
        }
    }

    let pulled_any = !remote_blobs.is_empty();
    let mut newly_unlocked = Vec::new();
    if !remote_blobs.is_empty() {
        let install = install_dir.to_path_buf();
        let tdir = trophies_dir.to_path_buf();
        let gid = game_id.to_string();
        if let Ok(events) = tokio::task::spawn_blocking(move || {
            let mut merged_events = Vec::new();
            for blob in remote_blobs {
                if let Ok(mut evs) = import_and_merge_trophy_progress(&install, &tdir, &gid, &blob) {
                    merged_events.append(&mut evs);
                }
            }
            merged_events
        })
        .await
        {
            newly_unlocked = events;
        }
    }

    let pushed_count = push_trophies_to_peers_inner(iroh_node, &peers, trophies_dir, game_id).await;
    (newly_unlocked, pulled_any || pushed_count > 0)
}

pub async fn push_trophies_to_social_peers(
    iroh_node: IrohNode,
    social_store: Arc<AsyncMutex<SocialStore>>,
    trophies_dir: PathBuf,
    game_id: String,
) {
    if validate_safe_id_segment(&game_id).is_err() {
        return;
    }
    let peers = collect_trophy_sync_peers(&social_store, &iroh_node.node_id()).await;
    if peers.is_empty() {
        return;
    }
    let _ = push_trophies_to_peers_inner(&iroh_node, &peers, &trophies_dir, &game_id).await;
}

async fn push_trophies_to_peers_inner(
    iroh_node: &IrohNode,
    peers: &[String],
    trophies_dir: &Path,
    game_id: &str,
) -> usize {
    let tdir = trophies_dir.to_path_buf();
    let gid = game_id.to_string();
    let Ok(Ok(local_bytes)) =
        tokio::task::spawn_blocking(move || export_trophy_progress_bytes(&tdir, &gid)).await
    else {
        return 0;
    };
    if local_bytes.is_empty() || local_bytes.len() > MAX_TROPHY_WIRE_BYTES {
        return 0;
    }

    let Ok(push_payload) = serde_json::to_vec(&TrophyRpcRequest::Push {
        game_id: game_id.to_string(),
        progress_hex: hex::encode(local_bytes),
    }) else {
        return 0;
    };

    let mut push_set = JoinSet::new();
    for peer_id in peers {
        let node = iroh_node.clone();
        let peer = peer_id.clone();
        let req = push_payload.clone();
        push_set.spawn(async move {
            let res = tokio::time::timeout(
                TROPHY_RPC_TIMEOUT,
                node.send_channel_rpc(&peer, CHANNEL_TROPHIES, req),
            )
            .await;
            matches!(res, Ok(Ok(_)))
        });
    }
    let mut succeeded = 0usize;
    while let Some(joined) = push_set.join_next().await {
        if matches!(joined, Ok(true)) {
            succeeded += 1;
        }
    }
    succeeded
}

pub fn compute_ps5_trophy_level(
    bronze: usize,
    silver: usize,
    gold: usize,
    platinum: usize,
) -> (u32, f64, u64) {
    let total_points = (bronze as u64)
        .saturating_mul(15)
        .saturating_add((silver as u64).saturating_mul(30))
        .saturating_add((gold as u64).saturating_mul(90))
        .saturating_add((platinum as u64).saturating_mul(300));

    let mut remaining = total_points;
    let mut level: u32 = 1;
    let brackets: [(u32, u64); 4] = [(99, 60), (100, 90), (100, 450), (699, 900)];

    for (span, step) in brackets {
        let bracket_total = (span as u64).saturating_mul(step);
        if remaining >= bracket_total {
            remaining -= bracket_total;
            level = level.saturating_add(span);
        } else {
            let gained = (remaining / step) as u32;
            let into_level = remaining % step;
            level = level.saturating_add(gained);
            let progress = ((into_level as f64) / (step as f64)) * 100.0;
            return (level.min(999), progress.clamp(0.0, 100.0), total_points);
        }
    }

    (999, 100.0, total_points)
}

fn resolve_game_cover_for_showcase(
    store: &Store,
    local_source_dir: &Path,
    rec: &opendepot_store::InstalledGameRecord,
    props: Option<&opendepot_store::GamePropertiesRecord>,
) -> Option<String> {
    let source = store.get_source(&rec.source_id).ok().flatten();
    let manifest = store
        .get_manifest(&rec.source_id, &rec.game_id, &rec.version, &rec.platform)
        .ok()
        .flatten();
    let mirrors: Vec<String> = source
        .as_ref()
        .map(|s| s.document.payload.transports.https_mirrors.clone())
        .unwrap_or_default();

    let manifest_cover = if crate::state::is_external_like_source_id(&rec.source_id) {
        let cached = store
            .get_cached_metadata(&normalize_game_title(&rec.title))
            .ok()
            .flatten();
        manifest
            .as_ref()
            .and_then(|doc| doc.payload.metadata.cover_url.clone())
            .or_else(|| cached.and_then(|c| c.cover_url))
    } else {
        manifest.and_then(|doc| doc.payload.metadata.cover_url)
    };

    let raw_cover = props
        .and_then(|p| p.custom_cover_path.as_deref())
        .or(manifest_cover.as_deref());

    resolve_artwork_display_url_for_dir(local_source_dir, raw_cover, &mirrors)
}

pub fn build_trophy_showcase_blocking(
    store: &Store,
    trophies_dir: &Path,
    local_source_dir: &Path,
) -> Result<TrophyShowcaseView, String> {
    let installed_games = store.list_installed_games().map_err(|e| e.to_string())?;
    let all_props = store.list_all_game_properties().unwrap_or_default();
    let props_map: HashMap<(String, String), _> = all_props
        .into_iter()
        .map(|p| ((p.source_id.clone(), p.game_id.clone()), p))
        .collect();

    let mut total_bronze = 0usize;
    let mut total_silver = 0usize;
    let mut total_gold = 0usize;
    let mut total_platinum = 0usize;
    let mut total_unlocked = 0usize;
    let mut total_available = 0usize;
    let mut seen_game_ids = HashSet::new();

    let mut game_rows: Vec<(Option<DateTime<Utc>>, GameTrophyProgressRow)> =
        Vec::with_capacity(installed_games.len());
    let mut recent_items: Vec<(Option<DateTime<Utc>>, RecentTrophyUnlockView)> = Vec::new();

    for rec in installed_games {
        if validate_safe_id_segment(&rec.game_id).is_err() {
            continue;
        }
        let Ok(trophy_state) =
            load_game_trophies(Path::new(&rec.install_path), trophies_dir, &rec.game_id)
        else {
            continue;
        };

        let summary = summarize_trophies(&trophy_state);
        let has_platinum = summary.platinum || (summary.total > 0 && summary.unlocked == summary.total);

        let progress_map: HashMap<&str, &opendepot_saves::TrophyProgress> = trophy_state
            .progress
            .iter()
            .map(|p| (p.id.as_str(), p))
            .collect();

        let mut last_unlocked_at: Option<DateTime<Utc>> = None;
        let is_first_for_game_id = seen_game_ids.insert(rec.game_id.clone());

        if is_first_for_game_id {
            total_bronze += summary.bronze;
            total_silver += summary.silver;
            total_gold += summary.gold;
            if has_platinum {
                total_platinum += 1;
            }
            total_unlocked += summary.unlocked;
            total_available += summary.total;
        }

        for def in &trophy_state.definitions {
            if let Some(prog) = progress_map.get(def.id.as_str())
                && prog.unlocked
            {
                if let Some(ts) = prog.unlocked_at {
                    last_unlocked_at = Some(match last_unlocked_at {
                        Some(existing) => existing.max(ts),
                        None => ts,
                    });
                }
                if is_first_for_game_id {
                    let rarity_percent = def
                        .global_rarity_percent
                        .filter(|v| v.is_finite())
                        .unwrap_or_else(|| fallback_rarity_for_tier(def.tier));
                    recent_items.push((
                        prog.unlocked_at,
                        RecentTrophyUnlockView {
                            source_id: rec.source_id.clone(),
                            game_id: rec.game_id.clone(),
                            game_title: rec.title.clone(),
                            trophy_id: def.id.clone(),
                            title: def.title.clone(),
                            description: def.description.clone(),
                            tier: tier_to_str(def.tier).to_string(),
                            unlocked_at: prog
                                .unlocked_at
                                .map(|ts| ts.to_rfc3339())
                                .unwrap_or_default(),
                            rarity_percent,
                            icon_url: def.icon_url.as_deref().and_then(validate_https_icon_url),
                        },
                    ));
                }
            }
        }

        let props = props_map.get(&(rec.source_id.clone(), rec.game_id.clone()));
        let cover_url = resolve_game_cover_for_showcase(store, local_source_dir, &rec, props);

        game_rows.push((
            last_unlocked_at,
            GameTrophyProgressRow {
                source_id: rec.source_id,
                game_id: rec.game_id,
                title: rec.title,
                cover_url,
                unlocked_count: summary.unlocked,
                total_count: summary.total,
                completion_percent: summary.completion_percent,
                bronze_count: summary.bronze,
                silver_count: summary.silver,
                gold_count: summary.gold,
                has_platinum,
                last_unlocked_at: last_unlocked_at.map(|ts| ts.to_rfc3339()),
            },
        ));
    }

    recent_items.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.title.to_lowercase().cmp(&b.1.title.to_lowercase()))
    });
    let recent_unlocks: Vec<RecentTrophyUnlockView> = recent_items
        .into_iter()
        .take(20)
        .map(|(_, item)| item)
        .collect();

    game_rows.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.completion_percent.total_cmp(&a.1.completion_percent))
            .then_with(|| a.1.title.to_lowercase().cmp(&b.1.title.to_lowercase()))
    });
    let games: Vec<GameTrophyProgressRow> = game_rows.into_iter().map(|(_, row)| row).collect();

    let (level, level_progress_percent, total_points) =
        compute_ps5_trophy_level(total_bronze, total_silver, total_gold, total_platinum);

    Ok(TrophyShowcaseView {
        level,
        level_progress_percent,
        total_points,
        total_unlocked,
        total_available,
        bronze_count: total_bronze,
        silver_count: total_silver,
        gold_count: total_gold,
        platinum_count: total_platinum,
        games,
        recent_unlocks,
    })
}

fn compute_local_trophy_summary_blocking(
    store: &Store,
    trophies_dir: &Path,
) -> Result<TrophyRpcResponse, String> {
    let installed_games = store.list_installed_games().map_err(|e| e.to_string())?;
    let mut bronze_count = 0usize;
    let mut silver_count = 0usize;
    let mut gold_count = 0usize;
    let mut platinum_count = 0usize;
    let mut total_unlocked = 0usize;
    let mut seen_game_ids = HashSet::new();

    for rec in installed_games {
        if validate_safe_id_segment(&rec.game_id).is_err() || !seen_game_ids.insert(rec.game_id.clone())
        {
            continue;
        }
        let Ok(trophy_state) =
            load_game_trophies(Path::new(&rec.install_path), trophies_dir, &rec.game_id)
        else {
            continue;
        };
        let summary = summarize_trophies(&trophy_state);
        let has_platinum = summary.platinum || (summary.total > 0 && summary.unlocked == summary.total);
        bronze_count += summary.bronze;
        silver_count += summary.silver;
        gold_count += summary.gold;
        if has_platinum {
            platinum_count += 1;
        }
        total_unlocked += summary.unlocked;
    }

    let (level, _, total_points) =
        compute_ps5_trophy_level(bronze_count, silver_count, gold_count, platinum_count);

    Ok(TrophyRpcResponse::Summary {
        level,
        total_points,
        total_unlocked,
        platinum_count,
        gold_count,
        silver_count,
        bronze_count,
    })
}

pub async fn fetch_friend_trophy_summary_rpc(
    iroh_node: &IrohNode,
    peer_node_id: &str,
) -> Option<TrophyRpcResponse> {
    let payload = serde_json::to_vec(&TrophyRpcRequest::Summary).ok()?;
    let res = tokio::time::timeout(
        TROPHY_RPC_TIMEOUT,
        iroh_node.send_channel_rpc(peer_node_id, CHANNEL_TROPHIES, payload),
    )
    .await;
    match res {
        Ok(Ok(reply_bytes)) if reply_bytes.len() <= MAX_TROPHY_RESPONSE_BYTES => {
            match serde_json::from_slice::<TrophyRpcResponse>(&reply_bytes) {
                Ok(resp @ TrophyRpcResponse::Summary { .. }) => Some(resp),
                _ => None,
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use opendepot_saves::{save_cached_trophy_definitions, unlock_trophy};

    fn unique_temp_dir(prefix: &str) -> PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("peerdeck-{prefix}-{stamp}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_steam_achievements_xml_and_maps_rarity_tiers() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<playerstats>
  <achievements>
    <achievement closed="0">
      <iconClosed><![CDATA[https://cdn.akamai.steamstatic.com/steamcommunity/public/images/apps/620/gold.jpg]]></iconClosed>
      <iconOpen><![CDATA[https://cdn.akamai.steamstatic.com/steamcommunity/public/images/apps/620/gold_gray.jpg]]></iconOpen>
      <name><![CDATA[Speed &amp; Precision]]></name>
      <apiname>ACH_SPEEDRUN</apiname>
      <description><![CDATA[Beat the game in &lt; 30 minutes &quot;solo&quot;.]]></description>
    </achievement>
    <achievement closed="0">
      <iconClosed><![CDATA[https://cdn.akamai.steamstatic.com/steamcommunity/public/images/apps/620/silver.jpg]]></iconClosed>
      <iconOpen><![CDATA[http://insecure.example.com/gray.jpg]]></iconOpen>
      <name>Boss Hunter</name>
      <apiname>ACH_BOSS</apiname>
      <description><![CDATA[Defeat the hidden boss&#39;s shadow.]]></description>
    </achievement>
    <achievement closed="0">
      <iconClosed><![CDATA[https://cdn.akamai.steamstatic.com/steamcommunity/public/images/apps/620/bronze.jpg]]></iconClosed>
      <iconOpen><![CDATA[https://cdn.akamai.steamstatic.com/steamcommunity/public/images/apps/620/bronze_gray.jpg]]></iconOpen>
      <name><![CDATA[Secret Path]]></name>
      <apiname>ACH_SECRET</apiname>
      <description></description>
    </achievement>
  </achievements>
</playerstats>"#;

        let mut rarities = HashMap::new();
        rarities.insert("ACH_SPEEDRUN".to_string(), 2.4);
        rarities.insert("ACH_BOSS".to_string(), 14.8);

        let defs = parse_steam_achievements_xml(xml, &rarities);
        assert_eq!(defs.len(), 3);

        assert_eq!(defs[0].id, "ACH_SPEEDRUN");
        assert_eq!(defs[0].title, "Speed & Precision");
        assert_eq!(defs[0].description, "Beat the game in < 30 minutes \"solo\".");
        assert_eq!(defs[0].tier, TrophyTier::Gold);
        assert!(!defs[0].hidden);
        assert_eq!(defs[0].global_rarity_percent, Some(2.4));
        assert_eq!(
            defs[0].icon_url.as_deref(),
            Some("https://cdn.akamai.steamstatic.com/steamcommunity/public/images/apps/620/gold.jpg")
        );
        assert_eq!(
            defs[0].icon_gray_url.as_deref(),
            Some("https://cdn.akamai.steamstatic.com/steamcommunity/public/images/apps/620/gold_gray.jpg")
        );

        assert_eq!(defs[1].id, "ACH_BOSS");
        assert_eq!(defs[1].title, "Boss Hunter");
        assert_eq!(defs[1].description, "Defeat the hidden boss's shadow.");
        assert_eq!(defs[1].tier, TrophyTier::Silver);
        assert_eq!(defs[1].global_rarity_percent, Some(14.8));
        assert!(defs[1].icon_gray_url.is_none());

        assert_eq!(defs[2].id, "ACH_SECRET");
        assert_eq!(defs[2].tier, TrophyTier::Bronze);
        assert!(defs[2].hidden);
        assert_eq!(defs[2].global_rarity_percent, Some(DEFAULT_RARITY_PERCENT));
    }

    #[tokio::test]
    async fn trophies_channel_rejects_unauthorized_peer_and_merges_friend_progress() {
        let root = unique_temp_dir("trophies-auth");
        let db_path = root.join("test.db");
        let host_trophies_dir = root.join("host-trophies");
        let friend_trophies_dir = root.join("friend-trophies");
        let install_dir = root.join("game-install");
        fs::create_dir_all(&host_trophies_dir).unwrap();
        fs::create_dir_all(&friend_trophies_dir).unwrap();
        fs::create_dir_all(&install_dir).unwrap();

        let defs = vec![
            TrophyDefinition {
                id: "ach_one".to_string(),
                title: "First Step".to_string(),
                description: "Start the adventure".to_string(),
                tier: TrophyTier::Bronze,
                hidden: false,
                icon_path: None,
                icon_url: None,
                icon_gray_url: None,
                global_rarity_percent: Some(50.0),
            },
            TrophyDefinition {
                id: "ach_two".to_string(),
                title: "Champion".to_string(),
                description: "Finish the game".to_string(),
                tier: TrophyTier::Gold,
                hidden: false,
                icon_path: None,
                icon_url: None,
                icon_gray_url: None,
                global_rarity_percent: Some(3.2),
            },
        ];
        save_cached_trophy_definitions(&host_trophies_dir, "celeste", &defs).unwrap();
        save_cached_trophy_definitions(&friend_trophies_dir, "celeste", &defs).unwrap();

        let mut host_state = load_game_trophies(&install_dir, &host_trophies_dir, "celeste").unwrap();
        unlock_trophy(&host_trophies_dir, &mut host_state, "ach_one", Utc::now()).unwrap();

        let mut friend_state =
            load_game_trophies(&install_dir, &friend_trophies_dir, "celeste").unwrap();
        unlock_trophy(&friend_trophies_dir, &mut friend_state, "ach_two", Utc::now()).unwrap();
        let friend_bytes = export_trophy_progress_bytes(&friend_trophies_dir, "celeste").unwrap();

        let store = Arc::new(Store::open(&db_path).unwrap());
        let social_path = root.join("social.json");
        let mut social = SocialStore::load_or_init(&social_path, "host-node-id", "Host").unwrap();
        social
            .add_friend("friend-node-01", "Alice", None)
            .unwrap();
        let circle = social.create_circle("Squad").unwrap();
        social
            .add_circle_member(&circle.circle_id, "circle-member-02", "Bob", None)
            .unwrap();
        let social_store = Arc::new(AsyncMutex::new(social));

        let handler = make_trophies_channel_handler(
            Arc::clone(&store),
            host_trophies_dir.clone(),
            Arc::clone(&social_store),
        );

        let oversized = vec![b'x'; MAX_TROPHY_RPC_PAYLOAD_BYTES + 1];
        let oversized_res = (handler)("friend-node-01".to_string(), oversized).await;
        assert!(oversized_res.is_err());

        let traversal_req = serde_json::to_vec(&TrophyRpcRequest::Pull {
            game_id: "../escape".to_string(),
        })
        .unwrap();
        let traversal_res = (handler)("friend-node-01".to_string(), traversal_req).await;
        assert!(traversal_res.is_err());

        let pull_req = serde_json::to_vec(&TrophyRpcRequest::Pull {
            game_id: "celeste".to_string(),
        })
        .unwrap();

        let stranger_pull = (handler)("stranger-node-99".to_string(), pull_req.clone()).await;
        assert!(stranger_pull.is_err());

        let circle_pull = (handler)("circle-member-02".to_string(), pull_req.clone()).await;
        assert!(circle_pull.is_ok());

        let friend_pull = (handler)("friend-node-01".to_string(), pull_req).await;
        assert!(friend_pull.is_ok());
        let pull_resp: TrophyRpcResponse = serde_json::from_slice(&friend_pull.unwrap()).unwrap();
        match pull_resp {
            TrophyRpcResponse::Progress { progress_hex } => {
                let raw = hex::decode(&progress_hex).unwrap();
                assert!(!raw.is_empty());
            }
            TrophyRpcResponse::Ack | TrophyRpcResponse::Summary { .. } => {
                panic!("expected progress response")
            }
        }

        let push_req = serde_json::to_vec(&TrophyRpcRequest::Push {
            game_id: "celeste".to_string(),
            progress_hex: hex::encode(&friend_bytes),
        })
        .unwrap();

        let stranger_push = (handler)("stranger-node-99".to_string(), push_req.clone()).await;
        assert!(stranger_push.is_err());

        let friend_push = (handler)("friend-node-01".to_string(), push_req).await;
        assert!(friend_push.is_ok());
        let push_resp: TrophyRpcResponse = serde_json::from_slice(&friend_push.unwrap()).unwrap();
        assert!(matches!(push_resp, TrophyRpcResponse::Ack));

        let merged_host = load_game_trophies(&install_dir, &host_trophies_dir, "celeste").unwrap();
        let unlocked_ids: HashSet<&str> = merged_host
            .progress
            .iter()
            .filter(|p| p.unlocked)
            .map(|p| p.id.as_str())
            .collect();
        assert!(unlocked_ids.contains("ach_one"));
        assert!(unlocked_ids.contains("ach_two"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn auto_detect_save_dir_finds_local_saves_dir() {
        let root = unique_temp_dir("auto-save-dir");
        let install_dir = root.join("install");
        let empty_saves = install_dir.join("saves");
        let populated_savedata = install_dir.join("SaveData");
        fs::create_dir_all(&empty_saves).unwrap();
        fs::create_dir_all(&populated_savedata).unwrap();

        assert_eq!(
            auto_detect_save_dir_blocking(&install_dir, "UniqueNonExistentTitleXYZ999", None),
            None
        );

        fs::write(populated_savedata.join("slot0.dat"), b"save-bytes").unwrap();
        let found_savedata =
            auto_detect_save_dir_blocking(&install_dir, "UniqueNonExistentTitleXYZ999", None);
        assert_eq!(found_savedata.as_deref(), Some(populated_savedata.as_path()));

        fs::write(empty_saves.join("profile.sav"), b"primary-save").unwrap();
        let found_saves =
            auto_detect_save_dir_blocking(&install_dir, "UniqueNonExistentTitleXYZ999", None);
        assert_eq!(found_saves.as_deref(), Some(empty_saves.as_path()));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn compute_ps5_trophy_level_follows_ps5_curve_and_caps_at_999() {
        let (lvl0, pct0, pts0) = compute_ps5_trophy_level(0, 0, 0, 0);
        assert_eq!(lvl0, 1);
        assert!((pct0 - 0.0).abs() < 1e-6);
        assert_eq!(pts0, 0);

        let (lvl_mid, pct_mid, pts_mid) = compute_ps5_trophy_level(2, 0, 0, 0);
        assert_eq!(pts_mid, 30);
        assert_eq!(lvl_mid, 1);
        assert!((pct_mid - 50.0).abs() < 1e-6);

        let (lvl_combo, pct_combo, pts_combo) = compute_ps5_trophy_level(1, 1, 1, 1);
        assert_eq!(pts_combo, 15 + 30 + 90 + 300);
        assert_eq!(lvl_combo, 1 + (435 / 60) as u32);
        assert!((pct_combo - 25.0).abs() < 1e-6);

        let (lvl_100, pct_100, pts_100) = compute_ps5_trophy_level(396, 0, 0, 0);
        assert_eq!(pts_100, 5940);
        assert_eq!(lvl_100, 100);
        assert!((pct_100 - 0.0).abs() < 1e-6);

        let (lvl_200, pct_200, pts_200) = compute_ps5_trophy_level(0, 498, 0, 0);
        assert_eq!(pts_200, 14940);
        assert_eq!(lvl_200, 200);
        assert!((pct_200 - 0.0).abs() < 1e-6);

        let (lvl_300, pct_300, pts_300) = compute_ps5_trophy_level(0, 0, 666, 0);
        assert_eq!(pts_300, 59940);
        assert_eq!(lvl_300, 300);
        assert!((pct_300 - 0.0).abs() < 1e-6);

        let (lvl_cap, pct_cap, pts_cap) = compute_ps5_trophy_level(0, 0, 0, 5000);
        assert_eq!(pts_cap, 1_500_000);
        assert_eq!(lvl_cap, 999);
        assert!((pct_cap - 100.0).abs() < 1e-6);
    }

    #[tokio::test]
    async fn trophies_channel_summary_requires_authorization_and_returns_ps5_level() {
        let root = unique_temp_dir("trophies-summary");
        let db_path = root.join("test.db");
        let trophies_dir = root.join("trophies");
        let install_dir = root.join("game-install");
        fs::create_dir_all(&trophies_dir).unwrap();
        fs::create_dir_all(&install_dir).unwrap();

        let defs = vec![
            TrophyDefinition {
                id: "t_bronze".to_string(),
                title: "First Win".to_string(),
                description: "Win once".to_string(),
                tier: TrophyTier::Bronze,
                hidden: false,
                icon_path: None,
                icon_url: Some("https://cdn.example.com/bronze.png".to_string()),
                icon_gray_url: None,
                global_rarity_percent: Some(60.0),
            },
            TrophyDefinition {
                id: "t_gold".to_string(),
                title: "Legend".to_string(),
                description: "Complete everything".to_string(),
                tier: TrophyTier::Gold,
                hidden: false,
                icon_path: None,
                icon_url: Some("http://insecure.example.com/gold.png".to_string()),
                icon_gray_url: None,
                global_rarity_percent: Some(2.0),
            },
        ];
        save_cached_trophy_definitions(&trophies_dir, "hades", &defs).unwrap();
        let mut st = load_game_trophies(&install_dir, &trophies_dir, "hades").unwrap();
        unlock_trophy(&trophies_dir, &mut st, "t_bronze", Utc::now()).unwrap();
        unlock_trophy(&trophies_dir, &mut st, "t_gold", Utc::now()).unwrap();

        let store = Arc::new(Store::open(&db_path).unwrap());
        store
            .upsert_installed_game(&opendepot_store::InstalledGameRecord {
                source_id: "src-local".to_string(),
                game_id: "hades".to_string(),
                version: "1.0.0".to_string(),
                platform: "windows".to_string(),
                title: "Hades".to_string(),
                install_path: install_dir.to_string_lossy().to_string(),
                size_bytes: 1024,
                playtime_seconds: 120,
                last_played_at: None,
                installed_at: Utc::now(),
            })
            .unwrap();

        let showcase = build_trophy_showcase_blocking(&store, &trophies_dir, &root).unwrap();
        assert_eq!(showcase.bronze_count, 1);
        assert_eq!(showcase.gold_count, 1);
        assert_eq!(showcase.platinum_count, 1);
        assert_eq!(showcase.total_unlocked, 2);
        assert_eq!(showcase.total_available, 2);
        assert_eq!(showcase.total_points, 15 + 90 + 300);
        assert_eq!(showcase.games.len(), 1);
        assert!(showcase.games[0].has_platinum);
        assert_eq!(showcase.recent_unlocks.len(), 2);
        assert!(
            showcase
                .recent_unlocks
                .iter()
                .all(|u| u.icon_url.as_deref().is_none_or(|url| url.starts_with("https://")))
        );

        let social_path = root.join("social.json");
        let mut social = SocialStore::load_or_init(&social_path, "host-node-id", "Host").unwrap();
        social
            .add_friend("friend-node-01", "Alice", None)
            .unwrap();
        let circle = social.create_circle("Squad").unwrap();
        social
            .add_circle_member(&circle.circle_id, "circle-member-02", "Bob", None)
            .unwrap();
        let social_store = Arc::new(AsyncMutex::new(social));

        let handler = make_trophies_channel_handler(
            Arc::clone(&store),
            trophies_dir.clone(),
            Arc::clone(&social_store),
        );

        let req = serde_json::to_vec(&TrophyRpcRequest::Summary).unwrap();

        let stranger_res = (handler)("stranger-node-99".to_string(), req.clone()).await;
        assert!(stranger_res.is_err());

        let circle_res = (handler)("circle-member-02".to_string(), req.clone()).await;
        assert!(circle_res.is_ok());

        let friend_res = (handler)("friend-node-01".to_string(), req).await;
        assert!(friend_res.is_ok());
        let resp: TrophyRpcResponse = serde_json::from_slice(&friend_res.unwrap()).unwrap();
        match resp {
            TrophyRpcResponse::Summary {
                level,
                total_points,
                total_unlocked,
                platinum_count,
                gold_count,
                silver_count,
                bronze_count,
            } => {
                assert_eq!(total_points, 405);
                assert_eq!(level, 7);
                assert_eq!(total_unlocked, 2);
                assert_eq!(platinum_count, 1);
                assert_eq!(gold_count, 1);
                assert_eq!(silver_count, 0);
                assert_eq!(bronze_count, 1);
            }
            _ => panic!("expected summary response"),
        }

        let _ = fs::remove_dir_all(&root);
    }
}
