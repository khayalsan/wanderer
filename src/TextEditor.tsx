import { PopupBackdrop } from "./PopupBackdrop";
import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { demoPreview, type PreviewResult } from "./preview";
import type { Entry } from "./demo";

const maxDraftCharacters = 65536;
export type KeptEditorDraft = { text: string; baseRevision: string | null };
type EditableSnapshot = { text: string; revision: string };
type SaveOutcome = { revision: string | null; recoveryCopy: string | null };

/** In-session plain text editing; Save As exclusively creates a new file. */
export function TextEditor({ item, native, saveAsAvailable, saveOriginalAvailable, sessionDraft, onKeepDraft, onDiscard, onSavedDraft, onClose }: { item: Entry; native: boolean; saveAsAvailable: boolean; saveOriginalAvailable: boolean; sessionDraft: KeptEditorDraft | null; onKeepDraft: (value: KeptEditorDraft) => void; onDiscard: () => void; onSavedDraft: (expected: KeptEditorDraft | null) => void; onClose: () => void }) {
  // The cache may change after Save As; it must not restart this editor session.
  const [keptDraft] = useState(sessionDraft);
  const [original, setOriginal] = useState<string | null>(null);
  const [revision, setRevision] = useState<string | null>(null);
  const [keptDraftConflict, setKeptDraftConflict] = useState(false);
  const draftBaseRevision = useRef<string | null>(null);
  const [saveNotice, setSaveNotice] = useState<string | null>(null);
  const [draft, setDraft] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [discard, setDiscard] = useState(false);
  const [saveAsOpen, setSaveAsOpen] = useState(false);
  const [saveName, setSaveName] = useState(() => `${item.name.replace(/\.[^.]+$/, "")}-copy.txt`);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [savedDraft, setSavedDraft] = useState<string | null>(null);
  const [savedPath, setSavedPath] = useState<string | null>(null);
  const dialog = useRef<HTMLElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  const closeButton = useRef<HTMLButtonElement>(null);
  const recoverableDraft = error !== null && original === null ? keptDraft : null;
  const dirty = original !== null && (draft !== original || keptDraftConflict) && draft !== savedDraft;
  useEffect(() => { requestAnimationFrame(() => closeButton.current?.focus()); }, []);
  useEffect(() => {
    let active = true;
    const sourceUnavailable = (message: string) => {
      if (!active) return;
      setOriginal(null);
      setRevision(null);
      setSaveAsOpen(false);
      setError(message);
    };
    const readPreview = () => native ? invoke<PreviewResult>("preview_file", { path: item.path }) : Promise.resolve(demoPreview(item));
    const read = async (): Promise<{ result: PreviewResult; revision: string | null }> => {
      if (native && saveOriginalAvailable) {
        try {
          const snapshot = await invoke<EditableSnapshot>("load_editor_snapshot", { path: item.path });
          return { result: { status: "text", text: snapshot.text }, revision: snapshot.revision };
        } catch { /* Save As can remain available when a file cannot be opened for Save. */ }
      }
      return { result: await readPreview(), revision: null };
    };
    void read().then(({ result, revision }) => {
      if (!active) return;
      if (result.status !== "text" || result.text === null) {
        sourceUnavailable(result.status === "truncated" ? "This file exceeds the 64 KB editing limit." : "This file is not supported as plain text.");
        return;
      }
      setError(null);
      // A kept draft must never acquire the revision of a newer disk snapshot.
      const conflict = keptDraft !== null && (revision === null || keptDraft.baseRevision !== revision);
      draftBaseRevision.current = keptDraft === null ? revision : keptDraft.baseRevision;
      setOriginal(result.text);
      setDraft(keptDraft?.text ?? result.text);
      setRevision(conflict ? null : revision);
      setKeptDraftConflict(saveOriginalAvailable && conflict);
      requestAnimationFrame(() => { if (document.activeElement === closeButton.current) input.current?.focus(); });
    }).catch(cause => sourceUnavailable(String(cause)));
    return () => { active = false; };
  }, [item.path, native, keptDraft, saveOriginalAvailable]);
  const requestClose = () => { if (saving) return; if (dirty) setDiscard(true); else onClose(); };
  const saveOriginal = async () => {
    if (!revision || original === null || draft === original || saving || discard || saveAsOpen) return;
    setSaving(true); setSaveError(null); setSaveNotice(null);
    try {
      const outcome = await invoke<SaveOutcome>("save_editor_original", { path: item.path, expectedRevision: revision, text: draft });
      onSavedDraft(keptDraft);
      draftBaseRevision.current = outcome.revision;
      setOriginal(draft); setRevision(outcome.revision); setSavedDraft(null); setSavedPath(null);
      if (outcome.recoveryCopy) setSaveNotice(`Saved. ${outcome.revision ? "" : "Reopen before editing again. "}Recovery copy: ${outcome.recoveryCopy}`);
      else setSaveNotice(outcome.revision ? "Saved" : "Saved. Reopen this file to edit again.");
    } catch (cause) { setSaveError(String(cause)); }
    finally { setSaving(false); }
  };
  const saveAs = async () => {
    if (!saveAsAvailable || original === null || saving) return;
    setSaving(true); setSaveError(null); setSaveNotice(null);
    try {
      const path = await invoke<string>("save_text_as", { path: item.path, newName: saveName, text: draft });
      onSavedDraft(keptDraft);
      setSavedPath(path); setSavedDraft(draft); setSaveAsOpen(false);
    } catch (cause) { setSaveError(String(cause)); }
    finally { setSaving(false); }
  };
  return <PopupBackdrop className="editor-backdrop" panel={dialog} dismiss={requestClose}>
    <section className="editor-dialog" ref={dialog} role="dialog" aria-modal="true" aria-labelledby="editor-title" aria-describedby="editor-status" onKeyDown={event => {
      if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); if (saving) return; if (saveAsOpen) setSaveAsOpen(false); else if (discard) setDiscard(false); else requestClose(); }
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "s") {
        event.preventDefault(); event.stopPropagation();
        if (!saveAsOpen && !discard && !saving) {
          if (revision) void saveOriginal();
          else if (saveAsAvailable && original !== null) { setSaveError(null); setSaveAsOpen(true); }
        }
        return;
      }
      if (event.key !== "Tab") return;
      const focusable = Array.from(dialog.current?.querySelectorAll<HTMLElement>("button:not(:disabled), input:not(:disabled), textarea:not(:disabled)") || []);
      if (event.shiftKey && document.activeElement === focusable[0]) { event.preventDefault(); focusable[focusable.length - 1]?.focus(); }
      else if (!event.shiftKey && document.activeElement === focusable[focusable.length - 1]) { event.preventDefault(); focusable[0]?.focus(); }
    }}>
      <header className="editor-header"><div><h2 id="editor-title">{item.name}</h2></div><button type="button" ref={closeButton} aria-label="Close editor" onClick={requestClose}>Close</button></header>
      <p id="editor-status" className="editor-status" role="status">{recoverableDraft !== null ? `${error} You can copy your kept draft below.` : error || (original === null ? "Opening file…" : dirty ? (keptDraftConflict ? (saveAsAvailable ? "Original changed or could not be verified. Use Save As." : "Original changed or could not be verified.") : "Unsaved changes") : saveNotice || (savedPath && draft === savedDraft ? `Created ${savedPath}` : ""))}</p>
      {recoverableDraft !== null && <textarea aria-label={`Kept draft for ${item.name}`} value={recoverableDraft.text} readOnly spellCheck={false} />}
      {original !== null && <textarea ref={input} aria-label={`Edit ${item.name}`} spellCheck={false} value={draft} readOnly={saving} onChange={event => { setDraft(event.target.value.slice(0, maxDraftCharacters)); setSaveNotice(null); }} />}
      {saveAsOpen && <form className="editor-save-as" onSubmit={event => { event.preventDefault(); void saveAs(); }}><label>New .txt file name<input value={saveName} onChange={event => { setSaveName(event.target.value); setSaveError(null); }} disabled={saving} autoFocus /></label><button type="submit" disabled={saving || !saveName.trim()}>{saving ? "Creating…" : "Create new file"}</button><button type="button" onClick={() => setSaveAsOpen(false)} disabled={saving}>Cancel</button>{saveError && <p role="alert">{saveError}</p>}</form>}
      {saveError && !saveAsOpen && <p className="editor-status" role="alert">{saveError}</p>}
      {discard ? <div className="editor-actions"><span>Keep this draft in session or discard it?</span><button type="button" onClick={() => { setDiscard(false); input.current?.focus(); }}>Keep editing</button><button type="button" onClick={() => { onKeepDraft({ text: draft, baseRevision: draftBaseRevision.current }); onClose(); }}>Keep draft</button><button type="button" onClick={() => { onDiscard(); onClose(); }}>Discard edits</button></div> : <div className="editor-actions">{revision && <button type="button" disabled={saving || saveAsOpen || draft === original} onClick={() => void saveOriginal()}>{saving && !saveAsOpen ? "Saving…" : "Save"}</button>}{saveAsAvailable && original !== null && <button type="button" disabled={saving || saveAsOpen} onClick={() => { setSaveError(null); setSaveAsOpen(true); }}>Save As…</button>}{!saveAsAvailable && !revision && <span>Drafts are kept until Wanderer closes.</span>}</div>}
    </section>
  </PopupBackdrop>;
}
