use std::net::{Ipv4Addr, SocketAddr};
use std::ops::Range;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use librqbit::api::TorrentIdOrHash;
use librqbit::dht::Id20;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, ByteBufOwned, DhtSessionConfig,
    ListenerMode, ListenerOptions, ManagedTorrent, Session, SessionOptions,
    ValidatedTorrentMetaV1Info,
};

use crate::error::P2pError;
use crate::torrent::classify_repack_file;
use crate::tracker_scrape::enrich_magnet_with_fallback_trackers;
use crate::types::{DownloadProgress, LocalTorrentInspection, TorrentFileEntry};

#[async_trait]
pub trait ContentEngine: Send + Sync {
    async fn add_torrent_bytes(
        &self,
        torrent_bytes: Vec<u8>,
        output_folder: PathBuf,
        initial_peers: Vec<SocketAddr>,
        overwrite: bool,
    ) -> Result<DownloadProgress, P2pError>;

    async fn add_torrent_bytes_with_files(
        &self,
        torrent_bytes: Vec<u8>,
        output_folder: PathBuf,
        only_files: Option<Vec<usize>>,
    ) -> Result<DownloadProgress, P2pError>;

    async fn inspect_torrent_bytes(
        &self,
        torrent_bytes: Vec<u8>,
        keep_languages: &[&str],
    ) -> Result<LocalTorrentInspection, P2pError>;

    async fn add_magnet(
        &self,
        magnet_uri: &str,
        output_folder: PathBuf,
        initial_peers: Vec<SocketAddr>,
    ) -> Result<DownloadProgress, P2pError>;

    async fn add_magnet_with_files(
        &self,
        magnet_uri: &str,
        output_folder: PathBuf,
        initial_peers: Vec<SocketAddr>,
        only_files: Option<Vec<usize>>,
    ) -> Result<DownloadProgress, P2pError>;

    async fn inspect_magnet_files(
        &self,
        magnet_uri: &str,
        keep_languages: &[&str],
        timeout: Duration,
    ) -> Result<Vec<TorrentFileEntry>, P2pError>;

    async fn pause(&self, infohash: &str) -> Result<(), P2pError>;

    async fn resume(&self, infohash: &str) -> Result<(), P2pError>;

    async fn remove(&self, infohash: &str, delete_files: bool) -> Result<(), P2pError>;

    async fn status(&self, infohash: &str) -> Result<Option<DownloadProgress>, P2pError>;

    async fn list(&self) -> Result<Vec<DownloadProgress>, P2pError>;

    async fn wait_until_completed(&self, infohash: &str) -> Result<(), P2pError>;
}

#[derive(Clone)]
pub struct RqbitEngine {
    session: Arc<Session>,
}

fn parse_infohash(infohash: &str) -> Result<Id20, P2pError> {
    let normalized = infohash.trim().to_ascii_lowercase();
    Id20::from_str(&normalized).map_err(|_| P2pError::InvalidInfohash(infohash.to_string()))
}

fn entries_from_meta(
    info: &ValidatedTorrentMetaV1Info<ByteBufOwned>,
    keep_languages: &[&str],
) -> Vec<TorrentFileEntry> {
    info.iter_file_details()
        .enumerate()
        .map(|(index, fd)| {
            let path = fd.filename.to_vec().join("/");
            let (is_optional_repack, detected_language, recommended_selected) =
                classify_repack_file(&path, keep_languages);
            TorrentFileEntry {
                index,
                path,
                size_bytes: fd.len,
                is_optional_repack,
                detected_language,
                recommended_selected,
            }
        })
        .collect()
}

fn inspection_from_meta(
    info_hash: &Id20,
    info: &ValidatedTorrentMetaV1Info<ByteBufOwned>,
    keep_languages: &[&str],
) -> LocalTorrentInspection {
    let files = entries_from_meta(info, keep_languages);
    let total_size_bytes = files
        .iter()
        .fold(0u64, |acc, entry| acc.saturating_add(entry.size_bytes));
    let infohash = info_hash.as_string();
    let name = info
        .name()
        .map(|n| n.into_owned())
        .filter(|n| !n.trim().is_empty())
        .or_else(|| {
            files.first().and_then(|f| {
                f.path
                    .split('/')
                    .next()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            })
        })
        .unwrap_or_else(|| infohash.clone());
    LocalTorrentInspection {
        name,
        infohash,
        total_size_bytes,
        files,
    }
}

