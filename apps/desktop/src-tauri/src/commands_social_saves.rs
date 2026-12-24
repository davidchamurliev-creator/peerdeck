use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use chrono::{DateTime, Utc};
use opendepot_p2p::{AppChannelHandler, FetchedSourceBundle, IrohNode, LanDiscoveryService};
use opendepot_saves::{
    DEFAULT_MAX_BACKUPS, SaveDiffStatus, SaveSnapshotBundle, SaveSnapshotMeta, SaveSyncDecision,
    SavesError, auto_detect_save_folder as detect_engine_save_folder, compare_snapshots,
    create_save_snapshot, delete_screenshot as saves_delete_screenshot, detect_known_save_dir,
    diff_save_bundle_against_dir, import_screenshot as saves_import_screenshot, list_backups,
    list_screenshots as saves_list_screenshots, load_game_trophies, restore_save_snapshot,
    save_cached_trophy_definitions, store_rolling_backup, sync_local_emulator_trophies,
};
use opendepot_social::{
    CIRCLE_ROLE_OWNER, ChatGameShareCard, ChatMessagePayload, DEFAULT_MAX_PRESENCE_AGE_SECS,
    MAX_CHAT_MESSAGES_PER_PEER, MAX_CIRCLE_MEMBERS, PresenceActivity, SignedChatMessage,
    SignedPresenceHeartbeat, SocialStore, encode_circle_invite, sign_chat_message,
    verify_chat_message, verifying_key_from_hex,
};
use opendepot_spec::validate_safe_relative_path;
use opendepot_store::{InstalledModRecord, Store, SwarmPeerRecord};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use tokio::sync::Mutex as AsyncMutex;
use tracing::warn;

use crate::commands::start_game_install_internal;
use crate::models::{
    ChatGameCardView, ChatMessageView, CircleMemberView, DownloadView, FriendTrophySummaryView,
    FriendView, GameModView, GameTrophiesView, LanConnectResult, LanPeerView,
    MediaGalleryItemView, PeerdeckCircleView, SaveBackupDiffView, SaveBackupView,
    SaveConflictView, SaveDiffFileView, SaveSyncResult, ScreenshotView, SendTransferOfferResult,
    SocialStateView, TransferOfferView, TrophyShowcaseView, UnreadChatCountsView,
};
use crate::state::{
    AppState, PendingSaveConflict, current_os_name, emit_if_window_exists, expand_tilde_path,
    file_to_data_url_and_dimensions, is_external_like_source_id, map_connection_type,
    validate_safe_id_segment,
};
use crate::swarm::{fetch_replicated_catalog_from_peer, replicated_sources_root};
use crate::trophies_sync::{
    TrophyRpcResponse, auto_detect_save_dir_blocking, build_trophy_showcase_blocking,
    emit_trophy_unlocked_events, fetch_friend_trophy_summary_rpc, has_local_trophy_schema,
    hydrate_steam_trophy_schema, resolve_local_steam_app_id, resolve_steam_app_id,
    sync_trophies_with_social_peers, trophy_state_to_view,
};

pub const CHANNEL_PRESENCE: &str = "peerdeck-presence";
pub const CHANNEL_SAVES: &str = "peerdeck-saves";
pub const CHANNEL_CHAT: &str = "peerdeck/chat/v1";
pub const CHANNEL_TRANSFER_OFFER: &str = "peerdeck/transfer-offer/v1";

const CIRCLE_INVITE_TTL_SECS: i64 = 7 * 24 * 3600;
const MAX_CHAT_PAYLOAD_BYTES: usize = 64 * 1024;
const CHAT_SEND_TIMEOUT: Duration = Duration::from_secs(4);
const MAX_TRANSFER_OFFER_PAYLOAD_BYTES: usize = 8 * 1024;
const MAX_PENDING_TRANSFER_OFFERS: usize = 20;
const TRANSFER_OFFER_SEND_TIMEOUT: Duration = Duration::from_secs(6);
const TRANSFER_OFFER_TTL_SECS: i64 = 30 * 60;
const MAX_TRANSFER_SENDER_NAME_CHARS: usize = 64;
const MAX_TRANSFER_TITLE_CHARS: usize = 120;
const MAX_TRANSFER_VERSION_CHARS: usize = 48;
const MAX_TRANSFER_COVER_URL_LEN: usize = 512;
const MAX_MEDIA_GALLERY_ITEMS: usize = 200;
const MAX_MEDIA_SCAN_DIRS: usize = 500;
const MAX_MEDIA_SCAN_FILES: usize = 2_000;
const MAX_MEDIA_SIDECAR_BYTES: u64 = 64 * 1024;

