import { useEffect, useRef, type PointerEvent } from "react";
import type { DockSplitter } from "./dockLayout";

export function DockDivider({ split, label, onResize, onBusy }: {
  split: DockSplitter;
  label?: string;
  onResize: (id: string, ratio: number) => void;
  onBusy: (busy: boolean) => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const active = useRef<{ pointer: number; at: number; ratio: number; extent: number } | null>(null);
  const { rect, axis, id, ratio, extent, min, max } = split;
  const horizontal = axis === "x";
  const adjust = (next: number) => onResize(id, Math.min(max, Math.max(min, next)));
  const finish = (event: PointerEvent<HTMLDivElement>) => {
    if (active.current?.pointer !== event.pointerId) return;
    active.current = null;
    onBusy(false);
    if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
  };

  useEffect(() => {
    const stop = () => {
      const drag = active.current;
      if (!drag) return;
      active.current = null;
      onBusy(false);
      if (ref.current?.hasPointerCapture(drag.pointer)) ref.current.releasePointerCapture(drag.pointer);
    };
    window.addEventListener("blur", stop);
    window.addEventListener("resize", stop);
    return () => {
      window.removeEventListener("blur", stop);
      window.removeEventListener("resize", stop);
      stop();
    };
  }, [onBusy]);

  return <div ref={ref} role="separator" tabIndex={max - min > .005 ? 0 : -1}
    aria-label={label ?? (horizontal ? "Resize left and right panes" : "Resize upper and lower panes")}
    aria-orientation={horizontal ? "vertical" : "horizontal"}
    aria-valuemin={Math.round(min * 100)} aria-valuemax={Math.round(max * 100)} aria-valuenow={Math.round(ratio * 100)}
    className="dock-divider" data-axis={axis} data-fixed={max - min <= .005}
    style={{ left: rect.x, top: rect.y, width: rect.width, height: rect.height }}
    onPointerDown={event => {
      if (event.button !== 0 || !event.isPrimary || extent <= 0 || max - min <= .005) return;
      event.currentTarget.setPointerCapture(event.pointerId);
      active.current = { pointer: event.pointerId, at: horizontal ? event.clientX : event.clientY, ratio, extent };
      onBusy(true);
    }}
    onPointerMove={event => {
      const drag = active.current;
      if (drag?.pointer !== event.pointerId) return;
      adjust(drag.ratio + ((horizontal ? event.clientX : event.clientY) - drag.at) / drag.extent);
    }}
    onPointerUp={finish} onPointerCancel={finish} onLostPointerCapture={finish}
    onKeyDown={event => {
      const drag = active.current;
      if (drag && event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        active.current = null;
        onResize(id, drag.ratio);
        onBusy(false);
        if (event.currentTarget.hasPointerCapture(drag.pointer)) event.currentTarget.releasePointerCapture(drag.pointer);
        return;
      }
      if (extent <= 0) return;
      const direction = event.key === (horizontal ? "ArrowRight" : "ArrowDown") ? 1
        : event.key === (horizontal ? "ArrowLeft" : "ArrowUp") ? -1 : 0;
      if (!direction && event.key !== "Home" && event.key !== "End") return;
      event.preventDefault();
      event.stopPropagation();
      adjust(direction ? ratio + direction * (event.shiftKey ? 48 : 16) / extent : event.key === "Home" ? min : max);
    }}/>;
}
