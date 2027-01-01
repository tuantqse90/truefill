// Pairs: sixteen indicators against each other. Each square is one pair traded together, the diagonal is the
// indicator alone. A click shows the pair: its result, the two alone, the account lines, and its best partners. All of
// it is of the days before the unseen ones: what the picked pair made on those is one line beside it.
import { useRef, useState } from 'react';
import { useApp } from '../../app';
import { ticks } from '../../chart/draw';
import { pt, Surface, SurfaceHandle } from '../../chart/Surface';
import { clamp } from '../../fmt';
import { go, Params } from '../../router';
import { rpc, RpcError, useRpc } from '../../rpc';
import { alpha, FONT, P } from '../../theme';
import { B2, Card, Pills } from '../../ui';
import { EX, Frame, Kept, kusd, range, Res, Screen, Thin, Trouble, Unseen, usd } from './parts';

type PairRule = { id: string; way: string; lv: number; p: Record<string, number | string>; on: boolean; name: string };
/** [row, column, net, trades, percent of bars the two say the same] */
type Cell = [number, number, number, number, number];
type Answer = Frame & { rules: PairRule[]; cells: Cell[]; best: number[][]; top: number };
type Lines = Frame & { a: number; b: number; eq: { a?: Thin; b?: Thin; both: Thin }; unseen: Res | null };
type Mode = 'a' | 's';

const LW = 132, TH = 106;
/** 5,065 as "5.1k": what fits in a square. */
const kfmt = (v: number) => { const a = Math.abs(v); return (v < 0 ? '-' : '') + (a >= 950 ? (a / 1000).toFixed(a >= 9950 ? 0 : 1) + 'k' : String(Math.round(a))); };

