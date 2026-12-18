import {
  ArrowDown,
  ArrowUp,
  Download,
  Pause,
  Play,
  Radio,
  Sparkles,
  Trash2,
  Upload,
  Wifi,
  X
} from "lucide-react";
import type { UpdaterController } from "../hooks/useUpdater";
import type {
  AppSettings,
  DaemonStatus,
  DownloadView,
  UploadPeerView
} from "../types/opendepot";
import {
  formatBytes,
  formatConnectionLabel,
  formatSpeed
} from "../utils/format";

interface ControlCenterDrawerProps {
  open: boolean;
  downloads: DownloadView[];
  uploadPeers: UploadPeerView[];
  settings: AppSettings;
  daemonStatus: DaemonStatus;
  updater: UpdaterController;
  onClose: () => void;
  onPauseDownload: (downloadId: string) => Promise<void>;
  onResumeDownload: (downloadId: string) => Promise<void>;
  onCancelDownload: (downloadId: string) => Promise<void>;
  onTogglePauseWhilePlaying: (enabled: boolean) => Promise<void>;
  onApplySpeedPreset: (kbps: number) => Promise<void>;
}

const SPEED_PRESETS: Array<{ label: string; kbps: number }> = [
  { label: "Unlimited", kbps: 0 },
  { label: "10 MB/s", kbps: 10240 },
  { label: "25 MB/s", kbps: 25600 },
  { label: "50 MB/s", kbps: 51200 }
];

