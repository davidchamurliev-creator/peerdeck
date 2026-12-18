import { useCallback, useEffect, useRef, useState } from "react";
import {
  ArrowDownToLine,
  Award,
  Camera,
  CheckCircle2,
  ChevronDown,
  CloudUpload,
  Compass,
  FileText,
  HardDrive,
  LayoutGrid,
  MoreHorizontal,
  Pause,
  Play,
  Plus,
  Puzzle,
  Settings2,
  ShieldCheck,
  ShoppingBag,
  Trash2,
  X
} from "lucide-react";
import type { GamepadStatus } from "../hooks/useGamepad";
import type { UpdaterController } from "../hooks/useUpdater";
import type {
  CatalogEntryView,
  DownloadView,
  InstalledGameView,
  LibraryFolderView,
  PropertiesTab,
  SocialStateView,
  SourceView,
  UploadPeerView
} from "../types/opendepot";
import { getCoverGradient } from "../utils/format";
import { connectSmartSource } from "../utils/sources";
import { GameHubSection } from "./GameHubSection";
import { SafeImage } from "./SafeImage";
import {
  WelcomeHubPanel,
  type WelcomeBackdropMode
} from "./WelcomeHubPanel";

export const STORE_TILE_ID = "__store__";
export const WELCOME_TILE_ID = "__welcome__";
export const LIBRARY_TILE_ID = "__library__";

export interface LocalOverlayHandlers {
  dismiss: () => void;
  onPrev?: () => void;
  onNext?: () => void;
}

export interface UnifiedGameItem {
  key: string;
  sourceId: string;
  gameId: string;
  title: string;
  version: string;
  coverUrl: string | null;
  heroUrl: string | null;
  sizeBytes: number;
  installed: boolean;
  revoked: boolean;
  lastPlayedAt: string | null;
  playtimeSeconds: number;
  installedRecord: InstalledGameView | null;
  catalogRecord: CatalogEntryView | null;
}

export type HomeTile =
  | { kind: "store"; id: typeof STORE_TILE_ID }
  | { kind: "welcome"; id: typeof WELCOME_TILE_ID }
  | { kind: "game"; id: string; game: UnifiedGameItem }
  | { kind: "library"; id: typeof LIBRARY_TILE_ID };

export function getGameKey(sourceId: string, gameId: string): string {
  return `${sourceId}::${gameId}`;
}

function parseTimestamp(iso: string | null): number {
  if (!iso) {
    return 0;
  }
  const value = Date.parse(iso);
  return Number.isFinite(value) ? value : 0;
}

export function sortUnifiedGames(games: UnifiedGameItem[]): UnifiedGameItem[] {
  return [...games].sort((a, b) => {
    if (a.installed !== b.installed) {
      return a.installed ? -1 : 1;
    }
    if (a.installed && b.installed) {
      const aTime = parseTimestamp(a.lastPlayedAt);
      const bTime = parseTimestamp(b.lastPlayedAt);
      if (aTime !== bTime) {
        return bTime - aTime;
      }
    }
    return a.title.localeCompare(b.title);
  });
}

