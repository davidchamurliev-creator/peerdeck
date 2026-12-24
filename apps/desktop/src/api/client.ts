import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  ActivityFeedItemView,
  AddLocalGameRequest,
  AppSettings,
  ArtworkCandidate,
  BackupImportSummaryView,
  BatchUpdateGamesParams,
  BulkScanResult,
  BulkSourceImportResult,
  CacheCleanupResultView,
  CatalogEntryView,
  ChatGameCardView,
  ChatMessageView,
  CollectionExportResult,
  CollectionImportResult,
  CompatRunnerInfo,
  ControllerBatteryView,
  DaemonStatus,
  DailyPlaytimePointView,
  DatabaseOptimizeResult,
  DeepLinkPayloadView,
  DiscoveredPcGameView,
  DiskSpaceCheckView,
  DownloadOptionView,
  DownloadScheduleSettings,
  DownloadView,
  ExecutableRiskLevel,
  ExecutableSafetyReportView,
  FolderScanResult,
  FriendTrophySummaryView,
  GameCompletionTimeView,
  GameDetailView,
  GameModView,
  GameNewsItemView,
  GameProperties,
  GameSessionHistoryView,
  GameSwarmStatusView,
  GameTrophiesView,
  GameTrophyProgressRow,
  GameUpdateNoticeView,
  GameUpdateProgressEvent,
  GameUpdateStartParams,
  GameUpdateStartResult,
  GamingActivitySummaryView,
  HardwareCheckItemView,
  HardwareCompatibilityVerdict,
  HardwareCompatibilityView,
  HydratedMetadataView,
  InstalledGameView,
  InstalledModView,
  LanConnectMode,
  LanConnectResult,
  LanPeerView,
  LaunchResult,
  LibraryFolderView,
  LocalTorrentInspectView,
  MagnetHealthView,
  MediaGalleryItemView,
  ModConflictReportView,
  ModFileConflictView,
  ModProfileView,
  MoonlightLaunchResult,
  MoonlightStatusView,
  NetworkDiagnosticsView,
  NetworkProbeResultView,
  PeerdeckCircleView,
  PlaySessionRecordView,
  PlaySessionView,
  PlayStatus,
  PlaytimeAnalyticsView,
  PostExitSyncStatusEvent,
  PowerActionCountdownEvent,
  RecentTrophyUnlockView,
  RefreshArtworkResultView,
  RuntimeMetricsView,
  SaveBackupDiffView,
  SaveBackupView,
  SaveConflictView,
  SaveDiffFileView,
  SaveSyncResult,
  ScreenshotView,
  SendTransferOfferResult,
  ShareInfo,
  SocialStateView,
  SourceReputationBadge,
  SourceReputationView,
  SourceView,
  StorageDiagnosticsView,
  StoreGameGroupView,
  StoreReleaseOptionView,
  StoreSearchPageView,
  StoreSearchParams,
  SyncResult,
  SystemHardwareSpecsView,
  SystemPowerStatusView,
  TorrentFileEntry,
  TransferOfferView,
  TrayLaunchGameEvent,
  TrophyShowcaseView,
  TrophyTier,
  TrophyView,
  UnreadChatCountsView,
  UpdateLocalGameRequest,
  UploadPeerView,
  VerifyResult,
  WindowChromeInfoView,
  WishlistEntryView
} from "../types/opendepot";
import { buildDemoArtworkSvg, formatBytes } from "../utils/format";

interface TauriWindow extends Window {
  __TAURI_INTERNALS__?: unknown;
  __peerdeckDemoTransferOffer?: (
    override?: Partial<TransferOfferView>
  ) => TransferOfferView;
}

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in (window as TauriWindow);
}

interface DemoExternalOption {
  option_id: string;
  normalized_title: string;
  title: string;
  source_id: string;
  source_name: string;
  download_key: string;
  raw_title: string;
  protocol: "magnet" | "http";
  uri: string;
  file_size_text: string;
  file_size_bytes: number;
  upload_date: string | null;
  genres: string[];
  summary: string | null;
  steam_app_id: number | null;
}

interface DemoStore {
  sources: SourceView[];
  games: GameDetailView[];
  externalOptions: DemoExternalOption[];
  hydratedMeta: Record<string, HydratedMetadataView>;
  installed: InstalledGameView[];
  downloads: DownloadView[];
  settings: AppSettings;
  shareInfo: ShareInfo;
  libraryFolders: LibraryFolderView[];
  propertiesByGame: Record<string, GameProperties>;
  uploadPeers: UploadPeerView[];
  saveBackupsByGame: Record<string, SaveBackupView[]>;
  lastRestoredBackupByGame: Record<string, string>;
  trophiesByGame: Record<string, GameTrophiesView>;
  screenshotsByGame: Record<string, ScreenshotView[]>;
  modsByGame: Record<string, GameModView[]>;
  installedModsByGame: Record<string, InstalledModView[]>;
  modFilesByModId: Record<string, string[]>;
  modProfilesByGame: Record<string, ModProfileView[]>;
  chatMessagesByPeer: Record<string, ChatMessageView[]>;
  unreadChatByPeer: Record<string, number>;
  social: SocialStateView;
  autostartEnabled: boolean;
  storageDiagnostics: StorageDiagnosticsView;
  wishlist: WishlistEntryView[];
  gameUpdates: GameUpdateNoticeView[];
  lanPeers: LanPeerView[];
  pendingTransferOffers: TransferOfferView[];
  pendingSaveConflicts: SaveConflictView[];
  downloadSchedule: DownloadScheduleSettings;
  pendingCountdownSecs: number | null;
  moonlightStatus: MoonlightStatusView;
  demoStartedAtMs: number;
  sqliteDbBytes: number;
  sqliteWalBytes: number;
  controllers: ControllerBatteryView[];
  activityFeed: ActivityFeedItemView[];
  lastNetworkProbe: NetworkProbeResultView | null;
}

function normalizeDemoTitle(title: string): string {
  return title
    .toLowerCase()
    .replace(/[^a-z0-9\s]/g, " ")
    .replace(/\s+/g, " ")
    .trim();
}

function isInstantPlayDemoRelease(rawTitle: string): boolean {
  const lower = rawTitle.toLowerCase();
  if (
    lower.includes("repack") ||
    lower.includes("setup") ||
    lower.includes("installer")
  ) {
    return false;
  }
  return (
    lower.includes("portable") ||
    lower.includes("direct") ||
    lower.includes("clean") ||
    lower.includes("pre-installed") ||
    lower.includes("preinstalled")
  );
}

