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
  const escapedTitle = title
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;");
  const escapedSub = subtitle
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;");
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">
    <defs>
      <linearGradient id="bg" x1="0%" y1="0%" x2="100%" y2="100%">
        <stop offset="0%" stop-color="${primary}" />
        <stop offset="60%" stop-color="${secondary}" />
        <stop offset="100%" stop-color="#0a0b0e" />
      </linearGradient>
    </defs>
    <rect width="${width}" height="${height}" fill="url(#bg)" />
    <circle cx="${Math.round(width * 0.74)}" cy="${Math.round(height * 0.32)}" r="${Math.round(height * 0.26)}" fill="none" stroke="${accent}" stroke-opacity="0.18" stroke-width="2" />
    <circle cx="${Math.round(width * 0.74)}" cy="${Math.round(height * 0.32)}" r="${Math.round(height * 0.4)}" fill="none" stroke="#ffffff" stroke-opacity="0.07" stroke-width="1.5" />
    <path d="M0 ${Math.round(height * 0.75)} Q ${Math.round(width * 0.45)} ${Math.round(height * 0.62)} ${width} ${Math.round(height * 0.78)} L ${width} ${height} L 0 ${height} Z" fill="#0a0b0e" fill-opacity="0.62" />
    <text x="${Math.round(width * 0.08)}" y="${Math.round(height * (wide ? 0.84 : 0.82))}" fill="#ffffff" fill-opacity="0.92" font-family="system-ui, -apple-system, sans-serif" font-size="${wide ? 54 : 44}" font-weight="300" letter-spacing="-1">${escapedTitle}</text>
    <text x="${Math.round(width * 0.08)}" y="${Math.round(height * (wide ? 0.91 : 0.88))}" fill="${accent}" fill-opacity="0.72" font-family="system-ui, -apple-system, sans-serif" font-size="${wide ? 20 : 16}" font-weight="400" letter-spacing="3">${escapedSub.toUpperCase()}</text>
  </svg>`;
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}
