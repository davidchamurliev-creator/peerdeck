import type { ConnectionType, TrophyTier } from "../types/opendepot";
import type { ResolvedUiLanguage } from "./i18n";

export function pluralizeRu(
  count: number,
  one: string,
  few: string,
  many: string
): string {
  const abs = Math.abs(Math.trunc(count));
  const mod100 = abs % 100;
  const mod10 = abs % 10;
  if (mod100 >= 11 && mod100 <= 14) {
    return many;
  }
  if (mod10 === 1) {
    return one;
  }
  if (mod10 >= 2 && mod10 <= 4) {
    return few;
  }
  return many;
}

export function formatCountLabel(
  count: number,
  lang: ResolvedUiLanguage,
  enOne: string,
  enMany: string,
  ruOne: string,
  ruFew: string,
  ruMany: string
): string {
  const formattedCount = count.toLocaleString(lang === "ru" ? "ru-RU" : "en-US");
  if (lang === "ru") {
    return `${formattedCount} ${pluralizeRu(count, ruOne, ruFew, ruMany)}`;
  }
  return `${formattedCount} ${Math.abs(count) === 1 ? enOne : enMany}`;
}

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

export function formatPlaytime(
  seconds: number,
  lang: ResolvedUiLanguage = "en"
): string {
  if (!Number.isFinite(seconds) || seconds <= 0) {
    return lang === "ru" ? "Не запускалась" : "Never played";
  }
  const totalMinutes = Math.floor(seconds / 60);
  if (totalMinutes < 60) {
    const mins = Math.max(1, totalMinutes);
    return lang === "ru" ? `${mins} мин` : `${mins} min`;
  }
  const hours = Math.floor(totalMinutes / 60);
  const mins = totalMinutes % 60;
  if (mins === 0) {
    return lang === "ru" ? `${hours} ч` : `${hours} hr`;
  }
  return lang === "ru" ? `${hours} ч ${mins} мин` : `${hours} hr ${mins} min`;
}

export function formatHubPlaytime(
  seconds: number,
  lang: ResolvedUiLanguage = "en"
): string {
  if (!Number.isFinite(seconds) || seconds <= 0) {
    return lang === "ru" ? "Не запускалась" : "Never played";
  }
  const totalMinutes = Math.floor(seconds / 60);
  if (totalMinutes < 60) {
    const mins = Math.max(1, totalMinutes);
    return lang === "ru" ? `${mins} мин` : `${mins} min`;
  }
  const hours = seconds / 3600;
  return lang === "ru" ? `${hours.toFixed(1)} ч` : `${hours.toFixed(1)} hrs`;
}

export function formatSessionDuration(
  seconds: number,
  lang: ResolvedUiLanguage = "en"
): string {
  if (!Number.isFinite(seconds) || seconds <= 0) {
    return lang === "ru" ? "0 мин" : "0m";
  }
  const totalMinutes = Math.max(1, Math.round(seconds / 60));
  if (totalMinutes < 60) {
    return lang === "ru" ? `${totalMinutes} мин` : `${totalMinutes}m`;
  }
  const hours = Math.floor(totalMinutes / 60);
  const mins = totalMinutes % 60;
  if (lang === "ru") {
    return mins > 0 ? `${hours} ч ${mins} мин` : `${hours} ч`;
  }
  return mins > 0 ? `${hours}h ${mins}m` : `${hours}h`;
}

export function formatRelativeDate(
  iso: string | null,
  lang: ResolvedUiLanguage = "en"
): string {
  if (!iso) {
    return lang === "ru" ? "Никогда" : "Never";
  }
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return iso;
  }
  const diffMs = Date.now() - date.getTime();
  if (diffMs < 0) {
    return formatDateOnly(iso, lang);
  }
  const diffMinutes = Math.floor(diffMs / 60000);
  if (diffMinutes < 2) {
    return lang === "ru" ? "только что" : "Just now";
  }
  if (diffMinutes < 60) {
    return lang === "ru" ? `${diffMinutes} мин назад` : `${diffMinutes} min ago`;
  }
  const diffHours = Math.floor(diffMinutes / 60);
  if (diffHours < 24) {
    if (lang === "ru") {
      return `${diffHours} ч назад`;
    }
    return diffHours === 1 ? "1 hr ago" : `${diffHours} hrs ago`;
  }
  const diffDays = Math.floor(diffHours / 24);
  if (diffDays === 1) {
    return lang === "ru" ? "вчера" : "Yesterday";
  }
  if (diffDays < 7) {
    return lang === "ru" ? `${diffDays} дн назад` : `${diffDays} days ago`;
  }
  return formatDateOnly(iso, lang);
}

export function formatDateTime(
  iso: string | null,
  lang: ResolvedUiLanguage = "en"
): string {
  if (!iso) {
    return lang === "ru" ? "Никогда" : "Never";
  }
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return iso;
  }
  return new Intl.DateTimeFormat(lang === "ru" ? "ru-RU" : "en-US", {
    year: "numeric",
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit"
  }).format(date);
}

