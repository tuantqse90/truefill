// Compare: two saved tests side by side. The host reads both and says which is better on each figure
// (`test.compare`); with no tests named, pick two from the saved ones (`test.list`).
import { ReactNode, useEffect, useRef, useState } from 'react';
import { GRID, R } from '../../app';
import { BotBar, botPath, Market, useBot } from '../../bot';
import { ticks } from '../../chart/draw';
import { pt, Surface, SurfaceHandle } from '../../chart/Surface';
import { axisUsd, clamp, dfull, dtime, holdsUnseen, money } from '../../fmt';
import { go, Screen } from '../../router';
import { rpc, RpcError } from '../../rpc';
import { alpha, FONT, P } from '../../theme';
import { B2, Card, Grow, Icon, Named, Table } from '../../ui';
import { daysText, marketName, numText, paramName, Problem, Say, Test, writeNumbers } from './common';

type Row = { key: 'search' | 'unseen' | 'dd' | 'sharpe' | 'pf' | 'n' | 'win' | 'fees'; a: number | null; b: number | null; better: 'a' | 'b' | null };
/** `on`: which days the figures are of: those before the unseen ones, or the whole range when one of the tests kept none. */
type Answer = { a: Test; b: Test; on: 'search' | 'all'; rows: Row[]; changed: { name: string; a: number | null; b: number | null; percent: boolean }[]; same: { bot: boolean; market: boolean; range: boolean; split: boolean; /** the days the figures are of, then the account: when one of these differs no figure is called better */ days: boolean; cap: boolean; lev: boolean; fee: boolean; funding: boolean } };
type Saved = { id: string; file: string; name: string; market: Market; params: Record<string, number>; percent?: string[]; net: number; n: number; dd: number; unseen: number | null; unseen_days?: number; days: number; t: number };

const MON = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

/** Both equity lines over the same days: A in blue, B in ink, the deposit dashed, the unseen days shaded. */
function Lines({ d, onHover }: { d: Answer; onHover: (t: string) => void }) {
  const s = useRef<SurfaceHandle>(null), hov = useRef<number | null>(null), told = useRef('');
  const say = (t: string) => { if (t !== told.current) { told.current = t; onHover(t); } };
  const paint = (g: CanvasRenderingContext2D, w: number, h: number) => {
    const p = P(), A = d.a, B = d.b, ax = 66, bt = 24, W = w - ax, H = h - bt;
    g.fillStyle = p.pan; g.fillRect(0, 0, w, h);
    const t0 = Math.min(A.t0, B.t0), t1 = Math.max(A.t1, B.t1);
    if (!(t1 > t0) || H < 20) return;
    let lo = Math.min(A.cap, B.cap), hi = Math.max(A.cap, B.cap);
    for (const T of [A, B]) for (const v of T.all.eq) { if (v < lo) lo = v; if (v > hi) hi = v; }
    const pd = (hi - lo) * 0.06 || 1; lo -= pd; hi += pd;
    const X = (t: number) => (t - t0) / (t1 - t0) * W, Y = (v: number) => (hi - v) / (hi - lo) * H;
    if (d.same.split && A.t_split !== null && A.split < A.i1) { const x = X(A.t_split); g.fillStyle = alpha(p.yel, p.dark ? 0.12 : 0.22); g.fillRect(x, 0, W - x, H); }
    g.font = '11px ' + FONT; g.textBaseline = 'middle'; g.textAlign = 'left'; g.strokeStyle = p.grid; g.lineWidth = 1; g.fillStyle = p.low;
    for (const v of ticks(lo, hi, 5)) { const y = Math.round(Y(v)) + 0.5; g.beginPath(); g.moveTo(0, y); g.lineTo(W, y); g.stroke(); g.fillText(axisUsd(v), W + 9, y); }
    g.setLineDash([3, 4]); g.strokeStyle = p.low; g.beginPath(); g.moveTo(0, Math.round(Y(A.cap)) + 0.5); g.lineTo(W, Math.round(Y(A.cap)) + 0.5); g.stroke(); g.setLineDash([]);
    const line = (T: Test, c: string, lw: number) => { const n = T.all.eq.length, st = Math.max(1, Math.floor(n / 1500)); g.beginPath(); for (let i = 0; i < n; i += st) { const x = X(T.times[i]), y = Y(T.all.eq[i]); if (i) g.lineTo(x, y); else g.moveTo(x, y); } g.lineTo(X(T.times[n - 1]), Y(T.all.eq[n - 1])); g.strokeStyle = c; g.lineWidth = lw; g.lineJoin = 'round'; g.stroke(); };
    line(B, p.ink, 1.8); line(A, p.up, 2.6);
    g.fillStyle = p.low; g.textAlign = 'center';
    const from = new Date(t0); let m = Date.UTC(from.getUTCFullYear(), from.getUTCMonth() + 1, 1), last = -100;
    for (; m < t1; m = Date.UTC(new Date(m).getUTCFullYear(), new Date(m).getUTCMonth() + 1, 1)) { const x = X(m); if (x > 14 && x < W - 14 && x - last > 34) { g.fillText(MON[new Date(m).getUTCMonth()], x, h - bt / 2); last = x; } }
    if (hov.current !== null) {
      const t = t0 + clamp(hov.current / W, 0, 1) * (t1 - t0);
      const at = (T: Test) => { const k = clamp(Math.round((t - T.t0) / T.step), 0, T.all.eq.length - 1); return t < T.t0 || t > T.t1 + T.step ? null : [T.times[k], T.all.eq[k]]; };
      const a = at(A), b = at(B), x = X(t);
      g.strokeStyle = p.ink; g.lineWidth = 1; g.beginPath(); g.moveTo(x, 0); g.lineTo(x, H); g.stroke();
      for (const [q, c] of [[b, p.ink], [a, p.up]] as const) if (q) { g.fillStyle = c; g.beginPath(); g.arc(X(q[0]), Y(q[1]), 4.5, 0, 7); g.fill(); }
      const usd = (q: number[] | null) => (q ? axisUsd(Math.round(q[1])) : 'no test');
      say(`${dtime((a || b || [t])[0])}   ${usd(a)}   ${usd(b)}`);
    } else say('');
  };
  return (
    <Surface ref={s} paint={paint} label="Equity of both tests over time"
      onPointerMove={(e) => { const c = e.currentTarget, x = pt(c, e)[0]; hov.current = x > c.clientWidth - 66 ? null : x; s.current?.paint(); }}
      onPointerLeave={() => { hov.current = null; s.current?.paint(); }} />
  );
}

