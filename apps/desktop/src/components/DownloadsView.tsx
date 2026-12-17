import { useMemo, useState } from "react";
import {
  AlertCircle,
  ArrowDown,
  ArrowUp,
  Download,
  Pause,
  Play,
  Radio,
  Users,
  X
} from "lucide-react";
import type { DownloadState, DownloadView } from "../types/opendepot";
import { formatBytes, formatSpeed } from "../utils/format";

interface DownloadsViewProps {
  downloads: DownloadView[];
  onPause: (downloadId: string) => Promise<void>;
  onResume: (downloadId: string) => Promise<void>;
  onCancel: (downloadId: string) => Promise<void>;
}

const STATE_LABELS: Record<DownloadState, string> = {
  queued: "Queued",
  downloading: "Downloading",
  verifying: "Verifying BLAKE3",
  seeding: "Seeding",
  paused: "Paused",
  completed: "Completed",
  error: "Error"
};

export function DownloadsView({
  downloads,
  onPause,
  onResume,
  onCancel
}: DownloadsViewProps) {
  const [busyId, setBusyId] = useState<string | null>(null);

  const summary = useMemo(() => {
    let downSpeed = 0;
    let upSpeed = 0;
    let activeCount = 0;
    let seedingCount = 0;
    for (const item of downloads) {
      downSpeed += item.download_speed_bps;
      upSpeed += item.upload_speed_bps;
      if (
        item.state === "downloading" ||
        item.state === "queued" ||
        item.state === "verifying"
      ) {
        activeCount += 1;
      }
      if (item.state === "seeding") {
        seedingCount += 1;
      }
    }
    return { downSpeed, upSpeed, activeCount, seedingCount };
  }, [downloads]);

  const runAction = async (id: string, fn: () => Promise<void>) => {
    setBusyId(id);
    try {
      await fn();
    } finally {
      setBusyId(null);
    }
  };

  return (
    <section className="view-container">
      <div className="view-header">
        <div>
          <h1 className="view-title">Downloads & Seeding</h1>
          <p className="view-subtitle">
            BitTorrent v2 hybrid swarm and HTTPS WebSeed transfer queue
          </p>
        </div>
      </div>

      <div className="stats-strip tabular">
        <div className="stat-card">
          <span className="stat-label">Download Rate</span>
          <span className="stat-value" style={{ color: "#38bdf8" }}>
            {formatSpeed(summary.downSpeed)}
          </span>
        </div>
        <div className="stat-card">
          <span className="stat-label">Upload Rate</span>
          <span className="stat-value" style={{ color: "#10b981" }}>
            {formatSpeed(summary.upSpeed)}
          </span>
        </div>
        <div className="stat-card">
          <span className="stat-label">Active Transfers</span>
          <span className="stat-value">{summary.activeCount}</span>
        </div>
        <div className="stat-card">
          <span className="stat-label">Active Seeds</span>
          <span className="stat-value">{summary.seedingCount}</span>
        </div>
      </div>

      <div className="scroll-region">
        {downloads.length === 0 ? (
          <div className="empty-state">
            <Download size={32} color="#64748b" />
            <strong>No active downloads or seeds</strong>
            <span>Start an installation from Discover to monitor peer transfer speed here.</span>
          </div>
        ) : (
          <div className="stack-list">
            {downloads.map((item) => {
              const progress = Math.max(0, Math.min(100, item.progress_percent));
              const isPaused = item.state === "paused";
              const isError = item.state === "error";
              const isSeeding = item.state === "seeding";
              const fillClass = isSeeding || item.state === "completed"
                ? "emerald"
                : isError
                  ? "crimson"
                  : isPaused || item.state === "verifying"
                    ? "amber"
                    : "";

              return (
                <article key={item.download_id} className="download-card">
                  <div className="download-head">
                    <div style={{ display: "flex", alignItems: "center", gap: "10px", flexWrap: "wrap" }}>
                      <strong style={{ fontSize: "15.5px" }}>{item.title}</strong>
                      <span className="game-version tabular">v{item.version}</span>
                      <span className={`state-pill state-${item.state}`}>
                        {isSeeding && <Radio size={11} />}
                        <span>{STATE_LABELS[item.state]}</span>
                      </span>
                    </div>

                    <div style={{ display: "flex", alignItems: "center", gap: "8px" }}>
                      {isPaused || isError ? (
                        <button
                          type="button"
                          className="btn btn-sm btn-primary"
                          onClick={() =>
                            runAction(item.download_id, () => onResume(item.download_id))
                          }
                          disabled={busyId === item.download_id}
                        >
                          <Play size={13} />
                          <span>Resume</span>
                        </button>
                      ) : (
                        <button
                          type="button"
                          className="btn btn-sm"
                          onClick={() =>
                            runAction(item.download_id, () => onPause(item.download_id))
                          }
                          disabled={busyId === item.download_id || item.state === "completed"}
                        >
                          <Pause size={13} />
                          <span>Pause</span>
                        </button>
                      )}

                      <button
                        type="button"
                        className="btn btn-sm btn-danger"
                        onClick={() =>
                          runAction(item.download_id, () => onCancel(item.download_id))
                        }
                        disabled={busyId === item.download_id}
                      >
                        <X size={13} />
                        <span>{isSeeding ? "Stop" : "Cancel"}</span>
                      </button>
                    </div>
                  </div>

                  <div className="quorum-meter">
                    <div className="quorum-meter-labels tabular">
                      <span>
                        {formatBytes(item.downloaded_bytes)} of {formatBytes(item.total_bytes)}
                      </span>
                      <strong>{progress.toFixed(1)}%</strong>
                    </div>
                    <div className="progress-track">
                      <div
                        className={`progress-fill ${fillClass}`}
                        style={{ width: `${progress}%` }}
                      />
                    </div>
                  </div>

                  <div className="download-metrics tabular">
                    <span className="metric-chip">
                      <ArrowDown size={14} color="#38bdf8" />
                      <span>{formatSpeed(item.download_speed_bps)}</span>
                    </span>
                    <span className="metric-chip">
                      <ArrowUp size={14} color="#10b981" />
                      <span>{formatSpeed(item.upload_speed_bps)}</span>
                    </span>
                    <span className="metric-chip">
                      <Users size={14} color="#94a3b8" />
                      <span>{item.peers} peers</span>
                    </span>
                    {isSeeding && (
                      <span style={{ color: "#6ee7b7", fontWeight: 500 }}>
                        Helping preserve availability in the swarm
                      </span>
                    )}
                  </div>

                  {item.error_message && (
                    <div className="alert-banner alert-danger" style={{ padding: "10px 12px" }}>
                      <AlertCircle size={16} style={{ flexShrink: 0 }} />
                      <span>{item.error_message}</span>
                    </div>
                  )}
                </article>
              );
            })}
          </div>
        )}
      </div>
    </section>
  );
}
