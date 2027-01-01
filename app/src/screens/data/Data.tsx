// Data: every market held on this Mac. The total size and what it is made of, then one row per market and
// timeframe (and the market's funding and perp figures) on a time line, with its gaps, how far behind it is, and the
// ways to bring it up to date or delete it. The host's `market.overview` is the whole screen; `market.jobs` says how
// far the downloads are while some run.
import { useCallback, useEffect, useRef, useState } from 'react';
import { GRID, useApp } from '../../app';
import { ago, bytes, dfull, dtime, recording, tfName } from '../../fmt';
import { A, go, seg } from '../../router';
import { rpc, RpcError, useEvents, useRpc } from '../../rpc';
import { B2, Card, Coin, Confirm, Icon, IconName, Named, Note, Sp } from '../../ui';
import { Imported, Item, Live, Meter, num, Overview, plural, Row, trouble, Venue } from './kit';
import { HERE } from '../../ui/os';

const COLS = '150px 90px 88px 88px minmax(0,1fr) 88px 68px 60px 74px 206px';
const KIND: Record<Row['kind'], [string, string]> = { candles: ['Candles', 'var(--up)'], funding: ['Funding', 'var(--low)'], perp: ['Perp figures', 'var(--mid)'], book: ['Order book', 'var(--tr)'] };
const SERIES: Record<string, string> = { oi: 'open interest', ls: 'long and short accounts', top: 'top traders', buy: 'taker buys', sell: 'taker sells', pr: 'premium', f2: 'funding on a second venue', c2: 'price on a second venue' };
export const gapPath = (r: { venue: string; symbol: string; tf?: string }) => `data/gap/${seg(r.venue)}/${seg(r.symbol)}/${seg(r.tf || '')}`;

/** The Data screen's answer, kept fresh: asked again when a download moves on, and the downloads' progress in between. */
function useData() {
  const o = useRpc<Overview>('market.overview');
  const [live, setLive] = useState<Live[] | null>(null);
  const reload = o.reload, rows = useRef<Row[]>([]), asked = useRef(0);
  // a line in the bell may be about a recording that stopped writing
  useEvents((e) => { if (e.kind === 'data' || e.kind === 'job' || e.kind === 'venue' || e.kind === 'notify') reload(); });
  useEffect(() => { if (o.data) { setLive(o.data.jobs); rows.current = o.data.rows; } }, [o.data]);
  const busy = !!live?.length;
  useEffect(() => {
    if (!busy) return;
    let stop = false, timer: ReturnType<typeof setTimeout>;
    const tick = async () => {
      try {
        const r = await rpc<{ jobs: Live[] }>('market.jobs');
        if (stop) return;
        setLive(r.jobs);
        // a market that is arriving for the first time has no row until the screen asks again
        const fresh = r.jobs.some((j) => j.items.some((i) => i.state === 'running' && i.done > 0 && !rows.current.some((x) => x.kind === 'candles' && x.venue === i.market.venue && x.symbol === i.market.symbol && x.tf === i.market.tf)));
        if (!r.jobs.length || (fresh && Date.now() - asked.current > 1500)) { asked.current = Date.now(); reload(); }
      } catch { /* the host is restarting: ask again */ }
      if (!stop) timer = setTimeout(tick, 300);
    };
    timer = setTimeout(tick, 300);
    return () => { stop = true; clearTimeout(timer); };
  }, [busy, reload]);
  return { o, live: live || [] };
}

/** The marks over the time line. The column is narrow in a small window: a mark that would touch the one before it is left out. */
function Marks({ axis }: { axis: Overview['axis'] }) {
  const box = useRef<HTMLSpanElement>(null), [w, setW] = useState(0);
  useEffect(() => { const el = box.current; if (!el) return; const ro = new ResizeObserver(() => setW(el.clientWidth)); ro.observe(el); setW(el.clientWidth); return () => ro.disconnect(); }, []);
  let free = 0;
  const fit = axis.ticks.map((t) => ({ ...t, x: ((t.t - axis.from) / (axis.to - axis.from)) * w })).filter((t) => {
    const need = t.label.length * 7.2;
    if (t.x < free || (free > 0 && t.x + need > w + 14)) return false;
    free = t.x + need + 8;
    return true;
  });
  return <span ref={box} style={{ position: 'relative', display: 'block', height: 18 }}>{w ? fit.map((t) => <span key={t.t} style={{ position: 'absolute', top: 0, left: t.x, whiteSpace: 'nowrap' }}>{t.label}</span>) : null}</span>;
}

