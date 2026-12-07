import type { DockTarget } from "./DockHandle";
import { dockGeometry, dockIds, dockLabels, moveDock, type DockEdge, type DockId, type DockLayout, type DockLeaf, type DockPlacement, type DockRect } from "./dockLayout";

const edges: DockEdge[] = ["left", "right", "top", "bottom"];
type Candidate = {
  placement: DockPlacement; rect: DockRect; label: string;
  layout: DockLayout; geometry: ReturnType<typeof dockGeometry>;
};
export function sameDockPlacement(left?: DockPlacement | null, right?: DockPlacement | null) {
  return left?.target === right?.target && left?.edge === right?.edge;
}
export function containsDockPoint(rect: DockRect | undefined, x: number, y: number, padding = 0) {
  return Boolean(rect && x >= rect.x - padding && y >= rect.y - padding &&
    x <= rect.x + rect.width + padding && y <= rect.y + rect.height + padding);
}

export function planDockDrag(layout: DockLayout, id: DockId, shown: Record<DockId, boolean>,
  width: number, height: number, gap: number, source: DockRect) {
  const vacant = dockGeometry(layout, { ...shown, [id]: false }, width, height, gap);
  const targets: DockPlacement["target"][] = ["workspace", "files", ...dockIds.filter(key => shown[key] && key !== id)];
  const candidates: Candidate[] = targets.flatMap(target => edges.flatMap(edge => {
    const placement = { target, edge };
    const targetRect = target === "workspace" ? { width, height } : vacant.panels[target];
    if (!targetRect) return [];
    const axis = edge === "left" || edge === "right" ? "width" : "height";
    const share = source[axis] / Math.max(1, targetRect[axis] - gap);
    const next = moveDock(layout, id, placement, share);
    if (next === layout) return [];
    const geometry = dockGeometry(next, shown, width, height, gap);
    const rect = geometry.panels[id];
    if (!rect || rect.width < 80 || rect.height < 64) return [];
    const name = target === "workspace" ? "workspace" : target === "files" ? "Files" : dockLabels[target];
    const direction = target === "workspace" ? edge[0].toUpperCase() + edge.slice(1) + " edge of" :
      edge === "top" ? "Above" : edge === "bottom" ? "Below" : edge === "left" ? "Left of" : "Right of";
    return [{ placement, rect, label: `${direction} ${name}`, layout: next, geometry }];
  }));
  return { vacant, candidates };
}

function nearestEdge(rect: DockRect, x: number, y: number, relative: boolean): { edge: DockEdge; distance: number } {
  const distances = [x - rect.x, rect.x + rect.width - x, y - rect.y, rect.y + rect.height - y];
  const divisor = relative ? [rect.width, rect.width, rect.height, rect.height] : [1, 1, 1, 1];
  const normalized = distances.map((distance, i) => distance / divisor[i]);
  const closest = normalized.indexOf(Math.min(...normalized));
  return { edge: edges[closest], distance: normalized[closest] };
}

export function dockTargetAt(candidates: Candidate[], panels: Partial<Record<DockLeaf, DockRect>>, width: number,
  height: number, moving: DockId, x: number, y: number): Candidate | null {
  if (x < -8 || y < -8 || x > width + 8 || y > height + 8) return null;
  // A thin perimeter docks against the full workspace; inside, the nearest
  // edge of an individual pane nests a split without disturbing other panes.
  const outer = nearestEdge({ x: 0, y: 0, width, height }, x, y, false);
  if (outer.distance <= 18) return candidates.find(c => c.placement.target === "workspace" && c.placement.edge === outer.edge) ?? null;
  for (const target of ["files", ...dockIds] as const) {
    if (target === moving) continue;
    const panel = panels[target];
    if (!panel || !containsDockPoint(panel, x, y, 4)) continue;
    const nearest = nearestEdge(panel, x, y, true);
    if (nearest.distance > .32) return null;
    return candidates.find(c => c.placement.target === target && c.placement.edge === nearest.edge) ?? null;
  }
  return null;
}


// Pointer motion only repaints the overlay, not the file list or terminal.
export function createDockTargetStore() {
  let target: DockTarget | null = null;
  const listeners = new Set<() => void>();
  return {
    snapshot: () => target,
    subscribe: (notify: () => void) => {
      listeners.add(notify);
      return () => { listeners.delete(notify); };
    },
    update: (next: DockTarget | null) => {
      if (next === target) return;
      target = next;
      listeners.forEach(notify => notify());
    },
  };
}
