// Ready made: twelve known sets of rules, each with its own result on this market. A click shows what every part
// does alone; "Open the rules" takes the set to the Rules screen.
import { useState } from 'react';
import { useApp } from '../../app';
import { ticks } from '../../chart/draw';
import { Surface } from '../../chart/Surface';
import { money } from '../../fmt';
import { go, Params } from '../../router';
import { rpc, RpcError, useRpc } from '../../rpc';
import { alpha, FONT, P } from '../../theme';
import { B2, Card, Pills } from '../../ui';
import { EX, Frame, kusd, range, Res, Screen, Thin, Trouble, usd } from './parts';

type Line = Res & { eq: Thin };
type Both = { all: Line; unseen: Line | null };
type SetRule = { id: string; way: string; lv: number; p: Record<string, number | string>; on: boolean; say: string; role: string; gate: boolean };
type OneSet = Both & { name: string; why: string; parts: string; rules: SetRule[]; vs_best: { all: number | null; unseen: number | null }; alone: (Both | null)[] };
type Answer = Frame & { made: { all: number; unseen: number }; sets: OneSet[] };
type Span = 'all' | 'unseen';

/** An account line across a box `w` wide: the thinned values, then the last one at the right edge. */
function line(g: CanvasRenderingContext2D, w: number, h: number, z: Thin, c: string, lw: number, lo: number, hi: number, fill?: boolean) {
  const X = (i: number) => i / (z.n - 1) * w, Y = (v: number) => 5 + (hi - v) / (hi - lo || 1) * (h - 10);
  g.beginPath();
  z.y.forEach((v, k) => { if (k) g.lineTo(X(k * z.step), Y(v)); else g.moveTo(0, Y(v)); });
  g.lineTo(w, Y(z.last));
  g.strokeStyle = c; g.lineWidth = lw; g.lineJoin = 'round'; g.stroke();
  if (fill) { g.lineTo(w, h); g.lineTo(0, h); g.fillStyle = alpha(c, 0.14); g.fill(); }
  return [X, Y] as const;
}

