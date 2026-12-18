import { useCallback, useEffect, useMemo, useState } from "react";
import { X } from "lucide-react";
import * as api from "./api/client";
import { AddGameModal } from "./components/AddGameModal";
import { ControlCenterDrawer } from "./components/ControlCenterDrawer";
import { FloatingNotesWidget } from "./components/FloatingNotesWidget";
import { FriendsView } from "./components/FriendsView";
import { GameDetailModal } from "./components/GameDetailModal";
import { GamePropertiesModal } from "./components/GamePropertiesModal";
import {
  InstallDialog,
  type InstallDialogTarget
} from "./components/InstallDialog";
import { getInstalledKey, LibraryView } from "./components/LibraryView";
import { SafeImage } from "./components/SafeImage";
import { SettingsView } from "./components/SettingsView";
import { StorageView } from "./components/StorageView";
import { StoreView } from "./components/StoreView";
import { TopNavBar } from "./components/TopNavBar";
import {
  TrophyToast,
  type TrophyNotification
} from "./components/TrophyToast";
import { useGamepad } from "./hooks/useGamepad";
import { useUpdater } from "./hooks/useUpdater";
import type {
  AppSettings,
  CatalogEntryView,
  DaemonStatus,
  DownloadView,
  GameDetailView,
  InstalledGameView,
  LibraryFolderView,
  NavSection,
  PropertiesTab,
  ShareInfo,
  SocialStateView,
  SourceView,
  TrophyView,
  UploadPeerView
} from "./types/opendepot";
import { getCoverGradient } from "./utils/format";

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
  pause_downloads_while_playing: true,
  steamgriddb_api_key: "",
  autostart_minimized: false,
  unload_webview_on_close: true,
  prefer_dht_fallback: true
};

const DEFAULT_DAEMON: DaemonStatus = {
  running: true,
  tray_active: true,
  unload_webview_on_close: true,
  dht_nodes: 0
};

const NAV_ORDER: NavSection[] = ["library", "store", "storage", "friends"];

