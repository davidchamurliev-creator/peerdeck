mod catalog;
mod dht;
mod engine;
mod error;
mod iroh_transport;
mod lan_discovery;
mod sync;
mod torrent;
mod tracker_scrape;
mod types;

pub use catalog::{compress_catalog, decompress_catalog};
pub use dht::DhtBep44Client;
pub use engine::{ContentEngine, RqbitEngine};
pub use error::P2pError;
pub use iroh_transport::{
    ActiveUploadPeer, AppChannelHandler, IrohDeltaSummary, IrohDownloadProgress, IrohFileEntry,
    IrohHashedFileEntry, IrohNode, OPENDEPOT_IROH_ALPN, ParsedShareCode, SwarmDownloadSummary,
    decode_catalog_bundle_zstd, encode_catalog_bundle_dir_zstd,
};
pub use lan_discovery::{
    LAN_BEACON_INTERVAL_SECS, LAN_BEACON_MAX_BYTES, LAN_DISCOVERY_MAGIC, LAN_DISCOVERY_PORT,
    LAN_PEER_TTL_SECS, LanDiscoveryService, LanPeerAnnouncement, LanPeerRecord, encode_lan_beacon,
    parse_lan_beacon, prune_stale_lan_peers_at, record_lan_beacon_at,
};
pub use sync::{HttpsCatalogTransport, HybridCatalogSync};
pub use torrent::{classify_repack_file, create_torrent_from_path, select_smart_repack_indices};
pub use tracker_scrape::{
    FALLBACK_OPEN_TRACKERS, MagnetHealth, enrich_magnet_with_fallback_trackers,
    parse_magnet_infohash_and_trackers, scrape_magnet_health,
};
pub use types::{
    CreatedTorrent, DownloadProgress, FetchedSourceBundle, LocalTorrentInspection,
    TorrentFileEntry,
};
