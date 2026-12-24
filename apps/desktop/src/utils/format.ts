import type { ConnectionType } from "../types/opendepot";

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) {
    return "0 B";
  }
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unitIndex = 0;
  while (value >= 1024 && unitIndex < units.length - 1) {
    value /= 1024;
    unitIndex += 1;
  }
  const decimals = unitIndex >= 3 ? 2 : unitIndex === 2 ? 1 : 0;
  return `${value.toFixed(decimals)} ${units[unitIndex]}`;
}

export function formatSpeed(bps: number): string {
  if (!Number.isFinite(bps) || bps <= 0) {
    return "0 B/s";
  }
  return `${formatBytes(bps)}/s`;
}

export function formatPlaytime(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds <= 0) {
    return "Never played";
  }
  const totalMinutes = Math.floor(seconds / 60);
  if (totalMinutes < 60) {
    return `${Math.max(1, totalMinutes)} min`;
  }
  const hours = Math.floor(totalMinutes / 60);
  const mins = totalMinutes % 60;
  if (mins === 0) {
    return `${hours} hr`;
  }
  return `${hours} hr ${mins} min`;
}

export function formatHubPlaytime(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds <= 0) {
    return "Not played yet";
  }
  const totalMinutes = Math.floor(seconds / 60);
  if (totalMinutes < 60) {
    return `${Math.max(1, totalMinutes)} min`;
  }
  const hours = seconds / 3600;
  return `${hours.toFixed(1)} hrs`;
}

export function formatSessionDuration(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds <= 0) {
    return "0m";
  }
  const totalMinutes = Math.max(1, Math.round(seconds / 60));
  if (totalMinutes < 60) {
    return `${totalMinutes}m`;
  }
  const hours = Math.floor(totalMinutes / 60);
  const mins = totalMinutes % 60;
  return mins > 0 ? `${hours}h ${mins}m` : `${hours}h`;
}

export function formatRelativeDate(iso: string | null): string {
  if (!iso) {
    return "Never";
  }
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return iso;
  }
  const diffMs = Date.now() - date.getTime();
  if (diffMs < 0) {
    return formatDateOnly(iso);
  }
  const diffMinutes = Math.floor(diffMs / 60000);
  if (diffMinutes < 2) {
    return "Just now";
  }
  if (diffMinutes < 60) {
    return `${diffMinutes} min ago`;
  }
  const diffHours = Math.floor(diffMinutes / 60);
  if (diffHours < 24) {
    return diffHours === 1 ? "1 hr ago" : `${diffHours} hrs ago`;
  }
  const diffDays = Math.floor(diffHours / 24);
  if (diffDays === 1) {
    return "Yesterday";
  }
  if (diffDays < 7) {
    return `${diffDays} days ago`;
  }
  return formatDateOnly(iso);
}

export function formatDateTime(iso: string | null): string {
  if (!iso) {
    return "Never";
  }
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return iso;
  }
  return new Intl.DateTimeFormat("en-US", {
    year: "numeric",
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit"
  }).format(date);
}

export function formatDateOnly(iso: string | null): string {
  if (!iso) {
    return "Unknown";
  }
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return iso;
  }
  return new Intl.DateTimeFormat("en-US", {
    year: "numeric",
    month: "short",
    day: "numeric"
  }).format(date);
}

export function truncateKey(key: string, head = 12, tail = 8): string {
  if (key.length <= head + tail + 3) {
    return key;
  }
  return `${key.slice(0, head)}...${key.slice(-tail)}`;
}

export function formatConnectionLabel(type?: ConnectionType): string {
  switch (type) {
    case "lan_direct":
      return "LAN Direct";
    case "internet_direct":
      return "Internet Direct";
    case "encrypted_relay":
      return "Encrypted Relay";
    case "http_seed":
      return "HTTPS Seed";
    default:
      return "Internet Direct";
  }
}

const COVER_PALETTES: ReadonlyArray<readonly [string, string, string]> = [
  ["#171920", "#262a35", "#d4d8e2"],
  ["#181a1f", "#2b2f38", "#cfd4de"],
  ["#15171c", "#232730", "#dcdfe6"],
  ["#1b1c22", "#2d3039", "#c8cdd8"],
  ["#16181e", "#252932", "#d8dce6"],
  ["#191b21", "#2a2e38", "#d0d5df"]
];