export default function Pairs(_: { params: Params; query: URLSearchParams }) {
  const { state } = useApp(), m = state.settings.market;
  const table = useRpc<Answer>('combine.pairs', { market: m }, [m.venue, m.symbol, m.tf]);
  // one pair stands open until somebody picks one
  const [md, setMode] = useState<Mode>('a'), [picked, setPick] = useState<[number, number] | null>(null), [fail, setFail] = useState<string | null>(null), sel = picked ?? [0, 13];
  const lines = useRpc<Lines>(table.data ? 'combine.pair' : null, { market: m, a: sel[0], b: sel[1] }, [sel[0], sel[1], m.venue, m.symbol, m.tf, !!table.data]);
  const hov = useRef<[number, number] | null>(null), geo = useRef<[number, number]>([1, 1]), mx = useRef<SurfaceHandle>(null);
  const t = table.data;
  if (table.error) return <Screen on="pairs"><Trouble error={table.error} market={m} /></Screen>;
  if (!t) return <Screen on="pairs" />;

  const K = t.rules, n = K.length, M: Cell[][] = Array.from({ length: n }, () => []);
  for (const c of t.cells) M[c[0]][c[1]] = M[c[1]][c[0]] = c;
  const [a, b] = sel[0] < n && sel[1] < n ? sel : [0, 0], z = M[a][b], A = M[a][a], B = M[b][b], one = a === b, days = Math.round(t.days.search);
  const tone = (v: number) => (v > 0 ? 'var(--up)' : v < 0 ? 'var(--dn)' : 'var(--mid)');

  const paint = (g: CanvasRenderingContext2D, w: number, h: number) => {
    g.textBaseline = 'middle'; g.font = '600 12.5px ' + FONT;
    // the slanted names of the last columns reach past them: the table leaves that much room on its right
    const head = K.map((r) => r.name.replace('Chaikin money flow', 'Chaikin flow')), cw0 = (w - LW) / n;
    const over = Math.max(0, ...head.map((x, i) => g.measureText(x).width * 0.71 + 6 - (n - i - 0.5) * cw0));
    const p = P(), cw = (w - LW - over) / n, rh = (h - TH) / n, q = hov.current || [a, b];
    geo.current = [cw, rh];
    K.forEach((r, i) => {
      g.fillStyle = i === q[0] || i === q[1] ? p.ink : p.mid; g.textAlign = 'right';
      g.fillText(r.name, LW - 12, TH + (i + 0.5) * rh);
      g.save(); g.translate(LW + (i + 0.5) * cw, TH - 10); g.rotate(-Math.PI / 4); g.textAlign = 'left'; g.fillText(head[i], 0, 0); g.restore();
    });
    const top = t.top || 1;
    for (let r = 0; r < n; r++) for (let c = 0; c < n; c++) {
      const v = M[r][c][md === 'a' ? 2 : 4], x = LW + c * cw, y = TH + r * rh;
      const k = md === 's' ? clamp((v - 45) / 55, 0.03, 1) ** 1.3 : clamp(Math.abs(v) / top, 0, 1) ** 0.7, cl = md === 's' ? EX.v : v > 0 ? p.up : p.dn;
      g.fillStyle = p.rai; g.beginPath(); g.roundRect(x + 1, y + 1, cw - 2, rh - 2, 4); g.fill();
      g.fillStyle = alpha(cl, 0.08 + k * 0.92); g.fill();
      g.fillStyle = k > 0.62 ? p.inkon : p.ink; g.font = `${r === c ? 750 : 600} 12px ` + FONT; g.textAlign = 'center';
      g.fillText(md === 's' ? (r === c ? '' : String(Math.round(v))) : kfmt(v), x + cw / 2, y + rh / 2 + 0.5);
    }
    for (const [i, j] of [[a, b], [b, a]]) { g.strokeStyle = p.yel; g.lineWidth = 3; g.beginPath(); g.roundRect(LW + j * cw + 0.5, TH + i * rh + 0.5, cw - 1, rh - 1, 5); g.stroke(); }
    const hv = hov.current;
    if (hv) { g.strokeStyle = p.ink; g.lineWidth = 1.5; g.beginPath(); g.roundRect(LW + hv[1] * cw + 0.5, TH + hv[0] * rh + 0.5, cw - 1, rh - 1, 5); g.stroke(); }
  };
  const cell = (e: React.PointerEvent<HTMLCanvasElement> | React.MouseEvent<HTMLCanvasElement>): [number, number] | null => {
    const [x, y] = pt(e.currentTarget, e), c = Math.floor((x - LW) / geo.current[0]), r = Math.floor((y - TH) / geo.current[1]);
    return r >= 0 && r < n && c >= 0 && c < n ? [r, c] : null;
  };
  const L = lines.data && lines.data.a === a && lines.data.b === b ? lines.data : null;
  const eq = (g: CanvasRenderingContext2D, w: number, h: number) => {
    // the smallest window leaves a strip too low for a chart
    if (!L || h < 40) return;
    const p = P(), set: [Thin, string, number][] = L.eq.a && L.eq.b ? [[L.eq.a, EX.v, 1.5], [L.eq.b, EX.t, 1.5], [L.eq.both, p.ink, 2.6]] : [[L.eq.both, p.ink, 2.6]];
    const [lo, hi] = range(set.map((s) => s[0])), W = w - 46, N = set[0][0].n, X = (i: number) => i / (N - 1) * W, Y = (v: number) => 6 + (hi - v) / (hi - lo || 1) * (h - 12);
    g.font = '11px ' + FONT; g.textBaseline = 'middle'; g.strokeStyle = p.grid; g.fillStyle = p.low;
    for (const v of ticks(lo, hi, clamp(Math.floor(h / 28), 1, 4))) { const y = Math.round(Y(v)) + 0.5; g.beginPath(); g.moveTo(0, y); g.lineTo(W, y); g.stroke(); g.fillText(kusd(v), W + 8, y); }
    for (const [s, c, lw] of set) {
      g.beginPath();
      s.y.forEach((v, k) => { if (k) g.lineTo(X(k * s.step), Y(v)); else g.moveTo(0, Y(v)); });
      g.strokeStyle = c; g.lineWidth = lw; g.lineJoin = 'round'; g.stroke();
    }
  };
  const open = () => {
    setFail(null);
    const rules = [...new Set([a, b])].map((i) => ({ id: K[i].id, way: K[i].way, lv: K[i].lv, p: K[i].p, on: true }));
    rpc('combine.save', { name: one ? K[a].name : K[a].name + ' and ' + K[b].name.toLowerCase(), mode: 'all', rules }).then(() => go('combine'), (e: RpcError) => setFail(e.message));
  };
  const row = (c: string, label: string, v: string, ink: string, hide?: boolean) => (
    <div style={{ display: 'flex', alignItems: 'center', gap: 10, height: 29, visibility: hide ? 'hidden' : undefined }}>
      <span style={{ width: 10, height: 10, borderRadius: '50%', background: c, flex: 'none' }} />
      <span style={{ flex: 1, fontSize: 14, fontWeight: 600, whiteSpace: 'nowrap' }}>{label}</span>
      <span style={{ fontSize: 17, fontWeight: 650, letterSpacing: '-.02em', whiteSpace: 'nowrap', color: ink }}>{v}</span>
    </div>
  );

  return (
    <Screen on="pairs" right={<Pills<Mode> list={[['a', 'Profit'], ['s', 'Say the same']]} value={md} onChange={setMode} label="What the squares show" />}>
      <div style={{ flex: 1, minHeight: 0, display: 'grid', gridTemplateColumns: 'minmax(0,1fr) 404px', gap: 8 }}>
        <Card>
          <div style={{ flex: 1, minHeight: 0, padding: '10px 14px 12px 4px' }}>
            <Surface ref={mx} paint={paint} label="Sixteen indicators against each other" style={{ cursor: 'pointer' }}
              onPointerMove={(e) => { const q = cell(e); if (String(q) !== String(hov.current)) { hov.current = q; mx.current?.paint(); } }}
              onPointerLeave={() => { hov.current = null; mx.current?.paint(); }}
              onClick={(e) => { const q = cell(e); if (q) setPick(q); }} />
          </div>
        </Card>
        <aside style={{ minHeight: 0, display: 'flex', flexDirection: 'column', gap: 8 }}>
          <div style={{ borderRadius: 12, background: z[2] > 0 ? 'var(--up)' : z[2] < 0 ? 'var(--dn)' : 'var(--ln)', color: z[2] ? 'var(--inkon)' : 'var(--ink)', padding: '14px 20px', flex: 'none' }}>
            <div style={{ fontSize: 19, lineHeight: 1.25, fontWeight: 650, letterSpacing: '-.025em' }}><span style={{ display: 'block' }}>{K[a].name}</span><span style={{ display: 'block' }}>{one ? 'alone' : K[b].name}</span></div>
            <div style={{ fontSize: 62, lineHeight: 1, fontWeight: 650, letterSpacing: '-.055em', margin: '10px 0 8px' }}>{usd(z[2])}</div>
            <div style={{ fontSize: 14, fontWeight: 600 }}>{z[3]} trades in {days} days</div>
            <Kept f={t} style={{ marginTop: 3 }} />
          </div>
          <Card style={{ flex: 1, minHeight: 0 }}>
            <div style={{ padding: '8px 18px 4px' }}>
              {row(EX.v, K[a].name, usd(A[2]), tone(A[2]))}
              {row(EX.t, K[b].name, usd(B[2]), tone(B[2]), one)}
              {row('var(--ink)', 'Together', usd(z[2]), tone(z[2]), one)}
              {row('transparent', 'Say the same', `${Math.round(z[4])}% when both pick a side`, 'var(--ink)', one)}
            </div>
            {picked && L ? <Unseen r={L.unseen} style={{ padding: '7px 18px 8px', borderTop: '1px solid var(--ln)' }} /> : null}
            <div style={{ flex: 1, minHeight: 0, padding: '0 8px 8px 18px' }}>{lines.error ? <div role="alert" style={{ padding: '10px 0', fontSize: 13, color: 'var(--mid)' }}>{lines.error.message}</div> : <Surface paint={eq} label="Account alone and together" />}</div>
            <div style={{ flex: 'none', borderTop: '1px solid var(--ln)', padding: '8px 10px 6px' }}>
              <div style={{ display: 'grid', gridTemplateColumns: 'minmax(0,1fr) 76px', padding: '0 8px 3px', fontSize: 12, color: 'var(--mid)' }}>
                <span style={{ fontSize: 14, fontWeight: 650, color: 'var(--ink)', whiteSpace: 'nowrap' }}>Best with {K[a].name}</span><span style={{ textAlign: 'right' }}>{days} days</span>
              </div>
              {t.best[a].map((j) => (
                <button key={j} type="button" onClick={() => setPick([a, j])} style={{ display: 'grid', gridTemplateColumns: 'minmax(0,1fr) 76px', alignItems: 'center', width: '100%', height: 27, border: 0, borderRadius: 7, background: j === b ? 'var(--rai)' : 'transparent', color: 'var(--ink)', textAlign: 'left', padding: '0 8px', font: '600 13.5px/1 var(--font)' }}>
                  <span>{K[j].name}</span>
                  <span style={{ textAlign: 'right', color: tone(M[a][j][2]) }}>{usd(M[a][j][2])}</span>
                </button>
              ))}
            </div>
          </Card>
          {fail ? <div role="alert" style={{ fontSize: 13, color: 'var(--dn)', padding: '0 4px' }}>{fail}</div> : null}
          <B2 kind="main" h={50} style={{ width: '100%', justifyContent: 'center', fontSize: 16, flex: 'none' }} onClick={open}>Open the rules</B2>
        </aside>
      </div>
    </Screen>
  );
}
