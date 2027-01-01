// Vote: every indicator that has a direction gets one vote on every bar. The share that says up under the price,
// a tile for each voter (click one to leave it out), and what the price did a day after each level of agreement.
import { useEffect, useMemo, useRef, useState } from 'react';
import { useApp } from '../../app';
import { Bars, nums, pane, PaneOut, ticks } from '../../chart/draw';
import { pt, Surface } from '../../chart/Surface';
import { dtime } from '../../fmt';
import { go, Params } from '../../router';
import { Market, rpc, useRpc } from '../../rpc';
import { FONT, P } from '../../theme';
import { B2, Card, Named, Pills, tidy } from '../../ui';
import { openMarket } from '../chart/open';
import { marks, px, Screen, Trouble } from './parts';

type Voter = { id: string; name: string; group: string; out: boolean; v: number[] };
type Follow = { from: number; n: number; up: number; move: number };
type Answer = {
  market: Market; tf: string; hours: number; from: number; n: number; total: number; step: number; t: number[]; o: number[]; h: number[]; l: number[]; c: number[];
  voters: Voter[]; share: number[]; up: number[]; down: number[]; follow: Follow[]; later: number; days: number; unseen_days: number;
  /** "Tell me at 80%": on for this market on these bars, true on the newest bar, the level (`cmd/tell.rs`). */
  alert: { on: boolean; now: boolean; level: number };
};
type Tf = 'H1' | 'H4' | 'D1';

const GROUPS: [string, string][] = [['avg', 'Averages'], ['trend', 'Trend'], ['mom', 'Momentum'], ['vol', 'Volatility'], ['flow', 'Volume'], ['lev', 'Levels'], ['perp', 'Perps']];
/** The names short enough for a tile (the kit's list). Any other indicator keeps its own name. */
const SHORT: Record<string, string> = {
  ama: 'AMA', adx: 'ADX', adxw: 'ADX Wilder', dema: 'DEMA', tema: 'TEMA', frama: 'FRAMA', vidya: 'VIDYA', cci: 'CCI', cho: 'Chaikin', osma: 'OsMA', obv: 'OBV', rvi: 'RVI', mfi: 'MFI', ad: 'Acc/Dist',
  smma: 'Smoothed', lwma: 'Weighted', zlema: 'Zero lag', t3: 'T3', alma: 'Arnaud', vwma: 'Volume avg', lsma: 'Least sq.', mcg: 'McGinley', trima: 'Triangular', mdn: 'Median', cross: 'Two averages', psar: 'SAR',
  aroono: 'Aroon osc.', slope: 'Slope', chand: 'Chandelier', cks: 'Chande Kroll', stc: 'Schaff', rwi: 'Random walk', ha: 'Heikin', srsi: 'Stoch RSI', cmo: 'Chande', ppo: 'Percent price', kst: 'Know sure', fish: 'Fisher',
  crsi: 'Connors', bb: 'Bollinger', bbp: '%B', kelt: 'Keltner', donch: 'Donchian', starc: 'Starc', rvol: 'Rel. vol.', cmf: 'Money flow 2', vwapb: 'VWAP bands', pvt: 'Price volume', emv: 'Ease', nvi: 'Negative', pvi: 'Positive',
  piv: 'Pivots', pfib: 'Fib pivots', pcam: 'Camarilla', pwood: 'Woodie', pday: 'Yesterday', pweek: 'Last week', orng: 'Opening', sma: 'Simple', ema: 'Exponential', super: 'Supertrend', uo: 'Ultimate', tsi: 'True strength',
  roc: 'Rate', mom: 'Momentum', sqz: 'Squeeze',
};

