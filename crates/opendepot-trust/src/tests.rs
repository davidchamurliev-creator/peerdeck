use crate::{
    KeyPairFile, TrustError, canonical_json_bytes, create_attestation, evaluate_manifest,
    generate_keypair, sha256_bytes, sha256_file, sign_catalog, sign_domain_payload,
    sign_revocations, sign_source, signing_key_from_hex, verify_catalog, verify_critical_files,
    verify_domain_payload, verify_revocations, verify_source, verifying_key_from_hex,
};
use chrono::{DateTime, Duration, Utc};
use ed25519_dalek::SigningKey;
use opendepot_spec::{
    AttestationPayload, CatalogDocument, CatalogEntry, CatalogPayload, CheckRecord, CriticalFile,
    CuratorKey, DOMAIN_CATALOG, DOMAIN_MANIFEST, DOMAIN_REVOCATIONS, DOMAIN_SOURCE,
    DistributionInfo, ExternalIds, GameMetadata, LaunchConfig, ManifestDocument, ManifestPayload,
    QuorumPolicy, RevocationList, RevocationPayload, RevokedKey, RevokedRelease, RootKey,
    SCHEMA_VERSION, SignatureEntry, SourceDocument, SourcePayload, SpecError, TransportsConfig,
    TrustStatus, TrustSummary,
};
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("opendepot-trust-{prefix}-{pid}-{id}"));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct TestFixture {
    now: DateTime<Utc>,
    root_kp: KeyPairFile,
    root_sk: SigningKey,
    curators: Vec<(KeyPairFile, SigningKey)>,
    source: SourceDocument,
}

impl TestFixture {
    fn new() -> Self {
        let now = DateTime::parse_from_rfc3339("2026-06-01T12:00:00Z")
            .expect("valid timestamp")
            .with_timezone(&Utc);
        let root_kp = generate_keypair("root-1", "root");
        let root_sk = signing_key_from_hex(&root_kp.secret_key).expect("root sk");

        let mut curators = Vec::new();
        let mut curator_keys = Vec::new();
        for idx in 1..=3 {
            let key_id = format!("curator-{idx}");
            let kp = generate_keypair(&key_id, "curator");
            let sk = signing_key_from_hex(&kp.secret_key).expect("curator sk");
            curator_keys.push(CuratorKey {
                key_id: kp.key_id.clone(),
                label: format!("Curator {idx}"),
                algorithm: kp.algorithm.clone(),
                public_key: kp.public_key.clone(),
            });
            curators.push((kp, sk));
        }

        let source_payload = SourcePayload {
            schema_version: SCHEMA_VERSION,
            source_id: "org.opendepot.official".to_string(),
            name: "OpenDepot Official".to_string(),
            description: "Official curated game catalog".to_string(),
            seq: 10,
            expires_at: now + Duration::days(30),
            quorum: QuorumPolicy {
                manifest_required: 2,
                revocation_required: 2,
                catalog_required: 2,
            },
            root_keys: vec![RootKey {
                key_id: root_kp.key_id.clone(),
                algorithm: root_kp.algorithm.clone(),
                public_key: root_kp.public_key.clone(),
            }],
            curator_keys,
            transports: TransportsConfig {
                https_mirrors: vec!["https://mirror.example.org".to_string()],
                dht_bep44: None,
                iroh_node_id: None,
            },
        };

        let source = sign_source(source_payload, &root_kp.key_id, &root_sk).expect("sign source");

        Self {
            now,
            root_kp,
            root_sk,
            curators,
            source,
        }
    }

    fn sample_manifest_payload(&self, critical_files: Vec<CriticalFile>) -> ManifestPayload {
        ManifestPayload {
            schema_version: SCHEMA_VERSION,
            source_id: self.source.payload.source_id.clone(),
            game_id: "open-arena".to_string(),
            title: "Open Arena".to_string(),
            version: "1.2.3".to_string(),
            platform: "linux-x86_64".to_string(),
            release_date: self.now - Duration::days(2),
            metadata: GameMetadata {
                summary: "Open source arena shooter".to_string(),
                genres: vec!["fps".to_string()],
                license: "GPL-2.0".to_string(),
                external_ids: ExternalIds::default(),
                cover_url: None,
                hero_url: None,
                logo_url: None,
            },
            distribution: DistributionInfo {
                protocol: "bittorrent".to_string(),
                infohash_v1: Some("0123456789abcdef0123456789abcdef01234567".to_string()),
                infohash_v2: None,
                torrent_url: None,
                magnet_uri: None,
                iroh_node_id: None,
                web_seeds: Vec::new(),
                total_size_bytes: 1024,
                critical_files,
                files_manifest: Vec::new(),
            },
            launch: LaunchConfig {
                executable: "bin/game".to_string(),
                args: vec!["--fullscreen".to_string()],
                working_dir: ".".to_string(),
                env: BTreeMap::new(),
                prerequisites: Vec::new(),
                linux_compat: None,
                save_paths: Vec::new(),
            },
            mods: Vec::new(),
        }
    }

