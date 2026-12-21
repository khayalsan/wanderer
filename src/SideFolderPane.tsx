import type { CSSProperties, ReactNode } from "react";
import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { demoFolder, type Entry, type Folder } from "./demo";
import { displayPath } from "./displayPath";
import { defaultSort, nextSort, sortEntries, type SortKey } from "./sortEntries";
import { SortMenu } from "./SortMenu";
import { useFolderSizes } from "./useFolderSizes";
import { FolderSizeAction } from "./FolderSizeAction";
import { folderMeasureLabel, formatFolderSize, type FolderMeasure } from "./folderSizeScan";
import { beginRead, createWorkspace, finishRead } from "./tabNavigation";
import { PaneTransferMenu, type PaneTransferMode, type TransferPane } from "./PaneTransferControls";
import type { FolderLocation } from "./pathPlaces";
import { FolderSplitHandle } from "./FolderSplitLayout";
import { useFolderPaneZoom } from "./useFolderPaneZoom";
import "./SideFolderPane.css";

type Intent = { mode: "push" | "refresh"; path: string } | { mode: "back" | "forward" };
type GlyphName = "back" | "forward" | "up" | "close" | "folder" | "file" | "link";
type Props = {
  dock?: { "data-dock": string; "data-dock-shown": boolean; "data-dock-lifted"?: string; style?: CSSProperties };
  dockHandle?: ReactNode;
  start: string;
  primaryPath: string | null;
  native: boolean;
  hidden: boolean;
  closing: boolean;
  showHidden: boolean;
  sizesAvailable: boolean;
  automaticFolderSizes: boolean;
  transferEnabled: boolean;
  transferBlocked: boolean;
  transferDestination: TransferPane | null;
  refreshVersion: number;
  onTransferPaneChange: (pane: Folder | null) => void;
  onDesktopEntry?: (item: Entry, source: Folder, opener: HTMLElement | null) => void;
  onTransfer: (mode: PaneTransferMode, source: TransferPane, entries: Entry[], opener: HTMLElement | null) => void;
  transferTarget: boolean;
  onSuppressClick: () => boolean;
  onDragStart: (event: React.PointerEvent<HTMLDivElement>, source: Folder, entries: Entry[],
    current: () => Folder | null, activate: () => void) => void;
  resolve: (basePath: string, input: string) => Promise<FolderLocation>;
  onClose: () => void;
  onCompare?: (opener: HTMLButtonElement) => void;
  icon: (name: GlyphName, size: number) => ReactNode;
};

const overscan = 10;

