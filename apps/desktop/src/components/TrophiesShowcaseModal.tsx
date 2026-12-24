import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Award,
  ChevronRight,
  Clock,
  Download,
  Eye,
  EyeOff,
  Flame,
  History,
  Image,
  Layers,
  X
} from "lucide-react";
import * as api from "../api/client";
import type {
  GameSessionHistoryView,
  GameTrophyProgressRow,
  GamingActivitySummaryView,
  RecentTrophyUnlockView,
  TopPlayedGameSummaryView,
  TrophyShowcaseView,
  TrophyTier,
  TrophyView
} from "../types/opendepot";
import {
  formatCountLabel,
  formatDateOnly,
  formatRelativeDate,
  formatSessionDuration,
  formatTrophyRarity,
  getCoverGradient,
  pluralizeRu
} from "../utils/format";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import { playConfirmChime, playFocusTick } from "../utils/sound";
import type { NavigationHandlers } from "./HomeView";
import { SafeImage } from "./SafeImage";

export type TrophyShowcaseTab = "games" | "platinum" | "recent" | "activity";

interface TrophiesShowcaseModalProps {
  open: boolean;
  navActive: boolean;
  initialTab?: TrophyShowcaseTab;
  playerName?: string;
  lang?: ResolvedUiLanguage;
  onRegisterModalNav?: (handlers: NavigationHandlers | null) => void;
  onClose: () => void;
  onOpenGameTrophies: (sourceId: string, gameId: string) => void;
  onNotify?: (tone: "info" | "success" | "error", message: string) => void;
}

function drawRoundedRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  width: number,
  height: number,
  radius: number
): void {
  const r = Math.min(radius, width / 2, height / 2);
  ctx.beginPath();
  ctx.moveTo(x + r, y);
  ctx.lineTo(x + width - r, y);
  ctx.quadraticCurveTo(x + width, y, x + width, y + r);
  ctx.lineTo(x + width, y + height - r);
  ctx.quadraticCurveTo(x + width, y + height, x + width - r, y + height);
  ctx.lineTo(x + r, y + height);
  ctx.quadraticCurveTo(x, y + height, x, y + height - r);
  ctx.lineTo(x, y + r);
  ctx.quadraticCurveTo(x, y, x + r, y);
  ctx.closePath();
}

function truncateCanvasText(
  ctx: CanvasRenderingContext2D,
  text: string,
  maxWidth: number
): string {
  if (ctx.measureText(text).width <= maxWidth) {
    return text;
  }
  let trimmed = text;
  while (trimmed.length > 1 && ctx.measureText(`${trimmed}...`).width > maxWidth) {
    trimmed = trimmed.slice(0, -1);
  }
  return `${trimmed}...`;
}

async function renderTrophyCardPng(
  showcase: TrophyShowcaseView,
  playerName: string,
  labels: {
    heading: string;
    level: string;
    unlocked: string;
    of: string;
    platinum: string;
    gold: string;
    silver: string;
    bronze: string;
    topGames: string;
    platinum100: string;
  }
): Promise<void> {
  const width = 1200;
  const height = 630;
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext("2d");
  if (!ctx) {
    throw new Error("Canvas context unavailable");
  }

  const fontStack = '-apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif';

  ctx.fillStyle = "#0a0b0e";
  ctx.fillRect(0, 0, width, height);

  const sheen = ctx.createLinearGradient(0, 0, width, height);
  sheen.addColorStop(0, "rgba(255, 255, 255, 0.06)");
  sheen.addColorStop(0.45, "rgba(255, 255, 255, 0.015)");
  sheen.addColorStop(1, "rgba(255, 255, 255, 0.04)");
  ctx.fillStyle = sheen;
  ctx.fillRect(0, 0, width, height);

  const glow = ctx.createRadialGradient(960, 120, 20, 960, 120, 520);
  glow.addColorStop(0, "rgba(226, 232, 240, 0.08)");
  glow.addColorStop(1, "rgba(10, 11, 14, 0)");
  ctx.fillStyle = glow;
  ctx.fillRect(0, 0, width, height);

  drawRoundedRect(ctx, 28, 28, width - 56, height - 56, 22);
  ctx.fillStyle = "rgba(18, 20, 26, 0.78)";
  ctx.fill();
  ctx.strokeStyle = "rgba(255, 255, 255, 0.12)";
  ctx.lineWidth = 1.5;
  ctx.stroke();

  ctx.fillStyle = "rgba(255, 255, 255, 0.54)";
  ctx.font = `500 14px ${fontStack}`;
  ctx.fillText("PEERDECK", 72, 82);

  const dateText = new Date().toISOString().slice(0, 10);
  ctx.textAlign = "right";
  ctx.fillStyle = "rgba(255, 255, 255, 0.42)";
  ctx.font = `400 13px ${fontStack}`;
  ctx.fillText(`${labels.heading}   ${dateText}`, width - 72, 82);
  ctx.textAlign = "left";

  ctx.beginPath();
  ctx.moveTo(72, 104);
  ctx.lineTo(width - 72, 104);
  ctx.strokeStyle = "rgba(255, 255, 255, 0.08)";
  ctx.lineWidth = 1;
  ctx.stroke();

  const safePlayer = (playerName || "Player").trim() || "Player";
  ctx.fillStyle = "#f5f6f8";
  ctx.font = `300 48px ${fontStack}`;
  ctx.fillText(truncateCanvasText(ctx, safePlayer, 640), 72, 174);

  ctx.fillStyle = "rgba(255, 255, 255, 0.48)";
  ctx.font = `500 13px ${fontStack}`;
  ctx.fillText(labels.level.toUpperCase(), 72, 222);

  ctx.fillStyle = "#ffffff";
  ctx.font = `300 54px ${fontStack}`;
  const levelStr = `${showcase.level}`;
  ctx.fillText(levelStr, 72, 282);

  const barX = 196;
  const barY = 248;
  const barW = 360;
  const barH = 10;
  const pct = Math.min(100, Math.max(0, Math.round(showcase.level_progress_percent)));

  drawRoundedRect(ctx, barX, barY, barW, barH, 5);
  ctx.fillStyle = "rgba(255, 255, 255, 0.12)";
  ctx.fill();

  if (pct > 0) {
    drawRoundedRect(ctx, barX, barY, Math.max(10, (barW * pct) / 100), barH, 5);
    ctx.fillStyle = "#ffffff";
    ctx.fill();
  }

  ctx.fillStyle = "rgba(255, 255, 255, 0.62)";
  ctx.font = `400 15px ${fontStack}`;
  const unlockedLine =
    showcase.total_available > 0
      ? `${showcase.total_unlocked} ${labels.unlocked} ${labels.of} ${showcase.total_available}`
      : `${showcase.total_unlocked} ${labels.unlocked}`;
  ctx.fillText(`${pct}%   ${unlockedLine}`, barX, 282);

  const tiers = [
    { label: labels.platinum, count: showcase.platinum_count, accent: "#d8e4f2" },
    { label: labels.gold, count: showcase.gold_count, accent: "#dfbe72" },
    { label: labels.silver, count: showcase.silver_count, accent: "#c7cdd8" },
    { label: labels.bronze, count: showcase.bronze_count, accent: "#c58f6a" }
  ];

  const tierBoxW = 112;
  const tierGap = 14;
  const tierStartX = width - 72 - (tierBoxW * 4 + tierGap * 3);
  const tierY = 152;
  const tierH = 136;

  tiers.forEach((tier, idx) => {
    const x = tierStartX + idx * (tierBoxW + tierGap);
    drawRoundedRect(ctx, x, tierY, tierBoxW, tierH, 14);
    ctx.fillStyle = "rgba(255, 255, 255, 0.04)";
    ctx.fill();
    ctx.strokeStyle = "rgba(255, 255, 255, 0.08)";
    ctx.lineWidth = 1;
    ctx.stroke();

    ctx.beginPath();
    ctx.arc(x + tierBoxW / 2, tierY + 32, 8, 0, Math.PI * 2);
    ctx.fillStyle = tier.accent;
    ctx.fill();

    ctx.textAlign = "center";
    ctx.fillStyle = "#f5f6f8";
    ctx.font = `300 32px ${fontStack}`;
    ctx.fillText(`${tier.count}`, x + tierBoxW / 2, tierY + 86);

    ctx.fillStyle = "rgba(255, 255, 255, 0.56)";
    ctx.font = `400 13px ${fontStack}`;
    ctx.fillText(tier.label, x + tierBoxW / 2, tierY + 114);
  });
  ctx.textAlign = "left";

  const topGames = [...showcase.games]
    .sort((a, b) => {
      const platDiff = Number(b.has_platinum) - Number(a.has_platinum);
      if (platDiff !== 0) {
        return platDiff;
      }
      if (b.completion_percent !== a.completion_percent) {
        return b.completion_percent - a.completion_percent;
      }
      return b.unlocked_count - a.unlocked_count;
    })
    .slice(0, 4);

  ctx.fillStyle = "rgba(255, 255, 255, 0.44)";
  ctx.font = `500 12px ${fontStack}`;
  ctx.fillText(labels.topGames.toUpperCase(), 72, 344);

  const gridTop = 362;
  const colGap = 18;
  const rowGap = 16;
  const cardW = (width - 144 - colGap) / 2;
  const cardH = 92;

  topGames.forEach((game, idx) => {
    const col = idx % 2;
    const row = Math.floor(idx / 2);
    const x = 72 + col * (cardW + colGap);
    const y = gridTop + row * (cardH + rowGap);

    drawRoundedRect(ctx, x, y, cardW, cardH, 12);
    ctx.fillStyle = "rgba(255, 255, 255, 0.045)";
    ctx.fill();
    ctx.strokeStyle = "rgba(255, 255, 255, 0.08)";
    ctx.lineWidth = 1;
    ctx.stroke();

    ctx.fillStyle = "#f5f6f8";
    ctx.font = `500 18px ${fontStack}`;
    ctx.fillText(truncateCanvasText(ctx, game.title, cardW - 140), x + 20, y + 36);

    const gamePct = Math.min(100, Math.max(0, Math.round(game.completion_percent)));
    ctx.textAlign = "right";
    ctx.fillStyle = game.has_platinum ? "#d8e4f2" : "rgba(255, 255, 255, 0.72)";
    ctx.font = `500 15px ${fontStack}`;
    ctx.fillText(
      game.has_platinum ? labels.platinum100 : `${gamePct}%`,
      x + cardW - 20,
      y + 36
    );
    ctx.textAlign = "left";

    const miniBarW = cardW - 40;
    drawRoundedRect(ctx, x + 20, y + 54, miniBarW, 6, 3);
    ctx.fillStyle = "rgba(255, 255, 255, 0.12)";
    ctx.fill();

    if (gamePct > 0) {
      drawRoundedRect(
        ctx,
        x + 20,
        y + 54,
        Math.max(6, (miniBarW * gamePct) / 100),
        6,
        3
      );
      ctx.fillStyle = game.has_platinum ? "#d8e4f2" : "#ffffff";
      ctx.fill();
    }

    ctx.fillStyle = "rgba(255, 255, 255, 0.48)";
    ctx.font = `400 12.5px ${fontStack}`;
    ctx.fillText(
      `${game.unlocked_count} / ${game.total_count}`,
      x + 20,
      y + 78
    );
  });

  const triggerDownload = (url: string, revoke: boolean) => {
    const link = document.createElement("a");
    link.href = url;
    link.download = "peerdeck-trophy-card.png";
    document.body.appendChild(link);
    link.click();
    link.remove();
    if (revoke) {
      window.setTimeout(() => URL.revokeObjectURL(url), 1500);
    }
  };

  await new Promise<void>((resolve, reject) => {
    canvas.toBlob((blob) => {
      if (blob) {
        triggerDownload(URL.createObjectURL(blob), true);
        resolve();
        return;
      }
      try {
        triggerDownload(canvas.toDataURL("image/png"), false);
        resolve();
      } catch (err) {
        reject(err);
      }
    }, "image/png");
  });
}

