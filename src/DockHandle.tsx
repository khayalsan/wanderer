import { useLayoutEffect, useRef, useState, type PointerEvent } from "react";
import { dockLabels, dockZones, type DockId, type DockZone } from "./dockLayout";

export type DockTarget = { zone: DockZone | null; panel: DockId };
const titles: Record<DockZone, string> = { left: "Left", right: "Right", bottom: "Bottom" };

function zoneAt(x: number, y: number): DockZone | null {
  if (window.innerWidth < 900 || window.innerHeight < 540) return null;
  const top = document.querySelector(".tab-strip")?.getBoundingClientRect().bottom ?? 102;
  const width = window.innerWidth;
  if (x < 0 || y < top || x > width || y > window.innerHeight) return null;
  if (y > top + (window.innerHeight - top) * .75) return "bottom";
  if (x <= width * .25) return "left";
  if (x >= width * .75) return "right";
  return null;
}

export function DockHandle({ id, current, canMove, onTarget, onMove }: {
  id: DockId; current: DockZone; canMove: (zone: DockZone) => boolean;
  onTarget: (target: DockTarget | null) => void; onMove: (zone: DockZone) => void;
}) {
  const button = useRef<HTMLButtonElement>(null);
  const drag = useRef<{ id: number; x: number; y: number; moved: boolean } | null>(null);
  const suppress = useRef(false);
  const [menu, setMenu] = useState<{ left: number; top: number } | null>(null);
  const label = `Move ${dockLabels[id]}`;

  const clear = (event: PointerEvent<HTMLButtonElement>, commit: boolean) => {
    const state = drag.current;
    if (!state || state.id !== event.pointerId) return;
    drag.current = null;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
    if (!state.moved) return;
    suppress.current = true;
    onTarget(null);
    const zone = commit ? zoneAt(event.clientX, event.clientY) : null;
    if (zone && canMove(zone)) onMove(zone);
  };

  useLayoutEffect(() => {
    const close = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || !drag.current?.moved) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      const pointer = drag.current.id;
      drag.current = null;
      if (button.current?.hasPointerCapture(pointer)) button.current.releasePointerCapture(pointer);
      suppress.current = true;
      onTarget(null);
    };
    const abort = () => {
      setMenu(null);
      if (!drag.current) return;
      const pointer = drag.current.id;
      drag.current = null;
      if (button.current?.hasPointerCapture(pointer)) button.current.releasePointerCapture(pointer);
      suppress.current = true;
      onTarget(null);
    };
    window.addEventListener("keydown", close, true);
    window.addEventListener("blur", abort);
    window.addEventListener("resize", abort);
    return () => {
      window.removeEventListener("keydown", close, true);
      window.removeEventListener("blur", abort);
      window.removeEventListener("resize", abort);
    };
  }, [onTarget]);

  return <div className="dock-handle-wrap" onBlur={event => {
    if (!event.currentTarget.contains(event.relatedTarget)) setMenu(null);
  }} onKeyDown={event => {
    if (event.key === "Escape" && menu) { event.preventDefault(); event.stopPropagation(); setMenu(null); button.current?.focus(); }
  }}>
    <button type="button" className="dock-handle" ref={button} title={label} aria-label={label}
      aria-expanded={Boolean(menu)} aria-controls={menu ? `dock-menu-${id}` : undefined}
      onPointerDown={event => {
        if (event.button !== 0 || !event.isPrimary || drag.current) return;
        suppress.current = false;
        drag.current = { id: event.pointerId, x: event.clientX, y: event.clientY, moved: false };
        try { event.currentTarget.setPointerCapture(event.pointerId); } catch { drag.current = null; }
      }}
      onPointerMove={event => {
        const state = drag.current;
        if (!state || state.id !== event.pointerId) return;
        if (!state.moved && Math.hypot(event.clientX - state.x, event.clientY - state.y) < 6) return;
        state.moved = true;
        setMenu(null);
        const zone = zoneAt(event.clientX, event.clientY);
        onTarget({ panel: id, zone: zone && canMove(zone) ? zone : null });
      }}
      onPointerUp={event => clear(event, true)}
      onPointerCancel={event => clear(event, false)}
      onLostPointerCapture={event => clear(event, false)}
      onClick={event => {
        if (suppress.current && event.detail > 0) { suppress.current = false; return; }
        const rect = event.currentTarget.getBoundingClientRect();
        setMenu(value => value ? null : {
          left: Math.max(8, Math.min(rect.left, window.innerWidth - 156)),
          top: rect.bottom + 142 < window.innerHeight ? rect.bottom + 5 : Math.max(8, rect.top - 137),
        });
      }}>
      <svg width="15" height="15" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">
        {[4, 8, 12].flatMap(y => [6, 10].map(x => <circle key={`${x}-${y}`} cx={x} cy={y} r="1"/>))}
      </svg>
    </button>
    {menu && <div className="dock-placement-menu" id={`dock-menu-${id}`} role="group" aria-label={label} style={menu}>
      {dockZones.map(zone => <button key={zone} type="button" disabled={!canMove(zone)} onClick={() => {
        onMove(zone); setMenu(null); button.current?.focus({ preventScroll: true });
      }}>{titles[zone]}{current === zone ? " ✓" : ""}</button>)}
    </div>}
  </div>;
}

export function DockTargets({ target, canMove }: { target: DockTarget; canMove: (zone: DockZone) => boolean }) {
  return <div className="dock-targets" aria-hidden="true">
    {dockZones.filter(canMove).map(zone => <div key={zone} className={`dock-target dock-target-${zone}`} data-active={target.zone === zone}>{titles[zone]}</div>)}
  </div>;
}
