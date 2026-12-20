import { useId, useLayoutEffect, useRef, useState, type CSSProperties, type PointerEvent } from "react";
import { createPortal } from "react-dom";
import { dockLabels, type DockId, type DockPlacement, type DockRect } from "./dockLayout";
import "./DockHandle.css";

type HandleId = DockId | "other-folder";
const handleLabel = (id: HandleId) => id === "other-folder" ? "other folder" : dockLabels[id];

export type DockTarget<Id extends HandleId = DockId> = {
  panel: Id;
  x: number;
  y: number;
  origin?: DockRect;
  snap: { placement: DockPlacement; rect: DockRect; anchor: { x: number; y: number } } | null;
};

type PlacementOption = { placement: DockPlacement; label: string };
type Drag = { pointer: number; x: number; y: number; moved: boolean; origin?: DockRect };

export function DockHandle<Id extends HandleId>({ id, overlayHost, placements, getOrigin, resolve, onTarget, onMove }: {
  id: Id;
  overlayHost?: Element | null;
  placements: readonly PlacementOption[];
  getOrigin: () => DockRect | undefined;
  resolve: (x: number, y: number) => DockTarget<Id>["snap"];
  onTarget: (target: DockTarget<Id> | null) => void;
  onMove: (placement: DockPlacement) => void;
}) {
  const button = useRef<HTMLButtonElement>(null);
  const drag = useRef<Drag | null>(null);
  const menuNode = useRef<HTMLDivElement>(null);
  const suppressClick = useRef(false);
  const callbacks = useRef({ resolve, onTarget, onMove });
  callbacks.current = { resolve, onTarget, onMove };
  const [menu, setMenu] = useState<{ left: number; top: number; maxHeight: number; above: boolean } | null>(null);
  const menuId = useId();
  const label = `Move ${handleLabel(id)}`;

  const finish = (event: PointerEvent<HTMLButtonElement>, commit: boolean) => {
    const current = drag.current;
    if (!current || current.pointer !== event.pointerId) return;
    drag.current = null;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
    if (!current.moved) return;
    suppressClick.current = true;
    const snap = commit ? callbacks.current.resolve(event.clientX, event.clientY) : null;
    callbacks.current.onTarget(null);
    if (snap) callbacks.current.onMove(snap.placement);
  };

  useLayoutEffect(() => {
    const abort = () => {
      setMenu(null);
      const current = drag.current;
      if (!current) return;
      drag.current = null;
      if (button.current?.hasPointerCapture(current.pointer)) button.current.releasePointerCapture(current.pointer);
      suppressClick.current = current.moved;
      callbacks.current.onTarget(null);
    };
    const keydown = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || !drag.current?.moved) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      abort();
    };
    window.addEventListener("keydown", keydown, true);
    window.addEventListener("blur", abort);
    window.addEventListener("resize", abort);
    return () => {
      window.removeEventListener("keydown", keydown, true);
      window.removeEventListener("blur", abort);
      window.removeEventListener("resize", abort);
      abort();
    };
  }, []);

  useLayoutEffect(() => {
    if (menu && overlayHost) menuNode.current?.querySelector("button")?.focus({ preventScroll: true });
  }, [menu, overlayHost]);

  const menuContent = menu && <div ref={menuNode} className="dock-placement-menu" id={menuId} role="group" aria-label={label}
    data-open-above={menu.above || undefined} style={{ left: menu.left, top: menu.top, maxHeight: menu.maxHeight }}>
    {placements.map(({ placement, label: optionLabel }, index) => <button key={`${placement.target}-${placement.edge}-${index}`}
      type="button" onClick={() => {
        callbacks.current.onMove(placement);
        setMenu(null);
        button.current?.focus({ preventScroll: true });
      }}>{optionLabel}</button>)}
  </div>;
  return <div className="dock-handle-wrap" onBlur={event => {
    if (!event.currentTarget.contains(event.relatedTarget) && !menuNode.current?.contains(event.relatedTarget)) setMenu(null);
  }} onKeyDown={event => {
    if (event.key === "Escape" && menu) { event.preventDefault(); event.stopPropagation(); setMenu(null); button.current?.focus(); }
  }}>
    <button type="button" className="dock-handle" ref={button} title={label} aria-label={label}
      aria-expanded={Boolean(menu)} aria-controls={menu ? menuId : undefined}
      onPointerDown={event => {
        if (event.button !== 0 || !event.isPrimary || drag.current) return;
        suppressClick.current = false;
        drag.current = { pointer: event.pointerId, x: event.clientX, y: event.clientY, moved: false, origin: getOrigin() };
        try { event.currentTarget.setPointerCapture(event.pointerId); } catch { drag.current = null; }
      }}
      onPointerMove={event => {
        const current = drag.current;
        if (!current || current.pointer !== event.pointerId) return;
        if (!current.moved && Math.hypot(event.clientX - current.x, event.clientY - current.y) < 6) return;
        current.moved = true;
        setMenu(null);
        callbacks.current.onTarget({ panel: id, x: event.clientX, y: event.clientY, origin: current.origin,
          snap: callbacks.current.resolve(event.clientX, event.clientY) });
      }}
      onPointerUp={event => finish(event, true)}
      onPointerCancel={event => finish(event, false)}
      onLostPointerCapture={event => finish(event, false)}
      onClick={event => {
        if (suppressClick.current && event.detail > 0) { suppressClick.current = false; return; }
        const rect = event.currentTarget.getBoundingClientRect();
        const visibleHeight = Math.min(304, window.innerHeight - 16);
        const above = rect.bottom + 6 + visibleHeight >= window.innerHeight;
        const top = above ? Math.max(8, rect.top - visibleHeight - 6) : rect.bottom + 6;
        setMenu(current => current ? null : {
          left: Math.max(8, Math.min(rect.left, window.innerWidth - 212)),
          top, above, maxHeight: Math.max(80, window.innerHeight - top - 8),
        });
      }}>
      <svg width="15" height="15" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">
        {[4, 8, 12].flatMap(y => [6, 10].map(x => <circle key={`${x}-${y}`} cx={x} cy={y} r="1"/>))}
      </svg>
    </button>
    {overlayHost && menuContent ? createPortal(menuContent, overlayHost) : menuContent}
  </div>;
}

