import { useEffect, useState, type FormEvent } from "react";
import {
  AlertCircle,
  ArrowDownCircle,
  CheckCircle2,
  Folder,
  HardDrive,
  Radio,
  RefreshCw,
  RotateCcw,
  Save,
  Shield
} from "lucide-react";
import type { UpdaterController } from "../hooks/useUpdater";
import type { AppSettings } from "../types/opendepot";

interface SettingsViewProps {
  settings: AppSettings;
  updater: UpdaterController;
  onSave: (next: AppSettings) => Promise<void>;
}

export function SettingsView({ settings, updater, onSave }: SettingsViewProps) {
  const [draft, setDraft] = useState<AppSettings>(settings);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    setDraft(settings);
  }, [settings]);

  const isDirty =
    draft.install_dir !== settings.install_dir ||
    draft.seed_after_download !== settings.seed_after_download ||
    draft.upload_limit_kbps !== settings.upload_limit_kbps ||
    draft.unload_webview_on_close !== settings.unload_webview_on_close ||
    draft.prefer_dht_fallback !== settings.prefer_dht_fallback;

  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault();
    setSaving(true);
    try {
      await onSave(draft);
    } finally {
      setSaving(false);
    }
  };

  return (
    <section className="view-container">
      <div className="view-header">
        <div>
          <h1 className="view-title">Settings</h1>
          <p className="view-subtitle">
            Configure storage paths, tray daemon memory behavior, P2P preferences, and updates
          </p>
        </div>

        <div className="header-actions">
          <button
            type="button"
            className="btn"
            onClick={() => setDraft(settings)}
            disabled={!isDirty || saving}
          >
            <RotateCcw size={15} />
            <span>Reset</span>
          </button>

          <button
            type="submit"
            form="settings-form"
            className="btn btn-primary"
            disabled={!isDirty || saving}
          >
            <Save size={15} />
            <span>{saving ? "Saving..." : "Save Changes"}</span>
          </button>
        </div>
      </div>

      <div className="scroll-region">
        <form id="settings-form" className="settings-grid" onSubmit={handleSubmit}>
          <div className="panel-card">
            <div className="panel-card-header">
              <h3 className="panel-card-title">
                <ArrowDownCircle size={16} color="#38bdf8" />
                <span>App Updates</span>
              </h3>
              <span className="tag tabular">Peerdeck v{updater.currentVersion}</span>
            </div>

            <div className="setting-row" style={{ paddingTop: "4px" }}>
              <div style={{ display: "flex", flexDirection: "column", gap: "4px" }}>
                <span className="form-label">Peerdeck v{updater.currentVersion}</span>
                <span className="form-hint">
                  Signed releases are verified automatically before installation.
                </span>
              </div>

              <div className="header-actions">
                {updater.status === "available" ? (
                  <button
                    type="button"
                    className="btn btn-emerald"
                    onClick={() => updater.installUpdate()}
                  >
                    <ArrowDownCircle size={15} />
                    <span>Download & Restart</span>
                  </button>
                ) : (
                  <button
                    type="button"
                    className="btn"
                    onClick={() => updater.checkForUpdates(false)}
                    disabled={
                      updater.status === "checking" || updater.status === "downloading"
                    }
                  >
                    <RefreshCw
                      size={15}
                      className={updater.status === "checking" ? "spin" : ""}
                    />
                    <span>
                      {updater.status === "checking"
                        ? "Checking..."
                        : "Check for Updates"}
                    </span>
                  </button>
                )}
              </div>
            </div>

            {updater.status === "up_to_date" && (
              <div className="alert-banner alert-success" style={{ padding: "10px 12px" }}>
                <CheckCircle2 size={16} style={{ flexShrink: 0 }} />
                <span>You are on the latest version.</span>
              </div>
            )}

            {updater.status === "available" && (
              <div className="alert-banner alert-success" style={{ padding: "10px 12px" }}>
                <ArrowDownCircle size={16} style={{ flexShrink: 0, marginTop: "2px" }} />
                <div>
                  <strong>Update v{updater.availableVersion} available</strong>
                  {updater.releaseNotes && (
                    <div style={{ marginTop: "4px", fontSize: "12px" }}>
                      {updater.releaseNotes}
                    </div>
                  )}
                </div>
              </div>
            )}

            {updater.status === "downloading" && (
              <div className="quorum-meter">
                <div className="quorum-meter-labels tabular">
                  <span>Downloading update v{updater.availableVersion}...</span>
                  <strong>{updater.progressPercent ?? 0}%</strong>
                </div>
                <div className="progress-track">
                  <div
                    className="progress-fill emerald"
                    style={{ width: `${updater.progressPercent ?? 15}%` }}
                  />
                </div>
              </div>
            )}

            {updater.status === "error" && updater.errorMessage && (
              <div className="alert-banner alert-danger" style={{ padding: "10px 12px" }}>
                <AlertCircle size={16} style={{ flexShrink: 0 }} />
                <span>{updater.errorMessage}</span>
              </div>
            )}
          </div>

          <div className="panel-card">
            <h3 className="panel-card-title">
              <HardDrive size={16} color="#38bdf8" />
              <span>Library Storage</span>
            </h3>

            <div className="form-field">
              <label className="form-label" htmlFor="install-dir-input">
                Default Install Directory
              </label>
              <div style={{ display: "flex", alignItems: "center", gap: "8px" }}>
                <Folder size={16} color="#94a3b8" />
                <input
                  id="install-dir-input"
                  type="text"
                  className="input mono"
                  style={{ flex: 1 }}
                  value={draft.install_dir}
                  onChange={(event) =>
                    setDraft((prev) => ({ ...prev, install_dir: event.target.value }))
                  }
                  placeholder="~/Games/Peerdeck"
                  required
                />
              </div>
              <span className="form-hint">
                Verified releases are unpacked here in isolated per-game folders.
              </span>
            </div>
          </div>

          <div className="panel-card">
            <h3 className="panel-card-title">
              <Shield size={16} color="#10b981" />
              <span>Tray Daemon & Memory Footprint</span>
            </h3>

            <div className="setting-row">
              <div style={{ display: "flex", flexDirection: "column", gap: "4px" }}>
                <span className="form-label">Unload WebView when closed to tray</span>
                <span className="form-hint">
                  Destroys the UI renderer when closing the main window while keeping the Rust P2P daemon alive in the system tray. Clicking the tray icon recreates the window cleanly.
                </span>
              </div>
              <button
                type="button"
                role="switch"
                aria-checked={draft.unload_webview_on_close}
                aria-label="Unload WebView when closed to tray"
                className={`toggle ${draft.unload_webview_on_close ? "checked" : ""}`}
                onClick={() =>
                  setDraft((prev) => ({
                    ...prev,
                    unload_webview_on_close: !prev.unload_webview_on_close
                  }))
                }
              >
                <span className="toggle-knob" />
              </button>
            </div>
          </div>

          <div className="panel-card">
            <h3 className="panel-card-title">
              <Radio size={16} color="#c084fc" />
              <span>P2P Swarm & Transport</span>
            </h3>

            <div className="setting-row">
              <div style={{ display: "flex", flexDirection: "column", gap: "4px" }}>
                <span className="form-label">Seed releases after download completes</span>
                <span className="form-hint">
                  Continue sharing verified pieces with the community swarm while Peerdeck runs in the tray.
                </span>
              </div>
              <button
                type="button"
                role="switch"
                aria-checked={draft.seed_after_download}
                aria-label="Seed releases after download completes"
                className={`toggle ${draft.seed_after_download ? "checked" : ""}`}
                onClick={() =>
                  setDraft((prev) => ({
                    ...prev,
                    seed_after_download: !prev.seed_after_download
                  }))
                }
              >
                <span className="toggle-knob" />
              </button>
            </div>

            <div className="setting-row">
              <div style={{ display: "flex", flexDirection: "column", gap: "4px" }}>
                <label className="form-label" htmlFor="upload-limit-input">
                  Upload Bandwidth Limit (KB/s)
                </label>
                <span className="form-hint">
                  Cap background seeding throughput. Set to 0 for unlimited upload bandwidth.
                </span>
              </div>
              <input
                id="upload-limit-input"
                type="number"
                min={0}
                step={128}
                className="input tabular"
                style={{ width: "140px", textAlign: "right" }}
                value={draft.upload_limit_kbps}
                onChange={(event) => {
                  const parsed = Number.parseInt(event.target.value, 10);
                  setDraft((prev) => ({
                    ...prev,
                    upload_limit_kbps: Number.isNaN(parsed) || parsed < 0 ? 0 : parsed
                  }));
                }}
              />
            </div>

            <div className="setting-row">
              <div style={{ display: "flex", flexDirection: "column", gap: "4px" }}>
                <span className="form-label">Prefer DHT BEP 44 fallback</span>
                <span className="form-hint">
                  Automatically fall back to BitTorrent Mainline DHT mutable records when HTTPS source mirrors are unreachable or censored.
                </span>
              </div>
              <button
                type="button"
                role="switch"
                aria-checked={draft.prefer_dht_fallback}
                aria-label="Prefer DHT BEP 44 fallback"
                className={`toggle ${draft.prefer_dht_fallback ? "checked" : ""}`}
                onClick={() =>
                  setDraft((prev) => ({
                    ...prev,
                    prefer_dht_fallback: !prev.prefer_dht_fallback
                  }))
                }
              >
                <span className="toggle-knob" />
              </button>
            </div>
          </div>
        </form>
      </div>
    </section>
  );
}
