import { useState } from "react";
import {
  ArrowDownCircle,
  Check,
  Compass,
  Copy,
  Download,
  Globe,
  Hexagon,
  Library,
  Plus,
  Radio,
  Settings,
  Share2
} from "lucide-react";
import type { UpdaterController } from "../hooks/useUpdater";
import type { DaemonStatus, NavSection, ShareInfo } from "../types/opendepot";

interface SidebarProps {
  activeSection: NavSection;
  onSelectSection: (section: NavSection) => void;
  onOpenAddGame: () => void;
  activeDownloadCount: number;
  installedCount: number;
  sourceCount: number;
  daemonStatus: DaemonStatus;
  shareInfo: ShareInfo | null;
  updater: UpdaterController;
  previewMode: boolean;
}

export function Sidebar({
  activeSection,
  onSelectSection,
  onOpenAddGame,
  activeDownloadCount,
  installedCount,
  sourceCount,
  daemonStatus,
  shareInfo,
  updater,
  previewMode
}: SidebarProps) {
  const [copiedShare, setCopiedShare] = useState(false);

  const shareValue =
    shareInfo && shareInfo.iroh_online && shareInfo.internet_share_code
      ? shareInfo.internet_share_code
      : shareInfo?.share_url ?? "";
  const isInternetShare = Boolean(
    shareInfo && shareInfo.iroh_online && shareInfo.internet_share_code
  );
  const showSharePill = Boolean(
    shareInfo && (shareInfo.iroh_online || shareInfo.active)
  );
  const showUpdateCard =
    updater.status === "available" || updater.status === "downloading";

  const handleCopyShare = async () => {
    if (!shareValue) {
      return;
    }
    try {
      await navigator.clipboard.writeText(shareValue);
      setCopiedShare(true);
      window.setTimeout(() => setCopiedShare(false), 1800);
    } catch {
      setCopiedShare(false);
    }
  };

  const navItems: ReadonlyArray<{
    id: NavSection;
    label: string;
    icon: typeof Compass;
    badge?: number;
    highlightBadge?: boolean;
  }> = [
    { id: "discover", label: "Discover", icon: Compass },
    { id: "library", label: "Library", icon: Library, badge: installedCount },
    {
      id: "downloads",
      label: "Downloads",
      icon: Download,
      badge: activeDownloadCount,
      highlightBadge: activeDownloadCount > 0
    },
    { id: "sources", label: "Sources", icon: Globe, badge: sourceCount },
    { id: "settings", label: "Settings", icon: Settings }
  ];

  return (
    <aside className="sidebar">
      <div>
        <div className="sidebar-brand">
          <div className="brand-mark">
            <Hexagon size={20} strokeWidth={2.4} />
          </div>
          <div className="brand-text">
            <span className="brand-title">Peerdeck</span>
            <span className="brand-subtitle">P2P Game Launcher</span>
          </div>
        </div>

        <button
          type="button"
          className="btn btn-emerald sidebar-add-btn"
          onClick={onOpenAddGame}
        >
          <Plus size={16} />
          <span>Add Game</span>
        </button>

        <nav className="sidebar-nav" aria-label="Primary Navigation">
          {navItems.map((item) => {
            const Icon = item.icon;
            const isActive = activeSection === item.id;
            return (
              <button
                key={item.id}
                type="button"
                className={`nav-item ${isActive ? "active" : ""}`}
                onClick={() => onSelectSection(item.id)}
              >
                <span className="nav-item-left">
                  <Icon size={17} />
                  <span>{item.label}</span>
                </span>
                {typeof item.badge === "number" && item.badge > 0 && (
                  <span
                    className={`nav-badge tabular ${item.highlightBadge ? "" : "muted"}`}
                  >
                    {item.badge}
                  </span>
                )}
              </button>
            );
          })}
        </nav>
      </div>

      <div className="sidebar-footer">
        {showUpdateCard && (
          <div className="update-pill">
            <div className="daemon-pill-header">
              <span className="daemon-status-label" style={{ fontSize: "12px" }}>
                <ArrowDownCircle size={14} color="#38bdf8" />
                <span>
                  {updater.status === "downloading"
                    ? `Downloading ${updater.progressPercent ?? 0}%`
                    : `Update v${updater.availableVersion ?? ""} ready`}
                </span>
              </span>
            </div>

            {updater.status === "downloading" ? (
              <div className="progress-track">
                <div
                  className="progress-fill emerald"
                  style={{ width: `${updater.progressPercent ?? 15}%` }}
                />
              </div>
            ) : (
              <button
                type="button"
                className="btn btn-primary btn-sm"
                style={{ width: "100%" }}
                onClick={() => updater.installUpdate()}
              >
                <span>Update & Restart</span>
              </button>
            )}
          </div>
        )}

        {previewMode && (
          <div className="preview-banner">
            Browser Preview Mode. Connect via Tauri runtime for live P2P and runner IPC.
          </div>
        )}

        {showSharePill && shareInfo && (
          <div className="share-mini-pill">
            <div className="daemon-pill-header">
              <span className="daemon-status-label" style={{ fontSize: "11.5px" }}>
                <Share2 size={13} color="#10b981" />
                <span>
                  {isInternetShare ? "Internet Share" : "LAN Share"} ({shareInfo.shared_games_count})
                </span>
              </span>
              <button
                type="button"
                className="btn btn-ghost btn-sm"
                style={{ height: "22px", padding: "0 6px", fontSize: "11px" }}
                onClick={handleCopyShare}
                title={isInternetShare ? "Copy Internet Share Code" : "Copy LAN share URL"}
              >
                {copiedShare ? (
                  <>
                    <Check size={11} color="#10b981" />
                    <span>Copied</span>
                  </>
                ) : (
                  <>
                    <Copy size={11} />
                    <span>Copy</span>
                  </>
                )}
              </button>
            </div>
            <button
              type="button"
              className="mono share-mini-url"
              onClick={() => onSelectSection("sources")}
              title="Open Share This PC details"
            >
              {shareValue}
            </button>
          </div>
        )}

        <div className="daemon-pill">
          <div className="daemon-pill-header">
            <span className="daemon-status-label">
              <span className={`status-dot ${daemonStatus.running ? "" : "offline"}`} />
              <span>{daemonStatus.running ? "Tray Daemon Active" : "Daemon Standby"}</span>
            </span>
            <Radio size={13} color="#38bdf8" />
          </div>
          <div className="daemon-meta tabular">
            <span>
              {daemonStatus.unload_webview_on_close
                ? "WebView unloads on close"
                : "Window stays resident"}
            </span>
            <span>{daemonStatus.dht_nodes} DHT</span>
          </div>
        </div>
      </div>
    </aside>
  );
}
