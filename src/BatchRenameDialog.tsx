import { useEffect, useId, useMemo, useRef, useState, type FormEvent } from "react";
import { useBackdropDismiss } from "./PopupBackdrop";
import { displayPath } from "./displayPath";
import type { BatchRequest, BatchResult, CheckedOperationFolder, PreparedBatch } from "./OrganizeDialog";
import "./OrganizeDialog.css";
import "./BatchRenameDialog.css";

type Item = { path: string; name: string };
type Rules = { find: string; replace: string; prefix: string; suffix: string; number: boolean; start: string; digits: string; keepExtension: boolean };
const defaults: Rules = { find: "", replace: "", prefix: "", suffix: "", number: false, start: "1", digits: "2", keepExtension: true };
const maxFiles = 256; // Native reviewed-batch limit.

function changeName(name: string, rules: Rules, index: number) {
  const lastDot = rules.keepExtension ? name.lastIndexOf(".") : -1;
  const hasExtension = lastDot > 0 && lastDot < name.length - 1;
  const stem = hasExtension ? name.slice(0, lastDot) : name;
  const body = rules.find ? stem.split(rules.find).join(rules.replace) : stem;
  const number = rules.number ? String(Number(rules.start) + index).padStart(Number(rules.digits), "0") : "";
  return rules.prefix + body + rules.suffix + number + (hasExtension ? name.slice(lastDot) : "");
}

