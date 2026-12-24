import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowDownToLine,
  Award,
  Camera,
  Cast,
  Check,
  CheckCircle2,
  ChevronLeft,
  ChevronRight,
  ChevronUp,
  CloudUpload,
  Compass,
  FileText,
  FolderPlus,
  HardDrive,
  LayoutGrid,
  Loader2,
  MoreHorizontal,
  Pause,
  Play,
  Plus,
  Puzzle,
  Send,
  Settings2,
  ShieldCheck,
  ShoppingBag,
  Star,
  Trash2,
  Wifi,
  X
} from "lucide-react";
import type { GamepadStatus } from "../hooks/useGamepad";
import type { UpdaterController } from "../hooks/useUpdater";
import type {
  CatalogEntryView,
  DownloadView,
  GameUpdateNoticeView,
  InstalledGameView,
  LanPeerView,
  LibraryFolderView,
  PropertiesTab,
  SocialStateView,
  SourceView,
  StoreGameGroupView,
  UploadPeerView
} from "../types/opendepot";
import {
  formatCountLabel,
  formatHubPlaytime,
  getCoverGradient
} from "../utils/format";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import {
  cancelSmoothHorizontalScroll,
  cancelSmoothScroll,
  smoothScrollContainerTo,
  smoothScrollHorizontalTo
} from "../utils/smoothScroll";
import { playBackTick, playConfirmChime, playFocusTick } from "../utils/sound";
import { connectSmartSource } from "../utils/sources";
import { GameHubSection } from "./GameHubSection";
import { SafeImage } from "./SafeImage";
import type { TrophyShowcaseTab } from "./TrophiesShowcaseModal";
import {
  WelcomeHubPanel,
  type WelcomeBackdropMode
} from "./WelcomeHubPanel";

export const STORE_TILE_ID = "__store__";
export const WELCOME_TILE_ID = "__welcome__";
export const LIBRARY_TILE_ID = "__library__";

export type HomeFocusZone = "topbar" | "rail" | "actions" | "hub" | "welcome";

export interface LocalOverlayHandlers {
  dismiss: () => void;
  onPrev?: () => void;
  onNext?: () => void;
  onUp?: () => void;
  onDown?: () => void;
  onConfirm?: () => void;
  onSecondary?: () => void;
  onTertiary?: () => void;
  onPrevTab?: () => void;
  onNextTab?: () => void;
}

export interface NavigationHandlers {
  onLeft?: () => void;
  onRight?: () => void;
  onUp?: () => void;
  onDown?: () => void;
  onConfirm?: () => void;
  onBack?: () => void;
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

interface HomeContextMenuItem {
  id: string;
  label: string;
  icon: typeof Settings2;
  danger?: boolean;
  dividerBefore?: boolean;
  keepMenuOpen?: boolean;
  submenu?: boolean;
  trailingCount?: number;
  onSelect: () => void;
}

type MenuAnchor = "hero" | "mini" | null;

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
  focusZone: HomeFocusZone;
  onSetFocusZone: (zone: HomeFocusZone) => void;
  onEnterTopBar: () => void;
  hubExpanded: boolean;
  onSetHubExpanded: (expanded: boolean) => void;
  onHubScrollProgress?: (progress: number) => void;
  hubRefreshVersion: number;
  hubScrollRef: React.RefObject<HTMLDivElement | null>;
  onRegisterLocalOverlay: (handlers: LocalOverlayHandlers | null) => void;
  onRegisterHomeNav: (handlers: NavigationHandlers | null) => void;
  sources: SourceView[];
  catalog: CatalogEntryView[];
  catalogCount: number;
  featuredStoreGames?: StoreGameGroupView[];
  installedGames: InstalledGameView[];
  libraryFolders: LibraryFolderView[];
  downloads: DownloadView[];
  gameUpdates?: GameUpdateNoticeView[];
  uploadPeers: UploadPeerView[];
  lanPeers?: LanPeerView[];
  social: SocialStateView | null;
  updater: UpdaterController;
  gamepadStatus: GamepadStatus;
  pinnedNotesGameId: string | null;
  keyboardEnabled: boolean;
  customWelcomeWallpaper: string | null;
  moonlightReady?: boolean;
  lang?: ResolvedUiLanguage;
  onWelcomeBackdropChange: (mode: WelcomeBackdropMode) => void;
  onCustomWelcomeWallpaperChange: (dataUrl: string | null) => void;
  onOpenStore: () => void;
  onOpenStoreForTitle?: (title: string) => void;
  onStartGameUpdate?: (notice: GameUpdateNoticeView) => Promise<void> | void;
  onSelectStoreGroup?: (group: StoreGameGroupView) => void;
  onOpenAllGames: () => void;
  onOpenDownloads: () => void;
  onOpenFriends: () => void;
  onOpenTrophiesShowcase: (tab?: TrophyShowcaseTab) => void;
  onOpenMediaGallery?: () => void;
  onLaunchGame: (sourceId: string, gameId: string) => Promise<void>;
  onStreamGame?: (gameId: string, title?: string) => Promise<void>;
  onSendToLanPeer?: (
    sourceId: string,
    gameId: string,
    title: string,
    peer: LanPeerView
  ) => Promise<void>;
  onDownloadGame: (game: UnifiedGameItem) => Promise<void>;
  onPauseDownload: (downloadId: string) => Promise<void>;
  onResumeDownload: (downloadId: string) => Promise<void>;
  onOpenProperties: (game: InstalledGameView, tab: PropertiesTab) => void;
  onOpenStorageSettings: () => void;
  onVerifyGame: (game: InstalledGameView) => Promise<void>;
  onOpenTrustDetail: (sourceId: string, gameId: string) => Promise<void>;
  onUninstallGame: (sourceId: string, gameId: string) => Promise<void>;
  onToggleFavoriteGame?: (game: InstalledGameView) => Promise<void>;
  onUpdateGameCollections?: (
    game: InstalledGameView,
    nextCollections: string[]
  ) => Promise<void>;
  onTogglePinNotes: (game: InstalledGameView, notes?: string) => void;
  onNotesSaved?: (gameId: string, notes: string) => void;
  onAddIroh: (code: string) => Promise<void>;
  onAddHttps: (url: string) => Promise<void>;
  onAddDht: (publicKey: string, salt?: string) => Promise<void>;
  onImportJson?: (jsonText: string) => Promise<void>;
  onAddBulkUrls?: (urls: string[]) => Promise<void>;
  onNotify: (tone: "info" | "success" | "error", message: string) => void;
}

