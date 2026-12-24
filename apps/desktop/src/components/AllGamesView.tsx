import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowDownToLine,
  Check,
  CheckSquare,
  ChevronLeft,
  Download,
  Keyboard,
  Plus,
  RefreshCw,
  Star,
  Upload,
  X
} from "lucide-react";
import * as api from "../api/client";
import type {
  BatchUpdateGamesParams,
  DownloadView,
  GameUpdateNoticeView,
  InstalledGameView,
  PlayStatus
} from "../types/opendepot";
import {
  formatCountLabel,
  formatHubPlaytime,
  getCoverGradient
} from "../utils/format";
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

type SmartShelfId =
  | "all"
  | "favorites"
  | "playing"
  | "backlog"
  | "completed"
  | "updates"
  | "under10gb"
  | "with_mods"
  | "verified_swarm";
type BuiltInFilter = SmartShelfId | "installed" | "seeding";
type LibraryFilter = BuiltInFilter | `collection:${string}`;
type LibrarySort = "recent" | "playtime" | "az" | "trophies";

const TEN_GIB_BYTES = 10 * 1024 * 1024 * 1024;

interface SmartShelfDef {
  id: SmartShelfId;
  labelKey:
    | "library.shelf.all"
    | "library.shelf.favorites"
    | "library.shelf.playing"
    | "library.shelf.backlog"
    | "library.shelf.completed"
    | "library.shelf.updates"
    | "library.shelf.under10gb"
    | "library.shelf.withMods"
    | "library.shelf.verifiedSwarm";
}

const SMART_SHELVES: readonly SmartShelfDef[] = [
  { id: "all", labelKey: "library.shelf.all" },
  { id: "favorites", labelKey: "library.shelf.favorites" },
  { id: "playing", labelKey: "library.shelf.playing" },
  { id: "backlog", labelKey: "library.shelf.backlog" },
  { id: "completed", labelKey: "library.shelf.completed" },
  { id: "updates", labelKey: "library.shelf.updates" },
  { id: "under10gb", labelKey: "library.shelf.under10gb" },
  { id: "with_mods", labelKey: "library.shelf.withMods" },
  { id: "verified_swarm", labelKey: "library.shelf.verifiedSwarm" }
];

function matchesUpdateNotice(
  game: UnifiedGameItem,
  updateNotices: GameUpdateNoticeView[]
): boolean {
  if (!game.installed || updateNotices.length === 0) {
    return false;
  }
  const lowerTitle = game.title.trim().toLowerCase();
  return updateNotices.some(
    (item) =>
      (item.source_id === game.sourceId && item.game_id === game.gameId) ||
      item.title.trim().toLowerCase() === lowerTitle
  );
}

function matchesSmartShelf(
  game: UnifiedGameItem,
  shelf: SmartShelfId,
  updateNotices: GameUpdateNoticeView[]
): boolean {
  const rec = game.installedRecord;
  switch (shelf) {
    case "all":
      return true;
    case "favorites":
      return Boolean(rec?.favorite);
    case "playing":
      return rec?.play_status === "playing";
    case "backlog":
      return Boolean(rec) && (rec!.playtime_seconds === 0 || rec!.play_status === "backlog");
    case "completed": {
      if (!rec) {
        return false;
      }
      const perfectTrophies =
        (rec.trophies_total ?? 0) > 0 &&
        (rec.trophies_unlocked ?? 0) >= (rec.trophies_total ?? 0);
      return (
        rec.play_status === "completed" ||
        rec.play_status === "perfect" ||
        perfectTrophies
      );
    }
    case "updates":
      return matchesUpdateNotice(game, updateNotices);
    case "under10gb": {
      const size = rec?.size_bytes ?? game.sizeBytes;
      return size > 0 && size <= TEN_GIB_BYTES;
    }
    case "with_mods":
      return (rec?.installed_mods_count ?? 0) > 0;
    case "verified_swarm": {
      const trust = rec?.trust_status ?? game.catalogRecord?.trust_status;
      return trust === "verified";
    }
  }
}

function formatPlayStatusLabel(
  status: PlayStatus,
  t: ReturnType<typeof createTranslator>
): string {
  switch (status) {
    case "playing":
      return t("status.playing");
    case "backlog":
      return t("status.backlog");
    case "completed":
      return t("status.completed");
    case "perfect":
      return t("status.perfect");
    case "dropped":
      return t("status.dropped");
    default:
      return "";
  }
}

