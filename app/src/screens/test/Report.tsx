// The Report of one bot: can you trust it (four checks), the net profit, equity against holding the coin with the
// unseen stretch shaded, months, where the money went, long against short, every trade.
// The host runs the test (`test.run`) and works out every figure; this screen draws them and asks again when a
// setting changes.
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { GRID, R, useApp } from '../../app';
import { BotBar, botPath, Market, useBot } from '../../bot';
import { ticks } from '../../chart/draw';
import { pt, Surface, SurfaceHandle } from '../../chart/Surface';
import { axisUsd, clamp, dfull, dtime, fix, money, pct, parseDay } from '../../fmt';
import { A, go, Screen } from '../../router';
import { follow, Job, rpc, RpcError } from '../../rpc';
import { alpha, FONT, P } from '../../theme';
import { B2, baseOf, Card, Grow, Icon, Named, Panel } from '../../ui';
import { Meter } from '../data/kit';
import { oldSaid } from '../fill/Old';
import { BotTrouble, calm, daysText, isFailed, Failed, Num, numText, paramName, Problem, Say, splitLine, splitText, Test, useTheme, writeNumbers, yearlyText } from './common';
import { HERE } from '../../ui/os';

const MON = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
const DAY = 86_400_000;

/** What the person set on the left. A key left out is the host's own default. */
type Setup = { market?: Market; from?: number; to?: number; cap?: number; fee?: number; lev?: number; funding?: boolean; unseen: boolean; days: number; over: Record<string, number> };

/** The range a slider gives a number: the bot's own (`Param(15, 5, 60)`), else a quarter to four times what the file says. */
function span(n: Num): { lo: number; hi: number; step: number } | null {
  const base = n.saved ?? n.value;
  if (n.lo !== null && n.hi !== null && n.hi > n.lo) return { lo: n.lo, hi: n.hi, step: n.step || (n.whole ? 1 : n.percent ? 0.001 : (n.hi - n.lo) / 100) };
  if (!(base > 0)) return null;
  if (n.whole) { const lo = Math.max(1, Math.round(base / 4)); return { lo, hi: Math.max(lo + 1, Math.round(base * 4)), step: 1 }; }
  // a tenth of the number's own size: 2% moves by 0.1%, 0.01% by 0.001%
  const step = 10 ** Math.floor(Math.log10(base) + 1e-9) / 10, snap = (x: number) => +(Math.round(x / step) * step).toPrecision(12);
  return { lo: Math.max(step, snap(base / 4)), hi: snap(base * 4), step };
}

/** A field of the settings: the value as text, taken when the person presses Enter or leaves it. */
function Field({ label, value, hint, onCommit }: { label: string; value: string; hint?: string; onCommit: (text: string) => boolean }) {
  const [text, setText] = useState(value), [bad, setBad] = useState(false), id = 'f-' + label.toLowerCase().replace(/\W+/g, '-');
  useEffect(() => { setText(value); }, [value]);
  const done = () => {
    if (text.trim() === value) return;
    if (!onCommit(text.trim())) { setBad(true); setText(value); setTimeout(() => setBad(false), 900); }
  };
  return (
    <div style={{ display: 'grid', gridTemplateColumns: '84px minmax(0,1fr)', alignItems: 'center', gap: 10, fontSize: 12 }}>
      <label htmlFor={id} style={{ color: 'var(--mid)' }}>{label}</label>
      <input id={id} value={text} title={hint} spellCheck={false} autoComplete="off" onChange={(e) => setText(e.target.value)} onBlur={done} onKeyDown={(e) => { if (e.key === 'Enter') e.currentTarget.blur(); else if (e.key === 'Escape') { setText(value); } }}
        style={{ height: 28, boxSizing: 'border-box', border: `1px solid ${bad ? 'var(--dn)' : 'var(--ln)'}`, borderRadius: 6, background: 'var(--well)', color: 'var(--ink)', font: '500 12px/1 var(--font)', padding: '0 8px', width: '100%', minWidth: 0, outline: 'none' }} />
    </div>
  );
}

/** The board's own tick box (ink when on). */
function Tick({ on, onChange, children }: { on: boolean; onChange: (v: boolean) => void; children: React.ReactNode }) {
  return (
    <button type="button" role="checkbox" aria-checked={on} onClick={() => onChange(!on)} style={{ display: 'flex', alignItems: 'center', gap: 8, fontSize: 12, color: 'var(--ink)', border: 0, background: 'transparent', padding: 0, textAlign: 'left' }}>
      <span style={{ width: 15, height: 15, borderRadius: 4, display: 'grid', placeItems: 'center', boxSizing: 'border-box', background: on ? 'var(--ink)' : 'var(--well)', border: `1px solid ${on ? 'var(--ink)' : 'var(--ln)'}`, color: 'var(--app)' }}>{on ? <Icon n="check" s={11} w={2.6} /> : null}</span>
      {children}
    </button>
  );
}

