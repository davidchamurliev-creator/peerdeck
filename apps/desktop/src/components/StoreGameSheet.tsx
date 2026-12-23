import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Download,
  Globe,
  Pause,
  Play,
  ShieldCheck,
  X
} from "lucide-react";
import * as api from "../api/client";
import type {
  DownloadOptionView,
  DownloadView,
  InstalledGameView,
  StoreGameGroupView
} from "../types/opendepot";
import { formatBytes, formatDateOnly, getCoverGradient } from "../utils/format";
import type { NavigationHandlers } from "./HomeView";
import { SafeImage } from "./SafeImage";

interface StoreGameSheetProps {
  group: StoreGameGroupView | null;
  navActive: boolean;
  downloads: DownloadView[];
  installedGames: InstalledGameView[];
  onRegisterModalNav?: (handlers: NavigationHandlers | null) => void;
  onClose: () => void;
  onLaunchInstalled: (sourceId: string, gameId: string) => Promise<void>;
  onJumpToHomeGame?: (sourceId: string, gameId: string) => void;
  onInstallPeerdeck: (
    option: DownloadOptionView,
    group: StoreGameGroupView
  ) => Promise<void> | void;
  onInstallExternal: (
    downloadKey: string,
    uriIndex: number,
    option: DownloadOptionView | null,
    group: StoreGameGroupView
  ) => Promise<void> | void;
  onPauseDownload: (downloadId: string) => Promise<void>;
  onResumeDownload: (downloadId: string) => Promise<void>;
  onOpenTrustDetail?: (sourceId: string, gameId: string) => void;
  onGroupHydrated?: (updated: StoreGameGroupView) => void;
}

function protocolLabel(protocol: DownloadOptionView["protocol"]): string {
  switch (protocol) {
    case "peerdeck_swarm":
      return "Verified Swarm";
    case "magnet":
      return "Magnet";
    case "http":
      return "Direct";
  }
}

