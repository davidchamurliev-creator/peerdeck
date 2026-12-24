import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Download, FileJson, HardDrive, Link2, X } from "lucide-react";
import * as api from "../api/client";
import type {
  CollectionImportResult,
  DeepLinkPayloadView,
  DownloadView,
  LibraryFolderView
} from "../types/opendepot";
import { formatBytes } from "../utils/format";
import { triggerGamepadHaptic } from "../utils/haptics";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import { playBackTick, playConfirmChime } from "../utils/sound";
import type { LocalOverlayHandlers } from "./HomeView";

interface DeepLinkModalProps {
  payload: DeepLinkPayloadView | null;
  folders: LibraryFolderView[];
  lang?: ResolvedUiLanguage;
  onRegisterLocalOverlay?: (handlers: LocalOverlayHandlers | null) => void;
  onClose: () => void;
  onMagnetInstalled: (download: DownloadView) => Promise<void> | void;
  onCollectionImported?: (result: CollectionImportResult) => Promise<void> | void;
  onOpenStore?: () => void;
}

function parseMagnetMeta(uri: string): { displayName: string; infohash: string } {
  let displayName = "";
  let infohash = "";
  try {
    const queryIdx = uri.indexOf("?");
    if (queryIdx >= 0) {
      const params = new URLSearchParams(uri.slice(queryIdx + 1));
      const dn = params.get("dn");
      if (dn && dn.trim()) {
        displayName = dn.trim();
      }
      const xts = params.getAll("xt");
      for (const xt of xts) {
        const match = xt.match(/urn:btih:([a-zA-Z0-9]+)/i);
        if (match) {
          infohash = match[1].toLowerCase();
          break;
        }
      }
    }
  } catch {
    void 0;
  }
  if (!infohash) {
    const fallback = uri.match(/urn:btih:([a-zA-Z0-9]+)/i);
    if (fallback) {
      infohash = fallback[1].toLowerCase();
    }
  }
  return {
    displayName: displayName || (infohash ? `Magnet ${infohash.slice(0, 12)}` : "Magnet Release"),
    infohash
  };
}