function createInitialDemoStore(): DemoStore {
  const starlightCover = buildDemoArtworkSvg(
    "Starlight Foundry",
    "Orbital Automation",
    "#091f3e",
    "#0f4c75",
    "#d4d8e2",
    false
  );
  const starlightHero = buildDemoArtworkSvg(
    "Starlight Foundry",
    "Asteroid Belt Logistics",
    "#081a34",
    "#0e4166",
    "#d4d8e2",
    true
  );
  const vectorCover = buildDemoArtworkSvg(
    "Vector Drift Zero",
    "Anti-Gravity Racer",
    "#181a22",
    "#2e3444",
    "#d4d8e2",
    false
  );
  const vectorHero = buildDemoArtworkSvg(
    "Vector Drift Zero",
    "Vulkan 144Hz Arcade",
    "#14161d",
    "#252a38",
    "#d4d8e2",
    true
  );
  const hollowCover = buildDemoArtworkSvg(
    "Hollow Signal",
    "Deep Sea Sonar Mystery",
    "#101c1d",
    "#1f3739",
    "#c8d5d6",
    false
  );
  const hollowHero = buildDemoArtworkSvg(
    "Hollow Signal",
    "Abyssal Research Rigs",
    "#0d1718",
    "#192d2f",
    "#c8d5d6",
    true
  );
  const obsidianCover = buildDemoArtworkSvg(
    "Obsidian Protocol",
    "Tactical Infiltration",
    "#221218",
    "#47202c",
    "#d9b8c0",
    false
  );
  const obsidianHero = buildDemoArtworkSvg(
    "Obsidian Protocol",
    "Security Grid Sandbox",
    "#1b0e13",
    "#3a1924",
    "#d9b8c0",
    true
  );
  const aetherCover = buildDemoArtworkSvg(
    "Aether Cartographer",
    "Sky Archipelago Atlas",
    "#121c2c",
    "#233754",
    "#cfd8e6",
    false
  );
  const aetherHero = buildDemoArtworkSvg(
    "Aether Cartographer",
    "Airship Exploration",
    "#0e1624",
    "#1c2d45",
    "#cfd8e6",
    true
  );
  const cinderCover = buildDemoArtworkSvg(
    "Cinder Tactics",
    "Isometric Voxel Squad",
    "#261910",
    "#54331d",
    "#dfc6b2",
    false
  );
  const chronosCover = buildDemoArtworkSvg(
    "Chronos Breaker",
    "Time Rewind Platformer",
    "#1a1920",
    "#32303e",
    "#d4d2df",
    false
  );
  const verdantCover = buildDemoArtworkSvg(
    "Verdant Colony",
    "Watershed City Builder",
    "#12211a",
    "#234234",
    "#c5d8ce",
    false
  );

  const sources: SourceView[] = [
    {
      source_id: "src-indie-commons",
      name: "Indie Commons Collective",
      description:
        "Community-audited open source and DRM-free indie releases verified by multi-curator quorum.",
      seq: 142,
      expires_at: "2027-06-01T00:00:00Z",
      https_mirrors: [
        "https://catalog.indiecommons.org/opendepot/v1",
        "https://mirror-eu.indiecommons.org/opendepot/v1"
      ],
      dht_public_key:
        "ed25519:7f4c91b2a80e6312d45a7c09e2f18a4bc6903f12d4e8a901c7b3e5f29a1d4408",
      iroh_node_id: null,
      quorum_required: 2,
      curators_total: 3,
      last_synced_at: "2026-12-17T06:15:00Z",
      transport_used: "HTTPS",
      entry_count: 5,
      source_kind: "peerdeck"
    },
    {
      source_id: "src-libre-arcade",
      name: "Libre Arcade Guild",
      description:
        "Fast-paced open-engine action, strategy, and simulation builds mirrored via DHT BEP 44.",
      seq: 89,
      expires_at: "2027-04-15T00:00:00Z",
      https_mirrors: ["https://feeds.librearcade.net/manifest"],
      dht_public_key:
        "ed25519:3a9d22f0c814be7290a3d551e4c8b7f21094e6a3b1c82d7f009a5c3e1b4d8812",
      iroh_node_id: null,
      quorum_required: 2,
      curators_total: 4,
      last_synced_at: "2026-12-17T05:42:00Z",
      transport_used: "DHT BEP 44",
      entry_count: 3,
      source_kind: "peerdeck"
    },
    {
      source_id: "src-hydra-community",
      name: "Hydra Repack Index",
      description: "Community external JSON download index.",
      seq: 1,
      expires_at: "2027-12-31T00:00:00Z",
      https_mirrors: ["https://hydralinks.example/sources/community.json"],
      dht_public_key: null,
      iroh_node_id: null,
      quorum_required: 0,
      curators_total: 0,
      last_synced_at: "2026-12-17T07:00:00Z",
      transport_used: "HTTPS JSON",
      entry_count: 6,
      source_kind: "external_json"
    }
  ];

  const games: GameDetailView[] = [
    {
      source_id: "src-indie-commons",
      source_name: "Indie Commons Collective",
      game_id: "starlight-foundry",
      title: "Starlight Foundry",
      version: "1.4.2",
      platform: "macOS, Linux, Windows",
      summary:
        "Orbital logistics and factory automation set across drifting asteroid belts with deterministic co-op simulation.",
      genres: ["Strategy", "Simulation", "Automation"],
      license: "MIT / CC-BY-SA-4.0",
      cover_url: starlightCover,
      hero_url: starlightHero,
      total_size_bytes: 1_940_000_000,
      trust_status: "verified",
      valid_attestations: 3,
      required_attestations: 2,
      curators: ["Elena Vance", "Koji Sato", "Maren Lindqvist"],
      revoked: false,
      installed: true,
      release_date: "2026-10-18",
      executable: "bin/starlight-foundry",
      infohash: "btih:9e8a4c2f71b0d53e12a4f9c68d21e7a0b3c5d8f1",
      web_seeds: [
        "https://cdn-us.indiecommons.org/seeds/starlight-foundry-1.4.2/",
        "https://cdn-eu.indiecommons.org/seeds/starlight-foundry-1.4.2/"
      ],
      save_paths: ["~/.local/share/starlight-foundry/saves"],
      attestations: [
        {
          key_id: "ed25519:a10b94f1c2e7",
          curator_label: "Elena Vance",
          checked_at: "2026-12-10T14:22:00Z",
          checks: [
            "Reproducible build hash",
            "Sandbox smoke test",
            "No outbound telemetry",
            "License audit"
          ],
          notes: "Verified deterministic Linux and macOS artifacts against tag v1.4.2."
        },
        {
          key_id: "ed25519:d492e803a7b5",
          curator_label: "Koji Sato",
          checked_at: "2026-12-11T09:05:00Z",
          checks: [
            "Reproducible build hash",
            "Binary signature check",
            "Offline launch check"
          ],
          notes: "Clean binary diff and full save migration test passed."
        },
        {
          key_id: "ed25519:f771c32b90e4",
          curator_label: "Maren Lindqvist",
          checked_at: "2026-12-11T19:40:00Z",
          checks: [
            "Sandbox smoke test",
            "Shader cache check",
            "No outbound telemetry"
          ],
          notes: null
        }
      ],
      revocation_reason: null,
      warnings: []
    },
    {
      source_id: "src-indie-commons",
      source_name: "Indie Commons Collective",
      game_id: "hollow-signal",
      title: "Hollow Signal",
      version: "2.1.0",
      platform: "macOS, Linux, Windows",
      summary:
        "Atmospheric deep-sea sonar mystery where you decode drifting beacons and repair abandoned research rigs.",
      genres: ["Adventure", "Puzzle", "Sci-Fi"],
      license: "Apache-2.0",
      cover_url: hollowCover,
      hero_url: hollowHero,
      total_size_bytes: 3_420_000_000,
      trust_status: "verified",
      valid_attestations: 2,
      required_attestations: 2,
      curators: ["Elena Vance", "Maren Lindqvist"],
      revoked: false,
      installed: false,
      release_date: "2026-11-04",
      executable: "bin/hollow-signal",
      infohash: "btih:4c1f8b3a2e9d076c5b1a8e4f2d9c0a6e3b7d1f5a",
      web_seeds: ["https://cdn-us.indiecommons.org/seeds/hollow-signal-2.1.0/"],
      save_paths: ["~/.config/hollow-signal/profiles"],
      attestations: [
        {
          key_id: "ed25519:a10b94f1c2e7",
          curator_label: "Elena Vance",
          checked_at: "2026-12-08T11:10:00Z",
          checks: [
            "Reproducible build hash",
            "Sandbox smoke test",
            "No outbound telemetry"
          ],
          notes: "Audio DSP module verified clean."
        },
        {
          key_id: "ed25519:f771c32b90e4",
          curator_label: "Maren Lindqvist",
          checked_at: "2026-12-09T17:32:00Z",
          checks: ["Reproducible build hash", "Offline launch check"],
          notes: "All chapters load without network permissions."
        }
      ],
      revocation_reason: null,
      warnings: []
    },
    {
      source_id: "src-libre-arcade",
      source_name: "Libre Arcade Guild",
      game_id: "vector-drift-zero",
      title: "Vector Drift Zero",
      version: "0.9.8",
      platform: "Linux, Windows",
      summary:
        "High-speed anti-gravity arcade racer built on an open Vulkan engine with ghost replays and track editor.",
      genres: ["Racing", "Arcade", "Action"],
      license: "GPL-3.0",
      cover_url: vectorCover,
      hero_url: vectorHero,
      total_size_bytes: 860_000_000,
      trust_status: "verified",
      valid_attestations: 3,
      required_attestations: 2,
      curators: ["Tomasz Kowalski", "Priya Nair", "Devon Brooks"],
      revoked: false,
      installed: true,
      release_date: "2026-09-27",
      executable: "vector-drift-zero",
      infohash: "btih:7d2e9a4c1f8b603d5e2a9c4b7f1e8d3a6c0b9f2e",
      web_seeds: ["https://seeds.librearcade.net/vector-drift-zero-0.9.8/"],
      save_paths: ["~/.local/share/vector-drift-zero/replays"],
      attestations: [
        {
          key_id: "ed25519:19be44c0a812",
          curator_label: "Tomasz Kowalski",
          checked_at: "2026-12-02T08:45:00Z",
          checks: [
            "Reproducible build hash",
            "Vulkan validation pass",
            "No outbound telemetry"
          ],
          notes: "Frame pacing tested at 144Hz."
        },
        {
          key_id: "ed25519:62cc19a4f301",
          curator_label: "Priya Nair",
          checked_at: "2026-12-03T13:18:00Z",
          checks: ["Reproducible build hash", "Sandbox smoke test"],
          notes: null
        },
        {
          key_id: "ed25519:88af72d1b490",
          curator_label: "Devon Brooks",
          checked_at: "2026-12-04T20:11:00Z",
          checks: ["Binary signature check", "Controller input test"],
          notes: "Verified clean packaging across x86_64 builds."
        }
      ],
      revocation_reason: null,
      warnings: []
    },
    {
      source_id: "src-indie-commons",
      source_name: "Indie Commons Collective",
      game_id: "cinder-tactics",
      title: "Cinder Tactics",
      version: "1.2.0",
      platform: "macOS, Linux, Windows",
      summary:
        "Turn-based isometric squad roguelike with destructible voxel terrain and moddable campaign scripts.",
      genres: ["RPG", "Strategy", "Roguelike"],
      license: "BSD-3-Clause",
      cover_url: cinderCover,
      hero_url: null,
      total_size_bytes: 1_280_000_000,
      trust_status: "insufficient_quorum",
      valid_attestations: 1,
      required_attestations: 2,
      curators: ["Koji Sato"],
      revoked: false,
      installed: false,
      release_date: "2026-12-14",
      executable: "bin/cinder-tactics",
      infohash: "btih:2a6c9e1f4b8d307a5c2e9f1b4d8a3c6e0f2b7d4a",
      web_seeds: ["https://cdn-eu.indiecommons.org/seeds/cinder-tactics-1.2.0/"],
      save_paths: ["~/.local/share/cinder-tactics/campaigns"],
      attestations: [
        {
          key_id: "ed25519:d492e803a7b5",
          curator_label: "Koji Sato",
          checked_at: "2026-12-15T10:30:00Z",
          checks: ["Reproducible build hash", "Sandbox smoke test"],
          notes: "Awaiting second independent curator attestation for v1.2.0."
        }
      ],
      revocation_reason: null,
      warnings: [
        "Only 1 of 2 required curator attestations verified. Wait for quorum before installing."
      ]
    },
    {
      source_id: "src-libre-arcade",
      source_name: "Libre Arcade Guild",
      game_id: "obsidian-protocol",
      title: "Obsidian Protocol",
      version: "3.0.1",
      platform: "macOS, Linux, Windows",
      summary:
        "Tactical stealth infiltration sandbox with procedural security grids and co-op mission scripting.",
      genres: ["Stealth", "Action", "Strategy"],
      license: "MIT",
      cover_url: obsidianCover,
      hero_url: obsidianHero,
      total_size_bytes: 2_650_000_000,
      trust_status: "revoked",
      valid_attestations: 2,
      required_attestations: 2,
      curators: ["Tomasz Kowalski", "Priya Nair"],
      revoked: true,
      installed: true,
      release_date: "2026-08-19",
      executable: "bin/obsidian-protocol",
      infohash: "btih:5f1d8c3a9e2b407d6a1c8e3f9b2d4a7c0e5f1b8d",
      web_seeds: ["https://seeds.librearcade.net/obsidian-protocol-3.0.1/"],
      save_paths: ["~/.local/share/obsidian-protocol/saves"],
      attestations: [
        {
          key_id: "ed25519:19be44c0a812",
          curator_label: "Tomasz Kowalski",
          checked_at: "2026-08-20T12:00:00Z",
          checks: ["Reproducible build hash", "Sandbox smoke test"],
          notes: "Initial release check before upstream dependency advisory."
        },
        {
          key_id: "ed25519:62cc19a4f301",
          curator_label: "Priya Nair",
          checked_at: "2026-08-21T07:15:00Z",
          checks: ["Binary signature check"],
          notes: "Superseded by security revocation advisory #44."
        }
      ],
      revocation_reason:
        "Critical vulnerability in bundled Lua networking plugin (CVE-2026-48102). Launch blocked until patched build 3.0.2 is published.",
      warnings: [
        "This release has been revoked by Libre Arcade Guild curators and cannot be launched."
      ]
    },
    {
      source_id: "src-indie-commons",
      source_name: "Indie Commons Collective",
      game_id: "aether-cartographer",
      title: "Aether Cartographer",
      version: "1.0.5",
      platform: "macOS, Linux, Windows",
      summary:
        "Chart floating sky archipelagos by airship, trade wind currents, and build a shared atlas.",
      genres: ["Adventure", "Exploration", "Simulation"],
      license: "CC0 / MIT",
      cover_url: aetherCover,
      hero_url: aetherHero,
      total_size_bytes: 2_180_000_000,
      trust_status: "verified",
      valid_attestations: 3,
      required_attestations: 2,
      curators: ["Elena Vance", "Koji Sato", "Maren Lindqvist"],
      revoked: false,
      installed: false,
      release_date: "2026-11-29",
      executable: "bin/aether-cartographer",
      infohash: "btih:8c3a1f7d9e4b206c5a8f1d3e7b9c4a2f6d0e8b1c",
      web_seeds: ["https://cdn-us.indiecommons.org/seeds/aether-cartographer-1.0.5/"],
      save_paths: ["~/.local/share/aether-cartographer/atlas"],
      attestations: [
        {
          key_id: "ed25519:a10b94f1c2e7",
          curator_label: "Elena Vance",
          checked_at: "2026-12-01T15:12:00Z",
          checks: [
            "Reproducible build hash",
            "Sandbox smoke test",
            "No outbound telemetry"
          ],
          notes: "Verified clean across all desktop targets."
        },
        {
          key_id: "ed25519:d492e803a7b5",
          curator_label: "Koji Sato",
          checked_at: "2026-12-02T11:44:00Z",
          checks: ["Reproducible build hash", "License audit"],
          notes: null
        },
        {
          key_id: "ed25519:f771c32b90e4",
          curator_label: "Maren Lindqvist",
          checked_at: "2026-12-03T08:19:00Z",
          checks: ["Offline launch check", "Controller input test"],
          notes: "Smooth 60fps on integrated GPU."
        }
      ],
      revocation_reason: null,
      warnings: []
    },
    {
      source_id: "src-libre-arcade",
      source_name: "Libre Arcade Guild",
      game_id: "chronos-breaker",
      title: "Chronos Breaker",
      version: "1.6.4",
      platform: "macOS, Linux, Windows",
      summary:
        "Precision action platformer with rewindable ghost clones and community speedrun leaderboards.",
      genres: ["Action", "Platformer", "Arcade"],
      license: "MIT",
      cover_url: chronosCover,
      hero_url: null,
      total_size_bytes: 540_000_000,
      trust_status: "verified",
      valid_attestations: 2,
      required_attestations: 2,
      curators: ["Tomasz Kowalski", "Devon Brooks"],
      revoked: false,
      installed: false,
      release_date: "2026-10-05",
      executable: "bin/chronos-breaker",
      infohash: "btih:1e9f4a7c2d8b305e6f1a9c4d7b2e8a3f5c0d1b6e",
      web_seeds: ["https://seeds.librearcade.net/chronos-breaker-1.6.4/"],
      save_paths: ["~/.config/chronos-breaker/runs"],
      attestations: [
        {
          key_id: "ed25519:19be44c0a812",
          curator_label: "Tomasz Kowalski",
          checked_at: "2026-10-07T09:10:00Z",
          checks: ["Reproducible build hash", "Sandbox smoke test"],
          notes: "Input latency verified sub-8ms."
        },
        {
          key_id: "ed25519:88af72d1b490",
          curator_label: "Devon Brooks",
          checked_at: "2026-10-08T16:40:00Z",
          checks: ["Binary signature check", "Offline launch check"],
          notes: null
        }
      ],
      revocation_reason: null,
      warnings: []
    },
    {
      source_id: "src-indie-commons",
      source_name: "Indie Commons Collective",
      game_id: "verdant-colony",
      title: "Verdant Colony",
      version: "0.8.4",
      platform: "macOS, Linux, Windows",
      summary:
        "Ecological terraforming city builder focused on watershed physics, soil biomes, and solar microgrids.",
      genres: ["Simulation", "Strategy", "City Builder"],
      license: "GPL-3.0",
      cover_url: verdantCover,
      hero_url: null,
      total_size_bytes: 1_620_000_000,
      trust_status: "verified",
      valid_attestations: 2,
      required_attestations: 2,
      curators: ["Elena Vance", "Koji Sato"],
      revoked: false,
      installed: false,
      release_date: "2026-12-01",
      executable: "bin/verdant-colony",
      infohash: "btih:6b4d2a8e1c9f307b5d4a2e8c1f9b3a7d0c6e2f4b",
      web_seeds: ["https://cdn-eu.indiecommons.org/seeds/verdant-colony-0.8.4/"],
      save_paths: ["~/.local/share/verdant-colony/worlds"],
      attestations: [
        {
          key_id: "ed25519:a10b94f1c2e7",
          curator_label: "Elena Vance",
          checked_at: "2026-12-03T18:22:00Z",
          checks: ["Reproducible build hash", "No outbound telemetry"],
          notes: null
        },
        {
          key_id: "ed25519:d492e803a7b5",
          curator_label: "Koji Sato",
          checked_at: "2026-12-04T12:05:00Z",
          checks: ["Sandbox smoke test", "License audit"],
          notes: "All terrain assets verified CC-BY-4.0."
        }
      ],
      revocation_reason: null,
      warnings: []
    }
  ];

  const libraryFolders: LibraryFolderView[] = [
    {
      folder_id: "folder-c-main",
      label: "C:\\ NVMe System",
      path: "C:\\Games\\Peerdeck",
      is_default: true,
      total_bytes: 1_000_000_000_000,
      free_bytes: 312_000_000_000,
      peerdeck_bytes: 2_800_000_000,
      other_bytes: 685_200_000_000,
      game_count: 2
    },
    {
      folder_id: "folder-e-games",
      label: "E:\\ Game Vault SSD",
      path: "E:\\Games\\Peerdeck",
      is_default: false,
      total_bytes: 2_000_000_000_000,
      free_bytes: 1_340_000_000_000,
      peerdeck_bytes: 2_650_000_000,
      other_bytes: 657_350_000_000,
      game_count: 1
    }
  ];

  const installed: InstalledGameView[] = [
    {
      source_id: "src-indie-commons",
      game_id: "starlight-foundry",
      title: "Starlight Foundry",
      version: "1.4.2",
      install_path: "C:\\Games\\Peerdeck\\starlight-foundry",
      size_bytes: 1_940_000_000,
      playtime_seconds: 51_480,
      last_played_at: "2026-12-16T22:14:00Z",
      trust_status: "verified",
      revocation_reason: null,
      cover_url: starlightCover,
      hero_url: starlightHero,
      platform: "Windows, Linux, macOS",
      folder_id: "folder-c-main",
      is_local_share: true,
      trophies_unlocked: 7,
      trophies_total: 12,
      favorite: true,
      collections: ["Co-op Night", "Automation"],
      play_status: "playing",
      personal_rating: 5,
      installed_mods_count: 3
    },
    {
      source_id: "src-libre-arcade",
      game_id: "vector-drift-zero",
      title: "Vector Drift Zero",
      version: "0.9.8",
      install_path: "C:\\Games\\Peerdeck\\vector-drift-zero",
      size_bytes: 860_000_000,
      playtime_seconds: 16_920,
      last_played_at: "2026-12-15T19:45:00Z",
      trust_status: "verified",
      revocation_reason: null,
      cover_url: vectorCover,
      hero_url: vectorHero,
      platform: "Windows, Linux",
      folder_id: "folder-c-main",
      is_local_share: false,
      trophies_unlocked: 4,
      trophies_total: 10,
      favorite: true,
      collections: ["Arcade"],
      play_status: "completed",
      personal_rating: 4,
      installed_mods_count: 0
    },
    {
      source_id: "src-libre-arcade",
      game_id: "obsidian-protocol",
      title: "Obsidian Protocol",
      version: "3.0.1",
      install_path: "E:\\Games\\Peerdeck\\obsidian-protocol",
      size_bytes: 2_650_000_000,
      playtime_seconds: 9_300,
      last_played_at: "2026-12-01T14:10:00Z",
      trust_status: "revoked",
      revocation_reason:
        "Critical vulnerability in bundled Lua networking plugin (CVE-2026-48102). Launch blocked until patched build 3.0.2 is published.",
      cover_url: obsidianCover,
      hero_url: obsidianHero,
      platform: "Windows, Linux, macOS",
      folder_id: "folder-e-games",
      is_local_share: false,
      trophies_unlocked: 2,
      trophies_total: 8,
      favorite: false,
      collections: ["Backlog"],
      play_status: "backlog",
      personal_rating: 0,
      installed_mods_count: 0
    }
  ];

  const downloads: DownloadView[] = [
    {
      download_id: "dl-hollow-signal",
      source_id: "src-indie-commons",
      game_id: "hollow-signal",
      title: "Hollow Signal",
      version: "2.1.0",
      state: "downloading",
      progress_percent: 64.5,
      downloaded_bytes: 2_205_900_000,
      total_bytes: 3_420_000_000,
      download_speed_bps: 18_400_000,
      upload_speed_bps: 2_150_000,
      peers: 28,
      error_message: null,
      connection_type: "internet_direct",
      target_folder_id: "folder-e-games",
      priority: 0
    },
    {
      download_id: "dl-aether-cartographer",
      source_id: "src-indie-commons",
      game_id: "aether-cartographer",
      title: "Aether Cartographer",
      version: "1.0.5",
      state: "queued",
      progress_percent: 18.2,
      downloaded_bytes: 396_760_000,
      total_bytes: 2_180_000_000,
      download_speed_bps: 0,
      upload_speed_bps: 0,
      peers: 14,
      error_message: null,
      connection_type: "internet_direct",
      target_folder_id: "folder-e-games",
      priority: 0
    },
    {
      download_id: "dl-starlight-seed",
      source_id: "src-indie-commons",
      game_id: "starlight-foundry",
      title: "Starlight Foundry",
      version: "1.4.2",
      state: "seeding",
      progress_percent: 100,
      downloaded_bytes: 1_940_000_000,
      total_bytes: 1_940_000_000,
      download_speed_bps: 0,
      upload_speed_bps: 9_480_000,
      peers: 11,
      error_message: null,
      connection_type: "lan_direct",
      target_folder_id: "folder-c-main",
      priority: 0
    }
  ];

  const uploadPeers: UploadPeerView[] = [
    {
      peer_id: "iroh:a41f8e20c7",
      display_name: "Alex (Living Room Deck)",
      game_id: "starlight-foundry",
      game_title: "Starlight Foundry",
      connection_type: "lan_direct",
      upload_speed_bps: 8_120_000,
      uploaded_bytes: 1_140_000_000
    },
    {
      peer_id: "iroh:d98b12f3a1",
      display_name: "Mina",
      game_id: "starlight-foundry",
      game_title: "Starlight Foundry",
      connection_type: "internet_direct",
      upload_speed_bps: 2_150_000,
      uploaded_bytes: 420_000_000
    },
    {
      peer_id: "iroh:77c04e19b2",
      display_name: "Sora",
      game_id: "starlight-foundry",
      game_title: "Starlight Foundry",
      connection_type: "encrypted_relay",
      upload_speed_bps: 1_360_000,
      uploaded_bytes: 195_000_000
    }
  ];

  const propertiesByGame: Record<string, GameProperties> = {
    "starlight-foundry": {
      source_id: "src-indie-commons",
      game_id: "starlight-foundry",
      title: "Starlight Foundry",
      version: "1.4.2",
      summary:
        "Orbital logistics and factory automation set across drifting asteroid belts with deterministic co-op simulation.",
      executable: "bin/starlight-foundry",
      custom_executable: null,
      launch_options: "--high-fps --skip-intro",
      env_vars: "MANGOHUD=1",
      proton_version: "Native",
      save_folder_path: "~/.local/share/starlight-foundry/saves",
      notes:
        "# Orbital Refinery Checklist\n- Route ice harvesters to Sector 4\n- Balance tritium smelters before expanding Dock B\n- Sync save with Mina before Friday co-op session",
      favorite: true,
      collections: ["Co-op Night", "Automation"],
      cover_url: starlightCover,
      hero_url: starlightHero,
      is_local_share: true,
      play_status: "playing",
      personal_rating: 5
    },
    "vector-drift-zero": {
      source_id: "src-libre-arcade",
      game_id: "vector-drift-zero",
      title: "Vector Drift Zero",
      version: "0.9.8",
      summary:
        "High-speed anti-gravity arcade racer built on an open Vulkan engine with ghost replays and track editor.",
      executable: "vector-drift-zero",
      custom_executable: null,
      launch_options: "--vulkan --vsync=off",
      env_vars: "",
      proton_version: "Proton Experimental",
      save_folder_path: "~/.local/share/vector-drift-zero/replays",
      notes: "Neo Tokyo Apex corner brake point at 120m marker.",
      favorite: true,
      collections: ["Arcade"],
      cover_url: vectorCover,
      hero_url: vectorHero,
      is_local_share: false,
      play_status: "completed",
      personal_rating: 4
    },
    "obsidian-protocol": {
      source_id: "src-libre-arcade",
      game_id: "obsidian-protocol",
      title: "Obsidian Protocol",
      version: "3.0.1",
      summary:
        "Tactical stealth infiltration sandbox with procedural security grids and co-op mission scripting.",
      executable: "bin/obsidian-protocol",
      custom_executable: null,
      launch_options: "",
      env_vars: "",
      proton_version: "Native",
      save_folder_path: "~/.local/share/obsidian-protocol/saves",
      notes: "",
      favorite: false,
      collections: ["Backlog"],
      cover_url: obsidianCover,
      hero_url: obsidianHero,
      is_local_share: false,
      play_status: "backlog",
      personal_rating: 0
    }
  };

  const saveBackupsByGame: Record<string, SaveBackupView[]> = {
    "starlight-foundry": [
      {
        backup_id: "bak-sf-5",
        game_id: "starlight-foundry",
        created_at: "2026-12-16T22:14:00Z",
        size_bytes: 18_420_000,
        device_name: "Main Desktop",
        file_count: 14
      },
      {
        backup_id: "bak-sf-4",
        game_id: "starlight-foundry",
        created_at: "2026-12-15T20:02:00Z",
        size_bytes: 17_910_000,
        device_name: "Steam Deck",
        file_count: 14
      },
      {
        backup_id: "bak-sf-3",
        game_id: "starlight-foundry",
        created_at: "2026-12-13T18:45:00Z",
        size_bytes: 16_300_000,
        device_name: "Main Desktop",
        file_count: 12
      }
    ],
    "vector-drift-zero": [
      {
        backup_id: "bak-vd-2",
        game_id: "vector-drift-zero",
        created_at: "2026-12-15T19:45:00Z",
        size_bytes: 4_120_000,
        device_name: "Main Desktop",
        file_count: 8
      }
    ]
  };

  const trophiesByGame: Record<string, GameTrophiesView> = {
    "starlight-foundry": {
      game_id: "starlight-foundry",
      unlocked_count: 7,
      total_count: 12,
      trophies: [
        {
          trophy_id: "sf-plat",
          title: "Architect of the Belt",
          description: "Unlock every Starlight Foundry trophy across all sectors.",
          tier: "platinum",
          unlocked: false,
          unlocked_at: null,
          progress_current: 7,
          progress_target: 11,
          rarity_percent: 2.4
        },
        {
          trophy_id: "sf-gold-1",
          title: "Zero-Bottleneck Megastructure",
          description: "Sustain 10,000 units per minute for 30 continuous minutes.",
          tier: "gold",
          unlocked: true,
          unlocked_at: "2026-12-16T21:50:00Z",
          progress_current: 1,
          progress_target: 1,
          rarity_percent: 8.6
        },
        {
          trophy_id: "sf-silver-1",
          title: "Solar Lattice",
          description: "Link 50 orbital solar arrays into a unified relay grid.",
          tier: "silver",
          unlocked: true,
          unlocked_at: "2026-12-14T16:12:00Z",
          progress_current: 50,
          progress_target: 50,
          rarity_percent: 24.1
        },
        {
          trophy_id: "sf-silver-3",
          title: "Tritium Pipeline",
          description: "Establish automated freight convoys between three sectors.",
          tier: "silver",
          unlocked: true,
          unlocked_at: "2026-12-13T18:45:00Z",
          progress_current: 3,
          progress_target: 3,
          rarity_percent: 31.2
        },
        {
          trophy_id: "sf-bronze-1",
          title: "First Smelt",
          description: "Process your first asteroid iron vein in Sector 1.",
          tier: "bronze",
          unlocked: true,
          unlocked_at: "2026-12-09T19:04:00Z",
          progress_current: 1,
          progress_target: 1,
          rarity_percent: 91.5
        },
        {
          trophy_id: "sf-bronze-2",
          title: "Docking Clearance",
          description: "Construct your first orbital cargo terminal.",
          tier: "bronze",
          unlocked: true,
          unlocked_at: "2026-12-10T11:20:00Z",
          progress_current: 1,
          progress_target: 1,
          rarity_percent: 84.0
        },
        {
          trophy_id: "sf-bronze-3",
          title: "Cryo Coolant",
          description: "Stabilize reactor thermal load during an asteroid storm.",
          tier: "bronze",
          unlocked: true,
          unlocked_at: "2026-12-11T15:40:00Z",
          progress_current: 1,
          progress_target: 1,
          rarity_percent: 62.3
        },
        {
          trophy_id: "sf-bronze-4",
          title: "Drone Swarm",
          description: "Deploy 25 autonomous logistics drones simultaneously.",
          tier: "bronze",
          unlocked: true,
          unlocked_at: "2026-12-12T20:15:00Z",
          progress_current: 25,
          progress_target: 25,
          rarity_percent: 54.8
        },
        {
          trophy_id: "sf-silver-2",
          title: "Co-op Logistics",
          description: "Complete a multi-station rail transfer with a Circle friend.",
          tier: "silver",
          unlocked: false,
          unlocked_at: null,
          progress_current: 3,
          progress_target: 5,
          rarity_percent: 18.9
        },
        {
          trophy_id: "sf-gold-2",
          title: "Dyson Prototype",
          description: "Generate 1 GW of continuous orbital solar output.",
          tier: "gold",
          unlocked: false,
          unlocked_at: null,
          progress_current: 640,
          progress_target: 1000,
          rarity_percent: 5.4,
          hidden: true
        },
        {
          trophy_id: "sf-bronze-5",
          title: "Deep Core Drill",
          description: "Reach an outer-rim platinum deposit.",
          tier: "bronze",
          unlocked: false,
          unlocked_at: null,
          progress_current: 0,
          progress_target: 1,
          rarity_percent: 38.7,
          hidden: true
        },
        {
          trophy_id: "sf-bronze-6",
          title: "Zero Waste",
          description: "Recycle 10,000 tons of slag without halting production.",
          tier: "bronze",
          unlocked: false,
          unlocked_at: null,
          progress_current: 4200,
          progress_target: 10000,
          rarity_percent: 29.5
        }
      ]
    },
    "vector-drift-zero": {
      game_id: "vector-drift-zero",
      unlocked_count: 4,
      total_count: 10,
      trophies: [
        {
          trophy_id: "vd-plat",
          title: "Zero-G Legend",
          description: "Earn every Vector Drift Zero trophy across all leagues.",
          tier: "platinum",
          unlocked: false,
          unlocked_at: null,
          progress_current: 4,
          progress_target: 9,
          rarity_percent: 1.8
        },
        {
          trophy_id: "vd-gold-1",
          title: "Mach Ghost",
          description: "Beat the developer ghost on Neon Ring without wall contact.",
          tier: "gold",
          unlocked: true,
          unlocked_at: "2026-12-15T19:30:00Z",
          progress_current: 1,
          progress_target: 1,
          rarity_percent: 6.2
        },
        {
          trophy_id: "vd-silver-1",
          title: "Apex Precision",
          description: "Chain 15 consecutive clean boost pads in one lap.",
          tier: "silver",
          unlocked: true,
          unlocked_at: "2026-12-14T20:10:00Z",
          progress_current: 15,
          progress_target: 15,
          rarity_percent: 27.4
        },
        {
          trophy_id: "vd-bronze-1",
          title: "Slipstream Rookie",
          description: "Finish your first Grand Prix cup in the top 3.",
          tier: "bronze",
          unlocked: true,
          unlocked_at: "2026-12-12T17:10:00Z",
          progress_current: 1,
          progress_target: 1,
          rarity_percent: 78.0
        },
        {
          trophy_id: "vd-bronze-2",
          title: "Track Architect",
          description: "Build and validate a custom circuit in the Track Editor.",
          tier: "bronze",
          unlocked: true,
          unlocked_at: "2026-12-13T14:22:00Z",
          progress_current: 1,
          progress_target: 1,
          rarity_percent: 49.6
        },
        {
          trophy_id: "vd-silver-2",
          title: "Hyperlink Cup",
          description: "Win all four tracks in the Hyperlink Championship.",
          tier: "silver",
          unlocked: false,
          unlocked_at: null,
          progress_current: 2,
          progress_target: 4,
          rarity_percent: 19.2
        },
        {
          trophy_id: "vd-gold-2",
          title: "Sub-Minute Run",
          description: "Set a lap time under 58 seconds on Orbital Spire.",
          tier: "gold",
          unlocked: false,
          unlocked_at: null,
          progress_current: 0,
          progress_target: 1,
          rarity_percent: 4.9,
          hidden: true
        },
        {
          trophy_id: "vd-bronze-3",
          title: "Clean Overdrive",
          description: "Finish a race using overdrive on every straight.",
          tier: "bronze",
          unlocked: false,
          unlocked_at: null,
          progress_current: 0,
          progress_target: 1,
          rarity_percent: 41.0
        },
        {
          trophy_id: "vd-bronze-4",
          title: "Photo Finish",
          description: "Win a race by less than 0.05 seconds.",
          tier: "bronze",
          unlocked: false,
          unlocked_at: null,
          progress_current: 0,
          progress_target: 1,
          rarity_percent: 22.8
        },
        {
          trophy_id: "vd-bronze-5",
          title: "Night Circuit",
          description: "Complete 10 races on midnight rain stages.",
          tier: "bronze",
          unlocked: false,
          unlocked_at: null,
          progress_current: 6,
          progress_target: 10,
          rarity_percent: 36.1
        }
      ]
    },
    "obsidian-protocol": {
      game_id: "obsidian-protocol",
      unlocked_count: 2,
      total_count: 8,
      trophies: [
        {
          trophy_id: "op-plat",
          title: "Ghost Operator",
          description: "Unlock all Obsidian Protocol trophies.",
          tier: "platinum",
          unlocked: false,
          unlocked_at: null,
          progress_current: 2,
          progress_target: 7,
          rarity_percent: 3.1
        },
        {
          trophy_id: "op-silver-1",
          title: "Silent Grid",
          description: "Bypass a level-3 security core without triggering alarms.",
          tier: "silver",
          unlocked: true,
          unlocked_at: "2026-12-01T13:52:00Z",
          progress_current: 1,
          progress_target: 1,
          rarity_percent: 28.4
        },
        {
          trophy_id: "op-bronze-1",
          title: "First Breach",
          description: "Complete the introductory infiltration contract.",
          tier: "bronze",
          unlocked: true,
          unlocked_at: "2026-11-30T21:18:00Z",
          progress_current: 1,
          progress_target: 1,
          rarity_percent: 86.2
        },
        {
          trophy_id: "op-gold-1",
          title: "Zero Trace",
          description: "Finish an entire campaign without a single detection.",
          tier: "gold",
          unlocked: false,
          unlocked_at: null,
          progress_current: 1,
          progress_target: 6,
          rarity_percent: 5.8,
          hidden: true
        },
        {
          trophy_id: "op-silver-2",
          title: "Co-op Extraction",
          description: "Extract cleanly with a partner on Hard difficulty.",
          tier: "silver",
          unlocked: false,
          unlocked_at: null,
          progress_current: 0,
          progress_target: 1,
          rarity_percent: 16.5
        },
        {
          trophy_id: "op-bronze-2",
          title: "Relay Tap",
          description: "Intercept 10 encrypted patrol comms.",
          tier: "bronze",
          unlocked: false,
          unlocked_at: null,
          progress_current: 4,
          progress_target: 10,
          rarity_percent: 52.0
        },
        {
          trophy_id: "op-bronze-3",
          title: "Blackout",
          description: "Cut substation power across an entire facility.",
          tier: "bronze",
          unlocked: false,
          unlocked_at: null,
          progress_current: 0,
          progress_target: 1,
          rarity_percent: 44.3
        },
        {
          trophy_id: "op-bronze-4",
          title: "Custom Script",
          description: "Run a custom mission macro in sandbox mode.",
          tier: "bronze",
          unlocked: false,
          unlocked_at: null,
          progress_current: 0,
          progress_target: 1,
          rarity_percent: 33.9
        }
      ]
    }
  };

  const screenshotsByGame: Record<string, ScreenshotView[]> = {
    "starlight-foundry": [
      {
        screenshot_id: "ss-sf-1",
        game_id: "starlight-foundry",
        file_path: "C:\\Games\\Peerdeck\\screenshots\\starlight-1.png",
        preview_url: buildDemoArtworkSvg(
          "Sector 4 Refinery",
          "Captured 2560x1440",
          "#071c33",
          "#104870",
          "#d4d8e2",
          true
        ),
        captured_at: "2026-12-16T21:40:00Z",
        width: 2560,
        height: 1440,
        size_bytes: 3_240_000,
        caption: "Main tritium loop running at 100 percent efficiency"
      },
      {
        screenshot_id: "ss-sf-2",
        game_id: "starlight-foundry",
        file_path: "C:\\Games\\Peerdeck\\screenshots\\starlight-2.png",
        preview_url: buildDemoArtworkSvg(
          "Eclipse Over Dock B",
          "Captured 2560x1440",
          "#14161e",
          "#2b3040",
          "#d4d8e2",
          true
        ),
        captured_at: "2026-12-15T23:12:00Z",
        width: 2560,
        height: 1440,
        size_bytes: 2_890_000,
        caption: "Solar array eclipse transition"
      }
    ],
    "vector-drift-zero": [
      {
        screenshot_id: "ss-vd-1",
        game_id: "vector-drift-zero",
        file_path: "C:\\Games\\Peerdeck\\screenshots\\vector-1.png",
        preview_url: buildDemoArtworkSvg(
          "Apex Ring Final Lap",
          "Captured 3840x2160",
          "#181a22",
          "#323746",
          "#d8dce6",
          true
        ),
        captured_at: "2026-12-15T19:33:00Z",
        width: 3840,
        height: 2160,
        size_bytes: 4_120_000,
        caption: "Photo finish at 812 km/h"
      }
    ]
  };

  const modsByGame: Record<string, GameModView[]> = {
    "starlight-foundry": [
      {
        mod_id: "mod-blueprint-pack",
        name: "Orbital Megabase Blueprints",
        version: "2.3.1",
        author: "KojiSato",
        description: "Adds 48 tileable smelter, rail intersection, and solar relay blueprints.",
        size_bytes: 42_000_000,
        enabled: true,
        installed: true,
        updated_at: "2026-12-11T10:00:00Z"
      },
      {
        mod_id: "mod-high-contrast-hud",
        name: "Telemetry HUD Pro",
        version: "1.1.0",
        author: "MarenL",
        description: "Crisp 4K throughput charts and power grid alerts.",
        size_bytes: 8_400_000,
        enabled: true,
        installed: true,
        updated_at: "2026-12-14T15:20:00Z"
      },
      {
        mod_id: "mod-deep-belt",
        name: "Deep Belt Expansion",
        version: "0.9.4",
        author: "IndieCommons",
        description: "New outer-rim ice asteroids and cryo-thruster tech tree.",
        size_bytes: 186_000_000,
        enabled: false,
        installed: true,
        updated_at: "2026-12-16T08:10:00Z"
      }
    ],
    "vector-drift-zero": [
      {
        mod_id: "mod-synth-ost",
        name: "Midnight Synthwave Trackpack",
        version: "1.0.2",
        author: "DevonB",
        description: "12 lossless adaptive soundtrack mixes reactive to boost velocity.",
        size_bytes: 124_000_000,
        enabled: true,
        installed: true,
        updated_at: "2026-12-10T18:00:00Z"
      }
    ]
  };

  const social: SocialStateView = {
    display_name: "David",
    node_id: "9f3a1c84d2e07b6154a90c2e8f1b73d5",
    friend_code:
      "iroh:9f3a1c84d2e07b6154a90c2e8f1b73d5642a0e8c91f4b7d2a3e5c6810f2d4b9a",
    friends: [
      {
        node_id: "a41f8e20c78349b1",
        display_name: "Alex",
        share_code: "iroh:a41f8e20c78349b1920e4a1f8c3d7b2190a4e8c2",
        status: "playing",
        current_game: "Hollywood Animal",
        last_seen_at: "2026-12-18T01:20:00Z",
        shared_games_count: 14,
        connection_type: "lan_direct"
      },
      {
        node_id: "d98b12f3a10467e2",
        display_name: "Mina",
        share_code: "iroh:d98b12f3a10467e2819b2c4d6e8f0a1234567890",
        status: "playing",
        current_game: "Starlight Foundry",
        last_seen_at: "2026-12-18T01:24:00Z",
        shared_games_count: 9,
        connection_type: "internet_direct"
      },
      {
        node_id: "77c04e19b28531d9",
        display_name: "Sora",
        share_code: "iroh:77c04e19b28531d945f2c8a1e7b309d41234abcd",
        status: "online",
        current_game: null,
        last_seen_at: "2026-12-18T01:15:00Z",
        shared_games_count: 6,
        connection_type: "encrypted_relay"
      },
      {
        node_id: "12f9b8c7d6e543a1",
        display_name: "Marcus",
        share_code: "iroh:12f9b8c7d6e543a109f8e7d6c5b4a3210fedcba9",
        status: "offline",
        current_game: null,
        last_seen_at: "2026-12-17T18:40:00Z",
        shared_games_count: 11,
        connection_type: "internet_direct"
      }
    ],
    circle: {
      circle_id: "circle-friday-squad",
      name: "Friday Night Squad",
      invite_code: "peerdeck-circle:friday9f3a1c84d2e07b61",
      max_members: 6,
      members: [
        {
          node_id: "9f3a1c84d2e07b6154a90c2e8f1b73d5",
          display_name: "David",
          role: "host",
          status: "online",
          current_game: null,
          joined_at: "2026-11-20T18:00:00Z"
        },
        {
          node_id: "a41f8e20c78349b1",
          display_name: "Alex",
          role: "member",
          status: "playing",
          current_game: "Hollywood Animal",
          joined_at: "2026-11-21T19:15:00Z"
        },
        {
          node_id: "d98b12f3a10467e2",
          display_name: "Mina",
          role: "member",
          status: "playing",
          current_game: "Starlight Foundry",
          joined_at: "2026-11-22T20:00:00Z"
        },
        {
          node_id: "77c04e19b28531d9",
          display_name: "Sora",
          role: "member",
          status: "online",
          current_game: null,
          joined_at: "2026-12-01T14:30:00Z"
        }
      ]
    }
  };

  const settings: AppSettings = {
    install_dir: "C:\\Games\\Peerdeck",
    seed_after_download: true,
    upload_limit_kbps: 0,
    download_limit_kbps: 0,
    max_seeding_ratio: 0,
    pause_downloads_while_playing: true,
    steamgriddb_api_key: "",
    autostart_minimized: true,
    unload_webview_on_close: true,
    prefer_dht_fallback: true,
    auto_capture_souvenirs: true,
    smart_repack_filter: true,
    preferred_repack_languages: ["english", "russian"],
    ui_language: "auto",
    auto_sync_external_sources: true,
    auto_sync_saves_on_exit: true,
    controller_glyph_style: "auto",
    gamepad_deadzone: 0.24,
    gamepad_swap_confirm_cancel: false
  };

  const shareInfo: ShareInfo = {
    active: true,
    share_url: "http://192.168.1.50:19420",
    internet_share_code:
      "iroh:9f3a1c84d2e07b6154a90c2e8f1b73d5642a0e8c91f4b7d2a3e5c6810f2d4b9a",
    iroh_online: true,
    lan_ip: "192.168.1.50",
    http_port: 19420,
    p2p_port: 51413,
    source_id: "local-demo01",
    shared_games_count: 1
  };

  const externalOptions: DemoExternalOption[] = [
    {
      option_id: "ext-hollow-signal-mirror",
      normalized_title: normalizeDemoTitle("Hollow Signal"),
      title: "Hollow Signal",
      source_id: "src-hydra-community",
      source_name: "Hydra Repack Index",
      download_key: "ext:src-hydra-community:hollow-signal-repack",
      raw_title: "Hollow Signal v2.1.0 Multi-Language Repack",
      protocol: "magnet",
      uri: "magnet:?xt=urn:btih:4c1f8b3a2e9d076c5b1a8e4f2d9c0a6e3b7d1f5a",
      file_size_text: "2.84 GB",
      file_size_bytes: 3_050_000_000,
      upload_date: "2026-12-11T10:00:00Z",
      genres: ["Adventure", "Puzzle", "Sci-Fi"],
      summary:
        "Atmospheric deep-sea sonar mystery where you decode drifting beacons and repair abandoned research rigs.",
      steam_app_id: null
    },
    {
      option_id: "ext-hollow-signal-direct",
      normalized_title: normalizeDemoTitle("Hollow Signal"),
      title: "Hollow Signal",
      source_id: "src-libre-arcade",
      source_name: "Libre Arcade Guild",
      download_key: "ext:src-libre-arcade:hollow-signal-direct",
      raw_title: "Hollow Signal v2.1.0 Direct Portable Mirror",
      protocol: "http",
      uri: "https://cdn.librearcade.example/releases/hollow-signal-2.1.0-portable.zip",
      file_size_text: "3.18 GB",
      file_size_bytes: 3_414_000_000,
      upload_date: "2026-12-12T15:20:00Z",
      genres: ["Adventure", "Puzzle", "Sci-Fi"],
      summary:
        "Atmospheric deep-sea sonar mystery where you decode drifting beacons and repair abandoned research rigs.",
      steam_app_id: null
    },
    {
      option_id: "ext-solstice-vanguard-1",
      normalized_title: normalizeDemoTitle("Solstice Vanguard"),
      title: "Solstice Vanguard",
      source_id: "src-hydra-community",
      source_name: "Hydra Repack Index",
      download_key: "ext:src-hydra-community:solstice-vanguard-1",
      raw_title: "Solstice Vanguard Deluxe Edition v1.08 Repack (Setup)",
      protocol: "magnet",
      uri: "magnet:?xt=urn:btih:aa1234bc5678de901234fa5678bc901234de5678",
      file_size_text: "42.6 GB",
      file_size_bytes: 45_741_000_000,
      upload_date: "2026-12-16T18:30:00Z",
      genres: ["Action", "RPG"],
      summary: "Open-world tactical action RPG across fractured orbital megastructures.",
      steam_app_id: 2410200
    },
    {
      option_id: "ext-solstice-vanguard-2",
      normalized_title: normalizeDemoTitle("Solstice Vanguard"),
      title: "Solstice Vanguard",
      source_id: "src-libre-arcade",
      source_name: "Libre Arcade Guild",
      download_key: "ext:src-libre-arcade:solstice-vanguard-2",
      raw_title: "Solstice Vanguard Direct Archive v1.08",
      protocol: "http",
      uri: "https://cdn.example/solstice-vanguard-1.08.zip",
      file_size_text: "48.1 GB",
      file_size_bytes: 51_646_000_000,
      upload_date: "2026-12-15T12:00:00Z",
      genres: ["Action", "RPG"],
      summary: "Open-world tactical action RPG across fractured orbital megastructures.",
      steam_app_id: 2410200
    },
    {
      option_id: "ext-solstice-vanguard-3",
      normalized_title: normalizeDemoTitle("Solstice Vanguard"),
      title: "Solstice Vanguard",
      source_id: "src-indie-commons",
      source_name: "Indie Commons Collective",
      download_key: "ext:src-indie-commons:solstice-vanguard-3",
      raw_title: "Solstice Vanguard Clean Portable v1.08",
      protocol: "magnet",
      uri: "magnet:?xt=urn:btih:aa9988bc5678de901234fa5678bc901234de5678",
      file_size_text: "44.2 GB",
      file_size_bytes: 47_459_000_000,
      upload_date: "2026-12-16T21:10:00Z",
      genres: ["Action", "RPG"],
      summary: "Open-world tactical action RPG across fractured orbital megastructures.",
      steam_app_id: 2410200
    },
    {
      option_id: "ext-iron-meridian",
      normalized_title: normalizeDemoTitle("Iron Meridian"),
      title: "Iron Meridian",
      source_id: "src-hydra-community",
      source_name: "Hydra Repack Index",
      download_key: "ext:src-hydra-community:iron-meridian",
      raw_title: "Iron Meridian Complete Repack (Setup) v2.4",
      protocol: "magnet",
      uri: "magnet:?xt=urn:btih:bb1234bc5678de901234fa5678bc901234de5678",
      file_size_text: "18.4 GB",
      file_size_bytes: 19_756_000_000,
      upload_date: "2026-12-14T09:15:00Z",
      genres: ["Strategy", "Simulation"],
      summary: "Continental railway engineering and logistics simulator with dynamic weather.",
      steam_app_id: 2410201
    },
    {
      option_id: "ext-nocturne-drift",
      normalized_title: normalizeDemoTitle("Nocturne Drift"),
      title: "Nocturne Drift",
      source_id: "src-hydra-community",
      source_name: "Hydra Repack Index",
      download_key: "ext:src-hydra-community:nocturne-drift",
      raw_title: "Nocturne Drift Portable Build v1.3",
      protocol: "http",
      uri: "https://cdn.example/nocturne-drift-1.3.zip",
      file_size_text: "6.2 GB",
      file_size_bytes: 6_657_000_000,
      upload_date: "2026-12-10T21:00:00Z",
      genres: ["Racing", "Arcade"],
      summary: "Midnight mountain pass time-attack racer with full controller telemetry.",
      steam_app_id: 2410202
    },
    {
      option_id: "ext-titan-horizon",
      normalized_title: normalizeDemoTitle("Titan Horizon"),
      title: "Titan Horizon",
      source_id: "src-hydra-community",
      source_name: "Hydra Repack Index",
      download_key: "ext:src-hydra-community:titan-horizon",
      raw_title: "Titan Horizon Complete Edition v2.1 Repack (Setup)",
      protocol: "magnet",
      uri: "magnet:?xt=urn:btih:cc1234bc5678de901234fa5678bc901234de5678",
      file_size_text: "68.5 GB",
      file_size_bytes: 73_551_000_000,
      upload_date: "2026-12-17T08:00:00Z",
      genres: ["Action", "Sci-Fi", "RPG"],
      summary: "Expansive orbital frontier RPG with seamless planetary drops and full DualSense haptics.",
      steam_app_id: 2410203
    }
  ];

  const installedModsByGame: Record<string, InstalledModView[]> = {
    "src-indie-commons::starlight-foundry": [
      {
        source_id: "src-indie-commons",
        game_id: "starlight-foundry",
        mod_id: "local-mod-hd-lighting",
        name: "HD Lighting Overhaul",
        version: "2.3.1",
        target_subdir: "data",
        enabled: true,
        install_path: "C:\\Games\\Peerdeck\\starlight-foundry\\data",
        file_count: 18,
        load_order: 0
      },
      {
        source_id: "src-indie-commons",
        game_id: "starlight-foundry",
        mod_id: "local-mod-minimal-hud",
        name: "Clean Minimal HUD",
        version: "1.4.0",
        target_subdir: "data",
        enabled: true,
        install_path: "C:\\Games\\Peerdeck\\starlight-foundry\\data",
        file_count: 9,
        load_order: 1
      },
      {
        source_id: "src-indie-commons",
        game_id: "starlight-foundry",
        mod_id: "local-mod-bugfix-pack",
        name: "Community Bugfix Pack",
        version: "1.9.2",
        target_subdir: "data/patches",
        enabled: false,
        install_path: "C:\\Games\\Peerdeck\\starlight-foundry\\data\\patches",
        file_count: 24,
        load_order: 2
      }
    ]
  };

  const modFilesByModId: Record<string, string[]> = {
    "local-mod-hd-lighting": [
      "data/shaders/lighting.cfg",
      "data/shaders/bloom_pass.glsl",
      "data/ui/hud_layout.json"
    ],
    "local-mod-minimal-hud": [
      "data/shaders/lighting.cfg",
      "data/ui/hud_layout.json",
      "data/ui/minimap.cfg"
    ],
    "local-mod-bugfix-pack": [
      "data/patches/belt_solver.lua",
      "data/ui/hud_layout.json"
    ]
  };

  const modProfilesByGame: Record<string, ModProfileView[]> = {
    "src-indie-commons::starlight-foundry": [
      {
        profile_id: "profile-vanilla-plus",
        source_id: "src-indie-commons",
        game_id: "starlight-foundry",
        name: "Vanilla+",
        enabled_mod_ids: ["local-mod-bugfix-pack"],
        mod_order: [
          "local-mod-bugfix-pack",
          "local-mod-hd-lighting",
          "local-mod-minimal-hud"
        ],
        updated_at: "2026-12-17T18:20:00Z"
      },
      {
        profile_id: "profile-visual-overhaul",
        source_id: "src-indie-commons",
        game_id: "starlight-foundry",
        name: "Visual Overhaul",
        enabled_mod_ids: ["local-mod-minimal-hud", "local-mod-hd-lighting"],
        mod_order: [
          "local-mod-minimal-hud",
          "local-mod-hd-lighting",
          "local-mod-bugfix-pack"
        ],
        updated_at: "2026-12-18T09:10:00Z"
      }
    ]
  };

  const chatMessagesByPeer: Record<string, ChatMessageView[]> = {
    d98b12f3a10467e2: [
      {
        message_id: "msg-mina-1",
        sender_node_id: "d98b12f3a10467e2",
        recipient_node_id: social.node_id,
        sender_display_name: "Mina",
        body: "Hey! Our Starlight Foundry co-op belt is live if you want to join tonight.",
        game_card: null,
        sent_at: "2026-12-18T01:12:00Z",
        is_self: false,
        delivered: true
      },
      {
        message_id: "msg-self-1",
        sender_node_id: social.node_id,
        recipient_node_id: "d98b12f3a10467e2",
        sender_display_name: social.display_name,
        body: "Sounds great, hopping on in 10 minutes!",
        game_card: null,
        sent_at: "2026-12-18T01:15:00Z",
        is_self: true,
        delivered: true
      },
      {
        message_id: "msg-mina-2",
        sender_node_id: "d98b12f3a10467e2",
        recipient_node_id: social.node_id,
        sender_display_name: "Mina",
        body: "Also seeding Hollow Signal v2.1.0 directly from my swarm node if you want to pull it.",
        game_card: {
          source_id: "src-indie-commons",
          game_id: "hollow-signal",
          title: "Hollow Signal",
          share_code: "iroh:d98b12f3a10467e2819b2c4d6e8f0a1234567890",
          cover_url: hollowCover
        },
        sent_at: "2026-12-18T01:22:00Z",
        is_self: false,
        delivered: true
      }
    ],
    a41f8e20c78349b1: [
      {
        message_id: "msg-alex-1",
        sender_node_id: "a41f8e20c78349b1",
        recipient_node_id: social.node_id,
        sender_display_name: "Alex",
        body: "LAN speed is flying tonight. Grabbed Vector Drift Zero in under 20 seconds.",
        game_card: null,
        sent_at: "2026-12-18T00:45:00Z",
        is_self: false,
        delivered: true
      }
    ]
  };

  const unreadChatByPeer: Record<string, number> = {
    d98b12f3a10467e2: 1
  };

  const storageDiagnostics: StorageDiagnosticsView = {
    cache_bytes: 184_500_000,
    saves_bytes: 62_400_000,
    screenshots_bytes: 248_900_000,
    temp_bytes: 312_400_000,
    total_overhead_bytes: 808_200_000
  };

  const solsticeCover = buildDemoArtworkSvg(
    "Solstice Vanguard",
    "Orbital Megastructure RPG",
    "#181a24",
    "#2e3448",
    "#d4d8e2",
    false
  );

  const wishlist: WishlistEntryView[] = [
    {
      normalized_title: normalizeDemoTitle("Solstice Vanguard"),
      title: "Solstice Vanguard",
      cover_url: solsticeCover,
      steam_app_id: 2410200,
      added_at: "2026-12-16T19:30:00Z"
    },
    {
      normalized_title: normalizeDemoTitle("Cinder Tactics"),
      title: "Cinder Tactics",
      cover_url: cinderCover,
      steam_app_id: null,
      added_at: "2026-12-17T08:15:00Z"
    }
  ];

  const gameUpdates: GameUpdateNoticeView[] = [
    {
      source_id: "src-indie-commons",
      game_id: "starlight-foundry",
      title: "Starlight Foundry",
      installed_at: "2026-12-10T14:22:00Z",
      latest_source_name: "Libre Arcade Guild",
      latest_raw_title: "Starlight Foundry v1.5.0 Build 20261220",
      latest_upload_date: "2026-12-20T16:40:00Z",
      normalized_title: normalizeDemoTitle("Starlight Foundry")
    }
  ];

  const lanPeers: LanPeerView[] = [
    {
      node_id: "lan-node-deck-01a8",
      display_name: "Living Room Deck",
      device_os: "SteamOS (Linux)",
      lan_addr: "192.168.1.42:19421",
      shared_games_count: 6,
      last_seen_at: new Date(Date.now() - 4000).toISOString(),
      is_friend: false,
      is_source_connected: false
    },
    {
      node_id: "lan-node-rig-9b22",
      display_name: "Studio Rig",
      device_os: "Windows 11",
      lan_addr: "192.168.1.88:19421",
      shared_games_count: 11,
      last_seen_at: new Date(Date.now() - 9000).toISOString(),
      is_friend: true,
      is_source_connected: false
    }
  ];

  const pendingSaveConflicts: SaveConflictView[] = [];
  const downloadSchedule: DownloadScheduleSettings = {
    schedule_enabled: false,
    start_hour: 1,
    end_hour: 7,
    off_peak_download_kbps: 0,
    pause_on_battery: true,
    after_queue_action: "none"
  };

  return {
    sources,
    games,
    externalOptions,
    hydratedMeta: {},
    installed,
    downloads,
    settings,
    shareInfo,
    libraryFolders,
    propertiesByGame,
    uploadPeers,
    saveBackupsByGame,
    lastRestoredBackupByGame: {},
    trophiesByGame,
    screenshotsByGame,
    modsByGame,
    installedModsByGame,
    modFilesByModId,
    modProfilesByGame,
    chatMessagesByPeer,
    unreadChatByPeer,
    social,
    autostartEnabled: true,
    storageDiagnostics,
    wishlist,
    gameUpdates,
    lanPeers,
    pendingTransferOffers: [],
    pendingSaveConflicts,
    downloadSchedule,
    pendingCountdownSecs: null,
    moonlightStatus: {
      installed: true,
      executable_path: "/Applications/Moonlight.app/Contents/MacOS/Moonlight",
      default_host: "192.168.1.42"
    },
    demoStartedAtMs: Date.now() - 4_320_000,
    sqliteDbBytes: 6_840_000,
    sqliteWalBytes: 1_520_000,
    controllers: [
      {
        id: "demo-dualsense-1",
        name: "DualSense Wireless Controller",
        controller_type: "dualsense",
        battery_percent: 82,
        is_charging: false,
        is_wired: false
      }
    ],
    activityFeed: [
      {
        id: 104,
        event_kind: "trophy_unlocked",
        game_id: "starlight-foundry",
        game_title: "Starlight Foundry",
        detail: "Orbital Logistics Master (Gold)",
        created_at: new Date(Date.now() - 22 * 60_000).toISOString()
      },
      {
        id: 103,
        event_kind: "game_played",
        game_id: "vector-drift-zero",
        game_title: "Vector Drift Zero",
        detail: "1h 15m session recorded",
        created_at: new Date(Date.now() - 3 * 3_600_000).toISOString()
      },
      {
        id: 102,
        event_kind: "mod_installed",
        game_id: "starlight-foundry",
        game_title: "Starlight Foundry",
        detail: "Telemetry HUD Pro v1.1.0",
        created_at: new Date(Date.now() - 19 * 3_600_000).toISOString()
      },
      {
        id: 101,
        event_kind: "game_installed",
        game_id: "starlight-foundry",
        game_title: "Starlight Foundry",
        detail: "v1.4.2 verified by 3 curators",
        created_at: new Date(Date.now() - 46 * 3_600_000).toISOString()
      }
    ],
    lastNetworkProbe: null
  };
}

