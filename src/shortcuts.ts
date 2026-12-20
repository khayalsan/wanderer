export const shortcutActions = [
  { id: "newTab", label: "New tab", group: "Tabs and navigation" },
  { id: "closeTab", label: "Close tab", group: "Tabs and navigation" },
  { id: "nextTab", label: "Next tab", group: "Tabs and navigation" },
  { id: "previousTab", label: "Previous tab", group: "Tabs and navigation" },
  { id: "back", label: "Back", group: "Tabs and navigation" },
  { id: "forward", label: "Forward", group: "Tabs and navigation" },
  { id: "parent", label: "Parent folder", group: "Tabs and navigation" },
  { id: "path", label: "Edit path", group: "Tabs and navigation" },
  { id: "find", label: "Find in folder", group: "Files and workspace" },
  { id: "systemSearch", label: "Search this PC", group: "Files and workspace" },
  { id: "newFolder", label: "New folder", group: "Files and workspace" },
  { id: "list", label: "List view", group: "Files and workspace" },
  { id: "grid", label: "Grid view", group: "Files and workspace" },
  { id: "sidebar", label: "Toggle sidebar", group: "Files and workspace" },
  { id: "details", label: "Toggle Details", group: "Files and workspace" },
  { id: "terminal", label: "Toggle terminal", group: "Files and workspace" },
  { id: "settings", label: "Open or close Settings", group: "Files and workspace" },
] as const;

