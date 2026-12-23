import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ArrowDownToLine, ChevronLeft, Star } from "lucide-react";
import type { DownloadView, InstalledGameView } from "../types/opendepot";
import { formatHubPlaytime, getCoverGradient } from "../utils/format";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import { playBackTick, playConfirmChime, playFocusTick } from "../utils/sound";
import { getGameKey, type NavigationHandlers, type UnifiedGameItem } from "./HomeView";
import { SafeImage } from "./SafeImage";

type BuiltInFilter = "all" | "installed" | "favorites" | "seeding";
type LibraryFilter = BuiltInFilter | `collection:${string}`;
type LibrarySort = "recent" | "playtime" | "az" | "trophies";

interface AllGamesViewProps {
  open: boolean;
  navActive?: boolean;
  games: UnifiedGameItem[];
  downloads: DownloadView[];
  lang?: ResolvedUiLanguage;
  onRegisterModalNav?: (handlers: NavigationHandlers | null) => void;
  onClose: () => void;
  onSelectGame: (game: UnifiedGameItem) => void;
  onToggleFavorite: (game: InstalledGameView) => Promise<void>;
}

function parseTimestamp(iso: string | null): number {
  if (!iso) {
    return 0;
  }
  const value = Date.parse(iso);
  return Number.isFinite(value) ? value : 0;
}