static CHAT_MSG_SEQ: AtomicU64 = AtomicU64::new(1);
static TRANSFER_OFFER_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TransferOfferWirePayload {
    offer_id: String,
    sender_node_id: String,
    sender_name: String,
    source_id: String,
    game_id: String,
    title: String,
    version: String,
    size_bytes: u64,
    #[serde(default)]
    cover_url: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum SaveRpcRequest {
    GetLatestSave { game_id: String },
    PushSave { bundle: SaveSnapshotBundle },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum SaveRpcResponse {
    LatestSave { bundle: Option<SaveSnapshotBundle> },
    PushAck { blake3: String },
}

#[derive(Debug, Deserialize)]
struct SidecarMeta {
    #[serde(default)]
    device_name: String,
    #[serde(default)]
    device_id: String,
    #[serde(default)]
    blake3: String,
    #[serde(default)]
    size_bytes: u64,
}

pub fn is_authorized_save_peer(
    social_store: &SocialStore,
    remote_peer: &str,
    local_node_id: &str,
) -> bool {
    let peer = remote_peer.trim();
    if peer.is_empty() {
        return false;
    }
    if peer.eq_ignore_ascii_case(local_node_id.trim())
        || peer.eq_ignore_ascii_case(social_store.self_profile().node_id.trim())
    {
        return true;
    }
    if social_store
        .list_friends()
        .iter()
        .any(|f| f.node_id.trim().eq_ignore_ascii_case(peer))
    {
        return true;
    }
    social_store.list_circles().iter().any(|c| {
        c.owner_node_id.trim().eq_ignore_ascii_case(peer)
            || c.members
                .iter()
                .any(|m| m.node_id.trim().eq_ignore_ascii_case(peer))
    })
}

pub fn make_presence_channel_handler(social_store: Arc<AsyncMutex<SocialStore>>) -> AppChannelHandler {
    Arc::new(move |remote_peer, payload| {
        let store = Arc::clone(&social_store);
        Box::pin(async move {
            let heartbeat: SignedPresenceHeartbeat = serde_json::from_slice(&payload)
                .map_err(|e| format!("invalid presence payload: {e}"))?;
            if !heartbeat
                .payload
                .node_id
                .trim()
                .eq_ignore_ascii_case(remote_peer.trim())
            {
                return Err(
                    "presence sender node_id does not match authenticated peer".to_string()
                );
            }
            let mut guard = store.lock().await;
            guard
                .apply_verified_presence(
                    &heartbeat,
                    Utc::now(),
                    DEFAULT_MAX_PRESENCE_AGE_SECS,
                )
                .map_err(|e| format!("presence rejected: {e}"))?;
            Ok(b"{\"ok\":true}".to_vec())
        })
    })
}

fn normalize_peer_node_id(raw: &str) -> String {
    let trimmed = raw.trim();
    IrohNode::parse_node_id(trimmed)
        .unwrap_or_else(|_| trimmed.strip_prefix("iroh:").unwrap_or(trimmed).to_string())
}

fn resolve_pinned_chat_public_key(
    social_store: &SocialStore,
    sender_node_id: &str,
) -> Option<(String, String)> {
    let sender = sender_node_id.trim();
    if sender.is_empty() {
        return None;
    }
    if let Some(friend) = social_store
        .list_friends()
        .into_iter()
        .find(|f| f.node_id.trim().eq_ignore_ascii_case(sender))
    {
        if let Some(pk) = friend.public_key_hex {
            return Some((friend.node_id, pk));
        }
        if verifying_key_from_hex(friend.node_id.trim()).is_ok() {
            return Some((friend.node_id.clone(), friend.node_id));
        }
        return None;
    }
    for circle in social_store.list_circles() {
        if circle.owner_node_id.trim().eq_ignore_ascii_case(sender)
            && verifying_key_from_hex(circle.owner_node_id.trim()).is_ok()
        {
            return Some((circle.owner_node_id.clone(), circle.owner_node_id));
        }
        if let Some(member) = circle
            .members
            .into_iter()
            .find(|m| m.node_id.trim().eq_ignore_ascii_case(sender))
            && verifying_key_from_hex(member.node_id.trim()).is_ok()
        {
            return Some((member.node_id.clone(), member.node_id));
        }
    }
    None
}

fn chat_message_to_view(
    msg: SignedChatMessage,
    is_self: bool,
    delivered: bool,
) -> ChatMessageView {
    let game_card = msg.game_card.map(|card| ChatGameCardView {
        source_id: card.source_id,
        game_id: card.game_id,
        title: card.title,
        share_code: card.share_code,
        cover_url: card.cover_url,
    });
    ChatMessageView {
        message_id: msg.message_id,
        sender_node_id: msg.sender_node_id,
        recipient_node_id: msg.recipient_node_id,
        sender_display_name: msg.sender_display_name,
        body: msg.body,
        game_card,
        sent_at: msg.sent_at.to_rfc3339(),
        is_self,
        delivered,
    }
}

fn build_unread_chat_counts_view(social_store: &SocialStore) -> UnreadChatCountsView {
    UnreadChatCountsView {
        total: social_store.total_unread_chat_count(),
        by_peer: social_store.unread_chat_counts(),
    }
}

fn generate_chat_message_id() -> String {
    let seq = CHAT_MSG_SEQ.fetch_add(1, Ordering::Relaxed);
    let now = Utc::now();
    let nanos = now.timestamp_nanos_opt().unwrap_or(0);
    let seed = format!("{nanos}:{seq}:{}", std::process::id());
    let digest = blake3::hash(seed.as_bytes()).to_hex();
    format!("msg-{}-{}", now.timestamp_millis(), &digest.as_str()[..12])
}

pub fn make_chat_channel_handler(
    social_store: Arc<AsyncMutex<SocialStore>>,
    local_node_id: String,
    app_handle: Arc<StdMutex<Option<AppHandle>>>,
) -> AppChannelHandler {
    Arc::new(move |remote_peer, payload| {
        let store = Arc::clone(&social_store);
        let self_node_id = local_node_id.clone();
        let app_ref = Arc::clone(&app_handle);
        Box::pin(async move {
            if payload.len() > MAX_CHAT_PAYLOAD_BYTES {
                return Err(format!(
                    "chat payload exceeds maximum size of {MAX_CHAT_PAYLOAD_BYTES} bytes"
                ));
            }
            let msg: SignedChatMessage = serde_json::from_slice(&payload)
                .map_err(|e| format!("invalid chat payload: {e}"))?;
            if !msg
                .sender_node_id
                .trim()
                .eq_ignore_ascii_case(remote_peer.trim())
            {
                return Err(
                    "chat sender_node_id does not match authenticated peer".to_string(),
                );
            }
            if !msg
                .recipient_node_id
                .trim()
                .eq_ignore_ascii_case(self_node_id.trim())
            {
                return Err("chat recipient_node_id does not match local node".to_string());
            }

            let emitted_unread = {
                let mut guard = store.lock().await;
                let Some((peer_key, pinned_key)) =
                    resolve_pinned_chat_public_key(&guard, &msg.sender_node_id)
                else {
                    return Err("unauthorized chat sender".to_string());
                };
                verify_chat_message(&msg, &pinned_key, Utc::now(), true)
                    .map_err(|e| format!("chat message rejected: {e}"))?;
                let inserted = guard
                    .record_chat_message(&peer_key, msg.clone(), true)
                    .map_err(|e| format!("failed to store chat message: {e}"))?;
                if inserted {
                    Some(build_unread_chat_counts_view(&guard))
                } else {
                    None
                }
            };

            if let Some(unread_view) = emitted_unread {
                let maybe_app = app_ref.lock().ok().and_then(|g| g.clone());
                if let Some(app) = maybe_app {
                    let msg_view = chat_message_to_view(msg, false, true);
                    emit_if_window_exists(&app, "chat-message-received", msg_view);
                    emit_if_window_exists(&app, "unread-chat-updated", unread_view);
                }
            }

            Ok(b"{\"ok\":true}".to_vec())
        })
    })
}

fn sanitize_transfer_text(raw: &str, max_chars: usize) -> Option<String> {
    let clean: String = raw
        .trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(max_chars)
        .collect();
    let trimmed = clean.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn sanitize_transfer_cover_url(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_TRANSFER_COVER_URL_LEN
        || trimmed.chars().any(|ch| ch.is_control())
    {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return None;
    }
    let parsed = reqwest::Url::parse(trimmed).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return None;
    }
    Some(trimmed.to_string())
}

fn resolve_transfer_cover_url(raw: Option<&str>, share_url: Option<&str>) -> Option<String> {
    let value = raw.map(str::trim).filter(|s| !s.is_empty())?;
    if let Some(direct) = sanitize_transfer_cover_url(Some(value)) {
        return Some(direct);
    }
    if let Some(base) = share_url
        && !Path::new(value).is_absolute()
        && validate_safe_relative_path(value).is_ok()
    {
        let combined = format!(
            "{}/{}",
            base.trim().trim_end_matches('/'),
            value.trim_start_matches('/')
        );
        return sanitize_transfer_cover_url(Some(&combined));
    }
    None
}

fn prune_expired_transfer_offers(offers: &mut Vec<TransferOfferView>, now: DateTime<Utc>) {
    offers.retain(|offer| {
        let Ok(received) = DateTime::parse_from_rfc3339(&offer.received_at) else {
            return false;
        };
        let age = now
            .signed_duration_since(received.with_timezone(&Utc))
            .num_seconds();
        (-60..=TRANSFER_OFFER_TTL_SECS).contains(&age)
    });
}

fn generate_transfer_offer_id(source_id: &str, game_id: &str, target_node_id: &str) -> String {
    let seq = TRANSFER_OFFER_SEQ.fetch_add(1, Ordering::Relaxed);
    let now = Utc::now();
    let nanos = now.timestamp_nanos_opt().unwrap_or(0);
    let seed = format!(
        "{nanos}:{seq}:{}:{source_id}:{game_id}:{target_node_id}",
        std::process::id()
    );
    let digest = blake3::hash(seed.as_bytes()).to_hex();
    format!("offer-{}-{}", now.timestamp_millis(), &digest.as_str()[..8])
}

#[allow(clippy::too_many_arguments)]
async fn process_incoming_transfer_offer(
    remote_peer: &str,
    payload: &[u8],
    is_lan_peer: bool,
    social_store: &AsyncMutex<SocialStore>,
    pending_transfer_offers: &AsyncMutex<Vec<TransferOfferView>>,
    local_node_id: &str,
    app_handle: &StdMutex<Option<AppHandle>>,
    now: DateTime<Utc>,
) -> Result<Vec<u8>, String> {
    if payload.len() > MAX_TRANSFER_OFFER_PAYLOAD_BYTES {
        return Err(format!(
            "transfer offer payload exceeds maximum size of {MAX_TRANSFER_OFFER_PAYLOAD_BYTES} bytes"
        ));
    }
    let remote_trimmed = remote_peer.trim();
    if remote_trimmed.is_empty() {
        return Err("remote peer id cannot be empty".to_string());
    }

    let offer: TransferOfferWirePayload = serde_json::from_slice(payload)
        .map_err(|e| format!("invalid transfer offer payload: {e}"))?;

    if !offer
        .sender_node_id
        .trim()
        .eq_ignore_ascii_case(remote_trimmed)
    {
        return Err("transfer offer sender_node_id does not match authenticated peer".to_string());
    }

    let authorized = if is_lan_peer {
        true
    } else {
        let social_guard = social_store.lock().await;
        is_authorized_save_peer(&social_guard, remote_trimmed, local_node_id)
    };
    if !authorized {
        return Err("unauthorized peer for game transfer offer".to_string());
    }

    validate_safe_id_segment(&offer.offer_id)?;
    validate_safe_id_segment(&offer.source_id)?;
    validate_safe_id_segment(&offer.game_id)?;

    let sender_name = sanitize_transfer_text(&offer.sender_name, MAX_TRANSFER_SENDER_NAME_CHARS)
        .unwrap_or_else(|| "Nearby PC".to_string());
    let title = sanitize_transfer_text(&offer.title, MAX_TRANSFER_TITLE_CHARS)
        .ok_or_else(|| "transfer offer title cannot be empty".to_string())?;
    let version = sanitize_transfer_text(&offer.version, MAX_TRANSFER_VERSION_CHARS)
        .unwrap_or_else(|| "1.0.0".to_string());
    let cover_url = sanitize_transfer_cover_url(offer.cover_url.as_deref());

    let offer_view = TransferOfferView {
        offer_id: offer.offer_id,
        sender_node_id: remote_trimmed.to_string(),
        sender_name,
        source_id: offer.source_id,
        game_id: offer.game_id,
        title,
        version,
        size_bytes: offer.size_bytes,
        cover_url,
        received_at: now.to_rfc3339(),
    };

    let updated_offers = {
        let mut guard = pending_transfer_offers.lock().await;
        prune_expired_transfer_offers(&mut guard, now);
        guard.retain(|existing| {
            existing.offer_id != offer_view.offer_id
                && !(existing
                    .sender_node_id
                    .eq_ignore_ascii_case(&offer_view.sender_node_id)
                    && existing.game_id == offer_view.game_id)
        });
        guard.push(offer_view.clone());
        if guard.len() > MAX_PENDING_TRANSFER_OFFERS {
            let excess = guard.len() - MAX_PENDING_TRANSFER_OFFERS;
            guard.drain(0..excess);
        }
        guard.clone()
    };

    let maybe_app = app_handle.lock().ok().and_then(|g| g.clone());
    if let Some(app) = maybe_app {
        emit_if_window_exists(&app, "incoming-transfer-offer", offer_view);
        emit_if_window_exists(&app, "transfer-offers-updated", updated_offers);
    }

    Ok(b"{\"ok\":true}".to_vec())
}

pub fn make_transfer_offer_channel_handler(
    social_store: Arc<AsyncMutex<SocialStore>>,
    lan_discovery: Arc<LanDiscoveryService>,
    pending_transfer_offers: Arc<AsyncMutex<Vec<TransferOfferView>>>,
    local_node_id: String,
    app_handle: Arc<StdMutex<Option<AppHandle>>>,
) -> AppChannelHandler {
    Arc::new(move |remote_peer, payload| {
        let social_store = Arc::clone(&social_store);
        let lan_discovery = Arc::clone(&lan_discovery);
        let pending_offers = Arc::clone(&pending_transfer_offers);
        let self_node_id = local_node_id.clone();
        let app_ref = Arc::clone(&app_handle);
        Box::pin(async move {
            let is_lan_peer = lan_discovery.get_peer(&remote_peer).await.is_some();
            process_incoming_transfer_offer(
                &remote_peer,
                &payload,
                is_lan_peer,
                &social_store,
                &pending_offers,
                &self_node_id,
                &app_ref,
                Utc::now(),
            )
            .await
        })
    })
}

pub fn make_saves_channel_handler(
    store: Arc<Store>,
    saves_backup_dir: PathBuf,
    social_store: Arc<AsyncMutex<SocialStore>>,
    local_node_id: String,
) -> AppChannelHandler {
    Arc::new(move |remote_peer, payload| {
        let store = Arc::clone(&store);
        let backup_root = saves_backup_dir.clone();
        let social_store = Arc::clone(&social_store);
        let device_id = local_node_id.clone();
        Box::pin(async move {
            let (authorized, device_name) = {
                let guard = social_store.lock().await;
                let allowed = is_authorized_save_peer(&guard, &remote_peer, &device_id);
                (allowed, guard.self_profile().display_name.clone())
            };
            if !authorized {
                return Err("unauthorized peer for save sync".to_string());
            }

            let request: SaveRpcRequest = serde_json::from_slice(&payload)
                .map_err(|e| format!("invalid save rpc payload: {e}"))?;

            match request {
                SaveRpcRequest::GetLatestSave { game_id } => {
                    validate_safe_id_segment(&game_id)?;
                    let save_dir = resolve_save_dir_by_game_id(&store, &game_id);
                    let bundle = tokio::task::spawn_blocking(move || {
                        if let Some(dir) = save_dir
                            && dir.is_dir()
                            && let Ok(snap) =
                                create_save_snapshot(&game_id, &dir, &device_id, &device_name)
                            && snap.meta.file_count > 0
                        {
                            return Ok::<Option<SaveSnapshotBundle>, String>(Some(snap));
                        }
                        load_latest_backup_bundle(&backup_root, &game_id)
                    })
                    .await
                    .map_err(|e| format!("save snapshot task failed: {e}"))??;

                    let response = SaveRpcResponse::LatestSave { bundle };
                    serde_json::to_vec(&response).map_err(|e| e.to_string())
                }
                SaveRpcRequest::PushSave { bundle } => {
                    let game_id = bundle.meta.game_id.clone();
                    validate_safe_id_segment(&game_id)?;
                    let blake3 = bundle.meta.blake3.clone();
                    let save_dir = resolve_save_dir_by_game_id(&store, &game_id);
                    let store_for_hash = Arc::clone(&store);
                    let bundle_clone = bundle.clone();

                    tokio::task::spawn_blocking(move || {
                        if let Some(dir) = save_dir {
                            restore_save_snapshot(
                                &bundle_clone,
                                &dir,
                                &backup_root,
                                &device_id,
                                &device_name,
                            )
                            .map_err(|e| format!("failed to apply pushed save: {e}"))?;
                        }
                        store_rolling_backup(
                            &backup_root,
                            &game_id,
                            &bundle_clone,
                            DEFAULT_MAX_BACKUPS,
                        )
                        .map_err(|e| format!("failed to store incoming save backup: {e}"))?;
                        let _ = set_last_synced_hash(&store_for_hash, &game_id, &bundle_clone.meta.blake3);
                        Ok::<(), String>(())
                    })
                    .await
                    .map_err(|e| format!("save push task failed: {e}"))??;

                    let response = SaveRpcResponse::PushAck { blake3 };
                    serde_json::to_vec(&response).map_err(|e| e.to_string())
                }
            }
        })
    })
}

pub fn resolve_save_dir_for_game(
    store: &Store,
    source_id: &str,
    game_id: &str,
) -> Option<PathBuf> {
    if let Ok(Some(props)) = store.get_game_properties(source_id, game_id)
        && let Some(ref override_path) = props.save_dir_override
    {
        let trimmed = override_path.trim();
        if !trimmed.is_empty() {
            return Some(expand_env_and_tilde(trimmed));
        }
    }

    let current_os = current_os_name();
    let mut title = game_id.to_string();
    let mut install_dir: Option<PathBuf> = None;
    let mut first_manifest_path: Option<PathBuf> = None;

    if let Ok(Some(installed)) = store.get_installed_game(source_id, game_id) {
        title = installed.title.clone();
        install_dir = Some(PathBuf::from(&installed.install_path));
        if let Ok(Some(manifest)) = store.get_manifest(
            &installed.source_id,
            &installed.game_id,
            &installed.version,
            &installed.platform,
        ) {
            for rule in &manifest.payload.launch.save_paths {
                if rule.os.eq_ignore_ascii_case(current_os)
                    || rule.os == "*"
                    || (current_os == "macos" && rule.os.eq_ignore_ascii_case("darwin"))
                {
                    let trimmed = rule.path.trim();
                    if !trimmed.is_empty() {
                        let expanded = expand_env_and_tilde(trimmed);
                        if expanded.is_dir() {
                            return Some(expanded);
                        }
                        if first_manifest_path.is_none() {
                            first_manifest_path = Some(expanded);
                        }
                    }
                }
            }
        }
    }

    let steam_app_id = resolve_local_steam_app_id(store, source_id, game_id, &title);
    let probe_install_dir = install_dir.as_deref().unwrap_or_else(|| Path::new(""));
    if let Some(detected) = auto_detect_save_dir_blocking(probe_install_dir, &title, steam_app_id) {
        return Some(detected);
    }

    if let Some(manifest_path) = first_manifest_path {
        return Some(manifest_path);
    }

    detect_engine_save_folder(game_id, &title, current_os, steam_app_id)
}

pub fn resolve_save_dir_by_game_id(store: &Store, game_id: &str) -> Option<PathBuf> {
    if let Ok(installed_list) = store.list_installed_games()
        && let Some(found) = installed_list.into_iter().find(|g| g.game_id == game_id)
        && let Some(dir) = resolve_save_dir_for_game(store, &found.source_id, game_id)
    {
        return Some(dir);
    }
    if let Ok(props_list) = store.list_all_game_properties()
        && let Some(found) = props_list.into_iter().find(|p| p.game_id == game_id)
        && let Some(ref override_path) = found.save_dir_override
    {
        let trimmed = override_path.trim();
        if !trimmed.is_empty() {
            return Some(expand_env_and_tilde(trimmed));
        }
    }
    detect_known_save_dir(game_id, game_id, current_os_name())
}

fn expand_env_and_tilde(raw: &str) -> PathBuf {
    let mut expanded = raw.trim().to_string();
    for (token, env_key) in [
        ("%APPDATA%", "APPDATA"),
        ("%LOCALAPPDATA%", "LOCALAPPDATA"),
        ("%USERPROFILE%", "USERPROFILE"),
        ("$HOME", "HOME"),
        ("${HOME}", "HOME"),
    ] {
        if expanded.contains(token)
            && let Ok(val) = std::env::var(env_key)
        {
            expanded = expanded.replace(token, &val);
        }
    }
    expand_tilde_path(&expanded)
}

fn save_sync_hash_key(game_id: &str) -> String {
    format!("save_sync_hash:{game_id}")
}

fn get_last_synced_hash(store: &Store, game_id: &str) -> Option<String> {
    store
        .get_setting(&save_sync_hash_key(game_id))
        .ok()
        .flatten()
        .filter(|s| !s.trim().is_empty())
}

fn set_last_synced_hash(store: &Store, game_id: &str, hash: &str) -> Result<(), String> {
    store
        .set_setting(&save_sync_hash_key(game_id), hash)
        .map_err(|e| e.to_string())
}

fn build_backup_views(backup_root: &Path, game_id: &str) -> Result<Vec<SaveBackupView>, String> {
    let entries = list_backups(backup_root, game_id).map_err(|e| e.to_string())?;
    let game_dir = backup_root.join(game_id);
    let mut views = Vec::with_capacity(entries.len());
    for entry in entries {
        let sidecar_path = game_dir.join(format!("{}.meta.json", entry.backup_id));
        let device_name = fs::read(&sidecar_path)
            .ok()
            .and_then(|raw| serde_json::from_slice::<SidecarMeta>(&raw).ok())
            .map(|m| m.device_name)
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| "This PC".to_string());
        views.push(SaveBackupView {
            backup_id: entry.backup_id,
            game_id: game_id.to_string(),
            created_at: entry.created_at.to_rfc3339(),
            size_bytes: entry.size_bytes,
            device_name,
            file_count: 1,
        });
    }
    Ok(views)
}

fn load_latest_backup_bundle(
    backup_root: &Path,
    game_id: &str,
) -> Result<Option<SaveSnapshotBundle>, String> {
    let entries = list_backups(backup_root, game_id).map_err(|e| e.to_string())?;
    let Some(latest) = entries.first() else {
        return Ok(None);
    };
    load_backup_bundle_by_id(backup_root, game_id, &latest.backup_id).map(Some)
}

fn load_backup_bundle_by_id(
    backup_root: &Path,
    game_id: &str,
    backup_id: &str,
) -> Result<SaveSnapshotBundle, String> {
    let entries = list_backups(backup_root, game_id).map_err(|e| e.to_string())?;
    let entry = entries
        .into_iter()
        .find(|e| e.backup_id == backup_id)
        .ok_or_else(|| format!("save backup not found: {backup_id}"))?;
    let archive_tar_zst = fs::read(&entry.file_path)
        .map_err(|e| format!("failed to read backup archive: {e}"))?;
    let sidecar_path = backup_root
        .join(game_id)
        .join(format!("{}.meta.json", entry.backup_id));
    let sidecar = fs::read(&sidecar_path)
        .ok()
        .and_then(|raw| serde_json::from_slice::<SidecarMeta>(&raw).ok());

    let meta = SaveSnapshotMeta {
        game_id: game_id.to_string(),
        device_id: sidecar
            .as_ref()
            .map(|s| s.device_id.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "local".to_string()),
        device_name: sidecar
            .as_ref()
            .map(|s| s.device_name.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "This PC".to_string()),
        updated_at: entry.created_at,
        blake3: sidecar
            .as_ref()
            .map(|s| s.blake3.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or(entry.blake3),
        file_count: 1,
        uncompressed_bytes: sidecar.map(|s| s.size_bytes).unwrap_or(entry.size_bytes),
        compressed_bytes: archive_tar_zst.len() as u64,
    };

    Ok(SaveSnapshotBundle {
        meta,
        archive_tar_zst,
    })
}

#[tauri::command]
pub async fn list_save_backups(
    state: State<'_, AppState>,
    game_id: String,
) -> Result<Vec<SaveBackupView>, String> {
    let root = state.saves_backup_dir.clone();
    tokio::task::spawn_blocking(move || build_backup_views(&root, &game_id))
        .await
        .map_err(|e| format!("list backups task failed: {e}"))?
}

const MAX_ONLINE_SAVE_SYNC_PEERS: usize = 6;

pub async fn collect_online_social_peers(state: &AppState) -> Vec<String> {
    let local_node_id = state.local_host.iroh_node_id().unwrap_or_default();
    let guard = state.social_store.lock().await;
    let profile_node_id = guard.self_profile().node_id.clone();
    let mut candidates = Vec::new();

    for friend in guard.list_friends() {
        if !matches!(friend.activity, PresenceActivity::Offline) {
            candidates.push(friend.node_id);
        }
    }

    for circle in guard.list_circles() {
        candidates.push(circle.owner_node_id);
        for member in circle.members {
            candidates.push(member.node_id);
        }
    }

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in candidates {
        let Ok(clean) = IrohNode::parse_node_id(&raw) else {
            continue;
        };
        if (!local_node_id.is_empty() && clean.eq_ignore_ascii_case(&local_node_id))
            || clean.eq_ignore_ascii_case(&profile_node_id)
            || !seen.insert(clean.clone())
        {
            continue;
        }
        out.push(clean);
        if out.len() >= MAX_ONLINE_SAVE_SYNC_PEERS {
            break;
        }
    }
    out
}

pub async fn sync_game_saves_inner(
    app: &AppHandle,
    state: &AppState,
    source_id: &str,
    game_id: &str,
    remote_node_id: Option<String>,
) -> Result<SaveSyncResult, String> {
    let save_dir = resolve_save_dir_for_game(&state.store, source_id, game_id);
    let device_id = state
        .local_host
        .iroh_node_id()
        .unwrap_or_else(|| hex::encode(state.social_signing_key.verifying_key().to_bytes()));
    let device_name = {
        let guard = state.social_store.lock().await;
        guard.self_profile().display_name.clone()
    };

    let local_bundle = if let Some(ref dir) = save_dir
        && dir.is_dir()
    {
        let dir_clone = dir.clone();
        let gid = game_id.to_string();
        let did = device_id.clone();
        let dname = device_name.clone();
        let snap = tokio::task::spawn_blocking(move || {
            create_save_snapshot(&gid, &dir_clone, &did, &dname)
        })
        .await
        .map_err(|e| format!("snapshot task failed: {e}"))?
        .map_err(|e| format!("failed to snapshot save folder: {e}"))?;
        if snap.meta.file_count > 0 {
            Some(snap)
        } else {
            None
        }
    } else {
        None
    };

    let target_remote = remote_node_id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if let Some(remote_code) = target_remote {
        let iroh_node = state.ensure_iroh_node().await?;
        let req_bytes = serde_json::to_vec(&SaveRpcRequest::GetLatestSave {
            game_id: game_id.to_string(),
        })
        .map_err(|e| e.to_string())?;
        let resp_bytes = iroh_node
            .send_channel_rpc(&remote_code, CHANNEL_SAVES, req_bytes)
            .await
            .map_err(|e| format!("failed to contact peer for save sync: {e}"))?;
        let remote_bundle = match serde_json::from_slice::<SaveRpcResponse>(&resp_bytes)
            .map_err(|e| format!("invalid remote save response: {e}"))?
        {
            SaveRpcResponse::LatestSave { bundle } => bundle,
            SaveRpcResponse::PushAck { .. } => None,
        };

        let last_hash = get_last_synced_hash(&state.store, game_id);
        let decision = compare_snapshots(
            local_bundle.as_ref().map(|b| &b.meta),
            remote_bundle.as_ref().map(|b| &b.meta),
            last_hash.as_deref(),
        );

        let backup_root = state.saves_backup_dir.clone();
        let result = match decision {
            SaveSyncDecision::UpToDate => {
                if let Some(ref local) = local_bundle {
                    let b_root = backup_root.clone();
                    let gid = game_id.to_string();
                    let b = local.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        store_rolling_backup(&b_root, &gid, &b, DEFAULT_MAX_BACKUPS)
                    })
                    .await;
                    let _ = set_last_synced_hash(&state.store, game_id, &local.meta.blake3);
                }
                let backups = build_backup_views(&backup_root, game_id)?;
                SaveSyncResult {
                    game_id: game_id.to_string(),
                    status: "no_changes".to_string(),
                    message: "Saves are already up to date with peer.".to_string(),
                    conflict: None,
                    backups,
                }
            }
            SaveSyncDecision::PushLocal => {
                let local = local_bundle
                    .ok_or_else(|| "no local save files found to push".to_string())?;
                let push_payload = serde_json::to_vec(&SaveRpcRequest::PushSave {
                    bundle: local.clone(),
                })
                .map_err(|e| e.to_string())?;
                iroh_node
                    .send_channel_rpc(&remote_code, CHANNEL_SAVES, push_payload)
                    .await
                    .map_err(|e| format!("failed to push save to peer: {e}"))?;
                let b_root = backup_root.clone();
                let gid = game_id.to_string();
                let b = local.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    store_rolling_backup(&b_root, &gid, &b, DEFAULT_MAX_BACKUPS)
                })
                .await;
                set_last_synced_hash(&state.store, game_id, &local.meta.blake3)?;
                let backups = build_backup_views(&backup_root, game_id)?;
                SaveSyncResult {
                    game_id: game_id.to_string(),
                    status: "synced".to_string(),
                    message: "Uploaded newer local saves to peer.".to_string(),
                    conflict: None,
                    backups,
                }
            }
            SaveSyncDecision::PullRemote => {
                let remote = remote_bundle
                    .ok_or_else(|| "remote peer had no save files to pull".to_string())?;
                let target_dir = save_dir.ok_or_else(|| {
                    "configure a save folder path in Game Properties before pulling saves"
                        .to_string()
                })?;
                let b_root = backup_root.clone();
                let remote_clone = remote.clone();
                let did = device_id.clone();
                let dname = device_name.clone();
                tokio::task::spawn_blocking(move || {
                    restore_save_snapshot(&remote_clone, &target_dir, &b_root, &did, &dname)
                })
                .await
                .map_err(|e| format!("restore task failed: {e}"))?
                .map_err(|e| format!("failed to restore remote save: {e}"))?;
                set_last_synced_hash(&state.store, game_id, &remote.meta.blake3)?;
                let backups = build_backup_views(&backup_root, game_id)?;
                SaveSyncResult {
                    game_id: game_id.to_string(),
                    status: "synced".to_string(),
                    message: format!(
                        "Downloaded and applied saves from {}.",
                        remote.meta.device_name
                    ),
                    conflict: None,
                    backups,
                }
            }
            SaveSyncDecision::Conflict { local, remote } => {
                let local_b = local_bundle
                    .ok_or_else(|| "local save bundle missing during conflict".to_string())?;
                let remote_b = remote_bundle
                    .ok_or_else(|| "remote save bundle missing during conflict".to_string())?;
                let target_dir = save_dir.ok_or_else(|| {
                    "save folder path is required to resolve conflict".to_string()
                })?;
                let game_title = resolve_game_title_for_saves(&state.store, source_id, game_id);
                let conflict_view =
                    build_save_conflict_view(game_id, &game_title, &local, &remote);
                {
                    let mut guard = state.pending_save_conflicts.write().await;
                    guard.insert(
                        game_id.to_string(),
                        PendingSaveConflict {
                            game_title,
                            save_dir: target_dir,
                            remote_node_id: Some(remote_code),
                            local_bundle: local_b,
                            remote_bundle: remote_b,
                        },
                    );
                }
                emit_if_window_exists(app, "save-conflict-detected", conflict_view.clone());
                let backups = build_backup_views(&backup_root, game_id)?;
                SaveSyncResult {
                    game_id: game_id.to_string(),
                    status: "conflict".to_string(),
                    message: "Both local and remote saves changed since last sync.".to_string(),
                    conflict: Some(conflict_view),
                    backups,
                }
            }
        };

        return Ok(result);
    }

    let Some(local) = local_bundle else {
        let backups = build_backup_views(&state.saves_backup_dir, game_id)?;
        return Ok(SaveSyncResult {
            game_id: game_id.to_string(),
            status: "no_changes".to_string(),
            message: "No save files found yet for this game.".to_string(),
            conflict: None,
            backups,
        });
    };

    let backup_root = state.saves_backup_dir.clone();
    let gid = game_id.to_string();
    let local_clone = local.clone();
    tokio::task::spawn_blocking(move || {
        store_rolling_backup(&backup_root, &gid, &local_clone, DEFAULT_MAX_BACKUPS)
    })
    .await
    .map_err(|e| format!("backup task failed: {e}"))?
    .map_err(|e| format!("failed to store save backup: {e}"))?;

    set_last_synced_hash(&state.store, game_id, &local.meta.blake3)?;
    let backups = build_backup_views(&state.saves_backup_dir, game_id)?;

    Ok(SaveSyncResult {
        game_id: game_id.to_string(),
        status: "synced".to_string(),
        message: format!(
            "Created local save backup ({} files).",
            local.meta.file_count
        ),
        conflict: None,
        backups,
    })
}

