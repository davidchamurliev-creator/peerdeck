use crate::crypto::{
    ALGORITHM_ED25519, sha256_file, sign_domain_payload, verify_domain_payload,
    verifying_key_from_hex,
};
use crate::error::TrustError;
use chrono::{DateTime, Utc};
use ed25519_dalek::{SigningKey, VerifyingKey};
use opendepot_spec::{
    Attestation, AttestationPayload, CatalogDocument, CatalogPayload, CuratorKey, DOMAIN_CATALOG,
    DOMAIN_MANIFEST, DOMAIN_REVOCATIONS, DOMAIN_SOURCE, ManifestDocument, ManifestPayload,
    RevocationList, RevocationPayload, SCHEMA_VERSION, SignatureEntry, SourceDocument,
    SourcePayload, SpecError, TrustReport, TrustStatus, validate_safe_relative_path,
};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

#[derive(Serialize)]
struct ManifestAttestationSignable<'a> {
    manifest: &'a ManifestPayload,
    attestation: &'a AttestationPayload,
}

pub fn sign_source(
    payload: SourcePayload,
    root_key_id: &str,
    root_sk: &SigningKey,
) -> Result<SourceDocument, TrustError> {
    let sig = sign_domain_payload(DOMAIN_SOURCE, &payload, root_sk)?;
    Ok(SourceDocument {
        payload,
        signatures: vec![SignatureEntry {
            key_id: root_key_id.to_string(),
            sig,
        }],
    })
}

pub fn sign_catalog(
    payload: CatalogPayload,
    curator_key_id: &str,
    curator_sk: &SigningKey,
) -> Result<CatalogDocument, TrustError> {
    let sig = sign_domain_payload(DOMAIN_CATALOG, &payload, curator_sk)?;
    Ok(CatalogDocument {
        payload,
        signatures: vec![SignatureEntry {
            key_id: curator_key_id.to_string(),
            sig,
        }],
    })
}

pub fn sign_revocations(
    payload: RevocationPayload,
    curator_key_id: &str,
    curator_sk: &SigningKey,
) -> Result<RevocationList, TrustError> {
    let sig = sign_domain_payload(DOMAIN_REVOCATIONS, &payload, curator_sk)?;
    Ok(RevocationList {
        payload,
        signatures: vec![SignatureEntry {
            key_id: curator_key_id.to_string(),
            sig,
        }],
    })
}

pub fn create_attestation(
    manifest_payload: &ManifestPayload,
    attestation_payload: AttestationPayload,
    curator_sk: &SigningKey,
) -> Result<Attestation, TrustError> {
    let signable = ManifestAttestationSignable {
        manifest: manifest_payload,
        attestation: &attestation_payload,
    };
    let sig = sign_domain_payload(DOMAIN_MANIFEST, &signable, curator_sk)?;
    Ok(Attestation {
        payload: attestation_payload,
        sig,
    })
}

fn check_schema_version(version: u32) -> Result<(), TrustError> {
    if version != SCHEMA_VERSION {
        return Err(SpecError::UnsupportedSchemaVersion(version).into());
    }
    Ok(())
}

fn check_source_id(expected: &str, actual: &str, field: &str) -> Result<(), TrustError> {
    if expected != actual {
        return Err(SpecError::InvalidField {
            field: field.to_string(),
            reason: format!("expected {expected}, got {actual}"),
        }
        .into());
    }
    Ok(())
}

fn check_rollback(seq: u64, min_seq: Option<u64>) -> Result<(), TrustError> {
    if let Some(expected_min) = min_seq
        && seq < expected_min
    {
        return Err(TrustError::Rollback {
            expected_min,
            got: seq,
        });
    }
    Ok(())
}

fn check_expiry(
    label: &str,
    expires_at: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<(), TrustError> {
    if expires_at <= now {
        return Err(TrustError::Expired(format!(
            "{label} expired at {expires_at}"
        )));
    }
    Ok(())
}

fn collect_revoked_curator_keys<'a>(
    curator_keys: &[CuratorKey],
    revocations: Option<&'a RevocationList>,
) -> (HashSet<&'a str>, HashSet<[u8; 32]>) {
    let mut revoked_ids = HashSet::new();
    let mut revoked_pubkeys = HashSet::new();
    if let Some(rev) = revocations {
        for revoked in &rev.payload.revoked_keys {
            revoked_ids.insert(revoked.key_id.as_str());
        }
        for curator in curator_keys {
            if revoked_ids.contains(curator.key_id.as_str())
                && curator.algorithm.eq_ignore_ascii_case(ALGORITHM_ED25519)
                && let Ok(vk) = verifying_key_from_hex(&curator.public_key)
            {
                revoked_pubkeys.insert(vk.to_bytes());
            }
        }
    }
    (revoked_ids, revoked_pubkeys)
}

