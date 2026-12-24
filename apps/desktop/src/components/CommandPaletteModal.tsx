import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowDownToLine,
  Award,
  Bookmark,
  Camera,
  FileDown,
  Globe,
  HardDrive,
  HelpCircle,
  Keyboard,
  Maximize2,
  Minimize2,
  Play,
  Search,
  Settings,
  ShoppingBag,
  SlidersHorizontal,
  Users,
  X
} from "lucide-react";
import type {
  FriendView,
  InstalledGameView,
  WishlistEntryView
} from "../types/opendepot";
import { formatHubPlaytime, getCoverGradient } from "../utils/format";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import { playBackTick, playConfirmChime, playFocusTick } from "../utils/sound";
import type { VirtualKeyboardConfig } from "./GamepadKeyboardModal";
import type { LocalOverlayHandlers } from "./HomeView";
import { SafeImage } from "./SafeImage";

interface CommandPaletteModalProps {
  open: boolean;
  suspended?: boolean;
  installedGames: InstalledGameView[];
  wishlist: WishlistEntryView[];
  friends: FriendView[];
  isFullscreen: boolean;
  lang: ResolvedUiLanguage;
  onRegisterLocalOverlay: (handlers: LocalOverlayHandlers | null) => void;
  onClose: () => void;
  onJumpToGame: (game: InstalledGameView) => void;
  onLaunchGame: (sourceId: string, gameId: string) => void;
  onOpenStoreForTitle: (title: string) => void;
  onOpenStore: () => void;
  onOpenAutoDetect: () => void;
  onInstallTorrent: () => void;
  onOpenTrophiesActivity: () => void;
  onOpenMediaGallery?: () => void;
  onOpenDownloads: () => void;
  onOpenFriends: () => void;
  onOpenSettings: () => void;
  onOpenOnboarding?: () => void;
  onOpenShortcuts?: () => void;
  onToggleFullscreen: () => void;
  onSwitchLanguage: () => void;
  onOpenVirtualKeyboard?: (config: VirtualKeyboardConfig) => void;
}

type CommandSectionId = "games" | "wishlist" | "friends" | "actions";

interface CommandPaletteItem {
  id: string;
  section: CommandSectionId;
  title: string;
  subtitle: string;
  badge?: string;
  coverUrl?: string | null;
  monogramSeed?: string;
  avatarLetter?: string;
  icon?: typeof Search;
  secondaryPlay?: () => void;
  onSelect: () => void;
}

