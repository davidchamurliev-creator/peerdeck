import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ArrowDownToLine, ChevronLeft } from "lucide-react";
import { getCoverGradient } from "../utils/format";
import type { NavigationHandlers, UnifiedGameItem } from "./HomeView";
import { SafeImage } from "./SafeImage";

type LibraryFilter = "all" | "installed" | "favorites";

interface AllGamesViewProps {
  open: boolean;
  navActive?: boolean;
  games: UnifiedGameItem[];
  onRegisterModalNav?: (handlers: NavigationHandlers | null) => void;
  onClose: () => void;
  onSelectGame: (game: UnifiedGameItem) => void;
}

export function AllGamesView({
  open,
  navActive = open,
  games,
  onRegisterModalNav,
  onClose,
  onSelectGame
}: AllGamesViewProps) {
  const [filter, setFilter] = useState<LibraryFilter>("all");
  const [query, setQuery] = useState("");
  const [focusedIdx, setFocusedIdx] = useState(0);

  const gridRef = useRef<HTMLDivElement | null>(null);
  const cardRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const wasOpenRef = useRef(false);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return games.filter((game) => {
      if (filter === "installed" && !game.installed) {
        return false;
      }
      if (filter === "favorites" && !game.installedRecord?.favorite) {
        return false;
      }
      if (q && !game.title.toLowerCase().includes(q)) {
        return false;
      }
      return true;
    });
  }, [games, filter, query]);

  useEffect(() => {
    if (open && !wasOpenRef.current) {
      setFocusedIdx(0);
    }
    wasOpenRef.current = open;
  }, [open]);

  useEffect(() => {
    setFocusedIdx((prev) => {
      if (filtered.length === 0) {
        return 0;
      }
      return Math.min(prev, filtered.length - 1);
    });
  }, [filtered.length]);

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

  const scrollCardIntoView = useCallback((idx: number) => {
    const node = cardRefs.current[idx];
    if (node) {
      node.scrollIntoView({ behavior: "smooth", block: "nearest" });
    }
  }, []);

  const moveFocus = useCallback(
    (nextIdx: number) => {
      if (filtered.length === 0) {
        return;
      }
      const clamped = Math.max(0, Math.min(filtered.length - 1, nextIdx));
      setFocusedIdx(clamped);
      scrollCardIntoView(clamped);
    },
    [filtered.length, scrollCardIntoView]
  );

  const navActionsRef = useRef<NavigationHandlers>({});
  navActionsRef.current = {
    onLeft: () => moveFocus(focusedIdx - 1),
    onRight: () => moveFocus(focusedIdx + 1),
    onUp: () => moveFocus(focusedIdx - getColumnCount()),
    onDown: () => moveFocus(focusedIdx + getColumnCount()),
    onConfirm: () => {
      const target = filtered[focusedIdx];
      if (target) {
        onSelectGame(target);
        onClose();
      }
    }
  };

  useEffect(() => {
    if (!navActive) {
      return;
    }
    onRegisterModalNav?.({
      onLeft: () => navActionsRef.current.onLeft?.(),
      onRight: () => navActionsRef.current.onRight?.(),
      onUp: () => navActionsRef.current.onUp?.(),
      onDown: () => navActionsRef.current.onDown?.(),
      onConfirm: () => navActionsRef.current.onConfirm?.()
    });
    return () => {
      onRegisterModalNav?.(null);
    };
  }, [navActive, onRegisterModalNav]);

  useEffect(() => {
    if (!navActive) {
      return;
    }
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented) {
        return;
      }
      const target = event.target as HTMLElement | null;
      const inField =
        target !== null &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT" ||
          target.isContentEditable);

      if (inField) {
        if (event.key === "ArrowDown" && filtered.length > 0) {
          event.preventDefault();
          target.blur();
          moveFocus(0);
        } else if (event.key === "Escape") {
          event.preventDefault();
          target.blur();
          onClose();
        }
        return;
      }

      if (filtered.length === 0) {
        return;
      }
      if (event.key === "ArrowLeft") {
        event.preventDefault();
        navActionsRef.current.onLeft?.();
      } else if (event.key === "ArrowRight") {
        event.preventDefault();
        navActionsRef.current.onRight?.();
      } else if (event.key === "ArrowUp") {
        event.preventDefault();
        navActionsRef.current.onUp?.();
      } else if (event.key === "ArrowDown") {
        event.preventDefault();
        navActionsRef.current.onDown?.();
      } else if (event.key === "Enter") {
        event.preventDefault();
        navActionsRef.current.onConfirm?.();
      }
    };

    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [navActive, filtered.length, moveFocus, onClose]);

  if (!open) {
    return null;
  }

  return (
    <div
      className="ps-fullscreen-overlay"
      role="dialog"
      aria-modal="true"
      aria-label="Game Library"
    >
      <div className="ps-overlay-header">
        <div style={{ display: "flex", alignItems: "center", gap: 24 }}>
          <button type="button" className="ps-back-btn" onClick={onClose}>
            <ChevronLeft size={20} strokeWidth={1.8} />
            <span>Games</span>
          </button>
          <h1 className="ps-section-title">Game Library</h1>
        </div>

        <input
          className="ps-inline-input"
          style={{ width: 260, height: 38, fontSize: 14 }}
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          placeholder="Search library..."
          aria-label="Search library"
        />
      </div>

      <div className="ps-overlay-body">
        <div className="ps-sources-strip">
          {(
            [
              { id: "all", label: "All" },
              { id: "installed", label: "Installed" },
              { id: "favorites", label: "Favorites" }
            ] as const
          ).map((item) => (
            <div
              key={item.id}
              className={`ps-source-chip ${filter === item.id ? "active" : ""}`}
            >
              <button
                type="button"
                className="ps-source-chip-btn"
                onClick={() => setFilter(item.id)}
              >
                <span>{item.label}</span>
              </button>
            </div>
          ))}
        </div>

        {filtered.length === 0 ? (
          <div style={{ padding: "72px 0", textAlign: "center", color: "var(--ps-text-secondary)" }}>
            No games found in this view.
          </div>
        ) : (
          <div ref={gridRef} className="ps-poster-grid">
            {filtered.map((game, idx) => {
              const gradient = getCoverGradient(game.title);
              const isFocused = navActive && idx === focusedIdx;
              return (
                <button
                  key={game.key}
                  ref={(el) => {
                    cardRefs.current[idx] = el;
                  }}
                  type="button"
                  className={`ps-poster-card ${isFocused ? "focused" : ""}`}
                  onMouseEnter={() => setFocusedIdx(idx)}
                  onClick={() => {
                    setFocusedIdx(idx);
                    onSelectGame(game);
                    onClose();
                  }}
                >
                  <div className="ps-poster-thumb">
                    <SafeImage
                      src={game.coverUrl}
                      alt={game.title}
                      className="ps-tile-art"
                      fallback={
                        <div
                          className="ps-tile-monogram"
                          style={{ background: gradient.background }}
                        >
                          {gradient.monogram}
                        </div>
                      }
                    />
                    {!game.installed && (
                      <span className="ps-tile-download-glyph" aria-hidden="true">
                        <ArrowDownToLine size={13} strokeWidth={2} />
                      </span>
                    )}
                  </div>
                  <span className="ps-poster-title">{game.title}</span>
                </button>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}
