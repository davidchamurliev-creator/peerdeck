import { useMemo } from "react";
import {
  Battery,
  Clock,
  Download,
  FileDown,
  FolderOpen,
  Pause,
  Play,
  Power,
  X
} from "lucide-react";
import type { UpdaterController } from "../hooks/useUpdater";
import type {
  AfterQueueAction,
  AppSettings,
  DownloadScheduleSettings,
  DownloadView,
  SystemPowerStatusView
} from "../types/opendepot";
import { formatBytes, formatEtaSeconds, formatSpeed } from "../utils/format";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";

export interface SpeedSample {
  downBps: number;
  upBps: number;
}

interface DownloadsDrawerProps {
  open: boolean;
  downloads: DownloadView[];
  speedHistory?: SpeedSample[];
  settings: AppSettings;
  updater: UpdaterController;
  lang?: ResolvedUiLanguage;
  soundOnQueueComplete: boolean;
  downloadSchedule?: DownloadScheduleSettings | null;
  powerStatus?: SystemPowerStatusView | null;
  onChangeAfterQueueAction?: (action: AfterQueueAction) => Promise<void>;
  onToggleSoundOnQueueComplete: (enabled: boolean) => void;
  onOpenDownloadFolder?: (item: DownloadView) => Promise<void>;
  onInstallLocalTorrent?: () => Promise<void> | void;
  onClose: () => void;
  onPauseDownload: (downloadId: string) => Promise<void>;
  onResumeDownload: (downloadId: string) => Promise<void>;
  onCancelDownload: (downloadId: string) => Promise<void>;
  onTogglePauseWhilePlaying: (enabled: boolean) => Promise<void>;
}