let demoStore: DemoStore | null = null;

function getDemoStore(): DemoStore {
  if (!demoStore) {
    demoStore = createInitialDemoStore();
  }
  return demoStore;
}

function toCatalogEntry(detail: GameDetailView): CatalogEntryView {
  return {
    source_id: detail.source_id,
    source_name: detail.source_name,
    game_id: detail.game_id,
    title: detail.title,
    version: detail.version,
    platform: detail.platform,
    summary: detail.summary,
    genres: detail.genres,
    license: detail.license,
    cover_url: detail.cover_url,
    hero_url: detail.hero_url ?? null,
    total_size_bytes: detail.total_size_bytes,
    trust_status: detail.trust_status,
    valid_attestations: detail.valid_attestations,
    required_attestations: detail.required_attestations,
    curators: detail.curators,
    revoked: detail.revoked,
    installed: detail.installed
  };
}

export async function listSources(): Promise<SourceView[]> {
  if (isTauriRuntime()) {
    return invoke<SourceView[]>("list_sources");
  }
  return [...getDemoStore().sources];
}

export async function addSourceIroh(code: string): Promise<SourceView> {
  if (isTauriRuntime()) {
    return invoke<SourceView>("add_source_iroh", { code });
  }
  const store = getDemoStore();
  const normalized = code.trim().replace(/^opendepot:\/\//, "").replace(/^iroh:/, "");
  const created: SourceView = {
    source_id: `src-iroh-${Date.now()}`,
    name: `Friend PC (${normalized.slice(0, 8)})`,
    description: "Connected directly over encrypted QUIC Internet P2P.",
    seq: 1,
    expires_at: "2027-12-31T00:00:00Z",
    https_mirrors: [],
    dht_public_key: null,
    iroh_node_id: normalized,
    quorum_required: 1,
    curators_total: 1,
    last_synced_at: new Date().toISOString(),
    transport_used: "Internet P2P",
    entry_count: 0
  };
  store.sources = [created, ...store.sources];
  return created;
}

export async function addSourceHttps(url: string): Promise<SourceView> {
  if (isTauriRuntime()) {
    return invoke<SourceView>("add_source_https", { url });
  }
  const store = getDemoStore();
  const host = url.replace(/^https?:\/\//, "").split("/")[0] || "custom-source";
  const isExternalJson = /\.json($|\?)/i.test(url) || /hydra/i.test(url);
  const sourceId = `src-${Date.now()}`;
  const created: SourceView = {
    source_id: sourceId,
    name: isExternalJson ? `${host} Index` : host,
    description: isExternalJson
      ? `External JSON index loaded from ${url}`
      : `Subscribed via HTTPS mirror ${url}`,
    seq: 1,
    expires_at: "2027-12-31T00:00:00Z",
    https_mirrors: [url],
    dht_public_key: null,
    iroh_node_id: null,
    quorum_required: isExternalJson ? 0 : 2,
    curators_total: isExternalJson ? 0 : 2,
    last_synced_at: new Date().toISOString(),
    transport_used: isExternalJson ? "HTTPS JSON" : "HTTPS",
    entry_count: isExternalJson ? 1 : 0,
    source_kind: isExternalJson ? "external_json" : "peerdeck"
  };
  if (isExternalJson) {
    store.externalOptions.push({
      option_id: `ext-${sourceId}-1`,
      normalized_title: normalizeDemoTitle("Atlas Signal"),
      title: "Atlas Signal",
      source_id: sourceId,
      source_name: created.name,
      download_key: `ext:${sourceId}:atlas-signal`,
      raw_title: "Atlas Signal Definitive Build v1.2",
      protocol: "magnet",
      uri: "magnet:?xt=urn:btih:cc1234bc5678de901234fa5678bc901234de5678",
      file_size_text: "9.4 GB",
      file_size_bytes: 10_093_000_000,
      upload_date: new Date().toISOString(),
      genres: ["Adventure", "Sci-Fi"],
      summary: "Deep-space relay expedition imported from an external JSON source.",
      steam_app_id: null
    });
  }
  store.sources = [created, ...store.sources];
  return created;
}

export async function addSourceDht(
  publicKey: string,
  salt?: string
): Promise<SourceView> {
  if (isTauriRuntime()) {
    return invoke<SourceView>("add_source_dht", {
      publicKey,
      salt: salt && salt.trim().length > 0 ? salt.trim() : null
    });
  }
  const store = getDemoStore();
  const label = salt && salt.trim().length > 0 ? `DHT Feed (${salt.trim()})` : "DHT Source";
  const created: SourceView = {
    source_id: `src-dht-${Date.now()}`,
    name: label,
    description: "Subscribed directly over BitTorrent Mainline DHT BEP 44 mutable item.",
    seq: 1,
    expires_at: "2027-12-31T00:00:00Z",
    https_mirrors: [],
    dht_public_key: publicKey,
    iroh_node_id: null,
    quorum_required: 2,
    curators_total: 3,
    last_synced_at: new Date().toISOString(),
    transport_used: "DHT BEP 44",
    entry_count: 0
  };
  store.sources = [created, ...store.sources];
  return created;
}

export async function removeSource(sourceId: string): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>("remove_source", { sourceId });
  }
  const store = getDemoStore();
  store.sources = store.sources.filter((item) => item.source_id !== sourceId);
  store.games = store.games.filter((item) => item.source_id !== sourceId);
  store.externalOptions = store.externalOptions.filter(
    (item) => item.source_id !== sourceId
  );
}

export async function syncSource(sourceId: string): Promise<SyncResult> {
  if (isTauriRuntime()) {
    return invoke<SyncResult>("sync_source", { sourceId });
  }
  const store = getDemoStore();
  const source = store.sources.find((item) => item.source_id === sourceId);
  if (!source) {
    throw new Error("Source not found");
  }
  source.seq += 1;
  source.last_synced_at = new Date().toISOString();
  return {
    source_id: source.source_id,
    source_name: source.name,
    seq: source.seq,
    transport_used: source.transport_used,
    entry_count: source.entry_count,
    updated: true,
    message: `Synced sequence ${source.seq} via ${source.transport_used}`
  };
}

export async function syncAllSources(): Promise<SyncResult[]> {
  if (isTauriRuntime()) {
    return invoke<SyncResult[]>("sync_all_sources");
  }
  const store = getDemoStore();
  const results: SyncResult[] = [];
  for (const source of store.sources) {
    source.seq += 1;
    source.last_synced_at = new Date().toISOString();
    results.push({
      source_id: source.source_id,
      source_name: source.name,
      seq: source.seq,
      transport_used: source.transport_used,
      entry_count: source.entry_count,
      updated: true,
      message: `Synced sequence ${source.seq} via ${source.transport_used}`
    });
  }
  return results;
}

export async function listCatalog(filters?: {
  query?: string;
  genre?: string;
  sourceId?: string;
}): Promise<CatalogEntryView[]> {
  if (isTauriRuntime()) {
    return invoke<CatalogEntryView[]>("list_catalog", {
      query: filters?.query ?? null,
      genre: filters?.genre ?? null,
      sourceId: filters?.sourceId ?? null
    });
  }
  const store = getDemoStore();
  const q = filters?.query?.trim().toLowerCase() ?? "";
  return store.games
    .filter((game) => {
      if (filters?.sourceId && game.source_id !== filters.sourceId) {
        return false;
      }
      if (filters?.genre && !game.genres.includes(filters.genre)) {
        return false;
      }
      if (q.length > 0) {
        const haystack = `${game.title} ${game.summary} ${game.genres.join(" ")} ${game.source_name}`.toLowerCase();
        return haystack.includes(q);
      }
      return true;
    })
    .map(toCatalogEntry);
}

export async function getGameDetail(
  sourceId: string,
  gameId: string
): Promise<GameDetailView> {
  if (isTauriRuntime()) {
    return invoke<GameDetailView>("get_game_detail", { sourceId, gameId });
  }
  const store = getDemoStore();
  const found = store.games.find(
    (item) => item.source_id === sourceId && item.game_id === gameId
  );
  if (!found) {
    throw new Error("Game not found in catalog");
  }
  return { ...found };
}

export async function listInstalledGames(): Promise<InstalledGameView[]> {
  if (isTauriRuntime()) {
    return invoke<InstalledGameView[]>("list_installed_games");
  }
  const store = getDemoStore();
  return store.installed.map((item) => {
    const modKey = `${item.source_id}::${item.game_id}`;
    const modsList = store.installedModsByGame[modKey];
    return {
      ...item,
      collections: item.collections ? [...item.collections] : [],
      installed_mods_count: modsList ? modsList.length : (item.installed_mods_count ?? 0)
    };
  });
}

export async function installGame(
  sourceId: string,
  gameId: string,
  targetFolderId?: string | null
): Promise<DownloadView> {
  if (isTauriRuntime()) {
    return invoke<DownloadView>("install_game", {
      sourceId,
      gameId,
      targetFolderId: targetFolderId ?? null
    });
  }
  const store = getDemoStore();
  const existing = store.downloads.find(
    (dl) => dl.source_id === sourceId && dl.game_id === gameId
  );
  if (existing) {
    return { ...existing };
  }
  const game = store.games.find(
    (item) => item.source_id === sourceId && item.game_id === gameId
  );
  if (!game) {
    throw new Error("Game not found");
  }
  if (game.revoked || game.trust_status === "revoked") {
    throw new Error("Cannot install a revoked release");
  }
  const chosenFolder =
    store.libraryFolders.find((f) => f.folder_id === targetFolderId) ??
    store.libraryFolders.find((f) => f.is_default) ??
    store.libraryFolders[0];
  const download: DownloadView = {
    download_id: `dl-${game.game_id}-${Date.now()}`,
    source_id: game.source_id,
    game_id: game.game_id,
    title: game.title,
    version: game.version,
    state: "downloading",
    progress_percent: 12,
    downloaded_bytes: Math.floor(game.total_size_bytes * 0.12),
    total_bytes: game.total_size_bytes,
    download_speed_bps: 22_400_000,
    upload_speed_bps: 1_100_000,
    peers: 19,
    error_message: null,
    connection_type: "internet_direct",
    target_folder_id: chosenFolder?.folder_id ?? null
  };
  store.downloads = [download, ...store.downloads];
  return download;
}

export async function uninstallGame(
  sourceId: string,
  gameId: string
): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>("uninstall_game", { sourceId, gameId });
  }
  const store = getDemoStore();
  const target = store.installed.find(
    (item) => item.source_id === sourceId && item.game_id === gameId
  );
  store.installed = store.installed.filter(
    (item) => !(item.source_id === sourceId && item.game_id === gameId)
  );
  if (target?.folder_id) {
    const folder = store.libraryFolders.find((f) => f.folder_id === target.folder_id);
    if (folder) {
      folder.peerdeck_bytes = Math.max(0, folder.peerdeck_bytes - target.size_bytes);
      folder.free_bytes += target.size_bytes;
      folder.game_count = Math.max(0, folder.game_count - 1);
    }
  }
  const game = store.games.find(
    (item) => item.source_id === sourceId && item.game_id === gameId
  );
  if (game) {
    game.installed = false;
  }
}

export async function launchGame(
  sourceId: string,
  gameId: string
): Promise<LaunchResult> {
  if (isTauriRuntime()) {
    return invoke<LaunchResult>("launch_game", { sourceId, gameId });
  }
  const store = getDemoStore();
  const game = store.installed.find(
    (item) => item.source_id === sourceId && item.game_id === gameId
  );
  if (!game) {
    throw new Error("Game is not installed");
  }
  if (game.trust_status === "revoked") {
    return {
      game_id: gameId,
      launched: false,
      pid: null,
      message:
        game.revocation_reason ??
        "Launch blocked because this release has been revoked."
    };
  }
  game.last_played_at = new Date().toISOString();
  return {
    game_id: gameId,
    launched: true,
    pid: 48210,
    message: `Launched ${game.title} (${game.version})`
  };
}

export async function verifyGameFiles(
  sourceId: string,
  gameId: string
): Promise<VerifyResult> {
  if (isTauriRuntime()) {
    return invoke<VerifyResult>("verify_game_files", { sourceId, gameId });
  }
  const store = getDemoStore();
  const game = store.installed.find(
    (item) => item.source_id === sourceId && item.game_id === gameId
  );
  return {
    game_id: gameId,
    ok: true,
    files_checked: 184,
    corrupted_files: [],
    missing_files: [],
    message: `All 184 files matched BLAKE3 manifest hashes for ${game?.title ?? gameId}.`
  };
}

export async function verifyAllGameFiles(
  sourceId: string,
  gameId: string
): Promise<VerifyResult> {
  if (isTauriRuntime()) {
    return invoke<VerifyResult>("verify_all_game_files", { sourceId, gameId });
  }
  const store = getDemoStore();
  const game = store.installed.find(
    (item) => item.source_id === sourceId && item.game_id === gameId
  );
  return {
    game_id: gameId,
    ok: true,
    files_checked: 428,
    corrupted_files: [],
    missing_files: [],
    message: `Deep BLAKE3 check verified all 428 files for ${game?.title ?? gameId}.`
  };
}

export async function openGameFolder(
  sourceId: string,
  gameId: string
): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>("open_game_folder", { sourceId, gameId });
  }
}

export async function listDownloads(): Promise<DownloadView[]> {
  if (isTauriRuntime()) {
    return invoke<DownloadView[]>("list_downloads");
  }
  return [...getDemoStore().downloads];
}

export async function pauseDownload(downloadId: string): Promise<DownloadView> {
  if (isTauriRuntime()) {
    return invoke<DownloadView>("pause_download", { downloadId });
  }
  const store = getDemoStore();
  const dl = store.downloads.find((item) => item.download_id === downloadId);
  if (!dl) {
    throw new Error("Download not found");
  }
  dl.state = "paused";
  dl.download_speed_bps = 0;
  dl.upload_speed_bps = 0;
  return { ...dl };
}

export async function resumeDownload(downloadId: string): Promise<DownloadView> {
  if (isTauriRuntime()) {
    return invoke<DownloadView>("resume_download", { downloadId });
  }
  const store = getDemoStore();
  const dl = store.downloads.find((item) => item.download_id === downloadId);
  if (!dl) {
    throw new Error("Download not found");
  }
  dl.state = dl.progress_percent >= 100 ? "seeding" : "downloading";
  dl.download_speed_bps = dl.state === "downloading" ? 16_500_000 : 0;
  dl.upload_speed_bps = 1_200_000;
  return { ...dl };
}

export async function cancelDownload(downloadId: string): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>("cancel_download", { downloadId });
  }
  const store = getDemoStore();
  store.downloads = store.downloads.filter((item) => item.download_id !== downloadId);
}

export async function cancelAndRemoveDownload(downloadId: string): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>("cancel_and_remove_download", { downloadId });
  }
  const store = getDemoStore();
  store.downloads = store.downloads.filter((item) => item.download_id !== downloadId);
}

export async function setDownloadPriority(
  downloadId: string,
  priority: "high" | "normal"
): Promise<DownloadView[]> {
  if (isTauriRuntime()) {
    return invoke<DownloadView[]>("set_download_priority", {
      downloadId,
      priority
    });
  }
  const store = getDemoStore();
  const target = store.downloads.find((item) => item.download_id === downloadId);
  if (!target) {
    throw new Error("Download not found");
  }
  target.priority = priority === "high" ? 10 : 0;
  store.downloads.sort((a, b) => {
    const aActive =
      a.state === "downloading" ||
      a.state === "queued" ||
      a.state === "verifying" ||
      a.state === "installing" ||
      a.state === "paused" ||
      a.state === "error"
        ? 1
        : 0;
    const bActive =
      b.state === "downloading" ||
      b.state === "queued" ||
      b.state === "verifying" ||
      b.state === "installing" ||
      b.state === "paused" ||
      b.state === "error"
        ? 1
        : 0;
    if (bActive !== aActive) {
      return bActive - aActive;
    }
    const prioDiff = (b.priority ?? 0) - (a.priority ?? 0);
    if (prioDiff !== 0) {
      return prioDiff;
    }
    return 0;
  });
  return store.downloads.map((item) => ({ ...item }));
}

export async function pauseAllDownloads(): Promise<DownloadView[]> {
  if (isTauriRuntime()) {
    return invoke<DownloadView[]>("pause_all_downloads");
  }
  const store = getDemoStore();
  for (const item of store.downloads) {
    if (item.state === "downloading" || item.state === "queued") {
      item.state = "paused";
      item.download_speed_bps = 0;
      item.upload_speed_bps = 0;
    }
  }
  return store.downloads.map((item) => ({ ...item }));
}

export async function resumeAllDownloads(): Promise<DownloadView[]> {
  if (isTauriRuntime()) {
    return invoke<DownloadView[]>("resume_all_downloads");
  }
  const store = getDemoStore();
  let resumedFirst = false;
  for (const item of store.downloads) {
    if (item.state === "paused") {
      if (item.progress_percent >= 100) {
        item.state = "seeding";
        item.download_speed_bps = 0;
        item.upload_speed_bps = 1_200_000;
      } else if (!resumedFirst) {
        item.state = "downloading";
        item.download_speed_bps = 16_500_000;
        item.upload_speed_bps = 1_200_000;
        resumedFirst = true;
      } else {
        item.state = "queued";
        item.download_speed_bps = 0;
        item.upload_speed_bps = 0;
      }
    }
  }
  return store.downloads.map((item) => ({ ...item }));
}

export async function moveDownloadInQueue(
  downloadId: string,
  direction: "up" | "down"
): Promise<DownloadView[]> {
  if (isTauriRuntime()) {
    return invoke<DownloadView[]>("move_download_in_queue", {
      downloadId,
      direction
    });
  }
  const store = getDemoStore();
  const bucketOf = (item: DownloadView): string | null => {
    const isHigh = (item.priority ?? 0) > 0;
    if (item.state === "downloading" || item.state === "queued") {
      return isHigh ? "activeHigh" : "activeNormal";
    }
    if (item.state === "paused") {
      return isHigh ? "pausedHigh" : "pausedNormal";
    }
    return null;
  };
  const target = store.downloads.find((item) => item.download_id === downloadId);
  const targetBucket = target ? bucketOf(target) : null;
  if (!targetBucket) {
    return store.downloads.map((item) => ({ ...item }));
  }
  const queueableIndices: number[] = [];
  for (let i = 0; i < store.downloads.length; i += 1) {
    if (bucketOf(store.downloads[i]) === targetBucket) {
      queueableIndices.push(i);
    }
  }
  const pos = queueableIndices.findIndex(
    (idx) => store.downloads[idx].download_id === downloadId
  );
  if (pos === -1) {
    return store.downloads.map((item) => ({ ...item }));
  }
  const swapPos = direction === "up" ? pos - 1 : pos + 1;
  if (swapPos < 0 || swapPos >= queueableIndices.length) {
    return store.downloads.map((item) => ({ ...item }));
  }
  const idxA = queueableIndices[pos];
  const idxB = queueableIndices[swapPos];
  const temp = store.downloads[idxA];
  store.downloads[idxA] = store.downloads[idxB];
  store.downloads[idxB] = temp;
  const isHighTier = targetBucket.endsWith("High");
  queueableIndices.forEach((dlIdx, orderPos) => {
    store.downloads[dlIdx].priority = isHighTier
      ? (queueableIndices.length - orderPos) * 10
      : -orderPos;
  });
  return store.downloads.map((item) => ({ ...item }));
}

export async function getAlternativeMirrors(
  downloadId: string
): Promise<StoreReleaseOptionView[]> {
  if (isTauriRuntime()) {
    return invoke<StoreReleaseOptionView[]>("get_alternative_mirrors", {
      downloadId
    });
  }
  const store = getDemoStore();
  const dl = store.downloads.find((item) => item.download_id === downloadId);
  if (!dl) {
    return [];
  }
  const norm = normalizeDemoTitle(dl.title);
  const mirrors: StoreReleaseOptionView[] = [];
  const seen = new Set<string>();

  for (const game of store.games) {
    if (normalizeDemoTitle(game.title) !== norm || game.source_id === dl.source_id) {
      continue;
    }
    const optionId = `pd:${game.source_id}:${game.game_id}`;
    if (seen.has(optionId)) {
      continue;
    }
    seen.add(optionId);
    mirrors.push({
      option_id: optionId,
      source_id: game.source_id,
      source_name: game.source_name,
      game_id: game.game_id,
      download_key: null,
      raw_title: `${game.title} v${game.version}`,
      trust_status: game.trust_status,
      protocol: "peerdeck_swarm",
      uri: game.infohash,
      uri_index: 0,
      file_size_text: formatBytes(game.total_size_bytes),
      file_size_bytes: game.total_size_bytes,
      upload_date: game.release_date
    });
  }

  for (const ext of store.externalOptions) {
    if (ext.normalized_title !== norm || ext.source_id === dl.source_id) {
      continue;
    }
    if (seen.has(ext.option_id)) {
      continue;
    }
    seen.add(ext.option_id);
    mirrors.push({
      option_id: ext.option_id,
      source_id: ext.source_id,
      source_name: ext.source_name,
      game_id: null,
      download_key: ext.download_key,
      raw_title: ext.raw_title,
      trust_status: "external",
      protocol: ext.protocol,
      uri: ext.uri,
      uri_index: 0,
      file_size_text: ext.file_size_text,
      file_size_bytes: ext.file_size_bytes,
      upload_date: ext.upload_date
    });
  }

  if (mirrors.length === 0) {
    const baseSize = dl.total_bytes > 0 ? dl.total_bytes : 3_200_000_000;
    mirrors.push(
      {
        option_id: `mirror-magnet-${dl.download_id}`,
        source_id: "src-hydra-community",
        source_name: "Hydra Repack Index",
        game_id: null,
        download_key: `ext:src-hydra-community:${dl.game_id}-mirror`,
        raw_title: `${dl.title} v${dl.version} Multi-Language Repack`,
        trust_status: "external",
        protocol: "magnet",
        uri: "magnet:?xt=urn:btih:4c1f8b3a2e9d076c5b1a8e4f2d9c0a6e3b7d1f5a",
        uri_index: 0,
        file_size_text: formatBytes(Math.round(baseSize * 0.9)),
        file_size_bytes: Math.round(baseSize * 0.9),
        upload_date: "2026-12-16T10:00:00Z"
      },
      {
        option_id: `mirror-http-${dl.download_id}`,
        source_id: "src-libre-arcade",
        source_name: "Libre Arcade Guild",
        game_id: null,
        download_key: `ext:src-libre-arcade:${dl.game_id}-direct`,
        raw_title: `${dl.title} v${dl.version} Clean Portable Build`,
        trust_status: "external",
        protocol: "http",
        uri: `https://cdn.librearcade.example/releases/${dl.game_id}-portable.zip`,
        uri_index: 0,
        file_size_text: formatBytes(baseSize),
        file_size_bytes: baseSize,
        upload_date: "2026-12-17T08:00:00Z"
      }
    );
  }

  return mirrors;
}

export async function switchDownloadMirror(
  downloadId: string,
  newUri: string,
  newSourceId: string,
  newSourceName: string
): Promise<DownloadView> {
  if (isTauriRuntime()) {
    return invoke<DownloadView>("switch_download_mirror", {
      downloadId,
      newUri,
      newSourceId,
      newSourceName
    });
  }
  const store = getDemoStore();
  const dl = store.downloads.find((item) => item.download_id === downloadId);
  if (!dl) {
    throw new Error("Download not found");
  }
  dl.source_id = newSourceId;
  dl.state = "downloading";
  dl.error_message = null;
  dl.download_speed_bps = 24_600_000;
  dl.peers = Math.max(dl.peers, 34);
  dl.connection_type = newUri.startsWith("http")
    ? "http_seed"
    : "internet_direct";
  return { ...dl };
}

export async function getSettings(): Promise<AppSettings> {
  if (isTauriRuntime()) {
    return invoke<AppSettings>("get_settings");
  }
  return { ...getDemoStore().settings };
}

export async function updateSettings(settings: AppSettings): Promise<AppSettings> {
  if (isTauriRuntime()) {
    return invoke<AppSettings>("update_settings", { settings });
  }
  const store = getDemoStore();
  const rawDeadzone = settings.gamepad_deadzone;
  const clampedDeadzone =
    typeof rawDeadzone === "number" && Number.isFinite(rawDeadzone)
      ? Math.min(0.5, Math.max(0.1, Number(rawDeadzone.toFixed(2))))
      : (store.settings.gamepad_deadzone ?? 0.24);
  store.settings = {
    ...store.settings,
    ...settings,
    controller_glyph_style:
      settings.controller_glyph_style ??
      store.settings.controller_glyph_style ??
      "auto",
    gamepad_deadzone: clampedDeadzone,
    gamepad_swap_confirm_cancel: Boolean(
      settings.gamepad_swap_confirm_cancel ??
        store.settings.gamepad_swap_confirm_cancel ??
        false
    )
  };
  return { ...store.settings };
}

export async function getDaemonStatus(): Promise<DaemonStatus> {
  if (isTauriRuntime()) {
    return invoke<DaemonStatus>("get_daemon_status");
  }
  const store = getDemoStore();
  return {
    running: true,
    tray_active: true,
    unload_webview_on_close: store.settings.unload_webview_on_close,
    dht_nodes: 142
  };
}

export async function subscribeDownloads(
  handler: (downloads: DownloadView[]) => void
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<DownloadView[]>("downloads-updated", (event) => {
      handler(event.payload);
    });
  }
  return () => {};
}

export async function subscribeSources(
  handler: (sources: SourceView[]) => void
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<SourceView[]>("sources-updated", (event) => {
      handler(event.payload);
    });
  }
  return () => {};
}

export async function subscribeLibrary(
  handler: (library: InstalledGameView[]) => void
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<InstalledGameView[]>("library-updated", (event) => {
      handler(event.payload);
    });
  }
  return () => {};
}

export async function subscribeTrophyUnlocked(
  handler: (payload: { gameTitle: string; trophy: TrophyView }) => void
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<{
      gameTitle?: string;
      game_title?: string;
      trophy: TrophyView;
    }>("trophy-unlocked", (event) => {
      handler({
        gameTitle: event.payload.gameTitle ?? event.payload.game_title ?? "Game",
        trophy: event.payload.trophy
      });
    });
  }
  return () => {};
}

export async function subscribeChatMessageReceived(
  handler: (message: ChatMessageView) => void
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<ChatMessageView>("chat-message-received", (event) => {
      handler(event.payload);
    });
  }
  return () => {};
}

export async function subscribeUnreadChatUpdated(
  handler: (counts: UnreadChatCountsView) => void
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<UnreadChatCountsView>("unread-chat-updated", (event) => {
      handler(event.payload);
    });
  }
  return () => {};
}

export async function subscribeSaveConflictDetected(
  handler: (conflict: SaveConflictView) => void
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<SaveConflictView>("save-conflict-detected", (event) => {
      handler(event.payload);
    });
  }
  return () => {};
}

export async function pickFolder(): Promise<string | null> {
  if (isTauriRuntime()) {
    return invoke<string | null>("pick_folder");
  }
  return "E:\\Games\\CyberDrifter";
}

export async function pickImageFile(): Promise<string | null> {
  if (isTauriRuntime()) {
    return invoke<string | null>("pick_image_file");
  }
  return "C:\\Users\\David\\Pictures\\custom-cover.png";
}

export async function scanGameFolder(folderPath: string): Promise<FolderScanResult> {
  if (isTauriRuntime()) {
    return invoke<FolderScanResult>("scan_game_folder", { folderPath });
  }
  const clean = folderPath.trim().replace(/\\/g, "/");
  const segments = clean.split("/").filter(Boolean);
  const title = segments[segments.length - 1] || "Local Game";
  const slug =
    title
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-+|-+$/g, "") || "local-game";
  return {
    folder_path: clean,
    suggested_title: title,
    suggested_game_id: slug,
    platform: "windows-x64",
    total_size_bytes: 4_850_000_000,
    file_count: 312,
    executables: [`${title}.exe`, "Binaries/Win64/Game-Shipping.exe"]
  };
}

export async function scanGamesRoot(rootPath: string): Promise<BulkScanResult> {
  if (isTauriRuntime()) {
    return invoke<BulkScanResult>("scan_games_root", { rootPath });
  }
  const base = rootPath.trim().replace(/\\/g, "/").replace(/\/+$/, "") || "E:/Games";
  return {
    root_path: base,
    games: [
      {
        folder_path: `${base}/Hollywood Animal`,
        suggested_title: "Hollywood Animal",
        suggested_game_id: "hollywood-animal",
        platform: "windows-x64",
        total_size_bytes: 6_420_000_000,
        file_count: 842,
        executables: ["HollywoodAnimal.exe", "CrashReporter.exe"]
      },
      {
        folder_path: `${base}/CyberDrifter`,
        suggested_title: "CyberDrifter",
        suggested_game_id: "cyberdrifter",
        platform: "windows-x64",
        total_size_bytes: 4_850_000_000,
        file_count: 312,
        executables: ["CyberDrifter.exe", "Binaries/Win64/CyberDrifter-Shipping.exe"]
      },
      {
        folder_path: `${base}/Solaris Tactics`,
        suggested_title: "Solaris Tactics",
        suggested_game_id: "solaris-tactics",
        platform: "windows-x64",
        total_size_bytes: 2_910_000_000,
        file_count: 218,
        executables: ["SolarisTactics.exe"]
      }
    ]
  };
}

export async function addLocalGame(
  request: AddLocalGameRequest
): Promise<CatalogEntryView> {
  if (isTauriRuntime()) {
    return invoke<CatalogEntryView>("add_local_game", { request });
  }
  const store = getDemoStore();
  const sourceId = store.shareInfo.source_id;
  const sourceName = `Local Share (${store.shareInfo.lan_ip})`;

  if (!store.sources.some((s) => s.source_id === sourceId)) {
    store.sources = [
      {
        source_id: sourceId,
        name: sourceName,
        description: `Personal Peerdeck library shared directly over Internet P2P and LAN from ${store.shareInfo.lan_ip}`,
        seq: 1,
        expires_at: "2027-12-31T00:00:00Z",
        https_mirrors: [store.shareInfo.share_url],
        dht_public_key: null,
        iroh_node_id: store.shareInfo.internet_share_code.replace(/^iroh:/, "") || null,
        quorum_required: 1,
        curators_total: 1,
        last_synced_at: new Date().toISOString(),
        transport_used: "Internet P2P",
        entry_count: 1
      },
      ...store.sources
    ];
  }

  const nowIso = new Date().toISOString();
  const autoCover =
    request.cover_url ??
    (request.auto_fetch_artwork !== false
      ? buildDemoArtworkSvg(
          request.title,
          "Local Share",
          "#0b2342",
          "#174c82",
          "#d4d8e2",
          false
        )
      : null);
  const autoHero =
    request.hero_url ??
    (request.auto_fetch_artwork !== false
      ? buildDemoArtworkSvg(
          request.title,
          "Local Library Release",
          "#081a33",
          "#133d6b",
          "#d4d8e2",
          true
        )
      : null);

  const created: GameDetailView = {
    source_id: sourceId,
    source_name: sourceName,
    game_id: request.game_id,
    title: request.title,
    version: request.version || "1.0.0",
    platform: "windows-x64",
    summary: request.summary || `Shared from local library on ${store.shareInfo.lan_ip}`,
    genres: request.genres.length > 0 ? request.genres : ["Local"],
    license: "Local Share",
    cover_url: autoCover,
    hero_url: autoHero,
    total_size_bytes: 4_850_000_000,
    trust_status: "verified",
    valid_attestations: 1,
    required_attestations: 1,
    curators: ["Local Owner"],
    revoked: false,
    installed: true,
    release_date: nowIso,
    executable: request.executable,
    infohash: "a4b8c2d6e0f192837465a4b8c2d6e0f192837465",
    web_seeds: [],
    save_paths: [],
    attestations: [
      {
        key_id: "local-curator-1",
        curator_label: "Local Owner",
        checked_at: nowIso,
        checks: ["opendepot-local-sha256 0.1.0: verified"],
        notes: "Signed automatically from local library"
      }
    ],
    revocation_reason: null,
    warnings: []
  };

  store.games = [
    created,
    ...store.games.filter(
      (g) => !(g.source_id === sourceId && g.game_id === created.game_id)
    )
  ];
  store.installed = [
    {
      source_id: sourceId,
      game_id: created.game_id,
      title: created.title,
      version: created.version,
      install_path: request.folder_path,
      size_bytes: created.total_size_bytes,
      playtime_seconds: request.playtime_seconds ?? 0,
      last_played_at: null,
      trust_status: "verified",
      revocation_reason: null,
      cover_url: autoCover,
      hero_url: autoHero,
      platform: "Windows",
      folder_id: store.libraryFolders[0]?.folder_id ?? null,
      is_local_share: true,
      trophies_unlocked: 0,
      trophies_total: 8,
      favorite: false,
      collections: []
    },
    ...store.installed.filter(
      (g) => !(g.source_id === sourceId && g.game_id === created.game_id)
    )
  ];
  store.propertiesByGame[created.game_id] = {
    source_id: sourceId,
    game_id: created.game_id,
    title: created.title,
    version: created.version,
    summary: created.summary,
    executable: created.executable,
    custom_executable: null,
    launch_options: "",
    env_vars: "",
    proton_version: "Native",
    save_folder_path: `${request.folder_path}/saves`,
    notes: "",
    favorite: false,
    collections: [],
    cover_url: autoCover,
    hero_url: autoHero,
    is_local_share: true
  };
  store.downloads = [
    {
      download_id: `seed-${created.game_id}-${created.version}`,
      source_id: sourceId,
      game_id: created.game_id,
      title: created.title,
      version: created.version,
      state: "seeding",
      progress_percent: 100,
      downloaded_bytes: created.total_size_bytes,
      total_bytes: created.total_size_bytes,
      download_speed_bps: 0,
      upload_speed_bps: 0,
      peers: 0,
      error_message: null,
      connection_type: "lan_direct"
    },
    ...store.downloads.filter((d) => d.game_id !== created.game_id)
  ];
  store.shareInfo = {
    ...store.shareInfo,
    active: true,
    shared_games_count: store.shareInfo.shared_games_count + 1
  };
  return toCatalogEntry(created);
}

