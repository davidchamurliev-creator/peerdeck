import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AddLocalGameRequest,
  AppSettings,
  CatalogEntryView,
  DaemonStatus,
  DownloadView,
  FolderScanResult,
  GameDetailView,
  InstalledGameView,
  LaunchResult,
  ShareInfo,
  SourceView,
  SyncResult,
  VerifyResult
} from "../types/opendepot";

interface TauriWindow extends Window {
  __TAURI_INTERNALS__?: unknown;
}

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in (window as TauriWindow);
}

interface DemoStore {
  sources: SourceView[];
  games: GameDetailView[];
  installed: InstalledGameView[];
  downloads: DownloadView[];
  settings: AppSettings;
  shareInfo: ShareInfo;
}

function createInitialDemoStore(): DemoStore {
  const sources: SourceView[] = [
    {
      source_id: "src-indie-commons",
      name: "Indie Commons Collective",
      description: "Community-audited open source and DRM-free indie releases verified by multi-curator quorum.",
      seq: 142,
      expires_at: "2027-06-01T00:00:00Z",
      https_mirrors: [
        "https://catalog.indiecommons.org/opendepot/v1",
        "https://mirror-eu.indiecommons.org/opendepot/v1"
      ],
      dht_public_key: "ed25519:7f4c91b2a80e6312d45a7c09e2f18a4bc6903f12d4e8a901c7b3e5f29a1d4408",
      iroh_node_id: null,
      quorum_required: 2,
      curators_total: 3,
      last_synced_at: "2026-12-17T06:15:00Z",
      transport_used: "HTTPS",
      entry_count: 6
    },
    {
      source_id: "src-libre-arcade",
      name: "Libre Arcade Guild",
      description: "Fast-paced open-engine action, strategy, and simulation builds mirrored via DHT BEP 44.",
      seq: 89,
      expires_at: "2027-04-15T00:00:00Z",
      https_mirrors: ["https://feeds.librearcade.net/manifest"],
      dht_public_key: "ed25519:3a9d22f0c814be7290a3d551e4c8b7f21094e6a3b1c82d7f009a5c3e1b4d8812",
      iroh_node_id: null,
      quorum_required: 2,
      curators_total: 4,
      last_synced_at: "2026-12-17T05:42:00Z",
      transport_used: "DHT BEP 44",
      entry_count: 4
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
      summary: "Orbital logistics and factory automation set across drifting asteroid belts with deterministic co-op simulation.",
      genres: ["Strategy", "Simulation", "Automation"],
      license: "MIT / CC-BY-SA-4.0",
      cover_url: null,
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
      save_paths: ["~/.local/share/starlight-foundry/saves", "~/Library/Application Support/StarlightFoundry"],
      attestations: [
        {
          key_id: "ed25519:a10b94f1c2e7",
          curator_label: "Elena Vance",
          checked_at: "2026-12-10T14:22:00Z",
          checks: ["Reproducible build hash", "Sandbox smoke test", "No outbound telemetry", "License audit"],
          notes: "Verified deterministic Linux and macOS artifacts against tag v1.4.2."
        },
        {
          key_id: "ed25519:d492e803a7b5",
          curator_label: "Koji Sato",
          checked_at: "2026-12-11T09:05:00Z",
          checks: ["Reproducible build hash", "Binary signature check", "Offline launch check"],
          notes: "Clean binary diff and full save migration test passed."
        },
        {
          key_id: "ed25519:f771c32b90e4",
          curator_label: "Maren Lindqvist",
          checked_at: "2026-12-11T19:40:00Z",
          checks: ["Sandbox smoke test", "Shader cache check", "No outbound telemetry"],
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
      summary: "Atmospheric deep-sea sonar mystery where you decode drifting beacons and repair abandoned research rigs.",
      genres: ["Adventure", "Puzzle", "Sci-Fi"],
      license: "Apache-2.0",
      cover_url: null,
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
          checks: ["Reproducible build hash", "Sandbox smoke test", "No outbound telemetry"],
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
      summary: "High-speed anti-gravity arcade racer built on an open Vulkan engine with ghost replays and track editor.",
      genres: ["Racing", "Arcade", "Action"],
      license: "GPL-3.0",
      cover_url: null,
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
          checks: ["Reproducible build hash", "Vulkan validation pass", "No outbound telemetry"],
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
      summary: "Turn-based isometric squad roguelike with destructible voxel terrain and moddable campaign scripts.",
      genres: ["RPG", "Strategy", "Roguelike"],
      license: "BSD-3-Clause",
      cover_url: null,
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
      summary: "Tactical stealth infiltration sandbox with procedural security grids and co-op mission scripting.",
      genres: ["Stealth", "Action", "Strategy"],
      license: "MIT",
      cover_url: null,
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
      revocation_reason: "Critical vulnerability in bundled Lua networking plugin (CVE-2026-48102). Launch blocked until patched build 3.0.2 is published.",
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
      summary: "Chart floating sky archipelagos by airship, trade wind currents, and build a shared atlas.",
      genres: ["Adventure", "Exploration", "Simulation"],
      license: "CC0 / MIT",
      cover_url: null,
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
          checks: ["Reproducible build hash", "Sandbox smoke test", "No outbound telemetry"],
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
      summary: "Precision action platformer with rewindable ghost clones and community speedrun leaderboards.",
      genres: ["Action", "Platformer", "Arcade"],
      license: "MIT",
      cover_url: null,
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
      summary: "Ecological terraforming city builder focused on watershed physics, soil biomes, and solar microgrids.",
      genres: ["Simulation", "Strategy", "City Builder"],
      license: "GPL-3.0",
      cover_url: null,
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

  const installed: InstalledGameView[] = [
    {
      source_id: "src-indie-commons",
      game_id: "starlight-foundry",
      title: "Starlight Foundry",
      version: "1.4.2",
      install_path: "~/Games/Peerdeck/starlight-foundry",
      size_bytes: 1_940_000_000,
      playtime_seconds: 51_480,
      last_played_at: "2026-12-16T22:14:00Z",
      trust_status: "verified",
      revocation_reason: null,
      cover_url: null
    },
    {
      source_id: "src-libre-arcade",
      game_id: "vector-drift-zero",
      title: "Vector Drift Zero",
      version: "0.9.8",
      install_path: "~/Games/Peerdeck/vector-drift-zero",
      size_bytes: 860_000_000,
      playtime_seconds: 16_920,
      last_played_at: "2026-12-15T19:45:00Z",
      trust_status: "verified",
      revocation_reason: null,
      cover_url: null
    },
    {
      source_id: "src-libre-arcade",
      game_id: "obsidian-protocol",
      title: "Obsidian Protocol",
      version: "3.0.1",
      install_path: "~/Games/Peerdeck/obsidian-protocol",
      size_bytes: 2_650_000_000,
      playtime_seconds: 9_300,
      last_played_at: "2026-12-01T14:10:00Z",
      trust_status: "revoked",
      revocation_reason: "Critical vulnerability in bundled Lua networking plugin (CVE-2026-48102). Launch blocked until patched build 3.0.2 is published.",
      cover_url: null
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
      error_message: null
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
      upload_speed_bps: 1_480_000,
      peers: 11,
      error_message: null
    }
  ];

  const settings: AppSettings = {
    install_dir: "~/Games/Peerdeck",
    seed_after_download: true,
    upload_limit_kbps: 4096,
    unload_webview_on_close: true,
    prefer_dht_fallback: true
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

  return { sources, games, installed, downloads, settings, shareInfo };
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
  const created: SourceView = {
    source_id: `src-${Date.now()}`,
    name: host,
    description: `Subscribed via HTTPS mirror ${url}`,
    seq: 1,
    expires_at: "2027-12-31T00:00:00Z",
    https_mirrors: [url],
    dht_public_key: null,
    iroh_node_id: null,
    quorum_required: 2,
    curators_total: 2,
    last_synced_at: new Date().toISOString(),
    transport_used: "HTTPS",
    entry_count: 0
  };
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
  return [...getDemoStore().installed];
}

export async function installGame(
  sourceId: string,
  gameId: string
): Promise<DownloadView> {
  if (isTauriRuntime()) {
    return invoke<DownloadView>("install_game", { sourceId, gameId });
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
    download_speed_bps: 14_200_000,
    upload_speed_bps: 840_000,
    peers: 19,
    error_message: null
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
  store.installed = store.installed.filter(
    (item) => !(item.source_id === sourceId && item.game_id === gameId)
  );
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
      message: game.revocation_reason ?? "Launch blocked because this release has been revoked."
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
  store.settings = { ...settings };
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

export async function pickFolder(): Promise<string | null> {
  if (isTauriRuntime()) {
    return invoke<string | null>("pick_folder");
  }
  return "C:/Games/CyberDrifter";
}

export async function scanGameFolder(folderPath: string): Promise<FolderScanResult> {
  if (isTauriRuntime()) {
    return invoke<FolderScanResult>("scan_game_folder", { folderPath });
  }
  const clean = folderPath.trim().replace(/\\/g, "/");
  const segments = clean.split("/").filter(Boolean);
  const title = segments[segments.length - 1] || "Local Game";
  const slug = title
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
        transport_used: "HTTPS",
        entry_count: 1
      },
      ...store.sources
    ];
  }

  const nowIso = new Date().toISOString();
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
    cover_url: null,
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
      playtime_seconds: 0,
      last_played_at: null,
      trust_status: "verified",
      revocation_reason: null,
      cover_url: null
    },
    ...store.installed.filter(
      (g) => !(g.source_id === sourceId && g.game_id === created.game_id)
    )
  ];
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
      error_message: null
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
