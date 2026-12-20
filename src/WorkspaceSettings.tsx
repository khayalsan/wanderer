import { useRef, useState } from "react";
import { displayPath } from "./displayPath";
import {
  maxWorkspaceNameLength, readNamedWorkspaces, saveNamedWorkspaces, workspaceName,
  type NamedWorkspace, type WorkspaceFolder,
} from "./namedWorkspaces";
import "./WorkspaceSettings.css";

type Props = {
  native: boolean;
  tabs: (WorkspaceFolder & { id: number })[];
  other: WorkspaceFolder | null;
  layout: Pick<NamedWorkspace, "dock" | "folderSplit">;
  disabled: boolean;
  onOpen: (workspace: NamedWorkspace, useLayout: boolean) => string;
};

const tabKey = (tab: Props["tabs"][number]) => JSON.stringify([tab.id, tab.path]);

export function WorkspaceSettings({ native, tabs, other, layout, disabled, onOpen }: Props) {
  const [saved, setSaved] = useState(() => readNamedWorkspaces(native));
  const [editing, setEditing] = useState(false);
  const [name, setName] = useState("");
  const [chosen, setChosen] = useState(new Set<string>());
  const [otherPath, setOtherPath] = useState<string | null>(null);
  const [useLayout, setUseLayout] = useState(false);
  const [confirmRemove, setConfirmRemove] = useState<string | null>(null);
  const [status, setStatus] = useState("");
  const [error, setError] = useState("");
  const nameRef = useRef<HTMLInputElement>(null);
  const saveButton = useRef<HTMLButtonElement>(null);
  const confirmButton = useRef<HTMLButtonElement>(null);
  const removeButtons = useRef(new Map<string, HTMLButtonElement>());

  const selectedTabs = tabs.filter(tab => chosen.has(tabKey(tab)));
  const selectedOther = other?.path === otherPath ? other : null;
  const canSave = !disabled && Boolean(tabs.length || other);

  function createWorkspace() {
    setName("");
    setChosen(new Set(tabs.map(tabKey)));
    setOtherPath(other?.path ?? null);
    setEditing(true);
    setStatus("");
    setError("");
    requestAnimationFrame(() => nameRef.current?.focus());
  }

  function closeForm() {
    setEditing(false);
    setError("");
    requestAnimationFrame(() => saveButton.current?.focus());
  }

  function save() {
    if (!canSave || (!selectedTabs.length && !selectedOther)) return;
    const title = workspaceName(name);
    if (!title) {
      setError("Enter a workspace name.");
      nameRef.current?.focus();
      return;
    }
    const current = readNamedWorkspaces(native);
    if (current.some(workspace => workspace.name.toLowerCase() === title.toLowerCase())) {
      setError("A workspace already has that name.");
      nameRef.current?.focus();
      return;
    }
    const workspace: NamedWorkspace = {
      id: Array.from(crypto.getRandomValues(new Uint8Array(16)), byte => byte.toString(16).padStart(2, "0")).join(""),
      name: title, tabs: selectedTabs.map(({ path, label }) => ({ path, label })), other: selectedOther, ...layout,
    };
    const next = [...current, workspace];
    if (!saveNamedWorkspaces(native, next)) {
      setError("Workspace couldn’t be saved on this device.");
      return;
    }
    setSaved(next);
    closeForm();
    setStatus(`Saved “${title}”.`);
  }

  function remove(workspace: NamedWorkspace) {
    const next = readNamedWorkspaces(native).filter(entry => entry.id !== workspace.id);
    if (!saveNamedWorkspaces(native, next)) {
      setError("Workspace couldn’t be removed.");
      return;
    }
    setSaved(next);
    setConfirmRemove(null);
    setError("");
    setStatus(`Removed “${workspace.name}”.`);
    requestAnimationFrame(() => saveButton.current?.focus());
  }

  return <section className="named-workspaces" aria-labelledby="named-workspaces-title">
    <div className="named-workspaces-header">
      <h4 id="named-workspaces-title">Named workspaces</h4>
      {!editing && <button ref={saveButton} type="button" disabled={!canSave} onClick={createWorkspace}>Save workspace</button>}
    </div>

    {editing && <form className="named-workspaces-form" onSubmit={event => { event.preventDefault(); save(); }}>
      <label className="named-workspace-name">Name
        <input ref={nameRef} value={name} maxLength={maxWorkspaceNameLength} required
          onChange={event => { setName(event.currentTarget.value); setError(""); }}/>
      </label>
      <fieldset>
        <legend>Folders to save</legend>
        {tabs.map(tab => {
          const key = tabKey(tab);
          return <label className="named-workspace-choice" key={key}>
            <input type="checkbox" checked={chosen.has(key)} onChange={event => {
              const checked = event.currentTarget.checked;
              setChosen(current => {
                const next = new Set(current);
                if (checked) next.add(key); else next.delete(key);
                return next;
              });
            }}/>
            <span><strong>{tab.label}</strong><small title={displayPath(tab.path)}>{displayPath(tab.path)}</small></span>
          </label>;
        })}
        {other && <label className="named-workspace-choice">
          <input type="checkbox" checked={Boolean(selectedOther)}
            onChange={event => setOtherPath(event.target.checked ? other.path : null)}/>
          <span><strong>Other pane: {other.label}</strong><small title={displayPath(other.path)}>{displayPath(other.path)}</small></span>
        </label>}
      </fieldset>
      <div className="named-workspace-actions">
        <button type="button" onClick={closeForm}>Cancel</button>
        <button type="submit" disabled={!canSave || (!selectedTabs.length && !selectedOther)}>Save</button>
      </div>
    </form>}

    {saved.length > 0 && <>
      <label className="named-workspace-choice named-workspace-layout">
        <input type="checkbox" checked={useLayout} onChange={event => setUseLayout(event.target.checked)}/>
        Use saved dock layout when opening
      </label>
      <ul className="named-workspace-list">
        {saved.map(workspace => <li key={workspace.id}>
          <div className="named-workspace-row">
            <div><strong>{workspace.name}</strong>
              <small>{[workspace.tabs.length ? `${workspace.tabs.length} ${workspace.tabs.length === 1 ? "tab" : "tabs"}` : "", workspace.other ? "other pane" : ""].filter(Boolean).join(" · ")}</small>
            </div>
            <div className="named-workspace-actions">
              <button type="button" aria-label={`Open workspace ${workspace.name}`} disabled={disabled} onClick={() => {
                setError("");
                setStatus(onOpen(workspace, useLayout));
              }}>Open</button>
              <button ref={element => { if (element) removeButtons.current.set(workspace.id, element); else removeButtons.current.delete(workspace.id); }}
                type="button" aria-label={`Remove workspace ${workspace.name}`} aria-expanded={confirmRemove === workspace.id}
                onClick={() => {
                  setConfirmRemove(workspace.id); setError("");
                  requestAnimationFrame(() => confirmButton.current?.focus());
                }}>Remove</button>
            </div>
          </div>
          {confirmRemove === workspace.id && <div className="named-workspace-confirm">
            <span>Remove the saved workspace?</span>
            <div className="named-workspace-actions">
              <button ref={confirmButton} type="button" onClick={() => {
                setConfirmRemove(null); setError("");
                requestAnimationFrame(() => removeButtons.current.get(workspace.id)?.focus());
              }}>Cancel</button>
              <button type="button" onClick={() => remove(workspace)}>Remove workspace</button>
            </div>
          </div>}
        </li>)}
      </ul>
    </>}
    <p className="named-workspace-status" role="status">{status}</p>
    {error && <p className="named-workspace-status" role="alert">{error}</p>}
  </section>;
}
