use anyhow::{Context, Result, anyhow, bail};
use chrono::{Duration, Utc};
use opendepot_p2p::{DhtBep44Client, compress_catalog, create_torrent_from_path, decompress_catalog};
use opendepot_spec::{
    AttestationPayload, CatalogDocument, CatalogEntry, CatalogPayload, CheckRecord, CriticalFile,
    CuratorKey, DEFAULT_DHT_SALT, DhtBep44Config, DhtCatalogPointer, DistributionInfo, ExternalIds,
    GameMetadata, LaunchConfig, ManifestDocument, ManifestPayload, QuorumPolicy, RevocationList,
    RevocationPayload, RevokedRelease, RootKey, SCHEMA_VERSION, SourceDocument, SourcePayload,
    TransportsConfig, TrustStatus, TrustSummary, validate_safe_relative_path,
};
use opendepot_trust::{
    ALGORITHM_ED25519, create_attestation, evaluate_manifest, sha256_bytes, sha256_file,
    sign_catalog, sign_revocations, sign_source, verify_catalog, verify_revocations, verify_source,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::cli::{
    CatalogBuildArgs, KeygenArgs, PackArgs, PublishDhtArgs, RevokeArgs, SignArgs, SourceInitArgs,
    VerifyArgs,
};
use crate::fs_util::{
    collect_manifest_paths, read_json_file, relative_posix_path, write_json_pretty,
};
use crate::keys::{generate_keypair_files, load_private_key, load_public_key};

pub fn cmd_keygen(args: KeygenArgs) -> Result<()> {
    let (priv_path, pub_path, pub_doc) =
        generate_keypair_files(&args.id, args.role, args.label, &args.out)?;
    println!("key_id={}", pub_doc.key_id);
    println!("role={}", pub_doc.role);
    println!("public_key={}", pub_doc.public_key);
    println!("private_key_file={}", priv_path.display());
    println!("public_key_file={}", pub_path.display());
    Ok(())
}

pub fn cmd_source_init(args: SourceInitArgs) -> Result<()> {
    if args.quorum == 0 {
        bail!("quorum must be at least 1");
    }
    if args.curator_keys.is_empty() {
        bail!("at least one curator public key is required");
    }
    if args.quorum > args.curator_keys.len() {
        bail!(
            "quorum {} exceeds curator key count {}",
            args.quorum,
            args.curator_keys.len()
        );
    }

    let (root_file, root_sk) = load_private_key(&args.root_key)?;
    let mut curator_keys = Vec::with_capacity(args.curator_keys.len());
    for key_path in &args.curator_keys {
        let pub_file = load_public_key(key_path)?;
        curator_keys.push(CuratorKey {
            key_id: pub_file.key_id.clone(),
            label: pub_file.display_label(),
            algorithm: pub_file.algorithm,
            public_key: pub_file.public_key,
        });
    }

    let dht_bep44 = match &args.dht_key {
        Some(path) => {
            let dht_pub = load_public_key(path)?;
            Some(DhtBep44Config {
                public_key: dht_pub.public_key,
                salt: DEFAULT_DHT_SALT.to_string(),
            })
        }
        None => None,
    };

    let now = Utc::now();
    let expires_at = now + Duration::days(args.valid_days.max(1));

    let source_payload = SourcePayload {
        schema_version: SCHEMA_VERSION,
        source_id: args.id.clone(),
        name: args.name,
        description: args.description,
        seq: 1,
        expires_at,
        quorum: QuorumPolicy {
            manifest_required: args.quorum,
            revocation_required: 1,
            catalog_required: 1,
        },
        root_keys: vec![RootKey {
            key_id: root_file.key_id.clone(),
            algorithm: ALGORITHM_ED25519.to_string(),
            public_key: root_file.public_key.clone(),
        }],
        curator_keys,
        transports: TransportsConfig {
            https_mirrors: args.mirrors,
            dht_bep44,
            iroh_node_id: None,
        },
    };

    let source_doc = sign_source(source_payload, &root_file.key_id, &root_sk)?;
    verify_source(&source_doc, None, None, now)?;

    let rev_payload = RevocationPayload {
        schema_version: SCHEMA_VERSION,
        source_id: args.id,
        seq: 1,
        expires_at,
        revoked_releases: Vec::new(),
        revoked_keys: Vec::new(),
    };
    let rev_doc = sign_revocations(rev_payload, &root_file.key_id, &root_sk)?;
    verify_revocations(&source_doc, &rev_doc, None, now)?;

    fs::create_dir_all(args.dir.join("manifests"))?;
    fs::create_dir_all(args.dir.join("torrents"))?;

    let source_path = args.dir.join("source.json");
    let revocations_path = args.dir.join("revocations.json");
    write_json_pretty(&source_path, &source_doc)?;
    write_json_pretty(&revocations_path, &rev_doc)?;

    println!("initialized_source={}", source_doc.payload.source_id);
    println!("source_file={}", source_path.display());
    println!("revocations_file={}", revocations_path.display());
    Ok(())
}

pub async fn cmd_pack(args: PackArgs) -> Result<()> {
    let source_path = args.out_source.join("source.json");
    let source: SourceDocument = read_json_file(&source_path)?;

    validate_safe_path_segment("game_id", &args.game_id)?;
    validate_safe_path_segment("version", &args.version)?;
    validate_safe_path_segment("platform", &args.platform)?;
    validate_safe_relative_path(&args.executable)?;
    validate_safe_relative_path(&args.working_dir)?;

    let input_canonical = fs::canonicalize(&args.input)
        .with_context(|| format!("input path not found: {}", args.input.display()))?;

    let mut critical_rel_paths = BTreeSet::new();
    critical_rel_paths.insert(args.executable.clone());
    for extra in &args.critical_files {
        validate_safe_relative_path(extra)?;
        critical_rel_paths.insert(extra.clone());
    }

    let mut critical_files = Vec::with_capacity(critical_rel_paths.len());
    for rel in critical_rel_paths {
        let candidate = input_canonical.join(&rel);
        let canonical = fs::canonicalize(&candidate)
            .with_context(|| format!("critical file not found: {}", candidate.display()))?;
        if !canonical.starts_with(&input_canonical) || !canonical.is_file() {
            bail!("critical file escapes input directory or is not a file: {rel}");
        }
        let digest = sha256_file(&canonical)?;
        critical_files.push(CriticalFile {
            path: rel,
            sha256: digest,
        });
    }

    let torrent_stem = format!("{}-{}-{}", args.game_id, args.version, args.platform);
    let created = create_torrent_from_path(&input_canonical, Some(&torrent_stem), &args.web_seeds)
        .await
        .context("failed to create game torrent")?;

    let torrent_filename = format!("{torrent_stem}.torrent");
    let torrent_rel = format!("torrents/{torrent_filename}");
    let torrent_path = args.out_source.join(&torrent_rel);
    if let Some(parent) = torrent_path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&torrent_path, &created.torrent_bytes)
        .with_context(|| format!("failed to write {}", torrent_path.display()))?;

    let manifest = ManifestDocument {
        payload: ManifestPayload {
            schema_version: SCHEMA_VERSION,
            source_id: source.payload.source_id,
            game_id: args.game_id.clone(),
            title: args.title,
            version: args.version.clone(),
            platform: args.platform,
            release_date: Utc::now(),
            metadata: GameMetadata {
                summary: args.summary,
                genres: args.genres,
                license: args.license,
                external_ids: ExternalIds::default(),
                cover_url: args.cover_url,
                hero_url: None,
                logo_url: None,
            },
            distribution: DistributionInfo {
                protocol: "bittorrent".to_string(),
                infohash_v1: Some(created.infohash_v1.clone()),
                infohash_v2: None,
                torrent_url: Some(torrent_rel),
                magnet_uri: Some(created.magnet_uri.clone()),
                iroh_node_id: None,
                web_seeds: args.web_seeds,
                total_size_bytes: created.total_size_bytes,
                critical_files,
                files_manifest: Vec::new(),
            },
            launch: LaunchConfig {
                executable: args.executable,
                args: Vec::new(),
                working_dir: args.working_dir,
                env: BTreeMap::new(),
                prerequisites: Vec::new(),
                linux_compat: None,
                save_paths: Vec::new(),
            },
            mods: Vec::new(),
        },
        attestations: Vec::new(),
    };
    manifest.validate_structure()?;

    let manifest_path = args
        .out_source
        .join("manifests")
        .join(&args.game_id)
        .join(format!("{}.json", args.version));
    write_json_pretty(&manifest_path, &manifest)?;

    println!("manifest_file={}", manifest_path.display());
    println!("torrent_file={}", torrent_path.display());
    println!("infohash_v1={}", created.infohash_v1);
    println!("total_size_bytes={}", created.total_size_bytes);
    Ok(())
}

