import type { GamepadStatus } from "../hooks/useGamepad";
import type { ControllerGlyphStyle } from "../types/opendepot";

export type ResolvedControllerFamily = "playstation" | "xbox" | "nintendo";

export interface ControllerGlyphSet {
  family: ResolvedControllerFamily;
  south: string;
  east: string;
  west: string;
  north: string;
  confirm: string;
  back: string;
  secondary: string;
  tertiary: string;
  l1: string;
  r1: string;
  l2: string;
  r2: string;
  share: string;
  menu: string;
  l3: string;
  r3: string;
  down: string;
}

export const DEFAULT_GAMEPAD_DEADZONE = 0.24;
export const MIN_GAMEPAD_DEADZONE = 0.1;
export const MAX_GAMEPAD_DEADZONE = 0.5;

const PLAYSTATION_PATTERN = /dualsense|dualshock|054c|sony|playstation|ps5|ps4/i;
const NINTENDO_PATTERN = /nintendo|switch|pro controller|joy-con|joycon|057e/i;
const XBOX_PATTERN = /xbox|xinput|045e|microsoft|360|one controller|series/i;

export function clampGamepadDeadzone(value: number | undefined | null): number {
  if (typeof value !== "number" || !Number.isFinite(value)) {
    return DEFAULT_GAMEPAD_DEADZONE;
  }
  const clamped = Math.min(
    MAX_GAMEPAD_DEADZONE,
    Math.max(MIN_GAMEPAD_DEADZONE, value)
  );
  return Math.round(clamped * 100) / 100;
}

export function detectControllerFamily(
  name: string | null | undefined
): ResolvedControllerFamily {
  const raw = (name ?? "").trim();
  if (!raw) {
    return "playstation";
  }
  if (PLAYSTATION_PATTERN.test(raw)) {
    return "playstation";
  }
  if (NINTENDO_PATTERN.test(raw)) {
    return "nintendo";
  }
  if (XBOX_PATTERN.test(raw)) {
    return "xbox";
  }
  return "playstation";
}

export function resolveControllerFamily(
  style?: ControllerGlyphStyle | null,
  gamepadStatus?: GamepadStatus | null
): ResolvedControllerFamily {
  if (style === "playstation" || style === "xbox" || style === "nintendo") {
    return style;
  }
  if (!gamepadStatus?.connected) {
    return "playstation";
  }
  return detectControllerFamily(gamepadStatus.name);
}

export function resolveControllerGlyphs(
  style?: ControllerGlyphStyle | null,
  gamepadStatus?: GamepadStatus | null,
  swapConfirmCancel = false
): ControllerGlyphSet {
  const family = resolveControllerFamily(style, gamepadStatus);

  if (family === "xbox") {
    return {
      family,
      south: "A",
      east: "B",
      west: "X",
      north: "Y",
      confirm: swapConfirmCancel ? "B" : "A",
      back: swapConfirmCancel ? "A" : "B",
      secondary: "X",
      tertiary: "Y",
      l1: "LB",
      r1: "RB",
      l2: "LT",
      r2: "RT",
      share: "View",
      menu: "Menu",
      l3: "LS",
      r3: "RS",
      down: "↓"
    };
  }

  if (family === "nintendo") {
    return {
      family,
      south: "B",
      east: "A",
      west: "Y",
      north: "X",
      confirm: swapConfirmCancel ? "A" : "B",
      back: swapConfirmCancel ? "B" : "A",
      secondary: "Y",
      tertiary: "X",
      l1: "L",
      r1: "R",
      l2: "ZL",
      r2: "ZR",
      share: "-",
      menu: "+",
      l3: "L3",
      r3: "R3",
      down: "↓"
    };
  }

  return {
    family: "playstation",
    south: "✕",
    east: "○",
    west: "□",
    north: "△",
    confirm: swapConfirmCancel ? "○" : "✕",
    back: swapConfirmCancel ? "✕" : "○",
    secondary: "□",
    tertiary: "△",
    l1: "L1",
    r1: "R1",
    l2: "L2",
    r2: "R2",
    share: "Share",
    menu: "Options",
    l3: "L3",
    r3: "R3",
    down: "↓"
  };
}
