use crate::error::SocialError;
use crate::presence::{canonical_json_bytes, verifying_key_from_hex};
use chrono::{DateTime, Duration, Utc};
use ed25519_dalek::{Signature, Signer, SigningKey};
use serde::{Deserialize, Serialize};

pub const MAX_CHAT_BODY_CHARS: usize = 2000;
pub const MAX_CHAT_MESSAGES_PER_PEER: usize = 500;
pub const CHAT_SIGNATURE_DOMAIN: &str = "peerdeck-chat-v1:";
pub const MAX_CHAT_FRESHNESS_SECS: i64 = 300;

const MAX_CHAT_MESSAGE_ID_CHARS: usize = 128;
const MAX_CHAT_CARD_TITLE_CHARS: usize = 200;
const MAX_CHAT_CARD_SHARE_CODE_CHARS: usize = 1024;
const MAX_CHAT_CARD_COVER_URL_CHARS: usize = 512;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChatGameShareCard {
    pub source_id: String,
    pub game_id: String,
    pub title: String,
    pub share_code: String,
    #[serde(default)]
    pub cover_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChatMessagePayload {
    pub message_id: String,
    pub sender_node_id: String,
    pub recipient_node_id: String,
    pub sender_display_name: String,
    pub body: String,
    #[serde(default)]
    pub game_card: Option<ChatGameShareCard>,
    pub sent_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SignedChatMessage {
    pub message_id: String,
    pub sender_node_id: String,
    pub recipient_node_id: String,
    pub sender_display_name: String,
    pub body: String,
    #[serde(default)]
    pub game_card: Option<ChatGameShareCard>,
    pub sent_at: DateTime<Utc>,
    pub signature_hex: String,
}

#[derive(Serialize)]
struct CanonicalChatMessage<'a> {
    message_id: &'a str,
    sender_node_id: &'a str,
    recipient_node_id: &'a str,
    sender_display_name: &'a str,
    body: &'a str,
    game_card: &'a Option<ChatGameShareCard>,
    sent_at: &'a DateTime<Utc>,
}

fn validate_chat_fields(
    message_id: &str,
    sender_node_id: &str,
    recipient_node_id: &str,
    body: &str,
    game_card: Option<&ChatGameShareCard>,
) -> Result<(), SocialError> {
    if message_id.trim().is_empty() {
        return Err(SocialError::InvalidField {
            field: "message_id".to_string(),
            reason: "must not be empty".to_string(),
        });
    }
    if message_id.chars().count() > MAX_CHAT_MESSAGE_ID_CHARS {
        return Err(SocialError::InvalidField {
            field: "message_id".to_string(),
            reason: format!("must not exceed {MAX_CHAT_MESSAGE_ID_CHARS} characters"),
        });
    }
    if sender_node_id.trim().is_empty() {
        return Err(SocialError::InvalidField {
            field: "sender_node_id".to_string(),
            reason: "must not be empty".to_string(),
        });
    }
    if recipient_node_id.trim().is_empty() {
        return Err(SocialError::InvalidField {
            field: "recipient_node_id".to_string(),
            reason: "must not be empty".to_string(),
        });
    }
    if body.chars().count() > MAX_CHAT_BODY_CHARS {
        return Err(SocialError::InvalidField {
            field: "body".to_string(),
            reason: format!("must not exceed {MAX_CHAT_BODY_CHARS} characters"),
        });
    }
    if body.trim().is_empty() && game_card.is_none() {
        return Err(SocialError::InvalidField {
            field: "body".to_string(),
            reason: "either body or game_card must be present".to_string(),
        });
    }
    if let Some(card) = game_card {
        if card.title.trim().is_empty() {
            return Err(SocialError::InvalidField {
                field: "game_card.title".to_string(),
                reason: "must not be empty".to_string(),
            });
        }
        if card.title.chars().count() > MAX_CHAT_CARD_TITLE_CHARS {
            return Err(SocialError::InvalidField {
                field: "game_card.title".to_string(),
                reason: format!("must not exceed {MAX_CHAT_CARD_TITLE_CHARS} characters"),
            });
        }
        if card.share_code.trim().is_empty() {
            return Err(SocialError::InvalidField {
                field: "game_card.share_code".to_string(),
                reason: "must not be empty".to_string(),
            });
        }
        if card.share_code.chars().count() > MAX_CHAT_CARD_SHARE_CODE_CHARS {
            return Err(SocialError::InvalidField {
                field: "game_card.share_code".to_string(),
                reason: format!("must not exceed {MAX_CHAT_CARD_SHARE_CODE_CHARS} characters"),
            });
        }
        if let Some(ref cover_url) = card.cover_url {
            if !cover_url.starts_with("https://") {
                return Err(SocialError::InvalidField {
                    field: "game_card.cover_url".to_string(),
                    reason: "must start with https://".to_string(),
                });
            }
            if cover_url.chars().count() > MAX_CHAT_CARD_COVER_URL_CHARS {
                return Err(SocialError::InvalidField {
                    field: "game_card.cover_url".to_string(),
                    reason: format!("must not exceed {MAX_CHAT_CARD_COVER_URL_CHARS} characters"),
                });
            }
        }
    }
    Ok(())
}

fn chat_signing_message(payload: &CanonicalChatMessage<'_>) -> Result<Vec<u8>, SocialError> {
    let canonical = canonical_json_bytes(payload)?;
    let domain = CHAT_SIGNATURE_DOMAIN.as_bytes();
    let mut message = Vec::with_capacity(domain.len() + canonical.len());
    message.extend_from_slice(domain);
    message.extend_from_slice(&canonical);
    Ok(message)
}

pub fn sign_chat_message(
    payload: ChatMessagePayload,
    signing_key: &SigningKey,
) -> Result<SignedChatMessage, SocialError> {
    if signing_key.verifying_key().is_weak() {
        return Err(SocialError::InvalidKey(
            "weak ed25519 public key".to_string(),
        ));
    }
    validate_chat_fields(
        &payload.message_id,
        &payload.sender_node_id,
        &payload.recipient_node_id,
        &payload.body,
        payload.game_card.as_ref(),
    )?;
    let canonical_payload = CanonicalChatMessage {
        message_id: &payload.message_id,
        sender_node_id: &payload.sender_node_id,
        recipient_node_id: &payload.recipient_node_id,
        sender_display_name: &payload.sender_display_name,
        body: &payload.body,
        game_card: &payload.game_card,
        sent_at: &payload.sent_at,
    };
    let message = chat_signing_message(&canonical_payload)?;
    let signature = signing_key.sign(&message);
    let signature_hex = hex::encode(signature.to_bytes());
    Ok(SignedChatMessage {
        message_id: payload.message_id,
        sender_node_id: payload.sender_node_id,
        recipient_node_id: payload.recipient_node_id,
        sender_display_name: payload.sender_display_name,
        body: payload.body,
        game_card: payload.game_card,
        sent_at: payload.sent_at,
        signature_hex,
    })
}

pub fn verify_chat_message(
    msg: &SignedChatMessage,
    expected_public_key_hex: &str,
    now: DateTime<Utc>,
    check_freshness: bool,
) -> Result<(), SocialError> {
    validate_chat_fields(
        &msg.message_id,
        &msg.sender_node_id,
        &msg.recipient_node_id,
        &msg.body,
        msg.game_card.as_ref(),
    )?;
    let verifying_key = verifying_key_from_hex(expected_public_key_hex)?;
    let sig_vec = hex::decode(msg.signature_hex.trim())
        .map_err(|err| SocialError::InvalidHex(err.to_string()))?;
    let sig_bytes: [u8; 64] = sig_vec.try_into().map_err(|_| {
        SocialError::InvalidSignature("expected 64-byte ed25519 signature".to_string())
    })?;
    let signature = Signature::from_bytes(&sig_bytes);
    let canonical_payload = CanonicalChatMessage {
        message_id: &msg.message_id,
        sender_node_id: &msg.sender_node_id,
        recipient_node_id: &msg.recipient_node_id,
        sender_display_name: &msg.sender_display_name,
        body: &msg.body,
        game_card: &msg.game_card,
        sent_at: &msg.sent_at,
    };
    let message = chat_signing_message(&canonical_payload)?;
    verifying_key
        .verify_strict(&message, &signature)
        .map_err(|err| SocialError::InvalidSignature(err.to_string()))?;

    if check_freshness {
        let max_skew = Duration::seconds(MAX_CHAT_FRESHNESS_SECS);
        let delta = now.signed_duration_since(msg.sent_at);
        if delta > max_skew {
            return Err(SocialError::StaleChatMessage {
                age_secs: delta.num_seconds(),
                max_age_secs: MAX_CHAT_FRESHNESS_SECS,
            });
        }
        if delta < -max_skew {
            return Err(SocialError::FutureChatMessage {
                skew_secs: (-delta).num_seconds(),
                max_skew_secs: MAX_CHAT_FRESHNESS_SECS,
            });
        }
    }
    Ok(())
}