interface AllGamesViewProps {
  open: boolean;
  navActive?: boolean;
  games: UnifiedGameItem[];
  downloads: DownloadView[];
  updateNotices?: GameUpdateNoticeView[];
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
  onRefreshLibrary?: () => Promise<void>;
  onArtworkRefreshed?: () => Promise<void> | void;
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
  updateNotices = [],
  lang = "en",
  onRegisterModalNav,
  onRegisterLocalOverlay,
  onClose,
  onSelectGame,
  onToggleFavorite,
  onUpdateGameCollections,
  onCollectionImported,
  onRefreshLibrary,
  onArtworkRefreshed,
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
  const [selectMode, setSelectMode] = useState(false);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
  const [batchBusy, setBatchBusy] = useState(false);
  const [refreshingArtwork, setRefreshingArtwork] = useState(false);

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

  const smartShelfCounts = useMemo(() => {
    const counts: Record<SmartShelfId, number> = {
      all: games.length,
      favorites: 0,
      playing: 0,
      backlog: 0,
      completed: 0,
      updates: 0,
      under10gb: 0,
      with_mods: 0,
      verified_swarm: 0
    };
    for (const game of games) {
      if (matchesSmartShelf(game, "favorites", updateNotices)) {
        counts.favorites += 1;
      }
      if (matchesSmartShelf(game, "playing", updateNotices)) {
        counts.playing += 1;
      }
      if (matchesSmartShelf(game, "backlog", updateNotices)) {
        counts.backlog += 1;
      }
      if (matchesSmartShelf(game, "completed", updateNotices)) {
        counts.completed += 1;
      }
      if (matchesSmartShelf(game, "updates", updateNotices)) {
        counts.updates += 1;
      }
      if (matchesSmartShelf(game, "under10gb", updateNotices)) {
        counts.under10gb += 1;
      }
      if (matchesSmartShelf(game, "with_mods", updateNotices)) {
        counts.with_mods += 1;
      }
      if (matchesSmartShelf(game, "verified_swarm", updateNotices)) {
        counts.verified_swarm += 1;
      }
    }
    return counts;
  }, [games, updateNotices]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    const matched = games.filter((game) => {
      if (filter === "installed") {
        if (!game.installed) {
          return false;
        }
      } else if (filter === "seeding") {
        const isSeeding =
          seedingKeys.has(game.key) || Boolean(game.installedRecord?.is_local_share);
        if (!isSeeding) {
          return false;
        }
      } else if (filter.startsWith("collection:")) {
        const targetCollection = filter.slice("collection:".length);
        const gameCollections = game.installedRecord?.collections ?? [];
        if (!gameCollections.some((c) => c.trim() === targetCollection)) {
          return false;
        }
      } else if (!matchesSmartShelf(game, filter as SmartShelfId, updateNotices)) {
        return false;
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
  }, [games, filter, sort, query, seedingKeys, updateNotices]);

  useEffect(() => {
    if (open && !wasOpenRef.current) {
      setFocusedIdx(0);
      setCreatorOpen(false);
      setImportPathOpen(false);
      setImportPathInput("");
      setNewCollectionName("");
      setSelectedAssignKeys({});
      setSelectMode(false);
      setSelectedIds(new Set());
    }
    wasOpenRef.current = open;
  }, [open]);

  const visibleInstalledIds = useMemo(
    () =>
      filtered
        .map((g) => g.installedRecord?.game_id ?? null)
        .filter((id): id is string => Boolean(id)),
    [filtered]
  );

  const allVisibleSelected = useMemo(
    () =>
      visibleInstalledIds.length > 0 &&
      visibleInstalledIds.every((id) => selectedIds.has(id)),
    [visibleInstalledIds, selectedIds]
  );

  const allSelectedFavorited = useMemo(() => {
    if (selectedIds.size === 0) {
      return false;
    }
    let matchedCount = 0;
    for (const rec of installedGamesList) {
      if (selectedIds.has(rec.game_id)) {
        matchedCount += 1;
        if (!rec.favorite) {
          return false;
        }
      }
    }
    return matchedCount > 0;
  }, [installedGamesList, selectedIds]);

  const toggleSelectGame = useCallback(
    (game: UnifiedGameItem) => {
      const rec = game.installedRecord;
      if (!rec) {
        onNotify?.("info", t("library.batch.installedOnlyHint"));
        return;
      }
      playFocusTick();
      setSelectedIds((prev) => {
        const next = new Set(prev);
        if (next.has(rec.game_id)) {
          next.delete(rec.game_id);
        } else {
          next.add(rec.game_id);
        }
        return next;
      });
    },
    [onNotify, lang]
  );

  const handleSelectAllVisible = useCallback(() => {
    if (visibleInstalledIds.length === 0) {
      return;
    }
    playFocusTick();
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (allVisibleSelected) {
        for (const id of visibleInstalledIds) {
          next.delete(id);
        }
      } else {
        for (const id of visibleInstalledIds) {
          next.add(id);
        }
      }
      return next;
    });
  }, [visibleInstalledIds, allVisibleSelected]);

