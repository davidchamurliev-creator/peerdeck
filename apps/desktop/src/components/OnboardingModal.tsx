import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowLeft,
  ArrowRight,
  Check,
  Gamepad2,
  Globe,
  HardDrive,
  Keyboard,
  Link2,
  RefreshCw,
  Volume2,
  X
} from "lucide-react";
import * as api from "../api/client";
import type {
  AppSettings,
  CatalogEntryView,
  DiscoveredPcGameView
} from "../types/opendepot";
import { formatBytes, formatHubPlaytime } from "../utils/format";
import {
  isHapticsEnabled,
  setHapticsEnabled,
  triggerGamepadHaptic
} from "../utils/haptics";
import {
  createTranslator,
  resolveUiLanguage,
  type ResolvedUiLanguage
} from "../utils/i18n";
import {
  getSoundTheme,
  playBackTick,
  playConfirmChime,
  playFocusTick,
  setSoundTheme,
  subscribeSoundTheme,
  type SoundTheme
} from "../utils/sound";
import { connectSmartSource } from "../utils/sources";
import type { VirtualKeyboardConfig } from "./GamepadKeyboardModal";
import type { LocalOverlayHandlers } from "./HomeView";
import { LanPeersStrip } from "./LanPeersStrip";

export const ONBOARDING_DONE_KEY = "peerdeck_onboarding_done";

export function isOnboardingDone(): boolean {
  if (typeof window === "undefined") {
    return true;
  }
  try {
    return window.localStorage.getItem(ONBOARDING_DONE_KEY) === "1";
  } catch {
    return false;
  }
}

export function markOnboardingDone(): void {
  if (typeof window === "undefined") {
    return;
  }
  try {
    window.localStorage.setItem(ONBOARDING_DONE_KEY, "1");
  } catch {
    void 0;
  }
}

type LauncherBadgeKey = "Steam" | "Epic" | "GOG" | "Heroic" | "Lutris" | "Local";

function resolveLauncherSource(item: DiscoveredPcGameView): LauncherBadgeKey {
  const raw = (item.launcher_source || item.launcher_hint || "").trim().toLowerCase();
  if (raw.includes("steam")) {
    return "Steam";
  }
  if (raw.includes("epic")) {
    return "Epic";
  }
  if (raw.includes("gog")) {
    return "GOG";
  }
  if (raw.includes("heroic")) {
    return "Heroic";
  }
  if (raw.includes("lutris")) {
    return "Lutris";
  }
  return "Local";
}

function slugifyGameId(title: string, fallbackIndex: number): string {
  const slug = title
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 64)
    .replace(/-+$/, "");
  return slug || `local-game-${fallbackIndex + 1}`;
}

interface OnboardingModalProps {
  open: boolean;
  suspended?: boolean;
  settings: AppSettings;
  sourcesCount: number;
  lang?: ResolvedUiLanguage;
  onRegisterLocalOverlay: (handlers: LocalOverlayHandlers | null) => void;
  onUpdateSettings: (next: AppSettings) => Promise<void>;
  onGamesImported: (entries: CatalogEntryView[]) => Promise<void>;
  onAddIroh: (code: string) => Promise<void>;
  onAddHttps: (url: string) => Promise<void>;
  onAddDht: (publicKey: string, salt?: string) => Promise<void>;
  onImportJson?: (jsonText: string) => Promise<void>;
  onAddBulkUrls?: (urls: string[]) => Promise<void>;
  onSourcesChanged: () => Promise<void>;
  onOpenVirtualKeyboard?: (config: VirtualKeyboardConfig) => void;
  onNotify?: (tone: "info" | "success" | "error", message: string) => void;
  onClose: () => void;
}

const TOTAL_STEPS = 3;

