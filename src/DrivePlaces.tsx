import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { displayPath } from "./displayPath";
import { sidebarFolderMenuTrigger, type SidebarFolderRequest } from "./SidebarFolderMenu";
import "./DrivePlaces.css";

type DrivePlace = { name: string; path: string; detail: string };
type SharePlace = { name: string; path: string | null; detail: string };
type StoragePlaces = { drives: DrivePlace[]; shares: SharePlace[] };
type Inventory = { kind: "checking" | "ready" | "error"; data: StoragePlaces };
const empty: StoragePlaces = { drives: [], shares: [] };

function StorageGlyph({ share = false }: { share?: boolean }) {
  return <svg width="17" height="17" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    {share ? <path d="M3 8V5h6l2 2h6v3M3 8v8h7m0-3h7m-3-3 3 3-3 3"/>
      : <path d="M3 11.8 5.3 5h9.4l2.3 6.8M3 11.8v3.4a.8.8 0 0 0 .8.8h12.4a.8.8 0 0 0 .8-.8v-3.4H3Zm3 2.1h.1"/>}
  </svg>;
}

export function DrivePlaces({ visible, activePath, exclude, notePaths, prepareRemoval, onOpen, onFolderMenu, windows }: {
  visible: boolean;
  windows: boolean;
  activePath: string | undefined;
  exclude: string[];
  notePaths: (paths: string[]) => void;
  prepareRemoval: () => (() => void) | undefined;
  onOpen: (path: string) => void;
  onFolderMenu: (request: SidebarFolderRequest) => void;
}) {
  const [inventory, setInventory] = useState<Inventory>({ kind: "checking", data: empty });
  const [removalHelpOpen, setRemovalHelpOpen] = useState(false);
  const request = useRef(0);
  const settleRemoval = useRef<(() => void) | undefined>(undefined);
  useLayoutEffect(() => {
    const settle = settleRemoval.current;
    settleRemoval.current = undefined;
    settle?.();
  });
  const refresh = useCallback(async () => {
    const attempt = ++request.current;
    setInventory(current => ({ kind: "checking", data: current.data }));
    try {
      const data = await invoke<StoragePlaces>("list_storage_places");
      if (request.current !== attempt) return;
      settleRemoval.current = prepareRemoval();
      notePaths(data.drives.map(row => row.path));
      setInventory({ kind: "ready", data });
    } catch {
      if (request.current !== attempt) return;
      settleRemoval.current = prepareRemoval();
      setInventory({ kind: "error", data: empty });
    }
  }, [notePaths, prepareRemoval]);

  useEffect(() => {
    if (!visible) return;
    void refresh();
    const afterFocus = () => { void refresh(); };
    window.addEventListener("focus", afterFocus);
    return () => {
      ++request.current;
      window.removeEventListener("focus", afterFocus);
    };
  }, [visible, refresh]);

  function openRow(row: { name: string; detail: string; path: string }, share = false) {
    const active = activePath === row.path;
    return <button className={`place drive-place ${active ? "active" : ""}`} type="button"
      key={row.path} aria-label={`${row.name}, ${row.detail}`} aria-current={active ? "location" : undefined}
      {...sidebarFolderMenuTrigger({ kind: share ? "share" : "drive", path: row.path, label: row.name }, onFolderMenu)}
      title={`${displayPath(row.path)} · ${row.detail}`} tabIndex={visible ? 0 : -1} onClick={() => onOpen(row.path)}>
      <StorageGlyph share={share}/>
      <span className="drive-place-copy"><span>{row.name}</span><small>{row.detail}</small></span>
    </button>;
  }

  const drives = inventory.data.drives.filter(row => !exclude.includes(row.path));
  const mounted = inventory.data.shares.flatMap(row => row.path === null ? [] : [{ ...row, path: row.path }]);
  const mapped = inventory.data.shares.filter(row => row.path === null);
  const checking = inventory.kind === "checking";

  return <>
    <section className="drive-places" aria-labelledby="drive-places-title" aria-busy={checking}>
      <div className="sidebar-heading pins-heading">
        <span id="drive-places-title">Drives</span><span className="sidebar-rule"/>
        <button className="pin-add drive-refresh" type="button" aria-label="Safe removal help" title="Safe removal help"
          tabIndex={visible ? 0 : -1} aria-expanded={removalHelpOpen} aria-controls="drive-removal-help"
          onClick={() => setRemovalHelpOpen(open => !open)}>
          <svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.35" strokeLinecap="round" aria-hidden="true">
            <circle cx="8" cy="8" r="6.4"/><path d="M8 7.3v3.5M8 5.1h.01"/>
          </svg>
        </button>
        <button className="pin-add drive-refresh" type="button" aria-label="Refresh drives and shares" title="Refresh drives and shares"
          tabIndex={visible ? 0 : -1} aria-disabled={checking} onClick={() => { if (!checking) void refresh(); }}>
          <svg width="13" height="13" viewBox="0 0 18 18" fill="none" stroke="currentColor" strokeWidth="1.45" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
            <path d="M15.7 8A6.75 6.75 0 1 0 15 12.5M15.7 3.7V8h-4.3"/>
          </svg>
        </button>
      </div>
      <p id="drive-removal-help" className="drive-removal-help" hidden={!removalHelpOpen}>
        Finish transfers and close files on the drive. {windows
          ? <>Use <strong>Safely Remove Hardware and Eject Media</strong> in the Windows notification area. Wait for Windows to say it’s safe to unplug.</>
          : <>Use <strong>Eject</strong> or <strong>Safely Remove</strong> in your desktop file manager if offered. Don’t unplug if the device is busy or another volume is still mounted.</>}
      </p>
      {drives.length > 0 && <nav aria-label="Local drives">{drives.map(row => openRow(row))}</nav>}
      {inventory.kind === "error" && <p className="pins-empty" role="status">Couldn’t refresh drives and shares.</p>}
      {inventory.kind === "ready" && !drives.length && <p className="pins-empty" role="status">No other local drives.</p>}
    </section>
    {(mounted.length > 0 || mapped.length > 0) && <section className="drive-places" aria-labelledby="shares-places-title" aria-busy={checking}>
      <div className="sidebar-heading pins-heading">
        <span id="shares-places-title">Shares</span><span className="sidebar-rule"/>
      </div>
      {mounted.length > 0 && <nav aria-label="Mounted shares">{mounted.map(row => openRow(row, true))}</nav>}
      {mapped.length > 0 && <ul className="mapped-shares" aria-label="Windows mapped drives">
        {mapped.map(row => <li key={row.name} title={`${row.name} · ${row.detail}`}>
          <StorageGlyph share/>
          <span className="drive-place-copy"><span>{row.name}</span><small>{row.detail}</small></span>
        </li>)}
      </ul>}
    </section>}
  </>;
}
