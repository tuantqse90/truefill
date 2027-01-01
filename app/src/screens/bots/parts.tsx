// What the three screens of this area share: the answers of `bots.*` as types, and the small equity picture.
import { VENUE } from '../../bot';
import { tfName } from '../../fmt';
import { baseOf } from '../../ui';

export type Market = { venue: string; symbol: string; tf: string };
/** A Python error as the host explains it (`bots.rs` `explain`). */
export type Trouble = {
  type: string; message: string; line: number | null; function?: string | null; file?: string | null; text?: string;
  /** When it stopped ("Stopped in on_bar"), the message in one line, what it means, a certain "did you mean". */
  title: string; short: string; means?: string; hint?: string | null;
  /** The line is in this bot's own file. */
  here: boolean;
};
export type Param = { name: string; line?: number; col?: number; end?: number; value: number; lo: number | null; hi: number | null; step: number | null; percent: boolean; whole: boolean };
export type About = { bots: { name: string; params: Param[]; doc: string }[]; makers?: { name: string; params: Param[]; doc: string }[]; error?: Trouble | null };
export type Done = { code: boolean; report: boolean; optimise: boolean; fill: boolean };
/** The line of a saved test in the index (`test.rs` `index_add`). */
/** `unseen`: the profit of the days kept unseen, null when none were. `net` holds those days. */
export type Last = { id: string; t: number; market: Market; net: number; n: number; dd: number; days: number; unseen?: number | null };
export type BotRow = { file: string; modified: number; name: string | null; helper?: boolean; used_by?: string[]; bots?: { name: string }[] | null; makers?: { name: string }[] | null; error: Trouble | null; market: Market; done: Done; numbers?: number; last: Last | null; spark: number[] | null };
/** A file of maker bots only: Market making runs it, not a test on candles. */
export const makerOnly = (b: { bots?: unknown[] | null; makers?: unknown[] | null }) => !b.bots?.length && !!b.makers?.length;
export type Changed = { added: number; removed: number } | null;

/** "SOL H1, Lighter" */
export const marketName = (m: Market) => `${baseOf(m.symbol)} ${tfName(m.tf)}, ${VENUE[m.venue] || m.venue}`;
export const sameMarket = (a: Market, b: Market) => a.venue === b.venue && a.symbol === b.symbol && a.tf === b.tf;
/** "Line 9, Bar has no attribute funding_rate" */
export const troubleLine = (e: Trouble) => (e.here && e.line ? `Line ${e.line}, ` : '') + e.short;

/** The days a test keeps unseen, as the start of a sentence. On a short range they are half of it. */
export const keptText = (days: number) => (days < 1 ? 'The newest bars are' : Math.round(days) === 1 ? 'The last day is' : `The last ${Math.round(days)} days are`);

/** The kit's `line`: a small equity picture that fills its box, with a soft fill under it. */
export function Spark({ v, w = 260, h = 58, c, sw = 2 }: { v: number[]; w?: number; h?: number; c: string; sw?: number }) {
  if (v.length < 2) return <svg aria-hidden="true" width="100%" height={h} style={{ display: 'block' }} />;
  let lo = Infinity, hi = -Infinity;
  for (const x of v) { if (x < lo) lo = x; if (x > hi) hi = x; }
  if (!(hi > lo)) hi = lo + 1;
  const d = v.map((x, i) => (i ? 'L' : 'M') + (i * w / (v.length - 1)).toFixed(1) + ' ' + (3 + (hi - x) / (hi - lo) * (h - 6)).toFixed(1)).join('');
  return (
    <svg aria-hidden="true" width="100%" height={h} viewBox={`0 0 ${w} ${h}`} preserveAspectRatio="none" style={{ display: 'block' }}>
      <path d={`${d}L${w} ${h}L0 ${h}Z`} fill={c} fillOpacity={0.14} />
      <path d={d} fill="none" stroke={c} strokeWidth={sw} strokeLinejoin="round" />
    </svg>
  );
}
