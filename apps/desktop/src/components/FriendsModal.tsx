import { useEffect, useMemo, useRef, useState } from "react";
import {
  Award,
  Check,
  ChevronLeft,
  Copy,
  Download,
  Edit3,
  Gamepad2,
  Keyboard,
  LogOut,
  MessageSquare,
  Plus,
  QrCode,
  RefreshCw,
  Send,
  Trash2,
  UserPlus,
  X
} from "lucide-react";
import * as api from "../api/client";
import type {
  ChatGameCardView,
  ChatMessageView,
  FriendTrophySummaryView,
  InstalledGameView,
  ShareInfo,
  SocialStateView,
  UnreadChatCountsView
} from "../types/opendepot";
import {
  formatCountLabel,
  formatDateTime,
  getCoverGradient
} from "../utils/format";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import type { VirtualKeyboardConfig } from "./GamepadKeyboardModal";
import { LanPeersStrip } from "./LanPeersStrip";
import { buildPeerdeckConnectUri, QrCodeCard } from "./QrCodeCard";
import { SafeImage } from "./SafeImage";

interface FriendsModalProps {
  open: boolean;
  social: SocialStateView | null;
  unreadByPeer?: Record<string, number>;
  incomingChatMessage?: ChatMessageView | null;
  installedGames?: InstalledGameView[];
  shareInfo?: ShareInfo | null;
  initialFriendCode?: string;
  initialFriendCodeNonce?: number;
  lang?: ResolvedUiLanguage;
  onClose: () => void;
  onUnreadCountsChanged?: (counts: UnreadChatCountsView) => void;
  onConnectSharedGame?: (shareCode: string) => Promise<void>;
  onLanPeerConnected?: () => Promise<void> | void;
  onNotify?: (tone: "info" | "success" | "error", message: string) => void;
  onSetDisplayName: (name: string) => Promise<void>;
  onAddFriend: (code: string, displayName?: string) => Promise<void>;
  onRemoveFriend: (nodeId: string) => Promise<void>;
  onSyncFriendGames: (shareCode: string) => Promise<void>;
  onCreateCircle: (name: string) => Promise<void>;
  onJoinCircle: (inviteCode: string) => Promise<void>;
  onLeaveCircle: (circleId: string) => Promise<void>;
  onRegenerateCircleInvite: (circleId: string) => Promise<string>;
  onOpenVirtualKeyboard?: (config: VirtualKeyboardConfig) => void;
}