export type ShortcutId = typeof shortcutActions[number]["id"];
export type ShortcutOverrides = Partial<Record<ShortcutId, string | null>>;
type Keys = Pick<KeyboardEvent, "key" | "code" | "ctrlKey" | "altKey" | "shiftKey" | "metaKey" | "isComposing" | "getModifierState">;
const storageKey = "wanderer.shortcuts.v1";
const order = ["Ctrl", "Alt", "Shift", "Meta"] as const;
const physicalPunctuation: Record<string, string> = {
  BracketLeft: "[", BracketRight: "]", Comma: ",", Period: ".", Slash: "/", Backslash: "\\",
  Semicolon: ";", Quote: "'", Minus: "-", Equal: "=", Backquote: "`",
};
const namedKeys = new Set(["Space", "Tab", "Escape", "Enter", "Delete", "Backspace", "Home", "End",
  "PageUp", "PageDown", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Insert", "ContextMenu"]);
const functionKey = /^F(?:[1-9]|1[0-9]|2[0-4])$/;
const printableKey = /^[a-z0-9`\[\],.\\/;='-]$/i;

export function shortcutFromEvent(event: Keys): string | null {
  if (event.isComposing || event.getModifierState("AltGraph")) return null;
  const key = event.key === " " ? "Space"
    : event.ctrlKey || event.altKey || event.metaKey ? physicalPunctuation[event.code] ?? event.key : event.key;
  const normalized = printableKey.test(key) ? key.toUpperCase() : namedKeys.has(key) || functionKey.test(key) ? key : null;
  return normalized ? [
    ...(event.ctrlKey ? ["Ctrl"] : []), ...(event.altKey ? ["Alt"] : []),
    ...(event.shiftKey ? ["Shift"] : []), ...(event.metaKey ? ["Meta"] : []), normalized,
  ].join("+") : null;
}

function defaults(primary: "Ctrl" | "Meta"): Record<ShortcutId, string> {
  const shifted = primary === "Ctrl" ? "Ctrl+Shift" : "Shift+Meta";
  return {
    newTab: `${primary}+T`, closeTab: `${primary}+W`, nextTab: "Ctrl+Tab", previousTab: "Ctrl+Shift+Tab",
    back: `${primary}+[`, forward: `${primary}+]`, parent: `${primary}+ArrowUp`, path: `${primary}+L`,
    find: `${primary}+F`, systemSearch: `${shifted}+F`, newFolder: `${shifted}+N`,
    list: `${primary}+1`, grid: `${primary}+2`, sidebar: `${primary}+B`, details: `${primary}+I`,
    terminal: "Ctrl+`", settings: `${primary}+,`,
  };
}
const ctrlDefaults = defaults("Ctrl");
const commandDefaults = defaults("Meta");
export function defaultShortcut(id: ShortcutId, mac: boolean): string {
  return (mac ? commandDefaults : ctrlDefaults)[id];
}

function aliases(id: ShortcutId, mac: boolean): readonly string[] {
  if (id === "back") return ["Alt+ArrowLeft"];
  if (id === "forward") return ["Alt+ArrowRight"];
  if (id === "parent") return ["Alt+ArrowUp"];
  if (id === "path") return ["Alt+D"];
  if (mac && id === "nextTab") return ["Shift+Meta+]"];
  if (mac && id === "previousTab") return ["Shift+Meta+["];
  return [];
}
export function effectiveShortcuts(id: ShortcutId, overrides: ShortcutOverrides, mac: boolean): readonly string[] {
  const set = overrides[id];
  if (set === null) return [];
  if (set !== undefined) return [set];
  return [defaultShortcut(id, mac), ...aliases(id, mac)];
}

const friendlyKeys: Record<string, string> = { Meta: "Command", ArrowUp: "↑", ArrowDown: "↓", ArrowLeft: "←", ArrowRight: "→" };
export function shortcutLabel(chord: string): string {
  return chord.split("+").map(key => friendlyKeys[key] ?? key).join("+");
}

function validSyntax(chord: string): boolean {
  const parts = chord.split("+");
  const key = parts.pop();
  const ordered = order.filter(modifier => parts.includes(modifier));
  return Boolean(key && (printableKey.test(key) && key === key.toUpperCase() || namedKeys.has(key) || functionKey.test(key))
    && parts.join("+") === ordered.join("+"));
}

function reserved(id: ShortcutId, chord: string, mac: boolean): string | null {
  if (!validSyntax(chord)) return "Use a letter, number, punctuation key, arrow, or function key.";
  if (chord === defaultShortcut(id, mac) || aliases(id, mac).includes(chord)) return null;
  const parts = chord.split("+");
  const key = parts.pop()!;
  const ctrl = parts.includes("Ctrl"), alt = parts.includes("Alt"), meta = parts.includes("Meta"), shift = parts.includes("Shift");
  if (!ctrl && !alt && !meta && !(functionKey.test(key) && !shift)) {
    return "Add Ctrl, Alt, or Command, or use an available function key.";
  }
  if (!mac && meta || ctrl && alt || meta && (ctrl || alt) || alt && !shift && ["F4", "Tab", "Space", "Escape", "Home", "Insert", "ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"].includes(key)
    || mac && meta && ["Q", "H", "M", "Tab", "Space", "Escape", "`"].includes(key)) {
    return "This combination is reserved by the operating system.";
  }
  if (["Escape", "Tab", "ContextMenu", "Backspace", "Delete", "Insert", "Enter", "Space"].includes(key)
    || ["F2", "F5"].includes(key) || shift && key === "F10"
    || (ctrl || meta) && ["A", "C", "S", "V", "X"].includes(key)
    || (ctrl || meta) && shift && ["ArrowLeft", "ArrowRight"].includes(key)) {
    return "This key or combination is reserved for built-in controls, editing, or clipboard shortcuts.";
  }
  if (["F1", "F3", "F4", "F6", "F7", "F10", "F11", "F12"].includes(key)
    || (ctrl || meta) && !alt && (shift ? ["B", "C", "D", "Delete", "F", "G", "I", "J", "N", "O", "P", "Q", "R", "T", "W"].includes(key)
      : ["0", "=", "-", "B", "D", "F", "G", "J", "L", "N", "O", "P", "R", "T", "U", "W"].includes(key))) {
    return "This combination is reserved by the browser or WebView.";
  }
  return null;
}

export function shortcutError(id: ShortcutId, chord: string, overrides: ShortcutOverrides, mac: boolean): string | null {
  const conflict = shortcutActions.find(item => item.id !== id && effectiveShortcuts(item.id, overrides, mac).includes(chord));
  if (conflict) return `${shortcutLabel(chord)} is already assigned to ${conflict.label}.`;
  return reserved(id, chord, mac);
}

export function normalizeShortcutOverrides(raw: unknown, mac: boolean): ShortcutOverrides {
  const result: ShortcutOverrides = {};
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return result;
  for (const { id } of shortcutActions) {
    const value = (raw as Record<string, unknown>)[id];
    if (value === null || typeof value === "string" && !reserved(id, value, mac)) result[id] = value;
  }
  // Resolve collisions in settings imported or edited outside this UI. If an
  // override falls back to its default, repeat in case that introduces a clash.
  let changed;
  do {
    changed = false;
    const seen = new Map<string, ShortcutId>();
    for (const { id } of shortcutActions) {
      for (const chord of effectiveShortcuts(id, result, mac)) {
        const other = seen.get(chord);
        if (other) {
          const rejected = result[id] !== undefined ? id : other;
          delete result[rejected];
          changed = true;
        } else seen.set(chord, id);
      }
    }
  } while (changed);
  return result;
}

export function shortcutActionFor(event: Keys, overrides: ShortcutOverrides, mac: boolean): ShortcutId | undefined {
  const chord = shortcutFromEvent(event);
  return chord ? shortcutActions.find(({ id }) => effectiveShortcuts(id, overrides, mac).includes(chord))?.id : undefined;
}

export function readShortcuts(mac: boolean): ShortcutOverrides {
  try { return normalizeShortcutOverrides(JSON.parse(localStorage.getItem(storageKey) || "{}"), mac); }
  catch { return {}; }
}

export function saveShortcuts(overrides: ShortcutOverrides): boolean {
  try { localStorage.setItem(storageKey, JSON.stringify(overrides)); return true; }
  catch { return false; }
}
