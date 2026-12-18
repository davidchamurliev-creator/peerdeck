import { useEffect, useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  Check,
  Copy,
  FolderPlus,
  Plus,
  Radio,
  RefreshCw,
  Share2,
  SlidersHorizontal
} from "lucide-react";
import type {
  CatalogEntryView,
  ShareInfo,
  SourceView
} from "../types/opendepot";
import { formatBytes, getCoverGradient } from "../utils/format";
import { SafeImage } from "./SafeImage";
import { SourcesDrawer } from "./SourcesDrawer";
import { TrustBadge } from "./TrustBadge";

interface StoreViewProps {
  entries: CatalogEntryView[];
  sources: SourceView[];
  shareInfo: ShareInfo | null;
  searchQuery: string;
  onClearSearch: () => void;
  sourcesDrawerOpen: boolean;
  onSetSourcesDrawerOpen: (open: boolean) => void;
  syncingAll: boolean;
  onSyncAll: () => Promise<void>;
  onSyncSource: (sourceId: string) => Promise<void>;
  onAddIroh: (code: string) => Promise<void>;
  onAddHttps: (url: string) => Promise<void>;
  onAddDht: (publicKey: string, salt?: string) => Promise<void>;
  onRemoveSource: (sourceId: string) => Promise<void>;
  onStartSharing: () => Promise<void>;
  onSelectGame: (entry: CatalogEntryView) => void;
  onOpenAddGame: () => void;
}

