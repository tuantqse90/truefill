// Optimise: try every pair of two of the bot's numbers on the search stretch, then the same pairs on the unseen
// days. The host does it as a job (`test.optimise`) and keeps the finished result (`test.optimised`); this screen
// asks, shows progress, draws the columns, and writes a picked pair into the bot's file.
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { GRID, R, useApp } from '../../app';
import { BotBar, botPath, Market, useBot } from '../../bot';
import { pt, Surface, SurfaceHandle } from '../../chart/Surface';
import { clamp, dtime, money } from '../../fmt';
import { Screen } from '../../router';
import { follow, Job, rpc, RpcError } from '../../rpc';
import { alpha, FONT, P } from '../../theme';
import { B2, Card, Grow, Icon, Named, Panel, Pills } from '../../ui';
import { BotError, BotTrouble, Brief, calm, daysText, marketName, Num, numText, pairText, paramName, Problem, Say, writeNumbers } from './common';

/** `stopped`: why there is no figure of the unseen days, when the bot stopped only there. */
type Row = { params: Record<string, number>; search: Brief; unseen: Brief | null; stopped?: string };
type Range = { from: number; to: number; step: number };
type Result = {
  file: string; market: Market; keys: string[]; values: number[][]; rows: Row[]; best: number | null; honest: number | null; both: number; top: number[]; cells: number;
  days: { search: number; unseen: number }; numbers: Num[]; asked?: Record<string, Range | number[]>; t: number;
};
type Progress = { done: number; total: number };
/** The searches whose unseen days were on show since the app was opened: every setting picked after that was picked with them, wherever the switch
 *  stands and also when the screen was left in between. */
const shown = new Set<string>();
const nameOf = (r: Result) => `${r.file} ${r.t}`;
type About = { bots: { params: Num[] }[]; error?: BotError | null; printed?: string | null };
/** One axis of the form: which number, and its range as the person typed it. */
type Axis = { name: string; from: string; to: string; step: string };

const tidy = (x: number) => String(+x.toFixed(6));
/** A value of a number as the form shows it (a share as per cent), and back. */
const show = (v: number, p?: Num) => (p?.percent ? tidy(v * 100) + '%' : tidy(v));
const read = (s: string, p?: Num) => { const v = Number(s.replace(/[%\s,]/g, '')); return s.trim() === '' || !isFinite(v) ? NaN : p?.percent ? v / 100 : v; };

/** The range a number is searched over when nothing was asked before: its own (`Param(15, 5, 60)`), in twelve steps. */
function start(p: Num): Axis {
  const lo = p.lo ?? p.value / 2, hi = p.hi ?? p.value * 2, raw = (hi - lo) / 11;
  // a round step near a twelfth of the range: 1, 2, 2.5 or 5 times a power of ten
  const ten = raw > 0 ? 10 ** Math.floor(Math.log10(raw)) : 1, round = [1, 2, 2.5, 5, 10].map((m) => m * ten).reduce((a, b) => (Math.abs(b - raw) < Math.abs(a - raw) ? b : a));
  const step = p.step || (p.whole ? Math.max(1, Math.round(raw)) : raw > 0 ? round : 1);
  return { name: p.name, from: show(lo, p), to: show(hi, p), step: show(step, p) };
}
/** The range of an axis as numbers and how many values it holds, or null when it can not be read. */
function rangeOf(a: Axis, p?: Num): (Range & { n: number }) | null {
  const from = read(a.from, p), to = read(a.to, p), step = read(a.step, p);
  if (!(step > 0) || !(to >= from)) return null;
  return { from, to, step, n: Math.floor((to - from) / step + 1e-9) + 1 };
}

