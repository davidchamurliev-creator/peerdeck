import { useEffect, useRef, useState } from "react";
import type { ControllerGlyphSet } from "../utils/controllerGlyphs";
import { clampGamepadDeadzone } from "../utils/controllerGlyphs";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";

interface ControllerLiveTesterProps {
  deadzone: number;
  glyphs: ControllerGlyphSet;
  lang: ResolvedUiLanguage;
}

interface LiveGamepadSnapshot {
  connected: boolean;
  name: string | null;
  lx: number;
  ly: number;
  rx: number;
  ry: number;
  dpadUp: boolean;
  dpadDown: boolean;
  dpadLeft: boolean;
  dpadRight: boolean;
  south: boolean;
  east: boolean;
  west: boolean;
  north: boolean;
  l1: boolean;
  r1: boolean;
  l2: boolean;
  r2: boolean;
  l2Value: number;
  r2Value: number;
  share: boolean;
  menu: boolean;
  l3: boolean;
  r3: boolean;
}

const IDLE_SNAPSHOT: LiveGamepadSnapshot = {
  connected: false,
  name: null,
  lx: 0,
  ly: 0,
  rx: 0,
  ry: 0,
  dpadUp: false,
  dpadDown: false,
  dpadLeft: false,
  dpadRight: false,
  south: false,
  east: false,
  west: false,
  north: false,
  l1: false,
  r1: false,
  l2: false,
  r2: false,
  l2Value: 0,
  r2Value: 0,
  share: false,
  menu: false,
  l3: false,
  r3: false
};

const SONY_PATTERN = /054c|dualsense|dualshock|wireless controller/i;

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

function clampAxis(val: number | undefined): number {
  if (typeof val !== "number" || !Number.isFinite(val)) {
    return 0;
  }
  const clamped = Math.min(1, Math.max(-1, val));
  return Math.round(clamped * 1000) / 1000;
}

function clampTrigger(btn: GamepadButton | undefined): number {
  if (!btn) {
    return 0;
  }
  const raw = typeof btn.value === "number" && Number.isFinite(btn.value)
    ? btn.value
    : btn.pressed
    ? 1
    : 0;
  return Math.round(Math.min(1, Math.max(0, raw)) * 100) / 100;
}

function readActiveGamepad(): LiveGamepadSnapshot {
  if (typeof navigator === "undefined" || typeof navigator.getGamepads !== "function") {
    return IDLE_SNAPSHOT;
  }
  let pads: (Gamepad | null)[];
  try {
    pads = Array.from(navigator.getGamepads());
  } catch {
    return IDLE_SNAPSHOT;
  }
  const valid = pads.filter(
    (pad): pad is Gamepad => pad !== null && pad.connected && pad.buttons.length >= 4
  );
  if (valid.length === 0) {
    return IDLE_SNAPSHOT;
  }
  const pad = valid.find((item) => item.mapping === "standard") ?? valid[0];
  const buttons = pad.buttons;
  const axes = pad.axes;
  const isStandard = pad.mapping === "standard";
  const isSonyNonStandard = !isStandard && SONY_PATTERN.test(pad.id);
  const hat =
    !isStandard && axes.length > 9
      ? decodeHatSwitch(axes[9])
      : { up: false, right: false, down: false, left: false };

  const l2Value = clampTrigger(buttons[6]);
  const r2Value = clampTrigger(buttons[7]);

  return {
    connected: true,
    name: pad.id || null,
    lx: clampAxis(axes[0]),
    ly: clampAxis(axes[1]),
    rx: clampAxis(axes[2]),
    ry: clampAxis(axes[3]),
    dpadUp: Boolean(buttons[12]?.pressed) || hat.up,
    dpadDown: Boolean(buttons[13]?.pressed) || hat.down,
    dpadLeft: Boolean(buttons[14]?.pressed) || hat.left,
    dpadRight: Boolean(buttons[15]?.pressed) || hat.right,
    south: isSonyNonStandard
      ? Boolean(buttons[1]?.pressed)
      : Boolean(buttons[0]?.pressed),
    east: isSonyNonStandard
      ? Boolean(buttons[2]?.pressed)
      : Boolean(buttons[1]?.pressed),
    west: isSonyNonStandard
      ? Boolean(buttons[0]?.pressed)
      : Boolean(buttons[2]?.pressed),
    north: Boolean(buttons[3]?.pressed),
    l1: Boolean(buttons[4]?.pressed),
    r1: Boolean(buttons[5]?.pressed),
    l2: Boolean(buttons[6]?.pressed) || l2Value > 0.12,
    r2: Boolean(buttons[7]?.pressed) || r2Value > 0.12,
    l2Value,
    r2Value,
    share: Boolean(buttons[8]?.pressed),
    menu: Boolean(buttons[9]?.pressed),
    l3: Boolean(buttons[10]?.pressed),
    r3: Boolean(buttons[11]?.pressed)
  };
}

