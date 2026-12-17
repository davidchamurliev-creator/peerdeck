import { useCallback, useEffect, useMemo, useState } from "react";
import { X } from "lucide-react";
import * as api from "./api/client";
import { AddGameModal } from "./components/AddGameModal";
import { DiscoverView } from "./components/DiscoverView";
import { DownloadsView } from "./components/DownloadsView";
import { GameDetailModal } from "./components/GameDetailModal";
import { LibraryView } from "./components/LibraryView";
import { SettingsView } from "./components/SettingsView";
import { Sidebar } from "./components/Sidebar";
import { SourcesView } from "./components/SourcesView";
import { useUpdater } from "./hooks/useUpdater";
import type {
  AppSettings,
  CatalogEntryView,
  DaemonStatus,
  DownloadView,
  GameDetailView,
  InstalledGameView,
  NavSection,
  ShareInfo,
  SourceView,
  VerifyResult
} from "./types/opendepot";

interface ToastItem {
  id: number;
  tone: "info" | "success" | "error";
  message: string;
}

const DEFAULT_SETTINGS: AppSettings = {
  install_dir: "~/Games/Peerdeck",
  seed_after_download: true,
  upload_limit_kbps: 4096,
  unload_webview_on_close: true,
  prefer_dht_fallback: true
};

const DEFAULT_DAEMON: DaemonStatus = {
  running: true,
  tray_active: true,
  unload_webview_on_close: true,
  dht_nodes: 0
};

