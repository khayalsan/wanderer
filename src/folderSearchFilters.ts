export type SearchMode = "names" | "contents";
export type SearchKind = "any" | "files" | "folders";
const units = { B: 1n, KB: 1000n, MB: 1_000_000n, GB: 1_000_000_000n } as const;
export type SearchSizeUnit = keyof typeof units;
export const searchSizeUnits = ["B", "KB", "MB", "GB"] as const;
export const maxSearchExtensions = 16;
export const maxSearchExtensionInput = maxSearchExtensions * 35;

export type SearchFilterDraft = {
  kind: SearchKind;
  extension: string;
  modifiedSince: string;
  minimumSize: string;
  unit: SearchSizeUnit;
  maximumSize: string;
  maximumUnit: SearchSizeUnit;
};
export const emptyFilters: SearchFilterDraft = {
  kind: "any", extension: "", modifiedSince: "", minimumSize: "", unit: "MB", maximumSize: "", maximumUnit: "MB",
};

export type SearchFilters = {
  kind?: SearchKind;
  extensions?: string[];
  modifiedSince?: number;
  // Preserve exact bytes across IPC, even above JS Number precision.
  minimumBytes?: string;
  maximumBytes?: string;
};

export function countSearchFilters(draft: SearchFilterDraft) {
  return Number(draft.kind !== "any") + Number(Boolean(draft.modifiedSince)) + (draft.kind === "folders" ? 0
    : Number(Boolean(draft.extension.trim())) + Number(Boolean(draft.minimumSize.trim())) + Number(Boolean(draft.maximumSize.trim())));
}

function sizeInBytes(value: string, unit: SearchSizeUnit, bound: "minimum" | "maximum") {
  const match = /^(\d{1,20})(?:[.,](\d{1,3}))?$/.exec(value);
  if (!match) throw new Error("Enter a " + bound + " file size, such as 5 or 2.5.");
  const multiplier = units[unit];
  const fractional = BigInt((match[2] ?? "").padEnd(3, "0")) * multiplier;
  if (fractional % 1000n !== 0n) throw new Error("Enter the " + bound + " in whole bytes.");
  const bytes = BigInt(match[1]) * multiplier + fractional / 1000n;
  if (bytes > (1n << 64n) - 1n) throw new Error("The " + bound + " file size is too large.");
  return bytes;
}

export function prepareSearchFilters(draft: SearchFilterDraft): { filters: SearchFilters; description: string } {
  const filters: SearchFilters = {};
  const description: string[] = [];
  if (draft.kind !== "any") {
    filters.kind = draft.kind;
    description.push(draft.kind === "files" ? "Files" : "Folders");
  }
  if (draft.kind !== "folders") {
    const source = draft.extension.trim();
    if (source) {
      const pieces = source.split(/[\s,;]+/).filter(Boolean);
      if (source.length > maxSearchExtensionInput || pieces.length > maxSearchExtensions) {
        throw new Error("Enter up to " + maxSearchExtensions + " extensions.");
      }
      const extensions = [...new Set(pieces.map(piece => piece.replace(/^\./, "").toLowerCase()))];
      if (extensions.length === 0 || extensions.some(extension => !/^[a-z0-9_+\-]{1,32}$/.test(extension))) {
        throw new Error("Enter extensions such as .pdf, .png.");
      }
      filters.extensions = extensions;
      description.push(extensions.map(extension => "." + extension).join(", "));
    }
    const minimum = draft.minimumSize.trim();
    const maximum = draft.maximumSize.trim();
    const minimumBytes = minimum ? sizeInBytes(minimum, draft.unit, "minimum") : null;
    const maximumBytes = maximum ? sizeInBytes(maximum, draft.maximumUnit, "maximum") : null;
    if (minimumBytes !== null && maximumBytes !== null && minimumBytes > maximumBytes) {
      throw new Error("Maximum file size cannot be smaller than the minimum.");
    }
    if (minimumBytes !== null) {
      filters.minimumBytes = minimumBytes.toString();
      description.push("At least " + minimum + " " + draft.unit);
    }
    if (maximumBytes !== null) {
      filters.maximumBytes = maximumBytes.toString();
      description.push("At most " + maximum + " " + draft.maximumUnit);
    }
  }
  if (draft.modifiedSince) {
    // Calendar input means midnight in the user's local time, not UTC.
    const parts = /^(\d{4})-(\d{2})-(\d{2})$/.exec(draft.modifiedSince);
    if (!parts) throw new Error("Enter a valid modified-since date.");
    const date = new Date(draft.modifiedSince + "T00:00:00");
    if (!Number.isFinite(date.getTime()) || date.getFullYear() !== Number(parts[1])
      || date.getMonth() + 1 !== Number(parts[2]) || date.getDate() !== Number(parts[3])) {
      throw new Error("Enter a valid modified-since date.");
    }
    filters.modifiedSince = Math.floor(date.getTime() / 1000);
    description.push("Modified since " + draft.modifiedSince);
  }
  return { filters, description: description.join(" · ") };
}
