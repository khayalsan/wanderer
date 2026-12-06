import { useRef, useState } from "react";

export function SelectionTypes({ choices, selected, onChange }: {
  choices: string[]; selected: ReadonlySet<string>; onChange: (selected: Set<string>) => void;
}) {
  const [open, setOpen] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);

  return <div className="selection-types" onBlur={event => {
    if (!event.currentTarget.contains(event.relatedTarget)) setOpen(false);
  }} onKeyDown={event => {
    if (event.key === "Escape" && open) {
      event.stopPropagation();
      setOpen(false);
      trigger.current?.focus();
    }
  }}>
    <button ref={trigger} className="selection-types-trigger" type="button" aria-expanded={open}
      aria-controls={open ? "selection-types-panel" : undefined}
      aria-label={selected.size ? `Selection types, ${selected.size} active` : "Selection types"}
      onClick={() => setOpen(value => !value)}>Types{selected.size ? ` · ${selected.size}` : ""}</button>
    {open && <div id="selection-types-panel" className="selection-types-panel">
      <div className="selection-types-heading"><strong>Selection types</strong><button type="button" onClick={() => { onChange(new Set()); setOpen(false); trigger.current?.focus(); }} disabled={!selected.size}>Clear</button></div>
      <fieldset aria-label="File extensions" className="selection-types-options">
        {choices.length ? choices.map(ext => <label key={ext} title={ext}>
          <input type="checkbox" checked={selected.has(ext)} onChange={event => {
            const next = new Set(selected);
            if (event.target.checked) next.add(ext); else next.delete(ext);
            onChange(next);
          }}/><span>{ext}</span>
        </label>) : <p>No file extensions in this folder.</p>}
      </fieldset>
    </div>}
  </div>;
}
