// ---- shared by every board: data, the backtest engine, canvas helpers ----
const dec36 = (s) => s.split(',').map((x) => parseInt(x, 36));
function bars(pack, t0, k = 1000) { const a = dec36(pack), B = []; let p = 0;
  for (let i = 0, n = 0; i < a.length; i += 4, n++) { const o = p + a[i], c = o + a[i + 1], h = Math.max(o, c) + a[i + 2], l = Math.min(o, c) - a[i + 3]; B.push([t0 + n * 36e5, o / k, h / k, l / k, c / k]); p = c; } return B; }
function emaOf(C, n) { const a = 2 / (n + 1), o = new Float64Array(C.length); let e = C[0][4]; for (let i = 0; i < C.length; i++) { e += (C[i][4] - e) * a; o[i] = e; } return o; }
function backtest(C, R, q, i0 = 300, i1 = C.length) {
  const F = emaOf(C, q.fast), S = emaOf(C, q.slow), X = q.trend ? emaOf(C, q.trend) : null, fee = 0.00028, cap = 10000;
  let cash = cap, pos = 0, ent = 0, n = 0, t = null, fees = 0, fund = 0, pk = cap, dd = 0; const tr = [], eq = new Float64Array(i1 - i0), dn = new Float64Array(i1 - i0);
  const close = (px, i, why) => { const g = pos * n * (px - ent), f = n * px * fee; cash += g - f; fees += f; t.out = px; t.j = i; t.why = why; t.gross = g; t.fee += f; t.net = g - t.fee - t.fund; tr.push(t); t = null; pos = 0; };
  for (let i = i0; i < i1; i++) { const b = C[i], o = b[1]; let sg = 0;
    if (F[i - 1] > S[i - 1] && F[i - 2] <= S[i - 2]) sg = 1; if (F[i - 1] < S[i - 1] && F[i - 2] >= S[i - 2]) sg = -1;
    if (sg && sg !== pos) { if (pos) close(o, i, 'Cross');
      if (!X || (sg > 0) === (C[i - 1][4] > X[i - 1])) { pos = sg; ent = o; n = cash / o; const f = n * o * fee; cash -= f; fees += f; t = { side: sg, i, inp: o, q: n, fee: f, fund: 0 }; } }
    if (pos) { const sl = ent * (1 - pos * q.stop), tp = ent * (1 + pos * q.take);
      if ((pos > 0 && b[3] <= sl) || (pos < 0 && b[2] >= sl)) close(pos > 0 ? Math.min(o, sl) : Math.max(o, sl), i, 'Stop');
      else if ((pos > 0 && b[2] >= tp) || (pos < 0 && b[3] <= tp)) close(tp, i, 'Take'); }
    if (pos) { const p = pos * n * b[4] * R[i] / 100; cash -= p; fund += p; t.fund += p; }
    const e = cash + (pos ? pos * n * (b[4] - ent) : 0); eq[i - i0] = e; pk = Math.max(pk, e); dn[i - i0] = e / pk - 1; dd = Math.max(dd, 1 - e / pk); }
  if (pos) { close(C[i1 - 1][4], i1 - 1, 'End'); const z = eq.length - 1; eq[z] = cash; dn[z] = cash / pk - 1; dd = Math.max(dd, 1 - cash / pk); }
  // the account once a day; the rest after the last whole day counts as the part of a day it is
  const d = [], z = eq.length - 1; for (let k = 0; k < z; k += 24) { const b = Math.min(k + 24, z); d.push([eq[b] / eq[k] - 1, (b - k) / 24]); }
  const days = d.reduce((a, x) => a + x[1], 0), m = d.reduce((a, x) => a + x[0], 0) / days, s = d.length < 2 ? 0 : Math.sqrt(d.reduce((a, x) => a + (x[0] - m * x[1]) ** 2, 0) / days);
  const w = tr.filter((x) => x.net > 0), L = tr.filter((x) => x.net <= 0), sum = (a) => a.reduce((y, x) => y + x.net, 0);
  return { net: cash - cap, dd, sharpe: s ? m / s * Math.sqrt(365) : 0, pf: sum(w) / Math.max(1e-9, -sum(L)), win: w.length / Math.max(1, tr.length), fees, fund, tr, eq, dn, i0, i1, F, S }; }
const usd = (v, d = 0, plus = true) => (v > 0 && plus ? '+' : v < 0 ? '-' : '') + '$' + Math.abs(v).toLocaleString('en-US', { minimumFractionDigits: d, maximumFractionDigits: d });
const MON = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
const p2 = (x) => String(x).padStart(2, '0');
const dday = (t) => { const d = new Date(t); return p2(d.getUTCDate()) + ' ' + MON[d.getUTCMonth()]; };
const dtime = (t) => dday(t) + ' ' + p2(new Date(t).getUTCHours()) + ':' + p2(new Date(t).getUTCMinutes());
const alpha = (c, a) => { const n = parseInt(c.slice(1), 16); return `rgba(${n >> 16},${(n >> 8) & 255},${n & 255},${a})`; };
const clamp = (v, a, b) => Math.max(a, Math.min(b, v));
const ticks = (lo, hi, n) => { const r = (hi - lo) / n, m = 10 ** Math.floor(Math.log10(r)), s = [1, 2, 2.5, 5, 10].map((k) => k * m).reduce((a, b) => (Math.abs(b - r) < Math.abs(a - r) ? b : a)), o = []; for (let v = Math.ceil(lo / s) * s; v <= hi; v += s) o.push(v); return o; };
const FONT = "-apple-system,BlinkMacSystemFont,Inter,'Segoe UI',sans-serif";
// a canvas that follows its box; draw(g, w, h) paints in CSS pixels
function surface(cv, draw) { const g = cv.getContext('2d'); let w = 0, h = 0; const paint = () => { if (w && h) { g.setTransform(D, 0, 0, D, 0, 0); draw(g, w, h); } }, D = Math.max(2, window.devicePixelRatio || 1);
  const fit = () => { const W = cv.clientWidth, H = cv.clientHeight; if (W === w && H === h) return; w = W; h = H; cv.width = Math.round(W * D); cv.height = Math.round(H * D); paint(); };
  const ro = new ResizeObserver(fit); ro.observe(cv); fit(); return { paint, stop: () => ro.disconnect(), get w() { return w; }, get h() { return h; } }; }
// one clock per board: skips frames while the board is off screen
function clock(el, fps, fn) { let on = true, raf = 0, last = 0; const io = new IntersectionObserver((e) => { on = e[e.length - 1].isIntersecting; }); io.observe(el);
  const tick = (t) => { raf = requestAnimationFrame(tick); if (!on || document.hidden || t - last < 1000 / fps - 2) return; const dt = last ? Math.min(100, t - last) : 16; last = t; fn(dt / 1000, t / 1000); };
  raf = requestAnimationFrame(tick); return () => { cancelAnimationFrame(raf); io.disconnect(); }; }
const calm = () => window.matchMedia && matchMedia('(prefers-reduced-motion: reduce)').matches;
const pt = (cv, e) => { const r = cv.getBoundingClientRect(); return [(e.clientX - r.left) * cv.clientWidth / r.width, (e.clientY - r.top) * cv.clientHeight / r.height]; };
