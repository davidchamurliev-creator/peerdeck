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

const COVER_PALETTES: ReadonlyArray<readonly [string, string, string]> = [
  ["#0f2942", "#164e63", "#38bdf8"],
  ["#1e1b4b", "#312e81", "#818cf8"],
  ["#064e3b", "#0f766e", "#34d399"],
  ["#3b0764", "#6b21a8", "#c084fc"],
  ["#451a03", "#9a3412", "#fb923c"],
  ["#172554", "#1d4ed8", "#60a5fa"],
  ["#3f1d2e", "#881337", "#fb7185"],
  ["#14332b", "#166534", "#4ade80"]
];

export function getCoverGradient(seed: string): {
  background: string;
  accent: string;
  monogram: string;
} {
  let hash = 0;
  for (let i = 0; i < seed.length; i += 1) {
    hash = (hash * 31 + seed.charCodeAt(i)) >>> 0;
  }
  const palette = COVER_PALETTES[hash % COVER_PALETTES.length];
  const angle = 125 + (hash % 40);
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
    background: `linear-gradient(${angle}deg, ${palette[0]} 0%, ${palette[1]} 58%, ${palette[2]} 140%)`,
    accent: palette[2],
    monogram
  };
}
