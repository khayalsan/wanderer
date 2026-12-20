import type { Entry } from "./demo";

export type ComparisonStatus = "leftOnly" | "rightOnly" | "different" | "matchingMetadata" | "notCompared";
export type FileComparison = { name: string; status: ComparisonStatus; left: Entry[]; right: Entry[] };

const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });

/** Compare the two already-listed folders by exact display name. No I/O. */
export function compareFolderEntries(left: readonly Entry[], right: readonly Entry[], showHidden: boolean): FileComparison[] {
  const grouped = new Map<string, { left: Entry[]; right: Entry[] }>();
  function collect(entries: readonly Entry[], side: "left" | "right") {
    for (const entry of entries) {
      if (entry.hidden && !showHidden) continue;
      let pair = grouped.get(entry.name);
      if (!pair) grouped.set(entry.name, pair = { left: [], right: [] });
      pair[side].push(entry);
    }
  }
  collect(left, "left");
  collect(right, "right");
  return Array.from(grouped, ([name, pair]) => ({
    name, ...pair, status: comparePair(pair.left, pair.right),
  })).sort((a, b) => collator.compare(a.name, b.name) || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
}

function comparePair(left: Entry[], right: Entry[]): ComparisonStatus {
  // Some names may not round-trip into display text. Do not guess a match.
  if (left.length > 1 || right.length > 1) return "notCompared";
  if (!left.length) return "rightOnly";
  if (!right.length) return "leftOnly";
  const [a] = left, [b] = right;
  if (a.kind !== b.kind) return "different";
  if (a.kind !== "file") return "notCompared";
  const sizesKnown = a.size !== null && b.size !== null;
  const datesKnown = a.modified !== null && b.modified !== null;
  if ((sizesKnown && a.size !== b.size) || (datesKnown && a.modified !== b.modified)) return "different";
  return sizesKnown && datesKnown ? "matchingMetadata" : "notCompared";
}
