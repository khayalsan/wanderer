import { useEffect, useId, useRef, useState } from "react";
import type { FormEvent } from "react";
import { previewMerge, previewOrganize, suggestMergeDestination } from "./operationPlan";
import type { MergeInput, OperationPreview, OrganizeRule, PlanDestination, PlanEntry } from "./operationPlan";
import "./OrganizeDialog.css";

type Output = { kind: "new" | "existing"; value: string };
type RuleDraft = { id: string; extensions: string; output: Output };
type Mode = "organize" | "merge";

export type CheckedOperationFolder = {
  path: string;
  name: string;
  entries: PlanEntry[];
  /** Opaque native evidence for this complete listing and its item identities. */
  reviewToken: string;
  /** Advisory for both moves and the Merge suggestion. Native execution must recheck it. */
  moveEligible: boolean;
  caseSensitiveNames: boolean;
};

export type ConfirmedOperation = {
  mode: Mode;
  scopePath: string;
  folderReviewTokens: readonly string[];
  destinations: PlanDestination[];
  /** Execute only this explicit list. Never expand it from rules or a new listing. */
  moves: ReadonlyArray<{ sourcePath: string; destinationId: string }>;
};

export type OperationResult = {
  sourcePath: string;
  status: "moved" | "skipped" | "failed";
  message?: string;
};

type Props = {
  mode: Mode;
  scopePath: string;
  selected: PlanEntry[];
  platform: "windows" | "posix";
  /** Integration must keep this dialog bound to its original scope and unmount it on a context change. */
  onClose: () => void;
  /** Native validation only; must reject inaccessible paths and never return a partial listing. */
  listFolder: (path: string) => Promise<CheckedOperationFolder>;
  /** Native preconditions, journal, and no-replace dispatch are required before wiring this up. */
  executeConfirmed: (operation: ConfirmedOperation) => Promise<OperationResult[]>;
};

type Review = { preview: OperationPreview; destinations: PlanDestination[]; scopePath: string; folderReviewTokens: string[] };
type MergeSources = { input: MergeInput; eligiblePaths: string[] };
const defaultOutput: Output = { kind: "new", value: "" };
const firstRule: RuleDraft = { id: "rule-1", extensions: "", output: defaultOutput };

function absolutePath(value: string, platform: Props["platform"]): boolean {
  if (platform === "posix") return value.startsWith("/");
  return /^(?:[a-z]:[\\/]|\\\\[^\\/]+[\\/][^\\/]+)/i.test(value);
}

