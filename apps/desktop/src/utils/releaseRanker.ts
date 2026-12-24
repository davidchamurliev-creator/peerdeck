import type {
  DownloadOptionView,
  MagnetHealthView,
  SourceReputationView
} from "../types/opendepot";
import { extractReleaseTags, formatCountLabel } from "./format";
import { createTranslator, type ResolvedUiLanguage } from "./i18n";

export type StoreOption = DownloadOptionView;

export interface RankedStoreReleases {
  recommended: StoreOption | null;
  reason: string;
  scoreByKey: Record<string, number>;
  ranked: StoreOption[];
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
  seeders: number;
  tags: string[];
  trustScore: number | null;
  ageDays: number | null;
} {
  const installable = isInstallableReleaseOption(option);
  if (!installable) {
    return {
      score: -1000,
      installable: false,
      seeders: 0,
      tags: [],
      trustScore: null,
      ageDays: null
    };
  }

  let score = 100;
  let seeders = 0;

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
    } else if (tag === "Repack") {
      tagBonus += 4;
    }
  }
  score += Math.min(16, tagBonus);

  return {
    score,
    installable: true,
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

  if (topMeta && topMeta.trustScore !== null && topMeta.trustScore >= 70) {
    reasons.push(`${t("rank.trustedSource")} (${topMeta.trustScore})`);
  }

  const highlightTags = (topMeta?.tags ?? []).filter((tag) =>
    tag === "GOG" || tag === "Portable" || tag === "Repack" || tag === "All DLC"
  );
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
