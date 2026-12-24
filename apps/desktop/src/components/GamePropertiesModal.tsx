import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import {
  AlertTriangle,
  Archive,
  ArrowDown,
  ArrowUp,
  Award,
  BookmarkPlus,
  Camera,
  Cast,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  CloudUpload,
  Copy,
  ExternalLink,
  Eye,
  EyeOff,
  FileDiff,
  FileText,
  FolderOpen,
  FolderPlus,
  Image,
  ImagePlus,
  Layers,
  Pin,
  Puzzle,
  RefreshCw,
  RotateCcw,
  Save,
  Search,
  Settings2,
  ShieldCheck,
  Sparkles,
  Star,
  Trash2,
  Upload,
  X
} from "lucide-react";
import * as api from "../api/client";
import type {
  ArtworkCandidate,
  CompatRunnerInfo,
  ExecutableRiskLevel,
  ExecutableSafetyReportView,
  GameProperties,
  GameTrophiesView,
  InstalledGameView,
  InstalledModView,
  ModConflictReportView,
  ModProfileView,
  MoonlightStatusView,
  PlayStatus,
  PropertiesTab,
  SaveBackupDiffView,
  SaveBackupView,
  SaveConflictView,
  SaveDiffStatus,
  ScreenshotView,
  TrophyView
} from "../types/opendepot";
import {
  formatBytes,
  formatCountLabel,
  formatDateTime,
  formatTrophyRarity,
  formatTrophyTier,
  getCoverGradient
} from "../utils/format";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import type { LocalOverlayHandlers } from "./HomeView";
import { SafeImage } from "./SafeImage";

interface GamePropertiesModalProps {
  game: InstalledGameView | null;
  initialTab: PropertiesTab;
  pinnedNotesGameId: string | null;
  pendingSaveConflict?: SaveConflictView | null;
  lang?: ResolvedUiLanguage;
  onRegisterLocalOverlay?: (handlers: LocalOverlayHandlers | null) => void;
  onClose: () => void;
  onUpdated: () => Promise<void>;
  onTogglePinNotes: (game: InstalledGameView, notes: string) => void;
  onNotesSaved?: (gameId: string, notes: string) => void;
  onOpenSaveConflict?: (conflict: SaveConflictView) => void;
  onSaveConflictDetected?: (conflict: SaveConflictView) => void;
  onTriggerTrophyToast: (gameTitle: string, trophy: TrophyView) => void;
  onNotify: (tone: "info" | "success" | "error", message: string) => void;
}

const DEFAULT_RUNNER_OPTIONS: ReadonlyArray<{
  value: string;
  labelKey: "props.runnerNative" | "props.runnerAuto";
}> = [
  { value: "Native", labelKey: "props.runnerNative" },
  { value: "Auto", labelKey: "props.runnerAuto" }
];

const PLAY_STATUS_OPTIONS: ReadonlyArray<{
  value: PlayStatus;
  labelKey:
    | "status.none"
    | "status.playing"
    | "status.backlog"
    | "status.completed"
    | "status.perfect"
    | "status.dropped";
}> = [
  { value: "", labelKey: "status.none" },
  { value: "playing", labelKey: "status.playing" },
  { value: "backlog", labelKey: "status.backlog" },
  { value: "completed", labelKey: "status.completed" },
  { value: "perfect", labelKey: "status.perfect" },
  { value: "dropped", labelKey: "status.dropped" }
];

const RATING_STARS = [1, 2, 3, 4, 5] as const;

interface LaunchPresetDef {
  id: string;
  labelKey:
    | "props.preset.skipIntro"
    | "props.preset.borderless"
    | "props.preset.dx11"
    | "props.preset.dx12"
    | "props.preset.highPriority";
  flags: readonly string[];
}

const LAUNCH_PRESETS: readonly LaunchPresetDef[] = [
  { id: "skip-intro", labelKey: "props.preset.skipIntro", flags: ["-nointro"] },
  {
    id: "borderless",
    labelKey: "props.preset.borderless",
    flags: ["-windowed", "-noborder"]
  },
  { id: "dx11", labelKey: "props.preset.dx11", flags: ["-dx11"] },
  { id: "dx12", labelKey: "props.preset.dx12", flags: ["-dx12"] },
  { id: "high", labelKey: "props.preset.highPriority", flags: ["-high"] }
];

function parseLaunchTokens(raw: string): string[] {
  return raw.trim().split(/\s+/).filter(Boolean);
}

function hasLaunchPreset(raw: string, flags: readonly string[]): boolean {
  const lowerTokens = new Set(
    parseLaunchTokens(raw).map((token) => token.toLowerCase())
  );
  return flags.every((flag) => lowerTokens.has(flag.toLowerCase()));
}

function toggleLaunchPreset(raw: string, flags: readonly string[]): string {
  const tokens = parseLaunchTokens(raw);
  const flagSet = new Set(flags.map((flag) => flag.toLowerCase()));
  if (hasLaunchPreset(raw, flags)) {
    return tokens
      .filter((token) => !flagSet.has(token.toLowerCase()))
      .join(" ");
  }
  const existingLower = new Set(tokens.map((token) => token.toLowerCase()));
  const next = [...tokens];
  for (const flag of flags) {
    if (!existingLower.has(flag.toLowerCase())) {
      next.push(flag);
      existingLower.add(flag.toLowerCase());
    }
  }
  return next.join(" ");
}

