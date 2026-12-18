import { useEffect, useMemo, useRef, useState } from "react";
import {
  Award,
  Camera,
  CheckCircle2,
  Clock,
  CloudUpload,
  FolderOpen,
  FolderPlus,
  HardDrive,
  Info,
  Lock,
  Pin,
  Play,
  Puzzle,
  Settings2,
  ShoppingBag,
  Star
} from "lucide-react";
import type { InstalledGameView, PropertiesTab } from "../types/opendepot";
import {
  formatBytes,
  formatDateTime,
  formatPlaytime,
  getCoverGradient
} from "../utils/format";
import { SafeImage } from "./SafeImage";
import { TrustBadge } from "./TrustBadge";

interface LibraryViewProps {
  installedGames: InstalledGameView[];
  selectedGameKey: string | null;
  onSelectGameKey: (key: string | null) => void;
  searchQuery: string;
  onClearSearch: () => void;
  keyboardEnabled: boolean;
  pinnedNotesGameId: string | null;
  onLaunch: (sourceId: string, gameId: string) => Promise<void>;
  onOpenProperties: (game: InstalledGameView, tab: PropertiesTab) => void;
  onTogglePinNotes: (game: InstalledGameView) => void;
  onQuickSyncSaves: (game: InstalledGameView) => Promise<void>;
  onVerifyAll: (game: InstalledGameView) => Promise<void>;
  onOpenFolder: (game: InstalledGameView) => Promise<void>;
  onOpenDetail: (sourceId: string, gameId: string) => void;
  onOpenAddGame: () => void;
  onGoToStore: () => void;
}

export function getInstalledKey(game: InstalledGameView): string {
  return `${game.source_id}::${game.game_id}`;
}

