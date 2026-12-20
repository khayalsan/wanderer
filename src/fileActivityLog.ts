import { useCallback, useRef, useState } from "react";

export type OperationKind = "copy" | "move" | "rename" | "duplicate" | "trash" | "organize" | "merge" | "undo";
export type OperationStatus = "completed" | "skipped" | "notStarted" | "failed" | "unverified" | "review";
export type OperationItem = { name: string; status: OperationStatus; from?: string; to?: string; detail?: string };
type Counts = Record<OperationStatus, number>;
export type OperationRecord = {
  id: string; at: number; kind: OperationKind; folder?: string; items: OperationItem[]; counts: Counts; note?: string;
};

const kinds: OperationKind[] = ["copy", "move", "rename", "duplicate", "trash", "organize", "merge", "undo"];
const statuses: OperationStatus[] = ["completed", "skipped", "notStarted", "failed", "unverified", "review"];
const key = "wanderer.operationHistory.v1";
const keepRecords = 100;
const keepDetails = 32;

function object(value: unknown): Record<string, unknown> | null {
  return value !== null && typeof value === "object" ? value as Record<string, unknown> : null;
}

function clip(value: unknown, limit: number) {
  return typeof value === "string" && value ? value.slice(0, limit) : undefined;
}

function path(value: unknown) {
  // Keep full paths or omit them. A truncated path must never become a navigation target.
  return typeof value === "string" && value.length > 0 && value.length <= 32768 && !value.includes("\0") ? value : undefined;
}

function item(value: unknown): OperationItem | null {
  const row = object(value);
  if (!row || !statuses.includes(row.status as OperationStatus)) return null;
  return {
    name: clip(row.name, 512) ?? "Item", status: row.status as OperationStatus,
    from: path(row.from), to: path(row.to), detail: clip(row.detail, 1024),
  };
}

function read(): OperationRecord[] {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(key) ?? "null");
    if (!Array.isArray(value)) return [];
    return value.slice(0, keepRecords).flatMap((entry: unknown) => {
      const row = object(entry);
      const counts = object(row?.counts);
      if (!row || typeof row.id !== "string" || typeof row.at !== "number"
        || !Number.isFinite(row.at) || row.at < 0 || row.at > 8.64e15
        || !kinds.includes(row.kind as OperationKind) || !Array.isArray(row.items) || !counts
        || !statuses.every(status => typeof counts[status] === "number" && Number.isSafeInteger(counts[status]) && Number(counts[status]) >= 0)) return [];
      return [{
        id: row.id.slice(0, 64), at: row.at, kind: row.kind as OperationKind, folder: path(row.folder),
        note: clip(row.note, 1024), counts: counts as Counts,
        items: row.items.slice(0, keepDetails).map(item).filter((value): value is OperationItem => value !== null),
      }];
    });
  } catch { return []; }
}

export function useOperationHistory(enabled: boolean) {
  const [records, setRecords] = useState<OperationRecord[]>(() => enabled ? read() : []);
  const current = useRef(records);
  const serial = useRef(0);
  const [saved, setSaved] = useState(true);

  const write = useCallback((next: OperationRecord[]) => {
    current.current = next;
    setRecords(next);
    try {
      if (next.length) localStorage.setItem(key, JSON.stringify(next));
      else localStorage.removeItem(key);
      setSaved(true);
    } catch { setSaved(false); }
  }, []);

  const add = useCallback((kind: OperationKind, items: readonly OperationItem[], folder?: string | null, note?: string | null) => {
    if (!enabled || (!items.length && !note)) return;
    const counts: Counts = { completed: 0, skipped: 0, notStarted: 0, failed: 0, unverified: 0, review: 0 };
    for (const row of items) counts[row.status]++;
    const at = Date.now();
    const row: OperationRecord = {
      id: `${at}-${++serial.current}`, at, kind, folder: path(folder),
      items: items.slice(0, keepDetails).map(item).filter((value): value is OperationItem => value !== null),
      counts, note: clip(note, 1024),
    };
    write([row, ...current.current].slice(0, keepRecords));
    return row;
  }, [enabled, write]);

  const clear = useCallback(() => write([]), [write]);
  return { records, add, clear, saved };
}
