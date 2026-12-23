use crate::store::replace_existing_via_backup;
use crate::{
    CHAT_SIGNATURE_DOMAIN, CIRCLE_INVITE_PREFIX, CIRCLE_ROLE_MEMBER, CIRCLE_ROLE_OWNER,
    ChatGameShareCard, ChatMessagePayload, CircleInvite, DEFAULT_MAX_PRESENCE_AGE_SECS,
    DOMAIN_PRESENCE, MAX_CHAT_BODY_CHARS, MAX_CHAT_FRESHNESS_SECS, MAX_CHAT_MESSAGES_PER_PEER,
    MAX_CIRCLE_MEMBERS, MAX_FUTURE_SKEW_SECS, MAX_INVITE_HEX_LEN, PresenceActivity,
    PresenceHeartbeatPayload, SignedChatMessage, SocialError, SocialStore, canonical_json_bytes,
    decode_circle_invite, encode_circle_invite, generate_signing_key, sign_chat_message,
    sign_presence, verify_chat_message, verify_presence, verifying_key_from_hex,
};
use chrono::{Duration, Utc};
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{Map, Value, json};
use tempfile::tempdir;

fn sample_playing_payload(node_id: &str, now: chrono::DateTime<Utc>) -> PresenceHeartbeatPayload {
    PresenceHeartbeatPayload {
        node_id: node_id.to_string(),
        display_name: "Alice".to_string(),
        activity: PresenceActivity::Playing {
            game_id: "hollow-knight".to_string(),
            game_title: "Hollow Knight".to_string(),
            started_at: now - Duration::minutes(12),
        },
        shared_games_count: 14,
        timestamp: now,
    }
}

#[test]
fn signed_presence_verifies_successfully() {
    let key = generate_signing_key();
    let now = Utc::now();
    let payload = sample_playing_payload("node-alice", now);
    let signed = sign_presence(payload.clone(), &key).expect("sign presence");

    assert_eq!(signed.payload, payload);
    assert_eq!(signed.public_key_hex, hex::encode(key.verifying_key().to_bytes()));
    verify_presence(&signed, now + Duration::seconds(10), DEFAULT_MAX_PRESENCE_AGE_SECS)
        .expect("verify presence");
}

#[test]
fn signed_presence_uses_domain_prefix_and_canonical_json() {
    let key = SigningKey::from_bytes(&[7u8; 32]);
    let now = Utc::now();
    let payload = PresenceHeartbeatPayload {
        node_id: "node-domain-check".to_string(),
        display_name: "Domain Tester".to_string(),
        activity: PresenceActivity::Online,
        shared_games_count: 3,
        timestamp: now,
    };

    let signed = sign_presence(payload.clone(), &key).expect("sign presence");
    let canonical = canonical_json_bytes(&payload).expect("canonical json");
    let mut expected_msg = Vec::with_capacity(DOMAIN_PRESENCE.len() + canonical.len());
    expected_msg.extend_from_slice(DOMAIN_PRESENCE);
    expected_msg.extend_from_slice(&canonical);
    let expected_sig = hex::encode(key.sign(&expected_msg).to_bytes());

    assert_eq!(signed.signature_hex, expected_sig);
}

#[test]
fn tampered_presence_is_rejected() {
    let key = generate_signing_key();
    let now = Utc::now();
    let signed = sign_presence(sample_playing_payload("node-alice", now), &key).expect("sign");

    let mut tampered_game = signed.clone();
    tampered_game.payload.activity = PresenceActivity::Playing {
        game_id: "celeste".to_string(),
        game_title: "Celeste".to_string(),
        started_at: now,
    };
    let err = verify_presence(&tampered_game, now, DEFAULT_MAX_PRESENCE_AGE_SECS).unwrap_err();
    assert!(matches!(err, SocialError::InvalidSignature(_)));

    let mut tampered_count = signed.clone();
    tampered_count.payload.shared_games_count = 999;
    let err = verify_presence(&tampered_count, now, DEFAULT_MAX_PRESENCE_AGE_SECS).unwrap_err();
    assert!(matches!(err, SocialError::InvalidSignature(_)));

    let mut wrong_key = signed.clone();
    let other_key = generate_signing_key();
    wrong_key.public_key_hex = hex::encode(other_key.verifying_key().to_bytes());
    let err = verify_presence(&wrong_key, now, DEFAULT_MAX_PRESENCE_AGE_SECS).unwrap_err();
    assert!(matches!(err, SocialError::InvalidSignature(_)));

    let mut bad_sig = signed;
    bad_sig.signature_hex = "abcd".to_string();
    let err = verify_presence(&bad_sig, now, DEFAULT_MAX_PRESENCE_AGE_SECS).unwrap_err();
    assert!(matches!(err, SocialError::InvalidSignature(_)));
}

