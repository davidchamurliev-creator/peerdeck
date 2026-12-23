use std::collections::HashMap;
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use chrono::Utc;
use reqwest::Url;
use serde::{Deserialize, Serialize};
use tokio::net::UdpSocket;
use tokio::task::JoinSet;

const MAX_TRACKERS: usize = 6;
const MIN_TRACKERS_BEFORE_FALLBACK: usize = 2;

pub const FALLBACK_OPEN_TRACKERS: &[&str] = &[
    "udp://tracker.opentrackr.org:1337/announce",
    "udp://open.stealth.si:80/announce",
    "udp://tracker.torrent.eu.org:451/announce",
    "udp://explodie.org:6969/announce",
];
const TOTAL_SCRAPE_TIMEOUT: Duration = Duration::from_millis(2500);
const HTTP_SCRAPE_TIMEOUT: Duration = Duration::from_millis(2200);
const UDP_STEP_TIMEOUT: Duration = Duration::from_millis(1200);
const DNS_LOOKUP_TIMEOUT: Duration = Duration::from_millis(1000);
const MAX_HTTP_RESPONSE_BYTES: usize = 256 * 1024;
const CACHE_TTL: Duration = Duration::from_secs(600);
const CACHE_MAX_ENTRIES: usize = 500;
const MAX_BENCODE_DEPTH: usize = 16;

const BEP15_PROTOCOL_ID: u64 = 0x417_2710_1980;
const BEP15_ACTION_CONNECT: u32 = 0;
const BEP15_ACTION_SCRAPE: u32 = 2;

static TX_COUNTER: AtomicU64 = AtomicU64::new(1);
static HEALTH_CACHE: OnceLock<Mutex<HashMap<String, CachedHealth>>> = OnceLock::new();

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MagnetHealth {
    pub infohash: String,
    pub seeders: u32,
    pub leechers: u32,
    pub completed: u32,
    pub trackers_queried: usize,
    pub trackers_responded: usize,
    pub checked_at_unix: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TrackerScrapeCounts {
    pub seeders: u32,
    pub completed: u32,
    pub leechers: u32,
}

#[derive(Debug, Clone)]
struct CachedHealth {
    health: MagnetHealth,
    cached_at: Instant,
}

fn cache_store() -> &'static Mutex<HashMap<String, CachedHealth>> {
    HEALTH_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cache_get(infohash: &str) -> Option<MagnetHealth> {
    let mut guard = cache_store().lock().ok()?;
    if let Some(entry) = guard.get(infohash) {
        if entry.cached_at.elapsed() < CACHE_TTL {
            return Some(entry.health.clone());
        }
        guard.remove(infohash);
    }
    None
}

fn cache_insert(infohash: String, health: MagnetHealth) {
    let Ok(mut guard) = cache_store().lock() else {
        return;
    };
    let now = Instant::now();
    if guard.len() >= CACHE_MAX_ENTRIES && !guard.contains_key(&infohash) {
        guard.retain(|_, entry| now.duration_since(entry.cached_at) < CACHE_TTL);
        while guard.len() >= CACHE_MAX_ENTRIES {
            let oldest_key = guard
                .iter()
                .min_by_key(|(_, entry)| entry.cached_at)
                .map(|(k, _)| k.clone());
            match oldest_key {
                Some(k) => {
                    guard.remove(&k);
                }
                None => break,
            }
        }
    }
    guard.insert(
        infohash,
        CachedHealth {
            health,
            cached_at: now,
        },
    );
}

fn next_transaction_id() -> u32 {
    let seq = TX_COUNTER.fetch_add(1, Ordering::Relaxed);
    let now_nanos = Utc::now().timestamp_nanos_opt().unwrap_or(0) as u64;
    let hash = RandomState::new().hash_one((seq, now_nanos));
    (hash as u32) ^ ((hash >> 32) as u32)
}

fn decode_hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (
                decode_hex_nibble(bytes[i + 1]),
                decode_hex_nibble(bytes[i + 2]),
            )
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn percent_encode_infohash(infohash: &[u8; 20]) -> String {
    let mut out = String::with_capacity(60);
    for &byte in infohash {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push('%');
            let hi = (byte >> 4) & 0x0f;
            let lo = byte & 0x0f;
            out.push(
                char::from_digit(hi as u32, 16)
                    .unwrap_or('0')
                    .to_ascii_uppercase(),
            );
            out.push(
                char::from_digit(lo as u32, 16)
                    .unwrap_or('0')
                    .to_ascii_uppercase(),
            );
        }
    }
    out
}

