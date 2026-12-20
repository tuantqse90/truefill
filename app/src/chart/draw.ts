// Drawing bars and indicators on a canvas. A port of the design kit's renderer (ind.js `pane` and `stack`):
// the host sends plots (lines, histograms, areas, fills, dots, markers, boxes, segments, levels, candles, a volume
// profile) and this file is the only place that knows how each is drawn.
import { alpha, FONT, P } from '../theme';
import { clamp, dday, dtime, fix, p2, short } from '../fmt';

export type Num = number[] | Float64Array;

/** What an indicator draws, as the host sends it (`truefill_core::plot::Plot`). Missing values are NaN. */
export type Plot = {
  k: 'l' | 'h' | 'a' | 'f' | 'd' | 'm' | 'b' | 's' | 'z' | 'c' | 'p' | 'x';
  y?: Num; a?: Num; b?: Num; o?: Num; h?: Num; l?: Num; cl?: Num;
  /** One colour code for the whole plot, or `cb`: one code per bar. */
  col?: string; cb?: string;
  w?: number; st?: boolean; dash?: boolean; al?: number; r?: number; base?: number; lo?: boolean;
  m?: [number, number, number][];
  bx?: [number, number, number, number, string, string][];
  sg?: [number, number, number, number, string, number][];
  zs?: [number, string, string, number][];
  q?: [number, number][];
  prof?: [number, number, number, number];
};

export type Bars = { n: number; t: Num; o: Num; h: Num; l: Num; c: Num; v?: Num; line?: boolean };

/** One thing on the chart: its plots and how its pane is scaled. `own` draws it in a pane of its own. */
export type Item = { own: boolean; rg?: [number, number] | null; lv?: number[] | null; e: Plot[]; [k: string]: any };

export type PaneOpts = { own?: boolean; rg?: [number, number] | null; lv?: number[] | null; pad?: number; head?: number; grid?: boolean | number; vert?: number[]; keep?: number; clip?: boolean;
  fade?: number; grey?: boolean | number; tiny?: boolean | number; thin?: number; tags?: boolean; base?: number };

export type PaneOut = { X: (i: number) => number; Y: (v: number) => number; lo: number; hi: number; bw: number; inv: (y: number) => number; at: (x: number) => number };

const SERIES = ['y', 'a', 'b', 'o', 'h', 'l', 'cl'] as const;

/** JSON has no NaN: the host sends `null`. Turn every series of a plot into numbers once, when it arrives. */
export function fixPlots(plots: any[]): Plot[] {
  for (const e of plots) for (const k of SERIES) { const s = e[k]; if (Array.isArray(s)) { const o = new Float64Array(s.length); for (let i = 0; i < s.length; i++) o[i] = s[i] === null ? NaN : s[i]; e[k] = o; } }
  return plots as Plot[];
}
/** A column of numbers from JSON (null = NaN). */
export function nums(a: (number | null)[] | undefined | null): Float64Array {
  const s = a || [], o = new Float64Array(s.length);
  for (let i = 0; i < s.length; i++) { const v = s[i]; o[i] = v === null || v === undefined ? NaN : v; }
  return o;
}

const EX: Record<string, string> = { v: '#A78BFA', t: '#2FD3BE' };
/** A colour code of a plot as a real colour: `u` up, `d` down, `y` the accent, `i` ink, `m` mid, `l` low, `v`, `t`, or `#rrggbb`. */
export function col(k: string): string {
  const p = P();
  return k[0] === '#' ? k : k === 'u' ? p.up : k === 'd' ? p.dn : k === 'y' ? (p.dark ? p.yel : p.tr) : k === 'i' ? p.ink : k === 'm' ? p.mid : k === 'l' ? p.low : EX[k] || p.low;
}
const L = (x: ArrayLike<number> | undefined) => (x ? x.length : 0);
const { max, min, abs } = Math;

/** Round figures between two values, about `n` of them. */
export function ticks(lo: number, hi: number, n: number): number[] {
  const r = (hi - lo) / n;
  if (!(r > 0) || !isFinite(r)) return [];
  const m = 10 ** Math.floor(Math.log10(r)), s = [1, 2, 2.5, 5, 10].map((k) => k * m).reduce((a, b) => (abs(b - r) < abs(a - r) ? b : a)), o: number[] = [];
  for (let v = Math.ceil(lo / s) * s; v <= hi; v += s) o.push(v);
  return o;
}

