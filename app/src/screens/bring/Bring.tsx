// One brought list: what was read, how much of it to check, then what a real fill leaves. The host reads OKX's days and
// prices (`bring.plan`, `bring.start`); a trade without a book has a reason here and never a figure.
import { CSSProperties, ReactNode, useCallback, useEffect, useMemo, useState } from 'react';
import { bytes, dfull, dtime, dday, money, tone } from '../../fmt';
import { go, Screen } from '../../router';
import { follow, Job, rpc, RpcError, useRpc } from '../../rpc';
import { B2, Card, Coin, Grow, Icon, Input, Note, tidy } from '../../ui';
import { about } from '../data/kit';
import { Ask, Brought, Choice, count, Done, Plan, Prog, Result, Row, trades, zone, ZONES } from './api';
import { HERE } from '../../ui/os';

const MON = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
const DAY = 86_400_000;
const PAGE = 200;
const under: CSSProperties = { border: 0, padding: 0, background: 'none', color: 'inherit', textDecoration: 'underline', textUnderlineOffset: 3 };
/** "2 to 11 Dec", "Nov 2025 to Dec 2026". */
function stretch(a: number, b: number) {
  const x = new Date(a), y = new Date(b), mon = (d: Date) => `${MON[d.getUTCMonth()]} ${d.getUTCFullYear()}`;
  if (b - a > 90 * DAY) return `${mon(x)} to ${mon(y)}`;
  if (dday(a) === dday(b)) return `${x.getUTCDate()} ${MON[x.getUTCMonth()]}`;
  return `${x.getUTCDate()}${x.getUTCMonth() === y.getUTCMonth() ? '' : ' ' + MON[x.getUTCMonth()]} to ${y.getUTCDate()} ${MON[y.getUTCMonth()]}`;
}

