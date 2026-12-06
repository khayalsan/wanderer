import { useCallback, useLayoutEffect, useRef, useState, type PointerEvent } from "react";
import type { Entry } from "./demo";
import { matchesSelectionTypes } from "./selectionScope";

type Rect = { left: number; top: number; width: number; height: number };
type Frame = { rect: Rect; paths: Set<string> };
type Layout = { left: number; top: number; height: number; pitch: number; widths: number[]; gap: number };
type Drag = {
  canvas: HTMLDivElement; id: number; raf: number; active: boolean;
  x: number; y: number; startX: number; startY: number; scroll: number; width: number;
  items: Entry[]; types: ReadonlySet<string>; base: string[]; layout: Layout;
  lastPaint?: { x: number; y: number; scroll: number; left: number; top: number };
};

function readLayout(canvas: HTMLDivElement, grid: boolean): Layout | null {
  const first = canvas.querySelector<HTMLElement>(".file-item[data-file-index]");
  if (!first?.parentElement) return null;
  const style = getComputedStyle(first.parentElement);
  const rect = first.getBoundingClientRect(), bounds = canvas.getBoundingClientRect();
  const widths = grid ? style.gridTemplateColumns.split(/\s+/).map(Number.parseFloat) : [rect.width];
  const gap = grid ? Number.parseFloat(style.columnGap) || 0 : 0;
  const pitch = rect.height + (Number.parseFloat(style.rowGap) || 0);
  if (!widths.length || widths.some(w => !Number.isFinite(w) || w <= 0) || pitch <= 0) return null;
  const index = Number(first.dataset.fileIndex);
  const column = index % widths.length;
  return {
    left: rect.left - bounds.left - canvas.clientLeft + canvas.scrollLeft
      - widths.slice(0, column).reduce((sum, width) => sum + width + gap, 0),
    top: rect.top - bounds.top - canvas.clientTop + canvas.scrollTop - Math.floor(index / widths.length) * pitch,
    height: rect.height, pitch, widths, gap,
  };
}

function makeFrame(drag: Drag): Frame {
  const canvas = drag.canvas, bounds = canvas.getBoundingClientRect();
  const offsetX = bounds.left + canvas.clientLeft, offsetY = bounds.top + canvas.clientTop;
  const clamp = (n: number, max: number) => Math.max(0, Math.min(n, max));
  const startX = drag.startX, startY = drag.startY + drag.scroll;
  const x = clamp(drag.x - offsetX, canvas.clientWidth), y = clamp(drag.y - offsetY, canvas.clientHeight) + canvas.scrollTop;
  const left = Math.min(startX, x), right = Math.max(startX, x);
  const top = Math.min(startY, y), bottom = Math.max(startY, y);
  const { layout } = drag, count = layout.widths.length;
  const fromRow = Math.max(0, Math.floor((top - layout.top) / layout.pitch));
  const toRow = Math.min(Math.ceil(drag.items.length / count) - 1, Math.floor((bottom - layout.top) / layout.pitch));
  const paths = new Set(drag.base);
  for (let row = fromRow; row <= toRow; row++) {
    const itemTop = layout.top + row * layout.pitch;
    if (itemTop + layout.height < top || itemTop > bottom) continue;
    let itemLeft = layout.left;
    for (let col = 0; col < count; col++) {
      const entry = drag.items[row * count + col], width = layout.widths[col];
      if (entry && itemLeft <= right && itemLeft + width >= left && matchesSelectionTypes(entry, drag.types)) paths.add(entry.path);
      itemLeft += width + layout.gap;
    }
  }
  const clippedTop = clamp(top - canvas.scrollTop, canvas.clientHeight);
  const clippedBottom = clamp(bottom - canvas.scrollTop, canvas.clientHeight);
  return { paths, rect: { left: offsetX + left, top: offsetY + clippedTop, width: right - left, height: clippedBottom - clippedTop } };
}

