import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  ArrowDownToLine,
  Bookmark,
  Check,
  ChevronLeft,
  FileDown,
  FileJson,
  Gamepad2,
  HardDrive,
  Keyboard,
  RefreshCw,
  RotateCcw,
  Share2,
  ShieldCheck,
  X,
  Zap
} from "lucide-react";
import * as api from "../api/client";
import type {
  SourceReputationBadge,
  SourceReputationView,
  SourceView,
  StoreGameGroupView,
  WishlistEntryView
} from "../types/opendepot";
import { formatBytes, formatCountLabel, getCoverGradient } from "../utils/format";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import {
  connectSmartSource,
  extractHydraSourceUrls,
  looksLikeRawJsonCatalog
} from "../utils/sources";
import type { VirtualKeyboardConfig } from "./GamepadKeyboardModal";
import type { NavigationHandlers } from "./HomeView";
import { LanPeersStrip } from "./LanPeersStrip";
import { SafeImage } from "./SafeImage";

type StoreSortMode = "recent" | "title" | "sources" | "size";
type StoreTrustFilter = "" | "verified" | "external";
type StoreSizeFilter =
  | ""
  | "under5"
  | "under10"
  | "under30"
  | "5to25"
  | "25to60"
  | "60plus";

const GIB = 1024 * 1024 * 1024;

function resolveSizeBounds(sizeFilter: StoreSizeFilter): {
  min_size_bytes?: number;
  max_size_bytes?: number;
} {
  switch (sizeFilter) {
    case "under5":
      return { max_size_bytes: 5 * GIB };
    case "under10":
      return { max_size_bytes: 10 * GIB };
    case "under30":
      return { max_size_bytes: 30 * GIB };
    case "5to25":
      return { min_size_bytes: 5 * GIB, max_size_bytes: 25 * GIB };
    case "25to60":
      return { min_size_bytes: 25 * GIB, max_size_bytes: 60 * GIB };
    case "60plus":
      return { min_size_bytes: 60 * GIB };
    default:
      return {};
  }
}

const PAGE_SIZE = 120;
const GRID_GAP = 20;
const ROW_BOTTOM_PAD = 24;
const CARD_META_HEIGHT = 54;
const HYDRATE_BATCH_SIZE = 12;
const HYDRATE_LOOKAHEAD_COUNT = 12;
const MAX_CONCURRENT_HYDRATION_BATCHES = 2;
const MAX_LOCAL_JSON_BYTES = 200 * 1024 * 1024;

interface StoreViewProps {
  open: boolean;
  navActive?: boolean;
  sources: SourceView[];
  wishlist?: WishlistEntryView[];
  initialSearchQuery?: string;
  initialSearchNonce?: number;
  initialSourceUrl?: string;
  initialSourceNonce?: number;
  catalogVersion: number;
  syncingAll: boolean;
  hydratedGroup?: StoreGameGroupView | null;
  lang?: ResolvedUiLanguage;
  onRegisterModalNav?: (handlers: NavigationHandlers | null) => void;
  onClose: () => void;
  onSyncAll: () => Promise<void>;
  onSyncSource: (sourceId: string) => Promise<void>;
  onAddIroh: (code: string) => Promise<void>;
  onAddHttps: (url: string) => Promise<void>;
  onAddDht: (publicKey: string, salt?: string) => Promise<void>;
  onSourcesImported?: () => Promise<void>;
  onInstallLocalTorrent?: () => Promise<void> | void;
  onRemoveSource: (sourceId: string) => Promise<void>;
  onSelectGame: (group: StoreGameGroupView) => void;
  onOpenVirtualKeyboard?: (config: VirtualKeyboardConfig) => void;
  onNotify: (tone: "info" | "success" | "error", message: string) => void;
}

function computeColumns(width: number): number {
  if (width <= 0) {
    return 5;
  }
  const minCard = width >= 1600 ? 196 : width >= 1180 ? 184 : 172;
  const cols = Math.floor((width + GRID_GAP) / (minCard + GRID_GAP));
  return Math.max(2, Math.min(7, cols));
}

