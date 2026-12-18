import { useEffect, useRef, useState } from "react";
import { GripHorizontal, Maximize2, Minimize2, Pin, Save, X } from "lucide-react";

interface FloatingNotesWidgetProps {
  gameTitle: string;
  notes: string;
  onSaveNotes: (nextNotes: string) => Promise<void>;
  onClose: () => void;
}

export function FloatingNotesWidget({
  gameTitle,
  notes,
  onSaveNotes,
  onClose
}: FloatingNotesWidgetProps) {
  const [draft, setDraft] = useState(notes);
  const [saving, setSaving] = useState(false);
  const [minimized, setMinimized] = useState(false);
  const minimizedRef = useRef(minimized);
  minimizedRef.current = minimized;
  const [position, setPosition] = useState({ x: 32, y: 96 });
  const dragRef = useRef<{
    active: boolean;
    offsetX: number;
    offsetY: number;
  }>({ active: false, offsetX: 0, offsetY: 0 });

  const clampY = (y: number, isMinimized: boolean) => {
    const reservedHeight = isMinimized ? 64 : 296;
    const maxY = Math.max(74, window.innerHeight - reservedHeight);
    return Math.max(74, Math.min(maxY, y));
  };

  useEffect(() => {
    setDraft(notes);
  }, [notes]);

  useEffect(() => {
    const onMove = (event: MouseEvent) => {
      if (!dragRef.current.active) {
        return;
      }
      const nextX = Math.max(
        12,
        Math.min(Math.max(12, window.innerWidth - 360), event.clientX - dragRef.current.offsetX)
      );
      const nextY = clampY(
        event.clientY - dragRef.current.offsetY,
        minimizedRef.current
      );
      setPosition({ x: nextX, y: nextY });
    };

    const onUp = () => {
      dragRef.current.active = false;
    };

    const onResize = () => {
      setPosition((prev) => ({
        x: Math.max(12, Math.min(Math.max(12, window.innerWidth - 360), prev.x)),
        y: clampY(prev.y, minimizedRef.current)
      }));
    };

    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
    window.addEventListener("resize", onResize);
    return () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
      window.removeEventListener("resize", onResize);
    };
  }, []);

  const startDrag = (event: React.MouseEvent<HTMLDivElement>) => {
    if ((event.target as HTMLElement).closest("button")) {
      return;
    }
    dragRef.current = {
      active: true,
      offsetX: event.clientX - position.x,
      offsetY: event.clientY - position.y
    };
  };

  const handleSave = async () => {
    setSaving(true);
    try {
      await onSaveNotes(draft);
    } finally {
      setSaving(false);
    }
  };

  return (
    <div
      className="ps-floating-notes"
      style={{ left: position.x, top: position.y }}
      role="dialog"
      aria-label={`Pinned notes for ${gameTitle}`}
    >
      <div className="ps-floating-notes-header" onMouseDown={startDrag}>
        <div style={{ display: "flex", alignItems: "center", gap: 8, minWidth: 0 }}>
          <GripHorizontal size={15} color="rgba(255,255,255,0.45)" />
          <Pin size={13} color="#ffffff" />
          <span
            style={{
              fontSize: 13.5,
              fontWeight: 500,
              overflow: "hidden",
              textOverflow: "ellipsis",
              whiteSpace: "nowrap"
            }}
          >
            {gameTitle} Notes
          </span>
        </div>
        <div style={{ display: "flex", alignItems: "center", gap: 4 }}>
          <button
            type="button"
            className="ps-icon-btn"
            style={{ width: 26, height: 26 }}
            onClick={() => {
              setMinimized((prev) => {
                const next = !prev;
                if (!next) {
                  setPosition((pos) => ({
                    x: pos.x,
                    y: clampY(pos.y, false)
                  }));
                }
                return next;
              });
            }}
            aria-label={minimized ? "Expand notes" : "Minimize notes"}
          >
            {minimized ? <Maximize2 size={12} /> : <Minimize2 size={12} />}
          </button>
          <button
            type="button"
            className="ps-icon-btn"
            style={{ width: 26, height: 26 }}
            onClick={onClose}
            aria-label="Unpin notes"
          >
            <X size={13} />
          </button>
        </div>
      </div>

      {!minimized && (
        <div style={{ padding: 12, display: "flex", flexDirection: "column", gap: 10 }}>
          <textarea
            className="ps-textarea"
            style={{ minHeight: 165, fontSize: 13 }}
            value={draft}
            onChange={(event) => setDraft(event.target.value)}
            placeholder="Write walkthrough reminders, build orders, or co-op goals..."
          />
          <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
            <span style={{ fontSize: 11.5, color: "var(--ps-text-muted)" }}>
              Markdown supported
            </span>
            <button
              type="button"
              className="ps-btn ps-btn-primary ps-btn-sm"
              onClick={handleSave}
              disabled={saving}
            >
              <Save size={13} />
              <span>{saving ? "Saving..." : "Save"}</span>
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