function snapshotSignature(s: LiveGamepadSnapshot): string {
  if (!s.connected) {
    return "idle";
  }
  const bits =
    (s.dpadUp ? 1 : 0) |
    (s.dpadDown ? 2 : 0) |
    (s.dpadLeft ? 4 : 0) |
    (s.dpadRight ? 8 : 0) |
    (s.south ? 16 : 0) |
    (s.east ? 32 : 0) |
    (s.west ? 64 : 0) |
    (s.north ? 128 : 0) |
    (s.l1 ? 256 : 0) |
    (s.r1 ? 512 : 0) |
    (s.l2 ? 1024 : 0) |
    (s.r2 ? 2048 : 0) |
    (s.share ? 4096 : 0) |
    (s.menu ? 8192 : 0) |
    (s.l3 ? 16384 : 0) |
    (s.r3 ? 32768 : 0);
  return `${s.name ?? ""}|${s.lx}|${s.ly}|${s.rx}|${s.ry}|${s.l2Value}|${s.r2Value}|${bits}`;
}

interface StickRadarProps {
  label: string;
  x: number;
  y: number;
  deadzone: number;
  clicked: boolean;
  clickLabel: string;
}

function StickRadar({
  label,
  x,
  y,
  deadzone,
  clicked,
  clickLabel
}: StickRadarProps) {
  const radius = 48;
  const center = 60;
  const magnitude = Math.hypot(x, y);
  const scale = magnitude > 1 ? 1 / magnitude : 1;
  const clampedX = x * scale;
  const clampedY = y * scale;
  const dotX = center + clampedX * radius;
  const dotY = center + clampedY * radius;
  const outsideDeadzone = magnitude > deadzone;
  const deadzoneRadius = Math.max(4, Math.min(radius, deadzone * radius));

  return (
    <div className="ps-stick-radar">
      <svg
        className="ps-stick-radar-svg"
        viewBox="0 0 120 120"
        width={120}
        height={120}
        role="img"
        aria-label={label}
      >
        <circle
          cx={center}
          cy={center}
          r={radius}
          fill="rgba(10, 11, 14, 0.88)"
          stroke={clicked ? "#ffffff" : "rgba(255, 255, 255, 0.22)"}
          strokeWidth={clicked ? 1.8 : 1.2}
        />
        <line
          x1={center - radius}
          y1={center}
          x2={center + radius}
          y2={center}
          stroke="rgba(255, 255, 255, 0.1)"
          strokeWidth={1}
        />
        <line
          x1={center}
          y1={center - radius}
          x2={center}
          y2={center + radius}
          stroke="rgba(255, 255, 255, 0.1)"
          strokeWidth={1}
        />
        <circle
          cx={center}
          cy={center}
          r={deadzoneRadius}
          fill="rgba(255, 255, 255, 0.04)"
          stroke="rgba(255, 255, 255, 0.44)"
          strokeWidth={1}
          strokeDasharray="3 3"
        />
        {outsideDeadzone && (
          <line
            x1={center}
            y1={center}
            x2={dotX}
            y2={dotY}
            stroke="rgba(255, 255, 255, 0.48)"
            strokeWidth={1.4}
          />
        )}
        {outsideDeadzone && (
          <circle
            cx={dotX}
            cy={dotY}
            r={8.5}
            fill="none"
            stroke="rgba(255, 255, 255, 0.72)"
            strokeWidth={1.2}
          />
        )}
        <circle
          cx={dotX}
          cy={dotY}
          r={outsideDeadzone ? 5.2 : 4.2}
          fill={outsideDeadzone ? "#ffffff" : "rgba(255, 255, 255, 0.54)"}
        />
      </svg>
      <div className="ps-stick-radar-meta">
        <span className="ps-stick-radar-label">
          {label}
          {clicked ? ` (${clickLabel})` : ""}
        </span>
        <span className="ps-stick-radar-coords ps-mono">
          X {x.toFixed(2)} Y {y.toFixed(2)}
        </span>
      </div>
    </div>
  );
}

