// Rules: a list of rules (an indicator, a way to read it, a level) on the left; on the right what trading them
// together gave, the chart with one lane for every rule, and the result rule by rule. Every change is run again by
// the host. At `combine/bot` the same screen stands under the sheet that turns the rules into a bot. The figures, the
// trades and the account are of the days before the unseen ones. What the rules made on those stands in the sheet only:
// a level is dragged here, and with that line beside it, it would be dragged until those days look good too.
import { useEffect, useMemo, useRef, useState } from 'react';
import { useApp } from '../../app';
import { Bars, fixPlots, nums, pane, PaneOut, Plot, ticks } from '../../chart/draw';
import { pt, Surface, SurfaceHandle } from '../../chart/Surface';
import { clamp, dtime, fix, money } from '../../fmt';
import { go, Params, useRoute } from '../../router';
import { rpc, RpcError, useRpc } from '../../rpc';
import { alpha, FONT, P } from '../../theme';
import { B2, Card, Coin, Icon, Pills, useDebounced } from '../../ui';
import BotSheet from './BotSheet';
import { Choice, Fig, Frame, IconBtn, Kept, marks, px, Res, Row, Screen, Slide, title, Trouble, usd } from './parts';

/** A rule as the person set it. What is left out (the way, the level, numbers) the host fills with its usual. */
export type Spec = { uid: number; id: string; way?: string; lv?: number; p?: Record<string, number | string>; on: boolean };
type Rule = {
  uid: number | null; id: string; name: string; about: string; way: string; role: string; gate: boolean; own: boolean; on: boolean; ways: [string, string][];
  lv: number; level: { label: string; min: number; max: number; step: number; unit: string } | null; params: Slide[]; p: Record<string, number | string>; say: string; py: string;
  vote?: number[]; plots?: Plot[];
};
export type Run = Frame & {
  mode: 'all' | 'most'; rules: Rule[]; sig: number[]; ok: boolean;
  search: Res & { trades: [number, number, number, number, number, number][]; eq: number[] }; unseen: Res | null;
  steps: { say: string; res: Res | null }[];
};
type Doc = { name: string; mode: 'all' | 'most'; rules: Spec[] };
type BarsAnswer = { n: number; t: number[]; o: number[]; h: number[]; l: number[]; c: number[] };
type Option = { id: string; name: string; py: string; about: string };

const SPANS = ['2 weeks', '2 months', 'All'] as const;
/** Bars shown by each choice, on one hour bars (the design's 420 and 1,440); other timeframes keep the same time. */
const HOURS: Record<string, number> = { '2 weeks': 420, '2 months': 1440 };

/** What a rule says on one bar, and the colour it is said in. */
function word(r: Rule, i: number, css: boolean): [string, string] {
  const v = r.vote ? r.vote[i] : 0, p = css ? null : P();
  const c = (k: 'ink' | 'low' | 'up' | 'dn') => (p ? p[k] : `var(--${k})`);
  return r.gate ? (v ? ['Pass', c('ink')] : ['Block', c('low')]) : v > 0 ? ['Up', c('up')] : v < 0 ? ['Down', c('dn')] : ['Waiting', c('low')];
}