export function buildUnifiedGames(
  installedGames: InstalledGameView[],
  catalogEntries: CatalogEntryView[],
  searchQuery: string
): UnifiedGameItem[] {
  const catalogMap = new Map<string, CatalogEntryView>();
  for (const entry of catalogEntries) {
    catalogMap.set(getGameKey(entry.source_id, entry.game_id), entry);
  }

  const seen = new Set<string>();
  const unified: UnifiedGameItem[] = [];

  for (const inst of installedGames) {
    const key = getGameKey(inst.source_id, inst.game_id);
    seen.add(key);
    const catalog = catalogMap.get(key) ?? null;
    unified.push({
      key,
      sourceId: inst.source_id,
      gameId: inst.game_id,
      title: inst.title,
      version: inst.version,
      coverUrl: inst.cover_url ?? catalog?.cover_url ?? null,
      heroUrl: inst.hero_url ?? catalog?.hero_url ?? null,
      sizeBytes: inst.size_bytes || catalog?.total_size_bytes || 0,
      installed: true,
      revoked: inst.trust_status === "revoked" || Boolean(catalog?.revoked),
      lastPlayedAt: inst.last_played_at ?? null,
      playtimeSeconds: inst.playtime_seconds ?? 0,
      installedRecord: inst,
      catalogRecord: catalog
    });
  }

  for (const entry of catalogEntries) {
    const key = getGameKey(entry.source_id, entry.game_id);
    if (seen.has(key)) {
      continue;
    }
    seen.add(key);
    unified.push({
      key,
      sourceId: entry.source_id,
      gameId: entry.game_id,
      title: entry.title,
      version: entry.version,
      coverUrl: entry.cover_url ?? null,
      heroUrl: entry.hero_url ?? null,
      sizeBytes: entry.total_size_bytes,
      installed: false,
      revoked: entry.revoked || entry.trust_status === "revoked",
      lastPlayedAt: null,
      playtimeSeconds: 0,
      installedRecord: null,
      catalogRecord: entry
    });
  }

  const sorted = sortUnifiedGames(unified);
  const q = searchQuery.trim().toLowerCase();
  if (!q) {
    return sorted;
  }
  return sorted.filter((item) => item.title.toLowerCase().includes(q));
}

export function buildHomeTiles(games: UnifiedGameItem[]): HomeTile[] {
  const sorted = sortUnifiedGames(games);
  return [
    { kind: "store", id: STORE_TILE_ID },
    { kind: "welcome", id: WELCOME_TILE_ID },
    ...sorted.map((game): HomeTile => ({ kind: "game", id: game.key, game })),
    { kind: "library", id: LIBRARY_TILE_ID }
  ];
}

interface HomeViewProps {
  tiles: HomeTile[];
  selectedTileId: string;
  onSelectTileId: (id: string) => void;
  hubExpanded: boolean;
  onSetHubExpanded: (expanded: boolean) => void;
  hubRefreshVersion: number;
  hubScrollRef: React.RefObject<HTMLDivElement | null>;
  onRegisterLocalOverlay: (handlers: LocalOverlayHandlers | null) => void;
  sources: SourceView[];
  catalog: CatalogEntryView[];
  catalogCount: number;
  installedGames: InstalledGameView[];
  libraryFolders: LibraryFolderView[];
  downloads: DownloadView[];
  uploadPeers: UploadPeerView[];
  social: SocialStateView | null;
  updater: UpdaterController;
  gamepadStatus: GamepadStatus;
  pinnedNotesGameId: string | null;
  keyboardEnabled: boolean;
  onWelcomeBackdropChange: (mode: WelcomeBackdropMode) => void;
  onOpenStore: () => void;
  onOpenAllGames: () => void;
  onOpenDownloads: () => void;
  onOpenFriends: () => void;
  onLaunchGame: (sourceId: string, gameId: string) => Promise<void>;
  onDownloadGame: (game: UnifiedGameItem) => Promise<void>;
  onPauseDownload: (downloadId: string) => Promise<void>;
  onResumeDownload: (downloadId: string) => Promise<void>;
  onOpenProperties: (game: InstalledGameView, tab: PropertiesTab) => void;
  onOpenStorageSettings: () => void;
  onVerifyGame: (game: InstalledGameView) => Promise<void>;
  onOpenTrustDetail: (sourceId: string, gameId: string) => Promise<void>;
  onUninstallGame: (sourceId: string, gameId: string) => Promise<void>;
  onTogglePinNotes: (game: InstalledGameView, notes?: string) => void;
  onAddIroh: (code: string) => Promise<void>;
  onAddHttps: (url: string) => Promise<void>;
  onAddDht: (publicKey: string, salt?: string) => Promise<void>;
  onNotify: (tone: "info" | "success" | "error", message: string) => void;
}

