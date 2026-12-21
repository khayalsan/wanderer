import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { LogoColor } from "./BrandIcon";

type ShortcutResult = { error?: string };

export function useShortcutLogoColor(windows: boolean) {
  const [result, setResult] = useState<ShortcutResult>();
  const timer = useRef<number | undefined>(undefined);
  const revision = useRef(0);
  const writes = useRef(Promise.resolve());

  useEffect(() => () => {
    window.clearTimeout(timer.current);
    revision.current++;
  }, []);

  function chooseShortcutColor(color: LogoColor) {
    // Dev previews must not modify the installed app's desktop shortcut.
    if (!windows || import.meta.env.DEV) return;
    setResult(undefined);
    const request = ++revision.current;
    window.clearTimeout(timer.current);
    // Coalesce fast keyboard changes and keep desktop writes in order.
    timer.current = window.setTimeout(() => {
      writes.current = writes.current.then(async () => {
        if (request !== revision.current) return;
        try {
          await invoke("apply_desktop_shortcut_icon", { color });
          if (request === revision.current) setResult({});
        } catch (error) {
          if (request === revision.current) {
            setResult({ error: typeof error === "string" ? error : "Could not update the desktop shortcut." });
          }
        }
      });
    }, 120);
  }
  return { chooseShortcutColor, result };
}

export function ShortcutLogoStatus({ result }: { result?: ShortcutResult }) {
  if (!result) return null;
  return <p className="settings-shortcut-logo-status terminal-setting-note" role={result.error ? "alert" : "status"}>
    {result.error ?? "Shortcut updated."}
  </p>;
}