export function App() {
  const [section, setSection] = useState<NavSection>("library");
  const [searchQuery, setSearchQuery] = useState("");
  const [selectedLibraryKey, setSelectedLibraryKey] = useState<string | null>(null);

  const [sources, setSources] = useState<SourceView[]>([]);
  const [catalog, setCatalog] = useState<CatalogEntryView[]>([]);
  const [installedGames, setInstalledGames] = useState<InstalledGameView[]>([]);
  const [downloads, setDownloads] = useState<DownloadView[]>([]);
  const [uploadPeers, setUploadPeers] = useState<UploadPeerView[]>([]);
  const [libraryFolders, setLibraryFolders] = useState<LibraryFolderView[]>([]);
  const [social, setSocial] = useState<SocialStateView | null>(null);
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [autostartEnabled, setAutostartEnabled] = useState(false);
  const [daemonStatus, setDaemonStatus] = useState<DaemonStatus>(DEFAULT_DAEMON);
  const [shareInfo, setShareInfo] = useState<ShareInfo | null>(null);
  const [syncingAll, setSyncingAll] = useState(false);

  const [addGameOpen, setAddGameOpen] = useState(false);
  const [controlCenterOpen, setControlCenterOpen] = useState(false);
  const [sourcesDrawerOpen, setSourcesDrawerOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [detailGame, setDetailGame] = useState<GameDetailView | null>(null);
  const [detailLoading, setDetailLoading] = useState(false);
  const [installTarget, setInstallTarget] = useState<InstallDialogTarget | null>(null);
  const [propertiesTarget, setPropertiesTarget] = useState<{
    game: InstalledGameView;
    tab: PropertiesTab;
  } | null>(null);
  const [pinnedNotes, setPinnedNotes] = useState<PinnedNotesState | null>(null);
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

  const showTrophyToast = useCallback((gameTitle: string, trophy: TrophyView) => {
    const id = Date.now();
    setTrophyNotification({ id, gameTitle, trophy });
    window.setTimeout(() => {
      setTrophyNotification((prev) => (prev && prev.id === id ? null : prev));
    }, 5200);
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
      nextAutostart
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
      api.getAutostartEnabled().catch(() => false)
    ]);

    setSources(nextSources);
    setCatalog(nextCatalog);
    setInstalledGames(nextInstalled);
    setDownloads(nextDownloads);
    setSettings(nextSettings);
    setDaemonStatus(nextDaemon);
    setShareInfo(nextShare);
    setLibraryFolders(nextFolders);
    setUploadPeers(nextPeers);
    setSocial(nextSocial);
    setAutostartEnabled(nextAutostart);
  }, []);

  useEffect(() => {
    refreshAll().catch((error) => {
      pushToast(
        "error",
        error instanceof Error ? error.message : "Failed to initialize Peerdeck state."
      );
    });
  }, [refreshAll, pushToast]);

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
            api
              .getShareInfo()
              .then((info) => {
                if (active) {
                  setShareInfo(info);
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
    };

    bind().catch(() => {});

    return () => {
      active = false;
      for (const unlisten of unlisteners) {
        unlisten();
      }
    };
  }, [showTrophyToast]);

  useEffect(() => {
    if (!controlCenterOpen) {
      return;
    }
    const loadPeers = () => {
      api
        .listActiveUploadPeers()
        .then(setUploadPeers)
        .catch(() => {});
    };
    loadPeers();
    const id = window.setInterval(loadPeers, 4000);
    return () => window.clearInterval(id);
  }, [controlCenterOpen]);

  const activeHeroGame = useMemo(() => {
    if (installedGames.length === 0) {
      return null;
    }
    return (
      installedGames.find((g) => getInstalledKey(g) === selectedLibraryKey) ??
      installedGames[0]
    );
  }, [installedGames, selectedLibraryKey]);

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

  const handleGamesAdded = useCallback(
    async (entries: CatalogEntryView[]) => {
      await refreshAll();
      setSection("library");
      if (entries.length === 1) {
        pushToast(
          "success",
          `${entries[0].title} added to Library and ready to share.`
        );
      } else if (entries.length > 1) {
        pushToast(
          "success",
          `Imported ${entries.length} games to your Library.`
        );
      }
    },
    [refreshAll, pushToast]
  );

  const handleLaunch = useCallback(
    async (sourceId: string, gameId: string) => {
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

  const handleConfirmInstall = useCallback(
    async (
      sourceId: string,
      gameId: string,
      folderId: string | null
    ): Promise<boolean> => {
      try {
        const dl = await api.installGame(sourceId, gameId, folderId);
        setDownloads(await api.listDownloads());
        setDetailGame(null);
        setControlCenterOpen(true);
        pushToast("success", `Started downloading ${dl.title} v${dl.version}.`);
        return true;
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Installation failed."
        );
        return false;
      }
    },
    [pushToast]
  );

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
        pushToast("info", `Opened folder ${game.install_path}`);
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Unable to open folder."
        );
      }
    },
    [pushToast]
  );

  const handleQuickSyncSaves = useCallback(
    async (game: InstalledGameView) => {
      try {
        const result = await api.syncGameSaves(game.source_id, game.game_id);
        if (result.status === "conflict") {
          setPropertiesTarget({ game, tab: "saves" });
          pushToast("info", result.message);
        } else {
          pushToast(result.status === "error" ? "error" : "success", result.message);
        }
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Save sync failed."
        );
      }
    },
    [pushToast]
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
      try {
        const existing = await api.getGameProperties(
          pinnedNotes.sourceId,
          pinnedNotes.gameId
        );
        await api.updateGameProperties({ ...existing, notes: nextNotes });
        setPinnedNotes((prev) => (prev ? { ...prev, notes: nextNotes } : null));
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

  const handleSyncAll = useCallback(async () => {
    setSyncingAll(true);
    try {
      const results = await api.syncAllSources();
      await refreshAll();
      pushToast("success", `Synced ${results.length} catalog sources.`);
    } catch (error) {
      pushToast(
        "error",
        error instanceof Error ? error.message : "Source sync failed."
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
        pushToast("success", `${result.source_name}: ${result.message}`);
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Failed to sync source."
        );
      }
    },
    [refreshAll, pushToast]
  );

  const handleAddIroh = useCallback(
    async (code: string) => {
      const created = await api.addSourceIroh(code);
      await refreshAll();
      pushToast("success", `Connected to ${created.name} over Internet P2P.`);
    },
    [refreshAll, pushToast]
  );

  const handleAddHttps = useCallback(
    async (url: string) => {
      const created = await api.addSourceHttps(url);
      await refreshAll();
      pushToast("success", `Subscribed to ${created.name} via HTTPS.`);
    },
    [refreshAll, pushToast]
  );

  const handleAddDht = useCallback(
    async (publicKey: string, salt?: string) => {
      const created = await api.addSourceDht(publicKey, salt);
      await refreshAll();
      pushToast("success", `Subscribed to ${created.name} via DHT BEP 44.`);
    },
    [refreshAll, pushToast]
  );

  const handleRemoveSource = useCallback(
    async (sourceId: string) => {
      try {
        await api.removeSource(sourceId);
        await refreshAll();
        pushToast("info", "Source removed from local catalog.");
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
      pushToast("success", `Local sharing active at ${info.share_url}`);
    } catch (error) {
      pushToast(
        "error",
        error instanceof Error ? error.message : "Failed to start local sharing."
      );
    }
  }, [pushToast]);

  const handleSaveSettings = useCallback(
    async (next: AppSettings, autostart: boolean) => {
      try {
        const saved = await api.updateSettings(next);
        await api
          .setBandwidthLimits(
            next.download_limit_kbps ?? 0,
            next.upload_limit_kbps
          )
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
        const next: AppSettings = {
          ...settings,
          pause_downloads_while_playing: enabled
        };
        const saved = await api.updateSettings(next);
        setSettings(saved);
        pushToast(
          "info",
          enabled
            ? "Downloads will pause automatically while playing."
            : "Downloads will continue while playing."
        );
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Unable to update setting."
        );
      }
    },
    [settings, pushToast]
  );

  const handleApplySpeedPreset = useCallback(
    async (kbps: number) => {
      try {
        const saved = await api.setBandwidthLimits(kbps, settings.upload_limit_kbps);
        setSettings(saved);
        pushToast(
          "success",
          kbps === 0
            ? "Download speed limit set to Unlimited."
            : `Download limit set to ${Math.round(kbps / 1024)} MB/s.`
        );
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Unable to update bandwidth limit."
        );
      }
    },
    [settings.upload_limit_kbps, pushToast]
  );

  const anyOverlayOpen =
    addGameOpen ||
    settingsOpen ||
    controlCenterOpen ||
    sourcesDrawerOpen ||
    detailGame !== null ||
    detailLoading ||
    installTarget !== null ||
    propertiesTarget !== null;

  const closeTopOverlay = useCallback(() => {
    if (installTarget) {
      setInstallTarget(null);
    } else if (propertiesTarget) {
      setPropertiesTarget(null);
    } else if (detailGame || detailLoading) {
      setDetailGame(null);
      setDetailLoading(false);
    } else if (addGameOpen) {
      setAddGameOpen(false);
    } else if (settingsOpen) {
      setSettingsOpen(false);
    } else if (controlCenterOpen) {
      setControlCenterOpen(false);
    } else if (sourcesDrawerOpen) {
      setSourcesDrawerOpen(false);
    }
  }, [
    installTarget,
    propertiesTarget,
    detailGame,
    detailLoading,
    addGameOpen,
    settingsOpen,
    controlCenterOpen,
    sourcesDrawerOpen
  ]);

  useEffect(() => {
    if (!anyOverlayOpen) {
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
  }, [anyOverlayOpen, closeTopOverlay]);

  const gamepad = useGamepad({
    onPrevTab: () => {
      if (anyOverlayOpen) {
        return;
      }
      const idx = NAV_ORDER.indexOf(section);
      setSection(NAV_ORDER[(idx - 1 + NAV_ORDER.length) % NAV_ORDER.length]);
    },
    onNextTab: () => {
      if (anyOverlayOpen) {
        return;
      }
      const idx = NAV_ORDER.indexOf(section);
      setSection(NAV_ORDER[(idx + 1) % NAV_ORDER.length]);
    },
    onLeft: () => {
      if (anyOverlayOpen || section !== "library" || installedGames.length === 0) {
        return;
      }
      const idx = installedGames.findIndex(
        (g) => getInstalledKey(g) === selectedLibraryKey
      );
      const safeIdx = idx < 0 ? 0 : idx;
      const prev =
        installedGames[
          (safeIdx - 1 + installedGames.length) % installedGames.length
        ];
      setSelectedLibraryKey(getInstalledKey(prev));
    },
    onRight: () => {
      if (anyOverlayOpen || section !== "library" || installedGames.length === 0) {
        return;
      }
      const idx = installedGames.findIndex(
        (g) => getInstalledKey(g) === selectedLibraryKey
      );
      const safeIdx = idx < 0 ? 0 : idx;
      const next = installedGames[(safeIdx + 1) % installedGames.length];
      setSelectedLibraryKey(getInstalledKey(next));
    },
    onConfirm: () => {
      if (anyOverlayOpen) {
        return;
      }
      if (
        section === "library" &&
        activeHeroGame &&
        activeHeroGame.trust_status !== "revoked"
      ) {
        handleLaunch(activeHeroGame.source_id, activeHeroGame.game_id);
      }
    },
    onBack: closeTopOverlay
  });

  const activeDownloadCount = useMemo(
    () =>
      downloads.filter(
        (item) =>
          item.state === "downloading" ||
          item.state === "queued" ||
          item.state === "verifying"
      ).length,
    [downloads]
  );

  const totalDownloadBps = useMemo(
    () => downloads.reduce((sum, item) => sum + item.download_speed_bps, 0),
    [downloads]
  );

  const friendsOnlineCount = useMemo(
    () =>
      social
        ? social.friends.filter(
            (f) => f.status === "online" || f.status === "playing"
          ).length
        : 0,
    [social]
  );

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

  const heroArtUrl = activeHeroGame?.hero_url || activeHeroGame?.cover_url || null;
  const fallbackHero = getCoverGradient(activeHeroGame?.title ?? "Peerdeck");

  return (
    <div className="ps-shell">
      <div className="ps-backdrop-layer" aria-hidden="true">
        <div
          className="ps-backdrop-image"
          style={{ background: fallbackHero.heroBackground }}
        />
        <SafeImage
          src={heroArtUrl}
          alt=""
          className="ps-backdrop-image"
        />
        <div className="ps-backdrop-vignette" />
        <div className="ps-backdrop-ambient" />
      </div>

      <TopNavBar
        activeSection={section}
        onSelectSection={setSection}
        searchQuery={searchQuery}
        onChangeSearch={setSearchQuery}
        onOpenAddGame={() => setAddGameOpen(true)}
        controlCenterOpen={controlCenterOpen}
        onToggleControlCenter={() => setControlCenterOpen((prev) => !prev)}
        onOpenSettings={() => setSettingsOpen(true)}
        activeDownloadCount={activeDownloadCount}
        totalDownloadBps={totalDownloadBps}
        hasUpdateAvailable={updater.status === "available"}
        libraryCount={installedGames.length}
        friendsOnlineCount={friendsOnlineCount}
        gamepadConnected={gamepad.connected}
      />

      <main className="ps-main">
        {section === "library" && (
          <LibraryView
            installedGames={installedGames}
            selectedGameKey={selectedLibraryKey}
            onSelectGameKey={setSelectedLibraryKey}
            searchQuery={searchQuery}
            onClearSearch={() => setSearchQuery("")}
            keyboardEnabled={!anyOverlayOpen}
            pinnedNotesGameId={pinnedNotes?.gameId ?? null}
            onLaunch={handleLaunch}
            onOpenProperties={(game, tab) => setPropertiesTarget({ game, tab })}
            onTogglePinNotes={(game) => handleTogglePinNotes(game)}
            onQuickSyncSaves={handleQuickSyncSaves}
            onVerifyAll={handleVerifyAll}
            onOpenFolder={handleOpenFolder}
            onOpenDetail={openGameDetail}
            onOpenAddGame={() => setAddGameOpen(true)}
            onGoToStore={() => setSection("store")}
          />
        )}

        {section === "store" && (
          <StoreView
            entries={catalog}
            sources={sources}
            shareInfo={shareInfo}
            searchQuery={searchQuery}
            onClearSearch={() => setSearchQuery("")}
            sourcesDrawerOpen={sourcesDrawerOpen}
            onSetSourcesDrawerOpen={setSourcesDrawerOpen}
            syncingAll={syncingAll}
            onSyncAll={handleSyncAll}
            onSyncSource={handleSyncSource}
            onAddIroh={handleAddIroh}
            onAddHttps={handleAddHttps}
            onAddDht={handleAddDht}
            onRemoveSource={handleRemoveSource}
            onStartSharing={handleStartSharing}
            onSelectGame={(entry) =>
              openGameDetail(entry.source_id, entry.game_id)
            }
            onOpenAddGame={() => setAddGameOpen(true)}
          />
        )}

        {section === "storage" && (
          <StorageView
            folders={libraryFolders}
            installedGames={installedGames}
            onPickFolder={api.pickFolder}
            onAddFolder={async (label, path) => {
              try {
                await api.addLibraryFolder(label, path);
                setLibraryFolders(await api.listLibraryFolders());
                pushToast("success", `Added library folder ${label}.`);
              } catch (error) {
                pushToast(
                  "error",
                  error instanceof Error
                    ? error.message
                    : "Failed to add library folder."
                );
              }
            }}
            onRemoveFolder={async (folderId) => {
              try {
                await api.removeLibraryFolder(folderId);
                setLibraryFolders(await api.listLibraryFolders());
                pushToast("info", "Library folder removed.");
              } catch (error) {
                pushToast(
                  "error",
                  error instanceof Error
                    ? error.message
                    : "Failed to remove library folder."
                );
              }
            }}
            onSetDefaultFolder={async (folderId) => {
              try {
                setLibraryFolders(await api.setDefaultLibraryFolder(folderId));
                pushToast("success", "Default installation drive updated.");
              } catch (error) {
                pushToast(
                  "error",
                  error instanceof Error
                    ? error.message
                    : "Failed to update default drive."
                );
              }
            }}
            onMoveGame={async (sourceId, gameId, targetFolderId) => {
              try {
                await api.moveInstalledGame(sourceId, gameId, targetFolderId);
                await refreshAll();
                pushToast("success", "Game moved to target drive.");
              } catch (error) {
                pushToast(
                  "error",
                  error instanceof Error ? error.message : "Failed to move game."
                );
              }
            }}
            onVerifyAll={handleVerifyAll}
            onOpenFolder={handleOpenFolder}
            onUninstall={async (sourceId, gameId) => {
              try {
                await api.uninstallGame(sourceId, gameId);
                await refreshAll();
                pushToast("info", "Game uninstalled from local library.");
              } catch (error) {
                pushToast(
                  "error",
                  error instanceof Error
                    ? error.message
                    : "Failed to uninstall game."
                );
              }
            }}
          />
        )}

        {section === "friends" && (
          <FriendsView
            social={social}
            onSetDisplayName={async (name) => {
              try {
                setSocial(await api.setDisplayName(name));
                pushToast("success", `Display name updated to ${name}.`);
              } catch (error) {
                pushToast(
                  "error",
                  error instanceof Error
                    ? error.message
                    : "Failed to update display name."
                );
              }
            }}
            onAddFriend={async (code, displayName) => {
              try {
                setSocial(await api.addFriend(code, displayName));
                pushToast("success", "Friend added over encrypted P2P.");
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
                  error instanceof Error
                    ? error.message
                    : "Failed to remove friend."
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
                    : "Failed to sync friend's shared library."
                );
              }
            }}
            onCreateCircle={async (name) => {
              try {
                await api.createCircle(name);
                setSocial(await api.getSocialState());
                pushToast("success", `Created Peerdeck Circle ${name}.`);
              } catch (error) {
                pushToast(
                  "error",
                  error instanceof Error
                    ? error.message
                    : "Failed to create Peerdeck Circle."
                );
              }
            }}
            onJoinCircle={async (inviteCode) => {
              try {
                await api.joinCircle(inviteCode);
                setSocial(await api.getSocialState());
                pushToast("success", "Joined Peerdeck Circle.");
              } catch (error) {
                pushToast(
                  "error",
                  error instanceof Error
                    ? error.message
                    : "Failed to join Peerdeck Circle."
                );
              }
            }}
            onLeaveCircle={async (circleId) => {
              try {
                await api.leaveCircle(circleId);
                setSocial(await api.getSocialState());
                pushToast("info", "Left Peerdeck Circle.");
              } catch (error) {
                pushToast(
                  "error",
                  error instanceof Error
                    ? error.message
                    : "Failed to leave Peerdeck Circle."
                );
              }
            }}
            onRegenerateCircleInvite={async (circleId) => {
              try {
                const code = await api.createCircleInvite(circleId);
                setSocial(await api.getSocialState());
                pushToast("success", "Generated new Circle invite code.");
                return code;
              } catch (error) {
                pushToast(
                  "error",
                  error instanceof Error
                    ? error.message
                    : "Failed to rotate Circle invite code."
                );
                return "";
              }
            }}
          />
        )}
      </main>

      <ControlCenterDrawer
        open={controlCenterOpen}
        downloads={downloads}
        uploadPeers={uploadPeers}
        settings={settings}
        daemonStatus={daemonStatus}
        updater={updater}
        onClose={() => setControlCenterOpen(false)}
        onPauseDownload={async (id) => {
          try {
            await api.pauseDownload(id);
            setDownloads(await api.listDownloads());
          } catch (error) {
            pushToast(
              "error",
              error instanceof Error ? error.message : "Unable to pause transfer."
            );
          }
        }}
        onResumeDownload={async (id) => {
          try {
            await api.resumeDownload(id);
            setDownloads(await api.listDownloads());
          } catch (error) {
            pushToast(
              "error",
              error instanceof Error ? error.message : "Unable to resume transfer."
            );
          }
        }}
        onCancelDownload={async (id) => {
          try {
            await api.cancelDownload(id);
            setDownloads(await api.listDownloads());
            pushToast("info", "Transfer removed from queue.");
          } catch (error) {
            pushToast(
              "error",
              error instanceof Error ? error.message : "Unable to cancel transfer."
            );
          }
        }}
        onTogglePauseWhilePlaying={handleTogglePauseWhilePlaying}
        onApplySpeedPreset={handleApplySpeedPreset}
      />

      <AddGameModal
        open={addGameOpen}
        onClose={() => setAddGameOpen(false)}
        onAdded={handleGamesAdded}
      />

      <GameDetailModal
        detail={detailGame}
        loading={detailLoading}
        activeDownload={detailActiveDownload}
        onClose={() => {
          setDetailGame(null);
          setDetailLoading(false);
        }}
        onRequestInstall={(detail) =>
          setInstallTarget({
            sourceId: detail.source_id,
            gameId: detail.game_id,
            title: detail.title,
            version: detail.version,
            sizeBytes: detail.total_size_bytes
          })
        }
        onLaunch={handleLaunch}
        onOpenControlCenter={() => setControlCenterOpen(true)}
      />

      <InstallDialog
        target={installTarget}
        folders={libraryFolders}
        onClose={() => setInstallTarget(null)}
        onConfirm={handleConfirmInstall}
      />

      <GamePropertiesModal
        game={propertiesTarget?.game ?? null}
        initialTab={propertiesTarget?.tab ?? "general"}
        pinnedNotesGameId={pinnedNotes?.gameId ?? null}
        onClose={() => setPropertiesTarget(null)}
        onUpdated={refreshAll}
        onTogglePinNotes={(game, notes) => handleTogglePinNotes(game, notes)}
        onNotesSaved={(gameId, nextNotes) =>
          setPinnedNotes((prev) =>
            prev && prev.gameId === gameId ? { ...prev, notes: nextNotes } : prev
          )
        }
        onTriggerTrophyToast={showTrophyToast}
        onNotify={pushToast}
      />

      <SettingsView
        open={settingsOpen}
        settings={settings}
        autostartEnabled={autostartEnabled}
        updater={updater}
        onClose={() => setSettingsOpen(false)}
        onSave={handleSaveSettings}
      />

      {pinnedNotes && (
        <FloatingNotesWidget
          gameTitle={pinnedNotes.gameTitle}
          notes={pinnedNotes.notes}
          onSaveNotes={handleSavePinnedNotes}
          onClose={() => setPinnedNotes(null)}
        />
      )}

      <TrophyToast
        notification={trophyNotification}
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
