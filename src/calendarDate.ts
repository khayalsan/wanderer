// Date-only arithmetic works in UTC to preserve local calendar days across DST
// and avoid Date.UTC's special handling of years 1–99.
export type CalendarDate = { year: number; month: number; day: number };
const DAY_MS = 86_400_000;
const MONTHS = 12;

export function utcCalendarDate({ year, month, day }: CalendarDate): Date {
  const date = new Date(0);
  date.setUTCFullYear(year, month - 1, day);
  return date;
}

function fromUtc(date: Date): CalendarDate {
  return { year: date.getUTCFullYear(), month: date.getUTCMonth() + 1, day: date.getUTCDate() };
}

export function localToday(now = new Date()): CalendarDate {
  return { year: now.getFullYear(), month: now.getMonth() + 1, day: now.getDate() };
}

export function calendarIso({ year, month, day }: CalendarDate): string {
  return String(year).padStart(4, "0") + "-" + String(month).padStart(2, "0") + "-" + String(day).padStart(2, "0");
}

export function readCalendarIso(value: string): CalendarDate | null {
  const parts = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value);
  if (!parts) return null;
  const date = { year: Number(parts[1]), month: Number(parts[2]), day: Number(parts[3]) };
  if (date.year < 1 || calendarIso(fromUtc(utcCalendarDate(date))) !== value) return null;
  return date;
}

export function daysInCalendarMonth(year: number, month: number): number {
  return utcCalendarDate({ year, month: month + 1, day: 0 }).getUTCDate();
}

export function stepCalendarDay(value: CalendarDate, amount: number): CalendarDate {
  const next = fromUtc(new Date(utcCalendarDate(value).getTime() + amount * DAY_MS));
  if (next.year < 1) return { year: 1, month: 1, day: 1 };
  if (next.year > 9999) return { year: 9999, month: 12, day: 31 };
  return next;
}

export function stepCalendarMonth(value: CalendarDate, amount: number): CalendarDate {
  const current = (value.year - 1) * MONTHS + value.month - 1;
  const next = Math.max(0, Math.min(9999 * MONTHS - 1, current + amount));
  const year = Math.floor(next / MONTHS) + 1;
  const month = next % MONTHS + 1;
  return { year, month, day: Math.min(value.day, daysInCalendarMonth(year, month)) };
}

export function calendarWeekOffset(value: CalendarDate, weekStart: number): number {
  return (utcCalendarDate(value).getUTCDay() - weekStart + 7) % 7;
}

export function calendarMonthGrid(value: CalendarDate, weekStart: number): (CalendarDate | null)[] {
  const first = { ...value, day: 1 };
  const start = utcCalendarDate(first).getTime() - calendarWeekOffset(first, weekStart) * DAY_MS;
  return Array.from({ length: 42 }, (_, index) => {
    const date = fromUtc(new Date(start + index * DAY_MS));
    return date.year >= 1 && date.year <= 9999 ? date : null;
  });
}
