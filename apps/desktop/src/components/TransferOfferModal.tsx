import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  Check,
  Download,
  HardDrive,
  Wifi,
  X
} from "lucide-react";
import type { LibraryFolderView, TransferOfferView } from "../types/opendepot";
import { formatBytes, getCoverGradient } from "../utils/format";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import { playBackTick, playConfirmChime, playFocusTick } from "../utils/sound";
import type { LocalOverlayHandlers } from "./HomeView";
import { SafeImage } from "./SafeImage";

interface TransferOfferModalProps {
  offers: TransferOfferView[];
  libraryFolders: LibraryFolderView[];
  suspended?: boolean;
  lang?: ResolvedUiLanguage;
  onRegisterLocalOverlay?: (handlers: LocalOverlayHandlers | null) => void;
  onAccept: (offer: TransferOfferView, targetDir?: string) => Promise<void>;
  onDecline: (offer: TransferOfferView) => Promise<void>;
}

type FocusArea = "folders" | "actions";

export function TransferOfferModal({
  offers,
  libraryFolders,
  suspended = false,
  lang = "en",
  onRegisterLocalOverlay,
  onAccept,
  onDecline
}: TransferOfferModalProps) {
  const t = createTranslator(lang);
  const offer = offers[0] ?? null;
  const offerId = offer?.offer_id ?? null;
  const [selectedFolderId, setSelectedFolderId] = useState<string | null>(null);
  const [focusArea, setFocusArea] = useState<FocusArea>("actions");
  const [folderFocusIdx, setFolderFocusIdx] = useState(0);
  const [actionFocusIdx, setActionFocusIdx] = useState(1);
  const [busyAction, setBusyAction] = useState<"accept" | "decline" | null>(null);

  const defaultFolderIndex = useMemo(() => {
    const idx = libraryFolders.findIndex((folder) => folder.is_default);
    return idx >= 0 ? idx : 0;
  }, [libraryFolders]);

  const libraryFoldersRef = useRef(libraryFolders);
  libraryFoldersRef.current = libraryFolders;
  const defaultFolderIndexRef = useRef(defaultFolderIndex);
  defaultFolderIndexRef.current = defaultFolderIndex;

  useEffect(() => {
    if (!offerId) {
      setBusyAction(null);
      return;
    }
    const folders = libraryFoldersRef.current;
    const defIdx = defaultFolderIndexRef.current;
    const defaultFolder = folders[defIdx] ?? folders[0] ?? null;
    setSelectedFolderId(defaultFolder ? defaultFolder.folder_id : null);
    setFolderFocusIdx(defIdx);
    setFocusArea("actions");
    setActionFocusIdx(1);
    setBusyAction(null);
  }, [offerId]);

  useEffect(() => {
    if (!offerId) {
      return;
    }
    setSelectedFolderId((prev) => {
      if (prev && libraryFolders.some((folder) => folder.folder_id === prev)) {
        return prev;
      }
      const fallback = libraryFolders[defaultFolderIndex] ?? libraryFolders[0] ?? null;
      return fallback ? fallback.folder_id : null;
    });
    setFolderFocusIdx((prev) =>
      libraryFolders.length === 0 ? 0 : Math.min(prev, libraryFolders.length - 1)
    );
  }, [offerId, libraryFolders, defaultFolderIndex]);

  const selectedFolder = useMemo(
    () =>
      libraryFolders.find((folder) => folder.folder_id === selectedFolderId) ??
      libraryFolders[defaultFolderIndex] ??
      null,
    [libraryFolders, selectedFolderId, defaultFolderIndex]
  );

  const insufficientSpace = Boolean(
    offer &&
      selectedFolder &&
      offer.size_bytes > 0 &&
      selectedFolder.free_bytes < offer.size_bytes
  );

  const handleAccept = useCallback(async () => {
    if (!offer || busyAction !== null || insufficientSpace) {
      return;
    }
    playConfirmChime();
    setBusyAction("accept");
    try {
      await onAccept(offer, selectedFolder?.path);
    } finally {
      setBusyAction(null);
    }
  }, [offer, busyAction, insufficientSpace, onAccept, selectedFolder]);

  const handleDecline = useCallback(async () => {
    if (!offer || busyAction !== null) {
      return;
    }
    playBackTick();
    setBusyAction("decline");
    try {
      await onDecline(offer);
    } finally {
      setBusyAction(null);
    }
  }, [offer, busyAction, onDecline]);

  const navRef = useRef<LocalOverlayHandlers>({ dismiss: () => {} });
  navRef.current = {
    dismiss: () => {
      handleDecline().catch(() => {});
    },
    onUp: () => {
      if (focusArea === "actions" && libraryFolders.length > 0) {
        playFocusTick();
        const activeIdx = libraryFolders.findIndex(
          (folder) => folder.folder_id === selectedFolderId
        );
        setFolderFocusIdx(activeIdx >= 0 ? activeIdx : 0);
        setFocusArea("folders");
      }
    },
    onDown: () => {
      if (focusArea === "folders") {
        playFocusTick();
        setFocusArea("actions");
      }
    },
    onPrev: () => {
      if (focusArea === "folders" && libraryFolders.length > 0) {
        setFolderFocusIdx((prev) => {
          const next = Math.max(0, prev - 1);
          if (next !== prev) {
            playFocusTick();
            const chosen = libraryFolders[next];
            if (chosen) {
              setSelectedFolderId(chosen.folder_id);
            }
          }
          return next;
        });
      } else {
        setActionFocusIdx((prev) => {
          const next = Math.max(0, prev - 1);
          if (next !== prev) {
            playFocusTick();
          }
          return next;
        });
      }
    },
    onNext: () => {
      if (focusArea === "folders" && libraryFolders.length > 0) {
        setFolderFocusIdx((prev) => {
          const next = Math.min(libraryFolders.length - 1, prev + 1);
          if (next !== prev) {
            playFocusTick();
            const chosen = libraryFolders[next];
            if (chosen) {
              setSelectedFolderId(chosen.folder_id);
            }
          }
          return next;
        });
      } else {
        setActionFocusIdx((prev) => {
          const next = Math.min(1, prev + 1);
          if (next !== prev) {
            playFocusTick();
          }
          return next;
        });
      }
    },
    onConfirm: () => {
      if (focusArea === "folders") {
        const chosen = libraryFolders[folderFocusIdx];
        if (chosen) {
          playFocusTick();
          setSelectedFolderId(chosen.folder_id);
        }
        setFocusArea("actions");
        setActionFocusIdx(1);
        return;
      }
      if (actionFocusIdx === 1) {
        handleAccept().catch(() => {});
      } else {
        handleDecline().catch(() => {});
      }
    }
  };

  useEffect(() => {
    if (!offerId || suspended) {
      return;
    }
    const overlayHandlers: LocalOverlayHandlers = {
      dismiss: () => navRef.current.dismiss(),
      onUp: () => navRef.current.onUp?.(),
      onDown: () => navRef.current.onDown?.(),
      onPrev: () => navRef.current.onPrev?.(),
      onNext: () => navRef.current.onNext?.(),
      onConfirm: () => navRef.current.onConfirm?.()
    };
    onRegisterLocalOverlay?.(overlayHandlers);

    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        navRef.current.dismiss();
      } else if (event.key === "ArrowUp") {
        event.preventDefault();
        event.stopPropagation();
        navRef.current.onUp?.();
      } else if (event.key === "ArrowDown") {
        event.preventDefault();
        event.stopPropagation();
        navRef.current.onDown?.();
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
  }, [offerId, suspended, onRegisterLocalOverlay]);

  if (!offer) {
    return null;
  }

  const gradient = getCoverGradient(offer.title);
  const busy = busyAction !== null;
  const senderLine = t("transfer.senderPrompt")
    .replace("{sender}", offer.sender_name)
    .replace("{title}", offer.title);
  const counterLabel =
    offers.length > 1
      ? t("transfer.offerCounter")
          .replace("{current}", "1")
          .replace("{total}", String(offers.length))
      : null;

  return (
    <div
      className="ps-modal-backdrop"
      onClick={() => {
        handleDecline().catch(() => {});
      }}
    >
      <div
        className="ps-modal ps-transfer-offer-modal"
        onClick={(event) => event.stopPropagation()}
        role="dialog"
        aria-modal="true"
        aria-label={t("transfer.incomingTitle")}
      >
        <div className="ps-modal-header">
          <div className="ps-transfer-offer-head">
            <span className="ps-transfer-offer-icon" aria-hidden="true">
              <Wifi size={18} strokeWidth={1.8} />
            </span>
            <div className="ps-transfer-offer-head-text">
              <div className="ps-transfer-offer-title-row">
                <h2 className="ps-modal-title">{t("transfer.incomingTitle")}</h2>
                {counterLabel && (
                  <span className="ps-transfer-offer-counter">{counterLabel}</span>
                )}
              </div>
              <p className="ps-transfer-offer-sender">{senderLine}</p>
            </div>
          </div>
          <button
            type="button"
            className="ps-icon-btn"
            disabled={busy}
            onClick={() => {
              handleDecline().catch(() => {});
            }}
            aria-label={t("common.close")}
          >
            <X size={17} />
          </button>
        </div>

        <div className="ps-modal-body ps-transfer-offer-body">
          <div className="ps-transfer-offer-card">
            <div className="ps-transfer-offer-cover">
              <SafeImage
                src={offer.cover_url}
                alt={offer.title}
                className="ps-tile-art"
                fallback={
                  <div
                    className="ps-tile-monogram"
                    style={{ background: gradient.background, fontSize: 18 }}
                  >
                    {gradient.monogram}
                  </div>
                }
              />
            </div>

            <div className="ps-transfer-offer-info">
              <div className="ps-transfer-offer-game-title">{offer.title}</div>
              <div className="ps-transfer-offer-meta">
                <span className="ps-transfer-meta-chip">v{offer.version}</span>
                <span className="ps-transfer-meta-chip">
                  {formatBytes(offer.size_bytes)}
                </span>
                <span className="ps-transfer-meta-chip strong">
                  {t("transfer.lanDirectBadge")}
                </span>
              </div>
              <div className="ps-transfer-offer-origin">{offer.sender_name}</div>
            </div>
          </div>

          {libraryFolders.length > 0 && (
            <div className="ps-transfer-folder-section">
              <div className="ps-transfer-folder-heading">
                {t("transfer.chooseDrive")}
              </div>
              <div className="ps-transfer-folder-grid" role="radiogroup" aria-label={t("transfer.chooseDrive")}>
                {libraryFolders.map((folder, idx) => {
                  const selected = folder.folder_id === selectedFolder?.folder_id;
                  const enough =
                    offer.size_bytes <= 0 || folder.free_bytes >= offer.size_bytes;
                  const isFocused =
                    focusArea === "folders" && folderFocusIdx === idx;
                  return (
                    <button
                      key={folder.folder_id}
                      type="button"
                      role="radio"
                      aria-checked={selected}
                      disabled={busy}
                      className={`ps-transfer-folder-pill ${selected ? "selected" : ""} ${isFocused ? "focused" : ""} ${!enough ? "low-space" : ""}`}
                      onMouseEnter={() => {
                        setFolderFocusIdx(idx);
                      }}
                      onClick={() => {
                        playFocusTick();
                        setSelectedFolderId(folder.folder_id);
                        setFolderFocusIdx(idx);
                      }}
                    >
                      <span className="ps-transfer-folder-pill-top">
                        <span className="ps-transfer-folder-pill-name">
                          <HardDrive size={14} strokeWidth={1.8} />
                          <span>{folder.label}</span>
                        </span>
                        {selected && (
                          <span className="ps-transfer-folder-check" aria-hidden="true">
                            <Check size={11} strokeWidth={2.5} />
                          </span>
                        )}
                      </span>
                      <span className="ps-transfer-folder-pill-free">
                        {formatBytes(folder.free_bytes)} {t("transfer.freeSpace")}
                      </span>
                    </button>
                  );
                })}
              </div>
            </div>
          )}

          {insufficientSpace && (
            <div className="ps-alert-danger">
              <AlertTriangle size={15} style={{ flexShrink: 0, marginTop: 1 }} />
              <span>{t("transfer.insufficientSpace")}</span>
            </div>
          )}
        </div>

        <div className="ps-modal-footer ps-transfer-offer-footer">
          <button
            type="button"
            className={`ps-btn ps-btn-ghost ${focusArea === "actions" && actionFocusIdx === 0 ? "focused" : ""}`}
            disabled={busy}
            onMouseEnter={() => {
              setFocusArea("actions");
              setActionFocusIdx(0);
            }}
            onClick={() => {
              handleDecline().catch(() => {});
            }}
          >
            <span>
              {busyAction === "decline"
                ? t("transfer.declining")
                : t("transfer.decline")}
            </span>
          </button>

          <button
            type="button"
            className={`ps-btn ps-btn-primary ${focusArea === "actions" && actionFocusIdx === 1 ? "focused" : ""}`}
            disabled={busy || insufficientSpace}
            onMouseEnter={() => {
              setFocusArea("actions");
              setActionFocusIdx(1);
            }}
            onClick={() => {
              handleAccept().catch(() => {});
            }}
          >
            <Download size={15} strokeWidth={2} />
            <span>
              {busyAction === "accept"
                ? t("transfer.accepting")
                : t("transfer.acceptInstall")}
            </span>
          </button>
        </div>
      </div>
    </div>
  );
}
