// A brought list beside a saved test of Truefill, trade by trade: how many are the same from the start, and the first bar that
// differs (`bring.beside`). It says what each side did there and never why. The clock is looked at before the bot: an export
// carries the chart's own time zone, and seven hours off every trade "differs".
import { ReactNode, useEffect, useRef, useState } from 'react';
import { Surface } from '../../chart/Surface';
import { clamp, dday, dfull, dtime, holdsUnseen, money, price, tfName, tone } from '../../fmt';
import { go, Screen, seg } from '../../router';
import { rpc, RpcError, useRpc } from '../../rpc';
import { alpha, FONT, P } from '../../theme';
import { B2, baseOf, Card, Grow, Named, Note, Table } from '../../ui';
import { candleChart } from '../test/candles';
import { marketName, numText } from '../test/common';
import { Beside as Answer, count, Did, Pair, Saved, trades, zone, ZONES } from './api';

const HOUR = 3_600_000;
const COLS = '150px minmax(0,1fr) minmax(0,1fr)';
const side = (s: number) => (s > 0 ? 'long' : 'short');
const Side = (s: number) => (s > 0 ? 'Long' : 'Short');
/** Who wrote the list. Truefill's own report can be brought too, and then both would have one name. */
const whoOf = (d: Answer) => (d.from && d.from !== 'Truefill' ? d.from : 'The file');
/** "7 hours", "1 hour", "30 minutes", "1 day". */
const long = (ms: number) => {
  const a = Math.abs(ms), [n, w] = a % (24 * HOUR) === 0 ? [a / (24 * HOUR), 'day'] : a % HOUR === 0 ? [a / HOUR, 'hour'] : [a / 60_000, 'minute'];
  return `${n} ${w}${n === 1 ? '' : 's'}`;
};
/** "21:00" on the day of `day`, "15 Mar 08:00" on another. */
const when = (t: number, day: number) => (dday(t) === dday(day) ? dtime(t).slice(-5) : dtime(t));
const how = (why: string) => (why === 'Stop' ? ' at the stop' : why === 'Take' ? ' at the take' : why === 'Liquidated' ? ' by liquidation' : '');

/** The clock is in doubt: no bar is pointed at yet, or people look for the fault in their bot. */
const doubt = (d: Answer) => !!d.off || (d.none && !d.known);

/** What one side did on a bar, as a sentence without its name. */
function said(d: Did, next: number | null, t: number): string {
  if (d.did === 'open') return `went ${side(d.side)} at ${price(d.price)}`;
  if (d.did === 'held') return `was still ${side(d.side)}, since ${when(d.since, t)}`;
  const then = next === null ? 'did nothing more' : `did nothing until ${when(next, t)}`;
  return d.did === 'closed' ? `closed its ${side(d.side)}${how(d.why)}, then ${then}` : then;
}

/** The bars round the first that differs, with what each side opened on them. */
function Bars({ d, c }: { d: Answer; c: NonNullable<Answer['candles']> }) {
  const who = whoOf(d), n = c.t.length;
  const paint = (g: CanvasRenderingContext2D, w: number, h: number) => {
    const p = P(), range: { lo?: number; hi?: number } = {};
    candleChart(g, w, h, { d: c, from: 0, to: n, last: n - 1, ms: d.bar, range, snap: true, head: 2.6 });
    const W = w - 64, H = h - 24, bw = W / n, lo = range.lo ?? 0, hi = range.hi ?? 1, X = (i: number) => (i + 0.5) * bw, Y = (v: number) => ((hi - v) / (hi - lo)) * H;
    const odd = d.first === null || doubt(d) ? null : d.rows[d.first];
    if (odd) { g.fillStyle = alpha(p.yel, p.dark ? 0.18 : 0.34); g.fillRect(X(c.at) - bw / 2, 0, bw, H); }
    // the bar a time falls in; a list on another clock has times between bars
    const at = (t: number) => { let i = n - 1; while (i >= 0 && c.t[i] > t) i--; return i >= 0 && t < c.t[i] + d.bar ? i : -1; };
    const marks: { i: number; s: number; text: string; odd: boolean }[] = [];
    for (const r of d.rows) {
      const i = at(r.t);
      if (i < 0) continue;
      const a = r.a.did === 'open' ? r.a.side : 0, b = r.b.did === 'open' ? r.b.side : 0;
      if (a && a === b) marks.push({ i, s: a, text: `Both ${side(a)}`, odd: false });
      else { if (a) marks.push({ i, s: a, text: `${who} ${side(a)}`, odd: r === odd }); if (b) marks.push({ i, s: b, text: `Truefill ${side(b)}`, odd: r === odd }); }
    }
    // the bar that differs is named first; a name that has no room is left out, its arrow stays
    marks.sort((x, y) => +y.odd - +x.odd);
    const place = (m: { i: number; s: number }) => [X(m.i), m.s > 0 ? Y(c.l[m.i]) + 8 : Y(c.h[m.i]) - 8];
    // the arrows take room too: [mark, left, right, middle, how near a name's middle may come]
    const taken: [object, number, number, number, number][] = marks.map((m) => { const [x, y] = place(m); return [m, x - 6, x + 6, y + m.s * 5, 12]; });
    g.font = '600 13px ' + FONT; g.textBaseline = 'middle'; g.textAlign = 'left';
    for (const m of marks) {
      const [x, y] = place(m);
      g.fillStyle = m.odd ? p.tr : p.mid;
      g.beginPath(); g.moveTo(x, y); g.lineTo(x - 6, y + m.s * 9); g.lineTo(x + 6, y + m.s * 9); g.fill();
      const tw = g.measureText(m.text).width, ty = y + m.s * 20, spot = clamp(x - tw / 2, 4, W - 4 - tw);
      if (taken.some((k) => k[0] !== m && Math.abs(k[3] - ty) < k[4] && spot < k[2] + 6 && spot + tw > k[1] - 6)) continue;
      taken.push([{}, spot, spot + tw, ty, 18]); g.fillText(m.text, spot, ty);
    }
  };
  return <Surface paint={paint} label={`The bars round ${dtime(c.t[c.at])}`} />;
}

