// The Paper account: what every bot running on pretend money has made, the account's value over time, the open
// positions, the latest fills. Bots are stopped, started again and deleted here. While a venue does not answer, its
// bots wait and the screen says so across the top. Every figure is the host's (`paper.list`).
import { CSSProperties, ReactNode, useRef, useState } from 'react';
import { GRID, R } from '../../app';
import { ticks } from '../../chart/draw';
import { Surface } from '../../chart/Surface';
import { axisUsd, clamp, dday, dtime, fix, money, p2, span, tone } from '../../fmt';
import { A } from '../../router';
import { rpc } from '../../rpc';
import { alpha, FONT, P } from '../../theme';
import { B2, Card, Coin, Confirm, Icon, Note, Panel } from '../../ui';
import { Account as Answer, BotRow, fillName, labels, marketName, OfflineBar, Position, px, stateName, usePaper } from './parts';

const MIN = 6e4, HOUR = 36e5, DAY = 864e5;
const STEPS = [MIN, 5 * MIN, 15 * MIN, 30 * MIN, HOUR, 2 * HOUR, 4 * HOUR, 6 * HOUR, 12 * HOUR, DAY, 2 * DAY, 4 * DAY, 7 * DAY, 14 * DAY, 30 * DAY, 90 * DAY];

/** The account's value over time: a line from the first bot's first bar to now, against the paper money put in. */
function paintValue(g: CanvasRenderingContext2D, w: number, h: number, eq: Answer['eq']) {
  const p = P(), T = eq.t, E = eq.v, n = E.length, ax = 70, W = w - ax, bt = 22, H = h - bt, base = eq.base;
  g.fillStyle = p.pan; g.fillRect(0, 0, w, h);
  if (!n) return;
  let lo = Math.min(base, ...E), hi = Math.max(base, ...E);
  if (!(hi - lo > 1e-9)) { lo -= 1; hi += 1; }
  const pd = (hi - lo) * 0.08; lo -= pd; hi += pd;
  const t0 = T[0], t1 = T[n - 1] > t0 ? T[n - 1] : t0 + 1, X = (t: number) => (t - t0) / (t1 - t0) * (W - 10), Y = (v: number) => (hi - v) / (hi - lo) * H;
  g.font = '11px ' + FONT; g.textBaseline = 'middle'; g.lineWidth = 1;
  for (const v of ticks(lo, hi, 4)) {
    const y = Math.round(Y(v)) + 0.5;
    g.strokeStyle = p.grid; g.beginPath(); g.moveTo(0, y); g.lineTo(W, y); g.stroke();
    g.fillStyle = p.low; g.textAlign = 'left'; g.fillText(axisUsd(v), W + 9, y);
  }
  const yb = Math.round(Y(base)) + 0.5;
  g.strokeStyle = p.low; g.setLineDash([2, 3]); g.beginPath(); g.moveTo(0, yb); g.lineTo(W, yb); g.stroke(); g.setLineDash([]);
  const now = E[n - 1], c = now >= base ? p.up : p.dn;
  g.beginPath(); g.moveTo(0, Y(E[0]));
  for (let i = 1; i < n; i++) g.lineTo(X(T[i]), Y(E[i]));
  if (T[n - 1] < t1) g.lineTo(X(t1), Y(now)); // before the first bar closes every point has the same time: a flat line
  g.strokeStyle = c; g.lineWidth = 2.4; g.lineJoin = 'round'; g.stroke();
  g.lineTo(X(t1), H); g.lineTo(0, H); g.fillStyle = alpha(c, 0.13); g.fill();
  g.fillStyle = p.ink; g.beginPath(); g.arc(X(t1), Y(now), 4.5, 0, 7); g.fill();
  const st = STEPS.find((s) => s * (W - 10) / (t1 - t0) > 84) || 180 * DAY;
  g.fillStyle = p.low; g.textAlign = 'center';
  for (let t = Math.ceil(t0 / st) * st; t <= t1; t += st) {
    const x = X(t), d = new Date(t);
    if (x > 24 && x < W - 30) g.fillText(st < DAY && (d.getUTCHours() || d.getUTCMinutes()) ? p2(d.getUTCHours()) + ':' + p2(d.getUTCMinutes()) : dday(t), x, h - bt / 2);
  }
}

