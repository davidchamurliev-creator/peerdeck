import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AppWindow,
  ArrowDownToLine,
  Award,
  Battery,
  BatteryCharging,
  Cable,
  Camera,
  Gamepad2,
  HelpCircle,
  Home,
  Keyboard,
  Layers,
  Maximize2,
  Minimize2,
  Play,
  Settings,
  Users,
  Volume2,
  VolumeX
} from "lucide-react";
import * as api from "../api/client";
import type { GamepadStatus } from "../hooks/useGamepad";
import type {
  ControllerBatteryView,
  InstalledGameView
} from "../types/opendepot";
import { formatHubPlaytime, getCoverGradient } from "../utils/format";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import {
  getSoundPrefs,
  playBackTick,
  playConfirmChime,
  playFocusTick,
  setSoundPrefs,
  subscribeSoundPrefs,
  type SoundPrefs
} from "../utils/sound";
import type { LocalOverlayHandlers } from "./HomeView";
import { SafeImage } from "./SafeImage";

type DockItemId =
  | "home"
  | "switcher"
  | "downloads"
  | "friends"
  | "trophies"
  | "media"
  | "companion"
  | "sound"
  | "controller"
  | "keyboard"
  | "shortcuts"
  | "fullscreen"
  | "settings";

interface ControlCenterProps {
  open: boolean;
  installedGames: InstalledGameView[];
  hasDownloadsIndicator: boolean;
  activeDownloadsCount: number;
  onlineFriendsCount: number;
  unreadChatTotal?: number;
  gamepadStatus: GamepadStatus;
  isFullscreen?: boolean;
  companionOpen?: boolean;
  lang?: ResolvedUiLanguage;
  onRegisterLocalOverlay: (handlers: LocalOverlayHandlers | null) => void;
  onClose: () => void;
  onJumpHome: () => void;
  onLaunchGame: (sourceId: string, gameId: string) => Promise<void>;
  onOpenDownloads: () => void;
  onOpenFriends: () => void;
  onOpenTrophiesShowcase: () => void;
  onOpenMediaGallery?: () => void;
  onToggleCompanionOverlay?: () => void;
  onOpenKeyboard?: () => void;
  onOpenShortcuts?: () => void;
  onToggleFullscreen?: () => Promise<void> | void;
  onOpenSettings: () => void;
}

const DOCK_ORDER: readonly DockItemId[] = [
  "home",
  "switcher",
  "downloads",
  "friends",
  "trophies",
  "media",
  "companion",
  "sound",
  "controller",
  "keyboard",
  "shortcuts",
  "fullscreen",
  "settings"
];

function parsePlayedAt(iso: string | null): number {
  if (!iso) {
    return 0;
  }
  const parsed = Date.parse(iso);
  return Number.isFinite(parsed) ? parsed : 0;
}

