import { useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowDown,
  ArrowLeftRight,
  ArrowUp,
  ArrowUpToLine,
  Battery,
  Clock,
  Download,
  FileDown,
  FolderOpen,
  Loader2,
  Pause,
  Play,
  Power,
  RotateCcw,
  X
} from "lucide-react";
import * as api from "../api/client";
import type { UpdaterController } from "../hooks/useUpdater";
import type {
  AfterQueueAction,
  AppSettings,
  DownloadScheduleSettings,
  DownloadView,
  StoreReleaseOptionView,
  SystemPowerStatusView
} from "../types/opendepot";
import {
  formatBytes,
  formatCountLabel,
  formatEta,
  formatEtaSeconds,
  formatSpeed
} from "../utils/format";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import {
  classifyReleaseDelivery,
  type ReleaseDeliveryKind
} from "../utils/releaseRanker";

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
  onPauseAllDownloads?: () => Promise<void>;
  onResumeAllDownloads?: () => Promise<void>;
  onMoveInQueue?: (downloadId: string, direction: "up" | "down") => Promise<void>;
  onSetDownloadPriority?: (
    downloadId: string,
    priority: "high" | "normal"
  ) => Promise<void>;
  onSwitchDownloadMirror?: (
    downloadId: string,
    newUri: string,
    newSourceId: string,
    newSourceName: string
  ) => Promise<void>;
  onTogglePauseWhilePlaying: (enabled: boolean) => Promise<void>;
  onNotify?: (tone: "info" | "success" | "error", message: string) => void;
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
  onPauseAllDownloads,
  onResumeAllDownloads,
  onMoveInQueue,
  onSetDownloadPriority,
  onSwitchDownloadMirror,
  onTogglePauseWhilePlaying,
  onNotify
}: DownloadsDrawerProps) {
  const t = createTranslator(lang);
  const [priorityBusyId, setPriorityBusyId] = useState<string | null>(null);
  const [reorderBusyId, setReorderBusyId] = useState<string | null>(null);
  const [batchBusy, setBatchBusy] = useState<"pause" | "resume" | null>(null);
  const [expandedMirrorId, setExpandedMirrorId] = useState<string | null>(null);
  const [loadingMirrorsId, setLoadingMirrorsId] = useState<string | null>(null);
  const [mirrorsByDownloadId, setMirrorsByDownloadId] = useState<
    Record<string, StoreReleaseOptionView[]>
  >({});
  const [switchingMirrorKey, setSwitchingMirrorKey] = useState<string | null>(
    null
  );
  const emaSpeedRef = useRef<Record<string, number>>({});

  const smoothedSpeedById = useMemo(() => {
    const next: Record<string, number> = {};
    for (const item of downloads) {
      if (item.state === "downloading") {
        const current = Math.max(0, item.download_speed_bps);
        const prev = emaSpeedRef.current[item.download_id];
        if (current > 0) {
          next[item.download_id] =
            prev !== undefined && prev > 0 ? prev * 0.65 + current * 0.35 : current;
        } else {
          next[item.download_id] = 0;
        }
      }
    }
    return next;
  }, [downloads]);

  useEffect(() => {
    const pruned: Record<string, number> = {};
    for (const item of downloads) {
      if (item.state === "downloading") {
        const val = smoothedSpeedById[item.download_id];
        if (val !== undefined && val > 0) {
          pruned[item.download_id] = val;
        }
      }
    }
    emaSpeedRef.current = pruned;
  }, [downloads, smoothedSpeedById]);

  const queueBoundsById = useMemo(() => {
    const buckets: Record<string, string[]> = {
      activeHigh: [],
      activeNormal: [],
      pausedHigh: [],
      pausedNormal: []
    };
    for (const item of downloads) {
      const isHigh = (item.priority ?? 0) > 0;
      if (item.state === "downloading" || item.state === "queued") {
        buckets[isHigh ? "activeHigh" : "activeNormal"].push(item.download_id);
      } else if (item.state === "paused") {
        buckets[isHigh ? "pausedHigh" : "pausedNormal"].push(item.download_id);
      }
    }
    const map: Record<string, { show: boolean; canUp: boolean; canDown: boolean }> = {};
    for (const ids of Object.values(buckets)) {
      if (ids.length < 2) {
        continue;
      }
      ids.forEach((id, idx) => {
        map[id] = {
          show: true,
          canUp: idx > 0,
          canDown: idx < ids.length - 1
        };
      });
    }
    return map;
  }, [downloads]);

  useEffect(() => {
    if (!open) {
      setExpandedMirrorId(null);
      setLoadingMirrorsId(null);
      setSwitchingMirrorKey(null);
    }
  }, [open]);

  const formatProtocolLabel = (
    protocol: StoreReleaseOptionView["protocol"]
  ): string => {
    switch (protocol) {
      case "peerdeck_swarm":
        return t("sheet.protocol.swarm");
      case "magnet":
        return t("sheet.protocol.magnet");
      case "http":
        return t("sheet.protocol.http");
    }
  };

  const formatDeliveryLabel = (kind: ReleaseDeliveryKind): string => {
    switch (kind) {
      case "instant":
        return t("delivery.instant");
      case "archive":
        return t("delivery.archive");
      case "installer":
        return t("delivery.installer");
    }
  };

  const deliveryRank = (kind: ReleaseDeliveryKind): number => {
    switch (kind) {
      case "instant":
        return 0;
      case "archive":
        return 1;
      case "installer":
        return 2;
    }
  };

  const handlePauseAll = async () => {
    if (batchBusy !== null) {
      return;
    }
    setBatchBusy("pause");
    try {
      if (onPauseAllDownloads) {
        await onPauseAllDownloads();
      } else {
        await api.pauseAllDownloads();
      }
    } catch (error) {
      onNotify?.(
        "error",
        error instanceof Error ? error.message : "Unable to pause downloads."
      );
    } finally {
      setBatchBusy(null);
    }
  };

  const handleResumeAll = async () => {
    if (batchBusy !== null) {
      return;
    }
    setBatchBusy("resume");
    try {
      if (onResumeAllDownloads) {
        await onResumeAllDownloads();
      } else {
        await api.resumeAllDownloads();
      }
    } catch (error) {
      onNotify?.(
        "error",
        error instanceof Error ? error.message : "Unable to resume downloads."
      );
    } finally {
      setBatchBusy(null);
    }
  };

  const handleMoveInQueue = async (
    downloadId: string,
    direction: "up" | "down"
  ) => {
    if (reorderBusyId === downloadId) {
      return;
    }
    setReorderBusyId(downloadId);
    try {
      if (onMoveInQueue) {
        await onMoveInQueue(downloadId, direction);
      } else {
        await api.moveDownloadInQueue(downloadId, direction);
      }
    } catch (error) {
      onNotify?.(
        "error",
        error instanceof Error ? error.message : "Unable to reorder queue."
      );
    } finally {
      setReorderBusyId(null);
    }
  };

  const handleTogglePriority = async (item: DownloadView) => {
    if (priorityBusyId === item.download_id) {
      return;
    }
    const nextPriority: "high" | "normal" =
      (item.priority ?? 0) > 0 ? "normal" : "high";
    setPriorityBusyId(item.download_id);
    try {
      if (onSetDownloadPriority) {
        await onSetDownloadPriority(item.download_id, nextPriority);
      } else {
        await api.setDownloadPriority(item.download_id, nextPriority);
      }
    } catch (error) {
      onNotify?.(
        "error",
        error instanceof Error
          ? error.message
          : "Unable to update download priority."
      );
    } finally {
      setPriorityBusyId(null);
    }
  };

  const handleToggleMirrors = async (item: DownloadView) => {
    if (expandedMirrorId === item.download_id) {
      setExpandedMirrorId(null);
      return;
    }
    setExpandedMirrorId(item.download_id);
    setLoadingMirrorsId(item.download_id);
    try {
      const mirrors = await api.getAlternativeMirrors(item.download_id);
      const sortedMirrors = [...mirrors].sort((a, b) => {
        const diff =
          deliveryRank(classifyReleaseDelivery(a)) -
          deliveryRank(classifyReleaseDelivery(b));
        if (diff !== 0) {
          return diff;
        }
        return a.source_name.localeCompare(b.source_name);
      });
      setMirrorsByDownloadId((prev) => ({
        ...prev,
        [item.download_id]: sortedMirrors
      }));
    } catch (error) {
      setMirrorsByDownloadId((prev) => ({
        ...prev,
        [item.download_id]: []
      }));
      onNotify?.(
        "error",
        error instanceof Error
          ? error.message
          : "Unable to load alternative mirrors."
      );
    } finally {
      setLoadingMirrorsId((prev) => (prev === item.download_id ? null : prev));
    }
  };

  const handleSelectMirror = async (
    item: DownloadView,
    mirror: StoreReleaseOptionView
  ) => {
    if (!mirror.uri) {
      return;
    }
    const key = `${item.download_id}::${mirror.option_id}`;
    if (switchingMirrorKey === key) {
      return;
    }
    setSwitchingMirrorKey(key);
    try {
      if (onSwitchDownloadMirror) {
        await onSwitchDownloadMirror(
          item.download_id,
          mirror.uri,
          mirror.source_id,
          mirror.source_name
        );
      } else {
        await api.switchDownloadMirror(
          item.download_id,
          mirror.uri,
          mirror.source_id,
          mirror.source_name
        );
        onNotify?.(
          "success",
          `${t("downloads.switchedMirror")}: ${mirror.source_name}`
        );
      }
      setExpandedMirrorId(null);
      setMirrorsByDownloadId((prev) => {
        const next = { ...prev };
        delete next[item.download_id];
        return next;
      });
    } catch (error) {
      onNotify?.(
        "error",
        error instanceof Error
          ? error.message
          : "Unable to switch download mirror."
      );
    } finally {
      setSwitchingMirrorKey(null);
    }
  };

  const formatTransferState = (state: DownloadView["state"]): string => {
    switch (state) {
      case "downloading":
        return t("downloads.state.downloading");
      case "queued":
        return t("downloads.state.queued");
      case "verifying":
        return t("downloads.state.verifying");
      case "installing":
        return t("downloads.state.installing");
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
      item.state === "verifying" ||
      item.state === "installing"
  );
  const hasPausable = downloads.some(
    (item) => item.state === "downloading" || item.state === "queued"
  );
  const hasResumable = downloads.some((item) => item.state === "paused");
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

        {(hasPausable || hasResumable) && (
          <div className="ps-dl-batch-actions" role="toolbar" aria-label={t("downloads.title")}>
            {hasPausable && (
              <button
                type="button"
                className="ps-btn ps-btn-ghost ps-btn-sm"
                disabled={batchBusy !== null}
                onClick={() => {
                  handlePauseAll().catch(() => {});
                }}
              >
                <Pause size={12} />
                <span>{t("downloads.pauseAll")}</span>
              </button>
            )}
            {hasResumable && (
              <button
                type="button"
                className="ps-btn ps-btn-ghost ps-btn-sm"
                disabled={batchBusy !== null}
                onClick={() => {
                  handleResumeAll().catch(() => {});
                }}
              >
                <Play size={12} />
                <span>{t("downloads.resumeAll")}</span>
              </button>
            )}
          </div>
        )}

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
                  ? formatEtaSeconds(networkStats.etaSeconds, lang)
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
                const isInstalling = item.state === "installing";
                const isError = item.state === "error";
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
                const canPrioritize =
                  item.state === "downloading" ||
                  item.state === "queued" ||
                  item.state === "verifying" ||
                  item.state === "paused";
                const isHighPriority = (item.priority ?? 0) > 0;
                const isStalledOrError =
                  isError ||
                  (isDownloading && item.download_speed_bps === 0);
                const canSwitchMirror =
                  isError ||
                  item.state === "downloading" ||
                  item.state === "queued" ||
                  item.state === "paused";
                const isMirrorExpanded = expandedMirrorId === item.download_id;
                const isLoadingMirrors = loadingMirrorsId === item.download_id;
                const mirrorOptions = mirrorsByDownloadId[item.download_id] ?? [];
                const queueBounds = queueBoundsById[item.download_id];
                const showQueueOrder = Boolean(queueBounds?.show);
                const canMoveUp = Boolean(queueBounds?.canUp);
                const canMoveDown = Boolean(queueBounds?.canDown);
                const remainingBytes = Math.max(
                  0,
                  item.total_bytes - item.downloaded_bytes
                );
                const smoothedSpeed =
                  smoothedSpeedById[item.download_id] ?? item.download_speed_bps;
                const itemEta =
                  item.state === "downloading"
                    ? formatEta(remainingBytes, smoothedSpeed, lang)
                    : null;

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
                        <div className="ps-dl-title-row">
                          <span className="ps-dl-title-text">{item.title}</span>
                          {isHighPriority && (
                            <span className="ps-dl-priority-badge">
                              {t("downloads.highPriority")}
                            </span>
                          )}
                        </div>
                        <div
                          className="ps-dl-status-line"
                          style={{
                            color: isInstalling
                              ? "var(--ps-white)"
                              : "var(--ps-text-secondary)"
                          }}
                        >
                          {isInstalling && (
                            <Loader2 size={12} className="ps-spin" aria-hidden="true" />
                          )}
                          <span>
                            {formatTransferState(item.state)}
                            {isDownloading && item.download_speed_bps > 0
                              ? `, ${formatSpeed(item.download_speed_bps)}`
                              : item.state === "seeding" && item.upload_speed_bps > 0
                              ? `, ${formatSpeed(item.upload_speed_bps)}`
                              : ""}
                          </span>
                          {isDownloading && item.peers > 0 && (
                            <span className="ps-dl-peers">
                              {formatCountLabel(
                                item.peers,
                                lang,
                                "peer",
                                "peers",
                                "пир",
                                "пира",
                                "пиров"
                              )}
                            </span>
                          )}
                          {itemEta && <span className="ps-dl-eta">{itemEta}</span>}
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
                        {showQueueOrder && (
                          <div className="ps-dl-queue-order">
                            <button
                              type="button"
                              className="ps-icon-btn ps-dl-order-btn"
                              disabled={!canMoveUp || reorderBusyId === item.download_id}
                              onClick={() => {
                                handleMoveInQueue(item.download_id, "up").catch(() => {});
                              }}
                              aria-label={`${t("downloads.moveUp")} ${item.title}`}
                              title={t("downloads.moveUp")}
                            >
                              <ArrowUp size={13} />
                            </button>
                            <button
                              type="button"
                              className="ps-icon-btn ps-dl-order-btn"
                              disabled={!canMoveDown || reorderBusyId === item.download_id}
                              onClick={() => {
                                handleMoveInQueue(item.download_id, "down").catch(() => {});
                              }}
                              aria-label={`${t("downloads.moveDown")} ${item.title}`}
                              title={t("downloads.moveDown")}
                            >
                              <ArrowDown size={13} />
                            </button>
                          </div>
                        )}
                        {canPrioritize && (
                          <button
                            type="button"
                            className={`ps-icon-btn ps-dl-priority-btn ${isHighPriority ? "active" : ""}`}
                            style={{ width: 32, height: 32 }}
                            disabled={priorityBusyId === item.download_id}
                            onClick={() => {
                              handleTogglePriority(item).catch(() => {});
                            }}
                            aria-pressed={isHighPriority}
                            aria-label={
                              isHighPriority
                                ? `${t("downloads.normalPriority")} ${item.title}`
                                : `${t("downloads.moveToTop")} ${item.title}`
                            }
                            title={
                              isHighPriority
                                ? t("downloads.normalPriority")
                                : t("downloads.moveToTop")
                            }
                          >
                            <ArrowUpToLine size={14} />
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
                        {!isError && !isInstalling && (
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
                        )}
                      </div>
                    </div>

                    <div className="ps-progress-track">
                      <div
                        className={`ps-progress-fill ${
                          isInstalling ? "ps-progress-installing" : ""
                        }`}
                        style={{
                          width: isInstalling
                            ? "100%"
                            : `${Math.min(100, Math.max(0, item.progress_percent))}%`
                        }}
                      />
                    </div>

                    <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center", gap: 8, fontSize: 12, color: "var(--ps-text-muted)" }}>
                      <span>
                        {isInstalling
                          ? t("downloads.finalizingInstall")
                          : `${formatBytes(item.downloaded_bytes)} / ${formatBytes(item.total_bytes)}`}
                      </span>
                      <span>
                        {isInstalling
                          ? t("downloads.state.installing")
                          : `${Math.round(item.progress_percent)}%`}
                      </span>
                    </div>

                    {item.error_message && (
                      <div style={{ fontSize: 12, color: "var(--ps-danger-text)" }}>
                        {item.error_message}
                      </div>
                    )}

                    {canSwitchMirror && (
                      <div className="ps-dl-mirror-bar">
                        <button
                          type="button"
                          className={`ps-dl-mirror-btn ${
                            isStalledOrError ? "prominent" : ""
                          } ${isMirrorExpanded ? "active" : ""}`}
                          aria-expanded={isMirrorExpanded}
                          onClick={() => {
                            handleToggleMirrors(item).catch(() => {});
                          }}
                        >
                          <ArrowLeftRight size={12} strokeWidth={1.9} />
                          <span>
                            {isMirrorExpanded
                              ? t("downloads.hideMirrors")
                              : t("downloads.switchMirror")}
                          </span>
                        </button>
                        {isError && (
                          <>
                            <button
                              type="button"
                              className="ps-dl-mirror-btn"
                              onClick={() => {
                                onResumeDownload(item.download_id).catch(() => {});
                              }}
                            >
                              <RotateCcw size={12} strokeWidth={1.9} />
                              <span>{t("downloads.retry")}</span>
                            </button>
                            <button
                              type="button"
                              className="ps-dl-mirror-btn"
                              onClick={() => {
                                onCancelDownload(item.download_id).catch(() => {});
                              }}
                            >
                              <X size={12} strokeWidth={1.9} />
                              <span>{t("downloads.remove")}</span>
                            </button>
                          </>
                        )}
                      </div>
                    )}

                    {isMirrorExpanded && (
                      <div className="ps-dl-mirror-panel">
                        {isLoadingMirrors ? (
                          <div className="ps-dl-mirror-empty">
                            {t("downloads.loadingMirrors")}
                          </div>
                        ) : mirrorOptions.length === 0 ? (
                          <div className="ps-dl-mirror-empty">
                            {t("downloads.noAlternativeMirrors")}
                          </div>
                        ) : (
                          <div className="ps-dl-mirror-list">
                            {mirrorOptions.map((mirror) => {
                              const rowKey = `${item.download_id}::${mirror.option_id}`;
                              const isSwitching = switchingMirrorKey === rowKey;
                              const deliveryKind = classifyReleaseDelivery(mirror);
                              const sizeLabel =
                                mirror.file_size_text ||
                                (mirror.file_size_bytes > 0
                                  ? formatBytes(mirror.file_size_bytes)
                                  : "");
                              return (
                                <div key={mirror.option_id} className="ps-dl-mirror-row">
                                  <div className="ps-dl-mirror-info">
                                    <div className="ps-dl-mirror-source">
                                      <span>{mirror.source_name}</span>
                                      <span
                                        className={`ps-delivery-badge ${deliveryKind}`}
                                      >
                                        {formatDeliveryLabel(deliveryKind)}
                                      </span>
                                    </div>
                                    <div className="ps-dl-mirror-meta">
                                      <span className="ps-dl-mirror-proto">
                                        {formatProtocolLabel(mirror.protocol)}
                                      </span>
                                      {sizeLabel && (
                                        <span className="ps-dl-mirror-size">
                                          {sizeLabel}
                                        </span>
                                      )}
                                    </div>
                                  </div>
                                  <button
                                    type="button"
                                    className="ps-btn ps-btn-primary ps-btn-sm ps-dl-mirror-switch-btn"
                                    disabled={isSwitching || !mirror.uri}
                                    onClick={() => {
                                      handleSelectMirror(item, mirror).catch(() => {});
                                    }}
                                  >
                                    {isSwitching
                                      ? t("downloads.switchingBtn")
                                      : t("downloads.switchBtn")}
                                  </button>
                                </div>
                              );
                            })}
                          </div>
                        )}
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
