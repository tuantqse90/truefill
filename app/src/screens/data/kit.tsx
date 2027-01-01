// What the three Data screens share: the host's answers as types, the sheet that lies over the Data screen, the
// kit's choice button (`opt` in the design's v2b.py), and the way a download is followed.
import { CSSProperties, ReactNode, useCallback, useEffect, useRef, useState } from 'react';
import { dtime, span, Stuck } from '../../fmt';
import { A } from '../../router';
import { follow, Job, Market, rpc, RpcError } from '../../rpc';
import { Icon } from '../../ui';

export type Problem = { code: string; message: string; detail?: { venue?: string; until_ms?: number; items?: Item[] } | null; t?: number };
export type Venue = { id: string; name: string; timeframes: string[]; state: 'ok' | 'offline' | 'banned' | 'region' | 'unknown'; checked: number | null; why: string | null; banned_until: number | null; reach: Record<string, number | null> };
/** One market on one timeframe inside a download. */
export type Item = { market: Market; name?: string; venue_name?: string; state: 'waiting' | 'running' | 'done' | 'failed' | 'stopped'; done: number; total: number; phase: 'candles' | 'funding'; share: number; bars_new?: number; funding_new?: number; bars?: number; gaps?: number; error?: Problem | null };
export type Progress = { done: number; total: number; phase: 'waiting' | 'candles' | 'funding'; at: number; ahead: number; share: number; left_s: number | null; bars_new: number; items: Item[] };
export type Result = { summary: any; held: any; items: Item[]; bars_new: number; cancelled: boolean };
export type Download = Job<Result, Progress>;
/** A download at work, as `market.jobs` and `market.overview` list it. */
export type Live = { id: string; kind: 'download' | 'fix'; why: 'add' | 'update' | 'fix'; venue: string; started: number; phase: string; at: number | null; ahead: number | null; share: number; left_s: number | null; items: Item[] };
export type RowJob = { id: string; kind: string; why: string; state: 'waiting' | 'running'; phase: string; done: number; total: number; share: number };
/** What `market.import` found in a CSV (`cmd/import.rs`): the market it became, and what could not be read. */
export type Imported = { market: { venue: string; symbol: string; tf: string }; tf: string; bars: number; read: number; added: number; skipped: number;
  first_bad: { line: number | null; why: string } | null; first: number; last: number; gaps: number; missing: number; /** lines with the time of another line, and those of them with other prices */ repeated: number; changed: number };
export type Row = {
  kind: 'candles' | 'funding' | 'perp' | 'book'; venue: string; venue_name: string; symbol: string; name: string; first: number; last: number; end: number; bytes: number;
  tf?: string; bars?: number; updated_ms?: number; gaps?: [number, number, boolean][]; gaps_n?: number; gaps_open?: number; missing?: number; missing_open?: number; behind?: number;
  job?: RowJob | null; error?: Problem | null; count?: number; series?: string[];
  /** An order book recording: whether it is on, the feed's state, since when nothing is written though it is on, seconds
   *  recorded, whether the venue can be recorded here at all, and whether any of it was recorded here (false: past days
   *  read from the venue). */
  on?: boolean; state?: string | null; stuck?: Stuck | null; seconds?: number; live?: boolean; own?: boolean;
};
export type Overview = {
  now: number; folder: string; bytes: number; kinds: { kind: Row['kind']; bytes: number; share: number }[];
  axis: { from: number; to: number; ticks: { t: number; label: string }[] }; rows: Row[]; jobs: Live[]; venues: Venue[];
};
export type Gaps = {
  market: Market; venue_name: string; name: string; step: number; bars: number; first: number; last: number; end: number; count: number; open: number; missing: number; missing_open: number; share: number;
  gaps: { from: number; to: number; end: number; bars: number; empty: boolean }[]; job: RowJob | null; error: Problem | null; banned_until: number | null;
};

export const same = (a: Market, b: Market) => a.venue === b.venue && a.symbol === b.symbol && a.tf === b.tf;
export const num = (n: number) => Math.round(n).toLocaleString('en-US');
export const plural = (n: number, one: string, many = one + 's') => `${num(n)} ${n === 1 ? one : many}`;
/** "about 40 s", "about 3 min": how long something still takes. */
export function about(s: number) { return 'about ' + (s < 55 ? `${Math.max(5, Math.ceil(s / 5) * 5)} s` : span(Math.max(60, s) * 1000)); }
/** The HTTP status a venue answered with, as the host's sentence names it (`crates/data/src/error.rs`), 0 when it names none. */
const status = (p: { message?: string }) => +(/it answered (\d{3})\b/.exec(p.message || '')?.[1] || 0);
/** The venue does not serve this country: asking again does not help. */
export const noRegion = (p: { code: string; message?: string }) => p.code === 'region' || (p.code === 'venue' && status(p) === 451);
/** What to say when a venue did not do what was asked: a short title, by the host's code. */
export function trouble(venue: string, p: { code: string; message?: string; detail?: unknown }) {
  const until = (p.detail as { until_ms?: number } | null | undefined)?.until_ms;
  if (p.code === 'offline') return `${venue} can not be reached`;
  // the time is often Truefill's own: a venue does not always name one
  if (p.code === 'banned') return `${venue} refuses calls from here${until ? `, paused until ${dtime(until)} UTC` : ''}`;
  if (noRegion(p)) return `${venue} does not serve your region`;
  if (p.code === 'limited') return `${venue} asks to slow down`;
  if (p.code === 'venue') { const s = status(p); return s >= 500 ? `${venue} has trouble` : s ? `${venue} refused the request` : `${venue} gave no usable answer`; }
  if (p.code === 'io') return /disk is full/i.test(p.message || '') ? 'The disk is full' : 'The data folder could not be read or written';
  return 'That did not work';
}

