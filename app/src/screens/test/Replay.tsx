// Replay: the test played bar by bar. The host ran the test once (`test.replay`: the bars, the trades, the equity
// at every close, what the open position stood at); playing, stepping and scrubbing only draw it.
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { GRID, R } from '../../app';
import { BotBar, botPath, Market, useBot } from '../../bot';
import { col } from '../../chart/draw';
import { pt, Surface, SurfaceHandle } from '../../chart/Surface';
import { axisUsd, clamp, dday, dtime, money, price } from '../../fmt';
import { go as open, Screen } from '../../router';
import { rpc, RpcError } from '../../rpc';
import { alpha, FONT, P } from '../../theme';
import { baseOf, Card, Coin, Grow, Icon, Panel, Pills } from '../../ui';
import { candleChart, Line, Mark, Pane } from './candles';
import { BotTrouble, calm, Failed, isFailed, Problem, Test } from './common';

type Answer = {
  test: Test; bars: { from: number; t: number[]; o: number[]; h: number[]; l: number[]; c: number[] };
  /** What the open position stood at when each bar of the test closed. */
  open: number[];
  plots: { name: string; pane: boolean; levels: number[]; lines: { name: string; y: (number | null)[] }[]; marks: number[] }[];
  plot_errors: { name: string; message: string }[]; step: number;
};

const MON = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
const SPEED = { '1x': 3, '3x': 9, '10x': 30, '40x': 120 } as const;
type Speed = keyof typeof SPEED;
/** A bar is whole (its close is in) from this fraction on: where the playhead rests when it is not moving. */
const WHOLE = 0.999;
const COLOURS = ['y', 'm', 'v', 't'];