#[test]
fn stale_and_future_presence_heartbeats_are_rejected() {
    let key = generate_signing_key();
    let now = Utc::now();

    let old_payload = sample_playing_payload("node-alice", now - Duration::seconds(301));
    let old_signed = sign_presence(old_payload, &key).expect("sign stale");
    let stale_err = verify_presence(&old_signed, now, 300).unwrap_err();
    assert!(matches!(
        stale_err,
        SocialError::StalePresence {
            age_secs: 301,
            max_age_secs: 300
        }
    ));

    let future_payload = sample_playing_payload(
        "node-alice",
        now + Duration::seconds(MAX_FUTURE_SKEW_SECS + 15),
    );
    let future_signed = sign_presence(future_payload, &key).expect("sign future");
    let future_err = verify_presence(&future_signed, now, 300).unwrap_err();
    assert!(matches!(future_err, SocialError::FuturePresence { .. }));
}

#[test]
fn circle_invite_encode_decode_and_join_flow() {
    let dir = tempdir().expect("tempdir");
    let owner_path = dir.path().join("owner_social.json");
    let guest_path = dir.path().join("guest_social.json");

    let mut owner_store =
        SocialStore::load_or_init(&owner_path, "node-owner", "Owner").expect("init owner");
    let circle = owner_store
        .create_circle("Weekend Squad")
        .expect("create circle");
    assert_eq!(circle.owner_node_id, "node-owner");
    assert_eq!(circle.members.len(), 1);
    assert_eq!(circle.members[0].role, CIRCLE_ROLE_OWNER);

    let invite = owner_store
        .create_circle_invite(&circle.circle_id, 3600)
        .expect("create invite");
    let code = encode_circle_invite(&invite).expect("encode invite");
    assert!(code.starts_with(CIRCLE_INVITE_PREFIX));

    let decoded = decode_circle_invite(&code).expect("decode invite");
    assert_eq!(decoded, invite);

    let mut guest_store =
        SocialStore::load_or_init(&guest_path, "node-guest", "Guest").expect("init guest");
    let joined = guest_store
        .join_circle_from_invite(&code, Utc::now())
        .expect("join circle");
    assert_eq!(joined.circle_id, circle.circle_id);
    assert_eq!(joined.name, "Weekend Squad");
    assert_eq!(joined.members.len(), 2);
    assert_eq!(joined.members[0].node_id, "node-owner");
    assert_eq!(joined.members[0].role, CIRCLE_ROLE_OWNER);
    assert_eq!(joined.members[1].node_id, "node-guest");
    assert_eq!(joined.members[1].role, CIRCLE_ROLE_MEMBER);

    let rejoined = guest_store
        .join_circle_from_invite(&code, Utc::now())
        .expect("idempotent rejoin");
    assert_eq!(rejoined.members.len(), 2);
}

#[test]
fn circle_invite_rejects_expired_and_malformed_codes() {
    let dir = tempdir().expect("tempdir");
    let store_path = dir.path().join("social.json");
    let mut store = SocialStore::load_or_init(&store_path, "node-self", "Self").expect("init");

    let expired_invite = CircleInvite {
        circle_id: "circle-expired".to_string(),
        circle_name: "Expired".to_string(),
        owner_node_id: "node-owner".to_string(),
        owner_display_name: "Owner".to_string(),
        invite_secret_hex: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
            .to_string(),
        expires_at: Utc::now() - Duration::seconds(5),
    };
    let expired_code = encode_circle_invite(&expired_invite).expect("encode expired");
    let err = store
        .join_circle_from_invite(&expired_code, Utc::now())
        .unwrap_err();
    assert!(matches!(err, SocialError::InviteExpired(_)));

    assert!(matches!(
        decode_circle_invite("not-a-valid-prefix:1234"),
        Err(SocialError::InvalidInvite(_))
    ));
    assert!(matches!(
        decode_circle_invite("peerdeck-circle:zzzz"),
        Err(SocialError::InvalidInvite(_))
    ));
}