export function useMarquee(items: Entry[], types: ReadonlySet<string>, grid: boolean, tabId: number, blocked: boolean,
  isBusy: { current: boolean }, getBase: (types: ReadonlySet<string>) => string[], commit: (paths: string[]) => void) {
  const dragRef = useRef<Drag | null>(null);
  const [frame, setFrame] = useState<Frame | null>(null);

  const clear = useCallback(() => {
    const drag = dragRef.current;
    if (!drag) return;
    dragRef.current = null;
    isBusy.current = false;
    cancelAnimationFrame(drag.raf);
    if (drag.canvas.hasPointerCapture(drag.id)) drag.canvas.releasePointerCapture(drag.id);
    setFrame(null);
  }, [isBusy]);

  useLayoutEffect(() => { clear(); }, [items, types, grid, tabId, blocked, clear]);
  useLayoutEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (!dragRef.current) return;
      clear();
      if (event.key === "Escape") { event.preventDefault(); event.stopImmediatePropagation(); }
    };
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("blur", clear);
    return () => { window.removeEventListener("keydown", onKey, true); window.removeEventListener("blur", clear); clear(); };
  }, [clear]);

  const start = (event: PointerEvent<HTMLDivElement>) => {
    if (blocked || !items.length || dragRef.current || event.button !== 0 || !event.isPrimary || event.pointerType === "touch"
      || !(event.target instanceof Element) || event.target.closest("button,input,select,.file-columns,.state-view,.inline-rename-layer")) return;
    const canvas = event.currentTarget, bounds = canvas.getBoundingClientRect();
    const startX = event.clientX - bounds.left - canvas.clientLeft;
    const startY = event.clientY - bounds.top - canvas.clientTop;
    if (startX < 0 || startY < 0 || startX >= canvas.clientWidth || startY >= canvas.clientHeight) return;
    const layout = readLayout(canvas, grid);
    if (!layout) return;
    try { canvas.setPointerCapture(event.pointerId); } catch { return; }
    dragRef.current = { canvas, id: event.pointerId, raf: 0, active: false, x: event.clientX, y: event.clientY,
      startX, startY, scroll: canvas.scrollTop, width: canvas.clientWidth,
      items, types, base: event.ctrlKey || event.metaKey ? getBase(types) : [], layout };
    isBusy.current = true;
    event.preventDefault();
    canvas.focus({ preventScroll: true });
  };

  const tick = (drag: Drag) => {
    if (dragRef.current !== drag) return;
    if (drag.canvas.clientWidth !== drag.width) { clear(); return; }
    const bounds = drag.canvas.getBoundingClientRect();
    const upper = bounds.top + drag.canvas.clientTop + 24, lower = bounds.top + drag.canvas.clientTop + drag.canvas.clientHeight - 24;
    if (drag.y < upper) drag.canvas.scrollTop -= Math.min(20, Math.ceil((upper - drag.y) / 3));
    else if (drag.y > lower) drag.canvas.scrollTop += Math.min(20, Math.ceil((drag.y - lower) / 3));
    const paint = { x: drag.x, y: drag.y, scroll: drag.canvas.scrollTop, left: bounds.left, top: bounds.top };
    const previous = drag.lastPaint;
    if (!previous || paint.x !== previous.x || paint.y !== previous.y || paint.scroll !== previous.scroll ||
      paint.left !== previous.left || paint.top !== previous.top) {
      drag.lastPaint = paint;
      setFrame(makeFrame(drag));
    }
    drag.raf = requestAnimationFrame(() => tick(drag));
  };

  const move = (event: PointerEvent<HTMLDivElement>): boolean => {
    const drag = dragRef.current;
    if (!drag || drag.id !== event.pointerId) return false;
    if (!(event.buttons & 1) || drag.canvas.clientWidth !== drag.width) { clear(); return true; }
    drag.x = event.clientX;
    drag.y = event.clientY;
    if (!drag.active && Math.hypot(drag.x - (drag.startX + drag.canvas.getBoundingClientRect().left + drag.canvas.clientLeft),
      drag.y - (drag.startY + drag.canvas.getBoundingClientRect().top + drag.canvas.clientTop)) >= 6) {
      drag.active = true;
      drag.raf = requestAnimationFrame(() => tick(drag));
    }
    return true;
  };
  const end = (event: PointerEvent<HTMLDivElement>): boolean => {
    const drag = dragRef.current;
    if (!drag || drag.id !== event.pointerId) return false;
    drag.x = event.clientX; drag.y = event.clientY;
    const result = drag.active && drag.canvas.clientWidth === drag.width ? makeFrame(drag) : null;
    clear();
    if (result) commit(Array.from(result.paths));
    return true;
  };
  const cancel = (event: PointerEvent<HTMLDivElement>): boolean => {
    if (dragRef.current?.id !== event.pointerId) return false;
    clear();
    return true;
  };
  return { frame, start, move, end, cancel };
}
