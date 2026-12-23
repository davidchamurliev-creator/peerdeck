export interface SoundPrefs {
  enabled: boolean;
  volume: number;
}

const STORAGE_KEY = "peerdeck.sound.v1";
const QUEUE_COMPLETE_SOUND_KEY = "peerdeck.queueCompleteSound.v1";
const DEFAULT_PREFS: SoundPrefs = {
  enabled: true,
  volume: 0.35
};

export function loadQueueCompleteSoundPref(): boolean {
  if (typeof window === "undefined") {
    return true;
  }
  try {
    const raw = window.localStorage.getItem(QUEUE_COMPLETE_SOUND_KEY);
    if (raw === null) {
      return true;
    }
    return raw === "true";
  } catch {
    return true;
  }
}

export function saveQueueCompleteSoundPref(enabled: boolean): void {
  if (typeof window === "undefined") {
    return;
  }
  try {
    window.localStorage.setItem(QUEUE_COMPLETE_SOUND_KEY, enabled ? "true" : "false");
  } catch {
    return;
  }
}

type SoundPrefsListener = (prefs: SoundPrefs) => void;

let cachedPrefs: SoundPrefs | null = null;
let sharedCtx: AudioContext | null = null;
let lastFocusTickAt = 0;
const listeners = new Set<SoundPrefsListener>();

function clampVolume(value: number): number {
  if (!Number.isFinite(value)) {
    return DEFAULT_PREFS.volume;
  }
  return Math.max(0, Math.min(1, Math.round(value * 100) / 100));
}

function readStoredPrefs(): SoundPrefs {
  if (typeof window === "undefined") {
    return { ...DEFAULT_PREFS };
  }
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) {
      return { ...DEFAULT_PREFS };
    }
    const parsed = JSON.parse(raw) as Partial<SoundPrefs>;
    return {
      enabled:
        typeof parsed.enabled === "boolean"
          ? parsed.enabled
          : DEFAULT_PREFS.enabled,
      volume:
        typeof parsed.volume === "number"
          ? clampVolume(parsed.volume)
          : DEFAULT_PREFS.volume
    };
  } catch {
    return { ...DEFAULT_PREFS };
  }
}

export function getSoundPrefs(): SoundPrefs {
  if (!cachedPrefs) {
    cachedPrefs = readStoredPrefs();
  }
  return { ...cachedPrefs };
}

export function setSoundPrefs(next: Partial<SoundPrefs>): SoundPrefs {
  const current = getSoundPrefs();
  const updated: SoundPrefs = {
    enabled:
      typeof next.enabled === "boolean" ? next.enabled : current.enabled,
    volume:
      typeof next.volume === "number"
        ? clampVolume(next.volume)
        : current.volume
  };
  cachedPrefs = updated;
  if (typeof window !== "undefined") {
    try {
      window.localStorage.setItem(STORAGE_KEY, JSON.stringify(updated));
    } catch {
      void 0;
    }
  }
  for (const listener of listeners) {
    listener({ ...updated });
  }
  return { ...updated };
}

export function subscribeSoundPrefs(listener: SoundPrefsListener): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function resolveAudioContext(): AudioContext | null {
  if (typeof window === "undefined") {
    return null;
  }
  const prefs = getSoundPrefs();
  if (!prefs.enabled || prefs.volume <= 0.001) {
    return null;
  }
  try {
    if (!sharedCtx) {
      const Ctor =
        window.AudioContext ||
        (window as unknown as { webkitAudioContext?: typeof AudioContext })
          .webkitAudioContext;
      if (!Ctor) {
        return null;
      }
      sharedCtx = new Ctor();
    }
    if (sharedCtx.state === "suspended") {
      sharedCtx.resume().catch(() => {});
    }
    return sharedCtx;
  } catch {
    return null;
  }
}

export function playFocusTick(): void {
  const nowMs = typeof performance !== "undefined" ? performance.now() : Date.now();
  if (nowMs - lastFocusTickAt < 24) {
    return;
  }
  lastFocusTickAt = nowMs;

  const ctx = resolveAudioContext();
  if (!ctx) {
    return;
  }
  const { volume } = getSoundPrefs();

  try {
    const t0 = ctx.currentTime;
    const duration = 0.032;

    const filter = ctx.createBiquadFilter();
    filter.type = "lowpass";
    filter.frequency.setValueAtTime(1750, t0);
    filter.Q.setValueAtTime(0.8, t0);

    const master = ctx.createGain();
    const peak = Math.max(0.001, volume * 0.13);
    master.gain.setValueAtTime(0.0001, t0);
    master.gain.linearRampToValueAtTime(peak, t0 + 0.0025);
    master.gain.exponentialRampToValueAtTime(0.0001, t0 + duration);

    const sine = ctx.createOscillator();
    sine.type = "sine";
    sine.frequency.setValueAtTime(520, t0);
    sine.frequency.exponentialRampToValueAtTime(360, t0 + duration);

    const tri = ctx.createOscillator();
    tri.type = "triangle";
    tri.frequency.setValueAtTime(780, t0);
    tri.frequency.exponentialRampToValueAtTime(540, t0 + duration);

    const triGain = ctx.createGain();
    triGain.gain.setValueAtTime(0.28, t0);

    sine.connect(filter);
    tri.connect(triGain);
    triGain.connect(filter);
    filter.connect(master);
    master.connect(ctx.destination);

    sine.start(t0);
    tri.start(t0);
    sine.stop(t0 + duration + 0.008);
    tri.stop(t0 + duration + 0.008);
  } catch {
    void 0;
  }
}

