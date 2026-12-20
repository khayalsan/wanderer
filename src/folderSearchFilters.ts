export type SearchMode = "names" | "contents";
export type SearchKind = "any" | "files" | "folders";
const units = { B: 1n, KB: 1000n, MB: 1_000_000n, GB: 1_000_000_000n } as const;
export type SearchSizeUnit = keyof typeof units;
export const searchSizeUnits = ["B", "KB", "MB", "GB"] as const;

export type SearchFilterDraft = {
  kind: SearchKind;
  extension: string;
  modifiedSince: string;
  minimumSize: string;
  unit: SearchSizeUnit;
};
export const emptyFilters: SearchFilterDraft = {
  kind: "any", extension: "", modifiedSince: "", minimumSize: "", unit: "MB",
};

export type SearchFilters = {
  kind?: SearchKind;
  extension?: string;
  modifiedSince?: number;
  // Preserve exact bytes across IPC, even above JS Number precision.
  minimumBytes?: string;
};

export function prepareSearchFilters(draft: SearchFilterDraft): { filters: SearchFilters; description: string } {
  const filters: SearchFilters = {};
  const description: string[] = [];
  if (draft.kind !== "any") {
    filters.kind = draft.kind;
    description.push(draft.kind === "files" ? "Files" : "Folders");
  }
  if (draft.kind !== "folders") {
    const extension = draft.extension.trim().replace(/^\./, "");
    if (draft.extension.trim()) {
      if (!/^[A-Za-z0-9_+\-]{1,32}$/.test(extension)) throw new Error("Enter one extension, such as .pdf.");
      filters.extension = extension.toLowerCase();
      description.push(`.${filters.extension}`);
    }
    const size = draft.minimumSize.trim();
    if (size) {
      const match = /^(\d{1,20})(?:[.,](\d{1,3}))?$/.exec(size);
      if (!match) throw new Error("Enter a minimum file size, such as 5 or 2.5.");
      const multiplier = units[draft.unit];
      const fractional = BigInt((match[2] ?? "").padEnd(3, "0")) * multiplier;
      if (fractional % 1000n !== 0n) throw new Error("Enter the minimum in whole bytes.");
      const bytes = BigInt(match[1]) * multiplier + fractional / 1000n;
      if (bytes > (1n << 64n) - 1n) throw new Error("The minimum file size is too large.");
      filters.minimumBytes = bytes.toString();
      description.push(`At least ${size} ${draft.unit}`);
    }
  }
  if (draft.modifiedSince) {
    // Calendar input means midnight in the user's local time, not UTC.
    const parts = /^(\d{4})-(\d{2})-(\d{2})$/.exec(draft.modifiedSince);
    if (!parts) throw new Error("Enter a valid modified-since date.");
    const date = new Date(`${draft.modifiedSince}T00:00:00`);
    if (!Number.isFinite(date.getTime()) || date.getFullYear() !== Number(parts[1])
      || date.getMonth() + 1 !== Number(parts[2]) || date.getDate() !== Number(parts[3])) {
      throw new Error("Enter a valid modified-since date.");
    }
    filters.modifiedSince = Math.floor(date.getTime() / 1000);
    description.push(`Modified since ${draft.modifiedSince}`);
  }
  return { filters, description: description.join(" · ") };
}
