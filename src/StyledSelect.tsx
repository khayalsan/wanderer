import { useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent, type Ref } from "react";
import { createPortal } from "react-dom";
import "./StyledSelect.css";

type Option<T extends string> = { value: T; label: string; disabled?: boolean };
type Props<T extends string> = {
  value: T;
  onChange: (value: T) => void;
  label: string;
  options: readonly Option<T>[];
  disabled?: boolean;
  className?: string;
  buttonRef?: Ref<HTMLButtonElement>;
  describedBy?: string;
  prefix?: string;
};

export function StyledSelect<T extends string>({ value, onChange, label, options, disabled, className,
  buttonRef, describedBy, prefix }: Props<T>) {
  const id = useId();
  const trigger = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const search = useRef({ text: "", time: 0 });
  const [host, setHost] = useState<HTMLElement | null>(null);
  const useTopLayer = typeof HTMLElement !== "undefined" && typeof HTMLElement.prototype.showPopover === "function";
  const [highlight, setHighlight] = useState<T | null>(null);
  const [navigation, setNavigation] = useState<"pointer" | "keyboard">("pointer");
  const enabled = options.filter(option => !option.disabled);
  const selected = options.find(option => option.value === value);
  const open = Boolean(host && !disabled && enabled.length);
  const active = options.findIndex(option => (highlight ?? selected?.value) === option.value && !option.disabled);

  useLayoutEffect(() => {
    if (!open || !host) return;
    const menu = list.current;
    const anchor = trigger.current;
    if (!menu || !anchor) return;
    let alive = true;
    if (useTopLayer && !menu.matches(":popover-open")) menu.showPopover();
    const position = () => {
      if (!alive) return;
      if (anchor.matches(":disabled")) { setHost(null); return; }
      const border = 8, gap = 5;
      const rect = anchor.getBoundingClientRect();
      const width = document.documentElement.clientWidth;
      const height = document.documentElement.clientHeight;
      menu.style.minWidth = `${Math.min(rect.width, width - border * 2)}px`;
      menu.style.maxWidth = `${width - border * 2}px`;
      menu.style.maxHeight = "240px";
      const ideal = Math.min(menu.scrollHeight + 2, 240);
      const below = height - rect.bottom - gap - border;
      const above = rect.top - gap - border;
      const top = below < ideal && above > below;
      menu.style.maxHeight = `${Math.max(0, Math.min(240, top ? above : below))}px`;
      const alignEnd = document.defaultView?.getComputedStyle(anchor).direction === "rtl";
      const left = alignEnd ? rect.right - menu.offsetWidth : rect.left;
      menu.style.left = `${Math.max(border, Math.min(left, width - menu.offsetWidth - border))}px`;
      menu.style.top = `${top ? rect.top - gap - menu.offsetHeight : rect.bottom + gap}px`;
      menu.dataset.styledSelectSide = top ? "up" : "down";
      menu.dataset.styledSelectReady = "";
    };
    // Older WebViews without manual popovers should wait for a moving
    // modal to settle so it cannot become a different containing block.
    const moving = !useTopLayer && host.matches("dialog, [role=dialog]") && typeof host.getAnimations === "function"
      ? host.getAnimations().filter(animation => animation.playState === "running") : [];
    if (moving && moving.length) void Promise.allSettled(moving.map(animation => animation.finished)).then(position);
    else position();
    window.addEventListener("resize", position);
    host.addEventListener("animationend", position);
    return () => {
      alive = false;
      window.removeEventListener("resize", position);
      host.removeEventListener("animationend", position);
    };
  }, [open, host, useTopLayer]);

  useLayoutEffect(() => {
    if (!open) return;
    const menu = list.current;
    const option = menu?.children[active];
    if (!(option instanceof HTMLElement) || !menu) return;
    // Scroll only the popup, not the surrounding form or dialog.
    if (option.offsetTop < menu.scrollTop) menu.scrollTop = option.offsetTop;
    else if (option.offsetTop + option.offsetHeight > menu.scrollTop + menu.clientHeight) {
      menu.scrollTop = option.offsetTop + option.offsetHeight - menu.clientHeight;
    }
  }, [open, active]);

  useEffect(() => {
    if (!open) return;
    const outside = (event: Event) => {
      if (event.target instanceof Node && !trigger.current?.contains(event.target) && !list.current?.contains(event.target)) setHost(null);
    };
    const scroll = (event: Event) => {
      if (event.target !== list.current) setHost(null);
    };
    const blur = () => setHost(null);
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("focusin", outside);
    window.addEventListener("scroll", scroll, true);
    window.addEventListener("blur", blur);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("focusin", outside);
      window.removeEventListener("scroll", scroll, true);
      window.removeEventListener("blur", blur);
    };
  }, [open]);

  function show(next = selected?.disabled ? enabled[0]?.value : selected?.value ?? enabled[0]?.value) {
    const button = trigger.current;
    if (!button || button.matches(":disabled") || next === undefined) return;
    setHighlight(next);
    // Keep the list in the active dialog and the same theme. A body-level
    // portal would sit outside a modal's top layer and its accessible scope.
    setHost(button.closest<HTMLElement>("dialog[open], [role=dialog], .app-shell") ?? document.body);
  }

  function choose(option: Option<T> | undefined) {
    if (!option || option.disabled || !trigger.current || trigger.current.matches(":disabled")) return;
    if (option.value !== value) onChange(option.value);
    setHost(null);
  }

  function keyDown(event: KeyboardEvent<HTMLButtonElement>) {
    if (event.key === "Tab") { setHost(null); return; }
    if (event.altKey || event.ctrlKey || event.metaKey || !enabled.length) return;
    const consume = () => { event.preventDefault(); event.stopPropagation(); };
    const index = enabled.findIndex(option => option.value === highlight);
    if (event.key === "Escape" && open) { consume(); setHost(null); return; }
    if (event.key === "Enter" || event.key === " ") {
      if (open) { consume(); choose(options[active]); }
      return; // Closed: native button activation opens the list.
    }
    if (["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) {
      consume();
      setNavigation("keyboard");
      const next = event.key === "Home" ? enabled[0]
        : event.key === "End" ? enabled[enabled.length - 1]
        : !open ? selected && !selected.disabled ? selected : enabled[event.key === "ArrowDown" ? 0 : enabled.length - 1]
        : enabled[Math.max(0, Math.min(enabled.length - 1, index + (event.key === "ArrowDown" ? 1 : -1)))];
      if (next) {
        if (open) setHighlight(next.value);
        else show(next.value);
      }
      return;
    }
    if (event.key.length !== 1 || event.nativeEvent.isComposing) return;
    const now = performance.now();
    const letter = event.key.toLocaleLowerCase();
    const previous = open && now - search.current.time < 600 ? search.current.text : "";
    const repeating = previous && Array.from(previous).every(character => character === letter);
    const prefix = repeating ? letter : previous + letter;
    let ordered = open && index >= 0 && (repeating || !previous)
      ? [...enabled.slice(index + 1), ...enabled.slice(0, index + 1)] : enabled;
    let match = ordered.find(option => option.label.toLocaleLowerCase().startsWith(prefix));
    if (!match && previous) {
      ordered = [...enabled.slice(index + 1), ...enabled.slice(0, index + 1)];
      match = ordered.find(option => option.label.toLocaleLowerCase().startsWith(letter));
    }
    if (!match) return;
    consume();
    setNavigation("keyboard");
    search.current = { text: match.label.toLocaleLowerCase().startsWith(prefix) ? prefix : letter, time: now };
    if (open) setHighlight(match.value);
    else show(match.value);
  }

  return <span className={`styled-select${className ? ` ${className}` : ""}`}>
    <button ref={node => {
      trigger.current = node;
      if (typeof buttonRef === "function") return buttonRef(node);
      if (buttonRef) buttonRef.current = node;
    }} type="button" className="styled-select-trigger" role="combobox"
      aria-labelledby={`${id}-label ${id}-value`} aria-describedby={describedBy}
      aria-haspopup="listbox" aria-expanded={open} aria-controls={open ? `${id}-list` : undefined}
      aria-activedescendant={open && active >= 0 ? `${id}-option-${active}` : undefined}
      disabled={disabled || !enabled.length}
      onKeyDown={keyDown} onClick={event => {
        if (open) setHost(null);
        else { setNavigation(event.detail === 0 ? "keyboard" : "pointer"); show(); }
      }}>
      <span id={`${id}-label`} className="sr-only">{label}</span>
      {prefix && <span className="styled-select-prefix" aria-hidden="true">{prefix}</span>}
      <span id={`${id}-value`} className="styled-select-value">{selected?.label ?? "Select"}</span>
      <svg className="styled-select-arrow" width="13" height="13" viewBox="0 0 24 24" fill="none"
        stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="m6 9 6 6 6-6"/></svg>
    </button>
    {open && host && createPortal(<div id={`${id}-list`} className="styled-select-list" ref={list} role="listbox" aria-label={label}
      popover={useTopLayer ? "manual" : undefined} data-navigation={navigation}
      onPointerMove={event => { if (event.pointerType === "mouse" || event.pointerType === "pen") setNavigation("pointer"); }}>
      {options.map((option, index) => <div id={`${id}-option-${index}`} className="styled-select-option" key={option.value}
        role="option" aria-selected={value === option.value} aria-disabled={option.disabled || undefined}
        data-active={index === active || undefined}
        onMouseDown={event => event.preventDefault()} onClick={() => choose(option)}
        onPointerMove={event => { if ((event.pointerType === "mouse" || event.pointerType === "pen") && !option.disabled) setHighlight(option.value); }}>
        <span className="styled-select-option-text" title={option.label}>{option.label}</span>
        {value === option.value && <svg width="13" height="13" viewBox="0 0 24 24" fill="none"
          stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="m5 12 4 4L19 6"/></svg>}
      </div>)}
    </div>, host)}
  </span>;
}