    fn attest(&self, manifest_payload: &ManifestPayload, curator_idx: usize) -> opendepot_spec::Attestation {
        let (kp, sk) = &self.curators[curator_idx];
        let att_payload = AttestationPayload {
            key_id: kp.key_id.clone(),
            checked_at: self.now - Duration::hours(1),
            checks: vec![CheckRecord {
                tool: "clamav".to_string(),
                version: Some("1.4.0".to_string()),
                result: "clean".to_string(),
            }],
            notes: Some("verified build".to_string()),
        };
        create_attestation(manifest_payload, att_payload, sk).expect("create attestation")
    }

    fn sample_catalog(&self, seq: u64, expires_at: DateTime<Utc>, signers: &[usize]) -> CatalogDocument {
        let payload = CatalogPayload {
            schema_version: SCHEMA_VERSION,
            source_id: self.source.payload.source_id.clone(),
            seq,
            expires_at,
            entries: vec![CatalogEntry {
                game_id: "open-arena".to_string(),
                title: "Open Arena".to_string(),
                version: "1.2.3".to_string(),
                platform: "linux-x86_64".to_string(),
                summary: "Open source arena shooter".to_string(),
                genres: vec!["fps".to_string()],
                license: "GPL-2.0".to_string(),
                cover_url: None,
                hero_url: None,
                total_size_bytes: 1024,
                manifest_path: "manifests/open-arena/1.2.3.json".to_string(),
                manifest_sha256: sha256_bytes(b"manifest"),
                trust_summary: TrustSummary {
                    quorum_met: true,
                    valid_attestations: 2,
                    required_attestations: 2,
                    revoked: false,
                    curators: vec!["curator-1".to_string(), "curator-2".to_string()],
                },
            }],
        };

        let mut signatures = Vec::new();
        for &idx in signers {
            let (kp, sk) = &self.curators[idx];
            let sig = sign_domain_payload(DOMAIN_CATALOG, &payload, sk).expect("sign catalog");
            signatures.push(SignatureEntry {
                key_id: kp.key_id.clone(),
                sig,
            });
        }

        CatalogDocument {
            payload,
            signatures,
        }
    }

    fn sample_revocations(
        &self,
        seq: u64,
        expires_at: DateTime<Utc>,
        revoked_releases: Vec<RevokedRelease>,
        revoked_keys: Vec<RevokedKey>,
        signers: &[usize],
    ) -> RevocationList {
        let payload = RevocationPayload {
            schema_version: SCHEMA_VERSION,
            source_id: self.source.payload.source_id.clone(),
            seq,
            expires_at,
            revoked_releases,
            revoked_keys,
        };

        let mut signatures = Vec::new();
        for &idx in signers {
            let (kp, sk) = &self.curators[idx];
            let sig =
                sign_domain_payload(DOMAIN_REVOCATIONS, &payload, sk).expect("sign revocations");
            signatures.push(SignatureEntry {
                key_id: kp.key_id.clone(),
                sig,
            });
        }

        RevocationList {
            payload,
            signatures,
        }
    }
}

