// How figures are written, everywhere: the same rules as the design kit.
const MON = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
export const p2 = (x: number) => String(x).padStart(2, '0');
/** Names in a sentence: "A", "A and B", "A, B and C". */
export const and = (l: string[]) => (l.length < 2 ? l.join('') : `${l.slice(0, -1).join(', ')} and ${l[l.length - 1]}`);
const group = (s: string) => s.replace(/\B(?=(\d{3})+(?!\d))/g, ',');

/** 1234.5 -> "1,234.50" */
export function fix(x: number, d = 2) { const [a, b] = Math.abs(x).toFixed(d).split('.'); return (x < 0 ? '-' : '') + group(a) + (b ? '.' + b : ''); }
/** +$5,064.82 / -$120.00 / $0.00. `plus: false` drops the + sign. Whole dollars (d = 0) keep the cents of an amount
 *  under $10, so a small result says something, and an amount that rounds to nothing has no sign. */
export function money(x: number, d = 2, plus = true) {
  const a = Math.abs(x), k = d === 0 && a >= 0.005 && a < 9.995 ? 2 : d, sign = +a.toFixed(k) === 0 ? '' : x < 0 ? '-' : plus ? '+' : '';
  return sign + '$' + fix(a, k);
}
/** A figure on a money axis: 12000 is "$12,000", -500 is "-$500", and never "$-0". */
export function axisUsd(v: number) { return (v < 0 ? '-' : '') + '$' + Math.abs(v).toLocaleString('en-US'); }
/** A share as a percent: 0.0123 -> "+1.23%". One that rounds to nothing has no sign. */
export function pct(x: number, d = 2, plus = true) { const v = x * 100; return +v.toFixed(d) === 0 ? (0).toFixed(d) + '%' : (v > 0 && plus ? '+' : '') + v.toFixed(d) + '%'; }
/** A price with the decimals its size calls for. */
export function price(x: number) { const a = Math.abs(x); return fix(x, a >= 1000 ? 1 : a >= 100 ? 2 : a >= 1 ? 3 : a >= 0.01 ? 5 : 7); }
/** Big figures short: 1.2B, 34.5M, 12.3k. */
export function short(v: number, u = '') {
  if (v !== v || !isFinite(v)) return '';
  const a = Math.abs(v);
  const s = a >= 1e9 ? (v / 1e9).toFixed(2) + 'B' : a >= 1e6 ? (v / 1e6).toFixed(2) + 'M' : a >= 1e4 ? (v / 1e3).toFixed(1) + 'k' : a >= 1000 ? v.toFixed(0) : a >= 100 ? v.toFixed(1) : a >= 1 ? v.toFixed(2) : a >= 0.01 ? v.toFixed(3) : a < 5e-6 ? '0' : v.toFixed(5);
  return s + u;
}
/** "11 Dec" (UTC) */
export function dday(t: number) { const d = new Date(t); return p2(d.getUTCDate()) + ' ' + MON[d.getUTCMonth()]; }
/** "11 Dec 2026" (UTC) */
export function dfull(t: number) { return dday(t) + ' ' + new Date(t).getUTCFullYear(); }
/** "18 Nov 2025" or "2025-11-18" as the start of that day, UTC. */
export function parseDay(s: string): number | null {
  // a day the month does not have (32 Mar, 30 Feb) is not read as a day of the next month
  const day = (y: number, k: number, d: number) => { const t = Date.UTC(y, k, d), x = new Date(t); return k >= 0 && k < 12 && x.getUTCMonth() === k && x.getUTCDate() === d ? t : null; };
  let m = /^(\d{1,2})\s+([A-Za-z]{3})[A-Za-z]*\.?,?\s+(\d{4})$/.exec(s.trim());
  if (m) return day(+m[3], MON.findIndex((x) => x.toLowerCase() === m![2].toLowerCase()), +m[1]);
  m = /^(\d{4})-(\d{1,2})-(\d{1,2})$/.exec(s.trim());
  return m ? day(+m[1], +m[2] - 1, +m[3]) : null;
}
/** "11 Dec 08:57" (UTC) */
export function dtime(t: number) { const d = new Date(t); return dday(t) + ' ' + p2(d.getUTCHours()) + ':' + p2(d.getUTCMinutes()); }
/** "3 h", "2 days" between two times. */
export function span(ms: number) { const m = Math.round(ms / 60000); if (m < 60) return m + ' min'; const h = Math.round(m / 60); if (h < 48) return h + ' h'; const d = Math.round(h / 24); return d + ' days'; }
/** How long ago, short: "now", "5 min ago", "3 h ago", "2 days ago". */
export function ago(t: number, now = Date.now()) { const d = now - t; return d < 60000 ? 'now' : span(d) + ' ago'; }
/** The colour of a result: up for zero or more, down for less. */
export const tone = (x: number) => (x >= 0 ? 'var(--up)' : 'var(--dn)');
/** The colour of a change written by `pct`: what reads 0.00% went neither way. */
export const toneMove = (x: number, d = 2) => (+(x * 100).toFixed(d) === 0 ? 'var(--mid)' : tone(x));
/** Does the figure of a saved test hold days kept unseen? `unseen` is empty too when the bot stopped on them; lines from before 0.1.8 have only that. */
export const holdsUnseen = (t: { unseen?: number | null; unseen_days?: number }) => (t.unseen_days === undefined ? typeof t.unseen === 'number' : t.unseen_days > 0);
/** A recording that is on while nothing is written: since when, and why in the host's own sentence. */
export type Stuck = { since: number; why: string };
/** What stands beside an order book recording: whether the dot of one at work is lit, since when nothing is written, and the tooltip. */
export function recording(r: { on?: boolean; state?: string | null; stuck?: Stuck | null }): { dot: boolean; not: string | null; title?: string } {
  if (r.on && r.stuck) return { dot: false, not: `since ${dtime(r.stuck.since)} UTC`, title: `${r.stuck.why} Truefill tries again every minute.` };
  if (r.on && (r.state === 'offline' || r.state === 'connecting')) return { dot: false, not: null, title: 'The line to the venue is down. Nothing is written until it is back.' };
  return { dot: !!r.on && r.state !== null, not: null };
}
export const clamp = (v: number, a: number, b: number) => Math.max(a, Math.min(b, v));
/** Bytes as "1.2 MB". */
/** A size in the unit it reads best in: the unit is picked after rounding, so 999,990,000 bytes is "1.0 GB", not "1000.0 MB". */
export function bytes(n: number) { return n >= 999.95e6 ? (n / 1e9).toFixed(1) + ' GB' : n >= 999.5e3 ? (n / 1e6).toFixed(1) + ' MB' : n >= 1e3 ? (n / 1e3).toFixed(0) + ' KB' : n + ' B'; }
/** "H1" for "1h", "M5" for "5m", "D1" for "1d": the way MT5 names timeframes. */
export function tfName(tf: string) { const m = /^(\d+)([mhd])$/.exec(tf); return m ? m[2].toUpperCase() + m[1] : tf; }
