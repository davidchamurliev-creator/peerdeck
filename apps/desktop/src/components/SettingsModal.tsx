import { useCallback, useEffect, useRef, useState } from "react";
import {
  Activity,
  ArrowDownToLine,
  Battery,
  BatteryCharging,
  Cast,
  Check,
  CheckCircle2,
  Clock,
  Copy,
  Cpu,
  Database,
  Download,
  FolderOpen,
  Gamepad2,
  Globe,
  HardDrive,
  HelpCircle,
  Keyboard,
  Plus,
  Power,
  RefreshCw,
  Save,
  SlidersHorizontal,
  Trash2,
  Upload,
  Wifi,
  X,
  XCircle
} from "lucide-react";
import * as api from "../api/client";
import type { GamepadStatus } from "../hooks/useGamepad";
import type { UpdaterController } from "../hooks/useUpdater";
import type {
  AfterQueueAction,
  AppSettings,
  ControllerGlyphStyle,
  DaemonStatus,
  DownloadScheduleSettings,
  InstalledGameView,
  LibraryFolderView,
  MoonlightStatusView,
  NetworkDiagnosticsView,
  NetworkNatMode,
  NetworkProbeResultView,
  RuntimeMetricsView,
  SettingsSection,
  StorageDiagnosticsView,
  SystemPowerStatusView
} from "../types/opendepot";
import {
  clampGamepadDeadzone,
  resolveControllerGlyphs
} from "../utils/controllerGlyphs";
import { ControllerLiveTester } from "./ControllerLiveTester";
import type { VirtualKeyboardConfig } from "./GamepadKeyboardModal";
import type { LocalOverlayHandlers } from "./HomeView";
import {
  formatBytes,
  formatCountLabel,
  formatDateTime,
  truncateKey
} from "../utils/format";
import {
  isHapticsEnabled,
  setHapticsEnabled,
  triggerGamepadHaptic
} from "../utils/haptics";
import {
  createTranslator,
  resolveUiLanguage,
  type ResolvedUiLanguage
} from "../utils/i18n";
import {
  getSoundPrefs,
  getSoundTheme,
  playConfirmChime,
  playFocusTick,
  setSoundPrefs,
  setSoundTheme,
  subscribeSoundPrefs,
  subscribeSoundTheme,
  type SoundPrefs,
  type SoundTheme
} from "../utils/sound";

interface SettingsModalProps {
  open: boolean;
  initialSection: SettingsSection;
  settings: AppSettings;
  autostartEnabled: boolean;
  daemonStatus: DaemonStatus;
  folders: LibraryFolderView[];
  installedGames: InstalledGameView[];
  updater: UpdaterController;
  gamepadStatus?: GamepadStatus;
  lang?: ResolvedUiLanguage;
  onClose: () => void;
  onSaveSettings: (next: AppSettings, autostart: boolean) => Promise<void>;
  onUpdateSettingsLive?: (next: AppSettings) => Promise<void>;
  onChangeUiLanguage?: (nextLang: string) => Promise<void>;
  onRegisterLocalOverlay?: (handlers: LocalOverlayHandlers | null) => void;
  onPickFolder: () => Promise<string | null>;
  onAddFolder: (label: string, path: string) => Promise<void>;
  onRemoveFolder: (folderId: string) => Promise<void>;
  onSetDefaultFolder: (folderId: string) => Promise<void>;
  onMoveGame: (
    sourceId: string,
    gameId: string,
    targetFolderId: string
  ) => Promise<void>;
  onVerifyGame: (game: InstalledGameView) => Promise<void>;
  onOpenFolder: (game: InstalledGameView) => Promise<void>;
  onUninstallGame: (sourceId: string, gameId: string) => Promise<void>;
  onExportBackup: () => Promise<string | null>;
  onImportBackup: (backupJson: string) => Promise<void>;
  onDownloadScheduleChanged?: (
    schedule: DownloadScheduleSettings,
    status: SystemPowerStatusView | null
  ) => void;
  onMoonlightStatusChanged?: (status: MoonlightStatusView) => void;
  onOpenVirtualKeyboard?: (config: VirtualKeyboardConfig) => void;
  onOpenOnboarding?: () => void;
  onOpenShortcuts?: () => void;
  onNotify?: (tone: "info" | "success" | "error", message: string) => void;
}

const SPEED_PRESET_KBPS = [0, 10 * 1024, 25 * 1024, 50 * 1024] as const;

const SEEDING_RATIO_PRESETS = [0, 1.0, 1.5, 2.0, 3.0, 5.0] as const;

const HOURS_0_TO_23 = Array.from({ length: 24 }, (_, idx) => idx);

const DEFAULT_DOWNLOAD_SCHEDULE: DownloadScheduleSettings = {
  schedule_enabled: false,
  start_hour: 1,
  end_hour: 7,
  off_peak_download_kbps: 0,
  pause_on_battery: true,
  after_queue_action: "none"
};

function formatHourOption(hour: number): string {
  return `${String(hour).padStart(2, "0")}:00`;
}

function formatUptime(secs: number, lang: ResolvedUiLanguage): string {
  const safe = Math.max(0, Math.floor(secs));
  const days = Math.floor(safe / 86400);
  const hours = Math.floor((safe % 86400) / 3600);
  const minutes = Math.floor((safe % 3600) / 60);
  const seconds = safe % 60;
  if (lang === "ru") {
    if (days > 0) {
      return `${days}д ${hours}ч`;
    }
    if (hours > 0) {
      return `${hours}ч ${minutes}м`;
    }
    if (minutes > 0) {
      return `${minutes}м ${seconds}с`;
    }
    return `${seconds}с`;
  }
  if (days > 0) {
    return `${days}d ${hours}h`;
  }
  if (hours > 0) {
    return `${hours}h ${minutes}m`;
  }
  if (minutes > 0) {
    return `${minutes}m ${seconds}s`;
  }
  return `${seconds}s`;
}

