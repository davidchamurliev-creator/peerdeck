use anyhow::{Context, Result, anyhow, bail};
use chrono::Utc;
use opendepot_p2p::{ContentEngine, DhtBep44Client, HybridCatalogSync, RqbitEngine};
use opendepot_runner::{launch_and_track_playtime, verify_installed_files};
use opendepot_spec::{
    DEFAULT_DHT_SALT, DhtBep44Config, ManifestDocument, TrustStatus, TrustSummary,
};
use opendepot_store::{DownloadRecord, InstalledGameRecord, SourceSyncState, Store};
use opendepot_trust::{
    evaluate_manifest, verify_catalog, verify_revocations, verify_source,
};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::Path;

use crate::cli::{ClientDownloadArgs, ClientLaunchArgs, ClientSearchArgs, ClientSyncArgs};
use crate::fs_util::directory_total_size;

pub async fn cmd_client_sync(args: ClientSyncArgs) -> Result<()> {
    if args.mirrors.is_empty() && args.dht_pubkey.is_none() {
        bail!("provide at least one --mirror or --dht-pubkey");
    }

    let store = Store::open(&args.db)
        .with_context(|| format!("failed to open store {}", args.db.display()))?;
    let initial_peers = parse_socket_addrs(&args.peers)?;

    let dht_config = args.dht_pubkey.map(|public_key| DhtBep44Config {
        public_key,
        salt: DEFAULT_DHT_SALT.to_string(),
    });

    let needs_dht_p2p = dht_config.is_some();
    let dht_client = if needs_dht_p2p {
        Some(
            tokio::task::spawn_blocking(DhtBep44Client::new_public)
                .await
                .map_err(|e| anyhow!("dht client init task failed: {e}"))??,
        )
    } else {
        None
    };

    let p2p_engine = if needs_dht_p2p {
        let enable_dht = initial_peers.is_empty();
        Some(RqbitEngine::new(args.cache_dir.clone(), enable_dht, None).await?)
    } else {
        None
    };

    let bundle_result = HybridCatalogSync::sync_source(
        &args.mirrors,
        dht_client.as_ref(),
        dht_config.as_ref(),
        p2p_engine.as_ref(),
        &args.cache_dir,
        &initial_peers,
        args.prefer_dht,
    )
    .await;

    if let Some(ref engine) = p2p_engine {
        engine.stop().await;
    }

    let bundle = bundle_result.context("failed to sync source bundle")?;
    let now = Utc::now();
    let source_id = bundle.source.payload.source_id.clone();

    let existing_source = store.get_source(&source_id)?;
    let pinned_roots: Option<Vec<String>> = existing_source.as_ref().map(|existing| {
        existing
            .document
            .payload
            .root_keys
            .iter()
            .map(|k| k.public_key.clone())
            .collect()
    });
    let min_source_seq = existing_source
        .as_ref()
        .map(|existing| existing.sync_state.max_source_seq);
    let min_catalog_seq = existing_source
        .as_ref()
        .map(|existing| existing.sync_state.max_catalog_seq);
    let min_revocation_seq = existing_source
        .as_ref()
        .map(|existing| existing.sync_state.max_revocation_seq);

    verify_source(
        &bundle.source,
        pinned_roots.as_deref(),
        min_source_seq,
        now,
    )
    .context("source.json verification failed")?;

    if let Some(ref revocations) = bundle.revocations {
        verify_revocations(&bundle.source, revocations, min_revocation_seq, now)
            .context("revocations.json verification failed")?;
    }

    verify_catalog(
        &bundle.source,
        &bundle.catalog,
        bundle.revocations.as_ref(),
        min_catalog_seq,
        now,
    )
    .context("catalog verification failed")?;

    let mut manifest_by_path: HashMap<&str, &ManifestDocument> =
        HashMap::with_capacity(bundle.manifests.len());
    for (path, manifest) in &bundle.manifests {
        manifest_by_path.insert(path.as_str(), manifest);
    }

    let mut verified_entries = Vec::with_capacity(bundle.catalog.payload.entries.len());
    for entry in &bundle.catalog.payload.entries {
        let mut updated = entry.clone();
        if let Some(manifest) = manifest_by_path.get(entry.manifest_path.as_str()) {
            let report = evaluate_manifest(&bundle.source, manifest, bundle.revocations.as_ref(), now);
            updated.trust_summary = TrustSummary {
                quorum_met: report.status == TrustStatus::Verified,
                valid_attestations: report.valid_curators.len(),
                required_attestations: report.required_quorum,
                revoked: report.status == TrustStatus::Revoked,
                curators: report.valid_curators,
            };
        }
        verified_entries.push(updated);
    }

    store.upsert_source(&bundle.source)?;
    if let Some(ref revocations) = bundle.revocations {
        store.save_revocations(&source_id, revocations)?;
    }
    store.replace_catalog_entries(&source_id, &verified_entries)?;
    for (_, manifest) in &bundle.manifests {
        store.save_manifest(manifest)?;
    }

    let sync_state = SourceSyncState {
        max_source_seq: bundle.source.payload.seq,
        max_catalog_seq: bundle.catalog.payload.seq,
        max_revocation_seq: bundle
            .revocations
            .as_ref()
            .map(|r| r.payload.seq)
            .unwrap_or(0),
        last_synced_at: Some(now),
        transport_used: Some(bundle.transport_used.clone()),
    };
    store.update_source_state(&source_id, &sync_state)?;

    println!("source_id={source_id}");
    println!("source_seq={}", bundle.source.payload.seq);
    println!("catalog_seq={}", bundle.catalog.payload.seq);
    println!("entries={}", verified_entries.len());
    println!("transport={}", bundle.transport_used);
    Ok(())
}

