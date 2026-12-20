import { useBackdropDismiss } from "./PopupBackdrop";
import { useEffect, useId, useRef, useState } from "react";
import type { FormEvent } from "react";
import { normalizeExtension, previewMerge, previewOrganize, suggestMergeDestination } from "./operationPlan";
import type { MergeInput, OperationPreview, OrganizeRule, PlanDestination, PlanEntry } from "./operationPlan";
import { displayPath } from "./displayPath";
import type { OperationRecord } from "./fileActivityLog";
import { StyledSelect } from "./StyledSelect";
import "./OrganizeDialog.css";

type Output = { kind: "new" | "existing"; value: string };
type RuleDraft = { id: string; extensions: string; output: Output };
type Mode = "organize" | "merge" | "undo";
const maxMoves = 256;
const maxRules = 16;
const maxListedItems = 10_000;

export type CheckedOperationFolder = {
  path: string;
  name: string;
  entries: PlanEntry[];
  /** Advisory for both moves and the Merge suggestion. Native execution must recheck it. */
  moveEligible: boolean;
  caseSensitiveNames: boolean;
};

type BatchDestination = { id: string; kind: "new"; parentPath: string; name: string }
  | { id: string; kind: "existing"; path: string };

export type BatchRequest = {
  mode: Exclude<Mode, "undo"> | "move" | "rename";
  scopePath: string;
  selectedPaths: string[];
  destinations: BatchDestination[];
  /** Execute only this explicit list. Never expand it from rules or a new listing. */
  moves: ReadonlyArray<{ sourcePath: string; destinationId: string; directory: boolean; destinationName?: string }>;
};

export type OperationResult = {
  sourcePath: string;
  destinationPath?: string | null;
  folder?: boolean;
  status: "moved" | "skipped" | "notAttempted" | "failed" | "unverified";
  message?: string | null;
};

type FolderCleanup = { path: string; removed: boolean; message?: string | null };
export type PreparedBatch = { planId: string; cleanupPaths?: string[] };
export type BatchResult = { items: OperationResult[]; folderCleanup?: FolderCleanup[]; undoId: string | null; renameRetry?: { id: string; count: number } | null; warning: string | null; moveNotStarted?: boolean };

type Props = {
  mode: Mode;
  scopePath: string;
  selected: PlanEntry[];
  extensionChoices?: readonly string[];
  platform: "windows" | "posix";
  /** Integration must keep this dialog bound to its original scope and unmount it on a context change. */
  onClose: () => void;
  /** Advisory listing. No listing or renderer payload authorizes a move. */
  listFolder: (path: string) => Promise<CheckedOperationFolder>;
  prepare: (operation: BatchRequest) => Promise<PreparedBatch>;
  execute: (planId: string) => Promise<BatchResult>;
  undo: (undoId: string) => Promise<BatchResult>;
  initialUndoId?: string;
  initialUndoActivity?: OperationRecord;
};

type Review = { preview: OperationPreview; destinations: PlanDestination[]; planId: string | null; cleanupPaths?: string[] };
type MergeSources = { input: MergeInput; eligiblePaths: string[] };
const defaultOutput: Output = { kind: "new", value: "" };
const firstRule: RuleDraft = { id: "rule-1", extensions: "", output: defaultOutput };

