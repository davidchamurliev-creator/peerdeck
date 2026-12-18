import { useMemo, useState } from "react";
import {
  ArrowRightLeft,
  CheckCircle2,
  FolderOpen,
  FolderPlus,
  HardDrive,
  Star,
  Trash2
} from "lucide-react";
import type {
  InstalledGameView,
  LibraryFolderView
} from "../types/opendepot";
import { formatBytes, getCoverGradient } from "../utils/format";
import { SafeImage } from "./SafeImage";

interface StorageViewProps {
  folders: LibraryFolderView[];
  installedGames: InstalledGameView[];
  onAddFolder: (label: string, path: string) => Promise<void>;
  onPickFolder: () => Promise<string | null>;
  onRemoveFolder: (folderId: string) => Promise<void>;
  onSetDefaultFolder: (folderId: string) => Promise<void>;
  onMoveGame: (
    sourceId: string,
    gameId: string,
    targetFolderId: string
  ) => Promise<void>;
  onVerifyAll: (game: InstalledGameView) => Promise<void>;
  onOpenFolder: (game: InstalledGameView) => Promise<void>;
  onUninstall: (sourceId: string, gameId: string) => Promise<void>;
}

export function StorageView({
  folders,
  installedGames,
  onAddFolder,
  onPickFolder,
  onRemoveFolder,
  onSetDefaultFolder,
  onMoveGame,
  onVerifyAll,
  onOpenFolder,
  onUninstall
}: StorageViewProps) {
  const [selectedFolderId, setSelectedFolderId] = useState<string>("all");
  const [addingFolder, setAddingFolder] = useState(false);
  const [newLabel, setNewLabel] = useState("");
  const [newPath, setNewPath] = useState("");
  const [moveTargets, setMoveTargets] = useState<Record<string, string>>({});
  const [busyGameKey, setBusyGameKey] = useState<string | null>(null);
  const [confirmUninstallKey, setConfirmUninstallKey] = useState<string | null>(null);
  const [submittingFolder, setSubmittingFolder] = useState(false);

  const totalPeerdeckBytes = useMemo(
    () => installedGames.reduce((acc, g) => acc + g.size_bytes, 0),
    [installedGames]
  );

  const filteredGames = useMemo(() => {
    if (selectedFolderId === "all") {
      return installedGames;
    }
    const targetFolder = folders.find((f) => f.folder_id === selectedFolderId);
    return installedGames.filter((game) => {
      if (game.folder_id) {
        return game.folder_id === selectedFolderId;
      }
      if (targetFolder) {
        return game.install_path
          .toLowerCase()
          .startsWith(targetFolder.path.toLowerCase());
      }
      return false;
    });
  }, [installedGames, selectedFolderId, folders]);

  const handleBrowseNewFolder = async () => {
    try {
      const picked = await onPickFolder();
      if (!picked) {
        return;
      }
      setNewPath(picked);
      if (!newLabel.trim()) {
        const normalized = picked.replace(/\\/g, "/");
        const drivePrefix = normalized.match(/^([A-Za-z]:)/)?.[1];
        const tail = normalized.split("/").filter(Boolean).pop() ?? "Games";
        setNewLabel(drivePrefix ? `${drivePrefix}\\ ${tail}` : tail);
      }
    } catch {
      return;
    }
  };

  const handleSubmitFolder = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!newPath.trim()) {
      return;
    }
    setSubmittingFolder(true);
    try {
      await onAddFolder(newLabel.trim() || newPath.trim(), newPath.trim());
      setNewLabel("");
      setNewPath("");
      setAddingFolder(false);
    } finally {
      setSubmittingFolder(false);
    }
  };

  return (
    <div className="ps-scroll-view">
      <div className="ps-section-header">
        <div>
          <h1 className="ps-section-title">Storage</h1>
          <p className="ps-section-subtitle">
            {installedGames.length} installed games using {formatBytes(totalPeerdeckBytes)} across {folders.length} library drives
          </p>
        </div>

        <button
          type="button"
          className="ps-btn ps-btn-cyan"
          onClick={() => setAddingFolder((prev) => !prev)}
        >
          <FolderPlus size={16} />
          <span>Add Library Folder</span>
        </button>
      </div>

      {addingFolder && (
        <form
          className="ps-glass-card"
          style={{
            marginBottom: 20,
            display: "grid",
            gridTemplateColumns: "1fr 1.6fr auto auto",
            gap: 12,
            alignItems: "end"
          }}
          onSubmit={handleSubmitFolder}
        >
          <div className="ps-field">
            <label className="ps-label">Drive Label</label>
            <input
              className="ps-input"
              value={newLabel}
              onChange={(event) => setNewLabel(event.target.value)}
              placeholder="D:\ Fast SSD"
            />
          </div>
          <div className="ps-field">
            <label className="ps-label">Folder Path</label>
            <div style={{ display: "flex", gap: 8 }}>
              <input
                className="ps-input ps-mono"
                value={newPath}
                onChange={(event) => setNewPath(event.target.value)}
                placeholder="D:/Games/Peerdeck"
              />
              <button
                type="button"
                className="ps-btn"
                onClick={handleBrowseNewFolder}
              >
                Browse
              </button>
            </div>
          </div>
          <button
            type="submit"
            className="ps-btn ps-btn-primary"
            disabled={submittingFolder || !newPath.trim()}
          >
            {submittingFolder ? "Adding..." : "Add Drive"}
          </button>
          <button
            type="button"
            className="ps-btn"
            onClick={() => setAddingFolder(false)}
          >
            Cancel
          </button>
        </form>
      )}

      <div className="ps-drive-grid">
        {folders.map((folder) => {
          const peerPct =
            folder.total_bytes > 0 && folder.peerdeck_bytes > 0
              ? Math.max(2, (folder.peerdeck_bytes / folder.total_bytes) * 100)
              : 0;
          const otherPct =
            folder.total_bytes > 0
              ? (folder.other_bytes / folder.total_bytes) * 100
              : 0;
          const selected = selectedFolderId === folder.folder_id;

          return (
            <div
              key={folder.folder_id}
              className={`ps-drive-card ${selected ? "selected" : ""}`}
              onClick={() =>
                setSelectedFolderId(selected ? "all" : folder.folder_id)
              }
            >
              <div
                style={{
                  display: "flex",
                  alignItems: "flex-start",
                  justifyContent: "space-between",
                  gap: 10
                }}
              >
                <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
                  <div
                    style={{
                      width: 38,
                      height: 38,
                      borderRadius: 12,
                      background: "rgba(56, 189, 248, 0.14)",
                      display: "grid",
                      placeItems: "center",
                      color: "#38bdf8"
                    }}
                  >
                    <HardDrive size={19} />
                  </div>
                  <div>
                    <div style={{ fontWeight: 700, fontSize: 15 }}>
                      {folder.label}
                    </div>
                    <div className="ps-mono" style={{ fontSize: 11.5, color: "#8fa3bf" }}>
                      {folder.path}
                    </div>
                  </div>
                </div>
                {folder.is_default && (
                  <span className="ps-pill cyan">
                    <Star size={11} />
                    <span>Default</span>
                  </span>
                )}
              </div>

              <div className="ps-capacity-bar">
                <div
                  className="ps-cap-peerdeck"
                  style={{ width: `${Math.min(100, peerPct)}%` }}
                />
                <div
                  className="ps-cap-other"
                  style={{ width: `${Math.min(100 - peerPct, otherPct)}%` }}
                />
              </div>

              <div className="ps-cap-legend">
                <span>
                  <span className="ps-legend-dot" style={{ background: "#38bdf8" }} />
                  Peerdeck {formatBytes(folder.peerdeck_bytes)}
                </span>
                <span>
                  <span
                    className="ps-legend-dot"
                    style={{ background: "rgba(148, 163, 184, 0.55)" }}
                  />
                  Other {formatBytes(folder.other_bytes)}
                </span>
                <span>
                  <span
                    className="ps-legend-dot"
                    style={{ background: "rgba(15, 23, 42, 0.95)", border: "1px solid #475569" }}
                  />
                  Free {formatBytes(folder.free_bytes)}
                </span>
              </div>

              <div
                style={{
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "space-between",
                  paddingTop: 6,
                  borderTop: "1px solid rgba(255, 255, 255, 0.08)"
                }}
                onClick={(event) => event.stopPropagation()}
              >
                <span style={{ fontSize: 12.5, color: "#cbd5e1" }}>
                  {folder.game_count} games
                </span>
                <div style={{ display: "flex", gap: 8 }}>
                  {!folder.is_default && (
                    <button
                      type="button"
                      className="ps-btn ps-btn-sm"
                      onClick={() => onSetDefaultFolder(folder.folder_id)}
                    >
                      Set Default
                    </button>
                  )}
                  <button
                    type="button"
                    className="ps-btn ps-btn-danger ps-btn-sm"
                    disabled={folder.is_default || folder.game_count > 0}
                    onClick={() => onRemoveFolder(folder.folder_id)}
                    title={
                      folder.is_default
                        ? "Set another drive as default first"
                        : folder.game_count > 0
                        ? "Move or uninstall games before removing drive"
                        : "Remove library folder"
                    }
                  >
                    Remove
                  </button>
                </div>
              </div>
            </div>
          );
        })}
      </div>

      <div className="ps-glass-card" style={{ padding: 0, overflow: "hidden" }}>
        <div
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            padding: "16px 20px",
            borderBottom: "1px solid rgba(255, 255, 255, 0.08)"
          }}
        >
          <div style={{ fontWeight: 700, fontSize: 16 }}>
            Installed Games{" "}
            {selectedFolderId !== "all" &&
              `in ${folders.find((f) => f.folder_id === selectedFolderId)?.label ?? "Drive"}`}
          </div>
          {selectedFolderId !== "all" && (
            <button
              type="button"
              className="ps-btn ps-btn-sm"
              onClick={() => setSelectedFolderId("all")}
            >
              Show All Drives
            </button>
          )}
        </div>

        {filteredGames.length === 0 ? (
          <div style={{ padding: 28, color: "#8fa3bf", fontSize: 14 }}>
            No games installed on this drive yet.
          </div>
        ) : (
          <div style={{ overflowX: "auto" }}>
            <table className="ps-storage-table">
              <thead>
                <tr>
                  <th>Game</th>
                  <th>Size</th>
                  <th>Move to Drive</th>
                  <th style={{ textAlign: "right" }}>Actions</th>
                </tr>
              </thead>
              <tbody>
                {filteredGames.map((game) => {
                  const rowKey = `${game.source_id}::${game.game_id}`;
                  const otherFolders = folders.filter(
                    (f) => f.folder_id !== game.folder_id
                  );
                  const chosenTarget =
                    moveTargets[rowKey] ?? otherFolders[0]?.folder_id ?? "";
                  const gradient = getCoverGradient(game.title);

                  return (
                    <tr key={rowKey}>
                      <td>
                        <div style={{ display: "flex", alignItems: "center", gap: 12 }}>
                          <div
                            style={{
                              width: 44,
                              height: 56,
                              borderRadius: 10,
                              overflow: "hidden",
                              background: gradient.background,
                              flexShrink: 0,
                              display: "grid",
                              placeItems: "center",
                              fontWeight: 800
                            }}
                          >
                            <SafeImage
                              src={game.cover_url}
                              alt={game.title}
                              style={{ width: "100%", height: "100%", objectFit: "cover" }}
                              fallback={<span>{gradient.monogram}</span>}
                            />
                          </div>
                          <div>
                            <div style={{ fontWeight: 700, fontSize: 14.5 }}>
                              {game.title}
                            </div>
                            <div className="ps-mono" style={{ fontSize: 11.5, color: "#8fa3bf", marginTop: 2 }}>
                              v{game.version} {game.install_path}
                            </div>
                          </div>
                        </div>
                      </td>

                      <td style={{ fontWeight: 700, whiteSpace: "nowrap" }}>
                        {formatBytes(game.size_bytes)}
                      </td>

                      <td>
                        {otherFolders.length > 0 ? (
                          <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                            <select
                              className="ps-select"
                              style={{ width: 175, padding: "6px 10px", fontSize: 12.5 }}
                              value={chosenTarget}
                              onChange={(event) =>
                                setMoveTargets((prev) => ({
                                  ...prev,
                                  [rowKey]: event.target.value
                                }))
                              }
                            >
                              {otherFolders.map((folder) => (
                                <option key={folder.folder_id} value={folder.folder_id}>
                                  {folder.label} ({formatBytes(folder.free_bytes)} free)
                                </option>
                              ))}
                            </select>
                            <button
                              type="button"
                              className="ps-btn ps-btn-sm"
                              disabled={busyGameKey === rowKey || !chosenTarget}
                              onClick={async () => {
                                setBusyGameKey(rowKey);
                                try {
                                  await onMoveGame(
                                    game.source_id,
                                    game.game_id,
                                    chosenTarget
                                  );
                                } finally {
                                  setBusyGameKey(null);
                                }
                              }}
                            >
                              <ArrowRightLeft size={13} />
                              <span>Move</span>
                            </button>
                          </div>
                        ) : (
                          <span style={{ fontSize: 12, color: "#8fa3bf" }}>
                            Add another drive to move
                          </span>
                        )}
                      </td>

                      <td>
                        <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
                          <button
                            type="button"
                            className="ps-btn ps-btn-sm"
                            onClick={() => onVerifyAll(game)}
                            title="Verify All Files"
                          >
                            <CheckCircle2 size={13} />
                            <span>Verify All</span>
                          </button>
                          <button
                            type="button"
                            className="ps-btn ps-btn-sm"
                            onClick={() => onOpenFolder(game)}
                            title="Open Folder"
                          >
                            <FolderOpen size={13} />
                            <span>Open Folder</span>
                          </button>
                          {confirmUninstallKey === rowKey ? (
                            <>
                              <button
                                type="button"
                                className="ps-btn ps-btn-danger ps-btn-sm"
                                disabled={busyGameKey === rowKey}
                                onClick={async () => {
                                  setBusyGameKey(rowKey);
                                  try {
                                    await onUninstall(game.source_id, game.game_id);
                                    setConfirmUninstallKey(null);
                                  } finally {
                                    setBusyGameKey(null);
                                  }
                                }}
                              >
                                <Trash2 size={13} />
                                <span>Confirm</span>
                              </button>
                              <button
                                type="button"
                                className="ps-btn ps-btn-sm"
                                onClick={() => setConfirmUninstallKey(null)}
                              >
                                Cancel
                              </button>
                            </>
                          ) : (
                            <button
                              type="button"
                              className="ps-btn ps-btn-danger ps-btn-sm"
                              onClick={() => setConfirmUninstallKey(rowKey)}
                            >
                              <Trash2 size={13} />
                              <span>Uninstall</span>
                            </button>
                          )}
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}
      </div>
    </div>
  );
}
