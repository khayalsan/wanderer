import type { Entry } from "./demo";

export function selectionExtension(entry: Entry): string | null {
  if (entry.kind !== "file") return null;
  const dot = entry.name.lastIndexOf(".");
  return dot > 0 && dot < entry.name.length - 1 ? entry.name.slice(dot).toLowerCase() : null;
}

export function matchesSelectionTypes(entry: Entry, types: ReadonlySet<string>): boolean {
  if (!types.size) return true;
  const ext = selectionExtension(entry);
  return ext !== null && types.has(ext);
}