const plain = { border: 0, padding: 0, background: 'none', color: 'inherit', font: 'inherit', textDecoration: 'underline', textUnderlineOffset: 3, cursor: 'pointer' } as const;

function Box({ title, children }: { title: ReactNode; children?: ReactNode }) {
  return <Card style={{ borderRadius: 12, padding: '16px 22px 18px', flex: 'none', fontSize: 14, lineHeight: 1.5, gap: 9 }}><div style={{ fontSize: 16, fontWeight: 650, lineHeight: 1.35 }}>{title}</div>{children}</Card>;
}

/** What to look at before the bot: the clock of the file, then the length of its bars. Nothing when both are right. */
function First({ d, onZone, busy }: { d: Answer; onZone: (z: number) => void; busy: boolean }) {
  const grey = { color: 'var(--mid)' }, o = d.off;
  const same = o ? (o.same ? `the first ${o.same === 1 ? 'trade is' : `${count(o.same)} trades are`} the same` : 'most trades fall on the same bars') : '';
  const drops = d.checked ? ' What was checked on the old clock is dropped.' : '';
  const pick = <label style={grey}>Times read as <select value={d.zone} disabled={busy} aria-label="The clock of the file" onChange={(e) => onZone(+e.target.value)} style={{ ...plain, width: `${zone(d.zone).length + 3}ch` }}>{ZONES.map((z) => <option key={z} value={z}>{zone(z)}</option>)}</select></label>;
  return (
    <>
      {o ? (
        <Box title={`The file is ${o.bar && Math.abs(o.ms) < HOUR ? 'one bar' : long(o.ms)} ${o.ms > 0 ? 'ahead' : 'behind'}`}>
          {!d.known && ZONES.includes(o.zone) ? (
            <><div style={grey}>Look at the time zone first. Read as {zone(o.zone)}, {same}.{o.bar ? ' It is also one bar: the file may name another bar than the one its orders filled on.' : ''}{drops}</div>
              <B2 kind="ink" h={42} style={{ borderRadius: 10 }} disabled={busy} onClick={() => onZone(o.zone)}>Read the file as {zone(o.zone)}</B2></>
          ) : <div style={grey}>{d.known ? 'The clock of the file is known, so it is not the time zone. ' : ''}{o.bar ? 'The file may name another bar than the one its orders filled on. ' : ''}Moved by that much, {same}.</div>}
        </Box>
      ) : d.none ? (
        <Box title="No trade is on the same bar">
          {d.known ? <div style={grey}>The clock of the file is known, so it is not the time zone.</div> : <><div style={grey}>Look at the time zone first. The file does not name one.{drops}</div>{pick}</>}
        </Box>
      ) : d.turned !== null ? (
        <Box title={`From here on, the file is ${long(d.turned)} ${d.turned > 0 ? 'ahead' : 'behind'}`}>
          <div style={grey}>A clock with summer time does that. Set the chart to UTC, export the list again and bring that file.</div>
        </Box>
      ) : null}
      {d.bars ? <Box title={`The file is on ${long(d.bars).replace(/s$/, '')} bars, this test on ${long(d.bar).replace(/s$/, '')} bars`}><div style={grey}>Test the bot on the bars of the file first.</div></Box> : null}
    </>
  );
}

