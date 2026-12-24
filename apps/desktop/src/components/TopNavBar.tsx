import { useEffect, useRef, useState } from "react";
import {
  ArrowDownToLine,
  Award,
  Search,
  Settings,
  SlidersHorizontal,
  Users,
  X
} from "lucide-react";
import type { NavSection } from "../types/opendepot";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";

interface TopNavBarProps {
  activeSection: NavSection;
  onSelectSection: (section: NavSection) => void;
  searchOpen: boolean;
  searchQuery: string;
  onToggleSearch: () => void;
  onCloseSearch: () => void;
  onChangeSearch: (query: string) => void;
  downloadsOpen: boolean;
  onToggleDownloads: () => void;
  hasDownloadsIndicator: boolean;
  friendsOpen: boolean;
  unreadChatTotal?: number;
  onOpenFriends: () => void;
  trophiesOpen: boolean;
  onOpenTrophies: () => void;
  settingsOpen: boolean;
  onOpenSettings: () => void;
  controlCenterOpen: boolean;
  onToggleControlCenter: () => void;
  onOpenCommandPalette?: () => void;
  focused: boolean;
  focusIndex: number;
  lang?: ResolvedUiLanguage;
}

function formatClock(date: Date): string {
  return new Intl.DateTimeFormat(undefined, {
    hour: "2-digit",
    minute: "2-digit",
    hour12: false
  }).format(date);
}

