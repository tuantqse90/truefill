// What the host answers for paper market making (`crates/host/src/cmd/quote.rs`, the figures from
// `crates/fill/src/quote.rs`). A new field there = a new field here.
import type { Old } from '../fill/types';

export type Mk = { venue: string; symbol: string };
/** How far each quote is from the centre: bps of the mid, or price steps of the book. */
export type Spread = { bps: number } | { ticks: number };
/** The size of each quote, and the unit of `max_inv`. */
export type Size = { coins: number } | { usd: number };
export type Sides = 'both' | 'bid' | 'ask';
export type Rule = { spread: Spread; size: Size; refresh_ms: number; max_inv: number; skew_bps: number; sides: Sides };
export type Cfg = { rule: Rule; submit_ms: number; cancel_ms: number; maker_fee: number; taker_fee: number; gap_ms: number; tick: number | null };

/** One fill of a quote. `side` 1 = the bid filled (bought). `after` = markouts in bps at 1 s, 10 s, 60 s (null: not known). */
export type QFill = { n: number; t: number; side: number; price: number; coins: number; maker: boolean; fee: number; mid: number | null; inv: number; after: (number | null)[] };
export type Markout = { after_ms: number; n: number; usd: number; notional: number; bps: number | null };
export type Point = { t: number; inv: number; pnl: number };
/** What the quoting did. `pnl` = `edge` + `moves` - `fees`, marked to `mid`. Shares are of `covered_ms`. */
export type Quoted = {
  from: number; to: number; covered_ms: number; bid_ms: number; ask_ms: number; bid_share: number | null; ask_share: number | null;
  fills_n: number; maker_n: number; bought: number; sold: number; volume: number; inv: number; cash: number; fees: number; edge: number;
  mid: number | null; inv_usd: number | null; pnl: number | null; moves: number | null; pnl_bps: number | null; markouts: Markout[];
  /** How long the book's two sides stood too far apart for a middle (or one was empty), its share, how often that began. Null: made before
   * 0.1.8, when the middle was taken whatever the spread. `still`: of that time, how long the rule had no quote resting or on its way. */
  apart_ms: number | null; apart_share: number | null; apart_n: number; still_ms: number; still_share: number | null;
  /** The book's spread at the end (bps of the mid), and the profit with what is held valued at the touch it would close on. */
  spread_bps: number | null; touch: number | null; pnl_touch: number | null;
  /** Fills that came from the other side of the book moving to the quote or past it, not from a trade: the most it can be. Null or missing: made before 0.1.8. */
  no_trade_n?: number | null;
  /** Times the quotes were looked at: by the rule, or a maker bot asked. */
  looks?: number;
  orders: number; cancels: number; refused: number; holes: number; tick: number | null; tick_from: 'book' | 'set' | null;
  fills: QFill[]; points: Point[]; every_ms: number;
};
/** A maker bot: a `Maker` class of a bot file, which decides the quotes instead of the rule. */
export type Maker = { file: string; name: string; doc: string; params: Record<string, number> | Param[] | null; market?: string | null };
type Param = { name: string; value: number };
/** A Python error as the host explains it (`bots.rs` `explain`). */
export type Trouble = { type?: string; message?: string; line?: number | null; function?: string | null; title: string; short: string; means?: string; here?: boolean };
/** A test on a recording (`test`) or a quote bot on the live book (`live`). `line`: the bot's line to the venue. `bot`: the maker bot
 * that quoted (none: the rule), what it printed, and the mistake it stopped on. */
export type Run = {
  id: string; kind: 'test' | 'live'; market: Mk; cfg: Cfg; fee_from: 'venue' | 'chain' | 'set' | 'unknown'; t: number; on: boolean; stopped: number | null;
  line: string | null; why: string | null; answer: Quoted; bot?: Maker | null; printed?: string; error?: Trouble | null;
  /** A test made by a Truefill that priced its venue another way: not today's answer (#879). */
  old?: Old | null;
  /** The Truefill that made it (none: 0.1.3 or older). */
  made_by?: string | null;
  /** a test: recordings that could not be read (their file names) */
  unread?: string[];
};
export type RunRow = {
  id: string; kind: 'test' | 'live'; market: Mk; t: number; on: boolean; stopped: number | null; line: string | null; rule: Rule; bot?: string | null; error?: string | null;
  from: number; to: number; covered_ms: number; fills_n: number; volume: number; inv: number; pnl: number | null; pnl_bps: number | null; old?: Old | null;
};
/** A market with a recording: its stretches `[from, to]`, oldest first. */
export type Recorded = Mk & { events: number; bytes: number; stretches: [number, number][] };
/** `quote.state`: the market chosen (null when there is none to quote on), its defaults and where they come from. */
export type QuoteState = {
  market: Mk | null; markets: Recorded[]; runs: RunRow[];
  stretches?: [number, number][]; rule?: Rule; submit_ms?: number; cancel_ms?: number; delay_note?: string;
  maker_fee?: number; fee_from?: 'venue' | 'chain' | 'unknown'; fee_note?: string; taker_fee?: number; gap_ms?: number; live?: boolean; past?: boolean; past_from?: 'files' | 'chain' | null;
  /** The maker bots of the bots folder. */
  makers?: Maker[];
  /** How many tests are kept: the next one after that takes the place of the oldest. Live bots are not counted. */
  keep_tests?: number;
};
/** A test at work: the time reached in the recording, its share of the stretch, and the figures so far. */
export type Prog = { t: number | null; share: number | null; fills: number; inv: number; pnl: number | null };
