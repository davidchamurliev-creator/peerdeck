import { useEffect, useState } from "react";
import {
  CheckCircle2,
  Download,
  Eye,
  EyeOff,
  RefreshCw,
  Save,
  Sparkles,
  X
} from "lucide-react";
import type { UpdaterController } from "../hooks/useUpdater";
import type { AppSettings } from "../types/opendepot";

interface SettingsViewProps {
  open: boolean;
  settings: AppSettings;
  autostartEnabled: boolean;
  updater: UpdaterController;
  onClose: () => void;
  onSave: (next: AppSettings, autostart: boolean) => Promise<void>;
}

const BANDWIDTH_PRESETS: Array<{ label: string; kbps: number }> = [
  { label: "Unlimited", kbps: 0 },
  { label: "10 MB/s", kbps: 10240 },
  { label: "25 MB/s", kbps: 25600 },
  { label: "50 MB/s", kbps: 51200 }
];

export function SettingsView({
  open,
  settings,
  autostartEnabled,
  updater,
  onClose,
  onSave
}: SettingsViewProps) {
  const [draft, setDraft] = useState<AppSettings>(settings);
  const [autostartDraft, setAutostartDraft] = useState(autostartEnabled);
  const [showApiKey, setShowApiKey] = useState(false);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (open) {
      setDraft(settings);
      setAutostartDraft(autostartEnabled);
    }
  }, [open, settings, autostartEnabled]);

  if (!open) {
    return null;
  }

  const handleSubmit = async (event: React.FormEvent) => {
    event.preventDefault();
    setSaving(true);
    try {
      await onSave(draft, autostartDraft);
      onClose();
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="ps-modal-backdrop" onClick={onClose}>
      <div
        className="ps-modal narrow"
        onClick={(event) => event.stopPropagation()}
        role="dialog"
        aria-modal="true"
        aria-label="Settings"
      >
        <div className="ps-modal-header">
          <div>
            <h2 style={{ margin: 0, fontSize: 20, fontWeight: 800 }}>Settings</h2>
            <div style={{ fontSize: 12.5, color: "#8fa3bf", marginTop: 3 }}>
              Updates, artwork providers, bandwidth limits, and daemon behavior
            </div>
          </div>
          <button
            type="button"
            className="ps-icon-btn"
            onClick={onClose}
            aria-label="Close Settings"
          >
            <X size={17} />
          </button>
        </div>

        <form onSubmit={handleSubmit} style={{ display: "flex", flexDirection: "column", minHeight: 0, flex: 1 }}>
          <div className="ps-modal-body" style={{ display: "flex", flexDirection: "column", gap: 18 }}>
            <div className="ps-glass-card" style={{ padding: 16, display: "flex", flexDirection: "column", gap: 12 }}>
              <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12 }}>
                <div>
                  <div style={{ fontWeight: 700, fontSize: 15, display: "flex", alignItems: "center", gap: 8 }}>
                    <Sparkles size={16} color="#38bdf8" />
                    <span>App Updates</span>
                  </div>
                  <div style={{ fontSize: 12.5, color: "#8fa3bf", marginTop: 2 }}>
                    Installed version v{updater.currentVersion}
                  </div>
                </div>

                {updater.status === "available" ? (
                  <button
                    type="button"
                    className="ps-btn ps-btn-emerald ps-btn-sm"
                    onClick={() => updater.installUpdate()}
                  >
                    <Download size={14} />
                    <span>Install v{updater.availableVersion}</span>
                  </button>
                ) : (
                  <button
                    type="button"
                    className="ps-btn ps-btn-sm"
                    disabled={
                      updater.status === "checking" ||
                      updater.status === "downloading"
                    }
                    onClick={() => updater.checkForUpdates(false)}
                  >
                    <RefreshCw size={13} />
                    <span>
                      {updater.status === "checking"
                        ? "Checking..."
                        : updater.status === "downloading"
                        ? `Downloading ${updater.progressPercent ?? 0}%`
                        : "Check for Updates"}
                    </span>
                  </button>
                )}
              </div>

              {updater.status === "up_to_date" && (
                <div style={{ display: "flex", alignItems: "center", gap: 6, fontSize: 12.5, color: "#a7f3d0" }}>
                  <CheckCircle2 size={14} />
                  <span>Peerdeck is up to date.</span>
                </div>
              )}

              {updater.releaseNotes && updater.status === "available" && (
                <div style={{ fontSize: 12.5, color: "#cbd5e1", whiteSpace: "pre-line" }}>
                  {updater.releaseNotes}
                </div>
              )}

              {updater.errorMessage && (
                <div style={{ fontSize: 12.5, color: "#fecdd3" }}>
                  {updater.errorMessage}
                </div>
              )}
            </div>

            <div className="ps-field">
              <label className="ps-label">SteamGridDB API Key (Optional)</label>
              <div style={{ display: "flex", gap: 8 }}>
                <input
                  type={showApiKey ? "text" : "password"}
                  className="ps-input ps-mono"
                  value={draft.steamgriddb_api_key ?? ""}
                  onChange={(event) =>
                    setDraft((prev) => ({
                      ...prev,
                      steamgriddb_api_key: event.target.value
                    }))
                  }
                  placeholder="Optional key for HD community posters and heroes"
                />
                <button
                  type="button"
                  className="ps-icon-btn"
                  onClick={() => setShowApiKey((prev) => !prev)}
                  aria-label="Toggle API key visibility"
                >
                  {showApiKey ? <EyeOff size={15} /> : <Eye size={15} />}
                </button>
              </div>
            </div>

            <div className="ps-field">
              <label className="ps-label">Default Install Directory</label>
              <input
                className="ps-input ps-mono"
                value={draft.install_dir}
                onChange={(event) =>
                  setDraft((prev) => ({ ...prev, install_dir: event.target.value }))
                }
              />
            </div>

            <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 12 }}>
              <div className="ps-field">
                <label className="ps-label">Download Limit (KB/s, 0 = Unlimited)</label>
                <input
                  type="number"
                  min={0}
                  step={512}
                  className="ps-input"
                  value={draft.download_limit_kbps ?? 0}
                  onChange={(event) =>
                    setDraft((prev) => ({
                      ...prev,
                      download_limit_kbps: Math.max(0, Number(event.target.value) || 0)
                    }))
                  }
                />
              </div>

              <div className="ps-field">
                <label className="ps-label">Upload Limit (KB/s, 0 = Unlimited)</label>
                <input
                  type="number"
                  min={0}
                  step={512}
                  className="ps-input"
                  value={draft.upload_limit_kbps}
                  onChange={(event) =>
                    setDraft((prev) => ({
                      ...prev,
                      upload_limit_kbps: Math.max(0, Number(event.target.value) || 0)
                    }))
                  }
                />
              </div>
            </div>

            <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
              {BANDWIDTH_PRESETS.map((preset) => (
                <button
                  key={preset.label}
                  type="button"
                  className={`ps-pill clickable ${(draft.download_limit_kbps ?? 0) === preset.kbps ? "active" : ""}`}
                  onClick={() =>
                    setDraft((prev) => ({
                      ...prev,
                      download_limit_kbps: preset.kbps
                    }))
                  }
                >
                  DL {preset.label}
                </button>
              ))}
            </div>

            <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
              <div className="ps-toggle-row">
                <div>
                  <div style={{ fontWeight: 700, fontSize: 13.5 }}>
                    Pause downloads while playing
                  </div>
                  <div style={{ fontSize: 12, color: "#8fa3bf" }}>
                    Automatically throttle active transfers when a game launches
                  </div>
                </div>
                <button
                  type="button"
                  className={`ps-switch ${draft.pause_downloads_while_playing !== false ? "on" : ""}`}
                  onClick={() =>
                    setDraft((prev) => ({
                      ...prev,
                      pause_downloads_while_playing:
                        prev.pause_downloads_while_playing === false
                    }))
                  }
                  aria-label="Pause downloads while playing"
                />
              </div>

              <div className="ps-toggle-row">
                <div>
                  <div style={{ fontWeight: 700, fontSize: 13.5 }}>
                    Start minimized to tray on OS login
                  </div>
                  <div style={{ fontSize: 12, color: "#8fa3bf" }}>
                    Keep your shared library reachable for friends after boot
                  </div>
                </div>
                <button
                  type="button"
                  className={`ps-switch ${autostartDraft ? "on" : ""}`}
                  onClick={() => setAutostartDraft((prev) => !prev)}
                  aria-label="Start minimized to tray on OS login"
                />
              </div>

              <div className="ps-toggle-row">
                <div>
                  <div style={{ fontWeight: 700, fontSize: 13.5 }}>
                    Unload WebView when closed
                  </div>
                  <div style={{ fontSize: 12, color: "#8fa3bf" }}>
                    Destroys UI window on close while Rust P2P daemon stays in tray
                  </div>
                </div>
                <button
                  type="button"
                  className={`ps-switch ${draft.unload_webview_on_close ? "on" : ""}`}
                  onClick={() =>
                    setDraft((prev) => ({
                      ...prev,
                      unload_webview_on_close: !prev.unload_webview_on_close
                    }))
                  }
                  aria-label="Unload WebView when closed"
                />
              </div>

              <div className="ps-toggle-row">
                <div>
                  <div style={{ fontWeight: 700, fontSize: 13.5 }}>
                    Seed after download
                  </div>
                  <div style={{ fontSize: 12, color: "#8fa3bf" }}>
                    Continue serving verified chunks to friends and Circle peers
                  </div>
                </div>
                <button
                  type="button"
                  className={`ps-switch ${draft.seed_after_download ? "on" : ""}`}
                  onClick={() =>
                    setDraft((prev) => ({
                      ...prev,
                      seed_after_download: !prev.seed_after_download
                    }))
                  }
                  aria-label="Seed after download"
                />
              </div>

              <div className="ps-toggle-row">
                <div>
                  <div style={{ fontWeight: 700, fontSize: 13.5 }}>
                    Prefer DHT fallback
                  </div>
                  <div style={{ fontSize: 12, color: "#8fa3bf" }}>
                    Use BitTorrent Mainline DHT BEP 44 when HTTPS mirrors are unreachable
                  </div>
                </div>
                <button
                  type="button"
                  className={`ps-switch ${draft.prefer_dht_fallback ? "on" : ""}`}
                  onClick={() =>
                    setDraft((prev) => ({
                      ...prev,
                      prefer_dht_fallback: !prev.prefer_dht_fallback
                    }))
                  }
                  aria-label="Prefer DHT fallback"
                />
              </div>
            </div>
          </div>

          <div className="ps-modal-footer">
            <button type="button" className="ps-btn" onClick={onClose}>
              Cancel
            </button>
            <button type="submit" className="ps-btn ps-btn-primary" disabled={saving}>
              <Save size={15} />
              <span>{saving ? "Saving..." : "Save Settings"}</span>
            </button>
          </div>
        </form>
      </div>
    </div>
  );
}