export function App() {
  const [section, setSection] = useState<NavSection>("discover");
  const [sources, setSources] = useState<SourceView[]>([]);
  const [catalog, setCatalog] = useState<CatalogEntryView[]>([]);
  const [installedGames, setInstalledGames] = useState<InstalledGameView[]>([]);
  const [downloads, setDownloads] = useState<DownloadView[]>([]);
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [daemonStatus, setDaemonStatus] = useState<DaemonStatus>(DEFAULT_DAEMON);
  const [shareInfo, setShareInfo] = useState<ShareInfo | null>(null);
  const [syncingAll, setSyncingAll] = useState(false);

  const [addGameOpen, setAddGameOpen] = useState(false);
  const [detailGame, setDetailGame] = useState<GameDetailView | null>(null);
  const [detailLoading, setDetailLoading] = useState(false);
  const [toasts, setToasts] = useState<ToastItem[]>([]);

  const updater = useUpdater();
  const previewMode = !api.isTauriRuntime();

  const pushToast = useCallback((tone: ToastItem["tone"], message: string) => {
    const id = Date.now() + Math.floor(Math.random() * 1000);
    setToasts((prev) => [...prev.slice(-3), { id, tone, message }]);
    window.setTimeout(() => {
      setToasts((prev) => prev.filter((item) => item.id !== id));
    }, 4200);
  }, []);

  const refreshAll = useCallback(async () => {
    const [
      nextSources,
      nextCatalog,
      nextInstalled,
      nextDownloads,
      nextSettings,
      nextDaemon,
      nextShare
    ] = await Promise.all([
      api.listSources(),
      api.listCatalog(),
      api.listInstalledGames(),
      api.listDownloads(),
      api.getSettings(),
      api.getDaemonStatus(),
      api.getShareInfo()
    ]);
    setSources(nextSources);
    setCatalog(nextCatalog);
    setInstalledGames(nextInstalled);
    setDownloads(nextDownloads);
    setSettings(nextSettings);
    setDaemonStatus(nextDaemon);
    setShareInfo(nextShare);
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

    const bind = async () => {
      const unsubDownloads = await api.subscribeDownloads((items) => {
        if (active) {
          setDownloads(items);
        }
      });
      const unsubSources = await api.subscribeSources((items) => {
        if (active) {
          setSources(items);
          api.getShareInfo().then((info) => {
            if (active) {
              setShareInfo(info);
            }
          }).catch(() => {});
        }
      });
      const unsubLibrary = await api.subscribeLibrary((items) => {
        if (active) {
          setInstalledGames(items);
        }
      });
      unlisteners.push(unsubDownloads, unsubSources, unsubLibrary);
    };

    bind().catch(() => {});

    return () => {
      active = false;
      for (const unlisten of unlisteners) {
        unlisten();
      }
    };
  }, []);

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

  const handleGameAdded = useCallback(
    async (entry: CatalogEntryView) => {
      await refreshAll();
      setSection("library");
      pushToast(
        "success",
        `${entry.title} added to Library and is now sharing over LAN.`
      );
    },
    [refreshAll, pushToast]
  );

  const handleStartSharing = useCallback(async () => {
    try {
      const info = await api.startLocalSharing();
      setShareInfo(info);
      pushToast("success", `LAN share active at ${info.share_url}`);
    } catch (error) {
      pushToast(
        "error",
        error instanceof Error ? error.message : "Failed to start local sharing."
      );
    }
  }, [pushToast]);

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

  const handleInstall = useCallback(
    async (sourceId: string, gameId: string) => {
      try {
        const dl = await api.installGame(sourceId, gameId);
        const nextDownloads = await api.listDownloads();
        setDownloads(nextDownloads);
        pushToast("success", `Started downloading ${dl.title} v${dl.version}.`);
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Installation failed."
        );
      }
    },
    [pushToast]
  );

  const handleLaunch = useCallback(
    async (sourceId: string, gameId: string) => {
      try {
        const result = await api.launchGame(sourceId, gameId);
        if (result.launched) {
          const nextInstalled = await api.listInstalledGames();
          setInstalledGames(nextInstalled);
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

  const handleVerify = useCallback(
    async (sourceId: string, gameId: string): Promise<VerifyResult> => {
      const result = await api.verifyGameFiles(sourceId, gameId);
      pushToast(result.ok ? "success" : "error", result.message);
      return result;
    },
    [pushToast]
  );

  const handleUninstall = useCallback(
    async (sourceId: string, gameId: string) => {
      try {
        await api.uninstallGame(sourceId, gameId);
        await refreshAll();
        pushToast("info", "Game uninstalled from local library.");
      } catch (error) {
        pushToast(
          "error",
          error instanceof Error ? error.message : "Uninstall failed."
        );
      }
    },
    [refreshAll, pushToast]
  );

  const handlePauseDownload = useCallback(async (downloadId: string) => {
    await api.pauseDownload(downloadId);
    setDownloads(await api.listDownloads());
  }, []);

  const handleResumeDownload = useCallback(async (downloadId: string) => {
    await api.resumeDownload(downloadId);
    setDownloads(await api.listDownloads());
  }, []);

  const handleCancelDownload = useCallback(
    async (downloadId: string) => {
      await api.cancelDownload(downloadId);
      setDownloads(await api.listDownloads());
      pushToast("info", "Transfer removed from queue.");
    },
    [pushToast]
  );

  const handleSaveSettings = useCallback(
    async (next: AppSettings) => {
      try {
        const saved = await api.updateSettings(next);
        setSettings(saved);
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

  return (
    <div className="app-shell">
      <Sidebar
        activeSection={section}
        onSelectSection={setSection}
        onOpenAddGame={() => setAddGameOpen(true)}
        activeDownloadCount={activeDownloadCount}
        installedCount={installedGames.length}
        sourceCount={sources.length}
        daemonStatus={daemonStatus}
        shareInfo={shareInfo}
        updater={updater}
        previewMode={previewMode}
      />

      <main className="main-content">
        {section === "discover" && (
          <DiscoverView
            entries={catalog}
            sources={sources}
            syncing={syncingAll}
            onSyncAll={handleSyncAll}
            onSelectGame={(entry) => openGameDetail(entry.source_id, entry.game_id)}
          />
        )}

        {section === "library" && (
          <LibraryView
            installedGames={installedGames}
            onLaunch={handleLaunch}
            onVerify={handleVerify}
            onUninstall={handleUninstall}
            onOpenDetail={openGameDetail}
            onOpenAddGame={() => setAddGameOpen(true)}
          />
        )}

        {section === "downloads" && (
          <DownloadsView
            downloads={downloads}
            onPause={handlePauseDownload}
            onResume={handleResumeDownload}
            onCancel={handleCancelDownload}
          />
        )}

        {section === "sources" && (
          <SourcesView
            sources={sources}
            shareInfo={shareInfo}
            syncingAll={syncingAll}
            onSyncAll={handleSyncAll}
            onSyncSource={handleSyncSource}
            onAddIroh={handleAddIroh}
            onAddHttps={handleAddHttps}
            onAddDht={handleAddDht}
            onRemoveSource={handleRemoveSource}
            onStartSharing={handleStartSharing}
            onOpenAddGame={() => setAddGameOpen(true)}
          />
        )}

        {section === "settings" && (
          <SettingsView
            settings={settings}
            updater={updater}
            onSave={handleSaveSettings}
          />
        )}
      </main>

      <AddGameModal
        open={addGameOpen}
        onClose={() => setAddGameOpen(false)}
        onAdded={handleGameAdded}
      />

      <GameDetailModal
        detail={detailGame}
        loading={detailLoading}
        activeDownload={detailActiveDownload}
        onClose={() => {
          setDetailGame(null);
          setDetailLoading(false);
        }}
        onInstall={handleInstall}
        onLaunch={handleLaunch}
        onOpenDownloads={() => setSection("downloads")}
      />

      {toasts.length > 0 && (
        <div className="toast-stack" role="status" aria-live="polite">
          {toasts.map((toast) => (
            <div key={toast.id} className={`toast ${toast.tone}`}>
              <span>{toast.message}</span>
              <button
                type="button"
                className="btn btn-icon btn-ghost btn-sm"
                style={{ width: "24px", height: "24px" }}
                onClick={() =>
                  setToasts((prev) => prev.filter((item) => item.id !== toast.id))
                }
                aria-label="Dismiss notification"
              >
                <X size={14} />
              </button>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

export default App;
