export type SidebarOrderTarget = { path: string; placement: "before" | "after" };

export function reorderSidebarItems<T extends { path: string }>(items: readonly T[], from: string, into: string, placement: SidebarOrderTarget["placement"]): readonly T[] {
  const source = items.findIndex(item => item.path === from);
  const target = items.findIndex(item => item.path === into);
  if (source < 0 || target < 0 || source === target) return items;
  const index = target + (placement === "after" ? 1 : 0) - (source < target ? 1 : 0);
  if (index === source) return items;
  const next = [...items];
  next.splice(source, 1);
  next.splice(index, 0, items[source]);
  return next;
}

const placesKey = (native: boolean) => `wanderer.places-order.${native ? "native" : "sample"}.v1`;
const maxPlaces = 256;

export function readPlacesOrder(native: boolean): string[] {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(placesKey(native)) || "[]");
    if (!Array.isArray(value)) return [];
    return [...new Set(value.slice(0, maxPlaces).filter((path): path is string => typeof path === "string" && path.length > 0 && path.length <= 4096))];
  } catch { return []; }
}

export function savePlacesOrder(paths: string[], native: boolean) {
  try { localStorage.setItem(placesKey(native), JSON.stringify(paths.slice(0, maxPlaces))); } catch { /* Keep the current order when storage is disabled. */ }
}

/** Reorder only paths already supplied by the app, never restore stored paths as navigation destinations. */
export function orderPlaces<T extends { path: string }>(items: readonly T[], paths: readonly string[]): readonly T[] {
  if (!paths.length) return items;
  const rank = new Map(paths.map((path, index) => [path, index]));
  return [...items].sort((a, b) => (rank.get(a.path) ?? paths.length) - (rank.get(b.path) ?? paths.length));
}
