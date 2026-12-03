import type { Folder } from "./demo";

export type FolderLocation = { path: string; displayPath: string; ancestors: { label: string; path: string }[] };
export type Pin = { path: string; label: string; available: boolean };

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
