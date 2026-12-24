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
  CloudUpload,
  Compass,
  FileText,
  FolderPlus,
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
  Star,
  Trash2,
  X
} from "lucide-react";
import type { GamepadStatus } from "../hooks/useGamepad";
import type { UpdaterController } from "../hooks/useUpdater";
import type {
  CatalogEntryView,
  DownloadView,
  GameUpdateNoticeView,
  InstalledGameView,
  LibraryFolderView,
  PropertiesTab,
  SocialStateView,
  SourceView,
  StoreGameGroupView,
  UploadPeerView
} from "../types/opendepot";
import { formatHubPlaytime, getCoverGradient } from "../utils/format";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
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
  onAddIroh: (code: string) => Promise<void>;
  onAddHttps: (url: string) => Promise<void>;
  onAddDht: (publicKey: string, salt?: string) => Promise<void>;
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
  onAddIroh,
  onAddHttps,
  onAddDht,
  onNotify
}: HomeViewProps) {
  const t = createTranslator(lang);
  const [menuOpen, setMenuOpen] = useState(false);
  const [collectionsSubmenuOpen, setCollectionsSubmenuOpen] = useState(false);
  const [newCollectionName, setNewCollectionName] = useState("");
  const [savingCollections, setSavingCollections] = useState(false);
  const [menuFocusIdx, setMenuFocusIdx] = useState(0);
  const [actionFocusIdx, setActionFocusIdx] = useState(0);
  const [quickConnectOpen, setQuickConnectOpen] = useState(false);
  const [connectInput, setConnectInput] = useState("");
  const [connecting, setConnecting] = useState(false);

  const tileRefs = useRef<Record<string, HTMLButtonElement | null>>({});
  const menuContainerRef = useRef<HTMLDivElement | null>(null);
  const menuItemRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const connectInputRef = useRef<HTMLInputElement | null>(null);
  const hubNavRef = useRef<NavigationHandlers | null>(null);
  const welcomeNavRef = useRef<NavigationHandlers | null>(null);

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
  const isHubOpen = hubExpanded && activeGame !== null;
  const isWelcomeActive = activeTile?.kind === "welcome";

  useEffect(() => {
    setMenuOpen(false);
    setCollectionsSubmenuOpen(false);
    setNewCollectionName("");
    setMenuFocusIdx(0);
    setActionFocusIdx(0);
    if (activeTile?.kind !== "store") {
      setQuickConnectOpen(false);
    }
    if (activeTile?.kind !== "game" && hubExpanded) {
      onSetHubExpanded(false);
    }
    if (activeTile?.kind !== "welcome" && focusZone === "welcome") {
      onSetFocusZone("rail");
    }
  }, [
    selectedTileId,
    activeTile?.kind,
    hubExpanded,
    onSetHubExpanded,
    focusZone,
    onSetFocusZone
  ]);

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

  const activeGameDownload = activeGame
    ? findActiveDownload(activeGame.sourceId, activeGame.gameId)
    : undefined;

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
    onStreamGame
  ]);

  useEffect(() => {
    if (menuOpen) {
      setMenuFocusIdx(0);
    } else {
      setCollectionsSubmenuOpen(false);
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
      setMenuFocusIdx((prev) => {
        const next = Math.max(0, prev - 1);
        if (next !== prev) {
          playFocusTick();
        }
        return next;
      });
    },
    onDown: () => {
      setMenuFocusIdx((prev) => {
        const next = Math.min(Math.max(0, menuItems.length - 1), prev + 1);
        if (next !== prev) {
          playFocusTick();
        }
        return next;
      });
    },
    onConfirm: () => {
      const target = menuItems[menuFocusIdx];
      if (target) {
        playConfirmChime();
        if (!target.keepMenuOpen) {
          setMenuOpen(false);
        }
        target.onSelect();
      }
    }
  };

  useEffect(() => {
    if (!menuOpen || isHubOpen) {
      return;
    }
    onRegisterLocalOverlay({
      dismiss: () => {
        playBackTick();
        if (collectionsSubmenuOpen) {
          setCollectionsSubmenuOpen(false);
        } else {
          setMenuOpen(false);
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
      if (
        menuContainerRef.current &&
        !menuContainerRef.current.contains(event.target as Node)
      ) {
        playBackTick();
        setMenuOpen(false);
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
        } else {
          setMenuOpen(false);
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
  }, [menuOpen, isHubOpen, collectionsSubmenuOpen, onRegisterLocalOverlay]);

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
      return 1;
    }
    if (activeTile.kind === "store") {
      return sources.length > 0 && !quickConnectOpen ? 1 : 0;
    }
    return 0;
  }, [activeTile, sources.length, quickConnectOpen]);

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
  }, [connectInput, onAddIroh, onAddHttps, onAddDht, onNotify]);

  const homeNavHandlersRef = useRef<NavigationHandlers>({});
  homeNavHandlersRef.current = {
    onLeft: () => {
      if (focusZone === "hub" && isHubOpen) {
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
      if (focusZone === "hub" && isHubOpen) {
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
      if (focusZone === "hub" && isHubOpen) {
        hubNavRef.current?.onUp?.();
        return;
      }
      if (focusZone === "welcome" && isWelcomeActive) {
        welcomeNavRef.current?.onUp?.();
        return;
      }
      if (focusZone === "actions") {
        playFocusTick();
        onSetFocusZone("rail");
        return;
      }
      if (focusZone === "rail") {
        playFocusTick();
        onEnterTopBar();
      }
    },
    onDown: () => {
      if (focusZone === "hub" && isHubOpen) {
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
          onSetFocusZone("actions");
        }
        return;
      }
      if (focusZone === "actions" && activeGame && !menuOpen) {
        onSetHubExpanded(true);
      }
    },
    onConfirm: () => {
      if (focusZone === "hub" && isHubOpen) {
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
          } else {
            playConfirmChime();
            setMenuOpen(true);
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
      if (focusZone === "hub" && isHubOpen) {
        hubNavRef.current?.onBack?.();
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
        if (focusZone === "actions" || focusZone === "welcome" || focusZone === "hub") {
          event.preventDefault();
          homeNavHandlersRef.current.onBack?.();
        }
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [keyboardEnabled, focusZone]);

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
    await executeQuickConnect();
  };

  const heroTrophiesTotal = activeGame?.installedRecord?.trophies_total ?? 0;
  const heroTrophiesUnlocked = activeGame?.installedRecord?.trophies_unlocked ?? 0;
  const heroTrophiesPercent =
    heroTrophiesTotal > 0
      ? Math.round((heroTrophiesUnlocked / heroTrophiesTotal) * 100)
      : 0;

  return (
    <section
      className={`ps-home ${isHubOpen ? "hub-expanded" : ""} ${isWelcomeActive ? "welcome-active" : ""}`}
      aria-label="Games Home"
      onWheel={handleHomeWheel}
    >
      <div className={`ps-home-hero-stage ${isHubOpen ? "collapsed" : ""}`}>
        <div className={`ps-rail-wrap ${isHubOpen ? "collapsed" : ""}`}>
          <div className="ps-tile-rail" role="listbox" aria-label="Game strip">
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
            onNotify={onNotify}
          />
        )}

        {!isWelcomeActive && !isHubOpen && (
          <div className={`ps-home-lower ${activeGame ? "has-hub-peek" : ""}`}>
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
                          {catalogCount.toLocaleString()}{" "}
                          {catalogCount === 1 ? t("common.game") : t("common.games")}{" "}
                          {t("home.readyFrom")} {sources.length}{" "}
                          {sources.length === 1 ? t("common.source") : t("common.sources")}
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

                {activeGame && (
                  <>
                    <h1 className="ps-hero-title">{activeGame.title}</h1>
                    <div className="ps-hero-actions" ref={menuContainerRef}>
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
                          className={`ps-cta-progress ${focusZone === "actions" && actionFocusIdx === 0 ? "focused" : ""}`}
                          onMouseEnter={() => {
                            if (focusZone === "actions") {
                              setActionFocusIdx(0);
                            }
                          }}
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

                      <button
                        type="button"
                        className={`ps-circle-btn ${focusZone === "actions" && actionFocusIdx === 1 ? "focused" : ""}`}
                        onMouseEnter={() => {
                          if (focusZone === "actions") {
                            setActionFocusIdx(1);
                          }
                        }}
                        onClick={() => setMenuOpen((prev) => !prev)}
                        aria-label="More options"
                        aria-expanded={menuOpen}
                      >
                        <MoreHorizontal size={20} strokeWidth={1.8} />
                      </button>

                      {menuOpen && (
                        <div className="ps-context-menu" role="menu">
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
                                      (c) =>
                                        c.trim().toLowerCase() === name.toLowerCase()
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
                                          {member && (
                                            <Check size={11} strokeWidth={2.4} />
                                          )}
                                        </span>
                                        <span className="ps-context-collection-name">
                                          {name}
                                        </span>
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
                                    handleAddNewCollection(
                                      activeGame.installedRecord
                                    ).catch(() => {});
                                  }
                                }}
                              >
                                <input
                                  className="ps-context-collection-input"
                                  value={newCollectionName}
                                  onChange={(event) =>
                                    setNewCollectionName(event.target.value)
                                  }
                                  placeholder={t("collections.newPlaceholder")}
                                  aria-label={t("collections.newPlaceholder")}
                                  disabled={savingCollections}
                                  autoFocus
                                />
                                <button
                                  type="submit"
                                  className="ps-context-collection-add"
                                  disabled={
                                    savingCollections || !newCollectionName.trim()
                                  }
                                  aria-label={t("common.add")}
                                >
                                  <Plus size={14} strokeWidth={2} />
                                </button>
                              </form>
                            </div>
                          ) : (
                            menuItems.map((item, idx) => {
                              const Icon = item.icon;
                              return (
                                <div key={item.id}>
                                  {item.dividerBefore && (
                                    <div className="ps-context-divider" />
                                  )}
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
                                        setMenuOpen(false);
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
                      )}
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

              {activeGame && activeGame.installed && (
                <div className="ps-hero-stats-hud" aria-label="Game stats">
                  <div className="ps-hero-stat-block">
                    <span className="ps-hero-stat-label">{t("home.played")}</span>
                    <span className="ps-hero-stat-value">
                      {formatHubPlaytime(activeGame.playtimeSeconds)}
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
        )}
      </div>

      {activeGame && (
        <div className={`ps-hub-stage ${isHubOpen ? "expanded" : "peeking"}`}>
          <GameHubSection
            game={activeGame}
            expanded={isHubOpen}
            isFocused={focusZone === "hub"}
            activeDownload={activeGameDownload}
            updateNotice={
              gameUpdates.find(
                (item) =>
                  (item.source_id === activeGame.sourceId &&
                    item.game_id === activeGame.gameId) ||
                  item.title.trim().toLowerCase() ===
                    activeGame.title.trim().toLowerCase()
              ) ?? null
            }
            social={social}
            pinnedNotesGameId={pinnedNotesGameId}
            hubRefreshVersion={hubRefreshVersion}
            scrollRef={hubScrollRef}
            moonlightReady={moonlightReady}
            lang={lang}
            onRegisterLocalOverlay={onRegisterLocalOverlay}
            onRegisterHubNav={registerHubNav}
            onExpand={() => onSetHubExpanded(true)}
            onCollapse={() => onSetHubExpanded(false)}
            onViewUpdateInStore={onOpenStoreForTitle}
            onStartGameUpdate={onStartGameUpdate}
            onStreamGame={onStreamGame}
            onLaunchGame={onLaunchGame}
            onDownloadGame={onDownloadGame}
            onPauseDownload={onPauseDownload}
            onResumeDownload={onResumeDownload}
            onOpenProperties={onOpenProperties}
            onOpenStorageSettings={onOpenStorageSettings}
            onOpenFriends={onOpenFriends}
            onOpenTrophiesShowcase={onOpenTrophiesShowcase}
            onVerifyGame={onVerifyGame}
            onOpenTrustDetail={onOpenTrustDetail}
            onUninstallGame={onUninstallGame}
            onTogglePinNotes={onTogglePinNotes}
            onNotify={onNotify}
          />
        </div>
      )}
    </section>
  );
}
