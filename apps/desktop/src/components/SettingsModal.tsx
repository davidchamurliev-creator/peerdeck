import { useEffect, useRef, useState } from "react";
import {
  ArrowDownToLine,
  Check,
  CheckCircle2,
  Copy,
  Cpu,
  Download,
  FolderOpen,
  HardDrive,
  Plus,
  RefreshCw,
  Save,
  Trash2,
  Upload,
  X
} from "lucide-react";
import type { UpdaterController } from "../hooks/useUpdater";
import type {
  AppSettings,
  DaemonStatus,
  InstalledGameView,
  LibraryFolderView,
  SettingsSection
} from "../types/opendepot";
import { formatBytes } from "../utils/format";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import {
  getSoundPrefs,
  playConfirmChime,
  playFocusTick,
  setSoundPrefs,
  subscribeSoundPrefs,
  type SoundPrefs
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
  lang?: ResolvedUiLanguage;
  onClose: () => void;
  onSaveSettings: (next: AppSettings, autostart: boolean) => Promise<void>;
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
}

const SPEED_PRESETS = [
  { label: "Unlimited", kbps: 0 },
  { label: "10 MB/s", kbps: 10 * 1024 },
  { label: "25 MB/s", kbps: 25 * 1024 },
  { label: "50 MB/s", kbps: 50 * 1024 }
];

