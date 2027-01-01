// The nine indicators that read the order book, drawn over a recorded stretch (`live.ind`). Three sit on the
// price over the heat map (Book heatmap, Walls, Trade bubbles); six have a pane of their own. The host computes
// every series (`truefill_core::book`); this file draws tiles.
import { useEffect, useMemo, useRef, useState } from 'react';
import { p2, price, recording, short, Stuck } from '../fmt';
import { Market, rpc } from '../rpc';
import { alpha, P } from '../theme';
import { B2, Named, Note, tidy } from '../ui';
import { Bars, fixPlots, nums, pane, Plot } from './draw';
import { Surface } from './Surface';

export type BookItem = { id: string; name: string; label: string; about: string; unit: string; own: boolean; heat: number | null; rg: [number, number] | null; lv: number[]; value: number | null; lean: number; plots: Plot[] };
export type BookAnswer = {
  empty?: boolean; on: boolean; /** it is on and nothing is written, since when and why */ stuck?: Stuck | null; venue: string; symbol: string; t0: number; t1: number; cols: number; t: number[]; mid: (number | null)[]; last: number | null;
  heat: { rows: number; cols: number; lo: number; tick: number; cells: number[] }; bubbles: { t: number; price: number; size: number; side: number }[]; trades: number; list: BookItem[];
};

const VENUE: Record<string, string> = { lighter: 'Lighter', hyperliquid: 'Hyperliquid', binance: 'Binance', okx: 'OKX', kuru: 'Kuru', file: 'Imported' };
const clock = (t: number) => { const d = new Date(t); return p2(d.getUTCHours()) + ':' + p2(d.getUTCMinutes()) + ':' + p2(d.getUTCSeconds()); };
const rgb = (c: string) => [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16));

/** The heat map as a picture, one pixel a cell, see-through where nothing rests. */
function heatOf(h: BookAnswer['heat']): HTMLCanvasElement {
  const pal = P(), c = document.createElement('canvas');
  c.width = h.cols; c.height = h.rows;
  const g = c.getContext('2d')!, im = g.createImageData(h.cols, h.rows), U = rgb(pal.up), D = rgb(pal.dn);
  for (let r = 0; r < h.rows; r++) for (let x = 0; x < h.cols; x++) {
    const v = h.cells[r * h.cols + x], k = ((h.rows - 1 - r) * h.cols + x) * 4, C = v > 0 ? D : U;
    im.data[k] = C[0]; im.data[k + 1] = C[1]; im.data[k + 2] = C[2]; im.data[k + 3] = Math.min(255, Math.abs(v) * 1.15);
  }
  g.putImageData(im, 0, 0);
  return c;
}

/** The value at the top right of a tile, as text. */
export function bookValue(x: BookItem): string {
  const v = x.value;
  if (v === null) return '';
  if (x.id === 'heat' || x.id === 'walls') return price(v);
  if (x.id === 'bub') return String(Math.round(v));
  if (x.id === 'dep') return short(v);
  return (Math.abs(v) >= 100 ? v.toFixed(1) : Math.abs(v) >= 10 ? v.toFixed(2) : v.toFixed(3)) + x.unit;
}

/** One of the nine, drawn. */
export function BookChart({ a, x, heat }: { a: BookAnswer; x: BookItem; heat: HTMLCanvasElement }) {
  const bars = useMemo<Bars>(() => { const m = nums(a.mid); return { n: m.length, t: a.t, o: m, h: m, l: m, c: m, line: true }; }, [a]);
  const plots = useMemo(() => fixPlots(JSON.parse(JSON.stringify(x.plots))), [x]);
  return (
    <Surface label={`${x.label}: ${x.about}`} paint={(g, w, h) => {
      const pal = P(), n = bars.n, v: [number, number] = [0, n];
      if (x.own) { pane(g, [0, 6, w, h - 12], bars, plots, v, { own: true, rg: x.rg, lv: x.lv.length ? x.lv : null }); return; }
      // on the price: the heat map under the mid line, the range is the map's
      const lo = a.heat.lo, hi = lo + a.heat.rows * a.heat.tick;
      g.save(); g.globalAlpha = x.heat ?? 1; g.imageSmoothingEnabled = false; g.drawImage(heat, 0, 0, a.heat.cols, a.heat.rows, 0, 0, w, h); g.restore();
      const out = pane(g, [0, 0, w, h], bars, plots, v, { rg: [lo, hi], pad: 0 });
      if (x.id === 'bub') {
        const big = a.bubbles.reduce((m, q) => Math.max(m, q.size), 1e-9), X = (t: number) => ((t - a.t0) / (a.t1 - a.t0)) * w;
        for (const q of a.bubbles) { g.beginPath(); g.arc(X(q.t), out.Y(q.price), 1.5 + 9 * Math.sqrt(q.size / big), 0, 7); g.fillStyle = alpha(q.side > 0 ? pal.up : pal.dn, 0.85); g.fill(); g.strokeStyle = pal.well; g.lineWidth = 1; g.stroke(); }
      }
    }} />
  );
}