/** Equity against holding the coin, the trades under it, the drop under those. Drawn as the design's canvas. */
function Equity({ res, onHover }: { res: Test; onHover: (text: string) => void }) {
  const s = useRef<SurfaceHandle>(null), hov = useRef<number | null>(null), grow = useRef(calm() ? 1 : 0), told = useRef('');
  // where each month begins, once per result
  const marks = useMemo(() => { const o: [number, number][] = []; let pm = -1; res.times.forEach((t, i) => { const m = new Date(t).getUTCMonth(); if (m !== pm) { if (pm >= 0) o.push([i, m]); pm = m; } }); return o; }, [res.times]);
  useEffect(() => {
    if (grow.current >= 1) return;
    let raf = 0, t0 = 0;
    const tick = (now: number) => { if (!t0) t0 = now; const t = Math.min(1, (now - t0) / 1300); grow.current = 1 - (1 - t) ** 3; s.current?.paint(); if (t < 1) raf = requestAnimationFrame(tick); };
    raf = requestAnimationFrame(tick);
    return () => { cancelAnimationFrame(raf); grow.current = 1; };
  }, []);
  const say = (t: string) => { if (t !== told.current) { told.current = t; onHover(t); } };
  const paint = (g: CanvasRenderingContext2D, w: number, h: number) => {
    const p = P(), r = res.all, eq = r.eq, hold = res.hold, n = eq.length, ax = 62, W = w - ax, TB = 24;
    // in a low window the trades and the drop give their height to the curve: it is never left out
    const k = clamp((h - 110) / 150, 0.35, 1), DH = Math.round(74 * k), TH = Math.round(64 * k), EH = h - TB - DH - TH;
    g.fillStyle = p.pan; g.fillRect(0, 0, w, h);
    if (n < 2 || EH < 20) return;
    const X = (i: number) => i / (n - 1) * W, N = Math.max(2, Math.floor(n * grow.current)), st = Math.max(1, Math.floor(n / 1550));
    let lo = Infinity, hi = -Infinity;
    for (let i = 0; i < n; i++) { const a = eq[i], b = hold[i]; if (a < lo) lo = a; if (a > hi) hi = a; if (b < lo) lo = b; if (b > hi) hi = b; }
    const pd = (hi - lo) * 0.05 || 1; lo -= pd; hi += pd;
    const Y = (v: number) => (hi - v) / (hi - lo) * EH, up = r.net >= 0 ? p.up : p.dn;
    g.font = '11px ' + FONT; g.textBaseline = 'middle';
    if (res.split < res.i1) { const x = X(res.split - res.i0); g.fillStyle = alpha(p.yel, p.dark ? 0.1 : 0.22); g.fillRect(x, 0, W - x, h - TB); }
    g.strokeStyle = p.grid; g.lineWidth = 1; g.fillStyle = p.low; g.textAlign = 'left';
    for (const v of ticks(lo, hi, 5)) { const y = Math.round(Y(v)) + 0.5; g.beginPath(); g.moveTo(0, y); g.lineTo(W, y); g.stroke(); g.fillText(axisUsd(v), W + 9, y); }
    const line = (a: number[], c: string, lw: number) => { g.beginPath(); for (let i = 0; i < N; i += st) { const x = X(i), y = Y(a[i]); if (i) g.lineTo(x, y); else g.moveTo(x, y); } g.lineTo(X(N - 1), Y(a[N - 1])); g.strokeStyle = c; g.lineWidth = lw; g.lineJoin = 'round'; g.stroke(); };
    line(hold, p.low, 1.3); line(eq, up, 2.6);
    g.lineTo(X(N - 1), EH); g.lineTo(0, EH); g.fillStyle = alpha(up, 0.13); g.fill();
    g.fillStyle = p.ink; g.beginPath(); g.arc(X(N - 1), Y(eq[N - 1]), 4.5, 0, 7); g.fill();
    // every trade as a bar: up for a win, down for a loss
    const ym = EH + TH * 0.62, tr = r.trades;
    let mx = 1; for (const t of tr) mx = Math.max(mx, Math.abs(t.net));
    const bw = clamp(W / Math.max(1, tr.length) * 0.5, 1.5, 6);
    for (const t of tr) { const k = t.j - res.i0; if (k > N) break; const m = Math.abs(t.net) / mx * TH * 0.5; g.fillStyle = t.net > 0 ? p.up : p.dn; g.fillRect(X(k) - bw / 2, t.net > 0 ? ym - m : ym, bw, m * (t.net > 0 ? 1 : 0.8)); }
    g.fillStyle = p.low; g.fillText('Trades', W + 9, ym);
    // how far under its best the account stood
    const y0 = EH + TH + 4, dm = Math.max(r.dd, 0.05);
    g.beginPath(); g.moveTo(0, y0); for (let i = 0; i < N; i += st) g.lineTo(X(i), y0 - r.dn[i] / dm * (DH - 12)); g.lineTo(X(N - 1), y0); g.fillStyle = alpha(p.dn, 0.4); g.fill();
    g.fillStyle = p.low; if (DH >= 44) g.fillText('-' + (dm * 100).toFixed(0) + '%', W + 9, y0 + DH - 16); // no room for both: the figure stands above as Worst drop
    g.fillText('Drop', W + 9, y0 + 6);
    g.textAlign = 'center';
    let last = -100;
    for (const [i, m] of marks) { const x = X(i); if (x < W - 20 && x - last > 34) { g.fillText(MON[m], x, h - TB / 2); last = x; } }
    if (hov.current !== null) {
      const i = clamp(Math.round(hov.current / W * (n - 1)), 0, n - 1);
      g.strokeStyle = p.ink; g.lineWidth = 1; g.beginPath(); g.moveTo(X(i), 0); g.lineTo(X(i), h - TB); g.stroke();
      g.fillStyle = p.ink; g.beginPath(); g.arc(X(i), Y(eq[i]), 4.5, 0, 7); g.fill();
      say(`${dtime(res.times[i])}   ${axisUsd(Math.round(eq[i]))}   hold ${axisUsd(Math.round(hold[i]))}`);
    } else say('');
  };
  return (
    <Surface ref={s} paint={paint} label="Equity, trades and drawdown over time"
      onPointerMove={(e) => { const c = e.currentTarget, x = pt(c, e)[0]; hov.current = x > c.clientWidth - 62 ? null : x; s.current?.paint(); }}
      onPointerLeave={() => { hov.current = null; s.current?.paint(); }} />
  );
}

