import {
  AlertTriangle,
  Clock,
  ShieldAlert,
  ShieldCheck,
  ShieldOff
} from "lucide-react";
import type { TrustStatus } from "../types/opendepot";

interface TrustBadgeProps {
  status: TrustStatus;
  compact?: boolean;
}

const TRUST_META: Record<
  TrustStatus,
  {
    label: string;
    shortLabel: string;
    tone: "verified" | "caution" | "danger";
  }
> = {
  verified: {
    label: "Verified Quorum",
    shortLabel: "Verified",
    tone: "verified"
  },
  insufficient_quorum: {
    label: "Insufficient Quorum",
    shortLabel: "Low Quorum",
    tone: "caution"
  },
  revoked: {
    label: "Revoked Release",
    shortLabel: "Revoked",
    tone: "danger"
  },
  expired: {
    label: "Manifest Expired",
    shortLabel: "Expired",
    tone: "caution"
  },
  invalid_signature: {
    label: "Invalid Signature",
    shortLabel: "Bad Signature",
    tone: "danger"
  },
  rollback_detected: {
    label: "Rollback Detected",
    shortLabel: "Rollback",
    tone: "danger"
  }
};

export function TrustBadge({ status, compact = false }: TrustBadgeProps) {
  const meta = TRUST_META[status];
  const className = `trust-badge trust-${meta.tone}`;

  return (
    <span className={className}>
      {status === "verified" && <ShieldCheck size={13} />}
      {status === "insufficient_quorum" && <AlertTriangle size={13} />}
      {status === "expired" && <Clock size={13} />}
      {status === "revoked" && <ShieldOff size={13} />}
      {(status === "invalid_signature" || status === "rollback_detected") && (
        <ShieldAlert size={13} />
      )}
      <span>{compact ? meta.shortLabel : meta.label}</span>
    </span>
  );
}