#[test]
fn happy_path_quorum_two_of_three_verified() {
    let fixture = TestFixture::new();
    let pinned = vec![fixture.root_kp.public_key.clone()];
    verify_source(&fixture.source, Some(&pinned), Some(10), fixture.now).expect("valid source");

    let catalog = fixture.sample_catalog(5, fixture.now + Duration::days(7), &[0, 1]);
    verify_catalog(&fixture.source, &catalog, None, Some(5), fixture.now).expect("valid catalog");

    let revocations = fixture.sample_revocations(
        3,
        fixture.now + Duration::days(7),
        Vec::new(),
        Vec::new(),
        &[0, 2],
    );
    verify_revocations(&fixture.source, &revocations, Some(3), fixture.now)
        .expect("valid revocations");

    let manifest_payload = fixture.sample_manifest_payload(Vec::new());
    let att1 = fixture.attest(&manifest_payload, 0);
    let att2 = fixture.attest(&manifest_payload, 1);
    let manifest = ManifestDocument {
        payload: manifest_payload,
        attestations: vec![att1, att2],
    };

    let report = evaluate_manifest(&fixture.source, &manifest, Some(&revocations), fixture.now);
    assert_eq!(report.status, TrustStatus::Verified);
    assert_eq!(report.required_quorum, 2);
    assert_eq!(report.valid_curators, vec!["curator-1", "curator-2"]);
    assert!(report.revocation_reason.is_none());
    assert!(report.warnings.is_empty());
}

#[test]
fn insufficient_quorum_single_curator_rejected() {
    let fixture = TestFixture::new();
    let manifest_payload = fixture.sample_manifest_payload(Vec::new());
    let att1 = fixture.attest(&manifest_payload, 0);
    let manifest = ManifestDocument {
        payload: manifest_payload,
        attestations: vec![att1],
    };

    let report = evaluate_manifest(&fixture.source, &manifest, None, fixture.now);
    assert_eq!(report.status, TrustStatus::InsufficientQuorum);
    assert_eq!(report.valid_curators, vec!["curator-1"]);
    assert_eq!(report.required_quorum, 2);

    let single_signed_catalog = sign_catalog(
        fixture
            .sample_catalog(5, fixture.now + Duration::days(1), &[])
            .payload,
        &fixture.curators[0].0.key_id,
        &fixture.curators[0].1,
    )
    .expect("sign catalog");
    let catalog_err = verify_catalog(
        &fixture.source,
        &single_signed_catalog,
        None,
        None,
        fixture.now,
    )
    .expect_err("single signature catalog must fail");
    assert!(matches!(
        catalog_err,
        TrustError::InsufficientQuorum {
            valid: 1,
            required: 2
        }
    ));

    let single_signed_rev = sign_revocations(
        fixture
            .sample_revocations(
                3,
                fixture.now + Duration::days(1),
                Vec::new(),
                Vec::new(),
                &[],
            )
            .payload,
        &fixture.curators[0].0.key_id,
        &fixture.curators[0].1,
    )
    .expect("sign revocations");
    let rev_err = verify_revocations(&fixture.source, &single_signed_rev, None, fixture.now)
        .expect_err("single signature revocation list must fail");
    assert!(matches!(
        rev_err,
        TrustError::InsufficientQuorum {
            valid: 1,
            required: 2
        }
    ));
}

#[test]
fn duplicate_attestation_by_same_curator_does_not_count_twice() {
    let fixture = TestFixture::new();
    let manifest_payload = fixture.sample_manifest_payload(Vec::new());
    let att1 = fixture.attest(&manifest_payload, 0);
    let att1_dup = fixture.attest(&manifest_payload, 0);
    let manifest = ManifestDocument {
        payload: manifest_payload,
        attestations: vec![att1, att1_dup],
    };

    let report = evaluate_manifest(&fixture.source, &manifest, None, fixture.now);
    assert_eq!(report.status, TrustStatus::InsufficientQuorum);
    assert_eq!(report.valid_curators.len(), 1);
    assert_eq!(report.valid_curators[0], "curator-1");
    assert!(
        report
            .warnings
            .iter()
            .any(|warning| warning.contains("duplicate"))
    );

    let dup_catalog = fixture.sample_catalog(5, fixture.now + Duration::days(1), &[0, 0]);
    let err = verify_catalog(&fixture.source, &dup_catalog, None, None, fixture.now)
        .expect_err("duplicate curator signature in catalog must not meet quorum");
    assert!(matches!(
        err,
        TrustError::InsufficientQuorum {
            valid: 1,
            required: 2
        }
    ));
}