export function getCoverGradient(seed: string): {
  background: string;
  heroBackground: string;
  accent: string;
  monogram: string;
} {
  let hash = 0;
  for (let i = 0; i < seed.length; i += 1) {
    hash = (hash * 31 + seed.charCodeAt(i)) >>> 0;
  }
  const palette = COVER_PALETTES[hash % COVER_PALETTES.length];
  const angle = 135 + (hash % 30);
  const words = seed
    .replace(/[^a-zA-Z0-9\s]/g, " ")
    .trim()
    .split(/\s+/)
    .filter(Boolean);
  const monogram =
    words.length >= 2
      ? `${words[0][0]}${words[1][0]}`.toUpperCase()
      : seed.slice(0, 2).toUpperCase();

  return {
    background: `linear-gradient(${angle}deg, ${palette[0]} 0%, ${palette[1]} 100%)`,
    heroBackground: `linear-gradient(135deg, ${palette[1]} 0%, ${palette[0]} 55%, #0a0b0e 100%)`,
    accent: palette[2],
    monogram
  };
}

export function getTrophyRarityTier(rarityPercent: number): string {
  if (rarityPercent < 5) {
    return "Ultra Rare";
  }
  if (rarityPercent < 15) {
    return "Very Rare";
  }
  if (rarityPercent < 35) {
    return "Rare";
  }
  return "Common";
}

export function formatTrophyRarity(rarityPercent: number, percentFirst = false): string {
  if (!Number.isFinite(rarityPercent) || rarityPercent <= 0) {
    return "";
  }
  const tier = getTrophyRarityTier(rarityPercent);
  const pctText = `${rarityPercent.toFixed(1)}%`;
  if (tier === "Common") {
    return percentFirst ? `${pctText} Common` : `Common ${pctText}`;
  }
  return percentFirst ? `${pctText} ${tier}` : `${tier} ${pctText}`;
}

export function formatReviewCount(count: number): string {
  if (!Number.isFinite(count) || count <= 0) {
    return "0";
  }
  if (count >= 1_000_000) {
    return `${(count / 1_000_000).toFixed(1).replace(/\.0$/, "")}M`;
  }
  if (count >= 1_000) {
    return `${Math.round(count / 1_000)}k`;
  }
  return count.toLocaleString();
}

export function formatEtaSeconds(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds <= 0) {
    return "0s";
  }
  const rounded = Math.ceil(seconds);
  if (rounded < 60) {
    return `${rounded}s`;
  }
  const minutes = Math.floor(rounded / 60);
  const remSec = rounded % 60;
  if (minutes < 60) {
    return remSec > 0 ? `${minutes}m ${remSec}s` : `${minutes}m`;
  }
  const hours = Math.floor(minutes / 60);
  const remMin = minutes % 60;
  return remMin > 0 ? `${hours}h ${remMin}m` : `${hours}h`;
}

