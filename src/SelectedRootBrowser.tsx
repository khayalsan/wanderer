import { PopupBackdrop } from "./PopupBackdrop";
import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { Folder } from "./demo";

export type SelectedRoot = { id: number; label: string };

export function SelectedRootBrowser({ root, onClose }: { root: SelectedRoot; onClose: () => void }) {
  const [parts, setParts] = useState<string[]>([]);
  const [folder, setFolder] = useState<Folder | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const request = useRef(0);
  const dialog = useRef<HTMLElement>(null);
  const closeButton = useRef<HTMLButtonElement>(null);
  const navigate = (next: string[]) => {
    if (dialog.current?.querySelector(".selected-root-list")?.contains(document.activeElement)) closeButton.current?.focus();
    ++request.current; setFolder(null); setError(null); setPending(true); setParts(next);
  };

  useEffect(() => {
    const id = ++request.current;
    setPending(true);
    setError(null);
    void invoke<Folder>("list_selected_folder", { rootId: root.id, relativePath: parts.join("\\") })
      .then(value => { if (request.current === id) setFolder(value); })
      .catch(reason => { if (request.current === id) { setFolder(null); setError(String(reason)); } })
      .finally(() => { if (request.current === id) setPending(false); });
    return () => { request.current++; };
  }, [root.id, parts]);

  useEffect(() => { closeButton.current?.focus(); }, []);

  return <PopupBackdrop className="selected-root-backdrop" panel={dialog} dismiss={onClose}>
    <section className="selected-root-dialog" ref={dialog} role="dialog" aria-modal="true" aria-labelledby="selected-root-title" onKeyDown={event => {
      if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); onClose(); }
      if (event.key !== "Tab") return;
      const buttons = Array.from(dialog.current?.querySelectorAll<HTMLButtonElement>("button:not(:disabled)") || []);
      if (event.shiftKey && document.activeElement === buttons[0]) { event.preventDefault(); buttons[buttons.length - 1]?.focus(); }
      else if (!event.shiftKey && document.activeElement === buttons[buttons.length - 1]) { event.preventDefault(); buttons[0]?.focus(); }
    }}>
      <div className="selected-root-heading"><div><h2 id="selected-root-title">{root.label}</h2><p>Read-only selected folder</p></div><button type="button" ref={closeButton} onClick={onClose} aria-label="Close selected folder">Close</button></div>
      <div className="selected-root-path" title={folder?.path}>{folder?.path || root.label}</div>
      <div className="selected-root-list" aria-busy={pending}>
        {parts.length > 0 && <button type="button" onClick={() => navigate(parts.slice(0, -1))}>← Parent folder</button>}
        {pending ? <p role="status">Opening folder…</p> : error ? <p role="alert">{error}</p> : !folder?.entries.length ? <p>This folder is empty.</p> : folder.entries.map(entry => entry.kind === "folder" ?
          <button type="button" key={entry.path} onClick={() => navigate([...parts, entry.name])} title={entry.name}>▸ {entry.name}</button> :
          <div key={entry.path} className="selected-root-file" title={entry.name}>{entry.name}</div>)}
      </div>
    </section>
  </PopupBackdrop>;
}
