import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  ArrowUpCircle,
  Bookmark,
  Check,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ChevronUp,
  Clock,
  Copy,
  Cpu,
  Download,
  Film,
  FolderOpen,
  FolderTree,
  Gamepad2,
  Globe,
  HardDrive,
  Loader2,
  Minus,
  MonitorCheck,
  Pause,
  Play,
  ShieldCheck,
  SlidersHorizontal,
  Sparkles,
  X
} from "lucide-react";
import * as api from "../api/client";
import type {
  DiskSpaceCheckView,
  DownloadOptionView,
  DownloadView,
  GameCompletionTimeView,
  GameUpdateNoticeView,
  HardwareCompatibilityView,
  HydratedMetadataView,
  InstalledGameView,
  LibraryFolderView,
  MagnetHealthView,
  SourceReputationView,
  StoreGameGroupView,
  TorrentFileEntry
} from "../types/opendepot";
import {
  extractReleaseTags,
  formatBytes,
  formatCountLabel,
  formatDateOnly,
  formatReviewCount,
  getCoverGradient
} from "../utils/format";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import {
  classifyReleaseDelivery,
  classifyTorrentFilesDelivery,
  rankStoreReleases,
  type ReleaseDeliveryKind
} from "../utils/releaseRanker";
import type { LocalOverlayHandlers, NavigationHandlers } from "./HomeView";
import { SafeImage } from "./SafeImage";

interface StoreGameSheetProps {
  group: StoreGameGroupView | null;
  navActive: boolean;
  downloads: DownloadView[];
  installedGames: InstalledGameView[];
  libraryFolders?: LibraryFolderView[];
  smartRepackFilter?: boolean;
  preferredRepackLanguages?: string[];
  isWishlisted?: boolean;
  updateNotice?: GameUpdateNoticeView | null;
  lang?: ResolvedUiLanguage;
  onRegisterModalNav?: (handlers: NavigationHandlers | null) => void;
  onRegisterLocalOverlay?: (handlers: LocalOverlayHandlers | null) => void;
  onClose: () => void;
  onToggleWishlist?: (group: StoreGameGroupView) => Promise<void> | void;
  onStartGameUpdate?: (
    notice: GameUpdateNoticeView,
    preferredOption?: DownloadOptionView | null
  ) => Promise<void> | void;
  onLaunchInstalled: (sourceId: string, gameId: string) => Promise<void>;
  onJumpToHomeGame?: (sourceId: string, gameId: string) => void;
  onInstallPeerdeck: (
    option: DownloadOptionView,
    group: StoreGameGroupView,
    targetFolderId?: string | null
  ) => Promise<void> | void;
  onInstallExternal: (
    downloadKey: string,
    uriIndex: number,
    option: DownloadOptionView | null,
    group: StoreGameGroupView,
    onlyFiles?: number[] | null,
    targetFolderId?: string | null
  ) => Promise<void> | void;
  onPauseDownload: (downloadId: string) => Promise<void>;
  onResumeDownload: (downloadId: string) => Promise<void>;
  onOpenTrustDetail?: (sourceId: string, gameId: string) => void;
  onGroupHydrated?: (updated: StoreGameGroupView) => void;
  onNotify?: (tone: "info" | "success" | "error", message: string) => void;
}

function resolveHttpsTrailerUrl(raw: string | null | undefined): string | null {
  if (!raw) {
    return null;
  }
  const trimmed = raw.trim();
  if (!trimmed) {
    return null;
  }
  try {
    const parsed = new URL(trimmed);
    return parsed.protocol === "https:" ? parsed.toString() : null;
  } catch {
    return null;
  }
}

