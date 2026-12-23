import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Award, ChevronRight, Clock, Download, Flame, Layers, X } from "lucide-react";
import * as api from "../api/client";
import type {
  GameTrophyProgressRow,
  GamingActivitySummaryView,
  RecentTrophyUnlockView,
  TopPlayedGameSummaryView,
  TrophyShowcaseView,
  TrophyTier
} from "../types/opendepot";
import {
  formatDateOnly,
  formatTrophyRarity,
  getCoverGradient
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
  const [loading, setLoading] = useState(false);
  const [loadingActivity, setLoadingActivity] = useState(false);
  const [exportingCard, setExportingCard] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [focusIdx, setFocusIdx] = useState(0);

  const itemRefs = useRef<Array<HTMLButtonElement | null>>([]);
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
    setError(null);
    setFocusIdx(0);

    api
      .getTrophyShowcase()
      .then((data) => {
        if (reqIdRef.current !== reqId) {
          return;
        }
        setShowcase(data);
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
  }, [open, initialTab]);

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
        aria-label="Trophies Showcase"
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
                  <div style={{ marginTop: 4 }}>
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
                showcase.recent_unlocks.length === 0 ? (
                  <div className="ps-trophies-empty">{t("trophies.emptyRecent")}</div>
                ) : (
                  <div className="ps-trophy-recent-list" role="list">
                    {showcase.recent_unlocks.map((item, idx) => {
                      const isFocused = navActive && focusIdx === idx;
                      const rarityText = formatTrophyRarity(item.rarity_percent, true);
                      return (
                        <button
                          key={`${item.source_id}::${item.game_id}::${item.trophy_id}`}
                          ref={(el) => {
                            itemRefs.current[idx] = el;
                          }}
                          type="button"
                          role="listitem"
                          className={`ps-trophy-recent-row ${isFocused ? "focused" : ""}`}
                          onMouseEnter={() => setFocusIdx(idx)}
                          onClick={() => {
                            playConfirmChime();
                            onClose();
                            onOpenGameTrophies(item.source_id, item.game_id);
                          }}
                        >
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
                          <div className="ps-trophy-recent-main">
                            <div className="ps-trophy-recent-title-row">
                              <span className="ps-trophy-recent-title">
                                {item.title}
                              </span>
                              <span className="ps-trophy-recent-date">
                                {formatDateOnly(item.unlocked_at)}
                              </span>
                            </div>
                            <div className="ps-trophy-recent-desc">
                              {item.description}
                            </div>
                            <div className="ps-trophy-recent-meta">
                              <span>{item.game_title}</span>
                              {rarityText && <span>{rarityText}</span>}
                            </div>
                          </div>
                        </button>
                      );
                    })}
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
                            {activity.current_streak_days === 1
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
                            {activity.longest_streak_days === 1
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
                          const sessionLabel =
                            row.sessions === 1
                              ? t("hub.session")
                              : t("hub.sessions");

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
                                  <span>
                                    {row.sessions} {sessionLabel}
                                  </span>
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
