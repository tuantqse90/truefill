// The Chart screen: Market Watch and the Navigator on the left, the chart with its indicators and the picked bot's
// trades in the middle, the trades as a table under it.
// It is also the pattern every screen follows: ask the host with useRpc, draw what it answers, compute nothing here.
import { useEffect, useMemo, useRef, useState } from 'react';
import { GRID, R, useApp } from '../../app';
import { Bars, fixPlots, Item, nums } from '../../chart/draw';
import { StackChart, View } from '../../chart/StackChart';
import { barAt, drawTrades, Trade } from '../../chart/trades';
import { dfull, pct, toneMove, price, short, tfName } from '../../fmt';
import { go, Params } from '../../router';
import { Market, rpc, useEvents, useRpc } from '../../rpc';
import { Btn, Coin, Grow, Icon, Note, Panel, Seg, tidy } from '../../ui';
import { Depth } from './Depth';
import { Navigator } from './Navigator';
import { noRegion, trouble } from '../data/kit';
import { IndicatorsPanel } from '../ind/Panel';
import { START, useFigures } from '../ind/shared';
import { closeTab, openMarket, tabsOf } from './open';
import { lastOf, Now, WIDE } from './now';
import { BotRun, Terminal } from './Terminal';
import { HERE } from '../../ui/os';

type Row = { venue: string; symbol: string; name: string; price: number | null; change_24h: number | null; volume_24h: number | null; funding: number | null; open_interest: number | null; price_decimals: number | null; size_decimals: number | null; held: string[] };
type List = { venue: string; markets: Row[]; why: string | null };
type BarsAnswer = { n: number; total: number; step: number; t: number[]; o: number[]; h: number[]; l: number[]; c: number[]; v: number[] };
type IndAnswer = { id: string; label: string; own: boolean; range: [number, number] | null; levels: number[]; unit: string; plots: any[]; value: (number | null)[]; error?: { message: string } };
type Spec = { id: string; p?: Record<string, number | string>; hide?: boolean };
type TestAnswer = { bot?: { file: string; name: string }; all?: { net: number; trades: Trade[]; note?: string | null }; span?: { unseen: number }; error?: { type: string; message: string; line: number | null } };

const TFS = ['1m', '5m', '15m', '1h', '4h', '1d'];
/** When each market's candles were last asked to catch up, so a venue that does not answer is not asked in a loop. */
const caughtUp = new Map<string, number>();
/** The indicators panel stays open across a visit to an indicator's sheet and back. */
let panelOpen = false;

/** The big price: the one the live book beside it gives (now.ts), so the two never say different things; without a book, the
 *  venue's list. It alone is drawn again when the book moves. The day's change is the list's, so it is not put beside a price
 *  far from the list's own. */
function Big({ listed, change, book }: { listed: number; change: number | null; book: { current: (x: Now | null) => void } }) {
  const [now, setNow] = useState<Now | null>(null), x = now ? now.price ?? NaN : listed;
  useEffect(() => { book.current = (n) => setNow((o) => (o && n && o.price === n.price && o.why === n.why ? o : n)); return () => { book.current = () => {}; }; }, [book]);
  if (now && now.price === null) return <div style={{ maxWidth: 300, color: 'var(--mid)', fontSize: 14, lineHeight: 1.4 }}>{now.why}</div>;
  return (
    <>
      <div style={{ fontSize: 60, lineHeight: 0.98, fontWeight: 650, letterSpacing: '-.04em' }}>{x === x ? price(x) : ''}</div>
      {change !== null && !(Math.abs(listed / x - 1) > WIDE) ? <span style={{ height: 28, display: 'flex', alignItems: 'center', padding: '0 10px', borderRadius: 7, background: toneMove(change), color: 'var(--inkon)', fontWeight: 650, fontSize: 14 }}>{pct(change)}</span> : null}
    </>
  );
}

