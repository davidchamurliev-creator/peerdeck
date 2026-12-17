import { useState, type FormEvent } from "react";
import {
  Check,
  Clock,
  Copy,
  Globe,
  KeyRound,
  Link2,
  Plus,
  Radio,
  RefreshCw,
  Share2,
  ShieldCheck,
  Trash2,
  Wifi,
  X
} from "lucide-react";
import type { ShareInfo, SourceView } from "../types/opendepot";
import { formatDateOnly, formatDateTime, truncateKey } from "../utils/format";

interface SourcesViewProps {
  sources: SourceView[];
  shareInfo: ShareInfo | null;
  syncingAll: boolean;
  onSyncAll: () => Promise<void>;
  onSyncSource: (sourceId: string) => Promise<void>;
  onAddIroh: (code: string) => Promise<void>;
  onAddHttps: (url: string) => Promise<void>;
  onAddDht: (publicKey: string, salt?: string) => Promise<void>;
  onRemoveSource: (sourceId: string) => Promise<void>;
  onStartSharing: () => Promise<void>;
  onOpenAddGame: () => void;
}

export function SourcesView({
  sources,
  shareInfo,
  syncingAll,
  onSyncAll,
  onSyncSource,
  onAddIroh,
  onAddHttps,
  onAddDht,
  onRemoveSource,
  onStartSharing,
  onOpenAddGame
}: SourcesViewProps) {
  const [syncingId, setSyncingId] = useState<string | null>(null);
  const [removingId, setRemovingId] = useState<string | null>(null);
  const [startingShare, setStartingShare] = useState(false);
  const [copiedKey, setCopiedKey] = useState<"internet" | "lan" | null>(null);

  const [addOpen, setAddOpen] = useState(false);
  const [addMode, setAddMode] = useState<"iroh" | "https" | "dht">("iroh");
  const [irohCode, setIrohCode] = useState("");
  const [httpsUrl, setHttpsUrl] = useState("");
  const [dhtPublicKey, setDhtPublicKey] = useState("");
  const [dhtSalt, setDhtSalt] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);

  const handleCopy = async (kind: "internet" | "lan", value: string) => {
    if (!value) {
      return;
    }
    try {
      await navigator.clipboard.writeText(value);
      setCopiedKey(kind);
      window.setTimeout(() => setCopiedKey(null), 1800);
    } catch {
      setCopiedKey(null);
    }
  };

  const handleStartSharing = async () => {
    setStartingShare(true);
    try {
      await onStartSharing();
    } finally {
      setStartingShare(false);
    }
  };

  const handleSyncSingle = async (sourceId: string) => {
    setSyncingId(sourceId);
    try {
      await onSyncSource(sourceId);
    } finally {
      setSyncingId(null);
    }
  };

  const handleRemove = async (sourceId: string) => {
    setRemovingId(sourceId);
    try {
      await onRemoveSource(sourceId);
    } finally {
      setRemovingId(null);
    }
  };

  const resetDialog = () => {
    setIrohCode("");
    setHttpsUrl("");
    setDhtPublicKey("");
    setDhtSalt("");
    setFormError(null);
    setAddMode("iroh");
    setAddOpen(false);
  };

  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault();
    setFormError(null);

    if (addMode === "iroh") {
      const trimmed = irohCode.trim();
      if (trimmed.length < 20) {
        setFormError("Paste a valid Internet Share Code starting with iroh:.");
        return;
      }
      setSubmitting(true);
      try {
        await onAddIroh(trimmed);
        resetDialog();
      } catch (error) {
        setFormError(
          error instanceof Error ? error.message : "Failed to connect to Internet Share Code."
        );
      } finally {
        setSubmitting(false);
      }
      return;
    }

    if (addMode === "https") {
      const trimmed = httpsUrl.trim();
      if (!trimmed.startsWith("https://") && !trimmed.startsWith("http://")) {
        setFormError("Enter a valid HTTPS or HTTP catalog mirror URL.");
        return;
      }
      setSubmitting(true);
      try {
        await onAddHttps(trimmed);
        resetDialog();
      } catch (error) {
        setFormError(
          error instanceof Error ? error.message : "Failed to subscribe to HTTPS source."
        );
      } finally {
        setSubmitting(false);
      }
      return;
    }

    const trimmedKey = dhtPublicKey.trim();
    if (trimmedKey.length < 32) {
      setFormError(
        "Enter a valid Ed25519 DHT public key (64 hex characters or ed25519: prefixed)."
      );
      return;
    }
    setSubmitting(true);
    try {
      await onAddDht(trimmedKey, dhtSalt.trim() || undefined);
      resetDialog();
    } catch (error) {
      setFormError(
        error instanceof Error ? error.message : "Failed to subscribe to DHT source."
      );
    } finally {
      setSubmitting(false);
    }
  };

  const sharedCount = shareInfo?.shared_games_count ?? 0;

  return (
    <section className="view-container">
      <div className="view-header">
        <div>
          <h1 className="view-title">Catalog Sources</h1>
          <p className="view-subtitle">
            Share your library globally via Internet P2P or subscribe to signed feeds
          </p>
        </div>

        <div className="header-actions">
          <button
            type="button"
            className="btn"
            onClick={onSyncAll}
            disabled={syncingAll || sources.length === 0}
          >
            <RefreshCw size={15} className={syncingAll ? "spin" : ""} />
            <span>{syncingAll ? "Syncing..." : "Sync All"}</span>
          </button>

          <button
            type="button"
            className="btn btn-primary"
            onClick={() => setAddOpen(true)}
          >
            <Plus size={16} />
            <span>Add Source</span>
          </button>
        </div>
      </div>

      <div className="scroll-region">
        <div className="stack-list">
          <div className="share-hero-card">
            <div className="source-head">
              <div style={{ display: "flex", flexDirection: "column", gap: "6px" }}>
                <div style={{ display: "flex", alignItems: "center", gap: "10px", flexWrap: "wrap" }}>
                  <Share2 size={18} color="#10b981" />
                  <strong style={{ fontSize: "16.5px" }}>Share This PC</strong>
                  <span
                    className={`trust-badge ${
                      shareInfo?.iroh_online ? "trust-verified" : "trust-caution"
                    }`}
                  >
                    <Globe size={12} />
                    <span>
                      {shareInfo?.iroh_online ? "Internet P2P Online" : "Connecting..."}
                    </span>
                  </span>
                  <span className="tag tabular">
                    {sharedCount} {sharedCount === 1 ? "game" : "games"} shared
                  </span>
                </div>
                <p className="view-subtitle" style={{ margin: 0 }}>
                  Send this code to your other laptop or a friend. Works over any router, 4G, or CGNAT with no setup.
                </p>
              </div>

              <div className="header-actions">
                <button
                  type="button"
                  className="btn btn-emerald btn-sm"
                  onClick={onOpenAddGame}
                >
                  <Plus size={14} />
                  <span>Add Game</span>
                </button>
                {shareInfo && !shareInfo.active && (
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={handleStartSharing}
                    disabled={startingShare}
                  >
                    <Radio size={14} />
                    <span>{startingShare ? "Starting..." : "Start Sharing"}</span>
                  </button>
                )}
              </div>
            </div>

            {shareInfo && (
              <>
                <div className="form-field" style={{ gap: "6px" }}>
                  <span className="meta-label">Internet Share Code</span>
                  <div className="share-url-row">
                    <div className="code-box mono" style={{ flex: 1, fontSize: "12.5px" }}>
                      <span>
                        {shareInfo.internet_share_code || "Starting encrypted QUIC endpoint..."}
                      </span>
                    </div>
                    <button
                      type="button"
                      className="btn btn-primary"
                      onClick={() =>
                        handleCopy("internet", shareInfo.internet_share_code)
                      }
                      disabled={!shareInfo.internet_share_code}
                    >
                      {copiedKey === "internet" ? <Check size={15} /> : <Copy size={15} />}
                      <span>
                        {copiedKey === "internet" ? "Copied" : "Copy Internet Code"}
                      </span>
                    </button>
                  </div>
                </div>

                <div className="share-secondary-row">
                  <span className="metric-chip" style={{ fontSize: "12px", color: "var(--text-secondary)" }}>
                    <Wifi size={13} color="#38bdf8" />
                    <span>Local Network URL</span>
                  </span>
                  <span className="mono" style={{ fontSize: "12px", color: "#cbd5e1", flex: 1 }}>
                    {shareInfo.share_url}
                  </span>
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => handleCopy("lan", shareInfo.share_url)}
                  >
                    {copiedKey === "lan" ? <Check size={13} /> : <Copy size={13} />}
                    <span>{copiedKey === "lan" ? "Copied" : "Copy LAN URL"}</span>
                  </button>
                </div>
              </>
            )}
          </div>

          {sources.length === 0 ? (
            <div className="empty-state">
              <Globe size={32} color="#64748b" />
              <strong>No catalog sources subscribed yet</strong>
              <span>
                Click Add Game to share your local games or click Add Source to paste an Internet Share Code.
              </span>
            </div>
          ) : (
            sources.map((source) => {
              const upperTransport = source.transport_used.toUpperCase();
              const isIroh =
                upperTransport.includes("INTERNET") || upperTransport.includes("IROH");
              const isDht = upperTransport.includes("DHT");
              const transportClass = isIroh
                ? "transport-iroh"
                : isDht
                  ? "transport-dht"
                  : "transport-https";
              const transportLabel = isIroh
                ? "Internet P2P"
                : isDht
                  ? "DHT BEP 44"
                  : "HTTPS";
              const isSyncing = syncingAll || syncingId === source.source_id;

              return (
                <article key={source.source_id} className="source-card">
                  <div className="source-head">
                    <div style={{ display: "flex", flexDirection: "column", gap: "6px", minWidth: 0 }}>
                      <div style={{ display: "flex", alignItems: "center", gap: "10px", flexWrap: "wrap" }}>
                        <strong style={{ fontSize: "16px" }}>{source.name}</strong>
                        <span className={`transport-pill ${transportClass}`}>
                          {isIroh ? (
                            <Link2 size={11} />
                          ) : isDht ? (
                            <Radio size={11} />
                          ) : (
                            <Globe size={11} />
                          )}
                          <span>{transportLabel}</span>
                        </span>
                        <span className="tag tabular">Seq #{source.seq}</span>
                        <span className="tag tabular">{source.entry_count} titles</span>
                      </div>
                      <p className="view-subtitle" style={{ margin: 0 }}>
                        {source.description}
                      </p>
                    </div>

                    <div style={{ display: "flex", alignItems: "center", gap: "8px" }}>
                      <button
                        type="button"
                        className="btn btn-sm"
                        onClick={() => handleSyncSingle(source.source_id)}
                        disabled={isSyncing}
                      >
                        <RefreshCw size={13} className={isSyncing ? "spin" : ""} />
                        <span>Sync</span>
                      </button>

                      <button
                        type="button"
                        className="btn btn-sm btn-danger"
                        onClick={() => handleRemove(source.source_id)}
                        disabled={removingId === source.source_id}
                        aria-label={`Remove ${source.name}`}
                      >
                        <Trash2 size={13} />
                        <span>Remove</span>
                      </button>
                    </div>
                  </div>

                  <div className="source-stats-row tabular">
                    <span className="metric-chip">
                      <ShieldCheck size={14} color="#10b981" />
                      <span>
                        Quorum {source.quorum_required} of {source.curators_total} curators
                      </span>
                    </span>
                    <span className="metric-chip">
                      <Clock size={14} color="#94a3b8" />
                      <span>Last sync {formatDateTime(source.last_synced_at)}</span>
                    </span>
                    <span>Expires {formatDateOnly(source.expires_at)}</span>
                  </div>

                  <div className="detail-grid" style={{ gap: "12px" }}>
                    <div className="meta-row">
                      <span className="meta-label">
                        {source.iroh_node_id ? "Internet P2P Node" : `HTTPS Mirrors (${source.https_mirrors.length})`}
                      </span>
                      {source.iroh_node_id ? (
                        <div className="code-box mono" title={`iroh:${source.iroh_node_id}`}>
                          <span className="metric-chip">
                            <Link2 size={12} color="#34d399" />
                            <span>{truncateKey(`iroh:${source.iroh_node_id}`, 22, 12)}</span>
                          </span>
                        </div>
                      ) : source.https_mirrors.length === 0 ? (
                        <span className="form-hint">DHT only source</span>
                      ) : (
                        <div style={{ display: "flex", flexDirection: "column", gap: "5px" }}>
                          {source.https_mirrors.map((mirror) => (
                            <div key={mirror} className="code-box mono">
                              <span>{mirror}</span>
                            </div>
                          ))}
                        </div>
                      )}
                    </div>

                    <div className="meta-row">
                      <span className="meta-label">
                        {source.iroh_node_id && source.https_mirrors.length > 0
                          ? "Local Network Mirror"
                          : "DHT Ed25519 Public Key"}
                      </span>
                      {source.iroh_node_id && source.https_mirrors.length > 0 ? (
                        <div className="code-box mono">
                          <span>{source.https_mirrors[0]}</span>
                        </div>
                      ) : source.dht_public_key ? (
                        <div className="code-box mono" title={source.dht_public_key}>
                          <span className="metric-chip">
                            <KeyRound size={12} color="#c084fc" />
                            <span>{truncateKey(source.dht_public_key, 20, 12)}</span>
                          </span>
                        </div>
                      ) : (
                        <span className="form-hint">No DHT key published</span>
                      )}
                    </div>
                  </div>
                </article>
              );
            })
          )}
        </div>
      </div>

      {addOpen && (
        <div
          className="modal-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label="Add Catalog Source"
          onClick={(event) => {
            if (event.target === event.currentTarget) {
              resetDialog();
            }
          }}
        >
          <div className="modal-panel modal-panel-sm">
            <form onSubmit={handleSubmit} className="modal-body">
              <div className="panel-card-header">
                <h2 className="view-title" style={{ fontSize: "19px" }}>
                  Subscribe to Source
                </h2>
                <button
                  type="button"
                  className="btn btn-icon btn-ghost"
                  onClick={resetDialog}
                  aria-label="Close add source dialog"
                >
                  <X size={18} />
                </button>
              </div>

              <div className="tabs-row tabs-row-3" role="tablist">
                <button
                  type="button"
                  role="tab"
                  aria-selected={addMode === "iroh"}
                  className={`tab-btn ${addMode === "iroh" ? "active" : ""}`}
                  onClick={() => {
                    setAddMode("iroh");
                    setFormError(null);
                  }}
                >
                  <Link2 size={14} />
                  <span>Internet Code</span>
                </button>
                <button
                  type="button"
                  role="tab"
                  aria-selected={addMode === "https"}
                  className={`tab-btn ${addMode === "https" ? "active" : ""}`}
                  onClick={() => {
                    setAddMode("https");
                    setFormError(null);
                  }}
                >
                  <Globe size={14} />
                  <span>HTTPS / LAN URL</span>
                </button>
                <button
                  type="button"
                  role="tab"
                  aria-selected={addMode === "dht"}
                  className={`tab-btn ${addMode === "dht" ? "active" : ""}`}
                  onClick={() => {
                    setAddMode("dht");
                    setFormError(null);
                  }}
                >
                  <Radio size={14} />
                  <span>DHT BEP 44</span>
                </button>
              </div>

              {addMode === "iroh" ? (
                <div className="form-field">
                  <label className="form-label" htmlFor="iroh-share-code">
                    Internet Share Code
                  </label>
                  <input
                    id="iroh-share-code"
                    type="text"
                    className="input mono"
                    value={irohCode}
                    onChange={(event) => setIrohCode(event.target.value)}
                    placeholder="iroh:a1b2c3..."
                    required
                  />
                  <span className="form-hint">
                    Paste the Internet Share Code from another PC. Connects over encrypted QUIC through any NAT, firewall, or mobile network.
                  </span>
                </div>
              ) : addMode === "https" ? (
                <div className="form-field">
                  <label className="form-label" htmlFor="https-source-url">
                    Source or LAN Share URL
                  </label>
                  <input
                    id="https-source-url"
                    type="url"
                    className="input mono"
                    value={httpsUrl}
                    onChange={(event) => setHttpsUrl(event.target.value)}
                    placeholder="http://192.168.1.50:19420"
                    required
                  />
                  <span className="form-hint">
                    Paste another PC Local Network URL or a public HTTPS mirror. Peerdeck verifies signatures and curator quorum automatically.
                  </span>
                </div>
              ) : (
                <>
                  <div className="form-field">
                    <label className="form-label" htmlFor="dht-public-key">
                      Ed25519 Public Key
                    </label>
                    <input
                      id="dht-public-key"
                      type="text"
                      className="input mono"
                      value={dhtPublicKey}
                      onChange={(event) => setDhtPublicKey(event.target.value)}
                      placeholder="ed25519:7f4c91b2a80e6312d45a7c09..."
                      required
                    />
                    <span className="form-hint">
                      Resolves the mutable catalog head directly from BitTorrent Mainline DHT without any central server.
                    </span>
                  </div>

                  <div className="form-field">
                    <label className="form-label" htmlFor="dht-salt">
                      BEP 44 Salt (Optional)
                    </label>
                    <input
                      id="dht-salt"
                      type="text"
                      className="input mono"
                      value={dhtSalt}
                      onChange={(event) => setDhtSalt(event.target.value)}
                      placeholder="opendepot:v1"
                    />
                    <span className="form-hint">
                      Optional namespace salt used by the publisher to derive the DHT target hash.
                    </span>
                  </div>
                </>
              )}

              {formError && (
                <div className="alert-banner alert-danger" style={{ padding: "10px 12px" }}>
                  <span>{formError}</span>
                </div>
              )}

              <div style={{ display: "flex", justifyContent: "flex-end", gap: "10px", marginTop: "4px" }}>
                <button type="button" className="btn" onClick={resetDialog}>
                  Cancel
                </button>
                <button type="submit" className="btn btn-primary" disabled={submitting}>
                  <Plus size={15} />
                  <span>{submitting ? "Connecting..." : "Subscribe"}</span>
                </button>
              </div>
            </form>
          </div>
        </div>
      )}
    </section>
  );
}