export function AllGamesView({
  open,
  navActive = open,
  games,
  downloads,
  lang = "en",
  onRegisterModalNav,
  onClose,
  onSelectGame,
  onToggleFavorite
}: AllGamesViewProps) {
  const t = createTranslator(lang);
  const [filter, setFilter] = useState<LibraryFilter>("all");
  const [sort, setSort] = useState<LibrarySort>("recent");
  const [query, setQuery] = useState("");
  const [focusedIdx, setFocusedIdx] = useState(0);
  const [togglingKey, setTogglingKey] = useState<string | null>(null);

  const gridRef = useRef<HTMLDivElement | null>(null);
  const cardRefs = useRef<Array<HTMLDivElement | null>>([]);
  const wasOpenRef = useRef(false);

  const seedingKeys = useMemo(() => {
    const set = new Set<string>();
    for (const dl of downloads) {
      if (dl.state === "seeding") {
        set.add(getGameKey(dl.source_id, dl.game_id));
      }
    }
    return set;
  }, [downloads]);

  const collections = useMemo(() => {
    const unique = new Set<string>();
    for (const game of games) {
      for (const raw of game.installedRecord?.collections ?? []) {
        const trimmed = raw.trim();
        if (trimmed) {
          unique.add(trimmed);
        }
      }
    }
    return Array.from(unique).sort((a, b) => a.localeCompare(b));
  }, [games]);

  useEffect(() => {
    if (filter.startsWith("collection:")) {
      const target = filter.slice("collection:".length);
      if (!collections.includes(target)) {
        setFilter("all");
      }
    }
  }, [filter, collections]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    const matched = games.filter((game) => {
      if (filter === "installed" && !game.installed) {
        return false;
      }
      if (filter === "favorites" && !game.installedRecord?.favorite) {
        return false;
      }
      if (filter === "seeding") {
        const isSeeding =
          seedingKeys.has(game.key) || Boolean(game.installedRecord?.is_local_share);
        if (!isSeeding) {
          return false;
        }
      }
      if (filter.startsWith("collection:")) {
        const targetCollection = filter.slice("collection:".length);
        const gameCollections = game.installedRecord?.collections ?? [];
        if (!gameCollections.some((c) => c.trim() === targetCollection)) {
          return false;
        }
      }
      if (q && !game.title.toLowerCase().includes(q)) {
        return false;
      }
      return true;
    });

    return [...matched].sort((a, b) => {
      if (sort === "az") {
        return a.title.localeCompare(b.title);
      }
      if (sort === "playtime") {
        if (b.playtimeSeconds !== a.playtimeSeconds) {
          return b.playtimeSeconds - a.playtimeSeconds;
        }
        if (a.installed !== b.installed) {
          return a.installed ? -1 : 1;
        }
        return a.title.localeCompare(b.title);
      }
      if (sort === "trophies") {
        const aUnlocked = a.installedRecord?.trophies_unlocked ?? 0;
        const bUnlocked = b.installedRecord?.trophies_unlocked ?? 0;
        const aTotal = a.installedRecord?.trophies_total ?? 0;
        const bTotal = b.installedRecord?.trophies_total ?? 0;
        const aRatio = aTotal > 0 ? aUnlocked / aTotal : -1;
        const bRatio = bTotal > 0 ? bUnlocked / bTotal : -1;
        if (bRatio !== aRatio) {
          return bRatio - aRatio;
        }
        if (bUnlocked !== aUnlocked) {
          return bUnlocked - aUnlocked;
        }
        if (bTotal !== aTotal) {
          return bTotal - aTotal;
        }
        return a.title.localeCompare(b.title);
      }
      if (a.installed !== b.installed) {
        return a.installed ? -1 : 1;
      }
      const aTime = parseTimestamp(a.lastPlayedAt);
      const bTime = parseTimestamp(b.lastPlayedAt);
      if (aTime !== bTime) {
        return bTime - aTime;
      }
      return a.title.localeCompare(b.title);
    });
  }, [games, filter, sort, query, seedingKeys]);

  useEffect(() => {
    if (open && !wasOpenRef.current) {
      setFocusedIdx(0);
    }
    wasOpenRef.current = open;
  }, [open]);

  useEffect(() => {
    setFocusedIdx((prev) => {
      if (filtered.length === 0) {
        return 0;
      }
      return Math.min(prev, filtered.length - 1);
    });
  }, [filtered.length]);

  const handleToggleFavoriteCard = useCallback(
    async (record: InstalledGameView) => {
      const key = getGameKey(record.source_id, record.game_id);
      if (togglingKey === key) {
        return;
      }
      playFocusTick();
      setTogglingKey(key);
      try {
        await onToggleFavorite(record);
      } finally {
        setTogglingKey((prev) => (prev === key ? null : prev));
      }
    },
    [togglingKey, onToggleFavorite]
  );

  const getColumnCount = useCallback(() => {
    if (!gridRef.current) {
      return 1;
    }
    const cols = window
      .getComputedStyle(gridRef.current)
      .gridTemplateColumns.trim()
      .split(/\s+/)
      .filter(Boolean).length;
    return Math.max(1, cols);
  }, []);

  const scrollCardIntoView = useCallback((idx: number) => {
    const node = cardRefs.current[idx];
    if (node) {
      node.scrollIntoView({ behavior: "smooth", block: "nearest" });
    }
  }, []);

  const moveFocus = useCallback(
    (nextIdx: number) => {
      if (filtered.length === 0) {
        return;
      }
      const clamped = Math.max(0, Math.min(filtered.length - 1, nextIdx));
      setFocusedIdx((prev) => {
        if (prev !== clamped) {
          playFocusTick();
        }
        return clamped;
      });
      scrollCardIntoView(clamped);
    },
    [filtered.length, scrollCardIntoView]
  );

  const navActionsRef = useRef<NavigationHandlers>({});
  navActionsRef.current = {
    onLeft: () => moveFocus(focusedIdx - 1),
    onRight: () => moveFocus(focusedIdx + 1),
    onUp: () => moveFocus(focusedIdx - getColumnCount()),
    onDown: () => moveFocus(focusedIdx + getColumnCount()),
    onConfirm: () => {
      const target = filtered[focusedIdx];
      if (target) {
        playConfirmChime();
        onSelectGame(target);
      }
    }
  };

  useEffect(() => {
    if (!navActive) {
      return;
    }
    onRegisterModalNav?.({
      onLeft: () => navActionsRef.current.onLeft?.(),
      onRight: () => navActionsRef.current.onRight?.(),
      onUp: () => navActionsRef.current.onUp?.(),
      onDown: () => navActionsRef.current.onDown?.(),
      onConfirm: () => navActionsRef.current.onConfirm?.()
    });
    return () => {
      onRegisterModalNav?.(null);
    };
  }, [navActive, onRegisterModalNav]);

  useEffect(() => {
    if (!navActive) {
      return;
    }
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented) {
        return;
      }
      const target = event.target as HTMLElement | null;
      const inField =
        target !== null &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT" ||
          target.isContentEditable);

      if (inField) {
        if (event.key === "ArrowDown" && filtered.length > 0) {
          event.preventDefault();
          target.blur();
          moveFocus(0);
        } else if (event.key === "Escape") {
          event.preventDefault();
          target.blur();
          playBackTick();
          onClose();
        }
        return;
      }

      if (filtered.length === 0) {
        return;
      }
      if (event.key === "ArrowLeft") {
        event.preventDefault();
        navActionsRef.current.onLeft?.();
      } else if (event.key === "ArrowRight") {
        event.preventDefault();
        navActionsRef.current.onRight?.();
      } else if (event.key === "ArrowUp") {
        event.preventDefault();
        navActionsRef.current.onUp?.();
      } else if (event.key === "ArrowDown") {
        event.preventDefault();
        navActionsRef.current.onDown?.();
      } else if (event.key === "Enter") {
        event.preventDefault();
        navActionsRef.current.onConfirm?.();
      } else if (event.key === "f" || event.key === "F") {
        const focusedGame = filtered[focusedIdx];
        if (focusedGame?.installedRecord) {
          event.preventDefault();
          handleToggleFavoriteCard(focusedGame.installedRecord).catch(() => {});
        }
      }
    };

    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [
    navActive,
    filtered,
    focusedIdx,
    moveFocus,
    onClose,
    handleToggleFavoriteCard
  ]);

  if (!open) {
    return null;
  }

  return (
    <div
      className="ps-fullscreen-overlay"
      role="dialog"
      aria-modal="true"
      aria-label={t("library.title")}
    >
      <div className="ps-overlay-header">
        <div className="ps-store-header-left">
          <button
            type="button"
            className="ps-back-btn"
            onClick={() => {
              playBackTick();
              onClose();
            }}
          >
            <ChevronLeft size={20} strokeWidth={1.8} />
            <span>{t("nav.games")}</span>
          </button>
          <h1 className="ps-section-title">{t("library.title")}</h1>
          <span className="ps-store-meta-count">
            {filtered.length}{" "}
            {filtered.length === 1 ? t("common.game") : t("common.games")}
          </span>
        </div>

        <div className="ps-store-header-right">
          <input
            className="ps-inline-input ps-store-search-input"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder={t("library.searchPlaceholder")}
            aria-label={t("library.searchPlaceholder")}
          />
        </div>
      </div>

      <div className="ps-overlay-body">
        <div className="ps-library-toolbar">
          <div className="ps-sources-strip" role="tablist" aria-label={t("library.title")}>
            {(
              [
                { id: "all", label: t("library.filterAll") },
                { id: "installed", label: t("library.filterInstalled") },
                { id: "favorites", label: t("library.filterFavorites") },
                { id: "seeding", label: t("library.filterSeeding") }
              ] as const
            ).map((item) => (
              <div
                key={item.id}
                className={`ps-source-chip ${filter === item.id ? "active" : ""}`}
              >
                <button
                  type="button"
                  role="tab"
                  aria-selected={filter === item.id}
                  className="ps-source-chip-btn"
                  onClick={() => {
                    if (filter !== item.id) {
                      playFocusTick();
                    }
                    setFilter(item.id);
                  }}
                >
                  <span>{item.label}</span>
                </button>
              </div>
            ))}

            {collections.map((collectionName) => {
              const id: LibraryFilter = `collection:${collectionName}`;
              return (
                <div
                  key={id}
                  className={`ps-source-chip ${filter === id ? "active" : ""}`}
                >
                  <button
                    type="button"
                    role="tab"
                    aria-selected={filter === id}
                    className="ps-source-chip-btn"
                    onClick={() => {
                      if (filter !== id) {
                        playFocusTick();
                      }
                      setFilter(id);
                    }}
                  >
                    <span>{collectionName}</span>
                  </button>
                </div>
              );
            })}
          </div>

          <div className="ps-store-filters">
            <select
              className="ps-store-select"
              value={sort}
              onChange={(event) => {
                playFocusTick();
                setSort(event.target.value as LibrarySort);
              }}
              aria-label={t("library.sortRecent")}
            >
              <option value="recent">{t("library.sortRecent")}</option>
              <option value="playtime">{t("library.sortPlaytime")}</option>
              <option value="az">{t("library.sortAz")}</option>
              <option value="trophies">{t("library.sortTrophies")}</option>
            </select>
          </div>
        </div>

        {filtered.length === 0 ? (
          <div className="ps-store-empty">{t("library.empty")}</div>
        ) : (
          <div ref={gridRef} className="ps-poster-grid">
            {filtered.map((game, idx) => {
              const gradient = getCoverGradient(game.title);
              const isFocused = navActive && idx === focusedIdx;
              const installedRecord = game.installedRecord;
              const isFavorite = Boolean(installedRecord?.favorite);
              const trophiesUnlocked = installedRecord?.trophies_unlocked ?? 0;
              const trophiesTotal = installedRecord?.trophies_total ?? 0;

              let quietSub = "";
              if (sort === "trophies" && trophiesTotal > 0) {
                quietSub = `${trophiesUnlocked} / ${trophiesTotal} ${t("library.trophiesWord")}`;
              } else if (game.playtimeSeconds > 0) {
                quietSub = formatHubPlaytime(game.playtimeSeconds);
              } else if (filter === "seeding") {
                quietSub = t("library.seeding");
              }

              return (
                <div
                  key={game.key}
                  ref={(el) => {
                    cardRefs.current[idx] = el;
                  }}
                  role="button"
                  tabIndex={0}
                  className={`ps-poster-card ${isFocused ? "focused" : ""}`}
                  onMouseEnter={() => setFocusedIdx(idx)}
                  onClick={() => {
                    setFocusedIdx(idx);
                    playConfirmChime();
                    onSelectGame(game);
                  }}
                  onKeyDown={(event) => {
                    if (event.target !== event.currentTarget) {
                      return;
                    }
                    if (event.key === "Enter" || event.key === " ") {
                      event.preventDefault();
                      event.stopPropagation();
                      setFocusedIdx(idx);
                      playConfirmChime();
                      onSelectGame(game);
                    }
                  }}
                >
                  <div className="ps-poster-thumb">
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
                    {installedRecord && (
                      <button
                        type="button"
                        className={`ps-poster-fav-btn ${isFavorite ? "active" : ""}`}
                        onClick={(event) => {
                          event.stopPropagation();
                          handleToggleFavoriteCard(installedRecord).catch(() => {});
                        }}
                        aria-label={
                          isFavorite
                            ? t("library.removeFavorite")
                            : t("library.addFavorite")
                        }
                        aria-pressed={isFavorite}
                        title={
                          isFavorite
                            ? t("library.removeFavorite")
                            : t("library.addFavorite")
                        }
                      >
                        <Star
                          size={13}
                          strokeWidth={1.8}
                          fill={isFavorite ? "currentColor" : "none"}
                        />
                      </button>
                    )}
                    {!game.installed && (
                      <span className="ps-tile-download-glyph" aria-hidden="true">
                        <ArrowDownToLine size={13} strokeWidth={2} />
                      </span>
                    )}
                  </div>
                  <span className="ps-poster-title">{game.title}</span>
                  {quietSub && <span className="ps-poster-sub">{quietSub}</span>}
                </div>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}