/** The newest recorded stretch of a market's order book, asked again every few seconds while it is being recorded. */
export function useBookInd(m: Market, every = 5000) {
  const [a, setA] = useState<BookAnswer | null>(null), [err, setErr] = useState<string | null>(null), on = useRef(false);
  const key = m.venue + '/' + m.symbol, market = { venue: m.venue, symbol: m.symbol, tf: m.tf };
  const load = () => rpc<BookAnswer>('live.ind', { market, cols: 400, rows: 120 }).then((x) => { on.current = x.on; setA(x); setErr(null); }, (e) => setErr(e.message));
  useEffect(() => {
    setA(null); setErr(null);
    void load();
    const id = window.setInterval(() => { if (on.current && !document.hidden) void load(); }, every);
    return () => window.clearInterval(id);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, every]);
  const record = async (yes: boolean) => { try { await rpc('live.record', { market, on: yes }); on.current = yes; await load(); } catch (e) { setErr((e as Error).message); } };
  return { a, err, record };
}

/** The wall of the nine: a 3 by 3 grid, or what to do when nothing is recorded yet. */
export function BookWall({ market }: { market: Market }) {
  const { a, err, record } = useBookInd(market);
  const heat = useMemo(() => (a && !a.empty ? heatOf(a.heat) : null), [a]);
  const venue = VENUE[market.venue] || market.venue;
  if (err && !a) return <Note title="The order book could not be read" tone="dn">{err}</Note>;
  if (!a) return <div style={{ flex: 1 }} />;
  const at = recording(a);
  if (a.empty || !heat) {
    return (
      <Note title={a.on ? <Named s={market.symbol} z={20} gap={8}>{at.not ? 'Not recording' : 'Recording'} {tidy(market.symbol)} on {venue}</Named> : 'These nine read the order book'} tone={at.not ? 'dn' : undefined}
        action={a.on ? undefined : <B2 kind="main" icon="layers" onClick={() => void record(true)}>Record {tidy(market.symbol)} on {venue}</B2>}>
        {a.on ? at.title || 'The book appears here in a few seconds.' : `Candles do not hold the order book. Record ${tidy(market.symbol)}'s book and these draw on it, a few looks a second. Recording runs while Truefill is open.`}
      </Note>
    );
  }
  return (
    <div style={{ flex: 1, minHeight: 0, display: 'flex', flexDirection: 'column', gap: 8 }}>
      <div style={{ flex: 'none', display: 'flex', alignItems: 'center', gap: 10, padding: '0 4px', fontSize: 12.5, color: 'var(--mid)' }}>
        <span aria-hidden="true" style={{ width: 7, height: 7, borderRadius: 4, background: at.dot ? 'var(--tr)' : 'var(--low)' }} />
        <Named s={market.symbol} z={16}>{tidy(market.symbol)} on {venue}, {clock(a.t0)} to {clock(a.t1)} UTC{a.on ? '' : ', recording is off'}{at.not ? <span title={at.title} style={{ color: 'var(--dn)', fontWeight: 600 }}>, not recording {at.not}</span> : null}</Named>
        <span style={{ flex: 1 }} />
        {a.last === null ? null : <span style={{ color: 'var(--ink)', fontWeight: 650, fontSize: 15 }}>{price(a.last)}</span>}
        <B2 kind="ghost" h={28} onClick={() => void record(!a.on)}>{a.on ? 'Stop recording' : 'Record'}</B2>
      </div>
      <div style={{ flex: 1, minHeight: 0, display: 'grid', gridTemplateColumns: 'repeat(3, minmax(0,1fr))', gridTemplateRows: 'repeat(3, minmax(0,1fr))', gap: 8 }}>
        {a.list.map((x) => (
          <section key={x.id} title={x.about} style={{ borderRadius: 10, background: 'var(--pan)', minWidth: 0, minHeight: 0, overflow: 'hidden', display: 'flex', flexDirection: 'column' }}>
            <header style={{ flex: 'none', height: 40, display: 'flex', alignItems: 'center', justifyContent: 'space-between', padding: '0 14px', fontSize: 13 }}>
              <span style={{ fontWeight: 650 }}>{x.label}</span>
              <span style={{ fontWeight: 600, color: x.lean > 0 ? 'var(--up)' : x.lean < 0 ? 'var(--dn)' : 'var(--mid)' }}>{bookValue(x)}</span>
            </header>
            <div style={{ flex: 1, minHeight: 0 }}><BookChart a={a} x={x} heat={heat} /></div>
          </section>
        ))}
      </div>
    </div>
  );
}
