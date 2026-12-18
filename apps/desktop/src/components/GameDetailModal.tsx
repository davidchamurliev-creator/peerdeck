import {
  Activity,
  AlertTriangle,
  CheckCircle2,
  Download,
  Lock,
  Play,
  ShieldCheck,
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
import { SafeImage } from "./SafeImage";
import { TrustBadge } from "./TrustBadge";

interface GameDetailModalProps {
  detail: GameDetailView | null;
  loading: boolean;
  activeDownload?: DownloadView;
  onClose: () => void;
  onRequestInstall: (detail: GameDetailView) => void;
  onLaunch: (sourceId: string, gameId: string) => Promise<void>;
  onOpenControlCenter: () => void;
}

export function GameDetailModal({
  detail,
  loading,
  activeDownload,
  onClose,
  onRequestInstall,
  onLaunch,
  onOpenControlCenter
}: GameDetailModalProps) {
  if (!detail && !loading) {
    return null;
  }

  const heroArt = detail?.hero_url || detail?.cover_url || null;
  const gradient = getCoverGradient(detail?.title ?? "Game");
  const quorumRatio =
    detail && detail.required_attestations > 0
      ? Math.min(
          100,
          Math.round(
            (detail.valid_attestations / detail.required_attestations) * 100
          )
        )
      : 100;

  return (
    <div className="ps-modal-backdrop" onClick={onClose}>
      <div
        className="ps-modal"
        onClick={(event) => event.stopPropagation()}
        role="dialog"
        aria-modal="true"
        aria-label={detail ? `${detail.title} details` : "Loading game details"}
      >
        {loading || !detail ? (
          <div style={{ padding: 48, textAlign: "center", color: "#8fa3bf" }}>
            Loading release details and cryptographic Trust Passport...
          </div>
        ) : (
          <>
            <div
              style={{
                position: "relative",
                minHeight: 220,
                padding: "24px 28px",
                display: "flex",
                flexDirection: "column",
                justifyContent: "flex-end",
                overflow: "hidden",
                background: gradient.heroBackground
              }}
            >
              <SafeImage
                src={heroArt}
                alt=""
                style={{
                  position: "absolute",
                  inset: 0,
                  width: "100%",
                  height: "100%",
                  objectFit: "cover",
                  pointerEvents: "none"
                }}
              />
              <div
                aria-hidden="true"
                style={{
                  position: "absolute",
                  inset: 0,
                  background:
                    "linear-gradient(180deg, rgba(5,9,20,0.34) 0%, rgba(9,16,33,0.96) 100%)",
                  pointerEvents: "none"
                }}
              />
              <button
                type="button"
                className="ps-icon-btn"
                style={{ position: "absolute", top: 18, right: 18, zIndex: 2 }}
                onClick={onClose}
                aria-label="Close details"
              >
                <X size={17} />
              </button>

              <div style={{ position: "relative", zIndex: 1 }}>
                <div style={{ display: "flex", gap: 8, flexWrap: "wrap", marginBottom: 10 }}>
                  <TrustBadge status={detail.trust_status} />
                  <span className="ps-pill">{detail.source_name}</span>
                  <span className="ps-pill">v{detail.version}</span>
                  <span className="ps-pill">{formatBytes(detail.total_size_bytes)}</span>
                </div>

                <h2 style={{ margin: 0, fontSize: 32, fontWeight: 800, letterSpacing: "-0.02em" }}>
                  {detail.title}
                </h2>
                <p style={{ margin: "8px 0 0", fontSize: 14, color: "#cbd5e1", maxWidth: 680 }}>
                  {detail.summary}
                </p>

                <div style={{ display: "flex", gap: 10, marginTop: 18, flexWrap: "wrap" }}>
                  {detail.revoked || detail.trust_status === "revoked" ? (
                    <button type="button" className="ps-btn ps-btn-danger" disabled>
                      <Lock size={16} />
                      <span>Revoked Release</span>
                    </button>
                  ) : detail.installed ? (
                    <button
                      type="button"
                      className="ps-btn ps-btn-primary"
                      onClick={() => onLaunch(detail.source_id, detail.game_id)}
                    >
                      <Play size={16} fill="#050914" />
                      <span>Play Now</span>
                    </button>
                  ) : activeDownload &&
                    (activeDownload.state === "downloading" ||
                      activeDownload.state === "queued" ||
                      activeDownload.state === "verifying") ? (
                    <button
                      type="button"
                      className="ps-btn ps-btn-cyan"
                      onClick={() => {
                        onClose();
                        onOpenControlCenter();
                      }}
                    >
                      <Activity size={16} />
                      <span>
                        Downloading ({activeDownload.progress_percent.toFixed(0)}%)
                      </span>
                    </button>
                  ) : (
                    <button
                      type="button"
                      className="ps-btn ps-btn-primary"
                      onClick={() => onRequestInstall(detail)}
                    >
                      <Download size={16} />
                      <span>Install</span>
                    </button>
                  )}

                  {detail.genres.map((genre) => (
                    <span key={genre} className="ps-pill">
                      {genre}
                    </span>
                  ))}
                </div>
              </div>
            </div>

            <div
              className="ps-modal-body"
              style={{ display: "flex", flexDirection: "column", gap: 20 }}
            >
              {detail.revocation_reason && (
                <div className="ps-revoked-alert">
                  <Lock size={18} style={{ flexShrink: 0, marginTop: 2 }} />
                  <span>{detail.revocation_reason}</span>
                </div>
              )}

              {detail.warnings.length > 0 && (
                <div
                  style={{
                    display: "flex",
                    flexDirection: "column",
                    gap: 8,
                    padding: 14,
                    borderRadius: 14,
                    background: "rgba(251, 191, 36, 0.12)",
                    border: "1px solid rgba(251, 191, 36, 0.35)",
                    color: "#fde68a",
                    fontSize: 13
                  }}
                >
                  {detail.warnings.map((warning) => (
                    <div key={warning} style={{ display: "flex", gap: 8, alignItems: "center" }}>
                      <AlertTriangle size={15} />
                      <span>{warning}</span>
                    </div>
                  ))}
                </div>
              )}

              <div
                style={{
                  display: "grid",
                  gridTemplateColumns: "repeat(auto-fit, minmax(180px, 1fr))",
                  gap: 12
                }}
              >
                <div className="ps-glass-card" style={{ padding: 14 }}>
                  <div className="ps-label">Platform</div>
                  <div style={{ marginTop: 4, fontWeight: 600 }}>{detail.platform}</div>
                </div>
                <div className="ps-glass-card" style={{ padding: 14 }}>
                  <div className="ps-label">License</div>
                  <div style={{ marginTop: 4, fontWeight: 600 }}>{detail.license}</div>
                </div>
                <div className="ps-glass-card" style={{ padding: 14 }}>
                  <div className="ps-label">Released</div>
                  <div style={{ marginTop: 4, fontWeight: 600 }}>
                    {formatDateOnly(detail.release_date)}
                  </div>
                </div>
                <div className="ps-glass-card" style={{ padding: 14 }}>
                  <div className="ps-label">Executable</div>
                  <div className="ps-mono" style={{ marginTop: 4, color: "#bae6fd" }}>
                    {detail.executable}
                  </div>
                </div>
              </div>

              <div className="ps-glass-card" style={{ padding: 18 }}>
                <div
                  style={{
                    display: "flex",
                    alignItems: "center",
                    justifyContent: "space-between",
                    gap: 12,
                    marginBottom: 12
                  }}
                >
                  <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                    <ShieldCheck size={18} color="#34d399" />
                    <span style={{ fontWeight: 800, fontSize: 16 }}>
                      Trust Passport
                    </span>
                  </div>
                  <span className="ps-pill emerald">
                    {detail.valid_attestations} / {detail.required_attestations} Curator Quorum
                  </span>
                </div>

                <div className="ps-progress-track" style={{ marginBottom: 16 }}>
                  <div
                    className="ps-progress-fill"
                    style={{ width: `${quorumRatio}%` }}
                  />
                </div>

                <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
                  {detail.attestations.map((att) => (
                    <div
                      key={`${att.key_id}-${att.checked_at}`}
                      style={{
                        padding: 14,
                        borderRadius: 14,
                        background: "rgba(255, 255, 255, 0.04)",
                        border: "1px solid rgba(255, 255, 255, 0.08)",
                        display: "flex",
                        flexDirection: "column",
                        gap: 8
                      }}
                    >
                      <div
                        style={{
                          display: "flex",
                          alignItems: "center",
                          justifyContent: "space-between",
                          flexWrap: "wrap",
                          gap: 8
                        }}
                      >
                        <div style={{ fontWeight: 700, fontSize: 14 }}>
                          {att.curator_label}
                        </div>
                        <div style={{ fontSize: 12, color: "#8fa3bf" }}>
                          {truncateKey(att.key_id)} {formatDateTime(att.checked_at)}
                        </div>
                      </div>

                      <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
                        {att.checks.map((check) => (
                          <span key={check} className="ps-pill emerald" style={{ fontSize: 11.5 }}>
                            <CheckCircle2 size={12} />
                            <span>{check}</span>
                          </span>
                        ))}
                      </div>

                      {att.notes && (
                        <div style={{ fontSize: 12.5, color: "#cbd5e1" }}>
                          {att.notes}
                        </div>
                      )}
                    </div>
                  ))}
                </div>
              </div>

              <div className="ps-code-row">
                <span className="ps-label" style={{ marginRight: 8 }}>
                  Infohash
                </span>
                <span className="ps-code-text">{detail.infohash}</span>
              </div>
            </div>
          </>
        )}
      </div>
    </div>
  );
}
