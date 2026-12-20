import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties, type RefObject } from "react";
import "./FolderPaneZoom.css";

const zoomLevels = [75, 85, 100, 115, 130, 150] as const;
type ZoomLevel = typeof zoomLevels[number];
type Pane = "main" | "split";
const storageKey = (pane: Pane) => "wanderer.folder-pane-zoom.v1." + pane;

export function fileZoomLayout(percent: ZoomLevel) {
  const scale = percent / 100;
  const pixels = (base: number) => Math.round(base * scale);
  return { scale, listHeight: pixels(46), sideHeight: pixels(36), gridWidth: pixels(118), gridHeight: pixels(122) };
}

export function fileGridColumnCount(contentWidth: number, tileWidth: number) {
  return Math.max(1, Math.floor((contentWidth + 12) / (tileWidth + 12)));
}

function readZoom(pane: Pane): ZoomLevel {
  try {
    const value = Number(localStorage.getItem(storageKey(pane)));
    return zoomLevels.find(level => level === value) ?? 100;
  } catch { return 100; }
}

type ZoomAnchor = { index: number; rowFraction: number; offset: number };
type ZoomGeometry = {
  selector: string;
  count: number;
  columns: number;
  rowHeight: number;
  inset: number;
};

function contentTop(pane: HTMLElement, selector: string): number | undefined {
  const content = pane.querySelector(":scope > " + selector);
  return content && content.getBoundingClientRect().height > 0
    ? content.getBoundingClientRect().top - pane.getBoundingClientRect().top + pane.scrollTop - pane.clientTop
    : undefined;
}

function captureAnchor(pane: HTMLElement, geometry: ZoomGeometry, event?: WheelEvent): ZoomAnchor | null {
  const start = contentTop(pane, geometry.selector);
  if (start === undefined || !geometry.count) return null;
  const element = event?.target instanceof Element ? event.target.closest('[role="option"][aria-posinset]') : null;
  const bounds = pane.getBoundingClientRect();
  const index = element && pane.contains(element) ? Number(element.getAttribute("aria-posinset")) - 1 : -1;
  const offset = index >= 0 && event ? Math.max(0, Math.min(pane.clientHeight, event.clientY - bounds.top - pane.clientTop)) : 0;
  const rowPosition = pane.scrollTop + offset - start - geometry.inset;
  const row = index >= 0 ? Math.floor(index / geometry.columns) : Math.max(0, Math.floor(rowPosition / geometry.rowHeight));
  const rowFraction = Math.max(0, Math.min(1, rowPosition / geometry.rowHeight - row));
  return { index: Math.min(geometry.count - 1, index >= 0 ? index : row * geometry.columns), rowFraction, offset };
}

export function useFolderPaneZoom(pane: Pane, element: RefObject<HTMLDivElement | null>) {
  const [percent, setPercent] = useState(() => readZoom(pane));
  const [node, setNode] = useState<HTMLDivElement | null>(null);
  const targetScale = useRef(percent);
  const geometry = useRef<ZoomGeometry | null>(null);
  const canZoom = useRef<() => boolean>(() => true);
  const anchor = useRef<ZoomAnchor | null>(null);
  const wheel = useRef({ delta: 0, lastAt: 0 });
  const bind = useCallback((value: HTMLDivElement | null) => {
    if (!value) { anchor.current = null; geometry.current = null; }
    element.current = value;
    setNode(value);
  }, [element]);
  const change = useCallback((next: ZoomLevel, event?: WheelEvent) => {
    const view = element.current;
    if (!view || targetScale.current === next || !canZoom.current()) return false;
    if (geometry.current && !anchor.current) anchor.current = captureAnchor(view, geometry.current, event);
    targetScale.current = next;
    setPercent(next);
    return true;
  }, [element]);
  useEffect(() => {
    if (!node) return;
    const onWheel = (event: WheelEvent) => {
      if (!event.ctrlKey || event.deltaY === 0) return;
      // Prevent WebView/page zoom only in the pane under the pointer.
      if (event.cancelable) event.preventDefault();
      if (!canZoom.current()) { wheel.current.delta = 0; return; }
      const now = performance.now();
      const unit = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? 90 : 1;
      const delta = Math.max(-180, Math.min(180, event.deltaY * unit));
      const input = wheel.current;
      if (now - input.lastAt > 180 || Math.sign(delta) !== Math.sign(input.delta)) input.delta = 0;
      input.lastAt = now;
      input.delta += delta;
      // Small trackpad/pinch wheel events accumulate into one size step.
      if (Math.abs(input.delta) < 45) return;
      const index = zoomLevels.indexOf(targetScale.current);
      const next = zoomLevels[Math.max(0, Math.min(zoomLevels.length - 1, index - Math.sign(input.delta)))];
      input.delta = 0;
      change(next, event);
    };
    node.addEventListener("wheel", onWheel, { passive: false });
    return () => node.removeEventListener("wheel", onWheel);
  }, [node, change]);
  useEffect(() => {
    try { localStorage.setItem(storageKey(pane), String(percent)); } catch { /* Zoom still works for this session. */ }
  }, [pane, percent]);
  const reconcile = useCallback((next: ZoomGeometry) => {
    geometry.current = next;
    const view = element.current;
    const pending = anchor.current;
    anchor.current = null;
    if (!view || !pending || !next.count) return;
    const top = contentTop(view, next.selector);
    if (top !== undefined) view.scrollTop = Math.max(0, top + next.inset +
      (Math.floor(Math.min(next.count - 1, pending.index) / next.columns) + pending.rowFraction) * next.rowHeight - pending.offset);
  }, [element]);
  const layout = fileZoomLayout(percent);
  const style = useMemo(() => ({
    "--pane-file-scale": layout.scale,
    "--file-list-height": layout.listHeight + "px",
    "--file-grid-width": layout.gridWidth + "px",
    "--file-grid-height": layout.gridHeight + "px",
  }) as CSSProperties, [layout.scale, layout.listHeight, layout.gridWidth, layout.gridHeight]);
  function reset() {
    if (!change(100)) return;
    wheel.current.delta = 0;
    element.current?.focus({ preventScroll: true });
  }
  return { percent, layout, style, bind, node, reset, reconcile, canZoom };
}
