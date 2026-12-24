import { useEffect, useMemo, useState } from "react";
import {
  Check,
  Copy,
  FolderSearch,
  HardDrive,
  Image,
  PauseCircle,
  Plus,
  QrCode,
  Radio,
  Trash2
} from "lucide-react";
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
  formatCountLabel,
  formatSpeed,
  getCoverGradient
} from "../utils/format";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import { buildPeerdeckConnectUri, QrCodeCard } from "./QrCodeCard";
import { SafeImage } from "./SafeImage";

interface HostViewProps {
  shareInfo: ShareInfo | null;
  installedGames: InstalledGameView[];
  uploadPeers: UploadPeerView[];
  lang?: ResolvedUiLanguage;
  onStartSharing: () => Promise<void>;
  onOpenAddGame: (mode: "single" | "bulk" | "autodiscover") => void;
  onEditGame: (game: InstalledGameView, tab: PropertiesTab) => void;
  onStopLocalSeed: (game: InstalledGameView) => Promise<void>;
  onUnshareGame: (game: InstalledGameView) => Promise<void>;
}

function detectSharedLauncherSource(installPath: string): string | null {
  const lower = installPath.toLowerCase();
  if (lower.includes("steamapps") || lower.includes("steamlibrary")) {
    return "Steam";
  }
  if (lower.includes("epic games")) {
    return "Epic";
  }
  if (lower.includes("gog games") || lower.includes("gog galaxy")) {
    return "GOG";
  }
  if (lower.includes("heroic")) {
    return "Heroic";
  }
  if (lower.includes("lutris")) {
    return "Lutris";
  }
  return null;
}

