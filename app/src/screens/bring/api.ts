import { p2 } from '../../fmt';

// The host's answers for a brought list of trades (`cmd/brought.rs`).
export type Row = { i: number; t: number; side: number; why: string; net: number; never: boolean; true?: number; about?: boolean; full?: boolean; none?: string };
export type Result = {
  priced: number; none: number; left: number; mine: number; net: number; kept: number | null; book: number; delay: number; stop: number; about: number; full: number;
  /** The file gives no reasons, and some exits were read as a stop or a take by their price. */
  by_price: boolean;
  /** Of `none`: opened inside their bar, at a price their bar never had, no candle for their bar. */
  inside: number; never: number; no_bar: number;
  /** Of `none`: closed inside their bar by the test itself, a stop that moved within its bar, an exit at a price its bar both opened and closed at, one at its bar's close that may be a level or a sale there, an order sent beside such an exit, a reason Truefill does not know (`words`: each, and how many). */
  closed: number; moved: number; both: number; maybe: number; beside: number; unknown: number; words: [string, number][];
  /** Of `none`: a stop or a take OKX's price never got to, a take that was reached and not filled, one filled in part, and
   * what the test booked on all three. */
  untouched: number; unfilled: number; part: number; short: number;
  /** Of `none`: orders larger than the whole book, and moments at which the book has a hole. */
  thin: number; gap: number;
  delay_ms: number; rows: Row[]; from: number | null; to: number | null;
};
export type Brought = {
  id: string; name: string; at: number; from: string | null; step: number | null; zoned: boolean; zone: number; zone_by: 'prices' | 'you' | null; fee: number | null;
  /** How the file's fees and profits were read, and why no share of its profit is said to be kept: sentences of the host. */
  note: string | null; unfit: string | null; funded: boolean; rows: number; open: number; skipped: number;
  first_bad: { line: number | null; why: string } | null; markets: { symbol: string | null; trades: number }[]; market: number; okx: string | null; okx_by: 'file' | 'name' | 'you' | null; scale: number;
  trades: number; net: number; t0: number; t1: number; result: Result | null; job: string | null;
  /** The venue whose candles the test was made of, once it was found; what only the person can say; why nothing can be priced. */
  source: { venue: string; at_close: boolean } | null; asks: Ask | null; slip: boolean | null; shut: string | null;
};
/** Every entry is worse than its bar's price by this: in the venue's price steps, or as a share. */
export type Ask = { steps: number | null; share: number | null; at_close: boolean };
/** `days` 0 = every trade. `left` = those not checked yet; `files`, `bytes` and `seconds` are what they take. */
export type Choice = { days: number; trades: number; left: number; files: number; bytes: number; seconds: number };
/** `view`: the list again, with the clock and the venue its prices told. */
export type Plan = { id: string; view: Brought; choices: Choice[]; trades: number; none: number; full: number; known: number; odd: number };
export type Prog = { phase: 'candles' | 'book'; day?: number; n?: number; days?: number; read?: number; total?: number; share?: number; left_s?: number | null; priced?: number; of?: number; net?: number };
export type Done = { id: string; priced: number; of: number; stopped: boolean; failed: { day: number; message: string } | null; bad_days: number[]; secs: number };
export type Kept = { id: string; name: string; at: number; from: string | null; okx: string | null; trades: number; priced: number; net: number };

export const count = (n: number) => n.toLocaleString('en-US');
export const trades = (n: number) => `${count(n)} ${n === 1 ? 'trade' : 'trades'}`;
/** The same limit as the host's: a file is not read into memory to be refused. */
export const MOST_BYTES = 64_000_000;

/** The clocks people write in, in minutes ahead of UTC. */
export const ZONES = [-720, -660, -600, -540, -480, -420, -360, -300, -240, -210, -180, -120, -60, 0, 60, 120, 180, 210, 240, 270, 300, 330, 345, 360, 390, 420, 480, 540, 570, 600, 660, 720, 780, 840];
export const zone = (m: number) => (m === 0 ? 'UTC' : `UTC${m < 0 ? '-' : '+'}${Math.floor(Math.abs(m) / 60)}${m % 60 ? ':' + p2(Math.abs(m) % 60) : ''}`);

/** What one side did on a bar: opened a trade, closed what it held, still held it, or nothing. */
export type Did = { did: 'open'; side: number; price: number; net: number; end: number } | { did: 'closed'; side: number; why: string } | { did: 'held'; side: number; since: number } | { did: 'none' };
/** `a` = the file, `b` = Truefill's test. `next`: when each opened again after this bar. */
export type Pair = { t: number; same: boolean; a: Did; b: Did; next: [number | null, number | null] };
export type Sum = { n: number; net: number; fee: number; fund: number };
/** `bring.beside`: a list beside a saved test, trade by trade (`cmd/bring/beside.rs`). */
export type Beside = {
  id: string; name: string; from: string | null; test: string; bot: string; file: string; market: { venue: string; symbol: string; tf: string }; coin: string | null; named: boolean;
  /** The clock the file was read on, whether the file or its prices told it, and whether trades were checked on it. */
  zone: number; known: boolean; checked: boolean;
  /** Every trade is off by this much: on the clock `zone` the first `same` are the same. `bar`: it is one bar of the test. */
  off: { ms: number; zone: number; same: number; bar: boolean } | null;
  /** No trade is on the same bar on any clock; from the first that differs on, all are an hour off. */
  none: boolean; turned: number | null;
  /** The days both know, how many are the same from the start, how many of those closed on another bar, the first row that differs. */
  t0: number; t1: number; same: number; closed: number; first: number | null;
  rows: Pair[]; before: number; after: number; a: Sum; b: Sum; fees: boolean; left: [number, number];
  /** The bars the file's trades stand on, when they are longer than the test's. */
  bars: number | null; bar: number;
  candles: { at: number; t: number[]; o: number[]; h: number[]; l: number[]; c: number[] } | null; replay: number | null;
};
/** A saved test a list can be laid beside (`bring.tests`). */
export type Saved = { id: string; file: string; name: string; market: { venue: string; symbol: string; tf: string }; net: number; n: number; t: number; t0: number; t1: number; params: Record<string, number>; percent?: string[]; /** `net` holds the days kept unseen (`holdsUnseen`) */ unseen?: number | null; unseen_days?: number };