function Player({ d, at }: { d: Answer; at: number | null }) {
  const T = d.test, r = T.all, tr = r.trades, i0 = T.i0, END = T.i1 - 1, off = d.bars.from, B = d.bars, coin = baseOf(T.market.symbol);
  const first = clamp(at ?? (tr.length ? tr[0].i - 8 : i0), i0, END);
  const st = useRef({ i: first + WHOLE, speed: SPEED['3x'] as number, play: !calm(), snap: true, range: {} as { lo?: number; hi?: number }, px: 0, shown: -1 }).current;
  const [play, setPlay] = useState(st.play), [speed, setSpeed] = useState<Speed>('3x'), [shown, setShown] = useState(0);
  const chart = useRef<SurfaceHandle>(null), track = useRef<SurfaceHandle>(null);
  const eqEl = useRef<HTMLSpanElement>(null), plEl = useRef<HTMLSpanElement>(null), whenEl = useRef<HTMLDivElement>(null), cntEl = useRef<HTMLSpanElement>(null);
  const posEl = useRef<HTMLDivElement>(null), sideEl = useRef<HTMLDivElement>(null), coinEl = useRef<HTMLSpanElement>(null), pnlEl = useRef<HTMLDivElement>(null), inEl = useRef<HTMLSpanElement>(null), stEl = useRef<HTMLSpanElement>(null), tkEl = useRef<HTMLSpanElement>(null);

  const marks = useMemo<Mark[]>(() => tr.map((t) => ({ i: t.i - off, j: t.j - off, side: t.side, inp: t.inp, out: t.out, net: t.net })), [tr, off]);
  const span = useMemo(() => { let lo = Infinity, hi = -Infinity, mx = 1; for (const v of r.eq) { if (v < lo) lo = v; if (v > hi) hi = v; } for (const t of tr) mx = Math.max(mx, Math.abs(t.net)); if (!(hi > lo)) { hi = lo + 1; } return { lo, hi, mx }; }, [r.eq, tr]);
  // the bot's own indicators: lines over the candles, or panes under them
  const own = useMemo(() => {
    const lines: Line[] = [], panes: Pane[] = [], dots: [string, number[]][] = [], names: [string, string][] = [];
    let n = 0;
    for (const p of d.plots) {
      const mine: Line[] = p.lines.map((l) => { const c = COLOURS[n++ % COLOURS.length]; if (!p.pane) names.push([c, p.lines.length > 1 ? l.name : p.name]); return [c, l.y, 1.6]; });
      if (p.pane) panes.push({ name: p.name, lines: mine, levels: p.levels || [] });
      else { lines.push(...mine); if (p.marks.length) dots.push([mine[0]?.[0] || 'y', p.marks.map((k) => k - off)]); }
    }
    return { lines, panes: panes.slice(0, 3), dots, names };
  }, [d.plots, off]);

  /** The price inside the bar being formed: open, then the far end, then the other, then the close. */
  const path = (k: number, f: number) => {
    const o = B.o[k], h = B.h[k], l = B.l[k], c = B.c[k], up = c >= o, a = up ? l : h, z = up ? h : l;
    return f < 0.3 ? o + (a - o) * f / 0.3 : f < 0.7 ? a + (z - a) * (f - 0.3) / 0.4 : z + (c - z) * (f - 0.7) / 0.3;
  };
  const eqAt = (k: number) => (k < i0 ? T.cap : r.eq[Math.min(k - i0, r.eq.length - 1)]);

  const paintChart = (g: CanvasRenderingContext2D, w: number, h: number) => {
    const k = Math.floor(st.i), f = st.i - k, L = k - off, whole = f >= WHOLE, o = B.o[L], c = B.c[L];
    const px = whole ? c : path(L, f);
    st.px = px;
    const form: [number, number, number, number] | undefined = whole ? undefined : [o, Math.max(o, px, f > 0.7 || (f > 0.3 && c < o) ? B.h[L] : -Infinity), Math.min(o, px, f > 0.7 || (f > 0.3 && c >= o) ? B.l[L] : Infinity), px];
    const hue = (x: Line): Line => [col(x[0]), x[1], x[2]];
    candleChart(g, w, h, { d: B, from: st.i - off - 104, to: st.i - off + 16, last: L, form, ms: d.step, trades: marks, px, up: px >= o, range: st.range, snap: st.snap, head: 1.2,
      lines: own.lines.map(hue), panes: own.panes.map((p) => ({ ...p, lines: p.lines.map(hue) })), dots: own.dots.map(([c2, at2]) => [col(c2), at2]) });
    st.snap = false;
    let x = 10; g.font = '600 12px ' + FONT; g.textAlign = 'left'; g.textBaseline = 'middle';
    for (const [c2, name] of own.names) { g.fillStyle = col(c2); g.fillText(name, x, 14); x += g.measureText(name).width + 14; }
  };
  const paintTrack = (g: CanvasRenderingContext2D, w: number, h: number) => {
    const p = P(), n = Math.max(1, END - i0), X = (k: number) => 14 + (k - i0) / n * (w - 28), BT = h - 34, Y = (v: number) => 10 + (span.hi - v) / (span.hi - span.lo) * (BT - 14), k = Math.floor(st.i), step = Math.max(1, Math.floor(n / 900));
    g.fillStyle = p.pan; g.fillRect(0, 0, w, h);
    if (T.split < T.i1) { g.fillStyle = alpha(p.yel, p.dark ? 0.1 : 0.22); g.fillRect(X(T.split), 0, X(END) - X(T.split), h - 18); }
    const area = (a: number, b: number, c: string, fill: string) => {
      g.beginPath(); for (let q = a; q <= b; q += step) { const x = X(q), y = Y(eqAt(q)); if (q === a) g.moveTo(x, y); else g.lineTo(x, y); }
      g.lineTo(X(b), Y(eqAt(b))); g.strokeStyle = c; g.lineWidth = 1.6; g.stroke(); g.lineTo(X(b), BT); g.lineTo(X(a), BT); g.fillStyle = fill; g.fill();
    };
    area(i0, END, p.ln, alpha(p.low, 0.1));
    if (k > i0 + step) area(i0, k, p.up, alpha(p.up, 0.22));
    if (T.split < T.i1) {
      g.font = '600 11px ' + FONT; g.textAlign = 'left'; g.textBaseline = 'top'; g.fillStyle = p.tr;
      if (g.measureText('Unseen days').width + 12 < X(END) - X(T.split)) g.fillText('Unseen days', X(T.split) + 6, 5);
    }
    for (const t of tr) { const x = X(t.j), m = Math.abs(t.net) / span.mx * 12; g.fillStyle = alpha(t.net > 0 ? p.up : p.dn, t.j <= st.i ? 1 : 0.35); if (t.net > 0) g.fillRect(x - 1, BT + 8 - m * 0.6, 2, m * 0.6); else g.fillRect(x - 1, BT + 8, 2, m * 0.6); }
    g.strokeStyle = p.ink; g.lineWidth = 2; g.beginPath(); g.moveTo(X(st.i), 2); g.lineTo(X(st.i), h - 18); g.stroke();
    g.fillStyle = p.ink; g.beginPath(); g.arc(X(st.i), Y(eqAt(k)), 5, 0, 7); g.fill();
    g.font = '11px ' + FONT; g.fillStyle = p.low; g.textAlign = 'center'; g.textBaseline = 'middle';
    let pm = -1, last = -100;
    for (let q = i0; q < END; q += Math.max(1, Math.floor(86_400_000 / d.step))) { const m = new Date(B.t[q - off]).getUTCMonth(); if (m !== pm) { const x = X(q); if (pm >= 0 && x - last > 34) { g.fillText(MON[m], x, h - 8); last = x; } pm = m; } }
  };

  /** The figures beside the chart: written straight into the page, many times a second while it plays. */
  const info = () => {
    const k = Math.floor(st.i), f = st.i - k, whole = f >= WHOLE, pos = tr.find((t) => t.i <= k && k < t.j);
    let done = 0; for (const t of tr) { if (t.j <= k) done++; else if (t.i > k) break; }
    // at rest the host's own figures; between two closes the number glides from one to the next
    const e = whole ? eqAt(k) : eqAt(k - 1) + (eqAt(k) - eqAt(k - 1)) * f;
    const u = pos ? (whole ? d.open[k - i0] : pos.side * pos.q * (st.px - pos.inp)) : 0;
    const put = (el: HTMLElement | null, text: string, c?: string) => { if (!el) return; if (el.textContent !== text) el.textContent = text; if (c !== undefined) el.style.color = c; };
    put(eqEl.current, axisUsd(Math.round(e)));
    put(plEl.current, money(e - T.cap, 0), e >= T.cap ? 'var(--up)' : 'var(--dn)');
    put(whenEl.current, dtime(B.t[k - off]));
    put(cntEl.current, `${done} of ${tr.length}`);
    if (posEl.current) { posEl.current.style.background = pos ? (u >= 0 ? 'var(--up)' : 'var(--dn)') : 'var(--rai)'; posEl.current.style.color = pos ? 'var(--inkon)' : 'var(--mid)'; }
    put(sideEl.current, pos ? `${pos.side > 0 ? 'Long' : 'Short'} ${pos.q.toFixed(pos.q >= 100 ? 0 : pos.q >= 1 ? 1 : 4)} ${coin}` : 'No position');
    if (coinEl.current) coinEl.current.style.display = pos ? 'inline-flex' : 'none';
    const more = tr.length > 0 && tr[tr.length - 1].i > k;
    put(pnlEl.current, pos ? money(u, 0) : more ? 'Waiting' : 'Done');
    put(inEl.current, pos ? 'Entry ' + price(pos.inp) : more ? 'for the next trade' : 'no more trades');
    put(stEl.current, pos && pos.stop != null ? 'Stop ' + price(pos.stop) : '');
    put(tkEl.current, pos && pos.take != null ? 'Take ' + price(pos.take) : '');
    if (done !== st.shown) { st.shown = done; setShown(done); }
  };
  const draw = () => { chart.current?.paint(); track.current?.paint(); info(); };
  /** Put the playhead on a bar (whole), wherever it was. */
  const go = (v: number) => { st.i = clamp(Math.floor(v), i0, END) + WHOLE; st.snap = true; draw(); };
  const setPlaying = (v: boolean) => { st.play = v; setPlay(v); };
  /** Play, or pause on a whole bar (so every figure shown at rest is the host's own). From the end, play starts over. */
  const toggle = () => { if (st.play) { setPlaying(false); go(st.i); } else { if (st.i >= END + WHOLE - 1e-6) go(i0); setPlaying(true); } };

  useLayoutEffect(() => { info(); });
  useEffect(() => {
    let raf = 0, prev = 0;
    const tick = (now: number) => {
      const dt = prev ? Math.min(0.1, (now - prev) / 1000) : 0; prev = now;
      if (st.play) {
        if (st.i >= END + WHOLE - 1e-6) setPlaying(false);
        else { st.i = Math.min(END + WHOLE, st.i + dt * st.speed); draw(); }
      }
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    const key = (e: KeyboardEvent) => {
      const el = e.target as HTMLElement | null;
      if (el && /^(INPUT|TEXTAREA|SELECT)$/.test(el.tagName)) return;
      // Space on a button presses that button; anywhere else it plays or pauses
      if (e.key === ' ') { if (el && /^(BUTTON|A)$/.test(el.tagName)) return; e.preventDefault(); toggle(); }
      else if (e.key === 'ArrowRight') { e.preventDefault(); setPlaying(false); go(Math.floor(st.i) + 1); }
      else if (e.key === 'ArrowLeft') { e.preventDefault(); setPlaying(false); go(Math.floor(st.i) - 1); }
    };
    window.addEventListener('keydown', key);
    return () => { cancelAnimationFrame(raf); window.removeEventListener('keydown', key); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // a trade is shown from six bars before its entry; while playing, "previous" skips the one just passed
  const prevTrade = () => { const k = Math.floor(st.i) - (st.play ? 8 : 0); let t; for (let q = tr.length - 1; q >= 0; q--) if (tr[q].i - 6 < k) { t = tr[q]; break; } go(t ? t.i - 6 : i0); };
  const nextTrade = () => { const k = Math.floor(st.i), t = tr.find((x) => x.i - 6 > k); go(t ? t.i - 6 : END); };
  const drag = useRef(false);
  const seek = (e: React.PointerEvent<HTMLCanvasElement>) => { const c = e.currentTarget; go(i0 + (pt(c, e)[0] - 14) / Math.max(1, c.clientWidth - 28) * (END - i0)); };

  const ib = { width: 38, height: 38, border: 0, borderRadius: 9, background: 'var(--rai)', color: 'var(--ink)', display: 'grid', placeItems: 'center' } as const;
  const done = tr.slice(0, shown).reverse().slice(0, 300);
  return (
    <main style={{ ...GRID, gridTemplateColumns: 'minmax(0,1fr) 292px' }}>
      <Card>
        <div style={{ flex: 'none', display: 'flex', alignItems: 'center', gap: 20, padding: '14px 20px 14px', borderBottom: '1px solid var(--ln)' }}>
          <span ref={eqEl} style={{ fontSize: 92, lineHeight: 0.95, fontWeight: 650, letterSpacing: '-.045em', whiteSpace: 'nowrap' }} />
          <span ref={plEl} style={{ fontSize: 26, fontWeight: 650, letterSpacing: '-.02em', alignSelf: 'flex-end', marginBottom: 8, whiteSpace: 'nowrap' }} />
          <Grow />
          <div style={{ textAlign: 'right' }}>
            <div ref={whenEl} style={{ fontSize: 30, fontWeight: 650, letterSpacing: '-.03em', whiteSpace: 'nowrap' }} />
            <div style={{ fontSize: 13, color: 'var(--mid)', marginTop: 4 }}>Trade <span ref={cntEl} /></div>
          </div>
        </div>
        <div style={{ flex: 1, minHeight: 0 }}><Surface ref={chart} paint={paintChart} label="Candles replayed bar by bar with the bot's trades" /></div>
        <div style={{ display: 'flex', alignItems: 'center', gap: 8, padding: '0 14px', height: 58, flex: 'none', borderTop: '1px solid var(--ln)' }}>
          <button type="button" aria-label="Previous trade" title="Previous trade" style={ib} onClick={prevTrade}><Icon n="prev" s={17} /></button>
          <button type="button" aria-label={play ? 'Pause' : 'Play'} title={play ? 'Pause' : 'Play'} onClick={toggle} style={{ width: 58, height: 38, border: 0, borderRadius: 9, background: 'var(--yel)', color: '#060708', display: 'grid', placeItems: 'center' }}>
            {play ? <Icon n="pause" s={19} w={2.4} /> : <Icon n="play" s={19} w={2} />}
          </button>
          <button type="button" aria-label="Next trade" title="Next trade" style={ib} onClick={nextTrade}><Icon n="next" s={17} /></button>
          <span style={{ width: 8 }} />
          <Pills list={['1x', '3x', '10x', '40x'] as const} value={speed} onChange={(v) => { setSpeed(v); st.speed = SPEED[v]; }} h={34} label="Speed" />
          <Grow />
          {d.plot_errors.length ? <span title={d.plot_errors.map((x) => `${x.name}: ${x.message}`).join('\n')} style={{ fontSize: 12.5, color: 'var(--dn)', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>Could not draw {d.plot_errors.map((x) => x.name).join(', ')}</span> : null}
          <span style={{ fontSize: 12.5, color: 'var(--mid)', whiteSpace: 'nowrap' }}>Drag the line to any day</span>
        </div>
        <div style={{ height: 128, flex: 'none', borderTop: '1px solid var(--ln)' }}>
          <Surface ref={track} paint={paintTrack} label="Equity over the whole test, used as the timeline" style={{ cursor: 'ew-resize', touchAction: 'none' }}
            onPointerDown={(e) => { drag.current = true; try { e.currentTarget.setPointerCapture(e.pointerId); } catch { /* not a real pointer */ } seek(e); }}
            onPointerMove={(e) => { if (drag.current) seek(e); }} onPointerUp={() => { drag.current = false; }} onPointerCancel={() => { drag.current = false; }} />
        </div>
      </Card>
      <div style={{ display: 'grid', gridTemplateRows: 'auto minmax(0,1fr)', gap: 8, minHeight: 0 }}>
        <div ref={posEl} style={{ ...R, padding: '16px 16px 14px' }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 8, fontSize: 14, fontWeight: 600 }}><span ref={coinEl} style={{ display: 'none' }}><Coin s={T.market.symbol} z={18} /></span><div ref={sideEl} /></div>
          <div ref={pnlEl} style={{ fontSize: 46, fontWeight: 650, letterSpacing: '-.04em', lineHeight: 1.1, margin: '4px 0 8px' }} />
          <div style={{ display: 'flex', justifyContent: 'space-between', fontSize: 12.5, fontWeight: 550, minHeight: 18 }}><span ref={inEl} /><span ref={stEl} /><span ref={tkEl} /></div>
        </div>
        <Panel title="Closed trades" style={R}>
          <div className="scroll" style={{ flex: 1 }}>
            {done.map((t) => (
              <button key={t.i + ':' + t.j} type="button" onClick={() => { setPlaying(false); go(t.i + 2); }} style={{ display: 'grid', gridTemplateColumns: '58px 46px minmax(0,1fr) 70px', alignItems: 'center', height: 30, padding: '0 14px', border: 0, borderTop: '1px solid var(--grid)', background: 'transparent', color: 'var(--ink)', font: '500 12.5px/1 var(--font)', textAlign: 'left', width: '100%' }}>
                <span>{dday(t.t_out)}</span><span style={{ color: t.side > 0 ? 'var(--up)' : 'var(--dn)' }}>{t.side > 0 ? 'Long' : 'Short'}</span><span style={{ color: 'var(--mid)' }}>{t.why}</span>
                <span style={{ textAlign: 'right', fontWeight: 600, color: t.net > 0 ? 'var(--up)' : 'var(--dn)' }}>{money(t.net, 0)}</span>
              </button>
            ))}
            {!tr.length ? <div style={{ padding: '14px', fontSize: 12.5, color: 'var(--mid)' }}>{r.note || 'The bot made no trade in this range.'}</div> : null}
          </div>
        </Panel>
      </div>
    </main>
  );
}

const Replay: Screen = ({ params, query }) => {
  const file = params.file, saved = query.get('test'), atText = query.get('at'), at = atText !== null && /^\d+$/.test(atText) ? +atText : null;
  const bot = useBot(file);
  const [d, setD] = useState<Answer | Failed | null>(null), [err, setErr] = useState<RpcError | null>(null), [turn, setTurn] = useState(0);
  useEffect(() => {
    let live = true;
    setD(null); setErr(null);
    rpc<Answer | Failed>('test.replay', saved ? { test: saved } : { file }).then((x) => { if (live) setD(x); }, (e) => { if (live) setErr(e); });
    return () => { live = false; };
  }, [file, saved, turn]);
  const onMarket = async (m: Market) => { await bot.setMarket(m); if (saved) open(botPath(file, 'replay'), true); else setTurn((n) => n + 1); };
  const bar = <BotBar file={file} on="Replay" meta={bot.meta} onMarket={(m) => void onMarket(m)} next={err || (d && isFailed(d)) ? null : bot.meta?.numbers === 0 ? ['Next: check true fill', botPath(file, 'fill'), 'layers'] : ['Next: optimise', botPath(file, 'optimise'), 'cube']} />;
  if (err) return <>{bar}<Problem file={file} error={err} again={() => setTurn((n) => n + 1)} /></>;
  if (d && isFailed(d)) return <>{bar}<BotTrouble file={file} error={d.error} printed={d.printed} /></>;
  if (!d) return <>{bar}<main style={{ ...GRID, gridTemplateColumns: 'minmax(0,1fr) 292px' }}><Card /><Card /></main></>;
  return <>{bar}<Player key={`${d.test.t}:${at}`} d={d} at={at} /></>;
};
export default Replay;