#[tauri::command]
pub async fn sync_game_saves(
    app: AppHandle,
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
    remote_node_id: Option<String>,
) -> Result<SaveSyncResult, String> {
    sync_game_saves_inner(&app, &state, &source_id, &game_id, remote_node_id).await
}

fn resolve_game_title_for_saves(store: &Store, source_id: &str, game_id: &str) -> String {
    if let Ok(Some(installed)) = store.get_installed_game(source_id, game_id)
        && !installed.title.trim().is_empty()
    {
        return installed.title;
    }
    if let Ok(entries) = store.search_catalog("", Some(source_id), None)
        && let Some(found) = entries.into_iter().find(|e| e.entry.game_id == game_id)
        && !found.entry.title.trim().is_empty()
    {
        return found.entry.title;
    }
    if let Ok(installed_all) = store.list_installed_games()
        && let Some(found) = installed_all.into_iter().find(|g| g.game_id == game_id)
        && !found.title.trim().is_empty()
    {
        return found.title;
    }
    game_id.to_string()
}

fn build_save_conflict_view(
    game_id: &str,
    game_title: &str,
    local: &SaveSnapshotMeta,
    remote: &SaveSnapshotMeta,
) -> SaveConflictView {
    SaveConflictView {
        game_id: game_id.to_string(),
        local_updated_at: local.updated_at.to_rfc3339(),
        local_size_bytes: local.uncompressed_bytes,
        remote_updated_at: remote.updated_at.to_rfc3339(),
        remote_size_bytes: remote.uncompressed_bytes,
        remote_device_name: remote.device_name.clone(),
        game_title: game_title.to_string(),
        local_file_count: u32::try_from(local.file_count).unwrap_or(u32::MAX),
        remote_file_count: u32::try_from(remote.file_count).unwrap_or(u32::MAX),
        local_blake3: local.blake3.clone(),
        remote_blake3: remote.blake3.clone(),
    }
}

#[tauri::command]
pub async fn list_pending_save_conflicts(
    state: State<'_, AppState>,
) -> Result<Vec<SaveConflictView>, String> {
    let guard = state.pending_save_conflicts.read().await;
    let mut views: Vec<SaveConflictView> = guard
        .iter()
        .map(|(game_id, pending)| {
            build_save_conflict_view(
                game_id,
                &pending.game_title,
                &pending.local_bundle.meta,
                &pending.remote_bundle.meta,
            )
        })
        .collect();
    views.sort_by(|a, b| a.game_id.cmp(&b.game_id));
    Ok(views)
}

#[tauri::command]
pub async fn resolve_save_conflict(
    state: State<'_, AppState>,
    game_id: String,
    choice: String,
) -> Result<SaveSyncResult, String> {
    let pending = {
        let guard = state.pending_save_conflicts.read().await;
        guard.get(&game_id).cloned()
    }
    .ok_or_else(|| format!("no pending save conflict for {game_id}"))?;

    let device_id = state
        .local_host
        .iroh_node_id()
        .unwrap_or_else(|| hex::encode(state.social_signing_key.verifying_key().to_bytes()));
    let device_name = {
        let guard = state.social_store.lock().await;
        guard.self_profile().display_name.clone()
    };
    let backup_root = state.saves_backup_dir.clone();

    match choice.trim() {
        "local" | "keep_local" => {
            if let Some(ref remote_code) = pending.remote_node_id {
                let iroh_node = state.ensure_iroh_node().await?;
                let payload = serde_json::to_vec(&SaveRpcRequest::PushSave {
                    bundle: pending.local_bundle.clone(),
                })
                .map_err(|e| e.to_string())?;
                iroh_node
                    .send_channel_rpc(remote_code, CHANNEL_SAVES, payload)
                    .await
                    .map_err(|e| format!("failed to push local save to peer: {e}"))?;
            }
            let b_root = backup_root.clone();
            let gid = game_id.clone();
            let bundle = pending.local_bundle.clone();
            let _ = tokio::task::spawn_blocking(move || {
                store_rolling_backup(&b_root, &gid, &bundle, DEFAULT_MAX_BACKUPS)
            })
            .await;
            set_last_synced_hash(&state.store, &game_id, &pending.local_bundle.meta.blake3)?;
            state.pending_save_conflicts.write().await.remove(&game_id);
            let backups = build_backup_views(&backup_root, &game_id)?;
            Ok(SaveSyncResult {
                game_id,
                status: "synced".to_string(),
                message: "Kept local saves and uploaded them to peer.".to_string(),
                conflict: None,
                backups,
            })
        }
        "remote" | "use_remote" => {
            let b_root = backup_root.clone();
            let remote_bundle = pending.remote_bundle.clone();
            let target_dir = pending.save_dir.clone();
            tokio::task::spawn_blocking(move || {
                restore_save_snapshot(&remote_bundle, &target_dir, &b_root, &device_id, &device_name)
            })
            .await
            .map_err(|e| format!("restore conflict task failed: {e}"))?
            .map_err(|e| format!("failed to restore remote saves: {e}"))?;
            set_last_synced_hash(&state.store, &game_id, &pending.remote_bundle.meta.blake3)?;
            state.pending_save_conflicts.write().await.remove(&game_id);
            let backups = build_backup_views(&backup_root, &game_id)?;
            Ok(SaveSyncResult {
                game_id,
                status: "synced".to_string(),
                message: "Applied remote saves after backing up local files.".to_string(),
                conflict: None,
                backups,
            })
        }
        other => Err(format!("invalid conflict resolution choice: {other}")),
    }
}

#[tauri::command]
pub async fn restore_save_backup(
    state: State<'_, AppState>,
    game_id: String,
    backup_id: String,
) -> Result<SaveSyncResult, String> {
    let save_dir = resolve_save_dir_by_game_id(&state.store, &game_id)
        .ok_or_else(|| "save folder not configured for this game".to_string())?;
    let device_id = state
        .local_host
        .iroh_node_id()
        .unwrap_or_else(|| hex::encode(state.social_signing_key.verifying_key().to_bytes()));
    let device_name = {
        let guard = state.social_store.lock().await;
        guard.self_profile().display_name.clone()
    };
    let backup_root = state.saves_backup_dir.clone();
    let gid = game_id.clone();
    let bid = backup_id.clone();

    let restored_hash = tokio::task::spawn_blocking(move || {
        let bundle = load_backup_bundle_by_id(&backup_root, &gid, &bid)?;
        restore_save_snapshot(&bundle, &save_dir, &backup_root, &device_id, &device_name)
            .map_err(|e| format!("failed to restore backup: {e}"))?;
        Ok::<String, String>(bundle.meta.blake3)
    })
    .await
    .map_err(|e| format!("restore backup task failed: {e}"))??;

    set_last_synced_hash(&state.store, &game_id, &restored_hash)?;
    let backups = build_backup_views(&state.saves_backup_dir, &game_id)?;

    Ok(SaveSyncResult {
        game_id,
        status: "synced".to_string(),
        message: format!("Restored backup {backup_id}."),
        conflict: None,
        backups,
    })
}

fn save_diff_status_label(status: SaveDiffStatus) -> &'static str {
    match status {
        SaveDiffStatus::Added => "added",
        SaveDiffStatus::Modified => "modified",
        SaveDiffStatus::Removed => "removed",
        SaveDiffStatus::Unchanged => "unchanged",
    }
}

fn inspect_save_backup_diff_blocking(
    backup_root: &Path,
    game_id: &str,
    backup_id: &str,
    save_dir: &Path,
) -> Result<SaveBackupDiffView, String> {
    validate_safe_id_segment(game_id)?;
    validate_safe_id_segment(backup_id)?;
    let bundle = load_backup_bundle_by_id(backup_root, game_id, backup_id)?;
    let diff = diff_save_bundle_against_dir(&bundle, save_dir)
        .map_err(|e| format!("failed to inspect save backup diff: {e}"))?;
    let files = diff
        .files
        .into_iter()
        .map(|entry| SaveDiffFileView {
            rel_path: entry.rel_path,
            status: save_diff_status_label(entry.status).to_string(),
            backup_size_bytes: entry.backup_size_bytes,
            current_size_bytes: entry.current_size_bytes,
        })
        .collect();
    Ok(SaveBackupDiffView {
        game_id: game_id.to_string(),
        backup_id: backup_id.to_string(),
        backup_created_at: bundle.meta.updated_at.to_rfc3339(),
        backup_device_name: bundle.meta.device_name,
        backup_files_count: diff.backup_files_count,
        current_files_count: diff.current_files_count,
        backup_total_bytes: diff.backup_total_bytes,
        current_total_bytes: diff.current_total_bytes,
        added_count: diff.added_count,
        modified_count: diff.modified_count,
        removed_count: diff.removed_count,
        unchanged_count: diff.unchanged_count,
        files,
    })
}

#[tauri::command]
pub async fn inspect_save_backup_diff(
    state: State<'_, AppState>,
    game_id: String,
    backup_id: String,
) -> Result<SaveBackupDiffView, String> {
    validate_safe_id_segment(&game_id)?;
    validate_safe_id_segment(&backup_id)?;
    let save_dir = resolve_save_dir_by_game_id(&state.store, &game_id)
        .ok_or_else(|| "save folder not configured for this game".to_string())?;
    let backup_root = state.saves_backup_dir.clone();
    let gid = game_id.clone();
    let bid = backup_id.clone();

    tokio::task::spawn_blocking(move || {
        inspect_save_backup_diff_blocking(&backup_root, &gid, &bid, &save_dir)
    })
    .await
    .map_err(|e| format!("inspect save backup diff task failed: {e}"))?
}

#[tauri::command]
pub async fn auto_detect_save_folder(
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
) -> Result<Option<String>, String> {
    validate_safe_id_segment(&game_id)?;
    let installed = state
        .store
        .get_installed_game(&source_id, &game_id)
        .map_err(|e| e.to_string())?;
    let install_dir = installed
        .as_ref()
        .map(|g| PathBuf::from(&g.install_path))
        .unwrap_or_else(|| state.trophies_dir.join("_uninstalled"));
    let title = installed
        .as_ref()
        .map(|g| g.title.clone())
        .or_else(|| {
            state
                .store
                .search_catalog("", Some(&source_id), None)
                .ok()
                .and_then(|entries| {
                    entries
                        .into_iter()
                        .find(|e| e.entry.game_id == game_id)
                        .map(|e| e.entry.title)
                })
        })
        .unwrap_or_else(|| game_id.clone());
    let steam_app_id = resolve_local_steam_app_id(&state.store, &source_id, &game_id, &title);

    let gid = game_id.clone();
    let detected = tokio::task::spawn_blocking(move || {
        auto_detect_save_dir_blocking(&install_dir, &title, steam_app_id).or_else(|| {
            detect_engine_save_folder(&gid, &title, current_os_name(), steam_app_id)
        })
    })
    .await
    .map_err(|e| format!("auto-detect save folder task failed: {e}"))?;

    Ok(detected.map(|p| p.to_string_lossy().to_string()))
}

#[tauri::command]
pub async fn get_game_trophies(
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
) -> Result<GameTrophiesView, String> {
    let install_dir = state
        .store
        .get_installed_game(&source_id, &game_id)
        .map_err(|e| e.to_string())?
        .map(|g| PathBuf::from(g.install_path))
        .unwrap_or_else(|| state.trophies_dir.join("_uninstalled"));
    let trophies_dir = state.trophies_dir.clone();
    let gid = game_id.clone();

    let trophy_state = tokio::task::spawn_blocking(move || {
        load_game_trophies(&install_dir, &trophies_dir, &gid)
    })
    .await
    .map_err(|e| format!("trophy load task failed: {e}"))?
    .map_err(|e| format!("failed to load trophies: {e}"))?;

    Ok(trophy_state_to_view(trophy_state))
}

#[tauri::command]
pub async fn sync_game_trophies(
    app: AppHandle,
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
) -> Result<GameTrophiesView, String> {
    validate_safe_id_segment(&game_id)?;

    let installed = state
        .store
        .get_installed_game(&source_id, &game_id)
        .map_err(|e| e.to_string())?;
    let install_dir = installed
        .as_ref()
        .map(|g| PathBuf::from(&g.install_path))
        .unwrap_or_else(|| state.trophies_dir.join("_uninstalled"));
    let title = installed
        .as_ref()
        .map(|g| g.title.clone())
        .or_else(|| {
            state
                .store
                .search_catalog("", Some(&source_id), None)
                .ok()
                .and_then(|entries| {
                    entries
                        .into_iter()
                        .find(|e| e.entry.game_id == game_id)
                        .map(|e| e.entry.title)
                })
        })
        .unwrap_or_else(|| game_id.clone());

    let steam_app_id =
        resolve_steam_app_id(&state.store, &source_id, &game_id, &title, true).await;

    let check_install = install_dir.clone();
    let check_tdir = state.trophies_dir.clone();
    let check_gid = game_id.clone();
    let has_schema = tokio::task::spawn_blocking(move || {
        has_local_trophy_schema(&check_install, &check_tdir, &check_gid)
    })
    .await
    .map_err(|e| format!("trophy schema check task failed: {e}"))?;

    if !has_schema
        && let Some(app_id) = steam_app_id
        && let Ok(defs) = hydrate_steam_trophy_schema(app_id).await
        && !defs.is_empty()
    {
        let save_tdir = state.trophies_dir.clone();
        let save_gid = game_id.clone();
        let _ = tokio::task::spawn_blocking(move || {
            save_cached_trophy_definitions(&save_tdir, &save_gid, &defs)
        })
        .await;
    }

    let emu_install = install_dir.clone();
    let emu_tdir = state.trophies_dir.clone();
    let emu_gid = game_id.clone();
    let local_events = tokio::task::spawn_blocking(move || {
        sync_local_emulator_trophies(&emu_install, &emu_tdir, &emu_gid, steam_app_id)
    })
    .await
    .map_err(|e| format!("emulator trophy sync task failed: {e}"))?
    .map_err(|e| format!("failed to sync local emulator trophies: {e}"))?;

    if !local_events.is_empty() {
        emit_trophy_unlocked_events(&app, &title, &local_events);
    }

    let maybe_node = state.iroh.lock().await.clone();
    let remote_events = if let Some(iroh_node) = maybe_node {
        let events = sync_trophies_with_social_peers(
            &iroh_node,
            &state.social_store,
            &install_dir,
            &state.trophies_dir,
            &game_id,
        )
        .await;
        if !events.is_empty() {
            emit_trophy_unlocked_events(&app, &title, &events);
        }
        events
    } else {
        Vec::new()
    };

    if (!local_events.is_empty() || !remote_events.is_empty())
        && let Ok(views) = state.build_installed_views()
    {
        emit_if_window_exists(&app, "library-updated", views);
    }

    let final_install = install_dir;
    let final_tdir = state.trophies_dir.clone();
    let final_gid = game_id;
    let trophy_state = tokio::task::spawn_blocking(move || {
        load_game_trophies(&final_install, &final_tdir, &final_gid)
    })
    .await
    .map_err(|e| format!("trophy reload task failed: {e}"))?
    .map_err(|e| format!("failed to load trophies: {e}"))?;

    Ok(trophy_state_to_view(trophy_state))
}

