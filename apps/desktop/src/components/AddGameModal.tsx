import { useCallback, useEffect, useMemo, useState } from "react";
import {
  Check,
  FolderOpen,
  FolderSearch,
  HardDrive,
  ImagePlus,
  Layers,
  Plus,
  RefreshCw,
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
  DiscoveredPcGameView,
  FolderScanResult
} from "../types/opendepot";
import { formatBytes, getCoverGradient } from "../utils/format";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import { SafeImage } from "./SafeImage";

export type AddGameModalTab = "single" | "bulk" | "autodiscover";

type LauncherBadgeKey = "Steam" | "Epic" | "GOG" | "Heroic" | "Lutris" | "Local";

const LAUNCHER_ORDER: readonly LauncherBadgeKey[] = [
  "Steam",
  "Epic",
  "GOG",
  "Heroic",
  "Lutris",
  "Local"
];

function resolveLauncherSource(item: DiscoveredPcGameView): LauncherBadgeKey {
  const raw = (item.launcher_source || item.launcher_hint || "").trim().toLowerCase();
  if (raw.includes("steam")) {
    return "Steam";
  }
  if (raw.includes("epic")) {
    return "Epic";
  }
  if (raw.includes("gog")) {
    return "GOG";
  }
  if (raw.includes("heroic")) {
    return "Heroic";
  }
  if (raw.includes("lutris")) {
    return "Lutris";
  }
  return "Local";
}

interface AddGameModalProps {
  open: boolean;
  initialTab?: AddGameModalTab;
  lang?: ResolvedUiLanguage;
  onClose: () => void;
  onAdded: (entries: CatalogEntryView[]) => Promise<void>;
}

function slugifyGameId(title: string, fallbackIndex: number): string {
  const slug = title
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 64)
    .replace(/-+$/, "");
  return slug || `local-game-${fallbackIndex + 1}`;
}