fn decode_base32_infohash(input: &str) -> Option<[u8; 20]> {
    if input.len() != 32 {
        return None;
    }
    let mut out = [0u8; 20];
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    let mut out_idx = 0usize;
    for byte in input.bytes() {
        let val: u32 = match byte {
            b'A'..=b'Z' => (byte - b'A') as u32,
            b'a'..=b'z' => (byte - b'a') as u32,
            b'2'..=b'7' => (byte - b'2' + 26) as u32,
            _ => return None,
        };
        buffer = (buffer << 5) | val;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out[out_idx] = ((buffer >> bits) & 0xff) as u8;
            out_idx += 1;
            buffer &= (1u32 << bits) - 1;
        }
    }
    if out_idx == 20 && bits == 0 {
        Some(out)
    } else {
        None
    }
}

fn is_supported_tracker_scheme(url: &str) -> bool {
    url.get(..6)
        .is_some_and(|p| p.eq_ignore_ascii_case("udp://"))
        || url
            .get(..7)
            .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
        || url
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
}

pub fn parse_magnet_infohash_and_trackers(magnet_uri: &str) -> Option<([u8; 20], String, Vec<String>)> {
    let trimmed = magnet_uri.trim();
    let prefix = trimmed.get(..8)?;
    if !prefix.eq_ignore_ascii_case("magnet:?") {
        return None;
    }
    let query = &trimmed[8..];

    let mut infohash: Option<([u8; 20], String)> = None;
    let mut trackers: Vec<String> = Vec::new();

    for pair in query.split('&') {
        let Some((key, raw_value)) = pair.split_once('=') else {
            continue;
        };
        if key.eq_ignore_ascii_case("xt") && infohash.is_none() {
            let decoded = percent_decode_utf8(raw_value);
            if decoded.len() > 9
                && decoded
                    .get(..9)
                    .is_some_and(|p| p.eq_ignore_ascii_case("urn:btih:"))
            {
                let hash_part = decoded[9..].trim();
                let parsed_bytes = if hash_part.len() == 40 {
                    hex::decode(hash_part)
                        .ok()
                        .and_then(|v| <[u8; 20]>::try_from(v).ok())
                } else if hash_part.len() == 32 {
                    decode_base32_infohash(hash_part)
                } else {
                    None
                };
                if let Some(bytes) = parsed_bytes {
                    infohash = Some((bytes, hex::encode(bytes)));
                }
            }
        } else if key.eq_ignore_ascii_case("tr") && trackers.len() < MAX_TRACKERS {
            let decoded = percent_decode_utf8(raw_value).trim().to_string();
            if !decoded.is_empty()
                && is_supported_tracker_scheme(&decoded)
                && !trackers.iter().any(|existing| existing == &decoded)
            {
                trackers.push(decoded);
            }
        }
    }

    infohash.map(|(bytes, canonical_hex)| (bytes, canonical_hex, trackers))
}

fn percent_encode_tracker_url(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push('%');
            let hi = (byte >> 4) & 0x0f;
            let lo = byte & 0x0f;
            out.push(
                char::from_digit(hi as u32, 16)
                    .unwrap_or('0')
                    .to_ascii_uppercase(),
            );
            out.push(
                char::from_digit(lo as u32, 16)
                    .unwrap_or('0')
                    .to_ascii_uppercase(),
            );
        }
    }
    out
}

pub(crate) fn merge_fallback_trackers(mut trackers: Vec<String>) -> Vec<String> {
    if trackers.len() < MIN_TRACKERS_BEFORE_FALLBACK {
        for &fallback in FALLBACK_OPEN_TRACKERS {
            if trackers.len() >= MAX_TRACKERS {
                break;
            }
            if !trackers
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(fallback))
            {
                trackers.push(fallback.to_string());
            }
        }
    }
    trackers
}

pub fn enrich_magnet_with_fallback_trackers(magnet_uri: &str) -> String {
    let Some((_, _, trackers)) = parse_magnet_infohash_and_trackers(magnet_uri) else {
        return magnet_uri.to_string();
    };
    if !trackers.is_empty() {
        return magnet_uri.to_string();
    }
    let mut enriched = magnet_uri.trim().to_string();
    for &tracker in FALLBACK_OPEN_TRACKERS {
        enriched.push_str("&tr=");
        enriched.push_str(&percent_encode_tracker_url(tracker));
    }
    enriched
}

fn is_safe_ipv4(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        || octets[0] == 0
        || (octets[0] == 100 && (octets[1] & 0b1100_0000) == 64)
        || (octets[0] == 198 && (octets[1] == 18 || octets[1] == 19))
        || octets[0] >= 240)
}