fn progress_from_handle(handle: &ManagedTorrent) -> DownloadProgress {
    let stats = handle.stats();
    let progress_percent = if stats.total_bytes == 0 {
        if stats.finished { 100.0 } else { 0.0 }
    } else {
        (stats.progress_bytes as f64 / stats.total_bytes as f64) * 100.0
    };
    let (download_speed_bps, upload_speed_bps, peers) = match &stats.live {
        Some(live) => (
            live.download_speed.as_bytes(),
            live.upload_speed.as_bytes(),
            live.snapshot.peer_stats.live as usize,
        ),
        None => (0, 0, 0),
    };
    DownloadProgress {
        id: handle.id(),
        infohash: handle.info_hash().as_string(),
        state: stats.state.to_string(),
        progress_percent,
        downloaded_bytes: stats.progress_bytes,
        total_bytes: stats.total_bytes,
        download_speed_bps,
        upload_speed_bps,
        uploaded_bytes: stats.uploaded_bytes,
        peers,
        finished: stats.finished,
    }
}

fn build_session_options(enable_dht: bool, port: u16) -> SessionOptions {
    SessionOptions {
        dht: if enable_dht {
            Some(DhtSessionConfig {
                persistence: None,
                ..Default::default()
            })
        } else {
            None
        },
        disable_local_service_discovery: !enable_dht,
        persistence: None,
        ipv4_only: true,
        listen: Some(ListenerOptions {
            mode: if enable_dht {
                ListenerMode::TcpAndUtp
            } else {
                ListenerMode::TcpOnly
            },
            listen_addr: SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)),
            enable_upnp_port_forwarding: enable_dht,
            ipv4_only: true,
            ..Default::default()
        }),
        ..Default::default()
    }
}

impl RqbitEngine {
    pub async fn new(
        default_output_folder: PathBuf,
        enable_dht: bool,
        listen_port_range: Option<Range<u16>>,
    ) -> Result<Self, P2pError> {
        tokio::fs::create_dir_all(&default_output_folder).await?;

        let session = match listen_port_range {
            Some(range) => {
                if range.is_empty() {
                    return Err(P2pError::Engine("listen port range is empty".to_string()));
                }
                let mut last_error = None;
                let mut bound_session = None;
                for port in range {
                    let opts = build_session_options(enable_dht, port);
                    match Session::new_with_opts(default_output_folder.clone(), opts).await {
                        Ok(s) => {
                            bound_session = Some(s);
                            break;
                        }
                        Err(err) => {
                            last_error = Some(err);
                        }
                    }
                }
                match bound_session {
                    Some(s) => s,
                    None => {
                        let detail = last_error
                            .map(|e| e.to_string())
                            .unwrap_or_else(|| "no available port in range".to_string());
                        return Err(P2pError::Engine(detail));
                    }
                }
            }
            None => {
                let opts = build_session_options(enable_dht, 0);
                Session::new_with_opts(default_output_folder, opts)
                    .await
                    .map_err(|e| P2pError::Engine(e.to_string()))?
            }
        };

        Ok(Self { session })
    }

    pub fn listen_port(&self) -> Option<u16> {
        self.session.listen_addr().map(|addr| addr.port())
    }

    pub async fn stop(&self) {
        self.session.stop().await;
    }

    fn find_handle(&self, infohash: &str) -> Result<Arc<ManagedTorrent>, P2pError> {
        let id = parse_infohash(infohash)?;
        self.session
            .get(TorrentIdOrHash::Hash(id))
            .ok_or_else(|| P2pError::TorrentNotFound(infohash.to_string()))
    }
}

#[async_trait]
impl ContentEngine for RqbitEngine {
    async fn add_torrent_bytes(
        &self,
        torrent_bytes: Vec<u8>,
        output_folder: PathBuf,
        initial_peers: Vec<SocketAddr>,
        overwrite: bool,
    ) -> Result<DownloadProgress, P2pError> {
        tokio::fs::create_dir_all(&output_folder).await?;
        let output_folder_str = output_folder
            .to_str()
            .ok_or_else(|| P2pError::InvalidPath(output_folder.display().to_string()))?
            .to_owned();

        let opts = AddTorrentOptions {
            overwrite,
            output_folder: Some(output_folder_str),
            initial_peers: if initial_peers.is_empty() {
                None
            } else {
                Some(initial_peers)
            },
            ..Default::default()
        };

        let response = self
            .session
            .add_torrent(AddTorrent::from_bytes(torrent_bytes), Some(opts))
            .await
            .map_err(|e| P2pError::Engine(e.to_string()))?;

        let handle = response
            .into_handle()
            .ok_or_else(|| P2pError::Engine("torrent added without handle".to_string()))?;

        Ok(progress_from_handle(&handle))
    }