pub fn cmd_sign(args: SignArgs) -> Result<()> {
    let mut manifest: ManifestDocument = read_json_file(&args.manifest)?;
    manifest.validate_structure()?;

    let (curator_file, curator_sk) = load_private_key(&args.curator_key)?;
    let attestation_payload = AttestationPayload {
        key_id: curator_file.key_id.clone(),
        checked_at: Utc::now(),
        checks: vec![CheckRecord {
            tool: args.tool,
            version: args.tool_version,
            result: args.result,
        }],
        notes: args.notes,
    };

    let attestation = create_attestation(&manifest.payload, attestation_payload, &curator_sk)?;
    manifest
        .attestations
        .retain(|existing| existing.payload.key_id != curator_file.key_id);
    manifest.attestations.push(attestation);

    write_json_pretty(&args.manifest, &manifest)?;
    println!("signed_manifest={}", args.manifest.display());
    println!("curator_key_id={}", curator_file.key_id);
    println!("total_attestations={}", manifest.attestations.len());
    Ok(())
}

pub fn cmd_revoke(args: RevokeArgs) -> Result<()> {
    let source_path = args.source_dir.join("source.json");
    let source: SourceDocument = read_json_file(&source_path)?;
    let (signer_file, signer_sk) = load_private_key(&args.curator_key)?;

    let revocations_path = args.source_dir.join("revocations.json");
    let mut existing = if revocations_path.exists() {
        let current: RevocationList = read_json_file(&revocations_path)?;
        current.payload
    } else {
        RevocationPayload {
            schema_version: SCHEMA_VERSION,
            source_id: source.payload.source_id.clone(),
            seq: 0,
            expires_at: Utc::now(),
            revoked_releases: Vec::new(),
            revoked_keys: Vec::new(),
        }
    };

    let now = Utc::now();
    existing.schema_version = SCHEMA_VERSION;
    existing.source_id = source.payload.source_id.clone();
    existing.seq = existing.seq.saturating_add(1);
    existing.expires_at = now + Duration::days(args.valid_days.max(1));
    existing.revoked_releases.push(RevokedRelease {
        game_id: args.game_id,
        version: args.version,
        platform: args.platform,
        reason: args.reason,
        revoked_at: now,
    });

    let signed = sign_revocations(existing, &signer_file.key_id, &signer_sk)?;
    verify_revocations(&source, &signed, None, now)?;
    write_json_pretty(&revocations_path, &signed)?;

    println!("revocations_file={}", revocations_path.display());
    println!("revocations_seq={}", signed.payload.seq);
    println!("revoked_releases={}", signed.payload.revoked_releases.len());
    Ok(())
}

