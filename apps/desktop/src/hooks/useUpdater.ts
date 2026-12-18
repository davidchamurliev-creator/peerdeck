import { useCallback, useEffect, useRef, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { relaunch } from "@tauri-apps/plugin-process";
import { check, type DownloadEvent, type Update } from "@tauri-apps/plugin-updater";
import { isTauriRuntime } from "../api/client";

export type UpdaterStatus =
  | "idle"
  | "checking"
  | "available"
  | "downloading"
  | "up_to_date"
  | "error";

export interface UpdaterController {
  status: UpdaterStatus;
  currentVersion: string;
  availableVersion: string | null;
  releaseNotes: string | null;
  progressPercent: number | null;
  errorMessage: string | null;
  checkForUpdates: (silent?: boolean) => Promise<void>;
  installUpdate: () => Promise<void>;
}

export function useUpdater(): UpdaterController {
  const [status, setStatus] = useState<UpdaterStatus>("idle");
  const [currentVersion, setCurrentVersion] = useState("0.3.1");
  const [availableVersion, setAvailableVersion] = useState<string | null>(null);
  const [releaseNotes, setReleaseNotes] = useState<string | null>(null);
  const [progressPercent, setProgressPercent] = useState<number | null>(null);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);

  const pendingUpdateRef = useRef<Update | null>(null);

  useEffect(() => {
    if (!isTauriRuntime()) {
      return;
    }
    let mounted = true;
    getVersion()
      .then((ver) => {
        if (mounted && ver) {
          setCurrentVersion(ver);
        }
      })
      .catch(() => {});
    return () => {
      mounted = false;
    };
  }, []);

  const checkForUpdates = useCallback(async (silent = false) => {
    if (!isTauriRuntime()) {
      if (!silent) {
        setStatus("up_to_date");
        setErrorMessage(null);
      }
      return;
    }

    if (!silent) {
      setStatus("checking");
      setErrorMessage(null);
    }

    try {
      const update = await check();
      if (update) {
        const previous = pendingUpdateRef.current;
        if (previous && previous !== update) {
          await previous.close().catch(() => {});
        }
        pendingUpdateRef.current = update;
        setAvailableVersion(update.version);
        setReleaseNotes(update.body ?? null);
        setProgressPercent(null);
        setErrorMessage(null);
        setStatus("available");
      } else {
        setAvailableVersion(null);
        setReleaseNotes(null);
        setProgressPercent(null);
        setErrorMessage(null);
        setStatus(silent ? "idle" : "up_to_date");
      }
    } catch (error) {
      if (silent) {
        setStatus("idle");
        return;
      }
      setStatus("error");
      setErrorMessage(
        error instanceof Error ? error.message : "Unable to check for updates."
      );
    }
  }, []);

  const installUpdate = useCallback(async () => {
    const update = pendingUpdateRef.current;
    if (!update) {
      return;
    }

    setStatus("downloading");
    setProgressPercent(0);
    setErrorMessage(null);

    let contentLength = 0;
    let downloaded = 0;

    try {
      await update.downloadAndInstall((event: DownloadEvent) => {
        if (event.event === "Started") {
          contentLength = event.data.contentLength ?? 0;
          downloaded = 0;
          setProgressPercent(0);
        } else if (event.event === "Progress") {
          downloaded += event.data.chunkLength;
          if (contentLength > 0) {
            const pct = Math.min(100, Math.round((downloaded / contentLength) * 100));
            setProgressPercent(pct);
          }
        } else if (event.event === "Finished") {
          setProgressPercent(100);
        }
      });
      await relaunch();
    } catch (error) {
      setStatus("error");
      setErrorMessage(
        error instanceof Error ? error.message : "Failed to download and install update."
      );
    }
  }, []);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      checkForUpdates(true).catch(() => {});
    }, 4000);
    return () => {
      window.clearTimeout(timer);
      const pending = pendingUpdateRef.current;
      if (pending) {
        pending.close().catch(() => {});
        pendingUpdateRef.current = null;
      }
    };
  }, [checkForUpdates]);

  return {
    status,
    currentVersion,
    availableVersion,
    releaseNotes,
    progressPercent,
    errorMessage,
    checkForUpdates,
    installUpdate
  };
}