export default function Main({ query }: { params: Params; query: URLSearchParams }) {
  const { state, set, venues, open } = useApp();
  const m: Market = state.settings.market, chart = state.settings.chart as any;
  // a line of the bell names its market: open it here, then drop the names from the address
  const qv = query.get('venue'), qs = query.get('symbol'), qt = query.get('tf');
  useEffect(() => {
    if (!qv || !qs) return;
    const there = () => go('chart', true), tf = qt && TFS.includes(qt) ? qt : m.tf;
    if (qv === m.venue && qs === m.symbol && tf === m.tf) there();
    else void set(openMarket(chart, m, { venue: qv, symbol: qs, tf }, 'tab')).then(there, there);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [qv, qs, qt]);
  // the three starters show until the person changes the list once (`chosen`); after that an empty list is empty
  const full: Spec[] = chart.chosen || chart.indicators.length ? chart.indicators : START;
  const vis = full.map((s, k) => ({ s, k })).filter((x) => !x.s.hide), specs: Spec[] = vis.map((x) => x.s);
  const [panel, setPanelState] = useState(panelOpen), setPanel = (v: boolean) => { panelOpen = v; setPanelState(v); };
  const bot: string | null = chart.bot || null;
  const [venue, setVenue] = useState(m.venue), [jump, setJump] = useState<{ view?: View; key: number }>({ key: 0 });
  const asked = useRpc<List>('market.list', { venue, max_age: 15 }, [venue]);
  // until the venue just picked has answered, the list on hand is still the other one's
  const list = { ...asked, data: asked.data?.venue === venue ? asked.data : null };
  const mine = useRpc<List>(venue === m.venue ? null : 'market.list', { venue: m.venue, max_age: 15 }, [m.venue, venue]);
  const bars = useRpc<BarsAnswer>('market.bars', { market: m }, [m.venue, m.symbol, m.tf]);
  const inds = useRpc<IndAnswer[]>(bars.data ? 'ind.many' : null, { market: m, list: specs }, [m.venue, m.symbol, m.tf, JSON.stringify(specs), bars.data?.total]);
  const test = useRpc<TestAnswer>(bot && bars.data ? 'test.run' : null, { file: bot, market: m }, [bot, m.venue, m.symbol, m.tf, bars.data?.total]);
  // prices move: ask the venue's list again every 15 seconds while the screen is open
  useEffect(() => { const t = setInterval(() => { list.reload(); mine.reload(); }, 15_000); return () => clearInterval(t); }, [list.reload, mine.reload]);
  useEffect(() => { setVenue(m.venue); }, [m.venue]);
  // candles on disk fall behind while the app is closed: bring this market up to date when its chart opens, and
  // again while it stays open (at most once every two bars, never more often than once a minute)
  useEffect(() => {
    const key = `${m.venue}/${m.symbol}/${m.tf}`;
    const ask = () => {
      const b = bars.data, now = Date.now();
      if (!b || !b.n || document.hidden || now - b.t[b.n - 1] < 2 * b.step || now - (caughtUp.get(key) || 0) < Math.max(60_000, b.step)) return;
      caughtUp.set(key, now);
      rpc('market.update', { market: m }).catch(() => {});
    };
    ask();
    const id = setInterval(ask, 30_000);
    return () => clearInterval(id);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [bars.data, m.venue, m.symbol, m.tf]);
  useEvents((e) => { const k = e.kind === 'data' ? e.body?.market : null; if (k && k.venue === m.venue && k.symbol === m.symbol && k.tf === m.tf && e.body.state !== 'removed' && e.body.state !== 'figures') bars.reload(); });
  useFigures(m, inds.reload);

  const d: Bars | null = useMemo(() => (bars.data ? { n: bars.data.n, t: bars.data.t, o: nums(bars.data.o), h: nums(bars.data.h), l: nums(bars.data.l), c: nums(bars.data.c), v: nums(bars.data.v) } : null), [bars.data]);
  const items: (Item & IndAnswer)[] = useMemo(() => (inds.data || []).filter((x) => !x.error).map((x) => ({ ...x, own: x.own, rg: x.range, lv: x.levels, e: fixPlots(x.plots) })), [inds.data]);
  const trades = useMemo(() => (test.data?.all?.trades || []), [test.data]);
  const run: BotRun = { loading: test.loading, file: bot, name: test.data?.bot?.name || (bot ? bot.replace(/\.py$/, '') : null), trades, error: test.data?.error || (test.error ? { type: 'Error', message: test.error.message, line: null } : null), net: test.data?.all?.net ?? null, unseen: test.data?.span?.unseen, note: test.data?.all?.note };
  const legend = useRef<HTMLDivElement>(null);
  const row = (venue === m.venue ? list.data : mine.data)?.markets.find((r) => r.symbol === m.symbol);
  // the last stored close stands in only when the venue's list has answered, or can not: it may be hours old
  const listed = venue === m.venue ? list : mine, away = venues.find((x) => x.id === m.venue)?.state === 'offline';
  const last = row?.price ?? (d && d.n && (listed.data || listed.error || away) ? d.c[d.n - 1] : NaN);
  const now = useRef<(x: Now | null) => void>(() => {});
  const tfs = venues.find((x) => x.id === m.venue)?.timeframes || TFS, tabs = tabsOf(chart, m);
  const pick = (symbol: string) => { const t = venues.find((x) => x.id === venue)?.timeframes || TFS; void set(openMarket(chart, m, { venue, symbol, tf: t.includes(m.tf) ? m.tf : '1h' }, 'replace')); };

  const watch = (
    <Panel title="Market Watch" style={R} right={<button type="button" aria-label="Find a market" onClick={() => open('search')} style={{ border: 0, background: 'transparent', color: 'var(--low)', padding: 0, display: 'grid' }}><Icon n="search" s={14} /></button>}>
      <div style={{ padding: '7px 8px 3px' }}><Seg list={venues.map((v) => [v.id, v.name] as [string, string])} value={venue} onChange={setVenue} h={28} fill label="Venue" /></div>
      <div className="scroll" style={{ flex: 1 }}>
        {list.error && !list.data ? <Note title={trouble(venues.find((x) => x.id === venue)?.name || 'The venue', list.error)}>{noRegion(list.error) ? 'Pick another venue.' : list.error.message}</Note> : !list.data ? <div style={{ padding: '12px 12px', fontSize: 12.5, color: 'var(--low)' }}>Asking {venues.find((x) => x.id === venue)?.name || 'the venue'}</div> : (list.data?.markets || []).slice().sort((a, b) => (b.volume_24h || 0) - (a.volume_24h || 0)).slice(0, 80).map((r) => (
          <button key={r.symbol} type="button" className="row-hover" onClick={() => pick(r.symbol)} style={{ width: '100%', display: 'grid', gridTemplateColumns: '18px minmax(0,1fr) auto 58px', gap: 7, alignItems: 'center', height: 25, padding: '0 10px', border: 0, background: r.symbol === m.symbol && venue === m.venue ? 'var(--sel)' : 'transparent', color: 'var(--ink)', fontSize: 12, textAlign: 'left' }}>
            <Coin s={r.symbol} z={14} />
            <span title={r.symbol} style={{ fontWeight: 600, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{tidy(r.symbol)}</span>
            <span>{r.price === null ? '' : price(r.price)}</span>
            <span style={{ textAlign: 'right', color: toneMove(r.change_24h || 0) }}>{r.change_24h === null ? '' : pct(r.change_24h)}</span>
          </button>
        ))}
      </div>
    </Panel>
  );

  const stat = (l: string, v: string) => <div><div style={{ color: 'var(--low)', fontSize: 12 }}>{l}</div><div style={{ fontWeight: 600, fontSize: 14, marginTop: 3 }}>{v}</div></div>;
  const tab = (t: Market) => {
    const on = t.venue === m.venue && t.symbol === m.symbol;
    return (
      <span key={t.venue + t.symbol} style={{ display: 'flex', alignItems: 'center', height: 36, borderRight: '1px solid var(--ln)', background: on ? 'var(--rai)' : 'transparent' }}>
        <button type="button" aria-pressed={on} onClick={() => void set(openMarket(chart, m, t, 'tab'))} style={{ display: 'flex', alignItems: 'center', gap: 7, height: 36, padding: tabs.length > 1 ? '0 4px 0 14px' : '0 14px', border: 0, background: 'transparent', color: on ? 'var(--ink)' : 'var(--mid)', font: `${on ? 600 : 500} 12.5px/1 var(--font)` }}><Coin s={t.symbol} z={16} />{tidy(t.symbol)}</button>
        {tabs.length > 1 ? <button type="button" aria-label={`Close ${t.symbol}`} onClick={() => void set(closeTab(chart, m, t))} style={{ width: 22, height: 22, marginRight: 5, display: 'grid', placeItems: 'center', border: 0, borderRadius: 5, background: 'transparent', color: 'var(--low)', padding: 0 }}><Icon n="x" s={11} /></button> : null}
      </span>
    );
  };

  return (
    <main style={{ ...GRID, gridTemplateColumns: `264px minmax(0,1fr) ${panel ? 372 : 196}px`, gridTemplateRows: 'minmax(0,1fr) 204px' }}>
      <div style={{ gridColumn: 1, gridRow: '1 / span 2', display: 'grid', gridTemplateRows: 'minmax(0,1fr) 286px', gap: 8, minHeight: 0 }}>
        {watch}
        <Navigator labels={(inds.data || []).map((x, i) => ({ id: x.id, label: x.label, at: vis[i]?.k ?? i }))} onIndicators={() => setPanel(!panel)} />
      </div>
      <section style={{ ...R, gridColumn: 2, gridRow: 1, background: 'var(--pan)', display: 'flex', flexDirection: 'column', minWidth: 0, minHeight: 0, overflow: 'hidden' }}>
        <header style={{ height: 36, flex: 'none', display: 'flex', alignItems: 'center', borderBottom: '1px solid var(--ln)' }}>
          {tabs.map(tab)}
          <button type="button" aria-label="New chart" title="Open another market" onClick={() => open('search')} style={{ width: 30, height: 30, margin: '0 6px', display: 'grid', placeItems: 'center', border: 0, borderRadius: 6, background: 'transparent', color: 'var(--mid)', padding: 0 }}><Icon n="plus" s={15} /></button>
          <Grow />
          <span style={{ padding: '0 14px', color: 'var(--low)', fontSize: 12 }}>{venues.find((v) => v.id === m.venue)?.name}</span>
        </header>
        <div style={{ height: 44, flex: 'none', display: 'flex', alignItems: 'center', gap: 8, padding: '0 10px', borderBottom: '1px solid var(--ln)' }}>
          <Seg list={tfs.map((t) => [t, tfName(t)] as [string, string])} value={m.tf} onChange={(tf) => void set(openMarket(chart, m, { ...m, tf }, 'replace'))} label="Timeframe" />
          <button type="button" aria-pressed={panel} onClick={() => setPanel(!panel)} style={{ display: 'inline-flex', alignItems: 'center', gap: 6, height: 30, padding: '0 11px', border: 0, borderRadius: 6, background: panel ? 'var(--rai)' : 'transparent', color: panel ? 'var(--ink)' : 'var(--mid)', font: '500 12px var(--font)' }}><Icon n="ind" s={14} />Indicators</button>
          <Grow />
          <Btn kind="main" icon="flask" href="#/bots/new" style={{ height: 30 }}>Test a bot here</Btn>
        </div>
        <div style={{ height: 84, flex: 'none', display: 'flex', alignItems: 'center', gap: 16, padding: '0 18px', borderBottom: '1px solid var(--ln)' }}>
          <Big key={m.venue + '/' + m.symbol} listed={last} change={row?.change_24h ?? null} book={now} />
          <Grow />
          {row ? (
            <div style={{ display: 'flex', gap: 26 }}>
              {row.volume_24h ? stat('Volume, 24h', '$' + short(row.volume_24h)) : null}
              {row.open_interest ? stat('Open interest', '$' + short(row.open_interest)) : null}
              {row.funding === null ? null : stat('Funding, 1h', row.funding.toFixed(4) + '%')}
            </div>
          ) : null}
        </div>
        {bars.error?.code === 'not_found' && m.venue === 'file' ? (
          <Note title={`${m.symbol} has no ${tfName(m.tf)} candles`}>This market came from a file. A shorter timeframe can not be made from a longer one: import a file with {tfName(m.tf)} candles on Data.</Note>
        ) : bars.error ? (
          <Note title={bars.error.code === 'not_found' ? `${m.symbol} ${tfName(m.tf)} is not on ${HERE} yet` : 'The chart could not be read'} action={<Btn kind="main" href={`#/data/add?${new URLSearchParams({ venue: m.venue, symbol: m.symbol, tf: m.tf })}`}>Get the data</Btn>}>{bars.error.code === 'not_found' ? 'Download its candles once and it opens at once from then on.' : bars.error.message}</Note>
        ) : d ? (
          <StackChart bars={d} items={items} start={jump.view || { n: Math.min(250, Math.max(30, d.n)), to: d.n + 9 }} resetKey={m.venue + m.symbol + m.tf + jump.key}
            over={(g, out, v) => { if (trades.length && out[0]) drawTrades(g, out[0], [0, out[0].y, out.W, out[0].h], d, trades, [v.to - v.n, v.to]); }}
            words={() => (legend.current ? legend.current.offsetTop + legend.current.offsetHeight + 6 : 0)}
            onPaint={(_, i) => {
              const el = legend.current;
              if (!el) return;
              const spans = el.querySelectorAll<HTMLElement>('[data-v]');
              items.forEach((q, k) => { const v = q.value[i]; if (spans[k]) spans[k].textContent = v === null || v === undefined ? '' : short(v, q.unit); });
              const o = el.querySelector<HTMLElement>('[data-ohlc]');
              if (o) o.textContent = `${Date.now() - d.t[i] > 36 * 36e5 ? dfull(d.t[i]) + '  ' : ''}O ${price(d.o[i])}  H ${price(d.h[i])}  L ${price(d.l[i])}  C ${price(d.c[i])}`;
            }}>
            <div ref={legend} style={{ position: 'absolute', left: 16, top: 12, pointerEvents: 'none', display: 'flex', flexWrap: 'wrap', gap: '3px 14px', fontSize: 12, whiteSpace: 'nowrap', maxWidth: 'calc(100% - 96px)', overflow: 'hidden' }}>
              {items.map((q, k) => <span key={k} style={{ color: k === 0 ? 'var(--tr)' : 'var(--mid)', fontWeight: k === 0 ? 600 : 500 }}>{q.label} <span data-v="" style={{ color: 'var(--ink)' }} /></span>)}
              <span data-ohlc="" style={{ color: 'var(--ink)', whiteSpace: 'pre' }} />
            </div>
          </StackChart>
        ) : <div style={{ flex: 1, background: 'var(--well)' }} />}
      </section>
      {panel
        ? <div style={{ gridColumn: 3, gridRow: '1 / span 2', minWidth: 0, minHeight: 0, display: 'flex' }}><IndicatorsPanel onClose={() => setPanel(false)} /></div>
        : <Depth m={m} pd={row?.price_decimals ?? null} sd={row?.size_decimals ?? 2} last={lastOf(m.venue, row?.price)} onNow={(x) => now.current(x)} />}
      <Terminal narrow={panel} run={run} symbol={m.symbol} onPick={(t) => { if (d) setJump((j) => ({ view: { n: 160, to: barAt(d.t, t.t_out) + 60 }, key: j.key + 1 })); }} />
    </main>
  );
}
