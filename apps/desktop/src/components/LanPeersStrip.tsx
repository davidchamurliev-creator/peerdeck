import { useCallback, useEffect, useState } from "react";
import { Check, Link2, Radio, RefreshCw, UserPlus, Wifi } from "lucide-react";
import * as api from "../api/client";
import type { LanConnectMode, LanPeerView } from "../types/opendepot";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";

interface LanPeersStripProps {
  open: boolean;
  compact?: boolean;
  lang?: ResolvedUiLanguage;
  onConnected?: () => Promise<void> | void;
  onNotify?: (tone: "info" | "success" | "error", message: string) => void;
}

export function LanPeersStrip({
  open,
  compact = false,
  lang = "en",
  onConnected,
  onNotify
}: LanPeersStripProps) {
  const t = createTranslator(lang);
  const [peers, setPeers] = useState<LanPeerView[]>([]);
  const [refreshing, setRefreshing] = useState(false);
  const [connectingKey, setConnectingKey] = useState<string | null>(null);

  const loadPeers = useCallback(async (showSpinner = false) => {
    if (showSpinner) {
      setRefreshing(true);
    }
    try {
      const found = await api.listLanPeers();
      setPeers(found);
    } catch {
      void 0;
    } finally {
      if (showSpinner) {
        setRefreshing(false);
      }
    }
  }, []);

  useEffect(() => {
    if (!open) {
      return;
    }
    loadPeers(false).catch(() => {});
    const timer = window.setInterval(() => {
      loadPeers(false).catch(() => {});
    }, 6000);
    return () => window.clearInterval(timer);
  }, [open, loadPeers]);

  const handleConnect = async (peer: LanPeerView, mode: LanConnectMode) => {
    const busyKey = `${peer.node_id}:${mode}`;
    if (connectingKey) {
      return;
    }
    setConnectingKey(busyKey);
    try {
      const result = await api.connectLanPeer(peer.node_id, mode);
      await loadPeers(false);
      await onConnected?.();
      const details: string[] = [];
      if (result.added_friend) {
        details.push(t("lan.friendAdded"));
      }
      if (result.added_source) {
        details.push(
          result.synced_games > 0
            ? `${result.synced_games} ${result.synced_games === 1 ? t("common.game") : t("common.games")}`
            : t("lan.libraryConnected")
        );
      }
      const suffix = details.length > 0 ? ` (${details.join(", ")})` : "";
      onNotify?.(
        "success",
        `${t("lan.connectedToast")}: ${result.display_name}${suffix}`
      );
    } catch (error) {
      onNotify?.(
        "error",
        error instanceof Error ? error.message : "Failed to connect LAN peer."
      );
    } finally {
      setConnectingKey(null);
    }
  };

  if (!open) {
    return null;
  }

  return (
    <div className={`ps-lan-strip ${compact ? "compact" : ""}`} role="region" aria-label={t("lan.nearbyTitle")}>
      <div className="ps-lan-strip-head">
        <div className="ps-lan-strip-title-wrap">
          <Wifi size={14} strokeWidth={1.8} />
          <span className="ps-lan-strip-title">{t("lan.nearbyTitle")}</span>
          {peers.length > 0 && (
            <span className="ps-lan-strip-count">{peers.length}</span>
          )}
        </div>
        <button
          type="button"
          className="ps-btn ps-btn-ghost ps-btn-sm"
          disabled={refreshing}
          onClick={() => {
            loadPeers(true).catch(() => {});
          }}
        >
          <RefreshCw size={12} className={refreshing ? "ps-spin" : ""} />
          <span>{t("lan.refresh")}</span>
        </button>
      </div>

      {peers.length === 0 ? (
        <div className="ps-lan-empty">
          <Radio size={13} strokeWidth={1.7} />
          <span>{t("lan.scanningHint")}</span>
        </div>
      ) : (
        <div className="ps-lan-peer-list">
          {peers.map((peer) => {
            const busyPeer = connectingKey?.startsWith(`${peer.node_id}:`) ?? false;
            const bothConnected = peer.is_friend && peer.is_source_connected;
            return (
              <div key={peer.node_id} className="ps-lan-peer-card">
                <div className="ps-lan-peer-info">
                  <div className="ps-lan-peer-name">{peer.display_name}</div>
                  <div className="ps-lan-peer-meta">
                    <span>{peer.device_os}</span>
                    <span className="ps-mono">{peer.lan_addr}</span>
                    <span>
                      {peer.shared_games_count}{" "}
                      {peer.shared_games_count === 1
                        ? t("common.game")
                        : t("common.games")}{" "}
                      {t("lan.sharedCount")}
                    </span>
                  </div>
                </div>

                <div className="ps-lan-peer-actions">
                  <button
                    type="button"
                    className={`ps-btn ps-btn-sm ${peer.is_friend ? "ps-btn-ghost" : ""}`}
                    disabled={busyPeer || peer.is_friend}
                    onClick={() => {
                      handleConnect(peer, "friend").catch(() => {});
                    }}
                  >
                    {peer.is_friend ? <Check size={12} /> : <UserPlus size={12} />}
                    <span>
                      {connectingKey === `${peer.node_id}:friend`
                        ? t("lan.connecting")
                        : peer.is_friend
                        ? t("lan.friendAdded")
                        : t("lan.addFriend")}
                    </span>
                  </button>

                  <button
                    type="button"
                    className={`ps-btn ps-btn-sm ${peer.is_source_connected ? "ps-btn-ghost" : ""}`}
                    disabled={busyPeer || peer.is_source_connected}
                    onClick={() => {
                      handleConnect(peer, "source").catch(() => {});
                    }}
                  >
                    {peer.is_source_connected ? <Check size={12} /> : <Link2 size={12} />}
                    <span>
                      {connectingKey === `${peer.node_id}:source`
                        ? t("lan.connecting")
                        : peer.is_source_connected
                        ? t("lan.libraryConnected")
                        : t("lan.connectLibrary")}
                    </span>
                  </button>

                  {!bothConnected && (
                    <button
                      type="button"
                      className="ps-btn ps-btn-primary ps-btn-sm"
                      disabled={busyPeer}
                      onClick={() => {
                        handleConnect(peer, "both").catch(() => {});
                      }}
                    >
                      <span>
                        {connectingKey === `${peer.node_id}:both`
                          ? t("lan.connecting")
                          : t("lan.connectAll")}
                      </span>
                    </button>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