fn is_safe_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_safe_ipv4(v4);
    }
    let segments = ip.segments();
    if segments[0..6] == [0, 0, 0, 0, 0, 0] {
        return false;
    }
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_multicast()
        || (segments[0] & 0xfe00) == 0xfc00
        || (segments[0] & 0xffc0) == 0xfe80
        || (segments[0] == 0x2001 && segments[1] == 0x0db8))
}

pub(crate) fn is_safe_tracker_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_safe_ipv4(v4),
        IpAddr::V6(v6) => is_safe_ipv6(v6),
    }
}

pub(crate) fn is_safe_tracker_host(host: &str) -> bool {
    let normalized = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if normalized.is_empty()
        || normalized == "localhost"
        || normalized.ends_with(".localhost")
        || normalized.ends_with(".local")
        || normalized.ends_with(".internal")
    {
        return false;
    }
    if let Ok(ip) = normalized.parse::<IpAddr>() {
        return is_safe_tracker_ip(ip);
    }
    true
}

async fn resolve_safe_addrs(host: &str, port: u16) -> Option<Vec<SocketAddr>> {
    if port == 0 || !is_safe_tracker_host(host) {
        return None;
    }
    let lookup_host = host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_string();
    let resolved = tokio::time::timeout(
        DNS_LOOKUP_TIMEOUT,
        tokio::net::lookup_host((lookup_host.as_str(), port)),
    )
    .await
    .ok()?
    .ok()?;
    let addrs: Vec<SocketAddr> = resolved.collect();
    if addrs.is_empty() || addrs.iter().any(|addr| !is_safe_tracker_ip(addr.ip())) {
        return None;
    }
    Some(addrs)
}

pub(crate) fn encode_udp_connect_request(transaction_id: u32) -> [u8; 16] {
    let mut packet = [0u8; 16];
    packet[0..8].copy_from_slice(&BEP15_PROTOCOL_ID.to_be_bytes());
    packet[8..12].copy_from_slice(&BEP15_ACTION_CONNECT.to_be_bytes());
    packet[12..16].copy_from_slice(&transaction_id.to_be_bytes());
    packet
}

pub(crate) fn decode_udp_connect_response(buf: &[u8], expected_tx_id: u32) -> Option<u64> {
    if buf.len() < 16 {
        return None;
    }
    let action = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]);
    let tx_id = u32::from_be_bytes([buf[4], buf[5], buf[6], buf[7]]);
    if action != BEP15_ACTION_CONNECT || tx_id != expected_tx_id {
        return None;
    }
    Some(u64::from_be_bytes([
        buf[8], buf[9], buf[10], buf[11], buf[12], buf[13], buf[14], buf[15],
    ]))
}

pub(crate) fn encode_udp_scrape_request(
    connection_id: u64,
    transaction_id: u32,
    infohash: &[u8; 20],
) -> [u8; 36] {
    let mut packet = [0u8; 36];
    packet[0..8].copy_from_slice(&connection_id.to_be_bytes());
    packet[8..12].copy_from_slice(&BEP15_ACTION_SCRAPE.to_be_bytes());
    packet[12..16].copy_from_slice(&transaction_id.to_be_bytes());
    packet[16..36].copy_from_slice(infohash);
    packet
}

pub(crate) fn decode_udp_scrape_response(
    buf: &[u8],
    expected_tx_id: u32,
) -> Option<TrackerScrapeCounts> {
    if buf.len() < 20 {
        return None;
    }
    let action = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]);
    let tx_id = u32::from_be_bytes([buf[4], buf[5], buf[6], buf[7]]);
    if action != BEP15_ACTION_SCRAPE || tx_id != expected_tx_id {
        return None;
    }
    let seeders = u32::from_be_bytes([buf[8], buf[9], buf[10], buf[11]]);
    let completed = u32::from_be_bytes([buf[12], buf[13], buf[14], buf[15]]);
    let leechers = u32::from_be_bytes([buf[16], buf[17], buf[18], buf[19]]);
    Some(TrackerScrapeCounts {
        seeders,
        completed,
        leechers,
    })
}

