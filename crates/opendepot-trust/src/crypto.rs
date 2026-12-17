use crate::error::TrustError;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Read;
use std::path::Path;

pub const ALGORITHM_ED25519: &str = "ed25519";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct KeyPairFile {
    pub key_id: String,
    pub role: String,
    pub algorithm: String,
    pub public_key: String,
    pub secret_key: String,
}

pub fn generate_keypair(key_id: &str, role: &str) -> KeyPairFile {
    let signing_key = SigningKey::generate(&mut OsRng);
    let verifying_key = signing_key.verifying_key();
    KeyPairFile {
        key_id: key_id.to_string(),
        role: role.to_string(),
        algorithm: ALGORITHM_ED25519.to_string(),
        public_key: hex::encode(verifying_key.to_bytes()),
        secret_key: hex::encode(signing_key.to_bytes()),
    }
}

pub fn signing_key_from_hex(secret_hex: &str) -> Result<SigningKey, TrustError> {
    let bytes = hex::decode(secret_hex).map_err(|err| TrustError::InvalidHex(err.to_string()))?;
    let key_bytes: [u8; 32] = bytes
        .try_into()
        .map_err(|_| TrustError::InvalidKey("expected 32-byte ed25519 secret key".to_string()))?;
    Ok(SigningKey::from_bytes(&key_bytes))
}

pub fn verifying_key_from_hex(public_hex: &str) -> Result<VerifyingKey, TrustError> {
    let bytes = hex::decode(public_hex).map_err(|err| TrustError::InvalidHex(err.to_string()))?;
    let key_bytes: [u8; 32] = bytes
        .try_into()
        .map_err(|_| TrustError::InvalidKey("expected 32-byte ed25519 public key".to_string()))?;
    VerifyingKey::from_bytes(&key_bytes).map_err(|err| TrustError::InvalidKey(err.to_string()))
}

pub fn canonical_json_bytes<T: Serialize>(value: &T) -> Result<Vec<u8>, TrustError> {
    serde_jcs::to_vec(value).map_err(|err| TrustError::Canonicalization(err.to_string()))
}

pub fn sha256_bytes(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

pub fn sha256_file(path: &Path) -> Result<String, TrustError> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 65_536];
    loop {
        let bytes_read = file.read(&mut buffer)?;
        if bytes_read == 0 {
            break;
        }
        hasher.update(&buffer[..bytes_read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn build_domain_message<T: Serialize>(domain: &[u8], payload: &T) -> Result<Vec<u8>, TrustError> {
    let canonical = canonical_json_bytes(payload)?;
    let mut message = Vec::with_capacity(domain.len() + canonical.len());
    message.extend_from_slice(domain);
    message.extend_from_slice(&canonical);
    Ok(message)
}

pub fn sign_domain_payload<T: Serialize>(
    domain: &[u8],
    payload: &T,
    signing_key: &SigningKey,
) -> Result<String, TrustError> {
    let message = build_domain_message(domain, payload)?;
    let signature = signing_key.sign(&message);
    Ok(hex::encode(signature.to_bytes()))
}

pub fn verify_domain_payload<T: Serialize>(
    domain: &[u8],
    payload: &T,
    sig_hex: &str,
    verifying_key: &VerifyingKey,
) -> Result<(), TrustError> {
    let sig_vec = hex::decode(sig_hex).map_err(|err| TrustError::InvalidHex(err.to_string()))?;
    let sig_bytes: [u8; 64] = sig_vec.try_into().map_err(|_| {
        TrustError::InvalidSignature("expected 64-byte ed25519 signature".to_string())
    })?;
    let signature = Signature::from_bytes(&sig_bytes);
    let message = build_domain_message(domain, payload)?;
    verifying_key
        .verify_strict(&message, &signature)
        .map_err(|err| TrustError::InvalidSignature(err.to_string()))
}