#[test]
fn tampered_manifest_field_breaks_signatures() {
    let fixture = TestFixture::new();
    let manifest_payload = fixture.sample_manifest_payload(Vec::new());
    let att1 = fixture.attest(&manifest_payload, 0);
    let att2 = fixture.attest(&manifest_payload, 1);

    let mut tampered_payload = manifest_payload;
    tampered_payload.title = "Open Arenb".to_string();

    let manifest = ManifestDocument {
        payload: tampered_payload,
        attestations: vec![att1, att2],
    };

    let report = evaluate_manifest(&fixture.source, &manifest, None, fixture.now);
    assert_eq!(report.status, TrustStatus::InsufficientQuorum);
    assert!(report.valid_curators.is_empty());
    assert_eq!(report.warnings.len(), 2);

    let mut tampered_source = fixture.source.clone();
    tampered_source.payload.name = "OpenDepot Officiam".to_string();
    let source_err = verify_source(&tampered_source, None, None, fixture.now)
        .expect_err("tampered source must fail signature verification");
    assert!(matches!(source_err, TrustError::InvalidSignature(_)));
}

#[test]
fn domain_separation_prevents_cross_domain_signature_replay() {
    let kp = generate_keypair("key-1", "curator");
    let sk = signing_key_from_hex(&kp.secret_key).expect("sk");
    let vk = verifying_key_from_hex(&kp.public_key).expect("vk");

    let payload = json!({
        "seq": 42,
        "source_id": "org.opendepot.test"
    });

    let catalog_sig = sign_domain_payload(DOMAIN_CATALOG, &payload, &sk).expect("sign");
    verify_domain_payload(DOMAIN_CATALOG, &payload, &catalog_sig, &vk)
        .expect("same domain verifies");

    let err_source = verify_domain_payload(DOMAIN_SOURCE, &payload, &catalog_sig, &vk)
        .expect_err("catalog signature must not verify under source domain");
    assert!(matches!(err_source, TrustError::InvalidSignature(_)));

    let err_manifest = verify_domain_payload(DOMAIN_MANIFEST, &payload, &catalog_sig, &vk)
        .expect_err("catalog signature must not verify under manifest domain");
    assert!(matches!(err_manifest, TrustError::InvalidSignature(_)));

    let err_revocations = verify_domain_payload(DOMAIN_REVOCATIONS, &payload, &catalog_sig, &vk)
        .expect_err("catalog signature must not verify under revocations domain");
    assert!(matches!(err_revocations, TrustError::InvalidSignature(_)));
}

#[test]
fn revoked_release_returns_revoked_status_with_exact_reason() {
    let fixture = TestFixture::new();
    let manifest_payload = fixture.sample_manifest_payload(Vec::new());
    let att1 = fixture.attest(&manifest_payload, 0);
    let att2 = fixture.attest(&manifest_payload, 1);
    let manifest = ManifestDocument {
        payload: manifest_payload,
        attestations: vec![att1, att2],
    };

    let reason = "compromised upstream binary detected";
    let revocations = fixture.sample_revocations(
        4,
        fixture.now + Duration::days(7),
        vec![RevokedRelease {
            game_id: "open-arena".to_string(),
            version: "1.2.3".to_string(),
            platform: "linux-x86_64".to_string(),
            reason: reason.to_string(),
            revoked_at: fixture.now - Duration::minutes(10),
        }],
        Vec::new(),
        &[0, 1],
    );

    let report = evaluate_manifest(&fixture.source, &manifest, Some(&revocations), fixture.now);
    assert_eq!(report.status, TrustStatus::Revoked);
    assert_eq!(report.revocation_reason.as_deref(), Some(reason));
}

#[test]
fn revoked_curator_key_drops_quorum_below_threshold() {
    let fixture = TestFixture::new();
    let manifest_payload = fixture.sample_manifest_payload(Vec::new());
    let att1 = fixture.attest(&manifest_payload, 0);
    let att2 = fixture.attest(&manifest_payload, 1);
    let manifest = ManifestDocument {
        payload: manifest_payload,
        attestations: vec![att1, att2],
    };

    let revocations = fixture.sample_revocations(
        4,
        fixture.now + Duration::days(7),
        Vec::new(),
        vec![RevokedKey {
            key_id: "curator-2".to_string(),
            reason: "key leaked".to_string(),
            revoked_at: fixture.now - Duration::minutes(30),
        }],
        &[0, 2],
    );

    let report = evaluate_manifest(&fixture.source, &manifest, Some(&revocations), fixture.now);
    assert_eq!(report.status, TrustStatus::InsufficientQuorum);
    assert_eq!(report.valid_curators, vec!["curator-1"]);
    assert_eq!(report.required_quorum, 2);

    let catalog = fixture.sample_catalog(5, fixture.now + Duration::days(7), &[0, 1]);
    let catalog_err = verify_catalog(
        &fixture.source,
        &catalog,
        Some(&revocations),
        None,
        fixture.now,
    )
    .expect_err("revoked curator signature must not count in catalog verification");
    assert!(matches!(
        catalog_err,
        TrustError::InsufficientQuorum {
            valid: 1,
            required: 2
        }
    ));
}

