import { useCallback, useLayoutEffect, useRef, useState, type PointerEvent } from "react";
import "./QuickPreviewImage.css";

const levels = [1, 1.25, 1.5, 2, 3, 4] as const;
const padding = 18;
const wheelStep = 40;
const clamp = (value: number, min: number, max: number) => Math.min(max, Math.max(min, value));

export function QuickPreviewImage({ src, name }: { src: string; name: string }) {
  const viewport = useRef<HTMLDivElement>(null);
  const image = useRef<HTMLImageElement>(null);
  const anchor = useRef<{ x: number; y: number; localX: number; localY: number } | null>(null);
  const wheel = useRef({ amount: 0, at: 0 });
  const drag = useRef<{ id: number; x: number; y: number; left: number; top: number } | null>(null);
  const [dragging, setDragging] = useState(false);
  const [natural, setNatural] = useState<{ width: number; height: number } | null>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  const [level, setLevel] = useState(0);
  const zoom = levels[level];
  const fit = natural ? Math.min(1, Math.max(1, size.width - padding * 2) / natural.width,
    Math.max(1, size.height - padding * 2) / natural.height) : 1;

  useLayoutEffect(() => {
    const node = viewport.current;
    if (!node) return;
    const measure = () => {
      // Keep fit independent of scrollbars appearing at higher zoom levels.
      const { offsetWidth: width, offsetHeight: height } = node;
      setSize(old => old.width === width && old.height === height ? old : { width, height });
    };
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    measure();
    return () => observer.disconnect();
  }, []);

  const changeLevel = useCallback((next: number, pointer?: { x: number; y: number }) => {
    const node = viewport.current;
    const picture = image.current;
    if (!node || !picture || !natural || next === level || next < 0 || next >= levels.length) return;
    const view = node.getBoundingClientRect();
    const box = picture.getBoundingClientRect();
    if (box.width && box.height) {
      const left = view.left + node.clientLeft;
      const top = view.top + node.clientTop;
      const x = clamp(pointer?.x ?? left + node.clientWidth / 2, box.left, box.right);
      const y = clamp(pointer?.y ?? top + node.clientHeight / 2, box.top, box.bottom);
      anchor.current = { x: (x - box.left) / box.width, y: (y - box.top) / box.height, localX: x - left, localY: y - top };
    }
    setLevel(next);
  }, [level, natural]);

  useLayoutEffect(() => {
    const node = viewport.current, picture = image.current;
    const position = anchor.current;
    anchor.current = null;
    if (!node || !picture) return;
    if (level === 0) {
      node.scrollTo(0, 0);
    } else if (position) {
      const view = node.getBoundingClientRect();
      const box = picture.getBoundingClientRect();
      node.scrollLeft += box.left + position.x * box.width - view.left - node.clientLeft - position.localX;
      node.scrollTop += box.top + position.y * box.height - view.top - node.clientTop - position.localY;
    }
  }, [level]);

  useLayoutEffect(() => {
    const node = viewport.current;
    if (!node) return;
    const onWheel = (event: WheelEvent) => {
      const horizontal = Math.abs(event.deltaX) > Math.abs(event.deltaY);
      // Leave trackpad side-scroll and Shift+wheel available for panning.
      if (!event.ctrlKey && !event.metaKey && (horizontal || event.shiftKey)) {
        wheel.current = { amount: 0, at: 0 };
        return;
      }
      event.preventDefault();
      if (!natural || !event.deltaY || drag.current) return;
      const unit = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? 120 : 1;
      const delta = clamp(event.deltaY * unit, -120, 120);
      const previous = wheel.current;
      const sign = Math.sign(delta);
      const amount = (event.timeStamp - previous.at <= 250 && Math.sign(previous.amount) === sign ? previous.amount : 0) + delta;
      if (Math.abs(amount) < wheelStep) {
        wheel.current = { amount, at: event.timeStamp };
        return;
      }
      wheel.current = { amount: 0, at: event.timeStamp };
      changeLevel(level - sign, { x: event.clientX, y: event.clientY });
    };
    node.addEventListener("wheel", onWheel, { passive: false });
    return () => node.removeEventListener("wheel", onWheel);
  }, [changeLevel, level, natural]);

  function startPan(event: PointerEvent<HTMLDivElement>) {
    const node = event.currentTarget;
    if (event.button !== 0 || !event.isPrimary || event.pointerType === "touch" || event.target !== image.current ||
      (node.scrollWidth <= node.clientWidth && node.scrollHeight <= node.clientHeight)) return;
    try { node.setPointerCapture(event.pointerId); } catch { return; }
    event.preventDefault();
    node.focus({ preventScroll: true });
    drag.current = { id: event.pointerId, x: event.clientX, y: event.clientY, left: node.scrollLeft, top: node.scrollTop };
    setDragging(true);
  }

  function movePan(event: PointerEvent<HTMLDivElement>) {
    const active = drag.current;
    if (!active || active.id !== event.pointerId) return;
    event.currentTarget.scrollLeft = active.left - (event.clientX - active.x);
    event.currentTarget.scrollTop = active.top - (event.clientY - active.y);
  }

  function endPan(event: PointerEvent<HTMLDivElement>) {
    if (drag.current?.id !== event.pointerId) return;
    drag.current = null;
    setDragging(false);
  }

  return <div className="quick-preview-picture" onKeyDown={event => {
    if (event.altKey || event.ctrlKey || event.metaKey) return;
    const next = event.key === "+" || event.key === "=" ? level + 1
      : event.key === "-" ? level - 1 : event.key === "0" ? 0 : null;
    if (next !== null) {
      event.preventDefault();
      event.stopPropagation();
      changeLevel(next);
    }
  }}>
    <div className="quick-preview-zoom" role="group" aria-label="Image zoom">
      <button type="button" className="icon-button" aria-label="Zoom out" title="Zoom out (−)"
        aria-disabled={!natural || level === 0} onClick={() => changeLevel(level - 1)}>−</button>
      <button type="button" className="quick-preview-fit" aria-label="Fit image" title="Fit image (0)"
        aria-disabled={!natural || level === 0} onClick={() => changeLevel(0)}>
        <span aria-hidden="true">{level === 0 ? "Fit" : `${Math.round(zoom * 100)}%`}</span>
      </button>
      <button type="button" className="icon-button" aria-label="Zoom in" title="Zoom in (+)"
        aria-disabled={!natural || level === levels.length - 1} onClick={() => changeLevel(level + 1)}>+</button>
      <span className="sr-only" role="status">{level === 0 ? "Fit to preview" : `${Math.round(zoom * 100)} percent of fit size`}</span>
    </div>
    <div className="quick-preview-image-viewport" ref={viewport} tabIndex={0} role="region" aria-label="Image preview"
      data-zoomed={level > 0} data-dragging={dragging}
      onPointerDown={startPan} onPointerMove={movePan}
      onPointerUp={endPan} onPointerCancel={endPan} onLostPointerCapture={endPan}
      onKeyDown={event => {
        const node = event.currentTarget;
        if (level > 0 && !event.altKey && !event.ctrlKey && !event.metaKey && !event.shiftKey &&
          node.scrollWidth > node.clientWidth && (event.key === "ArrowLeft" || event.key === "ArrowRight")) {
          event.preventDefault();
          event.stopPropagation();
          node.scrollLeft += event.key === "ArrowLeft" ? -48 : 48;
        }
      }}>
      <div className="quick-preview-image-stage">
        <img ref={image} src={src} alt={name} draggable={false} onLoad={event => {
          const { naturalWidth: width, naturalHeight: height } = event.currentTarget;
          if (width && height) setNatural({ width, height });
        }} style={{ width: natural ? natural.width * fit * zoom : 0, height: natural ? natural.height * fit * zoom : 0 }}/>
      </div>
    </div>
  </div>;
}
