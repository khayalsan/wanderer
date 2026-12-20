const primaryDocks = ["places", "tree", "details", "terminal"] as const;
export const dockIds = [...primaryDocks, "other-folder"] as const;
export type DockId = typeof dockIds[number];
export type DockLeaf = DockId | "files";
export type DockEdge = "left" | "right" | "top" | "bottom";
export type DockPlacement = { target: DockLeaf | "workspace"; edge: DockEdge };
export type DockRect = { x: number; y: number; width: number; height: number };
export type DockSplitter = {
  id: string; axis: "x" | "y"; rect: DockRect; extent: number;
  ratio: number; min: number; max: number;
};
export type DockNode =
  | { leaf: DockLeaf }
  | { id: string; axis: "x" | "y"; ratio: number; first: DockNode; second: DockNode };
export type DockLayout = { version: 2; root: DockNode; nextId: number };
export type FolderSplitPreference = { edge: DockEdge; x: number; y: number };
export const dockLabels: Record<DockId, string> = {
  places: "Places", tree: "Tree", details: "Details", terminal: "Terminal", "other-folder": "Other folder",
};

const key = "wanderer.docks.v2";
const oldKey = "wanderer.docks.v1";
const clamp = (n: number, min: number, max: number) => Math.min(max, Math.max(min, n));
const leaf = (name: DockLeaf): DockNode => ({ leaf: name });
const split = (id: number, axis: "x" | "y", ratio: number, first: DockNode, second: DockNode): DockNode =>
  ({ id: `s${id}`, axis, ratio, first, second });

// Tree and Places start side by side. Terminal owns the lower edge, but is a
// regular leaf: dragging it to any split preserves the running terminal.
const originalDockLayout = (): DockLayout => ({
  version: 2,
  root: split(4, "y", .73,
    split(3, "x", .81,
      split(2, "x", .23,
        split(1, "x", .53, leaf("places"), leaf("tree")),
        leaf("files")),
      leaf("details")),
    leaf("terminal")),
  nextId: 5,
});
const withFolderDock = (layout: DockLayout, edge: DockEdge = "right", share = .5) => contains(layout.root, "other-folder")
  ? layout : moveDock(layout, "other-folder", { target: "files", edge }, share);
export const defaultDockLayout = (): DockLayout => withFolderDock(originalDockLayout());

function exactKeys(input: Record<string, unknown>, keys: string[]): boolean {
  return Object.keys(input).length === keys.length && keys.every(key => Object.prototype.hasOwnProperty.call(input, key));
}

function parseTree(value: unknown, ids: Set<string>, leaves: Set<DockLeaf>, depth: number): value is DockNode {
  if (!value || typeof value !== "object" || Array.isArray(value) || depth > 5) return false;
  const node = value as Record<string, unknown>;
  if ("leaf" in node) {
    if (!exactKeys(node, ["leaf"]) || !["files", ...dockIds].includes(node.leaf as DockLeaf)) return false;
    if (leaves.has(node.leaf as DockLeaf)) return false;
    leaves.add(node.leaf as DockLeaf);
    return true;
  }
  if (!exactKeys(node, ["id", "axis", "ratio", "first", "second"])
      || typeof node.id !== "string" || !/^s[1-9]\d{0,5}$/.test(node.id) || ids.has(node.id)
      || !["x", "y"].includes(node.axis as string)
      || typeof node.ratio !== "number" || !Number.isFinite(node.ratio)
      || node.ratio < .05 || node.ratio > .95) return false;
  ids.add(node.id);
  return parseTree(node.first, ids, leaves, depth + 1)
    && parseTree(node.second, ids, leaves, depth + 1);
}

export function validDockLayout(value: unknown): value is DockLayout {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  const model = value as Record<string, unknown>;
  if (!exactKeys(model, ["version", "root", "nextId"]) || model.version !== 2
      || typeof model.nextId !== "number" || !Number.isSafeInteger(model.nextId)
      || model.nextId < 1 || model.nextId > 999999) return false;
  const ids = new Set<string>(), leaves = new Set<DockLeaf>();
  if (!parseTree(model.root, ids, leaves, 0) || !leaves.has("files") || !primaryDocks.every(id => leaves.has(id))) return false;
  return model.nextId > Math.max(0, ...[...ids].map(id => Number(id.slice(1))));
}

export function validFolderSplitPreference(value: unknown): value is FolderSplitPreference {
  if (!value || typeof value !== "object") return false;
  const { edge, x, y } = value as Partial<FolderSplitPreference>;
  return edge !== undefined && ["left", "right", "top", "bottom"].includes(edge)
    && typeof x === "number" && Number.isFinite(x) && x >= 0 && x <= 1
    && typeof y === "number" && Number.isFinite(y) && y >= 0 && y <= 1;
}