function renderInlineMarkdown(text: string): ReactNode[] {
  const tokens = text.split(/(\*\*[^*]+\*\*|`[^`]+`)/g);
  return tokens.map((token, idx) => {
    if (token.startsWith("**") && token.endsWith("**") && token.length > 4) {
      return <strong key={idx}>{token.slice(2, -2)}</strong>;
    }
    if (token.startsWith("`") && token.endsWith("`") && token.length > 2) {
      return (
        <code key={idx} className="ps-md-code">
          {token.slice(1, -1)}
        </code>
      );
    }
    return <span key={idx}>{token}</span>;
  });
}

function renderSafeMarkdown(markdown: string, emptyText: string): ReactNode {
  const trimmed = markdown.trim();
  if (!trimmed) {
    return <div style={{ color: "var(--ps-text-muted)" }}>{emptyText}</div>;
  }
  const lines = trimmed.split(/\r?\n/);
  const blocks: ReactNode[] = [];
  let listItems: ReactNode[] = [];

  const flushList = (key: string) => {
    if (listItems.length > 0) {
      blocks.push(
        <ul key={key} className="ps-md-list">
          {listItems}
        </ul>
      );
      listItems = [];
    }
  };

  lines.forEach((rawLine, index) => {
    const line = rawLine.trimEnd();
    if (!line.trim()) {
      flushList(`list-${index}`);
      return;
    }
    if (line.startsWith("### ")) {
      flushList(`list-${index}`);
      blocks.push(
        <h4 key={`h3-${index}`} className="ps-md-h3">
          {renderInlineMarkdown(line.slice(4))}
        </h4>
      );
      return;
    }
    if (line.startsWith("## ")) {
      flushList(`list-${index}`);
      blocks.push(
        <h3 key={`h2-${index}`} className="ps-md-h2">
          {renderInlineMarkdown(line.slice(3))}
        </h3>
      );
      return;
    }
    if (line.startsWith("# ")) {
      flushList(`list-${index}`);
      blocks.push(
        <h2 key={`h1-${index}`} className="ps-md-h1">
          {renderInlineMarkdown(line.slice(2))}
        </h2>
      );
      return;
    }
    const checkboxMatch = line.match(/^[-*]\s+\[([ xX])\]\s+(.*)$/);
    if (checkboxMatch) {
      const checked = checkboxMatch[1].toLowerCase() === "x";
      listItems.push(
        <li key={`li-${index}`} className="ps-md-check">
          <span className={`ps-md-box ${checked ? "checked" : ""}`}>
            {checked ? "x" : ""}
          </span>
          <span>{renderInlineMarkdown(checkboxMatch[2])}</span>
        </li>
      );
      return;
    }
    if (line.startsWith("- ") || line.startsWith("* ")) {
      listItems.push(
        <li key={`li-${index}`}>{renderInlineMarkdown(line.slice(2))}</li>
      );
      return;
    }
    flushList(`list-${index}`);
    blocks.push(
      <p key={`p-${index}`} className="ps-md-p">
        {renderInlineMarkdown(line)}
      </p>
    );
  });

  flushList("list-end");
  return <div className="ps-md-preview">{blocks}</div>;
}

export function GamePropertiesModal({
  game,
  initialTab,
  pinnedNotesGameId,
  pendingSaveConflict = null,
  lang = "en",
  onRegisterLocalOverlay,
  onClose,
  onUpdated,
  onTogglePinNotes,
  onNotesSaved,
  onOpenSaveConflict,
  onSaveConflictDetected,
  onTriggerTrophyToast,
  onNotify
}: GamePropertiesModalProps) {
  const t = createTranslator(lang);
  const [tab, setTab] = useState<PropertiesTab>(initialTab);
  const [props, setProps] = useState<GameProperties | null>(null);
  const [collectionsInput, setCollectionsInput] = useState("");
  const [loading, setLoading] = useState(false);
  const [saving, setSaving] = useState(false);
  const [rescanningExe, setRescanningExe] = useState(false);

  const [artQuery, setArtQuery] = useState("");
  const [artCandidates, setArtCandidates] = useState<ArtworkCandidate[]>([]);
  const [searchingArt, setSearchingArt] = useState(false);
  const [autoFetchingArt, setAutoFetchingArt] = useState(false);

  const [backups, setBackups] = useState<SaveBackupView[]>([]);
  const [syncingSaves, setSyncingSaves] = useState(false);
  const [restoringBackupId, setRestoringBackupId] = useState<string | null>(null);
  const [expandedDiffBackupId, setExpandedDiffBackupId] = useState<string | null>(
    null
  );
  const [diffByBackupId, setDiffByBackupId] = useState<
    Record<string, SaveBackupDiffView>
  >({});
  const [loadingDiffBackupId, setLoadingDiffBackupId] = useState<string | null>(null);
  const [diffErrorByBackupId, setDiffErrorByBackupId] = useState<
    Record<string, string>
  >({});
  const [detectingSaveFolder, setDetectingSaveFolder] = useState(false);
  const [openingSaveFolder, setOpeningSaveFolder] = useState(false);
  const [saveConflict, setSaveConflict] = useState<SaveConflictView | null>(null);

  const [trophies, setTrophies] = useState<GameTrophiesView | null>(null);
  const [revealedTrophyIds, setRevealedTrophyIds] = useState<
    Record<string, boolean>
  >({});
  const [syncingTrophies, setSyncingTrophies] = useState(false);
  const [screenshots, setScreenshots] = useState<ScreenshotView[]>([]);
  const [lightboxShot, setLightboxShot] = useState<ScreenshotView | null>(null);
  const [installedMods, setInstalledMods] = useState<InstalledModView[]>([]);
  const [conflictReport, setConflictReport] =
    useState<ModConflictReportView | null>(null);
  const [conflictsExpanded, setConflictsExpanded] = useState(false);
  const [modProfiles, setModProfiles] = useState<ModProfileView[]>([]);
  const [profileNameInput, setProfileNameInput] = useState("");
  const [savingProfile, setSavingProfile] = useState(false);
  const [busyProfileId, setBusyProfileId] = useState<string | null>(null);
  const [pendingModPath, setPendingModPath] = useState<string | null>(null);
  const [pendingModName, setPendingModName] = useState("");
  const [pendingModSubdir, setPendingModSubdir] = useState("");
  const [installingMod, setInstallingMod] = useState(false);
  const [busyModId, setBusyModId] = useState<string | null>(null);
  const [compatRunners, setCompatRunners] = useState<CompatRunnerInfo[]>([]);
  const [notesPreview, setNotesPreview] = useState(false);
  const [safetyReport, setSafetyReport] =
    useState<ExecutableSafetyReportView | null>(null);
  const [scanningSafety, setScanningSafety] = useState(false);
  const [shaCopied, setShaCopied] = useState(false);
  const [moonlightStatus, setMoonlightStatus] =
    useState<MoonlightStatusView | null>(null);
  const [streamingMoonlight, setStreamingMoonlight] = useState(false);
  const loadRequestId = useRef(0);

  useEffect(() => {
    setTab(initialTab);
    setRevealedTrophyIds({});
  }, [initialTab, game]);

  useEffect(() => {
    if (!lightboxShot) {
      return;
    }
    onRegisterLocalOverlay?.({
      dismiss: () => setLightboxShot(null)
    });
    const handleLightboxEsc = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        setLightboxShot(null);
      }
    };
    window.addEventListener("keydown", handleLightboxEsc, true);
    return () => {
      window.removeEventListener("keydown", handleLightboxEsc, true);
      onRegisterLocalOverlay?.(null);
    };
  }, [lightboxShot, onRegisterLocalOverlay]);

  const loadAllForGame = useCallback(
    async (target: InstalledGameView) => {
      const reqId = loadRequestId.current + 1;
      loadRequestId.current = reqId;
      setLoading(true);
      try {
        const [
          loadedProps,
          loadedBackups,
          loadedTrophies,
          loadedShots,
          loadedMods,
          loadedModConflicts,
          loadedModProfiles,
          loadedRunners,
          loadedConflicts,
          loadedMoonlight
        ] = await Promise.all([
          api.getGameProperties(target.source_id, target.game_id),
          api.listSaveBackups(target.game_id).catch(() => []),
          api.getGameTrophies(target.source_id, target.game_id).catch(() => null),
          api.listScreenshots(target.game_id).catch(() => []),
          api.listInstalledMods(target.source_id, target.game_id).catch(() => []),
          api.detectModConflicts(target.source_id, target.game_id).catch(() => null),
          api.listModProfiles(target.source_id, target.game_id).catch(() => []),
          api.listCompatRunners().catch(() => []),
          api.listPendingSaveConflicts().catch(() => []),
          api.getMoonlightStatus().catch(() => null)
        ]);
        if (loadRequestId.current !== reqId) {
          return;
        }
        setProps(loadedProps);
        setCollectionsInput((loadedProps.collections ?? []).join(", "));
        setArtQuery(loadedProps.title);
        setBackups(loadedBackups);
        setTrophies(loadedTrophies);
        setScreenshots(loadedShots);
        setInstalledMods(loadedMods);
        setConflictReport(loadedModConflicts);
        setModProfiles(loadedModProfiles);
        setCompatRunners(loadedRunners);
        setMoonlightStatus(loadedMoonlight);
        const matchingConflict =
          loadedConflicts.find((item) => item.game_id === target.game_id) ?? null;
        setSaveConflict(matchingConflict);
      } catch (error) {
        if (loadRequestId.current !== reqId) {
          return;
        }
        onNotify(
          "error",
          error instanceof Error ? error.message : "Failed to load game properties."
        );
      } finally {
        if (loadRequestId.current === reqId) {
          setLoading(false);
        }
      }
    },
    [onNotify]
  );

  useEffect(() => {
    setSafetyReport(null);
    setScanningSafety(false);
    setShaCopied(false);
    setConflictsExpanded(false);
    setProfileNameInput("");
    setExpandedDiffBackupId(null);
    setDiffByBackupId({});
    setLoadingDiffBackupId(null);
    setDiffErrorByBackupId({});
    if (game) {
      loadAllForGame(game);
    } else {
      setProps(null);
      setArtCandidates([]);
      setSaveConflict(null);
      setLightboxShot(null);
      setInstalledMods([]);
      setConflictReport(null);
      setModProfiles([]);
      setPendingModPath(null);
      setPendingModName("");
      setPendingModSubdir("");
    }
  }, [game, loadAllForGame]);

  useEffect(() => {
    if (!game || tab !== "mods") {
      return;
    }
    let cancelled = false;
    Promise.all([
      api.listInstalledMods(game.source_id, game.game_id).catch(() => []),
      api.detectModConflicts(game.source_id, game.game_id).catch(() => null),
      api.listModProfiles(game.source_id, game.game_id).catch(() => [])
    ]).then(([mods, conflicts, profiles]) => {
      if (cancelled) {
        return;
      }
      setInstalledMods(mods);
      setConflictReport(conflicts);
      setModProfiles(profiles);
    });
    return () => {
      cancelled = true;
    };
  }, [game, tab]);

  useEffect(() => {
    if (!game) {
      return;
    }
    if (pendingSaveConflict && pendingSaveConflict.game_id === game.game_id) {
      setSaveConflict(pendingSaveConflict);
    } else if (pendingSaveConflict === null) {
      setSaveConflict((prev) => (prev && prev.game_id === game.game_id ? null : prev));
      api
        .listSaveBackups(game.game_id)
        .then(setBackups)
        .catch(() => {});
    }
  }, [game, pendingSaveConflict]);

  if (!game) {
    return null;
  }

  const handleSaveProperties = async () => {
    if (!props) {
      return;
    }
    setSaving(true);
    try {
      const parsedCollections = collectionsInput
        .split(",")
        .map((c) => c.trim())
        .filter(Boolean);
      const saved = await api.updateGameProperties({
        ...props,
        collections: parsedCollections,
        play_status: props.play_status ?? "",
        personal_rating: props.personal_rating ?? 0
      });
      if (saved.is_local_share) {
        await api
          .updateLocalGame({
            game_id: saved.game_id,
            title: saved.title,
            version: saved.version,
            executable: saved.custom_executable || saved.executable,
            genres: [],
            summary: saved.summary
          })
          .catch(() => {});
      }
      setProps(saved);
      onNotesSaved?.(saved.game_id, saved.notes);
      await onUpdated();
      onNotify("success", `${t("props.savedToast")} ${saved.title}.`);
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Failed to save properties."
      );
    } finally {
      setSaving(false);
    }
  };

  const handleRescanExecutable = async () => {
    if (!props || rescanningExe) {
      return;
    }
    setRescanningExe(true);
    try {
      const detected = await api.rescanInstalledGameExecutable(
        game.source_id,
        game.game_id
      );
      setProps((prev) =>
        prev
          ? {
              ...prev,
              executable: detected,
              custom_executable: null
            }
          : prev
      );
      await onUpdated();
      onNotify("success", `${t("props.detectedExeToast")}: ${detected}`);
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error
          ? error.message
          : "Could not detect game executable."
      );
    } finally {
      setRescanningExe(false);
    }
  };

  const handleScanExecutableSafety = async () => {
    if (scanningSafety) {
      return;
    }
    setScanningSafety(true);
    try {
      const report = await api.scanGameExecutableSafety(game.game_id);
      setSafetyReport(report);
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error
          ? error.message
          : "Unable to scan game executable."
      );
    } finally {
      setScanningSafety(false);
    }
  };

  const handleStreamViaMoonlight = async () => {
    if (!props || streamingMoonlight) {
      return;
    }
    setStreamingMoonlight(true);
    try {
      const result = await api.launchMoonlightStream({
        gameId: game.game_id,
        host: moonlightStatus?.default_host?.trim() || null,
        appName: props.moonlight_app_name?.trim() || props.title
      });
      onNotify(
        result.launched ? "success" : "info",
        result.message || `${t("moonlight.launchedToast")}: ${result.app_name}`
      );
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error
          ? error.message
          : t("moonlight.launchFailedToast")
      );
    } finally {
      setStreamingMoonlight(false);
    }
  };

  const handleCopySha256 = async () => {
    if (!safetyReport?.sha256) {
      return;
    }
    try {
      await navigator.clipboard.writeText(safetyReport.sha256);
      setShaCopied(true);
      onNotify("success", t("safety.sha256Copied"));
      window.setTimeout(() => {
        setShaCopied(false);
      }, 1800);
    } catch {
      onNotify("error", "Unable to copy SHA256 digest.");
    }
  };

  const formatRiskLabel = (risk: ExecutableRiskLevel): string => {
    switch (risk) {
      case "clean":
        return t("safety.risk.clean");
      case "caution":
        return t("safety.risk.caution");
      case "warning":
        return t("safety.risk.warning");
    }
  };

  const handleUnshareLocal = async () => {
    if (!props) {
      return;
    }
    try {
      await api.unshareLocalGame(props.game_id);
      setProps({ ...props, is_local_share: false });
      await onUpdated();
      onClose();
      onNotify("info", `${props.title} ${t("props.unsharedToast")}`);
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Failed to unshare game."
      );
    }
  };

  const handleSearchArt = async () => {
    const q = artQuery.trim() || props?.title || game.title;
    setSearchingArt(true);
    try {
      const results = await api.searchArtwork(q);
      setArtCandidates(results);
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Artwork search failed."
      );
    } finally {
      setSearchingArt(false);
    }
  };

  const handleApplyCandidate = async (candidate: ArtworkCandidate) => {
    try {
      await api.applyGameArtwork(
        game.source_id,
        game.game_id,
        candidate.cover_url,
        candidate.hero_url
      );
      setProps((prev) =>
        prev
          ? {
              ...prev,
              cover_url: candidate.cover_url,
              hero_url: candidate.hero_url
            }
          : prev
      );
      await onUpdated();
      onNotify("success", `Applied ${candidate.provider} artwork.`);
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Failed to apply artwork."
      );
    }
  };

  const handleAutoFetchArt = async () => {
    const q = props?.title?.trim() || game.title;
    setAutoFetchingArt(true);
    try {
      const results = await api.searchArtwork(q);
      if (results.length === 0) {
        onNotify("info", `No artwork matches found for ${q}.`);
        return;
      }
      setArtCandidates(results);
      const top = results[0];
      await api.applyGameArtwork(
        game.source_id,
        game.game_id,
        top.cover_url,
        top.hero_url
      );
      setProps((prev) =>
        prev
          ? {
              ...prev,
              cover_url: top.cover_url,
              hero_url: top.hero_url
            }
          : prev
      );
      await onUpdated();
      onNotify("success", `Updated artwork for ${q}.`);
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Auto-fetch artwork failed."
      );
    } finally {
      setAutoFetchingArt(false);
    }
  };

  const handleUploadCustomArt = async (kind: "cover" | "hero") => {
    try {
      const file = await api.pickImageFile();
      if (!file) {
        return;
      }
      const updated = await api.uploadCustomArtwork(
        game.source_id,
        game.game_id,
        kind,
        file
      );
      setProps((prev) =>
        prev
          ? {
              ...prev,
              cover_url: updated.cover_url ?? prev.cover_url,
              hero_url: updated.hero_url ?? prev.hero_url
            }
          : prev
      );
      await onUpdated();
      onNotify("success", `Uploaded custom ${kind} image.`);
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Failed to upload custom artwork."
      );
    }
  };

  const handleChooseSaveFolder = async () => {
    try {
      const picked = await api.pickFolder();
      if (!picked) {
        return;
      }
      setProps((prev) => (prev ? { ...prev, save_folder_path: picked } : prev));
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Failed to select save folder."
      );
    }
  };

  const handleAutoDetectSaveFolder = async () => {
    if (!props || detectingSaveFolder) {
      return;
    }
    setDetectingSaveFolder(true);
    try {
      const detected = await api.autoDetectSaveFolder(
        game.source_id,
        game.game_id
      );
      if (detected && detected.trim()) {
        setProps((prev) =>
          prev ? { ...prev, save_folder_path: detected } : prev
        );
        onNotify("success", t("props.detectedSaveFolderToast"));
      } else {
        onNotify("info", t("props.noSaveFolderToast"));
      }
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Could not detect save folder."
      );
    } finally {
      setDetectingSaveFolder(false);
    }
  };

  const handleOpenSaveFolder = async () => {
    if (openingSaveFolder) {
      return;
    }
    setOpeningSaveFolder(true);
    try {
      await api.openSaveFolder(game.game_id);
      onNotify("info", t("saves.openedFolderToast"));
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : t("saves.openFolderFailed")
      );
    } finally {
      setOpeningSaveFolder(false);
    }
  };

  const handleSyncSaves = async () => {
    setSyncingSaves(true);
    try {
      const res = await api.syncGameSaves(game.source_id, game.game_id);
      setBackups(res.backups);
      setDiffByBackupId({});
      setDiffErrorByBackupId({});
      setExpandedDiffBackupId(null);
      if (res.status === "conflict" && res.conflict) {
        const enriched: SaveConflictView = {
          ...res.conflict,
          game_title: res.conflict.game_title || game.title
        };
        setSaveConflict(enriched);
        onSaveConflictDetected?.(enriched);
        onOpenSaveConflict?.(enriched);
      } else {
        setSaveConflict(null);
        onNotify(res.status === "error" ? "error" : "success", res.message);
      }
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Save sync failed."
      );
    } finally {
      setSyncingSaves(false);
    }
  };

  const handleSyncTrophies = async () => {
    if (syncingTrophies) {
      return;
    }
    setSyncingTrophies(true);
    try {
      const synced = await api.syncGameTrophies(game.source_id, game.game_id);
      setTrophies(synced);
      await onUpdated();
      onNotify("success", t("props.trophiesSyncedToast"));
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Trophy sync failed."
      );
    } finally {
      setSyncingTrophies(false);
    }
  };

  const handleResolveConflict = async (choice: "local" | "remote") => {
    try {
      const res = await api.resolveSaveConflict(game.game_id, choice);
      setSaveConflict(null);
      setBackups(res.backups);
      setDiffByBackupId({});
      setDiffErrorByBackupId({});
      setExpandedDiffBackupId(null);
      onNotify("success", res.message);
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Conflict resolution failed."
      );
    }
  };

  const handleToggleCompareBackup = async (backupId: string) => {
    if (expandedDiffBackupId === backupId) {
      setExpandedDiffBackupId(null);
      return;
    }
    setExpandedDiffBackupId(backupId);
    if (diffByBackupId[backupId] || loadingDiffBackupId === backupId) {
      return;
    }
    setLoadingDiffBackupId(backupId);
    setDiffErrorByBackupId((prev) => {
      if (!(backupId in prev)) {
        return prev;
      }
      const next = { ...prev };
      delete next[backupId];
      return next;
    });
    try {
      const diff = await api.inspectSaveBackupDiff(game.game_id, backupId);
      setDiffByBackupId((prev) => ({
        ...prev,
        [backupId]: diff
      }));
    } catch (error) {
      setDiffErrorByBackupId((prev) => ({
        ...prev,
        [backupId]:
          error instanceof Error ? error.message : t("saves.diffError")
      }));
    } finally {
      setLoadingDiffBackupId((prev) => (prev === backupId ? null : prev));
    }
  };

  const formatDiffStatusTag = (status: SaveDiffStatus): string => {
    switch (status) {
      case "added":
        return "ADD";
      case "modified":
        return "MOD";
      case "removed":
        return "DEL";
      default:
        return "EQ";
    }
  };

  const handleRestoreBackup = async (backupId: string) => {
    if (restoringBackupId) {
      return;
    }
    setRestoringBackupId(backupId);
    try {
      const res = await api.restoreSaveBackup(game.game_id, backupId);
      setBackups(res.backups);
      setDiffByBackupId({});
      setDiffErrorByBackupId({});
      setExpandedDiffBackupId(null);
      onNotify("success", res.message);
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Restore failed."
      );
    } finally {
      setRestoringBackupId(null);
    }
  };

  const handleImportScreenshot = async () => {
    try {
      const file = await api.pickImageFile();
      if (!file) {
        return;
      }
      const created = await api.importScreenshot(game.game_id, file);
      setScreenshots((prev) => [created, ...prev]);
      onNotify("success", t("props.screenshotImportedToast"));
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Import failed."
      );
    }
  };

  const handleDeleteScreenshot = async (screenshotId: string) => {
    try {
      await api.deleteScreenshot(game.game_id, screenshotId);
      setScreenshots((prev) =>
        prev.filter((item) => item.screenshot_id !== screenshotId)
      );
      if (lightboxShot?.screenshot_id === screenshotId) {
        setLightboxShot(null);
      }
      onNotify("info", t("props.screenshotDeletedToast"));
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Delete failed."
      );
    }
  };

  const refreshModConflicts = async () => {
    const nextReport = await api
      .detectModConflicts(game.source_id, game.game_id)
      .catch(() => null);
    setConflictReport(nextReport);
  };

  const refreshInstalledMods = async () => {
    const [nextMods, nextReport] = await Promise.all([
      api.listInstalledMods(game.source_id, game.game_id).catch(() => []),
      api.detectModConflicts(game.source_id, game.game_id).catch(() => null)
    ]);
    setInstalledMods(nextMods);
    setConflictReport(nextReport);
  };

  const handlePickLocalMod = async (pickFolder: boolean) => {
    try {
      const picked = await api.pickModFileOrFolder(pickFolder);
      if (!picked) {
        return;
      }
      const leaf = picked.replace(/\\/g, "/").split("/").filter(Boolean).pop() ?? "";
      const suggestedName = leaf.replace(/\.zip$/i, "").trim();
      setPendingModPath(picked);
      setPendingModName(suggestedName);
      setPendingModSubdir("");
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Failed to select mod package."
      );
    }
  };

  const handleConfirmInstallMod = async () => {
    if (!pendingModPath || installingMod) {
      return;
    }
    setInstallingMod(true);
    try {
      const installed = await api.installLocalMod(
        game.source_id,
        game.game_id,
        pendingModPath,
        pendingModName.trim() || undefined,
        pendingModSubdir.trim() || undefined
      );
      await refreshInstalledMods();
      setPendingModPath(null);
      setPendingModName("");
      setPendingModSubdir("");
      onNotify("success", `${t("mods.installedToast")} ${installed.name}.`);
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Failed to install mod."
      );
    } finally {
      setInstallingMod(false);
    }
  };

  const handleToggleLocalMod = async (mod: InstalledModView) => {
    if (busyModId || busyProfileId) {
      return;
    }
    setBusyModId(mod.mod_id);
    try {
      const nextEnabled = !mod.enabled;
      const updatedList = await api.setLocalModEnabled(
        game.source_id,
        game.game_id,
        mod.mod_id,
        nextEnabled
      );
      setInstalledMods(updatedList);
      await refreshModConflicts();
      onNotify(
        "success",
        `${mod.name} ${
          nextEnabled ? t("mods.enabledToast") : t("mods.disabledRestoredToast")
        }`
      );
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Unable to toggle mod."
      );
    } finally {
      setBusyModId(null);
    }
  };

  const handleUninstallLocalMod = async (mod: InstalledModView) => {
    if (busyModId || busyProfileId) {
      return;
    }
    setBusyModId(mod.mod_id);
    try {
      await api.uninstallLocalMod(game.source_id, game.game_id, mod.mod_id);
      await refreshInstalledMods();
      onNotify("info", `${mod.name} ${t("mods.removedRestoredToast")}`);
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Unable to remove mod."
      );
    } finally {
      setBusyModId(null);
    }
  };

  const handleReorderLocalMod = async (
    mod: InstalledModView,
    direction: "up" | "down"
  ) => {
    if (busyModId || busyProfileId) {
      return;
    }
    setBusyModId(mod.mod_id);
    try {
      const reordered = await api.reorderLocalMod(
        game.source_id,
        game.game_id,
        mod.mod_id,
        direction
      );
      setInstalledMods(reordered);
      await refreshModConflicts();
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Unable to reorder mod."
      );
    } finally {
      setBusyModId(null);
    }
  };

  const handleSaveModProfile = async () => {
    const trimmed = profileNameInput.trim();
    if (!trimmed || savingProfile) {
      return;
    }
    setSavingProfile(true);
    try {
      const saved = await api.saveModProfile(
        game.source_id,
        game.game_id,
        trimmed
      );
      const nextProfiles = await api
        .listModProfiles(game.source_id, game.game_id)
        .catch(() => modProfiles);
      setModProfiles(nextProfiles);
      setProfileNameInput("");
      onNotify("success", `${t("mods.profileSavedToast")}: ${saved.name}`);
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Unable to save mod profile."
      );
    } finally {
      setSavingProfile(false);
    }
  };

  const handleApplyModProfile = async (profile: ModProfileView) => {
    if (busyProfileId || busyModId) {
      return;
    }
    setBusyProfileId(profile.profile_id);
    try {
      const updatedMods = await api.applyModProfile(
        game.source_id,
        game.game_id,
        profile.profile_id
      );
      setInstalledMods(updatedMods);
      await refreshModConflicts();
      onNotify("success", `${t("mods.profileAppliedToast")}: ${profile.name}`);
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Unable to apply mod profile."
      );
    } finally {
      setBusyProfileId(null);
    }
  };

  const handleDeleteModProfile = async (profile: ModProfileView) => {
    if (busyProfileId || busyModId) {
      return;
    }
    setBusyProfileId(profile.profile_id);
    try {
      const remaining = await api.deleteModProfile(
        game.source_id,
        game.game_id,
        profile.profile_id
      );
      setModProfiles(remaining);
      onNotify("info", `${t("mods.profileDeletedToast")}: ${profile.name}`);
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Unable to delete mod profile."
      );
    } finally {
      setBusyProfileId(null);
    }
  };

  const tabs: Array<{
    id: PropertiesTab;
    label: string;
    icon: typeof Settings2;
  }> = [
    { id: "general", label: t("props.tab.general"), icon: Settings2 },
    { id: "artwork", label: t("props.tab.artwork"), icon: Image },
    { id: "saves", label: t("props.tab.saves"), icon: CloudUpload },
    { id: "trophies", label: t("props.tab.trophies"), icon: Award },
    { id: "screenshots", label: t("props.tab.screenshots"), icon: Camera },
    { id: "mods", label: t("props.tab.mods"), icon: Puzzle },
    { id: "notes", label: t("props.tab.notes"), icon: FileText }
  ];

  const isPinned = pinnedNotesGameId === game.game_id;

  return (
    <div className="ps-modal-backdrop" onClick={onClose}>
      <div
        className="ps-modal"
        onClick={(event) => event.stopPropagation()}
        role="dialog"
        aria-modal="true"
        aria-label={`${game.title} ${t("menu.properties")}`}
      >
        <div className="ps-modal-header">
          <div>
            <h2 className="ps-modal-title">{game.title}</h2>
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
          {tabs.map((item) => {
            const Icon = item.icon;
            return (
              <button
                key={item.id}
                type="button"
                className={`ps-tab-btn ${tab === item.id ? "active" : ""}`}
                onClick={() => setTab(item.id)}
              >
                <Icon size={14} />
                <span>{item.label}</span>
              </button>
            );
          })}
        </div>

        <div className="ps-modal-body">
          {loading || !props ? (
            <div style={{ padding: 40, textAlign: "center", color: "var(--ps-text-secondary)" }}>
              {t("props.loading")}
            </div>
          ) : (
            <>
              {tab === "general" && (
                <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
                  <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 12 }}>
                    <div className="ps-field">
                      <label className="ps-label">{t("props.displayTitle")}</label>
                      <input
                        className="ps-input"
                        value={props.title}
                        onChange={(event) =>
                          setProps({ ...props, title: event.target.value })
                        }
                      />
                    </div>
                    <div className="ps-field">
                      <label className="ps-label">{t("props.collectionsLabel")}</label>
                      <input
                        className="ps-input"
                        value={collectionsInput}
                        onChange={(event) => setCollectionsInput(event.target.value)}
                        placeholder={t("props.collectionsPlaceholder")}
                      />
                    </div>
                  </div>

                  <div className="ps-props-status-grid">
                    <div className="ps-field">
                      <span className="ps-label">{t("status.label")}</span>
                      <div
                        className="ps-status-segmented"
                        role="radiogroup"
                        aria-label={t("status.label")}
                      >
                        {PLAY_STATUS_OPTIONS.map((opt) => {
                          const currentStatus: PlayStatus = props.play_status ?? "";
                          const active = currentStatus === opt.value;
                          return (
                            <button
                              key={opt.value || "none"}
                              type="button"
                              role="radio"
                              aria-checked={active}
                              className={`ps-status-seg-btn ${active ? "active" : ""}`}
                              onClick={() =>
                                setProps({
                                  ...props,
                                  play_status: opt.value
                                })
                              }
                            >
                              {t(opt.labelKey)}
                            </button>
                          );
                        })}
                      </div>
                    </div>

                    <div className="ps-field">
                      <span className="ps-label">{t("rating.label")}</span>
                      <div className="ps-rating-row">
                        <div
                          className="ps-rating-stars"
                          role="group"
                          aria-label={t("rating.label")}
                        >
                          {RATING_STARS.map((starValue) => {
                            const currentRating = props.personal_rating ?? 0;
                            const filled = starValue <= currentRating;
                            const isCurrent = currentRating === starValue;
                            return (
                              <button
                                key={starValue}
                                type="button"
                                className={`ps-rating-star-btn ${filled ? "filled" : ""}`}
                                aria-label={`${t("rating.starAria")} ${starValue}/5`}
                                aria-pressed={isCurrent}
                                title={
                                  isCurrent
                                    ? t("rating.clearHint")
                                    : `${starValue}/5`
                                }
                                onClick={() =>
                                  setProps({
                                    ...props,
                                    personal_rating: isCurrent ? 0 : starValue
                                  })
                                }
                              >
                                <Star
                                  size={18}
                                  strokeWidth={1.7}
                                  fill={filled ? "currentColor" : "none"}
                                />
                              </button>
                            );
                          })}
                        </div>
                        <span className="ps-rating-value">
                          {(props.personal_rating ?? 0) > 0
                            ? `${props.personal_rating}/5`
                            : t("rating.notRated")}
                        </span>
                      </div>
                    </div>
                  </div>

                  <div className="ps-field">
                    <label className="ps-label">{t("props.launchOptions")}</label>
                    <input
                      className="ps-input ps-mono"
                      value={props.launch_options}
                      onChange={(event) =>
                        setProps({ ...props, launch_options: event.target.value })
                      }
                      placeholder="-nointro -windowed -noborder"
                    />
                    <div
                      className="ps-launch-presets-row"
                      role="group"
                      aria-label={t("props.launchPresets")}
                    >
                      {LAUNCH_PRESETS.map((preset) => {
                        const active = hasLaunchPreset(
                          props.launch_options,
                          preset.flags
                        );
                        const flagText = preset.flags.join(" ");
                        return (
                          <button
                            key={preset.id}
                            type="button"
                            className={`ps-launch-preset-chip ${active ? "active" : ""}`}
                            aria-pressed={active}
                            title={flagText}
                            onClick={() =>
                              setProps({
                                ...props,
                                launch_options: toggleLaunchPreset(
                                  props.launch_options,
                                  preset.flags
                                )
                              })
                            }
                          >
                            <span>{t(preset.labelKey)}</span>
                            <span className="ps-launch-preset-flag ps-mono">
                              {flagText}
                            </span>
                          </button>
                        );
                      })}
                    </div>
                  </div>

                  <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 12 }}>
                    <div className="ps-field">
                      <label className="ps-label">{t("props.envVars")}</label>
                      <input
                        className="ps-input ps-mono"
                        value={props.env_vars}
                        onChange={(event) =>
                          setProps({ ...props, env_vars: event.target.value })
                        }
                        placeholder="MANGOHUD=1 DXVK_HUD=fps"
                      />
                    </div>
                    <div className="ps-field">
                      <label className="ps-label">{t("props.customExecutable")}</label>
                      <div style={{ display: "flex", gap: 8, alignItems: "center" }}>
                        <input
                          className="ps-input ps-mono"
                          style={{ flex: 1, minWidth: 0 }}
                          value={props.custom_executable ?? ""}
                          onChange={(event) =>
                            setProps({
                              ...props,
                              custom_executable: event.target.value || null
                            })
                          }
                          placeholder={props.executable}
                        />
                        <button
                          type="button"
                          className="ps-btn ps-btn-sm"
                          style={{ flexShrink: 0 }}
                          disabled={rescanningExe}
                          onClick={handleRescanExecutable}
                        >
                          <Search size={13} />
                          <span>
                            {rescanningExe
                              ? t("common.scanning")
                              : t("props.autoDetectExe")}
                          </span>
                        </button>
                      </div>
                    </div>
                  </div>

                  <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 12, alignItems: "end" }}>
                    <div className="ps-field">
                      <label className="ps-label">{t("props.compatRunner")}</label>
                      <select
                        className="ps-select"
                        value={props.proton_version ?? "Native"}
                        onChange={(event) =>
                          setProps({ ...props, proton_version: event.target.value })
                        }
                      >
                        {DEFAULT_RUNNER_OPTIONS.map((opt) => (
                          <option key={opt.value} value={opt.value}>
                            {t(opt.labelKey)}
                          </option>
                        ))}
                        {compatRunners.map((runner) => (
                          <option key={runner.id} value={runner.id}>
                            {runner.name}
                          </option>
                        ))}
                        {props.proton_version &&
                          !DEFAULT_RUNNER_OPTIONS.some(
                            (opt) => opt.value === props.proton_version
                          ) &&
                          !compatRunners.some(
                            (runner) => runner.id === props.proton_version
                          ) && (
                            <option value={props.proton_version}>
                              {props.proton_version}
                            </option>
                          )}
                      </select>
                    </div>
                    <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", height: 42, padding: "0 4px" }}>
                      <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                        <Star
                          size={16}
                          color={props.favorite ? "#ffffff" : "rgba(255,255,255,0.45)"}
                          fill={props.favorite ? "#ffffff" : "none"}
                        />
                        <span style={{ fontSize: 14, fontWeight: 400 }}>
                          {t("props.favorite")}
                        </span>
                      </div>
                      <button
                        type="button"
                        className={`ps-switch ${props.favorite ? "on" : ""}`}
                        onClick={() =>
                          setProps({ ...props, favorite: !props.favorite })
                        }
                        aria-label={t("props.toggleFavorite")}
                      />
                    </div>
                  </div>

                  <div className="ps-field">
                    <label className="ps-label" htmlFor="ps-game-moonlight-app">
                      {t("moonlight.appNameLabel")}
                    </label>
                    <div style={{ display: "flex", gap: 8, alignItems: "center", flexWrap: "wrap" }}>
                      <input
                        id="ps-game-moonlight-app"
                        className="ps-input"
                        style={{ flex: 1, minWidth: 200 }}
                        value={props.moonlight_app_name ?? ""}
                        onChange={(event) =>
                          setProps({
                            ...props,
                            moonlight_app_name: event.target.value || null
                          })
                        }
                        placeholder={t("moonlight.appNamePlaceholder")}
                      />
                      {(moonlightStatus?.installed ||
                        Boolean(moonlightStatus?.default_host?.trim())) && (
                        <button
                          type="button"
                          className="ps-btn ps-btn-sm"
                          disabled={streamingMoonlight}
                          onClick={() => {
                            handleStreamViaMoonlight().catch(() => {});
                          }}
                        >
                          <Cast size={13} />
                          <span>
                            {streamingMoonlight
                              ? t("moonlight.streaming")
                              : t("moonlight.streamBtn")}
                          </span>
                        </button>
                      )}
                    </div>
                    <div style={{ fontSize: 12, color: "var(--ps-text-muted)", marginTop: 4 }}>
                      {t("moonlight.appNameHint")}
                    </div>
                  </div>

                  <div className="ps-safety-panel">
                    <div className="ps-safety-panel-head">
                      <div className="ps-safety-panel-title-wrap">
                        <ShieldCheck size={17} strokeWidth={1.8} />
                        <div>
                          <div className="ps-safety-panel-title">
                            {t("safety.title")}
                          </div>
                          <div className="ps-safety-panel-desc">
                            {t("safety.desc")}
                          </div>
                        </div>
                      </div>
                      <button
                        type="button"
                        className="ps-btn ps-btn-sm"
                        disabled={scanningSafety}
                        onClick={() => {
                          handleScanExecutableSafety().catch(() => {});
                        }}
                      >
                        <ShieldCheck size={13} />
                        <span>
                          {scanningSafety
                            ? t("safety.scanning")
                            : t("safety.scanBtn")}
                        </span>
                      </button>
                    </div>

                    {safetyReport && (
                      <div className="ps-safety-report">
                        <div className="ps-safety-pills-row">
                          <span
                            className={`ps-safety-risk-pill risk-${safetyReport.risk_level}`}
                          >
                            {formatRiskLabel(safetyReport.risk_level)}
                          </span>
                          <span className="ps-safety-info-pill">
                            {safetyReport.binary_format}
                          </span>
                          <span className="ps-safety-info-pill">
                            {formatBytes(safetyReport.file_size_bytes)}
                          </span>
                          <span className="ps-safety-scanned-at">
                            {t("safety.scannedAt")}{" "}
                            {formatDateTime(safetyReport.scanned_at, lang)}
                          </span>
                        </div>

                        <div className="ps-safety-digest-box">
                          <div className="ps-safety-meta-key">
                            {t("safety.filePath")}
                          </div>
                          <div className="ps-mono ps-safety-path">
                            {safetyReport.exe_path}
                          </div>

                          <div className="ps-safety-sha-head">
                            <span className="ps-safety-meta-key">
                              {t("safety.sha256")}
                            </span>
                            <button
                              type="button"
                              className="ps-btn ps-btn-ghost ps-btn-sm"
                              onClick={() => {
                                handleCopySha256().catch(() => {});
                              }}
                            >
                              {shaCopied ? <Check size={12} /> : <Copy size={12} />}
                              <span>
                                {shaCopied
                                  ? t("common.copied")
                                  : t("safety.copySha256")}
                              </span>
                            </button>
                          </div>
                          <div className="ps-mono ps-safety-sha">
                            {safetyReport.sha256}
                          </div>
                        </div>

                        {safetyReport.flags.length > 0 ? (
                          <div className="ps-safety-flags-list">
                            <div className="ps-safety-meta-key">
                              {t("safety.flagsTitle")}
                            </div>
                            {safetyReport.flags.map((flag, idx) => (
                              <div
                                key={`${idx}-${flag}`}
                                className={`ps-safety-flag-item ${safetyReport.risk_level}`}
                              >
                                <AlertTriangle size={14} strokeWidth={1.8} />
                                <span>{flag}</span>
                              </div>
                            ))}
                          </div>
                        ) : (
                          <div className="ps-safety-clean-note">
                            {t("safety.noFlags")}
                          </div>
                        )}
                      </div>
                    )}
                  </div>

                  {props.is_local_share && (
                    <div className="ps-surface-block" style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12 }}>
                      <div>
                        <div style={{ fontWeight: 500, fontSize: 14.5 }}>
                          {t("props.sharedFromPc")}
                        </div>
                        <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                          {t("props.sharedFromPcDesc")}
                        </div>
                      </div>
                      <button
                        type="button"
                        className="ps-btn ps-btn-danger ps-btn-sm"
                        onClick={handleUnshareLocal}
                      >
                        {t("host.unshare")}
                      </button>
                    </div>
                  )}
                </div>
              )}

              {tab === "artwork" && (
                <div style={{ display: "flex", flexDirection: "column", gap: 18 }}>
                  <div style={{ display: "grid", gridTemplateColumns: "180px 1fr", gap: 16 }}>
                    <div>
                      <div className="ps-label" style={{ marginBottom: 8 }}>
                        {t("props.coverLabel")}
                      </div>
                      <div
                        style={{
                          height: 196,
                          borderRadius: 14,
                          overflow: "hidden",
                          background: "var(--ps-tile-bg)",
                          display: "grid",
                          placeItems: "center"
                        }}
                      >
                        <SafeImage
                          src={props.cover_url}
                          alt={t("props.coverLabel")}
                          style={{ width: "100%", height: "100%", objectFit: "cover" }}
                          fallback={
                            <span style={{ fontSize: 12, color: "var(--ps-text-muted)" }}>
                              {t("props.noCover")}
                            </span>
                          }
                        />
                      </div>
                    </div>

                    <div>
                      <div className="ps-label" style={{ marginBottom: 8 }}>
                        {t("props.heroBackdrop")}
                      </div>
                      <div
                        style={{
                          height: 196,
                          borderRadius: 14,
                          overflow: "hidden",
                          background: "var(--ps-tile-bg)",
                          display: "grid",
                          placeItems: "center"
                        }}
                      >
                        <SafeImage
                          src={props.hero_url}
                          alt={t("props.heroBackdrop")}
                          style={{ width: "100%", height: "100%", objectFit: "cover" }}
                          fallback={
                            <span style={{ fontSize: 12, color: "var(--ps-text-muted)" }}>
                              {t("props.noHeroArt")}
                            </span>
                          }
                        />
                      </div>
                    </div>
                  </div>

                  <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
                    <button
                      type="button"
                      className="ps-btn ps-btn-primary"
                      disabled={autoFetchingArt}
                      onClick={handleAutoFetchArt}
                    >
                      <Sparkles size={14} />
                      <span>
                        {autoFetchingArt ? t("props.fetching") : t("props.autoFetch")}
                      </span>
                    </button>
                    <input
                      className="ps-input"
                      style={{ flex: 1, minWidth: 200 }}
                      value={artQuery}
                      onChange={(event) => setArtQuery(event.target.value)}
                      onKeyDown={(event) => {
                        if (event.key === "Enter") {
                          event.preventDefault();
                          handleSearchArt();
                        }
                      }}
                      placeholder={t("addGame.artworkSearchPlaceholder")}
                    />
                    <button
                      type="button"
                      className="ps-btn"
                      disabled={searchingArt}
                      onClick={handleSearchArt}
                    >
                      <Search size={14} />
                      <span>
                        {searchingArt ? t("common.searching") : t("common.search")}
                      </span>
                    </button>
                    <button
                      type="button"
                      className="ps-btn"
                      onClick={() => handleUploadCustomArt("cover")}
                    >
                      <Upload size={14} />
                      <span>{t("addGame.coverPrefix")}</span>
                    </button>
                    <button
                      type="button"
                      className="ps-btn"
                      onClick={() => handleUploadCustomArt("hero")}
                    >
                      <ImagePlus size={14} />
                      <span>{t("addGame.heroPrefix")}</span>
                    </button>
                  </div>

                  {artCandidates.length > 0 && (
                    <div className="ps-artwork-grid">
                      {artCandidates.map((cand) => {
                        const gradient = getCoverGradient(cand.title);
                        return (
                          <button
                            key={cand.id}
                            type="button"
                            className="ps-artwork-option"
                            onClick={() => handleApplyCandidate(cand)}
                          >
                            <SafeImage
                              src={cand.cover_url}
                              alt={cand.title}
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
                                {cand.provider}
                              </div>
                              <div style={{ fontSize: 11, color: "var(--ps-text-muted)" }}>
                                {t("props.applyCoverHero")}
                              </div>
                            </div>
                          </button>
                        );
                      })}
                    </div>
                  )}
                </div>
              )}

              {tab === "saves" && (
                <div style={{ display: "flex", flexDirection: "column", gap: 18 }}>
                  <div className="ps-field">
                    <label className="ps-label">{t("props.saveFolderPath")}</label>
                    <div style={{ display: "flex", gap: 8, flexWrap: "wrap", alignItems: "center" }}>
                      <input
                        className="ps-input ps-mono"
                        style={{ flex: 1, minWidth: 200 }}
                        value={props.save_folder_path}
                        onChange={(event) =>
                          setProps({ ...props, save_folder_path: event.target.value })
                        }
                        placeholder="~/.local/share/game/saves"
                      />
                      <button
                        type="button"
                        className="ps-btn"
                        style={{ flexShrink: 0 }}
                        onClick={handleChooseSaveFolder}
                      >
                        <FolderOpen size={14} />
                        <span>{t("props.chooseFolder")}</span>
                      </button>
                      <button
                        type="button"
                        className="ps-btn"
                        style={{ flexShrink: 0 }}
                        disabled={detectingSaveFolder}
                        onClick={handleAutoDetectSaveFolder}
                      >
                        <Search size={14} />
                        <span>
                          {detectingSaveFolder
                            ? t("props.detecting")
                            : t("props.autoDetect")}
                        </span>
                      </button>
                      <button
                        type="button"
                        className="ps-btn"
                        style={{ flexShrink: 0 }}
                        disabled={openingSaveFolder}
                        onClick={() => {
                          handleOpenSaveFolder().catch(() => {});
                        }}
                      >
                        <ExternalLink size={14} />
                        <span>{t("saves.openSaveFolder")}</span>
                      </button>
                      <button
                        type="button"
                        className="ps-btn ps-btn-primary"
                        style={{ flexShrink: 0 }}
                        disabled={syncingSaves}
                        onClick={handleSyncSaves}
                      >
                        <CloudUpload size={15} />
                        <span>
                          {syncingSaves ? t("hub.syncing") : t("props.syncSaves")}
                        </span>
                      </button>
                    </div>
                  </div>

                  {(pendingSaveConflict || saveConflict) && (
                    <div style={{ display: "flex", flexDirection: "column", gap: 12 }}>
                      <div className="ps-save-conflict-banner">
                        <div style={{ display: "flex", alignItems: "flex-start", gap: 12, minWidth: 0, flex: 1 }}>
                          <AlertTriangle size={18} style={{ flexShrink: 0, marginTop: 2 }} />
                          <div style={{ minWidth: 0 }}>
                            <div style={{ fontWeight: 500, fontSize: 14.5 }}>
                              {t("saves.pendingBannerTitle")}
                            </div>
                            <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                              {t("saves.pendingBannerDesc")}
                            </div>
                          </div>
                        </div>
                        {onOpenSaveConflict && (
                          <button
                            type="button"
                            className="ps-btn ps-btn-primary ps-btn-sm"
                            style={{ flexShrink: 0 }}
                            onClick={() => {
                              const active = pendingSaveConflict ?? saveConflict;
                              if (active) {
                                onOpenSaveConflict({
                                  ...active,
                                  game_title: active.game_title || game.title
                                });
                              }
                            }}
                          >
                            <span>{t("saves.resolveConflictBtn")}</span>
                          </button>
                        )}
                      </div>

                      {!onOpenSaveConflict && (pendingSaveConflict ?? saveConflict) && (
                        <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 12 }}>
                          <div className="ps-surface-block">
                            <div className="ps-label">{t("saves.thisPcLocal")}</div>
                            <div style={{ fontWeight: 500, marginTop: 6 }}>
                              {formatDateTime((pendingSaveConflict ?? saveConflict)!.local_updated_at, lang)}
                            </div>
                            <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", margin: "4px 0 12px" }}>
                              {formatBytes((pendingSaveConflict ?? saveConflict)!.local_size_bytes)}
                            </div>
                            <button
                              type="button"
                              className="ps-btn ps-btn-primary ps-btn-sm"
                              onClick={() => handleResolveConflict("local")}
                            >
                              {t("saves.keepLocal")}
                            </button>
                          </div>

                          <div className="ps-surface-block">
                            <div className="ps-label">
                              {(pendingSaveConflict ?? saveConflict)!.remote_device_name}
                            </div>
                            <div style={{ fontWeight: 500, marginTop: 6 }}>
                              {formatDateTime((pendingSaveConflict ?? saveConflict)!.remote_updated_at, lang)}
                            </div>
                            <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", margin: "4px 0 12px" }}>
                              {formatBytes((pendingSaveConflict ?? saveConflict)!.remote_size_bytes)}
                            </div>
                            <button
                              type="button"
                              className="ps-btn ps-btn-sm"
                              onClick={() => handleResolveConflict("remote")}
                            >
                              {t("saves.useRemoteBackup")}
                            </button>
                          </div>
                        </div>
                      )}
                    </div>
                  )}

                  <div>
                    <div className="ps-label" style={{ marginBottom: 8 }}>
                      {t("saves.rollingBackupsTitle")} ({Math.min(backups.length, 5)} / 5)
                    </div>
                    {backups.length === 0 ? (
                      <div style={{ fontSize: 13.5, color: "var(--ps-text-secondary)", padding: "8px 0" }}>
                        {t("saves.noBackupsYet")}
                      </div>
                    ) : (
                      <div className="ps-row-list">
                        {backups.slice(0, 5).map((bak, index) => {
                          const isDiffExpanded = expandedDiffBackupId === bak.backup_id;
                          const isDiffLoading = loadingDiffBackupId === bak.backup_id;
                          const diff = diffByBackupId[bak.backup_id] ?? null;
                          const diffError = diffErrorByBackupId[bak.backup_id] ?? null;
                          const changedFiles = diff
                            ? diff.files.filter((file) => file.status !== "unchanged")
                            : [];
                          const hasDiffChanges = diff
                            ? diff.added_count + diff.modified_count + diff.removed_count > 0
                            : false;

                          return (
                            <div
                              key={bak.backup_id}
                              className="ps-save-backup-entry"
                            >
                              <div className="ps-save-backup-row">
                                <div style={{ minWidth: 0 }}>
                                  <div style={{ fontWeight: 500, fontSize: 14, display: "flex", alignItems: "center", gap: 8 }}>
                                    <span>{formatDateTime(bak.created_at, lang)}</span>
                                    <span style={{ fontSize: 11.5, color: "var(--ps-text-muted)", fontWeight: 400 }}>
                                      #{index + 1}
                                    </span>
                                  </div>
                                  <div style={{ fontSize: 12, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                                    {bak.device_name},{" "}
                                    {formatCountLabel(
                                      bak.file_count,
                                      lang,
                                      "file",
                                      "files",
                                      "файл",
                                      "файла",
                                      "файлов"
                                    )}
                                    , {formatBytes(bak.size_bytes)}
                                  </div>
                                </div>
                                <div className="ps-save-backup-actions">
                                  <button
                                    type="button"
                                    className={`ps-btn ps-btn-ghost ps-btn-sm ${isDiffExpanded ? "active" : ""}`}
                                    aria-expanded={isDiffExpanded}
                                    disabled={restoringBackupId !== null}
                                    onClick={() => {
                                      handleToggleCompareBackup(bak.backup_id).catch(() => {});
                                    }}
                                  >
                                    <FileDiff size={13} />
                                    <span>
                                      {isDiffExpanded
                                        ? t("saves.hideDiffBtn")
                                        : t("saves.compareBtn")}
                                    </span>
                                  </button>
                                  <button
                                    type="button"
                                    className="ps-btn ps-btn-sm"
                                    disabled={restoringBackupId !== null}
                                    onClick={() => {
                                      handleRestoreBackup(bak.backup_id).catch(() => {});
                                    }}
                                  >
                                    <RotateCcw size={13} />
                                    <span>
                                      {restoringBackupId === bak.backup_id
                                        ? t("saves.restoringBtn")
                                        : t("saves.restoreBtn")}
                                    </span>
                                  </button>
                                </div>
                              </div>

                              {isDiffExpanded && (
                                <div className="ps-save-diff-panel">
                                  {isDiffLoading ? (
                                    <div className="ps-save-diff-status-msg">
                                      {t("saves.diffLoading")}
                                    </div>
                                  ) : diffError ? (
                                    <div className="ps-save-diff-status-msg error">
                                      {diffError}
                                    </div>
                                  ) : diff ? (
                                    <>
                                      <div className="ps-save-diff-summary">
                                        <span className="ps-save-diff-pill added">
                                          +{diff.added_count} {t("saves.diffAdded")}
                                        </span>
                                        <span className="ps-save-diff-pill modified">
                                          ~{diff.modified_count} {t("saves.diffModified")}
                                        </span>
                                        <span className="ps-save-diff-pill removed">
                                          -{diff.removed_count} {t("saves.diffRemoved")}
                                        </span>
                                        <span className="ps-save-diff-pill unchanged">
                                          {diff.unchanged_count} {t("saves.diffUnchanged")}
                                        </span>
                                        <span className="ps-save-diff-size ps-mono">
                                          {t("saves.diffSizeLabel")}:{" "}
                                          {formatBytes(diff.current_total_bytes)} -&gt;{" "}
                                          {formatBytes(diff.backup_total_bytes)}
                                        </span>
                                      </div>

                                      {!hasDiffChanges ? (
                                        <div className="ps-save-diff-match">
                                          <CheckCircle2 size={14} strokeWidth={1.8} />
                                          <span>{t("saves.diffMatchesCurrent")}</span>
                                        </div>
                                      ) : (
                                        <div className="ps-save-diff-list">
                                          {changedFiles.map((file) => (
                                            <div
                                              key={`${file.status}-${file.rel_path}`}
                                              className="ps-save-diff-row"
                                            >
                                              <span
                                                className={`ps-save-diff-tag tag-${file.status}`}
                                              >
                                                {formatDiffStatusTag(file.status)}
                                              </span>
                                              <span
                                                className="ps-save-diff-path ps-mono"
                                                title={file.rel_path}
                                              >
                                                {file.rel_path}
                                              </span>
                                              <span className="ps-save-diff-bytes ps-mono">
                                                {file.status === "modified"
                                                  ? `${formatBytes(file.current_size_bytes)} -> ${formatBytes(file.backup_size_bytes)}`
                                                  : file.status === "added"
                                                    ? `+${formatBytes(file.backup_size_bytes)}`
                                                    : `-${formatBytes(file.current_size_bytes)}`}
                                              </span>
                                            </div>
                                          ))}
                                        </div>
                                      )}

                                      <div className="ps-save-diff-footer">
                                        <div className="ps-save-diff-safety">
                                          <ShieldCheck size={14} strokeWidth={1.8} />
                                          <span>{t("saves.diffSafetyNote")}</span>
                                        </div>
                                        <button
                                          type="button"
                                          className="ps-btn ps-btn-primary ps-btn-sm"
                                          disabled={restoringBackupId !== null}
                                          onClick={() => {
                                            handleRestoreBackup(bak.backup_id).catch(() => {});
                                          }}
                                        >
                                          <RotateCcw size={13} />
                                          <span>
                                            {restoringBackupId === bak.backup_id
                                              ? t("saves.restoringBtn")
                                              : t("saves.confirmRestoreBtn")}
                                          </span>
                                        </button>
                                      </div>
                                    </>
                                  ) : null}
                                </div>
                              )}
                            </div>
                          );
                        })}
                      </div>
                    )}
                  </div>
                </div>
              )}

              {tab === "trophies" && (
                <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
                  <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", flexWrap: "wrap", gap: 12 }}>
                    <div>
                      <div style={{ fontSize: 18, fontWeight: 400 }}>
                        {trophies
                          ? `${trophies.unlocked_count} / ${trophies.total_count} ${t("trophies.title")}`
                          : t("trophies.title")}
                      </div>
                      <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 2 }}>
                        {trophies && trophies.total_count > 0
                          ? `${Math.round((trophies.unlocked_count / Math.max(1, trophies.total_count)) * 100)}% ${t("hub.complete")}`
                          : t("props.noTrophiesTitle")}
                      </div>
                    </div>
                    <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                      <button
                        type="button"
                        className="ps-btn ps-btn-primary ps-btn-sm"
                        disabled={syncingTrophies}
                        onClick={handleSyncTrophies}
                      >
                        <RefreshCw size={13} />
                        <span>
                          {syncingTrophies
                            ? t("hub.syncing")
                            : t("props.syncAndFetchTrophies")}
                        </span>
                      </button>
                      {trophies?.trophies[0] && (
                        <button
                          type="button"
                          className="ps-btn ps-btn-sm"
                          onClick={() =>
                            onTriggerTrophyToast(
                              game.title,
                              trophies.trophies.find((item) => item.unlocked) ?? trophies.trophies[0]
                            )
                          }
                        >
                          <Sparkles size={13} />
                          <span>{t("props.previewToast")}</span>
                        </button>
                      )}
                    </div>
                  </div>

                  {!trophies || trophies.trophies.length === 0 ? (
                    <div style={{ fontSize: 14, color: "var(--ps-text-secondary)", padding: "8px 0" }}>
                      {t("props.noTrophiesTitle")}
                    </div>
                  ) : (
                    <div className="ps-row-list">
                      {trophies.trophies.map((trophy) => {
                        const pct = Math.min(
                          100,
                          Math.round(
                            (trophy.progress_current / Math.max(1, trophy.progress_target)) *
                              100
                          )
                        );
                        const isHiddenLocked = Boolean(trophy.hidden && !trophy.unlocked);
                        const isRevealed = Boolean(revealedTrophyIds[trophy.trophy_id]);
                        const isMasked = isHiddenLocked && !isRevealed;
                        const iconSrc = trophy.unlocked
                          ? trophy.icon_url
                          : (trophy.icon_gray_url ?? trophy.icon_url);
                        const rarityLabel = formatTrophyRarity(trophy.rarity_percent, true, lang);
                        return (
                          <div
                            key={trophy.trophy_id}
                            className="ps-row-item"
                            style={{ opacity: trophy.unlocked ? 1 : 0.72 }}
                          >
                            <div style={{ display: "flex", alignItems: "center", gap: 14, flex: 1, minWidth: 0 }}>
                              {isMasked ? (
                                <div className="ps-trophy-medal ps-trophy-hidden-medal">
                                  <EyeOff size={18} />
                                </div>
                              ) : (
                                <SafeImage
                                  src={iconSrc}
                                  alt={trophy.title}
                                  className={`ps-trophy-icon-img ${trophy.unlocked ? "" : "locked"}`}
                                  fallback={
                                    <div className={`ps-trophy-medal ps-trophy-${trophy.tier}`}>
                                      <Award size={20} />
                                    </div>
                                  }
                                />
                              )}
                              <div style={{ flex: 1, minWidth: 0 }}>
                                <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                                  <span style={{ fontWeight: 500, fontSize: 14.5 }}>
                                    {isMasked ? t("trophies.hiddenTrophy") : trophy.title}
                                  </span>
                                  <span style={{ fontSize: 12, color: "var(--ps-text-muted)" }}>
                                    <span>{formatTrophyTier(trophy.tier, lang)}</span>
                                    {rarityLabel ? `, ${rarityLabel}` : ""}
                                  </span>
                                </div>
                                {isMasked ? (
                                  <div className="ps-trophy-spoiler-veil" style={{ marginTop: 6 }}>
                                    <EyeOff size={12} strokeWidth={1.7} />
                                    <span>{t("trophies.hiddenDescHint")}</span>
                                  </div>
                                ) : (
                                  <div style={{ fontSize: 12.5, color: "var(--ps-text-secondary)", marginTop: 3 }}>
                                    {trophy.description}
                                  </div>
                                )}
                                {!trophy.unlocked && !isMasked && trophy.progress_target > 1 && (
                                  <div style={{ marginTop: 8, maxWidth: 260 }}>
                                    <div className="ps-progress-track">
                                      <div
                                        className="ps-progress-fill"
                                        style={{ width: `${pct}%` }}
                                      />
                                    </div>
                                    <div style={{ fontSize: 11, color: "var(--ps-text-muted)", marginTop: 3 }}>
                                      {trophy.progress_current} / {trophy.progress_target}
                                    </div>
                                  </div>
                                )}
                              </div>
                            </div>
                            <div style={{ display: "flex", flexDirection: "column", alignItems: "flex-end", gap: 6, flexShrink: 0 }}>
                              <div style={{ fontSize: 12, color: "var(--ps-text-secondary)", textAlign: "right" }}>
                                {trophy.unlocked
                                  ? formatDateTime(trophy.unlocked_at, lang)
                                  : isMasked
                                    ? t("trophies.hiddenTrophy")
                                    : t("props.locked")}
                              </div>
                              {isHiddenLocked && (
                                <button
                                  type="button"
                                  className="ps-trophy-spoiler-btn"
                                  onClick={() =>
                                    setRevealedTrophyIds((prev) => ({
                                      ...prev,
                                      [trophy.trophy_id]: !prev[trophy.trophy_id]
                                    }))
                                  }
                                >
                                  {isRevealed ? (
                                    <EyeOff size={12} strokeWidth={1.7} />
                                  ) : (
                                    <Eye size={12} strokeWidth={1.7} />
                                  )}
                                  <span>
                                    {isRevealed
                                      ? t("trophies.hideSpoiler")
                                      : t("trophies.revealSpoiler")}
                                  </span>
                                </button>
                              )}
                            </div>
                          </div>
                        );
                      })}
                    </div>
                  )}
                </div>
              )}

              {tab === "screenshots" && (
                <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
                  <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                    <span className="ps-label">
                      {t("media.title")} ({screenshots.length})
                    </span>
                    <button
                      type="button"
                      className="ps-btn ps-btn-primary ps-btn-sm"
                      onClick={handleImportScreenshot}
                    >
                      <Upload size={14} />
                      <span>{t("hub.importScreenshot")}</span>
                    </button>
                  </div>

                  {screenshots.length === 0 ? (
                    <div style={{ fontSize: 13.5, color: "var(--ps-text-secondary)", padding: "8px 0" }}>
                      {t("props.noScreenshotsCaptured")}
                    </div>
                  ) : (
                    <div style={{ display: "grid", gridTemplateColumns: "repeat(auto-fill, minmax(230px, 1fr))", gap: 14 }}>
                      {screenshots.map((shot) => (
                        <div
                          key={shot.screenshot_id}
                          style={{
                            borderRadius: 12,
                            overflow: "hidden",
                            background: "rgba(255,255,255,0.045)"
                          }}
                        >
                          <button
                            type="button"
                            style={{
                              border: "none",
                              padding: 0,
                              width: "100%",
                              height: 145,
                              cursor: "pointer",
                              display: "block",
                              background: "transparent"
                            }}
                            onClick={() => setLightboxShot(shot)}
                          >
                            <SafeImage
                              src={shot.preview_url}
                              alt={shot.caption}
                              style={{ width: "100%", height: "100%", objectFit: "cover" }}
                              fallback={
                                <div
                                  style={{
                                    width: "100%",
                                    height: "100%",
                                    display: "grid",
                                    placeItems: "center",
                                    color: "var(--ps-text-muted)",
                                    fontSize: 12
                                  }}
                                >
                                  {t("props.previewUnavailable")}
                                </div>
                              }
                            />
                          </button>
                          <div style={{ padding: "10px 12px", display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
                            <div style={{ minWidth: 0 }}>
                              <div style={{ fontSize: 13, fontWeight: 500, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                                {shot.caption}
                              </div>
                              <div style={{ fontSize: 11.5, color: "var(--ps-text-muted)" }}>
                                {shot.width}x{shot.height}, {formatBytes(shot.size_bytes)}
                              </div>
                            </div>
                            <button
                              type="button"
                              className="ps-btn ps-btn-ghost ps-btn-sm"
                              onClick={() => handleDeleteScreenshot(shot.screenshot_id)}
                              aria-label={t("props.deleteScreenshot")}
                            >
                              <Trash2 size={13} />
                            </button>
                          </div>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              )}

              {tab === "mods" && (() => {
                const enabledModsCount = installedMods.filter((m) => m.enabled).length;
                const conflictingModIds = new Set(
                  conflictReport?.conflicting_mod_ids ?? []
                );
                const totalConflicts = conflictReport?.total_conflicts ?? 0;
                const modsLocked = busyModId !== null || busyProfileId !== null;
                return (
                  <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
                    <div
                      style={{
                        display: "flex",
                        alignItems: "center",
                        justifyContent: "space-between",
                        gap: 10,
                        flexWrap: "wrap"
                      }}
                    >
                      <div className="ps-label">
                        {t("mods.title")} ({installedMods.length})
                      </div>
                      <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                        <button
                          type="button"
                          className="ps-btn ps-btn-primary ps-btn-sm"
                          disabled={installingMod}
                          onClick={() => {
                            handlePickLocalMod(false).catch(() => {});
                          }}
                        >
                          <Archive size={14} />
                          <span>{t("mods.installZip")}</span>
                        </button>
                        <button
                          type="button"
                          className="ps-btn ps-btn-sm"
                          disabled={installingMod}
                          onClick={() => {
                            handlePickLocalMod(true).catch(() => {});
                          }}
                        >
                          <FolderPlus size={14} />
                          <span>{t("mods.installFolder")}</span>
                        </button>
                      </div>
                    </div>

                    <div className="ps-mod-profiles">
                      <div className="ps-mod-profiles-head">
                        <div className="ps-mod-profiles-title">
                          <Layers size={14} strokeWidth={1.8} />
                          <span>{t("mods.profilesTitle")}</span>
                        </div>
                        <form
                          className="ps-mod-profile-form"
                          onSubmit={(event) => {
                            event.preventDefault();
                            handleSaveModProfile().catch(() => {});
                          }}
                        >
                          <input
                            className="ps-input ps-mod-profile-input"
                            value={profileNameInput}
                            maxLength={64}
                            disabled={savingProfile}
                            onChange={(event) => setProfileNameInput(event.target.value)}
                            placeholder={t("mods.profileNamePlaceholder")}
                            aria-label={t("mods.profileNamePlaceholder")}
                          />
                          <button
                            type="submit"
                            className="ps-btn ps-btn-sm"
                            disabled={savingProfile || !profileNameInput.trim()}
                          >
                            <BookmarkPlus size={13} />
                            <span>
                              {savingProfile
                                ? t("mods.savingProfile")
                                : t("mods.saveProfileBtn")}
                            </span>
                          </button>
                        </form>
                      </div>

                      {modProfiles.length === 0 ? (
                        <div className="ps-mod-profiles-empty">
                          {t("mods.profilesEmpty")}
                        </div>
                      ) : (
                        <div className="ps-mod-profiles-list">
                          {modProfiles.map((profile) => {
                            const isProfileBusy = busyProfileId === profile.profile_id;
                            const activeCount = profile.enabled_mod_ids.length;
                            return (
                              <div
                                key={profile.profile_id}
                                className="ps-mod-profile-pill"
                              >
                                <button
                                  type="button"
                                  className="ps-mod-profile-apply-btn"
                                  disabled={modsLocked}
                                  onClick={() => {
                                    handleApplyModProfile(profile).catch(() => {});
                                  }}
                                >
                                  <span className="ps-mod-profile-name">
                                    {profile.name}
                                  </span>
                                  <span className="ps-mod-profile-count">
                                    {isProfileBusy
                                      ? t("mods.applyingProfile")
                                      : `${activeCount} ${t("mods.activeShort")}`}
                                  </span>
                                </button>
                                <button
                                  type="button"
                                  className="ps-mod-profile-del-btn"
                                  disabled={modsLocked}
                                  aria-label={`${t("mods.deleteProfileAria")}: ${profile.name}`}
                                  title={t("mods.deleteProfileAria")}
                                  onClick={() => {
                                    handleDeleteModProfile(profile).catch(() => {});
                                  }}
                                >
                                  <X size={13} />
                                </button>
                              </div>
                            );
                          })}
                        </div>
                      )}
                    </div>

                    {pendingModPath && (
                      <div
                        className="ps-surface-block"
                        style={{ display: "flex", flexDirection: "column", gap: 12 }}
                      >
                        <div>
                          <div className="ps-label">{t("mods.selectedPath")}</div>
                          <div
                            className="ps-mono"
                            style={{
                              fontSize: 12,
                              color: "var(--ps-text-secondary)",
                              marginTop: 4,
                              wordBreak: "break-all"
                            }}
                          >
                            {pendingModPath}
                          </div>
                        </div>

                        <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 10 }}>
                          <div className="ps-field">
                            <label className="ps-label">{t("mods.modNameLabel")}</label>
                            <input
                              className="ps-input"
                              value={pendingModName}
                              onChange={(event) => setPendingModName(event.target.value)}
                              placeholder={t("mods.modNamePlaceholder")}
                            />
                          </div>
                          <div className="ps-field">
                            <label className="ps-label">{t("mods.targetSubdirLabel")}</label>
                            <input
                              className="ps-input ps-mono"
                              value={pendingModSubdir}
                              onChange={(event) => setPendingModSubdir(event.target.value)}
                              placeholder={t("mods.targetSubdirPlaceholder")}
                            />
                          </div>
                        </div>

                        <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
                          <button
                            type="button"
                            className="ps-btn ps-btn-ghost ps-btn-sm"
                            disabled={installingMod}
                            onClick={() => {
                              setPendingModPath(null);
                              setPendingModName("");
                              setPendingModSubdir("");
                            }}
                          >
                            {t("common.cancel")}
                          </button>
                          <button
                            type="button"
                            className="ps-btn ps-btn-primary ps-btn-sm"
                            disabled={installingMod}
                            onClick={() => {
                              handleConfirmInstallMod().catch(() => {});
                            }}
                          >
                            <span>
                              {installingMod ? t("mods.installing") : t("mods.installMod")}
                            </span>
                          </button>
                        </div>
                      </div>
                    )}

                    {totalConflicts > 0 ? (
                      <div className="ps-mod-conflict-banner">
                        <div className="ps-mod-conflict-banner-head">
                          <div className="ps-mod-conflict-summary">
                            <AlertTriangle size={16} strokeWidth={1.8} />
                            <div>
                              <div className="ps-mod-conflict-heading">
                                {formatCountLabel(
                                  totalConflicts,
                                  lang,
                                  "file conflict",
                                  "file conflicts",
                                  "конфликт файлов",
                                  "конфликта файлов",
                                  "конфликтов файлов"
                                )}{" "}
                                {t("mods.conflictsDetectedSuffix")}
                              </div>
                              <div className="ps-mod-conflict-sub">
                                {t("mods.conflictsBannerSub")}
                              </div>
                            </div>
                          </div>
                          <button
                            type="button"
                            className="ps-btn ps-btn-sm"
                            aria-expanded={conflictsExpanded}
                            onClick={() => setConflictsExpanded((prev) => !prev)}
                          >
                            <span>
                              {conflictsExpanded
                                ? t("mods.hideConflicts")
                                : t("mods.inspectConflicts")}
                            </span>
                            {conflictsExpanded ? (
                              <ChevronUp size={14} />
                            ) : (
                              <ChevronDown size={14} />
                            )}
                          </button>
                        </div>

                        {conflictsExpanded && conflictReport && (
                          <div className="ps-mod-conflict-list">
                            {conflictReport.conflicts.map((conflict) => (
                              <div
                                key={conflict.rel_path}
                                className="ps-mod-conflict-row"
                              >
                                <div className="ps-mod-conflict-row-main">
                                  <div className="ps-mono ps-mod-conflict-path">
                                    {conflict.rel_path}
                                  </div>
                                  <div className="ps-mod-conflict-meta">
                                    {t("mods.conflictModsPrefix")}:{" "}
                                    {conflict.mod_names.join(", ")}
                                  </div>
                                </div>
                                <span className="ps-mod-conflict-winner">
                                  {t("mods.conflictWinner")}: {conflict.winning_mod_name}
                                </span>
                              </div>
                            ))}
                          </div>
                        )}
                      </div>
                    ) : (
                      enabledModsCount >= 2 &&
                      conflictReport && (
                        <div className="ps-mod-no-conflicts-pill">
                          <CheckCircle2 size={14} strokeWidth={1.8} />
                          <span>{t("mods.noConflicts")}</span>
                        </div>
                      )
                    )}

                    {installedMods.length === 0 ? (
                      <div
                        className="ps-surface-block"
                        style={{ display: "flex", flexDirection: "column", gap: 6, padding: "18px 20px" }}
                      >
                        <div style={{ fontSize: 14.5, fontWeight: 500, color: "var(--ps-text)" }}>
                          {t("mods.emptyTitle")}
                        </div>
                        <div style={{ fontSize: 13, color: "var(--ps-text-secondary)", lineHeight: 1.55 }}>
                          {t("mods.emptyDesc")}
                        </div>
                      </div>
                    ) : (
                      <>
                        {installedMods.length > 1 && (
                          <div className="ps-mod-order-hint">
                            {t("mods.loadOrderHint")}
                          </div>
                        )}
                        <div className="ps-row-list">
                          {installedMods.map((mod, index) => {
                            const isBusy = busyModId === mod.mod_id;
                            const hasConflict = conflictingModIds.has(mod.mod_id);
                            const isFirst = index === 0;
                            const isLast = index === installedMods.length - 1;
                            const targetDisplay = mod.target_subdir.trim()
                              ? `${t("mods.targetPrefix")}: ${mod.target_subdir}`
                              : t("mods.gameRoot");
                            return (
                              <div key={mod.mod_id} className="ps-row-item ps-mod-row">
                                <div className="ps-mod-order-cluster">
                                  <div className="ps-mod-order-controls">
                                    <button
                                      type="button"
                                      className="ps-mod-order-btn"
                                      disabled={isFirst || modsLocked}
                                      aria-label={`${t("mods.moveUpAria")}: ${mod.name}`}
                                      title={t("mods.moveUpAria")}
                                      onClick={() => {
                                        handleReorderLocalMod(mod, "up").catch(() => {});
                                      }}
                                    >
                                      <ArrowUp size={13} />
                                    </button>
                                    <button
                                      type="button"
                                      className="ps-mod-order-btn"
                                      disabled={isLast || modsLocked}
                                      aria-label={`${t("mods.moveDownAria")}: ${mod.name}`}
                                      title={t("mods.moveDownAria")}
                                      onClick={() => {
                                        handleReorderLocalMod(mod, "down").catch(() => {});
                                      }}
                                    >
                                      <ArrowDown size={13} />
                                    </button>
                                  </div>
                                  <span className="ps-mod-rank-badge ps-mono">
                                    #{index + 1}
                                  </span>
                                </div>

                                <div style={{ minWidth: 0, flex: 1 }}>
                                  <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                                    <span style={{ fontWeight: 500, fontSize: 14.5 }}>
                                      {mod.name}
                                    </span>
                                    {mod.version && (
                                      <span style={{ fontSize: 12, color: "var(--ps-text-muted)" }}>
                                        v{mod.version}
                                      </span>
                                    )}
                                    <span style={{ fontSize: 11.5, color: "var(--ps-text-secondary)" }}>
                                      {mod.enabled ? t("mods.enabled") : t("mods.disabled")}
                                    </span>
                                    {hasConflict && (
                                      <span className="ps-mod-conflict-badge">
                                        <AlertTriangle size={11} strokeWidth={2} />
                                        <span>{t("mods.conflictBadge")}</span>
                                      </span>
                                    )}
                                  </div>
                                  <div
                                    className="ps-mono"
                                    style={{
                                      fontSize: 12,
                                      color: "var(--ps-text-muted)",
                                      marginTop: 4,
                                      overflow: "hidden",
                                      textOverflow: "ellipsis",
                                      whiteSpace: "nowrap"
                                    }}
                                    title={mod.install_path}
                                  >
                                    {targetDisplay}
                                  </div>
                                </div>

                                <div style={{ display: "flex", alignItems: "center", gap: 10, flexShrink: 0 }}>
                                  <button
                                    type="button"
                                    className={`ps-switch ${mod.enabled ? "on" : ""}`}
                                    disabled={modsLocked}
                                    onClick={() => {
                                      handleToggleLocalMod(mod).catch(() => {});
                                    }}
                                    aria-label={`${mod.name}`}
                                    aria-pressed={mod.enabled}
                                  />
                                  <button
                                    type="button"
                                    className="ps-btn ps-btn-ghost ps-btn-sm"
                                    disabled={modsLocked}
                                    onClick={() => {
                                      handleUninstallLocalMod(mod).catch(() => {});
                                    }}
                                  >
                                    <Trash2 size={13} />
                                    <span>{isBusy ? t("mods.removing") : t("mods.remove")}</span>
                                  </button>
                                </div>
                              </div>
                            );
                          })}
                        </div>
                      </>
                    )}
                  </div>
                );
              })()}

              {tab === "notes" && (
                <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
                  <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 10, flexWrap: "wrap" }}>
                    <div style={{ display: "flex", gap: 8 }}>
                      <button
                        type="button"
                        className={`ps-btn ps-btn-sm ${!notesPreview ? "ps-btn-primary" : ""}`}
                        onClick={() => setNotesPreview(false)}
                      >
                        {t("props.notesEdit")}
                      </button>
                      <button
                        type="button"
                        className={`ps-btn ps-btn-sm ${notesPreview ? "ps-btn-primary" : ""}`}
                        onClick={() => setNotesPreview(true)}
                      >
                        {t("props.notesPreview")}
                      </button>
                    </div>

                    <button
                      type="button"
                      className={`ps-btn ps-btn-sm ${isPinned ? "ps-btn-primary" : ""}`}
                      onClick={() => onTogglePinNotes(game, props.notes)}
                    >
                      <Pin size={13} />
                      <span>
                        {isPinned ? t("props.unpinNotes") : t("props.pinFloatingNotes")}
                      </span>
                    </button>
                  </div>

                  {notesPreview ? (
                    <div
                      className="ps-surface-block ps-selectable"
                      style={{ minHeight: 220, lineHeight: 1.65, fontSize: 14 }}
                    >
                      {renderSafeMarkdown(props.notes, t("props.notesEmpty"))}
                    </div>
                  ) : (
                    <textarea
                      className="ps-textarea"
                      style={{ minHeight: 220 }}
                      value={props.notes}
                      onChange={(event) =>
                        setProps({ ...props, notes: event.target.value })
                      }
                      placeholder={t("props.notesPlaceholder")}
                    />
                  )}
                </div>
              )}
            </>
          )}
        </div>

        <div className="ps-modal-footer">
          <button type="button" className="ps-btn ps-btn-ghost" onClick={onClose}>
            {t("common.close")}
          </button>
          {(tab === "general" || tab === "saves" || tab === "notes") && (
            <button
              type="button"
              className="ps-btn ps-btn-primary"
              disabled={saving || !props}
              onClick={handleSaveProperties}
            >
              <Save size={15} />
              <span>{saving ? t("settings.saving") : t("settings.saveChanges")}</span>
            </button>
          )}
        </div>
      </div>

      {lightboxShot && (
        <div
          className="ps-lightbox"
          onClick={(event) => {
            event.stopPropagation();
            setLightboxShot(null);
          }}
        >
          <SafeImage
            src={lightboxShot.preview_url}
            alt={lightboxShot.caption}
            onClick={(event) => event.stopPropagation()}
            fallback={
              <div
                className="ps-surface-block"
                onClick={(event) => event.stopPropagation()}
                style={{ padding: 32, color: "var(--ps-text-secondary)" }}
              >
                {t("props.unableLoadFullShot")}
              </div>
            }
          />
          <div style={{ display: "flex", alignItems: "center", gap: 14 }}>
            <span style={{ fontWeight: 500, fontSize: 15 }}>{lightboxShot.caption}</span>
            <span style={{ fontSize: 13, color: "var(--ps-text-secondary)" }}>
              {lightboxShot.width}x{lightboxShot.height},{" "}
              {formatDateTime(lightboxShot.captured_at, lang)}
            </span>
            <button
              type="button"
              className="ps-btn ps-btn-sm"
              onClick={() => setLightboxShot(null)}
            >
              {t("common.close")}
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