#[test]
fn circle_enforces_max_six_members_and_deduplicates() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("social.json");
    let mut store = SocialStore::load_or_init(&path, "node-1", "Member 1").expect("init");
    let circle = store.create_circle("Core Six").expect("create circle");

    for idx in 2..=MAX_CIRCLE_MEMBERS {
        let updated = store
            .add_circle_member(
                &circle.circle_id,
                &format!("node-{idx}"),
                &format!("Member {idx}"),
                None,
            )
            .expect("add member up to cap");
        assert_eq!(updated.members.len(), idx);
    }

    let dedup = store
        .add_circle_member(&circle.circle_id, "node-3", "Member 3 Renamed", None)
        .expect("dedup existing member at cap");
    assert_eq!(dedup.members.len(), MAX_CIRCLE_MEMBERS);
    let renamed = dedup
        .members
        .iter()
        .find(|m| m.node_id == "node-3")
        .expect("member 3 present");
    assert_eq!(renamed.display_name, "Member 3 Renamed");

    let overflow = store
        .add_circle_member(&circle.circle_id, "node-7", "Member 7", None)
        .unwrap_err();
    assert!(matches!(
        overflow,
        SocialError::CircleFull {
            max_members: MAX_CIRCLE_MEMBERS,
            ..
        }
    ));

    let invite_when_full = store
        .create_circle_invite(&circle.circle_id, 600)
        .unwrap_err();
    assert!(matches!(invite_when_full, SocialError::CircleFull { .. }));
}

#[test]
fn store_friends_presence_pinning_and_persistence_reload() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("nested/social.json");

    let friend_key = generate_signing_key();
    let imposter_key = generate_signing_key();
    let now = Utc::now();

    let circle_id = {
        let mut store = SocialStore::load_or_init(&path, "node-self", "Player One").expect("init");
        assert_eq!(store.self_profile().node_id, "node-self");
        assert_eq!(store.self_profile().display_name, "Player One");

        store
            .add_friend("node-bob", "Bob", None)
            .expect("add friend");
        store
            .add_friend("node-temp", "Temp Friend", None)
            .expect("add temp friend");
        assert!(store.remove_friend("node-temp").expect("remove friend"));
        assert!(!store.remove_friend("node-temp").expect("remove missing"));

        let hb1 = sign_presence(
            PresenceHeartbeatPayload {
                node_id: "node-bob".to_string(),
                display_name: "Bobby".to_string(),
                activity: PresenceActivity::Playing {
                    game_id: "hades".to_string(),
                    game_title: "Hades".to_string(),
                    started_at: now - Duration::minutes(5),
                },
                shared_games_count: 8,
                timestamp: now,
            },
            &friend_key,
        )
        .expect("sign hb1");

        let updated = store
            .apply_verified_presence(&hb1, now + Duration::seconds(5), DEFAULT_MAX_PRESENCE_AGE_SECS)
            .expect("apply verified presence");
        assert_eq!(updated.display_name, "Bobby");
        assert_eq!(updated.shared_games_count, 8);
        assert_eq!(
            updated.public_key_hex.as_deref(),
            Some(hex::encode(friend_key.verifying_key().to_bytes()).as_str())
        );

        let imposter_hb = sign_presence(
            PresenceHeartbeatPayload {
                node_id: "node-bob".to_string(),
                display_name: "Fake Bob".to_string(),
                activity: PresenceActivity::Away,
                shared_games_count: 0,
                timestamp: now + Duration::seconds(10),
            },
            &imposter_key,
        )
        .expect("sign imposter");
        let mismatch = store
            .apply_verified_presence(
                &imposter_hb,
                now + Duration::seconds(12),
                DEFAULT_MAX_PRESENCE_AGE_SECS,
            )
            .unwrap_err();
        assert!(matches!(mismatch, SocialError::PublicKeyMismatch { .. }));

        let replay_hb = sign_presence(
            PresenceHeartbeatPayload {
                node_id: "node-bob".to_string(),
                display_name: "Old Bob".to_string(),
                activity: PresenceActivity::Online,
                shared_games_count: 1,
                timestamp: now - Duration::seconds(1),
            },
            &friend_key,
        )
        .expect("sign older replay");
        let replay_err = store
            .apply_verified_presence(
                &replay_hb,
                now + Duration::seconds(15),
                DEFAULT_MAX_PRESENCE_AGE_SECS,
            )
            .unwrap_err();
        assert!(matches!(replay_err, SocialError::StalePresence { .. }));

        let circle = store.create_circle("Night Owls").expect("create circle");
        store
            .add_circle_member(&circle.circle_id, "node-bob", "Bobby", None)
            .expect("add bob to circle");
        let drop_circle = store.create_circle("Temporary").expect("create temp circle");
        assert!(store.leave_circle(&drop_circle.circle_id).expect("leave temp"));

        store
            .set_self_display_name("Captain One")
            .expect("rename self");

        circle.circle_id
    };

    let entries: Vec<String> = std::fs::read_dir(path.parent().expect("parent"))
        .expect("read dir")
        .map(|e| e.expect("dir entry").file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(entries, vec!["social.json".to_string()]);

    let reloaded = SocialStore::load_or_init(&path, "node-self", "Ignored Name").expect("reload");
    assert_eq!(reloaded.self_profile().node_id, "node-self");
    assert_eq!(reloaded.self_profile().display_name, "Captain One");

    let friends = reloaded.list_friends();
    assert_eq!(friends.len(), 1);
    assert_eq!(friends[0].node_id, "node-bob");
    assert_eq!(friends[0].display_name, "Bobby");
    assert_eq!(friends[0].shared_games_count, 8);
    assert!(matches!(friends[0].activity, PresenceActivity::Playing { .. }));

    let circles = reloaded.list_circles();
    assert_eq!(circles.len(), 1);
    assert_eq!(circles[0].circle_id, circle_id);
    assert_eq!(circles[0].members.len(), 2);
    assert_eq!(circles[0].members[0].display_name, "Captain One");
    assert_eq!(circles[0].members[1].node_id, "node-bob");
}

