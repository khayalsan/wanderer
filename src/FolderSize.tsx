import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import "./FolderSize.css";

type SizeResult = { bytes: string; skipped: number; complete: boolean };
const busyDelayMs = 200;
type State = { kind: "idle" } | { kind: "result"; value: SizeResult } | { kind: "error"; message: string };

function formatSize(bytes: bigint): string {
  const units = ["B", "KB", "MB", "GB", "TB", "PB", "EB"];
  let unit = 0, scale = 1n;
  while (unit < units.length - 1 && bytes >= scale * 1000n) {
    unit++; scale *= 1000n;
  }
  if (unit > 0 && bytes < scale * 10n) {
    const tenths = (bytes * 10n + scale / 2n) / scale;
    return `${tenths / 10n}.${tenths % 10n} ${units[unit]}`;
  }
  return `${(bytes + scale / 2n) / scale} ${units[unit]}`;
}

export function FolderSize({ path }: { path: string }) {
  const [state, setState] = useState<State>({ kind: "idle" });
  const request = useRef(0);
  const pending = useRef(false);
  const delay = useRef<number | null>(null);
  const [phase, setPhase] = useState<"idle" | "waiting" | "loading">("idle");
  function clearDelay() {
    if (delay.current !== null) window.clearTimeout(delay.current);
    delay.current = null;
  }
  useEffect(() => () => { ++request.current; pending.current = false; clearDelay(); }, []);

  function calculate() {
    if (pending.current) return;
    const ticket = ++request.current;
    pending.current = true;
    setState(current => current.kind === "error" ? { kind: "idle" } : current);
    setPhase("waiting");
    delay.current = window.setTimeout(() => {
      delay.current = null;
      if (request.current === ticket && pending.current) setPhase("loading");
    }, busyDelayMs);
    void invoke<SizeResult>("folder_size", { path }).then(value => {
      if (!/^\d+$/.test(value.bytes)) throw new Error("Invalid folder size");
      if (request.current === ticket) setState({ kind: "result", value });
    }).catch(reason => {
      if (request.current === ticket) setState({ kind: "error", message: String(reason) });
    }).finally(() => {
      if (request.current !== ticket) return;
      pending.current = false;
      clearDelay();
      setPhase("idle");
    });
  }

  const result = state.kind === "result" ? state.value : null;
  const bytes = result ? BigInt(result.bytes) : null;
  const label = result ? "Recalculate folder size" : "Calculate folder size";
  return <span className="folder-size-result">
    <strong role="status" aria-atomic="true" title={bytes === null ? undefined : `${bytes.toLocaleString()} bytes`}>
      {bytes !== null ? formatSize(bytes) : "—"}
    </strong>
    <button type="button" className="icon-button folder-size-button" data-ready={Boolean(result)} aria-label={label} title={label} aria-disabled={phase !== "idle"} aria-busy={phase === "loading"} onClick={calculate}>
      {phase === "loading" ? <svg className="folder-size-spinner" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true"><circle cx="12" cy="12" r="8" opacity=".25"/><path d="M12 4a8 8 0 0 1 8 8"/></svg> : <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><rect x="5" y="3" width="14" height="18" rx="2"/><path d="M8 8h8m-7 5h.01m6 0h.01m-6 4h.01m6 0h.01"/></svg>}
    </button>
    <span className="sr-only" role="status">{phase === "loading" ? "Folder size scan in progress" : ""}</span>
    {result && !result.complete && <span className="folder-size-note" role="status">Partial size · {result.skipped} skipped</span>}
    {state.kind === "error" && <span className="folder-size-note file-action-error" role="alert">{state.message}</span>}
  </span>;
}