pub fn verify_source(
    source: &SourceDocument,
    pinned_root_pubkeys: Option<&[String]>,
    min_seq: Option<u64>,
    now: DateTime<Utc>,
) -> Result<(), TrustError> {
    check_schema_version(source.payload.schema_version)?;
    check_rollback(source.payload.seq, min_seq)?;
    check_expiry("source", source.payload.expires_at, now)?;

    if let Some(pinned) = pinned_root_pubkeys {
        if pinned.is_empty() {
            return Err(TrustError::InvalidKey(
                "pinned root public keys list is empty".to_string(),
            ));
        }
        let mut pinned_keys = Vec::with_capacity(pinned.len());
        let mut pinned_bytes = HashSet::with_capacity(pinned.len());
        for hex_key in pinned {
            let vk = verifying_key_from_hex(hex_key)?;
            pinned_bytes.insert(vk.to_bytes());
            pinned_keys.push(vk);
        }

        for sig_entry in &source.signatures {
            for root_key in &source.payload.root_keys {
                if root_key.key_id == sig_entry.key_id
                    && root_key.algorithm.eq_ignore_ascii_case(ALGORITHM_ED25519)
                    && let Ok(vk) = verifying_key_from_hex(&root_key.public_key)
                    && pinned_bytes.contains(&vk.to_bytes())
                    && verify_domain_payload(DOMAIN_SOURCE, &source.payload, &sig_entry.sig, &vk)
                        .is_ok()
                {
                    return Ok(());
                }
            }
            for pinned_vk in &pinned_keys {
                if verify_domain_payload(DOMAIN_SOURCE, &source.payload, &sig_entry.sig, pinned_vk)
                    .is_ok()
                {
                    return Ok(());
                }
            }
        }
        return Err(TrustError::InvalidSignature(
            "no valid signature from a pinned root key".to_string(),
        ));
    }

    for sig_entry in &source.signatures {
        for root_key in &source.payload.root_keys {
            if root_key.key_id == sig_entry.key_id
                && root_key.algorithm.eq_ignore_ascii_case(ALGORITHM_ED25519)
                && let Ok(vk) = verifying_key_from_hex(&root_key.public_key)
                && verify_domain_payload(DOMAIN_SOURCE, &source.payload, &sig_entry.sig, &vk)
                    .is_ok()
            {
                return Ok(());
            }
        }
    }

    Err(TrustError::InvalidSignature(
        "no valid root signature found".to_string(),
    ))
}

pub fn verify_revocations(
    source: &SourceDocument,
    revocations: &RevocationList,
    min_seq: Option<u64>,
    now: DateTime<Utc>,
) -> Result<(), TrustError> {
    check_schema_version(revocations.payload.schema_version)?;
    check_source_id(
        &source.payload.source_id,
        &revocations.payload.source_id,
        "source_id",
    )?;
    check_rollback(revocations.payload.seq, min_seq)?;
    check_expiry("revocation list", revocations.payload.expires_at, now)?;

    let mut authorized: HashMap<&str, Vec<VerifyingKey>> = HashMap::new();
    for root_key in &source.payload.root_keys {
        if root_key.algorithm.eq_ignore_ascii_case(ALGORITHM_ED25519)
            && let Ok(vk) = verifying_key_from_hex(&root_key.public_key)
        {
            authorized
                .entry(root_key.key_id.as_str())
                .or_default()
                .push(vk);
        }
    }
    for curator in &source.payload.curator_keys {
        if curator.algorithm.eq_ignore_ascii_case(ALGORITHM_ED25519)
            && let Ok(vk) = verifying_key_from_hex(&curator.public_key)
        {
            authorized
                .entry(curator.key_id.as_str())
                .or_default()
                .push(vk);
        }
    }

    let mut valid_signers: HashSet<[u8; 32]> = HashSet::new();
    for sig_entry in &revocations.signatures {
        if let Some(keys) = authorized.get(sig_entry.key_id.as_str()) {
            for vk in keys {
                if verify_domain_payload(
                    DOMAIN_REVOCATIONS,
                    &revocations.payload,
                    &sig_entry.sig,
                    vk,
                )
                .is_ok()
                {
                    valid_signers.insert(vk.to_bytes());
                    break;
                }
            }
        }
    }

    let required = source.payload.quorum.revocation_required.max(1);
    if valid_signers.len() < required {
        return Err(TrustError::InsufficientQuorum {
            valid: valid_signers.len(),
            required,
        });
    }
    Ok(())
}

