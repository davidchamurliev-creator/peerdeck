import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import {
  AlertTriangle,
  Award,
  Camera,
  CloudUpload,
  FileText,
  Image,
  ImagePlus,
  Pin,
  Puzzle,
  RotateCcw,
  Save,
  Search,
  Settings2,
  Sparkles,
  Star,
  Trash2,
  Upload,
  X
} from "lucide-react";
import * as api from "../api/client";
import type {
  ArtworkCandidate,
  GameModView,
  GameProperties,
  GameTrophiesView,
  InstalledGameView,
  PropertiesTab,
  SaveBackupView,
  SaveConflictView,
  ScreenshotView,
  TrophyView
} from "../types/opendepot";
import { formatBytes, formatDateTime, getCoverGradient } from "../utils/format";
import { SafeImage } from "./SafeImage";

interface GamePropertiesModalProps {
  game: InstalledGameView | null;
  initialTab: PropertiesTab;
  pinnedNotesGameId: string | null;
  onClose: () => void;
  onUpdated: () => Promise<void>;
  onTogglePinNotes: (game: InstalledGameView, notes: string) => void;
  onNotesSaved?: (gameId: string, notes: string) => void;
  onTriggerTrophyToast: (gameTitle: string, trophy: TrophyView) => void;
  onNotify: (tone: "info" | "success" | "error", message: string) => void;
}

const PROTON_OPTIONS = [
  "Native",
  "Proton Experimental",
  "Proton 9.0",
  "GE-Proton 9-20"
];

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