export function HomeView({
  tiles,
  selectedTileId,
  onSelectTileId,
  focusZone,
  onSetFocusZone,
  onEnterTopBar,
  hubExpanded,
  onSetHubExpanded,
  onHubScrollProgress,
  hubRefreshVersion,
  hubScrollRef,
  onRegisterLocalOverlay,
  onRegisterHomeNav,
  sources,
  catalog,
  catalogCount,
  featuredStoreGames = [],
  installedGames,
  libraryFolders,
  downloads,
  gameUpdates = [],
  uploadPeers,
  lanPeers = [],
  social,
  updater,
  gamepadStatus,
  pinnedNotesGameId,
  keyboardEnabled,
  customWelcomeWallpaper,
  moonlightReady = false,
  lang = "en",
  onWelcomeBackdropChange,
  onCustomWelcomeWallpaperChange,
  onOpenStore,
  onOpenStoreForTitle,
  onStartGameUpdate,
  onSelectStoreGroup,
  onOpenAllGames,
  onOpenDownloads,
  onOpenFriends,
  onOpenTrophiesShowcase,
  onOpenMediaGallery,
  onLaunchGame,
  onStreamGame,
  onSendToLanPeer,
  onDownloadGame,
  onPauseDownload,
  onResumeDownload,
  onOpenProperties,
  onOpenStorageSettings,
  onVerifyGame,
  onOpenTrustDetail,
  onUninstallGame,
  onToggleFavoriteGame,
  onUpdateGameCollections,
  onTogglePinNotes,
  onNotesSaved,
  onAddIroh,
  onAddHttps,
  onAddDht,
  onImportJson,
  onAddBulkUrls,
  onNotify
}: HomeViewProps) {
  const t = createTranslator(lang);
  const [menuAnchor, setMenuAnchor] = useState<MenuAnchor>(null);
  const [collectionsSubmenuOpen, setCollectionsSubmenuOpen] = useState(false);
  const [sendLanSubmenuOpen, setSendLanSubmenuOpen] = useState(false);
  const [lanSubmenuFocusIdx, setLanSubmenuFocusIdx] = useState(0);
  const [sendingLanPeerId, setSendingLanPeerId] = useState<string | null>(null);
  const [newCollectionName, setNewCollectionName] = useState("");
  const [savingCollections, setSavingCollections] = useState(false);
  const [menuFocusIdx, setMenuFocusIdx] = useState(0);
  const [actionFocusIdx, setActionFocusIdx] = useState(0);
  const [quickConnectOpen, setQuickConnectOpen] = useState(false);
  const [connectInput, setConnectInput] = useState("");
  const [connecting, setConnecting] = useState(false);
  const [miniBarVisible, setMiniBarVisible] = useState(false);
  const [hubScrolled, setHubScrolled] = useState(false);
  const [activeVisualRow, setActiveVisualRow] = useState(0);

  const menuOpen = menuAnchor !== null;

  const homeSectionRef = useRef<HTMLElement | null>(null);
  const tileRailRef = useRef<HTMLDivElement | null>(null);
  const tileRefs = useRef<Record<string, HTMLButtonElement | null>>({});
  const heroMenuContainerRef = useRef<HTMLDivElement | null>(null);
  const miniMenuContainerRef = useRef<HTMLDivElement | null>(null);
  const menuItemRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const connectInputRef = useRef<HTMLInputElement | null>(null);
  const hubNavRef = useRef<NavigationHandlers | null>(null);
  const welcomeNavRef = useRef<NavigationHandlers | null>(null);
  const scrollRafRef = useRef<number | null>(null);
  const lastHubExpandedSyncRef = useRef<boolean>(false);
  const prevTileIdRef = useRef<string>(selectedTileId);

  const registerHubNav = useCallback((handlers: NavigationHandlers | null) => {
    hubNavRef.current = handlers;
  }, []);

  const registerWelcomeNav = useCallback((handlers: NavigationHandlers | null) => {
    welcomeNavRef.current = handlers;
  }, []);

  const selectedIndex = Math.max(
    0,
    tiles.findIndex((tile) => tile.id === selectedTileId)
  );
  const activeTile = tiles[selectedIndex] ?? tiles[0];
  const activeGame = activeTile?.kind === "game" ? activeTile.game : null;
  const isWelcomeActive = activeTile?.kind === "welcome";

  const applyScrollProgress = useCallback(
    (progress: number) => {
      const clamped = Math.min(1, Math.max(0, progress));
      homeSectionRef.current?.style.setProperty(
        "--hub-scroll-progress",
        clamped.toFixed(4)
      );
      onHubScrollProgress?.(clamped);
    },
    [onHubScrollProgress]
  );

  const syncScrollMetrics = useCallback(() => {
    const canvas = hubScrollRef.current;
    if (!canvas || !activeGame) {
      applyScrollProgress(0);
      setMiniBarVisible(false);
      setHubScrolled(false);
      setActiveVisualRow(0);
      if (lastHubExpandedSyncRef.current) {
        lastHubExpandedSyncRef.current = false;
        onSetHubExpanded(false);
      }
      return;
    }

    const scrollTop = canvas.scrollTop;
    const progress = Math.min(1, Math.max(0, scrollTop / 360));
    applyScrollProgress(progress);

    const nextMini = scrollTop > 320;
    setMiniBarVisible((prev) => (prev !== nextMini ? nextMini : prev));

    const nextScrolled = scrollTop > 20;
    setHubScrolled((prev) => (prev !== nextScrolled ? nextScrolled : prev));

    const nextHubFlag = scrollTop > 180 || focusZone === "hub";
    if (lastHubExpandedSyncRef.current !== nextHubFlag) {
      lastHubExpandedSyncRef.current = nextHubFlag;
      onSetHubExpanded(nextHubFlag);
    }

    if (focusZone !== "hub") {
      if (scrollTop < 100) {
        setActiveVisualRow((prev) => (prev !== 0 ? 0 : prev));
      } else {
        const canvasRect = canvas.getBoundingClientRect();
        const focalY = canvasRect.top + Math.min(168, canvasRect.height * 0.22);
        const rows = canvas.querySelectorAll<HTMLElement>("[data-hub-row]");
        let bestIdx = 0;
        let bestDist = Number.POSITIVE_INFINITY;
        rows.forEach((row) => {
          const idx = Number(row.dataset.hubRow);
          if (!Number.isFinite(idx)) {
            return;
          }
          const rect = row.getBoundingClientRect();
          const dist = Math.abs(rect.top - focalY);
          if (dist < bestDist) {
            bestDist = dist;
            bestIdx = idx;
          }
        });
        setActiveVisualRow((prev) => (prev !== bestIdx ? bestIdx : prev));
      }
    }
  }, [hubScrollRef, activeGame, applyScrollProgress, focusZone, onSetHubExpanded]);

  const handleCanvasScroll = useCallback(() => {
    if (scrollRafRef.current !== null) {
      return;
    }
    scrollRafRef.current = window.requestAnimationFrame(() => {
      scrollRafRef.current = null;
      syncScrollMetrics();
    });
  }, [syncScrollMetrics]);

  useEffect(() => {
    return () => {
      if (scrollRafRef.current !== null) {
        window.cancelAnimationFrame(scrollRafRef.current);
      }
      applyScrollProgress(0);
    };
  }, [applyScrollProgress]);

  const scrollCanvasToTop = useCallback(
    (restoreZone: HomeFocusZone = "actions", playSound = false) => {
      if (playSound) {
        playBackTick();
      }
      setMenuAnchor(null);
      onSetFocusZone(restoreZone);
      const canvas = hubScrollRef.current;
      if (canvas && canvas.scrollTop > 0) {
        smoothScrollContainerTo(canvas, 0, 420);
      } else {
        applyScrollProgress(0);
        setMiniBarVisible(false);
        setHubScrolled(false);
        setActiveVisualRow(0);
        if (lastHubExpandedSyncRef.current) {
          lastHubExpandedSyncRef.current = false;
          onSetHubExpanded(false);
        }
      }
    },
    [hubScrollRef, onSetFocusZone, applyScrollProgress, onSetHubExpanded]
  );

  useEffect(() => {
    const tileChanged = prevTileIdRef.current !== selectedTileId;
    prevTileIdRef.current = selectedTileId;

    setMenuAnchor(null);
    setCollectionsSubmenuOpen(false);
    setSendLanSubmenuOpen(false);
    setLanSubmenuFocusIdx(0);
    setNewCollectionName("");
    setMenuFocusIdx(0);
    setActionFocusIdx(0);

    if (activeTile?.kind !== "store") {
      setQuickConnectOpen(false);
    }
    if (activeTile?.kind !== "welcome" && focusZone === "welcome") {
      onSetFocusZone("rail");
    }
    if (activeTile?.kind !== "game") {
      applyScrollProgress(0);
      setMiniBarVisible(false);
      setHubScrolled(false);
      setActiveVisualRow(0);
      if (lastHubExpandedSyncRef.current) {
        lastHubExpandedSyncRef.current = false;
        onSetHubExpanded(false);
      }
      if (focusZone === "hub") {
        onSetFocusZone("rail");
      }
      return;
    }

    if (tileChanged) {
      const canvas = hubScrollRef.current;
      if (canvas) {
        canvas.scrollTop = 0;
      }
      applyScrollProgress(0);
      setMiniBarVisible(false);
      setHubScrolled(false);
      setActiveVisualRow(0);
      if (lastHubExpandedSyncRef.current) {
        lastHubExpandedSyncRef.current = false;
        onSetHubExpanded(false);
      }
      if (focusZone === "hub") {
        onSetFocusZone("rail");
      }
    }
  }, [
    selectedTileId,
    activeTile?.kind,
    focusZone,
    onSetFocusZone,
    hubScrollRef,
    applyScrollProgress,
    onSetHubExpanded
  ]);

  useEffect(() => {
    if (!hubExpanded && lastHubExpandedSyncRef.current) {
      lastHubExpandedSyncRef.current = false;
      const canvas = hubScrollRef.current;
      if (canvas && canvas.scrollTop > 0) {
        smoothScrollContainerTo(canvas, 0, 420);
      }
    }
  }, [hubExpanded, hubScrollRef]);

  useEffect(() => {
    if (focusZone === "hub" || miniBarVisible) {
      return;
    }
    const tileId = activeTile?.id;
    if (!tileId) {
      return;
    }
    const rafId = window.requestAnimationFrame(() => {
      const rail = tileRailRef.current;
      const node = tileRefs.current[tileId];
      if (!rail || !node) {
        return;
      }
      const railRect = rail.getBoundingClientRect();
      const nodeRect = node.getBoundingClientRect();
      const nodeLeftInRail = nodeRect.left - railRect.left + rail.scrollLeft;
      const anchorOffset = Math.min(180, Math.round(rail.clientWidth * 0.14));
      const targetLeft = Math.max(0, nodeLeftInRail - anchorOffset);
      smoothScrollHorizontalTo(rail, targetLeft, 340);
    });
    return () => {
      window.cancelAnimationFrame(rafId);
    };
  }, [activeTile?.id, focusZone, miniBarVisible]);

  const findActiveDownload = useCallback(
    (sourceId: string, gameId: string): DownloadView | undefined =>
      downloads.find(
        (dl) =>
          dl.source_id === sourceId &&
          dl.game_id === gameId &&
          (dl.state === "downloading" ||
            dl.state === "queued" ||
            dl.state === "verifying" ||
            dl.state === "installing" ||
            dl.state === "paused")
      ),
    [downloads]
  );

  const activeGameDownload = activeGame
    ? findActiveDownload(activeGame.sourceId, activeGame.gameId)
    : undefined;

  const showHeroStreamBtn = Boolean(
    activeGame && moonlightReady && onStreamGame && !activeGame.revoked
  );

  const allCollections = useMemo(() => {
    const unique = new Set<string>();
    for (const game of installedGames) {
      for (const raw of game.collections ?? []) {
        const trimmed = raw.trim();
        if (trimmed) {
          unique.add(trimmed);
        }
      }
    }
    return Array.from(unique).sort((a, b) => a.localeCompare(b));
  }, [installedGames]);

  const handleToggleCollectionMembership = useCallback(
    async (record: InstalledGameView, collectionName: string) => {
      if (!onUpdateGameCollections || savingCollections) {
        return;
      }
      const clean = collectionName.trim();
      if (!clean) {
        return;
      }
      const current = (record.collections ?? [])
        .map((c) => c.trim())
        .filter(Boolean);
      const exists = current.some(
        (c) => c.toLowerCase() === clean.toLowerCase()
      );
      const next = exists
        ? current.filter((c) => c.toLowerCase() !== clean.toLowerCase())
        : [...current, clean];
      setSavingCollections(true);
      try {
        playFocusTick();
        await onUpdateGameCollections(record, next);
      } finally {
        setSavingCollections(false);
      }
    },
    [onUpdateGameCollections, savingCollections]
  );

  const handleAddNewCollection = useCallback(
    async (record: InstalledGameView) => {
      const clean = newCollectionName.trim();
      if (!clean || !onUpdateGameCollections || savingCollections) {
        return;
      }
      const current = (record.collections ?? [])
        .map((c) => c.trim())
        .filter(Boolean);
      const exists = current.some(
        (c) => c.toLowerCase() === clean.toLowerCase()
      );
      const next = exists ? current : [...current, clean];
      setSavingCollections(true);
      try {
        playConfirmChime();
        await onUpdateGameCollections(record, next);
        setNewCollectionName("");
      } finally {
        setSavingCollections(false);
      }
    },
    [newCollectionName, onUpdateGameCollections, savingCollections]
  );

  const handleTriggerSendLanPeer = useCallback(
    async (record: InstalledGameView, peer: LanPeerView) => {
      if (!onSendToLanPeer || sendingLanPeerId) {
        return;
      }
      setSendingLanPeerId(peer.node_id);
      try {
        await onSendToLanPeer(
          record.source_id,
          record.game_id,
          record.title,
          peer
        );
      } finally {
        setSendingLanPeerId(null);
        setSendLanSubmenuOpen(false);
        setMenuAnchor(null);
      }
    },
    [onSendToLanPeer, sendingLanPeerId]
  );

  const menuItems = useMemo<HomeContextMenuItem[]>(() => {
    if (!activeGame) {
      return [];
    }
    if (activeGame.installedRecord) {
      const record = activeGame.installedRecord;
      const items: HomeContextMenuItem[] = [];
      if (moonlightReady && onStreamGame && !activeGame.revoked) {
        items.push({
          id: "stream",
          label: t("moonlight.streamAction"),
          icon: Cast,
          onSelect: () => {
            onStreamGame(activeGame.gameId, activeGame.title).catch(() => {});
          }
        });
      }
      if (lanPeers.length > 0 && onSendToLanPeer && !activeGame.revoked) {
        if (lanPeers.length === 1) {
          const singlePeer = lanPeers[0];
          items.push({
            id: "send-lan",
            label: `${t("transfer.sendToNearbyPc")} (${singlePeer.display_name})`,
            icon: Send,
            onSelect: () => {
              handleTriggerSendLanPeer(record, singlePeer).catch(() => {});
            }
          });
        } else {
          items.push({
            id: "send-lan",
            label: t("transfer.sendToNearbyPc"),
            icon: Send,
            keepMenuOpen: true,
            submenu: true,
            trailingCount: lanPeers.length,
            onSelect: () => {
              setLanSubmenuFocusIdx(0);
              setSendLanSubmenuOpen(true);
            }
          });
        }
      }
      if (onToggleFavoriteGame) {
        items.push({
          id: "favorite",
          label: record.favorite
            ? t("library.removeFavorite")
            : t("library.addFavorite"),
          icon: Star,
          onSelect: () => {
            onToggleFavoriteGame(record).catch(() => {});
          }
        });
      }
      if (onUpdateGameCollections) {
        const count = (record.collections ?? [])
          .map((c) => c.trim())
          .filter(Boolean).length;
        items.push({
          id: "collections",
          label: t("collections.title"),
          icon: FolderPlus,
          keepMenuOpen: true,
          submenu: true,
          trailingCount: count > 0 ? count : undefined,
          onSelect: () => {
            setCollectionsSubmenuOpen(true);
          }
        });
      }
      items.push(
        {
          id: "properties",
          label: t("menu.properties"),
          icon: Settings2,
          onSelect: () => onOpenProperties(record, "general")
        },
        {
          id: "saves",
          label: t("menu.saves"),
          icon: CloudUpload,
          onSelect: () => onOpenProperties(record, "saves")
        },
        {
          id: "trophies",
          label: t("menu.trophies"),
          icon: Award,
          onSelect: () => onOpenProperties(record, "trophies")
        },
        {
          id: "screenshots",
          label: t("menu.screenshots"),
          icon: Camera,
          onSelect: () => onOpenProperties(record, "screenshots")
        },
        {
          id: "notes",
          label: t("menu.notes"),
          icon: FileText,
          onSelect: () => onOpenProperties(record, "notes")
        },
        {
          id: "mods",
          label: t("menu.mods"),
          icon: Puzzle,
          onSelect: () => onOpenProperties(record, "mods")
        },
        {
          id: "storage",
          label: t("menu.storageAndMove"),
          icon: HardDrive,
          dividerBefore: true,
          onSelect: () => onOpenStorageSettings()
        },
        {
          id: "verify",
          label: t("menu.verifyFiles"),
          icon: CheckCircle2,
          onSelect: () => {
            onVerifyGame(record).catch(() => {});
          }
        },
        {
          id: "trust",
          label: t("menu.trustAndSecurity"),
          icon: ShieldCheck,
          onSelect: () => {
            onOpenTrustDetail(activeGame.sourceId, activeGame.gameId).catch(() => {});
          }
        },
        {
          id: "uninstall",
          label: t("menu.uninstall"),
          icon: Trash2,
          danger: true,
          dividerBefore: true,
          onSelect: () => {
            onUninstallGame(activeGame.sourceId, activeGame.gameId).catch(() => {});
          }
        }
      );
      return items;
    }

    const items: HomeContextMenuItem[] = [];
    if (moonlightReady && onStreamGame && !activeGame.revoked) {
      items.push({
        id: "stream",
        label: t("moonlight.streamAction"),
        icon: Cast,
        onSelect: () => {
          onStreamGame(activeGame.gameId, activeGame.title).catch(() => {});
        }
      });
    }
    items.push({
      id: "trust",
      label: t("menu.trustAndSecurity"),
      icon: ShieldCheck,
      onSelect: () => {
        onOpenTrustDetail(activeGame.sourceId, activeGame.gameId).catch(() => {});
      }
    });
    if (!activeGame.revoked && activeGameDownload) {
      if (activeGameDownload.state !== "installing") {
        items.push({
          id: "transfer-toggle",
          label:
            activeGameDownload.state === "paused"
              ? t("menu.resumeDownload")
              : t("menu.pauseDownload"),
          icon: activeGameDownload.state === "paused" ? Play : Pause,
          onSelect: () => {
            if (activeGameDownload.state === "paused") {
              onResumeDownload(activeGameDownload.download_id).catch(() => {});
            } else {
              onPauseDownload(activeGameDownload.download_id).catch(() => {});
            }
          }
        });
      }
    } else if (!activeGame.revoked) {
      items.push({
        id: "download",
        label: t("home.download"),
        icon: ArrowDownToLine,
        onSelect: () => {
          onDownloadGame(activeGame).catch(() => {});
        }
      });
    }
    return items;
  }, [
    lang,
    activeGame,
    activeGameDownload,
    onOpenProperties,
    onOpenStorageSettings,
    onVerifyGame,
    onOpenTrustDetail,
    onUninstallGame,
    onToggleFavoriteGame,
    onUpdateGameCollections,
    onResumeDownload,
    onPauseDownload,
    onDownloadGame,
    moonlightReady,
    onStreamGame,
    lanPeers,
    onSendToLanPeer,
    handleTriggerSendLanPeer
  ]);

  useEffect(() => {
    if (menuOpen) {
      setMenuFocusIdx(0);
    } else {
      setCollectionsSubmenuOpen(false);
      setSendLanSubmenuOpen(false);
      setLanSubmenuFocusIdx(0);
      setNewCollectionName("");
    }
  }, [menuOpen]);

  useEffect(() => {
    if (!menuOpen) {
      return;
    }
    const node = menuItemRefs.current[menuFocusIdx];
    if (node) {
      node.scrollIntoView({ block: "nearest" });
    }
  }, [menuOpen, menuFocusIdx]);

  const menuActionsRef = useRef<{
    onUp: () => void;
    onDown: () => void;
    onConfirm: () => void;
  }>({
    onUp: () => {},
    onDown: () => {},
    onConfirm: () => {}
  });
  menuActionsRef.current = {
    onUp: () => {
      if (sendLanSubmenuOpen) {
        setLanSubmenuFocusIdx((prev) => {
          const next = Math.max(0, prev - 1);
          if (next !== prev) {
            playFocusTick();
          }
          return next;
        });
        return;
      }
      setMenuFocusIdx((prev) => {
        const next = Math.max(0, prev - 1);
        if (next !== prev) {
          playFocusTick();
        }
        return next;
      });
    },
    onDown: () => {
      if (sendLanSubmenuOpen) {
        setLanSubmenuFocusIdx((prev) => {
          const next = Math.min(Math.max(0, lanPeers.length - 1), prev + 1);
          if (next !== prev) {
            playFocusTick();
          }
          return next;
        });
        return;
      }
      setMenuFocusIdx((prev) => {
        const next = Math.min(Math.max(0, menuItems.length - 1), prev + 1);
        if (next !== prev) {
          playFocusTick();
        }
        return next;
      });
    },
    onConfirm: () => {
      if (sendLanSubmenuOpen) {
        const peer = lanPeers[lanSubmenuFocusIdx];
        if (peer && activeGame?.installedRecord) {
          playConfirmChime();
          handleTriggerSendLanPeer(activeGame.installedRecord, peer).catch(
            () => {}
          );
        }
        return;
      }
      const target = menuItems[menuFocusIdx];
      if (target) {
        playConfirmChime();
        if (!target.keepMenuOpen) {
          setMenuAnchor(null);
        }
        target.onSelect();
      }
    }
  };

  useEffect(() => {
    if (!menuOpen) {
      return;
    }
    onRegisterLocalOverlay({
      dismiss: () => {
        playBackTick();
        if (collectionsSubmenuOpen) {
          setCollectionsSubmenuOpen(false);
        } else if (sendLanSubmenuOpen) {
          setSendLanSubmenuOpen(false);
        } else {
          setMenuAnchor(null);
        }
      },
      onUp: () => {
        if (!collectionsSubmenuOpen) {
          menuActionsRef.current.onUp();
        }
      },
      onDown: () => {
        if (!collectionsSubmenuOpen) {
          menuActionsRef.current.onDown();
        }
      },
      onConfirm: () => {
        if (!collectionsSubmenuOpen) {
          menuActionsRef.current.onConfirm();
        }
      }
    });
    const handleOutsideClick = (event: MouseEvent) => {
      const activeContainer =
        menuAnchor === "mini"
          ? miniMenuContainerRef.current
          : heroMenuContainerRef.current;
      if (activeContainer && !activeContainer.contains(event.target as Node)) {
        playBackTick();
        setMenuAnchor(null);
      }
    };
    const handleMenuKey = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      const inInput =
        target !== null &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.isContentEditable);

      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        playBackTick();
        if (collectionsSubmenuOpen) {
          setCollectionsSubmenuOpen(false);
        } else if (sendLanSubmenuOpen) {
          setSendLanSubmenuOpen(false);
        } else {
          setMenuAnchor(null);
        }
        return;
      }

      if (collectionsSubmenuOpen) {
        if (inInput) {
          return;
        }
        if (event.key === "ArrowLeft") {
          event.preventDefault();
          event.stopPropagation();
          playBackTick();
          setCollectionsSubmenuOpen(false);
        }
        return;
      }

      if (sendLanSubmenuOpen && event.key === "ArrowLeft") {
        event.preventDefault();
        event.stopPropagation();
        playBackTick();
        setSendLanSubmenuOpen(false);
        return;
      }

      if (event.key === "ArrowUp") {
        event.preventDefault();
        event.stopPropagation();
        menuActionsRef.current.onUp();
      } else if (event.key === "ArrowDown") {
        event.preventDefault();
        event.stopPropagation();
        menuActionsRef.current.onDown();
      } else if (event.key === "Enter") {
        event.preventDefault();
        event.stopPropagation();
        menuActionsRef.current.onConfirm();
      } else if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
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
  }, [
    menuOpen,
    menuAnchor,
    collectionsSubmenuOpen,
    sendLanSubmenuOpen,
    onRegisterLocalOverlay
  ]);

  const activateTile = useCallback(
    (tile: HomeTile) => {
      if (tile.kind === "store") {
        playConfirmChime();
        onOpenStore();
        return;
      }
      if (tile.kind === "welcome") {
        playFocusTick();
        onSetFocusZone("welcome");
        return;
      }
      if (tile.kind === "library") {
        playConfirmChime();
        onOpenAllGames();
        return;
      }
      const game = tile.game;
      if (game.revoked) {
        return;
      }
      const activeDl = findActiveDownload(game.sourceId, game.gameId);
      if (activeDl) {
        if (activeDl.state === "installing") {
          return;
        }
        playConfirmChime();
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
        playConfirmChime();
        onDownloadGame(game).catch(() => {});
      }
    },
    [
      findActiveDownload,
      onOpenStore,
      onSetFocusZone,
      onOpenAllGames,
      onResumeDownload,
      onPauseDownload,
      onLaunchGame,
      onDownloadGame
    ]
  );

  const maxActionIdx = useMemo(() => {
    if (!activeTile) {
      return 0;
    }
    if (activeTile.kind === "game") {
      return showHeroStreamBtn ? 2 : 1;
    }
    if (activeTile.kind === "store") {
      return sources.length > 0 && !quickConnectOpen ? 1 : 0;
    }
    return 0;
  }, [activeTile, showHeroStreamBtn, sources.length, quickConnectOpen]);

  useEffect(() => {
    setActionFocusIdx((prev) => Math.min(prev, maxActionIdx));
  }, [maxActionIdx]);

  const executeQuickConnect = useCallback(async () => {
    if (!connectInput.trim()) {
      connectInputRef.current?.focus();
      return;
    }
    setConnecting(true);
    try {
      await connectSmartSource(connectInput, {
        onAddIroh,
        onAddHttps,
        onAddDht,
        onImportJson,
        onAddBulkUrls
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
  }, [connectInput, onAddIroh, onAddHttps, onAddDht, onImportJson, onAddBulkUrls, onNotify]);

  const homeNavHandlersRef = useRef<NavigationHandlers>({});
  homeNavHandlersRef.current = {
    onLeft: () => {
      if (focusZone === "hub" && activeGame) {
        hubNavRef.current?.onLeft?.();
        return;
      }
      if (focusZone === "welcome" && isWelcomeActive) {
        welcomeNavRef.current?.onLeft?.();
        return;
      }
      if (focusZone === "actions") {
        setActionFocusIdx((prev) => {
          const next = Math.max(0, prev - 1);
          if (next !== prev) {
            playFocusTick();
          }
          return next;
        });
        return;
      }
      if (focusZone === "rail") {
        const prevIndex = Math.max(0, selectedIndex - 1);
        const prevTile = tiles[prevIndex];
        if (prevTile && prevTile.id !== selectedTileId) {
          playFocusTick();
          onSelectTileId(prevTile.id);
        }
      }
    },
    onRight: () => {
      if (focusZone === "hub" && activeGame) {
        hubNavRef.current?.onRight?.();
        return;
      }
      if (focusZone === "welcome" && isWelcomeActive) {
        welcomeNavRef.current?.onRight?.();
        return;
      }
      if (focusZone === "actions") {
        setActionFocusIdx((prev) => {
          const next = Math.min(maxActionIdx, prev + 1);
          if (next !== prev) {
            playFocusTick();
          }
          return next;
        });
        return;
      }
      if (focusZone === "rail") {
        const nextIndex = Math.min(tiles.length - 1, selectedIndex + 1);
        const nextTile = tiles[nextIndex];
        if (nextTile && nextTile.id !== selectedTileId) {
          playFocusTick();
          onSelectTileId(nextTile.id);
        }
      }
    },
    onUp: () => {
      if (focusZone === "hub" && activeGame) {
        hubNavRef.current?.onUp?.();
        return;
      }
      if (focusZone === "welcome" && isWelcomeActive) {
        welcomeNavRef.current?.onUp?.();
        return;
      }
      if (focusZone === "actions") {
        playFocusTick();
        if (hubScrollRef.current && hubScrollRef.current.scrollTop > 0) {
          smoothScrollContainerTo(hubScrollRef.current, 0, 360);
        }
        onSetFocusZone("rail");
        return;
      }
      if (focusZone === "rail") {
        playFocusTick();
        onEnterTopBar();
      }
    },
    onDown: () => {
      if (focusZone === "hub" && activeGame) {
        hubNavRef.current?.onDown?.();
        return;
      }
      if (focusZone === "welcome" && isWelcomeActive) {
        welcomeNavRef.current?.onDown?.();
        return;
      }
      if (focusZone === "rail") {
        if (activeTile?.kind === "welcome") {
          playFocusTick();
          onSetFocusZone("welcome");
        } else if (activeTile) {
          playFocusTick();
          setActionFocusIdx(0);
          if (hubScrollRef.current && hubScrollRef.current.scrollTop > 0) {
            smoothScrollContainerTo(hubScrollRef.current, 0, 320);
          }
          onSetFocusZone("actions");
        }
        return;
      }
      if (focusZone === "actions" && activeGame && !menuOpen) {
        playFocusTick();
        setActiveVisualRow(0);
        onSetFocusZone("hub");
      }
    },
    onConfirm: () => {
      if (focusZone === "hub" && activeGame) {
        hubNavRef.current?.onConfirm?.();
        return;
      }
      if (focusZone === "welcome" && isWelcomeActive) {
        welcomeNavRef.current?.onConfirm?.();
        return;
      }
      if (focusZone === "rail" && activeTile && !menuOpen) {
        activateTile(activeTile);
        return;
      }
      if (focusZone === "actions" && activeTile && !menuOpen) {
        if (activeTile.kind === "game") {
          if (actionFocusIdx === 0) {
            activateTile(activeTile);
          } else if (showHeroStreamBtn && actionFocusIdx === 1 && onStreamGame) {
            playConfirmChime();
            onStreamGame(activeTile.game.gameId, activeTile.game.title).catch(() => {});
          } else {
            playConfirmChime();
            setMenuAnchor("hero");
          }
        } else if (activeTile.kind === "store") {
          if (sources.length === 0 || quickConnectOpen) {
            executeQuickConnect();
          } else if (actionFocusIdx === 0) {
            playConfirmChime();
            onOpenStore();
          } else {
            playConfirmChime();
            setQuickConnectOpen(true);
          }
        } else if (activeTile.kind === "library") {
          playConfirmChime();
          onOpenAllGames();
        }
      }
    },
    onBack: () => {
      if (focusZone === "hub" && activeGame) {
        hubNavRef.current?.onBack?.();
        return;
      }
      if (activeGame && hubScrollRef.current && hubScrollRef.current.scrollTop > 20) {
        scrollCanvasToTop("actions", true);
        return;
      }
      if (focusZone === "welcome" && isWelcomeActive) {
        welcomeNavRef.current?.onBack?.();
        return;
      }
      if (focusZone === "actions") {
        playBackTick();
        onSetFocusZone("rail");
      }
    }
  };

  useEffect(() => {
    onRegisterHomeNav({
      onLeft: () => homeNavHandlersRef.current.onLeft?.(),
      onRight: () => homeNavHandlersRef.current.onRight?.(),
      onUp: () => homeNavHandlersRef.current.onUp?.(),
      onDown: () => homeNavHandlersRef.current.onDown?.(),
      onConfirm: () => homeNavHandlersRef.current.onConfirm?.(),
      onBack: () => homeNavHandlersRef.current.onBack?.()
    });
    return () => {
      onRegisterHomeNav(null);
    };
  }, [onRegisterHomeNav]);

  useEffect(() => {
    if (!keyboardEnabled || focusZone === "topbar") {
      return;
    }
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented) {
        return;
      }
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

      if (event.key === "ArrowLeft") {
        event.preventDefault();
        homeNavHandlersRef.current.onLeft?.();
      } else if (event.key === "ArrowRight") {
        event.preventDefault();
        homeNavHandlersRef.current.onRight?.();
      } else if (event.key === "ArrowUp") {
        event.preventDefault();
        homeNavHandlersRef.current.onUp?.();
      } else if (event.key === "ArrowDown") {
        event.preventDefault();
        homeNavHandlersRef.current.onDown?.();
      } else if (event.key === "Enter") {
        event.preventDefault();
        homeNavHandlersRef.current.onConfirm?.();
      } else if (event.key === "Escape") {
        const isScrolled =
          activeGame !== null &&
          hubScrollRef.current !== null &&
          hubScrollRef.current.scrollTop > 20;
        if (
          focusZone === "actions" ||
          focusZone === "welcome" ||
          focusZone === "hub" ||
          isScrolled
        ) {
          event.preventDefault();
          homeNavHandlersRef.current.onBack?.();
        }
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [keyboardEnabled, focusZone, activeGame, hubScrollRef]);

  const handleQuickConnect = async (event: React.FormEvent) => {
    event.preventDefault();
    await executeQuickConnect();
  };

  const heroTrophiesTotal = activeGame?.installedRecord?.trophies_total ?? 0;
  const heroTrophiesUnlocked = activeGame?.installedRecord?.trophies_unlocked ?? 0;
  const heroTrophiesPercent =
    heroTrophiesTotal > 0
      ? Math.round((heroTrophiesUnlocked / heroTrophiesTotal) * 100)
      : 0;

  const renderContextMenu = (extraClass = "") => {
    if (!activeGame) {
      return null;
    }
    return (
      <div className={`ps-context-menu ${extraClass}`} role="menu">
        {collectionsSubmenuOpen && activeGame.installedRecord ? (
          <div className="ps-context-collections">
            <button
              type="button"
              className="ps-context-item ps-context-back-item"
              onClick={() => {
                playBackTick();
                setCollectionsSubmenuOpen(false);
              }}
            >
              <ChevronLeft size={15} strokeWidth={1.8} />
              <span>{t("collections.title")}</span>
            </button>
            <div className="ps-context-divider" />
            {allCollections.length === 0 ? (
              <div className="ps-context-collections-empty">
                {t("collections.emptyExisting")}
              </div>
            ) : (
              <div className="ps-context-collections-list">
                {allCollections.map((name) => {
                  const member = (
                    activeGame.installedRecord?.collections ?? []
                  ).some(
                    (c) => c.trim().toLowerCase() === name.toLowerCase()
                  );
                  return (
                    <button
                      key={name}
                      type="button"
                      role="menuitemcheckbox"
                      aria-checked={member}
                      disabled={savingCollections}
                      className={`ps-context-item ps-context-collection-row ${member ? "active" : ""}`}
                      onClick={() => {
                        if (activeGame.installedRecord) {
                          handleToggleCollectionMembership(
                            activeGame.installedRecord,
                            name
                          ).catch(() => {});
                        }
                      }}
                    >
                      <span
                        className={`ps-repack-check ${member ? "checked" : ""}`}
                        aria-hidden="true"
                      >
                        {member && <Check size={11} strokeWidth={2.4} />}
                      </span>
                      <span className="ps-context-collection-name">{name}</span>
                    </button>
                  );
                })}
              </div>
            )}
            <div className="ps-context-divider" />
            <form
              className="ps-context-collection-form"
              onSubmit={(event) => {
                event.preventDefault();
                if (activeGame.installedRecord) {
                  handleAddNewCollection(activeGame.installedRecord).catch(
                    () => {}
                  );
                }
              }}
            >
              <input
                className="ps-context-collection-input"
                value={newCollectionName}
                onChange={(event) => setNewCollectionName(event.target.value)}
                placeholder={t("collections.newPlaceholder")}
                aria-label={t("collections.newPlaceholder")}
                disabled={savingCollections}
                autoFocus
              />
              <button
                type="submit"
                className="ps-context-collection-add"
                disabled={savingCollections || !newCollectionName.trim()}
                aria-label={t("common.add")}
              >
                <Plus size={14} strokeWidth={2} />
              </button>
            </form>
          </div>
        ) : sendLanSubmenuOpen && activeGame.installedRecord ? (
          <div className="ps-context-collections">
            <button
              type="button"
              className="ps-context-item ps-context-back-item"
              onClick={() => {
                playBackTick();
                setSendLanSubmenuOpen(false);
              }}
            >
              <ChevronLeft size={15} strokeWidth={1.8} />
              <span>{t("transfer.sendToNearbyPc")}</span>
            </button>
            <div className="ps-context-divider" />
            <div className="ps-context-collections-list">
              {lanPeers.map((peer, idx) => {
                const isSending = sendingLanPeerId === peer.node_id;
                return (
                  <button
                    key={peer.node_id}
                    type="button"
                    role="menuitem"
                    disabled={sendingLanPeerId !== null}
                    className={`ps-context-item ps-context-lan-peer-row ${lanSubmenuFocusIdx === idx ? "focused" : ""}`}
                    onMouseEnter={() => setLanSubmenuFocusIdx(idx)}
                    onClick={() => {
                      if (activeGame.installedRecord) {
                        playConfirmChime();
                        handleTriggerSendLanPeer(
                          activeGame.installedRecord,
                          peer
                        ).catch(() => {});
                      }
                    }}
                  >
                    <Wifi size={15} strokeWidth={1.8} />
                    <span className="ps-context-lan-peer-meta">
                      <span className="ps-context-lan-peer-name">
                        {isSending ? t("transfer.sending") : peer.display_name}
                      </span>
                      <span className="ps-context-lan-peer-sub">
                        {peer.device_os}
                      </span>
                    </span>
                  </button>
                );
              })}
            </div>
          </div>
        ) : (
          menuItems.map((item, idx) => {
            const Icon = item.icon;
            return (
              <div key={item.id}>
                {item.dividerBefore && <div className="ps-context-divider" />}
                <button
                  ref={(el) => {
                    menuItemRefs.current[idx] = el;
                  }}
                  type="button"
                  role="menuitem"
                  className={`ps-context-item ${item.danger ? "danger" : ""} ${menuFocusIdx === idx ? "focused" : ""}`}
                  onMouseEnter={() => setMenuFocusIdx(idx)}
                  onClick={() => {
                    if (!item.keepMenuOpen) {
                      setMenuAnchor(null);
                    }
                    item.onSelect();
                  }}
                >
                  <Icon size={16} strokeWidth={1.7} />
                  <span style={{ flex: 1 }}>{item.label}</span>
                  {item.trailingCount !== undefined && (
                    <span className="ps-context-count-pill">
                      {item.trailingCount}
                    </span>
                  )}
                  {item.submenu && (
                    <ChevronRight
                      size={14}
                      strokeWidth={1.8}
                      style={{ opacity: 0.6 }}
                    />
                  )}
                </button>
              </div>
            );
          })
        )}
      </div>
    );
  };

  const renderTileRail = () => (
    <div className="ps-rail-wrap">
      <div
        ref={tileRailRef}
        className="ps-tile-rail"
        role="listbox"
        aria-label="Game strip"
        onWheel={() => cancelSmoothHorizontalScroll(tileRailRef.current)}
        onPointerDown={() => cancelSmoothHorizontalScroll(tileRailRef.current)}
      >
        {tiles.map((tile) => {
          const isSelected = tile.id === activeTile?.id;
          const isRailFocused = isSelected && focusZone === "rail";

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
                  className={`ps-tile ${isSelected ? "selected" : ""} ${isRailFocused ? "rail-focused" : ""}`}
                  onClick={() => {
                    onSetFocusZone("rail");
                    if (isSelected) {
                      playConfirmChime();
                      onOpenStore();
                    } else {
                      playFocusTick();
                      onSelectTileId(tile.id);
                    }
                  }}
                >
                  <div className="ps-tile-system">
                    <ShoppingBag size={isSelected ? 40 : 32} strokeWidth={1.6} />
                  </div>
                </button>
                {isSelected && <span className="ps-tile-caption">{t("home.store")}</span>}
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
                  className={`ps-tile ${isSelected ? "selected" : ""} ${isRailFocused ? "rail-focused" : ""}`}
                  onClick={() => {
                    onSetFocusZone("rail");
                    if (!isSelected) {
                      playFocusTick();
                    }
                    onSelectTileId(tile.id);
                  }}
                >
                  <div className="ps-tile-system">
                    <Compass size={isSelected ? 40 : 32} strokeWidth={1.6} />
                  </div>
                </button>
                {isSelected && <span className="ps-tile-caption">{t("home.welcome")}</span>}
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
                  className={`ps-tile ${isSelected ? "selected" : ""} ${isRailFocused ? "rail-focused" : ""}`}
                  onClick={() => {
                    onSetFocusZone("rail");
                    if (isSelected) {
                      playConfirmChime();
                      onOpenAllGames();
                    } else {
                      playFocusTick();
                      onSelectTileId(tile.id);
                    }
                  }}
                >
                  <div className="ps-tile-system">
                    <LayoutGrid size={isSelected ? 38 : 30} strokeWidth={1.6} />
                  </div>
                </button>
                {isSelected && <span className="ps-tile-caption">{t("home.library")}</span>}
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
                className={`ps-tile ${isSelected ? "selected" : ""} ${isRailFocused ? "rail-focused" : ""}`}
                onClick={() => {
                  onSetFocusZone("rail");
                  if (isSelected) {
                    activateTile(tile);
                  } else {
                    playFocusTick();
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
  );

  if (activeGame) {
    const activeGameGrad = getCoverGradient(activeGame.title);
    const activeUpdateNotice =
      gameUpdates.find(
        (item) =>
          (item.source_id === activeGame.sourceId &&
            item.game_id === activeGame.gameId) ||
          item.title.trim().toLowerCase() ===
            activeGame.title.trim().toLowerCase()
      ) ?? null;

    const moreActionIdx = showHeroStreamBtn ? 2 : 1;

    return (
      <section
        ref={homeSectionRef}
        className={`ps-home ps-home-game-mode ${miniBarVisible ? "mini-bar-visible" : ""}`}
        aria-label="Games Home"
      >
        {miniBarVisible && (
        <div
          className="ps-hub-mini-bar visible"
        >
          <div className="ps-hub-sticky-left">
            <div className="ps-hub-cover-thumb">
              <SafeImage
                src={activeGame.coverUrl}
                alt={activeGame.title}
                className="ps-tile-art"
                fallback={
                  <div
                    className="ps-tile-monogram"
                    style={{ background: activeGameGrad.background, fontSize: 15 }}
                  >
                    {activeGameGrad.monogram}
                  </div>
                }
              />
            </div>
            <span className="ps-hub-sticky-title">{activeGame.title}</span>
          </div>

          <div className="ps-hub-sticky-right" ref={miniMenuContainerRef}>
            {activeGame.revoked ? (
              <button
                type="button"
                tabIndex={miniBarVisible ? 0 : -1}
                className="ps-cta-unavailable ps-hub-cta"
                disabled
              >
                {t("home.unavailable")}
              </button>
            ) : activeGameDownload ? (
              <button
                type="button"
                tabIndex={miniBarVisible ? 0 : -1}
                disabled={activeGameDownload.state === "installing"}
                className={`ps-cta-progress ps-hub-cta ${
                  activeGameDownload.state === "installing" ? "ps-cta-installing" : ""
                }`}
                onClick={() => {
                  if (activeGameDownload.state === "installing") {
                    return;
                  }
                  if (activeGameDownload.state === "paused") {
                    onResumeDownload(activeGameDownload.download_id);
                  } else {
                    onPauseDownload(activeGameDownload.download_id);
                  }
                }}
              >
                <span
                  className={`ps-cta-progress-fill ${
                    activeGameDownload.state === "installing" ? "ps-progress-installing" : ""
                  }`}
                  style={{
                    width:
                      activeGameDownload.state === "installing"
                        ? "100%"
                        : `${Math.min(100, Math.max(0, activeGameDownload.progress_percent))}%`
                  }}
                />
                <span className="ps-cta-progress-content">
                  {activeGameDownload.state === "installing" ? (
                    <Loader2 size={14} className="ps-spin" />
                  ) : activeGameDownload.state === "paused" ? (
                    <Play size={14} />
                  ) : (
                    <Pause size={14} />
                  )}
                  <span>
                    {activeGameDownload.state === "installing"
                      ? t("sheet.installing")
                      : activeGameDownload.state === "paused"
                      ? `${t("home.paused")} ${Math.round(activeGameDownload.progress_percent)}%`
                      : `${Math.round(activeGameDownload.progress_percent)}%`}
                  </span>
                </span>
              </button>
            ) : activeGame.installed ? (
              <button
                type="button"
                tabIndex={miniBarVisible ? 0 : -1}
                className="ps-cta-primary ps-hub-cta"
                onClick={() => onLaunchGame(activeGame.sourceId, activeGame.gameId)}
              >
                {t("home.play")}
              </button>
            ) : (
              <button
                type="button"
                tabIndex={miniBarVisible ? 0 : -1}
                className="ps-cta-primary ps-hub-cta"
                onClick={() => onDownloadGame(activeGame)}
              >
                {t("home.download")}
              </button>
            )}

            {showHeroStreamBtn && onStreamGame && (
              <button
                type="button"
                tabIndex={miniBarVisible ? 0 : -1}
                className="ps-hub-back-pill ps-hub-stream-pill"
                onClick={() => {
                  onStreamGame(activeGame.gameId, activeGame.title).catch(() => {});
                }}
                title={t("moonlight.streamBtn")}
                aria-label={`${t("moonlight.streamAction")} ${activeGame.title}`}
              >
                <Cast size={15} strokeWidth={1.8} />
                <span>{t("moonlight.streamAction")}</span>
              </button>
            )}

            <button
              type="button"
              tabIndex={miniBarVisible ? 0 : -1}
              className="ps-circle-btn ps-hub-circle"
              onClick={() =>
                setMenuAnchor((prev) => (prev === "mini" ? null : "mini"))
              }
              aria-label={t("home.moreOptions")}
              aria-expanded={menuAnchor === "mini"}
            >
              <MoreHorizontal size={18} strokeWidth={1.8} />
            </button>

            <button
              type="button"
              tabIndex={miniBarVisible ? 0 : -1}
              className="ps-hub-back-pill"
              onClick={() => scrollCanvasToTop("actions", true)}
              aria-label={t("hub.backToTop")}
              title={t("hub.backToTop")}
            >
              <ChevronUp size={15} strokeWidth={1.8} />
              <span>{t("hub.backToTop")}</span>
            </button>

            {menuAnchor === "mini" && renderContextMenu("ps-hub-context-menu")}
          </div>
        </div>
        )}

        <div
          ref={hubScrollRef}
          className="ps-home-canvas"
          onScroll={handleCanvasScroll}
          onWheel={() => cancelSmoothScroll(hubScrollRef.current)}
          onPointerDown={() => cancelSmoothScroll(hubScrollRef.current)}
        >
          <div className="ps-home-hero-band">
            {renderTileRail()}

            <div className="ps-home-lower ps-home-hero-lower">
              <div className="ps-home-hero-row">
                <div className="ps-hero-anchor">
                  <h1 className="ps-hero-title">{activeGame.title}</h1>
                  <div className="ps-hero-actions" ref={heroMenuContainerRef}>
                    {activeGame.revoked ? (
                      <button
                        type="button"
                        className={`ps-cta-unavailable ${focusZone === "actions" && actionFocusIdx === 0 ? "focused" : ""}`}
                        disabled
                      >
                        {t("home.unavailable")}
                      </button>
                    ) : activeGameDownload ? (
                      <button
                        type="button"
                        disabled={activeGameDownload.state === "installing"}
                        className={`ps-cta-progress ${
                          activeGameDownload.state === "installing" ? "ps-cta-installing" : ""
                        } ${focusZone === "actions" && actionFocusIdx === 0 ? "focused" : ""}`}
                        onMouseEnter={() => {
                          if (focusZone === "actions") {
                            setActionFocusIdx(0);
                          }
                        }}
                        onClick={() => {
                          if (activeGameDownload.state === "installing") {
                            return;
                          }
                          if (activeGameDownload.state === "paused") {
                            onResumeDownload(activeGameDownload.download_id);
                          } else {
                            onPauseDownload(activeGameDownload.download_id);
                          }
                        }}
                      >
                        <span
                          className={`ps-cta-progress-fill ${
                            activeGameDownload.state === "installing" ? "ps-progress-installing" : ""
                          }`}
                          style={{
                            width:
                              activeGameDownload.state === "installing"
                                ? "100%"
                                : `${Math.min(100, Math.max(0, activeGameDownload.progress_percent))}%`
                          }}
                        />
                        <span className="ps-cta-progress-content">
                          {activeGameDownload.state === "installing" ? (
                            <Loader2 size={16} className="ps-spin" />
                          ) : activeGameDownload.state === "paused" ? (
                            <Play size={16} />
                          ) : (
                            <Pause size={16} />
                          )}
                          <span>
                            {activeGameDownload.state === "installing"
                              ? t("sheet.installing")
                              : activeGameDownload.state === "paused"
                              ? `${t("home.paused")} ${Math.round(activeGameDownload.progress_percent)}%`
                              : `${t("home.downloading")} ${Math.round(activeGameDownload.progress_percent)}%`}
                          </span>
                        </span>
                      </button>
                    ) : activeGame.installed ? (
                      <button
                        type="button"
                        className={`ps-cta-primary ${focusZone === "actions" && actionFocusIdx === 0 ? "focused" : ""}`}
                        onMouseEnter={() => {
                          if (focusZone === "actions") {
                            setActionFocusIdx(0);
                          }
                        }}
                        onClick={() => onLaunchGame(activeGame.sourceId, activeGame.gameId)}
                      >
                        {t("home.play")}
                      </button>
                    ) : (
                      <button
                        type="button"
                        className={`ps-cta-primary ${focusZone === "actions" && actionFocusIdx === 0 ? "focused" : ""}`}
                        onMouseEnter={() => {
                          if (focusZone === "actions") {
                            setActionFocusIdx(0);
                          }
                        }}
                        onClick={() => onDownloadGame(activeGame)}
                      >
                        {t("home.download")}
                      </button>
                    )}

                    {showHeroStreamBtn && onStreamGame && (
                      <button
                        type="button"
                        className={`ps-cta-secondary ${focusZone === "actions" && actionFocusIdx === 1 ? "focused" : ""}`}
                        onMouseEnter={() => {
                          if (focusZone === "actions") {
                            setActionFocusIdx(1);
                          }
                        }}
                        onClick={() => {
                          onStreamGame(activeGame.gameId, activeGame.title).catch(() => {});
                        }}
                        title={t("moonlight.streamBtn")}
                        aria-label={`${t("moonlight.streamAction")} ${activeGame.title}`}
                      >
                        <Cast size={17} strokeWidth={1.8} />
                        <span>{t("moonlight.streamAction")}</span>
                      </button>
                    )}

                    <button
                      type="button"
                      className={`ps-circle-btn ${focusZone === "actions" && actionFocusIdx === moreActionIdx ? "focused" : ""}`}
                      onMouseEnter={() => {
                        if (focusZone === "actions") {
                          setActionFocusIdx(moreActionIdx);
                        }
                      }}
                      onClick={() =>
                        setMenuAnchor((prev) => (prev === "hero" ? null : "hero"))
                      }
                      aria-label={t("home.moreOptions")}
                      aria-expanded={menuAnchor === "hero"}
                    >
                      <MoreHorizontal size={20} strokeWidth={1.8} />
                    </button>

                    {menuAnchor === "hero" && renderContextMenu()}
                  </div>
                </div>

                {activeGame.installed && (
                  <div className="ps-hero-stats-hud" aria-label="Game stats">
                    <div className="ps-hero-stat-block">
                      <span className="ps-hero-stat-label">{t("home.played")}</span>
                      <span className="ps-hero-stat-value">
                        {formatHubPlaytime(activeGame.playtimeSeconds, lang)}
                      </span>
                    </div>
                    {heroTrophiesTotal > 0 && (
                      <div className="ps-hero-stat-block">
                        <span className="ps-hero-stat-label">{t("home.trophies")}</span>
                        <div className="ps-hero-stat-trophy-row">
                          <span className="ps-hero-stat-value">
                            {heroTrophiesPercent}%
                          </span>
                          <span className="ps-hero-stat-trophy-count">
                            <Award size={17} strokeWidth={1.6} />
                            <span>
                              {heroTrophiesUnlocked} / {heroTrophiesTotal}
                            </span>
                          </span>
                        </div>
                      </div>
                    )}
                  </div>
                )}
              </div>
            </div>
          </div>

          <GameHubSection
            game={activeGame}
            isFocused={focusZone === "hub"}
            suspended={!keyboardEnabled}
            activeVisualRow={activeVisualRow}
            hubScrolled={hubScrolled}
            updateNotice={activeUpdateNotice}
            social={social}
            pinnedNotesGameId={pinnedNotesGameId}
            hubRefreshVersion={hubRefreshVersion}
            canvasRef={hubScrollRef}
            lang={lang}
            onRegisterLocalOverlay={onRegisterLocalOverlay}
            onRegisterHubNav={registerHubNav}
            onFocusRowChange={setActiveVisualRow}
            onExitToHero={() => scrollCanvasToTop("actions", true)}
            onViewUpdateInStore={onOpenStoreForTitle}
            onStartGameUpdate={onStartGameUpdate}
            onOpenProperties={onOpenProperties}
            onOpenFriends={onOpenFriends}
            onOpenTrophiesShowcase={onOpenTrophiesShowcase}
            onVerifyGame={onVerifyGame}
            onOpenTrustDetail={onOpenTrustDetail}
            onTogglePinNotes={onTogglePinNotes}
            onNotesSaved={onNotesSaved}
            onNotify={onNotify}
          />
        </div>
      </section>
    );
  }

  return (
    <section
      ref={homeSectionRef}
      className={`ps-home ${isWelcomeActive ? "welcome-active" : ""}`}
      aria-label="Games Home"
    >
      <div className="ps-home-hero-stage">
        {renderTileRail()}

        {isWelcomeActive && (
          <WelcomeHubPanel
            isFocused={focusZone === "welcome"}
            onExitToRail={() => onSetFocusZone("rail")}
            onRegisterWelcomeNav={registerWelcomeNav}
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
            customWallpaper={customWelcomeWallpaper}
            refreshVersion={hubRefreshVersion}
            lang={lang}
            onBackdropChange={onWelcomeBackdropChange}
            onCustomWallpaperChange={onCustomWelcomeWallpaperChange}
            onRegisterLocalOverlay={onRegisterLocalOverlay}
            onOpenStorageSettings={onOpenStorageSettings}
            onOpenFriends={onOpenFriends}
            onOpenTrophiesShowcase={onOpenTrophiesShowcase}
            onOpenMediaGallery={onOpenMediaGallery}
            onOpenDownloads={onOpenDownloads}
            onOpenStore={onOpenStore}
            onSelectGame={(game) => {
              playConfirmChime();
              onSetHubExpanded(false);
              onSelectTileId(getGameKey(game.source_id, game.game_id));
              onSetFocusZone("rail");
            }}
            onOpenProperties={onOpenProperties}
            onAddIroh={onAddIroh}
            onAddHttps={onAddHttps}
            onAddDht={onAddDht}
            onImportJson={onImportJson}
            onAddBulkUrls={onAddBulkUrls}
            onNotify={onNotify}
          />
        )}

        {!isWelcomeActive && (
          <div className="ps-home-lower">
            <div className="ps-home-hero-row">
              <div className="ps-hero-anchor">
                {activeTile?.kind === "store" && (
                  <>
                    <h1 className="ps-hero-title">{t("home.store")}</h1>
                    {sources.length === 0 ? (
                      <form className="ps-inline-connect" onSubmit={handleQuickConnect}>
                        <input
                          ref={connectInputRef}
                          className="ps-inline-input"
                          value={connectInput}
                          onChange={(event) => setConnectInput(event.target.value)}
                          placeholder={t("home.connectPlaceholder")}
                          aria-label={t("home.connectPlaceholder")}
                        />
                        <button
                          type="submit"
                          className={`ps-cta-primary ${focusZone === "actions" && actionFocusIdx === 0 ? "focused" : ""}`}
                          disabled={connecting || !connectInput.trim()}
                        >
                          {connecting ? t("home.connecting") : t("home.connect")}
                        </button>
                      </form>
                    ) : (
                      <>
                        <p className="ps-hero-subtitle">
                          {formatCountLabel(
                            catalogCount,
                            lang,
                            "game",
                            "games",
                            "игра",
                            "игры",
                            "игр"
                          )}{" "}
                          {t("home.readyFrom")}{" "}
                          {formatCountLabel(
                            sources.length,
                            lang,
                            "source",
                            "sources",
                            "источника",
                            "источников",
                            "источников"
                          )}
                        </p>
                        {quickConnectOpen ? (
                          <form className="ps-inline-connect" onSubmit={handleQuickConnect}>
                            <input
                              ref={connectInputRef}
                              className="ps-inline-input"
                              value={connectInput}
                              onChange={(event) => setConnectInput(event.target.value)}
                              onKeyDown={(event) => {
                                if (event.key === "Escape") {
                                  event.preventDefault();
                                  setQuickConnectOpen(false);
                                }
                              }}
                              placeholder={t("home.connectPlaceholder")}
                              aria-label={t("home.connectPlaceholder")}
                              autoFocus
                            />
                            <button
                              type="submit"
                              className={`ps-cta-primary ${focusZone === "actions" && actionFocusIdx === 0 ? "focused" : ""}`}
                              disabled={connecting || !connectInput.trim()}
                            >
                              {connecting ? t("home.connecting") : t("home.connect")}
                            </button>
                            <button
                              type="button"
                              className="ps-circle-btn"
                              onClick={() => setQuickConnectOpen(false)}
                              aria-label={t("common.cancel")}
                            >
                              <X size={18} />
                            </button>
                          </form>
                        ) : (
                          <div className="ps-hero-actions">
                            <button
                              type="button"
                              className={`ps-cta-primary ${focusZone === "actions" && actionFocusIdx === 0 ? "focused" : ""}`}
                              onMouseEnter={() => {
                                if (focusZone === "actions") {
                                  setActionFocusIdx(0);
                                }
                              }}
                              onClick={onOpenStore}
                            >
                              {t("home.openStore")}
                            </button>
                            <button
                              type="button"
                              className={`ps-circle-btn ${focusZone === "actions" && actionFocusIdx === 1 ? "focused" : ""}`}
                              onMouseEnter={() => {
                                if (focusZone === "actions") {
                                  setActionFocusIdx(1);
                                }
                              }}
                              onClick={() => setQuickConnectOpen(true)}
                              aria-label={t("home.connectAnother")}
                              title={t("home.connectAnother")}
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
                    <h1 className="ps-hero-title">{t("home.library")}</h1>
                    <div className="ps-hero-actions">
                      <button
                        type="button"
                        className={`ps-cta-primary ${focusZone === "actions" && actionFocusIdx === 0 ? "focused" : ""}`}
                        onClick={onOpenAllGames}
                      >
                        {t("home.openLibrary")}
                      </button>
                    </div>
                  </>
                )}
              </div>

              {activeTile?.kind === "store" && featuredStoreGames.length > 0 && (
                <div className="ps-store-hero-showcase" aria-label={t("home.featuredCatalog")}>
                  <span className="ps-store-hero-kicker">{t("home.featuredCatalog")}</span>
                  <div className="ps-store-hero-strip">
                    {featuredStoreGames.slice(0, 4).map((item) => {
                      const gradient = getCoverGradient(item.title);
                      return (
                        <button
                          key={item.normalized_title}
                          type="button"
                          className="ps-store-hero-card"
                          onClick={() => {
                            playConfirmChime();
                            if (onSelectStoreGroup) {
                              onSelectStoreGroup(item);
                            } else {
                              onOpenStore();
                            }
                          }}
                        >
                          <div className="ps-store-hero-thumb">
                            <SafeImage
                              src={item.cover_url}
                              alt={item.title}
                              className="ps-tile-art"
                              fallback={
                                <div
                                  className="ps-tile-monogram"
                                  style={{
                                    background: gradient.background,
                                    fontSize: 18
                                  }}
                                >
                                  {gradient.monogram}
                                </div>
                              }
                            />
                          </div>
                          <span className="ps-store-hero-card-title">{item.title}</span>
                        </button>
                      );
                    })}
                  </div>
                </div>
              )}
            </div>
          </div>
        )}
      </div>
    </section>
  );
}
