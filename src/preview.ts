import type { Entry } from "./demo";
import { maxMediaPreviewBytes, mediaPreviewFormat, type MediaPreviewFormat } from "./mediaPreviewFormat";

export type PreviewResult = { status: "text" | "truncated" | "unsupported" | "image" | "pdf"; text: string | null; dataUrl?: string; pdfBytes?: ArrayBuffer }
  | { status: "media"; text: null; dataUrl?: undefined; mediaBytes: ArrayBuffer; format: MediaPreviewFormat };

const samples: Record<string, string> = {
  "Read me.md": "# Wanderer sample\n\nThis is a synthetic note for the browser demo.\n",
  "Meeting notes.md": "# Meeting notes\n\nA calm place for a short synthetic note.\n",
  "Project notes.md": "# Project notes\n\n- Keep files easy to find\n- Let the content lead\n",
  "Schedule.csv": "Phase,Status\nSketch,Complete\nReview,Upcoming\n",
  "Shape studies.svg": "<svg viewBox=\"0 0 24 24\"><script>alert('synthetic')</script><circle cx=\"12\" cy=\"12\" r=\"8\" /></svg>\n",
};

export function demoPreview(entry: Entry): PreviewResult {
  const text = samples[entry.name];
  return text === undefined ? { status: "unsupported", text: null } : { status: "text", text };
}

// Match the native Quick Preview formats without reading neighboring files.
const textExtensions = new Set([
  "txt", "md", "csv", "json", "toml", "yaml", "yml", "xml", "html", "svg",
  "css", "js", "ts", "tsx", "rs", "py", "sh", "log",
]);

export const maxPdfPreviewBytes = 16 * 1024 * 1024;
export function isPdfPreview(name: string): boolean {
  return name.length > 4 && name.toLowerCase().endsWith(".pdf");
}

export function previewNeighbors(entries: readonly Entry[], path: string, mode: "demo" | "text" | "text-and-image" | "desktop-formats") {
  const index = entries.findIndex(entry => entry.path === path);
  const neighbor = (step: -1 | 1) => {
    if (index < 0) return undefined;
    for (let i = index + step; i >= 0 && i < entries.length; i += step) {
      const entry = entries[i];
      if (entry.kind !== "file") continue;
      if (mode === "demo") {
        if (Object.prototype.hasOwnProperty.call(samples, entry.name)) return entry;
        continue;
      }
      const dot = entry.name.lastIndexOf(".");
      if (dot <= 0) continue;
      const extension = entry.name.slice(dot + 1).toLowerCase();
      if (textExtensions.has(extension) ||
        ((mode === "text-and-image" || mode === "desktop-formats") && ["png", "jpg", "jpeg"].includes(extension) &&
          (entry.size === null || entry.size <= 4 * 1024 * 1024)) ||
        (mode === "desktop-formats" && isPdfPreview(entry.name) &&
          (entry.size === null || entry.size <= maxPdfPreviewBytes)) ||
        (mode === "desktop-formats" && mediaPreviewFormat(entry.name) &&
          (entry.size === null || entry.size <= maxMediaPreviewBytes))) return entry;
    }
    return undefined;
  };
  return { previous: neighbor(-1), next: neighbor(1) };
}
