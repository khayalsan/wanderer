import { createContext, useContext, useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { DockDivider } from "./DockDivider";
import { DockHandle, DockTargets, type DockTarget } from "./DockHandle";
import type { DockEdge, DockRect, DockSplitter } from "./dockLayout";
import "./FolderSplitLayout.css";

const preferenceKey = "wanderer.folder-split.v1";
const edges = ["left", "right", "top", "bottom"] as const;
const edgeLabels: Record<DockEdge, string> = { left: "Left", right: "Right", top: "Above", bottom: "Below" };
const narrowWidth = 475;
type Preference = { edge: DockEdge; x: number; y: number };
type Size = { width: number; height: number };
const defaultPreference: Preference = { edge: "right", x: .5, y: .5 };
const handleContext = createContext<ReactNode>(null);
const isHorizontal = (edge: DockEdge) => edge === "left" || edge === "right";
const isFirst = (edge: DockEdge) => edge === "left" || edge === "top";
const clamp = (value: number, min: number, max: number) => Math.min(max, Math.max(min, value));

function readPreference(): Preference {
  try {
    const saved = JSON.parse(localStorage.getItem(preferenceKey) ?? "null") as Partial<Preference> | null;
    if (saved && saved.edge && edges.includes(saved.edge) &&
      typeof saved.x === "number" && Number.isFinite(saved.x) && typeof saved.y === "number" && Number.isFinite(saved.y)) {
      return { edge: saved.edge, x: clamp(saved.x, 0, 1), y: clamp(saved.y, 0, 1) };
    }
  } catch { /* A blocked or invalid preference should not prevent browsing. */ }
  return defaultPreference;
}

function splitGeometry(edge: DockEdge, size: Size, preference: Preference, dividerSize: number) {
  const horizontal = isHorizontal(edge);
  const axis = horizontal ? "x" : "y";
  const extent = Math.max(0, (horizontal ? size.width : size.height) - dividerSize);
  const min = extent > 0 ? Math.min(.5, (horizontal ? 216 : 134) / extent) : .5;
  const max = 1 - min;
  const otherShare = clamp(preference[axis], min, max);
  const ratio = isFirst(edge) ? otherShare : 1 - otherShare;
  const first = Math.round(extent * ratio);
  const otherStart = isFirst(edge) ? 0 : first + dividerSize;
  const otherSize = isFirst(edge) ? first : extent - first;
  const rect = horizontal
    ? { x: first, y: 0, width: dividerSize, height: size.height }
    : { x: 0, y: first, width: size.width, height: dividerSize };
  const other = horizontal
    ? { x: otherStart, y: 0, width: otherSize, height: size.height }
    : { x: 0, y: otherStart, width: size.width, height: otherSize };
  const divider: DockSplitter = { id: "folder-split", axis, extent, min, max, ratio, rect };
  return { first, other, divider };
}

const workspaceRect = (rect: DOMRect): DockRect => ({ x: rect.left, y: rect.top, width: rect.width, height: rect.height });

export function FolderSplitHandle() {
  return useContext(handleContext);
}

export function FolderSplitLayout({ split, islands, resetVersion, children }: { split: boolean; islands: boolean; resetVersion: number; children: ReactNode }) {
  const frame = useRef<HTMLDivElement>(null);
  const lastReset = useRef(resetVersion);
  const [size, setSize] = useState<Size>({ width: 0, height: 0 });
  const [preference, setPreference] = useState(readPreference);
  const [target, setTarget] = useState<DockTarget<"other-folder"> | null>(null);
  const [resizing, setResizing] = useState(false);
  const narrow = size.width > 0 && size.width < narrowWidth;
  const restingEdge = narrow && isHorizontal(preference.edge) ? isFirst(preference.edge) ? "top" : "bottom" : preference.edge;
  const edge = target?.snap?.placement.edge ?? restingEdge;
  const dividerSize = islands ? 8 : 1;
  const geometry = splitGeometry(edge, size, preference, dividerSize);
  const showDivider = split && size.width > 0 && size.height > 0;
  const allowed = narrow ? edges.filter(edge => !isHorizontal(edge)) : edges;
  const overlayHost = frame.current?.closest(".app-shell");

  useLayoutEffect(() => {
    const node = frame.current;
    if (!split || !node) return;
    const measure = () => {
      const width = node.clientWidth, height = node.clientHeight;
      setSize(old => old.width === width && old.height === height ? old : { width, height });
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    return () => observer.disconnect();
  }, [split]);

  useEffect(() => {
    if (resizing) return;
    try { localStorage.setItem(preferenceKey, JSON.stringify(preference)); } catch { /* Optional preference. */ }
  }, [preference, resizing]);

  useLayoutEffect(() => {
    if (lastReset.current === resetVersion) return;
    lastReset.current = resetVersion;
    setPreference(defaultPreference);
  }, [resetVersion]);

  // A folder/Tag switch can hide this inner workspace without unmounting either listing.
  useLayoutEffect(() => {
    if (!split) setTarget(null);
  }, [split]);

  function resolve(x: number, y: number): DockTarget<"other-folder">["snap"] {
    const node = frame.current;
    const bounds = node?.getBoundingClientRect();
    if (!node || !bounds || x < bounds.left || x > bounds.right || y < bounds.top || y > bounds.bottom) return null;
    const dimensions = { width: node.clientWidth, height: node.clientHeight };
    if (!dimensions.width || !dimensions.height) return null;
    const rx = (x - bounds.left) / bounds.width, ry = (y - bounds.top) / bounds.height;
    const distances: Record<DockEdge, number> = { left: rx, right: 1 - rx, top: ry, bottom: 1 - ry };
    const candidates = dimensions.width < narrowWidth ? edges.filter(edge => !isHorizontal(edge)) : edges;
    const nearest = [...candidates].sort((a, b) => distances[a] - distances[b])[0];
    if (distances[nearest] > .28) return null;
    const rect = splitGeometry(nearest, dimensions, preference, dividerSize).other;
    return {
      placement: { target: "files", edge: nearest },
      rect: { ...rect, x: bounds.left + rect.x, y: bounds.top + rect.y },
      anchor: { x, y },
    };
  }

  const handle = split ? <DockHandle id="other-folder" overlayHost={overlayHost}
    placements={allowed.map(edge => ({ placement: { target: "files", edge }, label: edgeLabels[edge] }))}
    getOrigin={() => {
      const panel = frame.current?.querySelector(".side-folder-pane");
      return panel ? workspaceRect(panel.getBoundingClientRect()) : undefined;
    }}
    resolve={resolve} onTarget={setTarget} onMove={placement => setPreference(current => ({ ...current, edge: placement.edge }))}/> : null;

  return <handleContext.Provider value={handle}>
    <div ref={frame} className={`folder-composition${split ? " is-split" : ""}`} data-axis={geometry.divider.axis}
      data-other-first={isFirst(edge)} data-moving-folder={split && Boolean(target)}
      data-resizing-folder={resizing}
      style={{ "--folder-split-first": showDivider ? `${geometry.first}px` : "50%", "--folder-split-divider": `${dividerSize}px` } as CSSProperties}>
      {children}
      {showDivider && <DockDivider key={geometry.divider.axis} split={geometry.divider} label="Resize folder panes" onBusy={setResizing}
        onResize={(_, ratio) => {
          const otherShare = isFirst(edge) ? ratio : 1 - ratio;
          setPreference(current => ({ ...current, [geometry.divider.axis]: otherShare }));
        }}/>}
      {split && target && overlayHost && createPortal(<DockTargets target={target}/>, overlayHost)}
    </div>
  </handleContext.Provider>;
}
