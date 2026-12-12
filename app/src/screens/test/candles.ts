// The candle chart of Replay, as the design draws it: candles up to the bar being formed, the bot's trades as
// boxes with their profit, the bot's own lines, the price tag. Positions are bar numbers of `d` (0 = its first bar)
// and may be fractional, so the window glides.
import { ticks } from '../../chart/draw';
import { clamp, dday, money, p2, price } from '../../fmt';
import { alpha, FONT, P } from '../../theme';

export type Bars = { t: number[]; o: number[]; h: number[]; l: number[]; c: number[] };
/** A trade on the chart: entry bar `i`, exit bar `j`, +1 long / -1 short, entry and exit price, profit. */
export type Mark = { i: number; j: number; side: number; inp: number; out: number; net: number };
/** A line over the candles: colour, one value a bar (null where there is none), width. */
export type Line = [string, (number | null)[], number];
/** A pane under the candles for the bot's own indicators: its name, lines, levels. */
export type Pane = { name: string; lines: Line[]; levels: number[] };
export type Opts = {
  d: Bars; from: number; to: number;
  /** The last bar drawn, and how it looks while it forms: [open, high, low, close] so far. */
  last: number; form?: [number, number, number, number];
  /** Milliseconds of one bar. */
  ms: number; lines?: Line[]; panes?: Pane[]; dots?: [string, number[]][]; trades?: Mark[];
  /** The price now (the tag on the axis) and whether the bar is up. */
  px?: number; up?: boolean;
  /** The price range is eased between frames through this object; `snap` jumps to it at once. */
  range?: { lo?: number; hi?: number }; snap?: boolean; head?: number;
};

const STEPS = [5, 15, 30, 60, 120, 180, 360, 720, 1440, 2880, 5760, 10080, 20160, 43200, 86400];

