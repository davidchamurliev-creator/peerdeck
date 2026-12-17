import { useEffect, useState, type FormEvent } from "react";
import {
  CheckCircle2,
  FolderOpen,
  HardDrive,
  Loader2,
  Plus,
  Search,
  Share2,
  Terminal,
  X
} from "lucide-react";
import * as api from "../api/client";
import type {
  AddLocalGameRequest,
  CatalogEntryView,
  FolderScanResult
} from "../types/opendepot";
import { formatBytes } from "../utils/format";

interface AddGameModalProps {
  open: boolean;
  onClose: () => void;
  onAdded: (entry: CatalogEntryView) => void;
}

export function AddGameModal({ open, onClose, onAdded }: AddGameModalProps) {
  const [folderPath, setFolderPath] = useState("");
  const [scanResult, setScanResult] = useState<FolderScanResult | null>(null);
  const [scanning, setScanning] = useState(false);

  const [title, setTitle] = useState("");
  const [gameId, setGameId] = useState("");
  const [version, setVersion] = useState("1.0.0");
  const [executable, setExecutable] = useState("");
  const [customExecutable, setCustomExecutable] = useState(false);
  const [genresText, setGenresText] = useState("");
  const [summary, setSummary] = useState("");

  const [submitting, setSubmitting] = useState(false);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);

  useEffect(() => {
    if (!open) {
      return;
    }
    const handleKey = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !submitting) {
        onClose();
      }
    };
    window.addEventListener("keydown", handleKey);
    return () => window.removeEventListener("keydown", handleKey);
  }, [open, submitting, onClose]);

  if (!open) {
    return null;
  }

  const resetForm = () => {
    setFolderPath("");
    setScanResult(null);
    setTitle("");
    setGameId("");
    setVersion("1.0.0");
    setExecutable("");
    setCustomExecutable(false);
    setGenresText("");
    setSummary("");
    setErrorMessage(null);
  };

  const handleClose = () => {
    if (submitting) {
      return;
    }
    resetForm();
    onClose();
  };

  const runScan = async (targetPath: string) => {
    const trimmed = targetPath.trim();
    if (!trimmed) {
      setErrorMessage("Enter or choose a game folder first.");
      return;
    }
    setScanning(true);
    setErrorMessage(null);
    try {
      const scanned = await api.scanGameFolder(trimmed);
      setFolderPath(scanned.folder_path);
      setScanResult(scanned);
      setTitle(scanned.suggested_title);
      setGameId(scanned.suggested_game_id);
      if (scanned.executables.length > 0) {
        setExecutable(scanned.executables[0]);
        setCustomExecutable(false);
      } else {
        setExecutable("");
        setCustomExecutable(true);
      }
    } catch (error) {
      setScanResult(null);
      setErrorMessage(
        error instanceof Error ? error.message : "Unable to scan selected folder."
      );
    } finally {
      setScanning(false);
    }
  };

  const handleChooseFolder = async () => {
    setErrorMessage(null);
    try {
      const picked = await api.pickFolder();
      if (picked) {
        setFolderPath(picked);
        await runScan(picked);
      }
    } catch (error) {
      setErrorMessage(
        error instanceof Error ? error.message : "Could not open folder picker."
      );
    }
  };

  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault();
    setErrorMessage(null);

    if (!folderPath.trim()) {
      setErrorMessage("Choose a game folder first.");
      return;
    }
    if (!title.trim()) {
      setErrorMessage("Enter a game title.");
      return;
    }
    if (!executable.trim()) {
      setErrorMessage("Select or enter the relative executable path inside the folder.");
      return;
    }

    const genres = genresText
      .split(",")
      .map((item) => item.trim())
      .filter(Boolean);

    const request: AddLocalGameRequest = {
      folder_path: folderPath.trim(),
      title: title.trim(),
      game_id: gameId.trim(),
      version: version.trim() || "1.0.0",
      executable: executable.trim(),
      genres,
      summary: summary.trim()
    };

    setSubmitting(true);
    try {
      const created = await api.addLocalGame(request);
      resetForm();
      onAdded(created);
      onClose();
    } catch (error) {
      setErrorMessage(
        error instanceof Error ? error.message : "Failed to add and share game."
      );
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div
      className="modal-backdrop"
      role="dialog"
      aria-modal="true"
      aria-label="Add and Share Local Game"
      onClick={(event) => {
        if (event.target === event.currentTarget) {
          handleClose();
        }
      }}
    >
      <div className="modal-panel" style={{ width: "min(640px, 100%)" }}>
        <form onSubmit={handleSubmit} className="modal-body">
          <div className="panel-card-header">
            <div>
              <h2 className="view-title" style={{ fontSize: "20px" }}>
                Add and Share Game
              </h2>
              <p className="view-subtitle" style={{ marginTop: "2px" }}>
                Pick an installed game folder. Peerdeck signs, packs, and shares it over Internet P2P and LAN automatically.
              </p>
            </div>
            <button
              type="button"
              className="btn btn-icon btn-ghost"
              onClick={handleClose}
              disabled={submitting}
              aria-label="Close add game modal"
            >
              <X size={18} />
            </button>
          </div>

          <div className="form-field">
            <label className="form-label" htmlFor="add-game-folder">
              1. Game Folder
            </label>
            <div style={{ display: "flex", gap: "8px", flexWrap: "wrap" }}>
              <button
                type="button"
                className="btn btn-primary"
                onClick={handleChooseFolder}
                disabled={scanning || submitting}
              >
                <FolderOpen size={15} />
                <span>Choose Folder</span>
              </button>
              <input
                id="add-game-folder"
                type="text"
                className="input mono"
                style={{ flex: "1 1 260px" }}
                value={folderPath}
                onChange={(event) => setFolderPath(event.target.value)}
                placeholder="Paste folder path or click Choose Folder"
                disabled={submitting}
              />
              <button
                type="button"
                className="btn"
                onClick={() => runScan(folderPath)}
                disabled={scanning || submitting || !folderPath.trim()}
              >
                {scanning ? <Loader2 size={15} className="spin" /> : <Search size={15} />}
                <span>{scanning ? "Scanning..." : "Scan"}</span>
              </button>
            </div>
          </div>

          {scanResult && (
            <div className="scan-summary-strip tabular">
              <span className="metric-chip" style={{ color: "#6ee7b7" }}>
                <CheckCircle2 size={14} />
                <span>Folder scanned</span>
              </span>
              <span className="metric-chip">
                <HardDrive size={14} color="#38bdf8" />
                <span>{formatBytes(scanResult.total_size_bytes)}</span>
              </span>
              <span>{scanResult.file_count} files</span>
              <span className="tag">{scanResult.platform}</span>
            </div>
          )}

          <div
            style={{
              display: "grid",
              gridTemplateColumns: "1.6fr 1fr",
              gap: "12px"
            }}
          >
            <div className="form-field">
              <label className="form-label" htmlFor="add-game-title">
                2. Game Title
              </label>
              <input
                id="add-game-title"
                type="text"
                className="input"
                value={title}
                onChange={(event) => setTitle(event.target.value)}
                placeholder="Example: Cyber Drifter"
                disabled={submitting}
                required
              />
            </div>

            <div className="form-field">
              <label className="form-label" htmlFor="add-game-version">
                Version
              </label>
              <input
                id="add-game-version"
                type="text"
                className="input tabular"
                value={version}
                onChange={(event) => setVersion(event.target.value)}
                placeholder="1.0.0"
                disabled={submitting}
                required
              />
            </div>
          </div>

          <div className="form-field">
            <div className="panel-card-header">
              <label className="form-label" htmlFor="add-game-exec">
                Launch Executable
              </label>
              {scanResult && scanResult.executables.length > 0 && (
                <button
                  type="button"
                  className="btn btn-ghost btn-sm"
                  style={{ height: "24px", padding: "0 8px" }}
                  onClick={() => setCustomExecutable((prev) => !prev)}
                  disabled={submitting}
                >
                  {customExecutable ? "Use detected list" : "Enter manually"}
                </button>
              )}
            </div>

            {!customExecutable && scanResult && scanResult.executables.length > 0 ? (
              <select
                id="add-game-exec"
                className="select mono"
                value={executable}
                onChange={(event) => setExecutable(event.target.value)}
                disabled={submitting}
                required
              >
                {scanResult.executables.map((exe) => (
                  <option key={exe} value={exe}>
                    {exe}
                  </option>
                ))}
              </select>
            ) : (
              <div style={{ display: "flex", alignItems: "center", gap: "8px" }}>
                <Terminal size={15} color="#94a3b8" />
                <input
                  id="add-game-exec"
                  type="text"
                  className="input mono"
                  style={{ flex: 1 }}
                  value={executable}
                  onChange={(event) => setExecutable(event.target.value)}
                  placeholder="Game.exe or bin/game"
                  disabled={submitting}
                  required
                />
              </div>
            )}
            <span className="form-hint">
              Relative path inside the selected game folder. Files stay in place with zero duplication.
            </span>
          </div>

          <div
            style={{
              display: "grid",
              gridTemplateColumns: "1fr 1fr",
              gap: "12px"
            }}
          >
            <div className="form-field">
              <label className="form-label" htmlFor="add-game-genres">
                Genres (Optional)
              </label>
              <input
                id="add-game-genres"
                type="text"
                className="input"
                value={genresText}
                onChange={(event) => setGenresText(event.target.value)}
                placeholder="Action, RPG, Co-op"
                disabled={submitting}
              />
            </div>

            <div className="form-field">
              <label className="form-label" htmlFor="add-game-summary">
                Short Note (Optional)
              </label>
              <input
                id="add-game-summary"
                type="text"
                className="input"
                value={summary}
                onChange={(event) => setSummary(event.target.value)}
                placeholder="Personal backup or LAN co-op build"
                disabled={submitting}
              />
            </div>
          </div>

          {submitting && (
            <div className="alert-banner alert-success">
              <Loader2 size={18} className="spin" style={{ flexShrink: 0 }} />
              <div>
                <strong>Hashing files and creating P2P share...</strong>
                <div style={{ marginTop: "2px", fontSize: "12px" }}>
                  Large games may take a moment while piece hashes are generated.
                </div>
              </div>
            </div>
          )}

          {errorMessage && (
            <div className="alert-banner alert-danger" style={{ padding: "10px 12px" }}>
              <span>{errorMessage}</span>
            </div>
          )}

          <div
            style={{
              display: "flex",
              justifyContent: "flex-end",
              gap: "10px",
              marginTop: "4px"
            }}
          >
            <button
              type="button"
              className="btn"
              onClick={handleClose}
              disabled={submitting}
            >
              Cancel
            </button>
            <button
              type="submit"
              className="btn btn-emerald"
              disabled={submitting || scanning || !folderPath.trim()}
            >
              {submitting ? (
                <Loader2 size={15} className="spin" />
              ) : (
                <Share2 size={15} />
              )}
              <span>
                {submitting ? "Hashing and Sharing..." : "Add and Share Game"}
              </span>
            </button>
          </div>
        </form>
      </div>
    </div>
  );
}

export function AddGameButton({
  onClick,
  fullWidth = false
}: {
  onClick: () => void;
  fullWidth?: boolean;
}) {
  return (
    <button
      type="button"
      className={`btn btn-emerald ${fullWidth ? "sidebar-add-btn" : ""}`}
      onClick={onClick}
    >
      <Plus size={16} />
      <span>Add Game</span>
    </button>
  );
}
