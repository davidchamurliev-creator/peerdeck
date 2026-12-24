export type HapticPreset = "nav" | "confirm" | "trophy" | "platinum";

interface DualRumbleParams {
  startDelay: number;
  duration: number;
  weakMagnitude: number;
  strongMagnitude: number;
}

interface GamepadHapticActuatorLike {
  playEffect?: (type: string, params: DualRumbleParams) => Promise<string> | void;
}

interface GamepadWithHaptics {
  connected: boolean;
  vibrationActuator?: GamepadHapticActuatorLike | null;
}

const STORAGE_KEY = "peerdeck_haptics_enabled";

let cachedEnabled: boolean | null = null;

export function isHapticsEnabled(): boolean {
  if (cachedEnabled !== null) {
    return cachedEnabled;
  }
  if (typeof window === "undefined") {
    return true;
  }
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (raw === null) {
      cachedEnabled = true;
      return true;
    }
    cachedEnabled = raw !== "false";
    return cachedEnabled;
  } catch {
    return true;
  }
}

export function setHapticsEnabled(enabled: boolean): void {
  cachedEnabled = enabled;
  if (typeof window === "undefined") {
    return;
  }
  try {
    window.localStorage.setItem(STORAGE_KEY, enabled ? "true" : "false");
  } catch {
    void 0;
  }
}

function pulseAllGamepads(
  duration: number,
  weakMagnitude: number,
  strongMagnitude: number
): void {
  if (typeof navigator === "undefined" || typeof navigator.getGamepads !== "function") {
    return;
  }
  try {
    const pads = navigator.getGamepads();
    for (let i = 0; i < pads.length; i += 1) {
      const gp = pads[i] as GamepadWithHaptics | null;
      if (!gp || !gp.connected) {
        continue;
      }
      const actuator = gp.vibrationActuator;
      if (!actuator || typeof actuator.playEffect !== "function") {
        continue;
      }
      const result = actuator.playEffect("dual-rumble", {
        startDelay: 0,
        duration,
        weakMagnitude,
        strongMagnitude
      });
      if (result && typeof (result as Promise<string>).catch === "function") {
        (result as Promise<string>).catch(() => {});
      }
    }
  } catch {
    void 0;
  }
}

function schedulePulse(
  delayMs: number,
  duration: number,
  weakMagnitude: number,
  strongMagnitude: number
): void {
  if (delayMs <= 0) {
    pulseAllGamepads(duration, weakMagnitude, strongMagnitude);
    return;
  }
  if (typeof window === "undefined") {
    return;
  }
  window.setTimeout(() => {
    if (isHapticsEnabled()) {
      pulseAllGamepads(duration, weakMagnitude, strongMagnitude);
    }
  }, delayMs);
}

export function triggerGamepadHaptic(preset: HapticPreset): void {
  if (!isHapticsEnabled()) {
    return;
  }
  switch (preset) {
    case "nav":
      schedulePulse(0, 25, 0.14, 0.04);
      break;
    case "confirm":
      schedulePulse(0, 55, 0.35, 0.18);
      break;
    case "trophy":
      schedulePulse(0, 75, 0.42, 0.24);
      schedulePulse(115, 130, 0.68, 0.48);
      break;
    case "platinum":
      schedulePulse(0, 85, 0.5, 0.32);
      schedulePulse(125, 115, 0.72, 0.55);
      schedulePulse(280, 210, 0.92, 0.78);
      break;
  }
}