export function StoreView({
  open,
  navActive = open,
  sources,
  wishlist = [],
  initialSearchQuery = "",
  initialSearchNonce = 0,
  initialSourceUrl = "",
  initialSourceNonce = 0,
  catalogVersion,
  syncingAll,
  hydratedGroup,
  lang = "en",
  onRegisterModalNav,
  onClose,
  onSyncAll,
  onSyncSource,
  onAddIroh,
  onAddHttps,
  onAddDht,
  onSourcesImported,
  onInstallLocalTorrent,
  onRemoveSource,
  onSelectGame,
  onOpenVirtualKeyboard,
  onNotify
}: StoreViewProps) {
  const t = createTranslator(lang);
  const [sourceInput, setSourceInput] = useState("");
  const [connecting, setConnecting] = useState(false);
  const [importingJson, setImportingJson] = useState(false);
  const [dragActive, setDragActive] = useState(false);
  const dragDepthRef = useRef(0);
  const jsonFileInputRef = useRef<HTMLInputElement | null>(null);
  const sourceInputRef = useRef<HTMLTextAreaElement | null>(null);
  const [activeSourceId, setActiveSourceId] = useState<string | null>(null);
  const [activeGenre, setActiveGenre] = useState<string | null>(null);
  const [trustFilter, setTrustFilter] = useState<StoreTrustFilter>("");
  const [sizeFilter, setSizeFilter] = useState<StoreSizeFilter>("");
  const [controllerOnly, setControllerOnly] = useState(false);
  const [instantPlayOnly, setInstantPlayOnly] = useState(false);
  const [wishlistOnly, setWishlistOnly] = useState(false);
  const [refreshingArtwork, setRefreshingArtwork] = useState(false);
  const [artworkReloadNonce, setArtworkReloadNonce] = useState(0);
  const [sortBy, setSortBy] = useState<StoreSortMode>("recent");
  const [searchFilter, setSearchFilter] = useState(() => initialSearchQuery);
  const [debouncedQuery, setDebouncedQuery] = useState(() =>
    initialSearchQuery.trim()
  );
  const [copiedSourceId, setCopiedSourceId] = useState<string | null>(null);
  const [focusedIdx, setFocusedIdx] = useState(0);
  const [reputationBySource, setReputationBySource] = useState<
    Record<string, SourceReputationView>
  >({});
  const [sourcesManagerOpen, setSourcesManagerOpen] = useState(false);

  const [items, setItems] = useState<StoreGameGroupView[]>([]);
  const [spotlightItems, setSpotlightItems] = useState<StoreGameGroupView[]>([]);
  const [spotlightIndex, setSpotlightIndex] = useState(0);
  const [spotlightMargin, setSpotlightMargin] = useState(0);
  const [totalCount, setTotalCount] = useState(0);
  const [loadingInitial, setLoadingInitial] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [exhausted, setExhausted] = useState(false);
  const [knownGenres, setKnownGenres] = useState<string[]>([]);

  const [containerWidth, setContainerWidth] = useState(1120);

  const scrollRef = useRef<HTMLDivElement | null>(null);
  const gridMeasureRef = useRef<HTMLDivElement | null>(null);
  const spotlightWrapRef = useRef<HTMLElement | null>(null);
  const wasOpenRef = useRef(false);
  const isOpenRef = useRef(open);
  isOpenRef.current = open;
  const queryRequestIdRef = useRef(0);
  const hydrationGenerationRef = useRef(0);
  const loadingMoreRef = useRef(false);
  const loadedTitlesRef = useRef<Set<string>>(new Set());
  const hydratedKeysRef = useRef<Set<string>>(new Set());
  const inFlightKeysRef = useRef<Set<string>>(new Set());
  const hydrationQueueRef = useRef<string[]>([]);
  const hydrationRetriesRef = useRef<Map<string, number>>(new Map());
  const activeHydrationBatchesRef = useRef(0);
  const hydrationPumpTimerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      isOpenRef.current = false;
      if (hydrationPumpTimerRef.current !== null) {
        window.clearTimeout(hydrationPumpTimerRef.current);
        hydrationPumpTimerRef.current = null;
      }
    };
  }, []);

  useEffect(() => {
    if (!open || sources.length === 0) {
      setSpotlightItems([]);
      setSpotlightIndex(0);
      return;
    }
    let active = true;
    api
      .getStoreFeaturedHighlights(6)
      .then((highlights) => {
        if (!active) {
          return;
        }
        const trimmed = highlights.slice(0, 6);
        setSpotlightItems(trimmed);
        setSpotlightIndex((prev) =>
          trimmed.length === 0 ? 0 : Math.min(prev, trimmed.length - 1)
        );
      })
      .catch(() => {
        if (active) {
          setSpotlightItems([]);
          setSpotlightIndex(0);
        }
      });
    return () => {
      active = false;
    };
  }, [open, sources.length, catalogVersion, artworkReloadNonce]);

  useEffect(() => {
    if (!open || sources.length === 0) {
      return;
    }
    let active = true;
    api
      .getSourceReputationReport()
      .then((reports) => {
        if (!active) {
          return;
        }
        const map: Record<string, SourceReputationView> = {};
        for (const item of reports) {
          map[item.source_id] = item;
        }
        setReputationBySource(map);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [open, sources, catalogVersion]);

  const formatSourcesCount = (count: number): string =>
    formatCountLabel(
      count,
      lang,
      t("common.source"),
      t("common.sources"),
      "источник",
      "источника",
      "источников"
    );

  const formatReputationBadge = (badge: SourceReputationBadge): string => {
    switch (badge) {
      case "excellent":
        return t("reputation.badge.excellent");
      case "good":
        return t("reputation.badge.good");
      case "caution":
        return t("reputation.badge.caution");
      case "unverified":
        return t("reputation.badge.unverified");
    }
  };

  const effectiveSourceId =
    activeSourceId && sources.some((s) => s.source_id === activeSourceId)
      ? activeSourceId
      : null;

  useEffect(() => {
    const timer = window.setTimeout(() => {
      setDebouncedQuery(searchFilter.trim());
    }, 150);
    return () => window.clearTimeout(timer);
  }, [searchFilter]);

  useEffect(() => {
    if (!open || initialSearchNonce === 0) {
      return;
    }
    setWishlistOnly(false);
    setSearchFilter(initialSearchQuery);
    setDebouncedQuery(initialSearchQuery.trim());
  }, [open, initialSearchNonce, initialSearchQuery]);

  useEffect(() => {
    if (!open || initialSourceNonce === 0) {
      return;
    }
    const clean = initialSourceUrl.trim();
    if (!clean) {
      return;
    }
    setSourceInput(clean);
    window.setTimeout(() => {
      sourceInputRef.current?.focus();
    }, 60);
  }, [open, initialSourceNonce, initialSourceUrl]);

  useEffect(() => {
    if (!open) {
      return;
    }
    const target = gridMeasureRef.current ?? scrollRef.current;
    if (!target) {
      return;
    }
    const updateWidth = () => {
      const nextWidth = target.clientWidth;
      if (nextWidth > 0) {
        setContainerWidth((prev) =>
          Math.abs(prev - nextWidth) > 2 ? nextWidth : prev
        );
      }
    };
    updateWidth();
    const observer = new ResizeObserver(updateWidth);
    observer.observe(target);
    return () => observer.disconnect();
  }, [open]);

  const columns = useMemo(() => computeColumns(containerWidth), [containerWidth]);

  const rowHeight = useMemo(() => {
    const cardWidth = Math.max(
      120,
      (containerWidth - GRID_GAP * (columns - 1)) / columns
    );
    return Math.round(cardWidth + CARD_META_HEIGHT + ROW_BOTTOM_PAD);
  }, [containerWidth, columns]);

  const isSpotlightIdle =
    sources.length > 0 &&
    !searchFilter.trim() &&
    !debouncedQuery &&
    effectiveSourceId === null &&
    activeGenre === null &&
    trustFilter === "" &&
    sizeFilter === "" &&
    !controllerOnly &&
    !instantPlayOnly &&
    !wishlistOnly;

  const showSpotlight = isSpotlightIdle && spotlightItems.length > 0;
  const activeSpotlight = showSpotlight
    ? spotlightItems[Math.min(spotlightIndex, spotlightItems.length - 1)] ??
      spotlightItems[0]
    : null;

  useEffect(() => {
    if (!open || !showSpotlight) {
      setSpotlightMargin(0);
      return;
    }
    const node = spotlightWrapRef.current;
    if (!node) {
      return;
    }
    const updateMargin = () => {
      const style = window.getComputedStyle(node);
      const marginBottom = Number.parseFloat(style.marginBottom) || 0;
      const next = Math.round(node.offsetHeight + marginBottom);
      setSpotlightMargin((prev) => (Math.abs(prev - next) > 1 ? next : prev));
    };
    updateMargin();
    const observer = new ResizeObserver(updateMargin);
    observer.observe(node);
    return () => observer.disconnect();
  }, [open, showSpotlight, spotlightItems.length]);

  const rowCount = Math.ceil(items.length / columns);
  const hasMore = !exhausted && items.length < totalCount;

  const rowVirtualizer = useVirtualizer({
    count: rowCount,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => rowHeight,
    overscan: 3,
    scrollMargin: showSpotlight ? spotlightMargin : 0
  });

  useEffect(() => {
    rowVirtualizer.measure();
  }, [rowHeight, columns, spotlightMargin, showSpotlight, rowVirtualizer]);

  const mergeGenres = useCallback((batch: StoreGameGroupView[]) => {
    setKnownGenres((prev) => {
      let changed = false;
      const set = new Set(prev);
      for (const item of batch) {
        for (const genre of item.genres) {
          const clean = genre.trim();
          if (clean && !set.has(clean)) {
            set.add(clean);
            changed = true;
          }
        }
      }
      if (!changed) {
        return prev;
      }
      return Array.from(set).sort((a, b) => a.localeCompare(b));
    });
  }, []);

  useEffect(() => {
    if (!open) {
      return;
    }
    const reqId = queryRequestIdRef.current + 1;
    queryRequestIdRef.current = reqId;
    hydrationGenerationRef.current += 1;
    hydrationQueueRef.current = [];
    loadingMoreRef.current = false;
    loadedTitlesRef.current = new Set();
    setExhausted(false);
    setLoadingInitial(true);
    setLoadingMore(false);

    if (scrollRef.current) {
      scrollRef.current.scrollTop = 0;
    }

    const sizeBounds = resolveSizeBounds(sizeFilter);

    if (wishlistOnly) {
      const qLower = debouncedQuery.toLowerCase();
      const targetEntries = wishlist.filter(
        (entry) =>
          !qLower ||
          entry.title.toLowerCase().includes(qLower) ||
          entry.normalized_title.toLowerCase().includes(qLower)
      );
      if (targetEntries.length === 0) {
        loadedTitlesRef.current = new Set();
        setItems([]);
        setTotalCount(0);
        setExhausted(true);
        setFocusedIdx(0);
        setLoadingInitial(false);
        return;
      }

      const wishlistKeySet = new Set(
        targetEntries.map((entry) => entry.normalized_title.trim().toLowerCase())
      );

      Promise.all(
        targetEntries.map((entry) =>
          api
            .searchStoreCatalog({
              query: entry.title,
              sourceId: effectiveSourceId,
              genre: activeGenre,
              sort: sortBy,
              limit: 20,
              offset: 0,
              min_size_bytes: sizeBounds.min_size_bytes,
              max_size_bytes: sizeBounds.max_size_bytes,
              controller_only: controllerOnly || undefined,
              trust_filter: trustFilter || null,
              instantPlayOnly: instantPlayOnly || undefined
            })
            .catch(() => ({ total_count: 0, items: [] as StoreGameGroupView[] }))
        )
      )
        .then((pages) => {
          if (queryRequestIdRef.current !== reqId) {
            return;
          }
          const matchedByNorm = new Map<string, StoreGameGroupView>();
          for (const page of pages) {
            for (const item of page.items) {
              const key = item.normalized_title.trim().toLowerCase();
              if (wishlistKeySet.has(key) && !matchedByNorm.has(key)) {
                matchedByNorm.set(key, item);
              }
            }
          }
          const matched = Array.from(matchedByNorm.values());
          if (sortBy === "title") {
            matched.sort((a, b) => a.title.localeCompare(b.title));
          } else if (sortBy === "sources") {
            matched.sort(
              (a, b) => b.option_count - a.option_count || a.title.localeCompare(b.title)
            );
          } else if (sortBy === "size") {
            matched.sort(
              (a, b) =>
                b.best_size_bytes - a.best_size_bytes || a.title.localeCompare(b.title)
            );
          }
          loadedTitlesRef.current = new Set(
            matched.map((item) => item.normalized_title)
          );
          setItems(matched);
          setTotalCount(matched.length);
          setExhausted(true);
          setFocusedIdx(0);
          mergeGenres(matched);
        })
        .finally(() => {
          if (queryRequestIdRef.current === reqId) {
            setLoadingInitial(false);
          }
        });
      return;
    }

    api
      .searchStoreCatalog({
        query: debouncedQuery || undefined,
        sourceId: effectiveSourceId,
        genre: activeGenre,
        sort: sortBy,
        limit: PAGE_SIZE,
        offset: 0,
        min_size_bytes: sizeBounds.min_size_bytes,
        max_size_bytes: sizeBounds.max_size_bytes,
        controller_only: controllerOnly || undefined,
        trust_filter: trustFilter || null,
        instantPlayOnly: instantPlayOnly || undefined
      })
      .then((page) => {
        if (queryRequestIdRef.current !== reqId) {
          return;
        }
        loadedTitlesRef.current = new Set(
          page.items.map((item) => item.normalized_title)
        );
        setItems(page.items);
        setTotalCount(page.total_count);
        setExhausted(
          page.items.length === 0 || page.items.length >= page.total_count
        );
        setFocusedIdx(0);
        mergeGenres(page.items);
      })
      .catch((error) => {
        if (queryRequestIdRef.current !== reqId) {
          return;
        }
        loadedTitlesRef.current = new Set();
        setItems([]);
        setTotalCount(0);
        setExhausted(true);
        onNotify(
          "error",
          error instanceof Error ? error.message : "Failed to load store catalog."
        );
      })
      .finally(() => {
        if (queryRequestIdRef.current === reqId) {
          setLoadingInitial(false);
        }
      });
  }, [
    open,
    debouncedQuery,
    effectiveSourceId,
    activeGenre,
    trustFilter,
    sizeFilter,
    controllerOnly,
    instantPlayOnly,
    wishlistOnly,
    wishlist,
    sortBy,
    catalogVersion,
    artworkReloadNonce,
    sources.length,
    mergeGenres,
    onNotify
  ]);

  const loadMore = useCallback(() => {
    if (!open || loadingInitial || loadingMoreRef.current || !hasMore) {
      return;
    }
    const reqId = queryRequestIdRef.current;
    loadingMoreRef.current = true;
    setLoadingMore(true);
    const sizeBounds = resolveSizeBounds(sizeFilter);

    api
      .searchStoreCatalog({
        query: debouncedQuery || undefined,
        sourceId: effectiveSourceId,
        genre: activeGenre,
        sort: sortBy,
        limit: PAGE_SIZE,
        offset: items.length,
        min_size_bytes: sizeBounds.min_size_bytes,
        max_size_bytes: sizeBounds.max_size_bytes,
        controller_only: controllerOnly || undefined,
        trust_filter: trustFilter || null,
        instantPlayOnly: instantPlayOnly || undefined
      })
      .then((page) => {
        if (queryRequestIdRef.current !== reqId) {
          return;
        }
        setTotalCount(page.total_count);
        if (page.items.length === 0) {
          setExhausted(true);
          return;
        }
        const additions = page.items.filter(
          (item) => !loadedTitlesRef.current.has(item.normalized_title)
        );
        if (additions.length === 0) {
          setExhausted(true);
          return;
        }
        for (const item of additions) {
          loadedTitlesRef.current.add(item.normalized_title);
        }
        setItems((prev) => [...prev, ...additions]);
        mergeGenres(additions);
      })
      .catch(() => {
        if (queryRequestIdRef.current === reqId) {
          setExhausted(true);
        }
      })
      .finally(() => {
        if (queryRequestIdRef.current === reqId) {
          loadingMoreRef.current = false;
          setLoadingMore(false);
        }
      });
  }, [
    open,
    loadingInitial,
    hasMore,
    debouncedQuery,
    effectiveSourceId,
    activeGenre,
    trustFilter,
    sizeFilter,
    controllerOnly,
    instantPlayOnly,
    sortBy,
    items.length,
    mergeGenres
  ]);

  const virtualRows = rowVirtualizer.getVirtualItems();
  const lastVirtualRowIndex =
    virtualRows.length > 0 ? virtualRows[virtualRows.length - 1].index : -1;

  useEffect(() => {
    if (
      open &&
      hasMore &&
      !loadingInitial &&
      !loadingMore &&
      lastVirtualRowIndex >= rowCount - 3 &&
      rowCount > 0
    ) {
      loadMore();
    }
  }, [
    open,
    hasMore,
    loadingInitial,
    loadingMore,
    lastVirtualRowIndex,
    rowCount,
    loadMore
  ]);

  const pumpHydrationQueue = useCallback(() => {
    if (!isOpenRef.current) {
      return;
    }
    while (activeHydrationBatchesRef.current < MAX_CONCURRENT_HYDRATION_BATCHES) {
      const chunk: string[] = [];
      while (
        chunk.length < HYDRATE_BATCH_SIZE &&
        hydrationQueueRef.current.length > 0
      ) {
        const nextTitle = hydrationQueueRef.current.shift();
        if (
          !nextTitle ||
          hydratedKeysRef.current.has(nextTitle) ||
          inFlightKeysRef.current.has(nextTitle)
        ) {
          continue;
        }
        inFlightKeysRef.current.add(nextTitle);
        chunk.push(nextTitle);
      }
      if (chunk.length === 0) {
        return;
      }
      activeHydrationBatchesRef.current += 1;
      const generation = hydrationGenerationRef.current;

      api
        .hydrateStoreMetadata(chunk)
        .then((results) => {
          for (const title of chunk) {
            inFlightKeysRef.current.delete(title);
            hydratedKeysRef.current.add(title);
            hydrationRetriesRef.current.delete(title);
          }
          if (!isOpenRef.current || results.length === 0) {
            return;
          }
          const byKey = new Map(
            results.map((meta) => [meta.normalized_title, meta])
          );
          if (hydrationGenerationRef.current === generation) {
            setItems((prev) => {
              let changed = false;
              const next = prev.map((item) => {
                const meta = byKey.get(item.normalized_title);
                if (!meta) {
                  return item;
                }
                changed = true;
                return {
                  ...item,
                  cover_url: meta.cover_url ?? item.cover_url,
                  hero_url: meta.hero_url ?? item.hero_url,
                  summary: meta.summary ?? item.summary,
                  genres: meta.genres.length > 0 ? meta.genres : item.genres,
                  steam_app_id: meta.steam_app_id ?? item.steam_app_id
                };
              });
              return changed ? next : prev;
            });
          }
          setSpotlightItems((prev) => {
            if (prev.length === 0) {
              return prev;
            }
            let changed = false;
            const next = prev.map((item) => {
              const meta = byKey.get(item.normalized_title);
              if (!meta) {
                return item;
              }
              changed = true;
              return {
                ...item,
                cover_url: meta.cover_url ?? item.cover_url,
                hero_url: meta.hero_url ?? item.hero_url,
                summary: meta.summary ?? item.summary,
                genres: meta.genres.length > 0 ? meta.genres : item.genres,
                steam_app_id: meta.steam_app_id ?? item.steam_app_id
              };
            });
            return changed ? next : prev;
          });
          setKnownGenres((prev) => {
            let changed = false;
            const set = new Set(prev);
            for (const meta of results) {
              for (const g of meta.genres) {
                const clean = g.trim();
                if (clean && !set.has(clean)) {
                  set.add(clean);
                  changed = true;
                }
              }
            }
            return changed
              ? Array.from(set).sort((a, b) => a.localeCompare(b))
              : prev;
          });
        })
        .catch(() => {
          for (const title of chunk) {
            inFlightKeysRef.current.delete(title);
            const attempts = (hydrationRetriesRef.current.get(title) ?? 0) + 1;
            hydrationRetriesRef.current.set(title, attempts);
            if (attempts >= 2) {
              hydratedKeysRef.current.add(title);
            }
          }
        })
        .finally(() => {
          activeHydrationBatchesRef.current = Math.max(
            0,
            activeHydrationBatchesRef.current - 1
          );
          if (isOpenRef.current && hydrationQueueRef.current.length > 0) {
            pumpHydrationQueue();
          }
        });
    }
  }, []);

  const hydrationWindowTargets = useMemo(() => {
    if (!open) {
      return [];
    }
    const candidates: string[] = [];
    const seen = new Set<string>();

    const consider = (group: StoreGameGroupView | undefined) => {
      if (!group) {
        return;
      }
      const key = group.normalized_title;
      if (group.cover_url !== null) {
        hydratedKeysRef.current.add(key);
        return;
      }
      if (
        seen.has(key) ||
        hydratedKeysRef.current.has(key) ||
        inFlightKeysRef.current.has(key)
      ) {
        return;
      }
      seen.add(key);
      candidates.push(key);
    };

    if (showSpotlight) {
      for (const spot of spotlightItems) {
        if (!spot.hero_url && !spot.cover_url) {
          consider(spot);
        }
      }
    }

    if (virtualRows.length > 0 && items.length > 0) {
      const visibleStart = Math.max(0, virtualRows[0].index * columns);
      const visibleEnd = Math.min(
        items.length,
        (virtualRows[virtualRows.length - 1].index + 1) * columns
      );
      const lookaheadEnd = Math.min(
        items.length,
        visibleEnd + HYDRATE_LOOKAHEAD_COUNT
      );
      for (let i = visibleStart; i < visibleEnd; i += 1) {
        consider(items[i]);
      }
      for (let i = visibleEnd; i < lookaheadEnd; i += 1) {
        consider(items[i]);
      }
    }

    return candidates;
  }, [open, showSpotlight, spotlightItems, virtualRows, items, columns]);

  const hydrationWindowKey = hydrationWindowTargets.join("\n");

  useEffect(() => {
    if (!open || !hydrationWindowKey) {
      return;
    }
    const prioritized = hydrationWindowKey.split("\n").filter(Boolean);
    if (prioritized.length === 0) {
      return;
    }
    hydrationQueueRef.current = prioritized.filter(
      (title) =>
        !hydratedKeysRef.current.has(title) && !inFlightKeysRef.current.has(title)
    );
    if (hydrationQueueRef.current.length === 0) {
      return;
    }
    if (hydrationPumpTimerRef.current !== null) {
      window.clearTimeout(hydrationPumpTimerRef.current);
    }
    hydrationPumpTimerRef.current = window.setTimeout(() => {
      hydrationPumpTimerRef.current = null;
      pumpHydrationQueue();
    }, 120);

    return () => {
      if (hydrationPumpTimerRef.current !== null) {
        window.clearTimeout(hydrationPumpTimerRef.current);
        hydrationPumpTimerRef.current = null;
      }
    };
  }, [open, hydrationWindowKey, pumpHydrationQueue]);

  useEffect(() => {
    if (!hydratedGroup) {
      return;
    }
    hydratedKeysRef.current.add(hydratedGroup.normalized_title);
    const applyPatch = (prev: StoreGameGroupView[]) => {
      let changed = false;
      const next = prev.map((item) => {
        if (item.normalized_title !== hydratedGroup.normalized_title) {
          return item;
        }
        changed = true;
        return {
          ...item,
          cover_url: hydratedGroup.cover_url ?? item.cover_url,
          hero_url: hydratedGroup.hero_url ?? item.hero_url,
          summary: hydratedGroup.summary ?? item.summary,
          genres:
            hydratedGroup.genres.length > 0 ? hydratedGroup.genres : item.genres,
          steam_app_id: hydratedGroup.steam_app_id ?? item.steam_app_id
        };
      });
      return changed ? next : prev;
    };
    setItems(applyPatch);
    setSpotlightItems(applyPatch);
  }, [hydratedGroup]);

  useEffect(() => {
    if (open && !wasOpenRef.current) {
      setFocusedIdx(0);
    }
    wasOpenRef.current = open;
  }, [open]);

  useEffect(() => {
    setFocusedIdx((prev) => {
      if (items.length === 0) {
        return 0;
      }
      return Math.min(prev, items.length - 1);
    });
  }, [items.length]);

  const moveFocus = useCallback(
    (nextIdx: number) => {
      if (items.length === 0) {
        return;
      }
      const clamped = Math.max(0, Math.min(items.length - 1, nextIdx));
      setFocusedIdx(clamped);
      const targetRow = Math.floor(clamped / columns);
      rowVirtualizer.scrollToIndex(targetRow, { align: "auto" });
      if (hasMore && clamped >= items.length - columns * 2) {
        loadMore();
      }
    },
    [items.length, columns, rowVirtualizer, hasMore, loadMore]
  );

  const navActionsRef = useRef<NavigationHandlers>({});
  navActionsRef.current = {
    onLeft: () => moveFocus(focusedIdx - 1),
    onRight: () => moveFocus(focusedIdx + 1),
    onUp: () => moveFocus(focusedIdx - columns),
    onDown: () => moveFocus(focusedIdx + columns),
    onConfirm: () => {
      const target = items[focusedIdx];
      if (target) {
        onSelectGame(target);
      }
    }
  };

  useEffect(() => {
    if (!navActive) {
      return;
    }
    onRegisterModalNav?.({
      onLeft: () => navActionsRef.current.onLeft?.(),
      onRight: () => navActionsRef.current.onRight?.(),
      onUp: () => navActionsRef.current.onUp?.(),
      onDown: () => navActionsRef.current.onDown?.(),
      onConfirm: () => navActionsRef.current.onConfirm?.()
    });
    return () => {
      onRegisterModalNav?.(null);
    };
  }, [navActive, onRegisterModalNav]);

  useEffect(() => {
    if (!navActive) {
      return;
    }
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented) {
        return;
      }
      const target = event.target as HTMLElement | null;
      const inField =
        target !== null &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT" ||
          target.isContentEditable);

      if (inField) {
        if (event.key === "ArrowDown" && items.length > 0) {
          event.preventDefault();
          target.blur();
          moveFocus(0);
        } else if (event.key === "Escape") {
          event.preventDefault();
          target.blur();
          onClose();
        }
        return;
      }

      if (items.length === 0) {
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
        if (
          target &&
          target.tagName === "BUTTON" &&
          !target.classList.contains("ps-poster-card")
        ) {
          return;
        }
        event.preventDefault();
        navActionsRef.current.onConfirm?.();
      }
    };

    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [navActive, items.length, moveFocus, onClose]);

  const handleCopySwarmLink = async (source: SourceView) => {
    try {
      const link = await api.getSourceSwarmLink(source.source_id);
      await navigator.clipboard.writeText(link);
      setCopiedSourceId(source.source_id);
      onNotify("success", `Swarm link copied for ${source.name}.`);
      window.setTimeout(() => {
        setCopiedSourceId((prev) => (prev === source.source_id ? null : prev));
      }, 1800);
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Failed to build swarm link."
      );
    }
  };

  const isRawJsonInput = useMemo(
    () => looksLikeRawJsonCatalog(sourceInput),
    [sourceInput]
  );

  const parsedInputLines = useMemo(
    () =>
      isRawJsonInput
        ? []
        : sourceInput
            .split(/\r?\n/)
            .map((line) => line.trim())
            .filter(Boolean),
    [sourceInput, isRawJsonInput]
  );

  const expandedInputTargets = useMemo(() => {
    if (isRawJsonInput) {
      return [];
    }
    const targets: string[] = [];
    const seen = new Set<string>();
    for (const line of parsedInputLines) {
      const urls = extractHydraSourceUrls(line);
      const candidates = urls.length > 0 ? urls : [line];
      for (const candidate of candidates) {
        const clean = candidate.trim();
        if (clean && !seen.has(clean)) {
          seen.add(clean);
          targets.push(clean);
        }
      }
    }
    return targets;
  }, [isRawJsonInput, parsedInputLines]);

  const isBulkMode = !isRawJsonInput && expandedInputTargets.length > 1;
  const hasSourceInput = isRawJsonInput || expandedInputTargets.length > 0;

  const notifyBulkResult = useCallback(
    (result: { added: number; skipped: number; failed: string[] }) => {
      const summaryParts: string[] = [`${result.added} added`];
      if (result.skipped > 0) {
        summaryParts.push(`${result.skipped} skipped`);
      }
      if (result.failed.length > 0) {
        summaryParts.push(`${result.failed.length} failed`);
      }
      const failureDetail =
        result.failed.length > 0 ? ` First error: ${result.failed[0]}` : "";
      onNotify(
        result.failed.length > 0 && result.added === 0 ? "error" : "success",
        `Bulk import finished: ${summaryParts.join(", ")}.${failureDetail}`
      );
    },
    [onNotify]
  );

  const handleConnect = async (event: React.FormEvent) => {
    event.preventDefault();
    const trimmedRaw = sourceInput.trim();
    if (!trimmedRaw) {
      return;
    }
    setConnecting(true);
    try {
      if (looksLikeRawJsonCatalog(trimmedRaw)) {
        const created = await api.importLocalJsonSource(null, trimmedRaw);
        await onSourcesImported?.();
        setSourceInput("");
        onNotify(
          "success",
          `Imported ${created.name} (${created.entry_count} ${created.entry_count === 1 ? "entry" : "entries"}).`
        );
        return;
      }

      if (expandedInputTargets.length > 1) {
        const result = await api.addExternalSourcesBulk(expandedInputTargets);
        await onSourcesImported?.();
        setSourceInput("");
        notifyBulkResult(result);
      } else if (expandedInputTargets.length === 1) {
        await connectSmartSource(expandedInputTargets[0], {
          onAddIroh,
          onAddHttps,
          onAddDht,
          onImportJson: async (jsonText) => {
            const created = await api.importLocalJsonSource(null, jsonText);
            await onSourcesImported?.();
            onNotify(
              "success",
              `Imported ${created.name} (${created.entry_count} ${created.entry_count === 1 ? "entry" : "entries"}).`
            );
          },
          onAddBulkUrls: async (urls) => {
            const result = await api.addExternalSourcesBulk(urls);
            await onSourcesImported?.();
            notifyBulkResult(result);
          }
        });
        setSourceInput("");
      }
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Failed to connect source."
      );
    } finally {
      setConnecting(false);
    }
  };

  const importJsonFile = useCallback(
    async (file: File) => {
      if (file.size > MAX_LOCAL_JSON_BYTES) {
        onNotify("error", t("store.jsonTooLarge"));
        return;
      }
      setImportingJson(true);
      try {
        const content = await file.text();
        const baseName = file.name.replace(/\.json$/i, "").trim() || null;
        const created = await api.importLocalJsonSource(baseName, content);
        await onSourcesImported?.();
        onNotify(
          "success",
          `Imported ${created.name} (${created.entry_count} ${created.entry_count === 1 ? "entry" : "entries"}).`
        );
      } catch (error) {
        onNotify(
          "error",
          error instanceof Error ? error.message : "Failed to import JSON catalog."
        );
      } finally {
        setImportingJson(false);
      }
    },
    [onSourcesImported, onNotify, lang]
  );

  const handlePickAndImportJsonFile = useCallback(async () => {
    if (importingJson) {
      return;
    }
    if (!api.isTauriRuntime()) {
      jsonFileInputRef.current?.click();
      return;
    }
    setImportingJson(true);
    try {
      const selectedPath = await api.pickJsonFile();
      if (!selectedPath) {
        return;
      }
      const created = await api.importLocalJsonFile(selectedPath);
      await onSourcesImported?.();
      onNotify(
        "success",
        `Imported ${created.name} (${created.entry_count} ${created.entry_count === 1 ? "entry" : "entries"}).`
      );
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : "Failed to import JSON catalog."
      );
    } finally {
      setImportingJson(false);
    }
  }, [importingJson, onSourcesImported, onNotify]);

  const handleImportLocalJson = async (
    event: React.ChangeEvent<HTMLInputElement>
  ) => {
    const file = event.target.files?.[0];
    event.target.value = "";
    if (!file) {
      return;
    }
    await importJsonFile(file);
  };

  const handleDragEnter = (event: React.DragEvent<HTMLDivElement>) => {
    if (!event.dataTransfer?.types.includes("Files")) {
      return;
    }
    event.preventDefault();
    event.stopPropagation();
    dragDepthRef.current += 1;
    setDragActive(true);
  };

  const handleDragOver = (event: React.DragEvent<HTMLDivElement>) => {
    if (!event.dataTransfer?.types.includes("Files")) {
      return;
    }
    event.preventDefault();
    event.stopPropagation();
    event.dataTransfer.dropEffect = "copy";
  };

  const handleDragLeave = (event: React.DragEvent<HTMLDivElement>) => {
    if (!event.dataTransfer?.types.includes("Files")) {
      return;
    }
    event.preventDefault();
    event.stopPropagation();
    dragDepthRef.current = Math.max(0, dragDepthRef.current - 1);
    if (dragDepthRef.current === 0) {
      setDragActive(false);
    }
  };

  const handleDrop = async (event: React.DragEvent<HTMLDivElement>) => {
    event.preventDefault();
    event.stopPropagation();
    dragDepthRef.current = 0;
    setDragActive(false);
    const droppedFiles = Array.from(event.dataTransfer?.files ?? []);
    const jsonFiles = droppedFiles.filter(
      (f) =>
        f.name.toLowerCase().endsWith(".json") ||
        f.type === "application/json"
    );
    if (jsonFiles.length === 0) {
      onNotify("error", t("store.dropJsonOnly"));
      return;
    }
    for (const file of jsonFiles) {
      await importJsonFile(file);
    }
  };

  const handleRefreshArtwork = useCallback(async () => {
    if (refreshingArtwork) {
      return;
    }
    setRefreshingArtwork(true);
    try {
      const result = await api.refreshMissingArtwork(12);
      hydratedKeysRef.current.clear();
      hydrationRetriesRef.current.clear();
      if (result.updated > 0) {
        onNotify(
          "success",
          t("artwork.updatedCovers").replace("{count}", String(result.updated))
        );
        setArtworkReloadNonce((prev) => prev + 1);
        await onSourcesImported?.();
      } else {
        onNotify("info", t("artwork.allUpToDate"));
      }
    } catch (error) {
      onNotify(
        "error",
        error instanceof Error ? error.message : t("artwork.refreshFailed")
      );
    } finally {
      setRefreshingArtwork(false);
    }
  }, [refreshingArtwork, onNotify, onSourcesImported, lang]);

  const hasActiveQuickFilter =
    instantPlayOnly ||
    trustFilter === "verified" ||
    controllerOnly ||
    sizeFilter === "under10" ||
    sizeFilter === "under30";

  const handleResetQuickFilters = useCallback(() => {
    setInstantPlayOnly(false);
    if (trustFilter === "verified") {
      setTrustFilter("");
    }
    setControllerOnly(false);
    if (sizeFilter === "under10" || sizeFilter === "under30") {
      setSizeFilter("");
    }
  }, [trustFilter, sizeFilter]);

  if (!open) {
    return null;
  }

  return (
    <div
      className="ps-fullscreen-overlay"
      role="dialog"
      aria-modal="true"
      aria-label={t("store.title")}
      onDragEnter={handleDragEnter}
      onDragOver={handleDragOver}
      onDragLeave={handleDragLeave}
      onDrop={(event) => {
        handleDrop(event).catch(() => {});
      }}
    >
      {dragActive && (
        <div className="ps-store-drop-overlay" aria-live="polite">
          <div className="ps-store-drop-card">
            <FileJson size={34} strokeWidth={1.5} />
            <div className="ps-store-drop-title">{t("store.dropJsonTitle")}</div>
            <div className="ps-store-drop-sub">{t("store.dropJsonSub")}</div>
          </div>
        </div>
      )}
      <div className="ps-overlay-header">
        <div className="ps-store-header-left">
          <button type="button" className="ps-back-btn" onClick={onClose}>
            <ChevronLeft size={20} strokeWidth={1.8} />
            <span>{t("nav.games")}</span>
          </button>
          <h1 className="ps-section-title">{t("store.title")}</h1>
          {totalCount > 0 && (
            <span className="ps-store-meta-count">
              {formatCountLabel(
                totalCount,
                lang,
                "game",
                "games",
                "игра",
                "игры",
                "игр"
              )}
            </span>
          )}
        </div>

        <div className="ps-store-header-right">
          <input
            className="ps-inline-input ps-store-search-input"
            value={searchFilter}
            onChange={(event) => setSearchFilter(event.target.value)}
            placeholder={t("store.searchPlaceholder")}
            aria-label={t("store.searchPlaceholder")}
          />
          {onOpenVirtualKeyboard && (
            <button
              type="button"
              className="ps-vk-trigger-btn"
              title={t("vk.openButton")}
              aria-label={t("vk.openButton")}
              onClick={() =>
                onOpenVirtualKeyboard({
                  title: t("store.title"),
                  initialValue: searchFilter,
                  placeholder: t("store.searchPlaceholder"),
                  onSubmit: (val) => setSearchFilter(val)
                })
              }
            >
              <Keyboard size={15} strokeWidth={1.75} />
            </button>
          )}
          {sources.length > 0 && (
            <>
              <button
                type="button"
                className="ps-btn ps-btn-ghost ps-btn-sm"
                onClick={() => {
                  handleRefreshArtwork().catch(() => {});
                }}
                disabled={refreshingArtwork}
                title={t("artwork.refreshBtn")}
              >
                <RefreshCw
                  size={14}
                  className={refreshingArtwork ? "ps-spin" : undefined}
                />
                <span>
                  {refreshingArtwork
                    ? t("artwork.refreshing")
                    : t("artwork.refreshBtn")}
                </span>
              </button>
              <button
                type="button"
                className="ps-btn ps-btn-sm"
                onClick={onSyncAll}
                disabled={syncingAll}
              >
                <RefreshCw size={14} />
                <span>
                  {syncingAll ? t("store.refreshing") : t("store.refreshAll")}
                </span>
              </button>
            </>
          )}
        </div>
      </div>

      <div className="ps-store-controls-stage">
        {sources.length > 0 && (
          <div
            className="ps-store-quick-filters"
            role="group"
            aria-label={t("store.quickFiltersAria")}
          >
            <button
              type="button"
              className={`ps-store-filter-pill ${instantPlayOnly ? "active" : ""}`}
              aria-pressed={instantPlayOnly}
              onClick={() => setInstantPlayOnly((prev) => !prev)}
            >
              <Zap size={13} strokeWidth={1.9} />
              <span>{t("store.quickFilter.instantPlay")}</span>
            </button>

            <button
              type="button"
              className={`ps-store-filter-pill ${trustFilter === "verified" ? "active" : ""}`}
              aria-pressed={trustFilter === "verified"}
              onClick={() =>
                setTrustFilter((prev) => (prev === "verified" ? "" : "verified"))
              }
            >
              <ShieldCheck size={13} strokeWidth={1.9} />
              <span>{t("store.quickFilter.verifiedSwarm")}</span>
            </button>

            <button
              type="button"
              className={`ps-store-filter-pill ${controllerOnly ? "active" : ""}`}
              aria-pressed={controllerOnly}
              onClick={() => setControllerOnly((prev) => !prev)}
            >
              <Gamepad2 size={13} strokeWidth={1.9} />
              <span>{t("store.quickFilter.controllerReady")}</span>
            </button>

            <button
              type="button"
              className={`ps-store-filter-pill ${sizeFilter === "under10" ? "active" : ""}`}
              aria-pressed={sizeFilter === "under10"}
              onClick={() =>
                setSizeFilter((prev) => (prev === "under10" ? "" : "under10"))
              }
            >
              <HardDrive size={13} strokeWidth={1.85} />
              <span>{t("store.quickFilter.under10gb")}</span>
            </button>

            <button
              type="button"
              className={`ps-store-filter-pill ${sizeFilter === "under30" ? "active" : ""}`}
              aria-pressed={sizeFilter === "under30"}
              onClick={() =>
                setSizeFilter((prev) => (prev === "under30" ? "" : "under30"))
              }
            >
              <HardDrive size={13} strokeWidth={1.85} />
              <span>{t("store.quickFilter.under30gb")}</span>
            </button>

            {hasActiveQuickFilter && (
              <button
                type="button"
                className="ps-store-filter-pill ps-store-filter-pill-reset"
                onClick={handleResetQuickFilters}
              >
                <RotateCcw size={12} strokeWidth={1.9} />
                <span>{t("store.quickFilter.reset")}</span>
              </button>
            )}
          </div>
        )}

        <form className="ps-store-connect-bar" onSubmit={handleConnect}>
          <textarea
            ref={sourceInputRef}
            className={`ps-inline-input ps-store-connect-textarea ${
              isBulkMode || isRawJsonInput ? "multiline" : ""
            }`}
            rows={
              isBulkMode
                ? Math.min(4, Math.max(2, parsedInputLines.length))
                : isRawJsonInput
                ? 3
                : 1
            }
            value={sourceInput}
            onChange={(event) => setSourceInput(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter" && !event.shiftKey) {
                event.preventDefault();
                if (hasSourceInput && !connecting) {
                  handleConnect(event as unknown as React.FormEvent).catch(() => {});
                }
              }
            }}
            placeholder={t("store.connectPlaceholder")}
            aria-label={t("store.connectPlaceholder")}
          />
          {onOpenVirtualKeyboard && (
            <button
              type="button"
              className="ps-vk-trigger-btn"
              title={t("vk.openButton")}
              aria-label={t("vk.openButton")}
              onClick={() =>
                onOpenVirtualKeyboard({
                  title: t("home.connect"),
                  initialValue: sourceInput,
                  placeholder: t("store.connectPlaceholder"),
                  onSubmit: (val) => setSourceInput(val)
                })
              }
            >
              <Keyboard size={15} strokeWidth={1.75} />
            </button>
          )}
          <button
            type="submit"
            className="ps-cta-primary"
            disabled={connecting || !hasSourceInput}
          >
            {connecting
              ? t("home.connecting")
              : isRawJsonInput
              ? t("store.importJsonAction")
              : isBulkMode
              ? `${t("store.connectUrls")} (${expandedInputTargets.length})`
              : t("home.connect")}
          </button>
          <input
            ref={jsonFileInputRef}
            type="file"
            accept=".json,application/json"
            style={{ display: "none" }}
            onChange={handleImportLocalJson}
          />
          <button
            type="button"
            className="ps-btn ps-store-json-btn"
            disabled={importingJson}
            onClick={() => {
              handlePickAndImportJsonFile().catch(() => {});
            }}
            title={t("store.importJson")}
          >
            <FileJson size={15} />
            <span>{importingJson ? t("common.importing") : t("store.importJson")}</span>
          </button>
          {onInstallLocalTorrent && (
            <button
              type="button"
              className="ps-btn ps-store-json-btn"
              onClick={() => {
                onInstallLocalTorrent();
              }}
              title={t("torrent.installBtn")}
            >
              <FileDown size={15} />
              <span>{t("torrent.installBtn")}</span>
            </button>
          )}
        </form>

        <LanPeersStrip
          open={open}
          compact
          lang={lang}
          onConnected={onSourcesImported}
          onNotify={onNotify}
        />

        <div className="ps-store-toolbar">
          {sources.length > 0 && (
            <div className="ps-sources-strip" aria-label={t("store.allSources")}>
              <div
                className={`ps-source-chip ${effectiveSourceId === null ? "active" : ""}`}
              >
                <button
                  type="button"
                  className="ps-source-chip-btn"
                  onClick={() => setActiveSourceId(null)}
                >
                  <span>{t("store.allSources")}</span>
                </button>
              </div>
              {sources.map((source) => {
                const selected = effectiveSourceId === source.source_id;
                const isExternalJson = source.source_kind === "external_json";
                const rep = reputationBySource[source.source_id];
                return (
                  <div
                    key={source.source_id}
                    className={`ps-source-chip ${selected ? "active" : ""}`}
                  >
                    <button
                      type="button"
                      className="ps-source-chip-btn"
                      onClick={() =>
                        setActiveSourceId(selected ? null : source.source_id)
                      }
                    >
                      <span>{source.name}</span>
                      {isExternalJson && (
                        <span className="ps-source-kind-tag">JSON</span>
                      )}
                      {rep && (
                        <span
                          className={`ps-source-rep-mini ${rep.badge}`}
                          title={`${formatReputationBadge(rep.badge)} ${rep.trust_score}/100`}
                        >
                          {rep.trust_score}/100
                        </span>
                      )}
                    </button>
                    {!isExternalJson && (
                      <button
                        type="button"
                        className="ps-source-chip-action"
                        onClick={() => handleCopySwarmLink(source)}
                        aria-label={source.name}
                        title={t("host.copySwarmLink")}
                      >
                        {copiedSourceId === source.source_id ? (
                          <Check size={12} />
                        ) : (
                          <Share2 size={12} />
                        )}
                      </button>
                    )}
                    <button
                      type="button"
                      className="ps-source-chip-action"
                      onClick={() => onSyncSource(source.source_id)}
                      aria-label={source.name}
                      title={t("store.refreshAll")}
                    >
                      <RefreshCw size={12} />
                    </button>
                    <button
                      type="button"
                      className="ps-source-chip-action"
                      onClick={() => {
                        if (selected) {
                          setActiveSourceId(null);
                        }
                        onRemoveSource(source.source_id);
                      }}
                      aria-label={source.name}
                      title={t("common.close")}
                    >
                      <X size={13} />
                    </button>
                  </div>
                );
              })}
            </div>
          )}

          <div className="ps-store-filters">
            {sources.length > 0 && (
              <button
                type="button"
                className={`ps-store-filter-pill ${sourcesManagerOpen ? "active" : ""}`}
                aria-pressed={sourcesManagerOpen}
                onClick={() => setSourcesManagerOpen((prev) => !prev)}
              >
                <ShieldCheck size={14} strokeWidth={1.8} />
                <span>{t("reputation.sourcesManager")}</span>
              </button>
            )}
            <select
              className="ps-store-select"
              value={trustFilter}
              onChange={(event) =>
                setTrustFilter(event.target.value as StoreTrustFilter)
              }
              aria-label={t("store.filterTrustAll")}
            >
              <option value="">{t("store.filterTrustAll")}</option>
              <option value="verified">{t("store.filterTrustVerified")}</option>
              <option value="external">{t("store.filterTrustExternal")}</option>
            </select>

            <select
              className="ps-store-select"
              value={sizeFilter}
              onChange={(event) =>
                setSizeFilter(event.target.value as StoreSizeFilter)
              }
              aria-label={t("store.filterSizeAny")}
            >
              <option value="">{t("store.filterSizeAny")}</option>
              <option value="under5">{t("store.filterSizeUnder5")}</option>
              <option value="under10">{t("store.filterSizeUnder10")}</option>
              <option value="under30">{t("store.filterSizeUnder30")}</option>
              <option value="5to25">{t("store.filterSize5to25")}</option>
              <option value="25to60">{t("store.filterSize25to60")}</option>
              <option value="60plus">{t("store.filterSize60Plus")}</option>
            </select>

            <button
              type="button"
              className={`ps-store-filter-pill ${wishlistOnly ? "active" : ""}`}
              aria-pressed={wishlistOnly}
              onClick={() => setWishlistOnly((prev) => !prev)}
            >
              <Bookmark
                size={13}
                strokeWidth={1.8}
                fill={wishlistOnly ? "currentColor" : "none"}
              />
              <span>
                {t("store.wishlist")} ({wishlist.length})
              </span>
            </button>

            {knownGenres.length > 0 && (
              <select
                className="ps-store-select"
                value={activeGenre ?? ""}
                onChange={(event) =>
                  setActiveGenre(event.target.value ? event.target.value : null)
                }
                aria-label={t("store.allGenres")}
              >
                <option value="">{t("store.allGenres")}</option>
                {knownGenres.map((genre) => (
                  <option key={genre} value={genre}>
                    {genre}
                  </option>
                ))}
              </select>
            )}

            <select
              className="ps-store-select"
              value={sortBy}
              onChange={(event) => setSortBy(event.target.value as StoreSortMode)}
              aria-label={t("store.sortRecent")}
            >
              <option value="recent">{t("store.sortRecent")}</option>
              <option value="title">{t("store.sortTitle")}</option>
              <option value="sources">{t("store.sortSources")}</option>
              <option value="size">{t("store.sortSize")}</option>
            </select>
          </div>
        </div>

        {sourcesManagerOpen && sources.length > 0 && (
          <div className="ps-sources-manager" aria-label={t("reputation.sourcesManager")}>
            {sources.map((source) => {
              const rep = reputationBySource[source.source_id];
              const selected = effectiveSourceId === source.source_id;
              const isExternalJson = source.source_kind === "external_json";
              return (
                <div
                  key={source.source_id}
                  className={`ps-source-rep-card ${selected ? "selected" : ""}`}
                >
                  <div className="ps-source-rep-card-top">
                    <button
                      type="button"
                      className="ps-source-rep-title-btn"
                      onClick={() =>
                        setActiveSourceId(selected ? null : source.source_id)
                      }
                    >
                      <span className="ps-source-rep-name">{source.name}</span>
                      {isExternalJson && (
                        <span className="ps-source-kind-tag">JSON</span>
                      )}
                    </button>
                    <div className="ps-source-rep-actions">
                      {!isExternalJson && (
                        <button
                          type="button"
                          className="ps-icon-btn ps-source-rep-icon-btn"
                          onClick={() => handleCopySwarmLink(source)}
                          aria-label={t("host.copySwarmLink")}
                          title={t("host.copySwarmLink")}
                        >
                          {copiedSourceId === source.source_id ? (
                            <Check size={13} />
                          ) : (
                            <Share2 size={13} />
                          )}
                        </button>
                      )}
                      <button
                        type="button"
                        className="ps-icon-btn ps-source-rep-icon-btn"
                        onClick={() => onSyncSource(source.source_id)}
                        aria-label={t("store.refreshAll")}
                        title={t("store.refreshAll")}
                      >
                        <RefreshCw size={13} />
                      </button>
                      <button
                        type="button"
                        className="ps-icon-btn ps-source-rep-icon-btn"
                        onClick={() => {
                          if (selected) {
                            setActiveSourceId(null);
                          }
                          onRemoveSource(source.source_id);
                        }}
                        aria-label={t("common.close")}
                        title={t("common.close")}
                      >
                        <X size={13} />
                      </button>
                    </div>
                  </div>

                  {rep && (
                    <div className="ps-source-rep-pills">
                      <span className={`ps-rep-pill badge-${rep.badge}`}>
                        {formatReputationBadge(rep.badge)}
                      </span>
                      <span className="ps-rep-pill">
                        {t("reputation.score")} {rep.trust_score}/100
                      </span>
                      <span className="ps-rep-pill">
                        {t("reputation.healthy")} {Math.round(rep.healthy_ratio_pct)}%
                      </span>
                      <span className="ps-rep-pill">
                        {t("reputation.fresh90d")} {rep.fresh_releases_90d}
                      </span>
                      {rep.avg_seeders !== null && (
                        <span className="ps-rep-pill">
                          {t("reputation.avgSeeders")} {Math.round(rep.avg_seeders)}
                        </span>
                      )}
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        )}
      </div>

      <div ref={scrollRef} className="ps-overlay-body ps-store-virtual-scroll">
        <div ref={gridMeasureRef} className="ps-store-grid-stage">
          {activeSpotlight && (() => {
            const spotlightArt =
              activeSpotlight.hero_url || activeSpotlight.cover_url || null;
            const spotlightGradient = getCoverGradient(activeSpotlight.title);
            const releaseLabel = formatCountLabel(
              activeSpotlight.option_count,
              lang,
              "release",
              "releases",
              "релиз",
              "релиза",
              "релизов"
            );
            return (
              <section
                ref={spotlightWrapRef}
                className="ps-store-spotlight"
                aria-label={t("store.spotlightKicker")}
              >
                <div
                  className="ps-store-spotlight-media"
                  style={{ background: spotlightGradient.heroBackground }}
                  aria-hidden="true"
                >
                  <SafeImage
                    key={activeSpotlight.normalized_title}
                    src={spotlightArt}
                    alt=""
                    className="ps-store-spotlight-art"
                  />
                  <div className="ps-store-spotlight-scrim" />
                </div>

                <div className="ps-store-spotlight-inner">
                  <div className="ps-store-spotlight-copy">
                    <span className="ps-store-spotlight-kicker">
                      {t("store.spotlightKicker")}
                    </span>
                    <h2 className="ps-store-spotlight-title">
                      {activeSpotlight.title}
                    </h2>
                    <div className="ps-store-spotlight-meta">
                      <span className="ps-store-spotlight-pill">
                        {releaseLabel}
                      </span>
                      {(activeSpotlight.source_count ?? 1) > 1 && (
                        <span className="ps-store-spotlight-pill ps-store-sources-pill">
                          {formatSourcesCount(activeSpotlight.source_count ?? 1)}
                        </span>
                      )}
                      {activeSpotlight.best_size_bytes > 0 && (
                        <span className="ps-store-spotlight-stat">
                          {formatBytes(activeSpotlight.best_size_bytes)}
                        </span>
                      )}
                      {activeSpotlight.primary_source_name && (
                        <span className="ps-store-spotlight-stat">
                          {activeSpotlight.primary_source_name}
                        </span>
                      )}
                    </div>
                  </div>

                  <div className="ps-store-spotlight-footer">
                    <button
                      type="button"
                      className="ps-cta-primary ps-store-spotlight-cta"
                      onClick={() => onSelectGame(activeSpotlight)}
                    >
                      {t("store.spotlightInspect")}
                    </button>

                    {spotlightItems.length > 1 && (
                      <div
                        className="ps-store-spotlight-switcher"
                        role="tablist"
                        aria-label={t("store.spotlightSwitcher")}
                      >
                        {spotlightItems.map((entry, idx) => {
                          const selected =
                            idx ===
                            Math.min(spotlightIndex, spotlightItems.length - 1);
                          return (
                            <button
                              key={entry.normalized_title}
                              type="button"
                              role="tab"
                              aria-selected={selected}
                              aria-label={`${t("store.spotlightSlide")} ${idx + 1}: ${entry.title}`}
                              title={entry.title}
                              className={`ps-store-spotlight-dot ${selected ? "active" : ""}`}
                              onClick={() => setSpotlightIndex(idx)}
                            >
                              {idx + 1}
                            </button>
                          );
                        })}
                      </div>
                    )}
                  </div>
                </div>
              </section>
            );
          })()}

          {loadingInitial && items.length === 0 ? (
            <div className="ps-store-empty">{t("store.loadingCatalog")}</div>
          ) : items.length === 0 ? (
            <div className="ps-store-empty">
              {wishlistOnly && wishlist.length === 0
                ? t("store.wishlistEmpty")
                : sources.length === 0
                  ? t("store.emptyNoSources")
                  : t("store.emptyNoMatch")}
            </div>
          ) : (
            <>
              <div
                className="ps-store-virtual-canvas"
                style={{ height: `${rowVirtualizer.getTotalSize()}px` }}
              >
                {virtualRows.map((virtualRow) => {
                  const startIdx = virtualRow.index * columns;
                  const rowItems = items.slice(startIdx, startIdx + columns);
                  return (
                    <div
                      key={virtualRow.key}
                      className="ps-store-virtual-row"
                      style={{
                        gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))`,
                        transform: `translateY(${virtualRow.start - rowVirtualizer.options.scrollMargin}px)`
                      }}
                    >
                      {rowItems.map((group, colIdx) => {
                        const idx = startIdx + colIdx;
                        const gradient = getCoverGradient(group.title);
                        const isFocused = navActive && idx === focusedIdx;
                        const sourceCount = group.source_count ?? 1;
                        const subText = group.installed
                          ? t("store.installed")
                          : group.option_count > 1
                            ? formatCountLabel(
                                group.option_count,
                                lang,
                                "release",
                                "releases",
                                "релиз",
                                "релиза",
                                "релизов"
                              )
                            : group.primary_source_name;

                        return (
                          <button
                            key={group.normalized_title}
                            type="button"
                            className={`ps-poster-card ${isFocused ? "focused" : ""}`}
                            onMouseEnter={() => setFocusedIdx(idx)}
                            onClick={() => {
                              setFocusedIdx(idx);
                              onSelectGame(group);
                            }}
                          >
                            <div className="ps-poster-thumb">
                              <SafeImage
                                src={group.cover_url}
                                alt={group.title}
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
                              {group.has_instant_play && (
                                <span className="ps-store-instant-pill">
                                  <Zap size={10} strokeWidth={2.2} aria-hidden="true" />
                                  <span>{t("store.instantPlayBadge")}</span>
                                </span>
                              )}
                              {!group.installed && (
                                <span
                                  className="ps-tile-download-glyph"
                                  aria-hidden="true"
                                >
                                  <ArrowDownToLine size={13} strokeWidth={2} />
                                </span>
                              )}
                            </div>
                            <span className="ps-poster-title">{group.title}</span>
                            {sourceCount > 1 ? (
                              <span className="ps-poster-meta-pills">
                                <span className="ps-poster-pill">{subText}</span>
                                <span className="ps-poster-pill ps-poster-sources-pill">
                                  {formatSourcesCount(sourceCount)}
                                </span>
                              </span>
                            ) : (
                              <span className="ps-poster-sub">{subText}</span>
                            )}
                          </button>
                        );
                      })}
                    </div>
                  );
                })}
              </div>

              {loadingMore && (
                <div className="ps-store-loading-more">{t("store.loadingMore")}</div>
              )}
            </>
          )}
        </div>
      </div>
    </div>
  );
}
