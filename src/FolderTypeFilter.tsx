import { useEffect, useRef, useState } from "react";
import { foldersType } from "./folderViewFilter";

export function FolderTypeFilter({ choices, selected, onChange }: {
  choices: string[]; selected: ReadonlySet<string>; onChange: (selected: Set<string>) => void;
}) {
  const [open, setOpen] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const root = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const dismissOutside = (event: Event) => {
      if (event.target instanceof Node && !root.current?.contains(event.target)) setOpen(false);
    };
    // A label can briefly blur the trigger before its checkbox receives focus.
    // Only a real pointer or focus move outside the picker dismisses it.
    document.addEventListener("pointerdown", dismissOutside, true);
    document.addEventListener("focusin", dismissOutside);
    return () => {
      document.removeEventListener("pointerdown", dismissOutside, true);
      document.removeEventListener("focusin", dismissOutside);
    };
  }, [open]);

  const options = [{ value: foldersType, label: "Folders" }, ...choices.map(ext => ({ value: ext, label: ext }))];

  return <div ref={root} className="selection-types" onKeyDown={event => {
    if (event.key === "Escape" && open) {
      event.stopPropagation();
      setOpen(false);
      trigger.current?.focus();
    }
  }}>
    <button ref={trigger} className="selection-types-trigger" type="button" aria-expanded={open}
      aria-controls={open ? "selection-types-panel" : undefined}
      aria-label={selected.size ? `Types, ${selected.size} active` : "Types"}
      onClick={() => setOpen(value => !value)}>Types{selected.size ? ` · ${selected.size}` : ""}</button>
    {open && <div id="selection-types-panel" className="selection-types-panel">
      <div className="selection-types-heading"><strong>Filter by type</strong><button type="button" onClick={() => { onChange(new Set()); setOpen(false); trigger.current?.focus(); }} disabled={!selected.size}>Clear</button></div>
      <fieldset aria-label="Types to show" className="selection-types-options">
        {options.map(({ value, label }) => <label key={value}>
          <input type="checkbox" checked={selected.has(value)} onChange={event => {
            const next = new Set(selected);
            if (event.target.checked) next.add(value); else next.delete(value);
            onChange(next);
          }}/><span>{label}</span>
        </label>)}
      </fieldset>
    </div>}
  </div>;
}