export function DownloadsDrawer({
  open,
  downloads,
  speedHistory = [],
  settings,
  updater,
  lang = "en",
  soundOnQueueComplete,
  downloadSchedule = null,
  powerStatus = null,
  onChangeAfterQueueAction,
  onToggleSoundOnQueueComplete,
  onOpenDownloadFolder,
  onInstallLocalTorrent,
  onClose,
  onPauseDownload,
  onResumeDownload,
  onCancelDownload,
  onTogglePauseWhilePlaying
}: DownloadsDrawerProps) {
  const t = createTranslator(lang);

  const formatTransferState = (state: DownloadView["state"]): string => {
    switch (state) {
      case "downloading":
        return t("downloads.state.downloading");
      case "queued":
        return t("downloads.state.queued");
      case "verifying":
        return t("downloads.state.verifying");
      case "seeding":
        return t("downloads.state.seeding");
      case "paused":
        return t("downloads.state.paused");
      case "completed":
        return t("downloads.state.completed");
      case "error":
        return t("downloads.state.error");
    }
  };

  const networkStats = useMemo(() => {
    let currentDown = 0;
    let currentUp = 0;
    let remainingBytes = 0;
    for (const item of downloads) {
      if (
        item.state === "downloading" ||
        item.state === "queued" ||
        item.state === "verifying"
      ) {
        currentDown += Math.max(0, item.download_speed_bps);
        remainingBytes += Math.max(0, item.total_bytes - item.downloaded_bytes);
      }
      if (item.state === "downloading" || item.state === "seeding") {
        currentUp += Math.max(0, item.upload_speed_bps);
      }
    }
    const samples: SpeedSample[] =
      speedHistory.length >= 2
        ? speedHistory.slice(-60)
        : [
            { downBps: currentDown, upBps: currentUp },
            { downBps: currentDown, upBps: currentUp }
          ];
    let peakDown = currentDown;
    let peakMax = Math.max(1024, currentDown, currentUp);
    for (const sample of samples) {
      if (sample.downBps > peakDown) {
        peakDown = sample.downBps;
      }
      if (sample.downBps > peakMax) {
        peakMax = sample.downBps;
      }
      if (sample.upBps > peakMax) {
        peakMax = sample.upBps;
      }
    }
    const etaSeconds =
      remainingBytes > 0 && currentDown > 0 ? remainingBytes / currentDown : null;

    const width = 340;
    const height = 74;
    const padY = 6;
    const usableH = height - padY * 2;
    const count = Math.max(2, samples.length);
    const stepX = width / (count - 1);

    const downPoints = samples.map((sample, idx) => {
      const x = Number((idx * stepX).toFixed(1));
      const y = Number(
        (height - padY - (sample.downBps / peakMax) * usableH).toFixed(1)
      );
      return `${x},${y}`;
    });
    const upPoints = samples.map((sample, idx) => {
      const x = Number((idx * stepX).toFixed(1));
      const y = Number(
        (height - padY - (sample.upBps / peakMax) * usableH).toFixed(1)
      );
      return `${x},${y}`;
    });
    const downArea = `0,${height} ${downPoints.join(" ")} ${width},${height}`;

    return {
      currentDown,
      currentUp,
      peakDown,
      etaSeconds,
      downLine: downPoints.join(" "),
      upLine: upPoints.join(" "),
      downArea,
      width,
      height
    };
  }, [downloads, speedHistory]);

  if (!open) {
    return null;
  }

  const hasActiveDownloads = downloads.some(
    (item) =>
      item.state === "downloading" ||
      item.state === "queued" ||
      item.state === "verifying"
  );
  const batteryPauseActive = Boolean(
    powerStatus?.on_battery && downloadSchedule?.pause_on_battery
  );
  const scheduleActiveNow = Boolean(powerStatus?.schedule_active_now);
  const activeAfterAction: AfterQueueAction =
    downloadSchedule?.after_queue_action ??
    powerStatus?.after_queue_action ??
    "none";

  return (
    <div className="ps-drawer-backdrop" onClick={onClose}>
      <aside
        className="ps-drawer"
        onClick={(event) => event.stopPropagation()}
        role="dialog"
        aria-modal="true"
        aria-label={t("downloads.title")}
      >
        <div className="ps-drawer-header">
          <h2 className="ps-modal-title">{t("downloads.title")}</h2>
          <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
            {onInstallLocalTorrent && (
              <button
                type="button"
                className="ps-btn ps-btn-sm"
                onClick={() => {
                  onInstallLocalTorrent();
                }}
                title={t("torrent.installBtn")}
              >
                <FileDown size={13} />
                <span>{t("torrent.installBtn")}</span>
              </button>
            )}
            <button
              type="button"
              className="ps-icon-btn"
              onClick={onClose}
              aria-label={t("common.close")}
            >
              <X size={17} />
            </button>
          </div>
        </div>

        <div className="ps-drawer-body">
          <div className="ps-net-graph-card" aria-label={t("downloads.title")}>
            <div className="ps-net-graph-metrics">
              <div className="ps-net-metric">
                <span className="ps-net-metric-label">
                  <span className="ps-net-swatch down" aria-hidden="true" />
                  <span>{t("downloads.download")}</span>
                </span>
                <span className="ps-net-metric-val">
                  {formatSpeed(networkStats.currentDown)}
                </span>
              </div>
              <div className="ps-net-metric">
                <span className="ps-net-metric-label">
                  <span className="ps-net-swatch up" aria-hidden="true" />
                  <span>{t("downloads.upload")}</span>
                </span>
                <span className="ps-net-metric-val">
                  {formatSpeed(networkStats.currentUp)}
                </span>
              </div>
            </div>

            <svg
              className="ps-net-graph-svg"
              viewBox={`0 0 ${networkStats.width} ${networkStats.height}`}
              preserveAspectRatio="none"
              aria-hidden="true"
            >
              <defs>
                <linearGradient id="psNetDownFill" x1="0" y1="0" x2="0" y2="1">
                  <stop offset="0%" stopColor="#ffffff" stopOpacity="0.22" />
                  <stop offset="100%" stopColor="#ffffff" stopOpacity="0" />
                </linearGradient>
              </defs>
              <line
                x1="0"
                y1={Math.round(networkStats.height * 0.33)}
                x2={networkStats.width}
                y2={Math.round(networkStats.height * 0.33)}
                stroke="rgba(255,255,255,0.06)"
                strokeWidth="1"
              />
              <line
                x1="0"
                y1={Math.round(networkStats.height * 0.66)}
                x2={networkStats.width}
                y2={Math.round(networkStats.height * 0.66)}
                stroke="rgba(255,255,255,0.06)"
                strokeWidth="1"
              />
              <polygon points={networkStats.downArea} fill="url(#psNetDownFill)" />
              <polyline
                points={networkStats.upLine}
                fill="none"
                stroke="rgba(255,255,255,0.44)"
                strokeWidth="1.4"
                strokeLinejoin="round"
                strokeLinecap="round"
              />
              <polyline
                points={networkStats.downLine}
                fill="none"
                stroke="#ffffff"
                strokeWidth="1.8"
                strokeLinejoin="round"
                strokeLinecap="round"
              />
            </svg>

            <div className="ps-net-graph-foot">
              <span>
                {t("downloads.peak")}: {formatSpeed(networkStats.peakDown)}
              </span>
              <span>
                {t("downloads.eta")}:{" "}
                {networkStats.etaSeconds !== null
                  ? formatEtaSeconds(networkStats.etaSeconds)
                  : t("downloads.idle")}
              </span>
            </div>
          </div>

          {(updater.status === "available" || updater.status === "downloading") && (
            <div className="ps-surface-block" style={{ display: "flex", flexDirection: "column", gap: 10 }}>
              <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 10 }}>
                <div>
                  <div style={{ fontSize: 14.5, fontWeight: 500 }}>
                    Peerdeck v{updater.availableVersion ?? ""}
                  </div>
                  <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                    {updater.status === "downloading"
                      ? `${t("downloads.installingUpdate")} ${updater.progressPercent ?? 0}%`
                      : t("downloads.appUpdateReady")}
                  </div>
                </div>
                {updater.status === "available" && (
                  <button
                    type="button"
                    className="ps-btn ps-btn-primary ps-btn-sm"
                    onClick={() => updater.installUpdate()}
                  >
                    <Download size={13} />
                    <span>{t("downloads.update")}</span>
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
              {t("downloads.empty")}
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
                const isCompleted =
                  item.state === "completed" ||
                  (item.state === "seeding" && item.progress_percent >= 100);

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
                        {isCompleted && onOpenDownloadFolder && (
                          <button
                            type="button"
                            className="ps-btn ps-btn-ghost ps-btn-sm"
                            style={{ height: 32, padding: "0 10px", fontSize: 12 }}
                            onClick={() => {
                              onOpenDownloadFolder(item).catch(() => {});
                            }}
                            title={t("common.openFolder")}
                          >
                            <FolderOpen size={13} />
                            <span>{t("common.openFolder")}</span>
                          </button>
                        )}
                        {isPaused ? (
                          <button
                            type="button"
                            className="ps-icon-btn"
                            style={{ width: 32, height: 32 }}
                            onClick={() => onResumeDownload(item.download_id)}
                            aria-label={`${t("menu.resumeDownload")} ${item.title}`}
                            title={t("menu.resumeDownload")}
                          >
                            <Play size={14} />
                          </button>
                        ) : canPause ? (
                          <button
                            type="button"
                            className="ps-icon-btn"
                            style={{ width: 32, height: 32 }}
                            onClick={() => onPauseDownload(item.download_id)}
                            aria-label={`${t("menu.pauseDownload")} ${item.title}`}
                            title={t("menu.pauseDownload")}
                          >
                            <Pause size={14} />
                          </button>
                        ) : null}
                        <button
                          type="button"
                          className="ps-icon-btn"
                          style={{ width: 32, height: 32 }}
                          onClick={() => onCancelDownload(item.download_id)}
                          aria-label={`${t("common.cancel")} ${item.title}`}
                          title={t("common.cancel")}
                        >
                          <X size={14} />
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

        <div
          className="ps-drawer-footer"
          style={{ display: "flex", flexDirection: "column", gap: 12 }}
        >
          {(batteryPauseActive || scheduleActiveNow) && (
            <div className="ps-drawer-power-pills">
              {batteryPauseActive && (
                <span className="ps-power-status-pill active">
                  <Battery size={12} />
                  <span>{t("scheduler.batteryPauseActive")}</span>
                </span>
              )}
              {scheduleActiveNow && (
                <span className="ps-power-status-pill active">
                  <Clock size={12} />
                  <span>{t("scheduler.scheduleActiveNow")}</span>
                </span>
              )}
            </div>
          )}

          {hasActiveDownloads && onChangeAfterQueueAction && (
            <div className="ps-drawer-after-strip">
              <span className="ps-drawer-after-label">
                <Power size={13} strokeWidth={1.8} />
                <span>{t("scheduler.afterQueueShort")}</span>
              </span>
              <div className="ps-drawer-after-pills">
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
                    className={`ps-drawer-after-pill ${
                      activeAfterAction === opt.id ? "active" : ""
                    }`}
                    onClick={() => {
                      onChangeAfterQueueAction(opt.id).catch(() => {});
                    }}
                  >
                    {opt.label}
                  </button>
                ))}
              </div>
            </div>
          )}

          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12 }}>
            <span style={{ fontSize: 13.5, color: "var(--ps-text-secondary)" }}>
              {t("downloads.pauseWhilePlaying")}
            </span>
            <button
              type="button"
              className={`ps-switch ${settings.pause_downloads_while_playing ? "on" : ""}`}
              onClick={() =>
                onTogglePauseWhilePlaying(!settings.pause_downloads_while_playing)
              }
              aria-label={t("downloads.pauseWhilePlaying")}
            />
          </div>

          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12 }}>
            <span style={{ fontSize: 13.5, color: "var(--ps-text-secondary)" }}>
              {t("downloads.soundOnComplete")}
            </span>
            <button
              type="button"
              className={`ps-switch ${soundOnQueueComplete ? "on" : ""}`}
              onClick={() => onToggleSoundOnQueueComplete(!soundOnQueueComplete)}
              aria-label={t("downloads.soundOnComplete")}
            />
          </div>
        </div>
      </aside>
    </div>
  );
}
