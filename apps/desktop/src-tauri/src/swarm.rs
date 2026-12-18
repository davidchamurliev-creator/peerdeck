use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use opendepot_p2p::{
    AppChannelHandler, DhtBep44Client, FetchedSourceBundle, IrohNode, decode_catalog_bundle_zstd,
    encode_catalog_bundle_dir_zstd,
};
use opendepot_social::SocialStore;
use opendepot_spec::{SourceDocument, validate_safe_relative_path};
use opendepot_store::{Store, SwarmPeerRecord};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex as AsyncMutex;
use tracing::{debug, warn};

use crate::state::validate_safe_id_segment;

pub const CHANNEL_SWARM: &str = "peerdeck/swarm/v1";

const MAX_SWARM_RPC_PEERS: usize = 50;
const MAX_SWARM_REQUEST_BYTES: usize = 4 * 1024;
const MAX_SWARM_PEERS_RESPONSE_BYTES: usize = 64 * 1024;
const MAX_ANNOUNCE_TARGETS: usize = 16;
const MAX_REPLICATED_BUNDLE_BYTES: usize = 64 * 1024 * 1024;
const MAX_CATALOG_RESPONSE_BYTES: usize = MAX_REPLICATED_BUNDLE_BYTES * 2 + 4096;
const DHT_REPUBLISH_MIN_INTERVAL_SECS: i64 = 60;
const SWARM_RPC_TIMEOUT: Duration = Duration::from_secs(5);
const SWARM_CATALOG_FETCH_TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SwarmRpcRequest {
    Announce {
        source_id: String,
        #[serde(default)]
        origin_node_id: Option<String>,
        game_id: String,
        version: String,
        has_catalog: bool,
        has_game: bool,
    },
    QueryPeers {
        source_id: String,
        #[serde(default)]
        origin_node_id: Option<String>,
        #[serde(default)]
        game_id: Option<String>,
        #[serde(default)]
        version: Option<String>,
    },
    FetchReplicatedCatalog {
        #[serde(default)]
        source_id: Option<String>,
        #[serde(default)]
        origin_node_id: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SwarmRpcResponse {
    Peers { peers: Vec<String> },
    CatalogBundle { zstd_hex: String },
    NotFound,
}

fn validate_swarm_segment_or_wildcard(value: &str) -> Result<(), String> {
    if value == "*" {
        return Ok(());
    }
    validate_safe_id_segment(value)
}

fn dedup_capped_peers(peers: Vec<String>, exclude: &str, cap: usize) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in peers {
        let Ok(clean) = IrohNode::parse_node_id(&raw) else {
            continue;
        };
        if clean == exclude || !seen.insert(clean.clone()) {
            continue;
        }
        out.push(clean);
        if out.len() >= cap {
            break;
        }
    }
    out
}

pub fn make_swarm_channel_handler(
    store: Arc<Store>,
    iroh_node: IrohNode,
    local_source_dir: PathBuf,
    local_keys_dir: PathBuf,
    dht_client: Option<DhtBep44Client>,
    self_node_id: String,
) -> AppChannelHandler {
    let last_dht_publish_unix = Arc::new(AtomicI64::new(0));
    Arc::new(move |remote_peer_id: String, payload: Vec<u8>| {
        let store = Arc::clone(&store);
        let iroh_node = iroh_node.clone();
        let local_source_dir = local_source_dir.clone();
        let local_keys_dir = local_keys_dir.clone();
        let dht_client = dht_client.clone();
        let self_node_id = self_node_id.clone();
        let last_dht_publish_unix = Arc::clone(&last_dht_publish_unix);

        Box::pin(async move {
            if payload.len() > MAX_SWARM_REQUEST_BYTES {
                return Err("swarm rpc request exceeds size limit".to_string());
            }
            let authenticated_peer = IrohNode::parse_node_id(&remote_peer_id)
                .map_err(|e| format!("invalid remote peer id: {e}"))?;
            let request: SwarmRpcRequest = serde_json::from_slice(&payload)
                .map_err(|e| format!("invalid swarm rpc request: {e}"))?;

            let response = match request {
                SwarmRpcRequest::Announce {
                    source_id,
                    origin_node_id: _,
                    game_id,
                    version,
                    has_catalog,
                    has_game,
                } => {
                    validate_safe_id_segment(&source_id)?;
                    validate_swarm_segment_or_wildcard(&game_id)?;
                    validate_swarm_segment_or_wildcard(&version)?;

                    let is_local = local_source_matches(
                        &local_source_dir,
                        Some(&source_id),
                        None,
                        &self_node_id,
                    );
                    let is_known_source = is_local
                        || iroh_node
                            .get_replicated_source_dir(Some(&source_id), None)
                            .await
                            .is_some()
                        || store.get_source(&source_id).ok().flatten().is_some();
                    if !is_known_source {
                        return Err("unknown source for swarm announce".to_string());
                    }

                    if !has_game && !has_catalog {
                        let _ = store.remove_swarm_peer(
                            &source_id,
                            &game_id,
                            &version,
                            &authenticated_peer,
                        );
                    } else {
                        let rec = SwarmPeerRecord {
                            source_id: source_id.clone(),
                            game_id: game_id.clone(),
                            version: version.clone(),
                            peer_node_id: authenticated_peer.clone(),
                            has_catalog,
                            has_game,
                            last_seen_at: Utc::now(),
                        };
                        let _ = store.upsert_swarm_peer(&rec);
                    }

                    if is_local
                        && has_game
                        && let Some(dht) = dht_client
                    {
                        let now_unix = Utc::now().timestamp();
                        let prev = last_dht_publish_unix.load(Ordering::SeqCst);
                        if now_unix.saturating_sub(prev) >= DHT_REPUBLISH_MIN_INTERVAL_SECS
                            && last_dht_publish_unix
                                .compare_exchange(prev, now_unix, Ordering::SeqCst, Ordering::SeqCst)
                                .is_ok()
                        {
                            let peers_for_dht: Vec<String> = store
                                .list_swarm_peers_for_source(&source_id)
                                .unwrap_or_default()
                                .into_iter()
                                .map(|p| p.peer_node_id)
                                .collect();
                            let src_dir = local_source_dir.clone();
                            let keys_dir = local_keys_dir.clone();
                            let self_id_for_dht = self_node_id.clone();
                            drop(tokio::task::spawn_blocking(move || {
                                let temp_host = crate::local_host::LocalHost::from_dirs(
                                    src_dir,
                                    keys_dir,
                                    Some(self_id_for_dht),
                                );
                                let _ = temp_host.publish_dht_swarm_pointer(&dht, peers_for_dht);
                            }));
                        }
                    }

                    let mut peers = Vec::new();
                    if game_id != "*" && version != "*" {
                        if let Ok(records) =
                            store.list_swarm_peers_for_game(&source_id, &game_id, &version)
                        {
                            peers.extend(records.into_iter().map(|r| r.peer_node_id));
                        }
                        if iroh_node.has_shared_game(&game_id, &version).await {
                            peers.push(self_node_id.clone());
                        }
                    } else if let Ok(records) = store.list_swarm_peers_for_source(&source_id) {
                        peers.extend(records.into_iter().map(|r| r.peer_node_id));
                    }

                    SwarmRpcResponse::Peers {
                        peers: dedup_capped_peers(peers, &authenticated_peer, 32),
                    }
                }
                SwarmRpcRequest::QueryPeers {
                    source_id,
                    origin_node_id: _,
                    game_id,
                    version,
                } => {
                    validate_safe_id_segment(&source_id)?;
                    let mut peers = Vec::new();
                    if let (Some(gid), Some(ver)) = (game_id.as_deref(), version.as_deref()) {
                        validate_safe_id_segment(gid)?;
                        validate_safe_id_segment(ver)?;
                        if iroh_node.has_shared_game(gid, ver).await {
                            peers.push(self_node_id.clone());
                        }
                        if let Ok(records) = store.list_swarm_peers_for_game(&source_id, gid, ver) {
                            peers.extend(records.into_iter().map(|r| r.peer_node_id));
                        }
                    } else {
                        if iroh_node
                            .get_replicated_source_dir(Some(&source_id), None)
                            .await
                            .is_some()
                        {
                            peers.push(self_node_id.clone());
                        }
                        if let Ok(records) = store.list_swarm_peers_for_source(&source_id) {
                            peers.extend(records.into_iter().map(|r| r.peer_node_id));
                        }
                    }

                    SwarmRpcResponse::Peers {
                        peers: dedup_capped_peers(peers, &authenticated_peer, MAX_SWARM_RPC_PEERS),
                    }
                }
                SwarmRpcRequest::FetchReplicatedCatalog {
                    source_id,
                    origin_node_id,
                } => {
                    if let Some(ref sid) = source_id {
                        validate_safe_id_segment(sid)?;
                    }
                    let clean_origin = origin_node_id
                        .as_deref()
                        .and_then(|o| IrohNode::parse_node_id(o).ok());

                    let local_matches = local_source_matches(
                        &local_source_dir,
                        source_id.as_deref(),
                        clean_origin.as_deref(),
                        &self_node_id,
                    );

                    let maybe_dir = if local_matches {
                        Some(local_source_dir.clone())
                    } else {
                        iroh_node
                            .get_replicated_source_dir(
                                source_id.as_deref(),
                                clean_origin.as_deref(),
                            )
                            .await
                    };

                    match maybe_dir {
                        Some(bundle_dir) => {
                            let encoded = tokio::task::spawn_blocking(move || {
                                encode_catalog_bundle_dir_zstd(&bundle_dir)
                            })
                            .await
                            .map_err(|e| format!("catalog bundle encode task failed: {e}"))?
                            .map_err(|e| format!("catalog bundle encode failed: {e}"))?;

                            if encoded.len() > MAX_REPLICATED_BUNDLE_BYTES {
                                return Err("catalog bundle exceeds maximum size".to_string());
                            }
                            SwarmRpcResponse::CatalogBundle {
                                zstd_hex: hex::encode(encoded),
                            }
                        }
                        None => SwarmRpcResponse::NotFound,
                    }
                }
            };

            serde_json::to_vec(&response)
                .map_err(|e| format!("failed to serialize swarm rpc response: {e}"))
        })
    })
}

fn local_source_matches(
    local_source_dir: &Path,
    source_id: Option<&str>,
    origin_node_id: Option<&str>,
    self_node_id: &str,
) -> bool {
    let source_path = local_source_dir.join("source.json");
    if !source_path.is_file() {
        return false;
    }
    if let Some(origin) = origin_node_id
        && origin == self_node_id
    {
        return true;
    }
    if let Some(sid) = source_id
        && let Ok(bytes) = fs::read(&source_path)
        && let Ok(doc) = serde_json::from_slice::<SourceDocument>(&bytes)
    {
        return doc.payload.source_id == sid;
    }
    false
}

pub fn replicated_sources_root(cache_dir: &Path) -> PathBuf {
    cache_dir.join("replicated")
}

pub fn persist_replicated_bundle(
    cache_dir: &Path,
    bundle: &FetchedSourceBundle,
) -> Result<PathBuf, String> {
    let source_id = &bundle.source.payload.source_id;
    validate_safe_id_segment(source_id)?;

    let target_dir = replicated_sources_root(cache_dir).join(source_id);
    let staging_dir = replicated_sources_root(cache_dir).join(format!(
        ".staging-{source_id}-{}",
        Utc::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    if staging_dir.exists() {
        let _ = fs::remove_dir_all(&staging_dir);
    }
    fs::create_dir_all(&staging_dir).map_err(|e| format!("failed to create staging dir: {e}"))?;

    let write_res = (|| -> Result<(), String> {
        let source_bytes = serde_json::to_vec_pretty(&bundle.source)
            .map_err(|e| format!("serialize source failed: {e}"))?;
        fs::write(staging_dir.join("source.json"), source_bytes)
            .map_err(|e| format!("write source.json failed: {e}"))?;

        let catalog_bytes = serde_json::to_vec_pretty(&bundle.catalog)
            .map_err(|e| format!("serialize catalog failed: {e}"))?;
        fs::write(staging_dir.join("catalog.json"), catalog_bytes)
            .map_err(|e| format!("write catalog.json failed: {e}"))?;

        if let Some(ref revocations) = bundle.revocations {
            let rev_bytes = serde_json::to_vec_pretty(revocations)
                .map_err(|e| format!("serialize revocations failed: {e}"))?;
            fs::write(staging_dir.join("revocations.json"), rev_bytes)
                .map_err(|e| format!("write revocations.json failed: {e}"))?;
        }

        for (rel_path, manifest) in &bundle.manifests {
            validate_safe_relative_path(rel_path)
                .map_err(|e| format!("unsafe manifest path {rel_path}: {e}"))?;
            let dest = staging_dir.join(rel_path);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("create manifest dir failed: {e}"))?;
            }
            let manifest_bytes = serde_json::to_vec_pretty(manifest)
                .map_err(|e| format!("serialize manifest failed: {e}"))?;
            fs::write(dest, manifest_bytes)
                .map_err(|e| format!("write manifest failed: {e}"))?;
        }

        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(err);
    }

    let backup_dir = replicated_sources_root(cache_dir).join(format!(
        ".backup-{source_id}-{}",
        Utc::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    let had_target = target_dir.exists();
    if had_target && let Err(err) = fs::rename(&target_dir, &backup_dir) {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(format!("failed to rotate replicated bundle dir: {err}"));
    }

    if let Err(err) = fs::rename(&staging_dir, &target_dir) {
        if had_target {
            let _ = fs::rename(&backup_dir, &target_dir);
        }
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(format!("failed to commit replicated bundle dir: {err}"));
    }

    if had_target {
        let _ = fs::remove_dir_all(&backup_dir);
    }

    Ok(target_dir)
}

pub fn restore_replicated_bundles_from_disk(
    cache_dir: &Path,
) -> Vec<(String, Option<String>, PathBuf)> {
    let root = replicated_sources_root(cache_dir);
    let Ok(entries) = fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with('.') {
            continue;
        }
        let source_file = path.join("source.json");
        let Ok(bytes) = fs::read(&source_file) else {
            continue;
        };
        let Ok(doc) = serde_json::from_slice::<SourceDocument>(&bytes) else {
            continue;
        };
        if validate_safe_id_segment(&doc.payload.source_id).is_err() {
            continue;
        }
        let origin = doc.payload.transports.iroh_node_id.clone();
        out.push((doc.payload.source_id, origin, path));
    }
    out
}

pub async fn collect_social_peer_ids(social_store: &Arc<AsyncMutex<SocialStore>>) -> Vec<String> {
    let guard = social_store.lock().await;
    let mut peers = Vec::new();
    for friend in guard.list_friends() {
        peers.push(friend.node_id.clone());
    }
    for circle in guard.list_circles() {
        for member in &circle.members {
            peers.push(member.node_id.clone());
        }
    }
    peers
}

pub async fn query_swarm_peers_from_peer(
    iroh_node: &IrohNode,
    peer_id: &str,
    request: SwarmRpcRequest,
) -> Vec<String> {
    let Ok(payload) = serde_json::to_vec(&request) else {
        return Vec::new();
    };
    let res = tokio::time::timeout(
        SWARM_RPC_TIMEOUT,
        iroh_node.send_channel_rpc(peer_id, CHANNEL_SWARM, payload),
    )
    .await;
    match res {
        Ok(Ok(reply_bytes)) if reply_bytes.len() <= MAX_SWARM_PEERS_RESPONSE_BYTES => {
            match serde_json::from_slice::<SwarmRpcResponse>(&reply_bytes) {
                Ok(SwarmRpcResponse::Peers { peers }) => {
                    dedup_capped_peers(peers, &iroh_node.node_id(), MAX_SWARM_RPC_PEERS)
                }
                _ => Vec::new(),
            }
        }
        _ => Vec::new(),
    }
}

pub async fn fetch_replicated_catalog_from_peer(
    iroh_node: &IrohNode,
    peer_id: &str,
    source_id: Option<String>,
    origin_node_id: Option<String>,
) -> Result<FetchedSourceBundle, String> {
    let request = SwarmRpcRequest::FetchReplicatedCatalog {
        source_id,
        origin_node_id,
    };
    let payload = serde_json::to_vec(&request).map_err(|e| e.to_string())?;
    let reply_bytes = tokio::time::timeout(
        SWARM_CATALOG_FETCH_TIMEOUT,
        iroh_node.send_channel_rpc(peer_id, CHANNEL_SWARM, payload),
    )
    .await
    .map_err(|_| format!("timed out querying peer {peer_id}"))?
    .map_err(|e| format!("peer {peer_id} swarm rpc failed: {e}"))?;

    if reply_bytes.len() > MAX_CATALOG_RESPONSE_BYTES {
        return Err("replicated catalog response exceeds size limit".to_string());
    }
    let response: SwarmRpcResponse = serde_json::from_slice(&reply_bytes)
        .map_err(|e| format!("invalid swarm catalog response: {e}"))?;

    match response {
        SwarmRpcResponse::CatalogBundle { zstd_hex } => {
            if zstd_hex.len() > MAX_REPLICATED_BUNDLE_BYTES * 2 {
                return Err("replicated catalog payload exceeds size limit".to_string());
            }
            let zstd_bytes =
                hex::decode(&zstd_hex).map_err(|e| format!("invalid hex catalog bundle: {e}"))?;
            tokio::task::spawn_blocking(move || {
                decode_catalog_bundle_zstd(&zstd_bytes, "iroh-swarm")
            })
            .await
            .map_err(|e| format!("catalog decode task failed: {e}"))?
            .map_err(|e| format!("catalog decode failed: {e}"))
        }
        SwarmRpcResponse::NotFound => Err(format!("peer {peer_id} does not have this catalog")),
        SwarmRpcResponse::Peers { .. } => {
            Err("unexpected peers response for catalog request".to_string())
        }
    }
}

pub async fn announce_to_peers(
    iroh_node: IrohNode,
    store: Arc<Store>,
    target_peers: Vec<String>,
    request: SwarmRpcRequest,
) {
    let self_id = iroh_node.node_id();
    let targets = dedup_capped_peers(target_peers, &self_id, MAX_ANNOUNCE_TARGETS);
    if targets.is_empty() {
        return;
    }

    let (source_id, game_id, version, has_game) = match &request {
        SwarmRpcRequest::Announce {
            source_id,
            game_id,
            version,
            has_game,
            ..
        } => (
            source_id.clone(),
            game_id.clone(),
            version.clone(),
            *has_game,
        ),
        _ => return,
    };

    let Ok(payload) = serde_json::to_vec(&request) else {
        return;
    };

    let mut handles = Vec::with_capacity(targets.len());
    for peer_id in targets {
        let node = iroh_node.clone();
        let store_clone = Arc::clone(&store);
        let bytes = payload.clone();
        let sid = source_id.clone();
        let gid = game_id.clone();
        let ver = version.clone();
        let self_id_clone = self_id.clone();
        handles.push(tauri::async_runtime::spawn(async move {
            let res = tokio::time::timeout(
                SWARM_RPC_TIMEOUT,
                node.send_channel_rpc(&peer_id, CHANNEL_SWARM, bytes),
            )
            .await;
            match res {
                Ok(Ok(reply_bytes)) if reply_bytes.len() <= MAX_SWARM_PEERS_RESPONSE_BYTES => {
                    if (has_game || gid == "*")
                        && let Ok(SwarmRpcResponse::Peers { peers }) =
                            serde_json::from_slice::<SwarmRpcResponse>(&reply_bytes)
                    {
                        for pex_peer in dedup_capped_peers(peers, &self_id_clone, 32) {
                            let rec = SwarmPeerRecord {
                                source_id: sid.clone(),
                                game_id: gid.clone(),
                                version: ver.clone(),
                                peer_node_id: pex_peer,
                                has_catalog: true,
                                has_game: has_game && gid != "*" && ver != "*",
                                last_seen_at: Utc::now(),
                            };
                            let _ = store_clone.upsert_swarm_peer(&rec);
                        }
                    }
                }
                Ok(Ok(_)) => {
                    debug!(peer = %peer_id, "swarm announce response exceeded size limit");
                }
                Ok(Err(err)) => {
                    debug!(peer = %peer_id, error = %err, "swarm announce skipped");
                }
                Err(_) => {
                    debug!(peer = %peer_id, "swarm announce timed out");
                }
            }
        }));
    }

    for handle in handles {
        if let Err(err) = handle.await {
            warn!(error = %err, "swarm announce task failed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration as ChronoDuration;
    use opendepot_spec::{
        CatalogDocument, CatalogEntry, CatalogPayload, CriticalFile, CuratorKey, DistributionInfo,
        GameMetadata, LaunchConfig, ManifestDocument, ManifestPayload, QuorumPolicy, RootKey,
        SCHEMA_VERSION, SourcePayload, TransportsConfig, TrustSummary,
    };
    use std::collections::BTreeMap;

    fn sample_bundle(source_id: &str, origin_node_id: &str) -> FetchedSourceBundle {
        let now = Utc::now();
        let source = SourceDocument {
            payload: SourcePayload {
                schema_version: SCHEMA_VERSION,
                source_id: source_id.to_string(),
                name: "Swarm Test Source".to_string(),
                description: "Replicated source".to_string(),
                seq: 1,
                expires_at: now + ChronoDuration::days(30),
                root_keys: vec![RootKey {
                    key_id: "root-1".to_string(),
                    algorithm: "ed25519".to_string(),
                    public_key: "11".repeat(32),
                }],
                curator_keys: vec![CuratorKey {
                    key_id: "cur-1".to_string(),
                    label: "Curator".to_string(),
                    algorithm: "ed25519".to_string(),
                    public_key: "22".repeat(32),
                }],
                quorum: QuorumPolicy {
                    manifest_required: 1,
                    revocation_required: 1,
                    catalog_required: 1,
                },
                transports: TransportsConfig {
                    https_mirrors: Vec::new(),
                    dht_bep44: None,
                    iroh_node_id: Some(origin_node_id.to_string()),
                },
            },
            signatures: Vec::new(),
        };
        let manifest_path = "manifests/test-game/1.0.0.json".to_string();
        let manifest = ManifestDocument {
            payload: ManifestPayload {
                schema_version: SCHEMA_VERSION,
                source_id: source_id.to_string(),
                game_id: "test-game".to_string(),
                title: "Test Game".to_string(),
                version: "1.0.0".to_string(),
                platform: "windows-x64".to_string(),
                release_date: now,
                metadata: GameMetadata {
                    summary: "Summary".to_string(),
                    genres: vec!["Action".to_string()],
                    license: "MIT".to_string(),
                    cover_url: None,
                    hero_url: None,
                    logo_url: None,
                    external_ids: opendepot_spec::ExternalIds::default(),
                },
                distribution: DistributionInfo {
                    protocol: "iroh".to_string(),
                    infohash_v1: None,
                    infohash_v2: None,
                    torrent_url: None,
                    magnet_uri: None,
                    iroh_node_id: Some(origin_node_id.to_string()),
                    web_seeds: Vec::new(),
                    total_size_bytes: 1234,
                    critical_files: vec![CriticalFile {
                        path: "game.exe".to_string(),
                        sha256: "00".repeat(32),
                    }],
                    files_manifest: Vec::new(),
                },
                launch: LaunchConfig {
                    executable: "game.exe".to_string(),
                    args: Vec::new(),
                    working_dir: ".".to_string(),
                    env: BTreeMap::new(),
                    prerequisites: Vec::new(),
                    linux_compat: None,
                    save_paths: Vec::new(),
                },
                mods: Vec::new(),
            },
            attestations: Vec::new(),
        };
        let catalog = CatalogDocument {
            payload: CatalogPayload {
                schema_version: SCHEMA_VERSION,
                source_id: source_id.to_string(),
                seq: 1,
                expires_at: now + ChronoDuration::days(30),
                entries: vec![CatalogEntry {
                    game_id: "test-game".to_string(),
                    title: "Test Game".to_string(),
                    version: "1.0.0".to_string(),
                    platform: "windows-x64".to_string(),
                    summary: "Summary".to_string(),
                    genres: vec!["Action".to_string()],
                    license: "MIT".to_string(),
                    cover_url: None,
                    hero_url: None,
                    total_size_bytes: 1234,
                    manifest_path: manifest_path.clone(),
                    manifest_sha256: "aa".repeat(32),
                    trust_summary: TrustSummary {
                        quorum_met: true,
                        valid_attestations: 1,
                        required_attestations: 1,
                        revoked: false,
                        curators: vec!["Curator".to_string()],
                    },
                }],
            },
            signatures: Vec::new(),
        };
        FetchedSourceBundle {
            source,
            revocations: None,
            catalog,
            manifests: vec![(manifest_path, manifest)],
            transport_used: "iroh".to_string(),
        }
    }

    #[test]
    fn persist_and_restore_replicated_bundle_roundtrip_and_blocks_traversal() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "peerdeck-swarm-test-{}",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        fs::create_dir_all(&tmp_dir).expect("create temp dir");
        let origin = "ab".repeat(32);
        let bundle = sample_bundle("src-swarm-1", &origin);
        let dir = persist_replicated_bundle(&tmp_dir, &bundle).expect("persist");
        assert!(dir.join("source.json").is_file());
        assert!(dir.join("catalog.json").is_file());
        assert!(dir.join("manifests/test-game/1.0.0.json").is_file());

        let restored = restore_replicated_bundles_from_disk(&tmp_dir);
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].0, "src-swarm-1");
        assert_eq!(restored[0].1.as_deref(), Some(origin.as_str()));

        let mut bad = bundle.clone();
        bad.source.payload.source_id = "../escape".to_string();
        assert!(persist_replicated_bundle(&tmp_dir, &bad).is_err());

        let mut bad_manifest = bundle;
        bad_manifest.manifests[0].0 = "../outside.json".to_string();
        assert!(persist_replicated_bundle(&tmp_dir, &bad_manifest).is_err());
        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn dedup_capped_peers_filters_invalid_and_self() {
        let self_id = "aa".repeat(32);
        let p1 = "bb".repeat(32);
        let p2 = "cc".repeat(32);
        let result = dedup_capped_peers(
            vec![
                self_id.clone(),
                p1.clone(),
                "not-a-valid-node-id".to_string(),
                p1.clone(),
                p2.clone(),
            ],
            &self_id,
            10,
        );
        assert_eq!(result, vec![p1, p2]);
    }
}
