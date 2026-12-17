import { useMemo, useState } from "react";
import {
  CheckCircle2,
  FolderOpen,
  Play,
  Plus,
  Search,
  ShieldAlert,
  ShieldCheck,
  Trash2,
  XCircle
} from "lucide-react";
import type { InstalledGameView, VerifyResult } from "../types/opendepot";
import {
  formatBytes,
  formatDateTime,
  formatPlaytime,
  getCoverGradient
} from "../utils/format";
import { TrustBadge } from "./TrustBadge";

interface LibraryViewProps {
  installedGames: InstalledGameView[];
  onLaunch: (sourceId: string, gameId: string) => Promise<void>;
  onVerify: (sourceId: string, gameId: string) => Promise<VerifyResult>;
  onUninstall: (sourceId: string, gameId: string) => Promise<void>;
  onOpenDetail: (sourceId: string, gameId: string) => void;
  onOpenAddGame: () => void;
}

export function LibraryView({
  installedGames,
  onLaunch,
  onVerify,
  onUninstall,
  onOpenDetail,
  onOpenAddGame
}: LibraryViewProps) {
  const [query, setQuery] = useState("");
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [verifyResults, setVerifyResults] = useState<Record<string, VerifyResult>>({});
  const [confirmUninstall, setConfirmUninstall] = useState<InstalledGameView | null>(null);

  const filtered = useMemo(() => {
    const needle = query.trim().toLowerCase();
    if (!needle) {
      return installedGames;
    }
    return installedGames.filter(
      (game) =>
        game.title.toLowerCase().includes(needle) ||
        game.install_path.toLowerCase().includes(needle)
    );
  }, [installedGames, query]);

  const totalBytes = useMemo(
    () => installedGames.reduce((sum, game) => sum + game.size_bytes, 0),
    [installedGames]
  );

  const totalPlaytime = useMemo(
    () => installedGames.reduce((sum, game) => sum + game.playtime_seconds, 0),
    [installedGames]
  );

  const handleLaunch = async (game: InstalledGameView) => {
    const key = `launch:${game.source_id}:${game.game_id}`;
    setBusyKey(key);
    try {
      await onLaunch(game.source_id, game.game_id);
    } finally {
      setBusyKey(null);
    }
  };

  const handleVerify = async (game: InstalledGameView) => {
    const gameKey = `${game.source_id}:${game.game_id}`;
    const key = `verify:${gameKey}`;
    setBusyKey(key);
    try {
      const result = await onVerify(game.source_id, game.game_id);
      setVerifyResults((prev) => ({ ...prev, [gameKey]: result }));
    } finally {
      setBusyKey(null);
    }
  };

  const handleConfirmUninstall = async () => {
    if (!confirmUninstall) {
      return;
    }
    const key = `uninstall:${confirmUninstall.source_id}:${confirmUninstall.game_id}`;
    setBusyKey(key);
    try {
      await onUninstall(confirmUninstall.source_id, confirmUninstall.game_id);
      setConfirmUninstall(null);
    } finally {
      setBusyKey(null);
    }
  };

  return (
    <section className="view-container">
      <div className="view-header">
        <div>
          <h1 className="view-title">Installed Library</h1>
          <p className="view-subtitle tabular">
            {installedGames.length} installed titles, {formatBytes(totalBytes)} on disk, {formatPlaytime(totalPlaytime)} total playtime
          </p>
        </div>

        <div className="header-actions">
          <div className="search-box" style={{ flex: "0 1 250px" }}>
            <Search size={16} className="search-icon" />
            <input
              type="text"
              className="input"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              placeholder="Filter installed games..."
              aria-label="Filter installed games"
            />
          </div>

          <button
            type="button"
            className="btn btn-emerald"
            onClick={onOpenAddGame}
          >
            <Plus size={16} />
            <span>Add Game</span>
          </button>
        </div>
      </div>

      <div className="scroll-region">
        {filtered.length === 0 ? (
          <div className="empty-state">
            <FolderOpen size={32} color="#64748b" />
            <strong>
              {installedGames.length === 0
                ? "Your library is empty"
                : "No installed games match your filter"}
            </strong>
            <span>
              Install verified releases from Discover to launch and verify files locally.
            </span>
          </div>
        ) : (
          <div className="library-grid">
            {filtered.map((game) => {
              const gameKey = `${game.source_id}:${game.game_id}`;
              const cover = getCoverGradient(game.title);
              const isRevoked = game.trust_status === "revoked";
              const verification = verifyResults[gameKey];

              return (
                <article
                  key={gameKey}
                  className={`library-card ${isRevoked ? "revoked" : ""}`}
                >
                  <div className="library-card-top">
                    <div
                      className="library-thumb"
                      style={{ background: cover.background }}
                    >
                      {game.cover_url ? (
                        <img src={game.cover_url} alt={game.title} />
                      ) : (
                        cover.monogram
                      )}
                    </div>

                    <div style={{ flex: 1, minWidth: 0, display: "flex", flexDirection: "column", gap: "6px" }}>
                      <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: "8px" }}>
                        <button
                          type="button"
                          onClick={() => onOpenDetail(game.source_id, game.game_id)}
                          style={{
                            background: "transparent",
                            border: "none",
                            padding: 0,
                            color: "var(--text-primary)",
                            fontWeight: 700,
                            fontSize: "16px",
                            textAlign: "left",
                            overflow: "hidden",
                            textOverflow: "ellipsis",
                            whiteSpace: "nowrap"
                          }}
                        >
                          {game.title}
                        </button>
                        <span className="game-version tabular">v{game.version}</span>
                      </div>
                      <TrustBadge status={game.trust_status} compact />
                    </div>
                  </div>

                  {isRevoked && (
                    <div className="alert-banner alert-danger" style={{ padding: "10px 12px" }}>
                      <ShieldAlert size={18} style={{ flexShrink: 0, marginTop: "1px" }} />
                      <div style={{ fontSize: "12.5px" }}>
                        <strong>Launch Blocked</strong>
                        <div style={{ marginTop: "2px" }}>
                          {game.revocation_reason ??
                            "Revoked by source curators. Uninstall or wait for a patched release."}
                        </div>
                      </div>
                    </div>
                  )}

                  <div className="library-meta-grid tabular">
                    <div className="meta-row">
                      <span className="meta-label">Playtime</span>
                      <span className="meta-value">{formatPlaytime(game.playtime_seconds)}</span>
                    </div>
                    <div className="meta-row">
                      <span className="meta-label">Size</span>
                      <span className="meta-value">{formatBytes(game.size_bytes)}</span>
                    </div>
                    <div className="meta-row">
                      <span className="meta-label">Last Played</span>
                      <span className="meta-value">{formatDateTime(game.last_played_at)}</span>
                    </div>
                  </div>

                  <div className="code-box mono" style={{ fontSize: "11px" }}>
                    <span style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                      {game.install_path}
                    </span>
                  </div>

                  {verification && (
                    <div
                      className={`alert-banner ${
                        verification.ok ? "alert-success" : "alert-danger"
                      }`}
                      style={{ padding: "9px 12px", fontSize: "12px" }}
                    >
                      {verification.ok ? (
                        <CheckCircle2 size={16} style={{ flexShrink: 0 }} />
                      ) : (
                        <XCircle size={16} style={{ flexShrink: 0 }} />
                      )}
                      <span>{verification.message}</span>
                    </div>
                  )}

                  <div className="library-actions">
                    {isRevoked ? (
                      <button type="button" className="btn btn-danger" disabled>
                        <ShieldAlert size={15} />
                        <span>Launch Blocked</span>
                      </button>
                    ) : (
                      <button
                        type="button"
                        className="btn btn-emerald"
                        onClick={() => handleLaunch(game)}
                        disabled={busyKey === `launch:${gameKey}`}
                      >
                        <Play size={15} />
                        <span>
                          {busyKey === `launch:${gameKey}` ? "Launching..." : "Launch"}
                        </span>
                      </button>
                    )}

                    <button
                      type="button"
                      className="btn"
                      onClick={() => handleVerify(game)}
                      disabled={busyKey === `verify:${gameKey}`}
                    >
                      <ShieldCheck size={15} />
                      <span>
                        {busyKey === `verify:${gameKey}` ? "Verifying..." : "Verify Files"}
                      </span>
                    </button>

                    <button
                      type="button"
                      className="btn btn-ghost"
                      style={{ marginLeft: "auto", color: "#fca5a5" }}
                      onClick={() => setConfirmUninstall(game)}
                    >
                      <Trash2 size={15} />
                      <span>Uninstall</span>
                    </button>
                  </div>
                </article>
              );
            })}
          </div>
        )}
      </div>

      {confirmUninstall && (
        <div
          className="modal-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label="Confirm Uninstall"
          onClick={(event) => {
            if (event.target === event.currentTarget) {
              setConfirmUninstall(null);
            }
          }}
        >
          <div className="modal-panel modal-panel-sm">
            <div className="modal-body">
              <h2 className="view-title" style={{ fontSize: "19px" }}>
                Uninstall {confirmUninstall.title}?
              </h2>
              <p className="view-subtitle" style={{ margin: 0 }}>
                This removes {formatBytes(confirmUninstall.size_bytes)} from{" "}
                <span className="mono">{confirmUninstall.install_path}</span>. Your save data paths outside the install folder are preserved.
              </p>
              <div style={{ display: "flex", justifyContent: "flex-end", gap: "10px", marginTop: "8px" }}>
                <button
                  type="button"
                  className="btn"
                  onClick={() => setConfirmUninstall(null)}
                >
                  Cancel
                </button>
                <button
                  type="button"
                  className="btn btn-danger"
                  onClick={handleConfirmUninstall}
                  disabled={
                    busyKey ===
                    `uninstall:${confirmUninstall.source_id}:${confirmUninstall.game_id}`
                  }
                >
                  <Trash2 size={15} />
                  <span>Confirm Uninstall</span>
                </button>
              </div>
            </div>
          </div>
        </div>
      )}
    </section>
  );
}
