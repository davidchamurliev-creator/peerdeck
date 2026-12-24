import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowDownToLine,
  ArrowUpCircle,
  Award,
  CheckCircle2,
  ChevronLeft,
  ChevronRight,
  Clock,
  CloudUpload,
  ExternalLink,
  Eye,
  EyeOff,
  FileText,
  Film,
  History,
  Newspaper,
  Pencil,
  Pin,
  Plus,
  Puzzle,
  RefreshCw,
  Save,
  ShieldAlert,
  ShieldCheck,
  Star,
  Users,
  X
} from "lucide-react";
import * as api from "../api/client";
import type {
  GameDetailView,
  GameModView,
  GameNewsItemView,
  GameProperties,
  GameSessionHistoryView,
  GameSwarmStatusView,
  GameTrophiesView,
  GameUpdateNoticeView,
  InstalledGameView,
  PlayStatus,
  PlaytimeAnalyticsView,
  PropertiesTab,
  SaveBackupView,
  ScreenshotView,
  SocialStateView,
  TrophyTier
} from "../types/opendepot";
import {
  formatCountLabel,
  formatDateOnly,
  formatDateTime,
  formatHubPlaytime,
  formatRelativeDate,
  formatSessionDuration,
  formatTrophyRarity,
  getCoverGradient
} from "../utils/format";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import {
  smoothScrollContainerTo,
  smoothScrollHorizontalTo
} from "../utils/smoothScroll";
import { playConfirmChime, playFocusTick } from "../utils/sound";
import type {
  LocalOverlayHandlers,
  NavigationHandlers,
  UnifiedGameItem
} from "./HomeView";
import { SafeImage } from "./SafeImage";

interface GameHubSectionProps {
  game: UnifiedGameItem;
  isFocused: boolean;
  suspended?: boolean;
  activeVisualRow: number;
  hubScrolled: boolean;
  updateNotice?: GameUpdateNoticeView | null;
  social: SocialStateView | null;
  pinnedNotesGameId: string | null;
  hubRefreshVersion: number;
  canvasRef: React.RefObject<HTMLDivElement | null>;
  lang?: ResolvedUiLanguage;
  onRegisterLocalOverlay: (handlers: LocalOverlayHandlers | null) => void;
  onRegisterHubNav?: (handlers: NavigationHandlers | null) => void;
  onFocusRowChange?: (rowIndex: number) => void;
  onExitToHero: () => void;
  onViewUpdateInStore?: (title: string) => void;
  onStartGameUpdate?: (notice: GameUpdateNoticeView) => Promise<void> | void;
  onOpenProperties: (game: InstalledGameView, tab: PropertiesTab) => void;
  onOpenFriends: () => void;
  onOpenTrophiesShowcase?: () => void;
  onVerifyGame: (game: InstalledGameView) => Promise<void>;
  onOpenTrustDetail: (sourceId: string, gameId: string) => Promise<void>;
  onTogglePinNotes: (game: InstalledGameView, notes?: string) => void;
  onNotesSaved?: (gameId: string, notes: string) => void;
  onNotify: (tone: "info" | "success" | "error", message: string) => void;
}

function tierClassName(tier: TrophyTier): string {
  switch (tier) {
    case "platinum":
      return "ps-trophy-platinum";
    case "gold":
      return "ps-trophy-gold";
    case "silver":
      return "ps-trophy-silver";
    default:
      return "ps-trophy-bronze";
  }
}

