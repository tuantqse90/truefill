// The recorded order book over a stretch of time, with one order placed on it. Rows are prices, columns are
// moments; blue is resting buys, orange resting sells, the line is the mid price, dots are public trades. A click
// places an order of the chosen size at that moment and the host answers what it saw and what it got.
// Nothing here prices anything: `fill.stage`, `fill.click` and `fill.costs` do.
import { useEffect, useMemo, useRef, useState } from 'react';
import { Market } from '../../bot';
import { ticks } from '../../chart/draw';
import { pt, Surface, SurfaceHandle } from '../../chart/Surface';
import { money, p2, price } from '../../fmt';
import { rpc } from '../../rpc';
import { alpha, FONT, P } from '../../theme';
import { Card, Grow, Icon, Pills, useDebounced } from '../../ui';
import { Clicked, Costs, HOLDS, Stage, Win } from './types';

const AGAINST = 'Against the price you saw. The fee comes on top.';
const clock = (t: number) => { const d = new Date(t); return p2(d.getUTCHours()) + ':' + p2(d.getUTCMinutes()) + ':' + p2(d.getUTCSeconds()); };
const rgb = (c: string) => [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16));
const clamp = (v: number, a: number, b: number) => Math.max(a, Math.min(b, v));

/** The grid as a picture, one pixel a cell: row 0 (the lowest price) at the bottom. */
function heatOf(s: Stage): HTMLCanvasElement {
  const pal = P(), c = document.createElement('canvas');
  c.width = s.cols; c.height = s.rows;
  const g = c.getContext('2d')!, im = g.createImageData(s.cols, s.rows), bg = rgb(pal.well), U = rgb(pal.up), D = rgb(pal.dn), W = rgb(pal.ink);
  for (let r = 0; r < s.rows; r++) for (let x = 0; x < s.cols; x++) {
    const v = s.cells[r * s.cols + x], k = ((s.rows - 1 - r) * s.cols + x) * 4, C = v > 0 ? D : U, a = v ? clamp(Math.abs(v) / 255, 0.05, 1) ** 1.3 : 0, b = clamp((a - 0.72) / 0.28, 0, 1) * (pal.dark ? 0.6 : 0);
    for (let q = 0; q < 3; q++) { const m = bg[q] + (C[q] - bg[q]) * Math.min(1, a * 1.15); im.data[k + q] = m + (W[q] - m) * b; }
    im.data[k + 3] = 255;
  }
  g.putImageData(im, 0, 0);
  return c;
}

