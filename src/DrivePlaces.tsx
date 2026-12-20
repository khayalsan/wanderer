import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useRef, useState } from "react";
import { displayPath } from "./displayPath";
import "./DrivePlaces.css";

type DrivePlace = { name: string; path: string; detail: string };
type Inventory =
  | { kind: "checking"; rows: DrivePlace[] }
  | { kind: "ready"; rows: DrivePlace[] }
  | { kind: "error"; rows: [] };

export function DrivePlaces({ visible, activePath, exclude, notePaths, onOpen }: {
  visible: boolean;
  activePath: string | undefined;
  exclude: string[];
  notePaths: (paths: string[]) => void;
  onOpen: (path: string) => void;
}) {
  const [inventory, setInventory] = useState<Inventory>({ kind: "checking", rows: [] });
  const request = useRef(0);
  const refresh = useCallback(async () => {
    const attempt = ++request.current;
    setInventory(current => ({ kind: "checking", rows: current.rows }));
    try {
      const rows = await invoke<DrivePlace[]>("list_drives");
      if (request.current !== attempt) return;
      notePaths(rows.map(row => row.path));
      setInventory({ kind: "ready", rows });
    } catch {
      if (request.current === attempt) setInventory({ kind: "error", rows: [] });
    }
  }, [notePaths]);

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

  const rows = inventory.rows.filter(row => !exclude.includes(row.path));
  return <section className="drive-places" aria-labelledby="drive-places-title" aria-busy={inventory.kind === "checking"}>
    <div className="sidebar-heading pins-heading">
      <span id="drive-places-title">Drives</span><span className="sidebar-rule"/>
      <button className="pin-add drive-refresh" type="button" aria-label="Refresh drives" title="Refresh drives"
        tabIndex={visible ? 0 : -1} aria-disabled={inventory.kind === "checking"}
        onClick={() => { if (inventory.kind !== "checking") void refresh(); }}>
        <svg width="13" height="13" viewBox="0 0 18 18" fill="none" stroke="currentColor" strokeWidth="1.45" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
          <path d="M15.7 8A6.75 6.75 0 1 0 15 12.5M15.7 3.7V8h-4.3"/>
        </svg>
      </button>
    </div>
    {rows.length > 0 && <nav aria-label="Local drives">{rows.map(row =>
      <button className={`place drive-place ${activePath === row.path ? "active" : ""}`} type="button"
        key={row.path} aria-label={`${row.name}, ${row.detail}`} aria-current={activePath === row.path ? "location" : undefined}
        title={`${displayPath(row.path)} · ${row.detail}`} tabIndex={visible ? 0 : -1} onClick={() => onOpen(row.path)}>
        <svg width="17" height="17" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
          <path d="M3 11.8 5.3 5h9.4l2.3 6.8M3 11.8v3.4a.8.8 0 0 0 .8.8h12.4a.8.8 0 0 0 .8-.8v-3.4H3Zm3 2.1h.1"/>
        </svg>
        <span className="drive-place-copy"><span>{row.name}</span><small>{row.detail}</small></span>
      </button>
    )}</nav>}
    {inventory.kind === "error" && <p className="pins-empty" role="status">Couldn’t refresh drives.</p>}
    {inventory.kind === "ready" && !rows.length && <p className="pins-empty" role="status">No other local drives.</p>}
  </section>;
}
