use std::time::Duration;

use anyhow::{Context, Result};
use opendepot_p2p::{ContentEngine, RqbitEngine};

use crate::cli::SeedArgs;

pub async fn cmd_seed(args: SeedArgs) -> Result<()> {
    let torrent_bytes = std::fs::read(&args.torrent)
        .with_context(|| format!("failed to read torrent {}", args.torrent.display()))?;
    let output_dir = args
        .data_dir
        .canonicalize()
        .with_context(|| format!("data dir not found: {}", args.data_dir.display()))?;

    let port_end = args.port.saturating_add(20).max(args.port.saturating_add(1));
    let engine = RqbitEngine::new(output_dir.clone(), true, Some(args.port..port_end)).await?;
    let listen_port = engine.listen_port().unwrap_or(args.port);

    let progress = engine
        .add_torrent_bytes(torrent_bytes, output_dir, Vec::new(), true)
        .await?;
    engine.wait_until_completed(&progress.infohash).await?;
    let ready = engine
        .status(&progress.infohash)
        .await?
        .unwrap_or(progress);

    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "status": "seeding",
            "infohash": ready.infohash,
            "listen_port": listen_port,
            "total_bytes": ready.total_bytes,
            "progress_percent": ready.progress_percent
        }))?
    );

    let infohash = ready.infohash;
    let mut ticker = tokio::time::interval(Duration::from_secs(5));
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                engine.stop().await;
                break;
            }
            _ = ticker.tick() => {
                if let Ok(Some(st)) = engine.status(&infohash).await {
                    eprintln!(
                        "seeding {} state={} progress={:.1}% peers={} up={} B/s",
                        st.infohash,
                        st.state,
                        st.progress_percent,
                        st.peers,
                        st.upload_speed_bps
                    );
                }
            }
        }
    }

    Ok(())
}
