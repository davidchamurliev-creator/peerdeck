import type {
  DownloadOptionView,
  MagnetHealthView,
  SourceReputationView,
  TorrentFileEntry
} from "../types/opendepot";
import { extractReleaseTags, formatCountLabel } from "./format";
import { createTranslator, type ResolvedUiLanguage } from "./i18n";

export type StoreOption = DownloadOptionView;

export type ReleaseDeliveryKind = "instant" | "archive" | "installer";

export interface RankedStoreReleases {
  recommended: StoreOption | null;
  reason: string;
  scoreByKey: Record<string, number>;
  ranked: StoreOption[];
}

const INSTANT_PLAY_EN_PATTERN =
  /\b(portable|pre[\s-]?installed|preinstalled|steam[\s-]?rip|steamrip|insaneramzes|0xdeadc0de|unpacked|no[\s-]?install|folder|direct[\s-]?play)\b/i;

const INSTANT_PLAY_RU_PATTERN =
  /распакован|портатив|без\s+установк|папка\s+с\s+игр/i;

const INSTALLER_EN_PATTERN =
  /\b(repack|re-pack|fitgirl|dodi|xatab|chovka|decepticon|rg[\s.-]?mechanics|mechanics|elamigos|kaos|masquerade|iso|setup|installer|dvd[59]?)\b/i;

const INSTALLER_RU_PATTERN = /репак|установщик|образ\s+диска/i;

const REDIST_PATH_PATTERN =
  /(^|\/)(_?commonredist|redist|directx|vcredist|dotnet|physx|openal|dxsetup|support|prerequisites)(\/|$)/i;

const HELPER_EXE_PATTERN =
  /^(setup|install|uninstall|unins\d*|dxsetup)\.exe$|vcredist|vc_redist|ndp\d+|dotnet|physx|crashhandler|crashreporter|unitycrashhandler|ue4prereq|ueprereq/i;

const ARCHIVE_FILE_PATTERN = /\.(zip|7z|rar|iso|tar\.gz|tar\.zst|tgz)$/i;

export function classifyReleaseDelivery(option: StoreOption): ReleaseDeliveryKind {
  if (option.protocol === "peerdeck_swarm" || option.trust_status === "verified") {
    return "instant";
  }
  const combined = `${option.raw_title} ${option.source_name}`;
  if (
    INSTANT_PLAY_EN_PATTERN.test(combined) ||
    INSTANT_PLAY_RU_PATTERN.test(combined)
  ) {
    return "instant";
  }
  if (
    INSTALLER_EN_PATTERN.test(combined) ||
    INSTALLER_RU_PATTERN.test(combined)
  ) {
    return "installer";
  }
  return "archive";
}

function normalizeTorrentPath(path: string): string {
  return path.replace(/\\/g, "/").trim().toLowerCase();
}

function isInstallerTorrentFile(lowerPath: string): boolean {
  const base = lowerPath.split("/").pop() ?? lowerPath;
  if (base === "setup.exe" || base === "install.exe" || base.endsWith(".msi")) {
    return true;
  }
  if (/^setup-[^/]+\.bin$/.test(base) || /^fg-[^/]+\.bin$/.test(base)) {
    return true;
  }
  return false;
}

function isDirectGameExecutable(lowerPath: string): boolean {
  if (REDIST_PATH_PATTERN.test(lowerPath)) {
    return false;
  }
  const base = lowerPath.split("/").pop() ?? lowerPath;
  if (lowerPath.endsWith(".exe")) {
    return !HELPER_EXE_PATTERN.test(base);
  }
  if (
    lowerPath.endsWith(".app") ||
    lowerPath.includes(".app/") ||
    lowerPath.endsWith(".sh")
  ) {
    return true;
  }
  return false;
}

export function classifyTorrentFilesDelivery(
  files: TorrentFileEntry[]
): ReleaseDeliveryKind {
  if (files.length === 0) {
    return "archive";
  }
  let hasInstaller = false;
  let hasDirectGameExe = false;
  let hasArchive = false;

  for (const entry of files) {
    const lowerPath = normalizeTorrentPath(entry.path);
    if (!lowerPath) {
      continue;
    }
    if (isInstallerTorrentFile(lowerPath)) {
      hasInstaller = true;
    }
    if (isDirectGameExecutable(lowerPath)) {
      hasDirectGameExe = true;
    }
    if (ARCHIVE_FILE_PATTERN.test(lowerPath)) {
      hasArchive = true;
    }
  }

  if (hasInstaller && !hasDirectGameExe) {
    return "installer";
  }
  if (hasArchive && !hasDirectGameExe) {
    return "archive";
  }
  if (hasDirectGameExe) {
    return "instant";
  }
  return "archive";
}