async fn scrape_udp_tracker(tracker_url: &str, infohash: &[u8; 20]) -> Option<TrackerScrapeCounts> {
    let parsed = Url::parse(tracker_url).ok()?;
    if !parsed.scheme().eq_ignore_ascii_case("udp") {
        return None;
    }
    let host = parsed.host_str()?;
    let port = parsed.port()?;
    let addrs = resolve_safe_addrs(host, port).await?;
    let target = *addrs.first()?;

    let bind_addr: SocketAddr = match target {
        SocketAddr::V4(_) => SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)),
        SocketAddr::V6(_) => SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0)),
    };
    let socket = UdpSocket::bind(bind_addr).await.ok()?;
    socket.connect(target).await.ok()?;

    let connect_tx = next_transaction_id();
    let connect_req = encode_udp_connect_request(connect_tx);
    tokio::time::timeout(UDP_STEP_TIMEOUT, socket.send(&connect_req))
        .await
        .ok()?
        .ok()?;

    let mut connect_buf = [0u8; 64];
    let n = tokio::time::timeout(UDP_STEP_TIMEOUT, socket.recv(&mut connect_buf))
        .await
        .ok()?
        .ok()?;
    let connection_id = decode_udp_connect_response(&connect_buf[..n], connect_tx)?;

    let scrape_tx = next_transaction_id();
    let scrape_req = encode_udp_scrape_request(connection_id, scrape_tx, infohash);
    tokio::time::timeout(UDP_STEP_TIMEOUT, socket.send(&scrape_req))
        .await
        .ok()?
        .ok()?;

    let mut scrape_buf = [0u8; 256];
    let n = tokio::time::timeout(UDP_STEP_TIMEOUT, socket.recv(&mut scrape_buf))
        .await
        .ok()?
        .ok()?;
    decode_udp_scrape_response(&scrape_buf[..n], scrape_tx)
}

pub(crate) fn build_http_scrape_url(tracker_url: &str, infohash: &[u8; 20]) -> Option<String> {
    let mut parsed = Url::parse(tracker_url).ok()?;
    if !parsed.scheme().eq_ignore_ascii_case("http")
        && !parsed.scheme().eq_ignore_ascii_case("https")
    {
        return None;
    }
    let host = parsed.host_str()?;
    if !is_safe_tracker_host(host) {
        return None;
    }
    let path = parsed.path().to_string();
    let last_slash = path.rfind('/')?;
    let last_segment = &path[last_slash + 1..];
    if !last_segment.starts_with("announce") {
        return None;
    }
    let new_path = format!(
        "{}/scrape{}",
        &path[..last_slash],
        &last_segment["announce".len()..]
    );
    parsed.set_path(&new_path);

    let encoded_hash = percent_encode_infohash(infohash);
    let new_query = match parsed.query() {
        Some(existing) if !existing.is_empty() => {
            format!("{existing}&info_hash={encoded_hash}")
        }
        _ => format!("info_hash={encoded_hash}"),
    };
    parsed.set_query(Some(&new_query));
    Some(parsed.to_string())
}

enum BencodeValue<'a> {
    Bytes,
    Int(i64),
    List,
    Dict(Vec<(&'a [u8], BencodeValue<'a>)>),
}

fn parse_bencode_bytes<'a>(input: &'a [u8], pos: &mut usize) -> Option<&'a [u8]> {
    let start = *pos;
    let colon_rel = input.get(start..)?.iter().position(|&b| b == b':')?;
    if colon_rel == 0 {
        return None;
    }
    let len_str = std::str::from_utf8(&input[start..start + colon_rel]).ok()?;
    if len_str.len() > 1 && len_str.starts_with('0') {
        return None;
    }
    let len = len_str.parse::<usize>().ok()?;
    let data_start = start + colon_rel + 1;
    let data_end = data_start.checked_add(len)?;
    let slice = input.get(data_start..data_end)?;
    *pos = data_end;
    Some(slice)
}

fn parse_bencode_value<'a>(
    input: &'a [u8],
    pos: &mut usize,
    depth: usize,
) -> Option<BencodeValue<'a>> {
    if depth > MAX_BENCODE_DEPTH {
        return None;
    }
    let tag = *input.get(*pos)?;
    match tag {
        b'i' => {
            *pos += 1;
            let start = *pos;
            let end_rel = input.get(start..)?.iter().position(|&b| b == b'e')?;
            if end_rel == 0 {
                return None;
            }
            let num_str = std::str::from_utf8(&input[start..start + end_rel]).ok()?;
            if num_str == "-0"
                || (num_str.len() > 1 && num_str.starts_with('0'))
                || (num_str.len() > 2 && num_str.starts_with("-0"))
            {
                return None;
            }
            let val = num_str.parse::<i64>().ok()?;
            *pos = start + end_rel + 1;
            Some(BencodeValue::Int(val))
        }
        b'l' => {
            *pos += 1;
            while *input.get(*pos)? != b'e' {
                parse_bencode_value(input, pos, depth + 1)?;
            }
            *pos += 1;
            Some(BencodeValue::List)
        }
        b'd' => {
            *pos += 1;
            let mut entries = Vec::new();
            while *input.get(*pos)? != b'e' {
                let key = parse_bencode_bytes(input, pos)?;
                let value = parse_bencode_value(input, pos, depth + 1)?;
                entries.push((key, value));
            }
            *pos += 1;
            Some(BencodeValue::Dict(entries))
        }
        b'0'..=b'9' => {
            parse_bencode_bytes(input, pos)?;
            Some(BencodeValue::Bytes)
        }
        _ => None,
    }
}

