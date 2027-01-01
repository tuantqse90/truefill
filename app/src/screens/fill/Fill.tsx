// True fill: the bot's trades from the candle test, priced again on the order book recorded while they happened.
// The left column is the answer (how much of the profit is kept, where the rest went, trade by trade); the right
// is the recorded book itself, where one order can be tried at any moment. The host does all of it
// (`fill.state`, `fill.start`, `live.record`); this screen asks and draws.
import { ReactNode, useCallback, useEffect, useState } from 'react';
import { GRID, R, useApp } from '../../app';
import { BotBar, botPath, Market, useBot, VENUE } from '../../bot';
import { and, bytes, dday, dtime, money, recording, span, tfName } from '../../fmt';
import { Screen } from '../../router';
import { rpc, useEvents, useJob } from '../../rpc';
import { B2, baseOf, Card, Grow, Named, Note, Panel, Seg } from '../../ui';
import { Book } from './Book';
import { OldNote, UnreadNote, unreadSaid } from './Old';
import { Past } from './Past';
import { Check, Day, FillState, HOLDS, Prog, Skip, Win } from './types';

const INK = '#060708';
const tone = (x: number) => (x >= 0 ? 'var(--up)' : 'var(--dn)');
/** The price limits offered, in bps, and how one is written. */
const LIMITS = [0, 100, 200, 500];
const limitText = (b: number) => (b ? `${b / 100}%` : 'Off');

/** The yellow answer: the share of the candle profit that is left at true fill. Grey when an older Truefill made it:
 * it is not today's figure (#879). */