export default function Vote({ query }: { params: Params; query: URLSearchParams }) {
  const { state, set } = useApp(), m = state.settings.market;
  const asked = query.get('tf');
  const [tf, setTf] = useState<Tf>(asked === 'H4' || asked === 'D1' ? asked : 'H1'), [out, setOut] = useState<string[]>([]), [hov, setHov] = useState<number | null>(null);
  // a line of the bell names its market: open it here, then drop the names from the address
  const qv = query.get('venue'), qs = query.get('symbol');
  useEffect(() => {
    if (!qv || !qs) return;
    const there = () => go('combine/vote', true);
    if (asked === 'H1' || asked === 'H4' || asked === 'D1') setTf(asked);
    // the vote is taken on the market's hours, so that is the timeframe it opens on
    if (qv === m.venue && qs === m.symbol) there();
    else void set(openMarket(state.settings.chart as any, m, { venue: qv, symbol: qs, tf: '1h' }, 'replace')).then(there, there);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [qv, qs]);
  const vote = useRpc<Answer>('combine.vote', { market: m, tf, out }, [tf, out.join(','), m.venue, m.symbol]);
  const [a, setA] = useState<Answer | null>(null), [fail, setFail] = useState<string | null>(null), G = useRef<PaneOut | null>(null);
  useEffect(() => { if (vote.data) { setA(vote.data); setHov(null); } }, [vote.data]);
  useEffect(() => { setA(null); setOut([]); setFail(null); }, [m.venue, m.symbol]);
  const d: Bars | null = useMemo(() => (a ? { n: a.n, t: a.t, o: nums(a.o), h: nums(a.h), l: nums(a.l), c: nums(a.c) } : null), [a]);
  if (vote.error && !a) return <Screen on="vote"><Trouble error={vote.error} market={{ ...m, tf: '1h' }} /></Screen>;
  const pills = <Pills list={['H1', 'H4', 'D1'] as const} value={tf} onChange={setTf} label="Bars the vote is taken on" />;
  const al = a && vote.data && vote.data.tf === tf ? vote.data.alert : null;
  const tell = async () => { if (!al) return; setFail(null); try { await rpc('combine.alert', { market: m, tf, out, on: !al.on }); } catch (e) { setFail((e as Error).message || String(e)); } vote.reload(); };
  const tabs = <>{fail ? <span role="alert" title={fail} style={{ fontSize: 13, color: 'var(--dn)', maxWidth: 420, whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>{fail}</span> : null}{al ? <B2 kind={al.on ? 'plain' : 'main'} icon="bell" onClick={() => void tell()} title={al.on ? 'Turn it off' : `One line in the bell when ${al.level}% of those that vote say the same`}>{al.on ? (al.now ? 'On, and true now' : `On, over ${al.level}%`) : `Tell me at ${al.level}%`}</B2> : null}{pills}</>;
  if (!a || !d) return <Screen on="vote" right={tabs} />;

  const i = hov !== null && hov < a.n ? hov : a.n - 1, u = a.up[i], w = a.down[i], dn = w > u;
  const left = new Set(out);
  const chart = (g: CanvasRenderingContext2D, wd: number, h: number) => {
    const p = P(), ax = 52, v: [number, number] = [0, a.n + 2], W = wd - ax, H = h * 0.6, bw = W / (v[1] - v[0]), X = (k: number) => (k - v[0] + 0.5) * bw;
    g.fillStyle = p.well; g.fillRect(0, 0, wd, h);
    const tk = marks(a.t, a.n, v, bw, 80, [24, 48, 96, 168, 336, 720]);
    const M = pane(g, [0, 0, W, H], d, [], v, { grid: 1, vert: tk.map((q) => Math.round(q[0]) + 0.5) });
    G.current = M;
    g.font = '11px ' + FONT; g.textAlign = 'left'; g.textBaseline = 'middle'; g.fillStyle = p.low;
    for (const q of ticks(M.lo, M.hi, 4)) { const y = M.Y(q); if (y > 9 && y < H - 8) g.fillText(String(+q.toFixed(Math.abs(q) >= 1 ? 2 : 5)), W + 8, y); }
    const y0 = H + 8, hh = h - y0 - 22, Y = (q: number) => y0 + (100 - q) / 100 * hh;
    for (let k = 0; k < a.n; k++) {
      const x = X(k) - bw / 2, q = Y(a.share[k]), z = Math.max(1, bw - (bw > 3 ? 0.8 : -0.4));
      g.fillStyle = p.up; g.fillRect(x, q, z, y0 + hh - q);
      g.fillStyle = p.dn; g.fillRect(x, y0, z, q - y0);
    }
    g.strokeStyle = p.app; g.lineWidth = 1.5; g.beginPath(); g.moveTo(0, Math.round(Y(50)) + 0.5); g.lineTo(W, Math.round(Y(50)) + 0.5); g.stroke();
    g.fillStyle = p.low; g.fillText('All up', W + 8, y0 + 8); g.fillText('Half', W + 8, Y(50)); g.fillText('None', W + 8, y0 + hh - 8);
    g.textAlign = 'center';
    for (const [x, t] of tk) if (x > 24 && x < W - 24) g.fillText(t, x, h - 10);
    if (hov !== null) { const x = X(hov); g.strokeStyle = p.ink; g.lineWidth = 1; g.beginPath(); g.moveTo(x, 0); g.lineTo(x, y0 + hh); g.stroke(); }
  };
  const follow = (g: CanvasRenderingContext2D, wd: number, h: number) => {
    const p = P(), F = a.follow, n = F.length, bw = wd / n, H = h - 22, mid = H / 2, k = (mid - 24) / 6;
    g.textAlign = 'center'; g.textBaseline = 'middle'; g.fillStyle = p.rai;
    F.forEach((_b, j) => { g.beginPath(); g.roundRect(j * bw + 2, 4, bw - 4, H - 8, 6); g.fill(); });
    F.forEach((b, j) => {
      if (!b.n) return;
      const v = b.up - 50, x = j * bw + 2, l = Math.max(-mid + 26, Math.min(mid - 26, v * k));
      g.fillStyle = v > 0 ? p.up : p.dn; g.beginPath(); g.roundRect(x, l > 0 ? mid - l : mid, bw - 4, Math.max(2, Math.abs(l)), 4); g.fill();
      g.fillStyle = p.ink; g.font = '650 12.5px ' + FONT; g.fillText(Math.round(b.up) + '%', x + bw / 2 - 2, l > 0 ? mid - l - 10 : mid - l + 11);
    });
    g.fillStyle = p.low; g.font = '11px ' + FONT;
    F.forEach((b, j) => g.fillText(String(b.from), j * bw + bw / 2, h - 8));
    g.strokeStyle = p.ink; g.lineWidth = 1.5; g.beginPath(); g.moveTo(0, Math.round(mid) + 0.5); g.lineTo(wd, Math.round(mid) + 0.5); g.stroke();
  };
  const groups = GROUPS.map(([k, t]) => [t, a.voters.filter((x) => x.group === k)] as const).filter((q) => q[1].length);
  const rest = a.voters.filter((x) => !GROUPS.some((q) => q[0] === x.group));
  const later = a.later === 24 ? 'a day later' : `${a.later} hours later`;

  return (
    <Screen on="vote" right={tabs}>
      <div style={{ flex: 1, minHeight: 0, display: 'grid', gridTemplateColumns: '372px minmax(0,1fr) 396px', gridTemplateRows: 'minmax(0,1fr) 380px', gap: 8 }}>
        <div style={{ borderRadius: 12, background: u === w ? 'var(--ln)' : dn ? 'var(--dn)' : 'var(--up)', color: u === w ? 'var(--ink)' : 'var(--inkon)', padding: '16px 20px', display: 'flex', flexDirection: 'column', justifyContent: 'space-between', minHeight: 0, overflow: 'hidden' }}>
          <div style={{ display: 'flex', justifyContent: 'space-between', fontSize: 15, fontWeight: 600 }}><span>{hov === null ? 'Now' : dtime(a.t[i])}</span><Named s={m.symbol} z={16}>{tidy(m.symbol)} {px(a.c[i])}</Named></div>
          <div>
            <div style={{ display: 'flex', alignItems: 'baseline', gap: 12 }}>
              <span style={{ fontSize: 104, lineHeight: 0.86, fontWeight: 650, letterSpacing: '-.065em' }}>{Math.max(u, w)}</span>
              <span style={{ fontSize: 30, fontWeight: 650, letterSpacing: '-.035em' }}>{dn ? 'say down' : 'say up'}</span>
            </div>
            <div style={{ display: 'flex', justifyContent: 'space-between', fontSize: 14, fontWeight: 600, marginTop: 16 }}><span>{dn ? `${u} say up` : `${w} say down`}</span><span>{out.length ? `${a.voters.length - out.length} of ` : ''}{a.voters.length} indicators</span></div>
            <div style={{ height: 8, borderRadius: 4, background: 'color-mix(in srgb, currentColor 20%, transparent)', marginTop: 8, overflow: 'hidden' }}><div style={{ height: '100%', width: a.share[i] + '%', background: 'currentColor', borderRadius: 4 }} /></div>
          </div>
        </div>
        <div style={{ gridColumn: 'span 2', display: 'flex', minWidth: 0, minHeight: 0 }}>
          <Card style={{ flex: 1 }}>
            <Surface paint={chart} label={`Price, and how many indicators say up on every ${a.hours === 1 ? 'hour' : 'bar'}`} style={{ cursor: 'crosshair' }}
              onPointerMove={(e) => { const g = G.current; if (!g) return; const k = g.at(pt(e.currentTarget, e)[0]); setHov(k >= 0 && k < a.n ? k : null); }}
              onPointerLeave={() => setHov(null)} />
          </Card>
        </div>
        <div style={{ gridColumn: 'span 2', display: 'flex', minWidth: 0, minHeight: 0 }}>
          <Card style={{ flex: 1 }}>
            <div className="scroll" style={{ flex: 1, minHeight: 0, display: 'flex', flexDirection: 'column', justifyContent: 'space-between', gap: 6, padding: '14px 16px 14px 18px', overflowY: 'auto' }}>
              {[...groups, ...(rest.length ? [['Other', rest] as const] : [])].map(([t, list]) => (
                <div key={t} style={{ display: 'flex', gap: 8, alignItems: 'flex-start' }}>
                  <span style={{ width: 76, flex: 'none', fontSize: 13, lineHeight: '26px', fontWeight: 650 }}>{t}</span>
                  <div style={{ flex: 1, display: 'flex', flexWrap: 'wrap', gap: 4 }}>
                    {list.map((x) => {
                      const off = left.has(x.id), v = off ? 0 : x.v[i];
                      return <button key={x.id} type="button" title={x.name} aria-pressed={!off} onClick={() => setOut(off ? out.filter((q) => q !== x.id) : [...out, x.id])}
                        style={{ height: 26, padding: '0 9px', border: 0, borderRadius: 6, background: v > 0 ? 'var(--up)' : v < 0 ? 'var(--dn)' : 'var(--rai)', color: v ? 'var(--inkon)' : 'var(--low)', font: '600 12px/1 var(--font)', whiteSpace: 'nowrap', textDecoration: off ? 'line-through' : 'none' }}>{SHORT[x.id] || x.name}</button>;
                    })}
                  </div>
                </div>
              ))}
            </div>
          </Card>
        </div>
        <Card>
          <div style={{ padding: '14px 18px 4px' }}>
            <div style={{ fontSize: 19, lineHeight: 1.2, fontWeight: 650, letterSpacing: '-.025em' }}>Agreement is not a forecast</div>
            <div style={{ fontSize: 13.5, lineHeight: 1.4, color: 'var(--mid)', marginTop: 5 }}>How often {tidy(m.symbol)} was higher {later}, by how many said up on H1 bars. {`${Math.round(a.days)} days${a.unseen_days > 0 ? ', without the unseen ones' : ''}.${out.length ? ' All indicators counted.' : ''}`}</div>
          </div>
          <div style={{ flex: 1, minHeight: 0, padding: '0 14px 8px' }}><Surface paint={follow} label={`Share of hours with a higher price ${later}, for each tenth of the vote`} /></div>
          <div style={{ padding: '0 18px 12px', fontSize: 12, color: 'var(--mid)' }}>Percent saying up, of those that vote</div>
        </Card>
      </div>
    </Screen>
  );
}
