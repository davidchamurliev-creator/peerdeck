import { useMemo, useState } from "react";
import { ArrowDownToLine, Check, ChevronLeft, RefreshCw, Share2, X } from "lucide-react";
import * as api from "../api/client";
import type { CatalogEntryView, SourceView } from "../types/opendepot";
import { getCoverGradient } from "../utils/format";
import { connectSmartSource } from "../utils/sources";
import { SafeImage } from "./SafeImage";

interface StoreViewProps {
  open: boolean;
  entries: CatalogEntryView[];
  sources: SourceView[];
  syncingAll: boolean;
  onClose: () => void;
  onSyncAll: () => Promise<void>;
  onSyncSource: (sourceId: string) => Promise<void>;
  onAddIroh: (code: string) => Promise<void>;
  onAddHttps: (url: string) => Promise<void>;
  onAddDht: (publicKey: string, salt?: string) => Promise<void>;
  onRemoveSource: (sourceId: string) => Promise<void>;
  onSelectGame: (entry: CatalogEntryView) => void;
  onNotify: (tone: "info" | "success" | "error", message: string) => void;
}

export function StoreView({
  open,
  entries,
  sources,
  syncingAll,
  onClose,
  onSyncAll,
  onSyncSource,
  onAddIroh,
  onAddHttps,
  onAddDht,
  onRemoveSource,
  onSelectGame,
  onNotify
}: StoreViewProps) {
  const [sourceInput, setSourceInput] = useState("");
  const [connecting, setConnecting] = useState(false);
  const [activeSourceId, setActiveSourceId] = useState<string | null>(null);
  const [searchFilter, setSearchFilter] = useState("");
  const [copiedSourceId, setCopiedSourceId] = useState<string | null>(null);

  const handleCopySwarmLink = async (source: SourceView) => {
    try {
      const link = await api.getSourceSwarmLink(source.source_id);
      await navigator.clipboard.writeText(link);
      setCopiedSourceId(source.source_id);
      onNotify("success", `Swarm link copied for ${source.name}.`);
      window.setTimeout(() => {
        setCopiedSourceId((prev) => (prev === source.source_id ? null : prev));
      }, 1800);
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Failed to build swarm link."
      );
    }
  };

  const effectiveSourceId =
    activeSourceId && sources.some((s) => s.source_id === activeSourceId)
      ? activeSourceId
      : null;

  const filteredEntries = useMemo(() => {
    const q = searchFilter.trim().toLowerCase();
    return entries.filter((entry) => {
      if (effectiveSourceId && entry.source_id !== effectiveSourceId) {
        return false;
      }
      if (q && !entry.title.toLowerCase().includes(q)) {
        return false;
      }
      return true;
    });
  }, [entries, effectiveSourceId, searchFilter]);

  if (!open) {
    return null;
  }

  const handleConnect = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!sourceInput.trim()) {
      return;
    }
    setConnecting(true);
    try {
      await connectSmartSource(sourceInput, {
        onAddIroh,
        onAddHttps,
        onAddDht
      });
      setSourceInput("");
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Failed to connect source."
      );
    } finally {
      setConnecting(false);
    }
  };

  return (
    <div className="ps-fullscreen-overlay" role="dialog" aria-modal="true" aria-label="Store">
      <div className="ps-overlay-header">
        <div style={{ display: "flex", alignItems: "center", gap: 24 }}>
          <button type="button" className="ps-back-btn" onClick={onClose}>
            <ChevronLeft size={20} strokeWidth={1.8} />
            <span>Games</span>
          </button>
          <h1 className="ps-section-title">Store</h1>
        </div>

        <div style={{ display: "flex", alignItems: "center", gap: 12 }}>
          <input
            className="ps-inline-input"
            style={{ width: 240, height: 38, fontSize: 14 }}
            value={searchFilter}
            onChange={(event) => setSearchFilter(event.target.value)}
            placeholder="Filter catalog..."
            aria-label="Filter catalog"
          />
          {sources.length > 0 && (
            <button
              type="button"
              className="ps-btn ps-btn-sm"
              onClick={onSyncAll}
              disabled={syncingAll}
            >
              <RefreshCw size={14} />
              <span>{syncingAll ? "Refreshing..." : "Refresh All"}</span>
            </button>
          )}
        </div>
      </div>

      <div className="ps-overlay-body">
        <form className="ps-store-connect-bar" onSubmit={handleConnect}>
          <input
            className="ps-inline-input"
            value={sourceInput}
            onChange={(event) => setSourceInput(event.target.value)}
            placeholder="Paste source link, iroh code, or peerdeck://swarm link"
            aria-label="Source link or share code"
          />
          <button
            type="submit"
            className="ps-cta-primary"
            disabled={connecting || !sourceInput.trim()}
          >
            {connecting ? "Connecting..." : "Connect"}
          </button>
        </form>

        {sources.length > 0 && (
          <div className="ps-sources-strip" aria-label="Connected sources">
            <div className={`ps-source-chip ${effectiveSourceId === null ? "active" : ""}`}>
              <button
                type="button"
                className="ps-source-chip-btn"
                onClick={() => setActiveSourceId(null)}
              >
                <span>All Sources</span>
              </button>
            </div>
            {sources.map((source) => {
              const selected = effectiveSourceId === source.source_id;
              return (
                <div
                  key={source.source_id}
                  className={`ps-source-chip ${selected ? "active" : ""}`}
                >
                  <button
                    type="button"
                    className="ps-source-chip-btn"
                    onClick={() =>
                      setActiveSourceId(selected ? null : source.source_id)
                    }
                  >
                    <span>{source.name}</span>
                  </button>
                  <button
                    type="button"
                    className="ps-source-chip-action"
                    onClick={() => handleCopySwarmLink(source)}
                    aria-label={`Copy swarm link for ${source.name}`}
                    title="Copy swarm link for friends"
                  >
                    {copiedSourceId === source.source_id ? (
                      <Check size={12} />
                    ) : (
                      <Share2 size={12} />
                    )}
                  </button>
                  <button
                    type="button"
                    className="ps-source-chip-action"
                    onClick={() => onSyncSource(source.source_id)}
                    aria-label={`Refresh ${source.name}`}
                    title="Refresh source"
                  >
                    <RefreshCw size={12} />
                  </button>
                  <button
                    type="button"
                    className="ps-source-chip-action"
                    onClick={() => {
                      if (selected) {
                        setActiveSourceId(null);
                      }
                      onRemoveSource(source.source_id);
                    }}
                    aria-label={`Remove ${source.name}`}
                    title="Remove source"
                  >
                    <X size={13} />
                  </button>
                </div>
              );
            })}
          </div>
        )}

        {filteredEntries.length === 0 ? (
          <div style={{ padding: "72px 0", textAlign: "center", color: "var(--ps-text-secondary)" }}>
            {sources.length === 0
              ? "Paste a friend share code or source link above to browse games."
              : "No games match your current filter."}
          </div>
        ) : (
          <div className="ps-poster-grid">
            {filteredEntries.map((entry) => {
              const gradient = getCoverGradient(entry.title);
              return (
                <button
                  key={`${entry.source_id}::${entry.game_id}`}
                  type="button"
                  className="ps-poster-card"
                  onClick={() => onSelectGame(entry)}
                >
                  <div className="ps-poster-thumb">
                    <SafeImage
                      src={entry.cover_url}
                      alt={entry.title}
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
                    {!entry.installed && (
                      <span className="ps-tile-download-glyph" aria-hidden="true">
                        <ArrowDownToLine size={13} strokeWidth={2} />
                      </span>
                    )}
                  </div>
                  <span className="ps-poster-title">{entry.title}</span>
                </button>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}