const POS = '150px 64px 92px 92px 92px minmax(0,1fr) 110px 22px';
const BOTS = 'minmax(150px,1.1fr) 150px minmax(130px,1fr) 104px 60px 104px 104px 196px';
const DONE = '150px 64px 92px 92px 92px minmax(0,1fr) 120px 110px';
const right: CSSProperties = { textAlign: 'right' };
const row = (cols: string): CSSProperties => ({ display: 'grid', gridTemplateColumns: cols, gap: 12, alignItems: 'center', height: 42, padding: '0 16px', borderTop: '1px solid var(--grid)', fontSize: 13.5, color: 'var(--ink)', whiteSpace: 'nowrap', boxSizing: 'border-box' });
const head = (cols: string): CSSProperties => ({ display: 'grid', gridTemplateColumns: cols, gap: 12, alignItems: 'center', height: 32, flex: 'none', padding: '0 16px', fontSize: 12, color: 'var(--low)', whiteSpace: 'nowrap' });
const cut: CSSProperties = { overflow: 'hidden', textOverflow: 'ellipsis' };

/** Where the price stands between the position's stop and its take. */
function Levels({ p }: { p: Position }) {
  if (p.stop === null || p.take === null) return <span style={{ fontSize: 12, color: 'var(--low)' }}>{p.stop !== null ? `Stop ${px(p.stop)}` : p.take !== null ? `Take ${px(p.take)}` : ''}</span>;
  const lo = p.stop, hi = p.take, part = Math.abs(p.entry - lo) / Math.abs(hi - lo) * 100, at = clamp((p.price - lo) / (hi - lo), 0, 1) * 100;
  return (
    <span style={{ display: 'flex', alignItems: 'center', gap: 9, fontSize: 12, color: 'var(--low)' }}>
      <span style={{ width: 62, textAlign: 'right' }}>{px(lo)}</span>
      <span style={{ position: 'relative', flex: 1, height: 6, borderRadius: 3, background: `linear-gradient(90deg,var(--dn) 0 ${part.toFixed(1)}%,var(--up) 0)` }}>
        <span style={{ position: 'absolute', top: -5, left: at.toFixed(2) + '%', width: 4, height: 16, marginLeft: -2, borderRadius: 2, background: 'var(--ink)', outline: '2px solid var(--pan)' }} />
      </span>
      <span style={{ width: 62 }}>{px(hi)}</span>
    </span>
  );
}

type Ask = { what: 'stop' | 'delete'; bot: BotRow } | { what: 'stopall' };