function Facts({ d }: { d: Answer }) {
  const r = d.first === null ? null : d.rows[d.first], who = whoOf(d);
  if (!r) return !d.same ? null : <Box title={d.same === 1 ? 'It opened on the same bar' : 'All opened on the same bar, on the same side'}><div style={{ color: 'var(--mid)' }}>{d.closed ? `${count(d.closed)} of them closed on another bar.` : 'They closed on the same bar too.'}</div></Box>;
  if (doubt(d)) return null;
  return (
    <Box title={`${dday(r.t)}, ${dtime(r.t).slice(-5)}`}>
      <div style={{ display: 'grid', gridTemplateColumns: '88px minmax(0,1fr)', gap: '4px 12px' }}>
        <span style={{ color: 'var(--mid)' }}>{who}</span><b style={{ fontWeight: 650 }}>{said(r.a, r.next[0], r.t)}</b>
        <span style={{ color: 'var(--mid)' }}>Truefill</span><b style={{ fontWeight: 650 }}>{said(r.b, r.next[1], r.t)}</b>
      </div>
      {d.turned !== null || d.bars ? null : <div style={{ color: 'var(--mid)' }}>From here the two hold different positions, so later trades can differ too. Look at this bar first.</div>}
      {d.replay === null ? null : <B2 h={42} style={{ borderRadius: 10 }} to={`bot/${seg(d.file)}/replay?test=${d.test}&at=${d.replay}`}>Open this bar in Replay</B2>}
    </Box>
  );
}

function Sums({ d }: { d: Answer }) {
  const rows: [string, ReactNode, ReactNode][] = [
    ['Trades', count(d.a.n), count(d.b.n)], ['Net', money(d.a.net, 0), money(d.b.net, 0)],
    ['Fees', d.fees ? money(d.a.fee, 0, false) : 'Not in the file', money(d.b.fee, 0, false)],
    // funding is in the net of a perpetual's test here, and in few other testers'
    ...(Math.abs(d.a.fund) + Math.abs(d.b.fund) >= 0.005 ? [['Funding', money(-d.a.fund, 0), money(-d.b.fund, 0)] as [string, ReactNode, ReactNode]] : []),
  ];
  return (
    <Card style={{ borderRadius: 12, padding: '14px 22px 15px', flex: 'none', fontSize: 14 }}>
      <div style={{ display: 'grid', gridTemplateColumns: 'minmax(0,1fr) auto auto', columnGap: 26, rowGap: 8, textAlign: 'right' }}>
        <span /><span style={{ color: 'var(--mid)' }}>{whoOf(d)}</span><span style={{ color: 'var(--mid)' }}>Truefill</span>
        {rows.map(([l, a, b]) => [<span key={l} style={{ color: 'var(--mid)', textAlign: 'left' }}>{l}</span>, <b key={l + 'a'} style={{ fontWeight: 650 }}>{a}</b>, <b key={l + 'b'} style={{ fontWeight: 650 }}>{b}</b>])}
      </div>
    </Card>
  );
}

