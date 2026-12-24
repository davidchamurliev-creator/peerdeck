import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { isTauriRuntime } from "../api/client";
import {
  clampGamepadDeadzone,
  DEFAULT_GAMEPAD_DEADZONE
} from "../utils/controllerGlyphs";

export type GamepadAction =
  | "left"
  | "right"
  | "up"
  | "down"
  | "confirm"
  | "back"
  | "secondary"
  | "tertiary"
  | "prev_tab"
  | "next_tab";

export interface GamepadHandlers {
  onLeft?: () => void;
  onRight?: () => void;
  onUp?: () => void;
  onDown?: () => void;
  onConfirm?: () => void;
  onBack?: () => void;
  onSecondary?: () => void;
  onTertiary?: () => void;
  onPrevTab?: () => void;
  onNextTab?: () => void;
}

export interface GamepadOptions {
  deadzone?: number;
  swapConfirmCancel?: boolean;
}

export interface GamepadStatus {
  connected: boolean;
  name: string | null;
}

interface NativeGamepadEventPayload {
  action: GamepadAction;
}

const REPEAT_COOLDOWN_MS = 210;
const DEDUP_WINDOW_MS = 130;
const SONY_PATTERN = /054c|dualsense|dualshock|wireless controller/i;

function isTypingInTextField(): boolean {
  if (typeof document === "undefined") {
    return false;
  }
  const active = document.activeElement;
  if (!active) {
    return false;
  }
  if (
    active instanceof HTMLInputElement ||
    active instanceof HTMLTextAreaElement ||
    active instanceof HTMLSelectElement
  ) {
    return true;
  }
  return active instanceof HTMLElement && active.isContentEditable;
}

function blurActiveElement(): void {
  if (typeof document === "undefined") {
    return;
  }
  const active = document.activeElement;
  if (active instanceof HTMLElement) {
    active.blur();
  }
}

function decodeHatSwitch(hat: number | undefined): {
  up: boolean;
  right: boolean;
  down: boolean;
  left: boolean;
} {
  if (
    typeof hat !== "number" ||
    !Number.isFinite(hat) ||
    hat >= 1.2 ||
    hat < -1.1 ||
    Math.abs(hat) < 0.05
  ) {
    return { up: false, right: false, down: false, left: false };
  }
  const up = hat <= -0.6 || hat >= 0.88;
  const right = hat >= -0.82 && hat <= -0.06;
  const down = (hat >= -0.22 && hat <= -0.06) || (hat >= 0.06 && hat <= 0.54);
  const left = hat >= 0.32 && hat <= 1.1;
  return { up, right, down, left };
}

function hasLivePadActivity(pad: Gamepad, deadzone: number): boolean {
  for (let i = 0; i < pad.buttons.length; i += 1) {
    if (pad.buttons[i]?.pressed) {
      return true;
    }
  }
  if (Math.abs(pad.axes[0] ?? 0) > deadzone) {
    return true;
  }
  if (Math.abs(pad.axes[1] ?? 0) > deadzone) {
    return true;
  }
  if (pad.mapping !== "standard" && pad.axes.length > 9) {
    const hat = decodeHatSwitch(pad.axes[9]);
    if (hat.up || hat.right || hat.down || hat.left) {
      return true;
    }
  }
  return false;
}

function selectActiveWebPad(deadzone: number): Gamepad | null {
  if (typeof navigator === "undefined" || typeof navigator.getGamepads !== "function") {
    return null;
  }
  const rawPads = navigator.getGamepads();
  const validPads: Gamepad[] = [];
  for (let i = 0; i < rawPads.length; i += 1) {
    const pad = rawPads[i];
    if (pad !== null && pad.connected && pad.buttons.length >= 4) {
      validPads.push(pad);
    }
  }
  if (validPads.length === 0) {
    return null;
  }
  const activePad = validPads.find((pad) => hasLivePadActivity(pad, deadzone));
  if (activePad) {
    return activePad;
  }
  const standardPad = validPads.find((pad) => pad.mapping === "standard");
  return standardPad ?? validPads[0];
}

