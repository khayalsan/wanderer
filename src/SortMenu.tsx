import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import type { SortKey } from "./sortEntries";
import "./SortMenu.css";

const choices = [
  { key: "name", label: "Name" }, { key: "modified", label: "Modified" },
  { key: "size", label: "Size" }, { key: "kind", label: "Kind" },
] as const;

export function SortMenu({ value, onChange }: { value: SortKey; onChange: (key: SortKey) => void }) {
  const id = useId();
  const root = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const [focused, setFocused] = useState(0);
  const selected = Math.max(0, choices.findIndex(choice => choice.key === value));

  useLayoutEffect(() => {
    if (open) list.current?.focus({ preventScroll: true });
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const outside = (event: Event) => {
      if (event.target instanceof Node && !root.current?.contains(event.target)) setOpen(false);
    };
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("focusin", outside);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("focusin", outside);
    };
  }, [open]);

  function show() {
    setFocused(selected);
    setOpen(true);
  }
  function close() {
    setOpen(false);
    button.current?.focus({ preventScroll: true });
  }
  function choose(index: number) {
    const key = choices[index].key;
    if (key !== value) onChange(key);
    close();
  }

  return <div className="sort-picker" ref={root}>
    <button ref={button} type="button" className="sort-select" aria-label={`Sort by ${choices[selected].label}`}
      aria-haspopup="listbox" aria-expanded={open} aria-controls={open ? id : undefined}
      onClick={() => open ? close() : show()} onKeyDown={event => {
        if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
        if (event.key === "ArrowDown" || event.key === "ArrowUp") {
          event.preventDefault(); event.stopPropagation(); show();
        }
      }}>
      <span className="sort-picker-label">Sort</span><span className="sort-picker-value">{choices[selected].label}</span>
      <svg className="sort-picker-arrow" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor"
        strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="m6 9 6 6 6-6"/></svg>
    </button>
    {open && <div id={id} className="sort-picker-list" ref={list} role="listbox" tabIndex={0}
      aria-label="Sort files by" aria-activedescendant={`${id}-${focused}`} onKeyDown={event => {
        if (event.altKey || event.ctrlKey || event.metaKey) return;
        let next = focused;
        switch (event.key) {
          case "Escape": event.preventDefault(); event.stopPropagation(); close(); return;
          case "Enter": case " ": event.preventDefault(); event.stopPropagation(); choose(focused); return;
          case "ArrowDown": next = (focused + 1) % choices.length; break;
          case "ArrowUp": next = (focused - 1 + choices.length) % choices.length; break;
          case "Home": next = 0; break;
          case "End": next = choices.length - 1; break;
          default: {
            if (event.key.length !== 1) return;
            const match = choices.findIndex(choice => choice.label.toLowerCase().startsWith(event.key.toLowerCase()));
            if (match < 0) return;
            next = match;
          }
        }
        event.preventDefault(); event.stopPropagation(); setFocused(next);
      }}>
      {choices.map((choice, index) => <div id={`${id}-${index}`} className="sort-picker-option" key={choice.key}
        role="option" aria-selected={selected === index} data-focus={focused === index}
        onPointerMove={() => setFocused(index)} onPointerDown={event => event.preventDefault()} onClick={() => choose(index)}>
        <span>{choice.label}</span>
        {selected === index && <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor"
          strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="m5 12 4 4L19 6"/></svg>}
      </div>)}
    </div>}
  </div>;
}