function sanitizeNewsText(raw: string): string {
  return raw
    .replace(/\[img\][\s\S]*?\[\/img\]/gi, " ")
    .replace(/\[url=[^\]]*\]/gi, "")
    .replace(/\[\/?[^\]]+\]/g, " ")
    .replace(/<br\s*\/?>/gi, "\n")
    .replace(/<\/p>/gi, "\n\n")
    .replace(/<\/li>/gi, "\n")
    .replace(/<li[^>]*>/gi, "- ")
    .replace(/<[^>]+>/g, " ")
    .replace(/&nbsp;/gi, " ")
    .replace(/&amp;/gi, "&")
    .replace(/&lt;/gi, "<")
    .replace(/&gt;/gi, ">")
    .replace(/&quot;/gi, '"')
    .replace(/&#39;/gi, "'")
    .replace(/[\u00b7\u2022]/g, ",")
    .replace(/[\u2013\u2014]/g, "-")
    .replace(/\r\n?/g, "\n")
    .replace(/[ \t]+\n/g, "\n")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

function buildNewsSnippet(raw: string): string {
  return sanitizeNewsText(raw).replace(/\s+/g, " ").slice(0, 220);
}

function buildNewsParagraphs(raw: string): string[] {
  const cleaned = sanitizeNewsText(raw);
  if (!cleaned) {
    return [];
  }
  return cleaned
    .split(/\n{2,}/)
    .map((part) => part.trim())
    .filter(Boolean);
}

function formatUnixRelative(
  dateUnix: number,
  lang: ResolvedUiLanguage
): string {
  if (!Number.isFinite(dateUnix) || dateUnix <= 0) {
    return "";
  }
  return formatRelativeDate(new Date(dateUnix * 1000).toISOString(), lang);
}

function formatUnixDateTime(
  dateUnix: number,
  lang: ResolvedUiLanguage
): string {
  if (!Number.isFinite(dateUnix) || dateUnix <= 0) {
    return "";
  }
  return formatDateTime(new Date(dateUnix * 1000).toISOString(), lang);
}

function isSafeHttpsUrl(raw: string): boolean {
  try {
    const parsed = new URL(raw);
    return parsed.protocol === "https:";
  } catch {
    return false;
  }
}

function normalizeTitleLookup(title: string): string {
  return title
    .toLowerCase()
    .replace(/[^a-z0-9\s]/g, " ")
    .replace(/\s+/g, " ")
    .trim();
}

function formatPlayStatusLabel(
  status: PlayStatus,
  t: ReturnType<typeof createTranslator>
): string {
  switch (status) {
    case "playing":
      return t("status.playing");
    case "backlog":
      return t("status.backlog");
    case "completed":
      return t("status.completed");
    case "perfect":
      return t("status.perfect");
    case "dropped":
      return t("status.dropped");
    default:
      return "";
  }
}

export function GameHubSection({
  game,
  isFocused,
  suspended = false,
  activeVisualRow,
  hubScrolled,
  updateNotice = null,
  social,
  pinnedNotesGameId,
  hubRefreshVersion,
  canvasRef,
  lang = "en",
  onRegisterLocalOverlay,
  onRegisterHubNav,
  onFocusRowChange,
  onExitToHero,
  onViewUpdateInStore,
  onStartGameUpdate,
  onOpenProperties,
  onOpenFriends,
  onOpenTrophiesShowcase,
  onVerifyGame,
  onOpenTrustDetail,
  onTogglePinNotes,
  onNotesSaved,
  onNotify
}: GameHubSectionProps) {
  const t = createTranslator(lang);
  const [loading, setLoading] = useState(true);
  const [detail, setDetail] = useState<GameDetailView | null>(null);
  const [properties, setProperties] = useState<GameProperties | null>(null);
  const [trophies, setTrophies] = useState<GameTrophiesView | null>(null);
  const [screenshots, setScreenshots] = useState<ScreenshotView[]>([]);
  const [mods, setMods] = useState<GameModView[]>([]);
  const [backups, setBackups] = useState<SaveBackupView[]>([]);
  const [swarmStatus, setSwarmStatus] = useState<GameSwarmStatusView | null>(null);
  const [playtimeAnalytics, setPlaytimeAnalytics] =
    useState<PlaytimeAnalyticsView | null>(null);
  const [sessionHistory, setSessionHistory] =
    useState<GameSessionHistoryView | null>(null);
  const [revealedTrophyIds, setRevealedTrophyIds] = useState<
    Record<string, boolean>
  >({});
  const [newsItems, setNewsItems] = useState<GameNewsItemView[]>([]);
  const [activeNewsItem, setActiveNewsItem] = useState<GameNewsItemView | null>(null);
  const [hubTrailerUrl, setHubTrailerUrl] = useState<string | null>(null);
  const [hubTrailerOpen, setHubTrailerOpen] = useState(false);
  const [hubTrailerError, setHubTrailerError] = useState(false);
  const [syncingSaves, setSyncingSaves] = useState(false);
  const [syncingTrophies, setSyncingTrophies] = useState(false);
  const [updatingNow, setUpdatingNow] = useState(false);
  const [togglingModId, setTogglingModId] = useState<string | null>(null);
  const [lightboxIndex, setLightboxIndex] = useState<number | null>(null);
  const [editingQuickNote, setEditingQuickNote] = useState(false);
  const [quickNoteDraft, setQuickNoteDraft] = useState("");
  const [savingQuickNote, setSavingQuickNote] = useState(false);
  const [focusedRow, setFocusedRow] = useState(0);
  const [focusedCard, setFocusedCard] = useState(0);

  const rowRefs = useRef<Array<HTMLElement | null>>([]);
  const railRefs = useRef<Array<HTMLDivElement | null>>([]);
  const cardRefs = useRef<Array<Array<HTMLElement | null>>>([]);
  const hubTrailerVideoRef = useRef<HTMLVideoElement | null>(null);
  const quickNoteTextareaRef = useRef<HTMLTextAreaElement | null>(null);
  const prevGameKeyRef = useRef<string | null>(null);
  const newsLoadedKeyRef = useRef<string | null>(null);
  const wasFocusedRef = useRef(false);
  const activeGameKeyRef = useRef<string>(game.key);
  activeGameKeyRef.current = game.key;

  const setCardRef = useCallback(
    (rowIdx: number, cardIdx: number, el: HTMLElement | null) => {
      if (!cardRefs.current[rowIdx]) {
        cardRefs.current[rowIdx] = [];
      }
      cardRefs.current[rowIdx][cardIdx] = el;
    },
    []
  );

  const scrollRowIntoFocalZone = useCallback(
    (rowIdx: number) => {
      const canvas = canvasRef.current;
      const rowEl = rowRefs.current[rowIdx];
      if (!canvas || !rowEl) {
        return;
      }
      const canvasRect = canvas.getBoundingClientRect();
      const rowRect = rowEl.getBoundingClientRect();
      const rowTopInCanvas = rowRect.top - canvasRect.top + canvas.scrollTop;
      const focalOffset = Math.round(
        Math.min(98, Math.max(82, canvas.clientHeight * 0.11))
      );
      smoothScrollContainerTo(canvas, Math.max(0, rowTopInCanvas - focalOffset), 420);
    },
    [canvasRef]
  );

  const scrollCardIntoHorizontalView = useCallback((rowIdx: number, cardIdx: number) => {
    const rail = railRefs.current[rowIdx];
    const card = cardRefs.current[rowIdx]?.[cardIdx];
    if (!rail || !card) {
      return;
    }
    const railRect = rail.getBoundingClientRect();
    const cardRect = card.getBoundingClientRect();
    const margin = 36;
    if (cardRect.left < railRect.left + margin) {
      const delta = cardRect.left - (railRect.left + margin);
      smoothScrollHorizontalTo(rail, rail.scrollLeft + delta, 280);
    } else if (cardRect.right > railRect.right - margin) {
      const delta = cardRect.right - (railRect.right - margin);
      smoothScrollHorizontalTo(rail, rail.scrollLeft + delta, 280);
    }
  }, []);

  const glideCardIfClipped = useCallback(
    (rowIdx: number, cardIdx: number) => {
      const rail = railRefs.current[rowIdx];
      const card = cardRefs.current[rowIdx]?.[cardIdx];
      if (!rail || !card || rail.scrollWidth <= rail.clientWidth + 2) {
        return;
      }
      const railRect = rail.getBoundingClientRect();
      const cardRect = card.getBoundingClientRect();
      if (
        cardRect.right > railRect.right - 12 ||
        cardRect.left < railRect.left + 12
      ) {
        scrollCardIntoHorizontalView(rowIdx, cardIdx);
      }
    },
    [scrollCardIntoHorizontalView]
  );

  const handleCardHover = useCallback(
    (rowIdx: number, cardIdx: number) => {
      if (isFocused) {
        setFocusedRow(rowIdx);
        setFocusedCard(cardIdx);
      }
      glideCardIfClipped(rowIdx, cardIdx);
    },
    [isFocused, glideCardIfClipped]
  );

  useEffect(() => {
    let active = true;
    const requestGameKey = game.key;
    const gameChanged = prevGameKeyRef.current !== requestGameKey;
    prevGameKeyRef.current = requestGameKey;

    if (gameChanged) {
      setLoading(true);
      setDetail(null);
      setProperties(null);
      setTrophies(null);
      setScreenshots([]);
      setMods([]);
      setBackups([]);
      setSwarmStatus(null);
      setPlaytimeAnalytics(null);
      setSessionHistory(null);
      setRevealedTrophyIds({});
      setNewsItems([]);
      setActiveNewsItem(null);
      if (hubTrailerVideoRef.current) {
        hubTrailerVideoRef.current.pause();
      }
      setHubTrailerUrl(null);
      setHubTrailerOpen(false);
      setHubTrailerError(false);
      newsLoadedKeyRef.current = null;
      setSyncingSaves(false);
      setSyncingTrophies(false);
      setTogglingModId(null);
      setLightboxIndex(null);
      setEditingQuickNote(false);
      setQuickNoteDraft("");
      setSavingQuickNote(false);
      setFocusedRow(0);
      setFocusedCard(0);
      rowRefs.current = [];
      railRefs.current = [];
      cardRefs.current = [];
    }

    const load = async () => {
      if (game.installed) {
        const [
          detailRes,
          propsRes,
          trophiesRes,
          shotsRes,
          modsRes,
          backupsRes,
          swarmRes,
          analyticsRes,
          sessionsRes
        ] = await Promise.allSettled([
          api.getGameDetail(game.sourceId, game.gameId),
          api.getGameProperties(game.sourceId, game.gameId),
          api.getGameTrophies(game.sourceId, game.gameId),
          api.listScreenshots(game.gameId),
          api.listGameMods(game.sourceId, game.gameId),
          api.listSaveBackups(game.gameId),
          api.getGameSwarmStatus(game.sourceId, game.gameId),
          api.getPlaytimeAnalytics({
            sourceId: game.sourceId,
            gameId: game.gameId,
            days: 14
          }),
          api.listGameSessions(game.gameId, 6)
        ]);
        if (!active || activeGameKeyRef.current !== requestGameKey) {
          return;
        }
        setDetail(detailRes.status === "fulfilled" ? detailRes.value : null);
        setProperties(propsRes.status === "fulfilled" ? propsRes.value : null);
        setTrophies(trophiesRes.status === "fulfilled" ? trophiesRes.value : null);
        setScreenshots(shotsRes.status === "fulfilled" ? shotsRes.value : []);
        setMods(modsRes.status === "fulfilled" ? modsRes.value : []);
        setBackups(backupsRes.status === "fulfilled" ? backupsRes.value : []);
        setSwarmStatus(swarmRes.status === "fulfilled" ? swarmRes.value : null);
        setPlaytimeAnalytics(
          analyticsRes.status === "fulfilled" ? analyticsRes.value : null
        );
        setSessionHistory(
          sessionsRes.status === "fulfilled" ? sessionsRes.value : null
        );
      } else {
        const [detailRes, swarmRes] = await Promise.allSettled([
          api.getGameDetail(game.sourceId, game.gameId),
          api.getGameSwarmStatus(game.sourceId, game.gameId)
        ]);
        if (!active || activeGameKeyRef.current !== requestGameKey) {
          return;
        }
        setDetail(detailRes.status === "fulfilled" ? detailRes.value : null);
        setSwarmStatus(swarmRes.status === "fulfilled" ? swarmRes.value : null);
        setPlaytimeAnalytics(null);
        setSessionHistory(null);
        setProperties(null);
        setTrophies(null);
        setScreenshots([]);
        setMods([]);
        setBackups([]);
      }
      setLoading(false);
    };

    load().catch(() => {
      if (active && activeGameKeyRef.current === requestGameKey) {
        setLoading(false);
      }
    });

    return () => {
      active = false;
    };
  }, [game.key, game.sourceId, game.gameId, game.installed, hubRefreshVersion]);

  useEffect(() => {
    const requestGameKey = game.key;
    if (newsLoadedKeyRef.current === requestGameKey) {
      return;
    }
    let active = true;
    const delayMs = hubScrolled || isFocused ? 0 : 320;

    const timer = window.setTimeout(() => {
      if (!active || activeGameKeyRef.current !== requestGameKey) {
        return;
      }
      if (newsLoadedKeyRef.current === requestGameKey) {
        return;
      }
      newsLoadedKeyRef.current = requestGameKey;

      api
        .getGameNews(game.sourceId, game.gameId)
        .then((items) => {
          if (active && activeGameKeyRef.current === requestGameKey) {
            setNewsItems(items);
          }
        })
        .catch(() => {
          if (active && activeGameKeyRef.current === requestGameKey) {
            setNewsItems([]);
          }
        });

      api
        .getStoreGameRichDetails(normalizeTitleLookup(game.title))
        .then((details) => {
          if (!active || activeGameKeyRef.current !== requestGameKey) {
            return;
          }
          const rawUrl = details?.trailer_url?.trim() ?? "";
          if (rawUrl && isSafeHttpsUrl(rawUrl)) {
            setHubTrailerUrl(rawUrl);
          } else {
            setHubTrailerUrl(null);
          }
        })
        .catch(() => {
          if (active && activeGameKeyRef.current === requestGameKey) {
            setHubTrailerUrl(null);
          }
        });
    }, delayMs);

    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [hubScrolled, isFocused, game.key, game.sourceId, game.gameId, game.title]);

  useEffect(() => {
    if (!hubTrailerOpen && hubTrailerVideoRef.current) {
      hubTrailerVideoRef.current.pause();
    }
  }, [hubTrailerOpen]);

  useEffect(() => {
    return () => {
      if (hubTrailerVideoRef.current) {
        hubTrailerVideoRef.current.pause();
      }
    };
  }, []);

  useEffect(() => {
    if (isFocused && !wasFocusedRef.current) {
      setFocusedRow(0);
      setFocusedCard(0);
      onFocusRowChange?.(0);
      window.requestAnimationFrame(() => {
        scrollRowIntoFocalZone(0);
      });
    }
    wasFocusedRef.current = isFocused;
  }, [isFocused, onFocusRowChange, scrollRowIntoFocalZone]);

  useEffect(() => {
    if (activeNewsItem !== null) {
      onRegisterLocalOverlay({
        dismiss: () => setActiveNewsItem(null)
      });
      return () => {
        onRegisterLocalOverlay(null);
      };
    }
    if (lightboxIndex !== null) {
      onRegisterLocalOverlay({
        dismiss: () => setLightboxIndex(null),
        onPrev: () =>
          setLightboxIndex((prev) => (prev === null ? null : Math.max(0, prev - 1))),
        onNext: () =>
          setLightboxIndex((prev) =>
            prev === null ? null : Math.min(screenshots.length - 1, prev + 1)
          )
      });
      return () => {
        onRegisterLocalOverlay(null);
      };
    }
    if (editingQuickNote && !suspended && activeNewsItem === null && lightboxIndex === null) {
      onRegisterLocalOverlay({
        dismiss: () => setEditingQuickNote(false)
      });
      return () => {
        onRegisterLocalOverlay(null);
      };
    }
    return undefined;
  }, [
    activeNewsItem,
    lightboxIndex,
    editingQuickNote,
    suspended,
    screenshots.length,
    onRegisterLocalOverlay
  ]);

  useEffect(() => {
    if (!editingQuickNote || suspended || activeNewsItem !== null || lightboxIndex !== null) {
      return;
    }
    const handleEditEscape = (event: KeyboardEvent) => {
      if (event.defaultPrevented) {
        return;
      }
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        setEditingQuickNote(false);
      }
    };
    window.addEventListener("keydown", handleEditEscape, true);
    return () => window.removeEventListener("keydown", handleEditEscape, true);
  }, [editingQuickNote, suspended, activeNewsItem, lightboxIndex]);

  useEffect(() => {
    if (activeNewsItem === null) {
      return;
    }
    const handleNewsKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        setActiveNewsItem(null);
      } else if (
        event.key === "ArrowLeft" ||
        event.key === "ArrowRight" ||
        event.key === "ArrowUp" ||
        event.key === "ArrowDown"
      ) {
        event.preventDefault();
        event.stopPropagation();
      } else if (event.key === "Enter") {
        const target = event.target as HTMLElement | null;
        if (
          !target ||
          (target.tagName !== "A" && target.tagName !== "BUTTON") ||
          !target.closest(".ps-news-reader-modal")
        ) {
          event.preventDefault();
          event.stopPropagation();
        }
      }
    };
    window.addEventListener("keydown", handleNewsKey, true);
    return () => window.removeEventListener("keydown", handleNewsKey, true);
  }, [activeNewsItem]);

  useEffect(() => {
    if (lightboxIndex === null) {
      return;
    }
    const handleKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        setLightboxIndex(null);
      } else if (event.key === "ArrowLeft") {
        event.preventDefault();
        event.stopPropagation();
        setLightboxIndex((prev) =>
          prev === null ? null : Math.max(0, prev - 1)
        );
      } else if (event.key === "ArrowRight") {
        event.preventDefault();
        event.stopPropagation();
        setLightboxIndex((prev) =>
          prev === null ? null : Math.min(screenshots.length - 1, prev + 1)
        );
      } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
        event.preventDefault();
        event.stopPropagation();
      }
    };
    window.addEventListener("keydown", handleKey, true);
    return () => window.removeEventListener("keydown", handleKey, true);
  }, [lightboxIndex, screenshots.length]);

  const handleSyncSaves = useCallback(async () => {
    if (!game.installed || syncingSaves) {
      return;
    }
    const requestGameKey = game.key;
    const installedRecordSnapshot = game.installedRecord;
    setSyncingSaves(true);
    try {
      const result = await api.syncGameSaves(game.sourceId, game.gameId);
      if (activeGameKeyRef.current !== requestGameKey) {
        return;
      }
      setBackups(result.backups);
      if (result.status === "conflict") {
        onNotify("info", result.message);
        if (installedRecordSnapshot) {
          onOpenProperties(installedRecordSnapshot, "saves");
        }
      } else if (result.status === "error") {
        onNotify("error", result.message);
      } else {
        onNotify("success", result.message);
      }
    } catch (error) {
      if (activeGameKeyRef.current === requestGameKey) {
        onNotify(
          "error",
          error instanceof Error ? error.message : "Unable to sync saves."
        );
      }
    } finally {
      if (activeGameKeyRef.current === requestGameKey) {
        setSyncingSaves(false);
      }
    }
  }, [
    game.installed,
    game.key,
    game.installedRecord,
    game.sourceId,
    game.gameId,
    syncingSaves,
    onNotify,
    onOpenProperties
  ]);

  const handleSyncTrophies = useCallback(async () => {
    if (!game.installed || syncingTrophies) {
      return;
    }
    const requestGameKey = game.key;
    setSyncingTrophies(true);
    try {
      const synced = await api.syncGameTrophies(game.sourceId, game.gameId);
      if (activeGameKeyRef.current !== requestGameKey) {
        return;
      }
      setTrophies(synced);
      onNotify("success", t("props.trophiesSyncedToast"));
    } catch (error) {
      if (activeGameKeyRef.current === requestGameKey) {
        onNotify(
          "error",
          error instanceof Error ? error.message : "Unable to sync trophies."
        );
      }
    } finally {
      if (activeGameKeyRef.current === requestGameKey) {
        setSyncingTrophies(false);
      }
    }
  }, [game.installed, game.key, game.sourceId, game.gameId, syncingTrophies, onNotify]);

  const handleStartQuickNoteEdit = useCallback(() => {
    if (!game.installedRecord) {
      return;
    }
    setQuickNoteDraft(properties?.notes ?? "");
    setEditingQuickNote(true);
    window.requestAnimationFrame(() => {
      quickNoteTextareaRef.current?.focus();
    });
  }, [game.installedRecord, properties?.notes]);

  const handleCancelQuickNoteEdit = useCallback(() => {
    setEditingQuickNote(false);
    setQuickNoteDraft(properties?.notes ?? "");
  }, [properties?.notes]);

  const handleSaveQuickNote = useCallback(async () => {
    if (!game.installedRecord || savingQuickNote) {
      return;
    }
    const requestGameKey = game.key;
    setSavingQuickNote(true);
    try {
      const baseProps =
        properties ??
        (await api.getGameProperties(game.sourceId, game.gameId));
      const saved = await api.updateGameProperties({
        ...baseProps,
        notes: quickNoteDraft
      });
      if (activeGameKeyRef.current !== requestGameKey) {
        return;
      }
      setProperties(saved);
      setEditingQuickNote(false);
      onNotesSaved?.(saved.game_id, saved.notes);
      onNotify("success", t("hub.noteSavedToast"));
    } catch (error) {
      if (activeGameKeyRef.current === requestGameKey) {
        onNotify(
          "error",
          error instanceof Error ? error.message : t("hub.noteSaveFailedToast")
        );
      }
    } finally {
      if (activeGameKeyRef.current === requestGameKey) {
        setSavingQuickNote(false);
      }
    }
  }, [
    game.installedRecord,
    game.key,
    game.sourceId,
    game.gameId,
    savingQuickNote,
    properties,
    quickNoteDraft,
    onNotesSaved,
    onNotify,
    t
  ]);

  const handleToggleMod = useCallback(
    async (mod: GameModView) => {
      if (togglingModId === mod.mod_id) {
        return;
      }
      const requestGameKey = game.key;
      setTogglingModId(mod.mod_id);
      try {
        const updated = await api.toggleGameMod(
          game.sourceId,
          game.gameId,
          mod.mod_id,
          !mod.enabled
        );
        if (activeGameKeyRef.current !== requestGameKey) {
          return;
        }
        setMods((prev) =>
          prev.map((item) => (item.mod_id === updated.mod_id ? updated : item))
        );
        onNotify(
          "info",
          `${updated.name} ${updated.enabled ? t("mods.enabledToast") : t("mods.disabledRestoredToast")}`
        );
      } catch (error) {
        if (activeGameKeyRef.current === requestGameKey) {
          onNotify(
            "error",
            error instanceof Error ? error.message : "Unable to update mod."
          );
        }
      } finally {
        if (activeGameKeyRef.current === requestGameKey) {
          setTogglingModId(null);
        }
      }
    },
    [togglingModId, game.key, game.sourceId, game.gameId, onNotify]
  );

  const matchingFriends = useMemo(() => {
    const titleLower = game.title.trim().toLowerCase();
    const byId = new Map<
      string,
      {
        nodeId: string;
        displayName: string;
        status: string;
        currentGame: string | null;
        isPlayingThis: boolean;
      }
    >();

    for (const friend of social?.friends ?? []) {
      const playingThis =
        friend.current_game !== null &&
        friend.current_game.trim().toLowerCase() === titleLower;
      if (playingThis || friend.status === "online" || friend.status === "playing") {
        byId.set(friend.node_id, {
          nodeId: friend.node_id,
          displayName: friend.display_name,
          status: friend.status,
          currentGame: friend.current_game,
          isPlayingThis: playingThis
        });
      }
    }

    for (const member of social?.circle?.members ?? []) {
      if (member.node_id === social?.node_id) {
        continue;
      }
      const playingThis =
        member.current_game !== null &&
        member.current_game.trim().toLowerCase() === titleLower;
      if (
        !byId.has(member.node_id) &&
        (playingThis || member.status === "online" || member.status === "playing")
      ) {
        byId.set(member.node_id, {
          nodeId: member.node_id,
          displayName: member.display_name,
          status: member.status,
          currentGame: member.current_game,
          isPlayingThis: playingThis
        });
      }
    }

    return Array.from(byId.values()).sort((a, b) => {
      if (a.isPlayingThis !== b.isPlayingThis) {
        return a.isPlayingThis ? -1 : 1;
      }
      return a.displayName.localeCompare(b.displayName);
    });
  }, [social, game.title]);

  const friendsPlayingThis = useMemo(
    () => matchingFriends.filter((f) => f.isPlayingThis),
    [matchingFriends]
  );

  const trophySummary = useMemo(() => {
    const tiers: Record<TrophyTier, number> = {
      platinum: 0,
      gold: 0,
      silver: 0,
      bronze: 0
    };
    for (const item of trophies?.trophies ?? []) {
      if (item.unlocked) {
        tiers[item.tier] += 1;
      }
    }
    const counted = tiers.platinum + tiers.gold + tiers.silver + tiers.bronze;
    const unlocked = Math.max(
      counted,
      trophies?.unlocked_count ?? game.installedRecord?.trophies_unlocked ?? 0
    );
    const total = Math.max(
      trophies?.trophies.length ?? 0,
      trophies?.total_count ?? game.installedRecord?.trophies_total ?? 0
    );
    if (unlocked > counted) {
      tiers.bronze += unlocked - counted;
    }
    const percent = total > 0 ? Math.round((unlocked / total) * 100) : 0;
    return { unlocked, total, percent, tiers };
  }, [trophies, game.installedRecord]);

  const hasUpdateCard = Boolean(updateNotice);
  const row0Offset = hasUpdateCard ? 1 : 0;
  const hasSessionsCard = game.installed;
  const trophyStartOffset = row0Offset + 4 + (hasSessionsCard ? 1 : 0);
  const trophyList = trophies?.trophies ?? [];

  const toggleRevealTrophy = useCallback((trophyId: string) => {
    playFocusTick();
    setRevealedTrophyIds((prev) => ({
      ...prev,
      [trophyId]: !prev[trophyId]
    }));
  }, []);

  const showNewsRow = newsItems.length > 0;
  const primaryRowIdx = 0;
  const mediaRowIdx = 1;
  const newsRowIdx = showNewsRow ? 2 : -1;
  const notesRowIdx = showNewsRow ? 3 : 2;
  const friendsRowIdx = showNewsRow ? 4 : 3;

  const sectionRowCounts = useMemo(() => {
    const row0Count = trophyStartOffset + trophyList.length;
    const mediaCount = screenshots.length + 1;
    const notesCount = 3 + mods.length;
    const friendsCount =
      friendsPlayingThis.length > 0
        ? 1 + matchingFriends.length
        : 2 + Math.min(4, matchingFriends.length);

    if (showNewsRow) {
      return [row0Count, mediaCount, newsItems.length, notesCount, friendsCount];
    }
    return [row0Count, mediaCount, notesCount, friendsCount];
  }, [
    trophyStartOffset,
    trophyList.length,
    screenshots.length,
    showNewsRow,
    newsItems.length,
    mods.length,
    friendsPlayingThis.length,
    matchingFriends.length
  ]);

  useEffect(() => {
    setFocusedRow((prev) => Math.min(prev, Math.max(0, sectionRowCounts.length - 1)));
    setFocusedCard((prev) => {
      const maxIdx = Math.max(0, (sectionRowCounts[focusedRow] ?? 1) - 1);
      return Math.min(prev, maxIdx);
    });
  }, [focusedRow, sectionRowCounts]);

  useEffect(() => {
    if (!isFocused) {
      return;
    }
    scrollCardIntoHorizontalView(focusedRow, focusedCard);
  }, [isFocused, focusedRow, focusedCard, scrollCardIntoHorizontalView]);

  const activateFocusedCard = useCallback(() => {
    if (focusedRow === primaryRowIdx) {
      if (hasUpdateCard && focusedCard === 0 && updateNotice) {
        if (onStartGameUpdate && !updatingNow) {
          setUpdatingNow(true);
          Promise.resolve(onStartGameUpdate(updateNotice)).finally(() => {
            setUpdatingNow(false);
          });
        } else if (onViewUpdateInStore) {
          onViewUpdateInStore(updateNotice.title);
        }
        return;
      }
      const idx = focusedCard - row0Offset;
      if (idx === 0 || focusedCard >= trophyStartOffset) {
        if (game.installedRecord) {
          onOpenProperties(game.installedRecord, "trophies");
        } else if (onOpenTrophiesShowcase) {
          onOpenTrophiesShowcase();
        }
      } else if (idx >= 1 && idx <= (hasSessionsCard ? 4 : 3)) {
        if (game.installedRecord) {
          onOpenProperties(game.installedRecord, "general");
        }
      }
      return;
    }

    if (focusedRow === mediaRowIdx) {
      if (focusedCard < screenshots.length) {
        setLightboxIndex(focusedCard);
      } else if (game.installedRecord) {
        onOpenProperties(game.installedRecord, "screenshots");
      }
      return;
    }

    if (showNewsRow && focusedRow === newsRowIdx) {
      const targetNews = newsItems[focusedCard];
      if (targetNews) {
        setActiveNewsItem(targetNews);
      }
      return;
    }

    if (focusedRow === notesRowIdx) {
      if (focusedCard === 0) {
        if (game.installed) {
          handleSyncSaves();
        }
      } else if (focusedCard === 1) {
        if (game.installedRecord && !editingQuickNote) {
          handleStartQuickNoteEdit();
        }
      } else if (focusedCard - 2 < mods.length) {
        const mod = mods[focusedCard - 2];
        if (mod) {
          handleToggleMod(mod);
        }
      } else if (game.installedRecord) {
        onOpenProperties(game.installedRecord, "mods");
      }
      return;
    }

    if (focusedRow === friendsRowIdx) {
      if (focusedCard === 0) {
        if (game.installedRecord) {
          onVerifyGame(game.installedRecord).catch(() => {});
        } else {
          onOpenTrustDetail(game.sourceId, game.gameId).catch(() => {});
        }
      } else {
        onOpenFriends();
      }
    }
  }, [
    focusedRow,
    focusedCard,
    primaryRowIdx,
    hasUpdateCard,
    updateNotice,
    updatingNow,
    onStartGameUpdate,
    onViewUpdateInStore,
    row0Offset,
    hasSessionsCard,
    trophyStartOffset,
    game,
    onOpenProperties,
    onOpenTrophiesShowcase,
    mediaRowIdx,
    screenshots.length,
    showNewsRow,
    newsRowIdx,
    newsItems,
    notesRowIdx,
    handleSyncSaves,
    editingQuickNote,
    handleStartQuickNoteEdit,
    mods,
    handleToggleMod,
    friendsRowIdx,
    onVerifyGame,
    onOpenTrustDetail,
    onOpenFriends
  ]);

  const hubNavRef = useRef<NavigationHandlers>({});
  hubNavRef.current = {
    onLeft: () => {
      setFocusedCard((prev) => {
        const next = Math.max(0, prev - 1);
        if (next !== prev) {
          playFocusTick();
        }
        return next;
      });
    },
    onRight: () => {
      const rowLen = sectionRowCounts[focusedRow] ?? 1;
      setFocusedCard((prev) => {
        const next = Math.min(Math.max(0, rowLen - 1), prev + 1);
        if (next !== prev) {
          playFocusTick();
        }
        return next;
      });
    },
    onDown: () => {
      if (focusedRow < sectionRowCounts.length - 1) {
        const nextRow = focusedRow + 1;
        const nextRowLen = sectionRowCounts[nextRow] ?? 1;
        playFocusTick();
        setFocusedRow(nextRow);
        setFocusedCard((prev) => Math.min(prev, Math.max(0, nextRowLen - 1)));
        onFocusRowChange?.(nextRow);
        scrollRowIntoFocalZone(nextRow);
      }
    },
    onUp: () => {
      if (focusedRow > 0) {
        const nextRow = focusedRow - 1;
        const nextRowLen = sectionRowCounts[nextRow] ?? 1;
        playFocusTick();
        setFocusedRow(nextRow);
        setFocusedCard((prev) => Math.min(prev, Math.max(0, nextRowLen - 1)));
        onFocusRowChange?.(nextRow);
        scrollRowIntoFocalZone(nextRow);
      } else {
        onExitToHero();
      }
    },
    onConfirm: () => {
      playConfirmChime();
      activateFocusedCard();
    },
    onBack: () => {
      if (editingQuickNote) {
        handleCancelQuickNoteEdit();
        return;
      }
      onExitToHero();
    }
  };

  useEffect(() => {
    if (!onRegisterHubNav) {
      return;
    }
    onRegisterHubNav({
      onLeft: () => hubNavRef.current.onLeft?.(),
      onRight: () => hubNavRef.current.onRight?.(),
      onUp: () => hubNavRef.current.onUp?.(),
      onDown: () => hubNavRef.current.onDown?.(),
      onConfirm: () => hubNavRef.current.onConfirm?.(),
      onBack: () => hubNavRef.current.onBack?.()
    });
    return () => {
      onRegisterHubNav(null);
    };
  }, [onRegisterHubNav]);

  const notePreviewLines = useMemo(() => {
    const raw = properties?.notes?.trim() ?? "";
    if (!raw) {
      return [];
    }
    return raw
      .split(/\r?\n/)
      .map((line) => line.replace(/^#+\s*/, "").trim())
      .filter(Boolean)
      .slice(0, 3);
  }, [properties?.notes]);

  const effectiveTrustStatus =
    detail?.trust_status ??
    game.installedRecord?.trust_status ??
    game.catalogRecord?.trust_status;

  const curatorsList = useMemo(() => {
    const list = detail?.curators ?? game.catalogRecord?.curators ?? [];
    if (list.length > 0) {
      return list.join(", ");
    }
    if (effectiveTrustStatus === "external") {
      return t("hub.trust.external");
    }
    return game.installedRecord?.is_local_share
      ? t("hub.localOwner")
      : t("hub.peerdeckSource");
  }, [lang, detail, game.catalogRecord, game.installedRecord, effectiveTrustStatus]);

  const trustStatusLabel = (() => {
    if (game.revoked || effectiveTrustStatus === "revoked") {
      return t("hub.trust.revoked");
    }
    if (effectiveTrustStatus === "external") {
      return t("hub.trust.external");
    }
    if (effectiveTrustStatus === "insufficient_quorum") {
      return t("hub.trust.pendingQuorum");
    }
    if (effectiveTrustStatus === "expired") {
      return t("hub.trust.expired");
    }
    if (effectiveTrustStatus === "rollback_detected") {
      return t("hub.trust.rollback");
    }
    return t("hub.trust.verified");
  })();

  const activeShot = lightboxIndex !== null ? screenshots[lightboxIndex] ?? null : null;
  const isPinned = pinnedNotesGameId === game.gameId;
  const effectiveActiveRow = isFocused ? focusedRow : activeVisualRow;
  const effectivePlayStatus: PlayStatus =
    properties?.play_status ?? game.installedRecord?.play_status ?? "";
  const effectivePersonalRating = Math.max(
    0,
    Math.min(
      5,
      Math.round(
        properties?.personal_rating ?? game.installedRecord?.personal_rating ?? 0
      )
    )
  );
  const playStatusLabel = formatPlayStatusLabel(effectivePlayStatus, t);

  const rowDepthClass = (rowIdx: number) => {
    const dist = Math.abs(rowIdx - effectiveActiveRow);
    if (dist === 0) {
      return "is-focal";
    }
    if (dist === 1) {
      return "is-adjacent";
    }
    return "is-distant";
  };

  const isCardFocused = (rIdx: number, cIdx: number) =>
    isFocused && focusedRow === rIdx && focusedCard === cIdx;

  return (
    <div className="ps-hub-flow" aria-label={`${game.title} Game Hub`}>
      <section
        ref={(el) => {
          rowRefs.current[primaryRowIdx] = el;
        }}
        data-hub-row={primaryRowIdx}
        className={`ps-hub-row ${rowDepthClass(primaryRowIdx)}`}
      >
        <div className="ps-hub-section-head">
          <div className="ps-hub-section-title-group">
            <h2 className="ps-hub-section-title">{t("hub.overviewAndPlaytime")}</h2>
            {(playStatusLabel || effectivePersonalRating > 0) &&
              (game.installedRecord ? (
                <button
                  type="button"
                  className="ps-hub-status-pill"
                  onClick={() => {
                    if (game.installedRecord) {
                      playConfirmChime();
                      onOpenProperties(game.installedRecord, "general");
                    }
                  }}
                >
                  {playStatusLabel && <span>{playStatusLabel}</span>}
                  {effectivePersonalRating > 0 && (
                    <span className="ps-hub-rating-inline">
                      <Star size={11} strokeWidth={1.8} fill="currentColor" />
                      <span>{effectivePersonalRating}/5</span>
                    </span>
                  )}
                </button>
              ) : (
                <span className="ps-hub-status-pill">
                  {playStatusLabel && <span>{playStatusLabel}</span>}
                  {effectivePersonalRating > 0 && (
                    <span className="ps-hub-rating-inline">
                      <Star size={11} strokeWidth={1.8} fill="currentColor" />
                      <span>{effectivePersonalRating}/5</span>
                    </span>
                  )}
                </span>
              ))}
          </div>
          {onOpenTrophiesShowcase && (
            <button
              type="button"
              className="ps-hub-section-link"
              onClick={onOpenTrophiesShowcase}
            >
              {t("hub.allTrophies")}
            </button>
          )}
        </div>

        <div
          ref={(el) => {
            railRefs.current[primaryRowIdx] = el;
          }}
          className="ps-hub-cards-rail"
        >
          {updateNotice && (
            <div
              ref={(el) => setCardRef(primaryRowIdx, 0, el)}
              className={`ps-hub-card ps-hub-update-card ${isCardFocused(primaryRowIdx, 0) ? "focused" : ""}`}
              onMouseEnter={() => handleCardHover(primaryRowIdx, 0)}
              onClickCapture={() => glideCardIfClipped(primaryRowIdx, 0)}
            >
              <div className="ps-hub-card-kicker">
                <ArrowUpCircle size={14} strokeWidth={1.75} />
                <span>{t("updates.available")}</span>
              </div>
              <div className="ps-hub-card-value-sm ps-hub-clamp-2">
                {updateNotice.latest_raw_title}
              </div>
              <div className="ps-hub-card-sub">
                {updateNotice.latest_source_name},{" "}
                {formatDateOnly(updateNotice.latest_upload_date, lang)}
              </div>
              <div className="ps-hub-card-actions">
                {onStartGameUpdate && (
                  <button
                    type="button"
                    className="ps-cta-primary ps-hub-cta-xs"
                    disabled={updatingNow}
                    onClick={async () => {
                      if (updatingNow) {
                        return;
                      }
                      playConfirmChime();
                      setUpdatingNow(true);
                      try {
                        await onStartGameUpdate(updateNotice);
                      } finally {
                        setUpdatingNow(false);
                      }
                    }}
                  >
                    <ArrowDownToLine size={13} />
                    <span>
                      {updatingNow ? t("updates.updating") : t("updates.updateNow")}
                    </span>
                  </button>
                )}
                {onViewUpdateInStore && (
                  <button
                    type="button"
                    className="ps-btn ps-btn-ghost ps-btn-sm"
                    onClick={() => onViewUpdateInStore(updateNotice.title)}
                  >
                    {t("updates.viewInStore")}
                  </button>
                )}
              </div>
            </div>
          )}

          <div
            ref={(el) => setCardRef(primaryRowIdx, row0Offset, el)}
            className={`ps-hub-card ps-hub-trophy-summary ${game.installedRecord ? "interactive" : "static"} ${isCardFocused(primaryRowIdx, row0Offset) ? "focused" : ""}`}
            onMouseEnter={() => handleCardHover(primaryRowIdx, row0Offset)}
            onClickCapture={() => glideCardIfClipped(primaryRowIdx, row0Offset)}
            onClick={() => {
              if (game.installedRecord) {
                onOpenProperties(game.installedRecord, "trophies");
              }
            }}
          >
            <div className="ps-hub-card-kicker">
              <Award size={14} strokeWidth={1.7} />
              <span>{t("hub.trophies")}</span>
            </div>
            <div className="ps-hub-card-value">
              {trophySummary.unlocked} / {trophySummary.total}
            </div>
            <div className="ps-progress-track">
              <div
                className="ps-progress-fill"
                style={{ width: `${trophySummary.percent}%` }}
              />
            </div>
            <div className="ps-welcome-tiers">
              <span className="ps-trophy-platinum">P {trophySummary.tiers.platinum}</span>
              <span className="ps-trophy-gold">G {trophySummary.tiers.gold}</span>
              <span className="ps-trophy-silver">S {trophySummary.tiers.silver}</span>
              <span className="ps-trophy-bronze">B {trophySummary.tiers.bronze}</span>
            </div>
            <div className="ps-hub-card-footer-row">
              <span className="ps-hub-card-sub">
                {trophySummary.percent}% {t("hub.complete")}
              </span>
              {game.installedRecord && (
                <button
                  type="button"
                  className="ps-btn ps-btn-sm"
                  disabled={syncingTrophies}
                  onClick={(event) => {
                    event.stopPropagation();
                    handleSyncTrophies();
                  }}
                >
                  <RefreshCw size={13} strokeWidth={1.8} />
                  <span>
                    {syncingTrophies ? t("hub.syncing") : t("hub.syncTrophies")}
                  </span>
                </button>
              )}
            </div>
          </div>

          <button
            ref={(el) => setCardRef(primaryRowIdx, row0Offset + 1, el)}
            type="button"
            className={`ps-hub-card ps-hub-info-card ${isCardFocused(primaryRowIdx, row0Offset + 1) ? "focused" : ""}`}
            onMouseEnter={() => handleCardHover(primaryRowIdx, row0Offset + 1)}
            onClickCapture={() => glideCardIfClipped(primaryRowIdx, row0Offset + 1)}
            onClick={() => {
              if (game.installedRecord) {
                onOpenProperties(game.installedRecord, "general");
              }
            }}
          >
            <div className="ps-hub-card-kicker">
              <Clock size={14} strokeWidth={1.7} />
              <span>{t("hub.playtime")}</span>
            </div>
            <div className="ps-hub-card-value">
              {formatHubPlaytime(game.playtimeSeconds, lang)}
            </div>
            <div className="ps-hub-card-sub">
              {game.installed
                ? t("hub.totalSessionTime")
                : t("hub.installToTrackPlaytime")}
            </div>
          </button>

          <button
            ref={(el) => setCardRef(primaryRowIdx, row0Offset + 2, el)}
            type="button"
            className={`ps-hub-card ps-hub-info-card ps-hub-spark-card ${isCardFocused(primaryRowIdx, row0Offset + 2) ? "focused" : ""}`}
            onMouseEnter={() => handleCardHover(primaryRowIdx, row0Offset + 2)}
            onClickCapture={() => glideCardIfClipped(primaryRowIdx, row0Offset + 2)}
            onClick={() => {
              if (game.installedRecord) {
                onOpenProperties(game.installedRecord, "general");
              }
            }}
          >
            <div className="ps-hub-card-kicker">
              <span>{t("hub.activity14d")}</span>
            </div>
            <div className="ps-hub-spark-bars" aria-label={t("hub.activity14d")}>
              {(() => {
                const rawDays = playtimeAnalytics?.daily ?? [];
                const points =
                  rawDays.length >= 14
                    ? rawDays.slice(-14)
                    : [
                        ...Array.from({ length: 14 - rawDays.length }, (_, i) => ({
                          date: `day-${i}`,
                          seconds: 0
                        })),
                        ...rawDays
                      ];
                const maxSec = Math.max(1, ...points.map((pt) => pt.seconds));
                return points.map((pt) => {
                  const heightPct =
                    pt.seconds > 0
                      ? Math.max(14, Math.round((pt.seconds / maxSec) * 100))
                      : 8;
                  return (
                    <span
                      key={pt.date}
                      className={`ps-hub-spark-bar ${pt.seconds > 0 ? "active" : ""}`}
                      style={{ height: `${heightPct}%` }}
                      title={
                        pt.seconds > 0
                          ? `${pt.date}, ${formatHubPlaytime(pt.seconds, lang)}`
                          : `${pt.date}, 0 ${t("activity.minShort")}`
                      }
                    />
                  );
                });
              })()}
            </div>
            <div className="ps-hub-card-footer-row">
              <span className="ps-hub-card-value-sm">
                {playtimeAnalytics && playtimeAnalytics.last_14_days_seconds > 0
                  ? formatHubPlaytime(playtimeAnalytics.last_14_days_seconds, lang)
                  : t("hub.noRecentPlay")}
              </span>
              <span className="ps-hub-card-sub">
                {playtimeAnalytics
                  ? formatCountLabel(
                      playtimeAnalytics.session_count,
                      lang,
                      "session",
                      "sessions",
                      "сессия",
                      "сессии",
                      "сессий"
                    )
                  : t("hub.last14Days")}
              </span>
            </div>
          </button>

          <button
            ref={(el) => setCardRef(primaryRowIdx, row0Offset + 3, el)}
            type="button"
            className={`ps-hub-card ps-hub-info-card ${isCardFocused(primaryRowIdx, row0Offset + 3) ? "focused" : ""}`}
            onMouseEnter={() => handleCardHover(primaryRowIdx, row0Offset + 3)}
            onClickCapture={() => glideCardIfClipped(primaryRowIdx, row0Offset + 3)}
            onClick={() => {
              if (game.installedRecord) {
                onOpenProperties(game.installedRecord, "general");
              }
            }}
          >
            <div className="ps-hub-card-kicker">
              <span>{t("hub.lastPlayed")}</span>
            </div>
            <div className="ps-hub-card-value">
              {formatRelativeDate(game.lastPlayedAt, lang)}
            </div>
            <div className="ps-hub-card-sub">
              {game.lastPlayedAt
                ? formatDateOnly(game.lastPlayedAt, lang)
                : t("hub.noSessionsYet")}
            </div>
          </button>

          {hasSessionsCard && (
            <button
              ref={(el) => setCardRef(primaryRowIdx, row0Offset + 4, el)}
              type="button"
              className={`ps-hub-card ps-hub-sessions-card ${isCardFocused(primaryRowIdx, row0Offset + 4) ? "focused" : ""}`}
              onMouseEnter={() => handleCardHover(primaryRowIdx, row0Offset + 4)}
              onClickCapture={() => glideCardIfClipped(primaryRowIdx, row0Offset + 4)}
              onClick={() => {
                if (game.installedRecord) {
                  onOpenProperties(game.installedRecord, "general");
                }
              }}
            >
              <div className="ps-hub-card-kicker">
                <History size={14} strokeWidth={1.7} />
                <span>{t("hub.recentSessions")}</span>
              </div>
              <div className="ps-hub-sessions-stats">
                <div className="ps-hub-sessions-stat">
                  <span className="ps-hub-sessions-stat-label">
                    {t("hub.totalSessions")}
                  </span>
                  <span className="ps-hub-sessions-stat-val">
                    {sessionHistory?.total_sessions ?? 0}
                  </span>
                </div>
                <div className="ps-hub-sessions-stat">
                  <span className="ps-hub-sessions-stat-label">
                    {t("hub.avgSession")}
                  </span>
                  <span className="ps-hub-sessions-stat-val">
                    {formatSessionDuration(
                      sessionHistory?.average_session_seconds ?? 0,
                      lang
                    )}
                  </span>
                </div>
                <div className="ps-hub-sessions-stat">
                  <span className="ps-hub-sessions-stat-label">
                    {t("hub.longestSession")}
                  </span>
                  <span className="ps-hub-sessions-stat-val">
                    {formatSessionDuration(
                      sessionHistory?.longest_session_seconds ?? 0,
                      lang
                    )}
                  </span>
                </div>
              </div>
              <div className="ps-hub-sessions-list">
                {sessionHistory && sessionHistory.sessions.length > 0 ? (
                  sessionHistory.sessions.slice(0, 3).map((session) => (
                    <div key={session.id} className="ps-hub-session-row">
                      <span className="ps-hub-session-date">
                        {formatRelativeDate(session.started_at, lang)}
                      </span>
                      <span className="ps-hub-session-dur">
                        {formatSessionDuration(session.duration_seconds, lang)}
                      </span>
                    </div>
                  ))
                ) : (
                  <div className="ps-hub-card-sub">{t("hub.noSessionsYet")}</div>
                )}
              </div>
            </button>
          )}

          {trophyList.map((trophy, idx) => {
            const cardIdx = trophyStartOffset + idx;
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
                ref={(el) => setCardRef(primaryRowIdx, cardIdx, el)}
                className={`ps-hub-card ps-hub-trophy-card interactive ${trophy.unlocked ? "" : "locked"} ${isCardFocused(primaryRowIdx, cardIdx) ? "focused" : ""}`}
                onMouseEnter={() => handleCardHover(primaryRowIdx, cardIdx)}
                onClickCapture={() => glideCardIfClipped(primaryRowIdx, cardIdx)}
                onClick={(event) => {
                  if ((event.target as HTMLElement).closest(".ps-trophy-spoiler-btn")) {
                    return;
                  }
                  if (game.installedRecord) {
                    onOpenProperties(game.installedRecord, "trophies");
                  }
                }}
              >
                <div className="ps-hub-trophy-top">
                  {isMasked ? (
                    <span className="ps-trophy-medal ps-trophy-hidden-medal">
                      <EyeOff size={18} strokeWidth={1.6} />
                    </span>
                  ) : (
                    <SafeImage
                      src={iconSrc}
                      alt={trophy.title}
                      className={`ps-trophy-icon-img ${trophy.unlocked ? "" : "locked"}`}
                      fallback={
                        <span className={`ps-trophy-medal ${tierClassName(trophy.tier)}`}>
                          <Award size={18} strokeWidth={1.7} />
                        </span>
                      }
                    />
                  )}
                  <div className="ps-hub-trophy-meta">
                    <span className="ps-hub-trophy-title">
                      {isMasked ? t("trophies.hiddenTrophy") : trophy.title}
                    </span>
                    <span className="ps-hub-card-sub">
                      {isMasked
                        ? t("trophies.hiddenTrophy")
                        : trophy.unlocked
                          ? `${t("hub.unlocked")} ${formatDateOnly(trophy.unlocked_at, lang)}`
                          : `${t("hub.progress")} ${trophy.progress_current} / ${trophy.progress_target}`}
                    </span>
                  </div>
                </div>
                {isMasked ? (
                  <div className="ps-trophy-spoiler-veil">
                    <EyeOff size={12} strokeWidth={1.7} />
                    <span>{t("trophies.hiddenDescHint")}</span>
                  </div>
                ) : (
                  <p className="ps-hub-trophy-desc">{trophy.description}</p>
                )}
                <div className="ps-hub-trophy-footer">
                  {rarityLabel ? (
                    <span className="ps-hub-trophy-rarity">{rarityLabel}</span>
                  ) : (
                    <span />
                  )}
                  {isHiddenLocked && (
                    <button
                      type="button"
                      className="ps-trophy-spoiler-btn"
                      onMouseDown={(event) => {
                        event.stopPropagation();
                      }}
                      onClick={(event) => {
                        event.stopPropagation();
                        toggleRevealTrophy(trophy.trophy_id);
                      }}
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
      </section>

      <section
        ref={(el) => {
          rowRefs.current[mediaRowIdx] = el;
        }}
        data-hub-row={mediaRowIdx}
        className={`ps-hub-row ${rowDepthClass(mediaRowIdx)}`}
      >
        <div className="ps-hub-section-head">
          <h2 className="ps-hub-section-title">{t("hub.mediaRow")}</h2>
          {hubTrailerUrl && !hubTrailerError && (
            <button
              type="button"
              className={`ps-hub-section-link ps-hub-trailer-toggle ${hubTrailerOpen ? "active" : ""}`}
              aria-expanded={hubTrailerOpen}
              onClick={() => {
                if (hubTrailerOpen && hubTrailerVideoRef.current) {
                  hubTrailerVideoRef.current.pause();
                }
                setHubTrailerOpen((prev) => !prev);
              }}
            >
              <Film size={13} strokeWidth={1.8} />
              <span>
                {hubTrailerOpen ? t("hub.hideTrailer") : t("hub.watchTrailer")}
              </span>
            </button>
          )}
        </div>

        {hubTrailerOpen && hubTrailerUrl && !hubTrailerError && (
          <div className="ps-inline-trailer-card ps-hub-trailer-card">
            <div className="ps-inline-trailer-frame">
              <video
                ref={hubTrailerVideoRef}
                className="ps-inline-trailer-video"
                controls
                playsInline
                preload="metadata"
                src={hubTrailerUrl}
                onError={() => {
                  setHubTrailerError(true);
                  setHubTrailerOpen(false);
                }}
              />
            </div>
          </div>
        )}

        <div
          ref={(el) => {
            railRefs.current[mediaRowIdx] = el;
          }}
          className="ps-hub-cards-rail"
        >
          {screenshots.map((shot, idx) => (
            <button
              key={shot.screenshot_id}
              ref={(el) => setCardRef(mediaRowIdx, idx, el)}
              type="button"
              className={`ps-hub-card ps-hub-media-card ${isCardFocused(mediaRowIdx, idx) ? "focused" : ""}`}
              onMouseEnter={() => handleCardHover(mediaRowIdx, idx)}
              onClickCapture={() => glideCardIfClipped(mediaRowIdx, idx)}
              onClick={() => setLightboxIndex(idx)}
            >
              <div className="ps-hub-media-thumb">
                <SafeImage
                  src={shot.preview_url}
                  alt={shot.caption || game.title}
                  className="ps-tile-art"
                />
              </div>
              <div className="ps-hub-media-caption">
                <span className="ps-hub-media-title">
                  {shot.caption || `${game.title} ${t("hub.capture")}`}
                </span>
                <span className="ps-hub-media-sub">
                  {formatDateTime(shot.captured_at, lang)}
                </span>
              </div>
            </button>
          ))}

          {game.installedRecord ? (
            <button
              ref={(el) => setCardRef(mediaRowIdx, screenshots.length, el)}
              type="button"
              className={`ps-hub-card ps-hub-action-card ${isCardFocused(mediaRowIdx, screenshots.length) ? "focused" : ""}`}
              onMouseEnter={() => handleCardHover(mediaRowIdx, screenshots.length)}
              onClickCapture={() => glideCardIfClipped(mediaRowIdx, screenshots.length)}
              onClick={() => onOpenProperties(game.installedRecord!, "screenshots")}
            >
              <Plus size={24} strokeWidth={1.6} />
              <span className="ps-hub-action-title">
                {screenshots.length > 0
                  ? t("hub.importOrManage")
                  : t("hub.importScreenshot")}
              </span>
              <span className="ps-hub-card-sub">{t("hub.openGalleryTools")}</span>
            </button>
          ) : (
            <div
              ref={(el) => setCardRef(mediaRowIdx, screenshots.length, el)}
              className={`ps-hub-card ps-hub-info-card static ${isCardFocused(mediaRowIdx, screenshots.length) ? "focused" : ""}`}
              onMouseEnter={() => handleCardHover(mediaRowIdx, screenshots.length)}
              onClickCapture={() => glideCardIfClipped(mediaRowIdx, screenshots.length)}
            >
              <div className="ps-hub-card-value-sm">{t("hub.noScreenshotsYet")}</div>
              <div className="ps-hub-card-sub">{t("hub.capturesAfterInstall")}</div>
            </div>
          )}
        </div>
      </section>

      {showNewsRow && (
        <section
          ref={(el) => {
            rowRefs.current[newsRowIdx] = el;
          }}
          data-hub-row={newsRowIdx}
          className={`ps-hub-row ${rowDepthClass(newsRowIdx)}`}
        >
          <div className="ps-hub-section-head">
            <h2 className="ps-hub-section-title">{t("hub.officialNews")}</h2>
          </div>
          <div
            ref={(el) => {
              railRefs.current[newsRowIdx] = el;
            }}
            className="ps-hub-cards-rail"
          >
            {newsItems.map((item, idx) => (
              <button
                key={item.gid || `${item.title}-${idx}`}
                ref={(el) => setCardRef(newsRowIdx, idx, el)}
                type="button"
                className={`ps-hub-card ps-hub-news-card ${isCardFocused(newsRowIdx, idx) ? "focused" : ""}`}
                onMouseEnter={() => handleCardHover(newsRowIdx, idx)}
                onClickCapture={() => glideCardIfClipped(newsRowIdx, idx)}
                onClick={() => setActiveNewsItem(item)}
              >
                <div className="ps-hub-news-head">
                  <span className="ps-hub-news-feed">
                    <Newspaper size={13} strokeWidth={1.75} />
                    <span>{item.feed_label || t("hub.officialNews")}</span>
                  </span>
                  <span className="ps-hub-news-date">
                    {formatUnixRelative(item.date_unix, lang)}
                  </span>
                </div>
                <div className="ps-hub-news-title">{item.title}</div>
                <p className="ps-hub-news-snippet">
                  {buildNewsSnippet(item.contents)}
                </p>
              </button>
            ))}
          </div>
        </section>
      )}

      <section
        ref={(el) => {
          rowRefs.current[notesRowIdx] = el;
        }}
        data-hub-row={notesRowIdx}
        className={`ps-hub-row ${rowDepthClass(notesRowIdx)}`}
      >
        <div className="ps-hub-section-head">
          <h2 className="ps-hub-section-title">{t("hub.notesSavesMods")}</h2>
        </div>

        <div
          ref={(el) => {
            railRefs.current[notesRowIdx] = el;
          }}
          className="ps-hub-cards-rail"
        >
          <div
            ref={(el) => setCardRef(notesRowIdx, 0, el)}
            className={`ps-hub-card ps-hub-info-card ps-hub-info-wide ${game.installedRecord ? "interactive" : "static"} ${isCardFocused(notesRowIdx, 0) ? "focused" : ""}`}
            onMouseEnter={() => handleCardHover(notesRowIdx, 0)}
            onClickCapture={() => glideCardIfClipped(notesRowIdx, 0)}
            onClick={
              game.installedRecord
                ? () => onOpenProperties(game.installedRecord!, "saves")
                : undefined
            }
          >
            <div className="ps-hub-card-kicker">
              <CloudUpload size={14} strokeWidth={1.7} />
              <span>{t("hub.cloudSaves")}</span>
            </div>
            <div className="ps-hub-card-value-sm">
              {!game.installed
                ? t("hub.availableAfterInstall")
                : backups.length > 0
                  ? formatCountLabel(
                      backups.length,
                      lang,
                      "backup",
                      "backups",
                      "копия",
                      "копии",
                      "копий"
                    )
                  : loading
                    ? t("hub.loadingSaves")
                    : t("hub.noBackupsYet")}
            </div>
            <div className="ps-hub-card-footer-row">
              <span className="ps-hub-card-sub">
                {backups[0]
                  ? `${t("hub.latest")} ${formatRelativeDate(backups[0].created_at, lang)}`
                  : t("hub.encryptedSnapshots")}
              </span>
              {game.installed && (
                <button
                  type="button"
                  className="ps-btn ps-btn-sm"
                  disabled={syncingSaves}
                  onClick={(event) => {
                    event.stopPropagation();
                    handleSyncSaves();
                  }}
                >
                  <RefreshCw size={13} strokeWidth={1.8} />
                  <span>{syncingSaves ? t("hub.syncing") : t("hub.syncSaves")}</span>
                </button>
              )}
            </div>
          </div>

          <div
            ref={(el) => setCardRef(notesRowIdx, 1, el)}
            className={`ps-hub-card ps-hub-note-card ps-hub-quick-notes ${editingQuickNote ? "is-editing" : ""} ${isCardFocused(notesRowIdx, 1) ? "focused" : ""}`}
            onMouseEnter={() => handleCardHover(notesRowIdx, 1)}
            onClickCapture={() => glideCardIfClipped(notesRowIdx, 1)}
          >
            <div className="ps-hub-card-kicker">
              <FileText size={14} strokeWidth={1.7} />
              <span>{t("hub.quickNotes")}</span>
            </div>
            {editingQuickNote ? (
              <>
                <textarea
                  ref={quickNoteTextareaRef}
                  className="ps-textarea ps-hub-quick-notes-textarea"
                  rows={4}
                  value={quickNoteDraft}
                  disabled={savingQuickNote}
                  placeholder={t("hub.quickNotesPlaceholder")}
                  aria-label={t("hub.quickNotes")}
                  onChange={(event) => setQuickNoteDraft(event.target.value)}
                  onKeyDown={(event) => {
                    if (event.key === "Escape") {
                      event.preventDefault();
                      event.stopPropagation();
                      handleCancelQuickNoteEdit();
                    } else if (
                      (event.metaKey || event.ctrlKey) &&
                      event.key === "Enter"
                    ) {
                      event.preventDefault();
                      event.stopPropagation();
                      handleSaveQuickNote().catch(() => {});
                    }
                  }}
                />
                <div className="ps-hub-card-actions">
                  <button
                    type="button"
                    className="ps-btn ps-btn-primary ps-btn-sm"
                    disabled={savingQuickNote}
                    onClick={() => {
                      handleSaveQuickNote().catch(() => {});
                    }}
                  >
                    <Save size={13} strokeWidth={1.7} />
                    <span>
                      {savingQuickNote ? t("hub.savingNote") : t("hub.saveNote")}
                    </span>
                  </button>
                  <button
                    type="button"
                    className="ps-btn ps-btn-ghost ps-btn-sm"
                    disabled={savingQuickNote}
                    onClick={handleCancelQuickNoteEdit}
                  >
                    {t("common.cancel")}
                  </button>
                </div>
              </>
            ) : (
              <>
                {notePreviewLines.length > 0 ? (
                  <div className="ps-hub-note-lines">
                    {notePreviewLines.map((line, i) => (
                      <p key={i} className="ps-hub-note-line">
                        {line}
                      </p>
                    ))}
                  </div>
                ) : (
                  <div className="ps-hub-card-sub">
                    {game.installed
                      ? t("hub.quickNotesPlaceholder")
                      : t("hub.installForNotes")}
                  </div>
                )}
                {game.installedRecord && (
                  <div className="ps-hub-card-actions">
                    <button
                      type="button"
                      className="ps-btn ps-btn-sm"
                      onClick={handleStartQuickNoteEdit}
                    >
                      <Pencil size={13} strokeWidth={1.7} />
                      <span>{t("hub.editNote")}</span>
                    </button>
                    <button
                      type="button"
                      className="ps-btn ps-btn-ghost ps-btn-sm"
                      onClick={() =>
                        onTogglePinNotes(game.installedRecord!, properties?.notes)
                      }
                    >
                      <Pin size={13} strokeWidth={1.7} />
                      <span>{isPinned ? t("hub.unpinNote") : t("hub.pinOverlay")}</span>
                    </button>
                  </div>
                )}
              </>
            )}
          </div>

          {mods.map((mod, idx) => {
            const cardIdx = idx + 2;
            const modGrad = getCoverGradient(mod.name);
            return (
              <div
                key={mod.mod_id}
                ref={(el) => setCardRef(notesRowIdx, cardIdx, el)}
                className={`ps-hub-card ps-hub-addon-card interactive ${isCardFocused(notesRowIdx, cardIdx) ? "focused" : ""}`}
                onMouseEnter={() => handleCardHover(notesRowIdx, cardIdx)}
                onClickCapture={() => glideCardIfClipped(notesRowIdx, cardIdx)}
                onClick={() => handleToggleMod(mod)}
              >
                <div
                  className="ps-hub-addon-art"
                  style={{ background: modGrad.background }}
                >
                  <Puzzle size={26} strokeWidth={1.5} />
                  <span className="ps-hub-addon-ver">v{mod.version}</span>
                </div>
                <div className="ps-hub-addon-caption">
                  <div className="ps-hub-addon-text">
                    <span className="ps-hub-media-title">{mod.name}</span>
                    <span className="ps-hub-media-sub">
                      {t("hub.byAuthor")} {mod.author}
                    </span>
                  </div>
                  <button
                    type="button"
                    role="switch"
                    aria-checked={mod.enabled}
                    aria-label={mod.name}
                    className={`ps-switch ${mod.enabled ? "on" : ""}`}
                    disabled={togglingModId === mod.mod_id}
                    onClick={(event) => {
                      event.stopPropagation();
                      handleToggleMod(mod);
                    }}
                  />
                </div>
              </div>
            );
          })}

          {game.installedRecord ? (
            <button
              ref={(el) => setCardRef(notesRowIdx, mods.length + 2, el)}
              type="button"
              className={`ps-hub-card ps-hub-addon-manage ${isCardFocused(notesRowIdx, mods.length + 2) ? "focused" : ""}`}
              onMouseEnter={() => handleCardHover(notesRowIdx, mods.length + 2)}
              onClickCapture={() => glideCardIfClipped(notesRowIdx, mods.length + 2)}
              onClick={() => onOpenProperties(game.installedRecord!, "mods")}
            >
              <Puzzle size={24} strokeWidth={1.6} />
              <span className="ps-hub-action-title">{t("hub.manageMods")}</span>
              <span className="ps-hub-card-sub">
                {mods.length > 0
                  ? `${mods.length} ${t("hub.installedCount")}`
                  : t("hub.addOrConfigure")}
              </span>
            </button>
          ) : (
            <div
              ref={(el) => setCardRef(notesRowIdx, mods.length + 2, el)}
              className={`ps-hub-card ps-hub-info-card static ${isCardFocused(notesRowIdx, mods.length + 2) ? "focused" : ""}`}
              onMouseEnter={() => handleCardHover(notesRowIdx, mods.length + 2)}
              onClickCapture={() => glideCardIfClipped(notesRowIdx, mods.length + 2)}
            >
              <div className="ps-hub-card-value-sm">{t("hub.modsAfterInstall")}</div>
              <div className="ps-hub-card-sub">{t("hub.modsAfterInstallDesc")}</div>
            </div>
          )}
        </div>
      </section>

      <section
        ref={(el) => {
          rowRefs.current[friendsRowIdx] = el;
        }}
        data-hub-row={friendsRowIdx}
        className={`ps-hub-row ${rowDepthClass(friendsRowIdx)}`}
      >
        <div className="ps-hub-section-head">
          <h2 className="ps-hub-section-title">{t("hub.friendsAndDetails")}</h2>
        </div>

        <div
          ref={(el) => {
            railRefs.current[friendsRowIdx] = el;
          }}
          className="ps-hub-cards-rail"
        >
          <div
            ref={(el) => setCardRef(friendsRowIdx, 0, el)}
            className={`ps-hub-card ps-hub-note-card ${isCardFocused(friendsRowIdx, 0) ? "focused" : ""}`}
            onMouseEnter={() => handleCardHover(friendsRowIdx, 0)}
            onClickCapture={() => glideCardIfClipped(friendsRowIdx, 0)}
          >
            <div className="ps-hub-card-kicker">
              {game.revoked ? (
                <ShieldAlert size={14} strokeWidth={1.7} />
              ) : (
                <ShieldCheck size={14} strokeWidth={1.7} />
              )}
              <span>{t("hub.trustAndFiles")}</span>
            </div>
            <div className="ps-hub-card-value-sm">
              {trustStatusLabel}, v{game.version}
            </div>
            <div className="ps-hub-card-sub ps-hub-clamp-2">
              {t("hub.curators")}: {curatorsList}
              {swarmStatus && swarmStatus.swarm_peers_count > 0
                ? `, ${t("hub.swarm")}: ${formatCountLabel(
                    swarmStatus.swarm_peers_count,
                    lang,
                    "peer",
                    "peers",
                    "пир",
                    "пира",
                    "пиров"
                  )}`
                : ""}
              {swarmStatus?.self_seeding ? `, ${t("hub.reseedingActive")}` : ""}
            </div>
            <div className="ps-hub-card-actions">
              {game.installedRecord && (
                <button
                  type="button"
                  className="ps-btn ps-btn-sm"
                  onClick={() => onVerifyGame(game.installedRecord!)}
                >
                  <CheckCircle2 size={13} strokeWidth={1.7} />
                  <span>{t("menu.verifyFiles")}</span>
                </button>
              )}
              <button
                type="button"
                className="ps-btn ps-btn-ghost ps-btn-sm"
                onClick={() => onOpenTrustDetail(game.sourceId, game.gameId)}
              >
                {t("hub.trustInfo")}
              </button>
            </div>
          </div>

          {friendsPlayingThis.length > 0 ? (
            matchingFriends.map((friend, idx) => (
              <button
                key={friend.nodeId}
                ref={(el) => setCardRef(friendsRowIdx, idx + 1, el)}
                type="button"
                className={`ps-hub-card ps-hub-friend-card ${isCardFocused(friendsRowIdx, idx + 1) ? "focused" : ""}`}
                onMouseEnter={() => handleCardHover(friendsRowIdx, idx + 1)}
                onClickCapture={() => glideCardIfClipped(friendsRowIdx, idx + 1)}
                onClick={onOpenFriends}
              >
                <span className="ps-avatar">
                  {friend.displayName.slice(0, 1).toUpperCase()}
                </span>
                <div className="ps-hub-friend-body">
                  <span className="ps-hub-media-title">{friend.displayName}</span>
                  <span className="ps-hub-media-sub">
                    {friend.isPlayingThis
                      ? t("hub.playingNow")
                      : friend.currentGame
                        ? `${t("common.playing")} ${friend.currentGame}`
                        : t("common.online")}
                  </span>
                </div>
              </button>
            ))
          ) : (
            <>
              <div
                ref={(el) => setCardRef(friendsRowIdx, 1, el)}
                className={`ps-hub-card ps-hub-info-card ps-hub-info-wide interactive ${isCardFocused(friendsRowIdx, 1) ? "focused" : ""}`}
                onMouseEnter={() => handleCardHover(friendsRowIdx, 1)}
                onClickCapture={() => glideCardIfClipped(friendsRowIdx, 1)}
                onClick={onOpenFriends}
              >
                <div className="ps-hub-card-kicker">
                  <Users size={14} strokeWidth={1.7} />
                  <span>{t("hub.friends")}</span>
                </div>
                <div className="ps-hub-card-value-sm">{t("hub.noFriendsPlaying")}</div>
                <div className="ps-hub-card-footer-row">
                  <span className="ps-hub-card-sub">
                    {matchingFriends.length > 0
                      ? `${matchingFriends.length} ${t("hub.onlineInPeerdeck")}`
                      : t("hub.connectFriendsHint")}
                  </span>
                  <button
                    type="button"
                    className="ps-btn ps-btn-sm"
                    onClick={(event) => {
                      event.stopPropagation();
                      onOpenFriends();
                    }}
                  >
                    {t("hub.openFriends")}
                  </button>
                </div>
              </div>

              {matchingFriends.slice(0, 4).map((friend, idx) => (
                <button
                  key={friend.nodeId}
                  ref={(el) => setCardRef(friendsRowIdx, idx + 2, el)}
                  type="button"
                  className={`ps-hub-card ps-hub-friend-card ${isCardFocused(friendsRowIdx, idx + 2) ? "focused" : ""}`}
                  onMouseEnter={() => handleCardHover(friendsRowIdx, idx + 2)}
                  onClickCapture={() => glideCardIfClipped(friendsRowIdx, idx + 2)}
                  onClick={onOpenFriends}
                >
                  <span className="ps-avatar">
                    {friend.displayName.slice(0, 1).toUpperCase()}
                  </span>
                  <div className="ps-hub-friend-body">
                    <span className="ps-hub-media-title">{friend.displayName}</span>
                    <span className="ps-hub-media-sub">
                      {friend.currentGame
                        ? `${t("common.playing")} ${friend.currentGame}`
                        : t("common.online")}
                    </span>
                  </div>
                </button>
              ))}
            </>
          )}
        </div>
      </section>

      {activeShot && (
        <div
          className="ps-lightbox"
          role="dialog"
          aria-modal="true"
          aria-label={t("hub.screenshots")}
          onClick={() => setLightboxIndex(null)}
        >
          <img
            src={activeShot.preview_url}
            alt={activeShot.caption || game.title}
            onClick={(e) => e.stopPropagation()}
          />
          <div className="ps-lightbox-bar" onClick={(e) => e.stopPropagation()}>
            <div className="ps-lightbox-meta">
              <strong>
                {activeShot.caption || `${game.title} ${t("hub.capture")}`}
              </strong>
              <span>
                {formatDateTime(activeShot.captured_at, lang)}, {activeShot.width}x
                {activeShot.height}
              </span>
            </div>
            <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
              {screenshots.length > 1 && (
                <>
                  <button
                    type="button"
                    className="ps-icon-btn"
                    disabled={lightboxIndex === 0}
                    onClick={() =>
                      setLightboxIndex((prev) =>
                        prev === null ? null : Math.max(0, prev - 1)
                      )
                    }
                    aria-label={t("media.prev")}
                  >
                    <ChevronLeft size={16} />
                  </button>
                  <button
                    type="button"
                    className="ps-icon-btn"
                    disabled={lightboxIndex === screenshots.length - 1}
                    onClick={() =>
                      setLightboxIndex((prev) =>
                        prev === null
                          ? null
                          : Math.min(screenshots.length - 1, prev + 1)
                      )
                    }
                    aria-label={t("media.next")}
                  >
                    <ChevronRight size={16} />
                  </button>
                </>
              )}
              <button
                type="button"
                className="ps-icon-btn"
                onClick={() => setLightboxIndex(null)}
                aria-label={t("common.close")}
              >
                <X size={16} />
              </button>
            </div>
          </div>
        </div>
      )}

      {activeNewsItem && (
        <div
          className="ps-modal-backdrop"
          role="presentation"
          onClick={() => setActiveNewsItem(null)}
        >
          <div
            className="ps-modal ps-news-reader-modal"
            role="dialog"
            aria-modal="true"
            aria-label={activeNewsItem.title}
            onClick={(event) => event.stopPropagation()}
          >
            <div className="ps-modal-header">
              <div className="ps-news-reader-head-meta">
                <span className="ps-news-reader-feed">
                  <Newspaper size={14} strokeWidth={1.75} />
                  <span>{activeNewsItem.feed_label || t("hub.officialNews")}</span>
                </span>
                {activeNewsItem.author && (
                  <span>
                    {t("hub.byPrefix")} {activeNewsItem.author}
                  </span>
                )}
                {activeNewsItem.date_unix > 0 && (
                  <span>{formatUnixDateTime(activeNewsItem.date_unix, lang)}</span>
                )}
              </div>
              <button
                type="button"
                className="ps-icon-btn"
                onClick={() => setActiveNewsItem(null)}
                aria-label={t("common.close")}
              >
                <X size={16} />
              </button>
            </div>

            <div className="ps-modal-body ps-news-reader-body">
              <h2 className="ps-news-reader-title">{activeNewsItem.title}</h2>
              {buildNewsParagraphs(activeNewsItem.contents).map((para, idx) => (
                <p key={idx} className="ps-news-reader-para">
                  {para}
                </p>
              ))}
            </div>

            <div className="ps-news-reader-footer">
              {isSafeHttpsUrl(activeNewsItem.url) && (
                <a
                  href={activeNewsItem.url}
                  target="_blank"
                  rel="noopener noreferrer"
                  className="ps-cta-primary ps-hub-cta"
                >
                  <ExternalLink size={14} strokeWidth={1.85} />
                  <span>{t("hub.readFullPost")}</span>
                </a>
              )}
              <button
                type="button"
                className="ps-btn"
                onClick={() => setActiveNewsItem(null)}
              >
                {t("common.close")}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
