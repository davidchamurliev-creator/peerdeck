import { useEffect, useState } from "react";
import {
  Check,
  Copy,
  Crown,
  Edit3,
  Gamepad2,
  LogOut,
  Plus,
  RefreshCw,
  Trash2,
  UserPlus,
  Users
} from "lucide-react";
import type { SocialStateView } from "../types/opendepot";
import {
  formatConnectionLabel,
  formatDateTime
} from "../utils/format";

interface FriendsViewProps {
  social: SocialStateView | null;
  onSetDisplayName: (name: string) => Promise<void>;
  onAddFriend: (code: string, displayName?: string) => Promise<void>;
  onRemoveFriend: (nodeId: string) => Promise<void>;
  onSyncFriendGames: (shareCode: string) => Promise<void>;
  onCreateCircle: (name: string) => Promise<void>;
  onJoinCircle: (inviteCode: string) => Promise<void>;
  onLeaveCircle: (circleId: string) => Promise<void>;
  onRegenerateCircleInvite: (circleId: string) => Promise<string>;
}

export function FriendsView({
  social,
  onSetDisplayName,
  onAddFriend,
  onRemoveFriend,
  onSyncFriendGames,
  onCreateCircle,
  onJoinCircle,
  onLeaveCircle,
  onRegenerateCircleInvite
}: FriendsViewProps) {
  const [editingName, setEditingName] = useState(false);
  const [nameDraft, setNameDraft] = useState(social?.display_name ?? "Player");
  const [friendCodeInput, setFriendCodeInput] = useState("");
  const [friendNameInput, setFriendNameInput] = useState("");
  const [circleNameInput, setCircleNameInput] = useState("");
  const [joinInviteInput, setJoinInviteInput] = useState("");
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  useEffect(() => {
    if (social) {
      setNameDraft(social.display_name);
    }
  }, [social]);

  const copyValue = async (key: string, value: string) => {
    try {
      await navigator.clipboard.writeText(value);
      setCopiedId(key);
      window.setTimeout(() => setCopiedId(null), 1800);
    } catch {
      setCopiedId(null);
    }
  };

  if (!social) {
    return (
      <div className="ps-scroll-view">
        <div className="ps-glass-card">Loading social profile and Peerdeck Circle...</div>
      </div>
    );
  }

  const circle = social.circle;
  const maxSlots = circle?.max_members ?? 6;
  const emptySlotsCount = circle
    ? Math.max(0, maxSlots - circle.members.length)
    : 0;

  return (
    <div className="ps-scroll-view" style={{ display: "flex", flexDirection: "column", gap: 22 }}>
      <div
        className="ps-glass-card"
        style={{
          display: "flex",
          alignItems: "center",
          justifyContent: "space-between",
          gap: 20,
          flexWrap: "wrap"
        }}
      >
        <div style={{ display: "flex", alignItems: "center", gap: 16 }}>
          <div className="ps-avatar" style={{ width: 58, height: 58, fontSize: 22 }}>
            {social.display_name.slice(0, 2).toUpperCase()}
            <span className="ps-presence-dot ps-presence-online" />
          </div>

          <div>
            {editingName ? (
              <form
                style={{ display: "flex", alignItems: "center", gap: 8 }}
                onSubmit={async (event) => {
                  event.preventDefault();
                  await onSetDisplayName(nameDraft);
                  setEditingName(false);
                }}
              >
                <input
                  className="ps-input"
                  style={{ width: 200, padding: "7px 11px" }}
                  value={nameDraft}
                  onChange={(event) => setNameDraft(event.target.value)}
                  autoFocus
                />
                <button type="submit" className="ps-btn ps-btn-cyan ps-btn-sm">
                  Save
                </button>
                <button
                  type="button"
                  className="ps-btn ps-btn-sm"
                  onClick={() => setEditingName(false)}
                >
                  Cancel
                </button>
              </form>
            ) : (
              <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
                <h1 style={{ margin: 0, fontSize: 24, fontWeight: 800 }}>
                  {social.display_name}
                </h1>
                <button
                  type="button"
                  className="ps-icon-btn"
                  style={{ width: 30, height: 30 }}
                  onClick={() => setEditingName(true)}
                  aria-label="Edit display name"
                >
                  <Edit3 size={14} />
                </button>
              </div>
            )}
            <div style={{ fontSize: 12.5, color: "#8fa3bf", marginTop: 4 }}>
              Share your friend code so friends can see what you play and sync shared libraries
            </div>
          </div>
        </div>

        <div style={{ minWidth: 300, maxWidth: 480, flex: 1 }}>
          <div className="ps-label" style={{ marginBottom: 6 }}>
            Your Friend Code
          </div>
          <div className="ps-code-row">
            <span className="ps-code-text">{social.friend_code}</span>
            <button
              type="button"
              className="ps-btn ps-btn-cyan ps-btn-sm"
              onClick={() => copyValue("self-code", social.friend_code)}
            >
              {copiedId === "self-code" ? <Check size={13} /> : <Copy size={13} />}
              <span>{copiedId === "self-code" ? "Copied" : "Copy"}</span>
            </button>
          </div>
        </div>
      </div>

      <section className="ps-glass-card">
        <div
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            gap: 14,
            flexWrap: "wrap"
          }}
        >
          <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
            <Users size={20} color="#38bdf8" />
            <div>
              <h2 style={{ margin: 0, fontSize: 19, fontWeight: 800 }}>
                {circle ? circle.name : "Peerdeck Circle (1-6 Members)"}
              </h2>
              <div style={{ fontSize: 12.5, color: "#8fa3bf", marginTop: 2 }}>
                {circle
                  ? `${circle.members.length} of ${circle.max_members} slots filled, automatic library sharing and live presence`
                  : "Create a private trusted circle of up to 6 friends or join with an invite code"}
              </div>
            </div>
          </div>

          {circle && (
            <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
              <button
                type="button"
                className="ps-btn ps-btn-cyan ps-btn-sm"
                onClick={() => copyValue("circle-invite", circle.invite_code)}
              >
                {copiedId === "circle-invite" ? <Check size={13} /> : <Copy size={13} />}
                <span>
                  {copiedId === "circle-invite" ? "Invite Copied" : "Copy Invite Code"}
                </span>
              </button>
              <button
                type="button"
                className="ps-btn ps-btn-sm"
                onClick={async () => {
                  const next = await onRegenerateCircleInvite(circle.circle_id);
                  if (next) {
                    await copyValue("circle-invite", next);
                  }
                }}
              >
                <RefreshCw size={13} />
                <span>Rotate Invite</span>
              </button>
              <button
                type="button"
                className="ps-btn ps-btn-danger ps-btn-sm"
                onClick={() => onLeaveCircle(circle.circle_id)}
              >
                <LogOut size={13} />
                <span>Leave Circle</span>
              </button>
            </div>
          )}
        </div>

        {circle ? (
          <>
            <div className="ps-code-row" style={{ marginTop: 14 }}>
              <span className="ps-label" style={{ marginRight: 8 }}>
                Invite Code
              </span>
              <span className="ps-code-text">{circle.invite_code}</span>
            </div>

            <div className="ps-circle-slots">
              {circle.members.map((member, index) => (
                <div key={member.node_id} className="ps-circle-slot">
                  <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
                    <div className="ps-avatar" style={{ width: 36, height: 36, fontSize: 13 }}>
                      {member.display_name.slice(0, 2).toUpperCase()}
                      <span
                        className={`ps-presence-dot ps-presence-${member.status}`}
                      />
                    </div>
                    <div style={{ minWidth: 0 }}>
                      <div
                        style={{
                          fontWeight: 700,
                          fontSize: 14,
                          display: "flex",
                          alignItems: "center",
                          gap: 5
                        }}
                      >
                        <span>{member.display_name}</span>
                        {member.role === "host" && (
                          <Crown size={13} color="#fbbf24" />
                        )}
                      </div>
                      <div style={{ fontSize: 11.5, color: "#8fa3bf" }}>
                        Slot {index + 1} of {maxSlots}
                      </div>
                    </div>
                  </div>
                  {member.current_game ? (
                    <span className="ps-pill emerald" style={{ fontSize: 11.5 }}>
                      <Gamepad2 size={12} />
                      <span>Playing {member.current_game}</span>
                    </span>
                  ) : (
                    <span style={{ fontSize: 12, color: "#94a3b8" }}>
                      {member.status === "online" ? "Online" : "Offline"}
                    </span>
                  )}
                </div>
              ))}

              {Array.from({ length: emptySlotsCount }).map((_, idx) => (
                <div key={`open-${idx}`} className="ps-circle-slot empty">
                  <span>Open Slot {circle.members.length + idx + 1}</span>
                </div>
              ))}
            </div>
          </>
        ) : (
          <div
            style={{
              display: "grid",
              gridTemplateColumns: "repeat(auto-fit, minmax(260px, 1fr))",
              gap: 16,
              marginTop: 16
            }}
          >
            <form
              style={{ display: "flex", flexDirection: "column", gap: 10 }}
              onSubmit={async (event) => {
                event.preventDefault();
                if (!circleNameInput.trim()) {
                  return;
                }
                await onCreateCircle(circleNameInput.trim());
                setCircleNameInput("");
              }}
            >
              <label className="ps-label">Create a New Circle</label>
              <div style={{ display: "flex", gap: 8 }}>
                <input
                  className="ps-input"
                  value={circleNameInput}
                  onChange={(event) => setCircleNameInput(event.target.value)}
                  placeholder="Friday Night Squad"
                />
                <button type="submit" className="ps-btn ps-btn-primary">
                  <Plus size={15} />
                  <span>Create</span>
                </button>
              </div>
            </form>

            <form
              style={{ display: "flex", flexDirection: "column", gap: 10 }}
              onSubmit={async (event) => {
                event.preventDefault();
                if (!joinInviteInput.trim()) {
                  return;
                }
                await onJoinCircle(joinInviteInput.trim());
                setJoinInviteInput("");
              }}
            >
              <label className="ps-label">Join by Invite Code</label>
              <div style={{ display: "flex", gap: 8 }}>
                <input
                  className="ps-input ps-mono"
                  value={joinInviteInput}
                  onChange={(event) => setJoinInviteInput(event.target.value)}
                  placeholder="peerdeck-circle:..."
                />
                <button type="submit" className="ps-btn ps-btn-cyan">
                  Join Circle
                </button>
              </div>
            </form>
          </div>
        )}
      </section>

      <section style={{ display: "flex", flexDirection: "column", gap: 14 }}>
        <div
          style={{
            display: "flex",
            alignItems: "flex-end",
            justifyContent: "space-between",
            gap: 14,
            flexWrap: "wrap"
          }}
        >
          <div>
            <h2 style={{ margin: 0, fontSize: 20, fontWeight: 800 }}>
              Friends ({social.friends.length})
            </h2>
            <div style={{ fontSize: 12.5, color: "#8fa3bf", marginTop: 2 }}>
              Add friends by Internet Code to see live Rich Presence and sync their shared catalog
            </div>
          </div>

          <form
            style={{ display: "flex", gap: 8, flexWrap: "wrap", alignItems: "center" }}
            onSubmit={async (event) => {
              event.preventDefault();
              if (!friendCodeInput.trim()) {
                return;
              }
              setBusy("add-friend");
              try {
                await onAddFriend(
                  friendCodeInput.trim(),
                  friendNameInput.trim() || undefined
                );
                setFriendCodeInput("");
                setFriendNameInput("");
              } finally {
                setBusy(null);
              }
            }}
          >
            <input
              className="ps-input ps-mono"
              style={{ width: 260 }}
              value={friendCodeInput}
              onChange={(event) => setFriendCodeInput(event.target.value)}
              placeholder="iroh:friend-code..."
            />
            <input
              className="ps-input"
              style={{ width: 150 }}
              value={friendNameInput}
              onChange={(event) => setFriendNameInput(event.target.value)}
              placeholder="Nickname (optional)"
            />
            <button
              type="submit"
              className="ps-btn ps-btn-primary"
              disabled={busy === "add-friend"}
            >
              <UserPlus size={15} />
              <span>Add Friend</span>
            </button>
          </form>
        </div>

        <div className="ps-friends-grid">
          {social.friends.map((friend) => (
            <div
              key={friend.node_id}
              className="ps-glass-card"
              style={{ padding: 16, display: "flex", flexDirection: "column", gap: 12 }}
            >
              <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 10 }}>
                <div style={{ display: "flex", alignItems: "center", gap: 12 }}>
                  <div className="ps-avatar">
                    {friend.display_name.slice(0, 2).toUpperCase()}
                    <span
                      className={`ps-presence-dot ps-presence-${friend.status}`}
                    />
                  </div>
                  <div>
                    <div style={{ fontWeight: 700, fontSize: 15 }}>
                      {friend.display_name}
                    </div>
                    <div style={{ fontSize: 12, color: "#8fa3bf" }}>
                      {friend.status === "offline"
                        ? `Last seen ${formatDateTime(friend.last_seen_at)}`
                        : formatConnectionLabel(friend.connection_type)}
                    </div>
                  </div>
                </div>
                <span className="ps-pill">{friend.shared_games_count} games</span>
              </div>

              {friend.status === "playing" && friend.current_game ? (
                <span className="ps-pill emerald" style={{ alignSelf: "flex-start" }}>
                  <Gamepad2 size={13} />
                  <span>Playing {friend.current_game}</span>
                </span>
              ) : (
                <span
                  className={`ps-pill ${friend.status === "online" ? "cyan" : ""}`}
                  style={{ alignSelf: "flex-start" }}
                >
                  {friend.status === "online"
                    ? "Online"
                    : friend.status === "away"
                    ? "Away"
                    : "Offline"}
                </span>
              )}

              <div style={{ display: "flex", gap: 8, marginTop: "auto" }}>
                <button
                  type="button"
                  className="ps-btn ps-btn-cyan ps-btn-sm"
                  style={{ flex: 1 }}
                  disabled={busy === friend.node_id}
                  onClick={async () => {
                    setBusy(friend.node_id);
                    try {
                      await onSyncFriendGames(friend.share_code);
                    } finally {
                      setBusy(null);
                    }
                  }}
                >
                  <RefreshCw size={13} />
                  <span>Sync Shared Games</span>
                </button>
                <button
                  type="button"
                  className="ps-btn ps-btn-danger ps-btn-sm"
                  onClick={() => onRemoveFriend(friend.node_id)}
                  aria-label={`Remove ${friend.display_name}`}
                >
                  <Trash2 size={13} />
                </button>
              </div>
            </div>
          ))}
        </div>
      </section>
    </div>
  );
}
