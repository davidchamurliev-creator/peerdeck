import { useEffect } from "react";
import { Award, X } from "lucide-react";
import type { TrophyView } from "../types/opendepot";
import { formatTrophyRarity } from "../utils/format";
import { triggerGamepadHaptic } from "../utils/haptics";
import { SafeImage } from "./SafeImage";

export interface TrophyNotification {
  id: number;
  gameTitle: string;
  trophy: TrophyView;
}

interface TrophyToastProps {
  notification: TrophyNotification | null;
  onDismiss: () => void;
}

export function TrophyToast({ notification, onDismiss }: TrophyToastProps) {
  useEffect(() => {
    if (!notification) {
      return;
    }
    triggerGamepadHaptic(
      notification.trophy.tier === "platinum" ? "platinum" : "trophy"
    );
  }, [notification?.id]);

  if (!notification) {
    return null;
  }

  const { gameTitle, trophy } = notification;
  const tierLabel =
    trophy.tier.charAt(0).toUpperCase() + trophy.tier.slice(1) + " Trophy";
  const rarityLabel = formatTrophyRarity(trophy.rarity_percent);

  return (
    <div className="ps-trophy-toast" role="status" aria-live="polite">
      <SafeImage
        src={trophy.icon_url}
        alt={trophy.title}
        className="ps-trophy-icon-img ps-trophy-icon-toast"
        fallback={
          <div className={`ps-trophy-medal ps-trophy-${trophy.tier}`}>
            <Award size={22} />
          </div>
        }
      />
      <div style={{ flex: 1, minWidth: 0 }}>
        <div
          style={{
            fontSize: 11.5,
            fontWeight: 500,
            color: "var(--ps-text-secondary)",
            marginBottom: 2,
            display: "flex",
            alignItems: "center",
            gap: 8,
            flexWrap: "wrap"
          }}
        >
          <span>{tierLabel}</span>
          {rarityLabel && (
            <span style={{ color: "var(--ps-text-muted)", fontWeight: 400 }}>
              {rarityLabel}
            </span>
          )}
        </div>
        <div
          style={{
            fontSize: 15,
            fontWeight: 500,
            color: "#ffffff",
            overflow: "hidden",
            textOverflow: "ellipsis",
            whiteSpace: "nowrap"
          }}
        >
          {trophy.title}
        </div>
        <div style={{ fontSize: 12, color: "var(--ps-text-muted)", marginTop: 2 }}>
          {gameTitle}
        </div>
      </div>
      <button
        type="button"
        className="ps-icon-btn"
        style={{ width: 28, height: 28 }}
        onClick={onDismiss}
        aria-label="Dismiss trophy notification"
      >
        <X size={14} />
      </button>
    </div>
  );
}
