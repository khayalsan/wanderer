import { useBackdropDismiss } from "./PopupBackdrop";
import { useId, useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { displayPath } from "./displayPath";

export type FolderSearchHit = { name: string; path: string; parent: string; directory: boolean };
type SearchResult = { hits: FolderSearchHit[]; incomplete: boolean };

export function SubfolderSearch({ folder, showHidden, onClose, onReveal }: {
  folder: { path: string; name: string };
  showHidden: boolean;
  onClose: () => void;
  onReveal: (hit: FolderSearchHit) => Promise<void>;
}) {
  const panel = useRef<HTMLDialogElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const live = useRef(false);
  const busy = useRef(false);
  const title = useId();
  const scope = useId();
  const scopeLimit = useId();
  const [query, setQuery] = useState("");
  const [result, setResult] = useState<SearchResult | null>(null);
  const [lastQuery, setLastQuery] = useState("");
  const [error, setError] = useState("");
  const [status, setStatus] = useState<"searching" | "showing" | null>(null);

  useLayoutEffect(() => {
    const dialog = panel.current;
    live.current = true;
    dialog?.showModal();
    input.current?.focus();
    return () => { live.current = false; dialog?.close(); };
  }, []);

  const clean = query.trim();
  async function search() {
    if (busy.current || clean.length < 2 || clean.length > 128) return;
    busy.current = true;
    setLastQuery(clean);
    setResult(null);
    setError("");
    setStatus("searching");
    try {
      const found = await invoke<SearchResult>("search_folder_tree", { folder: folder.path, query: clean, showHidden });
      if (live.current) setResult(found);
    } catch (reason) {
      if (live.current) setError(typeof reason === "string" ? reason : "Could not search this folder.");
    } finally {
      busy.current = false;
      if (live.current) setStatus(null);
    }
  }

  async function reveal(hit: FolderSearchHit) {
    if (busy.current) return;
    busy.current = true;
    setStatus("showing");
    setError("");
    try { await onReveal(hit); }
    catch (reason) { if (live.current) setError(reason instanceof Error ? reason.message : "Could not show this result."); }
    finally {
      busy.current = false;
      if (live.current) setStatus(null);
    }
  }

  const backdrop = useBackdropDismiss(panel, () => { if (status !== "showing") onClose(); });
  return <dialog {...backdrop} className="system-search" ref={panel} aria-labelledby={title} aria-describedby={`${scope} ${scopeLimit}`}
    onCancel={event => { event.preventDefault(); onClose(); }}>
    <header className="system-search-header">
      <div>
        <h2 id={title}>Search subfolders</h2>
        <p id={scope} title={displayPath(folder.path)}>{displayPath(folder.path)}</p>
        <p id={scopeLimit}>This drive only. Skips linked folders and nested mounts.</p>
      </div>
      <button type="button" className="icon-button" aria-label="Close search" onClick={onClose}>×</button>
    </header>
    <form className="system-search-form" onSubmit={event => { event.preventDefault(); void search(); }}>
      <input ref={input} type="search" aria-label="File or folder name" placeholder="File or folder name" maxLength={128}
        autoComplete="off" spellCheck={false} value={query} readOnly={Boolean(status)}
        onChange={event => setQuery(event.currentTarget.value)}/>
      <button type="submit" className="action-submit" disabled={Boolean(status) || clean.length < 2}>Search</button>
    </form>
    {error && <p className="system-search-status" role="alert">{error}</p>}
    {status === "searching" && <p className="system-search-status" role="status">Searching…</p>}
    {result && <p className="system-search-status" role="status">
      {result.hits.length === 0 ? `No matches in this search for “${lastQuery}”`
        : `${result.hits.length} ${result.hits.length === 1 ? "match" : "matches"} for “${lastQuery}”`}
      {result.incomplete && " · Search was incomplete"}
    </p>}
    {result && result.hits.length > 0 && <ul className="system-search-results">
      {result.hits.map(hit => <li key={hit.path}>
        <button type="button" className="system-search-row" disabled={Boolean(status)} onClick={() => void reveal(hit)}
          title={`Show in folder: ${displayPath(hit.parent)}`}>
          <span className="system-search-visual" aria-hidden="true">
            <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" strokeWidth="1.5"
              strokeLinecap="round" strokeLinejoin="round">
              <path d={hit.directory ? "M3 7a2 2 0 0 1 2-2h5l2 2h7a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" : "M6 3h8l4 4v14H6z M14 3v5h4"}/>
            </svg>
          </span>
          <span className="system-search-name"><strong>{hit.name}</strong><small>{displayPath(hit.parent)}</small></span>
          <small className="system-search-reveal">Show in folder</small>
        </button>
      </li>)}
    </ul>}
  </dialog>;
}