function Rows({ d }: { d: Answer }) {
  const box = useRef<HTMLDivElement>(null), who = whoOf(d), unsure = doubt(d);
  const left = [d.left[0] ? `${trades(d.left[0])} of the file` : '', d.left[1] ? `${count(d.left[1])} of the test` : ''].filter(Boolean).join(' and ');
  // open on the bar that differs, with a few before it in sight
  useEffect(() => { const b = box.current, r = d.first === null ? null : (b?.children[d.first] as HTMLElement | undefined); if (b && r) b.scrollTop = r.offsetTop - b.offsetTop - 3 * 43; }, [d]);
  const cell = (x: Did, odd: boolean) => (x.did === 'open'
    ? <span>{Side(x.side)} {price(x.price)}<span style={{ marginLeft: 14, fontWeight: 600, color: tone(x.net) }}>{money(x.net, 0)}</span></span>
    : <span style={{ color: odd ? 'var(--tr)' : 'var(--mid)' }}>{x.did === 'closed' ? `Closed its ${side(x.side)}${how(x.why)}` : x.did === 'held' ? `Still ${side(x.side)}` : 'No trade'}</span>);
  const row = (r: Pair, i: number) => {
    const odd = !unsure && i === d.first;
    return (
      <div key={i} style={{ display: 'grid', gridTemplateColumns: COLS, alignItems: 'center', minHeight: 42, flex: 'none', padding: '0 20px', borderTop: '1px solid var(--ln)', fontSize: 14, fontWeight: odd ? 650 : undefined, background: odd ? 'color-mix(in srgb, var(--yel) 20%, transparent)' : undefined }}>
        <span>{dtime(r.t)}</span>{cell(r.a, odd)}{cell(r.b, odd)}
      </div>
    );
  };
  return (
    <>
      <div style={{ display: 'grid', gridTemplateColumns: COLS, alignItems: 'center', height: 42, flex: 'none', padding: '0 20px', fontSize: 13, color: 'var(--mid)', borderTop: d.candles ? '1px solid var(--ln)' : undefined }}><span>Bar, UTC</span><span>{who}</span><span>Truefill</span></div>
      <div ref={box} className="scroll" style={{ flex: 1, minHeight: 0, display: 'flex', flexDirection: 'column' }}>
        {d.rows.length ? d.rows.map(row) : <Note title="No trade on the days both know">{d.t0 > d.t1 ? 'The file and the test do not run over the same days.' : 'Neither has a trade on the days they share.'}</Note>}
      </div>
      <div style={{ flex: 'none', padding: '12px 20px 14px', borderTop: '1px solid var(--ln)', fontSize: 13, lineHeight: 1.5, color: 'var(--mid)' }}>
        The same means: opened on the same bar, on the same side. The prices may differ a little, because the two venues do.
        {d.rows.length ? ` Compared from ${dfull(d.t0)} to ${dfull(d.t1)}, the days both know.` : ''}{left ? ` Left out: ${left}.` : ''}{d.named ? '' : ' The file does not name its market.'}{d.before ? ` The first ${count(d.before)} are the same and not listed.` : ''}{d.after ? ` ${count(d.after)} more follow.` : ''}
      </div>
    </>
  );
}

function Shown({ d, onZone, busy }: { d: Answer; onZone: (z: number) => void; busy: boolean }) {
  const figure = trades(d.same);
  return (
    <div style={{ display: 'grid', gridTemplateColumns: '360px minmax(0,1fr)', gap: 8, flex: '1 0 auto', minHeight: 580, height: 0 }}>
      <div className="scroll" style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
        <div style={{ borderRadius: 12, padding: '20px 24px', background: 'var(--yel)', color: '#060708', flex: 'none' }}>
          <div style={{ fontWeight: 600, fontSize: 16 }}>The same for</div>
          <div style={{ fontSize: figure.length > 11 ? 48 : figure.length > 9 ? 58 : 68, fontWeight: 650, letterSpacing: '-.045em', lineHeight: 1, margin: '14px 0 16px', whiteSpace: 'nowrap' }}>{figure}</div>
          <div style={{ fontWeight: 600, fontSize: 14 }}>{d.off && d.known ? 'All are off by the same time' : doubt(d) ? 'Look at the clock before the bot' : d.first === null ? (d.same ? 'None differs' : 'Nothing to compare') : `Trade ${count(d.same + 1)} is the first that differs`}</div>
        </div>
        <First d={d} onZone={onZone} busy={busy} />
        <Facts d={d} />
        <Sums d={d} />
      </div>
      <Card style={{ borderRadius: 12 }}>
        {d.candles ? <div style={{ height: 252, flex: 'none' }}><Bars d={d} c={d.candles} /></div> : null}
        <Rows d={d} />
      </Card>
    </div>
  );
}