export function HostView({
  shareInfo,
  installedGames,
  uploadPeers,
  lang = "en",
  onStartSharing,
  onOpenAddGame,
  onEditGame,
  onStopLocalSeed,
  onUnshareGame
}: HostViewProps) {
  const t = createTranslator(lang);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [showQr, setShowQr] = useState(false);
  const [swarmMap, setSwarmMap] = useState<Record<string, GameSwarmStatusView>>({});

  const sharedGames = useMemo(
    () => installedGames.filter((game) => Boolean(game.is_local_share)),
    [installedGames]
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
  const qrConnectUri = useMemo(
    () => buildPeerdeckConnectUri(primaryShareCode),
    [primaryShareCode]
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
    <section className="ps-host-view" aria-label={t("host.title")}>
      <div className="ps-host-inner">
        <div className="ps-host-block">
          <div style={{ display: "flex", alignItems: "flex-end", justifyContent: "space-between", gap: 16, flexWrap: "wrap" }}>
            <div>
              <h1 className="ps-hero-title">{t("host.title")}</h1>
              <p className="ps-hero-subtitle" style={{ marginTop: 6 }}>
                {t("host.subtitle")}
              </p>
              <div className="ps-host-launchers-strip" aria-label={t("launcher.unifiedHint")}>
                <span className="ps-launcher-badge">Steam</span>
                <span className="ps-launcher-badge">Epic</span>
                <span className="ps-launcher-badge">GOG</span>
                <span className="ps-launcher-badge">Heroic</span>
                <span className="ps-launcher-badge">Lutris</span>
                <span className="ps-launcher-badge">{t("launcher.local")}</span>
              </div>
            </div>
            <div style={{ display: "flex", alignItems: "center", gap: 12, flexWrap: "wrap" }}>
              <button
                type="button"
                className="ps-cta-primary"
                onClick={() => onOpenAddGame("autodiscover")}
              >
                <HardDrive size={16} />
                <span>{t("host.autoDetect")}</span>
              </button>
              <button
                type="button"
                className="ps-btn"
                style={{ height: 48, padding: "0 22px" }}
                onClick={() => onOpenAddGame("single")}
              >
                <Plus size={16} />
                <span>{t("host.addGame")}</span>
              </button>
              <button
                type="button"
                className="ps-btn"
                style={{ height: 48, padding: "0 22px" }}
                onClick={() => onOpenAddGame("bulk")}
              >
                <FolderSearch size={16} />
                <span>{t("host.scanFolder")}</span>
              </button>
            </div>
          </div>
        </div>

        <div className="ps-host-block">
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12 }}>
            <div>
              <div style={{ fontSize: 18, fontWeight: 400 }}>{t("host.shareCodeTitle")}</div>
              <div style={{ fontSize: 13, color: "var(--ps-text-secondary)", marginTop: 3 }}>
                {t("host.shareCodeDesc")}
              </div>
            </div>
            {shareInfo && !shareInfo.active && (
              <button
                type="button"
                className="ps-btn ps-btn-primary ps-btn-sm"
                onClick={onStartSharing}
              >
                <Radio size={14} />
                <span>{t("host.startSharing")}</span>
              </button>
            )}
          </div>

          <div className="ps-code-line">
            <span className="ps-code-value">
              {primaryShareCode || t("host.startingEndpoint")}
            </span>
            <button
              type="button"
              className="ps-btn ps-btn-sm"
              disabled={!qrConnectUri}
              aria-expanded={showQr}
              onClick={() => setShowQr((prev) => !prev)}
            >
              <QrCode size={14} />
              <span>{showQr ? t("qr.hideQr") : t("qr.showQr")}</span>
            </button>
            <button
              type="button"
              className="ps-btn ps-btn-primary ps-btn-sm"
              disabled={!primaryShareCode}
              onClick={() => copyText("iroh", primaryShareCode)}
            >
              {copiedKey === "iroh" ? <Check size={14} /> : <Copy size={14} />}
              <span>{copiedKey === "iroh" ? t("common.copied") : t("host.copySwarmLink")}</span>
            </button>
          </div>

          {showQr && qrConnectUri && (
            <QrCodeCard value={qrConnectUri} lang={lang} />
          )}

          {shareInfo?.share_url && (
            <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12 }}>
              <span className="ps-mono" style={{ fontSize: 12.5, color: "var(--ps-text-muted)" }}>
                {t("host.lanLink")}: {shareInfo.share_url}
              </span>
              <button
                type="button"
                className="ps-btn ps-btn-sm"
                onClick={() => copyText("lan", shareInfo.share_url)}
              >
                {copiedKey === "lan" ? <Check size={13} /> : <Copy size={13} />}
                <span>
                  {copiedKey === "lan" ? t("host.copiedLanLink") : t("host.copyLanLink")}
                </span>
              </button>
            </div>
          )}
        </div>

        <div className="ps-host-block">
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
            <div style={{ fontSize: 18, fontWeight: 400 }}>
              {t("host.sharedGames")} ({sharedGames.length})
            </div>
          </div>

          {sharedGames.length === 0 ? (
            <div style={{ fontSize: 14, color: "var(--ps-text-secondary)", padding: "12px 0" }}>
              {t("host.noSharedGames")}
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
                        <div style={{ display: "flex", alignItems: "center", gap: 8, minWidth: 0 }}>
                          <span style={{ fontSize: 15, fontWeight: 500, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                            {game.title}
                          </span>
                          {(() => {
                            const launcher = detectSharedLauncherSource(game.install_path);
                            return launcher ? (
                              <span className="ps-launcher-badge">{launcher}</span>
                            ) : null;
                          })()}
                        </div>
                        <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                          v{game.version}, {formatBytes(game.size_bytes)}
                          {remoteSeeders > 0
                            ? `, ${formatCountLabel(
                                remoteSeeders,
                                lang,
                                "swarm peer",
                                "swarm peers",
                                "пир роя",
                                "пира роя",
                                "пиров роя"
                              )}`
                            : ""}
                          {!localSeeding ? `, ${t("host.swarmHostedOnly")}` : ""}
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
                        <span>{t("host.artwork")}</span>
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
                          title={t("host.stopLocalSeed")}
                        >
                          <PauseCircle size={14} />
                          <span>{t("host.stopLocalSeed")}</span>
                        </button>
                      )}
                      <button
                        type="button"
                        className="ps-btn ps-btn-ghost ps-btn-sm"
                        onClick={() => onUnshareGame(game)}
                        title={t("host.unshare")}
                      >
                        <Trash2 size={14} />
                        <span>{t("host.unshare")}</span>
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
            {t("host.activeUploadPeers")} ({uploadPeers.length})
          </div>
          {uploadPeers.length === 0 ? (
            <div style={{ fontSize: 14, color: "var(--ps-text-secondary)", padding: "8px 0" }}>
              {t("host.noActiveUploads")}
            </div>
          ) : (
            <div className="ps-row-list">
              {uploadPeers.map((peer) => (
                <div key={`${peer.peer_id}-${peer.game_id}`} className="ps-row-item">
                  <div style={{ minWidth: 0 }}>
                    <div style={{ fontSize: 14.5, fontWeight: 500 }}>{peer.display_name}</div>
                    <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                      {peer.game_title}, {formatConnectionLabel(peer.connection_type, lang)}
                    </div>
                  </div>
                  <div style={{ textAlign: "right", flexShrink: 0 }}>
                    <div style={{ fontSize: 14, fontWeight: 500 }}>
                      {formatSpeed(peer.upload_speed_bps)}
                    </div>
                    <div style={{ fontSize: 12, color: "var(--ps-text-muted)", marginTop: 2 }}>
                      {formatBytes(peer.uploaded_bytes)} {t("host.sent")}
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
