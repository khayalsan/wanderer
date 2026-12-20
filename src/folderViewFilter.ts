import type { Entry } from "./demo";

export const foldersType = "folders";

export function fileExtension(entry: Entry): string | null {
  if (entry.kind !== "file") return null;
  const dot = entry.name.lastIndexOf(".");
  return dot > 0 && dot < entry.name.length - 1 ? entry.name.slice(dot).toLowerCase() : null;
}

export function matchesFolderType(entry: Entry, types: ReadonlySet<string>): boolean {
  if (!types.size) return true;
  if (entry.kind === "folder") return types.has(foldersType);
  const ext = fileExtension(entry);
  return ext !== null && types.has(ext);
}