/** Profit for every pair as columns: height is profit a day, blue up, orange down, the picked one yellow. */
function Columns({ res, sel, mode, onPick }: { res: Result; sel: number; mode: number; onPick: (row: number) => void }) {
  const s = useRef<SurfaceHandle>(null);
  const v = useRef({ yaw: -0.62, pitch: 0.62, mix: calm() ? mode : 0, hov: -1, polys: [] as [number[][], number][], drag: null as null | [number, number, number, number], moved: 0 }).current;
  const names = res.keys.map(paramName), A = res.values[0], B = res.values[1] || [0], nF = A.length, nS = B.length;
  // which row of the answer each cell is, and what a day earned there on each stretch
  const grid = useMemo(() => {
    const at = new Map<string, number>(); res.rows.forEach((r, k) => at.set(res.keys.map((key) => r.params[key]).join('|'), k));
    const cells: { f: number; s: number; row: number; a: number; b: number; none: boolean }[] = [];
    // the search has its own scale: with the unseen days in it the heights would tell of them
    let top = 1e-9, both = 1e-9;
    for (let f = 0; f < nF; f++) for (let q = 0; q < nS; q++) {
      const row = at.get(res.keys.length > 1 ? `${A[f]}|${B[q]}` : String(A[f]));
      if (row === undefined) continue;
      const r = res.rows[row], a = res.days.search > 0 ? r.search.net / res.days.search : 0, b = r.unseen && res.days.unseen > 0 ? r.unseen.net / res.days.unseen : 0;
      top = Math.max(top, Math.abs(a)); both = Math.max(both, Math.abs(a), Math.abs(b)); cells.push({ f, s: q, row, a, b, none: !r.unseen });
    }
    return { cells, top, both };
  }, [res, A, B, nF, nS]);

  useEffect(() => {
    if (calm()) { v.mix = mode; s.current?.paint(); return; }
    let raf = 0, prev = 0;
    const tick = (now: number) => {
      const dt = prev ? Math.min(0.1, (now - prev) / 1000) : 0.016; prev = now;
      v.mix += clamp(mode - v.mix, -dt * 1.5, dt * 1.5); s.current?.paint();
      if (Math.abs(mode - v.mix) > 1e-4) raf = requestAnimationFrame(tick); else v.mix = mode;
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [mode, v]);

  const paint = (g: CanvasRenderingContext2D, w: number, h: number) => {
    const p = P(), u = Math.max(nF, nS, 4) / 12, S = Math.min(w / 18.4, h / 11.8) / u, cx = w / 2, cy = h * 0.57, cyw = Math.cos(v.yaw), syw = Math.sin(v.yaw), cp = Math.cos(v.pitch), spt = Math.sin(v.pitch);
    g.fillStyle = p.pan; g.fillRect(0, 0, w, h); v.polys = [];
    const pr = (x: number, y: number, z: number) => { const X = x * cyw - y * syw, Y = x * syw + y * cyw, d = 1 + (Y * cp - z * spt * 0.2) / (46 * u); return [cx + X * S / d, cy + (Y * spt - z * cp) * S / d, Y]; };
    const poly = (q: number[][], c: string, st?: string) => { g.beginPath(); q.forEach((a, i) => (i ? g.lineTo(a[0], a[1]) : g.moveTo(a[0], a[1]))); g.closePath(); g.fillStyle = c; g.fill(); if (st) { g.strokeStyle = st; g.lineWidth = 1; g.stroke(); } };
    const shade = (c: string, k: number) => { const n = parseInt(c.slice(1), 16), f = (x: number) => Math.round(clamp(x * k, 0, 255)); return `rgb(${f(n >> 16)},${f((n >> 8) & 255)},${f(n & 255)})`; };
    const most = grid.top * (1 - v.mix) + grid.both * v.mix;
    const cell = grid.cells.map((c) => { const val = c.a * (1 - v.mix) + c.b * v.mix, x = c.f - nF / 2, y = nS / 2 - 1 - c.s; return { ...c, v: val, z: val / most * 2.6 * u, x, y, d: pr(x + 0.5, y + 0.5, 0)[2] }; }).sort((a, b) => a.d - b.d);
    const column = (q: (typeof cell)[number]) => {
      const { x, y, z } = q, e = 0.1, x0 = x + e, x1 = x + 1 - e, y0 = y + e, y1 = y + 1 - e, on = sel === q.row, hv = v.hov === q.row, none = v.mix > 0.5 && q.none, base = on ? p.yel : none ? p.mid : z >= 0 ? p.up : p.dn;
      const t = on ? 1 : 0.42 + 0.58 * clamp(Math.abs(q.v) / most, 0, 1), k = t * (hv ? 1.25 : 1), c = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
      const top = c.map(([a, b]) => pr(a, b, z)), bot = c.map(([a, b]) => pr(a, b, 0)), hiT = z >= 0 ? top : bot, hiB = z >= 0 ? bot : top;
      for (let i = 0; i < 4; i++) { const j = (i + 1) % 4, nx = [0, 1, 0, -1][i], ny = [-1, 0, 1, 0][i], face = nx * syw + ny * cyw; if (face <= 0) continue; poly([hiT[i], hiT[j], hiB[j], hiB[i]], shade(base, k * (0.5 + 0.28 * Math.abs(nx * cyw - ny * syw)))); }
      poly(hiT, shade(base, k), p.pan); v.polys.push([hiT, q.row]);
    };
    cell.filter((q) => q.z < 0).forEach(column);
    g.strokeStyle = alpha(p.low, 0.28); g.lineWidth = 1; g.beginPath();
    for (let i = 0; i <= nF; i++) { const a = pr(i - nF / 2, -nS / 2, 0), b = pr(i - nF / 2, nS / 2, 0); g.moveTo(a[0], a[1]); g.lineTo(b[0], b[1]); }
    for (let i = 0; i <= nS; i++) { const a = pr(-nF / 2, i - nS / 2, 0), b = pr(nF / 2, i - nS / 2, 0); g.moveTo(a[0], a[1]); g.lineTo(b[0], b[1]); }
    g.stroke();
    cell.filter((q) => q.z >= 0).forEach(column);
    g.font = '12px ' + FONT; g.fillStyle = p.mid; g.textAlign = 'center'; g.textBaseline = 'middle';
    const lab = (t: string, x: number, y: number) => { g.strokeStyle = p.pan; g.lineWidth = 5; g.lineJoin = 'round'; g.strokeText(t, x, y); g.fillText(t, x, y); };
    const fy = cyw > 0 ? nS / 2 + 0.9 * u : -nS / 2 - 0.9 * u, side = syw > 0 ? 1 : -1, eF = Math.max(1, Math.ceil(nF / 6)), eS = Math.max(1, Math.ceil(nS / 6)), info = (k: number) => res.numbers.find((n) => n.name === res.keys[k]);
    A.forEach((x, i) => { if (i % eF === 0 || i === nF - 1) { const q = pr(i - nF / 2 + 0.5, fy, 0); lab(numText(x, info(0)), q[0], q[1]); } });
    if (res.keys.length > 1) B.forEach((x, i) => { if (i % eS === 0) { const q = pr(side * (nF / 2 + 1 * u), nS / 2 - 0.5 - i, 0); lab(numText(x, info(1)), q[0], q[1]); } });
    g.font = '600 13px ' + FONT; g.fillStyle = p.ink;
    let q = pr(0, fy + Math.sign(fy) * 1.5 * u, 0); lab(names[0], q[0], q[1]);
    if (res.keys.length > 1) { q = pr(side * (nF / 2 + 2.6 * u), 0, 0); lab(names[1], q[0], q[1]); }
    const c = cell.find((z) => z.row === sel);
    if (c) {
      const r = res.rows[c.row], net = v.mix > 0.5 && r.unseen ? r.unseen.net : r.search.net, tp = pr(c.x + 0.5, c.y + 0.5, Math.max(0, c.z)), tx = pairText(res.keys, r.params, res.numbers) + '   ' + (v.mix > 0.5 && r.stopped ? 'Stopped' : money(net, 0));
      g.font = '700 14px ' + FONT; const tw = g.measureText(tx).width + 22, bx = clamp(tp[0], tw / 2 + 4, w - tw / 2 - 4);
      g.strokeStyle = p.yel; g.lineWidth = 2; g.beginPath(); g.moveTo(tp[0], tp[1]); g.lineTo(tp[0], tp[1] - 34); g.stroke();
      g.fillStyle = p.yel; g.beginPath(); g.roundRect(bx - tw / 2, tp[1] - 62, tw, 28, 6); g.fill(); g.fillStyle = '#060708'; g.fillText(tx, bx, tp[1] - 47.5);
    }
  };
  const hit = (q: [number, number]) => {
    for (let i = v.polys.length - 1; i >= 0; i--) {
      const p = v.polys[i][0]; let ins = false;
      for (let a = 0, b = 3; a < 4; b = a++) if ((p[a][1] > q[1]) !== (p[b][1] > q[1]) && q[0] < (p[b][0] - p[a][0]) * (q[1] - p[a][1]) / (p[b][1] - p[a][1]) + p[a][0]) ins = !ins;
      if (ins) return v.polys[i][1];
    }
    return -1;
  };
  return (
    <Surface ref={s} paint={paint} label={`Profit for ${res.cells} sets of numbers, as columns`} style={{ touchAction: 'none', cursor: 'grab' }}
      onPointerDown={(e) => { v.drag = [e.clientX, e.clientY, v.yaw, v.pitch]; v.moved = 0; try { e.currentTarget.setPointerCapture(e.pointerId); } catch { /* not a real pointer */ } }}
      onPointerMove={(e) => {
        if (v.drag) { const x = e.clientX - v.drag[0], y = e.clientY - v.drag[1]; v.moved = Math.max(v.moved, Math.abs(x) + Math.abs(y)); v.yaw = v.drag[2] - x * 0.008; v.pitch = clamp(v.drag[3] + y * 0.006, 0.25, 1.25); }
        else v.hov = hit(pt(e.currentTarget, e));
        s.current?.paint();
      }}
      onPointerUp={(e) => { if (v.moved < 5) { const row = hit(pt(e.currentTarget, e)); if (row >= 0) onPick(row); } v.drag = null; }}
      onPointerLeave={() => { if (!v.drag && v.hov !== -1) { v.hov = -1; s.current?.paint(); } }} />
  );
}

const inputCss = { height: 34, boxSizing: 'border-box', border: '1px solid var(--ln)', borderRadius: 8, background: 'var(--well)', color: 'var(--ink)', font: '550 13px/1 var(--font)', padding: '0 10px', width: '100%', minWidth: 0, outline: 'none' } as const;

const Optimise: Screen = ({ params }) => {
  const file = params.file, bot = useBot(file), reloadBot = bot.reload, { state } = useApp();
  const [about, setAbout] = useState<About | null>(null), [res, setRes] = useState<Result | null>(null), [ready, setReady] = useState(false), [err, setErr] = useState<RpcError | null>(null);
  const [job, setJob] = useState<Job<Result, Progress> | null>(null), [form, setForm] = useState(false), [axes, setAxes] = useState<Axis[]>([]), [note, setNote] = useState<string | null>(null), [trouble, setTrouble] = useState<BotError | null>(null);
  const [sel, setSel] = useState(-1), [peeked, setPeeked] = useState(false), [mode, setMode] = useState<'Searched' | 'Unseen'>('Searched'), [busy, setBusy] = useState(false), [failed, setFailed] = useState<string | null>(null);
  const live = useRef(true), turn = useRef(0);
  useEffect(() => { live.current = true; return () => { live.current = false; }; }, []);

  const nums = about?.bots[0]?.params || [];
  // opens on what the search alone found: `honest` was picked by looking at the unseen days, its figure there is too good (#844)
  const showResult = useCallback((r: Result) => { setRes(r); setSel(r.best ?? 0); setPeeked(false); setMode('Searched'); setForm(false); }, []);
  /** Watch a search until it ends: its result is shown and kept, a stopped one changes nothing. */
  const watch = useCallback(async (id: string) => {
    const me = turn.current;
    try {
      const j = await follow<Result, Progress>(id, (x) => { if (live.current && me === turn.current) setJob(x); });
      if (!live.current || me !== turn.current) return;
      setJob(null);
      if (j.state === 'done' && j.result) { showResult(j.result); void reloadBot(); }
      else if (j.state === 'cancelled') { setForm(true); setNote('Stopped. Nothing was kept.'); }
      else if (j.error?.code === 'bot') { const e = j.error as { message: string; detail?: BotError | null }; setTrouble(e.detail?.type ? e.detail : { type: 'Error', message: e.message }); }
      else { setForm(true); setNote(j.error?.message || 'The search did not finish.'); }
    } catch (e) { if (live.current && me === turn.current) { setJob(null); setForm(true); setNote((e as RpcError).message); } }
  }, [showResult, reloadBot]);

  // opening: the bot's numbers, the search kept from last time, and a search still running for this bot
  useEffect(() => {
    const me = ++turn.current;
    setAbout(null); setRes(null); setReady(false); setErr(null); setJob(null); setForm(false); setNote(null); setTrouble(null); setAxes([]);
    Promise.all([rpc<About>('bots.describe', { file }), rpc<Result | null>('test.optimised', { file }), rpc<Job<Result, Progress>[]>('job.list', { kind: 'optimise' })]).then(([a, r, jobs]) => {
      if (!live.current || me !== turn.current) return;
      setAbout(a);
      const ps = a.bots[0]?.params || [];
      const asked = r?.asked && r.keys.every((k) => ps.some((p) => p.name === k)) ? r.keys.map((k): Axis | null => { const x = r.asked![k], p = ps.find((q) => q.name === k); return x && !Array.isArray(x) ? { name: k, from: show(x.from, p), to: show(x.to, p), step: show(x.step, p) } : null; }) : [];
      setAxes(asked.length && asked.every((x) => x) ? (asked as Axis[]) : ps.slice(0, 2).map(start));
      if (r) showResult(r);
      setReady(true);
      const running = jobs.find((j) => j.state === 'running' && j.about?.file === file);
      if (running) { setJob(running); void watch(running.id); }
    }, (e) => { if (live.current && me === turn.current) setErr(e); });
  }, [file, showResult, watch]);

  const ranges = axes.map((a) => rangeOf(a, nums.find((p) => p.name === a.name)));
  const cells = ranges.every((r) => r) ? ranges.reduce((n, r) => n * r!.n, 1) : 0;
  const fine = cells > 0 && cells <= 20000 && ranges.every((r) => r && r.n <= 400) && new Set(axes.map((a) => a.name)).size === axes.length;
  const run = async () => {
    if (!fine) return;
    setNote(null); setTrouble(null);
    try {
      const { job: id } = await rpc<{ job: string }>('test.optimise', { file, order: axes.map((a) => a.name), grid: Object.fromEntries(axes.map((a, k) => [a.name, { from: ranges[k]!.from, to: ranges[k]!.to, step: ranges[k]!.step }])) });
      setJob({ id, kind: 'optimise', about: { file }, state: 'running', progress: null, started: Date.now(), ended: 0, result: null, error: null });
      void watch(id);
    } catch (e) { setNote((e as RpcError).message); }
  };
  const stop = () => { if (job) void rpc('job.cancel', { id: job.id }).catch(() => undefined); };
  const setAxis = (k: number, patch: Partial<Axis>) => setAxes((list) => list.map((a, i) => (i === k ? { ...a, ...patch } : a)));
  const pickName = (k: number, name: string) => { const p = nums.find((q) => q.name === name); if (p) setAxes((list) => list.map((a, i) => (i === k ? start(p) : a))); };

  const working = !!job && job.state === 'running';
  const hasResult = !!res && !form && !working && !trouble;
  const bar = <BotBar file={file} on="Optimise" meta={bot.meta} onMarket={(m) => void bot.setMarket(m)} next={hasResult ? ['Next: check true fill', botPath(file, 'fill'), 'layers'] : null} />;
  if (err) return <>{bar}<Problem file={file} error={err} /></>;
  if (about?.error) return <>{bar}<BotTrouble file={file} error={about.error} printed={about.printed} /></>;
  if (trouble) return <>{bar}<BotTrouble file={file} error={trouble} more={<B2 onClick={() => setTrouble(null)}>Back to the search</B2>} /></>;
  if (!ready || !about) return <>{bar}<main style={{ ...GRID, gridTemplateColumns: 'minmax(0,1fr) 320px' }}><Card /><Card /></main></>;
  if (!nums.length) return <>{bar}<Say icon="cube" title="This bot has no numbers to search" actions={<B2 kind="ink" icon="code" to={botPath(file, 'code')}>Open the code</B2>}>A number written as Param(15, 5, 60) can be searched from 5 to 60.</Say></>;

  // ---- a search is running
  if (working) {
    const pr = job.progress, share = pr && pr.total ? clamp(pr.done / pr.total, 0, 1) : 0;
    return (
      <>{bar}
        <main style={{ flex: 1, minHeight: 0, display: 'flex', padding: 8, boxSizing: 'border-box' }}>
          <Card style={{ flex: 1 }}>
            <div style={{ flex: 1, display: 'grid', placeItems: 'center' }}>
              <div style={{ width: 440, display: 'flex', flexDirection: 'column', gap: 14 }}>
                <div style={{ display: 'flex', alignItems: 'baseline' }}>
                  <span style={{ fontSize: 30, fontWeight: 650, letterSpacing: '-.03em' }}>Searching</span><Grow />
                  <span style={{ fontSize: 30, fontWeight: 650, letterSpacing: '-.03em' }}>{Math.floor(share * 100)}%</span>
                </div>
                <div role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.floor(share * 100)} style={{ height: 8, borderRadius: 4, background: 'var(--rai)', overflow: 'hidden' }}><div style={{ height: 8, width: share * 100 + '%', background: 'var(--ink)' }} /></div>
                <div style={{ display: 'flex', alignItems: 'center', fontSize: 13, color: 'var(--mid)' }}>
                  <span>{pr ? `${pr.done.toLocaleString('en-US')} of ${pr.total.toLocaleString('en-US')} tests` : 'Starting'}</span><Grow />
                  <B2 icon="stop" onClick={stop}>Stop</B2>
                </div>
              </div>
            </div>
          </Card>
        </main>
      </>
    );
  }

  // ---- the form: which numbers, over what range
  if (!res || form) {
    // a search sends no account of its own: the host takes the one in Settings (`Setup::on`, crates/host/src/cmd/test.rs)
    const own = state.settings, venue = bot.meta?.market?.venue, fee = venue ? own.fees?.[venue] ?? 0.00028 : null;
    const count = (k: number) => { const r = ranges[k]; return r ? (r.n > 400 ? 'At most 400' : `${r.n} values`) : 'Not a range'; };
    return (
      <>{bar}
        <main style={{ flex: 1, minHeight: 0, display: 'flex', padding: 8, boxSizing: 'border-box' }}>
          <Card style={{ flex: 1 }}>
            <div style={{ flex: 1, display: 'grid', placeItems: 'center' }}>
              <div style={{ width: 620, display: 'flex', flexDirection: 'column', gap: 16 }}>
                <div style={{ fontSize: 30, fontWeight: 650, letterSpacing: '-.03em', lineHeight: 1.1 }}>Search the bot's numbers</div>
                <div style={{ display: 'grid', gridTemplateColumns: 'minmax(0,1.3fr) repeat(3,minmax(0,1fr)) 92px', gap: '8px 10px', alignItems: 'center', fontSize: 12.5 }}>
                  {['Number', 'From', 'To', 'Step', ''].map((x, i) => <span key={i} style={{ color: 'var(--low)' }}>{x}</span>)}
                  {axes.map((a, k) => (
                    <FormRow key={k} a={a} nums={nums} taken={axes.filter((_, i) => i !== k).map((x) => x.name)} bad={!ranges[k] || ranges[k]!.n > 400} count={count(k)} onName={(n) => pickName(k, n)} onChange={(patch) => setAxis(k, patch)} onEnter={() => void run()} />
                  ))}
                </div>
                <div style={{ display: 'flex', gap: 8, alignItems: 'center' }}>
                  {axes.length < 2 && nums.length > axes.length ? <B2 kind="ghost" icon="plus" onClick={() => { const p = nums.find((q) => !axes.some((a) => a.name === q.name)); if (p) setAxes((l) => [...l, start(p)]); }}>Add a second number</B2> : null}
                  {axes.length > 1 ? <B2 kind="ghost" icon="x" onClick={() => setAxes((l) => l.slice(0, 1))}>Search one number only</B2> : null}
                  <Grow />
                  {res ? <B2 onClick={() => { setForm(false); setNote(null); }}>Back to the result</B2> : null}
                  <B2 kind="main" icon="play" disabled={!fine} onClick={() => void run()}>{fine ? `Test ${cells.toLocaleString('en-US')} ${axes.length > 1 ? 'pairs' : 'values'}` : cells > 20000 ? 'At most 20,000 at once' : 'Test them'}</B2>
                </div>
                {fee !== null ? <div style={{ fontSize: 12.5, color: 'var(--low)', textAlign: 'right' }}>Deposit ${own.cash.toLocaleString('en-US', { maximumFractionDigits: 2 })}, leverage {+(own.lev ?? 1).toFixed(2)}x, fee {+(fee * 100).toFixed(5)}%, from Settings</div> : null}
                {note ? <div role="status" style={{ fontSize: 13, color: 'var(--mid)' }}>{note.charAt(0).toUpperCase() + note.slice(1)}</div> : null}
              </div>
            </div>
          </Card>
        </main>
      </>
    );
  }

  // ---- the result
  // a setting picked once the unseen days were on show was picked with them
  const pick = (k: number) => { setSel(k); setPeeked(shown.has(nameOf(res))); };
  const turnTo = (m: 'Searched' | 'Unseen') => { if (m === 'Unseen') shown.add(nameOf(res)); setMode(m); };
  // nothing on this screen reads the unseen days until the person asks for them
  const row = res.rows[sel] || res.rows[0], two = res.rows.some((r) => r.unseen || r.stopped), late = two && mode === 'Unseen', label = res.keys.map(paramName).join(' and ').replace(/ and (\w)/, (_, c) => ' and ' + c.toLowerCase());
  const head = !two ? `${res.cells} tested, ${res.days.unseen > 0 ? 'no figure of the unseen days' : 'no days kept unseen'}`
    : !late ? `${res.rows.filter((r) => r.search.net > 0).length} of ${res.cells} made money in the search`
    : res.rows.every((r) => r.stopped) ? `${res.cells} tested, the bot stopped on the unseen days` : `${res.both} of ${res.cells} made money in both periods`;
  const text = (r: Row) => pairText(res.keys, r.params, res.numbers), tone = (x: number) => (x >= 0 ? 'var(--up)' : 'var(--dn)');
  const same = res.keys.every((k) => { const p = nums.find((q) => q.name === k); return p && Math.abs(p.value - row.params[k]) < 1e-12; });
  const use = async () => {
    setBusy(true); setFailed(null);
    try { await writeNumbers(file, row.params); setAbout(await rpc<About>('bots.describe', { file })); void reloadBot(); } catch (e) { setFailed((e as RpcError).message); } finally { setBusy(false); }
  };
  const fig = (title: string, b: Brief | null, why?: string) => (
    <div style={{ padding: '14px 16px 12px', borderTop: '1px solid var(--ln)' }}>
      <div style={{ fontSize: 13, color: 'var(--mid)' }}>{title}</div>
      <div style={{ fontSize: why ? 34 : 58, lineHeight: 1.05, fontWeight: 650, letterSpacing: '-.045em', whiteSpace: 'nowrap', color: b ? tone(b.net) : why ? 'var(--dn)' : 'var(--low)' }}>{b ? money(b.net, 0) : why ? 'Bot stopped' : 'None'}</div>
      {why ? <div style={{ fontSize: 12.5, lineHeight: 1.4, color: 'var(--mid)', marginTop: 6, overflowWrap: 'anywhere' }}>Tested alone on those days, the bot stopped. {why}</div> : null}
      {b ? <div style={{ display: 'flex', gap: 18, fontSize: 12.5, color: 'var(--mid)', marginTop: 4 }}><span>Worst drop <span style={{ color: 'var(--ink)', fontWeight: 600 }}>{(b.dd * 100).toFixed(1)}%</span></span><span>Trades <span style={{ color: 'var(--ink)', fontWeight: 600 }}>{b.n}</span></span></div> : null}
    </div>
  );
  const chip = (title: string, k: number | null) => (k === null || !res.rows[k] ? null : (
    <button type="button" onClick={() => pick(k)} style={{ display: 'inline-flex', alignItems: 'center', gap: 8, height: 30, padding: '0 11px', border: 0, borderRadius: 8, background: sel === k ? 'var(--sel)' : 'var(--rai)', color: 'var(--mid)', font: '550 12.5px/1 var(--font)', whiteSpace: 'nowrap', pointerEvents: 'auto' }}>
      {title}<span style={{ color: 'var(--ink)', fontWeight: 650 }}>{text(res.rows[k])}</span>
    </button>
  ));
  const cols = { display: 'grid', gridTemplateColumns: late ? 'minmax(0,1fr) 82px 78px' : 'minmax(0,1fr) 82px', alignItems: 'center', padding: '0 14px', textAlign: 'right' } as const;
  return (
    <>{bar}
      <main style={{ ...GRID, gridTemplateColumns: 'minmax(0,1fr) 320px' }}>
        <Card>
          <div style={{ flex: 1, position: 'relative', minHeight: 0 }}>
            <Columns key={res.t} res={res} sel={sel} mode={late ? 1 : 0} onPick={pick} />
            <div style={{ position: 'absolute', left: 18, right: 18, top: 16, display: 'flex', alignItems: 'flex-start', pointerEvents: 'none' }}>
              <div>
                <div style={{ fontSize: 30, fontWeight: 650, letterSpacing: '-.03em', lineHeight: 1.1 }}>{head}</div>
                <div style={{ display: 'flex', gap: 6, marginTop: 12 }}>{chip('Best in the search', res.best)}{late ? chip('Best on both', res.honest) : null}</div>
                {two && peeked ? <div style={{ fontSize: 12.5, color: 'var(--mid)', marginTop: 8 }}>Picked with the unseen days, so for this setting they are no longer unseen</div> : null}
              </div>
              <Grow />
              {two ? <div style={{ pointerEvents: 'auto' }}><Pills list={['Searched', 'Unseen'] as const} value={mode} onChange={turnTo} h={38} onBg={mode === 'Unseen' ? 'var(--yel)' : 'var(--ink)'} onFg={mode === 'Unseen' ? '#060708' : 'var(--app)'} label="Which days" /></div> : null}
            </div>
            <div style={{ position: 'absolute', left: 18, right: 14, bottom: 12, display: 'flex', alignItems: 'center', gap: 12, fontSize: 12.5, color: 'var(--mid)', pointerEvents: 'none' }}>
              <span>Height is profit per day. Drag to turn, click to pick.</span><Grow />
              <Named s={res.market.symbol}>{marketName(res.market)}, {dtime(res.t)}</Named>
              <span style={{ pointerEvents: 'auto' }}><B2 icon="search" onClick={() => { setForm(true); setNote(null); }}>Search again</B2></span>
            </div>
          </div>
        </Card>
        <div style={{ display: 'grid', gridTemplateRows: 'auto minmax(0,1fr)', gap: 8, minHeight: 0 }}>
          <Card>
            <div style={{ padding: '14px 16px 12px' }}>
              <div style={{ fontSize: 13, color: 'var(--mid)' }}>{label}</div>
              <div style={{ fontSize: 34, fontWeight: 650, letterSpacing: '-.03em', whiteSpace: 'nowrap' }}>{text(row)}</div>
            </div>
            {fig(`Searched, ${daysText(res.days.search)}`, row.search)}
            {late ? fig(`Unseen, ${daysText(res.days.unseen)}`, row.unseen, row.stopped) : null}
            <div style={{ padding: '12px 16px 16px' }}>
              <B2 kind="ink" icon="check" style={{ width: '100%' }} disabled={busy || same} onClick={() => void use()}>{same ? "These are the bot's numbers" : 'Use these numbers'}</B2>
              {failed ? <div role="alert" style={{ fontSize: 12, color: 'var(--dn)', marginTop: 8 }}>{failed.charAt(0).toUpperCase() + failed.slice(1)}</div> : null}
            </div>
          </Card>
          <Panel title="Best nine in the search" style={R}>
            <div style={{ ...cols, height: 28, fontSize: 12, color: 'var(--low)', flex: 'none' }}><span style={{ textAlign: 'left' }}>Numbers</span><span>Searched</span>{late ? <span>Unseen</span> : null}</div>
            <div className="scroll" style={{ flex: 1 }}>
              {res.top.map((k) => { const r = res.rows[k]; return r ? (
                <button key={k} type="button" onClick={() => pick(k)} style={{ ...cols, height: 30, border: 0, borderTop: '1px solid var(--grid)', background: sel === k ? 'var(--sel)' : 'transparent', color: 'var(--ink)', font: '500 12.5px/1 var(--font)', width: '100%' }}>
                  <span style={{ textAlign: 'left' }}>{text(r)}</span><span>{money(r.search.net, 0)}</span>{late ? <span style={{ fontWeight: 650, color: r.unseen ? tone(r.unseen.net) : 'var(--low)' }}>{r.unseen ? money(r.unseen.net, 0) : r.stopped ? 'Stopped' : ''}</span> : null}
                </button>
              ) : null; })}
            </div>
          </Panel>
        </div>
      </main>
    </>
  );
};

/** One row of the form: the number and its range. */
function FormRow({ a, nums, taken, bad, count, onName, onChange, onEnter }: { a: Axis; nums: Num[]; taken: string[]; bad: boolean; count: string; onName: (n: string) => void; onChange: (p: Partial<Axis>) => void; onEnter: () => void }) {
  const box = (k: 'from' | 'to' | 'step', label: string) => (
    <input aria-label={`${paramName(a.name)}, ${label}`} value={a[k]} spellCheck={false} autoComplete="off" onChange={(e) => onChange({ [k]: e.target.value })} onKeyDown={(e) => { if (e.key === 'Enter') onEnter(); }} style={{ ...inputCss, borderColor: bad ? 'var(--dn)' : 'var(--ln)' }} />
  );
  return (
    <>
      <span style={{ position: 'relative', display: 'block' }}>
        <select aria-label="Number" value={a.name} onChange={(e) => onName(e.target.value)} style={{ ...inputCss, appearance: 'none', WebkitAppearance: 'none', paddingRight: 28 }}>
          {nums.filter((p) => p.name === a.name || !taken.includes(p.name)).map((p) => <option key={p.name} value={p.name}>{paramName(p.name)}</option>)}
        </select>
        <Icon n="down" s={14} c="var(--low)" style={{ position: "absolute", right: 9, top: 10, pointerEvents: "none" }} />
      </span>
      {box('from', 'from')}{box('to', 'to')}{box('step', 'step')}
      <span style={{ color: bad ? 'var(--dn)' : 'var(--mid)', whiteSpace: 'nowrap' }}>{count}</span>
    </>
  );
}

export default Optimise;