fn bencode_dict_get<'a>(
    entries: &'a [(&'a [u8], BencodeValue<'a>)],
    key: &[u8],
) -> Option<&'a BencodeValue<'a>> {
    entries.iter().find(|(k, _)| *k == key).map(|(_, v)| v)
}

fn bencode_int_u32(val: Option<&BencodeValue<'_>>) -> Option<u32> {
    match val {
        Some(BencodeValue::Int(n)) if *n >= 0 => Some((*n).min(u32::MAX as i64) as u32),
        _ => None,
    }
}

pub(crate) fn decode_http_scrape_response(
    body: &[u8],
    infohash: &[u8; 20],
) -> Option<TrackerScrapeCounts> {
    let mut pos = 0;
    let BencodeValue::Dict(root) = parse_bencode_value(body, &mut pos, 0)? else {
        return None;
    };
    let BencodeValue::Dict(files) = bencode_dict_get(&root, b"files")? else {
        return None;
    };
    let BencodeValue::Dict(entry) = bencode_dict_get(files, infohash.as_slice())? else {
        return None;
    };

    let complete = bencode_int_u32(bencode_dict_get(entry, b"complete"));
    let downloaded = bencode_int_u32(bencode_dict_get(entry, b"downloaded"));
    let incomplete = bencode_int_u32(bencode_dict_get(entry, b"incomplete"));

    if complete.is_none() && incomplete.is_none() {
        return None;
    }

    Some(TrackerScrapeCounts {
        seeders: complete.unwrap_or(0),
        completed: downloaded.unwrap_or(0),
        leechers: incomplete.unwrap_or(0),
    })
}

