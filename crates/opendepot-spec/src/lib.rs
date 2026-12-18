use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Component, Path};
use thiserror::Error;

pub const SCHEMA_VERSION: u32 = 1;
pub const DOMAIN_SOURCE: &[u8] = b"opendepot-v1:source:";
pub const DOMAIN_CATALOG: &[u8] = b"opendepot-v1:catalog:";
pub const DOMAIN_MANIFEST: &[u8] = b"opendepot-v1:manifest:";
pub const DOMAIN_REVOCATIONS: &[u8] = b"opendepot-v1:revocations:";
pub const DEFAULT_DHT_SALT: &str = "opendepot-catalog-v1";

#[derive(Debug, Error)]
pub enum SpecError {
    #[error("unsupported schema version: {0}")]
    UnsupportedSchemaVersion(u32),
    #[error("unsafe relative path: {0}")]
    UnsafePath(String),
    #[error("invalid field {field}: {reason}")]
    InvalidField { field: String, reason: String },
}

pub fn validate_safe_relative_path(raw: &str) -> Result<(), SpecError> {
    if raw.is_empty() || raw.contains('\0') || raw.contains('\\') {
        return Err(SpecError::UnsafePath(raw.to_string()));
    }
    let path = Path::new(raw);
    if path.is_absolute() {
        return Err(SpecError::UnsafePath(raw.to_string()));
    }
    let mut saw_normal = false;
    for comp in path.components() {
        match comp {
            Component::Normal(_) => saw_normal = true,
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(SpecError::UnsafePath(raw.to_string()));
            }
        }
    }
    if !saw_normal && raw != "." {
        return Err(SpecError::UnsafePath(raw.to_string()));
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SignatureEntry {
    pub key_id: String,
    pub sig: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RootKey {
    pub key_id: String,
    pub algorithm: String,
    pub public_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CuratorKey {
    pub key_id: String,
    pub label: String,
    pub algorithm: String,
    pub public_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct QuorumPolicy {
    pub manifest_required: usize,
    pub revocation_required: usize,
    pub catalog_required: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DhtBep44Config {
    pub public_key: String,
    pub salt: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TransportsConfig {
    pub https_mirrors: Vec<String>,
    pub dht_bep44: Option<DhtBep44Config>,
    #[serde(default)]
    pub iroh_node_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SourcePayload {
    pub schema_version: u32,
    pub source_id: String,
    pub name: String,
    pub description: String,
    pub seq: u64,
    pub expires_at: DateTime<Utc>,
    pub quorum: QuorumPolicy,
    pub root_keys: Vec<RootKey>,
    pub curator_keys: Vec<CuratorKey>,
    pub transports: TransportsConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SourceDocument {
    #[serde(flatten)]
    pub payload: SourcePayload,
    pub signatures: Vec<SignatureEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct ExternalIds {
    pub igdb: Option<u64>,
    pub steam: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GameMetadata {
    pub summary: String,
    pub genres: Vec<String>,
    pub license: String,
    #[serde(default)]
    pub external_ids: ExternalIds,
    pub cover_url: Option<String>,
    #[serde(default)]
    pub hero_url: Option<String>,
    #[serde(default)]
    pub logo_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CriticalFile {
    pub path: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileHashEntry {
    pub path: String,
    pub size: u64,
    pub blake3: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModPackageRef {
    pub mod_id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub target_subdir: String,
    pub infohash_v1: Option<String>,
    pub iroh_node_id: Option<String>,
    pub total_size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DistributionInfo {
    pub protocol: String,
    pub infohash_v1: Option<String>,
    pub infohash_v2: Option<String>,
    pub torrent_url: Option<String>,
    pub magnet_uri: Option<String>,
    #[serde(default)]
    pub iroh_node_id: Option<String>,
    #[serde(default)]
    pub web_seeds: Vec<String>,
    pub total_size_bytes: u64,
    pub critical_files: Vec<CriticalFile>,
    #[serde(default)]
    pub files_manifest: Vec<FileHashEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LinuxCompat {
    pub runtime: String,
    pub min_proton: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavePathRule {
    pub os: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LaunchConfig {
    pub executable: String,
    #[serde(default)]
    pub args: Vec<String>,
    pub working_dir: String,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub prerequisites: Vec<String>,
    pub linux_compat: Option<LinuxCompat>,
    #[serde(default)]
    pub save_paths: Vec<SavePathRule>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CheckRecord {
    pub tool: String,
    pub version: Option<String>,
    pub result: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AttestationPayload {
    pub key_id: String,
    pub checked_at: DateTime<Utc>,
    pub checks: Vec<CheckRecord>,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Attestation {
    #[serde(flatten)]
    pub payload: AttestationPayload,
    pub sig: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ManifestPayload {
    pub schema_version: u32,
    pub source_id: String,
    pub game_id: String,
    pub title: String,
    pub version: String,
    pub platform: String,
    pub release_date: DateTime<Utc>,
    pub metadata: GameMetadata,
    pub distribution: DistributionInfo,
    pub launch: LaunchConfig,
    #[serde(default)]
    pub mods: Vec<ModPackageRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ManifestDocument {
    #[serde(flatten)]
    pub payload: ManifestPayload,
    pub attestations: Vec<Attestation>,
}

impl ManifestDocument {
    pub fn validate_structure(&self) -> Result<(), SpecError> {
        if self.payload.schema_version != SCHEMA_VERSION {
            return Err(SpecError::UnsupportedSchemaVersion(
                self.payload.schema_version,
            ));
        }
        validate_safe_relative_path(&self.payload.launch.executable)?;
        validate_safe_relative_path(&self.payload.launch.working_dir)?;
        for file in &self.payload.distribution.critical_files {
            validate_safe_relative_path(&file.path)?;
        }
        if self.payload.distribution.infohash_v1.is_none()
            && self.payload.distribution.infohash_v2.is_none()
            && self.payload.distribution.magnet_uri.is_none()
            && self.payload.distribution.iroh_node_id.is_none()
        {
            return Err(SpecError::InvalidField {
                field: "distribution".to_string(),
                reason: "at least one infohash, magnet_uri, or iroh_node_id is required"
                    .to_string(),
            });
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RevokedRelease {
    pub game_id: String,
    pub version: String,
    pub platform: String,
    pub reason: String,
    pub revoked_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RevokedKey {
    pub key_id: String,
    pub reason: String,
    pub revoked_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RevocationPayload {
    pub schema_version: u32,
    pub source_id: String,
    pub seq: u64,
    pub expires_at: DateTime<Utc>,
    pub revoked_releases: Vec<RevokedRelease>,
    pub revoked_keys: Vec<RevokedKey>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RevocationList {
    #[serde(flatten)]
    pub payload: RevocationPayload,
    pub signatures: Vec<SignatureEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrustSummary {
    pub quorum_met: bool,
    pub valid_attestations: usize,
    pub required_attestations: usize,
    pub revoked: bool,
    pub curators: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CatalogEntry {
    pub game_id: String,
    pub title: String,
    pub version: String,
    pub platform: String,
    pub summary: String,
    pub genres: Vec<String>,
    pub license: String,
    pub cover_url: Option<String>,
    #[serde(default)]
    pub hero_url: Option<String>,
    pub total_size_bytes: u64,
    pub manifest_path: String,
    pub manifest_sha256: String,
    pub trust_summary: TrustSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CatalogPayload {
    pub schema_version: u32,
    pub source_id: String,
    pub seq: u64,
    pub expires_at: DateTime<Utc>,
    pub entries: Vec<CatalogEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CatalogDocument {
    #[serde(flatten)]
    pub payload: CatalogPayload,
    pub signatures: Vec<SignatureEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DhtCatalogPointer {
    pub v: u32,
    pub seq: u64,
    pub ih: String,
    pub src_sha: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub peers: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TrustStatus {
    Verified,
    InsufficientQuorum,
    Revoked,
    Expired,
    InvalidSignature,
    RollbackDetected,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrustReport {
    pub status: TrustStatus,
    pub valid_curators: Vec<String>,
    pub required_quorum: usize,
    pub revocation_reason: Option<String>,
    pub warnings: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dht_catalog_pointer_peers_backward_compatible() {
        let legacy_json = r#"{"v":1,"seq":4,"ih":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","src_sha":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}"#;
        let decoded: DhtCatalogPointer = serde_json::from_str(legacy_json).unwrap();
        assert_eq!(decoded.v, 1);
        assert_eq!(decoded.seq, 4);
        assert!(decoded.peers.is_empty());

        let reencoded = serde_json::to_string(&decoded).unwrap();
        assert!(!reencoded.contains("peers"));

        let with_peers = DhtCatalogPointer {
            v: SCHEMA_VERSION,
            seq: 5,
            ih: decoded.ih,
            src_sha: decoded.src_sha,
            peers: vec!["peer-a".to_string(), "peer-b".to_string()],
        };
        let encoded_with_peers = serde_json::to_string(&with_peers).unwrap();
        assert!(encoded_with_peers.contains("peers"));
        let roundtrip: DhtCatalogPointer = serde_json::from_str(&encoded_with_peers).unwrap();
        assert_eq!(roundtrip, with_peers);
    }
}
