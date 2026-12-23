use chrono::{DateTime, Utc};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SocialError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid hex encoding: {0}")]
    InvalidHex(String),
    #[error("invalid ed25519 key: {0}")]
    InvalidKey(String),
    #[error("invalid signature: {0}")]
    InvalidSignature(String),
    #[error("presence heartbeat is stale: age {age_secs}s exceeds max {max_age_secs}s")]
    StalePresence { age_secs: i64, max_age_secs: i64 },
    #[error("presence heartbeat timestamp is too far in the future: skew {skew_secs}s exceeds max {max_skew_secs}s")]
    FuturePresence { skew_secs: i64, max_skew_secs: i64 },
    #[error("chat message is stale: age {age_secs}s exceeds max {max_age_secs}s")]
    StaleChatMessage { age_secs: i64, max_age_secs: i64 },
    #[error("chat message timestamp is too far in the future: skew {skew_secs}s exceeds max {max_skew_secs}s")]
    FutureChatMessage { skew_secs: i64, max_skew_secs: i64 },
    #[error("public key mismatch for node {node_id}")]
    PublicKeyMismatch { node_id: String },
    #[error("invalid circle invite: {0}")]
    InvalidInvite(String),
    #[error("circle invite expired at {0}")]
    InviteExpired(DateTime<Utc>),
    #[error("circle {circle_id} has reached the maximum of {max_members} members")]
    CircleFull {
        circle_id: String,
        max_members: usize,
    },
    #[error("circle not found: {0}")]
    CircleNotFound(String),
    #[error("friend not found: {0}")]
    FriendNotFound(String),
    #[error("unsupported social store schema version: {0}")]
    UnsupportedSchemaVersion(u32),
    #[error("invalid field {field}: {reason}")]
    InvalidField { field: String, reason: String },
}
