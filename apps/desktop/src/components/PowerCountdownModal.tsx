import { useCallback, useEffect, useRef, useState } from "react";
import { Moon, Power, X } from "lucide-react";
import type { PowerActionCountdownEvent } from "../types/opendepot";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import type { LocalOverlayHandlers } from "./HomeView";

interface PowerCountdownModalProps {
  countdown: PowerActionCountdownEvent | null;
  lang?: ResolvedUiLanguage;
  onRegisterLocalOverlay?: (handlers: LocalOverlayHandlers | null) => void;
  onCancel: () => Promise<void>;
}

export function PowerCountdownModal({
  countdown,
  lang = "en",
  onRegisterLocalOverlay,
  onCancel
}: PowerCountdownModalProps) {
  const t = createTranslator(lang);
  const [cancelling, setCancelling] = useState(false);
  const cancelBtnRef = useRef<HTMLButtonElement | null>(null);
  const active = countdown !== null && countdown.remaining_secs > 0;

  const handleCancel = useCallback(async () => {
    if (cancelling) {
      return;
    }
    setCancelling(true);
    try {
      await onCancel();
    } finally {
      setCancelling(false);
    }
  }, [cancelling, onCancel]);

  const cancelRef = useRef<() => void>(() => {});
  cancelRef.current = () => {
    handleCancel().catch(() => {});
  };

  useEffect(() => {
    if (!active) {
      return;
    }
    window.setTimeout(() => {
      cancelBtnRef.current?.focus();
    }, 20);

    onRegisterLocalOverlay?.({
      dismiss: () => cancelRef.current(),
      onConfirm: () => cancelRef.current()
    });

    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape" || event.key === "Enter") {
        event.preventDefault();
        event.stopPropagation();
        cancelRef.current();
      }
    };

    window.addEventListener("keydown", handleKeyDown, true);
    return () => {
      window.removeEventListener("keydown", handleKeyDown, true);
      onRegisterLocalOverlay?.(null);
    };
  }, [active, onRegisterLocalOverlay]);

  if (!active || !countdown) {
    return null;
  }

  const isShutdown = countdown.action === "shutdown";
  const Icon = isShutdown ? Power : Moon;
  const heading = isShutdown
    ? t("power.countdownTitleShutdown")
    : t("power.countdownTitleSleep");
  const description = isShutdown
    ? `${t("power.countdownShutdownDesc")} ${countdown.remaining_secs}${t("power.secondsShort")}`
    : `${t("power.countdownSleepDesc")} ${countdown.remaining_secs}${t("power.secondsShort")}`;

  return (
    <div className="ps-modal-backdrop ps-power-backdrop">
      <div
        className="ps-modal ps-power-countdown-modal"
        onClick={(event) => event.stopPropagation()}
        role="alertdialog"
        aria-modal="true"
        aria-label={heading}
      >
        <div className="ps-power-countdown-body">
          <div className="ps-power-countdown-icon" aria-hidden="true">
            <Icon size={28} strokeWidth={1.6} />
          </div>

          <h2 className="ps-power-countdown-title">{heading}</h2>

          <div className="ps-power-countdown-seconds">
            {countdown.remaining_secs}
            {t("power.secondsShort")}
          </div>

          <p className="ps-power-countdown-desc">{description}</p>

          <button
            ref={cancelBtnRef}
            type="button"
            className="ps-cta-primary ps-power-cancel-btn"
            disabled={cancelling}
            onClick={() => {
              handleCancel().catch(() => {});
            }}
          >
            <X size={18} strokeWidth={2.2} />
            <span>{t("power.cancelAction")}</span>
          </button>
        </div>
      </div>
    </div>
  );
}