export function getReleaseOptionKey(option: StoreOption): string {
  return option.option_id;
}

export function isInstallableReleaseOption(option: StoreOption): boolean {
  if (option.trust_status === "revoked" || option.trust_status === "invalid_signature") {
    return false;
  }
  if (option.trust_status === "verified" && Boolean(option.game_id)) {
    return true;
  }
  if (Boolean(option.download_key && option.download_key.trim())) {
    return true;
  }
  if (Boolean(option.uri && option.uri.trim())) {
    return true;
  }
  return false;
}

function getDedupSignature(option: StoreOption): string {
  if (option.protocol === "peerdeck_swarm" && option.game_id) {
    return `swarm::${option.source_id}::${option.game_id}`;
  }
  const cleanUri = option.uri?.trim().toLowerCase() ?? "";
  if (cleanUri) {
    return `${option.protocol}::${cleanUri}`;
  }
  return `${option.protocol}::${option.source_id}::${option.raw_title.trim().toLowerCase()}::${option.uri_index}`;
}

function parseUploadAgeDays(uploadDate: string | null): number | null {
  if (!uploadDate) {
    return null;
  }
  const ts = Date.parse(uploadDate);
  if (!Number.isFinite(ts)) {
    return null;
  }
  const diffMs = Date.now() - ts;
  if (diffMs < 0) {
    return 0;
  }
  return diffMs / 86_400_000;
}

function findSourceReputation(
  option: StoreOption,
  reputationBySource: Record<string, SourceReputationView>
): SourceReputationView | null {
  if (reputationBySource[option.source_id]) {
    return reputationBySource[option.source_id];
  }
  const lowerName = option.source_name.trim().toLowerCase();
  for (const rep of Object.values(reputationBySource)) {
    if (rep.source_name.trim().toLowerCase() === lowerName) {
      return rep;
    }
  }
  return null;
}

function scoreReleaseOption(
  option: StoreOption,
  healthByUri: Record<string, MagnetHealthView>,
  reputationBySource: Record<string, SourceReputationView>
): {
  score: number;
  installable: boolean;
  deliveryKind: ReleaseDeliveryKind;
  seeders: number;
  tags: string[];
  trustScore: number | null;
  ageDays: number | null;
} {
  const deliveryKind = classifyReleaseDelivery(option);
  const installable = isInstallableReleaseOption(option);
  if (!installable) {
    return {
      score: -1000,
      installable: false,
      deliveryKind,
      seeders: 0,
      tags: [],
      trustScore: null,
      ageDays: null
    };
  }

  let score = 100;
  let seeders = 0;

  if (deliveryKind === "instant") {
    score += 55;
  } else if (deliveryKind === "archive") {
    score += 10;
  } else if (deliveryKind === "installer") {
    score -= 35;
  }

  if (option.protocol === "peerdeck_swarm" || option.trust_status === "verified") {
    score += 75;
  } else if (option.protocol === "http") {
    score += 22;
  } else if (option.protocol === "magnet") {
    score += 18;
  }

  if (option.protocol === "magnet") {
    const health = option.uri ? healthByUri[option.uri] : undefined;
    if (health) {
      seeders = Math.max(0, health.seeders);
      if (seeders > 0) {
        score += Math.round(Math.log10(seeders + 1) * 34);
      } else {
        score -= 48;
      }
    } else {
      score += 6;
    }
  }

  const ageDays = parseUploadAgeDays(option.upload_date);
  if (ageDays !== null) {
    if (ageDays <= 30) {
      score += 18;
    } else if (ageDays <= 90) {
      score += 12;
    } else if (ageDays <= 365) {
      score += 6;
    }
  }

  const reputation = findSourceReputation(option, reputationBySource);
  const trustScore = reputation ? reputation.trust_score : null;
  if (reputation) {
    score += Math.round((Math.max(0, Math.min(100, reputation.trust_score)) / 100) * 28);
    if (reputation.last_sync_ok) {
      score += 4;
    }
  }

  const tags = extractReleaseTags(option.raw_title);
  let tagBonus = 0;
  for (const tag of tags) {
    if (tag === "GOG") {
      tagBonus += 6;
    } else if (tag === "Portable") {
      tagBonus += 5;
    } else if (tag === "All DLC") {
      tagBonus += 5;
    }
  }
  score += Math.min(16, tagBonus);

  return {
    score,
    installable: true,
    deliveryKind,
    seeders,
    tags,
    trustScore,
    ageDays
  };
}

