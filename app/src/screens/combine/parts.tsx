// What the Combine screens share: the bar with the five ways to combine, the kit's figure, slider row and
// choice row (dom.js `row`, `seg`), the two lines about the unseen days, time marks for a canvas, and what a screen
// says when the host can not answer.
import { CSSProperties, ReactNode } from 'react';
import { dday, money, p2, short, tfName, tone } from '../../fmt';
import { A } from '../../router';
import { Market, RpcError } from '../../rpc';
import { B2, Icon, Note, tidy } from '../../ui';
import { HERE } from '../../ui/os';

/** The two extra line colours of the kit (violet, teal): fixed in both themes. */
export const EX = { v: '#A78BFA', t: '#2FD3BE' } as const;
/** +$7,959 */
export const usd = (v: number) => money(v, 0);
/** A price in the header of a chart: two decimals for a coin worth a dollar or more. */
export const px = (v: number) => { const a = Math.abs(v); return v.toFixed(a >= 1 ? 2 : a >= 0.01 ? 4 : 6); };
export const title = (m: Market) => `${tidy(m.symbol)} ${tfName(m.tf)}`;

export type Res = { net: number; n: number; win: number; dd: number };
/** An account line thinned by the host: every `step`-th of `n` values, and the last one. */
export type Thin = { step: number; n: number; y: number[]; last: number };
export type Slide = { key: string; label: string; value: number; min: number; max: number; step: number };
/** `split` is the first unseen bar, `i1` when no days are kept unseen: `days.search` is then the whole range. */
export type Frame = { market: Market; n: number; i0: number; i1: number; split: number; cap: number; step: number; days: { all: number; search: number; unseen: number } };

const TABS: [string, string, string][] = [['rules', 'Rules', 'combine'], ['sets', 'Ready made', 'combine/sets'], ['pairs', 'Pairs', 'combine/pairs'], ['vote', 'Vote', 'combine/vote'], ['stack', 'Stacked', 'combine/stacked']];

/** A Combine screen: the bar (back, the five ways, things on the right) over its body. */
export function Screen({ on, right, children }: { on: string; right?: ReactNode; children?: ReactNode }) {
  return (
    <main style={{ flex: 1, minHeight: 0, display: 'flex', flexDirection: 'column', padding: '0 8px 8px' }}>
      <div style={{ height: 56, flex: 'none', display: 'flex', alignItems: 'center', gap: 9, padding: '0 4px 0 0' }}>
        <A to="" label="Back to the chart" style={{ width: 32, height: 32, display: 'grid', placeItems: 'center', borderRadius: 8, color: 'var(--mid)' }}><Icon n="back" s={18} /></A>
        <span style={{ fontSize: 23, fontWeight: 650, letterSpacing: '-.035em', whiteSpace: 'nowrap', marginRight: 6 }}>Combine</span>
        <nav aria-label="Ways to combine" style={{ display: 'flex', gap: 1 }}>
          {TABS.map(([k, t, to]) => <A key={k} to={to} style={{ display: 'flex', alignItems: 'center', height: 32, padding: '0 13px', borderRadius: 8, fontWeight: 600, fontSize: 13.5, whiteSpace: 'nowrap', background: k === on ? 'var(--ink)' : 'transparent', color: k === on ? 'var(--app)' : 'var(--mid)' }}>{t}</A>)}
        </nav>
        <span style={{ flex: 1 }} />
        {right}
      </div>
      {children}
    </main>
  );
}

/** A big figure over its label (the kit's `fig`). */
export function Fig({ v, l, c = 'var(--ink)', s = 30 }: { v: ReactNode; l: ReactNode; c?: string; s?: number }) {
  return (
    <div style={{ minWidth: 0 }}>
      <span style={{ display: 'block', fontSize: s, lineHeight: 1.05, fontWeight: 650, letterSpacing: '-.04em', whiteSpace: 'nowrap', color: c, minHeight: s * 1.05 }}>{v}</span>
      <span style={{ display: 'block', marginTop: 5, fontSize: 13, color: 'var(--mid)', whiteSpace: 'nowrap' }}>{l}</span>
    </div>
  );
}

/** Under a large figure: the days it leaves out, in the words of the Code screen (`keptText` in bots/Code.tsx). Nothing when none are kept unseen. */
export function Kept({ f, style }: { f: Frame; style?: CSSProperties }) {
  if (f.split >= f.i1) return null;
  const d = Math.round(f.days.unseen);
  return <div style={{ fontSize: 12.5, lineHeight: 1.45, whiteSpace: 'nowrap', ...style }}>{f.days.unseen < 1 ? 'The newest bars are' : d === 1 ? 'The last day is' : `The last ${d} days are`} kept out of this figure.</div>;
}

/** What one choice made on the unseen days: beside it once it is made, never in a list and never what a list is ordered by. */
export function Unseen({ r, style }: { r: Res | null; style?: CSSProperties }) {
  if (!r) return null;
  return <div style={{ fontSize: 13, lineHeight: 1.4, color: 'var(--mid)', whiteSpace: 'nowrap', ...style }}>Unseen days: {r.n ? <><span style={{ fontWeight: 650, color: tone(r.net) }}>{usd(r.net)}</span> in {r.n.toLocaleString('en-US')} {r.n === 1 ? 'trade' : 'trades'}</> : 'no trades'}</div>;
}

const sh = (q: number) => (Math.abs(q) >= 1e4 ? short(+q) : String(+(+q).toFixed(4)));

