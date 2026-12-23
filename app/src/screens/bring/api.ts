// The host's answers for a brought list of trades (`cmd/brought.rs`).
export type Row = { i: number; t: number; side: number; why: string; net: number; never: boolean; true?: number; about?: boolean; full?: boolean; none?: string };
export type Result = {
  priced: number; none: number; left: number; mine: number; net: number; kept: number | null; book: number; delay: number; stop: number; about: number; full: number;
  /** Of `none`: opened inside their bar, may have (a bot that mostly does), and at a price their bar never had. */
  inside: number; maybe: number; odd: number;
  never: number; laid: number; late: boolean | null; delay_ms: number; rows: Row[]; from: number | null; to: number | null;
};
export type Brought = {
  id: string; name: string; at: number; from: string | null; step: number | null; zoned: boolean; zone: number; fee: number | null; rows: number; open: number; skipped: number;
  first_bad: { line: number | null; why: string } | null; markets: { symbol: string | null; trades: number }[]; market: number; okx: string | null; okx_by: 'file' | 'name' | 'you' | null; scale: number;
  measured: boolean; trades: number; net: number; t0: number; t1: number; result: Result | null; job: string | null;
};
/** `days` 0 = every trade. `left` = those not checked yet; `files`, `bytes` and `seconds` are what they take. */
export type Choice = { days: number; trades: number; left: number; files: number; bytes: number; seconds: number };
export type Plan = { id: string; choices: Choice[]; trades: number; none: number; full: number; known: number; odd: number };
export type Prog = { phase: 'candles' | 'book'; day?: number; n?: number; days?: number; read?: number; total?: number; share?: number; left_s?: number | null; priced?: number; of?: number; net?: number };
export type Done = { id: string; priced: number; of: number; stopped: boolean; failed: { day: number; message: string } | null; bad_days: number[]; secs: number };
export type Kept = { id: string; name: string; at: number; from: string | null; okx: string | null; trades: number; priced: number; net: number };

export const count = (n: number) => n.toLocaleString('en-US');
export const trades = (n: number) => `${count(n)} ${n === 1 ? 'trade' : 'trades'}`;
/** The same limit as the host's: a file is not read into memory to be refused. */
export const MOST_BYTES = 64_000_000;