function renderSafeMarkdown(markdown: string): ReactNode {
  const trimmed = markdown.trim();
  if (!trimmed) {
    return <div style={{ color: "#8fa3bf" }}>No notes written yet.</div>;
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
  onClose,
  onUpdated,
  onTogglePinNotes,
  onNotesSaved,
  onTriggerTrophyToast,
  onNotify
}: GamePropertiesModalProps) {
  const [tab, setTab] = useState<PropertiesTab>(initialTab);
  const [props, setProps] = useState<GameProperties | null>(null);
  const [collectionsInput, setCollectionsInput] = useState("");
  const [loading, setLoading] = useState(false);
  const [saving, setSaving] = useState(false);

  const [artQuery, setArtQuery] = useState("");
  const [artCandidates, setArtCandidates] = useState<ArtworkCandidate[]>([]);
  const [searchingArt, setSearchingArt] = useState(false);
  const [autoFetchingArt, setAutoFetchingArt] = useState(false);

  const [backups, setBackups] = useState<SaveBackupView[]>([]);
  const [syncingSaves, setSyncingSaves] = useState(false);
  const [saveConflict, setSaveConflict] = useState<SaveConflictView | null>(null);

  const [trophies, setTrophies] = useState<GameTrophiesView | null>(null);
  const [screenshots, setScreenshots] = useState<ScreenshotView[]>([]);
  const [lightboxShot, setLightboxShot] = useState<ScreenshotView | null>(null);
  const [mods, setMods] = useState<GameModView[]>([]);
  const [notesPreview, setNotesPreview] = useState(false);
  const loadRequestId = useRef(0);

  useEffect(() => {
    setTab(initialTab);
  }, [initialTab, game]);

  useEffect(() => {
    if (!lightboxShot) {
      return;
    }
    const handleLightboxEsc = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        setLightboxShot(null);
      }
    };
    window.addEventListener("keydown", handleLightboxEsc);
    return () => window.removeEventListener("keydown", handleLightboxEsc);
  }, [lightboxShot]);

  const loadAllForGame = useCallback(async (target: InstalledGameView) => {
    const reqId = loadRequestId.current + 1;
    loadRequestId.current = reqId;
    setLoading(true);
    try {
      const [loadedProps, loadedBackups, loadedTrophies, loadedShots, loadedMods] =
        await Promise.all([
          api.getGameProperties(target.source_id, target.game_id),
          api.listSaveBackups(target.game_id).catch(() => []),
          api.getGameTrophies(target.source_id, target.game_id).catch(() => null),
          api.listScreenshots(target.game_id).catch(() => []),
          api.listGameMods(target.source_id, target.game_id).catch(() => [])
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
      setMods(loadedMods);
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
  }, [onNotify]);

  useEffect(() => {
    if (game) {
      loadAllForGame(game);
    } else {
      setProps(null);
      setArtCandidates([]);
      setSaveConflict(null);
      setLightboxShot(null);
    }
  }, [game, loadAllForGame]);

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
        collections: parsedCollections
      });
      if (saved.is_local_share) {
        await api
          .updateLocalGame({
            game_id: saved.game_id,
            title: saved.title,
            version: saved.version,
            executable: saved.custom_executable || saved.executable,
            genres: parsedCollections.length > 0 ? parsedCollections : ["Local"],
            summary: saved.summary
          })
          .catch(() => {});
      }
      setProps(saved);
      onNotesSaved?.(saved.game_id, saved.notes);
      await onUpdated();
      onNotify("success", `Saved properties for ${saved.title}.`);
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Failed to save properties."
      );
    } finally {
      setSaving(false);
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
      onNotify("info", `${props.title} is no longer shared with friends.`);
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
      onNotify("success", `Auto-fetched ${top.provider} artwork for ${q}.`);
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

  const handleSyncSaves = async () => {
    setSyncingSaves(true);
    try {
      const res = await api.syncGameSaves(game.source_id, game.game_id);
      setBackups(res.backups);
      if (res.status === "conflict" && res.conflict) {
        setSaveConflict(res.conflict);
      } else {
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

  const handleResolveConflict = async (choice: "local" | "remote") => {
    try {
      const res = await api.resolveSaveConflict(game.game_id, choice);
      setSaveConflict(null);
      setBackups(res.backups);
      onNotify("success", res.message);
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Conflict resolution failed."
      );
    }
  };

  const handleRestoreBackup = async (backupId: string) => {
    try {
      const res = await api.restoreSaveBackup(game.game_id, backupId);
      setBackups(res.backups);
      onNotify("success", res.message);
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Restore failed."
      );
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
      onNotify("success", "Screenshot imported to Media Gallery.");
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
      onNotify("info", "Screenshot deleted.");
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Delete failed."
      );
    }
  };

  const handleToggleMod = async (mod: GameModView) => {
    try {
      const updated = await api.toggleGameMod(
        game.source_id,
        game.game_id,
        mod.mod_id,
        !mod.enabled
      );
      setMods((prev) =>
        prev.map((item) => (item.mod_id === updated.mod_id ? updated : item))
      );
      onNotify(
        "success",
        `${updated.name} ${updated.enabled ? "enabled" : "disabled"}.`
      );
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Unable to toggle mod."
      );
    }
  };

  const tabs: Array<{
    id: PropertiesTab;
    label: string;
    icon: typeof Settings2;
  }> = [
    { id: "general", label: "General", icon: Settings2 },
    { id: "artwork", label: "Artwork", icon: Image },
    { id: "saves", label: "Saves", icon: CloudUpload },
    { id: "trophies", label: "Trophies", icon: Award },
    { id: "screenshots", label: "Screenshots", icon: Camera },
    { id: "mods", label: "Mods", icon: Puzzle },
    { id: "notes", label: "Notes", icon: FileText }
  ];

  const isPinned = pinnedNotesGameId === game.game_id;

  return (
    <div className="ps-modal-backdrop" onClick={onClose}>
      <div
        className="ps-modal"
        onClick={(event) => event.stopPropagation()}
        role="dialog"
        aria-modal="true"
        aria-label={`${game.title} properties`}
      >
        <div className="ps-modal-header">
          <div>
            <h2 style={{ margin: 0, fontSize: 21, fontWeight: 800 }}>
              {game.title}
            </h2>
            <div style={{ fontSize: 12.5, color: "#8fa3bf", marginTop: 3 }}>
              Launch configuration, artwork, P2P saves, trophies, media, mods, and notes
            </div>
          </div>
          <button
            type="button"
            className="ps-icon-btn"
            onClick={onClose}
            aria-label="Close properties"
          >
            <X size={17} />
          </button>
        </div>

        <div style={{ padding: "12px 24px 0" }}>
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
        </div>

        <div className="ps-modal-body">
          {loading || !props ? (
            <div style={{ padding: 40, textAlign: "center", color: "#8fa3bf" }}>
              Loading game properties...
            </div>
          ) : (
            <>
              {tab === "general" && (
                <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
                  <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 12 }}>
                    <div className="ps-field">
                      <label className="ps-label">Display Title</label>
                      <input
                        className="ps-input"
                        value={props.title}
                        onChange={(event) =>
                          setProps({ ...props, title: event.target.value })
                        }
                      />
                    </div>
                    <div className="ps-field">
                      <label className="ps-label">Collections (comma separated)</label>
                      <input
                        className="ps-input"
                        value={collectionsInput}
                        onChange={(event) => setCollectionsInput(event.target.value)}
                        placeholder="Co-op Night, Backlog"
                      />
                    </div>
                  </div>

                  <div className="ps-field">
                    <label className="ps-label">Launch Options</label>
                    <input
                      className="ps-input ps-mono"
                      value={props.launch_options}
                      onChange={(event) =>
                        setProps({ ...props, launch_options: event.target.value })
                      }
                      placeholder="--skip-intro --fullscreen"
                    />
                  </div>

                  <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 12 }}>
                    <div className="ps-field">
                      <label className="ps-label">Environment Variables</label>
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
                      <label className="ps-label">Custom Executable</label>
                      <input
                        className="ps-input ps-mono"
                        value={props.custom_executable ?? ""}
                        onChange={(event) =>
                          setProps({
                            ...props,
                            custom_executable: event.target.value || null
                          })
                        }
                        placeholder={props.executable}
                      />
                    </div>
                  </div>

                  <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 12 }}>
                    <div className="ps-field">
                      <label className="ps-label">Compatibility / Proton (Linux)</label>
                      <select
                        className="ps-select"
                        value={props.proton_version ?? "Native"}
                        onChange={(event) =>
                          setProps({ ...props, proton_version: event.target.value })
                        }
                      >
                        {PROTON_OPTIONS.map((opt) => (
                          <option key={opt} value={opt}>
                            {opt}
                          </option>
                        ))}
                      </select>
                    </div>
                    <div className="ps-toggle-row" style={{ alignSelf: "end" }}>
                      <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                        <Star
                          size={16}
                          color={props.favorite ? "#fbbf24" : "#8fa3bf"}
                          fill={props.favorite ? "#fbbf24" : "none"}
                        />
                        <span style={{ fontWeight: 700, fontSize: 13.5 }}>
                          Favorite Game
                        </span>
                      </div>
                      <button
                        type="button"
                        className={`ps-switch ${props.favorite ? "on" : ""}`}
                        onClick={() =>
                          setProps({ ...props, favorite: !props.favorite })
                        }
                        aria-label="Toggle favorite"
                      />
                    </div>
                  </div>

                  {props.is_local_share && (
                    <div
                      className="ps-glass-card"
                      style={{
                        padding: 16,
                        display: "flex",
                        alignItems: "center",
                        justifyContent: "space-between",
                        gap: 12
                      }}
                    >
                      <div>
                        <div style={{ fontWeight: 700, fontSize: 14.5 }}>
                          Local Shared Release
                        </div>
                        <div style={{ fontSize: 12.5, color: "#8fa3bf", marginTop: 2 }}>
                          Edits above update your local catalog. Stop sharing at any time without deleting game files.
                        </div>
                      </div>
                      <button
                        type="button"
                        className="ps-btn ps-btn-danger ps-btn-sm"
                        onClick={handleUnshareLocal}
                      >
                        Unshare Game
                      </button>
                    </div>
                  )}
                </div>
              )}

              {tab === "artwork" && (
                <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
                  <div style={{ display: "grid", gridTemplateColumns: "180px 1fr", gap: 16 }}>
                    <div className="ps-glass-card" style={{ padding: 10 }}>
                      <div className="ps-label" style={{ marginBottom: 8 }}>
                        Cover Poster
                      </div>
                      <div
                        style={{
                          height: 210,
                          borderRadius: 12,
                          overflow: "hidden",
                          background: "rgba(255,255,255,0.05)",
                          display: "grid",
                          placeItems: "center"
                        }}
                      >
                        <SafeImage
                          src={props.cover_url}
                          alt="Cover preview"
                          style={{ width: "100%", height: "100%", objectFit: "cover" }}
                          fallback={
                            <span style={{ fontSize: 12, color: "#8fa3bf" }}>
                              No Cover
                            </span>
                          }
                        />
                      </div>
                    </div>

                    <div className="ps-glass-card" style={{ padding: 10 }}>
                      <div className="ps-label" style={{ marginBottom: 8 }}>
                        Full-Bleed Hero Backdrop
                      </div>
                      <div
                        style={{
                          height: 210,
                          borderRadius: 12,
                          overflow: "hidden",
                          background: "rgba(255,255,255,0.05)",
                          display: "grid",
                          placeItems: "center"
                        }}
                      >
                        <SafeImage
                          src={props.hero_url}
                          alt="Hero preview"
                          style={{ width: "100%", height: "100%", objectFit: "cover" }}
                          fallback={
                            <span style={{ fontSize: 12, color: "#8fa3bf" }}>
                              No Hero Art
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
                        {autoFetchingArt ? "Auto-Fetching..." : "Auto-Fetch Best Match"}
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
                      placeholder="Search Steam Store or SteamGridDB..."
                    />
                    <button
                      type="button"
                      className="ps-btn ps-btn-cyan"
                      disabled={searchingArt}
                      onClick={handleSearchArt}
                    >
                      <Search size={14} />
                      <span>{searchingArt ? "Searching..." : "Search Artwork"}</span>
                    </button>
                    <button
                      type="button"
                      className="ps-btn"
                      onClick={() => handleUploadCustomArt("cover")}
                    >
                      <Upload size={14} />
                      <span>Upload Custom Cover</span>
                    </button>
                    <button
                      type="button"
                      className="ps-btn"
                      onClick={() => handleUploadCustomArt("hero")}
                    >
                      <ImagePlus size={14} />
                      <span>Upload Custom Hero</span>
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
                                {cand.provider}
                              </div>
                              <div style={{ fontSize: 11, color: "#8fa3bf" }}>
                                Click to apply Cover and Hero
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
                <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
                  <div className="ps-field">
                    <label className="ps-label">Save Folder Path</label>
                    <div style={{ display: "flex", gap: 8 }}>
                      <input
                        className="ps-input ps-mono"
                        value={props.save_folder_path}
                        onChange={(event) =>
                          setProps({ ...props, save_folder_path: event.target.value })
                        }
                        placeholder="~/.local/share/game/saves"
                      />
                      <button
                        type="button"
                        className="ps-btn ps-btn-cyan"
                        disabled={syncingSaves}
                        onClick={handleSyncSaves}
                      >
                        <CloudUpload size={15} />
                        <span>{syncingSaves ? "Syncing..." : "Sync Saves Now"}</span>
                      </button>
                    </div>
                  </div>

                  {saveConflict && (
                    <div
                      className="ps-glass-card"
                      style={{
                        borderColor: "rgba(251, 191, 36, 0.55)",
                        background: "rgba(120, 53, 15, 0.28)",
                        display: "flex",
                        flexDirection: "column",
                        gap: 14
                      }}
                    >
                      <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
                        <AlertTriangle size={20} color="#fbbf24" />
                        <div>
                          <div style={{ fontWeight: 800, fontSize: 15 }}>
                            Save Conflict Detected
                          </div>
                          <div style={{ fontSize: 12.5, color: "#fde68a" }}>
                            Choose which save snapshot to keep. The other version is safely archived in Rolling Backups.
                          </div>
                        </div>
                      </div>

                      <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 12 }}>
                        <div className="ps-glass-card" style={{ padding: 14 }}>
                          <div className="ps-label">This PC (Local)</div>
                          <div style={{ fontWeight: 700, marginTop: 6 }}>
                            {formatDateTime(saveConflict.local_updated_at)}
                          </div>
                          <div style={{ fontSize: 12.5, color: "#8fa3bf", margin: "4px 0 12px" }}>
                            Size: {formatBytes(saveConflict.local_size_bytes)}
                          </div>
                          <button
                            type="button"
                            className="ps-btn ps-btn-primary ps-btn-sm"
                            onClick={() => handleResolveConflict("local")}
                          >
                            Keep Local Save
                          </button>
                        </div>

                        <div className="ps-glass-card" style={{ padding: 14 }}>
                          <div className="ps-label">{saveConflict.remote_device_name}</div>
                          <div style={{ fontWeight: 700, marginTop: 6 }}>
                            {formatDateTime(saveConflict.remote_updated_at)}
                          </div>
                          <div style={{ fontSize: 12.5, color: "#8fa3bf", margin: "4px 0 12px" }}>
                            Size: {formatBytes(saveConflict.remote_size_bytes)}
                          </div>
                          <button
                            type="button"
                            className="ps-btn ps-btn-cyan ps-btn-sm"
                            onClick={() => handleResolveConflict("remote")}
                          >
                            Use Remote Save
                          </button>
                        </div>
                      </div>
                    </div>
                  )}

                  <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
                    <div className="ps-label">
                      Rolling Backups (Up to 5 Snapshots)
                    </div>
                    {backups.length === 0 ? (
                      <div className="ps-glass-card" style={{ padding: 16, fontSize: 13, color: "#8fa3bf" }}>
                        No save backups captured yet. Click Sync Saves Now to create your first snapshot.
                      </div>
                    ) : (
                      backups.map((bak) => (
                        <div
                          key={bak.backup_id}
                          className="ps-glass-card"
                          style={{
                            padding: 14,
                            display: "flex",
                            alignItems: "center",
                            justifyContent: "space-between",
                            gap: 12
                          }}
                        >
                          <div>
                            <div style={{ fontWeight: 700, fontSize: 14 }}>
                              {formatDateTime(bak.created_at)}
                            </div>
                            <div style={{ fontSize: 12, color: "#8fa3bf", marginTop: 2 }}>
                              {bak.device_name}, {bak.file_count} files, {formatBytes(bak.size_bytes)}
                            </div>
                          </div>
                          <button
                            type="button"
                            className="ps-btn ps-btn-sm"
                            onClick={() => handleRestoreBackup(bak.backup_id)}
                          >
                            <RotateCcw size={13} />
                            <span>Restore</span>
                          </button>
                        </div>
                      ))
                    )}
                  </div>
                </div>
              )}

              {tab === "trophies" && !trophies && (
                <div className="ps-glass-card" style={{ padding: 20, fontSize: 13.5, color: "#8fa3bf" }}>
                  No trophy definitions available for this title yet.
                </div>
              )}

              {tab === "trophies" && trophies && (
                <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
                  <div
                    className="ps-glass-card"
                    style={{
                      padding: 16,
                      display: "flex",
                      alignItems: "center",
                      justifyContent: "space-between",
                      flexWrap: "wrap",
                      gap: 12
                    }}
                  >
                    <div>
                      <div style={{ fontSize: 18, fontWeight: 800 }}>
                        {trophies.unlocked_count} / {trophies.total_count} Trophies Unlocked
                      </div>
                      <div style={{ fontSize: 12.5, color: "#8fa3bf", marginTop: 2 }}>
                        {Math.round(
                          (trophies.unlocked_count / Math.max(1, trophies.total_count)) * 100
                        )}
                        % Completion
                      </div>
                    </div>
                    {trophies.trophies[0] && (
                      <button
                        type="button"
                        className="ps-btn ps-btn-cyan ps-btn-sm"
                        onClick={() =>
                          onTriggerTrophyToast(
                            game.title,
                            trophies.trophies.find((t) => t.unlocked) ?? trophies.trophies[0]
                          )
                        }
                      >
                        <Sparkles size={14} />
                        <span>Preview Trophy Toast</span>
                      </button>
                    )}
                  </div>

                  <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
                    {trophies.trophies.map((trophy) => {
                      const pct = Math.min(
                        100,
                        Math.round(
                          (trophy.progress_current / Math.max(1, trophy.progress_target)) *
                            100
                        )
                      );
                      return (
                        <div
                          key={trophy.trophy_id}
                          className="ps-glass-card"
                          style={{
                            padding: 14,
                            display: "flex",
                            alignItems: "center",
                            gap: 14,
                            opacity: trophy.unlocked ? 1 : 0.72
                          }}
                        >
                          <div className={`ps-trophy-medal ps-trophy-${trophy.tier}`}>
                            <Award size={22} />
                          </div>
                          <div style={{ flex: 1, minWidth: 0 }}>
                            <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                              <span style={{ fontWeight: 700, fontSize: 14.5 }}>
                                {trophy.title}
                              </span>
                              <span className="ps-pill" style={{ fontSize: 11, textTransform: "capitalize" }}>
                                {trophy.tier}
                              </span>
                              <span style={{ fontSize: 11.5, color: "#8fa3bf" }}>
                                {trophy.rarity_percent}% rarity
                              </span>
                            </div>
                            <div style={{ fontSize: 12.5, color: "#cbd5e1", marginTop: 3 }}>
                              {trophy.description}
                            </div>
                            {!trophy.unlocked && trophy.progress_target > 1 && (
                              <div style={{ marginTop: 8 }}>
                                <div className="ps-progress-track">
                                  <div
                                    className="ps-progress-fill"
                                    style={{ width: `${pct}%` }}
                                  />
                                </div>
                                <div style={{ fontSize: 11, color: "#8fa3bf", marginTop: 3 }}>
                                  {trophy.progress_current} / {trophy.progress_target}
                                </div>
                              </div>
                            )}
                          </div>
                          <div style={{ fontSize: 12, color: trophy.unlocked ? "#a7f3d0" : "#8fa3bf", textAlign: "right" }}>
                            {trophy.unlocked
                              ? formatDateTime(trophy.unlocked_at)
                              : "Locked"}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </div>
              )}

              {tab === "screenshots" && (
                <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
                  <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                    <span className="ps-label">
                      Media Gallery ({screenshots.length} captures)
                    </span>
                    <button
                      type="button"
                      className="ps-btn ps-btn-cyan ps-btn-sm"
                      onClick={handleImportScreenshot}
                    >
                      <Upload size={14} />
                      <span>Import Screenshot</span>
                    </button>
                  </div>

                  {screenshots.length === 0 ? (
                    <div className="ps-glass-card" style={{ padding: 20, fontSize: 13.5, color: "#8fa3bf" }}>
                      No screenshots captured yet. Import an image to build your gallery.
                    </div>
                  ) : (
                    <div
                      style={{
                        display: "grid",
                        gridTemplateColumns: "repeat(auto-fill, minmax(240px, 1fr))",
                        gap: 14
                      }}
                    >
                      {screenshots.map((shot) => (
                        <div
                          key={shot.screenshot_id}
                          className="ps-glass-card"
                          style={{ padding: 0, overflow: "hidden" }}
                        >
                          <button
                            type="button"
                            style={{
                              border: "none",
                              padding: 0,
                              width: "100%",
                              height: 150,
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
                                    background: "rgba(255,255,255,0.05)",
                                    color: "#8fa3bf",
                                    fontSize: 12
                                  }}
                                >
                                  Preview unavailable
                                </div>
                              }
                            />
                          </button>
                          <div
                            style={{
                              padding: "10px 12px",
                              display: "flex",
                              alignItems: "center",
                              justifyContent: "space-between",
                              gap: 8
                            }}
                          >
                            <div style={{ minWidth: 0 }}>
                              <div
                                style={{
                                  fontSize: 13,
                                  fontWeight: 700,
                                  overflow: "hidden",
                                  textOverflow: "ellipsis",
                                  whiteSpace: "nowrap"
                                }}
                              >
                                {shot.caption}
                              </div>
                              <div style={{ fontSize: 11.5, color: "#8fa3bf" }}>
                                {shot.width}x{shot.height}, {formatBytes(shot.size_bytes)}
                              </div>
                            </div>
                            <button
                              type="button"
                              className="ps-btn ps-btn-danger ps-btn-sm"
                              onClick={() => handleDeleteScreenshot(shot.screenshot_id)}
                              aria-label="Delete screenshot"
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

              {tab === "mods" && (
                <div style={{ display: "flex", flexDirection: "column", gap: 12 }}>
                  <div className="ps-label">Installed Manifest Mods ({mods.length})</div>
                  {mods.length === 0 ? (
                    <div className="ps-glass-card" style={{ padding: 18, fontSize: 13.5, color: "#8fa3bf" }}>
                      No mods published in this game's manifest yet.
                    </div>
                  ) : (
                    mods.map((mod) => (
                      <div
                        key={mod.mod_id}
                        className="ps-glass-card"
                        style={{
                          padding: 15,
                          display: "flex",
                          alignItems: "center",
                          justifyContent: "space-between",
                          gap: 14
                        }}
                      >
                        <div>
                          <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                            <span style={{ fontWeight: 700, fontSize: 14.5 }}>
                              {mod.name}
                            </span>
                            <span className="ps-pill">v{mod.version}</span>
                            <span style={{ fontSize: 12, color: "#8fa3bf" }}>
                              by {mod.author}
                            </span>
                          </div>
                          <div style={{ fontSize: 12.5, color: "#cbd5e1", marginTop: 4 }}>
                            {mod.description}
                          </div>
                          <div style={{ fontSize: 11.5, color: "#8fa3bf", marginTop: 4 }}>
                            {formatBytes(mod.size_bytes)}
                          </div>
                        </div>
                        <button
                          type="button"
                          className={`ps-switch ${mod.enabled ? "on" : ""}`}
                          onClick={() => handleToggleMod(mod)}
                          aria-label={`Toggle ${mod.name}`}
                        />
                      </div>
                    ))
                  )}
                </div>
              )}

              {tab === "notes" && (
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
                    <div className="ps-tabs-bar">
                      <button
                        type="button"
                        className={`ps-tab-btn ${!notesPreview ? "active" : ""}`}
                        onClick={() => setNotesPreview(false)}
                      >
                        Edit Markdown
                      </button>
                      <button
                        type="button"
                        className={`ps-tab-btn ${notesPreview ? "active" : ""}`}
                        onClick={() => setNotesPreview(true)}
                      >
                        Preview
                      </button>
                    </div>

                    <button
                      type="button"
                      className={`ps-btn ps-btn-sm ${isPinned ? "ps-btn-cyan" : ""}`}
                      onClick={() => onTogglePinNotes(game, props.notes)}
                    >
                      <Pin size={14} />
                      <span>
                        {isPinned ? "Unpin Floating Notes" : "Pin Floating Notes"}
                      </span>
                    </button>
                  </div>

                  {notesPreview ? (
                    <div
                      className="ps-glass-card selectable"
                      style={{ minHeight: 220, lineHeight: 1.65, fontSize: 14 }}
                    >
                      {renderSafeMarkdown(props.notes)}
                    </div>
                  ) : (
                    <textarea
                      className="ps-textarea"
                      style={{ minHeight: 220 }}
                      value={props.notes}
                      onChange={(event) =>
                        setProps({ ...props, notes: event.target.value })
                      }
                      placeholder="# Build Notes&#10;- Keep track of quests, loadouts, or co-op goals"
                    />
                  )}
                </div>
              )}
            </>
          )}
        </div>

        <div className="ps-modal-footer">
          <button type="button" className="ps-btn" onClick={onClose}>
            Close
          </button>
          {(tab === "general" || tab === "saves" || tab === "notes") && (
            <button
              type="button"
              className="ps-btn ps-btn-primary"
              disabled={saving || !props}
              onClick={handleSaveProperties}
            >
              <Save size={15} />
              <span>{saving ? "Saving..." : "Save Changes"}</span>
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
                className="ps-glass-card"
                onClick={(event) => event.stopPropagation()}
                style={{ padding: 32, color: "#8fa3bf" }}
              >
                Unable to load full-resolution screenshot.
              </div>
            }
          />
          <div style={{ display: "flex", alignItems: "center", gap: 14 }}>
            <span style={{ fontWeight: 700, fontSize: 15 }}>{lightboxShot.caption}</span>
            <span style={{ fontSize: 13, color: "#8fa3bf" }}>
              {lightboxShot.width}x{lightboxShot.height}, {formatDateTime(lightboxShot.captured_at)}
            </span>
            <button
              type="button"
              className="ps-btn ps-btn-sm"
              onClick={() => setLightboxShot(null)}
            >
              Close Lightbox
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