export function ControlCenterDrawer({
  open,
  downloads,
  uploadPeers,
  settings,
  daemonStatus,
  updater,
  onClose,
  onPauseDownload,
  onResumeDownload,
  onCancelDownload,
  onTogglePauseWhilePlaying,
  onApplySpeedPreset
}: ControlCenterDrawerProps) {
  if (!open) {
    return null;
  }

  const totalDownBps = downloads.reduce((sum, item) => sum + item.download_speed_bps, 0);
  const totalUpBps = downloads.reduce((sum, item) => sum + item.upload_speed_bps, 0);
  const currentLimitKbps = settings.download_limit_kbps ?? 0;

  return (
    <div className="ps-drawer-backdrop" onClick={onClose}>
      <aside
        className="ps-drawer"
        onClick={(event) => event.stopPropagation()}
        role="dialog"
        aria-modal="true"
        aria-label="Control Center"
      >
        <div className="ps-drawer-header">
          <div>
            <h2 style={{ margin: 0, fontSize: 19, fontWeight: 800 }}>
              Control Center
            </h2>
            <div style={{ fontSize: 12.5, color: "#8fa3bf", marginTop: 3 }}>
              Down {formatSpeed(totalDownBps)}, Up {formatSpeed(totalUpBps)}
            </div>
          </div>
          <button
            type="button"
            className="ps-icon-btn"
            onClick={onClose}
            aria-label="Close Control Center"
          >
            <X size={17} />
          </button>
        </div>

        <div className="ps-drawer-body">
          {(updater.status === "available" ||
            updater.status === "downloading" ||
            (updater.status === "error" && Boolean(updater.errorMessage))) && (
            <div
              className="ps-glass-card"
              style={{
                padding: 16,
                background:
                  updater.status === "error"
                    ? "rgba(136, 19, 55, 0.32)"
                    : "linear-gradient(135deg, rgba(16, 185, 129, 0.2), rgba(14, 116, 144, 0.2))",
                borderColor:
                  updater.status === "error"
                    ? "rgba(251, 113, 133, 0.45)"
                    : "rgba(52, 211, 153, 0.45)",
                display: "flex",
                flexDirection: "column",
                gap: 10
              }}
            >
              <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                <Sparkles
                  size={17}
                  color={updater.status === "error" ? "#fb7185" : "#34d399"}
                />
                <span style={{ fontWeight: 800, fontSize: 14.5 }}>
                  {updater.status === "error"
                    ? "Update check failed"
                    : `Update v${updater.availableVersion} ready`}
                </span>
              </div>
              {updater.status === "error" && updater.errorMessage && (
                <div style={{ fontSize: 12.5, color: "#fecdd3" }}>
                  {updater.errorMessage}
                </div>
              )}
              {updater.status === "downloading" && (
                <div className="ps-progress-track">
                  <div
                    className="ps-progress-fill"
                    style={{ width: `${updater.progressPercent ?? 15}%` }}
                  />
                </div>
              )}
              {updater.status === "error" ? (
                <button
                  type="button"
                  className="ps-btn ps-btn-sm"
                  onClick={() => updater.checkForUpdates(false)}
                >
                  <span>Retry Update Check</span>
                </button>
              ) : (
                <button
                  type="button"
                  className="ps-btn ps-btn-emerald ps-btn-sm"
                  disabled={updater.status === "downloading"}
                  onClick={() => updater.installUpdate()}
                >
                  <Download size={14} />
                  <span>
                    {updater.status === "downloading"
                      ? `Installing (${updater.progressPercent ?? 0}%)...`
                      : "Update and Restart"}
                  </span>
                </button>
              )}
            </div>
          )}

          <div className="ps-glass-card" style={{ padding: 15, display: "flex", flexDirection: "column", gap: 12 }}>
            <div className="ps-toggle-row" style={{ padding: 0, background: "transparent", border: "none" }}>
              <div>
                <div style={{ fontWeight: 700, fontSize: 13.5 }}>
                  Pause downloads while playing
                </div>
                <div style={{ fontSize: 12, color: "#8fa3bf" }}>
                  Keeps ping low and disk I/O free during gameplay
                </div>
              </div>
              <button
                type="button"
                className={`ps-switch ${settings.pause_downloads_while_playing !== false ? "on" : ""}`}
                onClick={() =>
                  onTogglePauseWhilePlaying(
                    settings.pause_downloads_while_playing === false
                  )
                }
                aria-label="Toggle pause downloads while playing"
              />
            </div>

            <div className="ps-field">
              <span className="ps-label">Bandwidth Limit Preset</span>
              <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
                {SPEED_PRESETS.map((preset) => (
                  <button
                    key={preset.label}
                    type="button"
                    className={`ps-pill clickable ${currentLimitKbps === preset.kbps ? "active" : ""}`}
                    onClick={() => onApplySpeedPreset(preset.kbps)}
                  >
                    {preset.label}
                  </button>
                ))}
              </div>
            </div>
          </div>

          <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
            <div className="ps-label">
              Active Downloads and Uploads ({downloads.length})
            </div>

            {downloads.length === 0 ? (
              <div className="ps-glass-card" style={{ padding: 16, fontSize: 13, color: "#8fa3bf" }}>
                No active transfers. Install a game from Store or share a local game.
              </div>
            ) : (
              downloads.map((item) => {
                const isPaused = item.state === "paused";
                const connLabel = formatConnectionLabel(item.connection_type);
                const connTone =
                  item.connection_type === "lan_direct"
                    ? "emerald"
                    : item.connection_type === "encrypted_relay"
                    ? "amber"
                    : "cyan";

                return (
                  <div
                    key={item.download_id}
                    className="ps-glass-card"
                    style={{ padding: 14, display: "flex", flexDirection: "column", gap: 10 }}
                  >
                    <div
                      style={{
                        display: "flex",
                        alignItems: "flex-start",
                        justifyContent: "space-between",
                        gap: 8
                      }}
                    >
                      <div>
                        <div style={{ fontWeight: 700, fontSize: 14.5 }}>
                          {item.title}
                        </div>
                        <div style={{ fontSize: 12, color: "#8fa3bf", marginTop: 2 }}>
                          v{item.version} {item.state}
                        </div>
                      </div>
                      <span className={`ps-pill ${connTone}`} style={{ fontSize: 11 }}>
                        <Wifi size={11} />
                        <span>{connLabel}</span>
                      </span>
                    </div>

                    <div className="ps-progress-track">
                      <div
                        className="ps-progress-fill"
                        style={{
                          width: `${Math.min(100, Math.max(0, item.progress_percent))}%`
                        }}
                      />
                    </div>

                    <div
                      style={{
                        display: "flex",
                        justifyContent: "space-between",
                        fontSize: 12,
                        color: "#cbd5e1",
                        flexWrap: "wrap",
                        gap: 6
                      }}
                    >
                      <span>
                        {formatBytes(item.downloaded_bytes)} / {formatBytes(item.total_bytes)} ({item.progress_percent.toFixed(1)}%)
                      </span>
                      <span style={{ display: "inline-flex", gap: 10 }}>
                        <span style={{ display: "inline-flex", alignItems: "center", gap: 3, color: "#38bdf8" }}>
                          <ArrowDown size={12} />
                          {formatSpeed(item.download_speed_bps)}
                        </span>
                        <span style={{ display: "inline-flex", alignItems: "center", gap: 3, color: "#34d399" }}>
                          <ArrowUp size={12} />
                          {formatSpeed(item.upload_speed_bps)}
                        </span>
                      </span>
                    </div>

                    {item.error_message && (
                      <div
                        style={{
                          fontSize: 12,
                          color: "#fecdd3",
                          background: "rgba(136, 19, 55, 0.35)",
                          border: "1px solid rgba(251, 113, 133, 0.35)",
                          borderRadius: 10,
                          padding: "8px 10px"
                        }}
                      >
                        {item.error_message}
                      </div>
                    )}

                    <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
                      <span style={{ fontSize: 11.5, color: "#8fa3bf" }}>
                        {item.peers} connected peers
                      </span>
                      <div style={{ display: "flex", gap: 6 }}>
                        {isPaused || item.state === "error" ? (
                          <button
                            type="button"
                            className="ps-btn ps-btn-cyan ps-btn-sm"
                            onClick={() => onResumeDownload(item.download_id)}
                          >
                            <Play size={12} />
                            <span>{item.state === "error" ? "Retry" : "Resume"}</span>
                          </button>
                        ) : item.state !== "completed" ? (
                          <button
                            type="button"
                            className="ps-btn ps-btn-sm"
                            onClick={() => onPauseDownload(item.download_id)}
                          >
                            <Pause size={12} />
                            <span>Pause</span>
                          </button>
                        ) : null}
                        <button
                          type="button"
                          className="ps-btn ps-btn-danger ps-btn-sm"
                          onClick={() => onCancelDownload(item.download_id)}
                          aria-label={`Cancel ${item.title}`}
                        >
                          <Trash2 size={12} />
                        </button>
                      </div>
                    </div>
                  </div>
                );
              })
            )}
          </div>

          <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
            <div className="ps-label">
              Active Upload Peers (Who is downloading from me)
            </div>

            {uploadPeers.length === 0 ? (
              <div className="ps-glass-card" style={{ padding: 14, fontSize: 12.5, color: "#8fa3bf" }}>
                No peers are downloading from this PC right now.
              </div>
            ) : (
              uploadPeers.map((peer) => (
                <div
                  key={`${peer.peer_id}-${peer.game_id}`}
                  className="ps-glass-card"
                  style={{
                    padding: 13,
                    display: "flex",
                    alignItems: "center",
                    justifyContent: "space-between",
                    gap: 10
                  }}
                >
                  <div style={{ minWidth: 0 }}>
                    <div style={{ fontWeight: 700, fontSize: 13.5 }}>
                      {peer.display_name}
                    </div>
                    <div style={{ fontSize: 12, color: "#8fa3bf", marginTop: 2 }}>
                      {peer.game_title} ({formatConnectionLabel(peer.connection_type)})
                    </div>
                  </div>
                  <div style={{ textAlign: "right", flexShrink: 0 }}>
                    <div
                      style={{
                        fontSize: 13,
                        fontWeight: 700,
                        color: "#34d399",
                        display: "inline-flex",
                        alignItems: "center",
                        gap: 4
                      }}
                    >
                      <Upload size={12} />
                      <span>{formatSpeed(peer.upload_speed_bps)}</span>
                    </div>
                    <div style={{ fontSize: 11.5, color: "#8fa3bf" }}>
                      {formatBytes(peer.uploaded_bytes)} sent
                    </div>
                  </div>
                </div>
              ))
            )}
          </div>

          <div
            className="ps-code-row"
            style={{ marginTop: "auto", fontSize: 12, color: "#8fa3bf" }}
          >
            <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
              <Radio size={13} color="#34d399" />
              <span>
                {daemonStatus.tray_active
                  ? "Tray daemon active"
                  : "Background daemon standby"}
              </span>
            </span>
            <span>{daemonStatus.dht_nodes} DHT nodes</span>
          </div>
        </div>
      </aside>
    </div>
  );
}