#[tauri::command]
pub async fn get_trophy_showcase(
    state: State<'_, AppState>,
) -> Result<TrophyShowcaseView, String> {
    let store = Arc::clone(&state.store);
    let trophies_dir = state.trophies_dir.clone();
    let local_source_dir = state.local_host.source_dir().to_path_buf();

    tokio::task::spawn_blocking(move || {
        build_trophy_showcase_blocking(&store, &trophies_dir, &local_source_dir)
    })
    .await
    .map_err(|e| format!("trophy showcase task failed: {e}"))?
}

#[tauri::command]
pub async fn get_friend_trophy_summary(
    state: State<'_, AppState>,
    node_id: String,
) -> Result<FriendTrophySummaryView, String> {
    let trimmed = node_id.trim();
    if trimmed.is_empty() {
        return Err("friend node_id cannot be empty".to_string());
    }
    let clean_node_id = IrohNode::parse_node_id(trimmed)
        .unwrap_or_else(|_| trimmed.strip_prefix("iroh:").unwrap_or(trimmed).to_string());

    let display_name = {
        let guard = state.social_store.lock().await;
        guard
            .list_friends()
            .into_iter()
            .find(|f| f.node_id.trim().eq_ignore_ascii_case(&clean_node_id))
            .map(|f| f.display_name)
            .or_else(|| {
                guard.list_circles().into_iter().find_map(|c| {
                    c.members
                        .into_iter()
                        .find(|m| m.node_id.trim().eq_ignore_ascii_case(&clean_node_id))
                        .map(|m| m.display_name)
                })
            })
            .unwrap_or_else(|| {
                let short: String = clean_node_id.chars().take(8).collect();
                format!("Peer {short}")
            })
    };

    let offline_view = FriendTrophySummaryView {
        node_id: clean_node_id.clone(),
        display_name: display_name.clone(),
        reachable: false,
        level: 1,
        total_points: 0,
        total_unlocked: 0,
        platinum_count: 0,
        gold_count: 0,
        silver_count: 0,
        bronze_count: 0,
    };

    let Ok(iroh_node) = state.ensure_iroh_node().await else {
        return Ok(offline_view);
    };

    let Some(TrophyRpcResponse::Summary {
        level,
        total_points,
        total_unlocked,
        platinum_count,
        gold_count,
        silver_count,
        bronze_count,
    }) = fetch_friend_trophy_summary_rpc(&iroh_node, &clean_node_id).await
    else {
        return Ok(offline_view);
    };

    Ok(FriendTrophySummaryView {
        node_id: clean_node_id,
        display_name,
        reachable: true,
        level,
        total_points,
        total_unlocked,
        platinum_count,
        gold_count,
        silver_count,
        bronze_count,
    })
}

#[tauri::command]
pub async fn list_screenshots(
    state: State<'_, AppState>,
    game_id: Option<String>,
) -> Result<Vec<ScreenshotView>, String> {
    let root = state.screenshots_dir.clone();
    tokio::task::spawn_blocking(move || {
        let entries = saves_list_screenshots(&root, game_id.as_deref())
            .map_err(|e| format!("failed to list screenshots: {e}"))?;
        let views = entries
            .into_iter()
            .map(|entry| {
                let (preview_url, width, height) =
                    file_to_data_url_and_dimensions(Path::new(&entry.file_path))
                        .unwrap_or_else(|| (String::new(), 0, 0));
                ScreenshotView {
                    screenshot_id: entry.id,
                    game_id: entry.game_id,
                    file_path: entry.file_path,
                    preview_url,
                    captured_at: entry.captured_at.to_rfc3339(),
                    width,
                    height,
                    size_bytes: entry.size_bytes,
                    caption: entry.caption.unwrap_or_default(),
                }
            })
            .collect();
        Ok::<Vec<ScreenshotView>, String>(views)
    })
    .await
    .map_err(|e| format!("list screenshots task failed: {e}"))?
}

#[tauri::command]
pub async fn import_screenshot(
    state: State<'_, AppState>,
    game_id: String,
    file_path: String,
) -> Result<ScreenshotView, String> {
    let root = state.screenshots_dir.clone();
    let src = expand_tilde_path(file_path.trim());
    tokio::task::spawn_blocking(move || {
        let entry = saves_import_screenshot(&root, &game_id, &src, None)
            .map_err(|e| format!("failed to import screenshot: {e}"))?;
        let (preview_url, width, height) =
            file_to_data_url_and_dimensions(Path::new(&entry.file_path))
                .unwrap_or_else(|| (String::new(), 0, 0));
        Ok::<ScreenshotView, String>(ScreenshotView {
            screenshot_id: entry.id,
            game_id: entry.game_id,
            file_path: entry.file_path,
            preview_url,
            captured_at: entry.captured_at.to_rfc3339(),
            width,
            height,
            size_bytes: entry.size_bytes,
            caption: entry.caption.unwrap_or_default(),
        })
    })
    .await
    .map_err(|e| format!("import screenshot task failed: {e}"))?
}

fn delete_unindexed_media_by_id(
    screenshots_root: &Path,
    game_id: &str,
    screenshot_id: &str,
) -> Result<bool, String> {
    validate_safe_id_segment(game_id)?;
    let trimmed_id = screenshot_id.trim();
    if trimmed_id.is_empty() {
        return Ok(false);
    }
    let canonical_root = fs::canonicalize(screenshots_root)
        .map_err(|e| format!("screenshots directory is not available: {e}"))?;
    let game_dir = screenshots_root.join(game_id);
    let Ok(dir_meta) = fs::symlink_metadata(&game_dir) else {
        return Ok(false);
    };
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return Ok(false);
    }
    let canonical_game_dir = fs::canonicalize(&game_dir)
        .map_err(|e| format!("unable to resolve game screenshots folder: {e}"))?;
    if !canonical_game_dir.starts_with(&canonical_root) {
        return Err("game screenshots directory escapes Peerdeck screenshots root".to_string());
    }
    let Ok(entries) = fs::read_dir(&game_dir) else {
        return Ok(false);
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !is_supported_media_extension(&path) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let id_seed = format!("{game_id}/{file_name}");
        let synthetic_id = blake3::hash(id_seed.as_bytes()).to_hex()[..16].to_string();
        if synthetic_id != trimmed_id {
            continue;
        }
        let canonical_file = fs::canonicalize(&path)
            .map_err(|e| format!("unable to resolve media file path: {e}"))?;
        if !canonical_file.starts_with(&canonical_game_dir) {
            return Err("media file escapes Peerdeck screenshots directory".to_string());
        }
        fs::remove_file(&canonical_file)
            .map_err(|e| format!("failed to delete media file: {e}"))?;
        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
            for sidecar_name in [format!("{stem}.meta.json"), format!("{file_name}.meta.json")] {
                let sidecar = game_dir.join(sidecar_name);
                if let Ok(sc_meta) = fs::symlink_metadata(&sidecar)
                    && !sc_meta.file_type().is_symlink()
                    && sc_meta.is_file()
                    && let Ok(sc_canon) = fs::canonicalize(&sidecar)
                    && sc_canon.starts_with(&canonical_game_dir)
                {
                    let _ = fs::remove_file(sc_canon);
                }
            }
        }
        return Ok(true);
    }
    Ok(false)
}

fn delete_screenshot_blocking(
    screenshots_root: &Path,
    game_id: &str,
    screenshot_id: &str,
) -> Result<(), String> {
    match saves_delete_screenshot(screenshots_root, game_id, screenshot_id) {
        Ok(()) => Ok(()),
        Err(SavesError::ScreenshotNotFound(_)) => {
            if delete_unindexed_media_by_id(screenshots_root, game_id, screenshot_id)? {
                Ok(())
            } else {
                Err(format!("failed to delete screenshot: screenshot not found: {screenshot_id}"))
            }
        }
        Err(err) => Err(format!("failed to delete screenshot: {err}")),
    }
}

#[tauri::command]
pub async fn delete_screenshot(
    state: State<'_, AppState>,
    game_id: String,
    screenshot_id: String,
) -> Result<(), String> {
    let root = state.screenshots_dir.clone();
    tokio::task::spawn_blocking(move || delete_screenshot_blocking(&root, &game_id, &screenshot_id))
        .await
        .map_err(|e| format!("delete screenshot task failed: {e}"))?
}

#[derive(Debug, Deserialize)]
struct MediaSidecarMeta {
    #[serde(default)]
    is_trophy_souvenir: bool,
    #[serde(default)]
    trophy_name: Option<String>,
    #[serde(default)]
    caption: Option<String>,
}

struct RawMediaCandidate {
    id: String,
    game_id: String,
    file_path: PathBuf,
    file_name: String,
    size_bytes: u64,
    captured_at: DateTime<Utc>,
    caption: Option<String>,
}

fn is_supported_media_extension(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "avif"
    )
}

fn read_media_sidecar(file_path: &Path) -> Option<MediaSidecarMeta> {
    let parent = file_path.parent()?;
    let stem = file_path.file_stem()?.to_str()?;
    let file_name = file_path.file_name()?.to_str()?;
    let candidates = [
        parent.join(format!("{stem}.meta.json")),
        parent.join(format!("{file_name}.meta.json")),
        parent.join(format!("{stem}.json")),
    ];
    for sidecar in candidates {
        let Ok(meta) = fs::symlink_metadata(&sidecar) else {
            continue;
        };
        if meta.file_type().is_symlink()
            || !meta.is_file()
            || meta.len() == 0
            || meta.len() > MAX_MEDIA_SIDECAR_BYTES
        {
            continue;
        }
        if let Ok(bytes) = fs::read(&sidecar)
            && let Ok(parsed) = serde_json::from_slice::<MediaSidecarMeta>(&bytes)
        {
            return Some(parsed);
        }
    }
    None
}

fn extract_trophy_name_from_caption(caption: &str) -> Option<(bool, Option<String>)> {
    let trimmed = caption.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    for prefix in ["trophy unlocked:", "trophy:", "souvenir:"] {
        if lower.starts_with(prefix) && trimmed.is_char_boundary(prefix.len()) {
            let rest = trimmed[prefix.len()..].trim();
            let name = (!rest.is_empty()).then(|| rest.to_string());
            return Some((true, name));
        }
    }
    None
}

fn humanize_trophy_stem(raw_after_prefix: &str) -> Option<String> {
    let mut tokens: Vec<&str> = raw_after_prefix
        .split(['-', '_'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    while let Some(last) = tokens.last() {
        let is_timestamp_or_seq =
            last.len() >= 6 && last.bytes().all(|b| b.is_ascii_digit());
        if is_timestamp_or_seq {
            tokens.pop();
        } else {
            break;
        }
    }
    if tokens.is_empty() {
        return None;
    }
    let all_hex_id = tokens.len() == 1
        && tokens[0].len() >= 12
        && tokens[0].bytes().all(|b| b.is_ascii_hexdigit());
    if all_hex_id {
        return None;
    }
    let formatted: Vec<String> = tokens
        .into_iter()
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => {
                    let mut out = first.to_uppercase().to_string();
                    out.push_str(chars.as_str());
                    out
                }
                None => String::new(),
            }
        })
        .filter(|w| !w.is_empty())
        .collect();
    if formatted.is_empty() {
        None
    } else {
        Some(formatted.join(" "))
    }
}

fn detect_trophy_souvenir(
    file_path: &Path,
    file_name: &str,
    caption: Option<&str>,
) -> (bool, Option<String>) {
    let sidecar = read_media_sidecar(file_path);

    let mut is_souvenir = false;
    let mut trophy_name: Option<String> = None;

    if let Some(ref sc) = sidecar {
        if sc.is_trophy_souvenir {
            is_souvenir = true;
        }
        if let Some(ref name) = sc.trophy_name {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                is_souvenir = true;
                trophy_name = Some(trimmed.to_string());
            }
        }
        if trophy_name.is_none()
            && let Some(ref sc_caption) = sc.caption
            && let Some((flag, parsed_name)) = extract_trophy_name_from_caption(sc_caption)
        {
            is_souvenir = is_souvenir || flag;
            if parsed_name.is_some() {
                trophy_name = parsed_name;
            }
        }
    }

    if let Some(cap) = caption
        && let Some((flag, parsed_name)) = extract_trophy_name_from_caption(cap)
    {
        is_souvenir = is_souvenir || flag;
        if trophy_name.is_none() {
            trophy_name = parsed_name;
        }
    }

    let stem = Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file_name);
    let stem_lower = stem.to_ascii_lowercase();
    for prefix in ["trophy-", "trophy_", "souvenir-", "souvenir_"] {
        if stem_lower.starts_with(prefix) && stem.is_char_boundary(prefix.len()) {
            is_souvenir = true;
            if trophy_name.is_none() {
                trophy_name = humanize_trophy_stem(&stem[prefix.len()..]);
            }
            break;
        }
    }

    (is_souvenir, trophy_name)
}

fn build_game_title_lookup(store: &Store) -> HashMap<String, String> {
    let mut titles: HashMap<String, String> = HashMap::new();
    if let Ok(entries) = store.search_catalog("", None, None) {
        for item in entries {
            let trimmed = item.entry.title.trim();
            if !trimmed.is_empty() {
                titles
                    .entry(item.entry.game_id)
                    .or_insert_with(|| trimmed.to_string());
            }
        }
    }
    if let Ok(installed) = store.list_installed_games() {
        for game in installed {
            let trimmed = game.title.trim();
            if !trimmed.is_empty() {
                titles.insert(game.game_id, trimmed.to_string());
            }
        }
    }
    titles
}

fn list_all_media_gallery_blocking(
    screenshots_root: &Path,
    store: &Store,
) -> Result<Vec<MediaGalleryItemView>, String> {
    if !screenshots_root.exists() {
        return Ok(Vec::new());
    }
    let canonical_root = fs::canonicalize(screenshots_root)
        .map_err(|e| format!("failed to canonicalize screenshots root: {e}"))?;

    let mut candidates: Vec<RawMediaCandidate> = Vec::new();
    let mut seen_paths: HashSet<PathBuf> = HashSet::new();

    if let Ok(indexed) = saves_list_screenshots(screenshots_root, None) {
        for entry in indexed {
            let path = PathBuf::from(&entry.file_path);
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() || !meta.is_file() {
                continue;
            }
            let Ok(canonical_file) = fs::canonicalize(&path) else {
                continue;
            };
            if !canonical_file.starts_with(&canonical_root) {
                continue;
            }
            if !seen_paths.insert(canonical_file) {
                continue;
            }
            let file_name = if !entry.filename.trim().is_empty() {
                entry.filename
            } else {
                path.file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default()
                    .to_string()
            };
            candidates.push(RawMediaCandidate {
                id: entry.id,
                game_id: entry.game_id,
                file_path: path,
                file_name,
                size_bytes: meta.len(),
                captured_at: entry.captured_at,
                caption: entry.caption,
            });
        }
    }

    if let Ok(root_entries) = fs::read_dir(screenshots_root) {
        let mut game_dirs: Vec<(String, PathBuf)> = root_entries
            .flatten()
            .filter_map(|dir_entry| {
                let path = dir_entry.path();
                let meta = fs::symlink_metadata(&path).ok()?;
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return None;
                }
                let game_id = dir_entry.file_name().to_str()?.trim().to_string();
                if game_id.is_empty() || game_id.starts_with('.') {
                    return None;
                }
                Some((game_id, path))
            })
            .collect();
        game_dirs.sort_by(|a, b| a.0.cmp(&b.0));

        let mut scanned_files = 0usize;
        for (game_id, game_dir) in game_dirs.into_iter().take(MAX_MEDIA_SCAN_DIRS) {
            if scanned_files >= MAX_MEDIA_SCAN_FILES {
                break;
            }
            let Ok(files) = fs::read_dir(&game_dir) else {
                continue;
            };
            let mut paths: Vec<PathBuf> = files.flatten().map(|e| e.path()).collect();
            paths.sort();

            for path in paths {
                if scanned_files >= MAX_MEDIA_SCAN_FILES {
                    break;
                }
                scanned_files += 1;
                if !is_supported_media_extension(&path) {
                    continue;
                }
                let Ok(meta) = fs::symlink_metadata(&path) else {
                    continue;
                };
                if meta.file_type().is_symlink() || !meta.is_file() {
                    continue;
                }
                let Ok(canonical_file) = fs::canonicalize(&path) else {
                    continue;
                };
                if !canonical_file.starts_with(&canonical_root) {
                    continue;
                }
                if !seen_paths.insert(canonical_file) {
                    continue;
                }
                let file_name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default()
                    .to_string();
                let captured_at = meta
                    .modified()
                    .ok()
                    .map(DateTime::<Utc>::from)
                    .unwrap_or_else(Utc::now);
                let id_seed = format!("{game_id}/{file_name}");
                let id = blake3::hash(id_seed.as_bytes()).to_hex()[..16].to_string();
                candidates.push(RawMediaCandidate {
                    id,
                    game_id: game_id.clone(),
                    file_path: path,
                    file_name,
                    size_bytes: meta.len(),
                    captured_at,
                    caption: None,
                });
            }
        }
    }

    candidates.sort_by(|a, b| {
        b.captured_at
            .cmp(&a.captured_at)
            .then_with(|| b.id.cmp(&a.id))
    });
    candidates.truncate(MAX_MEDIA_GALLERY_ITEMS);

    let title_lookup = build_game_title_lookup(store);
    let mut items = Vec::with_capacity(candidates.len());
    for item in candidates {
        let (data_url, width, height) =
            file_to_data_url_and_dimensions(&item.file_path).unwrap_or_else(|| (String::new(), 0, 0));
        let (is_trophy_souvenir, trophy_name) = detect_trophy_souvenir(
            &item.file_path,
            &item.file_name,
            item.caption.as_deref(),
        );
        let game_title = title_lookup
            .get(&item.game_id)
            .cloned()
            .unwrap_or_else(|| item.game_id.clone());
        items.push(MediaGalleryItemView {
            id: item.id,
            game_id: item.game_id,
            game_title,
            file_path: item.file_path.to_string_lossy().to_string(),
            file_name: item.file_name,
            data_url,
            width,
            height,
            size_bytes: item.size_bytes,
            captured_at: item.captured_at.to_rfc3339(),
            is_trophy_souvenir,
            trophy_name,
        });
    }

    Ok(items)
}