export async function unshareLocalGame(gameId: string): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>("unshare_local_game", { gameId });
  }
  const store = getDemoStore();
  store.installed = store.installed.map((item) =>
    item.game_id === gameId ? { ...item, is_local_share: false } : item
  );
  if (store.propertiesByGame[gameId]) {
    store.propertiesByGame[gameId].is_local_share = false;
  }
  store.shareInfo.shared_games_count = Math.max(
    0,
    store.shareInfo.shared_games_count - 1
  );
}

export async function updateLocalGame(
  request: UpdateLocalGameRequest
): Promise<CatalogEntryView> {
  if (isTauriRuntime()) {
    return invoke<CatalogEntryView>("update_local_game", { request });
  }
  const store = getDemoStore();
  const game = store.games.find((g) => g.game_id === request.game_id);
  if (game) {
    game.title = request.title;
    game.version = request.version;
    game.executable = request.executable;
    if (request.genres.length > 0) {
      game.genres = request.genres;
    }
    game.summary = request.summary;
  }
  store.installed = store.installed.map((item) =>
    item.game_id === request.game_id
      ? { ...item, title: request.title, version: request.version }
      : item
  );
  if (store.propertiesByGame[request.game_id]) {
    store.propertiesByGame[request.game_id] = {
      ...store.propertiesByGame[request.game_id],
      title: request.title,
      version: request.version,
      executable: request.executable,
      summary: request.summary
    };
  }
  if (game) {
    return toCatalogEntry(game);
  }
  throw new Error("Local game not found");
}

export async function getShareInfo(): Promise<ShareInfo> {
  if (isTauriRuntime()) {
    return invoke<ShareInfo>("get_share_info");
  }
  return { ...getDemoStore().shareInfo };
}

export async function startLocalSharing(): Promise<ShareInfo> {
  if (isTauriRuntime()) {
    return invoke<ShareInfo>("start_local_sharing");
  }
  const store = getDemoStore();
  store.shareInfo = { ...store.shareInfo, active: true };
  return { ...store.shareInfo };
}

export async function listLibraryFolders(): Promise<LibraryFolderView[]> {
  if (isTauriRuntime()) {
    return invoke<LibraryFolderView[]>("list_library_folders");
  }
  return getDemoStore().libraryFolders.map((item) => ({ ...item }));
}

export async function addLibraryFolder(
  label: string,
  path: string
): Promise<LibraryFolderView> {
  if (isTauriRuntime()) {
    return invoke<LibraryFolderView>("add_library_folder", { label, path });
  }
  const store = getDemoStore();
  const created: LibraryFolderView = {
    folder_id: `folder-${Date.now()}`,
    label: label.trim() || path,
    path: path.trim(),
    is_default: store.libraryFolders.length === 0,
    total_bytes: 1_000_000_000_000,
    free_bytes: 740_000_000_000,
    peerdeck_bytes: 0,
    other_bytes: 260_000_000_000,
    game_count: 0
  };
  store.libraryFolders = [...store.libraryFolders, created];
  return created;
}

export async function removeLibraryFolder(folderId: string): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>("remove_library_folder", { folderId });
  }
  const store = getDemoStore();
  store.libraryFolders = store.libraryFolders.filter(
    (item) => item.folder_id !== folderId
  );
}

export async function setDefaultLibraryFolder(
  folderId: string
): Promise<LibraryFolderView[]> {
  if (isTauriRuntime()) {
    return invoke<LibraryFolderView[]>("set_default_library_folder", { folderId });
  }
  const store = getDemoStore();
  store.libraryFolders = store.libraryFolders.map((item) => ({
    ...item,
    is_default: item.folder_id === folderId
  }));
  const chosen = store.libraryFolders.find((f) => f.folder_id === folderId);
  if (chosen) {
    store.settings.install_dir = chosen.path;
  }
  return store.libraryFolders.map((item) => ({ ...item }));
}

export async function moveInstalledGame(
  sourceId: string,
  gameId: string,
  targetFolderId: string
): Promise<InstalledGameView> {
  if (isTauriRuntime()) {
    return invoke<InstalledGameView>("move_installed_game", {
      sourceId,
      gameId,
      targetFolderId
    });
  }
  const store = getDemoStore();
  const game = store.installed.find(
    (item) => item.source_id === sourceId && item.game_id === gameId
  );
  const targetFolder = store.libraryFolders.find(
    (f) => f.folder_id === targetFolderId
  );
  if (!game || !targetFolder) {
    throw new Error("Game or target drive not found");
  }
  const prevFolder = store.libraryFolders.find(
    (f) => f.folder_id === game.folder_id
  );
  if (prevFolder && prevFolder.folder_id !== targetFolder.folder_id) {
    prevFolder.peerdeck_bytes = Math.max(0, prevFolder.peerdeck_bytes - game.size_bytes);
    prevFolder.free_bytes += game.size_bytes;
    prevFolder.game_count = Math.max(0, prevFolder.game_count - 1);
    targetFolder.peerdeck_bytes += game.size_bytes;
    targetFolder.free_bytes = Math.max(0, targetFolder.free_bytes - game.size_bytes);
    targetFolder.game_count += 1;
  }
  game.folder_id = targetFolder.folder_id;
  const usesBackslash = targetFolder.path.includes("\\");
  const sep = usesBackslash ? "\\" : "/";
  game.install_path = `${targetFolder.path.replace(/[\\/]+$/, "")}${sep}${game.game_id}`;
  return { ...game };
}

export async function getGameProperties(
  sourceId: string,
  gameId: string
): Promise<GameProperties> {
  if (isTauriRuntime()) {
    return invoke<GameProperties>("get_game_properties", { sourceId, gameId });
  }
  const store = getDemoStore();
  const existing = store.propertiesByGame[gameId];
  if (existing) {
    return { ...existing, collections: [...existing.collections] };
  }
  const installed = store.installed.find(
    (item) => item.source_id === sourceId && item.game_id === gameId
  );
  const catalog = store.games.find(
    (item) => item.source_id === sourceId && item.game_id === gameId
  );
  const created: GameProperties = {
    source_id: sourceId,
    game_id: gameId,
    title: installed?.title ?? catalog?.title ?? gameId,
    version: installed?.version ?? catalog?.version ?? "1.0.0",
    summary: catalog?.summary ?? "",
    executable: catalog?.executable ?? `${gameId}.exe`,
    custom_executable: null,
    launch_options: "",
    env_vars: "",
    proton_version: "Native",
    save_folder_path: catalog?.save_paths[0] ?? "",
    notes: "",
    favorite: installed?.favorite ?? false,
    collections: installed?.collections ?? [],
    cover_url: installed?.cover_url ?? catalog?.cover_url ?? null,
    hero_url: installed?.hero_url ?? catalog?.hero_url ?? null,
    is_local_share: installed?.is_local_share ?? false,
    moonlight_app_name: null,
    play_status: installed?.play_status ?? "",
    personal_rating: installed?.personal_rating ?? 0
  };
  store.propertiesByGame[gameId] = created;
  return { ...created };
}

export async function updateGameProperties(
  properties: GameProperties
): Promise<GameProperties> {
  if (isTauriRuntime()) {
    return invoke<GameProperties>("update_game_properties", { properties });
  }
  const store = getDemoStore();
  const normalizedStatus: PlayStatus = properties.play_status ?? "";
  const normalizedRating = Math.max(
    0,
    Math.min(5, Math.round(properties.personal_rating ?? 0))
  );
  store.propertiesByGame[properties.game_id] = {
    ...properties,
    collections: [...properties.collections],
    play_status: normalizedStatus,
    personal_rating: normalizedRating
  };
  store.installed = store.installed.map((item) =>
    item.source_id === properties.source_id && item.game_id === properties.game_id
      ? {
          ...item,
          title: properties.title,
          favorite: properties.favorite,
          collections: [...properties.collections],
          cover_url: properties.cover_url,
          hero_url: properties.hero_url,
          play_status: normalizedStatus,
          personal_rating: normalizedRating
        }
      : item
  );
  return { ...store.propertiesByGame[properties.game_id] };
}

export async function batchUpdateGames(
  params: BatchUpdateGamesParams
): Promise<number> {
  const uniqueIds = Array.from(
    new Set(params.gameIds.map((id) => id.trim()).filter(Boolean))
  );
  if (uniqueIds.length === 0) {
    return 0;
  }
  const addCollection = params.addCollection?.trim() || null;
  const removeCollection = params.removeCollection?.trim() || null;
  const playStatus =
    params.playStatus !== undefined && params.playStatus !== null
      ? params.playStatus
      : null;
  const favorite =
    typeof params.favorite === "boolean" ? params.favorite : null;

  if (isTauriRuntime()) {
    return invoke<number>("batch_update_games", {
      gameIds: uniqueIds,
      addCollection,
      removeCollection,
      playStatus,
      favorite
    });
  }

  const store = getDemoStore();
  const targetSet = new Set(uniqueIds);
  let updatedCount = 0;

  store.installed = store.installed.map((item) => {
    if (!targetSet.has(item.game_id)) {
      return item;
    }
    updatedCount += 1;
    let nextCollections = [...(item.collections ?? [])];
    if (addCollection) {
      const exists = nextCollections.some(
        (c) => c.trim().toLowerCase() === addCollection.toLowerCase()
      );
      if (!exists) {
        nextCollections.push(addCollection);
      }
    }
    if (removeCollection) {
      nextCollections = nextCollections.filter(
        (c) => c.trim().toLowerCase() !== removeCollection.toLowerCase()
      );
    }
    const nextStatus: PlayStatus =
      playStatus !== null ? playStatus : (item.play_status ?? "");
    const nextFavorite =
      favorite !== null ? favorite : Boolean(item.favorite);

    const existingProps = store.propertiesByGame[item.game_id];
    if (existingProps) {
      store.propertiesByGame[item.game_id] = {
        ...existingProps,
        collections: [...nextCollections],
        play_status: nextStatus,
        favorite: nextFavorite
      };
    }

    return {
      ...item,
      collections: nextCollections,
      play_status: nextStatus,
      favorite: nextFavorite
    };
  });

  return updatedCount;
}

export async function searchArtwork(query: string): Promise<ArtworkCandidate[]> {
  if (isTauriRuntime()) {
    return invoke<ArtworkCandidate[]>("search_artwork", { query });
  }
  const clean = query.trim() || "Untitled";
  return [
    {
      id: `steam-${clean}-1`,
      title: clean,
      provider: "Steam Store",
      cover_url: buildDemoArtworkSvg(
        clean,
        "Steam Official Poster",
        "#091f3e",
        "#155e75",
        "#d4d8e2",
        false
      ),
      hero_url: buildDemoArtworkSvg(
        clean,
        "Steam Official Hero",
        "#07172e",
        "#0f4c75",
        "#d4d8e2",
        true
      ),
      source_label: "Steam Store HD"
    },
    {
      id: `sgdb-${clean}-2`,
      title: `${clean} Monochrome Edition`,
      provider: "SteamGridDB",
      cover_url: buildDemoArtworkSvg(
        clean,
        "SteamGridDB Alternate",
        "#181a22",
        "#2f3442",
        "#d4d8e2",
        false
      ),
      hero_url: buildDemoArtworkSvg(
        clean,
        "SteamGridDB Wide Hero",
        "#14161d",
        "#272b38",
        "#d4d8e2",
        true
      ),
      source_label: "SteamGridDB Community"
    },
    {
      id: `sgdb-${clean}-3`,
      title: `${clean} Minimal`,
      provider: "SteamGridDB",
      cover_url: buildDemoArtworkSvg(
        clean,
        "Clean Typography Grid",
        "#121e1e",
        "#213838",
        "#cad6d6",
        false
      ),
      hero_url: buildDemoArtworkSvg(
        clean,
        "Minimal Panorama",
        "#0e1818",
        "#1a2e2e",
        "#cad6d6",
        true
      ),
      source_label: "SteamGridDB Verified"
    },
    {
      id: `sgdb-${clean}-4`,
      title: `${clean} Dusk`,
      provider: "SteamGridDB",
      cover_url: buildDemoArtworkSvg(
        clean,
        "Collector Key Art",
        "#261912",
        "#543422",
        "#dfc7b6",
        false
      ),
      hero_url: buildDemoArtworkSvg(
        clean,
        "Collector Wide Key Art",
        "#1f140e",
        "#452a1b",
        "#dfc7b6",
        true
      ),
      source_label: "SteamGridDB 2K"
    }
  ];
}

export async function applyGameArtwork(
  sourceId: string,
  gameId: string,
  coverUrl?: string | null,
  heroUrl?: string | null
): Promise<InstalledGameView | null> {
  if (isTauriRuntime()) {
    return invoke<InstalledGameView | null>("apply_game_artwork", {
      sourceId,
      gameId,
      coverUrl: coverUrl ?? null,
      heroUrl: heroUrl ?? null
    });
  }
  const store = getDemoStore();
  let updated: InstalledGameView | null = null;
  store.installed = store.installed.map((item) => {
    if (item.source_id === sourceId && item.game_id === gameId) {
      updated = {
        ...item,
        cover_url: coverUrl !== undefined ? coverUrl : item.cover_url,
        hero_url: heroUrl !== undefined ? heroUrl : item.hero_url
      };
      return updated;
    }
    return item;
  });
  store.games = store.games.map((item) => {
    if (item.source_id === sourceId && item.game_id === gameId) {
      return {
        ...item,
        cover_url: coverUrl !== undefined ? coverUrl : item.cover_url,
        hero_url: heroUrl !== undefined ? heroUrl : item.hero_url
      };
    }
    return item;
  });
  if (store.propertiesByGame[gameId]) {
    store.propertiesByGame[gameId] = {
      ...store.propertiesByGame[gameId],
      cover_url:
        coverUrl !== undefined ? coverUrl : store.propertiesByGame[gameId].cover_url,
      hero_url:
        heroUrl !== undefined ? heroUrl : store.propertiesByGame[gameId].hero_url
    };
  }
  return updated;
}

export async function uploadCustomArtwork(
  sourceId: string,
  gameId: string,
  kind: "cover" | "hero",
  filePath: string
): Promise<{ cover_url: string | null; hero_url: string | null }> {
  if (isTauriRuntime()) {
    return invoke<{ cover_url: string | null; hero_url: string | null }>(
      "upload_custom_artwork",
      { sourceId, gameId, kind, filePath }
    );
  }
  const store = getDemoStore();
  const game = store.installed.find((item) => item.game_id === gameId);
  const generated = buildDemoArtworkSvg(
    game?.title ?? gameId,
    `Custom ${kind} (${filePath.split(/[\\/]/).pop() ?? "image"})`,
    kind === "cover" ? "#161a24" : "#12161f",
    kind === "cover" ? "#2a3245" : "#222938",
    "#d4d8e2",
    kind === "hero"
  );
  await applyGameArtwork(
    sourceId,
    gameId,
    kind === "cover" ? generated : undefined,
    kind === "hero" ? generated : undefined
  );
  const props = store.propertiesByGame[gameId];
  return {
    cover_url: props?.cover_url ?? (kind === "cover" ? generated : null),
    hero_url: props?.hero_url ?? (kind === "hero" ? generated : null)
  };
}

export async function listActiveUploadPeers(): Promise<UploadPeerView[]> {
  if (isTauriRuntime()) {
    return invoke<UploadPeerView[]>("list_active_upload_peers");
  }
  return getDemoStore().uploadPeers.map((item) => ({ ...item }));
}

export async function setBandwidthLimits(
  downloadKbps: number,
  uploadKbps: number
): Promise<AppSettings> {
  if (isTauriRuntime()) {
    return invoke<AppSettings>("set_bandwidth_limits", {
      downloadKbps,
      uploadKbps
    });
  }
  const store = getDemoStore();
  store.settings = {
    ...store.settings,
    download_limit_kbps: downloadKbps,
    upload_limit_kbps: uploadKbps
  };
  return { ...store.settings };
}

export async function getAutostartEnabled(): Promise<boolean> {
  if (isTauriRuntime()) {
    return invoke<boolean>("get_autostart_enabled");
  }
  return getDemoStore().autostartEnabled;
}

export async function setAutostartEnabled(enabled: boolean): Promise<boolean> {
  if (isTauriRuntime()) {
    return invoke<boolean>("set_autostart_enabled", { enabled });
  }
  const store = getDemoStore();
  store.autostartEnabled = enabled;
  store.settings.autostart_minimized = enabled;
  return enabled;
}

export async function listSaveBackups(gameId: string): Promise<SaveBackupView[]> {
  if (isTauriRuntime()) {
    return invoke<SaveBackupView[]>("list_save_backups", { gameId });
  }
  return [...(getDemoStore().saveBackupsByGame[gameId] ?? [])];
}

export async function syncGameSaves(
  sourceId: string,
  gameId: string,
  remoteNodeId?: string | null
): Promise<SaveSyncResult> {
  if (isTauriRuntime()) {
    return invoke<SaveSyncResult>("sync_game_saves", {
      sourceId,
      gameId,
      remoteNodeId: remoteNodeId ?? null
    });
  }
  const store = getDemoStore();
  const backups = store.saveBackupsByGame[gameId] ?? [];
  if (gameId === "starlight-foundry" && backups.length < 4) {
    const installedGame = store.installed.find((item) => item.game_id === gameId);
    const conflict: SaveConflictView = {
      game_id: gameId,
      game_title: installedGame?.title ?? "Starlight Foundry",
      local_updated_at: "2026-12-16T22:14:00Z",
      local_size_bytes: 18_420_000,
      local_file_count: 14,
      local_blake3: "9f4c2a1b8e73d50411a9c2f87d02",
      remote_updated_at: "2026-12-17T00:08:00Z",
      remote_size_bytes: 19_110_000,
      remote_file_count: 16,
      remote_blake3: "c71e84d20a5b993f44d1b6e2a109",
      remote_device_name: "Steam Deck (P2P)"
    };
    store.pendingSaveConflicts = [
      conflict,
      ...store.pendingSaveConflicts.filter((item) => item.game_id !== gameId)
    ];
    return {
      game_id: gameId,
      status: "conflict",
      message: "Newer save detected on Steam Deck. Choose which version to keep.",
      conflict,
      backups
    };
  }
  const nextBackup: SaveBackupView = {
    backup_id: `bak-${gameId}-${Date.now()}`,
    game_id: gameId,
    created_at: new Date().toISOString(),
    size_bytes: 18_950_000,
    device_name: "Main Desktop",
    file_count: 15
  };
  const updated = [nextBackup, ...backups].slice(0, 5);
  store.saveBackupsByGame[gameId] = updated;
  return {
    game_id: gameId,
    status: "synced",
    message: "Saves synchronized over encrypted P2P and rolling backup captured.",
    conflict: null,
    backups: updated
  };
}

export async function resolveSaveConflict(
  gameId: string,
  choice: "local" | "remote"
): Promise<SaveSyncResult> {
  if (isTauriRuntime()) {
    return invoke<SaveSyncResult>("resolve_save_conflict", { gameId, choice });
  }
  const store = getDemoStore();
  store.pendingSaveConflicts = store.pendingSaveConflicts.filter(
    (item) => item.game_id !== gameId
  );
  const backups = store.saveBackupsByGame[gameId] ?? [];
  const nextBackup: SaveBackupView = {
    backup_id: `bak-${gameId}-${Date.now()}`,
    game_id: gameId,
    created_at: new Date().toISOString(),
    size_bytes: choice === "remote" ? 19_110_000 : 18_420_000,
    device_name: choice === "remote" ? "Steam Deck (P2P)" : "Main Desktop",
    file_count: 15
  };
  const updated = [nextBackup, ...backups].slice(0, 5);
  store.saveBackupsByGame[gameId] = updated;
  return {
    game_id: gameId,
    status: "synced",
    message:
      choice === "remote"
        ? "Applied remote save snapshot and preserved local copy in backups."
        : "Kept local save and pushed snapshot to connected P2P peers.",
    conflict: null,
    backups: updated
  };
}

export async function restoreSaveBackup(
  gameId: string,
  backupId: string
): Promise<SaveSyncResult> {
  if (isTauriRuntime()) {
    return invoke<SaveSyncResult>("restore_save_backup", { gameId, backupId });
  }
  const store = getDemoStore();
  store.lastRestoredBackupByGame[gameId] = backupId;
  const backups = store.saveBackupsByGame[gameId] ?? [];
  return {
    game_id: gameId,
    status: "synced",
    message: `Restored backup snapshot ${backupId}.`,
    conflict: null,
    backups
  };
}

export async function inspectSaveBackupDiff(
  gameId: string,
  backupId: string
): Promise<SaveBackupDiffView> {
  if (isTauriRuntime()) {
    return invoke<SaveBackupDiffView>("inspect_save_backup_diff", {
      gameId,
      backupId
    });
  }
  const store = getDemoStore();
  const backups = store.saveBackupsByGame[gameId] ?? [];
  const backup = backups.find((item) => item.backup_id === backupId) ?? {
    backup_id: backupId,
    game_id: gameId,
    created_at: new Date().toISOString(),
    size_bytes: 18_420_000,
    device_name: "Main Desktop",
    file_count: 14
  };

  const unchangedBaseFiles: SaveDiffFileView[] = [
    { rel_path: "slot01/profile.cfg", status: "unchanged", backup_size_bytes: 42_100, current_size_bytes: 42_100 },
    { rel_path: "slot01/keybinds.json", status: "unchanged", backup_size_bytes: 18_400, current_size_bytes: 18_400 },
    { rel_path: "slot01/blueprint_lib.dat", status: "unchanged", backup_size_bytes: 1_240_000, current_size_bytes: 1_240_000 },
    { rel_path: "slot01/stats.bin", status: "unchanged", backup_size_bytes: 96_500, current_size_bytes: 96_500 },
    { rel_path: "slot01/sector_01.dat", status: "unchanged", backup_size_bytes: 1_015_000, current_size_bytes: 1_015_000 },
    { rel_path: "slot01/sector_02.dat", status: "unchanged", backup_size_bytes: 980_000, current_size_bytes: 980_000 },
    { rel_path: "slot01/sector_03.dat", status: "unchanged", backup_size_bytes: 1_120_000, current_size_bytes: 1_120_000 },
    { rel_path: "slot01/sector_04.dat", status: "unchanged", backup_size_bytes: 1_048_000, current_size_bytes: 1_048_000 },
    { rel_path: "slot01/sector_05.dat", status: "unchanged", backup_size_bytes: 930_000, current_size_bytes: 930_000 },
    { rel_path: "slot01/sector_06.dat", status: "unchanged", backup_size_bytes: 890_000, current_size_bytes: 890_000 },
    { rel_path: "slot01/sector_07.dat", status: "unchanged", backup_size_bytes: 1_060_000, current_size_bytes: 1_060_000 },
    { rel_path: "slot01/sector_08.dat", status: "unchanged", backup_size_bytes: 960_000, current_size_bytes: 960_000 }
  ];
  const unchangedBytes = unchangedBaseFiles.reduce(
    (sum, item) => sum + item.backup_size_bytes,
    0
  );

  if (store.lastRestoredBackupByGame[gameId] === backupId) {
    const restoredCampaignBytes = 6_180_000;
    const restoredAutoBytes = 2_840_000;
    const totalBytes = unchangedBytes + restoredCampaignBytes + restoredAutoBytes;
    const files: SaveDiffFileView[] = [
      {
        rel_path: "slot01/campaign.sav",
        status: "unchanged",
        backup_size_bytes: restoredCampaignBytes,
        current_size_bytes: restoredCampaignBytes
      },
      {
        rel_path: "slot01/autosave_04.sav",
        status: "unchanged",
        backup_size_bytes: restoredAutoBytes,
        current_size_bytes: restoredAutoBytes
      },
      ...unchangedBaseFiles
    ];
    return {
      game_id: gameId,
      backup_id: backup.backup_id,
      backup_created_at: backup.created_at,
      backup_device_name: backup.device_name,
      backup_files_count: files.length,
      current_files_count: files.length,
      backup_total_bytes: totalBytes,
      current_total_bytes: totalBytes,
      added_count: 0,
      modified_count: 0,
      removed_count: 0,
      unchanged_count: files.length,
      files
    };
  }

  const changedFiles: SaveDiffFileView[] = [
    {
      rel_path: "slot01/campaign.sav",
      status: "modified",
      backup_size_bytes: 6_180_000,
      current_size_bytes: 6_420_000
    },
    {
      rel_path: "slot01/autosave_04.sav",
      status: "added",
      backup_size_bytes: 2_840_000,
      current_size_bytes: 0
    },
    {
      rel_path: "slot01/temp_cache.bin",
      status: "removed",
      backup_size_bytes: 0,
      current_size_bytes: 1_150_000
    }
  ];
  const allFiles: SaveDiffFileView[] = [...changedFiles, ...unchangedBaseFiles];
  const backupTotalBytes = allFiles.reduce(
    (sum, item) => sum + item.backup_size_bytes,
    0
  );
  const currentTotalBytes = allFiles.reduce(
    (sum, item) => sum + item.current_size_bytes,
    0
  );

  return {
    game_id: gameId,
    backup_id: backup.backup_id,
    backup_created_at: backup.created_at,
    backup_device_name: backup.device_name,
    backup_files_count: unchangedBaseFiles.length + 2,
    current_files_count: unchangedBaseFiles.length + 2,
    backup_total_bytes: backupTotalBytes,
    current_total_bytes: currentTotalBytes,
    added_count: 1,
    modified_count: 1,
    removed_count: 1,
    unchanged_count: unchangedBaseFiles.length,
    files: allFiles
  };
}

export async function autoDetectSaveFolder(
  sourceId: string,
  gameId: string
): Promise<string | null> {
  if (isTauriRuntime()) {
    return invoke<string | null>("auto_detect_save_folder", {
      sourceId,
      gameId
    });
  }
  const store = getDemoStore();
  const existingPath = store.propertiesByGame[gameId]?.save_folder_path?.trim();
  if (existingPath) {
    return existingPath;
  }
  const gameMatch = store.games.find(
    (item) => item.source_id === sourceId && item.game_id === gameId
  );
  if (gameMatch?.save_paths[0]) {
    return gameMatch.save_paths[0];
  }
  const installedMatch = store.installed.find(
    (item) => item.source_id === sourceId && item.game_id === gameId
  );
  if (installedMatch) {
    return `~/.local/share/${gameId}/saves`;
  }
  return null;
}

export async function getGameTrophies(
  sourceId: string,
  gameId: string
): Promise<GameTrophiesView> {
  if (isTauriRuntime()) {
    return invoke<GameTrophiesView>("get_game_trophies", { sourceId, gameId });
  }
  const store = getDemoStore();
  const existing = store.trophiesByGame[gameId];
  if (existing) {
    return {
      ...existing,
      trophies: existing.trophies.map((t) => ({ ...t }))
    };
  }
  return {
    game_id: gameId,
    unlocked_count: 1,
    total_count: 6,
    trophies: [
      {
        trophy_id: `${gameId}-bronze-1`,
        title: "First Launch",
        description: "Start the game through Peerdeck.",
        tier: "bronze",
        unlocked: true,
        unlocked_at: new Date().toISOString(),
        progress_current: 1,
        progress_target: 1,
        rarity_percent: 88.2
      },
      {
        trophy_id: `${gameId}-silver-1`,
        title: "Dedicated Explorer",
        description: "Log 5 hours of playtime.",
        tier: "silver",
        unlocked: false,
        unlocked_at: null,
        progress_current: 1,
        progress_target: 5,
        rarity_percent: 32.4
      }
    ]
  };
}

export async function syncGameTrophies(
  sourceId: string,
  gameId: string
): Promise<GameTrophiesView> {
  if (isTauriRuntime()) {
    return invoke<GameTrophiesView>("sync_game_trophies", { sourceId, gameId });
  }
  const store = getDemoStore();
  const current = store.trophiesByGame[gameId] ?? (await getGameTrophies(sourceId, gameId));
  const synced: GameTrophiesView = {
    ...current,
    trophies: current.trophies.map((t) => ({ ...t }))
  };
  store.trophiesByGame[gameId] = synced;
  return {
    ...synced,
    trophies: synced.trophies.map((t) => ({ ...t }))
  };
}

export async function listScreenshots(gameId: string): Promise<ScreenshotView[]> {
  if (isTauriRuntime()) {
    return invoke<ScreenshotView[]>("list_screenshots", { gameId });
  }
  return [...(getDemoStore().screenshotsByGame[gameId] ?? [])];
}

export async function importScreenshot(
  gameId: string,
  filePath: string
): Promise<ScreenshotView> {
  if (isTauriRuntime()) {
    return invoke<ScreenshotView>("import_screenshot", { gameId, filePath });
  }
  const store = getDemoStore();
  const filename = filePath.split(/[\\/]/).pop() ?? "capture.png";
  const created: ScreenshotView = {
    screenshot_id: `ss-${gameId}-${Date.now()}`,
    game_id: gameId,
    file_path: filePath,
    preview_url: buildDemoArtworkSvg(
      filename,
      "Imported Capture",
      "#09223d",
      "#155e75",
      "#d4d8e2",
      true
    ),
    captured_at: new Date().toISOString(),
    width: 2560,
    height: 1440,
    size_bytes: 2_650_000,
    caption: filename
  };
  store.screenshotsByGame[gameId] = [
    created,
    ...(store.screenshotsByGame[gameId] ?? [])
  ];
  return created;
}

export async function deleteScreenshot(
  gameId: string,
  screenshotId: string
): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>("delete_screenshot", { gameId, screenshotId });
  }
  const store = getDemoStore();
  store.screenshotsByGame[gameId] = (store.screenshotsByGame[gameId] ?? []).filter(
    (item) => item.screenshot_id !== screenshotId
  );
}

const DEMO_SOUVENIR_TROPHIES: Record<string, string> = {
  "ss-sf-2": "Orbital Architect",
  "ss-vd-1": "Mach Velocity"
};

export async function listAllMediaGallery(): Promise<MediaGalleryItemView[]> {
  if (isTauriRuntime()) {
    return invoke<MediaGalleryItemView[]>("list_all_media_gallery");
  }
  const store = getDemoStore();
  const titleByGameId = new Map<string, string>();
  for (const game of store.installed) {
    titleByGameId.set(game.game_id, game.title);
  }
  for (const game of store.games) {
    if (!titleByGameId.has(game.game_id)) {
      titleByGameId.set(game.game_id, game.title);
    }
  }
  const items: MediaGalleryItemView[] = [];
  for (const [gameId, shots] of Object.entries(store.screenshotsByGame)) {
    const gameTitle = titleByGameId.get(gameId) ?? gameId;
    for (const shot of shots) {
      const fileName =
        shot.file_path.replace(/\\/g, "/").split("/").filter(Boolean).pop() ??
        `${shot.screenshot_id}.png`;
      const trophyName = DEMO_SOUVENIR_TROPHIES[shot.screenshot_id] ?? null;
      items.push({
        id: shot.screenshot_id,
        game_id: shot.game_id,
        game_title: gameTitle,
        file_path: shot.file_path,
        file_name: fileName,
        data_url: shot.preview_url,
        width: shot.width,
        height: shot.height,
        size_bytes: shot.size_bytes,
        captured_at: shot.captured_at,
        is_trophy_souvenir: trophyName !== null,
        trophy_name: trophyName
      });
    }
  }
  items.sort((a, b) => Date.parse(b.captured_at) - Date.parse(a.captured_at));
  return items;
}

export async function openMediaItemFolder(filePath: string): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>("open_media_item_folder", { filePath });
  }
  return Promise.resolve();
}

export async function listGameMods(
  sourceId: string,
  gameId: string
): Promise<GameModView[]> {
  if (isTauriRuntime()) {
    return invoke<GameModView[]>("list_game_mods", { sourceId, gameId });
  }
  return (getDemoStore().modsByGame[gameId] ?? []).map((item) => ({ ...item }));
}