function Kept({ c, old }: { c: Check; old?: boolean }) {
  const k = c.kept, fg = old ? 'var(--mid)' : INK, far = c.far;
  return (
    <div style={{ ...R, background: old ? 'var(--rai)' : 'var(--yel)', color: fg, padding: '14px 16px 16px', flex: 'none' }}>
      <div style={{ fontSize: 14, fontWeight: 600 }}>{k === null ? 'True fill, against candles' : 'Profit kept at true fill'}{c.limit_bps ? `, ${limitText(c.limit_bps)} limit` : ''}</div>
      <div style={{ fontSize: k === null ? 64 : 'clamp(80px, calc(100vh - 690px), 128px)', lineHeight: 0.95, fontWeight: 700, letterSpacing: '-.07em', margin: k === null ? '10px 0 12px -3px' : '4px 0 8px -6px', whiteSpace: 'nowrap' }}>{k === null ? money(c.true_net - c.candles, 0) : Math.round(k * 100) + '%'}</div>
      {k === null ? null : <div style={{ height: 12, borderRadius: 4, background: old ? 'var(--grid)' : INK + '2E', overflow: 'hidden' }}><div style={{ height: 12, width: `${Math.max(0, Math.min(1, k)) * 100}%`, background: fg }} /></div>}
      <div style={{ display: 'flex', justifyContent: 'space-between', fontSize: 13, fontWeight: 600, marginTop: 8 }}><span>{money(c.true_net, 0)} true fill</span><span>{money(c.candles, 0)} on candles</span></div>
      {c.unseen ? <div style={{ fontSize: 12.5, lineHeight: 1.4, marginTop: 6 }}>{c.unseen >= c.covered ? (c.covered === 1 ? 'This trade is from the unseen days.' : 'These trades are from the unseen days.') : `${c.unseen.toLocaleString('en-US')} of the ${c.covered.toLocaleString('en-US')} trades ${c.unseen === 1 ? 'is' : 'are'} from the unseen days.`}</div> : null}
      {c.limit_bps && c.skipped ? <div style={{ fontSize: 12.5, lineHeight: 1.4, marginTop: 6 }}><b>{c.covered.toLocaleString('en-US')} of {c.inside.toLocaleString('en-US')} trades priced.</b> The others are in neither figure.</div> : null}
      {far ? <div style={{ fontSize: 12.5, lineHeight: 1.4, marginTop: 8, paddingTop: 8, borderTop: `1px solid ${old ? 'var(--grid)' : INK + '2E'}` }}>{far.n === 1 ? '1 trade' : `${far.n.toLocaleString('en-US')} trades`} filled {far.share * 100}% or more off the test's price. <b style={{ whiteSpace: 'nowrap' }}>Without {far.n === 1 ? 'it' : 'them'}: {k !== null && far.kept !== null ? `${Math.round(far.kept * 100)}%` : money(far.true_net - far.candles, 0)}</b></div> : null}
    </div>
  );
}

function Where({ c }: { c: Check }) {
  const list: [string, number][] = [['Stops slip', c.stop], ['Spread, depth', c.book], ['Delay', c.delay]], most = Math.max(...list.map((x) => Math.abs(x[1])), 1e-9);
  return (
    <Panel title="Where it went" style={{ ...R, flex: 'none' }}>
      <div style={{ padding: '8px 16px' }}>
        {list.map(([l, v]) => (
          <div key={l} style={{ display: 'grid', gridTemplateColumns: '112px minmax(0,1fr) 62px', gap: 10, alignItems: 'center', height: 29, fontSize: 12.5 }}>
            <span style={{ color: 'var(--mid)' }}>{l}</span>
            <span style={{ height: 13 }}><span style={{ display: 'block', height: 13, width: `${Math.max(2, (Math.abs(v) / most) * 100)}%`, background: v < 0 ? 'var(--dn)' : 'var(--up)', borderRadius: 3 }} /></span>
            <span style={{ textAlign: 'right', fontWeight: 600 }}>{money(v, 0)}</span>
          </div>
        ))}
      </div>
    </Panel>
  );
}

/** Each reason trades have no price, how many have it, and what the test booked on them when the order just did not fill. */
function Whys({ c }: { c: Check }) {
  const by = new Map<string, Skip[]>();
  for (const s of c.skips) by.set(s.message, [...(by.get(s.message) ?? []), s]);
  return <>{[...by].map(([message, l]) => {
    const net = ['untouched', 'unfilled', 'part', 'limit', 'held'].includes(l[0].why) ? l.reduce((a, s) => a + (s.net ?? 0), 0) : null;
    return <div key={message} title={['thin', 'turn'].includes(l[0].why) ? HOLDS[c.market.venue] : undefined}>{l.length.toLocaleString('en-US')} not priced. {message}{net === null ? '' : ` The test booked ${money(net, 0)} on ${l.length === 1 ? 'it' : 'them'}.`}</div>;
  })}</>;
}

/** The candles could not be brought up to now before a check: where they ended. */
function Behind({ c }: { c: Check }) {
  return c.behind ? <div title={c.behind.why} style={{ color: 'var(--tr)' }}>Its candles ended {dtime(c.behind.to)} UTC: newer ones could not be downloaded. Trades after that are not in this check.</div> : null;
}

/** What a check that priced no trade, or whose bot stopped, has to say. */
function saidOf(c: Check, name: string, past: boolean): [string, ReactNode] {
  if (c.error) return ['The bot stopped with an error', c.error.message];
  if (c.unread?.length) return ['A recording could not be read', unreadSaid(c.unread)];
  if (c.inside) return ['No trade could be priced', <>{c.inside === 1 ? '1 trade was inside the recording.' : `${c.inside.toLocaleString('en-US')} trades were inside the recording.`}<Whys c={c} /><Behind c={c} /></>];
  return ['No trade inside the recording yet', <>The test made {c.trades.toLocaleString('en-US')} {c.trades === 1 ? 'trade' : 'trades'} on {tfName(c.market.tf)} candles, and none opened and closed while {name}'s book was being recorded. {past ? 'Get more past days' : 'Keep recording'}{c.market.tf === '1m' ? '' : ', or test the bot on M1 for trades sooner'}.<Behind c={c} /></>];
}

function Trades({ c, newer, onPick }: { c: Check; newer: FillState['newer']; onPick: (t: number) => void }) {
  const out = c.trades - c.inside;
  return (
    <Panel title={c.skipped ? `${c.covered.toLocaleString('en-US')} of ${(c.covered + c.skipped).toLocaleString('en-US')} trades` : `${c.covered.toLocaleString('en-US')} ${c.covered === 1 ? 'trade' : 'trades'}`} style={{ ...R, flex: '1 0 150px', minHeight: 150 }} bodyStyle={{ overflow: 'auto' }}
      right={<span style={{ display: 'grid', gridTemplateColumns: '72px 72px', textAlign: 'right', color: 'var(--low)', marginRight: 4, fontSize: 12 }}><span>Candles</span><span>True fill</span></span>}>
      {c.rows.slice().reverse().map((r) => (
        <button key={r.i} type="button" className="row-hover" onClick={() => onPick(r.t_entry)} title="Show this trade on the book"
          style={{ display: 'grid', gridTemplateColumns: 'minmax(0,1fr) 72px 72px', height: 27, flex: 'none', alignItems: 'center', padding: '0 16px', fontSize: 12.5, border: 0, borderTop: '1px solid var(--grid)', background: 'transparent', color: 'var(--ink)', textAlign: 'right', width: '100%' }}>
          <span style={{ textAlign: 'left', whiteSpace: 'nowrap' }}>{dtime(r.t_in)}{r.far ? <span style={{ color: 'var(--tr)', marginLeft: 8 }} title="How far a fill was from the candle test's price">{Math.round(r.far * 100)}% off</span> : null}</span>
          <span style={{ color: 'var(--mid)' }}>{money(r.candles, 0)}</span>
          <span style={{ fontWeight: 650, color: tone(r.true_net) }}>{money(r.true_net, 0)}</span>
        </button>
      ))}
      {c.skipped || out || newer || c.behind ? (
        <div style={{ padding: '10px 16px', borderTop: '1px solid var(--grid)', fontSize: 12, color: 'var(--low)', lineHeight: 1.5 }}>
          {newer ? <div style={{ color: 'var(--tr)', marginBottom: out || c.skipped ? 6 : 0 }}>This check is older than the last test{newer.numbers ? ', which ran with other numbers' : `, which made ${newer.trades.toLocaleString('en-US')} ${newer.trades === 1 ? 'trade' : 'trades'}`}. Check again to price that one.</div> : null}
          <Behind c={c} />
          {out ? <div>{out.toLocaleString('en-US')} of the test's {c.trades.toLocaleString('en-US')} trades did not open and close inside the recording.</div> : null}
          <Whys c={c} />
        </div>
      ) : null}
    </Panel>
  );
}

/** While the check runs: how far it is, and a tile for every recorded day. */
function Running({ p, symbol, onStop }: { p: Prog | null; symbol: string; onStop: () => void }) {
  const done = p?.done ?? 0, total = p?.total ?? 0, days: Day[] = p?.days || [], read = days.filter((d) => d.done).length;
  const line = !p || p.phase === 'candles' ? 'Bringing the candles up to now' : p.phase === 'test' ? 'Running the candle test' : `Reading the ${symbol} order book${p.day ? ', ' + dday(p.day) : ''}`;
  const fig = (l: string, v: string, c?: string) => <div><div style={{ fontSize: 13, color: 'var(--mid)' }}>{l}</div><div style={{ fontSize: 34, fontWeight: 650, letterSpacing: '-.035em', lineHeight: 1.15, color: c || 'var(--ink)', whiteSpace: 'nowrap' }}>{v}</div></div>;
  return (
    <main style={{ ...GRID, gridTemplateRows: 'auto minmax(0,1fr)' }}>
      <Card style={{ flexDirection: 'row', alignItems: 'center', gap: 56, padding: '18px 24px 18px 28px' }}>
        <div style={{ fontSize: 150, lineHeight: 0.95, fontWeight: 700, letterSpacing: '-.07em', minWidth: 300 }}>{total ? Math.round((done / total) * 100) : 0}%</div>
        <div>
          <div style={{ display: 'flex', gap: 44 }}>
            {fig('Days', days.length ? `${read} of ${days.length}` : '0')}
            {fig('Trades', total ? `${done} of ${total}` : '0')}
            {fig('True fill so far', money(p?.true_net ?? 0, 0), tone(p?.true_net ?? 0))}
          </div>
          <div style={{ fontSize: 14, color: 'var(--mid)', marginTop: 12 }}>{line}</div>
        </div>
        <Grow />
        <B2 h={44} onClick={onStop}>Stop</B2>
      </Card>
      <div style={{ display: 'grid', gridTemplateColumns: 'repeat(9, minmax(0,1fr))', gridAutoRows: 'minmax(64px, 104px)', gap: 6, minHeight: 0, overflow: 'auto', alignContent: 'start' }}>
        {days.map((d) => {
          const has = d.net !== null, now = !d.done && p?.day === d.t;
          return (
            <div key={d.t} style={{ borderRadius: 8, padding: '10px 11px', display: 'flex', flexDirection: 'column', justifyContent: 'space-between', background: has ? tone(d.net as number) : d.done ? 'var(--rai)' : 'var(--pan)', color: has ? INK : d.done ? 'var(--ink)' : 'var(--low)', boxShadow: now ? 'inset 0 0 0 2px var(--yel)' : 'none', fontSize: 12.5, fontWeight: 600 }}>
              <span>{dday(d.t)}</span>
              {has ? <span style={{ fontSize: 20, fontWeight: 650, letterSpacing: '-.02em' }}>{money(d.net as number, 0)}</span> : null}
            </div>
          );
        })}
      </div>
    </main>
  );
}

/** A venue whose past order books can be loaded. `symbol`: the bot's coin there, null when it has no such market (or its list
 * did not come). `held`: that market's candles are on this computer, on the bot's timeframe. */
type Elsewhere = { id: string; name: string; symbol: string | null; held: boolean };
/** Where a bot can be checked now when its own venue gives no past days. null until the lists were read. */
function useElsewhere(market: Market | undefined, on: boolean): Elsewhere[] | null {
  const { venues } = useApp(), [list, setList] = useState<Elsewhere[] | null>(null);
  const ids = venues.filter((v) => v.past).map((v) => v.id).join(), mk = market ? `${market.venue}/${market.symbol}/${market.tf}` : '';
  useEffect(() => {
    setList(null);
    if (!on || !market) return;
    let mine = true;
    void Promise.all(venues.filter((v) => v.past).map(async (v): Promise<Elsewhere> => {
      const none = { id: v.id, name: v.name, symbol: null, held: false };
      try {
        const l = await rpc<{ markets: { symbol: string; held: string[] }[] }>('market.list', { venue: v.id, max_age: 86_400 });
        const m = l.markets.find((x) => baseOf(x.symbol) === baseOf(market.symbol));
        return m ? { ...none, symbol: m.symbol, held: m.held.includes(market.tf) } : none;
      } catch { return none; } // Add data asks again, and says why it did not come
    })).then((l) => { if (mine) setList(l); });
    return () => { mine = false; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [on, mk, ids]);
  return list;
}

const Fill: Screen = ({ params }) => {
  const file = params.file, bot = useBot(file);
  const [st, setSt] = useState<FillState | null>(null), [err, setErr] = useState<string | null>(null), [win, setWin] = useState<Win | null>(null), [said, setSaid] = useState<Check | null>(null), [busy, setBusy] = useState(false), [past, setPast] = useState(false), [pick, setPick] = useState<number | null>(null);
  const { job, start, stop, clear } = useJob<Check, Prog>();
  const market = bot.meta?.market, mk = market ? `${market.venue}/${market.symbol}/${market.tf}` : '';

  const load = useCallback(async (keepWin = false) => {
    if (!market) return;
    try { const s = await rpc<FillState>('fill.state', { file, market }); setSt(s); setErr(null); if (!keepWin) setWin(s.window); else setWin((w) => w || s.window); }
    catch (e) { setErr((e as Error).message); }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [file, mk]);
  useEffect(() => { setSt(null); setWin(null); setSaid(null); setPast(false); setPick(null); void load(); }, [load]);

  const rec = st?.recording || null, parts = rec?.parts || [], has = parts.length > 0;
  const others = useElsewhere(market, !!st && !st.past && !has), { venues } = useApp();
  // a recording that just started has nothing on disk for a few seconds: ask again until it has. One that stopped writing is tried again
  // by the host, and a line in the bell may be about it
  const at = recording(rec || {}), stuck = !!at.not;
  useEffect(() => { if (!rec?.on || (has && !stuck)) return; const id = window.setInterval(() => void load(has), has ? 15_000 : 2000); return () => window.clearInterval(id); }, [rec?.on, has, stuck, load]);
  useEvents((e) => { if (e.kind === 'notify' && rec?.on) void load(true); });

  const record = async (on: boolean) => { if (!market) return; setBusy(true); try { await rpc('live.record', { market, on }); await load(true); } catch (e) { setErr((e as Error).message); } finally { setBusy(false); } };
  // the price limit the next check gives every order: the one of the last check until another is picked
  const was = st?.last?.limit_bps || 0, limit = pick ?? was;
  const check = async () => {
    if (!market) return;
    setSaid(null);
    try { const j = await start('fill.start', { file, market, ...(limit ? { limit_bps: limit } : {}) }); if (j.state === 'done' && j.result) { setSaid(j.result); await load(true); void bot.reload(); } else if (j.state === 'failed') setErr((j as any).error?.message || 'The check failed'); }
    catch (e) { setErr((e as Error).message); }
    clear();
  };

  const running = job?.state === 'running';
  const done = st?.last || null, name = market ? baseOf(market.symbol) : '', venue = market ? VENUE[market.venue] || market.venue : '';
  const bar = <BotBar file={file} on="True fill" meta={bot.meta} onMarket={(m: Market) => void bot.setMarket(m)} next={done ? undefined : null} />;
  if (bot.error) return <>{bar}<Note title="This bot could not be read" tone="dn">{bot.error}</Note></>;
  if (err && !st) return <>{bar}<Note title="True fill could not be read" tone="dn">{err}</Note></>;
  if (!st || !market) return <>{bar}<div style={{ flex: 1 }} /></>;
  if (running) return <>{bar}<Running p={job.progress} symbol={name} onStop={stop} /></>;
  // days the venue itself publishes: a recording of the past, without waiting for one to be made
  const sheet = past ? <Past file={file} market={market} name={name} venue={venue} onClose={() => setPast(false)} onGot={() => void load()} /> : null;

  if (!has) {
    const same = (others || []).filter((x) => x.symbol), books = same.length ? same.map((x) => x.name) : venues.filter((v) => v.past).map((v) => v.name);
    const add = (x: Elsewhere) => `data/add?${new URLSearchParams({ venue: x.id, ...(x.symbol ? { symbol: x.symbol } : {}), tf: market.tf, bot: file })}`;
    return (
      <>{bar}
        <Note title={rec?.on ? <Named s={market.symbol} z={20} gap={8}>{stuck ? 'Not recording' : 'Recording'} {name} on {venue}</Named> : 'True fill needs the order book'} tone={stuck ? 'dn' : undefined}
          action={rec?.on ? <>{st.past ? <B2 kind="main" icon="down2" onClick={() => setPast(true)}>Get past days</B2> : null}<B2 onClick={() => void record(false)} disabled={busy}>Stop recording</B2></>
            : st.past ? <><B2 kind="main" icon="down2" onClick={() => setPast(true)}>Get past days</B2>{st.live ? <B2 icon="layers" onClick={() => void record(true)} disabled={busy}>Record {name}</B2> : null}</>
            : <>
              {same.map((x, i) => (x.held
                ? <B2 key={x.id} kind={i ? 'plain' : 'main'} icon="flask" onClick={() => void bot.setMarket({ venue: x.id, symbol: x.symbol!, tf: market.tf }).catch((e: Error) => setErr(e.message))}>Check it on {x.name}</B2>
                : <B2 key={x.id} kind={i ? 'plain' : 'main'} icon="down2" to={add(x)}>Get {name} from {x.name}</B2>))}
              {others && !same.length ? others.map((x, i) => <B2 key={x.id} kind={i ? 'plain' : 'main'} icon="db" to={add(x)}>Markets on {x.name}</B2>) : null}
              <B2 icon="layers" onClick={() => void record(true)} disabled={busy}>Record {name} on {venue}</B2>
            </>}>
          {rec?.on
            ? (stuck || rec.state === 'offline') && at.title || 'The book appears here in a few seconds.'
            : st.past
              ? `The test used candle prices: no spread, and a stop filled at its own price unless the candle opened past it. On ${name}'s order book the same trades are priced again: the spread, the depth, the delay, and stops that slip. ${st.past_from === 'chain' ? `${venue}'s book is on the chain: get the past days and check now.` : `${venue} publishes its book of the past days: get them and check now, or record ${name} from here on.`}`
              : `The test used candle prices: no spread, and a stop filled at its own price unless the candle opened past it. On a real order book the same trades are priced again: the spread, the depth, the delay, and stops that slip. ${venue} gives no past days. ${books.length ? `${and(books)} ${books.length === 1 ? 'does' : 'do'}: test this bot on ${same.length ? `${name}'s candles` : 'a market'} there and check it now, or record` : 'Record'} ${name} here from now on, while Truefill is open.`}
          {err ? <div style={{ color: 'var(--dn)', marginTop: 8 }}>{err}</div> : null}
        </Note>
        {sheet}
      </>
    );
  }

  // a day loaded over one's own recording holds the same hours twice: they count once
  let long = 0, end = parts[0].from;
  for (const p of [...parts].sort((a, b) => a.from - b.from)) { long += Math.max(0, p.to - Math.max(p.from, end)); end = Math.max(end, p.to); }
  const bounds: Win = { t0: parts[0].from, t1: end }, w = win || st.window || { t0: bounds.t0, t1: bounds.t1 };
  const [title, text] = said && (said.error || said.covered === 0) ? saidOf(said, name, st.past) : [null, null];
  return (
    <>{bar}
      <main style={{ ...GRID, gridTemplateColumns: '300px minmax(0,1fr)' }}>
        <div style={{ display: 'flex', flexDirection: 'column', gap: 8, minHeight: 0 }}>
          {done ? <div style={{ flex: 1, minHeight: 0, overflow: 'auto', display: 'flex', flexDirection: 'column', gap: 8, borderRadius: R.borderRadius }}>
            {title ? <Card style={{ padding: '12px 16px', gap: 6, flex: 'none', fontSize: 12.5, color: 'var(--mid)', lineHeight: 1.5 }}><div style={{ fontSize: 13.5, fontWeight: 650, color: 'var(--ink)' }}>{title}</div><div>{text}</div><div>Below is the check before it.</div></Card> : null}
            {st.old ? <OldNote old={st.old} venue={market.venue} /> : null}<UnreadNote files={done.unread} /><Kept c={done} old={!!st.old} /><Where c={done} /><Trades c={done} newer={st.newer} onPick={(t) => setWin({ t0: t - 50_000, t1: t + 50_000 })} /></div> : (
            <Card style={{ padding: 16, gap: 10, flex: 1 }}>
              <div style={{ fontSize: 15, fontWeight: 650 }}>{title || 'Check this bot at true fill'}</div>
              <div style={{ fontSize: 12.5, color: 'var(--mid)', lineHeight: 1.5 }}>
                {text || `Every trade of the candle test that opened and closed while ${name}'s book was recorded is priced again on that book, ${st.delay_ms} ms after the bot decided.`}
              </div>
              {st.hold_ms ? <div style={{ fontSize: 12, color: 'var(--low)', lineHeight: 1.5 }}>
                {market.venue === 'kuru' ? `On Kuru an order is a transaction, in a block about every ${st.hold_ms} ms. The delay counts it.`
                  : `On a Standard account ${venue} holds a taker order for ${st.hold_ms} ms before it reaches the book. The delay counts it. The fee is the one in Settings: ${+(st.fee * 100).toFixed(4)}% a side.`}
              </div> : null}
              <Grow />
              {said?.error ? <B2 to={botPath(file, 'code')}>Open the code</B2> : null}
            </Card>
          )}
          <Card style={{ padding: '12px 16px', gap: 8, flex: 'none' }}>
            <div style={{ display: 'flex', alignItems: 'center', gap: 8, fontSize: 12.5, fontWeight: 600 }}>
              <span aria-hidden="true" style={{ width: 7, height: 7, borderRadius: 4, background: at.dot ? 'var(--tr)' : 'var(--low)' }} />
              <span title={at.title}>{rec?.on && !stuck ? 'Recording' : 'Recorded'} {span(long)} of <Named s={market.symbol} gap={5}>{name}</Named></span>
              <Grow />
              <span style={{ color: 'var(--low)', fontWeight: 500 }}>{bytes(rec?.bytes || 0)}</span>
            </div>
            <div style={{ fontSize: 12, color: 'var(--low)' }}>{dtime(bounds.t0)} to {dtime(bounds.t1)} UTC</div>
            {stuck ? <div title={at.title} style={{ fontSize: 12, fontWeight: 600, color: 'var(--dn)' }}>Not recording {at.not}</div> : null}
            {err ? <div style={{ fontSize: 12, color: 'var(--dn)' }}>{err}</div> : null}
            <div title={market.venue === 'okx' ? 'OKX stops a market order at its price limit, 0.5 to 4% from the index, depending on the market. Truefill lets it go through the whole book, so on thin markets a large order can look far worse than on OKX.' : undefined}
              style={{ display: 'flex', alignItems: 'center', fontSize: 12.5, fontWeight: 600 }}>
              Price limit<Grow />
              <Seg label="Price limit" list={[...new Set([...LIMITS, limit])].sort((a, b) => a - b).map((b) => [String(b), limitText(b)] as [string, string])} value={String(limit)} onChange={(v) => setPick(Number(v))} />
            </div>
            {limit ? <div title="A take keeps its own price: the limit does not change it." style={{ fontSize: 12, color: 'var(--mid)', lineHeight: 1.45 }}>An order fills up to {limitText(limit)} past the last candle's close, a stop past its own level, or not at all. A close is tried again, up to {limitText(limit * 2)}, and nothing opens before it fills.</div> : null}
            <div style={{ display: 'flex', gap: 8, marginTop: 2 }}>
              <B2 kind={done && !st.newer && !st.old && limit === was ? 'plain' : 'main'} icon="layers" onClick={() => void check()} style={{ flex: 1 }}>{done ? (st.old ? 'Run it again' : 'Check again') : 'Check true fill'}</B2>
              {st.past || !st.live ? null : <B2 kind="ghost" onClick={() => void record(!rec?.on)} disabled={busy}>{rec?.on ? 'Stop' : 'Record'}</B2>}
            </div>
            {st.past ? (
              <div style={{ display: 'flex', gap: 8 }}>
                <B2 icon="down2" onClick={() => setPast(true)} style={{ flex: 1 }}>Past days</B2>
                {st.live ? <B2 kind="ghost" onClick={() => void record(!rec?.on)} disabled={busy}>{rec?.on ? 'Stop recording' : 'Record'}</B2> : null}
              </div>
            ) : null}
          </Card>
        </div>
        <Book key={mk} market={market} win={w} bounds={bounds} sizes={st.sizes} delay0={st.delay_ms} onWin={setWin} />
      </main>
      {sheet}
    </>
  );
};

export default Fill;