export function SettingsModal({
  open,
  initialSection,
  settings,
  autostartEnabled,
  daemonStatus,
  folders,
  installedGames,
  updater,
  lang = "en",
  onClose,
  onSaveSettings,
  onPickFolder,
  onAddFolder,
  onRemoveFolder,
  onSetDefaultFolder,
  onMoveGame,
  onVerifyGame,
  onOpenFolder,
  onUninstallGame,
  onExportBackup,
  onImportBackup
}: SettingsModalProps) {
  const t = createTranslator(lang);
  const [section, setSection] = useState<SettingsSection>(initialSection);
  const [draft, setDraft] = useState<AppSettings>(settings);
  const [autoDraft, setAutoDraft] = useState(autostartEnabled);
  const [saving, setSaving] = useState(false);

  const [addingFolder, setAddingFolder] = useState(false);
  const [newFolderLabel, setNewFolderLabel] = useState("");
  const [newFolderPath, setNewFolderPath] = useState("");
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [backupCopied, setBackupCopied] = useState(false);
  const [soundPrefs, setLocalSoundPrefs] = useState<SoundPrefs>(() =>
    getSoundPrefs()
  );
  const backupInputRef = useRef<HTMLInputElement | null>(null);
  const wasOpenRef = useRef(false);

  useEffect(() => {
    return subscribeSoundPrefs(setLocalSoundPrefs);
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
    }
    wasOpenRef.current = open;
  }, [open, initialSection, settings, autostartEnabled]);

  if (!open) {
    return null;
  }

  const handleSave = async () => {
    setSaving(true);
    try {
      await onSaveSettings(draft, autoDraft);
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
            aria-label="Close settings"
          >
            <X size={17} />
          </button>
        </div>

        <div className="ps-settings-layout">
          <nav className="ps-settings-nav" aria-label="Settings categories">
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

          <div className="ps-settings-panel">
            {section === "storage" && (
              <>
                <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12 }}>
                  <div>
                    <div style={{ fontSize: 18, fontWeight: 400 }}>Library Drives</div>
                    <div style={{ fontSize: 13, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                      Manage installation folders and move games between drives.
                    </div>
                  </div>
                  <button
                    type="button"
                    className="ps-btn ps-btn-primary ps-btn-sm"
                    onClick={() => setAddingFolder((prev) => !prev)}
                  >
                    <Plus size={14} />
                    <span>Add Folder</span>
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
                        placeholder="Drive label"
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
                        Browse
                      </button>
                    </div>
                    <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
                      <button
                        type="button"
                        className="ps-btn ps-btn-ghost ps-btn-sm"
                        onClick={() => setAddingFolder(false)}
                      >
                        Cancel
                      </button>
                      <button
                        type="submit"
                        className="ps-btn ps-btn-primary ps-btn-sm"
                        disabled={busyKey === "add-folder" || !newFolderPath.trim()}
                      >
                        Add Drive
                      </button>
                    </div>
                  </form>
                )}

                <div className="ps-row-list">
                  {folders.length === 0 ? (
                    <div style={{ fontSize: 14, color: "var(--ps-text-secondary)", padding: "8px 0" }}>
                      Default folder: {settings.install_dir}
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
                                    Default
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
                                  Set Default
                                </button>
                              )}
                              {!folder.is_default && folder.game_count === 0 && (
                                <button
                                  type="button"
                                  className="ps-btn ps-btn-ghost ps-btn-sm"
                                  onClick={() => onRemoveFolder(folder.folder_id)}
                                  aria-label={`Remove ${folder.label}`}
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
                              Peerdeck {formatBytes(folder.peerdeck_bytes)}, {folder.game_count} {folder.game_count === 1 ? "game" : "games"}
                            </span>
                            <span>{formatBytes(folder.free_bytes)} free</span>
                          </div>
                        </div>
                      );
                    })
                  )}
                </div>

                <div>
                  <div style={{ fontSize: 16, fontWeight: 400, marginBottom: 8 }}>
                    Installed Games ({installedGames.length})
                  </div>
                  {installedGames.length === 0 ? (
                    <div style={{ fontSize: 13.5, color: "var(--ps-text-secondary)" }}>
                      No games installed locally.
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
                                  aria-label={`Move ${game.title} to another drive`}
                                >
                                  <option value="">Move to...</option>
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
                                title="Verify files"
                              >
                                <CheckCircle2 size={14} />
                                <span>Verify</span>
                              </button>
                              <button
                                type="button"
                                className="ps-btn ps-btn-ghost ps-btn-sm"
                                onClick={() => onOpenFolder(game)}
                                title="Open folder"
                              >
                                <FolderOpen size={14} />
                              </button>
                              <button
                                type="button"
                                className="ps-btn ps-btn-danger ps-btn-sm"
                                onClick={() => onUninstallGame(game.source_id, game.game_id)}
                                title="Uninstall"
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
                  <div style={{ fontSize: 18, fontWeight: 400 }}>Downloads and Bandwidth</div>
                  <div style={{ fontSize: 13, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                    Control transfer speeds and background seeding behavior.
                  </div>
                </div>

                <div className="ps-field">
                  <label className="ps-label">{t("settings.downloadLimit")}</label>
                  <div style={{ display: "flex", gap: 8, flexWrap: "wrap", marginBottom: 8 }}>
                    {SPEED_PRESETS.map((preset) => {
                      const active = (draft.download_limit_kbps ?? 0) === preset.kbps;
                      return (
                        <button
                          key={preset.label}
                          type="button"
                          className={`ps-btn ps-btn-sm ${active ? "ps-btn-primary" : ""}`}
                          onClick={() =>
                            setDraft({ ...draft, download_limit_kbps: preset.kbps })
                          }
                        >
                          {preset.label}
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
                    placeholder="KB/s (0 = Unlimited)"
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
                      aria-label="Toggle auto-skip optional foreign voice packs in repacks"
                    />
                  </div>

                  <div className="ps-setting-row">
                    <div>
                      <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                        Pause downloads while playing
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        Preserve disk and network bandwidth during active game sessions.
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
                      aria-label="Toggle pause downloads while playing"
                    />
                  </div>

                  <div className="ps-setting-row">
                    <div>
                      <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                        Seed after download
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        Help peers download verified releases faster in the background.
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
                      aria-label="Toggle seed after download"
                    />
                  </div>

                  <div className="ps-setting-row">
                    <div>
                      <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                        Prefer DHT fallback
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        Automatically query BitTorrent Mainline DHT if HTTPS mirrors are unreachable.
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
                      aria-label="Toggle prefer DHT fallback"
                    />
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
                      ? `Version ${updater.availableVersion} is ready to install.`
                      : updater.status === "downloading"
                      ? `Downloading update ${updater.progressPercent ?? 0}%`
                      : updater.status === "up_to_date"
                      ? "You are running the latest version."
                      : updater.status === "checking"
                      ? "Checking for updates..."
                      : "Keep Peerdeck updated with the latest protocol and performance improvements."}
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
                      <span>Update and Restart</span>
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
                          ? "Checking..."
                          : updater.status === "downloading"
                          ? "Installing..."
                          : "Check for Updates"}
                      </span>
                    </button>
                  )}
                </div>
              </>
            )}

            {section === "system" && (
              <>
                <div>
                  <div style={{ fontSize: 18, fontWeight: 400 }}>System</div>
                  <div style={{ fontSize: 13, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                    Tray daemon lifecycle, startup preferences, and optional artwork provider keys.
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
                      onChange={(event) =>
                        setDraft({ ...draft, ui_language: event.target.value })
                      }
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
                        Autostart minimized
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        Launch Peerdeck quietly in the system tray at login.
                      </div>
                    </div>
                    <button
                      type="button"
                      className={`ps-switch ${autoDraft ? "on" : ""}`}
                      onClick={() => setAutoDraft((prev) => !prev)}
                      aria-label="Toggle autostart minimized"
                    />
                  </div>

                  <div className="ps-setting-row">
                    <div>
                      <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                        Unload WebView in tray
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        Destroy the UI window when closed so Peerdeck uses minimal memory while seeding.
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
                      aria-label="Toggle unload WebView in tray"
                    />
                  </div>

                  <div className="ps-setting-row">
                    <div>
                      <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                        Auto-Capture Trophy Souvenirs
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        Automatically save a screenshot moment whenever you unlock a trophy.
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
                      aria-label="Toggle auto-capture trophy souvenirs"
                    />
                  </div>

                  <div className="ps-setting-row">
                    <div>
                      <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                        UI Sound Effects
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        Subtle procedural navigation clicks and trophy unlock chimes.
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
                      aria-label="Toggle UI sound effects"
                    />
                  </div>

                  <div className="ps-setting-row">
                    <div>
                      <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                        UI Sound Volume
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        Adjust feedback level for menu clicks and notifications.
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
                        aria-label="UI sound volume"
                      />
                      <span className="ps-volume-value">
                        {Math.round(soundPrefs.volume * 100)}%
                      </span>
                    </div>
                  </div>
                </div>

                <div className="ps-field">
                  <label className="ps-label">SteamGridDB API Key (optional)</label>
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
                    placeholder="Optional key for community artwork search"
                  />
                </div>

                <div className="ps-backup-block">
                  <div>
                    <div style={{ fontSize: 15, fontWeight: 500 }}>Portable Backup</div>
                    <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                      Export or restore settings, sources (Peerdeck and external JSON), and game profiles (launch options, favorites, collections, and notes).
                    </div>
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
                        {busyKey === "export-backup" ? "Exporting..." : "Export Backup"}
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
                      <span>{backupCopied ? "Copied" : "Copy JSON"}</span>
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
                        {busyKey === "import-backup" ? "Importing..." : "Import Backup"}
                      </span>
                    </button>
                  </div>
                </div>

                <div style={{ fontSize: 12.5, color: "var(--ps-text-muted)" }}>
                  Background daemon: {daemonStatus.running ? "Running" : "Stopped"}, DHT nodes: {daemonStatus.dht_nodes}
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