export async function toggleGameMod(
  sourceId: string,
  gameId: string,
  modId: string,
  enabled: boolean
): Promise<GameModView> {
  if (isTauriRuntime()) {
    return invoke<GameModView>("toggle_game_mod", {
      sourceId,
      gameId,
      modId,
      enabled
    });
  }
  const store = getDemoStore();
  const list = store.modsByGame[gameId] ?? [];
  const mod = list.find((item) => item.mod_id === modId);
  if (!mod) {
    throw new Error("Mod not found");
  }
  mod.enabled = enabled;
  return { ...mod };
}

export async function getSocialState(): Promise<SocialStateView> {
  if (isTauriRuntime()) {
    return invoke<SocialStateView>("get_social_state");
  }
  const social = getDemoStore().social;
  return {
    ...social,
    friends: social.friends.map((f) => ({ ...f })),
    circle: social.circle
      ? {
          ...social.circle,
          members: social.circle.members.map((m) => ({ ...m }))
        }
      : null
  };
}

export async function setDisplayName(name: string): Promise<SocialStateView> {
  if (isTauriRuntime()) {
    return invoke<SocialStateView>("set_display_name", { name });
  }
  const store = getDemoStore();
  store.social.display_name = name.trim() || "Player";
  if (store.social.circle) {
    store.social.circle.members = store.social.circle.members.map((m) =>
      m.node_id === store.social.node_id
        ? { ...m, display_name: store.social.display_name }
        : m
    );
  }
  return getSocialState();
}

export async function addFriend(
  code: string,
  displayName?: string
): Promise<SocialStateView> {
  if (isTauriRuntime()) {
    return invoke<SocialStateView>("add_friend", {
      code,
      displayName: displayName && displayName.trim() ? displayName.trim() : null
    });
  }
  const store = getDemoStore();
  const cleanCode = code.trim();
  const nodeId = cleanCode.replace(/^iroh:/, "").slice(0, 16) || `node-${Date.now()}`;
  const label =
    displayName && displayName.trim().length > 0
      ? displayName.trim()
      : `Peer ${nodeId.slice(0, 6)}`;
  store.social.friends = [
    {
      node_id: nodeId,
      display_name: label,
      share_code: cleanCode.startsWith("iroh:") ? cleanCode : `iroh:${cleanCode}`,
      status: "online",
      current_game: null,
      last_seen_at: new Date().toISOString(),
      shared_games_count: 3,
      connection_type: "internet_direct"
    },
    ...store.social.friends.filter((f) => f.node_id !== nodeId)
  ];
  return getSocialState();
}

export async function removeFriend(nodeId: string): Promise<SocialStateView> {
  if (isTauriRuntime()) {
    return invoke<SocialStateView>("remove_friend", { nodeId });
  }
  const store = getDemoStore();
  store.social.friends = store.social.friends.filter((f) => f.node_id !== nodeId);
  return getSocialState();
}

export async function createCircle(name: string): Promise<PeerdeckCircleView> {
  if (isTauriRuntime()) {
    return invoke<PeerdeckCircleView>("create_circle", { name });
  }
  const store = getDemoStore();
  const circle: PeerdeckCircleView = {
    circle_id: `circle-${Date.now()}`,
    name: name.trim() || "My Peerdeck Circle",
    invite_code: `peerdeck-circle:${Math.random().toString(36).slice(2, 14)}`,
    max_members: 6,
    members: [
      {
        node_id: store.social.node_id,
        display_name: store.social.display_name,
        role: "host",
        status: "online",
        current_game: null,
        joined_at: new Date().toISOString()
      }
    ]
  };
  store.social.circle = circle;
  return { ...circle, members: [...circle.members] };
}

export async function joinCircle(inviteCode: string): Promise<PeerdeckCircleView> {
  if (isTauriRuntime()) {
    return invoke<PeerdeckCircleView>("join_circle", { inviteCode });
  }
  const store = getDemoStore();
  const circle: PeerdeckCircleView = {
    circle_id: `circle-joined-${Date.now()}`,
    name: "Weekend Co-op Circle",
    invite_code: inviteCode.trim(),
    max_members: 6,
    members: [
      {
        node_id: "host-alex",
        display_name: "Alex",
        role: "host",
        status: "playing",
        current_game: "Hollywood Animal",
        joined_at: "2026-11-12T10:00:00Z"
      },
      {
        node_id: store.social.node_id,
        display_name: store.social.display_name,
        role: "member",
        status: "online",
        current_game: null,
        joined_at: new Date().toISOString()
      }
    ]
  };
  store.social.circle = circle;
  return { ...circle, members: [...circle.members] };
}

export async function leaveCircle(circleId: string): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>("leave_circle", { circleId });
  }
  const store = getDemoStore();
  if (store.social.circle?.circle_id === circleId) {
    store.social.circle = null;
  }
}

export async function createCircleInvite(circleId: string): Promise<string> {
  if (isTauriRuntime()) {
    return invoke<string>("create_circle_invite", { circleId });
  }
  const store = getDemoStore();
  const nextCode = `peerdeck-circle:${Date.now().toString(36)}${Math.random().toString(36).slice(2, 8)}`;
  if (store.social.circle && store.social.circle.circle_id === circleId) {
    store.social.circle.invite_code = nextCode;
  }
  return nextCode;
}

export async function getSourceSwarmLink(sourceId: string): Promise<string> {
  if (isTauriRuntime()) {
    return invoke<string>("get_source_swarm_link", { sourceId });
  }
  const store = getDemoStore();
  const src = store.sources.find((s) => s.source_id === sourceId);
  const origin = src?.iroh_node_id || store.social.node_id;
  return `peerdeck://swarm/${origin}?src=${encodeURIComponent(sourceId)}`;
}

export async function getGameSwarmStatus(
  sourceId: string,
  gameId: string
): Promise<GameSwarmStatusView> {
  if (isTauriRuntime()) {
    return invoke<GameSwarmStatusView>("get_game_swarm_status", { sourceId, gameId });
  }
  const store = getDemoStore();
  const inst = store.installed.find(
    (g) => g.source_id === sourceId && g.game_id === gameId
  );
  const cat = store.games.find(
    (g) => g.source_id === sourceId && g.game_id === gameId
  );
  return {
    source_id: sourceId,
    game_id: gameId,
    version: inst?.version || cat?.version || "1.0.0",
    swarm_peers_count: inst ? 2 : 1,
    peer_node_ids: [],
    self_seeding: Boolean(inst && store.settings.seed_after_download),
    local_host_seeding: Boolean(inst?.is_local_share),
    origin_node_id: null
  };
}

export async function stopSeedingLocalGame(gameId: string): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>("stop_seeding_local_game", { gameId });
  }
  const store = getDemoStore();
  store.downloads = store.downloads.filter(
    (dl) => !(dl.game_id === gameId && dl.state === "seeding")
  );
}

export async function searchStoreCatalog(
  params?: StoreSearchParams
): Promise<StoreSearchPageView> {
  const instantPlayOnly = Boolean(
    params?.instantPlayOnly ?? params?.instant_play_only
  );
  if (isTauriRuntime()) {
    return invoke<StoreSearchPageView>("search_store_catalog", {
      query: params?.query ?? null,
      sourceId: params?.sourceId ?? null,
      genre: params?.genre ?? null,
      sort: params?.sort ?? null,
      limit: params?.limit ?? 120,
      offset: params?.offset ?? 0,
      minSizeBytes: params?.min_size_bytes ?? null,
      maxSizeBytes: params?.max_size_bytes ?? null,
      controllerOnly: params?.controller_only ?? null,
      trustFilter: params?.trust_filter ?? null,
      instantPlayOnly
    });
  }

  const store = getDemoStore();
  const q = params?.query?.trim().toLowerCase() ?? "";
  const sourceFilter = params?.sourceId ?? null;
  const genreFilter = params?.genre?.trim().toLowerCase() ?? "";
  const sortMode = params?.sort ?? "recent";
  const limit = Math.max(1, params?.limit ?? 120);
  const offset = Math.max(0, params?.offset ?? 0);
  const minSizeBytes = params?.min_size_bytes;
  const maxSizeBytes = params?.max_size_bytes;
  const controllerOnly = Boolean(params?.controller_only);
  const trustFilter = params?.trust_filter ?? null;

  const installedSet = new Set(
    store.installed.map((item) => normalizeDemoTitle(item.title))
  );
  const groups = new Map<string, StoreGameGroupView>();
  const sourceSets = new Map<string, Set<string>>();

  const trackSource = (norm: string, sourceId: string): number => {
    let set = sourceSets.get(norm);
    if (!set) {
      set = new Set<string>();
      sourceSets.set(norm, set);
    }
    set.add(sourceId);
    return set.size;
  };

  for (const game of store.games) {
    if (sourceFilter && game.source_id !== sourceFilter) {
      continue;
    }
    const norm = normalizeDemoTitle(game.title);
    const distinctSources = trackSource(norm, game.source_id);
    const hydrated = store.hydratedMeta[norm];
    const existing = groups.get(norm);
    const isInstalled = game.installed || installedSet.has(norm);
    if (!existing) {
      groups.set(norm, {
        normalized_title: norm,
        title: hydrated?.resolved_title ?? game.title,
        cover_url: hydrated?.cover_url ?? game.cover_url,
        hero_url: hydrated?.hero_url ?? game.hero_url ?? null,
        summary: hydrated?.summary ?? game.summary,
        genres: hydrated?.genres.length ? hydrated.genres : [...game.genres],
        steam_app_id: hydrated?.steam_app_id ?? null,
        installed: isInstalled,
        best_trust_status: "verified",
        option_count: 1,
        source_count: distinctSources,
        best_size_bytes: game.total_size_bytes,
        latest_upload_date: game.release_date,
        primary_source_id: game.source_id,
        primary_game_id: game.game_id,
        primary_download_key: null,
        primary_source_name: game.source_name,
        has_instant_play: true
      });
    } else {
      existing.option_count += 1;
      existing.source_count = distinctSources;
      existing.installed = existing.installed || isInstalled;
      existing.has_instant_play = true;
      existing.best_size_bytes = Math.max(existing.best_size_bytes, game.total_size_bytes);
      if (game.release_date && (!existing.latest_upload_date || game.release_date > existing.latest_upload_date)) {
        existing.latest_upload_date = game.release_date;
      }
    }
  }

  for (const ext of store.externalOptions) {
    if (sourceFilter && ext.source_id !== sourceFilter) {
      continue;
    }
    const norm = ext.normalized_title;
    const distinctSources = trackSource(norm, ext.source_id);
    const hydrated = store.hydratedMeta[norm];
    const existing = groups.get(norm);
    const isInstalled = installedSet.has(norm);
    const extInstantPlay = isInstantPlayDemoRelease(ext.raw_title);
    if (!existing) {
      groups.set(norm, {
        normalized_title: norm,
        title: hydrated?.resolved_title ?? ext.title,
        cover_url: hydrated?.cover_url ?? null,
        hero_url: hydrated?.hero_url ?? null,
        summary: hydrated?.summary ?? ext.summary,
        genres: hydrated?.genres.length ? hydrated.genres : [...ext.genres],
        steam_app_id: hydrated?.steam_app_id ?? ext.steam_app_id,
        installed: isInstalled,
        best_trust_status: "external",
        option_count: 1,
        source_count: distinctSources,
        best_size_bytes: ext.file_size_bytes,
        latest_upload_date: ext.upload_date,
        primary_source_id: ext.source_id,
        primary_game_id: null,
        primary_download_key: ext.download_key,
        primary_source_name: ext.source_name,
        has_instant_play: extInstantPlay
      });
    } else {
      existing.option_count += 1;
      existing.source_count = distinctSources;
      existing.installed = existing.installed || isInstalled;
      existing.has_instant_play =
        Boolean(existing.has_instant_play) || extInstantPlay;
      if (ext.upload_date && (!existing.latest_upload_date || ext.upload_date > existing.latest_upload_date)) {
        existing.latest_upload_date = ext.upload_date;
      }
    }
  }

  let list = Array.from(groups.values());

  if (q) {
    list = list.filter((item) => {
      const hay = `${item.title} ${item.summary ?? ""} ${item.genres.join(" ")} ${item.primary_source_name}`.toLowerCase();
      return hay.includes(q);
    });
  }

  if (genreFilter) {
    list = list.filter((item) =>
      item.genres.some((g) => g.toLowerCase() === genreFilter)
    );
  }

  if (trustFilter === "verified") {
    list = list.filter((item) => item.best_trust_status === "verified");
  } else if (trustFilter === "external") {
    list = list.filter((item) => item.best_trust_status === "external");
  }

  if (typeof minSizeBytes === "number" && minSizeBytes > 0) {
    list = list.filter((item) => item.best_size_bytes >= minSizeBytes);
  }

  if (typeof maxSizeBytes === "number" && maxSizeBytes > 0) {
    list = list.filter((item) => item.best_size_bytes <= maxSizeBytes);
  }

  if (controllerOnly) {
    list = list.filter((item) => {
      const meta = store.hydratedMeta[item.normalized_title];
      if (meta && meta.controller_support) {
        return meta.controller_support.toLowerCase().includes("full");
      }
      const seed = hashSeed(item.normalized_title || item.title);
      return seed % 3 !== 1;
    });
  }

  if (instantPlayOnly) {
    list = list.filter((item) => Boolean(item.has_instant_play));
  }

  list.sort((a, b) => {
    if (sortMode === "title") {
      return a.title.localeCompare(b.title);
    }
    if (sortMode === "sources") {
      if (b.option_count !== a.option_count) {
        return b.option_count - a.option_count;
      }
      return a.title.localeCompare(b.title);
    }
    if (sortMode === "size") {
      if (b.best_size_bytes !== a.best_size_bytes) {
        return b.best_size_bytes - a.best_size_bytes;
      }
      return a.title.localeCompare(b.title);
    }
    const aDate = a.latest_upload_date ? Date.parse(a.latest_upload_date) : 0;
    const bDate = b.latest_upload_date ? Date.parse(b.latest_upload_date) : 0;
    if (bDate !== aDate) {
      return bDate - aDate;
    }
    return a.title.localeCompare(b.title);
  });

  return {
    total_count: list.length,
    items: list.slice(offset, offset + limit)
  };
}

export async function refreshMissingArtwork(
  limit = 12
): Promise<RefreshArtworkResultView> {
  const safeLimit = Math.max(1, Math.min(100, Math.floor(limit || 12)));
  if (isTauriRuntime()) {
    return invoke<RefreshArtworkResultView>("refresh_missing_artwork", {
      limit: safeLimit
    });
  }

  const store = getDemoStore();
  type MissingTarget = {
    norm: string;
    title: string;
    subtitle: string;
    apply: (cover: string, hero: string) => void;
  };
  const targets: MissingTarget[] = [];
  const seen = new Set<string>();

  for (const installed of store.installed) {
    if (installed.cover_url && installed.hero_url) {
      continue;
    }
    const norm = normalizeDemoTitle(installed.title);
    if (seen.has(norm)) {
      continue;
    }
    seen.add(norm);
    targets.push({
      norm,
      title: installed.title,
      subtitle: installed.version || "Library",
      apply: (cover, hero) => {
        if (!installed.cover_url) {
          installed.cover_url = cover;
        }
        if (!installed.hero_url) {
          installed.hero_url = hero;
        }
      }
    });
  }

  for (const game of store.games) {
    if (game.cover_url && game.hero_url) {
      continue;
    }
    const norm = normalizeDemoTitle(game.title);
    if (seen.has(norm)) {
      continue;
    }
    seen.add(norm);
    targets.push({
      norm,
      title: game.title,
      subtitle: game.genres[0] ?? game.source_name,
      apply: (cover, hero) => {
        if (!game.cover_url) {
          game.cover_url = cover;
        }
        if (!game.hero_url) {
          game.hero_url = hero;
        }
      }
    });
  }

  for (const ext of store.externalOptions) {
    const norm = ext.normalized_title;
    const hydrated = store.hydratedMeta[norm];
    if (hydrated?.cover_url && hydrated?.hero_url) {
      continue;
    }
    if (seen.has(norm)) {
      continue;
    }
    seen.add(norm);
    targets.push({
      norm,
      title: ext.title,
      subtitle: ext.genres[0] ?? ext.source_name,
      apply: (cover, hero) => {
        const existing = store.hydratedMeta[norm];
        store.hydratedMeta[norm] = {
          normalized_title: norm,
          steam_app_id: existing?.steam_app_id ?? ext.steam_app_id,
          resolved_title: existing?.resolved_title ?? ext.title,
          cover_url: existing?.cover_url ?? cover,
          hero_url: existing?.hero_url ?? hero,
          summary: existing?.summary ?? ext.summary,
          genres: existing?.genres.length ? existing.genres : [...ext.genres]
        };
      }
    });
  }

  const batch = targets.slice(0, safeLimit);
  for (const target of batch) {
    const cover = buildDemoArtworkSvg(
      target.title,
      target.subtitle,
      "#131720",
      "#252d3c",
      "#d5dae4",
      false
    );
    const hero = buildDemoArtworkSvg(
      target.title,
      target.subtitle,
      "#0e1118",
      "#1f2634",
      "#d5dae4",
      true
    );
    target.apply(cover, hero);
  }

  return {
    scanned: batch.length,
    updated: batch.length,
    remaining_missing: Math.max(0, targets.length - batch.length)
  };
}

export async function getStoreFeaturedHighlights(
  limit = 6
): Promise<StoreGameGroupView[]> {
  const safeLimit = Math.max(1, Math.min(24, Math.floor(limit || 6)));
  if (isTauriRuntime()) {
    return invoke<StoreGameGroupView[]>("get_store_featured_highlights", {
      limit: safeLimit
    });
  }
  const page = await searchStoreCatalog({
    sort: "recent",
    limit: Math.max(safeLimit * 3, 24),
    offset: 0
  });
  const ranked = [...page.items].sort((a, b) => {
    const aArt = a.hero_url ? 2 : a.cover_url ? 1 : 0;
    const bArt = b.hero_url ? 2 : b.cover_url ? 1 : 0;
    if (bArt !== aArt) {
      return bArt - aArt;
    }
    if (b.option_count !== a.option_count) {
      return b.option_count - a.option_count;
    }
    const aVerified = a.best_trust_status === "verified" ? 1 : 0;
    const bVerified = b.best_trust_status === "verified" ? 1 : 0;
    if (bVerified !== aVerified) {
      return bVerified - aVerified;
    }
    const aDate = a.latest_upload_date ? Date.parse(a.latest_upload_date) : 0;
    const bDate = b.latest_upload_date ? Date.parse(b.latest_upload_date) : 0;
    if (bDate !== aDate) {
      return bDate - aDate;
    }
    return a.title.localeCompare(b.title);
  });
  return ranked.slice(0, safeLimit);
}

export async function getStoreGameOptions(
  normalizedTitle: string
): Promise<DownloadOptionView[]> {
  if (isTauriRuntime()) {
    return invoke<DownloadOptionView[]>("get_store_game_options", {
      normalizedTitle
    });
  }
  const store = getDemoStore();
  const norm = normalizeDemoTitle(normalizedTitle);
  const options: DownloadOptionView[] = [];

  for (const game of store.games) {
    if (normalizeDemoTitle(game.title) !== norm) {
      continue;
    }
    options.push({
      option_id: `pd:${game.source_id}:${game.game_id}`,
      source_id: game.source_id,
      source_name: game.source_name,
      game_id: game.game_id,
      download_key: null,
      raw_title: `${game.title} v${game.version}`,
      trust_status: game.trust_status,
      protocol: "peerdeck_swarm",
      uri: game.infohash,
      uri_index: 0,
      file_size_text: formatBytes(game.total_size_bytes),
      file_size_bytes: game.total_size_bytes,
      upload_date: game.release_date
    });
  }

  for (const ext of store.externalOptions) {
    if (ext.normalized_title !== norm) {
      continue;
    }
    options.push({
      option_id: ext.option_id,
      source_id: ext.source_id,
      source_name: ext.source_name,
      game_id: null,
      download_key: ext.download_key,
      raw_title: ext.raw_title,
      trust_status: "external",
      protocol: ext.protocol,
      uri: ext.uri,
      uri_index: 0,
      file_size_text: ext.file_size_text,
      file_size_bytes: ext.file_size_bytes,
      upload_date: ext.upload_date
    });
  }

  return options;
}

export async function hydrateStoreMetadata(
  titles: string[]
): Promise<HydratedMetadataView[]> {
  if (isTauriRuntime()) {
    return invoke<HydratedMetadataView[]>("hydrate_store_metadata", { titles });
  }
  const store = getDemoStore();
  const results: HydratedMetadataView[] = [];
  for (const rawTitle of titles) {
    const norm = normalizeDemoTitle(rawTitle);
    const existing = store.hydratedMeta[norm];
    if (existing) {
      results.push({ ...existing, genres: [...existing.genres] });
      continue;
    }
    const ext = store.externalOptions.find((item) => item.normalized_title === norm);
    const displayTitle = ext?.title ?? rawTitle;
    const cover = buildDemoArtworkSvg(
      displayTitle,
      ext?.genres[0] ?? "Community Catalog",
      "#131720",
      "#242b38",
      "#d5dae4",
      false
    );
    const hero = buildDemoArtworkSvg(
      displayTitle,
      ext?.source_name ?? "External Catalog",
      "#0e1118",
      "#1e2430",
      "#d5dae4",
      true
    );
    const hydrated: HydratedMetadataView = {
      normalized_title: norm,
      steam_app_id: ext?.steam_app_id ?? null,
      resolved_title: displayTitle,
      cover_url: cover,
      hero_url: hero,
      summary: ext?.summary ?? null,
      genres: ext?.genres ? [...ext.genres] : []
    };
    store.hydratedMeta[norm] = hydrated;
    results.push({ ...hydrated, genres: [...hydrated.genres] });
  }
  return results;
}

export async function installExternalGame(
  downloadKey: string,
  uriIndex?: number | null,
  targetFolderId?: string | null,
  onlyFiles?: number[] | null
): Promise<DownloadView> {
  if (isTauriRuntime()) {
    return invoke<DownloadView>("install_external_game", {
      downloadKey,
      uriIndex: uriIndex ?? null,
      targetFolderId: targetFolderId ?? null,
      onlyFiles: onlyFiles ?? null
    });
  }
  const store = getDemoStore();
  const option = store.externalOptions.find(
    (item) => item.download_key === downloadKey
  );
  const title = option?.title ?? downloadKey;
  const gameId = option?.option_id ?? `ext-${Date.now()}`;
  const sourceId = option?.source_id ?? "src-hydra-community";
  const existing = store.downloads.find(
    (dl) => dl.source_id === sourceId && dl.game_id === gameId
  );
  if (existing) {
    return { ...existing };
  }
  const chosenFolder =
    store.libraryFolders.find((f) => f.folder_id === targetFolderId) ??
    store.libraryFolders.find((f) => f.is_default) ??
    store.libraryFolders[0];
  let totalBytes = option?.file_size_bytes ?? 12_000_000_000;
  if (onlyFiles && onlyFiles.length > 0) {
    const entries = buildDemoTorrentFiles(downloadKey, option?.file_size_bytes ?? totalBytes, store.settings.preferred_repack_languages ?? ["english", "russian"]);
    const selectedSet = new Set(onlyFiles);
    const selectedSum = entries
      .filter((entry) => selectedSet.has(entry.index))
      .reduce((acc, entry) => acc + entry.size_bytes, 0);
    if (selectedSum > 0) {
      totalBytes = selectedSum;
    }
  }
  const download: DownloadView = {
    download_id: `dl-ext-${Date.now()}`,
    source_id: sourceId,
    game_id: gameId,
    title,
    version: "external",
    state: "downloading",
    progress_percent: 8,
    downloaded_bytes: Math.floor(totalBytes * 0.08),
    total_bytes: totalBytes,
    download_speed_bps: 31_500_000,
    upload_speed_bps: 0,
    peers: option?.protocol === "magnet" ? 24 : 1,
    error_message: null,
    connection_type: option?.protocol === "http" ? "http_seed" : "internet_direct",
    target_folder_id: chosenFolder?.folder_id ?? null
  };
  store.downloads = [download, ...store.downloads];
  return download;
}

export async function rescanInstalledGameExecutable(
  sourceId: string,
  gameId: string
): Promise<string> {
  if (isTauriRuntime()) {
    return invoke<string>("rescan_installed_game_executable", {
      sourceId,
      gameId
    });
  }
  const store = getDemoStore();
  const existing = store.propertiesByGame[gameId];
  const detected = `bin/${gameId}.exe`;
  if (existing) {
    existing.executable = detected;
    existing.custom_executable = null;
  }
  return detected;
}

function hashSeed(input: string): number {
  let hash = 2166136261;
  for (let i = 0; i < input.length; i += 1) {
    hash ^= input.charCodeAt(i);
    hash = Math.imul(hash, 16777619) >>> 0;
  }
  return hash;
}

function trophyTierPoints(tier: TrophyTier): number {
  switch (tier) {
    case "platinum":
      return 300;
    case "gold":
      return 90;
    case "silver":
      return 30;
    default:
      return 15;
  }
}

export async function getStoreGameRichDetails(
  normalizedTitle: string
): Promise<HydratedMetadataView | null> {
  if (isTauriRuntime()) {
    return invoke<HydratedMetadataView | null>("get_store_game_rich_details", {
      normalizedTitle
    });
  }
  const store = getDemoStore();
  const norm = normalizeDemoTitle(normalizedTitle);
  const existing = store.hydratedMeta[norm];
  if (existing && existing.screenshots && existing.screenshots.length > 0) {
    return {
      ...existing,
      genres: [...existing.genres],
      screenshots: [...existing.screenshots]
    };
  }

  const game = store.games.find((item) => normalizeDemoTitle(item.title) === norm);
  const ext = store.externalOptions.find((item) => item.normalized_title === norm);
  const displayTitle = existing?.resolved_title ?? game?.title ?? ext?.title ?? normalizedTitle;
  const seed = hashSeed(norm || displayTitle);
  const developers = [
    "Orbital Works Interactive",
    "Northstar Foundry",
    "Meridian Softworks",
    "Signal Studio",
    "Monolith Lab"
  ];
  const developer =
    game?.source_name ?? developers[seed % developers.length];
  const releaseDate =
    game?.release_date ??
    (ext?.upload_date ? ext.upload_date.slice(0, 10) : "2026-10-18");
  const metacriticScore = 82 + (seed % 14);

  const screenshots = [
    buildDemoArtworkSvg(
      displayTitle,
      "Official Capture 01",
      "#10141c",
      "#232b3a",
      "#d8dde6",
      true
    ),
    buildDemoArtworkSvg(
      displayTitle,
      "Official Capture 02",
      "#13161e",
      "#2a3140",
      "#cfd5e0",
      true
    ),
    buildDemoArtworkSvg(
      displayTitle,
      "Official Capture 03",
      "#0d1118",
      "#1f2735",
      "#e2e5ec",
      true
    ),
    buildDemoArtworkSvg(
      displayTitle,
      "Official Capture 04",
      "#14171f",
      "#2b303c",
      "#d5dae4",
      true
    )
  ];

  const cover =
    existing?.cover_url ??
    game?.cover_url ??
    buildDemoArtworkSvg(
      displayTitle,
      ext?.genres[0] ?? "Catalog Release",
      "#131720",
      "#242b38",
      "#d5dae4",
      false
    );
  const hero =
    existing?.hero_url ??
    game?.hero_url ??
    screenshots[0];

  const reviewScorePercent = 86 + (seed % 11);
  const reviewSummary =
    reviewScorePercent >= 95
      ? "Overwhelmingly Positive"
      : reviewScorePercent >= 85
      ? "Very Positive"
      : "Mostly Positive";
  const reviewCount = 12_400 + (seed % 145_000);
  const controllerOptions = [
    "Full Controller Support",
    "Partial Controller Support",
    "Full Controller Support"
  ];
  const controllerSupport = controllerOptions[seed % controllerOptions.length];
  const protonTiers = ["Platinum", "Gold", "Native"];
  const protondbTier = protonTiers[seed % protonTiers.length];
  const minRequirements =
    "OS: Windows 10 64-bit / Linux / macOS 13+\nProcessor: Quad-Core 3.0 GHz (Intel i5-9400 / Ryzen 5 2600)\nMemory: 8 GB RAM\nGraphics: GTX 1060 6GB / RX 580 8GB\nStorage: 20 GB available space";
  const recRequirements =
    "OS: Windows 11 64-bit / Linux / macOS 14+\nProcessor: 6-Core 3.6 GHz (Intel i5-12400 / Ryzen 5 5600X)\nMemory: 16 GB RAM\nGraphics: RTX 3060 Ti / RX 6700 XT\nStorage: 20 GB SSD space";

  const rich: HydratedMetadataView = {
    normalized_title: norm,
    steam_app_id: existing?.steam_app_id ?? ext?.steam_app_id ?? null,
    resolved_title: displayTitle,
    cover_url: cover,
    hero_url: hero,
    summary: existing?.summary ?? game?.summary ?? ext?.summary ?? null,
    genres:
      existing?.genres.length
        ? [...existing.genres]
        : game?.genres.length
        ? [...game.genres]
        : ext?.genres.length
        ? [...ext.genres]
        : [],
    screenshots,
    release_date: releaseDate,
    developer,
    metacritic_score: metacriticScore,
    review_score_percent: reviewScorePercent,
    review_summary: reviewSummary,
    review_count: reviewCount,
    controller_support: controllerSupport,
    protondb_tier: protondbTier,
    trailer_url: null,
    min_requirements: minRequirements,
    rec_requirements: recRequirements
  };

  store.hydratedMeta[norm] = rich;
  return {
    ...rich,
    genres: [...rich.genres],
    screenshots: [...screenshots]
  };
}

export async function getPlaytimeAnalytics(params?: {
  sourceId?: string | null;
  gameId?: string | null;
  days?: number;
}): Promise<PlaytimeAnalyticsView> {
  const days = Math.max(1, Math.min(90, params?.days ?? 14));
  if (isTauriRuntime()) {
    return invoke<PlaytimeAnalyticsView>("get_playtime_analytics", {
      sourceId: params?.sourceId ?? null,
      gameId: params?.gameId ?? null,
      days
    });
  }

  const store = getDemoStore();
  const targetGames = params?.gameId
    ? store.installed.filter(
        (g) =>
          g.game_id === params.gameId &&
          (!params.sourceId || g.source_id === params.sourceId)
      )
    : store.installed;

  const totalSeconds = targetGames.reduce(
    (sum, g) => sum + (g.playtime_seconds ?? 0),
    0
  );
  const seed = hashSeed(params?.gameId ?? "peerdeck-all");
  const today = new Date();
  const daily: DailyPlaytimePointView[] = [];
  const sessions: PlaySessionView[] = [];
  let last14DaysSeconds = 0;
  let sessionCount = 0;
  let nextSessionId = 1;

  for (let offset = days - 1; offset >= 0; offset -= 1) {
    const dayDate = new Date(today);
    dayDate.setDate(today.getDate() - offset);
    const isoDate = dayDate.toISOString().slice(0, 10);
    const dayHash = hashSeed(`${seed}-${offset}`);
    const active = totalSeconds > 0 && dayHash % 3 !== 0;
    const baseSeconds = active
      ? Math.min(
          Math.max(1200, Math.round(totalSeconds * 0.08)),
          1800 + (dayHash % 7200)
        )
      : 0;
    const daySessions = active ? 1 + (dayHash % 2) : 0;
    daily.push({
      date: isoDate,
      seconds: baseSeconds
    });
    last14DaysSeconds += baseSeconds;
    sessionCount += daySessions;
    if (active && targetGames[0]) {
      const target = targetGames[dayHash % targetGames.length];
      const ended = new Date(dayDate);
      ended.setHours(21, dayHash % 50, 0, 0);
      const started = new Date(ended.getTime() - baseSeconds * 1000);
      sessions.push({
        session_id: nextSessionId,
        source_id: target.source_id,
        game_id: target.game_id,
        started_at: started.toISOString(),
        ended_at: ended.toISOString(),
        duration_seconds: baseSeconds
      });
      nextSessionId += 1;
    }
  }

  sessions.reverse();

  return {
    total_seconds: totalSeconds,
    last_14_days_seconds: last14DaysSeconds,
    session_count: sessionCount,
    sessions: sessions.slice(0, 8),
    daily
  };
}

