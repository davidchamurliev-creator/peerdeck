import { useCallback, useEffect, useRef, useState } from "react";
import { AlertTriangle, Play, ShieldAlert, X } from "lucide-react";
import type { ExecutableSafetyReportView } from "../types/opendepot";
import { formatBytes } from "../utils/format";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import { playBackTick, playConfirmChime, playFocusTick } from "../utils/sound";
import type { LocalOverlayHandlers } from "./HomeView";

export interface LaunchSafetyWarningTarget {
  sourceId: string;
  gameId: string;
  title: string;
  report: ExecutableSafetyReportView;
}

interface LaunchSafetyModalProps {
  target: LaunchSafetyWarningTarget | null;
  lang?: ResolvedUiLanguage;
  onRegisterLocalOverlay?: (handlers: LocalOverlayHandlers | null) => void;
  onCancel: () => void;
  onLaunchAnyway: (target: LaunchSafetyWarningTarget) => Promise<void>;
}

export function LaunchSafetyModal({
  target,
  lang = "en",
  onRegisterLocalOverlay,
  onCancel,
  onLaunchAnyway
}: LaunchSafetyModalProps) {
  const t = createTranslator(lang);
  const [focusedIdx, setFocusedIdx] = useState(0);
  const [launching, setLaunching] = useState(false);

  useEffect(() => {
    if (target) {
      setFocusedIdx(0);
      setLaunching(false);
    }
  }, [target]);

  const handleDismiss = useCallback(() => {
    if (launching) {
      return;
    }
    playBackTick();
    onCancel();
  }, [launching, onCancel]);

  const handleProceed = useCallback(async () => {
    if (!target || launching) {
      return;
    }
    setLaunching(true);
    playConfirmChime();
    try {
      await onLaunchAnyway(target);
    } finally {
      setLaunching(false);
    }
  }, [target, launching, onLaunchAnyway]);

  const navRef = useRef<LocalOverlayHandlers>({ dismiss: () => {} });
  navRef.current = {
    dismiss: () => handleDismiss(),
    onPrev: () => {
      setFocusedIdx((prev) => {
        const next = Math.max(0, prev - 1);
        if (next !== prev) {
          playFocusTick();
        }
        return next;
      });
    },
    onNext: () => {
      setFocusedIdx((prev) => {
        const next = Math.min(1, prev + 1);
        if (next !== prev) {
          playFocusTick();
        }
        return next;
      });
    },
    onConfirm: () => {
      if (focusedIdx === 0) {
        handleDismiss();
      } else {
        handleProceed().catch(() => {});
      }
    }
  };

  useEffect(() => {
    if (!target) {
      return;
    }
    onRegisterLocalOverlay?.({
      dismiss: () => navRef.current.dismiss(),
      onPrev: () => navRef.current.onPrev?.(),
      onNext: () => navRef.current.onNext?.(),
      onConfirm: () => navRef.current.onConfirm?.()
    });

    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        navRef.current.dismiss();
      } else if (event.key === "ArrowLeft") {
        event.preventDefault();
        event.stopPropagation();
        navRef.current.onPrev?.();
      } else if (event.key === "ArrowRight") {
        event.preventDefault();
        event.stopPropagation();
        navRef.current.onNext?.();
      } else if (event.key === "Enter") {
        const el = event.target as HTMLElement | null;
        if (el && el.tagName === "BUTTON") {
          return;
        }
        event.preventDefault();
        event.stopPropagation();
        navRef.current.onConfirm?.();
      }
    };

    window.addEventListener("keydown", handleKeyDown, true);
    return () => {
      window.removeEventListener("keydown", handleKeyDown, true);
      onRegisterLocalOverlay?.(null);
    };
  }, [target, onRegisterLocalOverlay]);

  if (!target) {
    return null;
  }

  const { report } = target;

  return (
    <div className="ps-modal-backdrop" onClick={handleDismiss}>
      <div
        className="ps-modal ps-safety-gate-modal"
        onClick={(event) => event.stopPropagation()}
        role="alertdialog"
        aria-modal="true"
        aria-label={t("safety.launchGateTitle")}
      >
        <div className="ps-modal-header">
          <div className="ps-safety-gate-head">
            <ShieldAlert size={20} strokeWidth={1.8} />
            <div>
              <h2 className="ps-modal-title">{t("safety.launchGateTitle")}</h2>
              <div className="ps-safety-gate-game">{target.title}</div>
            </div>
          </div>
          <button
            type="button"
            className="ps-icon-btn"
            onClick={handleDismiss}
            disabled={launching}
            aria-label={t("common.close")}
          >
            <X size={17} />
          </button>
        </div>

        <div className="ps-modal-body ps-safety-gate-body">
          <p className="ps-safety-gate-sub">{t("safety.launchGateSubtitle")}</p>

          <div className="ps-safety-meta-grid">
            <div className="ps-safety-meta-item">
              <span className="ps-safety-meta-key">{t("safety.binaryFormat")}</span>
              <span className="ps-safety-meta-val">{report.binary_format}</span>
            </div>
            <div className="ps-safety-meta-item">
              <span className="ps-safety-meta-key">{t("safety.fileSize")}</span>
              <span className="ps-safety-meta-val">
                {formatBytes(report.file_size_bytes)}
              </span>
            </div>
          </div>

          <div className="ps-safety-digest-box">
            <div className="ps-safety-meta-key">{t("safety.filePath")}</div>
            <div className="ps-mono ps-safety-path">{report.exe_path}</div>
            <div className="ps-safety-meta-key" style={{ marginTop: 8 }}>
              {t("safety.sha256")}
            </div>
            <div className="ps-mono ps-safety-sha">{report.sha256}</div>
          </div>

          {report.flags.length > 0 && (
            <div className="ps-safety-flags-list">
              <div className="ps-safety-meta-key">{t("safety.flagsTitle")}</div>
              {report.flags.map((flag, idx) => (
                <div key={`${idx}-${flag}`} className="ps-safety-flag-item warning">
                  <AlertTriangle size={14} strokeWidth={1.9} />
                  <span>{flag}</span>
                </div>
              ))}
            </div>
          )}
        </div>

        <div className="ps-modal-footer ps-safety-gate-footer">
          <button
            type="button"
            className={`ps-btn ps-btn-primary ${focusedIdx === 0 ? "focused" : ""}`}
            disabled={launching}
            onMouseEnter={() => setFocusedIdx(0)}
            onClick={handleDismiss}
          >
            <span>{t("common.cancel")}</span>
          </button>
          <button
            type="button"
            className={`ps-btn ps-btn-danger ${focusedIdx === 1 ? "focused" : ""}`}
            disabled={launching}
            onMouseEnter={() => setFocusedIdx(1)}
            onClick={() => {
              handleProceed().catch(() => {});
            }}
          >
            <Play size={14} />
            <span>{t("safety.launchAnyway")}</span>
          </button>
        </div>
      </div>
    </div>
  );
}
