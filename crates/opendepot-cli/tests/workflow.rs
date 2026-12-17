use opendepot_spec::ManifestDocument;
use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::tempdir;

fn opendepot_bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_peerdeck-cli"))
}

fn run_ok(args: &[&str]) -> String {
    let output = opendepot_bin()
        .args(args)
        .output()
        .expect("failed to spawn opendepot");
    assert!(
        output.status.success(),
        "command {:?} failed:\nstdout:\n{}\nstderr:\n{}",
        args,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn flagship_manifest_template_matches_spec() {
    let template_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../templates/flagship-source/examples/manifest-template.json");
    let raw = fs::read_to_string(&template_path).expect("read manifest template");
    let manifest: ManifestDocument = serde_json::from_str(&raw).expect("parse manifest template");
    manifest
        .validate_structure()
        .expect("template manifest structure valid");
    assert_eq!(manifest.payload.game_id, "openttd");
}

#[test]
fn curator_end_to_end_cli_workflow() {
    let tmp = tempdir().unwrap();
    let keys_dir = tmp.path().join("keys");
    let source_dir = tmp.path().join("source");
    let game_dir = tmp.path().join("game-staging");
    fs::create_dir_all(&game_dir).unwrap();
    fs::write(game_dir.join("game.sh"), b"#!/bin/sh\necho hello\n").unwrap();
    fs::write(game_dir.join("assets.bin"), vec![42u8; 4096]).unwrap();

    let root_out = keys_dir.join("root");
    let c1_out = keys_dir.join("curator-1");
    let c2_out = keys_dir.join("curator-2");
    let dht_out = keys_dir.join("dht");

    run_ok(&[
        "keygen",
        "--id",
        "root-1",
        "--role",
        "root",
        "--out",
        root_out.to_str().unwrap(),
    ]);
    run_ok(&[
        "keygen",
        "--id",
        "curator-1",
        "--role",
        "curator",
        "--out",
        c1_out.to_str().unwrap(),
    ]);
    run_ok(&[
        "keygen",
        "--id",
        "curator-2",
        "--role",
        "curator",
        "--out",
        c2_out.to_str().unwrap(),
    ]);
    run_ok(&[
        "keygen",
        "--id",
        "dht-1",
        "--role",
        "dht",
        "--out",
        dht_out.to_str().unwrap(),
    ]);

    let root_key = keys_dir.join("root.key.json");
    let c1_pub = keys_dir.join("curator-1.pub.json");
    let c2_pub = keys_dir.join("curator-2.pub.json");
    let c1_key = keys_dir.join("curator-1.key.json");
    let c2_key = keys_dir.join("curator-2.key.json");
    let dht_pub = keys_dir.join("dht.pub.json");

    let curator_pubs = format!("{},{}", c1_pub.display(), c2_pub.display());

    run_ok(&[
        "source",
        "init",
        "--dir",
        source_dir.to_str().unwrap(),
        "--id",
        "org.opendepot.test",
        "--name",
        "Test Source",
        "--description",
        "CLI integration test source",
        "--quorum",
        "2",
        "--root-key",
        root_key.to_str().unwrap(),
        "--curator-keys",
        &curator_pubs,
        "--mirror",
        "https://example.invalid/source",
        "--dht-key",
        dht_pub.to_str().unwrap(),
    ]);

    run_ok(&[
        "pack",
        "--input",
        game_dir.to_str().unwrap(),
        "--out-source",
        source_dir.to_str().unwrap(),
        "--game-id",
        "tiny-sim",
        "--title",
        "Tiny Sim",
        "--version",
        "1.0.0",
        "--platform",
        "linux-x86_64",
        "--executable",
        "game.sh",
        "--summary",
        "Tiny simulation test game",
        "--genres",
        "Simulation,Indie",
        "--license",
        "MIT",
    ]);

    let manifest_path = source_dir.join("manifests/tiny-sim/1.0.0.json");
    assert!(manifest_path.is_file());

    let fail_quorum = opendepot_bin()
        .args([
            "catalog",
            "build",
            "--source-dir",
            source_dir.to_str().unwrap(),
            "--curator-key",
            c1_key.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!fail_quorum.status.success());

    run_ok(&[
        "sign",
        "--manifest",
        manifest_path.to_str().unwrap(),
        "--curator-key",
        c1_key.to_str().unwrap(),
        "--tool",
        "sha256-audit",
        "--notes",
        "Checked hashes",
    ]);
    run_ok(&[
        "sign",
        "--manifest",
        manifest_path.to_str().unwrap(),
        "--curator-key",
        c2_key.to_str().unwrap(),
        "--tool",
        "clamav",
        "--notes",
        "Clean scan",
    ]);

    let bundle_path = tmp.path().join("catalog-bundle.torrent");
    let build_stdout = run_ok(&[
        "catalog",
        "build",
        "--source-dir",
        source_dir.to_str().unwrap(),
        "--curator-key",
        c1_key.to_str().unwrap(),
        "--out-bundle-torrent",
        bundle_path.to_str().unwrap(),
    ]);
    assert!(build_stdout.contains("infohash_v1="));
    assert!(build_stdout.contains("\"src_sha\""));
    assert!(bundle_path.is_file());
    assert!(source_dir.join("catalog.json").is_file());
    assert!(source_dir.join("catalog.json.zst").is_file());

    let verify_stdout = run_ok(&["verify", "--source-dir", source_dir.to_str().unwrap()]);
    assert!(verify_stdout.contains("status=ok"));

    run_ok(&[
        "revoke",
        "--source-dir",
        source_dir.to_str().unwrap(),
        "--game-id",
        "tiny-sim",
        "--version",
        "1.0.0",
        "--platform",
        "linux-x86_64",
        "--reason",
        "Test revocation",
        "--curator-key",
        c1_key.to_str().unwrap(),
    ]);

    let fail_stale_catalog = opendepot_bin()
        .args(["verify", "--source-dir", source_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(!fail_stale_catalog.status.success());

    run_ok(&[
        "catalog",
        "build",
        "--source-dir",
        source_dir.to_str().unwrap(),
        "--curator-key",
        c1_key.to_str().unwrap(),
    ]);
    run_ok(&["verify", "--source-dir", source_dir.to_str().unwrap()]);
}
