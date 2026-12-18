import { useEffect, useRef, useState } from "react";

export interface GamepadHandlers {
  onLeft?: () => void;
  onRight?: () => void;
  onUp?: () => void;
  onDown?: () => void;
  onConfirm?: () => void;
  onBack?: () => void;
  onPrevTab?: () => void;
  onNextTab?: () => void;
}

export interface GamepadStatus {
  connected: boolean;
  name: string | null;
}

const AXIS_THRESHOLD = 0.55;
const REPEAT_COOLDOWN_MS = 210;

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

export function useGamepad(handlers: GamepadHandlers): GamepadStatus {
  const handlersRef = useRef(handlers);
  handlersRef.current = handlers;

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
    const lastFired: Record<string, number> = {};

    const syncConnection = () => {
      const pads = navigator.getGamepads ? navigator.getGamepads() : [];
      const active = Array.from(pads).find((p): p is Gamepad => p !== null);
      setStatus((prev) => {
        const nextConnected = Boolean(active);
        const nextName = active?.id ?? null;
        if (prev.connected === nextConnected && prev.name === nextName) {
          return prev;
        }
        return { connected: nextConnected, name: nextName };
      });
    };

    const fireOnce = (
      key: string,
      pressed: boolean,
      typing: boolean,
      fn?: () => void
    ) => {
      if (pressed && !prevButtons[key] && !typing) {
        fn?.();
      }
      prevButtons[key] = pressed;
    };

    const fireRepeatable = (
      key: string,
      active: boolean,
      now: number,
      typing: boolean,
      fn?: () => void
    ) => {
      if (!active) {
        prevButtons[key] = false;
        return;
      }
      if (typing) {
        prevButtons[key] = true;
        return;
      }
      const last = lastFired[key] ?? 0;
      if (!prevButtons[key] || now - last >= REPEAT_COOLDOWN_MS) {
        fn?.();
        lastFired[key] = now;
      }
      prevButtons[key] = true;
    };

    const poll = () => {
      if (cancelled) {
        return;
      }
      const pads = navigator.getGamepads ? navigator.getGamepads() : [];
      const pad = Array.from(pads).find((p): p is Gamepad => p !== null);
      if (pad) {
        const now = performance.now();
        const typing = isTypingInTextField();
        const buttons = pad.buttons;
        const axes = pad.axes;
        const h = handlersRef.current;

        const left =
          Boolean(buttons[14]?.pressed) || (axes[0] ?? 0) < -AXIS_THRESHOLD;
        const right =
          Boolean(buttons[15]?.pressed) || (axes[0] ?? 0) > AXIS_THRESHOLD;
        const up =
          Boolean(buttons[12]?.pressed) || (axes[1] ?? 0) < -AXIS_THRESHOLD;
        const down =
          Boolean(buttons[13]?.pressed) || (axes[1] ?? 0) > AXIS_THRESHOLD;

        fireRepeatable("left", left, now, typing, h.onLeft);
        fireRepeatable("right", right, now, typing, h.onRight);
        fireRepeatable("up", up, now, typing, h.onUp);
        fireRepeatable("down", down, now, typing, h.onDown);

        fireOnce("confirm", Boolean(buttons[0]?.pressed), typing, h.onConfirm);
        fireOnce("back", Boolean(buttons[1]?.pressed), typing, h.onBack);
        fireOnce("l1", Boolean(buttons[4]?.pressed), typing, h.onPrevTab);
        fireOnce("r1", Boolean(buttons[5]?.pressed), typing, h.onNextTab);
      }
      rafId = window.requestAnimationFrame(poll);
    };

    window.addEventListener("gamepadconnected", syncConnection);
    window.addEventListener("gamepaddisconnected", syncConnection);
    syncConnection();
    rafId = window.requestAnimationFrame(poll);

    return () => {
      cancelled = true;
      window.removeEventListener("gamepadconnected", syncConnection);
      window.removeEventListener("gamepaddisconnected", syncConnection);
      window.cancelAnimationFrame(rafId);
    };
  }, []);

  return status;
}
