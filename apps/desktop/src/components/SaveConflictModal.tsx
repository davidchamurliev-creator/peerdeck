import { useCallback, useEffect, useRef, useState } from "react";
import { AlertTriangle, CloudDownload, HardDrive, X } from "lucide-react";
import type { SaveConflictView } from "../types/opendepot";
import { formatBytes, formatCountLabel, formatDateTime } from "../utils/format";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import { playBackTick, playConfirmChime, playFocusTick } from "../utils/sound";
import type { LocalOverlayHandlers } from "./HomeView";

interface SaveConflictModalProps {
  conflict: SaveConflictView | null;
  gameTitle?: string | null;
  lang?: ResolvedUiLanguage;
  onRegisterLocalOverlay?: (handlers: LocalOverlayHandlers | null) => void;
  onResolve: (choice: "local" | "remote") => Promise<void>;
  onDecideLater: () => void;
}

type ConflictActionId = "local" | "remote" | "later";

const ACTION_ORDER: readonly ConflictActionId[] = ["local", "remote", "later"];

function parseTimestamp(iso: string): number {
  const value = Date.parse(iso);
  return Number.isFinite(value) ? value : 0;
}

function shortDigest(digest?: string): string | null {
  const clean = digest?.trim();
  if (!clean) {
    return null;
  }
  return clean.length > 14 ? `${clean.slice(0, 12)}...` : clean;
}