export async function getTrophyShowcase(): Promise<TrophyShowcaseView> {
  if (isTauriRuntime()) {
    return invoke<TrophyShowcaseView>("get_trophy_showcase");
  }
  const store = getDemoStore();
  let totalPoints = 0;
  let totalUnlocked = 0;
  let totalAvailable = 0;
  let platinumCount = 0;
  let goldCount = 0;
  let silverCount = 0;
  let bronzeCount = 0;

  const games: GameTrophyProgressRow[] = [];
  const recentUnlocks: RecentTrophyUnlockView[] = [];

  for (const inst of store.installed) {
    const view = store.trophiesByGame[inst.game_id];
    const trophyList = view?.trophies ?? [];
    let gPlat = 0;
    let gGold = 0;
    let gSilver = 0;
    let gBronze = 0;
    let lastUnlockedAt: string | null = null;

    for (const trophy of trophyList) {
      if (!trophy.unlocked) {
        continue;
      }
      totalPoints += trophyTierPoints(trophy.tier);
      if (trophy.tier === "platinum") {
        gPlat += 1;
      } else if (trophy.tier === "gold") {
        gGold += 1;
      } else if (trophy.tier === "silver") {
        gSilver += 1;
      } else {
        gBronze += 1;
      }
      if (trophy.unlocked_at) {
        if (!lastUnlockedAt || trophy.unlocked_at > lastUnlockedAt) {
          lastUnlockedAt = trophy.unlocked_at;
        }
        recentUnlocks.push({
          source_id: inst.source_id,
          game_id: inst.game_id,
          game_title: inst.title,
          trophy_id: trophy.trophy_id,
          title: trophy.title,
          description: trophy.description,
          tier: trophy.tier,
          unlocked_at: trophy.unlocked_at,
          rarity_percent: trophy.rarity_percent,
          icon_url: trophy.icon_url ?? null
        });
      }
    }

    const unlockedCount = Math.max(
      gPlat + gGold + gSilver + gBronze,
      view?.unlocked_count ?? inst.trophies_unlocked ?? 0
    );
    const totalCount = Math.max(
      trophyList.length,
      view?.total_count ?? inst.trophies_total ?? 0
    );
    const extraBronze = Math.max(
      0,
      unlockedCount - (gPlat + gGold + gSilver + gBronze)
    );
    gBronze += extraBronze;
    totalPoints += extraBronze * 15;

    platinumCount += gPlat;
    goldCount += gGold;
    silverCount += gSilver;
    bronzeCount += gBronze;
    totalUnlocked += unlockedCount;
    totalAvailable += totalCount;

    const completionPercent =
      totalCount > 0 ? Math.round((unlockedCount / totalCount) * 100) : 0;
    const hasPlatinum =
      gPlat > 0 || (totalCount > 0 && unlockedCount >= totalCount);

    games.push({
      source_id: inst.source_id,
      game_id: inst.game_id,
      title: inst.title,
      cover_url: inst.cover_url,
      unlocked_count: unlockedCount,
      total_count: totalCount,
      completion_percent: completionPercent,
      bronze_count: gBronze,
      silver_count: gSilver,
      gold_count: gGold,
      has_platinum: hasPlatinum,
      last_unlocked_at: lastUnlockedAt
    });
  }

  games.sort((a, b) => {
    if (b.completion_percent !== a.completion_percent) {
      return b.completion_percent - a.completion_percent;
    }
    return a.title.localeCompare(b.title);
  });

  recentUnlocks.sort(
    (a, b) => Date.parse(b.unlocked_at) - Date.parse(a.unlocked_at)
  );

  const pointsPerLevel = 60;
  const level = 1 + Math.floor(totalPoints / pointsPerLevel);
  const currentRemainder = totalPoints % pointsPerLevel;
  const levelProgressPercent = Math.round(
    (currentRemainder / pointsPerLevel) * 100
  );

  return {
    level,
    level_progress_percent: levelProgressPercent,
    total_points: totalPoints,
    total_unlocked: totalUnlocked,
    total_available: totalAvailable,
    bronze_count: bronzeCount,
    silver_count: silverCount,
    gold_count: goldCount,
    platinum_count: platinumCount,
    games,
    recent_unlocks: recentUnlocks.slice(0, 24)
  };
}

export async function getFriendTrophySummary(
  nodeId: string
): Promise<FriendTrophySummaryView> {
  if (isTauriRuntime()) {
    return invoke<FriendTrophySummaryView>("get_friend_trophy_summary", {
      nodeId
    });
  }
  const store = getDemoStore();
  const friend = store.social.friends.find((f) => f.node_id === nodeId);
  if (!friend || friend.status === "offline") {
    return {
      node_id: nodeId,
      display_name: friend?.display_name ?? "Friend",
      reachable: false,
      level: 0,
      total_points: 0,
      total_unlocked: 0,
      platinum_count: 0,
      gold_count: 0,
      silver_count: 0,
      bronze_count: 0
    };
  }
  const seed = hashSeed(friend.node_id);
  const platinums = 1 + (seed % 4);
  const golds = 6 + (seed % 18);
  const silvers = 18 + (seed % 32);
  const bronzes = 42 + (seed % 64);
  const totalUnlocked = platinums + golds + silvers + bronzes;
  const totalPoints = platinums * 300 + golds * 90 + silvers * 30 + bronzes * 15;
  const level = 8 + (seed % 19);

  return {
    node_id: friend.node_id,
    display_name: friend.display_name,
    reachable: true,
    level,
    total_points: totalPoints,
    total_unlocked: totalUnlocked,
    platinum_count: platinums,
    gold_count: golds,
    silver_count: silvers,
    bronze_count: bronzes
  };
}

export async function exportPeerdeckBackup(): Promise<string> {
  if (isTauriRuntime()) {
    return invoke<string>("export_peerdeck_backup");
  }
  const store = getDemoStore();
  const peerdeckSources: string[] = [];
  const externalSources: Array<{ name: string; url: string }> = [];
  for (const source of store.sources) {
    if (source.source_kind === "external_json") {
      if (source.https_mirrors[0]) {
        externalSources.push({
          name: source.name,
          url: source.https_mirrors[0]
        });
      }
    } else if (source.iroh_node_id) {
      peerdeckSources.push(`peerdeck://${source.iroh_node_id}`);
    } else if (source.https_mirrors[0]) {
      peerdeckSources.push(source.https_mirrors[0]);
    }
  }
  const gameProperties = Object.values(store.propertiesByGame).map((prop) => {
    const env: Record<string, string> = {};
    for (const line of prop.env_vars.split("\n")) {
      const idx = line.indexOf("=");
      if (idx > 0) {
        const key = line.slice(0, idx).trim();
        const val = line.slice(idx + 1).trim();
        if (key) {
          env[key] = val;
        }
      }
    }
    return {
      source_id: prop.source_id,
      game_id: prop.game_id,
      launch_args: prop.launch_options,
      env,
      custom_executable: prop.custom_executable,
      custom_cover_path: prop.cover_url,
      custom_hero_path: prop.hero_url,
      proton_version: prop.proton_version,
      save_dir_override: prop.save_folder_path || null,
      favorite: prop.favorite,
      hidden: false,
      collections: [...prop.collections],
      note_markdown: prop.notes,
      play_status: prop.play_status ?? "",
      personal_rating: prop.personal_rating ?? 0,
      moonlight_app_name: prop.moonlight_app_name ?? null
    };
  });
  const payload = {
    version: 2,
    exported_at: new Date().toISOString(),
    settings: store.settings,
    download_schedule: store.downloadSchedule,
    default_moonlight_host: store.moonlightStatus.default_host,
    peerdeck_sources: peerdeckSources,
    external_sources: externalSources,
    wishlist: store.wishlist,
    game_properties: gameProperties
  };
  return JSON.stringify(payload, null, 2);
}

export async function importPeerdeckBackup(
  backupJson: string
): Promise<BackupImportSummaryView> {
  if (isTauriRuntime()) {
    return invoke<BackupImportSummaryView>("import_peerdeck_backup", {
      backupJson
    });
  }
  let parsed: Record<string, unknown>;
  try {
    const raw = JSON.parse(backupJson);
    if (!raw || typeof raw !== "object" || Array.isArray(raw)) {
      throw new Error("Backup file must be a JSON object.");
    }
    parsed = raw as Record<string, unknown>;
  } catch (error) {
    throw new Error(
      error instanceof Error ? error.message : "Invalid backup JSON file."
    );
  }

  if (parsed.version !== 1 && parsed.version !== 2) {
    throw new Error(`Unsupported backup version: ${String(parsed.version ?? "unknown")}`);
  }

  const store = getDemoStore();
  let sourcesRestored = 0;
  let externalSourcesRestored = 0;
  let propertiesRestored = 0;
  let wishlistImported = 0;
  let settingsRestored = false;

  if (parsed.settings && typeof parsed.settings === "object" && !Array.isArray(parsed.settings)) {
    store.settings = {
      ...store.settings,
      ...(parsed.settings as Partial<AppSettings>)
    };
    settingsRestored = true;
  }

  if (
    parsed.download_schedule &&
    typeof parsed.download_schedule === "object" &&
    !Array.isArray(parsed.download_schedule)
  ) {
    store.downloadSchedule = {
      ...store.downloadSchedule,
      ...(parsed.download_schedule as Partial<DownloadScheduleSettings>)
    };
  }

  if (typeof parsed.default_moonlight_host === "string") {
    store.moonlightStatus = {
      ...store.moonlightStatus,
      default_host: parsed.default_moonlight_host.trim()
    };
  }

  if (Array.isArray(parsed.wishlist)) {
    const existingWishlistKeys = new Set(
      store.wishlist.map((w) => w.normalized_title.trim().toLowerCase())
    );
    for (const rawItem of parsed.wishlist as Array<Record<string, unknown>>) {
      const title = typeof rawItem?.title === "string" ? rawItem.title.trim() : "";
      const norm =
        typeof rawItem?.normalized_title === "string" && rawItem.normalized_title.trim()
          ? rawItem.normalized_title.trim().toLowerCase()
          : normalizeDemoTitle(title);
      if (!title || !norm || existingWishlistKeys.has(norm)) {
        continue;
      }
      existingWishlistKeys.add(norm);
      store.wishlist.push({
        normalized_title: norm,
        title,
        cover_url: typeof rawItem.cover_url === "string" ? rawItem.cover_url : null,
        steam_app_id:
          typeof rawItem.steam_app_id === "number" ? rawItem.steam_app_id : null,
        added_at:
          typeof rawItem.added_at === "string"
            ? rawItem.added_at
            : new Date().toISOString()
      });
      wishlistImported += 1;
    }
  }

  if (Array.isArray(parsed.external_sources)) {
    const existingUrls = new Set(
      store.sources
        .filter((s) => s.source_kind === "external_json" && Boolean(s.https_mirrors[0]))
        .map((s) => s.https_mirrors[0])
    );
    for (const item of parsed.external_sources as Array<{ name?: string; url?: string }>) {
      const url = typeof item?.url === "string" ? item.url.trim() : "";
      if (!url || existingUrls.has(url)) {
        continue;
      }
      existingUrls.add(url);
      const name = typeof item?.name === "string" && item.name.trim() ? item.name.trim() : url;
      store.sources.push({
        source_id: `ext-${Date.now()}-${externalSourcesRestored}`,
        name,
        description: `External JSON catalog (${url})`,
        seq: 1,
        expires_at: new Date(Date.now() + 365 * 86400 * 1000).toISOString(),
        https_mirrors: [url],
        iroh_node_id: null,
        dht_public_key: null,
        quorum_required: 0,
        curators_total: 0,
        entry_count: 0,
        last_synced_at: new Date().toISOString(),
        transport_used: "https",
        source_kind: "external_json"
      });
      externalSourcesRestored += 1;
    }
  }

  if (Array.isArray(parsed.peerdeck_sources)) {
    const existingLinks = new Set<string>();
    for (const s of store.sources) {
      if (s.iroh_node_id) {
        existingLinks.add(`peerdeck://${s.iroh_node_id}`);
      }
      for (const m of s.https_mirrors) {
        existingLinks.add(m);
      }
    }
    for (const rawLink of parsed.peerdeck_sources) {
      const link = typeof rawLink === "string" ? rawLink.trim() : "";
      if (!link || existingLinks.has(link)) {
        continue;
      }
      existingLinks.add(link);
      const isIroh = link.startsWith("peerdeck://") || link.startsWith("opendepot://");
      store.sources.push({
        source_id: `src-restored-${Date.now()}-${sourcesRestored}`,
        name: isIroh ? "Restored Swarm Source" : link,
        description: "Restored from Peerdeck portable backup.",
        seq: 1,
        expires_at: new Date(Date.now() + 365 * 86400 * 1000).toISOString(),
        https_mirrors: isIroh ? [] : [link],
        iroh_node_id: isIroh ? link.replace(/^(peerdeck|opendepot):\/\//, "") : null,
        dht_public_key: null,
        quorum_required: 1,
        curators_total: 1,
        entry_count: 0,
        last_synced_at: new Date().toISOString(),
        transport_used: isIroh ? "iroh" : "https",
        source_kind: "peerdeck"
      });
      sourcesRestored += 1;
    }
  }

  if (Array.isArray(parsed.game_properties)) {
    for (const rawProp of parsed.game_properties as Array<Record<string, unknown>>) {
      const sourceId = typeof rawProp?.source_id === "string" ? rawProp.source_id : "";
      const gameId = typeof rawProp?.game_id === "string" ? rawProp.game_id : "";
      if (!sourceId || !gameId) {
        continue;
      }
      const existing = store.propertiesByGame[gameId];
      const envObj =
        rawProp.env && typeof rawProp.env === "object" && !Array.isArray(rawProp.env)
          ? (rawProp.env as Record<string, string>)
          : {};
      const envText = Object.entries(envObj)
        .map(([k, v]) => `${k}=${v}`)
        .join("\n");
      store.propertiesByGame[gameId] = {
        source_id: sourceId,
        game_id: gameId,
        title: existing?.title ?? gameId,
        version: existing?.version ?? "1.0.0",
        summary: existing?.summary ?? "",
        executable: existing?.executable ?? `${gameId}.exe`,
        custom_executable:
          typeof rawProp.custom_executable === "string" ? rawProp.custom_executable : null,
        launch_options: typeof rawProp.launch_args === "string" ? rawProp.launch_args : "",
        env_vars: envText,
        proton_version:
          typeof rawProp.proton_version === "string" ? rawProp.proton_version : "Native",
        save_folder_path:
          typeof rawProp.save_dir_override === "string" ? rawProp.save_dir_override : "",
        notes: typeof rawProp.note_markdown === "string" ? rawProp.note_markdown : "",
        favorite: Boolean(rawProp.favorite),
        collections: Array.isArray(rawProp.collections)
          ? rawProp.collections.filter((c): c is string => typeof c === "string")
          : [],
        cover_url:
          typeof rawProp.custom_cover_path === "string"
            ? rawProp.custom_cover_path
            : (existing?.cover_url ?? null),
        hero_url:
          typeof rawProp.custom_hero_path === "string"
            ? rawProp.custom_hero_path
            : (existing?.hero_url ?? null),
        is_local_share: existing?.is_local_share ?? false,
        play_status:
          typeof rawProp.play_status === "string"
            ? (rawProp.play_status as PlayStatus)
            : (existing?.play_status ?? ""),
        personal_rating:
          typeof rawProp.personal_rating === "number"
            ? rawProp.personal_rating
            : (existing?.personal_rating ?? 0),
        moonlight_app_name:
          typeof rawProp.moonlight_app_name === "string"
            ? rawProp.moonlight_app_name
            : (existing?.moonlight_app_name ?? null)
      };
      propertiesRestored += 1;
    }
  }

  return {
    sources_restored: sourcesRestored,
    external_sources_restored: externalSourcesRestored,
    external_sources_imported: externalSourcesRestored,
    properties_restored: propertiesRestored,
    settings_restored: settingsRestored,
    wishlist_imported: wishlistImported
  };
}

function extractDemoInfohash(uri: string): string {
  const match = uri.match(/xt=urn:btih:([a-zA-Z0-9]+)/i);
  return match ? match[1].toLowerCase() : hashSeed(uri).toString(16).padStart(40, "0");
}

function buildDemoTorrentFiles(
  downloadKey: string,
  totalBytes: number,
  keepLanguages: string[],
  isPortable = false
): TorrentFileEntry[] {
  const keepSet = new Set(keepLanguages.map((lang) => lang.trim().toLowerCase()));
  const baseTotal = Math.max(2_000_000_000, totalBytes);
  const coreMain = Math.round(baseTotal * 0.44);
  const coreAssets = Math.round(baseTotal * 0.24);
  const voiceUnit = Math.round(baseTotal * 0.055);
  const videoUnit = Math.round(baseTotal * 0.08);
  const slug = downloadKey.split(":").pop() || "release";

  if (isPortable) {
    const exeName = slug
      .replace(/[^a-zA-Z0-9]+/g, " ")
      .trim()
      .split(/\s+/)
      .filter((part) => !/^\d+$/.test(part))
      .map((part) => part.charAt(0).toUpperCase() + part.slice(1))
      .join("") || "Game";
    const portableEntries: Array<{
      path: string;
      size_bytes: number;
      is_optional_repack: boolean;
      detected_language: string | null;
    }> = [
      {
        path: `${slug}/${exeName}.exe`,
        size_bytes: 84_200_000,
        is_optional_repack: false,
        detected_language: null
      },
      {
        path: `${slug}/Engine/Binaries/Win64/GameRuntime.dll`,
        size_bytes: 42_600_000,
        is_optional_repack: false,
        detected_language: null
      },
      {
        path: `${slug}/Content/Paks/pakchunk0-Windows.pak`,
        size_bytes: coreMain,
        is_optional_repack: false,
        detected_language: null
      },
      {
        path: `${slug}/Content/Paks/pakchunk1-Assets.pak`,
        size_bytes: coreAssets,
        is_optional_repack: false,
        detected_language: null
      },
      {
        path: `${slug}/Content/Audio/voice-english.pak`,
        size_bytes: voiceUnit,
        is_optional_repack: true,
        detected_language: "english"
      },
      {
        path: `${slug}/Content/Audio/voice-russian.pak`,
        size_bytes: Math.round(voiceUnit * 0.94),
        is_optional_repack: true,
        detected_language: "russian"
      },
      {
        path: `${slug}/_CommonRedist/vcredist_x64.exe`,
        size_bytes: 25_400_000,
        is_optional_repack: false,
        detected_language: null
      }
    ];
    return portableEntries.map((item, index) => {
      const recommended =
        !item.is_optional_repack ||
        (item.detected_language !== null &&
          (keepSet.size === 0 || keepSet.has(item.detected_language)));
      return {
        index,
        path: item.path,
        size_bytes: item.size_bytes,
        is_optional_repack: item.is_optional_repack,
        detected_language: item.detected_language,
        recommended_selected: recommended
      };
    });
  }

  const entries: Array<{
    path: string;
    size_bytes: number;
    is_optional_repack: boolean;
    detected_language: string | null;
  }> = [
    {
      path: `${slug}/setup.exe`,
      size_bytes: 18_400_000,
      is_optional_repack: false,
      detected_language: null
    },
    {
      path: `${slug}/fg-01-core.bin`,
      size_bytes: coreMain,
      is_optional_repack: false,
      detected_language: null
    },
    {
      path: `${slug}/fg-02-assets.bin`,
      size_bytes: coreAssets,
      is_optional_repack: false,
      detected_language: null
    },
    {
      path: `${slug}/fg-selective-english.bin`,
      size_bytes: voiceUnit,
      is_optional_repack: true,
      detected_language: "english"
    },
    {
      path: `${slug}/fg-selective-russian.bin`,
      size_bytes: Math.round(voiceUnit * 0.94),
      is_optional_repack: true,
      detected_language: "russian"
    },
    {
      path: `${slug}/fg-selective-french.bin`,
      size_bytes: Math.round(voiceUnit * 0.92),
      is_optional_repack: true,
      detected_language: "french"
    },
    {
      path: `${slug}/fg-selective-german.bin`,
      size_bytes: Math.round(voiceUnit * 0.9),
      is_optional_repack: true,
      detected_language: "german"
    },
    {
      path: `${slug}/fg-selective-japanese.bin`,
      size_bytes: Math.round(voiceUnit * 1.05),
      is_optional_repack: true,
      detected_language: "japanese"
    },
    {
      path: `${slug}/fg-optional-4k-videos.bin`,
      size_bytes: videoUnit,
      is_optional_repack: true,
      detected_language: null
    }
  ];

  return entries.map((item, index) => {
    const recommended =
      !item.is_optional_repack ||
      (item.detected_language !== null &&
        (keepSet.size === 0 || keepSet.has(item.detected_language)));
    return {
      index,
      path: item.path,
      size_bytes: item.size_bytes,
      is_optional_repack: item.is_optional_repack,
      detected_language: item.detected_language,
      recommended_selected: recommended
    };
  });
}

export async function probeMagnetHealth(
  uris: string[]
): Promise<MagnetHealthView[]> {
  if (uris.length === 0) {
    return [];
  }
  if (isTauriRuntime()) {
    return invoke<MagnetHealthView[]>("probe_magnet_health", { uris });
  }
  return uris.map((uri) => {
    const infohash = extractDemoInfohash(uri);
    const seed = hashSeed(infohash);
    const seeders = 18 + (seed % 260);
    const leechers = 4 + (seed % 52);
    const completed = seeders * 6 + (seed % 900);
    return {
      uri,
      infohash,
      seeders,
      leechers,
      completed,
      trackers_responded: 3 + (seed % 4)
    };
  });
}

export async function inspectExternalTorrentFiles(
  downloadKey: string,
  uriIndex?: number,
  keepLanguages?: string[]
): Promise<TorrentFileEntry[]> {
  if (isTauriRuntime()) {
    return invoke<TorrentFileEntry[]>("inspect_external_torrent_files", {
      downloadKey,
      uriIndex: uriIndex ?? null,
      keepLanguages: keepLanguages ?? null
    });
  }
  const store = getDemoStore();
  const option = store.externalOptions.find(
    (item) => item.download_key === downloadKey
  );
  const langs =
    keepLanguages ??
    store.settings.preferred_repack_languages ??
    ["english", "russian"];
  const isPortable = Boolean(
    option &&
      /\b(portable|pre[\s-]?installed|preinstalled|steam[\s-]?rip|steamrip|unpacked|no[\s-]?install|direct[\s-]?play)\b/i.test(
        `${option.raw_title} ${option.source_name}`
      )
  );
  return buildDemoTorrentFiles(
    downloadKey,
    option?.file_size_bytes ?? 24_000_000_000,
    langs,
    isPortable
  );
}

export async function listCompatRunners(): Promise<CompatRunnerInfo[]> {
  if (isTauriRuntime()) {
    return invoke<CompatRunnerInfo[]>("list_compat_runners");
  }
  return [
    {
      id: "crossover",
      name: "CrossOver 24",
      kind: "crossover",
      executable_path: "/Applications/CrossOver.app/Contents/SharedSupport/CrossOver/bin/wine",
      platform: "macos"
    },
    {
      id: "whisky",
      name: "Whisky (GPTK)",
      kind: "whisky",
      executable_path: "/Applications/Whisky.app/Contents/MacOS/WhiskyCmd",
      platform: "macos"
    },
    {
      id: "wine-stable",
      name: "Wine 9.0",
      kind: "wine",
      executable_path: "/usr/local/bin/wine64",
      platform: "macos"
    },
    {
      id: "proton-experimental",
      name: "Steam Proton Experimental",
      kind: "proton",
      executable_path: "~/.steam/root/steamapps/common/Proton - Experimental/proton",
      platform: "linux"
    },
    {
      id: "ge-proton-9-20",
      name: "GE-Proton 9-20",
      kind: "ge-proton",
      executable_path: "~/.steam/root/compatibilitytools.d/GE-Proton9-20/proton",
      platform: "linux"
    }
  ];
}

export async function addExternalSourcesBulk(
  urls: string[]
): Promise<BulkSourceImportResult> {
  if (isTauriRuntime()) {
    return invoke<BulkSourceImportResult>("add_external_sources_bulk", { urls });
  }
  const store = getDemoStore();
  const existingUrls = new Set(
    store.sources.flatMap((src) => src.https_mirrors.map((m) => m.trim().toLowerCase()))
  );
  let added = 0;
  let skipped = 0;
  const failed: string[] = [];

  for (const raw of urls) {
    const clean = raw.trim();
    if (!clean) {
      continue;
    }
    if (!/^https?:\/\//i.test(clean)) {
      failed.push(clean);
      continue;
    }
    if (existingUrls.has(clean.toLowerCase())) {
      skipped += 1;
      continue;
    }
    existingUrls.add(clean.toLowerCase());
    await addSourceHttps(clean);
    added += 1;
  }

  return { added, skipped, failed };
}

export async function pickJsonFile(): Promise<string | null> {
  if (isTauriRuntime()) {
    return invoke<string | null>("pick_json_file");
  }
  return null;
}

export async function importLocalJsonFile(filePath: string): Promise<SourceView> {
  if (isTauriRuntime()) {
    return invoke<SourceView>("import_local_json_file", { filePath });
  }
  const leaf = filePath.replace(/\\/g, "/").split("/").filter(Boolean).pop() ?? "";
  const baseName = leaf.replace(/\.json$/i, "").trim() || "Local JSON Catalog";
  return importLocalJsonSource(baseName, JSON.stringify({ name: baseName, downloads: [] }));
}

function parseDemoJsonFileSize(raw: unknown): { text: string; bytes: number } {
  if (typeof raw === "number" && Number.isFinite(raw) && raw > 0) {
    return { text: formatBytes(raw), bytes: Math.round(raw) };
  }
  if (typeof raw === "string") {
    const trimmed = raw.trim();
    if (trimmed) {
      const numMatch = trimmed.match(/^([\d.,]+)\s*(b|kb|kib|mb|mib|gb|gib|tb|tib)?$/i);
      if (numMatch) {
        const value = Number.parseFloat(numMatch[1].replace(",", "."));
        const unit = (numMatch[2] || "b").toLowerCase();
        if (Number.isFinite(value) && value >= 0) {
          const factorMap: Record<string, number> = {
            b: 1,
            kb: 1024,
            kib: 1024,
            mb: 1024 ** 2,
            mib: 1024 ** 2,
            gb: 1024 ** 3,
            gib: 1024 ** 3,
            tb: 1024 ** 4,
            tib: 1024 ** 4
          };
          const bytes = Math.round(value * (factorMap[unit] ?? 1));
          return { text: trimmed, bytes: bytes > 0 ? bytes : 15_247_000_000 };
        }
      }
      return { text: trimmed, bytes: 15_247_000_000 };
    }
  }
  return { text: "14.2 GB", bytes: 15_247_000_000 };
}

function parseDemoJsonUploadDate(raw: unknown): string | null {
  if (typeof raw === "string") {
    const trimmed = raw.trim();
    return trimmed || null;
  }
  if (typeof raw === "number" && Number.isFinite(raw) && raw > 0) {
    const ms = raw > 1e11 ? raw : raw * 1000;
    const date = new Date(ms);
    if (!Number.isNaN(date.getTime())) {
      return date.toISOString();
    }
  }
  return null;
}

function extractDemoJsonUris(item: Record<string, unknown>): string[] {
  const listCandidates = [item.uris, item.urls, item.links];
  for (const candidate of listCandidates) {
    if (Array.isArray(candidate)) {
      const cleaned = candidate
        .filter((u): u is string => typeof u === "string")
        .map((u) => u.trim())
        .filter(Boolean);
      if (cleaned.length > 0) {
        return cleaned;
      }
    }
  }
  const singleCandidates = [item.uri, item.url, item.magnet];
  for (const candidate of singleCandidates) {
    if (typeof candidate === "string" && candidate.trim()) {
      return [candidate.trim()];
    }
  }
  return [];
}

export async function importLocalJsonSource(
  name: string | null,
  jsonContent: string
): Promise<SourceView> {
  if (isTauriRuntime()) {
    return invoke<SourceView>("import_local_json_source", {
      name,
      jsonContent
    });
  }
  const cleanedJson = jsonContent.replace(/^\uFEFF/, "").trim();
  let parsedRoot: unknown;
  try {
    parsedRoot = JSON.parse(cleanedJson);
  } catch (error) {
    throw new Error(
      error instanceof Error ? error.message : "Invalid JSON catalog file."
    );
  }

  let parsedName = "";
  let rawEntries: unknown[] = [];

  if (Array.isArray(parsedRoot)) {
    rawEntries = parsedRoot;
  } else if (parsedRoot && typeof parsedRoot === "object") {
    const obj = parsedRoot as Record<string, unknown>;
    if (typeof obj.name === "string" && obj.name.trim()) {
      parsedName = obj.name.trim();
    } else if (typeof obj.title === "string" && obj.title.trim()) {
      parsedName = obj.title.trim();
    }
    const listCandidate =
      obj.downloads ?? obj.games ?? obj.items ?? obj.entries ?? obj.data;
    if (Array.isArray(listCandidate)) {
      rawEntries = listCandidate;
    } else {
      throw new Error(
        "JSON source must be a catalog array or an object with downloads, games, items, entries, or data."
      );
    }
  } else {
    throw new Error("JSON source must be an object or array.");
  }

  const sourceName = (name && name.trim()) || parsedName || "Local JSON Catalog";
  const sourceId = `src-local-json-${Date.now()}`;
  const store = getDemoStore();
  let addedCount = 0;

  for (let i = 0; i < rawEntries.length; i += 1) {
    const rawItem = rawEntries[i];
    if (!rawItem || typeof rawItem !== "object" || Array.isArray(rawItem)) {
      continue;
    }
    const item = rawItem as Record<string, unknown>;
    const title =
      (typeof item.title === "string" && item.title.trim()) ||
      (typeof item.name === "string" && item.name.trim()) ||
      "";
    const uris = extractDemoJsonUris(item);
    if (!title || uris.length === 0) {
      continue;
    }
    const uri = uris[0];
    const protocol: "magnet" | "http" = uri.toLowerCase().startsWith("magnet:")
      ? "magnet"
      : "http";
    const parsedSize = parseDemoJsonFileSize(
      item.fileSize ?? item.file_size ?? item.size
    );
    const uploadDate = parseDemoJsonUploadDate(
      item.uploadDate ?? item.upload_date ?? item.date
    );
    store.externalOptions.push({
      option_id: `ext-${sourceId}-${i}`,
      normalized_title: normalizeDemoTitle(title),
      title,
      source_id: sourceId,
      source_name: sourceName,
      download_key: `ext:${sourceId}:${i}`,
      raw_title: title,
      protocol,
      uri,
      file_size_text: parsedSize.text,
      file_size_bytes: parsedSize.bytes,
      upload_date: uploadDate,
      genres: ["Community"],
      summary: `Imported from local JSON catalog ${sourceName}.`,
      steam_app_id: null
    });
    addedCount += 1;
  }

  const created: SourceView = {
    source_id: sourceId,
    name: sourceName,
    description: `Local JSON catalog imported with ${addedCount} ${addedCount === 1 ? "entry" : "entries"}.`,
    seq: 1,
    expires_at: "2027-12-31T00:00:00Z",
    https_mirrors: [],
    dht_public_key: null,
    iroh_node_id: null,
    quorum_required: 0,
    curators_total: 0,
    last_synced_at: new Date().toISOString(),
    transport_used: "Local JSON",
    entry_count: addedCount,
    source_kind: "external_json"
  };
  store.sources = [created, ...store.sources];
  return created;
}

export async function checkInstallDiskSpace(
  targetDir: string,
  requiredBytes: number,
  needsExtractionHeadroom = false
): Promise<DiskSpaceCheckView> {
  if (isTauriRuntime()) {
    return invoke<DiskSpaceCheckView>("check_install_disk_space", {
      targetDir,
      requiredBytes,
      needsExtractionHeadroom: Boolean(needsExtractionHeadroom)
    });
  }
  const store = getDemoStore();
  const normalizedTarget = targetDir.trim().toLowerCase();
  const folder =
    store.libraryFolders.find(
      (f) =>
        f.path.trim().toLowerCase() === normalizedTarget ||
        f.folder_id.trim().toLowerCase() === normalizedTarget
    ) ??
    store.libraryFolders.find((f) => f.is_default) ??
    store.libraryFolders[0];
  const freeBytes = folder?.free_bytes ?? 500_000_000_000;
  const headroomBytes = needsExtractionHeadroom
    ? Math.round(requiredBytes * 1.25)
    : requiredBytes;
  const recommendedBytes = Math.max(headroomBytes, Math.round(requiredBytes * 1.25));
  const sufficient = requiredBytes <= 0 || freeBytes >= headroomBytes;
  const shortfallBytes = sufficient ? 0 : Math.max(0, headroomBytes - freeBytes);

  let suggestedFolder: LibraryFolderView | null = null;
  if (!sufficient) {
    const candidates = store.libraryFolders
      .filter(
        (f) => f.folder_id !== folder?.folder_id && f.free_bytes >= headroomBytes
      )
      .sort((a, b) => b.free_bytes - a.free_bytes);
    suggestedFolder = candidates[0] ?? null;
  }

  let warningMessage: string | null = null;
  if (!sufficient) {
    warningMessage = `Not enough free space on ${folder?.label ?? "this drive"}. Free at least ${formatBytes(shortfallBytes)} more before installing.`;
  } else if (requiredBytes > 0 && freeBytes < recommendedBytes) {
    warningMessage = `Low headroom on ${folder?.label ?? "this drive"}. Recommended free space is ${formatBytes(recommendedBytes)} to allow temporary extraction files.`;
  }

  return {
    free_bytes: freeBytes,
    required_bytes: requiredBytes,
    recommended_bytes: recommendedBytes,
    headroom_bytes: headroomBytes,
    has_enough_space: sufficient,
    sufficient,
    shortfall_bytes: shortfallBytes,
    warning_message: warningMessage,
    suggested_folder_id: suggestedFolder?.folder_id ?? null,
    suggested_folder_label: suggestedFolder?.label ?? null,
    suggested_folder_free_bytes: suggestedFolder?.free_bytes ?? null
  };
}

export async function autoDiscoverPcGameFolders(): Promise<DiscoveredPcGameView[]> {
  if (isTauriRuntime()) {
    return invoke<DiscoveredPcGameView[]>("auto_discover_pc_game_folders");
  }
  return [
    {
      title: "Balatro",
      folder_path: "D:\\SteamLibrary\\steamapps\\common\\Balatro",
      executable: "Balatro.exe",
      size_bytes: 165_000_000,
      launcher_hint: "Steam",
      launcher_source: "Steam",
      steam_app_id: 2379780,
      playtime_seconds: 51_420
    },
    {
      title: "Control Ultimate Edition",
      folder_path: "C:\\Program Files\\Epic Games\\Control",
      executable: "Control_DX12.exe",
      size_bytes: 42_100_000_000,
      launcher_hint: "Epic",
      launcher_source: "Epic",
      steam_app_id: null,
      playtime_seconds: null
    },
    {
      title: "Cyberpunk 2077",
      folder_path: "D:\\GOG Games\\Cyberpunk 2077",
      executable: "bin/x64/Cyberpunk2077.exe",
      size_bytes: 74_200_000_000,
      launcher_hint: "GOG",
      launcher_source: "GOG",
      steam_app_id: null,
      playtime_seconds: null
    },
    {
      title: "Hollywood Animal",
      folder_path: "E:\\Games\\Hollywood Animal",
      executable: "HollywoodAnimal.exe",
      size_bytes: 8_420_000_000,
      launcher_hint: "Local",
      launcher_source: "Local",
      steam_app_id: null,
      playtime_seconds: null
    }
  ];
}

function normalizeDemoModOrder(list: InstalledModView[]): InstalledModView[] {
  const ordered = [...list].sort((a, b) => a.load_order - b.load_order);
  return ordered.map((item, idx) => ({
    ...item,
    load_order: idx
  }));
}

export async function listInstalledMods(
  sourceId: string,
  gameId: string
): Promise<InstalledModView[]> {
  if (isTauriRuntime()) {
    return invoke<InstalledModView[]>("list_installed_mods", {
      sourceId,
      gameId
    });
  }
  const key = `${sourceId}::${gameId}`;
  const store = getDemoStore();
  const normalized = normalizeDemoModOrder(store.installedModsByGame[key] ?? []);
  store.installedModsByGame[key] = normalized;
  return normalized.map((item) => ({ ...item }));
}

export async function pickModFileOrFolder(
  pickFolder?: boolean
): Promise<string | null> {
  if (isTauriRuntime()) {
    return invoke<string | null>("pick_mod_file_or_folder", {
      pickFolder: Boolean(pickFolder)
    });
  }
  return pickFolder
    ? "C:\\Users\\David\\Downloads\\HD-Texture-Overhaul"
    : "C:\\Users\\David\\Downloads\\Community-QoL-Pack-v1.2.zip";
}

export async function installLocalMod(
  sourceId: string,
  gameId: string,
  modPath: string,
  name?: string,
  targetSubdir?: string
): Promise<InstalledModView> {
  if (isTauriRuntime()) {
    return invoke<InstalledModView>("install_local_mod", {
      sourceId,
      gameId,
      modPath,
      name: name ?? null,
      targetSubdir: targetSubdir ?? null
    });
  }
  const store = getDemoStore();
  const key = `${sourceId}::${gameId}`;
  const existing = normalizeDemoModOrder(store.installedModsByGame[key] ?? []);
  const rawLeaf = modPath.replace(/\\/g, "/").split("/").filter(Boolean).pop() ?? "Local Mod";
  const inferredName = rawLeaf.replace(/\.zip$/i, "").trim() || "Local Mod";
  const cleanSubdir = (targetSubdir ?? "").trim().replace(/^[/\\]+|[/\\]+$/g, "");
  const installedGame = store.installed.find(
    (g) => g.source_id === sourceId && g.game_id === gameId
  );
  const basePath = installedGame?.install_path ?? `C:\\Games\\Peerdeck\\${gameId}`;
  const modId = `local-mod-${Date.now().toString(36)}`;
  const created: InstalledModView = {
    source_id: sourceId,
    game_id: gameId,
    mod_id: modId,
    name: name?.trim() || inferredName,
    version: "1.0.0",
    target_subdir: cleanSubdir,
    enabled: true,
    install_path: cleanSubdir ? `${basePath}\\${cleanSubdir.replace(/\//g, "\\")}` : basePath,
    file_count: 14,
    load_order: existing.length
  };
  const prefix = cleanSubdir ? `${cleanSubdir}/` : "data/";
  store.modFilesByModId[modId] = [
    `${prefix}shaders/lighting.cfg`,
    `${prefix}${modId}.pak`
  ];
  store.installedModsByGame[key] = normalizeDemoModOrder([...existing, created]);
  return { ...created };
}

export async function setLocalModEnabled(
  sourceId: string,
  gameId: string,
  modId: string,
  enabled: boolean
): Promise<InstalledModView[]> {
  if (isTauriRuntime()) {
    return invoke<InstalledModView[]>("set_local_mod_enabled", {
      sourceId,
      gameId,
      modId,
      enabled
    });
  }
  const store = getDemoStore();
  const key = `${sourceId}::${gameId}`;
  const list = normalizeDemoModOrder(store.installedModsByGame[key] ?? []);
  const target = list.find((item) => item.mod_id === modId);
  if (!target) {
    throw new Error("Mod not found");
  }
  target.enabled = enabled;
  store.installedModsByGame[key] = list;
  return list.map((item) => ({ ...item }));
}

export async function uninstallLocalMod(
  sourceId: string,
  gameId: string,
  modId: string
): Promise<InstalledModView[]> {
  if (isTauriRuntime()) {
    return invoke<InstalledModView[]>("uninstall_local_mod", {
      sourceId,
      gameId,
      modId
    });
  }
  const store = getDemoStore();
  const key = `${sourceId}::${gameId}`;
  const remaining = (store.installedModsByGame[key] ?? []).filter(
    (item) => item.mod_id !== modId
  );
  delete store.modFilesByModId[modId];
  const normalized = normalizeDemoModOrder(remaining);
  store.installedModsByGame[key] = normalized;
  return normalized.map((item) => ({ ...item }));
}

export async function detectModConflicts(
  sourceId: string,
  gameId: string
): Promise<ModConflictReportView> {
  if (isTauriRuntime()) {
    return invoke<ModConflictReportView>("detect_mod_conflicts", {
      sourceId,
      gameId
    });
  }
  const store = getDemoStore();
  const key = `${sourceId}::${gameId}`;
  const orderedEnabled = normalizeDemoModOrder(
    store.installedModsByGame[key] ?? []
  ).filter((mod) => mod.enabled);
  const pathMap = new Map<string, InstalledModView[]>();
  for (const mod of orderedEnabled) {
    const files = store.modFilesByModId[mod.mod_id] ?? [];
    for (const relPath of files) {
      const normalizedPath = relPath.replace(/\\/g, "/").trim();
      if (!normalizedPath) {
        continue;
      }
      const bucket = pathMap.get(normalizedPath) ?? [];
      bucket.push(mod);
      pathMap.set(normalizedPath, bucket);
    }
  }
  const conflicts: ModFileConflictView[] = [];
  const conflictingIds = new Set<string>();
  const sortedPaths = Array.from(pathMap.keys()).sort((a, b) =>
    a.localeCompare(b)
  );
  for (const relPath of sortedPaths) {
    const modsForPath = pathMap.get(relPath) ?? [];
    if (modsForPath.length < 2) {
      continue;
    }
    const winner = modsForPath[modsForPath.length - 1];
    for (const item of modsForPath) {
      conflictingIds.add(item.mod_id);
    }
    conflicts.push({
      rel_path: relPath,
      mod_ids: modsForPath.map((item) => item.mod_id),
      mod_names: modsForPath.map((item) => item.name),
      winning_mod_id: winner.mod_id,
      winning_mod_name: winner.name
    });
  }
  return {
    source_id: sourceId,
    game_id: gameId,
    total_conflicts: conflicts.length,
    conflicting_mod_ids: Array.from(conflictingIds),
    conflicts
  };
}

export async function reorderLocalMod(
  sourceId: string,
  gameId: string,
  modId: string,
  direction: "up" | "down"
): Promise<InstalledModView[]> {
  if (isTauriRuntime()) {
    return invoke<InstalledModView[]>("reorder_local_mod", {
      sourceId,
      gameId,
      modId,
      direction
    });
  }
  const store = getDemoStore();
  const key = `${sourceId}::${gameId}`;
  const list = normalizeDemoModOrder(store.installedModsByGame[key] ?? []);
  const idx = list.findIndex((item) => item.mod_id === modId);
  if (idx === -1) {
    throw new Error("Mod not found");
  }
  const swapIdx = direction === "up" ? idx - 1 : idx + 1;
  if (swapIdx >= 0 && swapIdx < list.length) {
    const temp = list[idx];
    list[idx] = list[swapIdx];
    list[swapIdx] = temp;
  }
  const reindexed = list.map((item, orderIdx) => ({
    ...item,
    load_order: orderIdx
  }));
  store.installedModsByGame[key] = reindexed;
  return reindexed.map((item) => ({ ...item }));
}

export async function listModProfiles(
  sourceId: string,
  gameId: string
): Promise<ModProfileView[]> {
  if (isTauriRuntime()) {
    return invoke<ModProfileView[]>("list_mod_profiles", {
      sourceId,
      gameId
    });
  }
  const store = getDemoStore();
  const key = `${sourceId}::${gameId}`;
  return (store.modProfilesByGame[key] ?? []).map((profile) => ({
    ...profile,
    enabled_mod_ids: [...profile.enabled_mod_ids],
    mod_order: [...profile.mod_order]
  }));
}

export async function saveModProfile(
  sourceId: string,
  gameId: string,
  name: string
): Promise<ModProfileView> {
  if (isTauriRuntime()) {
    return invoke<ModProfileView>("save_mod_profile", {
      sourceId,
      gameId,
      name
    });
  }
  const trimmedName = name.trim().slice(0, 64);
  if (!trimmedName) {
    throw new Error("Profile name cannot be empty");
  }
  const store = getDemoStore();
  const key = `${sourceId}::${gameId}`;
  const mods = normalizeDemoModOrder(store.installedModsByGame[key] ?? []);
  const enabledModIds = mods.filter((item) => item.enabled).map((item) => item.mod_id);
  const modOrder = mods.map((item) => item.mod_id);
  const existing = store.modProfilesByGame[key] ?? [];
  const matchIdx = existing.findIndex(
    (item) => item.name.toLowerCase() === trimmedName.toLowerCase()
  );
  const nowIso = new Date().toISOString();
  let saved: ModProfileView;
  if (matchIdx >= 0) {
    saved = {
      ...existing[matchIdx],
      name: trimmedName,
      enabled_mod_ids: enabledModIds,
      mod_order: modOrder,
      updated_at: nowIso
    };
    existing[matchIdx] = saved;
    store.modProfilesByGame[key] = [...existing];
  } else {
    saved = {
      profile_id: `profile-${Date.now().toString(36)}`,
      source_id: sourceId,
      game_id: gameId,
      name: trimmedName,
      enabled_mod_ids: enabledModIds,
      mod_order: modOrder,
      updated_at: nowIso
    };
    store.modProfilesByGame[key] = [...existing, saved];
  }
  return {
    ...saved,
    enabled_mod_ids: [...saved.enabled_mod_ids],
    mod_order: [...saved.mod_order]
  };
}

export async function applyModProfile(
  sourceId: string,
  gameId: string,
  profileId: string
): Promise<InstalledModView[]> {
  if (isTauriRuntime()) {
    return invoke<InstalledModView[]>("apply_mod_profile", {
      sourceId,
      gameId,
      profileId
    });
  }
  const store = getDemoStore();
  const key = `${sourceId}::${gameId}`;
  const profiles = store.modProfilesByGame[key] ?? [];
  const profile = profiles.find((item) => item.profile_id === profileId);
  if (!profile) {
    throw new Error("Mod profile not found");
  }
  const current = normalizeDemoModOrder(store.installedModsByGame[key] ?? []);
  const enabledSet = new Set(profile.enabled_mod_ids);
  const rankMap = new Map<string, number>();
  profile.mod_order.forEach((modId, idx) => {
    rankMap.set(modId, idx);
  });
  const ordered = [...current]
    .sort((a, b) => {
      const rankA = rankMap.has(a.mod_id)
        ? (rankMap.get(a.mod_id) as number)
        : profile.mod_order.length + a.load_order;
      const rankB = rankMap.has(b.mod_id)
        ? (rankMap.get(b.mod_id) as number)
        : profile.mod_order.length + b.load_order;
      return rankA - rankB;
    })
    .map((item, idx) => ({
      ...item,
      enabled: enabledSet.has(item.mod_id),
      load_order: idx
    }));
  store.installedModsByGame[key] = ordered;
  return ordered.map((item) => ({ ...item }));
}

export async function deleteModProfile(
  sourceId: string,
  gameId: string,
  profileId: string
): Promise<ModProfileView[]> {
  if (isTauriRuntime()) {
    return invoke<ModProfileView[]>("delete_mod_profile", {
      sourceId,
      gameId,
      profileId
    });
  }
  const store = getDemoStore();
  const key = `${sourceId}::${gameId}`;
  store.modProfilesByGame[key] = (store.modProfilesByGame[key] ?? []).filter(
    (item) => item.profile_id !== profileId
  );
  return (store.modProfilesByGame[key] ?? []).map((profile) => ({
    ...profile,
    enabled_mod_ids: [...profile.enabled_mod_ids],
    mod_order: [...profile.mod_order]
  }));
}

export async function listFriendChatMessages(
  peerNodeId: string,
  limit?: number
): Promise<ChatMessageView[]> {
  if (isTauriRuntime()) {
    return invoke<ChatMessageView[]>("list_friend_chat_messages", {
      peerNodeId,
      limit: limit ?? null
    });
  }
  const store = getDemoStore();
  const all = store.chatMessagesByPeer[peerNodeId] ?? [];
  const slice = typeof limit === "number" && limit > 0 ? all.slice(-limit) : all;
  return slice.map((item) => ({
    ...item,
    game_card: item.game_card ? { ...item.game_card } : null
  }));
}

export async function sendFriendChatMessage(
  peerNodeId: string,
  body: string,
  gameCard?: ChatGameCardView | null
): Promise<ChatMessageView> {
  if (isTauriRuntime()) {
    return invoke<ChatMessageView>("send_friend_chat_message", {
      peerNodeId,
      body,
      gameCard: gameCard ?? null
    });
  }
  const store = getDemoStore();
  const friend = store.social.friends.find((f) => f.node_id === peerNodeId);
  const delivered = Boolean(friend && friend.status !== "offline");
  const created: ChatMessageView = {
    message_id: `msg-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`,
    sender_node_id: store.social.node_id,
    recipient_node_id: peerNodeId,
    sender_display_name: store.social.display_name,
    body: body.trim(),
    game_card: gameCard ? { ...gameCard } : null,
    sent_at: new Date().toISOString(),
    is_self: true,
    delivered
  };
  const existing = store.chatMessagesByPeer[peerNodeId] ?? [];
  store.chatMessagesByPeer[peerNodeId] = [...existing, created];
  return {
    ...created,
    game_card: created.game_card ? { ...created.game_card } : null
  };
}

export async function markFriendChatRead(peerNodeId: string): Promise<void> {
  if (isTauriRuntime()) {
    await invoke<unknown>("mark_friend_chat_read", { peerNodeId });
    return;
  }
  const store = getDemoStore();
  delete store.unreadChatByPeer[peerNodeId];
}

export async function getUnreadChatCounts(): Promise<UnreadChatCountsView> {
  if (isTauriRuntime()) {
    return invoke<UnreadChatCountsView>("get_unread_chat_counts");
  }
  const store = getDemoStore();
  const byPeer: Record<string, number> = {};
  let total = 0;
  for (const [peerId, count] of Object.entries(store.unreadChatByPeer)) {
    if (count > 0) {
      byPeer[peerId] = count;
      total += count;
    }
  }
  return { total, by_peer: byPeer };
}

export async function getGamingActivitySummary(
  days?: number
): Promise<GamingActivitySummaryView> {
  const windowDays = days ?? 30;
  if (isTauriRuntime()) {
    return invoke<GamingActivitySummaryView>("get_gaming_activity_summary", {
      days: windowDays
    });
  }
  return {
    total_seconds_30d: 153_000,
    sessions_count_30d: 18,
    current_streak_days: 5,
    longest_streak_days: 12,
    top_games: [
      {
        source_id: "src-indie-commons",
        game_id: "starlight-foundry",
        title: "Starlight Foundry",
        seconds: 84_600,
        sessions: 9
      },
      {
        source_id: "src-libre-arcade",
        game_id: "vector-drift-zero",
        title: "Vector Drift Zero",
        seconds: 45_000,
        sessions: 6
      },
      {
        source_id: "src-libre-arcade",
        game_id: "obsidian-protocol",
        title: "Obsidian Protocol",
        seconds: 23_400,
        sessions: 3
      }
    ]
  };
}

export async function getStorageDiagnostics(): Promise<StorageDiagnosticsView> {
  if (isTauriRuntime()) {
    return invoke<StorageDiagnosticsView>("get_storage_diagnostics");
  }
  const store = getDemoStore();
  return { ...store.storageDiagnostics };
}

export async function clearPeerdeckTempCache(): Promise<CacheCleanupResultView> {
  if (isTauriRuntime()) {
    return invoke<CacheCleanupResultView>("clear_peerdeck_temp_cache");
  }
  const store = getDemoStore();
  const freedBytes = store.storageDiagnostics.temp_bytes;
  const removedFiles = freedBytes > 0 ? 47 : 0;
  store.storageDiagnostics.temp_bytes = 0;
  store.storageDiagnostics.total_overhead_bytes =
    store.storageDiagnostics.cache_bytes +
    store.storageDiagnostics.saves_bytes +
    store.storageDiagnostics.screenshots_bytes;
  return {
    freed_bytes: freedBytes,
    removed_files: removedFiles
  };
}

function inferTorrentTitleFromPath(path: string): string {
  const leaf =
    path.replace(/\\/g, "/").split("/").filter(Boolean).pop() ?? "Local Torrent";
  const withoutExt = leaf.replace(/\.torrent$/i, "");
  const cleaned = withoutExt.replace(/[._]+/g, " ").replace(/\s+/g, " ").trim();
  return cleaned || "Local Torrent";
}

export async function pickTorrentFile(): Promise<string | null> {
  if (isTauriRuntime()) {
    return invoke<string | null>("pick_torrent_file");
  }
  return "C:\\Users\\David\\Downloads\\Hollow.Signal.v2.1.0.Multi-Repack.torrent";
}

export async function inspectLocalTorrentFile(
  path: string,
  keepLanguages?: string[]
): Promise<LocalTorrentInspectView> {
  if (isTauriRuntime()) {
    return invoke<LocalTorrentInspectView>("inspect_local_torrent_file", {
      path,
      keepLanguages: keepLanguages ?? null
    });
  }
  const store = getDemoStore();
  const name = inferTorrentTitleFromPath(path);
  const slug =
    name
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-+|-+$/g, "") || "local-torrent";
  const langs =
    keepLanguages ??
    store.settings.preferred_repack_languages ??
    ["english", "russian"];
  const files = buildDemoTorrentFiles(`local:${slug}`, 16_800_000_000, langs);
  const totalSizeBytes = files.reduce((sum, entry) => sum + entry.size_bytes, 0);
  const infohash = `${hashSeed(path).toString(16).padStart(8, "0")}${hashSeed(`${path}:btih`).toString(16).padStart(8, "0")}${hashSeed(slug).toString(16).padStart(8, "0")}${hashSeed(`${slug}:v1`).toString(16).padStart(8, "0")}${hashSeed("peerdeck").toString(16).padStart(8, "0")}`;
  return {
    name,
    infohash,
    total_size_bytes: totalSizeBytes,
    files
  };
}

