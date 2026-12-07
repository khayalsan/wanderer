import type { Entry } from "./demo";

export type PreviewResult = { status: "text" | "truncated" | "unsupported" | "image"; text: string | null; dataUrl?: string };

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