export function StoreGameSheet({
  group,
  navActive,
  downloads,
  installedGames,
  onRegisterModalNav,
  onClose,
  onLaunchInstalled,
  onJumpToHomeGame,
  onInstallPeerdeck,
  onInstallExternal,
  onPauseDownload,
  onResumeDownload,
  onOpenTrustDetail,
  onGroupHydrated
}: StoreGameSheetProps) {
  const [options, setOptions] = useState<DownloadOptionView[]>([]);
  const [loadingOptions, setLoadingOptions] = useState(false);
  const [optionsError, setOptionsError] = useState<string | null>(null);
  const [focusedRow, setFocusedRow] = useState<number>(-1);
  const [installingOptionId, setInstallingOptionId] = useState<string | null>(null);
  const [hydratedPatch, setHydratedPatch] = useState<{
    normalized_title: string;
    cover_url: string | null;
    hero_url: string | null;
    summary: string | null;
    genres: string[];
  } | null>(null);

  const rowRefs = useRef<Array<HTMLDivElement | null>>([]);
  const requestIdRef = useRef(0);
  const installingRef = useRef(false);

  useEffect(() => {
    installingRef.current = false;
    setInstallingOptionId(null);
    if (!group) {
      setOptions([]);
      setLoadingOptions(false);
      setOptionsError(null);
      setFocusedRow(-1);
      setHydratedPatch(null);
      return;
    }

    const reqId = requestIdRef.current + 1;
    requestIdRef.current = reqId;
    setLoadingOptions(true);
    setOptionsError(null);
    setFocusedRow(-1);
    setHydratedPatch(null);

    api
      .getStoreGameOptions(group.normalized_title)
      .then((loaded) => {
        if (requestIdRef.current !== reqId) {
          return;
        }
        setOptions(loaded);
      })
      .catch((error) => {
        if (requestIdRef.current !== reqId) {
          return;
        }
        setOptions([]);
        setOptionsError(
          error instanceof Error ? error.message : "Failed to load download options."
        );
      })
      .finally(() => {
        if (requestIdRef.current === reqId) {
          setLoadingOptions(false);
        }
      });

    if (!group.cover_url || !group.hero_url) {
      api
        .hydrateStoreMetadata([group.normalized_title])
        .then((results) => {
          if (requestIdRef.current !== reqId || results.length === 0) {
            return;
          }
          const match = results[0];
          setHydratedPatch({
            normalized_title: group.normalized_title,
            cover_url: match.cover_url,
            hero_url: match.hero_url,
            summary: match.summary,
            genres: match.genres
          });
          onGroupHydrated?.({
            ...group,
            cover_url: match.cover_url ?? group.cover_url,
            hero_url: match.hero_url ?? group.hero_url,
            summary: match.summary ?? group.summary,
            genres: match.genres.length > 0 ? match.genres : group.genres,
            steam_app_id: match.steam_app_id ?? group.steam_app_id
          });
        })
        .catch(() => {});
    }
  }, [group?.normalized_title]);

  const effectiveGroup = useMemo(() => {
    if (!group) {
      return null;
    }
    if (hydratedPatch && hydratedPatch.normalized_title === group.normalized_title) {
      return {
        ...group,
        cover_url: hydratedPatch.cover_url ?? group.cover_url,
        hero_url: hydratedPatch.hero_url ?? group.hero_url,
        summary: hydratedPatch.summary ?? group.summary,
        genres: hydratedPatch.genres.length > 0 ? hydratedPatch.genres : group.genres
      };
    }
    return group;
  }, [group, hydratedPatch]);

  const installedMatch = useMemo(() => {
    if (!effectiveGroup) {
      return null;
    }
    if (effectiveGroup.primary_game_id) {
      const direct = installedGames.find(
        (item) =>
          item.source_id === effectiveGroup.primary_source_id &&
          item.game_id === effectiveGroup.primary_game_id
      );
      if (direct) {
        return direct;
      }
    }
    for (const opt of options) {
      if (opt.game_id) {
        const byOpt = installedGames.find(
          (item) => item.source_id === opt.source_id && item.game_id === opt.game_id
        );
        if (byOpt) {
          return byOpt;
        }
      }
    }
    const normTitle = effectiveGroup.title.trim().toLowerCase();
    return (
      installedGames.find((item) => item.title.trim().toLowerCase() === normTitle) ??
      null
    );
  }, [effectiveGroup, installedGames, options]);

  const activeDownload = useMemo(() => {
    if (!effectiveGroup) {
      return undefined;
    }
    const isActive = (dl: DownloadView) =>
      dl.state === "downloading" ||
      dl.state === "queued" ||
      dl.state === "verifying" ||
      dl.state === "paused";

    if (effectiveGroup.primary_game_id) {
      const byPrimary = downloads.find(
        (dl) =>
          isActive(dl) &&
          dl.source_id === effectiveGroup.primary_source_id &&
          dl.game_id === effectiveGroup.primary_game_id
      );
      if (byPrimary) {
        return byPrimary;
      }
    }

    for (const opt of options) {
      const byOpt = downloads.find(
        (dl) =>
          isActive(dl) &&
          dl.source_id === opt.source_id &&
          ((opt.game_id && dl.game_id === opt.game_id) ||
            dl.game_id === opt.option_id)
      );
      if (byOpt) {
        return byOpt;
      }
    }

    const lowerTitle = effectiveGroup.title.trim().toLowerCase();
    return downloads.find(
      (dl) => isActive(dl) && dl.title.trim().toLowerCase() === lowerTitle
    );
  }, [effectiveGroup, downloads, options]);

  const primaryOption = options[0] ?? null;

  const verifiedOption = useMemo(
    () =>
      options.find(
        (opt) => opt.trust_status === "verified" && opt.game_id !== null
      ) ?? null,
    [options]
  );

  const triggerOptionInstall = useCallback(
    async (option: DownloadOptionView) => {
      if (!effectiveGroup || installingRef.current) {
        return;
      }
      installingRef.current = true;
      setInstallingOptionId(option.option_id);
      try {
        if (option.trust_status === "verified" && option.game_id) {
          await onInstallPeerdeck(option, effectiveGroup);
          return;
        }
        if (option.download_key) {
          await onInstallExternal(
            option.download_key,
            option.uri_index,
            option,
            effectiveGroup
          );
        }
      } finally {
        installingRef.current = false;
        setInstallingOptionId(null);
      }
    },
    [effectiveGroup, onInstallPeerdeck, onInstallExternal]
  );

  const handlePrimaryCta = useCallback(async () => {
    if (!effectiveGroup) {
      return;
    }
    if (installedMatch) {
      await onLaunchInstalled(installedMatch.source_id, installedMatch.game_id).catch(
        () => {}
      );
      return;
    }
    if (activeDownload) {
      if (activeDownload.state === "paused") {
        await onResumeDownload(activeDownload.download_id).catch(() => {});
      } else {
        await onPauseDownload(activeDownload.download_id).catch(() => {});
      }
      return;
    }
    if (primaryOption) {
      await triggerOptionInstall(primaryOption);
      return;
    }
    if (installingRef.current) {
      return;
    }
    if (effectiveGroup.primary_download_key) {
      installingRef.current = true;
      setInstallingOptionId("__primary__");
      try {
        await onInstallExternal(
          effectiveGroup.primary_download_key,
          0,
          null,
          effectiveGroup
        );
      } finally {
        installingRef.current = false;
        setInstallingOptionId(null);
      }
      return;
    }
    if (
      effectiveGroup.best_trust_status === "verified" &&
      effectiveGroup.primary_source_id &&
      effectiveGroup.primary_game_id
    ) {
      installingRef.current = true;
      setInstallingOptionId("__primary__");
      try {
        await onInstallPeerdeck(
          {
            option_id: `${effectiveGroup.primary_source_id}:${effectiveGroup.primary_game_id}`,
            source_id: effectiveGroup.primary_source_id,
            source_name: effectiveGroup.primary_source_name,
            game_id: effectiveGroup.primary_game_id,
            download_key: null,
            raw_title: effectiveGroup.title,
            trust_status: "verified",
            protocol: "peerdeck_swarm",
            uri: null,
            uri_index: 0,
            file_size_text: formatBytes(effectiveGroup.best_size_bytes),
            file_size_bytes: effectiveGroup.best_size_bytes,
            upload_date: effectiveGroup.latest_upload_date
          },
          effectiveGroup
        );
      } finally {
        installingRef.current = false;
        setInstallingOptionId(null);
      }
    }
  }, [
    effectiveGroup,
    installedMatch,
    activeDownload,
    primaryOption,
    triggerOptionInstall,
    onLaunchInstalled,
    onResumeDownload,
    onPauseDownload,
    onInstallExternal,
    onInstallPeerdeck
  ]);

  useEffect(() => {
    if (focusedRow >= options.length) {
      setFocusedRow(options.length > 0 ? options.length - 1 : -1);
    }
  }, [focusedRow, options.length]);

  useEffect(() => {
    if (!navActive || focusedRow < 0) {
      return;
    }
    const node = rowRefs.current[focusedRow];
    if (node) {
      node.scrollIntoView({ behavior: "smooth", block: "nearest" });
    }
  }, [navActive, focusedRow]);

  const navActionsRef = useRef<NavigationHandlers>({});
  navActionsRef.current = {
    onUp: () => {
      setFocusedRow((prev) => Math.max(-1, prev - 1));
    },
    onDown: () => {
      setFocusedRow((prev) =>
        Math.min(Math.max(-1, options.length - 1), prev + 1)
      );
    },
    onConfirm: () => {
      if (focusedRow === -1) {
        handlePrimaryCta().catch(() => {});
      } else {
        const target = options[focusedRow];
        if (target) {
          triggerOptionInstall(target).catch(() => {});
        }
      }
    },
    onBack: onClose
  };

  useEffect(() => {
    if (!navActive || !effectiveGroup) {
      return;
    }
    onRegisterModalNav?.({
      onUp: () => navActionsRef.current.onUp?.(),
      onDown: () => navActionsRef.current.onDown?.(),
      onConfirm: () => navActionsRef.current.onConfirm?.(),
      onBack: () => navActionsRef.current.onBack?.()
    });
    return () => {
      onRegisterModalNav?.(null);
    };
  }, [navActive, effectiveGroup, onRegisterModalNav]);

  useEffect(() => {
    if (!navActive || !effectiveGroup) {
      return;
    }
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented) {
        return;
      }
      if (event.key === "ArrowUp") {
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
  }, [navActive, effectiveGroup]);

  if (!effectiveGroup) {
    return null;
  }

  const heroArt = effectiveGroup.hero_url || effectiveGroup.cover_url || null;
  const gradient = getCoverGradient(effectiveGroup.title);
  const isVerified = effectiveGroup.best_trust_status === "verified";
  const isInstalling = installingOptionId !== null;
  const canInstallPrimary =
    Boolean(primaryOption) ||
    Boolean(effectiveGroup.primary_download_key) ||
    (isVerified && Boolean(effectiveGroup.primary_game_id));

  return (
    <div className="ps-modal-backdrop" onClick={onClose}>
      <div
        className="ps-modal ps-store-sheet"
        onClick={(event) => event.stopPropagation()}
        role="dialog"
        aria-modal="true"
        aria-label={`${effectiveGroup.title} download options`}
      >
        <div
          className="ps-store-sheet-hero"
          style={{ background: gradient.heroBackground }}
        >
          <SafeImage
            src={heroArt}
            alt=""
            className="ps-store-sheet-hero-art"
          />
          <div className="ps-store-sheet-hero-scrim" aria-hidden="true" />
          <button
            type="button"
            className="ps-icon-btn ps-store-sheet-close"
            onClick={onClose}
            aria-label="Close game sheet"
          >
            <X size={17} />
          </button>

          <div className="ps-store-sheet-hero-content">
            <h2 className="ps-store-sheet-title">{effectiveGroup.title}</h2>

            <div className="ps-store-sheet-meta">
              <span className="ps-store-sheet-trust">
                {isVerified ? (
                  <ShieldCheck size={14} strokeWidth={1.8} />
                ) : (
                  <Globe size={14} strokeWidth={1.8} />
                )}
                <span>{isVerified ? "Verified Peerdeck" : "External Source"}</span>
              </span>
              {effectiveGroup.genres.length > 0 && (
                <span>{effectiveGroup.genres.slice(0, 3).join(", ")}</span>
              )}
              {effectiveGroup.best_size_bytes > 0 && (
                <span>{formatBytes(effectiveGroup.best_size_bytes)}</span>
              )}
            </div>

            {effectiveGroup.summary && (
              <p className="ps-store-sheet-summary">{effectiveGroup.summary}</p>
            )}

            <div className="ps-store-sheet-actions">
              {installedMatch ? (
                <>
                  <button
                    type="button"
                    className={`ps-cta-primary ${navActive && focusedRow === -1 ? "focused" : ""}`}
                    onMouseEnter={() => setFocusedRow(-1)}
                    onClick={handlePrimaryCta}
                  >
                    <Play size={16} />
                    <span>Play</span>
                  </button>
                  {onJumpToHomeGame && (
                    <button
                      type="button"
                      className="ps-btn ps-btn-ghost"
                      onClick={() => {
                        onClose();
                        onJumpToHomeGame(
                          installedMatch.source_id,
                          installedMatch.game_id
                        );
                      }}
                    >
                      <span>View on Home</span>
                    </button>
                  )}
                </>
              ) : activeDownload ? (
                <button
                  type="button"
                  className={`ps-cta-progress ${navActive && focusedRow === -1 ? "focused" : ""}`}
                  onMouseEnter={() => setFocusedRow(-1)}
                  onClick={handlePrimaryCta}
                >
                  <span
                    className="ps-cta-progress-fill"
                    style={{
                      width: `${Math.min(100, Math.max(4, activeDownload.progress_percent))}%`
                    }}
                  />
                  <span className="ps-cta-progress-content">
                    {activeDownload.state === "paused" ? (
                      <Play size={16} />
                    ) : (
                      <Pause size={16} />
                    )}
                    <span>
                      {activeDownload.state === "paused"
                        ? `Paused ${Math.round(activeDownload.progress_percent)}%`
                        : `Downloading ${Math.round(activeDownload.progress_percent)}%`}
                    </span>
                  </span>
                </button>
              ) : (
                <button
                  type="button"
                  className={`ps-cta-primary ${navActive && focusedRow === -1 ? "focused" : ""}`}
                  disabled={!canInstallPrimary || isInstalling}
                  onMouseEnter={() => setFocusedRow(-1)}
                  onClick={() => {
                    handlePrimaryCta().catch(() => {});
                  }}
                >
                  <Download size={16} />
                  <span>{isInstalling ? "Installing..." : "Install"}</span>
                </button>
              )}

              {verifiedOption && verifiedOption.game_id && onOpenTrustDetail && (
                <button
                  type="button"
                  className="ps-btn ps-btn-ghost"
                  onClick={() =>
                    onOpenTrustDetail(
                      verifiedOption.source_id,
                      verifiedOption.game_id!
                    )
                  }
                >
                  <ShieldCheck size={15} />
                  <span>Trust details</span>
                </button>
              )}
            </div>
          </div>
        </div>

        <div className="ps-modal-body ps-store-sheet-body">
          <div className="ps-store-options-head">
            <h3 className="ps-store-options-heading">Download Options</h3>
            <span className="ps-store-options-count">
              {loadingOptions
                ? "Loading..."
                : `${options.length} ${options.length === 1 ? "source" : "sources"}`}
            </span>
          </div>

          {loadingOptions ? (
            <div className="ps-store-options-empty">Loading download options...</div>
          ) : optionsError ? (
            <div className="ps-alert-danger">{optionsError}</div>
          ) : options.length === 0 ? (
            <div className="ps-store-options-empty">
              No download options available for this title.
            </div>
          ) : (
            <div className="ps-store-options-list" role="list">
              {options.map((opt, idx) => {
                const isRowFocused = navActive && focusedRow === idx;
                const sizeDisplay =
                  opt.file_size_text.trim() ||
                  (opt.file_size_bytes > 0 ? formatBytes(opt.file_size_bytes) : "");
                const dateDisplay = opt.upload_date
                  ? formatDateOnly(opt.upload_date)
                  : "";
                const canInstallRow =
                  (opt.trust_status === "verified" && Boolean(opt.game_id)) ||
                  Boolean(opt.download_key);

                return (
                  <div
                    key={opt.option_id}
                    ref={(el) => {
                      rowRefs.current[idx] = el;
                    }}
                    role="listitem"
                    className={`ps-store-option-row ${isRowFocused ? "focused" : ""}`}
                    onMouseEnter={() => setFocusedRow(idx)}
                  >
                    <div className="ps-store-option-main">
                      <div className="ps-store-option-title">{opt.raw_title}</div>
                      <div className="ps-store-option-meta">
                        <span>{opt.source_name}</span>
                        {sizeDisplay && <span>{sizeDisplay}</span>}
                        {dateDisplay && <span>{dateDisplay}</span>}
                        <span className="ps-store-protocol-tag">
                          {protocolLabel(opt.protocol)}
                        </span>
                      </div>
                    </div>

                    <button
                      type="button"
                      className={`ps-btn ps-btn-sm ${isRowFocused ? "ps-btn-primary" : ""}`}
                      disabled={!canInstallRow || isInstalling}
                      onClick={() => {
                        triggerOptionInstall(opt).catch(() => {});
                      }}
                    >
                      <Download size={13} />
                      <span>
                        {installingOptionId === opt.option_id
                          ? "Installing..."
                          : "Install"}
                      </span>
                    </button>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
