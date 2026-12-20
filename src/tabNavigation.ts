export type TabId = number;
export type NavigationMode = "push" | "back" | "forward" | "refresh";
type History = { paths: string[]; index: number };
export type Tab<T> = {
  id: TabId;
  folder: T | null;
  restore?: { path: string; label: string };
  history: History;
  pending: ReadToken | null;
  error: string | null;
};
export type ReadToken = { tabId: TabId; requestId: number; mode: NavigationMode; target: string; historyIndex: number };
export type Workspace<T> = { tabs: Tab<T>[]; active: TabId; nextTab: number; nextRequest: number };

function emptyTab<T>(id: TabId): Tab<T> {
  return { id, folder: null, history: { paths: [], index: -1 }, pending: null, error: null };
}

export function createWorkspace<T>(): Workspace<T> {
  return { tabs: [emptyTab(1)], active: 1, nextTab: 2, nextRequest: 1 };
}

export function restoreWorkspace<T>(targets: { path: string; label: string }[], activeIndex: number): Workspace<T> {
  return { tabs: targets.map((restore, index) => ({ ...emptyTab<T>(index + 1), restore })),
    active: activeIndex + 1, nextTab: targets.length + 1, nextRequest: 1 };
}

export function addTab<T>(state: Workspace<T>): Workspace<T> {
  const id = state.nextTab;
  return { ...state, tabs: [...state.tabs, emptyTab(id)], active: id, nextTab: id + 1 };
}

export function appendFolderTabs<T extends { path: string }>(
  state: Workspace<T>, targets: { path: string; label: string }[],
): Workspace<T> {
  const open = new Set(state.tabs.flatMap(tab => [tab.folder?.path, tab.restore?.path, tab.pending?.target]));
  const added: Tab<T>[] = [];
  for (const restore of targets) {
    if (open.has(restore.path)) continue;
    open.add(restore.path);
    added.push({ ...emptyTab<T>(state.nextTab + added.length), restore });
  }
  return added.length
    ? { ...state, tabs: [...state.tabs, ...added], nextTab: state.nextTab + added.length }
    : state;
}

export function activateTab<T>(state: Workspace<T>, id: TabId): Workspace<T> {
  return state.active !== id && state.tabs.some(tab => tab.id === id) ? { ...state, active: id } : state;
}

export function reorderTab<T>(state: Workspace<T>, source: TabId, target: TabId, after: boolean): Workspace<T> {
  const from = state.tabs.findIndex(tab => tab.id === source);
  if (from < 0 || source === target) return state;
  const tabs = state.tabs.filter(tab => tab.id !== source);
  const to = tabs.findIndex(tab => tab.id === target);
  if (to < 0 || from === to + Number(after)) return state;
  tabs.splice(to + Number(after), 0, state.tabs[from]);
  return { ...state, tabs };
}

export function closeTab<T>(state: Workspace<T>, id: TabId): Workspace<T> {
  const index = state.tabs.findIndex(tab => tab.id === id);
  if (index < 0 || state.tabs.length === 1) return state;
  const tabs = state.tabs.filter(tab => tab.id !== id);
  return { ...state, tabs, active: state.active === id ? tabs[Math.min(index, tabs.length - 1)].id : state.active };
}

export function beginRead<T>(
  state: Workspace<T>, tabId: TabId, intent: { mode: "push" | "refresh"; path: string } | { mode: "back" | "forward" },
): [Workspace<T>, ReadToken | null] {
  const tab = state.tabs.find(candidate => candidate.id === tabId);
  if (!tab) return [state, null];
  const { mode } = intent;
  const historyIndex = tab.history.index + (mode === "back" ? -1 : mode === "forward" ? 1 : 0);
  const target = "path" in intent ? intent.path : tab.history.paths[historyIndex];
  if (!target) return [state, null];
  const token: ReadToken = { tabId, requestId: state.nextRequest, mode, target, historyIndex };
  return [{ ...state, nextRequest: state.nextRequest + 1, tabs: state.tabs.map(candidate =>
    candidate.id === tabId ? { ...candidate, pending: token, error: null } : candidate,
  ) }, token];
}

export function finishRead<T extends { path: string }>(
  state: Workspace<T>, token: ReadToken, result: { folder: T } | { error: string },
): Workspace<T> {
  const tab = state.tabs.find(candidate => candidate.id === token.tabId);
  const pending = tab?.pending;
  if (!tab || !pending || pending.requestId !== token.requestId) return state;
  let updated: Tab<T>;
  if ("error" in result) {
    updated = { ...tab, pending: null, error: result.error };
  } else {
    const { folder } = result;
    let history = tab.history;
    if (pending.mode === "push" && history.paths[history.index] !== folder.path) {
      const paths = [...history.paths.slice(0, history.index + 1), folder.path];
      history = { paths, index: paths.length - 1 };
    } else if (pending.mode === "back" || pending.mode === "forward") {
      const paths = history.paths.map((path, index) => index === pending.historyIndex ? folder.path : path);
      history = { paths, index: pending.historyIndex };
    }
    updated = { ...tab, folder, restore: undefined, history, pending: null, error: null };
  }
  return { ...state, tabs: state.tabs.map(candidate => candidate.id === token.tabId ? updated : candidate) };
}
