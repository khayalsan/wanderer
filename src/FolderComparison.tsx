import { useLayoutEffect, useMemo, useRef, useState } from "react";
import type { Entry, Folder } from "./demo";
import { displayPath } from "./displayPath";
import { compareFolderEntries, type ComparisonStatus } from "./comparisonModel";
import { useBackdropDismiss } from "./PopupBackdrop";
import { StyledSelect } from "./StyledSelect";
import "./FolderComparison.css";

const labels: Record<ComparisonStatus, string> = {
  leftOnly: "Left only", rightOnly: "Right only", different: "Different",
  matchingMetadata: "Same size and date", notCompared: "Not compared",
};
const choices = ["differences", "leftOnly", "rightOnly", "different", "notCompared", "matchingMetadata", "all"] as const;
type Filter = typeof choices[number];
const pageSize = 100;
const dates = new Intl.DateTimeFormat(undefined, { dateStyle: "short", timeStyle: "medium" });

type Props = { left: Folder; right: Folder; showHidden: boolean; onClose: () => void };

export function FolderComparison({ left, right, showHidden, onClose }: Props) {
  const panel = useRef<HTMLDialogElement>(null);
  const close = useRef<HTMLButtonElement>(null);
  const dismiss = useBackdropDismiss(panel, onClose);
  const [filter, setFilter] = useState<Filter>("differences");
  const [page, setPage] = useState(0);
  const rows = useMemo(() => compareFolderEntries(left.entries, right.entries, showHidden), [left, right, showHidden]);
  const count = useMemo(() => {
    const totals = { differences: 0, leftOnly: 0, rightOnly: 0, different: 0, matchingMetadata: 0, notCompared: 0, all: rows.length };
    for (const row of rows) {
      totals[row.status]++;
      if (row.status === "leftOnly" || row.status === "rightOnly" || row.status === "different") totals.differences++;
    }
    return totals;
  }, [rows]);
  const shown = useMemo(() => filter === "all" ? rows : rows.filter(row => filter === "differences"
    ? row.status === "leftOnly" || row.status === "rightOnly" || row.status === "different"
    : row.status === filter), [rows, filter]);
  const last = Math.max(0, Math.ceil(shown.length / pageSize) - 1);

  useLayoutEffect(() => {
    const dialog = panel.current;
    if (!dialog) return;
    dialog.showModal();
    close.current?.focus({ preventScroll: true });
    return () => { if (dialog.open) dialog.close(); };
  }, []);

  return <dialog ref={panel} id="folder-comparison" className="folder-comparison" aria-labelledby="folder-compare-title"
    {...dismiss} onCancel={event => { event.preventDefault(); onClose(); }}
    onKeyDown={event => event.stopPropagation()}>
    <div className="folder-compare-header">
      <h2 id="folder-compare-title">Compare folders</h2>
      <button type="button" className="icon-button" ref={close} aria-label="Close folder comparison" onClick={onClose}>
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.7" aria-hidden="true"><path d="M5 5l14 14M19 5 5 19"/></svg>
      </button>
    </div>
    <div className="folder-compare-context">
      <div><strong>Left</strong><span title={displayPath(left.path)}>{displayPath(left.path)}</span></div>
      <div><strong>Right</strong><span title={displayPath(right.path)}>{displayPath(right.path)}</span></div>
      <p>Snapshot of these folders. Matches use size and modified time, not file contents. Subfolders aren’t opened.{!showHidden && " Hidden items are excluded."}</p>
    </div>
    <div className="folder-compare-controls">
      <StyledSelect label="Show" prefix="Show" value={filter}
        onChange={value => { setFilter(value); setPage(0); }}
        options={choices.map(value => ({
          value,
          label: `${value === "all" ? "All names" : value === "differences" ? "Differences" : labels[value]} (${count[value]})`,
        }))}/>
      {count.notCompared > 0 && <span>{count.notCompared} not compared</span>}
    </div>
    <div className="folder-compare-scroll">
      {shown.length ? <table>
        <thead><tr><th scope="col">Name</th><th scope="col">Left</th><th scope="col">Right</th><th scope="col">Result</th></tr></thead>
        <tbody>{shown.slice(page * pageSize, (page + 1) * pageSize).map(row => <tr key={row.name}>
          <th scope="row">{row.name}</th><td><EntryInfo entries={row.left}/></td><td><EntryInfo entries={row.right}/></td><td>{labels[row.status]}</td>
        </tr>)}</tbody>
      </table> : <p role="status">{filter === "differences" ? "No differences in the compared entries." : "No names in this group."}</p>}
    </div>
    <div className="folder-compare-footer">
      <span role="status">{shown.length ? `${page * pageSize + 1}–${Math.min(shown.length, (page + 1) * pageSize)} of ${shown.length} names` : "0 names"}</span>
      {last > 0 && <div className="folder-compare-paging">
        <button type="button" disabled={page === 0} onClick={() => setPage(value => value - 1)}>Previous</button>
        <button type="button" disabled={page >= last} onClick={() => setPage(value => value + 1)}>Next</button>
      </div>}
    </div>
  </dialog>;
}

function EntryInfo({ entries }: { entries: readonly Entry[] }) {
  if (!entries.length) return <span aria-label="Not listed">—</span>;
  if (entries.length > 1) return <span>{entries.length} entries</span>;
  const [entry] = entries;
  if (entry.kind !== "file") return <span>{entry.kind === "folder" ? "Folder" : "Link"}</span>;
  const time = entry.modified !== null && Math.abs(entry.modified) <= 8.64e12
    ? dates.format(new Date(entry.modified * 1000)) : null;
  return <><span>{entry.size === null ? "Unknown size" : `${entry.size.toLocaleString()} B`}</span>{time && <small>{time}</small>}</>;
}