/** A slider: label, range, value (the kit's `row`). */
export function Row({ label, min, max, step, value, onChange, unit = '' }: { label: string; min: number; max: number; step: number; value: number; onChange: (v: number) => void; unit?: string }) {
  return (
    <div style={{ display: 'grid', gridTemplateColumns: '104px minmax(0,1fr) 52px', gap: 12, alignItems: 'center', height: 32, fontSize: 13 }}>
      <span style={{ color: 'var(--mid)', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>{label}</span>
      <input type="range" min={min} max={max} step={step} value={value} aria-label={label} onChange={(e) => onChange(+e.target.value)} />
      <span style={{ textAlign: 'right', fontWeight: 650, fontSize: 15, whiteSpace: 'nowrap' }}>{sh(value)}{unit}</span>
    </div>
  );
}

/** A row of choices under a label (the kit's `seg`). */
export function Choice({ label, list, value, onChange }: { label: string; list: [string, string][]; value: string; onChange: (v: string) => void }) {
  return (
    <div style={{ display: 'grid', gridTemplateColumns: '104px minmax(0,1fr)', gap: 12, alignItems: 'center', minHeight: 36, fontSize: 13 }}>
      <span style={{ color: 'var(--mid)' }}>{label}</span>
      <div role="radiogroup" aria-label={label} style={{ display: 'flex', flexWrap: 'wrap', gap: 2, background: 'var(--rai)', borderRadius: 8, padding: 3 }}>
        {list.map(([k, t]) => { const y = k === value; return <button key={k} type="button" role="radio" aria-checked={y} onClick={() => onChange(k)} style={{ flex: 1, height: 26, padding: '0 8px', border: 0, borderRadius: 6, font: '600 12px/1 var(--font)', whiteSpace: 'nowrap', background: y ? 'var(--ink)' : 'transparent', color: y ? 'var(--app)' : 'var(--mid)' }}>{t}</button>; })}
      </div>
    </div>
  );
}

const EYE = 'M2.500 10C5 6 7.300 4.800 10 4.800S15 6 17.500 10C15 14 12.700 15.200 10 15.200S5 14 2.500 10zM10 12.300a2.300 2.300 0 1 0 0-4.600 2.300 2.300 0 0 0 0 4.600z';
const EYEOFF = 'M2.500 10C5 6 7.300 4.800 10 4.800S15 6 17.500 10C15 14 12.700 15.200 10 15.200S5 14 2.500 10zM4 16L16 4';

/** A 28 px icon button inside a card. `eye` / `eyeoff` are the kit's icons the shared set does not carry. */
export function IconBtn({ n, label, onClick, style }: { n: 'eye' | 'eyeoff' | 'x'; label: string; onClick: () => void; style?: CSSProperties }) {
  return (
    <button type="button" aria-label={label} onClick={onClick} style={{ width: 28, height: 28, border: 0, borderRadius: 7, background: 'transparent', color: 'var(--mid)', display: 'grid', placeItems: 'center', padding: 0, flex: 'none', ...style }}>
      {n === 'x' ? <Icon n="x" s={14} /> : <svg aria-hidden="true" width={14} height={14} viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth={1.5} strokeLinecap="round" strokeLinejoin="round" style={{ display: 'block' }}><path d={n === 'eye' ? EYE : EYEOFF} /></svg>}
    </button>
  );
}

/** The host could not answer: say what happened and what to do. */
export function Trouble({ error, market }: { error: RpcError; market: Market }) {
  const gone = error.code === 'not_found';
  return <Note title={gone ? `${title(market)} is not on ${HERE} yet` : 'This could not be worked out'} tone={gone ? 'low' : 'dn'} action={gone ? <B2 kind="main" to="data/add">Get the data</B2> : undefined}>{gone ? 'Download its candles once and everything here runs on them.' : error.message}</Note>;
}

/**
 * Date marks under a chart: `[x, text]` for the bars in view. `steps` are hours between marks to try, shortest
 * first (the first that leaves `gap` pixels between marks wins). Bars shorter than an hour get hours and minutes.
 */
export function marks(t: ArrayLike<number>, n: number, v: [number, number], bw: number, gap: number, steps: number[], far = 0): [number, string][] {
  const out: [number, string][] = [];
  if (n < 2) return out;
  const ms = t[1] - t[0], X = (i: number) => (i - v[0] + 0.5) * bw, at = (i: number) => (i < n ? t[i] : t[n - 1] + (i - n + 1) * ms);
  const all = ms >= 36e5 ? steps : [0.25, 0.5, 1, 2, 4, 6, ...steps];
  const st = all.find((s) => s * 36e5 / ms * bw > gap) || all[all.length - 1] * 2;
  for (let i = Math.max(0, Math.floor(v[0])); i < Math.min(n + far, v[1]); i++) {
    const q = at(i);
    if (q % (st * 36e5) !== 0) continue;
    const d = new Date(q);
    out.push([X(i), ms < 36e5 && (d.getUTCHours() || d.getUTCMinutes()) ? p2(d.getUTCHours()) + ':' + p2(d.getUTCMinutes()) : dday(q)]);
  }
  return out;
}

/** The lowest and highest of thinned account lines, read every 12th bar as the kit does. */
export function range(zs: Thin[]): [number, number] {
  let lo = 1e9, hi = -1e9;
  for (const z of zs) z.y.forEach((q, k) => { if ((k * z.step) % 12 === 0) { lo = Math.min(lo, q); hi = Math.max(hi, q); } });
  return [lo, hi];
}

/** "$12k", "$7.5k": the money axis of the small account charts. */
export const kusd = (v: number) => '$' + (v / 1000).toFixed(v % 1000 ? 1 : 0) + 'k';
