mod chat;
mod circle;
mod error;
mod presence;
mod store;

#[cfg(test)]
mod tests;

pub use chat::{
    CHAT_SIGNATURE_DOMAIN, ChatGameShareCard, ChatMessagePayload, MAX_CHAT_BODY_CHARS,
    MAX_CHAT_FRESHNESS_SECS, MAX_CHAT_MESSAGES_PER_PEER, SignedChatMessage, sign_chat_message,
    verify_chat_message,
};
pub use circle::{
    CIRCLE_INVITE_PREFIX, CIRCLE_ROLE_MEMBER, CIRCLE_ROLE_OWNER, CircleConfig, CircleInvite,
    CircleMember, MAX_CIRCLE_MEMBERS, MAX_INVITE_HEX_LEN, MIN_INVITE_SECRET_BYTES,
    decode_circle_invite, encode_circle_invite,
};
pub use ed25519_dalek::{SigningKey, VerifyingKey};
pub use error::SocialError;
pub use presence::{
    DEFAULT_MAX_PRESENCE_AGE_SECS, DOMAIN_PRESENCE, MAX_FUTURE_SKEW_SECS, PresenceActivity,
    PresenceHeartbeatPayload, SignedPresenceHeartbeat, canonical_json_bytes, generate_signing_key,
    sign_presence, signing_key_from_hex, verify_presence, verifying_key_from_hex,
};
pub use store::{FriendRecord, SOCIAL_SCHEMA_VERSION, SocialProfile, SocialStore};
