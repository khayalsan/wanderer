import type { Folder } from "./demo";

export type FolderLocation = { path: string; displayPath: string; ancestors: { label: string; path: string }[] };
export type Pin = { path: string; label: string; available: boolean };

/** Presentation of a committed folder listing, not a filesystem resolver. */
export function listedFolderLocation(path: string, home: string, platform: "windows" | "linux" | "posix" | "sample"): FolderLocation | null {
  if (platform === "windows") {
    // list_folder commits canonical extended DOS paths. Keep that identity
    // on the navigation targets, but leave the extended prefix out of labels.
    const extended = "\\\\?\\";
    if (!path.startsWith(extended)) return null;
    const displayPath = path.slice(extended.length);
    const drive = displayPath.match(/^[A-Z]:\\/i)?.[0];
    if (!drive) return null;
    const prefix = extended + drive;
    const ancestors = [{ label: drive, path: prefix }];
    let parent = prefix;
    for (const name of path.slice(prefix.length).split("\\").filter(Boolean)) {
      parent += (parent === prefix ? "" : "\\") + name;
      ancestors.push({ label: parent === home ? "Home" : name, path: parent });
    }
    return { path, displayPath, ancestors };
  }

  const prefix = home === "/" ? "/" : `${home}/`;
  if (!home.startsWith("/") || !path.startsWith("/")) return null;
  const inHome = path === home || path.startsWith(prefix);
  if (!inHome && platform !== "linux") return null;
  const start = inHome ? home : "/";
  const ancestors = [{ label: platform === "sample" ? "Sample" : inHome ? "Home" : "/", path: start }];
  let parent = start;
  for (const name of path.slice(start.length).split("/").filter(Boolean)) {
    parent += (parent === "/" ? "" : "/") + name;
    ancestors.push({ label: name, path: parent });
  }
  return { path, displayPath: path, ancestors };
}

const storageKey = (native: boolean) => `wanderer.pins.${native ? "native" : "sample"}.v1`;
export const maxPins = 16;

// Persisted paths are canonical. A backslash in an absolute POSIX path is
// part of the folder name, not a Windows separator.
export function unavailablePinLabel(path: string): string {
  const windowsPath = /^(?:[a-z]:[\\/]|\\\\)/i.test(path);
  const parts = path.split(windowsPath ? /[\\/]/ : "/").filter(Boolean);
  return parts[parts.length - 1] || "Missing folder";
}

export function readPinPaths(native: boolean): string[] {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(storageKey(native)) || "[]");
    if (!Array.isArray(value)) return [];
    return [...new Set(value.filter((path): path is string => typeof path === "string" && path.length > 0 && path.length <= 4096))].slice(0, maxPins);
  } catch { return []; }
}

export function savePinPaths(paths: string[], native: boolean) {
  try { localStorage.setItem(storageKey(native), JSON.stringify([...new Set(paths)].slice(0, maxPins))); } catch { /* Browsing still works when storage is disabled. */ }
}

export function demoLocation(folder: Folder, home: string): FolderLocation {
  const parts = folder.path.slice(home.length).split("/").filter(Boolean);
  return {
    path: folder.path, displayPath: folder.path,
    ancestors: [{ label: "Sample", path: home }, ...parts.map((label, index) => ({ label, path: `${home}/${parts.slice(0, index + 1).join("/")}` }))],
  };
}

export function resolveDemoInput(base: string, home: string, input: string): FolderLocation {
  if (!input.trim()) throw new Error("Enter a folder path");
  const requested = input === "~" ? home : input.startsWith("~/") ? `${home}/${input.slice(2)}` : input.startsWith("/") ? input : `${base}/${input}`;
  const parts: string[] = [];
  for (const part of requested.split("/")) {
    if (!part || part === ".") continue;
    if (part === "..") parts.pop(); else parts.push(part);
  }
  const path = `/${parts.join("/")}`;
  if (path !== home && !path.startsWith(`${home}/`)) throw new Error("Sample folders stay within Sample Home");
  // The demo remains explicitly synthetic. Folder existence is checked by its caller.
  return demoLocation({ path, name: parts[parts.length - 1] || "Sample", parent: null, entries: [] }, home);
}