pub async fn cmd_catalog_build(args: CatalogBuildArgs) -> Result<()> {
    let now = Utc::now();
    let source_path = args.source_dir.join("source.json");
    let source_bytes = fs::read(&source_path)
        .with_context(|| format!("failed to read {}", source_path.display()))?;
    let source: SourceDocument = serde_json::from_slice(&source_bytes)
        .with_context(|| format!("invalid JSON in {}", source_path.display()))?;
    verify_source(&source, None, None, now)?;

    let revocations_path = args.source_dir.join("revocations.json");
    let revocations = if revocations_path.exists() {
        let rev: RevocationList = read_json_file(&revocations_path)?;
        verify_revocations(&source, &rev, None, now)?;
        Some(rev)
    } else {
        None
    };

    let (curator_file, curator_sk) = load_private_key(&args.curator_key)?;

    let prev_catalog_path = args.source_dir.join("catalog.json");
    let next_seq = if prev_catalog_path.exists() {
        let prev: CatalogDocument = read_json_file(&prev_catalog_path)?;
        prev.payload.seq.saturating_add(1)
    } else {
        1
    };

    let manifest_paths = collect_manifest_paths(&args.source_dir)?;
    let mut entries = Vec::with_capacity(manifest_paths.len());

    for path in &manifest_paths {
        let raw_bytes =
            fs::read(path).with_context(|| format!("failed to read {}", path.display()))?;
        let manifest_sha256 = sha256_bytes(&raw_bytes);
        let manifest: ManifestDocument = serde_json::from_slice(&raw_bytes)
            .with_context(|| format!("invalid manifest JSON in {}", path.display()))?;
        manifest.validate_structure()?;

        let report = evaluate_manifest(&source, &manifest, revocations.as_ref(), now);
        let trust_summary = match report.status {
            TrustStatus::Verified => TrustSummary {
                quorum_met: true,
                valid_attestations: report.valid_curators.len(),
                required_attestations: report.required_quorum,
                revoked: false,
                curators: report.valid_curators,
            },
            TrustStatus::Revoked => TrustSummary {
                quorum_met: false,
                valid_attestations: 0,
                required_attestations: report.required_quorum,
                revoked: true,
                curators: Vec::new(),
            },
            other => {
                bail!(
                    "manifest {} failed trust evaluation ({:?}): {}",
                    path.display(),
                    other,
                    report.warnings.join("; ")
                );
            }
        };

        let manifest_rel = relative_posix_path(&args.source_dir, path)?;
        entries.push(CatalogEntry {
            game_id: manifest.payload.game_id,
            title: manifest.payload.title,
            version: manifest.payload.version,
            platform: manifest.payload.platform,
            summary: manifest.payload.metadata.summary,
            genres: manifest.payload.metadata.genres,
            license: manifest.payload.metadata.license,
            cover_url: manifest.payload.metadata.cover_url,
            hero_url: manifest.payload.metadata.hero_url,
            total_size_bytes: manifest.payload.distribution.total_size_bytes,
            manifest_path: manifest_rel,
            manifest_sha256,
            trust_summary,
        });
    }

    let catalog_payload = CatalogPayload {
        schema_version: SCHEMA_VERSION,
        source_id: source.payload.source_id.clone(),
        seq: next_seq,
        expires_at: now + Duration::days(args.valid_days.max(1)),
        entries,
    };

    let catalog_doc = sign_catalog(catalog_payload, &curator_file.key_id, &curator_sk)?;
    verify_catalog(&source, &catalog_doc, revocations.as_ref(), None, now)?;

    let catalog_json_path = args.source_dir.join("catalog.json");
    let catalog_zst_path = args.source_dir.join("catalog.json.zst");
    write_json_pretty(&catalog_json_path, &catalog_doc)?;

    let compressed = compress_catalog(&catalog_doc)?;
    fs::write(&catalog_zst_path, &compressed)
        .with_context(|| format!("failed to write {}", catalog_zst_path.display()))?;

    let bundle_staging = tempfile::tempdir().context("failed to create bundle staging dir")?;
    stage_catalog_bundle(&args.source_dir, bundle_staging.path())?;

    let bundle_name = format!(
        "{}-catalog-seq-{}",
        source.payload.source_id, catalog_doc.payload.seq
    );
    let created_bundle = create_torrent_from_path(bundle_staging.path(), Some(&bundle_name), &[])
        .await
        .context("failed to build catalog bundle torrent")?;

    let bundle_torrent_path = args
        .out_bundle_torrent
        .unwrap_or_else(|| args.source_dir.join("torrents").join("catalog-bundle.torrent"));
    if let Some(parent) = bundle_torrent_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    fs::write(&bundle_torrent_path, &created_bundle.torrent_bytes)
        .with_context(|| format!("failed to write {}", bundle_torrent_path.display()))?;

    let pointer = DhtCatalogPointer {
        v: SCHEMA_VERSION,
        seq: catalog_doc.payload.seq,
        ih: created_bundle.infohash_v1.clone(),
        src_sha: sha256_bytes(&source_bytes),
        peers: Vec::new(),
    };

    println!("catalog_seq={}", catalog_doc.payload.seq);
    println!("entries={}", catalog_doc.payload.entries.len());
    println!("catalog_file={}", catalog_json_path.display());
    println!("catalog_zst_file={}", catalog_zst_path.display());
    println!("bundle_torrent_file={}", bundle_torrent_path.display());
    println!("infohash_v1={}", created_bundle.infohash_v1);
    println!("{}", serde_json::to_string_pretty(&pointer)?);
    Ok(())
}