export function DockTargets<Id extends HandleId>({ target }: { target: DockTarget<Id> }) {
  const rect = target.snap?.rect;
  const smallWidth = 116;
  const smallHeight = 38;
  const left = Math.max(8, Math.min(window.innerWidth - smallWidth - 8, target.x + 15));
  const top = Math.max(8, Math.min(window.innerHeight - smallHeight - 8, target.y + 15));
  const hasSnapped = useRef(false);
  if (rect) hasSnapped.current = true;
  const origin = useRef(target.origin && !rect ? {
    dx: target.origin.x - left, dy: target.origin.y - top,
    sx: target.origin.width / smallWidth, sy: target.origin.height / smallHeight,
  } : undefined).current;
  return <div className="dock-drag-layer" aria-hidden="true">
    <div className="dock-drag-ghost" data-snapped={Boolean(rect)} data-origin={Boolean(origin) && !hasSnapped.current} style={{
      left: rect?.x ?? left, top: rect?.y ?? top,
      width: rect?.width ?? smallWidth, height: rect?.height ?? smallHeight,
      "--dock-lift-x": `${origin?.dx ?? 0}px`, "--dock-lift-y": `${origin?.dy ?? 0}px`,
      "--dock-lift-width": origin?.sx ?? 1, "--dock-lift-height": origin?.sy ?? 1,
    } as CSSProperties}><span>{target.panel === "other-folder" ? "Other folder" : handleLabel(target.panel)}</span></div>
  </div>;
}
