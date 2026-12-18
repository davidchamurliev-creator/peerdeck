import { useMemo, useState } from "react";
import { Check, Copy, FolderSearch, Image, Plus, Radio, Trash2 } from "lucide-react";
import type {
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
  onUnshareGame: (game: InstalledGameView) => Promise<void>;
}

export function HostView({
  shareInfo,
  installedGames,
  uploadPeers,
  onStartSharing,
  onOpenAddGame,
  onEditGame,
  onUnshareGame
}: HostViewProps) {
  const [copiedKey, setCopiedKey] = useState<string | null>(null);

  const sharedGames = useMemo(
    () =>
      installedGames.filter(
        (game) =>
          game.is_local_share ||
          (shareInfo?.source_id && game.source_id === shareInfo.source_id)
      ),
    [installedGames, shareInfo?.source_id]
  );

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
              {shareInfo?.internet_share_code || "Starting P2P endpoint..."}
            </span>
            <button
              type="button"
              className="ps-btn ps-btn-primary ps-btn-sm"
              disabled={!shareInfo?.internet_share_code}
              onClick={() =>
                copyText("iroh", shareInfo?.internet_share_code ?? "")
              }
            >
              {copiedKey === "iroh" ? <Check size={14} /> : <Copy size={14} />}
              <span>{copiedKey === "iroh" ? "Copied" : "Copy Code"}</span>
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
                      <button
                        type="button"
                        className="ps-btn ps-btn-ghost ps-btn-sm"
                        onClick={() => onUnshareGame(game)}
                        title="Stop sharing without deleting local files"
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
