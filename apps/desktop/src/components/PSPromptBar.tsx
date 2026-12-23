import type { GamepadStatus } from "../hooks/useGamepad";
import type { NavSection } from "../types/opendepot";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import type { HomeFocusZone } from "./HomeView";

type PromptDevice = "playstation" | "xbox" | "keyboard";

interface PromptHint {
  key: string;
  glyph: string;
  label: string;
}

interface PSPromptBarProps {
  gamepadStatus: GamepadStatus;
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

const PLAYSTATION_PATTERN = /dualsense|dualshock|054c|sony|playstation/i;

function detectPromptDevice(status: GamepadStatus): PromptDevice {
  if (!status.connected) {
    return "keyboard";
  }
  if (PLAYSTATION_PATTERN.test(status.name ?? "")) {
    return "playstation";
  }
  return "xbox";
}

function getGlyphs(device: PromptDevice): {
  confirm: string;
  back: string;
  menu: string;
  down: string;
} {
  if (device === "playstation") {
    return {
      confirm: "X",
      back: "O",
      menu: "Options",
      down: "Down"
    };
  }
  if (device === "xbox") {
    return {
      confirm: "A",
      back: "B",
      menu: "Menu",
      down: "Down"
    };
  }
  return {
    confirm: "Enter",
    back: "Esc",
    menu: "Tab",
    down: "Down"
  };
}

export function PSPromptBar({
  gamepadStatus,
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
  const device = detectPromptDevice(gamepadStatus);
  const glyphs = getGlyphs(device);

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
            className={`ps-prompt-glyph ${device === "keyboard" ? "key" : "pad"}`}
          >
            {hint.glyph}
          </span>
          <span className="ps-prompt-label">{hint.label}</span>
        </span>
      ))}
    </div>
  );
}
