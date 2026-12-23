use crate::chat::{MAX_CHAT_MESSAGES_PER_PEER, SignedChatMessage};
use crate::circle::{
    CIRCLE_ROLE_MEMBER, CIRCLE_ROLE_OWNER, CircleConfig, CircleInvite, CircleMember,
    MAX_CIRCLE_MEMBERS, decode_circle_invite,
};
use crate::error::SocialError;
use crate::presence::{
    PresenceActivity, SignedPresenceHeartbeat, verify_presence, verifying_key_from_hex,
};
use chrono::{DateTime, Duration, Utc};
use rand::RngCore;
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

pub const SOCIAL_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SocialProfile {
    pub node_id: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FriendRecord {
    pub node_id: String,
    pub display_name: String,
    pub public_key_hex: Option<String>,
    pub activity: PresenceActivity,
    pub shared_games_count: usize,
    pub last_seen_at: Option<DateTime<Utc>>,
    pub added_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct SocialState {
    schema_version: u32,
    self_profile: SocialProfile,
    friends: Vec<FriendRecord>,
    circles: Vec<CircleConfig>,
    #[serde(default)]
    chat_messages: HashMap<String, Vec<SignedChatMessage>>,
    #[serde(default)]
    unread_chat_counts: HashMap<String, u32>,
}

#[derive(Debug, Clone)]
pub struct SocialStore {
    path: PathBuf,
    state: SocialState,
}

fn random_hex(len: usize) -> String {
    let mut bytes = vec![0u8; len];
    OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

#[cfg(any(windows, test))]
pub(crate) fn replace_existing_via_backup(
    temp_path: &Path,
    dest_path: &Path,
    file_name: &str,
) -> std::io::Result<()> {
    let backup_name = format!(".{file_name}.{}.bak", random_hex(8));
    let backup_path = match dest_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(backup_name),
        _ => PathBuf::from(backup_name),
    };
    fs::rename(dest_path, &backup_path)?;
    match fs::rename(temp_path, dest_path) {
        Ok(()) => {
            let _ = fs::remove_file(&backup_path);
            Ok(())
        }
        Err(err) => {
            let _ = fs::rename(&backup_path, dest_path);
            Err(err)
        }
    }
}

#[cfg(windows)]
fn replace_file(temp_path: &Path, dest_path: &Path, file_name: &str) -> std::io::Result<()> {
    match fs::rename(temp_path, dest_path) {
        Ok(()) => Ok(()),
        Err(first_err) => {
            if !dest_path.exists() {
                return Err(first_err);
            }
            replace_existing_via_backup(temp_path, dest_path, file_name)
        }
    }
}

#[cfg(not(windows))]
fn replace_file(temp_path: &Path, dest_path: &Path, _file_name: &str) -> std::io::Result<()> {
    fs::rename(temp_path, dest_path)
}

fn atomic_write_json(path: &Path, bytes: &[u8]) -> Result<(), SocialError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("social.json");
    let temp_name = format!(".{file_name}.{}.tmp", random_hex(8));
    let temp_path = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(temp_name),
        _ => PathBuf::from(temp_name),
    };
    let write_result = (|| -> Result<(), SocialError> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_result {
        let _ = fs::remove_file(&temp_path);
        return Err(err);
    }
    if let Err(err) = replace_file(&temp_path, path, file_name) {
        let _ = fs::remove_file(&temp_path);
        return Err(SocialError::Io(err));
    }
    #[cfg(unix)]
    {
        let sync_dir = match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        if let Ok(dir) = fs::File::open(sync_dir) {
            let _ = dir.sync_all();
        }
    }
    Ok(())
}

fn persist_state(path: &Path, state: &SocialState) -> Result<(), SocialError> {
    let bytes = serde_json::to_vec_pretty(state)?;
    atomic_write_json(path, &bytes)
}

impl SocialStore {
    pub fn load_or_init(
        path: &Path,
        self_node_id: &str,
        self_display_name: &str,
    ) -> Result<Self, SocialError> {
        let trimmed_node_id = self_node_id.trim();
        if trimmed_node_id.is_empty() {
            return Err(SocialError::InvalidField {
                field: "self_node_id".to_string(),
                reason: "must not be empty".to_string(),
            });
        }
        match fs::read(path) {
            Ok(raw) => {
                let state: SocialState = serde_json::from_slice(&raw)?;
                if state.schema_version != SOCIAL_SCHEMA_VERSION {
                    return Err(SocialError::UnsupportedSchemaVersion(state.schema_version));
                }
                if state.self_profile.node_id.trim().is_empty() {
                    return Err(SocialError::InvalidField {
                        field: "self_profile.node_id".to_string(),
                        reason: "must not be empty".to_string(),
                    });
                }
                for friend in &state.friends {
                    if let Some(ref pk) = friend.public_key_hex {
                        verifying_key_from_hex(pk)?;
                    }
                }
                for circle in &state.circles {
                    if circle.members.len() > MAX_CIRCLE_MEMBERS {
                        return Err(SocialError::CircleFull {
                            circle_id: circle.circle_id.clone(),
                            max_members: MAX_CIRCLE_MEMBERS,
                        });
                    }
                }
                return Ok(Self {
                    path: path.to_path_buf(),
                    state,
                });
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => return Err(SocialError::Io(err)),
        }
        let normalized_name = if self_display_name.trim().is_empty() {
            trimmed_node_id.to_string()
        } else {
            self_display_name.trim().to_string()
        };
        let state = SocialState {
            schema_version: SOCIAL_SCHEMA_VERSION,
            self_profile: SocialProfile {
                node_id: trimmed_node_id.to_string(),
                display_name: normalized_name,
            },
            friends: Vec::new(),
            circles: Vec::new(),
            chat_messages: HashMap::new(),
            unread_chat_counts: HashMap::new(),
        };
        persist_state(path, &state)?;
        Ok(Self {
            path: path.to_path_buf(),
            state,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn commit(&mut self, next_state: SocialState) -> Result<(), SocialError> {
        persist_state(&self.path, &next_state)?;
        self.state = next_state;
        Ok(())
    }

    pub fn self_profile(&self) -> &SocialProfile {
        &self.state.self_profile
    }

    pub fn set_self_display_name(&mut self, display_name: &str) -> Result<SocialProfile, SocialError> {
        let trimmed = display_name.trim();
        if trimmed.is_empty() {
            return Err(SocialError::InvalidField {
                field: "display_name".to_string(),
                reason: "must not be empty".to_string(),
            });
        }
        let mut next_state = self.state.clone();
        next_state.self_profile.display_name = trimmed.to_string();
        let self_node_id = next_state.self_profile.node_id.clone();
        for circle in &mut next_state.circles {
            for member in &mut circle.members {
                if member.node_id == self_node_id {
                    member.display_name = trimmed.to_string();
                }
            }
        }
        let updated = next_state.self_profile.clone();
        self.commit(next_state)?;
        Ok(updated)
    }

    pub fn add_friend(
        &mut self,
        node_id: &str,
        display_name: &str,
        public_key_hex: Option<String>,
    ) -> Result<FriendRecord, SocialError> {
        let trimmed_node_id = node_id.trim();
        if trimmed_node_id.is_empty() {
            return Err(SocialError::InvalidField {
                field: "node_id".to_string(),
                reason: "must not be empty".to_string(),
            });
        }
        let normalized_pk = match public_key_hex {
            Some(pk) => {
                let verified = verifying_key_from_hex(&pk)?;
                Some(hex::encode(verified.to_bytes()))
            }
            None => None,
        };
        let normalized_name = if display_name.trim().is_empty() {
            trimmed_node_id.to_string()
        } else {
            display_name.trim().to_string()
        };
        let mut next_state = self.state.clone();
        if let Some(existing) = next_state
            .friends
            .iter_mut()
            .find(|friend| friend.node_id == trimmed_node_id)
        {
            if let Some(pk) = normalized_pk {
                if let Some(ref pinned_pk) = existing.public_key_hex {
                    if !pinned_pk.eq_ignore_ascii_case(&pk) {
                        return Err(SocialError::PublicKeyMismatch {
                            node_id: trimmed_node_id.to_string(),
                        });
                    }
                } else {
                    existing.public_key_hex = Some(pk);
                }
            }
            existing.display_name = normalized_name;
            let updated = existing.clone();
            self.commit(next_state)?;
            return Ok(updated);
        }
        let record = FriendRecord {
            node_id: trimmed_node_id.to_string(),
            display_name: normalized_name,
            public_key_hex: normalized_pk,
            activity: PresenceActivity::Offline,
            shared_games_count: 0,
            last_seen_at: None,
            added_at: Utc::now(),
        };
        next_state.friends.push(record.clone());
        self.commit(next_state)?;
        Ok(record)
    }

    pub fn remove_friend(&mut self, node_id: &str) -> Result<bool, SocialError> {
        let trimmed_node_id = node_id.trim();
        let mut next_state = self.state.clone();
        let before = next_state.friends.len();
        next_state
            .friends
            .retain(|friend| friend.node_id != trimmed_node_id);
        let removed = next_state.friends.len() != before;
        if removed {
            self.commit(next_state)?;
        }
        Ok(removed)
    }

    pub fn list_friends(&self) -> Vec<FriendRecord> {
        self.state.friends.clone()
    }

    pub fn get_friend(&self, node_id: &str) -> Option<FriendRecord> {
        let trimmed_node_id = node_id.trim();
        self.state
            .friends
            .iter()
            .find(|friend| friend.node_id == trimmed_node_id)
            .cloned()
    }

    pub fn apply_verified_presence(
        &mut self,
        heartbeat: &SignedPresenceHeartbeat,
        now: DateTime<Utc>,
        max_age_secs: i64,
    ) -> Result<FriendRecord, SocialError> {
        verify_presence(heartbeat, now, max_age_secs)?;
        let normalized_pk = hex::encode(verifying_key_from_hex(&heartbeat.public_key_hex)?.to_bytes());
        let mut next_state = self.state.clone();
        let friend = next_state
            .friends
            .iter_mut()
            .find(|friend| friend.node_id == heartbeat.payload.node_id)
            .ok_or_else(|| SocialError::FriendNotFound(heartbeat.payload.node_id.clone()))?;

        if let Some(ref pinned_pk) = friend.public_key_hex {
            if !pinned_pk.eq_ignore_ascii_case(&normalized_pk) {
                return Err(SocialError::PublicKeyMismatch {
                    node_id: heartbeat.payload.node_id.clone(),
                });
            }
        } else {
            friend.public_key_hex = Some(normalized_pk);
        }

        if let Some(prev_seen) = friend.last_seen_at
            && heartbeat.payload.timestamp <= prev_seen
        {
            let age_secs = now
                .signed_duration_since(heartbeat.payload.timestamp)
                .num_seconds();
            return Err(SocialError::StalePresence {
                age_secs,
                max_age_secs,
            });
        }

        if !heartbeat.payload.display_name.trim().is_empty() {
            friend.display_name = heartbeat.payload.display_name.trim().to_string();
        }
        friend.activity = heartbeat.payload.activity.clone();
        friend.shared_games_count = heartbeat.payload.shared_games_count;
        friend.last_seen_at = Some(heartbeat.payload.timestamp);
        let updated = friend.clone();
        self.commit(next_state)?;
        Ok(updated)
    }

    pub fn create_circle(&mut self, name: &str) -> Result<CircleConfig, SocialError> {
        let trimmed_name = name.trim();
        if trimmed_name.is_empty() {
            return Err(SocialError::InvalidField {
                field: "name".to_string(),
                reason: "must not be empty".to_string(),
            });
        }
        let now = Utc::now();
        let circle_id = format!("circle-{}", random_hex(16));
        let owner_node_id = self.state.self_profile.node_id.clone();
        let owner_member = CircleMember {
            node_id: owner_node_id.clone(),
            display_name: self.state.self_profile.display_name.clone(),
            role: CIRCLE_ROLE_OWNER.to_string(),
            joined_at: now,
        };
        let circle = CircleConfig {
            circle_id,
            name: trimmed_name.to_string(),
            owner_node_id,
            members: vec![owner_member],
            created_at: now,
        };
        let mut next_state = self.state.clone();
        next_state.circles.push(circle.clone());
        self.commit(next_state)?;
        Ok(circle)
    }

    pub fn create_circle_invite(
        &self,
        circle_id: &str,
        ttl_secs: i64,
    ) -> Result<CircleInvite, SocialError> {
        if ttl_secs <= 0 {
            return Err(SocialError::InvalidField {
                field: "ttl_secs".to_string(),
                reason: "must be positive".to_string(),
            });
        }
        let ttl = Duration::try_seconds(ttl_secs).ok_or_else(|| SocialError::InvalidField {
            field: "ttl_secs".to_string(),
            reason: "value out of range".to_string(),
        })?;
        let expires_at = Utc::now()
            .checked_add_signed(ttl)
            .ok_or_else(|| SocialError::InvalidField {
                field: "ttl_secs".to_string(),
                reason: "expiration timestamp overflow".to_string(),
            })?;
        let circle = self
            .state
            .circles
            .iter()
            .find(|c| c.circle_id == circle_id)
            .ok_or_else(|| SocialError::CircleNotFound(circle_id.to_string()))?;
        if circle.members.len() >= MAX_CIRCLE_MEMBERS {
            return Err(SocialError::CircleFull {
                circle_id: circle.circle_id.clone(),
                max_members: MAX_CIRCLE_MEMBERS,
            });
        }
        let owner_display_name = circle
            .members
            .iter()
            .find(|m| m.node_id == circle.owner_node_id)
            .map(|m| m.display_name.clone())
            .unwrap_or_else(|| self.state.self_profile.display_name.clone());
        Ok(CircleInvite {
            circle_id: circle.circle_id.clone(),
            circle_name: circle.name.clone(),
            owner_node_id: circle.owner_node_id.clone(),
            owner_display_name,
            invite_secret_hex: random_hex(32),
            expires_at,
        })
    }

    pub fn join_circle_from_invite(
        &mut self,
        code: &str,
        now: DateTime<Utc>,
    ) -> Result<CircleConfig, SocialError> {
        let invite = decode_circle_invite(code)?;
        if invite.expires_at <= now {
            return Err(SocialError::InviteExpired(invite.expires_at));
        }
        let invite_circle_id = invite.circle_id.trim().to_string();
        let invite_circle_name = invite.circle_name.trim().to_string();
        let invite_owner_node_id = invite.owner_node_id.trim().to_string();
        let invite_owner_display_name = invite.owner_display_name.trim().to_string();

        let self_node_id = self.state.self_profile.node_id.clone();
        let self_display_name = self.state.self_profile.display_name.clone();
        let mut next_state = self.state.clone();

        if let Some(existing_idx) = next_state
            .circles
            .iter()
            .position(|c| c.circle_id == invite_circle_id)
        {
            let circle = &mut next_state.circles[existing_idx];
            if circle.owner_node_id != invite_owner_node_id {
                return Err(SocialError::InvalidInvite(
                    "circle owner mismatch".to_string(),
                ));
            }
            if let Some(member) = circle.members.iter_mut().find(|m| m.node_id == self_node_id) {
                member.display_name = self_display_name;
            } else {
                if circle.members.len() >= MAX_CIRCLE_MEMBERS {
                    return Err(SocialError::CircleFull {
                        circle_id: circle.circle_id.clone(),
                        max_members: MAX_CIRCLE_MEMBERS,
                    });
                }
                let role = if self_node_id == circle.owner_node_id {
                    CIRCLE_ROLE_OWNER
                } else {
                    CIRCLE_ROLE_MEMBER
                };
                circle.members.push(CircleMember {
                    node_id: self_node_id,
                    display_name: self_display_name,
                    role: role.to_string(),
                    joined_at: now,
                });
            }
            let updated = circle.clone();
            self.commit(next_state)?;
            return Ok(updated);
        }

        let mut members = vec![CircleMember {
            node_id: invite_owner_node_id.clone(),
            display_name: invite_owner_display_name,
            role: CIRCLE_ROLE_OWNER.to_string(),
            joined_at: now,
        }];
        if self_node_id != invite_owner_node_id {
            members.push(CircleMember {
                node_id: self_node_id,
                display_name: self_display_name,
                role: CIRCLE_ROLE_MEMBER.to_string(),
                joined_at: now,
            });
        }
        let circle = CircleConfig {
            circle_id: invite_circle_id,
            name: invite_circle_name,
            owner_node_id: invite_owner_node_id,
            members,
            created_at: now,
        };
        next_state.circles.push(circle.clone());
        self.commit(next_state)?;
        Ok(circle)
    }

    pub fn add_circle_member(
        &mut self,
        circle_id: &str,
        node_id: &str,
        display_name: &str,
        role: Option<&str>,
    ) -> Result<CircleConfig, SocialError> {
        let trimmed_node_id = node_id.trim();
        if trimmed_node_id.is_empty() {
            return Err(SocialError::InvalidField {
                field: "node_id".to_string(),
                reason: "must not be empty".to_string(),
            });
        }
        let normalized_name = if display_name.trim().is_empty() {
            trimmed_node_id.to_string()
        } else {
            display_name.trim().to_string()
        };
        let mut next_state = self.state.clone();
        let circle = next_state
            .circles
            .iter_mut()
            .find(|c| c.circle_id == circle_id)
            .ok_or_else(|| SocialError::CircleNotFound(circle_id.to_string()))?;

        if let Some(existing) = circle
            .members
            .iter_mut()
            .find(|member| member.node_id == trimmed_node_id)
        {
            existing.display_name = normalized_name;
            if let Some(role_value) = role.map(str::trim).filter(|r| !r.is_empty()) {
                existing.role = role_value.to_string();
            }
            let updated = circle.clone();
            self.commit(next_state)?;
            return Ok(updated);
        }

        if circle.members.len() >= MAX_CIRCLE_MEMBERS {
            return Err(SocialError::CircleFull {
                circle_id: circle.circle_id.clone(),
                max_members: MAX_CIRCLE_MEMBERS,
            });
        }

        let resolved_role = role
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .unwrap_or(CIRCLE_ROLE_MEMBER)
            .to_string();
        circle.members.push(CircleMember {
            node_id: trimmed_node_id.to_string(),
            display_name: normalized_name,
            role: resolved_role,
            joined_at: Utc::now(),
        });
        let updated = circle.clone();
        self.commit(next_state)?;
        Ok(updated)
    }

    pub fn leave_circle(&mut self, circle_id: &str) -> Result<bool, SocialError> {
        let mut next_state = self.state.clone();
        let before = next_state.circles.len();
        next_state
            .circles
            .retain(|circle| circle.circle_id != circle_id);
        let removed = next_state.circles.len() != before;
        if removed {
            self.commit(next_state)?;
        }
        Ok(removed)
    }

    pub fn list_circles(&self) -> Vec<CircleConfig> {
        self.state.circles.clone()
    }

    pub fn get_circle(&self, circle_id: &str) -> Option<CircleConfig> {
        self.state
            .circles
            .iter()
            .find(|circle| circle.circle_id == circle_id)
            .cloned()
    }

    pub fn record_chat_message(
        &mut self,
        peer_node_id: &str,
        msg: SignedChatMessage,
        incoming: bool,
    ) -> Result<bool, SocialError> {
        let trimmed_peer = peer_node_id.trim();
        if trimmed_peer.is_empty() {
            return Err(SocialError::InvalidField {
                field: "peer_node_id".to_string(),
                reason: "must not be empty".to_string(),
            });
        }
        if msg.message_id.trim().is_empty() {
            return Err(SocialError::InvalidField {
                field: "message_id".to_string(),
                reason: "must not be empty".to_string(),
            });
        }
        if let Some(existing) = self.state.chat_messages.get(trimmed_peer)
            && existing
                .iter()
                .any(|item| item.message_id == msg.message_id)
        {
            return Ok(false);
        }
        let mut next_state = self.state.clone();
        let history = next_state
            .chat_messages
            .entry(trimmed_peer.to_string())
            .or_default();
        history.push(msg);
        if history.len() > MAX_CHAT_MESSAGES_PER_PEER {
            let excess = history.len() - MAX_CHAT_MESSAGES_PER_PEER;
            history.drain(0..excess);
        }
        if incoming {
            let unread = next_state
                .unread_chat_counts
                .entry(trimmed_peer.to_string())
                .or_insert(0);
            *unread = unread.saturating_add(1);
        }
        self.commit(next_state)?;
        Ok(true)
    }

    pub fn list_chat_messages(&self, peer_node_id: &str, limit: usize) -> Vec<SignedChatMessage> {
        let trimmed_peer = peer_node_id.trim();
        match self.state.chat_messages.get(trimmed_peer) {
            Some(history) => {
                let start = history.len().saturating_sub(limit);
                history[start..].to_vec()
            }
            None => Vec::new(),
        }
    }

    pub fn mark_chat_read(&mut self, peer_node_id: &str) -> Result<(), SocialError> {
        let trimmed_peer = peer_node_id.trim();
        if trimmed_peer.is_empty() {
            return Err(SocialError::InvalidField {
                field: "peer_node_id".to_string(),
                reason: "must not be empty".to_string(),
            });
        }
        let mut next_state = self.state.clone();
        next_state
            .unread_chat_counts
            .insert(trimmed_peer.to_string(), 0);
        self.commit(next_state)?;
        Ok(())
    }

    pub fn unread_chat_counts(&self) -> HashMap<String, u32> {
        self.state.unread_chat_counts.clone()
    }

    pub fn total_unread_chat_count(&self) -> u32 {
        self.state
            .unread_chat_counts
            .values()
            .copied()
            .fold(0u32, u32::saturating_add)
    }
}
