use crate::error::SocialError;
use crate::presence::canonical_json_bytes;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub const MAX_CIRCLE_MEMBERS: usize = 6;
pub const CIRCLE_INVITE_PREFIX: &str = "peerdeck-circle:";
pub const CIRCLE_ROLE_OWNER: &str = "owner";
pub const CIRCLE_ROLE_MEMBER: &str = "member";
pub const MIN_INVITE_SECRET_BYTES: usize = 16;
pub const MAX_INVITE_HEX_LEN: usize = 8192;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CircleMember {
    pub node_id: String,
    pub display_name: String,
    pub role: String,
    pub joined_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CircleConfig {
    pub circle_id: String,
    pub name: String,
    pub owner_node_id: String,
    pub members: Vec<CircleMember>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CircleInvite {
    pub circle_id: String,
    pub circle_name: String,
    pub owner_node_id: String,
    pub owner_display_name: String,
    pub invite_secret_hex: String,
    pub expires_at: DateTime<Utc>,
}

fn validate_circle_invite(invite: &CircleInvite) -> Result<(), SocialError> {
    if invite.circle_id.trim().is_empty() {
        return Err(SocialError::InvalidInvite(
            "circle_id must not be empty".to_string(),
        ));
    }
    if invite.circle_name.trim().is_empty() {
        return Err(SocialError::InvalidInvite(
            "circle_name must not be empty".to_string(),
        ));
    }
    if invite.owner_node_id.trim().is_empty() {
        return Err(SocialError::InvalidInvite(
            "owner_node_id must not be empty".to_string(),
        ));
    }
    if invite.owner_display_name.trim().is_empty() {
        return Err(SocialError::InvalidInvite(
            "owner_display_name must not be empty".to_string(),
        ));
    }
    if invite.invite_secret_hex.trim().is_empty() {
        return Err(SocialError::InvalidInvite(
            "invite_secret_hex must not be empty".to_string(),
        ));
    }
    let secret_bytes = hex::decode(&invite.invite_secret_hex)
        .map_err(|err| SocialError::InvalidInvite(format!("invalid invite secret hex: {err}")))?;
    if secret_bytes.len() < MIN_INVITE_SECRET_BYTES {
        return Err(SocialError::InvalidInvite(format!(
            "invite_secret_hex must be at least {MIN_INVITE_SECRET_BYTES} bytes"
        )));
    }
    Ok(())
}

pub fn encode_circle_invite(invite: &CircleInvite) -> Result<String, SocialError> {
    validate_circle_invite(invite)?;
    let bytes = canonical_json_bytes(invite)?;
    Ok(format!("{CIRCLE_INVITE_PREFIX}{}", hex::encode(bytes)))
}

pub fn decode_circle_invite(code: &str) -> Result<CircleInvite, SocialError> {
    let trimmed = code.trim();
    let encoded = trimmed.strip_prefix(CIRCLE_INVITE_PREFIX).ok_or_else(|| {
        SocialError::InvalidInvite(format!("missing {CIRCLE_INVITE_PREFIX} prefix"))
    })?;
    if encoded.is_empty() {
        return Err(SocialError::InvalidInvite(
            "invite payload is empty".to_string(),
        ));
    }
    if encoded.len() > MAX_INVITE_HEX_LEN {
        return Err(SocialError::InvalidInvite(format!(
            "invite payload exceeds max length of {MAX_INVITE_HEX_LEN} hex characters"
        )));
    }
    let bytes = hex::decode(encoded)
        .map_err(|err| SocialError::InvalidInvite(format!("invalid invite hex: {err}")))?;
    let invite: CircleInvite = serde_json::from_slice(&bytes)
        .map_err(|err| SocialError::InvalidInvite(format!("invalid invite json: {err}")))?;
    validate_circle_invite(&invite)?;
    Ok(invite)
}
