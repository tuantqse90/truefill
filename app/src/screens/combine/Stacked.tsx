// Stacked: an indicator does not have to read price. Each layer reads the one under it. Layers on the left, the
// chart with every layer under the one it reads, six ready stacks under it, and the line of Python it makes.
import { useEffect, useMemo, useRef, useState } from 'react';
import { useApp } from '../../app';
import { Bars, fixPlots, nums, pane, PaneOut, Plot, ticks } from '../../chart/draw';
import { pt, Surface, SurfaceHandle } from '../../chart/Surface';
import { clamp, short } from '../../fmt';
import { useChartList } from '../ind/shared';
import { go, Params } from '../../router';
import { Market, useRpc } from '../../rpc';
import { FONT, P } from '../../theme';
import { B2, Card, Coin, useDebounced } from '../../ui';
import { EX, IconBtn, marks, px, Row, Screen, Slide, title, Trouble } from './parts';

type Layer = { id: string; p?: Record<string, number | string> };
type PaneIn = { price: boolean; range: [number, number] | null; levels: number[]; layers: number[]; plots: Plot[] };
type LayerOut = { id: string; name: string; own: boolean; label: string; unit: string; reads: string; params: Slide[]; p: Record<string, number | string>; value: (number | null)[] };
type Answer = { market: Market; from: number; n: number; total: number; step: number; t: number[]; o: number[]; h: number[]; l: number[]; c: number[]; panes: PaneIn[]; layers: LayerOut[]; py: string; what: string };
type Ready = { market: Market; from: number; n: number; t: number[]; o: number[]; h: number[]; l: number[]; c: number[]; sets: { title: string; layers: Layer[]; pane: PaneIn }[] };

/** What can be put on top, in the kit's words. */
const MORE: [string, string][] = [['ema', 'Average'], ['bb', 'Bollinger'], ['rsi', 'RSI'], ['macd', 'MACD'], ['donch', 'Donchian'], ['roc', 'Speed'], ['lsma', 'Least squares']];
const START: Layer[] = [{ id: 'rsi' }, { id: 'bb' }];
const bars = (a: { n: number; t: number[]; o: number[]; h: number[]; l: number[]; c: number[] }): Bars => ({ n: a.n, t: a.t, o: nums(a.o), h: nums(a.h), l: nums(a.l), c: nums(a.c) });