export async function installLocalTorrentFile(
  path: string,
  title?: string,
  targetFolderId?: string | null,
  onlyFiles?: number[]
): Promise<DownloadView> {
  if (isTauriRuntime()) {
    return invoke<DownloadView>("install_local_torrent_file", {
      path,
      title: title ?? null,
      targetFolderId: targetFolderId ?? null,
      onlyFiles: onlyFiles ?? null
    });
  }
  const store = getDemoStore();
  const inspected = await inspectLocalTorrentFile(
    path,
    store.settings.preferred_repack_languages
  );
  const resolvedTitle = title?.trim() || inspected.name;
  const slug =
    resolvedTitle
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-+|-+$/g, "") || `torrent-${Date.now().toString(36)}`;
  const chosenFolder =
    store.libraryFolders.find((f) => f.folder_id === targetFolderId) ??
    store.libraryFolders.find((f) => f.is_default) ??
    store.libraryFolders[0];
  let totalBytes = inspected.total_size_bytes;
  if (onlyFiles && onlyFiles.length > 0) {
    const selectedSet = new Set(onlyFiles);
    const selectedSum = inspected.files
      .filter((entry) => selectedSet.has(entry.index))
      .reduce((acc, entry) => acc + entry.size_bytes, 0);
    if (selectedSum > 0) {
      totalBytes = selectedSum;
    }
  }
  const download: DownloadView = {
    download_id: `dl-torrent-${Date.now().toString(36)}`,
    source_id: "local-torrent",
    game_id: slug,
    title: resolvedTitle,
    version: "torrent",
    state: "downloading",
    progress_percent: 6,
    downloaded_bytes: Math.floor(totalBytes * 0.06),
    total_bytes: totalBytes,
    download_speed_bps: 26_400_000,
    upload_speed_bps: 1_200_000,
    peers: 19,
    error_message: null,
    connection_type: "internet_direct",
    target_folder_id: chosenFolder?.folder_id ?? null
  };
  store.downloads = [download, ...store.downloads];
  return download;
}

export async function listWishlist(): Promise<WishlistEntryView[]> {
  if (isTauriRuntime()) {
    return invoke<WishlistEntryView[]>("list_wishlist");
  }
  const store = getDemoStore();
  return store.wishlist.map((entry) => ({ ...entry }));
}

export async function addToWishlist(
  normalizedTitle: string,
  title: string,
  coverUrl?: string | null,
  steamAppId?: number | null
): Promise<WishlistEntryView[]> {
  if (isTauriRuntime()) {
    const res = await invoke<WishlistEntryView[] | WishlistEntryView | null>(
      "add_to_wishlist",
      {
        normalizedTitle,
        title,
        coverUrl: coverUrl ?? null,
        steamAppId: steamAppId ?? null
      }
    );
    if (Array.isArray(res)) {
      return res;
    }
    return listWishlist();
  }
  const store = getDemoStore();
  const key = normalizedTitle.trim().toLowerCase() || normalizeDemoTitle(title);
  const existingIdx = store.wishlist.findIndex(
    (entry) => entry.normalized_title.trim().toLowerCase() === key
  );
  const nextEntry: WishlistEntryView = {
    normalized_title: key,
    title: title.trim() || normalizedTitle,
    cover_url: coverUrl ?? null,
    steam_app_id: steamAppId ?? null,
    added_at: new Date().toISOString()
  };
  if (existingIdx >= 0) {
    store.wishlist[existingIdx] = nextEntry;
  } else {
    store.wishlist = [nextEntry, ...store.wishlist];
  }
  return store.wishlist.map((entry) => ({ ...entry }));
}

export async function removeFromWishlist(
  normalizedTitle: string
): Promise<WishlistEntryView[]> {
  if (isTauriRuntime()) {
    const res = await invoke<WishlistEntryView[] | boolean | null>(
      "remove_from_wishlist",
      {
        normalizedTitle
      }
    );
    if (Array.isArray(res)) {
      return res;
    }
    return listWishlist();
  }
  const store = getDemoStore();
  const key = normalizedTitle.trim().toLowerCase();
  store.wishlist = store.wishlist.filter(
    (entry) => entry.normalized_title.trim().toLowerCase() !== key
  );
  return store.wishlist.map((entry) => ({ ...entry }));
}

export async function checkGameUpdates(): Promise<GameUpdateNoticeView[]> {
  if (isTauriRuntime()) {
    return invoke<GameUpdateNoticeView[]>("check_game_updates");
  }
  const store = getDemoStore();
  const installedKeys = new Set(
    store.installed.map((item) => `${item.source_id}::${item.game_id}`)
  );
  return store.gameUpdates
    .filter((notice) => installedKeys.has(`${notice.source_id}::${notice.game_id}`))
    .map((notice) => ({ ...notice }));
}

export async function getGameNews(
  sourceId: string,
  gameId: string,
  steamAppId?: number | null
): Promise<GameNewsItemView[]> {
  if (isTauriRuntime()) {
    return invoke<GameNewsItemView[]>("get_game_news", {
      sourceId,
      gameId,
      steamAppId: steamAppId ?? null
    });
  }
  const store = getDemoStore();
  const isInstalled = store.installed.some(
    (item) => item.source_id === sourceId && item.game_id === gameId
  );
  if (!isInstalled && !steamAppId) {
    return [];
  }
  const nowSec = Math.floor(Date.now() / 1000);
  return [
    {
      gid: `news-${gameId}-150`,
      title: "Update 1.5.0 Orbital Logistics Patch Notes",
      url: "https://store.steampowered.com/news/",
      author: "Foundry Core Team",
      feed_label: "Patch Notes",
      contents:
        "Update 1.5.0 introduces multi-belt orbital routing, automatic drone load balancing, and a redesigned telemetry overlay for megabase clusters.\n\nPerformance Improvements:\n- Reduced tick latency by 28% on saves with over 50,000 active belt segments.\n- Added zero-stutter shader warm-up on Vulkan and Metal backends.\n- Fixed an edge case where blueprint rotation misaligned conveyor splitters in co-op sessions.",
      date_unix: nowSec - 86400 * 2
    },
    {
      gid: `news-${gameId}-devlog`,
      title: "Developer Devlog: Dedicated P2P Co-op Sync",
      url: "https://store.steampowered.com/news/",
      author: "Elena Vance",
      feed_label: "Devlog",
      contents:
        "Over the past six weeks we rebuilt the deterministic lockstep layer to support direct encrypted P2P relays with automatic state checkpoints.\n\nPlayers joining mid-session now stream compressed delta snapshots rather than full world archives, cutting join times from 25 seconds down to under 3 seconds on standard broadband connections.",
      date_unix: nowSec - 86400 * 6
    },
    {
      gid: `news-${gameId}-community`,
      title: "Community Blueprint Showcase",
      url: "https://store.steampowered.com/news/",
      author: "Community Curators",
      feed_label: "Community",
      contents:
        "This month's community spotlight highlights compact zero-waste smelter arrays, synchronized asteroid harvesters, and modular rail hubs submitted by Peerdeck players.\n\nYou can import featured blueprint books directly from the in-game Library tab and share modified layouts with friends in your Circle.",
      date_unix: nowSec - 86400 * 13
    }
  ];
}

export async function listLanPeers(): Promise<LanPeerView[]> {
  if (isTauriRuntime()) {
    return invoke<LanPeerView[]>("list_lan_peers");
  }
  const store = getDemoStore();
  const nowIso = new Date().toISOString();
  return store.lanPeers.map((peer) => ({
    ...peer,
    last_seen_at: nowIso
  }));
}

export async function connectLanPeer(
  nodeId: string,
  connectMode: LanConnectMode
): Promise<LanConnectResult> {
  if (isTauriRuntime()) {
    return invoke<LanConnectResult>("connect_lan_peer", {
      nodeId,
      connectMode
    });
  }
  const store = getDemoStore();
  const peer = store.lanPeers.find((item) => item.node_id === nodeId);
  if (!peer) {
    throw new Error("LAN peer is no longer reachable.");
  }
  let addedFriend = false;
  let addedSource = false;
  if ((connectMode === "friend" || connectMode === "both") && !peer.is_friend) {
    peer.is_friend = true;
    addedFriend = true;
    if (!store.social.friends.some((f) => f.node_id === peer.node_id)) {
      store.social.friends = [
        {
          node_id: peer.node_id,
          display_name: peer.display_name,
          share_code: `iroh:${peer.node_id}`,
          status: "online",
          current_game: null,
          last_seen_at: new Date().toISOString(),
          shared_games_count: peer.shared_games_count,
          connection_type: "lan_direct"
        },
        ...store.social.friends
      ];
    }
  }
  if (
    (connectMode === "source" || connectMode === "both") &&
    !peer.is_source_connected
  ) {
    peer.is_source_connected = true;
    addedSource = true;
    const sourceId = `src-lan-${peer.node_id}`;
    if (!store.sources.some((s) => s.source_id === sourceId)) {
      store.sources = [
        {
          source_id: sourceId,
          name: `${peer.display_name} (LAN)`,
          description: `Local area peer connected at ${peer.lan_addr}.`,
          seq: 1,
          expires_at: "2027-12-31T00:00:00Z",
          https_mirrors: [],
          dht_public_key: null,
          iroh_node_id: peer.node_id,
          quorum_required: 1,
          curators_total: 1,
          last_synced_at: new Date().toISOString(),
          transport_used: "LAN Direct",
          entry_count: peer.shared_games_count,
          source_kind: "peerdeck"
        },
        ...store.sources
      ];
    }
  }
  return {
    node_id: peer.node_id,
    display_name: peer.display_name,
    added_friend: addedFriend,
    added_source: addedSource,
    synced_games: addedSource ? peer.shared_games_count : 0
  };
}

export async function getSystemHardwareSpecs(): Promise<SystemHardwareSpecsView> {
  if (isTauriRuntime()) {
    return invoke<SystemHardwareSpecsView>("get_system_hardware_specs");
  }
  const store = getDemoStore();
  const maxFreeBytes = store.libraryFolders.reduce(
    (max, folder) => Math.max(max, folder.free_bytes),
    312_000_000_000
  );
  return {
    cpu_brand: "Apple M3 Pro",
    cpu_cores: 12,
    total_ram_gb: 32,
    gpu_name: "Apple M3 Pro 18-Core GPU",
    os_name: "macOS 15",
    os_arch: "aarch64",
    is_64bit: true,
    max_free_disk_gb: Math.round(maxFreeBytes / (1024 * 1024 * 1024))
  };
}

function parseReqGb(text: string | null | undefined, pattern: RegExp): number | null {
  if (!text) {
    return null;
  }
  const match = text.match(pattern);
  if (!match) {
    return null;
  }
  const value = Number.parseFloat(match[1]);
  return Number.isFinite(value) && value > 0 ? value : null;
}

export async function evaluateGameRequirements(
  minRequirements: string | null,
  recRequirements: string | null,
  requiredBytes?: number | null
): Promise<HardwareCompatibilityView> {
  if (isTauriRuntime()) {
    return invoke<HardwareCompatibilityView>("evaluate_game_requirements", {
      minRequirements: minRequirements ?? null,
      recRequirements: recRequirements ?? null,
      requiredBytes: requiredBytes ?? null
    });
  }
  const specs = await getSystemHardwareSpecs();
  const minRam = parseReqGb(minRequirements, /(?:memory|ram)[^\d]{0,18}(\d+(?:\.\d+)?)\s*gb/i);
  const recRam = parseReqGb(recRequirements, /(?:memory|ram)[^\d]{0,18}(\d+(?:\.\d+)?)\s*gb/i);
  const minDisk = parseReqGb(minRequirements, /(?:storage|disk|space)[^\d]{0,18}(\d+(?:\.\d+)?)\s*gb/i);
  const fallbackDiskGb =
    requiredBytes && requiredBytes > 0
      ? Math.max(1, Math.ceil(requiredBytes / (1024 * 1024 * 1024)))
      : null;
  const targetDisk = minDisk ?? fallbackDiskGb;
  const targetRam = recRam ?? minRam;

  const ramStatus: HardwareCheckItemView["status"] =
    targetRam === null
      ? "unknown"
      : specs.total_ram_gb >= (recRam ?? targetRam)
      ? "pass"
      : minRam !== null && specs.total_ram_gb >= minRam
      ? "warn"
      : "fail";

  const storageStatus: HardwareCheckItemView["status"] =
    targetDisk === null
      ? "unknown"
      : specs.max_free_disk_gb >= Math.ceil(targetDisk * 1.15)
      ? "pass"
      : specs.max_free_disk_gb >= targetDisk
      ? "warn"
      : "fail";

  const osStatus: HardwareCheckItemView["status"] = specs.is_64bit ? "pass" : "warn";
  const gpuStatus: HardwareCheckItemView["status"] =
    minRequirements || recRequirements ? "pass" : "unknown";

  const checks: HardwareCheckItemView[] = [
    {
      label: "RAM",
      required:
        minRam && recRam
          ? `${minRam} GB min, ${recRam} GB rec`
          : targetRam
          ? `${targetRam} GB`
          : "Not specified",
      yours: `${specs.total_ram_gb} GB`,
      status: ramStatus
    },
    {
      label: "Storage",
      required: targetDisk ? `${targetDisk} GB free` : "Not specified",
      yours: `${specs.max_free_disk_gb} GB free`,
      status: storageStatus
    },
    {
      label: "OS",
      required: "64-bit OS",
      yours: `${specs.os_name} (${specs.os_arch})`,
      status: osStatus
    },
    {
      label: "CPU / GPU",
      required: recRequirements
        ? "64-bit Multi-Core, Dedicated GPU"
        : minRequirements
        ? "64-bit Multi-Core"
        : "Not specified",
      yours: `${specs.cpu_brand} (${specs.cpu_cores} cores), ${specs.gpu_name}`,
      status: gpuStatus
    }
  ];

  let verdict: HardwareCompatibilityVerdict = "unknown";
  if (checks.some((item) => item.status === "fail")) {
    verdict = "below";
  } else if (checks.some((item) => item.status === "warn")) {
    verdict = "minimum";
  } else if (targetRam !== null || targetDisk !== null) {
    verdict = "recommended";
  }

  const summary =
    verdict === "recommended"
      ? "Your PC meets or exceeds recommended specs."
      : verdict === "minimum"
      ? "Your PC meets minimum requirements with tight headroom."
      : verdict === "below"
      ? "One or more specs fall below the listed requirements."
      : "System specs detected; game requirements are partial.";

  return {
    verdict,
    summary,
    checks,
    specs
  };
}

export async function getGameCompletionTime(
  title: string,
  steamAppId?: number | null
): Promise<GameCompletionTimeView> {
  if (isTauriRuntime()) {
    return invoke<GameCompletionTimeView>("get_game_completion_time", {
      title,
      steamAppId: steamAppId ?? null
    });
  }
  const seed = hashSeed(title.toLowerCase());
  const mainHours = Math.round((8 + (seed % 26) + ((seed % 3) * 0.5)) * 10) / 10;
  const mainExtraHours = Math.round((mainHours * 1.65) * 10) / 10;
  const completionistHours = Math.round((mainHours * 2.8) * 10) / 10;
  return {
    source: "HowLongToBeat",
    main_hours: mainHours,
    main_extra_hours: mainExtraHours,
    completionist_hours: completionistHours,
    sample_count: 85 + (seed % 420)
  };
}

