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
  onClose: () => void;
  onAdded: (entries: CatalogEntryView[]) => Promise<void>;
}

type ModalTab = "single" | "bulk";

export function AddGameModal({ open, onClose, onAdded }: AddGameModalProps) {
  const [tab, setTab] = useState<ModalTab>("single");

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
    if (!open) {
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
  }, [open]);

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
            <h2 style={{ margin: 0, fontSize: 21, fontWeight: 800 }}>
              Add and Scan Local Games
            </h2>
            <div style={{ fontSize: 12.5, color: "#8fa3bf", marginTop: 3 }}>
              Add a single game with custom artwork or bulk scan an entire Games drive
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

        <div style={{ padding: "14px 24px 0" }}>
          <div className="ps-tabs-bar">
            <button
              type="button"
              className={`ps-tab-btn ${tab === "single" ? "active" : ""}`}
              onClick={() => setTab("single")}
            >
              <Plus size={15} />
              <span>Single Game</span>
            </button>
            <button
              type="button"
              className={`ps-tab-btn ${tab === "bulk" ? "active" : ""}`}
              onClick={() => setTab("bulk")}
            >
              <Layers size={15} />
              <span>Bulk Scan (E:\Games)</span>
            </button>
          </div>
        </div>

        {tab === "single" ? (
          <form
            onSubmit={handleSubmitSingle}
            style={{ display: "flex", flexDirection: "column", minHeight: 0, flex: 1 }}
          >
            <div
              className="ps-modal-body"
              style={{ display: "flex", flexDirection: "column", gap: 16 }}
            >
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
                    className="ps-btn ps-btn-cyan"
                    onClick={handleChooseSingleFolder}
                    disabled={scanning}
                  >
                    <FolderOpen size={15} />
                    <span>{scanning ? "Scanning..." : "Choose Folder"}</span>
                  </button>
                  {folderPath.trim() && (
                    <button
                      type="button"
                      className="ps-btn"
                      onClick={() => runScanSingle(folderPath)}
                      disabled={scanning}
                    >
                      Scan
                    </button>
                  )}
                </div>
                {scanResult && (
                  <div style={{ fontSize: 12, color: "#a7f3d0", marginTop: 4 }}>
                    Detected {scanResult.file_count} files,{" "}
                    {formatBytes(scanResult.total_size_bytes)},{" "}
                    {scanResult.platform}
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

              <div className="ps-glass-card" style={{ padding: 16, display: "flex", flexDirection: "column", gap: 12 }}>
                <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", flexWrap: "wrap", gap: 8 }}>
                  <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                    <Sparkles size={16} color="#38bdf8" />
                    <span style={{ fontWeight: 700, fontSize: 14.5 }}>
                      3-Mode Artwork Picker
                    </span>
                  </div>
                  <label
                    style={{
                      display: "inline-flex",
                      alignItems: "center",
                      gap: 8,
                      fontSize: 12.5,
                      color: "#cbd5e1",
                      cursor: "pointer"
                    }}
                  >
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
                    className="ps-btn ps-btn-cyan"
                    disabled={searchingArtwork}
                    onClick={handleSearchArtwork}
                  >
                    <Search size={14} />
                    <span>
                      {searchingArtwork ? "Searching..." : "Search Artwork"}
                    </span>
                  </button>
                  <button
                    type="button"
                    className="ps-btn"
                    onClick={() => handlePickCustomArtwork("cover")}
                  >
                    <Upload size={14} />
                    <span>Upload Custom Cover</span>
                  </button>
                  <button
                    type="button"
                    className="ps-btn"
                    onClick={() => handlePickCustomArtwork("hero")}
                  >
                    <ImagePlus size={14} />
                    <span>Upload Custom Hero</span>
                  </button>
                </div>

                {(customCoverPath || customHeroPath) && (
                  <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
                    {customCoverPath && (
                      <span className="ps-pill emerald">
                        <span>Cover: {customCoverPath.split(/[\\/]/).pop()}</span>
                        <button
                          type="button"
                          onClick={() => setCustomCoverPath(null)}
                          aria-label="Clear custom cover"
                          style={{
                            border: "none",
                            background: "transparent",
                            color: "inherit",
                            cursor: "pointer",
                            padding: 0,
                            display: "inline-flex"
                          }}
                        >
                          <X size={12} />
                        </button>
                      </span>
                    )}
                    {customHeroPath && (
                      <span className="ps-pill emerald">
                        <span>Hero: {customHeroPath.split(/[\\/]/).pop()}</span>
                        <button
                          type="button"
                          onClick={() => setCustomHeroPath(null)}
                          aria-label="Clear custom hero"
                          style={{
                            border: "none",
                            background: "transparent",
                            color: "inherit",
                            cursor: "pointer",
                            padding: 0,
                            display: "inline-flex"
                          }}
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
                            style={{ width: "100%", height: 155, objectFit: "cover", display: "block" }}
                            fallback={
                              <div
                                style={{
                                  width: "100%",
                                  height: 155,
                                  background: gradient.background,
                                  display: "grid",
                                  placeItems: "center",
                                  fontSize: 28,
                                  fontWeight: 900,
                                  color: "rgba(255,255,255,0.85)"
                                }}
                              >
                                {gradient.monogram}
                              </div>
                            }
                          />
                          <div style={{ padding: "8px 10px" }}>
                            <div style={{ fontSize: 12, fontWeight: 700, color: "#ffffff" }}>
                              {candidate.provider}
                            </div>
                            <div style={{ fontSize: 11, color: "#8fa3bf" }}>
                              {candidate.source_label}
                            </div>
                          </div>
                        </button>
                      );
                    })}
                  </div>
                )}
              </div>

              {errorMessage && (
                <div className="ps-revoked-alert">{errorMessage}</div>
              )}
            </div>

            <div className="ps-modal-footer">
              <button type="button" className="ps-btn" onClick={onClose}>
                Cancel
              </button>
              <button
                type="submit"
                className="ps-btn ps-btn-primary"
                disabled={submitting}
              >
                <Plus size={16} />
                <span>{submitting ? "Adding..." : "Add and Share Game"}</span>
              </button>
            </div>
          </form>
        ) : (
          <div style={{ display: "flex", flexDirection: "column", minHeight: 0, flex: 1 }}>
            <div
              className="ps-modal-body"
              style={{ display: "flex", flexDirection: "column", gap: 16 }}
            >
              <div className="ps-field">
                <label className="ps-label">Games Root Directory (e.g. E:\Games)</label>
                <div style={{ display: "flex", gap: 8 }}>
                  <input
                    className="ps-input ps-mono"
                    value={bulkRoot}
                    onChange={(event) => setBulkRoot(event.target.value)}
                    placeholder="E:/Games"
                  />
                  <button
                    type="button"
                    className="ps-btn ps-btn-cyan"
                    onClick={handleChooseBulkRoot}
                    disabled={bulkScanning}
                  >
                    <FolderSearch size={15} />
                    <span>{bulkScanning ? "Scanning..." : "Choose Root Folder"}</span>
                  </button>
                  {bulkRoot.trim() && (
                    <button
                      type="button"
                      className="ps-btn"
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
                  <div
                    style={{
                      display: "flex",
                      alignItems: "center",
                      justifyContent: "space-between"
                    }}
                  >
                    <span className="ps-label">
                      Found {bulkCandidates.length} Games ({selectedBulkList.length} selected)
                    </span>
                    <div style={{ display: "flex", gap: 8 }}>
                      <button
                        type="button"
                        className="ps-btn ps-btn-sm"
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
                        className="ps-btn ps-btn-sm"
                        onClick={() => setBulkSelected({})}
                      >
                        Deselect All
                      </button>
                    </div>
                  </div>

                  <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
                    {bulkCandidates.map((item) => {
                      const checked = Boolean(bulkSelected[item.suggested_game_id]);
                      return (
                        <div
                          key={item.suggested_game_id}
                          className="ps-glass-card"
                          style={{
                            padding: 14,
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
                          <div>
                            <div style={{ fontWeight: 700, fontSize: 14.5 }}>
                              {item.suggested_title}
                            </div>
                            <div className="ps-mono" style={{ fontSize: 11.5, color: "#8fa3bf" }}>
                              {item.folder_path}
                            </div>
                          </div>
                          <select
                            className="ps-select ps-mono"
                            style={{ padding: "6px 10px", fontSize: 12 }}
                            value={
                              bulkExecutables[item.suggested_game_id] ??
                              item.executables[0] ??
                              ""
                            }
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
                          <div style={{ fontWeight: 700, fontSize: 13, whiteSpace: "nowrap" }}>
                            {formatBytes(item.total_size_bytes)}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </>
              )}

              {bulkProgress && (
                <div className="ps-glass-card" style={{ padding: 14, display: "flex", flexDirection: "column", gap: 8 }}>
                  <div style={{ display: "flex", justifyContent: "space-between", fontSize: 13 }}>
                    <span>Adding {bulkProgress.currentTitle}...</span>
                    <span>
                      {bulkProgress.done} / {bulkProgress.total}
                    </span>
                  </div>
                  <div className="ps-progress-track">
                    <div
                      className="ps-progress-fill"
                      style={{
                        width: `${Math.round((bulkProgress.done / Math.max(1, bulkProgress.total)) * 100)}%`
                      }}
                    />
                  </div>
                </div>
              )}

              {errorMessage && (
                <div className="ps-revoked-alert">{errorMessage}</div>
              )}
            </div>

            <div className="ps-modal-footer">
              <button type="button" className="ps-btn" onClick={onClose}>
                Cancel
              </button>
              <button
                type="button"
                className="ps-btn ps-btn-primary"
                disabled={submitting || selectedBulkList.length === 0}
                onClick={handleAddBulkSelected}
              >
                <Check size={16} />
                <span>
                  {submitting
                    ? "Importing..."
                    : `Add Selected Games (${selectedBulkList.length})`}
                </span>
              </button>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
