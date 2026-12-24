use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio::net::UdpSocket;
use tokio::sync::RwLock;
use tracing::{debug, warn};

pub const LAN_DISCOVERY_PORT: u16 = 19421;
pub const LAN_DISCOVERY_MAGIC: &str = "peerdeck-lan-v1";
pub const LAN_BEACON_MAX_BYTES: usize = 1024;
pub const LAN_BEACON_INTERVAL_SECS: u64 = 5;
pub const LAN_PEER_TTL_SECS: i64 = 25;

const MAX_LAN_PEERS: usize = 256;
const MAX_NODE_ID_CHARS: usize = 128;
const MAX_DISPLAY_NAME_CHARS: usize = 64;
const MAX_DEVICE_OS_CHARS: usize = 32;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LanPeerAnnouncement {
    pub magic: String,
    pub node_id: String,
    pub display_name: String,
    pub device_os: String,
    pub shared_games_count: u32,
}

impl LanPeerAnnouncement {
    pub fn new(
        node_id: String,
        display_name: String,
        device_os: String,
        shared_games_count: u32,
    ) -> Self {
        Self {
            magic: LAN_DISCOVERY_MAGIC.to_string(),
            node_id: sanitize_field(&node_id, MAX_NODE_ID_CHARS),
            display_name: sanitize_field(&display_name, MAX_DISPLAY_NAME_CHARS),
            device_os: sanitize_field(&device_os, MAX_DEVICE_OS_CHARS),
            shared_games_count,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LanPeerRecord {
    pub node_id: String,
    pub display_name: String,
    pub device_os: String,
    pub lan_addr: String,
    pub shared_games_count: u32,
    pub last_seen_at: DateTime<Utc>,
}

fn sanitize_field(raw: &str, max_chars: usize) -> String {
    raw.trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(max_chars)
        .collect()
}

pub fn encode_lan_beacon(announcement: &LanPeerAnnouncement) -> Option<Vec<u8>> {
    if announcement.magic != LAN_DISCOVERY_MAGIC {
        return None;
    }
    if announcement.node_id.trim().is_empty() {
        return None;
    }
    let bytes = serde_json::to_vec(announcement).ok()?;
    if bytes.len() > LAN_BEACON_MAX_BYTES {
        return None;
    }
    Some(bytes)
}

pub fn parse_lan_beacon(bytes: &[u8]) -> Option<LanPeerAnnouncement> {
    if bytes.is_empty() || bytes.len() > LAN_BEACON_MAX_BYTES {
        return None;
    }
    let parsed: LanPeerAnnouncement = serde_json::from_slice(bytes).ok()?;
    if parsed.magic != LAN_DISCOVERY_MAGIC {
        return None;
    }
    let node_id = sanitize_field(&parsed.node_id, MAX_NODE_ID_CHARS);
    if node_id.is_empty() {
        return None;
    }
    let display_name = {
        let clean = sanitize_field(&parsed.display_name, MAX_DISPLAY_NAME_CHARS);
        if clean.is_empty() {
            let prefix: String = node_id.chars().take(8).collect();
            format!("Peer {prefix}")
        } else {
            clean
        }
    };
    let device_os = {
        let clean = sanitize_field(&parsed.device_os, MAX_DEVICE_OS_CHARS);
        if clean.is_empty() {
            "unknown".to_string()
        } else {
            clean
        }
    };
    Some(LanPeerAnnouncement {
        magic: parsed.magic,
        node_id,
        display_name,
        device_os,
        shared_games_count: parsed.shared_games_count,
    })
}

pub fn record_lan_beacon_at(
    peers: &mut HashMap<String, LanPeerRecord>,
    self_node_id: &str,
    announcement: LanPeerAnnouncement,
    sender_ip: IpAddr,
    now: DateTime<Utc>,
) -> bool {
    if announcement.magic != LAN_DISCOVERY_MAGIC {
        return false;
    }
    let clean_node_id = sanitize_field(&announcement.node_id, MAX_NODE_ID_CHARS);
    if clean_node_id.is_empty() {
        return false;
    }
    let clean_self = self_node_id.trim();
    if !clean_self.is_empty() && clean_node_id.eq_ignore_ascii_case(clean_self) {
        return false;
    }

    let key = clean_node_id.to_ascii_lowercase();
    if peers.len() >= MAX_LAN_PEERS && !peers.contains_key(&key) {
        prune_stale_lan_peers_at(peers, now, LAN_PEER_TTL_SECS);
        if peers.len() >= MAX_LAN_PEERS {
            if let Some(oldest_key) = peers
                .iter()
                .min_by_key(|(_, rec)| rec.last_seen_at)
                .map(|(k, _)| k.clone())
            {
                peers.remove(&oldest_key);
            } else {
                return false;
            }
        }
    }

    let record = LanPeerRecord {
        node_id: clean_node_id,
        display_name: sanitize_field(&announcement.display_name, MAX_DISPLAY_NAME_CHARS),
        device_os: sanitize_field(&announcement.device_os, MAX_DEVICE_OS_CHARS),
        lan_addr: sender_ip.to_string(),
        shared_games_count: announcement.shared_games_count,
        last_seen_at: now,
    };
    peers.insert(key, record);
    true
}

pub fn prune_stale_lan_peers_at(
    peers: &mut HashMap<String, LanPeerRecord>,
    now: DateTime<Utc>,
    ttl_secs: i64,
) {
    peers.retain(|_, rec| {
        let age_secs = now.signed_duration_since(rec.last_seen_at).num_seconds();
        age_secs <= ttl_secs && age_secs >= -60
    });
}

pub struct LanDiscoveryService {
    peers: Arc<RwLock<HashMap<String, LanPeerRecord>>>,
    local_info: Arc<RwLock<LanPeerAnnouncement>>,
    active: Arc<AtomicBool>,
}

impl LanDiscoveryService {
    pub fn new(
        node_id: String,
        display_name: String,
        device_os: String,
        shared_games_count: u32,
    ) -> Self {
        let announcement =
            LanPeerAnnouncement::new(node_id, display_name, device_os, shared_games_count);
        Self {
            peers: Arc::new(RwLock::new(HashMap::new())),
            local_info: Arc::new(RwLock::new(announcement)),
            active: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Relaxed)
    }

    pub async fn update_local_info(
        &self,
        node_id: String,
        display_name: String,
        shared_games_count: u32,
    ) {
        let mut guard = self.local_info.write().await;
        let clean_node = sanitize_field(&node_id, MAX_NODE_ID_CHARS);
        if !clean_node.is_empty() {
            guard.node_id = clean_node;
        }
        let clean_name = sanitize_field(&display_name, MAX_DISPLAY_NAME_CHARS);
        if !clean_name.is_empty() {
            guard.display_name = clean_name;
        }
        guard.shared_games_count = shared_games_count;
    }

    pub async fn list_peers(&self) -> Vec<LanPeerRecord> {
        let now = Utc::now();
        let mut guard = self.peers.write().await;
        prune_stale_lan_peers_at(&mut guard, now, LAN_PEER_TTL_SECS);
        let mut list: Vec<LanPeerRecord> = guard.values().cloned().collect();
        list.sort_by(|a, b| {
            a.display_name
                .to_ascii_lowercase()
                .cmp(&b.display_name.to_ascii_lowercase())
                .then_with(|| a.node_id.cmp(&b.node_id))
        });
        list
    }

    pub async fn get_peer(&self, node_id: &str) -> Option<LanPeerRecord> {
        let key = node_id.trim().to_ascii_lowercase();
        if key.is_empty() {
            return None;
        }
        let now = Utc::now();
        let mut guard = self.peers.write().await;
        prune_stale_lan_peers_at(&mut guard, now, LAN_PEER_TTL_SECS);
        guard.get(&key).cloned()
    }

    pub async fn run_loop(self: Arc<Self>) {
        let bind_primary = SocketAddr::from((Ipv4Addr::UNSPECIFIED, LAN_DISCOVERY_PORT));
        let socket = match UdpSocket::bind(bind_primary).await {
            Ok(sock) => sock,
            Err(primary_err) => {
                debug!(
                    port = LAN_DISCOVERY_PORT,
                    error = %primary_err,
                    "primary LAN discovery UDP port unavailable, falling back to ephemeral port"
                );
                let bind_ephemeral = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0));
                match UdpSocket::bind(bind_ephemeral).await {
                    Ok(sock) => sock,
                    Err(fallback_err) => {
                        warn!(
                            error = %fallback_err,
                            "LAN discovery disabled because UDP socket bind failed"
                        );
                        return;
                    }
                }
            }
        };

        if let Err(err) = socket.set_broadcast(true) {
            warn!(error = %err, "failed to enable UDP broadcast on LAN discovery socket");
        }
        self.active.store(true, Ordering::Relaxed);

        let broadcast_target = SocketAddr::from((Ipv4Addr::BROADCAST, LAN_DISCOVERY_PORT));
        let mut interval = tokio::time::interval(Duration::from_secs(LAN_BEACON_INTERVAL_SECS));
        let mut recv_buf = [0u8; LAN_BEACON_MAX_BYTES + 256];

        loop {
            tokio::select! {
                _ = interval.tick() => {
                    let snapshot = self.local_info.read().await.clone();
                    if let Some(payload) = encode_lan_beacon(&snapshot)
                        && let Err(err) = socket.send_to(&payload, broadcast_target).await
                    {
                        debug!(error = %err, "LAN discovery broadcast send skipped");
                    }
                    let now = Utc::now();
                    let mut peers_guard = self.peers.write().await;
                    prune_stale_lan_peers_at(&mut peers_guard, now, LAN_PEER_TTL_SECS);
                }
                recv_res = socket.recv_from(&mut recv_buf) => {
                    let Ok((len, sender_addr)) = recv_res else {
                        continue;
                    };
                    if len == 0 || len > LAN_BEACON_MAX_BYTES {
                        continue;
                    }
                    let Some(announcement) = parse_lan_beacon(&recv_buf[..len]) else {
                        continue;
                    };
                    let self_node_id = self.local_info.read().await.node_id.clone();
                    let now = Utc::now();
                    let mut peers_guard = self.peers.write().await;
                    record_lan_beacon_at(
                        &mut peers_guard,
                        &self_node_id,
                        announcement,
                        sender_addr.ip(),
                        now,
                    );
                    prune_stale_lan_peers_at(&mut peers_guard, now, LAN_PEER_TTL_SECS);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration as ChronoDuration;

    #[test]
    fn encodes_and_parses_compact_lan_beacon() {
        let beacon = LanPeerAnnouncement::new(
            "node-alpha-1234".to_string(),
            "Living Room PC".to_string(),
            "windows".to_string(),
            7,
        );
        let bytes = encode_lan_beacon(&beacon).expect("beacon encodes within limit");
        assert!(bytes.len() <= LAN_BEACON_MAX_BYTES);

        let parsed = parse_lan_beacon(&bytes).expect("beacon parses cleanly");
        assert_eq!(parsed.magic, LAN_DISCOVERY_MAGIC);
        assert_eq!(parsed.node_id, "node-alpha-1234");
        assert_eq!(parsed.display_name, "Living Room PC");
        assert_eq!(parsed.device_os, "windows");
        assert_eq!(parsed.shared_games_count, 7);
    }

    #[test]
    fn rejects_invalid_magic_malformed_json_and_oversized_beacons() {
        let bad_magic = br#"{"magic":"wrong-v1","node_id":"abc","display_name":"Bob","device_os":"linux","shared_games_count":2}"#;
        assert!(parse_lan_beacon(bad_magic).is_none());

        let empty_node = br#"{"magic":"peerdeck-lan-v1","node_id":"   ","display_name":"Bob","device_os":"linux","shared_games_count":2}"#;
        assert!(parse_lan_beacon(empty_node).is_none());

        assert!(parse_lan_beacon(b"").is_none());
        assert!(parse_lan_beacon(b"{not-json").is_none());

        let oversized_raw = vec![b' '; LAN_BEACON_MAX_BYTES + 1];
        assert!(parse_lan_beacon(&oversized_raw).is_none());

        let huge_announcement = LanPeerAnnouncement {
            magic: LAN_DISCOVERY_MAGIC.to_string(),
            node_id: "a".repeat(600),
            display_name: "b".repeat(600),
            device_os: "linux".to_string(),
            shared_games_count: 1,
        };
        assert!(encode_lan_beacon(&huge_announcement).is_none());
    }

    #[test]
    fn filters_self_beacons_and_records_remote_peer() {
        let mut peers = HashMap::new();
        let now = Utc::now();
        let ip = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 42));

        let self_beacon = LanPeerAnnouncement::new(
            "SELF-NODE-99".to_string(),
            "My Deck".to_string(),
            "linux".to_string(),
            3,
        );
        assert!(!record_lan_beacon_at(
            &mut peers,
            "self-node-99",
            self_beacon,
            ip,
            now
        ));
        assert!(peers.is_empty());

        let remote_beacon = LanPeerAnnouncement::new(
            "remote-node-01".to_string(),
            "Couch SteamDeck".to_string(),
            "linux".to_string(),
            12,
        );
        assert!(record_lan_beacon_at(
            &mut peers,
            "self-node-99",
            remote_beacon,
            ip,
            now
        ));
        assert_eq!(peers.len(), 1);
        let stored = peers.get("remote-node-01").expect("peer recorded");
        assert_eq!(stored.display_name, "Couch SteamDeck");
        assert_eq!(stored.lan_addr, "192.168.1.42");
        assert_eq!(stored.shared_games_count, 12);
    }

    #[test]
    fn prunes_peers_older_than_ttl() {
        let mut peers = HashMap::new();
        let base_time = Utc::now();
        let ip1 = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 10));
        let ip2 = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 11));

        let stale = LanPeerAnnouncement::new(
            "peer-stale".to_string(),
            "Old PC".to_string(),
            "windows".to_string(),
            1,
        );
        let fresh = LanPeerAnnouncement::new(
            "peer-fresh".to_string(),
            "New Mac".to_string(),
            "macos".to_string(),
            4,
        );

        record_lan_beacon_at(
            &mut peers,
            "self-id",
            stale,
            ip1,
            base_time - ChronoDuration::seconds(LAN_PEER_TTL_SECS + 1),
        );
        record_lan_beacon_at(
            &mut peers,
            "self-id",
            fresh,
            ip2,
            base_time - ChronoDuration::seconds(5),
        );

        assert_eq!(peers.len(), 2);
        prune_stale_lan_peers_at(&mut peers, base_time, LAN_PEER_TTL_SECS);
        assert_eq!(peers.len(), 1);
        assert!(peers.contains_key("peer-fresh"));
        assert!(!peers.contains_key("peer-stale"));
    }
}
