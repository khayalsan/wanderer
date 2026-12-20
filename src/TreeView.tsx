import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { demoFolder, type Entry, type Folder } from "./demo";

type Node = { item: Entry; level: number; parent: string | null };
const maxChildren = 500;

/** Lazy navigation and checked drag sources from the workspace root. */
export function TreeView({ root, rootLabel = "Home", enabled, native, showHidden, activeFolder, onOpen, dropTarget, onDragStart, onSuppressClick, transferRefresh }: { root: string; rootLabel?: string; enabled: boolean; native: boolean; showHidden: boolean; activeFolder: Folder | null; onOpen: (item: Entry) => void; dropTarget?: string | null;
  transferRefresh?: readonly string[];
  onDragStart?: (event: React.PointerEvent<HTMLDivElement>, item: Entry, parent: Folder, current: () => Folder | undefined) => void;
  onSuppressClick?: () => boolean;
}) {
  const [folders, setFolders] = useState<Map<string, Folder>>(new Map());
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const [pending, setPending] = useState<Set<string>>(new Set());
  const [errors, setErrors] = useState<Map<string, string>>(new Map());
  const [focused, setFocused] = useState(root);
  const epoch = useRef(0);
  const tokens = useRef(new Map<string, number>());
  const attempted = useRef(new Set<string>());
  const inFlight = useRef(new Set<string>());
  const rows = useRef(new Map<string, HTMLElement>());
  const dragState = useRef({ root, enabled, folders, expanded, showHidden, pending, errors });
  dragState.current = { root, enabled, folders, expanded, showHidden, pending, errors };
  useEffect(() => {
    ++epoch.current;
    tokens.current.clear(); attempted.current.clear(); inFlight.current.clear();
    setFolders(new Map()); setExpanded(new Set()); setPending(new Set()); setErrors(new Map()); setFocused(root);
  }, [root]);
  const load = useCallback(async (path: string, refresh = false) => {
    if (inFlight.current.has(path) || (!refresh && attempted.current.has(path))) return;
    attempted.current.add(path); inFlight.current.add(path);
    const generation = epoch.current;
    const token = (tokens.current.get(path) || 0) + 1;
    tokens.current.set(path, token);
    setPending(current => new Set(current).add(path));
    setErrors(current => { const next = new Map(current); next.delete(path); return next; });
    try {
      const folder = native ? await invoke<Folder>("list_folder", { path }) : demoFolder(path);
      if (generation !== epoch.current || tokens.current.get(path) !== token || folder.path !== path) return;
      setFolders(current => new Map(current).set(path, folder));
      setErrors(current => { const next = new Map(current); next.delete(path); return next; });
    } catch (cause) {
      if (generation === epoch.current && tokens.current.get(path) === token) setErrors(current => new Map(current).set(path, String(cause)));
    } finally {
      if (generation === epoch.current && tokens.current.get(path) === token) {
        inFlight.current.delete(path);
        setPending(current => { const next = new Set(current); next.delete(path); return next; });
      }
    }
  }, [native]);
  useEffect(() => {
    if (!enabled || !transferRefresh) return;
    for (const path of transferRefresh) {
      if (!attempted.current.has(path)) continue;
      // Supersede a listing that may have started before the transfer.
      inFlight.current.delete(path);
      void load(path, true);
    }
  }, [enabled, transferRefresh, load]);
  useEffect(() => { if (enabled && root) void load(root); }, [enabled, root, load]);
  useEffect(() => {
    if (!activeFolder || !attempted.current.has(activeFolder.path)) return;
    const path = activeFolder.path;
    tokens.current.set(path, (tokens.current.get(path) || 0) + 1);
    inFlight.current.delete(path);
    setPending(current => { const next = new Set(current); next.delete(path); return next; });
    setErrors(current => { const next = new Map(current); next.delete(path); return next; });
    setFolders(current => new Map(current).set(path, activeFolder));
  }, [activeFolder, root]);
  const nodes = useMemo(() => {
    const result: Node[] = [];
    const walk = (item: Entry, level: number, parent: string | null) => {
      result.push({ item, level, parent });
      if (item.kind !== "folder" || !expanded.has(item.path)) return;
      const children = (folders.get(item.path)?.entries || []).filter(child => showHidden || !child.hidden);
      for (const child of children.slice(0, maxChildren)) walk(child, level + 1, item.path);
    };
    if (root) walk({ name: rootLabel, path: root, kind: "folder", size: null, modified: null, hidden: false }, 1, null);
    return result;
  }, [root, rootLabel, folders, expanded, showHidden]);
  const toggle = (path: string) => {
    setExpanded(current => { const next = new Set(current); if (next.has(path)) next.delete(path); else next.add(path); return next; });
    if (!expanded.has(path)) void load(path, true);
  };
  const startNodeDrag = (event: React.PointerEvent<HTMLDivElement>, node: Node) => {
    const { parent, item } = node;
    const row = event.currentTarget;
    if (!onDragStart || !native || !enabled || !parent || item.kind === "link" || !event.isPrimary
      || event.button !== 0 || event.pointerType === "touch"
      || (event.target instanceof Element && event.target.closest("button, .tree-disclosure"))) return;
    const generation = epoch.current;
    const current = () => {
      const state = dragState.current;
      if (generation !== epoch.current || !row.isConnected || rows.current.get(item.path) !== row || state.root !== root
        || !state.enabled || !state.expanded.has(parent) || state.pending.has(parent) || state.errors.has(parent)) return undefined;
      const listing = state.folders.get(parent);
      return listing?.entries.some(entry => entry.path === item.path && entry.kind === item.kind && (state.showHidden || !entry.hidden))
        ? listing : undefined;
    };
    const listing = current();
    if (listing) onDragStart(event, item, listing, current);
  };
  const focusAt = (index: number) => {
    const target = nodes[index];
    if (!target) return;
    setFocused(target.item.path);
    requestAnimationFrame(() => rows.current.get(target.item.path)?.focus({ preventScroll: false }));
  };
  const onKey = (event: React.KeyboardEvent<HTMLDivElement>) => {
    if (event.target instanceof HTMLButtonElement) return;
    if (event.target === event.currentTarget) { if (nodes.length && ["ArrowDown", "Home"].includes(event.key)) { event.preventDefault(); event.stopPropagation(); focusAt(0); } return; }
    const index = nodes.findIndex(node => node.item.path === focused);
    const node = nodes[index];
    if (!node) return;
    if (event.key === "ArrowDown" || event.key === "ArrowUp" || event.key === "Home" || event.key === "End") {
      event.preventDefault(); event.stopPropagation();
      focusAt(event.key === "Home" ? 0 : event.key === "End" ? nodes.length - 1 : Math.max(0, Math.min(nodes.length - 1, index + (event.key === "ArrowDown" ? 1 : -1))));
    } else if (event.key === "ArrowRight" && node.item.kind === "folder") {
      event.preventDefault(); event.stopPropagation();
      if (!expanded.has(node.item.path)) toggle(node.item.path); else if (nodes[index + 1]?.parent === node.item.path) focusAt(index + 1);
    } else if (event.key === "ArrowLeft") {
      event.preventDefault(); event.stopPropagation();
      if (expanded.has(node.item.path)) toggle(node.item.path); else if (node.parent) focusAt(nodes.findIndex(item => item.item.path === node.parent));
    } else if (event.key === "Enter") { event.preventDefault(); event.stopPropagation(); onOpen(node.item); }
    else if (event.key === " " && node.item.kind === "folder") { event.preventDefault(); event.stopPropagation(); toggle(node.item.path); }
  };
  return <div className="folder-tree" role="tree" aria-label={`${rootLabel} folder tree`} onKeyDown={onKey}>
    {nodes.map((node, index) => <div key={node.item.path} id={`tree-node-${index}`} ref={element => { if (element) rows.current.set(node.item.path, element); else rows.current.delete(node.item.path); }} role="treeitem" aria-level={node.level} aria-expanded={node.item.kind === "folder" ? expanded.has(node.item.path) : undefined} aria-busy={pending.has(node.item.path)} aria-label={`${node.item.name}, ${node.item.kind}`} tabIndex={focused === node.item.path ? 0 : -1} data-path={node.item.path} data-tree-folder={node.item.kind === "folder" ? node.item.path : undefined} data-tree-name={node.item.kind === "folder" ? node.item.name : undefined} className={`tree-row ${dropTarget === node.item.path ? "drop-target" : ""}`} aria-current={activeFolder?.path === node.item.path ? "location" : undefined} style={{ paddingLeft: 6 + Math.min(node.level - 1, 6) * 12 }} onPointerDown={event => startNodeDrag(event, node)} onFocus={() => setFocused(node.item.path)} onClick={() => { if (onSuppressClick?.()) return; setFocused(node.item.path); if (node.item.kind === "folder") toggle(node.item.path); }} onDoubleClick={() => { if (!onSuppressClick?.()) onOpen(node.item); }}><span className="tree-disclosure" aria-hidden="true">{node.item.kind === "folder" && <svg width="11" height="11" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.25" strokeLinecap="round" strokeLinejoin="round"><path d={expanded.has(node.item.path) ? "m3 4.5 3 3 3-3" : "m4.5 3 3 3-3 3"}/></svg>}</span><span className="tree-glyph" aria-hidden="true"><svg width="15" height="15" viewBox="0 0 18 18" fill="none" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" strokeLinejoin="round">{node.item.kind === "folder" ? <path d="M2.5 5a1.5 1.5 0 0 1 1.5-1.5h3l1.5 1.7H14A1.5 1.5 0 0 1 15.5 6.7v6.8A1.5 1.5 0 0 1 14 15H4a1.5 1.5 0 0 1-1.5-1.5z"/> : <path d="M5 2.5h5l3 3v10H5z M10 2.5v3h3"/>}</svg></span><span className="tree-name">{node.item.name}</span>{pending.has(node.item.path) && !folders.has(node.item.path) && <span className="tree-note">Loading…</span>}{errors.has(node.item.path) && <span className="tree-note" role="alert">Unavailable</span>}{node.item.kind === "folder" && errors.has(node.item.path) && !pending.has(node.item.path) && <button type="button" className="tree-note" aria-label={`Retry ${node.item.name}`} onClick={event => { event.stopPropagation(); void load(node.item.path, true); }} onDoubleClick={event => event.stopPropagation()}>Retry</button>}{(folders.get(node.item.path)?.entries.length || 0) > maxChildren && <span className="tree-note">First {maxChildren} shown</span>}</div>)}
  </div>;
}
