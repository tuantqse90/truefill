// One paper bot: its bars with every fill on them and its value under them, the open position, how the paper run
// compares with what its test promised, its orders, its trades, its own log. Every figure is the host's (`paper.get`).
import { CSSProperties, useMemo, useState } from 'react';
import { GRID, R } from '../../app';
import { botPath } from '../../bot';
import { Bars, Item, nums, StackOut } from '../../chart/draw';
import { StackChart } from '../../chart/StackChart';
import { drawTrades, Trade } from '../../chart/trades';
import { dtime, fix, money, p2, pct, span, tfName, tone } from '../../fmt';
import { A, go } from '../../router';
import { rpc } from '../../rpc';
import { FONT, P } from '../../theme';
import { B2, baseOf, Card, Coin, Confirm, Icon, Named, Note, Panel } from '../../ui';
import Publish from './Publish';
import { BotRow, fillName, FillRow, HandOff, marketName, OfflineBar, Offline, px, stateName, TradeRow, usePaper } from './parts';
import { HERE } from '../../ui/os';

type Spread = { rank: number; lo: number; hi: number; bins: number[]; me: number; n: number; bars: number; days: number };
type Answer = {
  now: number; bot: BotRow; started: number[]; offline: Offline | null;
  versus: { paper: { net: number; days: number; bars: number; per_day: number | null }; test: { id: string; t: number; net: number; days: number; n: number; per_day: number | null } | null; spread: Spread | null;
    /** No test on this bot's deposit, leverage, fee and funding: what sets its last one apart, as a sentence. */
    differs: string | null };
  orders: FillRow[]; closed: TradeRow[]; log: [number, string][]; printed: string;
  bars: { from: number; n: number; step: number; t: number[]; o: number[]; h: number[]; l: number[]; c: number[]; eq: (number | null)[]; start: number; trades: Trade[] } | null; bars_error?: string;
};

