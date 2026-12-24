use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use chrono::Utc;
use opendepot_p2p::{AppChannelHandler, IrohNode};
use opendepot_saves::{
    DEFAULT_MAX_BACKUPS, SaveSnapshotBundle, SaveSnapshotMeta, SaveSyncDecision,
    auto_detect_save_folder as detect_engine_save_folder, compare_snapshots, create_save_snapshot,
    delete_screenshot as saves_delete_screenshot, detect_known_save_dir,
    import_screenshot as saves_import_screenshot, list_backups,
    list_screenshots as saves_list_screenshots, load_game_trophies, restore_save_snapshot,
    save_cached_trophy_definitions, store_rolling_backup, sync_local_emulator_trophies,
};
use opendepot_social::{
    CIRCLE_ROLE_OWNER, ChatGameShareCard, ChatMessagePayload, DEFAULT_MAX_PRESENCE_AGE_SECS,
    MAX_CHAT_MESSAGES_PER_PEER, MAX_CIRCLE_MEMBERS, PresenceActivity, SignedChatMessage,
    SignedPresenceHeartbeat, SocialStore, encode_circle_invite, sign_chat_message,
    verify_chat_message, verifying_key_from_hex,
};
use opendepot_store::{InstalledModRecord, Store, SwarmPeerRecord};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use tokio::sync::Mutex as AsyncMutex;
use tracing::warn;

use crate::models::{
    ChatGameCardView, ChatMessageView, CircleMemberView, FriendTrophySummaryView, FriendView,
    GameModView, GameTrophiesView, LanConnectResult, LanPeerView, PeerdeckCircleView,
    SaveBackupView, SaveConflictView, SaveSyncResult, ScreenshotView, SocialStateView,
    TrophyShowcaseView, UnreadChatCountsView,
};
use crate::state::{
    AppState, PendingSaveConflict, current_os_name, emit_if_window_exists, expand_tilde_path,
    file_to_data_url_and_dimensions, map_connection_type, validate_safe_id_segment,
};
use crate::trophies_sync::{
    TrophyRpcResponse, auto_detect_save_dir_blocking, build_trophy_showcase_blocking,
    emit_trophy_unlocked_events, fetch_friend_trophy_summary_rpc, has_local_trophy_schema,
    hydrate_steam_trophy_schema, resolve_local_steam_app_id, resolve_steam_app_id,
    sync_trophies_with_social_peers, trophy_state_to_view,
};

pub const CHANNEL_PRESENCE: &str = "peerdeck-presence";
pub const CHANNEL_SAVES: &str = "peerdeck-saves";
pub const CHANNEL_CHAT: &str = "peerdeck/chat/v1";

const CIRCLE_INVITE_TTL_SECS: i64 = 7 * 24 * 3600;
const MAX_CHAT_PAYLOAD_BYTES: usize = 64 * 1024;
const CHAT_SEND_TIMEOUT: Duration = Duration::from_secs(4);

static CHAT_MSG_SEQ: AtomicU64 = AtomicU64::new(1);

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

fn resolve_save_dir_by_game_id(store: &Store, game_id: &str) -> Option<PathBuf> {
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

#[tauri::command]
pub async fn sync_game_saves(
    app: AppHandle,
    state: State<'_, AppState>,
    source_id: String,
    game_id: String,
    remote_node_id: Option<String>,
) -> Result<SaveSyncResult, String> {
    let save_dir = resolve_save_dir_for_game(&state.store, &source_id, &game_id);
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
        let gid = game_id.clone();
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
            game_id: game_id.clone(),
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

        let last_hash = get_last_synced_hash(&state.store, &game_id);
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
                    let gid = game_id.clone();
                    let b = local.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        store_rolling_backup(&b_root, &gid, &b, DEFAULT_MAX_BACKUPS)
                    })
                    .await;
                    let _ = set_last_synced_hash(&state.store, &game_id, &local.meta.blake3);
                }
                let backups = build_backup_views(&backup_root, &game_id)?;
                SaveSyncResult {
                    game_id: game_id.clone(),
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
                let gid = game_id.clone();
                let b = local.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    store_rolling_backup(&b_root, &gid, &b, DEFAULT_MAX_BACKUPS)
                })
                .await;
                set_last_synced_hash(&state.store, &game_id, &local.meta.blake3)?;
                let backups = build_backup_views(&backup_root, &game_id)?;
                SaveSyncResult {
                    game_id: game_id.clone(),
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
                set_last_synced_hash(&state.store, &game_id, &remote.meta.blake3)?;
                let backups = build_backup_views(&backup_root, &game_id)?;
                SaveSyncResult {
                    game_id: game_id.clone(),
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
                let game_title = resolve_game_title_for_saves(&state.store, &source_id, &game_id);
                let conflict_view =
                    build_save_conflict_view(&game_id, &game_title, &local, &remote);
                {
                    let mut guard = state.pending_save_conflicts.write().await;
                    guard.insert(
                        game_id.clone(),
                        PendingSaveConflict {
                            game_title,
                            save_dir: target_dir,
                            remote_node_id: Some(remote_code),
                            local_bundle: local_b,
                            remote_bundle: remote_b,
                        },
                    );
                }
                emit_if_window_exists(&app, "save-conflict-detected", conflict_view.clone());
                let backups = build_backup_views(&backup_root, &game_id)?;
                SaveSyncResult {
                    game_id: game_id.clone(),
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
        let backups = build_backup_views(&state.saves_backup_dir, &game_id)?;
        return Ok(SaveSyncResult {
            game_id,
            status: "no_changes".to_string(),
            message: "No save files found yet for this game.".to_string(),
            conflict: None,
            backups,
        });
    };

    let backup_root = state.saves_backup_dir.clone();
    let gid = game_id.clone();
    let local_clone = local.clone();
    tokio::task::spawn_blocking(move || {
        store_rolling_backup(&backup_root, &gid, &local_clone, DEFAULT_MAX_BACKUPS)
    })
    .await
    .map_err(|e| format!("backup task failed: {e}"))?
    .map_err(|e| format!("failed to store save backup: {e}"))?;

    set_last_synced_hash(&state.store, &game_id, &local.meta.blake3)?;
    let backups = build_backup_views(&state.saves_backup_dir, &game_id)?;

    Ok(SaveSyncResult {
        game_id,
        status: "synced".to_string(),
        message: format!(
            "Created local save backup ({} files).",
            local.meta.file_count
        ),
        conflict: None,
        backups,
    })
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

#[tauri::command]
pub async fn delete_screenshot(
    state: State<'_, AppState>,
    game_id: String,
    screenshot_id: String,
) -> Result<(), String> {
    let root = state.screenshots_dir.clone();
    tokio::task::spawn_blocking(move || saves_delete_screenshot(&root, &game_id, &screenshot_id))
        .await
        .map_err(|e| format!("delete screenshot task failed: {e}"))?
        .map_err(|e| format!("failed to delete screenshot: {e}"))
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
            let record = InstalledModRecord {
                source_id: source_id.clone(),
                game_id: game_id.clone(),
                mod_id: m.mod_id,
                name: m.name,
                version: m.version,
                target_subdir: m.target_subdir,
                enabled,
                install_path,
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
}
