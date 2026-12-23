// Writes golden/out/*.json: the datasets and every figure of the design kit, computed by the design's own
// JavaScript (golden/ref). The Rust and Python tests compare against these files. Run: node golden/export.mjs
import fs from 'fs';
import path from 'path';
import { fileURLToPath } from 'url';

const here = path.dirname(fileURLToPath(import.meta.url));
const rd = (f) => fs.readFileSync(path.join(here, 'ref', f), 'utf8');
const out = path.join(here, 'out');
fs.mkdirSync(out, { recursive: true });
const save = (name, v) => fs.writeFileSync(path.join(out, name), JSON.stringify(v));
const arr = (a) => Array.from(a, (z) => (z === z && isFinite(z) ? z : null));

const src = rd('engine.js') + rd('sol.js') + rd('vol.js') + rd('ind_data.js') + rd('ind_series.js') + "const P = { app: '#060708', up: '#3D9FFF', dn: '#FF7145' };" +
  rd('ind.js') + rd('rules.js') + rd('combo.js') + rd('tape.js') + rd('indbook.js') +
  ';return { IX, RB, CB, SOL, FUND, VOL, IB, IV, IS, IM, IBK, backtest };';
const { IX, RB, CB, SOL, FUND, VOL, IB, IV, IS, IM, IBK, backtest } = new Function(src)();
// what the perps indicators read is made up (scripts/made_up_series.py); the second venue's price is this one's and a gap
const { gap, ...made } = IM;
Object.assign(IS, made, { c2: IB.map((b, i) => b[4] * (1 + gap[i] / 1e6)) });

// ---- 1. the full SOL H1 dataset (bars, hourly funding in percent, volume in thousands of USD)
save('sol_h1.json', { bars: SOL, fund: arr(FUND), vol: arr(VOL) });

// ---- 2. MaCross, the bot of the design
const trades = (r) => r.tr.map((t) => ({ side: t.side, i: t.i, j: t.j, inp: t.inp, out: t.out, q: t.q, why: t.why, gross: t.gross, fee: t.fee, fund: t.fund, net: t.net }));
const stat = (r) => ({ net: r.net, dd: r.dd, sharpe: r.sharpe, pf: r.pf, win: r.win, fees: r.fees, fund: r.fund, n: r.tr.length, i0: r.i0, i1: r.i1 });
const n = SOL.length, sp = n - 2400, base = { fast: 15, slow: 140, stop: 0.02, take: 0.04 };
const runs = {};
for (const [name, q] of [['plain', base], ['trend', { ...base, trend: 480 }]]) {
  for (const [rg, a, b] of [['all', 300, n], ['search', 300, sp], ['unseen', sp, n]]) {
    const r = backtest(SOL, FUND, q, a, b);
    runs[name + '_' + rg] = { q, ...stat(r), trades: trades(r), eq: rg === 'all' ? arr(r.eq) : undefined };
  }
}
// the optimise grid of the design: fast 5..60 step 5, slow 40..260 step 20, searched on the first part only
const grid = [];
for (let f = 5; f <= 60; f += 5) for (let s = 40; s <= 260; s += 20) {
  const a = backtest(SOL, FUND, { ...base, fast: f, slow: s }, 300, sp), u = backtest(SOL, FUND, { ...base, fast: f, slow: s }, sp, n);
  grid.push([f, s, a.net, a.tr.length, u.net, u.tr.length]);
}
save('macross.json', { runs, grid, split: sp });

