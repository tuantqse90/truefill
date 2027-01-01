// What the indicator screens share: the shapes of the host's answers, the list of indicators (asked once), the
// bar above the walls, and the list of indicators on the chart.
import { CSSProperties, ReactNode, useCallback } from 'react';
import { useApp } from '../../app';
import { Bars, nums } from '../../chart/draw';
import { tfName } from '../../fmt';
import { A } from '../../router';
import { Market, RpcError, useEvents, useRpc } from '../../rpc';
import { B2, Grow, Icon, tidy } from '../../ui';

export type Prm = { key: string; label: string; value: number | string; min?: number; max?: number; step?: number; choices?: string[] };
/** One indicator of the registry, as `ind.list` describes it. */
export type Info = { id: string; name: string; py: string; group: string; about: string; mt5: boolean; lookahead: boolean; own: boolean; range: [number, number] | null; levels: number[];
  mid: number | null; unit: string; future: number; source: string; label: string; code: string; params: Prm[]; /** whether it can be a rule on Combine */ rule: boolean };
export type BookInfo = { id: string; name: string; label: string; about: string };
export type ListAnswer = { indicators: Info[]; groups: [string, string][]; counts: Record<string, number>; total: number; mt5: string[]; book: BookInfo[] };
/** One of the person's own indicators on the chart has the id `own:<file>`: the file, or null for any other id. */
export const ownFile = (id: string) => (id.startsWith('own:') ? id.slice(4) : null);
/** What an indicator from Stacked (Combine) reads in place of the price: the line of another one, and so on down. */
export type Under = { id: string; p?: Record<string, number | string>; on?: Under };
/** One indicator on the chart, as `settings.chart.indicators` keeps it and `ind.many` reads it. */
export type Spec = { id: string; p?: Record<string, number | string>; col?: Record<string, string>; lv?: number[]; tfs?: string[]; hide?: boolean; on?: Under };
/** What price did after a set of bars (`ind.rs` `after`). `higher` and `move` are shares; null when nothing could be measured yet. */
export type After = { times: number; measured: number; higher: number | null; move: number | null; days: number; ahead: number };
export type Cross = After & { own: boolean; /** it has a top and a bottom, and price leaves it at one of them */ edge?: boolean; /** it has several lines and the first one is watched */ first?: boolean; level: number; dir: 1 | -1; slider: { min: number; max: number; step: number } | null; unit: string; events: number[];
  /** "Tell me when" (`cmd/tell.rs`): whether this indicator can have one, and the one it has on this market and timeframe. */
  can_tell?: boolean; /** why it can not, when there is something to say */ no_alert?: string | null; alert?: CrossAlert | null };
export type CrossAlert = { market: Market; id: string; label: string; level: number | null; dir: 1 | -1; p: Record<string, number | string>; text: string };
/** One computed indicator (`ind.run`, or one item of `ind.many`). */
export type Answer = { id: string; name: string; label: string; code: string; p: Record<string, number | string>; own: boolean; range: [number, number] | null; levels: number[]; mid: number | null; unit: string;
  future: number; from: number; n: number; plots: any[]; value: (number | null)[]; vote: number[] | null; cross: Cross | null; hidden?: boolean;
  /** One that reads figures of another venue: why this market has none, or whose they are and how far back they go. */
  none?: string | null; whose?: string | null; error?: { code: string; message: string } };
/** The newest figure of one. Those of another venue come a little later than the bars, so the last bar may have none yet. */
export const newest = (a: Answer) => (a.whose ? a.value.findLast((q) => q !== null) ?? null : a.value.length ? a.value[a.value.length - 1] : null);
/** Hear when the figures of other venues came for this market: its candles did not change, what is drawn from them did. */
export const useFigures = (m: Market, on: () => void) => useEvents((e) => { const k = e.kind === 'data' && e.body?.state === 'figures' ? e.body.market : null; if (k && k.venue === m.venue && k.symbol === m.symbol) on(); });
export type BarsAnswer = { n: number; from: number; total: number; step: number; t: number[]; o: number[]; h: number[]; l: number[]; c: number[]; v: number[] };

/** The walls, in the order of their tabs. */
export const CATS: [string, string][] = [['mt5', 'MT5'], ['avg', 'Averages'], ['trend', 'Trend'], ['mom', 'Momentum'], ['vol', 'Volatility'], ['flow', 'Volume'], ['lev', 'Levels'], ['perp', 'Perps'], ['book', 'Book']];

/** How many bars a picture shows when the usual number hides what the indicator is about (the design kit's VIEWS). */
export const VIEWS: Record<string, number> = { sr: 300, pweek: 330, vp: 170, fib: 190, zz: 260, fcum: 900, fyr: 500, fgap: 500, sess: 72, pday: 130, orng: 96, ha: 62, imp: 62, cdl: 70, oip: 100, ribbon: 170, cross: 260,
  round: 220, avwap: 190, frac: 64, fund: 260, cvd: 300, oi: 480, ls: 480, top: 480, fvg: 110, alli: 110, ichi: 120, psar: 90, regch: 130, piv: 110, pfib: 110, pcam: 80, pwood: 110, vwap: 110, vwapb: 110, super: 150, chand: 150 };

