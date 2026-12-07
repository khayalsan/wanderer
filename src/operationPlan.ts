/**
 * Advisory, side-effect-free previews for Organize and Merge. These types are
 * deliberately not Tauri command inputs. Native code must reopen every source
 * and destination and decide again before making a filesystem change.
 */
export type PlanEntry = {
  path: string;
  name: string;
  parentPath?: string;
  kind: "file" | "folder" | "link";
};

export type PlanDestination =
  | { id: string; kind: "existing"; path: string; name: string; existingNames: string[]; caseSensitiveNames?: boolean }
  | { id: string; kind: "new"; parentPath: string; name: string; parentExistingNames: string[]; caseSensitiveNames?: boolean };

export type PlanIssue = {
  code: "invalid_rule" | "ambiguous_extension" | "invalid_destination" | "duplicate_destination" |
    "occupied_name" | "duplicate_name" | "unsupported_entry" | "source_is_destination" | "unavailable_source";
  message: string;
  sourcePath?: string;
  destinationId?: string;
};

export type PlannedMove = {
  source: PlanEntry;
  destinationId: string;
  /** The actual operation may proceed only after a native, race-safe recheck. */
  blocked: boolean;
};

export type OperationPreview = {
  /** False if any preview issue exists. It never authorizes a native write. */
  readyForNativeReview: boolean;
  moves: PlannedMove[];
  untouched: PlanEntry[];
  issues: PlanIssue[];
};

export type OrganizeRule = { id: string; extensions: string[]; destinationId: string };
export type PlanOptions = { caseSensitiveNames: boolean; pathSeparator?: "/" | "\\" };

function folded(value: string): string { return value.toLocaleLowerCase("en-US"); }
function nameKey(value: string, options: PlanOptions): string {
  return options.caseSensitiveNames ? value : folded(value);
}

/** A leading dot alone is not an extension; `archive.tar.gz` matches `.gz`. */
export function extensionOf(name: string): string | null {
  const lastDot = name.lastIndexOf(".");
  return lastDot > 0 && lastDot < name.length - 1 ? folded(name.slice(lastDot)) : null;
}

export function normalizeExtension(value: string): string | null {
  const raw = folded(value.trim());
  const extension = raw.startsWith(".") ? raw : `.${raw}`;
  return /^\.[a-z0-9][a-z0-9_-]*$/.test(extension) ? extension : null;
}

function issue(code: PlanIssue["code"], message: string, sourcePath?: string, destinationId?: string): PlanIssue {
  return { code, message, sourcePath, destinationId };
}

function reservationKey(destination: PlanDestination, options: PlanOptions): string {
  return destination.kind === "existing" ? `existing\0${nameKey(destination.path, options)}` :
    `new\0${nameKey(destination.parentPath, options)}\0${destinationNameKey(destination.name, destination, options)}`;
}

function destinationNameKey(value: string, destination: PlanDestination, options: PlanOptions): string {
  return (destination.caseSensitiveNames ?? options.caseSensitiveNames) ? value : folded(value);
}

function sameOrNestedPath(parent: string, candidate: string, options: PlanOptions): boolean {
  const parentKey = nameKey(parent, options);
  const candidateKey = nameKey(candidate, options);
  if (parentKey === candidateKey) return true;
  const separator = options.pathSeparator;
  return Boolean(separator && candidateKey.startsWith(parentKey.endsWith(separator) ? parentKey : parentKey + separator));
}

function validDestination(destination: PlanDestination): boolean {
  // Native name and path validation is still required. This rejects empty
  // output names and obviously incomplete preview forms only.
  return Boolean(destination.id && destination.name.trim() && destination.name !== "." && destination.name !== ".." &&
    (destination.kind === "existing" ? destination.path && Array.isArray(destination.existingNames) :
      destination.parentPath && Array.isArray(destination.parentExistingNames)));
}

