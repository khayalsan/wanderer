export const dockIds = ["places", "tree", "details", "terminal"] as const;
export const dockZones = ["left", "right", "bottom"] as const;
export type DockId = typeof dockIds[number];
export type DockZone = typeof dockZones[number];
export type DockLayout = { version: 1 } & Record<DockZone, DockId[]>;
export const dockLabels: Record<DockId, string> = { places: "Places", tree: "Tree", details: "Details", terminal: "Terminal" };
const key = "wanderer.docks.v1";

export const defaultDockLayout = (): DockLayout => ({ version: 1, left: ["places", "tree"], right: ["details"], bottom: ["terminal"] });
function valid(value: unknown): value is DockLayout {
  if (!value || typeof value !== "object") return false;
  const model = value as Record<string, unknown>;
  if (model.version !== 1 || !dockZones.every(zone => Array.isArray(model[zone]))) return false;
  const ids = dockZones.flatMap(zone => model[zone] as unknown[]);
  return ids.length === dockIds.length && new Set(ids).size === ids.length &&
    ids.every(id => dockIds.includes(id as DockId)) &&
    (model.left as unknown[]).length <= 2 && (model.right as unknown[]).length <= 2;
}
export function readDockLayout(): DockLayout {
  try {
    const raw = localStorage.getItem(key);
    if (raw && raw.length <= 512) {
      const saved: unknown = JSON.parse(raw);
      if (valid(saved)) return saved;
    }
  } catch { /* use default */ }
  return defaultDockLayout();
}
export function saveDockLayout(layout: DockLayout): void {
  try { if (valid(layout)) localStorage.setItem(key, JSON.stringify(layout)); } catch { /* keep this session's layout */ }
}
export function isDefaultDockLayout(layout: DockLayout): boolean {
  const initial = defaultDockLayout();
  return dockZones.every(zone => layout[zone].join() === initial[zone].join());
}
export function dockZone(layout: DockLayout, id: DockId): DockZone {
  return dockZones.find(zone => layout[zone].includes(id)) ?? "bottom";
}
export function moveDock(layout: DockLayout, id: DockId, zone: DockZone): DockLayout {
  const current = dockZone(layout, id);
  if (current === zone || (zone !== "bottom" && layout[zone].length >= 2)) return layout;
  return { ...layout, [current]: layout[current].filter(item => item !== id), [zone]: [...layout[zone], id] };
}
export function dockPositions(layout: DockLayout, shown: Record<DockId, boolean>) {
  const left = layout.left.filter(id => shown[id]), right = layout.right.filter(id => shown[id]), bottom = layout.bottom.filter(id => shown[id]);
  const panels: Partial<Record<DockId, { column: string; row: number }>> = {};
  const sideSpan = (id: DockId) => id === "terminal" ? 3 : 2;
  let leftEdge = 1, rightEdge = 13;
  left.forEach(id => {
    const span = sideSpan(id);
    panels[id] = { column: `${leftEdge} / span ${span}`, row: 3 };
    leftEdge += span;
  });
  [...right].reverse().forEach(id => {
    const span = sideSpan(id);
    rightEdge -= span;
    panels[id] = { column: `${rightEdge} / span ${span}`, row: 3 };
  });
  bottom.forEach((id, i) => { const span = 12 / bottom.length; panels[id] = { column: `${1 + i * span} / span ${span}`, row: 4 }; });
  return { panels, center: `${leftEdge} / ${rightEdge}` };
}