export function StoreView({
  entries,
  sources,
  shareInfo,
  searchQuery,
  onClearSearch,
  sourcesDrawerOpen,
  onSetSourcesDrawerOpen,
  syncingAll,
  onSyncAll,
  onSyncSource,
  onAddIroh,
  onAddHttps,
  onAddDht,
  onRemoveSource,
  onStartSharing,
  onSelectGame,
  onOpenAddGame
}: StoreViewProps) {
  const [selectedSourceId, setSelectedSourceId] = useState<string>("all");
  const [selectedGenre, setSelectedGenre] = useState<string>("all");
  const [quickCode, setQuickCode] = useState("");
  const [quickConnecting, setQuickConnecting] = useState(false);
  const [quickError, setQuickError] = useState<string | null>(null);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [columns, setColumns] = useState(4);
  const scrollRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    const updateCols = () => {
      const width = scrollRef.current?.clientWidth ?? window.innerWidth;
      if (width >= 1320) {
        setColumns(4);
      } else if (width >= 960) {
        setColumns(3);
      } else if (width >= 640) {
        setColumns(2);
      } else {
        setColumns(1);
      }
    };
    updateCols();
    const observer =
      typeof ResizeObserver !== "undefined" && scrollRef.current
        ? new ResizeObserver(updateCols)
        : null;
    if (observer && scrollRef.current) {
      observer.observe(scrollRef.current);
    }
    window.addEventListener("resize", updateCols);
    return () => {
      observer?.disconnect();
      window.removeEventListener("resize", updateCols);
    };
  }, [sources.length]);

  const handleQuickAddSource = async (event: React.FormEvent) => {
    event.preventDefault();
    const trimmed = quickCode.trim();
    if (!trimmed) {
      setQuickError("Paste a friend's Internet Code or HTTPS catalog URL.");
      return;
    }
    setQuickConnecting(true);
    setQuickError(null);
    try {
      if (trimmed.startsWith("https://") || trimmed.startsWith("http://")) {
        await onAddHttps(trimmed);
      } else {
        await onAddIroh(trimmed);
      }
      setQuickCode("");
    } catch (error) {
      setQuickError(
        error instanceof Error ? error.message : "Unable to connect source."
      );
    } finally {
      setQuickConnecting(false);
    }
  };

  const genres = useMemo(() => {
    const set = new Set<string>();
    for (const item of entries) {
      for (const genre of item.genres) {
        set.add(genre);
      }
    }
    return Array.from(set).sort();
  }, [entries]);

  const filtered = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    return entries.filter((entry) => {
      if (selectedSourceId !== "all" && entry.source_id !== selectedSourceId) {
        return false;
      }
      if (selectedGenre !== "all" && !entry.genres.includes(selectedGenre)) {
        return false;
      }
      if (q.length > 0) {
        const hay = `${entry.title} ${entry.summary} ${entry.source_name} ${entry.genres.join(" ")}`.toLowerCase();
        return hay.includes(q);
      }
      return true;
    });
  }, [entries, selectedSourceId, selectedGenre, searchQuery]);

  const rows = useMemo(() => {
    const chunked: CatalogEntryView[][] = [];
    for (let i = 0; i < filtered.length; i += columns) {
      chunked.push(filtered.slice(i, i + columns));
    }
    return chunked;
  }, [filtered, columns]);

  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => 340,
    overscan: 3
  });

  const copyText = async (key: string, value: string) => {
    try {
      await navigator.clipboard.writeText(value);
      setCopiedKey(key);
      window.setTimeout(() => setCopiedKey(null), 1800);
    } catch {
      setCopiedKey(null);
    }
  };

  return (
    <div
      style={{
        flex: 1,
        minHeight: 0,
        display: "flex",
        flexDirection: "column",
        padding: "20px 32px 24px",
        gap: 16
      }}
    >
      {sources.length === 0 ? (
        <div className="ps-store-empty">
          <div
            className="ps-glass-card"
            style={{
              padding: 32,
              display: "flex",
              flexDirection: "column",
              justifyContent: "center",
              gap: 18
            }}
          >
            <span className="ps-pill cyan" style={{ alignSelf: "flex-start" }}>
              <Radio size={13} />
              <span>Decentralized Store</span>
            </span>
            <h1 style={{ margin: 0, fontSize: 34, fontWeight: 800, lineHeight: 1.1 }}>
              No sources connected yet
            </h1>
            <p style={{ margin: 0, fontSize: 15.5, lineHeight: 1.6, color: "#cbd5e1" }}>
              Add a friend's Internet Code, subscribe to a catalog URL, or share games directly from this PC.
            </p>
            <form
              onSubmit={handleQuickAddSource}
              style={{ display: "flex", flexDirection: "column", gap: 10, marginTop: 4 }}
            >
              <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
                <input
                  className="ps-input ps-mono"
                  style={{ flex: 1, minWidth: 220 }}
                  value={quickCode}
                  onChange={(event) => setQuickCode(event.target.value)}
                  placeholder="iroh:friend-code or https://catalog..."
                />
                <button
                  type="submit"
                  className="ps-btn ps-btn-primary"
                  disabled={quickConnecting}
                >
                  <Plus size={16} />
                  <span>{quickConnecting ? "Connecting..." : "Add Source"}</span>
                </button>
              </div>
              {quickError && (
                <div style={{ fontSize: 12.5, color: "#fecdd3" }}>{quickError}</div>
              )}
            </form>
            <div style={{ display: "flex", gap: 12, flexWrap: "wrap", marginTop: 2 }}>
              <button
                type="button"
                className="ps-btn ps-btn-cyan"
                onClick={() => onSetSourcesDrawerOpen(true)}
              >
                <SlidersHorizontal size={16} />
                <span>All Source Options (HTTPS, DHT)</span>
              </button>
              <button
                type="button"
                className="ps-btn"
                onClick={onOpenAddGame}
              >
                <FolderPlus size={16} />
                <span>Add Local Game</span>
              </button>
            </div>
          </div>

          <div
            className="ps-glass-card"
            style={{
              padding: 26,
              display: "flex",
              flexDirection: "column",
              justifyContent: "space-between",
              gap: 16
            }}
          >
            <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
              <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
                <Share2 size={20} color="#38bdf8" />
                <h2 style={{ margin: 0, fontSize: 20, fontWeight: 800 }}>
                  Share This PC
                </h2>
              </div>
              <span className={`ps-pill ${shareInfo?.active ? "emerald" : ""}`}>
                {shareInfo?.active ? "Ready" : "Paused"}
              </span>
            </div>

            <p style={{ margin: 0, fontSize: 13.5, color: "#94a3b8", lineHeight: 1.55 }}>
              Send your encrypted Internet Share Code to friends so they can browse and download games straight from your library.
            </p>

            {shareInfo && (
              <div style={{ display: "flex", flexDirection: "column", gap: 12 }}>
                <div className="ps-field">
                  <span className="ps-label">Internet Share Code</span>
                  <div className="ps-code-row">
                    <span className="ps-code-text">
                      {shareInfo.internet_share_code || "Initializing node..."}
                    </span>
                    <button
                      type="button"
                      className="ps-btn ps-btn-cyan ps-btn-sm"
                      disabled={!shareInfo.internet_share_code}
                      onClick={() =>
                        copyText("iroh", shareInfo.internet_share_code)
                      }
                    >
                      {copiedKey === "iroh" ? <Check size={13} /> : <Copy size={13} />}
                      <span>{copiedKey === "iroh" ? "Copied" : "Copy"}</span>
                    </button>
                  </div>
                </div>

                <div className="ps-field">
                  <span className="ps-label">LAN Direct URL</span>
                  <div className="ps-code-row">
                    <span className="ps-code-text">{shareInfo.share_url}</span>
                    <button
                      type="button"
                      className="ps-btn ps-btn-sm"
                      onClick={() => copyText("lan", shareInfo.share_url)}
                    >
                      {copiedKey === "lan" ? <Check size={13} /> : <Copy size={13} />}
                      <span>{copiedKey === "lan" ? "Copied" : "Copy"}</span>
                    </button>
                  </div>
                </div>
              </div>
            )}

            {!shareInfo?.active && (
              <button
                type="button"
                className="ps-btn ps-btn-emerald"
                onClick={onStartSharing}
              >
                Start Sharing Now
              </button>
            )}
          </div>
        </div>
      ) : (
        <>
          <div className="ps-section-header" style={{ marginBottom: 4 }}>
            <div>
              <h1 className="ps-section-title">Store</h1>
              <p className="ps-section-subtitle">
                {filtered.length} {filtered.length === 1 ? "release" : "releases"} across {sources.length} {sources.length === 1 ? "connected source" : "connected sources"}
              </p>
            </div>
            <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
              <button
                type="button"
                className="ps-btn"
                disabled={syncingAll}
                onClick={onSyncAll}
              >
                <RefreshCw size={15} />
                <span>{syncingAll ? "Syncing..." : "Sync All"}</span>
              </button>
              <button
                type="button"
                className="ps-btn ps-btn-cyan"
                onClick={() => onSetSourcesDrawerOpen(true)}
              >
                <SlidersHorizontal size={15} />
                <span>Sources and Share ({sources.length})</span>
              </button>
            </div>
          </div>

          <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
            <div className="ps-filter-pills">
              <button
                type="button"
                className={`ps-pill clickable ${selectedSourceId === "all" ? "active" : ""}`}
                onClick={() => setSelectedSourceId("all")}
              >
                All Sources
              </button>
              {sources.map((src) => (
                <button
                  key={src.source_id}
                  type="button"
                  className={`ps-pill clickable ${selectedSourceId === src.source_id ? "active" : ""}`}
                  onClick={() => setSelectedSourceId(src.source_id)}
                >
                  {src.name} ({src.entry_count})
                </button>
              ))}
            </div>

            {genres.length > 0 && (
              <div className="ps-filter-pills">
                <button
                  type="button"
                  className={`ps-pill clickable ${selectedGenre === "all" ? "active" : ""}`}
                  onClick={() => setSelectedGenre("all")}
                >
                  All Genres
                </button>
                {genres.map((genre) => (
                  <button
                    key={genre}
                    type="button"
                    className={`ps-pill clickable ${selectedGenre === genre ? "active" : ""}`}
                    onClick={() => setSelectedGenre(genre)}
                  >
                    {genre}
                  </button>
                ))}
              </div>
            )}
          </div>

          <div className="ps-store-grid-wrap" ref={scrollRef}>
            {filtered.length === 0 ? (
              <div className="ps-glass-card" style={{ maxWidth: 480, marginTop: 12 }}>
                <div style={{ fontWeight: 700, fontSize: 16 }}>
                  No titles match your filters
                </div>
                <p style={{ color: "#8fa3bf", fontSize: 13.5, margin: "6px 0 14px" }}>
                  Try clearing a genre or source filter, or sync sources to fetch new releases.
                </p>
                <button
                  type="button"
                  className="ps-btn ps-btn-sm"
                  onClick={() => {
                    setSelectedSourceId("all");
                    setSelectedGenre("all");
                    onClearSearch();
                  }}
                >
                  Reset Filters
                </button>
              </div>
            ) : (
              <div
                style={{
                  height: `${virtualizer.getTotalSize()}px`,
                  width: "100%",
                  position: "relative"
                }}
              >
                {virtualizer.getVirtualItems().map((virtualRow) => {
                  const rowItems = rows[virtualRow.index];
                  return (
                    <div
                      key={virtualRow.key}
                      className="ps-store-row"
                      style={{
                        position: "absolute",
                        top: 0,
                        left: 0,
                        width: "100%",
                        transform: `translateY(${virtualRow.start}px)`,
                        gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))`
                      }}
                    >
                      {rowItems.map((entry) => {
                        const gradient = getCoverGradient(entry.title);
                        return (
                          <button
                            key={`${entry.source_id}:${entry.game_id}`}
                            type="button"
                            className="ps-store-card"
                            onClick={() => onSelectGame(entry)}
                          >
                            <div
                              className="ps-store-cover"
                              style={{ background: gradient.background }}
                            >
                              <SafeImage
                                src={entry.cover_url}
                                alt={entry.title}
                                fallback={
                                  <div
                                    style={{
                                      width: "100%",
                                      height: "100%",
                                      display: "grid",
                                      placeItems: "center",
                                      fontSize: 44,
                                      fontWeight: 900,
                                      color: "rgba(255,255,255,0.85)"
                                    }}
                                  >
                                    {gradient.monogram}
                                  </div>
                                }
                              />
                              <div className="ps-store-cover-badges">
                                <TrustBadge status={entry.trust_status} compact />
                                {entry.installed && (
                                  <span className="ps-pill emerald">Installed</span>
                                )}
                              </div>
                            </div>

                            <div className="ps-store-body">
                              <h3 className="ps-store-card-title">{entry.title}</h3>
                              <p className="ps-store-card-summary">{entry.summary}</p>
                              <div className="ps-store-card-footer">
                                <span>{entry.source_name}</span>
                                <span>{formatBytes(entry.total_size_bytes)}</span>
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
        </>
      )}

      <SourcesDrawer
        open={sourcesDrawerOpen}
        sources={sources}
        shareInfo={shareInfo}
        syncingAll={syncingAll}
        onClose={() => onSetSourcesDrawerOpen(false)}
        onSyncAll={onSyncAll}
        onSyncSource={onSyncSource}
        onAddIroh={onAddIroh}
        onAddHttps={onAddHttps}
        onAddDht={onAddDht}
        onRemoveSource={onRemoveSource}
        onStartSharing={onStartSharing}
        onOpenAddGame={onOpenAddGame}
      />
    </div>
  );
}