function planMoves(
  proposed: { source: PlanEntry; destinationId: string }[],
  destinations: PlanDestination[],
  initialIssues: PlanIssue[],
  untouched: PlanEntry[],
  options: PlanOptions,
): OperationPreview {
  const issues = [...initialIssues];
  const destinationById = new Map<string, PlanDestination>();
  const newByParentAndName = new Map<string, string>();
  for (const destination of destinations) {
    if (!validDestination(destination) || destinationById.has(destination.id)) {
      issues.push(issue("invalid_destination", "Choose a valid, distinct destination.", undefined, destination.id));
      continue;
    }
    destinationById.set(destination.id, destination);
    if (destination.kind === "new") {
      if (destination.parentExistingNames.some(name => destinationNameKey(name, destination, options) === destinationNameKey(destination.name, destination, options)))
        issues.push(issue("occupied_name", "An output folder with this name already exists.", undefined, destination.id));
      const key = `${nameKey(destination.parentPath, options)}\0${destinationNameKey(destination.name, destination, options)}`;
      const previous = newByParentAndName.get(key);
      if (previous) issues.push(issue("duplicate_destination", "Two output folders have the same name.", undefined, destination.id));
      newByParentAndName.set(key, destination.id);
    }
  }

  const occupied = new Map<string, Set<string>>();
  for (const destination of destinations) {
    if (destination.kind !== "existing") continue;
    const key = reservationKey(destination, options);
    const names = occupied.get(key) ?? new Set<string>();
    for (const name of destination.existingNames) names.add(destinationNameKey(name, destination, options));
    occupied.set(key, names);
  }

  const moves: PlannedMove[] = [];
  const planned = new Map<string, PlannedMove[]>();
  for (const { source, destinationId } of proposed) {
    const destination = destinationById.get(destinationId);
    if (destination?.kind === "existing" && source.parentPath &&
      nameKey(source.parentPath, options) === nameKey(destination.path, options)) {
      untouched.push(source);
      continue;
    }

    const move = { source, destinationId, blocked: false };
    const block = (code: PlanIssue["code"], message: string) => {
      issues.push(issue(code, message, source.path, destinationId));
      move.blocked = true;
    };
    if (!destination) block("invalid_destination", "Choose a destination for this item.");
    if (source.kind === "link") block("unsupported_entry", "Linked item.");
    if (destination) {
      const target = destination.kind === "existing" ? destination.path : destination.parentPath;
      if (source.kind === "folder" && sameOrNestedPath(source.path, target, options)) {
        block("source_is_destination", "The destination is inside this folder.");
      }
      const key = reservationKey(destination, options);
      const name = destinationNameKey(source.name, destination, options);
      if (occupied.get(key)?.has(name)) {
        block("occupied_name", "That name already exists in the destination.");
      }
      if (!move.blocked) {
        const plannedKey = `${key}\0${name}`;
        const pair = planned.get(plannedKey) ?? [];
        pair.push(move);
        planned.set(plannedKey, pair);
      }
    }
    moves.push(move);
  }
  for (const collisions of planned.values()) {
    if (collisions.length < 2) continue;
    for (const move of collisions) {
      move.blocked = true;
      issues.push(issue("duplicate_name", "Another item has the same output name.", move.source.path, move.destinationId));
    }
  }
  return { readyForNativeReview: issues.length === 0, moves, untouched, issues };
}

