// Only committed folder identities are stored. Contents and per-tab UI state stay in memory.
export const maxSessionTabs = 12;
const key = (native: boolean) => `wanderer.session.${native ? "native" : "sample"}.v1`;
export type SavedSession = { paths: string[]; active: number };
export type ReadSession = { paths: (string | null)[]; active: number };

export function readSession(native: boolean): ReadSession | null {
  try {
    const raw = localStorage.getItem(key(native));
    if (!raw || raw.length > maxSessionTabs * 4096 + 256) return null;
    const value: unknown = JSON.parse(raw);
    if (!value || typeof value !== "object") return null;
    const record = value as Record<string, unknown>;
    if (record.version !== 1 || !Array.isArray(record.paths) || record.paths.length < 1 || record.paths.length > maxSessionTabs) return null;
    const paths = record.paths.map((path: unknown) => typeof path === "string" && path.length > 0 && path.length <= 4096 && !/[\u0000-\u001f]/.test(path) ? path : null);
    return { paths, active: Number.isInteger(record.active) && (record.active as number) >= 0 && (record.active as number) < paths.length ? record.active as number : 0 };
  } catch { return null; }
}

export function saveSession(native: boolean, session: SavedSession): void {
  try { localStorage.setItem(key(native), JSON.stringify({ version: 1, paths: session.paths.slice(0, maxSessionTabs), active: session.active })); }
  catch { /* Browsing works when local storage is disabled. */ }
}

export function nearestSurvivingIndex(original: number, kept: number[]): number {
  let best = 0;
  for (let index = 1; index < kept.length; index++) {
    if (Math.abs(kept[index] - original) < Math.abs(kept[best] - original)) best = index;
  }
  return best;
}