function migrateV1(value: unknown): DockLayout | null {
  if (!value || typeof value !== "object" || Array.isArray(value)) return null;
  const model = value as Record<string, unknown>;
  if (model.version !== 1 || !["left", "right", "bottom"].every(zone => Array.isArray(model[zone]))) return null;
  const names = ["left", "right", "bottom"].flatMap(zone => model[zone] as unknown[]);
  if (names.length !== 4 || new Set(names).size !== 4 || !primaryDocks.every(id => names.includes(id))) return null;
  const left = model.left as DockId[], right = model.right as DockId[], bottom = model.bottom as DockId[];
  if (left.length > 2 || right.length > 2) return null;
  if (left.join() === "places,tree" && right.join() === "details" && bottom.join() === "terminal") {
    return originalDockLayout();
  }
  let nextId = 1;
  const strip = (panels: DockId[]): DockNode => {
    let row: DockNode = leaf(panels[0]);
    for (let index = 1; index < panels.length; index++) {
      row = split(nextId++, "x", index / (index + 1), row, leaf(panels[index]));
    }
    return row;
  };
  let root: DockNode = leaf("files");
  if (left.length) root = split(nextId++, "x", .27, strip(left), root);
  if (right.length) root = split(nextId++, "x", .78, root, strip(right));
  if (bottom.length) root = split(nextId++, "y", .73, root, strip(bottom));
  return { version: 2, root, nextId };
}

export function readDockLayout(): DockLayout {
  const withSavedFolder = (layout: DockLayout) => {
    try {
      const saved = JSON.parse(localStorage.getItem("wanderer.folder-split.v1") ?? "null");
      const edge: DockEdge = saved && ["left", "right", "top", "bottom"].includes(saved.edge) ? saved.edge : "right";
      const share = edge === "left" || edge === "right" ? saved?.x : saved?.y;
      return withFolderDock(layout, edge, typeof share === "number" && Number.isFinite(share) ? share : .5);
    } catch { return withFolderDock(layout); }
  };
  try {
    const raw = localStorage.getItem(key);
    if (raw && raw.length <= 1500) {
      const model: unknown = JSON.parse(raw);
      if (validDockLayout(model)) return withSavedFolder(model);
    }
    const prior = localStorage.getItem(oldKey);
    if (prior && prior.length <= 512) {
      const migrated = migrateV1(JSON.parse(prior));
      if (migrated && validDockLayout(migrated)) {
        const layout = withSavedFolder(migrated);
        saveDockLayout(layout);
        return layout;
      }
    }
  } catch { /* use default */ }
  return withSavedFolder(originalDockLayout());
}

export function saveDockLayout(layout: DockLayout): void {
  try { if (validDockLayout(layout)) localStorage.setItem(key, JSON.stringify(layout)); } catch { /* keep session layout */ }
}

export function isDefaultDockLayout(layout: DockLayout): boolean {
  const shape = (node: DockNode): string => "leaf" in node ? node.leaf
    : `${node.axis}:${node.ratio}(${shape(node.first)},${shape(node.second)})`;
  return shape(layout.root) === shape(defaultDockLayout().root);
}

function contains(node: DockNode, id: DockLeaf): boolean {
  return "leaf" in node ? node.leaf === id : contains(node.first, id) || contains(node.second, id);
}

function without(node: DockNode, id: DockLeaf): DockNode | null {
  if ("leaf" in node) return node.leaf === id ? null : node;
  const first = without(node.first, id), second = without(node.second, id);
  if (!first) return second;
  if (!second) return first;
  if (first === node.first && second === node.second) return node;
  return { ...node, first, second };
}

function beside(node: DockNode, target: DockLeaf, id: DockId, edge: DockEdge, nextId: number, share: number): DockNode {
  if ("leaf" in node) {
    if (node.leaf !== target) return node;
    const axis = edge === "left" || edge === "right" ? "x" : "y";
    const before = edge === "left" || edge === "top";
    return split(nextId, axis, before ? share : 1 - share, before ? leaf(id) : node, before ? node : leaf(id));
  }
  if (contains(node.first, target)) return { ...node, first: beside(node.first, target, id, edge, nextId, share) };
  return { ...node, second: beside(node.second, target, id, edge, nextId, share) };
}