export function ControllerLiveTester({
  deadzone,
  glyphs,
  lang
}: ControllerLiveTesterProps) {
  const t = createTranslator(lang);
  const safeDeadzone = clampGamepadDeadzone(deadzone);
  const [snapshot, setSnapshot] = useState<LiveGamepadSnapshot>(IDLE_SNAPSHOT);
  const lastSigRef = useRef<string>("idle");

  useEffect(() => {
    if (typeof window === "undefined") {
      return;
    }
    let cancelled = false;
    let rafId = 0;

    const tick = () => {
      if (cancelled) {
        return;
      }
      const next = readActiveGamepad();
      const sig = snapshotSignature(next);
      if (sig !== lastSigRef.current) {
        lastSigRef.current = sig;
        setSnapshot(next);
      }
      rafId = window.requestAnimationFrame(tick);
    };

    rafId = window.requestAnimationFrame(tick);
    return () => {
      cancelled = true;
      window.cancelAnimationFrame(rafId);
    };
  }, []);

  const formatTriggerLabel = (label: string, value: number): string => {
    const pct = Math.round(value * 100);
    if (pct > 0 && pct < 100) {
      return `${label} ${pct}%`;
    }
    return label;
  };

  return (
    <div className="ps-controller-tester" aria-live="polite">
      <div className="ps-controller-tester-status">
        <span className="ps-controller-tester-device">
          {snapshot.connected
            ? snapshot.name || t("controller.connectedGeneric")
            : t("controller.connectHint")}
        </span>
        <span className="ps-controller-tester-dz ps-mono">
          {t("controller.deadzoneShort")} {Math.round(safeDeadzone * 100)}%
        </span>
      </div>

      <div className="ps-controller-tester-body">
        <div className="ps-controller-radars">
          <StickRadar
            label={t("controller.leftStick")}
            x={snapshot.lx}
            y={snapshot.ly}
            deadzone={safeDeadzone}
            clicked={snapshot.l3}
            clickLabel={glyphs.l3}
          />
          <StickRadar
            label={t("controller.rightStick")}
            x={snapshot.rx}
            y={snapshot.ry}
            deadzone={safeDeadzone}
            clicked={snapshot.r3}
            clickLabel={glyphs.r3}
          />
        </div>

        <div className="ps-controller-pill-groups">
          <div className="ps-tester-group">
            <span className="ps-tester-group-label">{t("controller.group.dpad")}</span>
            <div className="ps-tester-pills">
              <span className={`ps-tester-pill ${snapshot.dpadUp ? "active" : ""}`}>↑</span>
              <span className={`ps-tester-pill ${snapshot.dpadDown ? "active" : ""}`}>↓</span>
              <span className={`ps-tester-pill ${snapshot.dpadLeft ? "active" : ""}`}>←</span>
              <span className={`ps-tester-pill ${snapshot.dpadRight ? "active" : ""}`}>→</span>
            </div>
          </div>

          <div className="ps-tester-group">
            <span className="ps-tester-group-label">{t("controller.group.face")}</span>
            <div className="ps-tester-pills">
              <span className={`ps-tester-pill ${snapshot.south ? "active" : ""}`}>
                {glyphs.south}
              </span>
              <span className={`ps-tester-pill ${snapshot.east ? "active" : ""}`}>
                {glyphs.east}
              </span>
              <span className={`ps-tester-pill ${snapshot.west ? "active" : ""}`}>
                {glyphs.west}
              </span>
              <span className={`ps-tester-pill ${snapshot.north ? "active" : ""}`}>
                {glyphs.north}
              </span>
            </div>
          </div>

          <div className="ps-tester-group">
            <span className="ps-tester-group-label">{t("controller.group.shoulders")}</span>
            <div className="ps-tester-pills">
              <span className={`ps-tester-pill ${snapshot.l1 ? "active" : ""}`}>
                {glyphs.l1}
              </span>
              <span className={`ps-tester-pill ${snapshot.r1 ? "active" : ""}`}>
                {glyphs.r1}
              </span>
              <span className={`ps-tester-pill ${snapshot.l2 ? "active" : ""}`}>
                {formatTriggerLabel(glyphs.l2, snapshot.l2Value)}
              </span>
              <span className={`ps-tester-pill ${snapshot.r2 ? "active" : ""}`}>
                {formatTriggerLabel(glyphs.r2, snapshot.r2Value)}
              </span>
            </div>
          </div>

          <div className="ps-tester-group">
            <span className="ps-tester-group-label">{t("controller.group.system")}</span>
            <div className="ps-tester-pills">
              <span className={`ps-tester-pill ${snapshot.share ? "active" : ""}`}>
                {glyphs.share}
              </span>
              <span className={`ps-tester-pill ${snapshot.menu ? "active" : ""}`}>
                {glyphs.menu}
              </span>
              <span className={`ps-tester-pill ${snapshot.l3 ? "active" : ""}`}>
                {glyphs.l3}
              </span>
              <span className={`ps-tester-pill ${snapshot.r3 ? "active" : ""}`}>
                {glyphs.r3}
              </span>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
