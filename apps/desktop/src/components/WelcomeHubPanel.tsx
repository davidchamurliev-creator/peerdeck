import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Activity,
  ArrowDownToLine,
  Award,
  Battery,
  BatteryCharging,
  Cable,
  Camera,
  ChevronLeft,
  ChevronRight,
  Clock,
  Flame,
  Gamepad2,
  HardDrive,
  ImagePlus,
  Play,
  Puzzle,
  RefreshCw,
  RotateCcw,
  Send,
  ShoppingBag,
  SlidersHorizontal,
  UserPlus,
  Users,
  X
} from "lucide-react";
import * as api from "../api/client";
import type { GamepadStatus } from "../hooks/useGamepad";
import type { UpdaterController } from "../hooks/useUpdater";
import type {
  ActivityFeedEventKind,
  ActivityFeedItemView,
  CatalogEntryView,
  ControllerBatteryView,
  ControllerHardwareType,
  DownloadView,
  GamingActivitySummaryView,
  InstalledGameView,
  LibraryFolderView,
  PropertiesTab,
  ScreenshotView,
  SocialStateView,
  SourceView,
  TrophyTier,
  UploadPeerView
} from "../types/opendepot";
import {
  formatBytes,
  formatCountLabel,
  formatDateTime,
  formatRelativeDate,
  formatSpeed,
  pluralizeRu
} from "../utils/format";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import { connectSmartSource } from "../utils/sources";
import type { LocalOverlayHandlers, NavigationHandlers } from "./HomeView";
import { SafeImage } from "./SafeImage";
import type { TrophyShowcaseTab } from "./TrophiesShowcaseModal";

export const WELCOME_HUB_STORAGE_KEY = "peerdeck.welcomeHub.v1";
export const WELCOME_CUSTOM_WALLPAPER_KEY = "peerdeck.welcomeWallpaper.v1";

export type WelcomeWidgetId =
  | "storage"
  | "friends"
  | "trophies"
  | "activity"
  | "downloads"
  | "media"
  | "controller"
  | "store";

export type WelcomeBackdropMode =
  | "obsidian"
  | "latest_game"
  | "minimal_mist"
  | "custom";

export interface WelcomeHubConfig {
  order: WelcomeWidgetId[];
  enabled: Record<WelcomeWidgetId, boolean>;
  backdrop: WelcomeBackdropMode;
}

export function loadCustomWelcomeWallpaper(): string | null {
  if (typeof window === "undefined") {
    return null;
  }
  try {
    const value = window.localStorage.getItem(WELCOME_CUSTOM_WALLPAPER_KEY);
    return value && value.startsWith("data:image/") ? value : null;
  } catch {
    return null;
  }
}

export function saveCustomWelcomeWallpaper(dataUrl: string | null): boolean {
  if (typeof window === "undefined") {
    return false;
  }
  try {
    if (!dataUrl) {
      window.localStorage.removeItem(WELCOME_CUSTOM_WALLPAPER_KEY);
    } else {
      window.localStorage.setItem(WELCOME_CUSTOM_WALLPAPER_KEY, dataUrl);
    }
    return true;
  } catch {
    return false;
  }
}

function resizeWallpaperFile(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onerror = () => reject(new Error("Unable to read image file."));
    reader.onload = () => {
      const src = typeof reader.result === "string" ? reader.result : "";
      if (!src) {
        reject(new Error("Image file is empty."));
        return;
      }
      const img = new Image();
      img.onerror = () => reject(new Error("Unsupported image format."));
      img.onload = () => {
        const maxSide = 1920;
        const scale = Math.min(1, maxSide / Math.max(img.width || 1, img.height || 1));
        const width = Math.max(1, Math.round(img.width * scale));
        const height = Math.max(1, Math.round(img.height * scale));
        const canvas = document.createElement("canvas");
        canvas.width = width;
        canvas.height = height;
        const ctx = canvas.getContext("2d");
        if (!ctx) {
          reject(new Error("Unable to process image."));
          return;
        }
        ctx.drawImage(img, 0, 0, width, height);
        try {
          resolve(canvas.toDataURL("image/jpeg", 0.85));
        } catch {
          reject(new Error("Unable to encode image."));
        }
      };
      img.src = src;
    };
    reader.readAsDataURL(file);
  });
}

const ALL_WIDGET_IDS: WelcomeWidgetId[] = [
  "storage",
  "friends",
  "trophies",
  "activity",
  "downloads",
  "media",
  "controller",
  "store"
];

const BACKDROP_OPTIONS: ReadonlyArray<{ id: WelcomeBackdropMode }> = [
  { id: "obsidian" },
  { id: "latest_game" },
  { id: "minimal_mist" },
  { id: "custom" }
];

export function createDefaultWelcomeHubConfig(sourcesCount: number): WelcomeHubConfig {
  return {
    order: [...ALL_WIDGET_IDS],
    enabled: {
      storage: true,
      friends: true,
      trophies: true,
      activity: true,
      downloads: true,
      media: true,
      controller: true,
      store: sourcesCount <= 1
    },
    backdrop: "obsidian"
  };
}

export function loadWelcomeHubConfig(sourcesCount: number): WelcomeHubConfig {
  const fallback = createDefaultWelcomeHubConfig(sourcesCount);
  if (typeof window === "undefined") {
    return fallback;
  }
  try {
    const raw = window.localStorage.getItem(WELCOME_HUB_STORAGE_KEY);
    if (!raw) {
      return fallback;
    }
    const parsed = JSON.parse(raw) as Partial<WelcomeHubConfig>;
    const savedOrder = Array.isArray(parsed.order)
      ? parsed.order.filter((id): id is WelcomeWidgetId =>
          ALL_WIDGET_IDS.includes(id as WelcomeWidgetId)
        )
      : [];
    const order: WelcomeWidgetId[] = [
      ...savedOrder,
      ...ALL_WIDGET_IDS.filter((id) => !savedOrder.includes(id))
    ];
    const enabled = { ...fallback.enabled };
    if (parsed.enabled && typeof parsed.enabled === "object") {
      for (const id of ALL_WIDGET_IDS) {
        if (typeof parsed.enabled[id] === "boolean") {
          enabled[id] = parsed.enabled[id];
        }
      }
    }
    const backdrop: WelcomeBackdropMode =
      parsed.backdrop === "obsidian" ||
      parsed.backdrop === "latest_game" ||
      parsed.backdrop === "minimal_mist" ||
      parsed.backdrop === "custom"
        ? parsed.backdrop
        : fallback.backdrop;
    return { order, enabled, backdrop };
  } catch {
    return fallback;
  }
}

export function saveWelcomeHubConfig(config: WelcomeHubConfig): void {
  if (typeof window === "undefined") {
    return;
  }
  try {
    window.localStorage.setItem(WELCOME_HUB_STORAGE_KEY, JSON.stringify(config));
  } catch {
    return;
  }
}

interface BatteryManagerLike {
  level: number;
  charging: boolean;
  addEventListener?: (type: string, listener: () => void) => void;
  removeEventListener?: (type: string, listener: () => void) => void;
}

interface NavigatorWithBattery extends Navigator {
  getBattery?: () => Promise<BatteryManagerLike>;
}

interface GalleryShot extends ScreenshotView {
  gameTitle: string;
  installedGame: InstalledGameView;
}