export function StoreGameSheet({
  group,
  navActive,
  downloads,
  installedGames,
  libraryFolders = [],
  smartRepackFilter = true,
  preferredRepackLanguages,
  isWishlisted = false,
  updateNotice = null,
  lang = "en",
  onRegisterModalNav,
  onRegisterLocalOverlay,
  onClose,
  onToggleWishlist,
  onStartGameUpdate,
  onLaunchInstalled,
  onJumpToHomeGame,
  onInstallPeerdeck,
  onInstallExternal,
  onPauseDownload,
  onResumeDownload,
  onOpenTrustDetail,
  onGroupHydrated,
  onNotify
}: StoreGameSheetProps) {
  const t = createTranslator(lang);
  const [options, setOptions] = useState<DownloadOptionView[]>([]);
  const [loadingOptions, setLoadingOptions] = useState(false);
  const [optionsError, setOptionsError] = useState<string | null>(null);
  const [focusedRow, setFocusedRow] = useState<number>(-1);
  const [installingOptionId, setInstallingOptionId] = useState<string | null>(null);
  const [updatingNow, setUpdatingNow] = useState(false);
  const [copiedMagnetOptionId, setCopiedMagnetOptionId] = useState<string | null>(null);
  const [hydratedPatch, setHydratedPatch] = useState<{
    normalized_title: string;
    cover_url: string | null;
    hero_url: string | null;
    summary: string | null;
    genres: string[];
  } | null>(null);
  const [richDetails, setRichDetails] = useState<HydratedMetadataView | null>(null);
  const [compat, setCompat] = useState<HardwareCompatibilityView | null>(null);
  const [compatExpanded, setCompatExpanded] = useState(true);
  const [completionTime, setCompletionTime] = useState<GameCompletionTimeView | null>(
    null
  );
  const [lightboxIdx, setLightboxIdx] = useState<number | null>(null);
  const [trailerOpen, setTrailerOpen] = useState(false);
  const [trailerError, setTrailerError] = useState(false);
  const [reqsExpanded, setReqsExpanded] = useState(false);
  const [healthByUri, setHealthByUri] = useState<Record<string, MagnetHealthView>>({});
  const [reputationBySource, setReputationBySource] = useState<
    Record<string, SourceReputationView>
  >({});
  const [expandedFilesOptionId, setExpandedFilesOptionId] = useState<string | null>(null);
  const [filesByOptionId, setFilesByOptionId] = useState<
    Record<string, TorrentFileEntry[]>
  >({});
  const [loadingFilesOptionId, setLoadingFilesOptionId] = useState<string | null>(null);
  const [filesErrorByOptionId, setFilesErrorByOptionId] = useState<
    Record<string, string>
  >({});
  const [selectedFileIndicesByOption, setSelectedFileIndicesByOption] = useState<
    Record<string, number[]>
  >({});
  const [smartFilterByOption, setSmartFilterByOption] = useState<
    Record<string, boolean>
  >({});
  const [protocolFilter, setProtocolFilter] = useState<
    "all" | DownloadOptionView["protocol"]
  >("all");
  const [diskCheck, setDiskCheck] = useState<DiskSpaceCheckView | null>(null);

  const rowRefs = useRef<Array<HTMLDivElement | null>>([]);
  const trailerVideoRef = useRef<HTMLVideoElement | null>(null);
  const requestIdRef = useRef(0);
  const installingRef = useRef(false);

  const blurActiveElement = useCallback(() => {
    const active = document.activeElement as HTMLElement | null;
    if (active && typeof active.blur === "function") {
      active.blur();
    }
  }, []);

  const closeLightbox = useCallback(() => {
    setLightboxIdx(null);
    blurActiveElement();
  }, [blurActiveElement]);

  const closeTrailer = useCallback(() => {
    if (trailerVideoRef.current) {
      trailerVideoRef.current.pause();
    }
    setTrailerOpen(false);
    blurActiveElement();
  }, [blurActiveElement]);

  useEffect(() => {
    if (!trailerOpen && trailerVideoRef.current) {
      trailerVideoRef.current.pause();
    }
  }, [trailerOpen]);

  useEffect(() => {
    return () => {
      if (trailerVideoRef.current) {
        trailerVideoRef.current.pause();
      }
    };
  }, []);

  useEffect(() => {
    installingRef.current = false;
    setInstallingOptionId(null);
    setUpdatingNow(false);
    setLightboxIdx(null);
    if (trailerVideoRef.current) {
      trailerVideoRef.current.pause();
    }
    setTrailerOpen(false);
    setTrailerError(false);
    setReqsExpanded(false);
    setCompat(null);
    setCompatExpanded(true);
    setCompletionTime(null);
    setHealthByUri({});
    setExpandedFilesOptionId(null);
    setFilesByOptionId({});
    setLoadingFilesOptionId(null);
    setFilesErrorByOptionId({});
    setSelectedFileIndicesByOption({});
    setSmartFilterByOption({});
    setProtocolFilter("all");
    setDiskCheck(null);
    if (!group) {
      setOptions([]);
      setLoadingOptions(false);
      setOptionsError(null);
      setFocusedRow(-1);
      setHydratedPatch(null);
      setRichDetails(null);
      return;
    }

    const reqId = requestIdRef.current + 1;
    requestIdRef.current = reqId;
    setLoadingOptions(true);
    setOptionsError(null);
    setFocusedRow(-1);
    setHydratedPatch(null);
    setRichDetails(null);

    api
      .getSourceReputationReport()
      .then((reports) => {
        if (requestIdRef.current !== reqId) {
          return;
        }
        const nextRep: Record<string, SourceReputationView> = {};
        for (const item of reports) {
          nextRep[item.source_id] = item;
        }
        setReputationBySource(nextRep);
      })
      .catch(() => {});

    api
      .getStoreGameOptions(group.normalized_title)
      .then((loaded) => {
        if (requestIdRef.current !== reqId) {
          return;
        }
        setOptions(loaded);
        const magnetUris = loaded
          .filter((opt) => opt.protocol === "magnet" && Boolean(opt.uri))
          .map((opt) => opt.uri as string);
        if (magnetUris.length > 0) {
          api
            .probeMagnetHealth(magnetUris)
            .then((results) => {
              if (requestIdRef.current !== reqId) {
                return;
              }
              const nextMap: Record<string, MagnetHealthView> = {};
              for (const item of results) {
                nextMap[item.uri] = item;
              }
              setHealthByUri(nextMap);
            })
            .catch(() => {});
        }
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

    const requiredBytes = group.best_size_bytes > 0 ? group.best_size_bytes : null;

    const loadIntelligence = (
      titleForHltb: string,
      steamAppId: number | null,
      minReqs: string | null,
      recReqs: string | null
    ) => {
      api
        .evaluateGameRequirements(minReqs, recReqs, requiredBytes)
        .then((result) => {
          if (requestIdRef.current === reqId) {
            setCompat(result);
          }
        })
        .catch(() => {});

      api
        .getGameCompletionTime(titleForHltb, steamAppId)
        .then((result) => {
          if (requestIdRef.current === reqId) {
            setCompletionTime(result);
          }
        })
        .catch(() => {});
    };

    api
      .getStoreGameRichDetails(group.normalized_title)
      .then((details) => {
        if (requestIdRef.current !== reqId) {
          return;
        }
        if (!details) {
          loadIntelligence(group.title, group.steam_app_id, null, null);
          return;
        }
        setRichDetails(details);
        setHydratedPatch({
          normalized_title: group.normalized_title,
          cover_url: details.cover_url,
          hero_url: details.hero_url,
          summary: details.summary,
          genres: details.genres
        });
        onGroupHydrated?.({
          ...group,
          cover_url: details.cover_url ?? group.cover_url,
          hero_url: details.hero_url ?? group.hero_url,
          summary: details.summary ?? group.summary,
          genres: details.genres.length > 0 ? details.genres : group.genres,
          steam_app_id: details.steam_app_id ?? group.steam_app_id
        });
        loadIntelligence(
          details.resolved_title || group.title,
          details.steam_app_id ?? group.steam_app_id,
          details.min_requirements ?? null,
          details.rec_requirements ?? null
        );
      })
      .catch(() => {
        if (requestIdRef.current !== reqId) {
          return;
        }
        loadIntelligence(group.title, group.steam_app_id, null, null);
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
      });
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
      dl.state === "installing" ||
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

  const releaseRank = useMemo(
    () => rankStoreReleases(options, healthByUri, reputationBySource, lang),
    [options, healthByUri, reputationBySource, lang]
  );

  const rankedOptions = releaseRank.ranked;
  const recommendedOption = releaseRank.recommended;
  const primaryOption = recommendedOption ?? rankedOptions[0] ?? null;

  const defaultFolder = useMemo(
    () => libraryFolders.find((f) => f.is_default) ?? libraryFolders[0] ?? null,
    [libraryFolders]
  );

  const recommendedDelivery = useMemo(
    () => (recommendedOption ? classifyReleaseDelivery(recommendedOption) : null),
    [recommendedOption]
  );

  useEffect(() => {
    if (
      installedMatch ||
      activeDownload ||
      !recommendedOption ||
      recommendedOption.file_size_bytes <= 0 ||
      !defaultFolder?.path
    ) {
      setDiskCheck(null);
      return;
    }
    let active = true;
    api
      .checkInstallDiskSpace(
        defaultFolder.path,
        recommendedOption.file_size_bytes,
        recommendedDelivery !== "instant"
      )
      .then((res) => {
        if (active) {
          setDiskCheck(res);
        }
      })
      .catch(() => {
        if (active) {
          setDiskCheck(null);
        }
      });
    return () => {
      active = false;
    };
  }, [
    installedMatch,
    activeDownload,
    recommendedOption?.option_id,
    recommendedOption?.file_size_bytes,
    recommendedDelivery,
    defaultFolder?.path
  ]);

  const protocolCounts = useMemo(() => {
    let swarm = 0;
    let magnet = 0;
    let http = 0;
    for (const opt of rankedOptions) {
      if (opt.protocol === "peerdeck_swarm") {
        swarm += 1;
      } else if (opt.protocol === "magnet") {
        magnet += 1;
      } else if (opt.protocol === "http") {
        http += 1;
      }
    }
    const distinctCount = [swarm, magnet, http].filter((count) => count > 0).length;
    return { swarm, magnet, http, distinctCount };
  }, [rankedOptions]);

  const showProtocolFilter =
    rankedOptions.length >= 3 && protocolCounts.distinctCount > 1;

  const visibleOptions = useMemo(() => {
    if (!showProtocolFilter || protocolFilter === "all") {
      return rankedOptions;
    }
    return rankedOptions.filter((opt) => opt.protocol === protocolFilter);
  }, [rankedOptions, protocolFilter, showProtocolFilter]);

  const verifiedOption = useMemo(
    () =>
      rankedOptions.find(
        (opt) => opt.trust_status === "verified" && opt.game_id !== null
      ) ?? null,
    [rankedOptions]
  );

  const matchingDownloadOptionId = useMemo(() => {
    if (!activeDownload) {
      return null;
    }
    const direct = rankedOptions.find(
      (opt) =>
        opt.source_id === activeDownload.source_id &&
        ((opt.game_id && activeDownload.game_id === opt.game_id) ||
          activeDownload.game_id === opt.option_id)
    );
    if (direct) {
      return direct.option_id;
    }
    return rankedOptions[0]?.option_id ?? null;
  }, [activeDownload, rankedOptions]);

  const triggerOptionInstall = useCallback(
    async (
      option: DownloadOptionView,
      onlyFiles?: number[] | null,
      targetFolderId?: string | null
    ) => {
      if (!effectiveGroup || installingRef.current) {
        return;
      }
      installingRef.current = true;
      setInstallingOptionId(option.option_id);
      try {
        if (option.trust_status === "verified" && option.game_id) {
          await onInstallPeerdeck(option, effectiveGroup, targetFolderId ?? null);
          return;
        }
        if (option.download_key) {
          await onInstallExternal(
            option.download_key,
            option.uri_index,
            option,
            effectiveGroup,
            onlyFiles ?? null,
            targetFolderId ?? null
          );
        }
      } finally {
        installingRef.current = false;
        setInstallingOptionId(null);
      }
    },
    [effectiveGroup, onInstallPeerdeck, onInstallExternal]
  );

  const handleToggleInspectFiles = useCallback(
    async (option: DownloadOptionView) => {
      if (!option.download_key) {
        return;
      }
      if (expandedFilesOptionId === option.option_id) {
        setExpandedFilesOptionId(null);
        return;
      }
      setExpandedFilesOptionId(option.option_id);
      if (filesByOptionId[option.option_id]) {
        return;
      }
      setLoadingFilesOptionId(option.option_id);
      setFilesErrorByOptionId((prev) => {
        const next = { ...prev };
        delete next[option.option_id];
        return next;
      });
      try {
        const entries = await api.inspectExternalTorrentFiles(
          option.download_key,
          option.uri_index,
          preferredRepackLanguages
        );
        setFilesByOptionId((prev) => ({ ...prev, [option.option_id]: entries }));
        const useSmart = smartRepackFilter;
        setSmartFilterByOption((prev) => ({ ...prev, [option.option_id]: useSmart }));
        const initialSelected = entries
          .filter((entry) => (useSmart ? entry.recommended_selected : true))
          .map((entry) => entry.index);
        setSelectedFileIndicesByOption((prev) => ({
          ...prev,
          [option.option_id]: initialSelected
        }));
      } catch (error) {
        setFilesErrorByOptionId((prev) => ({
          ...prev,
          [option.option_id]:
            error instanceof Error
              ? error.message
              : "Unable to inspect torrent file list."
        }));
      } finally {
        setLoadingFilesOptionId((prev) => (prev === option.option_id ? null : prev));
      }
    },
    [
      expandedFilesOptionId,
      filesByOptionId,
      preferredRepackLanguages,
      smartRepackFilter
    ]
  );

  const handleToggleSmartFilter = useCallback(
    (optionId: string) => {
      const entries = filesByOptionId[optionId] ?? [];
      const nextSmart = !(smartFilterByOption[optionId] ?? smartRepackFilter);
      setSmartFilterByOption((prev) => ({ ...prev, [optionId]: nextSmart }));
      const nextIndices = entries
        .filter((entry) => (nextSmart ? entry.recommended_selected : true))
        .map((entry) => entry.index);
      setSelectedFileIndicesByOption((prev) => ({
        ...prev,
        [optionId]: nextIndices
      }));
    },
    [filesByOptionId, smartFilterByOption, smartRepackFilter]
  );

  const handleToggleFileIndex = useCallback((optionId: string, fileIndex: number) => {
    setSelectedFileIndicesByOption((prev) => {
      const current = prev[optionId] ?? [];
      const exists = current.includes(fileIndex);
      const next = exists
        ? current.filter((idx) => idx !== fileIndex)
        : [...current, fileIndex];
      return { ...prev, [optionId]: next };
    });
  }, []);

  const handlePrimaryCta = useCallback(async () => {
    if (!effectiveGroup) {
      return;
    }
    if (activeDownload) {
      if (activeDownload.state === "installing") {
        return;
      }
      if (activeDownload.state === "paused") {
        await onResumeDownload(activeDownload.download_id).catch(() => {});
      } else {
        await onPauseDownload(activeDownload.download_id).catch(() => {});
      }
      return;
    }
    if (installedMatch) {
      await onLaunchInstalled(installedMatch.source_id, installedMatch.game_id).catch(
        () => {}
      );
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
    if (focusedRow >= visibleOptions.length) {
      setFocusedRow(visibleOptions.length > 0 ? visibleOptions.length - 1 : -1);
    }
  }, [focusedRow, visibleOptions.length]);

  useEffect(() => {
    if (!navActive || focusedRow < 0) {
      return;
    }
    const node = rowRefs.current[focusedRow];
    if (node) {
      node.scrollIntoView({ behavior: "smooth", block: "nearest" });
    }
  }, [navActive, focusedRow]);

  const screenshots = useMemo(
    () => (richDetails?.screenshots ?? []).filter(Boolean),
    [richDetails?.screenshots]
  );

  const navActionsRef = useRef<NavigationHandlers>({});
  navActionsRef.current = {
    onLeft: () => {
      if (lightboxIdx !== null) {
        setLightboxIdx((prev) => (prev === null ? null : Math.max(0, prev - 1)));
      }
    },
    onRight: () => {
      if (lightboxIdx !== null) {
        setLightboxIdx((prev) =>
          prev === null ? null : Math.min(screenshots.length - 1, prev + 1)
        );
      }
    },
    onUp: () => {
      if (lightboxIdx !== null || trailerOpen) {
        return;
      }
      setFocusedRow((prev) => Math.max(-1, prev - 1));
    },
    onDown: () => {
      if (lightboxIdx !== null || trailerOpen) {
        return;
      }
      setFocusedRow((prev) =>
        Math.min(Math.max(-1, visibleOptions.length - 1), prev + 1)
      );
    },
    onConfirm: () => {
      if (trailerOpen) {
        closeTrailer();
        return;
      }
      if (lightboxIdx !== null) {
        closeLightbox();
        return;
      }
      if (focusedRow === -1) {
        handlePrimaryCta().catch(() => {});
      } else {
        const target = visibleOptions[focusedRow];
        if (target) {
          if (activeDownload && matchingDownloadOptionId === target.option_id) {
            handlePrimaryCta().catch(() => {});
          } else if (!activeDownload) {
            triggerOptionInstall(target).catch(() => {});
          }
        }
      }
    },
    onBack: () => {
      if (trailerOpen) {
        closeTrailer();
      } else if (lightboxIdx !== null) {
        closeLightbox();
      } else {
        onClose();
      }
    }
  };

  useEffect(() => {
    if (!navActive || !effectiveGroup) {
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
  }, [navActive, effectiveGroup, onRegisterModalNav]);

  useEffect(() => {
    if (!navActive || !effectiveGroup || (lightboxIdx === null && !trailerOpen)) {
      return;
    }
    onRegisterLocalOverlay?.({
      dismiss: () => {
        if (trailerOpen) {
          closeTrailer();
        } else {
          closeLightbox();
        }
      },
      onPrev: () => navActionsRef.current.onLeft?.(),
      onNext: () => navActionsRef.current.onRight?.(),
      onConfirm: () => {
        if (trailerOpen) {
          closeTrailer();
        } else {
          closeLightbox();
        }
      }
    });
    return () => {
      onRegisterLocalOverlay?.(null);
    };
  }, [
    navActive,
    effectiveGroup,
    lightboxIdx,
    trailerOpen,
    onRegisterLocalOverlay,
    closeLightbox,
    closeTrailer
  ]);

  useEffect(() => {
    if (!navActive || !effectiveGroup) {
      return;
    }
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented) {
        return;
      }
      if (trailerOpen) {
        if (event.key === "Escape") {
          event.preventDefault();
          event.stopPropagation();
          closeTrailer();
        }
        return;
      }
      if (lightboxIdx !== null) {
        if (event.key === "Escape") {
          event.preventDefault();
          event.stopPropagation();
          closeLightbox();
        } else if (event.key === "ArrowLeft") {
          event.preventDefault();
          event.stopPropagation();
          navActionsRef.current.onLeft?.();
        } else if (event.key === "ArrowRight") {
          event.preventDefault();
          event.stopPropagation();
          navActionsRef.current.onRight?.();
        } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
          event.preventDefault();
          event.stopPropagation();
        } else if (event.key === "Enter") {
          event.preventDefault();
          event.stopPropagation();
          closeLightbox();
        }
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
    window.addEventListener("keydown", handleKeyDown, true);
    return () => window.removeEventListener("keydown", handleKeyDown, true);
  }, [navActive, effectiveGroup, lightboxIdx, trailerOpen, closeLightbox, closeTrailer]);

  const protocolLabel = (protocol: DownloadOptionView["protocol"]): string => {
    switch (protocol) {
      case "peerdeck_swarm":
        return t("sheet.protocol.swarm");
      case "magnet":
        return t("sheet.protocol.magnet");
      case "http":
        return t("sheet.protocol.http");
    }
  };

  const deliveryLabel = (kind: ReleaseDeliveryKind): string => {
    switch (kind) {
      case "instant":
        return t("delivery.instant");
      case "archive":
        return t("delivery.archive");
      case "installer":
        return t("delivery.installer");
    }
  };

  const inspectDeliveryLabel = (kind: ReleaseDeliveryKind): string => {
    switch (kind) {
      case "instant":
        return t("delivery.inspect.instant");
      case "archive":
        return t("delivery.inspect.archive");
      case "installer":
        return t("delivery.inspect.installer");
    }
  };

  const handleCopyMagnet = async (optionId: string, uri: string) => {
    try {
      await navigator.clipboard.writeText(uri);
      setCopiedMagnetOptionId(optionId);
      onNotify?.("success", t("sheet.magnetCopied"));
      window.setTimeout(() => {
        setCopiedMagnetOptionId((prev) => (prev === optionId ? null : prev));
      }, 1800);
    } catch {
      onNotify?.("error", "Unable to copy magnet link.");
    }
  };

  const handleOpenInstalledFolder = async () => {
    if (!installedMatch) {
      return;
    }
    try {
      await api.openGameFolder(installedMatch.source_id, installedMatch.game_id);
      onNotify?.("info", installedMatch.install_path);
    } catch (error) {
      onNotify?.(
        "error",
        error instanceof Error ? error.message : "Unable to open folder."
      );
    }
  };

  if (!effectiveGroup) {
    return null;
  }

  const formatHoursValue = (hours: number | null | undefined): string | null => {
    if (typeof hours !== "number" || !Number.isFinite(hours) || hours <= 0) {
      return null;
    }
    const rounded = Math.round(hours * 10) / 10;
    const text = Number.isInteger(rounded) ? String(rounded) : rounded.toFixed(1);
    return `${text} ${t("hltb.hoursShort")}`;
  };

  const mainStoryHours = formatHoursValue(completionTime?.main_hours);
  const mainExtraHours = formatHoursValue(completionTime?.main_extra_hours);
  const completionistHours = formatHoursValue(completionTime?.completionist_hours);
  const hasCompletionTime = Boolean(
    mainStoryHours || mainExtraHours || completionistHours
  );

  const compatVerdictLabel = (verdict: HardwareCompatibilityView["verdict"]): string => {
    switch (verdict) {
      case "recommended":
        return t("compat.verdict.recommended");
      case "minimum":
        return t("compat.verdict.minimum");
      case "below":
        return t("compat.verdict.below");
      default:
        return t("compat.verdict.unknown");
    }
  };

  const heroArt = effectiveGroup.hero_url || effectiveGroup.cover_url || null;
  const gradient = getCoverGradient(effectiveGroup.title);
  const isVerified = effectiveGroup.best_trust_status === "verified";
  const isInstalling = installingOptionId !== null;
  const validTrailerUrl = resolveHttpsTrailerUrl(richDetails?.trailer_url);
  const canShowTrailer = Boolean(validTrailerUrl) && !trailerError;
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
        aria-label={effectiveGroup.title}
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
            aria-label={t("common.close")}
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
                <span>
                  {isVerified ? t("sheet.verifiedPeerdeck") : t("sheet.externalSource")}
                </span>
              </span>
              {effectiveGroup.genres.length > 0 && (
                <span>{effectiveGroup.genres.slice(0, 3).join(", ")}</span>
              )}
              {effectiveGroup.best_size_bytes > 0 && (
                <span>{formatBytes(effectiveGroup.best_size_bytes)}</span>
              )}
            </div>

            {(richDetails?.review_score_percent ||
              richDetails?.review_summary ||
              richDetails?.controller_support ||
              richDetails?.protondb_tier ||
              richDetails?.developer ||
              richDetails?.release_date ||
              (richDetails?.metacritic_score !== null &&
                richDetails?.metacritic_score !== undefined)) && (
              <div className="ps-store-sheet-rich-meta">
                {(typeof richDetails.review_score_percent === "number" ||
                  richDetails.review_summary) && (
                  <span className="ps-store-sheet-review">
                    {typeof richDetails.review_score_percent === "number"
                      ? `${richDetails.review_score_percent}% `
                      : ""}
                    {richDetails.review_summary ?? t("sheet.positive")}
                    {typeof richDetails.review_count === "number" &&
                    richDetails.review_count > 0
                      ? `, ${formatReviewCount(richDetails.review_count, lang)} ${t("sheet.reviews")}`
                      : ""}
                  </span>
                )}
                {richDetails.controller_support && (
                  <span className="ps-store-sheet-controller">
                    <Gamepad2 size={13} strokeWidth={1.7} />
                    <span>{richDetails.controller_support}</span>
                  </span>
                )}
                {richDetails.protondb_tier && (
                  <span className="ps-store-sheet-controller">
                    <MonitorCheck size={13} strokeWidth={1.7} />
                    <span>
                      {t("sheet.protondb")} {richDetails.protondb_tier}
                    </span>
                  </span>
                )}
                {richDetails.developer && <span>{richDetails.developer}</span>}
                {richDetails.release_date && (
                  <span>{formatDateOnly(richDetails.release_date, lang)}</span>
                )}
                {typeof richDetails.metacritic_score === "number" &&
                  richDetails.metacritic_score > 0 && (
                    <span>Metacritic {richDetails.metacritic_score}</span>
                  )}
              </div>
            )}

            {effectiveGroup.summary && (
              <p className="ps-store-sheet-summary">{effectiveGroup.summary}</p>
            )}

            <div className="ps-store-sheet-actions">
              {activeDownload ? (
                <button
                  type="button"
                  disabled={activeDownload.state === "installing"}
                  className={`ps-cta-progress ${
                    activeDownload.state === "installing" ? "ps-cta-installing" : ""
                  } ${navActive && focusedRow === -1 ? "focused" : ""}`}
                  onMouseEnter={() => setFocusedRow(-1)}
                  onClick={handlePrimaryCta}
                >
                  <span
                    className={`ps-cta-progress-fill ${
                      activeDownload.state === "installing" ? "ps-progress-installing" : ""
                    }`}
                    style={{
                      width:
                        activeDownload.state === "installing"
                          ? "100%"
                          : `${Math.min(100, Math.max(4, activeDownload.progress_percent))}%`
                    }}
                  />
                  <span className="ps-cta-progress-content">
                    {activeDownload.state === "installing" ? (
                      <Loader2 size={16} className="ps-spin" />
                    ) : activeDownload.state === "paused" ? (
                      <Play size={16} />
                    ) : (
                      <Pause size={16} />
                    )}
                    <span>
                      {activeDownload.state === "installing"
                        ? t("sheet.installing")
                        : activeDownload.state === "paused"
                        ? `${t("home.paused")} ${Math.round(activeDownload.progress_percent)}%`
                        : `${t("home.downloading")} ${Math.round(activeDownload.progress_percent)}%`}
                    </span>
                  </span>
                </button>
              ) : installedMatch ? (
                <>
                  <button
                    type="button"
                    className={`ps-cta-primary ${navActive && focusedRow === -1 ? "focused" : ""}`}
                    onMouseEnter={() => setFocusedRow(-1)}
                    onClick={handlePrimaryCta}
                  >
                    <Play size={16} />
                    <span>{t("home.play")}</span>
                  </button>
                  <button
                    type="button"
                    className="ps-btn ps-btn-ghost"
                    onClick={() => {
                      handleOpenInstalledFolder().catch(() => {});
                    }}
                  >
                    <FolderOpen size={15} />
                    <span>{t("common.openFolder")}</span>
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
                      <span>{t("sheet.viewOnHome")}</span>
                    </button>
                  )}
                </>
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
                  {isInstalling ? (
                    <Loader2 size={16} className="ps-spin" />
                  ) : (
                    <Download size={16} />
                  )}
                  <span>{isInstalling ? t("sheet.installing") : t("sheet.install")}</span>
                </button>
              )}

              {onToggleWishlist && (
                <button
                  type="button"
                  className={`ps-btn ps-btn-ghost ps-btn-wishlist ${isWishlisted ? "active" : ""}`}
                  aria-pressed={isWishlisted}
                  onClick={() => {
                    onToggleWishlist(effectiveGroup);
                  }}
                >
                  <Bookmark
                    size={15}
                    strokeWidth={1.8}
                    fill={isWishlisted ? "currentColor" : "none"}
                  />
                  <span>
                    {isWishlisted ? t("sheet.wishlisted") : t("sheet.wishlist")}
                  </span>
                </button>
              )}

              {canShowTrailer && (
                <button
                  type="button"
                  className={`ps-btn ps-btn-ghost ${trailerOpen ? "ps-btn-trailer-active" : ""}`}
                  aria-expanded={trailerOpen}
                  onClick={() => {
                    if (trailerOpen) {
                      closeTrailer();
                    } else {
                      setTrailerOpen(true);
                    }
                  }}
                >
                  <Film size={15} />
                  <span>
                    {trailerOpen ? t("sheet.hideTrailer") : t("sheet.watchTrailer")}
                  </span>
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
                  <span>{t("sheet.trustDetails")}</span>
                </button>
              )}
            </div>
          </div>
        </div>

        <div className="ps-modal-body ps-store-sheet-body">
          {trailerOpen && canShowTrailer && validTrailerUrl && (
            <div className="ps-inline-trailer-card" role="region" aria-label={t("sheet.officialTrailer")}>
              <div className="ps-inline-trailer-head">
                <span className="ps-inline-trailer-label">
                  <Film size={14} strokeWidth={1.8} />
                  <span>{t("sheet.officialTrailer")}</span>
                </span>
                <button
                  type="button"
                  className="ps-btn ps-btn-ghost ps-btn-sm"
                  onClick={closeTrailer}
                >
                  <X size={13} />
                  <span>{t("sheet.hideTrailer")}</span>
                </button>
              </div>
              <div className="ps-inline-trailer-frame">
                <video
                  ref={trailerVideoRef}
                  className="ps-inline-trailer-video"
                  controls
                  playsInline
                  preload="metadata"
                  src={validTrailerUrl}
                  onError={() => {
                    setTrailerError(true);
                    setTrailerOpen(false);
                  }}
                />
              </div>
            </div>
          )}

          {!installedMatch && !activeDownload && recommendedOption && (() => {
            const delivery = recommendedDelivery ?? classifyReleaseDelivery(recommendedOption);
            const diskSufficient =
              diskCheck !== null
                ? (diskCheck.sufficient ?? diskCheck.has_enough_space)
                : true;
            const showDiskGuard = diskCheck !== null && !diskSufficient;
            const headroomBytes =
              diskCheck?.headroom_bytes ??
              diskCheck?.recommended_bytes ??
              diskCheck?.required_bytes ??
              recommendedOption.file_size_bytes;
            const hasExtractionHeadroom =
              diskCheck !== null && headroomBytes > diskCheck.required_bytes;
            const shortfallBytes =
              diskCheck !== null
                ? (diskCheck.shortfall_bytes ??
                    Math.max(0, headroomBytes - diskCheck.free_bytes))
                : 0;
            const suggestedFolderId = diskCheck?.suggested_folder_id ?? null;
            const suggestedFolderLabel = diskCheck?.suggested_folder_label ?? null;
            const suggestedFolderFree = diskCheck?.suggested_folder_free_bytes ?? null;

            return (
              <>
                {showDiskGuard && diskCheck && (
                  <div
                    className="ps-disk-guard-banner"
                    role="alert"
                    aria-label={t("diskGuard.title")}
                  >
                    <div className="ps-disk-guard-main">
                      <div className="ps-disk-guard-kicker">
                        <AlertTriangle size={14} strokeWidth={2} />
                        <span>{t("diskGuard.title")}</span>
                        {defaultFolder?.label && (
                          <span className="ps-disk-guard-drive">
                            {defaultFolder.label}
                          </span>
                        )}
                      </div>
                      <div className="ps-disk-guard-stats">
                        <span>
                          {t("diskGuard.required")}: {formatBytes(headroomBytes)}
                          {hasExtractionHeadroom
                            ? ` (${t("diskGuard.extractionHeadroom")})`
                            : ""}
                        </span>
                        <span>
                          {t("diskGuard.available")}: {formatBytes(diskCheck.free_bytes)}
                        </span>
                        <span className="ps-disk-guard-shortfall">
                          {t("diskGuard.shortfall")}: {formatBytes(shortfallBytes)}
                        </span>
                      </div>
                      {!suggestedFolderId && (
                        <div className="ps-disk-guard-hint">
                          {t("diskGuard.freeEnoughHint")}
                        </div>
                      )}
                    </div>
                    {suggestedFolderId && suggestedFolderLabel && (
                      <button
                        type="button"
                        className="ps-btn ps-btn-primary ps-btn-sm ps-disk-guard-cta"
                        disabled={isInstalling}
                        onClick={() => {
                          triggerOptionInstall(
                            recommendedOption,
                            null,
                            suggestedFolderId
                          ).catch(() => {});
                        }}
                      >
                        {installingOptionId === recommendedOption.option_id ? (
                          <Loader2 size={14} className="ps-spin" />
                        ) : (
                          <HardDrive size={14} strokeWidth={1.9} />
                        )}
                        <span>
                          {t("diskGuard.installOn")} {suggestedFolderLabel}
                          {typeof suggestedFolderFree === "number" &&
                          suggestedFolderFree > 0
                            ? ` (${formatBytes(suggestedFolderFree)})`
                            : ""}
                        </span>
                      </button>
                    )}
                  </div>
                )}

                <div
                  className="ps-smart-pick-banner"
                  role="region"
                  aria-label={t("sheet.recommendedRelease")}
                >
                  <div className="ps-smart-pick-main">
                    <div className="ps-smart-pick-kicker">
                      <Sparkles size={13} strokeWidth={1.8} />
                      <span>{t("sheet.recommendedRelease")}</span>
                      <span className="ps-smart-pick-source">
                        {recommendedOption.source_name}
                      </span>
                      {(recommendedOption.file_size_text.trim() ||
                        recommendedOption.file_size_bytes > 0) && (
                        <span className="ps-smart-pick-size">
                          {recommendedOption.file_size_text.trim() ||
                            formatBytes(recommendedOption.file_size_bytes)}
                        </span>
                      )}
                    </div>
                    <div className="ps-smart-pick-title">
                      {recommendedOption.raw_title}
                    </div>
                    {releaseRank.reason && (
                      <div className="ps-smart-pick-reason">{releaseRank.reason}</div>
                    )}
                  </div>
                  <div className="ps-smart-pick-cta-col">
                    <button
                      type="button"
                      className="ps-btn ps-btn-primary ps-smart-pick-cta"
                      disabled={isInstalling}
                      onClick={() => {
                        triggerOptionInstall(recommendedOption).catch(() => {});
                      }}
                    >
                      {installingOptionId === recommendedOption.option_id ? (
                        <Loader2 size={15} className="ps-spin" />
                      ) : (
                        <Download size={15} strokeWidth={2} />
                      )}
                      <span>
                        {installingOptionId === recommendedOption.option_id
                          ? t("sheet.installing")
                          : t("sheet.smartInstall")}
                      </span>
                    </button>
                    <span className={`ps-delivery-badge ${delivery}`}>
                      {deliveryLabel(delivery)}
                    </span>
                  </div>
                </div>
              </>
            );
          })()}

          {updateNotice && (
            <div className="ps-update-banner" role="status">
              <div className="ps-update-banner-icon" aria-hidden="true">
                <ArrowUpCircle size={18} strokeWidth={1.75} />
              </div>
              <div className="ps-update-banner-main">
                <div className="ps-update-banner-kicker">
                  <span>{t("updates.available")}</span>
                  <span>{updateNotice.latest_source_name}</span>
                  <span>{formatDateOnly(updateNotice.latest_upload_date, lang)}</span>
                </div>
                <div className="ps-update-banner-title">
                  {updateNotice.latest_raw_title}
                </div>
              </div>
              {onStartGameUpdate && (
                <div className="ps-update-banner-actions">
                  <button
                    type="button"
                    className="ps-btn ps-btn-primary ps-btn-sm"
                    disabled={updatingNow}
                    onClick={async () => {
                      if (updatingNow) {
                        return;
                      }
                      const preferredOption =
                        rankedOptions.find(
                          (opt) =>
                            opt.raw_title === updateNotice.latest_raw_title ||
                            opt.source_name === updateNotice.latest_source_name
                        ) ??
                        rankedOptions[0] ??
                        null;
                      setUpdatingNow(true);
                      try {
                        await onStartGameUpdate(updateNotice, preferredOption);
                      } finally {
                        setUpdatingNow(false);
                      }
                    }}
                  >
                    <Download size={14} />
                    <span>
                      {updatingNow ? t("updates.updating") : t("updates.updateNow")}
                    </span>
                  </button>
                </div>
              )}
            </div>
          )}

          {hasCompletionTime && completionTime && (
            <div className="ps-hltb-strip" role="region" aria-label={t("hltb.title")}>
              <div className="ps-hltb-head">
                <div className="ps-hltb-title-wrap">
                  <Clock size={14} strokeWidth={1.8} />
                  <span className="ps-hltb-title">{t("hltb.title")}</span>
                </div>
                <span className="ps-hltb-source">
                  {completionTime.source}
                  {completionTime.sample_count > 0
                    ? `, ${completionTime.sample_count.toLocaleString()} ${t("hltb.samples")}`
                    : ""}
                </span>
              </div>
              <div className="ps-hltb-grid">
                {mainStoryHours && (
                  <div className="ps-hltb-stat">
                    <span className="ps-hltb-label">{t("hltb.mainStory")}</span>
                    <span className="ps-hltb-val">{mainStoryHours}</span>
                  </div>
                )}
                {mainExtraHours && (
                  <div className="ps-hltb-stat">
                    <span className="ps-hltb-label">{t("hltb.mainExtra")}</span>
                    <span className="ps-hltb-val">{mainExtraHours}</span>
                  </div>
                )}
                {completionistHours && (
                  <div className="ps-hltb-stat">
                    <span className="ps-hltb-label">{t("hltb.completionist")}</span>
                    <span className="ps-hltb-val">{completionistHours}</span>
                  </div>
                )}
              </div>
            </div>
          )}

          {compat && (
            <div className="ps-compat-card" role="region" aria-label={t("compat.title")}>
              <div className="ps-compat-head">
                <div className="ps-compat-title-group">
                  <Cpu size={15} strokeWidth={1.8} />
                  <span className="ps-compat-title">{t("compat.title")}</span>
                  <span className={`ps-compat-verdict ${compat.verdict}`}>
                    {compatVerdictLabel(compat.verdict)}
                  </span>
                </div>
                {compat.checks.length > 0 && (
                  <button
                    type="button"
                    className="ps-btn ps-btn-ghost ps-btn-sm"
                    aria-expanded={compatExpanded}
                    onClick={() => setCompatExpanded((prev) => !prev)}
                  >
                    <span>
                      {compatExpanded ? t("compat.hideDetails") : t("compat.showDetails")}
                    </span>
                    {compatExpanded ? <ChevronUp size={13} /> : <ChevronDown size={13} />}
                  </button>
                )}
              </div>

              {compat.summary && (
                <div className="ps-compat-summary">{compat.summary}</div>
              )}

              {compatExpanded && compat.checks.length > 0 && (
                <div className="ps-compat-checks">
                  <div className="ps-compat-row ps-compat-row-head">
                    <span></span>
                    <span>{t("compat.required")}</span>
                    <span>{t("compat.yourPc")}</span>
                  </div>
                  {compat.checks.map((item) => (
                    <div key={item.label} className={`ps-compat-row ${item.status}`}>
                      <span className="ps-compat-label">
                        <span className={`ps-compat-status-icon ${item.status}`} aria-hidden="true">
                          {item.status === "pass" ? (
                            <Check size={12} strokeWidth={2.2} />
                          ) : item.status === "warn" ? (
                            <AlertTriangle size={12} strokeWidth={2} />
                          ) : item.status === "fail" ? (
                            <X size={12} strokeWidth={2.2} />
                          ) : (
                            <Minus size={12} strokeWidth={2} />
                          )}
                        </span>
                        <span>{item.label}</span>
                      </span>
                      <span className="ps-compat-cell">{item.required}</span>
                      <span className="ps-compat-cell ps-compat-yours">{item.yours}</span>
                    </div>
                  ))}
                </div>
              )}
            </div>
          )}

          {screenshots.length > 0 && (
            <div className="ps-store-media-section">
              <div className="ps-store-options-head">
                <h3 className="ps-store-options-heading">
                  {t("sheet.officialScreenshots")}
                </h3>
                <span className="ps-store-options-count">
                  {formatCountLabel(
                    screenshots.length,
                    lang,
                    "capture",
                    "captures",
                    "скриншот",
                    "скриншота",
                    "скриншотов"
                  )}
                </span>
              </div>
              <div className="ps-store-screenshots-rail" role="list">
                {screenshots.map((shotUrl, idx) => (
                  <button
                    key={`${shotUrl}-${idx}`}
                    type="button"
                    role="listitem"
                    className="ps-store-screenshot-thumb"
                    onClick={() => setLightboxIdx(idx)}
                    aria-label={`${t("sheet.screenshot")} ${idx + 1} ${t("sheet.of")} ${screenshots.length}`}
                  >
                    <SafeImage
                      src={shotUrl}
                      alt={`${effectiveGroup.title} ${t("sheet.screenshot")} ${idx + 1}`}
                      className="ps-tile-art"
                    />
                  </button>
                ))}
              </div>
            </div>
          )}

          <div className="ps-store-options-head">
            <h3 className="ps-store-options-heading">{t("sheet.downloadOptions")}</h3>
            <span className="ps-store-options-count">
              {loadingOptions
                ? t("common.loading")
                : formatCountLabel(
                    rankedOptions.length,
                    lang,
                    "source",
                    "sources",
                    "источник",
                    "источника",
                    "источников"
                  )}
            </span>
          </div>

          {loadingOptions ? (
            <div className="ps-store-options-empty">{t("sheet.loadingOptions")}</div>
          ) : optionsError ? (
            <div className="ps-alert-danger">{optionsError}</div>
          ) : rankedOptions.length === 0 ? (
            <div className="ps-store-options-empty">{t("sheet.noOptions")}</div>
          ) : (
            <>
              {showProtocolFilter && (
                <div
                  className="ps-store-protocol-filter"
                  role="tablist"
                  aria-label={t("sheet.downloadOptions")}
                >
                  <button
                    type="button"
                    role="tab"
                    aria-selected={protocolFilter === "all"}
                    className={`ps-store-filter-pill ${protocolFilter === "all" ? "active" : ""}`}
                    onClick={() => {
                      setProtocolFilter("all");
                      setFocusedRow(-1);
                    }}
                  >
                    {t("sheet.filterAll")} ({rankedOptions.length})
                  </button>
                  {protocolCounts.swarm > 0 && (
                    <button
                      type="button"
                      role="tab"
                      aria-selected={protocolFilter === "peerdeck_swarm"}
                      className={`ps-store-filter-pill ${protocolFilter === "peerdeck_swarm" ? "active" : ""}`}
                      onClick={() => {
                        setProtocolFilter("peerdeck_swarm");
                        setFocusedRow(-1);
                      }}
                    >
                      {t("sheet.filterSwarm")} ({protocolCounts.swarm})
                    </button>
                  )}
                  {protocolCounts.magnet > 0 && (
                    <button
                      type="button"
                      role="tab"
                      aria-selected={protocolFilter === "magnet"}
                      className={`ps-store-filter-pill ${protocolFilter === "magnet" ? "active" : ""}`}
                      onClick={() => {
                        setProtocolFilter("magnet");
                        setFocusedRow(-1);
                      }}
                    >
                      {t("sheet.filterMagnet")} ({protocolCounts.magnet})
                    </button>
                  )}
                  {protocolCounts.http > 0 && (
                    <button
                      type="button"
                      role="tab"
                      aria-selected={protocolFilter === "http"}
                      className={`ps-store-filter-pill ${protocolFilter === "http" ? "active" : ""}`}
                      onClick={() => {
                        setProtocolFilter("http");
                        setFocusedRow(-1);
                      }}
                    >
                      {t("sheet.filterDirect")} ({protocolCounts.http})
                    </button>
                  )}
                </div>
              )}

              <div className="ps-store-options-list" role="list">
                {visibleOptions.map((opt, idx) => {
                  const isRowFocused = navActive && focusedRow === idx;
                  const releaseTags = extractReleaseTags(opt.raw_title);
                  const deliveryKind = classifyReleaseDelivery(opt);
                  const sizeDisplay =
                    opt.file_size_text.trim() ||
                    (opt.file_size_bytes > 0 ? formatBytes(opt.file_size_bytes) : "");
                  const dateDisplay = opt.upload_date
                    ? formatDateOnly(opt.upload_date, lang)
                    : "";
                  const canInstallRow =
                    (opt.trust_status === "verified" && Boolean(opt.game_id)) ||
                    Boolean(opt.download_key);
                  const health =
                    opt.protocol === "magnet" && opt.uri
                      ? healthByUri[opt.uri]
                      : undefined;
                  const isMatchingDownload =
                    activeDownload !== undefined &&
                    matchingDownloadOptionId === opt.option_id;
                  const isOtherActiveDownload =
                    activeDownload !== undefined && !isMatchingDownload;
                  const canInspectFiles =
                    opt.protocol === "magnet" &&
                    Boolean(opt.download_key) &&
                    !activeDownload;
                  const canCopyMagnet = opt.protocol === "magnet" && Boolean(opt.uri);
                  const filesExpanded = expandedFilesOptionId === opt.option_id;
                  const fileEntries = filesByOptionId[opt.option_id] ?? [];
                  const loadingFiles = loadingFilesOptionId === opt.option_id;
                  const filesError = filesErrorByOptionId[opt.option_id] ?? null;
                  const inspectedDelivery =
                    fileEntries.length > 0
                      ? classifyTorrentFilesDelivery(fileEntries)
                      : null;
                  const selectedIndices = selectedFileIndicesByOption[opt.option_id] ?? [];
                  const selectedSet = new Set(selectedIndices);
                  const smartOn = smartFilterByOption[opt.option_id] ?? smartRepackFilter;
                  const selectedBytes = fileEntries.reduce(
                    (sum, entry) => sum + (selectedSet.has(entry.index) ? entry.size_bytes : 0),
                    0
                  );
                  const skippedBytes = fileEntries.reduce(
                    (sum, entry) => sum + (!selectedSet.has(entry.index) ? entry.size_bytes : 0),
                    0
                  );

                  return (
                    <div
                      key={opt.option_id}
                      ref={(el) => {
                        rowRefs.current[idx] = el;
                      }}
                      role="listitem"
                      className={`ps-store-option-wrap ${isRowFocused ? "focused" : ""}`}
                      onMouseEnter={() => setFocusedRow(idx)}
                    >
                      <div className="ps-store-option-row">
                        <div className="ps-store-option-main">
                          <div className="ps-store-option-title-row">
                            <span className="ps-store-option-title">{opt.raw_title}</span>
                            <span className={`ps-delivery-badge ${deliveryKind}`}>
                              {deliveryLabel(deliveryKind)}
                            </span>
                            {recommendedOption &&
                              opt.option_id === recommendedOption.option_id && (
                                <span className="ps-store-recommended-tag">
                                  {t("sheet.recommendedBadge")}
                                </span>
                              )}
                          </div>
                          <div className="ps-store-option-meta">
                            <span>{opt.source_name}</span>
                            {sizeDisplay && <span>{sizeDisplay}</span>}
                            {dateDisplay && <span>{dateDisplay}</span>}
                            <span className="ps-store-protocol-tag">
                              {protocolLabel(opt.protocol)}
                            </span>
                            {releaseTags.map((tag) => (
                              <span key={tag} className="ps-store-release-tag">
                                {tag}
                              </span>
                            ))}
                            {health && (
                              <span
                                className={`ps-store-seeds ${health.seeders > 0 ? "live" : "dead"}`}
                              >
                                {formatCountLabel(
                                  health.seeders,
                                  lang,
                                  "seed",
                                  "seeds",
                                  "сид",
                                  "сида",
                                  "сидов"
                                )}
                              </span>
                            )}
                          </div>
                        </div>

                      <div className="ps-store-option-actions">
                        {canInspectFiles && (
                          <button
                            type="button"
                            className={`ps-btn ps-btn-sm ${filesExpanded ? "ps-btn-primary" : ""}`}
                            onClick={() => {
                              handleToggleInspectFiles(opt).catch(() => {});
                            }}
                            title={t("sheet.selectFiles")}
                          >
                            <FolderTree size={13} />
                            <span>{t("sheet.files")}</span>
                          </button>
                        )}

                        {canCopyMagnet && opt.uri && (
                          <button
                            type="button"
                            className="ps-btn ps-btn-sm"
                            onClick={() => {
                              handleCopyMagnet(opt.option_id, opt.uri!).catch(() => {});
                            }}
                            title={t("sheet.copyMagnet")}
                          >
                            {copiedMagnetOptionId === opt.option_id ? (
                              <Check size={13} />
                            ) : (
                              <Copy size={13} />
                            )}
                            <span>
                              {copiedMagnetOptionId === opt.option_id
                                ? t("common.copied")
                                : t("sheet.copyMagnet")}
                            </span>
                          </button>
                        )}

                        {isMatchingDownload && activeDownload ? (
                          <button
                            type="button"
                            className="ps-btn ps-btn-primary ps-btn-sm"
                            disabled={activeDownload.state === "installing"}
                            onClick={() => {
                              if (activeDownload.state === "installing") {
                                return;
                              }
                              if (activeDownload.state === "paused") {
                                onResumeDownload(activeDownload.download_id).catch(
                                  () => {}
                                );
                              } else {
                                onPauseDownload(activeDownload.download_id).catch(
                                  () => {}
                                );
                              }
                            }}
                          >
                            {activeDownload.state === "installing" ? (
                              <Loader2 size={13} className="ps-spin" />
                            ) : activeDownload.state === "paused" ? (
                              <Play size={13} />
                            ) : (
                              <Pause size={13} />
                            )}
                            <span>
                              {activeDownload.state === "installing"
                                ? t("sheet.installing")
                                : activeDownload.state === "paused"
                                ? `${t("home.paused")} ${Math.round(activeDownload.progress_percent)}%`
                                : `${t("home.downloading")} ${Math.round(activeDownload.progress_percent)}%`}
                            </span>
                          </button>
                        ) : isOtherActiveDownload ? (
                          <button
                            type="button"
                            className="ps-btn ps-btn-sm"
                            disabled
                          >
                            <span>{t("sheet.active")}</span>
                          </button>
                        ) : (
                          <button
                            type="button"
                            className={`ps-btn ps-btn-sm ${isRowFocused && !filesExpanded ? "ps-btn-primary" : ""}`}
                            disabled={!canInstallRow || isInstalling}
                            onClick={() => {
                              triggerOptionInstall(opt).catch(() => {});
                            }}
                          >
                            <Download size={13} />
                            <span>
                              {installingOptionId === opt.option_id
                                ? t("sheet.installing")
                                : t("sheet.install")}
                            </span>
                          </button>
                        )}
                      </div>
                    </div>

                    {filesExpanded && (
                      <div className="ps-repack-picker">
                        <div className="ps-repack-picker-head">
                          <div className="ps-repack-picker-title-wrap">
                            <span className="ps-repack-picker-title">
                              {t("sheet.selectFiles")}
                            </span>
                            {!loadingFiles && !filesError && inspectedDelivery && (
                              <span
                                className={`ps-delivery-badge ${inspectedDelivery}`}
                              >
                                {inspectDeliveryLabel(inspectedDelivery)}
                              </span>
                            )}
                          </div>
                          <button
                            type="button"
                            className={`ps-btn ps-btn-sm ${smartOn ? "ps-btn-primary" : ""}`}
                            disabled={loadingFiles || fileEntries.length === 0}
                            onClick={() => handleToggleSmartFilter(opt.option_id)}
                          >
                            <SlidersHorizontal size={13} />
                            <span>{t("sheet.smartFilter")}</span>
                          </button>
                        </div>

                        {loadingFiles ? (
                          <div className="ps-repack-picker-empty">
                            {t("sheet.inspectingFiles")}
                          </div>
                        ) : filesError ? (
                          <div className="ps-alert-danger">{filesError}</div>
                        ) : fileEntries.length === 0 ? (
                          <div className="ps-repack-picker-empty">
                            {t("sheet.noFilesReported")}
                          </div>
                        ) : (
                          <>
                            <div className="ps-repack-file-list">
                              {fileEntries.map((file) => {
                                const checked = selectedSet.has(file.index);
                                return (
                                  <button
                                    key={file.index}
                                    type="button"
                                    className={`ps-repack-file-row ${checked ? "selected" : ""}`}
                                    onClick={() =>
                                      handleToggleFileIndex(opt.option_id, file.index)
                                    }
                                    aria-pressed={checked}
                                  >
                                    <span
                                      className={`ps-repack-check ${checked ? "checked" : ""}`}
                                      aria-hidden="true"
                                    >
                                      {checked && <Check size={11} strokeWidth={2.4} />}
                                    </span>
                                    <span className="ps-repack-file-path" title={file.path}>
                                      {file.path}
                                    </span>
                                    {file.is_optional_repack && (
                                      <span className="ps-repack-opt-tag">
                                        {file.detected_language
                                          ? `${t("sheet.optional")}, ${file.detected_language}`
                                          : t("sheet.optional")}
                                      </span>
                                    )}
                                    <span className="ps-repack-file-size">
                                      {formatBytes(file.size_bytes)}
                                    </span>
                                  </button>
                                );
                              })}
                            </div>

                            <div className="ps-repack-picker-foot">
                              <span className="ps-repack-summary">
                                {formatBytes(selectedBytes)} {t("sheet.selected")}
                                {skippedBytes > 0
                                  ? `, ${formatBytes(skippedBytes)} ${t("sheet.skipped")}`
                                  : ""}
                              </span>
                              <button
                                type="button"
                                className="ps-btn ps-btn-primary ps-btn-sm"
                                disabled={
                                  selectedIndices.length === 0 || isInstalling
                                }
                                onClick={() => {
                                  triggerOptionInstall(opt, selectedIndices).catch(
                                    () => {}
                                  );
                                }}
                              >
                                <Download size={13} />
                                <span>{t("sheet.installSelected")}</span>
                              </button>
                            </div>
                          </>
                        )}
                      </div>
                    )}
                  </div>
                );
              })}
              </div>
            </>
          )}

          {(richDetails?.min_requirements || richDetails?.rec_requirements) && (
            <div className="ps-store-reqs-section">
              <button
                type="button"
                className="ps-store-reqs-toggle"
                onClick={() => setReqsExpanded((prev) => !prev)}
                aria-expanded={reqsExpanded}
              >
                <span>{t("sheet.systemRequirements")}</span>
                {reqsExpanded ? <ChevronUp size={16} /> : <ChevronDown size={16} />}
              </button>
              {reqsExpanded && (
                <div className="ps-store-reqs-grid">
                  {richDetails.min_requirements && (
                    <div className="ps-store-req-card">
                      <div className="ps-store-req-label">{t("sheet.minimum")}</div>
                      <pre className="ps-store-req-body">
                        {richDetails.min_requirements}
                      </pre>
                    </div>
                  )}
                  {richDetails.rec_requirements && (
                    <div className="ps-store-req-card">
                      <div className="ps-store-req-label">{t("sheet.recommended")}</div>
                      <pre className="ps-store-req-body">
                        {richDetails.rec_requirements}
                      </pre>
                    </div>
                  )}
                </div>
              )}
            </div>
          )}
        </div>
      </div>

      {lightboxIdx !== null && screenshots[lightboxIdx] && (
        <div
          className="ps-lightbox"
          role="dialog"
          aria-modal="true"
          aria-label={t("sheet.officialScreenshots")}
          onClick={(event) => {
            event.stopPropagation();
            closeLightbox();
          }}
        >
          <img
            src={screenshots[lightboxIdx]}
            alt={`${effectiveGroup.title} ${t("sheet.screenshot")} ${lightboxIdx + 1}`}
            onClick={(event) => event.stopPropagation()}
          />
          <div
            className="ps-lightbox-bar"
            onClick={(event) => event.stopPropagation()}
          >
            <div className="ps-lightbox-meta">
              <strong>{effectiveGroup.title}</strong>
              <span>
                {t("sheet.screenshot")} {lightboxIdx + 1} {t("sheet.of")} {screenshots.length}
              </span>
            </div>
            <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
              {screenshots.length > 1 && (
                <>
                  <button
                    type="button"
                    className="ps-icon-btn"
                    disabled={lightboxIdx === 0}
                    onClick={() =>
                      setLightboxIdx((prev) =>
                        prev === null ? null : Math.max(0, prev - 1)
                      )
                    }
                    aria-label={t("common.back")}
                  >
                    <ChevronLeft size={16} />
                  </button>
                  <button
                    type="button"
                    className="ps-icon-btn"
                    disabled={lightboxIdx === screenshots.length - 1}
                    onClick={() =>
                      setLightboxIdx((prev) =>
                        prev === null
                          ? null
                          : Math.min(screenshots.length - 1, prev + 1)
                      )
                    }
                    aria-label={t("media.next")}
                  >
                    <ChevronRight size={16} />
                  </button>
                </>
              )}
              <button
                type="button"
                className="ps-icon-btn"
                onClick={closeLightbox}
                aria-label={t("common.close")}
              >
                <X size={16} />
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
