import { PopupBackdrop } from "./PopupBackdrop";
import { displayPath } from "./displayPath";
import { TransferProgress } from "./TransferProgress";
import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

type FolderSummary = { path: string; name: string };
export type PaneOffer = { source: string; destination: string; moving: boolean };
type Offer = { ticket: string; names: string[]; over_limit: boolean; clipboard_destination?: string | null; clipboard_move?: boolean; pane?: PaneOffer | null };
type Review = Offer & { destination: FolderSummary };
type ConflictChoice = "skip" | "keepBoth";
type ItemProgress = { ticket: string; name: string; index: number; total: number };
type Result = {
  name: string; ok: boolean; message: string; skipped?: boolean;
  source_path?: string | null; destination_path?: string | null; is_directory?: boolean | null;
};
type Props = {
  folder: FolderSummary | null;
  resolvePaneOffer: (offer: PaneOffer) => { destination: FolderSummary; opener: HTMLElement | null } | null;
  blocked: boolean;
  blockDesktopDrop: boolean;
  outboundActive: () => boolean;
  paneGestureActive: () => boolean;
  onOpenChange: (open: boolean) => void;
  onTransferred: (path: string, results: Result[], source?: string) => void;
  onTransferResult?: (kind: "move" | "copy", path: string, rows: Result[], failure?: string) => void;
};

