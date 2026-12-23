import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Award, ChevronRight, X } from "lucide-react";
import * as api from "../api/client";
import type {
  GameTrophyProgressRow,
  RecentTrophyUnlockView,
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

type ShowcaseTab = "games" | "platinum" | "recent";

interface TrophiesShowcaseModalProps {
  open: boolean;
  navActive: boolean;
  lang?: ResolvedUiLanguage;
  onRegisterModalNav?: (handlers: NavigationHandlers | null) => void;
  onClose: () => void;
  onOpenGameTrophies: (sourceId: string, gameId: string) => void;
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
  lang = "en",
  onRegisterModalNav,
  onClose,
  onOpenGameTrophies
}: TrophiesShowcaseModalProps) {
  const t = createTranslator(lang);
  const tabs: ReadonlyArray<{ id: ShowcaseTab; label: string }> = useMemo(
    () => [
      { id: "games", label: t("trophies.games") },
      { id: "platinum", label: t("trophies.platinumHall") },
      { id: "recent", label: t("trophies.recentUnlocks") }
    ],
    [lang]
  );
  const [tab, setTab] = useState<ShowcaseTab>("games");
  const [showcase, setShowcase] = useState<TrophyShowcaseView | null>(null);
  const [loading, setLoading] = useState(false);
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
    setLoading(true);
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
  }, [open]);

  const platinumGames = useMemo(
    () => (showcase?.games ?? []).filter((g) => g.has_platinum),
    [showcase]
  );

  const activeItems = useMemo<
    Array<GameTrophyProgressRow | RecentTrophyUnlockView>
  >(() => {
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
  }, [showcase, platinumGames, tab]);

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
                  const count =
                    item.id === "games"
                      ? showcase.games.length
                      : item.id === "platinum"
                      ? platinumGames.length
                      : showcase.recent_unlocks.length;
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
                      <span className="ps-trophy-tab-count">{count}</span>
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
            </>
          ) : null}
        </div>
      </div>
    </div>
  );
}