export function SettingsModal({
  open,
  initialSection,
  settings,
  autostartEnabled,
  daemonStatus,
  folders,
  installedGames,
  updater,
  gamepadStatus,
  lang = "en",
  onClose,
  onSaveSettings,
  onUpdateSettingsLive,
  onChangeUiLanguage,
  onRegisterLocalOverlay,
  onPickFolder,
  onAddFolder,
  onRemoveFolder,
  onSetDefaultFolder,
  onMoveGame,
  onVerifyGame,
  onOpenFolder,
  onUninstallGame,
  onExportBackup,
  onImportBackup,
  onDownloadScheduleChanged,
  onMoonlightStatusChanged,
  onOpenVirtualKeyboard,
  onOpenOnboarding,
  onOpenShortcuts,
  onNotify
}: SettingsModalProps) {
  const [section, setSection] = useState<SettingsSection>(initialSection);
  const panelRef = useRef<HTMLDivElement | null>(null);
  const [draft, setDraft] = useState<AppSettings>(settings);
  const [autoDraft, setAutoDraft] = useState(autostartEnabled);
  const [saving, setSaving] = useState(false);

  const [addingFolder, setAddingFolder] = useState(false);
  const [newFolderLabel, setNewFolderLabel] = useState("");
  const [newFolderPath, setNewFolderPath] = useState("");
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [backupCopied, setBackupCopied] = useState(false);
  const [diagnostics, setDiagnostics] = useState<StorageDiagnosticsView | null>(null);
  const [loadingDiagnostics, setLoadingDiagnostics] = useState(false);
  const [clearingCache, setClearingCache] = useState(false);
  const [runtimeMetrics, setRuntimeMetrics] = useState<RuntimeMetricsView | null>(
    null
  );
  const [loadingMetrics, setLoadingMetrics] = useState(false);
  const [optimizingDb, setOptimizingDb] = useState(false);
  const [moonlightStatus, setMoonlightStatus] =
    useState<MoonlightStatusView | null>(null);
  const [moonlightHostDraft, setMoonlightHostDraft] = useState("");
  const [savingMoonlightHost, setSavingMoonlightHost] = useState(false);
  const [networkDiag, setNetworkDiag] = useState<NetworkDiagnosticsView | null>(
    null
  );
  const [loadingNetworkDiag, setLoadingNetworkDiag] = useState(false);
  const [networkProbe, setNetworkProbe] =
    useState<NetworkProbeResultView | null>(null);
  const [probingNetwork, setProbingNetwork] = useState(false);
  const [nodeIdCopied, setNodeIdCopied] = useState(false);
  const [soundPrefs, setLocalSoundPrefs] = useState<SoundPrefs>(() =>
    getSoundPrefs()
  );
  const [soundTheme, setLocalSoundTheme] = useState<SoundTheme>(() =>
    getSoundTheme()
  );
  const [hapticsOn, setLocalHapticsOn] = useState<boolean>(() =>
    isHapticsEnabled()
  );
  const [liveTesterOpen, setLiveTesterOpen] = useState(false);
  const [scheduleDraft, setScheduleDraft] = useState<DownloadScheduleSettings>(
    DEFAULT_DOWNLOAD_SCHEDULE
  );
  const [powerStatus, setPowerStatus] = useState<SystemPowerStatusView | null>(
    null
  );
  const [scheduleLoaded, setScheduleLoaded] = useState(false);
  const backupInputRef = useRef<HTMLInputElement | null>(null);
  const wasOpenRef = useRef(false);

  const effectiveLang = resolveUiLanguage(draft.ui_language ?? lang);
  const t = createTranslator(effectiveLang);

  useEffect(() => {
    const unsubPrefs = subscribeSoundPrefs(setLocalSoundPrefs);
    const unsubTheme = subscribeSoundTheme(setLocalSoundTheme);
    return () => {
      unsubPrefs();
      unsubTheme();
    };
  }, []);

  useEffect(() => {
    if (open && !wasOpenRef.current) {
      setSection(initialSection);
      setDraft(settings);
      setAutoDraft(autostartEnabled);
      setAddingFolder(false);
      setNewFolderLabel("");
      setNewFolderPath("");
      setLocalSoundPrefs(getSoundPrefs());
      setLocalSoundTheme(getSoundTheme());
      setLocalHapticsOn(isHapticsEnabled());
      setLiveTesterOpen(false);
    }
    wasOpenRef.current = open;
  }, [open, initialSection, settings, autostartEnabled]);

  useEffect(() => {
    if (!open || section !== "system" || !liveTesterOpen || !onRegisterLocalOverlay) {
      return;
    }
    onRegisterLocalOverlay({
      dismiss: () => {},
      onPrev: () => {},
      onNext: () => {},
      onUp: () => {},
      onDown: () => {},
      onConfirm: () => {},
      onSecondary: () => {},
      onTertiary: () => {},
      onPrevTab: () => {},
      onNextTab: () => {}
    });
    return () => {
      onRegisterLocalOverlay(null);
    };
  }, [open, section, liveTesterOpen, onRegisterLocalOverlay]);

  useEffect(() => {
    if (open && panelRef.current) {
      panelRef.current.scrollTop = 0;
    }
  }, [open, section]);

  useEffect(() => {
    if (!open || section !== "storage") {
      return;
    }
    let active = true;
    setLoadingDiagnostics(true);
    setLoadingMetrics(true);
    Promise.all([
      api.getStorageDiagnostics().catch(() => null),
      api.getRuntimeMetrics().catch(() => null)
    ])
      .then(([diag, metrics]) => {
        if (!active) {
          return;
        }
        if (diag) {
          setDiagnostics(diag);
        }
        if (metrics) {
          setRuntimeMetrics(metrics);
        }
      })
      .finally(() => {
        if (active) {
          setLoadingDiagnostics(false);
          setLoadingMetrics(false);
        }
      });
    return () => {
      active = false;
    };
  }, [open, section]);

  useEffect(() => {
    if (!open || section !== "system") {
      return;
    }
    let active = true;
    setLoadingNetworkDiag(true);
    Promise.all([
      api.getMoonlightStatus().catch(() => null),
      api.getNetworkDiagnostics().catch(() => null)
    ])
      .then(([status, netDiag]) => {
        if (!active) {
          return;
        }
        if (status) {
          setMoonlightStatus(status);
          setMoonlightHostDraft(status.default_host);
        }
        if (netDiag) {
          setNetworkDiag(netDiag);
        }
      })
      .finally(() => {
        if (active) {
          setLoadingNetworkDiag(false);
        }
      });
    return () => {
      active = false;
    };
  }, [open, section]);

  useEffect(() => {
    if (!open || section !== "downloads") {
      return;
    }
    let active = true;
    Promise.all([
      api.getDownloadSchedule().catch(() => DEFAULT_DOWNLOAD_SCHEDULE),
      api.getSystemPowerStatus().catch(() => null)
    ]).then(([sched, status]) => {
      if (!active) {
        return;
      }
      setScheduleDraft(sched);
      setPowerStatus(status);
      setScheduleLoaded(true);
    });
    return () => {
      active = false;
    };
  }, [open, section]);

  const handleClearTempCache = useCallback(async () => {
    if (clearingCache) {
      return;
    }
    setClearingCache(true);
    try {
      const result = await api.clearPeerdeckTempCache();
      const refreshed = await api.getStorageDiagnostics().catch(() => null);
      if (refreshed) {
        setDiagnostics(refreshed);
      }
      playConfirmChime();
      if (result.freed_bytes > 0) {
        onNotify?.(
          "success",
          `${t("settings.cacheClearedToast")} ${formatBytes(result.freed_bytes)} (${result.removed_files} ${t("settings.filesRemovedWord")})`
        );
      } else {
        onNotify?.("info", t("settings.cacheAlreadyCleanToast"));
      }
    } catch (error) {
      onNotify?.(
        "error",
        error instanceof Error ? error.message : "Failed to clear temp cache."
      );
    } finally {
      setClearingCache(false);
    }
  }, [clearingCache, effectiveLang, onNotify]);

  const handleOptimizeDatabase = useCallback(async () => {
    if (optimizingDb) {
      return;
    }
    setOptimizingDb(true);
    try {
      const result = await api.optimizeDatabase();
      const [nextMetrics, nextDiag] = await Promise.all([
        api.getRuntimeMetrics().catch(() => null),
        api.getStorageDiagnostics().catch(() => null)
      ]);
      if (nextMetrics) {
        setRuntimeMetrics(nextMetrics);
      }
      if (nextDiag) {
        setDiagnostics(nextDiag);
      }
      playConfirmChime();
      if (result.reclaimed_bytes > 0) {
        const walNote = result.wal_checkpointed
          ? ` (${t("runtime.walCheckpointed")})`
          : "";
        onNotify?.(
          "success",
          `${t("runtime.optimizedToast")} ${formatBytes(result.reclaimed_bytes)}${walNote}.`
        );
      } else {
        onNotify?.("info", t("runtime.alreadyOptimalToast"));
      }
    } catch (error) {
      onNotify?.(
        "error",
        error instanceof Error ? error.message : "Failed to optimize database."
      );
    } finally {
      setOptimizingDb(false);
    }
  }, [optimizingDb, effectiveLang, onNotify]);

  const handleSaveMoonlightHost = useCallback(async () => {
    if (savingMoonlightHost) {
      return;
    }
    setSavingMoonlightHost(true);
    try {
      const updated = await api.setDefaultMoonlightHost(moonlightHostDraft);
      setMoonlightStatus(updated);
      setMoonlightHostDraft(updated.default_host);
      onMoonlightStatusChanged?.(updated);
      playConfirmChime();
      onNotify?.("success", t("moonlight.hostSavedToast"));
    } catch (error) {
      onNotify?.(
        "error",
        error instanceof Error
          ? error.message
          : "Failed to save Moonlight host."
      );
    } finally {
      setSavingMoonlightHost(false);
    }
  }, [
    savingMoonlightHost,
    moonlightHostDraft,
    onMoonlightStatusChanged,
    effectiveLang,
    onNotify
  ]);

  const handleRunNetworkProbe = useCallback(async () => {
    if (probingNetwork) {
      return;
    }
    setProbingNetwork(true);
    try {
      const probe = await api.runNetworkReachabilityProbe();
      setNetworkProbe(probe);
      const refreshed = await api.getNetworkDiagnostics().catch(() => null);
      if (refreshed) {
        setNetworkDiag(refreshed);
      }
      playConfirmChime();
    } catch (error) {
      onNotify?.(
        "error",
        error instanceof Error ? error.message : t("netdiag.probeFailed")
      );
    } finally {
      setProbingNetwork(false);
    }
  }, [probingNetwork, effectiveLang, onNotify]);

  const handleCopyNodeId = useCallback(async () => {
    if (!networkDiag?.node_id || !navigator.clipboard) {
      return;
    }
    try {
      await navigator.clipboard.writeText(networkDiag.node_id);
      setNodeIdCopied(true);
      playFocusTick();
      onNotify?.("success", t("netdiag.nodeIdCopied"));
      window.setTimeout(() => setNodeIdCopied(false), 1800);
    } catch {
      onNotify?.("error", "Unable to copy Node ID.");
    }
  }, [networkDiag?.node_id, effectiveLang, onNotify]);

  const formatNatLabel = (mode: NetworkNatMode, online: boolean): string => {
    if (!online || mode === "offline") {
      return t("netdiag.nat.offline");
    }
    if (mode === "direct") {
      return t("netdiag.nat.direct");
    }
    if (mode === "lan_only") {
      return t("netdiag.nat.lanOnly");
    }
    return t("netdiag.nat.relay");
  };

  const activeGlyphStyle: ControllerGlyphStyle =
    draft.controller_glyph_style ?? "auto";
  const activeDeadzone = clampGamepadDeadzone(draft.gamepad_deadzone);
  const activeSwapConfirmCancel = Boolean(draft.gamepad_swap_confirm_cancel);
  const resolvedGlyphs = resolveControllerGlyphs(
    activeGlyphStyle,
    gamepadStatus,
    activeSwapConfirmCancel
  );

  const persistControllerPatch = useCallback(
    (patch: Partial<AppSettings>) => {
      setDraft((prev) => ({ ...prev, ...patch }));
      onUpdateSettingsLive?.({
        ...settings,
        controller_glyph_style: activeGlyphStyle,
        gamepad_deadzone: activeDeadzone,
        gamepad_swap_confirm_cancel: activeSwapConfirmCancel,
        ...patch
      }).catch(() => {});
    },
    [
      settings,
      activeGlyphStyle,
      activeDeadzone,
      activeSwapConfirmCancel,
      onUpdateSettingsLive
    ]
  );

  if (!open) {
    return null;
  }

  const handleSave = async () => {
    setSaving(true);
    try {
      await onSaveSettings(draft, autoDraft);
      if (section === "downloads" && scheduleLoaded) {
        const savedSchedule = await api.updateDownloadSchedule(scheduleDraft);
        const refreshedPower = await api.getSystemPowerStatus().catch(() => null);
        setScheduleDraft(savedSchedule);
        setPowerStatus(refreshedPower);
        onDownloadScheduleChanged?.(savedSchedule, refreshedPower);
      }
    } catch (error) {
      onNotify?.(
        "error",
        error instanceof Error
          ? error.message
          : "Failed to save download schedule."
      );
    } finally {
      setSaving(false);
    }
  };

  const handlePickNewFolder = async () => {
    const picked = await onPickFolder();
    if (!picked) {
      return;
    }
    setNewFolderPath(picked);
    if (!newFolderLabel.trim()) {
      const parts = picked.replace(/\\/g, "/").split("/").filter(Boolean);
      setNewFolderLabel(parts[parts.length - 1] || picked);
    }
  };

  const handleCreateFolder = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!newFolderPath.trim()) {
      return;
    }
    setBusyKey("add-folder");
    try {
      await onAddFolder(
        newFolderLabel.trim() || newFolderPath.trim(),
        newFolderPath.trim()
      );
      setAddingFolder(false);
      setNewFolderLabel("");
      setNewFolderPath("");
    } finally {
      setBusyKey(null);
    }
  };

  const navItems: Array<{
    id: SettingsSection;
    label: string;
    icon: typeof HardDrive;
  }> = [
    { id: "storage", label: t("settings.storage"), icon: HardDrive },
    { id: "downloads", label: t("settings.downloads"), icon: ArrowDownToLine },
    { id: "updates", label: t("settings.updates"), icon: RefreshCw },
    { id: "system", label: t("settings.system"), icon: Cpu }
  ];

  return (
    <div className="ps-modal-backdrop" onClick={onClose}>
      <div
        className="ps-modal wide"
        onClick={(event) => event.stopPropagation()}
        role="dialog"
        aria-modal="true"
        aria-label={t("settings.title")}
      >
        <div className="ps-modal-header">
          <div>
            <h2 className="ps-modal-title">{t("settings.title")}</h2>
          </div>
          <button
            type="button"
            className="ps-icon-btn"
            onClick={onClose}
            aria-label={t("common.close")}
          >
            <X size={17} />
          </button>
        </div>

        <div className="ps-settings-layout">
          <nav className="ps-settings-nav" aria-label={t("settings.title")}>
            {navItems.map((item) => {
              const Icon = item.icon;
              return (
                <button
                  key={item.id}
                  type="button"
                  className={`ps-settings-nav-item ${section === item.id ? "active" : ""}`}
                  onClick={() => setSection(item.id)}
                >
                  <Icon size={17} strokeWidth={1.7} />
                  <span>{item.label}</span>
                </button>
              );
            })}
          </nav>

          <div className="ps-settings-panel" ref={panelRef}>
            {section === "storage" && (
              <>
                <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12 }}>
                  <div>
                    <div style={{ fontSize: 18, fontWeight: 400 }}>
                      {t("settings.libraryDrives")}
                    </div>
                    <div style={{ fontSize: 13, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                      {t("settings.libraryDrivesDesc")}
                    </div>
                  </div>
                  <button
                    type="button"
                    className="ps-btn ps-btn-primary ps-btn-sm"
                    onClick={() => setAddingFolder((prev) => !prev)}
                  >
                    <Plus size={14} />
                    <span>{t("settings.addFolder")}</span>
                  </button>
                </div>

                {addingFolder && (
                  <form
                    className="ps-surface-block"
                    style={{ display: "flex", flexDirection: "column", gap: 12 }}
                    onSubmit={handleCreateFolder}
                  >
                    <div style={{ display: "grid", gridTemplateColumns: "1fr 1.6fr auto", gap: 8 }}>
                      <input
                        className="ps-input"
                        value={newFolderLabel}
                        onChange={(event) => setNewFolderLabel(event.target.value)}
                        placeholder={t("settings.driveLabelPlaceholder")}
                      />
                      <input
                        className="ps-input ps-mono"
                        value={newFolderPath}
                        onChange={(event) => setNewFolderPath(event.target.value)}
                        placeholder="E:\Games\Peerdeck"
                      />
                      <button
                        type="button"
                        className="ps-btn"
                        onClick={handlePickNewFolder}
                      >
                        {t("common.browse")}
                      </button>
                    </div>
                    <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
                      <button
                        type="button"
                        className="ps-btn ps-btn-ghost ps-btn-sm"
                        onClick={() => setAddingFolder(false)}
                      >
                        {t("common.cancel")}
                      </button>
                      <button
                        type="submit"
                        className="ps-btn ps-btn-primary ps-btn-sm"
                        disabled={busyKey === "add-folder" || !newFolderPath.trim()}
                      >
                        {t("settings.addDrive")}
                      </button>
                    </div>
                  </form>
                )}

                <div className="ps-row-list">
                  {folders.length === 0 ? (
                    <div style={{ fontSize: 14, color: "var(--ps-text-secondary)", padding: "8px 0" }}>
                      {t("settings.defaultFolder")}: {settings.install_dir}
                    </div>
                  ) : (
                    folders.map((folder) => {
                      const peerPct =
                        folder.total_bytes > 0
                          ? (folder.peerdeck_bytes / folder.total_bytes) * 100
                          : 0;
                      const otherPct =
                        folder.total_bytes > 0
                          ? (folder.other_bytes / folder.total_bytes) * 100
                          : 0;

                      return (
                        <div
                          key={folder.folder_id}
                          style={{
                            padding: "14px 0",
                            borderBottom: "1px solid var(--ps-hairline)"
                          }}
                        >
                          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12 }}>
                            <div style={{ minWidth: 0 }}>
                              <div style={{ fontSize: 15, fontWeight: 500, display: "flex", alignItems: "center", gap: 8 }}>
                                <span>{folder.label}</span>
                                {folder.is_default && (
                                  <span style={{ fontSize: 11.5, color: "var(--ps-text-secondary)", fontWeight: 400 }}>
                                    {t("settings.defaultBadge")}
                                  </span>
                                )}
                              </div>
                              <div className="ps-mono" style={{ fontSize: 12, color: "var(--ps-text-muted)", marginTop: 2 }}>
                                {folder.path}
                              </div>
                            </div>

                            <div style={{ display: "flex", alignItems: "center", gap: 8, flexShrink: 0 }}>
                              {!folder.is_default && (
                                <button
                                  type="button"
                                  className="ps-btn ps-btn-sm"
                                  onClick={() => onSetDefaultFolder(folder.folder_id)}
                                >
                                  {t("settings.setDefault")}
                                </button>
                              )}
                              {!folder.is_default && folder.game_count === 0 && (
                                <button
                                  type="button"
                                  className="ps-btn ps-btn-ghost ps-btn-sm"
                                  onClick={() => onRemoveFolder(folder.folder_id)}
                                  aria-label={folder.label}
                                >
                                  <Trash2 size={14} />
                                </button>
                              )}
                            </div>
                          </div>

                          <div className="ps-capacity-track">
                            <div
                              className="ps-capacity-peerdeck"
                              style={{ width: `${Math.min(100, peerPct)}%` }}
                            />
                            <div
                              className="ps-capacity-other"
                              style={{ width: `${Math.min(100 - peerPct, otherPct)}%` }}
                            />
                          </div>

                          <div style={{ display: "flex", justifyContent: "space-between", fontSize: 12, color: "var(--ps-text-secondary)" }}>
                            <span>
                              Peerdeck {formatBytes(folder.peerdeck_bytes)},{" "}
                              {formatCountLabel(
                                folder.game_count,
                                effectiveLang,
                                "game",
                                "games",
                                "игра",
                                "игры",
                                "игр"
                              )}
                            </span>
                            <span>
                              {formatBytes(folder.free_bytes)} {t("welcome.free")}
                            </span>
                          </div>
                        </div>
                      );
                    })
                  )}
                </div>

                <div className="ps-storage-diag-block">
                  <div className="ps-storage-diag-head">
                    <div>
                      <div style={{ fontSize: 16, fontWeight: 400 }}>
                        {t("settings.storageDiagnosticsTitle")}
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        {t("settings.storageDiagnosticsDesc")}
                      </div>
                    </div>
                    <button
                      type="button"
                      className="ps-btn ps-btn-sm"
                      disabled={clearingCache || loadingDiagnostics}
                      onClick={() => {
                        handleClearTempCache().catch(() => {});
                      }}
                    >
                      <Trash2 size={13} />
                      <span>
                        {clearingCache
                          ? t("settings.clearingCache")
                          : t("settings.clearTempCache")}
                      </span>
                    </button>
                  </div>

                  {loadingDiagnostics && !diagnostics ? (
                    <div style={{ fontSize: 13, color: "var(--ps-text-muted)" }}>
                      {t("common.loading")}
                    </div>
                  ) : diagnostics ? (
                    <>
                      <div className="ps-storage-diag-grid">
                        <div className="ps-storage-diag-cell">
                          <span className="ps-storage-diag-label">
                            {t("settings.diagSaves")}
                          </span>
                          <span className="ps-storage-diag-val">
                            {formatBytes(diagnostics.saves_bytes)}
                          </span>
                        </div>
                        <div className="ps-storage-diag-cell">
                          <span className="ps-storage-diag-label">
                            {t("settings.diagScreenshots")}
                          </span>
                          <span className="ps-storage-diag-val">
                            {formatBytes(diagnostics.screenshots_bytes)}
                          </span>
                        </div>
                        <div className="ps-storage-diag-cell">
                          <span className="ps-storage-diag-label">
                            {t("settings.diagCacheDb")}
                          </span>
                          <span className="ps-storage-diag-val">
                            {formatBytes(diagnostics.cache_bytes)}
                          </span>
                        </div>
                        <div className="ps-storage-diag-cell">
                          <span className="ps-storage-diag-label">
                            {t("settings.diagTempFiles")}
                          </span>
                          <span className="ps-storage-diag-val">
                            {formatBytes(diagnostics.temp_bytes)}
                          </span>
                        </div>
                      </div>
                      <div className="ps-storage-diag-total">
                        <span>{t("settings.diagTotalOverhead")}</span>
                        <span>{formatBytes(diagnostics.total_overhead_bytes)}</span>
                      </div>
                    </>
                  ) : null}
                </div>

                <div className="ps-storage-diag-block ps-runtime-hud-block">
                  <div className="ps-storage-diag-head">
                    <div style={{ display: "flex", alignItems: "flex-start", gap: 10 }}>
                      <Activity size={17} strokeWidth={1.8} style={{ marginTop: 2, flexShrink: 0 }} />
                      <div>
                        <div style={{ fontSize: 16, fontWeight: 400 }}>
                          {t("runtime.title")}
                        </div>
                        <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                          {t("runtime.desc")}
                        </div>
                      </div>
                    </div>
                    <button
                      type="button"
                      className="ps-btn ps-btn-sm"
                      disabled={optimizingDb || loadingMetrics}
                      onClick={() => {
                        handleOptimizeDatabase().catch(() => {});
                      }}
                    >
                      <Database size={13} />
                      <span>
                        {optimizingDb
                          ? t("runtime.optimizing")
                          : t("runtime.optimizeBtn")}
                      </span>
                    </button>
                  </div>

                  {loadingMetrics && !runtimeMetrics ? (
                    <div style={{ fontSize: 13, color: "var(--ps-text-muted)" }}>
                      {t("common.loading")}
                    </div>
                  ) : runtimeMetrics ? (
                    <div className="ps-runtime-hud-grid">
                      <div className="ps-runtime-hud-cell">
                        <span className="ps-storage-diag-label">
                          {t("runtime.appRam")}
                        </span>
                        <span className="ps-storage-diag-val">
                          {formatBytes(runtimeMetrics.process_memory_bytes)}
                        </span>
                        <span className="ps-runtime-hud-sub">
                          {t("runtime.cpuShort")}{" "}
                          {runtimeMetrics.process_cpu_percent.toFixed(1)}%
                        </span>
                      </div>
                      <div className="ps-runtime-hud-cell">
                        <span className="ps-storage-diag-label">
                          {t("runtime.sqliteDbWal")}
                        </span>
                        <span className="ps-storage-diag-val">
                          {formatBytes(
                            runtimeMetrics.sqlite_db_bytes +
                              runtimeMetrics.sqlite_wal_bytes
                          )}
                        </span>
                        <span className="ps-runtime-hud-sub">
                          {t("runtime.walShort")}{" "}
                          {formatBytes(runtimeMetrics.sqlite_wal_bytes)}
                        </span>
                      </div>
                      <div className="ps-runtime-hud-cell">
                        <span className="ps-storage-diag-label">
                          {t("runtime.catalogIndex")}
                        </span>
                        <span className="ps-storage-diag-val">
                          {runtimeMetrics.catalog_releases_count.toLocaleString()}
                        </span>
                        <span className="ps-runtime-hud-sub">
                          {runtimeMetrics.installed_games_count}{" "}
                          {t("runtime.installedShort")}
                        </span>
                      </div>
                      <div className="ps-runtime-hud-cell">
                        <span className="ps-storage-diag-label">
                          {t("runtime.uptime")}
                        </span>
                        <span className="ps-storage-diag-val">
                          {formatUptime(runtimeMetrics.uptime_secs, effectiveLang)}
                        </span>
                        <span className="ps-runtime-hud-sub">
                          {formatCountLabel(
                            runtimeMetrics.lan_peers_count,
                            effectiveLang,
                            "peer",
                            "peers",
                            "пир",
                            "пира",
                            "пиров"
                          )}
                        </span>
                      </div>
                    </div>
                  ) : null}
                </div>

                <div>
                  <div style={{ fontSize: 16, fontWeight: 400, marginBottom: 8 }}>
                    {t("settings.installedGames")} ({installedGames.length})
                  </div>
                  {installedGames.length === 0 ? (
                    <div style={{ fontSize: 13.5, color: "var(--ps-text-secondary)" }}>
                      {t("settings.noInstalledLocal")}
                    </div>
                  ) : (
                    <div className="ps-row-list">
                      {installedGames.map((game) => {
                        const key = `${game.source_id}::${game.game_id}`;
                        const otherFolders = folders.filter(
                          (f) => f.folder_id !== game.folder_id
                        );

                        return (
                          <div key={key} className="ps-row-item">
                            <div style={{ minWidth: 0 }}>
                              <div style={{ fontSize: 14.5, fontWeight: 500 }}>{game.title}</div>
                              <div style={{ fontSize: 12, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                                {formatBytes(game.size_bytes)}
                              </div>
                            </div>

                            <div style={{ display: "flex", alignItems: "center", gap: 8, flexShrink: 0, flexWrap: "wrap" }}>
                              {otherFolders.length > 0 && (
                                <select
                                  className="ps-select"
                                  style={{ width: "auto", minHeight: 34, padding: "6px 30px 6px 12px", fontSize: 12.5 }}
                                  value=""
                                  disabled={busyKey === `move-${key}`}
                                  onChange={async (event) => {
                                    const targetId = event.target.value;
                                    if (!targetId) {
                                      return;
                                    }
                                    setBusyKey(`move-${key}`);
                                    try {
                                      await onMoveGame(game.source_id, game.game_id, targetId);
                                    } finally {
                                      setBusyKey(null);
                                    }
                                  }}
                                  aria-label={t("settings.moveTo")}
                                >
                                  <option value="">{t("settings.moveTo")}</option>
                                  {otherFolders.map((folder) => (
                                    <option key={folder.folder_id} value={folder.folder_id}>
                                      {folder.label}
                                    </option>
                                  ))}
                                </select>
                              )}
                              <button
                                type="button"
                                className="ps-btn ps-btn-ghost ps-btn-sm"
                                onClick={() => onVerifyGame(game)}
                                title={t("menu.verifyFiles")}
                              >
                                <CheckCircle2 size={14} />
                                <span>{t("settings.verify")}</span>
                              </button>
                              <button
                                type="button"
                                className="ps-btn ps-btn-ghost ps-btn-sm"
                                onClick={() => onOpenFolder(game)}
                                title={t("common.openFolder")}
                              >
                                <FolderOpen size={14} />
                              </button>
                              <button
                                type="button"
                                className="ps-btn ps-btn-danger ps-btn-sm"
                                onClick={() => onUninstallGame(game.source_id, game.game_id)}
                                title={t("menu.uninstall")}
                              >
                                <Trash2 size={14} />
                              </button>
                            </div>
                          </div>
                        );
                      })}
                    </div>
                  )}
                </div>
              </>
            )}

            {section === "downloads" && (
              <>
                <div>
                  <div style={{ fontSize: 18, fontWeight: 400 }}>
                    {t("settings.downloadsBandwidth")}
                  </div>
                  <div style={{ fontSize: 13, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                    {t("settings.downloadsBandwidthDesc")}
                  </div>
                </div>

                <div className="ps-field">
                  <label className="ps-label">{t("settings.downloadLimit")}</label>
                  <div style={{ display: "flex", gap: 8, flexWrap: "wrap", marginBottom: 8 }}>
                    {SPEED_PRESET_KBPS.map((kbps) => {
                      const active = (draft.download_limit_kbps ?? 0) === kbps;
                      const label =
                        kbps === 0
                          ? t("settings.unlimited")
                          : `${Math.round(kbps / 1024)} MB/s`;
                      return (
                        <button
                          key={kbps}
                          type="button"
                          className={`ps-btn ps-btn-sm ${active ? "ps-btn-primary" : ""}`}
                          onClick={() =>
                            setDraft({ ...draft, download_limit_kbps: kbps })
                          }
                        >
                          {label}
                        </button>
                      );
                    })}
                  </div>
                  <label className="ps-label" htmlFor="ps-download-limit-kbps">
                    {t("settings.downloadLimitInput")}
                  </label>
                  <input
                    id="ps-download-limit-kbps"
                    type="number"
                    min={0}
                    className="ps-input"
                    style={{ maxWidth: 220 }}
                    value={draft.download_limit_kbps ?? 0}
                    onChange={(event) =>
                      setDraft({
                        ...draft,
                        download_limit_kbps: Math.max(0, Number(event.target.value) || 0)
                      })
                    }
                    placeholder="0"
                  />
                </div>

                <div className="ps-field">
                  <label className="ps-label">{t("settings.uploadLimitInput")}</label>
                  <input
                    type="number"
                    min={0}
                    className="ps-input"
                    style={{ maxWidth: 220 }}
                    value={draft.upload_limit_kbps}
                    onChange={(event) =>
                      setDraft({
                        ...draft,
                        upload_limit_kbps: Math.max(0, Number(event.target.value) || 0)
                      })
                    }
                  />
                </div>

                <div className="ps-field">
                  <label className="ps-label">{t("settings.maxSeedingRatio")}</label>
                  <div className="ps-ratio-desc">
                    {t("settings.maxSeedingRatioDesc")}
                  </div>
                  <div className="ps-segmented-pills ps-ratio-pills">
                    {SEEDING_RATIO_PRESETS.map((ratio) => {
                      const current = draft.max_seeding_ratio ?? 0;
                      const active = Math.abs(current - ratio) < 0.01;
                      const label =
                        ratio === 0
                          ? t("settings.ratioUnlimited")
                          : `${ratio.toFixed(1)}x`;
                      return (
                        <button
                          key={ratio}
                          type="button"
                          className={`ps-btn ps-btn-sm ${active ? "ps-btn-primary" : ""}`}
                          aria-pressed={active}
                          onClick={() =>
                            setDraft({ ...draft, max_seeding_ratio: ratio })
                          }
                        >
                          {label}
                        </button>
                      );
                    })}
                  </div>
                </div>

                <div>
                  <div className="ps-setting-row">
                    <div>
                      <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                        {t("settings.smartRepackTitle")}
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        {t("settings.smartRepackDesc")}
                      </div>
                    </div>
                    <button
                      type="button"
                      className={`ps-switch ${(draft.smart_repack_filter ?? true) ? "on" : ""}`}
                      onClick={() =>
                        setDraft({
                          ...draft,
                          smart_repack_filter: !(draft.smart_repack_filter ?? true)
                        })
                      }
                      aria-label={t("settings.smartRepackTitle")}
                    />
                  </div>

                  <div className="ps-setting-row">
                    <div>
                      <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                        {t("settings.pauseWhilePlayingTitle")}
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        {t("settings.pauseWhilePlayingDesc")}
                      </div>
                    </div>
                    <button
                      type="button"
                      className={`ps-switch ${draft.pause_downloads_while_playing ? "on" : ""}`}
                      onClick={() =>
                        setDraft({
                          ...draft,
                          pause_downloads_while_playing: !draft.pause_downloads_while_playing
                        })
                      }
                      aria-label={t("settings.pauseWhilePlayingTitle")}
                    />
                  </div>

                  <div className="ps-setting-row">
                    <div>
                      <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                        {t("settings.seedAfterDownloadTitle")}
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        {t("settings.seedAfterDownloadDesc")}
                      </div>
                    </div>
                    <button
                      type="button"
                      className={`ps-switch ${draft.seed_after_download ? "on" : ""}`}
                      onClick={() =>
                        setDraft({
                          ...draft,
                          seed_after_download: !draft.seed_after_download
                        })
                      }
                      aria-label={t("settings.seedAfterDownloadTitle")}
                    />
                  </div>

                  <div className="ps-setting-row">
                    <div>
                      <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                        {t("settings.preferDhtTitle")}
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        {t("settings.preferDhtDesc")}
                      </div>
                    </div>
                    <button
                      type="button"
                      className={`ps-switch ${draft.prefer_dht_fallback ? "on" : ""}`}
                      onClick={() =>
                        setDraft({
                          ...draft,
                          prefer_dht_fallback: !draft.prefer_dht_fallback
                        })
                      }
                      aria-label={t("settings.preferDhtTitle")}
                    />
                  </div>
                </div>

                <div className="ps-scheduler-card">
                  <div className="ps-scheduler-head">
                    <div className="ps-scheduler-title-wrap">
                      <Clock size={17} strokeWidth={1.8} />
                      <div>
                        <div style={{ fontSize: 16, fontWeight: 500 }}>
                          {t("scheduler.title")}
                        </div>
                        <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                          {t("scheduler.desc")}
                        </div>
                      </div>
                    </div>
                    <div className="ps-scheduler-badges">
                      {powerStatus?.schedule_active_now && (
                        <span className="ps-power-status-pill active">
                          <Clock size={12} />
                          <span>{t("scheduler.scheduleActiveNow")}</span>
                        </span>
                      )}
                      {powerStatus &&
                        (powerStatus.on_battery ||
                          powerStatus.battery_percent !== null) && (
                          <span
                            className={`ps-power-status-pill ${powerStatus.on_battery ? "active" : ""}`}
                          >
                            {powerStatus.on_battery ? (
                              <Battery size={12} />
                            ) : (
                              <BatteryCharging size={12} />
                            )}
                            <span>
                              {powerStatus.on_battery
                                ? t("scheduler.onBatteryNow")
                                : t("scheduler.onAcPower")}
                              {powerStatus.battery_percent !== null
                                ? ` ${Math.round(powerStatus.battery_percent)}%`
                                : ""}
                            </span>
                          </span>
                        )}
                    </div>
                  </div>

                  <div className="ps-setting-row">
                    <div>
                      <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                        {t("scheduler.enableTitle")}
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        {t("scheduler.enableDesc")}
                      </div>
                    </div>
                    <button
                      type="button"
                      className={`ps-switch ${scheduleDraft.schedule_enabled ? "on" : ""}`}
                      onClick={() =>
                        setScheduleDraft((prev) => ({
                          ...prev,
                          schedule_enabled: !prev.schedule_enabled
                        }))
                      }
                      aria-label={t("scheduler.enableTitle")}
                    />
                  </div>

                  <div
                    className={`ps-scheduler-grid ${scheduleDraft.schedule_enabled ? "" : "muted"}`}
                  >
                    <div className="ps-field">
                      <label className="ps-label" htmlFor="ps-sched-start-hour">
                        {t("scheduler.startHour")}
                      </label>
                      <select
                        id="ps-sched-start-hour"
                        className="ps-select"
                        disabled={!scheduleDraft.schedule_enabled}
                        value={scheduleDraft.start_hour}
                        onChange={(event) =>
                          setScheduleDraft((prev) => ({
                            ...prev,
                            start_hour: Number(event.target.value)
                          }))
                        }
                      >
                        {HOURS_0_TO_23.map((hour) => (
                          <option key={hour} value={hour}>
                            {formatHourOption(hour)}
                          </option>
                        ))}
                      </select>
                    </div>

                    <div className="ps-field">
                      <label className="ps-label" htmlFor="ps-sched-end-hour">
                        {t("scheduler.endHour")}
                      </label>
                      <select
                        id="ps-sched-end-hour"
                        className="ps-select"
                        disabled={!scheduleDraft.schedule_enabled}
                        value={scheduleDraft.end_hour}
                        onChange={(event) =>
                          setScheduleDraft((prev) => ({
                            ...prev,
                            end_hour: Number(event.target.value)
                          }))
                        }
                      >
                        {HOURS_0_TO_23.map((hour) => (
                          <option key={hour} value={hour}>
                            {formatHourOption(hour)}
                          </option>
                        ))}
                      </select>
                    </div>

                    <div className="ps-field">
                      <label className="ps-label" htmlFor="ps-sched-offpeak-kbps">
                        {t("scheduler.offPeakSpeed")}
                      </label>
                      <input
                        id="ps-sched-offpeak-kbps"
                        type="number"
                        min={0}
                        className="ps-input"
                        disabled={!scheduleDraft.schedule_enabled}
                        value={scheduleDraft.off_peak_download_kbps}
                        onChange={(event) =>
                          setScheduleDraft((prev) => ({
                            ...prev,
                            off_peak_download_kbps: Math.max(
                              0,
                              Number(event.target.value) || 0
                            )
                          }))
                        }
                        placeholder="0"
                      />
                    </div>
                  </div>

                  <div className="ps-setting-row">
                    <div>
                      <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                        {t("scheduler.pauseBatteryTitle")}
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        {t("scheduler.pauseBatteryDesc")}
                      </div>
                    </div>
                    <button
                      type="button"
                      className={`ps-switch ${scheduleDraft.pause_on_battery ? "on" : ""}`}
                      onClick={() =>
                        setScheduleDraft((prev) => ({
                          ...prev,
                          pause_on_battery: !prev.pause_on_battery
                        }))
                      }
                      aria-label={t("scheduler.pauseBatteryTitle")}
                    />
                  </div>

                  <div className="ps-setting-row ps-scheduler-after-row">
                    <div>
                      <div style={{ fontSize: 14.5, fontWeight: 500, display: "flex", alignItems: "center", gap: 7 }}>
                        <Power size={14} strokeWidth={1.8} />
                        <span>{t("scheduler.afterQueueTitle")}</span>
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        {t("scheduler.afterQueueDesc")}
                      </div>
                    </div>
                    <div className="ps-segmented-pills">
                      {(
                        [
                          { id: "none", label: t("scheduler.action.none") },
                          { id: "sleep", label: t("scheduler.action.sleep") },
                          { id: "shutdown", label: t("scheduler.action.shutdown") }
                        ] as ReadonlyArray<{ id: AfterQueueAction; label: string }>
                      ).map((opt) => (
                        <button
                          key={opt.id}
                          type="button"
                          className={`ps-btn ps-btn-sm ${
                            scheduleDraft.after_queue_action === opt.id
                              ? "ps-btn-primary"
                              : ""
                          }`}
                          onClick={() =>
                            setScheduleDraft((prev) => ({
                              ...prev,
                              after_queue_action: opt.id
                            }))
                          }
                        >
                          {opt.label}
                        </button>
                      ))}
                    </div>
                  </div>
                </div>

                <div style={{ display: "flex", justifyContent: "flex-end" }}>
                  <button
                    type="button"
                    className="ps-btn ps-btn-primary"
                    disabled={saving}
                    onClick={handleSave}
                  >
                    <Save size={15} />
                    <span>{saving ? t("settings.saving") : t("settings.saveChanges")}</span>
                  </button>
                </div>
              </>
            )}

            {section === "updates" && (
              <>
                <div>
                  <div style={{ fontSize: 18, fontWeight: 400 }}>
                    Peerdeck v{updater.currentVersion}
                  </div>
                  <div style={{ fontSize: 13, color: "var(--ps-text-secondary)", marginTop: 4 }}>
                    {updater.status === "available" && updater.availableVersion
                      ? `v${updater.availableVersion} ${t("settings.updateReady")}`
                      : updater.status === "downloading"
                      ? `${t("settings.downloadingUpdate")} ${updater.progressPercent ?? 0}%`
                      : updater.status === "up_to_date"
                      ? t("settings.upToDate")
                      : updater.status === "checking"
                      ? t("settings.checkingUpdates")
                      : t("settings.updatesDesc")}
                  </div>
                </div>

                {updater.status === "downloading" && (
                  <div className="ps-progress-track">
                    <div
                      className="ps-progress-fill"
                      style={{ width: `${updater.progressPercent ?? 0}%` }}
                    />
                  </div>
                )}

                {updater.releaseNotes && (
                  <div className="ps-surface-block" style={{ fontSize: 13.5, color: "var(--ps-text-secondary)", whiteSpace: "pre-wrap", lineHeight: 1.55 }}>
                    {updater.releaseNotes}
                  </div>
                )}

                {updater.errorMessage && (
                  <div className="ps-alert-danger">{updater.errorMessage}</div>
                )}

                <div style={{ display: "flex", gap: 10 }}>
                  {updater.status === "available" ? (
                    <button
                      type="button"
                      className="ps-btn ps-btn-primary"
                      onClick={() => updater.installUpdate()}
                    >
                      <Download size={15} />
                      <span>{t("settings.updateAndRestart")}</span>
                    </button>
                  ) : (
                    <button
                      type="button"
                      className="ps-btn ps-btn-primary"
                      disabled={
                        updater.status === "checking" ||
                        updater.status === "downloading"
                      }
                      onClick={() => updater.checkForUpdates(false)}
                    >
                      {updater.status === "up_to_date" ? (
                        <Check size={15} />
                      ) : (
                        <RefreshCw size={15} />
                      )}
                      <span>
                        {updater.status === "checking"
                          ? t("settings.checking")
                          : updater.status === "downloading"
                          ? t("sheet.installing")
                          : t("settings.checkForUpdates")}
                      </span>
                    </button>
                  )}
                </div>
              </>
            )}

            {section === "system" && (
              <>
                <div>
                  <div style={{ fontSize: 18, fontWeight: 400 }}>
                    {t("settings.system")}
                  </div>
                  <div style={{ fontSize: 13, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                    {t("settings.systemDesc")}
                  </div>
                </div>

                <div>
                  <div className="ps-setting-row">
                    <div>
                      <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                        {t("settings.languageTitle")}
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        {t("settings.languageDesc")}
                      </div>
                    </div>
                    <select
                      className="ps-select"
                      style={{ width: 176 }}
                      value={draft.ui_language ?? "auto"}
                      onChange={(event) => {
                        const nextLang = event.target.value;
                        setDraft({ ...draft, ui_language: nextLang });
                        onChangeUiLanguage?.(nextLang).catch(() => {});
                      }}
                      aria-label={t("settings.languageTitle")}
                    >
                      <option value="auto">{t("settings.languageAuto")}</option>
                      <option value="en">English</option>
                      <option value="ru">Русский</option>
                    </select>
                  </div>

                  <div className="ps-setting-row">
                    <div>
                      <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                        {t("settings.autoSyncExternalTitle")}
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        {t("settings.autoSyncExternalDesc")}
                      </div>
                    </div>
                    <button
                      type="button"
                      className={`ps-switch ${(draft.auto_sync_external_sources ?? true) ? "on" : ""}`}
                      onClick={() =>
                        setDraft({
                          ...draft,
                          auto_sync_external_sources: !(draft.auto_sync_external_sources ?? true)
                        })
                      }
                      aria-label={t("settings.autoSyncExternalTitle")}
                    />
                  </div>

                  <div className="ps-setting-row">
                    <div>
                      <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                        {t("settings.autoSyncSavesOnExitTitle")}
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        {t("settings.autoSyncSavesOnExitDesc")}
                      </div>
                    </div>
                    <button
                      type="button"
                      className={`ps-switch ${(draft.auto_sync_saves_on_exit ?? true) ? "on" : ""}`}
                      onClick={() =>
                        setDraft({
                          ...draft,
                          auto_sync_saves_on_exit: !(draft.auto_sync_saves_on_exit ?? true)
                        })
                      }
                      aria-label={t("settings.autoSyncSavesOnExitTitle")}
                    />
                  </div>

                  <div className="ps-setting-row">
                    <div>
                      <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                        {t("settings.autostartTitle")}
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        {t("settings.autostartDesc")}
                      </div>
                    </div>
                    <button
                      type="button"
                      className={`ps-switch ${autoDraft ? "on" : ""}`}
                      onClick={() => setAutoDraft((prev) => !prev)}
                      aria-label={t("settings.autostartTitle")}
                    />
                  </div>

                  <div className="ps-setting-row">
                    <div>
                      <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                        {t("settings.unloadWebviewTitle")}
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        {t("settings.unloadWebviewDesc")}
                      </div>
                    </div>
                    <button
                      type="button"
                      className={`ps-switch ${draft.unload_webview_on_close ? "on" : ""}`}
                      onClick={() =>
                        setDraft({
                          ...draft,
                          unload_webview_on_close: !draft.unload_webview_on_close
                        })
                      }
                      aria-label={t("settings.unloadWebviewTitle")}
                    />
                  </div>

                  <div className="ps-setting-row">
                    <div>
                      <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                        {t("settings.souvenirsTitle")}
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        {t("settings.souvenirsDesc")}
                      </div>
                    </div>
                    <button
                      type="button"
                      className={`ps-switch ${(draft.auto_capture_souvenirs ?? true) ? "on" : ""}`}
                      onClick={() =>
                        setDraft({
                          ...draft,
                          auto_capture_souvenirs: !(draft.auto_capture_souvenirs ?? true)
                        })
                      }
                      aria-label={t("settings.souvenirsTitle")}
                    />
                  </div>

                  <div className="ps-setting-row">
                    <div>
                      <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                        {t("settings.soundEffectsTitle")}
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        {t("settings.soundEffectsDesc")}
                      </div>
                    </div>
                    <button
                      type="button"
                      className={`ps-switch ${soundPrefs.enabled ? "on" : ""}`}
                      onClick={() => {
                        const nextEnabled = !soundPrefs.enabled;
                        const updated = setSoundPrefs({ enabled: nextEnabled });
                        setLocalSoundPrefs(updated);
                        if (nextEnabled) {
                          playConfirmChime();
                        }
                      }}
                      aria-label={t("settings.soundEffectsTitle")}
                    />
                  </div>

                  <div className="ps-setting-row">
                    <div>
                      <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                        {t("settings.soundVolumeTitle")}
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        {t("settings.soundVolumeDesc")}
                      </div>
                    </div>
                    <div className="ps-volume-control">
                      <input
                        type="range"
                        min={0}
                        max={100}
                        step={5}
                        className="ps-range"
                        disabled={!soundPrefs.enabled}
                        value={Math.round(soundPrefs.volume * 100)}
                        onChange={(event) => {
                          const nextVol = Number(event.target.value) / 100;
                          const updated = setSoundPrefs({ volume: nextVol });
                          setLocalSoundPrefs(updated);
                        }}
                        onMouseUp={() => playFocusTick()}
                        onTouchEnd={() => playFocusTick()}
                        onKeyUp={() => playFocusTick()}
                        aria-label={t("settings.soundVolumeTitle")}
                      />
                      <span className="ps-volume-value">
                        {Math.round(soundPrefs.volume * 100)}%
                      </span>
                    </div>
                  </div>

                  <div className="ps-setting-row">
                    <div>
                      <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                        {t("settings.soundThemeTitle")}
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        {t("settings.soundThemeDesc")}
                      </div>
                    </div>
                    <div className="ps-segmented-pills" role="radiogroup" aria-label={t("settings.soundThemeTitle")}>
                      {(
                        [
                          { id: "ps5", label: t("settings.soundTheme.ps5") },
                          { id: "minimal", label: t("settings.soundTheme.minimal") },
                          { id: "silent", label: t("settings.soundTheme.silent") }
                        ] as const
                      ).map((option) => (
                        <button
                          key={option.id}
                          type="button"
                          role="radio"
                          aria-checked={soundTheme === option.id}
                          className={`ps-btn ps-btn-sm ${soundTheme === option.id ? "ps-btn-primary" : ""}`}
                          onClick={() => {
                            const updated = setSoundTheme(option.id);
                            setLocalSoundTheme(updated);
                            if (updated !== "silent") {
                              playConfirmChime();
                            }
                          }}
                        >
                          {option.label}
                        </button>
                      ))}
                    </div>
                  </div>

                  <div className="ps-setting-row">
                    <div>
                      <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                        {t("settings.hapticsTitle")}
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        {t("settings.hapticsDesc")}
                      </div>
                    </div>
                    <div style={{ display: "flex", alignItems: "center", gap: 10, flexShrink: 0 }}>
                      <button
                        type="button"
                        className="ps-btn ps-btn-sm"
                        disabled={!hapticsOn}
                        onClick={() => {
                          triggerGamepadHaptic("platinum");
                          playFocusTick();
                          onNotify?.("info", t("settings.testRumbleToast"));
                        }}
                      >
                        <Gamepad2 size={14} />
                        <span>{t("settings.testRumble")}</span>
                      </button>
                      <button
                        type="button"
                        className={`ps-switch ${hapticsOn ? "on" : ""}`}
                        onClick={() => {
                          const next = !hapticsOn;
                          setHapticsEnabled(next);
                          setLocalHapticsOn(next);
                          if (next) {
                            triggerGamepadHaptic("confirm");
                          }
                        }}
                        aria-label={t("settings.hapticsTitle")}
                      />
                    </div>
                  </div>

                  {onOpenOnboarding && (
                    <div className="ps-setting-row">
                      <div>
                        <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                          {t("settings.setupWizardTitle")}
                        </div>
                        <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                          {t("settings.setupWizardDesc")}
                        </div>
                      </div>
                      <button
                        type="button"
                        className="ps-btn ps-btn-sm ps-nowrap-btn"
                        onClick={() => {
                          playConfirmChime();
                          onClose();
                          onOpenOnboarding();
                        }}
                      >
                        <SlidersHorizontal size={14} />
                        <span>{t("settings.setupWizardBtn")}</span>
                      </button>
                    </div>
                  )}

                  {onOpenShortcuts && (
                    <div className="ps-setting-row">
                      <div>
                        <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                          {t("settings.shortcutsTitle")}
                        </div>
                        <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                          {t("settings.shortcutsDesc")}
                        </div>
                      </div>
                      <button
                        type="button"
                        className="ps-btn ps-btn-sm ps-nowrap-btn"
                        onClick={() => {
                          playConfirmChime();
                          onClose();
                          onOpenShortcuts();
                        }}
                      >
                        <HelpCircle size={14} />
                        <span>{t("settings.shortcutsBtn")}</span>
                      </button>
                    </div>
                  )}
                </div>

                <div className="ps-controller-card">
                  <div className="ps-controller-head">
                    <div style={{ display: "flex", alignItems: "flex-start", gap: 10 }}>
                      <Gamepad2 size={17} strokeWidth={1.8} style={{ marginTop: 2, flexShrink: 0 }} />
                      <div>
                        <div style={{ fontSize: 15.5, fontWeight: 500 }}>
                          {t("controller.profileTitle")}
                        </div>
                        <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                          {t("controller.profileDesc")}
                        </div>
                      </div>
                    </div>
                    <button
                      type="button"
                      className={`ps-btn ps-btn-sm ${liveTesterOpen ? "ps-btn-primary" : ""}`}
                      aria-expanded={liveTesterOpen}
                      onClick={() => {
                        playFocusTick();
                        setLiveTesterOpen((prev) => !prev);
                      }}
                    >
                      <Gamepad2 size={14} />
                      <span>
                        {liveTesterOpen
                          ? t("controller.closeLiveTester")
                          : t("controller.openLiveTester")}
                      </span>
                    </button>
                  </div>

                  <div className="ps-setting-row ps-controller-glyph-row">
                    <div>
                      <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                        {t("controller.glyphStyleTitle")}
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        {t("controller.glyphStyleDesc")}
                      </div>
                    </div>
                    <div
                      className="ps-segmented-pills ps-controller-glyph-pills"
                      role="radiogroup"
                      aria-label={t("controller.glyphStyleTitle")}
                    >
                      {(
                        [
                          { id: "auto", label: t("controller.style.auto") },
                          { id: "playstation", label: "PlayStation" },
                          { id: "xbox", label: "Xbox" },
                          { id: "nintendo", label: "Nintendo" }
                        ] as ReadonlyArray<{ id: ControllerGlyphStyle; label: string }>
                      ).map((option) => (
                        <button
                          key={option.id}
                          type="button"
                          role="radio"
                          aria-checked={activeGlyphStyle === option.id}
                          className={`ps-btn ps-btn-sm ${
                            activeGlyphStyle === option.id ? "ps-btn-primary" : ""
                          }`}
                          onClick={() => {
                            playFocusTick();
                            persistControllerPatch({
                              controller_glyph_style: option.id
                            });
                          }}
                        >
                          {option.label}
                        </button>
                      ))}
                    </div>
                  </div>

                  <div className="ps-setting-row">
                    <div>
                      <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                        {t("controller.deadzoneTitle")}
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        {t("controller.deadzoneDesc")}
                      </div>
                    </div>
                    <div className="ps-volume-control">
                      <input
                        type="range"
                        min={10}
                        max={50}
                        step={1}
                        className="ps-range"
                        value={Math.round(activeDeadzone * 100)}
                        onChange={(event) => {
                          const nextDz = clampGamepadDeadzone(
                            Number(event.target.value) / 100
                          );
                          setDraft((prev) => ({
                            ...prev,
                            gamepad_deadzone: nextDz
                          }));
                        }}
                        onMouseUp={(event) => {
                          playFocusTick();
                          persistControllerPatch({
                            gamepad_deadzone: clampGamepadDeadzone(
                              Number(event.currentTarget.value) / 100
                            )
                          });
                        }}
                        onTouchEnd={(event) => {
                          playFocusTick();
                          persistControllerPatch({
                            gamepad_deadzone: clampGamepadDeadzone(
                              Number(event.currentTarget.value) / 100
                            )
                          });
                        }}
                        onKeyUp={(event) => {
                          playFocusTick();
                          persistControllerPatch({
                            gamepad_deadzone: clampGamepadDeadzone(
                              Number(event.currentTarget.value) / 100
                            )
                          });
                        }}
                        aria-label={t("controller.deadzoneTitle")}
                      />
                      <span className="ps-volume-value">
                        {Math.round(activeDeadzone * 100)}%
                      </span>
                    </div>
                  </div>

                  <div className="ps-setting-row">
                    <div>
                      <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                        {t("controller.swapTitle")}
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        {t("controller.swapDescPrefix")} {resolvedGlyphs.confirm} /{" "}
                        {resolvedGlyphs.back}
                      </div>
                    </div>
                    <button
                      type="button"
                      className={`ps-switch ${activeSwapConfirmCancel ? "on" : ""}`}
                      onClick={() => {
                        playFocusTick();
                        persistControllerPatch({
                          gamepad_swap_confirm_cancel: !activeSwapConfirmCancel
                        });
                      }}
                      aria-label={t("controller.swapTitle")}
                    />
                  </div>

                  {liveTesterOpen && (
                    <ControllerLiveTester
                      deadzone={activeDeadzone}
                      glyphs={resolvedGlyphs}
                      lang={effectiveLang}
                    />
                  )}
                </div>

                <div className="ps-moonlight-card">
                  <div className="ps-moonlight-head">
                    <div style={{ display: "flex", alignItems: "flex-start", gap: 10 }}>
                      <Cast size={17} strokeWidth={1.8} style={{ marginTop: 2, flexShrink: 0 }} />
                      <div>
                        <div style={{ fontSize: 15.5, fontWeight: 500 }}>
                          {t("moonlight.title")}
                        </div>
                        <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                          {t("moonlight.desc")}
                        </div>
                      </div>
                    </div>
                    <span
                      className={`ps-moonlight-status-pill ${
                        moonlightStatus?.installed ? "detected" : ""
                      }`}
                    >
                      {moonlightStatus?.installed
                        ? t("moonlight.detected")
                        : t("moonlight.notInstalled")}
                    </span>
                  </div>

                  {moonlightStatus?.executable_path && (
                    <div className="ps-mono ps-moonlight-path">
                      {moonlightStatus.executable_path}
                    </div>
                  )}

                  <div className="ps-field">
                    <label className="ps-label" htmlFor="ps-moonlight-host-input">
                      {t("moonlight.defaultHostLabel")}
                    </label>
                    <div className="ps-moonlight-host-row">
                      <input
                        id="ps-moonlight-host-input"
                        className="ps-input ps-mono"
                        style={{ flex: 1, minWidth: 0 }}
                        value={moonlightHostDraft}
                        onChange={(event) =>
                          setMoonlightHostDraft(event.target.value)
                        }
                        placeholder={t("moonlight.defaultHostPlaceholder")}
                      />
                      {onOpenVirtualKeyboard && (
                        <button
                          type="button"
                          className="ps-vk-trigger-btn"
                          title={t("vk.openButton")}
                          aria-label={t("vk.openButton")}
                          onClick={() =>
                            onOpenVirtualKeyboard({
                              title: t("moonlight.defaultHostLabel"),
                              initialValue: moonlightHostDraft,
                              placeholder: t("moonlight.defaultHostPlaceholder"),
                              onSubmit: (val) => setMoonlightHostDraft(val)
                            })
                          }
                        >
                          <Keyboard size={15} strokeWidth={1.75} />
                        </button>
                      )}
                      <button
                        type="button"
                        className="ps-btn ps-btn-primary ps-btn-sm"
                        disabled={savingMoonlightHost}
                        onClick={() => {
                          handleSaveMoonlightHost().catch(() => {});
                        }}
                      >
                        <Save size={13} />
                        <span>
                          {savingMoonlightHost
                            ? t("moonlight.savingHost")
                            : t("moonlight.saveHost")}
                        </span>
                      </button>
                    </div>
                  </div>

                  <div className="ps-moonlight-note">{t("moonlight.note")}</div>
                </div>

                <div className="ps-netdiag-card">
                  <div className="ps-netdiag-head">
                    <div style={{ display: "flex", alignItems: "flex-start", gap: 10 }}>
                      <Globe size={17} strokeWidth={1.8} style={{ marginTop: 2, flexShrink: 0 }} />
                      <div>
                        <div style={{ fontSize: 15.5, fontWeight: 500 }}>
                          {t("netdiag.title")}
                        </div>
                        <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                          {t("netdiag.desc")}
                        </div>
                      </div>
                    </div>
                    <button
                      type="button"
                      className="ps-btn ps-btn-primary ps-btn-sm"
                      disabled={probingNetwork || loadingNetworkDiag}
                      onClick={() => {
                        handleRunNetworkProbe().catch(() => {});
                      }}
                    >
                      <Wifi size={13} />
                      <span>
                        {probingNetwork
                          ? t("netdiag.checking")
                          : t("netdiag.runCheck")}
                      </span>
                    </button>
                  </div>

                  {loadingNetworkDiag && !networkDiag ? (
                    <div style={{ fontSize: 13, color: "var(--ps-text-muted)" }}>
                      {t("common.loading")}
                    </div>
                  ) : networkDiag ? (
                    <div className="ps-netdiag-grid">
                      <div className="ps-netdiag-cell">
                        <span className="ps-storage-diag-label">
                          {t("netdiag.irohStatus")}
                        </span>
                        <div className="ps-netdiag-status-line">
                          <span
                            className={`ps-netdiag-status-pill ${
                              networkDiag.iroh_online &&
                              networkDiag.nat_mode === "direct"
                                ? "ok"
                                : networkDiag.iroh_online
                                ? "relay"
                                : "offline"
                            }`}
                          >
                            {formatNatLabel(
                              networkDiag.nat_mode,
                              networkDiag.iroh_online
                            )}
                          </span>
                        </div>
                        {networkDiag.relay_url && (
                          <span className="ps-netdiag-sub ps-mono">
                            {networkDiag.relay_url.replace(/^https?:\/\//, "").replace(/\/$/, "")}
                          </span>
                        )}
                      </div>

                      <div className="ps-netdiag-cell">
                        <span className="ps-storage-diag-label">
                          {t("netdiag.nodeId")}
                        </span>
                        <div className="ps-netdiag-node-row">
                          <span
                            className="ps-netdiag-val ps-mono"
                            title={networkDiag.node_id}
                          >
                            {truncateKey(networkDiag.node_id, 10, 6)}
                          </span>
                          <button
                            type="button"
                            className="ps-btn ps-btn-ghost ps-btn-sm ps-netdiag-copy-btn"
                            onClick={() => {
                              handleCopyNodeId().catch(() => {});
                            }}
                            aria-label={t("netdiag.copyNodeId")}
                            title={t("netdiag.copyNodeId")}
                          >
                            {nodeIdCopied ? <Check size={12} /> : <Copy size={12} />}
                          </button>
                        </div>
                      </div>

                      <div className="ps-netdiag-cell">
                        <span className="ps-storage-diag-label">
                          {t("netdiag.lanDiscovery")}
                        </span>
                        <span className="ps-netdiag-val">
                          {networkDiag.lan_discovery_active
                            ? t("netdiag.active")
                            : t("netdiag.inactive")}
                        </span>
                        <span className="ps-netdiag-sub">
                          {formatCountLabel(
                            networkDiag.lan_peers_count,
                            effectiveLang,
                            "peer",
                            "peers",
                            "пир",
                            "пира",
                            "пиров"
                          )}
                        </span>
                      </div>

                      <div className="ps-netdiag-cell">
                        <span className="ps-storage-diag-label">
                          {t("netdiag.connectedSources")}
                        </span>
                        <span className="ps-netdiag-val">
                          {networkDiag.connected_sources_count +
                            networkDiag.external_sources_count}
                        </span>
                        <span className="ps-netdiag-sub">
                          {formatCountLabel(
                            networkDiag.external_sources_count,
                            effectiveLang,
                            "external",
                            "external",
                            "внешний",
                            "внешних",
                            "внешних"
                          )}
                        </span>
                      </div>

                      <div className="ps-netdiag-cell">
                        <span className="ps-storage-diag-label">
                          {t("netdiag.swarmPeers")}
                        </span>
                        <span className="ps-netdiag-val">
                          {networkDiag.active_swarm_peers}
                        </span>
                        {networkDiag.tracker_probe_ok !== null && (
                          <span className="ps-netdiag-sub">
                            {networkDiag.tracker_probe_ok
                              ? networkDiag.tracker_probe_ms !== null
                                ? `${t("netdiag.probeTrackers")}: ${networkDiag.tracker_probe_ms}ms`
                                : `${t("netdiag.probeTrackers")}: ${t("netdiag.ready")}`
                              : `${t("netdiag.probeTrackers")}: ${t("netdiag.unreachable")}`}
                          </span>
                        )}
                      </div>

                      <div className="ps-netdiag-cell">
                        <span className="ps-storage-diag-label">
                          {t("netdiag.transferred")}
                        </span>
                        <span className="ps-netdiag-val">
                          {formatBytes(networkDiag.total_downloaded_bytes)} /{" "}
                          {formatBytes(networkDiag.total_uploaded_bytes)}
                        </span>
                      </div>
                    </div>
                  ) : null}

                  {networkProbe && (
                    <div className="ps-netdiag-probe-panel" role="status">
                      <div className="ps-netdiag-probe-grid">
                        <div
                          className={`ps-netdiag-probe-chip ${
                            networkProbe.iroh_ready ? "ok" : "fail"
                          }`}
                        >
                          {networkProbe.iroh_ready ? (
                            <CheckCircle2 size={14} strokeWidth={1.8} />
                          ) : (
                            <XCircle size={14} strokeWidth={1.8} />
                          )}
                          <span>
                            {t("netdiag.probeIroh")}:{" "}
                            {networkProbe.iroh_ready
                              ? t("netdiag.ready")
                              : t("netdiag.unreachable")}
                          </span>
                        </div>

                        <div
                          className={`ps-netdiag-probe-chip ${
                            networkProbe.lan_udp_ready ? "ok" : "fail"
                          }`}
                        >
                          {networkProbe.lan_udp_ready ? (
                            <CheckCircle2 size={14} strokeWidth={1.8} />
                          ) : (
                            <XCircle size={14} strokeWidth={1.8} />
                          )}
                          <span>
                            {t("netdiag.probeLanUdp")}:{" "}
                            {networkProbe.lan_udp_ready
                              ? t("netdiag.ready")
                              : t("netdiag.unreachable")}
                          </span>
                        </div>

                        <div
                          className={`ps-netdiag-probe-chip ${
                            networkProbe.udp_tracker_ok ? "ok" : "fail"
                          }`}
                        >
                          {networkProbe.udp_tracker_ok ? (
                            <CheckCircle2 size={14} strokeWidth={1.8} />
                          ) : (
                            <XCircle size={14} strokeWidth={1.8} />
                          )}
                          <span>
                            {t("netdiag.probeTrackers")}:{" "}
                            {networkProbe.udp_tracker_ok
                              ? networkProbe.udp_tracker_ms !== null
                                ? `${networkProbe.udp_tracker_ms}ms`
                                : t("netdiag.ready")
                              : t("netdiag.unreachable")}
                          </span>
                        </div>

                        <div
                          className={`ps-netdiag-probe-chip ${
                            networkProbe.https_metadata_ok ? "ok" : "fail"
                          }`}
                        >
                          {networkProbe.https_metadata_ok ? (
                            <CheckCircle2 size={14} strokeWidth={1.8} />
                          ) : (
                            <XCircle size={14} strokeWidth={1.8} />
                          )}
                          <span>
                            {t("netdiag.probeMetadata")}:{" "}
                            {networkProbe.https_metadata_ok
                              ? networkProbe.https_metadata_ms !== null
                                ? `${networkProbe.https_metadata_ms}ms`
                                : t("netdiag.ready")
                              : t("netdiag.unreachable")}
                          </span>
                        </div>
                      </div>
                      <div className="ps-netdiag-probe-foot">
                        {t("netdiag.checkedAt")}{" "}
                        {formatDateTime(networkProbe.checked_at, lang)}
                      </div>
                    </div>
                  )}
                </div>

                <div className="ps-field">
                  <label className="ps-label">{t("settings.steamgriddbLabel")}</label>
                  <input
                    type="password"
                    className="ps-input ps-mono"
                    value={draft.steamgriddb_api_key ?? ""}
                    onChange={(event) =>
                      setDraft({
                        ...draft,
                        steamgriddb_api_key: event.target.value
                      })
                    }
                    placeholder={t("settings.steamgriddbPlaceholder")}
                  />
                </div>

                <div className="ps-backup-block">
                  <div>
                    <div style={{ fontSize: 15, fontWeight: 500 }}>
                      {t("settings.portableBackupTitle")}
                    </div>
                    <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                      {t("settings.portableBackupDesc")}
                    </div>
                  </div>
                  <div className="ps-backup-scope-pill">
                    {t("settings.backupV2ScopePill")}
                  </div>
                  <div className="ps-backup-actions">
                    <button
                      type="button"
                      className="ps-btn ps-btn-sm"
                      disabled={busyKey === "export-backup"}
                      onClick={async () => {
                        setBusyKey("export-backup");
                        try {
                          const json = await onExportBackup();
                          if (json) {
                            const stamp = new Date().toISOString().slice(0, 10);
                            const blob = new Blob([json], {
                              type: "application/json;charset=utf-8"
                            });
                            const url = URL.createObjectURL(blob);
                            const link = document.createElement("a");
                            link.href = url;
                            link.download = `peerdeck-backup-${stamp}.json`;
                            document.body.appendChild(link);
                            link.click();
                            link.remove();
                            window.setTimeout(() => URL.revokeObjectURL(url), 1000);
                          }
                        } finally {
                          setBusyKey(null);
                        }
                      }}
                    >
                      <Download size={14} />
                      <span>
                        {busyKey === "export-backup"
                          ? t("settings.exporting")
                          : t("settings.exportBackup")}
                      </span>
                    </button>

                    <button
                      type="button"
                      className="ps-btn ps-btn-sm"
                      disabled={busyKey === "copy-backup"}
                      onClick={async () => {
                        setBusyKey("copy-backup");
                        try {
                          const json = await onExportBackup();
                          if (json && navigator.clipboard) {
                            await navigator.clipboard.writeText(json);
                            setBackupCopied(true);
                            window.setTimeout(() => setBackupCopied(false), 1800);
                          }
                        } finally {
                          setBusyKey(null);
                        }
                      }}
                    >
                      {backupCopied ? <Check size={14} /> : <Copy size={14} />}
                      <span>
                        {backupCopied ? t("common.copied") : t("settings.copyJson")}
                      </span>
                    </button>

                    <input
                      ref={backupInputRef}
                      type="file"
                      accept=".json,application/json"
                      style={{ display: "none" }}
                      onChange={async (event) => {
                        const file = event.target.files?.[0];
                        event.target.value = "";
                        if (!file) {
                          return;
                        }
                        setBusyKey("import-backup");
                        try {
                          const text = await file.text();
                          await onImportBackup(text);
                        } finally {
                          setBusyKey(null);
                        }
                      }}
                    />

                    <button
                      type="button"
                      className="ps-btn ps-btn-sm"
                      disabled={busyKey === "import-backup"}
                      onClick={() => backupInputRef.current?.click()}
                    >
                      <Upload size={14} />
                      <span>
                        {busyKey === "import-backup"
                          ? t("common.importing")
                          : t("settings.importBackup")}
                      </span>
                    </button>
                  </div>
                </div>

                <div style={{ fontSize: 12.5, color: "var(--ps-text-muted)" }}>
                  {t("settings.daemonPrefix")}:{" "}
                  {daemonStatus.running
                    ? t("settings.daemonRunning")
                    : t("settings.daemonStopped")}
                  ,{" "}
                  {formatCountLabel(
                    daemonStatus.dht_nodes,
                    effectiveLang,
                    "DHT node",
                    "DHT nodes",
                    "узел DHT",
                    "узла DHT",
                    "узлов DHT"
                  )}
                </div>

                <div style={{ display: "flex", justifyContent: "flex-end" }}>
                  <button
                    type="button"
                    className="ps-btn ps-btn-primary"
                    disabled={saving}
                    onClick={handleSave}
                  >
                    <Save size={15} />
                    <span>{saving ? t("settings.saving") : t("settings.saveChanges")}</span>
                  </button>
                </div>
              </>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
