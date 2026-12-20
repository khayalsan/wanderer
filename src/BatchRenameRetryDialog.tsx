import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { displayPath } from "./displayPath";
import { useBackdropDismiss } from "./PopupBackdrop";
import type { BatchResult } from "./OrganizeDialog";
import "./OrganizeDialog.css";

export type RenameRetryReview =
  | { ok: true; review: { planId: string | null; rows: { sourcePath: string; destinationPath: string; issue: string | null }[] } }
  | { ok: false; error: string };

type Props = {
  review: Promise<RenameRetryReview>;
  apply: (planId: string) => Promise<BatchResult>;
  close: () => void;
};

export function BatchRenameRetryDialog({ review, apply, close }: Props) {
  const title = useId();
  const dialog = useRef<HTMLDialogElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const applying = useRef(false);
  const active = useRef(false);
  const [preview, setPreview] = useState<RenameRetryReview | null>(null);
  const [result, setResult] = useState<BatchResult | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const backdrop = useBackdropDismiss(dialog, () => { if (!applying.current) close(); });

  useLayoutEffect(() => {
    const element = dialog.current;
    if (!element) return;
    active.current = true;
    element.showModal();
    heading.current?.focus({ preventScroll: true });
    return () => { active.current = false; if (element.open) element.close(); };
  }, []);
  useEffect(() => {
    let mounted = true;
    // App starts the read once in the initiating click. Strict Mode may
    // attach a second subscriber, never a second native command.
    void review.then(value => { if (mounted) setPreview(value); });
    return () => { mounted = false; };
  }, [review]);
  useEffect(() => { if (result || failure) heading.current?.focus({ preventScroll: true }); }, [result, failure]);

  const data = preview?.ok ? preview.review : null;
  const count = data?.rows.filter(row => !row.issue).length ?? 0;
  async function execute() {
    if (!data?.planId || applying.current || result || failure) return;
    applying.current = true;
    setBusy(true);
    try {
      const next = await apply(data.planId);
      if (active.current) setResult(next);
    } catch (cause) {
      if (active.current) setFailure(String(cause instanceof Error ? cause.message : cause));
    } finally {
      applying.current = false;
      if (active.current) setBusy(false);
    }
  }

  return <dialog ref={dialog} className="organize-dialog" aria-labelledby={title} aria-busy={busy || !preview}
    {...backdrop} onCancel={event => { event.preventDefault(); if (!applying.current) close(); }}
    onKeyDown={event => event.stopPropagation()}>
    <header className="organize-heading"><h2 id={title} ref={heading} tabIndex={-1}>
      {result ? "Rename results" : "Review rename retry"}
    </h2></header>
    <div className="organize-content">
      {!preview && <p className="organize-status" role="status">Checking failed renames</p>}
      {preview?.ok === false && <p className="action-error" role="alert">{preview.error}</p>}
      {failure && <p className="action-error" role="alert">{failure} Check the folder before starting another operation.</p>}
      {data && !result && !failure && <>
        <p className="organize-status" role="status">{count ? count + (count === 1 ? " file can be retried." : " files can be retried.") : "No files can be retried."}</p>
        <ul className="organize-list">{data.rows.map(row => <li key={row.sourcePath}>
          <span>Current: {displayPath(row.sourcePath)}<br/>Proposed: {displayPath(row.destinationPath)}</span>
          <span className="organize-row-detail">{row.issue ?? "Ready"}</span>
        </li>)}</ul>
      </>}
      {result && <>
        <ul className="organize-list">{result.items.map(item => <li key={item.sourcePath}>
          <span>{displayPath(item.sourcePath)}{item.destinationPath && <><br/>{displayPath(item.destinationPath)}</>}</span>
          <span className="organize-row-detail">{item.status === "moved" ? "Renamed" : item.status === "unverified" ? "Could not verify" : item.status === "notAttempted" ? "Not attempted" : "Not renamed"}
            {item.message && <><br/>{item.message}</>}</span>
        </li>)}</ul>
        {result.warning && <p className="action-error" role="alert">{result.warning}</p>}
      </>}
    </div>
    <footer className="organize-footer">
      <button type="button" className="action-cancel" disabled={busy} onClick={close}>
        {result || failure || preview?.ok === false ? "Done" : "Cancel"}
      </button>
      {!result && !failure && data?.planId && <button type="button" className="action-submit" disabled={busy} onClick={() => void execute()}>
        {busy ? "Renaming…" : "Retry " + count + (count === 1 ? " file" : " files")}
      </button>}
    </footer>
  </dialog>;
}