export function playConfirmChime(): void {
  const ctx = resolveAudioContext();
  if (!ctx) {
    return;
  }
  const { volume } = getSoundPrefs();

  try {
    const t0 = ctx.currentTime;
    const duration = 0.095;

    const filter = ctx.createBiquadFilter();
    filter.type = "lowpass";
    filter.frequency.setValueAtTime(2400, t0);
    filter.Q.setValueAtTime(0.7, t0);

    const master = ctx.createGain();
    const peak = Math.max(0.001, volume * 0.16);
    master.gain.setValueAtTime(0.0001, t0);
    master.gain.linearRampToValueAtTime(peak, t0 + 0.004);
    master.gain.exponentialRampToValueAtTime(0.0001, t0 + duration);

    const base = ctx.createOscillator();
    base.type = "sine";
    base.frequency.setValueAtTime(587.33, t0);

    const harmonic = ctx.createOscillator();
    harmonic.type = "triangle";
    harmonic.frequency.setValueAtTime(880, t0 + 0.012);

    const harmonicGain = ctx.createGain();
    harmonicGain.gain.setValueAtTime(0.0001, t0);
    harmonicGain.gain.setValueAtTime(0.45, t0 + 0.012);
    harmonicGain.gain.exponentialRampToValueAtTime(0.0001, t0 + duration);

    base.connect(filter);
    harmonic.connect(harmonicGain);
    harmonicGain.connect(filter);
    filter.connect(master);
    master.connect(ctx.destination);

    base.start(t0);
    harmonic.start(t0 + 0.012);
    base.stop(t0 + duration + 0.01);
    harmonic.stop(t0 + duration + 0.01);
  } catch {
    void 0;
  }
}

export function playBackTick(): void {
  const ctx = resolveAudioContext();
  if (!ctx) {
    return;
  }
  const { volume } = getSoundPrefs();

  try {
    const t0 = ctx.currentTime;
    const duration = 0.055;

    const filter = ctx.createBiquadFilter();
    filter.type = "lowpass";
    filter.frequency.setValueAtTime(1350, t0);
    filter.Q.setValueAtTime(0.7, t0);

    const master = ctx.createGain();
    const peak = Math.max(0.001, volume * 0.13);
    master.gain.setValueAtTime(0.0001, t0);
    master.gain.linearRampToValueAtTime(peak, t0 + 0.003);
    master.gain.exponentialRampToValueAtTime(0.0001, t0 + duration);

    const sine = ctx.createOscillator();
    sine.type = "sine";
    sine.frequency.setValueAtTime(420, t0);
    sine.frequency.exponentialRampToValueAtTime(240, t0 + duration);

    const tri = ctx.createOscillator();
    tri.type = "triangle";
    tri.frequency.setValueAtTime(315, t0);
    tri.frequency.exponentialRampToValueAtTime(180, t0 + duration);

    const triGain = ctx.createGain();
    triGain.gain.setValueAtTime(0.24, t0);

    sine.connect(filter);
    tri.connect(triGain);
    triGain.connect(filter);
    filter.connect(master);
    master.connect(ctx.destination);

    sine.start(t0);
    tri.start(t0);
    sine.stop(t0 + duration + 0.01);
    tri.stop(t0 + duration + 0.01);
  } catch {
    void 0;
  }
}

export function playTrophyUnlock(): void {
  const ctx = resolveAudioContext();
  if (!ctx) {
    return;
  }
  const { volume } = getSoundPrefs();

  try {
    const t0 = ctx.currentTime;
    const notes: ReadonlyArray<{
      delay: number;
      freq: number;
      overtone: number;
      length: number;
      gainScale: number;
    }> = [
      { delay: 0, freq: 587.33, overtone: 1174.66, length: 0.18, gainScale: 0.8 },
      { delay: 0.095, freq: 880, overtone: 1760, length: 0.22, gainScale: 0.92 },
      { delay: 0.195, freq: 1174.66, overtone: 2349.32, length: 0.285, gainScale: 1 }
    ];

    const filter = ctx.createBiquadFilter();
    filter.type = "lowpass";
    filter.frequency.setValueAtTime(3600, t0);
    filter.Q.setValueAtTime(0.6, t0);
    filter.connect(ctx.destination);

    for (const note of notes) {
      const start = t0 + note.delay;
      const end = start + note.length;
      const peak = Math.max(0.001, volume * 0.19 * note.gainScale);

      const env = ctx.createGain();
      env.gain.setValueAtTime(0.0001, start);
      env.gain.linearRampToValueAtTime(peak, start + 0.008);
      env.gain.exponentialRampToValueAtTime(0.0001, end);

      const osc = ctx.createOscillator();
      osc.type = "sine";
      osc.frequency.setValueAtTime(note.freq, start);

      const shimmer = ctx.createOscillator();
      shimmer.type = "triangle";
      shimmer.frequency.setValueAtTime(note.overtone, start);

      const shimmerGain = ctx.createGain();
      shimmerGain.gain.setValueAtTime(0.24, start);

      osc.connect(env);
      shimmer.connect(shimmerGain);
      shimmerGain.connect(env);
      env.connect(filter);

      osc.start(start);
      shimmer.start(start);
      osc.stop(end + 0.015);
      shimmer.stop(end + 0.015);
    }
  } catch {
    void 0;
  }
}