pub fn verify_catalog(
    source: &SourceDocument,
    catalog: &CatalogDocument,
    revocations: Option<&RevocationList>,
    min_seq: Option<u64>,
    now: DateTime<Utc>,
) -> Result<(), TrustError> {
    check_schema_version(catalog.payload.schema_version)?;
    check_source_id(
        &source.payload.source_id,
        &catalog.payload.source_id,
        "source_id",
    )?;
    check_rollback(catalog.payload.seq, min_seq)?;
    check_expiry("catalog", catalog.payload.expires_at, now)?;

    if let Some(rev) = revocations {
        check_source_id(
            &source.payload.source_id,
            &rev.payload.source_id,
            "revocations.source_id",
        )?;
    }

    let (revoked_ids, revoked_pubkeys) =
        collect_revoked_curator_keys(&source.payload.curator_keys, revocations);

    let mut authorized: HashMap<&str, Vec<VerifyingKey>> = HashMap::new();
    for curator in &source.payload.curator_keys {
        if revoked_ids.contains(curator.key_id.as_str()) {
            continue;
        }
        if curator.algorithm.eq_ignore_ascii_case(ALGORITHM_ED25519)
            && let Ok(vk) = verifying_key_from_hex(&curator.public_key)
            && !revoked_pubkeys.contains(&vk.to_bytes())
        {
            authorized
                .entry(curator.key_id.as_str())
                .or_default()
                .push(vk);
        }
    }

    let mut valid_signers: HashSet<[u8; 32]> = HashSet::new();
    for sig_entry in &catalog.signatures {
        if revoked_ids.contains(sig_entry.key_id.as_str()) {
            continue;
        }
        if let Some(keys) = authorized.get(sig_entry.key_id.as_str()) {
            for vk in keys {
                if verify_domain_payload(DOMAIN_CATALOG, &catalog.payload, &sig_entry.sig, vk)
                    .is_ok()
                {
                    valid_signers.insert(vk.to_bytes());
                    break;
                }
            }
        }
    }

    let required = source.payload.quorum.catalog_required.max(1);
    if valid_signers.len() < required {
        return Err(TrustError::InsufficientQuorum {
            valid: valid_signers.len(),
            required,
        });
    }
    Ok(())
}