export function FriendsModal({
  open,
  social,
  unreadByPeer = {},
  incomingChatMessage = null,
  installedGames = [],
  shareInfo = null,
  initialFriendCode = "",
  initialFriendCodeNonce = 0,
  lang = "en",
  onClose,
  onUnreadCountsChanged,
  onConnectSharedGame,
  onLanPeerConnected,
  onNotify,
  onSetDisplayName,
  onAddFriend,
  onRemoveFriend,
  onSyncFriendGames,
  onCreateCircle,
  onJoinCircle,
  onLeaveCircle,
  onRegenerateCircleInvite,
  onOpenVirtualKeyboard
}: FriendsModalProps) {
  const t = createTranslator(lang);
  const [editingName, setEditingName] = useState(false);
  const [nameDraft, setNameDraft] = useState(social?.display_name ?? "Player");
  const [friendCodeInput, setFriendCodeInput] = useState("");
  const [friendNameInput, setFriendNameInput] = useState("");
  const [circleNameInput, setCircleNameInput] = useState("");
  const [joinInviteInput, setJoinInviteInput] = useState("");
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [showQr, setShowQr] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [trophySummaries, setTrophySummaries] = useState<
    Record<string, FriendTrophySummaryView | "loading" | "offline">
  >({});

  const [activeChatPeerId, setActiveChatPeerId] = useState<string | null>(null);
  const [chatMessages, setChatMessages] = useState<ChatMessageView[]>([]);
  const [chatLoading, setChatLoading] = useState(false);
  const [chatInput, setChatInput] = useState("");
  const [chatSending, setChatSending] = useState(false);
  const [sharePickerOpen, setSharePickerOpen] = useState(false);
  const [attachedGameCard, setAttachedGameCard] = useState<ChatGameCardView | null>(
    null
  );
  const [connectingCardId, setConnectingCardId] = useState<string | null>(null);
  const chatEndRef = useRef<HTMLDivElement | null>(null);
  const friendCodeInputRef = useRef<HTMLInputElement | null>(null);
  const chatReqIdRef = useRef(0);

  const shareableGames = useMemo(() => {
    return [...installedGames].sort((a, b) => {
      const shareDiff = Number(Boolean(b.is_local_share)) - Number(Boolean(a.is_local_share));
      if (shareDiff !== 0) {
        return shareDiff;
      }
      return a.title.localeCompare(b.title);
    });
  }, [installedGames]);

  useEffect(() => {
    if (social) {
      setNameDraft(social.display_name);
    }
  }, [social]);

  useEffect(() => {
    if (!open) {
      setTrophySummaries({});
      setActiveChatPeerId(null);
      setChatMessages([]);
      setChatInput("");
      setSharePickerOpen(false);
      setAttachedGameCard(null);
      setShowQr(false);
    }
  }, [open]);

  useEffect(() => {
    if (!open || initialFriendCodeNonce === 0) {
      return;
    }
    const trimmed = initialFriendCode.trim();
    if (!trimmed) {
      return;
    }
    setActiveChatPeerId(null);
    setFriendCodeInput(trimmed);
    window.setTimeout(() => {
      friendCodeInputRef.current?.focus();
      friendCodeInputRef.current?.scrollIntoView({
        behavior: "smooth",
        block: "center"
      });
    }, 60);
  }, [open, initialFriendCodeNonce, initialFriendCode]);

  useEffect(() => {
    if (!open || !activeChatPeerId) {
      return;
    }
    const reqId = chatReqIdRef.current + 1;
    chatReqIdRef.current = reqId;
    setChatLoading(true);
    setSharePickerOpen(false);
    setAttachedGameCard(null);

    api
      .listFriendChatMessages(activeChatPeerId, 100)
      .then((msgs) => {
        if (chatReqIdRef.current !== reqId) {
          return;
        }
        setChatMessages(msgs);
      })
      .catch((error) => {
        if (chatReqIdRef.current !== reqId) {
          return;
        }
        setChatMessages([]);
        onNotify?.(
          "error",
          error instanceof Error ? error.message : "Unable to load chat messages."
        );
      })
      .finally(() => {
        if (chatReqIdRef.current === reqId) {
          setChatLoading(false);
        }
      });

    api
      .markFriendChatRead(activeChatPeerId)
      .then(() => api.getUnreadChatCounts())
      .then((counts) => {
        onUnreadCountsChanged?.(counts);
      })
      .catch(() => {});
  }, [open, activeChatPeerId, onUnreadCountsChanged, onNotify]);

  useEffect(() => {
    if (!open || !activeChatPeerId || !incomingChatMessage) {
      return;
    }
    const matchesPeer =
      incomingChatMessage.sender_node_id === activeChatPeerId ||
      incomingChatMessage.recipient_node_id === activeChatPeerId;
    if (!matchesPeer) {
      return;
    }
    setChatMessages((prev) => {
      if (prev.some((m) => m.message_id === incomingChatMessage.message_id)) {
        return prev;
      }
      return [...prev, incomingChatMessage];
    });
    if (!incomingChatMessage.is_self) {
      api
        .markFriendChatRead(activeChatPeerId)
        .then(() => api.getUnreadChatCounts())
        .then((counts) => {
          onUnreadCountsChanged?.(counts);
        })
        .catch(() => {});
    }
  }, [open, activeChatPeerId, incomingChatMessage, onUnreadCountsChanged]);

  useEffect(() => {
    if (!activeChatPeerId) {
      return;
    }
    chatEndRef.current?.scrollIntoView({ behavior: "smooth", block: "end" });
  }, [activeChatPeerId, chatMessages.length]);

  if (!open) {
    return null;
  }

  const activeChatFriend = activeChatPeerId
    ? social?.friends.find((f) => f.node_id === activeChatPeerId) ?? null
    : null;

  const handleSelectGameToShare = (game: InstalledGameView) => {
    const shareCode =
      shareInfo?.swarm_share_code?.trim() ||
      shareInfo?.internet_share_code?.trim() ||
      social?.friend_code?.trim() ||
      "";
    const safeCoverUrl =
      game.cover_url &&
      game.cover_url.startsWith("https://") &&
      game.cover_url.length <= 512
        ? game.cover_url
        : null;
    setAttachedGameCard({
      source_id: game.source_id,
      game_id: game.game_id,
      title: game.title,
      share_code: shareCode,
      cover_url: safeCoverUrl
    });
    setSharePickerOpen(false);
  };

  const handleSendChat = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!activeChatPeerId || chatSending) {
      return;
    }
    const trimmed = chatInput.trim();
    if (!trimmed && !attachedGameCard) {
      return;
    }
    setChatSending(true);
    try {
      const sent = await api.sendFriendChatMessage(
        activeChatPeerId,
        trimmed,
        attachedGameCard
      );
      setChatMessages((prev) => {
        if (prev.some((m) => m.message_id === sent.message_id)) {
          return prev;
        }
        return [...prev, sent];
      });
      setChatInput("");
      setAttachedGameCard(null);
      setSharePickerOpen(false);
    } catch (error) {
      onNotify?.(
        "error",
        error instanceof Error ? error.message : "Failed to send message."
      );
    } finally {
      setChatSending(false);
    }
  };

  const handleConnectCard = async (messageId: string, shareCode: string) => {
    if (!shareCode.trim() || !onConnectSharedGame || connectingCardId) {
      return;
    }
    setConnectingCardId(messageId);
    try {
      await onConnectSharedGame(shareCode.trim());
    } finally {
      setConnectingCardId(null);
    }
  };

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
          <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
            {activeChatFriend && (
              <button
                type="button"
                className="ps-btn ps-btn-ghost ps-btn-sm"
                onClick={() => setActiveChatPeerId(null)}
              >
                <ChevronLeft size={15} />
                <span>{t("friends.backToFriends")}</span>
              </button>
            )}
            <h2 className="ps-modal-title">
              {activeChatFriend ? activeChatFriend.display_name : t("friends.title")}
            </h2>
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
          ) : activeChatFriend ? (
            <div className="ps-chat-pane">
              <div className="ps-chat-peer-bar">
                <div className="ps-avatar" style={{ width: 34, height: 34, fontSize: 12 }}>
                  {activeChatFriend.display_name.slice(0, 2).toUpperCase()}
                </div>
                <div style={{ minWidth: 0, flex: 1 }}>
                  <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                    {activeChatFriend.display_name}
                  </div>
                  <div style={{ fontSize: 12, color: "var(--ps-text-secondary)" }}>
                    {activeChatFriend.status === "playing" && activeChatFriend.current_game
                      ? `${t("common.playing")} ${activeChatFriend.current_game}`
                      : activeChatFriend.status === "online"
                      ? t("common.online")
                      : activeChatFriend.status === "away"
                      ? t("common.away")
                      : `${t("friends.lastSeen")} ${formatDateTime(activeChatFriend.last_seen_at, lang)}`}
                  </div>
                </div>
                <span style={{ fontSize: 11.5, color: "var(--ps-text-muted)" }}>
                  {t("friends.chatWith")}
                </span>
              </div>

              <div className="ps-chat-messages" role="log" aria-live="polite">
                {chatLoading ? (
                  <div className="ps-chat-empty">{t("common.loading")}</div>
                ) : chatMessages.length === 0 ? (
                  <div className="ps-chat-empty">{t("friends.chatEmpty")}</div>
                ) : (
                  chatMessages.map((msg) => {
                    const card = msg.game_card;
                    const cardGradient = card ? getCoverGradient(card.title) : null;
                    return (
                      <div
                        key={msg.message_id}
                        className={`ps-chat-row ${msg.is_self ? "self" : "peer"}`}
                      >
                        <div className={`ps-chat-bubble ${msg.is_self ? "self" : "peer"}`}>
                          {!msg.is_self && (
                            <div className="ps-chat-sender">{msg.sender_display_name}</div>
                          )}
                          {msg.body && <div className="ps-chat-text">{msg.body}</div>}

                          {card && (
                            <div className="ps-chat-game-card">
                              <div className="ps-chat-game-thumb">
                                <SafeImage
                                  src={card.cover_url}
                                  alt={card.title}
                                  className="ps-tile-art"
                                  fallback={
                                    <div
                                      className="ps-tile-monogram"
                                      style={{
                                        background: cardGradient?.background,
                                        fontSize: 14
                                      }}
                                    >
                                      {cardGradient?.monogram}
                                    </div>
                                  }
                                />
                              </div>
                              <div className="ps-chat-game-info">
                                <div className="ps-chat-game-kicker">
                                  {t("friends.sharedGameCard")}
                                </div>
                                <div className="ps-chat-game-title">{card.title}</div>
                              </div>
                              {card.share_code && onConnectSharedGame && (
                                <button
                                  type="button"
                                  className="ps-btn ps-btn-primary ps-btn-sm"
                                  disabled={connectingCardId === msg.message_id}
                                  onClick={() => {
                                    handleConnectCard(
                                      msg.message_id,
                                      card.share_code
                                    ).catch(() => {});
                                  }}
                                >
                                  <Download size={13} />
                                  <span>{t("friends.connectInstall")}</span>
                                </button>
                              )}
                            </div>
                          )}

                          <div className="ps-chat-meta">
                            <span>{formatDateTime(msg.sent_at, lang)}</span>
                            {msg.is_self && (
                              <span>
                                {msg.delivered
                                  ? t("friends.delivered")
                                  : t("friends.savedLocally")}
                              </span>
                            )}
                          </div>
                        </div>
                      </div>
                    );
                  })
                )}
                <div ref={chatEndRef} />
              </div>

              {sharePickerOpen && (
                <div className="ps-chat-share-picker">
                  <div className="ps-chat-share-picker-head">
                    <span className="ps-label">{t("friends.pickGameToShare")}</span>
                    <button
                      type="button"
                      className="ps-icon-btn"
                      style={{ width: 26, height: 26 }}
                      onClick={() => setSharePickerOpen(false)}
                      aria-label={t("common.close")}
                    >
                      <X size={13} />
                    </button>
                  </div>
                  {shareableGames.length === 0 ? (
                    <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", padding: "8px 0" }}>
                      {t("friends.noGamesToShare")}
                    </div>
                  ) : (
                    <div className="ps-chat-share-list">
                      {shareableGames.map((game) => {
                        const gradient = getCoverGradient(game.title);
                        return (
                          <button
                            key={`${game.source_id}::${game.game_id}`}
                            type="button"
                            className="ps-chat-share-option"
                            onClick={() => handleSelectGameToShare(game)}
                          >
                            <div className="ps-chat-share-thumb">
                              <SafeImage
                                src={game.cover_url}
                                alt={game.title}
                                className="ps-tile-art"
                                fallback={
                                  <div
                                    className="ps-tile-monogram"
                                    style={{ background: gradient.background, fontSize: 11 }}
                                  >
                                    {gradient.monogram}
                                  </div>
                                }
                              />
                            </div>
                            <span className="ps-chat-share-title">{game.title}</span>
                          </button>
                        );
                      })}
                    </div>
                  )}
                </div>
              )}

              {attachedGameCard && (
                <div className="ps-chat-attached-bar">
                  <Gamepad2 size={14} />
                  <span style={{ flex: 1, minWidth: 0, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                    {t("friends.attachedGame")}: {attachedGameCard.title}
                  </span>
                  <button
                    type="button"
                    className="ps-icon-btn"
                    style={{ width: 24, height: 24 }}
                    onClick={() => setAttachedGameCard(null)}
                    aria-label={t("common.clear")}
                  >
                    <X size={12} />
                  </button>
                </div>
              )}

              <form className="ps-chat-composer" onSubmit={handleSendChat}>
                <button
                  type="button"
                  className={`ps-btn ps-btn-sm ${sharePickerOpen || attachedGameCard ? "ps-btn-primary" : ""}`}
                  onClick={() => setSharePickerOpen((prev) => !prev)}
                  title={t("friends.shareGame")}
                >
                  <Gamepad2 size={14} />
                  <span>{t("friends.shareGame")}</span>
                </button>
                <input
                  className="ps-input"
                  style={{ flex: 1, minWidth: 140 }}
                  value={chatInput}
                  onChange={(event) => setChatInput(event.target.value)}
                  placeholder={t("friends.chatPlaceholder")}
                  aria-label={t("friends.chatPlaceholder")}
                />
                {onOpenVirtualKeyboard && (
                  <button
                    type="button"
                    className="ps-vk-trigger-btn"
                    title={t("vk.openButton")}
                    aria-label={t("vk.openButton")}
                    onClick={() =>
                      onOpenVirtualKeyboard({
                        title: activeChatFriend.display_name,
                        initialValue: chatInput,
                        placeholder: t("friends.chatPlaceholder"),
                        onSubmit: (val) => setChatInput(val)
                      })
                    }
                  >
                    <Keyboard size={15} strokeWidth={1.75} />
                  </button>
                )}
                <button
                  type="submit"
                  className="ps-btn ps-btn-primary ps-btn-sm"
                  disabled={chatSending || (!chatInput.trim() && !attachedGameCard)}
                >
                  <Send size={13} />
                  <span>{chatSending ? t("friends.sending") : t("friends.send")}</span>
                </button>
              </form>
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
                    className="ps-btn ps-btn-sm"
                    disabled={!social.friend_code}
                    aria-expanded={showQr}
                    onClick={() => setShowQr((prev) => !prev)}
                  >
                    <QrCode size={13} />
                    <span>{showQr ? t("qr.hideQr") : t("qr.showQr")}</span>
                  </button>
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

                {showQr && social.friend_code && (
                  <QrCodeCard
                    value={buildPeerdeckConnectUri(social.friend_code)}
                    lang={lang}
                  />
                )}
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
                <LanPeersStrip
                  open={open && !activeChatFriend}
                  lang={lang}
                  onConnected={onLanPeerConnected}
                  onNotify={onNotify}
                />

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
                    ref={friendCodeInputRef}
                    className="ps-input ps-mono"
                    style={{ flex: 2, minWidth: 220 }}
                    value={friendCodeInput}
                    onChange={(event) => setFriendCodeInput(event.target.value)}
                    placeholder={t("friends.pasteFriendCode")}
                  />
                  {onOpenVirtualKeyboard && (
                    <button
                      type="button"
                      className="ps-vk-trigger-btn"
                      title={t("vk.openButton")}
                      aria-label={t("vk.openButton")}
                      onClick={() =>
                        onOpenVirtualKeyboard({
                          title: t("friends.title"),
                          initialValue: friendCodeInput,
                          placeholder: t("friends.pasteFriendCode"),
                          onSubmit: (val) => setFriendCodeInput(val)
                        })
                      }
                    >
                      <Keyboard size={15} strokeWidth={1.75} />
                    </button>
                  )}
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
                      const unreadCount = unreadByPeer[friend.node_id] ?? 0;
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
                                  : `${t("friends.lastSeen")} ${formatDateTime(friend.last_seen_at, lang)}`}
                              </div>
                              {trophyEntry && (
                                <div className="ps-friend-trophy-line">
                                  {trophyEntry === "loading"
                                    ? t("friends.loadingTrophies")
                                    : trophyEntry === "offline"
                                    ? t("common.offline")
                                    : `${t("friends.level")} ${trophyEntry.level}, ${formatCountLabel(
                                        trophyEntry.platinum_count,
                                        lang,
                                        "Platinum",
                                        "Platinums",
                                        "платина",
                                        "платины",
                                        "платин"
                                      )}, ${formatCountLabel(
                                        trophyEntry.total_unlocked,
                                        lang,
                                        "Trophy",
                                        "Trophies",
                                        "приз",
                                        "приза",
                                        "призов"
                                      )}`}
                                </div>
                              )}
                            </div>
                          </div>

                          <div style={{ display: "flex", alignItems: "center", gap: 8, flexShrink: 0, flexWrap: "wrap", justifyContent: "flex-end" }}>
                            <button
                              type="button"
                              className="ps-btn ps-btn-sm"
                              onClick={() => setActiveChatPeerId(friend.node_id)}
                            >
                              <MessageSquare size={13} />
                              <span>{t("friends.chat")}</span>
                              {unreadCount > 0 && (
                                <span className="ps-chat-unread-badge">
                                  {unreadCount > 99 ? "99+" : unreadCount}
                                </span>
                              )}
                            </button>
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