export default function Account() {
  const { data, error, reload, set } = usePaper<Answer>('paper.list', { live: true });
  const [tab, setTab] = useState(0), [ask, setAsk] = useState<Ask | null>(null), [busy, setBusy] = useState(''), [fail, setFail] = useState<string | null>(null);
  const flash = useRef<Record<string, [number, string]>>({});
  const act = async (key: string, cmd: string, args: Record<string, unknown>) => {
    setBusy(key); setFail(null);
    try { set(await rpc<Answer>(cmd, args)); } catch (e: any) { setFail(e.message || String(e)); }
    setBusy('');
  };

  if (!data) return error ? <Note title="The paper account did not open" tone="dn" action={<B2 onClick={reload}>Try again</B2>}>{error.message}</Note> : null;
  if (!data.bots.length) {
    return (
      <Note title="No bot runs on paper yet" action={<><B2 kind="main" icon="plus" to="bots">Add a bot</B2><B2 icon="layers" to="quote">Market making</B2></>}>
        Open a bot and press Run on paper. It trades the venue's live bars with pretend money, by the rules of a test and with the fee from Settings. Or test a quoting rule on a market's order book in Market making. No order is ever sent to a venue.
      </Note>
    );
  }

  const { total, bots, positions, journal, closed } = data, name = labels(bots);
  const [whole, cents] = fix(total.value, 2).split('.');
  const alive = bots.filter((b) => b.state === 'running' || b.state === 'waiting').length, idle = bots.length - alive;
  const stat = (l: string, v: number) => <div><div style={{ color: 'var(--low)', fontSize: 12.5, whiteSpace: 'nowrap' }}>{l}</div><div style={{ fontSize: 26, fontWeight: 650, letterSpacing: '-.03em', marginTop: 2, whiteSpace: 'nowrap', color: tone(v) }}>{money(v, 2)}</div></div>;
  // a price that just moved is shown in the colour of the move, as a terminal does
  const moved = (id: string, px: number) => { const was = flash.current[id]; let c = was ? was[1] : 'var(--ink)'; if (was && was[0] !== px) c = px > was[0] ? 'var(--up)' : 'var(--dn)'; flash.current[id] = [px, c]; return c; };

  const top = (
    <Card style={{ position: 'relative' }}>
      <div style={{ display: 'flex', alignItems: 'flex-end', gap: 40, padding: '16px 20px 10px' }}>
        <div>
          <div style={{ color: 'var(--mid)', fontSize: 13, marginBottom: 8 }}>Paper account</div>
          <div style={{ display: 'flex', alignItems: 'flex-end' }}>
            <span style={{ fontSize: 104, lineHeight: 0.9, fontWeight: 650, letterSpacing: '-.05em' }}>${whole}</span>
            <span style={{ fontSize: 40, fontWeight: 650, letterSpacing: '-.03em', color: 'var(--low)' }}>.{cents}</span>
          </div>
        </div>
        {stat('24 hours', total.day)}
        {stat(total.since !== null && data.now > total.since ? span(data.now - total.since) : 'Since the start', total.net)}
        <div style={{ position: 'absolute', top: 16, right: 20, display: 'flex', gap: 8 }}>
          {alive ? <B2 icon="stop" onClick={() => setAsk({ what: 'stopall' })} disabled={!!busy}>Stop all</B2> : idle ? <B2 icon="play" title="One whose candles or paper money are gone stays stopped. Start it by itself to read why." onClick={() => void act('all', 'paper.again', { all: true })} disabled={!!busy}>Start all</B2> : null}
          <B2 icon="layers" to="quote">Market making</B2>
          <B2 kind="main" icon="plus" to="bots">Add a bot</B2>
        </div>
      </div>
      <div style={{ flex: 1, minHeight: 0, padding: '4px 0 4px 20px' }}><Surface paint={(g, w, h) => paintValue(g, w, h, data.eq)} label="Paper account value over time" /></div>
    </Card>
  );

  const tiles = (
    <div className="scroll" style={{ display: 'grid', gridTemplateColumns: `repeat(${Math.max(5, bots.length)},minmax(${bots.length > 6 ? 176 : 0}px,1fr))`, gap: 8, overflowY: 'hidden' }}>
      {bots.map((b) => {
        const quiet = b.state !== 'running', o = b.position;
        return (
          <A key={b.id} to={'paper/' + b.id} title={marketName(b)} style={{ ...R, background: quiet ? 'var(--rai)' : b.net >= 0 ? 'var(--up)' : 'var(--dn)', color: quiet ? 'var(--mid)' : 'var(--inkon)', padding: '12px 14px', display: 'flex', flexDirection: 'column', justifyContent: 'space-between', minWidth: 0, whiteSpace: 'nowrap', overflow: 'hidden' }}>
            <span style={{ display: 'flex', alignItems: 'center', gap: 7, fontSize: 14, fontWeight: 650 }}><Coin s={b.market.symbol} z={18} /><span style={cut}>{name[b.id]}</span></span>
            <span style={{ fontSize: 38, lineHeight: 1, fontWeight: 650, letterSpacing: '-.036em' }}>{money(b.net, 0)}</span>
            <span style={{ fontSize: 12.5, fontWeight: 550, ...cut }}>{b.state !== 'running' ? stateName(b) : o ? (o.side > 0 ? 'Long ' : 'Short ') + px(o.entry) : 'No position'}</span>
          </A>
        );
      })}
    </div>
  );

  const none = (t: string) => <div style={{ flex: 1, display: 'grid', placeItems: 'center', color: 'var(--low)', fontSize: 13, minHeight: 60 }}>{t}</div>;
  const who = (id: string, symbol: string, to = true): ReactNode => {
    const inner = <><Coin s={symbol} z={18} /><span style={cut}>{name[id]}</span></>, css: CSSProperties = { display: 'flex', alignItems: 'center', gap: 8, fontWeight: 600, minWidth: 0, color: 'var(--ink)' };
    return to ? <A to={'paper/' + id} style={css}>{inner}</A> : <span style={css}>{inner}</span>;
  };
  const side = (s: number) => <span style={{ color: s > 0 ? 'var(--up)' : 'var(--dn)', fontWeight: 600 }}>{s > 0 ? 'Long' : 'Short'}</span>;
  const small: CSSProperties = { height: 26, padding: '0 10px' };

  const tabs = [`Positions ${positions.length}`, `Bots ${bots.length}`, `Closed ${data.closed_total}`];
  const body = tab === 0 ? (
    <>
      <div style={head(POS)}><span>Bot</span><span>Side</span><span style={right}>Size</span><span style={right}>Entry</span><span style={right}>Price</span><span style={{ display: 'flex' }}><span style={{ width: 62, textAlign: 'right' }}>Stop</span><span style={{ flex: 1 }} /><span style={{ width: 62 }}>Take</span></span><span style={right}>Profit</span><span /></div>
      <div className="scroll" style={{ flex: 1 }}>
        {positions.length ? positions.map((o) => (
          <A key={o.id} to={'paper/' + o.id} className="row-hover" style={row(POS)}>
            {who(o.id, o.symbol, false)}{side(o.side)}<span style={right}>{fix(o.q, 3)}</span><span style={right}>{px(o.entry)}</span>
            <span style={{ ...right, fontWeight: 600, color: moved(o.id, o.price) }} title={o.live ? `The venue's price at ${dtime(o.price_t)} UTC` : 'The last close'}>{px(o.price)}</span>
            <Levels p={o} />
            <span style={{ ...right, fontWeight: 650, fontSize: 15, color: tone(o.profit) }}>{money(o.profit, 2)}</span>
            <Icon n="fwd" s={16} c="var(--low)" />
          </A>
        )) : none('No bot holds a position')}
      </div>
    </>
  ) : tab === 1 ? (
    <>
      <div style={head(BOTS)}><span>Bot</span><span>Market</span><span>State</span><span>First bar</span><span style={right}>Trades</span><span style={right}>Value</span><span style={right}>Profit</span><span /></div>
      <div className="scroll" style={{ flex: 1 }}>
        {bots.map((b) => (
          <div key={b.id} style={row(BOTS)}>
            {who(b.id, b.market.symbol)}
            <span style={{ color: 'var(--mid)', ...cut }}>{marketName(b)}</span>
            <span title={b.why || undefined} style={{ display: 'flex', alignItems: 'center', gap: 8, minWidth: 0 }}><span style={{ width: 8, height: 8, borderRadius: '50%', flex: 'none', background: b.state === 'running' ? 'var(--up)' : b.state === 'stopped' ? 'var(--low)' : 'var(--dn)' }} /><span style={cut}>{stateName(b)}</span></span>
            <span style={{ color: 'var(--mid)' }}>{b.t0 ? dtime(b.t0) : ''}</span>
            <span style={right}>{b.trades}</span>
            <span style={right}>{money(b.value, 2, false)}</span>
            <span style={{ ...right, fontWeight: 650, color: tone(b.net) }}>{money(b.net, 2)}</span>
            <span style={{ display: 'flex', justifyContent: 'flex-end', gap: 4 }}>
              {b.state === 'running' || b.state === 'waiting'
                ? <B2 kind="ghost" h={26} style={small} disabled={!!busy} onClick={() => setAsk({ what: 'stop', bot: b })}>Stop</B2>
                : <><B2 kind="ghost" h={26} style={small} disabled={!!busy} onClick={() => void act(b.id, 'paper.again', { id: b.id })}>Start again</B2><B2 kind="ghost" h={26} style={small} disabled={!!busy} onClick={() => setAsk({ what: 'delete', bot: b })}>Delete</B2></>}
            </span>
          </div>
        ))}
      </div>
    </>
  ) : (
    <>
      <div style={head(DONE)}><span>Bot</span><span>Side</span><span style={right}>Size</span><span style={right}>Entry</span><span style={right}>Exit</span><span style={{ paddingLeft: 28 }}>Closed by</span><span>Closed</span><span style={right}>Profit</span></div>
      <div className="scroll" style={{ flex: 1 }}>
        {closed.length ? closed.map((t, k) => (
          <A key={k} to={'paper/' + t.id} className="row-hover" style={row(DONE)}>
            {who(t.id, t.symbol, false)}{side(t.side)}<span style={right}>{fix(t.q, 3)}</span><span style={right}>{px(t.entry)}</span><span style={right}>{px(t.exit)}</span>
            <span style={{ color: 'var(--mid)', paddingLeft: 28 }}>{t.why === 'Stop' ? 'Its stop' : t.why === 'Take' ? 'Its take' : t.why === 'Stopped' ? 'The bot was stopped' : t.why === 'By hand' ? 'You, by hand' : t.why === 'Liquidated' ? 'Liquidation' : 'The bot'}</span>
            <span style={{ color: 'var(--mid)' }}>{dtime(t.t_out)}</span>
            <span style={{ ...right, fontWeight: 650, fontSize: 15, color: tone(t.net) }}>{money(t.net, 2)}</span>
          </A>
        )) : none('No trade has closed yet')}
      </div>
    </>
  );
  const rows = clamp(Math.max(positions.length, bots.length), 2, 5);

  return (
    <>
      {data.offline.map((o) => <OfflineBar key={o.venue} off={o} busy={busy === o.venue} onRetry={() => void act(o.venue, 'paper.retry', { venue: o.venue, live: true })} />)}
      {fail ? <div role="alert" style={{ margin: '8px 8px 0', ...R, background: 'var(--pan)', color: 'var(--dn)', padding: '10px 16px', fontSize: 13.5, fontWeight: 550, flex: 'none' }}>{fail}</div> : null}
      <main style={{ ...GRID, gridTemplateColumns: 'minmax(0,1fr) 300px' }}>
        <div style={{ display: 'grid', gridTemplateRows: `minmax(0,1fr) 112px ${34 + 32 + 42 * rows + 4}px`, gap: 8, minHeight: 0, minWidth: 0 }}>
          {top}
          {tiles}
          <Panel tabs={tabs} tab={tabs[tab]} onTab={(t) => setTab(tabs.indexOf(t))} style={R}>{body}</Panel>
        </div>
        <Panel title="Journal" style={R}>
          <div className="scroll" style={{ flex: 1 }}>
            {journal.length ? journal.map((f, i) => (
              <A key={i} to={'paper/' + f.id} className="row-hover" style={{ display: 'grid', gridTemplateColumns: '20px minmax(0,1fr) auto', gap: 10, alignItems: 'center', height: 46, padding: '0 14px', fontSize: 13, borderTop: i ? '1px solid var(--grid)' : 0, color: 'var(--ink)', boxSizing: 'border-box' }}>
                <Coin s={f.symbol} z={20} />
                <span style={{ minWidth: 0 }}><span style={{ display: 'block', fontWeight: 600, whiteSpace: 'nowrap' }}>{fillName(f)}</span><span style={{ display: 'block', color: 'var(--low)', fontSize: 12, whiteSpace: 'nowrap', ...cut }}>{name[f.id]}, {dtime(f.t)}</span></span>
                {f.net !== null ? <span style={{ fontWeight: 650, color: tone(f.net) }}>{money(f.net, 0)}</span> : null}
              </A>
            )) : none('Fills show here as the bots trade')}
          </div>
        </Panel>
      </main>
      {ask?.what === 'stopall' ? (
        <Confirm title="Stop every bot?" yes="Stop all" onNo={() => setAsk(null)} onYes={async () => { setAsk(null); await act('all', 'paper.stop', { all: true }); }}>{bots.some((b) => b.behind && !b.stopping) ? 'A bot that missed bars takes them in first. ' : ''}Each one closes what it holds at the last close and takes no more bars in. You can start them again.</Confirm>
      ) : ask?.what === 'stop' ? (
        <Confirm title={`Stop ${ask.bot.name}?`} yes="Stop bot" onNo={() => setAsk(null)} onYes={async () => { const id = ask.bot.id; setAsk(null); await act(id, 'paper.stop', { id }); }}>{ask.bot.stopping ? 'It stops now, without the bars it missed. What it holds is closed at the last close.' : ask.bot.behind ? 'It takes in the bars it missed first, then closes what it holds at the last close.' : 'It closes what it holds at the last close and takes no more bars in.'} You can start it again.</Confirm>
      ) : ask?.what === 'delete' ? (
        <Confirm title={`Delete ${ask.bot.name}?`} yes="Delete" onNo={() => setAsk(null)} onYes={async () => { const id = ask.bot.id; setAsk(null); await act(id, 'paper.delete', { id }); }}>Its trades, its history and its copy of the code are deleted. This can not be undone. A page it has on getchord.xyz stays: take it down first, under Publish.</Confirm>
      ) : null}
    </>
  );
}