export function DeepLinkModal({
  payload,
  folders,
  lang = "en",
  onRegisterLocalOverlay,
  onClose,
  onMagnetInstalled,
  onCollectionImported,
  onOpenStore
}: DeepLinkModalProps) {
  const t = createTranslator(lang);
  const defaultFolderId = useMemo(
    () =>
      folders.find((f) => f.is_default)?.folder_id ??
      folders[0]?.folder_id ??
      "",
    [folders]
  );
  const [selectedFolderId, setSelectedFolderId] = useState(defaultFolderId);
  const [submitting, setSubmitting] = useState(false);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);
  const submittingRef = useRef(false);
  submittingRef.current = submitting;

  useEffect(() => {
    setSelectedFolderId(defaultFolderId);
    setErrorMessage(null);
    setSubmitting(false);
  }, [payload?.raw, defaultFolderId]);

  const magnetMeta = useMemo(
    () => (payload?.kind === "magnet" ? parseMagnetMeta(payload.value) : null),
    [payload]
  );

  const handleConfirm = useCallback(async () => {
    if (!payload || submittingRef.current) {
      return;
    }
    setSubmitting(true);
    setErrorMessage(null);
    try {
      if (payload.kind === "magnet") {
        const download = await api.installExternalGame(
          payload.value,
          0,
          selectedFolderId || null,
          null
        );
        playConfirmChime();
        triggerGamepadHaptic("confirm");
        await onMagnetInstalled(download);
        onClose();
        return;
      }
      if (payload.kind === "json_source") {
        const imported = await api.importCollectionJson(payload.value);
        playConfirmChime();
        triggerGamepadHaptic("confirm");
        await onCollectionImported?.(imported);
        onClose();
      }
    } catch (error) {
      setErrorMessage(
        error instanceof Error ? error.message : "Unable to process link."
      );
    } finally {
      setSubmitting(false);
    }
  }, [
    payload,
    selectedFolderId,
    onMagnetInstalled,
    onCollectionImported,
    onClose
  ]);

  const handleSafeClose = useCallback(() => {
    if (submittingRef.current) {
      return;
    }
    playBackTick();
    onClose();
  }, [onClose]);

  const confirmRef = useRef(handleConfirm);
  confirmRef.current = handleConfirm;
  const closeRef = useRef(handleSafeClose);
  closeRef.current = handleSafeClose;

  useEffect(() => {
    if (!payload) {
      return;
    }
    onRegisterLocalOverlay?.({
      dismiss: () => closeRef.current(),
      onConfirm: () => {
        confirmRef.current().catch(() => {});
      }
    });
    const handleKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        closeRef.current();
      }
    };
    window.addEventListener("keydown", handleKey, true);
    return () => {
      window.removeEventListener("keydown", handleKey, true);
      onRegisterLocalOverlay?.(null);
    };
  }, [payload, onRegisterLocalOverlay]);

  if (!payload) {
    return null;
  }

  const isMagnet = payload.kind === "magnet";
  const fileLeaf =
    payload.value.replace(/\\/g, "/").split("/").filter(Boolean).pop() ??
    payload.value;

  return (
    <div className="ps-modal-backdrop" onClick={handleSafeClose}>
      <div
        className="ps-modal ps-deeplink-modal"
        onClick={(event) => event.stopPropagation()}
        role="dialog"
        aria-modal="true"
        aria-label={isMagnet ? t("deeplink.magnetTitle") : t("deeplink.jsonSourceTitle")}
      >
        <div className="ps-modal-header">
          <div style={{ minWidth: 0 }}>
            <h2
              className="ps-modal-title"
              style={{ display: "flex", alignItems: "center", gap: 10 }}
            >
              {isMagnet ? (
                <Link2 size={18} strokeWidth={1.75} />
              ) : (
                <FileJson size={18} strokeWidth={1.75} />
              )}
              <span>
                {isMagnet
                  ? t("deeplink.magnetTitle")
                  : t("deeplink.jsonSourceTitle")}
              </span>
            </h2>
            <div className="ps-modal-subtitle">
              {isMagnet
                ? t("deeplink.magnetSubtitle")
                : t("deeplink.jsonSourceSubtitle")}
            </div>
          </div>
          <button
            type="button"
            className="ps-icon-btn"
            disabled={submitting}
            onClick={handleSafeClose}
            aria-label={t("common.close")}
          >
            <X size={17} />
          </button>
        </div>

        <div
          className="ps-modal-body"
          style={{ display: "flex", flexDirection: "column", gap: 16 }}
        >
          {isMagnet && magnetMeta ? (
            <>
              <div className="ps-deeplink-summary">
                <div className="ps-deeplink-row">
                  <span className="ps-deeplink-key">{t("deeplink.nameLabel")}</span>
                  <span className="ps-deeplink-val">{magnetMeta.displayName}</span>
                </div>
                {magnetMeta.infohash && (
                  <div className="ps-deeplink-row">
                    <span className="ps-deeplink-key">{t("deeplink.infohashLabel")}</span>
                    <span className="ps-deeplink-val ps-mono">
                      {magnetMeta.infohash}
                    </span>
                  </div>
                )}
              </div>

              {folders.length > 0 && (
                <div className="ps-field">
                  <label className="ps-label" htmlFor="ps-deeplink-folder">
                    <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                      <HardDrive size={13} />
                      <span>{t("deeplink.targetFolder")}</span>
                    </span>
                  </label>
                  <select
                    id="ps-deeplink-folder"
                    className="ps-select"
                    value={selectedFolderId}
                    onChange={(event) => setSelectedFolderId(event.target.value)}
                    disabled={submitting}
                  >
                    {folders.map((folder) => (
                      <option key={folder.folder_id} value={folder.folder_id}>
                        {folder.label} ({formatBytes(folder.free_bytes)} {t("welcome.free")})
                      </option>
                    ))}
                  </select>
                </div>
              )}
            </>
          ) : (
            <div className="ps-deeplink-summary">
              <div className="ps-deeplink-row">
                <span className="ps-deeplink-key">JSON</span>
                <span className="ps-deeplink-val ps-mono" title={payload.value}>
                  {fileLeaf}
                </span>
              </div>
            </div>
          )}

          {errorMessage && <div className="ps-alert-danger">{errorMessage}</div>}
        </div>

        <div className="ps-modal-footer">
          <button
            type="button"
            className="ps-btn ps-btn-ghost"
            onClick={handleSafeClose}
            disabled={submitting}
          >
            {t("common.cancel")}
          </button>
          {!isMagnet && onOpenStore && (
            <button
              type="button"
              className="ps-btn"
              disabled={submitting}
              onClick={() => {
                onClose();
                onOpenStore();
              }}
            >
              <span>{t("deeplink.openInStore")}</span>
            </button>
          )}
          <button
            type="button"
            className="ps-btn ps-btn-primary"
            disabled={submitting}
            onClick={() => {
              handleConfirm().catch(() => {});
            }}
          >
            <Download size={15} />
            <span>
              {submitting
                ? isMagnet
                  ? t("sheet.installing")
                  : t("common.importing")
                : isMagnet
                ? t("deeplink.installNow")
                : t("deeplink.importAsCollection")}
            </span>
          </button>
        </div>
      </div>
    </div>
  );
}
