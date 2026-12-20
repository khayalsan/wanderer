import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { demoFolder, type Folder } from "./demo";
import type { FolderLocation } from "./pathPlaces";
import { sortEntries, defaultSort } from "./sortEntries";
import "./FolderBreadcrumbs.css";

type Crumb = FolderLocation["ancestors"][number];
type OpenMenu = { crumb: Crumb; anchor: HTMLButtonElement; origin: string; currentChild?: string };
type Listing = { menu: OpenMenu; folder: Folder } | { menu: OpenMenu; error: string };

export function FolderBreadcrumbs({ crumbs, path, displayPath, native, showHidden, disabled, onNavigate, arrow, folderIcon }: {
  crumbs: Crumb[]; path: string; displayPath?: string; native: boolean; showHidden: boolean; disabled: boolean;
  onNavigate: (path: string) => void; arrow: ReactNode; folderIcon: ReactNode;
}) {
  const id = useId();
  const nav = useRef<HTMLElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const focusedMenu = useRef<OpenMenu | null>(null);
  const [menu, setMenu] = useState<OpenMenu | null>(null);
  const [listing, setListing] = useState<Listing | null>(null);
  const [slow, setSlow] = useState<OpenMenu | null>(null);
  const [position, setPosition] = useState<{ left: number; top: number; maxHeight: number } | null>(null);
  const open = !disabled && menu?.origin === path ? menu : null;
  const result = listing?.menu === open ? listing : null;
  const ready = result && "folder" in result ? result.folder : null;
  const children = useMemo(() => sortEntries((ready?.entries ?? []).filter(
    item => item.kind === "folder" && (showHidden || !item.hidden)), defaultSort), [ready, showHidden]);

  function close(restoreFocus: boolean) {
    setMenu(null);
    if (restoreFocus && open?.anchor.isConnected) open.anchor.focus({ preventScroll: true });
  }

  function toggle(index: number, anchor: HTMLButtonElement) {
    if (disabled) return;
    if (open?.anchor === anchor) return close(true);
    setMenu({ crumb: crumbs[index], anchor, origin: path, currentChild: crumbs[index + 1]?.path });
  }

  useEffect(() => {
    if (menu && !open) setMenu(null);
  }, [menu, open]);

  useLayoutEffect(() => {
    if (!open) return;
    const measure = () => {
      const rect = open.anchor.getBoundingClientRect();
      const bar = nav.current?.getBoundingClientRect();
      if (!bar || !rect.width || rect.right <= bar.left || rect.left >= bar.right) {
        setMenu(null);
        return;
      }
      const top = rect.bottom + 6;
      const width = Math.min(260, window.innerWidth - 16);
      setPosition({ left: Math.max(8, Math.min(rect.left, window.innerWidth - width - 8)), top,
        maxHeight: Math.max(0, Math.min(320, window.innerHeight - top - 8)) });
    };
    const observer = new ResizeObserver(measure);
    if (nav.current) observer.observe(nav.current);
    measure();
    window.addEventListener("resize", measure);
    return () => { observer.disconnect(); window.removeEventListener("resize", measure); };
  }, [open]);

  useLayoutEffect(() => {
    if (open && position && panel.current && focusedMenu.current !== open) {
      focusedMenu.current = open;
      panel.current.focus({ preventScroll: true });
    }
  }, [open, position]);

  useEffect(() => {
    if (!open) return;
    let live = true;
    const timer = window.setTimeout(() => { if (live) setSlow(open); }, 200);
    const read = native ? invoke<Folder>("list_folder", { path: open.crumb.path })
      : Promise.resolve().then(() => demoFolder(open.crumb.path));
    void read.then(
      folder => { if (live) setListing({ menu: open, folder }); },
      reason => { if (live) setListing({ menu: open, error: String(reason) }); },
    ).finally(() => window.clearTimeout(timer));
    const dismissOutside = (event: Event) => {
      if (event.target instanceof Node && (panel.current?.contains(event.target) || open.anchor.contains(event.target))) return;
      setMenu(current => current === open ? null : current);
    };
    document.addEventListener("pointerdown", dismissOutside, true);
    document.addEventListener("focusin", dismissOutside);
    return () => {
      live = false;
      window.clearTimeout(timer);
      document.removeEventListener("pointerdown", dismissOutside, true);
      document.removeEventListener("focusin", dismissOutside);
    };
  }, [open, native]);

  useLayoutEffect(() => {
    if (!ready || document.activeElement !== panel.current) return;
    panel.current?.querySelector<HTMLButtonElement>("button")?.focus({ preventScroll: true });
  }, [ready, children]);

  return <>
    <nav className="breadcrumbs" ref={nav} aria-label="Current folder">
      {crumbs.map((crumb, index) => {
        const current = index === crumbs.length - 1;
        const expanded = open?.crumb.path === crumb.path;
        return <span className="crumb-wrap" key={crumb.path}>
          <button type="button" className={current ? "crumb current" : "crumb"} aria-current={current ? "location" : undefined}
            onClick={() => { if (!current) { close(false); onNavigate(crumb.path); } }} disabled={current}
            title={current ? displayPath ?? crumb.label : crumb.label}>{crumb.label}</button>
          <button type="button" className="crumb-arrow" aria-label={`Show folders in ${crumb.label}`}
            aria-expanded={expanded} aria-controls={expanded && position ? id : undefined}
            onClick={event => toggle(index, event.currentTarget)} onKeyDown={event => {
              if (event.key === "ArrowDown" && !expanded) { event.preventDefault(); event.stopPropagation(); toggle(index, event.currentTarget); }
              if (event.key === "Escape" && expanded) { event.preventDefault(); event.stopPropagation(); close(true); }
            }}>{arrow}</button>
        </span>;
      })}
    </nav>
    {open && position && <div id={id} className="crumb-folder-menu" ref={panel} style={position}
      role="group" aria-label={`Folders in ${open.crumb.label}`} aria-busy={!result} tabIndex={-1}
      onKeyDown={event => {
        if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); close(true); return; }
        if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key) || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
        const buttons = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>("button"));
        if (!buttons.length) return;
        const current = buttons.indexOf(document.activeElement as HTMLButtonElement);
        const next = event.key === "Home" ? 0 : event.key === "End" ? buttons.length - 1 :
          (current + (event.key === "ArrowDown" || current < 0 ? 1 : -1) + buttons.length) % buttons.length;
        event.preventDefault(); event.stopPropagation(); buttons[next].focus();
      }}>
      {!result ? (slow === open ? <p role="status">Loading subfolders</p> : null)
        : "error" in result ? <p role="alert">{result.error || "Could not open this folder"}</p>
        : !children.length ? <p>No subfolders</p>
        : children.map(item => <button type="button" key={item.path}
          aria-current={item.path === open.currentChild ? "location" : undefined} onClick={() => {
            close(true);
            if (item.path !== path) onNavigate(item.path);
          }}>{folderIcon}<span>{item.name}</span></button>)}
    </div>}
  </>;
}