let kept: ListAnswer | null = null;
/** Every indicator the app has. Asked once; the registry does not change while the app runs. */
export function useIndList(): { data: ListAnswer | null; error: RpcError | null } {
  const r = useRpc<ListAnswer>(kept ? null : 'ind.list');
  if (r.data) kept = r.data;
  return { data: kept || r.data, error: r.error };
}

/** What a chart shows before the person chose indicators: the Chart screen draws these three. */
export const START: Spec[] = [{ id: 'ema', p: { n: 15 } }, { id: 'ema', p: { n: 140 } }, { id: 'rsi' }];

/** The indicators on the chart and the way to change them. */
export function useChartList(): { list: Spec[]; put: (next: Spec[]) => Promise<void> } {
  const { state, set } = useApp();
  const saved = (state.settings.chart.indicators || []) as Spec[], chosen = !!(state.settings.chart as any).chosen;
  // `chosen`: the person changed the list once, so an empty list stays empty instead of bringing the starters back
  const put = useCallback((next: Spec[]) => set({ chart: { indicators: next, chosen: true } }), [set]);
  return { list: chosen || saved.length ? saved : START, put };
}

/** The last bars of a market as the canvas wants them. */
export function useBars(m: Market, last: number) {
  const r = useRpc<BarsAnswer>('market.bars', { market: m, last }, [m.venue, m.symbol, m.tf, last]);
  const b = r.data;
  const d: Bars | null = b ? { n: b.n, t: b.t, o: nums(b.o), h: nums(b.h), l: nums(b.l), c: nums(b.c), v: nums(b.v) } : null;
  return { d, raw: b, error: r.error, loading: r.loading };
}

/** A price the way the chart's axis writes it. */
export function px(v: number) { const a = Math.abs(v); return v.toFixed(a >= 1000 ? 1 : a >= 1 ? 2 : a >= 0.01 ? 4 : 6); }
export const marketName = (m: Market) => `${tidy(m.symbol)} ${tfName(m.tf)}`;

/** A colour code of a plot as CSS (the canvas has its own `col` in draw.ts). */
export function css(code: string): string {
  return code[0] === '#' ? code : ({ y: 'var(--tr)', u: 'var(--up)', d: 'var(--dn)', t: '#2FD3BE', v: '#A78BFA', i: 'var(--ink)', m: 'var(--mid)', l: 'var(--low)' } as Record<string, string>)[code] || 'var(--low)';
}

// icons of the indicator boards that the shared set does not have (v2c.py)
const MORE = {
  eye: 'M2.500 10C5 6 7.300 4.800 10 4.800S15 6 17.500 10C15 14 12.700 15.200 10 15.200S5 14 2.500 10zM10 12.300a2.300 2.300 0 1 0 0-4.600 2.300 2.300 0 0 0 0 4.600z',
  eyeoff: 'M2.500 10C5 6 7.300 4.800 10 4.800S15 6 17.500 10C15 14 12.700 15.200 10 15.200S5 14 2.500 10zM4 16L16 4',
  grid: 'M3.500 3.500h5v5h-5zM11.500 3.500h5v5h-5zM3.500 11.500h5v5h-5zM11.500 11.500h5v5h-5z',
} as const;
export function Ic({ n, s = 14, w = 1.5 }: { n: keyof typeof MORE; s?: number; w?: number }) {
  return <svg aria-hidden="true" width={s} height={s} viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth={w} strokeLinecap="round" strokeLinejoin="round" style={{ flex: 'none', display: 'block' }}><path d={MORE[n]} /></svg>;
}

const tab = (on: boolean): CSSProperties => ({ display: 'flex', alignItems: 'center', gap: 5, height: 32, padding: '0 9px', borderRadius: 8, fontWeight: 600, fontSize: 13, whiteSpace: 'nowrap', background: on ? 'var(--ink)' : 'transparent', color: on ? 'var(--app)' : 'var(--mid)' });

/** The bar above every wall and above My own: back to the chart, how many there are, one tab per group. */
export function IndBar({ on, list, right }: { on: string; list: ListAnswer | null; right?: ReactNode }) {
  return (
    <div style={{ height: 56, flex: 'none', display: 'flex', alignItems: 'center', gap: 9, padding: '0 4px 0 0' }}>
      <A to="" label="Back to the chart" style={{ width: 32, height: 32, display: 'grid', placeItems: 'center', borderRadius: 8, color: 'var(--mid)' }}><Icon n="back" s={18} /></A>
      <span style={{ fontSize: 23, fontWeight: 650, letterSpacing: '-.035em', whiteSpace: 'nowrap' }}>{list ? `${list.total} indicators` : 'Indicators'}</span>
      <nav aria-label="Groups" style={{ display: 'flex', gap: 1 }}>
        {CATS.map(([c, t]) => <A key={c} to={`ind?cat=${c}`} style={tab(c === on)}>{t}{list ? <span className="wide-only" style={{ fontWeight: 500, opacity: 0.7 }}>{list.counts[c]}</span> : null}</A>)}
        <A to="ind/own" style={{ ...tab(on === 'own'), padding: '0 11px' }}>My own</A>
      </nav>
      <Grow />
      {right}
      <B2 to="combine">Combine</B2>
      <B2 kind="main" to="">Done</B2>
    </div>
  );
}
