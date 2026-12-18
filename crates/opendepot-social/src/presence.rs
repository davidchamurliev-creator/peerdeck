use crate::error::SocialError;
use chrono::{DateTime, Duration, Utc};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const DOMAIN_PRESENCE: &[u8] = b"peerdeck-v1:presence:";
pub const DEFAULT_MAX_PRESENCE_AGE_SECS: i64 = 300;
pub const MAX_FUTURE_SKEW_SECS: i64 = 60;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PresenceActivity {
    Online,
    Playing {
        game_id: String,
        game_title: String,
        started_at: DateTime<Utc>,
    },
    Away,
    #[default]
    Offline,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PresenceHeartbeatPayload {
    pub node_id: String,
    pub display_name: String,
    pub activity: PresenceActivity,
    pub shared_games_count: usize,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SignedPresenceHeartbeat {
    pub payload: PresenceHeartbeatPayload,
    pub public_key_hex: String,
    pub signature_hex: String,
}

pub fn generate_signing_key() -> SigningKey {
    SigningKey::generate(&mut OsRng)
}

pub fn signing_key_from_hex(secret_hex: &str) -> Result<SigningKey, SocialError> {
    let bytes = hex::decode(secret_hex.trim())
        .map_err(|err| SocialError::InvalidHex(err.to_string()))?;
    let key_bytes: [u8; 32] = bytes.try_into().map_err(|_| {
        SocialError::InvalidKey("expected 32-byte ed25519 secret key".to_string())
    })?;
    Ok(SigningKey::from_bytes(&key_bytes))
}

pub fn verifying_key_from_hex(public_hex: &str) -> Result<VerifyingKey, SocialError> {
    let bytes = hex::decode(public_hex.trim())
        .map_err(|err| SocialError::InvalidHex(err.to_string()))?;
    let key_bytes: [u8; 32] = bytes.try_into().map_err(|_| {
        SocialError::InvalidKey("expected 32-byte ed25519 public key".to_string())
    })?;
    let key = VerifyingKey::from_bytes(&key_bytes)
        .map_err(|err| SocialError::InvalidKey(err.to_string()))?;
    if key.is_weak() {
        return Err(SocialError::InvalidKey(
            "weak ed25519 public key".to_string(),
        ));
    }
    Ok(key)
}

fn write_canonical_value(value: &Value, out: &mut Vec<u8>) -> Result<(), SocialError> {
    match value {
        Value::Null => out.extend_from_slice(b"null"),
        Value::Bool(true) => out.extend_from_slice(b"true"),
        Value::Bool(false) => out.extend_from_slice(b"false"),
        Value::Number(num) => serde_json::to_writer(&mut *out, num)?,
        Value::String(s) => serde_json::to_writer(&mut *out, s)?,
        Value::Array(items) => {
            out.push(b'[');
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push(b',');
                }
                write_canonical_value(item, out)?;
            }
            out.push(b']');
        }
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by_key(|(a, _)| *a);
            out.push(b'{');
            for (idx, (key, val)) in entries.into_iter().enumerate() {
                if idx > 0 {
                    out.push(b',');
                }
                serde_json::to_writer(&mut *out, key)?;
                out.push(b':');
                write_canonical_value(val, out)?;
            }
            out.push(b'}');
        }
    }
    Ok(())
}

pub fn canonical_json_bytes<T: Serialize>(value: &T) -> Result<Vec<u8>, SocialError> {
    let json_value = serde_json::to_value(value)?;
    let mut out = Vec::new();
    write_canonical_value(&json_value, &mut out)?;
    Ok(out)
}

fn presence_signing_message(payload: &PresenceHeartbeatPayload) -> Result<Vec<u8>, SocialError> {
    let canonical = canonical_json_bytes(payload)?;
    let mut message = Vec::with_capacity(DOMAIN_PRESENCE.len() + canonical.len());
    message.extend_from_slice(DOMAIN_PRESENCE);
    message.extend_from_slice(&canonical);
    Ok(message)
}

pub fn sign_presence(
    payload: PresenceHeartbeatPayload,
    signing_key: &SigningKey,
) -> Result<SignedPresenceHeartbeat, SocialError> {
    if payload.node_id.trim().is_empty() {
        return Err(SocialError::InvalidField {
            field: "node_id".to_string(),
            reason: "must not be empty".to_string(),
        });
    }
    let message = presence_signing_message(&payload)?;
    let signature = signing_key.sign(&message);
    let public_key_hex = hex::encode(signing_key.verifying_key().to_bytes());
    let signature_hex = hex::encode(signature.to_bytes());
    Ok(SignedPresenceHeartbeat {
        payload,
        public_key_hex,
        signature_hex,
    })
}

pub fn verify_presence(
    heartbeat: &SignedPresenceHeartbeat,
    now: DateTime<Utc>,
    max_age_secs: i64,
) -> Result<(), SocialError> {
    if max_age_secs < 0 {
        return Err(SocialError::InvalidField {
            field: "max_age_secs".to_string(),
            reason: "must be non-negative".to_string(),
        });
    }
    let max_age = Duration::try_seconds(max_age_secs).ok_or_else(|| SocialError::InvalidField {
        field: "max_age_secs".to_string(),
        reason: "value out of range".to_string(),
    })?;
    if heartbeat.payload.node_id.trim().is_empty() {
        return Err(SocialError::InvalidField {
            field: "node_id".to_string(),
            reason: "must not be empty".to_string(),
        });
    }
    let verifying_key = verifying_key_from_hex(&heartbeat.public_key_hex)?;
    let sig_vec = hex::decode(heartbeat.signature_hex.trim())
        .map_err(|err| SocialError::InvalidHex(err.to_string()))?;
    let sig_bytes: [u8; 64] = sig_vec.try_into().map_err(|_| {
        SocialError::InvalidSignature("expected 64-byte ed25519 signature".to_string())
    })?;
    let signature = Signature::from_bytes(&sig_bytes);
    let message = presence_signing_message(&heartbeat.payload)?;
    verifying_key
        .verify_strict(&message, &signature)
        .map_err(|err| SocialError::InvalidSignature(err.to_string()))?;

    let delta = now.signed_duration_since(heartbeat.payload.timestamp);
    if delta > max_age {
        return Err(SocialError::StalePresence {
            age_secs: delta.num_seconds(),
            max_age_secs,
        });
    }
    if delta < -Duration::seconds(MAX_FUTURE_SKEW_SECS) {
        return Err(SocialError::FuturePresence {
            skew_secs: (-delta).num_seconds(),
            max_skew_secs: MAX_FUTURE_SKEW_SECS,
        });
    }
    Ok(())
}
