import { useEffect, useRef, useState } from "react";
import { ArrowDownToLine, Search, Settings, Users, X } from "lucide-react";
import type { NavSection } from "../types/opendepot";

interface TopNavBarProps {
  activeSection: NavSection;
  onSelectSection: (section: NavSection) => void;
  searchOpen: boolean;
  searchQuery: string;
  onToggleSearch: () => void;
  onChangeSearch: (query: string) => void;
  downloadsOpen: boolean;
  onToggleDownloads: () => void;
  hasDownloadsIndicator: boolean;
  friendsOpen: boolean;
  onOpenFriends: () => void;
  settingsOpen: boolean;
  onOpenSettings: () => void;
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
  onChangeSearch,
  downloadsOpen,
  onToggleDownloads,
  hasDownloadsIndicator,
  friendsOpen,
  onOpenFriends,
  settingsOpen,
  onOpenSettings
}: TopNavBarProps) {
  const [clockText, setClockText] = useState(() => formatClock(new Date()));
  const searchInputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    const id = window.setInterval(() => {
      setClockText(formatClock(new Date()));
    }, 15000);
    return () => window.clearInterval(id);
  }, []);

  useEffect(() => {
    if (searchOpen) {
      window.setTimeout(() => {
        searchInputRef.current?.focus();
      }, 20);
    }
  }, [searchOpen]);

  return (
    <>
      <header className="ps-topbar">
        <nav className="ps-topbar-tabs" aria-label="Primary navigation">
          <button
            type="button"
            className={`ps-topbar-tab ${activeSection === "games" ? "active" : ""}`}
            onClick={() => onSelectSection("games")}
          >
            Games
          </button>
          <button
            type="button"
            className={`ps-topbar-tab ${activeSection === "host" ? "active" : ""}`}
            onClick={() => onSelectSection("host")}
          >
            Host
          </button>
        </nav>

        <div className="ps-topbar-right">
          <button
            type="button"
            className={`ps-topbar-icon-btn ${searchOpen || searchQuery.trim() ? "active" : ""}`}
            onClick={onToggleSearch}
            aria-label="Search games"
            title="Search"
          >
            <Search size={19} strokeWidth={1.75} />
          </button>

          <button
            type="button"
            className={`ps-topbar-icon-btn ${downloadsOpen ? "active" : ""}`}
            onClick={onToggleDownloads}
            aria-label="Downloads"
            title="Downloads"
          >
            <ArrowDownToLine size={19} strokeWidth={1.75} />
            {hasDownloadsIndicator && <span className="ps-topbar-dot" aria-hidden="true" />}
          </button>

          <button
            type="button"
            className={`ps-topbar-icon-btn ${friendsOpen ? "active" : ""}`}
            onClick={onOpenFriends}
            aria-label="Friends"
            title="Friends"
          >
            <Users size={19} strokeWidth={1.75} />
          </button>

          <button
            type="button"
            className={`ps-topbar-icon-btn ${settingsOpen ? "active" : ""}`}
            onClick={onOpenSettings}
            aria-label="Settings"
            title="Settings"
          >
            <Settings size={19} strokeWidth={1.75} />
          </button>

          <span className="ps-topbar-clock" aria-label="Current time">
            {clockText}
          </span>
        </div>
      </header>

      {searchOpen && (
        <div className="ps-search-bar-overlay">
          <div className="ps-search-bar-box" role="search">
            <Search size={17} strokeWidth={1.75} color="rgba(255,255,255,0.52)" />
            <input
              ref={searchInputRef}
              className="ps-search-bar-input"
              value={searchQuery}
              onChange={(event) => onChangeSearch(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Escape") {
                  event.preventDefault();
                  onToggleSearch();
                }
              }}
              placeholder="Search games..."
              aria-label="Search games"
            />
            {searchQuery && (
              <button
                type="button"
                className="ps-topbar-icon-btn"
                style={{ width: 28, height: 28 }}
                onClick={() => onChangeSearch("")}
                aria-label="Clear search"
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