export function Book({ market, win, bounds, sizes, delay0, onWin }: { market: Market; win: Win; bounds: Win; sizes: number[]; delay0: number; onWin: (w: Win) => void }) {
  const [side, setSide] = useState<'Buy' | 'Sell'>('Buy'), [size, setSize] = useState(Math.min(1, sizes.length - 1)), [delay, setDelay] = useState(delay0);
  const [stage, setStage] = useState<Stage | null>(null), [costs, setCosts] = useState<Costs | null>(null), [hit, setHit] = useState<Clicked | null>(null), [t, setT] = useState<number | null>(null), [fail, setFail] = useState<string | null>(null);
  const hov = useRef<number | null>(null), cv = useRef<SurfaceHandle>(null);
  const usd = sizes[size], s = side === 'Buy' ? 1 : -1, slow = useDebounced(delay, 150), key = `${market.venue}/${market.symbol}/${win.t0}/${win.t1}`;
  const m = { venue: market.venue, symbol: market.symbol, tf: market.tf };

  useEffect(() => {
    let live = true;
    setStage(null); setHit(null); setCosts(null); setFail(null);
    rpc<Stage>('fill.stage', { market: m, t0: win.t0, t1: win.t1, cols: 360, rows: 140 }).then((x) => { if (live) { setStage(x); setT(Math.round(win.t0 + (win.t1 - win.t0) * 0.6)); } }, (e) => { if (live) setFail(e.message); });
    return () => { live = false; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);
  useEffect(() => {
    let live = true;
    if (!stage || stage.empty) return;
    rpc<Costs>('fill.costs', { market: m, t0: win.t0, t1: win.t1, side: s, usd, delay_ms: slow, n: 180 }).then((x) => { if (live) setCosts(x); }, () => {});
    return () => { live = false; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [stage, s, usd, slow]);
  useEffect(() => {
    let live = true;
    if (!stage || stage.empty || t === null) return;
    rpc<Clicked>('fill.click', { market: m, t0: win.t0, t1: win.t1, t, side: s, usd, delay_ms: slow }).then((x) => { if (live) setHit(x); }, () => {});
    return () => { live = false; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [stage, t, s, usd, slow]);

  const heat = useMemo(() => (stage && !stage.empty ? heatOf(stage) : null), [stage]);
  const AX = 64, SH = 66;
  const paint = (g: CanvasRenderingContext2D, w: number, h: number) => {
    const pal = P(), W = w - AX, H = h - SH - 20, ink = '#060708';
    g.fillStyle = pal.well; g.fillRect(0, 0, w, h);
    g.font = '11px ' + FONT; g.textBaseline = 'middle';
    const st = stage && !stage.empty && heat ? stage : null;
    if (!st || !heat) {
      g.fillStyle = pal.low; g.textAlign = 'center'; g.font = '13px ' + FONT;
      g.fillText(fail || (stage ? 'No order book was recorded in this stretch' : 'Reading the recording'), w / 2, h / 2);
      return;
    }
    const hi = st.lo + st.rows * st.tick, X = (x: number) => ((x - st.t0) / (st.t1 - st.t0)) * W, Y = (v: number) => H - ((v - st.lo) / (hi - st.lo)) * H;
    g.imageSmoothingEnabled = false; g.drawImage(heat, 0, 0, st.cols, st.rows, 0, 0, W, H); g.imageSmoothingEnabled = true;
    // holes: the recording does not know the book there
    for (const q of st.gaps) { const a = clamp(X(q.from), 0, W), b = clamp(X(q.to), 0, W); if (b > a) { g.fillStyle = alpha(pal.well, 0.82); g.fillRect(a, 0, b - a, H); } }
    g.strokeStyle = pal.ink; g.lineWidth = 1.5; g.beginPath();
    let pen = false;
    for (let c = 0; c < st.cols; c++) { const v = st.mid[c]; if (v === null) { pen = false; continue; } const x = X(st.t0 + c * st.step_ms), y = Y(v); if (pen) g.lineTo(x, y); else { g.moveTo(x, y); pen = true; } }
    g.stroke();
    const big = st.trades.reduce((a, q) => Math.max(a, q.size * q.price), 1);
    for (const q of st.trades) { const r = 1.6 + 12 * Math.sqrt((q.size * q.price) / big); g.beginPath(); g.arc(X(q.t), Y(q.price), r, 0, 7); g.fillStyle = alpha(q.side > 0 ? pal.up : pal.dn, 0.9); g.fill(); g.strokeStyle = pal.well; g.lineWidth = 1; g.stroke(); }
    g.font = '11px ' + FONT; g.textAlign = 'left'; g.fillStyle = pal.low;
    for (const v of ticks(st.lo, hi, 7)) if (v > st.lo && v < hi) g.fillText(price(v), W + 9, Y(v));
    // the order
    const f = hit && hit.t === t ? hit.fill : null;
    if (t !== null) {
      const a = X(t), b = f ? X(f.t_fill) : a;
      g.fillStyle = alpha(pal.yel, 0.2); g.fillRect(a, 0, Math.max(2, b - a), H);
      g.strokeStyle = pal.yel; g.lineWidth = 1.5; g.beginPath(); g.moveTo(a, 0); g.lineTo(a, H); g.stroke();
      if (f) {
        const ys = Y(f.saw), yf = Y(f.got), up = s > 0, gap = 30;
        g.setLineDash([3, 3]); g.beginPath(); g.moveTo(a, ys); g.lineTo(Math.min(W, a + 210), ys); g.stroke(); g.setLineDash([]);
        const tag = (x: number, y: number, text: string, bg: string, fg: string) => { g.font = '700 13px ' + FONT; const tw = g.measureText(text).width + 18; x = clamp(x, 4, W - tw - 4); y = clamp(y, 16, H - 16); g.fillStyle = bg; g.beginPath(); g.roundRect(x, y - 13, tw, 26, 5); g.fill(); g.fillStyle = fg; g.textAlign = 'left'; g.fillText(text, x + 9, y + 0.5); };
        tag(a + 112, ys + (up ? gap : -gap), 'You saw ' + price(f.saw), pal.ink, pal.app);
        tag(a + 112, yf + (up ? -gap : gap), 'You got ' + price(f.got), pal.yel, ink);
      }
    }
    // what the same order costs at every moment of the stretch
    const y0 = H + 14, mid = y0 + (SH - 14) * 0.62;
    if (costs && costs.list.length) {
      const mx = Math.max(costs.most, 1e-9), bw = Math.max(1.5, W / costs.list.length - 1);
      let near = -1, best = Infinity;
      if (t !== null) costs.list.forEach((q, i) => { const d = Math.abs(q[0] - t); if (d < best) { best = d; near = i; } });
      costs.list.forEach((q, i) => { if (q[1] === null) return; const v = q[1], mh = (Math.abs(v) / mx) * (SH - 18) * (v > 0 ? 0.62 : 0.38); g.fillStyle = i === near ? pal.ink : alpha(pal.dark ? pal.yel : pal.tr, 0.75); g.fillRect(X(q[0]), v > 0 ? mid - mh : mid, bw, Math.max(1, mh)); });
      g.font = '11px ' + FONT; g.fillStyle = pal.low; g.textAlign = 'left'; g.fillText(mx.toFixed(1) + ' bps', W + 9, y0 + 6); g.fillText('0', W + 9, mid);
    }
    g.font = '11px ' + FONT; g.fillStyle = pal.low; g.textAlign = 'center';
    for (let k = 1; k < 7; k++) { const x = (W * k) / 7; g.fillText(clock(st.t0 + ((st.t1 - st.t0) * k) / 7), x, h - 9); }
    if (hov.current !== null) { g.strokeStyle = alpha(pal.ink, 0.5); g.lineWidth = 1; g.beginPath(); g.moveTo(hov.current, 0); g.lineTo(hov.current, H); g.stroke(); }
  };

  const f = hit && hit.t === t ? hit.fill : null, len = win.t1 - win.t0;
  // the figures follow the window down to its smallest size (1240 wide), and go on a second line before they leave the card
  const fig = (label: string, value: string, c?: string, big: number | string = 'clamp(27px, calc(27px + (100vw - 1240px) * .035), 34px)', title?: string) => (
    <div title={title} style={{ whiteSpace: 'nowrap' }}>
      <div style={{ fontSize: 12.5, color: 'var(--mid)' }}>{label}</div>
      <div style={{ fontSize: big, fontWeight: 650, letterSpacing: '-.035em', lineHeight: 1.15, color: c || 'var(--ink)' }}>{value}</div>
    </div>
  );
  const filled = costs && costs.thin ? `At ${costs.thin} of ${costs.n + costs.thin} moments the order could not be filled whole, or the recording has a hole. They are not in this figure.` : undefined;
  const move = (d: number) => { const t0 = clamp(win.t0 + d, bounds.t0, Math.max(bounds.t0, bounds.t1 - len)); onWin({ t0, t1: t0 + len }); };
  const nav = (label: string, icon: 'back' | 'fwd', d: number, off: boolean) => <button type="button" aria-label={label} title={label} disabled={off} onClick={() => move(d)} style={{ width: 28, height: 28, display: 'grid', placeItems: 'center', border: 0, borderRadius: 7, background: 'var(--rai)', color: 'var(--ink)', opacity: off ? 0.4 : 1, padding: 0 }}><Icon n={icon} s={14} /></button>;
  const range = (id: string, label: string, min: number, max: number, step: number, v: number, on: (v: number) => void, text: string, w: number) => (
    <div style={{ display: 'flex', alignItems: 'center', gap: 10, fontSize: 13, minWidth: 0, whiteSpace: 'nowrap' }}>
      <label htmlFor={id} style={{ color: 'var(--mid)' }}>{label}</label>
      <input id={id} type="range" min={min} max={max} step={step} value={v} onChange={(e) => on(+e.target.value)} style={{ flex: `0 1 ${w}px`, width: w, minWidth: 64 }} />
      <span style={{ fontWeight: 650, minWidth: 68, flex: 'none' }}>{text}</span>
    </div>
  );

  return (
    <Card>
      <div style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: '8px clamp(20px, calc(20px + (100vw - 1240px) * .07), 34px)', padding: '14px 18px 12px', minHeight: 60, flex: 'none' }}>
        {f ? <>
          {fig('You saw', price(f.saw))}
          {fig('You got', price(f.got), 'var(--tr)')}
          {/* both against the price at the click, and both below zero when the order got a better one */}
          {fig('Cost', money(f.cost, 2, false), f.cost > 0 ? 'var(--dn)' : 'var(--up)', undefined, AGAINST)}
          {fig('Cost, bps', f.bps.toFixed(2), undefined, undefined, AGAINST)}
          {fig('Price levels used', String(f.levels))}
          {/* a thin book (Kuru's, or any at a big size) ends before the order does: say how much found nothing */}
          {f.left > 0 && f.coins > 0 ? fig('Not filled', `${Math.max(1, Math.round((f.left / f.coins) * 100))}%`, 'var(--dn)', undefined, HOLDS[market.venue]) : null}
        </> : <div style={{ fontSize: 14, color: 'var(--mid)' }}>{hit && hit.t === t && hit.message ? hit.message : stage && stage.empty ? 'Nothing was recorded in this stretch.' : 'Click the book to place an order at that moment.'}</div>}
        {costs ? (
          <div style={{ display: 'flex', gap: 'inherit', marginLeft: 'auto' }}>
            {costs.avg_bps !== null ? fig(`Average moment${costs.thin ? ', if filled' : ''}`, costs.avg_bps.toFixed(2) + ' bps', undefined, 20, filled) : null}
            {costs.worst_bps !== null ? fig(`Worst moment${costs.thin ? ', if filled' : ''}`, costs.worst_bps.toFixed(2) + ' bps', undefined, 20, filled) : null}
          </div>
        ) : null}
      </div>
      <div style={{ flex: 1, minHeight: 0, borderTop: '1px solid var(--ln)' }}>
        <Surface ref={cv} paint={paint} label={`Recorded ${market.symbol} order book from ${clock(win.t0)} to ${clock(win.t1)}, with one order`} style={{ cursor: 'crosshair' }}
          onPointerMove={(e) => { const x = pt(e.currentTarget, e)[0]; hov.current = x < e.currentTarget.clientWidth - AX ? x : null; cv.current?.paint(); }}
          onPointerLeave={() => { hov.current = null; cv.current?.paint(); }}
          onPointerDown={(e) => { const x = pt(e.currentTarget, e)[0], W = e.currentTarget.clientWidth - AX; if (x <= W) setT(Math.round(win.t0 + (x / W) * len)); }} />
      </div>
      <div style={{ display: 'flex', alignItems: 'center', gap: 24, height: 54, flex: 'none', padding: '0 18px', borderTop: '1px solid var(--ln)' }}>
        <Pills list={['Buy', 'Sell'] as const} value={side} onChange={setSide} h={34} onBg={side === 'Buy' ? 'var(--up)' : 'var(--dn)'} onFg="var(--inkon)" label="Side" />
        {range('fill-size', 'Order', 0, sizes.length - 1, 1, size, setSize, '$' + usd.toLocaleString('en-US'), 150)}
        {range('fill-delay', 'Delay', 0, 3000, 50, delay, setDelay, delay + ' ms', 170)}
        <Grow />
        <div style={{ display: 'flex', alignItems: 'center', gap: 8, fontSize: 12.5, color: 'var(--mid)', whiteSpace: 'nowrap', flex: 'none' }}>
          {nav('Earlier', 'back', -len, win.t0 <= bounds.t0)}
          <span>{clock(win.t0)} to {clock(win.t1)}</span>
          {nav('Later', 'fwd', len, win.t1 >= bounds.t1)}
        </div>
      </div>
    </Card>
  );
}