#[test]
fn weak_ed25519_public_key_and_extreme_durations_are_rejected() {
    let weak_zero_hex = hex::encode([0u8; 32]);
    let err = verifying_key_from_hex(&weak_zero_hex).unwrap_err();
    assert!(matches!(err, SocialError::InvalidKey(_)));

    let key = generate_signing_key();
    let now = Utc::now();
    let signed = sign_presence(sample_playing_payload("node-alice", now), &key).expect("sign");
    let max_age_err = verify_presence(&signed, now, i64::MAX).unwrap_err();
    assert!(matches!(max_age_err, SocialError::InvalidField { .. }));

    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("social.json");
    let mut store = SocialStore::load_or_init(&path, "node-owner", "Owner").expect("init");
    let circle = store.create_circle("Squad").expect("create circle");
    let ttl_err = store
        .create_circle_invite(&circle.circle_id, i64::MAX)
        .unwrap_err();
    assert!(matches!(ttl_err, SocialError::InvalidField { .. }));
}

#[test]
fn exact_timestamp_replay_and_pinned_key_overwrite_are_rejected() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("social.json");
    let mut store = SocialStore::load_or_init(&path, "node-self", "Self").expect("init");

    let key_a = generate_signing_key();
    let key_b = generate_signing_key();
    let key_a_hex = hex::encode(key_a.verifying_key().to_bytes());
    let key_b_hex = hex::encode(key_b.verifying_key().to_bytes());

    store
        .add_friend("node-bob", "Bob", Some(key_a_hex.clone()))
        .expect("add friend with pinned key");
    let overwrite_err = store
        .add_friend("node-bob", "Bob Evil", Some(key_b_hex))
        .unwrap_err();
    assert!(matches!(overwrite_err, SocialError::PublicKeyMismatch { .. }));
    assert_eq!(
        store.get_friend("node-bob").expect("bob").display_name,
        "Bob"
    );

    let same_key = store
        .add_friend("node-bob", "Bob Prime", Some(key_a_hex))
        .expect("same key update allowed");
    assert_eq!(same_key.display_name, "Bob Prime");

    let now = Utc::now();
    let hb = sign_presence(sample_playing_payload("node-bob", now), &key_a).expect("sign");
    store
        .apply_verified_presence(&hb, now + Duration::seconds(2), DEFAULT_MAX_PRESENCE_AGE_SECS)
        .expect("first heartbeat accepted");

    let exact_replay_err = store
        .apply_verified_presence(&hb, now + Duration::seconds(3), DEFAULT_MAX_PRESENCE_AGE_SECS)
        .unwrap_err();
    assert!(matches!(exact_replay_err, SocialError::StalePresence { .. }));
}

