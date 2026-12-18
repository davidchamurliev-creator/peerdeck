import { useEffect, useState } from "react";
import {
  Check,
  FolderOpen,
  FolderSearch,
  ImagePlus,
  Layers,
  Plus,
  Search,
  Sparkles,
  Upload,
  X
} from "lucide-react";
import * as api from "../api/client";
import type {
  ArtworkCandidate,
  BulkScanGameCandidate,
  CatalogEntryView,
  FolderScanResult
} from "../types/opendepot";
import { formatBytes, getCoverGradient } from "../utils/format";
import { SafeImage } from "./SafeImage";

interface AddGameModalProps {
  open: boolean;
  initialTab?: "single" | "bulk";
  onClose: () => void;
  onAdded: (entries: CatalogEntryView[]) => Promise<void>;
}

type ModalTab = "single" | "bulk";

export function AddGameModal({
  open,
  initialTab = "single",
  onClose,
  onAdded
}: AddGameModalProps) {
  const [tab, setTab] = useState<ModalTab>(initialTab);

  const [folderPath, setFolderPath] = useState("");
  const [scanResult, setScanResult] = useState<FolderScanResult | null>(null);
  const [scanning, setScanning] = useState(false);
  const [title, setTitle] = useState("");
  const [gameId, setGameId] = useState("");
  const [version, setVersion] = useState("1.0.0");
  const [executable, setExecutable] = useState("");
  const [genresText, setGenresText] = useState("Local");
  const [summary, setSummary] = useState("");

  const [autoFetchArtwork, setAutoFetchArtwork] = useState(true);
  const [artworkQuery, setArtworkQuery] = useState("");
  const [artworkQueryTouched, setArtworkQueryTouched] = useState(false);
  const [artworkCandidates, setArtworkCandidates] = useState<ArtworkCandidate[]>([]);
  const [searchingArtwork, setSearchingArtwork] = useState(false);
  const [selectedArtwork, setSelectedArtwork] = useState<ArtworkCandidate | null>(null);
  const [customCoverPath, setCustomCoverPath] = useState<string | null>(null);
  const [customHeroPath, setCustomHeroPath] = useState<string | null>(null);

  const [bulkRoot, setBulkRoot] = useState("");
  const [bulkScanning, setBulkScanning] = useState(false);
  const [bulkCandidates, setBulkCandidates] = useState<BulkScanGameCandidate[]>([]);
  const [bulkSelected, setBulkSelected] = useState<Record<string, boolean>>({});
  const [bulkExecutables, setBulkExecutables] = useState<Record<string, string>>({});
  const [bulkProgress, setBulkProgress] = useState<{
    done: number;
    total: number;
    currentTitle: string;
  } | null>(null);

  const [submitting, setSubmitting] = useState(false);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);

  useEffect(() => {
    if (open) {
      setTab(initialTab);
    } else {
      setTab("single");
      setFolderPath("");
      setScanResult(null);
      setTitle("");
      setGameId("");
      setVersion("1.0.0");
      setExecutable("");
      setGenresText("Local");
      setSummary("");
      setAutoFetchArtwork(true);
      setArtworkQuery("");
      setArtworkQueryTouched(false);
      setArtworkCandidates([]);
      setSelectedArtwork(null);
      setCustomCoverPath(null);
      setCustomHeroPath(null);
      setBulkRoot("");
      setBulkCandidates([]);
      setBulkSelected({});
      setBulkExecutables({});
      setBulkProgress(null);
      setErrorMessage(null);
    }
  }, [open, initialTab]);

  if (!open) {
    return null;
  }

  const runScanSingle = async (path: string) => {
    setScanning(true);
    setErrorMessage(null);
    try {
      const result = await api.scanGameFolder(path);
      setScanResult(result);
      setTitle(result.suggested_title);
      setGameId(result.suggested_game_id);
      setExecutable(result.executables[0] ?? "");
      setArtworkQuery(result.suggested_title);
      setArtworkQueryTouched(false);
    } catch (error) {
      setErrorMessage(
        error instanceof Error ? error.message : "Failed to scan game folder."
      );
    } finally {
      setScanning(false);
    }
  };

  const handleChooseSingleFolder = async () => {
    setErrorMessage(null);
    try {
      const picked = await api.pickFolder();
      if (!picked) {
        return;
      }
      setFolderPath(picked);
      await runScanSingle(picked);
    } catch (error) {
      setErrorMessage(
        error instanceof Error ? error.message : "Failed to open folder picker."
      );
    }
  };

  const handleSearchArtwork = async () => {
    const query = artworkQuery.trim() || title.trim();
    if (!query) {
      return;
    }
    setSearchingArtwork(true);
    setErrorMessage(null);
    try {
      const results = await api.searchArtwork(query);
      setArtworkCandidates(results);
    } catch (error) {
      setErrorMessage(
        error instanceof Error ? error.message : "Artwork search failed."
      );
    } finally {
      setSearchingArtwork(false);
    }
  };

  const handlePickCustomArtwork = async (kind: "cover" | "hero") => {
    setErrorMessage(null);
    try {
      const file = await api.pickImageFile();
      if (!file) {
        return;
      }
      if (kind === "cover") {
        setCustomCoverPath(file);
      } else {
        setCustomHeroPath(file);
      }
    } catch (error) {
      setErrorMessage(
        error instanceof Error ? error.message : "Failed to pick image file."
      );
    }
  };

  const handleSubmitSingle = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!folderPath.trim() || !title.trim() || !gameId.trim()) {
      setErrorMessage("Choose a game folder and provide a title and game ID.");
      return;
    }
    if (!executable.trim()) {
      setErrorMessage("Provide the relative executable path for this game.");
      return;
    }
    setSubmitting(true);
    setErrorMessage(null);
    try {
      const genres = genresText
        .split(",")
        .map((item) => item.trim())
        .filter(Boolean);
      const entry = await api.addLocalGame({
        folder_path: folderPath.trim(),
        title: title.trim(),
        game_id: gameId.trim(),
        version: version.trim() || "1.0.0",
        executable: executable.trim(),
        genres: genres.length > 0 ? genres : ["Local"],
        summary: summary.trim(),
        auto_fetch_artwork: autoFetchArtwork,
        cover_url: selectedArtwork?.cover_url ?? null,
        hero_url: selectedArtwork?.hero_url ?? null
      });

      if (selectedArtwork) {
        await api
          .applyGameArtwork(
            entry.source_id,
            entry.game_id,
            customCoverPath ? undefined : selectedArtwork.cover_url,
            customHeroPath ? undefined : selectedArtwork.hero_url
          )
          .catch(() => {});
      }
      if (customCoverPath) {
        await api
          .uploadCustomArtwork(
            entry.source_id,
            entry.game_id,
            "cover",
            customCoverPath
          )
          .catch(() => {});
      }
      if (customHeroPath) {
        await api
          .uploadCustomArtwork(
            entry.source_id,
            entry.game_id,
            "hero",
            customHeroPath
          )
          .catch(() => {});
      }

      await onAdded([entry]);
      onClose();
    } catch (error) {
      setErrorMessage(
        error instanceof Error ? error.message : "Failed to add local game."
      );
    } finally {
      setSubmitting(false);
    }
  };

  const handleChooseBulkRoot = async () => {
    setErrorMessage(null);
    try {
      const picked = await api.pickFolder();
      if (!picked) {
        return;
      }
      setBulkRoot(picked);
      await handleRunBulkScan(picked);
    } catch (error) {
      setErrorMessage(
        error instanceof Error ? error.message : "Failed to open folder picker."
      );
    }
  };

  const handleRunBulkScan = async (pathOverride?: string) => {
    const root = (pathOverride ?? bulkRoot).trim();
    if (!root) {
      return;
    }
    setBulkScanning(true);
    setErrorMessage(null);
    try {
      const result = await api.scanGamesRoot(root);
      setBulkCandidates(result.games);
      const nextSelected: Record<string, boolean> = {};
      const nextExes: Record<string, string> = {};
      for (const item of result.games) {
        nextSelected[item.suggested_game_id] = true;
        nextExes[item.suggested_game_id] = item.executables[0] ?? "";
      }
      setBulkSelected(nextSelected);
      setBulkExecutables(nextExes);
    } catch (error) {
      setErrorMessage(
        error instanceof Error ? error.message : "Bulk folder scan failed."
      );
    } finally {
      setBulkScanning(false);
    }
  };

  const selectedBulkList = bulkCandidates.filter(
    (item) => bulkSelected[item.suggested_game_id]
  );

  const handleAddBulkSelected = async () => {
    if (selectedBulkList.length === 0) {
      return;
    }
    setSubmitting(true);
    setErrorMessage(null);
    const created: CatalogEntryView[] = [];
    try {
      for (let i = 0; i < selectedBulkList.length; i += 1) {
        const candidate = selectedBulkList[i];
        setBulkProgress({
          done: i,
          total: selectedBulkList.length,
          currentTitle: candidate.suggested_title
        });
        const entry = await api.addLocalGame({
          folder_path: candidate.folder_path,
          title: candidate.suggested_title,
          game_id: candidate.suggested_game_id,
          version: "1.0.0",
          executable:
            bulkExecutables[candidate.suggested_game_id] ??
            candidate.executables[0] ??
            "",
          genres: ["Local"],
          summary: "",
          auto_fetch_artwork: true
        });
        created.push(entry);
      }
      setBulkProgress({
        done: selectedBulkList.length,
        total: selectedBulkList.length,
        currentTitle: "Completed"
      });
      await onAdded(created);
      onClose();
    } catch (error) {
      setErrorMessage(
        error instanceof Error ? error.message : "Bulk import failed."
      );
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="ps-modal-backdrop" onClick={onClose}>
      <div
        className="ps-modal"
        onClick={(event) => event.stopPropagation()}
        role="dialog"
        aria-modal="true"
        aria-label="Add or Scan Local Games"
      >
        <div className="ps-modal-header">
          <div>
            <h2 className="ps-modal-title">Add Local Games</h2>
            <div className="ps-modal-subtitle">
              Add a single game with artwork or scan an entire Games folder.
            </div>
          </div>
          <button
            type="button"
            className="ps-icon-btn"
            onClick={onClose}
            aria-label="Close Add Game modal"
          >
            <X size={17} />
          </button>
        </div>

        <div className="ps-tabs-bar">
          <button
            type="button"
            className={`ps-tab-btn ${tab === "single" ? "active" : ""}`}
            onClick={() => setTab("single")}
          >
            <Plus size={14} />
            <span>Single Game</span>
          </button>
          <button
            type="button"
            className={`ps-tab-btn ${tab === "bulk" ? "active" : ""}`}
            onClick={() => setTab("bulk")}
          >
            <Layers size={14} />
            <span>Scan Folder</span>
          </button>
        </div>

        {tab === "single" ? (
          <form
            onSubmit={handleSubmitSingle}
            style={{ display: "flex", flexDirection: "column", minHeight: 0, flex: 1 }}
          >
            <div className="ps-modal-body" style={{ display: "flex", flexDirection: "column", gap: 16 }}>
              <div className="ps-field">
                <label className="ps-label">Game Folder</label>
                <div style={{ display: "flex", gap: 8 }}>
                  <input
                    className="ps-input ps-mono"
                    value={folderPath}
                    onChange={(event) => setFolderPath(event.target.value)}
                    placeholder="E:/Games/Hollywood Animal"
                  />
                  <button
                    type="button"
                    className="ps-btn"
                    onClick={handleChooseSingleFolder}
                    disabled={scanning}
                  >
                    <FolderOpen size={15} />
                    <span>{scanning ? "Scanning..." : "Choose Folder"}</span>
                  </button>
                  {folderPath.trim() && (
                    <button
                      type="button"
                      className="ps-btn ps-btn-ghost"
                      onClick={() => runScanSingle(folderPath)}
                      disabled={scanning}
                    >
                      Scan
                    </button>
                  )}
                </div>
                {scanResult && (
                  <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 4 }}>
                    Detected {scanResult.file_count} files, {formatBytes(scanResult.total_size_bytes)}, {scanResult.platform}
                  </div>
                )}
              </div>

              <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 12 }}>
                <div className="ps-field">
                  <label className="ps-label">Title</label>
                  <input
                    className="ps-input"
                    value={title}
                    onChange={(event) => {
                      setTitle(event.target.value);
                      if (!artworkQueryTouched) {
                        setArtworkQuery(event.target.value);
                      }
                    }}
                    placeholder="Hollywood Animal"
                  />
                </div>
                <div className="ps-field">
                  <label className="ps-label">Game ID</label>
                  <input
                    className="ps-input ps-mono"
                    value={gameId}
                    onChange={(event) => setGameId(event.target.value)}
                    placeholder="hollywood-animal"
                  />
                </div>
              </div>

              <div style={{ display: "grid", gridTemplateColumns: "1.4fr 0.7fr 1fr", gap: 12 }}>
                <div className="ps-field">
                  <label className="ps-label">Executable</label>
                  {scanResult && scanResult.executables.length > 0 ? (
                    <select
                      className="ps-select ps-mono"
                      value={executable}
                      onChange={(event) => setExecutable(event.target.value)}
                    >
                      {scanResult.executables.map((exe) => (
                        <option key={exe} value={exe}>
                          {exe}
                        </option>
                      ))}
                    </select>
                  ) : (
                    <input
                      className="ps-input ps-mono"
                      value={executable}
                      onChange={(event) => setExecutable(event.target.value)}
                      placeholder="Game.exe"
                    />
                  )}
                </div>
                <div className="ps-field">
                  <label className="ps-label">Version</label>
                  <input
                    className="ps-input"
                    value={version}
                    onChange={(event) => setVersion(event.target.value)}
                    placeholder="1.0.0"
                  />
                </div>
                <div className="ps-field">
                  <label className="ps-label">Genres (comma separated)</label>
                  <input
                    className="ps-input"
                    value={genresText}
                    onChange={(event) => setGenresText(event.target.value)}
                    placeholder="Strategy, Simulation"
                  />
                </div>
              </div>

              <div className="ps-field">
                <label className="ps-label">Summary</label>
                <textarea
                  className="ps-textarea"
                  style={{ minHeight: 68 }}
                  value={summary}
                  onChange={(event) => setSummary(event.target.value)}
                  placeholder="Optional short description for friends browsing your catalog"
                />
              </div>

              <div className="ps-surface-block" style={{ display: "flex", flexDirection: "column", gap: 12 }}>
                <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", flexWrap: "wrap", gap: 8 }}>
                  <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                    <Sparkles size={15} />
                    <span style={{ fontWeight: 500, fontSize: 14.5 }}>Artwork</span>
                  </div>
                  <label style={{ display: "inline-flex", alignItems: "center", gap: 8, fontSize: 12.5, color: "var(--ps-text-secondary)", cursor: "pointer" }}>
                    <input
                      type="checkbox"
                      checked={autoFetchArtwork}
                      onChange={(event) => setAutoFetchArtwork(event.target.checked)}
                    />
                    <span>Auto-fetch artwork on add</span>
                  </label>
                </div>

                <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
                  <input
                    className="ps-input"
                    style={{ flex: 1, minWidth: 200 }}
                    value={artworkQuery}
                    onChange={(event) => {
                      setArtworkQuery(event.target.value);
                      setArtworkQueryTouched(true);
                    }}
                    onKeyDown={(event) => {
                      if (event.key === "Enter") {
                        event.preventDefault();
                        handleSearchArtwork();
                      }
                    }}
                    placeholder="Search Steam Store or SteamGridDB..."
                  />
                  <button
                    type="button"
                    className="ps-btn"
                    disabled={searchingArtwork}
                    onClick={handleSearchArtwork}
                  >
                    <Search size={14} />
                    <span>{searchingArtwork ? "Searching..." : "Search"}</span>
                  </button>
                  <button
                    type="button"
                    className="ps-btn"
                    onClick={() => handlePickCustomArtwork("cover")}
                  >
                    <Upload size={14} />
                    <span>Cover Image</span>
                  </button>
                  <button
                    type="button"
                    className="ps-btn"
                    onClick={() => handlePickCustomArtwork("hero")}
                  >
                    <ImagePlus size={14} />
                    <span>Hero Image</span>
                  </button>
                </div>

                {(customCoverPath || customHeroPath) && (
                  <div style={{ display: "flex", gap: 12, flexWrap: "wrap", fontSize: 12.5, color: "var(--ps-text-secondary)" }}>
                    {customCoverPath && (
                      <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                        <span>Cover: {customCoverPath.split(/[\\/]/).pop()}</span>
                        <button
                          type="button"
                          className="ps-source-chip-action"
                          onClick={() => setCustomCoverPath(null)}
                          aria-label="Clear custom cover"
                        >
                          <X size={12} />
                        </button>
                      </span>
                    )}
                    {customHeroPath && (
                      <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                        <span>Hero: {customHeroPath.split(/[\\/]/).pop()}</span>
                        <button
                          type="button"
                          className="ps-source-chip-action"
                          onClick={() => setCustomHeroPath(null)}
                          aria-label="Clear custom hero"
                        >
                          <X size={12} />
                        </button>
                      </span>
                    )}
                  </div>
                )}

                {artworkCandidates.length > 0 && (
                  <div className="ps-artwork-grid">
                    {artworkCandidates.map((candidate) => {
                      const active = selectedArtwork?.id === candidate.id;
                      const gradient = getCoverGradient(candidate.title);
                      return (
                        <button
                          key={candidate.id}
                          type="button"
                          className={`ps-artwork-option ${active ? "selected" : ""}`}
                          onClick={() => setSelectedArtwork(candidate)}
                        >
                          <SafeImage
                            src={candidate.cover_url}
                            alt={candidate.title}
                            style={{ width: "100%", height: 150, objectFit: "cover", display: "block" }}
                            fallback={
                              <div
                                className="ps-tile-monogram"
                                style={{ height: 150, background: gradient.background }}
                              >
                                {gradient.monogram}
                              </div>
                            }
                          />
                          <div style={{ padding: "8px 10px" }}>
                            <div style={{ fontSize: 12, fontWeight: 500, color: "#ffffff" }}>
                              {candidate.provider}
                            </div>
                            <div style={{ fontSize: 11, color: "var(--ps-text-muted)" }}>
                              {candidate.source_label}
                            </div>
                          </div>
                        </button>
                      );
                    })}
                  </div>
                )}
              </div>

              {errorMessage && <div className="ps-alert-danger">{errorMessage}</div>}
            </div>

            <div className="ps-modal-footer">
              <button type="button" className="ps-btn ps-btn-ghost" onClick={onClose}>
                Cancel
              </button>
              <button
                type="submit"
                className="ps-btn ps-btn-primary"
                disabled={submitting}
              >
                <Plus size={15} />
                <span>{submitting ? "Adding..." : "Add and Share"}</span>
              </button>
            </div>
          </form>
        ) : (
          <div style={{ display: "flex", flexDirection: "column", minHeight: 0, flex: 1 }}>
            <div className="ps-modal-body" style={{ display: "flex", flexDirection: "column", gap: 16 }}>
              <div className="ps-field">
                <label className="ps-label">Games Root Directory</label>
                <div style={{ display: "flex", gap: 8 }}>
                  <input
                    className="ps-input ps-mono"
                    value={bulkRoot}
                    onChange={(event) => setBulkRoot(event.target.value)}
                    placeholder="E:/Games"
                  />
                  <button
                    type="button"
                    className="ps-btn"
                    onClick={handleChooseBulkRoot}
                    disabled={bulkScanning}
                  >
                    <FolderSearch size={15} />
                    <span>{bulkScanning ? "Scanning..." : "Choose Folder"}</span>
                  </button>
                  {bulkRoot.trim() && (
                    <button
                      type="button"
                      className="ps-btn ps-btn-ghost"
                      onClick={() => handleRunBulkScan()}
                      disabled={bulkScanning}
                    >
                      Scan
                    </button>
                  )}
                </div>
              </div>

              {bulkCandidates.length > 0 && (
                <>
                  <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
                    <span className="ps-label">
                      Found {bulkCandidates.length} games ({selectedBulkList.length} selected)
                    </span>
                    <div style={{ display: "flex", gap: 8 }}>
                      <button
                        type="button"
                        className="ps-btn ps-btn-ghost ps-btn-sm"
                        onClick={() => {
                          const next: Record<string, boolean> = {};
                          for (const c of bulkCandidates) {
                            next[c.suggested_game_id] = true;
                          }
                          setBulkSelected(next);
                        }}
                      >
                        Select All
                      </button>
                      <button
                        type="button"
                        className="ps-btn ps-btn-ghost ps-btn-sm"
                        onClick={() => setBulkSelected({})}
                      >
                        Clear
                      </button>
                    </div>
                  </div>

                  <div className="ps-row-list">
                    {bulkCandidates.map((item) => {
                      const checked = Boolean(bulkSelected[item.suggested_game_id]);
                      return (
                        <div
                          key={item.suggested_game_id}
                          className="ps-row-item"
                          style={{
                            display: "grid",
                            gridTemplateColumns: "auto 1.3fr 1.1fr auto",
                            alignItems: "center",
                            gap: 12
                          }}
                        >
                          <input
                            type="checkbox"
                            checked={checked}
                            onChange={(event) =>
                              setBulkSelected((prev) => ({
                                ...prev,
                                [item.suggested_game_id]: event.target.checked
                              }))
                            }
                          />
                          <div style={{ minWidth: 0 }}>
                            <div style={{ fontWeight: 500, fontSize: 14.5 }}>
                              {item.suggested_title}
                            </div>
                            <div className="ps-mono" style={{ fontSize: 11.5, color: "var(--ps-text-muted)", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                              {item.folder_path}
                            </div>
                          </div>
                          {item.executables.length > 0 ? (
                            <select
                              className="ps-select ps-mono"
                              style={{ padding: "6px 10px", fontSize: 12 }}
                              value={bulkExecutables[item.suggested_game_id] ?? item.executables[0]}
                              onChange={(event) =>
                                setBulkExecutables((prev) => ({
                                  ...prev,
                                  [item.suggested_game_id]: event.target.value
                                }))
                              }
                            >
                              {item.executables.map((exe) => (
                                <option key={exe} value={exe}>
                                  {exe}
                                </option>
                              ))}
                            </select>
                          ) : (
                            <span style={{ fontSize: 12, color: "var(--ps-text-muted)" }}>
                              No executable found
                            </span>
                          )}
                          <span style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", textAlign: "right" }}>
                            {formatBytes(item.total_size_bytes)}
                          </span>
                        </div>
                      );
                    })}
                  </div>
                </>
              )}

              {bulkProgress && (
                <div className="ps-surface-block" style={{ display: "flex", flexDirection: "column", gap: 8 }}>
                  <div style={{ display: "flex", justifyContent: "space-between", fontSize: 13 }}>
                    <span>Adding {bulkProgress.currentTitle}</span>
                    <span>
                      {bulkProgress.done} / {bulkProgress.total}
                    </span>
                  </div>
                  <div className="ps-progress-track">
                    <div
                      className="ps-progress-fill"
                      style={{
                        width: `${Math.round(
                          (bulkProgress.done / Math.max(1, bulkProgress.total)) * 100
                        )}%`
                      }}
                    />
                  </div>
                </div>
              )}

              {errorMessage && <div className="ps-alert-danger">{errorMessage}</div>}
            </div>

            <div className="ps-modal-footer">
              <button type="button" className="ps-btn ps-btn-ghost" onClick={onClose}>
                Cancel
              </button>
              <button
                type="button"
                className="ps-btn ps-btn-primary"
                disabled={submitting || selectedBulkList.length === 0}
                onClick={handleAddBulkSelected}
              >
                <Check size={15} />
                <span>
                  {submitting
                    ? "Importing..."
                    : `Import ${selectedBulkList.length} Selected`}
                </span>
              </button>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