export function candleChart(g: CanvasRenderingContext2D, w: number, h: number, o: Opts) {
  const p = P(), d = o.d, N = d.t.length, ax = 64, bt = 24, W = w - ax, panes = o.panes || [], PH = panes.length ? Math.min(72, Math.floor((h - bt) * 0.4 / panes.length)) : 0, H = h - bt - PH * panes.length;
  const n = o.to - o.from, bw = W / n, X = (i: number) => (i - o.from + 0.5) * bw, i0 = Math.max(0, Math.floor(o.from)), i1 = Math.min(N - 1, Math.ceil(o.to), o.last);
  const hiOf = (i: number) => (i === o.last && o.form ? o.form[1] : d.h[i]), loOf = (i: number) => (i === o.last && o.form ? o.form[2] : d.l[i]);
  const opOf = (i: number) => (i === o.last && o.form ? o.form[0] : d.o[i]), clOf = (i: number) => (i === o.last && o.form ? o.form[3] : d.c[i]);
  let lo = Infinity, hi = -Infinity;
  for (let i = i0; i <= i1; i++) { lo = Math.min(lo, loOf(i)); hi = Math.max(hi, hiOf(i)); }
  if (!(hi > lo)) { hi = (hi || 1) * 1.001; lo = (lo || 1) * 0.999; }
  const pad = (hi - lo) * 0.09; lo -= pad; hi += pad * (o.head || 1);
  if (o.range) { const r = o.range; if (r.lo === undefined || r.hi === undefined || o.snap) { r.lo = lo; r.hi = hi; } else { r.lo += (lo - r.lo) * 0.14; r.hi += (hi - r.hi) * 0.14; } lo = r.lo; hi = r.hi!; }
  const Y = (v: number) => (hi - v) / (hi - lo) * H;
  const timeOf = (i: number) => (i < N ? d.t[i] : d.t[N - 1] + (i - N + 1) * o.ms);

  g.fillStyle = p.well; g.fillRect(0, 0, w, h); g.font = '11px ' + FONT; g.textBaseline = 'middle';
  g.strokeStyle = p.grid; g.lineWidth = 1; g.beginPath();
  const tk = ticks(lo, hi, Math.max(3, H / 70)), stepV = tk.length > 1 ? tk[1] - tk[0] : 1, dec = clamp(Math.ceil(-Math.log10(stepV) + 1e-9), 0, 8);
  for (const v of tk) { const y = Math.round(Y(v)) + 0.5; g.moveTo(0, y); g.lineTo(W, y); }
  const st = STEPS.find((s) => s * 6e4 / o.ms * bw > 92) || 172800, dt: [number, number][] = [];
  for (let i = i0; i <= o.to + 2; i++) { const t = timeOf(i); if ((t / 6e4) % st === 0) { dt.push([i, t]); const x = Math.round(X(i)) + 0.5; g.moveTo(x, 0); g.lineTo(x, h - bt); } }
  g.stroke();

  g.save(); g.beginPath(); g.rect(0, 0, W, H); g.clip();
  const trades = o.trades || [];
  // a trade is a box from its entry to where it stands now (or its exit)
  for (const t of trades) {
    if (t.j < o.from - 2 || t.i > o.to || t.i > o.last) continue;
    const cut = t.j > o.last, e = cut ? o.last : t.j, px = cut ? (o.px ?? clOf(o.last)) : t.out, good = t.side * (px - t.inp) >= 0, c = good ? p.up : p.dn, x = X(t.i), x2 = Math.max(x + 3, X(e)), y = Y(t.inp), y2 = Y(px);
    g.fillStyle = alpha(c, 0.2); g.fillRect(x, Math.min(y, y2), x2 - x, Math.abs(y2 - y));
    g.strokeStyle = alpha(c, 0.9); g.lineWidth = 1; g.beginPath(); g.moveTo(x, y); g.lineTo(x2, y); g.moveTo(x, y2); g.lineTo(x2, y2); g.stroke();
  }
  const body = Math.max(1, bw * 0.68);
  for (const s of [1, -1]) {
    g.fillStyle = s > 0 ? p.up : p.dn;
    for (let i = i0; i <= i1; i++) {
      const op = opOf(i), cl = clOf(i);
      if ((cl >= op ? 1 : -1) !== s) continue;
      const x = X(i), y1 = Y(Math.max(op, cl)), y2 = Y(Math.min(op, cl));
      g.fillRect(x - 0.5, Y(hiOf(i)), 1, Y(loOf(i)) - Y(hiOf(i)));
      if (bw > 2) g.fillRect(x - body / 2, y1, body, Math.max(1, y2 - y1));
    }
  }
  const stroke = (L: (number | null)[], yOf: (v: number) => number) => {
    g.beginPath(); let pen = false;
    for (let i = i0; i <= i1; i++) { const v = L[i]; if (v === null || v === undefined || v !== v) { pen = false; continue; } const x = X(i), y = yOf(v); if (pen) g.lineTo(x, y); else { g.moveTo(x, y); pen = true; } }
    g.stroke();
  };
  for (const [c, L, lw] of o.lines || []) { g.strokeStyle = c; g.lineWidth = lw || 1.5; g.lineJoin = 'round'; stroke(L, Y); }
  // the bars one of the bot's own indicators marks: a dot over the bar
  for (const [c, at] of o.dots || []) { g.fillStyle = c; for (const i of at) { if (i < i0 || i > i1) continue; g.beginPath(); g.arc(X(i), Y(hiOf(i)) - 7, 2.5, 0, 7); g.fill(); } }
  g.textAlign = 'center';
  for (const t of trades) {
    if (t.i < o.from || t.i > o.to || t.i > o.last || t.i < 0) continue;
    const s = t.side, x = X(t.i), y = s > 0 ? Y(loOf(t.i)) + 8 : Y(hiOf(t.i)) - 8;
    g.fillStyle = s > 0 ? p.up : p.dn; g.beginPath(); g.moveTo(x, y); g.lineTo(x - 5.5, y + s * 9); g.lineTo(x + 5.5, y + s * 9); g.fill();
  }
  const boxes: [number, number, number][] = []; g.font = '600 12px ' + FONT;
  for (const t of trades) {
    if (t.j < o.from || t.j > o.to || t.j > o.last || t.j < 0 || bw < 2) continue;
    const s = t.side, tx = money(t.net, 0), tw = g.measureText(tx).width + 12, x = clamp(X(t.j), tw / 2, W - tw / 2);
    let y = s > 0 ? Y(hiOf(t.j)) - 18 : Y(loOf(t.j)) + 18;
    for (let q = 0; q < 6 && boxes.some((b) => Math.abs(b[0] - x) < (b[2] + tw) / 2 + 3 && Math.abs(b[1] - y) < 23); q++) y += s > 0 ? -23 : 23;
    boxes.push([x, y, tw]);
    g.fillStyle = t.net >= 0 ? p.up : p.dn; g.beginPath(); g.roundRect(x - tw / 2, y - 10, tw, 20, 5); g.fill();
    g.fillStyle = p.well; g.fillText(tx, x, y + 0.5);
  }
  g.restore();

  g.font = '11px ' + FONT; g.fillStyle = p.low; g.textAlign = 'left';
  for (const v of tk) { const y = Y(v); if (y > 8 && y < H - 6 && (o.px === undefined || Math.abs(y - Y(o.px)) > 16)) g.fillText(v.toFixed(dec), W + 9, y); }

  // panes of the bot's own indicators, under the candles
  panes.forEach((pn, k) => {
    const top = H + k * PH, hh = PH;
    let a = Infinity, b = -Infinity;
    for (const [, L] of pn.lines) for (let i = i0; i <= i1; i++) { const v = L[i]; if (v === null || v === undefined || v !== v) continue; if (v < a) a = v; if (v > b) b = v; }
    for (const v of pn.levels) { if (v < a) a = v; if (v > b) b = v; }
    if (!(b > a)) { a = (a === Infinity ? 0 : a) - 1; b = (b === -Infinity ? 0 : b) + 1; }
    const yOf = (v: number) => top + 16 + (b - v) / (b - a) * (hh - 22);
    g.strokeStyle = p.ln; g.lineWidth = 1; g.beginPath(); g.moveTo(0, top + 0.5); g.lineTo(w, top + 0.5); g.stroke();
    g.save(); g.beginPath(); g.rect(0, top + 1, W, hh - 1); g.clip();
    g.strokeStyle = p.low; g.setLineDash([2, 3]);
    for (const v of pn.levels) { const y = Math.round(yOf(v)) + 0.5; g.beginPath(); g.moveTo(0, y); g.lineTo(W, y); g.stroke(); }
    g.setLineDash([]);
    for (const [c, L, lw] of pn.lines) { g.strokeStyle = c; g.lineWidth = lw || 1.5; g.lineJoin = 'round'; stroke(L, yOf); }
    g.restore();
    g.textAlign = 'left'; g.fillStyle = p.well; g.fillRect(4, top + 2, g.measureText(pn.name).width + 10, 16); g.fillStyle = p.mid; g.fillText(pn.name, 8, top + 10);
    g.fillStyle = p.low; for (const v of pn.levels) g.fillText(String(v), W + 9, yOf(v));
  });

  g.fillStyle = p.low; g.textAlign = 'center';
  for (const [i, t] of dt) { const x = X(i), dd = new Date(t), clock = dd.getUTCHours() || dd.getUTCMinutes(); if (x > 26 && x < W - 26) g.fillText(st < 1440 && clock ? p2(dd.getUTCHours()) + ':' + p2(dd.getUTCMinutes()) : dday(t), x, h - bt / 2); }
  if (o.px !== undefined) {
    const y = Y(o.px), c = o.up ? p.up : p.dn;
    g.strokeStyle = c; g.setLineDash([1, 3]); g.beginPath(); g.moveTo(0, y); g.lineTo(W, y); g.stroke(); g.setLineDash([]);
    g.fillStyle = c; g.beginPath(); g.roundRect(W + 2, y - 11, ax - 4, 22, 4); g.fill();
    g.fillStyle = p.well; g.font = '600 12px ' + FONT; g.textAlign = 'center'; g.fillText(price(o.px).replace(/,/g, ''), W + ax / 2, y + 0.5);
  }
}