export function HomeView({
  tiles,
  selectedTileId,
  onSelectTileId,
  hubExpanded,
  onSetHubExpanded,
  hubRefreshVersion,
  hubScrollRef,
  onRegisterLocalOverlay,
  sources,
  catalog,
  catalogCount,
  installedGames,
  libraryFolders,
  downloads,
  uploadPeers,
  social,
  updater,
  gamepadStatus,
  pinnedNotesGameId,
  keyboardEnabled,
  onWelcomeBackdropChange,
  onOpenStore,
  onOpenAllGames,
  onOpenDownloads,
  onOpenFriends,
  onLaunchGame,
  onDownloadGame,
  onPauseDownload,
  onResumeDownload,
  onOpenProperties,
  onOpenStorageSettings,
  onVerifyGame,
  onOpenTrustDetail,
  onUninstallGame,
  onTogglePinNotes,
  onAddIroh,
  onAddHttps,
  onAddDht,
  onNotify
}: HomeViewProps) {
  const [menuOpen, setMenuOpen] = useState(false);
  const [quickConnectOpen, setQuickConnectOpen] = useState(false);
  const [connectInput, setConnectInput] = useState("");
  const [connecting, setConnecting] = useState(false);
  const tileRefs = useRef<Record<string, HTMLButtonElement | null>>({});
  const menuContainerRef = useRef<HTMLDivElement | null>(null);

  const selectedIndex = Math.max(
    0,
    tiles.findIndex((tile) => tile.id === selectedTileId)
  );
  const activeTile = tiles[selectedIndex] ?? tiles[0];
  const activeGame = activeTile?.kind === "game" ? activeTile.game : null;
  const isHubOpen = hubExpanded && activeGame !== null;

  useEffect(() => {
    setMenuOpen(false);
    if (activeTile?.kind !== "store") {
      setQuickConnectOpen(false);
    }
    if (activeTile?.kind !== "game" && hubExpanded) {
      onSetHubExpanded(false);
    }
  }, [selectedTileId, activeTile?.kind, hubExpanded, onSetHubExpanded]);

  useEffect(() => {
    if (isHubOpen) {
      return;
    }
    const node = tileRefs.current[activeTile?.id];
    if (node) {
      node.scrollIntoView({
        behavior: "smooth",
        inline: "nearest",
        block: "nearest"
      });
    }
  }, [activeTile?.id, isHubOpen]);

  useEffect(() => {
    if (!menuOpen) {
      return;
    }
    onRegisterLocalOverlay({
      dismiss: () => setMenuOpen(false)
    });
    const handleOutsideClick = (event: MouseEvent) => {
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
    window.addEventListener("mousedown", handleOutsideClick);
    window.addEventListener("keydown", handleMenuKey, true);
    return () => {
      window.removeEventListener("mousedown", handleOutsideClick);
      window.removeEventListener("keydown", handleMenuKey, true);
      onRegisterLocalOverlay(null);
    };
  }, [menuOpen, onRegisterLocalOverlay]);

  const findActiveDownload = useCallback(
    (sourceId: string, gameId: string): DownloadView | undefined =>
      downloads.find(
        (dl) =>
          dl.source_id === sourceId &&
          dl.game_id === gameId &&
          (dl.state === "downloading" ||
            dl.state === "queued" ||
            dl.state === "verifying" ||
            dl.state === "paused")
      ),
    [downloads]
  );

  const activateTile = useCallback(
    (tile: HomeTile) => {
      if (tile.kind === "store") {
        onOpenStore();
        return;
      }
      if (tile.kind === "welcome") {
        return;
      }
      if (tile.kind === "library") {
        onOpenAllGames();
        return;
      }
      const game = tile.game;
      if (game.revoked) {
        return;
      }
      const activeDl = findActiveDownload(game.sourceId, game.gameId);
      if (activeDl) {
        if (activeDl.state === "paused") {
          onResumeDownload(activeDl.download_id).catch(() => {});
        } else {
          onPauseDownload(activeDl.download_id).catch(() => {});
        }
        return;
      }
      if (game.installed) {
        onLaunchGame(game.sourceId, game.gameId).catch(() => {});
      } else {
        onDownloadGame(game).catch(() => {});
      }
    },
    [
      findActiveDownload,
      onOpenStore,
      onOpenAllGames,
      onResumeDownload,
      onPauseDownload,
      onLaunchGame,
      onDownloadGame
    ]
  );

  useEffect(() => {
    if (!keyboardEnabled) {
      return;
    }
    const handleKeyDown = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT" ||
          target.isContentEditable)
      ) {
        return;
      }

      if (isHubOpen) {
        if (event.key === "ArrowDown") {
          event.preventDefault();
          hubScrollRef.current?.scrollBy({ top: 240, behavior: "smooth" });
        } else if (event.key === "ArrowUp") {
          event.preventDefault();
          const node = hubScrollRef.current;
          if (!node || node.scrollTop <= 8) {
            onSetHubExpanded(false);
          } else {
            node.scrollBy({ top: -240, behavior: "smooth" });
          }
        }
        return;
      }

      if (event.key === "ArrowLeft") {
        event.preventDefault();
        const prevIndex = Math.max(0, selectedIndex - 1);
        const prevTile = tiles[prevIndex];
        if (prevTile) {
          onSelectTileId(prevTile.id);
        }
      } else if (event.key === "ArrowRight") {
        event.preventDefault();
        const nextIndex = Math.min(tiles.length - 1, selectedIndex + 1);
        const nextTile = tiles[nextIndex];
        if (nextTile) {
          onSelectTileId(nextTile.id);
        }
      } else if (event.key === "ArrowDown" && activeGame && !menuOpen) {
        event.preventDefault();
        onSetHubExpanded(true);
      } else if (event.key === "Enter" && !menuOpen && activeTile) {
        if (activeTile.kind === "welcome") {
          return;
        }
        event.preventDefault();
        activateTile(activeTile);
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [
    keyboardEnabled,
    isHubOpen,
    hubScrollRef,
    onSetHubExpanded,
    menuOpen,
    selectedIndex,
    tiles,
    onSelectTileId,
    activeTile,
    activeGame,
    activateTile
  ]);

  const handleHomeWheel = useCallback(
    (event: React.WheelEvent<HTMLElement>) => {
      if (isHubOpen || menuOpen || !activeGame) {
        return;
      }
      if (event.deltaY > 14 && Math.abs(event.deltaY) >= Math.abs(event.deltaX)) {
        onSetHubExpanded(true);
      }
    },
    [isHubOpen, menuOpen, activeGame, onSetHubExpanded]
  );

  const handleQuickConnect = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!connectInput.trim()) {
      return;
    }
    setConnecting(true);
    try {
      await connectSmartSource(connectInput, {
        onAddIroh,
        onAddHttps,
        onAddDht
      });
      setConnectInput("");
      setQuickConnectOpen(false);
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Unable to connect source."
      );
    } finally {
      setConnecting(false);
    }
  };

  const activeGameDownload = activeGame
    ? findActiveDownload(activeGame.sourceId, activeGame.gameId)
    : undefined;

  const isWelcomeActive = activeTile?.kind === "welcome";

  return (
    <section
      className={`ps-home ${isHubOpen ? "hub-expanded" : ""} ${isWelcomeActive ? "welcome-active" : ""}`}
      aria-label="Games Home"
      onWheel={handleHomeWheel}
    >
      <div className={`ps-rail-wrap ${isHubOpen ? "collapsed" : ""}`}>
        <div className="ps-tile-rail" role="listbox" aria-label="Game strip">
          {tiles.map((tile) => {
            const isSelected = tile.id === activeTile?.id;

            if (tile.kind === "store") {
              return (
                <div key={tile.id} className="ps-rail-slot">
                  <button
                    ref={(el) => {
                      tileRefs.current[tile.id] = el;
                    }}
                    type="button"
                    role="option"
                    aria-selected={isSelected}
                    className={`ps-tile ${isSelected ? "selected" : ""}`}
                    onClick={() => {
                      if (isSelected) {
                        onOpenStore();
                      } else {
                        onSelectTileId(tile.id);
                      }
                    }}
                  >
                    <div className="ps-tile-system">
                      <ShoppingBag size={isSelected ? 40 : 32} strokeWidth={1.6} />
                    </div>
                  </button>
                  {isSelected && <span className="ps-tile-caption">Store</span>}
                </div>
              );
            }

            if (tile.kind === "welcome") {
              return (
                <div key={tile.id} className="ps-rail-slot">
                  <button
                    ref={(el) => {
                      tileRefs.current[tile.id] = el;
                    }}
                    type="button"
                    role="option"
                    aria-selected={isSelected}
                    className={`ps-tile ${isSelected ? "selected" : ""}`}
                    onClick={() => onSelectTileId(tile.id)}
                  >
                    <div className="ps-tile-system">
                      <Compass size={isSelected ? 40 : 32} strokeWidth={1.6} />
                    </div>
                  </button>
                  {isSelected && <span className="ps-tile-caption">Welcome</span>}
                </div>
              );
            }

            if (tile.kind === "library") {
              return (
                <div key={tile.id} className="ps-rail-slot">
                  <button
                    ref={(el) => {
                      tileRefs.current[tile.id] = el;
                    }}
                    type="button"
                    role="option"
                    aria-selected={isSelected}
                    className={`ps-tile ${isSelected ? "selected" : ""}`}
                    onClick={() => {
                      if (isSelected) {
                        onOpenAllGames();
                      } else {
                        onSelectTileId(tile.id);
                      }
                    }}
                  >
                    <div className="ps-tile-system">
                      <LayoutGrid size={isSelected ? 38 : 30} strokeWidth={1.6} />
                    </div>
                  </button>
                  {isSelected && <span className="ps-tile-caption">Game Library</span>}
                </div>
              );
            }

            const game = tile.game;
            const gradient = getCoverGradient(game.title);
            const dl = findActiveDownload(game.sourceId, game.gameId);

            return (
              <div key={tile.id} className="ps-rail-slot">
                <button
                  ref={(el) => {
                    tileRefs.current[tile.id] = el;
                  }}
                  type="button"
                  role="option"
                  aria-selected={isSelected}
                  aria-label={game.title}
                  className={`ps-tile ${isSelected ? "selected" : ""}`}
                  onClick={() => {
                    if (isSelected) {
                      activateTile(tile);
                    } else {
                      onSelectTileId(tile.id);
                    }
                  }}
                >
                  <SafeImage
                    src={game.coverUrl}
                    alt={game.title}
                    className="ps-tile-art"
                    fallback={
                      <div
                        className="ps-tile-monogram"
                        style={{ background: gradient.background }}
                      >
                        {gradient.monogram}
                      </div>
                    }
                  />
                  {!game.installed && !dl && (
                    <span className="ps-tile-download-glyph" aria-hidden="true">
                      <ArrowDownToLine size={13} strokeWidth={2} />
                    </span>
                  )}
                  {dl && (
                    <span className="ps-tile-progress-bar" aria-hidden="true">
                      <span
                        className="ps-tile-progress-fill"
                        style={{
                          width: `${Math.min(100, Math.max(4, dl.progress_percent))}%`
                        }}
                      />
                    </span>
                  )}
                </button>
              </div>
            );
          })}
        </div>
      </div>

      {isWelcomeActive && (
        <WelcomeHubPanel
          libraryFolders={libraryFolders}
          social={social}
          installedGames={installedGames}
          downloads={downloads}
          uploadPeers={uploadPeers}
          updater={updater}
          gamepadStatus={gamepadStatus}
          sources={sources}
          catalog={catalog}
          catalogCount={catalogCount}
          onBackdropChange={onWelcomeBackdropChange}
          onRegisterLocalOverlay={onRegisterLocalOverlay}
          onOpenStorageSettings={onOpenStorageSettings}
          onOpenFriends={onOpenFriends}
          onOpenDownloads={onOpenDownloads}
          onOpenStore={onOpenStore}
          onOpenProperties={onOpenProperties}
          onAddIroh={onAddIroh}
          onAddHttps={onAddHttps}
          onAddDht={onAddDht}
          onNotify={onNotify}
        />
      )}

      {isHubOpen && activeGame && (
        <GameHubSection
          game={activeGame}
          activeDownload={activeGameDownload}
          social={social}
          pinnedNotesGameId={pinnedNotesGameId}
          hubRefreshVersion={hubRefreshVersion}
          scrollRef={hubScrollRef}
          onRegisterLocalOverlay={onRegisterLocalOverlay}
          onCollapse={() => onSetHubExpanded(false)}
          onLaunchGame={onLaunchGame}
          onDownloadGame={onDownloadGame}
          onPauseDownload={onPauseDownload}
          onResumeDownload={onResumeDownload}
          onOpenProperties={onOpenProperties}
          onOpenStorageSettings={onOpenStorageSettings}
          onOpenFriends={onOpenFriends}
          onVerifyGame={onVerifyGame}
          onOpenTrustDetail={onOpenTrustDetail}
          onUninstallGame={onUninstallGame}
          onTogglePinNotes={onTogglePinNotes}
          onNotify={onNotify}
        />
      )}

      {!isWelcomeActive && !isHubOpen && (
        <div className="ps-home-lower">
          <div className="ps-hero-anchor">
            {activeTile?.kind === "store" && (
              <>
                <h1 className="ps-hero-title">Store</h1>
                {sources.length === 0 ? (
                  <form className="ps-inline-connect" onSubmit={handleQuickConnect}>
                    <input
                      className="ps-inline-input"
                      value={connectInput}
                      onChange={(event) => setConnectInput(event.target.value)}
                      placeholder="Paste a link or friend code..."
                      aria-label="Source link or share code"
                    />
                    <button
                      type="submit"
                      className="ps-cta-primary"
                      disabled={connecting || !connectInput.trim()}
                    >
                      {connecting ? "Connecting..." : "Connect"}
                    </button>
                  </form>
                ) : (
                  <>
                    <p className="ps-hero-subtitle">
                      {catalogCount} {catalogCount === 1 ? "game" : "games"} ready from{" "}
                      {sources.length} {sources.length === 1 ? "source" : "sources"}
                    </p>
                    {quickConnectOpen ? (
                      <form className="ps-inline-connect" onSubmit={handleQuickConnect}>
                        <input
                          className="ps-inline-input"
                          value={connectInput}
                          onChange={(event) => setConnectInput(event.target.value)}
                          onKeyDown={(event) => {
                            if (event.key === "Escape") {
                              event.preventDefault();
                              setQuickConnectOpen(false);
                            }
                          }}
                          placeholder="Paste a link or friend code..."
                          aria-label="Source link or share code"
                          autoFocus
                        />
                        <button
                          type="submit"
                          className="ps-cta-primary"
                          disabled={connecting || !connectInput.trim()}
                        >
                          {connecting ? "Connecting..." : "Connect"}
                        </button>
                        <button
                          type="button"
                          className="ps-circle-btn"
                          onClick={() => setQuickConnectOpen(false)}
                          aria-label="Cancel"
                        >
                          <X size={18} />
                        </button>
                      </form>
                    ) : (
                      <div className="ps-hero-actions">
                        <button
                          type="button"
                          className="ps-cta-primary"
                          onClick={onOpenStore}
                        >
                          Open Store
                        </button>
                        <button
                          type="button"
                          className="ps-circle-btn"
                          onClick={() => setQuickConnectOpen(true)}
                          aria-label="Connect another source"
                          title="Connect source"
                        >
                          <Plus size={20} strokeWidth={1.8} />
                        </button>
                      </div>
                    )}
                  </>
                )}
              </>
            )}

            {activeTile?.kind === "library" && (
              <>
                <h1 className="ps-hero-title">Game Library</h1>
                <div className="ps-hero-actions">
                  <button
                    type="button"
                    className="ps-cta-primary"
                    onClick={onOpenAllGames}
                  >
                    Open Library
                  </button>
                </div>
              </>
            )}

            {activeGame && (
              <>
                <h1 className="ps-hero-title">{activeGame.title}</h1>
                <div className="ps-hero-actions" ref={menuContainerRef}>
                  {activeGame.revoked ? (
                    <button type="button" className="ps-cta-unavailable" disabled>
                      Unavailable
                    </button>
                  ) : activeGameDownload ? (
                    <button
                      type="button"
                      className="ps-cta-progress"
                      onClick={() => {
                        if (activeGameDownload.state === "paused") {
                          onResumeDownload(activeGameDownload.download_id);
                        } else {
                          onPauseDownload(activeGameDownload.download_id);
                        }
                      }}
                    >
                      <span
                        className="ps-cta-progress-fill"
                        style={{
                          width: `${Math.min(100, Math.max(0, activeGameDownload.progress_percent))}%`
                        }}
                      />
                      <span className="ps-cta-progress-content">
                        {activeGameDownload.state === "paused" ? (
                          <Play size={16} />
                        ) : (
                          <Pause size={16} />
                        )}
                        <span>
                          {activeGameDownload.state === "paused"
                            ? `Paused ${Math.round(activeGameDownload.progress_percent)}%`
                            : `Downloading ${Math.round(activeGameDownload.progress_percent)}%`}
                        </span>
                      </span>
                    </button>
                  ) : activeGame.installed ? (
                    <button
                      type="button"
                      className="ps-cta-primary"
                      onClick={() => onLaunchGame(activeGame.sourceId, activeGame.gameId)}
                    >
                      Play
                    </button>
                  ) : (
                    <button
                      type="button"
                      className="ps-cta-primary"
                      onClick={() => onDownloadGame(activeGame)}
                    >
                      Download
                    </button>
                  )}

                  <button
                    type="button"
                    className="ps-circle-btn"
                    onClick={() => setMenuOpen((prev) => !prev)}
                    aria-label="More options"
                    aria-expanded={menuOpen}
                  >
                    <MoreHorizontal size={20} strokeWidth={1.8} />
                  </button>

                  {menuOpen && (
                    <div className="ps-context-menu" role="menu">
                      {activeGame.installedRecord ? (
                        <>
                          <button
                            type="button"
                            role="menuitem"
                            className="ps-context-item"
                            onClick={() => {
                              setMenuOpen(false);
                              onOpenProperties(activeGame.installedRecord!, "general");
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
                              onOpenProperties(activeGame.installedRecord!, "saves");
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
                              onOpenProperties(activeGame.installedRecord!, "trophies");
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
                              onOpenProperties(activeGame.installedRecord!, "screenshots");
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
                              onOpenProperties(activeGame.installedRecord!, "notes");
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
                              onOpenProperties(activeGame.installedRecord!, "mods");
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
                              onVerifyGame(activeGame.installedRecord!);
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
                              onOpenTrustDetail(activeGame.sourceId, activeGame.gameId);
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
                              onUninstallGame(activeGame.sourceId, activeGame.gameId);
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
                              onOpenTrustDetail(activeGame.sourceId, activeGame.gameId);
                            }}
                          >
                            <ShieldCheck size={16} strokeWidth={1.7} />
                            <span>Trust and Security</span>
                          </button>
                          {!activeGame.revoked && activeGameDownload ? (
                            <button
                              type="button"
                              role="menuitem"
                              className="ps-context-item"
                              onClick={() => {
                                setMenuOpen(false);
                                if (activeGameDownload.state === "paused") {
                                  onResumeDownload(activeGameDownload.download_id);
                                } else {
                                  onPauseDownload(activeGameDownload.download_id);
                                }
                              }}
                            >
                              {activeGameDownload.state === "paused" ? (
                                <Play size={16} strokeWidth={1.7} />
                              ) : (
                                <Pause size={16} strokeWidth={1.7} />
                              )}
                              <span>
                                {activeGameDownload.state === "paused"
                                  ? "Resume Download"
                                  : "Pause Download"}
                              </span>
                            </button>
                          ) : !activeGame.revoked ? (
                            <button
                              type="button"
                              role="menuitem"
                              className="ps-context-item"
                              onClick={() => {
                                setMenuOpen(false);
                                onDownloadGame(activeGame);
                              }}
                            >
                              <ArrowDownToLine size={16} strokeWidth={1.7} />
                              <span>Download</span>
                            </button>
                          ) : null}
                        </>
                      )}
                    </div>
                  )}
                </div>
              </>
            )}
          </div>

          {activeGame && (
            <button
              type="button"
              className="ps-hub-peek"
              onClick={() => onSetHubExpanded(true)}
              aria-label="Open Game Hub"
            >
              <div className="ps-hub-peek-cards" aria-hidden="true">
                <span className="ps-hub-peek-card" />
                <span className="ps-hub-peek-card" />
                <span className="ps-hub-peek-card wide" />
              </div>
              <span className="ps-hub-peek-hint">
                <ChevronDown size={15} strokeWidth={1.8} />
                <span>Game Hub</span>
              </span>
            </button>
          )}
        </div>
      )}
    </section>
  );
}
