import { useBackdropDismiss } from "./PopupBackdrop";
import { useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { emptyFilters, prepareSearchFilters } from "./folderSearchFilters";
import { SearchFiltersPanel } from "./SearchFiltersPanel";
import type { TagIdentity } from "./tagModel";
import { displayPath } from "./displayPath";
import { useFileThumbnails, type SearchThumbnailIdentity } from "./useFileThumbnails";

export type SystemSearchHit = {
  path: string;
  parent: string;
  name: string;
  kind: "file" | "folder";
  identity: TagIdentity | SearchThumbnailIdentity;
};

type IndexedSearchResult = { hits: SystemSearchHit[]; incomplete: boolean };

function ResultVisual({ kind, thumbnail }: { kind: SystemSearchHit["kind"]; thumbnail?: string }) {
  const [failed, setFailed] = useState<string>();
  return <span className="system-search-visual" aria-hidden="true">
    {thumbnail && thumbnail !== failed
      ? <img src={thumbnail} alt="" draggable={false} onError={() => setFailed(thumbnail)}/>
      : <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" strokeWidth="1.5"
          strokeLinecap="round" strokeLinejoin="round">
          <path d={kind === "folder" ? "M3 7a2 2 0 0 1 2-2h5l2 2h7a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" : "M6 3h8l4 4v14H6z M14 3v5h4"}/>
        </svg>}
  </span>;
}

export function SystemSearch({ linux, thumbnailsEnabled, onClose, onReveal }: {
  linux: boolean;
  thumbnailsEnabled: boolean;
  onClose: () => void;
  onReveal: (hit: SystemSearchHit) => Promise<void>;
}) {
  const panel = useRef<HTMLDialogElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const results = useRef<HTMLUListElement>(null);
  const live = useRef(false);
  const busy = useRef(false);
  const title = useId();
  const source = useId();
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<SystemSearchHit[] | null>(null);
  const [visible, setVisible] = useState<{ hits: SystemSearchHit[]; paths: string[] } | null>(null);
  const [lastQuery, setLastQuery] = useState("");
  const [draft, setDraft] = useState(emptyFilters);
  const [appliedFilters, setAppliedFilters] = useState("");
  const [incomplete, setIncomplete] = useState(false);
  const [error, setError] = useState("");
  const [status, setStatus] = useState<"searching" | "opening" | null>(null);
  useLayoutEffect(() => {
    const dialog = panel.current;
    live.current = true;
    dialog?.showModal();
    input.current?.focus();
    return () => { live.current = false; dialog?.close(); };
  }, []);
  const identities = useMemo(() => {
    if (!thumbnailsEnabled || !hits) return null;
    const tags = new Map<string, TagIdentity>();
    const search = new Map<string, SearchThumbnailIdentity>();
    for (const { path, name, kind, identity } of hits) {
      if (kind !== "file" || identity.isDirectory || identity.path !== path || !/\.(?:png|jpe?g)$/i.test(name)) continue;
      if (linux && "revision" in identity) search.set(path, identity);
      if (!linux && "volumeGuid" in identity) tags.set(path, identity);
    }
    return { known: linux ? search : tags, tags: linux ? undefined : tags, search: linux ? search : undefined };
  }, [hits, linux, thumbnailsEnabled]);
  useLayoutEffect(() => {
    const list = results.current;
    if (!list || !hits || !identities?.known.size) return;
    const rows = new Map<Element, string>();
    Array.from(list.children).forEach((row, index) => {
      const hit = hits[index];
      if (hit && identities.known.has(hit.path)) rows.set(row, hit.path);
    });
    if (typeof IntersectionObserver === "undefined") {
      setVisible({ hits, paths: Array.from(rows.values()) });
      return;
    }
    let active = true;
    const paths = new Set<string>();
    const observer = new IntersectionObserver(entries => {
      if (!active) return;
      for (const entry of entries) {
        const path = rows.get(entry.target);
        if (!path) continue;
        if (entry.isIntersecting) paths.add(path);
        else paths.delete(path);
      }
      setVisible({ hits, paths: hits.flatMap(hit => paths.has(hit.path) ? [hit.path] : []) });
    }, { root: list, rootMargin: "100px 0px" });
    for (const row of rows.keys()) observer.observe(row);
    return () => { active = false; observer.disconnect(); };
  }, [hits, identities]);
  const wanted = useMemo(() => visible && visible.hits === hits ? visible.paths : [], [hits, visible]);
  const { thumbnails } = useFileThumbnails(identities, wanted, null, identities?.tags, identities?.search);
  const clean = query.trim();
  async function run() {
    if (busy.current || clean.length < 2 || clean.length > 128) return;
    let applied: ReturnType<typeof prepareSearchFilters>;
    try { applied = prepareSearchFilters(draft); }
    catch (reason) {
      setError(reason instanceof Error ? reason.message : "Check the search filters.");
      return;
    }
    busy.current = true;
    setLastQuery(clean);
    setAppliedFilters(applied.description);
    setHits(null);
    setError("");
    setStatus("searching");
    try {
      const result = await invoke<IndexedSearchResult>("search_system_files", { query: clean, filters: applied.filters });
      if (live.current) { setHits(result.hits); setIncomplete(result.incomplete); }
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

  const backdrop = useBackdropDismiss(panel, () => { if (status !== "opening") onClose(); });
  return <dialog {...backdrop} className="system-search" ref={panel} aria-labelledby={title} aria-describedby={source}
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
      <SearchFiltersPanel draft={draft} onChange={next => { setDraft(next); setError(""); }}
        disabled={Boolean(status)}/>
    </form>
    {error && <p className="system-search-status" role="alert">{error}</p>}
    {status === "searching" && <p className="system-search-status" role="status">Searching…</p>}
    {hits && <p className="system-search-status" role="status">{hits.length === 0
      ? `No indexed matches for “${lastQuery}”`
      : (hits.length === 50 ? "First " : "") + hits.length + (hits.length === 1 ? " match" : " matches") + " for “" + lastQuery + "”"}
      {incomplete && " · Search incomplete. Try a more specific name."}
      {appliedFilters && <small className="folder-search-applied">{appliedFilters}</small>}
    </p>}
    {hits && hits.length > 0 && <ul ref={results} className="system-search-results">
      {hits.map(hit => <li key={hit.path}>
        <button type="button" className="system-search-row" disabled={Boolean(status)} onClick={() => void reveal(hit)}
          title={`Show in folder: ${displayPath(hit.parent)}`}>
          <ResultVisual kind={hit.kind} thumbnail={thumbnails.get(hit.path)}/>
          <span className="system-search-name"><strong>{hit.name}</strong><small>{displayPath(hit.parent)}</small></span>
          <small className="system-search-reveal">Show in folder</small>
        </button>
      </li>)}
    </ul>}
  </dialog>;
}
