use thiserror::Error;

#[derive(Debug, Error)]
pub enum P2pError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("spec error: {0}")]
    Spec(#[from] opendepot_spec::SpecError),

    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("http status {status} for {url}")]
    HttpStatus { url: String, status: u16 },

    #[error("hex decode error: {0}")]
    Hex(#[from] hex::FromHexError),

    #[error("invalid public key length: expected 32 bytes, got {0}")]
    InvalidPublicKeyLength(usize),

    #[error("invalid infohash: {0}")]
    InvalidInfohash(String),

    #[error("invalid path: {0}")]
    InvalidPath(String),

    #[error("torrent not found: {0}")]
    TorrentNotFound(String),

    #[error("torrent creation failed: {0}")]
    TorrentCreation(String),

    #[error("engine error: {0}")]
    Engine(String),

    #[error("dht payload size {size} exceeds maximum {max} bytes")]
    DhtPayloadTooLarge { size: usize, max: usize },

    #[error("dht sequence number out of range: {0}")]
    DhtSequenceOutOfRange(u64),

    #[error("dht error: {0}")]
    Dht(String),

    #[error("dht pointer not found for public key {public_key}")]
    DhtPointerNotFound { public_key: String },

    #[error("decompressed catalog exceeds maximum size of {0} bytes")]
    CatalogTooLarge(usize),

    #[error("all transports failed: {0}")]
    AllTransportsFailed(String),

    #[error("iroh error: {0}")]
    Iroh(String),

    #[error("invalid iroh node id: {0}")]
    InvalidIrohNodeId(String),

    #[error("transfer cancelled")]
    Cancelled,
}