fn validate_media_path_within_root(
    screenshots_root: &Path,
    raw_file_path: &str,
) -> Result<PathBuf, String> {
    let trimmed = raw_file_path.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err("media file path cannot be empty".to_string());
    }
    let canonical_root = fs::canonicalize(screenshots_root)
        .map_err(|e| format!("screenshots directory is not available: {e}"))?;
    let candidate = PathBuf::from(trimmed);
    let meta = fs::symlink_metadata(&candidate)
        .map_err(|e| format!("media file not found: {e}"))?;
    if meta.file_type().is_symlink() {
        return Err("media path cannot be a symbolic link".to_string());
    }
    if !meta.is_file() {
        return Err("media path must point to a regular file".to_string());
    }
    let canonical_file = fs::canonicalize(&candidate)
        .map_err(|e| format!("unable to resolve media file path: {e}"))?;
    if canonical_file == canonical_root || !canonical_file.starts_with(&canonical_root) {
        return Err("media path escapes Peerdeck screenshots directory".to_string());
    }
    Ok(canonical_file)
}

#[cfg(target_os = "windows")]
fn strip_windows_verbatim_for_explorer(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{unc}"))
    } else if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        path.to_path_buf()
    }
}

fn reveal_media_file_in_os_manager(canonical_file: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg("-R")
            .arg(canonical_file)
            .spawn()
            .map_err(|e| format!("failed to open media item in Finder: {e}"))?;
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        let clean = strip_windows_verbatim_for_explorer(canonical_file);
        std::process::Command::new("explorer")
            .arg(format!("/select,{}", clean.display()))
            .spawn()
            .map_err(|e| format!("failed to open media item in Explorer: {e}"))?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let parent = canonical_file
            .parent()
            .ok_or_else(|| "media file has no parent folder".to_string())?;
        std::process::Command::new("xdg-open")
            .arg(parent)
            .spawn()
            .map_err(|e| format!("failed to open media folder: {e}"))?;
        Ok(())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows", unix)))]
    {
        let _ = canonical_file;
        Err("opening media folder is not supported on this platform".to_string())
    }
}

#[tauri::command]
pub async fn list_all_media_gallery(
    state: State<'_, AppState>,
) -> Result<Vec<MediaGalleryItemView>, String> {
    let root = state.screenshots_dir.clone();
    let store = Arc::clone(&state.store);
    tokio::task::spawn_blocking(move || list_all_media_gallery_blocking(&root, &store))
        .await
        .map_err(|e| format!("list media gallery task failed: {e}"))?
}

#[tauri::command]
pub async fn open_media_item_folder(
    state: State<'_, AppState>,
    file_path: String,
) -> Result<(), String> {
    let root = state.screenshots_dir.clone();
    tokio::task::spawn_blocking(move || {
        let canonical_file = validate_media_path_within_root(&root, &file_path)?;
        reveal_media_file_in_os_manager(&canonical_file)
    })
    .await
    .map_err(|e| format!("open media item folder task failed: {e}"))?
}

#[tauri::command]
pub async fn list_game_mods(
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
) -> Result<Vec<GameModView>, String> {
    build_game_mod_views(&state, &source_id, &game_id)
}

#[tauri::command]
pub async fn toggle_game_mod(
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
    mod_id: String,
    enabled: bool,
) -> Result<GameModView, String> {
    let updated = state
        .store
        .set_mod_enabled(&source_id, &game_id, &mod_id, enabled)
        .map_err(|e| e.to_string())?;

    if !updated {
        let installed_game = state
            .store
            .get_installed_game(&source_id, &game_id)
            .map_err(|e| e.to_string())?;
        let manifest_mod = if let Some(ref game) = installed_game {
            state
                .store
                .get_manifest(&game.source_id, &game.game_id, &game.version, &game.platform)
                .map_err(|e| e.to_string())?
                .and_then(|m| {
                    m.payload
                        .mods
                        .into_iter()
                        .find(|entry| entry.mod_id == mod_id)
                })
        } else {
            None
        };

        if let Some(m) = manifest_mod {
            let install_path = installed_game
                .map(|g| PathBuf::from(g.install_path).join(&m.target_subdir))
                .unwrap_or_else(|| PathBuf::from(&m.target_subdir))
                .to_string_lossy()
                .to_string();
            let existing_mods = state
                .store
                .list_installed_mods(&source_id, &game_id)
                .map_err(|e| e.to_string())?;
            let load_order = existing_mods
                .iter()
                .map(|item| item.load_order)
                .max()
                .map(|max_order| max_order.saturating_add(1))
                .unwrap_or(0);
            let record = InstalledModRecord {
                source_id: source_id.clone(),
                game_id: game_id.clone(),
                mod_id: m.mod_id,
                name: m.name,
                version: m.version,
                target_subdir: m.target_subdir,
                enabled,
                install_path,
                load_order,
            };
            state
                .store
                .upsert_installed_mod(&record)
                .map_err(|e| e.to_string())?;
        } else {
            return Err(format!("mod not found: {mod_id}"));
        }
    }

    build_game_mod_views(&state, &source_id, &game_id)?
        .into_iter()
        .find(|m| m.mod_id == mod_id)
        .ok_or_else(|| format!("mod not found after update: {mod_id}"))
}

fn build_game_mod_views(
    state: &AppState,
    source_id: &str,
    game_id: &str,
) -> Result<Vec<GameModView>, String> {
    let installed_mods = state
        .store
        .list_installed_mods(source_id, game_id)
        .map_err(|e| e.to_string())?;
    let mut installed_map: HashMap<String, InstalledModRecord> = installed_mods
        .into_iter()
        .map(|m| (m.mod_id.clone(), m))
        .collect();

    let mut views = Vec::new();
    let now_str = Utc::now().to_rfc3339();

    if let Ok(Some(installed)) = state.store.get_installed_game(source_id, game_id)
        && let Ok(Some(manifest)) = state.store.get_manifest(
            &installed.source_id,
            &installed.game_id,
            &installed.version,
            &installed.platform,
        )
    {
        let updated_at = manifest.payload.release_date.to_rfc3339();
        for mod_ref in manifest.payload.mods {
            let installed_rec = installed_map.remove(&mod_ref.mod_id);
            views.push(GameModView {
                mod_id: mod_ref.mod_id,
                name: mod_ref.name,
                version: mod_ref.version,
                author: "Source Package".to_string(),
                description: mod_ref.description,
                size_bytes: mod_ref.total_size_bytes,
                enabled: installed_rec.as_ref().map(|r| r.enabled).unwrap_or(false),
                installed: installed_rec.is_some(),
                updated_at: updated_at.clone(),
            });
        }
    }

    for (_, rec) in installed_map {
        views.push(GameModView {
            mod_id: rec.mod_id,
            name: rec.name,
            version: rec.version,
            author: "Local Mod".to_string(),
            description: format!("Target folder: {}", rec.target_subdir),
            size_bytes: 0,
            enabled: rec.enabled,
            installed: true,
            updated_at: now_str.clone(),
        });
    }

    views.sort_by_key(|a| a.name.to_lowercase());
    Ok(views)
}

#[tauri::command]
pub async fn get_social_state(state: State<'_, AppState>) -> Result<SocialStateView, String> {
    build_social_state_view(&state).await
}

#[tauri::command]
pub async fn set_display_name(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
) -> Result<SocialStateView, String> {
    {
        let mut guard = state.social_store.lock().await;
        guard
            .set_self_display_name(&name)
            .map_err(|e| e.to_string())?;
    }
    state.refresh_lan_discovery_info().await;
    let activity = state.current_activity.read().await.clone();
    state.broadcast_presence(activity).await;
    let view = build_social_state_view(&state).await?;
    emit_if_window_exists(&app, "social-updated", view.clone());
    Ok(view)
}

#[tauri::command]
pub async fn add_friend(
    app: AppHandle,
    state: State<'_, AppState>,
    code: String,
    display_name: Option<String>,
) -> Result<SocialStateView, String> {
    let trimmed = code.trim();
    if trimmed.is_empty() {
        return Err("friend code cannot be empty".to_string());
    }
    let normalized_node_id = IrohNode::parse_node_id(trimmed)
        .unwrap_or_else(|_| trimmed.strip_prefix("iroh:").unwrap_or(trimmed).to_string());
    let fallback_label = display_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            let short: String = normalized_node_id.chars().take(8).collect();
            format!("Peer {short}")
        });
    let pinned_pk = verifying_key_from_hex(&normalized_node_id)
        .ok()
        .map(|vk| hex::encode(vk.to_bytes()));
    {
        let mut guard = state.social_store.lock().await;
        guard
            .add_friend(&normalized_node_id, &fallback_label, pinned_pk)
            .map_err(|e| e.to_string())?;
    }
    let _ = state.store.record_activity_event(
        "friend_added",
        None,
        &fallback_label,
        &format!("Added {fallback_label} to friends"),
    );
    let activity = state.current_activity.read().await.clone();
    state.broadcast_presence(activity).await;
    let view = build_social_state_view(&state).await?;
    emit_if_window_exists(&app, "social-updated", view.clone());
    Ok(view)
}

#[tauri::command]
pub async fn remove_friend(
    app: AppHandle,
    state: State<'_, AppState>,
    node_id: String,
) -> Result<SocialStateView, String> {
    {
        let mut guard = state.social_store.lock().await;
        guard
            .remove_friend(&node_id)
            .map_err(|e| e.to_string())?;
    }
    let view = build_social_state_view(&state).await?;
    emit_if_window_exists(&app, "social-updated", view.clone());
    Ok(view)
}

#[tauri::command]
pub async fn create_circle(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
) -> Result<PeerdeckCircleView, String> {
    let created = {
        let mut guard = state.social_store.lock().await;
        guard.create_circle(&name).map_err(|e| e.to_string())?
    };
    let view = build_social_state_view(&state).await?;
    emit_if_window_exists(&app, "social-updated", view.clone());
    build_circle_view(&state, &created.circle_id)
        .await?
        .ok_or_else(|| "created circle not found".to_string())
}

#[tauri::command]
pub async fn join_circle(
    app: AppHandle,
    state: State<'_, AppState>,
    invite_code: String,
) -> Result<PeerdeckCircleView, String> {
    let joined = {
        let mut guard = state.social_store.lock().await;
        guard
            .join_circle_from_invite(&invite_code, Utc::now())
            .map_err(|e| e.to_string())?
    };
    let view = build_social_state_view(&state).await?;
    emit_if_window_exists(&app, "social-updated", view.clone());
    build_circle_view(&state, &joined.circle_id)
        .await?
        .ok_or_else(|| "joined circle not found".to_string())
}

#[tauri::command]
pub async fn leave_circle(
    app: AppHandle,
    state: State<'_, AppState>,
    circle_id: String,
) -> Result<(), String> {
    {
        let mut guard = state.social_store.lock().await;
        guard
            .leave_circle(&circle_id)
            .map_err(|e| e.to_string())?;
    }
    let view = build_social_state_view(&state).await?;
    emit_if_window_exists(&app, "social-updated", view);
    Ok(())
}

#[tauri::command]
pub async fn create_circle_invite(
    state: State<'_, AppState>,
    circle_id: String,
) -> Result<String, String> {
    let guard = state.social_store.lock().await;
    let invite = guard
        .create_circle_invite(&circle_id, CIRCLE_INVITE_TTL_SECS)
        .map_err(|e| e.to_string())?;
    encode_circle_invite(&invite).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_friend_chat_messages(
    state: State<'_, AppState>,
    peer_node_id: String,
    limit: Option<usize>,
) -> Result<Vec<ChatMessageView>, String> {
    let clean_peer_id = normalize_peer_node_id(&peer_node_id);
    if clean_peer_id.is_empty() {
        return Err("peer_node_id cannot be empty".to_string());
    }
    let max_limit = limit.unwrap_or(100).clamp(1, MAX_CHAT_MESSAGES_PER_PEER);
    let iroh_node_id = state.local_host.iroh_node_id();
    let guard = state.social_store.lock().await;
    let self_node_id = iroh_node_id.unwrap_or_else(|| guard.self_profile().node_id.clone());
    let messages = guard.list_chat_messages(&clean_peer_id, max_limit);
    let views = messages
        .into_iter()
        .map(|msg| {
            let is_self = msg
                .sender_node_id
                .trim()
                .eq_ignore_ascii_case(self_node_id.trim());
            chat_message_to_view(msg, is_self, true)
        })
        .collect();
    Ok(views)
}

#[tauri::command]
pub async fn send_friend_chat_message(
    app: AppHandle,
    state: State<'_, AppState>,
    peer_node_id: String,
    body: String,
    game_card: Option<ChatGameCardView>,
) -> Result<ChatMessageView, String> {
    let clean_peer_id = normalize_peer_node_id(&peer_node_id);
    if clean_peer_id.is_empty() {
        return Err("peer_node_id cannot be empty".to_string());
    }
    let self_node_id = state
        .local_host
        .iroh_node_id()
        .unwrap_or_else(|| hex::encode(state.social_signing_key.verifying_key().to_bytes()));
    let sender_display_name = {
        let guard = state.social_store.lock().await;
        guard.self_profile().display_name.clone()
    };

    let validated_card = game_card.map(|card| ChatGameShareCard {
        source_id: card.source_id.trim().to_string(),
        game_id: card.game_id.trim().to_string(),
        title: card.title.trim().to_string(),
        share_code: card.share_code.trim().to_string(),
        cover_url: card
            .cover_url
            .as_deref()
            .map(str::trim)
            .filter(|u| u.starts_with("https://") && u.len() <= 512)
            .map(str::to_string),
    });

    let payload = ChatMessagePayload {
        message_id: generate_chat_message_id(),
        sender_node_id: self_node_id,
        recipient_node_id: clean_peer_id.clone(),
        sender_display_name,
        body: body.trim().to_string(),
        game_card: validated_card,
        sent_at: Utc::now(),
    };

    let signed = sign_chat_message(payload, &state.social_signing_key).map_err(|e| e.to_string())?;

    {
        let mut guard = state.social_store.lock().await;
        guard
            .record_chat_message(&clean_peer_id, signed.clone(), false)
            .map_err(|e| e.to_string())?;
    }

    let payload_bytes = serde_json::to_vec(&signed).map_err(|e| e.to_string())?;
    let delivered = match state.ensure_iroh_node().await {
        Ok(node) => matches!(
            tokio::time::timeout(
                CHAT_SEND_TIMEOUT,
                node.send_channel_rpc(&clean_peer_id, CHANNEL_CHAT, payload_bytes),
            )
            .await,
            Ok(Ok(_))
        ),
        Err(_) => false,
    };

    let _ = app;
    Ok(chat_message_to_view(signed, true, delivered))
}

#[tauri::command]
pub async fn mark_friend_chat_read(
    app: AppHandle,
    state: State<'_, AppState>,
    peer_node_id: String,
) -> Result<(), String> {
    let clean_peer_id = normalize_peer_node_id(&peer_node_id);
    if clean_peer_id.is_empty() {
        return Err("peer_node_id cannot be empty".to_string());
    }
    let unread_view = {
        let mut guard = state.social_store.lock().await;
        guard
            .mark_chat_read(&clean_peer_id)
            .map_err(|e| e.to_string())?;
        build_unread_chat_counts_view(&guard)
    };
    emit_if_window_exists(&app, "unread-chat-updated", unread_view);
    Ok(())
}

#[tauri::command]
pub async fn get_unread_chat_counts(
    state: State<'_, AppState>,
) -> Result<UnreadChatCountsView, String> {
    let guard = state.social_store.lock().await;
    Ok(build_unread_chat_counts_view(&guard))
}

#[tauri::command]
pub async fn list_lan_peers(state: State<'_, AppState>) -> Result<Vec<LanPeerView>, String> {
    let peers = state.lan_discovery.list_peers().await;
    let friend_ids: HashSet<String> = {
        let guard = state.social_store.lock().await;
        guard
            .list_friends()
            .into_iter()
            .map(|f| f.node_id.trim().to_ascii_lowercase())
            .collect()
    };
    let connected_source_nodes: HashSet<String> = state
        .store
        .list_sources()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|s| s.document.payload.transports.iroh_node_id)
        .map(|id| id.trim().to_ascii_lowercase())
        .collect();

    Ok(peers
        .into_iter()
        .map(|peer| {
            let key = peer.node_id.trim().to_ascii_lowercase();
            LanPeerView {
                node_id: peer.node_id,
                display_name: peer.display_name,
                device_os: peer.device_os,
                lan_addr: peer.lan_addr,
                shared_games_count: peer.shared_games_count,
                last_seen_at: peer.last_seen_at.to_rfc3339(),
                is_friend: friend_ids.contains(&key),
                is_source_connected: connected_source_nodes.contains(&key),
            }
        })
        .collect())
}

