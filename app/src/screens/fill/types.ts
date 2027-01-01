// What the host answers for true fill (`crates/host/src/cmd/fill.rs`, `cmd/live.rs`). A new field there = a new field here.
import { Market } from '../../bot';
import { Stuck } from '../../fmt';

/** One file of a recording: made here as it happened (`live`), or a day read from the venue's own files (`venue`). */
export type Part = { from: number; to: number; events: number; bytes: number; kind: 'live' | 'venue'; file: string };
/** `on`: it is switched on. `stuck`: it is on and nothing is written, since when and why. */
export type Rec = { venue: string; symbol: string; on: boolean; state: string | null; stuck?: Stuck | null; from: number | null; to: number | null; events: number; bytes: number; parts: Part[] };
export type Row = { i: number; t_in: number; t_out: number; side: number; why: string; candles: number; true_net: number; delay: number; stop: number; book: number; entry: number; exit: number; t_entry: number; t_exit: number; q: number; /** how far a fill was from the candle test's price, when 5 % or more */ far?: number };
export type Day = { t: number; trades: number; net: number | null; done: boolean };
/** `filled`: the share of a take that was filled, when `why` is `part`. `net`: what the test booked on the trade. */
export type Skip = { i: number; t_in: number; at: string; why: string; message: string; filled?: number; net?: number };
/** The priced trades without the `n` whose fill was `share` or more away from the candle test's price. */
export type Far = { n: number; share: number; candles: number; true_net: number; kept: number | null };
/** `limit_bps`: the price limit every order had, null or missing without one. `far`: null when no trade was, missing before 0.1.6. */
export type Check = {
  t: number; file: string; market: Market; delay_ms: number; from: number; to: number; trades: number; inside: number; covered: number; skipped: number;
  candles: number; true_net: number; kept: number | null; delay: number; stop: number; book: number; rows: Row[]; skips: Skip[]; days: Day[]; limit_bps?: number | null; far?: Far | null;
  /** recordings that could not be read (their file names) */ unread?: string[];
  /** the candles could not be brought up to now: where they ended and why, null when they were, missing before 0.1.8 */ behind?: { to: number; why: string } | null;
  /** how many of the priced trades (`covered`) opened on the test's unseen days: null when it kept none, missing before 0.1.8 */ unseen?: number | null;
  error?: { type: string; message: string; line: number | null } | null;
};
/** The tooltip over an order that was larger than the recorded book: what a recording made here holds of a venue's book where that is less
 * than the venue has, or how large an order the venue takes. */
export const HOLDS: Record<string, string> = {
  okx: 'OKX also has a largest market order. On more than half of its markets it is below $10,000.',
  binance: "A recording of Binance holds the 20 best levels a side. The venue can have more behind them.",
  hyperliquid: "The deep part of Hyperliquid's book can be up to 18 seconds old in a recording. Counted on 12 coins in December 2026, about 7 of 100 orders of $10,000 were called too thin although the venue's book held them.",
};
export type Win = { t0: number; t1: number };
/** A saved true fill check or quoting test made by a Truefill that priced its venue another way (`fill::out_of_date`,
 * #879): the version that made it (null: 0.1.3 or older), the first version that prices the venue as today, and what
 * changed. `stop` and `turn` are there when it is about the orders in the check (`fill::old_check`, #844): `turn` is true when the
 * bot turned around in it, false when nothing saved can tell. */
export type Old = { made_by: string | null; since: string; what: string; stop?: boolean; turn?: boolean | null; /** a quoting test from before 0.1.8: the rule quoted, or a maker bot did */ apart?: 'rule' | 'bot' };
/** `past`: the venue gives its own order book of days that are over (`live.past` lists them), from its `files` or
 * from the `chain` its book is on. `live`: the book can be recorded here as it happens. */
export type FillState = { market: Market; recording: Rec | null; delay_ms: number; hold_ms: number; fee: number; past: boolean; past_from: 'files' | 'chain' | null; live: boolean; sizes: number[]; window: Win | null; last: Check | null;
  /** The newest saved test of this bot and market, when the check in `last` was made on an older one. `numbers`: it ran with other numbers. */
  newer: { t: number; trades: number; numbers: boolean } | null;
  /** The check in `last` was made by a Truefill that priced this venue another way: not today's figure. */
  old: Old | null };
export type Prog = { phase: 'candles' | 'test' | 'book'; done?: number; total?: number; covered?: number; true_net?: number; candles?: number; day?: number; days?: Day[] };

/** `live.past`: the days of order book a venue publishes. `bytes` is the file to download, `keeps` what the day takes here. */
/** `trades`: how many trades of the bot's newest saved test opened that day. Null = no such test, or it did not run on that day. */
export type PastDay = { t: number; bytes: number; keeps: number; held: boolean; trades: number | null };
/** `source` `chain`: the sizes are measured on a sample of each day, not a file's size. */
export type Past = {
  can: boolean; venue: string; symbol: string; now?: number; job?: string | null; days: PastDay[]; source?: 'files' | 'chain';
  held?: { days: number; bytes: number }; plan?: { days: number; bytes: number; keeps: number; seconds: number; trades: number | null };
};
/** `live.fetch` at work: the day being read (`n` of `days`, `list` = every day asked for), and the whole job's share. */
export type PastProg = { day: number; n: number; days: number; list: number[]; read: number; total: number; share: number; day_share: number; t: number; events: number; left_s: number | null };
export type PastDone = { asked: number; done: { t: number; from: number; to: number; events: number; trades: number; bytes: number }[]; stopped: boolean; failed: { day: number; message: string } | null; secs: number };

export type Stage = {
  empty?: boolean; t0: number; t1: number; cols: number; rows: number; step_ms: number; lo: number; tick: number; cells: number[];
  bid: (number | null)[]; ask: (number | null)[]; mid: (number | null)[]; trades: { t: number; price: number; size: number; side: number }[]; gaps: { from: number; to: number }[]; events: number;
};
export type Click = { saw: number; mid: number; got: number; cost: number; bps: number; levels: number; coins: number; filled_usd: number; left: number; t_fill: number };
export type Clicked = { t: number; side: number; usd: number; fill: Click | null; why?: string; message?: string };
export type Costs = { list: [number, number | null][]; n: number; thin: number; avg_bps: number | null; worst_bps: number | null; worst_t: number | null; most: number };