interface WelcomeHubPanelProps {
  isFocused: boolean;
  onExitToRail: () => void;
  onRegisterWelcomeNav?: (handlers: NavigationHandlers | null) => void;
  libraryFolders: LibraryFolderView[];
  social: SocialStateView | null;
  installedGames: InstalledGameView[];
  downloads: DownloadView[];
  uploadPeers: UploadPeerView[];
  updater: UpdaterController;
  gamepadStatus: GamepadStatus;
  sources: SourceView[];
  catalog: CatalogEntryView[];
  catalogCount: number;
  customWallpaper: string | null;
  refreshVersion?: number;
  lang?: ResolvedUiLanguage;
  onBackdropChange: (mode: WelcomeBackdropMode) => void;
  onCustomWallpaperChange: (dataUrl: string | null) => void;
  onRegisterLocalOverlay: (handlers: LocalOverlayHandlers | null) => void;
  onOpenStorageSettings: () => void;
  onOpenFriends: () => void;
  onOpenTrophiesShowcase: (tab?: TrophyShowcaseTab) => void;
  onOpenMediaGallery?: () => void;
  onOpenDownloads: () => void;
  onOpenStore: () => void;
  onSelectGame?: (game: InstalledGameView) => void;
  onOpenProperties: (game: InstalledGameView, tab: PropertiesTab) => void;
  onAddIroh: (code: string) => Promise<void>;
  onAddHttps: (url: string) => Promise<void>;
  onAddDht: (publicKey: string, salt?: string) => Promise<void>;
  onImportJson?: (jsonText: string) => Promise<void>;
  onAddBulkUrls?: (urls: string[]) => Promise<void>;
  onNotify: (tone: "info" | "success" | "error", message: string) => void;
}

function cleanControllerName(raw: string | null, fallbackLabel: string): string {
  if (!raw) {
    return fallbackLabel;
  }
  const cleaned = raw.replace(/\s*\([^)]*\)\s*/g, " ").replace(/\s+/g, " ").trim();
  return cleaned || raw;
}

