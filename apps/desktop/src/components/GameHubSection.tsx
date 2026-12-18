import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowDownToLine,
  Award,
  Camera,
  CheckCircle2,
  ChevronLeft,
  ChevronRight,
  ChevronUp,
  Clock,
  CloudUpload,
  FileText,
  HardDrive,
  MoreHorizontal,
  Pause,
  Pin,
  Play,
  Plus,
  Puzzle,
  RefreshCw,
  Settings2,
  ShieldAlert,
  ShieldCheck,
  Trash2,
  Users,
  X
} from "lucide-react";
import * as api from "../api/client";
import type {
  DownloadView,
  GameDetailView,
  GameModView,
  GameProperties,
  GameSwarmStatusView,
  GameTrophiesView,
  InstalledGameView,
  PropertiesTab,
  SaveBackupView,
  ScreenshotView,
  SocialStateView,
  TrophyTier
} from "../types/opendepot";
import {
  formatDateOnly,
  formatDateTime,
  formatHubPlaytime,
  formatRelativeDate,
  getCoverGradient
} from "../utils/format";
import type { LocalOverlayHandlers, UnifiedGameItem } from "./HomeView";
import { SafeImage } from "./SafeImage";

interface GameHubSectionProps {
  game: UnifiedGameItem;
  activeDownload: DownloadView | undefined;
  social: SocialStateView | null;
  pinnedNotesGameId: string | null;
  hubRefreshVersion: number;
  scrollRef: React.RefObject<HTMLDivElement | null>;
  onRegisterLocalOverlay: (handlers: LocalOverlayHandlers | null) => void;
  onCollapse: () => void;
  onLaunchGame: (sourceId: string, gameId: string) => Promise<void>;
  onDownloadGame: (game: UnifiedGameItem) => Promise<void>;
  onPauseDownload: (downloadId: string) => Promise<void>;
  onResumeDownload: (downloadId: string) => Promise<void>;
  onOpenProperties: (game: InstalledGameView, tab: PropertiesTab) => void;
  onOpenStorageSettings: () => void;
  onOpenFriends: () => void;
  onVerifyGame: (game: InstalledGameView) => Promise<void>;
  onOpenTrustDetail: (sourceId: string, gameId: string) => Promise<void>;
  onUninstallGame: (sourceId: string, gameId: string) => Promise<void>;
  onTogglePinNotes: (game: InstalledGameView, notes?: string) => void;
  onNotify: (tone: "info" | "success" | "error", message: string) => void;
}

function formatTrustLabel(status: string | undefined, revoked: boolean): string {
  if (revoked || status === "revoked") {
    return "Revoked";
  }
  if (status === "verified") {
    return "Verified";
  }
  if (status === "insufficient_quorum") {
    return "Pending Quorum";
  }
  if (status === "expired") {
    return "Expired";
  }
  if (status === "rollback_detected") {
    return "Rollback Warning";
  }
  return "Verified";
}

function tierClassName(tier: TrophyTier): string {
  switch (tier) {
    case "platinum":
      return "ps-trophy-platinum";
    case "gold":
      return "ps-trophy-gold";
    case "silver":
      return "ps-trophy-silver";
    default:
      return "ps-trophy-bronze";
  }
}