#[test]
fn rollback_attack_rejected_on_source_catalog_and_revocations() {
    let fixture = TestFixture::new();

    let source_err = verify_source(&fixture.source, None, Some(11), fixture.now)
        .expect_err("source rollback must fail");
    assert!(matches!(
        source_err,
        TrustError::Rollback {
            expected_min: 11,
            got: 10
        }
    ));

    let catalog = fixture.sample_catalog(4, fixture.now + Duration::days(7), &[0, 1]);
    let catalog_err = verify_catalog(&fixture.source, &catalog, None, Some(5), fixture.now)
        .expect_err("catalog rollback must fail");
    assert!(matches!(
        catalog_err,
        TrustError::Rollback {
            expected_min: 5,
            got: 4
        }
    ));

    let revocations = fixture.sample_revocations(
        2,
        fixture.now + Duration::days(7),
        Vec::new(),
        Vec::new(),
        &[0, 1],
    );
    let rev_err = verify_revocations(&fixture.source, &revocations, Some(3), fixture.now)
        .expect_err("revocations rollback must fail");
    assert!(matches!(
        rev_err,
        TrustError::Rollback {
            expected_min: 3,
            got: 2
        }
    ));
}

#[test]
fn expired_documents_rejected() {
    let fixture = TestFixture::new();
    let expired_time = fixture.now - Duration::seconds(1);

    let mut expired_source_payload = fixture.source.payload.clone();
    expired_source_payload.expires_at = expired_time;
    let expired_source = sign_source(
        expired_source_payload,
        &fixture.root_kp.key_id,
        &fixture.root_sk,
    )
    .expect("sign expired source");

    let source_err = verify_source(&expired_source, None, None, fixture.now)
        .expect_err("expired source must fail");
    assert!(matches!(source_err, TrustError::Expired(_)));

    let manifest_payload = fixture.sample_manifest_payload(Vec::new());
    let att1 = fixture.attest(&manifest_payload, 0);
    let att2 = fixture.attest(&manifest_payload, 1);
    let manifest = ManifestDocument {
        payload: manifest_payload,
        attestations: vec![att1, att2],
    };
    let report = evaluate_manifest(&expired_source, &manifest, None, fixture.now);
    assert_eq!(report.status, TrustStatus::Expired);

    let expired_catalog = fixture.sample_catalog(5, expired_time, &[0, 1]);
    let catalog_err = verify_catalog(&fixture.source, &expired_catalog, None, None, fixture.now)
        .expect_err("expired catalog must fail");
    assert!(matches!(catalog_err, TrustError::Expired(_)));

    let expired_revocations =
        fixture.sample_revocations(3, expired_time, Vec::new(), Vec::new(), &[0, 1]);
    let rev_err = verify_revocations(&fixture.source, &expired_revocations, None, fixture.now)
        .expect_err("expired revocations must fail");
    assert!(matches!(rev_err, TrustError::Expired(_)));
}

#[test]
fn pinned_root_key_prevents_rogue_self_signed_source() {
    let fixture = TestFixture::new();
    let attacker_kp = generate_keypair("root-1", "root");
    let attacker_sk = signing_key_from_hex(&attacker_kp.secret_key).expect("attacker sk");

    let mut rogue_payload = fixture.source.payload.clone();
    rogue_payload.root_keys = vec![RootKey {
        key_id: attacker_kp.key_id.clone(),
        algorithm: attacker_kp.algorithm.clone(),
        public_key: attacker_kp.public_key.clone(),
    }];
    let rogue_source =
        sign_source(rogue_payload, &attacker_kp.key_id, &attacker_sk).expect("sign rogue");

    let pinned = vec![fixture.root_kp.public_key.clone()];
    let err = verify_source(&rogue_source, Some(&pinned), None, fixture.now)
        .expect_err("rogue root key must be rejected against pinned root key");
    assert!(matches!(err, TrustError::InvalidSignature(_)));
}