export function rankStoreReleases(
  options: StoreOption[],
  healthByUri: Record<string, MagnetHealthView>,
  reputationBySource: Record<string, SourceReputationView>,
  lang: ResolvedUiLanguage = "en"
): RankedStoreReleases {
  if (options.length === 0) {
    return {
      recommended: null,
      reason: "",
      scoreByKey: {},
      ranked: []
    };
  }

  const t = createTranslator(lang);
  const scoreByKey: Record<string, number> = {};
  const metaByKey = new Map<
    string,
    ReturnType<typeof scoreReleaseOption>
  >();

  for (const opt of options) {
    const key = getReleaseOptionKey(opt);
    const meta = scoreReleaseOption(opt, healthByUri, reputationBySource);
    scoreByKey[key] = meta.score;
    metaByKey.set(key, meta);
  }

  const dedupedBySig = new Map<string, StoreOption>();
  for (const opt of options) {
    const sig = getDedupSignature(opt);
    const existing = dedupedBySig.get(sig);
    if (!existing) {
      dedupedBySig.set(sig, opt);
      continue;
    }
    const curScore = scoreByKey[getReleaseOptionKey(opt)] ?? -1000;
    const prevScore = scoreByKey[getReleaseOptionKey(existing)] ?? -1000;
    if (curScore > prevScore) {
      dedupedBySig.set(sig, opt);
    }
  }

  const ranked = Array.from(dedupedBySig.values()).sort((a, b) => {
    const keyA = getReleaseOptionKey(a);
    const keyB = getReleaseOptionKey(b);
    const scoreDiff = (scoreByKey[keyB] ?? -1000) - (scoreByKey[keyA] ?? -1000);
    if (scoreDiff !== 0) {
      return scoreDiff;
    }
    const seedsA = metaByKey.get(keyA)?.seeders ?? 0;
    const seedsB = metaByKey.get(keyB)?.seeders ?? 0;
    if (seedsB !== seedsA) {
      return seedsB - seedsA;
    }
    const tsA = a.upload_date ? Date.parse(a.upload_date) : 0;
    const tsB = b.upload_date ? Date.parse(b.upload_date) : 0;
    const validTsA = Number.isFinite(tsA) ? tsA : 0;
    const validTsB = Number.isFinite(tsB) ? tsB : 0;
    if (validTsB !== validTsA) {
      return validTsB - validTsA;
    }
    return a.option_id.localeCompare(b.option_id);
  });

  const recommended =
    ranked.find((opt) => metaByKey.get(getReleaseOptionKey(opt))?.installable) ??
    null;

  if (!recommended) {
    return {
      recommended: null,
      reason: "",
      scoreByKey,
      ranked
    };
  }

  const topMeta = metaByKey.get(getReleaseOptionKey(recommended));
  const reasons: string[] = [];

  if (topMeta?.deliveryKind === "instant") {
    reasons.push(t("rank.instantPlay"));
  }

  if (
    recommended.protocol === "peerdeck_swarm" ||
    recommended.trust_status === "verified"
  ) {
    reasons.push(t("rank.verifiedSwarm"));
  } else if (recommended.protocol === "magnet" && topMeta && topMeta.seeders > 0) {
    reasons.push(
      formatCountLabel(
        topMeta.seeders,
        lang,
        "live seed",
        "live seeds",
        "сид онлайн",
        "сида онлайн",
        "сидов онлайн"
      )
    );
  } else if (recommended.protocol === "http") {
    reasons.push(t("rank.directMirror"));
  }

  if (
    topMeta &&
    topMeta.trustScore !== null &&
    topMeta.trustScore >= 70 &&
    reasons.length < 3
  ) {
    reasons.push(`${t("rank.trustedSource")} (${topMeta.trustScore})`);
  }

  const highlightTags = (topMeta?.tags ?? []).filter((tag) => {
    if (tag === "GOG" || tag === "All DLC") {
      return true;
    }
    if (tag === "Portable" && topMeta?.deliveryKind !== "instant") {
      return true;
    }
    return false;
  });
  if (highlightTags.length > 0 && reasons.length < 3) {
    reasons.push(highlightTags.slice(0, 2).join(", "));
  }

  if (topMeta && topMeta.ageDays !== null && topMeta.ageDays <= 90 && reasons.length < 3) {
    reasons.push(t("rank.recentRelease"));
  }

  if (reasons.length === 0) {
    reasons.push(t("rank.cleanBuild"));
  }

  return {
    recommended,
    reason: reasons.slice(0, 3).join(", "),
    scoreByKey,
    ranked
  };
}