    async fn add_torrent_bytes_with_files(
        &self,
        torrent_bytes: Vec<u8>,
        output_folder: PathBuf,
        only_files: Option<Vec<usize>>,
    ) -> Result<DownloadProgress, P2pError> {
        tokio::fs::create_dir_all(&output_folder).await?;
        let output_folder_str = output_folder
            .to_str()
            .ok_or_else(|| P2pError::InvalidPath(output_folder.display().to_string()))?
            .to_owned();

        let opts = AddTorrentOptions {
            overwrite: true,
            output_folder: Some(output_folder_str),
            only_files: only_files.filter(|files| !files.is_empty()),
            ..Default::default()
        };

        let response = self
            .session
            .add_torrent(AddTorrent::from_bytes(torrent_bytes), Some(opts))
            .await
            .map_err(|e| P2pError::Engine(e.to_string()))?;

        let handle = response
            .into_handle()
            .ok_or_else(|| P2pError::Engine("torrent added without handle".to_string()))?;

        Ok(progress_from_handle(&handle))
    }

    async fn inspect_torrent_bytes(
        &self,
        torrent_bytes: Vec<u8>,
        keep_languages: &[&str],
    ) -> Result<LocalTorrentInspection, P2pError> {
        let opts = AddTorrentOptions {
            list_only: true,
            ..Default::default()
        };

        let response = self
            .session
            .add_torrent(AddTorrent::from_bytes(torrent_bytes), Some(opts))
            .await
            .map_err(|e| P2pError::Engine(e.to_string()))?;

        match response {
            AddTorrentResponse::ListOnly(list_only) => Ok(inspection_from_meta(
                &list_only.info_hash,
                &list_only.info,
                keep_languages,
            )),
            AddTorrentResponse::AlreadyManaged(_, handle)
            | AddTorrentResponse::Added(_, handle) => {
                let ih = handle.info_hash();
                handle
                    .with_metadata(|meta| inspection_from_meta(&ih, &meta.info, keep_languages))
                    .map_err(|e| P2pError::Engine(e.to_string()))
            }
        }
    }

    async fn add_magnet(
        &self,
        magnet_uri: &str,
        output_folder: PathBuf,
        initial_peers: Vec<SocketAddr>,
    ) -> Result<DownloadProgress, P2pError> {
        self.add_magnet_with_files(magnet_uri, output_folder, initial_peers, None)
            .await
    }

    async fn add_magnet_with_files(
        &self,
        magnet_uri: &str,
        output_folder: PathBuf,
        initial_peers: Vec<SocketAddr>,
        only_files: Option<Vec<usize>>,
    ) -> Result<DownloadProgress, P2pError> {
        tokio::fs::create_dir_all(&output_folder).await?;
        let output_folder_str = output_folder
            .to_str()
            .ok_or_else(|| P2pError::InvalidPath(output_folder.display().to_string()))?
            .to_owned();

        let opts = AddTorrentOptions {
            overwrite: true,
            output_folder: Some(output_folder_str),
            initial_peers: if initial_peers.is_empty() {
                None
            } else {
                Some(initial_peers)
            },
            only_files: only_files.filter(|files| !files.is_empty()),
            ..Default::default()
        };

        let effective_magnet = enrich_magnet_with_fallback_trackers(magnet_uri);
        let response = self
            .session
            .add_torrent(AddTorrent::from_url(effective_magnet), Some(opts))
            .await
            .map_err(|e| P2pError::Engine(e.to_string()))?;

        let handle = response
            .into_handle()
            .ok_or_else(|| P2pError::Engine("magnet added without handle".to_string()))?;

        Ok(progress_from_handle(&handle))
    }

