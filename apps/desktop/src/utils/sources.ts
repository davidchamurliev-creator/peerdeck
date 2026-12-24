export interface SmartSourceHandlers {
  onAddIroh: (code: string) => Promise<void>;
  onAddHttps: (url: string) => Promise<void>;
  onAddDht: (publicKey: string, salt?: string) => Promise<void>;
  onImportJson?: (jsonText: string) => Promise<void>;
  onAddBulkUrls?: (urls: string[]) => Promise<void>;
}

const MARKDOWN_LINK_RE = /^\[[^\]]*\]\(([^)]+)\)$/;
const HYDRA_SCHEME_RE = /^(hydralauncher|hydra):\/\//i;
const HTTP_SCHEME_RE = /^https?:\/\//i;
const DOMAIN_LIKE_RE = /^[a-z0-9.-]+\.[a-z]{2,}(\/|$)/i;
const ANY_SCHEME_RE = /^[a-z][a-z0-9+.-]*:/i;

function unwrapSourceToken(raw: string): string {
  let token = raw.replace(/^\uFEFF/, "").trim();
  for (let i = 0; i < 4; i += 1) {
    const prev = token;
    const mdMatch = token.match(MARKDOWN_LINK_RE);
    if (mdMatch) {
      token = mdMatch[1].trim();
    }
    if (
      token.length >= 2 &&
      ((token.startsWith('"') && token.endsWith('"')) ||
        (token.startsWith("'") && token.endsWith("'")) ||
        (token.startsWith("`") && token.endsWith("`")) ||
        (token.startsWith("<") && token.endsWith(">")))
    ) {
      token = token.slice(1, -1).trim();
    }
    if (token === prev) {
      break;
    }
  }
  return token;
}

function normalizeHostedSourceUrl(rawUrl: string): string {
  const clean = unwrapSourceToken(rawUrl);
  if (!clean) {
    return "";
  }

  const githubMatch = clean.match(
    /^https?:\/\/(?:www\.)?github\.com\/([^/\s]+)\/([^/\s]+)\/blob\/(.+)$/i
  );
  if (githubMatch) {
    return `https://raw.githubusercontent.com/${githubMatch[1]}/${githubMatch[2]}/${githubMatch[3]}`;
  }

  const gitlabMatch = clean.match(
    /^https?:\/\/(?:www\.)?gitlab\.com\/(.+?)\/-\/blob\/(.+)$/i
  );
  if (gitlabMatch) {
    return `https://gitlab.com/${gitlabMatch[1]}/-/raw/${gitlabMatch[2]}`;
  }

  const pastebinMatch = clean.match(
    /^https?:\/\/(?:www\.)?pastebin\.com\/([A-Za-z0-9]+)\/?$/i
  );
  if (pastebinMatch) {
    return `https://pastebin.com/raw/${pastebinMatch[1]}`;
  }

  return clean;
}

function decodeHydraQueryValue(rawValue: string): string {
  let current = rawValue;
  for (let i = 0; i < 2; i += 1) {
    if (!/%[0-9a-fA-F]{2}/.test(current)) {
      break;
    }
    try {
      const decoded = decodeURIComponent(current);
      if (decoded === current) {
        break;
      }
      current = decoded;
      if (HTTP_SCHEME_RE.test(current.trim())) {
        break;
      }
    } catch {
      break;
    }
  }
  return current;
}

function splitDecodedParamUrls(decodedValue: string): string[] {
  const trimmed = decodedValue.trim();
  if (!trimmed) {
    return [];
  }
  if (trimmed.startsWith("[") && trimmed.endsWith("]")) {
    try {
      const parsed = JSON.parse(trimmed);
      if (Array.isArray(parsed)) {
        return parsed.filter((item): item is string => typeof item === "string");
      }
    } catch {
      void 0;
    }
  }
  const byHttpComma = trimmed
    .split(/,\s*(?=https?:\/\/)/i)
    .map((part) => part.trim())
    .filter(Boolean);
  if (byHttpComma.length > 1) {
    return byHttpComma;
  }
  if (trimmed.includes(",")) {
    const parts = trimmed
      .split(",")
      .map((part) => unwrapSourceToken(part))
      .filter(Boolean);
    if (
      parts.length > 1 &&
      parts.every((part) => HTTP_SCHEME_RE.test(part) || DOMAIN_LIKE_RE.test(part))
    ) {
      return parts;
    }
  }
  return [trimmed];
}