  const runBatchUpdate = useCallback(
    async (
      update: Omit<BatchUpdateGamesParams, "gameIds">
    ) => {
      if (batchBusy || selectedIds.size === 0) {
        return;
      }
      const gameIds = Array.from(selectedIds);
      setBatchBusy(true);
      try {
        const updatedCount = await api.batchUpdateGames({
          gameIds,
          ...update
        });
        await (onRefreshLibrary ?? onCollectionImported)?.();
        playConfirmChime();
        const count = updatedCount > 0 ? updatedCount : gameIds.length;
        onNotify?.(
          "success",
          `${t("library.batch.updatedToast")} ${formatCountLabel(
            count,
            lang,
            "game",
            "games",
            "игру",
            "игры",
            "игр"
          )}`
        );
      } catch (error) {
        onNotify?.(
          "error",
          error instanceof Error ? error.message : t("library.batch.failedToast")
        );
      } finally {
        setBatchBusy(false);
      }
    },
    [batchBusy, selectedIds, onRefreshLibrary, onCollectionImported, onNotify, lang]
  );

  const activeCollectionName = filter.startsWith("collection:")
    ? filter.slice("collection:".length)
    : null;

  const handleRefreshArtwork = useCallback(async () => {
    if (refreshingArtwork) {
      return;
    }
    playFocusTick();
    setRefreshingArtwork(true);
    try {
      const result = await api.refreshMissingArtwork(12);
      if (result.updated > 0) {
        await (onArtworkRefreshed ?? onRefreshLibrary)?.();
        playConfirmChime();
        onNotify?.(
          "success",
          t("artwork.updatedCovers").replace("{count}", String(result.updated))
        );
      } else {
        onNotify?.("info", t("artwork.allUpToDate"));
      }
    } catch (error) {
      onNotify?.(
        "error",
        error instanceof Error ? error.message : t("artwork.refreshFailed")
      );
    } finally {
      setRefreshingArtwork(false);
    }
  }, [
    refreshingArtwork,
    onArtworkRefreshed,
    onRefreshLibrary,
    onNotify,
    lang
  ]);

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
        `${t("collections.exportedToast")}: ${result.collection_name} (${formatCountLabel(
          result.game_count,
          lang,
          "game",
          "games",
          "игра",
          "игры",
          "игр"
        )}), ${result.path}`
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
      if (!target) {
        return;
      }
      if (selectMode) {
        toggleSelectGame(target);
        return;
      }
      playConfirmChime();
      onSelectGame(target);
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
    if (!navActive || (!creatorOpen && !importPathOpen && !selectMode)) {
      return;
    }
    if (creatorOpen || importPathOpen) {
      onRegisterLocalOverlay?.({
        dismiss: () => {
          playBackTick();
          setCreatorOpen(false);
          setImportPathOpen(false);
        }
      });
    } else if (selectMode) {
      onRegisterLocalOverlay?.({
        dismiss: () => {
          playBackTick();
          setSelectMode(false);
          setSelectedIds(new Set());
        },
        onPrev: () => navActionsRef.current.onLeft?.(),
        onNext: () => navActionsRef.current.onRight?.(),
        onUp: () => navActionsRef.current.onUp?.(),
        onDown: () => navActionsRef.current.onDown?.(),
        onConfirm: () => navActionsRef.current.onConfirm?.()
      });
    }
    return () => {
      onRegisterLocalOverlay?.(null);
    };
  }, [navActive, creatorOpen, importPathOpen, selectMode, onRegisterLocalOverlay]);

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
          if (selectMode) {
            setSelectMode(false);
            setSelectedIds(new Set());
          } else {
            onClose();
          }
        }
        return;
      }

      if (selectMode && event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        playBackTick();
        setSelectMode(false);
        setSelectedIds(new Set());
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
        if (target && (target.closest(".ps-collection-creator") || target.closest(".ps-batch-bar"))) {
          return;
        }
        event.preventDefault();
        navActionsRef.current.onConfirm?.();
      } else if ((event.key === "f" || event.key === "F") && !selectMode) {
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
    selectMode,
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
            {formatCountLabel(
              filtered.length,
              lang,
              "game",
              "games",
              "игра",
              "игры",
              "игр"
            )}
          </span>
        </div>

        <div className="ps-store-header-right">
          <button
            type="button"
            className={`ps-store-filter-pill ps-batch-toggle-btn ${selectMode ? "active" : ""}`}
            aria-pressed={selectMode}
            onClick={() => {
              playFocusTick();
              if (selectMode) {
                setSelectMode(false);
                setSelectedIds(new Set());
              } else {
                setCreatorOpen(false);
                setImportPathOpen(false);
                setSelectMode(true);
              }
            }}
          >
            <CheckSquare size={14} strokeWidth={1.85} />
            <span>
              {selectMode
                ? t("library.batch.doneBtn")
                : t("library.batch.selectBtn")}
            </span>
          </button>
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

      <div className={`ps-overlay-body ${selectMode ? "has-batch-bar" : ""}`}>
        <div
          className="ps-smart-shelves-strip"
          role="tablist"
          aria-label={t("library.shelvesAria")}
        >
          {SMART_SHELVES.map((shelf) => {
            const active = filter === shelf.id;
            const count = smartShelfCounts[shelf.id];
            return (
              <button
                key={shelf.id}
                type="button"
                role="tab"
                aria-selected={active}
                className={`ps-smart-shelf-pill ${active ? "active" : ""}`}
                onClick={() => {
                  if (filter !== shelf.id) {
                    playFocusTick();
                  }
                  setFilter(shelf.id);
                }}
              >
                <span>{t(shelf.labelKey)}</span>
                <span className="ps-smart-shelf-count">{count}</span>
              </button>
            );
          })}
        </div>

        <div className="ps-library-toolbar">
          <div className="ps-sources-strip" role="tablist" aria-label={t("library.title")}>
            {(
              [
                { id: "installed", label: t("library.filterInstalled") },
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
            <button
              type="button"
              className="ps-btn ps-btn-ghost ps-btn-sm"
              disabled={refreshingArtwork}
              onClick={() => {
                handleRefreshArtwork().catch(() => {});
              }}
              title={t("artwork.refreshBtn")}
            >
              <RefreshCw
                size={14}
                className={refreshingArtwork ? "ps-spin" : undefined}
              />
              <span>
                {refreshingArtwork
                  ? t("artwork.refreshing")
                  : t("artwork.refreshBtn")}
              </span>
            </button>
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
                subParts.push(formatHubPlaytime(game.playtimeSeconds, lang));
              } else if (filter === "seeding") {
                subParts.push(t("library.seeding"));
              }
              if (isFiltering && gameCollectionCount > 0) {
                subParts.push(
                  formatCountLabel(
                    gameCollectionCount,
                    lang,
                    "collection",
                    "collections",
                    "коллекция",
                    "коллекции",
                    "коллекций"
                  )
                );
              }
              const quietSub = subParts.join(", ");

              const playStatus: PlayStatus = installedRecord?.play_status ?? "";
              const playStatusLabel = formatPlayStatusLabel(playStatus, t);
              const personalRating = Math.max(
                0,
                Math.min(5, Math.round(installedRecord?.personal_rating ?? 0))
              );
              const isSelected = Boolean(
                installedRecord && selectedIds.has(installedRecord.game_id)
              );

              return (
                <div
                  key={game.key}
                  ref={(el) => {
                    cardRefs.current[idx] = el;
                  }}
                  role="button"
                  tabIndex={0}
                  aria-pressed={selectMode ? isSelected : undefined}
                  className={`ps-poster-card ${isFocused ? "focused" : ""} ${
                    selectMode ? "select-mode" : ""
                  } ${isSelected ? "selected" : ""} ${
                    selectMode && !installedRecord ? "select-disabled" : ""
                  }`}
                  onMouseEnter={() => setFocusedIdx(idx)}
                  onClick={() => {
                    setFocusedIdx(idx);
                    if (selectMode) {
                      toggleSelectGame(game);
                      return;
                    }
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
                      if (selectMode) {
                        toggleSelectGame(game);
                        return;
                      }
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
                    {selectMode && installedRecord && (
                      <span
                        className={`ps-poster-select-check ${isSelected ? "checked" : ""}`}
                        aria-hidden="true"
                      >
                        {isSelected && <Check size={13} strokeWidth={2.5} />}
                      </span>
                    )}
                    {!selectMode && installedRecord && (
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
                  {(playStatusLabel || personalRating > 0) && (
                    <div className="ps-poster-status-row">
                      {playStatusLabel && (
                        <span className="ps-poster-status-pill">
                          {playStatusLabel}
                        </span>
                      )}
                      {personalRating > 0 && (
                        <span className="ps-poster-rating-pill">
                          <Star size={10} strokeWidth={1.9} fill="currentColor" />
                          <span>{personalRating}/5</span>
                        </span>
                      )}
                    </div>
                  )}
                  {quietSub && <span className="ps-poster-sub">{quietSub}</span>}
                </div>
              );
            })}
          </div>
        )}
      </div>

      {selectMode && (
        <div
          className="ps-batch-bar"
          role="region"
          aria-label={t("library.batch.selectBtn")}
        >
          <span className="ps-batch-count">
            {selectedIds.size} {t("library.batch.selectedCount")}
          </span>

          <button
            type="button"
            className="ps-batch-btn"
            disabled={batchBusy || visibleInstalledIds.length === 0}
            onClick={handleSelectAllVisible}
          >
            {allVisibleSelected
              ? t("library.batch.deselectVisible")
              : t("library.batch.selectAllVisible")}
          </button>

          <select
            className="ps-batch-select"
            value=""
            disabled={batchBusy || selectedIds.size === 0 || collections.length === 0}
            aria-label={t("library.batch.addToCollection")}
            onChange={(event) => {
              const targetCollection = event.target.value;
              if (!targetCollection) {
                return;
              }
              runBatchUpdate({ addCollection: targetCollection }).catch(() => {});
            }}
          >
            <option value="">
              {collections.length > 0
                ? t("library.batch.addToCollection")
                : t("library.batch.noCollections")}
            </option>
            {collections.map((name) => (
              <option key={name} value={name}>
                {name}
              </option>
            ))}
          </select>

          <select
            className="ps-batch-select"
            value=""
            disabled={batchBusy || selectedIds.size === 0}
            aria-label={t("library.batch.setStatus")}
            onChange={(event) => {
              const val = event.target.value;
              if (!val) {
                return;
              }
              const nextStatus: PlayStatus =
                val === "__clear__" ? "" : (val as PlayStatus);
              runBatchUpdate({ playStatus: nextStatus }).catch(() => {});
            }}
          >
            <option value="">{t("library.batch.setStatus")}</option>
            <option value="playing">{t("status.playing")}</option>
            <option value="backlog">{t("status.backlog")}</option>
            <option value="completed">{t("status.completed")}</option>
            <option value="perfect">{t("status.perfect")}</option>
            <option value="dropped">{t("status.dropped")}</option>
            <option value="__clear__">{t("library.batch.clearStatus")}</option>
          </select>

          <button
            type="button"
            className="ps-batch-btn"
            disabled={batchBusy || selectedIds.size === 0}
            onClick={() => {
              runBatchUpdate({ favorite: !allSelectedFavorited }).catch(() => {});
            }}
          >
            <Star
              size={13}
              strokeWidth={1.85}
              fill={allSelectedFavorited ? "currentColor" : "none"}
            />
            <span>
              {allSelectedFavorited
                ? t("library.batch.unfavorite")
                : t("library.batch.favorite")}
            </span>
          </button>

          {selectedIds.size > 0 && (
            <button
              type="button"
              className="ps-batch-btn"
              disabled={batchBusy}
              onClick={() => {
                playBackTick();
                setSelectedIds(new Set());
              }}
            >
              {t("library.batch.clear")}
            </button>
          )}

          <button
            type="button"
            className="ps-batch-done-btn"
            disabled={batchBusy}
            onClick={() => {
              playBackTick();
              setSelectMode(false);
              setSelectedIds(new Set());
            }}
          >
            {t("library.batch.doneBtn")}
          </button>
        </div>
      )}
    </div>
  );
}
