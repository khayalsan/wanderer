import { PopupBackdrop } from "./PopupBackdrop";
import { displayPath } from "./displayPath";
import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { Entry } from "./demo";

export function ZipCreateDialog({ items, onClose }: { items: Entry[]; onClose: (createdPath: string | null) => void }) {
  const [name, setName] = useState("Archive.zip");
  const [pending, setPending] = useState(false);
  const [created, setCreated] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const dialog = useRef<HTMLElement>(null);
  const nameInput = useRef<HTMLInputElement>(null);
  useEffect(() => { nameInput.current?.focus(); nameInput.current?.select(); }, []);
  const submit = async () => {
    if (pending || created) return;
    setPending(true); setError(null);
    try { setCreated(await invoke<string>("compress_zip", { paths: items.map(item => item.path), archiveName: name })); }
    catch (reason) { setError(String(reason)); }
    finally { setPending(false); }
  };
  return <PopupBackdrop className="zip-backdrop" panel={dialog} dismiss={() => { if (!pending) onClose(created); }}>
    <section className="zip-create-dialog" ref={dialog} role="dialog" aria-modal="true" aria-labelledby="zip-create-title" onKeyDown={event => {
      if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); if (!pending) onClose(created); }
      if (event.key !== "Tab") return;
      const buttons = Array.from(dialog.current?.querySelectorAll<HTMLElement>("button:not(:disabled), input:not(:disabled)") || []);
      if (event.shiftKey && document.activeElement === buttons[0]) { event.preventDefault(); buttons[buttons.length - 1]?.focus(); }
      else if (!event.shiftKey && document.activeElement === buttons[buttons.length - 1]) { event.preventDefault(); buttons[0]?.focus(); }
    }}>
      <h2 id="zip-create-title">Create ZIP</h2>
      <p>{items.length} {items.length === 1 ? "file" : "files"} · This folder</p>
      {created ? <p role="status">Created {displayPath(created)}</p> : <form onSubmit={event => { event.preventDefault(); void submit(); }}><label>Archive name<input ref={nameInput} value={name} onChange={event => { setName(event.target.value); setError(null); }} disabled={pending} /></label>{error && <p role="alert">{error}</p>}<div className="zip-create-actions"><button type="button" onClick={() => onClose(null)} disabled={pending}>Cancel</button><button type="submit" disabled={pending || !name.trim()}>{pending ? "Creating…" : "Create ZIP"}</button></div></form>}
      {created && <div className="zip-create-actions"><button type="button" onClick={() => onClose(created)}>Done</button></div>}
    </section>
  </PopupBackdrop>;
}