pub fn cmd_client_search(args: ClientSearchArgs) -> Result<()> {
    let store = Store::open(&args.db)
        .with_context(|| format!("failed to open store {}", args.db.display()))?;
    let query = args.query.as_deref().unwrap_or("");
    let results = store.search_catalog(query, None, None)?;

    if results.is_empty() {
        println!("no matching releases found");
        return Ok(());
    }

    for item in results {
        let entry = &item.entry;
        let trust_label = if entry.trust_summary.revoked {
            "revoked"
        } else if entry.trust_summary.quorum_met {
            "verified"
        } else {
            "unverified"
        };
        println!(
            "{} | {} | {} | {} | {} | {} ({}/{}) | {} bytes",
            item.source_id,
            entry.game_id,
            entry.version,
            entry.platform,
            entry.title,
            trust_label,
            entry.trust_summary.valid_attestations,
            entry.trust_summary.required_attestations,
            entry.total_size_bytes
        );
    }
    Ok(())
}

pub async fn cmd_client_download(args: ClientDownloadArgs) -> Result<()> {
    let store = Store::open(&args.db)
        .with_context(|| format!("failed to open store {}", args.db.display()))?;
    let stored_source = store
        .get_source(&args.source_id)?
        .ok_or_else(|| anyhow!("source not found in store: {}", args.source_id))?;
    let revocations = store.get_revocations(&args.source_id)?;

    let entries = store.search_catalog("", Some(&args.source_id), None)?;
    let catalog_entry = entries
        .into_iter()
        .find(|item| item.entry.game_id == args.game_id && item.entry.version == args.version)
        .ok_or_else(|| {
            anyhow!(
                "release {}:{} version {} not found in catalog",
                args.source_id,
                args.game_id,
                args.version
            )
        })?;

    let manifest = store
        .get_manifest(
            &args.source_id,
            &args.game_id,
            &args.version,
            &catalog_entry.entry.platform,
        )?
        .ok_or_else(|| {
            anyhow!(
                "manifest missing in store for {}:{} {}",
                args.source_id,
                args.game_id,
                args.version
            )
        })?;

    let report = evaluate_manifest(
        &stored_source.document,
        &manifest,
        revocations.as_ref(),
        Utc::now(),
    );
    if report.status != TrustStatus::Verified {
        bail!(
            "refusing to download untrusted release (status={:?}, reason={:?}, warnings={})",
            report.status,
            report.revocation_reason,
            report.warnings.join("; ")
        );
    }

    let initial_peers = parse_socket_addrs(&args.peers)?;
    let torrent_url = resolve_download_url(&stored_source.document, &manifest)?;

    std::fs::create_dir_all(&args.install_dir).with_context(|| {
        format!(
            "failed to create install directory {}",
            args.install_dir.display()
        )
    })?;

    let enable_dht = initial_peers.is_empty();
    let engine = RqbitEngine::new(args.install_dir.clone(), enable_dht, None).await?;
    let progress = engine
        .add_magnet(&torrent_url, args.install_dir.clone(), initial_peers)
        .await
        .context("failed to start torrent download")?;

    let download_id = format!(
        "{}:{}:{}:{}",
        args.source_id, args.game_id, args.version, manifest.payload.platform
    );
    let mut record = DownloadRecord {
        download_id: download_id.clone(),
        source_id: args.source_id.clone(),
        game_id: args.game_id.clone(),
        title: manifest.payload.title.clone(),
        version: manifest.payload.version.clone(),
        platform: manifest.payload.platform.clone(),
        infohash: progress.infohash.clone(),
        state: "downloading".to_string(),
        progress_percent: progress.progress_percent,
        downloaded_bytes: progress.downloaded_bytes,
        total_bytes: manifest.payload.distribution.total_size_bytes,
        install_path: args.install_dir.display().to_string(),
        error_message: None,
        updated_at: Utc::now(),
    };
    store.upsert_download(&record)?;

    let wait_res = engine.wait_until_completed(&progress.infohash).await;
    engine.stop().await;

    if let Err(err) = wait_res {
        record.state = "failed".to_string();
        record.error_message = Some(err.to_string());
        record.updated_at = Utc::now();
        let _ = store.upsert_download(&record);
        return Err(err.into());
    }

    record.state = "verifying".to_string();
    record.progress_percent = 100.0;
    record.downloaded_bytes = record.total_bytes;
    record.updated_at = Utc::now();
    store.upsert_download(&record)?;

    let verify = verify_installed_files(&args.install_dir, &manifest, revocations.as_ref())?;
    if !verify.ok {
        let msg = if let Some(reason) = verify.revocation_reason {
            format!("release revoked: {reason}")
        } else {
            format!("critical file hash mismatch: {}", verify.failed_files.join(", "))
        };
        record.state = "failed".to_string();
        record.error_message = Some(msg.clone());
        record.updated_at = Utc::now();
        store.upsert_download(&record)?;
        bail!("{msg}");
    }

    let installed_size = directory_total_size(&args.install_dir)
        .unwrap_or(manifest.payload.distribution.total_size_bytes);
    let now = Utc::now();

    record.state = "completed".to_string();
    record.updated_at = now;
    store.upsert_download(&record)?;

    store.upsert_installed_game(&InstalledGameRecord {
        source_id: args.source_id,
        game_id: args.game_id,
        version: manifest.payload.version,
        platform: manifest.payload.platform,
        title: manifest.payload.title,
        install_path: args.install_dir.display().to_string(),
        size_bytes: installed_size,
        playtime_seconds: 0,
        last_played_at: None,
        installed_at: now,
    })?;

    println!("status=installed");
    println!("infohash={}", progress.infohash);
    println!("verified_files={}", verify.checked_files);
    println!("install_dir={}", args.install_dir.display());
    Ok(())
}