/** A bot by the name of its file, as in the bar over it. */
const stem = (file: string) => file.replace(/\.py$/, '');

/** Two tests, side by side. */
function Sides({ d }: { d: Answer }) {
  const A = d.a, B = d.b, bot = useBot(A.bot.file), hov = useRef<HTMLSpanElement>(null), [busy, setBusy] = useState(''), [note, setNote] = useState<string | null>(null);
  // what tells the two apart: the bot's file (two copies have one class), the numbers of one bot that differ, else the market, or when each ran
  const names = (T: Test, side: 'a' | 'b') => (!d.same.bot ? stem(T.bot.file) : d.changed.length ? d.changed.map((c) => (c[side] === null ? 'none' : numText(c[side]!, c))).join(' / ') : !d.same.market ? marketName(T.market) : dtime(T.t));
  const nameA = names(A, 'a'), nameB = names(B, 'b');
  const keep = async (T: Test, side: string) => {
    setBusy(side); setNote(null);
    try { await writeNumbers(T.bot.file, T.params); go(botPath(T.bot.file, 'report')); } catch (e) { setNote((e as RpcError).message); setBusy(''); }
  };
  // why there is no figure: the bot stopped when the unseen days ran alone, or an older Truefill saved another Sharpe ratio
  const why = (k: Row['key'], v: number | null, T: Test) => (v !== null ? undefined : k === 'unseen' ? T.checks.find((c) => c.key === 'unseen')?.stopped : k === 'sharpe' && !T.rev ? 'This test was saved before 0.1.4, which counts this figure another way.' : undefined);
  const fmt = (k: Row['key'], v: number | null, T: Test) => (v === null ? (!why(k, v, T) ? 'None' : k === 'unseen' ? 'Stopped' : 'n/a') : k === 'search' || k === 'unseen' ? money(v, 0) : k === 'dd' ? (v * 100).toFixed(1) + '%' : k === 'sharpe' ? v.toFixed(2) : k === 'pf' ? (v > 999 ? 'n/a' : v.toFixed(2)) : k === 'n' ? v.toLocaleString('en-US') : k === 'win' ? (v * 100).toFixed(0) + '%' : money(-v, 0));
  const days = (k: 'search' | 'unseen') => (daysText(A.span[k]) === daysText(B.span[k]) ? ', ' + daysText(A.span[k]) : '');
  const label: Record<Row['key'], string> = { search: 'Searched' + days('search'), unseen: 'Unseen' + days('unseen'), dd: 'Worst drop', sharpe: 'Sharpe', pf: 'Profit factor', n: 'Trades', win: 'Won', fees: 'Fees' };
  // both large figures are of the same days; those of the unseen days stand in their own row only
  const whole = d.on === 'all', span = (T: Test) => (!whole ? `Searched, ${daysText(T.span.search)}` : T.split < T.i1 ? `${daysText(T.span.all)}, unseen days in it` : daysText(T.span.all));
  const tile = (T: Test, name: string, bg: string, fg: string) => {
    const text = money(whole ? T.all.net : T.search!.net, 0);
    return (
      <div style={{ ...R, borderRadius: 14, background: bg, color: fg, padding: '18px 22px 20px', minWidth: 0, overflow: 'hidden' }}>
        <div style={{ display: 'flex', alignItems: 'center', fontSize: 18, fontWeight: 650, gap: 12 }}><span style={{ whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>{name}</span><Grow /><span style={{ fontSize: 14, fontWeight: 550, whiteSpace: 'nowrap' }}>{span(T)}</span></div>
        <div style={{ fontSize: Math.min(104, Math.round(700 / text.length)), lineHeight: 1, fontWeight: 650, letterSpacing: '-.055em', marginTop: 10, whiteSpace: 'nowrap' }}>{text}</div>
      </div>
    );
  };
  const cell = (text: string, won: boolean, c: string, title?: string) => <span title={title} style={{ textAlign: 'right', fontSize: 18, fontWeight: won ? 700 : 500, color: won ? c : 'var(--mid)', whiteSpace: 'nowrap' }}>{text}</span>;
  const cols = { display: 'grid', gridTemplateColumns: 'minmax(0,1fr) 96px 96px', columnGap: 10, alignItems: 'center', padding: '0 20px' } as const;
  // the account each ran on, only what differs
  const account = ([
    ['cap', 'Deposit', (T) => '$' + T.cap.toLocaleString('en-US', { maximumFractionDigits: 2 })], ['lev', 'Leverage', (T) => +(T.lev ?? 1).toFixed(2) + 'x'],
    ['fee', 'Taker fee', (T) => +(T.fee * 100).toFixed(5) + '%'], ['funding', 'Funding charged', (T) => (T.funding === false ? 'No' : 'Yes')],
  ] as ['cap' | 'lev' | 'fee' | 'funding', string, (T: Test) => string][]).filter(([k]) => !d.same[k]);
  // the days the figures are of, when they are not the same ones: how many, and from when to when in the tooltip
  const part = whole ? 'all' : 'search', range = (T: Test) => `${dfull(T.t0)} to ${dfull(whole ? T.t1 : T.t_split ?? T.t1)}`;
  // the buttons write a test's numbers into the bot. Two tests of one bot with the same numbers differ in the market, the days or the code: neither can be kept
  const differ = !d.same.bot || d.changed.length > 0;
  const right = (
    <>
      <B2 kind="ghost" to={`compare?a=${A.id}`}>Other tests</B2>
      {differ ? <B2 disabled={!!busy} onClick={() => void keep(B, 'b')}>Keep {nameB}</B2> : null}
      {differ ? <B2 kind="main" icon="check" disabled={!!busy} onClick={() => void keep(A, 'a')}>Keep {nameA}</B2>
        : Object.keys(A.params).length ? <B2 kind="main" icon="check" disabled={!!busy} onClick={() => void keep(A, 'a')} title="Both tests ran with them. The market and the code of the bot stay as they are.">Use these numbers</B2> : null}
    </>
  );
  return (
    <>
      {/* another market is another test: set it on the bot and open its Report */}
      <BotBar file={A.bot.file} on="Report" meta={bot.meta} onMarket={(m) => void bot.setMarket(m).then(() => go(botPath(A.bot.file, 'report')))} right={<span style={{ display: 'flex', gap: 8 }}>{right}</span>} />
      <main style={{ ...GRID, gridTemplateColumns: 'minmax(0,1fr) 400px' }}>
        <div style={{ display: 'grid', gridTemplateRows: 'auto minmax(0,1fr)', gap: 8, minHeight: 0, minWidth: 0 }}>
          <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 8 }}>{tile(A, nameA, 'var(--up)', 'var(--inkon)')}{tile(B, nameB, 'var(--ink)', 'var(--app)')}</div>
          <Card>
            <div style={{ display: 'flex', gap: 18, padding: '14px 20px 4px', fontSize: 13.5, whiteSpace: 'nowrap', flex: 'none' }}>
              <span style={{ color: 'var(--up)', fontWeight: 650 }}>{nameA}</span><span style={{ fontWeight: 650 }}>{nameB}</span>
              {d.same.split && A.split < A.i1 ? <span style={{ color: 'var(--tr)', fontWeight: 650 }}>Unseen days</span> : null}
              <Grow /><span ref={hov} style={{ whiteSpace: 'pre', fontSize: 12.5 }} />
            </div>
            <div style={{ flex: 1, minHeight: 0, padding: '0 0 4px 20px' }}><Lines d={d} onHover={(t) => { if (hov.current) hov.current.textContent = t; }} /></div>
          </Card>
        </div>
        <Card>
          <div style={{ ...cols, height: 46, flex: 'none', fontSize: 14, fontWeight: 650, textAlign: 'right' }}><span /><span title={nameA} style={{ color: 'var(--up)', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>{nameA}</span><span title={nameB} style={{ whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>{nameB}</span></div>
          {d.changed.map((c) => (
            <div key={c.name} style={{ ...cols, flex: 1, borderTop: '1px solid var(--grid)', fontSize: 14 }}>
              <span>{paramName(c.name)}</span>{cell(c.a === null ? 'None' : numText(c.a, c), true, 'var(--ink)')}{cell(c.b === null ? 'None' : numText(c.b, c), true, 'var(--ink)')}
            </div>
          ))}
          {!d.same.market ? <div style={{ ...cols, flex: 1, borderTop: '1px solid var(--grid)', fontSize: 14 }}><span>Market</span><span style={{ gridColumn: 'span 2', textAlign: 'right', color: 'var(--mid)', fontSize: 12.5 }}><Named s={A.market.symbol}>{marketName(A.market)}</Named> and <Named s={B.market.symbol}>{marketName(B.market)}</Named></span></div> : null}
          {!d.same.days ? (
            <div title={`The two ran over different days, so neither is called better. ${range(A)}, and ${range(B)}.`} style={{ ...cols, flex: 1, borderTop: '1px solid var(--grid)', fontSize: 14 }}>
              <span>{whole ? 'Range' : 'Searched range'}</span>{cell(daysText(A.span[part]), true, 'var(--ink)')}{cell(daysText(B.span[part]), true, 'var(--ink)')}
            </div>
          ) : null}
          {account.map(([k, name, of]) => (
            <div key={k} title="The two ran on different accounts, so neither is called better." style={{ ...cols, flex: 1, borderTop: '1px solid var(--grid)', fontSize: 14 }}>
              <span>{name}</span>{cell(of(A), true, 'var(--ink)')}{cell(of(B), true, 'var(--ink)')}
            </div>
          ))}
          {/* the unseen days last: every row over them is of the days the large figures are of */}
          {[...d.rows.filter((r) => r.key !== 'unseen'), ...d.rows.filter((r) => r.key === 'unseen')].map((r) => (
            <div key={r.key} style={{ ...cols, flex: 1, borderTop: '1px solid var(--grid)', fontSize: 14 }}>
              <span>{label[r.key]}</span>{cell(fmt(r.key, r.a, A), r.better === 'a', 'var(--up)', why(r.key, r.a, A))}{cell(fmt(r.key, r.b, B), r.better === 'b', 'var(--ink)', why(r.key, r.b, B))}
            </div>
          ))}
          {note ? <div role="alert" style={{ padding: '10px 20px', fontSize: 12.5, color: 'var(--dn)', borderTop: '1px solid var(--grid)' }}>{note.charAt(0).toUpperCase() + note.slice(1)}</div> : null}
        </Card>
      </main>
    </>
  );
}

/** No two tests named yet: the saved ones, to pick two. */
function Pick({ first }: { first: string | null }) {
  const [list, setList] = useState<Saved[] | null>(null), [err, setErr] = useState<RpcError | null>(null), [sel, setSel] = useState<string[]>(first ? [first] : []);
  useEffect(() => { let live = true; rpc<Saved[]>('test.list').then((x) => { if (live) setList(x); }, (e) => { if (live) setErr(e); }); return () => { live = false; }; }, []);
  if (err) return <Problem file="" error={err} />;
  if (!list) return <main style={{ ...GRID }}><Card /></main>;
  const mine = first ? list.find((t) => t.id === first) : undefined;
  if (list.length < 2) {
    return (
      <Say icon="copy" title={list.length ? 'Only one test is saved' : 'No test is saved yet'} actions={mine ? <B2 kind="ink" to={botPath(mine.file, 'report')}>Back to the report</B2> : <B2 kind="ink" icon="bot" to="bots">All bots</B2>}>
        {list.length ? 'Try other numbers on the Report, then compare again.' : 'Open a bot and test it. The newest 500 tests are kept.'}
      </Say>
    );
  }
  const picked = sel.filter((id) => list.some((t) => t.id === id));
  const toggle = (id: string) => setSel((s) => (s.includes(id) ? s.filter((x) => x !== id) : [...s, id].slice(-2)));
  const left = (x: ReactNode) => <span style={{ display: 'block', textAlign: 'left' }}>{x}</span>;
  const nums = (t: Saved) => Object.entries(t.params).map(([k, v]) => numText(v, { percent: !!t.percent?.includes(k) })).join(' / ');
  return (
    <main style={{ flex: 1, minHeight: 0, display: 'flex', padding: 8, boxSizing: 'border-box' }}>
      <Card style={{ flex: 1 }}>
        <div style={{ display: 'flex', alignItems: 'center', gap: 12, padding: '16px 18px 14px', flex: 'none', borderBottom: '1px solid var(--ln)' }}>
          <span style={{ fontSize: 30, fontWeight: 650, letterSpacing: '-.03em', lineHeight: 1.1 }}>Pick two tests</span><Grow />
          <span style={{ fontSize: 13, color: 'var(--mid)' }}>{list.some(holdsUnseen) ? 'Net profit is over all days, the unseen days too. ' : ''}{picked.length} of 2 picked</span>
          <B2 kind="main" icon="copy" disabled={picked.length !== 2} onClick={() => go(`compare?a=${picked[0]}&b=${picked[1]}`)}>Compare these two</B2>
        </div>
        <div className="scroll" style={{ flex: 1 }}>
          <Table widths={[21, 18, 22, 14, 11, 14]} head={['Bot', left('Market'), left('Numbers'), 'Net profit', 'Worst drop', 'Tested']}
            onRow={(i) => toggle(list[i].id)} rowStyle={(i) => (picked.includes(list[i].id) ? { background: 'var(--sel)' } : undefined)}
            rows={list.map((t) => {
              const on = picked.includes(t.id);
              return [
                <span key="c" style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
                  <span role="checkbox" aria-checked={on} aria-label={`Pick ${stem(t.file)}, ${nums(t)}`} style={{ width: 15, height: 15, flex: 'none', borderRadius: 4, display: 'grid', placeItems: 'center', boxSizing: 'border-box', background: on ? 'var(--ink)' : 'var(--well)', border: `1px solid ${on ? 'var(--ink)' : 'var(--ln)'}`, color: 'var(--app)' }}>{on ? <Icon n="check" s={11} w={2.6} /> : null}</span>
                  {stem(t.file)}
                </span>,
                left(<Named s={t.market.symbol} z={16}>{marketName(t.market)}</Named>), left(nums(t)),
                <span key="n" style={{ color: t.net >= 0 ? 'var(--up)' : 'var(--dn)', fontWeight: 600 }}>{money(t.net, 0)}</span>,
                (t.dd * 100).toFixed(1) + '%', dtime(t.t),
              ];
            })} />
        </div>
      </Card>
    </main>
  );
}

const Compare: Screen = ({ query }) => {
  const a = query.get('a'), b = query.get('b');
  const [d, setD] = useState<Answer | null>(null), [err, setErr] = useState<RpcError | null>(null);
  useEffect(() => {
    setD(null); setErr(null);
    if (!a || !b) return;
    let live = true;
    rpc<Answer>('test.compare', { a, b }).then((x) => { if (live) setD(x); }, (e) => { if (live) setErr(e); });
    return () => { live = false; };
  }, [a, b]);
  if (!a || !b) return <Pick key={a || ''} first={a} />;
  if (err) return err.code === 'not_found' ? <Say icon="warn" title="One of these tests is gone" actions={<B2 kind="ink" to="compare">Pick two tests</B2>} /> : <Problem file="" error={err} />;
  if (!d) return <main style={{ ...GRID, gridTemplateColumns: 'minmax(0,1fr) 400px' }}><Card /><Card /></main>;
  return <Sides key={a + ':' + b} d={d} />;
};
export default Compare;
