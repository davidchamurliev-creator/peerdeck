import { useEffect, useState } from "react";
import {
  Award,
  Check,
  Copy,
  Edit3,
  LogOut,
  Plus,
  RefreshCw,
  Trash2,
  UserPlus,
  X
} from "lucide-react";
import * as api from "../api/client";
import type { FriendTrophySummaryView, SocialStateView } from "../types/opendepot";
import { formatDateTime } from "../utils/format";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";

interface FriendsModalProps {
  open: boolean;
  social: SocialStateView | null;
  lang?: ResolvedUiLanguage;
  onClose: () => void;
  onSetDisplayName: (name: string) => Promise<void>;
  onAddFriend: (code: string, displayName?: string) => Promise<void>;
  onRemoveFriend: (nodeId: string) => Promise<void>;
  onSyncFriendGames: (shareCode: string) => Promise<void>;
  onCreateCircle: (name: string) => Promise<void>;
  onJoinCircle: (inviteCode: string) => Promise<void>;
  onLeaveCircle: (circleId: string) => Promise<void>;
  onRegenerateCircleInvite: (circleId: string) => Promise<string>;
}

export function FriendsModal({
  open,
  social,
  lang = "en",
  onClose,
  onSetDisplayName,
  onAddFriend,
  onRemoveFriend,
  onSyncFriendGames,
  onCreateCircle,
  onJoinCircle,
  onLeaveCircle,
  onRegenerateCircleInvite
}: FriendsModalProps) {
  const t = createTranslator(lang);
  const [editingName, setEditingName] = useState(false);
  const [nameDraft, setNameDraft] = useState(social?.display_name ?? "Player");
  const [friendCodeInput, setFriendCodeInput] = useState("");
  const [friendNameInput, setFriendNameInput] = useState("");
  const [circleNameInput, setCircleNameInput] = useState("");
  const [joinInviteInput, setJoinInviteInput] = useState("");
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [trophySummaries, setTrophySummaries] = useState<
    Record<string, FriendTrophySummaryView | "loading" | "offline">
  >({});

  useEffect(() => {
    if (social) {
      setNameDraft(social.display_name);
    }
  }, [social]);

  useEffect(() => {
    if (!open) {
      setTrophySummaries({});
    }
  }, [open]);

  if (!open) {
    return null;
  }

  const handleToggleFriendTrophies = async (nodeId: string) => {
    if (trophySummaries[nodeId]) {
      setTrophySummaries((prev) => {
        const next = { ...prev };
        delete next[nodeId];
        return next;
      });
      return;
    }
    setTrophySummaries((prev) => ({ ...prev, [nodeId]: "loading" }));
    try {
      const summary = await api.getFriendTrophySummary(nodeId);
      setTrophySummaries((prev) => ({
        ...prev,
        [nodeId]: summary.reachable ? summary : "offline"
      }));
    } catch {
      setTrophySummaries((prev) => ({ ...prev, [nodeId]: "offline" }));
    }
  };

  const copyValue = async (key: string, value: string) => {
    try {
      await navigator.clipboard.writeText(value);
      setCopiedId(key);
      window.setTimeout(() => setCopiedId(null), 1800);
    } catch {
      setCopiedId(null);
    }
  };

  const circle = social?.circle ?? null;
  const maxSlots = circle?.max_members ?? 6;
  const emptySlotsCount = circle
    ? Math.max(0, maxSlots - circle.members.length)
    : 0;

  return (
    <div className="ps-modal-backdrop" onClick={onClose}>
      <div
        className="ps-modal"
        onClick={(event) => event.stopPropagation()}
        role="dialog"
        aria-modal="true"
        aria-label={t("friends.title")}
      >
        <div className="ps-modal-header">
          <div>
            <h2 className="ps-modal-title">{t("friends.title")}</h2>
          </div>
          <button
            type="button"
            className="ps-icon-btn"
            onClick={onClose}
            aria-label={t("common.close")}
          >
            <X size={17} />
          </button>
        </div>

        <div className="ps-modal-body ps-friends-body" style={{ display: "flex", flexDirection: "column", gap: 28 }}>
          {!social ? (
            <div style={{ padding: 36, textAlign: "center", color: "var(--ps-text-secondary)" }}>
              {t("friends.loadingProfile")}
            </div>
          ) : (
            <>
              <div style={{ display: "flex", flexDirection: "column", gap: 14, paddingBottom: 24, borderBottom: "1px solid var(--ps-hairline)" }}>
                <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 14, flexWrap: "wrap" }}>
                  <div style={{ display: "flex", alignItems: "center", gap: 14 }}>
                    <div className="ps-avatar" style={{ width: 46, height: 46, fontSize: 16 }}>
                      {social.display_name.slice(0, 2).toUpperCase()}
                    </div>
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
                          style={{ width: 200, padding: "7px 12px" }}
                          value={nameDraft}
                          onChange={(event) => setNameDraft(event.target.value)}
                          autoFocus
                        />
                        <button type="submit" className="ps-btn ps-btn-primary ps-btn-sm">
                          {t("common.save")}
                        </button>
                        <button
                          type="button"
                          className="ps-btn ps-btn-ghost ps-btn-sm"
                          onClick={() => setEditingName(false)}
                        >
                          {t("common.cancel")}
                        </button>
                      </form>
                    ) : (
                      <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
                        <span style={{ fontSize: 20, fontWeight: 400 }}>{social.display_name}</span>
                        <button
                          type="button"
                          className="ps-icon-btn"
                          style={{ width: 30, height: 30 }}
                          onClick={() => setEditingName(true)}
                          aria-label={social.display_name}
                        >
                          <Edit3 size={13} />
                        </button>
                      </div>
                    )}
                  </div>
                </div>

                <div className="ps-code-line">
                  <span className="ps-code-value">{social.friend_code}</span>
                  <button
                    type="button"
                    className="ps-btn ps-btn-primary ps-btn-sm"
                    onClick={() => copyValue("self-code", social.friend_code)}
                  >
                    {copiedId === "self-code" ? <Check size={13} /> : <Copy size={13} />}
                    <span>
                      {copiedId === "self-code"
                        ? t("common.copied")
                        : t("friends.copyFriendCode")}
                    </span>
                  </button>
                </div>
              </div>

              <div style={{ display: "flex", flexDirection: "column", gap: 14, paddingBottom: 24, borderBottom: "1px solid var(--ps-hairline)" }}>
                <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12, flexWrap: "wrap" }}>
                  <div>
                    <div style={{ fontSize: 17, fontWeight: 400 }}>
                      {circle ? circle.name : t("friends.circleDefault")}
                    </div>
                    <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                      {circle
                        ? `${circle.members.length} / ${circle.max_members} ${t("friends.circleMembers")}`
                        : t("friends.circleDesc")}
                    </div>
                  </div>
                  {circle && (
                    <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
                      <button
                        type="button"
                        className="ps-btn ps-btn-sm"
                        onClick={() => copyValue("circle-invite", circle.invite_code)}
                      >
                        {copiedId === "circle-invite" ? <Check size={13} /> : <Copy size={13} />}
                        <span>
                          {copiedId === "circle-invite"
                            ? t("common.copied")
                            : t("friends.copyInvite")}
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
                        <span>{t("friends.rotate")}</span>
                      </button>
                      <button
                        type="button"
                        className="ps-btn ps-btn-danger ps-btn-sm"
                        onClick={() => onLeaveCircle(circle.circle_id)}
                      >
                        <LogOut size={13} />
                        <span>{t("friends.leave")}</span>
                      </button>
                    </div>
                  )}
                </div>

                {circle ? (
                  <div className="ps-circle-slots">
                    {circle.members.map((member) => (
                      <div key={member.node_id} className="ps-circle-slot">
                        <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
                          <div className="ps-avatar" style={{ width: 32, height: 32, fontSize: 12 }}>
                            {member.display_name.slice(0, 2).toUpperCase()}
                          </div>
                          <div style={{ minWidth: 0 }}>
                            <div style={{ fontSize: 14, fontWeight: 500, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                              {member.display_name}
                            </div>
                            <div style={{ fontSize: 12, color: "var(--ps-text-secondary)" }}>
                              {member.current_game
                                ? `${t("common.playing")} ${member.current_game}`
                                : member.status === "online"
                                ? t("common.online")
                                : t("common.offline")}
                            </div>
                          </div>
                        </div>
                      </div>
                    ))}
                    {Array.from({ length: emptySlotsCount }).map((_, idx) => (
                      <div key={`open-${idx}`} className="ps-circle-slot empty">
                        <span>{t("friends.openSlot")}</span>
                      </div>
                    ))}
                  </div>
                ) : (
                  <div style={{ display: "grid", gridTemplateColumns: "repeat(auto-fit, minmax(240px, 1fr))", gap: 12 }}>
                    <form
                      style={{ display: "flex", gap: 8 }}
                      onSubmit={async (event) => {
                        event.preventDefault();
                        if (!circleNameInput.trim()) {
                          return;
                        }
                        await onCreateCircle(circleNameInput.trim());
                        setCircleNameInput("");
                      }}
                    >
                      <input
                        className="ps-input"
                        value={circleNameInput}
                        onChange={(event) => setCircleNameInput(event.target.value)}
                        placeholder={t("friends.newCirclePlaceholder")}
                      />
                      <button type="submit" className="ps-btn ps-btn-primary">
                        <Plus size={15} />
                        <span>{t("friends.create")}</span>
                      </button>
                    </form>

                    <form
                      style={{ display: "flex", gap: 8 }}
                      onSubmit={async (event) => {
                        event.preventDefault();
                        if (!joinInviteInput.trim()) {
                          return;
                        }
                        await onJoinCircle(joinInviteInput.trim());
                        setJoinInviteInput("");
                      }}
                    >
                      <input
                        className="ps-input ps-mono"
                        value={joinInviteInput}
                        onChange={(event) => setJoinInviteInput(event.target.value)}
                        placeholder={t("friends.inviteCodePlaceholder")}
                      />
                      <button type="submit" className="ps-btn">
                        {t("friends.join")}
                      </button>
                    </form>
                  </div>
                )}
              </div>

              <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
                <div style={{ fontSize: 17, fontWeight: 400 }}>
                  {t("friends.title")} ({social.friends.length})
                </div>

                <form
                  style={{ display: "flex", gap: 8, flexWrap: "wrap" }}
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
                    style={{ flex: 2, minWidth: 220 }}
                    value={friendCodeInput}
                    onChange={(event) => setFriendCodeInput(event.target.value)}
                    placeholder={t("friends.pasteFriendCode")}
                  />
                  <input
                    className="ps-input"
                    style={{ flex: 1, minWidth: 140 }}
                    value={friendNameInput}
                    onChange={(event) => setFriendNameInput(event.target.value)}
                    placeholder={t("friends.nicknamePlaceholder")}
                  />
                  <button
                    type="submit"
                    className="ps-btn ps-btn-primary"
                    disabled={busy === "add-friend" || !friendCodeInput.trim()}
                  >
                    <UserPlus size={15} />
                    <span>{t("common.add")}</span>
                  </button>
                </form>

                {social.friends.length === 0 ? (
                  <div style={{ fontSize: 13.5, color: "var(--ps-text-secondary)", padding: "12px 0" }}>
                    {t("friends.noFriendsYet")}
                  </div>
                ) : (
                  <div className="ps-row-list">
                    {social.friends.map((friend) => {
                      const trophyEntry = trophySummaries[friend.node_id];
                      return (
                        <div key={friend.node_id} className="ps-row-item">
                          <div style={{ display: "flex", alignItems: "center", gap: 12, minWidth: 0 }}>
                            <div className="ps-avatar">
                              {friend.display_name.slice(0, 2).toUpperCase()}
                            </div>
                            <div style={{ minWidth: 0 }}>
                              <div style={{ fontSize: 15, fontWeight: 500 }}>
                                {friend.display_name}
                              </div>
                              <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                                {friend.status === "playing" && friend.current_game
                                  ? `${t("common.playing")} ${friend.current_game}`
                                  : friend.status === "online"
                                  ? t("common.online")
                                  : friend.status === "away"
                                  ? t("common.away")
                                  : `${t("friends.lastSeen")} ${formatDateTime(friend.last_seen_at)}`}
                              </div>
                              {trophyEntry && (
                                <div className="ps-friend-trophy-line">
                                  {trophyEntry === "loading"
                                    ? t("friends.loadingTrophies")
                                    : trophyEntry === "offline"
                                    ? t("common.offline")
                                    : `${t("friends.level")} ${trophyEntry.level}, ${trophyEntry.platinum_count} ${trophyEntry.platinum_count === 1 ? t("friends.platinum") : t("friends.platinums")}, ${trophyEntry.total_unlocked} ${trophyEntry.total_unlocked === 1 ? t("friends.trophy") : t("friends.trophies")}`}
                                </div>
                              )}
                            </div>
                          </div>

                          <div style={{ display: "flex", alignItems: "center", gap: 8, flexShrink: 0 }}>
                            <button
                              type="button"
                              className={`ps-btn ps-btn-sm ${trophyEntry ? "ps-btn-primary" : ""}`}
                              disabled={trophyEntry === "loading"}
                              onClick={() => {
                                handleToggleFriendTrophies(friend.node_id).catch(() => {});
                              }}
                            >
                              <Award size={13} />
                              <span>{t("trophies.title")}</span>
                            </button>
                            <button
                              type="button"
                              className="ps-btn ps-btn-sm"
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
                              <span>{t("friends.syncGames")}</span>
                            </button>
                            <button
                              type="button"
                              className="ps-btn ps-btn-ghost ps-btn-sm"
                              onClick={() => onRemoveFriend(friend.node_id)}
                              aria-label={friend.display_name}
                            >
                              <Trash2 size={14} />
                            </button>
                          </div>
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
