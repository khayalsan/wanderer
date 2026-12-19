import { useLayoutEffect, useRef, useState } from "react";
import "./QuickPreviewImage.css";

const levels = [1, 1.25, 1.5, 2, 3, 4] as const;
const padding = 18;

export function QuickPreviewImage({ src, name }: { src: string; name: string }) {
  const viewport = useRef<HTMLDivElement>(null);
  const center = useRef<{ x: number; y: number } | null>(null);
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
      const { clientWidth: width, clientHeight: height } = node;
      setSize(old => old.width === width && old.height === height ? old : { width, height });
    };
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    measure();
    return () => observer.disconnect();
  }, []);

  function changeLevel(next: number) {
    const node = viewport.current;
    if (!node || !natural || next === level || next < 0 || next >= levels.length) return;
    center.current = {
      x: (node.scrollLeft + node.clientWidth / 2) / Math.max(1, node.scrollWidth),
      y: (node.scrollTop + node.clientHeight / 2) / Math.max(1, node.scrollHeight),
    };
    setLevel(next);
  }

  useLayoutEffect(() => {
    const node = viewport.current, position = center.current;
    if (!node || !position) return;
    center.current = null;
    node.scrollLeft = level === 0 ? 0 : position.x * node.scrollWidth - node.clientWidth / 2;
    node.scrollTop = level === 0 ? 0 : position.y * node.scrollHeight - node.clientHeight / 2;
  }, [level]);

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
        <img src={src} alt={name} draggable={false} onLoad={event => {
          const { naturalWidth: width, naturalHeight: height } = event.currentTarget;
          if (width && height) setNatural({ width, height });
        }} style={{ width: natural ? natural.width * fit * zoom : 0, height: natural ? natural.height * fit * zoom : 0 }}/>
      </div>
    </div>
  </div>;
}