/** Which saved test to lay it beside. With one there is nothing to choose, unless the person asks for another. */
function Pick({ id, choose }: { id: string; choose: boolean }) {
  const o = useRpc<{ coin: string | null; from: number; to: number; other: number; tests: Saved[] }>('bring.tests', { id }, [id]);
  const only = !choose && o.data?.tests.length === 1 ? o.data.tests[0].id : null;
  useEffect(() => { if (only) go(`bring/${id}/beside?test=${only}`, true); }, [only, id]);
  if (o.error) return <Note title="That list is not here" tone="dn" action={<B2 to="bring">Bring a file</B2>}>{o.error.message}</Note>;
  if (!o.data || only) return <Card style={{ flex: 1, borderRadius: 12 }} />;
  const { coin, from, to, tests, other } = o.data, left = (x: ReactNode) => <span style={{ display: 'block', textAlign: 'left' }}>{x}</span>;
  if (!tests.length) return (
    <Card style={{ borderRadius: 12, minHeight: 300 }}>
      <Note title={coin ? `No saved test on ${coin} from ${dfull(from)} to ${dfull(to)}` : `No saved test from ${dfull(from)} to ${dfull(to)}`} action={<B2 kind="ink" icon="bot" to="bots">All bots</B2>}>
        Test your bot here on the same market, bars and days. {other ? `${count(other)} saved ${other === 1 ? 'test is' : 'tests are'} on another market or other days.` : ''}
      </Note>
    </Card>
  );
  return (
    <Card style={{ borderRadius: 12, flex: 1 }}>
      <div style={{ display: 'flex', alignItems: 'center', gap: 12, padding: '16px 20px 14px', flex: 'none', borderBottom: '1px solid var(--ln)' }}>
        <span style={{ fontSize: 24, fontWeight: 650, letterSpacing: '-.025em' }}>Which test?</span><Grow />
        {tests.some(holdsUnseen) ? <span style={{ fontSize: 13, color: 'var(--mid)' }}>Net profit is over all days, the unseen days too.</span> : null}
      </div>
      <div className="scroll" style={{ flex: 1 }}>
        <Table widths={[21, 19, 22, 11, 12, 15]} head={['Bot', left('Market'), left('Numbers'), 'Trades', 'Net profit', 'Tested']} onRow={(i) => go(`bring/${id}/beside?test=${tests[i].id}`)}
          rows={tests.map((t) => [
            <button key="b" type="button" onClick={(e) => { e.stopPropagation(); go(`bring/${id}/beside?test=${t.id}`); }} style={{ ...plain, textDecoration: 'none', fontWeight: 600 }}>{t.file.replace(/\.py$/, '')}</button>,
            left(<Named s={t.market.symbol} z={16}>{marketName(t.market)}</Named>), left(Object.entries(t.params ?? {}).map(([k, v]) => numText(v, { percent: !!t.percent?.includes(k) })).join(' / ')),
            count(t.n), <span key="n" style={{ color: tone(t.net), fontWeight: 600 }}>{money(t.net, 0)}</span>, dtime(t.t),
          ])} />
      </div>
    </Card>
  );
}

const Beside: Screen = ({ params, query }) => {
  const { id } = params, test = query.get('test');
  const [d, setD] = useState<Answer | null>(null), [err, setErr] = useState<string | null>(null), [busy, setBusy] = useState(false), [turn, setTurn] = useState(0);
  useEffect(() => {
    let live = true;
    setErr(null);
    if (!test) { setD(null); return; }
    rpc<Answer>('bring.beside', { id, test }).then((x) => { if (live) setD(x); }, (e: RpcError) => { if (live) { setD(null); setErr(e.message); } });
    return () => { live = false; };
  }, [id, test, turn]);
  // the clock belongs to the list, so its own screen reads it that way too
  const onZone = (z: number) => { setBusy(true); rpc('bring.set', { id, zone: z }).then(() => setTurn((n) => n + 1), (e: RpcError) => setErr(e.message)).finally(() => setBusy(false)); };
  return (
    <main className="scroll" style={{ flex: 1, padding: '24px max(24px, calc(50vw - 660px))', display: 'flex', flexDirection: 'column', gap: 14 }}>
      <div style={{ display: 'flex', alignItems: 'baseline', gap: 16, flex: 'none' }}>
        <h1 style={{ margin: 0, fontSize: 44, lineHeight: 1.1, fontWeight: 650, letterSpacing: '-.036em', whiteSpace: 'nowrap' }}>Two tests, trade by trade</h1>
        <Grow />{d && test ? <span style={{ fontSize: 14, color: 'var(--mid)', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{d.name || 'A list of trades'} and {d.bot}, {baseOf(d.market.symbol)} {tfName(d.market.tf)}</span> : null}
        {test ? <B2 to={`bring/${id}/beside?choose=1`}>Another test</B2> : null}<B2 to={`bring/${id}`}>Back to the list</B2>
      </div>
      {!test ? <Pick id={id} choose={query.get('choose') !== null} /> : err ? <Card style={{ borderRadius: 12, minHeight: 300 }}><Note title="These two can't be compared" tone="dn" action={<B2 to={`bring/${id}/beside?choose=1`}>Another test</B2>}>{err}</Note></Card> : d ? <Shown d={d} onZone={onZone} busy={busy} /> : null}
    </main>
  );
};
export default Beside;