export function moveDock(layout: DockLayout, id: DockId, placement: DockPlacement, preferredShare?: number): DockLayout {
  if (!dockIds.includes(id) || !["left", "right", "top", "bottom"].includes(placement.edge)
      || placement.target === id || (placement.target !== "workspace"
      && !["files", ...dockIds].includes(placement.target))) return layout;
  const reduced = without(layout.root, id);
  if (!reduced || (placement.target !== "workspace" && !contains(reduced, placement.target))) return layout;
  const { edge } = placement;
  const axis = edge === "left" || edge === "right" ? "x" : "y";
  const before = edge === "left" || edge === "top";
  const share = preferredShare !== undefined && Number.isFinite(preferredShare)
    ? clamp(preferredShare, .12, .68) : placement.target === "workspace" ? .22 : .36;
  const root = placement.target === "workspace"
    ? split(layout.nextId, axis, before ? share : 1 - share, before ? leaf(id) : reduced, before ? reduced : leaf(id))
    : beside(reduced, placement.target, id, edge, layout.nextId, share);
  return { version: 2, root, nextId: layout.nextId + 1 };
}

function updatedRatio(node: DockNode, id: string, ratio: number): DockNode {
  if ("leaf" in node) return node;
  if (node.id === id) return node.ratio === ratio ? node : { ...node, ratio };
  const first = updatedRatio(node.first, id, ratio), second = updatedRatio(node.second, id, ratio);
  return first === node.first && second === node.second ? node : { ...node, first, second };
}

export function resizeDock(layout: DockLayout, splitId: string, ratio: number): DockLayout {
  if (!Number.isFinite(ratio)) return layout;
  const root = updatedRatio(layout.root, splitId, clamp(ratio, .05, .95));
  return root === layout.root ? layout : { ...layout, root };
}

function visible(node: DockNode, shown: Record<DockId, boolean>): DockNode | null {
  if ("leaf" in node) return node.leaf === "files" || shown[node.leaf] ? node : null;
  const first = visible(node.first, shown), second = visible(node.second, shown);
  if (!first) return second;
  if (!second) return first;
  return first === node.first && second === node.second ? node : { ...node, first, second };
}

function minimum(node: DockNode, axis: "x" | "y", gap: number): number {
  if ("leaf" in node) {
    if (axis === "x") return node.leaf === "files" ? 260 : node.leaf === "terminal" ? 230 : node.leaf === "other-folder" ? 216 : 155;
    return node.leaf === "files" ? 160 : node.leaf === "terminal" ? 150 : node.leaf === "other-folder" ? 134 : 105;
  }
  const first = minimum(node.first, axis, gap), second = minimum(node.second, axis, gap);
  return node.axis === axis ? first + second + gap : Math.max(first, second);
}

export function dockGeometry(layout: DockLayout, shown: Record<DockId, boolean>, width: number, height: number, gap = 8) {
  const panels: Partial<Record<DockLeaf, DockRect>> = {};
  const splitters: DockSplitter[] = [];
  const root = visible(layout.root, shown);
  if (!root) return { panels, splitters };
  const place = (node: DockNode, rect: DockRect): void => {
    if ("leaf" in node) { panels[node.leaf] = rect; return; }
    const horizontal = node.axis === "x";
    const length = horizontal ? rect.width : rect.height;
    const available = Math.max(0, length - Math.min(gap, length));
    const firstMinimum = minimum(node.first, node.axis, gap), secondMinimum = minimum(node.second, node.axis, gap);
    // If a narrow window cannot fit all preferred minima, shrink both
    // proportionally; neither pane may exceed the actual available extent.
    const scale = firstMinimum + secondMinimum > available && firstMinimum + secondMinimum > 0
      ? available / (firstMinimum + secondMinimum) : 1;
    const low = firstMinimum * scale / (available || 1);
    const high = 1 - secondMinimum * scale / (available || 1);
    const ratio = clamp(node.ratio, low, high);
    const firstSize = available * ratio;
    const secondSize = Math.max(0, available - firstSize);
    const separator = length - available;
    const first: DockRect = horizontal ? { ...rect, width: firstSize } : { ...rect, height: firstSize };
    const second: DockRect = horizontal
      ? { ...rect, x: rect.x + firstSize + separator, width: secondSize }
      : { ...rect, y: rect.y + firstSize + separator, height: secondSize };
    splitters.push({
      id: node.id, axis: node.axis, extent: available, ratio, min: low, max: high,
      rect: horizontal
        ? { x: rect.x + firstSize, y: rect.y, width: separator, height: rect.height }
        : { x: rect.x, y: rect.y + firstSize, width: rect.width, height: separator },
    });
    place(node.first, first);
    place(node.second, second);
  };
  place(root, { x: 0, y: 0, width: Math.max(0, width) || 0, height: Math.max(0, height) || 0 });
  return { panels, splitters };
}