export function SaveConflictModal({
  conflict,
  gameTitle,
  lang = "en",
  onRegisterLocalOverlay,
  onResolve,
  onDecideLater
}: SaveConflictModalProps) {
  const t = createTranslator(lang);
  const [resolvingChoice, setResolvingChoice] = useState<"local" | "remote" | null>(
    null
  );
  const [focusedIdx, setFocusedIdx] = useState(0);

  const localTs = conflict ? parseTimestamp(conflict.local_updated_at) : 0;
  const remoteTs = conflict ? parseTimestamp(conflict.remote_updated_at) : 0;
  const remoteIsNewer = remoteTs > localTs;
  const localIsNewer = localTs > remoteTs;

  useEffect(() => {
    if (!conflict) {
      setResolvingChoice(null);
      return;
    }
    setResolvingChoice(null);
    setFocusedIdx(remoteTs > localTs ? 1 : 0);
  }, [conflict, localTs, remoteTs]);

  const handleResolve = useCallback(
    async (choice: "local" | "remote") => {
      if (!conflict || resolvingChoice !== null) {
        return;
      }
      playConfirmChime();
      setResolvingChoice(choice);
      try {
        await onResolve(choice);
      } finally {
        setResolvingChoice(null);
      }
    },
    [conflict, resolvingChoice, onResolve]
  );

  const handleDismiss = useCallback(() => {
    if (resolvingChoice !== null) {
      return;
    }
    playBackTick();
    onDecideLater();
  }, [resolvingChoice, onDecideLater]);

  const activateIndex = useCallback(
    (idx: number) => {
      const action = ACTION_ORDER[idx];
      if (action === "local") {
        handleResolve("local").catch(() => {});
      } else if (action === "remote") {
        handleResolve("remote").catch(() => {});
      } else {
        handleDismiss();
      }
    },
    [handleResolve, handleDismiss]
  );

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
        const next = Math.min(ACTION_ORDER.length - 1, prev + 1);
        if (next !== prev) {
          playFocusTick();
        }
        return next;
      });
    },
    onConfirm: () => {
      activateIndex(focusedIdx);
    }
  };

  useEffect(() => {
    if (!conflict) {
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
        const target = event.target as HTMLElement | null;
        if (target && target.tagName === "BUTTON") {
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
  }, [conflict, onRegisterLocalOverlay]);

  if (!conflict) {
    return null;
  }

  const resolvedTitle =
    conflict.game_title?.trim() || gameTitle?.trim() || conflict.game_id;
  const localDigest = shortDigest(conflict.local_blake3);
  const remoteDigest = shortDigest(conflict.remote_blake3);
  const busy = resolvingChoice !== null;

  return (
    <div className="ps-modal-backdrop" onClick={handleDismiss}>
      <div
        className="ps-modal ps-save-conflict-modal"
        onClick={(event) => event.stopPropagation()}
        role="dialog"
        aria-modal="true"
        aria-label={t("saves.conflictTitle")}
      >
        <div className="ps-modal-header">
          <div className="ps-save-conflict-head-title">
            <AlertTriangle size={18} strokeWidth={1.8} />
            <div>
              <h2 className="ps-modal-title">{t("saves.conflictTitle")}</h2>
              <div className="ps-save-conflict-game">{resolvedTitle}</div>
            </div>
          </div>
          <button
            type="button"
            className="ps-icon-btn"
            onClick={handleDismiss}
            disabled={busy}
            aria-label={t("common.close")}
          >
            <X size={17} />
          </button>
        </div>

        <div className="ps-modal-body ps-save-conflict-body">
          <p className="ps-save-conflict-sub">{t("saves.conflictSubtitle")}</p>

          <div className="ps-save-conflict-grid">
            <div className={`ps-save-conflict-card ${localIsNewer ? "newer" : ""}`}>
              <div className="ps-save-conflict-card-head">
                <div className="ps-save-conflict-card-label">
                  <HardDrive size={15} strokeWidth={1.8} />
                  <span>{t("saves.thisPcLocal")}</span>
                </div>
                {localIsNewer && (
                  <span className="ps-save-newer-pill">{t("saves.newer")}</span>
                )}
              </div>

              <div className="ps-save-conflict-rows">
                <div className="ps-save-conflict-row">
                  <span className="ps-save-conflict-key">{t("saves.updatedAt")}</span>
                  <span className="ps-save-conflict-val">
                    {formatDateTime(conflict.local_updated_at, lang)}
                  </span>
                </div>
                <div className="ps-save-conflict-row">
                  <span className="ps-save-conflict-key">{t("saves.snapshotSize")}</span>
                  <span className="ps-save-conflict-val">
                    {formatBytes(conflict.local_size_bytes)}
                  </span>
                </div>
                {typeof conflict.local_file_count === "number" && (
                  <div className="ps-save-conflict-row">
                    <span className="ps-save-conflict-key">{t("saves.fileCount")}</span>
                    <span className="ps-save-conflict-val">
                      {formatCountLabel(
                        conflict.local_file_count,
                        lang,
                        "file",
                        "files",
                        "файл",
                        "файла",
                        "файлов"
                      )}
                    </span>
                  </div>
                )}
                {localDigest && (
                  <div className="ps-save-conflict-row">
                    <span className="ps-save-conflict-key">{t("saves.digest")}</span>
                    <span className="ps-save-conflict-val ps-mono">{localDigest}</span>
                  </div>
                )}
              </div>
            </div>

            <div className={`ps-save-conflict-card ${remoteIsNewer ? "newer" : ""}`}>
              <div className="ps-save-conflict-card-head">
                <div className="ps-save-conflict-card-label">
                  <CloudDownload size={15} strokeWidth={1.8} />
                  <span>{conflict.remote_device_name || t("saves.remotePeer")}</span>
                </div>
                {remoteIsNewer && (
                  <span className="ps-save-newer-pill">{t("saves.newer")}</span>
                )}
              </div>

              <div className="ps-save-conflict-rows">
                <div className="ps-save-conflict-row">
                  <span className="ps-save-conflict-key">{t("saves.updatedAt")}</span>
                  <span className="ps-save-conflict-val">
                    {formatDateTime(conflict.remote_updated_at, lang)}
                  </span>
                </div>
                <div className="ps-save-conflict-row">
                  <span className="ps-save-conflict-key">{t("saves.snapshotSize")}</span>
                  <span className="ps-save-conflict-val">
                    {formatBytes(conflict.remote_size_bytes)}
                  </span>
                </div>
                {typeof conflict.remote_file_count === "number" && (
                  <div className="ps-save-conflict-row">
                    <span className="ps-save-conflict-key">{t("saves.fileCount")}</span>
                    <span className="ps-save-conflict-val">
                      {formatCountLabel(
                        conflict.remote_file_count,
                        lang,
                        "file",
                        "files",
                        "файл",
                        "файла",
                        "файлов"
                      )}
                    </span>
                  </div>
                )}
                {remoteDigest && (
                  <div className="ps-save-conflict-row">
                    <span className="ps-save-conflict-key">{t("saves.digest")}</span>
                    <span className="ps-save-conflict-val ps-mono">{remoteDigest}</span>
                  </div>
                )}
              </div>
            </div>
          </div>
        </div>

        <div className="ps-modal-footer ps-save-conflict-footer">
          <button
            type="button"
            className={`ps-btn ${!remoteIsNewer ? "ps-btn-primary" : ""} ${focusedIdx === 0 ? "focused" : ""}`}
            disabled={busy}
            onMouseEnter={() => setFocusedIdx(0)}
            onClick={() => {
              handleResolve("local").catch(() => {});
            }}
          >
            <HardDrive size={14} />
            <span>
              {resolvingChoice === "local"
                ? t("saves.resolving")
                : t("saves.keepLocal")}
            </span>
          </button>

          <button
            type="button"
            className={`ps-btn ${remoteIsNewer ? "ps-btn-primary" : ""} ${focusedIdx === 1 ? "focused" : ""}`}
            disabled={busy}
            onMouseEnter={() => setFocusedIdx(1)}
            onClick={() => {
              handleResolve("remote").catch(() => {});
            }}
          >
            <CloudDownload size={14} />
            <span>
              {resolvingChoice === "remote"
                ? t("saves.resolving")
                : t("saves.useRemoteBackup")}
            </span>
          </button>

          <button
            type="button"
            className={`ps-btn ps-btn-ghost ${focusedIdx === 2 ? "focused" : ""}`}
            disabled={busy}
            onMouseEnter={() => setFocusedIdx(2)}
            onClick={handleDismiss}
          >
            <span>{t("saves.decideLater")}</span>
          </button>
        </div>
      </div>
    </div>
  );
}