function Line({ r, axis }: { r: Row; axis: Overview['axis'] }) {
  const x = (t: number) => ((t - axis.from) / (axis.to - axis.from)) * 100;
  return (
    <span style={{ position: 'relative', display: 'block', height: 16, background: 'var(--well)', borderRadius: 4, overflow: 'hidden' }}>
      <span style={{ position: 'absolute', top: 0, bottom: 0, left: `${x(r.first)}%`, width: `max(${x(r.end) - x(r.first)}%, 1.1%)`, background: KIND[r.kind][1], borderRadius: 4 }} />
      {(r.gaps || []).map(([a, b, empty], i) => <span key={i} style={{ position: 'absolute', top: 0, bottom: 0, left: `${x(a)}%`, width: `max(${x(b) - x(a)}%, 2px)`, background: empty ? 'var(--well)' : 'var(--dn)' }} />)}
    </span>
  );
}

function Status({ r, it }: { r: Row; it?: Item }) {
  if (it) return it.state === 'waiting' ? <Sp c="var(--mid)">Waiting</Sp> : <span style={{ display: 'flex', alignItems: 'center', gap: 9 }}><Meter share={it.share} />{Math.round(it.share * 100)}%</span>;
  if (r.kind === 'book' && !r.on) return <Sp c="var(--mid)">{r.live === false || r.own === false ? 'Past days' : 'Stopped'}</Sp>;
  if (r.kind === 'book') {
    const n = recording(r);
    return n.not ? <span title={n.title} style={{ textAlign: 'right', lineHeight: 1.25, fontWeight: 600, whiteSpace: 'nowrap', color: 'var(--dn)' }}>Not recording<span style={{ display: 'block', fontSize: 11.5, fontWeight: 500 }}>{n.not}</span></span>
      : <span title={n.title} style={{ display: 'flex', alignItems: 'center', gap: 7, fontWeight: 600, whiteSpace: 'nowrap' }}>{n.dot ? <span aria-hidden="true" style={{ width: 7, height: 7, borderRadius: 4, background: 'var(--tr)' }} /> : null}Recording</span>;
  }
  if (r.kind !== 'candles') return <Sp c="var(--mid)">Ready</Sp>;
  if (r.error) return <span title={r.error.message} style={{ color: 'var(--dn)', fontWeight: 600 }}>{r.error.code === 'offline' ? 'Not reached' : r.error.code === 'banned' ? 'Paused' : r.error.code === 'limited' ? 'Slowed down' : 'Failed'}</span>;
  // candles from a file: nothing can be asked for, so a gap is only told and the last bar is not behind
  if (r.venue === 'file') return r.gaps_n ? <A to={gapPath(r)} title="The file has no candles there" style={{ color: 'var(--mid)', whiteSpace: 'nowrap' }}>{plural(r.gaps_n, 'gap')} in the file</A> : <Sp c="var(--mid)">Ready</Sp>;
  if (r.gaps_open) return <A to={gapPath(r)} style={{ display: 'inline-flex', alignItems: 'center', gap: 7, height: 28, padding: '0 11px', borderRadius: 8, background: 'var(--dn)', color: 'var(--inkon)', fontWeight: 650, fontSize: 13, whiteSpace: 'nowrap' }}><Icon n="warn" s={14} w={2} />Fix {plural(r.gaps_open, 'gap')}</A>;
  if (r.gaps_n) return <A to={gapPath(r)} title="The venue has no candles there" style={{ color: 'var(--mid)', whiteSpace: 'nowrap' }}>{plural(r.gaps_n, 'empty gap')}</A>;
  if (r.behind) return <Sp>{plural(r.behind, 'bar')} behind</Sp>;
  return <Sp c="var(--mid)">Ready</Sp>;
}

const Tool = ({ icon, label, onClick }: { icon: IconName; label: string; onClick: () => void }) => (
  <button type="button" aria-label={label} title={label} onClick={onClick} style={{ width: 30, height: 30, borderRadius: 8, display: 'grid', placeItems: 'center', background: 'var(--rai)', color: 'var(--mid)', border: 0, padding: 0, flex: 'none' }}><Icon n={icon} s={14} /></button>
);

