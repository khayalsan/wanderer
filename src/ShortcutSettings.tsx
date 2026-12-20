import { useId, useLayoutEffect, useRef, useState } from "react";
import { defaultShortcut, effectiveShortcuts, shortcutActions, shortcutError, shortcutFromEvent, shortcutLabel,
  type ShortcutId, type ShortcutOverrides } from "./shortcuts";
import "./ShortcutSettings.css";

type Props = {
  overrides: ShortcutOverrides;
  mac: boolean;
  available: Partial<Record<ShortcutId, boolean>>;
  systemSearchLabel: string;
  onChange: (overrides: ShortcutOverrides) => boolean;
};
type Recorder = { id: ShortcutId; chord: string | null; error: string | null };
const groups = [...new Set(shortcutActions.map(item => item.group))];

export function ShortcutSettings({ overrides, mac, available, systemSearchLabel, onChange }: Props) {
  const [expanded, setExpanded] = useState(false);
  const [recording, setRecording] = useState<Recorder | null>(null);
  const [notice, setNotice] = useState("");
  const section = useId();
  const editButtons = useRef(new Map<ShortcutId, HTMLButtonElement>());
  const recorder = useRef<HTMLInputElement>(null);
  const primary = mac ? "Command" : "Ctrl";
  const recordingId = recording?.id;
  useLayoutEffect(() => {
    if (recordingId) recorder.current?.focus({ preventScroll: true });
  }, [recordingId]);

  function restore(id: ShortcutId) {
    setRecording(null);
    requestAnimationFrame(() => editButtons.current.get(id)?.focus({ preventScroll: true }));
  }
  function commit(id: ShortcutId, chord: string | null) {
    if (chord && shortcutError(id, chord, overrides, mac)) return;
    const next = { ...overrides };
    if (chord === defaultShortcut(id, mac)) delete next[id];
    else next[id] = chord;
    const saved = onChange(next);
    setNotice(saved ? chord ? `Shortcut set to ${shortcutLabel(chord)}.` : "Shortcut cleared."
      : "Changed for this session only. Could not save shortcuts.");
    restore(id);
  }

  const fixed = [
    { keys: `${primary}+X · ${primary}+C · ${primary}+V · ${primary}+A`, label: "Cut, copy, paste, select all", reason: "Standard clipboard and selection keys." },
    { keys: "Enter · Space · F2 · Delete", label: "Open, Quick Preview, rename, delete", reason: "Only in the file view, where selection and confirmation apply." },
    { keys: `Arrows · Home · End · Backspace · ${primary}+Space`, label: "File-view navigation and selection", reason: "Handled by the file list. Typing a name jumps to that item." },
    { keys: `F5 · ${primary}+R`, label: "Refresh the other folder", reason: "Only inside the split folder pane." },
    { keys: `${primary}+Shift+← / → · Enter + ↑ / ↓`, label: "Reorder tabs and sidebar items", reason: "Used by the focused tab or sidebar reorder handle." },
    { keys: "Shift+F10 · Menu", label: "Open context menu", reason: "The focused control owns its menu." },
    { keys: "Escape · Tab · Arrows", label: "Dismiss, focus, and move through menus", reason: "Standard keyboard navigation in menus and dialogs." },
    { keys: "← / → · + / − / 0", label: "Step through previews and zoom an image", reason: "Only inside Quick Preview." },
    { keys: "Ctrl+scroll", label: "Zoom files in a folder pane", reason: "Only the pane under the pointer changes." },
    { keys: `${primary}+S`, label: "Save in the text editor", reason: "Handled by the editor, including unsaved-change checks." },
    { keys: "Ctrl+C · Ctrl+Shift+C", label: "Copy terminal selection or interrupt", reason: "The terminal decides based on its selection." },
  ];

  return <section className="settings-group shortcuts-settings" aria-labelledby={`${section}-title`} onKeyDown={event => {
    if (recording && event.key === "Escape") { event.preventDefault(); event.stopPropagation(); restore(recording.id); }
  }}>
    <h3 className="settings-section-label" id={`${section}-title`}>Shortcuts</h3>
    <div className="settings-group-card">
      <button type="button" className="shortcut-section-toggle" aria-expanded={expanded} aria-controls={expanded ? `${section}-body` : undefined}
        onClick={() => { setExpanded(current => !current); setRecording(null); }}>
        <span>Keyboard shortcuts</span><svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor"
          strokeWidth="1.8" aria-hidden="true"><path d="m6 9 6 6 6-6"/></svg>
      </button>
      {expanded && <div className="shortcut-section-body" id={`${section}-body`}>
        <div className="shortcut-section-tools">
          <button type="button" className="shortcut-button" disabled={!Object.keys(overrides).length} onClick={() => {
            const saved = onChange({});
            setRecording(null);
            setNotice(saved ? "Default shortcuts restored." : "Defaults restored for this session only. Could not save shortcuts.");
          }}>Reset all</button>
          <span role="status">{notice}</span>
        </div>
        {groups.map(group => <section key={group} className="shortcut-group" aria-label={group}>
          <h4>{group}</h4>
          {shortcutActions.filter(item => item.group === group).map(({ id, label: defaultLabel }) => {
            const label = id === "systemSearch" ? systemSearchLabel : defaultLabel;
            const [chord, ...aliases] = effectiveShortcuts(id, overrides, mac);
            const unavailable = available[id] === false;
            const editing = recording?.id === id ? recording : null;
            return <div className="shortcut-entry" key={id}>
              <div className="shortcut-row">
                <div><span>{label}</span>{unavailable ? <small>Unavailable in this build</small>
                  : aliases.length > 0 && <small>Also {aliases.map(shortcutLabel).join(", ")}</small>}</div>
                <button type="button" className="shortcut-button shortcut-key" disabled={unavailable || Boolean(recording)}
                  title={`Edit shortcut for ${label}`}
                  aria-label={`Edit shortcut for ${label}: ${chord ? shortcutLabel(chord) : "not assigned"}`}
                  ref={button => { if (button) editButtons.current.set(id, button); else editButtons.current.delete(id); }}
                  onClick={() => {
                    setNotice("");
                    setRecording({ id, chord: null, error: null });
                  }}>{chord ? <kbd>{shortcutLabel(chord)}</kbd> : "Not assigned"}</button>
              </div>
              {editing && <div className="shortcut-recorder">
                <input ref={recorder} value={editing.chord ? shortcutLabel(editing.chord) : ""} readOnly
                  aria-label={`Record shortcut for ${label}`} placeholder="Press a shortcut"
                  aria-describedby={`${section}-recorder-help`}
                  onKeyDown={event => {
                    if (event.key === "Tab" && !event.ctrlKey && !event.metaKey && !event.altKey) return;
                    event.preventDefault(); event.stopPropagation();
                    if (event.key === "Escape") { restore(id); return; }
                    if (event.repeat || ["Control", "Alt", "Shift", "Meta"].includes(event.key)) return;
                    const candidate = shortcutFromEvent(event.nativeEvent);
                    if (candidate) setRecording({ id, chord: candidate, error: shortcutError(id, candidate, overrides, mac) });
                    else setRecording({ id, chord: null, error: "That key cannot be used for a shortcut." });
                  }}/>
                <button type="button" className="shortcut-button" disabled={!editing.chord || Boolean(editing.error)}
                  onClick={() => { if (editing.chord) commit(id, editing.chord); }}>Save</button>
                <button type="button" className="shortcut-button" disabled={!chord} onClick={() => commit(id, null)}>Clear</button>
                <button type="button" className="shortcut-button" onClick={() => restore(id)}>Cancel</button>
                <p id={`${section}-recorder-help`} role={editing.error ? "alert" : undefined}>{editing.error ?? "Press a combination, then Save. Escape cancels."}</p>
              </div>}
            </div>;
          })}
        </section>)}
        <details className="shortcut-fixed">
          <summary>Fixed shortcuts</summary>
          <div>{fixed.map(({ keys, label, reason }) => <div className="shortcut-row" key={label}>
            <div><span>{label}</span><small>{reason}</small></div><kbd>{keys}</kbd>
          </div>)}</div>
        </details>
      </div>}
    </div>
  </section>;
}
