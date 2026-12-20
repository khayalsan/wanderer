import type { Entry } from "./demo";
import type { FolderMeasurements } from "./useFolderSizes";

export type SortKey = "name" | "modified" | "size" | "kind";
export type SortDirection = "ascending" | "descending";
export type SortOrder = { key: SortKey; direction: SortDirection };
export const defaultSort: SortOrder = { key: "name", direction: "ascending" };

const names = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
const kindRank: Record<Entry["kind"], number> = { folder: 0, file: 1, link: 2 };

export function nextSort(current: SortOrder, key: SortKey): SortOrder {
  if (current.key === key) return { key, direction: current.direction === "ascending" ? "descending" : "ascending" };
  return { key, direction: key === "modified" || key === "size" ? "descending" : "ascending" };
}

export function sortEntries(entries: readonly Entry[], order: SortOrder, folderSizes?: FolderMeasurements): Entry[] {
  const direction = order.direction === "ascending" ? 1 : -1;
  return entries.map((entry, index) => ({ entry, index })).sort((a, b) => {
    // Folders remain easy to find regardless of the selected column or direction.
    const folderDifference = Number(b.entry.kind === "folder") - Number(a.entry.kind === "folder");
    if (folderDifference) return folderDifference;
    let comparison = 0;
    if (order.key === "name") comparison = names.compare(a.entry.name, b.entry.name);
    else if (order.key === "kind") comparison = kindRank[a.entry.kind] - kindRank[b.entry.kind];
    else if (order.key === "size" && a.entry.kind === "folder" && b.entry.kind === "folder" && folderSizes) {
      const aSize = folderSizes.get(a.entry.path);
      const bSize = folderSizes.get(b.entry.path);
      // Partial totals are lower bounds, not comparable with complete totals.
      if (Boolean(aSize?.complete) !== Boolean(bSize?.complete)) return aSize?.complete ? -1 : 1;
      if (aSize?.complete && bSize?.complete && aSize.bytes !== bSize.bytes) {
        return (aSize.bytes < bSize.bytes ? -1 : 1) * direction;
      }
    } else {
      const left = a.entry[order.key];
      const right = b.entry[order.key];
      if (left === null || right === null) comparison = left === null ? (right === null ? 0 : 1) : -1;
      else comparison = (left - right) * direction;
      if (comparison) return comparison;
    }
    if (comparison) return comparison * direction;
    const byName = names.compare(a.entry.name, b.entry.name);
    return byName || names.compare(a.entry.path, b.entry.path) || a.index - b.index;
  }).map(item => item.entry);
}