export function useGamepad(
  handlers: GamepadHandlers,
  options?: GamepadOptions
): GamepadStatus {
  const handlersRef = useRef(handlers);
  handlersRef.current = handlers;

  const optionsRef = useRef<{ deadzone: number; swapConfirmCancel: boolean }>({
    deadzone: DEFAULT_GAMEPAD_DEADZONE,
    swapConfirmCancel: false
  });
  optionsRef.current = {
    deadzone: clampGamepadDeadzone(options?.deadzone),
    swapConfirmCancel: Boolean(options?.swapConfirmCancel)
  };

  const [status, setStatus] = useState<GamepadStatus>({
    connected: false,
    name: null
  });

  useEffect(() => {
    if (typeof window === "undefined" || typeof navigator === "undefined") {
      return;
    }

    let rafId = 0;
    let cancelled = false;
    const prevButtons: Record<string, boolean> = {};
    const lastRepeatFired: Record<string, number> = {};
    const lastActionFiredAt: Partial<Record<GamepadAction, number>> = {};

    let webStatus: GamepadStatus = { connected: false, name: null };
    let nativeStatus: GamepadStatus = { connected: false, name: null };
    const unlisteners: UnlistenFn[] = [];

    const commitMergedStatus = () => {
      const merged = nativeStatus.connected ? nativeStatus : webStatus;
      setStatus((prev) => {
        if (prev.connected === merged.connected && prev.name === merged.name) {
          return prev;
        }
        return { connected: merged.connected, name: merged.name };
      });
    };

    const syncWebStatus = (pad: Gamepad | null) => {
      const nextConnected = Boolean(pad);
      const nextName = pad?.id ?? null;
      if (webStatus.connected !== nextConnected || webStatus.name !== nextName) {
        webStatus = { connected: nextConnected, name: nextName };
        commitMergedStatus();
      }
    };

    const dispatchAction = (action: GamepadAction) => {
      const typing = isTypingInTextField();
      if (typing && action !== "back") {
        return;
      }
      const now = performance.now();
      const prevTime = lastActionFiredAt[action] ?? 0;
      if (now - prevTime < DEDUP_WINDOW_MS) {
        return;
      }
      lastActionFiredAt[action] = now;

      if (typing && action === "back") {
        blurActiveElement();
      }

      const h = handlersRef.current;
      switch (action) {
        case "left":
          h.onLeft?.();
          break;
        case "right":
          h.onRight?.();
          break;
        case "up":
          h.onUp?.();
          break;
        case "down":
          h.onDown?.();
          break;
        case "confirm":
          h.onConfirm?.();
          break;
        case "back":
          h.onBack?.();
          break;
        case "secondary":
          h.onSecondary?.();
          break;
        case "tertiary":
          h.onTertiary?.();
          break;
        case "prev_tab":
          h.onPrevTab?.();
          break;
        case "next_tab":
          h.onNextTab?.();
          break;
      }
    };

    const fireOnce = (
      key: string,
      action: GamepadAction,
      pressed: boolean
    ) => {
      if (pressed && !prevButtons[key]) {
        dispatchAction(action);
      }
      prevButtons[key] = pressed;
    };

    const fireRepeatable = (
      key: string,
      action: GamepadAction,
      active: boolean,
      now: number
    ) => {
      if (!active) {
        prevButtons[key] = false;
        return;
      }
      const last = lastRepeatFired[key] ?? 0;
      if (!prevButtons[key] || now - last >= REPEAT_COOLDOWN_MS) {
        dispatchAction(action);
        lastRepeatFired[key] = now;
      }
      prevButtons[key] = true;
    };

    const handleConnectionEvent = () => {
      syncWebStatus(selectActiveWebPad(optionsRef.current.deadzone));
    };

    const poll = () => {
      if (cancelled) {
        return;
      }
      const deadzone = optionsRef.current.deadzone;
      const swapConfirmCancel = optionsRef.current.swapConfirmCancel;
      const pad = selectActiveWebPad(deadzone);
      syncWebStatus(pad);

      if (pad) {
        const now = performance.now();
        const buttons = pad.buttons;
        const axes = pad.axes;
        const isStandard = pad.mapping === "standard";
        const isSonyNonStandard = !isStandard && SONY_PATTERN.test(pad.id);
        const hat =
          !isStandard && axes.length > 9
            ? decodeHatSwitch(axes[9])
            : { up: false, right: false, down: false, left: false };

        const left =
          Boolean(buttons[14]?.pressed) ||
          (axes[0] ?? 0) < -deadzone ||
          hat.left;
        const right =
          Boolean(buttons[15]?.pressed) ||
          (axes[0] ?? 0) > deadzone ||
          hat.right;
        const up =
          Boolean(buttons[12]?.pressed) ||
          (axes[1] ?? 0) < -deadzone ||
          hat.up;
        const down =
          Boolean(buttons[13]?.pressed) ||
          (axes[1] ?? 0) > deadzone ||
          hat.down;

        fireRepeatable("left", "left", left, now);
        fireRepeatable("right", "right", right, now);
        fireRepeatable("up", "up", up, now);
        fireRepeatable("down", "down", down, now);

        const rawConfirmPressed = isSonyNonStandard
          ? Boolean(buttons[1]?.pressed)
          : Boolean(buttons[0]?.pressed);
        const rawBackPressed = isSonyNonStandard
          ? Boolean(buttons[2]?.pressed)
          : Boolean(buttons[1]?.pressed);
        const confirmPressed = swapConfirmCancel
          ? rawBackPressed
          : rawConfirmPressed;
        const backPressed = swapConfirmCancel
          ? rawConfirmPressed
          : rawBackPressed;
        const secondaryPressed = isSonyNonStandard
          ? Boolean(buttons[0]?.pressed)
          : Boolean(buttons[2]?.pressed);
        const tertiaryPressed = Boolean(buttons[3]?.pressed);
        const l1Pressed = Boolean(buttons[4]?.pressed);
        const r1Pressed = Boolean(buttons[5]?.pressed);

        fireOnce("confirm", "confirm", confirmPressed);
        fireOnce("back", "back", backPressed);
        fireRepeatable("secondary", "secondary", secondaryPressed, now);
        fireOnce("tertiary", "tertiary", tertiaryPressed);
        fireOnce("l1", "prev_tab", l1Pressed);
        fireOnce("r1", "next_tab", r1Pressed);
      }
      rafId = window.requestAnimationFrame(poll);
    };

    if (isTauriRuntime()) {
      invoke<GamepadStatus>("get_gamepad_status")
        .then((initial) => {
          if (!cancelled && initial) {
            nativeStatus = {
              connected: Boolean(initial.connected),
              name: initial.name ?? null
            };
            commitMergedStatus();
          }
        })
        .catch(() => {});

      const bindNative = async () => {
        const unsubStatus = await listen<GamepadStatus>(
          "gamepad-status",
          (event) => {
            if (cancelled || !event.payload) {
              return;
            }
            nativeStatus = {
              connected: Boolean(event.payload.connected),
              name: event.payload.name ?? null
            };
            commitMergedStatus();
          }
        );
        if (cancelled) {
          unsubStatus();
        } else {
          unlisteners.push(unsubStatus);
        }

        const unsubEvent = await listen<NativeGamepadEventPayload>(
          "gamepad-event",
          (event) => {
            if (cancelled || !event.payload?.action) {
              return;
            }
            dispatchAction(event.payload.action);
          }
        );
        if (cancelled) {
          unsubEvent();
        } else {
          unlisteners.push(unsubEvent);
        }
      };

      bindNative().catch(() => {});
    }

    window.addEventListener("gamepadconnected", handleConnectionEvent);
    window.addEventListener("gamepaddisconnected", handleConnectionEvent);
    handleConnectionEvent();
    rafId = window.requestAnimationFrame(poll);

    return () => {
      cancelled = true;
      window.removeEventListener("gamepadconnected", handleConnectionEvent);
      window.removeEventListener("gamepaddisconnected", handleConnectionEvent);
      window.cancelAnimationFrame(rafId);
      for (const unlisten of unlisteners) {
        unlisten();
      }
    };
  }, []);

  return status;
}