pub async fn cmd_publish_dht(args: PublishDhtArgs) -> Result<()> {
    let ih = args.bundle_infohash.trim().to_ascii_lowercase();
    if ih.len() != 40 || !ih.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("invalid 40-char hex bundle infohash: {}", args.bundle_infohash);
    }

    let source_path = args.source_dir.join("source.json");
    let source_bytes = fs::read(&source_path)
        .with_context(|| format!("failed to read {}", source_path.display()))?;
    let source: SourceDocument = serde_json::from_slice(&source_bytes)?;

    let catalog = load_catalog_from_source_dir(&args.source_dir)?;
    let (dht_file, dht_sk) = load_private_key(&args.dht_key)?;

    let salt = source
        .payload
        .transports
        .dht_bep44
        .as_ref()
        .map(|cfg| cfg.salt.clone())
        .unwrap_or_else(|| DEFAULT_DHT_SALT.to_string());

    let pointer = DhtCatalogPointer {
        v: SCHEMA_VERSION,
        seq: catalog.payload.seq,
        ih,
        src_sha: sha256_bytes(&source_bytes),
        peers: Vec::new(),
    };

    let bootstrap = args.bootstrap;
    let pointer_for_dht = pointer.clone();
    let salt_for_dht = salt.clone();
    tokio::task::spawn_blocking(move || -> Result<()> {
        let client = if bootstrap.is_empty() {
            DhtBep44Client::new_public()?
        } else {
            DhtBep44Client::new_with_bootstrap(bootstrap)?
        };
        client.publish_catalog_pointer(&dht_sk, &salt_for_dht, &pointer_for_dht)?;
        Ok(())
    })
    .await
    .map_err(|e| anyhow!("dht task panicked: {e}"))??;

    println!("dht_public_key={}", dht_file.public_key);
    println!("dht_salt={salt}");
    println!("{}", serde_json::to_string_pretty(&pointer)?);
    Ok(())
}

