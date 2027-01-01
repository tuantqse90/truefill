// Paper market making: a quoting rule (a bid and an ask around the mid, refreshed, kept within a limit), or a
// person's maker bot (a `Maker` class of a bot file), tested on a recorded order book, or quoting on the live book on
// paper. The left column is the rule or the bot and the runs; the right is the run: profit marked to the mid and
// where it came from, the inventory over time, the markouts, every fill. The host does all of it (`quote.state`,
// `quote.test`, `quote.start`, `quote.get`); this screen asks and draws.
import { CSSProperties, ReactNode, useCallback, useEffect, useRef, useState } from 'react';
import { GRID, R } from '../../app';
import { botPath, VENUE } from '../../bot';
import { tickDp, ticks } from '../../chart/draw';
import { Surface } from '../../chart/Surface';
import { dday, dtime, fix, money, p2, pct, span } from '../../fmt';
import { A, go, Screen } from '../../router';
import { rpc, useEvents, useJob } from '../../rpc';
import { alpha, FONT, P } from '../../theme';
import { B2, baseOf, Card, Coin, Confirm, Grow, Icon, Named, Note, Panel, Pills } from '../../ui';
import { OldNote, oldSaid, UnreadNote } from '../fill/Old';
import { px } from '../paper/parts';
import { Maker, Mk, Point, Prog, QFill, Quoted, QuoteState, Rule, Run, RunRow, Sides } from './types';

const INK = '#060708';
const tone = (x: number | null | undefined) => (x === null || x === undefined ? 'var(--ink)' : x >= 0 ? 'var(--up)' : 'var(--dn)');
const same = (a: Mk | null | undefined, b: Mk | null | undefined) => !!a && !!b && a.venue === b.venue && a.symbol === b.symbol;
const mkName = (m: Mk) => `${baseOf(m.symbol)}, ${VENUE[m.venue] || m.venue}`;
/** Coins with the decimals their size calls for. */
const coins = (x: number) => fix(x, Math.abs(x) >= 1000 ? 0 : Math.abs(x) >= 1 ? 2 : 4);
const bps = (x: number | null) => (x === null ? 'not known' : `${x > 0 ? '+' : ''}${x.toFixed(2)} bps`);
const clock = (t: number) => { const d = new Date(t); return `${p2(d.getUTCHours())}:${p2(d.getUTCMinutes())}:${p2(d.getUTCSeconds())}`; };
const lineName: Record<string, string> = { connecting: 'Connecting', live: 'Live', quiet: 'Quiet', offline: 'Offline', stopped: 'Stopped' };

/** The rule as the person types it: text in the fields, read into a rule when a run starts. `by`: who quotes, the rule
 * (empty) or a maker bot (`file/Name`). */
type Form = { unit: 'bps' | 'ticks'; spread: string; sizeIn: 'usd' | 'coins'; size: string; refresh: string; most: string; skew: string; sides: Sides; fee: string; stretch: number; by: string };
const formOf = (r: Rule, fee: number, by = ''): Form => ({
  unit: 'bps' in r.spread ? 'bps' : 'ticks', spread: String('bps' in r.spread ? r.spread.bps : r.spread.ticks),
  sizeIn: 'usd' in r.size ? 'usd' : 'coins', size: String('usd' in r.size ? r.size.usd : r.size.coins),
  refresh: String(r.refresh_ms), most: String(r.max_inv), skew: String(r.skew_bps), sides: r.sides, fee: String(+(fee * 100).toFixed(4)), stretch: -1, by,
});
const makerKey = (b: Maker) => `${b.file}/${b.name}`;
/** The maker bot a form names, when it is one of the folder's. */
const makerOf = (st: QuoteState, f: Form) => (f.by ? (st.makers || []).find((b) => makerKey(b) === f.by) || null : null);
function ruleOf(f: Form): Rule | string {
  const n = (s: string) => (s.trim() === '' ? NaN : Number(s.replace(/,/g, '')));
  const [sp, sz, rf, mo, sk] = [n(f.spread), n(f.size), n(f.refresh), n(f.most), n(f.skew)];
  if (!(sp > 0)) return 'The half spread is above 0.';
  if (!(sz > 0)) return 'The size of a quote is above 0.';
  if (!(rf >= 0)) return 'Look again every 0 ms or more.';
  if (!(mo >= 0)) return 'The most to hold is 0 (no limit) or more.';
  if (!(sk >= 0)) return 'The skew is 0 or more.';
  return { spread: f.unit === 'bps' ? { bps: sp } : { ticks: sp }, size: f.sizeIn === 'usd' ? { usd: sz } : { coins: sz }, refresh_ms: Math.round(rf), max_inv: mo, skew_bps: sk, sides: f.sides };
}

const box: CSSProperties = { height: 30, boxSizing: 'border-box', border: '1px solid var(--ln)', borderRadius: 7, background: 'var(--well)', color: 'var(--ink)', font: '550 12.5px/1 var(--font)', padding: '0 9px', width: '100%', minWidth: 0, outline: 'none' };
function Num({ label, value, onChange, after }: { label: string; value: string; onChange: (v: string) => void; after?: ReactNode }) {
  return (
    <label style={{ display: 'grid', gridTemplateColumns: '104px minmax(0,1fr) auto', gap: 8, alignItems: 'center', fontSize: 12.5 }}>
      <span style={{ color: 'var(--mid)', whiteSpace: 'nowrap' }}>{label}</span>
      <input aria-label={label} value={value} inputMode="decimal" spellCheck={false} autoComplete="off" onChange={(e) => onChange(e.target.value)} style={box} />
      {after ?? <span />}
    </label>
  );
}
function Pick<T extends string>({ label, value, list, onChange, title }: { label: string; value: T; list: [T, string][]; onChange: (v: T) => void; title?: string }) {
  return (
    <span title={title} style={{ position: 'relative', display: 'block', minWidth: 0 }}>
      <select aria-label={label} value={value} onChange={(e) => onChange(e.target.value as T)} style={{ ...box, appearance: 'none', WebkitAppearance: 'none', paddingRight: 26 }}>
        {list.map(([v, t]) => <option key={v} value={v}>{t}</option>)}
      </select>
      <Icon n="down" s={13} c="var(--low)" style={{ position: 'absolute', right: 8, top: 9, pointerEvents: 'none' }} />
    </span>
  );
}