export function SideFolderPane({ dock, dockHandle, start, primaryPath, native, hidden, closing, showHidden, sizesAvailable, automaticFolderSizes, transferEnabled, transferBlocked, transferDestination, refreshVersion, onTransferPaneChange, onTransfer, onDesktopEntry, transferTarget, onSuppressClick, onDragStart, resolve, onClose, onCompare, icon }: Props) {
  const prefix = useId();
  const [workspace, setWorkspace] = useState(createWorkspace<Folder>);
  const latest = useRef(workspace);
  const tab = workspace.tabs[0];
  const folder = tab.folder;
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState(defaultSort);
  const [selection, setSelection] = useState<string[]>([]);
  const [focused, setFocused] = useState<string | null>(null);
  const anchor = useRef<string | null>(null);
  const seenRefresh = useRef(refreshVersion);
  const [draft, setDraft] = useState(() => displayPath(start));
  const [initialTarget, setInitialTarget] = useState(start);
  const [message, setMessage] = useState("");
  const [resolving, setResolving] = useState(false);
  const pathTicket = useRef(0);
  const alive = useRef(false);
  const list = useRef<HTMLDivElement>(null);
  const fileZoom = useFolderPaneZoom("split", list);
  const rowHeight = fileZoom.layout.sideHeight;
  const [menu, setMenu] = useState<{ x: number; y: number; source: Folder; target: string | null; items: Entry[] } | null>(null);
  const currentPane = useRef<Folder | null>(null);
  const pathInput = useRef<HTMLInputElement>(null);
  const recoveryButton = useRef<HTMLButtonElement>(null);
  const [viewport, setViewport] = useState({ top: 0, height: 0 });

  function commit(next: typeof workspace) {
    latest.current = next;
    setWorkspace(next);
  }

  async function navigate(intent: Intent) {
    ++pathTicket.current;
    setResolving(false);
    setMessage("");
    const [started, token] = beginRead(latest.current, 1, intent);
    if (!token) return;
    if (!started.tabs[0].folder) {
      setInitialTarget(token.target);
      setDraft(displayPath(token.target));
    }
    commit(started);
    try {
      const result = native ? await invoke<Folder>("list_folder", { path: token.target }) : demoFolder(token.target);
      if (!alive.current) return;
      const current = latest.current;
      const next = finishRead(current, token, { folder: result });
      if (next === current) return;
      if (current.tabs[0].folder?.path !== result.path) {
        setSelection([]);
        setFocused(null);
        anchor.current = null;
        setQuery("");
        if (list.current) list.current.scrollTop = 0;
      }
      const remaining = new Set(result.entries.map(entry => entry.path));
      setSelection(selected => selected.filter(path => remaining.has(path)));
      setDraft(displayPath(result.path));
      commit(next);
    } catch (reason) {
      if (!alive.current) return;
      const current = latest.current;
      const next = finishRead(current, token, { error: String(reason) });
      if (next !== current) commit(next);
    }
  }

  useEffect(() => {
    alive.current = true;
    void navigate({ mode: "push", path: start });
    pathInput.current?.focus({ preventScroll: true });
    return () => { alive.current = false; ++pathTicket.current; };
  }, [start, native]);

  const matches = useMemo(() => {
    const filter = query.trim().toLocaleLowerCase();
    return (folder?.entries ?? []).filter(entry =>
      (showHidden || !entry.hidden) && (!filter || entry.name.toLocaleLowerCase().includes(filter)));
  }, [folder, query, showHidden]);
  const baseRows = useMemo(() => sortEntries(matches, sort), [matches, sort]);
  const sizePaths = useMemo(() => matches.filter(entry => entry.kind === "folder").map(entry => entry.path), [matches]);
  const sizeReady = sizesAvailable && !hidden && !closing && !tab.error
    && (!tab.pending || tab.pending.mode === "refresh");
  const sizeScope = useMemo(() => sizeReady && folder ? { folder } : null, [sizeReady, folder]);
  const visibleFirst = Math.floor(viewport.top / rowHeight);
  const visibleLast = Math.ceil((viewport.top + viewport.height) / rowHeight);
  const viewportReady = viewport.height > 0;
  const visibleSizePaths = useMemo(() => viewportReady
    ? baseRows.slice(visibleFirst, visibleLast).filter(entry => entry.kind === "folder").map(entry => entry.path)
    : [], [baseRows, visibleFirst, visibleLast, viewportReady]);
  const { measures, sorted, scanning, summary, calculate, stop } = useFolderSizes(
    sizeScope, sizePaths, visibleSizePaths, automaticFolderSizes && !transferBlocked && !transferTarget && !menu,
  );
  useEffect(() => {
    if (sort.key === "size" && sizeScope && sizePaths.length) calculate(false);
  }, [sort.key, sizeScope, sizePaths, calculate]);

  const entries = useMemo(() => sort.key === "size" && sorted.size
    ? sortEntries(matches, sort, sorted) : baseRows,
  [baseRows, matches, sort, sorted]);
  const { node: zoomList, reconcile: reconcileZoom } = fileZoom;
  useLayoutEffect(() => {
    if (!zoomList) return;
    const measure = () => {
      reconcileZoom({ selector: ".side-folder-rows", count: entries.length, columns: 1, rowHeight, inset: 0 });
      setViewport(current => current.top === zoomList.scrollTop && current.height === zoomList.clientHeight
        ? current : { top: zoomList.scrollTop, height: zoomList.clientHeight });
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(zoomList);
    return () => observer.disconnect();
  }, [zoomList, reconcileZoom, rowHeight, entries.length]);
  fileZoom.canZoom.current = () => !hidden && !closing && !transferBlocked && !transferTarget && !menu;
  function changeSort(key: SortKey) {
    setSort(current => nextSort(current, key));
  }
  const selected = useMemo(() => new Set(selection), [selection]);
  const selectedIndex = entries.findIndex(entry => entry.path === focused);
  const first = Math.min(entries.length, Math.max(0, Math.floor(viewport.top / rowHeight) - overscan));
  const last = Math.min(entries.length, Math.ceil((viewport.top + viewport.height) / rowHeight) + overscan);
  const activeElement = selectedIndex >= first && selectedIndex < last ? `${prefix}-option-${selectedIndex}` : undefined;

  async function submitPath() {
    if (!folder || tab.pending || resolving || !draft.trim()) return;
    const id = ++pathTicket.current;
    const base = folder.path;
    setMessage("");
    setResolving(true);
    try {
      const location = await resolve(base, draft.trim());
      if (!alive.current || pathTicket.current !== id || latest.current.tabs[0].folder?.path !== base) return;
      await navigate({ mode: "push", path: location.path });
    } catch (reason) {
      if (alive.current && pathTicket.current === id) setMessage(String(reason));
    } finally {
      if (alive.current && pathTicket.current === id) setResolving(false);
    }
  }

  function open(entry: Entry) {
    if (tab.pending || latest.current.tabs[0].folder?.path !== folder?.path) return;
    if (entry.kind === "folder") void navigate({ mode: "push", path: entry.path });
    else if (entry.kind === "file" && native) {
      const view = latest.current;
      setMessage("");
      void invoke<void>("open_file", { path: entry.path }).catch(reason => {
        if (alive.current && latest.current === view) setMessage(String(reason));
      });
    }
  }

  function selectIndex(index: number, extend = false, toggle = false) {
    const entry = entries[index];
    const view = list.current;
    if (!entry || !view) return;
    setFocused(entry.path);
    const startIndex = extend ? entries.findIndex(item => item.path === anchor.current) : -1;
    if (startIndex >= 0) {
      setSelection(entries.slice(Math.min(startIndex, index), Math.max(startIndex, index) + 1).map(item => item.path));
    } else {
      anchor.current = entry.path;
      setSelection(paths => toggle ? paths.includes(entry.path) ? paths.filter(path => path !== entry.path)
        : [...paths, entry.path] : [entry.path]);
    }
    const top = index * rowHeight;
    if (top < view.scrollTop) view.scrollTop = top;
    else if (top + rowHeight > view.scrollTop + view.clientHeight) view.scrollTop = top + rowHeight - view.clientHeight;
  }

  function recover(path: string) {
    pathInput.current?.focus({ preventScroll: true });
    void navigate({ mode: "push", path });
  }

  const parent = folder?.parent;
  const waiting = Boolean(tab.pending || resolving);
  const readyForTransfer = folder && !waiting && !hidden && !closing && !tab.error ? folder : null;
  useLayoutEffect(() => {
    currentPane.current = readyForTransfer;
    onTransferPaneChange(readyForTransfer);
  }, [readyForTransfer, onTransferPaneChange]);
  function currentFolder() {
    const current = latest.current.tabs[0];
    return alive.current && !current.pending && !current.error && current.folder?.path === currentPane.current?.path
      ? currentPane.current : null;
  }
  useLayoutEffect(() => () => onTransferPaneChange(null), [onTransferPaneChange]);
  useEffect(() => {
    if (seenRefresh.current === refreshVersion) return;
    seenRefresh.current = refreshVersion;
    const current = latest.current.tabs[0];
    if (current.folder && !current.pending) void navigate({ mode: "refresh", path: current.folder.path });
  }, [refreshVersion]);
  const transferItems = selection.length ? entries.filter(entry => selected.has(entry.path)) : [];
  const canTransfer = transferEnabled && !transferBlocked && readyForTransfer && transferDestination &&
    readyForTransfer.path !== transferDestination.path;
  function itemsFor(entry: Entry) {
    if (!selected.has(entry.path)) return [entry];
    return transferItems.length === selection.length ? transferItems : [];
  }
  function canCreateDesktopEntry(items: Entry[]) {
    return Boolean(onDesktopEntry && readyForTransfer && !transferBlocked && items.length === 1
      && items[0].kind === "file" && /\.appimage$/i.test(items[0].name));
  }
  function openTransferMenu(entry: Entry, x: number, y: number) {
    if (!readyForTransfer) return;
    const items = itemsFor(entry);
    if (!items.length || items.some(item => item.kind === "link") || (!canTransfer && !canCreateDesktopEntry(items))) return;
    setMenu({ x, y, source: readyForTransfer, target: canTransfer ? transferDestination.path : null, items });
  }
  const menuTransfer = menu && canTransfer && transferDestination.path === menu.target;
  const menuDesktopEntry = menu && canCreateDesktopEntry(menu.items);
  const menuVisible = menu && menu.source === readyForTransfer && (menuTransfer || menuDesktopEntry);
  useEffect(() => { if (!menuVisible) setMenu(null); }, [menuVisible]);
  const canRecover = !folder && Boolean(tab.error) && !waiting;
  const canUsePrimary = Boolean(primaryPath && primaryPath !== initialTarget);
  useEffect(() => {
    if (canRecover && document.activeElement === pathInput.current) recoveryButton.current?.focus();
  }, [canRecover]);
  return <section id="other-folder-pane" className="side-folder-pane" data-transfer-target={transferTarget} data-closing={closing} aria-label="Other folder" hidden={hidden} inert={closing} aria-hidden={closing || undefined} {...dock}
    onDragOver={event => { event.preventDefault(); event.dataTransfer.dropEffect = "none"; }}
    onDrop={event => { event.preventDefault(); event.stopPropagation(); }}>
    <div className="side-folder-controls">
      <button type="button" className="icon-button" aria-label="Back in other pane" disabled={tab.history.index < 1 || waiting}
        onClick={() => void navigate({ mode: "back" })}>{icon("back", 15)}</button>
      <button type="button" className="icon-button" aria-label="Forward in other pane" disabled={tab.history.index >= tab.history.paths.length - 1 || waiting}
        onClick={() => void navigate({ mode: "forward" })}>{icon("forward", 15)}</button>
      <button type="button" className="icon-button" aria-label="Parent folder in other pane" disabled={!parent || waiting}
        onClick={() => { if (parent) void navigate({ mode: "push", path: parent }); }}>{icon("up", 16)}</button>
      <form className="side-folder-path" onSubmit={event => { event.preventDefault(); void submitPath(); }}>
        <input ref={pathInput} aria-label="Other folder path" value={draft} spellCheck={false} autoComplete="off"
          readOnly={waiting || !folder} onChange={event => setDraft(event.currentTarget.value)} title={folder ? displayPath(folder.path) : draft}
          onKeyDown={event => {
            if (event.key === "Escape" && folder && !waiting) { event.preventDefault(); setDraft(displayPath(folder.path)); }
          }}/>
      </form>
      {dock ? dockHandle : <FolderSplitHandle/>}
      <button type="button" className="icon-button" aria-label="Close other folder" title="Close other folder" onClick={onClose}>{icon("close", 15)}</button>
    </div>
    <div className="side-folder-heading">
      <strong title={folder?.name}>{folder?.name ?? "Other folder"}</strong>
      <input type="search" placeholder="Find in folder" aria-label="Find in other folder" value={query}
        onChange={event => { setQuery(event.currentTarget.value); setSelection([]); setFocused(null); anchor.current = null; if (list.current) list.current.scrollTop = 0; }}/>
      {onCompare && <button type="button" className="new-folder-button" aria-label="Compare the two folders"
        onClick={event => onCompare(event.currentTarget)}>Compare</button>}
      {sizesAvailable && <div className="side-folder-size-controls" role="group" aria-label="Other pane file sizes and sorting">
        {!automaticFolderSizes && sizeScope && sizePaths.length > 0 &&
          <FolderSizeAction otherPane scanning={scanning} onToggle={() => { if (scanning) stop(); else calculate(); }}/>}
        <div className="sort-controls">
          <SortMenu key={folder?.path ?? ""} value={sort.key} onChange={changeSort}/>
          <button type="button" className="icon-button" title={sort.direction === "ascending" ? "Sort descending" : "Sort ascending"}
            aria-label={sort.direction === "ascending" ? "Sort other pane descending" : "Sort other pane ascending"}
            onClick={() => changeSort(sort.key)}>
            <span aria-hidden="true">{sort.direction === "ascending" ? "↑" : "↓"}</span>
          </button>
        </div>
      </div>}
    </div>
    {menu && menuVisible && <PaneTransferMenu x={menu.x} y={menu.y}
      host={list.current?.closest(".app-shell") ?? null}
      close={restore => { setMenu(null); if (restore) list.current?.focus({ preventScroll: true }); }}
      transfer={menuTransfer ? mode => { setMenu(null); onTransfer(mode, menu.source, menu.items, list.current); } : undefined}
      createDesktopEntry={menuDesktopEntry ? () => { setMenu(null); onDesktopEntry?.(menu.items[0], menu.source, list.current); } : undefined}/>}
    {(message || tab.error) && <p className="side-folder-message" role="alert">{message || tab.error}</p>}
    {canRecover && <div className="side-folder-recovery">
      {canUsePrimary && <button ref={recoveryButton} type="button" className="new-folder-button"
        onClick={() => { if (primaryPath) recover(primaryPath); }}>Use current folder</button>}
      <button ref={canUsePrimary ? undefined : recoveryButton} type="button" className="new-folder-button"
        onClick={() => recover(initialTarget)}>Retry</button>
    </div>}
    <div ref={fileZoom.bind} style={fileZoom.style} className="side-folder-list" role="listbox" aria-label="Files and folders in other pane" tabIndex={0}
      aria-activedescendant={activeElement} aria-multiselectable="true" aria-busy={waiting} onScroll={event => {
        const view = event.currentTarget; setViewport({ top: view.scrollTop, height: view.clientHeight });
      }} onKeyDown={event => {
        if (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) {
          const entry = selectedIndex >= 0 ? entries[selectedIndex] : transferItems[0];
          if (!entry || (!canTransfer && !canCreateDesktopEntry(itemsFor(entry)))) return;
          const rect = event.currentTarget.getBoundingClientRect();
          const row = activeElement && document.getElementById(activeElement)?.getBoundingClientRect();
          event.preventDefault();
          event.stopPropagation();
          openTransferMenu(entry, (row || rect).left + 20, (row || rect).top + 18);
          return;
        }
        if ((event.key === "F5" || ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "r")) && folder) {
          event.preventDefault();
          event.stopPropagation();
          if (!waiting) void navigate({ mode: "refresh", path: folder.path });
          return;
        }
        if ((event.ctrlKey || event.metaKey) && !event.altKey && event.key.toLowerCase() === "a") {
          event.preventDefault();
          event.stopPropagation();
          setSelection(entries.map(entry => entry.path));
          return;
        }
        if (event.ctrlKey || event.metaKey || event.altKey) return;
        if (["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) {
          event.preventDefault();
          event.stopPropagation();
          const index = event.key === "Home" ? 0 : event.key === "End" ? entries.length - 1 : selectedIndex < 0
            ? event.key === "ArrowDown" ? 0 : entries.length - 1
            : Math.max(0, Math.min(entries.length - 1, selectedIndex + (event.key === "ArrowDown" ? 1 : -1)));
          selectIndex(index, event.shiftKey);
        } else if (event.key === "Enter" && selectedIndex >= 0) {
          event.preventDefault();
          event.stopPropagation();
          open(entries[selectedIndex]);
        }
      }}>
      <div className="side-folder-rows" style={{ height: entries.length * rowHeight, "--side-row-height": `${rowHeight}px` } as CSSProperties}>
        <div className="side-folder-window" style={{ top: first * rowHeight }}>
          {entries.slice(first, last).map((entry, offset) => <div className="side-folder-row" role="option"
            id={`${prefix}-option-${first + offset}`} data-keyboard-current={selectedIndex === first + offset || undefined} aria-selected={selected.has(entry.path)} aria-posinset={first + offset + 1}
            aria-setsize={entries.length} key={entry.path}
            onPointerDown={event => {
              if (!transferEnabled || transferBlocked || !readyForTransfer) return;
              const items = itemsFor(entry);
              if (!items.length || items.some(item => item.kind === "link")) return;
              onDragStart(event, readyForTransfer, items, currentFolder, () => {
                if (!selected.has(entry.path)) selectIndex(first + offset);
                list.current?.focus({ preventScroll: true });
              });
            }}
            onContextMenu={event => {
              if (!canTransfer && !canCreateDesktopEntry(itemsFor(entry))) return;
              event.preventDefault(); event.stopPropagation();
              if (!selected.has(entry.path)) selectIndex(first + offset);
              openTransferMenu(entry, event.clientX, event.clientY);
            }}
            onClickCapture={event => {
              if (event.detail > 0 && onSuppressClick()) { event.preventDefault(); event.stopPropagation(); }
            }}
            onClick={event => {
              selectIndex(first + offset, event.shiftKey, event.ctrlKey || event.metaKey); list.current?.focus({ preventScroll: true });
            }} onDoubleClick={() => { if (!onSuppressClick()) open(entry); }} title={entry.name}>
            <span className={`file-symbol ${entry.kind}`}>{icon(entry.kind, 17)}</span><span className="side-folder-name">{entry.name}</span>
            {sizesAvailable && <SideFileSize entry={entry} measurement={measures.get(entry.path)}/>}
          </div>)}
        </div>
      </div>
      {!entries.length && !canRecover && <p className="side-folder-empty">{waiting ? "Opening folder" : folder ? query ? "No matching files" : "This folder is empty" : "Folder unavailable"}</p>}
    </div>
    <footer className="statusbar" role="status"><span>{`${selection.length ? `${selection.length} selected · ` : ""}${entries.length} ${entries.length === 1 ? "item" : "items"}`}</span>
      {summary && <span className="folder-sizes-status" title={summary}>{summary}</span>}{fileZoom.percent !== 100 && <button type="button" className="folder-pane-zoom-reset" aria-label={"Reset other pane file zoom, currently " + fileZoom.percent + "%"} title="Reset file zoom" onClick={fileZoom.reset}>{fileZoom.percent}%</button>}
    </footer>
  </section>;
}

function SideFileSize({ entry, measurement }: { entry: Entry; measurement: FolderMeasure | null | undefined }) {
  const size = entry.kind === "file" && entry.size !== null && Number.isFinite(entry.size) && entry.size >= 0
    ? BigInt(Math.trunc(entry.size)) : null;
  const label = measurement ? folderMeasureLabel(measurement) : measurement === null ? "Folder size unavailable" : undefined;
  return <span className="side-folder-size" title={label}>{measurement
    ? `${measurement.complete ? "" : "≥"}${formatFolderSize(measurement.bytes)}`
    : size !== null ? formatFolderSize(size) : "—"}</span>;
}