pub fn evaluate_manifest(
    source: &SourceDocument,
    manifest: &ManifestDocument,
    revocations: Option<&RevocationList>,
    now: DateTime<Utc>,
) -> TrustReport {
    let required_quorum = source.payload.quorum.manifest_required;
    let mut warnings = Vec::new();

    if source.payload.schema_version != SCHEMA_VERSION {
        return TrustReport {
            status: TrustStatus::InvalidSignature,
            valid_curators: Vec::new(),
            required_quorum,
            revocation_reason: None,
            warnings: vec![format!(
                "unsupported source schema version: {}",
                source.payload.schema_version
            )],
        };
    }

    if let Err(err) = manifest.validate_structure() {
        return TrustReport {
            status: TrustStatus::InvalidSignature,
            valid_curators: Vec::new(),
            required_quorum,
            revocation_reason: None,
            warnings: vec![err.to_string()],
        };
    }

    if manifest.payload.source_id != source.payload.source_id {
        return TrustReport {
            status: TrustStatus::InvalidSignature,
            valid_curators: Vec::new(),
            required_quorum,
            revocation_reason: None,
            warnings: vec![format!(
                "manifest source_id {} does not match source {}",
                manifest.payload.source_id, source.payload.source_id
            )],
        };
    }

    if source.payload.expires_at <= now {
        return TrustReport {
            status: TrustStatus::Expired,
            valid_curators: Vec::new(),
            required_quorum,
            revocation_reason: None,
            warnings: vec![format!("source expired at {}", source.payload.expires_at)],
        };
    }

    let applicable_revocations = match revocations {
        Some(rev) if rev.payload.source_id == source.payload.source_id => {
            if rev.payload.expires_at <= now {
                warnings.push(format!(
                    "revocation list expired at {}",
                    rev.payload.expires_at
                ));
            }
            Some(rev)
        }
        Some(rev) => {
            warnings.push(format!(
                "ignored revocation list for mismatched source_id {}",
                rev.payload.source_id
            ));
            None
        }
        None => None,
    };

    if let Some(rev) = applicable_revocations {
        for revoked in &rev.payload.revoked_releases {
            if revoked.game_id == manifest.payload.game_id
                && revoked.version == manifest.payload.version
                && revoked.platform == manifest.payload.platform
            {
                return TrustReport {
                    status: TrustStatus::Revoked,
                    valid_curators: Vec::new(),
                    required_quorum,
                    revocation_reason: Some(revoked.reason.clone()),
                    warnings,
                };
            }
        }
    }

    let (revoked_ids, revoked_pubkeys) =
        collect_revoked_curator_keys(&source.payload.curator_keys, applicable_revocations);

    let mut curators_by_id: HashMap<&str, Vec<&CuratorKey>> = HashMap::new();
    for curator in &source.payload.curator_keys {
        curators_by_id
            .entry(curator.key_id.as_str())
            .or_default()
            .push(curator);
    }

    let mut seen_pubkeys: HashSet<[u8; 32]> = HashSet::new();
    let mut valid_curators: Vec<String> = Vec::new();

    for attestation in &manifest.attestations {
        let key_id = attestation.payload.key_id.as_str();
        if revoked_ids.contains(key_id) {
            warnings.push(format!("skipped attestation from revoked key {key_id}"));
            continue;
        }

        let Some(candidates) = curators_by_id.get(key_id) else {
            warnings.push(format!("unknown curator key {key_id}"));
            continue;
        };

        let signable = ManifestAttestationSignable {
            manifest: &manifest.payload,
            attestation: &attestation.payload,
        };

        let mut verified_pubkey: Option<[u8; 32]> = None;
        let mut skipped_revoked_pubkey = false;
        let mut last_error: Option<String> = None;

        for curator in candidates {
            if !curator.algorithm.eq_ignore_ascii_case(ALGORITHM_ED25519) {
                last_error = Some(format!("unsupported algorithm {}", curator.algorithm));
                continue;
            }
            match verifying_key_from_hex(&curator.public_key) {
                Ok(vk) => {
                    let bytes = vk.to_bytes();
                    if revoked_pubkeys.contains(&bytes) {
                        skipped_revoked_pubkey = true;
                        continue;
                    }
                    match verify_domain_payload(DOMAIN_MANIFEST, &signable, &attestation.sig, &vk) {
                        Ok(()) => {
                            verified_pubkey = Some(bytes);
                            break;
                        }
                        Err(err) => {
                            last_error = Some(err.to_string());
                        }
                    }
                }
                Err(err) => {
                    last_error = Some(err.to_string());
                }
            }
        }

        if let Some(pubkey_bytes) = verified_pubkey {
            if seen_pubkeys.insert(pubkey_bytes) {
                valid_curators.push(attestation.payload.key_id.clone());
            } else {
                warnings.push(format!("duplicate attestation from curator key {key_id}"));
            }
        } else if skipped_revoked_pubkey {
            warnings.push(format!(
                "skipped attestation from revoked public key for {key_id}"
            ));
        } else if let Some(err) = last_error {
            warnings.push(format!(
                "invalid attestation signature from {key_id}: {err}"
            ));
        }
    }

    let status = if required_quorum == 0 {
        warnings.push("source quorum manifest_required must be at least 1".to_string());
        TrustStatus::InsufficientQuorum
    } else if valid_curators.len() >= required_quorum {
        TrustStatus::Verified
    } else {
        TrustStatus::InsufficientQuorum
    };

    TrustReport {
        status,
        valid_curators,
        required_quorum,
        revocation_reason: None,
        warnings,
    }
}

pub fn verify_critical_files(
    install_dir: &Path,
    manifest: &ManifestDocument,
) -> Result<(), TrustError> {
    let canonical_root = fs::canonicalize(install_dir)?;

    for critical_file in &manifest.payload.distribution.critical_files {
        validate_safe_relative_path(&critical_file.path)?;
        let candidate = canonical_root.join(&critical_file.path);
        let canonical_file = fs::canonicalize(&candidate)?;

        if !canonical_file.starts_with(&canonical_root)
            || canonical_file == canonical_root
            || !canonical_file.is_file()
        {
            return Err(SpecError::UnsafePath(critical_file.path.clone()).into());
        }

        let actual = sha256_file(&canonical_file)?;
        if !actual.eq_ignore_ascii_case(&critical_file.sha256) {
            return Err(TrustError::HashMismatch {
                path: critical_file.path.clone(),
                expected: critical_file.sha256.clone(),
                actual,
            });
        }
    }

    Ok(())
}