export function AddGameModal({
  open,
  initialTab = "single",
  lang = "en",
  onClose,
  onAdded
}: AddGameModalProps) {
  const t = createTranslator(lang);
  const [tab, setTab] = useState<AddGameModalTab>(initialTab);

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

  const [autoScanning, setAutoScanning] = useState(false);
  const [autoHasRun, setAutoHasRun] = useState(false);
  const [autoCandidates, setAutoCandidates] = useState<DiscoveredPcGameView[]>([]);
  const [autoSelected, setAutoSelected] = useState<Record<string, boolean>>({});
  const [autoLauncherFilter, setAutoLauncherFilter] = useState<
    "All" | LauncherBadgeKey
  >("All");
  const [autoProgress, setAutoProgress] = useState<{
    done: number;
    total: number;
    currentTitle: string;
  } | null>(null);

  const [submitting, setSubmitting] = useState(false);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);

  const runAutoDiscover = useCallback(async () => {
    setAutoScanning(true);
    setErrorMessage(null);
    try {
      const discovered = await api.autoDiscoverPcGameFolders();
      setAutoCandidates(discovered);
      setAutoLauncherFilter("All");
      const nextSelected: Record<string, boolean> = {};
      for (const item of discovered) {
        nextSelected[item.folder_path] = true;
      }
      setAutoSelected(nextSelected);
      setAutoHasRun(true);
    } catch (error) {
      setErrorMessage(
        error instanceof Error ? error.message : "Auto-detect scan failed."
      );
      setAutoHasRun(true);
    } finally {
      setAutoScanning(false);
    }
  }, []);

  useEffect(() => {
    if (open) {
      setTab(initialTab);
      if (initialTab === "autodiscover") {
        runAutoDiscover().catch(() => {});
      }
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
      setAutoScanning(false);
      setAutoHasRun(false);
      setAutoCandidates([]);
      setAutoSelected({});
      setAutoLauncherFilter("All");
      setAutoProgress(null);
      setErrorMessage(null);
    }
  }, [open, initialTab, runAutoDiscover]);

  const launcherCounts = useMemo(() => {
    const map = new Map<LauncherBadgeKey, number>();
    for (const item of autoCandidates) {
      const source = resolveLauncherSource(item);
      map.set(source, (map.get(source) ?? 0) + 1);
    }
    return LAUNCHER_ORDER.filter((key) => (map.get(key) ?? 0) > 0).map((key) => ({
      source: key,
      count: map.get(key) ?? 0
    }));
  }, [autoCandidates]);

  const visibleAutoCandidates = useMemo(() => {
    if (autoLauncherFilter === "All") {
      return autoCandidates;
    }
    return autoCandidates.filter(
      (item) => resolveLauncherSource(item) === autoLauncherFilter
    );
  }, [autoCandidates, autoLauncherFilter]);

  const localizedLauncherLabel = (source: LauncherBadgeKey): string =>
    source === "Local" ? t("launcher.local") : source;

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
        currentTitle: t("downloads.state.completed")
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

  const selectedAutoList = autoCandidates.filter(
    (item) => autoSelected[item.folder_path]
  );

  const handleAddAutoSelected = async () => {
    if (selectedAutoList.length === 0) {
      return;
    }
    setSubmitting(true);
    setErrorMessage(null);
    const created: CatalogEntryView[] = [];
    const usedIds = new Set<string>();
    try {
      for (let i = 0; i < selectedAutoList.length; i += 1) {
        const candidate = selectedAutoList[i];
        setAutoProgress({
          done: i,
          total: selectedAutoList.length,
          currentTitle: candidate.title
        });
        const baseId = slugifyGameId(candidate.title, i);
        let uniqueId = baseId;
        let suffix = 2;
        while (usedIds.has(uniqueId)) {
          uniqueId = `${baseId}-${suffix}`;
          suffix += 1;
        }
        usedIds.add(uniqueId);
        const entry = await api.addLocalGame({
          folder_path: candidate.folder_path,
          title: candidate.title,
          game_id: uniqueId,
          version: "1.0.0",
          executable: candidate.executable,
          genres: [resolveLauncherSource(candidate)],
          summary: "",
          auto_fetch_artwork: true,
          steam_app_id: candidate.steam_app_id ?? undefined,
          playtime_seconds: candidate.playtime_seconds ?? undefined
        });
        created.push(entry);
      }
      setAutoProgress({
        done: selectedAutoList.length,
        total: selectedAutoList.length,
        currentTitle: t("downloads.state.completed")
      });
      await onAdded(created);
      onClose();
    } catch (error) {
      setErrorMessage(
        error instanceof Error ? error.message : "Failed to import detected games."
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
        aria-label={t("addGame.title")}
      >
        <div className="ps-modal-header">
          <div>
            <h2 className="ps-modal-title">{t("addGame.title")}</h2>
            <div className="ps-modal-subtitle">{t("addGame.subtitle")}</div>
          </div>
          <button
            type="button"
            className="ps-icon-btn"
            onClick={onClose}
            aria-label={t("common.close")}
          >
            <X size={17} />
          </button>
        </div>

        <div className="ps-tabs-bar">
          <button
            type="button"
            className={`ps-tab-btn ${tab === "autodiscover" ? "active" : ""}`}
            onClick={() => {
              setTab("autodiscover");
              if (!autoHasRun && !autoScanning) {
                runAutoDiscover().catch(() => {});
              }
            }}
          >
            <HardDrive size={14} />
            <span>{t("addGame.tabAuto")}</span>
          </button>
          <button
            type="button"
            className={`ps-tab-btn ${tab === "single" ? "active" : ""}`}
            onClick={() => setTab("single")}
          >
            <Plus size={14} />
            <span>{t("addGame.tabSingle")}</span>
          </button>
          <button
            type="button"
            className={`ps-tab-btn ${tab === "bulk" ? "active" : ""}`}
            onClick={() => setTab("bulk")}
          >
            <Layers size={14} />
            <span>{t("addGame.tabBulk")}</span>
          </button>
        </div>

        {tab === "single" ? (
          <form
            onSubmit={handleSubmitSingle}
            style={{ display: "flex", flexDirection: "column", minHeight: 0, flex: 1 }}
          >
            <div className="ps-modal-body" style={{ display: "flex", flexDirection: "column", gap: 16 }}>
              <div className="ps-field">
                <label className="ps-label">{t("addGame.gameFolder")}</label>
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
                    <span>
                      {scanning ? t("common.scanning") : t("addGame.chooseFolder")}
                    </span>
                  </button>
                  {folderPath.trim() && (
                    <button
                      type="button"
                      className="ps-btn ps-btn-ghost"
                      onClick={() => runScanSingle(folderPath)}
                      disabled={scanning}
                    >
                      {t("common.scan")}
                    </button>
                  )}
                </div>
                {scanResult && (
                  <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 4 }}>
                    {t("addGame.detected")} {scanResult.file_count} {t("addGame.filesWord")},{" "}
                    {formatBytes(scanResult.total_size_bytes)}, {scanResult.platform}
                  </div>
                )}
              </div>

              <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 12 }}>
                <div className="ps-field">
                  <label className="ps-label">{t("addGame.titleLabel")}</label>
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
                  <label className="ps-label">{t("addGame.gameIdLabel")}</label>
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
                  <label className="ps-label">{t("addGame.executableLabel")}</label>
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
                  <label className="ps-label">{t("addGame.versionLabel")}</label>
                  <input
                    className="ps-input"
                    value={version}
                    onChange={(event) => setVersion(event.target.value)}
                    placeholder="1.0.0"
                  />
                </div>
                <div className="ps-field">
                  <label className="ps-label">{t("addGame.genresLabel")}</label>
                  <input
                    className="ps-input"
                    value={genresText}
                    onChange={(event) => setGenresText(event.target.value)}
                    placeholder="Strategy, Simulation"
                  />
                </div>
              </div>

              <div className="ps-field">
                <label className="ps-label">{t("addGame.summaryLabel")}</label>
                <textarea
                  className="ps-textarea"
                  style={{ minHeight: 68 }}
                  value={summary}
                  onChange={(event) => setSummary(event.target.value)}
                  placeholder={t("addGame.summaryPlaceholder")}
                />
              </div>

              <div className="ps-surface-block" style={{ display: "flex", flexDirection: "column", gap: 12 }}>
                <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", flexWrap: "wrap", gap: 8 }}>
                  <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                    <Sparkles size={15} />
                    <span style={{ fontWeight: 500, fontSize: 14.5 }}>
                      {t("addGame.artworkTitle")}
                    </span>
                  </div>
                  <label style={{ display: "inline-flex", alignItems: "center", gap: 8, fontSize: 12.5, color: "var(--ps-text-secondary)", cursor: "pointer" }}>
                    <input
                      type="checkbox"
                      checked={autoFetchArtwork}
                      onChange={(event) => setAutoFetchArtwork(event.target.checked)}
                    />
                    <span>{t("addGame.autoFetchArtwork")}</span>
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
                    placeholder={t("addGame.artworkSearchPlaceholder")}
                  />
                  <button
                    type="button"
                    className="ps-btn"
                    disabled={searchingArtwork}
                    onClick={handleSearchArtwork}
                  >
                    <Search size={14} />
                    <span>
                      {searchingArtwork ? t("common.searching") : t("common.search")}
                    </span>
                  </button>
                  <button
                    type="button"
                    className="ps-btn"
                    onClick={() => handlePickCustomArtwork("cover")}
                  >
                    <Upload size={14} />
                    <span>{t("addGame.coverImage")}</span>
                  </button>
                  <button
                    type="button"
                    className="ps-btn"
                    onClick={() => handlePickCustomArtwork("hero")}
                  >
                    <ImagePlus size={14} />
                    <span>{t("addGame.heroImage")}</span>
                  </button>
                </div>

                {(customCoverPath || customHeroPath) && (
                  <div style={{ display: "flex", gap: 12, flexWrap: "wrap", fontSize: 12.5, color: "var(--ps-text-secondary)" }}>
                    {customCoverPath && (
                      <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                        <span>
                          {t("addGame.coverPrefix")}: {customCoverPath.split(/[\\/]/).pop()}
                        </span>
                        <button
                          type="button"
                          className="ps-source-chip-action"
                          onClick={() => setCustomCoverPath(null)}
                          aria-label={t("common.clear")}
                        >
                          <X size={12} />
                        </button>
                      </span>
                    )}
                    {customHeroPath && (
                      <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
                        <span>
                          {t("addGame.heroPrefix")}: {customHeroPath.split(/[\\/]/).pop()}
                        </span>
                        <button
                          type="button"
                          className="ps-source-chip-action"
                          onClick={() => setCustomHeroPath(null)}
                          aria-label={t("common.clear")}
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
                {t("common.cancel")}
              </button>
              <button
                type="submit"
                className="ps-btn ps-btn-primary"
                disabled={submitting}
              >
                <Plus size={15} />
                <span>{submitting ? t("addGame.adding") : t("addGame.addAndShare")}</span>
              </button>
            </div>
          </form>
        ) : tab === "bulk" ? (
          <div style={{ display: "flex", flexDirection: "column", minHeight: 0, flex: 1 }}>
            <div className="ps-modal-body" style={{ display: "flex", flexDirection: "column", gap: 16 }}>
              <div className="ps-field">
                <label className="ps-label">{t("addGame.rootDirectory")}</label>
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
                    <span>
                      {bulkScanning ? t("common.scanning") : t("addGame.chooseFolder")}
                    </span>
                  </button>
                  {bulkRoot.trim() && (
                    <button
                      type="button"
                      className="ps-btn ps-btn-ghost"
                      onClick={() => handleRunBulkScan()}
                      disabled={bulkScanning}
                    >
                      {t("common.scan")}
                    </button>
                  )}
                </div>
              </div>

              {bulkCandidates.length > 0 && (
                <>
                  <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
                    <span className="ps-label">
                      {t("addGame.found")} {bulkCandidates.length} {t("common.games")} (
                      {selectedBulkList.length} {t("addGame.selectedWord")})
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
                        {t("common.selectAll")}
                      </button>
                      <button
                        type="button"
                        className="ps-btn ps-btn-ghost ps-btn-sm"
                        onClick={() => setBulkSelected({})}
                      >
                        {t("common.clear")}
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
                              {t("addGame.noExecutable")}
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
                    <span>
                      {t("addGame.addingProgress")} {bulkProgress.currentTitle}
                    </span>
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
                {t("common.cancel")}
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
                    ? t("common.importing")
                    : `${t("addGame.importSelected")} (${selectedBulkList.length})`}
                </span>
              </button>
            </div>
          </div>
        ) : (
          <div style={{ display: "flex", flexDirection: "column", minHeight: 0, flex: 1 }}>
            <div className="ps-modal-body" style={{ display: "flex", flexDirection: "column", gap: 16 }}>
              <div
                className="ps-surface-block"
                style={{
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "space-between",
                  gap: 14,
                  flexWrap: "wrap"
                }}
              >
                <div style={{ minWidth: 0, flex: 1 }}>
                  <div style={{ fontSize: 15, fontWeight: 500 }}>{t("addGame.tabAuto")}</div>
                  <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 3 }}>
                    {t("addGame.autoDetectDesc")}
                  </div>
                </div>
                <button
                  type="button"
                  className="ps-btn ps-btn-primary ps-btn-sm"
                  disabled={autoScanning || submitting}
                  onClick={() => {
                    runAutoDiscover().catch(() => {});
                  }}
                >
                  <RefreshCw size={14} />
                  <span>
                    {autoScanning
                      ? t("common.scanning")
                      : autoHasRun
                      ? t("addGame.rescan")
                      : t("addGame.scanPcDrives")}
                  </span>
                </button>
              </div>

              {autoScanning ? (
                <div style={{ padding: "36px 0", textAlign: "center", fontSize: 13.5, color: "var(--ps-text-secondary)" }}>
                  {t("addGame.autoDetectScanning")}
                </div>
              ) : autoCandidates.length === 0 && autoHasRun ? (
                <div style={{ padding: "36px 0", textAlign: "center", fontSize: 13.5, color: "var(--ps-text-secondary)" }}>
                  {t("addGame.autoDetectEmpty")}
                </div>
              ) : autoCandidates.length > 0 ? (
                <>
                  {launcherCounts.length > 1 && (
                    <div
                      className="ps-launcher-filter-strip"
                      role="tablist"
                      aria-label={t("addGame.tabAuto")}
                    >
                      <button
                        type="button"
                        role="tab"
                        aria-selected={autoLauncherFilter === "All"}
                        className={`ps-store-filter-pill ${autoLauncherFilter === "All" ? "active" : ""}`}
                        onClick={() => setAutoLauncherFilter("All")}
                      >
                        {t("launcher.all")} ({autoCandidates.length})
                      </button>
                      {launcherCounts.map((entry) => (
                        <button
                          key={entry.source}
                          type="button"
                          role="tab"
                          aria-selected={autoLauncherFilter === entry.source}
                          className={`ps-store-filter-pill ${autoLauncherFilter === entry.source ? "active" : ""}`}
                          onClick={() => setAutoLauncherFilter(entry.source)}
                        >
                          {localizedLauncherLabel(entry.source)} ({entry.count})
                        </button>
                      ))}
                    </div>
                  )}

                  <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
                    <span className="ps-label">
                      {t("addGame.found")} {visibleAutoCandidates.length} {t("common.games")} (
                      {selectedAutoList.length} {t("addGame.selectedWord")})
                    </span>
                    <div style={{ display: "flex", gap: 8 }}>
                      <button
                        type="button"
                        className="ps-btn ps-btn-ghost ps-btn-sm"
                        onClick={() => {
                          setAutoSelected((prev) => {
                            const next = { ...prev };
                            for (const c of visibleAutoCandidates) {
                              next[c.folder_path] = true;
                            }
                            return next;
                          });
                        }}
                      >
                        {t("common.selectAll")}
                      </button>
                      <button
                        type="button"
                        className="ps-btn ps-btn-ghost ps-btn-sm"
                        onClick={() => {
                          if (autoLauncherFilter === "All") {
                            setAutoSelected({});
                          } else {
                            setAutoSelected((prev) => {
                              const next = { ...prev };
                              for (const c of visibleAutoCandidates) {
                                delete next[c.folder_path];
                              }
                              return next;
                            });
                          }
                        }}
                      >
                        {t("common.clear")}
                      </button>
                    </div>
                  </div>

                  <div className="ps-row-list">
                    {visibleAutoCandidates.map((item) => {
                      const checked = Boolean(autoSelected[item.folder_path]);
                      const launcherSource = resolveLauncherSource(item);
                      return (
                        <label
                          key={item.folder_path}
                          className="ps-row-item"
                          style={{
                            display: "grid",
                            gridTemplateColumns: "auto 1fr auto",
                            alignItems: "center",
                            gap: 12,
                            cursor: "pointer"
                          }}
                        >
                          <input
                            type="checkbox"
                            checked={checked}
                            onChange={(event) =>
                              setAutoSelected((prev) => ({
                                ...prev,
                                [item.folder_path]: event.target.checked
                              }))
                            }
                          />
                          <div style={{ minWidth: 0 }}>
                            <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                              <span style={{ fontWeight: 500, fontSize: 14.5 }}>
                                {item.title}
                              </span>
                              <span className="ps-launcher-badge">
                                {localizedLauncherLabel(launcherSource)}
                              </span>
                              {typeof item.steam_app_id === "number" && item.steam_app_id > 0 && (
                                <span className="ps-source-kind-tag ps-mono">
                                  {t("addGame.steamAppId")} {item.steam_app_id}
                                </span>
                              )}
                              {typeof item.playtime_seconds === "number" &&
                                item.playtime_seconds > 0 && (
                                  <span className="ps-source-kind-tag">
                                    {item.playtime_seconds >= 3600
                                      ? `${(item.playtime_seconds / 3600)
                                          .toFixed(1)
                                          .replace(/\.0$/, "")} ${t("addGame.steamPlaytimeHrs")}`
                                      : `${Math.max(
                                          1,
                                          Math.round(item.playtime_seconds / 60)
                                        )} ${t("addGame.steamPlaytimeMin")}`}
                                  </span>
                                )}
                            </div>
                            <div
                              className="ps-mono"
                              style={{
                                fontSize: 11.5,
                                color: "var(--ps-text-muted)",
                                marginTop: 2,
                                overflow: "hidden",
                                textOverflow: "ellipsis",
                                whiteSpace: "nowrap"
                              }}
                            >
                              {item.folder_path}
                            </div>
                            <div
                              className="ps-mono"
                              style={{
                                fontSize: 11.5,
                                color: "var(--ps-text-secondary)",
                                marginTop: 2,
                                overflow: "hidden",
                                textOverflow: "ellipsis",
                                whiteSpace: "nowrap"
                              }}
                            >
                              {item.executable}
                            </div>
                          </div>
                          <span style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", textAlign: "right", whiteSpace: "nowrap" }}>
                            {formatBytes(item.size_bytes)}
                          </span>
                        </label>
                      );
                    })}
                  </div>
                </>
              ) : null}

              {autoProgress && (
                <div className="ps-surface-block" style={{ display: "flex", flexDirection: "column", gap: 8 }}>
                  <div style={{ display: "flex", justifyContent: "space-between", fontSize: 13 }}>
                    <span>
                      {t("addGame.addingProgress")} {autoProgress.currentTitle}
                    </span>
                    <span>
                      {autoProgress.done} / {autoProgress.total}
                    </span>
                  </div>
                  <div className="ps-progress-track">
                    <div
                      className="ps-progress-fill"
                      style={{
                        width: `${Math.round(
                          (autoProgress.done / Math.max(1, autoProgress.total)) * 100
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
                {t("common.cancel")}
              </button>
              <button
                type="button"
                className="ps-btn ps-btn-primary"
                disabled={submitting || selectedAutoList.length === 0}
                onClick={handleAddAutoSelected}
              >
                <Check size={15} />
                <span>
                  {submitting
                    ? t("common.importing")
                    : `${t("addGame.addSelected")} (${selectedAutoList.length})`}
                </span>
              </button>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