export default function Stacked(_: { params: Params; query: URLSearchParams }) {
  const { state } = useApp(), m = state.settings.market, { list, put } = useChartList();
  const [L, setL] = useState<Layer[]>(START), [act, setAct] = useState(0), [busy, setBusy] = useState(false), [fail, setFail] = useState<string | null>(null);
  const ask = useDebounced(L, 60), key = JSON.stringify(ask);
  const stack = useRpc<Answer>('combine.stack', { market: m, layers: ask, last: 1200 }, [key, m.venue, m.symbol, m.tf]);
  const ready = useRpc<Ready>('combine.stack_sets', { market: m }, [m.venue, m.symbol, m.tf]);
  const [a, setA] = useState<Answer | null>(null);
  useEffect(() => { if (stack.data) setA(stack.data); }, [stack.data]);
  const d = useMemo(() => (a ? bars(a) : null), [a]);
  const panes = useMemo(() => (a ? a.panes.map((q) => ({ ...q, plots: fixPlots(q.plots) })) : []), [a]);
  const small = useMemo(() => (ready.data ? { d: bars(ready.data), sets: ready.data.sets.map((s) => ({ ...s, pane: { ...s.pane, plots: fixPlots(s.pane.plots) } })) } : null), [ready.data]);
  const view = useRef({ n: 200, to: 0 }), hov = useRef<[number, number] | null>(null), drag = useRef<[number, number] | null>(null), G = useRef<PaneOut | null>(null), chart = useRef<SurfaceHandle>(null), box = useRef<HTMLDivElement>(null);
  const total = a ? a.n : 0;
  useEffect(() => { if (total) view.current = { n: Math.min(200, total), to: total + 6 }; }, [total, m.venue, m.symbol, m.tf]);

  if (stack.error && !a) return <Screen on="stack"><Trouble error={stack.error} market={m} /></Screen>;

  const paint = (g: CanvasRenderingContext2D, w: number, h: number) => {
    const p = P();
    g.fillStyle = p.well; g.fillRect(0, 0, w, h);
    if (!a || !d || !panes.length) return;
    const vw = view.current, v: [number, number] = [vw.to - vw.n, vw.to], ax = 58, W = w - ax, bt = 22, k = panes.length, H0 = (h - bt) * (k === 1 ? 1 : k === 2 ? 0.46 : 0.38), hh = (h - bt - H0) / Math.max(1, k - 1), bw = W / (v[1] - v[0]);
    const tk = marks(a.t, a.n, v, bw, 84, [12, 24, 48, 96, 168, 336, 720], 20), vert = tk.map((q) => Math.round(q[0]) + 0.5);
    const geo = panes.map((q, j) => {
      const y = j ? H0 + (j - 1) * hh : 0, H = j ? hh : H0;
      const R = pane(g, [0, y + (j ? 30 : 0), W, H - (j ? 36 : 0)], d, q.plots, v, { own: !q.price, rg: q.range || undefined, lv: q.price ? undefined : q.levels, vert, grid: 1, pad: 0.08, head: q.price ? 1.6 : 1, fade: 0.8, thin: 1.15 });
      if (j) { g.strokeStyle = p.ln; g.lineWidth = 1; g.beginPath(); g.moveTo(0, Math.round(y) + 0.5); g.lineTo(w, Math.round(y) + 0.5); g.stroke(); }
      g.font = '11px ' + FONT; g.textAlign = 'left'; g.textBaseline = 'middle'; g.fillStyle = p.low;
      for (const t of ticks(R.lo, R.hi, Math.max(2, H / 62))) { const yy = R.Y(t); if (yy > y + 10 && yy < y + H - 8) g.fillText(short(t).replace(/\.0+$/, ''), W + 8, yy); }
      return { ...R, y };
    });
    G.current = geo[0];
    g.strokeStyle = p.ln; g.beginPath(); g.moveTo(0, h - bt + 0.5); g.lineTo(w, h - bt + 0.5); g.stroke();
    g.textAlign = 'center'; g.fillStyle = p.low;
    for (const [x, t] of tk) if (x > 24 && x < W - 24) g.fillText(t, x, h - bt / 2);
    const on = hov.current && hov.current[0] < W, i = on ? clamp(geo[0].at(hov.current![0]), 0, a.n - 1) : a.n - 1;
    if (on) { const x = geo[0].X(i); g.strokeStyle = p.low; g.lineWidth = 1; g.setLineDash([3, 3]); g.beginPath(); g.moveTo(x, 0); g.lineTo(x, h - bt); g.stroke(); g.setLineDash([]); }
    g.textAlign = 'left'; g.textBaseline = 'middle';
    panes.forEach((q, j) => {
      let x = 14;
      const say = (t: string, c: string, b?: boolean) => { g.font = `${b ? 650 : 500} 14px ` + FONT; g.fillStyle = c; g.fillText(t, x, geo[j].y + 18); x += g.measureText(t).width + 9; };
      if (q.price) { say(title(m), p.ink, true); say(px(d.c[i]), p.mid); }
      for (const li of q.layers) { const l = a.layers[li], val = l.value[i]; say(l.label, l.own ? p.ink : q.price ? p.yel : EX.t, true); say(val === null ? '' : short(val, l.unit), p.mid); }
    });
  };
  const tiny = (s: { pane: PaneIn }) => (g: CanvasRenderingContext2D, w: number, h: number) => {
    if (!small) return;
    const n = small.d.n;
    pane(g, [0, 0, w, h], small.d, s.pane.plots, [n - 130, n + 1], { own: !s.pane.price, rg: s.pane.range || undefined, lv: s.pane.price ? undefined : s.pane.levels, vert: [], grid: 0, tiny: 1, pad: 0.08, head: 1, fade: 0.8, thin: 1 });
  };
  const change = (next: Layer[], keep = false) => { setL(next.length ? next : [{ id: 'rsi' }]); if (!keep) setAct(-1); };
  const add = async () => {
    if (!a || busy) return;
    setBusy(true); setFail(null);
    const spec = a.layers.reduce<any>((under, l) => ({ id: l.id, p: l.p, ...(under ? { on: under } : {}) }), null);
    try { await put([...list, spec]); go(''); } catch (e) { setFail((e as Error).message || String(e)); setBusy(false); }
  };
  const again = () => chart.current?.paint();

  return (
    <Screen on="stack" right={<>{fail ? <span role="alert" style={{ fontSize: 13, color: 'var(--dn)' }}>{fail}</span> : null}<B2 kind="main" h={38} style={{ padding: '0 18px' }} disabled={!a || busy} onClick={() => void add()}>Add to chart</B2></>}>
      <div style={{ flex: 1, minHeight: 0, display: 'grid', gridTemplateColumns: '372px minmax(0,1fr)', gap: 8 }}>
        <Card>
          <div ref={box} className="scroll" style={{ flex: 1, minHeight: 0, overflowY: 'auto', padding: 10 }}>
            <div style={{ display: 'flex', alignItems: 'center', gap: 10, height: 46, borderRadius: 12, background: 'var(--rai)', padding: '0 14px', marginBottom: 8 }}><Coin s={m.symbol} z={20} /><span style={{ fontSize: 17, fontWeight: 650, letterSpacing: '-.02em' }}>Price</span></div>
            <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
              {a ? L.map((x, k) => [x, a.layers[k]] as const).filter(([x, l]) => l && l.id === x.id).map(([, l], k) => (
                <section key={k} aria-label={l.name} style={{ background: 'var(--rai)', borderRadius: 12, padding: '10px 14px 10px' }}>
                  <div style={{ display: 'flex', alignItems: 'center', gap: 8, height: 30 }}>
                    <span style={{ fontSize: 17, fontWeight: 650, letterSpacing: '-.02em', whiteSpace: 'nowrap' }}>{l.name}</span>
                    <span style={{ fontSize: 13, color: 'var(--mid)', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>reads {l.reads}</span>
                    <span style={{ flex: 1 }} />
                    <IconBtn n="x" label="Remove this layer" onClick={() => change(L.filter((_q, j) => j !== k))} />
                  </div>
                  {l.params.map((q) => <Row key={q.key} label={q.label} min={q.min} max={q.max} step={q.step} value={Number(L[k].p?.[q.key] ?? q.value)} onChange={(v) => change(L.map((x, j) => (j === k ? { ...x, p: { ...l.p, ...x.p, [q.key]: v } } : x)), true)} />)}
                </section>
              )) : null}
            </div>
          </div>
          {L.length > 3 ? null : (
            <div style={{ padding: '12px 14px 14px', borderTop: '1px solid var(--ln)' }}>
              <div style={{ fontSize: 14, fontWeight: 650, marginBottom: 9 }}>Put on top</div>
              <div style={{ display: 'flex', flexWrap: 'wrap', gap: 5 }}>
                {MORE.map(([id, t]) => <button key={id} type="button" onClick={() => { change([...L, { id }]); setTimeout(() => { if (box.current) box.current.scrollTop = 1e5; }, 200); }} style={{ height: 32, padding: '0 11px', border: 0, borderRadius: 8, background: 'var(--rai)', color: 'var(--ink)', font: '600 13px/1 var(--font)' }}>{t}</button>)}
              </div>
            </div>
          )}
        </Card>
        <div style={{ minWidth: 0, minHeight: 0, display: 'flex', flexDirection: 'column', gap: 8 }}>
          <Card style={{ flex: 1, minHeight: 0 }}>
            <div style={{ flex: 1, minHeight: 0 }}>
              <Surface ref={chart} paint={paint} label="Each layer under the one it reads" style={{ cursor: 'crosshair' }}
                onPointerMove={(e) => { const q = pt(e.currentTarget, e), g = G.current; if (drag.current && g && a) view.current.to = clamp(drag.current[1] - (q[0] - drag.current[0]) / g.bw, view.current.n, a.n + view.current.n * 0.3); hov.current = q; again(); }}
                onPointerLeave={() => { hov.current = null; again(); }}
                onPointerDown={(e) => { drag.current = [pt(e.currentTarget, e)[0], view.current.to]; try { e.currentTarget.setPointerCapture(e.pointerId); } catch { /* not a real pointer */ } }}
                onPointerUp={() => { drag.current = null; }}
                onWheel={(e) => { if (!a) return; const vw = view.current; vw.n = clamp(vw.n * (e.deltaY > 0 ? 1.12 : 0.89), Math.min(40, a.n), Math.min(900, a.n)); vw.to = Math.max(vw.to, vw.n); again(); }} />
            </div>
            <div style={{ height: 56, flex: 'none', display: 'flex', alignItems: 'center', gap: 12, padding: '0 12px 0 18px', borderTop: '1px solid var(--ln)' }}>
              <span style={{ fontSize: 13, color: 'var(--mid)', whiteSpace: 'nowrap' }}>In Python</span>
              <code className="sel" style={{ font: '600 14px/1 var(--mono)', background: 'var(--well)', borderRadius: 8, padding: '11px 14px', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>{stack.error ? '' : a?.py}</code>
              <span style={{ flex: 1 }} />
              <span role={stack.error ? 'alert' : undefined} style={{ fontSize: 13, color: stack.error ? 'var(--dn)' : 'var(--mid)', whiteSpace: 'nowrap' }}>{stack.error ? stack.error.message : a?.what}</span>
            </div>
          </Card>
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(6,minmax(0,1fr))', gap: 8, height: 132, flex: 'none' }}>
            {small ? small.sets.map((s, i) => (
              <button key={s.title} type="button" aria-pressed={i === act} onClick={() => { setL(s.layers); setAct(i); }} style={{ border: 0, borderRadius: 12, background: 'var(--pan)', color: 'var(--ink)', padding: '10px 0 6px', display: 'flex', flexDirection: 'column', textAlign: 'left', font: '650 13px/1.2 var(--font)', overflow: 'hidden', minWidth: 0, boxShadow: i === act ? 'inset 0 0 0 2px var(--ink)' : 'none' }}>
                <span style={{ display: 'block', padding: '0 12px', whiteSpace: 'nowrap' }}>{s.title}</span>
                <span style={{ display: 'block', flex: 1, minHeight: 0, width: '100%', marginTop: 6 }}><Surface aria-hidden="true" paint={tiny(s)} /></span>
              </button>
            )) : ready.error ? <div role="alert" style={{ gridColumn: 'span 6', padding: '12px 4px', fontSize: 13, color: 'var(--mid)' }}>{ready.error.message}</div> : null}
          </div>
        </div>
      </div>
    </Screen>
  );
}