#[tauri::command]
pub async fn connect_lan_peer(
    app: AppHandle,
    state: State<'_, AppState>,
    node_id: String,
    connect_mode: String,
) -> Result<LanConnectResult, String> {
    let clean_node_id = normalize_peer_node_id(&node_id);
    if clean_node_id.is_empty() {
        return Err("LAN peer node_id cannot be empty".to_string());
    }
    let mode = connect_mode.trim().to_ascii_lowercase();
    let wants_friend = matches!(mode.as_str(), "friend" | "both");
    let wants_source = matches!(mode.as_str(), "source" | "both");
    if !wants_friend && !wants_source {
        return Err(format!(
            "invalid connect_mode '{connect_mode}': expected friend, source, or both"
        ));
    }

    let discovered = state.lan_discovery.get_peer(&clean_node_id).await;
    let display_name = discovered
        .as_ref()
        .map(|p| p.display_name.clone())
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| {
            let short: String = clean_node_id.chars().take(8).collect();
            format!("Peer {short}")
        });

    let mut added_friend = false;
    if wants_friend {
        let pinned_pk = verifying_key_from_hex(&clean_node_id)
            .ok()
            .map(|vk| hex::encode(vk.to_bytes()));
        {
            let mut guard = state.social_store.lock().await;
            guard
                .add_friend(&clean_node_id, &display_name, pinned_pk)
                .map_err(|e| e.to_string())?;
        }
        added_friend = true;
        let activity = state.current_activity.read().await.clone();
        state.broadcast_presence(activity).await;
        if let Ok(view) = build_social_state_view(&state).await {
            emit_if_window_exists(&app, "social-updated", view);
        }
    }

    let mut added_source = false;
    let mut synced_games = 0usize;
    if wants_source {
        let source_res: Result<(usize, String), String> = async {
            let iroh_node = state.ensure_iroh_node().await?;
            let (bundle, _) = state
                .fetch_catalog_with_swarm_fallback(Some(clean_node_id.as_str()), None, None, None, &[])
                .await
                .map_err(|e| format!("failed to connect to LAN peer source: {e}"))?;
            let origin_node_id = bundle.source.payload.transports.iroh_node_id.clone();
            let sync = state.verify_and_ingest_bundle(bundle, None)?;
            state
                .register_replicated_source_if_ready(&sync.source_id, origin_node_id)
                .await;
            if clean_node_id != iroh_node.node_id() {
                let _ = state.store.upsert_swarm_peer(&SwarmPeerRecord {
                    source_id: sync.source_id.clone(),
                    game_id: "*".to_string(),
                    version: "*".to_string(),
                    peer_node_id: clean_node_id.clone(),
                    has_catalog: true,
                    has_game: false,
                    last_seen_at: Utc::now(),
                });
            }
            if let Ok(views) = state.build_source_views() {
                emit_if_window_exists(&app, "sources-updated", views);
            }
            Ok((sync.entry_count, sync.source_id))
        }
        .await;

        match source_res {
            Ok((entry_count, _)) => {
                added_source = true;
                synced_games = entry_count;
            }
            Err(err) => {
                if wants_friend {
                    warn!(
                        node_id = %clean_node_id,
                        error = %err,
                        "LAN peer added as friend, source catalog sync skipped"
                    );
                } else {
                    return Err(err);
                }
            }
        }
    }

    Ok(LanConnectResult {
        node_id: clean_node_id,
        display_name,
        added_friend,
        added_source,
        synced_games,
    })
}

async fn resolve_target_peer_display_name(state: &AppState, target_node_id: &str) -> String {
    if let Some(lan_peer) = state.lan_discovery.get_peer(target_node_id).await
        && let Some(clean) =
            sanitize_transfer_text(&lan_peer.display_name, MAX_TRANSFER_SENDER_NAME_CHARS)
    {
        return clean;
    }
    let social_name = {
        let guard = state.social_store.lock().await;
        guard
            .list_friends()
            .into_iter()
            .find(|f| f.node_id.trim().eq_ignore_ascii_case(target_node_id))
            .map(|f| f.display_name)
            .or_else(|| {
                guard
                    .list_circles()
                    .into_iter()
                    .flat_map(|c| c.members.into_iter())
                    .find(|m| m.node_id.trim().eq_ignore_ascii_case(target_node_id))
                    .map(|m| m.display_name)
            })
    };
    if let Some(name) = social_name
        && let Some(clean) = sanitize_transfer_text(&name, MAX_TRANSFER_SENDER_NAME_CHARS)
    {
        return clean;
    }
    let short: String = target_node_id.chars().take(8).collect();
    format!("Peer {short}")
}

#[tauri::command]
pub async fn send_game_to_lan_peer(
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
    target_node_id: String,
) -> Result<SendTransferOfferResult, String> {
    let trimmed_game_id = game_id.trim().to_string();
    validate_safe_id_segment(&trimmed_game_id)?;
    let trimmed_source_id = source_id.trim().to_string();
    if !trimmed_source_id.is_empty() {
        validate_safe_id_segment(&trimmed_source_id)?;
    }

    let clean_target = normalize_peer_node_id(&target_node_id);
    if clean_target.is_empty() {
        return Err("target_node_id cannot be empty".to_string());
    }
    let clean_target = IrohNode::parse_node_id(&clean_target)
        .map_err(|e| format!("invalid target peer node_id: {e}"))?;

    let iroh_node = state.ensure_iroh_node().await?;
    let self_node_id = iroh_node.node_id();
    if clean_target.eq_ignore_ascii_case(&self_node_id) {
        return Err("cannot send a game to this same PC".to_string());
    }

    let local_games = state.local_host.load_local_games()?;
    let (resolved_source_id, resolved_game_id, resolved_title, resolved_version, resolved_size_bytes, resolved_cover_url) =
        if let Some(local_game) = local_games.into_iter().find(|g| g.game_id == trimmed_game_id) {
            let folder = PathBuf::from(&local_game.folder_path);
            if !folder.is_dir() {
                return Err(format!(
                    "shared game folder is missing on disk: {}",
                    local_game.folder_path
                ));
            }
            let p2p_port = {
                state
                    .engine
                    .lock()
                    .await
                    .as_ref()
                    .and_then(|e| e.listen_port())
                    .unwrap_or(0)
            };
            let (share_url, source_doc, _) = state.local_host.ensure_source_ready(p2p_port).await?;
            iroh_node
                .set_catalog_source_dir(state.local_host.source_dir().to_path_buf())
                .await;
            iroh_node
                .register_shared_game(
                    local_game.game_id.clone(),
                    local_game.version.clone(),
                    folder,
                )
                .await;
            let cover =
                resolve_transfer_cover_url(local_game.cover_url.as_deref(), Some(&share_url));
            (
                source_doc.payload.source_id,
                local_game.game_id,
                local_game.title,
                local_game.version,
                local_game.total_size_bytes,
                cover,
            )
        } else {
            let installed = state
                .store
                .get_installed_game(&trimmed_source_id, &trimmed_game_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| {
                    format!(
                        "game '{trimmed_game_id}' is not installed locally or shared in Host Library"
                    )
                })?;
            let install_dir = PathBuf::from(&installed.install_path);
            if !install_dir.is_dir() {
                return Err(format!(
                    "installed game folder is missing on disk: {}",
                    installed.install_path
                ));
            }
            if is_external_like_source_id(&installed.source_id) {
                return Err(
                    "Share this game in Host Library first before sending it to a nearby PC."
                        .to_string(),
                );
            }
            let stored_source = state
                .store
                .get_source(&installed.source_id)
                .map_err(|e| e.to_string())?;
            let manifest = state
                .store
                .get_manifest(
                    &installed.source_id,
                    &installed.game_id,
                    &installed.version,
                    &installed.platform,
                )
                .map_err(|e| e.to_string())?;
            let (Some(stored_source), Some(manifest)) = (stored_source, manifest) else {
                return Err(
                    "Share this game in Host Library first before sending it to a nearby PC."
                        .to_string(),
                );
            };
            let replicated_dir =
                replicated_sources_root(&state.catalog_cache_dir).join(&installed.source_id);
            if !replicated_dir.join("source.json").is_file() {
                return Err(
                    "Sync this game's source or share it in Host Library first before sending it to a nearby PC."
                        .to_string(),
                );
            }
            let origin_node_id = stored_source.document.payload.transports.iroh_node_id.clone();
            state
                .register_replicated_source_if_ready(&installed.source_id, origin_node_id)
                .await;
            iroh_node
                .register_shared_game(
                    installed.game_id.clone(),
                    installed.version.clone(),
                    install_dir,
                )
                .await;
            let size_bytes = if installed.size_bytes > 0 {
                installed.size_bytes
            } else {
                manifest.payload.distribution.total_size_bytes
            };
            let cover = resolve_transfer_cover_url(
                manifest.payload.metadata.cover_url.as_deref(),
                stored_source
                    .document
                    .payload
                    .transports
                    .https_mirrors
                    .first()
                    .map(String::as_str),
            );
            (
                installed.source_id,
                installed.game_id,
                installed.title,
                installed.version,
                size_bytes,
                cover,
            )
        };

    validate_safe_id_segment(&resolved_source_id)?;
    validate_safe_id_segment(&resolved_game_id)?;

    let clean_title = sanitize_transfer_text(&resolved_title, MAX_TRANSFER_TITLE_CHARS)
        .unwrap_or_else(|| resolved_game_id.clone());
    let clean_version = sanitize_transfer_text(&resolved_version, MAX_TRANSFER_VERSION_CHARS)
        .unwrap_or_else(|| "1.0.0".to_string());
    let sender_name = {
        let guard = state.social_store.lock().await;
        sanitize_transfer_text(&guard.self_profile().display_name, MAX_TRANSFER_SENDER_NAME_CHARS)
            .unwrap_or_else(|| "Nearby PC".to_string())
    };
    let target_name = resolve_target_peer_display_name(&state, &clean_target).await;
    let offer_id = generate_transfer_offer_id(&resolved_source_id, &resolved_game_id, &clean_target);

    let wire_payload = TransferOfferWirePayload {
        offer_id: offer_id.clone(),
        sender_node_id: self_node_id,
        sender_name,
        source_id: resolved_source_id,
        game_id: resolved_game_id.clone(),
        title: clean_title.clone(),
        version: clean_version,
        size_bytes: resolved_size_bytes,
        cover_url: resolved_cover_url,
    };
    let payload_bytes = serde_json::to_vec(&wire_payload).map_err(|e| e.to_string())?;
    if payload_bytes.len() > MAX_TRANSFER_OFFER_PAYLOAD_BYTES {
        return Err("transfer offer payload exceeds maximum size".to_string());
    }

    match tokio::time::timeout(
        TRANSFER_OFFER_SEND_TIMEOUT,
        iroh_node.send_channel_rpc(&clean_target, CHANNEL_TRANSFER_OFFER, payload_bytes),
    )
    .await
    {
        Ok(Ok(_)) => {}
        Ok(Err(err)) => {
            return Err(format!("failed to send game offer to {target_name}: {err}"));
        }
        Err(_) => {
            return Err(format!(
                "timed out waiting for {target_name} to receive the game offer"
            ));
        }
    }

    let _ = state.store.record_activity_event(
        "lan_transfer_sent",
        Some(&resolved_game_id),
        &clean_title,
        &format!("Sent to {target_name}"),
    );

    Ok(SendTransferOfferResult {
        offer_id,
        target_node_id: clean_target,
        target_name,
        game_id: resolved_game_id,
        title: clean_title,
    })
}

#[tauri::command]
pub async fn list_pending_transfer_offers(
    state: State<'_, AppState>,
) -> Result<Vec<TransferOfferView>, String> {
    let mut guard = state.pending_transfer_offers.lock().await;
    prune_expired_transfer_offers(&mut guard, Utc::now());
    Ok(guard.clone())
}

#[tauri::command]
pub async fn accept_transfer_offer(
    app: AppHandle,
    state: State<'_, AppState>,
    offer_id: String,
    target_dir: Option<String>,
) -> Result<DownloadView, String> {
    let clean_offer_id = offer_id.trim().to_string();
    validate_safe_id_segment(&clean_offer_id)?;

    let (offer_opt, pruned_snapshot) = {
        let mut guard = state.pending_transfer_offers.lock().await;
        let before = guard.len();
        prune_expired_transfer_offers(&mut guard, Utc::now());
        let found = guard.iter().find(|o| o.offer_id == clean_offer_id).cloned();
        let snapshot = if guard.len() != before {
            Some(guard.clone())
        } else {
            None
        };
        (found, snapshot)
    };
    if let Some(snapshot) = pruned_snapshot {
        emit_if_window_exists(&app, "transfer-offers-updated", snapshot);
    }
    let offer =
        offer_opt.ok_or_else(|| format!("transfer offer not found or expired: {clean_offer_id}"))?;

    let iroh_node = state.ensure_iroh_node().await?;
    let mut matched_bundle: Option<FetchedSourceBundle> = None;
    let mut fetch_error: Option<String> = None;

    match state
        .fetch_catalog_with_swarm_fallback(Some(&offer.sender_node_id), None, None, None, &[])
        .await
    {
        Ok((bundle, _)) => {
            if bundle
                .catalog
                .payload
                .entries
                .iter()
                .any(|entry| entry.game_id == offer.game_id)
            {
                matched_bundle = Some(bundle);
            } else {
                fetch_error = Some(format!(
                    "sender catalog does not contain game {}",
                    offer.game_id
                ));
            }
        }
        Err(err) => {
            fetch_error = Some(err);
        }
    }

    if matched_bundle.is_none() {
        match fetch_replicated_catalog_from_peer(
            &iroh_node,
            &offer.sender_node_id,
            Some(offer.source_id.clone()),
            None,
        )
        .await
        {
            Ok(bundle) => {
                if bundle
                    .catalog
                    .payload
                    .entries
                    .iter()
                    .any(|entry| entry.game_id == offer.game_id)
                {
                    matched_bundle = Some(bundle);
                } else {
                    fetch_error = Some(format!(
                        "replicated source {} does not contain game {}",
                        offer.source_id, offer.game_id
                    ));
                }
            }
            Err(rep_err) => {
                if fetch_error.is_none() {
                    fetch_error = Some(rep_err);
                }
            }
        }
    }

    let bundle = matched_bundle.ok_or_else(|| {
        format!(
            "failed to sync game catalog from {}: {}",
            offer.sender_name,
            fetch_error.unwrap_or_else(|| "game not found in sender catalog".to_string())
        )
    })?;

    let matched_version = bundle
        .catalog
        .payload
        .entries
        .iter()
        .find(|entry| entry.game_id == offer.game_id)
        .map(|entry| entry.version.clone())
        .unwrap_or_else(|| offer.version.clone());
    let origin_node_id = bundle.source.payload.transports.iroh_node_id.clone();
    let sync = state.verify_and_ingest_bundle(bundle, None)?;
    let verified_source_id = sync.source_id;
    state
        .register_replicated_source_if_ready(&verified_source_id, origin_node_id)
        .await;

    if !offer
        .sender_node_id
        .eq_ignore_ascii_case(&iroh_node.node_id())
    {
        let now = Utc::now();
        let _ = state.store.upsert_swarm_peer(&SwarmPeerRecord {
            source_id: verified_source_id.clone(),
            game_id: offer.game_id.clone(),
            version: matched_version,
            peer_node_id: offer.sender_node_id.clone(),
            has_catalog: true,
            has_game: true,
            last_seen_at: now,
        });
        let _ = state.store.upsert_swarm_peer(&SwarmPeerRecord {
            source_id: verified_source_id.clone(),
            game_id: "*".to_string(),
            version: "*".to_string(),
            peer_node_id: offer.sender_node_id.clone(),
            has_catalog: true,
            has_game: false,
            last_seen_at: now,
        });
    }

    if let Ok(views) = state.build_source_views() {
        emit_if_window_exists(&app, "sources-updated", views);
    }

    let resolved_folder_id = target_dir.and_then(|raw| {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Ok(folders) = state.store.list_library_folders()
            && let Some(found) = folders
                .into_iter()
                .find(|f| f.folder_id == trimmed || f.path == trimmed)
        {
            return Some(found.folder_id);
        }
        Some(trimmed.to_string())
    });

    let download_view = start_game_install_internal(
        &app,
        &state,
        verified_source_id,
        offer.game_id.clone(),
        resolved_folder_id,
        Some(offer.sender_node_id.clone()),
    )
    .await?;

    let updated_offers = {
        let mut guard = state.pending_transfer_offers.lock().await;
        guard.retain(|o| o.offer_id != offer.offer_id);
        guard.clone()
    };
    emit_if_window_exists(&app, "transfer-offers-updated", updated_offers);

    Ok(download_view)
}

#[tauri::command]
pub async fn decline_transfer_offer(
    app: AppHandle,
    state: State<'_, AppState>,
    offer_id: String,
) -> Result<Vec<TransferOfferView>, String> {
    let trimmed = offer_id.trim();
    if !trimmed.is_empty() {
        validate_safe_id_segment(trimmed)?;
    }
    let updated = {
        let mut guard = state.pending_transfer_offers.lock().await;
        prune_expired_transfer_offers(&mut guard, Utc::now());
        guard.retain(|o| o.offer_id != trimmed);
        guard.clone()
    };
    emit_if_window_exists(&app, "transfer-offers-updated", updated.clone());
    Ok(updated)
}