export default function Rules({ query }: { params: Params; query: URLSearchParams }) {
  const { state } = useApp(), m = state.settings.market;
  const { path } = useRoute(), sheet = path === 'combine/bot', add = query.get('add');
  const [doc, setDoc] = useState<Doc | null>(null), [fail, setFail] = useState<RpcError | null>(null), [note, setNote] = useState<string | null>(null);
  const [pick, setPick] = useState(false), [find, setFind] = useState(''), [span, setSpan] = useState<(typeof SPANS)[number]>('2 weeks');
  const uid = useRef(0), dirty = useRef(false), list = useRef<HTMLDivElement>(null), findBox = useRef<HTMLInputElement>(null);

  // the rules being worked on live in the host; `?add=<indicator>` puts one more under them
  // (asked once: React runs an effect twice in development, and a link must not add its rule twice)
  const asked = useRef(false), took = useRef<string | null>(null);
  useEffect(() => {
    if (add ? took.current === add : asked.current) return;
    took.current = add; asked.current = true;
    type Kept = { name: string; mode: 'all' | 'most'; rules: Omit<Spec, 'uid'>[] };
    const put = (s: Kept) => { setFail(null); setDoc({ name: s.name, mode: s.mode, rules: s.rules.map((r) => ({ ...r, uid: ++uid.current })) }); };
    // a rule that could not be added is said, and the rules that were there still open
    rpc<Kept>('combine.rules', add ? { add } : {})
      .then(put, (e: RpcError) => { if (!add) { setFail(e); return; } setNote(e.message); return rpc<Kept>('combine.rules').then(put, setFail); })
      .finally(() => { took.current = null; });
    if (add) go(path, true);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [add]);
  const change = (f: (d: Doc) => Doc) => { dirty.current = true; setNote(null); setDoc((d) => (d ? f(d) : d)); };
  const rule = (id: number, part: Partial<Spec>) => change((d) => ({ ...d, rules: d.rules.map((r) => (r.uid === id ? { ...r, ...part } : r)) }));

  const ask = useDebounced(doc, 120), key = ask ? JSON.stringify([ask.mode, ask.rules]) : '';
  const run = useRpc<Run>(ask ? 'combine.run' : null, { market: m, mode: ask?.mode, rules: ask?.rules }, [key, m.venue, m.symbol, m.tf]);
  const bars = useRpc<BarsAnswer>('market.bars', { market: m }, [m.venue, m.symbol, m.tf]);
  const opts = useRpc<Option[]>('combine.options');
  // keep what was changed, a little after the last change
  const keep = useDebounced(doc, 400);
  useEffect(() => { if (keep && dirty.current) { dirty.current = false; rpc('combine.save', { name: keep.name, mode: keep.mode, rules: keep.rules }).catch((e: RpcError) => setNote(`These rules could not be saved: ${e.message}`)); } }, [keep]);

  // the last answer stays on the screen while the next one is worked out, and when a change could not be run
  const [a, setA] = useState<Run | null>(null);
  useEffect(() => { if (run.data) setA(run.data); }, [run.data]);
  useEffect(() => { setA(null); }, [m.venue, m.symbol, m.tf]);
  const d: Bars | null = useMemo(() => (bars.data ? { n: bars.data.n, t: bars.data.t, o: nums(bars.data.o), h: nums(bars.data.h), l: nums(bars.data.l), c: nums(bars.data.c) } : null), [bars.data]);
  const live = useMemo(() => (a ? a.rules.filter((r) => r.on && r.vote) : []), [a]);
  const over = useMemo(() => live.flatMap((r) => (r.plots ? fixPlots(r.plots) : [])), [live]);
  const by = useMemo(() => new Map((a?.rules || []).map((r) => [r.uid, r])), [a]);
  const names = useMemo(() => Object.fromEntries((opts.data || []).map((o) => [o.id, o.name])), [opts.data]);

  // ---- the chart: price with what the rules draw and every trade, a lane for each rule, the signal, the account
  const view = useRef({ n: 420, to: 0 }), hov = useRef<[number, number] | null>(null), drag = useRef<[number, number] | null>(null), G = useRef<PaneOut | null>(null);
  const chart = useRef<SurfaceHandle>(null), badge = useRef<Record<number, HTMLSpanElement | null>>({}), when = useRef<HTMLSpanElement>(null), last = useRef<HTMLSpanElement>(null);
  const show = (s: string, n: number, ms: number) => clamp(s === 'All' ? n - 280 : Math.round(HOURS[s] * 36e5 / ms), Math.min(60, n), n);
  // the trades and the account end where the unseen days begin, so weeks and months of the chart end there too
  const edge = a && a.split < a.i1 ? a.split : null;
  const look = (s: string, room?: number) => {
    if (!d || d.n < 2) return;
    const n = show(s, d.n, d.t[1] - d.t[0]);
    view.current = { n, to: (edge === null || s === 'All' ? d.n : Math.max(edge, n)) + (room ?? n * 0.012) };
  };
  useEffect(() => {
    if (!d || d.n < 2) return;
    look('2 weeks', 6);
    setSpan('2 weeks');
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [d, edge]);
  const tell = (i: number) => {
    if (!d) return;
    for (const s of doc?.rules || []) {
      const el = badge.current[s.uid], r = by.get(s.uid);
      if (!el) continue;
      const [t, c] = !s.on ? ['Off', 'var(--low)'] : r && r.vote ? word(r, i, true) : ['', 'var(--low)'];
      if (el.textContent !== t) el.textContent = t;
      el.style.color = c;
    }
    if (when.current) when.current.textContent = dtime(d.t[i]);
    if (last.current) last.current.textContent = px(d.c[i]);
  };
  const paint = (g: CanvasRenderingContext2D, w: number, h: number) => {
    const p = P();
    g.fillStyle = p.well; g.fillRect(0, 0, w, h);
    if (!a || !d || d.n !== a.n) return;
    const vw = view.current, ax = 148, W = w - ax, L = live, bt = 22, LH = L.length > 4 ? 22 : 28, AH = 34, EH = 70, H = h - bt - EH - AH - L.length * LH - 8;
    const v: [number, number] = [vw.to - vw.n, vw.to], bw = W / vw.n, X = (i: number) => (i - v[0] + 0.5) * bw, vis = (i: number) => i >= v[0] - 2 && i <= v[1] + 2;
    const tk = marks(d.t, d.n, v, bw, 92, [12, 24, 48, 96, 168, 336, 720, 1440, 2880], 40);
    const M = pane(g, [0, 0, W, H], d, over, v, { grid: 1, vert: tk.map((q) => Math.round(q[0]) + 0.5), fade: 0.6, head: 1.2, keep: 0.25, thin: 0.8 });
    G.current = M;
    g.save(); g.beginPath(); g.rect(0, 0, W, H); g.clip();
    const big = vw.n > 1600;
    for (const [side, ti, tj, inp, out, net] of a.search.trades) {
      if (tj < v[0] || ti > v[1]) continue;
      const c = side > 0 ? p.up : p.dn, x = X(ti) - bw / 2, y = M.Y(inp), x2 = X(tj), y2 = M.Y(out);
      if (!big) {
        g.strokeStyle = net > 0 ? p.ink : p.low; g.setLineDash(net > 0 ? [] : [2, 3]); g.lineWidth = 1.5; g.beginPath(); g.moveTo(x, y); g.lineTo(x2, y2); g.stroke(); g.setLineDash([]);
        g.fillStyle = p.well; g.strokeStyle = net > 0 ? p.ink : p.low; g.beginPath(); g.arc(x2, y2, 3, 0, 7); g.fill(); g.stroke();
      }
      const k = big ? 3 : 6, yy = y + side * (big ? 2 : 4);
      g.fillStyle = c; g.strokeStyle = p.well; g.lineWidth = 1.5; g.beginPath(); g.moveTo(x, yy); g.lineTo(x - k, yy + side * k * 1.7); g.lineTo(x + k, yy + side * k * 1.7); g.closePath(); g.stroke(); g.fill();
    }
    g.restore();
    g.font = '11px ' + FONT; g.textAlign = 'left'; g.textBaseline = 'middle'; g.fillStyle = p.low;
    for (const q of ticks(M.lo, M.hi, Math.max(2, H / 60))) { const y = M.Y(q); if (y > 10 && y < H - 8) g.fillText(q.toFixed(Math.abs(q) >= 1 ? 2 : 4).replace('.00', ''), W + 10, y); }
    // a lane: runs of the same vote as one bar
    const lane = (s: ArrayLike<number>, y: number, hh: number, al: number) => {
      let i = Math.max(0, Math.floor(v[0]));
      const e = Math.min(d.n - 1, Math.ceil(v[1]));
      while (i <= e) {
        const q = s[i];
        let j = i;
        while (j < e && s[j + 1] === q) j++;
        if (q) { g.fillStyle = q === 2 ? alpha(p.mid, al * 0.55) : alpha(q > 0 ? p.up : p.dn, al); g.fillRect(X(i) - bw / 2, y, Math.max(1, (j - i + 1) * bw - (bw > 2 ? 0.6 : 0)), hh); }
        i = j + 1;
      }
    };
    const cut = (t: string, mx: number) => { if (g.measureText(t).width <= mx) return t; while (t.length > 2 && g.measureText(t + '…').width > mx) t = t.slice(0, -1); return t + '…'; };
    let y = H + 4;
    // with nothing pointed at, the last bar the figures hold
    const at = hov.current && hov.current[0] < W ? clamp(M.at(hov.current[0]), 0, d.n - 1) : undefined, now = at ?? (edge ?? d.n) - 1;
    for (const r of L) {
      lane(r.vote!, y + 4, LH - 8, 0.5);
      g.fillStyle = word(r, now, false)[1]; g.beginPath(); g.arc(W + 15, y + LH / 2, 4, 0, 7); g.fill();
      g.font = '500 12px ' + FONT; g.fillStyle = p.mid; g.fillText(cut(r.name, ax - 34), W + 26, y + LH / 2);
      y += LH;
    }
    lane(a.sig, y + 3, AH - 6, 1);
    g.fillStyle = a.sig[now] > 0 ? p.up : a.sig[now] < 0 ? p.dn : p.low; g.beginPath(); g.arc(W + 15, y + AH / 2, 5, 0, 7); g.fill();
    g.font = '650 13px ' + FONT; g.fillStyle = p.ink; g.fillText((a.mode === 'all' ? 'All' : 'Most') + ' agree', W + 26, y + AH / 2);
    y += AH + 4;
    const eq = a.search.eq, i0 = a.i0, e0 = Math.max(0, Math.floor(v[0]) - i0), e1 = Math.min(eq.length - 1, Math.ceil(v[1]) - i0);
    if (e1 > e0) {
      let lo = 1e9, hi = -1e9;
      for (let i = e0; i <= e1; i++) { lo = Math.min(lo, eq[i]); hi = Math.max(hi, eq[i]); }
      if (hi - lo < 100) { hi += 50; lo -= 50; }
      const Y = (q: number) => y + 6 + (hi - q) / (hi - lo) * (EH - 12), st = Math.max(1, Math.floor(1 / bw / 2));
      g.save(); g.beginPath(); g.rect(0, y, W, EH); g.clip(); g.beginPath();
      let first = true;
      for (let i = e0; i <= e1; i += st) { const x = X(i + i0); if (first) g.moveTo(x, Y(eq[i])); else g.lineTo(x, Y(eq[i])); first = false; }
      g.strokeStyle = p.ink; g.lineWidth = 1.8; g.lineJoin = 'round'; g.stroke();
      g.lineTo(X(e1 + i0), y + EH); g.lineTo(X(e0 + i0), y + EH); g.fillStyle = alpha(p.ink, 0.07); g.fill(); g.restore();
    }
    g.font = '500 12px ' + FONT; g.fillStyle = p.mid; g.fillText('Account', W + 10, y + EH / 2 - 9);
    // the account is not known on the unseen days
    if (edge === null || now < edge) { g.font = '650 15px ' + FONT; g.fillStyle = p.ink; g.fillText('$' + fix(Math.round(eq[clamp(now - i0, 0, eq.length - 1)]), 0), W + 10, y + EH / 2 + 9); }
    if (edge !== null && vis(edge)) {
      const x = Math.round(X(edge)) + 0.5, r = x < W - 150;
      g.strokeStyle = p.yel; g.lineWidth = 1.5; g.beginPath(); g.moveTo(x, 0); g.lineTo(x, h - bt); g.stroke();
      g.font = '600 12px ' + FONT; const t = 'Unseen days from here', tw = g.measureText(t).width, tx = r ? x + 8 : x - 8 - tw;
      // on a ground of its own: trades and lines run through here
      g.fillStyle = alpha(p.well, 0.88); g.beginPath(); g.roundRect(tx - 5, H - 24, tw + 10, 20, 4); g.fill(); g.textAlign = 'left'; g.fillStyle = p.tr; g.fillText(t, tx, H - 14);
    }
    g.strokeStyle = p.ln; g.lineWidth = 1; g.beginPath();
    for (const q of [H + 0.5, h - bt + 0.5]) { g.moveTo(0, Math.round(q) + 0.5); g.lineTo(w, Math.round(q) + 0.5); }
    g.stroke();
    g.font = '11px ' + FONT; g.fillStyle = p.low; g.textAlign = 'center';
    for (const [x, t] of tk) if (x > 24 && x < W - 24) g.fillText(t, x, h - bt / 2);
    if (at !== undefined) { const x = X(at); g.strokeStyle = p.ink; g.beginPath(); g.moveTo(x, 0); g.lineTo(x, h - bt); g.stroke(); }
    tell(now);
  };

  // ---- rule by rule: the result after each rule is added
  const steps = (g: CanvasRenderingContext2D, w: number, h: number) => {
    const p = P(), S = a ? a.steps : [];
    if (!S.length) return;
    const n = S.length, rh = Math.min(30, h / n), lw = 252, mx = Math.max(...S.map((s) => (s.res ? Math.abs(s.res.net) : 0)), 1), W = w - lw - 190;
    const neg = S.some((s) => s.res && s.res.net < 0), pos = S.some((s) => s.res && s.res.net > 0), z0 = lw + (neg ? (pos ? W / 2 : W - 4) : 0), sc = neg && pos ? W / 2 : W;
    g.textBaseline = 'middle';
    S.forEach((s, i) => {
      const y = i * rh + rh / 2;
      g.textAlign = 'left'; g.font = '600 13px ' + FONT; g.fillStyle = p.ink;
      let t = (i ? '+ ' : '') + s.say;
      while (t.length > 4 && g.measureText(t).width > lw - 14) t = t.slice(0, -2);
      g.fillText(t, 0, y);
      if (!s.res) { g.fillStyle = p.mid; g.font = '500 13px ' + FONT; g.fillText('A filter cannot trade alone', z0 + 4, y); return; }
      const l = s.res.net / mx * sc * 0.96, c = s.res.net > 0 ? p.up : p.dn;
      g.fillStyle = i === n - 1 ? c : alpha(c, 0.45); g.beginPath(); g.roundRect(Math.min(z0, z0 + l), y - rh / 2 + 4, Math.max(2, Math.abs(l)), rh - 8, 3); g.fill();
      g.textAlign = 'right'; g.font = '650 15px ' + FONT; g.fillStyle = c; g.fillText(usd(s.res.net), w - 92, y);
      g.font = '500 13px ' + FONT; g.fillStyle = p.mid; g.fillText(s.res.n.toLocaleString('en-US') + ' trades', w, y);
    });
  };

  if (fail && !doc) return <Screen on="rules"><Trouble error={fail} market={m} /></Screen>;
  if ((run.error && !a) || bars.error) return <Screen on="rules"><Trouble error={(bars.error || run.error)!} market={m} /></Screen>;

  const ok = !!a && a.ok, z = a?.search;
  const shown = (opts.data || []).filter((o) => (o.name + ' ' + o.py + ' ' + o.about).toLowerCase().includes(find.trim().toLowerCase()));
  const again = () => chart.current?.paint();
  // Aroon has no middle to mirror a level around (`mid_of` in rules.rs): read that way it never says down
  const buys = (doc?.rules || []).some((s) => { const way = s.way ?? by.get(s.uid)?.way; return s.on && s.id === 'aroon' && (way === 'over' || way === 'dip'); });

  const left = (
    <Card style={{ position: 'relative' }}>
      <div title="Filters always have to pass." style={{ display: 'flex', alignItems: 'center', gap: 10, padding: '12px 14px 10px' }}>
        <span style={{ fontSize: 17, fontWeight: 650, letterSpacing: '-.02em', whiteSpace: 'nowrap' }}>Trade when</span>
        <Pills<'all' | 'most'> list={[['all', 'All'], ['most', 'Most']]} value={doc?.mode || 'all'} onChange={(v) => change((x) => ({ ...x, mode: v }))} label="How many rules must agree" />
        <span style={{ fontSize: 17, fontWeight: 650, letterSpacing: '-.02em' }}>agree</span>
      </div>
      <div ref={list} className="scroll" style={{ flex: 1, minHeight: 0, overflowY: 'auto', overflowX: 'hidden', padding: '0 10px 10px' }}>
        {a && !ok ? <div style={{ padding: '26px 8px 18px', fontSize: 22, lineHeight: 1.2, fontWeight: 650, letterSpacing: '-.03em' }}>Start with one rule that picks a side.</div> : null}
        <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
          {(doc?.rules || []).map((s) => {
            const r = by.get(s.uid), name = r?.name ?? names[s.id] ?? '', way = s.way ?? r?.way;
            return (
              <section key={s.uid} aria-label={name} style={{ background: 'var(--rai)', borderRadius: 12, padding: '10px 14px 12px', opacity: s.on ? 1 : 0.5 }}>
                <div style={{ display: 'flex', alignItems: 'center', gap: 8, height: 30 }}>
                  <span title={r?.say} style={{ fontSize: 17, fontWeight: 650, letterSpacing: '-.02em', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>{name}</span>
                  <span style={{ fontSize: 12, fontWeight: 600, color: 'var(--mid)' }}>{r?.role}</span>
                  <span style={{ flex: 1 }} />
                  <span ref={(el) => { badge.current[s.uid] = el; }} style={{ fontSize: 14, fontWeight: 650, whiteSpace: 'nowrap' }} />
                  <IconBtn n={s.on ? 'eye' : 'eyeoff'} label="Use this rule" onClick={() => rule(s.uid, { on: !s.on })} />
                  <IconBtn n="x" label="Remove this rule" onClick={() => change((x) => ({ ...x, rules: x.rules.filter((q) => q.uid !== s.uid) }))} />
                </div>
                {r && r.ways.length > 1 && way ? <Choice label="Use" list={r.ways} value={way} onChange={(v) => rule(s.uid, { way: v, lv: undefined })} /> : null}
                {r ? r.params.map((q) => <Row key={q.key} label={q.label} min={q.min} max={q.max} step={q.step} value={Number(s.p?.[q.key] ?? q.value)} onChange={(v) => rule(s.uid, { p: { ...r.p, ...s.p, [q.key]: v } })} />) : null}
                {r && r.level && way === r.way ? <Row label={r.level.label} min={r.level.min} max={r.level.max} step={r.level.step} unit={r.level.unit} value={s.lv ?? r.lv} onChange={(v) => rule(s.uid, { lv: v })} /> : null}
              </section>
            );
          })}
        </div>
        {doc && doc.rules.length < 12 ? <B2 icon="plus" h={44} style={{ width: '100%', marginTop: 8, justifyContent: 'center' }} onClick={() => { setFind(''); setPick(true); setTimeout(() => findBox.current?.focus({ preventScroll: true }), 0); }}>Add a rule</B2> : null}
      </div>
      <div style={{ padding: '11px 16px', borderTop: '1px solid var(--ln)', fontSize: 12.5, color: 'var(--mid)' }}>{buys ? 'Aroon above or below a level only buys. The other rules sell too, mirrored.' : 'Shorts use the same rules, mirrored.'} Stop 2%, take 4%.</div>
      {pick ? (
        <div style={{ position: 'absolute', inset: 0, background: 'var(--pan)', display: 'flex', flexDirection: 'column', borderRadius: 12 }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 8, padding: '12px 12px 10px' }}>
            <div style={{ flex: 1, display: 'flex', alignItems: 'center', gap: 8, height: 38, borderRadius: 9, background: 'var(--rai)', padding: '0 12px', color: 'var(--low)' }}>
              <Icon n="search" s={15} />
              <input ref={findBox} value={find} onChange={(e) => setFind(e.target.value)} onKeyDown={(e) => { if (e.key === 'Escape') setPick(false); }} aria-label="Search rules" placeholder="Search" spellCheck={false} autoComplete="off" style={{ flex: 1, minWidth: 0, border: 0, outline: 'none', background: 'transparent', color: 'var(--ink)', font: '500 14px/1 var(--font)' }} />
            </div>
            <button type="button" aria-label="Close" onClick={() => setPick(false)} style={{ width: 38, height: 38, border: 0, borderRadius: 9, display: 'grid', placeItems: 'center', background: 'var(--rai)', color: 'var(--mid)' }}><Icon n="x" s={14} /></button>
          </div>
          <div className="scroll" style={{ flex: 1, minHeight: 0, overflowY: 'auto', padding: '0 6px 8px' }}>
            {shown.map((o) => (
              <button key={o.id} type="button" className="row-hover" onClick={() => { change((x) => ({ ...x, rules: [...x.rules, { uid: ++uid.current, id: o.id, on: true }] })); setPick(false); setTimeout(() => { if (list.current) list.current.scrollTop = 1e5; }, 200); }}
                style={{ display: 'flex', flexDirection: 'column', gap: 3, width: '100%', padding: '8px 10px', border: 0, borderRadius: 8, background: 'transparent', color: 'var(--ink)', textAlign: 'left', font: '500 12.5px/1.3 var(--font)' }}>
                <span style={{ fontSize: 14, fontWeight: 650 }}>{o.name}</span><span style={{ color: 'var(--mid)' }}>{o.about}</span>
              </button>
            ))}
            {opts.data && !shown.length ? <div style={{ padding: '14px 10px', fontSize: 13, color: 'var(--mid)' }}>Nothing is called that.</div> : null}
          </div>
        </div>
      ) : null}
    </Card>
  );

  const hero = (
    <div style={{ borderRadius: 12, padding: '14px 18px', display: 'flex', flexDirection: 'column', justifyContent: 'space-between', background: !z ? 'var(--pan)' : z.n ? (z.net > 0 ? 'var(--up)' : 'var(--dn)') : 'var(--ln)', color: z?.n ? 'var(--inkon)' : 'var(--ink)' }}>
      <span style={{ fontSize: 46, lineHeight: 0.95, fontWeight: 650, letterSpacing: '-.05em', minHeight: 44 }}>{z ? (z.n ? usd(z.net) : '$0') : ''}</span>
      <div>
        <div style={{ fontSize: 13.5, fontWeight: 600 }}>{a ? `on ${money(a.cap, 0, false)} in ${Math.round(a.days.search)} days` : ''}</div>
        {a ? <Kept f={a} /> : null}
      </div>
    </div>
  );
  const right = (
    <div style={{ minWidth: 0, minHeight: 0, display: 'flex', flexDirection: 'column', gap: 8 }}>
      <div style={{ display: 'grid', gridTemplateColumns: '344px minmax(0,1fr)', gap: 8, height: 112, flex: 'none' }}>
        {hero}
        <Card>
          <div style={{ flex: 1, display: 'grid', gridTemplateColumns: 'repeat(3,minmax(0,1fr))', alignItems: 'center', padding: '0 22px' }}>
            <Fig v={z ? String(z.n) : ''} l="Trades" />
            <Fig v={z ? (z.n ? Math.round(z.win * 100) + '%' : '0%') : ''} l="Won" />
            <Fig v={z ? (z.n ? '-' + (z.dd * 100).toFixed(0) + '%' : '0%') : ''} l="Worst drop" />
          </div>
        </Card>
      </div>
      <Card style={{ flex: 1, minHeight: 0 }}>
        <div style={{ height: 44, flex: 'none', display: 'flex', alignItems: 'center', gap: 10, padding: '0 10px 0 14px', borderBottom: '1px solid var(--ln)' }}>
          <Coin s={m.symbol} z={20} />
          <span style={{ fontSize: 15, fontWeight: 650 }}>{title(m)}</span>
          <span ref={when} style={{ fontSize: 13, color: 'var(--mid)' }} />
          <span ref={last} style={{ fontSize: 15, fontWeight: 650 }} />
          <span style={{ flex: 1 }} />
          <Pills list={SPANS} value={span} label="How much of the chart" onChange={(k) => { setSpan(k); look(k); }} />
        </div>
        <div style={{ flex: 1, minHeight: 0 }}>
          <Surface ref={chart} paint={paint} label="Price, one lane for every rule, and the hours when all agree" style={{ cursor: 'crosshair' }}
            onPointerMove={(e) => { const q = pt(e.currentTarget, e), g = G.current; if (drag.current && g && d) view.current.to = clamp(drag.current[1] - (q[0] - drag.current[0]) / g.bw, view.current.n * 0.8, d.n + view.current.n * 0.3); hov.current = q; again(); }}
            onPointerLeave={() => { hov.current = null; again(); }}
            onPointerDown={(e) => { drag.current = [pt(e.currentTarget, e)[0], view.current.to]; try { e.currentTarget.setPointerCapture(e.pointerId); } catch { /* not a real pointer */ } }}
            onPointerUp={() => { drag.current = null; }}
            onWheel={(e) => { const g = G.current; if (!g || !d) return; const vw = view.current, at = g.at(pt(e.currentTarget, e)[0]), n = clamp(vw.n * (e.deltaY > 0 ? 1.12 : 0.89), Math.min(60, d.n), d.n); vw.to = Math.min(at + (vw.to - at) * n / vw.n, d.n + n * 0.3); vw.n = n; again(); }} />
        </div>
      </Card>
      <Card style={{ height: 118, flex: 'none' }}>
        <div style={{ display: 'flex', gap: 22, padding: '14px 20px 14px 18px', flex: 1, minHeight: 0 }}>
          <div style={{ width: 104, flex: 'none', fontSize: 17, lineHeight: 1.2, fontWeight: 650, letterSpacing: '-.02em' }}>Rule by rule</div>
          <div style={{ flex: 1, minWidth: 0 }}><Surface paint={steps} label="Net profit after each rule is added" /></div>
        </div>
      </Card>
    </div>
  );

  return (
    <Screen on="rules" right={<B2 kind="main" icon="bot" h={38} style={{ padding: '0 18px', opacity: ok ? 1 : 0.4, pointerEvents: ok ? 'auto' : 'none' }} onClick={() => go('combine/bot')}>Make it a bot</B2>}>
      <div style={{ flex: 1, minHeight: 0, display: 'grid', gridTemplateColumns: '392px minmax(0,1fr)', gap: 8 }}>{left}{right}</div>
      {sheet && doc ? <BotSheet market={m} mode={doc.mode} rules={doc.rules} name={doc.name} onName={(name) => change((x) => ({ ...x, name }))} run={a} onClose={() => go('combine')} /> : null}
      {note || (run.error && a) ? <div role="alert" style={{ position: 'fixed', left: '50%', bottom: 40, transform: 'translateX(-50%)', zIndex: 40, background: 'var(--rai)', border: '1px solid var(--ln)', borderRadius: 8, padding: '8px 14px', fontSize: 13, color: 'var(--dn)' }}>{note || run.error?.message}</div> : null}
    </Screen>
  );
}
