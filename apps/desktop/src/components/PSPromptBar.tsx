import type { GamepadStatus } from "../hooks/useGamepad";
import type { ControllerGlyphStyle, NavSection } from "../types/opendepot";
import { resolveControllerGlyphs } from "../utils/controllerGlyphs";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import type { HomeFocusZone } from "./HomeView";

interface PromptHint {
  key: string;
  glyph: string;
  label: string;
}

interface PSPromptBarProps {
  gamepadStatus: GamepadStatus;
  controllerGlyphStyle?: ControllerGlyphStyle;
  swapConfirmCancel?: boolean;
  section: NavSection;
  focusZone: HomeFocusZone;
  activeTileKind: "store" | "welcome" | "game" | "library" | null;
  hubExpanded: boolean;
  anyOverlayOpen: boolean;
  controlCenterOpen: boolean;
  searchOpen: boolean;
  hidden?: boolean;
  lang?: ResolvedUiLanguage;
}

export function PSPromptBar({
  gamepadStatus,
  controllerGlyphStyle = "auto",
  swapConfirmCancel = false,
  section,
  focusZone,
  activeTileKind,
  hubExpanded,
  anyOverlayOpen,
  controlCenterOpen,
  searchOpen,
  hidden = false,
  lang = "en"
}: PSPromptBarProps) {
  if (hidden) {
    return null;
  }
  const t = createTranslator(lang);
  const useKeyboard =
    (controllerGlyphStyle === "auto" || !controllerGlyphStyle) &&
    !gamepadStatus.connected;

  const padGlyphs = resolveControllerGlyphs(
    controllerGlyphStyle,
    gamepadStatus,
    swapConfirmCancel
  );

  const glyphs = useKeyboard
    ? {
        confirm: "Enter",
        back: "Esc",
        menu: "Tab",
        down: "↓"
      }
    : {
        confirm: padGlyphs.confirm,
        back: padGlyphs.back,
        menu: padGlyphs.menu,
        down: padGlyphs.down
      };

  const hints: PromptHint[] = [];

  if (controlCenterOpen) {
    hints.push(
      { key: "confirm", glyph: glyphs.confirm, label: t("prompt.select") },
      { key: "back", glyph: glyphs.back, label: t("prompt.close") }
    );
  } else if (anyOverlayOpen) {
    hints.push(
      { key: "confirm", glyph: glyphs.confirm, label: t("prompt.select") },
      { key: "back", glyph: glyphs.back, label: t("prompt.back") }
    );
  } else if (searchOpen) {
    hints.push(
      { key: "confirm", glyph: glyphs.confirm, label: t("prompt.apply") },
      { key: "back", glyph: glyphs.back, label: t("prompt.close") }
    );
  } else if (section === "host") {
    hints.push(
      { key: "back", glyph: glyphs.back, label: t("nav.games") },
      { key: "menu", glyph: glyphs.menu, label: t("nav.controlCenter") }
    );
  } else if (hubExpanded) {
    hints.push(
      { key: "confirm", glyph: glyphs.confirm, label: t("prompt.select") },
      { key: "back", glyph: glyphs.back, label: t("prompt.back") }
    );
  } else if (focusZone === "topbar") {
    hints.push(
      { key: "confirm", glyph: glyphs.confirm, label: t("prompt.select") },
      { key: "back", glyph: glyphs.back, label: t("prompt.back") }
    );
  } else if (focusZone === "welcome") {
    hints.push(
      { key: "confirm", glyph: glyphs.confirm, label: t("prompt.open") },
      { key: "back", glyph: glyphs.back, label: t("prompt.back") },
      { key: "menu", glyph: glyphs.menu, label: t("nav.controlCenter") }
    );
  } else if (focusZone === "actions") {
    hints.push({ key: "confirm", glyph: glyphs.confirm, label: t("prompt.select") });
    if (activeTileKind === "game") {
      hints.push({ key: "down", glyph: glyphs.down, label: t("prompt.gameHub") });
    }
    hints.push({ key: "back", glyph: glyphs.back, label: t("prompt.back") });
  } else {
    hints.push({ key: "confirm", glyph: glyphs.confirm, label: t("prompt.select") });
    if (activeTileKind === "welcome") {
      hints.push({ key: "down", glyph: glyphs.down, label: t("prompt.widgets") });
    } else if (activeTileKind) {
      hints.push({ key: "down", glyph: glyphs.down, label: t("prompt.actions") });
    }
    hints.push({ key: "menu", glyph: glyphs.menu, label: t("nav.controlCenter") });
  }

  return (
    <div className="ps-prompt-bar" aria-hidden="true">
      {hints.map((hint) => (
        <span key={hint.key} className="ps-prompt-item">
          <span
            className={`ps-prompt-glyph ${useKeyboard ? "key" : "pad"}`}
          >
            {hint.glyph}
          </span>
          <span className="ps-prompt-label">{hint.label}</span>
        </span>
      ))}
    </div>
  );
}
