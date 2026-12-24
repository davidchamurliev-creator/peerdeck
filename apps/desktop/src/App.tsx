import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { X } from "lucide-react";
import * as api from "./api/client";
import { FloatingNotesWidget } from "./components/FloatingNotesWidget";
import {
  buildHomeTiles,
  buildUnifiedGames,
  getGameKey,
  HomeView,
  STORE_TILE_ID,
  WELCOME_TILE_ID,
  type HomeFocusZone,
  type LocalOverlayHandlers,
  type NavigationHandlers,
  type UnifiedGameItem
} from "./components/HomeView";
import {
  loadCustomWelcomeWallpaper,
  loadWelcomeHubConfig,
  type WelcomeBackdropMode
} from "./components/WelcomeHubPanel";
import {
  InstallDialog,
  type InstallDialogTarget
} from "./components/InstallDialog";
import { PSPromptBar } from "./components/PSPromptBar";
import { TopNavBar } from "./components/TopNavBar";
import {
  TrophyToast,
  type TrophyNotification
} from "./components/TrophyToast";
import { classifyReleaseDelivery } from "./utils/releaseRanker";
import { looksLikeRawJsonCatalog } from "./utils/sources";
import { useGamepad } from "./hooks/useGamepad";
import { useUpdater } from "./hooks/useUpdater";

const AddGameModal = lazy(() =>
  import("./components/AddGameModal").then((m) => ({ default: m.AddGameModal }))
);
const AllGamesView = lazy(() =>
  import("./components/AllGamesView").then((m) => ({ default: m.AllGamesView }))
);
const CommandPaletteModal = lazy(() =>
  import("./components/CommandPaletteModal").then((m) => ({
    default: m.CommandPaletteModal
  }))
);
const ControlCenter = lazy(() =>
  import("./components/ControlCenter").then((m) => ({ default: m.ControlCenter }))
);
const DeepLinkModal = lazy(() =>
  import("./components/DeepLinkModal").then((m) => ({ default: m.DeepLinkModal }))
);
const DownloadsDrawer = lazy(() =>
  import("./components/DownloadsDrawer").then((m) => ({ default: m.DownloadsDrawer }))
);
const FriendsModal = lazy(() =>
  import("./components/FriendsModal").then((m) => ({ default: m.FriendsModal }))
);
const GameDetailModal = lazy(() =>
  import("./components/GameDetailModal").then((m) => ({ default: m.GameDetailModal }))
);
const GamepadKeyboardModal = lazy(() =>
  import("./components/GamepadKeyboardModal").then((m) => ({
    default: m.GamepadKeyboardModal
  }))
);
const GamePropertiesModal = lazy(() =>
  import("./components/GamePropertiesModal").then((m) => ({
    default: m.GamePropertiesModal
  }))
);
const HostView = lazy(() =>
  import("./components/HostView").then((m) => ({ default: m.HostView }))
);
const LaunchSafetyModal = lazy(() =>
  import("./components/LaunchSafetyModal").then((m) => ({
    default: m.LaunchSafetyModal
  }))
);
const LocalTorrentModal = lazy(() =>
  import("./components/LocalTorrentModal").then((m) => ({
    default: m.LocalTorrentModal
  }))
);
const MediaGalleryModal = lazy(() =>
  import("./components/MediaGalleryModal").then((m) => ({
    default: m.MediaGalleryModal
  }))
);
const OnboardingModal = lazy(() =>
  import("./components/OnboardingModal").then((m) => ({
    default: m.OnboardingModal
  }))
);
const PowerCountdownModal = lazy(() =>
  import("./components/PowerCountdownModal").then((m) => ({
    default: m.PowerCountdownModal
  }))
);
const SaveConflictModal = lazy(() =>
  import("./components/SaveConflictModal").then((m) => ({
    default: m.SaveConflictModal
  }))
);
const SettingsModal = lazy(() =>
  import("./components/SettingsModal").then((m) => ({ default: m.SettingsModal }))
);
const ShortcutsModal = lazy(() =>
  import("./components/ShortcutsModal").then((m) => ({
    default: m.ShortcutsModal
  }))
);
const StoreGameSheet = lazy(() =>
  import("./components/StoreGameSheet").then((m) => ({ default: m.StoreGameSheet }))
);
const StoreView = lazy(() =>
  import("./components/StoreView").then((m) => ({ default: m.StoreView }))
);
const TransferOfferModal = lazy(() =>
  import("./components/TransferOfferModal").then((m) => ({
    default: m.TransferOfferModal
  }))
);
const TrophiesShowcaseModal = lazy(() =>
  import("./components/TrophiesShowcaseModal").then((m) => ({
    default: m.TrophiesShowcaseModal
  }))
);
import type {
  AfterQueueAction,
  AppSettings,
  CatalogEntryView,
  ChatMessageView,
  DaemonStatus,
  DeepLinkPayloadView,
  DownloadOptionView,
  DownloadScheduleSettings,
  DownloadView,
  GameDetailView,
  GameUpdateNoticeView,
  GameUpdateProgressEvent,
  InstalledGameView,
  LanPeerView,
  LibraryFolderView,
  MoonlightStatusView,
  NavSection,
  PostExitSyncStatusEvent,
  PowerActionCountdownEvent,
  PropertiesTab,
  SaveConflictView,
  SettingsSection,
  ShareInfo,
  SocialStateView,
  SourceView,
  StoreGameGroupView,
  SystemPowerStatusView,
  TransferOfferView,
  TrayLaunchGameEvent,
  TrophyView,
  UnreadChatCountsView,
  UploadPeerView,
  WindowChromeInfoView,
  WishlistEntryView
} from "./types/opendepot";
import type { SpeedSample } from "./components/DownloadsDrawer";
import type { VirtualKeyboardConfig } from "./components/GamepadKeyboardModal";
import type { AddGameModalTab } from "./components/AddGameModal";
import type { LaunchSafetyWarningTarget } from "./components/LaunchSafetyModal";
import type { TrophyShowcaseTab } from "./components/TrophiesShowcaseModal";
import { getCoverGradient } from "./utils/format";
import { triggerGamepadHaptic } from "./utils/haptics";
import { getUiLanguage, resolveUiLanguage, setUiLanguage, translate } from "./utils/i18n";
import {
  loadQueueCompleteSoundPref,
  playBackTick,
  playConfirmChime,
  playFocusTick,
  playTrophyUnlock,
  saveQueueCompleteSoundPref
} from "./utils/sound";

interface ToastItem {
  id: number;
  tone: "info" | "success" | "error";
  message: string;
}

interface PinnedNotesState {
  sourceId: string;
  gameId: string;
  gameTitle: string;
  notes: string;
}

const DEFAULT_SETTINGS: AppSettings = {
  install_dir: "~/Games/Peerdeck",
  seed_after_download: true,
  upload_limit_kbps: 0,
  download_limit_kbps: 0,
  max_seeding_ratio: 0,
  pause_downloads_while_playing: true,
  steamgriddb_api_key: "",
  autostart_minimized: false,
  unload_webview_on_close: true,
  prefer_dht_fallback: true,
  auto_capture_souvenirs: true,
  smart_repack_filter: true,
  preferred_repack_languages: ["english", "russian"],
  ui_language: "auto",
  auto_sync_external_sources: true,
  auto_sync_saves_on_exit: true,
  controller_glyph_style: "auto",
  gamepad_deadzone: 0.24,
  gamepad_swap_confirm_cancel: false
};

const DEFAULT_DAEMON: DaemonStatus = {
  running: true,
  tray_active: true,
  unload_webview_on_close: true,
  dht_nodes: 0
};

const DEFAULT_DOWNLOAD_SCHEDULE: DownloadScheduleSettings = {
  schedule_enabled: false,
  start_hour: 1,
  end_hour: 7,
  off_peak_download_kbps: 0,
  pause_on_battery: true,
  after_queue_action: "none"
};

