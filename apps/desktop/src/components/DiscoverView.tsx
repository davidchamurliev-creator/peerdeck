import { useEffect, useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { CheckCircle2, HardDrive, RefreshCw, Search, ShieldCheck, Users } from "lucide-react";
import type { CatalogEntryView, SourceView, TrustStatus } from "../types/opendepot";
import { formatBytes, getCoverGradient } from "../utils/format";
import { TrustBadge } from "./TrustBadge";

interface DiscoverViewProps {
  entries: CatalogEntryView[];
  sources: SourceView[];
  syncing: boolean;
  onSyncAll: () => void;
  onSelectGame: (entry: CatalogEntryView) => void;
}

export function DiscoverView({
  entries,
  sources,
  syncing,
  onSyncAll,
  onSelectGame
}: DiscoverViewProps) {
  const [query, setQuery] = useState("");
  const [selectedGenre, setSelectedGenre] = useState<string>("All");
  const [selectedSourceId, setSelectedSourceId] = useState<string>("all");
  const [trustFilter, setTrustFilter] = useState<"all" | TrustStatus>("all");

  const scrollContainerRef = useRef<HTMLDivElement | null>(null);
  const [containerWidth, setContainerWidth] = useState(960);

  useEffect(() => {
    const element = scrollContainerRef.current;
    if (!element) {
      return;
    }
    const updateWidth = () => {
      setContainerWidth(element.clientWidth || 960);
    };
    updateWidth();
    const observer = new ResizeObserver(updateWidth);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  const genres = useMemo(() => {
    const unique = new Set<string>();
    for (const entry of entries) {
      for (const genre of entry.genres) {
        unique.add(genre);
      }
    }
    return ["All", ...Array.from(unique).sort((a, b) => a.localeCompare(b))];
  }, [entries]);

  const filteredEntries = useMemo(() => {
    const needle = query.trim().toLowerCase();
    return entries.filter((entry) => {
      if (selectedSourceId !== "all" && entry.source_id !== selectedSourceId) {
        return false;
      }
      if (selectedGenre !== "All" && !entry.genres.includes(selectedGenre)) {
        return false;
      }
      if (trustFilter !== "all" && entry.trust_status !== trustFilter) {
        return false;
      }
      if (needle.length > 0) {
        const haystack =
          `${entry.title} ${entry.summary} ${entry.genres.join(" ")} ${entry.source_name} ${entry.license}`.toLowerCase();
        return haystack.includes(needle);
      }
      return true;
    });
  }, [entries, query, selectedGenre, selectedSourceId, trustFilter]);

  const columns = useMemo(() => {
    if (containerWidth >= 1220) {
      return 4;
    }
    if (containerWidth >= 860) {
      return 3;
    }
    if (containerWidth >= 560) {
      return 2;
    }
    return 1;
  }, [containerWidth]);

  const rowCount = Math.ceil(filteredEntries.length / columns);

  const rowVirtualizer = useVirtualizer({
    count: rowCount,
    getScrollElement: () => scrollContainerRef.current,
    estimateSize: () => 316,
    overscan: 3
  });

  const verifiedCount = useMemo(
    () => entries.filter((entry) => entry.trust_status === "verified").length,
    [entries]
  );

  return (
    <section className="view-container">
      <div className="view-header">
        <div>
          <h1 className="view-title">Discover Catalog</h1>
          <p className="view-subtitle">
            {entries.length} titles indexed across {sources.length} sources, {verifiedCount} verified by curator quorum
          </p>
        </div>

        <div className="header-actions">
          <button
            type="button"
            className="btn btn-primary"
            onClick={onSyncAll}
            disabled={syncing}
          >
            <RefreshCw size={15} className={syncing ? "spin" : ""} />
            <span>{syncing ? "Syncing Feeds..." : "Sync All Sources"}</span>
          </button>
        </div>
      </div>

      <div className="filter-bar">
        <div className="search-box">
          <Search size={16} className="search-icon" />
          <input
            type="text"
            className="input"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder="Search titles, genres, licenses, or sources..."
            aria-label="Search catalog"
          />
        </div>

        <select
          className="select"
          value={selectedSourceId}
          onChange={(event) => setSelectedSourceId(event.target.value)}
          aria-label="Filter by source"
        >
          <option value="all">All Sources</option>
          {sources.map((source) => (
            <option key={source.source_id} value={source.source_id}>
              {source.name}
            </option>
          ))}
        </select>

        <select
          className="select"
          value={trustFilter}
          onChange={(event) =>
            setTrustFilter(event.target.value as "all" | TrustStatus)
          }
          aria-label="Filter by trust status"
        >
          <option value="all">All Trust States</option>
          <option value="verified">Verified Only</option>
          <option value="insufficient_quorum">Insufficient Quorum</option>
          <option value="revoked">Revoked</option>
          <option value="expired">Expired</option>
        </select>
      </div>

      <div className="genre-pills" role="tablist" aria-label="Genre filter">
        {genres.map((genre) => (
          <button
            key={genre}
            type="button"
            className={`pill-btn ${selectedGenre === genre ? "active" : ""}`}
            onClick={() => setSelectedGenre(genre)}
          >
            {genre}
          </button>
        ))}
      </div>

      <div ref={scrollContainerRef} className="scroll-region">
        {filteredEntries.length === 0 ? (
          <div className="empty-state">
            <ShieldCheck size={32} color="#64748b" />
            <strong>No matching games found</strong>
            <span>Try adjusting your search query, genre filter, or subscribed sources.</span>
          </div>
        ) : (
          <div
            style={{
              height: `${rowVirtualizer.getTotalSize()}px`,
              width: "100%",
              position: "relative"
            }}
          >
            {rowVirtualizer.getVirtualItems().map((virtualRow) => {
              const startIndex = virtualRow.index * columns;
              const rowEntries = filteredEntries.slice(
                startIndex,
                startIndex + columns
              );
              return (
                <div
                  key={virtualRow.key}
                  className="catalog-row"
                  style={{
                    position: "absolute",
                    top: 0,
                    left: 0,
                    width: "100%",
                    transform: `translateY(${virtualRow.start}px)`,
                    gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))`
                  }}
                >
                  {rowEntries.map((entry) => {
                    const cover = getCoverGradient(entry.title);
                    return (
                      <button
                        key={`${entry.source_id}:${entry.game_id}`}
                        type="button"
                        className="game-card"
                        onClick={() => onSelectGame(entry)}
                      >
                        <div
                          className="game-card-cover"
                          style={{ background: cover.background }}
                        >
                          {entry.cover_url && (
                            <img src={entry.cover_url} alt={entry.title} />
                          )}
                          <div className="cover-pattern" />
                          {!entry.cover_url && (
                            <span className="cover-monogram">{cover.monogram}</span>
                          )}
                          <div className="cover-badges-top">
                            <TrustBadge status={entry.trust_status} compact />
                            {entry.installed && (
                              <span className="installed-chip">
                                <CheckCircle2 size={11} />
                                <span>Installed</span>
                              </span>
                            )}
                          </div>
                          <span
                            style={{
                              position: "relative",
                              zIndex: 2,
                              fontSize: "11px",
                              color: "rgba(241, 245, 249, 0.85)",
                              fontWeight: 500
                            }}
                          >
                            {entry.source_name}
                          </span>
                        </div>

                        <div className="game-card-body">
                          <div className="game-card-title-row">
                            <h3 className="game-card-title">{entry.title}</h3>
                            <span className="game-version tabular">v{entry.version}</span>
                          </div>

                          <p className="game-summary">{entry.summary}</p>

                          <div className="tag-row">
                            {entry.genres.slice(0, 3).map((genre) => (
                              <span key={genre} className="tag">
                                {genre}
                              </span>
                            ))}
                          </div>

                          <div className="game-card-footer tabular">
                            <span className="metric-chip">
                              <HardDrive size={12} />
                              <span>{formatBytes(entry.total_size_bytes)}</span>
                            </span>
                            <span className="metric-chip">
                              <Users size={12} />
                              <span>
                                {entry.valid_attestations}/{entry.required_attestations} curators
                              </span>
                            </span>
                            <span
                              style={{
                                overflow: "hidden",
                                textOverflow: "ellipsis",
                                whiteSpace: "nowrap",
                                maxWidth: "110px"
                              }}
                              title={entry.platform}
                            >
                              {entry.platform}
                            </span>
                          </div>
                        </div>
                      </button>
                    );
                  })}
                </div>
              );
            })}
          </div>
        )}
      </div>
    </section>
  );
}
