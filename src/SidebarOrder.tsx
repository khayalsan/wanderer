import { useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { startPointerReorder, type PointerReorderMotion } from "./pointerReorderMotion";
import { reorderSidebarItems, type SidebarOrderTarget } from "./sidebarOrderModel";
import "./SidebarOrder.css";

type Row = { path: string; label: string };
type Pickup = { source: string; target: SidebarOrderTarget | null };
type Gesture = { source: string; pointer: number; x: number; y: number; handle: HTMLButtonElement; row: HTMLElement; motion?: PointerReorderMotion };

export function SidebarOrder<T extends Row>({ label, items, visible, onReorder, children, empty }: {
  label: string;
  items: readonly T[];
  visible: boolean;
  onReorder: (source: string, target: SidebarOrderTarget) => void;
  children: (row: T) => ReactNode;
  empty?: ReactNode;
}) {
  const nav = useRef<HTMLElement>(null);
  const gesture = useRef<Gesture | null>(null);
  const restore = useRef<HTMLButtonElement | null>(null);
  const settleDrop = useRef<(() => void) | undefined>(undefined);
  const instructions = useId();
  const [pickup, setPickup] = useState<Pickup | null>(null);
  const [message, announce] = useState("");
  const enabled = visible && items.length > 1;

  function endGesture() {
    const drag = gesture.current;
    gesture.current = null;
    drag?.motion?.clear();
    if (drag?.handle.hasPointerCapture(drag.pointer)) drag.handle.releasePointerCapture(drag.pointer);
  }

  useEffect(() => {
    const source = gesture.current?.source ?? pickup?.source;
    if (!enabled || (source && !items.some(item => item.path === source))) {
      endGesture();
      setPickup(null);
    }
  }, [enabled, items, pickup]);
  useEffect(() => {
    function cancel() { endGesture(); setPickup(null); }
    function escape(event: KeyboardEvent) {
      if (event.key !== "Escape" || !gesture.current) return;
      event.preventDefault();
      event.stopPropagation();
      cancel();
    }
    window.addEventListener("blur", cancel);
    window.addEventListener("resize", cancel);
    window.addEventListener("keydown", escape, true);
    return () => {
      window.removeEventListener("blur", cancel);
      window.removeEventListener("resize", cancel);
      window.removeEventListener("keydown", escape, true);
      endGesture();
    };
  }, []);
  useLayoutEffect(() => {
    const settle = settleDrop.current;
    settleDrop.current = undefined;
    settle?.();
    const handle = restore.current;
    if (handle && enabled) {
      restore.current = null;
      if (handle.isConnected && (!document.activeElement || document.activeElement === document.body || document.activeElement === handle)) {
        handle.focus({ preventScroll: true });
      }
    }
  });

  function commit(source: string, target: SidebarOrderTarget | null, handle?: HTMLButtonElement) {
    setPickup(null);
    if (!target) return false;
    const reordered = reorderSidebarItems(items, source, target.path, target.placement);
    if (reordered !== items) {
      if (handle) restore.current = handle;
      onReorder(source, target);
      const row = items.find(item => item.path === source);
      announce(`${row?.label}, position ${reordered.findIndex(item => item.path === source) + 1} of ${reordered.length}.`);
      return true;
    }
    return false;
  }

  return <nav aria-label={label} className="sidebar-order" ref={nav}>
    {items.map((row, index) => <div key={row.path} className="sidebar-order-row" data-sidebar-order-row={row.path}
      data-reorder-source={pickup?.source === row.path || undefined}
      data-reorder-edge={pickup?.source !== row.path && pickup?.target?.path === row.path ? pickup.target.placement : undefined}>
      <div className="sidebar-order-link">{children(row)}</div>
      {enabled && <button type="button" className="sidebar-reorder-handle" title="Reorder"
        aria-label={`Reorder ${row.label}`} aria-describedby={instructions}
        aria-pressed={pickup?.source === row.path}
        onPointerDown={event => {
          if (!event.isPrimary || event.button !== 0 || gesture.current) return;
          const handle = event.currentTarget;
          const element = handle.parentElement;
          if (!element) return;
          try { handle.setPointerCapture(event.pointerId); } catch { return; }
          setPickup(null);
          gesture.current = { source: row.path, pointer: event.pointerId, x: event.clientX, y: event.clientY, handle, row: element };
        }}
        onPointerMove={event => {
          const drag = gesture.current;
          if (!drag || drag.pointer !== event.pointerId) return;
          if (!drag.motion && Math.hypot(event.clientX - drag.x, event.clientY - drag.y) < 5) return;
          if (nav.current) drag.motion ??= startPointerReorder(nav.current, drag.row, "[data-sidebar-order-row]", "y", drag.y) ?? undefined;
          if (drag.motion) {
            event.preventDefault();
            event.stopPropagation();
            drag.motion.move(event.clientX, event.clientY);
          }
        }}
        onPointerUp={event => {
          const drag = gesture.current;
          if (!drag || drag.pointer !== event.pointerId) return;
          const target = drag.motion?.target(event.clientX, event.clientY);
          const path = target?.item.dataset.sidebarOrderRow;
          if (drag.motion) {
            event.preventDefault();
            event.stopPropagation();
          }
          const settle = drag.motion?.prepareSettle();
          endGesture();
          settleDrop.current = settle;
          if (commit(drag.source, target && path ? { path, placement: target.after ? "after" : "before" } : null)) return;
          settleDrop.current = undefined;
          settle?.();
        }}
        onPointerCancel={event => {
          if (gesture.current?.pointer !== event.pointerId) return;
          endGesture();
          setPickup(null);
        }}
        onLostPointerCapture={event => {
          if (gesture.current?.pointer !== event.pointerId) return;
          endGesture();
          setPickup(null);
        }}
        onClick={event => {
          if (event.detail > 0 || gesture.current) return;
          if (pickup?.source === row.path) commit(row.path, pickup.target, event.currentTarget);
          else {
            setPickup({ source: row.path, target: null });
            announce(`${row.label}, position ${index + 1} of ${items.length}. Use the Up and Down arrow keys to choose a position.`);
          }
        }}
        onKeyDown={event => {
          // Holding the activation key must not immediately drop again.
          if (event.repeat && (event.key === " " || event.key === "Enter")) { event.preventDefault(); return; }
          if (pickup?.source !== row.path) return;
          if (event.key === "Escape") {
            event.preventDefault();
            event.stopPropagation();
            setPickup(null);
            announce("Reordering cancelled.");
          } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
            event.preventDefault();
            event.stopPropagation();
            const targetIndex = items.findIndex(item => item.path === pickup.target?.path);
            const current = targetIndex < 0 ? index : targetIndex;
            const next = Math.max(0, Math.min(items.length - 1, current + (event.key === "ArrowUp" ? -1 : 1)));
            setPickup({ ...pickup, target: next === index ? null : { path: items[next].path, placement: next < index ? "before" : "after" } });
            nav.current?.children[next]?.scrollIntoView({ block: "nearest" });
            announce(`Position ${next + 1} of ${items.length}.`);
          }
        }}
        onBlur={() => { if (!gesture.current && pickup) setPickup(null); }}>
        <svg width="13" height="16" viewBox="0 0 12 16" fill="currentColor" aria-hidden="true">
          {[3, 8, 13].map(y => <g key={y}><circle cx="3.5" cy={y} r="1"/><circle cx="8.5" cy={y} r="1"/></g>)}
        </svg>
      </button>}
    </div>)}
    {!items.length && empty}
    {enabled && <span id={instructions} className="sr-only">Drag to reorder. With a keyboard, press Enter, choose a position with the Up or Down arrow key, then press Enter again. Press Escape to cancel.</span>}
    <span className="sr-only" role="status" aria-atomic="true">{message}</span>
  </nav>;
}