    async fn inspect_magnet_files(
        &self,
        magnet_uri: &str,
        keep_languages: &[&str],
        timeout: Duration,
    ) -> Result<Vec<TorrentFileEntry>, P2pError> {
        let opts = AddTorrentOptions {
            list_only: true,
            ..Default::default()
        };

        let effective_magnet = enrich_magnet_with_fallback_trackers(magnet_uri);
        let response = tokio::time::timeout(
            timeout,
            self.session
                .add_torrent(AddTorrent::from_url(effective_magnet), Some(opts)),
        )
        .await
        .map_err(|_| {
            P2pError::Engine(format!(
                "magnet metadata inspection timed out after {}ms",
                timeout.as_millis()
            ))
        })?
        .map_err(|e| P2pError::Engine(e.to_string()))?;

        match response {
            AddTorrentResponse::ListOnly(list_only) => {
                Ok(entries_from_meta(&list_only.info, keep_languages))
            }
            AddTorrentResponse::AlreadyManaged(_, handle)
            | AddTorrentResponse::Added(_, handle) => handle
                .with_metadata(|meta| entries_from_meta(&meta.info, keep_languages))
                .map_err(|e| P2pError::Engine(e.to_string())),
        }
    }

    async fn pause(&self, infohash: &str) -> Result<(), P2pError> {
        let handle = self.find_handle(infohash)?;
        self.session
            .pause(&handle)
            .await
            .map_err(|e| P2pError::Engine(e.to_string()))
    }

    async fn resume(&self, infohash: &str) -> Result<(), P2pError> {
        let handle = self.find_handle(infohash)?;
        self.session
            .unpause(&handle)
            .await
            .map_err(|e| P2pError::Engine(e.to_string()))
    }

    async fn remove(&self, infohash: &str, delete_files: bool) -> Result<(), P2pError> {
        let id = parse_infohash(infohash)?;
        self.session
            .delete(TorrentIdOrHash::Hash(id), delete_files)
            .await
            .map_err(|e| P2pError::Engine(e.to_string()))
    }

    async fn status(&self, infohash: &str) -> Result<Option<DownloadProgress>, P2pError> {
        let id = parse_infohash(infohash)?;
        Ok(self
            .session
            .get(TorrentIdOrHash::Hash(id))
            .map(|h| progress_from_handle(&h)))
    }

    async fn list(&self) -> Result<Vec<DownloadProgress>, P2pError> {
        let items = self.session.with_torrents(|iter| {
            iter.map(|(_, handle)| progress_from_handle(handle))
                .collect()
        });
        Ok(items)
    }

    async fn wait_until_completed(&self, infohash: &str) -> Result<(), P2pError> {
        let handle = self.find_handle(infohash)?;
        handle
            .wait_until_completed()
            .await
            .map_err(|e| P2pError::Engine(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::torrent::create_torrent_from_path;
    use tempfile::tempdir;

    #[tokio::test]
    async fn inspects_local_torrent_bytes_and_tags_repack_files() {
        let dir = tempdir().unwrap();
        let content_dir = dir.path().join("Cyberpunk Repack");
        std::fs::create_dir_all(&content_dir).unwrap();
        std::fs::write(content_dir.join("setup.exe"), vec![1u8; 4096]).unwrap();
        std::fs::write(content_dir.join("fg-selective-english.bin"), vec![2u8; 2048]).unwrap();
        std::fs::write(content_dir.join("fg-selective-french.bin"), vec![3u8; 2048]).unwrap();

        let created = create_torrent_from_path(&content_dir, Some("Cyberpunk Repack"), &[])
            .await
            .unwrap();

        let engine = RqbitEngine::new(dir.path().join("session"), false, None)
            .await
            .unwrap();
        let inspection = engine
            .inspect_torrent_bytes(created.torrent_bytes, &["english"])
            .await
            .unwrap();
        engine.stop().await;

        assert_eq!(inspection.name, "Cyberpunk Repack");
        assert_eq!(inspection.infohash, created.infohash_v1);
        assert_eq!(inspection.total_size_bytes, 8192);
        assert_eq!(inspection.files.len(), 3);

        let english = inspection
            .files
            .iter()
            .find(|f| f.path.contains("english"))
            .unwrap();
        assert!(english.is_optional_repack);
        assert_eq!(english.detected_language.as_deref(), Some("english"));
        assert!(english.recommended_selected);

        let french = inspection
            .files
            .iter()
            .find(|f| f.path.contains("french"))
            .unwrap();
        assert!(french.is_optional_repack);
        assert_eq!(french.detected_language.as_deref(), Some("french"));
        assert!(!french.recommended_selected);
    }
}