export function looksLikeRawJsonCatalog(rawInput: string): boolean {
  const cleaned = rawInput.replace(/^\uFEFF/, "").trim();
  if (!cleaned) {
    return false;
  }
  if (MARKDOWN_LINK_RE.test(cleaned)) {
    return false;
  }
  return cleaned.startsWith("{") || cleaned.startsWith("[");
}

export function extractHydraSourceUrls(rawInput: string): string[] {
  const token = unwrapSourceToken(rawInput);
  if (!token) {
    return [];
  }

  if (HYDRA_SCHEME_RE.test(token)) {
    const queryIdx = token.indexOf("?");
    if (queryIdx < 0) {
      return [];
    }
    const hashIdx = token.indexOf("#", queryIdx + 1);
    const queryString =
      hashIdx >= 0 ? token.slice(queryIdx + 1, hashIdx) : token.slice(queryIdx + 1);
    const extracted: string[] = [];
    const seen = new Set<string>();

    for (const pair of queryString.split("&")) {
      if (!pair) {
        continue;
      }
      const eqIdx = pair.indexOf("=");
      const rawKey = eqIdx >= 0 ? pair.slice(0, eqIdx) : pair;
      const rawVal = eqIdx >= 0 ? pair.slice(eqIdx + 1) : "";
      let key = rawKey;
      try {
        key = decodeURIComponent(rawKey);
      } catch {
        key = rawKey;
      }
      const lowerKey = key.trim().toLowerCase();
      if (lowerKey !== "urls" && lowerKey !== "url" && lowerKey !== "urls[]") {
        continue;
      }
      const decoded = decodeHydraQueryValue(rawVal);
      for (const piece of splitDecodedParamUrls(decoded)) {
        const unwrapped = unwrapSourceToken(piece);
        if (!unwrapped) {
          continue;
        }
        const withScheme = HTTP_SCHEME_RE.test(unwrapped)
          ? unwrapped
          : DOMAIN_LIKE_RE.test(unwrapped) && !ANY_SCHEME_RE.test(unwrapped)
          ? `https://${unwrapped}`
          : "";
        if (!withScheme) {
          continue;
        }
        const normalized = normalizeHostedSourceUrl(withScheme);
        if (normalized && !seen.has(normalized)) {
          seen.add(normalized);
          extracted.push(normalized);
        }
      }
    }

    return extracted;
  }

  if (HTTP_SCHEME_RE.test(token)) {
    const normalized = normalizeHostedSourceUrl(token);
    return normalized ? [normalized] : [];
  }

  if (
    DOMAIN_LIKE_RE.test(token) &&
    !token.includes(" ") &&
    !ANY_SCHEME_RE.test(token)
  ) {
    const normalized = normalizeHostedSourceUrl(`https://${token}`);
    return normalized ? [normalized] : [];
  }

  return [];
}

export async function connectSmartSource(
  rawInput: string,
  handlers: SmartSourceHandlers
): Promise<void> {
  const value = rawInput.replace(/^\uFEFF/, "").trim();
  if (!value) {
    throw new Error("Paste a source link or share code.");
  }

  if (looksLikeRawJsonCatalog(value) && handlers.onImportJson) {
    await handlers.onImportJson(value);
    return;
  }

  const token = unwrapSourceToken(value);

  if (HYDRA_SCHEME_RE.test(token)) {
    const urls = extractHydraSourceUrls(token);
    if (urls.length === 0) {
      throw new Error("Hydra link does not contain a valid source URL.");
    }
    if (urls.length > 1 && handlers.onAddBulkUrls) {
      await handlers.onAddBulkUrls(urls);
      return;
    }
    await handlers.onAddHttps(urls[0]);
    return;
  }

  if (HTTP_SCHEME_RE.test(token)) {
    const normalized = extractHydraSourceUrls(token)[0] ?? token;
    await handlers.onAddHttps(normalized);
    return;
  }

  if (
    /^(peerdeck:\/\/swarm\/|iroh:|opendepot:\/\/)/i.test(token) ||
    /^[0-9a-f]{64}$/i.test(token)
  ) {
    await handlers.onAddIroh(token);
    return;
  }

  if (/^ed25519:/i.test(token)) {
    const parts = token.split(/\s+/);
    await handlers.onAddDht(parts[0], parts[1]);
    return;
  }

  if (
    DOMAIN_LIKE_RE.test(token) &&
    !token.includes(" ") &&
    !ANY_SCHEME_RE.test(token)
  ) {
    const normalized = extractHydraSourceUrls(`https://${token}`)[0] ?? `https://${token}`;
    await handlers.onAddHttps(normalized);
    return;
  }

  await handlers.onAddIroh(token);
}