/** A sheet over the screen behind it: the design's `wrap` + `sheet`. A click beside it or Escape closes it. */
export function Sheet({ w, top, label, onClose, children }: { w: number; top: number; label: string; onClose: () => void; children?: ReactNode }) {
  useEffect(() => {
    const f = (e: KeyboardEvent) => { if (e.key === 'Escape') onClose(); };
    window.addEventListener('keydown', f);
    return () => window.removeEventListener('keydown', f);
  }, [onClose]);
  const light = document.documentElement.dataset.theme === 'light';
  return (
    <div onPointerDown={(e) => { if (e.target === e.currentTarget) onClose(); }} style={{ position: 'fixed', inset: 0, zIndex: 40, background: 'color-mix(in srgb, var(--app) 77%, transparent)', display: 'flex', justifyContent: 'center', alignItems: 'flex-start', paddingTop: top, boxSizing: 'border-box' }}>
      <section role="dialog" aria-modal="true" aria-label={label} style={{ width: w, maxWidth: 'calc(100vw - 16px)', maxHeight: `calc(100vh - ${top + 34}px)`, background: 'var(--pan)', border: '1px solid var(--ln)', borderRadius: 14, overflow: 'hidden', display: 'flex', flexDirection: 'column', boxShadow: `0 24px 80px ${light ? '#0000002E' : '#000000AA'}`, boxSizing: 'border-box' }}>{children}</section>
    </div>
  );
}

export const Close = () => <A to="data" label="Close" style={{ width: 30, height: 30, borderRadius: 8, display: 'grid', placeItems: 'center', background: 'var(--rai)', color: 'var(--mid)', flex: 'none' }}><Icon n="x" s={14} /></A>;

/** One choice of a group (the kit's `opt`): lit in ink or yellow when it is on. */
export function Opt({ on, onClick, children, style, onc = 'ink', off = 'rai', fg = 'ink', label, title }: { on: boolean; onClick: () => void; children?: ReactNode; style?: CSSProperties; onc?: 'ink' | 'yel'; off?: 'rai' | 'none'; fg?: 'ink' | 'mid'; label?: string; title?: string }) {
  return (
    <button type="button" aria-pressed={on} aria-label={label} title={title} onClick={onClick} style={{ display: 'flex', alignItems: 'center', justifyContent: 'center', gap: 8, border: 0, borderRadius: 8, background: on ? `var(--${onc})` : off === 'none' ? 'transparent' : 'var(--rai)',
      color: on ? (onc === 'ink' ? 'var(--app)' : '#060708') : `var(--${fg})`, font: '600 13px/1.2 var(--font)', padding: '0 14px', height: 36, minWidth: 0, ...style }}>{children}</button>
  );
}

/** A thin bar that fills from the left: how far a download is. */
export function Meter({ share, w = 78, style }: { share: number; w?: number | string; style?: CSSProperties }) {
  return <span style={{ width: w, height: 8, borderRadius: 4, background: 'var(--ln)', overflow: 'hidden', flex: 'none', display: 'block', ...style }}><span style={{ display: 'block', width: `${Math.max(0, Math.min(1, share)) * 100}%`, height: 8, background: 'var(--ink)' }} /></span>;
}

/** What one item of a download says right now. */
export function itemText(it: Item) {
  if (it.state === 'waiting') return 'Waiting';
  if (it.state === 'running') return it.total ? (it.phase === 'funding' ? `Funding, ${num(it.done)} of ${num(it.total)}` : `${num(it.done)} of ${num(it.total)} bars`) : 'Starting';
  if (it.state === 'done') return it.bars_new ? `${plural(it.bars_new, 'new bar')}` : 'Nothing new';
  if (it.state === 'stopped') return it.bars_new ? `Stopped, ${plural(it.bars_new, 'bar')} kept` : 'Stopped';
  return it.error?.message || 'Failed';
}

/** A download the screen started or found running: `watch(id)` follows it to its end, `stop()` cancels it. */
export function useDownload(onEnd?: (j: Download) => void) {
  const [job, setJob] = useState<Download | null>(null), [error, setError] = useState<RpcError | null>(null);
  const live = useRef(true), end = useRef(onEnd);
  end.current = onEnd;
  useEffect(() => { live.current = true; return () => { live.current = false; }; }, []);
  const watch = useCallback(async (id: string) => {
    try {
      const j = await follow<Result, Progress>(id, (x) => { if (live.current) setJob(x); }, 200);
      if (live.current) end.current?.(j);
    } catch (e) { if (live.current) setError(e as RpcError); }
  }, []);
  /** Ask the host for a job (`market.download`, `market.fix`) and follow it. A refusal (a ban) lands in `error`. */
  const start = useCallback(async (cmd: string, args: Record<string, unknown>) => {
    setError(null);
    try { const { job: id } = await rpc<{ job: string }>(cmd, args); void watch(id); } catch (e) { if (live.current) setError(e as RpcError); }
  }, [watch]);
  const stop = useCallback(() => { if (job && job.state === 'running') void rpc('job.cancel', { id: job.id }).catch(() => {}); }, [job]);
  const clear = useCallback(() => { setJob(null); setError(null); }, []);
  return { job, error, start, watch, stop, clear };
}
