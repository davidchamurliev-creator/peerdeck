import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Award,
  Camera,
  ChevronLeft,
  ChevronRight,
  FolderOpen,
  Trash2,
  X
} from "lucide-react";
import * as api from "../api/client";
import type { MediaGalleryItemView } from "../types/opendepot";
import {
  formatBytes,
  formatCountLabel,
  formatDateOnly,
  formatDateTime
} from "../utils/format";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import { playBackTick, playConfirmChime, playFocusTick } from "../utils/sound";
import type { LocalOverlayHandlers } from "./HomeView";
import { SafeImage } from "./SafeImage";

type MediaFilterMode = "all" | "souvenirs";

interface MediaGalleryModalProps {
  open: boolean;
  lang?: ResolvedUiLanguage;
  onRegisterLocalOverlay: (handlers: LocalOverlayHandlers | null) => void;
  onClose: () => void;
  onMediaChanged?: () => void;
  onNotify: (tone: "info" | "success" | "error", message: string) => void;
}

export function MediaGalleryModal({
  open,
  lang = "en",
  onRegisterLocalOverlay,
  onClose,
  onMediaChanged,
  onNotify
}: MediaGalleryModalProps) {
  const t = createTranslator(lang);
  const [items, setItems] = useState<MediaGalleryItemView[]>([]);
  const [loading, setLoading] = useState(false);
  const [filterMode, setFilterMode] = useState<MediaFilterMode>("all");
  const [gameFilter, setGameFilter] = useState<string>("all");
  const [focusedIdx, setFocusedIdx] = useState(0);
  const [lightboxIdx, setLightboxIdx] = useState<number | null>(null);
  const [deletingId, setDeletingId] = useState<string | null>(null);

  const gridRef = useRef<HTMLDivElement | null>(null);
  const cardRefs = useRef<Array<HTMLButtonElement | null>>([]);

  const loadGallery = useCallback(async () => {
    setLoading(true);
    try {
      const loaded = await api.listAllMediaGallery();
      setItems(loaded);
    } catch (error) {
      setItems([]);
      onNotify(
        "error",
        error instanceof Error ? error.message : "Failed to load media gallery."
      );
    } finally {
      setLoading(false);
    }
  }, [onNotify]);

  useEffect(() => {
    if (!open) {
      setLightboxIdx(null);
      setDeletingId(null);
      return;
    }
    setFilterMode("all");
    setGameFilter("all");
    setFocusedIdx(0);
    setLightboxIdx(null);
    loadGallery().catch(() => {});
  }, [open, loadGallery]);

  const souvenirCount = useMemo(
    () => items.filter((item) => item.is_trophy_souvenir).length,
    [items]
  );

  const distinctGames = useMemo(() => {
    const map = new Map<string, { gameId: string; title: string; count: number }>();
    for (const item of items) {
      const existing = map.get(item.game_id);
      if (existing) {
        existing.count += 1;
      } else {
        map.set(item.game_id, {
          gameId: item.game_id,
          title: item.game_title || item.game_id,
          count: 1
        });
      }
    }
    return Array.from(map.values()).sort((a, b) => a.title.localeCompare(b.title));
  }, [items]);

  useEffect(() => {
    if (
      gameFilter !== "all" &&
      !distinctGames.some((entry) => entry.gameId === gameFilter)
    ) {
      setGameFilter("all");
    }
  }, [gameFilter, distinctGames]);

  const filteredItems = useMemo(() => {
    return items.filter((item) => {
      if (filterMode === "souvenirs" && !item.is_trophy_souvenir) {
        return false;
      }
      if (gameFilter !== "all" && item.game_id !== gameFilter) {
        return false;
      }
      return true;
    });
  }, [items, filterMode, gameFilter]);

  useEffect(() => {
    setFocusedIdx((prev) =>
      filteredItems.length === 0 ? 0 : Math.min(prev, filteredItems.length - 1)
    );
    setLightboxIdx((prev) => {
      if (prev === null) {
        return null;
      }
      if (filteredItems.length === 0) {
        return null;
      }
      return Math.min(prev, filteredItems.length - 1);
    });
  }, [filteredItems.length]);

  useEffect(() => {
    if (!open || lightboxIdx !== null || filteredItems.length === 0) {
      return;
    }
    const node = cardRefs.current[focusedIdx];
    if (node) {
      node.scrollIntoView({ behavior: "smooth", block: "nearest" });
    }
  }, [open, lightboxIdx, focusedIdx, filteredItems.length]);

  const getColumnCount = useCallback(() => {
    if (!gridRef.current) {
      return 1;
    }
    const cols = window
      .getComputedStyle(gridRef.current)
      .gridTemplateColumns.trim()
      .split(/\s+/)
      .filter(Boolean).length;
    return Math.max(1, cols);
  }, []);

  const handleRevealInFolder = useCallback(
    async (item: MediaGalleryItemView) => {
      try {
        await api.openMediaItemFolder(item.file_path);
        onNotify("info", `${t("media.revealedToast")}: ${item.file_name}`);
      } catch (error) {
        onNotify(
          "error",
          error instanceof Error ? error.message : "Unable to open folder."
        );
      }
    },
    [onNotify, t]
  );

  const handleDeleteCapture = useCallback(
    async (item: MediaGalleryItemView) => {
      if (deletingId !== null) {
        return;
      }
      setDeletingId(item.id);
      try {
        await api.deleteScreenshot(item.game_id, item.id);
        playBackTick();
        setItems((prev) => prev.filter((entry) => entry.id !== item.id));
        onMediaChanged?.();
        onNotify("info", t("media.deletedToast"));
      } catch (error) {
        onNotify(
          "error",
          error instanceof Error ? error.message : "Unable to delete capture."
        );
      } finally {
        setDeletingId(null);
      }
    },
    [deletingId, onMediaChanged, onNotify, t]
  );

  const dismissHandler = useCallback(() => {
    playBackTick();
    if (lightboxIdx !== null) {
      setLightboxIdx(null);
    } else {
      onClose();
    }
  }, [lightboxIdx, onClose]);

  const navActionsRef = useRef<LocalOverlayHandlers>({
    dismiss: () => {}
  });
  navActionsRef.current = {
    dismiss: dismissHandler,
    onPrev: () => {
      if (lightboxIdx !== null) {
        setLightboxIdx((prev) => {
          if (prev === null) {
            return null;
          }
          const next = Math.max(0, prev - 1);
          if (next !== prev) {
            playFocusTick();
          }
          return next;
        });
        return;
      }
      if (filteredItems.length === 0) {
        return;
      }
      setFocusedIdx((prev) => {
        const next = Math.max(0, prev - 1);
        if (next !== prev) {
          playFocusTick();
        }
        return next;
      });
    },
    onNext: () => {
      if (lightboxIdx !== null) {
        setLightboxIdx((prev) => {
          if (prev === null) {
            return null;
          }
          const next = Math.min(filteredItems.length - 1, prev + 1);
          if (next !== prev) {
            playFocusTick();
          }
          return next;
        });
        return;
      }
      if (filteredItems.length === 0) {
        return;
      }
      setFocusedIdx((prev) => {
        const next = Math.min(filteredItems.length - 1, prev + 1);
        if (next !== prev) {
          playFocusTick();
        }
        return next;
      });
    },
    onUp: () => {
      if (lightboxIdx !== null || filteredItems.length === 0) {
        return;
      }
      const cols = getColumnCount();
      setFocusedIdx((prev) => {
        const next = Math.max(0, prev - cols);
        if (next !== prev) {
          playFocusTick();
        }
        return next;
      });
    },
    onDown: () => {
      if (lightboxIdx !== null || filteredItems.length === 0) {
        return;
      }
      const cols = getColumnCount();
      setFocusedIdx((prev) => {
        const next = Math.min(filteredItems.length - 1, prev + cols);
        if (next !== prev) {
          playFocusTick();
        }
        return next;
      });
    },
    onConfirm: () => {
      if (lightboxIdx !== null) {
        playBackTick();
        setLightboxIdx(null);
        return;
      }
      if (filteredItems[focusedIdx]) {
        playConfirmChime();
        setLightboxIdx(focusedIdx);
      }
    }
  };

  useEffect(() => {
    if (!open) {
      return;
    }
    onRegisterLocalOverlay({
      dismiss: () => navActionsRef.current.dismiss(),
      onPrev: () => navActionsRef.current.onPrev?.(),
      onNext: () => navActionsRef.current.onNext?.(),
      onUp: () => navActionsRef.current.onUp?.(),
      onDown: () => navActionsRef.current.onDown?.(),
      onConfirm: () => navActionsRef.current.onConfirm?.()
    });

    const handleKeyDown = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      const inSelect = target !== null && target.tagName === "SELECT";
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        navActionsRef.current.dismiss();
      } else if (inSelect) {
        return;
      } else if (event.key === "ArrowLeft") {
        event.preventDefault();
        event.stopPropagation();
        navActionsRef.current.onPrev?.();
      } else if (event.key === "ArrowRight") {
        event.preventDefault();
        event.stopPropagation();
        navActionsRef.current.onNext?.();
      } else if (event.key === "ArrowUp") {
        event.preventDefault();
        event.stopPropagation();
        navActionsRef.current.onUp?.();
      } else if (event.key === "ArrowDown") {
        event.preventDefault();
        event.stopPropagation();
        navActionsRef.current.onDown?.();
      } else if (event.key === "Enter") {
        if (
          target &&
          target.tagName === "BUTTON" &&
          !target.classList.contains("ps-media-card")
        ) {
          return;
        }
        event.preventDefault();
        event.stopPropagation();
        navActionsRef.current.onConfirm?.();
      }
    };

    window.addEventListener("keydown", handleKeyDown, true);
    return () => {
      window.removeEventListener("keydown", handleKeyDown, true);
      onRegisterLocalOverlay(null);
    };
  }, [open, onRegisterLocalOverlay]);

  if (!open) {
    return null;
  }

  const activeItem =
    lightboxIdx !== null ? filteredItems[lightboxIdx] ?? null : null;

  const summarySubtitle =
    items.length === 0
      ? t("media.subtitleEmpty")
      : `${formatCountLabel(
          items.length,
          lang,
          "capture",
          "captures",
          "снимок",
          "снимка",
          "снимков"
        )}, ${formatCountLabel(
          souvenirCount,
          lang,
          "trophy souvenir",
          "trophy souvenirs",
          "снимок приза",
          "снимка призов",
          "снимков призов"
        )}`;

  return (
    <div
      className="ps-modal-backdrop"
      onClick={() => {
        if (lightboxIdx !== null) {
          playBackTick();
          setLightboxIdx(null);
        } else {
          playBackTick();
          onClose();
        }
      }}
      role="presentation"
    >
      <div
        className="ps-modal wide ps-media-modal"
        role="dialog"
        aria-modal="true"
        aria-label={t("media.title")}
        onClick={(event) => event.stopPropagation()}
      >
        <div className="ps-modal-header">
          <div>
            <h2 className="ps-modal-title">{t("media.title")}</h2>
            <div className="ps-modal-subtitle">{summarySubtitle}</div>
          </div>
          <button
            type="button"
            className="ps-icon-btn"
            onClick={() => {
              playBackTick();
              onClose();
            }}
            aria-label={t("common.close")}
          >
            <X size={17} />
          </button>
        </div>

        <div className="ps-media-toolbar">
          <div className="ps-media-filter-pills" role="tablist" aria-label={t("media.title")}>
            <button
              type="button"
              role="tab"
              aria-selected={filterMode === "all"}
              className={`ps-store-filter-pill ${filterMode === "all" ? "active" : ""}`}
              onClick={() => {
                playFocusTick();
                setFilterMode("all");
                setFocusedIdx(0);
              }}
            >
              <span>
                {t("media.filterAll")} ({items.length})
              </span>
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={filterMode === "souvenirs"}
              className={`ps-store-filter-pill ${filterMode === "souvenirs" ? "active" : ""}`}
              onClick={() => {
                playFocusTick();
                setFilterMode("souvenirs");
                setFocusedIdx(0);
              }}
            >
              <Award size={13} strokeWidth={1.8} />
              <span>
                {t("media.filterSouvenirs")} ({souvenirCount})
              </span>
            </button>
          </div>

          {distinctGames.length > 1 && (
            <select
              className="ps-select ps-media-game-select"
              value={gameFilter}
              onChange={(event) => {
                setGameFilter(event.target.value);
                setFocusedIdx(0);
              }}
              aria-label={t("media.allGames")}
            >
              <option value="all">{t("media.allGames")}</option>
              {distinctGames.map((entry) => (
                <option key={entry.gameId} value={entry.gameId}>
                  {entry.title} ({entry.count})
                </option>
              ))}
            </select>
          )}
        </div>

        <div className="ps-modal-body ps-media-body">
          {loading ? (
            <div className="ps-media-empty">
              <Camera size={26} strokeWidth={1.5} />
              <span>{t("media.loading")}</span>
            </div>
          ) : filteredItems.length === 0 ? (
            <div className="ps-media-empty">
              <Camera size={28} strokeWidth={1.5} />
              <span>
                {items.length === 0
                  ? t("media.emptyAll")
                  : t("media.emptyFiltered")}
              </span>
            </div>
          ) : (
            <div ref={gridRef} className="ps-media-grid" role="list">
              {filteredItems.map((item, idx) => {
                const isFocused = lightboxIdx === null && focusedIdx === idx;
                return (
                  <button
                    key={item.id}
                    ref={(el) => {
                      cardRefs.current[idx] = el;
                    }}
                    type="button"
                    role="listitem"
                    className={`ps-media-card ${isFocused ? "focused" : ""}`}
                    onMouseEnter={() => setFocusedIdx(idx)}
                    onClick={() => {
                      playConfirmChime();
                      setFocusedIdx(idx);
                      setLightboxIdx(idx);
                    }}
                  >
                    <div className="ps-media-thumb">
                      <SafeImage
                        src={item.data_url}
                        alt={item.trophy_name || item.game_title || item.file_name}
                        className="ps-tile-art"
                      />
                      {item.is_trophy_souvenir && (
                        <span className="ps-media-trophy-badge">
                          <Award size={12} strokeWidth={1.9} />
                          <span>{t("media.trophyBadge")}</span>
                        </span>
                      )}
                    </div>
                    <div className="ps-media-caption">
                      <span className="ps-media-card-title">
                        {item.trophy_name
                          ? `${item.game_title}, ${item.trophy_name}`
                          : item.game_title}
                      </span>
                      <div className="ps-media-card-meta">
                        <span>
                          {item.width > 0 && item.height > 0
                            ? `${item.width}x${item.height}`
                            : formatBytes(item.size_bytes)}
                        </span>
                        <span>{formatDateOnly(item.captured_at, lang)}</span>
                      </div>
                    </div>
                  </button>
                );
              })}
            </div>
          )}
        </div>
      </div>

      {activeItem && lightboxIdx !== null && (
        <div
          className="ps-lightbox ps-media-lightbox"
          role="dialog"
          aria-modal="true"
          aria-label={activeItem.game_title}
          onClick={(event) => {
            event.stopPropagation();
            playBackTick();
            setLightboxIdx(null);
          }}
        >
          <img
            src={activeItem.data_url}
            alt={activeItem.trophy_name || activeItem.game_title || activeItem.file_name}
            onClick={(event) => event.stopPropagation()}
          />
          <div
            className="ps-lightbox-bar ps-media-lightbox-bar"
            onClick={(event) => event.stopPropagation()}
          >
            <div className="ps-lightbox-meta">
              <div className="ps-media-lightbox-title-row">
                <strong>{activeItem.game_title}</strong>
                {activeItem.is_trophy_souvenir && (
                  <span className="ps-media-lightbox-trophy">
                    <Award size={12} strokeWidth={1.9} />
                    <span>{activeItem.trophy_name || t("media.trophyBadge")}</span>
                  </span>
                )}
              </div>
              <span>
                {activeItem.width > 0 && activeItem.height > 0
                  ? `${activeItem.width}x${activeItem.height}, `
                  : ""}
                {formatBytes(activeItem.size_bytes)},{" "}
                {formatDateTime(activeItem.captured_at, lang)}
              </span>
            </div>

            <div className="ps-media-lightbox-actions">
              {filteredItems.length > 1 && (
                <>
                  <button
                    type="button"
                    className="ps-icon-btn"
                    disabled={lightboxIdx === 0}
                    onClick={() => {
                      playFocusTick();
                      setLightboxIdx((prev) =>
                        prev === null ? null : Math.max(0, prev - 1)
                      );
                    }}
                    aria-label={t("media.prev")}
                  >
                    <ChevronLeft size={16} />
                  </button>
                  <span className="ps-media-lightbox-counter">
                    {lightboxIdx + 1} / {filteredItems.length}
                  </span>
                  <button
                    type="button"
                    className="ps-icon-btn"
                    disabled={lightboxIdx === filteredItems.length - 1}
                    onClick={() => {
                      playFocusTick();
                      setLightboxIdx((prev) =>
                        prev === null
                          ? null
                          : Math.min(filteredItems.length - 1, prev + 1)
                      );
                    }}
                    aria-label={t("media.next")}
                  >
                    <ChevronRight size={16} />
                  </button>
                </>
              )}

              <button
                type="button"
                className="ps-btn ps-btn-sm"
                onClick={() => {
                  handleRevealInFolder(activeItem).catch(() => {});
                }}
              >
                <FolderOpen size={14} strokeWidth={1.8} />
                <span>{t("media.revealFolder")}</span>
              </button>

              <button
                type="button"
                className="ps-btn ps-btn-ghost ps-btn-sm ps-media-delete-btn"
                disabled={deletingId === activeItem.id}
                onClick={() => {
                  handleDeleteCapture(activeItem).catch(() => {});
                }}
              >
                <Trash2 size={14} strokeWidth={1.8} />
                <span>
                  {deletingId === activeItem.id
                    ? t("media.deleting")
                    : t("media.delete")}
                </span>
              </button>

              <button
                type="button"
                className="ps-icon-btn"
                onClick={() => {
                  playBackTick();
                  setLightboxIdx(null);
                }}
                aria-label={t("common.close")}
              >
                <X size={16} />
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