/** The decimals the labels of `ticks` need to be true: a step of 2.5 needs one (142.5 is not "143"). */
export function tickDp(at: number[], least = 0): number {
  const s = at.length > 1 ? at[1] - at[0] : 1;
  let d = least;
  for (; d < 9; d++) { const q = s * 10 ** d; if (q > 0.5 && abs(q - Math.round(q)) < 1e-6) break; }
  return d;
}

/** The colour at bar `i` of a plot. */
function at(e: Plot, y: Num, i: number, b = 0): string {
  if (e.cb) { const c = e.cb[i]; return col(c && c !== ' ' ? c : 'l'); }
  const p = P();
  return e.col === 'ud' ? (y[i] >= b ? p.up : p.dn) : col(e.col || 'y');
}

/** The high and low of everything drawn between two bars. */
function span(els: Plot[], i0: number, i1: number, d: Bars, base: boolean): [number, number] {
  let lo = Infinity, hi = -Infinity;
  const p = (v: number) => { if (v === v && isFinite(v)) { lo = min(lo, v); hi = max(hi, v); } };
  if (base) for (let i = max(0, i0); i <= min(d.n - 1, i1); i++) { p(d.h[i]); p(d.l[i]); }
  for (const e of els) {
    if (e.k === 'l' || e.k === 'a' || e.k === 'h' || e.k === 'd') {
      const y = e.y!;
      for (let i = max(0, i0); i <= min(L(y) - 1, i1); i++) p(y[i]);
      if ((e.k === 'h' || e.k === 'a') && !e.lo) p(e.base || 0);
    } else if (e.k === 'f' && !base) for (let i = max(0, i0); i <= min(L(e.a) - 1, i1); i++) { p(e.a![i]); p(e.b![i]); }
  }
  return hi > lo ? [lo, hi] : [lo === Infinity ? 0 : lo - 1, lo === Infinity ? 1 : lo + 1];
}

