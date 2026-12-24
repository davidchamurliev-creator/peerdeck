use opendepot_spec::{CatalogDocument, ManifestDocument, RevocationList, SourceDocument};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CreatedTorrent {
    pub infohash_v1: String,
    pub torrent_bytes: Vec<u8>,
    pub magnet_uri: String,
    pub total_size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DownloadProgress {
    pub id: usize,
    pub infohash: String,
    pub state: String,
    pub progress_percent: f64,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub download_speed_bps: u64,
    pub upload_speed_bps: u64,
    #[serde(default)]
    pub uploaded_bytes: u64,
    pub peers: usize,
    pub finished: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FetchedSourceBundle {
    pub source: SourceDocument,
    pub revocations: Option<RevocationList>,
    pub catalog: CatalogDocument,
    pub manifests: Vec<(String, ManifestDocument)>,
    pub transport_used: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TorrentFileEntry {
    pub index: usize,
    pub path: String,
    pub size_bytes: u64,
    pub is_optional_repack: bool,
    pub detected_language: Option<String>,
    pub recommended_selected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LocalTorrentInspection {
    pub name: String,
    pub infohash: String,
    pub total_size_bytes: u64,
    pub files: Vec<TorrentFileEntry>,
}