#[test]
fn verify_critical_files_accepts_valid_and_rejects_traversal_and_symlink_escape() {
    let fixture = TestFixture::new();
    let install_dir = TempDir::new("install");
    let outside_dir = TempDir::new("outside");

    let bin_dir = install_dir.path().join("bin");
    fs::create_dir_all(&bin_dir).expect("create bin dir");
    let game_bin = bin_dir.join("game");
    let game_bytes = b"ELF-legit-game-binary";
    fs::write(&game_bin, game_bytes).expect("write game bin");
    let expected_hash = sha256_bytes(game_bytes);
    assert_eq!(sha256_file(&game_bin).expect("sha256 file"), expected_hash);

    let ok_manifest = ManifestDocument {
        payload: fixture.sample_manifest_payload(vec![CriticalFile {
            path: "bin/game".to_string(),
            sha256: expected_hash.to_uppercase(),
        }]),
        attestations: Vec::new(),
    };
    verify_critical_files(install_dir.path(), &ok_manifest)
        .expect("matching case-insensitive hash passes");

    let traversal_manifest = ManifestDocument {
        payload: fixture.sample_manifest_payload(vec![CriticalFile {
            path: "../../evil.exe".to_string(),
            sha256: expected_hash.clone(),
        }]),
        attestations: Vec::new(),
    };
    let traversal_err = verify_critical_files(install_dir.path(), &traversal_manifest)
        .expect_err("path traversal must be rejected");
    assert!(matches!(
        traversal_err,
        TrustError::Spec(SpecError::UnsafePath(_))
    ));

    let outside_secret = outside_dir.path().join("secret.bin");
    let secret_bytes = b"outside-secret-file";
    fs::write(&outside_secret, secret_bytes).expect("write outside secret");
    let secret_hash = sha256_bytes(secret_bytes);

    let symlink_path = bin_dir.join("escape.bin");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside_secret, &symlink_path).expect("create symlink");
    #[cfg(windows)]
    std::os::windows::fs::symlink_file(&outside_secret, &symlink_path).expect("create symlink");

    let symlink_manifest = ManifestDocument {
        payload: fixture.sample_manifest_payload(vec![CriticalFile {
            path: "bin/escape.bin".to_string(),
            sha256: secret_hash,
        }]),
        attestations: Vec::new(),
    };
    let symlink_err = verify_critical_files(install_dir.path(), &symlink_manifest)
        .expect_err("symlink escape outside install_dir must be rejected");
    assert!(matches!(
        symlink_err,
        TrustError::Spec(SpecError::UnsafePath(_))
    ));
}

#[test]
fn tampered_critical_file_byte_returns_hash_mismatch() {
    let fixture = TestFixture::new();
    let install_dir = TempDir::new("tamper");
    let bin_dir = install_dir.path().join("bin");
    fs::create_dir_all(&bin_dir).expect("create bin dir");

    let game_bin = bin_dir.join("game");
    let original_bytes = b"authentic-payload-0001";
    let expected_hash = sha256_bytes(original_bytes);
    let tampered_bytes = b"authentic-payload-0002";
    let actual_hash = sha256_bytes(tampered_bytes);
    fs::write(&game_bin, tampered_bytes).expect("write tampered binary");

    let manifest = ManifestDocument {
        payload: fixture.sample_manifest_payload(vec![CriticalFile {
            path: "bin/game".to_string(),
            sha256: expected_hash.clone(),
        }]),
        attestations: Vec::new(),
    };

    let err = verify_critical_files(install_dir.path(), &manifest)
        .expect_err("tampered file must fail hash verification");
    assert!(matches!(
        err,
        TrustError::HashMismatch {
            path,
            expected,
            actual,
        } if path == "bin/game" && expected == expected_hash && actual == actual_hash
    ));
}

#[test]
fn canonical_json_is_key_order_independent_and_rejects_bad_hex() {
    let a = json!({"b": 1, "a": {"d": 2, "c": 3}});
    let b = json!({"a": {"c": 3, "d": 2}, "b": 1});
    assert_eq!(
        canonical_json_bytes(&a).expect("canonical a"),
        canonical_json_bytes(&b).expect("canonical b")
    );

    assert!(matches!(
        signing_key_from_hex("not-hex"),
        Err(TrustError::InvalidHex(_))
    ));
    assert!(matches!(
        signing_key_from_hex("abcd"),
        Err(TrustError::InvalidKey(_))
    ));
    assert!(matches!(
        verifying_key_from_hex("abcd"),
        Err(TrustError::InvalidKey(_))
    ));
}