/** A run with other numbers than the bot's: the days kept unseen stay out of it until the numbers are kept or set back. */
const tries = (s: Setup, base: Record<string, number>) => s.unseen && Object.entries(s.over).some(([k, v]) => k in base && Math.abs(v - base[k]) > 1e-12);

type Prog = { done: number | null; total: number | null };
type Ran = (Failed & { id?: undefined }) | { id: string; error: null };

/** A test that takes longer than a moment: how far it is, and the way to end it. */
function Running({ name, job, onStop }: { name: string; job: Job<Ran, Prog> | null; onStop: () => void }) {
  const p = job?.progress, total = p?.total || 0, done = p?.done || 0, [stopping, setStopping] = useState(false), [late, setLate] = useState(false);
  useEffect(() => { const t = setTimeout(() => setLate(true), 20_000); return () => clearTimeout(t); }, []);
  return (
    <Say icon="flask" title={`Testing ${name}`} actions={<B2 kind="ink" disabled={!job || stopping} onClick={() => { setStopping(true); onStop(); }}>{stopping ? 'Stopping' : 'Stop'}</B2>}>
      <Meter share={total ? done / total : 0} w={280} style={{ margin: '4px auto 10px' }} />
      <div>{done > 0 ? `${Math.min(99, Math.floor(done / total * 100))}% done` : late ? 'Less than 2% is done after 20 seconds. It is a slow bot, or a loop that never ends.' : 'Reading the bars'}</div>
      {late && done > 0 ? <div style={{ marginTop: 6 }}>You can leave this screen while it runs. If it has ended when you come back, it runs once more.</div> : null}
    </Say>
  );
}

const HIDDEN = "The unseen days come back when you use these numbers, or set the bot's own back.";