export function GameHubSection({
  game,
  activeDownload,
  social,
  pinnedNotesGameId,
  hubRefreshVersion,
  scrollRef,
  onRegisterLocalOverlay,
  onCollapse,
  onLaunchGame,
  onDownloadGame,
  onPauseDownload,
  onResumeDownload,
  onOpenProperties,
  onOpenStorageSettings,
  onOpenFriends,
  onVerifyGame,
  onOpenTrustDetail,
  onUninstallGame,
  onTogglePinNotes,
  onNotify
}: GameHubSectionProps) {
  const [loading, setLoading] = useState(true);
  const [detail, setDetail] = useState<GameDetailView | null>(null);
  const [properties, setProperties] = useState<GameProperties | null>(null);
  const [trophies, setTrophies] = useState<GameTrophiesView | null>(null);
  const [screenshots, setScreenshots] = useState<ScreenshotView[]>([]);
  const [mods, setMods] = useState<GameModView[]>([]);
  const [backups, setBackups] = useState<SaveBackupView[]>([]);
  const [swarmStatus, setSwarmStatus] = useState<GameSwarmStatusView | null>(null);
  const [syncingSaves, setSyncingSaves] = useState(false);
  const [togglingModId, setTogglingModId] = useState<string | null>(null);
  const [menuOpen, setMenuOpen] = useState(false);
  const [lightboxIndex, setLightboxIndex] = useState<number | null>(null);

  const menuContainerRef = useRef<HTMLDivElement | null>(null);
  const topBoundarySinceRef = useRef<number>(Date.now());
  const prevGameKeyRef = useRef<string | null>(null);
  const activeGameKeyRef = useRef<string>(game.key);
  activeGameKeyRef.current = game.key;

  useEffect(() => {
    let active = true;
    const requestGameKey = game.key;
    const gameChanged = prevGameKeyRef.current !== requestGameKey;
    prevGameKeyRef.current = requestGameKey;

    if (gameChanged) {
      setLoading(true);
      setDetail(null);
      setProperties(null);
      setTrophies(null);
      setScreenshots([]);
      setMods([]);
      setBackups([]);
      setSwarmStatus(null);
      setSyncingSaves(false);
      setTogglingModId(null);
      setMenuOpen(false);
      setLightboxIndex(null);
      if (scrollRef.current) {
        scrollRef.current.scrollTop = 0;
      }
      topBoundarySinceRef.current = Date.now();
    }

    const load = async () => {
      if (game.installed) {
        const [
          detailRes,
          propsRes,
          trophiesRes,
          shotsRes,
          modsRes,
          backupsRes,
          swarmRes
        ] = await Promise.allSettled([
          api.getGameDetail(game.sourceId, game.gameId),
          api.getGameProperties(game.sourceId, game.gameId),
          api.getGameTrophies(game.sourceId, game.gameId),
          api.listScreenshots(game.gameId),
          api.listGameMods(game.sourceId, game.gameId),
          api.listSaveBackups(game.gameId),
          api.getGameSwarmStatus(game.sourceId, game.gameId)
        ]);
        if (!active || activeGameKeyRef.current !== requestGameKey) {
          return;
        }
        setDetail(detailRes.status === "fulfilled" ? detailRes.value : null);
        setProperties(propsRes.status === "fulfilled" ? propsRes.value : null);
        setTrophies(trophiesRes.status === "fulfilled" ? trophiesRes.value : null);
        setScreenshots(shotsRes.status === "fulfilled" ? shotsRes.value : []);
        setMods(modsRes.status === "fulfilled" ? modsRes.value : []);
        setBackups(backupsRes.status === "fulfilled" ? backupsRes.value : []);
        setSwarmStatus(swarmRes.status === "fulfilled" ? swarmRes.value : null);
      } else {
        const [detailRes, swarmRes] = await Promise.allSettled([
          api.getGameDetail(game.sourceId, game.gameId),
          api.getGameSwarmStatus(game.sourceId, game.gameId)
        ]);
        if (!active || activeGameKeyRef.current !== requestGameKey) {
          return;
        }
        setDetail(detailRes.status === "fulfilled" ? detailRes.value : null);
        setSwarmStatus(swarmRes.status === "fulfilled" ? swarmRes.value : null);
        setProperties(null);
        setTrophies(null);
        setScreenshots([]);
        setMods([]);
        setBackups([]);
      }
      setLoading(false);
    };

    load().catch(() => {
      if (active && activeGameKeyRef.current === requestGameKey) {
        setLoading(false);
      }
    });

    return () => {
      active = false;
    };
  }, [
    game.key,
    game.sourceId,
    game.gameId,
    game.installed,
    hubRefreshVersion,
    scrollRef
  ]);

  useEffect(() => {
    if (lightboxIndex !== null) {
      onRegisterLocalOverlay({
        dismiss: () => setLightboxIndex(null),
        onPrev: () =>
          setLightboxIndex((prev) => (prev === null ? null : Math.max(0, prev - 1))),
        onNext: () =>
          setLightboxIndex((prev) =>
            prev === null ? null : Math.min(screenshots.length - 1, prev + 1)
          )
      });
    } else if (menuOpen) {
      onRegisterLocalOverlay({
        dismiss: () => setMenuOpen(false)
      });
    } else {
      onRegisterLocalOverlay(null);
    }
    return () => {
      onRegisterLocalOverlay(null);
    };
  }, [lightboxIndex, menuOpen, screenshots.length, onRegisterLocalOverlay]);

  useEffect(() => {
    if (!menuOpen) {
      return;
    }
    const handleOutside = (event: MouseEvent) => {
      if (
        menuContainerRef.current &&
        !menuContainerRef.current.contains(event.target as Node)
      ) {
        setMenuOpen(false);
      }
    };
    const handleMenuKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        setMenuOpen(false);
      } else if (
        event.key === "ArrowUp" ||
        event.key === "ArrowDown" ||
        event.key === "ArrowLeft" ||
        event.key === "ArrowRight"
      ) {
        event.preventDefault();
        event.stopPropagation();
      }
    };
    window.addEventListener("mousedown", handleOutside);
    window.addEventListener("keydown", handleMenuKey, true);
    return () => {
      window.removeEventListener("mousedown", handleOutside);
      window.removeEventListener("keydown", handleMenuKey, true);
    };
  }, [menuOpen]);

  useEffect(() => {
    if (lightboxIndex === null) {
      return;
    }
    const handleKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        setLightboxIndex(null);
      } else if (event.key === "ArrowLeft") {
        event.preventDefault();
        event.stopPropagation();
        setLightboxIndex((prev) =>
          prev === null ? null : Math.max(0, prev - 1)
        );
      } else if (event.key === "ArrowRight") {
        event.preventDefault();
        event.stopPropagation();
        setLightboxIndex((prev) =>
          prev === null ? null : Math.min(screenshots.length - 1, prev + 1)
        );
      } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
        event.preventDefault();
        event.stopPropagation();
      }
    };
    window.addEventListener("keydown", handleKey, true);
    return () => window.removeEventListener("keydown", handleKey, true);
  }, [lightboxIndex, screenshots.length]);

  const handleScroll = useCallback(() => {
    const node = scrollRef.current;
    if (!node) {
      return;
    }
    if (node.scrollTop <= 2) {
      if (topBoundarySinceRef.current === 0) {
        topBoundarySinceRef.current = Date.now();
      }
    } else {
      topBoundarySinceRef.current = 0;
    }
  }, [scrollRef]);

  const handleWheel = useCallback(
    (event: React.WheelEvent<HTMLDivElement>) => {
      if (lightboxIndex !== null || menuOpen) {
        return;
      }
      const node = scrollRef.current;
      if (!node) {
        return;
      }
      if (
        node.scrollTop <= 2 &&
        event.deltaY < -18 &&
        Math.abs(event.deltaY) >= Math.abs(event.deltaX) &&
        topBoundarySinceRef.current > 0 &&
        Date.now() - topBoundarySinceRef.current > 160
      ) {
        onCollapse();
      }
    },
    [lightboxIndex, menuOpen, scrollRef, onCollapse]
  );

  const handleSyncSaves = async () => {
    if (!game.installed || syncingSaves) {
      return;
    }
    const requestGameKey = game.key;
    const installedRecordSnapshot = game.installedRecord;
    setSyncingSaves(true);
    try {
      const result = await api.syncGameSaves(game.sourceId, game.gameId);
      if (activeGameKeyRef.current !== requestGameKey) {
        return;
      }
      setBackups(result.backups);
      if (result.status === "conflict") {
        onNotify("info", result.message);
        if (installedRecordSnapshot) {
          onOpenProperties(installedRecordSnapshot, "saves");
        }
      } else if (result.status === "error") {
        onNotify("error", result.message);
      } else {
        onNotify("success", result.message);
      }
    } catch (error) {
      if (activeGameKeyRef.current === requestGameKey) {
        onNotify(
          "error",
          error instanceof Error ? error.message : "Unable to sync saves."
        );
      }
    } finally {
      if (activeGameKeyRef.current === requestGameKey) {
        setSyncingSaves(false);
      }
    }
  };

  const handleToggleMod = async (mod: GameModView) => {
    if (togglingModId === mod.mod_id) {
      return;
    }
    const requestGameKey = game.key;
    setTogglingModId(mod.mod_id);
    try {
      const updated = await api.toggleGameMod(
        game.sourceId,
        game.gameId,
        mod.mod_id,
        !mod.enabled
      );
      if (activeGameKeyRef.current !== requestGameKey) {
        return;
      }
      setMods((prev) =>
        prev.map((item) => (item.mod_id === updated.mod_id ? updated : item))
      );
      onNotify(
        "info",
        `${updated.name} ${updated.enabled ? "enabled" : "disabled"}.`
      );
    } catch (error) {
      if (activeGameKeyRef.current === requestGameKey) {
        onNotify(
          "error",
          error instanceof Error ? error.message : "Unable to update mod."
        );
      }
    } finally {
      if (activeGameKeyRef.current === requestGameKey) {
        setTogglingModId(null);
      }
    }
  };

  const matchingFriends = useMemo(() => {
    const titleLower = game.title.trim().toLowerCase();
    const byId = new Map<
      string,
      {
        nodeId: string;
        displayName: string;
        status: string;
        currentGame: string | null;
        isPlayingThis: boolean;
      }
    >();

    for (const friend of social?.friends ?? []) {
      const playingThis =
        friend.current_game !== null &&
        friend.current_game.trim().toLowerCase() === titleLower;
      if (playingThis || friend.status === "online" || friend.status === "playing") {
        byId.set(friend.node_id, {
          nodeId: friend.node_id,
          displayName: friend.display_name,
          status: friend.status,
          currentGame: friend.current_game,
          isPlayingThis: playingThis
        });
      }
    }

    for (const member of social?.circle?.members ?? []) {
      if (member.node_id === social?.node_id) {
        continue;
      }
      const playingThis =
        member.current_game !== null &&
        member.current_game.trim().toLowerCase() === titleLower;
      if (
        !byId.has(member.node_id) &&
        (playingThis || member.status === "online" || member.status === "playing")
      ) {
        byId.set(member.node_id, {
          nodeId: member.node_id,
          displayName: member.display_name,
          status: member.status,
          currentGame: member.current_game,
          isPlayingThis: playingThis
        });
      }
    }

    return Array.from(byId.values()).sort((a, b) => {
      if (a.isPlayingThis !== b.isPlayingThis) {
        return a.isPlayingThis ? -1 : 1;
      }
      return a.displayName.localeCompare(b.displayName);
    });
  }, [social, game.title]);

  const friendsPlayingThis = useMemo(
    () => matchingFriends.filter((f) => f.isPlayingThis),
    [matchingFriends]
  );

  const trophySummary = useMemo(() => {
    const unlocked =
      trophies?.unlocked_count ?? game.installedRecord?.trophies_unlocked ?? 0;
    const total =
      trophies?.total_count ?? game.installedRecord?.trophies_total ?? 0;
    const percent = total > 0 ? Math.round((unlocked / total) * 100) : 0;
    const tiers: Record<TrophyTier, number> = {
      platinum: 0,
      gold: 0,
      silver: 0,
      bronze: 0
    };
    for (const item of trophies?.trophies ?? []) {
      if (item.unlocked) {
        tiers[item.tier] += 1;
      }
    }
    return { unlocked, total, percent, tiers };
  }, [trophies, game.installedRecord]);

  const notePreviewLines = useMemo(() => {
    const raw = properties?.notes?.trim() ?? "";
    if (!raw) {
      return [];
    }
    return raw
      .split(/\r?\n/)
      .map((line) => line.replace(/^#+\s*/, "").trim())
      .filter(Boolean)
      .slice(0, 3);
  }, [properties?.notes]);

  const curatorsList = useMemo(() => {
    const list = detail?.curators ?? game.catalogRecord?.curators ?? [];
    if (list.length > 0) {
      return list.join(", ");
    }
    return game.installedRecord?.is_local_share ? "Local Owner" : "Peerdeck Source";
  }, [detail, game.catalogRecord, game.installedRecord]);

  const trustStatusLabel = formatTrustLabel(
    detail?.trust_status ?? game.installedRecord?.trust_status ?? game.catalogRecord?.trust_status,
    game.revoked
  );

  const gradient = getCoverGradient(game.title);
  const activeShot = lightboxIndex !== null ? screenshots[lightboxIndex] ?? null : null;
  const isPinned = pinnedNotesGameId === game.gameId;

  return (
    <div
      ref={scrollRef}
      className="ps-hub-scroll"
      onScroll={handleScroll}
      onWheel={handleWheel}
      aria-label={`${game.title} Game Hub`}
    >
      <div className="ps-hub-sticky-header">
        <div className="ps-hub-sticky-left">
          <div className="ps-hub-cover-thumb">
            <SafeImage
              src={game.coverUrl}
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
          <h1 className="ps-hub-sticky-title">{game.title}</h1>
        </div>

        <div className="ps-hub-sticky-right" ref={menuContainerRef}>
          {game.revoked ? (
            <button type="button" className="ps-cta-unavailable ps-hub-cta" disabled>
              Unavailable
            </button>
          ) : activeDownload ? (
            <button
              type="button"
              className="ps-cta-progress ps-hub-cta"
              onClick={() => {
                if (activeDownload.state === "paused") {
                  onResumeDownload(activeDownload.download_id);
                } else {
                  onPauseDownload(activeDownload.download_id);
                }
              }}
            >
              <span
                className="ps-cta-progress-fill"
                style={{
                  width: `${Math.min(100, Math.max(0, activeDownload.progress_percent))}%`
                }}
              />
              <span className="ps-cta-progress-content">
                {activeDownload.state === "paused" ? (
                  <Play size={14} />
                ) : (
                  <Pause size={14} />
                )}
                <span>
                  {activeDownload.state === "paused"
                    ? `Paused ${Math.round(activeDownload.progress_percent)}%`
                    : `${Math.round(activeDownload.progress_percent)}%`}
                </span>
              </span>
            </button>
          ) : game.installed ? (
            <button
              type="button"
              className="ps-cta-primary ps-hub-cta"
              onClick={() => onLaunchGame(game.sourceId, game.gameId)}
            >
              Play
            </button>
          ) : (
            <button
              type="button"
              className="ps-cta-primary ps-hub-cta"
              onClick={() => onDownloadGame(game)}
            >
              Download
            </button>
          )}

          <button
            type="button"
            className="ps-circle-btn ps-hub-circle"
            onClick={() => setMenuOpen((prev) => !prev)}
            aria-label="More options"
            aria-expanded={menuOpen}
          >
            <MoreHorizontal size={18} strokeWidth={1.8} />
          </button>

          <button
            type="button"
            className="ps-hub-back-pill"
            onClick={onCollapse}
            aria-label="Back to Home"
            title="Back to Home (Esc or Up)"
          >
            <ChevronUp size={15} strokeWidth={1.8} />
            <span>Back</span>
          </button>

          {menuOpen && (
            <div className="ps-context-menu ps-hub-context-menu" role="menu">
              {game.installedRecord ? (
                <>
                  <button
                    type="button"
                    role="menuitem"
                    className="ps-context-item"
                    onClick={() => {
                      setMenuOpen(false);
                      onOpenProperties(game.installedRecord!, "general");
                    }}
                  >
                    <Settings2 size={16} strokeWidth={1.7} />
                    <span>Properties</span>
                  </button>
                  <button
                    type="button"
                    role="menuitem"
                    className="ps-context-item"
                    onClick={() => {
                      setMenuOpen(false);
                      onOpenProperties(game.installedRecord!, "saves");
                    }}
                  >
                    <CloudUpload size={16} strokeWidth={1.7} />
                    <span>Saves</span>
                  </button>
                  <button
                    type="button"
                    role="menuitem"
                    className="ps-context-item"
                    onClick={() => {
                      setMenuOpen(false);
                      onOpenProperties(game.installedRecord!, "trophies");
                    }}
                  >
                    <Award size={16} strokeWidth={1.7} />
                    <span>Trophies</span>
                  </button>
                  <button
                    type="button"
                    role="menuitem"
                    className="ps-context-item"
                    onClick={() => {
                      setMenuOpen(false);
                      onOpenProperties(game.installedRecord!, "screenshots");
                    }}
                  >
                    <Camera size={16} strokeWidth={1.7} />
                    <span>Screenshots</span>
                  </button>
                  <button
                    type="button"
                    role="menuitem"
                    className="ps-context-item"
                    onClick={() => {
                      setMenuOpen(false);
                      onOpenProperties(game.installedRecord!, "notes");
                    }}
                  >
                    <FileText size={16} strokeWidth={1.7} />
                    <span>Notes</span>
                  </button>
                  <button
                    type="button"
                    role="menuitem"
                    className="ps-context-item"
                    onClick={() => {
                      setMenuOpen(false);
                      onOpenProperties(game.installedRecord!, "mods");
                    }}
                  >
                    <Puzzle size={16} strokeWidth={1.7} />
                    <span>Mods</span>
                  </button>
                  <div className="ps-context-divider" />
                  <button
                    type="button"
                    role="menuitem"
                    className="ps-context-item"
                    onClick={() => {
                      setMenuOpen(false);
                      onOpenStorageSettings();
                    }}
                  >
                    <HardDrive size={16} strokeWidth={1.7} />
                    <span>Storage and Move</span>
                  </button>
                  <button
                    type="button"
                    role="menuitem"
                    className="ps-context-item"
                    onClick={() => {
                      setMenuOpen(false);
                      onVerifyGame(game.installedRecord!);
                    }}
                  >
                    <CheckCircle2 size={16} strokeWidth={1.7} />
                    <span>Verify Files</span>
                  </button>
                  <button
                    type="button"
                    role="menuitem"
                    className="ps-context-item"
                    onClick={() => {
                      setMenuOpen(false);
                      onOpenTrustDetail(game.sourceId, game.gameId);
                    }}
                  >
                    <ShieldCheck size={16} strokeWidth={1.7} />
                    <span>Trust and Security</span>
                  </button>
                  <div className="ps-context-divider" />
                  <button
                    type="button"
                    role="menuitem"
                    className="ps-context-item danger"
                    onClick={() => {
                      setMenuOpen(false);
                      onUninstallGame(game.sourceId, game.gameId);
                    }}
                  >
                    <Trash2 size={16} strokeWidth={1.7} />
                    <span>Uninstall</span>
                  </button>
                </>
              ) : (
                <>
                  <button
                    type="button"
                    role="menuitem"
                    className="ps-context-item"
                    onClick={() => {
                      setMenuOpen(false);
                      onOpenTrustDetail(game.sourceId, game.gameId);
                    }}
                  >
                    <ShieldCheck size={16} strokeWidth={1.7} />
                    <span>Trust and Security</span>
                  </button>
                  {!game.revoked && !activeDownload && (
                    <button
                      type="button"
                      role="menuitem"
                      className="ps-context-item"
                      onClick={() => {
                        setMenuOpen(false);
                        onDownloadGame(game);
                      }}
                    >
                      <ArrowDownToLine size={16} strokeWidth={1.7} />
                      <span>Download</span>
                    </button>
                  )}
                </>
              )}
            </div>
          )}
        </div>
      </div>

      <div className="ps-hub-content">
        <section className="ps-hub-section">
          <h2 className="ps-hub-section-title">Overview and Playtime</h2>
          <div className="ps-hub-row">
            <div className="ps-hub-card ps-hub-info-card">
              <div className="ps-hub-card-kicker">
                <Clock size={14} strokeWidth={1.7} />
                <span>Playtime</span>
              </div>
              <div className="ps-hub-card-value">
                {formatHubPlaytime(game.playtimeSeconds)}
              </div>
              <div className="ps-hub-card-sub">
                {game.installed ? "Total session time" : "Install to track playtime"}
              </div>
            </div>

            <div className="ps-hub-card ps-hub-info-card">
              <div className="ps-hub-card-kicker">
                <span>Last Played</span>
              </div>
              <div className="ps-hub-card-value">
                {formatRelativeDate(game.lastPlayedAt)}
              </div>
              <div className="ps-hub-card-sub">
                {game.lastPlayedAt ? formatDateOnly(game.lastPlayedAt) : "No sessions yet"}
              </div>
            </div>

            <div className="ps-hub-card ps-hub-info-card ps-hub-info-wide">
              <div className="ps-hub-card-kicker">
                <span>Version and Status</span>
              </div>
              <div className="ps-hub-card-value-sm">
                {game.installed
                  ? `Installed v${game.version}`
                  : `Available in Store, v${game.version}`}
              </div>
              <div className="ps-hub-card-sub ps-hub-clamp-2">
                {detail?.summary ||
                  game.catalogRecord?.summary ||
                  properties?.summary ||
                  "Ready in Peerdeck library"}
              </div>
            </div>

            <div
              className="ps-hub-card ps-hub-info-card ps-hub-info-wide"
              role={game.installedRecord ? "button" : undefined}
              tabIndex={game.installedRecord ? 0 : undefined}
              onClick={
                game.installedRecord
                  ? () => onOpenProperties(game.installedRecord!, "saves")
                  : undefined
              }
              onKeyDown={
                game.installedRecord
                  ? (e) => {
                      if (e.target !== e.currentTarget) {
                        return;
                      }
                      if (e.key === "Enter" || e.key === " ") {
                        e.preventDefault();
                        onOpenProperties(game.installedRecord!, "saves");
                      }
                    }
                  : undefined
              }
            >
              <div className="ps-hub-card-kicker">
                <CloudUpload size={14} strokeWidth={1.7} />
                <span>Cloud P2P Saves</span>
              </div>
              <div className="ps-hub-card-value-sm">
                {!game.installed
                  ? "Available after install"
                  : backups.length > 0
                    ? `${backups.length} ${backups.length === 1 ? "backup" : "backups"}`
                    : loading
                      ? "Loading saves..."
                      : "No backups yet"}
              </div>
              <div className="ps-hub-card-footer-row">
                <span className="ps-hub-card-sub">
                  {backups[0]
                    ? `Latest ${formatRelativeDate(backups[0].created_at)}`
                    : "Encrypted peer snapshots"}
                </span>
                {game.installed && (
                  <button
                    type="button"
                    className="ps-btn ps-btn-sm"
                    disabled={syncingSaves}
                    onClick={(event) => {
                      event.stopPropagation();
                      handleSyncSaves();
                    }}
                  >
                    <RefreshCw size={13} strokeWidth={1.8} />
                    <span>{syncingSaves ? "Syncing..." : "Sync Saves"}</span>
                  </button>
                )}
              </div>
            </div>
          </div>
        </section>

        <section className="ps-hub-section">
          <h2 className="ps-hub-section-title">Trophies</h2>
          <div className="ps-hub-row">
            {game.installedRecord ? (
              <button
                type="button"
                className="ps-hub-card ps-hub-trophy-summary"
                onClick={() => onOpenProperties(game.installedRecord!, "trophies")}
              >
                <div className="ps-hub-card-kicker">
                  <Award size={14} strokeWidth={1.7} />
                  <span>Progress</span>
                </div>
                <div className="ps-hub-card-value">
                  {trophySummary.unlocked} / {trophySummary.total}
                </div>
                <div className="ps-progress-track">
                  <div
                    className="ps-progress-fill"
                    style={{ width: `${trophySummary.percent}%` }}
                  />
                </div>
                <div className="ps-welcome-tiers">
                  <span className="ps-trophy-platinum">P {trophySummary.tiers.platinum}</span>
                  <span className="ps-trophy-gold">G {trophySummary.tiers.gold}</span>
                  <span className="ps-trophy-silver">S {trophySummary.tiers.silver}</span>
                  <span className="ps-trophy-bronze">B {trophySummary.tiers.bronze}</span>
                  <span className="ps-hub-card-sub" style={{ marginLeft: "auto" }}>
                    {trophySummary.percent}%
                  </span>
                </div>
              </button>
            ) : (
              <div className="ps-hub-card ps-hub-trophy-summary static">
                <div className="ps-hub-card-kicker">
                  <Award size={14} strokeWidth={1.7} />
                  <span>Progress</span>
                </div>
                <div className="ps-hub-card-value">
                  {trophySummary.unlocked} / {trophySummary.total}
                </div>
                <div className="ps-progress-track">
                  <div
                    className="ps-progress-fill"
                    style={{ width: `${trophySummary.percent}%` }}
                  />
                </div>
                <div className="ps-welcome-tiers">
                  <span className="ps-trophy-platinum">P {trophySummary.tiers.platinum}</span>
                  <span className="ps-trophy-gold">G {trophySummary.tiers.gold}</span>
                  <span className="ps-trophy-silver">S {trophySummary.tiers.silver}</span>
                  <span className="ps-trophy-bronze">B {trophySummary.tiers.bronze}</span>
                  <span className="ps-hub-card-sub" style={{ marginLeft: "auto" }}>
                    {trophySummary.percent}%
                  </span>
                </div>
              </div>
            )}

            {(trophies?.trophies ?? []).map((trophy) => (
              <button
                key={trophy.trophy_id}
                type="button"
                className={`ps-hub-card ps-hub-trophy-card ${trophy.unlocked ? "" : "locked"}`}
                onClick={() => {
                  if (game.installedRecord) {
                    onOpenProperties(game.installedRecord, "trophies");
                  }
                }}
              >
                <div className="ps-hub-trophy-top">
                  <span className={`ps-trophy-medal ${tierClassName(trophy.tier)}`}>
                    <Award size={18} strokeWidth={1.7} />
                  </span>
                  <div className="ps-hub-trophy-meta">
                    <span className="ps-hub-trophy-title">{trophy.title}</span>
                    <span className="ps-hub-card-sub">
                      {trophy.unlocked
                        ? `Unlocked ${formatDateOnly(trophy.unlocked_at)}`
                        : `Progress ${trophy.progress_current} / ${trophy.progress_target}`}
                    </span>
                  </div>
                </div>
                <p className="ps-hub-trophy-desc">{trophy.description}</p>
              </button>
            ))}

            {(!trophies || trophies.trophies.length === 0) && (
              <div className="ps-hub-card ps-hub-info-card">
                <div className="ps-hub-card-value-sm">
                  {game.installed ? "No trophies recorded yet" : "Install to earn trophies"}
                </div>
                <div className="ps-hub-card-sub">
                  Play through Peerdeck to track milestones and unlocks.
                </div>
              </div>
            )}
          </div>
        </section>

        <section className="ps-hub-section">
          <h2 className="ps-hub-section-title">Screenshots</h2>
          <div className="ps-hub-row">
            {screenshots.map((shot, idx) => (
              <button
                key={shot.screenshot_id}
                type="button"
                className="ps-hub-card ps-hub-media-card"
                onClick={() => setLightboxIndex(idx)}
              >
                <div className="ps-hub-media-thumb">
                  <SafeImage
                    src={shot.preview_url}
                    alt={shot.caption || game.title}
                    className="ps-tile-art"
                  />
                </div>
                <div className="ps-hub-media-caption">
                  <span className="ps-hub-media-title">
                    {shot.caption || `${game.title} Capture`}
                  </span>
                  <span className="ps-hub-media-sub">
                    {formatDateTime(shot.captured_at)}
                  </span>
                </div>
              </button>
            ))}

            {game.installedRecord ? (
              <button
                type="button"
                className="ps-hub-card ps-hub-action-card"
                onClick={() => onOpenProperties(game.installedRecord!, "screenshots")}
              >
                <Plus size={24} strokeWidth={1.6} />
                <span className="ps-hub-action-title">
                  {screenshots.length > 0 ? "Import or Manage" : "Import Screenshot"}
                </span>
                <span className="ps-hub-card-sub">Open gallery tools</span>
              </button>
            ) : (
              <div className="ps-hub-card ps-hub-info-card">
                <div className="ps-hub-card-value-sm">No screenshots yet</div>
                <div className="ps-hub-card-sub">
                  Captures for this title appear here after installation.
                </div>
              </div>
            )}
          </div>
        </section>

        <section className="ps-hub-section">
          <h2 className="ps-hub-section-title">Mods and Add-ons</h2>
          <div className="ps-hub-row">
            {mods.map((mod) => {
              const modGrad = getCoverGradient(mod.name);
              return (
                <div key={mod.mod_id} className="ps-hub-card ps-hub-addon-card">
                  <div
                    className="ps-hub-addon-art"
                    style={{ background: modGrad.background }}
                  >
                    <Puzzle size={26} strokeWidth={1.5} />
                    <span className="ps-hub-addon-ver">v{mod.version}</span>
                  </div>
                  <div className="ps-hub-addon-caption">
                    <div className="ps-hub-addon-text">
                      <span className="ps-hub-media-title">{mod.name}</span>
                      <span className="ps-hub-media-sub">By {mod.author}</span>
                    </div>
                    <button
                      type="button"
                      role="switch"
                      aria-checked={mod.enabled}
                      aria-label={`Toggle ${mod.name}`}
                      className={`ps-switch ${mod.enabled ? "on" : ""}`}
                      disabled={togglingModId === mod.mod_id}
                      onClick={() => handleToggleMod(mod)}
                    />
                  </div>
                </div>
              );
            })}

            {game.installedRecord ? (
              <button
                type="button"
                className="ps-hub-card ps-hub-addon-manage"
                onClick={() => onOpenProperties(game.installedRecord!, "mods")}
              >
                <Puzzle size={24} strokeWidth={1.6} />
                <span className="ps-hub-action-title">Manage Mods</span>
                <span className="ps-hub-card-sub">
                  {mods.length > 0 ? `${mods.length} installed` : "Add or configure"}
                </span>
              </button>
            ) : (
              <div className="ps-hub-card ps-hub-info-card">
                <div className="ps-hub-card-value-sm">Mods available after install</div>
                <div className="ps-hub-card-sub">
                  Enable community packs and load orders once installed.
                </div>
              </div>
            )}
          </div>
        </section>

        <section className="ps-hub-section">
          <h2 className="ps-hub-section-title">Friends</h2>
          <div className="ps-hub-row">
            {friendsPlayingThis.length > 0 ? (
              matchingFriends.map((friend) => (
                <button
                  key={friend.nodeId}
                  type="button"
                  className="ps-hub-card ps-hub-friend-card"
                  onClick={onOpenFriends}
                >
                  <span className="ps-avatar">
                    {friend.displayName.slice(0, 1).toUpperCase()}
                  </span>
                  <div className="ps-hub-friend-body">
                    <span className="ps-hub-media-title">{friend.displayName}</span>
                    <span className="ps-hub-media-sub">
                      {friend.isPlayingThis
                        ? "Playing now"
                        : friend.currentGame
                          ? `Playing ${friend.currentGame}`
                          : "Online"}
                    </span>
                  </div>
                </button>
              ))
            ) : (
              <>
                <div className="ps-hub-card ps-hub-info-card ps-hub-info-wide">
                  <div className="ps-hub-card-kicker">
                    <Users size={14} strokeWidth={1.7} />
                    <span>Activity</span>
                  </div>
                  <div className="ps-hub-card-value-sm">No friends playing right now</div>
                  <div className="ps-hub-card-footer-row">
                    <span className="ps-hub-card-sub">
                      {matchingFriends.length > 0
                        ? `${matchingFriends.length} online in Peerdeck`
                        : "Connect with friends or join a Circle"}
                    </span>
                    <button
                      type="button"
                      className="ps-btn ps-btn-sm"
                      onClick={onOpenFriends}
                    >
                      Open Friends
                    </button>
                  </div>
                </div>
                {matchingFriends.slice(0, 4).map((friend) => (
                  <button
                    key={friend.nodeId}
                    type="button"
                    className="ps-hub-card ps-hub-friend-card"
                    onClick={onOpenFriends}
                  >
                    <span className="ps-avatar">
                      {friend.displayName.slice(0, 1).toUpperCase()}
                    </span>
                    <div className="ps-hub-friend-body">
                      <span className="ps-hub-media-title">{friend.displayName}</span>
                      <span className="ps-hub-media-sub">
                        {friend.currentGame ? `Playing ${friend.currentGame}` : "Online"}
                      </span>
                    </div>
                  </button>
                ))}
              </>
            )}
          </div>
        </section>

        <section className="ps-hub-section">
          <h2 className="ps-hub-section-title">Notes and Verification</h2>
          <div className="ps-hub-row">
            <div className="ps-hub-card ps-hub-note-card">
              <div className="ps-hub-card-kicker">
                <FileText size={14} strokeWidth={1.7} />
                <span>Pinned Game Note</span>
              </div>
              {notePreviewLines.length > 0 ? (
                <div className="ps-hub-note-lines">
                  {notePreviewLines.map((line, i) => (
                    <p key={i} className="ps-hub-note-line">
                      {line}
                    </p>
                  ))}
                </div>
              ) : (
                <div className="ps-hub-card-sub">
                  {game.installed
                    ? "Keep checklists, keybinds, or build notes pinned while playing."
                    : "Install this game to keep personal notes."}
                </div>
              )}
              {game.installedRecord && (
                <div className="ps-hub-card-actions">
                  <button
                    type="button"
                    className="ps-btn ps-btn-sm"
                    onClick={() =>
                      onTogglePinNotes(game.installedRecord!, properties?.notes)
                    }
                  >
                    <Pin size={13} strokeWidth={1.7} />
                    <span>{isPinned ? "Unpin Note" : "Pin Overlay"}</span>
                  </button>
                  <button
                    type="button"
                    className="ps-btn ps-btn-ghost ps-btn-sm"
                    onClick={() => onOpenProperties(game.installedRecord!, "notes")}
                  >
                    Edit Notes
                  </button>
                </div>
              )}
            </div>

            <div className="ps-hub-card ps-hub-note-card">
              <div className="ps-hub-card-kicker">
                {game.revoked ? (
                  <ShieldAlert size={14} strokeWidth={1.7} />
                ) : (
                  <ShieldCheck size={14} strokeWidth={1.7} />
                )}
                <span>Trust and Files</span>
              </div>
              <div className="ps-hub-card-value-sm">{trustStatusLabel}</div>
              <div className="ps-hub-card-sub">
                Curators: {curatorsList}
                {swarmStatus && swarmStatus.swarm_peers_count > 0
                  ? `, Swarm: ${swarmStatus.swarm_peers_count} ${swarmStatus.swarm_peers_count === 1 ? "peer" : "peers"}`
                  : ""}
                {swarmStatus?.self_seeding ? ", Reseeding active" : ""}
              </div>
              <div className="ps-hub-card-actions">
                {game.installedRecord && (
                  <button
                    type="button"
                    className="ps-btn ps-btn-sm"
                    onClick={() => onVerifyGame(game.installedRecord!)}
                  >
                    <CheckCircle2 size={13} strokeWidth={1.7} />
                    <span>Verify Files</span>
                  </button>
                )}
                <button
                  type="button"
                  className="ps-btn ps-btn-ghost ps-btn-sm"
                  onClick={() => onOpenTrustDetail(game.sourceId, game.gameId)}
                >
                  Trust Info
                </button>
              </div>
            </div>
          </div>
        </section>
      </div>

      {activeShot && (
        <div
          className="ps-lightbox"
          role="dialog"
          aria-modal="true"
          aria-label="Screenshot viewer"
          onClick={() => setLightboxIndex(null)}
        >
          <img
            src={activeShot.preview_url}
            alt={activeShot.caption || game.title}
            onClick={(e) => e.stopPropagation()}
          />
          <div className="ps-lightbox-bar" onClick={(e) => e.stopPropagation()}>
            <div className="ps-lightbox-meta">
              <strong>{activeShot.caption || `${game.title} Capture`}</strong>
              <span>
                {formatDateTime(activeShot.captured_at)}, {activeShot.width}x
                {activeShot.height}
              </span>
            </div>
            <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
              {screenshots.length > 1 && (
                <>
                  <button
                    type="button"
                    className="ps-icon-btn"
                    disabled={lightboxIndex === 0}
                    onClick={() =>
                      setLightboxIndex((prev) => (prev === null ? null : Math.max(0, prev - 1)))
                    }
                    aria-label="Previous screenshot"
                  >
                    <ChevronLeft size={16} />
                  </button>
                  <button
                    type="button"
                    className="ps-icon-btn"
                    disabled={lightboxIndex === screenshots.length - 1}
                    onClick={() =>
                      setLightboxIndex((prev) =>
                        prev === null
                          ? null
                          : Math.min(screenshots.length - 1, prev + 1)
                      )
                    }
                    aria-label="Next screenshot"
                  >
                    <ChevronRight size={16} />
                  </button>
                </>
              )}
              <button
                type="button"
                className="ps-icon-btn"
                onClick={() => setLightboxIndex(null)}
                aria-label="Close preview"
              >
                <X size={16} />
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