/** What a run on this venue does not count, for the tooltips over its delays. */
const leftOut = (venue: string) => [
  "Every wait counts from the venue's own time stamp: the time the book takes to reach you is not in it.",
  venue === 'kuru' ? 'Kuru is a spot market: a quote to sell needs coins of your own.' : 'Funding on what is held is left out.',
  ...(venue === 'lighter' ? ['A Standard account on Lighter may send 40 new orders and 40 cancels a minute. A run does not hold to that.'] : []),
].join(' ');
/** New orders and cancels a minute, when a run on Lighter without a fee sent more of one than its Standard account may. */
const overLimit = (run: Run): [number, number] | null => {
  const q = run.answer, min = q.covered_ms / 60_000;
  if (run.market.venue !== 'lighter' || run.cfg.maker_fee !== 0 || min < 1 || Math.max(q.orders, q.cancels) / min <= 40) return null;
  return [Math.round(q.orders / min), Math.round(q.cancels / min)];
};

/** The rule, the market and the stretch, and the two ways to run it. */
function Setup({ st, form, setForm, onMarket, onTest, onLive, busy, err, quiet }: {
  st: QuoteState; form: Form; setForm: (f: Form) => void; onMarket: (m: Mk) => void; onTest: () => void; onLive: () => void; busy: boolean; err: string | null; quiet: boolean;
}) {
  const m = st.market as Mk, list: Mk[] = st.markets.some((x) => same(x, m)) ? st.markets : [m, ...st.markets];
  const key = (x: Mk) => `${x.venue}/${x.symbol}`, str = st.stretches || [], up = (p: Partial<Form>) => setForm({ ...form, ...p });
  const stretchList: [string, string][] = [...str.map(([a, b], k): [string, string] => [String(k), `${dtime(a)} to ${dday(a) === dday(b) ? clock(b) : dtime(b)}, ${span(b - a)}`]).reverse(), ...(str.length > 1 ? [['all', 'Every recorded stretch'] as [string, string]] : [])];
  const pick = form.stretch < 0 ? String(str.length - 1) : form.stretch >= str.length ? 'all' : String(form.stretch);
  const makers = st.makers || [], bot = makerOf(st, form);
  // the test a new one takes the place of, when as many are here as are kept
  const tests = st.runs.filter((r) => r.kind === 'test');
  const oldest = st.keep_tests && tests.length >= st.keep_tests ? tests.reduce((a, b) => (b.t < a.t ? b : a)) : null;
  return (
    <Card style={{ padding: 16, gap: 10, flex: 'none' }}>
      <div style={{ fontSize: 15, fontWeight: 650 }}>Market making on paper</div>
      <div style={{ fontSize: 12.5, color: 'var(--mid)', lineHeight: 1.5 }}>A bid and an ask around the mid, on the venue's real book: they wait in its queue, fill when trades reach them, and take time to move. No order is ever sent.</div>
      <div style={{ display: 'grid', gridTemplateColumns: '22px minmax(0,1fr)', gap: 8, alignItems: 'center' }}><Coin s={m.symbol} z={22} />
        <Pick label="Market" value={key(m)} list={list.map((x) => [key(x), mkName(x)])} onChange={(v) => { const x = list.find((y) => key(y) === v); if (x) onMarket(x); }} /></div>
      {str.length ? <Pick label="Stretch" value={pick} list={stretchList} onChange={(v) => up({ stretch: v === 'all' ? str.length : +v })}
        title={str.length > 1 ? 'With every recorded stretch, days without a recording are not in the time. What is held over them is in the profit.' : undefined} /> : null}
      <Pick label="Quotes by" value={bot ? form.by : ''} list={[['', 'The rule below'], ...makers.map((b): [string, string] => [makerKey(b), `${b.name}, ${b.file}`])]} onChange={(v) => up({ by: v })} />
      {bot ? (
        <div style={{ fontSize: 12.5, color: 'var(--mid)', lineHeight: 1.5 }}>
          {bot.doc || 'A maker bot of yours.'} <A to={botPath(bot.file, 'code')} style={{ color: 'var(--ink)', fontWeight: 600 }}>Open its code</A>
        </div>
      ) : <>
        <Num label="Half spread" value={form.spread} onChange={(v) => up({ spread: v })} after={<Pills<Form['unit']> h={30} list={[['bps', 'bps'], ['ticks', 'ticks']]} value={form.unit} onChange={(v) => up({ unit: v })} label="Spread unit" />} />
        <Num label="Each quote" value={form.size} onChange={(v) => up({ size: v })} after={<Pills<Form['sizeIn']> h={30} list={[['usd', 'USD'], ['coins', baseOf(m.symbol)]]} value={form.sizeIn} onChange={(v) => up({ sizeIn: v })} label="Size unit" />} />
        <Num label="Most to hold" value={form.most} onChange={(v) => up({ most: v })} after={<span style={{ fontSize: 12, color: 'var(--low)', width: 34 }}>{form.sizeIn === 'usd' ? 'USD' : baseOf(m.symbol)}</span>} />
        <Num label="Skew at most" value={form.skew} onChange={(v) => up({ skew: v })} after={<span style={{ fontSize: 12, color: 'var(--low)', width: 34 }}>bps</span>} />
        <Num label="Look again every" value={form.refresh} onChange={(v) => up({ refresh: v })} after={<span style={{ fontSize: 12, color: 'var(--low)', width: 34 }}>ms</span>} />
      </>}
      <Num label="Maker fee" value={form.fee} onChange={(v) => up({ fee: v })} after={<span style={{ fontSize: 12, color: 'var(--low)', width: 34 }}>%</span>} />
      {bot ? null : <Pills<Sides> list={[['both', 'Both sides'], ['bid', 'Bid only'], ['ask', 'Ask only']]} value={form.sides} onChange={(v) => up({ sides: v })} label="Sides" />}
      <div title={leftOut(m.venue)} style={{ fontSize: 12, color: 'var(--low)', lineHeight: 1.5 }}>
        {st.fee_note} A quote reaches the book {st.submit_ms} ms after it is decided, a cancel takes {st.cancel_ms} ms. {st.delay_note}
      </div>
      {err ? <div role="alert" style={{ fontSize: 12.5, color: 'var(--dn)' }}>{err}</div> : null}
      <div style={{ display: 'flex', gap: 8 }}>
        <B2 kind={quiet ? 'plain' : 'main'} icon="layers" onClick={onTest} disabled={busy || !str.length} style={{ flex: 1 }}>Test on the recording</B2>
        {st.live ? <B2 icon="play" onClick={onLive} disabled={busy}>Live</B2> : null}
      </div>
      {oldest ? <div title={`${mkName(oldest.market)}. Live quote bots are not counted.`} style={{ fontSize: 12, color: 'var(--mid)', lineHeight: 1.5 }}>{st.keep_tests} tests are kept. The next one replaces the oldest, made {dtime(oldest.t)} UTC.</div> : null}
      {!str.length ? <div style={{ fontSize: 12, color: 'var(--low)', lineHeight: 1.5 }}>There is no recording of {baseOf(m.symbol)} yet. Press Record in the chart's Depth panel{st.past ? ", get past days under a bot's True fill" : ''}, or quote it live.</div> : null}
      {!makers.length ? <div style={{ fontSize: 12, color: 'var(--low)', lineHeight: 1.5 }}>A maker bot of your own can quote instead of the rule: a class that extends Maker, in any bot file. <A to="docs" style={{ color: 'var(--ink)', fontWeight: 600 }}>How to write one</A></div> : null}
    </Card>
  );
}

function Runs({ rows, at }: { rows: RunRow[]; at: string | null }) {
  return (
    <Panel title={`Runs ${rows.length}`} style={{ ...R, flex: 1 }} bodyStyle={{ overflow: 'auto' }}>
      {rows.length ? rows.map((r) => (
        <button key={r.id} type="button" className="row-hover" onClick={() => go('quote/' + r.id)}
          style={{ display: 'grid', gridTemplateColumns: '18px minmax(0,1fr) auto', gap: 9, alignItems: 'center', height: 44, flex: 'none', padding: '0 14px', border: 0, borderTop: '1px solid var(--grid)', background: r.id === at ? 'var(--rai)' : 'transparent', color: 'var(--ink)', textAlign: 'left', width: '100%' }}>
          <Coin s={r.market.symbol} z={18} />
          <span style={{ minWidth: 0 }}>
            <span style={{ display: 'flex', alignItems: 'center', gap: 6, fontWeight: 600, fontSize: 13, whiteSpace: 'nowrap' }}>{mkName(r.market)}{r.on ? <span aria-label="running" style={{ width: 7, height: 7, borderRadius: 4, background: 'var(--up)' }} /> : null}{r.old ? <span title={oldSaid(r.old, r.market.venue)} style={{ fontSize: 11.5, fontWeight: 600, color: 'var(--tr)' }}>Out of date</span> : null}</span>
            <span style={{ display: 'block', color: r.error ? 'var(--dn)' : 'var(--low)', fontSize: 12, whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>{r.bot ? r.bot + ', ' : ''}{r.kind === 'live' ? (r.on ? 'live, since ' + dtime(r.t) : r.error ? 'stopped on a mistake' : 'quoted live on paper') : 'test, ' + dtime(r.from)}, {r.fills_n} fills</span>
          </span>
          <span style={{ fontWeight: 650, fontSize: 13.5, color: tone(r.pnl) }}>{r.pnl === null ? '' : money(r.pnl, 2)}</span>
        </button>
      )) : <div style={{ padding: 16, fontSize: 12.5, color: 'var(--low)' }}>Tests and live quote bots show here.</div>}
    </Panel>
  );
}

/** The profit over time against zero, with what was held under it. */
function paintRun(g: CanvasRenderingContext2D, w: number, h: number, pts: Point[]) {
  const p = P(), n = pts.length, ax = 74, W = w - ax, bt = 22, H = h - bt, top = Math.round(H * 0.64), band = H - top - 14;
  g.fillStyle = p.pan; g.fillRect(0, 0, w, h);
  if (!n) return;
  const P_ = pts.map((x) => x.pnl), I = pts.map((x) => x.inv);
  let lo = Math.min(0, ...P_), hi = Math.max(0, ...P_);
  if (!(hi - lo > 1e-9)) { lo -= 1; hi += 1; }
  const pd = (hi - lo) * 0.1; lo -= pd; hi += pd;
  const most = Math.max(...I.map(Math.abs), 1e-12);
  const t0 = pts[0].t, t1 = pts[n - 1].t > t0 ? pts[n - 1].t : t0 + 1, X = (t: number) => ((t - t0) / (t1 - t0)) * (W - 8), Y = (v: number) => ((hi - v) / (hi - lo)) * top;
  const tk = ticks(lo, hi, 4), dp = hi - lo < 20 ? tickDp(tk, 2) : 0;  // a small order's profit is in tenths of a cent, or less
  g.font = '11px ' + FONT; g.textBaseline = 'middle'; g.lineWidth = 1;
  for (const v of tk) {
    const y = Math.round(Y(v)) + 0.5;
    g.strokeStyle = p.grid; g.beginPath(); g.moveTo(0, y); g.lineTo(W, y); g.stroke();
    g.fillStyle = p.low; g.textAlign = 'left'; g.fillText(money(v, dp, false), W + 9, y);
  }
  const y0 = Math.round(Y(0)) + 0.5;
  g.strokeStyle = p.low; g.setLineDash([2, 3]); g.beginPath(); g.moveTo(0, y0); g.lineTo(W, y0); g.stroke(); g.setLineDash([]);
  const c = P_[n - 1] >= 0 ? p.up : p.dn;
  g.beginPath(); g.moveTo(X(pts[0].t), Y(P_[0]));
  for (let i = 1; i < n; i++) g.lineTo(X(pts[i].t), Y(P_[i]));
  g.strokeStyle = c; g.lineWidth = 2; g.lineJoin = 'round'; g.stroke();
  g.lineTo(X(pts[n - 1].t), y0); g.lineTo(X(pts[0].t), y0); g.fillStyle = alpha(c, 0.12); g.fill();
  // what was held: a step line around its own zero, long above in blue and short below in orange
  const mid = top + 14 + band / 2, Yi = (v: number) => mid - (v / most) * (band / 2 - 2);
  g.strokeStyle = p.grid; g.beginPath(); g.moveTo(0, Math.round(mid) + 0.5); g.lineTo(W, Math.round(mid) + 0.5); g.stroke();
  for (let i = 0; i < n; i++) {
    const x0 = X(pts[i].t), x1 = i + 1 < n ? X(pts[i + 1].t) : x0 + 1, v = I[i];
    if (Math.abs(v) < 1e-12) continue;
    g.fillStyle = alpha(v > 0 ? p.up : p.dn, 0.55); g.fillRect(x0, Math.min(mid, Yi(v)), Math.max(1, x1 - x0), Math.abs(Yi(v) - mid));
  }
  g.fillStyle = p.low; g.textAlign = 'left'; g.fillText('Held', W + 9, mid);
  g.textAlign = 'center';
  const long = t1 - t0 > 2 * 864e5, steps = [1e3, 5e3, 15e3, 3e4, 6e4, 3e5, 9e5, 18e5, 36e5, 2 * 36e5, 6 * 36e5, 12 * 36e5, 864e5, 2 * 864e5, 7 * 864e5];
  const st = steps.find((s) => (s * (W - 8)) / (t1 - t0) > 90) || 30 * 864e5;
  for (let t = Math.ceil(t0 / st) * st; t <= t1; t += st) {
    const x = X(t);
    if (x > 30 && x < W - 30) g.fillText(long ? dday(t) : st < 6e4 ? clock(t) : clock(t).slice(0, 5), x, h - bt / 2);
  }
}

/** The answer: profit marked to the mid, in yellow, and the three things it is made of. */
function Headline({ q, bot }: { q: Quoted; bot: boolean }) {
  const before = q.apart_ms === null, far = q.spread_bps === null || q.spread_bps > 200;
  const wide = before && q.spread_bps !== null && q.spread_bps > 100 && q.inv !== 0;
  // the whole time without a middle: the rule had nothing to quote around
  const never = !before && q.covered_ms > 0 && q.apart_ms! >= q.covered_ms * 0.999;
  const last = !before && far && q.inv !== 0 && q.mid !== null;
  const parts: [string, number | null][] = [['Spread earned', q.edge], ['Inventory moves', q.moves], ['Fees', -q.fees]];
  const most = Math.max(...parts.map((x) => Math.abs(x[1] ?? 0)), 1e-9);
  return (
    <div style={{ ...R, background: 'var(--yel)', color: INK, padding: '14px 18px 16px', display: 'grid', gridTemplateColumns: 'auto minmax(0,1fr)', gap: 36, alignItems: 'end' }}>
      <div>
        <div style={{ fontSize: 14, fontWeight: 600 }}>{last ? 'Profit, at the last price' : 'Profit, marked to the mid'}</div>
        <div style={{ fontSize: 96, lineHeight: 0.95, fontWeight: 700, letterSpacing: '-.06em', margin: '6px 0 6px -4px', whiteSpace: 'nowrap' }}>{q.pnl === null ? 'none' : money(q.pnl, 2)}</div>
        <div style={{ fontSize: 13, fontWeight: 600 }}>{q.pnl_bps === null ? 'Nothing traded' : `${bps(q.pnl_bps)} of the ${money(q.volume, 0, false)} traded`}{q.pnl_touch === null || q.inv === 0 ? '' : `, ${money(q.pnl_touch, 2)} at the touch`}</div>
        {wide ? <div style={{ fontSize: 12.5, fontWeight: 600, marginTop: 6, maxWidth: 520 }}>The book's spread at the end is {fix(q.spread_bps as number, 0)} bps: the mid is far from both sides, so the figure at the touch ({q.touch === null ? '' : px(q.touch)}) is the one to trust.</div> : null}
        {(q.still_share ?? 0) >= 0.0005 && !never ? <div style={{ fontSize: 12.5, fontWeight: 600, marginTop: 6, maxWidth: 520 }}>The rule stood still for {pct(q.still_share as number, (q.still_share as number) < 0.1 ? 1 : 0, false)} of the time, while the two sides of the order book stood more than 2% apart or one was empty.</div> : null}
        {never && !bot ? <div style={{ fontSize: 12.5, fontWeight: 600, marginTop: 6, maxWidth: 520 }}>All the time the two sides of this order book stood more than 2% apart or one was empty. A rule has no middle to quote around there.</div> : null}
        {last ? <div style={{ fontSize: 12.5, fontWeight: 600, marginTop: 6, maxWidth: 520 }}>At the end the order book had no middle, so what is held is valued at the last price, {px(q.mid as number)}.</div> : null}
      </div>
      <div style={{ display: 'grid', gap: 6, paddingBottom: 2 }}>
        {parts.map(([l, v]) => (
          <div key={l} style={{ display: 'grid', gridTemplateColumns: '120px minmax(0,1fr) 92px', gap: 10, alignItems: 'center', fontSize: 13, fontWeight: 600 }}>
            <span>{l}</span>
            <span style={{ height: 12, borderRadius: 4, background: INK + '22' }}><span style={{ display: 'block', height: 12, borderRadius: 4, width: `${Math.max(1.5, (Math.abs(v ?? 0) / most) * 100)}%`, background: INK, opacity: (v ?? 0) < 0 ? 0.45 : 1 }} /></span>
            <span style={{ textAlign: 'right' }}>{v === null ? '' : money(v, 2)}</span>
          </div>
        ))}
      </div>
    </div>
  );
}

function Figures({ q, symbol }: { q: Quoted; symbol: string }) {
  const f = (l: string, v: ReactNode, sub?: ReactNode, c?: string) => (
    <div style={{ minWidth: 0 }}>
      <div style={{ fontSize: 12.5, color: 'var(--mid)', whiteSpace: 'nowrap' }}>{l}</div>
      <div style={{ fontSize: 24, fontWeight: 650, letterSpacing: '-.03em', color: c || 'var(--ink)', whiteSpace: 'nowrap' }}>{v}</div>
      {sub ? <div style={{ fontSize: 12, color: 'var(--low)', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>{sub}</div> : null}
    </div>
  );
  return (
    <Card style={{ flexDirection: 'row', gap: 28, padding: '12px 18px', flex: 'none', overflowX: 'auto' }}>
      {f('Fills', String(q.fills_n), `${coins(q.bought)} bought, ${coins(q.sold)} sold`)}
      {f('Traded', money(q.volume, 0, false), `fees ${money(q.fees, 2, false)}`)}
      {f('Held now', `${coins(q.inv)} ${baseOf(symbol)}`, q.inv_usd === null ? undefined : `${money(q.inv_usd, 0, false)} at ${q.mid === null ? '' : px(q.mid)}`, tone(q.inv))}
      {f('Quoted, bid', q.bid_share === null ? '' : pct(q.bid_share, 0, false), 'of the time', 'var(--up)')}
      {f('Quoted, ask', q.ask_share === null ? '' : pct(q.ask_share, 0, false), 'of the time', 'var(--dn)')}
      {f('Quotes sent', String(q.orders), `${q.cancels} cancelled, ${q.refused} refused`)}
      {q.apart_n ? f('Book too thin', pct(q.apart_share ?? 0, (q.apart_share ?? 0) < 0.1 ? 1 : 0, false), `of the time, ${q.apart_n} ${q.apart_n === 1 ? 'time' : 'times'}`) : null}
      {f('Book known', span(q.covered_ms), q.holes ? `${q.holes} ${q.holes === 1 ? 'hole' : 'holes'} left out` : 'no hole')}
    </Card>
  );
}

function Markouts({ q }: { q: Quoted }) {
  return (
    <Panel title="After each fill" style={{ ...R, flex: 'none' }}>
      <div style={{ padding: '6px 16px 10px' }}>
        {q.markouts.map((m) => (
          <div key={m.after_ms} style={{ display: 'grid', gridTemplateColumns: '64px minmax(0,1fr) 96px', gap: 10, alignItems: 'center', height: 30, fontSize: 13 }}>
            <span style={{ color: 'var(--mid)' }}>{m.after_ms / 1000} s later</span>
            <span style={{ fontWeight: 650, fontSize: 15, color: tone(m.bps) }}>{bps(m.bps)}</span>
            <span style={{ textAlign: 'right', color: tone(m.n ? m.usd : null) }}>{m.n ? money(m.usd, 2) : ''}</span>
          </div>
        ))}
        <div style={{ fontSize: 12, color: 'var(--low)', lineHeight: 1.5, marginTop: 4 }}>The mid then against each fill's price, for its side: above zero, the fill looked good afterwards.</div>
      </div>
    </Panel>
  );
}

function Fills({ list, total }: { list: QFill[]; total: number }) {
  const cols = '128px 62px 96px 88px 76px 88px repeat(3, 70px)';
  const cell = (x: number | null) => <span style={{ textAlign: 'right', color: tone(x) }}>{x === null ? '' : x.toFixed(1)}</span>;
  return (
    <Panel title={total > list.length ? `The newest ${list.length} of ${total} fills` : `${total} ${total === 1 ? 'fill' : 'fills'}`} style={{ ...R, flex: 1 }} bodyStyle={{ overflow: 'auto' }}>
      <div style={{ display: 'grid', gridTemplateColumns: cols, gap: 10, height: 28, alignItems: 'center', padding: '0 16px', fontSize: 11.5, color: 'var(--low)', flex: 'none', position: 'sticky', top: 0, background: 'var(--pan)' }}>
        <span>Time, UTC</span><span>Side</span><span style={{ textAlign: 'right' }}>Price</span><span style={{ textAlign: 'right' }}>Size</span><span style={{ textAlign: 'right' }}>Fee</span><span style={{ textAlign: 'right' }}>Held after</span>
        <span style={{ textAlign: 'right' }}>1 s, bps</span><span style={{ textAlign: 'right' }}>10 s</span><span style={{ textAlign: 'right' }}>60 s</span>
      </div>
      {list.slice().reverse().map((f) => (
        <div key={f.n} style={{ display: 'grid', gridTemplateColumns: cols, gap: 10, height: 26, alignItems: 'center', padding: '0 16px', fontSize: 12.5, borderTop: '1px solid var(--grid)', flex: 'none', whiteSpace: 'nowrap' }}>
          <span>{dday(f.t)} {clock(f.t)}</span>
          <span style={{ fontWeight: 600, color: f.side > 0 ? 'var(--up)' : 'var(--dn)' }}>{f.side > 0 ? 'Bought' : 'Sold'}</span>
          <span style={{ textAlign: 'right' }}>{px(f.price)}</span>
          <span style={{ textAlign: 'right' }}>{coins(f.coins)}</span>
          <span style={{ textAlign: 'right', color: 'var(--mid)' }}>{money(-f.fee, 2)}</span>
          <span style={{ textAlign: 'right', color: tone(f.inv) }}>{coins(f.inv)}</span>
          {cell(f.after[0])}{cell(f.after[1])}{cell(f.after[2])}
        </div>
      ))}
    </Panel>
  );
}

/** Made by a Truefill that took a quiet Hyperliquid market for a lost line (no version: 0.1.3 or older). */
const before015 = (v?: string | null) => !v || v.localeCompare('0.1.5', 'en', { numeric: true }) < 0;

/** One run whole: what it is, the answer, the line, the markouts, the fills. */
function Shown({ run, onStop, onDelete, onAgain }: { run: Run; onStop: () => void; onDelete: () => void; onAgain: () => void }) {
  const q = run.answer, c = run.cfg, r = c.rule, m = run.market, b = run.bot;
  const by = b ? `Quoted by ${b.name} (${b.file})${q.looks ? `, asked ${q.looks.toLocaleString('en-US')} times` : ''}`
    : `${'bps' in r.spread ? r.spread.bps + ' bps' : r.spread.ticks + (r.spread.ticks === 1 ? ' tick' : ' ticks')} from the mid, ${'usd' in r.size ? money(r.size.usd, 0, false) : coins(r.size.coins) + ' ' + baseOf(m.symbol)} a quote${r.sides === 'both' ? '' : r.sides === 'bid' ? ', bid only' : ', ask only'}`;
  const over = overLimit(run);
  const how = `${by}, maker fee ${pct(c.maker_fee, 3, false)}${run.fee_from === 'unknown' ? ' (not known)' : run.fee_from === 'set' ? ' (set)' : run.fee_from === 'chain' ? ' (from the chain)' : ''}`;
  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: 8, minHeight: 0, minWidth: 0 }}>
      <Card style={{ flexDirection: 'row', alignItems: 'center', gap: 12, padding: '10px 14px 10px 18px', flex: 'none' }}>
        <Coin s={m.symbol} z={22} />
        <div style={{ minWidth: 0 }}>
          <div style={{ fontSize: 14.5, fontWeight: 650, whiteSpace: 'nowrap' }}>
            {mkName(m)}, {run.kind === 'live' ? (run.on ? 'quoting live on paper' : 'quoted live on paper') : 'test on the recording'}
            {run.on ? <span style={{ marginLeft: 10, fontSize: 12.5, fontWeight: 600, color: run.line === 'live' ? 'var(--up)' : 'var(--dn)' }} title={run.why || undefined}>{lineName[run.line || ''] || run.line}</span> : null}
          </div>
          <div style={{ fontSize: 12, color: 'var(--low)', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>
            {q.from ? `${dtime(q.from)} to ${run.on ? 'now' : dtime(q.to)} UTC. ` : run.on ? 'Waiting for the whole book. ' : ''}{how}.
          </div>
        </div>
        <Grow />
        {run.on ? <B2 icon="stop" onClick={onStop}>Stop</B2> : <B2 kind="ghost" icon="trash" onClick={onDelete}>Delete</B2>}
      </Card>
      {run.old ? <OldNote old={run.old} venue={m.venue} onAgain={onAgain} /> : null}
      <UnreadNote files={run.unread} />
      {run.error ? (
        <Card style={{ padding: '12px 18px', gap: 4, flex: 'none', background: 'var(--dn)', color: 'var(--inkon)' }}>
          <div style={{ fontSize: 14, fontWeight: 650 }}>{run.error.title || 'Stopped'}{run.error.here && run.error.line ? `, line ${run.error.line}` : ''}: {run.error.short}</div>
          {run.error.means ? <div style={{ fontSize: 12.5, lineHeight: 1.5 }}>{run.error.means}</div> : null}
          {b ? <A to={botPath(b.file, 'code')} style={{ fontSize: 12.5, fontWeight: 650, color: 'var(--inkon)', textDecoration: 'underline' }}>Open its code</A> : null}
        </Card>
      ) : null}
      <Headline q={q} bot={!!b} />
      <Figures q={q} symbol={m.symbol} />
      <div style={{ display: 'grid', gridTemplateColumns: 'minmax(0,1fr) 330px', gap: 8, minHeight: 0, flex: 1 }}>
        <div style={{ display: 'flex', flexDirection: 'column', gap: 8, minHeight: 0 }}>
          <Card style={{ flex: '0 0 230px', padding: '10px 0 0 16px' }}>
            <div style={{ fontSize: 12.5, fontWeight: 600, marginBottom: 4 }}>Profit, and what was held</div>
            <div style={{ flex: 1, minHeight: 0 }}><Surface paint={(g, w, h) => paintRun(g, w, h, q.points)} label="Profit marked to the mid over time, and the inventory under it" /></div>
          </Card>
          <Fills list={q.fills} total={q.fills_n} />
        </div>
        <div style={{ display: 'flex', flexDirection: 'column', gap: 8, minHeight: 0, overflowY: 'auto' }}>
          <Markouts q={q} />
          <Card style={{ padding: '12px 16px', gap: 6, fontSize: 12.5, color: 'var(--mid)', lineHeight: 1.5, flex: 'none' }}>
            <div style={{ color: 'var(--ink)', fontWeight: 600 }}>How it was filled</div>
            {over ? <div style={{ color: 'var(--ink)' }}>This run sent {over[0]} new quotes and {over[1]} cancels a minute. Lighter's Standard account, the one without a fee, may send 40 of each, so it could not do this run.</div> : null}
            <div title={leftOut(m.venue)}>Each quote joined the back of its price's queue and filled only when trades took what was ahead of it or went past its price, or when the book moved to it or through it. A quote reached the book {c.submit_ms} ms after it was decided and a cancel took {c.cancel_ms} ms; a quote that would have taken was refused. The public book shows how much waits at a price, not who leaves, so the place in the queue is an estimate: a real order can fill sooner or later.{q.tick === null ? '' : ` Prices are on the book's step of ${q.tick}.`}</div>
            {q.fills_n && typeof q.no_trade_n === 'number' ? <div>{q.no_trade_n
              ? `${q.no_trade_n.toLocaleString('en-US')} of ${q.fills_n.toLocaleString('en-US')} fills came from the other side of the book moving to the quote or past it, not from a trade. Some venues show the trade just after, so this is the most it can be. A real quote may not fill then: the more of them, the less this profit says.`
              : 'Every fill came from a trade at the quote or through it.'}</div> : null}
            {b ? <div>{b.name} was asked at the moments it asks for, and chose the quotes; a quote at a price it already had kept its place.</div>
              : r.max_inv > 0 ? <div>Near the most to hold{'usd' in r.size ? ', valued at the mid,' : ''} a quote gets smaller, and at it none is sent on that side. It never sells what is held.</div>
              : <div>Nothing limits what is held.</div>}
            {q.holes ? <div>A gap of more than {c.gap_ms / 1000} s with no word from the venue is a hole: every quote is taken as gone, and its time is left out. What is held over it is in the profit.{m.venue === 'hyperliquid' && run.kind === 'test' ? ' A recording made before Truefill 0.1.5 can not tell a cut line from a market where nothing changed, so some of these holes may be a quiet market.' : ''}</div> : null}
            {run.kind === 'live' && m.venue === 'hyperliquid' && before015(run.made_by) ? <div>This bot was started with Truefill {run.made_by || '0.1.3 or older'}. Up to 0.1.4, minutes in which nothing changed were left out, as if the line was lost. Since 0.1.5 they count as trading time. Start a new bot for a result counted one way.</div> : null}
          </Card>
          {run.printed ? (
            <Panel title="Printed" style={{ ...R, flex: '0 1 auto', minHeight: 0 }} bodyStyle={{ overflow: 'auto', maxHeight: 220 }}>
              <pre style={{ margin: 0, padding: '8px 16px 12px', font: '500 12px/1.55 var(--mono)', color: 'var(--mid)', whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' }}>{run.printed.slice(-6000)}</pre>
            </Panel>
          ) : null}
        </div>
      </div>
    </div>
  );
}

/** While a test runs: how far it is, and the figures so far. */
function Running({ p, onStop }: { p: Prog | null; onStop: () => void }) {
  const fig = (l: string, v: string, c?: string) => <div><div style={{ fontSize: 13, color: 'var(--mid)' }}>{l}</div><div style={{ fontSize: 34, fontWeight: 650, letterSpacing: '-.035em', lineHeight: 1.15, color: c || 'var(--ink)', whiteSpace: 'nowrap' }}>{v}</div></div>;
  return (
    <Card style={{ flexDirection: 'row', alignItems: 'center', gap: 56, padding: '18px 24px 18px 28px', alignSelf: 'start' }}>
      <div style={{ fontSize: 150, lineHeight: 0.95, fontWeight: 700, letterSpacing: '-.07em', minWidth: 300 }}>{p?.share === null || p?.share === undefined ? '0%' : pct(p.share, 0, false)}</div>
      <div>
        <div style={{ display: 'flex', gap: 44 }}>
          {fig('Fills', String(p?.fills ?? 0))}
          {fig('Profit so far', p?.pnl === null || p?.pnl === undefined ? '' : money(p.pnl, 2), tone(p?.pnl))}
        </div>
        <div style={{ fontSize: 14, color: 'var(--mid)', marginTop: 12 }}>{p?.t ? `Quoting on the recorded book, ${dtime(p.t)} UTC` : 'Reading the recorded book'}</div>
      </div>
      <Grow />
      <B2 h={44} onClick={onStop}>Stop</B2>
    </Card>
  );
}

const Quote: Screen = ({ params, query }) => {
  const id = params.id || null, asked = query.get('bot');
  const [st, setSt] = useState<QuoteState | null>(null), [err, setErr] = useState<string | null>(null), [form, setForm] = useState<Form | null>(null);
  const [run, setRun] = useState<Run | null>(null), [busy, setBusy] = useState(false), [ask, setAsk] = useState<'stop' | 'delete' | null>(null);
  const { job, start, stop, clear } = useJob<Run, Prog>();
  // only the newest ask is shown: an older answer that comes later (the first one reads every bot file) is dropped
  const asking = useRef(0);

  const load = useCallback(async (m?: Mk | null, keep = false) => {
    const n = ++asking.current;
    try {
      const s = await rpc<QuoteState>('quote.state', m ? { market: m } : {});
      if (n !== asking.current) return;
      setSt(s); setErr(null);
      // `quote?bot=<file>` opens on that file's first maker bot
      const first = asked ? (s.makers || []).find((b) => b.file === asked) : undefined;
      if (!keep && s.rule) setForm((f) => formOf(s.rule as Rule, s.maker_fee ?? 0, first ? makerKey(first) : f?.by || ''));
    } catch (e) { setErr((e as Error).message); }
  }, [asked]);
  useEffect(() => { void load(); }, [load]);

  const get = useCallback(async () => {
    if (!id) { setRun(null); return; }
    try { setRun(await rpc<Run>('quote.get', { id })); } catch (e) { setRun(null); setErr((e as Error).message); }
  }, [id]);
  useEffect(() => { void get(); }, [get]);
  // a bot that runs: its answer every second, and the list with it now and then
  useEffect(() => { if (!run?.on) return; const t = window.setInterval(() => void get(), 1000); return () => window.clearInterval(t); }, [run?.on, get]);
  useEvents((e) => { if (e.kind === 'quote') { void load(st?.market, true); if (e.body?.id === id) void get(); } });

  const args = (): Record<string, unknown> | null => {
    if (!st?.market || !form) return null;
    const rule = ruleOf(form), fee = Number(form.fee);
    if (typeof rule === 'string') { setErr(rule); return null; }
    if (!Number.isFinite(fee)) { setErr('The maker fee is a percent, such as 0.015.'); return null; }
    const a: Record<string, unknown> = { market: st.market, rule };
    const bot = makerOf(st, form);
    if (bot) a.bot = { file: bot.file, name: bot.name };
    // a fee that is not the venue's is sent; the venue's is left to the host, so the answer says where it came from
    if (Math.abs(fee / 100 - (st.maker_fee ?? 0)) > 1e-12) a.maker_fee = fee / 100;
    return a;
  };
  const test = async () => {
    const a = args(), str = st?.stretches || [];
    if (!a || !str.length) return;
    const k = form!.stretch;
    if (k >= str.length) { a.from = str[0][0]; a.to = str[str.length - 1][1]; } else { const [f, t] = str[k < 0 ? str.length - 1 : k]; a.from = f; a.to = t; }
    setErr(null);
    try {
      const j = await start('quote.test', a);
      if (j.state === 'done' && j.result) { setRun(j.result); void load(st!.market, true); if (j.result.answer.covered_ms > 0) go('quote/' + j.result.id); }
      else if (j.state === 'failed') setErr(j.error?.message || 'The test failed.');
    } catch (e) { setErr((e as Error).message); }
    clear();
  };
  // a test an older Truefill made, run once more as it was set up (#879); the old one stays in the list until deleted
  const again = async () => {
    if (!run) return;
    setErr(null);
    try {
      const j = await start('quote.again', { id: run.id });
      if (j.state === 'done' && j.result) { setRun(j.result); void load(st!.market, true); go('quote/' + j.result.id); }
      else if (j.state === 'failed') setErr(j.error?.message || 'The test failed.');
    } catch (e) { setErr((e as Error).message); }
    clear();
  };
  const live = async () => {
    const a = args();
    if (!a) return;
    setBusy(true); setErr(null);
    try { const r = await rpc<Run>('quote.start', a); setRun(r); void load(st!.market, true); go('quote/' + r.id); } catch (e) { setErr((e as Error).message); }
    setBusy(false);
  };
  const act = async (what: 'stop' | 'delete') => {
    if (!run) return;
    setAsk(null); setBusy(true);
    try {
      if (what === 'stop') setRun(await rpc<Run>('quote.stop', { id: run.id }));
      else { await rpc('quote.delete', { id: run.id }); setRun(null); go('quote', true); }
      void load(st?.market, true);
    } catch (e) { setErr((e as Error).message); }
    setBusy(false);
  };

  if (err && !st) return <Note title="Market making could not be read" tone="dn" action={<B2 onClick={() => void load()}>Try again</B2>}>{err}</Note>;
  if (!st) return <div style={{ flex: 1 }} />;
  if (!st.market || !form) {
    return (
      <Note title="Market making needs an order book" action={<B2 kind="main" icon="chart" to="">Open the chart</B2>}>
        The chart's market came from a file, which has no order book. Open a venue's market there and press Record in the Depth panel: a quoting rule can then be tested on it here.
      </Note>
    );
  }
  const running = job?.state === 'running', shown = run && (!id || run.id === id) ? run : null;
  const right = running ? <Running p={job.progress} onStop={stop} />
    : shown ? <Shown run={shown} onStop={() => setAsk('stop')} onDelete={() => setAsk('delete')} onAgain={() => void again()} />
    : (
      <Card style={{ padding: 28, gap: 10, alignSelf: 'start' }}>
        <Named s={st.market.symbol} z={24} gap={10} style={{ fontSize: 20, fontWeight: 650, letterSpacing: '-.02em' }}>Test a quoting rule on {mkName(st.market)}</Named>
        <div style={{ fontSize: 13.5, color: 'var(--mid)', lineHeight: 1.6, maxWidth: 640 }}>
          The rule keeps a bid and an ask around the mid and moves them as the book moves. Each quote waits its turn in the recorded queue, where its place is an estimate, and the time a cancel takes is time a quote can still be hit. The answer is the profit marked to the mid, the spread it earned, what holding the inventory cost, and how each fill looked a second, ten seconds and a minute later.
        </div>
        <div style={{ fontSize: 13.5, color: 'var(--mid)', lineHeight: 1.6, maxWidth: 640 }}>
          A maker bot of yours can choose the quotes instead: it is asked when it may act, sees the book and what it holds, and the same queue fills its quotes. Pick it in the menu that says The rule below.
        </div>
      </Card>
    );
  return (
    <>
      <main style={{ ...GRID, gridTemplateColumns: '320px minmax(0,1fr)' }}>
        <div style={{ display: 'flex', flexDirection: 'column', gap: 8, minHeight: 0 }}>
          <Setup st={st} form={form} setForm={setForm} onMarket={(m) => void load(m)} onTest={() => void test()} onLive={() => void live()} busy={busy || running} err={err} quiet={!!shown} />
          <Runs rows={st.runs} at={id} />
        </div>
        {right}
      </main>
      {ask === 'stop' ? <Confirm title="Stop this quote bot?" yes="Stop" onNo={() => setAsk(null)} onYes={() => act('stop')}>Its quotes are taken off and it takes no more of the book in. What it did is kept.</Confirm>
        : ask === 'delete' ? <Confirm title="Delete this run?" yes="Delete" onNo={() => setAsk(null)} onYes={() => act('delete')}>Its fills and figures go. This can not be undone.</Confirm> : null}
    </>
  );
};

export default Quote;