function folderName(value: string, platform: Props["platform"]): boolean {
  if (!value.trim() || value === "." || value === ".." || /[\/\u0000]/.test(value)) return false;
  if (platform === "posix") return true;
  return !/[\\<>:"|?*\u0001-\u001f]|[. ]$/.test(value) && !/^(con|prn|aux|nul|com[1-9¹²³]|lpt[1-9¹²³])(?:\.|$)/i.test(value);
}

function labelDestination(dest: PlanDestination): string {
  if (dest.kind === "existing") return dest.path;
  const sep = /^[a-z]:|^\\\\/i.test(dest.parentPath) ? "\\" : "/";
  return dest.parentPath + (dest.parentPath.endsWith(sep) ? "" : sep) + dest.name;
}

async function resolveOutput(
  id: string, output: Output, scope: CheckedOperationFolder,
  platform: Props["platform"], listFolder: Props["listFolder"],
): Promise<PlanDestination> {
  if (output.kind === "new") {
    if (!folderName(output.value, platform)) throw new Error("Enter a valid new folder name.");
    if (!scope.moveEligible) throw new Error("The current folder cannot be used as a destination.");
    return { id, kind: "new", parentPath: scope.path, name: output.value, parentExistingNames: scope.entries.map(item => item.name), caseSensitiveNames: scope.caseSensitiveNames };
  }
  if (!absolutePath(output.value, platform)) throw new Error("Enter an absolute folder path.");
  const folder = await listFolder(output.value);
  if (!folder.moveEligible) throw new Error("Choose an eligible folder on the same volume.");
  return { id, kind: "existing", path: folder.path, name: folder.name, existingNames: folder.entries.map(item => item.name), caseSensitiveNames: folder.caseSensitiveNames };
}

async function loadMergeSources(selected: PlanEntry[], listFolder: Props["listFolder"]): Promise<MergeSources> {
  const folderChildren: MergeInput["folderChildren"] = Object.create(null);
  const eligiblePaths: string[] = [];
  // Check in selection order, without issuing unbounded simultaneous native requests.
  for (const folder of selected) {
    if (folder.kind !== "folder") continue;
    try {
      const checked = await listFolder(folder.path);
      if (checked.path !== folder.path) continue;
      folderChildren[folder.path] = checked.entries.map(entry => ({ ...entry, parentPath: checked.path }));
      if (checked.moveEligible) eligiblePaths.push(folder.path);
    } catch {
      // An unavailable selected folder stays in place and is named in review.
    }
  }
  return { input: { selected, folderChildren }, eligiblePaths };
}

function OutputFields({ label, output, onChange }: { label: string; output: Output; onChange: (output: Output) => void }) {
  return <div className="organize-output">
    <label><span>Destination</span><select aria-label={`${label} destination`} value={output.kind}
      onChange={event => onChange({ kind: event.target.value === "existing" ? "existing" : "new", value: "" })}>
      <option value="new">New folder</option><option value="existing">Existing folder</option>
    </select></label>
    <label><span>{output.kind === "new" ? "Folder name" : "Absolute path"}</span>
      <input aria-label={`${label} ${output.kind === "new" ? "folder name" : "absolute path"}`}
        type="text" spellCheck={false} value={output.value} onChange={event => onChange({ ...output, value: event.target.value })} />
    </label>
  </div>;
}

/** Mount one instance for a single invocation; currently not connected to the app. */
export function OrganizeDialog({ mode, scopePath, selected, platform, onClose, listFolder, executeConfirmed }: Props) {
  const titleId = useId();
  const dialog = useRef<HTMLDialogElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const lock = useRef(false);
  const active = useRef(false);
  const ruleId = useRef(1);
  const [rules, setRules] = useState([firstRule]);
  const [others, setOthers] = useState<Output | null>(null);
  const [mergeOutput, setMergeOutput] = useState<Output>(defaultOutput);
  const [suggestion, setSuggestion] = useState<PlanEntry | null>(null);
  const [review, setReview] = useState<Review | null>(null);
  const [result, setResult] = useState<OperationResult[] | null>(null);
  const [busy, setBusy] = useState<"checking" | "moving" | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [executionFailed, setExecutionFailed] = useState(false);
  const name = mode === "merge" ? "Merge" : "Organize";

  useEffect(() => {
    active.current = true;
    const element = dialog.current;
    element?.showModal();
    return () => { active.current = false; element?.close(); };
  }, []);

  useEffect(() => {
    if (mode !== "merge") return;
    let valid = true;
    void loadMergeSources(selected, listFolder).then(({ input, eligiblePaths }) => {
      if (valid) setSuggestion(suggestMergeDestination(input, eligiblePaths));
    });
    return () => { valid = false; };
  }, [mode, selected, listFolder]);

  useEffect(() => { heading.current?.focus({ preventScroll: true }); }, [review, result]);

  async function check(event: FormEvent) {
    event.preventDefault();
    if (lock.current) return;
    lock.current = true;
    setBusy("checking");
    setError(null);
    try {
      const reviewedFolders = new Map<string, Promise<CheckedOperationFolder>>();
      const folderReviewTokens: string[] = [];
      function readForReview(path: string) {
        let pending = reviewedFolders.get(path);
        if (!pending) {
          pending = listFolder(path).then(folder => {
            folderReviewTokens.push(folder.reviewToken);
            return folder;
          });
          reviewedFolders.set(path, pending);
        }
        return pending;
      }
      const scope = await readForReview(scopePath);
      if (!active.current) return;
      const options = { caseSensitiveNames: scope.caseSensitiveNames, pathSeparator: platform === "windows" ? "\\" as const : "/" as const };
      if (mode === "merge") {
        const listed = new Map(scope.entries.map(entry => [entry.path, entry]));
        const eligible = selected.flatMap(entry => {
          const fresh = listed.get(entry.path);
          return fresh && fresh.kind === entry.kind ? [{ ...fresh, parentPath: scope.path }] : [];
        });
        const unavailable = selected.filter(entry => listed.get(entry.path)?.kind !== entry.kind);
        const { input } = await loadMergeSources(eligible, readForReview);
        // Missing or changed selections are not silently replaced by a different item.
        input.unavailable = unavailable;
        const destination = await resolveOutput("output", mergeOutput, scope, platform, readForReview);
        if (active.current) setReview({ destinations: [destination], preview: previewMerge(input, destination, options), scopePath: scope.path, folderReviewTokens });
      } else {
        const destinations: PlanDestination[] = [];
        const plannedRules: OrganizeRule[] = [];
        for (const rule of rules) {
          const extensions = rule.extensions.split(/[\s,]+/).filter(Boolean);
          if (!extensions.length) throw new Error("Enter extensions for every rule, or remove the empty rule.");
          destinations.push(await resolveOutput(rule.id, rule.output, scope, platform, readForReview));
          plannedRules.push({ id: rule.id, destinationId: rule.id, extensions });
        }
        if (others) destinations.push(await resolveOutput("others", others, scope, platform, readForReview));
        if (active.current) setReview({ destinations, preview: previewOrganize(scope.entries.map(entry => ({ ...entry, parentPath: scope.path })), plannedRules, destinations, options, others ? "others" : undefined), scopePath: scope.path, folderReviewTokens });
      }
    } catch (failure) {
      if (active.current) setError(String(failure instanceof Error ? failure.message : failure));
    } finally {
      lock.current = false;
      if (active.current) setBusy(null);
    }
  }

  const hardIssue = review?.preview.issues.some(issue => !issue.sourcePath);
  const moves = hardIssue ? [] : review?.preview.moves.filter(move => !move.blocked) ?? [];
  const partial = Boolean(review?.preview.issues.some(issue => issue.sourcePath));
  async function confirm() {
    if (!review || hardIssue || !moves.length || lock.current || result || error) return;
    lock.current = true;
    setBusy("moving");
    try {
      const used = new Set(moves.map(move => move.destinationId));
      const outcome = await executeConfirmed({ mode, scopePath: review.scopePath, folderReviewTokens: review.folderReviewTokens,
        destinations: review.destinations.filter(destination => used.has(destination.id)),
        moves: moves.map(move => ({ sourcePath: move.source.path, destinationId: move.destinationId })),
      });
      if (active.current) setResult(outcome);
    } catch (failure) {
      if (active.current) {
        setExecutionFailed(true);
        setError(String(failure instanceof Error ? failure.message : failure));
      }
    } finally {
      lock.current = false;
      if (active.current) setBusy(null);
    }
  }

  const destinationsById = new Map<string, PlanDestination>(review?.destinations.map(destination => [destination.id, destination]));
  const counts = new Map<string, number>();
  for (const move of moves) counts.set(move.destinationId, (counts.get(move.destinationId) ?? 0) + 1);
  const action = <button className="action-submit" type="button" disabled={Boolean(busy || hardIssue || !moves.length || error)}
    onClick={() => void confirm()}>{partial ? "Move non-conflicting" : `Move ${moves.length} ${moves.length === 1 ? "item" : "items"}`}</button>;

  return <dialog ref={dialog} className="organize-dialog" aria-labelledby={titleId} aria-busy={Boolean(busy)}
    onCancel={event => { event.preventDefault(); if (!lock.current) onClose(); }}
    onKeyDown={event => event.stopPropagation()}>
    <header className="organize-heading"><h2 id={titleId} ref={heading} tabIndex={-1}>
      {result ? "Move results" : review ? `Review ${name.toLowerCase()}` : name}
    </h2></header>
    {error && <p className="action-error organize-error" role="alert">{error}</p>}
    {result ? <>
      <div className="organize-content">
        <ul className="organize-list">{result.map((entry, index) => <li key={index}>
          <span>{entry.sourcePath}</span><strong>{entry.status === "moved" ? "Moved" : entry.message ?? (entry.status === "skipped" ? "Skipped" : "Failed")}</strong>
        </li>)}</ul>
      </div>
      <footer className="organize-footer"><button type="button" className="action-submit" onClick={onClose}>Done</button></footer>
    </> : review ? <>
      <div className="organize-content">
        <ul className="organize-list">
          {review.destinations.filter(destination => counts.has(destination.id)).map(destination => <li key={destination.id}>
            <span>{labelDestination(destination)}</span><strong>{counts.get(destination.id)}</strong>
          </li>)}
        </ul>
        {moves.length > 0 && !hardIssue && <details className="organize-details">
          <summary>{moves.length} to move</summary>
          <ul className="organize-list">{moves.map((move, index) => <li key={index}>
            <span>{move.source.path}</span><strong>{destinationsById.get(move.destinationId)?.name}</strong>
          </li>)}</ul>
        </details>}
        {review.preview.issues.length > 0 && <section className="organize-issues">
          <h3>{hardIssue ? "Needs attention" : "Will be skipped"}</h3>
          <ul className="organize-list">{review.preview.issues.map((issue, index) => <li key={index}>
            <span>{issue.sourcePath ?? destinationsById.get(issue.destinationId ?? "")?.name}</span><strong>{issue.message}</strong>
          </li>)}</ul>
        </section>}
        {review.preview.untouched.length > 0 && <details className="organize-details">
          <summary>{review.preview.untouched.length} left in place</summary>
          <ul className="organize-list">{review.preview.untouched.map((entry, index) => <li key={index}><span>{entry.path}</span></li>)}</ul>
        </details>}
        {!moves.length && !review.preview.issues.length && <p className="organize-status">Nothing to move.</p>}
        {mode === "merge" && moves.length > 0 && <p className="organize-status">Source folders stay in place.</p>}
        {busy === "moving" && <p className="organize-status" role="status">Moving…</p>}
      </div>
      <footer className="organize-footer">
        {executionFailed ? <button type="button" className="action-submit" onClick={onClose}>Done</button> : <>
          <button type="button" className="action-cancel" disabled={Boolean(busy)} onClick={() => { setError(null); setReview(null); }}>Back</button>
          <button type="button" className="action-cancel" disabled={Boolean(busy)} onClick={onClose}>Cancel</button>
          {action}
        </>}
      </footer>
    </> : <form onSubmit={event => void check(event)}>
      <div className="organize-content">
        <fieldset disabled={Boolean(busy)} className="organize-fields">
          {mode === "organize" ? <>
            {rules.map((rule, index) => <fieldset key={rule.id} className="organize-rule">
              <legend>Rule {index + 1}</legend>
              <div className="organize-rule-line">
                <label><span>Extensions</span><input aria-label={`Rule ${index + 1} extensions`} placeholder=".png, .jpg"
                  value={rule.extensions} type="text" spellCheck={false}
                  onChange={event => setRules(current => current.map(item => item.id === rule.id ? { ...item, extensions: event.target.value } : item))} /></label>
                <OutputFields label={`Rule ${index + 1}`} output={rule.output}
                  onChange={output => setRules(current => current.map(item => item.id === rule.id ? { ...item, output } : item))} />
                <button type="button" className="organize-text-button organize-remove" aria-label={`Remove rule ${index + 1}`}
                  title="Remove rule" onClick={() => setRules(current => current.filter(item => item.id !== rule.id))}>×</button>
              </div>
            </fieldset>)}
            <button className="organize-text-button" type="button" onClick={() => {
              const id = `rule-${++ruleId.current}`;
              setRules(current => [...current, { ...firstRule, id }]);
            }}>+ Add rule</button>
            <label className="organize-toggle"><input type="checkbox" checked={Boolean(others)}
              onChange={event => setOthers(event.target.checked ? defaultOutput : null)} /> Move other files</label>
            {others && <OutputFields label="Other files" output={others} onChange={setOthers} />}
          </> : <>
            <OutputFields label="Merge" output={mergeOutput} onChange={setMergeOutput} />
            {suggestion && (mergeOutput.kind !== "existing" || mergeOutput.value !== suggestion.path) &&
              <button className="organize-text-button organize-suggestion" type="button" title={suggestion.path}
                onClick={() => setMergeOutput({ kind: "existing", value: suggestion.path })}>Use {suggestion.name} · Most items</button>}
          </>}
        </fieldset>
        {busy === "checking" && <p className="organize-status" role="status">Checking folders…</p>}
      </div>
      <footer className="organize-footer">
        <button className="action-cancel" type="button" disabled={Boolean(busy)} onClick={onClose}>Cancel</button>
        <button className="action-submit" type="submit" disabled={Boolean(busy || (mode === "organize" && !rules.length && !others))}>Review</button>
      </footer>
    </form>}
  </dialog>;
}
