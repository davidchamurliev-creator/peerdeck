import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Check, Download, FileDown, SlidersHorizontal, X } from "lucide-react";
import * as api from "../api/client";
import type {
  DownloadView,
  LocalTorrentInspectView
} from "../types/opendepot";
import { formatBytes } from "../utils/format";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import { playBackTick, playConfirmChime, playFocusTick } from "../utils/sound";
import type { LocalOverlayHandlers } from "./HomeView";

interface LocalTorrentModalProps {
  filePath?: string | null;
  initialTorrentPath?: string | null;
  smartRepackFilter?: boolean;
  preferredRepackLanguages?: string[];
  lang?: ResolvedUiLanguage;
  onRegisterLocalOverlay?: (handlers: LocalOverlayHandlers | null) => void;
  onClose: () => void;
  onInstalled: (download: DownloadView) => Promise<void> | void;
}

export function LocalTorrentModal({
  filePath = null,
  initialTorrentPath = null,
  smartRepackFilter = true,
  preferredRepackLanguages,
  lang = "en",
  onRegisterLocalOverlay,
  onClose,
  onInstalled
}: LocalTorrentModalProps) {
  const activeFilePath = filePath ?? initialTorrentPath;
  const t = createTranslator(lang);
  const [inspect, setInspect] = useState<LocalTorrentInspectView | null>(null);
  const [loading, setLoading] = useState(false);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);
  const [title, setTitle] = useState("");
  const [smartOn, setSmartOn] = useState(smartRepackFilter);
  const [selectedIndices, setSelectedIndices] = useState<number[]>([]);
  const [installing, setInstalling] = useState(false);
  const reqIdRef = useRef(0);
  const installingRef = useRef(false);
  installingRef.current = installing;

  useEffect(() => {
    if (!activeFilePath) {
      setInspect(null);
      setLoading(false);
      setErrorMessage(null);
      setTitle("");
      setSelectedIndices([]);
      setInstalling(false);
      return;
    }

    const reqId = reqIdRef.current + 1;
    reqIdRef.current = reqId;
    setLoading(true);
    setErrorMessage(null);
    setInspect(null);
    setSmartOn(smartRepackFilter);

    api
      .inspectLocalTorrentFile(activeFilePath, preferredRepackLanguages)
      .then((result) => {
        if (reqIdRef.current !== reqId) {
          return;
        }
        setInspect(result);
        setTitle(result.name);
        const initialSelected = result.files
          .filter((entry) => (smartRepackFilter ? entry.recommended_selected : true))
          .map((entry) => entry.index);
        setSelectedIndices(initialSelected);
      })
      .catch((error) => {
        if (reqIdRef.current !== reqId) {
          return;
        }
        setErrorMessage(
          error instanceof Error ? error.message : t("torrent.inspectError")
        );
      })
      .finally(() => {
        if (reqIdRef.current === reqId) {
          setLoading(false);
        }
      });
  }, [activeFilePath, smartRepackFilter, preferredRepackLanguages]);

  const selectedSet = useMemo(() => new Set(selectedIndices), [selectedIndices]);

  const sizeStats = useMemo(() => {
    const files = inspect?.files ?? [];
    let selectedBytes = 0;
    let skippedBytes = 0;
    for (const entry of files) {
      if (selectedSet.has(entry.index)) {
        selectedBytes += entry.size_bytes;
      } else {
        skippedBytes += entry.size_bytes;
      }
    }
    const totalBytes = inspect?.total_size_bytes ?? selectedBytes + skippedBytes;
    return { totalBytes, selectedBytes, skippedBytes };
  }, [inspect, selectedSet]);

  const handleToggleSmart = useCallback(() => {
    if (!inspect) {
      return;
    }
    playFocusTick();
    const nextSmart = !smartOn;
    setSmartOn(nextSmart);
    const nextIndices = inspect.files
      .filter((entry) => (nextSmart ? entry.recommended_selected : true))
      .map((entry) => entry.index);
    setSelectedIndices(nextIndices);
  }, [inspect, smartOn]);

  const handleToggleFile = useCallback((fileIndex: number) => {
    playFocusTick();
    setSelectedIndices((prev) =>
      prev.includes(fileIndex)
        ? prev.filter((idx) => idx !== fileIndex)
        : [...prev, fileIndex]
    );
  }, []);

  const handleSelectAll = useCallback(() => {
    if (!inspect) {
      return;
    }
    playFocusTick();
    setSmartOn(false);
    setSelectedIndices(inspect.files.map((entry) => entry.index));
  }, [inspect]);

  const handleInstall = useCallback(async () => {
    if (!activeFilePath || !inspect || selectedIndices.length === 0 || installing) {
      return;
    }
    setInstalling(true);
    setErrorMessage(null);
    try {
      const resolvedTitle = title.trim() || inspect.name;
      const download = await api.installLocalTorrentFile(
        activeFilePath,
        resolvedTitle,
        null,
        selectedIndices
      );
      playConfirmChime();
      await onInstalled(download);
      onClose();
    } catch (error) {
      setErrorMessage(
        error instanceof Error ? error.message : t("torrent.installError")
      );
    } finally {
      setInstalling(false);
    }
  }, [activeFilePath, inspect, selectedIndices, installing, title, onInstalled, onClose]);

  const handleSafeClose = useCallback(() => {
    if (installingRef.current) {
      return;
    }
    playBackTick();
    onClose();
  }, [onClose]);

  const installActionRef = useRef(handleInstall);
  installActionRef.current = handleInstall;
  const closeActionRef = useRef(handleSafeClose);
  closeActionRef.current = handleSafeClose;

  useEffect(() => {
    if (!activeFilePath) {
      return;
    }
    onRegisterLocalOverlay?.({
      dismiss: () => closeActionRef.current(),
      onConfirm: () => {
        installActionRef.current().catch(() => {});
      }
    });
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        closeActionRef.current();
      }
    };
    window.addEventListener("keydown", handleKeyDown, true);
    return () => {
      window.removeEventListener("keydown", handleKeyDown, true);
      onRegisterLocalOverlay?.(null);
    };
  }, [activeFilePath, onRegisterLocalOverlay]);

  if (!activeFilePath) {
    return null;
  }

  const fileLeaf =
    activeFilePath.replace(/\\/g, "/").split("/").filter(Boolean).pop() ?? activeFilePath;

  return (
    <div className="ps-modal-backdrop" onClick={handleSafeClose}>
      <div
        className="ps-modal wide"
        onClick={(event) => event.stopPropagation()}
        role="dialog"
        aria-modal="true"
        aria-label={t("torrent.modalTitle")}
      >
        <div className="ps-modal-header">
          <div style={{ minWidth: 0 }}>
            <h2
              className="ps-modal-title"
              style={{ display: "flex", alignItems: "center", gap: 10 }}
            >
              <FileDown size={19} strokeWidth={1.7} />
              <span>{t("torrent.modalTitle")}</span>
            </h2>
            <div
              className="ps-modal-subtitle ps-mono"
              style={{
                overflow: "hidden",
                textOverflow: "ellipsis",
                whiteSpace: "nowrap"
              }}
              title={activeFilePath}
            >
              {fileLeaf}
            </div>
          </div>
          <button
            type="button"
            className="ps-icon-btn"
            disabled={installing}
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
          {loading ? (
            <div className="ps-repack-picker-empty" style={{ padding: "36px 0", textAlign: "center" }}>
              {t("sheet.inspectingFiles")}
            </div>
          ) : inspect ? (
            <>
              <div className="ps-field">
                <label className="ps-label" htmlFor="ps-local-torrent-title">
                  {t("torrent.titleLabel")}
                </label>
                <input
                  id="ps-local-torrent-title"
                  className="ps-input"
                  value={title}
                  onChange={(event) => setTitle(event.target.value)}
                  placeholder={t("torrent.titlePlaceholder")}
                />
              </div>

              <div className="ps-torrent-stats-row">
                <div className="ps-torrent-stat-pill">
                  <span className="ps-torrent-stat-label">{t("torrent.totalSize")}</span>
                  <span className="ps-torrent-stat-val">
                    {formatBytes(sizeStats.totalBytes)}
                  </span>
                </div>
                <div className="ps-torrent-stat-pill">
                  <span className="ps-torrent-stat-label">{t("sheet.selected")}</span>
                  <span className="ps-torrent-stat-val">
                    {formatBytes(sizeStats.selectedBytes)}
                  </span>
                </div>
                <div className="ps-torrent-stat-pill">
                  <span className="ps-torrent-stat-label">{t("sheet.skipped")}</span>
                  <span className="ps-torrent-stat-val">
                    {formatBytes(sizeStats.skippedBytes)}
                  </span>
                </div>
                {inspect.infohash && (
                  <div className="ps-torrent-stat-pill">
                    <span className="ps-torrent-stat-label">{t("torrent.infohash")}</span>
                    <span className="ps-torrent-stat-val ps-mono">
                      {inspect.infohash.slice(0, 12)}
                    </span>
                  </div>
                )}
              </div>

              <div className="ps-repack-picker ps-torrent-modal-picker">
                <div className="ps-repack-picker-head">
                  <span className="ps-repack-picker-title">
                    {t("sheet.selectFiles")} ({selectedIndices.length} / {inspect.files.length})
                  </span>
                  <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                    <button
                      type="button"
                      className={`ps-btn ps-btn-sm ${smartOn ? "ps-btn-primary" : ""}`}
                      disabled={inspect.files.length === 0}
                      onClick={handleToggleSmart}
                    >
                      <SlidersHorizontal size={13} />
                      <span>{t("sheet.smartFilter")}</span>
                    </button>
                    <button
                      type="button"
                      className="ps-btn ps-btn-ghost ps-btn-sm"
                      disabled={
                        inspect.files.length === 0 ||
                        selectedIndices.length === inspect.files.length
                      }
                      onClick={handleSelectAll}
                    >
                      <span>{t("common.selectAll")}</span>
                    </button>
                  </div>
                </div>

                {inspect.files.length === 0 ? (
                  <div className="ps-repack-picker-empty">
                    {t("sheet.noFilesReported")}
                  </div>
                ) : (
                  <div
                    className="ps-repack-file-list"
                    style={{ maxHeight: 280 }}
                  >
                    {inspect.files.map((file) => {
                      const checked = selectedSet.has(file.index);
                      return (
                        <button
                          key={file.index}
                          type="button"
                          className={`ps-repack-file-row ${checked ? "selected" : ""}`}
                          onClick={() => handleToggleFile(file.index)}
                          aria-pressed={checked}
                        >
                          <span
                            className={`ps-repack-check ${checked ? "checked" : ""}`}
                            aria-hidden="true"
                          >
                            {checked && <Check size={11} strokeWidth={2.4} />}
                          </span>
                          <span className="ps-repack-file-path" title={file.path}>
                            {file.path}
                          </span>
                          {file.is_optional_repack && (
                            <span className="ps-repack-opt-tag">
                              {file.detected_language
                                ? `${t("sheet.optional")}, ${file.detected_language}`
                                : t("sheet.optional")}
                            </span>
                          )}
                          <span className="ps-repack-file-size">
                            {formatBytes(file.size_bytes)}
                          </span>
                        </button>
                      );
                    })}
                  </div>
                )}
              </div>
            </>
          ) : null}

          {errorMessage && <div className="ps-alert-danger">{errorMessage}</div>}
        </div>

        <div className="ps-modal-footer">
          <button
            type="button"
            className="ps-btn ps-btn-ghost"
            onClick={onClose}
            disabled={installing}
          >
            {t("common.cancel")}
          </button>
          <button
            type="button"
            className="ps-btn ps-btn-primary"
            disabled={
              loading || !inspect || selectedIndices.length === 0 || installing
            }
            onClick={() => {
              handleInstall().catch(() => {});
            }}
          >
            <Download size={15} />
            <span>
              {installing ? t("sheet.installing") : t("sheet.installSelected")}
            </span>
          </button>
        </div>
      </div>
    </div>
  );
}