export function ControlCenter({
  open,
  installedGames,
  hasDownloadsIndicator,
  activeDownloadsCount,
  onlineFriendsCount,
  unreadChatTotal = 0,
  gamepadStatus,
  isFullscreen = false,
  companionOpen = false,
  lang = "en",
  onRegisterLocalOverlay,
  onClose,
  onJumpHome,
  onLaunchGame,
  onOpenDownloads,
  onOpenFriends,
  onOpenTrophiesShowcase,
  onOpenMediaGallery,
  onToggleCompanionOverlay,
  onOpenKeyboard,
  onOpenShortcuts,
  onToggleFullscreen,
  onOpenSettings
}: ControlCenterProps) {
  const t = createTranslator(lang);
  const [focusedIdx, setFocusedIdx] = useState(0);
  const [switcherOpen, setSwitcherOpen] = useState(false);
  const [switcherFocusIdx, setSwitcherFocusIdx] = useState(0);
  const [inSwitcher, setInSwitcher] = useState(false);
  const [controllerInfoOpen, setControllerInfoOpen] = useState(false);
  const [soundPrefs, setLocalSoundPrefs] = useState<SoundPrefs>(() =>
    getSoundPrefs()
  );
  const [osControllers, setOsControllers] = useState<ControllerBatteryView[]>([]);

  const wasOpenRef = useRef(false);

  useEffect(() => {
    return subscribeSoundPrefs(setLocalSoundPrefs);
  }, []);

  useEffect(() => {
    if (!open) {
      return;
    }
    let active = true;
    const poll = () => {
      api
        .getControllerBatteryList()
        .then((list) => {
          if (active) {
            setOsControllers(list);
          }
        })
        .catch(() => {});
    };
    poll();
    const timer = window.setInterval(poll, 30_000);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, [open]);

  useEffect(() => {
    if (open && !wasOpenRef.current) {
      setFocusedIdx(0);
      setSwitcherOpen(false);
      setSwitcherFocusIdx(0);
      setInSwitcher(false);
      setControllerInfoOpen(false);
      setLocalSoundPrefs(getSoundPrefs());
    }
    wasOpenRef.current = open;
  }, [open]);

  const recentGames = useMemo(() => {
    return [...installedGames]
      .sort((a, b) => {
        const timeDiff =
          parsePlayedAt(b.last_played_at) - parsePlayedAt(a.last_played_at);
        if (timeDiff !== 0) {
          return timeDiff;
        }
        const playDiff = (b.playtime_seconds ?? 0) - (a.playtime_seconds ?? 0);
        if (playDiff !== 0) {
          return playDiff;
        }
        return a.title.localeCompare(b.title);
      })
      .slice(0, 3);
  }, [installedGames]);

  useEffect(() => {
    setSwitcherFocusIdx((prev) =>
      recentGames.length === 0 ? 0 : Math.min(prev, recentGames.length - 1)
    );
  }, [recentGames.length]);

  const closeDock = useCallback(() => {
    playBackTick();
    setSwitcherOpen(false);
    setInSwitcher(false);
    setControllerInfoOpen(false);
    onClose();
  }, [onClose]);

  const handleLaunchFromSwitcher = useCallback(
    (game: InstalledGameView) => {
      setSwitcherOpen(false);
      setInSwitcher(false);
      onClose();
      onLaunchGame(game.source_id, game.game_id).catch(() => {});
    },
    [onClose, onLaunchGame]
  );

  const activateDockItem = useCallback(
    (itemId: DockItemId) => {
      if (itemId === "home") {
        playConfirmChime();
        onClose();
        onJumpHome();
        return;
      }
      if (itemId === "switcher") {
        playConfirmChime();
        setControllerInfoOpen(false);
        setSwitcherOpen((prev) => {
          const next = !prev;
          setInSwitcher(next && recentGames.length > 0);
          setSwitcherFocusIdx(0);
          return next;
        });
        return;
      }
      if (itemId === "downloads") {
        playConfirmChime();
        onClose();
        onOpenDownloads();
        return;
      }
      if (itemId === "friends") {
        playConfirmChime();
        onClose();
        onOpenFriends();
        return;
      }
      if (itemId === "trophies") {
        playConfirmChime();
        onClose();
        onOpenTrophiesShowcase();
        return;
      }
      if (itemId === "media") {
        playConfirmChime();
        onClose();
        onOpenMediaGallery?.();
        return;
      }
      if (itemId === "companion") {
        playConfirmChime();
        onClose();
        onToggleCompanionOverlay?.();
        return;
      }
      if (itemId === "sound") {
        const nextEnabled = !soundPrefs.enabled;
        const updated = setSoundPrefs({ enabled: nextEnabled });
        setLocalSoundPrefs(updated);
        if (nextEnabled) {
          playConfirmChime();
        }
        return;
      }
      if (itemId === "controller") {
        playFocusTick();
        setSwitcherOpen(false);
        setInSwitcher(false);
        setControllerInfoOpen((prev) => !prev);
        return;
      }
      if (itemId === "keyboard") {
        playConfirmChime();
        onClose();
        onOpenKeyboard?.();
        return;
      }
      if (itemId === "shortcuts") {
        playConfirmChime();
        onClose();
        onOpenShortcuts?.();
        return;
      }
      if (itemId === "fullscreen") {
        playConfirmChime();
        onToggleFullscreen?.();
        return;
      }
      if (itemId === "settings") {
        playConfirmChime();
        onClose();
        onOpenSettings();
      }
    },
    [
      onClose,
      onJumpHome,
      recentGames.length,
      onOpenDownloads,
      onOpenFriends,
      onOpenTrophiesShowcase,
      onOpenMediaGallery,
      onToggleCompanionOverlay,
      onOpenKeyboard,
      onOpenShortcuts,
      soundPrefs.enabled,
      onToggleFullscreen,
      onOpenSettings
    ]
  );

  const moveDockFocus = useCallback((nextIdx: number) => {
    const clamped = Math.max(0, Math.min(DOCK_ORDER.length - 1, nextIdx));
    setFocusedIdx((prev) => {
      if (prev !== clamped) {
        playFocusTick();
      }
      return clamped;
    });
    const nextId = DOCK_ORDER[clamped];
    if (nextId !== "switcher") {
      setSwitcherOpen(false);
      setInSwitcher(false);
    }
    if (nextId !== "controller") {
      setControllerInfoOpen(false);
    }
  }, []);

  const navActionsRef = useRef<LocalOverlayHandlers>({
    dismiss: () => {}
  });
  navActionsRef.current = {
    dismiss: () => {
      closeDock();
    },
    onPrev: () => {
      if (inSwitcher && switcherOpen && recentGames.length > 0) {
        setSwitcherFocusIdx((prev) => {
          const next = Math.max(0, prev - 1);
          if (next !== prev) {
            playFocusTick();
          }
          return next;
        });
        return;
      }
      moveDockFocus(focusedIdx - 1);
    },
    onNext: () => {
      if (inSwitcher && switcherOpen && recentGames.length > 0) {
        setSwitcherFocusIdx((prev) => {
          const next = Math.min(recentGames.length - 1, prev + 1);
          if (next !== prev) {
            playFocusTick();
          }
          return next;
        });
        return;
      }
      moveDockFocus(focusedIdx + 1);
    },
    onUp: () => {
      if (DOCK_ORDER[focusedIdx] === "switcher") {
        if (!switcherOpen) {
          playFocusTick();
          setControllerInfoOpen(false);
          setSwitcherOpen(true);
          if (recentGames.length > 0) {
            setInSwitcher(true);
            setSwitcherFocusIdx(0);
          }
        } else if (!inSwitcher && recentGames.length > 0) {
          playFocusTick();
          setInSwitcher(true);
        }
      }
    },
    onDown: () => {
      if (inSwitcher) {
        playFocusTick();
        setInSwitcher(false);
      } else if (switcherOpen) {
        playFocusTick();
        setSwitcherOpen(false);
      } else if (controllerInfoOpen) {
        playFocusTick();
        setControllerInfoOpen(false);
      }
    },
    onConfirm: () => {
      if (inSwitcher && switcherOpen) {
        const target = recentGames[switcherFocusIdx];
        if (target) {
          handleLaunchFromSwitcher(target);
        }
        return;
      }
      const itemId = DOCK_ORDER[focusedIdx];
      if (itemId) {
        activateDockItem(itemId);
      }
    }
  };

  useEffect(() => {
    if (!open) {
      return;
    }
    onRegisterLocalOverlay({
      dismiss: () => navActionsRef.current.dismiss(),
      onPrev: () => navActionsRef.current.onPrev?.(),
      onNext: () => navActionsRef.current.onNext?.(),
      onUp: () => navActionsRef.current.onUp?.(),
      onDown: () => navActionsRef.current.onDown?.(),
      onConfirm: () => navActionsRef.current.onConfirm?.()
    });

    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape" || event.key === "Tab") {
        event.preventDefault();
        event.stopPropagation();
        navActionsRef.current.dismiss();
      } else if (event.key === "ArrowLeft") {
        event.preventDefault();
        event.stopPropagation();
        navActionsRef.current.onPrev?.();
      } else if (event.key === "ArrowRight") {
        event.preventDefault();
        event.stopPropagation();
        navActionsRef.current.onNext?.();
      } else if (event.key === "ArrowUp") {
        event.preventDefault();
        event.stopPropagation();
        navActionsRef.current.onUp?.();
      } else if (event.key === "ArrowDown") {
        event.preventDefault();
        event.stopPropagation();
        navActionsRef.current.onDown?.();
      } else if (event.key === "Enter" || event.key === " ") {
        event.preventDefault();
        event.stopPropagation();
        navActionsRef.current.onConfirm?.();
      }
    };

    window.addEventListener("keydown", handleKeyDown, true);
    return () => {
      window.removeEventListener("keydown", handleKeyDown, true);
      onRegisterLocalOverlay(null);
    };
  }, [open, onRegisterLocalOverlay]);

  if (!open) {
    return null;
  }

  const focusedItemId = DOCK_ORDER[focusedIdx] ?? "home";
  const primaryController = osControllers[0] ?? null;
  const primaryBatteryController =
    osControllers.find((item) => item.battery_percent !== null) ?? null;
  const hasAnyController = Boolean(primaryController) || gamepadStatus.connected;
  const controllerLabel = primaryController
    ? primaryController.name
    : gamepadStatus.connected
    ? gamepadStatus.name || t("cc.controllerConnected")
    : t("cc.keyboardMouse");

  const captionTitle = (() => {
    switch (focusedItemId) {
      case "home":
        return t("cc.home");
      case "switcher":
        return t("cc.switcher");
      case "downloads":
        return activeDownloadsCount > 0
          ? `${t("cc.downloads")} (${activeDownloadsCount})`
          : t("cc.downloads");
      case "friends":
        if (unreadChatTotal > 0) {
          return `${t("cc.friends")} (${unreadChatTotal} ${t("friends.unreadMessages")})`;
        }
        return onlineFriendsCount > 0
          ? `${t("cc.friends")} (${onlineFriendsCount})`
          : t("cc.friends");
      case "trophies":
        return t("cc.trophies");
      case "media":
        return t("cc.mediaGallery");
      case "companion":
        return t("cc.companion");
      case "sound":
        return soundPrefs.enabled ? t("cc.soundOn") : t("cc.soundMuted");
      case "controller":
        return controllerLabel;
      case "keyboard":
        return t("cc.keyboard");
      case "shortcuts":
        return t("cc.shortcuts");
      case "fullscreen":
        return isFullscreen ? t("cc.exitFullscreen") : t("cc.fullscreen");
      case "settings":
        return t("cc.settings");
    }
  })();

  return (
    <div
      className="ps-dock-backdrop"
      onClick={closeDock}
      role="dialog"
      aria-modal="true"
      aria-label={t("nav.controlCenter")}
    >
      <div
        className="ps-dock-anchor"
        onClick={(event) => event.stopPropagation()}
      >
        {primaryBatteryController &&
          primaryBatteryController.battery_percent !== null && (
            <div
              className="ps-dock-battery-pill"
              role="status"
              aria-label={`${t("cc.batteryLabel")}: ${Math.round(primaryBatteryController.battery_percent)}%`}
            >
              <Gamepad2 size={14} strokeWidth={1.75} />
              <span className="ps-dock-battery-name">
                {primaryBatteryController.name}
              </span>
              <span className="ps-dock-battery-meter">
                {primaryBatteryController.is_charging ? (
                  <BatteryCharging size={14} strokeWidth={1.75} />
                ) : (
                  <Battery size={14} strokeWidth={1.75} />
                )}
                <span className="ps-dock-battery-bar" aria-hidden="true">
                  <span
                    className="ps-dock-battery-bar-fill"
                    style={{
                      width: `${Math.max(
                        0,
                        Math.min(
                          100,
                          Math.round(primaryBatteryController.battery_percent)
                        )
                      )}%`
                    }}
                  />
                </span>
                <span className="ps-dock-battery-pct">
                  {Math.round(primaryBatteryController.battery_percent)}%
                </span>
              </span>
            </div>
          )}

        {switcherOpen && (
          <div
            className="ps-dock-popover ps-dock-switcher"
            role="region"
            aria-label={t("cc.switcher")}
          >
            <div className="ps-dock-popover-head">
              <span className="ps-dock-popover-title">{t("cc.switcher")}</span>
              <span className="ps-dock-popover-sub">
                {recentGames.length > 0 ? t("cc.recentGames") : t("cc.noInstalled")}
              </span>
            </div>
            {recentGames.length === 0 ? (
              <div className="ps-dock-switcher-empty">{t("cc.switcherEmpty")}</div>
            ) : (
              <div className="ps-dock-switcher-strip">
                {recentGames.map((game, idx) => {
                  const gradient = getCoverGradient(game.title);
                  const isFocused = inSwitcher && switcherFocusIdx === idx;
                  return (
                    <button
                      key={`${game.source_id}::${game.game_id}`}
                      type="button"
                      className={`ps-dock-switcher-card ${isFocused ? "focused" : ""}`}
                      onMouseEnter={() => {
                        setInSwitcher(true);
                        setSwitcherFocusIdx(idx);
                      }}
                      onClick={() => handleLaunchFromSwitcher(game)}
                    >
                      <div className="ps-dock-switcher-thumb">
                        <SafeImage
                          src={game.cover_url}
                          alt={game.title}
                          className="ps-tile-art"
                          fallback={
                            <div
                              className="ps-tile-monogram"
                              style={{
                                background: gradient.background,
                                fontSize: 16
                              }}
                            >
                              {gradient.monogram}
                            </div>
                          }
                        />
                        <span className="ps-dock-switcher-play" aria-hidden="true">
                          <Play size={13} fill="currentColor" strokeWidth={1.8} />
                        </span>
                      </div>
                      <div className="ps-dock-switcher-meta">
                        <span className="ps-dock-switcher-name">{game.title}</span>
                        <span className="ps-dock-switcher-time">
                          {formatHubPlaytime(game.playtime_seconds, lang)}
                        </span>
                      </div>
                    </button>
                  );
                })}
              </div>
            )}
          </div>
        )}

        {controllerInfoOpen && (
          <div
            className="ps-dock-popover ps-dock-controller-card"
            role="status"
            aria-label={t("cc.controller")}
          >
            <div className="ps-dock-controller-row">
              {hasAnyController ? (
                <Gamepad2 size={18} strokeWidth={1.7} />
              ) : (
                <Keyboard size={18} strokeWidth={1.7} />
              )}
              <div className="ps-dock-controller-text">
                <span className="ps-dock-controller-name">{controllerLabel}</span>
                <span className="ps-dock-controller-sub">
                  {primaryController ? (
                    primaryController.battery_percent !== null ? (
                      <span className="ps-dock-controller-inline-meta">
                        {primaryController.is_charging ? (
                          <BatteryCharging size={13} strokeWidth={1.75} />
                        ) : (
                          <Battery size={13} strokeWidth={1.75} />
                        )}
                        <span>
                          {Math.round(primaryController.battery_percent)}%
                          {primaryController.is_charging
                            ? `, ${t("welcome.controller.charging")}`
                            : primaryController.is_wired
                            ? `, ${t("welcome.controller.wired")}`
                            : ""}
                        </span>
                      </span>
                    ) : primaryController.is_wired ? (
                      <span className="ps-dock-controller-inline-meta">
                        <Cable size={13} strokeWidth={1.75} />
                        <span>{t("welcome.controller.wired")}</span>
                      </span>
                    ) : (
                      t("cc.activeInput")
                    )
                  ) : gamepadStatus.connected ? (
                    t("cc.activeInput")
                  ) : (
                    t("cc.keyboardHint")
                  )}
                </span>
              </div>
            </div>
          </div>
        )}

        <div className="ps-dock-pill" role="toolbar" aria-label={t("nav.controlCenter")}>
          <button
            type="button"
            className={`ps-dock-item ${!inSwitcher && focusedIdx === 0 ? "focused" : ""}`}
            onMouseEnter={() => {
              setInSwitcher(false);
              setFocusedIdx(0);
            }}
            onClick={() => activateDockItem("home")}
            aria-label={t("cc.home")}
            title={t("cc.home")}
          >
            <Home size={20} strokeWidth={1.75} />
          </button>

          <button
            type="button"
            className={`ps-dock-item ${switcherOpen ? "active" : ""} ${!inSwitcher && focusedIdx === 1 ? "focused" : ""}`}
            onMouseEnter={() => {
              setInSwitcher(false);
              setFocusedIdx(1);
            }}
            onClick={() => activateDockItem("switcher")}
            aria-label={t("cc.switcher")}
            aria-expanded={switcherOpen}
            title={t("cc.switcher")}
          >
            <Layers size={20} strokeWidth={1.75} />
          </button>

          <button
            type="button"
            className={`ps-dock-item ${!inSwitcher && focusedIdx === 2 ? "focused" : ""}`}
            onMouseEnter={() => {
              setInSwitcher(false);
              setFocusedIdx(2);
            }}
            onClick={() => activateDockItem("downloads")}
            aria-label={t("cc.downloads")}
            title={t("cc.downloads")}
          >
            <ArrowDownToLine size={20} strokeWidth={1.75} />
            {hasDownloadsIndicator && (
              <span className="ps-dock-dot" aria-hidden="true" />
            )}
          </button>

          <button
            type="button"
            className={`ps-dock-item ${!inSwitcher && focusedIdx === 3 ? "focused" : ""}`}
            onMouseEnter={() => {
              setInSwitcher(false);
              setFocusedIdx(3);
            }}
            onClick={() => activateDockItem("friends")}
            aria-label={
              unreadChatTotal > 0
                ? `${t("cc.friends")} (${unreadChatTotal})`
                : t("cc.friends")
            }
            title={
              unreadChatTotal > 0
                ? `${t("cc.friends")} (${unreadChatTotal} ${t("friends.unreadMessages")})`
                : t("cc.friends")
            }
          >
            <Users size={20} strokeWidth={1.75} />
            {unreadChatTotal > 0 ? (
              <span className="ps-dock-count" aria-hidden="true">
                {unreadChatTotal > 99 ? "99+" : unreadChatTotal}
              </span>
            ) : onlineFriendsCount > 0 ? (
              <span className="ps-dock-count ps-dock-count-subtle" aria-hidden="true">
                {onlineFriendsCount}
              </span>
            ) : null}
          </button>

          <button
            type="button"
            className={`ps-dock-item ${!inSwitcher && focusedIdx === DOCK_ORDER.indexOf("trophies") ? "focused" : ""}`}
            onMouseEnter={() => {
              setInSwitcher(false);
              setFocusedIdx(DOCK_ORDER.indexOf("trophies"));
            }}
            onClick={() => activateDockItem("trophies")}
            aria-label={t("cc.trophies")}
            title={t("cc.trophies")}
          >
            <Award size={20} strokeWidth={1.75} />
          </button>

          <button
            type="button"
            className={`ps-dock-item ${!inSwitcher && focusedIdx === DOCK_ORDER.indexOf("media") ? "focused" : ""}`}
            onMouseEnter={() => {
              setInSwitcher(false);
              setFocusedIdx(DOCK_ORDER.indexOf("media"));
            }}
            onClick={() => activateDockItem("media")}
            aria-label={t("cc.mediaGallery")}
            title={t("cc.mediaGallery")}
          >
            <Camera size={20} strokeWidth={1.75} />
          </button>

          <button
            type="button"
            className={`ps-dock-item ${companionOpen ? "active" : ""} ${!inSwitcher && focusedIdx === DOCK_ORDER.indexOf("companion") ? "focused" : ""}`}
            onMouseEnter={() => {
              setInSwitcher(false);
              setFocusedIdx(DOCK_ORDER.indexOf("companion"));
            }}
            onClick={() => activateDockItem("companion")}
            aria-label={t("cc.companion")}
            aria-pressed={companionOpen}
            title={`${t("cc.companion")} (Ctrl/Cmd+Shift+O)`}
          >
            <AppWindow size={19} strokeWidth={1.75} />
          </button>

          <button
            type="button"
            className={`ps-dock-item ${!soundPrefs.enabled ? "muted" : ""} ${!inSwitcher && focusedIdx === DOCK_ORDER.indexOf("sound") ? "focused" : ""}`}
            onMouseEnter={() => {
              setInSwitcher(false);
              setFocusedIdx(DOCK_ORDER.indexOf("sound"));
            }}
            onClick={() => activateDockItem("sound")}
            aria-label={soundPrefs.enabled ? t("cc.soundOn") : t("cc.soundMuted")}
            aria-pressed={soundPrefs.enabled}
            title={soundPrefs.enabled ? t("cc.soundOn") : t("cc.soundMuted")}
          >
            {soundPrefs.enabled ? (
              <Volume2 size={20} strokeWidth={1.75} />
            ) : (
              <VolumeX size={20} strokeWidth={1.75} />
            )}
          </button>

          <button
            type="button"
            className={`ps-dock-item ${controllerInfoOpen ? "active" : ""} ${!inSwitcher && focusedIdx === DOCK_ORDER.indexOf("controller") ? "focused" : ""}`}
            onMouseEnter={() => {
              setInSwitcher(false);
              setFocusedIdx(DOCK_ORDER.indexOf("controller"));
            }}
            onClick={() => activateDockItem("controller")}
            aria-label={controllerLabel}
            aria-expanded={controllerInfoOpen}
            title={controllerLabel}
          >
            {hasAnyController ? (
              <Gamepad2 size={20} strokeWidth={1.75} />
            ) : (
              <Keyboard size={20} strokeWidth={1.75} />
            )}
          </button>

          <button
            type="button"
            className={`ps-dock-item ${!inSwitcher && focusedIdx === DOCK_ORDER.indexOf("keyboard") ? "focused" : ""}`}
            onMouseEnter={() => {
              setInSwitcher(false);
              setFocusedIdx(DOCK_ORDER.indexOf("keyboard"));
            }}
            onClick={() => activateDockItem("keyboard")}
            aria-label={t("cc.keyboard")}
            title={`${t("cc.keyboard")} (Ctrl/Cmd+Shift+K)`}
          >
            <Keyboard size={20} strokeWidth={1.75} />
          </button>

          <button
            type="button"
            className={`ps-dock-item ${!inSwitcher && focusedIdx === DOCK_ORDER.indexOf("shortcuts") ? "focused" : ""}`}
            onMouseEnter={() => {
              setInSwitcher(false);
              setFocusedIdx(DOCK_ORDER.indexOf("shortcuts"));
            }}
            onClick={() => activateDockItem("shortcuts")}
            aria-label={t("cc.shortcuts")}
            title={`${t("cc.shortcuts")} (?)`}
          >
            <HelpCircle size={19} strokeWidth={1.75} />
          </button>

          <button
            type="button"
            className={`ps-dock-item ${isFullscreen ? "active" : ""} ${!inSwitcher && focusedIdx === DOCK_ORDER.indexOf("fullscreen") ? "focused" : ""}`}
            onMouseEnter={() => {
              setInSwitcher(false);
              setFocusedIdx(DOCK_ORDER.indexOf("fullscreen"));
            }}
            onClick={() => activateDockItem("fullscreen")}
            aria-label={isFullscreen ? t("cc.exitFullscreen") : t("cc.fullscreen")}
            aria-pressed={isFullscreen}
            title={`${isFullscreen ? t("cc.exitFullscreen") : t("cc.fullscreen")} (F11)`}
          >
            {isFullscreen ? (
              <Minimize2 size={19} strokeWidth={1.75} />
            ) : (
              <Maximize2 size={19} strokeWidth={1.75} />
            )}
          </button>

          <button
            type="button"
            className={`ps-dock-item ${!inSwitcher && focusedIdx === DOCK_ORDER.indexOf("settings") ? "focused" : ""}`}
            onMouseEnter={() => {
              setInSwitcher(false);
              setFocusedIdx(DOCK_ORDER.indexOf("settings"));
            }}
            onClick={() => activateDockItem("settings")}
            aria-label={t("cc.settings")}
            title={t("cc.settings")}
          >
            <Settings size={20} strokeWidth={1.75} />
          </button>
        </div>

        <div className="ps-dock-caption" aria-live="polite">
          {captionTitle}
        </div>
      </div>
    </div>
  );
}
