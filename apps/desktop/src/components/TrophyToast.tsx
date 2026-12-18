import { Award, X } from "lucide-react";
import type { TrophyView } from "../types/opendepot";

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
  if (!notification) {
    return null;
  }

  const { gameTitle, trophy } = notification;
  const tierLabel =
    trophy.tier.charAt(0).toUpperCase() + trophy.tier.slice(1) + " Trophy";

  return (
    <div className="ps-trophy-toast" role="status" aria-live="polite">
      <div className={`ps-trophy-medal ps-trophy-${trophy.tier}`}>
        <Award size={24} />
      </div>
      <div style={{ flex: 1, minWidth: 0 }}>
        <div
          style={{
            fontSize: 11,
            fontWeight: 700,
            letterSpacing: "0.08em",
            textTransform: "uppercase",
            color: "#38bdf8",
            marginBottom: 2
          }}
        >
          {tierLabel} Unlocked
        </div>
        <div
          style={{
            fontSize: 15,
            fontWeight: 800,
            color: "#ffffff",
            overflow: "hidden",
            textOverflow: "ellipsis",
            whiteSpace: "nowrap"
          }}
        >
          {trophy.title}
        </div>
        <div style={{ fontSize: 12, color: "#94a3b8", marginTop: 2 }}>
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