export default function Sets(_: { params: Params; query: URLSearchParams }) {
  const { state } = useApp(), m = state.settings.market;
  const sets = useRpc<Answer>('combine.sets', { market: m }, [m.venue, m.symbol, m.tf]);
  const [span, setSpan] = useState<Span>('all'), [pick, setPick] = useState(0), [fail, setFail] = useState<string | null>(null);
  const a = sets.data;
  if (sets.error) return <Screen on="sets"><Trouble error={sets.error} market={m} /></Screen>;
  if (!a) return <Screen on="sets" />;

  const has = a.sets.every((s) => s.unseen), sp: Span = has ? span : 'all';
  const res = (s: Both) => (sp === 'all' ? s.all : s.unseen!), tone = (v: number) => (v > 0 ? 'var(--up)' : 'var(--dn)'), ptone = (v: number) => (v > 0 ? P().up : P().dn);
  const order = a.sets.map((_s, i) => i).sort((x, y) => res(a.sets[y]).net - res(a.sets[x]).net), place = new Map(order.map((i, k) => [i, k]));
  const r = a.sets[pick], z = res(r), alone = r.alone.map((q) => (q ? res(q) : null)), df = sp === 'all' ? r.vs_best.all : r.vs_best.unseen;
  const tabs: [Span, string][] = [['all', `${Math.round(a.days.all)} days`], ['unseen', `Last ${Math.round(a.days.unseen)} days`]];
  const C = [EX.v, EX.t, 'var(--yel)'];
  const big = (g: CanvasRenderingContext2D, w: number, h: number) => {
    const p = P(), o = alone.filter(Boolean) as Line[], [lo, hi] = range([z.eq, ...o.map((q) => q.eq)]), W = w - 48, Y = (v: number) => 5 + (hi - v) / (hi - lo || 1) * (h - 10);
    g.font = '11px ' + FONT; g.textBaseline = 'middle'; g.fillStyle = p.low; g.strokeStyle = p.grid;
    for (const v of ticks(lo, hi, 3)) { const y = Math.round(Y(v)) + 0.5; g.beginPath(); g.moveTo(0, y); g.lineTo(W, y); g.stroke(); g.fillText(kusd(v), W + 8, y); }
    const cs = [EX.v, EX.t, p.yel];
    o.forEach((q, i) => line(g, W, h, q.eq, cs[i], 1.5, lo, hi));
    line(g, W, h, z.eq, p.ink, 2.6, lo, hi);
  };
  const open = () => {
    setFail(null);
    rpc('combine.save', { name: r.name, mode: 'all', rules: r.rules.map((q) => ({ id: q.id, way: q.way, lv: q.lv, p: q.p, on: true })) }).then(() => go('combine'), (e: RpcError) => setFail(e.message));
  };
  let k = 0;

  return (
    <Screen on="sets" right={<>
      <span style={{ fontSize: 15, whiteSpace: 'nowrap', color: 'var(--mid)' }}><span style={{ color: 'var(--ink)', fontWeight: 650 }}>{sp === 'all' ? a.made.all : a.made.unseen} of {a.sets.length}</span> made money</span>
      {has ? <Pills<Span> list={tabs} value={sp} onChange={setSpan} label="Which days" /> : null}
    </>}>
      <div style={{ flex: 1, minHeight: 0, display: 'grid', gridTemplateColumns: 'minmax(0,1fr) 404px', gap: 8 }}>
        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(3,minmax(0,1fr))', gridTemplateRows: 'repeat(4,minmax(0,1fr))', gap: 8, minHeight: 0 }}>
          {a.sets.map((s, i) => {
            const q = res(s);
            return (
              <button key={s.name} type="button" aria-pressed={i === pick} onClick={() => setPick(i)} style={{ order: place.get(i), border: 0, borderRadius: 12, background: 'var(--pan)', color: 'var(--ink)', textAlign: 'left', font: '500 13px/1.3 var(--font)', padding: '12px 0 0', display: 'flex', flexDirection: 'column', minWidth: 0, minHeight: 0, overflow: 'hidden', boxShadow: i === pick ? 'inset 0 0 0 2px var(--ink)' : 'none' }}>
                <span style={{ display: 'block', padding: '0 16px', fontSize: 15, fontWeight: 650, letterSpacing: '-.015em', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis', width: '100%', boxSizing: 'border-box' }}>{s.name}</span>
                <span style={{ display: 'block', padding: '2px 16px 0', fontSize: 12.5, color: 'var(--mid)', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis', width: '100%', boxSizing: 'border-box' }}>{s.parts}</span>
                <span style={{ display: 'flex', alignItems: 'baseline', gap: 9, padding: '7px 16px 0' }}>
                  <span style={{ fontSize: 29, lineHeight: 1.05, fontWeight: 650, letterSpacing: '-.04em', fontVariantNumeric: 'tabular-nums', color: tone(q.net) }}>{usd(q.net)}</span>
                  <span style={{ fontSize: 12.5, color: 'var(--mid)' }}>{q.n.toLocaleString('en-US')} trades</span>
                </span>
                <span style={{ display: 'block', flex: 1, minHeight: 0, width: '100%', marginTop: 6 }}>
                  <Surface aria-hidden="true" paint={(g, w, h) => {
                    const p = P(), [lo, hi] = range([q.eq]), [X, Y] = line(g, w, h, q.eq, ptone(q.net), 1.8, lo, hi, true);
                    g.strokeStyle = alpha(p.low, 0.6); g.setLineDash([2, 3]); g.lineWidth = 1; g.beginPath(); g.moveTo(0, Y(a.cap)); g.lineTo(w, Y(a.cap)); g.stroke(); g.setLineDash([]);
                    if (sp === 'all' && a.split < a.i1) { const x = Math.round(X(a.split - a.i0)) + 0.5; g.strokeStyle = p.ln; g.beginPath(); g.moveTo(x, 0); g.lineTo(x, h); g.stroke(); }
                  }} />
                </span>
              </button>
            );
          })}
        </div>
        <aside style={{ minHeight: 0, display: 'flex', flexDirection: 'column', gap: 8 }}>
          <div style={{ borderRadius: 12, background: tone(z.net), color: 'var(--inkon)', padding: '16px 20px 16px', flex: 'none' }}>
            <div style={{ fontSize: 19, fontWeight: 650, letterSpacing: '-.025em' }}>{r.name}</div>
            <div style={{ fontSize: 62, lineHeight: 1, fontWeight: 650, letterSpacing: '-.055em', margin: '10px 0 8px' }}>{usd(z.net)}</div>
            <div style={{ display: 'flex', gap: 16, fontSize: 14, fontWeight: 600 }}><span>{z.n.toLocaleString('en-US')} trades</span><span>{Math.round(z.win * 100)}% won</span></div>
          </div>
          <Card style={{ flex: 1, minHeight: 0 }}>
            <div style={{ padding: '14px 18px 8px', fontSize: 14, lineHeight: 1.4, color: 'var(--mid)', minHeight: 40 }}>{r.why}</div>
            <div style={{ padding: '0 18px' }}>
              {r.rules.map((q, i) => {
                const one = alone[i], c = one ? C[k++] : 'var(--low)';
                return (
                  <div key={i} style={{ display: 'flex', alignItems: 'center', gap: 10, height: 46, borderTop: '1px solid var(--ln)' }}>
                    <span style={{ width: 10, height: 10, borderRadius: '50%', background: c, flex: 'none' }} />
                    <span style={{ flex: 1, minWidth: 0 }}>
                      <span style={{ display: 'block', fontSize: 14, fontWeight: 650, whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>{q.say}</span>
                      <span style={{ display: 'block', fontSize: 12.5, color: 'var(--mid)' }}>{q.role}</span>
                    </span>
                    <span style={{ fontSize: one ? 17 : 13, fontWeight: one ? 650 : 500, color: one ? tone(one.net) : 'var(--mid)', whiteSpace: 'nowrap' }}>{one ? usd(one.net) : 'Only filters'}</span>
                  </div>
                );
              })}
            </div>
            <div style={{ borderTop: '1px solid var(--ln)', padding: '12px 18px 6px', fontSize: 15, fontWeight: 650, color: fail ? 'var(--dn)' : df === null ? 'var(--mid)' : df > 0 ? 'var(--up)' : 'var(--dn)' }}>
              {fail || (df === null ? '' : df > 0 ? `${usd(df)} better than its best part` : `${money(-df, 0, false)} worse than its best part`)}
            </div>
            <div style={{ flex: 1, minHeight: 0, padding: '4px 10px 10px 18px' }}><Surface paint={big} label="The set in white, each part alone in colour" /></div>
          </Card>
          <B2 kind="main" h={50} style={{ width: '100%', justifyContent: 'center', fontSize: 16, flex: 'none' }} onClick={open}>Open the rules</B2>
        </aside>
      </div>
    </Screen>
  );
}
