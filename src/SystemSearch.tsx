import { useId, useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { TagIdentity } from "./tagModel";
import { displayPath } from "./displayPath";

export type SystemSearchHit = {
  path: string;
  parent: string;
  name: string;
  kind: "file" | "folder";
  identity: TagIdentity | { path: string; revision: string; isDirectory: boolean };
};

export function SystemSearch({ linux, onClose, onReveal }: {
  linux: boolean;
  onClose: () => void;
  onReveal: (hit: SystemSearchHit) => Promise<void>;
}) {
  const panel = useRef<HTMLDialogElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const live = useRef(false);
  const busy = useRef(false);
  const title = useId();
  const source = useId();
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<SystemSearchHit[] | null>(null);
  const [lastQuery, setLastQuery] = useState("");
  const [error, setError] = useState("");
  const [status, setStatus] = useState<"searching" | "opening" | null>(null);
  useLayoutEffect(() => {
    const dialog = panel.current;
    live.current = true;
    dialog?.showModal();
    input.current?.focus();
    return () => { live.current = false; dialog?.close(); };
  }, []);
  const clean = query.trim();
  async function run() {
    if (busy.current || clean.length < 2 || clean.length > 128) return;
    busy.current = true;
    setLastQuery(clean);
    setHits(null);
    setError("");
    setStatus("searching");
    try {
      const items = await invoke<SystemSearchHit[]>("search_system_files", { query: clean });
      if (live.current) setHits(items);
    } catch (reason) {
      if (live.current) setError(typeof reason === "string" ? reason : "Indexed search is unavailable.");
    } finally {
      busy.current = false;
      if (live.current) setStatus(null);
    }
  }
  async function reveal(hit: SystemSearchHit) {
    if (busy.current) return;
    busy.current = true;
    setError("");
    setStatus("opening");
    try { await onReveal(hit); }
    catch (reason) { if (live.current) setError(reason instanceof Error ? reason.message : "Could not open the containing folder."); }
    finally {
      busy.current = false;
      if (live.current) setStatus(null);
    }
  }

  return <dialog className="system-search" ref={panel} aria-labelledby={title} aria-describedby={source}
    onCancel={event => { event.preventDefault(); onClose(); }}>
    <header className="system-search-header">
      <div><h2 id={title}>{linux ? "Search indexed files" : "Search this PC"}</h2><p id={source}>{linux ? "File and folder names in the plocate index" : "File and folder names in the Windows Search index"}</p></div>
      <button type="button" className="icon-button" aria-label="Close search" onClick={onClose}>×</button>
    </header>
    <form className="system-search-form" onSubmit={event => { event.preventDefault(); void run(); }}>
      <input ref={input} type="search" aria-label="File or folder name" placeholder="File or folder name" maxLength={128}
        autoComplete="off" spellCheck={false} value={query} readOnly={Boolean(status)}
        onChange={event => setQuery(event.currentTarget.value)}/>
      <button type="submit" className="action-submit" disabled={Boolean(status) || clean.length < 2}>Search</button>
    </form>
    {error && <p className="system-search-status" role="alert">{error}</p>}
    {status === "searching" && <p className="system-search-status" role="status">Searching…</p>}
    {hits && <p className="system-search-status" role="status">{hits.length === 0
      ? `No indexed matches for “${lastQuery}”`
      : `${hits.length === 50 ? "First " : ""}${hits.length} ${hits.length === 1 ? "match" : "matches"} for “${lastQuery}”`}</p>}
    {hits && hits.length > 0 && <ul className="system-search-results">
      {hits.map(hit => <li key={hit.path}>
        <button type="button" className="system-search-row" disabled={Boolean(status)} onClick={() => void reveal(hit)}
          title={`Show in folder: ${displayPath(hit.parent)}`}>
          <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" strokeWidth="1.5"
            strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
            <path d={hit.kind === "folder" ? "M3 7a2 2 0 0 1 2-2h5l2 2h7a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" : "M6 3h8l4 4v14H6z M14 3v5h4"}/>
          </svg>
          <span><strong>{hit.name}</strong><small>{displayPath(hit.parent)}</small></span>
          <small className="system-search-reveal">Show in folder</small>
        </button>
      </li>)}
    </ul>}
  </dialog>;
}