export function TopNavBar({
  activeSection,
  onSelectSection,
  searchOpen,
  searchQuery,
  onToggleSearch,
  onCloseSearch,
  onChangeSearch,
  downloadsOpen,
  onToggleDownloads,
  hasDownloadsIndicator,
  friendsOpen,
  unreadChatTotal = 0,
  onOpenFriends,
  trophiesOpen,
  onOpenTrophies,
  settingsOpen,
  onOpenSettings,
  controlCenterOpen,
  onToggleControlCenter,
  onOpenCommandPalette,
  focused,
  focusIndex,
  lang = "en"
}: TopNavBarProps) {
  const t = createTranslator(lang);
  const isMac =
    typeof navigator !== "undefined" &&
    /mac|iphone|ipad/i.test(navigator.platform || navigator.userAgent);
  const cmdShortcutLabel = isMac ? "Cmd+K" : "Ctrl+K";
  const [clockText, setClockText] = useState(() => formatClock(new Date()));
  const searchInputRef = useRef<HTMLInputElement | null>(null);
  const searchBoxRef = useRef<HTMLDivElement | null>(null);
  const searchBtnRef = useRef<HTMLButtonElement | null>(null);

  useEffect(() => {
    const id = window.setInterval(() => {
      setClockText(formatClock(new Date()));
    }, 15000);
    return () => window.clearInterval(id);
  }, []);

  useEffect(() => {
    if (!searchOpen) {
      return;
    }
    const timer = window.setTimeout(() => {
      searchInputRef.current?.focus();
    }, 20);
    const handleOutside = (event: MouseEvent) => {
      const target = event.target as Node | null;
      if (!target) {
        return;
      }
      if (
        searchBoxRef.current?.contains(target) ||
        searchBtnRef.current?.contains(target)
      ) {
        return;
      }
      onCloseSearch();
    };
    window.addEventListener("mousedown", handleOutside);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener("mousedown", handleOutside);
    };
  }, [searchOpen, onCloseSearch]);

  const trimmedQuery = searchQuery.trim();

  return (
    <>
      <header className="ps-topbar">
        <nav className="ps-topbar-tabs" aria-label="Primary navigation">
          <button
            type="button"
            className={`ps-topbar-tab ${activeSection === "games" ? "active" : ""} ${focused && focusIndex === 0 ? "focused" : ""}`}
            onClick={() => onSelectSection("games")}
          >
            {t("nav.games")}
          </button>
          <button
            type="button"
            className={`ps-topbar-tab ${activeSection === "host" ? "active" : ""} ${focused && focusIndex === 1 ? "focused" : ""}`}
            onClick={() => onSelectSection("host")}
          >
            {t("nav.host")}
          </button>
        </nav>

        <div className="ps-topbar-right">
          {!searchOpen && trimmedQuery && (
            <div className="ps-search-chip" role="status" aria-label={`Filtered by ${trimmedQuery}`}>
              <button
                type="button"
                className="ps-search-chip-text"
                onClick={onToggleSearch}
                title="Edit search filter"
              >
                {trimmedQuery}
              </button>
              <button
                type="button"
                className="ps-search-chip-clear"
                onClick={() => onChangeSearch("")}
                aria-label={t("nav.clearSearch")}
                title={t("nav.clearSearch")}
              >
                <X size={13} strokeWidth={2} />
              </button>
            </div>
          )}

          {onOpenCommandPalette && (
            <button
              type="button"
              className="ps-topbar-cmd-trigger"
              onClick={onOpenCommandPalette}
              aria-label={`${t("cmd.triggerHint")} (${cmdShortcutLabel})`}
              title={`${t("cmd.triggerHint")} (${cmdShortcutLabel})`}
            >
              <span>{cmdShortcutLabel}</span>
            </button>
          )}

          <button
            ref={searchBtnRef}
            type="button"
            className={`ps-topbar-icon-btn ${searchOpen || trimmedQuery ? "active" : ""} ${focused && focusIndex === 2 ? "focused" : ""}`}
            onClick={onToggleSearch}
            aria-label={t("nav.search")}
            title={`${t("nav.search")} (${cmdShortcutLabel})`}
          >
            <Search size={19} strokeWidth={1.75} />
          </button>

          <button
            type="button"
            className={`ps-topbar-icon-btn ${downloadsOpen ? "active" : ""} ${focused && focusIndex === 3 ? "focused" : ""}`}
            onClick={onToggleDownloads}
            aria-label={t("nav.downloads")}
            title={t("nav.downloads")}
          >
            <ArrowDownToLine size={19} strokeWidth={1.75} />
            {hasDownloadsIndicator && <span className="ps-topbar-dot" aria-hidden="true" />}
          </button>

          <button
            type="button"
            className={`ps-topbar-icon-btn ${friendsOpen ? "active" : ""} ${focused && focusIndex === 4 ? "focused" : ""}`}
            onClick={onOpenFriends}
            aria-label={
              unreadChatTotal > 0
                ? `${t("nav.friends")} (${unreadChatTotal})`
                : t("nav.friends")
            }
            title={
              unreadChatTotal > 0
                ? `${t("nav.friends")} (${unreadChatTotal})`
                : t("nav.friends")
            }
          >
            <Users size={19} strokeWidth={1.75} />
            {unreadChatTotal > 0 && (
              <span className="ps-topbar-badge" aria-hidden="true">
                {unreadChatTotal > 99 ? "99+" : unreadChatTotal}
              </span>
            )}
          </button>

          <button
            type="button"
            className={`ps-topbar-icon-btn ${trophiesOpen ? "active" : ""} ${focused && focusIndex === 5 ? "focused" : ""}`}
            onClick={onOpenTrophies}
            aria-label={t("nav.trophies")}
            title={t("nav.trophies")}
          >
            <Award size={19} strokeWidth={1.75} />
          </button>

          <button
            type="button"
            className={`ps-topbar-icon-btn ${settingsOpen ? "active" : ""} ${focused && focusIndex === 6 ? "focused" : ""}`}
            onClick={onOpenSettings}
            aria-label={t("nav.settings")}
            title={t("nav.settings")}
          >
            <Settings size={19} strokeWidth={1.75} />
          </button>

          <button
            type="button"
            className={`ps-topbar-icon-btn ${controlCenterOpen ? "active" : ""} ${focused && focusIndex === 7 ? "focused" : ""}`}
            onClick={onToggleControlCenter}
            aria-label={t("nav.controlCenter")}
            aria-expanded={controlCenterOpen}
            title={`${t("nav.controlCenter")} (Tab)`}
          >
            <SlidersHorizontal size={18} strokeWidth={1.75} />
          </button>

          <span className="ps-topbar-clock" aria-label="Current time">
            {clockText}
          </span>
        </div>
      </header>

      {searchOpen && (
        <div className="ps-search-bar-overlay">
          <div ref={searchBoxRef} className="ps-search-bar-box" role="search">
            <Search size={17} strokeWidth={1.75} color="rgba(255,255,255,0.52)" />
            <input
              ref={searchInputRef}
              className="ps-search-bar-input"
              value={searchQuery}
              onChange={(event) => onChangeSearch(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Escape") {
                  event.preventDefault();
                  searchInputRef.current?.blur();
                  onCloseSearch();
                } else if (event.key === "Enter" || event.key === "ArrowDown") {
                  event.preventDefault();
                  searchInputRef.current?.blur();
                  onCloseSearch();
                }
              }}
              placeholder={t("nav.searchPlaceholder")}
              aria-label={t("nav.search")}
            />
            {searchQuery && (
              <button
                type="button"
                className="ps-topbar-icon-btn"
                style={{ width: 28, height: 28 }}
                onClick={() => onChangeSearch("")}
                aria-label={t("nav.clearSearch")}
              >
                <X size={15} />
              </button>
            )}
          </div>
        </div>
      )}
    </>
  );
}