const DAY = 864e5;
const cut: CSSProperties = { overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' };
const size = (q: number) => fix(q, q >= 100 ? 1 : q >= 1 ? 2 : 4);
const hhmm = (t: number) => { const d = new Date(t); return p2(d.getUTCHours()) + ':' + p2(d.getUTCMinutes()); };

/** The open position (or why there is none): the tile at the top of the right column. */
function Holding({ b }: { b: BotRow }) {
  const o = b.position, box: CSSProperties = { ...R, padding: '18px 20px', minWidth: 0 };
  if (o && b.state === 'running') {
    return (
      <div style={{ ...box, background: o.profit >= 0 ? 'var(--up)' : 'var(--dn)', color: 'var(--inkon)' }}>
        <Named s={b.market.symbol} z={18} gap={8} style={{ fontSize: 15, fontWeight: 600 }}>{o.side > 0 ? 'Long' : 'Short'} {size(o.q)} {baseOf(b.market.symbol)}</Named>
        <div style={{ fontSize: 60, lineHeight: 1.08, fontWeight: 650, letterSpacing: '-.05em', margin: '6px 0 8px', whiteSpace: 'nowrap' }}>{money(o.profit, 2)}</div>
        <div style={{ display: 'flex', justifyContent: 'space-between', fontSize: 13.5, fontWeight: 550, whiteSpace: 'nowrap' }}><span>Entry {px(o.entry)}</span><span>{o.fund ? 'Fee and funding' : 'Fee'} {money(-(o.fee + o.fund), 2)}</span><span title={o.live ? `The venue's price at ${dtime(o.price_t)} UTC` : 'The last close'}>Now {px(o.price)}</span></div>
        {b.closing || b.stopping ? <div style={{ fontSize: 13.5, marginTop: 8, lineHeight: 1.4 }}>It takes in the bars it missed, then {b.stopping ? 'stops' : 'closes this'}.</div> : null}
      </div>
    );
  }
  const line = b.stopping ? 'It takes in the bars it missed, then stops.' : b.closing ? 'It takes in the bars it missed, then closes what it holds.' : b.state === 'failed' ? (b.error?.line ? `Line ${b.error.line}: ` : '') + (b.error?.message || b.why) : b.state === 'waiting' ? b.why : b.state === 'stopped' ? b.why : b.paused ? 'Paused: it is shown no new bar.' + (o ? ' What it holds keeps its stop and take.' : '') : b.next_close ? `The bar that is forming closes at ${hhmm(b.next_close)} UTC` : '';
  return (
    <div style={{ ...box, background: 'var(--rai)', color: 'var(--ink)' }}>
      <div style={{ fontSize: 15, fontWeight: 600 }}>{b.state === 'running' ? 'No position' : stateName(b)}</div>
      {o ? <div style={{ fontSize: 32, lineHeight: 1.15, fontWeight: 650, letterSpacing: '-.04em', margin: '6px 0 4px', color: tone(o.profit), whiteSpace: 'nowrap' }}>{o.side > 0 ? 'Long' : 'Short'} {money(o.profit, 2)}</div> : null}
      {line ? <div style={{ fontSize: 13.5, color: b.state === 'failed' ? 'var(--dn)' : 'var(--mid)', marginTop: 6, lineHeight: 1.45 }} className="sel">{line}</div> : null}
    </div>
  );
}

/** A long position on Kuru or a position on Lighter, placed for real by the person: each row opens Chord in the browser with
 *  the order filled in. Nothing is sent from here. Chord's perps are Lighter's market on Robinhood Chain and take no stop or
 *  take: a perp has one row, and a line that says so. */
function Handing({ b, h }: { b: BotRow; h: HandOff }) {
  const [fail, setFail] = useState<string | null>(null), coin = baseOf(b.market.symbol), o = b.position;
  const open = (url: string) => { setFail(null); rpc('app.open', { url }).catch((e) => setFail(e?.message || 'The browser could not be opened.')); };
  const row = (label: string, sub: string, url: string, first: boolean) => (
    <button key={url} onClick={() => open(url)} style={{ display: 'flex', alignItems: 'center', gap: 10, width: '100%', padding: '11px 20px', border: 0, borderTop: first ? 0 : '1px solid var(--ln)', background: 'transparent', color: 'var(--ink)', font: 'inherit', textAlign: 'left', cursor: 'pointer' }}>
      <span style={{ flex: 1, minWidth: 0 }}>
        <span style={{ display: 'block', fontSize: 14, fontWeight: 600 }}>{label}</span>
        <span style={{ display: 'block', fontSize: 12.5, color: 'var(--mid)', ...cut }}>{sub}</span>
      </span>
      <Icon n="out" s={15} />
    </button>
  );
  return (
    <Card style={{ flex: 'none' }}>
      <div style={{ padding: '14px 20px 2px', fontSize: 14, fontWeight: 600 }}>Place it yourself in Chord</div>
      <div style={{ padding: '0 20px 8px', fontSize: 12.5, color: 'var(--mid)', lineHeight: 1.45 }}>Opens Chord with the order filled in. Nothing is placed until you place it there.</div>
      {h.kind === 'perp' ? (
        <>
          {row(`Open ${h.side} ${money(h.usd, 2, false)} of ${coin}`, `Now, ${money(h.margin, 2, false)} put in at ${h.lev}x`, h.open, true)}
          <div style={{ padding: '2px 20px 12px', fontSize: 12.5, color: 'var(--mid)', lineHeight: 1.45 }}>
            On Lighter's Robinhood Chain market, a book apart from this one.{o?.stop || o?.take ? ' Its stop and take are not carried over.' : ''}
          </div>
        </>
      ) : (
        <>
          {row(`Buy ${money(h.usd, 2, false)} of ${coin}`, 'Now, at the price Chord finds', h.open, true)}
          {h.stop && o?.stop ? row('Its stop', `Sell when ${coin} is below ${px(o.stop)}`, h.stop, false) : null}
          {h.take && o?.take ? row('Its take', `Sell when ${coin} is above ${px(o.take)}`, h.take, false) : null}
        </>
      )}
      {fail ? <div style={{ padding: '0 20px 12px', fontSize: 12.5, color: 'var(--dn)' }}>{fail}</div> : null}
    </Card>
  );
}

/** Paper against the test: what it made, where that stands among stretches of the same length in its test, a day of each. */
function Versus({ b, v }: { b: BotRow; v: Answer['versus'] }) {
  const s = v.spread, long = v.paper.bars ? span(v.paper.days * DAY) : '';
  const top = s ? Math.max(...s.bins) : 1;
  const day = (l: string, x: number | null, sub: string) => (
    <div style={{ minWidth: 0 }}>
      <div style={{ fontSize: 12.5, color: 'var(--low)', whiteSpace: 'nowrap' }}>{l}</div>
      <div style={{ fontSize: 22, fontWeight: 650, letterSpacing: '-.03em', color: x === null ? 'var(--low)' : tone(x), whiteSpace: 'nowrap' }}>{x === null ? 'Not yet' : money(x, 2)}</div>
      <div style={{ fontSize: 12, color: 'var(--low)', ...cut }}>{sub}</div>
    </div>
  );
  return (
    <Card style={{ flex: 'none' }}>
      <div style={{ padding: '16px 20px 0', fontSize: 14, fontWeight: 600 }}>{long ? `${long} on paper` : 'On paper'}</div>
      <div style={{ padding: '0 20px', fontSize: 60, lineHeight: 1.15, fontWeight: 650, letterSpacing: '-.05em', color: tone(b.net), whiteSpace: 'nowrap' }}>{money(b.net, 0)}</div>
      <div title={v.test ? 'A saved test with the same settings. If the code changed since, test it again to compare.' : undefined} style={{ padding: '6px 20px 12px', fontSize: 14, color: 'var(--mid)' }}>
        {s ? `Better than ${Math.round(s.rank * 100)}% of ${long.replace(/s$/, '')} stretches in its test` : v.test ? (v.paper.bars ? 'Its test is too short, or made too little, to place this run in' : 'Placed among the stretches of its test once a bar has closed') : v.differs ?? 'No saved test of this bot on this market to compare with'}
      </div>
      {s ? (
        <>
          <div role="img" aria-label={`How ${s.n} stretches of ${long} in its test ended, from ${pct(s.lo, 0)} to ${pct(s.hi, 0)}. This run is marked.`} style={{ display: 'flex', alignItems: 'flex-end', gap: 3, height: 84, padding: '0 20px' }}>
            {s.bins.map((n, j) => <span key={j} style={{ flex: 1, height: Math.max(2, n / top * 100).toFixed(0) + '%', borderRadius: '3px 3px 0 0', background: j === s.me ? 'var(--yel)' : s.lo + (j + 0.5) * (s.hi - s.lo) / s.bins.length > 0 ? 'var(--up)' : 'var(--dn)', opacity: j === s.me ? 1 : 0.55 }} />)}
          </div>
          <div style={{ display: 'flex', justifyContent: 'space-between', padding: '7px 20px 0', fontSize: 12, color: 'var(--low)' }}><span>{pct(s.lo, 0)}</span><span>{pct(s.hi, 0)}</span></div>
        </>
      ) : null}
      <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 16, padding: '12px 20px 16px', marginTop: s ? 10 : 0, borderTop: '1px solid var(--ln)' }}>
        {day('A day on paper', v.paper.per_day, !v.paper.bars ? 'No bar has closed' : v.paper.per_day === null ? 'Less than a day so far' : `${v.paper.bars.toLocaleString('en-US')} bars`)}
        {day('A day in its test', v.test ? v.test.per_day : null, v.test ? `${Math.round(v.test.days)} days, ${v.test.n.toLocaleString('en-US')} trades` : v.differs ? 'Tested with other settings' : 'Not tested here')}
      </div>
    </Card>
  );
}