async fn build_social_state_view(state: &AppState) -> Result<SocialStateView, String> {
    let iroh_opt = state.iroh.lock().await.clone();
    let iroh_node_id = state.local_host.iroh_node_id();
    let current_activity = state.current_activity.read().await.clone();

    let (profile, friends_raw, circles_raw, circle_invite) = {
        let guard = state.social_store.lock().await;
        let profile = guard.self_profile().clone();
        let friends = guard.list_friends();
        let circles = guard.list_circles();
        let invite = circles
            .first()
            .and_then(|c| guard.create_circle_invite(&c.circle_id, CIRCLE_INVITE_TTL_SECS).ok())
            .and_then(|inv| encode_circle_invite(&inv).ok())
            .unwrap_or_default();
        (profile, friends, circles, invite)
    };

    let effective_node_id = iroh_node_id.unwrap_or_else(|| profile.node_id.clone());
    let friend_code = format!("iroh:{effective_node_id}");

    let mut friend_status_map: HashMap<String, (String, Option<String>)> = HashMap::new();
    let mut friends = Vec::with_capacity(friends_raw.len());

    for f in friends_raw {
        let (status, current_game) = map_activity_status(&f.activity);
        friend_status_map.insert(f.node_id.clone(), (status.clone(), current_game.clone()));
        let conn_kind = if let Some(ref node) = iroh_opt {
            map_connection_type(&node.connection_kind_for_peer(&f.node_id))
        } else {
            "encrypted_relay".to_string()
        };
        friends.push(FriendView {
            share_code: format!("iroh:{}", f.node_id),
            node_id: f.node_id,
            display_name: f.display_name,
            status,
            current_game,
            last_seen_at: f.last_seen_at.map(|ts| ts.to_rfc3339()),
            shared_games_count: f.shared_games_count,
            connection_type: conn_kind,
        });
    }

    let (self_status, self_game) = map_activity_status(&current_activity);
    let circle = circles_raw.into_iter().next().map(|c| {
        let members = c
            .members
            .into_iter()
            .map(|m| {
                let is_self = m.node_id == profile.node_id || m.node_id == effective_node_id;
                let (status, current_game) = if is_self {
                    (self_status.clone(), self_game.clone())
                } else {
                    friend_status_map
                        .get(&m.node_id)
                        .cloned()
                        .unwrap_or_else(|| ("offline".to_string(), None))
                };
                let role = if m.role == CIRCLE_ROLE_OWNER {
                    "host".to_string()
                } else {
                    "member".to_string()
                };
                CircleMemberView {
                    node_id: m.node_id,
                    display_name: m.display_name,
                    role,
                    status,
                    current_game,
                    joined_at: m.joined_at.to_rfc3339(),
                }
            })
            .collect();
        PeerdeckCircleView {
            circle_id: c.circle_id,
            name: c.name,
            invite_code: circle_invite,
            max_members: MAX_CIRCLE_MEMBERS,
            members,
        }
    });

    Ok(SocialStateView {
        display_name: profile.display_name,
        node_id: effective_node_id,
        friend_code,
        friends,
        circle,
    })
}

async fn build_circle_view(
    state: &AppState,
    circle_id: &str,
) -> Result<Option<PeerdeckCircleView>, String> {
    let iroh_node_id = state.local_host.iroh_node_id();
    let current_activity = state.current_activity.read().await.clone();

    let (profile, friends_raw, circle_opt, invite_code) = {
        let guard = state.social_store.lock().await;
        let profile = guard.self_profile().clone();
        let friends = guard.list_friends();
        let circle = guard.get_circle(circle_id);
        let invite = circle
            .as_ref()
            .and_then(|c| guard.create_circle_invite(&c.circle_id, CIRCLE_INVITE_TTL_SECS).ok())
            .and_then(|inv| encode_circle_invite(&inv).ok())
            .unwrap_or_default();
        (profile, friends, circle, invite)
    };

    let Some(c) = circle_opt else {
        return Ok(None);
    };

    let effective_node_id = iroh_node_id.unwrap_or_else(|| profile.node_id.clone());
    let mut friend_status_map: HashMap<String, (String, Option<String>)> = HashMap::new();
    for f in friends_raw {
        friend_status_map.insert(f.node_id, map_activity_status(&f.activity));
    }
    let (self_status, self_game) = map_activity_status(&current_activity);

    let members = c
        .members
        .into_iter()
        .map(|m| {
            let is_self = m.node_id == profile.node_id || m.node_id == effective_node_id;
            let (status, current_game) = if is_self {
                (self_status.clone(), self_game.clone())
            } else {
                friend_status_map
                    .get(&m.node_id)
                    .cloned()
                    .unwrap_or_else(|| ("offline".to_string(), None))
            };
            let role = if m.role == CIRCLE_ROLE_OWNER {
                "host".to_string()
            } else {
                "member".to_string()
            };
            CircleMemberView {
                node_id: m.node_id,
                display_name: m.display_name,
                role,
                status,
                current_game,
                joined_at: m.joined_at.to_rfc3339(),
            }
        })
        .collect();

    Ok(Some(PeerdeckCircleView {
        circle_id: c.circle_id,
        name: c.name,
        invite_code,
        max_members: MAX_CIRCLE_MEMBERS,
        members,
    }))
}

