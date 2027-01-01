// What the paper screens share: the host's answers (`paper.*`, crates/host/src/cmd/paper.rs) as types, the way a
// screen keeps an answer fresh, and the few sentences every one of them writes the same way.
import { useCallback, useEffect, useRef, useState } from 'react';
import { fix, span, tfName } from '../../fmt';
import { Market, rpc, RpcError, useEvents } from '../../rpc';
import { baseOf, Icon } from '../../ui';
import { HERE } from '../../ui/os';

export type State = 'running' | 'waiting' | 'stopped' | 'failed';
/** An open position. `price` is the venue's price when `live`, else the last close; `profit` is after the entry fee and funding. */
export type Position = { side: number; q: number; entry: number; t: number; price: number; price_t: number; live: boolean; last: number; profit: number; fee: number; fund: number; stop: number | null; take: number | null };
/** Chord's links for a position. `spot` (a long on Kuru): buy the same dollars now (`open`), its stop and take as sales that
 *  wait for their price. `perp` (Lighter, either side): open the same side now, `margin` dollars put in at `lev`, worth `usd`;
 *  Chord's perp ticket takes no stop or take, so those are null. */
export type HandOff =
  | { kind: 'spot'; usd: number; open: string; stop: string | null; take: string | null }
  | { kind: 'perp'; side: 'long' | 'short'; usd: number; margin: number; lev: number; open: string; stop: null; take: null };
export type BotRow = {
  id: string; name: string; file: string; market: Market; venue_name: string; state: State; why: string; since: number | null;
  /** Running, but held back by hand: it is shown no new bar until it is resumed (`paper.pause` / `paper.resume`). */
  paused?: boolean;
  /** Bars it missed are still to be taken in; a press (`closing`, `stopping`) counts from now and waits for them. */
  behind?: boolean; closing?: boolean; stopping?: boolean;
  cap: number; value: number; net: number; limit: number; fee: number; created: number; t0: number | null; last_bar: number | null; bars: number; step: number; next_close: number | null;
  trades: number; position: Position | null;
  /** A long position on Kuru, or a position on Lighter, as links that open Chord's ticket filled in (the host makes them;
   *  null otherwise). */
  hand_off?: HandOff | null;
  error: { type?: string; message?: string; line?: number | null } | null; params: Record<string, number | string | boolean | null>;
};
/** One fill: a position opened (`in`) or closed (`out`, with what the trade made). */
export type FillRow = { t: number; id: string; name: string; symbol: string; kind: 'in' | 'out'; side: number; price: number; q: number; net: number | null; why: string };
export type TradeRow = { id: string; name: string; symbol: string; side: number; q: number; entry: number; exit: number; t_in: number; t_out: number; why: string; net: number; fee: number; fund: number };
export type Offline = { venue: string; name: string; since: number; why: string; code: string; bots: number };
export type Account = {
  now: number; bots: BotRow[]; positions: (Position & { id: string; name: string; symbol: string; venue: string; state: State })[]; journal: FillRow[]; closed: TradeRow[]; closed_total: number; offline: Offline[];
  total: { cap: number; value: number; net: number; day: number; since: number | null; running: number };
  eq: { t: number[]; v: number[]; base: number };
};

/**
 * An answer of the host that changes by itself: asked when the screen opens, whenever the host says a paper bot or a
 * venue changed, and every five seconds (prices move between bars). `set` takes the answer of an action instead.
 */
export function usePaper<T>(cmd: string, args: Record<string, unknown>) {
  const [data, set] = useState<T | null>(null), [error, setError] = useState<RpcError | null>(null);
  const turn = useRef(0), key = JSON.stringify(args);
  const reload = useCallback(() => {
    const me = ++turn.current;
    rpc<T>(cmd, JSON.parse(key)).then((d) => { if (me === turn.current) { set(d); setError(null); } }, (e) => { if (me === turn.current) setError(e); });
  }, [cmd, key]);
  useEffect(() => { set(null); setError(null); reload(); const t = setInterval(reload, 5000); return () => clearInterval(t); }, [reload]);
  useEvents((e) => { if (e.kind === 'paper' || e.kind === 'venue') reload(); });
  const take = useCallback((d: T) => { turn.current++; set(d); setError(null); }, []);
  return { data, error, reload, set: take };
}

