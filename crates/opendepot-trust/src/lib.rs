mod crypto;
mod documents;
mod error;

#[cfg(test)]
mod tests;

pub use crypto::{
    ALGORITHM_ED25519, KeyPairFile, canonical_json_bytes, generate_keypair, sha256_bytes,
    sha256_file, sign_domain_payload, signing_key_from_hex, verify_domain_payload,
    verifying_key_from_hex,
};
pub use documents::{
    create_attestation, evaluate_manifest, sign_catalog, sign_revocations, sign_source,
    verify_catalog, verify_critical_files, verify_revocations, verify_source,
};
pub use ed25519_dalek::{SigningKey, VerifyingKey};
pub use error::TrustError;