function basicName(name: string, windows: boolean) {
  if (!name || name === "." || name === ".." || /[\/\u0000-\u001f\u007f-\u009f]/.test(name)) return false;
  if (!windows) return new TextEncoder().encode(name).length <= 255;
  return name.length <= 255 && !/[\\<>:"|?*~]|[. ]$/.test(name) &&
    !/^(con|prn|aux|nul|clock\$|com[1-9¹²³]|lpt[1-9¹²³]) *(?:\.|$)/i.test(name);
}

type Row = { source: Item; next: string; issue: string | null };
function preview(items: readonly Item[], rules: Rules, folder: CheckedOperationFolder | null, windows: boolean): Row[] {
  const indexedNames = new Set((folder?.entries ?? items).map(entry => entry.name.toLowerCase()));
  const currentFiles = folder ? new Set(folder.entries.filter(entry => entry.kind === "file").map(entry => entry.path)) : null;
  const names = items.map((item, index) => changeName(item.name, rules, index));
  const count = new Map<string, number>();
  for (const name of names) {
    const folded = name.toLowerCase();
    count.set(folded, (count.get(folded) ?? 0) + 1);
  }
  return items.map((source, index) => {
    const next = names[index];
    const folded = next.toLowerCase();
    let issue: string | null = null;
    if (currentFiles && !currentFiles.has(source.path)) issue = "Original unavailable";
    else if (source.name !== next) {
      if (!basicName(next, windows)) issue = "Invalid file name";
      else if (source.name.toLowerCase() === folded) issue = "Case-only change";
      else if ((count.get(folded) ?? 0) > 1) issue = "Duplicate name";
      else if (indexedNames.has(folded)) issue = "Name already taken";
    }
    return { source, next, issue };
  });
}

type Props = {
  scopePath: string;
  selected: readonly Item[];
  windows: boolean;
  listFolder: (path: string) => Promise<CheckedOperationFolder>;
  prepare: (request: BatchRequest) => Promise<PreparedBatch>;
  execute: (planId: string) => Promise<BatchResult>;
  undo: (undoId: string) => Promise<BatchResult>;
  onClose: () => void;
};

export function BatchRenameDialog({ scopePath, selected, windows, listFolder, prepare, execute, undo, onClose }: Props) {
  const title = useId();
  const dialog = useRef<HTMLDialogElement>(null);
  const focus = useRef<HTMLHeadingElement>(null);
  const active = useRef(false);
  const locked = useRef(false);
  const backdrop = useBackdropDismiss(dialog, () => { if (!locked.current) onClose(); });
  const [busy, setBusy] = useState<"checking" | "renaming" | "undoing" | null>(null);
  const [rules, setRules] = useState(defaults);
  const [review, setReview] = useState<{ rows: Row[]; planId: string | null } | null>(null);
  const [outcome, setOutcome] = useState<{ result: BatchResult; undo: boolean } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [uncertain, setUncertain] = useState(false);
  const proposed = useMemo(() => preview(selected, rules, null, windows), [selected, rules, windows]);
  const rows = review?.rows ?? proposed;
  const changed = rows.filter(row => row.source.name !== row.next).length;
  const issues = rows.some(row => row.issue);
  const numberingValid = !rules.number || /^\d{1,8}$/.test(rules.start) && /^[1-8]$/.test(rules.digits);
  const blocked = selected.length > maxFiles || !numberingValid || !changed || issues;

  useEffect(() => {
    const element = dialog.current;
    active.current = true;
    element?.showModal();
    focus.current?.focus({ preventScroll: true });
    return () => { active.current = false; element?.close(); };
  }, []);
  useEffect(() => { if (review || outcome || uncertain) focus.current?.focus({ preventScroll: true }); }, [review, outcome, uncertain]);

  const setRule = <K extends keyof Rules,>(key: K, value: Rules[K]) => {
    setRules(current => ({ ...current, [key]: value }));
    setError(null);
  };

  async function reviewNames(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (locked.current || blocked || review) return;
    locked.current = true;
    setBusy("checking");
    setError(null);
    try {
      const folder = await listFolder(scopePath);
      if (!active.current) return;
      if (folder.path !== scopePath || !folder.moveEligible) throw new Error("This folder is no longer available for batch rename.");
      const fresh = preview(selected, rules, folder, windows);
      let planId: string | null = null;
      if (!fresh.some(row => row.issue)) {
        const moves = fresh.filter(row => row.source.name !== row.next).map(row => ({
          sourcePath: row.source.path, destinationId: "current-folder", destinationName: row.next, directory: false,
        }));
        const prepared = await prepare({
          mode: "rename", scopePath, selectedPaths: selected.map(item => item.path),
          destinations: [{ id: "current-folder", kind: "existing", path: scopePath }], moves,
        });
        planId = prepared.planId;
      }
      if (active.current) setReview({ rows: fresh, planId });
    } catch (failure) {
      if (active.current) setError(String(failure instanceof Error ? failure.message : failure));
    } finally {
      locked.current = false;
      if (active.current) setBusy(null);
    }
  }

  async function apply(planId: string, reversing: boolean) {
    if (locked.current || uncertain) return;
    locked.current = true;
    setBusy(reversing ? "undoing" : "renaming");
    setError(null);
    try {
      const result = await (reversing ? undo(planId) : execute(planId));
      if (active.current) setOutcome({ result, undo: reversing });
    } catch (failure) {
      if (active.current) {
        setUncertain(true);
        setError(String(failure instanceof Error ? failure.message : failure));
      }
    } finally {
      locked.current = false;
      if (active.current) setBusy(null);
    }
  }

  return <dialog ref={dialog} aria-labelledby={title} className="organize-dialog batch-rename-dialog" {...backdrop}
    onCancel={event => { event.preventDefault(); if (!locked.current) onClose(); }}>
    <div className="organize-heading"><h2 id={title} ref={focus} tabIndex={-1}>{outcome ? "Rename results" : review ? "Review new names" : "Batch rename"}</h2></div>
    <form onSubmit={event => { void reviewNames(event); }}>
      <div className="organize-content">
        {!review && !outcome && !uncertain && <fieldset className="batch-rename-fields" disabled={Boolean(busy)}>
          <label>Find text<input value={rules.find} onChange={event => setRule("find", event.target.value)} maxLength={255} spellCheck={false}/></label>
          <label>Replace with<input value={rules.replace} onChange={event => setRule("replace", event.target.value)} disabled={!rules.find} maxLength={255} spellCheck={false}/></label>
          <label>Prefix<input value={rules.prefix} onChange={event => setRule("prefix", event.target.value)} maxLength={255} spellCheck={false}/></label>
          <label>Suffix<input value={rules.suffix} onChange={event => setRule("suffix", event.target.value)} maxLength={255} spellCheck={false}/></label>
          <label className="organize-toggle"><input type="checkbox" checked={rules.keepExtension} onChange={event => setRule("keepExtension", event.target.checked)}/>Keep extensions</label>
          <label className="organize-toggle"><input type="checkbox" checked={rules.number} onChange={event => setRule("number", event.target.checked)}/>Add numbering</label>
          {rules.number && <>
            <label>Start number<input inputMode="numeric" maxLength={8} value={rules.start} onChange={event => setRule("start", event.target.value)}/></label>
            <label>Minimum digits<input inputMode="numeric" maxLength={1} value={rules.digits} onChange={event => setRule("digits", event.target.value)}/></label>
          </>}
        </fieldset>}
        {selected.length > maxFiles && <p className="organize-status">Review up to {maxFiles} files at a time.</p>}
        {!numberingValid && <p className="organize-status">Use 1–8 digits for the starting number and a minimum width from 1 to 8.</p>}
        {!outcome && !uncertain && <>
          <p className="organize-status" role="status">{changed} of {selected.length} names change{issues ? " · Fix the flagged names before renaming." : ""}</p>
          <div tabIndex={0} role="region" className="batch-rename-list" aria-label="Name preview"><table>
            <thead><tr><th scope="col">Current name</th><th scope="col">New name</th></tr></thead>
            <tbody>{rows.slice(0, maxFiles).map(row => <tr key={row.source.path}>
              <td>{row.source.name}</td><td>{row.next}{row.issue && <small>{row.issue}</small>}</td>
            </tr>)}</tbody>
          </table></div>
        </>}
        {outcome && <ul className="organize-list" aria-label="Per-file results">{outcome.result.items.map(item => <li key={item.sourcePath}>
          <span title={displayPath(item.sourcePath)}>{displayPath(item.sourcePath)}{item.destinationPath && <><br/>{displayPath(item.destinationPath)}</>}</span>
          <span className="organize-row-detail">{item.status === "moved" ? (outcome.undo ? "Restored" : "Renamed") : item.status === "unverified" ? "Could not verify" : item.status === "notAttempted" ? "Not attempted" : item.status === "skipped" ? "Skipped" : "Not renamed"}{item.message && <><br/>{item.message}</>}</span>
        </li>)}</ul>}
        {outcome?.result.warning && <p className="action-error" role="alert">{outcome.result.warning}</p>}
        {uncertain && <p className="organize-status">Check the folder before retrying.</p>}
        {error && <p className="action-error" role="alert">{error}</p>}
      </div>
      <div className="organize-footer">
        <button type="button" className="action-cancel" disabled={Boolean(busy)} onClick={onClose}>{outcome || uncertain ? "Done" : "Cancel"}</button>
        {!outcome && !uncertain && (review ? <>
          <button type="button" className="action-cancel" disabled={Boolean(busy)} onClick={() => { setReview(null); setError(null); }}>Back</button>
          <button type="button" className="action-submit" disabled={Boolean(busy) || !review.planId}
            onClick={() => { if (review.planId) void apply(review.planId, false); }}>{busy === "renaming" ? "Renaming…" : "Rename files"}</button>
        </> : <button type="submit" className="action-submit" disabled={Boolean(busy) || blocked}>{busy === "checking" ? "Checking…" : "Review names"}</button>)}
        {outcome?.result.undoId && !uncertain && <button type="button" className="action-cancel" disabled={Boolean(busy)}
          onClick={() => { if (outcome.result.undoId) void apply(outcome.result.undoId, true); }}>{busy === "undoing" ? "Restoring…" : "Undo rename"}</button>}
      </div>
    </form>
  </dialog>;
}