export function CommandPaletteModal({
  open,
  suspended = false,
  installedGames,
  wishlist,
  friends,
  isFullscreen,
  lang,
  onRegisterLocalOverlay,
  onClose,
  onJumpToGame,
  onLaunchGame,
  onOpenStoreForTitle,
  onOpenStore,
  onOpenAutoDetect,
  onInstallTorrent,
  onOpenTrophiesActivity,
  onOpenMediaGallery,
  onOpenDownloads,
  onOpenFriends,
  onOpenSettings,
  onOpenOnboarding,
  onOpenShortcuts,
  onToggleFullscreen,
  onSwitchLanguage,
  onOpenVirtualKeyboard
}: CommandPaletteModalProps) {
  const t = createTranslator(lang);
  const [query, setQuery] = useState("");
  const [activeIdx, setActiveIdx] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const itemRefs = useRef<Array<HTMLButtonElement | null>>([]);

  useEffect(() => {
    if (!open) {
      return;
    }
    setQuery("");
    setActiveIdx(0);
    const timer = window.setTimeout(() => {
      inputRef.current?.focus();
    }, 15);
    return () => window.clearTimeout(timer);
  }, [open]);

  const sections = useMemo(() => {
    const q = query.trim().toLowerCase();
    const matches = (...fields: Array<string | null | undefined>): boolean => {
      if (!q) {
        return true;
      }
      return fields.some((field) => field && field.toLowerCase().includes(q));
    };

    const gameItems: CommandPaletteItem[] = installedGames
      .filter((game) => matches(game.title, game.version, ...(game.collections ?? [])))
      .slice(0, q ? 12 : 6)
      .map((game) => ({
        id: `game:${game.source_id}:${game.game_id}`,
        section: "games",
        title: game.title,
        subtitle:
          game.playtime_seconds > 0
            ? `v${game.version}, ${formatHubPlaytime(game.playtime_seconds, lang)}`
            : `v${game.version}`,
        badge: t("cmd.jumpToGame"),
        coverUrl: game.cover_url,
        monogramSeed: game.title,
        secondaryPlay:
          game.trust_status === "revoked"
            ? undefined
            : () => {
                onClose();
                onLaunchGame(game.source_id, game.game_id);
              },
        onSelect: () => {
          onClose();
          onJumpToGame(game);
        }
      }));

    const wishlistItems: CommandPaletteItem[] = wishlist
      .filter((entry) => matches(entry.title, entry.normalized_title))
      .slice(0, q ? 10 : 5)
      .map((entry) => ({
        id: `wishlist:${entry.normalized_title}`,
        section: "wishlist",
        title: entry.title,
        subtitle: t("cmd.openInStore"),
        coverUrl: entry.cover_url,
        monogramSeed: entry.title,
        icon: Bookmark,
        onSelect: () => {
          onClose();
          onOpenStoreForTitle(entry.title);
        }
      }));

    const friendStatusLabel = (friend: FriendView): string => {
      if (friend.current_game) {
        return `${t("common.playing")} ${friend.current_game}`;
      }
      if (friend.status === "online") {
        return t("common.online");
      }
      if (friend.status === "away") {
        return t("common.away");
      }
      return t("common.offline");
    };

    const friendItems: CommandPaletteItem[] = friends
      .filter((friend) => matches(friend.display_name, friend.current_game, friend.status))
      .slice(0, q ? 10 : 5)
      .map((friend) => ({
        id: `friend:${friend.node_id}`,
        section: "friends",
        title: friend.display_name,
        subtitle: friendStatusLabel(friend),
        badge: t("cmd.openFriends"),
        avatarLetter: friend.display_name.slice(0, 1).toUpperCase() || "P",
        onSelect: () => {
          onClose();
          onOpenFriends();
        }
      }));

    const allActions: Array<CommandPaletteItem & { keywords: string }> = [
      {
        id: "action:open-store",
        section: "actions",
        title: t("cmd.action.openStore"),
        subtitle: t("store.title"),
        icon: ShoppingBag,
        keywords: "store catalog browse shop магазин каталог",
        onSelect: () => {
          onClose();
          onOpenStore();
        }
      },
      {
        id: "action:auto-detect",
        section: "actions",
        title: t("cmd.action.autoDetect"),
        subtitle: t("host.title"),
        icon: HardDrive,
        keywords: "auto detect scan steam gog epic drives games автопоиск диски",
        onSelect: () => {
          onClose();
          onOpenAutoDetect();
        }
      },
      {
        id: "action:install-torrent",
        section: "actions",
        title: t("cmd.action.installTorrent"),
        subtitle: ".torrent",
        icon: FileDown,
        keywords: "torrent repack magnet file install торрент",
        onSelect: () => {
          onClose();
          onInstallTorrent();
        }
      },
      {
        id: "action:trophies-activity",
        section: "actions",
        title: t("cmd.action.trophiesActivity"),
        subtitle: t("trophies.activity"),
        icon: Award,
        keywords: "trophies platinum activity streak wrap призы активность",
        onSelect: () => {
          onClose();
          onOpenTrophiesActivity();
        }
      },
      ...(onOpenMediaGallery
        ? [
            {
              id: "action:media-gallery",
              section: "actions" as const,
              title: t("cmd.action.mediaGallery"),
              subtitle: t("media.title"),
              icon: Camera,
              keywords:
                "media gallery screenshots captures souvenirs photos галерея снимки скриншоты",
              onSelect: () => {
                onClose();
                onOpenMediaGallery();
              }
            }
          ]
        : []),
      {
        id: "action:downloads",
        section: "actions",
        title: t("cmd.action.downloads"),
        subtitle: t("nav.downloads"),
        icon: ArrowDownToLine,
        keywords: "downloads queue speed seeding загрузки",
        onSelect: () => {
          onClose();
          onOpenDownloads();
        }
      },
      {
        id: "action:settings",
        section: "actions",
        title: t("cmd.action.settings"),
        subtitle: t("settings.title"),
        icon: Settings,
        keywords: "settings storage backup preferences настройки",
        onSelect: () => {
          onClose();
          onOpenSettings();
        }
      },
      ...(onOpenOnboarding
        ? [
            {
              id: "action:setup-wizard",
              section: "actions" as const,
              title: t("cmd.action.setupWizard"),
              subtitle: t("onboarding.title"),
              icon: SlidersHorizontal,
              keywords:
                "setup wizard onboarding first run welcome guide мастер настройка",
              onSelect: () => {
                onClose();
                onOpenOnboarding();
              }
            }
          ]
        : []),
      ...(onOpenShortcuts
        ? [
            {
              id: "action:shortcuts",
              section: "actions" as const,
              title: t("cmd.action.shortcuts"),
              subtitle: "?",
              icon: HelpCircle,
              keywords:
                "shortcuts hotkeys keys gamepad controls help guide горячие клавиши геймпад",
              onSelect: () => {
                onClose();
                onOpenShortcuts();
              }
            }
          ]
        : []),
      {
        id: "action:toggle-fullscreen",
        section: "actions",
        title: t("cmd.action.toggleFullscreen"),
        subtitle: isFullscreen ? t("cc.exitFullscreen") : t("cc.fullscreen"),
        icon: isFullscreen ? Minimize2 : Maximize2,
        keywords: "fullscreen big picture f11 screen полный экран",
        onSelect: () => {
          onClose();
          onToggleFullscreen();
        }
      },
      {
        id: "action:switch-language",
        section: "actions",
        title: t("cmd.action.switchLanguage"),
        subtitle: lang === "ru" ? "RU -> EN" : "EN -> RU",
        icon: Globe,
        keywords: "language english russian en ru язык русский",
        onSelect: () => {
          onClose();
          onSwitchLanguage();
        }
      }
    ];

    const actionItems: CommandPaletteItem[] = allActions.filter((action) =>
      matches(action.title, action.subtitle, action.keywords)
    );

    const groups: Array<{
      id: CommandSectionId;
      label: string;
      items: CommandPaletteItem[];
    }> = [];

    if (gameItems.length > 0) {
      groups.push({ id: "games", label: t("cmd.section.games"), items: gameItems });
    }
    if (wishlistItems.length > 0) {
      groups.push({
        id: "wishlist",
        label: t("cmd.section.wishlist"),
        items: wishlistItems
      });
    }
    if (friendItems.length > 0) {
      groups.push({ id: "friends", label: t("cmd.section.friends"), items: friendItems });
    }
    if (actionItems.length > 0) {
      groups.push({ id: "actions", label: t("cmd.section.actions"), items: actionItems });
    }
    return groups;
  }, [
    query,
    installedGames,
    wishlist,
    friends,
    isFullscreen,
    lang,
    onClose,
    onJumpToGame,
    onLaunchGame,
    onOpenStoreForTitle,
    onOpenStore,
    onOpenAutoDetect,
    onInstallTorrent,
    onOpenTrophiesActivity,
    onOpenMediaGallery,
    onOpenDownloads,
    onOpenFriends,
    onOpenSettings,
    onOpenOnboarding,
    onOpenShortcuts,
    onToggleFullscreen,
    onSwitchLanguage
  ]);

  const flatItems = useMemo(
    () => sections.flatMap((group) => group.items),
    [sections]
  );

  useEffect(() => {
    setActiveIdx((prev) => {
      if (flatItems.length === 0) {
        return 0;
      }
      return Math.min(prev, flatItems.length - 1);
    });
  }, [flatItems.length]);

  useEffect(() => {
    if (!open || flatItems.length === 0) {
      return;
    }
    const node = itemRefs.current[activeIdx];
    if (node) {
      node.scrollIntoView({ block: "nearest" });
    }
  }, [open, activeIdx, flatItems.length]);

  const moveUp = useCallback(() => {
    setActiveIdx((prev) => {
      if (flatItems.length === 0) {
        return 0;
      }
      const next = prev <= 0 ? flatItems.length - 1 : prev - 1;
      if (next !== prev) {
        playFocusTick();
      }
      return next;
    });
  }, [flatItems.length]);

  const moveDown = useCallback(() => {
    setActiveIdx((prev) => {
      if (flatItems.length === 0) {
        return 0;
      }
      const next = prev >= flatItems.length - 1 ? 0 : prev + 1;
      if (next !== prev) {
        playFocusTick();
      }
      return next;
    });
  }, [flatItems.length]);

  const confirmActive = useCallback(() => {
    const item = flatItems[activeIdx];
    if (!item) {
      return;
    }
    playConfirmChime();
    item.onSelect();
  }, [flatItems, activeIdx]);

  const dismissPalette = useCallback(() => {
    playBackTick();
    onClose();
  }, [onClose]);

  const actionsRef = useRef({
    onUp: moveUp,
    onDown: moveDown,
    onConfirm: confirmActive,
    dismiss: dismissPalette
  });
  actionsRef.current = {
    onUp: moveUp,
    onDown: moveDown,
    onConfirm: confirmActive,
    dismiss: dismissPalette
  };

  useEffect(() => {
    if (!open) {
      return;
    }
    onRegisterLocalOverlay({
      dismiss: () => actionsRef.current.dismiss(),
      onUp: () => actionsRef.current.onUp(),
      onDown: () => actionsRef.current.onDown(),
      onConfirm: () => actionsRef.current.onConfirm()
    });
    return () => {
      onRegisterLocalOverlay(null);
    };
  }, [open, onRegisterLocalOverlay]);

  useEffect(() => {
    if (!open || suspended) {
      return;
    }
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        actionsRef.current.dismiss();
      } else if (event.key === "ArrowDown") {
        event.preventDefault();
        event.stopPropagation();
        actionsRef.current.onDown();
      } else if (event.key === "ArrowUp") {
        event.preventDefault();
        event.stopPropagation();
        actionsRef.current.onUp();
      } else if (event.key === "Enter") {
        event.preventDefault();
        event.stopPropagation();
        actionsRef.current.onConfirm();
      }
    };
    window.addEventListener("keydown", handleKeyDown, true);
    return () => window.removeEventListener("keydown", handleKeyDown, true);
  }, [open, suspended]);

  if (!open) {
    return null;
  }

  let runningIndex = 0;

  return (
    <div
      className="ps-modal-backdrop ps-cmd-backdrop"
      onClick={dismissPalette}
      role="presentation"
    >
      <div
        className="ps-cmd-modal"
        role="dialog"
        aria-modal="true"
        aria-label={t("cmd.triggerHint")}
        onClick={(event) => event.stopPropagation()}
      >
        <div className="ps-cmd-search-bar">
          <Search size={18} strokeWidth={1.75} color="rgba(255,255,255,0.56)" />
          <input
            ref={inputRef}
            className="ps-cmd-input"
            value={query}
            onChange={(event) => {
              setQuery(event.target.value);
              setActiveIdx(0);
            }}
            placeholder={t("cmd.placeholder")}
            aria-label={t("cmd.placeholder")}
          />
          {query && (
            <button
              type="button"
              className="ps-icon-btn"
              style={{ width: 28, height: 28 }}
              onClick={() => {
                setQuery("");
                setActiveIdx(0);
                inputRef.current?.focus();
              }}
              aria-label={t("nav.clearSearch")}
            >
              <X size={14} />
            </button>
          )}
          {onOpenVirtualKeyboard && (
            <button
              type="button"
              className="ps-vk-trigger-btn"
              title={t("vk.openButton")}
              aria-label={t("vk.openButton")}
              onClick={() =>
                onOpenVirtualKeyboard({
                  title: t("cmd.triggerHint"),
                  initialValue: query,
                  placeholder: t("cmd.placeholder"),
                  onSubmit: (val) => {
                    setQuery(val);
                    setActiveIdx(0);
                  }
                })
              }
            >
              <Keyboard size={15} strokeWidth={1.75} />
            </button>
          )}
        </div>

        <div className="ps-cmd-list" role="listbox">
          {sections.length === 0 ? (
            <div className="ps-cmd-empty">{t("cmd.empty")}</div>
          ) : (
            sections.map((section) => (
              <div key={section.id} className="ps-cmd-group">
                <div className="ps-cmd-group-label">{section.label}</div>
                {section.items.map((item) => {
                  const idx = runningIndex;
                  runningIndex += 1;
                  const isFocused = idx === activeIdx;
                  const Icon = item.icon;
                  const gradient = item.monogramSeed
                    ? getCoverGradient(item.monogramSeed)
                    : null;

                  return (
                    <div
                      key={item.id}
                      className={`ps-cmd-row-wrap ${isFocused ? "focused" : ""}`}
                    >
                      <button
                        ref={(el) => {
                          itemRefs.current[idx] = el;
                        }}
                        type="button"
                        role="option"
                        aria-selected={isFocused}
                        className={`ps-cmd-item ${isFocused ? "focused" : ""}`}
                        onMouseEnter={() => setActiveIdx(idx)}
                        onClick={() => {
                          playConfirmChime();
                          item.onSelect();
                        }}
                      >
                        <div className="ps-cmd-item-leading">
                          {item.monogramSeed ? (
                            <div className="ps-cmd-thumb">
                              <SafeImage
                                src={item.coverUrl ?? null}
                                alt={item.title}
                                className="ps-tile-art"
                                fallback={
                                  <div
                                    className="ps-tile-monogram"
                                    style={{
                                      background: gradient?.background,
                                      fontSize: 12
                                    }}
                                  >
                                    {gradient?.monogram}
                                  </div>
                                }
                              />
                            </div>
                          ) : item.avatarLetter ? (
                            <span className="ps-cmd-avatar">
                              {item.avatarLetter}
                            </span>
                          ) : Icon ? (
                            <span className="ps-cmd-icon-box">
                              <Icon size={16} strokeWidth={1.75} />
                            </span>
                          ) : (
                            <span className="ps-cmd-icon-box">
                              <Users size={16} strokeWidth={1.75} />
                            </span>
                          )}
                        </div>

                        <div className="ps-cmd-item-body">
                          <span className="ps-cmd-item-title">{item.title}</span>
                          <span className="ps-cmd-item-sub">{item.subtitle}</span>
                        </div>

                        {item.badge && !item.secondaryPlay && (
                          <span className="ps-cmd-item-badge">{item.badge}</span>
                        )}
                      </button>

                      {item.secondaryPlay && (
                        <button
                          type="button"
                          className="ps-cmd-play-btn"
                          title={t("home.play")}
                          aria-label={`${t("home.play")} ${item.title}`}
                          onClick={(event) => {
                            event.stopPropagation();
                            playConfirmChime();
                            item.secondaryPlay?.();
                          }}
                        >
                          <Play size={13} strokeWidth={2} />
                          <span>{t("home.play")}</span>
                        </button>
                      )}
                    </div>
                  );
                })}
              </div>
            ))
          )}
        </div>

        <div className="ps-cmd-footer" aria-hidden="true">
          <span className="ps-cmd-footer-hint">
            <kbd className="ps-cmd-kbd">Up</kbd>
            <kbd className="ps-cmd-kbd">Down</kbd>
            <span>{t("cmd.footer.navigate")}</span>
          </span>
          <span className="ps-cmd-footer-hint">
            <kbd className="ps-cmd-kbd">Enter</kbd>
            <span>{t("cmd.footer.select")}</span>
          </span>
          <span className="ps-cmd-footer-hint">
            <kbd className="ps-cmd-kbd">Esc</kbd>
            <span>{t("cmd.footer.close")}</span>
          </span>
        </div>
      </div>
    </div>
  );
}
