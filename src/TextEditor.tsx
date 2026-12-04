import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { demoPreview, type PreviewResult } from "./preview";
import type { Entry } from "./demo";

const maxDraftCharacters = 65536;

/** Bounded in-session text editing. No file write command is exposed. */
export function TextEditor({ item, native, sessionDraft, onKeepDraft, onDiscard, onClose }: { item: Entry; native: boolean; sessionDraft: string | null; onKeepDraft: (value: string) => void; onDiscard: () => void; onClose: () => void }) {
  const [original, setOriginal] = useState<string | null>(null);
  const [draft, setDraft] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [discard, setDiscard] = useState(false);
  const dialog = useRef<HTMLElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  const closeButton = useRef<HTMLButtonElement>(null);
  const dirty = original !== null && draft !== original;
  useEffect(() => { requestAnimationFrame(() => closeButton.current?.focus()); }, []);
  useEffect(() => {
    let active = true;
    const read = native ? invoke<PreviewResult>("preview_file", { path: item.path }) : Promise.resolve(demoPreview(item));
    void read.then(result => {
      if (!active) return;
      if (result.status !== "text" || result.text === null) { setError(result.status === "truncated" ? "This file exceeds the 64 KB editing limit." : "This file is not supported as plain text."); return; }
      setOriginal(result.text); setDraft(sessionDraft ?? result.text);
      requestAnimationFrame(() => { if (document.activeElement === closeButton.current) input.current?.focus(); });
    }).catch(cause => { if (active) setError(String(cause)); });
    return () => { active = false; };
  }, [item.path, native, sessionDraft]);
  const requestClose = () => { if (dirty) setDiscard(true); else onClose(); };
  return <div className="editor-backdrop" onMouseDown={event => { if (event.target === event.currentTarget) requestClose(); }}>
    <section className="editor-dialog" ref={dialog} role="dialog" aria-modal="true" aria-labelledby="editor-title" aria-describedby="editor-status" onKeyDown={event => {
      if (event.key === "Escape") { event.preventDefault(); event.stopPropagation(); if (discard) setDiscard(false); else requestClose(); }
      if (event.key !== "Tab") return;
      const focusable = Array.from(dialog.current?.querySelectorAll<HTMLElement>("button:not(:disabled), textarea:not(:disabled)") || []);
      if (event.shiftKey && document.activeElement === focusable[0]) { event.preventDefault(); focusable[focusable.length - 1]?.focus(); }
      else if (!event.shiftKey && document.activeElement === focusable[focusable.length - 1]) { event.preventDefault(); focusable[0]?.focus(); }
    }}>
      <header className="editor-header"><div><span>IN-SESSION DRAFT</span><h2 id="editor-title">{item.name}</h2></div><button type="button" ref={closeButton} aria-label="Close editor" onClick={requestClose}>Close</button></header>
      <p id="editor-status" className="editor-status">{error || (original === null ? "Reading a bounded plain-text file…" : dirty ? "Changes are in memory only · original unchanged" : sessionDraft !== null ? "Restored this in-session draft · original unchanged" : "In-session draft · original unchanged")}</p>
      {original !== null && <textarea ref={input} aria-label={`Edit ${item.name}`} spellCheck={false} value={draft} onChange={event => setDraft(event.target.value.slice(0, maxDraftCharacters))} />}
      {discard ? <div className="editor-actions"><span>Keep this draft in session or discard it?</span><button type="button" onClick={() => { setDiscard(false); input.current?.focus(); }}>Keep editing</button><button type="button" onClick={() => { onKeepDraft(draft); onClose(); }}>Keep draft</button><button type="button" onClick={() => { onDiscard(); onClose(); }}>Discard edits</button></div> : <div className="editor-actions"><span>Drafts are never saved to a file and disappear when Wanderer closes.</span><button type="button" onClick={requestClose}>Close</button></div>}
    </section>
  </div>;
}
