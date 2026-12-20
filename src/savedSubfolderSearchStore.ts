import { maxSearchExtensionInput, prepareSearchFilters, searchSizeUnits, type SearchFilterDraft, type SearchKind, type SearchMode, type SearchSizeUnit } from "./folderSearchFilters";

export type SearchCriteria = {
  rootPath: string;
  query: string;
  mode: SearchMode;
  includeHidden: boolean;
  draft: SearchFilterDraft;
};

export type SavedSubfolderSearch = SearchCriteria & { name: string };
const key = "wanderer.saved-subfolder-searches.v1";
export const maxSavedSearchName = 96;
const control = /[\x00-\x1f\x7f-\x9f]/;
const kinds = new Set<SearchKind>(["any", "files", "folders"]);

export function savedSearchId(search: SavedSubfolderSearch): string {
  return JSON.stringify([search.rootPath, search.name.toLowerCase()]);
}

function record(value: unknown): Record<string, unknown> | null {
  return value && typeof value === "object" && !Array.isArray(value) ? value as Record<string, unknown> : null;
}

function decode(value: unknown): SavedSubfolderSearch | null {
  const item = record(value);
  if (!item || typeof item.name !== "string" || typeof item.rootPath !== "string" ||
    typeof item.query !== "string" || typeof item.includeHidden !== "boolean") return null;
  const name = item.name.trim();
  // Searches saved by the name-only version are still Name searches.
  const mode: SearchMode | null = item.mode === "contents" ? "contents"
    : item.mode === "names" || item.mode === undefined ? "names" : null;
  if (!mode) return null;
  const query = mode === "contents" ? item.query : item.query.trim();
  if (!name || name.length > maxSavedSearchName || control.test(name) ||
    !item.rootPath || item.rootPath.length > 32_768 || control.test(item.rootPath) ||
    query.length < 2 || query.length > 128 || !query.trim() || control.test(query)) return null;
  const saved = record(item.draft);
  const maximumSize = saved?.maximumSize ?? "";
  const maximumUnit = saved?.maximumUnit ?? "MB";
  if (!saved || !kinds.has(saved.kind as SearchKind) ||
    !searchSizeUnits.includes(saved.unit as SearchSizeUnit) ||
    typeof saved.extension !== "string" || saved.extension.length > maxSearchExtensionInput ||
    typeof saved.modifiedSince !== "string" || saved.modifiedSince.length > 10 ||
    typeof saved.minimumSize !== "string" || saved.minimumSize.length > 24 ||
    typeof maximumSize !== "string" || maximumSize.length > 24 || !searchSizeUnits.includes(maximumUnit as SearchSizeUnit) ||
    (saved.kind === "folders" && (mode === "contents" || saved.extension || saved.minimumSize || maximumSize))) return null;
  const draft: SearchFilterDraft = {
    kind: saved.kind as SearchKind,
    unit: saved.unit as SearchSizeUnit,
    extension: saved.extension,
    modifiedSince: saved.modifiedSince,
    minimumSize: saved.minimumSize,
    maximumSize,
    maximumUnit: maximumUnit as SearchSizeUnit,
  };
  try {
    prepareSearchFilters(draft);
  } catch { return null; }
  return { name, query, mode, rootPath: item.rootPath, includeHidden: item.includeHidden, draft };
}

export function readSavedSubfolderSearches(): SavedSubfolderSearch[] {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(key) || "[]");
    if (!Array.isArray(value)) return [];
    const byId = new Map<string, SavedSubfolderSearch>();
    for (const raw of value) {
      const item = decode(raw);
      if (item && !byId.has(savedSearchId(item))) byId.set(savedSearchId(item), item);
    }
    return [...byId.values()].sort((a, b) => a.name.localeCompare(b.name) || a.rootPath.localeCompare(b.rootPath));
  } catch { return []; }
}

export function storeSubfolderSearch(criteria: SearchCriteria, name: string): SavedSubfolderSearch[] {
  const item = decode({ ...criteria, name });
  if (!item) throw new Error("Enter a name for this search.");
  const items = readSavedSubfolderSearches();
  if (items.some(existing => savedSearchId(existing) === savedSearchId(item))) {
    throw new Error("A saved search in this folder already has that name.");
  }
  items.push(item);
  try { localStorage.setItem(key, JSON.stringify(items)); }
  catch { throw new Error("Couldn’t save this search locally."); }
  return readSavedSubfolderSearches();
}

export function removeSubfolderSearch(id: string): SavedSubfolderSearch[] {
  const items = readSavedSubfolderSearches().filter(item => savedSearchId(item) !== id);
  try { localStorage.setItem(key, JSON.stringify(items)); }
  catch { throw new Error("Couldn’t remove this saved search."); }
  return items;
}
