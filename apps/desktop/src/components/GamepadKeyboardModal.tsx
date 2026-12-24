import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ArrowUp, Check, Delete, Keyboard, Space, Trash2, X } from "lucide-react";
import { triggerGamepadHaptic } from "../utils/haptics";
import { createTranslator, type ResolvedUiLanguage } from "../utils/i18n";
import { playBackTick, playConfirmChime, playFocusTick } from "../utils/sound";
import type { LocalOverlayHandlers } from "./HomeView";

export interface VirtualKeyboardConfig {
  title?: string;
  initialValue: string;
  placeholder?: string;
  onSubmit: (value: string) => void;
}

type KeyboardLayoutId = "en" | "ru" | "num";

interface GamepadKeyboardModalProps {
  config: VirtualKeyboardConfig | null;
  lang: ResolvedUiLanguage;
  onRegisterLocalOverlay: (handlers: LocalOverlayHandlers | null) => void;
  onClose: () => void;
}

interface KeyCell {
  id: string;
  label: string;
  kind: "chip" | "char" | "action";
  value?: string;
  action?: "shift" | "layout" | "layout_ru" | "space" | "delete" | "clear" | "cancel" | "done";
  wide?: boolean;
  primary?: boolean;
}

const LAYOUT_ORDER: readonly KeyboardLayoutId[] = ["en", "ru", "num"];

const QUICK_CHIPS: readonly string[] = [
  "https://",
  ".json",
  "magnet:?",
  "iroh:",
  ".com",
  "192.168."
];

const EN_ROWS: readonly (readonly string[])[] = [
  ["q", "w", "e", "r", "t", "y", "u", "i", "o", "p"],
  ["a", "s", "d", "f", "g", "h", "j", "k", "l", "-"],
  ["z", "x", "c", "v", "b", "n", "m", ".", "/", ":"]
];

const RU_ROWS: readonly (readonly string[])[] = [
  ["й", "ц", "у", "к", "е", "н", "г", "ш", "щ", "з", "х"],
  ["ф", "ы", "в", "а", "п", "р", "о", "л", "д", "ж", "э"],
  ["я", "ч", "с", "м", "и", "т", "ь", "б", "ю", ".", "ъ"]
];

const NUM_ROWS: readonly (readonly string[])[] = [
  ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"],
  ["-", "/", ":", ";", "(", ")", "$", "&", "@", '"'],
  [".", ",", "?", "!", "_", "+", "=", "#", "%", "~"]
];

