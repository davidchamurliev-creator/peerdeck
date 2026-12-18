use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use chrono::{Duration as ChronoDuration, Utc};
use ed25519_dalek::SigningKey;
use mainline::Testnet;
use opendepot_p2p::{
    ActiveUploadPeer, AppChannelHandler, ContentEngine, DhtBep44Client, HttpsCatalogTransport,
    HybridCatalogSync, IrohDownloadProgress, IrohNode, P2pError, RqbitEngine, compress_catalog,
    create_torrent_from_path, decode_catalog_bundle_zstd, decompress_catalog,
    encode_catalog_bundle_dir_zstd,
};
use opendepot_spec::{
    Attestation, AttestationPayload, CatalogDocument, CatalogEntry, CatalogPayload, CheckRecord,
    CriticalFile, CuratorKey, DEFAULT_DHT_SALT, DhtBep44Config, DhtCatalogPointer,
    DistributionInfo, ExternalIds, GameMetadata, LaunchConfig, ManifestDocument, ManifestPayload,
    QuorumPolicy, RevocationList, RevocationPayload, RootKey, SCHEMA_VERSION, SignatureEntry,
    SourceDocument, SourcePayload, TransportsConfig, TrustSummary,
};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio::sync::oneshot;

fn sample_bundle_documents(
    dht_public_key_hex: String,
    mirror_url: String,
) -> (
    SourceDocument,
    RevocationList,
    CatalogDocument,
    ManifestDocument,
) {
    let now = Utc::now();
    let expires_at = now + ChronoDuration::days(30);

    let source = SourceDocument {
        payload: SourcePayload {
            schema_version: SCHEMA_VERSION,
            source_id: "community-open-games".to_string(),
            name: "Community Open Games".to_string(),
            description: "Curated free and open source games".to_string(),
            seq: 1,
            expires_at,
            quorum: QuorumPolicy {
                manifest_required: 1,
                revocation_required: 1,
                catalog_required: 1,
            },
            root_keys: vec![RootKey {
                key_id: "root-1".to_string(),
                algorithm: "ed25519".to_string(),
                public_key: dht_public_key_hex.clone(),
            }],
            curator_keys: vec![CuratorKey {
                key_id: "curator-1".to_string(),
                label: "Primary Curator".to_string(),
                algorithm: "ed25519".to_string(),
                public_key: dht_public_key_hex.clone(),
            }],
            transports: TransportsConfig {
                https_mirrors: vec![mirror_url],
                dht_bep44: Some(DhtBep44Config {
                    public_key: dht_public_key_hex,
                    salt: DEFAULT_DHT_SALT.to_string(),
                }),
                iroh_node_id: None,
            },
        },
        signatures: vec![SignatureEntry {
            key_id: "root-1".to_string(),
            sig: "00".repeat(64),
        }],
    };

    let revocations = RevocationList {
        payload: RevocationPayload {
            schema_version: SCHEMA_VERSION,
            source_id: "community-open-games".to_string(),
            seq: 1,
            expires_at,
            revoked_releases: vec![],
            revoked_keys: vec![],
        },
        signatures: vec![SignatureEntry {
            key_id: "root-1".to_string(),
            sig: "11".repeat(64),
        }],
    };

    let manifest = ManifestDocument {
        payload: ManifestPayload {
            schema_version: SCHEMA_VERSION,
            source_id: "community-open-games".to_string(),
            game_id: "open-arena".to_string(),
            title: "Open Arena".to_string(),
            version: "1.0.0".to_string(),
            platform: "linux-x86_64".to_string(),
            release_date: now,
            metadata: GameMetadata {
                summary: "Fast paced open source arena shooter".to_string(),
                genres: vec!["fps".to_string(), "arena".to_string()],
                license: "GPL-2.0".to_string(),
                external_ids: ExternalIds::default(),
                cover_url: None,
                hero_url: None,
                logo_url: None,
            },
            distribution: DistributionInfo {
                protocol: "bittorrent".to_string(),
                infohash_v1: Some("a".repeat(40)),
                infohash_v2: None,
                torrent_url: None,
                magnet_uri: Some(format!("magnet:?xt=urn:btih:{}", "a".repeat(40))),
                iroh_node_id: None,
                web_seeds: vec![],
                total_size_bytes: 1024,
                critical_files: vec![CriticalFile {
                    path: "bin/openarena".to_string(),
                    sha256: "b".repeat(64),
                }],
                files_manifest: vec![],
            },
            launch: LaunchConfig {
                executable: "bin/openarena".to_string(),
                args: vec![],
                working_dir: ".".to_string(),
                env: BTreeMap::new(),
                prerequisites: vec![],
                linux_compat: None,
                save_paths: vec![],
            },
            mods: vec![],
        },
        attestations: vec![Attestation {
            payload: AttestationPayload {
                key_id: "curator-1".to_string(),
                checked_at: now,
                checks: vec![CheckRecord {
                    tool: "sha256sum".to_string(),
                    version: Some("1.0".to_string()),
                    result: "clean".to_string(),
                }],
                notes: None,
            },
            sig: "22".repeat(64),
        }],
    };

    let manifest_bytes = serde_json::to_vec(&manifest).unwrap();
    let manifest_sha256 = hex::encode(Sha256::digest(&manifest_bytes));

    let catalog = CatalogDocument {
        payload: CatalogPayload {
            schema_version: SCHEMA_VERSION,
            source_id: "community-open-games".to_string(),
            seq: 1,
            expires_at,
            entries: vec![CatalogEntry {
                game_id: "open-arena".to_string(),
                title: "Open Arena".to_string(),
                version: "1.0.0".to_string(),
                platform: "linux-x86_64".to_string(),
                summary: "Fast paced open source arena shooter".to_string(),
                genres: vec!["fps".to_string(), "arena".to_string()],
                license: "GPL-2.0".to_string(),
                cover_url: None,
                hero_url: None,
                total_size_bytes: 1024,
                manifest_path: "manifests/open-arena.json".to_string(),
                manifest_sha256,
                trust_summary: TrustSummary {
                    quorum_met: true,
                    valid_attestations: 1,
                    required_attestations: 1,
                    revoked: false,
                    curators: vec!["curator-1".to_string()],
                },
            }],
        },
        signatures: vec![SignatureEntry {
            key_id: "curator-1".to_string(),
            sig: "33".repeat(64),
        }],
    };

    (source, revocations, catalog, manifest)
}

