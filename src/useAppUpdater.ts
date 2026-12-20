import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { relaunch } from "@tauri-apps/plugin-process";
import { check, type Update } from "@tauri-apps/plugin-updater";

type UpdateState =
  | { kind: "idle" | "checking" | "current" | "installing" | "restart" }
  | { kind: "available"; version: string }
  | { kind: "downloading"; percent: number | null }
  | { kind: "error"; message: string };

const preference = "wanderer.autoCheckUpdates";
const interval = 6 * 60 * 60 * 1000;

export function useAppUpdater(native: boolean) {
  const [enabled, setEnabled] = useState<boolean | null>(null);
  const [autoCheck, setAutoCheck] = useState(() => {
    try { return localStorage.getItem(preference) !== "off"; } catch { return true; }
  });
  const [state, setState] = useState<UpdateState>({ kind: "idle" });
  const update = useRef<Update | null>(null);
  const phase = useRef<"idle" | "checking" | "installing" | "restart">("idle");
  const active = useRef(false);

  useEffect(() => {
    active.current = true;
    let stopped = false;
    if (native) void invoke<boolean>("in_app_updates_available").then(
      available => { if (!stopped) setEnabled(available); },
      () => { if (!stopped) setEnabled(false); },
    );
    return () => {
      stopped = true;
      active.current = false;
      if (phase.current !== "installing") {
        void update.current?.close().catch(() => {});
        update.current = null;
      }
    };
  }, [native]);

  const setAutomatic = (value: boolean) => {
    setAutoCheck(value);
    try { localStorage.setItem(preference, value ? "on" : "off"); } catch { /* Session preference still works. */ }
  };

  const checkNow = useCallback(async (background = false) => {
    if (!enabled || phase.current !== "idle" || (background && (update.current || document.hidden))) return;
    phase.current = "checking";
    if (!background) setState({ kind: "checking" });
    try {
      const result = await check({ timeout: 12_000 });
      if (!active.current) {
        await result?.close().catch(() => {});
        return;
      }
      void update.current?.close().catch(() => {});
      update.current = result;
      setState(result ? { kind: "available", version: result.version } : { kind: background ? "idle" : "current" });
    } catch {
      if (!background && active.current) setState({ kind: "error", message: "Couldn’t check for updates. Try again." });
    } finally {
      phase.current = "idle";
    }
  }, [enabled]);

  useEffect(() => {
    if (!enabled || !autoCheck) return;
    // Do not put networking on the startup path or interrupt the workspace.
    const first = window.setTimeout(() => void checkNow(true), 8000);
    const repeat = window.setInterval(() => void checkNow(true), interval);
    return () => { window.clearTimeout(first); window.clearInterval(repeat); };
  }, [enabled, autoCheck, checkNow]);

  const busy = useCallback(() => phase.current === "installing", []);

  const restart = async () => {
    try { await relaunch(); } catch { setState({ kind: "restart" }); }
  };

  const install = async (safeToInstall: () => boolean) => {
    const candidate = update.current;
    if (!candidate || phase.current !== "idle" || !safeToInstall()) return;
    phase.current = "installing";
    setState({ kind: "downloading", percent: null });
    let bytes = 0;
    let total: number | undefined;
    let lastPercent = -1;
    try {
      await candidate.download(event => {
        if (event.event === "Started") total = event.data.contentLength;
        if (event.event !== "Progress" || !total || !active.current) return;
        bytes += event.data.chunkLength;
        const percent = Math.min(100, Math.floor(bytes / total * 100));
        if (percent !== lastPercent) {
          lastPercent = percent;
          setState({ kind: "downloading", percent });
        }
      }, { timeout: 15 * 60 * 1000 });
      if (!active.current || !safeToInstall()) {
        if (active.current) setState({ kind: "error", message: "Finish your open work before installing the update, then check again." });
        return;
      }
      setState({ kind: "installing" });
      // Tauri verifies the signature before install. NSIS restarts Wanderer
      // itself on Windows; a successful AppImage install returns to this app.
      await candidate.install({ restartAfterInstall: true });
      phase.current = "restart";
      setState({ kind: "restart" });
      await restart();
    } catch {
      if (active.current) setState({ kind: "error", message: "Couldn’t download, verify, or install the update. Try again." });
    } finally {
      await candidate.close().catch(() => {});
      update.current = null;
      if (phase.current === "installing") phase.current = "idle";
    }
  };

  return {
    enabled, autoCheck, setAutomatic, checkNow, install, restart, state,
    busy,
    version: state.kind === "available" ? state.version : null,
  };
}

export type AppUpdater = ReturnType<typeof useAppUpdater>;