pub async fn cmd_client_launch(args: ClientLaunchArgs) -> Result<()> {
    let store = Store::open(&args.db)
        .with_context(|| format!("failed to open store {}", args.db.display()))?;
    let installed = store
        .get_installed_game(&args.source_id, &args.game_id)?
        .ok_or_else(|| {
            anyhow!(
                "game {}:{} is not installed",
                args.source_id,
                args.game_id
            )
        })?;
    let manifest = store
        .get_manifest(
            &args.source_id,
            &args.game_id,
            &installed.version,
            &installed.platform,
        )?
        .ok_or_else(|| {
            anyhow!(
                "manifest not found for installed game {}:{} {}",
                args.source_id,
                args.game_id,
                installed.version
            )
        })?;
    let revocations = store.get_revocations(&args.source_id)?;

    let elapsed = launch_and_track_playtime(
        Path::new(&installed.install_path),
        &manifest,
        revocations.as_ref(),
    )
    .await
    .context("failed to launch verified game")?;

    store.add_playtime(&args.source_id, &args.game_id, elapsed, Utc::now())?;

    println!("status=exited");
    println!("game_id={}", args.game_id);
    println!("session_seconds={elapsed}");
    Ok(())
}

fn parse_socket_addrs(raw: &[String]) -> Result<Vec<SocketAddr>> {
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
        let addr: SocketAddr = item
            .parse()
            .with_context(|| format!("invalid peer socket address: {item}"))?;
        out.push(addr);
    }
    Ok(out)
}

fn resolve_download_url(
    source: &opendepot_spec::SourceDocument,
    manifest: &ManifestDocument,
) -> Result<String> {
    let dist = &manifest.payload.distribution;
    if let Some(ref magnet) = dist.magnet_uri
        && !magnet.trim().is_empty()
    {
        return Ok(magnet.clone());
    }
    if let Some(ref ih) = dist.infohash_v1
        && !ih.trim().is_empty()
    {
        return Ok(format!("magnet:?xt=urn:btih:{}", ih.trim()));
    }
    if let Some(ref torrent_url) = dist.torrent_url {
        if torrent_url.starts_with("http://") || torrent_url.starts_with("https://") {
            return Ok(torrent_url.clone());
        }
        if let Some(mirror) = source.payload.transports.https_mirrors.first() {
            let base = mirror.trim_end_matches('/');
            let rel = torrent_url.trim_start_matches('/');
            return Ok(format!("{base}/{rel}"));
        }
    }
    bail!("manifest has no magnet_uri, infohash_v1, or reachable torrent_url")
}
