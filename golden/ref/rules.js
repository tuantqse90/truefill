// ---- rules: any indicator votes up, down or nothing on every bar; a bot trades when its rules agree ----
const RB = (() => {
  // same money rules as backtest(): fill at the next open, fee 0.028%, hourly funding, stop and take inside the bar
  const trade = (C, R, sg, q, i0 = 300, i1 = C.length) => { const fee = 0.00028, cap = 10000; let cash = cap, pos = 0, ent = 0, n = 0, t = null, pk = cap, dd = 0, fees = 0; const tr = [], eq = new Float64Array(i1 - i0);
    const close = (px, i, why) => { const g = pos * n * (px - ent), f = n * px * fee; cash += g - f; fees += f; t.out = px; t.j = i; t.why = why; t.net = g - t.fee - f - t.fund; tr.push(t); t = null; pos = 0; };
    for (let i = i0; i < i1; i++) { const b = C[i], o = b[1], s = sg[i - 1], go = s && s !== sg[i - 2] && s !== pos;
      if (q.exit && pos && s !== pos) close(o, i, 'Rules'); if (go) { if (pos) close(o, i, 'Turn'); pos = s; ent = o; n = cash / o; const f = n * o * fee; cash -= f; fees += f; t = { side: s, i, inp: o, q: n, fee: f, fund: 0 }; }
      if (pos) { const sl = ent * (1 - pos * q.stop), tp = ent * (1 + pos * q.take); if ((pos > 0 && b[3] <= sl) || (pos < 0 && b[2] >= sl)) close(pos > 0 ? Math.min(o, sl) : Math.max(o, sl), i, 'Stop'); else if ((pos > 0 && b[2] >= tp) || (pos < 0 && b[3] <= tp)) close(tp, i, 'Take'); }
      if (pos) { const p = pos * n * b[4] * R[i] / 100; cash -= p; t.fund += p; } const e = cash + (pos ? pos * n * (b[4] - ent) : 0); eq[i - i0] = e; pk = Math.max(pk, e); dd = Math.max(dd, 1 - e / pk); }
    if (pos) close(C[i1 - 1][4], i1 - 1, 'End'); const w = tr.filter((x) => x.net > 0).length; return { net: cash - cap, dd, n: tr.length, win: tr.length ? w / tr.length : 0, fees, tr, eq, i0, i1 }; };
  // a rule reads one indicator. way: side (its own up or down), over / under (a level, mirrored for shorts), gate (a level that only lets trades through)
  const read = (d, r) => { const o = new Int8Array(d.n), x = IX.run(r.id, d, r.p), y = (x.e[r.line || 0] || {}).y, L = r.lv, mid = x.x.mid; if (r.way === 'side') return IX.vote(x, d); for (let i = 0; i < d.n; i++) { const v = y[i]; if (v !== v) continue; if (r.way === 'gate') o[i] = v > L ? 2 : 0; else if (r.way === 'cap') o[i] = v < L ? 2 : 0; else if (r.way === 'busy') o[i] = v > L * x.e[1].y[i] ? 2 : 0; else { const s = r.way === 'dip' ? -1 : 1, k = s > 0 ? v > L : v < L, m = 2 * mid - L, q = s > 0 ? v < m : v > m; o[i] = k ? 1 : q ? -1 : 0; } } return o; };
  // 2 means "let both sides through"; everything else must point the same way
  const agree = (V, n) => { const o = new Int8Array(n); for (let i = 0; i < n; i++) { let s = 2; for (const v of V) { const a = v[i]; if (a === 2) continue; if (!a) { s = 0; break; } if (s === 2) s = a; else if (s !== a) { s = 0; break; } } o[i] = s === 2 ? 0 : s; } return o; };
  // need: how many of the rules that point somewhere must point the same way (filters must always pass)
  const most = (V, n, need) => { const o = new Int8Array(n); for (let i = 0; i < n; i++) { let u = 0, w = 0, ok = 1; for (const v of V) { const a = v[i]; if (v.gate) { if (!a) { ok = 0; break; } } else if (a > 0) u++; else if (a < 0) w++; } o[i] = !ok ? 0 : u >= need && u > w ? 1 : w >= need && w > u ? -1 : 0; } return o; };
  const same = (a, b) => { let k = 0, n = 0; for (let i = 300; i < a.length; i++) if (a[i] && b[i]) { n++; if (a[i] === b[i]) k++; } return n ? k / n : 0; };
  return { trade, read, agree, most, same };
})();
