import { useMemo, useState } from "react";
import { ArrowDownToLine, ChevronLeft } from "lucide-react";
import { getCoverGradient } from "../utils/format";
import type { UnifiedGameItem } from "./HomeView";
import { SafeImage } from "./SafeImage";

type LibraryFilter = "all" | "installed" | "favorites";

interface AllGamesViewProps {
  open: boolean;
  games: UnifiedGameItem[];
  onClose: () => void;
  onSelectGame: (game: UnifiedGameItem) => void;
}

export function AllGamesView({
  open,
  games,
  onClose,
  onSelectGame
}: AllGamesViewProps) {
  const [filter, setFilter] = useState<LibraryFilter>("all");
  const [query, setQuery] = useState("");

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
          <div className="ps-poster-grid">
            {filtered.map((game) => {
              const gradient = getCoverGradient(game.title);
              return (
                <button
                  key={game.key}
                  type="button"
                  className="ps-poster-card"
                  onClick={() => {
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