export function WelcomeHubPanel({
  isFocused,
  onExitToRail,
  onRegisterWelcomeNav,
  libraryFolders,
  social,
  installedGames,
  downloads,
  uploadPeers,
  updater,
  gamepadStatus,
  sources,
  catalog,
  catalogCount,
  customWallpaper,
  refreshVersion = 0,
  lang = "en",
  onBackdropChange,
  onCustomWallpaperChange,
  onRegisterLocalOverlay,
  onOpenStorageSettings,
  onOpenFriends,
  onOpenTrophiesShowcase,
  onOpenMediaGallery,
  onOpenDownloads,
  onOpenStore,
  onSelectGame,
  onOpenProperties,
  onAddIroh,
  onAddHttps,
  onAddDht,
  onImportJson,
  onAddBulkUrls,
  onNotify
}: WelcomeHubPanelProps) {
  const t = createTranslator(lang);
  const [config, setConfig] = useState<WelcomeHubConfig>(() =>
    loadWelcomeHubConfig(sources.length)
  );
  const [editing, setEditing] = useState(false);
  const [focusIdx, setFocusIdx] = useState(0);
  const [tierCounts, setTierCounts] = useState<Record<TrophyTier, number>>({
    platinum: 0,
    gold: 0,
    silver: 0,
    bronze: 0
  });
  const [showcaseTotals, setShowcaseTotals] = useState<{
    unlocked: number;
    total: number;
  } | null>(null);
  const [recentShots, setRecentShots] = useState<GalleryShot[]>([]);
  const [totalMediaCount, setTotalMediaCount] = useState<number>(0);
  const [lightboxIndex, setLightboxIndex] = useState<number | null>(null);
  const [battery, setBattery] = useState<{ percent: number; charging: boolean } | null>(
    null
  );
  const [quickLink, setQuickLink] = useState("");
  const [connecting, setConnecting] = useState(false);
  const [activitySummary, setActivitySummary] =
    useState<GamingActivitySummaryView | null>(null);
  const [osControllers, setOsControllers] = useState<ControllerBatteryView[]>([]);
  const [activityFeed, setActivityFeed] = useState<ActivityFeedItemView[]>([]);

  const gridRef = useRef<HTMLDivElement | null>(null);
  const widgetRefs = useRef<Array<HTMLDivElement | null>>([]);
  const editBtnRef = useRef<HTMLButtonElement | null>(null);
  const wallpaperInputRef = useRef<HTMLInputElement | null>(null);
  const wasFocusedRef = useRef(false);

  const sortedInstalled = useMemo(() => {
    return [...installedGames].sort((a, b) => {
      const aTime = a.last_played_at ? Date.parse(a.last_played_at) : 0;
      const bTime = b.last_played_at ? Date.parse(b.last_played_at) : 0;
      const aValid = Number.isFinite(aTime) ? aTime : 0;
      const bValid = Number.isFinite(bTime) ? bTime : 0;
      if (aValid !== bValid) {
        return bValid - aValid;
      }
      return a.title.localeCompare(b.title);
    });
  }, [installedGames]);

  const topInstalledGame = sortedInstalled[0] ?? null;

  const installedByGameId = useMemo(() => {
    const map = new Map<string, InstalledGameView>();
    for (const game of sortedInstalled) {
      map.set(game.game_id, game);
    }
    return map;
  }, [sortedInstalled]);

  useEffect(() => {
    onBackdropChange(config.backdrop);
  }, [config.backdrop, onBackdropChange]);

  const updateConfig = (updaterFn: (prev: WelcomeHubConfig) => WelcomeHubConfig) => {
    setConfig((prev) => {
      const next = updaterFn(prev);
      saveWelcomeHubConfig(next);
      return next;
    });
  };

  useEffect(() => {
    let active = true;
    api
      .getTrophyShowcase()
      .then((showcase) => {
        if (!active) {
          return;
        }
        const sumTiers =
          showcase.platinum_count +
          showcase.gold_count +
          showcase.silver_count +
          showcase.bronze_count;
        const extraBronze = Math.max(0, showcase.total_unlocked - sumTiers);
        setTierCounts({
          platinum: showcase.platinum_count,
          gold: showcase.gold_count,
          silver: showcase.silver_count,
          bronze: showcase.bronze_count + extraBronze
        });
        setShowcaseTotals({
          unlocked: showcase.total_unlocked,
          total: showcase.total_available
        });
      })
      .catch(() => {
        const targets = sortedInstalled.filter((game) => (game.trophies_unlocked ?? 0) > 0);
        if (targets.length === 0) {
          if (active) {
            setTierCounts({ platinum: 0, gold: 0, silver: 0, bronze: 0 });
            setShowcaseTotals(null);
          }
          return;
        }
        Promise.allSettled(
          targets.map((game) => api.getGameTrophies(game.source_id, game.game_id))
        ).then((results) => {
          if (!active) {
            return;
          }
          const next: Record<TrophyTier, number> = {
            platinum: 0,
            gold: 0,
            silver: 0,
            bronze: 0
          };
          results.forEach((result, idx) => {
            const game = targets[idx];
            let gPlat = 0;
            let gGold = 0;
            let gSilver = 0;
            let gBronze = 0;
            if (result.status === "fulfilled") {
              for (const trophy of result.value.trophies) {
                if (!trophy.unlocked) {
                  continue;
                }
                if (trophy.tier === "platinum") gPlat += 1;
                else if (trophy.tier === "gold") gGold += 1;
                else if (trophy.tier === "silver") gSilver += 1;
                else gBronze += 1;
              }
            }
            const declared =
              result.status === "fulfilled"
                ? Math.max(result.value.unlocked_count, gPlat + gGold + gSilver + gBronze)
                : (game?.trophies_unlocked ?? 0);
            const missing = Math.max(0, declared - (gPlat + gGold + gSilver + gBronze));
            next.platinum += gPlat;
            next.gold += gGold;
            next.silver += gSilver;
            next.bronze += gBronze + missing;
          });
          setTierCounts(next);
          setShowcaseTotals(null);
        });
      });
    return () => {
      active = false;
    };
  }, [sortedInstalled]);

  useEffect(() => {
    let active = true;
    api
      .getGamingActivitySummary(30)
      .then((summary) => {
        if (active) {
          setActivitySummary(summary);
        }
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [sortedInstalled]);

  useEffect(() => {
    let active = true;
    api
      .listActivityFeed(12)
      .then((items) => {
        if (active) {
          setActivityFeed(items);
        }
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [sortedInstalled, refreshVersion]);

  useEffect(() => {
    let active = true;
    const pollControllers = () => {
      api
        .getControllerBatteryList()
        .then((list) => {
          if (active) {
            setOsControllers(list);
          }
        })
        .catch(() => {});
    };
    pollControllers();
    const timer = window.setInterval(pollControllers, 30_000);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, []);

  useEffect(() => {
    let active = true;
    api
      .listAllMediaGallery()
      .then((allItems) => {
        if (!active) {
          return;
        }
        setTotalMediaCount(allItems.length);
        const byGameId = new Map<string, InstalledGameView>();
        for (const game of sortedInstalled) {
          byGameId.set(game.game_id, game);
        }
        const fallbackGame = sortedInstalled[0];
        const mapped: GalleryShot[] = allItems.slice(0, 3).map((item) => ({
          screenshot_id: item.id,
          game_id: item.game_id,
          file_path: item.file_path,
          preview_url: item.data_url,
          captured_at: item.captured_at,
          width: item.width,
          height: item.height,
          size_bytes: item.size_bytes,
          caption: item.trophy_name || item.file_name,
          gameTitle: item.game_title,
          installedGame:
            byGameId.get(item.game_id) ??
            fallbackGame ?? {
              source_id: "",
              game_id: item.game_id,
              title: item.game_title,
              version: "1.0.0",
              install_path: "",
              size_bytes: 0,
              playtime_seconds: 0,
              last_played_at: null,
              trust_status: "verified",
              revocation_reason: null,
              cover_url: null
            }
        }));
        setRecentShots(mapped);
      })
      .catch(() => {
        const targets = sortedInstalled.slice(0, 4);
        if (targets.length === 0) {
          if (active) {
            setRecentShots([]);
            setTotalMediaCount(0);
          }
          return;
        }
        Promise.allSettled(
          targets.map(async (game) => {
            const shots = await api.listScreenshots(game.game_id);
            return shots.map((shot): GalleryShot => ({
              ...shot,
              gameTitle: game.title,
              installedGame: game
            }));
          })
        ).then((results) => {
          if (!active) {
            return;
          }
          const combined: GalleryShot[] = [];
          for (const result of results) {
            if (result.status === "fulfilled") {
              combined.push(...result.value);
            }
          }
          combined.sort((a, b) => Date.parse(b.captured_at) - Date.parse(a.captured_at));
          setTotalMediaCount(combined.length);
          setRecentShots(combined.slice(0, 3));
        });
      });
    return () => {
      active = false;
    };
  }, [sortedInstalled, refreshVersion]);

  useEffect(() => {
    const nav = navigator as NavigatorWithBattery;
    if (typeof nav.getBattery !== "function") {
      return;
    }
    let active = true;
    let manager: BatteryManagerLike | null = null;
    const sync = () => {
      if (!active || !manager) {
        return;
      }
      setBattery({
        percent: Math.round(Math.min(1, Math.max(0, manager.level)) * 100),
        charging: Boolean(manager.charging)
      });
    };
    nav
      .getBattery()
      .then((bat) => {
        if (!active) {
          return;
        }
        manager = bat;
        sync();
        bat.addEventListener?.("levelchange", sync);
        bat.addEventListener?.("chargingchange", sync);
      })
      .catch(() => {});
    return () => {
      active = false;
      manager?.removeEventListener?.("levelchange", sync);
      manager?.removeEventListener?.("chargingchange", sync);
    };
  }, []);

  useEffect(() => {
    if (lightboxIndex !== null) {
      onRegisterLocalOverlay({
        dismiss: () => setLightboxIndex(null),
        onPrev: () =>
          setLightboxIndex((prev) => (prev === null ? null : Math.max(0, prev - 1))),
        onNext: () =>
          setLightboxIndex((prev) =>
            prev === null ? null : Math.min(recentShots.length - 1, prev + 1)
          )
      });
      const onKey = (event: KeyboardEvent) => {
        if (event.key === "Escape") {
          event.preventDefault();
          event.stopPropagation();
          setLightboxIndex(null);
        } else if (event.key === "ArrowLeft") {
          event.preventDefault();
          event.stopPropagation();
          setLightboxIndex((prev) => (prev === null ? null : Math.max(0, prev - 1)));
        } else if (event.key === "ArrowRight") {
          event.preventDefault();
          event.stopPropagation();
          setLightboxIndex((prev) =>
            prev === null ? null : Math.min(recentShots.length - 1, prev + 1)
          );
        } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
          event.preventDefault();
          event.stopPropagation();
        }
      };
      window.addEventListener("keydown", onKey, true);
      return () => {
        window.removeEventListener("keydown", onKey, true);
        onRegisterLocalOverlay(null);
      };
    }

    if (editing) {
      onRegisterLocalOverlay({
        dismiss: () => setEditing(false)
      });
      const onEditKey = (event: KeyboardEvent) => {
        if (event.key === "Escape") {
          event.preventDefault();
          event.stopPropagation();
          setEditing(false);
        }
      };
      window.addEventListener("keydown", onEditKey, true);
      return () => {
        window.removeEventListener("keydown", onEditKey, true);
        onRegisterLocalOverlay(null);
      };
    }

    return undefined;
  }, [lightboxIndex, editing, recentShots.length, onRegisterLocalOverlay]);

  const storageSummary = useMemo(() => {
    const totalFree = libraryFolders.reduce((sum, f) => sum + f.free_bytes, 0);
    const totalCapacity = libraryFolders.reduce((sum, f) => sum + f.total_bytes, 0);
    return { totalFree, totalCapacity };
  }, [libraryFolders]);

  const onlineFriends = useMemo(() => {
    const list = social?.friends ?? [];
    return list.filter((f) => f.status === "playing" || f.status === "online");
  }, [social]);

  const trophyTotals = useMemo(() => {
    if (showcaseTotals) {
      const percent =
        showcaseTotals.total > 0
          ? Math.round((showcaseTotals.unlocked / showcaseTotals.total) * 100)
          : 0;
      return {
        unlocked: showcaseTotals.unlocked,
        total: showcaseTotals.total,
        percent
      };
    }
    let unlocked = 0;
    let total = 0;
    for (const game of installedGames) {
      unlocked += game.trophies_unlocked ?? 0;
      total += game.trophies_total ?? 0;
    }
    const percent = total > 0 ? Math.round((unlocked / total) * 100) : 0;
    return { unlocked, total, percent };
  }, [installedGames, showcaseTotals]);

  const activeDownloads = useMemo(
    () =>
      downloads.filter(
        (d) =>
          d.state === "downloading" ||
          d.state === "queued" ||
          d.state === "verifying" ||
          d.state === "installing" ||
          d.state === "paused"
      ),
    [downloads]
  );

  const seedingCount = useMemo(
    () => downloads.filter((d) => d.state === "seeding").length,
    [downloads]
  );

  const visibleWidgets = useMemo(
    () => config.order.filter((id) => config.enabled[id]),
    [config]
  );

  useEffect(() => {
    if (isFocused && !wasFocusedRef.current) {
      setFocusIdx(0);
    }
    wasFocusedRef.current = isFocused;
  }, [isFocused]);

  useEffect(() => {
    setFocusIdx((prev) => Math.max(0, Math.min(visibleWidgets.length, prev)));
  }, [visibleWidgets.length]);

  useEffect(() => {
    if (!isFocused) {
      return;
    }
    if (focusIdx === visibleWidgets.length) {
      editBtnRef.current?.scrollIntoView({ behavior: "smooth", block: "nearest" });
    } else {
      widgetRefs.current[focusIdx]?.scrollIntoView({
        behavior: "smooth",
        block: "nearest"
      });
    }
  }, [isFocused, focusIdx, visibleWidgets.length]);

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

  const activateFocusedItem = useCallback(() => {
    if (focusIdx === visibleWidgets.length) {
      setEditing((prev) => !prev);
      return;
    }
    const widgetId = visibleWidgets[focusIdx];
    if (!widgetId) {
      return;
    }
    switch (widgetId) {
      case "storage":
        onOpenStorageSettings();
        break;
      case "friends":
        onOpenFriends();
        break;
      case "trophies":
        onOpenTrophiesShowcase("games");
        break;
      case "activity": {
        const firstMatch = activityFeed.find(
          (item) => item.game_id !== null && installedByGameId.has(item.game_id)
        );
        if (firstMatch && firstMatch.game_id && onSelectGame) {
          const targetGame = installedByGameId.get(firstMatch.game_id);
          if (targetGame) {
            onSelectGame(targetGame);
            break;
          }
        }
        onOpenTrophiesShowcase("activity");
        break;
      }
      case "downloads":
        onOpenDownloads();
        break;
      case "media":
        if (onOpenMediaGallery) {
          onOpenMediaGallery();
        } else if (recentShots.length > 0) {
          setLightboxIndex(0);
        } else if (topInstalledGame) {
          onOpenProperties(topInstalledGame, "screenshots");
        }
        break;
      case "store":
        onOpenStore();
        break;
      case "controller":
        break;
    }
  }, [
    focusIdx,
    visibleWidgets,
    onOpenStorageSettings,
    onOpenFriends,
    onOpenTrophiesShowcase,
    onOpenMediaGallery,
    topInstalledGame,
    onOpenProperties,
    onOpenDownloads,
    recentShots.length,
    onOpenStore,
    activityFeed,
    installedByGameId,
    onSelectGame
  ]);

  const navHandlersRef = useRef<NavigationHandlers>({});
  navHandlersRef.current = {
    onLeft: () => {
      setFocusIdx((prev) => Math.max(0, prev - 1));
    },
    onRight: () => {
      setFocusIdx((prev) => Math.min(visibleWidgets.length, prev + 1));
    },
    onUp: () => {
      if (focusIdx === visibleWidgets.length) {
        if (visibleWidgets.length > 0) {
          setFocusIdx(visibleWidgets.length - 1);
        } else {
          onExitToRail();
        }
        return;
      }
      const cols = getColumnCount();
      if (focusIdx < cols) {
        onExitToRail();
      } else {
        setFocusIdx(focusIdx - cols);
      }
    },
    onDown: () => {
      if (focusIdx >= visibleWidgets.length) {
        return;
      }
      const cols = getColumnCount();
      const next = focusIdx + cols;
      if (next < visibleWidgets.length) {
        setFocusIdx(next);
      } else {
        setFocusIdx(visibleWidgets.length);
      }
    },
    onConfirm: () => {
      activateFocusedItem();
    },
    onBack: () => {
      if (editing) {
        setEditing(false);
      } else {
        onExitToRail();
      }
    }
  };

  useEffect(() => {
    if (!onRegisterWelcomeNav) {
      return;
    }
    onRegisterWelcomeNav({
      onLeft: () => navHandlersRef.current.onLeft?.(),
      onRight: () => navHandlersRef.current.onRight?.(),
      onUp: () => navHandlersRef.current.onUp?.(),
      onDown: () => navHandlersRef.current.onDown?.(),
      onConfirm: () => navHandlersRef.current.onConfirm?.(),
      onBack: () => navHandlersRef.current.onBack?.()
    });
    return () => {
      onRegisterWelcomeNav(null);
    };
  }, [onRegisterWelcomeNav]);

  const moveWidget = (id: WelcomeWidgetId, direction: -1 | 1) => {
    updateConfig((prev) => {
      const idx = prev.order.indexOf(id);
      if (idx < 0) {
        return prev;
      }
      const nextIdx = idx + direction;
      if (nextIdx < 0 || nextIdx >= prev.order.length) {
        return prev;
      }
      const nextOrder = [...prev.order];
      const [moved] = nextOrder.splice(idx, 1);
      nextOrder.splice(nextIdx, 0, moved);
      return { ...prev, order: nextOrder };
    });
  };

  const toggleWidget = (id: WelcomeWidgetId) => {
    updateConfig((prev) => ({
      ...prev,
      enabled: { ...prev.enabled, [id]: !prev.enabled[id] }
    }));
  };

  const handleQuickConnect = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!quickLink.trim()) {
      return;
    }
    setConnecting(true);
    try {
      await connectSmartSource(quickLink, {
        onAddIroh,
        onAddHttps,
        onAddDht,
        onImportJson,
        onAddBulkUrls
      });
      setQuickLink("");
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Unable to connect source."
      );
    } finally {
      setConnecting(false);
    }
  };

  const renderWidget = (id: WelcomeWidgetId, idx: number) => {
    const focusedCard = isFocused && focusIdx === idx;

    if (id === "storage") {
      return (
        <div
          key={id}
          ref={(el) => {
            widgetRefs.current[idx] = el;
          }}
          role="button"
          tabIndex={0}
          className={`ps-welcome-card ${focusedCard ? "focused" : ""}`}
          onMouseEnter={() => {
            if (isFocused) {
              setFocusIdx(idx);
            }
          }}
          onClick={onOpenStorageSettings}
          onKeyDown={(e) => {
            if (e.target !== e.currentTarget) {
              return;
            }
            if (e.key === "Enter" || e.key === " ") {
              e.preventDefault();
              e.stopPropagation();
              onOpenStorageSettings();
            }
          }}
        >
          <div className="ps-welcome-card-head">
            <HardDrive size={16} strokeWidth={1.7} />
            <span>{t("welcome.widget.storage")}</span>
          </div>
          <div className="ps-welcome-metric">
            {libraryFolders.length > 0
              ? `${formatBytes(storageSummary.totalFree)} ${t("welcome.free")}`
              : t("welcome.noDrives")}
          </div>
          <div className="ps-welcome-bars">
            {libraryFolders.slice(0, 2).map((folder) => {
              const total = Math.max(1, folder.total_bytes);
              const peerPct = Math.min(100, (folder.peerdeck_bytes / total) * 100);
              const otherPct = Math.min(100 - peerPct, (folder.other_bytes / total) * 100);
              return (
                <div key={folder.folder_id} className="ps-welcome-bar-item">
                  <div className="ps-welcome-bar-meta">
                    <span>{folder.label}</span>
                    <span>
                      {formatBytes(folder.free_bytes)} {t("welcome.free")}
                    </span>
                  </div>
                  <div className="ps-capacity-track" style={{ margin: "6px 0 0" }}>
                    <span className="ps-capacity-peerdeck" style={{ width: `${peerPct}%` }} />
                    <span className="ps-capacity-other" style={{ width: `${otherPct}%` }} />
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      );
    }

    if (id === "friends") {
      return (
        <div
          key={id}
          ref={(el) => {
            widgetRefs.current[idx] = el;
          }}
          role="button"
          tabIndex={0}
          className={`ps-welcome-card ${focusedCard ? "focused" : ""}`}
          onMouseEnter={() => {
            if (isFocused) {
              setFocusIdx(idx);
            }
          }}
          onClick={onOpenFriends}
          onKeyDown={(e) => {
            if (e.target !== e.currentTarget) {
              return;
            }
            if (e.key === "Enter" || e.key === " ") {
              e.preventDefault();
              e.stopPropagation();
              onOpenFriends();
            }
          }}
        >
          <div className="ps-welcome-card-head">
            <Users size={16} strokeWidth={1.7} />
            <span>{t("welcome.widget.friends")}</span>
          </div>
          <div className="ps-welcome-metric">
            {formatCountLabel(
              onlineFriends.length,
              lang,
              "friend online",
              "friends online",
              "друг в сети",
              "друга в сети",
              "друзей в сети"
            )}
          </div>
          {onlineFriends.length === 0 ? (
            <div className="ps-welcome-sub">{t("welcome.noFriendsOnline")}</div>
          ) : (
            <div className="ps-welcome-list">
              {onlineFriends.slice(0, 3).map((friend) => (
                <div key={friend.node_id} className="ps-welcome-friend-row">
                  <span className="ps-welcome-avatar">
                    {friend.display_name.slice(0, 1).toUpperCase()}
                  </span>
                  <div className="ps-welcome-friend-text">
                    <span className="ps-welcome-friend-name">{friend.display_name}</span>
                    <span className="ps-welcome-friend-status">
                      {friend.current_game
                        ? `${t("common.playing")} ${friend.current_game}`
                        : t("common.online")}
                    </span>
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>
      );
    }

    if (id === "trophies") {
      return (
        <div
          key={id}
          ref={(el) => {
            widgetRefs.current[idx] = el;
          }}
          role="button"
          tabIndex={0}
          className={`ps-welcome-card ${focusedCard ? "focused" : ""}`}
          onMouseEnter={() => {
            if (isFocused) {
              setFocusIdx(idx);
            }
          }}
          onClick={() => onOpenTrophiesShowcase("games")}
          onKeyDown={(e) => {
            if (e.target !== e.currentTarget) {
              return;
            }
            if (e.key === "Enter" || e.key === " ") {
              e.preventDefault();
              e.stopPropagation();
              onOpenTrophiesShowcase("games");
            }
          }}
        >
          <div className="ps-welcome-card-head">
            <Award size={16} strokeWidth={1.7} />
            <span>{t("welcome.widget.trophies")}</span>
          </div>
          <div className="ps-welcome-metric">
            {trophyTotals.unlocked} / {trophyTotals.total}
          </div>
          <div className="ps-progress-track">
            <div
              className="ps-progress-fill"
              style={{ width: `${trophyTotals.percent}%` }}
            />
          </div>
          <div className="ps-welcome-tiers">
            <span className="ps-trophy-platinum">P {tierCounts.platinum}</span>
            <span className="ps-trophy-gold">G {tierCounts.gold}</span>
            <span className="ps-trophy-silver">S {tierCounts.silver}</span>
            <span className="ps-trophy-bronze">B {tierCounts.bronze}</span>
            <span className="ps-welcome-sub" style={{ marginLeft: "auto" }}>
              {trophyTotals.percent}%
            </span>
          </div>
        </div>
      );
    }

    if (id === "activity") {
      const formatEventKindLabel = (kind: ActivityFeedEventKind): string => {
        switch (kind) {
          case "game_installed":
            return t("welcome.activity.game_installed");
          case "game_updated":
            return t("welcome.activity.game_updated");
          case "game_played":
            return t("welcome.activity.game_played");
          case "trophy_unlocked":
            return t("welcome.activity.trophy_unlocked");
          case "mod_installed":
            return t("welcome.activity.mod_installed");
          case "friend_added":
            return t("welcome.activity.friend_added");
          case "lan_transfer_sent":
            return t("welcome.activity.lan_transfer_sent");
          default:
            return t("welcome.activity.game_played");
        }
      };

      const renderEventIcon = (kind: ActivityFeedEventKind) => {
        switch (kind) {
          case "game_installed":
            return <ArrowDownToLine size={13} strokeWidth={1.8} />;
          case "game_updated":
            return <RefreshCw size={13} strokeWidth={1.8} />;
          case "game_played":
            return <Play size={13} strokeWidth={1.8} />;
          case "trophy_unlocked":
            return <Award size={13} strokeWidth={1.8} />;
          case "mod_installed":
            return <Puzzle size={13} strokeWidth={1.8} />;
          case "friend_added":
            return <UserPlus size={13} strokeWidth={1.8} />;
          case "lan_transfer_sent":
            return <Send size={13} strokeWidth={1.8} />;
          default:
            return <Activity size={13} strokeWidth={1.8} />;
        }
      };

      return (
        <div
          key={id}
          ref={(el) => {
            widgetRefs.current[idx] = el;
          }}
          className={`ps-welcome-card static ps-welcome-activity-card ${focusedCard ? "focused" : ""}`}
          onMouseEnter={() => {
            if (isFocused) {
              setFocusIdx(idx);
            }
          }}
        >
          <div className="ps-welcome-card-head">
            <Activity size={16} strokeWidth={1.7} />
            <span>{t("welcome.widget.activity")}</span>
          </div>
          {activityFeed.length === 0 ? (
            <div className="ps-welcome-sub">{t("welcome.activity.empty")}</div>
          ) : (
            <div className="ps-welcome-feed-list">
              {activityFeed.map((item) => {
                const matchedGame = item.game_id
                  ? installedByGameId.get(item.game_id) ?? null
                  : null;
                const kindLabel = formatEventKindLabel(item.event_kind);
                const subtitle = item.detail
                  ? `${kindLabel}, ${item.detail}`
                  : kindLabel;
                const relTime = formatRelativeDate(item.created_at, lang);

                if (matchedGame && onSelectGame) {
                  return (
                    <button
                      key={item.id}
                      type="button"
                      className="ps-welcome-feed-row jumpable"
                      onClick={() => onSelectGame(matchedGame)}
                      title={`${item.game_title}: ${t("welcome.activity.jumpToGame")}`}
                    >
                      <span className="ps-welcome-feed-icon" aria-hidden="true">
                        {renderEventIcon(item.event_kind)}
                      </span>
                      <span className="ps-welcome-feed-text">
                        <span className="ps-welcome-feed-title">
                          {item.game_title}
                        </span>
                        <span className="ps-welcome-feed-detail">{subtitle}</span>
                      </span>
                      <span className="ps-welcome-feed-time">{relTime}</span>
                    </button>
                  );
                }

                return (
                  <div key={item.id} className="ps-welcome-feed-row">
                    <span className="ps-welcome-feed-icon" aria-hidden="true">
                      {renderEventIcon(item.event_kind)}
                    </span>
                    <span className="ps-welcome-feed-text">
                      <span className="ps-welcome-feed-title">
                        {item.game_title}
                      </span>
                      <span className="ps-welcome-feed-detail">{subtitle}</span>
                    </span>
                    <span className="ps-welcome-feed-time">{relTime}</span>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      );
    }

    if (id === "downloads") {
      const lead = activeDownloads[0] ?? null;
      return (
        <div
          key={id}
          ref={(el) => {
            widgetRefs.current[idx] = el;
          }}
          role="button"
          tabIndex={0}
          className={`ps-welcome-card ${focusedCard ? "focused" : ""}`}
          onMouseEnter={() => {
            if (isFocused) {
              setFocusIdx(idx);
            }
          }}
          onClick={onOpenDownloads}
          onKeyDown={(e) => {
            if (e.target !== e.currentTarget) {
              return;
            }
            if (e.key === "Enter" || e.key === " ") {
              e.preventDefault();
              e.stopPropagation();
              onOpenDownloads();
            }
          }}
        >
          <div className="ps-welcome-card-head">
            <ArrowDownToLine size={16} strokeWidth={1.7} />
            <span>{t("welcome.widget.downloads")}</span>
          </div>
          {lead ? (
            <>
              <div className="ps-welcome-metric-sm">{lead.title}</div>
              <div className="ps-progress-track">
                <div
                  className={`ps-progress-fill ${
                    lead.state === "installing" ? "ps-progress-installing" : ""
                  }`}
                  style={{
                    width:
                      lead.state === "installing"
                        ? "100%"
                        : `${Math.min(100, Math.max(2, lead.progress_percent))}%`
                  }}
                />
              </div>
              <div className="ps-welcome-sub">
                {lead.state === "installing"
                  ? t("downloads.state.installing")
                  : `${Math.round(lead.progress_percent)}%, ${formatSpeed(lead.download_speed_bps)}`}
              </div>
            </>
          ) : (
            <>
              <div className="ps-welcome-metric">{t("welcome.allClear")}</div>
              <div className="ps-welcome-sub">
                {seedingCount} {t("welcome.seeding")},{" "}
                {formatCountLabel(
                  uploadPeers.length,
                  lang,
                  "peer",
                  "peers",
                  "пир",
                  "пира",
                  "пиров"
                )}{" "}
                {t("welcome.connected")}
              </div>
            </>
          )}
          {updater.status === "available" && (
            <div className="ps-welcome-update-note">
              {t("welcome.updateAvailable")} {updater.availableVersion ?? ""}
            </div>
          )}
        </div>
      );
    }

    if (id === "media") {
      const canOpenMedia = Boolean(onOpenMediaGallery) || topInstalledGame !== null;
      const openMediaAction = () => {
        if (onOpenMediaGallery) {
          onOpenMediaGallery();
        } else if (topInstalledGame) {
          onOpenProperties(topInstalledGame, "screenshots");
        }
      };
      return (
        <div
          key={id}
          ref={(el) => {
            widgetRefs.current[idx] = el;
          }}
          role={canOpenMedia ? "button" : undefined}
          tabIndex={canOpenMedia ? 0 : undefined}
          className={`ps-welcome-card ${canOpenMedia ? "" : "static"} ${focusedCard ? "focused" : ""}`}
          onMouseEnter={() => {
            if (isFocused) {
              setFocusIdx(idx);
            }
          }}
          onClick={canOpenMedia ? openMediaAction : undefined}
          onKeyDown={
            canOpenMedia
              ? (e) => {
                  if (e.target !== e.currentTarget) {
                    return;
                  }
                  if (e.key === "Enter" || e.key === " ") {
                    e.preventDefault();
                    e.stopPropagation();
                    openMediaAction();
                  }
                }
              : undefined
          }
        >
          <div className="ps-welcome-card-head">
            <Camera size={16} strokeWidth={1.7} />
            <span>{t("welcome.widget.media")}</span>
            {totalMediaCount > 0 && (
              <span className="ps-welcome-media-count">
                {formatCountLabel(
                  totalMediaCount,
                  lang,
                  "capture",
                  "captures",
                  "снимок",
                  "снимка",
                  "снимков"
                )}
              </span>
            )}
          </div>
          {recentShots.length === 0 ? (
            <div className="ps-welcome-sub">{t("welcome.noCaptures")}</div>
          ) : (
            <div className="ps-welcome-media-strip">
              {recentShots.map((shot, shotIdx) => (
                <button
                  key={shot.screenshot_id}
                  type="button"
                  className="ps-welcome-media-thumb"
                  onClick={(event) => {
                    event.stopPropagation();
                    setLightboxIndex(shotIdx);
                  }}
                  title={shot.caption || shot.gameTitle}
                >
                  <SafeImage
                    src={shot.preview_url}
                    alt={shot.caption || shot.gameTitle}
                    className="ps-tile-art"
                  />
                </button>
              ))}
            </div>
          )}
        </div>
      );
    }

    if (id === "controller") {
      const primaryController = osControllers[0] ?? null;
      const secondaryController = osControllers[1] ?? null;
      const formatControllerType = (kind: ControllerHardwareType): string => {
        switch (kind) {
          case "dualsense":
            return t("welcome.controller.type.dualsense");
          case "dualshock4":
            return t("welcome.controller.type.dualshock4");
          case "xbox":
            return t("welcome.controller.type.xbox");
          case "generic":
            return t("welcome.controller.type.generic");
        }
      };

      const clampedBattery =
        primaryController && primaryController.battery_percent !== null
          ? Math.max(0, Math.min(100, Math.round(primaryController.battery_percent)))
          : null;

      return (
        <div
          key={id}
          ref={(el) => {
            widgetRefs.current[idx] = el;
          }}
          className={`ps-welcome-card static ${focusedCard ? "focused" : ""}`}
          onMouseEnter={() => {
            if (isFocused) {
              setFocusIdx(idx);
            }
          }}
        >
          <div className="ps-welcome-card-head">
            <Gamepad2 size={16} strokeWidth={1.7} />
            <span>{t("welcome.widget.controller")}</span>
            {primaryController && (
              <span className="ps-welcome-ctrl-type">
                {formatControllerType(primaryController.controller_type)}
              </span>
            )}
          </div>

          {primaryController ? (
            <>
              <div className="ps-welcome-metric-sm">{primaryController.name}</div>
              {clampedBattery !== null ? (
                <div className="ps-welcome-ctrl-battery-block">
                  <div className="ps-welcome-ctrl-battery-meta">
                    <span className="ps-welcome-battery">
                      {primaryController.is_charging ? (
                        <BatteryCharging size={15} strokeWidth={1.75} />
                      ) : (
                        <Battery size={15} strokeWidth={1.75} />
                      )}
                      <span>{clampedBattery}%</span>
                    </span>
                    <span className="ps-welcome-ctrl-status-pill">
                      {primaryController.is_charging
                        ? t("welcome.controller.charging")
                        : primaryController.is_wired
                        ? t("welcome.controller.wired")
                        : t("welcome.controller.wireless")}
                    </span>
                  </div>
                  <div className="ps-progress-track">
                    <div
                      className="ps-progress-fill"
                      style={{ width: `${clampedBattery}%` }}
                    />
                  </div>
                </div>
              ) : (
                <div className="ps-welcome-system-row">
                  <span className="ps-welcome-sub">
                    {t("welcome.controllerReady")}
                  </span>
                  {primaryController.is_wired && (
                    <span className="ps-welcome-ctrl-status-pill">
                      <Cable size={12} strokeWidth={1.8} />
                      <span>{t("welcome.controller.wired")}</span>
                    </span>
                  )}
                </div>
              )}
              {secondaryController && (
                <div className="ps-welcome-ctrl-secondary">
                  <span className="ps-welcome-ctrl-secondary-name">
                    {secondaryController.name}
                  </span>
                  <span className="ps-welcome-ctrl-secondary-val">
                    {secondaryController.battery_percent !== null
                      ? `${Math.round(secondaryController.battery_percent)}%`
                      : secondaryController.is_wired
                      ? t("welcome.controller.wired")
                      : t("welcome.controllerReady")}
                  </span>
                </div>
              )}
            </>
          ) : (
            <>
              <div className="ps-welcome-metric-sm">
                {gamepadStatus.connected
                  ? cleanControllerName(gamepadStatus.name, t("cc.keyboardMouse"))
                  : t("cc.keyboardMouse")}
              </div>
              <div className="ps-welcome-system-row">
                <span className="ps-welcome-sub">
                  {gamepadStatus.connected
                    ? t("welcome.controllerReady")
                    : t("welcome.connectController")}
                </span>
                {battery && (
                  <span className="ps-welcome-battery">
                    {battery.charging ? (
                      <BatteryCharging size={15} strokeWidth={1.7} />
                    ) : (
                      <Battery size={15} strokeWidth={1.7} />
                    )}
                    <span>{battery.percent}%</span>
                  </span>
                )}
              </div>
            </>
          )}
        </div>
      );
    }

    return (
      <div
        key={id}
        ref={(el) => {
          widgetRefs.current[idx] = el;
        }}
        role="button"
        tabIndex={0}
        className={`ps-welcome-card ${focusedCard ? "focused" : ""}`}
        onMouseEnter={() => {
          if (isFocused) {
            setFocusIdx(idx);
          }
        }}
        onClick={onOpenStore}
        onKeyDown={(e) => {
          if (e.target !== e.currentTarget) {
            return;
          }
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            e.stopPropagation();
            onOpenStore();
          }
        }}
      >
        <div className="ps-welcome-card-head">
          <ShoppingBag size={16} strokeWidth={1.7} />
          <span>{t("welcome.widget.store")}</span>
        </div>
        <div className="ps-welcome-sub">
          {formatCountLabel(
            catalogCount,
            lang,
            "game",
            "games",
            "игра",
            "игры",
            "игр"
          )}
          ,{" "}
          {formatCountLabel(
            sources.length,
            lang,
            "source",
            "sources",
            "источник",
            "источника",
            "источников"
          )}
          {catalog[0] ? `, ${t("welcome.latest")} ${catalog[0].title}` : ""}
        </div>
        <form
          className="ps-welcome-connect-form"
          onSubmit={handleQuickConnect}
          onClick={(e) => e.stopPropagation()}
          onKeyDown={(e) => e.stopPropagation()}
        >
          <input
            className="ps-welcome-connect-input"
            value={quickLink}
            onChange={(e) => setQuickLink(e.target.value)}
            placeholder={t("home.connectPlaceholder")}
            aria-label={t("home.connectPlaceholder")}
          />
          <button
            type="submit"
            className="ps-btn ps-btn-primary ps-btn-sm"
            disabled={connecting || !quickLink.trim()}
          >
            {connecting ? "..." : t("common.add")}
          </button>
        </form>
      </div>
    );
  };

  const lightboxShot =
    lightboxIndex !== null ? recentShots[lightboxIndex] ?? null : null;
  const editBtnFocused = isFocused && focusIdx === visibleWidgets.length;

  const localizedWidgetLabel = (id: WelcomeWidgetId): string => {
    switch (id) {
      case "storage":
        return t("welcome.widget.storage");
      case "friends":
        return t("welcome.widget.friends");
      case "trophies":
        return t("welcome.widget.trophies");
      case "activity":
        return t("welcome.widget.activity");
      case "downloads":
        return t("welcome.widget.downloads");
      case "media":
        return t("welcome.widget.media");
      case "controller":
        return t("welcome.widget.controller");
      case "store":
        return t("welcome.widget.store");
    }
  };

  const localizedBackdropLabel = (mode: WelcomeBackdropMode): string => {
    switch (mode) {
      case "obsidian":
        return t("welcome.backdrop.obsidian");
      case "latest_game":
        return t("welcome.backdrop.latest_game");
      case "minimal_mist":
        return t("welcome.backdrop.minimal_mist");
      case "custom":
        return t("welcome.backdrop.custom");
    }
  };

  const formatted30dPlaytime = useMemo(() => {
    const secs = activitySummary?.total_seconds_30d ?? 0;
    if (secs <= 0) {
      return null;
    }
    if (secs < 3600) {
      const mins = Math.max(1, Math.round(secs / 60));
      return `${mins} ${t("activity.minIn30d")}`;
    }
    const hrs = (secs / 3600).toFixed(1).replace(/\.0$/, "");
    return `${hrs} ${t("activity.hoursIn30d")}`;
  }, [activitySummary?.total_seconds_30d, lang]);

  const showActivityStrip =
    activitySummary !== null &&
    (activitySummary.current_streak_days > 0 || formatted30dPlaytime !== null);

  return (
    <div className="ps-welcome-hub">
      <div className="ps-welcome-header">
        <div className="ps-welcome-header-main">
          <h1 className="ps-welcome-title">
            {social?.display_name
              ? `${t("welcome.welcomeUser")}, ${social.display_name}`
              : t("welcome.welcomeUser")}
          </h1>
          {showActivityStrip && activitySummary && (
            <button
              type="button"
              className="ps-welcome-activity-strip"
              onClick={() => onOpenTrophiesShowcase("activity")}
            >
              {activitySummary.current_streak_days > 0 && (
                <span className="ps-welcome-activity-item">
                  <Flame size={13} strokeWidth={1.8} />
                  <span>
                    {lang === "ru"
                      ? `${activitySummary.current_streak_days} ${pluralizeRu(
                          activitySummary.current_streak_days,
                          "день подряд",
                          "дня подряд",
                          "дней подряд"
                        )}`
                      : `${activitySummary.current_streak_days} ${t("activity.dayStreak")}`}
                  </span>
                </span>
              )}
              {formatted30dPlaytime && (
                <span className="ps-welcome-activity-item">
                  <Clock size={13} strokeWidth={1.8} />
                  <span>{formatted30dPlaytime}</span>
                </span>
              )}
            </button>
          )}
        </div>
        <button
          ref={editBtnRef}
          type="button"
          className={`ps-welcome-edit-btn ${editing ? "active" : ""} ${editBtnFocused ? "focused" : ""}`}
          onClick={() => setEditing((prev) => !prev)}
        >
          <SlidersHorizontal size={15} strokeWidth={1.7} />
          <span>{editing ? t("welcome.done") : t("welcome.editWidgets")}</span>
        </button>
      </div>

      {editing && (
        <div className="ps-welcome-editor">
          <div className="ps-welcome-editor-row">
            <span className="ps-welcome-editor-label">{t("welcome.backdrop")}</span>
            <div className="ps-welcome-pill-group">
              {BACKDROP_OPTIONS.map((option) => (
                <button
                  key={option.id}
                  type="button"
                  className={`ps-welcome-pill ${config.backdrop === option.id ? "active" : ""}`}
                  onClick={() => {
                    if (option.id === "custom" && !customWallpaper) {
                      wallpaperInputRef.current?.click();
                    } else {
                      updateConfig((prev) => ({ ...prev, backdrop: option.id }));
                    }
                  }}
                >
                  {localizedBackdropLabel(option.id)}
                </button>
              ))}
              <input
                ref={wallpaperInputRef}
                type="file"
                accept="image/*"
                style={{ display: "none" }}
                onChange={async (event) => {
                  const file = event.target.files?.[0];
                  event.target.value = "";
                  if (!file) {
                    return;
                  }
                  try {
                    const dataUrl = await resizeWallpaperFile(file);
                    const stored = saveCustomWelcomeWallpaper(dataUrl);
                    if (!stored) {
                      onNotify("error", t("welcome.wallpaperTooLarge"));
                      return;
                    }
                    onCustomWallpaperChange(dataUrl);
                    updateConfig((prev) => ({ ...prev, backdrop: "custom" }));
                    onNotify("success", t("welcome.customWallpaperUpdated"));
                  } catch (error) {
                    onNotify(
                      "error",
                      error instanceof Error
                        ? error.message
                        : "Unable to load custom wallpaper."
                    );
                  }
                }}
              />
              <button
                type="button"
                className="ps-welcome-pill"
                onClick={() => wallpaperInputRef.current?.click()}
              >
                <ImagePlus size={13} strokeWidth={1.8} />
                <span>{t("welcome.chooseImage")}</span>
              </button>
              {customWallpaper && (
                <button
                  type="button"
                  className="ps-welcome-pill"
                  onClick={() => {
                    saveCustomWelcomeWallpaper(null);
                    onCustomWallpaperChange(null);
                    if (config.backdrop === "custom") {
                      updateConfig((prev) => ({ ...prev, backdrop: "obsidian" }));
                    }
                    onNotify("info", t("welcome.customWallpaperCleared"));
                  }}
                >
                  {t("common.clear")}
                </button>
              )}
            </div>
            <button
              type="button"
              className="ps-btn ps-btn-ghost ps-btn-sm"
              style={{ marginLeft: "auto" }}
              onClick={() => {
                const defaults = createDefaultWelcomeHubConfig(sources.length);
                saveWelcomeHubConfig(defaults);
                setConfig(defaults);
              }}
            >
              <RotateCcw size={14} strokeWidth={1.7} />
              <span>{t("welcome.reset")}</span>
            </button>
          </div>

          <div className="ps-welcome-editor-list">
            {config.order.map((id, idx) => (
              <div key={id} className="ps-welcome-editor-chip">
                <button
                  type="button"
                  className="ps-welcome-order-btn"
                  disabled={idx === 0}
                  onClick={() => moveWidget(id, -1)}
                  aria-label={localizedWidgetLabel(id)}
                >
                  <ChevronLeft size={14} />
                </button>
                <span className="ps-welcome-editor-name">
                  {localizedWidgetLabel(id)}
                </span>
                <button
                  type="button"
                  className={`ps-switch ${config.enabled[id] ? "on" : ""}`}
                  role="switch"
                  aria-checked={config.enabled[id]}
                  aria-label={localizedWidgetLabel(id)}
                  onClick={() => toggleWidget(id)}
                />
                <button
                  type="button"
                  className="ps-welcome-order-btn"
                  disabled={idx === config.order.length - 1}
                  onClick={() => moveWidget(id, 1)}
                  aria-label={localizedWidgetLabel(id)}
                >
                  <ChevronRight size={14} />
                </button>
              </div>
            ))}
          </div>
        </div>
      )}

      {visibleWidgets.length === 0 ? (
        <div className="ps-welcome-empty">
          <span>{t("welcome.allHidden")}</span>
        </div>
      ) : (
        <div ref={gridRef} className="ps-welcome-grid">
          {visibleWidgets.map((id, idx) => renderWidget(id, idx))}
        </div>
      )}

      {lightboxShot && (
        <div
          className="ps-lightbox"
          role="dialog"
          aria-modal="true"
          aria-label={t("welcome.widget.media")}
          onClick={() => setLightboxIndex(null)}
        >
          <img
            src={lightboxShot.preview_url}
            alt={lightboxShot.caption || lightboxShot.gameTitle}
            onClick={(e) => e.stopPropagation()}
          />
          <div className="ps-lightbox-bar" onClick={(e) => e.stopPropagation()}>
            <div className="ps-lightbox-meta">
              <strong>{lightboxShot.caption || lightboxShot.gameTitle}</strong>
              <span>
                {lightboxShot.gameTitle}, {formatDateTime(lightboxShot.captured_at, lang)}
              </span>
            </div>
            <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
              {recentShots.length > 1 && (
                <>
                  <button
                    type="button"
                    className="ps-icon-btn"
                    disabled={lightboxIndex === 0}
                    onClick={() =>
                      setLightboxIndex((prev) =>
                        prev === null ? null : Math.max(0, prev - 1)
                      )
                    }
                    aria-label={t("media.prev")}
                  >
                    <ChevronLeft size={16} />
                  </button>
                  <button
                    type="button"
                    className="ps-icon-btn"
                    disabled={lightboxIndex === recentShots.length - 1}
                    onClick={() =>
                      setLightboxIndex((prev) =>
                        prev === null
                          ? null
                          : Math.min(recentShots.length - 1, prev + 1)
                      )
                    }
                    aria-label={t("media.next")}
                  >
                    <ChevronRight size={16} />
                  </button>
                </>
              )}
              <button
                type="button"
                className="ps-btn ps-btn-sm"
                onClick={() => {
                  const target = lightboxShot.installedGame;
                  setLightboxIndex(null);
                  if (onOpenMediaGallery) {
                    onOpenMediaGallery();
                  } else {
                    onOpenProperties(target, "screenshots");
                  }
                }}
              >
                {t("welcome.openGallery")}
              </button>
              <button
                type="button"
                className="ps-icon-btn"
                onClick={() => setLightboxIndex(null)}
                aria-label={t("common.close")}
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