async function renderWrapUpPng(
  showcase: TrophyShowcaseView,
  activity: GamingActivitySummaryView | null,
  sessionHistory: GameSessionHistoryView | null,
  playerName: string,
  lang: ResolvedUiLanguage,
  labels: {
    header: string;
    totalPlaytime: string;
    sessionsPlayed: string;
    trophyLevel: string;
    platinums: string;
    longestStreak: string;
    day: string;
    days: string;
    topGames: string;
    noGames: string;
    hoursShort: string;
    minShort: string;
    session: string;
    sessions: string;
  }
): Promise<void> {
  const width = 1200;
  const height = 630;
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext("2d");
  if (!ctx) {
    throw new Error("Canvas context unavailable");
  }

  const fontStack = '-apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif';

  ctx.fillStyle = "#0a0b0e";
  ctx.fillRect(0, 0, width, height);

  const sheen = ctx.createLinearGradient(0, 0, width, height);
  sheen.addColorStop(0, "rgba(255, 255, 255, 0.055)");
  sheen.addColorStop(0.5, "rgba(255, 255, 255, 0.012)");
  sheen.addColorStop(1, "rgba(255, 255, 255, 0.045)");
  ctx.fillStyle = sheen;
  ctx.fillRect(0, 0, width, height);

  const glow = ctx.createRadialGradient(220, 90, 20, 220, 90, 560);
  glow.addColorStop(0, "rgba(235, 240, 248, 0.08)");
  glow.addColorStop(1, "rgba(10, 11, 14, 0)");
  ctx.fillStyle = glow;
  ctx.fillRect(0, 0, width, height);

  drawRoundedRect(ctx, 28, 28, width - 56, height - 56, 22);
  ctx.fillStyle = "rgba(18, 20, 26, 0.82)";
  ctx.fill();
  ctx.strokeStyle = "rgba(255, 255, 255, 0.12)";
  ctx.lineWidth = 1.5;
  ctx.stroke();

  ctx.fillStyle = "rgba(255, 255, 255, 0.58)";
  ctx.font = `500 13px ${fontStack}`;
  ctx.fillText(labels.header, 72, 78);

  const dateText = new Date().toISOString().slice(0, 10);
  ctx.textAlign = "right";
  ctx.fillStyle = "rgba(255, 255, 255, 0.42)";
  ctx.font = `400 13px ${fontStack}`;
  ctx.fillText(dateText, width - 72, 78);
  ctx.textAlign = "left";

  const safePlayer = (playerName || "Player").trim() || "Player";
  ctx.fillStyle = "#f5f6f8";
  ctx.font = `300 44px ${fontStack}`;
  ctx.fillText(truncateCanvasText(ctx, safePlayer, width - 160), 72, 134);

  ctx.beginPath();
  ctx.moveTo(72, 156);
  ctx.lineTo(width - 72, 156);
  ctx.strokeStyle = "rgba(255, 255, 255, 0.08)";
  ctx.lineWidth = 1;
  ctx.stroke();

  const totalSeconds =
    activity && activity.total_seconds_30d > 0
      ? activity.total_seconds_30d
      : (sessionHistory?.sessions ?? []).reduce(
          (sum, item) => sum + item.duration_seconds,
          0
        );
  const sessionsCount =
    activity && activity.sessions_count_30d > 0
      ? activity.sessions_count_30d
      : sessionHistory?.total_sessions ?? 0;
  const longestStreak = activity?.longest_streak_days ?? 0;

  const formatDurationHours = (secs: number): string => {
    if (secs <= 0) {
      return `0 ${labels.hoursShort}`;
    }
    if (secs < 3600) {
      return `${Math.max(1, Math.round(secs / 60))} ${labels.minShort}`;
    }
    return `${(secs / 3600).toFixed(1).replace(/\.0$/, "")} ${labels.hoursShort}`;
  };

  const statCards = [
    {
      kicker: labels.totalPlaytime.toUpperCase(),
      value: formatSessionDuration(totalSeconds, lang),
      sub: formatDurationHours(totalSeconds)
    },
    {
      kicker: labels.sessionsPlayed.toUpperCase(),
      value: `${sessionsCount}`,
      sub:
        sessionHistory && sessionHistory.longest_session_seconds > 0
          ? formatSessionDuration(sessionHistory.longest_session_seconds, lang)
          : lang === "ru"
            ? pluralizeRu(sessionsCount, "сессия", "сессии", "сессий")
            : sessionsCount === 1
              ? labels.session
              : labels.sessions
    },
    {
      kicker: labels.trophyLevel.toUpperCase(),
      value: `${showcase.level}`,
      sub: formatCountLabel(
        showcase.platinum_count,
        lang,
        "Platinum",
        "Platinums",
        "платина",
        "платины",
        "платин"
      )
    },
    {
      kicker: labels.longestStreak.toUpperCase(),
      value: `${longestStreak}`,
      sub:
        lang === "ru"
          ? pluralizeRu(longestStreak, "день", "дня", "дней")
          : longestStreak === 1
            ? labels.day
            : labels.days
    }
  ];

  const cardGap = 16;
  const statW = (width - 144 - cardGap * 3) / 4;
  const statY = 180;
  const statH = 118;

  statCards.forEach((stat, idx) => {
    const x = 72 + idx * (statW + cardGap);
    drawRoundedRect(ctx, x, statY, statW, statH, 14);
    ctx.fillStyle = "rgba(255, 255, 255, 0.04)";
    ctx.fill();
    ctx.strokeStyle = "rgba(255, 255, 255, 0.09)";
    ctx.lineWidth = 1;
    ctx.stroke();

    ctx.fillStyle = "rgba(255, 255, 255, 0.48)";
    ctx.font = `500 11px ${fontStack}`;
    ctx.fillText(truncateCanvasText(ctx, stat.kicker, statW - 32), x + 18, statY + 28);

    ctx.fillStyle = "#ffffff";
    ctx.font = `300 34px ${fontStack}`;
    ctx.fillText(truncateCanvasText(ctx, stat.value, statW - 32), x + 18, statY + 74);

    ctx.fillStyle = "rgba(255, 255, 255, 0.56)";
    ctx.font = `400 13px ${fontStack}`;
    ctx.fillText(truncateCanvasText(ctx, stat.sub, statW - 32), x + 18, statY + 100);
  });

  ctx.fillStyle = "rgba(255, 255, 255, 0.48)";
  ctx.font = `500 12px ${fontStack}`;
  ctx.fillText(labels.topGames, 72, 342);

  const topGames = (activity?.top_games ?? []).slice(0, 3);
  if (topGames.length === 0) {
    drawRoundedRect(ctx, 72, 362, width - 144, 194, 14);
    ctx.fillStyle = "rgba(255, 255, 255, 0.03)";
    ctx.fill();
    ctx.strokeStyle = "rgba(255, 255, 255, 0.08)";
    ctx.stroke();
    ctx.fillStyle = "rgba(255, 255, 255, 0.56)";
    ctx.font = `400 16px ${fontStack}`;
    ctx.fillText(labels.noGames, 96, 466);
  } else {
    const maxSec = Math.max(1, ...topGames.map((item) => item.seconds));
    const rowTop = 362;
    const rowH = 60;
    const rowGap = 12;

    topGames.forEach((game, idx) => {
      const y = rowTop + idx * (rowH + rowGap);
      const boxW = width - 144;
      drawRoundedRect(ctx, 72, y, boxW, rowH, 12);
      ctx.fillStyle = "rgba(255, 255, 255, 0.04)";
      ctx.fill();
      ctx.strokeStyle = "rgba(255, 255, 255, 0.08)";
      ctx.lineWidth = 1;
      ctx.stroke();

      ctx.fillStyle = "rgba(255, 255, 255, 0.42)";
      ctx.font = `500 14px ${fontStack}`;
      ctx.fillText(`0${idx + 1}`, 92, y + 27);

      ctx.fillStyle = "#f5f6f8";
      ctx.font = `500 16px ${fontStack}`;
      ctx.fillText(truncateCanvasText(ctx, game.title, boxW - 260), 126, y + 27);

      const gameHoursText = formatDurationHours(game.seconds);
      const gameSessText = formatCountLabel(
        game.sessions,
        lang,
        labels.session,
        labels.sessions,
        "сессия",
        "сессии",
        "сессий"
      );
      ctx.textAlign = "right";
      ctx.fillStyle = "#ffffff";
      ctx.font = `500 15px ${fontStack}`;
      ctx.fillText(`${gameHoursText}  (${gameSessText})`, 72 + boxW - 20, y + 27);
      ctx.textAlign = "left";

      const barX = 126;
      const barY = y + 40;
      const barW = boxW - 146;
      const pct = Math.min(100, Math.max(4, Math.round((game.seconds / maxSec) * 100)));

      drawRoundedRect(ctx, barX, barY, barW, 7, 4);
      ctx.fillStyle = "rgba(255, 255, 255, 0.12)";
      ctx.fill();

      drawRoundedRect(ctx, barX, barY, Math.max(10, (barW * pct) / 100), 7, 4);
      ctx.fillStyle = idx === 0 ? "#ffffff" : idx === 1 ? "rgba(255, 255, 255, 0.78)" : "rgba(255, 255, 255, 0.56)";
      ctx.fill();
    });
  }

  const triggerDownload = (url: string, revoke: boolean) => {
    const link = document.createElement("a");
    link.href = url;
    link.download = "peerdeck-gaming-wrap-up.png";
    document.body.appendChild(link);
    link.click();
    link.remove();
    if (revoke) {
      window.setTimeout(() => URL.revokeObjectURL(url), 1500);
    }
  };

  await new Promise<void>((resolve, reject) => {
    canvas.toBlob((blob) => {
      if (blob) {
        triggerDownload(URL.createObjectURL(blob), true);
        resolve();
        return;
      }
      try {
        triggerDownload(canvas.toDataURL("image/png"), false);
        resolve();
      } catch (err) {
        reject(err);
      }
    }, "image/png");
  });
}

