import { useEffect, useMemo, useState } from "react";
import { Check, Copy, FolderSearch, Image, PauseCircle, Plus, Radio, Trash2 } from "lucide-react";
import * as api from "../api/client";
import type {
  GameSwarmStatusView,
  InstalledGameView,
  PropertiesTab,
  ShareInfo,
  UploadPeerView
} from "../types/opendepot";
import {
  formatBytes,
  formatConnectionLabel,
  formatSpeed,
  getCoverGradient
} from "../utils/format";
import { SafeImage } from "./SafeImage";

interface HostViewProps {
  shareInfo: ShareInfo | null;
  installedGames: InstalledGameView[];
  uploadPeers: UploadPeerView[];
  onStartSharing: () => Promise<void>;
  onOpenAddGame: (mode: "single" | "bulk") => void;
  onEditGame: (game: InstalledGameView, tab: PropertiesTab) => void;
  onStopLocalSeed: (game: InstalledGameView) => Promise<void>;
  onUnshareGame: (game: InstalledGameView) => Promise<void>;
}

export function HostView({
  shareInfo,
  installedGames,
  uploadPeers,
  onStartSharing,
  onOpenAddGame,
  onEditGame,
  onStopLocalSeed,
  onUnshareGame
}: HostViewProps) {
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [swarmMap, setSwarmMap] = useState<Record<string, GameSwarmStatusView>>({});

  const sharedGames = useMemo(
    () =>
      installedGames.filter(
        (game) =>
          game.is_local_share ||
          (shareInfo?.source_id && game.source_id === shareInfo.source_id)
      ),
    [installedGames, shareInfo?.source_id]
  );

  useEffect(() => {
    let active = true;
    if (sharedGames.length === 0) {
      setSwarmMap({});
      return;
    }
    Promise.allSettled(
      sharedGames.map((g) => api.getGameSwarmStatus(g.source_id, g.game_id))
    ).then((results) => {
      if (!active) {
        return;
      }
      const next: Record<string, GameSwarmStatusView> = {};
      results.forEach((res) => {
        if (res.status === "fulfilled") {
          next[`${res.value.source_id}::${res.value.game_id}`] = res.value;
        }
      });
      setSwarmMap(next);
    });
    return () => {
      active = false;
    };
  }, [sharedGames]);

  const primaryShareCode =
    shareInfo?.swarm_share_code || shareInfo?.internet_share_code || "";

  const copyText = async (key: string, value: string) => {
    if (!value) {
      return;
    }
    try {
      await navigator.clipboard.writeText(value);
      setCopiedKey(key);
      window.setTimeout(() => setCopiedKey(null), 1800);
    } catch {
      setCopiedKey(null);
    }
  };

  return (
    <section className="ps-host-view" aria-label="Host Studio">
      <div className="ps-host-inner">
        <div className="ps-host-block">
          <div style={{ display: "flex", alignItems: "flex-end", justifyContent: "space-between", gap: 16, flexWrap: "wrap" }}>
            <div>
              <h1 className="ps-hero-title">Host</h1>
              <p className="ps-hero-subtitle" style={{ marginTop: 6 }}>
                Share games directly from this PC with friends over P2P or LAN.
              </p>
            </div>
            <div style={{ display: "flex", alignItems: "center", gap: 12, flexWrap: "wrap" }}>
              <button
                type="button"
                className="ps-cta-primary"
                onClick={() => onOpenAddGame("single")}
              >
                <Plus size={16} />
                <span>Add Game</span>
              </button>
              <button
                type="button"
                className="ps-btn"
                style={{ height: 48, padding: "0 22px" }}
                onClick={() => onOpenAddGame("bulk")}
              >
                <FolderSearch size={16} />
                <span>Scan Folder</span>
              </button>
            </div>
          </div>
        </div>

        <div className="ps-host-block">
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12 }}>
            <div>
              <div style={{ fontSize: 18, fontWeight: 400 }}>Your Share Code</div>
              <div style={{ fontSize: 13, color: "var(--ps-text-secondary)", marginTop: 3 }}>
                Friends paste this code into Store to browse and download your shared games.
              </div>
            </div>
            {shareInfo && !shareInfo.active && (
              <button
                type="button"
                className="ps-btn ps-btn-primary ps-btn-sm"
                onClick={onStartSharing}
              >
                <Radio size={14} />
                <span>Start Sharing</span>
              </button>
            )}
          </div>

          <div className="ps-code-line">
            <span className="ps-code-value">
              {primaryShareCode || "Starting P2P endpoint..."}
            </span>
            <button
              type="button"
              className="ps-btn ps-btn-primary ps-btn-sm"
              disabled={!primaryShareCode}
              onClick={() => copyText("iroh", primaryShareCode)}
            >
              {copiedKey === "iroh" ? <Check size={14} /> : <Copy size={14} />}
              <span>{copiedKey === "iroh" ? "Copied" : "Copy Swarm Link"}</span>
            </button>
          </div>

          {shareInfo?.share_url && (
            <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12 }}>
              <span className="ps-mono" style={{ fontSize: 12.5, color: "var(--ps-text-muted)" }}>
                LAN link: {shareInfo.share_url}
              </span>
              <button
                type="button"
                className="ps-btn ps-btn-ghost ps-btn-sm"
                onClick={() => copyText("lan", shareInfo.share_url)}
              >
                {copiedKey === "lan" ? <Check size={13} /> : <Copy size={13} />}
                <span>{copiedKey === "lan" ? "Copied LAN Link" : "Copy LAN Link"}</span>
              </button>
            </div>
          )}
        </div>

        <div className="ps-host-block">
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
            <div style={{ fontSize: 18, fontWeight: 400 }}>
              Shared Games ({sharedGames.length})
            </div>
          </div>

          {sharedGames.length === 0 ? (
            <div style={{ fontSize: 14, color: "var(--ps-text-secondary)", padding: "12px 0" }}>
              No local games shared yet. Add a game folder or scan your Games directory.
            </div>
          ) : (
            <div className="ps-row-list">
              {sharedGames.map((game) => {
                const gradient = getCoverGradient(game.title);
                const swarm = swarmMap[`${game.source_id}::${game.game_id}`];
                const remoteSeeders = swarm ? swarm.peer_node_ids.length : 0;
                const localSeeding = swarm ? swarm.local_host_seeding : true;
                return (
                  <div key={`${game.source_id}::${game.game_id}`} className="ps-row-item">
                    <div style={{ display: "flex", alignItems: "center", gap: 14, minWidth: 0 }}>
                      <div
                        style={{
                          width: 48,
                          height: 48,
                          borderRadius: 10,
                          overflow: "hidden",
                          background: "var(--ps-tile-bg)",
                          flexShrink: 0
                        }}
                      >
                        <SafeImage
                          src={game.cover_url}
                          alt={game.title}
                          className="ps-tile-art"
                          fallback={
                            <div
                              className="ps-tile-monogram"
                              style={{ background: gradient.background, fontSize: 15 }}
                            >
                              {gradient.monogram}
                            </div>
                          }
                        />
                      </div>
                      <div style={{ minWidth: 0 }}>
                        <div style={{ fontSize: 15, fontWeight: 500, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                          {game.title}
                        </div>
                        <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                          v{game.version}, {formatBytes(game.size_bytes)}
                          {remoteSeeders > 0
                            ? `, ${remoteSeeders} swarm ${remoteSeeders === 1 ? "peer" : "peers"}`
                            : ""}
                          {!localSeeding ? ", Swarm hosted only" : ""}
                        </div>
                      </div>
                    </div>

                    <div style={{ display: "flex", alignItems: "center", gap: 8, flexShrink: 0 }}>
                      <button
                        type="button"
                        className="ps-btn ps-btn-sm"
                        onClick={() => onEditGame(game, "artwork")}
                      >
                        <Image size={14} />
                        <span>Artwork</span>
                      </button>
                      {localSeeding && remoteSeeders > 0 && (
                        <button
                          type="button"
                          className="ps-btn ps-btn-ghost ps-btn-sm"
                          onClick={async () => {
                            await onStopLocalSeed(game);
                            const next = await api
                              .getGameSwarmStatus(game.source_id, game.game_id)
                              .catch(() => null);
                            if (next) {
                              setSwarmMap((prev) => ({
                                ...prev,
                                [`${game.source_id}::${game.game_id}`]: next
                              }));
                            }
                          }}
                          title="Stop seeding from this PC while keeping the game alive on swarm peers"
                        >
                          <PauseCircle size={14} />
                          <span>Stop Local Seed</span>
                        </button>
                      )}
                      <button
                        type="button"
                        className="ps-btn ps-btn-ghost ps-btn-sm"
                        onClick={() => onUnshareGame(game)}
                        title="Remove from catalog without deleting local files"
                      >
                        <Trash2 size={14} />
                        <span>Unshare</span>
                      </button>
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>

        <div className="ps-host-block">
          <div style={{ fontSize: 18, fontWeight: 400 }}>
            Active Upload Peers ({uploadPeers.length})
          </div>
          {uploadPeers.length === 0 ? (
            <div style={{ fontSize: 14, color: "var(--ps-text-secondary)", padding: "8px 0" }}>
              No active uploads right now.
            </div>
          ) : (
            <div className="ps-row-list">
              {uploadPeers.map((peer) => (
                <div key={`${peer.peer_id}-${peer.game_id}`} className="ps-row-item">
                  <div style={{ minWidth: 0 }}>
                    <div style={{ fontSize: 14.5, fontWeight: 500 }}>{peer.display_name}</div>
                    <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                      {peer.game_title}, {formatConnectionLabel(peer.connection_type)}
                    </div>
                  </div>
                  <div style={{ textAlign: "right", flexShrink: 0 }}>
                    <div style={{ fontSize: 14, fontWeight: 500 }}>
                      {formatSpeed(peer.upload_speed_bps)}
                    </div>
                    <div style={{ fontSize: 12, color: "var(--ps-text-muted)", marginTop: 2 }}>
                      {formatBytes(peer.uploaded_bytes)} sent
                    </div>
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>
      </div>
    </section>
  );
}