export function OnboardingModal({
  open,
  suspended = false,
  settings,
  sourcesCount,
  lang = "en",
  onRegisterLocalOverlay,
  onUpdateSettings,
  onGamesImported,
  onAddIroh,
  onAddHttps,
  onAddDht,
  onImportJson,
  onAddBulkUrls,
  onSourcesChanged,
  onOpenVirtualKeyboard,
  onNotify,
  onClose
}: OnboardingModalProps) {
  const effectiveLang = resolveUiLanguage(settings.ui_language ?? lang);
  const t = createTranslator(effectiveLang);

  const [step, setStep] = useState<number>(0);
  const [soundTheme, setLocalSoundTheme] = useState<SoundTheme>(() => getSoundTheme());
  const [hapticsOn, setLocalHapticsOn] = useState<boolean>(() => isHapticsEnabled());

  const [scanningGames, setScanningGames] = useState(false);
  const [hasScanned, setHasScanned] = useState(false);
  const [discoveredGames, setDiscoveredGames] = useState<DiscoveredPcGameView[]>([]);
  const [selectedPaths, setSelectedPaths] = useState<Record<string, boolean>>({});
  const [importingGames, setImportingGames] = useState(false);
  const [importProgress, setImportProgress] = useState<{
    done: number;
    total: number;
    currentTitle: string;
  } | null>(null);
  const [importedCount, setImportedCount] = useState(0);
  const [step2Error, setStep2Error] = useState<string | null>(null);

  const [sourceInput, setSourceInput] = useState("");
  const [connectingSource, setConnectingSource] = useState(false);
  const [sourceFeedback, setSourceFeedback] = useState<{
    tone: "success" | "error";
    text: string;
  } | null>(null);

  const wasOpenRef = useRef(false);
  const bodyRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    return subscribeSoundTheme(setLocalSoundTheme);
  }, []);

  useEffect(() => {
    if (open && !wasOpenRef.current) {
      setStep(0);
      setLocalSoundTheme(getSoundTheme());
      setLocalHapticsOn(isHapticsEnabled());
      setScanningGames(false);
      setHasScanned(false);
      setDiscoveredGames([]);
      setSelectedPaths({});
      setImportingGames(false);
      setImportProgress(null);
      setImportedCount(0);
      setStep2Error(null);
      setSourceInput("");
      setConnectingSource(false);
      setSourceFeedback(null);
    }
    wasOpenRef.current = open;
  }, [open]);

  useEffect(() => {
    if (open && bodyRef.current) {
      bodyRef.current.scrollTop = 0;
    }
  }, [open, step]);

  const finishAndClose = useCallback(
    (confirmTone: boolean) => {
      markOnboardingDone();
      if (confirmTone) {
        playConfirmChime();
        triggerGamepadHaptic("confirm");
      } else {
        playBackTick();
      }
      onClose();
    },
    [onClose]
  );

  const goToStep = useCallback((nextStep: number) => {
    const clamped = Math.max(0, Math.min(TOTAL_STEPS - 1, nextStep));
    setStep((prev) => {
      if (prev !== clamped) {
        playFocusTick();
        triggerGamepadHaptic("nav");
      }
      return clamped;
    });
  }, []);

  const goNextOrFinish = useCallback(() => {
    if (step < TOTAL_STEPS - 1) {
      playConfirmChime();
      triggerGamepadHaptic("confirm");
      setStep((prev) => Math.min(TOTAL_STEPS - 1, prev + 1));
    } else {
      finishAndClose(true);
    }
  }, [step, finishAndClose]);

  const goPrevStep = useCallback(() => {
    if (step > 0) {
      playBackTick();
      triggerGamepadHaptic("nav");
      setStep((prev) => Math.max(0, prev - 1));
    }
  }, [step]);

  const navActionsRef = useRef<LocalOverlayHandlers>({
    dismiss: () => {}
  });
  navActionsRef.current = {
    dismiss: () => finishAndClose(false),
    onPrev: () => goPrevStep(),
    onNext: () => {
      if (step < TOTAL_STEPS - 1) {
        goToStep(step + 1);
      }
    },
    onPrevTab: () => goPrevStep(),
    onNextTab: () => {
      if (step < TOTAL_STEPS - 1) {
        goToStep(step + 1);
      }
    },
    onConfirm: () => goNextOrFinish()
  };

  useEffect(() => {
    if (!open || suspended) {
      return;
    }
    onRegisterLocalOverlay({
      dismiss: () => navActionsRef.current.dismiss(),
      onPrev: () => navActionsRef.current.onPrev?.(),
      onNext: () => navActionsRef.current.onNext?.(),
      onPrevTab: () => navActionsRef.current.onPrevTab?.(),
      onNextTab: () => navActionsRef.current.onNextTab?.(),
      onConfirm: () => navActionsRef.current.onConfirm?.()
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
        navActionsRef.current.dismiss();
        return;
      }

      const target = event.target as HTMLElement | null;
      const isTextInput = Boolean(
        target &&
          (target.tagName === "INPUT" ||
            target.tagName === "TEXTAREA" ||
            target.tagName === "SELECT" ||
            target.isContentEditable)
      );
      if (isTextInput) {
        return;
      }

      if (event.key === "ArrowLeft") {
        event.preventDefault();
        event.stopPropagation();
        navActionsRef.current.onPrev?.();
      } else if (event.key === "ArrowRight") {
        event.preventDefault();
        event.stopPropagation();
        navActionsRef.current.onNext?.();
      } else if (
        event.key === "Enter" &&
        target?.tagName !== "BUTTON" &&
        target?.tagName !== "A"
      ) {
        event.preventDefault();
        event.stopPropagation();
        navActionsRef.current.onConfirm?.();
      }
    };

    window.addEventListener("keydown", handleKeyDown, true);
    return () => window.removeEventListener("keydown", handleKeyDown, true);
  }, [open, suspended]);

  const selectedCandidates = useMemo(
    () => discoveredGames.filter((item) => selectedPaths[item.folder_path]),
    [discoveredGames, selectedPaths]
  );

  const allSelected =
    discoveredGames.length > 0 &&
    selectedCandidates.length === discoveredGames.length;

  const handleLanguagePick = (nextLang: "auto" | "en" | "ru") => {
    playFocusTick();
    triggerGamepadHaptic("nav");
    onUpdateSettings({ ...settings, ui_language: nextLang }).catch(() => {});
  };

  const handleSoundThemePick = (theme: SoundTheme) => {
    const applied = setSoundTheme(theme);
    setLocalSoundTheme(applied);
    if (applied !== "silent") {
      playConfirmChime();
    }
    triggerGamepadHaptic("nav");
  };

  const handleHapticsPick = (enabled: boolean) => {
    setHapticsEnabled(enabled);
    setLocalHapticsOn(enabled);
    playFocusTick();
    if (enabled) {
      triggerGamepadHaptic("confirm");
    }
  };

  const handleScanPcGames = async () => {
    setScanningGames(true);
    setStep2Error(null);
    setImportedCount(0);
    playFocusTick();
    try {
      const found = await api.autoDiscoverPcGameFolders();
      setDiscoveredGames(found);
      const nextSelected: Record<string, boolean> = {};
      for (const item of found) {
        nextSelected[item.folder_path] = true;
      }
      setSelectedPaths(nextSelected);
      setHasScanned(true);
    } catch (error) {
      setStep2Error(
        error instanceof Error ? error.message : "Auto-detect scan failed."
      );
      setHasScanned(true);
    } finally {
      setScanningGames(false);
    }
  };

  const handleToggleAllDiscovered = () => {
    const nextValue = !allSelected;
    const nextMap: Record<string, boolean> = {};
    for (const item of discoveredGames) {
      nextMap[item.folder_path] = nextValue;
    }
    setSelectedPaths(nextMap);
    playFocusTick();
  };

  const handleImportSelected = async () => {
    if (selectedCandidates.length === 0 || importingGames) {
      return;
    }
    setImportingGames(true);
    setStep2Error(null);
    const created: CatalogEntryView[] = [];
    const usedIds = new Set<string>();
    try {
      for (let i = 0; i < selectedCandidates.length; i += 1) {
        const candidate = selectedCandidates[i];
        setImportProgress({
          done: i,
          total: selectedCandidates.length,
          currentTitle: candidate.title
        });
        const baseId = slugifyGameId(candidate.title, i);
        let uniqueId = baseId;
        let suffix = 2;
        while (usedIds.has(uniqueId)) {
          uniqueId = `${baseId}-${suffix}`;
          suffix += 1;
        }
        usedIds.add(uniqueId);
        const entry = await api.addLocalGame({
          folder_path: candidate.folder_path,
          title: candidate.title,
          game_id: uniqueId,
          version: "1.0.0",
          executable: candidate.executable,
          genres: [resolveLauncherSource(candidate)],
          summary: "",
          auto_fetch_artwork: true,
          steam_app_id: candidate.steam_app_id ?? undefined,
          playtime_seconds: candidate.playtime_seconds ?? undefined
        });
        created.push(entry);
      }
      setImportProgress(null);
      setImportedCount(created.length);
      playConfirmChime();
      triggerGamepadHaptic("confirm");
      await onGamesImported(created);
    } catch (error) {
      setStep2Error(
        error instanceof Error ? error.message : "Failed to import selected games."
      );
      setImportProgress(null);
    } finally {
      setImportingGames(false);
    }
  };

  const handleConnectSource = async (event: React.FormEvent) => {
    event.preventDefault();
    const trimmed = sourceInput.trim();
    if (!trimmed || connectingSource) {
      return;
    }
    setConnectingSource(true);
    setSourceFeedback(null);
    try {
      await connectSmartSource(trimmed, {
        onAddIroh,
        onAddHttps,
        onAddDht,
        onImportJson,
        onAddBulkUrls
      });
      setSourceInput("");
      setSourceFeedback({
        tone: "success",
        text: t("onboarding.step3.connectedSuccess")
      });
      playConfirmChime();
      triggerGamepadHaptic("confirm");
    } catch (error) {
      setSourceFeedback({
        tone: "error",
        text:
          error instanceof Error ? error.message : "Failed to connect source."
      });
    } finally {
      setConnectingSource(false);
    }
  };

  if (!open) {
    return null;
  }

  const currentLanguageSetting = settings.ui_language ?? "auto";
  const stepTabs = [
    { index: 0, label: t("onboarding.step1.tab") },
    { index: 1, label: t("onboarding.step2.tab") },
    { index: 2, label: t("onboarding.step3.tab") }
  ] as const;

  return (
    <div
      className="ps-modal-backdrop ps-onboarding-backdrop"
      onClick={() => finishAndClose(false)}
      role="presentation"
    >
      <div
        className="ps-onboarding-modal"
        role="dialog"
        aria-modal="true"
        aria-label={t("onboarding.title")}
        onClick={(event) => event.stopPropagation()}
      >
        <div className="ps-onboarding-header">
          <div className="ps-onboarding-brand-block">
            <div className="ps-onboarding-kicker">
              {t("onboarding.stepOf")} {step + 1} / {TOTAL_STEPS}
            </div>
            <h2 className="ps-onboarding-title">{t("onboarding.title")}</h2>
            <p className="ps-onboarding-subtitle">{t("onboarding.subtitle")}</p>
          </div>

          <div className="ps-onboarding-header-actions">
            <button
              type="button"
              className="ps-btn ps-btn-ghost ps-btn-sm"
              onClick={() => finishAndClose(false)}
            >
              {t("onboarding.skip")}
            </button>
            <button
              type="button"
              className="ps-icon-btn"
              onClick={() => finishAndClose(false)}
              aria-label={t("common.close")}
            >
              <X size={17} />
            </button>
          </div>
        </div>

        <div
          className="ps-onboarding-steps"
          role="tablist"
          aria-label={t("onboarding.title")}
        >
          {stepTabs.map((item) => {
            const isActive = step === item.index;
            const isCompleted = step > item.index;
            return (
              <button
                key={item.index}
                type="button"
                role="tab"
                aria-selected={isActive}
                className={`ps-onboarding-step-pill ${
                  isActive ? "active" : ""
                } ${isCompleted ? "done" : ""}`}
                onClick={() => goToStep(item.index)}
              >
                <span className="ps-onboarding-step-num">
                  {isCompleted ? <Check size={12} strokeWidth={2.4} /> : item.index + 1}
                </span>
                <span className="ps-onboarding-step-label">{item.label}</span>
              </button>
            );
          })}
        </div>

        <div ref={bodyRef} className="ps-onboarding-body">
          {step === 0 && (
            <div className="ps-onboarding-panel">
              <div className="ps-onboarding-section-head">
                <h3 className="ps-onboarding-section-title">
                  {t("onboarding.step1.title")}
                </h3>
                <p className="ps-onboarding-section-desc">
                  {t("onboarding.step1.desc")}
                </p>
              </div>

              <div className="ps-onboarding-option-list">
                <div className="ps-onboarding-row">
                  <div className="ps-onboarding-row-info">
                    <div className="ps-onboarding-row-title-line">
                      <Globe size={16} strokeWidth={1.75} />
                      <span>{t("onboarding.step1.languageLabel")}</span>
                    </div>
                    <div className="ps-onboarding-row-hint">
                      {t("onboarding.step1.languageHint")}
                    </div>
                  </div>
                  <div
                    className="ps-segmented-pills"
                    role="radiogroup"
                    aria-label={t("onboarding.step1.languageLabel")}
                  >
                    {(
                      [
                        { id: "auto", label: t("settings.languageAuto") },
                        { id: "en", label: "English" },
                        { id: "ru", label: "Русский" }
                      ] as const
                    ).map((option) => (
                      <button
                        key={option.id}
                        type="button"
                        role="radio"
                        aria-checked={currentLanguageSetting === option.id}
                        className={`ps-btn ps-btn-sm ${
                          currentLanguageSetting === option.id ? "ps-btn-primary" : ""
                        }`}
                        onClick={() => handleLanguagePick(option.id)}
                      >
                        {option.label}
                      </button>
                    ))}
                  </div>
                </div>

                <div className="ps-onboarding-row">
                  <div className="ps-onboarding-row-info">
                    <div className="ps-onboarding-row-title-line">
                      <Volume2 size={16} strokeWidth={1.75} />
                      <span>{t("onboarding.step1.soundLabel")}</span>
                    </div>
                    <div className="ps-onboarding-row-hint">
                      {t("onboarding.step1.soundHint")}
                    </div>
                  </div>
                  <div
                    className="ps-segmented-pills"
                    role="radiogroup"
                    aria-label={t("onboarding.step1.soundLabel")}
                  >
                    {(
                      [
                        { id: "ps5", label: t("settings.soundTheme.ps5") },
                        { id: "minimal", label: t("settings.soundTheme.minimal") },
                        { id: "silent", label: t("settings.soundTheme.silent") }
                      ] as const
                    ).map((option) => (
                      <button
                        key={option.id}
                        type="button"
                        role="radio"
                        aria-checked={soundTheme === option.id}
                        className={`ps-btn ps-btn-sm ${
                          soundTheme === option.id ? "ps-btn-primary" : ""
                        }`}
                        onClick={() => handleSoundThemePick(option.id)}
                      >
                        {option.label}
                      </button>
                    ))}
                  </div>
                </div>

                <div className="ps-onboarding-row">
                  <div className="ps-onboarding-row-info">
                    <div className="ps-onboarding-row-title-line">
                      <Gamepad2 size={16} strokeWidth={1.75} />
                      <span>{t("onboarding.step1.hapticsLabel")}</span>
                    </div>
                    <div className="ps-onboarding-row-hint">
                      {t("onboarding.step1.hapticsHint")}
                    </div>
                  </div>
                  <div
                    className="ps-segmented-pills"
                    role="radiogroup"
                    aria-label={t("onboarding.step1.hapticsLabel")}
                  >
                    <button
                      type="button"
                      role="radio"
                      aria-checked={hapticsOn}
                      className={`ps-btn ps-btn-sm ${hapticsOn ? "ps-btn-primary" : ""}`}
                      onClick={() => handleHapticsPick(true)}
                    >
                      {t("onboarding.step1.on")}
                    </button>
                    <button
                      type="button"
                      role="radio"
                      aria-checked={!hapticsOn}
                      className={`ps-btn ps-btn-sm ${!hapticsOn ? "ps-btn-primary" : ""}`}
                      onClick={() => handleHapticsPick(false)}
                    >
                      {t("onboarding.step1.off")}
                    </button>
                  </div>
                </div>
              </div>
            </div>
          )}

          {step === 1 && (
            <div className="ps-onboarding-panel">
              <div className="ps-onboarding-section-head">
                <h3 className="ps-onboarding-section-title">
                  {t("onboarding.step2.title")}
                </h3>
                <p className="ps-onboarding-section-desc">
                  {t("onboarding.step2.desc")}
                </p>
              </div>

              <div className="ps-onboarding-scan-bar">
                <button
                  type="button"
                  className="ps-btn ps-btn-primary"
                  disabled={scanningGames || importingGames}
                  onClick={() => {
                    handleScanPcGames().catch(() => {});
                  }}
                >
                  {scanningGames ? (
                    <RefreshCw size={15} className="ps-spin" />
                  ) : (
                    <HardDrive size={15} strokeWidth={1.8} />
                  )}
                  <span>
                    {scanningGames
                      ? t("onboarding.step2.scanning")
                      : hasScanned
                      ? t("onboarding.step2.rescanBtn")
                      : t("onboarding.step2.scanBtn")}
                  </span>
                </button>

                {discoveredGames.length > 0 && (
                  <div className="ps-onboarding-scan-controls">
                    <span className="ps-onboarding-count-label">
                      {discoveredGames.length} {t("onboarding.step2.foundCount")}
                    </span>
                    <button
                      type="button"
                      className="ps-btn ps-btn-ghost ps-btn-sm"
                      disabled={importingGames}
                      onClick={handleToggleAllDiscovered}
                    >
                      {allSelected
                        ? t("onboarding.step2.deselectAll")
                        : t("onboarding.step2.selectAll")}
                    </button>
                    <button
                      type="button"
                      className="ps-btn ps-btn-primary ps-btn-sm"
                      disabled={selectedCandidates.length === 0 || importingGames}
                      onClick={() => {
                        handleImportSelected().catch(() => {});
                      }}
                    >
                      <Check size={14} strokeWidth={2.2} />
                      <span>
                        {importProgress
                          ? `${t("onboarding.step2.importing")} ${importProgress.done + 1}/${importProgress.total}`
                          : `${t("onboarding.step2.importBtn")} (${selectedCandidates.length})`}
                      </span>
                    </button>
                  </div>
                )}
              </div>

              {step2Error && (
                <div className="ps-onboarding-feedback error" role="alert">
                  {step2Error}
                </div>
              )}

              {importedCount > 0 && (
                <div className="ps-onboarding-feedback success" role="status">
                  <Check size={14} strokeWidth={2.2} />
                  <span>
                    {importedCount}{" "}
                    {importedCount === 1 ? t("common.game") : t("common.games")}{" "}
                    {t("onboarding.step2.importedDone")}
                  </span>
                </div>
              )}

              {!hasScanned && !scanningGames && (
                <div className="ps-onboarding-empty-box">
                  <HardDrive size={20} strokeWidth={1.6} />
                  <span>{t("onboarding.step2.idleHint")}</span>
                </div>
              )}

              {hasScanned && !scanningGames && discoveredGames.length === 0 && (
                <div className="ps-onboarding-empty-box">
                  <HardDrive size={20} strokeWidth={1.6} />
                  <span>{t("onboarding.step2.emptyAfterScan")}</span>
                </div>
              )}

              {discoveredGames.length > 0 && (
                <div
                  className="ps-onboarding-game-list"
                  role="group"
                  aria-label={t("onboarding.step2.title")}
                >
                  {discoveredGames.map((item) => {
                    const checked = Boolean(selectedPaths[item.folder_path]);
                    const launcher = resolveLauncherSource(item);
                    const launcherLabel =
                      launcher === "Local" ? t("launcher.local") : launcher;
                    return (
                      <button
                        key={item.folder_path}
                        type="button"
                        role="checkbox"
                        aria-checked={checked}
                        disabled={importingGames}
                        className={`ps-onboarding-game-row ${checked ? "selected" : ""}`}
                        onClick={() => {
                          playFocusTick();
                          setSelectedPaths((prev) => ({
                            ...prev,
                            [item.folder_path]: !prev[item.folder_path]
                          }));
                        }}
                      >
                        <span
                          className={`ps-onboarding-checkbox ${checked ? "checked" : ""}`}
                          aria-hidden="true"
                        >
                          {checked && <Check size={12} strokeWidth={2.6} />}
                        </span>
                        <span className="ps-onboarding-game-info">
                          <span className="ps-onboarding-game-title">{item.title}</span>
                          <span className="ps-onboarding-game-meta">
                            <span className="ps-onboarding-launcher-tag">
                              {launcherLabel}
                            </span>
                            {item.size_bytes > 0 && (
                              <span>{formatBytes(item.size_bytes)}</span>
                            )}
                            {item.playtime_seconds && item.playtime_seconds > 0 ? (
                              <span>{formatHubPlaytime(item.playtime_seconds, lang)}</span>
                            ) : null}
                          </span>
                        </span>
                      </button>
                    );
                  })}
                </div>
              )}
            </div>
          )}

          {step === 2 && (
            <div className="ps-onboarding-panel">
              <div className="ps-onboarding-section-head">
                <h3 className="ps-onboarding-section-title">
                  {t("onboarding.step3.title")}
                </h3>
                <p className="ps-onboarding-section-desc">
                  {t("onboarding.step3.desc")}
                </p>
              </div>

              <form className="ps-onboarding-source-form" onSubmit={handleConnectSource}>
                <label className="ps-label" htmlFor="ps-onboarding-source-input">
                  {t("onboarding.step3.inputLabel")}
                </label>
                <div className="ps-onboarding-source-row">
                  <div className="ps-onboarding-source-input-wrap">
                    <Link2 size={15} strokeWidth={1.75} />
                    <input
                      id="ps-onboarding-source-input"
                      type="text"
                      className="ps-onboarding-source-input"
                      value={sourceInput}
                      onChange={(event) => {
                        setSourceInput(event.target.value);
                        if (sourceFeedback) {
                          setSourceFeedback(null);
                        }
                      }}
                      placeholder={t("onboarding.step3.placeholder")}
                      disabled={connectingSource}
                    />
                  </div>
                  {onOpenVirtualKeyboard && (
                    <button
                      type="button"
                      className="ps-vk-trigger-btn"
                      title={t("vk.openButton")}
                      aria-label={t("vk.openButton")}
                      onClick={() =>
                        onOpenVirtualKeyboard({
                          title: t("onboarding.step3.inputLabel"),
                          initialValue: sourceInput,
                          placeholder: t("onboarding.step3.placeholder"),
                          onSubmit: (val) => setSourceInput(val)
                        })
                      }
                    >
                      <Keyboard size={15} strokeWidth={1.75} />
                    </button>
                  )}
                  <button
                    type="submit"
                    className="ps-btn ps-btn-primary"
                    disabled={!sourceInput.trim() || connectingSource}
                  >
                    {connectingSource
                      ? t("onboarding.step3.connecting")
                      : t("onboarding.step3.connectBtn")}
                  </button>
                </div>
              </form>

              {sourceFeedback && (
                <div
                  className={`ps-onboarding-feedback ${sourceFeedback.tone}`}
                  role={sourceFeedback.tone === "error" ? "alert" : "status"}
                >
                  {sourceFeedback.tone === "success" && (
                    <Check size={14} strokeWidth={2.2} />
                  )}
                  <span>{sourceFeedback.text}</span>
                </div>
              )}

              {sourcesCount > 0 && (
                <div className="ps-onboarding-sources-summary">
                  <span>
                    {sourcesCount} {t("onboarding.step3.connectedCount")}
                  </span>
                  <span className="ps-onboarding-sources-hint">
                    {t("onboarding.step3.readyHint")}
                  </span>
                </div>
              )}

              <LanPeersStrip
                open={open && step === 2}
                compact
                lang={effectiveLang}
                onConnected={onSourcesChanged}
                onNotify={onNotify}
              />
            </div>
          )}
        </div>

        <div className="ps-onboarding-footer">
          <div className="ps-onboarding-footer-left">
            {step > 0 ? (
              <button
                type="button"
                className="ps-btn ps-btn-ghost"
                onClick={goPrevStep}
              >
                <ArrowLeft size={15} strokeWidth={1.8} />
                <span>{t("onboarding.back")}</span>
              </button>
            ) : (
              <button
                type="button"
                className="ps-btn ps-btn-ghost"
                onClick={() => finishAndClose(false)}
              >
                {t("onboarding.skip")}
              </button>
            )}
          </div>

          <div className="ps-onboarding-footer-right">
            {step < TOTAL_STEPS - 1 ? (
              <button
                type="button"
                className="ps-btn ps-btn-primary"
                onClick={goNextOrFinish}
              >
                <span>{t("onboarding.next")}</span>
                <ArrowRight size={15} strokeWidth={1.9} />
              </button>
            ) : (
              <button
                type="button"
                className="ps-btn ps-btn-primary"
                onClick={() => finishAndClose(true)}
              >
                <Check size={15} strokeWidth={2.2} />
                <span>{t("onboarding.finish")}</span>
              </button>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