const Report: Screen = ({ params, query }) => {
  const file = params.file, saved = query.get('test');
  const bot = useBot(file), { state } = useApp(), pal = useTheme();
  const [res, setRes] = useState<Test | Failed | null>(null), [err, setErr] = useState<RpcError | null>(null), [note, setNote] = useState<string | null>(null);
  // how many days are kept unseen comes from Settings; when Settings keeps none, the tick here offers the usual 100
  const keep = state.settings.unseen_days, fresh = useCallback((): Setup => ({ unseen: keep > 0, days: keep || 100, over: {} }), [keep]);
  const [setup, setSetup] = useState<Setup>(fresh), [tab, setTab] = useState('Long and short'), [out, setOut] = useState<string | null>(null), [busy, setBusy] = useState('');
  const cur = useRef(setup), turn = useRef(0), timer = useRef<ReturnType<typeof setTimeout>>(undefined), dirty = useRef(false), hov = useRef<HTMLSpanElement>(null);
  // the numbers whose figures over the unseen days have been shown: the bot's own, or those of the saved test that is open
  const base = useRef<Record<string, number>>({});
  const reload = bot.reload;
  // the test now running as a job (the first one of the screen, or one too long for the quick way), and whether its panel shows
  const [job, setJob] = useState<Job<Ran, Prog> | null>(null), [slow, setSlow] = useState(false), [stopped, setStopped] = useState(false);

  const run = useCallback(async (s: Setup, save: boolean, first = false): Promise<Test | Failed | null> => {
    const me = ++turn.current, hide = tries(s, base.current);
    if (first && hide) save = false;
    const args = { file, save, ...(hide && !save ? { seen: true } : {}), ...(s.market ? { market: s.market } : {}), ...(s.from !== undefined ? { from: s.from } : {}), ...(s.to !== undefined ? { to: s.to } : {}), ...(s.cap !== undefined ? { cap: s.cap } : {}),
      ...(s.fee !== undefined ? { fee: s.fee } : {}), ...(s.lev !== undefined ? { lev: s.lev } : {}), ...(s.funding === false ? { funding: false } : {}), unseen_days: s.unseen ? s.days : 0, ...(Object.keys(s.over).length ? { params: s.over } : {}) };
    // a test as a job: no limit of 30 seconds, its progress, and Stop. Its panel comes only when it takes longer than a moment
    const long = async (): Promise<Test | Failed | null> => {
      setJob(null); setStopped(false);
      const wait = setTimeout(() => { if (me === turn.current) setSlow(true); }, 700);
      try {
        const { job: id } = await rpc<{ job: string }>('test.start', args);
        const j = await follow<Ran, Prog>(id, (x) => { if (me === turn.current) setJob(x); }, 60);
        if (me !== turn.current) return null;
        if (j.state === 'cancelled') { setStopped(true); return null; }
        if (j.state === 'failed' || !j.result) throw Object.assign(new Error(j.error?.message || 'The test did not finish'), { code: j.error?.code });
        return isFailed(j.result) ? j.result : save ? await rpc<Test>('test.get', { id: j.result.id }) : (j.result as unknown as Test);
      } finally { clearTimeout(wait); if (me === turn.current) setSlow(false); }
    };
    try {
      let r = first ? await long() : await rpc<Test | Failed>('test.run', args);
      if (me === turn.current && !first && isFailed(r) && r.error.type === 'Timeout') r = await long();
      if (me !== turn.current || !r) return null;
      // saved on the way to Compare, Replay or a file while numbers are tried: the whole test is kept, this screen goes on hiding
      if (save && hide && !isFailed(r)) { setNote(null); void reload(); return r; }
      dirty.current = false;
      if (!hide && !isFailed(r)) base.current = Object.fromEntries(r.numbers.map((n) => [n.name, n.value]));
      setRes(r); setErr(null); setNote(null);
      if (save && !isFailed(r)) void reload();
      return r;
    } catch (e) {
      if (me !== turn.current) return null;
      if (first) setErr(e as RpcError); else setNote((e as RpcError).message);
      return null;
    }
  }, [file, reload]);

  // opening the screen: a saved test when the address names one, else the bot as it is now (kept as its latest test)
  useEffect(() => {
    setRes(null); setErr(null); setNote(null); setOut(null); setSlow(false); setStopped(false); clearTimeout(timer.current); dirty.current = false;
    if (saved) {
      const me = ++turn.current;
      rpc<Test>('test.get', { id: saved }).then((r) => {
        if (me !== turn.current) return;
        const s: Setup = { market: r.market, from: r.t0, to: r.t1, cap: r.cap, fee: r.fee, lev: r.lev ?? 1, funding: r.funding ?? true, unseen: r.split < r.i1, days: Math.round(r.span.unseen) || keep || 100, over: { ...r.params } };
        base.current = { ...r.params };
        cur.current = s; setSetup(s); setRes(r);
      }, (e) => { if (me === turn.current) setErr(e); });
    } else {
      const s = fresh();
      base.current = {};
      cur.current = s; setSetup(s);
      void run(s, true, true);
    }
    return () => clearTimeout(timer.current);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [file, saved, run]);

  /** A setting changed: show it at once, ask the host again (after `wait` ms, for a slider being dragged). */
  const change = (patch: Partial<Setup>, wait = 0) => {
    const s = { ...cur.current, ...patch };
    cur.current = s; setSetup(s); dirty.current = true; setOut(null);
    clearTimeout(timer.current);
    timer.current = setTimeout(() => void run(s, false), wait);
  };
  /** The id of the test on screen, saving it first when it is not saved yet. */
  const keepTest = async (): Promise<string | null> => {
    if (!dirty.current && res && !isFailed(res) && res.id) return res.id;
    clearTimeout(timer.current);
    const r = await run(cur.current, true);
    return r && !isFailed(r) && r.id ? r.id : null;
  };
  const onMarket = async (m: Market) => {
    if (slow && job) void rpc('job.cancel', { id: job.id }).catch(() => {}); // the test on the market left behind
    await bot.setMarket(m);
    if (saved) { go(botPath(file, 'report'), true); return; }
    const s: Setup = { ...cur.current, market: undefined, from: undefined, to: undefined, fee: undefined };
    cur.current = s; setSetup(s); setRes(null);
    void run(s, true, true);
  };

  // the yellow button is the next step only when there is a report to step on from
  const bar = <BotBar file={file} on="Report" meta={bot.meta} onMarket={(m) => void onMarket(m)} next={err || slow || stopped || (res && isFailed(res)) ? null : ['Next: check true fill', botPath(file, 'fill'), 'layers']} />;
  if (err) return <>{bar}<Problem file={file} error={err} again={() => { setErr(null); void run(cur.current, !saved, true); }} /></>;
  if (res && isFailed(res)) return <>{bar}<BotTrouble file={file} error={res.error} printed={res.printed} /></>;
  if (stopped) return <>{bar}<Say icon="flask" title="The test was stopped" actions={<B2 kind="ink" icon="play" onClick={() => { setStopped(false); setRes(null); void run(cur.current, !saved, true); }}>Test it again</B2>}>Nothing of it was kept.</Say></>;
  if (slow) return <>{bar}<Running name={file.replace(/\.py$/, '')} job={job} onStop={() => { if (job) void rpc('job.cancel', { id: job.id }).catch(() => {}); }} /></>;
  if (!res) return <>{bar}<main style={{ ...GRID, gridTemplateColumns: '276px minmax(0,1fr)' }}><Card /><Card /></main></>;

  const r = res.all, name = file.replace(/\.py$/, ''), coin = baseOf(res.market.symbol);
  const tone = (v: number) => (v >= 0 ? 'var(--up)' : 'var(--dn)');
  const changed = res.numbers.some((n) => n.saved !== undefined && Math.abs(n.value - n.saved) > 1e-12);
  const netText = money(r.net, 0);

  const use = async () => {
    setBusy('use');
    try {
      await writeNumbers(file, Object.fromEntries(res.numbers.map((n) => [n.name, n.value])));
      if (saved) { go(botPath(file, 'report'), true); return; }
      const s: Setup = { ...cur.current, over: {} };
      cur.current = s; setSetup(s);
      await run(s, true);
    } catch (e) { setNote((e as RpcError).message); } finally { setBusy(''); }
  };
  const compare = async () => { setBusy('compare'); const id = await keepTest(); setBusy(''); if (id) go(`compare?a=${id}`); };
  const exportIt = async () => {
    setBusy('export');
    try { const id = await keepTest(); if (id) { const f = await rpc<{ path: string }>('test.export', { id }); setOut(f.path); } } catch (e) { setNote((e as RpcError).message); } finally { setBusy(''); }
  };
  const openTrade = async (i: number) => { const id = await keepTest(); if (id) go(`${botPath(file, 'replay')}?test=${id}&at=${i}`); };

  // ---- the left card: what was tested
  const hint = `Bars on ${HERE}: ${dfull(res.data.first)} to ${dfull(res.data.last)}`;
  const left = (
    <Card>
      <div style={{ height: 40, flex: 'none', display: 'flex', alignItems: 'center', padding: '0 14px', fontWeight: 600, fontSize: 13, borderBottom: '1px solid var(--ln)' }}>Test settings</div>
      <div style={{ padding: '12px 14px', display: 'flex', flexDirection: 'column', gap: 8 }}>
        <Field label="From" value={dfull(res.t0)} hint={hint} onCommit={(t) => { const d = parseDay(t); if (d === null || d > res.data.last) return false; change({ from: d }); return true; }} />
        <Field label="To" value={dfull(res.t_end ?? res.t1)} hint={hint} onCommit={(t) => { const d = parseDay(t); if (d === null || d + DAY <= res.data.first) return false; change({ to: d + DAY - 1 }); return true; }} />
        <Field label="Deposit" value={'$' + fix(res.cap, res.cap % 1 ? 2 : 0)} onCommit={(t) => { const v = Number(t.replace(/[$,\s]/g, '')); if (!(v > 0) || !isFinite(v)) return false; change({ cap: v }); return true; }} />
        <Field label="Leverage" value={String(+(res.lev ?? 1).toFixed(2)) + 'x'} hint="Every order is this many times the size the bot asks for. A loss that takes the whole balance ends the test's trading."
          onCommit={(t) => { const v = Number(t.replace(/[x×\s]/gi, '')); if (!(v >= 1) || v > 100) return false; change({ lev: v }); return true; }} />
        <Field label="Taker fee" value={String(+(res.fee * 100).toFixed(5)) + '%'} onCommit={(t) => { const v = Number(t.replace(/[%\s]/g, '')) / 100; if (!(v >= 0) || v > 0.05) return false; change({ fee: v }); return true; }} />
        {note ? <div role="alert" style={{ fontSize: 12, color: 'var(--dn)', lineHeight: 1.4 }}>{note.charAt(0).toUpperCase() + note.slice(1)}</div> : null}
      </div>
      <div style={{ padding: '12px 14px', borderTop: '1px solid var(--ln)', display: 'flex', flexDirection: 'column', gap: 11 }}>
        <Tick on={setup.funding !== false} onChange={(v) => change({ funding: v })}>Charge funding</Tick>
        <Tick on={setup.unseen} onChange={(v) => change({ unseen: v })}>{setup.unseen && res.span.unseen > 0 && res.span.unseen < setup.days - 1 ? `Keep half unseen, ${res.span.unseen >= 1 && res.span.unseen < 10 ? res.span.unseen.toFixed(1) + ' days' : daysText(res.span.unseen)}` : setup.unseen && !(res.span.unseen > 0) ? 'Keep unseen: none, too few bars' : `Keep ${setup.days} days unseen`}</Tick>
      </div>
      {res.numbers.some((n) => span(n)) ? (
        <div className="scroll" style={{ padding: '12px 14px', borderTop: '1px solid var(--ln)', display: 'flex', flexDirection: 'column', gap: 4, flex: '0 1 auto' }}>
          <div style={{ fontWeight: 600, fontSize: 13, marginBottom: 4 }}>Try other numbers</div>
          {res.numbers.map((n) => {
            const sp = span(n), v = setup.over[n.name] ?? n.value;
            if (!sp) return null;
            return (
              <div key={n.name} style={{ display: 'grid', gridTemplateColumns: '72px minmax(0,1fr) 46px', gap: 10, alignItems: 'center', height: 30, flex: 'none', fontSize: 12.5 }}>
                <label htmlFor={'r-' + n.name} style={{ color: 'var(--mid)', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>{paramName(n.name)}</label>
                <input id={'r-' + n.name} type="range" min={Math.min(sp.lo, v)} max={Math.max(sp.hi, v)} step={sp.step} value={v} onChange={(e) => change({ over: { ...cur.current.over, [n.name]: +e.target.value } }, 50)} />
                <span style={{ textAlign: 'right', fontWeight: 650, fontSize: 14, whiteSpace: 'nowrap' }}>{numText(v, n)}</span>
              </div>
            );
          })}
          {changed ? <B2 kind="ink" icon="check" style={{ width: '100%', marginTop: 8, flex: 'none' }} disabled={busy === 'use'} onClick={() => void use()}>Use these numbers</B2> : null}
        </div>
      ) : null}
      <Grow />
      <div style={{ padding: '12px 14px', borderTop: '1px solid var(--ln)', display: 'grid', gap: 8 }}>
        <B2 icon="copy" disabled={busy === 'compare'} onClick={() => void compare()}>Compare with another test</B2>
        <B2 kind="ghost" icon="down2" disabled={busy === 'export'} onClick={() => void exportIt()}>Export report</B2>
        {out ? <div className="sel" style={{ fontSize: 11.5, color: 'var(--mid)', lineHeight: 1.4, overflowWrap: 'anywhere' }}>Saved as {out}</div> : null}
      </div>
    </Card>
  );

  // ---- the stage: the verdict, the figure, the curve
  const st = (l: string, v: string, why?: string) => <div title={why} style={{ whiteSpace: 'nowrap' }}><div style={{ color: 'var(--low)', fontSize: 12 }}>{l}</div><div style={{ fontSize: 20, fontWeight: 650, letterSpacing: '-.02em', marginTop: 2 }}>{v}</div></div>;
  const fill = res.checks.find((c) => c.key === 'fill'), far = fill && !fill.old && !fill.account ? fill.far : undefined;
  const said = (c: Test['checks'][number]) => {
    // a check an older Truefill made on a venue priced another way since: not counted, and the screen it opens runs it again (#879)
    if (c.key === 'fill' && c.old) return <A to={botPath(file, 'fill')} title={oldSaid(c.old, res.market.venue)} style={{ color: 'var(--tr)', textDecoration: 'underline' }}>Out of date</A>;
    if (c.key === 'fill' && c.account) return <A to={botPath(file, 'fill')} title="True fill was checked with another deposit, leverage, fee or funding than this test, and what it kept there says nothing of this account. The check uses the ones in Settings." style={{ color: 'var(--ink)', textDecoration: 'underline' }}>Other account</A>;
    if (c.key === 'fill') return <A to={botPath(file, 'fill')} title={c.limit_bps && c.left_out ? `With a price limit of ${c.limit_bps / 100}% on every order. ${c.left_out.toLocaleString('en-US')} of ${(c.trades ?? 0).toLocaleString('en-US')} trades were not made or not priced, and are in neither figure.` : undefined} style={{ color: 'var(--ink)', textDecoration: 'underline' }}>{c.few ? `${((c.trades ?? 0) - (c.left_out ?? 0)).toLocaleString('en-US')} of ${(c.trades ?? 0).toLocaleString('en-US')} trades priced` : c.ok === null || c.value === null ? (c.made ? 'No profit to keep' : 'Not checked') : `Kept ${Math.round(c.value * 100)}%${c.limit_bps ? `, ${c.limit_bps / 100}% limit` : ''}`}</A>;
    if (c.key === 'unseen' && res.kept) return <span title={HIDDEN}>Hidden</span>;
    if (c.stopped) return <span title={`Tested alone on those days, the bot stopped. ${c.stopped}`} style={{ color: 'var(--dn)' }}>Bot stopped</span>;
    if (c.value === null) return 'None kept';
    if (c.key === 'unseen') return <span title="Tested alone on those days, from the full deposit. The curve goes on from what it had. If the numbers were picked by these days, it is no proof.">{money(c.value, 0)}</span>;
    return c.key === 'hold' ? `Hold ${money(c.value, 0)}` : `${c.value.toLocaleString('en-US')} ${c.value === 1 ? 'trade' : 'trades'}`;
  };
  const verdict = (
    <div style={{ width: 296, flex: 'none' }}>
      <div style={{ display: 'flex', alignItems: 'baseline', fontSize: 13, fontWeight: 600, marginBottom: 4 }}>Can you trust it<Grow /><span style={{ fontSize: 15 }}>{res.score} of {res.of - (res.kept ? 1 : 0)}</span></div>
      {res.checks.map((c) => (
        <div key={c.key} style={{ display: 'flex', alignItems: 'center', gap: 10, height: 31, fontSize: 13 }}>
          <span style={{ width: 20, height: 20, borderRadius: 6, background: c.ok === null ? 'var(--rai)' : c.ok ? 'var(--up)' : 'var(--dn)', color: c.ok === null ? 'var(--low)' : 'var(--inkon)', display: 'grid', placeItems: 'center', flex: 'none' }}>
            <Icon n={c.ok === null ? 'hline' : c.ok ? 'check' : 'x'} s={c.ok ? 13 : 12} w={2.6} />
          </span>
          <span title={c.key === 'hold' ? `Beats holding ${coin}` : undefined} style={{ display: 'flex', alignItems: 'center', gap: 5, minWidth: 0, whiteSpace: 'nowrap' }}>{c.key === 'hold' ? <><span style={{ flex: 'none' }}>Beats holding</span><Named s={res.market.symbol} gap={5} style={{ minWidth: 0 }}>{coin}</Named></> : c.label}</span><Grow /><span style={{ flex: 'none', color: 'var(--mid)', fontSize: 12.5, whiteSpace: 'nowrap' }}>{said(c)}</span>
        </div>
      ))}
    </div>
  );
  // the figure as large as its length allows, smaller in a narrow window, so that nothing beside it leaves the card
  const big112 = Math.min(112, Math.round(800 / netText.length));
  const stage = (
    <Card>
      <div style={{ display: 'flex', gap: 'clamp(22px, calc(22px + (100vw - 1240px) * .06), 34px)', padding: '16px 20px 12px', alignItems: 'flex-start', flex: 'none' }}>
        <div>
          <div style={{ fontSize: 13, color: 'var(--mid)', marginBottom: 8 }}>Net profit, {daysText(res.span.all)}{!res.kept && res.split < res.i1 ? ', unseen days in it' : ''}</div>
          <div style={{ fontSize: `clamp(${big112 * 0.62}px, calc(${big112}px - (1440px - 100vw) * ${(big112 * 0.0019).toFixed(4)}), ${big112}px)`, lineHeight: 0.98, fontWeight: 650, letterSpacing: '-.04em', whiteSpace: 'nowrap', color: tone(r.net) }}>{netText}</div>
        </div>
        <div style={{ flex: 1, display: 'grid', gridTemplateColumns: 'repeat(3,auto)', gap: '16px clamp(14px, calc(14px + (100vw - 1240px) * .04), 22px)', justifyContent: 'center', paddingTop: 22 }}>
          {st('Return', pct(res.ret, 1))}{st('Worst drop', (r.dd * 100).toFixed(1) + '%', 'From the highest the account has been, looked at when each bar closes. A deeper fall inside a bar is not in it.')}{res.sharpe_was === undefined ? st('Sharpe', r.sharpe.toFixed(2)) : st(`Sharpe, was ${res.sharpe_was.toFixed(2)}`, r.sharpe.toFixed(2), 'This test was saved before 0.1.4, which counted 24 bars as a day on every timeframe. The figure is worked out again with days of 24 hours.')}
          {st('Trades', r.n.toLocaleString('en-US'), r.orders?.held ? `The bot asked for ${r.orders.asked.toLocaleString('en-US')} orders. ${r.orders.held.toLocaleString('en-US')} did nothing: it already held that side.` : undefined)}{st('Won', (r.win * 100).toFixed(0) + '%')}{st('Profit factor', r.pf > 999 ? 'n/a' : r.pf.toFixed(2))}
        </div>
        {verdict}
      </div>
      <div style={{ display: 'flex', gap: 18, padding: '0 20px 8px', fontSize: 12.5, height: 18, flex: 'none', whiteSpace: 'nowrap' }}>
        <span style={{ color: 'var(--up)', fontWeight: 600 }}>{name}</span><span style={{ color: 'var(--mid)', whiteSpace: 'nowrap' }}>Hold <Named s={res.market.symbol} gap={5}>{coin}</Named></span>
        {res.kept ? <span style={{ color: 'var(--tr)', fontWeight: 600 }} title={HIDDEN}>Last {daysText(res.kept)} hidden while you try numbers</span> : res.split < res.i1 ? <span style={{ color: 'var(--tr)', fontWeight: 600 }}>Unseen days</span> : null}
        {res.gone ? <span style={{ color: 'var(--dn)', fontWeight: 600 }}>The whole balance was lost on {dfull(res.gone)}</span> : null}
        {res.stock_split ? <span style={{ color: 'var(--dn)', fontWeight: 600 }} title={splitText(res.stock_split)}>{splitLine(res.stock_split, dfull(res.stock_split.t))}</span> : null}
        {res.market.venue === 'kuru' && res.sides.short.n ? <span style={{ color: 'var(--dn)', fontWeight: 600 }} title="Kuru is a spot market: only a coin you hold can be sold there. The long trades would come out differently too, because their sizes follow the balance.">{res.sides.short.n === 1 ? '1 short' : `${res.sides.short.n.toLocaleString('en-US')} shorts`} that can not be made on Kuru</span> : null}
        {res.larger ? <span style={{ color: 'var(--dn)', fontWeight: 600 }} title={`They are filled as asked. A venue would want leverage for them. For the same size with leverage, ask for 100% or less and set Leverage: it multiplies every order.${(res.lev ?? 1) > 1 ? ' The figure here is before the leverage.' : ''}`}>{res.larger.n === 1 ? `1 order of ${res.larger.most}x the balance` : `${res.larger.n} orders larger than the balance, up to ${res.larger.most}x`}</span> : null}
        {res.yearly?.length ? <span style={{ color: 'var(--dn)', fontWeight: 600 }} title="It is a yearly figure, and before 0.1.4 it was right on 1h candles only. Check the numbers this bot compares it with.">{yearlyText(res.yearly, res.step, res.market)}</span> : null}
        {res.tiny ? <span style={{ color: 'var(--dn)', fontWeight: 600 }} title={'A plain number is dollars: buy(0.5) buys half a dollar. Half the balance is buy("50%").'}>{res.tiny === 1 ? '1 order of $1 or less' : `${res.tiny.toLocaleString('en-US')} orders of $1 or less`}</span> : null}
        {r.note && (!r.n || r.orders?.room || !res.gone) ? <span style={{ color: 'var(--dn)', fontWeight: 600, overflow: 'hidden', textOverflow: 'ellipsis' }} title={r.note}>{r.n && r.orders?.room ? `${r.orders.held.toLocaleString('en-US')} of ${r.orders.asked.toLocaleString('en-US')} orders did nothing: Truefill never adds to a position` : r.note}</span> : null}
        {res.both ? <span style={{ color: 'var(--mid)' }} title="A candle does not say which came first. The test counts the stop. The figure is what they would have made on top of that.">{res.both.n === 1 ? '1 trade' : `${res.both.n.toLocaleString('en-US')} trades`} reached stop and take in one bar: {money(res.both.more, 0)} if the take came first</span> : null}
        {far ? <span style={{ color: 'var(--mid)', overflow: 'hidden', textOverflow: 'ellipsis' }} title="The order book was all but empty there, or the price jumped. The True fill screen marks them.">At true fill {far.n === 1 ? '1 trade was' : `${far.n.toLocaleString('en-US')} trades were`} filled {far.share * 100}% or more away. Without {far.n === 1 ? 'it' : 'them'}: {far.kept === null ? money(far.true_net - far.candles, 0) : `kept ${Math.round(far.kept * 100)}%`}</span> : null}
        <Grow /><span ref={hov} style={{ whiteSpace: 'pre', color: 'var(--ink)' }} />
      </div>
      <div style={{ flex: 1, minHeight: 0, padding: '0 0 4px 20px' }}><Equity key={res.times[0] + ':' + res.times.length} res={res} onHover={(t) => { if (hov.current) hov.current.textContent = t; }} /></div>
    </Card>
  );

  // ---- months: the last 24 at most
  const months = res.months.slice(-24), many = months.length;
  const tiles = (
    <div style={{ display: 'grid', gridTemplateColumns: `repeat(${Math.max(1, months.length)},minmax(0,1fr))`, gap: 4, height: 68 }}>
      {months.map((m) => {
        const v = m.ret * 100, a = clamp(0.3 + Math.abs(v) / 12, 0.3, 1), flat = Math.abs(v) < 0.05;
        return (
          <div key={m.t} title={`${MON[new Date(m.t).getUTCMonth()]} ${new Date(m.t).getUTCFullYear()}`} style={{ borderRadius: 7, padding: many > 12 ? '7px 4px' : '7px 8px', display: 'flex', flexDirection: 'column', justifyContent: 'space-between', minWidth: 0, overflow: 'hidden',
            background: flat ? 'var(--rai)' : alpha(v >= 0 ? pal.up : pal.dn, a), color: a > (pal.dark ? 0.62 : 0.8) && !flat ? 'var(--inkon)' : 'var(--ink)' }}>
            <span style={{ fontSize: 11.5 }}>{MON[new Date(m.t).getUTCMonth()]}</span>
            <span style={{ fontSize: clamp(230 / many, 11.5, 19), fontWeight: 650, letterSpacing: '-.03em', whiteSpace: 'nowrap' }}>{flat ? '0' : (v > 0 ? '+' : '') + v.toFixed(Math.abs(v) < 10 && many <= 20 ? 1 : 0)}%</span>
          </div>
        );
      })}
    </div>
  );

  // ---- where the money went, long against short, the trades
  const mo = res.money, big = Math.max(Math.abs(mo.gross), Math.abs(mo.net), 1);
  const wf = (l: string, v: number, c: string, bold = false) => (
    <div style={{ display: 'grid', gridTemplateColumns: '92px minmax(0,1fr) 88px', gap: 10, alignItems: 'center', fontSize: 12.5, height: 25 }}>
      <span style={{ color: 'var(--mid)' }}>{l}</span>
      <span style={{ height: 13 }}><span style={{ display: 'block', height: 13, borderRadius: 3, width: Math.max(0.8, Math.abs(v) / big * 100) + '%', background: c }} /></span>
      <span style={{ textAlign: 'right', fontWeight: bold ? 650 : 500, whiteSpace: 'nowrap' }}>{money(v, 2)}</span>
    </div>
  );
  const sideRow = (l: string, s: Test['sides']['long']) => (
    <tr><td>{l}</td><td>{s.n}</td><td>{s.n ? (s.win * 100).toFixed(0) + '%' : ''}</td><td>{s.n ? money(s.avg, 0) : ''}</td><td><span style={{ color: tone(s.net) }}>{money(s.net, 0)}</span></td></tr>
  );
  const th = { position: 'sticky', top: 0, background: 'var(--pan)', zIndex: 1 } as const;
  const bottom = (
    <div style={{ display: 'grid', gridTemplateColumns: 'minmax(0,1.25fr) minmax(0,1fr)', gap: 8, minHeight: 0 }}>
      <Panel title="Where the money went" style={R}>
        <div style={{ padding: '9px 14px' }}>
          {wf('Before costs', mo.gross, 'var(--low)')}{wf('Fees', -mo.fees, 'var(--dn)')}{wf('Funding', -mo.fund, mo.fund > 0 ? 'var(--dn)' : 'var(--up)')}{wf('Net', mo.net, tone(mo.net), true)}
        </div>
      </Panel>
      <Panel tabs={['Long and short', 'Trades']} tab={tab} onTab={setTab} style={R} right={tab === 'Trades' ? <span style={{ color: 'var(--low)' }}>{r.trades.length ? 'Click one to replay it' : ''}</span> : null}>
        {tab === 'Trades' ? (
          <div className="scroll" style={{ flex: 1 }}>
            {r.trades.length ? (
              <table className="t">
                <thead><tr>{['Opened', 'Side', 'Exit', 'Profit'].map((x, i) => <th key={x} scope="col" style={{ ...th, width: [36, 16, 18, 30][i] + '%' }}>{x}</th>)}</tr></thead>
                <tbody>{r.trades.slice().reverse().map((t) => (
                  <tr key={t.i + ':' + t.j} className="pick" onClick={() => void openTrade(t.i)}>
                    <td>{dtime(t.t_in)}</td><td><span style={{ color: t.side > 0 ? 'var(--up)' : 'var(--dn)' }}>{t.side > 0 ? 'Long' : 'Short'}</span></td><td>{t.why}</td><td><span style={{ color: tone(t.net), fontWeight: 600 }}>{money(t.net, 2)}</span></td>
                  </tr>
                ))}</tbody>
              </table>
            ) : <div style={{ padding: '14px 12px', fontSize: 12.5, color: 'var(--mid)' }}>{r.note || 'The bot made no trade in this range.'}</div>}
          </div>
        ) : (
          <table className="t">
            <thead><tr>{['', 'Trades', 'Won', 'Average', 'Net'].map((x, i) => <th key={i} scope="col" style={{ width: [20, 18, 17, 21, 24][i] + '%' }}>{x || <br />}</th>)}</tr></thead>
            <tbody>{sideRow('Long', res.sides.long)}{sideRow('Short', res.sides.short)}</tbody>
          </table>
        )}
      </Panel>
    </div>
  );

  return (
    <>
      {bar}
      <main style={{ ...GRID, gridTemplateColumns: '276px minmax(0,1fr)' }}>
        {left}
        <div style={{ display: 'grid', gridTemplateRows: 'minmax(0,1fr) 68px 148px', gap: 8, minHeight: 0, minWidth: 0 }}>{stage}{tiles}{bottom}</div>
      </main>
    </>
  );
};
export default Report;