/** Rules apply to direct files; the optional Others rule can include folders. */
export function previewOrganize(
  entries: PlanEntry[],
  rules: OrganizeRule[],
  destinations: PlanDestination[],
  options: PlanOptions,
  otherDestinationId?: string,
  includeOtherFolders = false,
): OperationPreview {
  const issues: PlanIssue[] = [];
  const byExtension = new Map<string, string>();
  for (const rule of rules) {
    if (!rule.id || !rule.extensions.length || !rule.destinationId) {
      issues.push(issue("invalid_rule", "Finish each extension rule before reviewing."));
      continue;
    }
    for (const input of rule.extensions) {
      const extension = normalizeExtension(input);
      if (!extension) { issues.push(issue("invalid_rule", `Invalid extension: ${input}`)); continue; }
      const previous = byExtension.get(extension);
      if (previous && previous !== rule.destinationId) {
        issues.push(issue("ambiguous_extension", `Assign ${extension} to only one destination.`));
      } else byExtension.set(extension, rule.destinationId);
    }
  }
  // Ambiguous assignments must never pick whichever rule happened to be first.
  if (issues.some(problem => problem.code === "ambiguous_extension" || problem.code === "invalid_rule"))
    return { readyForNativeReview: false, moves: [], untouched: entries, issues };

  const proposed: { source: PlanEntry; destinationId: string }[] = [];
  const untouched: PlanEntry[] = [];
  for (const entry of entries) {
    if (entry.kind === "folder") {
      const containsOutput = destinations.some(destination => destination.kind === "existing" &&
        sameOrNestedPath(entry.path, destination.path, options));
      if (includeOtherFolders && otherDestinationId && !containsOutput) proposed.push({ source: entry, destinationId: otherDestinationId });
      else untouched.push(entry);
      continue;
    }
    if (entry.kind !== "file") { untouched.push(entry); continue; }
    const destinationId = byExtension.get(extensionOf(entry.name) ?? "") ?? otherDestinationId;
    if (destinationId) proposed.push({ source: entry, destinationId });
    else untouched.push(entry);
  }
  return planMoves(proposed, destinations, issues, untouched, options);
}

export type MergeInput = {
  /** Selected direct children of the open folder. */
  selected: PlanEntry[];
  /** Items no longer present or of the reviewed kind in the refreshed scope. */
  unavailable?: PlanEntry[];
  /** Immediate children of each selected folder, keyed by its canonical path. */
  folderChildren: Record<string, PlanEntry[]>;
};

/** Merge is a preview of moving immediate contents, not a recursive copy. */
export function previewMerge(input: MergeInput, destination: PlanDestination, options: PlanOptions): OperationPreview {
  const proposed: { source: PlanEntry; destinationId: string }[] = [];
  const untouched: PlanEntry[] = [];
  const issues: PlanIssue[] = (input.unavailable ?? []).map(entry =>
    issue("unavailable_source", "The selected item changed or is missing.", entry.path));
  for (const selected of input.selected) {
    if (selected.kind === "link") {
      untouched.push(selected);
      issues.push(issue("unsupported_entry", "Linked items cannot be merged.", selected.path));
      continue;
    }
    if (selected.kind === "file") { proposed.push({ source: selected, destinationId: destination.id }); continue; }
    if (destination.kind === "existing" && nameKey(selected.path, options) === nameKey(destination.path, options)) {
      // The user-selected output folder stays where it is. Its contents are
      // already there and must not be counted as planned moves.
      untouched.push(selected);
      continue;
    }
    const children = input.folderChildren[selected.path];
    if (!children) {
      issues.push(issue("unavailable_source", "Could not read the folder.", selected.path));
      continue;
    }
    for (const child of children) {
      if (child.kind !== "link") proposed.push({ source: child, destinationId: destination.id });
      else untouched.push(child);
    }
  }
  return planMoves(proposed, [destination], issues, untouched, options);
}

/** Suggest a selected existing folder; never choose it on the user's behalf. */
export function suggestMergeDestination(input: MergeInput, eligibleDestinationPaths: readonly string[]): PlanEntry | null {
  const eligible = new Set(eligibleDestinationPaths);
  const folders = input.selected.flatMap(entry => {
    if (entry.kind !== "folder" || !eligible.has(entry.path)) return [];
    const children = input.folderChildren[entry.path];
    if (!children) return [];
    const avoidableMoves = children.reduce((count, child) => count + Number(child.kind !== "link"), 0);
    return [{ entry, avoidableMoves }];
  });
  folders.sort((a, b) => b.avoidableMoves - a.avoidableMoves ||
    (a.entry.path < b.entry.path ? -1 : a.entry.path === b.entry.path ? 0 : 1));
  return folders[0]?.entry ?? null;
}
