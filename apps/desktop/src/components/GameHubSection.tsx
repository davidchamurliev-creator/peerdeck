import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowDownToLine,
  ArrowUpCircle,
  Award,
  Camera,
  Cast,
  CheckCircle2,
  ChevronLeft,
  ChevronRight,
  ChevronUp,
  Clock,
  CloudUpload,
  ExternalLink,
  FileText,
  Film,
  HardDrive,
  MoreHorizontal,
  Newspaper,
  Pause,
  Pin,
  Play,
  Plus,
  Puzzle,
  RefreshCw,
  Settings2,
  ShieldAlert,
  ShieldCheck,
  Trash2,
  Users,
  X
} from "lucide-react";
import * as api from "../api/client";
import type {
  DownloadView,
  GameDetailView,
  GameModView,
  GameNewsItemView,
  GameProperties,
  GameSwarmStatusView,
  GameTrophiesView,
  GameUpdateNoticeView,
  InstalledGameView,
  PlaytimeAnalyticsView,
  PropertiesTab,
  SaveBackupView,
  ScreenshotView,
  SocialStateView,
  TrophyTier
} from "../types/opendepot";
import {
  formatDateOnly,
  formatDateTime,
  formatHubPlaytime,
  formatRelativeDate,
  formatTrophyRarity,
  getCoverGradient
} from "../utils/format";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import { playConfirmChime, playFocusTick } from "../utils/sound";
import type {
  LocalOverlayHandlers,
  NavigationHandlers,
  UnifiedGameItem
} from "./HomeView";
import { SafeImage } from "./SafeImage";

interface GameHubSectionProps {
  game: UnifiedGameItem;
  expanded: boolean;
  isFocused: boolean;
  activeDownload: DownloadView | undefined;
  updateNotice?: GameUpdateNoticeView | null;
  social: SocialStateView | null;
  pinnedNotesGameId: string | null;
  hubRefreshVersion: number;
  scrollRef: React.RefObject<HTMLDivElement | null>;
  moonlightReady?: boolean;
  lang?: ResolvedUiLanguage;
  onRegisterLocalOverlay: (handlers: LocalOverlayHandlers | null) => void;
  onRegisterHubNav?: (handlers: NavigationHandlers | null) => void;
  onExpand: () => void;
  onCollapse: () => void;
  onViewUpdateInStore?: (title: string) => void;
  onStartGameUpdate?: (notice: GameUpdateNoticeView) => Promise<void> | void;
  onLaunchGame: (sourceId: string, gameId: string) => Promise<void>;
  onStreamGame?: (gameId: string, title?: string) => Promise<void>;
  onDownloadGame: (game: UnifiedGameItem) => Promise<void>;
  onPauseDownload: (downloadId: string) => Promise<void>;
  onResumeDownload: (downloadId: string) => Promise<void>;
  onOpenProperties: (game: InstalledGameView, tab: PropertiesTab) => void;
  onOpenStorageSettings: () => void;
  onOpenFriends: () => void;
  onOpenTrophiesShowcase?: () => void;
  onVerifyGame: (game: InstalledGameView) => Promise<void>;
  onOpenTrustDetail: (sourceId: string, gameId: string) => Promise<void>;
  onUninstallGame: (sourceId: string, gameId: string) => Promise<void>;
  onTogglePinNotes: (game: InstalledGameView, notes?: string) => void;
  onNotify: (tone: "info" | "success" | "error", message: string) => void;
}

interface HubContextMenuItem {
  id: string;
  label: string;
  icon: typeof Settings2;
  danger?: boolean;
  dividerBefore?: boolean;
  onSelect: () => void;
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

function formatUnixRelative(dateUnix: number): string {
  if (!Number.isFinite(dateUnix) || dateUnix <= 0) {
    return "";
  }
  return formatRelativeDate(new Date(dateUnix * 1000).toISOString());
}

function formatUnixDateTime(dateUnix: number): string {
  if (!Number.isFinite(dateUnix) || dateUnix <= 0) {
    return "";
  }
  return formatDateTime(new Date(dateUnix * 1000).toISOString());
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

export function GameHubSection({
  game,
  expanded,
  isFocused,
  activeDownload,
  updateNotice = null,
  social,
  pinnedNotesGameId,
  hubRefreshVersion,
  scrollRef,
  moonlightReady = false,
  lang = "en",
  onRegisterLocalOverlay,
  onRegisterHubNav,
  onExpand,
  onCollapse,
  onViewUpdateInStore,
  onStartGameUpdate,
  onLaunchGame,
  onStreamGame,
  onDownloadGame,
  onPauseDownload,
  onResumeDownload,
  onOpenProperties,
  onOpenStorageSettings,
  onOpenFriends,
  onOpenTrophiesShowcase,
  onVerifyGame,
  onOpenTrustDetail,
  onUninstallGame,
  onTogglePinNotes,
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
  const [newsItems, setNewsItems] = useState<GameNewsItemView[]>([]);
  const [newsLoading, setNewsLoading] = useState(false);
  const [activeNewsItem, setActiveNewsItem] = useState<GameNewsItemView | null>(null);
  const [hubTrailerUrl, setHubTrailerUrl] = useState<string | null>(null);
  const [hubTrailerOpen, setHubTrailerOpen] = useState(false);
  const [hubTrailerError, setHubTrailerError] = useState(false);
  const [syncingSaves, setSyncingSaves] = useState(false);
  const [syncingTrophies, setSyncingTrophies] = useState(false);
  const [updatingNow, setUpdatingNow] = useState(false);
  const [togglingModId, setTogglingModId] = useState<string | null>(null);
  const [menuOpen, setMenuOpen] = useState(false);
  const [menuFocusIdx, setMenuFocusIdx] = useState(0);
  const [lightboxIndex, setLightboxIndex] = useState<number | null>(null);
  const [focusedSection, setFocusedSection] = useState(0);
  const [focusedCard, setFocusedCard] = useState(0);

  const menuContainerRef = useRef<HTMLDivElement | null>(null);
  const menuItemRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const cardRefs = useRef<Array<Array<HTMLElement | null>>>([]);
  const hubTrailerVideoRef = useRef<HTMLVideoElement | null>(null);
  const topBoundarySinceRef = useRef<number>(Date.now());
  const prevGameKeyRef = useRef<string | null>(null);
  const newsLoadedKeyRef = useRef<string | null>(null);
  const wasExpandedRef = useRef(false);
  const activeGameKeyRef = useRef<string>(game.key);
  activeGameKeyRef.current = game.key;

  const setCardRef = useCallback(
    (sectionIdx: number, cardIdx: number, el: HTMLElement | null) => {
      if (!cardRefs.current[sectionIdx]) {
        cardRefs.current[sectionIdx] = [];
      }
      cardRefs.current[sectionIdx][cardIdx] = el;
    },
    []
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
      setNewsItems([]);
      setNewsLoading(false);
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
      setMenuOpen(false);
      setMenuFocusIdx(0);
      setLightboxIndex(null);
      setFocusedSection(0);
      setFocusedCard(0);
      if (scrollRef.current) {
        scrollRef.current.scrollTop = 0;
      }
      topBoundarySinceRef.current = Date.now();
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
          analyticsRes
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
          })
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
  }, [
    game.key,
    game.sourceId,
    game.gameId,
    game.installed,
    hubRefreshVersion,
    scrollRef
  ]);