/** A price the way the paper boards write it: 47,215 / 1,522.06 / 59.409, with more decimals for small coins. */
export function px(x: number) { const a = Math.abs(x); return fix(x, a >= 10000 ? 0 : a >= 100 ? 2 : a >= 1 ? 3 : a >= 0.01 ? 5 : 7); }
/** "SOL H1, Lighter" */
export const marketName = (b: { market: Market; venue_name: string }) => `${baseOf(b.market.symbol)} ${tfName(b.market.tf)}, ${b.venue_name}`;
/** What a bot is doing, in a word or three. */
export const stateName = (b: BotRow) => (b.stopping ? 'Stopping' : b.state === 'running' ? (b.paused ? 'Paused' : 'Running') : b.state === 'waiting' ? `Waiting for ${b.venue_name}` : b.state === 'failed' ? 'Stopped on an error' : 'Stopped');
/** "Sold at 59.409", "Take at 61.200": a fill as the journal says it. */
export const fillName = (f: { kind: string; side: number; price: number; why: string }) => (f.kind === 'in' ? (f.side > 0 ? 'Bought' : 'Sold') : f.why === 'Take' ? 'Take' : f.why === 'Stop' ? 'Stop' : f.why === 'By hand' ? 'By hand' : f.why === 'Liquidated' ? 'Liquidated' : 'Closed') + ' at ' + px(f.price);
/** How long ago, to the second while it is fresh: a venue that stopped answering is watched closely. */
export function since(t: number, now: number) { const s = Math.max(0, Math.round((now - t) / 1000)); return s < 90 ? `${s} second${s === 1 ? '' : 's'} ago` : span(now - t) + ' ago'; }
/** Two bots may share a name (the same code on two markets): the tile then says the timeframe too. */
export function labels(bots: BotRow[]): Record<string, string> {
  const n: Record<string, number> = {}, o: Record<string, string> = {};
  for (const b of bots) n[b.name] = (n[b.name] || 0) + 1;
  for (const b of bots) o[b.id] = n[b.name] > 1 ? `${b.name} ${baseOf(b.market.symbol)} ${tfName(b.market.tf)}` : b.name;
  // the same code twice on one market: told apart by their order
  const k: Record<string, number> = {}, all = Object.values(o);
  for (const b of bots) { const s = o[b.id]; if (all.filter((x) => x === s).length > 1) o[b.id] = `${s} ${(k[s] = (k[s] || 0) + 1)}`; }
  return o;
}

/** A clock that ticks once a second while `on`: the banner counts how long a venue has been quiet. */
export function useNow(on: boolean) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => { if (!on) return; setNow(Date.now()); const t = setInterval(() => setNow(Date.now()), 1000); return () => clearInterval(t); }, [on]);
  return now;
}

/** The red bar across the top while a venue does not answer: what happened, what the bots do meanwhile, a way to ask again. */
export function OfflineBar({ off, onRetry, busy }: { off: Offline; onRetry: () => void; busy: boolean }) {
  // a venue that named a time to stay away until is not asked before it: no button then
  const now = useNow(true), held = off.code === 'banned' || off.code === 'limited';
  return (
    <div role="status" title={off.why} style={{ margin: '8px 8px 0', borderRadius: 10, background: 'var(--dn)', color: 'var(--inkon)', height: 56, flex: 'none', display: 'flex', alignItems: 'center', gap: 14, padding: '0 10px 0 18px', fontSize: 16, fontWeight: 650, whiteSpace: 'nowrap', minWidth: 0 }}>
      <Icon n="warn" s={20} w={2} />
      {off.code === 'io' ? 'The disk gave an error' : held ? `${off.name} told ${HERE} to wait` : off.code === 'offline' ? `${off.name} stopped answering` : `${off.name} answered with an error`} {since(off.since, now)}
      <span title={`${off.why} Stops, takes and orders in the bars that were missed are filled then, at the prices of those bars.`} style={{ fontWeight: 500, fontSize: 14, overflow: 'hidden', textOverflow: 'ellipsis' }}>{off.bots === 1 ? '1 bot waits, then takes in the bars it missed' : `${off.bots} bots wait, then take in the bars they missed`}</span>
      <span style={{ flex: 1 }} />
      {held ? null : <button type="button" onClick={onRetry} disabled={busy} style={{ height: 36, padding: '0 16px', borderRadius: 8, border: 0, background: 'var(--inkon)', color: 'var(--dn)', font: '650 14px/1 var(--font)', opacity: busy ? 0.6 : 1 }}>{busy ? 'Asking' : 'Try now'}</button>}
    </div>
  );
}