export function GamepadKeyboardModal({
  config,
  lang,
  onRegisterLocalOverlay,
  onClose
}: GamepadKeyboardModalProps) {
  const t = createTranslator(lang);
  const [value, setValue] = useState("");
  const [layout, setLayout] = useState<KeyboardLayoutId>(
    lang === "ru" ? "ru" : "en"
  );
  const [shifted, setShifted] = useState(false);
  const [focusRow, setFocusRow] = useState(1);
  const [focusCol, setFocusCol] = useState(0);

  const open = config !== null;

  useEffect(() => {
    if (!config) {
      return;
    }
    setValue(config.initialValue ?? "");
    setLayout(lang === "ru" ? "ru" : "en");
    setShifted(false);
    setFocusRow(1);
    setFocusCol(0);
    if (typeof document !== "undefined" && document.activeElement instanceof HTMLElement) {
      document.activeElement.blur();
    }
  }, [config, lang]);

  const rows = useMemo<KeyCell[][]>(() => {
    const chipRow: KeyCell[] = QUICK_CHIPS.map((chip) => ({
      id: `chip:${chip}`,
      label: chip,
      kind: "chip",
      value: chip
    }));

    const sourceRows =
      layout === "en" ? EN_ROWS : layout === "ru" ? RU_ROWS : NUM_ROWS;

    const charRows: KeyCell[][] = sourceRows.map((row, rIdx) =>
      row.map((ch, cIdx) => {
        const display =
          shifted && layout !== "num" ? ch.toLocaleUpperCase() : ch;
        return {
          id: `char:${layout}:${rIdx}:${cIdx}`,
          label: display,
          kind: "char",
          value: display
        };
      })
    );

    const nextLayoutLabel =
      layout === "en"
        ? t("vk.layoutRu")
        : layout === "ru"
        ? t("vk.layoutNum")
        : t("vk.layoutEn");

    const actionRow: KeyCell[] = [
      {
        id: "act:shift",
        label: layout === "num" ? "ABC" : t("vk.shift"),
        kind: "action",
        action: layout === "num" ? "layout" : "shift"
      },
      {
        id: "act:layout",
        label: layout === "num" ? t("vk.layoutRu") : nextLayoutLabel,
        kind: "action",
        action: layout === "num" ? "layout_ru" : "layout"
      },
      {
        id: "act:space",
        label: t("vk.space"),
        kind: "action",
        action: "space",
        wide: true
      },
      {
        id: "act:delete",
        label: t("vk.delete"),
        kind: "action",
        action: "delete"
      },
      {
        id: "act:clear",
        label: t("vk.clear"),
        kind: "action",
        action: "clear"
      },
      {
        id: "act:cancel",
        label: t("common.cancel"),
        kind: "action",
        action: "cancel"
      },
      {
        id: "act:done",
        label: t("vk.done"),
        kind: "action",
        action: "done",
        primary: true
      }
    ];

    return [chipRow, ...charRows, actionRow];
  }, [layout, shifted, lang]);

  useEffect(() => {
    setFocusRow((prevRow) => Math.max(0, Math.min(rows.length - 1, prevRow)));
    setFocusCol((prevCol) => {
      const targetRow = rows[Math.max(0, Math.min(rows.length - 1, focusRow))] ?? rows[0];
      return Math.max(0, Math.min((targetRow?.length ?? 1) - 1, prevCol));
    });
  }, [rows, focusRow]);

  const cycleLayout = useCallback((delta: number) => {
    setLayout((prev) => {
      const idx = LAYOUT_ORDER.indexOf(prev);
      const nextIdx = (idx + delta + LAYOUT_ORDER.length) % LAYOUT_ORDER.length;
      return LAYOUT_ORDER[nextIdx];
    });
    setShifted(false);
    playFocusTick();
    triggerGamepadHaptic("nav");
  }, []);

  const appendText = useCallback((text: string) => {
    setValue((prev) => prev + text);
    playFocusTick();
    triggerGamepadHaptic("nav");
  }, []);

  const deleteLastChar = useCallback(() => {
    setValue((prev) => prev.slice(0, -1));
    playBackTick();
    triggerGamepadHaptic("nav");
  }, []);

  const insertSpace = useCallback(() => {
    setValue((prev) => prev + " ");
    playFocusTick();
    triggerGamepadHaptic("nav");
  }, []);

  const handleSubmit = useCallback(() => {
    if (!config) {
      return;
    }
    playConfirmChime();
    triggerGamepadHaptic("confirm");
    const submitted = value;
    onClose();
    config.onSubmit(submitted);
  }, [config, value, onClose]);

  const handleCancel = useCallback(() => {
    playBackTick();
    triggerGamepadHaptic("nav");
    onClose();
  }, [onClose]);

  const activateCell = useCallback(
    (cell: KeyCell) => {
      if (cell.kind === "chip" && cell.value) {
        appendText(cell.value);
        return;
      }
      if (cell.kind === "char" && cell.value) {
        appendText(cell.value);
        if (shifted) {
          setShifted(false);
        }
        return;
      }
      switch (cell.action) {
        case "shift":
          setShifted((prev) => !prev);
          playFocusTick();
          triggerGamepadHaptic("nav");
          break;
        case "layout":
          cycleLayout(1);
          break;
        case "layout_ru":
          setLayout("ru");
          setShifted(false);
          playFocusTick();
          triggerGamepadHaptic("nav");
          break;
        case "space":
          insertSpace();
          break;
        case "delete":
          deleteLastChar();
          break;
        case "clear":
          setValue("");
          playBackTick();
          triggerGamepadHaptic("nav");
          break;
        case "cancel":
          handleCancel();
          break;
        case "done":
          handleSubmit();
          break;
      }
    },
    [
      appendText,
      shifted,
      cycleLayout,
      insertSpace,
      deleteLastChar,
      handleCancel,
      handleSubmit
    ]
  );

  const moveHorizontal = useCallback(
    (delta: number) => {
      const currentRow = rows[focusRow];
      if (!currentRow || currentRow.length === 0) {
        return;
      }
      const nextCol =
        (focusCol + delta + currentRow.length) % currentRow.length;
      setFocusCol(nextCol);
      playFocusTick();
      triggerGamepadHaptic("nav");
    },
    [rows, focusRow, focusCol]
  );

  const moveVertical = useCallback(
    (delta: number) => {
      if (rows.length === 0) {
        return;
      }
      const nextRow = (focusRow + delta + rows.length) % rows.length;
      const currentRowLen = Math.max(1, rows[focusRow]?.length ?? 1);
      const nextRowLen = Math.max(1, rows[nextRow]?.length ?? 1);
      const ratio = currentRowLen > 1 ? focusCol / (currentRowLen - 1) : 0;
      const mappedCol = Math.round(ratio * (nextRowLen - 1));
      setFocusRow(nextRow);
      setFocusCol(Math.max(0, Math.min(nextRowLen - 1, mappedCol)));
      playFocusTick();
      triggerGamepadHaptic("nav");
    },
    [rows, focusRow, focusCol]
  );

  const confirmFocused = useCallback(() => {
    const cell = rows[focusRow]?.[focusCol];
    if (cell) {
      activateCell(cell);
    }
  }, [rows, focusRow, focusCol, activateCell]);

  const handlersRef = useRef<LocalOverlayHandlers>({
    dismiss: () => {}
  });
  handlersRef.current = {
    dismiss: handleCancel,
    onPrev: () => moveHorizontal(-1),
    onNext: () => moveHorizontal(1),
    onUp: () => moveVertical(-1),
    onDown: () => moveVertical(1),
    onConfirm: confirmFocused,
    onSecondary: deleteLastChar,
    onTertiary: insertSpace,
    onPrevTab: () => cycleLayout(-1),
    onNextTab: () => cycleLayout(1)
  };

  useEffect(() => {
    if (!open) {
      return;
    }
    onRegisterLocalOverlay({
      dismiss: () => handlersRef.current.dismiss(),
      onPrev: () => handlersRef.current.onPrev?.(),
      onNext: () => handlersRef.current.onNext?.(),
      onUp: () => handlersRef.current.onUp?.(),
      onDown: () => handlersRef.current.onDown?.(),
      onConfirm: () => handlersRef.current.onConfirm?.(),
      onSecondary: () => handlersRef.current.onSecondary?.(),
      onTertiary: () => handlersRef.current.onTertiary?.(),
      onPrevTab: () => handlersRef.current.onPrevTab?.(),
      onNextTab: () => handlersRef.current.onNextTab?.()
    });
    return () => {
      onRegisterLocalOverlay(null);
    };
  }, [open, onRegisterLocalOverlay]);

  useEffect(() => {
    if (!open) {
      return;
    }
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        handlersRef.current.dismiss();
      } else if (event.key === "ArrowLeft") {
        event.preventDefault();
        event.stopPropagation();
        handlersRef.current.onPrev?.();
      } else if (event.key === "ArrowRight") {
        event.preventDefault();
        event.stopPropagation();
        handlersRef.current.onNext?.();
      } else if (event.key === "ArrowUp") {
        event.preventDefault();
        event.stopPropagation();
        handlersRef.current.onUp?.();
      } else if (event.key === "ArrowDown") {
        event.preventDefault();
        event.stopPropagation();
        handlersRef.current.onDown?.();
      } else if (event.key === "Enter") {
        event.preventDefault();
        event.stopPropagation();
        if (event.metaKey || event.ctrlKey) {
          handleSubmit();
        } else {
          handlersRef.current.onConfirm?.();
        }
      } else if (event.key === "Backspace") {
        event.preventDefault();
        event.stopPropagation();
        handlersRef.current.onSecondary?.();
      } else if (event.key === " ") {
        event.preventDefault();
        event.stopPropagation();
        handlersRef.current.onTertiary?.();
      } else if (event.key === "Tab") {
        event.preventDefault();
        event.stopPropagation();
        if (event.shiftKey) {
          handlersRef.current.onPrevTab?.();
        } else {
          handlersRef.current.onNextTab?.();
        }
      }
    };
    window.addEventListener("keydown", handleKeyDown, true);
    return () => window.removeEventListener("keydown", handleKeyDown, true);
  }, [open, handleSubmit]);

  if (!config) {
    return null;
  }

  return (
    <div
      className="ps-modal-backdrop ps-vk-backdrop"
      onClick={handleCancel}
      role="presentation"
    >
      <div
        className="ps-modal ps-vk-modal"
        role="dialog"
        aria-modal="true"
        aria-label={config.title || t("vk.title")}
        onClick={(event) => event.stopPropagation()}
      >
        <div className="ps-vk-header">
          <div className="ps-vk-title-wrap">
            <Keyboard size={18} strokeWidth={1.75} />
            <h2 className="ps-vk-title">{config.title || t("vk.title")}</h2>
          </div>

          <div className="ps-vk-layout-tabs" role="tablist" aria-label={t("vk.hintLayout")}>
            {LAYOUT_ORDER.map((id) => {
              const label =
                id === "en"
                  ? t("vk.layoutEn")
                  : id === "ru"
                  ? t("vk.layoutRu")
                  : t("vk.layoutNum");
              return (
                <button
                  key={id}
                  type="button"
                  role="tab"
                  aria-selected={layout === id}
                  className={`ps-vk-layout-pill ${layout === id ? "active" : ""}`}
                  onClick={() => {
                    setLayout(id);
                    setShifted(false);
                    playFocusTick();
                    triggerGamepadHaptic("nav");
                  }}
                >
                  {label}
                </button>
              );
            })}
          </div>

          <button
            type="button"
            className="ps-icon-btn"
            style={{ width: 32, height: 32 }}
            onClick={handleCancel}
            aria-label={t("common.close")}
          >
            <X size={15} />
          </button>
        </div>

        <div className="ps-vk-preview-box" aria-live="polite">
          <span className={`ps-vk-preview-text ${value ? "" : "empty"}`}>
            {value || config.placeholder || t("vk.placeholder")}
          </span>
          <span className="ps-vk-caret" aria-hidden="true" />
        </div>

        <div className="ps-vk-body">
          <div className="ps-vk-section-label">{t("vk.quickChips")}</div>
          <div className="ps-vk-chips-row">
            {rows[0].map((cell, cIdx) => {
              const focused = focusRow === 0 && focusCol === cIdx;
              return (
                <button
                  key={cell.id}
                  type="button"
                  className={`ps-vk-chip ${focused ? "focused" : ""}`}
                  onMouseEnter={() => {
                    setFocusRow(0);
                    setFocusCol(cIdx);
                  }}
                  onClick={() => activateCell(cell)}
                >
                  {cell.label}
                </button>
              );
            })}
          </div>

          <div className="ps-vk-keys-grid">
            {rows.slice(1, 4).map((row, offsetIdx) => {
              const rIdx = offsetIdx + 1;
              return (
                <div
                  key={`row-${layout}-${rIdx}`}
                  className="ps-vk-key-row"
                  style={{
                    gridTemplateColumns: `repeat(${row.length}, minmax(0, 1fr))`
                  }}
                >
                  {row.map((cell, cIdx) => {
                    const focused = focusRow === rIdx && focusCol === cIdx;
                    return (
                      <button
                        key={cell.id}
                        type="button"
                        className={`ps-vk-key ${focused ? "focused" : ""}`}
                        onMouseEnter={() => {
                          setFocusRow(rIdx);
                          setFocusCol(cIdx);
                        }}
                        onClick={() => activateCell(cell)}
                      >
                        {cell.label}
                      </button>
                    );
                  })}
                </div>
              );
            })}
          </div>

          <div className="ps-vk-actions-row">
            {rows[4].map((cell, cIdx) => {
              const focused = focusRow === 4 && focusCol === cIdx;
              const shiftActive = cell.action === "shift" && shifted;
              return (
                <button
                  key={cell.id}
                  type="button"
                  className={`ps-vk-action-key ${cell.wide ? "wide" : ""} ${
                    cell.primary ? "primary" : ""
                  } ${shiftActive ? "active" : ""} ${focused ? "focused" : ""}`}
                  onMouseEnter={() => {
                    setFocusRow(4);
                    setFocusCol(cIdx);
                  }}
                  onClick={() => activateCell(cell)}
                >
                  {cell.action === "shift" && <ArrowUp size={14} />}
                  {cell.action === "space" && <Space size={14} />}
                  {cell.action === "delete" && <Delete size={14} />}
                  {cell.action === "clear" && <Trash2 size={14} />}
                  {cell.action === "done" && <Check size={14} />}
                  <span>{cell.label}</span>
                </button>
              );
            })}
          </div>
        </div>

        <div className="ps-vk-footer" aria-hidden="true">
          <span className="ps-vk-hint">
            <kbd className="ps-cmd-kbd">X</kbd>
            <kbd className="ps-cmd-kbd">Enter</kbd>
            <span>{t("vk.hintType")}</span>
          </span>
          <span className="ps-vk-hint">
            <kbd className="ps-cmd-kbd">Square</kbd>
            <kbd className="ps-cmd-kbd">Bksp</kbd>
            <span>{t("vk.hintDelete")}</span>
          </span>
          <span className="ps-vk-hint">
            <kbd className="ps-cmd-kbd">Triangle</kbd>
            <kbd className="ps-cmd-kbd">Space</kbd>
            <span>{t("vk.hintSpace")}</span>
          </span>
          <span className="ps-vk-hint">
            <kbd className="ps-cmd-kbd">L1</kbd>
            <kbd className="ps-cmd-kbd">R1</kbd>
            <span>{t("vk.hintLayout")}</span>
          </span>
          <span className="ps-vk-hint">
            <kbd className="ps-cmd-kbd">O</kbd>
            <kbd className="ps-cmd-kbd">Esc</kbd>
            <span>{t("vk.hintCancel")}</span>
          </span>
        </div>
      </div>
    </div>
  );
}