// ---- 3. every indicator on the 1,200 hour dataset
const D = IX.prep(IB, IV, IS);
const plot = (e, d) => {
  const o = { k: e.k };
  for (const k of ['y', 'a', 'b', 'o', 'h', 'l']) if (e[k] && e[k].length !== undefined && typeof e[k] !== 'string' && e.k !== 'b') o[k] = arr(e[k]);
  if (e.k === 'c') { o.c = arr(e.c); o.cb = Array.from({ length: d.n }, (_, i) => e.col(i)).join(''); }
  else if (typeof e.c === 'function') o.cb = Array.from({ length: d.n }, (_, i) => { try { return e.c(i) || ' '; } catch { return ' '; } }).map((s) => (s.length === 1 ? s : '?')).join('');
  else if (e.c !== undefined) o.c = e.c;
  for (const k of ['w', 'st', 'dash', 'al', 'r', 'base', 'lo', 'z', 'q']) if (e[k] !== undefined && typeof e[k] !== 'function') o[k] = e[k];
  if (e.k === 'h' && e.a !== undefined) o.alpha = e.a;
  if (e.k === 'p') { o.plo = e.lo; o.pa = e.a; o.pb = e.b; }
  if (e.m) o.m = e.m; if (e.k === 'b') o.b = e.b; if (e.s) o.s = e.s;
  return o;
};
const inds = {}, list = [];
for (const x of IX.IND) {
  const d = x.cat === 'book' ? IBK : D;
  const r = IX.run(x.id, d), v = IX.vote(r, d), q = IX.val(r, d, d.n - 1);
  const meta = { id: x.id, cat: x.cat || 'mt5', name: x.name, py: x.py, prm: x.prm, w: x.w, own: x.own ? 1 : 0, rg: x.rg, lv: x.lv, mid: x.mid, u: x.u, fut: x.fut, src: x.src, la: x.la,
    votes: v ? 1 : 0, label: IX.label(x, r.p), code: IX.code(x, r.p), fmt: IX.fmt(q, x.u) };
  list.push(meta);
  if (x.cat === 'book') continue;
  inds[x.id] = { plots: r.e.map((e) => plot(e, d)), vote: v ? Array.from(v) : null, val: q === q && q !== undefined ? q : null };
}
save('ind.json', { data: { t: arr(D.t), o: arr(D.o), h: arr(D.h), l: arr(D.l), c: arr(D.c), v: arr(D.v), x: Object.fromEntries(Object.keys(IS).map((k) => [k, arr(IS[k])])) }, ind: inds });
save('ind_list.json', { list, mt5: IX.MT5 });

// ---- 4. rules on the full dataset: the 12 ready-made sets, the 16 x 16 pair table, the vote
const d = IX.prep(SOL, VOL, { f: FUND }), q = { stop: 0.02, take: 0.04 };
const res = (z) => ({ net: z.net, n: z.n, dd: z.dd, win: z.win, fees: z.fees });
const rule = (r) => ({ id: r.id, way: r.way, lv: r.lv === undefined ? null : r.lv, p: r.p, say: CB.say(r), py: CB.py(r) });
const sets = CB.S.map((s) => {
  const V = s.rules.map((r) => CB.read(d, r)), a = CB.join(V, d.n, 'All'), m = CB.join(V, d.n, 'Most');
  return { name: s.name, w: s.w, rules: s.rules.map(rule), all: res(RB.trade(SOL, FUND, a, q)), search: res(RB.trade(SOL, FUND, a, q, 300, 7200)), unseen: res(RB.trade(SOL, FUND, a, q, 7200)),
    most: res(RB.trade(SOL, FUND, m, q)), alone: s.rules.map((r, i) => (V[i].gate ? null : res(RB.trade(SOL, FUND, CB.join([V[i]], d.n), q)))), sig: Array.from(a), gate: V.map((v) => !!v.gate), votes: V.map((v) => Array.from(v)) };
});
const K = [['cross'], ['ema', 0, 0, { n: 200 }], ['super'], ['chand'], ['ichi'], ['psar'], ['alli'], ['donch'], ['bb'], ['macd'], ['rsi'], ['tsi'], ['ao'], ['obv'], ['cmf'], ['vwap']].map(([id, , , p]) => CB.mk(id, 'side', undefined, p));
const KV = K.map((r) => CB.read(d, r)), M = [];
for (let i = 0; i < K.length; i++) for (let j = i; j < K.length; j++) {
  const s = CB.join(i === j ? [KV[i]] : [KV[i], KV[j]], d.n, 'All'), a = RB.trade(SOL, FUND, s, q), u = RB.trade(SOL, FUND, s, q, 7200);
  M.push([i, j, a.net, a.n, u.net, u.n, RB.same(KV[i], KV[j])]);
}
save('combos.json', { sets, pairs: { k: K.map(rule), m: M } });

console.log('bars', n, 'indicators', list.length, 'book', list.filter((x) => x.cat === 'book').length, 'sets', sets.length, 'pairs', M.length);
for (const k of ['plain_all', 'trend_all', 'trend_search', 'trend_unseen']) console.log(k.padEnd(14), runs[k].net.toFixed(2), runs[k].n);
console.log(sets.map((s) => s.name + ' ' + s.all.net.toFixed(0) + '/' + s.all.n).join(' | '));