  useEffect(() => {
    if (!expanded) {
      return;
    }
    const requestGameKey = game.key;
    if (newsLoadedKeyRef.current === requestGameKey) {
      return;
    }
    let active = true;
    newsLoadedKeyRef.current = requestGameKey;
    setNewsLoading(true);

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
      })
      .finally(() => {
        if (active && activeGameKeyRef.current === requestGameKey) {
          setNewsLoading(false);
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

    return () => {
      active = false;
    };
  }, [expanded, game.key, game.sourceId, game.gameId, game.title]);

  useEffect(() => {
    if ((!hubTrailerOpen || !expanded) && hubTrailerVideoRef.current) {
      hubTrailerVideoRef.current.pause();
    }
  }, [hubTrailerOpen, expanded]);

  useEffect(() => {
    return () => {
      if (hubTrailerVideoRef.current) {
        hubTrailerVideoRef.current.pause();
      }
    };
  }, []);

  useEffect(() => {
    if (expanded && !wasExpandedRef.current) {
      setFocusedSection(0);
      setFocusedCard(0);
      setMenuOpen(false);
      if (scrollRef.current) {
        scrollRef.current.scrollTop = 0;
      }
      topBoundarySinceRef.current = Date.now();
    } else if (!expanded && wasExpandedRef.current) {
      setMenuOpen(false);
      setLightboxIndex(null);
      setActiveNewsItem(null);
      setHubTrailerOpen(false);
      if (scrollRef.current) {
        scrollRef.current.scrollTop = 0;
      }
    }
    wasExpandedRef.current = expanded;
  }, [expanded, scrollRef]);

  const menuItems = useMemo<HubContextMenuItem[]>(() => {
    if (game.installedRecord) {
      const record = game.installedRecord;
      const items: HubContextMenuItem[] = [];
      if (moonlightReady && onStreamGame && !game.revoked) {
        items.push({
          id: "stream",
          label: t("moonlight.streamAction"),
          icon: Cast,
          onSelect: () => {
            onStreamGame(game.gameId, game.title).catch(() => {});
          }
        });
      }
      items.push(
        {
          id: "properties",
          label: t("menu.properties"),
          icon: Settings2,
          onSelect: () => onOpenProperties(record, "general")
        },
        {
          id: "saves",
          label: t("menu.saves"),
          icon: CloudUpload,
          onSelect: () => onOpenProperties(record, "saves")
        },
        {
          id: "trophies",
          label: t("menu.trophies"),
          icon: Award,
          onSelect: () => onOpenProperties(record, "trophies")
        },
        {
          id: "screenshots",
          label: t("menu.screenshots"),
          icon: Camera,
          onSelect: () => onOpenProperties(record, "screenshots")
        },
        {
          id: "notes",
          label: t("menu.notes"),
          icon: FileText,
          onSelect: () => onOpenProperties(record, "notes")
        },
        {
          id: "mods",
          label: t("menu.mods"),
          icon: Puzzle,
          onSelect: () => onOpenProperties(record, "mods")
        },
        {
          id: "storage",
          label: t("menu.storageAndMove"),
          icon: HardDrive,
          dividerBefore: true,
          onSelect: () => onOpenStorageSettings()
        },
        {
          id: "verify",
          label: t("menu.verifyFiles"),
          icon: CheckCircle2,
          onSelect: () => {
            onVerifyGame(record).catch(() => {});
          }
        },
        {
          id: "trust",
          label: t("menu.trustAndSecurity"),
          icon: ShieldCheck,
          onSelect: () => {
            onOpenTrustDetail(game.sourceId, game.gameId).catch(() => {});
          }
        },
        {
          id: "uninstall",
          label: t("menu.uninstall"),
          icon: Trash2,
          danger: true,
          dividerBefore: true,
          onSelect: () => {
            onUninstallGame(game.sourceId, game.gameId).catch(() => {});
          }
        }
      );
      return items;
    }

    const items: HubContextMenuItem[] = [];
    if (moonlightReady && onStreamGame && !game.revoked) {
      items.push({
        id: "stream",
        label: t("moonlight.streamAction"),
        icon: Cast,
        onSelect: () => {
          onStreamGame(game.gameId, game.title).catch(() => {});
        }
      });
    }
    items.push({
      id: "trust",
      label: t("menu.trustAndSecurity"),
      icon: ShieldCheck,
      onSelect: () => {
        onOpenTrustDetail(game.sourceId, game.gameId).catch(() => {});
      }
    });
    if (!game.revoked && activeDownload) {
      items.push({
        id: "transfer-toggle",
        label:
          activeDownload.state === "paused"
            ? t("menu.resumeDownload")
            : t("menu.pauseDownload"),
        icon: activeDownload.state === "paused" ? Play : Pause,
        onSelect: () => {
          if (activeDownload.state === "paused") {
            onResumeDownload(activeDownload.download_id).catch(() => {});
          } else {
            onPauseDownload(activeDownload.download_id).catch(() => {});
          }
        }
      });
    } else if (!game.revoked) {
      items.push({
        id: "download",
        label: t("home.download"),
        icon: ArrowDownToLine,
        onSelect: () => {
          onDownloadGame(game).catch(() => {});
        }
      });
    }
    return items;
  }, [
    lang,
    game,
    activeDownload,
    onOpenProperties,
    onOpenStorageSettings,
    onVerifyGame,
    onOpenTrustDetail,
    onUninstallGame,
    onResumeDownload,
    onPauseDownload,
    onDownloadGame,
    moonlightReady,
    onStreamGame
  ]);

  useEffect(() => {
    if (menuOpen) {
      setMenuFocusIdx(0);
    }
  }, [menuOpen]);

  useEffect(() => {
    if (!menuOpen) {
      return;
    }
    const node = menuItemRefs.current[menuFocusIdx];
    if (node) {
      node.scrollIntoView({ block: "nearest" });
    }
  }, [menuOpen, menuFocusIdx]);

  const menuActionsRef = useRef<{
    onUp: () => void;
    onDown: () => void;
    onConfirm: () => void;
  }>({
    onUp: () => {},
    onDown: () => {},
    onConfirm: () => {}
  });
  menuActionsRef.current = {
    onUp: () => {
      setMenuFocusIdx((prev) => Math.max(0, prev - 1));
    },
    onDown: () => {
      setMenuFocusIdx((prev) => Math.min(Math.max(0, menuItems.length - 1), prev + 1));
    },
    onConfirm: () => {
      const target = menuItems[menuFocusIdx];
      if (target) {
        setMenuOpen(false);
        target.onSelect();
      }
    }
  };

  useEffect(() => {
    if (!expanded) {
      return;
    }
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
    if (menuOpen) {
      onRegisterLocalOverlay({
        dismiss: () => setMenuOpen(false),
        onUp: () => menuActionsRef.current.onUp(),
        onDown: () => menuActionsRef.current.onDown(),
        onConfirm: () => menuActionsRef.current.onConfirm()
      });
      return () => {
        onRegisterLocalOverlay(null);
      };
    }
    return undefined;
  }, [
    expanded,
    activeNewsItem,
    lightboxIndex,
    menuOpen,
    screenshots.length,
    onRegisterLocalOverlay
  ]);

  useEffect(() => {
    if (!expanded || activeNewsItem === null) {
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
  }, [expanded, activeNewsItem]);

  useEffect(() => {
    if (!expanded || !menuOpen) {
      return;
    }
    const handleOutside = (event: MouseEvent) => {
      if (
        menuContainerRef.current &&
        !menuContainerRef.current.contains(event.target as Node)
      ) {
        setMenuOpen(false);
      }
    };
    const handleMenuKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        setMenuOpen(false);
      } else if (event.key === "ArrowUp") {
        event.preventDefault();
        event.stopPropagation();
        menuActionsRef.current.onUp();
      } else if (event.key === "ArrowDown") {
        event.preventDefault();
        event.stopPropagation();
        menuActionsRef.current.onDown();
      } else if (event.key === "Enter") {
        event.preventDefault();
        event.stopPropagation();
        menuActionsRef.current.onConfirm();
      } else if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
        event.preventDefault();
        event.stopPropagation();
      }
    };
    window.addEventListener("mousedown", handleOutside);
    window.addEventListener("keydown", handleMenuKey, true);
    return () => {
      window.removeEventListener("mousedown", handleOutside);
      window.removeEventListener("keydown", handleMenuKey, true);
    };
  }, [expanded, menuOpen]);

  useEffect(() => {
    if (!expanded || lightboxIndex === null) {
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
  }, [expanded, lightboxIndex, screenshots.length]);

  const handleScroll = useCallback(() => {
    const node = scrollRef.current;
    if (!node) {
      return;
    }
    if (node.scrollTop <= 2) {
      if (topBoundarySinceRef.current === 0) {
        topBoundarySinceRef.current = Date.now();
      }
    } else {
      topBoundarySinceRef.current = 0;
    }
  }, [scrollRef]);

  const handleWheel = useCallback(
    (event: React.WheelEvent<HTMLDivElement>) => {
      if (!expanded || lightboxIndex !== null || activeNewsItem !== null || menuOpen) {
        return;
      }
      const node = scrollRef.current;
      if (!node) {
        return;
      }
      if (
        node.scrollTop <= 2 &&
        event.deltaY < -18 &&
        Math.abs(event.deltaY) >= Math.abs(event.deltaX) &&
        topBoundarySinceRef.current > 0 &&
        Date.now() - topBoundarySinceRef.current > 160
      ) {
        onCollapse();
      }
    },
    [expanded, lightboxIndex, activeNewsItem, menuOpen, scrollRef, onCollapse]
  );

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
  }, [game.installed, game.key, game.installedRecord, game.sourceId, game.gameId, syncingSaves, onNotify, onOpenProperties]);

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
      onNotify("success", "Trophies synced");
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
          `${updated.name} ${updated.enabled ? "enabled" : "disabled"}.`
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

  const showNewsSection = expanded && (newsLoading || newsItems.length > 0);
  const newsSecIdx = showNewsSection ? 1 : -1;
  const trophiesSecIdx = showNewsSection ? 2 : 1;
  const shotsSecIdx = showNewsSection ? 3 : 2;
  const modsSecIdx = showNewsSection ? 4 : 3;
  const friendsSecIdx = showNewsSection ? 5 : 4;
  const notesSecIdx = showNewsSection ? 6 : 5;

  const sectionRowCounts = useMemo(() => {
    const trophiesCount =
      (trophies?.trophies.length ?? 0) > 0
        ? 1 + (trophies?.trophies.length ?? 0)
        : 2;
    const screenshotsCount = screenshots.length + 1;
    const modsCount = mods.length + 1;
    const friendsCount =
      friendsPlayingThis.length > 0
        ? matchingFriends.length
        : 1 + Math.min(4, matchingFriends.length);
    if (showNewsSection) {
      const newsCount = Math.max(1, newsItems.length);
      return [5, newsCount, trophiesCount, screenshotsCount, modsCount, friendsCount, 2];
    }
    return [5, trophiesCount, screenshotsCount, modsCount, friendsCount, 2];
  }, [
    showNewsSection,
    newsItems.length,
    trophies?.trophies.length,
    screenshots.length,
    mods.length,
    friendsPlayingThis.length,
    matchingFriends.length
  ]);

  useEffect(() => {
    setFocusedSection((prev) => Math.min(prev, Math.max(0, sectionRowCounts.length - 1)));
    setFocusedCard((prev) => {
      const maxIdx = Math.max(0, (sectionRowCounts[focusedSection] ?? 1) - 1);
      return Math.min(prev, maxIdx);
    });
  }, [focusedSection, sectionRowCounts]);

  useEffect(() => {
    if (!expanded || !isFocused) {
      return;
    }
    const el = cardRefs.current[focusedSection]?.[focusedCard];
    if (el) {
      el.scrollIntoView({
        behavior: "smooth",
        block: "nearest",
        inline: "nearest"
      });
    }
  }, [expanded, isFocused, focusedSection, focusedCard]);

  const activateFocusedCard = useCallback(() => {
    if (focusedSection === 0) {
      if (focusedCard === 0 || focusedCard === 1 || focusedCard === 2) {
        if (game.installedRecord) {
          onOpenProperties(game.installedRecord, "general");
        }
      } else if (focusedCard === 3) {
        onOpenTrustDetail(game.sourceId, game.gameId).catch(() => {});
      } else if (focusedCard === 4) {
        if (game.installed) {
          handleSyncSaves();
        }
      }
      return;
    }

    if (showNewsSection && focusedSection === newsSecIdx) {
      const targetNews = newsItems[focusedCard];
      if (targetNews) {
        setActiveNewsItem(targetNews);
      }
      return;
    }

    if (focusedSection === trophiesSecIdx) {
      if (game.installedRecord) {
        onOpenProperties(game.installedRecord, "trophies");
      }
      return;
    }

    if (focusedSection === shotsSecIdx) {
      if (focusedCard < screenshots.length) {
        setLightboxIndex(focusedCard);
      } else if (game.installedRecord) {
        onOpenProperties(game.installedRecord, "screenshots");
      }
      return;
    }

    if (focusedSection === modsSecIdx) {
      if (focusedCard < mods.length) {
        const mod = mods[focusedCard];
        if (mod) {
          handleToggleMod(mod);
        }
      } else if (game.installedRecord) {
        onOpenProperties(game.installedRecord, "mods");
      }
      return;
    }

    if (focusedSection === friendsSecIdx) {
      onOpenFriends();
      return;
    }

    if (focusedSection === notesSecIdx) {
      if (focusedCard === 0) {
        if (game.installedRecord) {
          if (properties?.notes?.trim()) {
            onTogglePinNotes(game.installedRecord, properties.notes);
          } else {
            onOpenProperties(game.installedRecord, "notes");
          }
        }
      } else if (focusedCard === 1) {
        if (game.installedRecord) {
          onVerifyGame(game.installedRecord).catch(() => {});
        } else {
          onOpenTrustDetail(game.sourceId, game.gameId).catch(() => {});
        }
      }
    }
  }, [
    focusedSection,
    focusedCard,
    showNewsSection,
    newsSecIdx,
    trophiesSecIdx,
    shotsSecIdx,
    modsSecIdx,
    friendsSecIdx,
    notesSecIdx,
    newsItems,
    game,
    screenshots.length,
    mods,
    properties?.notes,
    onOpenProperties,
    onOpenTrustDetail,
    handleSyncSaves,
    handleToggleMod,
    onOpenFriends,
    onTogglePinNotes,
    onVerifyGame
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
      const rowLen = sectionRowCounts[focusedSection] ?? 1;
      setFocusedCard((prev) => {
        const next = Math.min(Math.max(0, rowLen - 1), prev + 1);
        if (next !== prev) {
          playFocusTick();
        }
        return next;
      });
    },
    onDown: () => {
      if (focusedSection < sectionRowCounts.length - 1) {
        const nextSection = focusedSection + 1;
        const nextRowLen = sectionRowCounts[nextSection] ?? 1;
        playFocusTick();
        setFocusedSection(nextSection);
        setFocusedCard((prev) => Math.min(prev, Math.max(0, nextRowLen - 1)));
      }
    },
    onUp: () => {
      if (focusedSection > 0) {
        const nextSection = focusedSection - 1;
        const nextRowLen = sectionRowCounts[nextSection] ?? 1;
        playFocusTick();
        setFocusedSection(nextSection);
        setFocusedCard((prev) => Math.min(prev, Math.max(0, nextRowLen - 1)));
      } else {
        onCollapse();
      }
    },
    onConfirm: () => {
      playConfirmChime();
      activateFocusedCard();
    },
    onBack: () => {
      onCollapse();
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

  const gradient = getCoverGradient(game.title);
  const activeShot = lightboxIndex !== null ? screenshots[lightboxIndex] ?? null : null;
  const isPinned = pinnedNotesGameId === game.gameId;

  const isCardFocused = (sIdx: number, cIdx: number) =>
    expanded && isFocused && focusedSection === sIdx && focusedCard === cIdx;

  return (
    <div
      ref={scrollRef}
      className={`ps-hub-scroll ${expanded ? "expanded" : "peeking"}`}
      onScroll={handleScroll}
      onWheel={handleWheel}
      onClick={!expanded ? onExpand : undefined}
      aria-label={expanded ? `${game.title} Game Hub` : `Expand ${game.title} Game Hub`}
    >
      {expanded && (
        <div className="ps-hub-sticky-header">
          <div className="ps-hub-sticky-left">
            <div className="ps-hub-cover-thumb">
              <SafeImage
                src={game.coverUrl}
                alt={game.title}
                className="ps-tile-art"
                fallback={
                  <div
                    className="ps-tile-monogram"
                    style={{ background: gradient.background, fontSize: 15 }}
                  >
                    {gradient.monogram}
                  </div>
                }
              />
            </div>
            <h1 className="ps-hub-sticky-title">{game.title}</h1>
          </div>

          <div className="ps-hub-sticky-right" ref={menuContainerRef}>
            {game.revoked ? (
              <button type="button" className="ps-cta-unavailable ps-hub-cta" disabled>
                {t("home.unavailable")}
              </button>
            ) : activeDownload ? (
              <button
                type="button"
                className="ps-cta-progress ps-hub-cta"
                onClick={() => {
                  if (activeDownload.state === "paused") {
                    onResumeDownload(activeDownload.download_id);
                  } else {
                    onPauseDownload(activeDownload.download_id);
                  }
                }}
              >
                <span
                  className="ps-cta-progress-fill"
                  style={{
                    width: `${Math.min(100, Math.max(0, activeDownload.progress_percent))}%`
                  }}
                />
                <span className="ps-cta-progress-content">
                  {activeDownload.state === "paused" ? (
                    <Play size={14} />
                  ) : (
                    <Pause size={14} />
                  )}
                  <span>
                    {activeDownload.state === "paused"
                      ? `${t("home.paused")} ${Math.round(activeDownload.progress_percent)}%`
                      : `${Math.round(activeDownload.progress_percent)}%`}
                  </span>
                </span>
              </button>
            ) : game.installed ? (
              <button
                type="button"
                className="ps-cta-primary ps-hub-cta"
                onClick={() => onLaunchGame(game.sourceId, game.gameId)}
              >
                {t("home.play")}
              </button>
            ) : (
              <button
                type="button"
                className="ps-cta-primary ps-hub-cta"
                onClick={() => onDownloadGame(game)}
              >
                {t("home.download")}
              </button>
            )}

            {moonlightReady && onStreamGame && !game.revoked && (
              <button
                type="button"
                className="ps-hub-back-pill ps-hub-stream-pill"
                onClick={() => {
                  onStreamGame(game.gameId, game.title).catch(() => {});
                }}
                title={t("moonlight.streamBtn")}
                aria-label={`${t("moonlight.streamAction")} ${game.title}`}
              >
                <Cast size={15} strokeWidth={1.8} />
                <span>{t("moonlight.streamAction")}</span>
              </button>
            )}

            <button
              type="button"
              className="ps-circle-btn ps-hub-circle"
              onClick={() => setMenuOpen((prev) => !prev)}
              aria-label={t("home.moreOptions")}
              aria-expanded={menuOpen}
            >
              <MoreHorizontal size={18} strokeWidth={1.8} />
            </button>

            <button
              type="button"
              className="ps-hub-back-pill"
              onClick={onCollapse}
              aria-label={t("common.back")}
              title={t("common.back")}
            >
              <ChevronUp size={15} strokeWidth={1.8} />
              <span>{t("common.back")}</span>
            </button>

            {menuOpen && (
              <div className="ps-context-menu ps-hub-context-menu" role="menu">
                {menuItems.map((item, idx) => {
                  const Icon = item.icon;
                  return (
                    <div key={item.id}>
                      {item.dividerBefore && <div className="ps-context-divider" />}
                      <button
                        ref={(el) => {
                          menuItemRefs.current[idx] = el;
                        }}
                        type="button"
                        role="menuitem"
                        className={`ps-context-item ${item.danger ? "danger" : ""} ${menuFocusIdx === idx ? "focused" : ""}`}
                        onMouseEnter={() => setMenuFocusIdx(idx)}
                        onClick={() => {
                          setMenuOpen(false);
                          item.onSelect();
                        }}
                      >
                        <Icon size={16} strokeWidth={1.7} />
                        <span>{item.label}</span>
                      </button>
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        </div>
      )}

      <div className={`ps-hub-content ${expanded ? "" : "peeking"}`}>
        <section className="ps-hub-section">
          {expanded && (
            <h2 className="ps-hub-section-title">{t("hub.overviewAndPlaytime")}</h2>
          )}
          {expanded && updateNotice && (
            <div className="ps-update-banner ps-hub-update-banner" role="status">
              <div className="ps-update-banner-icon" aria-hidden="true">
                <ArrowUpCircle size={18} strokeWidth={1.75} />
              </div>
              <div className="ps-update-banner-main">
                <div className="ps-update-banner-kicker">
                  <span>{t("updates.available")}</span>
                  <span>{updateNotice.latest_source_name}</span>
                  <span>{formatDateOnly(updateNotice.latest_upload_date)}</span>
                </div>
                <div className="ps-update-banner-title">
                  {updateNotice.latest_raw_title}
                </div>
              </div>
              <div className="ps-update-banner-actions">
                {onStartGameUpdate && (
                  <button
                    type="button"
                    className="ps-cta-primary ps-hub-cta"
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
                    <ArrowDownToLine size={15} />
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
                    <span>{t("updates.viewInStore")}</span>
                  </button>
                )}
              </div>
            </div>
          )}
          <div className="ps-hub-row">
            <div
              ref={(el) => setCardRef(0, 0, el)}
              className={`ps-hub-card ps-hub-info-card ${isCardFocused(0, 0) ? "focused" : ""}`}
              onMouseEnter={() => {
                if (expanded && isFocused) {
                  setFocusedSection(0);
                  setFocusedCard(0);
                }
              }}
              onClick={() => {
                if (!expanded) {
                  return;
                }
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
                {formatHubPlaytime(game.playtimeSeconds)}
              </div>
              <div className="ps-hub-card-sub">
                {game.installed
                  ? t("hub.totalSessionTime")
                  : t("hub.installToTrackPlaytime")}
              </div>
            </div>

            <div
              ref={(el) => setCardRef(0, 1, el)}
              className={`ps-hub-card ps-hub-info-card ${isCardFocused(0, 1) ? "focused" : ""}`}
              onMouseEnter={() => {
                if (expanded && isFocused) {
                  setFocusedSection(0);
                  setFocusedCard(1);
                }
              }}
              onClick={() => {
                if (!expanded) {
                  return;
                }
                if (game.installedRecord) {
                  onOpenProperties(game.installedRecord, "general");
                }
              }}
            >
              <div className="ps-hub-card-kicker">
                <span>{t("hub.lastPlayed")}</span>
              </div>
              <div className="ps-hub-card-value">
                {formatRelativeDate(game.lastPlayedAt)}
              </div>
              <div className="ps-hub-card-sub">
                {game.lastPlayedAt
                  ? formatDateOnly(game.lastPlayedAt)
                  : t("hub.noSessionsYet")}
              </div>
            </div>

            <div
              ref={(el) => setCardRef(0, 2, el)}
              className={`ps-hub-card ps-hub-info-card ps-hub-spark-card ${isCardFocused(0, 2) ? "focused" : ""}`}
              onMouseEnter={() => {
                if (expanded && isFocused) {
                  setFocusedSection(0);
                  setFocusedCard(2);
                }
              }}
              onClick={() => {
                if (!expanded) {
                  return;
                }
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
                            seconds: 0,
                            sessions: 0
                          })),
                          ...rawDays
                        ];
                  const maxSec = Math.max(
                    1,
                    ...points.map((pt) => pt.seconds)
                  );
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
                            ? `${pt.date}, ${formatHubPlaytime(pt.seconds)}`
                            : `${pt.date}, 0 min`
                        }
                      />
                    );
                  });
                })()}
              </div>
              <div className="ps-hub-card-footer-row">
                <span className="ps-hub-card-value-sm">
                  {playtimeAnalytics && playtimeAnalytics.last_14_days_seconds > 0
                    ? formatHubPlaytime(playtimeAnalytics.last_14_days_seconds)
                    : t("hub.noRecentPlay")}
                </span>
                <span className="ps-hub-card-sub">
                  {playtimeAnalytics
                    ? `${playtimeAnalytics.session_count} ${playtimeAnalytics.session_count === 1 ? t("hub.session") : t("hub.sessions")}`
                    : t("hub.last14Days")}
                </span>
              </div>
            </div>

            <div
              ref={(el) => setCardRef(0, 3, el)}
              className={`ps-hub-card ps-hub-info-card ps-hub-info-wide ${isCardFocused(0, 3) ? "focused" : ""}`}
              onMouseEnter={() => {
                if (expanded && isFocused) {
                  setFocusedSection(0);
                  setFocusedCard(3);
                }
              }}
              onClick={() => {
                if (!expanded) {
                  return;
                }
                onOpenTrustDetail(game.sourceId, game.gameId).catch(() => {});
              }}
            >
              <div className="ps-hub-card-kicker">
                <span>{t("hub.versionAndStatus")}</span>
              </div>
              <div className="ps-hub-card-value-sm">
                {game.installed
                  ? `${t("hub.installedVersion")} v${game.version}`
                  : `${t("hub.availableInStore")}, v${game.version}`}
              </div>
              <div className="ps-hub-card-sub ps-hub-clamp-2">
                {detail?.summary ||
                  game.catalogRecord?.summary ||
                  properties?.summary ||
                  t("hub.readyInLibrary")}
              </div>
            </div>

            <div
              ref={(el) => setCardRef(0, 4, el)}
              className={`ps-hub-card ps-hub-info-card ps-hub-info-wide ${isCardFocused(0, 4) ? "focused" : ""}`}
              tabIndex={game.installedRecord ? 0 : undefined}
              onMouseEnter={() => {
                if (expanded && isFocused) {
                  setFocusedSection(0);
                  setFocusedCard(4);
                }
              }}
              onClick={
                expanded && game.installedRecord
                  ? () => onOpenProperties(game.installedRecord!, "saves")
                  : undefined
              }
              onKeyDown={
                expanded && game.installedRecord
                  ? (e) => {
                      if (e.target !== e.currentTarget) {
                        return;
                      }
                      if (e.key === "Enter" || e.key === " ") {
                        e.preventDefault();
                        e.stopPropagation();
                        onOpenProperties(game.installedRecord!, "saves");
                      }
                    }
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
                    ? `${backups.length} ${backups.length === 1 ? t("hub.backup") : t("hub.backups")}`
                    : loading
                      ? t("hub.loadingSaves")
                      : t("hub.noBackupsYet")}
              </div>
              <div className="ps-hub-card-footer-row">
                <span className="ps-hub-card-sub">
                  {backups[0]
                    ? `${t("hub.latest")} ${formatRelativeDate(backups[0].created_at)}`
                    : t("hub.encryptedSnapshots")}
                </span>
                {game.installed && (
                  <button
                    type="button"
                    className="ps-btn ps-btn-sm"
                    disabled={syncingSaves}
                    onClick={(event) => {
                      if (!expanded) {
                        return;
                      }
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
          </div>
        </section>

        {showNewsSection && (
          <section className="ps-hub-section">
            <h2 className="ps-hub-section-title">{t("hub.officialNews")}</h2>
            <div className="ps-hub-row">
              {newsLoading && newsItems.length === 0 ? (
                <div
                  ref={(el) => setCardRef(newsSecIdx, 0, el)}
                  className={`ps-hub-card ps-hub-news-card ${isCardFocused(newsSecIdx, 0) ? "focused" : ""}`}
                >
                  <div className="ps-hub-card-kicker">
                    <Newspaper size={14} strokeWidth={1.7} />
                    <span>{t("hub.officialNews")}</span>
                  </div>
                  <div className="ps-hub-card-sub">{t("hub.loadingNews")}</div>
                </div>
              ) : (
                newsItems.map((item, idx) => (
                  <button
                    key={item.gid || `${item.title}-${idx}`}
                    ref={(el) => setCardRef(newsSecIdx, idx, el)}
                    type="button"
                    className={`ps-hub-card ps-hub-news-card ${isCardFocused(newsSecIdx, idx) ? "focused" : ""}`}
                    onMouseEnter={() => {
                      if (expanded && isFocused) {
                        setFocusedSection(newsSecIdx);
                        setFocusedCard(idx);
                      }
                    }}
                    onClick={() => setActiveNewsItem(item)}
                  >
                    <div className="ps-hub-news-head">
                      <span className="ps-hub-news-feed">
                        <Newspaper size={13} strokeWidth={1.75} />
                        <span>{item.feed_label || t("hub.officialNews")}</span>
                      </span>
                      <span className="ps-hub-news-date">
                        {formatUnixRelative(item.date_unix)}
                      </span>
                    </div>
                    <div className="ps-hub-news-title">{item.title}</div>
                    <p className="ps-hub-news-snippet">
                      {buildNewsSnippet(item.contents)}
                    </p>
                  </button>
                ))
              )}
            </div>
          </section>
        )}

        <section className="ps-hub-section">
          <div className="ps-hub-section-head">
            <h2 className="ps-hub-section-title">{t("hub.trophies")}</h2>
            {expanded && onOpenTrophiesShowcase && (
              <button
                type="button"
                className="ps-hub-section-link"
                onClick={onOpenTrophiesShowcase}
              >
                {t("hub.allTrophies")}
              </button>
            )}
          </div>
          <div className="ps-hub-row">
            {game.installedRecord ? (
              <div
                ref={(el) => setCardRef(trophiesSecIdx, 0, el)}
                role="button"
                tabIndex={0}
                className={`ps-hub-card ps-hub-trophy-summary ${isCardFocused(trophiesSecIdx, 0) ? "focused" : ""}`}
                onMouseEnter={() => {
                  if (expanded && isFocused) {
                    setFocusedSection(trophiesSecIdx);
                    setFocusedCard(0);
                  }
                }}
                onClick={() => onOpenProperties(game.installedRecord!, "trophies")}
                onKeyDown={(e) => {
                  if (e.target !== e.currentTarget) {
                    return;
                  }
                  if (e.key === "Enter" || e.key === " ") {
                    e.preventDefault();
                    e.stopPropagation();
                    onOpenProperties(game.installedRecord!, "trophies");
                  }
                }}
              >
                <div className="ps-hub-card-kicker">
                  <Award size={14} strokeWidth={1.7} />
                  <span>{t("hub.progress")}</span>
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
                  <button
                    type="button"
                    className="ps-btn ps-btn-sm"
                    disabled={syncingTrophies}
                    onClick={(event) => {
                      if (!expanded) {
                        return;
                      }
                      event.stopPropagation();
                      handleSyncTrophies();
                    }}
                  >
                    <RefreshCw size={13} strokeWidth={1.8} />
                    <span>
                      {syncingTrophies ? t("hub.syncing") : t("hub.syncTrophies")}
                    </span>
                  </button>
                </div>
              </div>
            ) : (
              <div
                ref={(el) => setCardRef(trophiesSecIdx, 0, el)}
                className={`ps-hub-card ps-hub-trophy-summary static ${isCardFocused(trophiesSecIdx, 0) ? "focused" : ""}`}
                onMouseEnter={() => {
                  if (expanded && isFocused) {
                    setFocusedSection(trophiesSecIdx);
                    setFocusedCard(0);
                  }
                }}
              >
                <div className="ps-hub-card-kicker">
                  <Award size={14} strokeWidth={1.7} />
                  <span>{t("hub.progress")}</span>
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
                  <span className="ps-hub-card-sub" style={{ marginLeft: "auto" }}>
                    {trophySummary.percent}%
                  </span>
                </div>
              </div>
            )}

            {(trophies?.trophies ?? []).map((trophy, idx) => {
              const iconSrc = trophy.unlocked
                ? trophy.icon_url
                : (trophy.icon_gray_url ?? trophy.icon_url);
              const rarityLabel = formatTrophyRarity(trophy.rarity_percent, true);
              return (
                <button
                  key={trophy.trophy_id}
                  ref={(el) => setCardRef(trophiesSecIdx, idx + 1, el)}
                  type="button"
                  className={`ps-hub-card ps-hub-trophy-card ${trophy.unlocked ? "" : "locked"} ${isCardFocused(trophiesSecIdx, idx + 1) ? "focused" : ""}`}
                  onMouseEnter={() => {
                    if (expanded && isFocused) {
                      setFocusedSection(trophiesSecIdx);
                      setFocusedCard(idx + 1);
                    }
                  }}
                  onClick={() => {
                    if (game.installedRecord) {
                      onOpenProperties(game.installedRecord, "trophies");
                    }
                  }}
                >
                  <div className="ps-hub-trophy-top">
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
                    <div className="ps-hub-trophy-meta">
                      <span className="ps-hub-trophy-title">{trophy.title}</span>
                      <span className="ps-hub-card-sub">
                        {trophy.unlocked
                          ? `${t("hub.unlocked")} ${formatDateOnly(trophy.unlocked_at)}`
                          : `${t("hub.progress")} ${trophy.progress_current} / ${trophy.progress_target}`}
                      </span>
                    </div>
                  </div>
                  <p className="ps-hub-trophy-desc">{trophy.description}</p>
                  {rarityLabel && (
                    <div className="ps-hub-trophy-rarity">{rarityLabel}</div>
                  )}
                </button>
              );
            })}

            {(!trophies || trophies.trophies.length === 0) && (
              <div
                ref={(el) => setCardRef(trophiesSecIdx, 1, el)}
                className={`ps-hub-card ps-hub-info-card ${isCardFocused(trophiesSecIdx, 1) ? "focused" : ""}`}
                onMouseEnter={() => {
                  if (expanded && isFocused) {
                    setFocusedSection(trophiesSecIdx);
                    setFocusedCard(1);
                  }
                }}
              >
                <div className="ps-hub-card-value-sm">
                  {game.installed
                    ? t("hub.noTrophiesYet")
                    : t("hub.installToEarnTrophies")}
                </div>
                <div className="ps-hub-card-sub">{t("hub.trophiesTrackHint")}</div>
              </div>
            )}
          </div>
        </section>

        <section className="ps-hub-section">
          <div className="ps-hub-section-head">
            <h2 className="ps-hub-section-title">{t("hub.screenshots")}</h2>
            {expanded && hubTrailerUrl && !hubTrailerError && (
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
          {expanded && hubTrailerOpen && hubTrailerUrl && !hubTrailerError && (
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
          <div className="ps-hub-row">
            {screenshots.map((shot, idx) => (
              <button
                key={shot.screenshot_id}
                ref={(el) => setCardRef(shotsSecIdx, idx, el)}
                type="button"
                className={`ps-hub-card ps-hub-media-card ${isCardFocused(shotsSecIdx, idx) ? "focused" : ""}`}
                onMouseEnter={() => {
                  if (expanded && isFocused) {
                    setFocusedSection(shotsSecIdx);
                    setFocusedCard(idx);
                  }
                }}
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
                    {formatDateTime(shot.captured_at)}
                  </span>
                </div>
              </button>
            ))}

            {game.installedRecord ? (
              <button
                ref={(el) => setCardRef(shotsSecIdx, screenshots.length, el)}
                type="button"
                className={`ps-hub-card ps-hub-action-card ${isCardFocused(shotsSecIdx, screenshots.length) ? "focused" : ""}`}
                onMouseEnter={() => {
                  if (expanded && isFocused) {
                    setFocusedSection(shotsSecIdx);
                    setFocusedCard(screenshots.length);
                  }
                }}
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
                ref={(el) => setCardRef(shotsSecIdx, screenshots.length, el)}
                className={`ps-hub-card ps-hub-info-card ${isCardFocused(shotsSecIdx, screenshots.length) ? "focused" : ""}`}
                onMouseEnter={() => {
                  if (expanded && isFocused) {
                    setFocusedSection(shotsSecIdx);
                    setFocusedCard(screenshots.length);
                  }
                }}
              >
                <div className="ps-hub-card-value-sm">{t("hub.noScreenshotsYet")}</div>
                <div className="ps-hub-card-sub">{t("hub.capturesAfterInstall")}</div>
              </div>
            )}
          </div>
        </section>

        <section className="ps-hub-section">
          <h2 className="ps-hub-section-title">{t("hub.modsAndAddons")}</h2>
          <div className="ps-hub-row">
            {mods.map((mod, idx) => {
              const modGrad = getCoverGradient(mod.name);
              return (
                <div
                  key={mod.mod_id}
                  ref={(el) => setCardRef(modsSecIdx, idx, el)}
                  className={`ps-hub-card ps-hub-addon-card ${isCardFocused(modsSecIdx, idx) ? "focused" : ""}`}
                  onMouseEnter={() => {
                    if (expanded && isFocused) {
                      setFocusedSection(modsSecIdx);
                      setFocusedCard(idx);
                    }
                  }}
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
                ref={(el) => setCardRef(modsSecIdx, mods.length, el)}
                type="button"
                className={`ps-hub-card ps-hub-addon-manage ${isCardFocused(modsSecIdx, mods.length) ? "focused" : ""}`}
                onMouseEnter={() => {
                  if (expanded && isFocused) {
                    setFocusedSection(modsSecIdx);
                    setFocusedCard(mods.length);
                  }
                }}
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
                ref={(el) => setCardRef(modsSecIdx, mods.length, el)}
                className={`ps-hub-card ps-hub-info-card ${isCardFocused(modsSecIdx, mods.length) ? "focused" : ""}`}
                onMouseEnter={() => {
                  if (expanded && isFocused) {
                    setFocusedSection(modsSecIdx);
                    setFocusedCard(mods.length);
                  }
                }}
              >
                <div className="ps-hub-card-value-sm">{t("hub.modsAfterInstall")}</div>
                <div className="ps-hub-card-sub">{t("hub.modsAfterInstallDesc")}</div>
              </div>
            )}
          </div>
        </section>

        <section className="ps-hub-section">
          <h2 className="ps-hub-section-title">{t("hub.friends")}</h2>
          <div className="ps-hub-row">
            {friendsPlayingThis.length > 0 ? (
              matchingFriends.map((friend, idx) => (
                <button
                  key={friend.nodeId}
                  ref={(el) => setCardRef(friendsSecIdx, idx, el)}
                  type="button"
                  className={`ps-hub-card ps-hub-friend-card ${isCardFocused(friendsSecIdx, idx) ? "focused" : ""}`}
                  onMouseEnter={() => {
                    if (expanded && isFocused) {
                      setFocusedSection(friendsSecIdx);
                      setFocusedCard(idx);
                    }
                  }}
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
                  ref={(el) => setCardRef(friendsSecIdx, 0, el)}
                  className={`ps-hub-card ps-hub-info-card ps-hub-info-wide ${isCardFocused(friendsSecIdx, 0) ? "focused" : ""}`}
                  onMouseEnter={() => {
                    if (expanded && isFocused) {
                      setFocusedSection(friendsSecIdx);
                      setFocusedCard(0);
                    }
                  }}
                  onClick={() => {
                    if (expanded) {
                      onOpenFriends();
                    }
                  }}
                >
                  <div className="ps-hub-card-kicker">
                    <Users size={14} strokeWidth={1.7} />
                    <span>{t("hub.activity")}</span>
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
                    ref={(el) => setCardRef(friendsSecIdx, idx + 1, el)}
                    type="button"
                    className={`ps-hub-card ps-hub-friend-card ${isCardFocused(friendsSecIdx, idx + 1) ? "focused" : ""}`}
                    onMouseEnter={() => {
                      if (expanded && isFocused) {
                        setFocusedSection(friendsSecIdx);
                        setFocusedCard(idx + 1);
                      }
                    }}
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

        <section className="ps-hub-section">
          <h2 className="ps-hub-section-title">{t("hub.notesAndVerification")}</h2>
          <div className="ps-hub-row">
            <div
              ref={(el) => setCardRef(notesSecIdx, 0, el)}
              className={`ps-hub-card ps-hub-note-card ${isCardFocused(notesSecIdx, 0) ? "focused" : ""}`}
              onMouseEnter={() => {
                if (expanded && isFocused) {
                  setFocusedSection(notesSecIdx);
                  setFocusedCard(0);
                }
              }}
            >
              <div className="ps-hub-card-kicker">
                <FileText size={14} strokeWidth={1.7} />
                <span>{t("hub.pinnedNote")}</span>
              </div>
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
                  {game.installed ? t("hub.notesEmptyHint") : t("hub.installForNotes")}
                </div>
              )}
              {game.installedRecord && (
                <div className="ps-hub-card-actions">
                  <button
                    type="button"
                    className="ps-btn ps-btn-sm"
                    onClick={() =>
                      onTogglePinNotes(game.installedRecord!, properties?.notes)
                    }
                  >
                    <Pin size={13} strokeWidth={1.7} />
                    <span>{isPinned ? t("hub.unpinNote") : t("hub.pinOverlay")}</span>
                  </button>
                  <button
                    type="button"
                    className="ps-btn ps-btn-ghost ps-btn-sm"
                    onClick={() => onOpenProperties(game.installedRecord!, "notes")}
                  >
                    {t("hub.editNotes")}
                  </button>
                </div>
              )}
            </div>

            <div
              ref={(el) => setCardRef(notesSecIdx, 1, el)}
              className={`ps-hub-card ps-hub-note-card ${isCardFocused(notesSecIdx, 1) ? "focused" : ""}`}
              onMouseEnter={() => {
                if (expanded && isFocused) {
                  setFocusedSection(notesSecIdx);
                  setFocusedCard(1);
                }
              }}
            >
              <div className="ps-hub-card-kicker">
                {game.revoked ? (
                  <ShieldAlert size={14} strokeWidth={1.7} />
                ) : (
                  <ShieldCheck size={14} strokeWidth={1.7} />
                )}
                <span>{t("hub.trustAndFiles")}</span>
              </div>
              <div className="ps-hub-card-value-sm">{trustStatusLabel}</div>
              <div className="ps-hub-card-sub">
                {t("hub.curators")}: {curatorsList}
                {swarmStatus && swarmStatus.swarm_peers_count > 0
                  ? `, ${t("hub.swarm")}: ${swarmStatus.swarm_peers_count} ${swarmStatus.swarm_peers_count === 1 ? t("common.peer") : t("common.peers")}`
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
          </div>
        </section>
      </div>

      {expanded && activeShot && (
        <div
          className="ps-lightbox"
          role="dialog"
          aria-modal="true"
          aria-label="Screenshot viewer"
          onClick={() => setLightboxIndex(null)}
        >
          <img
            src={activeShot.preview_url}
            alt={activeShot.caption || game.title}
            onClick={(e) => e.stopPropagation()}
          />
          <div className="ps-lightbox-bar" onClick={(e) => e.stopPropagation()}>
            <div className="ps-lightbox-meta">
              <strong>{activeShot.caption || `${game.title} Capture`}</strong>
              <span>
                {formatDateTime(activeShot.captured_at)}, {activeShot.width}x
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
                      setLightboxIndex((prev) => (prev === null ? null : Math.max(0, prev - 1)))
                    }
                    aria-label="Previous screenshot"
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
                    aria-label="Next screenshot"
                  >
                    <ChevronRight size={16} />
                  </button>
                </>
              )}
              <button
                type="button"
                className="ps-icon-btn"
                onClick={() => setLightboxIndex(null)}
                aria-label="Close preview"
              >
                <X size={16} />
              </button>
            </div>
          </div>
        </div>
      )}

      {expanded && activeNewsItem && (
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
                  <span>{formatUnixDateTime(activeNewsItem.date_unix)}</span>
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