pub fn cmd_verify(args: VerifyArgs) -> Result<()> {
    let now = Utc::now();
    let mut errors = Vec::new();

    let source_path = args.source_dir.join("source.json");
    let source: SourceDocument = read_json_file(&source_path)?;
    if let Err(err) = verify_source(&source, None, None, now) {
        errors.push(format!("source.json verification failed: {err}"));
    }

    let revocations_path = args.source_dir.join("revocations.json");
    let revocations = if revocations_path.exists() {
        match read_json_file::<RevocationList>(&revocations_path) {
            Ok(rev) => {
                if let Err(err) = verify_revocations(&source, &rev, None, now) {
                    errors.push(format!("revocations.json verification failed: {err}"));
                }
                Some(rev)
            }
            Err(err) => {
                errors.push(format!("revocations.json parse failed: {err}"));
                None
            }
        }
    } else {
        None
    };

    let catalog_zst_path = args.source_dir.join("catalog.json.zst");
    let catalog_json_path = args.source_dir.join("catalog.json");
    let catalog = if catalog_zst_path.exists() {
        match fs::read(&catalog_zst_path)
            .context("failed to read catalog.json.zst")
            .and_then(|bytes| decompress_catalog(&bytes).map_err(Into::into))
        {
            Ok(doc) => {
                if catalog_json_path.exists() {
                    match read_json_file::<CatalogDocument>(&catalog_json_path) {
                        Ok(plain) if plain != doc => {
                            errors.push(
                                "catalog.json does not match decompressed catalog.json.zst"
                                    .to_string(),
                            );
                        }
                        Err(err) => errors.push(format!("catalog.json parse failed: {err}")),
                        Ok(_) => {}
                    }
                }
                Some(doc)
            }
            Err(err) => {
                errors.push(format!("catalog.json.zst load failed: {err}"));
                None
            }
        }
    } else if catalog_json_path.exists() {
        match read_json_file::<CatalogDocument>(&catalog_json_path) {
            Ok(doc) => Some(doc),
            Err(err) => {
                errors.push(format!("catalog.json parse failed: {err}"));
                None
            }
        }
    } else {
        errors.push("missing catalog.json.zst and catalog.json".to_string());
        None
    };

    if let Some(ref cat) = catalog
        && let Err(err) = verify_catalog(&source, cat, revocations.as_ref(), None, now)
    {
        errors.push(format!("catalog signature verification failed: {err}"));
    }

    let manifest_paths = collect_manifest_paths(&args.source_dir)?;
    let mut verified_manifests: BTreeMap<String, (String, ManifestDocument, TrustSummary)> =
        BTreeMap::new();

    for path in &manifest_paths {
        let rel = match relative_posix_path(&args.source_dir, path) {
            Ok(p) => p,
            Err(err) => {
                errors.push(err.to_string());
                continue;
            }
        };
        let raw_bytes = match fs::read(path) {
            Ok(b) => b,
            Err(err) => {
                errors.push(format!("failed to read {rel}: {err}"));
                continue;
            }
        };
        let file_sha = sha256_bytes(&raw_bytes);
        let manifest: ManifestDocument = match serde_json::from_slice(&raw_bytes) {
            Ok(m) => m,
            Err(err) => {
                errors.push(format!("invalid JSON in {rel}: {err}"));
                continue;
            }
        };
        if let Err(err) = manifest.validate_structure() {
            errors.push(format!("manifest structure error in {rel}: {err}"));
            continue;
        }
        if let Some(ref torrent_url) = manifest.payload.distribution.torrent_url
            && !torrent_url.starts_with("http://")
            && !torrent_url.starts_with("https://")
        {
            if let Err(err) = validate_safe_relative_path(torrent_url) {
                errors.push(format!("unsafe torrent_url in {rel}: {err}"));
            } else if !args.source_dir.join(torrent_url).is_file() {
                errors.push(format!(
                    "missing torrent file {torrent_url} referenced by {rel}"
                ));
            }
        }

        let report = evaluate_manifest(&source, &manifest, revocations.as_ref(), now);
        let summary = match report.status {
            TrustStatus::Verified => TrustSummary {
                quorum_met: true,
                valid_attestations: report.valid_curators.len(),
                required_attestations: report.required_quorum,
                revoked: false,
                curators: report.valid_curators,
            },
            TrustStatus::Revoked => TrustSummary {
                quorum_met: false,
                valid_attestations: 0,
                required_attestations: report.required_quorum,
                revoked: true,
                curators: Vec::new(),
            },
            other => {
                errors.push(format!(
                    "manifest {rel} failed trust verification ({other:?}): {}",
                    report.warnings.join("; ")
                ));
                continue;
            }
        };
        verified_manifests.insert(rel, (file_sha, manifest, summary));
    }

    if let Some(ref cat) = catalog {
        for entry in &cat.payload.entries {
            if let Err(err) = validate_safe_relative_path(&entry.manifest_path) {
                errors.push(format!(
                    "unsafe manifest_path {} in catalog: {err}",
                    entry.manifest_path
                ));
                continue;
            }
            match verified_manifests.get(&entry.manifest_path) {
                None => {
                    errors.push(format!(
                        "catalog references missing or invalid manifest {}",
                        entry.manifest_path
                    ));
                }
                Some((actual_sha, manifest, expected_summary)) => {
                    if !actual_sha.eq_ignore_ascii_case(&entry.manifest_sha256) {
                        errors.push(format!(
                            "manifest_sha256 mismatch for {}: catalog={}, actual={}",
                            entry.manifest_path, entry.manifest_sha256, actual_sha
                        ));
                    }
                    if entry.game_id != manifest.payload.game_id
                        || entry.version != manifest.payload.version
                        || entry.platform != manifest.payload.platform
                    {
                        errors.push(format!(
                            "catalog metadata mismatch for {}",
                            entry.manifest_path
                        ));
                    }
                    if entry.trust_summary.revoked != expected_summary.revoked
                        || entry.trust_summary.quorum_met != expected_summary.quorum_met
                        || entry.trust_summary.valid_attestations
                            != expected_summary.valid_attestations
                    {
                        errors.push(format!(
                            "catalog trust_summary mismatch for {}",
                            entry.manifest_path
                        ));
                    }
                }
            }
        }
    }

    if !errors.is_empty() {
        for err in &errors {
            eprintln!("error: {err}");
        }
        bail!("source verification failed with {} error(s)", errors.len());
    }

    println!("status=ok");
    println!("source_id={}", source.payload.source_id);
    println!("manifests_verified={}", verified_manifests.len());
    if let Some(cat) = catalog {
        println!("catalog_seq={}", cat.payload.seq);
        println!("catalog_entries={}", cat.payload.entries.len());
    }
    Ok(())
}