/** One pane. `b` = [x, y, w, h] in canvas pixels, `v` = [first bar, last bar] (fractions allowed). */
export function pane(g: CanvasRenderingContext2D, b: [number, number, number, number], d: Bars, els: Plot[], v: [number, number], o: PaneOpts = {}): PaneOut {
  const p = P(), [x0, y0, w, h] = b, bw = w / (v[1] - v[0]), X = (i: number) => x0 + (i - v[0] + 0.5) * bw, i0 = Math.floor(v[0]) - 1, i1 = Math.ceil(v[1]) + 1, pr = !o.own;
  let [lo, hi] = o.rg ? o.rg : span(els.filter((e) => !o.clip || e.k !== 'l' || !e.st), i0 + 1, i1 - 1, d, pr);
  if (o.keep && pr) { const [a, z] = span([], i0 + 1, i1 - 1, d, true), m = (z - a) * o.keep; lo = max(lo, a - m); hi = min(hi, z + m); }
  const pd = (hi - lo) * (o.pad ?? 0.08);
  lo -= pd; hi += pd * (o.head || 1);
  const Y = (q: number) => y0 + (hi - q) / (hi - lo) * h;
  g.save(); g.beginPath(); g.rect(x0, y0, w, h); g.clip();
  const each = (n: number, f: (i: number) => void) => { for (let i = max(0, i0); i <= min(n - 1, i1); i++) f(i); };
  if (o.grid || o.vert) {
    g.strokeStyle = p.grid; g.lineWidth = 1; g.beginPath();
    if (o.grid) for (const q of ticks(lo, hi, max(2, h / 60))) { const y = Math.round(Y(q)) + 0.5; g.moveTo(x0, y); g.lineTo(x0 + w, y); }
    for (const x of o.vert || []) { g.moveTo(x, y0); g.lineTo(x, y0 + h); }
    g.stroke();
  }
  if (o.lv && o.own) {
    const a = o.lv;
    if (a.length === 2) { g.fillStyle = alpha(p.up, 0.07); g.fillRect(x0, Y(a[1]), w, Y(a[0]) - Y(a[1])); }
    g.strokeStyle = alpha(p.low, 0.55); g.lineWidth = 1; g.setLineDash([2, 3]); g.beginPath();
    for (const q of a) { const y = Math.round(Y(q)) + 0.5; g.moveTo(x0, y); g.lineTo(x0 + w, y); }
    g.stroke(); g.setLineDash([]);
  }
  const candles = (O: Num, H: Num, Lw: Num, C: Num, f: (i: number) => string, al?: number) => {
    const bd = max(1, bw * 0.68);
    each(L(C), (i) => {
      if (C[i] !== C[i]) return;
      const x = X(i), y1 = Y(max(O[i], C[i])), y2 = Y(min(O[i], C[i]));
      g.fillStyle = al === undefined ? f(i) : alpha(f(i), al);
      g.fillRect(x - 0.5, Y(H[i]), 1, Y(Lw[i]) - Y(H[i]));
      if (bw > 2) g.fillRect(x - bd / 2, y1, bd, max(1, y2 - y1));
    });
  };
  const back = els.filter((e) => e.k === 'f' || e.k === 'b' || e.k === 'p'), own = els.some((e) => e.k === 'c');
  const line = (y: Num, c: string, lw: number, s?: boolean, dash?: boolean) => {
    g.strokeStyle = c; g.lineWidth = lw; g.lineJoin = 'round';
    if (dash) g.setLineDash([3, 3]);
    g.beginPath();
    let on = 0, q = NaN;
    each(L(y), (i) => {
      const z = y[i];
      if (z !== z) { on = 0; return; }
      if (s && on && z !== q) on = 0;
      if (s) { if (!on) g.moveTo(X(i) - bw / 2, Y(z)); g.lineTo(X(i) + bw / 2, Y(z)); } else if (on) g.lineTo(X(i), Y(z)); else g.moveTo(X(i), Y(z));
      on = 1; q = z;
    });
    g.stroke(); g.setLineDash([]);
  };
  const paint = (e: Plot) => {
    if (e.k === 'l') line(e.y!, col(e.col || 'y'), (e.w ?? 1.8) * (o.thin || 1), e.st, e.dash);
    else if (e.k === 'h') {
      const y_ = e.y!, z = Y(e.base || 0), bd = max(1, bw * 0.7);
      each(L(y_), (i) => { if (y_[i] !== y_[i]) return; const y = Y(y_[i]), c = at(e, y_, i); g.fillStyle = e.al ? alpha(c, e.al) : c; g.fillRect(X(i) - bd / 2, min(y, z), bd, max(1, abs(z - y))); });
    } else if (e.k === 'a') {
      const y_ = e.y!, z = e.lo ? y0 + h : Y(e.base || 0), seg: [number, number][] = [];
      each(L(y_), (i) => { if (y_[i] === y_[i]) seg.push([X(i), Y(y_[i])]); });
      const half = (c: string, s: number) => {
        g.save(); g.beginPath();
        if (s > 0) g.rect(x0, y0, w, z - y0); else if (s < 0) g.rect(x0, z, w, y0 + h - z); else g.rect(x0, y0, w, h);
        g.clip(); g.beginPath();
        seg.forEach((q, i) => (i ? g.lineTo(q[0], q[1]) : g.moveTo(q[0], q[1])));
        g.strokeStyle = c; g.lineWidth = 1.7 * (o.thin || 1); g.lineJoin = 'round'; g.stroke();
        g.lineTo(seg[seg.length - 1][0], z); g.lineTo(seg[0][0], z); g.fillStyle = alpha(c, 0.2); g.fill(); g.restore();
      };
      if (seg.length) { if (e.col === 'ud') { half(p.up, 1); half(p.dn, -1); } else half(col(e.col || 'u'), 0); }
    } else if (e.k === 'f') {
      const A = e.a!, B = e.b!;
      each(min(L(A), L(B)) - 1, (i) => {
        const a = A[i], q = B[i], a2 = A[i + 1], q2 = B[i + 1];
        if (a !== a || q !== q || a2 !== a2 || q2 !== q2) return;
        if (e.st && a !== a2) return;
        g.fillStyle = alpha(e.col === 'ud' ? (a >= q ? p.up : p.dn) : col(e.col || 'u'), e.al || 0.18);
        g.beginPath(); g.moveTo(X(i), Y(a)); g.lineTo(X(i + 1) + 0.4, Y(a2)); g.lineTo(X(i + 1) + 0.4, Y(q2)); g.lineTo(X(i), Y(q)); g.fill();
      });
    } else if (e.k === 'd') {
      const y_ = e.y!;
      each(L(y_), (i) => { if (y_[i] !== y_[i]) return; g.fillStyle = at(e, y_, i); g.beginPath(); g.arc(X(i), Y(y_[i]), e.r || clamp(bw * 0.28, 1.1, 2.6), 0, 7); g.fill(); });
    } else if (e.k === 'm') {
      for (const [i, y, s] of e.m || []) {
        if (i < i0 || i > i1) continue;
        const k = o.tiny ? 3.4 : 5, yy = Y(y) + s * (o.tiny ? 4 : 7);
        g.fillStyle = s > 0 ? p.up : p.dn; g.beginPath(); g.moveTo(X(i), yy); g.lineTo(X(i) - k, yy + s * k * 1.6); g.lineTo(X(i) + k, yy + s * k * 1.6); g.fill();
      }
    } else if (e.k === 'b') {
      for (const [a, z, l, u, c, t] of e.bx || []) {
        if (z < i0 || a > i1) continue;
        const q = col(c), xa = max(x0 - 2, X(a)), xz = min(x0 + w + 2, X(z)), ya = Y(u), hb = max(1.5, Y(l) - Y(u));
        g.fillStyle = alpha(q, 0.2); g.fillRect(xa, ya, xz - xa, hb); g.strokeStyle = alpha(q, 0.8); g.lineWidth = 1; g.strokeRect(xa + 0.5, ya + 0.5, xz - xa, hb);
        if (t && !o.tiny && xz - xa > 60) { g.fillStyle = q; g.font = '600 11px ' + FONT; g.textAlign = 'left'; g.textBaseline = 'middle'; g.fillText(t, xa + 6, ya - 8); }
      }
    } else if (e.k === 's') {
      for (const [a, ya, z, yz, c, lw] of e.sg || []) { if (z < i0 || a > i1) continue; g.strokeStyle = col(c); g.lineWidth = lw || 1.5; g.beginPath(); g.moveTo(X(a), Y(ya)); g.lineTo(X(z), Y(yz)); g.stroke(); }
    } else if (e.k === 'z') {
      for (const [y, c, t, a] of e.zs || []) {
        if (y < lo || y > hi) continue;
        const q = col(c), xa = max(x0, X(a)), yy = Math.round(Y(y)) + 0.5;
        g.strokeStyle = alpha(q, 0.85); g.lineWidth = 1.2; g.beginPath(); g.moveTo(xa, yy); g.lineTo(x0 + w, yy); g.stroke();
        if (t && (!o.tiny || o.tags)) { g.fillStyle = q; g.font = `600 ${o.tiny ? 10 : 11}px ` + FONT; g.textAlign = 'left'; g.textBaseline = 'middle'; g.fillText(t, xa + 4, yy - 8); }
      }
    } else if (e.k === 'c') candles(e.o!, e.h!, e.l!, e.cl!, (i) => col(e.cb && e.cb[i] !== ' ' ? e.cb[i] : 'l'));
    else if (e.k === 'p' && e.q && e.prof) {
      const [plo, pz, pa, pb] = e.prof, m = max(...e.q.map((q) => q[0] + q[1])), W2 = w * 0.36;
      e.q.forEach((q, r) => {
        const y1 = Y(plo + (r + 1) * pz), hh2 = max(1, Y(plo + r * pz) - y1 - 1), t = q[0] + q[1], W1 = W2 * t / m, on = r >= pa && r <= pb;
        g.fillStyle = alpha(p.up, on ? 0.6 : 0.26); g.fillRect(x0, y1, W1 * (t ? q[0] / t : 0), hh2);
        g.fillStyle = alpha(p.dn, on ? 0.6 : 0.26); g.fillRect(x0 + W1 * (t ? q[0] / t : 0), y1, W1 * (t ? q[1] / t : 0), hh2);
      });
    }
  };
  back.forEach(paint);
  if (pr && !own && o.base !== 0) {
    if (d.line) line(d.c, o.grey ? p.low : p.ink, 1.5);
    else candles(d.o, d.h, d.l, d.c, (i) => (o.grey ? (d.c[i] >= d.o[i] ? p.mid : p.low) : d.c[i] >= d.o[i] ? p.up : p.dn), o.grey ? 0.62 : o.fade);
  }
  els.filter((e) => !back.includes(e)).forEach(paint);
  g.restore();
  return { X, Y, lo, hi, bw, inv: (y) => hi - (y - y0) / h * (hi - lo), at: (x) => Math.round((x - x0) / bw + v[0] - 0.5) };
}