#[test]
fn invite_enforces_secret_entropy_size_cap_and_owner_match() {
    let weak_invite = CircleInvite {
        circle_id: "circle-weak".to_string(),
        circle_name: "Weak".to_string(),
        owner_node_id: "node-owner".to_string(),
        owner_display_name: "Owner".to_string(),
        invite_secret_hex: "0123456789abcdef".to_string(),
        expires_at: Utc::now() + Duration::seconds(600),
    };
    let weak_err = encode_circle_invite(&weak_invite).unwrap_err();
    assert!(matches!(weak_err, SocialError::InvalidInvite(_)));

    let oversized = format!(
        "{CIRCLE_INVITE_PREFIX}{}",
        "aa".repeat(MAX_INVITE_HEX_LEN / 2 + 1)
    );
    let oversized_err = decode_circle_invite(&oversized).unwrap_err();
    assert!(matches!(oversized_err, SocialError::InvalidInvite(_)));

    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("social.json");
    let mut store = SocialStore::load_or_init(&path, "node-owner", "Owner").expect("init");
    let circle = store.create_circle("Real Circle").expect("create circle");

    let forged_invite = CircleInvite {
        circle_id: circle.circle_id.clone(),
        circle_name: circle.name.clone(),
        owner_node_id: "node-attacker".to_string(),
        owner_display_name: "Attacker".to_string(),
        invite_secret_hex: "ab".repeat(32),
        expires_at: Utc::now() + Duration::seconds(600),
    };
    let forged_code = encode_circle_invite(&forged_invite).expect("encode forged");
    let mismatch_err = store
        .join_circle_from_invite(&forged_code, Utc::now())
        .unwrap_err();
    assert!(matches!(mismatch_err, SocialError::InvalidInvite(_)));
}

#[test]
fn canonical_json_is_deterministic_across_key_orders() {
    let mut first = Map::new();
    first.insert("z".to_string(), json!(1));
    first.insert("a".to_string(), json!({"d": true, "b": "x"}));

    let mut second = Map::new();
    second.insert("a".to_string(), json!({"b": "x", "d": true}));
    second.insert("z".to_string(), json!(1));

    let bytes_first = canonical_json_bytes(&Value::Object(first)).expect("canonical first");
    let bytes_second = canonical_json_bytes(&Value::Object(second)).expect("canonical second");
    assert_eq!(bytes_first, bytes_second);
    assert_eq!(
        String::from_utf8(bytes_first).expect("utf8"),
        r#"{"a":{"b":"x","d":true},"z":1}"#
    );
}

