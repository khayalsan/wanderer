import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";

type SizeResult = { bytes: string; skipped: number; complete: boolean };
type State = { kind: "idle" | "pending" } | { kind: "result"; value: SizeResult } | { kind: "error"; message: string };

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
  useEffect(() => () => { ++request.current; pending.current = false; }, []);

  function calculate() {
    if (pending.current) return;
    const ticket = ++request.current;
    pending.current = true;
    setState({ kind: "pending" });
    void invoke<SizeResult>("folder_size", { path }).then(value => {
      if (!/^\d+$/.test(value.bytes)) throw new Error("Invalid folder size");
      if (request.current === ticket) setState({ kind: "result", value });
    }).catch(reason => {
      if (request.current === ticket) setState({ kind: "error", message: String(reason) });
    }).finally(() => { if (request.current === ticket) pending.current = false; });
  }

  const result = state.kind === "result" ? state.value : null;
  const bytes = result ? BigInt(result.bytes) : null;
  const label = result ? "Recalculate folder size" : "Calculate folder size";
  return <span className="folder-size-result">
    <strong role="status" title={bytes === null ? undefined : `${bytes.toLocaleString()} bytes`}>
      {bytes !== null ? formatSize(bytes) : state.kind === "pending" ? "Calculating…" : "—"}
    </strong>
    <button type="button" className="icon-button" aria-label={label} title={label} aria-disabled={state.kind === "pending"} onClick={calculate}>
      <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><rect x="5" y="3" width="14" height="18" rx="2"/><path d="M8 8h8m-7 5h.01m6 0h.01m-6 4h.01m6 0h.01"/></svg>
    </button>
    {result && !result.complete && <span className="folder-size-note" role="status">Partial size · {result.skipped} skipped</span>}
    {state.kind === "error" && <span className="folder-size-note file-action-error" role="alert">{state.message}</span>}
  </span>;
}
