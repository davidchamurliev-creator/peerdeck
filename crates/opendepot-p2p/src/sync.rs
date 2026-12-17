use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use opendepot_spec::{
    CatalogDocument, DhtBep44Config, ManifestDocument, RevocationList, SourceDocument,
    validate_safe_relative_path,
};
use reqwest::StatusCode;
use tracing::{debug, warn};

use crate::catalog::decompress_catalog;
use crate::dht::DhtBep44Client;
use crate::engine::{ContentEngine, RqbitEngine};
use crate::error::P2pError;
use crate::types::FetchedSourceBundle;

const HTTP_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const HTTP_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

pub struct HttpsCatalogTransport;

impl HttpsCatalogTransport {
    pub async fn fetch_bundle(mirror_url: &str) -> Result<FetchedSourceBundle, P2pError> {
        let client = reqwest::Client::builder()
            .connect_timeout(HTTP_CONNECT_TIMEOUT)
            .timeout(HTTP_REQUEST_TIMEOUT)
            .build()?;

        let base = mirror_url.trim_end_matches('/');

        let source_bytes = fetch_required_bytes(&client, &format!("{base}/source.json")).await?;
        let source: SourceDocument = serde_json::from_slice(&source_bytes)?;

        let revocations =
            match fetch_optional_bytes(&client, &format!("{base}/revocations.json")).await? {
                Some(bytes) => Some(serde_json::from_slice::<RevocationList>(&bytes)?),
                None => None,
            };

        let catalog =
            match fetch_optional_bytes(&client, &format!("{base}/catalog.json.zst")).await? {
                Some(compressed) => decompress_catalog(&compressed)?,
                None => {
                    let raw =
                        fetch_required_bytes(&client, &format!("{base}/catalog.json")).await?;
                    serde_json::from_slice::<CatalogDocument>(&raw)?
                }
            };

        let mut manifests = Vec::with_capacity(catalog.payload.entries.len());
        for entry in &catalog.payload.entries {
            validate_safe_relative_path(&entry.manifest_path)?;
            let rel = entry.manifest_path.trim_start_matches("./");
            let manifest_url = format!("{base}/{rel}");
            let manifest_bytes = fetch_required_bytes(&client, &manifest_url).await?;
            let manifest: ManifestDocument = serde_json::from_slice(&manifest_bytes)?;
            manifests.push((entry.manifest_path.clone(), manifest));
        }

        Ok(FetchedSourceBundle {
            source,
            revocations,
            catalog,
            manifests,
            transport_used: "https".to_string(),
        })
    }
}