function tierClassName(tier: TrophyTier | string): string {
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

export function TrophiesShowcaseModal({
  open,
  navActive,
  initialTab = "games",
  playerName = "Player",
  lang = "en",
  onRegisterModalNav,
  onClose,
  onOpenGameTrophies,
  onNotify
}: TrophiesShowcaseModalProps) {
  const t = createTranslator(lang);
  const tabs: ReadonlyArray<{ id: TrophyShowcaseTab; label: string }> = useMemo(
    () => [
      { id: "games", label: t("trophies.games") },
      { id: "platinum", label: t("trophies.platinumHall") },
      { id: "recent", label: t("trophies.recentUnlocks") },
      { id: "activity", label: t("trophies.activity") }
    ],
    [lang]
  );
  const [tab, setTab] = useState<TrophyShowcaseTab>(initialTab);
  const [showcase, setShowcase] = useState<TrophyShowcaseView | null>(null);
  const [activity, setActivity] = useState<GamingActivitySummaryView | null>(null);
  const [sessionHistory, setSessionHistory] =
    useState<GameSessionHistoryView | null>(null);
  const [libraryTrophies, setLibraryTrophies] = useState<
    Array<{
      source_id: string;
      game_id: string;
      game_title: string;
      trophy: TrophyView;
    }>
  >([]);
  const [revealedTrophyKeys, setRevealedTrophyKeys] = useState<
    Record<string, boolean>
  >({});
  const [loading, setLoading] = useState(false);
  const [loadingActivity, setLoadingActivity] = useState(false);
  const [loadingSessions, setLoadingSessions] = useState(false);
  const [exportingCard, setExportingCard] = useState(false);
  const [exportingWrapUp, setExportingWrapUp] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [focusIdx, setFocusIdx] = useState(0);

  const itemRefs = useRef<Array<HTMLElement | null>>([]);
  const reqIdRef = useRef(0);

  useEffect(() => {
    if (!open) {
      return;
    }
    const reqId = reqIdRef.current + 1;
    reqIdRef.current = reqId;
    setTab(initialTab);
    setLoading(true);
    setLoadingActivity(true);
    setLoadingSessions(true);
    setError(null);
    setFocusIdx(0);
    setRevealedTrophyKeys({});
    setLibraryTrophies([]);

    api
      .getTrophyShowcase()
      .then((data) => {
        if (reqIdRef.current !== reqId) {
          return;
        }
        setShowcase(data);
        if (data.games.length > 0) {
          Promise.allSettled(
            data.games.map(async (row) => {
              const gameTrophies = await api.getGameTrophies(
                row.source_id,
                row.game_id
              );
              return gameTrophies.trophies.map((trophy) => ({
                source_id: row.source_id,
                game_id: row.game_id,
                game_title: row.title,
                trophy
              }));
            })
          )
            .then((results) => {
              if (reqIdRef.current !== reqId) {
                return;
              }
              const flattened: Array<{
                source_id: string;
                game_id: string;
                game_title: string;
                trophy: TrophyView;
              }> = [];
              for (const res of results) {
                if (res.status === "fulfilled") {
                  flattened.push(...res.value);
                }
              }
              setLibraryTrophies(flattened);
            })
            .catch(() => {});
        }
      })
      .catch((err) => {
        if (reqIdRef.current !== reqId) {
          return;
        }
        setError(
          err instanceof Error ? err.message : "Failed to load trophy showcase."
        );
      })
      .finally(() => {
        if (reqIdRef.current === reqId) {
          setLoading(false);
        }
      });

    api
      .getGamingActivitySummary(30)
      .then((summary) => {
        if (reqIdRef.current !== reqId) {
          return;
        }
        setActivity(summary);
      })
      .catch(() => {
        if (reqIdRef.current !== reqId) {
          return;
        }
        setActivity(null);
      })
      .finally(() => {
        if (reqIdRef.current === reqId) {
          setLoadingActivity(false);
        }
      });

    api
      .listGameSessions(null, 10)
      .then((history) => {
        if (reqIdRef.current !== reqId) {
          return;
        }
        setSessionHistory(history);
      })
      .catch(() => {
        if (reqIdRef.current !== reqId) {
          return;
        }
        setSessionHistory(null);
      })
      .finally(() => {
        if (reqIdRef.current === reqId) {
          setLoadingSessions(false);
        }
      });
  }, [open, initialTab]);

  const toggleRevealTrophy = useCallback((key: string) => {
    playFocusTick();
    setRevealedTrophyKeys((prev) => ({
      ...prev,
      [key]: !prev[key]
    }));
  }, []);

  const rarityDistribution = useMemo(() => {
    let ultraRare = 0;
    let veryRare = 0;
    let rare = 0;
    let common = 0;

    const unlockedFromLibrary = libraryTrophies.filter(
      (entry) => entry.trophy.unlocked
    );
    const rarities: number[] =
      unlockedFromLibrary.length > 0
        ? unlockedFromLibrary.map((entry) => entry.trophy.rarity_percent)
        : (showcase?.recent_unlocks ?? [])
            .filter((item) => item.unlocked !== false)
            .map((item) => item.rarity_percent);

    for (const rawPct of rarities) {
      const pct = Number.isFinite(rawPct) && rawPct > 0 ? rawPct : 100;
      if (pct < 5) {
        ultraRare += 1;
      } else if (pct < 15) {
        veryRare += 1;
      } else if (pct < 50) {
        rare += 1;
      } else {
        common += 1;
      }
    }

    const total = ultraRare + veryRare + rare + common;
    return {
      total,
      ultraRare,
      veryRare,
      rare,
      common
    };
  }, [libraryTrophies, showcase?.recent_unlocks]);

  const hiddenLockedTrophies = useMemo(
    () =>
      libraryTrophies.filter(
        (entry) => Boolean(entry.trophy.hidden && !entry.trophy.unlocked)
      ),
    [libraryTrophies]
  );

  const platinumGames = useMemo(
    () => (showcase?.games ?? []).filter((g) => g.has_platinum),
    [showcase]
  );

  const coverByGameKey = useMemo(() => {
    const map = new Map<string, string | null>();
    for (const row of showcase?.games ?? []) {
      map.set(`${row.source_id}::${row.game_id}`, row.cover_url);
    }
    return map;
  }, [showcase]);

  const activeItems = useMemo<
    Array<GameTrophyProgressRow | RecentTrophyUnlockView | TopPlayedGameSummaryView>
  >(() => {
    if (tab === "activity") {
      return activity?.top_games ?? [];
    }
    if (!showcase) {
      return [];
    }
    if (tab === "games") {
      return showcase.games;
    }
    if (tab === "platinum") {
      return platinumGames;
    }
    return showcase.recent_unlocks;
  }, [showcase, platinumGames, activity, tab]);

  useEffect(() => {
    setFocusIdx((prev) =>
      activeItems.length === 0 ? 0 : Math.min(prev, activeItems.length - 1)
    );
  }, [activeItems.length, tab]);

  useEffect(() => {
    if (!open || !navActive) {
      return;
    }
    const node = itemRefs.current[focusIdx];
    if (node) {
      node.scrollIntoView({ behavior: "smooth", block: "nearest" });
    }
  }, [open, navActive, focusIdx]);

  const selectTabByOffset = useCallback((delta: number) => {
    setTab((prev) => {
      const idx = tabs.findIndex((item) => item.id === prev);
      const nextIdx = Math.max(0, Math.min(tabs.length - 1, idx + delta));
      if (nextIdx !== idx) {
        playFocusTick();
        setFocusIdx(0);
      }
      return tabs[nextIdx].id;
    });
  }, [tabs]);

  const activateFocused = useCallback(() => {
    const item = activeItems[focusIdx];
    if (!item) {
      return;
    }
    playConfirmChime();
    onClose();
    onOpenGameTrophies(item.source_id, item.game_id);
  }, [activeItems, focusIdx, onClose, onOpenGameTrophies]);

  const navActionsRef = useRef<NavigationHandlers>({});
  navActionsRef.current = {
    onLeft: () => selectTabByOffset(-1),
    onRight: () => selectTabByOffset(1),
    onUp: () => {
      setFocusIdx((prev) => {
        const next = Math.max(0, prev - 1);
        if (next !== prev) {
          playFocusTick();
        }
        return next;
      });
    },
    onDown: () => {
      setFocusIdx((prev) => {
        const next = Math.min(Math.max(0, activeItems.length - 1), prev + 1);
        if (next !== prev) {
          playFocusTick();
        }
        return next;
      });
    },
    onConfirm: activateFocused,
    onBack: onClose
  };

  useEffect(() => {
    if (!open || !navActive) {
      return;
    }
    onRegisterModalNav?.({
      onLeft: () => navActionsRef.current.onLeft?.(),
      onRight: () => navActionsRef.current.onRight?.(),
      onUp: () => navActionsRef.current.onUp?.(),
      onDown: () => navActionsRef.current.onDown?.(),
      onConfirm: () => navActionsRef.current.onConfirm?.(),
      onBack: () => navActionsRef.current.onBack?.()
    });
    return () => {
      onRegisterModalNav?.(null);
    };
  }, [open, navActive, onRegisterModalNav]);

  useEffect(() => {
    if (!open || !navActive) {
      return;
    }
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented) {
        return;
      }
      if (event.key === "ArrowLeft") {
        event.preventDefault();
        navActionsRef.current.onLeft?.();
      } else if (event.key === "ArrowRight") {
        event.preventDefault();
        navActionsRef.current.onRight?.();
      } else if (event.key === "ArrowUp") {
        event.preventDefault();
        navActionsRef.current.onUp?.();
      } else if (event.key === "ArrowDown") {
        event.preventDefault();
        navActionsRef.current.onDown?.();
      } else if (event.key === "Enter") {
        const target = event.target as HTMLElement | null;
        if (target && target.tagName === "BUTTON") {
          return;
        }
        event.preventDefault();
        navActionsRef.current.onConfirm?.();
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [open, navActive]);

  const handleExportTrophyCard = useCallback(async () => {
    if (!showcase || exportingCard) {
      return;
    }
    setExportingCard(true);
    try {
      await renderTrophyCardPng(showcase, playerName, {
        heading: t("trophies.cardHeading"),
        level: t("trophies.level"),
        unlocked: t("trophies.unlocked"),
        of: t("trophies.of"),
        platinum: t("trophies.platinum"),
        gold: t("trophies.gold"),
        silver: t("trophies.silver"),
        bronze: t("trophies.bronze"),
        topGames: t("trophies.cardTopGames"),
        platinum100: t("trophies.platinum100")
      });
      playConfirmChime();
      onNotify?.("success", t("trophies.cardSavedToast"));
    } catch {
      onNotify?.("error", t("trophies.cardExportFailed"));
    } finally {
      setExportingCard(false);
    }
  }, [showcase, exportingCard, playerName, lang, onNotify]);

  const handleExportWrapUp = useCallback(async () => {
    if (!showcase || exportingWrapUp) {
      return;
    }
    setExportingWrapUp(true);
    try {
      await renderWrapUpPng(showcase, activity, sessionHistory, playerName, lang, {
        header: t("trophies.wrapUpHeader"),
        totalPlaytime: t("trophies.wrapUpTotalPlaytime"),
        sessionsPlayed: t("trophies.wrapUpSessionsPlayed"),
        trophyLevel: t("trophies.wrapUpTrophyLevel"),
        platinums: t("trophies.wrapUpPlatinums"),
        longestStreak: t("activity.longestStreak"),
        day: t("activity.day"),
        days: t("activity.days"),
        topGames: t("trophies.wrapUpTopGames"),
        noGames: t("trophies.wrapUpNoGames"),
        hoursShort: t("activity.hoursShort"),
        minShort: t("activity.minShort"),
        session: t("hub.session"),
        sessions: t("hub.sessions")
      });
      playConfirmChime();
      onNotify?.("success", t("trophies.wrapUpExported"));
    } catch {
      onNotify?.("error", t("trophies.wrapUpExportFailed"));
    } finally {
      setExportingWrapUp(false);
    }
  }, [showcase, activity, sessionHistory, exportingWrapUp, playerName, lang, onNotify]);

  if (!open) {
    return null;
  }

  return (
    <div className="ps-modal-backdrop" onClick={onClose}>
      <div
        className="ps-modal wide ps-trophies-modal"
        onClick={(event) => event.stopPropagation()}
        role="dialog"
        aria-modal="true"
        aria-label={t("trophies.title")}
      >
        <div className="ps-modal-header">
          <h2 className="ps-modal-title">{t("trophies.title")}</h2>
          <button
            type="button"
            className="ps-icon-btn"
            onClick={onClose}
            aria-label={t("common.close")}
          >
            <X size={17} />
          </button>
        </div>

        <div className="ps-modal-body ps-trophies-body">
          {loading && !showcase ? (
            <div className="ps-trophies-empty">{t("trophies.loading")}</div>
          ) : error ? (
            <div className="ps-alert-danger">{error}</div>
          ) : showcase ? (
            <>
              <div className="ps-trophy-level-banner">
                <div className="ps-trophy-level-main">
                  <div className="ps-trophy-level-row">
                    <span className="ps-trophy-level-kicker">{t("trophies.level")}</span>
                    <span className="ps-trophy-level-num">{showcase.level}</span>
                  </div>
                  <div className="ps-progress-track ps-trophy-level-track">
                    <div
                      className="ps-progress-fill"
                      style={{
                        width: `${Math.min(100, Math.max(0, Math.round(showcase.level_progress_percent)))}%`
                      }}
                    />
                  </div>
                  <div className="ps-trophy-level-meta">
                    <span>
                      {Math.round(showcase.level_progress_percent)}% {t("trophies.toLevel")}{" "}
                      {showcase.level + 1}
                    </span>
                    <span>
                      {showcase.total_unlocked} {t("trophies.unlocked")}
                      {showcase.total_available > 0
                        ? ` ${t("trophies.of")} ${showcase.total_available}`
                        : ""}
                    </span>
                  </div>
                  <div className="ps-trophy-export-actions">
                    <button
                      type="button"
                      className="ps-btn ps-btn-sm"
                      disabled={exportingCard}
                      onClick={() => {
                        handleExportTrophyCard().catch(() => {});
                      }}
                    >
                      <Download size={13} />
                      <span>
                        {exportingCard
                          ? t("trophies.exportingCard")
                          : t("trophies.saveCardPng")}
                      </span>
                    </button>
                    <button
                      type="button"
                      className="ps-btn ps-btn-sm"
                      disabled={exportingWrapUp}
                      onClick={() => {
                        handleExportWrapUp().catch(() => {});
                      }}
                    >
                      <Image size={13} />
                      <span>
                        {exportingWrapUp
                          ? t("trophies.exportingWrapUp")
                          : t("trophies.exportWrapUp")}
                      </span>
                    </button>
                  </div>
                </div>

                <div className="ps-trophy-tier-totals" aria-label={t("trophies.title")}>
                  <div className="ps-trophy-tier-stat">
                    <span className="ps-trophy-platinum ps-trophy-tier-icon">
                      <Award size={18} strokeWidth={1.6} />
                    </span>
                    <span className="ps-trophy-tier-count">
                      {showcase.platinum_count}
                    </span>
                    <span className="ps-trophy-tier-name">{t("trophies.platinum")}</span>
                  </div>
                  <div className="ps-trophy-tier-stat">
                    <span className="ps-trophy-gold ps-trophy-tier-icon">
                      <Award size={18} strokeWidth={1.6} />
                    </span>
                    <span className="ps-trophy-tier-count">{showcase.gold_count}</span>
                    <span className="ps-trophy-tier-name">{t("trophies.gold")}</span>
                  </div>
                  <div className="ps-trophy-tier-stat">
                    <span className="ps-trophy-silver ps-trophy-tier-icon">
                      <Award size={18} strokeWidth={1.6} />
                    </span>
                    <span className="ps-trophy-tier-count">{showcase.silver_count}</span>
                    <span className="ps-trophy-tier-name">{t("trophies.silver")}</span>
                  </div>
                  <div className="ps-trophy-tier-stat">
                    <span className="ps-trophy-bronze ps-trophy-tier-icon">
                      <Award size={18} strokeWidth={1.6} />
                    </span>
                    <span className="ps-trophy-tier-count">{showcase.bronze_count}</span>
                    <span className="ps-trophy-tier-name">{t("trophies.bronze")}</span>
                  </div>
                </div>
              </div>

              {rarityDistribution.total > 0 && (
                <div className="ps-rarity-card">
                  <div className="ps-rarity-head">
                    <span className="ps-rarity-title">
                      {t("trophies.rarityBreakdown")}
                    </span>
                    <span className="ps-rarity-total">
                      {rarityDistribution.total} {t("trophies.unlocked")}
                    </span>
                  </div>
                  <div
                    className="ps-rarity-bar"
                    role="img"
                    aria-label={t("trophies.rarityBreakdown")}
                  >
                    {rarityDistribution.ultraRare > 0 && (
                      <div
                        className="ps-rarity-seg ps-rarity-seg-ultra"
                        style={{
                          flexGrow: rarityDistribution.ultraRare
                        }}
                      />
                    )}
                    {rarityDistribution.veryRare > 0 && (
                      <div
                        className="ps-rarity-seg ps-rarity-seg-very"
                        style={{
                          flexGrow: rarityDistribution.veryRare
                        }}
                      />
                    )}
                    {rarityDistribution.rare > 0 && (
                      <div
                        className="ps-rarity-seg ps-rarity-seg-rare"
                        style={{
                          flexGrow: rarityDistribution.rare
                        }}
                      />
                    )}
                    {rarityDistribution.common > 0 && (
                      <div
                        className="ps-rarity-seg ps-rarity-seg-common"
                        style={{
                          flexGrow: rarityDistribution.common
                        }}
                      />
                    )}
                  </div>
                  <div className="ps-rarity-legend">
                    <div className="ps-rarity-legend-item">
                      <span className="ps-rarity-swatch ps-rarity-seg-ultra" />
                      <span className="ps-rarity-legend-label">
                        {t("trophies.ultraRare")}
                      </span>
                      <span className="ps-rarity-legend-val">
                        {rarityDistribution.ultraRare}
                      </span>
                    </div>
                    <div className="ps-rarity-legend-item">
                      <span className="ps-rarity-swatch ps-rarity-seg-very" />
                      <span className="ps-rarity-legend-label">
                        {t("trophies.veryRare")}
                      </span>
                      <span className="ps-rarity-legend-val">
                        {rarityDistribution.veryRare}
                      </span>
                    </div>
                    <div className="ps-rarity-legend-item">
                      <span className="ps-rarity-swatch ps-rarity-seg-rare" />
                      <span className="ps-rarity-legend-label">
                        {t("trophies.rare")}
                      </span>
                      <span className="ps-rarity-legend-val">
                        {rarityDistribution.rare}
                      </span>
                    </div>
                    <div className="ps-rarity-legend-item">
                      <span className="ps-rarity-swatch ps-rarity-seg-common" />
                      <span className="ps-rarity-legend-label">
                        {t("trophies.common")}
                      </span>
                      <span className="ps-rarity-legend-val">
                        {rarityDistribution.common}
                      </span>
                    </div>
                  </div>
                </div>
              )}

              <div className="ps-trophy-tabs" role="tablist" aria-label={t("trophies.title")}>
                {tabs.map((item) => {
                  const badge =
                    item.id === "games"
                      ? showcase.games.length
                      : item.id === "platinum"
                      ? platinumGames.length
                      : item.id === "recent"
                      ? showcase.recent_unlocks.length
                      : t("trophies.activity30dShort");
                  return (
                    <button
                      key={item.id}
                      type="button"
                      role="tab"
                      aria-selected={tab === item.id}
                      className={`ps-trophy-tab ${tab === item.id ? "active" : ""}`}
                      onClick={() => {
                        playFocusTick();
                        setTab(item.id);
                        setFocusIdx(0);
                      }}
                    >
                      <span>{item.label}</span>
                      <span className="ps-trophy-tab-count">{badge}</span>
                    </button>
                  );
                })}
              </div>

              {tab === "games" && (
                showcase.games.length === 0 ? (
                  <div className="ps-trophies-empty">{t("trophies.emptyGames")}</div>
                ) : (
                  <div className="ps-trophy-game-list" role="list">
                    {showcase.games.map((row, idx) => {
                      const gradient = getCoverGradient(row.title);
                      const isFocused = navActive && focusIdx === idx;
                      return (
                        <button
                          key={`${row.source_id}::${row.game_id}`}
                          ref={(el) => {
                            itemRefs.current[idx] = el;
                          }}
                          type="button"
                          role="listitem"
                          className={`ps-trophy-game-row ${isFocused ? "focused" : ""}`}
                          onMouseEnter={() => setFocusIdx(idx)}
                          onClick={() => {
                            playConfirmChime();
                            onClose();
                            onOpenGameTrophies(row.source_id, row.game_id);
                          }}
                        >
                          <div className="ps-trophy-game-thumb">
                            <SafeImage
                              src={row.cover_url}
                              alt={row.title}
                              className="ps-tile-art"
                              fallback={
                                <div
                                  className="ps-tile-monogram"
                                  style={{
                                    background: gradient.background,
                                    fontSize: 15
                                  }}
                                >
                                  {gradient.monogram}
                                </div>
                              }
                            />
                          </div>

                          <div className="ps-trophy-game-main">
                            <div className="ps-trophy-game-title-row">
                              <span className="ps-trophy-game-title">{row.title}</span>
                              <span className="ps-trophy-game-pct">
                                {Math.round(row.completion_percent)}%
                              </span>
                            </div>
                            <div className="ps-progress-track">
                              <div
                                className="ps-progress-fill"
                                style={{
                                  width: `${Math.min(100, Math.max(0, Math.round(row.completion_percent)))}%`
                                }}
                              />
                            </div>
                            <div className="ps-trophy-game-meta">
                              <span>
                                {row.unlocked_count} / {row.total_count}{" "}
                                {t("library.trophiesWord")}
                              </span>
                              <span className="ps-trophy-game-tiers">
                                <span className="ps-trophy-platinum">
                                  P {row.has_platinum ? 1 : 0}
                                </span>
                                <span className="ps-trophy-gold">
                                  G {row.gold_count}
                                </span>
                                <span className="ps-trophy-silver">
                                  S {row.silver_count}
                                </span>
                                <span className="ps-trophy-bronze">
                                  B {row.bronze_count}
                                </span>
                              </span>
                            </div>
                          </div>

                          <ChevronRight
                            size={16}
                            strokeWidth={1.7}
                            className="ps-trophy-row-chevron"
                          />
                        </button>
                      );
                    })}
                  </div>
                )
              )}

              {tab === "platinum" && (
                platinumGames.length === 0 ? (
                  <div className="ps-trophies-empty">{t("trophies.emptyPlatinum")}</div>
                ) : (
                  <div className="ps-platinum-grid" role="list">
                    {platinumGames.map((row, idx) => {
                      const gradient = getCoverGradient(row.title);
                      const isFocused = navActive && focusIdx === idx;
                      return (
                        <button
                          key={`${row.source_id}::${row.game_id}`}
                          ref={(el) => {
                            itemRefs.current[idx] = el;
                          }}
                          type="button"
                          role="listitem"
                          className={`ps-platinum-card ${isFocused ? "focused" : ""}`}
                          onMouseEnter={() => setFocusIdx(idx)}
                          onClick={() => {
                            playConfirmChime();
                            onClose();
                            onOpenGameTrophies(row.source_id, row.game_id);
                          }}
                        >
                          <div className="ps-platinum-art">
                            <SafeImage
                              src={row.cover_url}
                              alt={row.title}
                              className="ps-tile-art"
                              fallback={
                                <div
                                  className="ps-tile-monogram"
                                  style={{ background: gradient.background }}
                                >
                                  {gradient.monogram}
                                </div>
                              }
                            />
                          </div>
                          <div className="ps-platinum-info">
                            <span className="ps-trophy-platinum ps-platinum-kicker">
                              <Award size={14} strokeWidth={1.7} />
                              <span>{t("trophies.platinum100")}</span>
                            </span>
                            <span className="ps-platinum-title">{row.title}</span>
                            <span className="ps-platinum-sub">
                              {row.unlocked_count} / {row.total_count}{" "}
                              {t("library.trophiesWord")}
                            </span>
                          </div>
                        </button>
                      );
                    })}
                  </div>
                )
              )}

              {tab === "recent" && (
                showcase.recent_unlocks.length === 0 &&
                hiddenLockedTrophies.length === 0 ? (
                  <div className="ps-trophies-empty">{t("trophies.emptyRecent")}</div>
                ) : (
                  <div className="ps-trophy-recent-panel">
                    {showcase.recent_unlocks.length > 0 && (
                      <div className="ps-trophy-recent-list" role="list">
                        {showcase.recent_unlocks.map((item, idx) => {
                          const isFocused = navActive && focusIdx === idx;
                          const itemKey = `${item.source_id}::${item.game_id}::${item.trophy_id}`;
                          const isHiddenLocked = Boolean(
                            item.hidden && item.unlocked === false
                          );
                          const isRevealed = Boolean(revealedTrophyKeys[itemKey]);
                          const isMasked = isHiddenLocked && !isRevealed;
                          const rarityText = formatTrophyRarity(
                            item.rarity_percent,
                            true,
                            lang
                          );
                          return (
                            <div
                              key={itemKey}
                              ref={(el) => {
                                itemRefs.current[idx] = el;
                              }}
                              role="listitem"
                              className={`ps-trophy-recent-row ${isFocused ? "focused" : ""}`}
                              onMouseEnter={() => setFocusIdx(idx)}
                              onClick={() => {
                                playConfirmChime();
                                onClose();
                                onOpenGameTrophies(item.source_id, item.game_id);
                              }}
                            >
                              {isMasked ? (
                                <span className="ps-trophy-medal ps-trophy-hidden-medal">
                                  <EyeOff size={18} strokeWidth={1.6} />
                                </span>
                              ) : (
                                <SafeImage
                                  src={item.icon_url ?? null}
                                  alt={item.title}
                                  className="ps-trophy-icon-img"
                                  fallback={
                                    <span
                                      className={`ps-trophy-medal ${tierClassName(item.tier)}`}
                                    >
                                      <Award size={18} strokeWidth={1.7} />
                                    </span>
                                  }
                                />
                              )}
                              <div className="ps-trophy-recent-main">
                                <div className="ps-trophy-recent-title-row">
                                  <span className="ps-trophy-recent-title">
                                    {isMasked
                                      ? t("trophies.hiddenTrophy")
                                      : item.title}
                                  </span>
                                  <span className="ps-trophy-recent-date">
                                    {isMasked
                                      ? t("trophies.hiddenTrophy")
                                      : formatDateOnly(item.unlocked_at, lang)}
                                  </span>
                                </div>
                                {isMasked ? (
                                  <div className="ps-trophy-spoiler-veil">
                                    <EyeOff size={12} strokeWidth={1.7} />
                                    <span>{t("trophies.hiddenDescHint")}</span>
                                  </div>
                                ) : (
                                  <div className="ps-trophy-recent-desc">
                                    {item.description}
                                  </div>
                                )}
                                <div className="ps-trophy-recent-meta">
                                  <span>{item.game_title}</span>
                                  <div className="ps-trophy-recent-meta-right">
                                    {rarityText && <span>{rarityText}</span>}
                                    {isHiddenLocked && (
                                      <button
                                        type="button"
                                        className="ps-trophy-spoiler-btn"
                                        onClick={(event) => {
                                          event.stopPropagation();
                                          toggleRevealTrophy(itemKey);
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
                              </div>
                            </div>
                          );
                        })}
                      </div>
                    )}

                    {hiddenLockedTrophies.length > 0 && (
                      <div className="ps-trophy-hidden-section">
                        <div className="ps-activity-top-head">
                          <span className="ps-activity-top-title">
                            {t("trophies.hiddenSectionTitle")}
                          </span>
                          <span className="ps-rarity-total">
                            {hiddenLockedTrophies.length}
                          </span>
                        </div>
                        <div className="ps-trophy-recent-list" role="list">
                          {hiddenLockedTrophies.map((entry) => {
                            const itemKey = `hidden::${entry.source_id}::${entry.game_id}::${entry.trophy.trophy_id}`;
                            const isRevealed = Boolean(
                              revealedTrophyKeys[itemKey]
                            );
                            const isMasked = !isRevealed;
                            const rarityText = formatTrophyRarity(
                              entry.trophy.rarity_percent,
                              true,
                              lang
                            );
                            return (
                              <div
                                key={itemKey}
                                role="listitem"
                                className="ps-trophy-recent-row ps-trophy-hidden-row"
                                onClick={() => {
                                  playConfirmChime();
                                  onClose();
                                  onOpenGameTrophies(
                                    entry.source_id,
                                    entry.game_id
                                  );
                                }}
                              >
                                {isMasked ? (
                                  <span className="ps-trophy-medal ps-trophy-hidden-medal">
                                    <EyeOff size={18} strokeWidth={1.6} />
                                  </span>
                                ) : (
                                  <SafeImage
                                    src={
                                      entry.trophy.icon_gray_url ??
                                      entry.trophy.icon_url ??
                                      null
                                    }
                                    alt={entry.trophy.title}
                                    className="ps-trophy-icon-img locked"
                                    fallback={
                                      <span
                                        className={`ps-trophy-medal ${tierClassName(entry.trophy.tier)}`}
                                      >
                                        <Award size={18} strokeWidth={1.7} />
                                      </span>
                                    }
                                  />
                                )}
                                <div className="ps-trophy-recent-main">
                                  <div className="ps-trophy-recent-title-row">
                                    <span className="ps-trophy-recent-title">
                                      {isMasked
                                        ? t("trophies.hiddenTrophy")
                                        : entry.trophy.title}
                                    </span>
                                    <button
                                      type="button"
                                      className="ps-trophy-spoiler-btn"
                                      onClick={(event) => {
                                        event.stopPropagation();
                                        toggleRevealTrophy(itemKey);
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
                                  </div>
                                  {isMasked ? (
                                    <div className="ps-trophy-spoiler-veil">
                                      <EyeOff size={12} strokeWidth={1.7} />
                                      <span>{t("trophies.hiddenDescHint")}</span>
                                    </div>
                                  ) : (
                                    <div className="ps-trophy-recent-desc">
                                      {entry.trophy.description}
                                    </div>
                                  )}
                                  <div className="ps-trophy-recent-meta">
                                    <span>{entry.game_title}</span>
                                    {rarityText && <span>{rarityText}</span>}
                                  </div>
                                </div>
                              </div>
                            );
                          })}
                        </div>
                      </div>
                    )}
                  </div>
                )
              )}

              {tab === "activity" && (
                loadingActivity && !activity ? (
                  <div className="ps-trophies-empty">{t("activity.loading")}</div>
                ) : !activity ? (
                  <div className="ps-trophies-empty">{t("activity.empty")}</div>
                ) : (
                  <div className="ps-activity-panel">
                    <div className="ps-activity-stats-grid">
                      <div className="ps-activity-stat-cell">
                        <span className="ps-activity-stat-kicker">
                          <Flame size={12} strokeWidth={1.8} />
                          <span>{t("activity.currentStreak")}</span>
                        </span>
                        <span className="ps-activity-stat-value">
                          {activity.current_streak_days}{" "}
                          <span className="ps-activity-stat-unit">
                            {lang === "ru"
                              ? pluralizeRu(
                                  activity.current_streak_days,
                                  "день",
                                  "дня",
                                  "дней"
                                )
                              : activity.current_streak_days === 1
                                ? t("activity.day")
                                : t("activity.days")}
                          </span>
                        </span>
                      </div>

                      <div className="ps-activity-stat-cell">
                        <span className="ps-activity-stat-kicker">
                          <Award size={12} strokeWidth={1.8} />
                          <span>{t("activity.longestStreak")}</span>
                        </span>
                        <span className="ps-activity-stat-value">
                          {activity.longest_streak_days}{" "}
                          <span className="ps-activity-stat-unit">
                            {lang === "ru"
                              ? pluralizeRu(
                                  activity.longest_streak_days,
                                  "день",
                                  "дня",
                                  "дней"
                                )
                              : activity.longest_streak_days === 1
                                ? t("activity.day")
                                : t("activity.days")}
                          </span>
                        </span>
                      </div>

                      <div className="ps-activity-stat-cell">
                        <span className="ps-activity-stat-kicker">
                          <Clock size={12} strokeWidth={1.8} />
                          <span>{t("activity.hours30d")}</span>
                        </span>
                        <span className="ps-activity-stat-value">
                          {activity.total_seconds_30d > 0 &&
                          activity.total_seconds_30d < 3600 ? (
                            <>
                              {Math.max(1, Math.round(activity.total_seconds_30d / 60))}{" "}
                              <span className="ps-activity-stat-unit">
                                {t("activity.minShort")}
                              </span>
                            </>
                          ) : (
                            <>
                              {(activity.total_seconds_30d / 3600)
                                .toFixed(1)
                                .replace(/\.0$/, "")}{" "}
                              <span className="ps-activity-stat-unit">
                                {t("activity.hoursShort")}
                              </span>
                            </>
                          )}
                        </span>
                      </div>

                      <div className="ps-activity-stat-cell">
                        <span className="ps-activity-stat-kicker">
                          <Layers size={12} strokeWidth={1.8} />
                          <span>{t("activity.sessions30d")}</span>
                        </span>
                        <span className="ps-activity-stat-value">
                          {activity.sessions_count_30d}
                        </span>
                      </div>
                    </div>

                    <div className="ps-activity-top-head">
                      <span className="ps-activity-top-title">
                        {t("activity.topPlayedTitle")}
                      </span>
                    </div>

                    {activity.top_games.length === 0 ? (
                      <div className="ps-trophies-empty">{t("activity.empty")}</div>
                    ) : (
                      <div className="ps-trophy-game-list" role="list">
                        {activity.top_games.map((row, idx) => {
                          const maxSeconds = Math.max(
                            1,
                            ...activity.top_games.map((g) => g.seconds)
                          );
                          const barPct = Math.min(
                            100,
                            Math.max(4, Math.round((row.seconds / maxSeconds) * 100))
                          );
                          const coverUrl =
                            coverByGameKey.get(`${row.source_id}::${row.game_id}`) ??
                            null;
                          const gradient = getCoverGradient(row.title);
                          const isFocused = navActive && focusIdx === idx;
                          const durationText =
                            row.seconds > 0 && row.seconds < 3600
                              ? `${Math.max(1, Math.round(row.seconds / 60))} ${t("activity.minShort")}`
                              : `${(row.seconds / 3600).toFixed(1).replace(/\.0$/, "")} ${t("activity.hoursShort")}`;
                          const sessionLabel = formatCountLabel(
                            row.sessions,
                            lang,
                            "session",
                            "sessions",
                            "сессия",
                            "сессии",
                            "сессий"
                          );

                          return (
                            <button
                              key={`${row.source_id}::${row.game_id}`}
                              ref={(el) => {
                                itemRefs.current[idx] = el;
                              }}
                              type="button"
                              role="listitem"
                              className={`ps-trophy-game-row ${isFocused ? "focused" : ""}`}
                              onMouseEnter={() => setFocusIdx(idx)}
                              onClick={() => {
                                playConfirmChime();
                                onClose();
                                onOpenGameTrophies(row.source_id, row.game_id);
                              }}
                            >
                              <div className="ps-trophy-game-thumb">
                                <SafeImage
                                  src={coverUrl}
                                  alt={row.title}
                                  className="ps-tile-art"
                                  fallback={
                                    <div
                                      className="ps-tile-monogram"
                                      style={{
                                        background: gradient.background,
                                        fontSize: 15
                                      }}
                                    >
                                      {gradient.monogram}
                                    </div>
                                  }
                                />
                              </div>

                              <div className="ps-trophy-game-main">
                                <div className="ps-trophy-game-title-row">
                                  <span className="ps-trophy-game-title">
                                    {row.title}
                                  </span>
                                  <span className="ps-trophy-game-pct">
                                    {durationText}
                                  </span>
                                </div>
                                <div className="ps-progress-track">
                                  <div
                                    className="ps-progress-fill"
                                    style={{ width: `${barPct}%` }}
                                  />
                                </div>
                                <div className="ps-trophy-game-meta">
                                  <span>{sessionLabel}</span>
                                  {activity.total_seconds_30d > 0 && (
                                    <span>
                                      {Math.round(
                                        (row.seconds / activity.total_seconds_30d) * 100
                                      )}
                                      %
                                    </span>
                                  )}
                                </div>
                              </div>

                              <ChevronRight
                                size={16}
                                strokeWidth={1.7}
                                className="ps-trophy-row-chevron"
                              />
                            </button>
                          );
                        })}
                      </div>
                    )}

                    <div className="ps-activity-sessions-section">
                      <div className="ps-activity-top-head">
                        <span className="ps-activity-top-title ps-activity-sessions-heading">
                          <History size={13} strokeWidth={1.8} />
                          <span>{t("activity.recentSessionsTitle")}</span>
                        </span>
                        {sessionHistory && sessionHistory.total_sessions > 0 && (
                          <div className="ps-activity-sessions-summary">
                            <span>
                              {t("hub.totalSessions")}:{" "}
                              <strong>{sessionHistory.total_sessions}</strong>
                            </span>
                            <span>
                              {t("hub.avgSession")}:{" "}
                              <strong>
                                {formatSessionDuration(
                                  sessionHistory.average_session_seconds,
                                  lang
                                )}
                              </strong>
                            </span>
                            <span>
                              {t("hub.longestSession")}:{" "}
                              <strong>
                                {formatSessionDuration(
                                  sessionHistory.longest_session_seconds,
                                  lang
                                )}
                              </strong>
                            </span>
                          </div>
                        )}
                      </div>

                      {loadingSessions && !sessionHistory ? (
                        <div className="ps-trophies-empty">
                          {t("common.loading")}
                        </div>
                      ) : !sessionHistory || sessionHistory.sessions.length === 0 ? (
                        <div className="ps-trophies-empty">
                          {t("activity.noRecentSessions")}
                        </div>
                      ) : (
                        <div className="ps-session-log-list" role="list">
                          {sessionHistory.sessions.map((session) => (
                            <div
                              key={session.id}
                              role="listitem"
                              className="ps-session-log-row"
                            >
                              <div className="ps-session-log-main">
                                <span className="ps-session-log-game">
                                  {session.game_title}
                                </span>
                                <span className="ps-session-log-date">
                                  {formatRelativeDate(session.started_at, lang)},{" "}
                                  {formatDateOnly(session.started_at, lang)}
                                </span>
                              </div>
                              <span className="ps-session-log-dur">
                                {formatSessionDuration(session.duration_seconds, lang)}
                              </span>
                            </div>
                          ))}
                        </div>
                      )}
                    </div>
                  </div>
                )
              )}
            </>
          ) : null}
        </div>
      </div>
    </div>
  );
}
