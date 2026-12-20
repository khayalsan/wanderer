import { useLayoutEffect, useRef, useState } from "react";
import { displayPath } from "./displayPath";
import { useBackdropDismiss } from "./PopupBackdrop";
import type { OperationKind, OperationRecord, OperationStatus } from "./fileActivityLog";
import "./OperationHistory.css";

const headings: Record<OperationKind, string> = {
  copy: "Copy", move: "Move", rename: "Rename", duplicate: "Duplicate",
  trash: "Move to Trash", organize: "Organize", merge: "Merge", undo: "Undo",
};
const states: Record<OperationStatus, string> = {
  completed: "Completed", skipped: "Skipped", notStarted: "Not started", failed: "Failed",
  unverified: "Not verified", review: "Needs review",
};

export function OperationHistory({ records, saved, onClose, onClear, onFolder, undoRecord, onReviewUndo, retryRecord, onReviewRetry }: {
  records: OperationRecord[];
  saved: boolean;
  onClose: () => void;
  onClear: () => void;
  onFolder: (path: string) => void;
  undoRecord: OperationRecord | null;
  onReviewUndo: (record: OperationRecord) => void;
  retryRecord: OperationRecord | null;
  onReviewRetry: (record: OperationRecord) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const closeButton = useRef<HTMLButtonElement>(null);
  const [confirm, setConfirm] = useState(false);
  const backdrop = useBackdropDismiss(dialog, onClose);

  useLayoutEffect(() => {
    const element = dialog.current;
    if (!element) return;
    element.showModal();
    closeButton.current?.focus({ preventScroll: true });
    return () => { if (element.open) element.close(); };
  }, []);

  return <dialog className="operation-history" ref={dialog} aria-labelledby="operation-history-title" {...backdrop}
    onCancel={event => { event.preventDefault(); onClose(); }}
    onKeyDown={event => event.stopPropagation()}>
    <div className="operation-history-header">
      <h2 id="operation-history-title">File activity</h2>
      <button type="button" className="icon-button" ref={closeButton} aria-label="Close file activity" onClick={onClose}>
        <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.7" aria-hidden="true"><path d="M5 5l14 14M19 5 5 19"/></svg>
      </button>
    </div>
    <div className="operation-history-content">
      {!saved && <p role="status">Couldn’t save history changes to this device.</p>}
      {!records.length && <p role="status">No file operations recorded yet.</p>}
      {records.map(entry => {
        const counts = Object.entries(entry.counts).filter(([, count]) => count > 0);
        const total = counts.reduce((sum, [, n]) => sum + n, 0);
        return <details key={entry.id} className="operation-history-entry">
          <summary>
            <strong>{headings[entry.kind]}{entry.items.length === 1 && total === 1 ? `: ${entry.items[0].name}` : ""}</strong>
            <span>{counts.length ? counts.map(([state, count]) => `${count} ${states[state as OperationStatus].toLowerCase()}`).join(" · ") : "Check result"}</span>
            <time dateTime={new Date(entry.at).toISOString()}>{new Date(entry.at).toLocaleString(undefined, { dateStyle: "short", timeStyle: "short" })}</time>
          </summary>
          {entry.note && <p>{entry.note}</p>}
          {entry.folder && <div className="operation-history-location"><span>{displayPath(entry.folder)}</span><button type="button" onClick={() => { if (entry.folder) onFolder(entry.folder); }}>Open destination</button></div>}
          {entry.items.length > 0 && <ul>{entry.items.map((item, index) => <li key={index}>
            <div><strong>{item.name}</strong> <span>{states[item.status]}</span></div>
            {item.from && <span>From: {displayPath(item.from)}</span>}
            {item.to && <span>{item.status === "completed" ? "To" : "Reported destination"}: {displayPath(item.to)}</span>}
            {item.detail && <span>{item.detail}</span>}
          </li>)}</ul>}
          {total > entry.items.length && <p>Showing {entry.items.length} item details out of {total}.</p>}
          {(entry === undoRecord || entry === retryRecord) && <div className="operation-history-location">
            {entry === undoRecord && <button type="button" onClick={() => onReviewUndo(entry)}>Review Undo</button>}
            {entry === retryRecord && <button type="button" title="Free the occupied names before reviewing" onClick={() => onReviewRetry(entry)}>Review retry</button>}
          </div>}
        </details>;
      })}
    </div>
    <div className="operation-history-footer">
      {confirm ? <><span>Clear the log? Files won’t change.</span><button type="button" onClick={() => setConfirm(false)}>Cancel</button><button type="button" onClick={() => { onClear(); setConfirm(false); closeButton.current?.focus(); }}>Clear</button></> :
        <><span>Latest 100 operations on this device</span><button type="button" disabled={!records.length} onClick={() => setConfirm(true)}>Clear history</button></>}
    </div>
  </dialog>;
}