export function extractReleaseTags(rawTitle: string): string[] {
  const input = rawTitle.trim();
  if (!input) {
    return [];
  }
  const tags: string[] = [];
  const pushTag = (tag: string) => {
    if (tags.length < 3 && !tags.includes(tag)) {
      tags.push(tag);
    }
  };

  const semverMatch = input.match(/\bv(\d+(?:\.\d+){1,3}[a-z]?)\b/i);
  if (semverMatch) {
    pushTag(`v${semverMatch[1]}`);
  } else {
    const buildMatch = input.match(/\bbuild[\s._#-]*(\d{4,10})\b/i);
    if (buildMatch) {
      pushTag(`Build ${buildMatch[1]}`);
    } else {
      const shortVerMatch = input.match(/\bv(\d{2,4}[a-z]?)\b/i);
      if (shortVerMatch) {
        pushTag(`v${shortVerMatch[1]}`);
      }
    }
  }

  const featureRules: ReadonlyArray<readonly [RegExp, string]> = [
    [/\bonline[\s._-]*fix\b/i, "Online-Fix"],
    [/\bgog\b/i, "GOG"],
    [/\bportable\b/i, "Portable"],
    [/\brepack\b/i, "Repack"],
    [
      /\b(?:all[\s._-]*dlcs?|complete[\s._-]*edition|goty|definitive[\s._-]*edition)\b|\+\s*(?:all\s+)?dlcs?\b/i,
      "All DLC"
    ],
    [/\bmulti(?:lang(?:uage)?|\d+)?\b/i, "Multi"]
  ];

  for (const [pattern, label] of featureRules) {
    if (tags.length >= 3) {
      break;
    }
    if (pattern.test(input)) {
      pushTag(label);
    }
  }

  return tags;
}

export function buildDemoArtworkSvg(
  title: string,
  subtitle: string,
  primary: string,
  secondary: string,
  accent: string,
  wide = false
): string {
  const width = wide ? 1280 : 600;
  const height = wide ? 720 : 840;
  let seed = 0;
  const key = `${title}:${subtitle}`;
  for (let i = 0; i < key.length; i += 1) {
    seed = (seed * 33 + key.charCodeAt(i)) >>> 0;
  }
  const cxRatio = 0.58 + ((seed % 26) / 100);
  const cyRatio = 0.24 + (((seed >> 4) % 24) / 100);
  const cx = Math.round(width * cxRatio);
  const cy = Math.round(height * cyRatio);
  const rInner = Math.round(height * 0.22);
  const rOuter = Math.round(height * 0.38);
  const waveMidX = Math.round(width * (0.35 + ((seed >> 8) % 30) / 100));
  const waveY1 = Math.round(height * 0.72);
  const waveY2 = Math.round(height * 0.56);
  const waveY3 = Math.round(height * 0.78);
  const bandX = Math.round(width * (0.14 + ((seed >> 12) % 22) / 100));
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">
    <defs>
      <linearGradient id="bg" x1="0%" y1="0%" x2="100%" y2="100%">
        <stop offset="0%" stop-color="${primary}" />
        <stop offset="58%" stop-color="${secondary}" />
        <stop offset="100%" stop-color="#0a0b0e" />
      </linearGradient>
      <radialGradient id="glow" cx="${Math.round(cxRatio * 100)}%" cy="${Math.round(cyRatio * 100)}%" r="54%">
        <stop offset="0%" stop-color="${accent}" stop-opacity="0.22" />
        <stop offset="55%" stop-color="${accent}" stop-opacity="0.06" />
        <stop offset="100%" stop-color="#0a0b0e" stop-opacity="0" />
      </radialGradient>
      <linearGradient id="sheen" x1="0%" y1="0%" x2="100%" y2="100%">
        <stop offset="0%" stop-color="#ffffff" stop-opacity="0.09" />
        <stop offset="100%" stop-color="#ffffff" stop-opacity="0" />
      </linearGradient>
    </defs>
    <rect width="${width}" height="${height}" fill="url(#bg)" />
    <rect width="${width}" height="${height}" fill="url(#glow)" />
    <polygon points="${bandX},0 ${bandX + Math.round(width * 0.32)},0 ${bandX + Math.round(width * 0.08)},${height} ${Math.max(0, bandX - Math.round(width * 0.16))},${height}" fill="url(#sheen)" />
    <circle cx="${cx}" cy="${cy}" r="${rInner}" fill="none" stroke="${accent}" stroke-opacity="0.2" stroke-width="1.8" />
    <circle cx="${cx}" cy="${cy}" r="${rOuter}" fill="none" stroke="#ffffff" stroke-opacity="0.08" stroke-width="1.2" />
    <line x1="0" y1="${Math.round(height * 0.68)}" x2="${width}" y2="${Math.round(height * 0.42)}" stroke="#ffffff" stroke-opacity="0.06" stroke-width="1" />
    <path d="M0 ${waveY1} Q ${waveMidX} ${waveY2} ${width} ${waveY3} L ${width} ${height} L 0 ${height} Z" fill="#0a0b0e" fill-opacity="0.62" />
  </svg>`;
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}
