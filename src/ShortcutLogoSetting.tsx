import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { LogoColor } from "./BrandIcon";

export function ShortcutLogoSetting({ color }: { color: LogoColor }) {
  const [pending, setPending] = useState(false);
  const [result, setResult] = useState<{ color: LogoColor; error?: string }>();
  const current = result?.color === color ? result : undefined;

  async function apply() {
    setPending(true);
    setResult(undefined);
    try {
      await invoke("apply_desktop_shortcut_icon", { color });
      setResult({ color });
    } catch (error) {
      setResult({ color, error: typeof error === "string" ? error : "Could not update the desktop shortcut." });
    } finally {
      setPending(false);
    }
  }

  return <div className="terminal-setting settings-shortcut-logo">
    <button type="button" disabled={pending} onClick={() => void apply()}>
      {pending ? "Updating shortcut…" : "Apply to desktop shortcut"}
    </button>
    {current?.error ? <span className="terminal-setting-note" role="alert">{current.error}</span>
      : <span role="status">{current ? "Shortcut icon updated." : ""}</span>}
  </div>;
}
