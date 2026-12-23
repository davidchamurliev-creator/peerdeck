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
use crate::types::{DownloadProgress, TorrentFileEntry};

#[async_trait]
pub trait ContentEngine: Send + Sync {
    async fn add_torrent_bytes(
        &self,
        torrent_bytes: Vec<u8>,
        output_folder: PathBuf,
        initial_peers: Vec<SocketAddr>,
        overwrite: bool,
    ) -> Result<DownloadProgress, P2pError>;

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

        let response = self
            .session
            .add_torrent(AddTorrent::from_url(magnet_uri), Some(opts))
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

        let response = tokio::time::timeout(
            timeout,
            self.session
                .add_torrent(AddTorrent::from_url(magnet_uri), Some(opts)),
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
