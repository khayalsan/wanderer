// Keep this supported subset in sync with media_preview.rs. Filename choices
// here are UI-only; the native command separately checks the opened bytes.
export type MediaPreviewFormat = { kind: "audio" | "video"; mime: string };
export const maxMediaPreviewBytes = 32 * 1024 * 1024;

const candidates = new Map<string, MediaPreviewFormat>([
  ["mp3", { kind: "audio", mime: "audio/mpeg" }],
  ["wav", { kind: "audio", mime: "audio/wav" }],
  ["flac", { kind: "audio", mime: "audio/flac" }],
  ["ogg", { kind: "audio", mime: "audio/ogg" }],
  ["oga", { kind: "audio", mime: "audio/ogg" }],
  ["opus", { kind: "audio", mime: "audio/ogg" }],
  ["m4a", { kind: "audio", mime: "audio/mp4" }],
  ["mp4", { kind: "video", mime: "video/mp4" }],
  ["m4v", { kind: "video", mime: "video/mp4" }],
  ["webm", { kind: "video", mime: "video/webm" }],
  ["ogv", { kind: "video", mime: "video/ogg" }],
]);

export function mediaPreviewFormat(name: string): MediaPreviewFormat | undefined {
  const dot = name.lastIndexOf(".");
  return dot > 0 ? candidates.get(name.slice(dot + 1).toLowerCase()) : undefined;
}
