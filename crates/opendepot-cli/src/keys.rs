use anyhow::{Context, Result, anyhow};
use opendepot_trust::{
    ALGORITHM_ED25519, KeyPairFile, SigningKey, generate_keypair, signing_key_from_hex,
    verifying_key_from_hex,
};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

use crate::cli::KeyRole;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublicKeyFile {
    pub key_id: String,
    pub role: String,
    #[serde(default)]
    pub label: Option<String>,
    pub algorithm: String,
    pub public_key: String,
}

impl PublicKeyFile {
    pub fn display_label(&self) -> String {
        self.label
            .clone()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| self.key_id.clone())
    }
}

pub fn resolve_key_paths(out: &Path) -> (PathBuf, PathBuf) {
    let raw = out.to_string_lossy();
    if let Some(prefix) = raw.strip_suffix(".key.json") {
        (out.to_path_buf(), PathBuf::from(format!("{prefix}.pub.json")))
    } else if let Some(prefix) = raw.strip_suffix(".json") {
        (
            PathBuf::from(format!("{prefix}.key.json")),
            PathBuf::from(format!("{prefix}.pub.json")),
        )
    } else {
        (
            PathBuf::from(format!("{raw}.key.json")),
            PathBuf::from(format!("{raw}.pub.json")),
        )
    }
}

pub fn generate_keypair_files(
    key_id: &str,
    role: KeyRole,
    label: Option<String>,
    out: &Path,
) -> Result<(PathBuf, PathBuf, PublicKeyFile)> {
    let pair = generate_keypair(key_id, role.as_str());
    let public_doc = PublicKeyFile {
        key_id: pair.key_id.clone(),
        role: pair.role.clone(),
        label: Some(label.unwrap_or_else(|| pair.key_id.clone())),
        algorithm: ALGORITHM_ED25519.to_string(),
        public_key: pair.public_key.clone(),
    };

    let (priv_path, pub_path) = resolve_key_paths(out);
    if let Some(parent) = priv_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create directory {}", parent.display()))?;
    }

    let priv_json = serde_json::to_string_pretty(&pair)?;
    let pub_json = serde_json::to_string_pretty(&public_doc)?;

    fs::write(&priv_path, format!("{priv_json}\n"))
        .with_context(|| format!("failed to write {}", priv_path.display()))?;
    restrict_private_key_permissions(&priv_path)?;

    fs::write(&pub_path, format!("{pub_json}\n"))
        .with_context(|| format!("failed to write {}", pub_path.display()))?;

    Ok((priv_path, pub_path, public_doc))
}

#[cfg(unix)]
fn restrict_private_key_permissions(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let perms = fs::Permissions::from_mode(0o600);
    fs::set_permissions(path, perms)
        .with_context(|| format!("failed to set permissions on {}", path.display()))?;
    Ok(())
}

#[cfg(not(unix))]
fn restrict_private_key_permissions(_path: &Path) -> Result<()> {
    Ok(())
}

pub fn load_private_key(path: &Path) -> Result<(KeyPairFile, SigningKey)> {
    let raw = fs::read_to_string(path)
        .with_context(|| format!("failed to read private key {}", path.display()))?;
    let key_file: KeyPairFile = serde_json::from_str(&raw)
        .with_context(|| format!("invalid private key JSON in {}", path.display()))?;
    let signing_key = signing_key_from_hex(&key_file.secret_key)
        .with_context(|| format!("invalid secret_key in {}", path.display()))?;
    let derived_pub = hex::encode(signing_key.verifying_key().to_bytes());
    if !derived_pub.eq_ignore_ascii_case(&key_file.public_key) {
        return Err(anyhow!(
            "public_key does not match secret_key in {}",
            path.display()
        ));
    }
    Ok((key_file, signing_key))
}

pub fn load_public_key(path: &Path) -> Result<PublicKeyFile> {
    let raw = fs::read_to_string(path)
        .with_context(|| format!("failed to read public key {}", path.display()))?;
    let key_file: PublicKeyFile = serde_json::from_str(&raw)
        .with_context(|| format!("invalid public key JSON in {}", path.display()))?;
    verifying_key_from_hex(&key_file.public_key)
        .with_context(|| format!("invalid public_key in {}", path.display()))?;
    Ok(key_file)
}