fn load_catalog_from_source_dir(source_dir: &Path) -> Result<CatalogDocument> {
    let zst_path = source_dir.join("catalog.json.zst");
    if zst_path.exists() {
        let bytes =
            fs::read(&zst_path).with_context(|| format!("failed to read {}", zst_path.display()))?;
        return Ok(decompress_catalog(&bytes)?);
    }
    let json_path = source_dir.join("catalog.json");
    read_json_file(&json_path)
}

fn validate_safe_path_segment(field: &str, value: &str) -> Result<()> {
    if value.is_empty()
        || value.len() > 128
        || value.trim() != value
        || value == "."
        || value == ".."
        || value.contains("..")
        || value.ends_with('.')
        || value.chars().any(|ch| {
            ch.is_control()
                || matches!(
                    ch,
                    '/' | '\\' | '\0' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
                )
        })
    {
        bail!("invalid {field} path segment: {value}");
    }
    validate_safe_relative_path(value)
        .with_context(|| format!("invalid {field} path segment: {value}"))?;
    Ok(())
}

fn stage_catalog_bundle(source_dir: &Path, dst: &Path) -> Result<()> {
    for filename in [
        "source.json",
        "revocations.json",
        "catalog.json",
        "catalog.json.zst",
    ] {
        let src_file = source_dir.join(filename);
        if fs::symlink_metadata(&src_file).is_ok_and(|m| m.file_type().is_file()) {
            fs::copy(&src_file, dst.join(filename)).with_context(|| {
                format!("failed to copy {} to staging dir", src_file.display())
            })?;
        }
    }

    let manifests_src = source_dir.join("manifests");
    if fs::symlink_metadata(&manifests_src).is_ok_and(|m| m.file_type().is_dir()) {
        copy_dir_recursive(&manifests_src, &dst.join("manifests"))?;
    }
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst)?;
    let mut entries: Vec<PathBuf> = fs::read_dir(src)?
        .map(|res| res.map(|e| e.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    entries.sort();

    for path in entries {
        let meta = fs::symlink_metadata(&path)?;
        let file_type = meta.file_type();
        if file_type.is_symlink() {
            continue;
        }
        let name = path
            .file_name()
            .ok_or_else(|| anyhow!("missing filename for {}", path.display()))?;
        let target = dst.join(name);
        if file_type.is_dir() {
            copy_dir_recursive(&path, &target)?;
        } else if file_type.is_file() {
            fs::copy(&path, &target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_traversal_in_pack_path_segments() {
        assert!(validate_safe_path_segment("game_id", "tiny-sim").is_ok());
        assert!(validate_safe_path_segment("version", "1.0.0").is_ok());
        assert!(validate_safe_path_segment("platform", "linux-x86_64").is_ok());
        assert!(validate_safe_path_segment("game_id", "../escape").is_err());
        assert!(validate_safe_path_segment("version", "1.0/../../evil").is_err());
        assert!(validate_safe_path_segment("game_id", "bad\\name").is_err());
        assert!(validate_safe_path_segment("game_id", "").is_err());
        assert!(validate_safe_path_segment("game_id", "..").is_err());
    }
}
