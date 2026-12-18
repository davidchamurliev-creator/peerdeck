import { useEffect, useState } from "react";
import {
  Activity,
  FolderPlus,
  Gamepad2,
  HardDrive,
  Library,
  Maximize2,
  Minimize2,
  Search,
  Settings,
  ShoppingBag,
  Users,
  X
} from "lucide-react";
import type { NavSection } from "../types/opendepot";
import { formatSpeed } from "../utils/format";

interface TopNavBarProps {
  activeSection: NavSection;
  onSelectSection: (section: NavSection) => void;
  searchQuery: string;
  onChangeSearch: (query: string) => void;
  onOpenAddGame: () => void;
  controlCenterOpen: boolean;
  onToggleControlCenter: () => void;
  onOpenSettings: () => void;
  activeDownloadCount: number;
  totalDownloadBps: number;
  hasUpdateAvailable: boolean;
  libraryCount: number;
  friendsOnlineCount: number;
  gamepadConnected: boolean;
}

function formatClock(now: Date): string {
  const hours = String(now.getHours()).padStart(2, "0");
  const minutes = String(now.getMinutes()).padStart(2, "0");
  return `${hours}:${minutes}`;
}

export function TopNavBar({
  activeSection,
  onSelectSection,
  searchQuery,
  onChangeSearch,
  onOpenAddGame,
  controlCenterOpen,
  onToggleControlCenter,
  onOpenSettings,
  activeDownloadCount,
  totalDownloadBps,
  hasUpdateAvailable,
  libraryCount,
  friendsOnlineCount,
  gamepadConnected
}: TopNavBarProps) {
  const [clock, setClock] = useState(() => formatClock(new Date()));
  const [searchOpen, setSearchOpen] = useState(false);
  const [isFullscreen, setIsFullscreen] = useState(false);

  useEffect(() => {
    const id = window.setInterval(() => {
      setClock(formatClock(new Date()));
    }, 15000);
    return () => window.clearInterval(id);
  }, []);

  useEffect(() => {
    const handleFs = () => {
      setIsFullscreen(Boolean(document.fullscreenElement));
    };
    document.addEventListener("fullscreenchange", handleFs);
    return () => document.removeEventListener("fullscreenchange", handleFs);
  }, []);

  const toggleFullscreen = async () => {
    try {
      if (document.fullscreenElement) {
        await document.exitFullscreen();
      } else {
        await document.documentElement.requestFullscreen();
      }
    } catch {
      setIsFullscreen(Boolean(document.fullscreenElement));
    }
  };

  const tabs: Array<{
    id: NavSection;
    label: string;
    icon: typeof Library;
    count?: number;
  }> = [
    { id: "library", label: "Library", icon: Library, count: libraryCount },
    { id: "store", label: "Store", icon: ShoppingBag },
    { id: "storage", label: "Storage", icon: HardDrive },
    { id: "friends", label: "Friends", icon: Users, count: friendsOnlineCount }
  ];

  return (
    <header className="ps-topbar">
      <div className="ps-topbar-left">
        <div className="ps-brand">
          <div className="ps-brand-mark">
            <Gamepad2 size={18} />
          </div>
          <span>Peerdeck</span>
        </div>

        <nav className="ps-nav-tabs" aria-label="Primary navigation">
          {tabs.map((tab) => {
            const Icon = tab.icon;
            const active = activeSection === tab.id;
            return (
              <button
                key={tab.id}
                type="button"
                className={`ps-nav-tab ${active ? "active" : ""}`}
                onClick={() => onSelectSection(tab.id)}
              >
                <Icon size={17} />
                <span>{tab.label}</span>
                {typeof tab.count === "number" && tab.count > 0 && (
                  <span className="ps-nav-count">{tab.count}</span>
                )}
              </button>
            );
          })}
        </nav>
      </div>

      <div className="ps-topbar-right">
        {searchOpen || searchQuery.length > 0 ? (
          <div className="ps-search-box">
            <Search size={15} color="#8fa3bf" />
            <input
              type="text"
              value={searchQuery}
              onChange={(event) => onChangeSearch(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Escape") {
                  event.preventDefault();
                  onChangeSearch("");
                  setSearchOpen(false);
                }
              }}
              placeholder="Search games or genres"
              autoFocus
            />
            <button
              type="button"
              className="ps-icon-btn"
              style={{ width: 24, height: 24, border: "none", background: "transparent" }}
              onClick={() => {
                onChangeSearch("");
                setSearchOpen(false);
              }}
              aria-label="Close search"
            >
              <X size={14} />
            </button>
          </div>
        ) : (
          <button
            type="button"
            className="ps-icon-btn"
            onClick={() => setSearchOpen(true)}
            aria-label="Search games"
            title="Search games"
          >
            <Search size={17} />
          </button>
        )}

        <button
          type="button"
          className="ps-btn ps-btn-cyan ps-btn-sm"
          style={{ height: 38, padding: "0 15px" }}
          onClick={onOpenAddGame}
        >
          <FolderPlus size={16} />
          <span>Add / Scan</span>
        </button>

        <button
          type="button"
          className={`ps-control-pill ${controlCenterOpen ? "active" : ""}`}
          onClick={onToggleControlCenter}
          aria-label="Open Control Center"
        >
          <Activity size={16} />
          <span>
            {activeDownloadCount > 0
              ? `${activeDownloadCount} active`
              : "Control Center"}
          </span>
          {totalDownloadBps > 0 && (
            <span style={{ color: "#38bdf8", fontVariantNumeric: "tabular-nums" }}>
              {formatSpeed(totalDownloadBps)}
            </span>
          )}
          {hasUpdateAvailable && (
            <span className="ps-update-dot" title="Update ready" />
          )}
        </button>

        {gamepadConnected && (
          <span
            className="ps-icon-btn glow"
            title="Controller connected"
            aria-label="Controller connected"
          >
            <Gamepad2 size={17} />
          </span>
        )}

        <button
          type="button"
          className="ps-icon-btn"
          onClick={onOpenSettings}
          aria-label="Open Settings"
          title="Settings"
        >
          <Settings size={17} />
        </button>

        <button
          type="button"
          className="ps-icon-btn"
          onClick={toggleFullscreen}
          aria-label="Toggle Fullscreen"
          title="Toggle Fullscreen"
        >
          {isFullscreen ? <Minimize2 size={16} /> : <Maximize2 size={16} />}
        </button>

        <span className="ps-clock">{clock}</span>
      </div>
    </header>
  );
}