export async function listPendingSaveConflicts(): Promise<SaveConflictView[]> {
  if (isTauriRuntime()) {
    return invoke<SaveConflictView[]>("list_pending_save_conflicts");
  }
  const store = getDemoStore();
  return store.pendingSaveConflicts.map((item) => ({ ...item }));
}

const demoUpdateProgressListeners = new Set<
  (event: GameUpdateProgressEvent) => void
>();

function emitDemoUpdateProgress(event: GameUpdateProgressEvent): void {
  for (const listener of demoUpdateProgressListeners) {
    listener(event);
  }
}

export async function startGameUpdate(
  params: GameUpdateStartParams
): Promise<GameUpdateStartResult> {
  if (isTauriRuntime()) {
    return invoke<GameUpdateStartResult>("start_game_update", {
      gameId: params.gameId,
      downloadUri: params.downloadUri,
      newVersion: params.newVersion,
      sourceId: params.sourceId ?? null,
      sourceName: params.sourceName ?? null,
      targetDir: params.targetDir ?? null,
      selectedFiles: params.selectedFiles ?? null
    });
  }
  const store = getDemoStore();
  const installed = store.installed.find((item) => item.game_id === params.gameId);
  const previousVersion = installed?.version ?? "1.0.0";
  const resolvedSourceId = params.sourceId ?? installed?.source_id ?? "src-indie-commons";
  const title = installed?.title ?? params.gameId;
  const modKey = `${resolvedSourceId}::${params.gameId}`;
  const activeMods = (store.installedModsByGame[modKey] ?? []).filter((m) => m.enabled);
  const pausedModIds = activeMods.map((m) => m.mod_id);
  for (const mod of activeMods) {
    mod.enabled = false;
  }

  const downloadId = `dl-update-${Date.now().toString(36)}`;
  const totalBytes = installed?.size_bytes ?? 2_100_000_000;
  const updateDownload: DownloadView = {
    download_id: downloadId,
    source_id: resolvedSourceId,
    game_id: params.gameId,
    title: `${title} (${params.newVersion})`,
    version: params.newVersion,
    state: "downloading",
    progress_percent: 12,
    downloaded_bytes: Math.floor(totalBytes * 0.12),
    total_bytes: totalBytes,
    download_speed_bps: 38_400_000,
    upload_speed_bps: 0,
    peers: 14,
    error_message: null,
    connection_type: "internet_direct",
    target_folder_id: installed?.folder_id ?? store.libraryFolders[0]?.folder_id ?? null
  };
  store.downloads = [
    updateDownload,
    ...store.downloads.filter((d) => d.game_id !== params.gameId)
  ];

  emitDemoUpdateProgress({
    game_id: params.gameId,
    stage: "backup_saves",
    message: `Backed up saves for ${title}`
  });
  if (typeof window !== "undefined") {
    window.setTimeout(() => {
      if (pausedModIds.length > 0) {
        emitDemoUpdateProgress({
          game_id: params.gameId,
          stage: "pause_mods",
          message: `Paused ${pausedModIds.length} active mods`
        });
      }
      emitDemoUpdateProgress({
        game_id: params.gameId,
        stage: "downloading",
        message: `Downloading ${title} ${params.newVersion}`
      });
    }, 350);
  }

  return {
    download_id: downloadId,
    game_id: params.gameId,
    previous_version: previousVersion,
    target_version: params.newVersion,
    saves_backed_up: true,
    mods_paused_count: pausedModIds.length,
    paused_mod_ids: pausedModIds
  };
}

export async function subscribeGameUpdateProgress(
  handler: (event: GameUpdateProgressEvent) => void
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<GameUpdateProgressEvent>("game-update-progress", (event) => {
      handler(event.payload);
    });
  }
  demoUpdateProgressListeners.add(handler);
  return () => {
    demoUpdateProgressListeners.delete(handler);
  };
}

export async function takePendingDeepLinks(): Promise<DeepLinkPayloadView[]> {
  if (isTauriRuntime()) {
    return invoke<DeepLinkPayloadView[]>("take_pending_deep_links");
  }
  return [];
}

export async function subscribeDeepLink(
  handler: (payload: DeepLinkPayloadView) => void
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<DeepLinkPayloadView>("peerdeck-deep-link", (event) => {
      handler(event.payload);
    });
  }
  return () => {};
}

export async function exportCollectionJson(
  collectionName: string
): Promise<CollectionExportResult> {
  const cleanName = collectionName.trim();
  if (isTauriRuntime()) {
    return invoke<CollectionExportResult>("export_collection_json", {
      collectionName: cleanName
    });
  }
  const store = getDemoStore();
  const matched = store.installed.filter((game) =>
    (game.collections ?? []).some(
      (c) => c.trim().toLowerCase() === cleanName.toLowerCase()
    )
  );
  const slug =
    cleanName
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, "-")
      .replace(/^-+|-+$/g, "") || "collection";
  const fileName = `peerdeck-collection-${slug}.json`;
  const payload = {
    version: 1,
    collection_name: cleanName,
    exported_at: new Date().toISOString(),
    games: matched.map((game) => ({
      title: game.title,
      normalized_title: normalizeDemoTitle(game.title),
      game_id: game.game_id,
      source_id: game.source_id,
      cover_url: game.cover_url
    }))
  };
  if (typeof document !== "undefined" && typeof URL !== "undefined") {
    try {
      const blob = new Blob([JSON.stringify(payload, null, 2)], {
        type: "application/json;charset=utf-8"
      });
      const url = URL.createObjectURL(blob);
      const link = document.createElement("a");
      link.href = url;
      link.download = fileName;
      document.body.appendChild(link);
      link.click();
      link.remove();
      window.setTimeout(() => URL.revokeObjectURL(url), 1000);
    } catch {
      void 0;
    }
  }
  return {
    path: fileName,
    collection_name: cleanName,
    game_count: matched.length
  };
}

export async function importCollectionJson(
  path: string
): Promise<CollectionImportResult> {
  if (isTauriRuntime()) {
    return invoke<CollectionImportResult>("import_collection_json", {
      path
    });
  }
  const store = getDemoStore();
  let collectionName = "Shared Favorites";
  let entries: Array<{ title: string; normalized_title?: string; cover_url?: string | null }> = [
    { title: "Starlight Foundry", normalized_title: "starlight foundry" },
    { title: "Hollow Signal", normalized_title: "hollow signal" },
    { title: "Aether Cartographer", normalized_title: "aether cartographer" }
  ];

  const trimmed = path.trim();
  if (trimmed.startsWith("{")) {
    const parsed = JSON.parse(trimmed) as {
      collection_name?: unknown;
      name?: unknown;
      games?: unknown;
    };
    if (typeof parsed.collection_name === "string" && parsed.collection_name.trim()) {
      collectionName = parsed.collection_name.trim();
    } else if (typeof parsed.name === "string" && parsed.name.trim()) {
      collectionName = parsed.name.trim();
    }
    if (Array.isArray(parsed.games)) {
      entries = parsed.games
        .filter((item): item is Record<string, unknown> => Boolean(item && typeof item === "object"))
        .map((item) => ({
          title: typeof item.title === "string" ? item.title.trim() : "",
          normalized_title:
            typeof item.normalized_title === "string" ? item.normalized_title.trim() : undefined,
          cover_url: typeof item.cover_url === "string" ? item.cover_url : null
        }))
        .filter((item) => item.title.length > 0);
    }
  }

  let matchedInstalled = 0;
  let addedToWishlist = 0;

  for (const entry of entries) {
    const norm = (entry.normalized_title || normalizeDemoTitle(entry.title)).toLowerCase();
    const inst = store.installed.find(
      (g) => normalizeDemoTitle(g.title) === norm || g.title.trim().toLowerCase() === entry.title.toLowerCase()
    );
    if (inst) {
      const existingCols = inst.collections ?? [];
      if (!existingCols.some((c) => c.trim().toLowerCase() === collectionName.toLowerCase())) {
        inst.collections = [...existingCols, collectionName];
      }
      if (store.propertiesByGame[inst.game_id]) {
        store.propertiesByGame[inst.game_id].collections = [...(inst.collections ?? [])];
      }
      matchedInstalled += 1;
    } else {
      const inWishlist = store.wishlist.some(
        (w) => w.normalized_title.trim().toLowerCase() === norm
      );
      if (!inWishlist) {
        store.wishlist = [
          {
            normalized_title: norm,
            title: entry.title,
            cover_url: entry.cover_url ?? null,
            steam_app_id: null,
            added_at: new Date().toISOString()
          },
          ...store.wishlist
        ];
        addedToWishlist += 1;
      }
    }
  }

  return {
    collection_name: collectionName,
    matched_installed: matchedInstalled,
    added_to_wishlist: addedToWishlist,
    total_entries: entries.length
  };
}

function buildDemoSha256(seedText: string): string {
  const parts: string[] = [];
  for (let i = 0; i < 8; i += 1) {
    const h = hashSeed(`${seedText}#${i}`);
    parts.push((h >>> 0).toString(16).padStart(8, "0"));
  }
  return parts.join("");
}

function isScheduleActiveNow(schedule: DownloadScheduleSettings): boolean {
  if (!schedule.schedule_enabled) {
    return false;
  }
  const nowHour = new Date().getHours();
  if (schedule.start_hour === schedule.end_hour) {
    return true;
  }
  if (schedule.start_hour < schedule.end_hour) {
    return nowHour >= schedule.start_hour && nowHour < schedule.end_hour;
  }
  return nowHour >= schedule.start_hour || nowHour < schedule.end_hour;
}

const demoPowerCountdownListeners = new Set<
  (event: PowerActionCountdownEvent) => void
>();

export async function getSourceReputationReport(): Promise<SourceReputationView[]> {
  if (isTauriRuntime()) {
    return invoke<SourceReputationView[]>("get_source_reputation_report");
  }
  const store = getDemoStore();
  return store.sources.map((source) => {
    const isExternal = source.source_kind === "external_json";
    const totalReleases = Math.max(1, source.entry_count);
    const seed = hashSeed(source.source_id);
    if (!isExternal) {
      const trustScore = Math.min(98, 90 + (seed % 7));
      const fresh = Math.max(1, Math.min(totalReleases, Math.ceil(totalReleases * 0.8)));
      const badge: SourceReputationBadge = trustScore >= 85 ? "excellent" : "good";
      return {
        source_id: source.source_id,
        source_name: source.name,
        source_kind: source.source_kind ?? "peerdeck",
        total_releases: totalReleases,
        fresh_releases_90d: fresh,
        healthy_ratio_pct: 96 + (seed % 4),
        avg_seeders: 18 + (seed % 15),
        last_sync_ok: true,
        trust_score: trustScore,
        badge
      };
    }
    const trustScore = 72 + (seed % 12);
    const fresh = Math.max(1, Math.min(totalReleases, Math.ceil(totalReleases * 0.65)));
    const badge: SourceReputationBadge =
      trustScore >= 80 ? "good" : trustScore >= 60 ? "caution" : "unverified";
    return {
      source_id: source.source_id,
      source_name: source.name,
      source_kind: source.source_kind ?? "external_json",
      total_releases: totalReleases,
      fresh_releases_90d: fresh,
      healthy_ratio_pct: 78 + (seed % 14),
      avg_seeders: 12 + (seed % 18),
      last_sync_ok: true,
      trust_score: trustScore,
      badge
    };
  });
}

export async function scanGameExecutableSafety(
  gameId: string
): Promise<ExecutableSafetyReportView> {
  if (isTauriRuntime()) {
    return invoke<ExecutableSafetyReportView>("scan_game_executable_safety", {
      gameId
    });
  }
  const store = getDemoStore();
  const installed = store.installed.find((item) => item.game_id === gameId);
  const props = store.propertiesByGame[gameId];
  const gameDetail = store.games.find((item) => item.game_id === gameId);
  const relExe =
    props?.custom_executable || props?.executable || gameDetail?.executable || `${gameId}.exe`;
  const basePath = installed?.install_path || `C:\\Games\\Peerdeck\\${gameId}`;
  const separator = basePath.includes("\\") ? "\\" : "/";
  const exePath = relExe.includes("/") || relExe.includes("\\")
    ? `${basePath}${separator}${relExe.replace(/[\\/]/g, separator)}`
    : `${basePath}${separator}${relExe}`;
  const fileName = relExe.replace(/\\/g, "/").split("/").filter(Boolean).pop() || relExe;
  const lowerName = fileName.toLowerCase();

  let binaryFormat = "Windows PE";
  if (lowerName.endsWith(".sh") || lowerName.endsWith(".bat") || lowerName.endsWith(".cmd") || lowerName.endsWith(".ps1")) {
    binaryFormat = "Script";
  } else if (lowerName.endsWith(".app") || lowerName.includes("macos")) {
    binaryFormat = "macOS Mach-O";
  } else if (!lowerName.endsWith(".exe") && !lowerName.endsWith(".dll")) {
    binaryFormat = "Linux ELF";
  }

  const flags: string[] = [];
  let riskLevel: ExecutableRiskLevel = "clean";

  if (/\.(pdf|txt|jpg|png|doc|mp4)\.(exe|bat|cmd|scr)$/i.test(fileName)) {
    flags.push("Double file extension masquerading as a document or media file.");
    riskLevel = "warning";
  }
  if (relExe.includes("..")) {
    flags.push("Executable path escapes the game installation directory.");
    riskLevel = "warning";
  }
  if (installed?.trust_status === "revoked") {
    flags.push("Release is marked revoked by source curators.");
    riskLevel = "warning";
  } else if (installed?.trust_status === "external" && riskLevel === "clean") {
    flags.push("Executable originates from an external catalog without Peerdeck curator quorum.");
    riskLevel = "caution";
  }

  const seed = hashSeed(`${gameId}::${fileName}`);
  return {
    game_id: gameId,
    exe_path: exePath,
    file_name: fileName,
    file_size_bytes: 18_400_000 + (seed % 42_000_000),
    sha256: buildDemoSha256(`${gameId}::${exePath}`),
    binary_format: binaryFormat,
    risk_level: riskLevel,
    flags,
    scanned_at: new Date().toISOString()
  };
}

export async function getDownloadSchedule(): Promise<DownloadScheduleSettings> {
  if (isTauriRuntime()) {
    return invoke<DownloadScheduleSettings>("get_download_schedule");
  }
  const store = getDemoStore();
  return { ...store.downloadSchedule };
}

export async function updateDownloadSchedule(
  schedule: DownloadScheduleSettings
): Promise<DownloadScheduleSettings> {
  const normalized: DownloadScheduleSettings = {
    schedule_enabled: Boolean(schedule.schedule_enabled),
    start_hour: Math.max(0, Math.min(23, Math.floor(schedule.start_hour || 0))),
    end_hour: Math.max(0, Math.min(23, Math.floor(schedule.end_hour || 0))),
    off_peak_download_kbps: Math.max(0, Math.floor(schedule.off_peak_download_kbps || 0)),
    pause_on_battery: Boolean(schedule.pause_on_battery),
    after_queue_action:
      schedule.after_queue_action === "sleep" ||
      schedule.after_queue_action === "shutdown"
        ? schedule.after_queue_action
        : "none"
  };
  if (isTauriRuntime()) {
    return invoke<DownloadScheduleSettings>("update_download_schedule", {
      schedule: normalized
    });
  }
  const store = getDemoStore();
  store.downloadSchedule = { ...normalized };
  return { ...store.downloadSchedule };
}

export async function getSystemPowerStatus(): Promise<SystemPowerStatusView> {
  if (isTauriRuntime()) {
    return invoke<SystemPowerStatusView>("get_system_power_status");
  }
  const store = getDemoStore();
  const scheduleActive = isScheduleActiveNow(store.downloadSchedule);
  const effectiveLimit = scheduleActive
    ? store.downloadSchedule.off_peak_download_kbps
    : store.settings.download_limit_kbps ?? 0;
  return {
    on_battery: false,
    battery_percent: 88,
    schedule_active_now: scheduleActive,
    effective_speed_limit_kbps: effectiveLimit,
    after_queue_action: store.downloadSchedule.after_queue_action,
    pending_countdown_secs: store.pendingCountdownSecs
  };
}

export async function cancelPowerActionCountdown(): Promise<boolean> {
  if (isTauriRuntime()) {
    return invoke<boolean>("cancel_power_action_countdown");
  }
  const store = getDemoStore();
  store.pendingCountdownSecs = null;
  for (const listener of demoPowerCountdownListeners) {
    listener({ action: "sleep", remaining_secs: 0 });
  }
  return true;
}

export async function subscribePowerActionCountdown(
  handler: (event: PowerActionCountdownEvent) => void
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<PowerActionCountdownEvent>("power-action-countdown", (event) => {
      handler(event.payload);
    });
  }
  demoPowerCountdownListeners.add(handler);
  return () => {
    demoPowerCountdownListeners.delete(handler);
  };
}

export async function getMoonlightStatus(): Promise<MoonlightStatusView> {
  if (isTauriRuntime()) {
    return invoke<MoonlightStatusView>("get_moonlight_status");
  }
  const store = getDemoStore();
  return { ...store.moonlightStatus };
}

export async function setDefaultMoonlightHost(
  host: string
): Promise<MoonlightStatusView> {
  const cleanHost = host.trim();
  if (isTauriRuntime()) {
    return invoke<MoonlightStatusView>("set_default_moonlight_host", {
      host: cleanHost
    });
  }
  const store = getDemoStore();
  store.moonlightStatus = {
    ...store.moonlightStatus,
    default_host: cleanHost
  };
  return { ...store.moonlightStatus };
}

export async function launchMoonlightStream(params: {
  gameId?: string | null;
  host?: string | null;
  appName?: string | null;
}): Promise<MoonlightLaunchResult> {
  const gameId = params.gameId ?? null;
  const host = params.host?.trim() || null;
  const appName = params.appName?.trim() || null;
  if (isTauriRuntime()) {
    return invoke<MoonlightLaunchResult>("launch_moonlight_stream", {
      gameId,
      host,
      appName
    });
  }
  const store = getDemoStore();
  const resolvedHost = host || store.moonlightStatus.default_host.trim();
  if (!store.moonlightStatus.installed) {
    throw new Error("Moonlight client is not installed on this device.");
  }
  if (!resolvedHost) {
    throw new Error("Configure a default Moonlight Host PC first.");
  }
  const props = gameId ? store.propertiesByGame[gameId] : undefined;
  const installed = gameId
    ? store.installed.find((item) => item.game_id === gameId)
    : undefined;
  const catalogGame = gameId
    ? store.games.find((item) => item.game_id === gameId)
    : undefined;
  const resolvedApp =
    appName ||
    props?.moonlight_app_name?.trim() ||
    installed?.title ||
    catalogGame?.title ||
    "Desktop";
  return {
    launched: true,
    host: resolvedHost,
    app_name: resolvedApp,
    message: `Streaming ${resolvedApp} from ${resolvedHost} via Moonlight.`
  };
}

export async function getRuntimeMetrics(): Promise<RuntimeMetricsView> {
  if (isTauriRuntime()) {
    return invoke<RuntimeMetricsView>("get_runtime_metrics");
  }
  const store = getDemoStore();
  const activeDownloadsCount = store.downloads.filter(
    (d) =>
      d.state === "downloading" ||
      d.state === "queued" ||
      d.state === "verifying" ||
      d.state === "installing"
  ).length;
  const uptimeSecs = Math.max(
    1,
    Math.floor((Date.now() - store.demoStartedAtMs) / 1000)
  );
  return {
    process_memory_bytes: 138_400_000,
    process_cpu_percent: 1.4,
    uptime_secs: uptimeSecs,
    sqlite_db_bytes: store.sqliteDbBytes,
    sqlite_wal_bytes: store.sqliteWalBytes,
    installed_games_count: store.installed.length,
    catalog_releases_count: store.games.length + store.externalOptions.length,
    active_downloads_count: activeDownloadsCount,
    lan_peers_count: store.lanPeers.length
  };
}

export async function optimizeDatabase(): Promise<DatabaseOptimizeResult> {
  if (isTauriRuntime()) {
    return invoke<DatabaseOptimizeResult>("optimize_database");
  }
  const store = getDemoStore();
  const beforeBytes = store.sqliteDbBytes + store.sqliteWalBytes;
  const hadWal = store.sqliteWalBytes > 0;
  const compactedDb = Math.max(
    4_950_000,
    Math.round(store.sqliteDbBytes * 0.88)
  );
  store.sqliteDbBytes = compactedDb;
  store.sqliteWalBytes = 0;
  const afterBytes = store.sqliteDbBytes + store.sqliteWalBytes;
  const reclaimedBytes = Math.max(0, beforeBytes - afterBytes);
  store.storageDiagnostics = {
    ...store.storageDiagnostics,
    cache_bytes: Math.max(
      12_000_000,
      store.storageDiagnostics.cache_bytes - reclaimedBytes
    ),
    total_overhead_bytes: Math.max(
      12_000_000,
      store.storageDiagnostics.total_overhead_bytes - reclaimedBytes
    )
  };
  return {
    before_bytes: beforeBytes,
    after_bytes: afterBytes,
    reclaimed_bytes: reclaimedBytes,
    wal_checkpointed: hadWal
  };
}

export async function getControllerBatteryList(): Promise<
  ControllerBatteryView[]
> {
  if (isTauriRuntime()) {
    return invoke<ControllerBatteryView[]>("get_controller_battery_list");
  }
  const store = getDemoStore();
  return store.controllers.map((item) => ({ ...item }));
}

export async function listActivityFeed(
  limit = 12
): Promise<ActivityFeedItemView[]> {
  const safeLimit = Math.max(1, Math.min(100, Math.floor(limit || 12)));
  if (isTauriRuntime()) {
    return invoke<ActivityFeedItemView[]>("list_activity_feed", {
      limit: safeLimit
    });
  }
  const store = getDemoStore();
  return store.activityFeed.slice(0, safeLimit).map((item) => ({ ...item }));
}

export async function getNetworkDiagnostics(): Promise<NetworkDiagnosticsView> {
  if (isTauriRuntime()) {
    return invoke<NetworkDiagnosticsView>("get_network_diagnostics");
  }
  const store = getDemoStore();
  const peerdeckSources = store.sources.filter(
    (s) => s.source_kind !== "external_json"
  ).length;
  const externalSources = store.sources.filter(
    (s) => s.source_kind === "external_json"
  ).length;
  return {
    node_id: store.social.node_id,
    iroh_online: store.shareInfo.iroh_online,
    nat_mode: store.shareInfo.iroh_online ? "direct" : "offline",
    relay_url: "https://euw1-1.relay.iroh.network/",
    lan_discovery_active: true,
    lan_peers_count: store.lanPeers.length,
    active_swarm_peers: Math.max(3, store.uploadPeers.length + 2),
    connected_sources_count: peerdeckSources,
    external_sources_count: externalSources,
    total_downloaded_bytes: 18_420_000_000,
    total_uploaded_bytes: 6_180_000_000,
    tracker_probe_ok: store.lastNetworkProbe?.udp_tracker_ok ?? true,
    tracker_probe_ms: store.lastNetworkProbe?.udp_tracker_ms ?? 42
  };
}

export async function runNetworkReachabilityProbe(): Promise<NetworkProbeResultView> {
  if (isTauriRuntime()) {
    return invoke<NetworkProbeResultView>("run_network_reachability_probe");
  }
  const store = getDemoStore();
  const result: NetworkProbeResultView = {
    iroh_ready: store.shareInfo.iroh_online,
    lan_udp_ready: true,
    udp_tracker_ok: true,
    udp_tracker_ms: 42,
    https_metadata_ok: true,
    https_metadata_ms: 118,
    checked_at: new Date().toISOString()
  };
  store.lastNetworkProbe = result;
  return { ...result };
}

export async function openSaveFolder(gameId: string): Promise<void> {
  if (isTauriRuntime()) {
    return invoke<void>("open_save_folder", { gameId });
  }
}

export async function getWindowChromeInfo(): Promise<WindowChromeInfoView> {
  if (isTauriRuntime()) {
    return invoke<WindowChromeInfoView>("get_window_chrome_info");
  }
  const isMac =
    typeof navigator !== "undefined" &&
    /mac|iphone|ipad/i.test(navigator.platform || navigator.userAgent);
  return {
    platform: isMac ? "macos" : "windows",
    custom_controls: !isMac,
    macos_overlay_inset: isMac
  };
}

export async function listGameSessions(
  gameId: string | null = null,
  limit = 10
): Promise<GameSessionHistoryView> {
  const safeLimit = Math.max(1, Math.min(100, Math.floor(limit || 10)));
  if (isTauriRuntime()) {
    return invoke<GameSessionHistoryView>("list_game_sessions", {
      gameId: gameId ?? null,
      limit: safeLimit
    });
  }

  const nowMs = Date.now();
  const buildRecord = (
    id: number,
    idKey: string,
    title: string,
    endedHoursAgo: number,
    durationSeconds: number
  ): PlaySessionRecordView => {
    const endedMs = nowMs - endedHoursAgo * 3_600_000;
    const startedMs = endedMs - durationSeconds * 1000;
    return {
      id,
      game_id: idKey,
      game_title: title,
      started_at: new Date(startedMs).toISOString(),
      ended_at: new Date(endedMs).toISOString(),
      duration_seconds: durationSeconds
    };
  };

  const demoSessions: PlaySessionRecordView[] = [
    buildRecord(106, "starlight-foundry", "Starlight Foundry", 5, 6120),
    buildRecord(105, "vector-drift-zero", "Vector Drift Zero", 23, 3900),
    buildRecord(104, "starlight-foundry", "Starlight Foundry", 50, 8460),
    buildRecord(103, "obsidian-protocol", "Obsidian Protocol", 88, 2700),
    buildRecord(102, "starlight-foundry", "Starlight Foundry", 118, 4680),
    buildRecord(101, "vector-drift-zero", "Vector Drift Zero", 142, 3180)
  ];

  const filtered = gameId
    ? demoSessions.filter((item) => item.game_id === gameId)
    : demoSessions;

  const totalSessions = filtered.length;
  const totalSeconds = filtered.reduce(
    (sum, item) => sum + item.duration_seconds,
    0
  );
  const longestSeconds = filtered.reduce(
    (max, item) => Math.max(max, item.duration_seconds),
    0
  );
  const averageSeconds =
    totalSessions > 0 ? Math.round(totalSeconds / totalSessions) : 0;

  return {
    sessions: filtered.slice(0, safeLimit),
    total_sessions: totalSessions,
    average_session_seconds: averageSeconds,
    longest_session_seconds: longestSeconds
  };
}

export async function subscribePostExitSyncStatus(
  handler: (event: PostExitSyncStatusEvent) => void
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<PostExitSyncStatusEvent>("post-exit-sync-status", (event) => {
      handler(event.payload);
    });
  }
  return () => {};
}

export async function subscribeTrayLaunchGame(
  handler: (event: TrayLaunchGameEvent) => void
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<TrayLaunchGameEvent>("tray-launch-game", (event) => {
      handler(event.payload);
    });
  }
  return () => {};
}

const demoIncomingOfferListeners = new Set<(offer: TransferOfferView) => void>();
const demoOffersUpdatedListeners = new Set<(offers: TransferOfferView[]) => void>();
let demoTransferOfferQuerySeeded = false;

function notifyDemoTransferOffers(offers: TransferOfferView[]): void {
  const snapshot = offers.map((item) => ({ ...item }));
  demoOffersUpdatedListeners.forEach((listener) => {
    listener(snapshot);
  });
}

export function queueDemoTransferOffer(
  override?: Partial<TransferOfferView>
): TransferOfferView {
  const store = getDemoStore();
  const samplePeer = store.lanPeers[0];
  const sampleGame =
    store.games.find((game) => !game.installed && !game.revoked) ??
    store.games[0];
  const offer: TransferOfferView = {
    offer_id:
      override?.offer_id ??
      `offer-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`,
    sender_node_id:
      override?.sender_node_id ?? samplePeer?.node_id ?? "lan-node-deck-01a8",
    sender_name:
      override?.sender_name ?? samplePeer?.display_name ?? "Living Room Deck",
    source_id:
      override?.source_id ?? sampleGame?.source_id ?? "src-indie-commons",
    game_id: override?.game_id ?? sampleGame?.game_id ?? "hollow-signal",
    title: override?.title ?? sampleGame?.title ?? "Hollow Signal",
    version: override?.version ?? sampleGame?.version ?? "2.1.0",
    size_bytes: override?.size_bytes ?? sampleGame?.total_size_bytes ?? 3_420_000_000,
    cover_url:
      override && "cover_url" in override
        ? (override.cover_url ?? null)
        : (sampleGame?.cover_url ?? null),
    received_at: override?.received_at ?? new Date().toISOString()
  };
  store.pendingTransferOffers = [
    offer,
    ...store.pendingTransferOffers.filter(
      (item) => item.offer_id !== offer.offer_id
    )
  ];
  demoIncomingOfferListeners.forEach((listener) => {
    listener({ ...offer });
  });
  notifyDemoTransferOffers(store.pendingTransferOffers);
  return { ...offer };
}

export async function sendGameToLanPeer(
  sourceId: string,
  gameId: string,
  targetNodeId: string
): Promise<SendTransferOfferResult> {
  if (isTauriRuntime()) {
    return invoke<SendTransferOfferResult>("send_game_to_lan_peer", {
      sourceId,
      gameId,
      targetNodeId
    });
  }
  const store = getDemoStore();
  const peer = store.lanPeers.find((item) => item.node_id === targetNodeId);
  if (!peer) {
    throw new Error("LAN peer is no longer reachable.");
  }
  const installedGame =
    store.installed.find(
      (item) => item.source_id === sourceId && item.game_id === gameId
    ) ?? store.installed.find((item) => item.game_id === gameId);
  const catalogGame =
    store.games.find(
      (item) => item.source_id === sourceId && item.game_id === gameId
    ) ?? store.games.find((item) => item.game_id === gameId);
  const title = installedGame?.title ?? catalogGame?.title ?? gameId;
  return {
    offer_id: `offer-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`,
    target_node_id: peer.node_id,
    target_name: peer.display_name,
    game_id: gameId,
    title
  };
}

export async function listPendingTransferOffers(): Promise<TransferOfferView[]> {
  if (isTauriRuntime()) {
    return invoke<TransferOfferView[]>("list_pending_transfer_offers");
  }
  const store = getDemoStore();
  if (
    !demoTransferOfferQuerySeeded &&
    typeof window !== "undefined" &&
    new URLSearchParams(window.location.search).get("demoTransferOffer") === "1"
  ) {
    demoTransferOfferQuerySeeded = true;
    if (store.pendingTransferOffers.length === 0) {
      queueDemoTransferOffer();
    }
  }
  return store.pendingTransferOffers.map((item) => ({ ...item }));
}

export async function acceptTransferOffer(
  offerId: string,
  targetDir?: string
): Promise<DownloadView> {
  if (isTauriRuntime()) {
    return invoke<DownloadView>("accept_transfer_offer", {
      offerId,
      targetDir: targetDir ?? null
    });
  }
  const store = getDemoStore();
  const offer = store.pendingTransferOffers.find(
    (item) => item.offer_id === offerId
  );
  if (!offer) {
    throw new Error("Transfer offer is no longer available.");
  }
  store.pendingTransferOffers = store.pendingTransferOffers.filter(
    (item) => item.offer_id !== offerId
  );
  const matchedFolder = targetDir
    ? store.libraryFolders.find(
        (folder) =>
          folder.path === targetDir || folder.folder_id === targetDir
      )
    : store.libraryFolders.find((folder) => folder.is_default) ??
      store.libraryFolders[0];
  const totalBytes = Math.max(offer.size_bytes, 1);
  const nextDownload: DownloadView = {
    download_id: `dl-lan-${offer.game_id}-${Date.now().toString(36)}`,
    source_id: offer.source_id,
    game_id: offer.game_id,
    title: offer.title,
    version: offer.version,
    state: "downloading",
    progress_percent: 4,
    downloaded_bytes: Math.round(totalBytes * 0.04),
    total_bytes: totalBytes,
    download_speed_bps: 92_400_000,
    upload_speed_bps: 0,
    peers: 1,
    error_message: null,
    connection_type: "lan_direct",
    target_folder_id: matchedFolder?.folder_id ?? null,
    priority: 10
  };
  store.downloads = [
    nextDownload,
    ...store.downloads.filter(
      (item) =>
        !(item.source_id === offer.source_id && item.game_id === offer.game_id)
    )
  ];
  notifyDemoTransferOffers(store.pendingTransferOffers);
  return { ...nextDownload };
}

export async function declineTransferOffer(
  offerId: string
): Promise<TransferOfferView[]> {
  if (isTauriRuntime()) {
    return invoke<TransferOfferView[]>("decline_transfer_offer", { offerId });
  }
  const store = getDemoStore();
  store.pendingTransferOffers = store.pendingTransferOffers.filter(
    (item) => item.offer_id !== offerId
  );
  notifyDemoTransferOffers(store.pendingTransferOffers);
  return store.pendingTransferOffers.map((item) => ({ ...item }));
}

export async function subscribeIncomingTransferOffer(
  handler: (offer: TransferOfferView) => void
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<TransferOfferView>("incoming-transfer-offer", (event) => {
      handler(event.payload);
    });
  }
  demoIncomingOfferListeners.add(handler);
  if (typeof window !== "undefined") {
    (window as TauriWindow).__peerdeckDemoTransferOffer = queueDemoTransferOffer;
  }
  return () => {
    demoIncomingOfferListeners.delete(handler);
  };
}

export async function subscribeTransferOffersUpdated(
  handler: (offers: TransferOfferView[]) => void
): Promise<UnlistenFn> {
  if (isTauriRuntime()) {
    return listen<TransferOfferView[]>("transfer-offers-updated", (event) => {
      handler(event.payload);
    });
  }
  demoOffersUpdatedListeners.add(handler);
  return () => {
    demoOffersUpdatedListeners.delete(handler);
  };
}