export function App() {
  const [section, setSection] = useState<NavSection>("games");
  const [searchOpen, setSearchOpen] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");
  const [selectedTileId, setSelectedTileId] = useState<string>(WELCOME_TILE_ID);
  const [initialLoaded, setInitialLoaded] = useState(false);
  const [selectionInitialized, setSelectionInitialized] = useState(false);
  const [hubExpanded, setHubExpanded] = useState(false);
  const [focusZone, setFocusZone] = useState<HomeFocusZone>("rail");
  const [topBarFocusIdx, setTopBarFocusIdx] = useState(0);
  const [hubRefreshVersion, setHubRefreshVersion] = useState(0);
  const [welcomeBackdrop, setWelcomeBackdrop] = useState<WelcomeBackdropMode>(
    () => loadWelcomeHubConfig(1).backdrop
  );
  const [customWelcomeWallpaper, setCustomWelcomeWallpaper] = useState<string | null>(
    () => loadCustomWelcomeWallpaper()
  );
  const shellRef = useRef<HTMLDivElement | null>(null);
  const hubScrollRef = useRef<HTMLDivElement | null>(null);
  const keyboardOverlayRef = useRef<LocalOverlayHandlers | null>(null);
  const localOverlayRef = useRef<LocalOverlayHandlers | null>(null);
  const localOverlayStackRef = useRef<LocalOverlayHandlers[]>([]);
  const modalNavRef = useRef<NavigationHandlers | null>(null);
  const homeNavRef = useRef<NavigationHandlers | null>(null);

  const registerKeyboardOverlay = useCallback(
    (handlers: LocalOverlayHandlers | null) => {
      keyboardOverlayRef.current = handlers;
    },
    []
  );

  const registerLocalOverlay = useCallback(
    (handlers: LocalOverlayHandlers | null) => {
      const stack = localOverlayStackRef.current;
      if (handlers) {
        stack.push(handlers);
        localOverlayRef.current = handlers;
      } else {
        stack.pop();
        localOverlayRef.current =
          stack.length > 0 ? stack[stack.length - 1] : null;
      }
    },
    []
  );

  const registerModalNav = useCallback(
    (handlers: NavigationHandlers | null) => {
      modalNavRef.current = handlers;
    },
    []
  );

  const registerHomeNav = useCallback(
    (handlers: NavigationHandlers | null) => {
      homeNavRef.current = handlers;
    },
    []
  );

  const handleSetHubExpanded = useCallback((expanded: boolean) => {
    setHubExpanded(expanded);
  }, []);

  const handleHubScrollProgress = useCallback((progress: number) => {
    const clamped = Math.min(1, Math.max(0, progress));
    shellRef.current?.style.setProperty("--hub-scroll-progress", clamped.toFixed(4));
  }, []);

  const [windowChrome, setWindowChrome] = useState<WindowChromeInfoView>(() => {
    const isMac =
      typeof navigator !== "undefined" &&
      /mac|iphone|ipad/i.test(navigator.platform || navigator.userAgent);
    return {
      platform: isMac ? "macos" : "windows",
      custom_controls: !isMac,
      macos_overlay_inset: isMac
    };
  });

  const [sources, setSources] = useState<SourceView[]>([]);
  const [catalog, setCatalog] = useState<CatalogEntryView[]>([]);
  const [storeTotalCount, setStoreTotalCount] = useState<number | null>(null);
  const [featuredStoreGames, setFeaturedStoreGames] = useState<StoreGameGroupView[]>([]);
  const [installedGames, setInstalledGames] = useState<InstalledGameView[]>([]);
  const [wishlist, setWishlist] = useState<WishlistEntryView[]>([]);
  const [gameUpdates, setGameUpdates] = useState<GameUpdateNoticeView[]>([]);
  const [downloads, setDownloads] = useState<DownloadView[]>([]);
  const [speedHistory, setSpeedHistory] = useState<SpeedSample[]>([]);
  const [isFullscreen, setIsFullscreen] = useState(false);
  const [uploadPeers, setUploadPeers] = useState<UploadPeerView[]>([]);
  const [lanPeers, setLanPeers] = useState<LanPeerView[]>([]);
  const [pendingTransferOffers, setPendingTransferOffers] = useState<
    TransferOfferView[]
  >([]);
  const [libraryFolders, setLibraryFolders] = useState<LibraryFolderView[]>([]);
  const [social, setSocial] = useState<SocialStateView | null>(null);
  const [unreadChatCounts, setUnreadChatCounts] = useState<UnreadChatCountsView>({
    total: 0,
    by_peer: {}
  });
  const [incomingChatMessage, setIncomingChatMessage] =
    useState<ChatMessageView | null>(null);
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [downloadSchedule, setDownloadSchedule] =
    useState<DownloadScheduleSettings>(DEFAULT_DOWNLOAD_SCHEDULE);
  const [powerStatus, setPowerStatus] = useState<SystemPowerStatusView | null>(
    null
  );
  const [powerCountdown, setPowerCountdown] =
    useState<PowerActionCountdownEvent | null>(null);
  const [launchWarningTarget, setLaunchWarningTarget] =
    useState<LaunchSafetyWarningTarget | null>(null);
  const verifiedLaunchCacheRef = useRef<Set<string>>(new Set());
  const installedGamesRef = useRef<InstalledGameView[]>(installedGames);
  installedGamesRef.current = installedGames;
  const [autostartEnabled, setAutostartEnabled] = useState(false);
  const [daemonStatus, setDaemonStatus] = useState<DaemonStatus>(DEFAULT_DAEMON);
  const [shareInfo, setShareInfo] = useState<ShareInfo | null>(null);
  const [syncingAll, setSyncingAll] = useState(false);

  const [storeOpen, setStoreOpen] = useState(false);
  const [storeInitialSearch, setStoreInitialSearch] = useState("");
  const [storeSearchNonce, setStoreSearchNonce] = useState(0);
  const [storeInitialSourceUrl, setStoreInitialSourceUrl] = useState("");
  const [storeSourceNonce, setStoreSourceNonce] = useState(0);
  const [storeSheetGame, setStoreSheetGame] = useState<StoreGameGroupView | null>(null);
  const [lastHydratedStoreGroup, setLastHydratedStoreGroup] =
    useState<StoreGameGroupView | null>(null);
  const [allGamesOpen, setAllGamesOpen] = useState(false);
  const [downloadsOpen, setDownloadsOpen] = useState(false);
  const [friendsOpen, setFriendsOpen] = useState(false);
  const [friendsInitialPeerCode, setFriendsInitialPeerCode] = useState("");
  const [friendsPeerNonce, setFriendsPeerNonce] = useState(0);
  const [trophiesOpen, setTrophiesOpen] = useState(false);
  const [trophiesInitialTab, setTrophiesInitialTab] =
    useState<TrophyShowcaseTab>("games");
  const [mediaGalleryOpen, setMediaGalleryOpen] = useState(false);
  const [localTorrentPath, setLocalTorrentPath] = useState<string | null>(null);
  const [pendingDeepLink, setPendingDeepLink] = useState<DeepLinkPayloadView | null>(
    null
  );
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [onboardingOpen, setOnboardingOpen] = useState(false);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  const onboardingAutoCheckedRef = useRef(false);
  const [controlCenterOpen, setControlCenterOpen] = useState(false);
  const [commandPaletteOpen, setCommandPaletteOpen] = useState(false);
  const [virtualKeyboard, setVirtualKeyboard] =
    useState<VirtualKeyboardConfig | null>(null);
  const [moonlightStatus, setMoonlightStatus] =
    useState<MoonlightStatusView | null>(null);
  const [settingsInitialSection, setSettingsInitialSection] =
    useState<SettingsSection>("storage");
  const [addGameOpen, setAddGameOpen] = useState(false);
  const [addGameInitialTab, setAddGameInitialTab] =
    useState<AddGameModalTab>("single");
  const [soundOnQueueComplete, setSoundOnQueueComplete] = useState<boolean>(() =>
    loadQueueCompleteSoundPref()
  );
  const [detailGame, setDetailGame] = useState<GameDetailView | null>(null);
  const [detailLoading, setDetailLoading] = useState(false);
  const [installTarget, setInstallTarget] = useState<InstallDialogTarget | null>(null);
  const [propertiesTarget, setPropertiesTarget] = useState<{
    game: InstalledGameView;
    tab: PropertiesTab;
  } | null>(null);
  const [pinnedNotes, setPinnedNotes] = useState<PinnedNotesState | null>(null);
  const [pendingSaveConflicts, setPendingSaveConflicts] = useState<
    SaveConflictView[]
  >([]);
  const [activeSaveConflict, setActiveSaveConflict] =
    useState<SaveConflictView | null>(null);
  const initialConflictsPoppedRef = useRef(false);
  const [trophyNotification, setTrophyNotification] =
    useState<TrophyNotification | null>(null);
  const [toasts, setToasts] = useState<ToastItem[]>([]);

  const updater = useUpdater();

  const pushToast = useCallback((tone: ToastItem["tone"], message: string) => {
    const id = Date.now() + Math.floor(Math.random() * 1000);
    setToasts((prev) => [...prev.slice(-3), { id, tone, message }]);
    window.setTimeout(() => {
      setToasts((prev) => prev.filter((item) => item.id !== id));
    }, 4200);
  }, []);

  const trophyToastSeqRef = useRef(0);
  const lastTrophyChimeAtRef = useRef(0);
  const gameUpdateProgressRef = useRef<(event: GameUpdateProgressEvent) => void>(
    () => {}
  );
  const deepLinkHandlerRef = useRef<(payload: DeepLinkPayloadView) => void>(
    () => {}
  );
  const postExitSyncHandlerRef = useRef<(event: PostExitSyncStatusEvent) => void>(
    () => {}
  );
  const trayLaunchHandlerRef = useRef<(event: TrayLaunchGameEvent) => void>(
    () => {}
  );

  const showTrophyToast = useCallback((gameTitle: string, trophy: TrophyView) => {
    trophyToastSeqRef.current += 1;
    const id = trophyToastSeqRef.current;
    const now = Date.now();
    if (now - lastTrophyChimeAtRef.current >= 320) {
      lastTrophyChimeAtRef.current = now;
      playTrophyUnlock();
    }
    setTrophyNotification({ id, gameTitle, trophy });
    window.setTimeout(() => {
      setTrophyNotification((prev) => (prev && prev.id === id ? null : prev));
    }, 5200);
  }, []);

  const refreshStoreSummary = useCallback(async () => {
    try {
      const page = await api.searchStoreCatalog({
        sort: "recent",
        limit: 4,
        offset: 0
      });
      setStoreTotalCount(page.total_count);
      setFeaturedStoreGames(page.items);
    } catch {
      return;
    }
  }, []);

  const refreshAll = useCallback(async () => {
    const [
      nextSources,
      nextCatalog,
      nextInstalled,
      nextDownloads,
      nextSettings,
      nextDaemon,
      nextShare,
      nextFolders,
      nextPeers,
      nextSocial,
      nextAutostart,
      nextStorePage,
      nextUnreadChat,
      nextWishlist,
      nextGameUpdates,
      nextSaveConflicts,
      nextDownloadSchedule,
      nextPowerStatus,
      nextMoonlightStatus,
      nextLanPeers,
      nextPendingTransferOffers
    ] = await Promise.all([
      api.listSources(),
      api.listCatalog(),
      api.listInstalledGames(),
      api.listDownloads(),
      api.getSettings(),
      api.getDaemonStatus(),
      api.getShareInfo(),
      api.listLibraryFolders().catch(() => []),
      api.listActiveUploadPeers().catch(() => []),
      api.getSocialState().catch(() => null),
      api.getAutostartEnabled().catch(() => false),
      api
        .searchStoreCatalog({ sort: "recent", limit: 4, offset: 0 })
        .catch(() => null),
      api.getUnreadChatCounts().catch(() => ({ total: 0, by_peer: {} })),
      api.listWishlist().catch(() => []),
      api.checkGameUpdates().catch(() => []),
      api.listPendingSaveConflicts().catch(() => []),
      api.getDownloadSchedule().catch(() => DEFAULT_DOWNLOAD_SCHEDULE),
      api.getSystemPowerStatus().catch(() => null),
      api.getMoonlightStatus().catch(() => null),
      api.listLanPeers().catch(() => []),
      api.listPendingTransferOffers().catch(() => [])
    ]);

    setSources(nextSources);
    setCatalog(nextCatalog);
    setInstalledGames(nextInstalled);
    setDownloads(nextDownloads);
    setSettings(nextSettings);
    setDownloadSchedule(nextDownloadSchedule);
    setPowerStatus(nextPowerStatus);
    setMoonlightStatus(nextMoonlightStatus);
    setLanPeers(nextLanPeers);
    setPendingTransferOffers(nextPendingTransferOffers);
    if (
      nextPowerStatus &&
      nextPowerStatus.pending_countdown_secs !== null &&
      nextPowerStatus.pending_countdown_secs > 0 &&
      (nextPowerStatus.after_queue_action === "sleep" ||
        nextPowerStatus.after_queue_action === "shutdown")
    ) {
      setPowerCountdown({
        action: nextPowerStatus.after_queue_action,
        remaining_secs: nextPowerStatus.pending_countdown_secs
      });
    }
    setDaemonStatus(nextDaemon);
    setShareInfo(nextShare);
    setLibraryFolders(nextFolders);
    setUploadPeers(nextPeers);
    setSocial(nextSocial);
    setAutostartEnabled(nextAutostart);
    setUnreadChatCounts(nextUnreadChat);
    setWishlist(nextWishlist);
    setGameUpdates(nextGameUpdates);
    setPendingSaveConflicts(nextSaveConflicts);
    if (!initialConflictsPoppedRef.current && nextSaveConflicts.length > 0) {
      initialConflictsPoppedRef.current = true;
      setActiveSaveConflict(nextSaveConflicts[0]);
    }
    if (nextStorePage) {
      setStoreTotalCount(nextStorePage.total_count);
      setFeaturedStoreGames(nextStorePage.items);
    }
    setHubRefreshVersion((v) => v + 1);
  }, []);

  useEffect(() => {
    let active = true;
    api
      .getWindowChromeInfo()
      .then((info) => {
        if (active && info) {
          setWindowChrome(info);
        }
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, []);

  useEffect(() => {
    if (section !== "games") {
      handleHubScrollProgress(0);
    }
  }, [section, handleHubScrollProgress]);

  useEffect(() => {
    refreshAll()
      .catch((error) => {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Failed to initialize Peerdeck state."
        );
      })
      .finally(() => {
        setInitialLoaded(true);
      });
  }, [refreshAll, pushToast]);

  useEffect(() => {
    if (!initialLoaded || onboardingAutoCheckedRef.current) {
      return;
    }
    onboardingAutoCheckedRef.current = true;
    let done = false;
    try {
      done = window.localStorage.getItem("peerdeck_onboarding_done") === "1";
    } catch {
      done = false;
    }
    if (!done && installedGames.length === 0 && sources.length === 0) {
      setOnboardingOpen(true);
    }
  }, [initialLoaded, installedGames.length, sources.length]);

  useEffect(() => {
    let active = true;
    const unlisteners: Array<() => void> = [];

    const register = (unsub: () => void) => {
      if (!active) {
        unsub();
      } else {
        unlisteners.push(unsub);
      }
    };

    const bind = async () => {
      register(
        await api.subscribeDownloads((items) => {
          if (active) {
            setDownloads(items);
          }
        })
      );
      register(
        await api.subscribeSources((items) => {
          if (active) {
            setSources(items);
            setHubRefreshVersion((v) => v + 1);
            api
              .listCatalog()
              .then((nextCatalog) => {
                if (active) {
                  setCatalog(nextCatalog);
                }
              })
              .catch(() => {});
            api
              .getShareInfo()
              .then((info) => {
                if (active) {
                  setShareInfo(info);
                }
              })
              .catch(() => {});
            refreshStoreSummary().catch(() => {});
            api
              .checkGameUpdates()
              .then((updates) => {
                if (active) {
                  setGameUpdates(updates);
                }
              })
              .catch(() => {});
          }
        })
      );
      register(
        await api.subscribeLibrary((items) => {
          if (active) {
            setInstalledGames(items);
            setHubRefreshVersion((v) => v + 1);
            api
              .listCatalog()
              .then((nextCatalog) => {
                if (active) {
                  setCatalog(nextCatalog);
                }
              })
              .catch(() => {});
            api
              .listLibraryFolders()
              .then((nextFolders) => {
                if (active) {
                  setLibraryFolders(nextFolders);
                }
              })
              .catch(() => {});
            refreshStoreSummary().catch(() => {});
            api
              .checkGameUpdates()
              .then((updates) => {
                if (active) {
                  setGameUpdates(updates);
                }
              })
              .catch(() => {});
          }
        })
      );
      register(
        await api.subscribeTrophyUnlocked((payload) => {
          if (active) {
            showTrophyToast(payload.gameTitle, payload.trophy);
          }
        })
      );
      register(
        await api.subscribeChatMessageReceived((message) => {
          if (!active) {
            return;
          }
          if (!message.is_self) {
            playFocusTick();
          }
          setIncomingChatMessage(message);
          api
            .getUnreadChatCounts()
            .then((counts) => {
              if (active) {
                setUnreadChatCounts(counts);
              }
            })
            .catch(() => {});
        })
      );
      register(
        await api.subscribeUnreadChatUpdated((counts) => {
          if (active) {
            setUnreadChatCounts(counts);
          }
        })
      );
      register(
        await api.subscribeSaveConflictDetected((conflict) => {
          if (!active) {
            return;
          }
          setPendingSaveConflicts((prev) => [
            conflict,
            ...prev.filter((item) => item.game_id !== conflict.game_id)
          ]);
          setActiveSaveConflict((prev) => prev ?? conflict);
        })
      );
      register(
        await api.subscribeGameUpdateProgress((progress) => {
          if (active) {
            gameUpdateProgressRef.current(progress);
          }
        })
      );
      register(
        await api.subscribeDeepLink((payload) => {
          if (active) {
            deepLinkHandlerRef.current(payload);
          }
        })
      );
      register(
        await api.subscribePowerActionCountdown((payload) => {
          if (!active) {
            return;
          }
          if (payload.remaining_secs > 0) {
            setPowerCountdown(payload);
          } else {
            setPowerCountdown(null);
          }
        })
      );
      register(
        await api.subscribePostExitSyncStatus((event) => {
          if (active) {
            postExitSyncHandlerRef.current(event);
          }
        })
      );
      register(
        await api.subscribeTrayLaunchGame((payload) => {
          if (active) {
            trayLaunchHandlerRef.current(payload);
          }
        })
      );
      register(
        await api.subscribeIncomingTransferOffer((offer) => {
          if (!active) {
            return;
          }
          playFocusTick();
          setPendingTransferOffers((prev) => [
            offer,
            ...prev.filter((item) => item.offer_id !== offer.offer_id)
          ]);
        })
      );
      register(
        await api.subscribeTransferOffersUpdated((offers) => {
          if (active) {
            setPendingTransferOffers(offers);
          }
        })
      );
    };

    bind().catch(() => {});

    api
      .takePendingDeepLinks()
      .then((pending) => {
        if (!active || pending.length === 0) {
          return;
        }
        for (const payload of pending) {
          deepLinkHandlerRef.current(payload);
        }
      })
      .catch(() => {});

    return () => {
      active = false;
      for (const unlisten of unlisteners) {
        unlisten();
      }
    };
  }, [showTrophyToast, refreshStoreSummary]);

  useEffect(() => {
    const refreshLanPeers = () => {
      api
        .listLanPeers()
        .then(setLanPeers)
        .catch(() => {});
    };
    const id = window.setInterval(refreshLanPeers, 10000);
    return () => window.clearInterval(id);
  }, []);

  useEffect(() => {
    if (section !== "host") {
      return;
    }
    const refreshHost = () => {
      api
        .listActiveUploadPeers()
        .then(setUploadPeers)
        .catch(() => {});
      api
        .getShareInfo()
        .then(setShareInfo)
        .catch(() => {});
      api
        .listLanPeers()
        .then(setLanPeers)
        .catch(() => {});
    };
    refreshHost();
    const id = window.setInterval(refreshHost, 4000);
    return () => window.clearInterval(id);
  }, [section]);

  const unifiedGames = useMemo(
    () => buildUnifiedGames(installedGames, catalog, searchQuery),
    [installedGames, catalog, searchQuery]
  );

  const allUnifiedGames = useMemo(
    () => buildUnifiedGames(installedGames, catalog, ""),
    [installedGames, catalog]
  );

  const homeTiles = useMemo(() => buildHomeTiles(unifiedGames), [unifiedGames]);

  useEffect(() => {
    if (!initialLoaded) {
      return;
    }
    if (!selectionInitialized) {
      setSelectedTileId(
        sources.length > 0 || unifiedGames.length > 0
          ? WELCOME_TILE_ID
          : STORE_TILE_ID
      );
      setSelectionInitialized(true);
      return;
    }
    if (!homeTiles.some((tile) => tile.id === selectedTileId)) {
      setSelectedTileId(
        unifiedGames[0]?.key ??
          (sources.length > 0 ? WELCOME_TILE_ID : STORE_TILE_ID)
      );
    }
  }, [
    initialLoaded,
    homeTiles,
    selectedTileId,
    selectionInitialized,
    unifiedGames,
    sources.length
  ]);

  const activeTile = useMemo(
    () => homeTiles.find((tile) => tile.id === selectedTileId) ?? homeTiles[0],
    [homeTiles, selectedTileId]
  );

  const activeHeroGame = activeTile?.kind === "game" ? activeTile.game : null;

  const openGameDetail = useCallback(
    async (sourceId: string, gameId: string) => {
      setDetailLoading(true);
      try {
        const detail = await api.getGameDetail(sourceId, gameId);
        setDetailGame(detail);
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Unable to load game details."
        );
      } finally {
        setDetailLoading(false);
      }
    },
    [pushToast]
  );

  const handleConfirmInstall = useCallback(
    async (
      target: InstallDialogTarget,
      folderId: string | null
    ): Promise<boolean> => {
      try {
        if (target.kind === "external" && target.downloadKey) {
          await api.installExternalGame(
            target.downloadKey,
            target.uriIndex ?? 0,
            folderId,
            target.onlyFiles ?? null
          );
          setDownloads(await api.listDownloads());
          pushToast("success", `Installing ${target.title}...`);
          return true;
        }
        const dl = await api.installGame(target.sourceId, target.gameId, folderId);
        setDownloads(await api.listDownloads());
        setDetailGame(null);
        pushToast("success", `Downloading ${dl.title}`);
        return true;
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Download failed."
        );
        return false;
      }
    },
    [pushToast]
  );

  const handleRequestDownload = useCallback(
    async (target: InstallDialogTarget, explicitFolderId?: string | null) => {
      if (explicitFolderId) {
        await handleConfirmInstall(target, explicitFolderId);
        return;
      }
      if (libraryFolders.length <= 1) {
        await handleConfirmInstall(target, libraryFolders[0]?.folder_id ?? null);
      } else {
        setInstallTarget(target);
      }
    },
    [libraryFolders, handleConfirmInstall]
  );

  const handleInstallPeerdeckOption = useCallback(
    async (
      option: DownloadOptionView,
      group: StoreGameGroupView,
      targetFolderId?: string | null
    ) => {
      if (!option.game_id) {
        return;
      }
      await handleRequestDownload(
        {
          kind: "peerdeck",
          sourceId: option.source_id,
          gameId: option.game_id,
          title: group.title,
          version: "latest",
          sizeBytes: option.file_size_bytes || group.best_size_bytes,
          needsExtractionHeadroom: false
        },
        targetFolderId
      );
    },
    [handleRequestDownload]
  );

  const handleInstallExternalOption = useCallback(
    async (
      downloadKey: string,
      uriIndex: number,
      option: DownloadOptionView | null,
      group: StoreGameGroupView,
      onlyFiles?: number[] | null,
      targetFolderId?: string | null
    ) => {
      await handleRequestDownload(
        {
          kind: "external",
          sourceId: option?.source_id ?? group.primary_source_id,
          gameId: option?.option_id ?? group.primary_game_id ?? downloadKey,
          downloadKey,
          uriIndex,
          onlyFiles: onlyFiles ?? null,
          title: group.title,
          version: "external",
          sizeBytes: option?.file_size_bytes ?? group.best_size_bytes,
          needsExtractionHeadroom: option
            ? classifyReleaseDelivery(option) !== "instant"
            : !group.has_instant_play
        },
        targetFolderId
      );
    },
    [handleRequestDownload]
  );

  const handleDownloadUnified = useCallback(
    async (game: UnifiedGameItem) => {
      await handleRequestDownload({
        sourceId: game.sourceId,
        gameId: game.gameId,
        title: game.title,
        version: game.version,
        sizeBytes: game.sizeBytes
      });
    },
    [handleRequestDownload]
  );

  useEffect(() => {
    if (!downloadsOpen) {
      return;
    }
    let active = true;
    const refreshPower = () => {
      api
        .getSystemPowerStatus()
        .then((status) => {
          if (active) {
            setPowerStatus(status);
          }
        })
        .catch(() => {});
    };
    refreshPower();
    const id = window.setInterval(refreshPower, 5000);
    return () => {
      active = false;
      window.clearInterval(id);
    };
  }, [downloadsOpen]);

  const executeLaunch = useCallback(
    async (sourceId: string, gameId: string) => {
      playConfirmChime();
      try {
        const result = await api.launchGame(sourceId, gameId);
        if (result.launched) {
          setInstalledGames(await api.listInstalledGames());
          pushToast("success", result.message);
        } else {
          pushToast("error", result.message);
        }
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Unable to launch game."
        );
      }
    },
    [pushToast]
  );

  const handleLaunch = useCallback(
    async (sourceId: string, gameId: string) => {
      const targetGame = installedGamesRef.current.find(
        (item) => item.source_id === sourceId && item.game_id === gameId
      );
      const cacheKey = `${sourceId}::${gameId}`;
      const needsSafetyCheck =
        !verifiedLaunchCacheRef.current.has(cacheKey) ||
        targetGame?.trust_status === "external" ||
        (targetGame !== undefined && targetGame.trust_status !== "verified");

      if (needsSafetyCheck) {
        try {
          const report = await api.scanGameExecutableSafety(gameId);
          if (report.risk_level === "warning") {
            setLaunchWarningTarget({
              sourceId,
              gameId,
              title: targetGame?.title ?? gameId,
              report
            });
            return;
          }
          if (report.risk_level === "clean") {
            verifiedLaunchCacheRef.current.add(cacheKey);
          }
        } catch {
          void 0;
        }
      }

      await executeLaunch(sourceId, gameId);
    },
    [executeLaunch]
  );

  const handleLaunchAnyway = useCallback(
    async (target: LaunchSafetyWarningTarget) => {
      setLaunchWarningTarget(null);
      await executeLaunch(target.sourceId, target.gameId);
    },
    [executeLaunch]
  );

  const handleChangeAfterQueueAction = useCallback(
    async (action: AfterQueueAction) => {
      try {
        const saved = await api.updateDownloadSchedule({
          ...downloadSchedule,
          after_queue_action: action
        });
        setDownloadSchedule(saved);
        const refreshedPower = await api.getSystemPowerStatus().catch(() => null);
        if (refreshedPower) {
          setPowerStatus(refreshedPower);
        }
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error
            ? error.message
            : "Failed to update after-queue power action."
        );
      }
    },
    [downloadSchedule, pushToast]
  );

  const handleCancelPowerCountdown = useCallback(async () => {
    try {
      await api.cancelPowerActionCountdown();
      setPowerCountdown(null);
      playBackTick();
      pushToast("info", translate(getUiLanguage(), "power.cancelledToast"));
    } catch (error) {
      setPowerCountdown(null);
      pushToast(
        "error",
        error instanceof Error
          ? error.message
          : "Failed to cancel power action countdown."
      );
    }
  }, [pushToast]);

  const handleToggleFavorite = useCallback(
    async (game: InstalledGameView) => {
      try {
        const existing = await api.getGameProperties(game.source_id, game.game_id);
        const nextFavorite = !existing.favorite;
        await api.updateGameProperties({
          ...existing,
          favorite: nextFavorite
        });
        await refreshAll();
        const lang = getUiLanguage();
        pushToast(
          "success",
          `${game.title}: ${translate(
            lang,
            nextFavorite
              ? "library.addedToFavorites"
              : "library.removedFromFavorites"
          )}`
        );
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Failed to update favorite."
        );
      }
    },
    [refreshAll, pushToast]
  );

  const handleUpdateGameCollections = useCallback(
    async (game: InstalledGameView, nextCollections: string[]) => {
      try {
        const cleaned: string[] = [];
        const seen = new Set<string>();
        for (const raw of nextCollections) {
          const trimmed = raw.trim();
          const key = trimmed.toLowerCase();
          if (trimmed && !seen.has(key)) {
            seen.add(key);
            cleaned.push(trimmed);
          }
        }
        const existing = await api.getGameProperties(game.source_id, game.game_id);
        await api.updateGameProperties({
          ...existing,
          collections: cleaned
        });
        await refreshAll();
        const lang = getUiLanguage();
        pushToast(
          "success",
          `${game.title}: ${translate(lang, "collections.updatedToast")}`
        );
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Failed to update collections."
        );
      }
    },
    [refreshAll, pushToast]
  );

  const openTrophiesShowcase = useCallback((tab: TrophyShowcaseTab = "games") => {
    playConfirmChime();
    setTrophiesInitialTab(tab);
    setTrophiesOpen(true);
  }, []);

  const handlePickLocalTorrent = useCallback(async () => {
    try {
      const picked = await api.pickTorrentFile();
      if (!picked) {
        return;
      }
      playConfirmChime();
      setLocalTorrentPath(picked);
    } catch (error) {
      pushToast(
        "error",
        error instanceof Error ? error.message : "Unable to select .torrent file."
      );
    }
  }, [pushToast]);

  const handleLocalTorrentInstalled = useCallback(
    async (download: DownloadView) => {
      setDownloads(await api.listDownloads());
      setDownloadsOpen(true);
      const lang = getUiLanguage();
      pushToast(
        "success",
        `${translate(lang, "torrent.startedToast")}: ${download.title}`
      );
    },
    [pushToast]
  );

  const handlePauseDownload = useCallback(
    async (downloadId: string) => {
      try {
        await api.pauseDownload(downloadId);
        setDownloads(await api.listDownloads());
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Unable to pause transfer."
        );
      }
    },
    [pushToast]
  );

  const handleResumeDownload = useCallback(
    async (downloadId: string) => {
      try {
        await api.resumeDownload(downloadId);
        setDownloads(await api.listDownloads());
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Unable to resume transfer."
        );
      }
    },
    [pushToast]
  );

  const handleCancelDownload = useCallback(
    async (downloadId: string) => {
      try {
        await api.cancelAndRemoveDownload(downloadId);
        setDownloads(await api.listDownloads());
        pushToast("info", "Transfer removed.");
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Unable to cancel transfer."
        );
      }
    },
    [pushToast]
  );

  const handlePauseAllDownloads = useCallback(async () => {
    try {
      const updated = await api.pauseAllDownloads();
      setDownloads(updated);
      playFocusTick();
      pushToast("info", translate(getUiLanguage(), "downloads.pausedAllToast"));
    } catch (error) {
      pushToast(
        "error",
        error instanceof Error ? error.message : "Unable to pause downloads."
      );
    }
  }, [pushToast]);

  const handleResumeAllDownloads = useCallback(async () => {
    try {
      const updated = await api.resumeAllDownloads();
      setDownloads(updated);
      playConfirmChime();
      pushToast("success", translate(getUiLanguage(), "downloads.resumedAllToast"));
    } catch (error) {
      pushToast(
        "error",
        error instanceof Error ? error.message : "Unable to resume downloads."
      );
    }
  }, [pushToast]);

  const handleMoveDownloadInQueue = useCallback(
    async (downloadId: string, direction: "up" | "down") => {
      try {
        const updated = await api.moveDownloadInQueue(downloadId, direction);
        setDownloads(updated);
        playFocusTick();
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Unable to reorder queue."
        );
      }
    },
    [pushToast]
  );

  const handleSetDownloadPriority = useCallback(
    async (downloadId: string, priority: "high" | "normal") => {
      try {
        const updated = await api.setDownloadPriority(downloadId, priority);
        setDownloads(updated);
        playFocusTick();
        pushToast(
          "info",
          translate(
            getUiLanguage(),
            priority === "high"
              ? "downloads.priorityHighToast"
              : "downloads.priorityNormalToast"
          )
        );
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error
            ? error.message
            : "Unable to update download priority."
        );
      }
    },
    [pushToast]
  );

  const handleSwitchDownloadMirror = useCallback(
    async (
      downloadId: string,
      newUri: string,
      newSourceId: string,
      newSourceName: string
    ) => {
      try {
        await api.switchDownloadMirror(
          downloadId,
          newUri,
          newSourceId,
          newSourceName
        );
        setDownloads(await api.listDownloads());
        playConfirmChime();
        pushToast(
          "success",
          `${translate(getUiLanguage(), "downloads.switchedMirror")}: ${newSourceName}`
        );
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error
            ? error.message
            : "Unable to switch download mirror."
        );
      }
    },
    [pushToast]
  );

  const handleOpenDownloadFolder = useCallback(
    async (item: DownloadView) => {
      try {
        await api.openGameFolder(item.source_id, item.game_id);
        pushToast("info", item.title);
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Unable to open folder."
        );
      }
    },
    [pushToast]
  );

  const handleToggleSoundOnQueueComplete = useCallback((enabled: boolean) => {
    setSoundOnQueueComplete(enabled);
    saveQueueCompleteSoundPref(enabled);
  }, []);

  const handleVerifyAll = useCallback(
    async (game: InstalledGameView) => {
      try {
        const result = await api.verifyAllGameFiles(game.source_id, game.game_id);
        pushToast(result.ok ? "success" : "error", result.message);
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Verification failed."
        );
      }
    },
    [pushToast]
  );

  const handleOpenFolder = useCallback(
    async (game: InstalledGameView) => {
      try {
        await api.openGameFolder(game.source_id, game.game_id);
        pushToast("info", `Opened ${game.install_path}`);
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Unable to open folder."
        );
      }
    },
    [pushToast]
  );

  const handleUninstallGame = useCallback(
    async (sourceId: string, gameId: string) => {
      try {
        await api.uninstallGame(sourceId, gameId);
        await refreshAll();
        pushToast("info", "Game uninstalled.");
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Failed to uninstall game."
        );
      }
    },
    [refreshAll, pushToast]
  );

  const handleUnshareGame = useCallback(
    async (game: InstalledGameView) => {
      try {
        await api.unshareLocalGame(game.game_id);
        await refreshAll();
        pushToast("info", `${game.title} is no longer shared.`);
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Failed to unshare game."
        );
      }
    },
    [refreshAll, pushToast]
  );

  const handleGamesAdded = useCallback(
    async (entries: CatalogEntryView[]) => {
      await refreshAll();
      if (entries.length === 1) {
        pushToast("success", `${entries[0].title} added and ready to share.`);
      } else if (entries.length > 1) {
        pushToast("success", `Imported ${entries.length} games.`);
      }
    },
    [refreshAll, pushToast]
  );

  const handleTogglePinNotes = useCallback(
    async (game: InstalledGameView, overrideNotes?: string) => {
      if (pinnedNotes && pinnedNotes.gameId === game.game_id) {
        setPinnedNotes(null);
        return;
      }
      try {
        const loaded =
          overrideNotes !== undefined
            ? overrideNotes
            : (await api.getGameProperties(game.source_id, game.game_id)).notes;
        setPinnedNotes({
          sourceId: game.source_id,
          gameId: game.game_id,
          gameTitle: game.title,
          notes: loaded
        });
      } catch {
        setPinnedNotes({
          sourceId: game.source_id,
          gameId: game.game_id,
          gameTitle: game.title,
          notes: ""
        });
      }
    },
    [pinnedNotes]
  );

  const handleSavePinnedNotes = useCallback(
    async (nextNotes: string) => {
      if (!pinnedNotes) {
        return;
      }
      if (!pinnedNotes.sourceId || !pinnedNotes.gameId) {
        setPinnedNotes((prev) => (prev ? { ...prev, notes: nextNotes } : null));
        return;
      }
      try {
        const existing = await api.getGameProperties(
          pinnedNotes.sourceId,
          pinnedNotes.gameId
        );
        await api.updateGameProperties({ ...existing, notes: nextNotes });
        setPinnedNotes((prev) => (prev ? { ...prev, notes: nextNotes } : null));
        setHubRefreshVersion((v) => v + 1);
        pushToast("success", `Saved notes for ${pinnedNotes.gameTitle}.`);
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Failed to save notes."
        );
      }
    },
    [pinnedNotes, pushToast]
  );

  const handleToggleCompanionOverlay = useCallback(async () => {
    if (pinnedNotes) {
      playBackTick();
      setPinnedNotes(null);
      return;
    }
    playConfirmChime();
    const heroInstalled =
      activeHeroGame?.installed
        ? installedGames.find(
            (g) =>
              g.source_id === activeHeroGame.sourceId &&
              g.game_id === activeHeroGame.gameId
          ) ?? null
        : null;
    const targetGame =
      heroInstalled ??
      [...installedGames].sort((a, b) => {
        const ta = a.last_played_at ? Date.parse(a.last_played_at) : 0;
        const tb = b.last_played_at ? Date.parse(b.last_played_at) : 0;
        return tb - ta;
      })[0] ??
      null;

    if (!targetGame) {
      setPinnedNotes({
        sourceId: "",
        gameId: "",
        gameTitle: translate(getUiLanguage(), "overlay.title"),
        notes: ""
      });
      return;
    }

    try {
      const loaded = await api.getGameProperties(
        targetGame.source_id,
        targetGame.game_id
      );
      setPinnedNotes({
        sourceId: targetGame.source_id,
        gameId: targetGame.game_id,
        gameTitle: targetGame.title,
        notes: loaded.notes
      });
    } catch {
      setPinnedNotes({
        sourceId: targetGame.source_id,
        gameId: targetGame.game_id,
        gameTitle: targetGame.title,
        notes: ""
      });
    }
  }, [pinnedNotes, activeHeroGame, installedGames]);

  const handleResolveActiveSaveConflict = useCallback(
    async (choice: "local" | "remote") => {
      if (!activeSaveConflict) {
        return;
      }
      const targetGameId = activeSaveConflict.game_id;
      try {
        const res = await api.resolveSaveConflict(targetGameId, choice);
        const remaining = pendingSaveConflicts.filter(
          (item) => item.game_id !== targetGameId
        );
        setPendingSaveConflicts(remaining);
        setActiveSaveConflict(remaining[0] ?? null);
        setHubRefreshVersion((v) => v + 1);
        pushToast("success", res.message);
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Conflict resolution failed."
        );
      }
    },
    [activeSaveConflict, pendingSaveConflicts, pushToast]
  );

  const handleSyncAll = useCallback(async () => {
    setSyncingAll(true);
    try {
      const results = await api.syncAllSources();
      await refreshAll();
      pushToast("success", `Refreshed ${results.length} sources.`);
    } catch (error) {
      pushToast(
        "error",
        error instanceof Error ? error.message : "Source refresh failed."
      );
    } finally {
      setSyncingAll(false);
    }
  }, [refreshAll, pushToast]);

  const handleSyncSource = useCallback(
    async (sourceId: string) => {
      try {
        const result = await api.syncSource(sourceId);
        await refreshAll();
        pushToast("success", `${result.source_name} updated.`);
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Failed to refresh source."
        );
      }
    },
    [refreshAll, pushToast]
  );

  const handleAddIroh = useCallback(
    async (code: string) => {
      const created = await api.addSourceIroh(code);
      await refreshAll();
      pushToast("success", `Connected to ${created.name}.`);
    },
    [refreshAll, pushToast]
  );

  const handleAddHttps = useCallback(
    async (url: string) => {
      const created = await api.addSourceHttps(url);
      await refreshAll();
      pushToast("success", `Connected to ${created.name}.`);
    },
    [refreshAll, pushToast]
  );

  const handleAddDht = useCallback(
    async (publicKey: string, salt?: string) => {
      const created = await api.addSourceDht(publicKey, salt);
      await refreshAll();
      pushToast("success", `Connected to ${created.name}.`);
    },
    [refreshAll, pushToast]
  );

  const handleImportJsonSource = useCallback(
    async (jsonContent: string) => {
      const created = await api.importLocalJsonSource(null, jsonContent);
      await refreshAll();
      pushToast(
        "success",
        `Imported ${created.name} (${created.entry_count} ${created.entry_count === 1 ? "entry" : "entries"}).`
      );
    },
    [refreshAll, pushToast]
  );

  const handleAddBulkUrls = useCallback(
    async (urls: string[]) => {
      const result = await api.addExternalSourcesBulk(urls);
      await refreshAll();
      const summaryParts: string[] = [`${result.added} added`];
      if (result.skipped > 0) {
        summaryParts.push(`${result.skipped} skipped`);
      }
      if (result.failed.length > 0) {
        summaryParts.push(`${result.failed.length} failed`);
      }
      const failureDetail =
        result.failed.length > 0 ? ` First error: ${result.failed[0]}` : "";
      pushToast(
        result.failed.length > 0 && result.added === 0 ? "error" : "success",
        `Bulk import finished: ${summaryParts.join(", ")}.${failureDetail}`
      );
    },
    [refreshAll, pushToast]
  );

  const handleRemoveSource = useCallback(
    async (sourceId: string) => {
      try {
        await api.removeSource(sourceId);
        await refreshAll();
        pushToast("info", "Source removed.");
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Failed to remove source."
        );
      }
    },
    [refreshAll, pushToast]
  );

  const handleStartSharing = useCallback(async () => {
    try {
      const info = await api.startLocalSharing();
      setShareInfo(info);
      pushToast("success", "Sharing started.");
    } catch (error) {
      pushToast(
        "error",
        error instanceof Error ? error.message : "Failed to start sharing."
      );
    }
  }, [pushToast]);

  const handleSaveSettings = useCallback(
    async (next: AppSettings, autostart: boolean) => {
      try {
        const saved = await api.updateSettings(next);
        await api
          .setBandwidthLimits(next.download_limit_kbps ?? 0, next.upload_limit_kbps)
          .catch(() => {});
        const savedAuto = await api
          .setAutostartEnabled(autostart)
          .catch(() => autostart);
        setSettings(saved);
        setAutostartEnabled(savedAuto);
        setDaemonStatus(await api.getDaemonStatus());
        pushToast("success", "Settings saved.");
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Failed to save settings."
        );
      }
    },
    [pushToast]
  );

  const handleTogglePauseWhilePlaying = useCallback(
    async (enabled: boolean) => {
      try {
        const saved = await api.updateSettings({
          ...settings,
          pause_downloads_while_playing: enabled
        });
        setSettings(saved);
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Unable to update setting."
        );
      }
    },
    [settings, pushToast]
  );

  const handleChangeUiLanguage = useCallback(
    async (nextLang: string) => {
      const nextSettings: AppSettings = { ...settings, ui_language: nextLang };
      setSettings(nextSettings);
      try {
        const saved = await api.updateSettings(nextSettings);
        setSettings(saved);
      } catch {
        return;
      }
    },
    [settings]
  );

  const handleUpdateSettingsLive = useCallback(async (nextSettings: AppSettings) => {
    setSettings(nextSettings);
    try {
      const saved = await api.updateSettings(nextSettings);
      setSettings(saved);
    } catch {
      return;
    }
  }, []);

  const handleExportBackup = useCallback(async (): Promise<string | null> => {
    try {
      const json = await api.exportPeerdeckBackup();
      pushToast("success", translate(getUiLanguage(), "backup.exportedToast"));
      return json;
    } catch (error) {
      pushToast(
        "error",
        error instanceof Error ? error.message : "Failed to export backup."
      );
      return null;
    }
  }, [pushToast]);

  const handleImportBackup = useCallback(
    async (backupJson: string) => {
      try {
        const summary = await api.importPeerdeckBackup(backupJson);
        await refreshAll();
        const lang = getUiLanguage();
        const externalSources = Math.max(
          summary.external_sources_restored ?? 0,
          summary.external_sources_imported ?? 0
        );
        const totalSources = (summary.sources_restored ?? 0) + externalSources;
        const wishlistCount = summary.wishlist_imported ?? 0;
        const parts: string[] = [];
        if (totalSources > 0) {
          parts.push(
            `${totalSources} ${translate(lang, totalSources === 1 ? "common.source" : "common.sources")}`
          );
        }
        if (summary.properties_restored > 0) {
          parts.push(
            `${summary.properties_restored} ${translate(lang, summary.properties_restored === 1 ? "backup.profileSingular" : "backup.profilePlural")}`
          );
        }
        if (wishlistCount > 0) {
          parts.push(
            `${wishlistCount} ${translate(lang, wishlistCount === 1 ? "backup.wishlistSingular" : "backup.wishlistPlural")}`
          );
        }
        const detail = parts.length > 0 ? ` (${parts.join(", ")})` : "";
        pushToast(
          "success",
          `${translate(lang, "backup.restoredToast")}${detail}.`
        );
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Failed to import backup."
        );
      }
    },
    [refreshAll, pushToast]
  );

  const handleOpenGameTrophies = useCallback(
    (sourceId: string, gameId: string) => {
      const installed = installedGames.find(
        (g) => g.source_id === sourceId && g.game_id === gameId
      );
      if (installed) {
        setPropertiesTarget({ game: installed, tab: "trophies" });
        return;
      }
      setSection("games");
      setHubExpanded(false);
      setFocusZone("rail");
      setSearchQuery("");
      setSelectedTileId(getGameKey(sourceId, gameId));
    },
    [installedGames]
  );

  const handleToggleWishlist = useCallback(
    async (group: StoreGameGroupView) => {
      const normKey = group.normalized_title.trim().toLowerCase();
      const exists = wishlist.some(
        (entry) => entry.normalized_title.trim().toLowerCase() === normKey
      );
      const lang = getUiLanguage();
      try {
        if (exists) {
          const next = await api.removeFromWishlist(group.normalized_title);
          setWishlist(next);
          playBackTick();
          pushToast(
            "info",
            `${group.title}: ${translate(lang, "wishlist.removedToast")}`
          );
        } else {
          const next = await api.addToWishlist(
            group.normalized_title,
            group.title,
            group.cover_url,
            group.steam_app_id
          );
          setWishlist(next);
          playConfirmChime();
          pushToast(
            "success",
            `${group.title}: ${translate(lang, "wishlist.addedToast")}`
          );
        }
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Failed to update wishlist."
        );
      }
    },
    [wishlist, pushToast]
  );

  const closeAllOverlays = useCallback(() => {
    setShortcutsOpen(false);
    setOnboardingOpen(false);
    setCommandPaletteOpen(false);
    setStoreSheetGame(null);
    setStoreOpen(false);
    setAllGamesOpen(false);
    setFriendsOpen(false);
    setTrophiesOpen(false);
    setMediaGalleryOpen(false);
    setSettingsOpen(false);
    setDownloadsOpen(false);
    setControlCenterOpen(false);
    setAddGameOpen(false);
    setDetailGame(null);
    setDetailLoading(false);
    setPropertiesTarget(null);
    setInstallTarget(null);
    setLocalTorrentPath(null);
    setPendingDeepLink(null);
  }, []);

  const handleOpenStore = useCallback(() => {
    closeAllOverlays();
    setStoreInitialSearch("");
    setStoreSearchNonce((n) => n + 1);
    setStoreOpen(true);
  }, [closeAllOverlays]);

  const handleOpenStoreForTitle = useCallback(
    async (title: string) => {
      const clean = title.trim();
      closeAllOverlays();
      setStoreInitialSearch(clean);
      setStoreSearchNonce((n) => n + 1);
      setStoreOpen(true);
      if (!clean) {
        return;
      }
      try {
        const page = await api.searchStoreCatalog({
          query: clean,
          limit: 12,
          offset: 0
        });
        const lower = clean.toLowerCase();
        const exact =
          page.items.find(
            (item) =>
              item.title.trim().toLowerCase() === lower ||
              item.normalized_title.trim().toLowerCase() === lower
          ) ?? (page.items.length === 1 ? page.items[0] : null);
        if (exact) {
          setStoreSheetGame(exact);
        }
      } catch {
        return;
      }
    },
    [closeAllOverlays]
  );

  const handleStartGameUpdate = useCallback(
    async (
      notice: GameUpdateNoticeView,
      preferredOption?: DownloadOptionView | null
    ) => {
      const lang = getUiLanguage();
      try {
        const matchedInstalled =
          installedGames.find(
            (g) =>
              (g.source_id === notice.source_id && g.game_id === notice.game_id) ||
              g.game_id === notice.game_id ||
              g.title.trim().toLowerCase() === notice.title.trim().toLowerCase()
          ) ?? null;

        let chosenOption = preferredOption ?? null;
        if (!chosenOption) {
          const loadedOptions = await api
            .getStoreGameOptions(notice.normalized_title)
            .catch(() => []);
          chosenOption =
            loadedOptions.find(
              (opt) =>
                opt.raw_title === notice.latest_raw_title ||
                opt.source_name === notice.latest_source_name
            ) ??
            loadedOptions.find((opt) => Boolean(opt.uri || opt.download_key)) ??
            loadedOptions[0] ??
            null;
        }

        const downloadUri =
          chosenOption?.uri?.trim() ||
          chosenOption?.download_key?.trim() ||
          (chosenOption?.game_id
            ? `peerdeck://${chosenOption.source_id}/${chosenOption.game_id}`
            : "");

        if (!downloadUri && api.isTauriRuntime()) {
          pushToast("info", translate(lang, "updates.noDownloadUri"));
          await handleOpenStoreForTitle(notice.title);
          return;
        }

        const versionMatch = notice.latest_raw_title.match(
          /(v\d+(?:\.\d+)+|build\s*\d+)/i
        );
        const newVersion =
          versionMatch?.[1]?.trim() ||
          notice.latest_upload_date.slice(0, 10) ||
          "latest";
        const defaultFolderPath =
          libraryFolders.find((f) => f.is_default)?.path ??
          libraryFolders[0]?.path ??
          null;

        const result = await api.startGameUpdate({
          gameId: matchedInstalled?.game_id ?? notice.game_id,
          downloadUri: downloadUri || `peerdeck://${notice.source_id}/${notice.game_id}`,
          newVersion,
          sourceId: chosenOption?.source_id ?? notice.source_id,
          sourceName: chosenOption?.source_name ?? notice.latest_source_name,
          targetDir: matchedInstalled?.install_path ?? defaultFolderPath,
          selectedFiles: null
        });

        setDownloads(await api.listDownloads());
        setDownloadsOpen(true);
        playConfirmChime();
        triggerGamepadHaptic("confirm");

        const details: string[] = [];
        if (result.saves_backed_up) {
          details.push(translate(lang, "updates.savesBackedUp"));
        }
        if (result.mods_paused_count > 0) {
          details.push(
            `${result.mods_paused_count} ${translate(lang, "updates.modsPaused")}`
          );
        }
        const suffix = details.length > 0 ? ` (${details.join(", ")})` : "";
        pushToast(
          "success",
          `${translate(lang, "updates.startedToast")}: ${notice.title} ${result.target_version}${suffix}`
        );
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : translate(lang, "updates.stage.failed")
        );
      }
    },
    [installedGames, libraryFolders, pushToast, handleOpenStoreForTitle]
  );

  gameUpdateProgressRef.current = (event: GameUpdateProgressEvent) => {
    const lang = getUiLanguage();
    const stageLabels: Record<GameUpdateProgressEvent["stage"], string> = {
      backup_saves: translate(lang, "updates.stage.backupSaves"),
      pause_mods: translate(lang, "updates.stage.pauseMods"),
      downloading: translate(lang, "updates.stage.downloading"),
      restoring_mods: translate(lang, "updates.stage.restoringMods"),
      completed: translate(lang, "updates.stage.completed"),
      failed: translate(lang, "updates.stage.failed")
    };
    const label = stageLabels[event.stage];
    const message = event.message ? `${label} ${event.message}` : label;

    if (event.stage === "failed") {
      pushToast("error", message);
    } else if (event.stage === "completed") {
      playConfirmChime();
      triggerGamepadHaptic("confirm");
      pushToast("success", message);
      refreshAll().catch(() => {});
    } else {
      pushToast("info", message);
      if (event.stage === "downloading") {
        setDownloadsOpen(true);
        api
          .listDownloads()
          .then(setDownloads)
          .catch(() => {});
      }
    }
  };

  deepLinkHandlerRef.current = (payload: DeepLinkPayloadView) => {
    const lang = getUiLanguage();
    const val = payload.value.trim();
    if (!val) {
      return;
    }
    if (payload.kind === "torrent_file") {
      playConfirmChime();
      setLocalTorrentPath(val);
      return;
    }
    if (payload.kind === "magnet") {
      playConfirmChime();
      setPendingDeepLink(payload);
      return;
    }
    if (payload.kind === "add_source") {
      closeAllOverlays();
      playConfirmChime();
      setStoreInitialSourceUrl(val);
      setStoreSourceNonce((n) => n + 1);
      setStoreOpen(true);
      pushToast("info", translate(lang, "deeplink.sourcePrefilled"));
      return;
    }
    if (payload.kind === "connect_peer") {
      closeAllOverlays();
      playConfirmChime();
      setFriendsInitialPeerCode(val);
      setFriendsPeerNonce((n) => n + 1);
      setFriendsOpen(true);
      pushToast("info", translate(lang, "deeplink.peerPrefilled"));
      return;
    }
    if (payload.kind === "json_source") {
      if (looksLikeRawJsonCatalog(val)) {
        api
          .importLocalJsonSource(null, val)
          .then(async (created) => {
            await refreshAll();
            playConfirmChime();
            pushToast(
              "success",
              `${translate(lang, "deeplink.jsonImportedToast")}: ${created.name}`
            );
          })
          .catch((error) => {
            pushToast(
              "error",
              error instanceof Error ? error.message : "Failed to import JSON source."
            );
          });
      } else if (/^(https?|hydralauncher|hydra):\/\//i.test(val)) {
        closeAllOverlays();
        playConfirmChime();
        setStoreInitialSourceUrl(val);
        setStoreSourceNonce((n) => n + 1);
        setStoreOpen(true);
        pushToast("info", translate(lang, "deeplink.sourcePrefilled"));
      } else {
        playConfirmChime();
        setPendingDeepLink(payload);
      }
    }
  };

  postExitSyncHandlerRef.current = (event: PostExitSyncStatusEvent) => {
    const lang = getUiLanguage();
    const matched = installedGamesRef.current.find(
      (item) => item.game_id === event.game_id
    );
    const title = event.game_title.trim() || matched?.title || event.game_id;
    setHubRefreshVersion((v) => v + 1);

    if (event.trophies_synced) {
      api
        .listInstalledGames()
        .then(setInstalledGames)
        .catch(() => {});
    }

    if (event.conflict_detected) {
      api
        .listPendingSaveConflicts()
        .then((conflicts) => {
          setPendingSaveConflicts(conflicts);
          const matchedConflict =
            conflicts.find((c) => c.game_id === event.game_id) ?? conflicts[0];
          if (matchedConflict) {
            setActiveSaveConflict((prev) => prev ?? matchedConflict);
          }
        })
        .catch(() => {});
      pushToast(
        "info",
        `${title}: ${translate(lang, "postExitSync.conflictToast")}`
      );
      return;
    }

    if (event.saves_synced && event.trophies_synced) {
      playFocusTick();
      pushToast(
        "success",
        `${title}: ${translate(lang, "postExitSync.bothSyncedToast")}`
      );
    } else if (event.saves_synced) {
      playFocusTick();
      pushToast(
        "success",
        `${title}: ${translate(lang, "postExitSync.savesSyncedToast")}`
      );
    } else if (event.trophies_synced) {
      playFocusTick();
      pushToast(
        "success",
        `${title}: ${translate(lang, "postExitSync.trophiesSyncedToast")}`
      );
    } else if (event.message && event.message.trim()) {
      pushToast("info", `${title}: ${event.message.trim()}`);
    }
  };

  trayLaunchHandlerRef.current = (payload: TrayLaunchGameEvent) => {
    const gameId = payload.game_id.trim();
    if (!gameId) {
      return;
    }
    const matched = installedGamesRef.current.find(
      (item) =>
        item.game_id === gameId &&
        (!payload.source_id.trim() || item.source_id === payload.source_id.trim())
    );
    const resolvedSourceId = payload.source_id.trim() || matched?.source_id || "";
    if (!resolvedSourceId) {
      return;
    }
    closeAllOverlays();
    setVirtualKeyboard(null);
    setLaunchWarningTarget(null);
    setSearchOpen(false);
    setHubExpanded(false);
    setSection("games");
    setFocusZone("rail");
    setSelectedTileId(getGameKey(resolvedSourceId, gameId));
    handleLaunch(resolvedSourceId, gameId).catch(() => {});
  };

  const handleJumpToInstalledGame = useCallback((game: InstalledGameView) => {
    setStoreSheetGame(null);
    setStoreOpen(false);
    setAllGamesOpen(false);
    setFriendsOpen(false);
    setTrophiesOpen(false);
    setMediaGalleryOpen(false);
    setSettingsOpen(false);
    setDownloadsOpen(false);
    setControlCenterOpen(false);
    setDetailGame(null);
    setDetailLoading(false);
    setPropertiesTarget(null);
    setSection("games");
    setHubExpanded(false);
    setSearchQuery("");
    setSelectedTileId(getGameKey(game.source_id, game.game_id));
    setFocusZone("actions");
  }, []);

  const openVirtualKeyboard = useCallback((config: VirtualKeyboardConfig) => {
    playConfirmChime();
    setVirtualKeyboard(config);
  }, []);

  const openQuickVirtualKeyboard = useCallback(() => {
    const lang = getUiLanguage();
    openVirtualKeyboard({
      title: translate(lang, "vk.title"),
      initialValue: searchQuery,
      placeholder: translate(lang, "nav.searchPlaceholder"),
      onSubmit: (val) => {
        setSearchQuery(val);
        if (val.trim()) {
          setSection("games");
          setHubExpanded(false);
          setSearchOpen(true);
        }
      }
    });
  }, [openVirtualKeyboard, searchQuery]);

  const handleStreamMoonlight = useCallback(
    async (gameId: string, title?: string) => {
      const lang = getUiLanguage();
      try {
        const result = await api.launchMoonlightStream({
          gameId,
          host: moonlightStatus?.default_host?.trim() || null,
          appName: null
        });
        playConfirmChime();
        triggerGamepadHaptic("confirm");
        pushToast(
          result.launched ? "success" : "info",
          result.message ||
            `${translate(lang, "moonlight.launchedToast")}: ${
              result.app_name || title || gameId
            }`
        );
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error
            ? error.message
            : translate(lang, "moonlight.launchFailedToast")
        );
      }
    },
    [moonlightStatus, pushToast]
  );

  const handleSendGameToLanPeer = useCallback(
    async (
      sourceId: string,
      gameId: string,
      title: string,
      peer: LanPeerView
    ) => {
      const lang = getUiLanguage();
      try {
        const result = await api.sendGameToLanPeer(
          sourceId,
          gameId,
          peer.node_id
        );
        playConfirmChime();
        triggerGamepadHaptic("confirm");
        pushToast(
          "success",
          translate(lang, "transfer.sentToast")
            .replace("{title}", result.title || title)
            .replace("{peer}", result.target_name || peer.display_name)
        );
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error
            ? error.message
            : translate(lang, "transfer.sendFailedToast")
        );
      }
    },
    [pushToast]
  );

  const handleAcceptTransferOffer = useCallback(
    async (offer: TransferOfferView, targetDir?: string) => {
      const lang = getUiLanguage();
      try {
        await api.acceptTransferOffer(offer.offer_id, targetDir);
        setPendingTransferOffers((prev) =>
          prev.filter((item) => item.offer_id !== offer.offer_id)
        );
        const [nextDownloads, nextFolders] = await Promise.all([
          api.listDownloads().catch(() => null),
          api.listLibraryFolders().catch(() => null)
        ]);
        if (nextDownloads) {
          setDownloads(nextDownloads);
        }
        if (nextFolders) {
          setLibraryFolders(nextFolders);
        }
        triggerGamepadHaptic("confirm");
        pushToast(
          "success",
          translate(lang, "transfer.acceptedToast")
            .replace("{title}", offer.title)
            .replace("{sender}", offer.sender_name)
        );
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error
            ? error.message
            : translate(lang, "transfer.acceptFailedToast")
        );
      }
    },
    [pushToast]
  );

  const handleDeclineTransferOffer = useCallback(
    async (offer: TransferOfferView) => {
      const lang = getUiLanguage();
      try {
        const remaining = await api.declineTransferOffer(offer.offer_id);
        setPendingTransferOffers(remaining);
        pushToast(
          "info",
          translate(lang, "transfer.declinedToast").replace(
            "{title}",
            offer.title
          )
        );
      } catch (error) {
        setPendingTransferOffers((prev) =>
          prev.filter((item) => item.offer_id !== offer.offer_id)
        );
        pushToast(
          "error",
          error instanceof Error
            ? error.message
            : translate(lang, "transfer.declinedToast").replace(
                "{title}",
                offer.title
              )
        );
      }
    },
    [pushToast]
  );

  const activeTransferOffer = pendingTransferOffers[0] ?? null;

  const moonlightReady = Boolean(
    moonlightStatus?.installed && moonlightStatus.default_host.trim()
  );

  const anyOverlayOpen =
    virtualKeyboard !== null ||
    shortcutsOpen ||
    onboardingOpen ||
    powerCountdown !== null ||
    launchWarningTarget !== null ||
    activeTransferOffer !== null ||
    activeSaveConflict !== null ||
    pendingDeepLink !== null ||
    commandPaletteOpen ||
    localTorrentPath !== null ||
    installTarget !== null ||
    propertiesTarget !== null ||
    detailGame !== null ||
    detailLoading ||
    storeSheetGame !== null ||
    addGameOpen ||
    settingsOpen ||
    trophiesOpen ||
    mediaGalleryOpen ||
    friendsOpen ||
    downloadsOpen ||
    storeOpen ||
    allGamesOpen;

  const closeTopOverlay = useCallback(() => {
    if (virtualKeyboard) {
      playBackTick();
      setVirtualKeyboard(null);
    } else if (shortcutsOpen) {
      playBackTick();
      setShortcutsOpen(false);
    } else if (onboardingOpen) {
      try {
        window.localStorage.setItem("peerdeck_onboarding_done", "1");
      } catch {
        void 0;
      }
      playBackTick();
      setOnboardingOpen(false);
    } else if (powerCountdown) {
      handleCancelPowerCountdown().catch(() => {});
    } else if (launchWarningTarget) {
      playBackTick();
      setLaunchWarningTarget(null);
    } else if (activeTransferOffer) {
      playBackTick();
      handleDeclineTransferOffer(activeTransferOffer).catch(() => {});
    } else if (activeSaveConflict) {
      playBackTick();
      setActiveSaveConflict(null);
    } else if (pendingDeepLink) {
      playBackTick();
      setPendingDeepLink(null);
    } else if (commandPaletteOpen) {
      playBackTick();
      setCommandPaletteOpen(false);
    } else if (localTorrentPath) {
      playBackTick();
      setLocalTorrentPath(null);
    } else if (installTarget) {
      playBackTick();
      setInstallTarget(null);
    } else if (propertiesTarget) {
      playBackTick();
      setPropertiesTarget(null);
    } else if (detailGame || detailLoading) {
      playBackTick();
      setDetailGame(null);
      setDetailLoading(false);
    } else if (addGameOpen) {
      playBackTick();
      setAddGameOpen(false);
    } else if (settingsOpen) {
      playBackTick();
      setSettingsOpen(false);
    } else if (trophiesOpen) {
      playBackTick();
      setTrophiesOpen(false);
    } else if (mediaGalleryOpen) {
      playBackTick();
      setMediaGalleryOpen(false);
    } else if (friendsOpen) {
      playBackTick();
      setFriendsOpen(false);
    } else if (downloadsOpen) {
      playBackTick();
      setDownloadsOpen(false);
    } else if (storeSheetGame) {
      playBackTick();
      setStoreSheetGame(null);
    } else if (storeOpen) {
      playBackTick();
      setStoreOpen(false);
    } else if (allGamesOpen) {
      playBackTick();
      setAllGamesOpen(false);
    } else if (searchOpen) {
      playBackTick();
      setSearchOpen(false);
      setFocusZone("rail");
    } else if (hubExpanded) {
      handleSetHubExpanded(false);
    }
  }, [
    virtualKeyboard,
    shortcutsOpen,
    onboardingOpen,
    powerCountdown,
    handleCancelPowerCountdown,
    launchWarningTarget,
    activeTransferOffer,
    handleDeclineTransferOffer,
    activeSaveConflict,
    pendingDeepLink,
    commandPaletteOpen,
    localTorrentPath,
    installTarget,
    propertiesTarget,
    detailGame,
    detailLoading,
    addGameOpen,
    settingsOpen,
    trophiesOpen,
    mediaGalleryOpen,
    friendsOpen,
    downloadsOpen,
    storeSheetGame,
    storeOpen,
    allGamesOpen,
    searchOpen,
    hubExpanded,
    handleSetHubExpanded
  ]);

  const toggleControlCenter = useCallback(() => {
    setControlCenterOpen((prev) => {
      const next = !prev;
      if (next) {
        playConfirmChime();
      } else {
        playBackTick();
      }
      return next;
    });
  }, []);

  const activateTopBarItem = useCallback(
    (idx: number) => {
      if (idx === 0) {
        playConfirmChime();
        setSection("games");
        setHubExpanded(false);
        setStoreSheetGame(null);
        setStoreOpen(false);
        setAllGamesOpen(false);
        setFocusZone("rail");
      } else if (idx === 1) {
        playConfirmChime();
        setSection("host");
        setHubExpanded(false);
        setStoreSheetGame(null);
        setStoreOpen(false);
        setAllGamesOpen(false);
        setFocusZone("rail");
      } else if (idx === 2) {
        setSearchOpen((prev) => {
          const next = !prev;
          if (next) {
            playConfirmChime();
            setSection("games");
            setHubExpanded(false);
            setFocusZone("rail");
          } else {
            playBackTick();
          }
          return next;
        });
      } else if (idx === 3) {
        setDownloadsOpen((prev) => {
          const next = !prev;
          if (next) {
            playConfirmChime();
          } else {
            playBackTick();
          }
          return next;
        });
      } else if (idx === 4) {
        playConfirmChime();
        setFriendsOpen(true);
      } else if (idx === 5) {
        openTrophiesShowcase("games");
      } else if (idx === 6) {
        playConfirmChime();
        setSettingsInitialSection("storage");
        setSettingsOpen(true);
      } else if (idx === 7) {
        toggleControlCenter();
      }
    },
    [toggleControlCenter, openTrophiesShowcase]
  );

  useEffect(() => {
    const handleCommandPaletteShortcut = (event: KeyboardEvent) => {
      if (
        (event.metaKey || event.ctrlKey) &&
        !event.altKey &&
        (event.key.toLowerCase() === "k" || event.code === "KeyK")
      ) {
        event.preventDefault();
        if (event.shiftKey) {
          setVirtualKeyboard((prev) => {
            if (prev) {
              playBackTick();
              return null;
            }
            const lang = getUiLanguage();
            playConfirmChime();
            return {
              title: translate(lang, "vk.title"),
              initialValue: searchQuery,
              placeholder: translate(lang, "nav.searchPlaceholder"),
              onSubmit: (val) => {
                setSearchQuery(val);
                if (val.trim()) {
                  setSection("games");
                  setHubExpanded(false);
                  setSearchOpen(true);
                }
              }
            };
          });
          return;
        }
        setCommandPaletteOpen((prev) => {
          const next = !prev;
          if (next) {
            playConfirmChime();
          } else {
            playBackTick();
          }
          return next;
        });
      }
    };
    window.addEventListener("keydown", handleCommandPaletteShortcut);
    return () =>
      window.removeEventListener("keydown", handleCommandPaletteShortcut);
  }, [searchQuery]);

  useEffect(() => {
    const handleCompanionShortcut = (event: KeyboardEvent) => {
      if (
        (event.metaKey || event.ctrlKey) &&
        event.shiftKey &&
        !event.altKey &&
        (event.key.toLowerCase() === "o" || event.code === "KeyO")
      ) {
        event.preventDefault();
        handleToggleCompanionOverlay().catch(() => {});
      }
    };
    window.addEventListener("keydown", handleCompanionShortcut);
    return () => window.removeEventListener("keydown", handleCompanionShortcut);
  }, [handleToggleCompanionOverlay]);

  useEffect(() => {
    const handleShortcutsGuideKey = (event: KeyboardEvent) => {
      if (
        event.defaultPrevented ||
        event.ctrlKey ||
        event.metaKey ||
        event.altKey ||
        virtualKeyboard !== null
      ) {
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
      if (event.key === "?") {
        event.preventDefault();
        setShortcutsOpen((prev) => {
          const next = !prev;
          if (next) {
            playConfirmChime();
          } else {
            playBackTick();
          }
          return next;
        });
      }
    };
    window.addEventListener("keydown", handleShortcutsGuideKey);
    return () => window.removeEventListener("keydown", handleShortcutsGuideKey);
  }, [virtualKeyboard]);

  useEffect(() => {
    if (anyOverlayOpen || searchOpen || controlCenterOpen) {
      return;
    }
    const handleTabShortcut = (event: KeyboardEvent) => {
      if (
        event.key !== "Tab" ||
        event.defaultPrevented ||
        event.ctrlKey ||
        event.altKey ||
        event.metaKey
      ) {
        return;
      }
      if (localOverlayRef.current) {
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
      event.preventDefault();
      playConfirmChime();
      setControlCenterOpen(true);
    };
    window.addEventListener("keydown", handleTabShortcut);
    return () => window.removeEventListener("keydown", handleTabShortcut);
  }, [anyOverlayOpen, searchOpen, controlCenterOpen]);

  useEffect(() => {
    if (!anyOverlayOpen && !searchOpen) {
      return;
    }
    const handleEscape = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !event.defaultPrevented) {
        event.preventDefault();
        closeTopOverlay();
      }
    };
    window.addEventListener("keydown", handleEscape);
    return () => window.removeEventListener("keydown", handleEscape);
  }, [anyOverlayOpen, searchOpen, closeTopOverlay]);

  useEffect(() => {
    if (anyOverlayOpen || searchOpen || controlCenterOpen || focusZone !== "topbar") {
      return;
    }
    const handleTopBarKey = (event: KeyboardEvent) => {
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
        setTopBarFocusIdx((prev) => {
          const next = Math.max(0, prev - 1);
          if (next !== prev) {
            playFocusTick();
          }
          return next;
        });
      } else if (event.key === "ArrowRight") {
        event.preventDefault();
        setTopBarFocusIdx((prev) => {
          const next = Math.min(7, prev + 1);
          if (next !== prev) {
            playFocusTick();
          }
          return next;
        });
      } else if (event.key === "Enter") {
        event.preventDefault();
        activateTopBarItem(topBarFocusIdx);
      } else if (event.key === "ArrowDown" || event.key === "Escape") {
        event.preventDefault();
        playBackTick();
        setFocusZone("rail");
      }
    };
    window.addEventListener("keydown", handleTopBarKey);
    return () => window.removeEventListener("keydown", handleTopBarKey);
  }, [
    anyOverlayOpen,
    searchOpen,
    controlCenterOpen,
    focusZone,
    topBarFocusIdx,
    activateTopBarItem
  ]);

  const gamepadStatus = useGamepad({
    onPrevTab: () => {
      if (keyboardOverlayRef.current) {
        keyboardOverlayRef.current.onPrevTab?.();
        return;
      }
      if (localOverlayRef.current?.onPrevTab) {
        localOverlayRef.current.onPrevTab();
        return;
      }
      if (anyOverlayOpen || localOverlayRef.current || searchOpen) {
        return;
      }
      triggerGamepadHaptic("nav");
      setHubExpanded(false);
      setFocusZone("rail");
      setSection((prev) => (prev === "games" ? "host" : "games"));
    },
    onNextTab: () => {
      if (keyboardOverlayRef.current) {
        keyboardOverlayRef.current.onNextTab?.();
        return;
      }
      if (localOverlayRef.current?.onNextTab) {
        localOverlayRef.current.onNextTab();
        return;
      }
      if (anyOverlayOpen || localOverlayRef.current || searchOpen) {
        return;
      }
      triggerGamepadHaptic("nav");
      setHubExpanded(false);
      setFocusZone("rail");
      setSection((prev) => (prev === "games" ? "host" : "games"));
    },
    onSecondary: () => {
      if (keyboardOverlayRef.current) {
        keyboardOverlayRef.current.onSecondary?.();
        return;
      }
      localOverlayRef.current?.onSecondary?.();
    },
    onTertiary: () => {
      if (keyboardOverlayRef.current) {
        keyboardOverlayRef.current.onTertiary?.();
        return;
      }
      localOverlayRef.current?.onTertiary?.();
    },
    onLeft: () => {
      if (keyboardOverlayRef.current) {
        keyboardOverlayRef.current.onPrev?.();
        return;
      }
      triggerGamepadHaptic("nav");
      if (localOverlayRef.current) {
        localOverlayRef.current.onPrev?.();
        return;
      }
      if (anyOverlayOpen) {
        modalNavRef.current?.onLeft?.();
        return;
      }
      if (searchOpen) {
        return;
      }
      if (focusZone === "topbar") {
        setTopBarFocusIdx((prev) => {
          const next = Math.max(0, prev - 1);
          if (next !== prev) {
            playFocusTick();
          }
          return next;
        });
        return;
      }
      if (section === "games") {
        homeNavRef.current?.onLeft?.();
      }
    },
    onRight: () => {
      if (keyboardOverlayRef.current) {
        keyboardOverlayRef.current.onNext?.();
        return;
      }
      triggerGamepadHaptic("nav");
      if (localOverlayRef.current) {
        localOverlayRef.current.onNext?.();
        return;
      }
      if (anyOverlayOpen) {
        modalNavRef.current?.onRight?.();
        return;
      }
      if (searchOpen) {
        return;
      }
      if (focusZone === "topbar") {
        setTopBarFocusIdx((prev) => {
          const next = Math.min(7, prev + 1);
          if (next !== prev) {
            playFocusTick();
          }
          return next;
        });
        return;
      }
      if (section === "games") {
        homeNavRef.current?.onRight?.();
      }
    },
    onDown: () => {
      if (keyboardOverlayRef.current) {
        keyboardOverlayRef.current.onDown?.();
        return;
      }
      triggerGamepadHaptic("nav");
      if (localOverlayRef.current) {
        localOverlayRef.current.onDown?.();
        return;
      }
      if (anyOverlayOpen) {
        modalNavRef.current?.onDown?.();
        return;
      }
      if (searchOpen) {
        setSearchOpen(false);
        setFocusZone("rail");
        return;
      }
      if (focusZone === "topbar") {
        setFocusZone("rail");
        return;
      }
      if (section === "games") {
        homeNavRef.current?.onDown?.();
      }
    },
    onUp: () => {
      if (keyboardOverlayRef.current) {
        keyboardOverlayRef.current.onUp?.();
        return;
      }
      triggerGamepadHaptic("nav");
      if (localOverlayRef.current) {
        localOverlayRef.current.onUp?.();
        return;
      }
      if (anyOverlayOpen) {
        modalNavRef.current?.onUp?.();
        return;
      }
      if (searchOpen) {
        return;
      }
      if (focusZone === "topbar") {
        return;
      }
      if (section === "games") {
        homeNavRef.current?.onUp?.();
      } else if (section === "host") {
        setTopBarFocusIdx(1);
        setFocusZone("topbar");
      }
    },
    onConfirm: () => {
      if (keyboardOverlayRef.current) {
        keyboardOverlayRef.current.onConfirm?.();
        return;
      }
      triggerGamepadHaptic("confirm");
      if (localOverlayRef.current) {
        localOverlayRef.current.onConfirm?.();
        return;
      }
      if (anyOverlayOpen) {
        modalNavRef.current?.onConfirm?.();
        return;
      }
      if (searchOpen) {
        setSearchOpen(false);
        setFocusZone("rail");
        return;
      }
      if (focusZone === "topbar") {
        activateTopBarItem(topBarFocusIdx);
        return;
      }
      if (section === "games") {
        homeNavRef.current?.onConfirm?.();
      }
    },
    onBack: () => {
      if (keyboardOverlayRef.current) {
        keyboardOverlayRef.current.dismiss();
        return;
      }
      triggerGamepadHaptic("nav");
      if (localOverlayRef.current) {
        localOverlayRef.current.dismiss();
        return;
      }
      if (anyOverlayOpen) {
        closeTopOverlay();
        return;
      }
      if (searchOpen) {
        setSearchOpen(false);
        setFocusZone("rail");
        return;
      }
      if (focusZone === "topbar") {
        setFocusZone("rail");
        return;
      }
      if (section === "games") {
        homeNavRef.current?.onBack?.();
        return;
      }
      if (section === "host") {
        setSection("games");
        setFocusZone("rail");
      }
    }
  }, {
    deadzone: settings.gamepad_deadzone ?? 0.24,
    swapConfirmCancel: Boolean(settings.gamepad_swap_confirm_cancel)
  });

  const toggleFullscreen = useCallback(async () => {
    try {
      if (api.isTauriRuntime()) {
        const { getCurrentWindow } = await import("@tauri-apps/api/window");
        const win = getCurrentWindow();
        const current = await win.isFullscreen();
        await win.setFullscreen(!current);
        setIsFullscreen(!current);
        return;
      }
    } catch {
      void 0;
    }
    try {
      if (document.fullscreenElement) {
        await document.exitFullscreen();
        setIsFullscreen(false);
      } else if (document.documentElement.requestFullscreen) {
        await document.documentElement.requestFullscreen();
        setIsFullscreen(true);
      }
    } catch {
      setIsFullscreen(Boolean(document.fullscreenElement));
    }
  }, []);

  useEffect(() => {
    let active = true;
    let unlistenResize: (() => void) | null = null;
    const syncNativeFullscreen = async () => {
      if (!api.isTauriRuntime()) {
        return;
      }
      try {
        const { getCurrentWindow } = await import("@tauri-apps/api/window");
        const win = getCurrentWindow();
        const fs = await win.isFullscreen();
        if (active) {
          setIsFullscreen(fs);
        }
        const unlisten = await win.onResized(async () => {
          try {
            const nextFs = await win.isFullscreen();
            if (active) {
              setIsFullscreen(nextFs);
            }
          } catch {
            void 0;
          }
        });
        if (active) {
          unlistenResize = unlisten;
        } else {
          unlisten();
        }
      } catch {
        void 0;
      }
    };
    syncNativeFullscreen().catch(() => {});

    const syncFullscreen = () => {
      if (!api.isTauriRuntime()) {
        setIsFullscreen(Boolean(document.fullscreenElement));
      }
    };
    const handleF11 = (event: KeyboardEvent) => {
      if (event.key === "F11") {
        event.preventDefault();
        toggleFullscreen().catch(() => {});
      }
    };
    document.addEventListener("fullscreenchange", syncFullscreen);
    window.addEventListener("keydown", handleF11);
    return () => {
      active = false;
      unlistenResize?.();
      document.removeEventListener("fullscreenchange", syncFullscreen);
      window.removeEventListener("keydown", handleF11);
    };
  }, [toggleFullscreen]);

  const activeDownloadsCount = useMemo(
    () =>
      downloads.filter(
        (item) =>
          item.state === "downloading" ||
          item.state === "queued" ||
          item.state === "verifying" ||
          item.state === "installing"
      ).length,
    [downloads]
  );

  const hasActiveDownloads = activeDownloadsCount > 0;
  const downloadsRef = useRef<DownloadView[]>(downloads);
  downloadsRef.current = downloads;

  useEffect(() => {
    if (!downloadsOpen && !hasActiveDownloads && downloads.length === 0) {
      return;
    }
    const sampleNow = () => {
      let downBps = 0;
      let upBps = 0;
      for (const item of downloadsRef.current) {
        if (
          item.state === "downloading" ||
          item.state === "queued" ||
          item.state === "verifying" ||
          item.state === "installing"
        ) {
          downBps += Math.max(0, item.download_speed_bps);
        }
        if (item.state === "downloading" || item.state === "seeding") {
          upBps += Math.max(0, item.upload_speed_bps);
        }
      }
      setSpeedHistory((prev) => [...prev.slice(-59), { downBps, upBps }]);
    };
    sampleNow();
    const timer = window.setInterval(sampleNow, 1000);
    return () => window.clearInterval(timer);
  }, [downloadsOpen, hasActiveDownloads, downloads.length]);

  const hasDownloadsIndicator =
    hasActiveDownloads || updater.status === "available";

  const onlineFriendsCount = useMemo(() => {
    const ids = new Set<string>();
    for (const friend of social?.friends ?? []) {
      if (friend.status === "online" || friend.status === "playing") {
        ids.add(friend.node_id);
      }
    }
    for (const member of social?.circle?.members ?? []) {
      if (
        member.node_id !== social?.node_id &&
        (member.status === "online" || member.status === "playing")
      ) {
        ids.add(member.node_id);
      }
    }
    return ids.size;
  }, [social]);

  const detailActiveDownload = useMemo(() => {
    if (!detailGame) {
      return undefined;
    }
    return downloads.find(
      (item) =>
        item.source_id === detailGame.source_id &&
        item.game_id === detailGame.game_id
    );
  }, [detailGame, downloads]);

  const totalStoreGamesCount = useMemo(() => {
    if (storeTotalCount !== null) {
      return storeTotalCount;
    }
    const uniqueTitles = new Set(
      catalog.map((item) => item.title.trim().toLowerCase())
    );
    return uniqueTitles.size;
  }, [storeTotalCount, catalog]);

  const storeSheetWishlisted = useMemo(() => {
    if (!storeSheetGame) {
      return false;
    }
    const norm = storeSheetGame.normalized_title.trim().toLowerCase();
    return wishlist.some(
      (entry) => entry.normalized_title.trim().toLowerCase() === norm
    );
  }, [storeSheetGame, wishlist]);

  const storeSheetUpdateNotice = useMemo(() => {
    if (!storeSheetGame) {
      return null;
    }
    const norm = storeSheetGame.normalized_title.trim().toLowerCase();
    const titleLower = storeSheetGame.title.trim().toLowerCase();
    return (
      gameUpdates.find(
        (item) =>
          item.normalized_title.trim().toLowerCase() === norm ||
          item.title.trim().toLowerCase() === titleLower ||
          (storeSheetGame.primary_game_id !== null &&
            item.source_id === storeSheetGame.primary_source_id &&
            item.game_id === storeSheetGame.primary_game_id)
      ) ?? null
    );
  }, [storeSheetGame, gameUpdates]);

  const uiLang = useMemo(
    () => resolveUiLanguage(settings.ui_language),
    [settings.ui_language]
  );

  useEffect(() => {
    setUiLanguage(uiLang);
  }, [uiLang]);

  const prevActiveDownloadIdsRef = useRef<Set<string>>(new Set());
  useEffect(() => {
    const currentActiveIds = new Set(
      downloads
        .filter(
          (item) =>
            item.state === "downloading" ||
            item.state === "queued" ||
            item.state === "verifying" ||
            item.state === "installing"
        )
        .map((item) => item.download_id)
    );
    const prevIds = prevActiveDownloadIdsRef.current;
    prevActiveDownloadIdsRef.current = currentActiveIds;
    if (prevIds.size > 0 && currentActiveIds.size === 0 && soundOnQueueComplete) {
      const anyFinished = downloads.some(
        (item) =>
          prevIds.has(item.download_id) &&
          (item.state === "completed" || item.state === "seeding")
      );
      if (anyFinished) {
        playTrophyUnlock();
        pushToast("success", translate(uiLang, "downloads.allCompleted"));
      }
    }
  }, [downloads, soundOnQueueComplete, uiLang, pushToast]);

  const isWelcomeTile = section === "games" && activeTile?.kind === "welcome";
  const isStoreTile = section === "games" && activeTile?.kind === "store";
  const latestPlayedGame = allUnifiedGames[0] ?? null;
  const showGameBackdrop = section === "games" && activeHeroGame !== null;
  const showWelcomeCustom =
    isWelcomeTile &&
    welcomeBackdrop === "custom" &&
    Boolean(customWelcomeWallpaper);
  const showWelcomeGameArt =
    isWelcomeTile && welcomeBackdrop === "latest_game" && latestPlayedGame !== null;
  const showWelcomeMidnight =
    isWelcomeTile &&
    (welcomeBackdrop === "obsidian" ||
      (welcomeBackdrop === "custom" && !customWelcomeWallpaper));
  const showWelcomeMist = isWelcomeTile && welcomeBackdrop === "minimal_mist";
  const backdropTargetGame = showGameBackdrop
    ? activeHeroGame
    : showWelcomeGameArt
      ? latestPlayedGame
      : null;
  const heroArtUrl = showWelcomeCustom
    ? customWelcomeWallpaper
    : backdropTargetGame
      ? backdropTargetGame.heroUrl || backdropTargetGame.coverUrl || null
      : null;
  const fallbackHero = getCoverGradient(backdropTargetGame?.title ?? "Peerdeck");
  const targetBackdropFallback = backdropTargetGame
    ? fallbackHero.heroBackground
    : null;

  const [backdropSlots, setBackdropSlots] = useState<
    [
      { url: string | null; fallbackBg: string | null },
      { url: string | null; fallbackBg: string | null }
    ]
  >(() => [
    { url: heroArtUrl, fallbackBg: targetBackdropFallback },
    { url: null, fallbackBg: null }
  ]);
  const [activeBackdropSlot, setActiveBackdropSlot] = useState<0 | 1>(0);
  const activeBackdropSlotRef = useRef<0 | 1>(0);
  const backdropSlotsRef = useRef(backdropSlots);
  const backdropLoadSeqRef = useRef(0);
  backdropSlotsRef.current = backdropSlots;

  useEffect(() => {
    const current = backdropSlotsRef.current[activeBackdropSlotRef.current];
    if (
      current.url === heroArtUrl &&
      current.fallbackBg === targetBackdropFallback
    ) {
      return;
    }

    backdropLoadSeqRef.current += 1;
    const seq = backdropLoadSeqRef.current;

    const commitSlot = (resolvedUrl: string | null) => {
      if (backdropLoadSeqRef.current !== seq) {
        return;
      }
      const curIdx = activeBackdropSlotRef.current;
      const curSlot = backdropSlotsRef.current[curIdx];
      if (
        curSlot.url === resolvedUrl &&
        curSlot.fallbackBg === targetBackdropFallback
      ) {
        return;
      }
      const nextIdx: 0 | 1 = curIdx === 0 ? 1 : 0;
      activeBackdropSlotRef.current = nextIdx;
      setBackdropSlots((prev) =>
        nextIdx === 0
          ? [{ url: resolvedUrl, fallbackBg: targetBackdropFallback }, prev[1]]
          : [prev[0], { url: resolvedUrl, fallbackBg: targetBackdropFallback }]
      );
      setActiveBackdropSlot(nextIdx);
    };

    if (!heroArtUrl) {
      commitSlot(null);
      return;
    }

    let settled = false;
    const finish = (resolvedUrl: string | null) => {
      if (settled) {
        return;
      }
      settled = true;
      window.clearTimeout(timeoutId);
      commitSlot(resolvedUrl);
    };

    const preloader = new Image();
    const timeoutId = window.setTimeout(() => {
      finish(heroArtUrl);
    }, 650);

    preloader.onload = () => {
      finish(heroArtUrl);
    };
    preloader.onerror = () => {
      finish(null);
    };
    preloader.src = heroArtUrl;

    if (preloader.complete && preloader.naturalWidth > 0) {
      finish(heroArtUrl);
    }

    return () => {
      settled = true;
      window.clearTimeout(timeoutId);
      preloader.onload = null;
      preloader.onerror = null;
    };
  }, [heroArtUrl, targetBackdropFallback]);

  return (
    <div ref={shellRef} className="ps-shell">
      <div
        className={`ps-backdrop-layer ${showGameBackdrop ? "game-backdrop" : ""} ${showWelcomeGameArt || showWelcomeCustom ? "welcome-art" : ""}`}
        aria-hidden="true"
      >
        {showWelcomeMidnight && <div className="ps-backdrop-midnight" />}
        {showWelcomeMist && <div className="ps-backdrop-mist" />}
        {isStoreTile && <div className="ps-backdrop-mist" />}
        <div className="ps-backdrop-stage">
          {backdropSlots.map((slot, idx) => (
            <div
              key={idx}
              className={`ps-backdrop-slot ${activeBackdropSlot === idx ? "active" : ""}`}
              style={
                slot.fallbackBg ? { background: slot.fallbackBg } : undefined
              }
            >
              {slot.url && (
                <img
                  src={slot.url}
                  alt=""
                  className="ps-backdrop-slot-img"
                />
              )}
            </div>
          ))}
        </div>
        <div className="ps-backdrop-scrim-side" />
        <div className="ps-backdrop-scrim-bottom" />
      </div>

      <TopNavBar
        activeSection={section}
        onSelectSection={(next) => {
          if (next !== section) {
            playFocusTick();
          }
          setSection(next);
          setHubExpanded(false);
          setFocusZone("rail");
          setStoreSheetGame(null);
          setStoreOpen(false);
          setAllGamesOpen(false);
        }}
        searchOpen={searchOpen}
        searchQuery={searchQuery}
        onToggleSearch={() => {
          setSearchOpen((prev) => {
            const next = !prev;
            if (next) {
              playConfirmChime();
              setSection("games");
              setHubExpanded(false);
              setFocusZone("rail");
            } else {
              playBackTick();
            }
            return next;
          });
        }}
        onCloseSearch={() => {
          playBackTick();
          setSearchOpen(false);
          setFocusZone("rail");
        }}
        onChangeSearch={setSearchQuery}
        downloadsOpen={downloadsOpen}
        onToggleDownloads={() =>
          setDownloadsOpen((prev) => {
            const next = !prev;
            if (next) {
              playConfirmChime();
            } else {
              playBackTick();
            }
            return next;
          })
        }
        hasDownloadsIndicator={hasDownloadsIndicator}
        activeDownloadsCount={activeDownloadsCount}
        friendsOpen={friendsOpen}
        unreadChatTotal={unreadChatCounts.total}
        onOpenFriends={() => {
          playConfirmChime();
          setFriendsOpen(true);
        }}
        trophiesOpen={trophiesOpen}
        onOpenTrophies={() => openTrophiesShowcase("games")}
        settingsOpen={settingsOpen}
        onOpenSettings={() => {
          playConfirmChime();
          setSettingsInitialSection("storage");
          setSettingsOpen(true);
        }}
        controlCenterOpen={controlCenterOpen}
        onToggleControlCenter={toggleControlCenter}
        onOpenCommandPalette={() => {
          playConfirmChime();
          setCommandPaletteOpen(true);
        }}
        chromeInfo={windowChrome}
        isFullscreen={isFullscreen}
        focused={
          !anyOverlayOpen &&
          !searchOpen &&
          !controlCenterOpen &&
          focusZone === "topbar"
        }
        focusIndex={topBarFocusIdx}
        lang={uiLang}
      />

      <main className="ps-main">
        {section === "games" && (
          <HomeView
            tiles={homeTiles}
            selectedTileId={selectedTileId}
            onSelectTileId={setSelectedTileId}
            focusZone={focusZone}
            onSetFocusZone={setFocusZone}
            onEnterTopBar={() => {
              setTopBarFocusIdx(0);
              setFocusZone("topbar");
            }}
            hubExpanded={hubExpanded}
            onSetHubExpanded={handleSetHubExpanded}
            onHubScrollProgress={handleHubScrollProgress}
            hubRefreshVersion={hubRefreshVersion}
            hubScrollRef={hubScrollRef}
            onRegisterLocalOverlay={registerLocalOverlay}
            onRegisterHomeNav={registerHomeNav}
            sources={sources}
            catalog={catalog}
            catalogCount={totalStoreGamesCount}
            featuredStoreGames={featuredStoreGames}
            installedGames={installedGames}
            libraryFolders={libraryFolders}
            downloads={downloads}
            gameUpdates={gameUpdates}
            uploadPeers={uploadPeers}
            lanPeers={lanPeers}
            social={social}
            updater={updater}
            gamepadStatus={gamepadStatus}
            pinnedNotesGameId={pinnedNotes?.gameId ?? null}
            keyboardEnabled={!anyOverlayOpen && !searchOpen && !controlCenterOpen}
            customWelcomeWallpaper={customWelcomeWallpaper}
            moonlightReady={moonlightReady}
            lang={uiLang}
            onWelcomeBackdropChange={setWelcomeBackdrop}
            onCustomWelcomeWallpaperChange={setCustomWelcomeWallpaper}
            onOpenStore={handleOpenStore}
            onOpenStoreForTitle={(title) => {
              handleOpenStoreForTitle(title).catch(() => {});
            }}
            onStartGameUpdate={handleStartGameUpdate}
            onSelectStoreGroup={(group) => setStoreSheetGame(group)}
            onOpenAllGames={() => setAllGamesOpen(true)}
            onOpenDownloads={() => setDownloadsOpen(true)}
            onOpenFriends={() => setFriendsOpen(true)}
            onOpenTrophiesShowcase={(tab) => openTrophiesShowcase(tab ?? "games")}
            onOpenMediaGallery={() => {
              playConfirmChime();
              setMediaGalleryOpen(true);
            }}
            onLaunchGame={handleLaunch}
            onStreamGame={handleStreamMoonlight}
            onSendToLanPeer={handleSendGameToLanPeer}
            onDownloadGame={handleDownloadUnified}
            onPauseDownload={handlePauseDownload}
            onResumeDownload={handleResumeDownload}
            onOpenProperties={(game, tab) => setPropertiesTarget({ game, tab })}
            onOpenStorageSettings={() => {
              setSettingsInitialSection("storage");
              setSettingsOpen(true);
            }}
            onVerifyGame={handleVerifyAll}
            onOpenTrustDetail={openGameDetail}
            onUninstallGame={handleUninstallGame}
            onToggleFavoriteGame={handleToggleFavorite}
            onUpdateGameCollections={handleUpdateGameCollections}
            onTogglePinNotes={handleTogglePinNotes}
            onNotesSaved={(gameId, nextNotes) => {
              setPinnedNotes((prev) =>
                prev && prev.gameId === gameId ? { ...prev, notes: nextNotes } : prev
              );
            }}
            onAddIroh={handleAddIroh}
            onAddHttps={handleAddHttps}
            onAddDht={handleAddDht}
            onImportJson={handleImportJsonSource}
            onAddBulkUrls={handleAddBulkUrls}
            onNotify={pushToast}
          />
        )}

        {section === "host" && (
          <Suspense fallback={null}>
            <HostView
              shareInfo={shareInfo}
              installedGames={installedGames}
              uploadPeers={uploadPeers}
              lanPeers={lanPeers}
              lang={uiLang}
              onStartSharing={handleStartSharing}
              onOpenAddGame={(mode) => {
                setAddGameInitialTab(mode);
                setAddGameOpen(true);
              }}
              onEditGame={(game, tab) => setPropertiesTarget({ game, tab })}
              onStopLocalSeed={async (game) => {
                try {
                  await api.stopSeedingLocalGame(game.game_id);
                  await refreshAll();
                  pushToast(
                    "info",
                    `Stopped local seeding for ${game.title}. Swarm peers will keep serving it.`
                  );
                } catch (error) {
                  pushToast(
                    "error",
                    error instanceof Error
                      ? error.message
                      : "Failed to stop local seeding."
                  );
                }
              }}
              onUnshareGame={handleUnshareGame}
              onSendToLanPeer={handleSendGameToLanPeer}
            />
          </Suspense>
        )}
      </main>

      <Suspense fallback={null}>
        {storeOpen && (
          <StoreView
            open={storeOpen}
            navActive={
              storeOpen &&
              !virtualKeyboard &&
              !shortcutsOpen &&
              !onboardingOpen &&
              !powerCountdown &&
              !launchWarningTarget &&
              !activeTransferOffer &&
              !activeSaveConflict &&
              !pendingDeepLink &&
              !commandPaletteOpen &&
              !localTorrentPath &&
              !storeSheetGame &&
              !detailGame &&
              !detailLoading &&
              !installTarget &&
              !propertiesTarget &&
              !addGameOpen &&
              !settingsOpen &&
              !trophiesOpen &&
              !mediaGalleryOpen &&
              !friendsOpen &&
              !downloadsOpen
            }
            sources={sources}
            wishlist={wishlist}
            initialSearchQuery={storeInitialSearch}
            initialSearchNonce={storeSearchNonce}
            initialSourceUrl={storeInitialSourceUrl}
            initialSourceNonce={storeSourceNonce}
            catalogVersion={hubRefreshVersion}
            syncingAll={syncingAll}
            hydratedGroup={lastHydratedStoreGroup}
            lang={uiLang}
            onRegisterModalNav={registerModalNav}
            onClose={() => {
              setStoreSheetGame(null);
              setStoreOpen(false);
            }}
            onSyncAll={handleSyncAll}
            onSyncSource={handleSyncSource}
            onAddIroh={handleAddIroh}
            onAddHttps={handleAddHttps}
            onAddDht={handleAddDht}
            onSourcesImported={refreshAll}
            onInstallLocalTorrent={handlePickLocalTorrent}
            onRemoveSource={handleRemoveSource}
            onSelectGame={(group) => setStoreSheetGame(group)}
            onOpenVirtualKeyboard={openVirtualKeyboard}
            onNotify={pushToast}
          />
        )}

        {storeSheetGame && (
          <StoreGameSheet
            group={storeSheetGame}
            navActive={
              storeSheetGame !== null &&
              !virtualKeyboard &&
              !shortcutsOpen &&
              !onboardingOpen &&
              !powerCountdown &&
              !launchWarningTarget &&
              !activeTransferOffer &&
              !activeSaveConflict &&
              !pendingDeepLink &&
              !commandPaletteOpen &&
              !localTorrentPath &&
              !detailGame &&
              !detailLoading &&
              !installTarget &&
              !propertiesTarget &&
              !addGameOpen &&
              !settingsOpen &&
              !trophiesOpen &&
              !mediaGalleryOpen &&
              !friendsOpen &&
              !downloadsOpen
            }
            downloads={downloads}
            installedGames={installedGames}
            libraryFolders={libraryFolders}
            smartRepackFilter={settings.smart_repack_filter ?? true}
            preferredRepackLanguages={settings.preferred_repack_languages}
            isWishlisted={storeSheetWishlisted}
            updateNotice={storeSheetUpdateNotice}
            lang={uiLang}
            onRegisterModalNav={registerModalNav}
            onRegisterLocalOverlay={registerLocalOverlay}
            onClose={() => setStoreSheetGame(null)}
            onToggleWishlist={handleToggleWishlist}
            onStartGameUpdate={handleStartGameUpdate}
            onLaunchInstalled={handleLaunch}
            onJumpToHomeGame={(sourceId, gameId) => {
              setStoreSheetGame(null);
              setStoreOpen(false);
              setSection("games");
              setHubExpanded(false);
              setFocusZone("rail");
              setSearchQuery("");
              setSelectedTileId(getGameKey(sourceId, gameId));
            }}
            onInstallPeerdeck={handleInstallPeerdeckOption}
            onInstallExternal={handleInstallExternalOption}
            onPauseDownload={handlePauseDownload}
            onResumeDownload={handleResumeDownload}
            onOpenTrustDetail={(sourceId, gameId) => {
              openGameDetail(sourceId, gameId).catch(() => {});
            }}
            onGroupHydrated={(updated) => {
              setLastHydratedStoreGroup(updated);
              setStoreSheetGame((prev) =>
                prev && prev.normalized_title === updated.normalized_title
                  ? updated
                  : prev
              );
            }}
            onNotify={pushToast}
          />
        )}

        {allGamesOpen && (
          <AllGamesView
            open={allGamesOpen}
            navActive={
              allGamesOpen &&
              !virtualKeyboard &&
              !shortcutsOpen &&
              !onboardingOpen &&
              !powerCountdown &&
              !launchWarningTarget &&
              !activeTransferOffer &&
              !activeSaveConflict &&
              !pendingDeepLink &&
              !commandPaletteOpen &&
              !localTorrentPath &&
              !storeOpen &&
              !storeSheetGame &&
              !detailGame &&
              !detailLoading &&
              !installTarget &&
              !propertiesTarget &&
              !addGameOpen &&
              !settingsOpen &&
              !trophiesOpen &&
              !mediaGalleryOpen &&
              !friendsOpen &&
              !downloadsOpen
            }
            games={allUnifiedGames}
            downloads={downloads}
            updateNotices={gameUpdates}
            lang={uiLang}
            onRegisterModalNav={registerModalNav}
            onRegisterLocalOverlay={registerLocalOverlay}
            onClose={() => setAllGamesOpen(false)}
            onSelectGame={(game) => {
              setSection("games");
              setHubExpanded(false);
              setFocusZone("rail");
              setSearchQuery("");
              setSelectedTileId(game.key);
              setAllGamesOpen(false);
            }}
            onToggleFavorite={handleToggleFavorite}
            onUpdateGameCollections={handleUpdateGameCollections}
            onCollectionImported={refreshAll}
            onRefreshLibrary={refreshAll}
            onArtworkRefreshed={refreshAll}
            onOpenVirtualKeyboard={openVirtualKeyboard}
            onNotify={pushToast}
          />
        )}

        {downloadsOpen && (
          <DownloadsDrawer
            open={downloadsOpen}
            downloads={downloads}
            speedHistory={speedHistory}
            settings={settings}
            updater={updater}
            lang={uiLang}
            soundOnQueueComplete={soundOnQueueComplete}
            downloadSchedule={downloadSchedule}
            powerStatus={powerStatus}
            onChangeAfterQueueAction={handleChangeAfterQueueAction}
            onToggleSoundOnQueueComplete={handleToggleSoundOnQueueComplete}
            onOpenDownloadFolder={handleOpenDownloadFolder}
            onInstallLocalTorrent={handlePickLocalTorrent}
            onClose={() => setDownloadsOpen(false)}
            onPauseDownload={handlePauseDownload}
            onResumeDownload={handleResumeDownload}
            onCancelDownload={handleCancelDownload}
            onPauseAllDownloads={handlePauseAllDownloads}
            onResumeAllDownloads={handleResumeAllDownloads}
            onMoveInQueue={handleMoveDownloadInQueue}
            onSetDownloadPriority={handleSetDownloadPriority}
            onSwitchDownloadMirror={handleSwitchDownloadMirror}
            onTogglePauseWhilePlaying={handleTogglePauseWhilePlaying}
            onNotify={pushToast}
          />
        )}

        {friendsOpen && (
          <FriendsModal
            open={friendsOpen}
            social={social}
            unreadByPeer={unreadChatCounts.by_peer}
            incomingChatMessage={incomingChatMessage}
            installedGames={installedGames}
            shareInfo={shareInfo}
            initialFriendCode={friendsInitialPeerCode}
            initialFriendCodeNonce={friendsPeerNonce}
            lang={uiLang}
            onClose={() => setFriendsOpen(false)}
            onUnreadCountsChanged={setUnreadChatCounts}
            onLanPeerConnected={refreshAll}
            onConnectSharedGame={async (shareCode) => {
              try {
                await handleAddIroh(shareCode);
                setFriendsOpen(false);
                setStoreOpen(true);
              } catch (error) {
                pushToast(
                  "error",
                  error instanceof Error
                    ? error.message
                    : "Failed to connect shared game."
                );
              }
            }}
            onNotify={pushToast}
            onSetDisplayName={async (name) => {
              try {
                setSocial(await api.setDisplayName(name));
                pushToast("success", `Display name updated to ${name}.`);
              } catch (error) {
                pushToast(
                  "error",
                  error instanceof Error ? error.message : "Failed to update display name."
                );
              }
            }}
            onAddFriend={async (code, displayName) => {
              try {
                setSocial(await api.addFriend(code, displayName));
                pushToast("success", "Friend added.");
              } catch (error) {
                pushToast(
                  "error",
                  error instanceof Error ? error.message : "Failed to add friend."
                );
              }
            }}
            onRemoveFriend={async (nodeId) => {
              try {
                setSocial(await api.removeFriend(nodeId));
                pushToast("info", "Friend removed.");
              } catch (error) {
                pushToast(
                  "error",
                  error instanceof Error ? error.message : "Failed to remove friend."
                );
              }
            }}
            onSyncFriendGames={async (shareCode) => {
              try {
                await handleAddIroh(shareCode);
              } catch (error) {
                pushToast(
                  "error",
                  error instanceof Error
                    ? error.message
                    : "Failed to sync shared games."
                );
              }
            }}
            onCreateCircle={async (name) => {
              try {
                await api.createCircle(name);
                setSocial(await api.getSocialState());
                pushToast("success", `Created circle ${name}.`);
              } catch (error) {
                pushToast(
                  "error",
                  error instanceof Error ? error.message : "Failed to create circle."
                );
              }
            }}
            onJoinCircle={async (inviteCode) => {
              try {
                await api.joinCircle(inviteCode);
                setSocial(await api.getSocialState());
                pushToast("success", "Joined circle.");
              } catch (error) {
                pushToast(
                  "error",
                  error instanceof Error ? error.message : "Failed to join circle."
                );
              }
            }}
            onLeaveCircle={async (circleId) => {
              try {
                await api.leaveCircle(circleId);
                setSocial(await api.getSocialState());
                pushToast("info", "Left circle.");
              } catch (error) {
                pushToast(
                  "error",
                  error instanceof Error ? error.message : "Failed to leave circle."
                );
              }
            }}
            onRegenerateCircleInvite={async (circleId) => {
              try {
                const code = await api.createCircleInvite(circleId);
                setSocial(await api.getSocialState());
                pushToast("success", "Invite code rotated.");
                return code;
              } catch (error) {
                pushToast(
                  "error",
                  error instanceof Error ? error.message : "Failed to rotate invite."
                );
                return "";
              }
            }}
            onOpenVirtualKeyboard={openVirtualKeyboard}
          />
        )}

        {trophiesOpen && (
          <TrophiesShowcaseModal
            open={trophiesOpen}
            navActive={
              trophiesOpen &&
              !virtualKeyboard &&
              !shortcutsOpen &&
              !onboardingOpen &&
              !powerCountdown &&
              !launchWarningTarget &&
              !activeTransferOffer &&
              !activeSaveConflict &&
              !pendingDeepLink &&
              !commandPaletteOpen &&
              !localTorrentPath &&
              !installTarget &&
              !propertiesTarget &&
              !detailGame &&
              !detailLoading &&
              !addGameOpen &&
              !settingsOpen &&
              !mediaGalleryOpen
            }
            initialTab={trophiesInitialTab}
            playerName={social?.display_name ?? "Player"}
            lang={uiLang}
            onRegisterModalNav={registerModalNav}
            onClose={() => setTrophiesOpen(false)}
            onOpenGameTrophies={handleOpenGameTrophies}
            onNotify={pushToast}
          />
        )}

        {mediaGalleryOpen && (
          <MediaGalleryModal
            open={mediaGalleryOpen}
            lang={uiLang}
            onRegisterLocalOverlay={registerLocalOverlay}
            onClose={() => setMediaGalleryOpen(false)}
            onMediaChanged={() => setHubRefreshVersion((v) => v + 1)}
            onNotify={pushToast}
          />
        )}

        {localTorrentPath && (
          <LocalTorrentModal
            initialTorrentPath={localTorrentPath}
            smartRepackFilter={settings.smart_repack_filter ?? true}
            preferredRepackLanguages={settings.preferred_repack_languages}
            lang={uiLang}
            onRegisterLocalOverlay={registerLocalOverlay}
            onClose={() => setLocalTorrentPath(null)}
            onInstalled={handleLocalTorrentInstalled}
          />
        )}

        {pendingDeepLink && (
          <DeepLinkModal
            payload={pendingDeepLink}
            folders={libraryFolders}
            lang={uiLang}
            onRegisterLocalOverlay={registerLocalOverlay}
            onClose={() => setPendingDeepLink(null)}
            onMagnetInstalled={async (download) => {
              setDownloads(await api.listDownloads());
              setDownloadsOpen(true);
              pushToast(
                "success",
                `${translate(uiLang, "deeplink.magnetStartedToast")}: ${download.title}`
              );
            }}
            onCollectionImported={async (result) => {
              await refreshAll();
              pushToast(
                "success",
                `${translate(uiLang, "collections.importedToast")}: ${result.collection_name} (${result.matched_installed} ${translate(
                  uiLang,
                  "collections.matchedWord"
                )}, ${result.added_to_wishlist} ${translate(
                  uiLang,
                  "collections.wishlistedWord"
                )})`
              );
            }}
            onOpenStore={handleOpenStore}
          />
        )}

        {settingsOpen && (
          <SettingsModal
            open={settingsOpen}
            initialSection={settingsInitialSection}
            settings={settings}
            autostartEnabled={autostartEnabled}
            daemonStatus={daemonStatus}
            folders={libraryFolders}
            installedGames={installedGames}
            updater={updater}
            gamepadStatus={gamepadStatus}
            lang={uiLang}
            onClose={() => setSettingsOpen(false)}
            onSaveSettings={handleSaveSettings}
            onUpdateSettingsLive={handleUpdateSettingsLive}
            onChangeUiLanguage={handleChangeUiLanguage}
            onRegisterLocalOverlay={registerLocalOverlay}
            onPickFolder={api.pickFolder}
            onAddFolder={async (label, path) => {
              try {
                await api.addLibraryFolder(label, path);
                setLibraryFolders(await api.listLibraryFolders());
                pushToast("success", `Added folder ${label}.`);
              } catch (error) {
                pushToast(
                  "error",
                  error instanceof Error ? error.message : "Failed to add folder."
                );
              }
            }}
            onRemoveFolder={async (folderId) => {
              try {
                await api.removeLibraryFolder(folderId);
                setLibraryFolders(await api.listLibraryFolders());
                pushToast("info", "Folder removed.");
              } catch (error) {
                pushToast(
                  "error",
                  error instanceof Error ? error.message : "Failed to remove folder."
                );
              }
            }}
            onSetDefaultFolder={async (folderId) => {
              try {
                setLibraryFolders(await api.setDefaultLibraryFolder(folderId));
                pushToast("success", "Default drive updated.");
              } catch (error) {
                pushToast(
                  "error",
                  error instanceof Error ? error.message : "Failed to set default drive."
                );
              }
            }}
            onMoveGame={async (sourceId, gameId, targetFolderId) => {
              try {
                await api.moveInstalledGame(sourceId, gameId, targetFolderId);
                await refreshAll();
                pushToast("success", "Game moved.");
              } catch (error) {
                pushToast(
                  "error",
                  error instanceof Error ? error.message : "Failed to move game."
                );
              }
            }}
            onVerifyGame={handleVerifyAll}
            onOpenFolder={handleOpenFolder}
            onUninstallGame={handleUninstallGame}
            onExportBackup={handleExportBackup}
            onImportBackup={handleImportBackup}
            onDownloadScheduleChanged={(nextSched, nextPower) => {
              setDownloadSchedule(nextSched);
              if (nextPower) {
                setPowerStatus(nextPower);
              }
            }}
            onMoonlightStatusChanged={setMoonlightStatus}
            onOpenVirtualKeyboard={openVirtualKeyboard}
            onOpenOnboarding={() => {
              closeAllOverlays();
              setOnboardingOpen(true);
            }}
            onOpenShortcuts={() => {
              setShortcutsOpen(true);
            }}
            onNotify={pushToast}
          />
        )}

        {addGameOpen && (
          <AddGameModal
            open={addGameOpen}
            initialTab={addGameInitialTab}
            lang={uiLang}
            onClose={() => setAddGameOpen(false)}
            onAdded={handleGamesAdded}
          />
        )}

        {(detailGame || detailLoading) && (
          <GameDetailModal
            detail={detailGame}
            loading={detailLoading}
            activeDownload={detailActiveDownload}
            lang={uiLang}
            onClose={() => {
              setDetailGame(null);
              setDetailLoading(false);
            }}
            onRequestInstall={(detail) => {
              handleRequestDownload({
                sourceId: detail.source_id,
                gameId: detail.game_id,
                title: detail.title,
                version: detail.version,
                sizeBytes: detail.total_size_bytes
              });
            }}
            onLaunch={handleLaunch}
            onOpenDownloads={() => setDownloadsOpen(true)}
          />
        )}

        {propertiesTarget && (
          <GamePropertiesModal
            game={propertiesTarget.game}
            initialTab={propertiesTarget.tab}
            pinnedNotesGameId={pinnedNotes?.gameId ?? null}
            pendingSaveConflict={
              pendingSaveConflicts.find(
                (item) => item.game_id === propertiesTarget.game.game_id
              ) ?? null
            }
            lang={uiLang}
            onRegisterLocalOverlay={registerLocalOverlay}
            onClose={() => {
              setPropertiesTarget(null);
              setHubRefreshVersion((v) => v + 1);
            }}
            onUpdated={refreshAll}
            onTogglePinNotes={(game, notes) => handleTogglePinNotes(game, notes)}
            onNotesSaved={(gameId, nextNotes) => {
              setPinnedNotes((prev) =>
                prev && prev.gameId === gameId ? { ...prev, notes: nextNotes } : prev
              );
              setHubRefreshVersion((v) => v + 1);
            }}
            onOpenSaveConflict={(conflict) => {
              setPendingSaveConflicts((prev) => [
                conflict,
                ...prev.filter((item) => item.game_id !== conflict.game_id)
              ]);
              setActiveSaveConflict(conflict);
            }}
            onSaveConflictDetected={(conflict) => {
              setPendingSaveConflicts((prev) => [
                conflict,
                ...prev.filter((item) => item.game_id !== conflict.game_id)
              ]);
            }}
            onTriggerTrophyToast={showTrophyToast}
            onNotify={pushToast}
          />
        )}

        {pendingTransferOffers.length > 0 && (
          <TransferOfferModal
            offers={pendingTransferOffers}
            libraryFolders={libraryFolders}
            suspended={
              virtualKeyboard !== null ||
              shortcutsOpen ||
              onboardingOpen ||
              powerCountdown !== null ||
              launchWarningTarget !== null ||
              activeSaveConflict !== null
            }
            lang={uiLang}
            onRegisterLocalOverlay={registerLocalOverlay}
            onAccept={handleAcceptTransferOffer}
            onDecline={handleDeclineTransferOffer}
          />
        )}

        {activeSaveConflict && (
          <SaveConflictModal
            conflict={activeSaveConflict}
            gameTitle={
              activeSaveConflict.game_title ||
              installedGames.find((g) => g.game_id === activeSaveConflict.game_id)
                ?.title ||
              activeSaveConflict.game_id
            }
            lang={uiLang}
            onRegisterLocalOverlay={registerLocalOverlay}
            onResolve={handleResolveActiveSaveConflict}
            onDecideLater={() => setActiveSaveConflict(null)}
          />
        )}

        {launchWarningTarget && (
          <LaunchSafetyModal
            target={launchWarningTarget}
            lang={uiLang}
            onRegisterLocalOverlay={registerLocalOverlay}
            onCancel={() => setLaunchWarningTarget(null)}
            onLaunchAnyway={handleLaunchAnyway}
          />
        )}

        {powerCountdown && powerCountdown.remaining_secs > 0 && (
          <PowerCountdownModal
            countdown={powerCountdown}
            lang={uiLang}
            onRegisterLocalOverlay={registerLocalOverlay}
            onCancel={handleCancelPowerCountdown}
          />
        )}

        {controlCenterOpen && !anyOverlayOpen && (
          <ControlCenter
            open={controlCenterOpen && !anyOverlayOpen}
            installedGames={installedGames}
            hasDownloadsIndicator={hasDownloadsIndicator}
            activeDownloadsCount={activeDownloadsCount}
            onlineFriendsCount={onlineFriendsCount}
            unreadChatTotal={unreadChatCounts.total}
            gamepadStatus={gamepadStatus}
            isFullscreen={isFullscreen}
            companionOpen={pinnedNotes !== null}
            lang={uiLang}
            onRegisterLocalOverlay={registerLocalOverlay}
            onClose={() => setControlCenterOpen(false)}
            onJumpHome={() => {
              setSection("games");
              setHubExpanded(false);
              setStoreSheetGame(null);
              setStoreOpen(false);
              setAllGamesOpen(false);
              setSearchQuery("");
              setSelectedTileId(
                sources.length > 0 || allUnifiedGames.length > 0
                  ? WELCOME_TILE_ID
                  : STORE_TILE_ID
              );
              setFocusZone("rail");
            }}
            onLaunchGame={handleLaunch}
            onOpenDownloads={() => setDownloadsOpen(true)}
            onOpenFriends={() => setFriendsOpen(true)}
            onOpenTrophiesShowcase={() => openTrophiesShowcase("games")}
            onOpenMediaGallery={() => setMediaGalleryOpen(true)}
            onToggleCompanionOverlay={() => {
              handleToggleCompanionOverlay().catch(() => {});
            }}
            onOpenKeyboard={openQuickVirtualKeyboard}
            onOpenShortcuts={() => setShortcutsOpen(true)}
            onToggleFullscreen={toggleFullscreen}
            onOpenSettings={() => {
              setSettingsInitialSection("storage");
              setSettingsOpen(true);
            }}
          />
        )}

        {commandPaletteOpen && (
          <CommandPaletteModal
            open={commandPaletteOpen}
            suspended={
              virtualKeyboard !== null ||
              shortcutsOpen ||
              onboardingOpen ||
              pendingTransferOffers.length > 0 ||
              powerCountdown !== null ||
              launchWarningTarget !== null ||
              activeSaveConflict !== null
            }
            installedGames={installedGames}
            wishlist={wishlist}
            friends={social?.friends ?? []}
            isFullscreen={isFullscreen}
            lang={uiLang}
            onRegisterLocalOverlay={registerLocalOverlay}
            onClose={() => setCommandPaletteOpen(false)}
            onJumpToGame={handleJumpToInstalledGame}
            onLaunchGame={(sourceId, gameId) => {
              handleLaunch(sourceId, gameId).catch(() => {});
            }}
            onOpenStoreForTitle={(title) => {
              handleOpenStoreForTitle(title).catch(() => {});
            }}
            onOpenStore={handleOpenStore}
            onOpenAutoDetect={() => {
              closeAllOverlays();
              setAddGameInitialTab("autodiscover");
              setAddGameOpen(true);
            }}
            onInstallTorrent={() => {
              closeAllOverlays();
              handlePickLocalTorrent().catch(() => {});
            }}
            onOpenTrophiesActivity={() => {
              closeAllOverlays();
              openTrophiesShowcase("activity");
            }}
            onOpenMediaGallery={() => {
              closeAllOverlays();
              setMediaGalleryOpen(true);
            }}
            onOpenDownloads={() => {
              closeAllOverlays();
              setDownloadsOpen(true);
            }}
            onOpenFriends={() => {
              closeAllOverlays();
              setFriendsOpen(true);
            }}
            onOpenSettings={() => {
              closeAllOverlays();
              setSettingsInitialSection("storage");
              setSettingsOpen(true);
            }}
            onOpenOnboarding={() => {
              closeAllOverlays();
              setOnboardingOpen(true);
            }}
            onOpenShortcuts={() => {
              setShortcutsOpen(true);
            }}
            onToggleFullscreen={() => {
              toggleFullscreen().catch(() => {});
            }}
            onSwitchLanguage={() => {
              handleChangeUiLanguage(uiLang === "ru" ? "en" : "ru").catch(() => {});
            }}
            onOpenVirtualKeyboard={openVirtualKeyboard}
          />
        )}

        {onboardingOpen && (
          <OnboardingModal
            open={onboardingOpen}
            suspended={virtualKeyboard !== null || shortcutsOpen}
            settings={settings}
            sourcesCount={sources.length}
            lang={uiLang}
            onRegisterLocalOverlay={registerLocalOverlay}
            onUpdateSettings={handleUpdateSettingsLive}
            onGamesImported={handleGamesAdded}
            onAddIroh={handleAddIroh}
            onAddHttps={handleAddHttps}
            onAddDht={handleAddDht}
            onImportJson={handleImportJsonSource}
            onAddBulkUrls={handleAddBulkUrls}
            onSourcesChanged={refreshAll}
            onOpenVirtualKeyboard={openVirtualKeyboard}
            onNotify={pushToast}
            onClose={() => setOnboardingOpen(false)}
          />
        )}

        {shortcutsOpen && (
          <ShortcutsModal
            open={shortcutsOpen}
            suspended={virtualKeyboard !== null}
            lang={uiLang}
            gamepadStatus={gamepadStatus}
            controllerGlyphStyle={settings.controller_glyph_style}
            swapConfirmCancel={Boolean(settings.gamepad_swap_confirm_cancel)}
            onRegisterLocalOverlay={registerLocalOverlay}
            onClose={() => setShortcutsOpen(false)}
          />
        )}

        {virtualKeyboard && (
          <GamepadKeyboardModal
            config={virtualKeyboard}
            lang={uiLang}
            onRegisterLocalOverlay={registerKeyboardOverlay}
            onClose={() => setVirtualKeyboard(null)}
          />
        )}
      </Suspense>

      <InstallDialog
        target={installTarget}
        folders={libraryFolders}
        onClose={() => setInstallTarget(null)}
        onConfirm={handleConfirmInstall}
      />

      {pinnedNotes && (
        <FloatingNotesWidget
          gameTitle={pinnedNotes.gameTitle}
          notes={pinnedNotes.notes}
          sourceId={pinnedNotes.sourceId || null}
          gameId={pinnedNotes.gameId || null}
          playtimeSeconds={
            installedGames.find(
              (g) =>
                g.source_id === pinnedNotes.sourceId &&
                g.game_id === pinnedNotes.gameId
            )?.playtime_seconds ?? 0
          }
          friends={social?.friends ?? []}
          unreadByPeer={unreadChatCounts.by_peer}
          incomingChatMessage={incomingChatMessage}
          lang={uiLang}
          onUnreadCountsChanged={setUnreadChatCounts}
          onOpenFriendsChat={() => setFriendsOpen(true)}
          onNotify={pushToast}
          onSaveNotes={handleSavePinnedNotes}
          onClose={() => setPinnedNotes(null)}
        />
      )}

      <PSPromptBar
        gamepadStatus={gamepadStatus}
        controllerGlyphStyle={settings.controller_glyph_style}
        swapConfirmCancel={Boolean(settings.gamepad_swap_confirm_cancel)}
        section={section}
        focusZone={focusZone}
        activeTileKind={activeTile?.kind ?? null}
        hubExpanded={hubExpanded}
        anyOverlayOpen={anyOverlayOpen}
        controlCenterOpen={controlCenterOpen && !anyOverlayOpen}
        searchOpen={searchOpen}
        hidden={downloadsOpen}
        lang={uiLang}
      />

      <TrophyToast
        notification={trophyNotification}
        lang={uiLang}
        onDismiss={() => setTrophyNotification(null)}
      />

      {toasts.length > 0 && (
        <div className="ps-toast-stack" role="status" aria-live="polite">
          {toasts.map((toast) => (
            <div key={toast.id} className={`ps-toast ${toast.tone}`}>
              <span>{toast.message}</span>
              <button
                type="button"
                className="ps-icon-btn"
                style={{ width: 24, height: 24 }}
                onClick={() =>
                  setToasts((prev) => prev.filter((item) => item.id !== toast.id))
                }
                aria-label="Dismiss notification"
              >
                <X size={13} />
              </button>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

export default App;