export type StackOpts = { ax?: number; ph?: number; fade?: number; head?: number; hov?: [number, number] | null; dec?: number;
  /** Pixels at the top that belong to the words over the chart: no candle is drawn behind them (at most 45 % of the pane). */ top?: number };
export type StackPane = PaneOut & { y: number; h: number; items: Item[]; b?: [number, number, number, number] };
export type StackOut = StackPane[] & { W: number; i?: number };

/** A whole chart: price with overlays on top, one pane under it for every indicator that has its own scale. */
export function stack(g: CanvasRenderingContext2D, w: number, h: number, d: Bars, items: Item[], v: [number, number], o: StackOpts = {}): StackOut {
  const p = P(), ax = o.ax ?? 62, bt = 22, W1 = w - ax, own = items.filter((q) => q.own), over = items.filter((q) => !q.own);
  const ph = o.ph || clamp((h - bt) * (own.length > 3 ? 0.62 : 0.5) / max(own.length, 1), 46, 120), H1 = h - bt - ph * own.length, ms = d.n > 1 ? d.t[1] - d.t[0] : 36e5, bw = W1 / (v[1] - v[0]);
  g.fillStyle = p.well; g.fillRect(0, 0, w, h);
  const tick: [number, string][] = [], X = (i: number) => (i - v[0] + 0.5) * bw;
  if (ms >= 36e5) {
    const st2 = [6, 12, 24, 48, 96, 168, 336, 720, 1440, 2880].find((s) => s * 36e5 / ms * bw > 84) || 5760;
    for (let i = max(0, Math.floor(v[0])); i <= v[1]; i++) { const t = d.t[0] + i * ms; if ((t / 36e5) % st2 === 0) tick.push([X(i), st2 < 24 && new Date(t).getUTCHours() ? p2(new Date(t).getUTCHours()) + ':00' : dday(t)]); }
  } else {
    const per = 3600000 / ms, st2 = [0.25, 0.5, 1, 2, 4, 6, 12, 24].find((s) => s * per * bw > 84) || 48;
    for (let i = max(0, Math.floor(v[0])); i <= v[1]; i++) { const t = d.t[0] + i * ms; if (t % (st2 * 36e5) === 0) { const q = new Date(t); tick.push([X(i), q.getUTCHours() || q.getUTCMinutes() ? p2(q.getUTCHours()) + ':' + p2(q.getUTCMinutes()) : dday(t)]); } }
  }
  const vert = tick.map((q) => Math.round(q[0]) + 0.5);
  // `head` counts in the pane's own padding (8 % of its range): turn the pixels into it
  const T = min(o.top || 0, H1 * 0.45), head = max(o.head || 1.8, (T / (H1 - T)) * (1.08 / 0.08));
  const M = pane(g, [0, 0, W1, H1], d, over.flatMap((q) => q.e), v, { grid: 1, vert, fade: o.fade ?? (over.length ? 0.72 : undefined), keep: 0.35, head });
  const out = [{ y: 0, h: H1, ...M, items: over }] as StackOut;
  const axis = (R: PaneOut, y: number, hgt: number, f: (q: number) => string, n: number[]) => {
    g.font = '11px ' + FONT; g.textAlign = 'left'; g.textBaseline = 'middle'; g.fillStyle = p.low;
    for (const q of n) { const yy = R.Y(q); if (yy > y + 8 && yy < y + hgt - 7) g.fillText(f(q), W1 + 8, yy); }
  };
  const last = d.c[d.n - 1], dec = (q: number) => o.dec ?? (d.line ? 3 : abs(q) >= 1000 ? 0 : abs(q) >= 1 ? 2 : abs(q) >= 0.01 ? 4 : 6);
  axis(M, 0, H1, (q) => q.toFixed(dec(q)), ticks(M.lo, M.hi, max(2, H1 / 60)).filter((q) => abs(M.Y(q) - M.Y(last)) > 15));
  let y = H1;
  own.forEach((q) => {
    const b: [number, number, number, number] = [0, y, W1, ph], lv = q.lv || undefined;
    const R = pane(g, [0, y + 18, W1, ph - 22], d, q.e, v, { own: true, rg: q.rg, lv, pad: 0.06, vert, grid: 0 });
    g.strokeStyle = p.grid; g.lineWidth = 1; g.beginPath(); for (const x of vert) { g.moveTo(x, y); g.lineTo(x, y + 18); } g.stroke();
    g.strokeStyle = p.ln; g.beginPath(); g.moveTo(0, Math.round(y) + 0.5); g.lineTo(w, Math.round(y) + 0.5); g.stroke();
    // short figures ("10.0k") unless two levels would read the same (a paper bot's money before its first trade)
    const at = lv && lv.length ? lv : ticks(R.lo, R.hi, 2), brief = (z: number) => short(z).replace(/\.0+$/, '');
    const same = new Set(at.map(brief)).size < at.length, gap = Math.min(...at.slice(1).map((z, i) => Math.abs(z - at[i])));
    axis(R, y + 10, ph - 10, same && gap > 0 ? (z) => fix(z, Math.max(0, Math.min(6, Math.ceil(-Math.log10(gap))))) : brief, at);
    out.push({ y, h: ph, ...R, items: [q], b }); y += ph;
  });
  const lc = d.c[d.n - 1] >= d.o[d.n - 1] ? p.up : p.dn, ly = M.Y(last);
  if (ly > 4 && ly < H1) {
    g.strokeStyle = lc; g.setLineDash([1, 3]); g.beginPath(); g.moveTo(0, ly); g.lineTo(W1, ly); g.stroke(); g.setLineDash([]);
    g.fillStyle = lc; g.beginPath(); g.roundRect(W1 + 2, ly - 10, ax - 4, 20, 4); g.fill();
    g.fillStyle = p.inkon; g.font = '600 11.5px ' + FONT; g.textAlign = 'center'; g.textBaseline = 'middle';
    g.fillText(last.toFixed(o.dec ?? (d.line ? 3 : abs(last) >= 1000 ? 1 : abs(last) >= 1 ? 2 : abs(last) >= 0.01 ? 4 : 6)), W1 + ax / 2, ly + 0.5);
  }
  g.strokeStyle = p.ln; g.beginPath(); g.moveTo(0, h - bt + 0.5); g.lineTo(w, h - bt + 0.5); g.stroke();
  g.font = '11px ' + FONT; g.textAlign = 'center'; g.textBaseline = 'middle'; g.fillStyle = p.low;
  tick.forEach(([x, t]) => { if (x > 24 && x < W1 - 24) g.fillText(t, x, h - bt / 2); });
  if (o.hov && o.hov[0] < W1) {
    const i = clamp(M.at(o.hov[0]), 0, d.n - 1), x = M.X(i);
    g.strokeStyle = p.low; g.setLineDash([3, 3]); g.lineWidth = 1; g.beginPath(); g.moveTo(x, 0); g.lineTo(x, h - bt); g.stroke(); g.setLineDash([]);
    g.fillStyle = p.ink; g.beginPath(); g.roundRect(clamp(x - 46, 0, W1 - 92), h - 20, 92, 18, 4); g.fill();
    g.fillStyle = p.app; g.font = '600 11px ' + FONT; g.textAlign = 'center';
    g.fillText(ms >= 36e5 ? dtime(d.t[i]) : new Date(d.t[i]).toISOString().slice(5, 16).replace('T', ' '), clamp(x, 46, W1 - 46), h - 11);
    out.i = i;
  }
  out.W = W1;
  return out;
}