fn map_activity_status(activity: &PresenceActivity) -> (String, Option<String>) {
    match activity {
        PresenceActivity::Online => ("online".to_string(), None),
        PresenceActivity::Playing { game_title, .. } => {
            ("playing".to_string(), Some(game_title.clone()))
        }
        PresenceActivity::Away => ("away".to_string(), None),
        PresenceActivity::Offline => ("offline".to_string(), None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::probe_image_dimensions;
    use opendepot_social::{PresenceHeartbeatPayload, generate_signing_key, sign_presence};

    fn unique_temp_dir(prefix: &str) -> PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("peerdeck-{prefix}-{stamp}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn saves_channel_rejects_unauthorized_peer_and_allows_friend_and_circle_member() {
        let root = unique_temp_dir("saves-auth");
        let db_path = root.join("test.db");
        let backup_root = root.join("backups");
        let save_dir = root.join("game-saves");
        fs::create_dir_all(&backup_root).unwrap();
        fs::create_dir_all(&save_dir).unwrap();
        fs::write(save_dir.join("slot1.sav"), b"local-progress-v1").unwrap();

        let store = Arc::new(Store::open(&db_path).unwrap());
        store
            .upsert_game_properties(&opendepot_store::GamePropertiesRecord {
                source_id: "src-local".to_string(),
                game_id: "starlight".to_string(),
                save_dir_override: Some(save_dir.to_string_lossy().to_string()),
                ..Default::default()
            })
            .unwrap();

        let social_path = root.join("social.json");
        let mut social = SocialStore::load_or_init(&social_path, "local-owner-id", "Host").unwrap();
        social
            .add_friend("friend-node-01", "Alice", None)
            .unwrap();
        let circle = social.create_circle("Squad").unwrap();
        social
            .add_circle_member(&circle.circle_id, "circle-member-02", "Bob", None)
            .unwrap();

        let social_store = Arc::new(AsyncMutex::new(social));
        let handler = make_saves_channel_handler(
            Arc::clone(&store),
            backup_root.clone(),
            Arc::clone(&social_store),
            "local-owner-id".to_string(),
        );

        let get_req = serde_json::to_vec(&SaveRpcRequest::GetLatestSave {
            game_id: "starlight".to_string(),
        })
        .unwrap();

        let stranger_get = (handler)("stranger-peer-99".to_string(), get_req.clone()).await;
        assert!(stranger_get.is_err());

        let friend_get = (handler)("friend-node-01".to_string(), get_req.clone()).await;
        assert!(friend_get.is_ok());
        let decoded_friend: SaveRpcResponse = serde_json::from_slice(&friend_get.unwrap()).unwrap();
        let fetched_bundle = match decoded_friend {
            SaveRpcResponse::LatestSave { bundle } => bundle.expect("friend should receive save"),
            SaveRpcResponse::PushAck { .. } => panic!("unexpected push ack"),
        };
        assert_eq!(fetched_bundle.meta.game_id, "starlight");

        let circle_get = (handler)("circle-member-02".to_string(), get_req).await;
        assert!(circle_get.is_ok());

        let push_req = serde_json::to_vec(&SaveRpcRequest::PushSave {
            bundle: fetched_bundle,
        })
        .unwrap();
        let stranger_push = (handler)("stranger-peer-99".to_string(), push_req.clone()).await;
        assert!(stranger_push.is_err());

        let friend_push = (handler)("friend-node-01".to_string(), push_req).await;
        assert!(friend_push.is_ok());

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn presence_channel_verifies_ed25519_and_blocks_spoofing() {
        let root = unique_temp_dir("presence-auth");
        let social_path = root.join("social.json");
        let friend_key = generate_signing_key();
        let friend_node_id = hex::encode(friend_key.verifying_key().to_bytes());
        let attacker_key = generate_signing_key();
        let attacker_node_id = hex::encode(attacker_key.verifying_key().to_bytes());

        let mut social = SocialStore::load_or_init(&social_path, "self-node", "Host").unwrap();
        social.add_friend(&friend_node_id, "Alice", None).unwrap();
        let social_store = Arc::new(AsyncMutex::new(social));

        let handler = make_presence_channel_handler(Arc::clone(&social_store));

        let spoofed_hb = sign_presence(
            PresenceHeartbeatPayload {
                node_id: friend_node_id.clone(),
                display_name: "EvilSpoofer".to_string(),
                activity: PresenceActivity::Online,
                shared_games_count: 99,
                timestamp: Utc::now(),
            },
            &attacker_key,
        )
        .unwrap();
        let spoof_res = (handler)(
            attacker_node_id.clone(),
            serde_json::to_vec(&spoofed_hb).unwrap(),
        )
        .await;
        assert!(spoof_res.is_err());

        let unknown_hb = sign_presence(
            PresenceHeartbeatPayload {
                node_id: attacker_node_id.clone(),
                display_name: "Stranger".to_string(),
                activity: PresenceActivity::Online,
                shared_games_count: 1,
                timestamp: Utc::now(),
            },
            &attacker_key,
        )
        .unwrap();
        let unknown_res = (handler)(
            attacker_node_id.clone(),
            serde_json::to_vec(&unknown_hb).unwrap(),
        )
        .await;
        assert!(unknown_res.is_err());

        let mut tampered_hb = sign_presence(
            PresenceHeartbeatPayload {
                node_id: friend_node_id.clone(),
                display_name: "Alice".to_string(),
                activity: PresenceActivity::Online,
                shared_games_count: 3,
                timestamp: Utc::now(),
            },
            &friend_key,
        )
        .unwrap();
        tampered_hb.payload.display_name = "TamperedAlice".to_string();
        let tampered_res = (handler)(
            friend_node_id.clone(),
            serde_json::to_vec(&tampered_hb).unwrap(),
        )
        .await;
        assert!(tampered_res.is_err());

        let valid_hb = sign_presence(
            PresenceHeartbeatPayload {
                node_id: friend_node_id.clone(),
                display_name: "Alice Online".to_string(),
                activity: PresenceActivity::Playing {
                    game_id: "hollow".to_string(),
                    game_title: "Hollow Signal".to_string(),
                    started_at: Utc::now(),
                },
                shared_games_count: 4,
                timestamp: Utc::now(),
            },
            &friend_key,
        )
        .unwrap();
        let valid_res = (handler)(
            friend_node_id.clone(),
            serde_json::to_vec(&valid_hb).unwrap(),
        )
        .await;
        assert!(valid_res.is_ok());

        let guard = social_store.lock().await;
        let friend = guard.get_friend(&friend_node_id).unwrap();
        assert_eq!(friend.display_name, "Alice Online");
        assert_eq!(friend.shared_games_count, 4);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn probes_png_jpeg_and_webp_dimensions() {
        let mut png = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&1920u32.to_be_bytes());
        png.extend_from_slice(&1080u32.to_be_bytes());
        assert_eq!(probe_image_dimensions(&png), Some((1920, 1080)));

        let jpeg = vec![
            0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x05, 0xA0, 0x0A, 0x00, 0x03, 0x01, 0x11,
            0x00, 0xFF, 0xD9,
        ];
        assert_eq!(probe_image_dimensions(&jpeg), Some((2560, 1440)));

        let mut webp = b"RIFF\x00\x00\x00\x00WEBPVP8X".to_vec();
        webp.extend_from_slice(&[0u8; 8]);
        let w_minus_1: u32 = 1280 - 1;
        let h_minus_1: u32 = 720 - 1;
        webp.push((w_minus_1 & 0xFF) as u8);
        webp.push(((w_minus_1 >> 8) & 0xFF) as u8);
        webp.push(((w_minus_1 >> 16) & 0xFF) as u8);
        webp.push((h_minus_1 & 0xFF) as u8);
        webp.push(((h_minus_1 >> 8) & 0xFF) as u8);
        webp.push(((h_minus_1 >> 16) & 0xFF) as u8);
        assert_eq!(probe_image_dimensions(&webp), Some((1280, 720)));
    }

    #[tokio::test]
    async fn chat_channel_verifies_ed25519_recipient_and_records_unread() {
        let root = unique_temp_dir("chat-auth");
        let social_path = root.join("social.json");

        let self_key = generate_signing_key();
        let self_node_id = hex::encode(self_key.verifying_key().to_bytes());
        let friend_key = generate_signing_key();
        let friend_node_id = hex::encode(friend_key.verifying_key().to_bytes());
        let attacker_key = generate_signing_key();
        let attacker_node_id = hex::encode(attacker_key.verifying_key().to_bytes());

        let mut social = SocialStore::load_or_init(&social_path, &self_node_id, "Host").unwrap();
        social
            .add_friend(&friend_node_id, "Alice", Some(friend_node_id.clone()))
            .unwrap();
        let social_store = Arc::new(AsyncMutex::new(social));

        let handler = make_chat_channel_handler(
            Arc::clone(&social_store),
            self_node_id.clone(),
            Arc::new(StdMutex::new(None)),
        );

        let oversized = vec![b'a'; MAX_CHAT_PAYLOAD_BYTES + 1];
        assert!((handler)(friend_node_id.clone(), oversized).await.is_err());

        let stranger_msg = sign_chat_message(
            ChatMessagePayload {
                message_id: "msg-stranger-1".to_string(),
                sender_node_id: attacker_node_id.clone(),
                recipient_node_id: self_node_id.clone(),
                sender_display_name: "Stranger".to_string(),
                body: "Hello".to_string(),
                game_card: None,
                sent_at: Utc::now(),
            },
            &attacker_key,
        )
        .unwrap();
        assert!(
            (handler)(
                attacker_node_id.clone(),
                serde_json::to_vec(&stranger_msg).unwrap()
            )
            .await
            .is_err()
        );

        let wrong_recipient = sign_chat_message(
            ChatMessagePayload {
                message_id: "msg-wrong-rec".to_string(),
                sender_node_id: friend_node_id.clone(),
                recipient_node_id: attacker_node_id.clone(),
                sender_display_name: "Alice".to_string(),
                body: "Wrong target".to_string(),
                game_card: None,
                sent_at: Utc::now(),
            },
            &friend_key,
        )
        .unwrap();
        assert!(
            (handler)(
                friend_node_id.clone(),
                serde_json::to_vec(&wrong_recipient).unwrap()
            )
            .await
            .is_err()
        );

        let forged_msg = sign_chat_message(
            ChatMessagePayload {
                message_id: "msg-forged".to_string(),
                sender_node_id: friend_node_id.clone(),
                recipient_node_id: self_node_id.clone(),
                sender_display_name: "Alice".to_string(),
                body: "Forged".to_string(),
                game_card: None,
                sent_at: Utc::now(),
            },
            &attacker_key,
        )
        .unwrap();
        assert!(
            (handler)(
                friend_node_id.clone(),
                serde_json::to_vec(&forged_msg).unwrap()
            )
            .await
            .is_err()
        );

        let valid_msg = sign_chat_message(
            ChatMessagePayload {
                message_id: "msg-valid-1".to_string(),
                sender_node_id: friend_node_id.clone(),
                recipient_node_id: self_node_id.clone(),
                sender_display_name: "Alice".to_string(),
                body: "Ready to play?".to_string(),
                game_card: Some(ChatGameShareCard {
                    source_id: "local-src".to_string(),
                    game_id: "hollow-knight".to_string(),
                    title: "Hollow Knight".to_string(),
                    share_code: "iroh:abc123".to_string(),
                    cover_url: Some("https://cdn.example.org/cover.jpg".to_string()),
                }),
                sent_at: Utc::now(),
            },
            &friend_key,
        )
        .unwrap();
        let valid_bytes = serde_json::to_vec(&valid_msg).unwrap();
        assert!((handler)(friend_node_id.clone(), valid_bytes.clone()).await.is_ok());
        assert!((handler)(friend_node_id.clone(), valid_bytes).await.is_ok());

        let guard = social_store.lock().await;
        let stored = guard.list_chat_messages(&friend_node_id, 10);
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].message_id, "msg-valid-1");
        assert_eq!(guard.total_unread_chat_count(), 1);

        let _ = fs::remove_dir_all(&root);
    }

    fn minimal_png_bytes(width: u32, height: u32) -> Vec<u8> {
        let mut png = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&width.to_be_bytes());
        png.extend_from_slice(&height.to_be_bytes());
        png.extend_from_slice(&[8, 2, 0, 0, 0, 0, 0, 0, 0]);
        png
    }

    #[test]
    fn media_gallery_aggregates_games_detects_souvenirs_and_resolves_titles() {
        let root = unique_temp_dir("media-gallery");
        let screenshots_root = root.join("screenshots");
        let imports_dir = root.join("imports");
        fs::create_dir_all(&screenshots_root).unwrap();
        fs::create_dir_all(&imports_dir).unwrap();

        let store = Store::open_in_memory().unwrap();
        store
            .upsert_installed_game(&opendepot_store::InstalledGameRecord {
                source_id: "src-local".to_string(),
                game_id: "hollow-knight".to_string(),
                version: "1.5.78".to_string(),
                platform: "windows".to_string(),
                title: "Hollow Knight".to_string(),
                install_path: "/games/hollow-knight".to_string(),
                size_bytes: 1024,
                playtime_seconds: 120,
                last_played_at: None,
                installed_at: Utc::now(),
            })
            .unwrap();

        let src_shot = imports_dir.join("boss.png");
        fs::write(&src_shot, minimal_png_bytes(1920, 1080)).unwrap();
        saves_import_screenshot(
            &screenshots_root,
            "hollow-knight",
            &src_shot,
            Some("Trophy Unlocked: Dream No More".to_string()),
        )
        .unwrap();

        let celeste_dir = screenshots_root.join("celeste-unlisted");
        fs::create_dir_all(&celeste_dir).unwrap();
        fs::write(
            celeste_dir.join("trophy-summit_climber.png"),
            minimal_png_bytes(1280, 720),
        )
        .unwrap();
        fs::write(
            celeste_dir.join("regular_view.png"),
            minimal_png_bytes(800, 600),
        )
        .unwrap();
        fs::write(
            celeste_dir.join("sidecar_shot.png"),
            minimal_png_bytes(640, 480),
        )
        .unwrap();
        fs::write(
            celeste_dir.join("sidecar_shot.meta.json"),
            br#"{"is_trophy_souvenir": true, "trophy_name": "Golden Strawberry"}"#,
        )
        .unwrap();

        let items = list_all_media_gallery_blocking(&screenshots_root, &store).unwrap();
        assert_eq!(items.len(), 4);

        let hk = items
            .iter()
            .find(|i| i.game_id == "hollow-knight")
            .expect("indexed hollow knight screenshot");
        assert_eq!(hk.game_title, "Hollow Knight");
        assert_eq!(hk.width, 1920);
        assert_eq!(hk.height, 1080);
        assert!(hk.data_url.starts_with("data:image/png;base64,"));
        assert!(hk.is_trophy_souvenir);
        assert_eq!(hk.trophy_name.as_deref(), Some("Dream No More"));

        let prefixed = items
            .iter()
            .find(|i| i.file_name == "trophy-summit_climber.png")
            .expect("prefixed souvenir screenshot");
        assert_eq!(prefixed.game_title, "celeste-unlisted");
        assert!(prefixed.is_trophy_souvenir);
        assert_eq!(prefixed.trophy_name.as_deref(), Some("Summit Climber"));
        assert_eq!(prefixed.width, 1280);
        assert_eq!(prefixed.height, 720);

        let sidecar = items
            .iter()
            .find(|i| i.file_name == "sidecar_shot.png")
            .expect("sidecar souvenir screenshot");
        assert!(sidecar.is_trophy_souvenir);
        assert_eq!(sidecar.trophy_name.as_deref(), Some("Golden Strawberry"));

        let regular = items
            .iter()
            .find(|i| i.file_name == "regular_view.png")
            .expect("regular screenshot");
        assert!(!regular.is_trophy_souvenir);
        assert_eq!(regular.trophy_name, None);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn open_media_item_folder_rejects_path_escape_and_symlinks() {
        let root = unique_temp_dir("media-path-guard");
        let screenshots_root = root.join("screenshots");
        let game_dir = screenshots_root.join("hades");
        fs::create_dir_all(&game_dir).unwrap();

        let inside_file = game_dir.join("capture.png");
        fs::write(&inside_file, minimal_png_bytes(640, 360)).unwrap();

        let outside_file = root.join("secret.txt");
        fs::write(&outside_file, b"outside").unwrap();

        let valid = validate_media_path_within_root(
            &screenshots_root,
            inside_file.to_str().unwrap(),
        );
        assert!(valid.is_ok());

        let outside_res = validate_media_path_within_root(
            &screenshots_root,
            outside_file.to_str().unwrap(),
        );
        assert!(outside_res.is_err());

        let traversal = game_dir.join("..").join("..").join("secret.txt");
        let traversal_res = validate_media_path_within_root(
            &screenshots_root,
            traversal.to_str().unwrap(),
        );
        assert!(traversal_res.is_err());

        let dir_res = validate_media_path_within_root(
            &screenshots_root,
            game_dir.to_str().unwrap(),
        );
        assert!(dir_res.is_err());

        let empty_res = validate_media_path_within_root(&screenshots_root, "   ");
        assert!(empty_res.is_err());

        #[cfg(unix)]
        {
            let evil_link = game_dir.join("link.png");
            std::os::unix::fs::symlink(&outside_file, &evil_link).unwrap();
            let link_res = validate_media_path_within_root(
                &screenshots_root,
                evil_link.to_str().unwrap(),
            );
            assert!(link_res.is_err());
        }

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn delete_screenshot_blocking_removes_unindexed_gallery_item_and_sidecar() {
        let root = unique_temp_dir("media-delete-unindexed");
        let screenshots_root = root.join("screenshots");
        let game_dir = screenshots_root.join("celeste");
        fs::create_dir_all(&game_dir).unwrap();

        let img_path = game_dir.join("trophy-golden.png");
        let sidecar_path = game_dir.join("trophy-golden.meta.json");
        fs::write(&img_path, minimal_png_bytes(640, 360)).unwrap();
        fs::write(
            &sidecar_path,
            br#"{"is_trophy_souvenir": true, "trophy_name": "Golden"}"#,
        )
        .unwrap();

        let store = Store::open_in_memory().unwrap();
        let items = list_all_media_gallery_blocking(&screenshots_root, &store).unwrap();
        assert_eq!(items.len(), 1);
        let target_id = items[0].id.clone();

        delete_screenshot_blocking(&screenshots_root, "celeste", &target_id).unwrap();
        assert!(!img_path.exists());
        assert!(!sidecar_path.exists());

        assert!(delete_screenshot_blocking(&screenshots_root, "../escape", &target_id).is_err());

        let _ = fs::remove_dir_all(&root);
    }

    #[allow(clippy::too_many_arguments)]
    fn make_test_transfer_payload(
        offer_id: &str,
        sender_node_id: &str,
        sender_name: &str,
        source_id: &str,
        game_id: &str,
        title: &str,
        version: &str,
        cover_url: Option<&str>,
    ) -> Vec<u8> {
        serde_json::to_vec(&TransferOfferWirePayload {
            offer_id: offer_id.to_string(),
            sender_node_id: sender_node_id.to_string(),
            sender_name: sender_name.to_string(),
            source_id: source_id.to_string(),
            game_id: game_id.to_string(),
            title: title.to_string(),
            version: version.to_string(),
            size_bytes: 1_234_567,
            cover_url: cover_url.map(str::to_string),
        })
        .unwrap()
    }

    #[tokio::test]
    async fn transfer_offer_channel_enforces_auth_spoof_size_ids_and_cover_url() {
        let root = unique_temp_dir("transfer-offer-security");
        let social_path = root.join("social.json");
        let mut social = SocialStore::load_or_init(&social_path, "local-self-node", "Host").unwrap();
        social.add_friend("friend-node-alpha", "Alice", None).unwrap();
        let circle = social.create_circle("LAN Squad").unwrap();
        social
            .add_circle_member(&circle.circle_id, "circle-node-beta", "Bob", None)
            .unwrap();

        let social_store = Arc::new(AsyncMutex::new(social));
        let lan_discovery = Arc::new(LanDiscoveryService::new(
            "local-self-node".to_string(),
            "Host".to_string(),
            "macos".to_string(),
            1,
        ));
        let pending = Arc::new(AsyncMutex::new(Vec::<TransferOfferView>::new()));
        let app_handle = Arc::new(StdMutex::new(None));

        let handler = make_transfer_offer_channel_handler(
            Arc::clone(&social_store),
            Arc::clone(&lan_discovery),
            Arc::clone(&pending),
            "local-self-node".to_string(),
            Arc::clone(&app_handle),
        );

        let oversized = vec![b'x'; MAX_TRANSFER_OFFER_PAYLOAD_BYTES + 1];
        assert!((handler)("friend-node-alpha".to_string(), oversized).await.is_err());

        let spoofed = make_test_transfer_payload(
            "offer-100-aaaaaaaa",
            "friend-node-alpha",
            "Alice",
            "local-src",
            "hades",
            "Hades",
            "1.0.0",
            None,
        );
        assert!((handler)("stranger-node-99".to_string(), spoofed).await.is_err());

        let unauthorized = make_test_transfer_payload(
            "offer-101-bbbbbbbb",
            "stranger-node-99",
            "Stranger",
            "local-src",
            "hades",
            "Hades",
            "1.0.0",
            None,
        );
        assert!((handler)("stranger-node-99".to_string(), unauthorized).await.is_err());

        let bad_game_id = make_test_transfer_payload(
            "offer-102-cccccccc",
            "friend-node-alpha",
            "Alice",
            "local-src",
            "../escape",
            "Evil Game",
            "1.0.0",
            None,
        );
        assert!((handler)("friend-node-alpha".to_string(), bad_game_id).await.is_err());

        let bad_source_id = make_test_transfer_payload(
            "offer-103-dddddddd",
            "friend-node-alpha",
            "Alice",
            "bad/source",
            "hades",
            "Hades",
            "1.0.0",
            None,
        );
        assert!((handler)("friend-node-alpha".to_string(), bad_source_id).await.is_err());

        let bad_offer_id = make_test_transfer_payload(
            "../offer-bad",
            "friend-node-alpha",
            "Alice",
            "local-src",
            "hades",
            "Hades",
            "1.0.0",
            None,
        );
        assert!((handler)("friend-node-alpha".to_string(), bad_offer_id).await.is_err());

        let empty_title = make_test_transfer_payload(
            "offer-104-eeeeeeee",
            "friend-node-alpha",
            "Alice",
            "local-src",
            "hades",
            "   \n\t  ",
            "1.0.0",
            None,
        );
        assert!((handler)("friend-node-alpha".to_string(), empty_title).await.is_err());

        let js_cover = make_test_transfer_payload(
            "offer-105-11111111",
            "FRIEND-NODE-ALPHA",
            "   ",
            "local-src",
            "hades",
            "Hades",
            "",
            Some("javascript:alert(1)"),
        );
        assert!((handler)("friend-node-alpha".to_string(), js_cover).await.is_ok());

        let data_cover = make_test_transfer_payload(
            "offer-106-22222222",
            "circle-node-beta",
            "Bob",
            "local-src",
            "celeste",
            "Celeste",
            "1.4.0",
            Some("data:image/png;base64,iVBORw0KGgo="),
        );
        assert!((handler)("circle-node-beta".to_string(), data_cover).await.is_ok());

        let lan_peer_valid = make_test_transfer_payload(
            "offer-107-33333333",
            "lan-neighbor-77",
            "Living Room Deck",
            "local-lan-src",
            "hollow-knight",
            "Hollow Knight",
            "1.5.78",
            Some("https://cdn.example.org/hk-cover.jpg"),
        );
        assert!(
            process_incoming_transfer_offer(
                "lan-neighbor-77",
                &lan_peer_valid,
                true,
                &social_store,
                &pending,
                "local-self-node",
                &app_handle,
                Utc::now(),
            )
            .await
            .is_ok()
        );

        let guard = pending.lock().await;
        assert_eq!(guard.len(), 3);
        let hades_offer = guard.iter().find(|o| o.game_id == "hades").unwrap();
        assert_eq!(hades_offer.sender_name, "Nearby PC");
        assert_eq!(hades_offer.version, "1.0.0");
        assert_eq!(hades_offer.cover_url, None);

        let celeste_offer = guard.iter().find(|o| o.game_id == "celeste").unwrap();
        assert_eq!(celeste_offer.cover_url, None);

        let hk_offer = guard.iter().find(|o| o.game_id == "hollow-knight").unwrap();
        assert_eq!(hk_offer.sender_name, "Living Room Deck");
        assert_eq!(
            hk_offer.cover_url.as_deref(),
            Some("https://cdn.example.org/hk-cover.jpg")
        );
        drop(guard);

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn transfer_offer_channel_deduplicates_caps_queue_and_prunes_expired() {
        let root = unique_temp_dir("transfer-offer-queue");
        let social_path = root.join("social.json");
        let mut social = SocialStore::load_or_init(&social_path, "local-self-node", "Host").unwrap();
        social.add_friend("friend-node-alpha", "Alice", None).unwrap();

        let social_store = Arc::new(AsyncMutex::new(social));
        let lan_discovery = Arc::new(LanDiscoveryService::new(
            "local-self-node".to_string(),
            "Host".to_string(),
            "macos".to_string(),
            0,
        ));
        let pending = Arc::new(AsyncMutex::new(Vec::<TransferOfferView>::new()));
        let app_handle = Arc::new(StdMutex::new(None));

        let handler = make_transfer_offer_channel_handler(
            Arc::clone(&social_store),
            Arc::clone(&lan_discovery),
            Arc::clone(&pending),
            "local-self-node".to_string(),
            Arc::clone(&app_handle),
        );

        let first = make_test_transfer_payload(
            "offer-dup-1",
            "friend-node-alpha",
            "Alice",
            "local-src",
            "dup-game",
            "Dup Game Old",
            "1.0.0",
            Some("http://192.168.1.50:19420/assets/cover.png"),
        );
        assert!((handler)("friend-node-alpha".to_string(), first).await.is_ok());

        let replacement = make_test_transfer_payload(
            "offer-dup-2",
            "FRIEND-NODE-ALPHA",
            "Alice Updated",
            "local-src",
            "dup-game",
            "Dup Game New",
            "1.1.0",
            Some("https://cdn.example.org/new.png"),
        );
        assert!((handler)("friend-node-alpha".to_string(), replacement).await.is_ok());

        {
            let guard = pending.lock().await;
            assert_eq!(guard.len(), 1);
            assert_eq!(guard[0].offer_id, "offer-dup-2");
            assert_eq!(guard[0].title, "Dup Game New");
            assert_eq!(guard[0].version, "1.1.0");
        }

        for idx in 0..25usize {
            let payload = make_test_transfer_payload(
                &format!("offer-cap-{idx}"),
                "friend-node-alpha",
                "Alice",
                "local-src",
                &format!("game-{idx}"),
                &format!("Game {idx}"),
                "1.0.0",
                None,
            );
            assert!((handler)("friend-node-alpha".to_string(), payload).await.is_ok());
        }

        {
            let guard = pending.lock().await;
            assert_eq!(guard.len(), MAX_PENDING_TRANSFER_OFFERS);
            assert_eq!(guard.first().unwrap().game_id, "game-5");
            assert_eq!(guard.last().unwrap().game_id, "game-24");
        }

        let future = Utc::now() + chrono::Duration::seconds(TRANSFER_OFFER_TTL_SECS + 120);
        let fresh_payload = make_test_transfer_payload(
            "offer-fresh-after-ttl",
            "friend-node-alpha",
            "Alice",
            "local-src",
            "fresh-game",
            "Fresh Game",
            "2.0.0",
            None,
        );
        assert!(
            process_incoming_transfer_offer(
                "friend-node-alpha",
                &fresh_payload,
                false,
                &social_store,
                &pending,
                "local-self-node",
                &app_handle,
                future,
            )
            .await
            .is_ok()
        );

        let guard = pending.lock().await;
        assert_eq!(guard.len(), 1);
        assert_eq!(guard[0].offer_id, "offer-fresh-after-ttl");
        drop(guard);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn inspect_save_backup_diff_maps_view_and_rejects_unsafe_ids() {
        let root = unique_temp_dir("save-backup-diff");
        let backup_root = root.join("backups");
        let save_dir = root.join("saves");
        fs::create_dir_all(&backup_root).unwrap();
        fs::create_dir_all(save_dir.join("slots")).unwrap();

        fs::write(save_dir.join("profile.sav"), b"v1-profile").unwrap();
        fs::write(save_dir.join("slots/slot1.sav"), b"v1-slot1").unwrap();
        fs::write(save_dir.join("same.cfg"), b"unchanged-config").unwrap();

        let snap = create_save_snapshot("hades", &save_dir, "dev-deck", "Living Room Deck")
            .unwrap();
        let stored = store_rolling_backup(&backup_root, "hades", &snap, DEFAULT_MAX_BACKUPS)
            .unwrap();

        fs::write(save_dir.join("profile.sav"), b"v2-profile-longer").unwrap();
        fs::remove_file(save_dir.join("slots/slot1.sav")).unwrap();
        fs::write(save_dir.join("extra_local.sav"), b"local-only").unwrap();

        let view = inspect_save_backup_diff_blocking(
            &backup_root,
            "hades",
            &stored.backup_id,
            &save_dir,
        )
        .unwrap();

        assert_eq!(view.game_id, "hades");
        assert_eq!(view.backup_id, stored.backup_id);
        assert_eq!(view.backup_device_name, "Living Room Deck");
        assert!(!view.backup_created_at.is_empty());
        assert_eq!(view.backup_files_count, 3);
        assert_eq!(view.current_files_count, 3);
        assert_eq!(view.modified_count, 1);
        assert_eq!(view.added_count, 1);
        assert_eq!(view.removed_count, 1);
        assert_eq!(view.unchanged_count, 1);
        assert_eq!(view.files.len(), 3);
        assert_eq!(view.files[0].rel_path, "profile.sav");
        assert_eq!(view.files[0].status, "modified");
        assert_eq!(view.files[0].backup_size_bytes, b"v1-profile".len() as u64);
        assert_eq!(
            view.files[0].current_size_bytes,
            b"v2-profile-longer".len() as u64
        );
        assert_eq!(view.files[1].rel_path, "slots/slot1.sav");
        assert_eq!(view.files[1].status, "added");
        assert_eq!(view.files[2].rel_path, "extra_local.sav");
        assert_eq!(view.files[2].status, "removed");

        assert!(
            inspect_save_backup_diff_blocking(
                &backup_root,
                "../escape",
                &stored.backup_id,
                &save_dir,
            )
            .is_err()
        );
        assert!(
            inspect_save_backup_diff_blocking(&backup_root, "hades", "../bad-backup", &save_dir)
                .is_err()
        );
        assert!(
            inspect_save_backup_diff_blocking(&backup_root, "", &stored.backup_id, &save_dir)
                .is_err()
        );
        assert!(
            inspect_save_backup_diff_blocking(&backup_root, "hades", "missing-backup-id", &save_dir)
                .is_err()
        );

        let _ = fs::remove_dir_all(&root);
    }
}
