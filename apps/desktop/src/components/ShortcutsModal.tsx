import { useCallback, useEffect, useRef } from "react";
import { Command, Compass, Gamepad2, X } from "lucide-react";
import type { GamepadStatus } from "../hooks/useGamepad";
import type { ControllerGlyphStyle } from "../types/opendepot";
import { resolveControllerGlyphs } from "../utils/controllerGlyphs";
import { triggerGamepadHaptic } from "../utils/haptics";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import { playBackTick } from "../utils/sound";
import type { LocalOverlayHandlers } from "./HomeView";

interface ShortcutsModalProps {
  open: boolean;
  suspended?: boolean;
  lang?: ResolvedUiLanguage;
  gamepadStatus?: GamepadStatus;
  controllerGlyphStyle?: ControllerGlyphStyle;
  swapConfirmCancel?: boolean;
  onRegisterLocalOverlay: (handlers: LocalOverlayHandlers | null) => void;
  onClose: () => void;
}

interface ShortcutRow {
  id: string;
  keys: string[];
  description: string;
}

export function ShortcutsModal({
  open,
  suspended = false,
  lang = "en",
  gamepadStatus,
  controllerGlyphStyle = "auto",
  swapConfirmCancel = false,
  onRegisterLocalOverlay,
  onClose
}: ShortcutsModalProps) {
  const t = createTranslator(lang);
  const bodyRef = useRef<HTMLDivElement | null>(null);

  const dismissModal = useCallback(() => {
    playBackTick();
    triggerGamepadHaptic("nav");
    onClose();
  }, [onClose]);

  const actionsRef = useRef<LocalOverlayHandlers>({
    dismiss: () => {}
  });
  actionsRef.current = {
    dismiss: dismissModal,
    onDown: () => {
      bodyRef.current?.scrollBy({ top: 96, behavior: "smooth" });
    },
    onUp: () => {
      bodyRef.current?.scrollBy({ top: -96, behavior: "smooth" });
    },
    onConfirm: dismissModal
  };

  useEffect(() => {
    if (!open || suspended) {
      return;
    }
    onRegisterLocalOverlay({
      dismiss: () => actionsRef.current.dismiss(),
      onUp: () => actionsRef.current.onUp?.(),
      onDown: () => actionsRef.current.onDown?.(),
      onConfirm: () => actionsRef.current.onConfirm?.()
    });
    return () => {
      onRegisterLocalOverlay(null);
    };
  }, [open, suspended, onRegisterLocalOverlay]);

  useEffect(() => {
    if (!open || suspended) {
      return;
    }
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        actionsRef.current.dismiss();
      } else if (event.key === "ArrowDown") {
        event.preventDefault();
        event.stopPropagation();
        actionsRef.current.onDown?.();
      } else if (event.key === "ArrowUp") {
        event.preventDefault();
        event.stopPropagation();
        actionsRef.current.onUp?.();
      }
    };
    window.addEventListener("keydown", handleKeyDown, true);
    return () => window.removeEventListener("keydown", handleKeyDown, true);
  }, [open, suspended]);

  if (!open) {
    return null;
  }

  const glyphs = resolveControllerGlyphs(
    controllerGlyphStyle,
    gamepadStatus,
    swapConfirmCancel
  );

  const navigationRows: ShortcutRow[] = [
    {
      id: "nav-move",
      keys: [t("shortcuts.nav.move.keys")],
      description: t("shortcuts.nav.move.desc")
    },
    {
      id: "nav-confirm",
      keys: [`Enter / ${glyphs.confirm}`],
      description: t("shortcuts.nav.confirm.desc")
    },
    {
      id: "nav-back",
      keys: [`Esc / ${glyphs.back}`],
      description: t("shortcuts.nav.back.desc")
    },
    {
      id: "nav-tabs",
      keys: [`${glyphs.l1} / ${glyphs.r1}`],
      description: t("shortcuts.nav.tabs.desc")
    },
    {
      id: "nav-hub",
      keys: [t("shortcuts.nav.hub.keys")],
      description: t("shortcuts.nav.hub.desc")
    }
  ];

  const powerRows: ShortcutRow[] = [
    {
      id: "power-palette",
      keys: [t("shortcuts.power.palette.keys")],
      description: t("shortcuts.power.palette.desc")
    },
    {
      id: "power-cc",
      keys: [t("shortcuts.power.controlCenter.keys")],
      description: t("shortcuts.power.controlCenter.desc")
    },
    {
      id: "power-companion",
      keys: [t("shortcuts.power.companion.keys")],
      description: t("shortcuts.power.companion.desc")
    },
    {
      id: "power-keyboard",
      keys: [t("shortcuts.power.keyboard.keys")],
      description: t("shortcuts.power.keyboard.desc")
    },
    {
      id: "power-fullscreen",
      keys: [t("shortcuts.power.fullscreen.keys")],
      description: t("shortcuts.power.fullscreen.desc")
    },
    {
      id: "power-guide",
      keys: [t("shortcuts.power.guide.keys")],
      description: t("shortcuts.power.guide.desc")
    }
  ];

  const mediaRows: ShortcutRow[] = [
    {
      id: "media-lightbox",
      keys: [t("shortcuts.media.lightbox.keys")],
      description: t("shortcuts.media.lightbox.desc")
    },
    {
      id: "media-vk-delete",
      keys: [`${glyphs.secondary} / Backspace`],
      description: t("shortcuts.media.vkDelete.desc")
    },
    {
      id: "media-vk-space",
      keys: [`${glyphs.tertiary} / ${t("shortcuts.spaceKey")}`],
      description: t("shortcuts.media.vkSpace.desc")
    }
  ];

  const renderGroup = (
    title: string,
    icon: React.ReactNode,
    rows: ShortcutRow[]
  ) => (
    <section className="ps-shortcuts-group" aria-label={title}>
      <div className="ps-shortcuts-group-head">
        {icon}
        <h3 className="ps-shortcuts-group-title">{title}</h3>
      </div>
      <div className="ps-shortcuts-table" role="table">
        {rows.map((row) => (
          <div key={row.id} className="ps-shortcuts-row" role="row">
            <span className="ps-shortcuts-desc" role="cell">
              {row.description}
            </span>
            <span className="ps-shortcuts-keys" role="cell">
              {row.keys.map((keyLabel) => (
                <kbd key={keyLabel} className="ps-shortcuts-kbd">
                  {keyLabel}
                </kbd>
              ))}
            </span>
          </div>
        ))}
      </div>
    </section>
  );

  return (
    <div
      className="ps-modal-backdrop ps-shortcuts-backdrop"
      onClick={dismissModal}
      role="presentation"
    >
      <div
        className="ps-shortcuts-modal"
        role="dialog"
        aria-modal="true"
        aria-label={t("shortcuts.title")}
        onClick={(event) => event.stopPropagation()}
      >
        <div className="ps-shortcuts-header">
          <div>
            <h2 className="ps-shortcuts-title">{t("shortcuts.title")}</h2>
            <p className="ps-shortcuts-subtitle">{t("shortcuts.subtitle")}</p>
          </div>
          <button
            type="button"
            className="ps-icon-btn"
            onClick={dismissModal}
            aria-label={t("common.close")}
          >
            <X size={17} />
          </button>
        </div>

        <div ref={bodyRef} className="ps-shortcuts-body">
          <div className="ps-shortcuts-columns">
            <div className="ps-shortcuts-col">
              {renderGroup(
                t("shortcuts.section.navigation"),
                <Compass size={15} strokeWidth={1.8} />,
                navigationRows
              )}
              {renderGroup(
                t("shortcuts.section.media"),
                <Gamepad2 size={15} strokeWidth={1.8} />,
                mediaRows
              )}
            </div>
            <div className="ps-shortcuts-col">
              {renderGroup(
                t("shortcuts.section.power"),
                <Command size={15} strokeWidth={1.8} />,
                powerRows
              )}
            </div>
          </div>
        </div>

        <div className="ps-shortcuts-footer">
          <span className="ps-shortcuts-footer-text">
            {t("shortcuts.footerPrefix")} Esc {t("shortcuts.orWord")} {glyphs.back}
            {t("shortcuts.footerSuffix")}
          </span>
          <button
            type="button"
            className="ps-btn ps-btn-primary ps-btn-sm"
            onClick={dismissModal}
          >
            {t("common.close")}
          </button>
        </div>
      </div>
    </div>
  );
}