export function formatDateOnly(
  iso: string | null,
  lang: ResolvedUiLanguage = "en"
): string {
  if (!iso) {
    return lang === "ru" ? "Неизвестно" : "Unknown";
  }
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return iso;
  }
  return new Intl.DateTimeFormat(lang === "ru" ? "ru-RU" : "en-US", {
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

export function formatConnectionLabel(
  type?: ConnectionType,
  lang: ResolvedUiLanguage = "en"
): string {
  switch (type) {
    case "lan_direct":
      return lang === "ru" ? "Локальная сеть" : "LAN Direct";
    case "internet_direct":
      return lang === "ru" ? "Прямой P2P" : "Internet Direct";
    case "encrypted_relay":
      return lang === "ru" ? "Шифр. ретранслятор" : "Encrypted Relay";
    case "http_seed":
      return lang === "ru" ? "HTTPS-зеркало" : "HTTPS Seed";
    default:
      return lang === "ru" ? "Прямой P2P" : "Internet Direct";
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

export function getTrophyRarityTier(
  rarityPercent: number,
  lang: ResolvedUiLanguage = "en"
): string {
  if (rarityPercent < 5) {
    return lang === "ru" ? "Ультраредкий" : "Ultra Rare";
  }
  if (rarityPercent < 15) {
    return lang === "ru" ? "Очень редкий" : "Very Rare";
  }
  if (rarityPercent < 35) {
    return lang === "ru" ? "Редкий" : "Rare";
  }
  return lang === "ru" ? "Обычный" : "Common";
}

export function formatTrophyRarity(
  rarityPercent: number,
  percentFirst = false,
  lang: ResolvedUiLanguage = "en"
): string {
  if (!Number.isFinite(rarityPercent) || rarityPercent <= 0) {
    return "";
  }
  const tier = getTrophyRarityTier(rarityPercent, lang);
  const pctText = `${rarityPercent.toFixed(1)}%`;
  return percentFirst ? `${pctText} ${tier}` : `${tier} ${pctText}`;
}

export function formatTrophyTier(
  tier: TrophyTier | string,
  lang: ResolvedUiLanguage = "en"
): string {
  switch (tier.toLowerCase()) {
    case "platinum":
      return lang === "ru" ? "Платина" : "Platinum";
    case "gold":
      return lang === "ru" ? "Золото" : "Gold";
    case "silver":
      return lang === "ru" ? "Серебро" : "Silver";
    default:
      return lang === "ru" ? "Бронза" : "Bronze";
  }
}

export function formatReviewCount(
  count: number,
  lang: ResolvedUiLanguage = "en"
): string {
  if (!Number.isFinite(count) || count <= 0) {
    return "0";
  }
  if (count >= 1_000_000) {
    const val = (count / 1_000_000).toFixed(1).replace(/\.0$/, "");
    return lang === "ru" ? `${val} млн` : `${val}M`;
  }
  if (count >= 1_000) {
    const val = Math.round(count / 1_000);
    return lang === "ru" ? `${val} тыс.` : `${val}k`;
  }
  return count.toLocaleString(lang === "ru" ? "ru-RU" : "en-US");
}

export function formatEtaSeconds(
  seconds: number,
  lang: ResolvedUiLanguage = "en"
): string {
  if (!Number.isFinite(seconds) || seconds <= 0) {
    return lang === "ru" ? "0 с" : "0s";
  }
  const rounded = Math.ceil(seconds);
  if (rounded < 60) {
    return lang === "ru" ? `${rounded} с` : `${rounded}s`;
  }
  const minutes = Math.floor(rounded / 60);
  const remSec = rounded % 60;
  if (minutes < 60) {
    if (lang === "ru") {
      return remSec > 0 ? `${minutes} мин ${remSec} с` : `${minutes} мин`;
    }
    return remSec > 0 ? `${minutes}m ${remSec}s` : `${minutes}m`;
  }
  const hours = Math.floor(minutes / 60);
  const remMin = minutes % 60;
  if (lang === "ru") {
    return remMin > 0 ? `${hours} ч ${remMin} мин` : `${hours} ч`;
  }
  return remMin > 0 ? `${hours}h ${remMin}m` : `${hours}h`;
}

export function formatEta(
  remainingBytes: number,
  speedBps: number,
  lang: ResolvedUiLanguage = "en"
): string | null {
  if (
    !Number.isFinite(remainingBytes) ||
    !Number.isFinite(speedBps) ||
    remainingBytes <= 0 ||
    speedBps <= 1024
  ) {
    return null;
  }
  const seconds = remainingBytes / speedBps;
  if (seconds < 60) {
    return lang === "ru" ? "< 1м осталось" : "< 1m left";
  }
  const totalMinutes = Math.round(seconds / 60);
  if (totalMinutes < 1) {
    return lang === "ru" ? "< 1м осталось" : "< 1m left";
  }
  if (totalMinutes < 60) {
    return lang === "ru" ? `${totalMinutes}м осталось` : `${totalMinutes}m left`;
  }
  const hours = Math.floor(totalMinutes / 60);
  const mins = totalMinutes % 60;
  if (lang === "ru") {
    return mins > 0 ? `${hours}ч ${mins}м осталось` : `${hours}ч осталось`;
  }
  return mins > 0 ? `${hours}h ${mins}m left` : `${hours}h left`;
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
    [
      /\b(?:portable|pre[\s-]?installed|preinstalled|steam[\s-]?rip|steamrip|unpacked|no[\s-]?install|direct[\s-]?play)\b|распакован|портатив/i,
      "Portable"
    ],
    [/\brepack\b|репак/i, "Repack"],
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
