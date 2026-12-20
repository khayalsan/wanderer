import { useEffect, useRef, useState } from "react";
import { folderMeasureLabel, formatFolderSize, scanFolderSize, type FolderMeasure } from "./folderSizeScan";
import "./FolderSize.css";

const busyDelayMs = 200;
type State = { kind: "idle" } | { kind: "result"; value: FolderMeasure } | { kind: "error"; message: string };

export function FolderSize({ path }: { path: string }) {
  const [state, setState] = useState<State>({ kind: "idle" });
  const request = useRef(0);
  const controller = useRef<AbortController | null>(null);
  const pending = useRef(false);
  const delay = useRef<number | null>(null);
  const [phase, setPhase] = useState<"idle" | "waiting" | "loading">("idle");
  function clearDelay() {
    if (delay.current !== null) window.clearTimeout(delay.current);
    delay.current = null;
  }
  useEffect(() => () => { ++request.current; controller.current?.abort(); pending.current = false; clearDelay(); }, []);

  function calculate() {
    if (pending.current) return;
    const ticket = ++request.current;
    const scan = new AbortController();
    controller.current = scan;
    pending.current = true;
    setState(current => current.kind === "error" ? { kind: "idle" } : current);
    setPhase("waiting");
    delay.current = window.setTimeout(() => {
      delay.current = null;
      if (request.current === ticket && pending.current) setPhase("loading");
    }, busyDelayMs);
    void scanFolderSize(path, scan.signal).then(value => {
      if (request.current === ticket) setState({ kind: "result", value });
    }).catch(reason => {
      if (request.current === ticket) setState({ kind: "error", message: String(reason) });
    }).finally(() => {
      if (request.current !== ticket) return;
      pending.current = false;
      controller.current = null;
      clearDelay();
      setPhase("idle");
    });
  }

  const result = state.kind === "result" ? state.value : null;
  const bytes = result?.bytes ?? null;
  const label = result ? "Recalculate folder size" : "Calculate folder size";
  return <span className="folder-size-result">
    <strong role="status" aria-atomic="true" title={result ? folderMeasureLabel(result) : undefined}>
      {bytes !== null ? formatFolderSize(bytes) : "—"}
    </strong>
    <button type="button" className="icon-button folder-size-button" data-ready={Boolean(result)} aria-label={label} title={label} aria-disabled={phase !== "idle"} aria-busy={phase === "loading"} onClick={calculate}>
      {phase === "loading" ? <svg className="folder-size-spinner" width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true"><circle cx="12" cy="12" r="8" opacity=".25"/><path d="M12 4a8 8 0 0 1 8 8"/></svg> : <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><rect x="5" y="3" width="14" height="18" rx="2"/><path d="M8 8h8m-7 5h.01m6 0h.01m-6 4h.01m6 0h.01"/></svg>}
    </button>
    <span className="sr-only" role="status">{phase === "loading" ? "Folder size scan in progress" : ""}</span>
    {result && !result.complete && <span className="folder-size-note" role="status">Partial size · {result.skipped} skipped</span>}
    {state.kind === "error" && <span className="folder-size-note file-action-error" role="alert">{state.message}</span>}
  </span>;
}