#[test]
fn windows_backup_replace_overwrites_and_rolls_back_on_error() {
    let dir = tempdir().expect("tempdir");
    let dest = dir.path().join("social.json");
    let temp = dir.path().join(".social.json.new.tmp");

    std::fs::write(&dest, b"old-content").expect("write dest");
    std::fs::write(&temp, b"new-content").expect("write temp");

    replace_existing_via_backup(&temp, &dest, "social.json").expect("backup replace");
    assert_eq!(std::fs::read(&dest).expect("read dest"), b"new-content");
    assert!(!temp.exists());
    let entries: Vec<String> = std::fs::read_dir(dir.path())
        .expect("read dir")
        .map(|e| e.expect("entry").file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(entries, vec!["social.json".to_string()]);

    let missing_temp = dir.path().join(".social.json.missing.tmp");
    let err = replace_existing_via_backup(&missing_temp, &dest, "social.json").unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
    assert_eq!(std::fs::read(&dest).expect("restored dest"), b"new-content");
}

fn sample_game_card() -> ChatGameShareCard {
    ChatGameShareCard {
        source_id: "steam".to_string(),
        game_id: "1145360".to_string(),
        title: "Hades".to_string(),
        share_code: "peerdeck-game:abcdef0123456789".to_string(),
        cover_url: Some("https://cdn.example.com/covers/hades.jpg".to_string()),
    }
}

fn sample_chat_payload(
    message_id: &str,
    body: &str,
    game_card: Option<ChatGameShareCard>,
    sent_at: chrono::DateTime<Utc>,
) -> ChatMessagePayload {
    ChatMessagePayload {
        message_id: message_id.to_string(),
        sender_node_id: "node-alice".to_string(),
        recipient_node_id: "node-bob".to_string(),
        sender_display_name: "Alice".to_string(),
        body: body.to_string(),
        game_card,
        sent_at,
    }
}

fn manually_sign_chat_payload(
    payload: &ChatMessagePayload,
    key: &SigningKey,
) -> SignedChatMessage {
    let canonical = canonical_json_bytes(payload).expect("canonical chat json");
    let mut bytes = Vec::with_capacity(CHAT_SIGNATURE_DOMAIN.len() + canonical.len());
    bytes.extend_from_slice(CHAT_SIGNATURE_DOMAIN.as_bytes());
    bytes.extend_from_slice(&canonical);
    let signature_hex = hex::encode(key.sign(&bytes).to_bytes());
    SignedChatMessage {
        message_id: payload.message_id.clone(),
        sender_node_id: payload.sender_node_id.clone(),
        recipient_node_id: payload.recipient_node_id.clone(),
        sender_display_name: payload.sender_display_name.clone(),
        body: payload.body.clone(),
        game_card: payload.game_card.clone(),
        sent_at: payload.sent_at,
        signature_hex,
    }
}

#[test]
fn chat_sign_and_verify_text_and_game_card_happy_path() {
    let key = generate_signing_key();
    let pub_hex = hex::encode(key.verifying_key().to_bytes());
    let now = Utc::now();

    let text_payload = sample_chat_payload("msg-text-1", "Ready for co-op?", None, now);
    let signed_text = sign_chat_message(text_payload.clone(), &key).expect("sign text chat");
    let manual_text = manually_sign_chat_payload(&text_payload, &key);
    assert_eq!(signed_text.signature_hex, manual_text.signature_hex);
    verify_chat_message(&signed_text, &pub_hex, now + Duration::seconds(15), true)
        .expect("verify fresh text chat");

    let card_payload = sample_chat_payload(
        "msg-card-1",
        "Check out this game",
        Some(sample_game_card()),
        now,
    );
    let signed_card = sign_chat_message(card_payload, &key).expect("sign card chat");
    verify_chat_message(&signed_card, &pub_hex, now - Duration::seconds(10), true)
        .expect("verify fresh card chat");

    let card_only_payload = sample_chat_payload(
        "msg-card-only",
        "   ",
        Some(ChatGameShareCard {
            cover_url: None,
            ..sample_game_card()
        }),
        now,
    );
    let signed_card_only = sign_chat_message(card_only_payload, &key).expect("sign card only");
    verify_chat_message(&signed_card_only, &pub_hex, now, true).expect("verify card only");
}

#[test]
fn chat_tampering_and_wrong_or_weak_key_rejected() {
    let key = generate_signing_key();
    let other_key = generate_signing_key();
    let pub_hex = hex::encode(key.verifying_key().to_bytes());
    let other_pub_hex = hex::encode(other_key.verifying_key().to_bytes());
    let now = Utc::now();

    let signed = sign_chat_message(
        sample_chat_payload(
            "msg-tamper",
            "Original body",
            Some(sample_game_card()),
            now,
        ),
        &key,
    )
    .expect("sign");

    let mut tampered_body = signed.clone();
    tampered_body.body = "Tampered body".to_string();
    assert!(matches!(
        verify_chat_message(&tampered_body, &pub_hex, now, true),
        Err(SocialError::InvalidSignature(_))
    ));

    let mut tampered_share_code = signed.clone();
    tampered_share_code
        .game_card
        .as_mut()
        .expect("card")
        .share_code = "peerdeck-game:forged".to_string();
    assert!(matches!(
        verify_chat_message(&tampered_share_code, &pub_hex, now, true),
        Err(SocialError::InvalidSignature(_))
    ));

    let mut tampered_recipient = signed.clone();
    tampered_recipient.recipient_node_id = "node-eve".to_string();
    assert!(matches!(
        verify_chat_message(&tampered_recipient, &pub_hex, now, true),
        Err(SocialError::InvalidSignature(_))
    ));

    let mut tampered_sent_at = signed.clone();
    tampered_sent_at.sent_at = now + Duration::seconds(1);
    assert!(matches!(
        verify_chat_message(&tampered_sent_at, &pub_hex, now, true),
        Err(SocialError::InvalidSignature(_))
    ));

    assert!(matches!(
        verify_chat_message(&signed, &other_pub_hex, now, true),
        Err(SocialError::InvalidSignature(_))
    ));

    let weak_hex = hex::encode([0u8; 32]);
    assert!(matches!(
        verify_chat_message(&signed, &weak_hex, now, true),
        Err(SocialError::InvalidKey(_))
    ));
}

#[test]
fn chat_rejects_oversized_body_stale_future_timestamps_and_invalid_cover_url() {
    let key = generate_signing_key();
    let pub_hex = hex::encode(key.verifying_key().to_bytes());
    let now = Utc::now();

    let exact_limit_body = "ж".repeat(MAX_CHAT_BODY_CHARS);
    let exact_signed = sign_chat_message(
        sample_chat_payload("msg-exact-limit", &exact_limit_body, None, now),
        &key,
    )
    .expect("exact 2000 chars allowed");
    verify_chat_message(&exact_signed, &pub_hex, now, true).expect("verify exact limit");

    let oversized_body = "a".repeat(MAX_CHAT_BODY_CHARS + 1);
    let oversized_payload = sample_chat_payload("msg-big", &oversized_body, None, now);
    assert!(matches!(
        sign_chat_message(oversized_payload.clone(), &key),
        Err(SocialError::InvalidField { ref field, .. }) if field == "body"
    ));
    let forged_oversized = manually_sign_chat_payload(&oversized_payload, &key);
    assert!(matches!(
        verify_chat_message(&forged_oversized, &pub_hex, now, true),
        Err(SocialError::InvalidField { ref field, .. }) if field == "body"
    ));

    let empty_payload = sample_chat_payload("msg-empty", "   ", None, now);
    assert!(matches!(
        sign_chat_message(empty_payload, &key),
        Err(SocialError::InvalidField { ref field, .. }) if field == "body"
    ));

    let long_id = "m".repeat(129);
    assert!(matches!(
        sign_chat_message(sample_chat_payload(&long_id, "hi", None, now), &key),
        Err(SocialError::InvalidField { ref field, .. }) if field == "message_id"
    ));

    let stale_msg = sign_chat_message(
        sample_chat_payload(
            "msg-stale",
            "old message",
            None,
            now - Duration::seconds(MAX_CHAT_FRESHNESS_SECS + 1),
        ),
        &key,
    )
    .expect("sign stale");
    assert!(matches!(
        verify_chat_message(&stale_msg, &pub_hex, now, true),
        Err(SocialError::StaleChatMessage {
            age_secs: 301,
            max_age_secs: 300
        })
    ));
    verify_chat_message(&stale_msg, &pub_hex, now, false)
        .expect("stale allowed when check_freshness is false");

    let future_msg = sign_chat_message(
        sample_chat_payload(
            "msg-future",
            "future message",
            None,
            now + Duration::seconds(MAX_CHAT_FRESHNESS_SECS + 1),
        ),
        &key,
    )
    .expect("sign future");
    assert!(matches!(
        verify_chat_message(&future_msg, &pub_hex, now, true),
        Err(SocialError::FutureChatMessage {
            skew_secs: 301,
            max_skew_secs: 300
        })
    ));
    verify_chat_message(&future_msg, &pub_hex, now, false)
        .expect("future allowed when check_freshness is false");

    for bad_url in [
        "http://cdn.example.com/hades.jpg".to_string(),
        "javascript:alert(1)".to_string(),
        format!("https://cdn.example.com/{}", "a".repeat(500)),
    ] {
        let mut card = sample_game_card();
        card.cover_url = Some(bad_url);
        let bad_payload = sample_chat_payload("msg-bad-cover", "hi", Some(card), now);
        assert!(matches!(
            sign_chat_message(bad_payload.clone(), &key),
            Err(SocialError::InvalidField { ref field, .. }) if field == "game_card.cover_url"
        ));
        let forged_bad_cover = manually_sign_chat_payload(&bad_payload, &key);
        assert!(matches!(
            verify_chat_message(&forged_bad_cover, &pub_hex, now, true),
            Err(SocialError::InvalidField { ref field, .. }) if field == "game_card.cover_url"
        ));
    }

    let mut bad_title_card = sample_game_card();
    bad_title_card.title = "t".repeat(201);
    assert!(matches!(
        sign_chat_message(
            sample_chat_payload("msg-bad-title", "hi", Some(bad_title_card), now),
            &key
        ),
        Err(SocialError::InvalidField { ref field, .. }) if field == "game_card.title"
    ));

    let mut bad_code_card = sample_game_card();
    bad_code_card.share_code = "c".repeat(1025);
    assert!(matches!(
        sign_chat_message(
            sample_chat_payload("msg-bad-code", "hi", Some(bad_code_card), now),
            &key
        ),
        Err(SocialError::InvalidField { ref field, .. }) if field == "game_card.share_code"
    ));
}

#[test]
fn chat_store_records_deduplicates_caps_tracks_unread_and_persists() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("social.json");
    let key = generate_signing_key();
    let now = Utc::now();

    let mut store = SocialStore::load_or_init(&path, "node-self", "Self").expect("init");

    let msg_in_1 = sign_chat_message(
        sample_chat_payload("bob-1", "Hey there", Some(sample_game_card()), now),
        &key,
    )
    .expect("sign bob-1");
    assert!(
        store
            .record_chat_message("node-bob", msg_in_1.clone(), true)
            .expect("record bob-1")
    );
    assert!(
        !store
            .record_chat_message("node-bob", msg_in_1.clone(), true)
            .expect("dedup bob-1")
    );
    assert_eq!(store.unread_chat_counts().get("node-bob"), Some(&1));
    assert_eq!(store.total_unread_chat_count(), 1);

    let msg_out = sign_chat_message(
        sample_chat_payload("bob-2", "On my way", None, now + Duration::seconds(2)),
        &key,
    )
    .expect("sign bob-2");
    assert!(
        store
            .record_chat_message("node-bob", msg_out, false)
            .expect("record outgoing")
    );
    assert_eq!(store.unread_chat_counts().get("node-bob"), Some(&1));

    let carol_msg = sign_chat_message(
        sample_chat_payload("carol-1", "Match?", None, now + Duration::seconds(3)),
        &key,
    )
    .expect("sign carol-1");
    assert!(
        store
            .record_chat_message("node-carol", carol_msg.clone(), true)
            .expect("record carol-1")
    );
    assert_eq!(store.unread_chat_counts().get("node-carol"), Some(&1));
    assert_eq!(store.total_unread_chat_count(), 2);

    store.mark_chat_read("node-bob").expect("mark bob read");
    assert_eq!(store.unread_chat_counts().get("node-bob"), Some(&0));
    assert_eq!(store.unread_chat_counts().get("node-carol"), Some(&1));
    assert_eq!(store.total_unread_chat_count(), 1);

    let total_inserted = MAX_CHAT_MESSAGES_PER_PEER + 10;
    for idx in 0..total_inserted {
        let msg = sign_chat_message(
            sample_chat_payload(
                &format!("ring-{idx}"),
                &format!("message {idx}"),
                None,
                now + Duration::seconds(idx as i64),
            ),
            &key,
        )
        .expect("sign ring msg");
        assert!(
            store
                .record_chat_message("node-ring", msg, true)
                .expect("record ring msg")
        );
    }

    let all_ring = store.list_chat_messages("node-ring", MAX_CHAT_MESSAGES_PER_PEER + 50);
    assert_eq!(all_ring.len(), MAX_CHAT_MESSAGES_PER_PEER);
    assert_eq!(all_ring[0].message_id, "ring-10");
    assert_eq!(
        all_ring[MAX_CHAT_MESSAGES_PER_PEER - 1].message_id,
        format!("ring-{}", total_inserted - 1)
    );

    let latest_three = store.list_chat_messages("node-ring", 3);
    assert_eq!(latest_three.len(), 3);
    assert_eq!(
        latest_three[0].message_id,
        format!("ring-{}", total_inserted - 3)
    );
    assert_eq!(
        latest_three[2].message_id,
        format!("ring-{}", total_inserted - 1)
    );
    assert!(store.list_chat_messages("node-ring", 0).is_empty());

    let reloaded = SocialStore::load_or_init(&path, "node-self", "Ignored").expect("reload");
    let reloaded_bob = reloaded.list_chat_messages("node-bob", 10);
    assert_eq!(reloaded_bob.len(), 2);
    assert_eq!(reloaded_bob[0], msg_in_1);
    assert_eq!(reloaded_bob[1].message_id, "bob-2");
    assert_eq!(reloaded.list_chat_messages("node-carol", 10), vec![carol_msg]);
    assert_eq!(reloaded.unread_chat_counts().get("node-bob"), Some(&0));
    assert_eq!(reloaded.unread_chat_counts().get("node-carol"), Some(&1));
    assert_eq!(
        reloaded.unread_chat_counts().get("node-ring"),
        Some(&(total_inserted as u32))
    );
    assert_eq!(
        reloaded.total_unread_chat_count(),
        1 + total_inserted as u32
    );
    assert_eq!(
        reloaded.list_chat_messages("node-ring", MAX_CHAT_MESSAGES_PER_PEER).len(),
        MAX_CHAT_MESSAGES_PER_PEER
    );
}

#[test]
fn social_store_loads_legacy_state_without_chat_fields() {
    let dir = tempdir().expect("tempdir");
    let path = dir.path().join("legacy_social.json");
    let legacy_json = json!({
        "schema_version": 1,
        "self_profile": {
            "node_id": "node-legacy",
            "display_name": "Legacy Player"
        },
        "friends": [],
        "circles": []
    });
    std::fs::write(
        &path,
        serde_json::to_vec_pretty(&legacy_json).expect("serialize legacy"),
    )
    .expect("write legacy");

    let store = SocialStore::load_or_init(&path, "node-legacy", "Ignored").expect("load legacy");
    assert_eq!(store.self_profile().node_id, "node-legacy");
    assert!(store.list_chat_messages("node-bob", 50).is_empty());
    assert!(store.unread_chat_counts().is_empty());
    assert_eq!(store.total_unread_chat_count(), 0);
}
