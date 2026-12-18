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
  ["#0a2240", "#124b7a", "#38bdf8"],
  ["#161b4f", "#2f338f", "#818cf8"],
  ["#063b36", "#0e6b63", "#2dd4bf"],
  ["#2a0f4d", "#5b21a8", "#c084fc"],
  ["#3a190a", "#8c3513", "#fb923c"],
  ["#0f2454", "#1d4ed8", "#60a5fa"],
  ["#3b1228", "#881337", "#fb7185"],
  ["#102e26", "#166534", "#4ade80"]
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
  const angle = 130 + (hash % 35);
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
    background: `linear-gradient(${angle}deg, ${palette[0]} 0%, ${palette[1]} 58%, ${palette[2]} 145%)`,
    heroBackground: `radial-gradient(circle at 72% 24%, ${palette[2]}44 0%, ${palette[1]}66 36%, ${palette[0]}dd 72%, #050914 100%)`,
    accent: palette[2],
    monogram
  };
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
  const escapedTitle = title.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
  const escapedSub = subtitle.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">
    <defs>
      <linearGradient id="bg" x1="0%" y1="0%" x2="100%" y2="100%">
        <stop offset="0%" stop-color="${primary}" />
        <stop offset="55%" stop-color="${secondary}" />
        <stop offset="100%" stop-color="#050914" />
      </linearGradient>
      <radialGradient id="orb" cx="72%" cy="28%" r="55%">
        <stop offset="0%" stop-color="${accent}" stop-opacity="0.72" />
        <stop offset="55%" stop-color="${secondary}" stop-opacity="0.18" />
        <stop offset="100%" stop-color="#050914" stop-opacity="0" />
      </radialGradient>
      <radialGradient id="orb2" cx="22%" cy="76%" r="48%">
        <stop offset="0%" stop-color="${accent}" stop-opacity="0.35" />
        <stop offset="100%" stop-color="#050914" stop-opacity="0" />
      </radialGradient>
    </defs>
    <rect width="${width}" height="${height}" fill="url(#bg)" />
    <rect width="${width}" height="${height}" fill="url(#orb)" />
    <rect width="${width}" height="${height}" fill="url(#orb2)" />
    <circle cx="${Math.round(width * 0.75)}" cy="${Math.round(height * 0.3)}" r="${Math.round(height * 0.28)}" fill="none" stroke="${accent}" stroke-opacity="0.22" stroke-width="2" />
    <circle cx="${Math.round(width * 0.75)}" cy="${Math.round(height * 0.3)}" r="${Math.round(height * 0.42)}" fill="none" stroke="#ffffff" stroke-opacity="0.08" stroke-width="1.5" />
    <path d="M0 ${Math.round(height * 0.76)} Q ${Math.round(width * 0.45)} ${Math.round(height * 0.62)} ${width} ${Math.round(height * 0.78)} L ${width} ${height} L 0 ${height} Z" fill="#050914" fill-opacity="0.58" />
    <text x="${Math.round(width * 0.08)}" y="${Math.round(height * (wide ? 0.84 : 0.82))}" fill="#ffffff" fill-opacity="0.92" font-family="system-ui, -apple-system, sans-serif" font-size="${wide ? 54 : 44}" font-weight="800" letter-spacing="-1">${escapedTitle}</text>
    <text x="${Math.round(width * 0.08)}" y="${Math.round(height * (wide ? 0.91 : 0.88))}" fill="${accent}" fill-opacity="0.92" font-family="system-ui, -apple-system, sans-serif" font-size="${wide ? 22 : 18}" font-weight="600" letter-spacing="3">${escapedSub.toUpperCase()}</text>
  </svg>`;
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}
