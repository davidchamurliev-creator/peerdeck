import { useState } from "react";
import {
  Check,
  Copy,
  FolderPlus,
  Globe,
  KeyRound,
  Plus,
  Radio,
  RefreshCw,
  Share2,
  Trash2,
  X
} from "lucide-react";
import type { ShareInfo, SourceView } from "../types/opendepot";
import { formatDateTime } from "../utils/format";

interface SourcesDrawerProps {
  open: boolean;
  sources: SourceView[];
  shareInfo: ShareInfo | null;
  syncingAll: boolean;
  onClose: () => void;
  onSyncAll: () => Promise<void>;
  onSyncSource: (sourceId: string) => Promise<void>;
  onAddIroh: (code: string) => Promise<void>;
  onAddHttps: (url: string) => Promise<void>;
  onAddDht: (publicKey: string, salt?: string) => Promise<void>;
  onRemoveSource: (sourceId: string) => Promise<void>;
  onStartSharing: () => Promise<void>;
  onOpenAddGame: () => void;
}

type AddMode = "iroh" | "https" | "dht";

export function SourcesDrawer({
  open,
  sources,
  shareInfo,
  syncingAll,
  onClose,
  onSyncAll,
  onSyncSource,
  onAddIroh,
  onAddHttps,
  onAddDht,
  onRemoveSource,
  onStartSharing,
  onOpenAddGame
}: SourcesDrawerProps) {
  const [addMode, setAddMode] = useState<AddMode>("iroh");
  const [irohCode, setIrohCode] = useState("");
  const [httpsUrl, setHttpsUrl] = useState("");
  const [dhtKey, setDhtKey] = useState("");
  const [dhtSalt, setDhtSalt] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [copiedField, setCopiedField] = useState<string | null>(null);

  if (!open) {
    return null;
  }

  const copyText = async (key: string, value: string) => {
    try {
      await navigator.clipboard.writeText(value);
      setCopiedField(key);
      window.setTimeout(() => setCopiedField(null), 1800);
    } catch {
      setCopiedField(null);
    }
  };

  const handleSubmit = async (event: React.FormEvent) => {
    event.preventDefault();
    setFormError(null);
    setSubmitting(true);
    try {
      if (addMode === "iroh") {
        if (!irohCode.trim()) {
          throw new Error("Paste a friend's Internet Share Code first.");
        }
        await onAddIroh(irohCode.trim());
        setIrohCode("");
      } else if (addMode === "https") {
        if (!httpsUrl.trim()) {
          throw new Error("Enter a catalog HTTPS or LAN URL.");
        }
        await onAddHttps(httpsUrl.trim());
        setHttpsUrl("");
      } else {
        if (!dhtKey.trim()) {
          throw new Error("Enter an Ed25519 DHT public key.");
        }
        await onAddDht(dhtKey.trim(), dhtSalt.trim() || undefined);
        setDhtKey("");
        setDhtSalt("");
      }
    } catch (error) {
      setFormError(
        error instanceof Error ? error.message : "Unable to add source."
      );
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="ps-drawer-backdrop" onClick={onClose}>
      <aside
        className="ps-drawer"
        onClick={(event) => event.stopPropagation()}
        role="dialog"
        aria-modal="true"
        aria-label="Sources and Share"
      >
        <div className="ps-drawer-header">
          <div>
            <h2 style={{ margin: 0, fontSize: 19, fontWeight: 800 }}>
              Sources and Share
            </h2>
            <div style={{ fontSize: 12.5, color: "#8fa3bf", marginTop: 3 }}>
              Connect friend catalogs and share games from this PC
            </div>
          </div>
          <button
            type="button"
            className="ps-icon-btn"
            onClick={onClose}
            aria-label="Close Sources drawer"
          >
            <X size={17} />
          </button>
        </div>

        <div className="ps-drawer-body">
          <div className="ps-glass-card" style={{ padding: 16 }}>
            <div
              style={{
                display: "flex",
                alignItems: "center",
                justifyContent: "space-between",
                gap: 10,
                marginBottom: 12
              }}
            >
              <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                <Share2 size={17} color="#38bdf8" />
                <span style={{ fontWeight: 700, fontSize: 15 }}>Share This PC</span>
              </div>
              <span
                className={`ps-pill ${shareInfo?.active ? "emerald" : ""}`}
              >
                {shareInfo?.active ? "Online" : "Offline"}
              </span>
            </div>

            {shareInfo ? (
              <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
                <div className="ps-field">
                  <span className="ps-label">Internet Share Code (Works Anywhere)</span>
                  <div className="ps-code-row">
                    <span className="ps-code-text">
                      {shareInfo.internet_share_code || "Starting encrypted node..."}
                    </span>
                    <button
                      type="button"
                      className="ps-btn ps-btn-cyan ps-btn-sm"
                      disabled={!shareInfo.internet_share_code}
                      onClick={() =>
                        copyText("iroh", shareInfo.internet_share_code)
                      }
                    >
                      {copiedField === "iroh" ? <Check size={13} /> : <Copy size={13} />}
                      <span>{copiedField === "iroh" ? "Copied" : "Copy"}</span>
                    </button>
                  </div>
                </div>

                <div className="ps-field">
                  <span className="ps-label">Fast LAN URL</span>
                  <div className="ps-code-row">
                    <span className="ps-code-text">{shareInfo.share_url}</span>
                    <button
                      type="button"
                      className="ps-btn ps-btn-sm"
                      onClick={() => copyText("lan", shareInfo.share_url)}
                    >
                      {copiedField === "lan" ? <Check size={13} /> : <Copy size={13} />}
                      <span>{copiedField === "lan" ? "Copied" : "Copy"}</span>
                    </button>
                  </div>
                </div>

                <div
                  style={{
                    display: "flex",
                    alignItems: "center",
                    justifyContent: "space-between",
                    gap: 8,
                    marginTop: 4
                  }}
                >
                  <span style={{ fontSize: 12.5, color: "#8fa3bf" }}>
                    {shareInfo.shared_games_count} shared games
                  </span>
                  <div style={{ display: "flex", gap: 8 }}>
                    {!shareInfo.active && (
                      <button
                        type="button"
                        className="ps-btn ps-btn-emerald ps-btn-sm"
                        onClick={onStartSharing}
                      >
                        Start Sharing
                      </button>
                    )}
                    <button
                      type="button"
                      className="ps-btn ps-btn-sm"
                      onClick={onOpenAddGame}
                    >
                      <FolderPlus size={14} />
                      <span>Add Game</span>
                    </button>
                  </div>
                </div>
              </div>
            ) : (
              <button
                type="button"
                className="ps-btn ps-btn-cyan"
                onClick={onStartSharing}
              >
                Enable Sharing on This PC
              </button>
            )}
          </div>

          <form
            className="ps-glass-card"
            style={{ padding: 16, display: "flex", flexDirection: "column", gap: 12 }}
            onSubmit={handleSubmit}
          >
            <div style={{ fontWeight: 700, fontSize: 15 }}>Add Source</div>
            <div className="ps-tabs-bar">
              <button
                type="button"
                className={`ps-tab-btn ${addMode === "iroh" ? "active" : ""}`}
                onClick={() => setAddMode("iroh")}
              >
                <Radio size={14} />
                <span>Internet Code</span>
              </button>
              <button
                type="button"
                className={`ps-tab-btn ${addMode === "https" ? "active" : ""}`}
                onClick={() => setAddMode("https")}
              >
                <Globe size={14} />
                <span>HTTPS / LAN</span>
              </button>
              <button
                type="button"
                className={`ps-tab-btn ${addMode === "dht" ? "active" : ""}`}
                onClick={() => setAddMode("dht")}
              >
                <KeyRound size={14} />
                <span>DHT Key</span>
              </button>
            </div>

            {addMode === "iroh" && (
              <div className="ps-field">
                <label className="ps-label">Friend Internet Share Code</label>
                <input
                  className="ps-input ps-mono"
                  value={irohCode}
                  onChange={(event) => setIrohCode(event.target.value)}
                  placeholder="iroh:9f3a1c84d2e07b61..."
                />
              </div>
            )}

            {addMode === "https" && (
              <div className="ps-field">
                <label className="ps-label">Catalog URL</label>
                <input
                  className="ps-input"
                  value={httpsUrl}
                  onChange={(event) => setHttpsUrl(event.target.value)}
                  placeholder="https://catalog.example.org/opendepot/v1 or http://192.168.1.50:19420"
                />
              </div>
            )}

            {addMode === "dht" && (
              <>
                <div className="ps-field">
                  <label className="ps-label">DHT Ed25519 Public Key</label>
                  <input
                    className="ps-input ps-mono"
                    value={dhtKey}
                    onChange={(event) => setDhtKey(event.target.value)}
                    placeholder="ed25519:7f4c91b2..."
                  />
                </div>
                <div className="ps-field">
                  <label className="ps-label">Optional Salt</label>
                  <input
                    className="ps-input"
                    value={dhtSalt}
                    onChange={(event) => setDhtSalt(event.target.value)}
                    placeholder="stable"
                  />
                </div>
              </>
            )}

            {formError && (
              <div style={{ fontSize: 12.5, color: "#fecdd3" }}>{formError}</div>
            )}

            <button
              type="submit"
              className="ps-btn ps-btn-primary"
              disabled={submitting}
            >
              <Plus size={16} />
              <span>{submitting ? "Connecting..." : "Add Source"}</span>
            </button>
          </form>

          <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
            <div
              style={{
                display: "flex",
                alignItems: "center",
                justifyContent: "space-between"
              }}
            >
              <span className="ps-label">
                Connected Sources ({sources.length})
              </span>
              {sources.length > 0 && (
                <button
                  type="button"
                  className="ps-btn ps-btn-sm"
                  disabled={syncingAll}
                  onClick={onSyncAll}
                >
                  <RefreshCw size={13} />
                  <span>{syncingAll ? "Syncing..." : "Sync All"}</span>
                </button>
              )}
            </div>

            {sources.length === 0 ? (
              <div className="ps-glass-card" style={{ padding: 16, fontSize: 13, color: "#8fa3bf" }}>
                No external sources subscribed yet.
              </div>
            ) : (
              sources.map((source) => (
                <div
                  key={source.source_id}
                  className="ps-glass-card"
                  style={{ padding: 14, display: "flex", flexDirection: "column", gap: 8 }}
                >
                  <div
                    style={{
                      display: "flex",
                      alignItems: "flex-start",
                      justifyContent: "space-between",
                      gap: 10
                    }}
                  >
                    <div>
                      <div style={{ fontWeight: 700, fontSize: 14.5 }}>
                        {source.name}
                      </div>
                      <div style={{ fontSize: 12, color: "#8fa3bf", marginTop: 2 }}>
                        {source.entry_count} games, quorum {source.quorum_required}/{source.curators_total}, seq {source.seq}
                      </div>
                    </div>
                    <span className="ps-pill cyan">{source.transport_used}</span>
                  </div>

                  <div style={{ fontSize: 12, color: "#8fa3bf" }}>
                    Synced: {formatDateTime(source.last_synced_at)}
                  </div>

                  <div style={{ display: "flex", gap: 8, marginTop: 2 }}>
                    <button
                      type="button"
                      className="ps-btn ps-btn-sm"
                      onClick={() => onSyncSource(source.source_id)}
                    >
                      <RefreshCw size={13} />
                      <span>Sync</span>
                    </button>
                    <button
                      type="button"
                      className="ps-btn ps-btn-danger ps-btn-sm"
                      onClick={() => onRemoveSource(source.source_id)}
                    >
                      <Trash2 size={13} />
                      <span>Remove</span>
                    </button>
                  </div>
                </div>
              ))
            )}
          </div>
        </div>
      </aside>
    </div>
  );
}
