use opendepot_spec::SpecError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum TrustError {
    #[error("spec validation failed: {0}")]
    Spec(#[from] SpecError),
    #[error("canonical json serialization failed: {0}")]
    Canonicalization(String),
    #[error("invalid hex encoding: {0}")]
    InvalidHex(String),
    #[error("invalid cryptographic key: {0}")]
    InvalidKey(String),
    #[error("invalid signature: {0}")]
    InvalidSignature(String),
    #[error("document expired: {0}")]
    Expired(String),
    #[error("rollback detected: expected seq >= {expected_min}, got {got}")]
    Rollback { expected_min: u64, got: u64 },
    #[error("insufficient quorum: got {valid} valid signatures, required {required}")]
    InsufficientQuorum { valid: usize, required: usize },
    #[error("revoked: {0}")]
    Revoked(String),
    #[error("sha256 mismatch for {path}: expected {expected}, got {actual}")]
    HashMismatch {
        path: String,
        expected: String,
        actual: String,
    },
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}