export default function Bot({ params }: { params: Record<string, string> }) {
  const id = params.id;
  const { data, error, reload } = usePaper<Answer>('paper.get', { id, live: true });
  const [pub, setPub] = useState(false);
  const [tab, setTab] = useState(0), [ask, setAsk] = useState<'stop' | 'delete' | 'close' | null>(null), [busy, setBusy] = useState(''), [fail, setFail] = useState<string | null>(null);
  const bars = data?.bars || null;
  const d: Bars | null = useMemo(() => (bars && bars.n ? { n: bars.n, t: bars.t, o: nums(bars.o), h: nums(bars.h), l: nums(bars.l), c: nums(bars.c) } : null), [bars]);
  const cap = data?.bot.cap ?? 0;
  const items: Item[] = useMemo(() => (bars && bars.n ? [{ own: true, e: [{ k: 'a' as const, y: nums(bars.eq), col: 'ud', base: cap }] }] : []), [bars, cap]);

  if (!data) return error ? <Note title={error.code === 'not_found' ? 'That paper bot is gone' : 'The paper bot did not open'} tone="dn" action={<B2 to="paper" icon="back">Paper account</B2>}>{error.code === 'not_found' ? 'It was deleted.' : error.message}</Note> : null;
  const b = data.bot, o = b.position, alive = b.state === 'running' || b.state === 'waiting', quiet = data.offline;
  const act = async (key: string, cmd: string, then?: () => void) => {
    setBusy(key); setFail(null);
    try { await rpc(cmd, { id }); if (then) then(); else reload(); } catch (e: any) { setFail(e.message || String(e)); }
    setBusy('');
  };

  const bar = (
    <div style={{ height: 60, flex: 'none', display: 'flex', alignItems: 'center', gap: 12, padding: '0 10px 0 16px', margin: '8px 8px 0', ...R, background: 'var(--pan)', whiteSpace: 'nowrap', minWidth: 0 }}>
      <A to="paper" label="Paper account" style={{ color: 'var(--low)', display: 'grid', placeItems: 'center', width: 20, height: 28 }}><Icon n="back" s={17} /></A>
      <Coin s={b.market.symbol} z={30} />
      <span style={{ fontSize: 24, fontWeight: 650, letterSpacing: '-.03em' }}>{b.name}</span>
      <span style={{ color: 'var(--mid)', fontSize: 14 }}>{marketName(b)}</span>
      <span title={b.why || undefined} style={{ display: 'flex', alignItems: 'center', gap: 8, height: 28, padding: '0 11px', borderRadius: 8, background: b.state === 'running' ? 'var(--sel)' : 'var(--rai)', fontSize: 13, fontWeight: 600, minWidth: 0 }}>
        <span style={{ width: 8, height: 8, borderRadius: '50%', flex: 'none', background: b.state === 'running' ? (b.paused ? 'var(--yel)' : 'var(--up)') : b.state === 'stopped' ? 'var(--low)' : 'var(--dn)' }} />
        <span style={cut}>{b.stopping ? 'Stopping' : b.state === 'running' && b.paused ? 'Paused' : b.state === 'running' ? (b.bars ? `Running, ${span(b.bars * b.step)}` : b.t0 ? `Running, first bar opens ${dtime(b.t0)} UTC` : 'Running') : stateName(b)}</span>
      </span>
      <span style={{ flex: 1 }} />
      <B2 kind="ghost" icon="code" to={botPath(b.file, 'code')} title="The file as it is now. This paper bot runs the copy saved when it started.">Code</B2>
      <B2 kind="ghost" icon="up" onClick={() => setPub(true)} title="Its own page on getchord.xyz: the code and its paper trades from now on, for anyone to read">Publish</B2>
      {alive ? <>
        {b.paused ? <B2 icon="play" disabled={!!busy || b.stopping} onClick={() => void act('resume', 'paper.resume')} title="It goes on from the last bar that closed. An order from that bar fills at the open of the bar now forming.">Resume</B2>
          : <B2 icon="pause" disabled={!!busy || b.stopping} onClick={() => void act('pause', 'paper.pause')} title="It is shown no new bar. What it holds keeps its stop and take.">Pause</B2>}
        <B2 icon="x" disabled={!!busy || !o || b.closing || b.stopping} onClick={() => setAsk('close')} title={o ? undefined : 'It holds nothing now'}>{b.closing ? 'Closing' : 'Close position'}</B2>
        <B2 kind="bad" icon="stop" disabled={!!busy} onClick={() => setAsk('stop')}>{b.stopping ? 'Stop now' : 'Stop bot'}</B2>
      </>
        : <><B2 kind="ghost" icon="trash" disabled={!!busy} onClick={() => setAsk('delete')}>Delete</B2><B2 icon="play" disabled={!!busy} onClick={() => void act('again', 'paper.again')}>Start again</B2></>}
    </div>
  );

  // the fills on the price pane, the levels of the open position, where the run began
  const over = (g: CanvasRenderingContext2D, out: StackOut, v: { n: number; to: number }) => {
    if (!d || !bars || !out[0]) return;
    const p = P(), M = out[0], W = out.W;
    drawTrades(g, M, [0, M.y, W, M.h], d, bars.trades, [v.to - v.n, v.to], { px: o ? o.price : undefined });
    g.save(); g.beginPath(); g.rect(0, M.y, W, M.h); g.clip();
    const xs = M.X(bars.start) - M.bw / 2;
    if (bars.start > 0 && xs > 0 && xs < W) {
      g.strokeStyle = p.low; g.lineWidth = 1; g.setLineDash([2, 4]); g.beginPath(); g.moveTo(Math.round(xs) + 0.5, M.y); g.lineTo(Math.round(xs) + 0.5, M.y + M.h); g.stroke(); g.setLineDash([]);
      g.fillStyle = p.low; g.font = '600 11px ' + FONT; g.textBaseline = 'middle';
      // a bot that just started has its line at the right edge: the words go on the other side of it
      const said = 'Started on paper', fits = xs + 6 + g.measureText(said).width <= W;
      g.textAlign = fits ? 'left' : 'right'; g.fillText(said, xs + (fits ? 6 : -6), M.y + 12);
    }
    if (o && alive) {
      g.font = '600 12px ' + FONT; g.textBaseline = 'middle'; g.lineWidth = 1;
      const lines: [number | null, string, string][] = [[o.entry, 'Entry', p.ink], [o.stop, 'Stop', p.dn], [o.take, 'Take', p.up]];
      for (const [val, t, c] of lines) {
        if (val === null) continue;
        const y = M.Y(val);
        if (y < M.y + 6 || y > M.y + M.h - 6) continue;
        g.strokeStyle = c; g.setLineDash([6, 5]); g.beginPath(); g.moveTo(0, y); g.lineTo(W, y); g.stroke(); g.setLineDash([]);
        const tx = t + ' ' + px(val), tw = g.measureText(tx).width + 16;
        g.fillStyle = c; g.beginPath(); g.roundRect(12, y - 11, tw, 22, 5); g.fill();
        g.fillStyle = p.app; g.textAlign = 'left'; g.fillText(tx, 20, y + 0.5);
      }
    }
    g.restore();
    if (out[1]) { g.fillStyle = p.low; g.font = '600 11px ' + FONT; g.textAlign = 'left'; g.textBaseline = 'middle'; g.fillText('Value of its paper money', 8, out[1].y + 10); }
  };
  const since = bars ? bars.n - bars.start : 0;

  const line: CSSProperties = { display: 'flex', alignItems: 'center', gap: 10, minHeight: 38, padding: '0 20px', borderTop: '1px solid var(--grid)', fontSize: 13.5, whiteSpace: 'nowrap', boxSizing: 'border-box' };
  const when: CSSProperties = { color: 'var(--low)', width: 104, flex: 'none' };
  const none = (t: string) => <div style={{ flex: 1, display: 'grid', placeItems: 'center', color: 'var(--low)', fontSize: 13, padding: 16, textAlign: 'center' }}>{t}</div>;
  const tabs = ['Orders', `Trades ${b.trades}`, 'Log'];
  const list = tab === 0 ? (
    data.orders.length ? data.orders.map((f, i) => <div key={i} style={{ ...line, borderTop: i ? line.borderTop : 0 }}><span style={when}>{dtime(f.t)}</span><span style={cut}>{fillName(f)}</span><span style={{ flex: 1 }} />{f.net !== null ? <span style={{ fontWeight: 650, color: tone(f.net) }}>{money(f.net, 0)}</span> : null}</div>)
      : none(b.bars ? 'It has not traded yet' : 'Orders show here once its first bar has closed')
  ) : tab === 1 ? (
    data.closed.length ? data.closed.map((t, i) => (
      <div key={i} style={{ ...line, borderTop: i ? line.borderTop : 0 }} title={`${t.why === 'Stopped' ? 'Closed when the bot was stopped' : t.why === 'Stop' ? 'Closed by its stop' : t.why === 'Take' ? 'Closed by its take' : t.why === 'By hand' ? 'Closed by hand' : t.why === 'Liquidated' ? 'Liquidated: its loss reached all of its paper money' : 'Closed by the bot'}: ${money(t.net, 2)} after fees ${money(t.fee, 2, false)} and funding ${money(-t.fund, 2)}`}>
        <span style={when}>{dtime(t.t_out)}</span><span style={{ color: t.side > 0 ? 'var(--up)' : 'var(--dn)', fontWeight: 600 }}>{t.side > 0 ? 'Long' : 'Short'}</span><span style={{ color: 'var(--mid)', fontSize: 12.5 }}>{px(t.entry)} to {px(t.exit)}</span><span style={{ flex: 1 }} /><span style={{ fontWeight: 650, color: tone(t.net) }}>{money(t.net, 0)}</span>
      </div>
    )) : none('No trade has closed yet')
  ) : (
    data.log.length || data.printed ? (
      <>
        {data.log.map((l, i) => <div key={i} className="sel" style={{ ...line, borderTop: i ? line.borderTop : 0, whiteSpace: 'normal', padding: '6px 20px', alignItems: 'flex-start', fontSize: 12.5 }}><span style={when}>{dtime(l[0])}</span><span style={{ fontFamily: 'var(--mono)', wordBreak: 'break-word' }}>{l[1]}</span></div>)}
        {data.printed ? <pre className="sel" style={{ margin: 0, padding: '10px 20px', borderTop: data.log.length ? '1px solid var(--grid)' : 0, font: '12px/1.5 var(--mono)', color: 'var(--mid)', whiteSpace: 'pre-wrap', wordBreak: 'break-word' }}>{data.printed}</pre> : null}
      </>
    ) : none('The bot wrote nothing. What it logs with self.log() or print() shows here.')
  );

  return (
    <>
      {quiet && alive ? <OfflineBar off={quiet} busy={busy === 'retry'} onRetry={async () => { setBusy('retry'); try { await rpc('paper.retry', { venue: quiet.venue }); } catch { /* the banner stays */ } reload(); setBusy(''); }} /> : null}
      {bar}
      {fail ? <div role="alert" style={{ margin: '8px 8px 0', ...R, background: 'var(--pan)', color: 'var(--dn)', padding: '10px 16px', fontSize: 13.5, fontWeight: 550, flex: 'none' }}>{fail}</div> : null}
      <main style={{ ...GRID, gridTemplateColumns: 'minmax(0,1fr) 360px' }}>
        <Card>
          {d ? <StackChart bars={d} items={items} start={{ n: Math.min(Math.max(since + Math.round(since * 0.15) + 24, 80), 700, d.n + 12), to: d.n + 8 }} resetKey={id} opts={{ ph: 132 }} over={over} />
            : <Note title="No bars to show" tone={data.bars_error ? 'dn' : 'low'}>{data.bars_error || `The market of this bot holds no bars on ${HERE}.`}</Note>}
        </Card>
        <div style={{ display: 'grid', gridTemplateRows: 'auto auto minmax(0,1fr)', gap: 8, minHeight: 0, minWidth: 0 }}>
          <Holding b={b} />
          {b.hand_off ? <Handing b={b} h={b.hand_off} /> : null}
          <Versus b={b} v={data.versus} />
          <Panel tabs={tabs} tab={tabs[tab]} onTab={(t) => setTab(tabs.indexOf(t))} style={R}><div className="scroll" style={{ flex: 1, display: 'flex', flexDirection: 'column' }}>{list}</div></Panel>
        </div>
      </main>
      {pub ? <Publish id={id} market={`${baseOf(b.market.symbol)} ${tfName(b.market.tf)}`} onClose={() => setPub(false)} /> : null}
      {ask === 'stop' ? (
        <Confirm title={b.stopping ? `Stop ${b.name} without the bars it missed?` : `Stop ${b.name}?`} yes={b.stopping ? 'Stop now' : 'Stop bot'} onNo={() => setAsk(null)} onYes={async () => { setAsk(null); await act('stop', 'paper.stop'); }}>{b.behind && !b.stopping ? `It takes in the bars it missed since ${b.last_bar ? dtime(b.last_bar + b.step) + ' UTC' : 'it started'} first.` : o ? 'It closes its position at the last close and takes no more bars in.' : 'It takes no more bars in.'} You can start it again.</Confirm>
      ) : ask === 'close' ? (
        <Confirm bad={false} title={`Close what ${b.name} holds?`} yes="Close position" onNo={() => setAsk(null)} onYes={async () => { setAsk(null); await act('close', 'paper.close'); }}>{b.behind ? 'It takes in the bars it missed first. What it holds then is closed at the last close.' : `It is closed at the last close${o ? `, ${px(o.last)}` : ''}.`} The bot keeps running{b.paused ? '' : ' and may open again'}.</Confirm>
      ) : ask === 'delete' ? (
        <Confirm title={`Delete ${b.name}?`} yes="Delete" onNo={() => setAsk(null)} onYes={async () => { setAsk(null); await act('delete', 'paper.delete', () => go('paper')); }}>Its trades, its history and its copy of the code are deleted. This can not be undone. A page it has on getchord.xyz stays: take it down first, under Publish.</Confirm>
      ) : null}
    </>
  );
}
