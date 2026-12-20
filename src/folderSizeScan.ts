import { Channel, invoke } from "@tauri-apps/api/core";

type NativeSize = { bytes: string; skipped: number; complete: boolean };
export type FolderMeasure = { bytes: bigint; skipped: number; complete: boolean };

// Serialize across mounted consumers, including after a cancelled component
// unmounts. Wait for the previous IPC call to settle, not just its UI state.
let previous: Promise<void> = Promise.resolve();

export function scanFolderSize(path: string, signal: AbortSignal): Promise<FolderMeasure> {
  const work = previous.then(async () => {
    if (signal.aborted) throw new DOMException("Folder size scan stopped", "AbortError");
    let scanId: number | null = null;
    const stop = () => {
      if (scanId !== null) void invoke("cancel_folder_size", { scanId }).catch(() => {});
    };
    const onStarted = new Channel<number>();
    onStarted.onmessage = id => {
      scanId = id;
      if (signal.aborted) stop();
    };
    signal.addEventListener("abort", stop, { once: true });
    try {
      const result = await invoke<NativeSize>("folder_size", { path, onStarted });
      if (signal.aborted) throw new DOMException("Folder size scan stopped", "AbortError");
      if (!/^\d{1,39}$/.test(result.bytes)) throw new Error("Invalid folder size");
      return { ...result, bytes: BigInt(result.bytes) };
    } finally {
      signal.removeEventListener("abort", stop);
    }
  });
  previous = work.then(() => {}, () => {});
  return work;
}

export function formatFolderSize(bytes: bigint): string {
  const units = ["B", "KB", "MB", "GB", "TB", "PB", "EB"];
  let unit = 0, scale = 1n;
  while (unit < units.length - 1 && bytes >= scale * 1000n) {
    unit++; scale *= 1000n;
  }
  if (unit > 0 && bytes < scale * 10n) {
    const tenths = (bytes * 10n + scale / 2n) / scale;
    return `${tenths / 10n}.${tenths % 10n} ${units[unit]}`;
  }
  return `${(bytes + scale / 2n) / scale} ${units[unit]}`;
}

export function folderMeasureLabel(measure: FolderMeasure): string {
  return `${measure.bytes.toLocaleString()} bytes${measure.complete ? "" : ` · Partial, ${measure.skipped} skipped`}`;
}