async fn scrape_http_tracker(tracker_url: &str, infohash: &[u8; 20]) -> Option<TrackerScrapeCounts> {
    let scrape_url = build_http_scrape_url(tracker_url, infohash)?;
    let parsed = Url::parse(&scrape_url).ok()?;
    let host = parsed.host_str()?.to_string();
    let port = parsed.port_or_known_default()?;
    let safe_addrs = resolve_safe_addrs(&host, port).await?;

    let client = reqwest::Client::builder()
        .timeout(HTTP_SCRAPE_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .resolve_to_addrs(&host, &safe_addrs)
        .build()
        .ok()?;

    let mut response = client.get(&scrape_url).send().await.ok()?;
    if let Some(remote) = response.remote_addr()
        && !is_safe_tracker_ip(remote.ip())
    {
        return None;
    }
    if !response.status().is_success() {
        return None;
    }
    if response
        .content_length()
        .is_some_and(|len| len as usize > MAX_HTTP_RESPONSE_BYTES)
    {
        return None;
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if body.len().saturating_add(chunk.len()) > MAX_HTTP_RESPONSE_BYTES {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    decode_http_scrape_response(&body, infohash)
}

async fn scrape_single_tracker(tracker_url: String, infohash: [u8; 20]) -> Option<TrackerScrapeCounts> {
    if tracker_url
        .get(..6)
        .is_some_and(|p| p.eq_ignore_ascii_case("udp://"))
    {
        scrape_udp_tracker(&tracker_url, &infohash).await
    } else if tracker_url
        .get(..7)
        .is_some_and(|p| p.eq_ignore_ascii_case("http://"))
        || tracker_url
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
    {
        scrape_http_tracker(&tracker_url, &infohash).await
    } else {
        None
    }
}

pub(crate) fn aggregate_scrape_results(
    infohash: String,
    trackers_queried: usize,
    responses: &[TrackerScrapeCounts],
    checked_at_unix: i64,
) -> MagnetHealth {
    let mut seeders = 0u32;
    let mut leechers = 0u32;
    let mut completed = 0u32;
    for counts in responses {
        seeders = seeders.max(counts.seeders);
        leechers = leechers.max(counts.leechers);
        completed = completed.max(counts.completed);
    }
    MagnetHealth {
        infohash,
        seeders,
        leechers,
        completed,
        trackers_queried,
        trackers_responded: responses.len(),
        checked_at_unix,
    }
}

pub async fn scrape_magnet_health(magnet_uri: &str) -> Option<MagnetHealth> {
    let (infohash_bytes, infohash_hex, parsed_trackers) =
        parse_magnet_infohash_and_trackers(magnet_uri)?;
    let trackers = merge_fallback_trackers(parsed_trackers);

    if let Some(cached) = cache_get(&infohash_hex) {
        return Some(cached);
    }

    let trackers_queried = trackers.len();
    let mut responses = Vec::new();

    if !trackers.is_empty() {
        let mut set = JoinSet::new();
        for tracker in trackers {
            set.spawn(scrape_single_tracker(tracker, infohash_bytes));
        }

        let deadline = tokio::time::Instant::now() + TOTAL_SCRAPE_TIMEOUT;
        while let Ok(Some(joined)) = tokio::time::timeout_at(deadline, set.join_next()).await {
            if let Ok(Some(counts)) = joined {
                responses.push(counts);
            }
        }
    }

    let health = aggregate_scrape_results(
        infohash_hex.clone(),
        trackers_queried,
        &responses,
        Utc::now().timestamp(),
    );
    cache_insert(infohash_hex, health.clone());
    Some(health)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_magnet_with_deduped_and_capped_trackers() {
        let magnet = "magnet:?xt=urn:btih:0123456789ABCDEF0123456789ABCDEF01234567\
            &dn=Sample+Game\
            &tr=udp%3A%2F%2Ftracker.opentrackr.org%3A1337%2Fannounce\
            &tr=udp%3A%2F%2Ftracker.opentrackr.org%3A1337%2Fannounce\
            &tr=https%3A%2F%2Ftracker.example.com%2Fannounce\
            &tr=http%3A%2F%2Ft3.example.org%3A80%2Fannounce\
            &tr=udp%3A%2F%2Ft4.example.org%3A6969%2Fannounce\
            &tr=udp%3A%2F%2Ft5.example.org%3A6969%2Fannounce\
            &tr=udp%3A%2F%2Ft6.example.org%3A6969%2Fannounce\
            &tr=udp%3A%2F%2Ft7.example.org%3A6969%2Fannounce\
            &tr=wss%3A%2F%2Fignored.example.org%2Fannounce";

        let (bytes, hex_str, trackers) =
            parse_magnet_infohash_and_trackers(magnet).expect("valid magnet");
        assert_eq!(hex_str, "0123456789abcdef0123456789abcdef01234567");
        assert_eq!(hex::encode(bytes), hex_str);
        assert_eq!(trackers.len(), 6);
        assert_eq!(trackers[0], "udp://tracker.opentrackr.org:1337/announce");
        assert_eq!(trackers[1], "https://tracker.example.com/announce");
        assert_eq!(trackers[5], "udp://t6.example.org:6969/announce");
    }

    #[test]
    fn parses_base32_magnet_infohash() {
        let magnet = "magnet:?xt=urn%3Abtih%3A32W353YAAAAAAAAAAAAAAAAAAAAAAAAA\
            &tr=udp%3A%2F%2Ftracker.example.net%3A6969%2Fannounce";
        let (bytes, hex_str, trackers) =
            parse_magnet_infohash_and_trackers(magnet).expect("valid base32 magnet");
        assert_eq!(bytes[0..5], [0xde, 0xad, 0xbe, 0xef, 0x00]);
        assert!(bytes[5..].iter().all(|&b| b == 0));
        assert_eq!(hex_str, "deadbeef00000000000000000000000000000000");
        assert_eq!(trackers, vec!["udp://tracker.example.net:6969/announce"]);
    }

    #[test]
    fn rejects_invalid_magnets() {
        assert!(parse_magnet_infohash_and_trackers("https://example.com").is_none());
        assert!(parse_magnet_infohash_and_trackers("magnet:?dn=NoHash").is_none());
        assert!(parse_magnet_infohash_and_trackers("magnet:?xt=urn:btih:short").is_none());
        assert!(
            parse_magnet_infohash_and_trackers(
                "magnet:?xt=urn:btih:01890189018901890189018901890189"
            )
            .is_none()
        );
        assert!(
            parse_magnet_infohash_and_trackers(
                "magnet:?xt=urn:btih:zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz"
            )
            .is_none()
        );
    }

    #[test]
    fn encodes_and_decodes_bep15_connect_and_scrape_packets() {
        let connect_tx = 0x1234_5678;
        let connect_req = encode_udp_connect_request(connect_tx);
        assert_eq!(&connect_req[0..8], &BEP15_PROTOCOL_ID.to_be_bytes());
        assert_eq!(&connect_req[8..12], &0u32.to_be_bytes());
        assert_eq!(&connect_req[12..16], &connect_tx.to_be_bytes());

        let conn_id: u64 = 0xdead_beef_cafe_babe;
        let mut connect_resp = [0u8; 16];
        connect_resp[0..4].copy_from_slice(&0u32.to_be_bytes());
        connect_resp[4..8].copy_from_slice(&connect_tx.to_be_bytes());
        connect_resp[8..16].copy_from_slice(&conn_id.to_be_bytes());

        assert_eq!(
            decode_udp_connect_response(&connect_resp, connect_tx),
            Some(conn_id)
        );
        assert_eq!(decode_udp_connect_response(&connect_resp, connect_tx + 1), None);
        assert_eq!(decode_udp_connect_response(&connect_resp[..12], connect_tx), None);

        let infohash = [0xab; 20];
        let scrape_tx = 0x9988_7766;
        let scrape_req = encode_udp_scrape_request(conn_id, scrape_tx, &infohash);
        assert_eq!(&scrape_req[0..8], &conn_id.to_be_bytes());
        assert_eq!(&scrape_req[8..12], &2u32.to_be_bytes());
        assert_eq!(&scrape_req[12..16], &scrape_tx.to_be_bytes());
        assert_eq!(&scrape_req[16..36], &infohash);

        let mut scrape_resp = [0u8; 20];
        scrape_resp[0..4].copy_from_slice(&2u32.to_be_bytes());
        scrape_resp[4..8].copy_from_slice(&scrape_tx.to_be_bytes());
        scrape_resp[8..12].copy_from_slice(&420u32.to_be_bytes());
        scrape_resp[12..16].copy_from_slice(&9001u32.to_be_bytes());
        scrape_resp[16..20].copy_from_slice(&73u32.to_be_bytes());

        assert_eq!(
            decode_udp_scrape_response(&scrape_resp, scrape_tx),
            Some(TrackerScrapeCounts {
                seeders: 420,
                completed: 9001,
                leechers: 73,
            })
        );
        assert_eq!(decode_udp_scrape_response(&scrape_resp, scrape_tx + 1), None);
        assert_eq!(decode_udp_scrape_response(&scrape_resp[..16], scrape_tx), None);
    }

    #[test]
    fn builds_http_scrape_urls_and_decodes_bencode_responses() {
        let infohash: [u8; 20] = [
            0x00, 0x01, 0xab, 0xcd, b'A', b'z', b'9', b'-', b'_', b'.', b'~', 0xff, 0x20, 0x2f,
            0x3f, 0x26, 0x3d, 0x10, 0x7f, 0xfe,
        ];
        let scrape_url =
            build_http_scrape_url("https://tracker.example.com/announce", &infohash)
                .expect("scrape url");
        assert_eq!(
            scrape_url,
            "https://tracker.example.com/scrape?info_hash=%00%01%AB%CDAz9-_.~%FF%20%2F%3F%26%3D%10%7F%FE"
        );

        let with_php = build_http_scrape_url(
            "http://tracker.example.com:8080/bt/announce.php?key=1",
            &infohash,
        )
        .expect("scrape php url");
        assert!(with_php.starts_with("http://tracker.example.com:8080/bt/scrape.php?key=1&info_hash="));

        assert!(build_http_scrape_url("https://tracker.example.com/other", &infohash).is_none());
        assert!(build_http_scrape_url("http://127.0.0.1:8080/announce", &infohash).is_none());
        assert!(build_http_scrape_url("http://localhost/announce", &infohash).is_none());

        let mut bencoded = Vec::new();
        bencoded.extend_from_slice(b"d5:filesd20:");
        bencoded.extend_from_slice(&infohash);
        bencoded.extend_from_slice(b"d8:completei152e10:downloadedi8450e10:incompletei29eee5:flagsd20:min_request_intervali1800eee");

        let parsed = decode_http_scrape_response(&bencoded, &infohash).expect("bencode scrape");
        assert_eq!(
            parsed,
            TrackerScrapeCounts {
                seeders: 152,
                completed: 8450,
                leechers: 29,
            }
        );

        let other_hash = [0x11; 20];
        assert!(decode_http_scrape_response(&bencoded, &other_hash).is_none());
        assert!(decode_http_scrape_response(b"invalid", &infohash).is_none());
    }

    #[test]
    fn blocks_ssrf_private_loopback_link_local_and_unspecified_ips() {
        let blocked = [
            "0.0.0.0",
            "127.0.0.1",
            "127.255.255.254",
            "10.0.0.1",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "fe80::1",
            "fc00::1",
            "fd12:3456:789a::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "::ffff:169.254.169.254",
            "2001:db8::1",
        ];
        for addr in blocked {
            let ip: IpAddr = addr.parse().expect("valid ip");
            assert!(!is_safe_tracker_ip(ip), "expected blocked IP: {addr}");
        }

        let allowed = [
            "1.1.1.1",
            "8.8.8.8",
            "93.184.216.34",
            "172.15.255.255",
            "172.32.0.1",
            "2606:4700:4700::1111",
        ];
        for addr in allowed {
            let ip: IpAddr = addr.parse().expect("valid ip");
            assert!(is_safe_tracker_ip(ip), "expected allowed IP: {addr}");
        }

        assert!(!is_safe_tracker_host("localhost"));
        assert!(!is_safe_tracker_host("sub.localhost"));
        assert!(!is_safe_tracker_host("printer.local"));
        assert!(!is_safe_tracker_host("metadata.internal"));
        assert!(!is_safe_tracker_host("127.0.0.1"));
        assert!(!is_safe_tracker_host("[::1]"));
        assert!(is_safe_tracker_host("tracker.opentrackr.org"));
    }

    #[test]
    fn aggregates_maximum_counts_across_trackers() {
        let responses = vec![
            TrackerScrapeCounts {
                seeders: 12,
                completed: 100,
                leechers: 5,
            },
            TrackerScrapeCounts {
                seeders: 48,
                completed: 90,
                leechers: 31,
            },
            TrackerScrapeCounts {
                seeders: 25,
                completed: 350,
                leechers: 19,
            },
        ];

        let health = aggregate_scrape_results(
            "0123456789abcdef0123456789abcdef01234567".to_string(),
            5,
            &responses,
            1_700_000_000,
        );
        assert_eq!(health.seeders, 48);
        assert_eq!(health.leechers, 31);
        assert_eq!(health.completed, 350);
        assert_eq!(health.trackers_queried, 5);
        assert_eq!(health.trackers_responded, 3);
        assert_eq!(health.checked_at_unix, 1_700_000_000);

        let empty = aggregate_scrape_results(
            "0123456789abcdef0123456789abcdef01234567".to_string(),
            4,
            &[],
            1_700_000_001,
        );
        assert_eq!(empty.seeders, 0);
        assert_eq!(empty.leechers, 0);
        assert_eq!(empty.completed, 0);
        assert_eq!(empty.trackers_queried, 4);
        assert_eq!(empty.trackers_responded, 0);
    }

    #[test]
    fn enriches_trackerless_magnets_and_preserves_existing_trackers() {
        let trackerless =
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Hydra+Release";
        let enriched = enrich_magnet_with_fallback_trackers(trackerless);
        assert!(enriched.starts_with(trackerless));
        let (_, hex_str, parsed_trackers) =
            parse_magnet_infohash_and_trackers(&enriched).expect("enriched magnet parses");
        assert_eq!(hex_str, "0123456789abcdef0123456789abcdef01234567");
        let expected: Vec<String> = FALLBACK_OPEN_TRACKERS
            .iter()
            .map(|t| (*t).to_string())
            .collect();
        assert_eq!(parsed_trackers, expected);

        let with_one_tracker = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567\
            &tr=udp%3A%2F%2Fcustom.tracker.org%3A6969%2Fannounce";
        assert_eq!(
            enrich_magnet_with_fallback_trackers(with_one_tracker),
            with_one_tracker
        );

        let invalid = "https://example.com/game.torrent";
        assert_eq!(enrich_magnet_with_fallback_trackers(invalid), invalid);

        let merged_empty = merge_fallback_trackers(Vec::new());
        assert_eq!(merged_empty, expected);

        let merged_single = merge_fallback_trackers(vec![
            "udp://custom.tracker.org:6969/announce".to_string(),
        ]);
        assert_eq!(merged_single.len(), 1 + FALLBACK_OPEN_TRACKERS.len());
        assert_eq!(merged_single[0], "udp://custom.tracker.org:6969/announce");

        let merged_dedup = merge_fallback_trackers(vec![
            FALLBACK_OPEN_TRACKERS[0].to_string(),
        ]);
        assert_eq!(merged_dedup.len(), FALLBACK_OPEN_TRACKERS.len());

        let existing_two = vec![
            "udp://t1.example.org:6969/announce".to_string(),
            "udp://t2.example.org:6969/announce".to_string(),
        ];
        assert_eq!(merge_fallback_trackers(existing_two.clone()), existing_two);
    }
}
