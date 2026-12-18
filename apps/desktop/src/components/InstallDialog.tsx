import { useEffect, useState } from "react";
import { AlertTriangle, Check, Download, HardDrive, X } from "lucide-react";
import type { LibraryFolderView } from "../types/opendepot";
import { formatBytes } from "../utils/format";

export interface InstallDialogTarget {
  sourceId: string;
  gameId: string;
  title: string;
  version: string;
  sizeBytes: number;
}

interface InstallDialogProps {
  target: InstallDialogTarget | null;
  folders: LibraryFolderView[];
  onClose: () => void;
  onConfirm: (
    sourceId: string,
    gameId: string,
    folderId: string | null
  ) => Promise<boolean>;
}

export function InstallDialog({
  target,
  folders,
  onClose,
  onConfirm
}: InstallDialogProps) {
  const [selectedFolderId, setSelectedFolderId] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (!target) {
      return;
    }
    const defaultFolder = folders.find((f) => f.is_default) ?? folders[0] ?? null;
    setSelectedFolderId(defaultFolder ? defaultFolder.folder_id : null);
  }, [target]);

  useEffect(() => {
    if (!target || folders.length === 0) {
      return;
    }
    if (
      selectedFolderId &&
      !folders.some((f) => f.folder_id === selectedFolderId)
    ) {
      const defaultFolder = folders.find((f) => f.is_default) ?? folders[0] ?? null;
      setSelectedFolderId(defaultFolder ? defaultFolder.folder_id : null);
    }
  }, [folders, selectedFolderId, target]);

  if (!target) {
    return null;
  }

  const chosenFolder = folders.find((f) => f.folder_id === selectedFolderId) ?? null;
  const insufficientSpace =
    chosenFolder !== null && chosenFolder.free_bytes < target.sizeBytes;

  const handleInstall = async () => {
    setSubmitting(true);
    try {
      const started = await onConfirm(target.sourceId, target.gameId, selectedFolderId);
      if (started) {
        onClose();
      }
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="ps-modal-backdrop" onClick={onClose}>
      <div
        className="ps-modal narrow"
        onClick={(event) => event.stopPropagation()}
        role="dialog"
        aria-modal="true"
        aria-label={`Install ${target.title}`}
      >
        <div className="ps-modal-header">
          <div>
            <h2 style={{ margin: 0, fontSize: 20, fontWeight: 800 }}>
              Install {target.title}
            </h2>
            <div style={{ fontSize: 13, color: "#8fa3bf", marginTop: 4 }}>
              Version {target.version}, required disk space {formatBytes(target.sizeBytes)}
            </div>
          </div>
          <button
            type="button"
            className="ps-icon-btn"
            onClick={onClose}
            aria-label="Close install dialog"
          >
            <X size={17} />
          </button>
        </div>

        <div className="ps-modal-body" style={{ display: "flex", flexDirection: "column", gap: 14 }}>
          <div className="ps-label">Choose Installation Drive</div>

          {folders.length === 0 ? (
            <div className="ps-glass-card" style={{ padding: 16 }}>
              <div style={{ fontSize: 13.5, color: "#cbd5e1" }}>
                Game will install to your default Peerdeck directory. You can add more drives in Storage.
              </div>
            </div>
          ) : (
            <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
              {folders.map((folder) => {
                const selected = folder.folder_id === selectedFolderId;
                const enough = folder.free_bytes >= target.sizeBytes;
                const peerPct =
                  folder.total_bytes > 0
                    ? (folder.peerdeck_bytes / folder.total_bytes) * 100
                    : 0;
                const otherPct =
                  folder.total_bytes > 0
                    ? (folder.other_bytes / folder.total_bytes) * 100
                    : 0;

                return (
                  <button
                    key={folder.folder_id}
                    type="button"
                    className={`ps-drive-card ${selected ? "selected" : ""}`}
                    style={{
                      textAlign: "left",
                      opacity: enough ? 1 : 0.65,
                      padding: 15
                    }}
                    onClick={() => setSelectedFolderId(folder.folder_id)}
                  >
                    <div
                      style={{
                        display: "flex",
                        alignItems: "center",
                        justifyContent: "space-between",
                        gap: 10
                      }}
                    >
                      <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
                        <HardDrive size={18} color={selected ? "#38bdf8" : "#94a3b8"} />
                        <div>
                          <div style={{ fontWeight: 700, fontSize: 14.5 }}>
                            {folder.label}
                          </div>
                          <div className="ps-mono" style={{ color: "#8fa3bf", fontSize: 11.5 }}>
                            {folder.path}
                          </div>
                        </div>
                      </div>
                      <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                        {folder.is_default && (
                          <span className="ps-pill cyan">Default</span>
                        )}
                        {selected && (
                          <span
                            style={{
                              width: 24,
                              height: 24,
                              borderRadius: 999,
                              background: "#38bdf8",
                              color: "#050914",
                              display: "grid",
                              placeItems: "center"
                            }}
                          >
                            <Check size={14} />
                          </span>
                        )}
                      </div>
                    </div>

                    <div className="ps-capacity-bar">
                      <div
                        className="ps-cap-peerdeck"
                        style={{ width: `${Math.min(100, peerPct)}%` }}
                      />
                      <div
                        className="ps-cap-other"
                        style={{ width: `${Math.min(100 - peerPct, otherPct)}%` }}
                      />
                    </div>

                    <div
                      style={{
                        display: "flex",
                        justifyContent: "space-between",
                        fontSize: 12.5,
                        color: enough ? "#a7f3d0" : "#fecdd3"
                      }}
                    >
                      <span>Free space: {formatBytes(folder.free_bytes)}</span>
                      <span>
                        {enough
                          ? `${formatBytes(folder.free_bytes - target.sizeBytes)} remaining after install`
                          : "Insufficient free space"}
                      </span>
                    </div>
                  </button>
                );
              })}
            </div>
          )}

          {insufficientSpace && (
            <div className="ps-revoked-alert">
              <AlertTriangle size={18} style={{ flexShrink: 0, marginTop: 2 }} />
              <span>
                The selected drive does not have enough free space for {target.title}. Pick another drive or free up {formatBytes(target.sizeBytes - (chosenFolder?.free_bytes ?? 0))}.
              </span>
            </div>
          )}
        </div>

        <div className="ps-modal-footer">
          <button type="button" className="ps-btn" onClick={onClose}>
            Cancel
          </button>
          <button
            type="button"
            className="ps-btn ps-btn-primary"
            onClick={handleInstall}
            disabled={submitting || insufficientSpace}
          >
            <Download size={16} />
            <span>{submitting ? "Starting..." : "Start Install"}</span>
          </button>
        </div>
      </div>
    </div>
  );
}
