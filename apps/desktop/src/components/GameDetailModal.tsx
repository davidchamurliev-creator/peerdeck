import { useEffect, useState } from "react";
import {
  AlertTriangle,
  Calendar,
  Check,
  CheckCircle2,
  Copy,
  Download,
  FolderOpen,
  Globe,
  HardDrive,
  KeyRound,
  Play,
  ShieldAlert,
  ShieldCheck,
  Terminal,
  X
} from "lucide-react";
import type { DownloadView, GameDetailView } from "../types/opendepot";
import {
  formatBytes,
  formatDateOnly,
  formatDateTime,
  getCoverGradient,
  truncateKey
} from "../utils/format";
import { TrustBadge } from "./TrustBadge";

interface GameDetailModalProps {
  detail: GameDetailView | null;
  loading: boolean;
  activeDownload: DownloadView | undefined;
  onClose: () => void;
  onInstall: (sourceId: string, gameId: string) => Promise<void>;
  onLaunch: (sourceId: string, gameId: string) => Promise<void>;
  onOpenDownloads: () => void;
}

export function GameDetailModal({
  detail,
  loading,
  activeDownload,
  onClose,
  onInstall,
  onLaunch,
  onOpenDownloads
}: GameDetailModalProps) {
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        onClose();
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [onClose]);

  if (!detail && !loading) {
    return null;
  }

  const handleCopy = async (label: string, value: string) => {
    try {
      await navigator.clipboard.writeText(value);
      setCopiedKey(label);
      window.setTimeout(() => setCopiedKey(null), 1800);
    } catch {
      setCopiedKey(null);
    }
  };

  const handleAction = async () => {
    if (!detail) {
      return;
    }
    if (activeDownload && activeDownload.state !== "completed" && activeDownload.state !== "seeding") {
      onOpenDownloads();
      onClose();
      return;
    }
    setBusy(true);
    try {
      if (detail.installed) {
        await onLaunch(detail.source_id, detail.game_id);
      } else {
        await onInstall(detail.source_id, detail.game_id);
      }
    } finally {
      setBusy(false);
    }
  };

  const cover = detail ? getCoverGradient(detail.title) : null;
  const isRevoked = detail ? detail.revoked || detail.trust_status === "revoked" : false;
  const isHardBlocked =
    detail != null &&
    (isRevoked ||
      detail.trust_status === "invalid_signature" ||
      detail.trust_status === "rollback_detected");

  const quorumPercent =
    detail && detail.required_attestations > 0
      ? Math.min(
          100,
          Math.round((detail.valid_attestations / detail.required_attestations) * 100)
        )
      : 0;

  const quorumTone = isRevoked
    ? "crimson"
    : detail && detail.valid_attestations >= detail.required_attestations
      ? "emerald"
      : "amber";

  return (
    <div
      className="modal-backdrop"
      role="dialog"
      aria-modal="true"
      aria-label={detail ? detail.title : "Game Details"}
      onClick={(event) => {
        if (event.target === event.currentTarget) {
          onClose();
        }
      }}
    >
      <div className="modal-panel">
        {loading || !detail ? (
          <div className="empty-state" style={{ margin: "24px" }}>
            <strong>Loading game manifest and Trust Passport...</strong>
          </div>
        ) : (
          <>
            <div
              className="modal-hero"
              style={{
                background: cover
                  ? `${cover.background}`
                  : "var(--bg-surface)"
              }}
            >
              <div
                style={{
                  position: "absolute",
                  inset: 0,
                  background:
                    "linear-gradient(180deg, rgba(11, 15, 23, 0.45) 0%, rgba(18, 24, 38, 0.96) 100%)"
                }}
              />
              <button
                type="button"
                className="btn btn-icon btn-ghost modal-close-btn"
                onClick={onClose}
                aria-label="Close details"
              >
                <X size={18} />
              </button>

              <div className="modal-hero-content" style={{ paddingRight: "44px" }}>
                <div style={{ display: "flex", flexDirection: "column", gap: "10px", minWidth: 0 }}>
                  <div className="tag-row">
                    <TrustBadge status={detail.trust_status} />
                    <span className="tag">{detail.source_name}</span>
                    <span className="tag tabular">v{detail.version}</span>
                    <span className="tag">{detail.license}</span>
                  </div>

                  <h2 className="view-title" style={{ fontSize: "26px" }}>
                    {detail.title}
                  </h2>

                  <p className="view-subtitle" style={{ maxWidth: "600px", color: "#cbd5e1" }}>
                    {detail.summary}
                  </p>

                  <div className="tag-row">
                    {detail.genres.map((genre) => (
                      <span key={genre} className="tag">
                        {genre}
                      </span>
                    ))}
                  </div>
                </div>

                <div
                  style={{
                    display: "flex",
                    flexDirection: "column",
                    alignItems: "flex-end",
                    gap: "8px",
                    flexShrink: 0
                  }}
                >
                  {isHardBlocked ? (
                    <button type="button" className="btn btn-danger" disabled>
                      <ShieldAlert size={16} />
                      <span>Blocked by Trust Policy</span>
                    </button>
                  ) : activeDownload &&
                    activeDownload.state !== "completed" &&
                    activeDownload.state !== "seeding" ? (
                    <button
                      type="button"
                      className="btn btn-primary"
                      onClick={handleAction}
                    >
                      <Download size={16} />
                      <span className="tabular">
                        Downloading {Math.round(activeDownload.progress_percent)}%
                      </span>
                    </button>
                  ) : detail.installed ? (
                    <button
                      type="button"
                      className="btn btn-emerald"
                      onClick={handleAction}
                      disabled={busy}
                    >
                      <Play size={16} />
                      <span>{busy ? "Launching..." : "Launch Game"}</span>
                    </button>
                  ) : (
                    <button
                      type="button"
                      className="btn btn-primary"
                      onClick={handleAction}
                      disabled={busy}
                    >
                      <Download size={16} />
                      <span>
                        {busy
                          ? "Starting..."
                          : `Install (${formatBytes(detail.total_size_bytes)})`}
                      </span>
                    </button>
                  )}

                  <span
                    className="tabular"
                    style={{ fontSize: "12px", color: "var(--text-secondary)" }}
                  >
                    {detail.platform}
                  </span>
                </div>
              </div>
            </div>

            <div className="modal-body">
              {isRevoked && (
                <div className="alert-banner alert-danger">
                  <ShieldAlert size={20} style={{ flexShrink: 0, marginTop: "2px" }} />
                  <div>
                    <strong>Release Revoked by Curators</strong>
                    <div style={{ marginTop: "4px" }}>
                      {detail.revocation_reason ??
                        "This release has been revoked and cannot be installed or launched."}
                    </div>
                  </div>
                </div>
              )}

              {!isRevoked && detail.warnings.length > 0 && (
                <div className="alert-banner alert-warning">
                  <AlertTriangle size={20} style={{ flexShrink: 0, marginTop: "2px" }} />
                  <div style={{ display: "flex", flexDirection: "column", gap: "4px" }}>
                    <strong>Trust Advisory</strong>
                    {detail.warnings.map((warning) => (
                      <span key={warning}>{warning}</span>
                    ))}
                  </div>
                </div>
              )}

              <div className="detail-grid">
                <div className="panel-card">
                  <div className="panel-card-header">
                    <h3 className="panel-card-title">
                      <ShieldCheck size={17} color="#10b981" />
                      <span>Trust Passport</span>
                    </h3>
                    <span className="tabular" style={{ fontSize: "12px", color: "var(--text-secondary)" }}>
                      Quorum {detail.valid_attestations}/{detail.required_attestations}
                    </span>
                  </div>

                  <div className="quorum-meter">
                    <div className="quorum-meter-labels tabular">
                      <span>Curator Signatures Verified</span>
                      <strong>
                        {detail.valid_attestations} of {detail.required_attestations} required
                      </strong>
                    </div>
                    <div className="progress-track">
                      <div
                        className={`progress-fill ${quorumTone}`}
                        style={{ width: `${quorumPercent}%` }}
                      />
                    </div>
                  </div>

                  <div className="attestation-list">
                    {detail.attestations.length === 0 ? (
                      <div className="form-hint">
                        No curator attestations recorded for this release yet.
                      </div>
                    ) : (
                      detail.attestations.map((attestation) => (
                        <div key={attestation.key_id} className="attestation-item">
                          <div className="attestation-head">
                            <span className="curator-name">{attestation.curator_label}</span>
                            <span className="key-chip mono" title={attestation.key_id}>
                              <KeyRound
                                size={11}
                                style={{ verticalAlign: "-1px", marginRight: "4px" }}
                              />
                              {truncateKey(attestation.key_id, 14, 6)}
                            </span>
                          </div>

                          <div style={{ fontSize: "11.5px", color: "var(--text-muted)" }}>
                            Attested {formatDateTime(attestation.checked_at)}
                          </div>

                          <div className="check-list">
                            {attestation.checks.map((check) => (
                              <span key={check} className="check-pill">
                                <CheckCircle2 size={11} />
                                <span>{check}</span>
                              </span>
                            ))}
                          </div>

                          {attestation.notes && (
                            <p
                              style={{
                                margin: "2px 0 0",
                                fontSize: "12px",
                                color: "var(--text-secondary)"
                              }}
                            >
                              {attestation.notes}
                            </p>
                          )}
                        </div>
                      ))
                    )}
                  </div>
                </div>

                <div style={{ display: "flex", flexDirection: "column", gap: "16px" }}>
                  <div className="panel-card">
                    <h3 className="panel-card-title">
                      <Globe size={16} color="#38bdf8" />
                      <span>P2P Distribution</span>
                    </h3>

                    <div className="meta-table">
                      <div className="meta-row">
                        <span className="meta-label">Infohash</span>
                        <div className="code-box mono">
                          <span>{detail.infohash}</span>
                          <button
                            type="button"
                            className="btn btn-icon btn-ghost btn-sm"
                            onClick={() => handleCopy("infohash", detail.infohash)}
                            aria-label="Copy infohash"
                          >
                            {copiedKey === "infohash" ? (
                              <Check size={14} color="#10b981" />
                            ) : (
                              <Copy size={14} />
                            )}
                          </button>
                        </div>
                      </div>

                      <div className="meta-row">
                        <span className="meta-label">
                          WebSeeds ({detail.web_seeds.length})
                        </span>
                        {detail.web_seeds.length === 0 ? (
                          <span className="form-hint">Peer swarm only</span>
                        ) : (
                          <div style={{ display: "flex", flexDirection: "column", gap: "6px" }}>
                            {detail.web_seeds.map((seed) => (
                              <div key={seed} className="code-box mono">
                                <span>{seed}</span>
                              </div>
                            ))}
                          </div>
                        )}
                      </div>
                    </div>
                  </div>

                  <div className="panel-card">
                    <h3 className="panel-card-title">
                      <Terminal size={16} color="#94a3b8" />
                      <span>Package & Runtime</span>
                    </h3>

                    <div className="meta-table">
                      <div className="meta-row">
                        <span className="meta-label">Release Date</span>
                        <span className="meta-value metric-chip">
                          <Calendar size={13} color="#94a3b8" />
                          <span>{formatDateOnly(detail.release_date)}</span>
                        </span>
                      </div>

                      <div className="meta-row">
                        <span className="meta-label">Total Package Size</span>
                        <span className="meta-value metric-chip tabular">
                          <HardDrive size={13} color="#94a3b8" />
                          <span>{formatBytes(detail.total_size_bytes)}</span>
                        </span>
                      </div>

                      <div className="meta-row">
                        <span className="meta-label">Executable</span>
                        <div className="code-box mono">{detail.executable}</div>
                      </div>

                      <div className="meta-row">
                        <span className="meta-label">Save Data Paths</span>
                        {detail.save_paths.length === 0 ? (
                          <span className="form-hint">No save paths declared</span>
                        ) : (
                          <div style={{ display: "flex", flexDirection: "column", gap: "6px" }}>
                            {detail.save_paths.map((savePath) => (
                              <div key={savePath} className="code-box mono">
                                <span className="metric-chip">
                                  <FolderOpen size={12} color="#94a3b8" />
                                  <span>{savePath}</span>
                                </span>
                              </div>
                            ))}
                          </div>
                        )}
                      </div>
                    </div>
                  </div>
                </div>
              </div>
            </div>
          </>
        )}
      </div>
    </div>
  );
}