/** What a venue that does not answer (or blocked this computer) gets said about it, above the table. */
function VenueLine({ v, onRetry }: { v: Venue; onRetry: () => void }) {
  const banned = v.state === 'banned';
  return (
    <div role="status" style={{ display: 'flex', alignItems: 'center', gap: 12, minHeight: 44, padding: '6px 12px 6px 20px', fontSize: 14 }}>
      <Icon n="warn" s={17} c="var(--dn)" w={1.8} />
      <span style={{ fontWeight: 650, whiteSpace: 'nowrap' }}>{trouble(v.name, { code: v.state, detail: { until_ms: v.banned_until ?? undefined } })}</span>
      <span style={{ color: 'var(--mid)', minWidth: 0, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }} title={v.why || undefined}>{banned ? `Nothing is asked of it until then. What is on ${HERE} stays.` : `What is on ${HERE} stays. ${v.state === 'region' ? '' : v.why || ''}`}</span>
      <span style={{ flex: 1 }} />
      {banned ? null : <B2 onClick={onRetry} h={32}>Try again</B2>}
    </div>
  );
}

/** The Data screen without its route: the Add data and gap sheets lie over it. */
export function DataBody() {
  const { state, set } = useApp();
  const { o, live } = useData();
  const [del, setDel] = useState<Row | null>(null), [err, setErr] = useState<string | null>(null), [copied, setCopied] = useState(false);
  // "Import CSV": the file is read here and its text handed to the host, which says what it found (`cmd/import.rs`)
  const pick = useRef<HTMLInputElement>(null), [got, setGot] = useState<Imported | null>(null), [reading, setReading] = useState(false);
  const bring = async (f: File | undefined) => {
    if (!f) return;
    setErr(null); setGot(null); setReading(true);
    try { setGot(await rpc<Imported>('market.import', { name: f.name, text: await f.text() })); } catch (e) { setErr((e as RpcError).message || 'The file could not be read.'); }
    setReading(false); o.reload();
  };
  const csv = <>
    <input ref={pick} type="file" accept=".csv,.txt,.tsv,text/csv,text/plain" aria-label="A CSV of candles" style={{ display: 'none' }} onChange={(e) => { const f = e.target.files?.[0]; e.target.value = ''; void bring(f); }} />
    <B2 icon="file" h={42} style={{ borderRadius: 10 }} disabled={reading} onClick={() => pick.current?.click()} title="Candles from a file of your own: time, open, high, low, close, volume">{reading ? 'Reading' : 'Import CSV'}</B2>
  </>;
  const d = o.data;
  const act = useCallback(async (cmd: string, args: Record<string, unknown>) => {
    setErr(null);
    try { const r = await rpc<any>(cmd, args); o.reload(); return r; } catch (e) { setErr((e as RpcError).message); o.reload(); return null; }
  }, [o.reload]);
  if (!d) return o.error ? <Note title="The data folder could not be read" tone="dn" action={<B2 onClick={o.reload}>Try again</B2>}>{o.error.message}</Note> : <main style={{ ...GRID, gridTemplateRows: '149px minmax(0,1fr)' }}><Card /><Card /></main>;

  const itemOf = (r: Row) => { for (const j of live) { const it = j.items.find((i) => (i.state === 'waiting' || i.state === 'running') && r.kind === 'candles' && i.market.venue === r.venue && i.market.symbol === r.symbol && i.market.tf === r.tf); if (it) return it; } };
  const candles = d.rows.filter((r) => r.kind === 'candles');
  // a market on its way that holds nothing yet has no row of its own: it is listed after the others until it has one
  const coming = live.flatMap((j) => j.items.filter((i) => (i.state === 'waiting' || i.state === 'running') && !candles.some((r) => r.venue === i.market.venue && r.symbol === i.market.symbol && r.tf === i.market.tf)));
  const sick = d.venues.filter((v) => v.state === 'offline' || v.state === 'banned' || v.state === 'region');
  const open = (r: Row) => { void set({ market: { venue: r.venue, symbol: r.symbol, tf: r.tf } }).then(() => go('')); };
  const copy = () => { void navigator.clipboard?.writeText(d.folder).then(() => { setCopied(true); setTimeout(() => setCopied(false), 1500); }, () => {}); };
  const folder = (
    <span style={{ display: 'flex', alignItems: 'center', gap: 8, fontSize: 12.5, color: 'var(--low)', minWidth: 0 }}>
      <Icon n="fold" s={14} />
      <span className="sel" title={d.folder} style={{ minWidth: 0, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', direction: 'rtl', textAlign: 'left' }}>{'‎' + d.folder}</span>
      <button type="button" aria-label="Copy the folder's path" title="Copy the path" onClick={copy} style={{ display: 'grid', placeItems: 'center', width: 22, height: 22, border: 0, borderRadius: 6, background: 'transparent', color: copied ? 'var(--up)' : 'var(--low)', padding: 0, flex: 'none' }}><Icon n={copied ? 'check' : 'copy'} s={14} /></button>
    </span>
  );
  const notices = sick.length || err || got ? (
    <Card style={{ flex: 'none' }}>
      {got ? (
        <div role="status" style={{ display: 'flex', alignItems: 'center', gap: 12, minHeight: 44, padding: '6px 12px 6px 20px', fontSize: 14 }}>
          <Icon n="check" s={17} c="var(--up)" w={1.8} />
          <span style={{ minWidth: 0 }}>
            <b style={{ fontWeight: 650 }}><Named s={got.market.symbol} z={16}>{got.market.symbol} {tfName(got.tf)}</Named></b>: {plural(got.bars, 'bar')}, {dfull(got.first)} to {dfull(got.last)}.
            {got.skipped ? ` ${plural(got.skipped, 'line')} skipped${got.first_bad ? ` (${got.first_bad.line ? `line ${got.first_bad.line}: ` : ''}${got.first_bad.why})` : ''}.` : ''}
            {got.repeated ? ` ${plural(got.repeated, 'line')} had the time of another line${got.changed ? `, ${num(got.changed)} with other prices` : ''}: the later line counts.${got.changed ? ' A file holds one market.' : ''}` : ''}
            {got.gaps ? ` ${plural(got.missing, 'bar')} missing in ${plural(got.gaps, 'gap')}.` : ''}
            <span style={{ color: 'var(--mid)' }}> A file has no funding: a test here holds a position for free.</span>
          </span>
          <span style={{ flex: 1 }} />
          <B2 kind="ghost" h={32} onClick={() => { const m = got.market; setGot(null); void set({ market: m }).then(() => go('')); }}>Open the chart</B2>
          <B2 kind="ghost" h={32} onClick={() => setGot(null)}>Dismiss</B2>
        </div>
      ) : null}
      {sick.map((v) => <VenueLine key={v.id} v={v} onRetry={() => { void rpc('market.list', { venue: v.id, refresh: true }).catch(() => {}).then(() => o.reload()); }} />)}
      {err ? <div role="alert" style={{ display: 'flex', alignItems: 'center', gap: 12, minHeight: 44, padding: '6px 12px 6px 20px', fontSize: 14 }}><Icon n="warn" s={17} c="var(--dn)" w={1.8} /><span style={{ minWidth: 0 }}>{err}</span><span style={{ flex: 1 }} /><B2 kind="ghost" h={32} onClick={() => setErr(null)}>Dismiss</B2></div> : null}
    </Card>
  ) : null;

  if (!d.rows.length && !coming.length) {
    return (
      <main style={{ ...GRID, display: 'flex', flexDirection: 'column' }}>
        {notices}
        <Card style={{ flex: 1 }}>
          <Note title={`No market is on ${HERE} yet`} action={<>{csv}<B2 kind="main" icon="plus" to="data/add" h={42} style={{ borderRadius: 10 }}>Add data</B2></>}>Download candles from Lighter, Hyperliquid, Binance, OKX or Kuru, with their funding where they have it. They are kept in this folder.<span style={{ display: 'flex', justifyContent: 'center', marginTop: 10 }}>{folder}</span></Note>
        </Card>
      </main>
    );
  }

  const last = !!del && candles.filter((r) => r.venue === del.venue && r.symbol === del.symbol).length === 1;
  return (
    <main style={{ ...GRID, display: 'flex', flexDirection: 'column' }}>
      <Card style={{ flex: 'none' }}>
        <div style={{ display: 'flex', alignItems: 'flex-end', gap: 40, padding: '18px 20px 20px' }}>
          <div style={{ fontSize: 104, lineHeight: 0.88, fontWeight: 650, letterSpacing: '-.055em', whiteSpace: 'nowrap' }}>{bytes(d.bytes)}</div>
          <div style={{ flex: 1, minWidth: 0, display: 'flex', flexDirection: 'column', gap: 11 }}>
            <div style={{ display: 'flex', gap: 3, height: 22 }}>{d.kinds.filter((k) => k.bytes > 0).map((k) => <span key={k.kind} style={{ width: `${Math.max(0.5, k.share * 100)}%`, background: KIND[k.kind][1], borderRadius: 5 }} />)}</div>
            <div style={{ display: 'flex', flexWrap: 'wrap', columnGap: 24, rowGap: 4, fontSize: 14, whiteSpace: 'nowrap' }}>{d.kinds.filter((k) => k.bytes > 0).map((k) => <span key={k.kind} style={{ display: 'flex', alignItems: 'center', gap: 8 }}><span style={{ width: 11, height: 11, borderRadius: 3, background: KIND[k.kind][1] }} />{KIND[k.kind][0]}<span style={{ color: 'var(--mid)' }}>{bytes(k.bytes)}</span></span>)}</div>
            {folder}
          </div>
          <div style={{ display: 'flex', gap: 8 }}>
            {live.length ? <B2 icon="stop" h={42} style={{ borderRadius: 10 }} onClick={() => void act('market.stop', {})}>Stop</B2>
              : <B2 icon="down2" h={42} style={{ borderRadius: 10 }} onClick={() => void act('market.update', { all: true })}>Bring all up to date</B2>}
            {csv}
            <B2 kind="main" icon="plus" to="data/add" h={42} style={{ borderRadius: 10, padding: '0 20px' }}>Add data</B2>
          </div>
        </div>
      </Card>
      {notices}
      <Card style={{ flex: 1 }}>
        <div style={{ display: 'grid', gridTemplateColumns: COLS, gap: 16, alignItems: 'center', height: 36, flex: 'none', padding: '0 20px', fontSize: 12.5, color: 'var(--low)' }}>
          <span>Market</span><span>Venue</span><span>Data</span><span>From</span>
          <Marks axis={d.axis} />
          <span>To</span><span style={{ textAlign: 'right' }}>Bars</span><span style={{ textAlign: 'right' }}>Size</span><span>Updated</span><span />
        </div>
        <div className="scroll" style={{ flex: 1 }}>
          {d.rows.map((r) => {
            const it = itemOf(r), m = { venue: r.venue, symbol: r.symbol, tf: r.tf };
            const name = <><Coin s={r.symbol} z={26} /><span style={{ overflow: 'hidden', textOverflow: 'ellipsis' }}>{r.name}</span></>;
            const big = { display: 'flex', alignItems: 'center', gap: 11, fontSize: 17, fontWeight: 650, letterSpacing: '-.02em', minWidth: 0, whiteSpace: 'nowrap' } as const;
            return (
              <div key={`${r.venue}/${r.symbol}/${r.kind}/${r.tf || ''}`} style={{ display: 'grid', gridTemplateColumns: COLS, gap: 16, alignItems: 'center', height: 57, boxSizing: 'border-box', padding: '0 20px', borderTop: '1px solid var(--grid)', fontSize: 14 }}>
                {r.kind === 'candles' ? <button type="button" title="Open on the chart" onClick={() => open(r)} style={{ ...big, border: 0, background: 'transparent', padding: 0, color: 'var(--ink)', textAlign: 'left' }}>{name}</button> : <span style={big}>{name}</span>}
                <span style={{ color: 'var(--mid)' }}>{r.venue_name}</span>
                <span title={r.series ? r.series.map((k) => SERIES[k] || k).join(', ') : undefined} style={{ whiteSpace: 'nowrap' }}>{r.kind === 'candles' ? `${tfName(r.tf!)} candles` : KIND[r.kind][0]}</span>
                <span style={{ color: 'var(--mid)', whiteSpace: 'nowrap' }}>{dfull(r.first)}</span>
                <Line r={r} axis={d.axis} />
                <span style={{ color: 'var(--mid)', whiteSpace: 'nowrap' }} title={dtime(r.last) + ' UTC'}>{dfull(r.last)}</span>
                <span style={{ textAlign: 'right' }}>{r.kind === 'candles' ? num(r.bars!) : ''}</span>
                <span style={{ textAlign: 'right', fontWeight: 600, whiteSpace: 'nowrap' }}>{bytes(r.bytes)}</span>
                <span style={{ color: 'var(--mid)', whiteSpace: 'nowrap' }} title={r.updated_ms ? dtime(r.updated_ms) + ' UTC' : undefined}>{r.updated_ms ? ago(r.updated_ms, Math.max(d.now, r.updated_ms)) : ''}</span>
                <span style={{ display: 'flex', justifyContent: 'flex-end', alignItems: 'center', gap: 6, minWidth: 0 }}>
                  <Status r={r} it={it} />
                  <span style={{ display: 'flex', gap: 6, width: 66, justifyContent: 'flex-end', marginLeft: 6, flex: 'none' }}>
                    {r.kind === 'book' ? <>
                      {r.live === false ? null : <Tool icon={r.on ? 'stop' : 'play'} label={r.on ? `Stop recording ${r.name}'s order book` : `Record ${r.name}'s order book`} onClick={() => void act('live.record', { market: m, on: !r.on })} />}
                      <Tool icon="trash" label={`Delete the order book recording of ${r.name}`} onClick={() => setDel(r)} />
                    </> : r.kind !== 'candles' ? null : it ? <Tool icon="stop" label={`Stop the download of ${r.name} ${tfName(r.tf!)}`} onClick={() => void act('market.stop', { market: m })} /> : <>
                      {r.venue === 'file' ? null : <Tool icon="down2" label={`Bring ${r.name} ${tfName(r.tf!)} up to date`} onClick={() => void act('market.update', { market: m })} />}
                      <Tool icon="trash" label={`Delete ${r.name} ${tfName(r.tf!)}`} onClick={() => setDel(r)} />
                    </>}
                  </span>
                </span>
              </div>
            );
          })}
          {coming.map((it) => (
            <div key={`coming/${it.market.venue}/${it.market.symbol}/${it.market.tf}`} style={{ display: 'grid', gridTemplateColumns: COLS, gap: 16, alignItems: 'center', height: 57, boxSizing: 'border-box', padding: '0 20px', borderTop: '1px solid var(--grid)', fontSize: 14 }}>
              <span style={{ display: 'flex', alignItems: 'center', gap: 11, fontSize: 17, fontWeight: 650, letterSpacing: '-.02em', minWidth: 0, whiteSpace: 'nowrap' }}><Coin s={it.market.symbol} z={26} /><span style={{ overflow: 'hidden', textOverflow: 'ellipsis' }}>{it.name || it.market.symbol}</span></span>
              <span style={{ color: 'var(--mid)' }}>{it.venue_name}</span>
              <span style={{ whiteSpace: 'nowrap' }}>{tfName(it.market.tf)} candles</span>
              <span />
              <span style={{ display: 'block', height: 16, background: 'var(--well)', borderRadius: 4 }} />
              <span /><span /><span /><span />
              <span style={{ display: 'flex', justifyContent: 'flex-end', alignItems: 'center', gap: 6, minWidth: 0 }}>
                {it.state === 'waiting' ? <Sp c="var(--mid)">Waiting</Sp> : <span style={{ display: 'flex', alignItems: 'center', gap: 9 }}><Meter share={it.share} />{Math.round(it.share * 100)}%</span>}
                <span style={{ display: 'flex', gap: 6, width: 66, justifyContent: 'flex-end', marginLeft: 6, flex: 'none' }}><Tool icon="stop" label={`Stop the download of ${it.name || it.market.symbol} ${tfName(it.market.tf)}`} onClick={() => void act('market.stop', { market: it.market })} /></span>
              </span>
            </div>
          ))}
        </div>
      </Card>
      {del && del.kind === 'book' ? (
        <Confirm title={`Delete the order book recording of ${del.name}?`} yes="Delete" onNo={() => setDel(null)} onYes={async () => { await act('live.remove', { market: { venue: del.venue, symbol: del.symbol } }); setDel(null); }}>
          {bytes(del.bytes)} of the order book on {del.venue_name} from {dtime(del.first)} to {dtime(del.last)} UTC leave {HERE}.{del.on ? ' Recording stops.' : ''} A true fill check reads this recording.
        </Confirm>
      ) : del ? (
        <Confirm title={`Delete ${del.name} ${tfName(del.tf!)}?`} yes="Delete" onNo={() => setDel(null)} onYes={async () => { await act('market.remove', { market: { venue: del.venue, symbol: del.symbol, tf: del.tf } }); setDel(null); }}>
          {num(del.bars!)} bars from {dfull(del.first)} to {dfull(del.last)} on {del.venue_name} leave {HERE}.{last ? ` It is the only timeframe of ${del.name} here, so its funding and perp figures go too.` : ''}
          {state.settings.market.venue === del.venue && state.settings.market.symbol === del.symbol && state.settings.market.tf === del.tf ? ' The chart is open on it.' : ''}
        </Confirm>
      ) : null}
    </main>
  );
}

export default function Data() { return <DataBody />; }
