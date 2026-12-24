import { useEffect, useState } from "react";
import {
  AlertTriangle,
  ChevronDown,
  ChevronUp,
  Download,
  Loader2,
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
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import { SafeImage } from "./SafeImage";

interface GameDetailModalProps {
  detail: GameDetailView | null;
  loading: boolean;
  activeDownload?: DownloadView;
  lang?: ResolvedUiLanguage;
  onClose: () => void;
  onRequestInstall: (detail: GameDetailView) => void;
  onLaunch: (sourceId: string, gameId: string) => Promise<void>;
  onOpenDownloads: () => void;
}

function formatTrustLabel(
  status: GameDetailView["trust_status"],
  t: ReturnType<typeof createTranslator>
): string {
  switch (status) {
    case "verified":
      return t("hub.trust.verified");
    case "external":
      return t("hub.trust.external");
    case "insufficient_quorum":
      return t("hub.trust.pendingQuorum");
    case "revoked":
      return t("hub.trust.revoked");
    case "expired":
      return t("hub.trust.expired");
    case "invalid_signature":
      return t("hub.trust.revoked");
    case "rollback_detected":
      return t("hub.trust.rollback");
  }
}

export function GameDetailModal({
  detail,
  loading,
  activeDownload,
  lang = "en",
  onClose,
  onRequestInstall,
  onLaunch,
  onOpenDownloads
}: GameDetailModalProps) {
  const t = createTranslator(lang);
  const [trustExpanded, setTrustExpanded] = useState(false);

  useEffect(() => {
    setTrustExpanded(false);
  }, [detail?.game_id, detail?.source_id]);

  if (!detail && !loading) {
    return null;
  }

  const heroArt = detail?.hero_url || detail?.cover_url || null;
  const gradient = getCoverGradient(detail?.title ?? "Game");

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
          <div style={{ padding: 56, textAlign: "center", color: "var(--ps-text-secondary)" }}>
            Loading details...
          </div>
        ) : (
          <>
            <div
              style={{
                position: "relative",
                minHeight: 280,
                padding: "28px 32px",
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
                    "linear-gradient(180deg, rgba(10,11,14,0.28) 0%, rgba(14,16,21,0.96) 100%)",
                  pointerEvents: "none"
                }}
              />
              <button
                type="button"
                className="ps-icon-btn"
                style={{ position: "absolute", top: 20, right: 20, zIndex: 2 }}
                onClick={onClose}
                aria-label="Close details"
              >
                <X size={17} />
              </button>

              <div style={{ position: "relative", zIndex: 1 }}>
                <h2 style={{ margin: 0, fontSize: 36, fontWeight: 300, letterSpacing: "-0.02em" }}>
                  {detail.title}
                </h2>
                <div style={{ fontSize: 13.5, color: "var(--ps-text-secondary)", marginTop: 6 }}>
                  {detail.source_name}, v{detail.version}, {formatBytes(detail.total_size_bytes)}
                </div>
                {detail.summary && (
                  <p style={{ margin: "12px 0 0", fontSize: 14.5, color: "var(--ps-text-secondary)", maxWidth: 640, lineHeight: 1.5 }}>
                    {detail.summary}
                  </p>
                )}

                <div style={{ display: "flex", alignItems: "center", gap: 14, marginTop: 22, flexWrap: "wrap" }}>
                  {detail.revoked || detail.trust_status === "revoked" ? (
                    <button type="button" className="ps-cta-unavailable" disabled>
                      <Lock size={16} />
                      <span>{t("home.unavailable")}</span>
                    </button>
                  ) : activeDownload &&
                    (activeDownload.state === "downloading" ||
                      activeDownload.state === "queued" ||
                      activeDownload.state === "verifying" ||
                      activeDownload.state === "installing" ||
                      activeDownload.state === "paused") ? (
                    <button
                      type="button"
                      disabled={activeDownload.state === "installing"}
                      className={`ps-cta-progress ${
                        activeDownload.state === "installing" ? "ps-cta-installing" : ""
                      }`}
                      onClick={() => {
                        if (activeDownload.state === "installing") {
                          return;
                        }
                        onClose();
                        onOpenDownloads();
                      }}
                    >
                      <span
                        className={`ps-cta-progress-fill ${
                          activeDownload.state === "installing" ? "ps-progress-installing" : ""
                        }`}
                        style={{
                          width:
                            activeDownload.state === "installing"
                              ? "100%"
                              : `${Math.min(100, activeDownload.progress_percent)}%`
                        }}
                      />
                      <span className="ps-cta-progress-content">
                        {activeDownload.state === "installing" && (
                          <Loader2 size={16} className="ps-spin" />
                        )}
                        <span>
                          {activeDownload.state === "installing"
                            ? t("sheet.installing")
                            : activeDownload.state === "paused"
                            ? `${t("home.paused")} ${Math.round(activeDownload.progress_percent)}%`
                            : `${t("home.downloading")} ${Math.round(activeDownload.progress_percent)}%`}
                        </span>
                      </span>
                    </button>
                  ) : detail.installed ? (
                    <button
                      type="button"
                      className="ps-cta-primary"
                      onClick={() => onLaunch(detail.source_id, detail.game_id)}
                    >
                      <Play size={16} />
                      <span>{t("home.play")}</span>
                    </button>
                  ) : (
                    <button
                      type="button"
                      className="ps-cta-primary"
                      onClick={() => onRequestInstall(detail)}
                    >
                      <Download size={16} />
                      <span>{t("home.download")}</span>
                    </button>
                  )}

                  <button
                    type="button"
                    className="ps-btn ps-btn-ghost"
                    onClick={() => setTrustExpanded((prev) => !prev)}
                  >
                    <ShieldCheck size={15} />
                    <span>Trust details</span>
                    {trustExpanded ? <ChevronUp size={15} /> : <ChevronDown size={15} />}
                  </button>
                </div>
              </div>
            </div>

            <div className="ps-modal-body" style={{ display: "flex", flexDirection: "column", gap: 18 }}>
              {detail.revocation_reason && (
                <div className="ps-alert-danger">
                  <Lock size={17} style={{ flexShrink: 0, marginTop: 2 }} />
                  <span>{detail.revocation_reason}</span>
                </div>
              )}

              {detail.warnings.length > 0 && (
                <div className="ps-alert-warn" style={{ flexDirection: "column" }}>
                  {detail.warnings.map((warning) => (
                    <div key={warning} style={{ display: "flex", gap: 8, alignItems: "center" }}>
                      <AlertTriangle size={15} style={{ flexShrink: 0 }} />
                      <span>{warning}</span>
                    </div>
                  ))}
                </div>
              )}

              <div style={{ display: "grid", gridTemplateColumns: "repeat(auto-fit, minmax(160px, 1fr))", gap: 16 }}>
                <div>
                  <div className="ps-label">{t("detail.platform")}</div>
                  <div style={{ marginTop: 4, fontSize: 14 }}>{detail.platform}</div>
                </div>
                <div>
                  <div className="ps-label">{t("detail.license")}</div>
                  <div style={{ marginTop: 4, fontSize: 14 }}>{detail.license}</div>
                </div>
                <div>
                  <div className="ps-label">{t("detail.released")}</div>
                  <div style={{ marginTop: 4, fontSize: 14 }}>{formatDateOnly(detail.release_date, lang)}</div>
                </div>
                <div>
                  <div className="ps-label">{t("detail.genres")}</div>
                  <div style={{ marginTop: 4, fontSize: 14 }}>
                    {detail.genres.length > 0 ? detail.genres.join(", ") : t("detail.generalGenre")}
                  </div>
                </div>
              </div>

              {trustExpanded && (
                <div style={{ borderTop: "1px solid var(--ps-hairline)", paddingTop: 18, display: "flex", flexDirection: "column", gap: 16 }}>
                  <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12 }}>
                    <div style={{ fontSize: 16, fontWeight: 500 }}>
                      {t("detail.trustPassport")} ({formatTrustLabel(detail.trust_status, t)})
                    </div>
                    <div style={{ fontSize: 13, color: "var(--ps-text-secondary)" }}>
                      {detail.valid_attestations} {t("sheet.of")} {detail.required_attestations}{" "}
                      {t("detail.curatorSignatures")}
                    </div>
                  </div>

                  <div className="ps-row-list">
                    {detail.attestations.map((att) => (
                      <div key={`${att.key_id}-${att.checked_at}`} className="ps-row-item" style={{ flexDirection: "column", alignItems: "stretch", gap: 6 }}>
                        <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12, flexWrap: "wrap" }}>
                          <span style={{ fontSize: 14, fontWeight: 500 }}>{att.curator_label}</span>
                          <span style={{ fontSize: 12, color: "var(--ps-text-muted)" }}>
                            {truncateKey(att.key_id)}, {formatDateTime(att.checked_at, lang)}
                          </span>
                        </div>
                        <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)" }}>
                          {att.checks.join(", ")}
                        </div>
                        {att.notes && (
                          <div style={{ fontSize: 12.5, color: "var(--ps-text-muted)" }}>
                            {att.notes}
                          </div>
                        )}
                      </div>
                    ))}
                  </div>

                  <div className="ps-code-line">
                    <span className="ps-label">{t("detail.infohash")}</span>
                    <span className="ps-code-value">{detail.infohash}</span>
                  </div>
                </div>
              )}
            </div>
          </>
        )}
      </div>
    </div>
  );
}