async fn fetch_required_bytes(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, P2pError> {
    let response = client.get(url).send().await?;
    let status = response.status();
    if !status.is_success() {
        return Err(P2pError::HttpStatus {
            url: url.to_string(),
            status: status.as_u16(),
        });
    }
    Ok(response.bytes().await?.to_vec())
}

async fn fetch_optional_bytes(
    client: &reqwest::Client,
    url: &str,
) -> Result<Option<Vec<u8>>, P2pError> {
    let response = client.get(url).send().await?;
    let status = response.status();
    if status == StatusCode::NOT_FOUND || status == StatusCode::GONE {
        return Ok(None);
    }
    if !status.is_success() {
        return Err(P2pError::HttpStatus {
            url: url.to_string(),
            status: status.as_u16(),
        });
    }
    Ok(Some(response.bytes().await?.to_vec()))
}

pub struct HybridCatalogSync;

impl HybridCatalogSync {
    pub fn fetch_from_local_bundle_dir(
        bundle_dir: &Path,
        transport_label: &str,
    ) -> Result<FetchedSourceBundle, P2pError> {
        let source_bytes = std::fs::read(bundle_dir.join("source.json"))?;
        let source: SourceDocument = serde_json::from_slice(&source_bytes)?;

        let revocations_path = bundle_dir.join("revocations.json");
        let revocations = if revocations_path.exists() {
            let bytes = std::fs::read(revocations_path)?;
            Some(serde_json::from_slice::<RevocationList>(&bytes)?)
        } else {
            None
        };

        let compressed_catalog_path = bundle_dir.join("catalog.json.zst");
        let catalog = if compressed_catalog_path.exists() {
            let bytes = std::fs::read(compressed_catalog_path)?;
            decompress_catalog(&bytes)?
        } else {
            let raw = std::fs::read(bundle_dir.join("catalog.json"))?;
            serde_json::from_slice::<CatalogDocument>(&raw)?
        };

        let mut manifests = Vec::with_capacity(catalog.payload.entries.len());
        for entry in &catalog.payload.entries {
            validate_safe_relative_path(&entry.manifest_path)?;
            let manifest_bytes = std::fs::read(bundle_dir.join(&entry.manifest_path))?;
            let manifest: ManifestDocument = serde_json::from_slice(&manifest_bytes)?;
            manifests.push((entry.manifest_path.clone(), manifest));
        }

        Ok(FetchedSourceBundle {
            source,
            revocations,
            catalog,
            manifests,
            transport_used: transport_label.to_string(),
        })
    }

    pub async fn sync_source(
        mirrors: &[String],
        dht_client: Option<&DhtBep44Client>,
        dht_config: Option<&DhtBep44Config>,
        p2p_engine: Option<&RqbitEngine>,
        catalog_cache_dir: &Path,
        initial_peers: &[SocketAddr],
        prefer_dht: bool,
    ) -> Result<FetchedSourceBundle, P2pError> {
        if prefer_dht {
            let dht_err = match fetch_via_dht_p2p(
                dht_client,
                dht_config,
                p2p_engine,
                catalog_cache_dir,
                initial_peers,
            )
            .await
            {
                Ok(bundle) => return Ok(bundle),
                Err(err) => {
                    warn!(error = %err, "dht p2p sync failed, trying https mirrors");
                    err
                }
            };

            if !mirrors.is_empty() {
                match fetch_via_https_mirrors(mirrors).await {
                    Ok(bundle) => return Ok(bundle),
                    Err(https_err) => {
                        return Err(P2pError::AllTransportsFailed(format!(
                            "dht_p2p: {dht_err}; https: {https_err}"
                        )));
                    }
                }
            }

            return Err(dht_err);
        }

        let https_err = if !mirrors.is_empty() {
            match fetch_via_https_mirrors(mirrors).await {
                Ok(bundle) => return Ok(bundle),
                Err(err) => {
                    warn!(error = %err, "https mirror sync failed, falling back to dht p2p");
                    Some(err)
                }
            }
        } else {
            None
        };

        match fetch_via_dht_p2p(
            dht_client,
            dht_config,
            p2p_engine,
            catalog_cache_dir,
            initial_peers,
        )
        .await
        {
            Ok(bundle) => Ok(bundle),
            Err(dht_err) => match https_err {
                Some(h_err) => Err(P2pError::AllTransportsFailed(format!(
                    "https: {h_err}; dht_p2p: {dht_err}"
                ))),
                None => Err(dht_err),
            },
        }
    }
}

async fn fetch_via_https_mirrors(mirrors: &[String]) -> Result<FetchedSourceBundle, P2pError> {
    let mut errors = Vec::new();
    for mirror in mirrors {
        match HttpsCatalogTransport::fetch_bundle(mirror).await {
            Ok(bundle) => return Ok(bundle),
            Err(err) => {
                debug!(mirror = %mirror, error = %err, "mirror fetch failed");
                errors.push(format!("{mirror}: {err}"));
            }
        }
    }
    Err(P2pError::AllTransportsFailed(errors.join(", ")))
}

async fn fetch_via_dht_p2p(
    dht_client: Option<&DhtBep44Client>,
    dht_config: Option<&DhtBep44Config>,
    p2p_engine: Option<&RqbitEngine>,
    catalog_cache_dir: &Path,
    initial_peers: &[SocketAddr],
) -> Result<FetchedSourceBundle, P2pError> {
    let dht_client = dht_client
        .ok_or_else(|| P2pError::Dht("dht client is not configured".to_string()))?
        .clone();
    let dht_config = dht_config
        .ok_or_else(|| P2pError::Dht("dht bep44 config is not configured".to_string()))?;
    let p2p_engine =
        p2p_engine.ok_or_else(|| P2pError::Engine("p2p engine is not configured".to_string()))?;

    let pub_key = dht_config.public_key.clone();
    let salt = dht_config.salt.clone();

    let pointer = tokio::task::spawn_blocking(move || {
        dht_client.fetch_catalog_pointer(&pub_key, &salt)
    })
    .await
    .map_err(|e| P2pError::Dht(e.to_string()))??
    .ok_or_else(|| P2pError::DhtPointerNotFound {
        public_key: dht_config.public_key.clone(),
    })?;

    let ih = pointer.ih.trim().to_ascii_lowercase();
    if ih.len() != 40 || !ih.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(P2pError::InvalidInfohash(pointer.ih));
    }

    let bundle_dir = catalog_cache_dir.join(format!("seq-{}-{ih}", pointer.seq));
    tokio::fs::create_dir_all(&bundle_dir).await?;

    let magnet_uri = format!("magnet:?xt=urn:btih:{ih}");
    p2p_engine
        .add_magnet(&magnet_uri, bundle_dir.clone(), initial_peers.to_vec())
        .await?;
    p2p_engine.wait_until_completed(&ih).await?;

    let dir_for_read = bundle_dir.clone();
    tokio::task::spawn_blocking(move || {
        HybridCatalogSync::fetch_from_local_bundle_dir(&dir_for_read, "dht_bep44_p2p")
    })
    .await
    .map_err(|e| P2pError::Engine(e.to_string()))?
}
