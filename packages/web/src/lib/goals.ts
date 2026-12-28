// The goal arithmetic the editor's sliders need between server answers. It mirrors
// `sure_core::goals` line for line; the server's figures (the Goals page, and the editor's
// preview) are the authoritative ones, so these only ever answer "what if I moved this slider".
import { formatMoney } from "./api";

/** Longest projection, matching the server's `MAX_PROJECTION_MONTHS`. */
export const MAX_PROJECTION_MONTHS = 1200;

/** Monthly growth rate that compounds to the annual return. */
export function monthlyRate(returnBps: number): number {
  return Math.pow(1 + returnBps / 10_000, 1 / 12) - 1;
}

/** Whole months from the start of `from`'s month to the start of `to`'s. */
export function monthsBetween(from: Date, to: Date): number {
  return (to.getFullYear() - from.getFullYear()) * 12 + to.getMonth() - from.getMonth();
}

/** What has to be added each month to reach `target` from `balance` in `monthsLeft` months. */
export function neededPerMonth(balance: number, target: number, monthsLeft: number, returnBps: number): number {
  if (monthsLeft <= 0) return Math.max(0, target - balance);
  const i = monthlyRate(returnBps);
  const n = Math.min(monthsLeft, MAX_PROJECTION_MONTHS);
  const pmt = i === 0 ? (target - balance) / n : ((target - balance * (1 + i) ** n) * i) / ((1 + i) ** n - 1);
  return Math.max(0, Math.ceil(pmt));
}

/** Months of `perMonth` until `target` is reached, or `null` if never (within a century). */
export function monthsToReach(balance: number, target: number, perMonth: number, returnBps: number): number | null {
  const i = monthlyRate(returnBps);
  let b = balance;
  for (let n = 0; n <= MAX_PROJECTION_MONTHS; n++) {
    if (b >= target) return n;
    b = b * (1 + i) + perMonth;
  }
  return null;
}

/** The first of the month `n` months after `date`'s. */
export function addMonths(date: Date, n: number): Date {
  return new Date(date.getFullYear(), date.getMonth() + n, 1);
}

/** `YYYY-MM-DD` or `YYYY-MM` → a local date on the first of that month. */
export function monthOf(iso: string): Date {
  const [y, m] = iso.split("-").map(Number);
  return new Date(y, m - 1, 1);
}

/** `YYYY-MM-01` for a date's month — the form a goal's target date is saved in. */
export function isoMonthStart(d: Date): string {
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-01`;
}

/** "Mar 2037". */
export function monthLabel(d: Date, withYear = true): string {
  return d.toLocaleDateString("en-NZ", withYear ? { month: "short", year: "numeric" } : { month: "short" });
}

/** Whole-dollar money: goals are plans, and cents on a plan are false precision. */
export function dollars(minor: number, currency?: string): string {
  return formatMoney(Math.round(minor / 100), currency, 0);
}

/** "+$1,234" / "−$1,234" — a difference, so the sign is always shown. */
export function signedDollars(minor: number, currency?: string): string {
  const abs = dollars(Math.abs(minor), currency);
  return (minor < 0 ? "−" : "+") + abs;
}

/** "10 years 3 months" (or just one part when the other is zero). */
export function duration(months: number): string {
  const y = Math.floor(months / 12);
  const m = months % 12;
  const part = (n: number, unit: string) => `${n} ${unit}${n === 1 ? "" : "s"}`;
  if (y === 0) return part(m, "month");
  if (m === 0) return part(y, "year");
  return `${part(y, "year")} ${part(m, "month")}`;
}
