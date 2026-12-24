import { useMemo, useState } from "react";
import { Check, Copy } from "lucide-react";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import { renderQrSvgData } from "../utils/qrSvg";
import { playConfirmChime } from "../utils/sound";

interface QrCodeCardProps {
  value: string;
  caption?: string;
  lang?: ResolvedUiLanguage;
}

export function buildPeerdeckConnectUri(rawCode: string): string {
  const trimmed = rawCode.trim();
  if (!trimmed) {
    return "";
  }
  if (/^peerdeck:\/\/connect\//i.test(trimmed)) {
    return trimmed;
  }
  const stripped = trimmed
    .replace(/^(peerdeck|opendepot):\/\/(connect\/|peer\/)?/i, "")
    .replace(/^iroh:/i, "")
    .trim();
  return stripped ? `peerdeck://connect/${stripped}` : trimmed;
}

export function QrCodeCard({
  value,
  caption,
  lang = "en"
}: QrCodeCardProps) {
  const t = createTranslator(lang);
  const [copied, setCopied] = useState(false);

  const qr = useMemo(() => renderQrSvgData(value), [value]);

  if (!qr || !value) {
    return null;
  }

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(value);
      playConfirmChime();
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1800);
    } catch {
      setCopied(false);
    }
  };

  return (
    <div className="ps-qr-card" role="region" aria-label={caption ?? t("qr.scanToConnect")}>
      <div className="ps-qr-surface">
        <svg
          className="ps-qr-svg"
          viewBox={`0 0 ${qr.size} ${qr.size}`}
          shapeRendering="crispEdges"
          role="img"
          aria-label={value}
        >
          <rect width={qr.size} height={qr.size} fill="#ffffff" />
          <path d={qr.path} fill="#0a0b0e" />
        </svg>
      </div>
      <div className="ps-qr-meta">
        <div className="ps-qr-caption">{caption ?? t("qr.scanToConnect")}</div>
        <div className="ps-qr-uri ps-mono" title={value}>
          {value}
        </div>
        <div>
          <button
            type="button"
            className="ps-btn ps-btn-sm"
            onClick={() => {
              handleCopy().catch(() => {});
            }}
          >
            {copied ? <Check size={13} /> : <Copy size={13} />}
            <span>{copied ? t("common.copied") : t("qr.copyLink")}</span>
          </button>
        </div>
      </div>
    </div>
  );
}