export function LibraryView({
  installedGames,
  selectedGameKey,
  onSelectGameKey,
  searchQuery,
  onClearSearch,
  keyboardEnabled,
  pinnedNotesGameId,
  onLaunch,
  onOpenProperties,
  onTogglePinNotes,
  onQuickSyncSaves,
  onVerifyAll,
  onOpenFolder,
  onOpenDetail,
  onOpenAddGame,
  onGoToStore
}: LibraryViewProps) {
  const [filterMode, setFilterMode] = useState<string>("all");
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const shelfRef = useRef<HTMLDivElement | null>(null);
  const tileRefs = useRef<Map<string, HTMLButtonElement>>(new Map());

  const customCollections = useMemo(() => {
    const set = new Set<string>();
    for (const game of installedGames) {
      for (const col of game.collections ?? []) {
        if (col.trim()) {
          set.add(col.trim());
        }
      }
    }
    return Array.from(set).sort();
  }, [installedGames]);

  const filteredGames = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    return installedGames.filter((game) => {
      if (filterMode === "favorites" && !game.favorite) {
        return false;
      }
      if (
        filterMode !== "all" &&
        filterMode !== "favorites" &&
        !(game.collections ?? []).includes(filterMode)
      ) {
        return false;
      }
      if (q.length > 0) {
        const hay = `${game.title} ${game.version} ${game.platform ?? ""} ${(game.collections ?? []).join(" ")}`.toLowerCase();
        return hay.includes(q);
      }
      return true;
    });
  }, [installedGames, filterMode, searchQuery]);

  const activeGame = useMemo(() => {
    if (filteredGames.length === 0) {
      return null;
    }
    const matched = filteredGames.find(
      (item) => getInstalledKey(item) === selectedGameKey
    );
    return matched ?? filteredGames[0];
  }, [filteredGames, selectedGameKey]);

  useEffect(() => {
    if (activeGame && getInstalledKey(activeGame) !== selectedGameKey) {
      onSelectGameKey(getInstalledKey(activeGame));
    } else if (!activeGame && selectedGameKey !== null) {
      onSelectGameKey(null);
    }
  }, [activeGame, selectedGameKey, onSelectGameKey]);

  useEffect(() => {
    if (!activeGame) {
      return;
    }
    const key = getInstalledKey(activeGame);
    const node = tileRefs.current.get(key);
    node?.scrollIntoView({
      behavior: "smooth",
      inline: "center",
      block: "nearest"
    });
  }, [activeGame]);

  useEffect(() => {
    if (!keyboardEnabled) {
      return;
    }
    const handleKeyDown = (event: KeyboardEvent) => {
      if (
        event.target instanceof HTMLInputElement ||
        event.target instanceof HTMLTextAreaElement ||
        event.target instanceof HTMLSelectElement ||
        (event.target instanceof HTMLElement && event.target.isContentEditable)
      ) {
        return;
      }
      if (filteredGames.length === 0 || !activeGame) {
        return;
      }
      const idx = filteredGames.findIndex(
        (g) => getInstalledKey(g) === getInstalledKey(activeGame)
      );
      if (event.key === "ArrowRight") {
        event.preventDefault();
        const next = filteredGames[(idx + 1) % filteredGames.length];
        onSelectGameKey(getInstalledKey(next));
      } else if (event.key === "ArrowLeft") {
        event.preventDefault();
        const prev =
          filteredGames[(idx - 1 + filteredGames.length) % filteredGames.length];
        onSelectGameKey(getInstalledKey(prev));
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [keyboardEnabled, filteredGames, activeGame, onSelectGameKey]);

  const runAction = async (id: string, fn: () => Promise<void>) => {
    setBusyAction(id);
    try {
      await fn();
    } finally {
      setBusyAction(null);
    }
  };

  if (installedGames.length === 0) {
    return (
      <div
        className="ps-library-root"
        style={{ justifyContent: "center", alignItems: "flex-start" }}
      >
        <div className="ps-hero-stage" style={{ maxWidth: 640 }}>
          <span className="ps-pill cyan">Peerdeck Home</span>
          <h1 className="ps-hero-title">Your Game Shelf Awaits</h1>
          <p
            style={{
              margin: 0,
              fontSize: 16,
              lineHeight: 1.6,
              color: "#cbd5e1"
            }}
          >
            Add existing games from your drives to launch and share them over encrypted P2P, or browse community catalogs in Store.
          </p>
          <div className="ps-hero-actions">
            <button
              type="button"
              className="ps-btn ps-btn-primary ps-btn-lg"
              onClick={onOpenAddGame}
            >
              <FolderPlus size={19} />
              <span>Add / Scan Local Games</span>
            </button>
            <button
              type="button"
              className="ps-btn ps-btn-lg"
              onClick={onGoToStore}
            >
              <ShoppingBag size={18} />
              <span>Browse Store</span>
            </button>
          </div>
        </div>
      </div>
    );
  }

  return (
    <div className="ps-library-root">
      <section className="ps-shelf-section">
        <div className="ps-filter-row">
          <div className="ps-filter-pills">
            <button
              type="button"
              className={`ps-pill clickable ${filterMode === "all" ? "active" : ""}`}
              onClick={() => setFilterMode("all")}
            >
              All ({installedGames.length})
            </button>
            <button
              type="button"
              className={`ps-pill clickable ${filterMode === "favorites" ? "active" : ""}`}
              onClick={() => setFilterMode("favorites")}
            >
              <Star size={12} />
              <span>Favorites</span>
            </button>
            {customCollections.map((collection) => (
              <button
                key={collection}
                type="button"
                className={`ps-pill clickable ${filterMode === collection ? "active" : ""}`}
                onClick={() => setFilterMode(collection)}
              >
                {collection}
              </button>
            ))}
          </div>
          <span style={{ fontSize: 12, color: "#8fa3bf" }}>
            Use Arrow keys or Gamepad D-Pad to glide across tiles
          </span>
        </div>

        <div className="ps-tile-shelf" ref={shelfRef}>
          {filteredGames.map((game) => {
            const key = getInstalledKey(game);
            const selected = activeGame ? getInstalledKey(activeGame) === key : false;
            const gradient = getCoverGradient(game.title);

            return (
              <button
                key={key}
                ref={(el) => {
                  if (el) {
                    tileRefs.current.set(key, el);
                  } else {
                    tileRefs.current.delete(key);
                  }
                }}
                type="button"
                className={`ps-game-tile ${selected ? "selected" : ""}`}
                onClick={() => onSelectGameKey(key)}
                onDoubleClick={() => {
                  if (game.trust_status !== "revoked") {
                    runAction("launch", () =>
                      onLaunch(game.source_id, game.game_id)
                    );
                  }
                }}
                aria-label={game.title}
              >
                <SafeImage
                  src={game.cover_url}
                  alt={game.title}
                  className="ps-tile-img"
                  fallback={
                    <div
                      className="ps-tile-fallback"
                      style={{ background: gradient.background }}
                    >
                      <span className="ps-tile-monogram">{gradient.monogram}</span>
                    </div>
                  }
                />

                <div className="ps-tile-overlay">
                  <div className="ps-tile-top-badges">
                    {game.favorite ? (
                      <span
                        style={{
                          width: 24,
                          height: 24,
                          borderRadius: 999,
                          background: "rgba(5,9,20,0.68)",
                          display: "grid",
                          placeItems: "center",
                          color: "#fbbf24"
                        }}
                      >
                        <Star size={13} fill="#fbbf24" />
                      </span>
                    ) : (
                      <span />
                    )}
                    {game.trust_status === "revoked" && (
                      <span className="ps-pill crimson" style={{ padding: "2px 7px", fontSize: 10 }}>
                        Revoked
                      </span>
                    )}
                  </div>
                  <div className="ps-tile-title">{game.title}</div>
                </div>
              </button>
            );
          })}

          <button
            type="button"
            className="ps-tile-add"
            onClick={onOpenAddGame}
          >
            <FolderPlus size={26} />
            <span>Add / Scan</span>
          </button>
        </div>
      </section>

      {activeGame ? (
        <section className="ps-hero-stage">
          <div className="ps-hero-kicker">
            <TrustBadge status={activeGame.trust_status} />
            <span className="ps-pill">
              <Clock size={12} />
              <span>{formatPlaytime(activeGame.playtime_seconds)}</span>
            </span>
            <button
              type="button"
              className="ps-pill amber clickable"
              onClick={() => onOpenProperties(activeGame, "trophies")}
            >
              <Award size={13} />
              <span>
                {typeof activeGame.trophies_total === "number" &&
                activeGame.trophies_total > 0
                  ? `${activeGame.trophies_unlocked ?? 0} / ${activeGame.trophies_total} Trophies`
                  : "Trophies"}
              </span>
            </button>
            {activeGame.platform && (
              <span className="ps-pill">{activeGame.platform}</span>
            )}
            <span className="ps-pill">
              <HardDrive size={12} />
              <span>{formatBytes(activeGame.size_bytes)}</span>
            </span>
            <span className="ps-pill">v{activeGame.version}</span>
          </div>

          <h1 className="ps-hero-title">{activeGame.title}</h1>

          <div
            style={{
              fontSize: 13.5,
              color: "#cbd5e1",
              display: "flex",
              gap: 16,
              flexWrap: "wrap"
            }}
          >
            <span>Last played: {formatDateTime(activeGame.last_played_at)}</span>
            <span className="ps-mono" style={{ color: "#8fa3bf" }}>
              {activeGame.install_path}
            </span>
          </div>

          {activeGame.trust_status === "revoked" && (
            <div className="ps-revoked-alert">
              <Lock size={18} style={{ flexShrink: 0, marginTop: 2 }} />
              <span>
                {activeGame.revocation_reason ??
                  "Launch blocked because this release has been revoked by curators."}
              </span>
            </div>
          )}

          <div className="ps-hero-actions">
            {activeGame.trust_status === "revoked" ? (
              <button
                type="button"
                className="ps-btn ps-btn-danger ps-btn-lg"
                disabled
              >
                <Lock size={18} />
                <span>Revoked</span>
              </button>
            ) : (
              <button
                type="button"
                className="ps-btn ps-btn-primary ps-btn-lg"
                disabled={busyAction === "launch"}
                onClick={() =>
                  runAction("launch", () =>
                    onLaunch(activeGame.source_id, activeGame.game_id)
                  )
                }
              >
                <Play size={20} fill="#050914" />
                <span>{busyAction === "launch" ? "Launching..." : "Play"}</span>
              </button>
            )}

            <button
              type="button"
              className="ps-btn ps-btn-lg"
              style={{ padding: "0 22px" }}
              onClick={() =>
                onOpenDetail(activeGame.source_id, activeGame.game_id)
              }
            >
              <Info size={17} />
              <span>Trust Passport</span>
            </button>
          </div>

          <div className="ps-quick-actions">
            <button
              type="button"
              className="ps-quick-btn"
              onClick={() => onOpenProperties(activeGame, "general")}
            >
              <Settings2 size={15} />
              <span>Properties</span>
            </button>

            <button
              type="button"
              className={`ps-quick-btn ${pinnedNotesGameId === activeGame.game_id ? "active" : ""}`}
              onClick={() => onTogglePinNotes(activeGame)}
            >
              <Pin size={15} />
              <span>
                {pinnedNotesGameId === activeGame.game_id
                  ? "Unpin Notes"
                  : "Notes (Pin)"}
              </span>
            </button>

            <button
              type="button"
              className="ps-quick-btn"
              disabled={busyAction === "saves"}
              onClick={() =>
                runAction("saves", () => onQuickSyncSaves(activeGame))
              }
            >
              <CloudUpload size={15} />
              <span>{busyAction === "saves" ? "Syncing..." : "Saves Sync"}</span>
            </button>

            <button
              type="button"
              className="ps-quick-btn"
              onClick={() => onOpenProperties(activeGame, "trophies")}
            >
              <Award size={15} />
              <span>Trophies</span>
            </button>

            <button
              type="button"
              className="ps-quick-btn"
              onClick={() => onOpenProperties(activeGame, "screenshots")}
            >
              <Camera size={15} />
              <span>Screenshots</span>
            </button>

            <button
              type="button"
              className="ps-quick-btn"
              onClick={() => onOpenProperties(activeGame, "mods")}
            >
              <Puzzle size={15} />
              <span>Mods</span>
            </button>

            <button
              type="button"
              className="ps-quick-btn"
              disabled={busyAction === "verify"}
              onClick={() =>
                runAction("verify", () => onVerifyAll(activeGame))
              }
            >
              <CheckCircle2 size={15} />
              <span>{busyAction === "verify" ? "Verifying..." : "Verify All"}</span>
            </button>

            <button
              type="button"
              className="ps-quick-btn"
              onClick={() => onOpenFolder(activeGame)}
            >
              <FolderOpen size={15} />
              <span>Open Folder</span>
            </button>
          </div>
        </section>
      ) : (
        <div className="ps-glass-card" style={{ maxWidth: 480 }}>
          <div style={{ fontWeight: 700, fontSize: 16 }}>
            No games match the current filter
          </div>
          <p style={{ color: "#8fa3bf", fontSize: 13.5, margin: "6px 0 14px" }}>
            Clear your search or switch back to All to view your full shelf.
          </p>
          <button
            type="button"
            className="ps-btn ps-btn-cyan ps-btn-sm"
            onClick={() => {
              setFilterMode("all");
              onClearSearch();
            }}
          >
            Show All Games
          </button>
        </div>
      )}
    </div>
  );
}
