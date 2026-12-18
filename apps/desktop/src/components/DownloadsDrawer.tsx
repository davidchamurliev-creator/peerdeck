import { Download, Pause, Play, Trash2, X } from "lucide-react";
import type { UpdaterController } from "../hooks/useUpdater";
import type { AppSettings, DownloadView } from "../types/opendepot";
import { formatBytes, formatSpeed } from "../utils/format";

interface DownloadsDrawerProps {
  open: boolean;
  downloads: DownloadView[];
  settings: AppSettings;
  updater: UpdaterController;
  onClose: () => void;
  onPauseDownload: (downloadId: string) => Promise<void>;
  onResumeDownload: (downloadId: string) => Promise<void>;
  onCancelDownload: (downloadId: string) => Promise<void>;
  onTogglePauseWhilePlaying: (enabled: boolean) => Promise<void>;
}

function formatTransferState(state: DownloadView["state"]): string {
  switch (state) {
    case "downloading":
      return "Downloading";
    case "queued":
      return "Queued";
    case "verifying":
      return "Verifying";
    case "seeding":
      return "Seeding";
    case "paused":
      return "Paused";
    case "completed":
      return "Completed";
    case "error":
      return "Error";
  }
}

export function DownloadsDrawer({
  open,
  downloads,
  settings,
  updater,
  onClose,
  onPauseDownload,
  onResumeDownload,
  onCancelDownload,
  onTogglePauseWhilePlaying
}: DownloadsDrawerProps) {
  if (!open) {
    return null;
  }

  return (
    <div className="ps-drawer-backdrop" onClick={onClose}>
      <aside
        className="ps-drawer"
        onClick={(event) => event.stopPropagation()}
        role="dialog"
        aria-modal="true"
        aria-label="Downloads"
      >
        <div className="ps-drawer-header">
          <h2 className="ps-modal-title">Downloads</h2>
          <button
            type="button"
            className="ps-icon-btn"
            onClick={onClose}
            aria-label="Close downloads"
          >
            <X size={17} />
          </button>
        </div>

        <div className="ps-drawer-body">
          {(updater.status === "available" || updater.status === "downloading") && (
            <div className="ps-surface-block" style={{ display: "flex", flexDirection: "column", gap: 10 }}>
              <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 10 }}>
                <div>
                  <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                    Peerdeck v{updater.availableVersion ?? ""}
                  </div>
                  <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                    {updater.status === "downloading"
                      ? `Installing update ${updater.progressPercent ?? 0}%`
                      : "App update ready"}
                  </div>
                </div>
                {updater.status === "available" && (
                  <button
                    type="button"
                    className="ps-btn ps-btn-primary ps-btn-sm"
                    onClick={() => updater.installUpdate()}
                  >
                    <Download size={13} />
                    <span>Update</span>
                  </button>
                )}
              </div>
              {updater.status === "downloading" && (
                <div className="ps-progress-track">
                  <div
                    className="ps-progress-fill"
                    style={{ width: `${updater.progressPercent ?? 0}%` }}
                  />
                </div>
              )}
            </div>
          )}

          {downloads.length === 0 ? (
            <div style={{ padding: "56px 0", textAlign: "center", fontSize: 14, color: "var(--ps-text-secondary)" }}>
              No active downloads or uploads.
            </div>
          ) : (
            <div className="ps-row-list">
              {downloads.map((item) => {
                const isPaused = item.state === "paused";
                const canPause =
                  item.state === "downloading" ||
                  item.state === "queued" ||
                  item.state === "verifying" ||
                  item.state === "seeding";
                const isDownloading =
                  item.state === "downloading" ||
                  item.state === "queued" ||
                  item.state === "verifying";

                return (
                  <div
                    key={item.download_id}
                    style={{
                      padding: "14px 0",
                      borderBottom: "1px solid var(--ps-hairline)",
                      display: "flex",
                      flexDirection: "column",
                      gap: 10
                    }}
                  >
                    <div style={{ display: "flex", alignItems: "flex-start", justifyContent: "space-between", gap: 10 }}>
                      <div style={{ minWidth: 0 }}>
                        <div style={{ fontSize: 15, fontWeight: 500, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                          {item.title}
                        </div>
                        <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                          {formatTransferState(item.state)}
                          {isDownloading && item.download_speed_bps > 0
                            ? `, ${formatSpeed(item.download_speed_bps)}`
                            : item.state === "seeding" && item.upload_speed_bps > 0
                            ? `, ${formatSpeed(item.upload_speed_bps)}`
                            : ""}
                        </div>
                      </div>

                      <div style={{ display: "flex", alignItems: "center", gap: 6, flexShrink: 0 }}>
                        {isPaused ? (
                          <button
                            type="button"
                            className="ps-icon-btn"
                            style={{ width: 32, height: 32 }}
                            onClick={() => onResumeDownload(item.download_id)}
                            aria-label={`Resume ${item.title}`}
                          >
                            <Play size={14} />
                          </button>
                        ) : canPause ? (
                          <button
                            type="button"
                            className="ps-icon-btn"
                            style={{ width: 32, height: 32 }}
                            onClick={() => onPauseDownload(item.download_id)}
                            aria-label={`Pause ${item.title}`}
                          >
                            <Pause size={14} />
                          </button>
                        ) : null}
                        <button
                          type="button"
                          className="ps-icon-btn"
                          style={{ width: 32, height: 32 }}
                          onClick={() => onCancelDownload(item.download_id)}
                          aria-label={`Cancel ${item.title}`}
                        >
                          <Trash2 size={14} />
                        </button>
                      </div>
                    </div>

                    <div className="ps-progress-track">
                      <div
                        className="ps-progress-fill"
                        style={{
                          width: `${Math.min(100, Math.max(0, item.progress_percent))}%`
                        }}
                      />
                    </div>

                    <div style={{ display: "flex", justifyContent: "space-between", fontSize: 12, color: "var(--ps-text-muted)" }}>
                      <span>
                        {formatBytes(item.downloaded_bytes)} / {formatBytes(item.total_bytes)}
                      </span>
                      <span>{Math.round(item.progress_percent)}%</span>
                    </div>

                    {item.error_message && (
                      <div style={{ fontSize: 12, color: "var(--ps-danger-text)" }}>
                        {item.error_message}
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </div>

        <div className="ps-drawer-footer">
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12 }}>
            <span style={{ fontSize: 13.5, color: "var(--ps-text-secondary)" }}>
              Pause while playing
            </span>
            <button
              type="button"
              className={`ps-switch ${settings.pause_downloads_while_playing ? "on" : ""}`}
              onClick={() =>
                onTogglePauseWhilePlaying(!settings.pause_downloads_while_playing)
              }
              aria-label="Toggle pause downloads while playing"
            />
          </div>
        </div>
      </aside>
    </div>
  );
}
