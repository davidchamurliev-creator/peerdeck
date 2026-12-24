import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowDownToLine,
  Check,
  ChevronLeft,
  Download,
  Keyboard,
  Plus,
  Star,
  Upload,
  X
} from "lucide-react";
import * as api from "../api/client";
import type { DownloadView, InstalledGameView } from "../types/opendepot";
import { formatHubPlaytime, getCoverGradient } from "../utils/format";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import { playBackTick, playConfirmChime, playFocusTick } from "../utils/sound";
import type { VirtualKeyboardConfig } from "./GamepadKeyboardModal";
import {
  getGameKey,
  type LocalOverlayHandlers,
  type NavigationHandlers,
  type UnifiedGameItem
} from "./HomeView";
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
  onRegisterLocalOverlay?: (handlers: LocalOverlayHandlers | null) => void;
  onClose: () => void;
  onSelectGame: (game: UnifiedGameItem) => void;
  onToggleFavorite: (game: InstalledGameView) => Promise<void>;
  onUpdateGameCollections?: (
    game: InstalledGameView,
    nextCollections: string[]
  ) => Promise<void>;
  onCollectionImported?: () => Promise<void>;
  onOpenVirtualKeyboard?: (config: VirtualKeyboardConfig) => void;
  onNotify?: (tone: "info" | "success" | "error", message: string) => void;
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
  onRegisterLocalOverlay,
  onClose,
  onSelectGame,
  onToggleFavorite,
  onUpdateGameCollections,
  onCollectionImported,
  onOpenVirtualKeyboard,
  onNotify
}: AllGamesViewProps) {
  const t = createTranslator(lang);
  const [filter, setFilter] = useState<LibraryFilter>("all");
  const [sort, setSort] = useState<LibrarySort>("recent");
  const [query, setQuery] = useState("");
  const [focusedIdx, setFocusedIdx] = useState(0);
  const [togglingKey, setTogglingKey] = useState<string | null>(null);
  const [creatorOpen, setCreatorOpen] = useState(false);
  const [newCollectionName, setNewCollectionName] = useState("");
  const [selectedAssignKeys, setSelectedAssignKeys] = useState<Record<string, boolean>>({});
  const [creatingCollection, setCreatingCollection] = useState(false);
  const [draftCollections, setDraftCollections] = useState<string[]>([]);
  const [exportingCollection, setExportingCollection] = useState(false);
  const [importingCollection, setImportingCollection] = useState(false);
  const [importPathOpen, setImportPathOpen] = useState(false);
  const [importPathInput, setImportPathInput] = useState("");

  const gridRef = useRef<HTMLDivElement | null>(null);
  const cardRefs = useRef<Array<HTMLDivElement | null>>([]);
  const collectionFileInputRef = useRef<HTMLInputElement | null>(null);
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

  const installedGamesList = useMemo(
    () =>
      games
        .map((g) => g.installedRecord)
        .filter((rec): rec is InstalledGameView => rec !== null),
    [games]
  );

  const collectionCounts = useMemo(() => {
    const counts = new Map<string, number>();
    for (const draft of draftCollections) {
      const trimmed = draft.trim();
      if (trimmed && !counts.has(trimmed)) {
        counts.set(trimmed, 0);
      }
    }
    for (const game of games) {
      const seenForGame = new Set<string>();
      for (const raw of game.installedRecord?.collections ?? []) {
        const trimmed = raw.trim();
        if (trimmed && !seenForGame.has(trimmed)) {
          seenForGame.add(trimmed);
          counts.set(trimmed, (counts.get(trimmed) ?? 0) + 1);
        }
      }
    }
    return counts;
  }, [games, draftCollections]);

  const collections = useMemo(
    () => Array.from(collectionCounts.keys()).sort((a, b) => a.localeCompare(b)),
    [collectionCounts]
  );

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
      setCreatorOpen(false);
      setImportPathOpen(false);
      setImportPathInput("");
      setNewCollectionName("");
      setSelectedAssignKeys({});
    }
    wasOpenRef.current = open;
  }, [open]);

  const activeCollectionName = filter.startsWith("collection:")
    ? filter.slice("collection:".length)
    : null;

  const handleExportCollection = useCallback(async () => {
    const targetName = activeCollectionName ?? collections[0] ?? null;
    if (!targetName) {
      onNotify?.("info", t("collections.selectCollectionToExport"));
      return;
    }
    if (exportingCollection) {
      return;
    }
    setExportingCollection(true);
    try {
      const result = await api.exportCollectionJson(targetName);
      playConfirmChime();
      onNotify?.(
        "success",
        `${t("collections.exportedToast")}: ${result.collection_name} (${result.game_count} ${
          result.game_count === 1 ? t("common.game") : t("common.games")
        }), ${result.path}`
      );
    } catch (error) {
      onNotify?.(
        "error",
        error instanceof Error ? error.message : "Failed to export collection."
      );
    } finally {
      setExportingCollection(false);
    }
  }, [activeCollectionName, collections, exportingCollection, onNotify, lang]);

  const finishCollectionImport = useCallback(
    async (pathOrJson: string) => {
      const result = await api.importCollectionJson(pathOrJson);
      await onCollectionImported?.();
      playConfirmChime();
      if (result.collection_name) {
        setDraftCollections((prev) =>
          prev.some(
            (c) => c.toLowerCase() === result.collection_name.toLowerCase()
          )
            ? prev
            : [...prev, result.collection_name]
        );
        setFilter(`collection:${result.collection_name}`);
      }
      onNotify?.(
        "success",
        `${t("collections.importedToast")}: ${result.collection_name} (${result.matched_installed} ${t(
          "collections.matchedWord"
        )}, ${result.added_to_wishlist} ${t("collections.wishlistedWord")})`
      );
    },
    [onCollectionImported, onNotify, lang]
  );

  const handleImportCollectionClick = useCallback(async () => {
    if (importingCollection) {
      return;
    }
    if (!api.isTauriRuntime()) {
      collectionFileInputRef.current?.click();
      return;
    }
    setImportingCollection(true);
    try {
      await finishCollectionImport("");
    } catch {
      setCreatorOpen(false);
      setImportPathOpen(true);
    } finally {
      setImportingCollection(false);
    }
  }, [importingCollection, finishCollectionImport]);

  const handleImportCollectionFile = async (
    event: React.ChangeEvent<HTMLInputElement>
  ) => {
    const file = event.target.files?.[0];
    event.target.value = "";
    if (!file || importingCollection) {
      return;
    }
    setImportingCollection(true);
    try {
      const content = await file.text();
      await finishCollectionImport(content);
    } catch (error) {
      onNotify?.(
        "error",
        error instanceof Error ? error.message : "Failed to import collection."
      );
    } finally {
      setImportingCollection(false);
    }
  };

  const handleImportCollectionPathSubmit = async (event: React.FormEvent) => {
    event.preventDefault();
    const trimmed = importPathInput.trim();
    if (!trimmed || importingCollection) {
      return;
    }
    setImportingCollection(true);
    try {
      await finishCollectionImport(trimmed);
      setImportPathInput("");
      setImportPathOpen(false);
    } catch (error) {
      onNotify?.(
        "error",
        error instanceof Error ? error.message : "Failed to import collection."
      );
    } finally {
      setImportingCollection(false);
    }
  };

  const handleCreateCollection = async (event: React.FormEvent) => {
    event.preventDefault();
    const cleanName = newCollectionName.trim();
    if (!cleanName || creatingCollection) {
      return;
    }
    const chosenGames = installedGamesList.filter(
      (rec) => selectedAssignKeys[getGameKey(rec.source_id, rec.game_id)]
    );
    setCreatingCollection(true);
    try {
      if (chosenGames.length > 0 && onUpdateGameCollections) {
        for (const rec of chosenGames) {
          const current = (rec.collections ?? [])
            .map((c) => c.trim())
            .filter(Boolean);
          const exists = current.some(
            (c) => c.toLowerCase() === cleanName.toLowerCase()
          );
          if (!exists) {
            await onUpdateGameCollections(rec, [...current, cleanName]);
          }
        }
      } else {
        setDraftCollections((prev) =>
          prev.some((c) => c.toLowerCase() === cleanName.toLowerCase())
            ? prev
            : [...prev, cleanName]
        );
      }
      playConfirmChime();
      setFilter(`collection:${cleanName}`);
      setNewCollectionName("");
      setSelectedAssignKeys({});
      setCreatorOpen(false);
    } finally {
      setCreatingCollection(false);
    }
  };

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
    if (!navActive || (!creatorOpen && !importPathOpen)) {
      return;
    }
    onRegisterLocalOverlay?.({
      dismiss: () => {
        playBackTick();
        setCreatorOpen(false);
        setImportPathOpen(false);
      }
    });
    return () => {
      onRegisterLocalOverlay?.(null);
    };
  }, [navActive, creatorOpen, importPathOpen, onRegisterLocalOverlay]);

  useEffect(() => {
    if (!navActive) {
      return;
    }
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented) {
        return;
      }
      const target = event.target as HTMLElement | null;
      if (creatorOpen || importPathOpen) {
        if (event.key === "Escape") {
          event.preventDefault();
          event.stopPropagation();
          target?.blur?.();
          playBackTick();
          setCreatorOpen(false);
          setImportPathOpen(false);
        }
        return;
      }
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
        if (target && target.closest(".ps-collection-creator")) {
          return;
        }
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

    window.addEventListener("keydown", handleKeyDown, true);
    return () => window.removeEventListener("keydown", handleKeyDown, true);
  }, [
    navActive,
    creatorOpen,
    importPathOpen,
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
          {onOpenVirtualKeyboard && (
            <button
              type="button"
              className="ps-vk-trigger-btn"
              title={t("vk.openButton")}
              aria-label={t("vk.openButton")}
              onClick={() =>
                onOpenVirtualKeyboard({
                  title: t("library.title"),
                  initialValue: query,
                  placeholder: t("library.searchPlaceholder"),
                  onSubmit: (val) => setQuery(val)
                })
              }
            >
              <Keyboard size={15} strokeWidth={1.75} />
            </button>
          )}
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
              const count = collectionCounts.get(collectionName) ?? 0;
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
                    <span className="ps-collection-chip-count">{count}</span>
                  </button>
                </div>
              );
            })}

            {onUpdateGameCollections && (
              <button
                type="button"
                className={`ps-store-filter-pill ${creatorOpen ? "active" : ""}`}
                onClick={() => {
                  playFocusTick();
                  setImportPathOpen(false);
                  setCreatorOpen((prev) => !prev);
                }}
              >
                <Plus size={13} strokeWidth={2} />
                <span>{t("collections.newBtn")}</span>
              </button>
            )}

            {collections.length > 0 && (
              <button
                type="button"
                className="ps-store-filter-pill"
                disabled={exportingCollection}
                onClick={() => {
                  handleExportCollection().catch(() => {});
                }}
                title={t("collections.exportJson")}
              >
                <Download size={13} strokeWidth={1.9} />
                <span>
                  {exportingCollection
                    ? t("collections.exporting")
                    : t("collections.exportJson")}
                </span>
              </button>
            )}

            <input
              ref={collectionFileInputRef}
              type="file"
              accept=".json,application/json"
              style={{ display: "none" }}
              onChange={(event) => {
                handleImportCollectionFile(event).catch(() => {});
              }}
            />
            <button
              type="button"
              className={`ps-store-filter-pill ${importPathOpen ? "active" : ""}`}
              disabled={importingCollection}
              onClick={() => {
                playFocusTick();
                handleImportCollectionClick().catch(() => {});
              }}
              title={t("collections.importJson")}
            >
              <Upload size={13} strokeWidth={1.9} />
              <span>
                {importingCollection
                  ? t("common.importing")
                  : t("collections.importJson")}
              </span>
            </button>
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

        {importPathOpen && (
          <form
            className="ps-collection-creator"
            onSubmit={(event) => {
              handleImportCollectionPathSubmit(event).catch(() => {});
            }}
          >
            <div className="ps-collection-creator-row">
              <input
                className="ps-inline-input ps-mono"
                style={{ flex: 1, minWidth: 200 }}
                value={importPathInput}
                onChange={(event) => setImportPathInput(event.target.value)}
                placeholder={t("collections.importPathPlaceholder")}
                aria-label={t("collections.importPathPlaceholder")}
                disabled={importingCollection}
                autoFocus
              />
              <button
                type="submit"
                className="ps-btn ps-btn-primary ps-btn-sm"
                disabled={importingCollection || !importPathInput.trim()}
              >
                <Upload size={14} />
                <span>
                  {importingCollection
                    ? t("common.importing")
                    : t("collections.importJson")}
                </span>
              </button>
              <button
                type="button"
                className="ps-icon-btn"
                style={{ width: 34, height: 34 }}
                onClick={() => setImportPathOpen(false)}
                aria-label={t("common.close")}
              >
                <X size={15} />
              </button>
            </div>
          </form>
        )}

        {creatorOpen && onUpdateGameCollections && (
          <form
            className="ps-collection-creator"
            onSubmit={(event) => {
              handleCreateCollection(event).catch(() => {});
            }}
          >
            <div className="ps-collection-creator-row">
              <input
                className="ps-inline-input"
                style={{ flex: 1, minWidth: 200 }}
                value={newCollectionName}
                onChange={(event) => setNewCollectionName(event.target.value)}
                placeholder={t("collections.newPlaceholder")}
                aria-label={t("collections.newPlaceholder")}
                disabled={creatingCollection}
                autoFocus
              />
              {onOpenVirtualKeyboard && (
                <button
                  type="button"
                  className="ps-vk-trigger-btn"
                  title={t("vk.openButton")}
                  aria-label={t("vk.openButton")}
                  disabled={creatingCollection}
                  onClick={() =>
                    onOpenVirtualKeyboard({
                      title: t("collections.newBtn"),
                      initialValue: newCollectionName,
                      placeholder: t("collections.newPlaceholder"),
                      onSubmit: (val) => setNewCollectionName(val)
                    })
                  }
                >
                  <Keyboard size={15} strokeWidth={1.75} />
                </button>
              )}
              <button
                type="submit"
                className="ps-btn ps-btn-primary ps-btn-sm"
                disabled={creatingCollection || !newCollectionName.trim()}
              >
                <Plus size={14} />
                <span>{t("collections.createAndAssign")}</span>
              </button>
              <button
                type="button"
                className="ps-icon-btn"
                style={{ width: 34, height: 34 }}
                onClick={() => setCreatorOpen(false)}
                aria-label={t("common.close")}
              >
                <X size={15} />
              </button>
            </div>

            {installedGamesList.length === 0 ? (
              <div className="ps-collection-creator-hint">
                {t("collections.noInstalledGames")}
              </div>
            ) : (
              <>
                <div className="ps-collection-creator-hint">
                  {t("collections.pickGamesHint")}
                </div>
                <div className="ps-collection-assign-strip">
                  {installedGamesList.map((rec) => {
                    const key = getGameKey(rec.source_id, rec.game_id);
                    const picked = Boolean(selectedAssignKeys[key]);
                    return (
                      <button
                        key={key}
                        type="button"
                        className={`ps-collection-assign-pill ${picked ? "selected" : ""}`}
                        aria-pressed={picked}
                        disabled={creatingCollection}
                        onClick={() => {
                          playFocusTick();
                          setSelectedAssignKeys((prev) => ({
                            ...prev,
                            [key]: !prev[key]
                          }));
                        }}
                      >
                        {picked && <Check size={12} strokeWidth={2.2} />}
                        <span>{rec.title}</span>
                      </button>
                    );
                  })}
                </div>
              </>
            )}
          </form>
        )}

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
              const gameCollectionCount = (installedRecord?.collections ?? [])
                .map((c) => c.trim())
                .filter(Boolean).length;
              const isFiltering = filter !== "all" || query.trim().length > 0;

              const subParts: string[] = [];
              if (sort === "trophies" && trophiesTotal > 0) {
                subParts.push(
                  `${trophiesUnlocked} / ${trophiesTotal} ${t("library.trophiesWord")}`
                );
              } else if (game.playtimeSeconds > 0) {
                subParts.push(formatHubPlaytime(game.playtimeSeconds));
              } else if (filter === "seeding") {
                subParts.push(t("library.seeding"));
              }
              if (isFiltering && gameCollectionCount > 0) {
                subParts.push(
                  `${gameCollectionCount} ${
                    gameCollectionCount === 1
                      ? t("collections.singular")
                      : t("collections.plural")
                  }`
                );
              }
              const quietSub = subParts.join(", ");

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