function absolutePath(value: string, platform: Props["platform"]): boolean {
  if (platform === "posix") return value.startsWith("/");
  const dos = value.startsWith("\\\\?\\") ? value.slice(4) : value;
  return /^[a-z]:[\\/]/i.test(dos);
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

function PathLabel({ path }: { path: string }) {
  const shown = displayPath(path);
  const windowsPath = /^[A-Za-z]:[\\/]/.test(shown);
  const last = windowsPath ? Math.max(shown.lastIndexOf("\\"), shown.lastIndexOf("/")) : shown.lastIndexOf("/");
  const parent = last < 0 ? "" : shown.slice(0, last === 0 ? 1 : windowsPath && last === 2 ? 3 : last);
  const name = shown.slice(last + 1) || shown;
  return <span className="organize-path" title={shown}>
    <strong className="organize-path-name">{name}</strong>
    {parent && name !== shown && <small className="organize-path-parent">{parent}</small>}
  </span>;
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
    <label><span>Destination</span>
      <StyledSelect label={`${label} destination`} value={output.kind}
        onChange={kind => onChange({ kind, value: "" })}
        options={[{ value: "new", label: "New folder" }, { value: "existing", label: "Existing folder" }]}/>
    </label>
    <label><span>{output.kind === "new" ? "Folder name" : "Absolute path"}</span>
      <input aria-label={`${label} ${output.kind === "new" ? "folder name" : "absolute path"}`}
        type="text" maxLength={output.kind === "new" ? 255 : 1024} spellCheck={false} value={output.value} onChange={event => onChange({ ...output, value: event.target.value })} />
    </label>
  </div>;
}

/** Mount a fresh modal for one tab and one captured folder/selection. */
export function OrganizeDialog({ mode, scopePath, selected, extensionChoices = [], platform, onClose, listFolder, prepare, execute, undo, initialUndoId, initialUndoActivity }: Props) {
  const titleId = useId();
  const dialog = useRef<HTMLDialogElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const lock = useRef(false);
  const backdrop = useBackdropDismiss(dialog, () => { if (!lock.current) onClose(); });
  const active = useRef(false);
  const ruleId = useRef(1);
  const [rules, setRules] = useState([firstRule]);
  const [others, setOthers] = useState<Output | null>(null);
  const [includeOtherFolders, setIncludeOtherFolders] = useState(false);
  const [mergeOutput, setMergeOutput] = useState<Output>(defaultOutput);
  const [suggestion, setSuggestion] = useState<PlanEntry | null>(null);
  const [review, setReview] = useState<Review | null>(null);
  const [result, setResult] = useState<BatchResult | null>(null);
  const [showingUndo, setShowingUndo] = useState(mode === "undo");
  const [busy, setBusy] = useState<"checking" | "moving" | "undoing" | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [executionFailed, setExecutionFailed] = useState(false);
  const name = mode === "merge" ? "Merge" : "Organize";
  const offeredExtensions = extensionChoices.filter(extension => normalizeExtension(extension) === extension).slice(0, 128);

  useEffect(() => {
    active.current = true;
    const element = dialog.current;
    element?.showModal();
    return () => { active.current = false; element?.close(); };
  }, []);

  useEffect(() => {
    if (mode !== "merge") return;
    let valid = true;
    let entriesRead = 0;
    void loadMergeSources(selected, async path => {
      if (!valid || entriesRead > maxListedItems) throw new Error("Suggestion no longer available.");
      const listing = await listFolder(path);
      entriesRead += listing.entries.length;
      if (entriesRead > maxListedItems) throw new Error("Too many items for a suggestion.");
      return listing;
    }).then(({ input, eligiblePaths }) => {
      if (valid && entriesRead <= maxListedItems) setSuggestion(suggestMergeDestination(input, eligiblePaths));
    });
    return () => { valid = false; };
  }, [mode, selected, listFolder]);

  useEffect(() => { heading.current?.focus({ preventScroll: true }); }, [review, result]);

  async function check(event: FormEvent) {
    event.preventDefault();
    if (lock.current || mode === "undo") return;
    lock.current = true;
    setBusy("checking");
    setError(null);
    try {
      const reviewedFolders = new Map<string, Promise<CheckedOperationFolder>>();
      let listedItems = 0;
      function readForReview(path: string) {
        if (!active.current || listedItems > maxListedItems) return Promise.reject(new Error("Too many items to review. Choose fewer folders."));
        let pending = reviewedFolders.get(path);
        if (!pending) {
          pending = listFolder(path).then(folder => {
            listedItems += folder.entries.length;
            if (listedItems > maxListedItems) throw new Error("Too many items to review. Choose fewer folders.");
            return folder;
          });
          reviewedFolders.set(path, pending);
        }
        return pending;
      }
      const scope = await readForReview(scopePath);
      if (!active.current) return;
      const options = { caseSensitiveNames: scope.caseSensitiveNames, pathSeparator: platform === "windows" ? "\\" as const : "/" as const };
      let preview: OperationPreview;
      let destinations: PlanDestination[];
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
        destinations = [destination];
        preview = previewMerge(input, destination, options);
      } else {
        destinations = [];
        const plannedRules: OrganizeRule[] = [];
        for (const rule of rules) {
          const extensions = rule.extensions.split(/[\s,]+/).filter(Boolean);
          if (!extensions.length) throw new Error("Enter extensions for every rule, or remove the empty rule.");
          destinations.push(await resolveOutput(rule.id, rule.output, scope, platform, readForReview));
          plannedRules.push({ id: rule.id, destinationId: rule.id, extensions });
        }
        if (others) destinations.push(await resolveOutput("others", others, scope, platform, readForReview));
        preview = previewOrganize(scope.entries.map(entry => ({ ...entry, parentPath: scope.path })), plannedRules, destinations, options, others ? "others" : undefined, includeOtherFolders);
      }
      if (!active.current) return;
      if (listedItems > maxListedItems) throw new Error("Too many items to review. Choose fewer folders.");
      const allowed = preview.issues.some(issue => !issue.sourcePath) ? [] : preview.moves.filter(move => !move.blocked);
      if (allowed.length > maxMoves) throw new Error(`Review up to ${maxMoves} moves at a time.`);
      if (!allowed.length) {
        setReview({ destinations, preview, planId: null });
        return;
      }
      const used = new Set(allowed.map(move => move.destinationId));
      const { planId, cleanupPaths } = await prepare({
        mode, scopePath: scope.path, selectedPaths: mode === "merge" ? selected.map(entry => entry.path) : [],
        destinations: destinations.filter(destination => used.has(destination.id)).map(destination =>
          destination.kind === "existing" ? { id: destination.id, kind: "existing", path: destination.path }
            : { id: destination.id, kind: "new", parentPath: destination.parentPath, name: destination.name }),
        moves: allowed.map(move => ({ sourcePath: move.source.path, destinationId: move.destinationId, directory: move.source.kind === "folder" })),
      });
      if (active.current) setReview({ destinations, preview, planId, cleanupPaths });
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
    if (!review?.planId || hardIssue || !moves.length || lock.current || result || error) return;
    lock.current = true;
    setBusy("moving");
    try {
      const outcome = await execute(review.planId);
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
  async function restore() {
    const undoId = result ? result.undoId : initialUndoId;
    if (!undoId || lock.current) return;
    lock.current = true;
    setBusy("undoing");
    setError(null);
    try {
      const outcome = await undo(undoId);
      if (active.current) { setShowingUndo(true); setResult(outcome); }
    } catch (failure) {
      if (active.current) setError(String(failure instanceof Error ? failure.message : failure));
    } finally {
      lock.current = false;
      if (active.current) setBusy(null);
    }
  }

  const destinationsById = new Map<string, PlanDestination>(review?.destinations.map(destination => [destination.id, destination]));
  const counts = new Map<string, number>();
  for (const move of moves) counts.set(move.destinationId, (counts.get(move.destinationId) ?? 0) + 1);
  const cleanupPaths = review?.cleanupPaths ?? [];
  const untouched = review ? review.preview.untouched.filter(entry =>
    !cleanupPaths.includes(entry.path) && !review.destinations.some(destination => destination.kind === "existing" && destination.path === entry.path)) : [];
  const action = <button className="action-submit" type="button" disabled={Boolean(busy || !review?.planId || hardIssue || !moves.length || error)}
    onClick={() => void confirm()}>{partial ? "Move non-conflicting" : `Move ${moves.length} ${moves.length === 1 ? "item" : "items"}`}</button>;

  return <dialog {...backdrop} ref={dialog} className="organize-dialog" aria-labelledby={titleId} aria-busy={Boolean(busy)}
    onCancel={event => { event.preventDefault(); if (!lock.current) onClose(); }}
    onKeyDown={event => event.stopPropagation()}>
    <header className="organize-heading"><h2 id={titleId} ref={heading} tabIndex={-1}>
      {result ? showingUndo ? "Undo results" : "Move results" : mode === "undo" ? "Undo file batch" : review ? `Review ${name.toLowerCase()}` : name}
    </h2></header>
    {error && <p className="action-error organize-error" role="alert">{error}</p>}
    {result ? <>
      <div className="organize-content">
        <ul className="organize-list">{result.items.map((entry, index) => <li key={index}>
          {entry.status === "unverified" && entry.destinationPath ? <div className="organize-path">
            <small>From</small><PathLabel path={entry.sourcePath}/>
            <small>Expected at</small><PathLabel path={entry.destinationPath}/>
          </div> : <PathLabel path={entry.sourcePath}/>}
          <strong className="organize-row-detail">{entry.status === "moved" ? showingUndo ? "Restored" : "Moved"
            : entry.status === "notAttempted" ? "Not attempted" : entry.status === "unverified" ? "Location not verified"
            : entry.message ?? (entry.status === "skipped" ? "Skipped" : "Failed")}</strong>
        </li>)}</ul>
        {Boolean(result.folderCleanup?.length) && <section className="organize-review-section">
          <h3>Source folders</h3>
          <ul className="organize-list">{result.folderCleanup?.map(folder => <li key={folder.path}>
            <PathLabel path={folder.path}/>
            <span className="organize-row-detail">{folder.removed ? "Removed" : `Kept: ${folder.message ?? "could not remove"}`}</span>
          </li>)}</ul>
        </section>}
        {result.warning && <p className="organize-status" role="status">{result.warning}</p>}
      </div>
      <footer className="organize-footer">
        {result.undoId && <button type="button" className="action-cancel" disabled={Boolean(busy)} onClick={() => void restore()}>{busy === "undoing" ? "Undoing…" : showingUndo ? "Retry remaining" : "Undo"}</button>}
        <button type="button" className="action-submit" disabled={Boolean(busy)} onClick={onClose}>Done</button>
      </footer>
    </> : mode === "undo" ? <>
      <div className="organize-content">
        {initialUndoActivity && <section className="organize-review-section" aria-label="Original operation">
          <h3>{initialUndoActivity.kind === "rename" ? "Batch rename" : initialUndoActivity.kind === "merge" ? "Merge" : "Organize"}</h3>
          <p className="organize-status">{initialUndoActivity.counts.completed} completed in the original operation.</p>
          <ul className="organize-list">{initialUndoActivity.items.map((item, index) => item.status === "completed" && item.from && item.to ? <li key={index}>
            <PathLabel path={item.to}/><span className="organize-row-detail">Original: {displayPath(item.from)}</span>
          </li> : null)}</ul>
        </section>}
        <p className="organize-status">Only unchanged items with an available original name can be restored.</p>
      </div>
      <footer className="organize-footer">
        <button type="button" className="action-cancel" disabled={Boolean(busy)} onClick={onClose}>Cancel</button>
        <button type="button" className="action-submit" disabled={Boolean(busy)} onClick={() => void restore()}>{busy === "undoing" ? "Undoing…" : "Undo"}</button>
      </footer>
    </> : review ? <>
      <div className="organize-content organize-review">
        {counts.size > 0 && <section className="organize-review-destinations" aria-label="Destinations">
          <h3>{counts.size === 1 ? "Destination" : "Destinations"}</h3>
          <ul className="organize-destination-list">
            {review.destinations.filter(destination => counts.has(destination.id)).map(destination => {
              const count = counts.get(destination.id);
              return <li key={destination.id}><PathLabel path={labelDestination(destination)}/>
                <span className="organize-count">{count} {count === 1 ? "item" : "items"}</span>
              </li>;
            })}
          </ul>
        </section>}
        {moves.length > 0 && !hardIssue && <details className="organize-details organize-review-section" open>
          <summary>{moves.length} {moves.length === 1 ? "item" : "items"} to move</summary>
          <ul className="organize-list">{moves.map((move, index) => <li key={index}>
            <PathLabel path={move.source.path}/>
            {counts.size > 1 && <span className="organize-row-detail">→ {destinationsById.get(move.destinationId)?.name}</span>}
          </li>)}</ul>
        </details>}
        {review.preview.issues.length > 0 && <section className="organize-issues organize-review-section">
          <h3>{hardIssue ? "Needs attention" : "Will be skipped"} <span className="organize-section-count">{review.preview.issues.length}</span></h3>
          <ul className="organize-list">{review.preview.issues.slice(0, 256).map((issue, index) => <li key={index}>
            {issue.sourcePath ? <PathLabel path={issue.sourcePath}/> : <strong>{destinationsById.get(issue.destinationId ?? "")?.name ?? "Destination"}</strong>}
            <span className="organize-row-detail">{issue.message}</span>
          </li>)}</ul>
          {review.preview.issues.length > 256 && <p className="organize-status">Showing 256 of {review.preview.issues.length} issues.</p>}
        </section>}
        {cleanupPaths.length > 0 && <details className="organize-details organize-review-section">
          <summary>{cleanupPaths.length} {cleanupPaths.length === 1 ? "folder" : "folders"} to remove if emptied</summary>
          <ul className="organize-list">{cleanupPaths.map(path => <li key={path}><PathLabel path={path}/></li>)}</ul>
          <p className="organize-status">Undo recreates removed folders with their parent’s settings.</p>
        </details>}
        {untouched.length > 0 && <details className="organize-details organize-review-section">
          <summary>{untouched.length} left in place</summary>
          <ul className="organize-list">{untouched.slice(0, 256).map((entry, index) => <li key={index}><PathLabel path={entry.path}/></li>)}</ul>
          {untouched.length > 256 && <p className="organize-status">Showing the first 256.</p>}
        </details>}
        {!moves.length && !review.preview.issues.length && <p className="organize-status">Nothing to move.</p>}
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
                  value={rule.extensions} type="text" maxLength={256} spellCheck={false}
                  onChange={event => setRules(current => current.map(item => item.id === rule.id ? { ...item, extensions: event.target.value } : item))} /></label>
                <OutputFields label={`Rule ${index + 1}`} output={rule.output}
                  onChange={output => setRules(current => current.map(item => item.id === rule.id ? { ...item, output } : item))} />
                <button type="button" className="organize-text-button organize-remove" aria-label={`Remove rule ${index + 1}`}
                  title="Remove rule" onClick={() => setRules(current => current.filter(item => item.id !== rule.id))}>×</button>
              </div>
              {offeredExtensions.length > 0 && <details className="organize-details organize-types">
                <summary aria-label={`Choose types for rule ${index + 1}`}>Choose types</summary>
                <div className="organize-type-options">
                  {offeredExtensions.map(extension => {
                    const tokens = rule.extensions.split(/[\s,]+/).filter(Boolean);
                    const checked = tokens.some(value => normalizeExtension(value) === extension);
                    const full = !checked && [...tokens, extension].join(", ").length > 256;
                    return <label className="organize-toggle" key={extension}>
                      <input type="checkbox" checked={checked} disabled={full} onChange={event => {
                        const values = event.target.checked ? [...tokens, extension] : tokens.filter(value => normalizeExtension(value) !== extension);
                        const extensions = values.join(", ");
                        if (extensions.length <= 256) setRules(current => current.map(item => item.id === rule.id ? { ...item, extensions } : item));
                      }}/>{extension}
                    </label>;
                  })}
                </div>
              </details>}
            </fieldset>)}
            <button className="organize-text-button" type="button" disabled={rules.length >= maxRules} onClick={() => {
              const id = `rule-${++ruleId.current}`;
              setRules(current => [...current, { ...firstRule, id }]);
            }}>+ Add rule</button>
            <label className="organize-toggle"><input type="checkbox" checked={Boolean(others)}
              onChange={event => {
                setOthers(event.target.checked ? defaultOutput : null);
                if (!event.target.checked) setIncludeOtherFolders(false);
              }} /> Move other items</label>
            {others && <>
              <OutputFields label="Other items" output={others} onChange={setOthers} />
              <label className="organize-toggle"><input type="checkbox" checked={includeOtherFolders}
                onChange={event => setIncludeOtherFolders(event.target.checked)} /> Include folders</label>
            </>}
          </> : <>
            <OutputFields label="Merge" output={mergeOutput} onChange={setMergeOutput} />
            {suggestion && (mergeOutput.kind !== "existing" || mergeOutput.value !== suggestion.path) &&
              <button className="organize-text-button organize-suggestion" type="button" title={displayPath(suggestion.path)}
                onClick={() => setMergeOutput({ kind: "existing", value: suggestion.path })}>Use {suggestion.name} · Fewest moves</button>}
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
