import { validDockLayout, validFolderSplitPreference, type DockLayout, type FolderSplitPreference } from "./dockLayout";

export type WorkspaceFolder = { path: string; label: string };
export type NamedWorkspace = {
  id: string;
  name: string;
  tabs: WorkspaceFolder[];
  other: WorkspaceFolder | null;
  dock: DockLayout;
  folderSplit: FolderSplitPreference;
};

const storageKey = (native: boolean) => `wanderer.workspaces.${native ? "native" : "sample"}.v1`;
const controls = /[\u0000-\u001f]/;
export const maxWorkspaceNameLength = 80;

export function workspaceName(value: string): string | null {
  const name = value.trim();
  return name && name.length <= maxWorkspaceNameLength && !controls.test(name) ? name : null;
}

function readFolder(value: unknown): WorkspaceFolder | null {
  if (!value || typeof value !== "object") return null;
  const { path, label } = value as Partial<WorkspaceFolder>;
  if (typeof path !== "string" || !path || path.includes("\0") || typeof label !== "string" || !label) return null;
  return { path, label };
}

function readWorkspace(value: unknown): NamedWorkspace | null {
  if (!value || typeof value !== "object") return null;
  const entry = value as Partial<NamedWorkspace>;
  if (typeof entry.id !== "string" || !/^[a-z0-9-]{20,40}$/i.test(entry.id)
    || typeof entry.name !== "string" || workspaceName(entry.name) !== entry.name
    || !Array.isArray(entry.tabs) || !validDockLayout(entry.dock)
    || !validFolderSplitPreference(entry.folderSplit)) return null;
  const tabs = entry.tabs.map(readFolder).filter((tab): tab is WorkspaceFolder => tab !== null);
  const other = readFolder(entry.other);
  if (!tabs.length && !other) return null;
  return { id: entry.id, name: entry.name, tabs, other, dock: entry.dock, folderSplit: entry.folderSplit };
}

export function readNamedWorkspaces(native: boolean): NamedWorkspace[] {
  try {
    const raw: unknown = JSON.parse(localStorage.getItem(storageKey(native)) ?? "null");
    if (!Array.isArray(raw)) return [];
    const seen = new Set<string>();
    return raw.flatMap(item => {
      const workspace = readWorkspace(item);
      if (!workspace || seen.has(workspace.id)) return [];
      seen.add(workspace.id);
      return [workspace];
    });
  } catch { return []; }
}

export function saveNamedWorkspaces(native: boolean, workspaces: NamedWorkspace[]): boolean {
  try {
    localStorage.setItem(storageKey(native), JSON.stringify(workspaces));
    return true;
  } catch { return false; }
}