async fn serve_bundle_file(
    State(root): State<Arc<PathBuf>>,
    AxumPath(path): AxumPath<String>,
) -> impl IntoResponse {
    if path.contains("..") {
        return (StatusCode::BAD_REQUEST, Vec::new()).into_response();
    }
    let full = root.join(path);
    match tokio::fs::read(&full).await {
        Ok(bytes) => (StatusCode::OK, bytes).into_response(),
        Err(_) => (StatusCode::NOT_FOUND, Vec::new()).into_response(),
    }
}

#[test]
fn catalog_zstd_roundtrip() {
    let (_, _, catalog, _) =
        sample_bundle_documents("aa".repeat(32), "https://mirror.local".to_string());
    let compressed = compress_catalog(&catalog).unwrap();
    let restored = decompress_catalog(&compressed).unwrap();
    assert_eq!(restored, catalog);
}

#[test]
fn local_bundle_dir_uncompressed_catalog() {
    let dir = TempDir::new().unwrap();
    let (source, _, catalog, manifest) =
        sample_bundle_documents("cc".repeat(32), "https://mirror.local".to_string());

    std::fs::create_dir_all(dir.path().join("manifests")).unwrap();
    std::fs::write(
        dir.path().join("source.json"),
        serde_json::to_vec(&source).unwrap(),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("catalog.json"),
        serde_json::to_vec(&catalog).unwrap(),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("manifests").join("open-arena.json"),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();

    let bundle = HybridCatalogSync::fetch_from_local_bundle_dir(dir.path(), "local_disk").unwrap();
    assert_eq!(bundle.transport_used, "local_disk");
    assert_eq!(bundle.source, source);
    assert!(bundle.revocations.is_none());
    assert_eq!(bundle.catalog, catalog);
    assert_eq!(
        bundle.manifests,
        vec![("manifests/open-arena.json".to_string(), manifest)]
    );
}

#[test]
fn dht_pointer_rejects_oversized_payload() {
    let testnet = Testnet::builder(2).build().unwrap();
    let client = DhtBep44Client::new_with_bootstrap(testnet.bootstrap.clone()).unwrap();
    let signing_key = SigningKey::from_bytes(&[9u8; 32]);
    let oversized = DhtCatalogPointer {
        v: SCHEMA_VERSION,
        seq: 1,
        ih: "a".repeat(1100),
        src_sha: "b".repeat(64),
        peers: Vec::new(),
    };
    let err = client
        .publish_catalog_pointer(&signing_key, DEFAULT_DHT_SALT, &oversized)
        .unwrap_err();
    assert!(matches!(
        err,
        opendepot_p2p::P2pError::DhtPayloadTooLarge { .. }
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn local_p2p_multi_file_transfer() {
    let seed_temp = TempDir::new().unwrap();
    let download_temp = TempDir::new().unwrap();
    let engine_a_default = TempDir::new().unwrap();
    let engine_b_default = TempDir::new().unwrap();

    let nested_dir = seed_temp.path().join("assets");
    std::fs::create_dir_all(&nested_dir).unwrap();

    let readme_bytes = b"OpenDepot P2P test payload text file\nsecond line\n".to_vec();
    let binary_bytes: Vec<u8> = (0..65_537u32)
        .map(|i| ((i.wrapping_mul(31).wrapping_add(17)) & 0xff) as u8)
        .collect();
    let config_bytes = br#"{"name":"sample","version":1}"#.to_vec();

    std::fs::write(seed_temp.path().join("README.txt"), &readme_bytes).unwrap();
    std::fs::write(nested_dir.join("game.bin"), &binary_bytes).unwrap();
    std::fs::write(nested_dir.join("config.json"), &config_bytes).unwrap();

    let expected_total = (readme_bytes.len() + binary_bytes.len() + config_bytes.len()) as u64;

    let created = create_torrent_from_path(
        seed_temp.path(),
        Some("sample-game"),
        &["https://mirror.example.com/sample-game/".to_string()],
    )
    .await
    .unwrap();

    assert_eq!(created.infohash_v1.len(), 40);
    assert_eq!(created.total_size_bytes, expected_total);
    assert!(
        created
            .magnet_uri
            .starts_with(&format!("magnet:?xt=urn:btih:{}", created.infohash_v1))
    );
    assert!(created.magnet_uri.contains("&ws="));

    let engine_a = RqbitEngine::new(engine_a_default.path().to_path_buf(), false, None)
        .await
        .unwrap();
    let port_a = engine_a.listen_port().unwrap();
    assert!(port_a > 0);

    let seed_progress = engine_a
        .add_torrent_bytes(
            created.torrent_bytes.clone(),
            seed_temp.path().to_path_buf(),
            vec![],
            true,
        )
        .await
        .unwrap();
    assert_eq!(seed_progress.infohash, created.infohash_v1);

    tokio::time::timeout(
        Duration::from_secs(15),
        engine_a.wait_until_completed(&created.infohash_v1),
    )
    .await
    .unwrap()
    .unwrap();

    let engine_b = RqbitEngine::new(engine_b_default.path().to_path_buf(), false, None)
        .await
        .unwrap();

    let seeder_addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port_a));
    engine_b
        .add_torrent_bytes(
            created.torrent_bytes.clone(),
            download_temp.path().to_path_buf(),
            vec![seeder_addr],
            true,
        )
        .await
        .unwrap();

    tokio::time::timeout(
        Duration::from_secs(30),
        engine_b.wait_until_completed(&created.infohash_v1),
    )
    .await
    .unwrap()
    .unwrap();

    assert_eq!(
        std::fs::read(download_temp.path().join("README.txt")).unwrap(),
        readme_bytes
    );
    assert_eq!(
        std::fs::read(download_temp.path().join("assets").join("game.bin")).unwrap(),
        binary_bytes
    );
    assert_eq!(
        std::fs::read(download_temp.path().join("assets").join("config.json")).unwrap(),
        config_bytes
    );

    let status_b = engine_b.status(&created.infohash_v1).await.unwrap().unwrap();
    assert!(status_b.finished);
    assert_eq!(status_b.downloaded_bytes, expected_total);
    assert_eq!(status_b.total_bytes, expected_total);

    let list_b = engine_b.list().await.unwrap();
    assert_eq!(list_b.len(), 1);

    engine_b.pause(&created.infohash_v1).await.unwrap();
    let paused = engine_b.status(&created.infohash_v1).await.unwrap().unwrap();
    assert_eq!(paused.state, "paused");

    engine_b.resume(&created.infohash_v1).await.unwrap();
    engine_b.remove(&created.infohash_v1, false).await.unwrap();
    assert!(engine_b.status(&created.infohash_v1).await.unwrap().is_none());

    engine_b.stop().await;
    engine_a.stop().await;
}

#[test]
fn local_bep44_dht_testnet_publish_and_update() {
    let testnet = Testnet::builder(5).build().unwrap();

    let publisher = DhtBep44Client::new_with_bootstrap(testnet.bootstrap.clone()).unwrap();
    let reader = DhtBep44Client::new_with_bootstrap(testnet.bootstrap.clone()).unwrap();

    let signing_key = SigningKey::from_bytes(&[42u8; 32]);
    let pub_key_hex = hex::encode(signing_key.verifying_key().as_bytes());

    let pointer_v1 = DhtCatalogPointer {
        v: SCHEMA_VERSION,
        seq: 1,
        ih: "1111111111111111111111111111111111111111".to_string(),
        src_sha: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_string(),
        peers: Vec::new(),
    };

    publisher
        .publish_catalog_pointer(&signing_key, DEFAULT_DHT_SALT, &pointer_v1)
        .unwrap();

    let fetched_v1 = reader
        .fetch_catalog_pointer(&pub_key_hex, DEFAULT_DHT_SALT)
        .unwrap()
        .unwrap();
    assert_eq!(fetched_v1, pointer_v1);

    let pointer_v2 = DhtCatalogPointer {
        v: SCHEMA_VERSION,
        seq: 2,
        ih: "2222222222222222222222222222222222222222".to_string(),
        src_sha: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".to_string(),
        peers: Vec::new(),
    };

    publisher
        .publish_catalog_pointer(&signing_key, DEFAULT_DHT_SALT, &pointer_v2)
        .unwrap();

    let fetched_v2 = reader
        .fetch_catalog_pointer(&pub_key_hex, DEFAULT_DHT_SALT)
        .unwrap()
        .unwrap();
    assert_eq!(fetched_v2, pointer_v2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hybrid_sync_kill_the_server_fallback_to_dht_p2p() {
    let bundle_dir = TempDir::new().unwrap();
    let cache_https = TempDir::new().unwrap();
    let cache_p2p = TempDir::new().unwrap();
    let engine_a_default = TempDir::new().unwrap();
    let engine_b_default = TempDir::new().unwrap();

    let signing_key = SigningKey::from_bytes(&[77u8; 32]);
    let pub_key_hex = hex::encode(signing_key.verifying_key().as_bytes());

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let http_addr = listener.local_addr().unwrap();
    let mirror_url = format!("http://{http_addr}");

    let (source, revocations, catalog, manifest) =
        sample_bundle_documents(pub_key_hex.clone(), mirror_url.clone());

    let source_bytes = serde_json::to_vec_pretty(&source).unwrap();
    let revocations_bytes = serde_json::to_vec_pretty(&revocations).unwrap();
    let catalog_zst_bytes = compress_catalog(&catalog).unwrap();
    let manifest_bytes = serde_json::to_vec_pretty(&manifest).unwrap();

    std::fs::create_dir_all(bundle_dir.path().join("manifests")).unwrap();
    std::fs::write(bundle_dir.path().join("source.json"), &source_bytes).unwrap();
    std::fs::write(bundle_dir.path().join("revocations.json"), &revocations_bytes).unwrap();
    std::fs::write(bundle_dir.path().join("catalog.json.zst"), &catalog_zst_bytes).unwrap();
    std::fs::write(
        bundle_dir.path().join("manifests").join("open-arena.json"),
        &manifest_bytes,
    )
    .unwrap();

    let root_state = Arc::new(bundle_dir.path().to_path_buf());
    let app = Router::new()
        .route("/{*path}", get(serve_bundle_file))
        .with_state(root_state);

    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let server_task = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = shutdown_rx.await;
            })
            .await
            .unwrap();
    });

    let https_bundle = HybridCatalogSync::sync_source(
        std::slice::from_ref(&mirror_url),
        None,
        None,
        None,
        cache_https.path(),
        &[],
        false,
    )
    .await
    .unwrap();

    assert_eq!(https_bundle.transport_used, "https");
    assert_eq!(https_bundle.source, source);
    assert_eq!(https_bundle.revocations, Some(revocations.clone()));
    assert_eq!(https_bundle.catalog, catalog);
    assert_eq!(
        https_bundle.manifests,
        vec![("manifests/open-arena.json".to_string(), manifest.clone())]
    );

    let _ = shutdown_tx.send(());
    server_task.await.unwrap();

    assert!(HttpsCatalogTransport::fetch_bundle(&mirror_url).await.is_err());

    let bundle_torrent = create_torrent_from_path(bundle_dir.path(), Some("source-bundle"), &[])
        .await
        .unwrap();

    let engine_a = RqbitEngine::new(engine_a_default.path().to_path_buf(), false, None)
        .await
        .unwrap();
    let port_a = engine_a.listen_port().unwrap();

    engine_a
        .add_torrent_bytes(
            bundle_torrent.torrent_bytes.clone(),
            bundle_dir.path().to_path_buf(),
            vec![],
            true,
        )
        .await
        .unwrap();

    tokio::time::timeout(
        Duration::from_secs(15),
        engine_a.wait_until_completed(&bundle_torrent.infohash_v1),
    )
    .await
    .unwrap()
    .unwrap();

    let src_sha = hex::encode(Sha256::digest(&source_bytes));
    let pointer = DhtCatalogPointer {
        v: SCHEMA_VERSION,
        seq: 1,
        ih: bundle_torrent.infohash_v1.clone(),
        src_sha,
        peers: Vec::new(),
    };

    let (testnet, reader) = tokio::task::spawn_blocking(move || {
        let testnet = Testnet::builder(5).build().unwrap();
        let publisher = DhtBep44Client::new_with_bootstrap(testnet.bootstrap.clone()).unwrap();
        publisher
            .publish_catalog_pointer(&signing_key, DEFAULT_DHT_SALT, &pointer)
            .unwrap();
        let reader = DhtBep44Client::new_with_bootstrap(testnet.bootstrap.clone()).unwrap();
        (testnet, reader)
    })
    .await
    .unwrap();

    let dht_config = DhtBep44Config {
        public_key: pub_key_hex,
        salt: DEFAULT_DHT_SALT.to_string(),
    };

    let engine_b = RqbitEngine::new(engine_b_default.path().to_path_buf(), false, None)
        .await
        .unwrap();

    let seeder_addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port_a));

    let p2p_bundle = tokio::time::timeout(
        Duration::from_secs(30),
        HybridCatalogSync::sync_source(
            std::slice::from_ref(&mirror_url),
            Some(&reader),
            Some(&dht_config),
            Some(&engine_b),
            cache_p2p.path(),
            &[seeder_addr],
            false,
        ),
    )
    .await
    .unwrap()
    .unwrap();

    assert_eq!(p2p_bundle.transport_used, "dht_bep44_p2p");
    assert_eq!(p2p_bundle.source, source);
    assert_eq!(p2p_bundle.revocations, Some(revocations));
    assert_eq!(p2p_bundle.catalog, catalog);
    assert_eq!(
        p2p_bundle.manifests,
        vec![("manifests/open-arena.json".to_string(), manifest)]
    );

    drop(testnet);
    engine_b.stop().await;
    engine_a.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn iroh_parse_node_id_and_secret_key_persistence() {
    let key_dir = TempDir::new().unwrap();
    let key_path = key_dir.path().join("node.key");

    let node_first = IrohNode::start(Some(&key_path)).await.unwrap();
    let first_id = node_first.node_id();
    let share_code = node_first.share_code();
    assert_eq!(share_code, format!("iroh:{first_id}"));
    assert_eq!(IrohNode::parse_node_id(&first_id).unwrap(), first_id);
    assert_eq!(IrohNode::parse_node_id(&share_code).unwrap(), first_id);
    assert_eq!(
        IrohNode::parse_node_id(&format!("opendepot://{first_id}")).unwrap(),
        first_id
    );
    assert!(matches!(
        IrohNode::parse_node_id("not-a-valid-node-id"),
        Err(P2pError::InvalidIrohNodeId(_))
    ));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&key_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    node_first.shutdown().await;

    let node_second = IrohNode::start_local(Some(&key_path)).await.unwrap();
    assert_eq!(node_second.node_id(), first_id);
    node_second.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn iroh_end_to_end_catalog_and_game_transfer_with_resume() {
    let bundle_dir = TempDir::new().unwrap();
    let shared_root = TempDir::new().unwrap();
    let game_dir = shared_root.path().join("game_payload");
    let dest_dir = TempDir::new().unwrap();

    std::fs::write(shared_root.path().join("secret.txt"), b"do-not-leak").unwrap();

    let provider = IrohNode::start_local(None).await.unwrap();
    let client = IrohNode::start_local(None).await.unwrap();
    client.add_peer_addr(provider.endpoint_addr());

    let (source, revocations, catalog, manifest) =
        sample_bundle_documents("dd".repeat(32), "https://mirror.local".to_string());

    std::fs::create_dir_all(bundle_dir.path().join("manifests")).unwrap();
    std::fs::write(
        bundle_dir.path().join("source.json"),
        serde_json::to_vec(&source).unwrap(),
    )
    .unwrap();
    std::fs::write(
        bundle_dir.path().join("revocations.json"),
        serde_json::to_vec(&revocations).unwrap(),
    )
    .unwrap();
    std::fs::write(
        bundle_dir.path().join("catalog.json.zst"),
        compress_catalog(&catalog).unwrap(),
    )
    .unwrap();
    std::fs::write(
        bundle_dir.path().join("manifests").join("open-arena.json"),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();

    provider
        .set_catalog_source_dir(bundle_dir.path().to_path_buf())
        .await;

    let fetched_bundle = client
        .fetch_catalog_bundle(&provider.share_code())
        .await
        .unwrap();
    assert_eq!(fetched_bundle.transport_used, "iroh_quic");
    assert_eq!(fetched_bundle.source, source);
    assert_eq!(fetched_bundle.revocations, Some(revocations));
    assert_eq!(fetched_bundle.catalog, catalog);
    assert_eq!(
        fetched_bundle.manifests,
        vec![("manifests/open-arena.json".to_string(), manifest)]
    );

    let bin_dir = game_dir.join("bin");
    let assets_dir = game_dir.join("assets").join("textures");
    std::fs::create_dir_all(&bin_dir).unwrap();
    std::fs::create_dir_all(&assets_dir).unwrap();

    let large_payload: Vec<u8> = (0..700_000u32)
        .map(|i| ((i.wrapping_mul(131).wrapping_add(7)) & 0xff) as u8)
        .collect();
    let medium_payload: Vec<u8> = (0..120_000u32)
        .map(|i| ((i.wrapping_mul(53).wrapping_add(3)) & 0xff) as u8)
        .collect();
    let config_payload = br#"{"fullscreen":true,"vsync":true}"#.to_vec();
    let empty_payload = Vec::<u8>::new();

    std::fs::write(bin_dir.join("game.bin"), &large_payload).unwrap();
    std::fs::write(assets_dir.join("atlas.dat"), &medium_payload).unwrap();
    std::fs::write(game_dir.join("config.json"), &config_payload).unwrap();
    std::fs::write(game_dir.join("empty.flag"), &empty_payload).unwrap();

    let mut small_files = Vec::new();
    for idx in 0..8usize {
        let name = format!("chunk_{idx}.txt");
        let content = format!("nested file content number {idx}\n").into_bytes();
        std::fs::write(assets_dir.join(&name), &content).unwrap();
        small_files.push((name, content));
    }

    provider
        .register_shared_game("space-sim".to_string(), "2.1.0".to_string(), game_dir.clone())
        .await;

    std::fs::create_dir_all(dest_dir.path().join("bin")).unwrap();
    std::fs::write(
        dest_dir.path().join("bin").join("game.bin"),
        &large_payload[..100_000],
    )
    .unwrap();
    std::fs::write(dest_dir.path().join("config.json"), &config_payload).unwrap();

    let expected_total: u64 = (large_payload.len()
        + medium_payload.len()
        + config_payload.len()
        + empty_payload.len()
        + small_files.iter().map(|(_, c)| c.len()).sum::<usize>())
        as u64;

    let progress_events = Arc::new(Mutex::new(Vec::<IrohDownloadProgress>::new()));
    let progress_sink = progress_events.clone();
    let cancelled = Arc::new(AtomicBool::new(false));

    let downloaded = client
        .download_game(
            &provider.share_code(),
            "space-sim",
            "2.1.0",
            dest_dir.path(),
            cancelled,
            move |p| {
                if let Ok(mut guard) = progress_sink.lock() {
                    guard.push(p);
                }
            },
        )
        .await
        .unwrap();

    assert_eq!(downloaded, expected_total);
    assert_eq!(
        std::fs::read(dest_dir.path().join("bin").join("game.bin")).unwrap(),
        large_payload
    );
    assert_eq!(
        std::fs::read(dest_dir.path().join("assets").join("textures").join("atlas.dat")).unwrap(),
        medium_payload
    );
    assert_eq!(
        std::fs::read(dest_dir.path().join("config.json")).unwrap(),
        config_payload
    );
    assert_eq!(
        std::fs::read(dest_dir.path().join("empty.flag")).unwrap(),
        empty_payload
    );
    for (name, content) in &small_files {
        assert_eq!(
            std::fs::read(dest_dir.path().join("assets").join("textures").join(name)).unwrap(),
            *content
        );
    }

    {
        let events = progress_events.lock().unwrap();
        assert!(!events.is_empty());
        let last = events.last().unwrap();
        assert_eq!(last.downloaded_bytes, expected_total);
        assert_eq!(last.total_bytes, expected_total);
        assert_eq!(last.completed_files, last.total_files);
        assert_eq!(last.total_files, 12);
    }

    let cancel_flag = Arc::new(AtomicBool::new(true));
    assert!(cancel_flag.load(Ordering::SeqCst));
    let cancel_res = client
        .download_game(
            &provider.share_code(),
            "space-sim",
            "2.1.0",
            dest_dir.path(),
            cancel_flag,
            |_| {},
        )
        .await;
    assert!(matches!(cancel_res, Err(P2pError::Cancelled)));

    provider.unregister_shared_game("space-sim", "2.1.0").await;
    let missing_res = client
        .download_game(
            &provider.share_code(),
            "space-sim",
            "2.1.0",
            dest_dir.path(),
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
        .await;
    assert!(matches!(missing_res, Err(P2pError::Iroh(_))));

    client.shutdown().await;
    provider.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn iroh_delta_update_skips_unchanged_and_overwrites_modified() {
    let provider_dir = TempDir::new().unwrap();
    let dest_dir = TempDir::new().unwrap();

    let assets_src = provider_dir.path().join("assets");
    let assets_dst = dest_dir.path().join("assets");
    std::fs::create_dir_all(&assets_src).unwrap();
    std::fs::create_dir_all(&assets_dst).unwrap();

    let unchanged_large: Vec<u8> = (0..180_000u32)
        .map(|i| ((i.wrapping_mul(73).wrapping_add(11)) & 0xff) as u8)
        .collect();
    let unchanged_cfg = br#"{"quality":"ultra"}"#.to_vec();
    let same_size_old = vec![0x11u8; 4096];
    let same_size_new = vec![0x22u8; 4096];
    let resized_old = b"old-short".to_vec();
    let resized_new = b"new-much-longer-updated-binary-content".to_vec();
    let brand_new = b"brand-new-level-data".to_vec();

    std::fs::write(assets_src.join("textures.pak"), &unchanged_large).unwrap();
    std::fs::write(provider_dir.path().join("config.json"), &unchanged_cfg).unwrap();
    std::fs::write(assets_src.join("shader.bin"), &same_size_new).unwrap();
    std::fs::write(assets_src.join("engine.bin"), &resized_new).unwrap();
    std::fs::write(assets_src.join("dlc.dat"), &brand_new).unwrap();

    std::fs::write(assets_dst.join("textures.pak"), &unchanged_large).unwrap();
    std::fs::write(dest_dir.path().join("config.json"), &unchanged_cfg).unwrap();
    std::fs::write(assets_dst.join("shader.bin"), &same_size_old).unwrap();
    std::fs::write(assets_dst.join("engine.bin"), &resized_old).unwrap();

    let provider = IrohNode::start_local(None).await.unwrap();
    let client = IrohNode::start_local(None).await.unwrap();
    client.add_peer_addr(provider.endpoint_addr());

    provider
        .register_shared_game(
            "delta-game".to_string(),
            "2.0.0".to_string(),
            provider_dir.path().to_path_buf(),
        )
        .await;

    let progress_events = Arc::new(Mutex::new(Vec::<IrohDownloadProgress>::new()));
    let progress_sink = progress_events.clone();

    let summary = client
        .download_game_delta(
            &provider.share_code(),
            "delta-game",
            "2.0.0",
            dest_dir.path(),
            Arc::new(AtomicBool::new(false)),
            move |p| {
                if let Ok(mut guard) = progress_sink.lock() {
                    guard.push(p);
                }
            },
        )
        .await
        .unwrap();

    let expected_saved = (unchanged_large.len() + unchanged_cfg.len()) as u64;
    let expected_downloaded = (same_size_new.len() + resized_new.len() + brand_new.len()) as u64;
    let expected_total = expected_saved + expected_downloaded;

    assert_eq!(summary.skipped_unchanged_files, 2);
    assert_eq!(summary.saved_bytes, expected_saved);
    assert_eq!(summary.downloaded_bytes, expected_downloaded);
    assert_eq!(summary.total_bytes, expected_total);
    assert_eq!(summary.connection_kind, "lan_direct");

    assert_eq!(
        std::fs::read(assets_dst.join("textures.pak")).unwrap(),
        unchanged_large
    );
    assert_eq!(
        std::fs::read(dest_dir.path().join("config.json")).unwrap(),
        unchanged_cfg
    );
    assert_eq!(
        std::fs::read(assets_dst.join("shader.bin")).unwrap(),
        same_size_new
    );
    assert_eq!(
        std::fs::read(assets_dst.join("engine.bin")).unwrap(),
        resized_new
    );
    assert_eq!(
        std::fs::read(assets_dst.join("dlc.dat")).unwrap(),
        brand_new
    );

    {
        let events = progress_events.lock().unwrap();
        assert!(!events.is_empty());
        let last = events.last().unwrap();
        assert_eq!(last.downloaded_bytes, expected_total);
        assert_eq!(last.total_bytes, expected_total);
        assert_eq!(last.skipped_unchanged_files, 2);
        assert_eq!(last.saved_delta_bytes, expected_saved);
        assert_eq!(last.connection_kind, "lan_direct");
    }

    let patched_cfg = br#"{"quality":"medium"}"#.to_vec();
    std::fs::write(provider_dir.path().join("config.json"), &patched_cfg).unwrap();
    provider
        .register_shared_game(
            "delta-game".to_string(),
            "2.0.0".to_string(),
            provider_dir.path().to_path_buf(),
        )
        .await;

    let second_summary = client
        .download_game_delta(
            &provider.share_code(),
            "delta-game",
            "2.0.0",
            dest_dir.path(),
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
        .await
        .unwrap();

    assert_eq!(second_summary.skipped_unchanged_files, 4);
    assert_eq!(second_summary.downloaded_bytes, patched_cfg.len() as u64);
    assert_eq!(
        std::fs::read(dest_dir.path().join("config.json")).unwrap(),
        patched_cfg
    );

    client.shutdown().await;
    provider.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn iroh_app_channel_rpc_roundtrip() {
    let provider = IrohNode::start_local(None).await.unwrap();
    let client = IrohNode::start_local(None).await.unwrap();
    client.add_peer_addr(provider.endpoint_addr());

    let expected_client_id = client.node_id();
    let observed_peer = Arc::new(Mutex::new(String::new()));
    let observed_peer_clone = observed_peer.clone();

    let handler: AppChannelHandler = Arc::new(move |peer_id: String, mut payload: Vec<u8>| {
        let sink = observed_peer_clone.clone();
        Box::pin(async move {
            if let Ok(mut guard) = sink.lock() {
                *guard = peer_id;
            }
            payload.reverse();
            Ok(payload)
        })
    });

    provider
        .register_channel_handler("saves-sync".to_string(), handler)
        .await;

    let err_handler: AppChannelHandler = Arc::new(|_peer_id: String, _payload: Vec<u8>| {
        Box::pin(async move { Err("save conflict detected".to_string()) })
    });
    provider
        .register_channel_handler("failing-channel".to_string(), err_handler)
        .await;

    let input = b"save-snapshot-payload-v1".to_vec();
    let reply = client
        .send_channel_rpc(&provider.share_code(), "saves-sync", input.clone())
        .await
        .unwrap();

    let mut expected = input;
    expected.reverse();
    assert_eq!(reply, expected);
    assert_eq!(*observed_peer.lock().unwrap(), expected_client_id);

    let unknown_res = client
        .send_channel_rpc(&provider.share_code(), "does-not-exist", b"ping".to_vec())
        .await;
    assert!(matches!(unknown_res, Err(P2pError::Iroh(_))));

    let failed_res = client
        .send_channel_rpc(&provider.share_code(), "failing-channel", b"data".to_vec())
        .await;
    assert!(matches!(failed_res, Err(P2pError::Iroh(_))));

    client.shutdown().await;
    provider.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn iroh_bandwidth_throttling_and_active_upload_peers() {
    let provider_dir = TempDir::new().unwrap();
    let dest_dir = TempDir::new().unwrap();

    let payload: Vec<u8> = (0..180_000u32)
        .map(|i| ((i.wrapping_mul(17).wrapping_add(5)) & 0xff) as u8)
        .collect();
    std::fs::write(provider_dir.path().join("blob.bin"), &payload).unwrap();

    let provider = IrohNode::start_local(None).await.unwrap();
    let client = IrohNode::start_local(None).await.unwrap();
    client.add_peer_addr(provider.endpoint_addr());

    provider
        .register_shared_game(
            "throttled-game".to_string(),
            "1.0.0".to_string(),
            provider_dir.path().to_path_buf(),
        )
        .await;

    provider.set_upload_limit_kbps(300);
    client.set_download_limit_kbps(400);
    assert_eq!(provider.upload_limit_kbps(), 300);
    assert_eq!(client.download_limit_kbps(), 400);

    let provider_for_poll = provider.clone();
    let stop_poll = Arc::new(AtomicBool::new(false));
    let stop_poll_clone = stop_poll.clone();
    let observed_uploads = Arc::new(Mutex::new(Vec::<ActiveUploadPeer>::new()));
    let observed_sink = observed_uploads.clone();

    let poll_task = tokio::spawn(async move {
        while !stop_poll_clone.load(Ordering::SeqCst) {
            let peers = provider_for_poll.active_upload_peers().await;
            if !peers.is_empty()
                && let Ok(mut guard) = observed_sink.lock()
            {
                guard.extend(peers);
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    });

    let started = std::time::Instant::now();
    let downloaded = client
        .download_game(
            &provider.share_code(),
            "throttled-game",
            "1.0.0",
            dest_dir.path(),
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
        .await
        .unwrap();
    let elapsed = started.elapsed();

    stop_poll.store(true, Ordering::SeqCst);
    poll_task.await.unwrap();

    assert_eq!(downloaded, payload.len() as u64);
    assert_eq!(
        std::fs::read(dest_dir.path().join("blob.bin")).unwrap(),
        payload
    );
    assert!(elapsed >= Duration::from_millis(300));

    {
        let snapshots = observed_uploads.lock().unwrap();
        assert!(!snapshots.is_empty());
        let sample = snapshots
            .iter()
            .find(|p| p.bytes_sent > 0)
            .unwrap_or(&snapshots[0]);
        assert_eq!(sample.peer_node_id, client.node_id());
        assert_eq!(sample.game_id, "throttled-game");
        assert_eq!(sample.connection_kind, "lan_direct");
        assert!(sample.started_at_unix > 0);
    }

    assert_eq!(
        client.connection_kind_for_peer(&provider.share_code()),
        "lan_direct"
    );
    assert_eq!(
        provider.connection_kind_for_peer(&client.node_id()),
        "lan_direct"
    );

    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(provider.active_upload_peers().await.is_empty());

    provider.set_upload_limit_kbps(0);
    client.set_download_limit_kbps(0);
    assert_eq!(provider.upload_limit_kbps(), 0);
    assert_eq!(client.download_limit_kbps(), 0);

    client.shutdown().await;
    provider.shutdown().await;
}

#[test]
fn catalog_bundle_zstd_encode_decode_roundtrip() {
    let bundle_dir = TempDir::new().unwrap();
    let (source, revocations, catalog, manifest) = sample_bundle_documents(
        "c".repeat(64),
        "https://mirror.example.org".to_string(),
    );

    std::fs::create_dir_all(bundle_dir.path().join("manifests")).unwrap();
    std::fs::write(
        bundle_dir.path().join("source.json"),
        serde_json::to_vec_pretty(&source).unwrap(),
    )
    .unwrap();
    std::fs::write(
        bundle_dir.path().join("revocations.json"),
        serde_json::to_vec_pretty(&revocations).unwrap(),
    )
    .unwrap();
    std::fs::write(
        bundle_dir.path().join("catalog.json.zst"),
        compress_catalog(&catalog).unwrap(),
    )
    .unwrap();
    std::fs::write(
        bundle_dir.path().join("manifests").join("open-arena.json"),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();

    let encoded = encode_catalog_bundle_dir_zstd(bundle_dir.path()).unwrap();
    assert!(!encoded.is_empty());

    let decoded = decode_catalog_bundle_zstd(&encoded, "swarm_gossip").unwrap();
    assert_eq!(decoded.transport_used, "swarm_gossip");
    assert_eq!(decoded.source, source);
    assert_eq!(decoded.revocations, Some(revocations));
    assert_eq!(decoded.catalog, catalog);
    assert_eq!(
        decoded.manifests,
        vec![("manifests/open-arena.json".to_string(), manifest)]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn swarm_failover_user1_deletes_user3_downloads_from_user2() {
    let dir_node1 = TempDir::new().unwrap();
    let dir_node2 = TempDir::new().unwrap();
    let dir_node3 = TempDir::new().unwrap();

    std::fs::create_dir_all(dir_node1.path().join("data").join("levels")).unwrap();
    let file_a = b"peerdeck-swarm-readme-v1".to_vec();
    let file_b: Vec<u8> = (0..131_072u32)
        .map(|i| ((i.wrapping_mul(29).wrapping_add(7)) & 0xff) as u8)
        .collect();
    let file_c: Vec<u8> = (0..65_536u32)
        .map(|i| ((i.wrapping_mul(13).wrapping_add(3)) & 0xff) as u8)
        .collect();
    let file_d = br#"{"mode":"swarm","version":1}"#.to_vec();

    std::fs::write(dir_node1.path().join("README.txt"), &file_a).unwrap();
    std::fs::write(dir_node1.path().join("data").join("engine.pak"), &file_b).unwrap();
    std::fs::write(
        dir_node1.path().join("data").join("levels").join("map01.bin"),
        &file_c,
    )
    .unwrap();
    std::fs::write(dir_node1.path().join("config.json"), &file_d).unwrap();

    let expected_total = (file_a.len() + file_b.len() + file_c.len() + file_d.len()) as u64;

    let node1 = IrohNode::start_local(None).await.unwrap();
    let node2 = IrohNode::start_local(None).await.unwrap();
    let node3 = IrohNode::start_local(None).await.unwrap();

    node2.add_peer_addr(node1.endpoint_addr());
    node3.add_peer_addr(node1.endpoint_addr());
    node3.add_peer_addr(node2.endpoint_addr());

    node1
        .register_shared_game(
            "swarm-game".to_string(),
            "1.0.0".to_string(),
            dir_node1.path().to_path_buf(),
        )
        .await;
    assert!(node1.has_shared_game("swarm-game", "1.0.0").await);

    let dl2 = node2
        .download_game(
            &node1.share_code(),
            "swarm-game",
            "1.0.0",
            dir_node2.path(),
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
        .await
        .unwrap();
    assert_eq!(dl2, expected_total);

    node2
        .register_shared_game(
            "swarm-game".to_string(),
            "1.0.0".to_string(),
            dir_node2.path().to_path_buf(),
        )
        .await;
    assert!(node2.has_shared_game("swarm-game", "1.0.0").await);

    node1.unregister_shared_game("swarm-game", "1.0.0").await;
    assert!(!node1.has_shared_game("swarm-game", "1.0.0").await);

    let progress_events = Arc::new(Mutex::new(Vec::<IrohDownloadProgress>::new()));
    let progress_sink = progress_events.clone();

    let summary = node3
        .download_game_from_swarm(
            &[node1.node_id(), node2.node_id()],
            "swarm-game",
            "1.0.0",
            dir_node3.path(),
            false,
            Arc::new(AtomicBool::new(false)),
            move |prog| {
                if let Ok(mut guard) = progress_sink.lock() {
                    guard.push(prog);
                }
            },
        )
        .await
        .unwrap();

    assert_eq!(summary.total_bytes, expected_total);
    assert_eq!(summary.downloaded_bytes, expected_total);
    assert_eq!(summary.skipped_unchanged_files, 0);
    assert_eq!(summary.saved_bytes, 0);
    assert!(summary.used_peers.contains(&node2.node_id()));
    assert!(!summary.used_peers.contains(&node1.node_id()));

    assert_eq!(
        std::fs::read(dir_node3.path().join("README.txt")).unwrap(),
        file_a
    );
    assert_eq!(
        std::fs::read(dir_node3.path().join("data").join("engine.pak")).unwrap(),
        file_b
    );
    assert_eq!(
        std::fs::read(
            dir_node3
                .path()
                .join("data")
                .join("levels")
                .join("map01.bin")
        )
        .unwrap(),
        file_c
    );
    assert_eq!(
        std::fs::read(dir_node3.path().join("config.json")).unwrap(),
        file_d
    );

    {
        let events = progress_events.lock().unwrap();
        assert!(!events.is_empty());
        assert!(events.iter().any(|e| e.active_peers >= 1));
    }

    node3.shutdown().await;
    node2.shutdown().await;
    node1.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn swarm_failover_user1_offline_shutdown_user3_downloads_from_user2() {
    let dir_node1 = TempDir::new().unwrap();
    let dir_node2 = TempDir::new().unwrap();
    let dir_node3 = TempDir::new().unwrap();

    std::fs::create_dir_all(dir_node1.path().join("assets")).unwrap();
    let file_a = b"offline-failover-header".to_vec();
    let file_b: Vec<u8> = (0..98_304u32)
        .map(|i| ((i.wrapping_mul(41).wrapping_add(11)) & 0xff) as u8)
        .collect();
    std::fs::write(dir_node1.path().join("manifest.txt"), &file_a).unwrap();
    std::fs::write(dir_node1.path().join("assets").join("pack.dat"), &file_b).unwrap();

    let expected_total = (file_a.len() + file_b.len()) as u64;

    let node1 = IrohNode::start_local(None).await.unwrap();
    let node2 = IrohNode::start_local(None).await.unwrap();
    let node3 = IrohNode::start_local(None).await.unwrap();

    let node1_id = node1.node_id();
    let node2_id = node2.node_id();

    node2.add_peer_addr(node1.endpoint_addr());
    node3.add_peer_addr(node1.endpoint_addr());
    node3.add_peer_addr(node2.endpoint_addr());

    node1
        .register_shared_game(
            "offline-game".to_string(),
            "2.0.0".to_string(),
            dir_node1.path().to_path_buf(),
        )
        .await;

    node2
        .download_game(
            &node1.share_code(),
            "offline-game",
            "2.0.0",
            dir_node2.path(),
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
        .await
        .unwrap();

    node2
        .register_shared_game(
            "offline-game".to_string(),
            "2.0.0".to_string(),
            dir_node2.path().to_path_buf(),
        )
        .await;

    node1.shutdown().await;

    let summary = node3
        .download_game_from_swarm(
            &[node1_id.clone(), node2_id.clone()],
            "offline-game",
            "2.0.0",
            dir_node3.path(),
            true,
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
        .await
        .unwrap();

    assert_eq!(summary.total_bytes, expected_total);
    assert_eq!(summary.downloaded_bytes, expected_total);
    assert!(summary.used_peers.contains(&node2_id));
    assert!(!summary.used_peers.contains(&node1_id));
    assert_eq!(
        std::fs::read(dir_node3.path().join("manifest.txt")).unwrap(),
        file_a
    );
    assert_eq!(
        std::fs::read(dir_node3.path().join("assets").join("pack.dat")).unwrap(),
        file_b
    );

    let rep_dir = dir_node2.path().to_path_buf();
    node2
        .register_replicated_source(
            "src-rep".to_string(),
            Some(node1_id.clone()),
            rep_dir.clone(),
        )
        .await;
    assert_eq!(
        node2.get_replicated_source_dir(Some("src-rep"), None).await,
        Some(rep_dir.clone())
    );
    assert_eq!(
        node2.get_replicated_source_dir(None, Some(&node1_id)).await,
        Some(rep_dir)
    );
    node2.unregister_replicated_source("src-rep").await;
    assert!(
        node2
            .get_replicated_source_dir(Some("src-rep"), Some(&node1_id))
            .await
            .is_none()
    );

    node3.shutdown().await;
    node2.shutdown().await;
}
