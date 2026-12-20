import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { createPortal } from "react-dom";
import {
  calendarIso, calendarMonthGrid, calendarWeekOffset, localToday, readCalendarIso, stepCalendarDay, stepCalendarMonth,
  utcCalendarDate, type CalendarDate,
} from "./calendarDate";
import "./ThemedDatePicker.css";

type DatePickerProps = {
  label: string;
  value: string;
  onChange: (value: string) => void;
  disabled?: boolean;
};

type WeekInfoLocale = Intl.Locale & { getWeekInfo?: () => { firstDay: number }; weekInfo?: { firstDay: number } };
function localeWeekStart(language: string): number {
  try {
    const locale = new Intl.Locale(language) as WeekInfoLocale;
    return (locale.getWeekInfo?.().firstDay ?? locale.weekInfo?.firstDay ?? 7) % 7;
  } catch { return 0; }
}

export function ThemedDatePicker({ label, value, onChange, disabled = false }: DatePickerProps) {
  const id = useId();
  const trigger = useRef<HTMLButtonElement>(null);
  const popup = useRef<HTMLDivElement>(null);
  const restoreDayFocus = useRef(false);
  const [host, setHost] = useState<HTMLElement | null>(null);
  const [today, setToday] = useState(localToday);
  const [cursor, setCursor] = useState<CalendarDate>(today);
  const [entry, setEntry] = useState(value);
  const [entryError, setEntryError] = useState(false);
  const language = typeof navigator === "undefined" ? "en" : navigator.language || "en";
  const formats = useMemo(() => {
    const make = (options: Intl.DateTimeFormatOptions) =>
      new Intl.DateTimeFormat(language, { calendar: "gregory", timeZone: "UTC", ...options });
    const weekdayBrief = make({ weekday: "short" });
    const weekdayFull = make({ weekday: "long" });
    const weekStart = localeWeekStart(language);
    // January 7, 2024 was a Sunday. Use a complete known week for localized headers.
    const weekdays = Array.from({ length: 7 }, (_, col) => {
      const date = utcCalendarDate({ year: 2024, month: 1, day: 7 + (weekStart + col) % 7 });
      return { brief: weekdayBrief.format(date), full: weekdayFull.format(date) };
    });
    return {
      month: make({ month: "long", year: "numeric" }),
      brief: make({ year: "numeric", month: "short", day: "numeric" }),
      full: make({ dateStyle: "full" }),
      weekStart,
      weekdays,
      dayNumber: new Intl.NumberFormat(language, { useGrouping: false }),
    };
  }, [language]);
  const useTopLayer = typeof HTMLElement !== "undefined" && typeof HTMLElement.prototype.showPopover === "function";
  const open = Boolean(host && !disabled);
  const cursorIso = calendarIso(cursor);
  const todayIso = calendarIso(today);
  const selected = readCalendarIso(value);
  const monthTitle = formats.month.format(utcCalendarDate(cursor));
  const grid = open ? calendarMonthGrid(cursor, formats.weekStart) : [];
  const atFirstMonth = cursor.year === 1 && cursor.month === 1;
  const atLastMonth = cursor.year === 9999 && cursor.month === 12;

  function close(restoreFocus: boolean) {
    setHost(null);
    if (restoreFocus) trigger.current?.focus({ preventScroll: true });
  }

  function show() {
    const button = trigger.current;
    if (!button || button.disabled) return;
    const current = localToday();
    setToday(current);
    setCursor(selected ?? current);
    setEntry(value);
    setEntryError(false);
    restoreDayFocus.current = true;
    setHost(button.closest<HTMLElement>("dialog[open], [role=dialog], .app-shell") ?? button.ownerDocument.body);
  }

  function choose(date: CalendarDate | null) {
    if (disabled || !trigger.current || trigger.current.matches(":disabled")) return;
    const next = date ? calendarIso(date) : "";
    close(true);
    if (value !== next) onChange(next);
  }

  useLayoutEffect(() => {
    if (!open || !host) return;
    const menu = popup.current;
    const anchor = trigger.current;
    if (!menu || !anchor) return;
    const doc = anchor.ownerDocument;
    const win = doc.defaultView;
    if (!win) return;
    let alive = true;
    let focusFrame = 0;
    if (useTopLayer && !menu.matches(":popover-open")) menu.showPopover();

    const position = () => {
      if (!alive) return;
      if (anchor.matches(":disabled")) { setHost(null); return; }
      const edge = 8, gap = 6;
      const rect = anchor.getBoundingClientRect();
      const width = doc.documentElement.clientWidth;
      const height = doc.documentElement.clientHeight;
      menu.style.maxHeight = Math.max(0, height - 2 * edge) + "px";
      const ideal = menu.scrollHeight + 2;
      const below = height - rect.bottom - gap - edge;
      const above = rect.top - gap - edge;
      const up = below < ideal && above > below;
      // Leave the exact entry usable at small window sizes. The menu scrolls
      // internally if neither side can fit, or overlaps its anchor if needed.
      if (Math.max(below, above) >= 148) {
        menu.style.maxHeight = Math.max(0, up ? above : below) + "px";
      }
      const proposed = up ? rect.top - gap - menu.offsetHeight : rect.bottom + gap;
      const alignEnd = win.getComputedStyle(anchor).direction === "rtl";
      const left = alignEnd ? rect.right - menu.offsetWidth : rect.left;
      menu.style.left = Math.max(edge, Math.min(left, width - menu.offsetWidth - edge)) + "px";
      menu.style.top = Math.max(edge, Math.min(proposed, height - menu.offsetHeight - edge)) + "px";
      const opening = !menu.hasAttribute("data-ready");
      menu.dataset.side = up ? "up" : "down";
      menu.dataset.ready = "";
      focusCalendarCursor();
      if (opening) {
        // A just-opened popover can still finish the opening click by
        // restoring focus to the trigger. Check again after it is painted.
        focusFrame = win.requestAnimationFrame(() => {
          if (alive && (doc.activeElement === anchor || doc.activeElement === menu || doc.activeElement === doc.body)) {
            restoreDayFocus.current = true;
            focusCalendarCursor();
          }
        });
      }
    };
    // Without manual popover support, wait for the modal's opening transform
    // before using its viewport-relative positioning context.
    const moving = !useTopLayer && host.matches("dialog, [role=dialog]") && typeof host.getAnimations === "function"
      ? host.getAnimations().filter(animation => animation.playState === "running") : [];
    if (moving.length) void Promise.allSettled(moving.map(animation => animation.finished)).then(position);
    else position();
    win.addEventListener("resize", position);
    host.addEventListener("animationend", position);
    return () => {
      alive = false;
      win.cancelAnimationFrame(focusFrame);
      win.removeEventListener("resize", position);
      host.removeEventListener("animationend", position);
    };
  }, [open, host, useTopLayer]);

  function focusCalendarCursor() {
    const menu = popup.current;
    if (!restoreDayFocus.current || !menu?.hasAttribute("data-ready")) return;
    const day = menu.querySelector<HTMLButtonElement>("[data-calendar-cursor]");
    if (!day) return;
    day.focus({ preventScroll: true });
    if (day.ownerDocument.activeElement !== day) return;
    restoreDayFocus.current = false;
    const bounds = menu.getBoundingClientRect();
    const target = day.getBoundingClientRect();
    if (target.top < bounds.top) menu.scrollTop += target.top - bounds.top - 4;
    else if (target.bottom > bounds.bottom) menu.scrollTop += target.bottom - bounds.bottom + 4;
  }

  useLayoutEffect(() => {
    if (open) focusCalendarCursor();
  }, [open, cursorIso]);

  useEffect(() => {
    if (!open) return;
    const doc = trigger.current?.ownerDocument;
    const win = doc?.defaultView;
    if (!doc || !win) return;
    const outside = (event: Event) => {
      if (event.target instanceof Node && !trigger.current?.contains(event.target) && !popup.current?.contains(event.target)) {
        setHost(null);
      }
    };
    const scroll = (event: Event) => {
      if (!(event.target instanceof Node) || !popup.current?.contains(event.target)) setHost(null);
    };
    const blur = () => setHost(null);
    doc.addEventListener("pointerdown", outside, true);
    doc.addEventListener("focusin", outside);
    win.addEventListener("scroll", scroll, true);
    win.addEventListener("blur", blur);
    return () => {
      doc.removeEventListener("pointerdown", outside, true);
      doc.removeEventListener("focusin", outside);
      win.removeEventListener("scroll", scroll, true);
      win.removeEventListener("blur", blur);
    };
  }, [open]);

  useEffect(() => {
    if (disabled && host) setHost(null);
  }, [disabled, host]);

  function dayKey(event: KeyboardEvent<HTMLButtonElement>) {
    if (event.altKey || event.ctrlKey || event.metaKey || event.nativeEvent.isComposing) return;
    const rtl = event.currentTarget.ownerDocument.defaultView?.getComputedStyle(event.currentTarget).direction === "rtl";
    const offset = calendarWeekOffset(cursor, formats.weekStart);
    let next: CalendarDate;
    switch (event.key) {
      case "ArrowLeft": next = stepCalendarDay(cursor, rtl ? 1 : -1); break;
      case "ArrowRight": next = stepCalendarDay(cursor, rtl ? -1 : 1); break;
      case "ArrowUp": next = stepCalendarDay(cursor, -7); break;
      case "ArrowDown": next = stepCalendarDay(cursor, 7); break;
      case "Home": next = stepCalendarDay(cursor, -offset); break;
      case "End": next = stepCalendarDay(cursor, 6 - offset); break;
      case "PageUp": next = stepCalendarMonth(cursor, event.shiftKey ? -12 : -1); break;
      case "PageDown": next = stepCalendarMonth(cursor, event.shiftKey ? 12 : 1); break;
      default: return;
    }
    event.preventDefault();
    event.stopPropagation();
    if (calendarIso(next) !== cursorIso) {
      restoreDayFocus.current = true;
      setCursor(next);
    }
  }

  return <div className="themed-date">
    <span id={id + "-label"} className="themed-date-label">{label}</span>
    <button ref={trigger} type="button" disabled={disabled} className="themed-date-trigger"
      aria-labelledby={id + "-label " + id + "-value"} aria-haspopup="dialog" aria-expanded={open}
      aria-controls={open ? id + "-popup" : undefined}
      onClick={() => { if (open) close(true); else show(); }}>
      <span id={id + "-value"} className="themed-date-value" data-empty={!selected || undefined}>
        {selected ? formats.brief.format(utcCalendarDate(selected)) : "Any date"}
      </span>
      <svg aria-hidden="true" viewBox="0 0 20 20" width="15" height="15" fill="none" stroke="currentColor"
        strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round">
        <rect x="3.5" y="5" width="13" height="11" rx="2"/><path d="M6.5 3.5v3m7-3v3M3.5 9h13"/>
      </svg>
    </button>
    {open && host && createPortal(<div ref={popup} className="themed-date-popup" popover={useTopLayer ? "manual" : undefined}
      id={id + "-popup"} role="dialog" aria-labelledby={id + "-label"} onKeyDown={event => {
        if (event.key === "Escape" && !event.nativeEvent.isComposing) {
          event.preventDefault();
          event.stopPropagation();
          close(true);
        }
      }}>
      <div className="themed-date-month">
        <button type="button" className="themed-date-arrow" aria-label="Previous month" aria-disabled={atFirstMonth}
          onClick={() => { if (!atFirstMonth) setCursor(current => stepCalendarMonth(current, -1)); }}>
          <svg aria-hidden="true" viewBox="0 0 16 16" width="15" height="15" fill="none" stroke="currentColor"
            strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round"><path d="m9.5 4-4 4 4 4"/></svg>
        </button>
        <strong id={id + "-month"} aria-live="polite">{monthTitle}</strong>
        <button type="button" className="themed-date-arrow" aria-label="Next month" aria-disabled={atLastMonth}
          onClick={() => { if (!atLastMonth) setCursor(current => stepCalendarMonth(current, 1)); }}>
          <svg aria-hidden="true" viewBox="0 0 16 16" width="15" height="15" fill="none" stroke="currentColor"
            strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round"><path d="m6.5 4 4 4-4 4"/></svg>
        </button>
      </div>
      <table role="grid" className="themed-date-grid" aria-labelledby={id + "-month"}>
        <thead><tr>{formats.weekdays.map(day =>
          <th key={day.full} scope="col" aria-label={day.full}>{day.brief}</th>)}</tr></thead>
        <tbody>{Array.from({ length: 6 }, (_, row) => <tr key={row}>
          {grid.slice(row * 7, row * 7 + 7).map((date, col) => {
            if (!date) return <td key={col}/>;
            const iso = calendarIso(date);
            return <td key={col} aria-selected={iso === value}>
              <button type="button" className="themed-date-day" data-calendar-cursor={iso === cursorIso || undefined}
                tabIndex={iso === cursorIso ? 0 : -1} aria-label={formats.full.format(utcCalendarDate(date))}
                aria-current={iso === todayIso ? "date" : undefined}
                data-outside={date.month !== cursor.month || undefined}
                onKeyDown={dayKey} onClick={() => choose(date)}>
                {formats.dayNumber.format(date.day)}
              </button>
            </td>;
          })}
        </tr>)}</tbody>
      </table>
      <div className="themed-date-actions">
        <input type="text" placeholder="YYYY-MM-DD" aria-label="Date (YYYY-MM-DD)" value={entry}
          aria-invalid={entryError || undefined} aria-describedby={entryError ? id + "-error" : undefined}
          maxLength={10} autoComplete="off" spellCheck={false} title="Type a date and press Enter"
          onChange={event => { setEntry(event.currentTarget.value); setEntryError(false); }}
          onKeyDown={event => {
            if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
            event.preventDefault();
            event.stopPropagation();
            const date = readCalendarIso(entry);
            if (date) choose(date);
            else setEntryError(true);
          }}/>
        <button type="button" onClick={() => choose(today)}>Today</button>
        <button type="button" onClick={() => choose(null)} disabled={!value}>Clear</button>
      </div>
      {entryError && <p className="themed-date-error" id={id + "-error"} role="alert">Enter a valid date as YYYY-MM-DD.</p>}
    </div>, host)}
  </div>;
}
