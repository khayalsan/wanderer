import { useLayoutEffect, useRef, useState, type PointerEvent } from "react";
import { dockLabels, type DockId, type DockPlacement, type DockRect } from "./dockLayout";
import "./DockHandle.css";

export type DockTarget = {
  panel: DockId;
  x: number;
  y: number;
  snap: { placement: DockPlacement; rect: DockRect } | null;
};

type PlacementOption = { placement: DockPlacement; label: string };
type Drag = { pointer: number; x: number; y: number; moved: boolean };

export function DockHandle({ id, placements, resolve, onTarget, onMove }: {
  id: DockId;
  placements: readonly PlacementOption[];
  resolve: (x: number, y: number) => DockTarget["snap"];
  onTarget: (target: DockTarget | null) => void;
  onMove: (placement: DockPlacement) => void;
}) {
  const button = useRef<HTMLButtonElement>(null);
  const drag = useRef<Drag | null>(null);
  const suppressClick = useRef(false);
  const callbacks = useRef({ resolve, onTarget, onMove });
  callbacks.current = { resolve, onTarget, onMove };
  const [menu, setMenu] = useState<{ left: number; top: number; maxHeight: number } | null>(null);
  const label = `Move ${dockLabels[id]}`;

  const finish = (event: PointerEvent<HTMLButtonElement>, commit: boolean) => {
    const current = drag.current;
    if (!current || current.pointer !== event.pointerId) return;
    drag.current = null;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
    if (!current.moved) return;
    suppressClick.current = true;
    callbacks.current.onTarget(null);
    if (!commit) return;
    const snap = callbacks.current.resolve(event.clientX, event.clientY);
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

  return <div className="dock-handle-wrap" onBlur={event => {
    if (!event.currentTarget.contains(event.relatedTarget)) setMenu(null);
  }} onKeyDown={event => {
    if (event.key === "Escape" && menu) { event.preventDefault(); event.stopPropagation(); setMenu(null); button.current?.focus(); }
  }}>
    <button type="button" className="dock-handle" ref={button} title={label} aria-label={label}
      aria-expanded={Boolean(menu)} aria-controls={menu ? `dock-menu-${id}` : undefined}
      onPointerDown={event => {
        if (event.button !== 0 || !event.isPrimary || drag.current) return;
        suppressClick.current = false;
        drag.current = { pointer: event.pointerId, x: event.clientX, y: event.clientY, moved: false };
        try { event.currentTarget.setPointerCapture(event.pointerId); } catch { drag.current = null; }
      }}
      onPointerMove={event => {
        const current = drag.current;
        if (!current || current.pointer !== event.pointerId) return;
        if (!current.moved && Math.hypot(event.clientX - current.x, event.clientY - current.y) < 6) return;
        current.moved = true;
        setMenu(null);
        callbacks.current.onTarget({ panel: id, x: event.clientX, y: event.clientY,
          snap: callbacks.current.resolve(event.clientX, event.clientY) });
      }}
      onPointerUp={event => finish(event, true)}
      onPointerCancel={event => finish(event, false)}
      onLostPointerCapture={event => finish(event, false)}
      onClick={event => {
        if (suppressClick.current && event.detail > 0) { suppressClick.current = false; return; }
        const rect = event.currentTarget.getBoundingClientRect();
        const visibleHeight = Math.min(304, window.innerHeight - 16);
        const top = rect.bottom + 6 + visibleHeight < window.innerHeight
          ? rect.bottom + 6 : Math.max(8, rect.top - visibleHeight - 6);
        setMenu(current => current ? null : {
          left: Math.max(8, Math.min(rect.left, window.innerWidth - 212)),
          top, maxHeight: Math.max(80, window.innerHeight - top - 8),
        });
      }}>
      <svg width="15" height="15" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">
        {[4, 8, 12].flatMap(y => [6, 10].map(x => <circle key={`${x}-${y}`} cx={x} cy={y} r="1"/>))}
      </svg>
    </button>
    {menu && <div className="dock-placement-menu" id={`dock-menu-${id}`} role="group" aria-label={label}
      style={{ left: menu.left, top: menu.top, maxHeight: menu.maxHeight }}>
      {placements.map(({ placement, label: optionLabel }, index) => <button key={`${placement.target}-${placement.edge}-${index}`}
        type="button" onClick={() => {
          callbacks.current.onMove(placement);
          setMenu(null);
          button.current?.focus({ preventScroll: true });
        }}>{optionLabel}</button>)}
    </div>}
  </div>;
}

export function DockTargets({ target }: { target: DockTarget }) {
  const rect = target.snap?.rect;
  const smallWidth = 116;
  const smallHeight = 38;
  return <div className="dock-drag-layer" aria-hidden="true">
    {rect && <div className="dock-drop-outline" style={{ left: rect.x, top: rect.y, width: rect.width, height: rect.height }}/>}
    <div className="dock-drag-ghost" data-snapped={Boolean(rect)} style={{
      left: rect ? rect.x : Math.max(8, Math.min(window.innerWidth - smallWidth - 8, target.x + 15)),
      top: rect ? rect.y : Math.max(8, Math.min(window.innerHeight - smallHeight - 8, target.y + 15)),
      width: rect ? rect.width : smallWidth,
      height: rect ? rect.height : smallHeight,
    }}><span>{dockLabels[target.panel]}</span></div>
  </div>;
}
