import { useEffect, useId, useLayoutEffect, useRef, useState, type PointerEvent, type ReactNode } from "react";
import { reorderSidebarItems, type SidebarOrderTarget } from "./sidebarOrderModel";
import "./SidebarOrder.css";

type Row = { path: string; label: string };
type Pickup = { source: string; target: SidebarOrderTarget | null; mode: "pointer" | "keyboard" };
type Gesture = { source: string; pointer: number; x: number; y: number; handle: HTMLButtonElement; dragging: boolean };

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
  const instructions = useId();
  const [pickup, setPickup] = useState<Pickup | null>(null);
  const [message, announce] = useState("");
  const enabled = visible && items.length > 1;

  function endGesture() {
    const drag = gesture.current;
    gesture.current = null;
    if (drag?.handle.hasPointerCapture(drag.pointer)) drag.handle.releasePointerCapture(drag.pointer);
  }

  useEffect(() => {
    if (!enabled || (pickup && !items.some(item => item.path === pickup.source))) {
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
    window.addEventListener("keydown", escape, true);
    return () => {
      window.removeEventListener("blur", cancel);
      window.removeEventListener("keydown", escape, true);
      endGesture();
    };
  }, []);
  useLayoutEffect(() => {
    const handle = restore.current;
    if (handle && enabled) {
      restore.current = null;
      if (handle.isConnected && (!document.activeElement || document.activeElement === document.body || document.activeElement === handle)) {
        handle.focus({ preventScroll: true });
      }
    }
  });

  function hit(event: PointerEvent<HTMLButtonElement>): SidebarOrderTarget | null {
    const row = document.elementFromPoint(event.clientX, event.clientY)?.closest<HTMLElement>("[data-sidebar-order-row]");
    if (!row || row.parentElement !== nav.current || row.closest("[inert]")) return null;
    const bounds = row.getBoundingClientRect();
    const path = row.dataset.sidebarOrderRow;
    return path ? { path, placement: event.clientY < bounds.top + bounds.height / 2 ? "before" : "after" } : null;
  }

  function commit(source: string, target: SidebarOrderTarget | null, handle?: HTMLButtonElement) {
    setPickup(null);
    if (!target) return;
    const reordered = reorderSidebarItems(items, source, target.path, target.placement);
    if (reordered !== items) {
      if (handle) restore.current = handle;
      onReorder(source, target);
      const row = items.find(item => item.path === source);
      announce(`${row?.label}, position ${reordered.findIndex(item => item.path === source) + 1} of ${reordered.length}.`);
    }
  }

  return <nav aria-label={label} className="sidebar-order" ref={nav}>
    {items.map((row, index) => <div key={row.path} className="sidebar-order-row" data-sidebar-order-row={row.path}
      data-reorder-source={pickup?.source === row.path || undefined}
      data-reorder-edge={pickup?.source !== row.path && pickup?.target?.path === row.path ? pickup.target.placement : undefined}>
      <div className="sidebar-order-link">{children(row)}</div>
      {enabled && <button type="button" className="sidebar-reorder-handle" title="Reorder"
        aria-label={`Reorder ${row.label}`} aria-describedby={instructions}
        aria-pressed={pickup?.mode === "keyboard" && pickup.source === row.path}
        onPointerDown={event => {
          if (!event.isPrimary || event.button !== 0 || gesture.current) return;
          try { event.currentTarget.setPointerCapture(event.pointerId); } catch { return; }
          setPickup(null);
          gesture.current = { source: row.path, pointer: event.pointerId, x: event.clientX, y: event.clientY, handle: event.currentTarget, dragging: false };
        }}
        onPointerMove={event => {
          const drag = gesture.current;
          if (!drag || drag.pointer !== event.pointerId) return;
          if (!drag.dragging && Math.hypot(event.clientX - drag.x, event.clientY - drag.y) < 5) return;
          drag.dragging = true;
          setPickup({ source: drag.source, target: hit(event), mode: "pointer" });
        }}
        onPointerUp={event => {
          const drag = gesture.current;
          if (!drag || drag.pointer !== event.pointerId) return;
          const target = drag.dragging ? hit(event) : null;
          endGesture();
          commit(drag.source, target);
        }}
        onPointerCancel={event => {
          if (gesture.current?.pointer !== event.pointerId) return;
          endGesture();
          setPickup(null);
        }}
        onLostPointerCapture={event => {
          if (gesture.current?.pointer !== event.pointerId) return;
          gesture.current = null;
          setPickup(null);
        }}
        onClick={event => {
          if (event.detail > 0 || gesture.current) return;
          if (pickup?.mode === "keyboard" && pickup.source === row.path) commit(row.path, pickup.target, event.currentTarget);
          else {
            setPickup({ source: row.path, target: null, mode: "keyboard" });
            announce(`${row.label}, position ${index + 1} of ${items.length}. Use the Up and Down arrow keys to choose a position.`);
          }
        }}
        onKeyDown={event => {
          // Holding the activation key must not immediately drop again.
          if (event.repeat && (event.key === " " || event.key === "Enter")) { event.preventDefault(); return; }
          if (pickup?.mode !== "keyboard" || pickup.source !== row.path) return;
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
        onBlur={() => { if (!gesture.current && pickup?.mode === "keyboard") setPickup(null); }}>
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
