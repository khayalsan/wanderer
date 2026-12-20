import { useBackdropDismiss } from "./PopupBackdrop";
import { useId, useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { displayPath } from "./displayPath";
import { SavedSubfolderSearches } from "./SavedSubfolderSearches";
import type { SearchCriteria } from "./savedSubfolderSearchStore";
import { emptyFilters, prepareSearchFilters, type SearchMode } from "./folderSearchFilters";
import { SearchFiltersPanel } from "./SearchFiltersPanel";
import "./SubfolderSearch.css";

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
  const modeName = useId();
  const [query, setQuery] = useState("");
  const [mode, setMode] = useState<SearchMode>("names");
  const [result, setResult] = useState<SearchResult | null>(null);
  const [lastSearch, setLastSearch] = useState<(SearchCriteria & { filterDescription: string }) | null>(null);
  const [includeHidden, setIncludeHidden] = useState(showHidden);
  const [draft, setDraft] = useState(emptyFilters);
  const [error, setError] = useState("");
  const [status, setStatus] = useState<"searching" | "showing" | null>(null);

  useLayoutEffect(() => {
    const dialog = panel.current;
    live.current = true;
    dialog?.showModal();
    input.current?.focus();
    return () => { live.current = false; dialog?.close(); };
  }, []);

  const contents = mode === "contents";
  const term = contents ? query : query.trim();
  const validQuery = term.length >= 2 && term.length <= 128 && Boolean(term.trim());

  function chooseMode(next: SearchMode) {
    setMode(next);
    if (next === "contents") setDraft(current => current.kind === "folders" ? { ...current, kind: "any" } : current);
    setError("");
  }
  async function search() {
    if (busy.current || !validQuery) return;
    let applied: ReturnType<typeof prepareSearchFilters>;
    try {
      applied = prepareSearchFilters(draft);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "Check the search filters.");
      return;
    }
    busy.current = true;
    const submitted = { rootPath: folder.path, query: term, mode, includeHidden, draft: { ...draft } };
    setLastSearch({ ...submitted, filterDescription: applied.description });
    setResult(null);
    setError("");
    setStatus("searching");
    try {
      const found = await invoke<SearchResult>("search_folder_tree", {
        folder: submitted.rootPath, query: submitted.query, mode: submitted.mode, showHidden: submitted.includeHidden, filters: applied.filters,
      });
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
  return <dialog {...backdrop} className="system-search" ref={panel} aria-labelledby={title} aria-describedby={contents ? scope + " " + scopeLimit : scope}
    onCancel={event => { event.preventDefault(); onClose(); }}>
    <header className="system-search-header">
      <div>
        <h2 id={title}>Search subfolders</h2>
        <p id={scope} title={displayPath(folder.path)}>{displayPath(folder.path)}</p>
        {contents && <p id={scopeLimit}>Common UTF-8 text files, up to 1 MiB each. Stays on this drive and skips links, nested mounts and offline files.</p>}
      </div>
      <button type="button" className="icon-button" aria-label="Close search" onClick={onClose}>×</button>
    </header>
    <form className="system-search-form" onSubmit={event => { event.preventDefault(); void search(); }}>
      <fieldset className="folder-search-mode" disabled={Boolean(status)}>
        <legend className="sr-only">Search by</legend>
        <label><input type="radio" name={modeName} checked={!contents}
          onChange={() => chooseMode("names")}/>Names</label>
        <label><input type="radio" name={modeName} checked={contents}
          onChange={() => chooseMode("contents")}/>Contents</label>
      </fieldset>
      <input ref={input} type="search" aria-label={contents ? "Text to find" : "File or folder name"}
        placeholder={contents ? "Text to find" : "File or folder name"} maxLength={128}
        autoComplete="off" spellCheck={false} value={query} readOnly={Boolean(status)}
        onChange={event => setQuery(event.currentTarget.value)}/>
      <button type="submit" className="action-submit" disabled={Boolean(status) || !validQuery}>Search</button>
      <SearchFiltersPanel draft={draft} onChange={next => { setDraft(next); setError(""); }}
        disabled={Boolean(status)} allowFolders={!contents}
        hiddenOption={{ checked: includeHidden, changed: includeHidden !== showHidden, onChange: setIncludeHidden }}
        onReset={() => setIncludeHidden(showHidden)}/>
    </form>
    <SavedSubfolderSearches folderPath={folder.path} disabled={Boolean(status)} submitted={result ? lastSearch : null}
      onLoad={saved => {
        if (busy.current || saved.rootPath !== folder.path) return;
        setQuery(saved.query);
        setMode(saved.mode);
        setDraft({ ...saved.draft });
        setIncludeHidden(saved.includeHidden);
        setLastSearch(null);
        setResult(null);
        setError("");
        input.current?.focus({ preventScroll: true });
      }}/>
    {error && <p className="system-search-status" role="alert">{error}</p>}
    {status === "searching" && <p className="system-search-status" role="status">Searching…</p>}
    {result && lastSearch && <p className="system-search-status" role="status">
      {result.hits.length === 0 ? `No matches in this search for “${lastSearch.query}”`
        : `${result.hits.length} ${result.hits.length === 1 ? "match" : "matches"} for “${lastSearch.query}”`}
      {result.incomplete && " · Search incomplete"}
      <small className="folder-search-applied">
        {[lastSearch.mode === "contents" ? "Contents" : "Names", lastSearch.filterDescription,
          lastSearch.includeHidden ? "Hidden items included" : ""].filter(Boolean).join(" · ")}
      </small>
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