export function ExternalDropDialog(props: Props) {
  const [review, setReview] = useState<Review | null>(null);
  const [results, setResults] = useState<Result[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [transferring, setTransferring] = useState(false);
  const [progress, setProgress] = useState<ItemProgress | null>(null);
  const [prepared, setPrepared] = useState(false);
  const [conflict, setConflict] = useState<ConflictChoice>("skip");
  const activeTicket = useRef<string | null>(null);
  const openTicket = useRef<string | null>(null);
  const dialog = useRef<HTMLElement>(null);
  const first = useRef<HTMLButtonElement>(null);
  const opener = useRef<HTMLElement | null>(null);
  const latest = useRef(props);
  const busy = useRef(false);
  latest.current = props;

  useEffect(() => {
    let active = true;
    const subscription = listen<Offer>("wanderer:external-drop", event => {
      if (!active) return;
      const { ticket, over_limit } = event.payload;
      if (openTicket.current === ticket) return;
      if (openTicket.current || busy.current) {
        void invoke("discard_external_drop", { ticket }).catch(() => {});
        return;
      }
      const { folder, resolvePaneOffer, blocked, blockDesktopDrop, outboundActive, onOpenChange } = latest.current;
      const pane = event.payload.pane;
      const route = pane ? resolvePaneOffer(pane) : null;
      const destination = pane ? route?.destination : folder;
      if (!destination || blocked || outboundActive() || latest.current.paneGestureActive() ||
          (blockDesktopDrop && !pane && !event.payload.clipboard_destination) ||
          (event.payload.clipboard_destination && event.payload.clipboard_destination !== destination.path)) {
        void invoke("discard_external_drop", { ticket: event.payload.ticket }).catch(() => {});
        return;
      }
      if (!dialog.current) opener.current = route?.opener ?? (document.activeElement instanceof HTMLElement ? document.activeElement : null);
      openTicket.current = ticket;
      activeTicket.current = ticket;
      setResults(null);
      setError(null);
      setPrepared(false);
      setConflict("skip");
      setReview({ ...event.payload, destination });
      onOpenChange(true);
      if (!over_limit) {
        void invoke("prepare_external_drop", { ticket, destination: destination.path })
          .then(() => { if (active && activeTicket.current === ticket) setPrepared(true); })
          .catch(failure => { if (active && activeTicket.current === ticket) setError(String(failure)); });
      }
    });
    void subscription.catch(() => {});
    return () => { active = false; void subscription.then(unlisten => unlisten(), () => {}); };
  }, []);

  useEffect(() => {
    const ticket = review?.ticket;
    if (!ticket) return;
    first.current?.focus();
    const expiry = window.setTimeout(() => {
      if (busy.current || activeTicket.current !== ticket) return;
      activeTicket.current = null;
      void invoke("discard_external_drop", { ticket }).catch(() => {});
      setPrepared(false);
      setError("This review expired. Start again.");
    }, 5 * 60 * 1000);
    return () => window.clearTimeout(expiry);
  }, [review?.ticket]);

  useEffect(() => {
    if (transferring) dialog.current?.focus();
    else if (results || error) first.current?.focus();
  }, [transferring, results, error]);

  if (!review) return null;
  const moving = review.pane?.moving ?? (review.clipboard_move === true);
  const destinationChanged = (review.pane
    ? props.resolvePaneOffer(review.pane)?.destination.path
    : props.folder?.path) !== review.destination.path;
  const close = () => {
    if (busy.current) return;
    void invoke("discard_external_drop", { ticket: review.ticket }).catch(() => {});
    activeTicket.current = null;
    openTicket.current = null;
    setReview(null);
    props.onOpenChange(false);
    const restore = opener.current;
    opener.current = null;
    requestAnimationFrame(() => {
      if (restore?.isConnected && !restore.matches(":disabled")) {
        restore.focus({ preventScroll: true });
      } else if (review.pane) {
        const pane = restore?.closest(".normal-file-view, .side-folder-pane, .tree-island");
        (pane?.querySelector<HTMLElement>('.file-canvas, .side-folder-list, .folder-tree [role="treeitem"][tabindex="0"]') ??
          document.querySelector<HTMLElement>(".normal-file-view .file-canvas"))?.focus({ preventScroll: true });
      }
    });
  };

  const transfer = async () => {
    if (busy.current || !prepared || review.over_limit || destinationChanged || results || error) return;
    busy.current = true;
    setTransferring(true);
    setProgress(null);
    let unlisten: (() => void) | undefined;
    let started = false;
    try {
      unlisten = await listen<ItemProgress>("wanderer:clipboard-transfer-progress", ({ payload }) => {
        if (busy.current && payload.ticket === review.ticket) setProgress(payload);
      }).catch(() => undefined);
      const current = latest.current;
      if (current.blocked || current.paneGestureActive() || (review.pane
        ? !current.resolvePaneOffer(review.pane)
        : current.folder?.path !== review.destination.path)) {
        setError(review.pane ? "A pane changed. Start the transfer again." : "The destination changed. Start again.");
        return;
      }
      started = true;
      const outcome = await invoke<Result[]>("copy_external_drop", { ticket: review.ticket, conflict });
      setResults(outcome);
      activeTicket.current = null;
      latest.current.onTransferred(review.destination.path, outcome, review.pane?.source);
      latest.current.onTransferResult?.(moving ? "move" : "copy", review.destination.path, outcome);
    } catch (failure) {
      setError(String(failure));
      if (started) latest.current.onTransferResult?.(moving ? "move" : "copy", review.destination.path, [], String(failure));
      if (review.pane) latest.current.onTransferred(review.destination.path, [], review.pane.source);
    } finally {
      unlisten?.();
      busy.current = false;
      setTransferring(false);
    }
  };
  const finished = Boolean(results || error);

  return <PopupBackdrop className="action-backdrop" panel={dialog} dismiss={close}>
    <section className="action-dialog" ref={dialog} tabIndex={-1} role="dialog" aria-modal="true"
      aria-labelledby="external-drop-title" aria-describedby="external-drop-destination" aria-busy={transferring}
      onKeyDown={event => {
        if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); close(); }
        if (event.key !== "Tab") return;
        const controls = Array.from(dialog.current?.querySelectorAll<HTMLElement>("button:enabled, select:enabled") ?? []);
        if (!controls.length) { event.preventDefault(); return; }
        const firstControl = controls[0];
        const lastControl = controls[controls.length - 1];
        const target = document.activeElement;
        if (event.shiftKey && (target === firstControl || target === dialog.current)) {
          event.preventDefault(); lastControl.focus();
        } else if (!event.shiftKey && target === lastControl) {
          event.preventDefault(); firstControl.focus();
        }
      }}>
      <div className="action-heading"><h2 id="external-drop-title">{review.pane ? moving ? "Move to other pane" : "Copy to other pane" : moving ? "Move cut items" : review.clipboard_destination ? "Paste files and folders" : "Copy dropped items"}</h2></div>
      <div className="action-destination-summary" id="external-drop-destination">
        <strong>{review.destination.name}</strong>
        <span title={displayPath(review.destination.path)}>{displayPath(review.destination.path)}</span>
      </div>
      {review.pane && <p className="action-description">From {displayPath(review.pane.source)}</p>}
      {review.over_limit && <p className="action-error" role="alert">Choose up to 32 files or folders for one copy.</p>}
      {destinationChanged && !finished && <p className="action-error" role="alert">{review.pane ? "A pane changed. Start the transfer again." : "The destination changed. Open the folder and start again."}</p>}
      {!review.over_limit && !finished && <ul className="action-results external-drop-list" aria-label={moving ? "Items to move" : "Items to copy"}>
        {review.names.map((name, index) => <li key={index}><strong>{name}</strong></li>)}
      </ul>}
      {!review.over_limit && !finished && <label className="transfer-conflict">
        <span>When a name is taken</span>
        <select className="action-input" value={conflict} disabled={transferring || destinationChanged}
          onChange={event => setConflict(event.currentTarget.value === "keepBoth" ? "keepBoth" : "skip")}>
          <option value="skip">Skip</option>
          <option value="keepBoth">Keep both</option>
        </select>
      </label>}
      {!prepared && !review.over_limit && !finished && <p className="action-description" role="status">Checking items…</p>}
      {transferring && <TransferProgress stage={moving ? "Moving" : "Copying"}
        item={progress?.name ?? review.names[0] ?? review.destination.name}
        index={progress?.index ?? 1} total={progress?.total ?? review.names.length}/>}
      {error && <p className="action-error" role="alert">{error}</p>}
      {results && <ul className="action-results external-drop-list" aria-live="polite" aria-label={moving ? "Move results" : "Copy results"}>
        {results.map((result, index) => <li key={index} className={result.skipped ? "skipped" : result.ok ? "ok" : "failed"}>
          <strong>{result.name}</strong><span>{result.message}</span>
        </li>)}
      </ul>}
      <div className="action-footer">
        <button type="button" ref={first} className="action-cancel" disabled={transferring} onClick={close}>{finished || review.over_limit ? "Done" : "Cancel"}</button>
        {!finished && !review.over_limit && <button type="button" className="action-submit" disabled={transferring || !prepared || destinationChanged} onClick={() => void transfer()}>{moving ? "Move here" : "Copy here"}</button>}
      </div>
    </section>
  </PopupBackdrop>;
}
