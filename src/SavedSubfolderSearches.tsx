import { useEffect, useId, useRef, useState } from "react";
import { displayPath } from "./displayPath";
import { SearchDisclosure } from "./SearchFiltersPanel";
import { StyledSelect } from "./StyledSelect";
import {
  maxSavedSearchName, readSavedSubfolderSearches, removeSubfolderSearch, savedSearchId, storeSubfolderSearch,
  type SavedSubfolderSearch, type SearchCriteria,
} from "./savedSubfolderSearchStore";

export function SavedSubfolderSearches({ folderPath, submitted, disabled, onLoad }: {
  folderPath: string;
  submitted: SearchCriteria | null;
  disabled: boolean;
  onLoad: (search: SavedSubfolderSearch) => void;
}) {
  const [expanded, setExpanded] = useState(false);
  const [items, setItems] = useState(readSavedSubfolderSearches);
  const [selectedId, setSelectedId] = useState("");
  const [removingId, setRemovingId] = useState("");
  const [saveRequest, setSaveRequest] = useState<SearchCriteria | null>(null);
  const [name, setName] = useState("");
  const [message, setMessage] = useState("");
  const [error, setError] = useState("");
  const pathHint = useId();
  const searchesPanel = useId();
  const nameInput = useRef<HTMLInputElement>(null);
  const saveButton = useRef<HTMLButtonElement>(null);
  const removeButton = useRef<HTMLButtonElement>(null);
  const confirmButton = useRef<HTMLButtonElement>(null);
  const picker = useRef<HTMLButtonElement>(null);
  const selected = items.find(item => savedSearchId(item) === selectedId);
  const sameFolder = selected?.rootPath === folderPath;
  const naming = Boolean(submitted && saveRequest === submitted);
  const confirmingRemoval = Boolean(selected && removingId === selectedId);

  useEffect(() => {
    if (disabled) {
      setMessage("");
      setError("");
      setRemovingId("");
    }
  }, [disabled]);

  function endNaming() {
    setSaveRequest(null);
    requestAnimationFrame(() => saveButton.current?.focus({ preventScroll: true }));
  }

  function load() {
    if (disabled || !selected || !sameFolder) return;
    setError("");
    setRemovingId("");
    setMessage(`Loaded “${selected.name}”. Select Search to run it.`);
    onLoad(selected);
  }

  function save() {
    if (disabled || !submitted || submitted !== saveRequest || submitted.rootPath !== folderPath) return;
    setError("");
    setMessage("");
    try {
      setItems(storeSubfolderSearch(submitted, name));
      endNaming();
      setMessage(`Saved “${name.trim()}”.`);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "Couldn’t save this search.");
    }
  }

  function remove() {
    if (disabled || !selected || !selectedId || !confirmingRemoval) return;
    setError("");
    setMessage("");
    try {
      setItems(removeSubfolderSearch(selectedId));
      setRemovingId("");
      setSelectedId("");
      setMessage(`Removed “${selected.name}”.`);
      picker.current?.focus({ preventScroll: true });
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "Couldn’t remove this saved search.");
    }
  }

  return <section className="folder-search-saved" aria-label="Saved subfolder searches">
    <SearchDisclosure label="Saved searches" count={items.length} panel={searchesPanel} expanded={expanded}
      onToggle={() => setExpanded(value => !value)} icon={<path d="M5 3.5h10v13l-5-3-5 3z"/>}/>
    <div id={searchesPanel} className="search-disclosure-content" hidden={!expanded}>
      {items.length === 0 ? <p>No saved searches.</p> : <>
        <div className="folder-search-saved-picker">
          <StyledSelect buttonRef={picker} className="folder-search-saved-select" value={selectedId} disabled={disabled}
            label="Choose a saved search" describedBy={selected ? pathHint : undefined}
            onChange={value => { setSelectedId(value); setRemovingId(""); setError(""); setMessage(""); }}
            options={[{ value: "", label: "Choose a search" }, ...items.map(item => ({
              value: savedSearchId(item), label: item.name + " · " + displayPath(item.rootPath),
            }))]}/>
          <button type="button" className="folder-search-reset" disabled={disabled || !selected || !sameFolder} onClick={load}>Load</button>
          <button type="button" ref={removeButton} className="folder-search-reset" disabled={disabled || !selected || confirmingRemoval}
            onClick={() => {
              setRemovingId(selectedId); setMessage(""); setError("");
              requestAnimationFrame(() => confirmButton.current?.focus({ preventScroll: true }));
            }}>Remove</button>
        </div>
        {selected && <p id={pathHint} title={displayPath(selected.rootPath)}>
          {sameFolder ? displayPath(selected.rootPath) : `Open ${displayPath(selected.rootPath)} to run this search.`}
        </p>}
        {confirmingRemoval && <div className="folder-search-saved-confirm">
          <span>Remove “{selected?.name}”?</span>
          <button type="button" ref={confirmButton} className="folder-search-reset" disabled={disabled} onClick={remove}>Remove search</button>
          <button type="button" className="folder-search-reset" disabled={disabled} onClick={() => {
            setRemovingId("");
            requestAnimationFrame(() => removeButton.current?.focus({ preventScroll: true }));
          }}>Cancel</button>
        </div>}
      </>}
    </div>
    {submitted && !naming && <button type="button" ref={saveButton} className="folder-search-reset" disabled={disabled} onClick={() => {
        setSaveRequest(submitted);
        setName("");
        setError("");
        setMessage("");
        requestAnimationFrame(() => nameInput.current?.focus({ preventScroll: true }));
      }}>Save search</button>}
    {naming && <form className="folder-search-save-form" onSubmit={event => { event.preventDefault(); save(); }}>
      <label><span className="sr-only">Name for this search</span>
        <input ref={nameInput} value={name} placeholder="Search name" maxLength={maxSavedSearchName} disabled={disabled}
          autoComplete="off" onChange={event => setName(event.currentTarget.value)}/>
      </label>
      <button type="submit" className="folder-search-reset" disabled={disabled || !name.trim()}>Save</button>
      <button type="button" className="folder-search-reset" disabled={disabled} onClick={() => { endNaming(); setError(""); }}>Cancel</button>
    </form>}
    {message && <p role="status">{message}</p>}
    {error && <p role="alert">{error}</p>}
  </section>;
}
