import { useEffect, useState } from "react";
import { AlertTriangle, Check, Download, HardDrive, X } from "lucide-react";
import * as api from "../api/client";
import type { DiskSpaceCheckView, LibraryFolderView } from "../types/opendepot";
import { formatBytes } from "../utils/format";

export interface InstallDialogTarget {
  kind?: "peerdeck" | "external";
  sourceId: string;
  gameId: string;
  downloadKey?: string;
  uriIndex?: number;
  onlyFiles?: number[] | null;
  title: string;
  version: string;
  sizeBytes: number;
  needsExtractionHeadroom?: boolean;
}

interface InstallDialogProps {
  target: InstallDialogTarget | null;
  folders: LibraryFolderView[];
  onClose: () => void;
  onConfirm: (
    target: InstallDialogTarget,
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
  const [diskCheck, setDiskCheck] = useState<DiskSpaceCheckView | null>(null);

  useEffect(() => {
    if (!target) {
      setDiskCheck(null);
      return;
    }
    const defaultFolder = folders.find((f) => f.is_default) ?? folders[0] ?? null;
    setSelectedFolderId(defaultFolder ? defaultFolder.folder_id : null);
  }, [target, folders]);

  useEffect(() => {
    if (!target) {
      return;
    }
    const targetFolder =
      folders.find((f) => f.folder_id === selectedFolderId) ??
      folders.find((f) => f.is_default) ??
      folders[0] ??
      null;
    const targetDir = targetFolder?.path ?? "";
    let active = true;
    api
      .checkInstallDiskSpace(
        targetDir,
        target.sizeBytes,
        Boolean(target.needsExtractionHeadroom)
      )
      .then((res) => {
        if (active) {
          setDiskCheck(res);
        }
      })
      .catch(() => {
        if (active) {
          setDiskCheck(null);
        }
      });
    return () => {
      active = false;
    };
  }, [target, selectedFolderId, folders]);

  if (!target) {
    return null;
  }

  const chosenFolder = folders.find((f) => f.folder_id === selectedFolderId) ?? null;
  const knownSize = target.sizeBytes > 0;
  const effectiveFreeBytes = diskCheck?.free_bytes ?? chosenFolder?.free_bytes ?? 0;
  const diskSufficient =
    diskCheck !== null ? (diskCheck.sufficient ?? diskCheck.has_enough_space) : true;
  const insufficientSpace =
    diskCheck !== null
      ? !diskSufficient
      : knownSize && chosenFolder !== null && chosenFolder.free_bytes < target.sizeBytes;
  const remainingAfterInstall =
    knownSize && effectiveFreeBytes >= target.sizeBytes
      ? effectiveFreeBytes - target.sizeBytes
      : null;

  const handleInstall = async () => {
    setSubmitting(true);
    try {
      const started = await onConfirm(target, selectedFolderId);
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
        aria-label={`Download ${target.title}`}
      >
        <div className="ps-modal-header">
          <div>
            <h2 className="ps-modal-title">{target.title}</h2>
            <div className="ps-modal-subtitle">
              {knownSize
                ? `Choose drive, required space ${formatBytes(target.sizeBytes)}`
                : "Choose installation drive"}
            </div>
          </div>
          <button
            type="button"
            className="ps-icon-btn"
            onClick={onClose}
            aria-label="Close drive picker"
          >
            <X size={17} />
          </button>
        </div>

        <div className="ps-modal-body" style={{ display: "flex", flexDirection: "column", gap: 12 }}>
          {folders.map((folder) => {
            const selected = folder.folder_id === selectedFolderId;
            const enough = !knownSize || folder.free_bytes >= target.sizeBytes;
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
                className={`ps-drive-option ${selected ? "selected" : ""}`}
                style={{ opacity: enough ? 1 : 0.6 }}
                onClick={() => setSelectedFolderId(folder.folder_id)}
              >
                <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 10 }}>
                  <div style={{ display: "flex", alignItems: "center", gap: 10, minWidth: 0 }}>
                    <HardDrive size={17} color={selected ? "#ffffff" : "rgba(255,255,255,0.55)"} />
                    <div style={{ minWidth: 0 }}>
                      <div style={{ fontSize: 14.5, fontWeight: 500 }}>{folder.label}</div>
                      <div className="ps-mono" style={{ fontSize: 11.5, color: "var(--ps-text-muted)", marginTop: 2 }}>
                        {folder.path}
                      </div>
                    </div>
                  </div>
                  {selected && (
                    <span
                      style={{
                        width: 22,
                        height: 22,
                        borderRadius: 999,
                        background: "#ffffff",
                        color: "#0a0b0e",
                        display: "grid",
                        placeItems: "center",
                        flexShrink: 0
                      }}
                    >
                      <Check size={13} />
                    </span>
                  )}
                </div>

                <div className="ps-capacity-track">
                  <div
                    className="ps-capacity-peerdeck"
                    style={{ width: `${Math.min(100, peerPct)}%` }}
                  />
                  <div
                    className="ps-capacity-other"
                    style={{ width: `${Math.min(100 - peerPct, otherPct)}%` }}
                  />
                </div>

                <div style={{ display: "flex", justifyContent: "space-between", fontSize: 12, color: enough ? "var(--ps-text-secondary)" : "var(--ps-danger-text)" }}>
                  <span>{formatBytes(folder.free_bytes)} free</span>
                  <span>
                    {!knownSize
                      ? `${formatBytes(folder.total_bytes)} total`
                      : enough
                        ? `${formatBytes(folder.free_bytes - target.sizeBytes)} remaining`
                        : "Insufficient space"}
                  </span>
                </div>
              </button>
            );
          })}

          {remainingAfterInstall !== null && (
            <div className="ps-disk-check-summary">
              <span>Free space after install</span>
              <span>{formatBytes(remainingAfterInstall)}</span>
            </div>
          )}

          {diskCheck?.warning_message ? (
            <div className={diskSufficient ? "ps-alert-warn" : "ps-alert-danger"}>
              <AlertTriangle size={16} style={{ flexShrink: 0, marginTop: 2 }} />
              <span>{diskCheck.warning_message}</span>
            </div>
          ) : insufficientSpace ? (
            <div className="ps-alert-danger">
              <AlertTriangle size={16} style={{ flexShrink: 0, marginTop: 2 }} />
              <span>
                Not enough free space on this drive. Choose another drive or free up{" "}
                {formatBytes(target.sizeBytes - effectiveFreeBytes)}.
              </span>
            </div>
          ) : null}
        </div>

        <div className="ps-modal-footer">
          <button type="button" className="ps-btn ps-btn-ghost" onClick={onClose}>
            Cancel
          </button>
          <button
            type="button"
            className="ps-btn ps-btn-primary"
            onClick={handleInstall}
            disabled={submitting || insufficientSpace}
          >
            <Download size={15} />
            <span>{submitting ? "Starting..." : "Download"}</span>
          </button>
        </div>
      </div>
    </div>
  );
}