function Head({ right, more, id }: { right: ReactNode; more?: boolean; id: string }) {
  return (
    <div style={{ display: 'flex', alignItems: 'flex-end', gap: 16, flex: 'none' }}>
      <h1 style={{ margin: 0, fontSize: 44, lineHeight: 1.1, fontWeight: 650, letterSpacing: '-.036em' }}>Your trades, on the real book</h1>
      <Grow /><span style={{ fontSize: 14, color: 'var(--mid)', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{right}</span>
      <B2 to={`bring/${id}/beside`} icon="copy">Compare with a test</B2>
      {more ? <B2 to="bring" icon="plus">Another file</B2> : null}
    </div>
  );
}

function Cell({ label, children, foot }: { label: string; children: ReactNode; foot: ReactNode }) {
  return (
    <Card style={{ borderRadius: 12, padding: '16px 20px', fontSize: 14, overflow: 'visible' }}>
      <div style={{ color: 'var(--mid)' }}>{label}</div>
      <div style={{ fontSize: 'clamp(22px, 1.9vw, 30px)', fontWeight: 650, letterSpacing: '-.035em', margin: '9px 0 7px', display: 'flex', alignItems: 'center', gap: 9, whiteSpace: 'nowrap', minHeight: 36 }}>{children}</div>
      <div style={{ color: 'var(--mid)', lineHeight: 1.4 }}>{foot}</div>
    </Card>
  );
}

function Warn({ children }: { children: ReactNode }) {
  return <div role="alert" style={{ flex: 'none', display: 'flex', alignItems: 'center', gap: 12, padding: '12px 16px', borderRadius: 10, background: 'var(--dn)', color: 'var(--inkon)', fontSize: 14, fontWeight: 600, lineHeight: 1.4 }}><Icon n="warn" s={18} w={1.8} /><span>{children}</span></div>;
}

/** Pick the market on OKX: a search over its perpetuals, the busiest first. */
function Markets({ onPick, onClose }: { onPick: (s: string) => void; onClose: () => void }) {
  const list = useRpc<{ markets: { symbol: string; name: string }[] }>('market.list', { venue: 'okx' });
  const [q, setQ] = useState('');
  useEffect(() => { const f = (e: KeyboardEvent) => { if (e.key === 'Escape') onClose(); }; window.addEventListener('keydown', f); return () => window.removeEventListener('keydown', f); }, [onClose]);
  const hits = (list.data?.markets ?? []).filter((m) => m.symbol.endsWith('-USDT-SWAP') && m.symbol.includes(q.trim().toUpperCase())).slice(0, 60);
  return (
    <div onPointerDown={(e) => { if (e.target === e.currentTarget) onClose(); }} style={{ position: 'fixed', inset: 0, zIndex: 40, background: 'color-mix(in srgb, var(--app) 77%, transparent)', display: 'flex', justifyContent: 'center', alignItems: 'flex-start' }}>
      <section role="dialog" aria-modal="true" aria-label="The market on OKX" style={{ marginTop: 90, width: 420, maxWidth: '92vw', maxHeight: 'calc(100vh - 150px)', display: 'flex', flexDirection: 'column', gap: 10, padding: 16, boxSizing: 'border-box', borderRadius: 14, border: '1px solid var(--ln)', background: 'var(--pan)' }}>
        <div style={{ fontSize: 19, fontWeight: 650, letterSpacing: '-.02em' }}>Which market were they on?</div>
        <Input value={q} onChange={setQ} label="Search OKX" placeholder="SOL" autoFocus onEnter={() => { if (hits[0]) onPick(hits[0].symbol); }} />
        <div className="scroll" style={{ flex: 1, display: 'flex', flexDirection: 'column' }}>
          {list.error ? <Note title={list.error.message} tone="dn" action={<B2 onClick={list.reload}>Try again</B2>} /> : !list.data ? <Note title="Asking OKX" /> : !hits.length ? <Note title="OKX has no such market" /> : hits.map((m) => (
            <button key={m.symbol} type="button" className="row-hover" onClick={() => onPick(m.symbol)} style={{ display: 'flex', alignItems: 'center', gap: 10, height: 40, flex: 'none', padding: '0 8px', border: 0, borderRadius: 8, background: 'transparent', textAlign: 'left', fontSize: 15, fontWeight: 600 }}><Coin s={m.symbol} z={22} />{tidy(m.symbol)}</button>
          ))}
        </div>
      </section>
    </div>
  );
}

/** What the file held, and the two things a file may not say: its market and its clock. */
function Facts({ b, onSet }: { b: Brought; onSet: (a: Record<string, unknown>) => void }) {
  const [open, setOpen] = useState(false);
  const named = b.markets[b.market]?.symbol;
  const left = [b.skipped ? `${count(b.skipped)} skipped` : '', b.open ? `${count(b.open)} still open, left out` : ''].filter(Boolean).join(', ') || 'None skipped';
  const change = (word: string) => <button type="button" onClick={() => setOpen(true)} title={b.result ? 'Another market drops what was checked here' : undefined} style={under}>{word}</button>;
  return (
    <>
      <div style={{ display: 'grid', gridTemplateColumns: 'repeat(4, minmax(0,1fr))', gap: 8, flex: 'none' }}>
        <Cell label="Read from the file" foot={<>{left}{b.first_bad ? <span style={{ display: 'block' }}>{b.first_bad.line ? `Line ${b.first_bad.line}: ` : ''}{b.first_bad.why}</span> : null}</>}>{trades(b.trades)}</Cell>
        <Cell label="Your test said" foot={b.note ?? (b.fee === null ? 'The file has no fees, so none are taken' : b.fee < 0 ? 'Its fees are below zero. Bring the file again' : 'Fees included')}><span style={{ color: tone(b.net) }}>{money(b.net, 0)}</span></Cell>
        <Cell label="From, to" foot={b.zoned ? 'The file names its time zone' : (
          <label title={b.result ? 'Another clock drops what was checked here' : undefined}>Times read as <select value={b.zone} aria-label="The clock of the file" onChange={(e) => onSet({ zone: +e.target.value })} style={{ ...under, font: 'inherit', cursor: 'pointer', width: `${zone(b.zone).length + 3}ch` }}>{ZONES.map((z) => <option key={z} value={z}>{zone(z)}</option>)}</select>{b.zone_by === 'prices' ? ', as the prices say' : ''}</label>
        )}>{stretch(b.t0, b.t1)}</Cell>
        <Cell label="Priced on" foot={b.okx ? <>{b.okx_by === 'file' ? `${named} in the file. ` : b.okx_by === 'name' ? "From the file's name. " : 'You picked it. '}{change('Change')}</> : named ? `The file says ${named}. It was not found on OKX, or OKX could not be asked.` : 'The file names no market.'}>
          {b.okx ? <><Coin s={b.okx} z={28} />{tidy(b.okx).replace(/-USDT$/, '')}, OKX</> : <B2 kind="main" h={36} onClick={() => setOpen(true)}>Pick a market</B2>}
        </Cell>
      </div>
      {open ? <Markets onClose={() => setOpen(false)} onPick={(s) => { setOpen(false); onSet({ okx: s }); }} /> : null}
    </>
  );
}

function Offer({ c, all, on, onPick }: { c: Choice; all: number; on: boolean; onPick: () => void }) {
  return (
    <button type="button" role="radio" aria-checked={on} onClick={onPick} style={{ border: 0, background: 'var(--rai)', borderRadius: 12, padding: '20px 22px', textAlign: 'left', boxShadow: on ? 'inset 0 0 0 2px var(--yel)' : 'none' }}>
      <span style={{ display: 'block', fontSize: 17, fontWeight: 650 }}>{c.days ? `Newest ${c.days} days` : 'Every trade'}</span>
      <span style={{ display: 'flex', alignItems: 'baseline', gap: 10, margin: '22px 0 20px' }}><span style={{ fontSize: 64, lineHeight: 1, fontWeight: 650, letterSpacing: '-.045em' }}>{count(c.trades)}</span><span style={{ fontSize: 17, fontWeight: 600, color: 'var(--mid)' }}>{c.left === c.trades ? 'trades' : `trades, ${count(c.trades - c.left)} checked`}</span></span>
      <span style={{ display: 'block', height: 6, borderRadius: 3, background: 'var(--ln)' }}><span style={{ display: 'block', height: 6, borderRadius: 3, background: 'var(--yel)', width: `${Math.max(1, (c.trades / all) * 100)}%` }} /></span>
      <span style={{ display: 'flex', justifyContent: 'space-between', marginTop: 16, fontSize: 14, fontWeight: 650 }}><span>{c.left ? bytes(c.bytes) : 'All checked'}</span><span style={{ color: 'var(--mid)' }}>{c.left ? about(c.seconds) : ''}</span></span>
    </button>
  );
}

function Working({ j, onStop }: { j: Job<Done, Prog> | null; onStop: () => void }) {
  const p = j?.progress, share = p?.share ?? 0;
  return (
    <Card style={{ borderRadius: 12, padding: '20px 24px', flex: 'none' }}>
      <div style={{ display: 'flex', alignItems: 'baseline', gap: 14 }}><span style={{ fontSize: 24, fontWeight: 650, letterSpacing: '-.025em' }}>{p?.phase === 'book' ? `Reading ${dfull(p.day ?? 0)}` : 'Laying your trades on the candles'}</span>
        <span style={{ fontSize: 14, color: 'var(--mid)' }}>{p?.phase === 'book' ? `Day ${(p.n ?? 0) + 1} of ${p.days}${p.left_s ? `, ${about(p.left_s)} left` : ''}` : ''}</span></div>
      <div style={{ display: 'flex', alignItems: 'baseline', gap: 10, margin: '26px 0 20px' }}><span style={{ fontSize: 88, lineHeight: 1, fontWeight: 650, letterSpacing: '-.045em' }}>{count(p?.priced ?? 0)}</span><span style={{ fontSize: 20, fontWeight: 600, color: 'var(--mid)' }}>{p?.of ? `of ${trades(p.of)} priced` : 'priced'}</span></div>
      <div role="progressbar" aria-valuenow={Math.round(share * 100)} aria-valuemin={0} aria-valuemax={100} aria-label="Days read" style={{ height: 6, borderRadius: 3, background: 'var(--ln)' }}><div style={{ height: 6, borderRadius: 3, background: 'var(--yel)', width: `${share * 100}%` }} /></div>
      <div style={{ display: 'flex', alignItems: 'center', gap: 22, marginTop: 20 }}>
        <span style={{ fontSize: 14, color: 'var(--mid)' }}>{p?.total ? `${bytes(p.read ?? 0)} of ${bytes(p.total)}. ` : ''}You can leave this screen. What is checked stays.</span><Grow />
        <B2 h={46} style={{ borderRadius: 10 }} onClick={onStop} disabled={!j || j.state !== 'running'}>Stop</B2>
      </div>
    </Card>
  );
}

/** Every entry has the same distance from its bar's price. Only the person knows whether their test added it. */
function Slipped({ a, venue, onSay }: { a: Ask; venue: string; onSay: (yes: boolean) => void }) {
  const far = a.share !== null ? `${+(a.share * 100).toFixed(3)}%` : a.steps === 1 ? 'one price step' : `${a.steps} price steps`;
  return (
    <Card style={{ borderRadius: 12, padding: '20px 24px', flex: 'none' }}>
      <div style={{ fontSize: 24, fontWeight: 650, letterSpacing: '-.025em' }}>Did your test add slippage?</div>
      <div style={{ display: 'flex', alignItems: 'center', gap: 12, marginTop: 12 }}>
        <span style={{ fontSize: 14, color: 'var(--mid)', lineHeight: 1.45 }}>Nearly every entry is {far} worse than its bar's {a.at_close ? 'close' : 'open'} on {venue}.<br />If it did not, the orders filled inside their bars.</span><Grow />
        <B2 h={46} style={{ borderRadius: 10 }} onClick={() => onSay(false)}>No</B2>
        <B2 kind="main" h={46} style={{ borderRadius: 10 }} onClick={() => onSay(true)}>Yes, it did</B2>
      </div>
    </Card>
  );
}

function Choose({ b, onStart, onSet, onView }: { b: Brought; onView: (b: Brought) => void; onStart: (a: Record<string, unknown>) => void; onSet: (a: Record<string, unknown>) => void }) {
  const [plan, setPlan] = useState<Plan | null>(null), [err, setErr] = useState<string | null>(null), [n, setN] = useState<number | null>(null), [again, setAgain] = useState(0), [days, setDays] = useState(false);
  useEffect(() => {
    let live = true;
    setPlan(null); setErr(null); setDays(false);
    if (!b.okx) return;
    rpc<{ job: string }>('bring.plan', { id: b.id }).then((r) => follow<Plan, { phase: 'source' | 'days' }>(r.job, (j) => { if (live) setDays(j.progress?.phase === 'days'); })).then((j) => {
      if (!live) return;
      if (j.state === 'done' && j.result) { const p = j.result; onView(p.view); if (p.view.zone !== b.zone) return; setPlan(p); setN((was) => (p.choices.find((c) => c.days === was && c.left) ?? p.choices.find((c) => c.left) ?? p.choices[0])?.days ?? null); } else setErr(j.error?.message ?? 'OKX did not answer.');
    }).catch((e) => { if (live) setErr((e as RpcError).message); });
    return () => { live = false; };
  }, [b.id, b.okx, b.market, b.zone, again]);
  const c = plan?.choices.find((x) => x.days === n);
  const wrong = plan && plan.known > 0 && plan.odd * 5 > plan.known;
  const coin = tidy(b.okx ?? '').replace(/-USDT$/, '');
  return (
    <>
      <Facts b={b} onSet={onSet} />
      {wrong ? <Warn>{coin} was not at these prices on OKX: {count(plan.odd)} of {trades(plan.known)}. Pick another market{b.zoned ? '' : ', or the clock these times were written in'}.</Warn> : null}
      {!b.okx ? null : err ? <Card style={{ borderRadius: 12, minHeight: 240 }}><Note title="Your trades could not be looked up" tone="dn" action={<B2 onClick={() => setAgain((x) => x + 1)}>Try again</B2>}>{err}</Note></Card>
        : !plan ? <Card style={{ borderRadius: 12, minHeight: 240 }}><Note title={days ? 'Asking OKX which days it has' : "Finding where your test's prices come from"}>{days ? 'A list of a year takes about 20 seconds.' : null}</Note></Card>
        : b.shut ? <Card style={{ borderRadius: 12, minHeight: 240 }}><Note title="These trades can't be checked">{b.shut}</Note></Card>
        : b.asks ? <Slipped a={b.asks} venue={b.source?.venue ?? ''} onSay={(slip) => onSet({ slip })} />
        : !plan.choices.length ? <Card style={{ borderRadius: 12, minHeight: 240 }}><Note title="OKX has no order book of these days">Nothing can be checked, and no figure is guessed.</Note></Card>
        : (
          <Card style={{ borderRadius: 12, padding: '20px 24px', flex: 'none' }}>
            <div style={{ display: 'flex', alignItems: 'baseline', gap: 14 }}><span style={{ fontSize: 24, fontWeight: 650, letterSpacing: '-.025em' }}>How many to check</span><span style={{ fontSize: 14, color: 'var(--mid)' }}>OKX sends the book to {HERE}, one file a day.</span></div>
            <div role="radiogroup" aria-label="How many to check" style={{ display: 'grid', gridTemplateColumns: 'repeat(3, minmax(0,1fr))', gap: 8, marginTop: 16 }}>{plan.choices.map((x) => <Offer key={x.days} c={x} all={plan.trades} on={x.days === n} onPick={() => setN(x.days)} />)}</div>
            <div style={{ display: 'flex', alignItems: 'center', gap: 12, marginTop: 20 }}>
              <span style={{ fontSize: 14, color: 'var(--mid)', lineHeight: 1.45 }}>{plan.none ? <>OKX has no book for {trades(plan.none)}. No figure is guessed for them.<br /></> : <>Each file is read, then dropped.<br /></>}Stop any time: what is checked stays.{b.result ? ' Another clock or market drops it.' : ''}</span><Grow />
              <B2 h={46} style={{ borderRadius: 10 }} to={b.result ? `bring/${b.id}` : 'bring'}>Cancel</B2>
              <B2 kind="main" h={46} style={{ borderRadius: 10 }} disabled={!c?.left} onClick={() => onStart({ days: n })}>{c?.left ? `Check ${trades(c.left)}` : 'All checked'}</B2>
            </div>
          </Card>
        )}
    </>
  );
}

const COLS = 'minmax(0,1.35fr) minmax(0,.6fr) minmax(0,.9fr) minmax(0,1.5fr)';

function Where({ r }: { r: Result }) {
  const list: [string, number][] = [['Spread, depth', r.book], ['Delay', r.delay], ['Stops slip', r.stop]], most = Math.max(...list.map((x) => Math.abs(x[1])), 1e-9);
  return (
    <Card style={{ borderRadius: 12, padding: '16px 22px', flex: 'none', fontSize: 14 }}>
      <div style={{ fontWeight: 650, fontSize: 16, marginBottom: 6 }}>Where it went</div>
      {list.map(([l, v]) => (
        <div key={l} style={{ display: 'grid', gridTemplateColumns: '120px minmax(0,1fr) 78px', alignItems: 'center', height: 36 }}>
          <span style={{ color: 'var(--mid)' }}>{l}</span>
          <span style={{ height: 12, width: `${(Math.abs(v) / most) * 100}%`, background: v < 0 ? 'var(--dn)' : 'var(--up)', borderRadius: 3 }} />
          <b style={{ textAlign: 'right', fontWeight: 650 }}>{money(v, 0)}</b>
        </div>
      ))}
    </Card>
  );
}

/** Why trades have no price, a sentence for each reason. */
function unchecked(r: Result): string[] {
  const short = r.untouched + r.unfilled + r.part, book = r.none - r.inside - r.never - r.no_bar - r.closed - r.moved - r.both - r.maybe - r.beside - r.unknown - r.thin - r.gap - short, one = (n: number, a: string, b: string) => `${count(n)} ${n === 1 ? a : b}`;
  return [
    r.inside ? `${one(r.inside, 'opened inside its bar', 'opened inside their bars')}, by a stop or limit order. The file does not say when.` : '',
    r.never ? `${one(r.never, 'has', 'have')} a price its bar never had.` : '',
    r.unknown ? `${one(r.unknown, 'gives', 'give')} a reason Truefill does not know: ${r.words.slice(0, 3).map((w) => `“${w[0]}”`).join(', ')}${r.words.length > 3 ? ` and ${r.words.length - 3} more` : ''}. Write Stop, Take or Exit there and bring the file again.` : '',
    r.closed ? `${one(r.closed, 'closed inside its bar', 'closed inside their bars')}. The file does not say when.` : '',
    r.both ? `${one(r.both, 'closed', 'closed')} in a bar that opened and ended at the same price. The file does not say which of the two it was.` : '',
    r.maybe ? `${one(r.maybe, 'left at the closing price of its bar', 'left at the closing price of their bars')}. The file does not say if that was a stop, a take or a sale at the close.` : '',
    r.beside ? `${one(r.beside, 'was', 'were')} sent at the moment of an exit that is not known. The price depends on which went first.` : '',
    r.moved ? `${one(r.moved, 'stop was moved inside its bar', 'stops were moved inside their bars')}. The file does not say when.` : '',
    r.no_bar ? `${one(r.no_bar, 'has', 'have')} no candle.` : '',
    r.untouched ? `${one(r.untouched, 'stop or take was', 'stops or takes were')} never reached on OKX.` : '',
    r.unfilled ? `${one(r.unfilled, 'take was', 'takes were')} reached and not filled.` : '',
    r.part ? `${one(r.part, 'take was', 'takes were')} filled only in part.` : '',
    r.thin ? `${one(r.thin, 'was', 'were')} larger than the whole book on OKX.` : '',
    r.gap ? `${one(r.gap, 'has', 'have')} a hole in the book at that moment.` : '',
    book ? `${one(book, 'has', 'have')} no order book on OKX.` : '',
    r.left ? `The ${r.left === 1 ? 'day' : 'days'} of ${count(r.left)} ${r.left === 1 ? 'was' : 'were'} not read.` : '',
  ].filter(Boolean);
}

function Shown({ b, r, onExact, busy }: { b: Brought; r: Result; onExact: (i: number) => void; busy: boolean }) {
  const [only, setOnly] = useState(false), [n, setN] = useState(PAGE);
  const long = b.t1 - b.t0 > 300 * DAY;
  const rows = useMemo(() => r.rows.filter((x) => !only || x.never).reverse(), [r, only]);
  const short = r.untouched + r.unfilled + r.part;
  const out = r.left + r.none, figure = r.priced ? money(r.net, 0, false) : r.left ? 'Nothing yet' : 'No price';
  const line = (x: Row) => (
    <div key={x.i} style={{ display: 'grid', gridTemplateColumns: COLS, alignItems: 'center', minHeight: 44, flex: 'none', padding: '0 20px', borderTop: '1px solid var(--ln)', fontSize: 14 }}>
      <span>{long ? `${dfull(x.t)} ${dtime(x.t).slice(-5)}` : dtime(x.t)}</span>
      <span style={{ color: 'var(--mid)' }}>{x.side > 0 ? 'Long' : 'Short'}</span>
      <span>{money(x.net, 0)}</span>
      {x.true === undefined ? <span style={{ color: 'var(--low)', fontWeight: 600 }}>{x.none}</span> : (
        <span style={{ display: 'flex', alignItems: 'center', gap: 8, fontWeight: 650, color: tone(x.true) }}>{x.about ? 'about ' : ''}{money(x.true, 0)}
          {x.about ? <><Grow /><button type="button" disabled={busy} title="Reads OKX's full file of each day this trade needs. One can be a few hundred MB." onClick={() => onExact(x.i)} style={{ ...under, fontWeight: 550, fontSize: 13, color: 'var(--mid)', opacity: busy ? 0.45 : 1 }}>Price it exactly</button></> : null}</span>
      )}
    </div>
  );
  return (
    <div style={{ display: 'grid', gridTemplateColumns: 'minmax(330px, 420px) minmax(0,1fr)', gap: 8, flex: '1 0 auto', minHeight: 520, height: 0 }}>
      <div className="scroll" style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
        <div style={{ borderRadius: 12, padding: '22px 24px', background: 'var(--yel)', color: '#060708', flex: 'none' }}>
          <div style={{ fontWeight: 600, fontSize: 16 }}>What a real fill leaves</div>
          <div style={{ fontSize: figure.length > 8 ? 60 : figure.length > 6 ? 72 : 88, fontWeight: 650, letterSpacing: '-.045em', lineHeight: 1, margin: '14px 0 16px', whiteSpace: 'nowrap' }}>{figure}</div>
          <div style={{ display: 'flex', justifyContent: 'space-between', gap: 12, fontWeight: 600, fontSize: 14 }}><span title="What the trades with a price made in your test">{r.priced ? `of ${money(r.mine, 0, false)} in your test` : ''}</span><span>{out ? `${count(r.priced)} of ${trades(r.priced + out)}` : trades(r.priced)}{r.kept === null ? '' : `, ${Math.round(r.kept * 100)}% kept`}</span></div>
          {short ? <div style={{ fontWeight: 600, fontSize: 14, lineHeight: 1.4, marginTop: 6 }}>Not in it: {count(short)} {short === 1 ? 'order' : 'orders'} that did not fill, {money(r.short, 0)} in your test</div> : null}
        </div>
        {r.priced ? <Where r={r} /> : null}
        {out ? (
          <Card style={{ borderRadius: 12, padding: '16px 22px 18px', flex: 'none', fontSize: 14, lineHeight: 1.5 }}>
            <div style={{ fontWeight: 650, fontSize: 16, marginBottom: 4 }}>{trades(out)} {out === 1 ? 'has' : 'have'} no price</div>
            <div style={{ color: 'var(--mid)' }}>{unchecked(r).map((x) => <div key={x}>{x}</div>)}<div>No figure is guessed, and {out === 1 ? 'it is' : 'they are'} in no sum here.</div></div>
            {r.left ? <B2 h={42} style={{ borderRadius: 10, marginTop: 12 }} disabled={busy} onClick={() => go(`bring/${b.id}?more=1`)}>Get more days</B2> : null}
          </Card>
        ) : null}
      </div>
      <Card style={{ borderRadius: 12 }}>
        <div style={{ display: 'grid', gridTemplateColumns: COLS, alignItems: 'center', height: 42, flex: 'none', padding: '0 20px', fontSize: 13, color: 'var(--mid)' }}><span>Opened, UTC</span><span>Side</span><span>Your test</span><span>Real fill</span></div>
        <div className="scroll" style={{ flex: 1, display: 'flex', flexDirection: 'column' }}>
          {rows.slice(0, n).map(line)}
          {rows.length > n ? <div style={{ padding: 16, borderTop: '1px solid var(--ln)' }}><B2 onClick={() => setN((x) => x + 5 * PAGE)}>Show more, {count(rows.length - n)} left</B2></div> : null}
        </div>
        {r.never ? (
          <div style={{ flex: 'none', padding: '16px 20px', borderTop: '1px solid var(--ln)', display: 'flex', alignItems: 'center', gap: 18, fontSize: 14, lineHeight: 1.5 }}>
            <span style={{ flex: 1 }}><b style={{ fontSize: 16, fontWeight: 650 }}>{r.never === 1 ? '1 trade looks' : `${count(r.never)} trades look`} too good</b><br /><span style={{ color: 'var(--mid)' }}>They opened or closed at a price their candle never had, so they are not priced. Your test may be reading ahead.</span></span>
            <B2 h={42} style={{ borderRadius: 10 }} onClick={() => { setOnly(!only); setN(PAGE); }}>{only ? 'Show all' : 'Show them'}</B2>
          </div>
        ) : null}
        <div style={{ flex: 'none', padding: '12px 20px 14px', borderTop: '1px solid var(--ln)', fontSize: 13, lineHeight: 1.5, color: 'var(--mid)' }}>
          {r.full && r.full === r.priced ? "Priced on OKX's full book." : <>Priced on OKX's book, once a second. A trade that says about can be well off, because the price ran just then. A stop gets the worse of the two books around it; a few still come out too good, others too harsh. Over many trades this mostly evens out, so trust the total more than any one trade.</>}
          {r.by_price ? ' Your file gives no reasons, so stops, takes and sales at the close were told by their price. A few can be the wrong one.' : ''} {`${r.delay_ms} ms from order to book.`}{b.note ? ` ${b.note}` : b.fee === null ? ' The file has no fees, so none are taken.' : ''}{b.funded ? '' : ' No funding is in this figure.'}{b.from === 'Truefill' ? " A report of Truefill is not compared with a venue's prices. If its test ran on another venue, the figure says what the orders would have paid on OKX." : b.step === null ? " A list with seconds in its times is not compared with a venue's prices. If its test ran on another venue, the figure says what the orders would have paid on OKX." : ''}
        </div>
      </Card>
    </div>
  );
}

export const Bring: Screen = ({ params, query }) => {
  const o = useRpc<Brought>('bring.view', { id: params.id }, [params.id]);
  const [b, setB] = useState<Brought | null>(null), [err, setErr] = useState<string | null>(null), [job, setJob] = useState<Job<Done, Prog> | null>(null);
  useEffect(() => { if (o.data) setB(o.data); }, [o.data]);
  // a check goes on when the screen is left: coming back finds it at work
  const watch = useCallback(async (id: string) => {
    const j = await follow<Done, Prog>(id, setJob, 400);
    if (j.state === 'failed') setErr(j.error?.message ?? 'That did not work.');
    else if (j.result?.failed) {
      const { failed, bad_days } = j.result, on = dfull(failed.day);
      setErr(`${bad_days.length > 1 ? `${count(bad_days.length)} days could not be read, the last ${on}` : `${on} could not be read`}: ${failed.message}`);
    }
    setJob(null); o.reload();
  }, [o.reload]);
  const at = b?.job ?? null;
  useEffect(() => { if (at) void watch(at).catch(() => setJob(null)); }, [at, watch]);
  if (o.error && !b) return <Note title="That list is not here" tone="dn" action={<B2 to="bring">Bring a file</B2>}>{o.error.message}</Note>;
  if (!b) return <main style={{ flex: 1 }} />;
  const set = (a: Record<string, unknown>) => { setErr(null); void rpc<Brought>('bring.set', { id: b.id, ...a }).then(setB, (e: RpcError) => setErr(e.message)); };
  const start = async (a: Record<string, unknown>) => {
    setErr(null);
    try { const r = await rpc<{ job: string }>('bring.start', { id: b.id, ...a }); setB({ ...b, job: r.job }); if (query.get('more')) go(`bring/${b.id}`, true); } catch (e) { setErr((e as RpcError).message); }
  };
  const running = !!b.job, exact = running && job?.about?.exact === true;
  const shown = b.result && !query.get('more') && (!running || exact);
  const many = b.markets.length > 1 && !running;
  return (
    <main className="scroll" style={{ flex: 1, padding: '24px max(24px, calc(50vw - 660px))', display: 'flex', flexDirection: 'column', gap: 14 }}>
      <Head id={b.id} more={!!shown && !running} right={shown && b.okx && b.result ? <>{tidy(b.okx).replace(/-USDT$/, '')} on OKX{b.result.from !== null && b.result.to !== null ? `, ${stretch(b.result.from, b.result.to)}` : ''}</> : [b.from, b.name].filter(Boolean).join(', ')} />
      {many ? (
        <label style={{ flex: 'none', fontSize: 14, color: 'var(--mid)' }}>This file holds {count(b.markets.length)} markets. One at a time: <select value={b.market} aria-label="The market of the file" onChange={(e) => set({ market: +e.target.value })} style={{ height: 32, borderRadius: 8, border: '1px solid var(--ln)', background: 'var(--rai)', color: 'var(--ink)', padding: '0 8px', fontWeight: 600 }}>{b.markets.map((m, i) => <option key={i} value={i}>{m.symbol ?? 'No name'}, {trades(m.trades)}</option>)}</select>{b.result ? ' Another one drops what was checked here.' : ''}</label>
      ) : null}
      {err ? <Warn>{err}</Warn> : null}
      {b.unfit ? <Warn>{b.unfit}</Warn> : null}
      {exact ? <Working j={job} onStop={() => void rpc('job.cancel', { id: b.job })} /> : null}
      {shown && b.result ? <Shown b={b} r={b.result} busy={running} onExact={(i) => void start({ exact: [i] })} />
        : running ? <><Facts b={b} onSet={() => setErr('These trades are being checked. Stop that first.')} /><Working j={job} onStop={() => void rpc('job.cancel', { id: b.job })} /></>
        : <Choose b={b} onStart={(a) => void start(a)} onSet={set} onView={setB} />}
    </main>
  );
};
export default Bring;
