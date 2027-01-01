// Add data: a sheet over the Data screen. Pick a venue, its markets, the timeframes and how far back; the host says
// what that comes to (`market.plan`), then downloads it as one job (`market.download`) whose progress is shown per
// market and timeframe. When it is done the chart opens on what arrived. With `bot=` in the address (True fill sends a
// bot here whose own venue has no past order books) the bot moves to that market and is tested on it.
import { useEffect, useRef, useState } from 'react';
import { useApp } from '../../app';
import { botPath } from '../../bot';
import { bytes, dfull, dtime, parseDay, tfName } from '../../fmt';
import { go, Params } from '../../router';
import { Market, rpc, RpcError, useRpc } from '../../rpc';
import { B2, Coin, Icon, Note, useDebounced } from '../../ui';
import { DataBody } from './Data';
import { about, Close, Item, itemText, Live, Meter, num, Opt, plural, Problem, Sheet, trouble, useDownload, Venue } from './kit';
import { HERE } from '../../ui/os';

type Listed = { venue: string; symbol: string; name: string; price: number | null; volume_24h: number | null; held: string[] };
type List = { venue: string; t: number; fresh: boolean; why: string | null; problem: Problem | null; banned_until: number | null; markets: Listed[] };
type Plan = {
  venue: string; venue_name: string; markets: number; bars: number; held: number; bars_new: number; requests: number; seconds: number; bytes: number;
  items: { held: number }[]; cut: { tf: string; bars: number; from: number; days: number | null }[]; open_ended: boolean; banned_until: number | null; free: number | null;
};
type Len = '3m' | '1y' | 'all' | 'own';
const LEN: [Len, string][] = [['3m', '3 months'], ['1y', '1 year'], ['all', 'Everything'], ['own', 'Dates']];
const DAY = 86_400_000;

/** A day of the range, typed: "18 Nov 2025" or "2025-11-18". What can not be read puts the day back; a day on the
 *  wrong side of the other one moves the other one, keeping the range as long as it was. */
function Day({ label, value, onDay }: { label: string; value: number; onDay: (t: number) => boolean }) {
  const shown = dfull(value), [text, setText] = useState(shown), [bad, setBad] = useState(false);
  useEffect(() => { setText(shown); }, [shown]);
  const done = () => {
    if (text.trim() === shown) return;
    const d = parseDay(text);
    if (d === null || !onDay(d)) { setBad(true); setText(shown); setTimeout(() => setBad(false), 900); } else setText(dfull(d));
  };
  return (
    <label style={{ display: 'flex', alignItems: 'center', gap: 10, flex: 1, minWidth: 0, fontSize: 14, color: 'var(--mid)' }}>
      {label}
      <input aria-label={label} value={text} spellCheck={false} autoComplete="off" title="A day, like 18 Nov 2025 or 2025-11-18" onChange={(e) => setText(e.target.value)} onBlur={done}
        onKeyDown={(e) => { if (e.key === 'Enter') e.currentTarget.blur(); else if (e.key === 'Escape') setText(shown); }}
        style={{ height: 42, boxSizing: 'border-box', flex: 1, minWidth: 0, border: `1px solid ${bad ? 'var(--dn)' : 'var(--ln)'}`, borderRadius: 10, background: 'var(--well)', color: 'var(--ink)', font: '600 15px/1 var(--font)', padding: '0 14px', outline: 'none' }} />
    </label>
  );
}
const SHOWN = 12;

/** How far back a venue serves a timeframe, in words: "3.5 days", "208 days", "13 years". */
function reachText(ms: number) { const d = ms / 86_400_000; return d < 10 ? `${+d.toFixed(1)} days` : d < 1000 ? `${Math.round(d)} days` : `${Math.round(d / 365)} years`; }
/** What a venue's symbol adds to the coin's name: `USDT` of `SOLUSDT`. */
/** What a venue's symbol says besides the coin: SOLUSDT -> USDT, SOL-USDT-SWAP -> USDT (every market here is a perpetual). */
function rest(m: Listed) { const s = m.symbol.replace(/-SWAP$/i, ''); return s !== m.name && s.startsWith(m.name) ? s.slice(m.name.length).replace(/^[-_/:]/, '') : s !== m.name ? s : ''; }

export default function Add({ query }: { params: Params; query: URLSearchParams }) {
  const { set, venues: vs, reload: reloadApp } = useApp();
  const venues = vs as unknown as Venue[];
  const [venue, setVenue] = useState(() => (venues.some((v) => v.id === query.get('venue')) ? query.get('venue')! : venues[0]?.id || 'lighter'));
  const [q, setQ] = useState('');
  const [picked, setPicked] = useState<string[]>(() => (query.get('symbol') ? [query.get('symbol')!] : []));
  const [tfs, setTfs] = useState<string[]>(() => [query.get('tf') || '1h']);
  const [len, setLen] = useState<Len>('1y');
  const [again, setAgain] = useState<List | null>(null), [asking, setAsking] = useState(false);
  const v = venues.find((x) => x.id === venue);

  // a venue found to be away while its list is still waited for: asked again, the list kept on this Mac answers at once
  const away = v?.state === 'offline';
  const asked = useRpc<List>('market.list', { venue }, [venue, away]);
  const list = again && again.venue === venue ? again : asked.data && asked.data.venue === venue ? asked.data : null;
  // the days typed under "Dates": the last 30 until changed; the last day counts whole
  const [own, setOwn] = useState(() => { const today = Math.floor(Date.now() / DAY) * DAY; return { from: today - 30 * DAY, to: today }; });
  const how = len === 'all' ? { all: true } : len === 'own' ? { from: own.from, to: own.to + DAY - 1 } : { days: len === '3m' ? 91 : 365 };
  const want = JSON.stringify([venue, picked, tfs, len, len === 'own' ? own : 0]), settled = useDebounced(want, 140);
  const plan = useRpc<Plan>(picked.length && tfs.length ? 'market.plan' : null, { venue, symbols: picked, tfs, ...how }, [settled]);
  const p = plan.data && settled === want && picked.length && tfs.length ? plan.data : null;
  // nothing of a market is here yet: how old it is comes with its candles, so the figures are the most there can be
  const most = !!p && (p.open_ended || p.items.some((x) => !x.held));
  // when a download ends, what is here has changed: the tiles and the estimate are asked for again
  const dl = useDownload(() => { asked.reload(); plan.reload(); void reloadApp(); });

  // a download this sheet started before it was closed is still running: show it again
  const found = useRef(false);
  useEffect(() => {
    if (found.current) return;
    found.current = true;
    rpc<{ jobs: Live[] }>('market.jobs').then((r) => { const j = r.jobs.find((x) => x.why === 'add'); if (j) { setVenue(j.venue); void dl.watch(j.id); } }, () => {});
  }, [dl]);

  const pickVenue = (id: string) => {
    if (id === venue) return;
    const next = venues.find((x) => x.id === id);
    setVenue(id); setPicked([]); setQ(''); setAgain(null);
    setTfs((t) => { const keep = t.filter((x) => next?.timeframes.includes(x)); return keep.length ? keep : ['1h']; });
  };
  const retry = async () => {
    setAsking(true);
    try { setAgain(await rpc<List>('market.list', { venue, refresh: true })); } catch { asked.reload(); }
    setAsking(false);
    void reloadApp();
  };
  const toggle = <T,>(list: T[], x: T) => (list.includes(x) ? list.filter((y) => y !== x) : [...list, x]);
  const bot = query.get('bot'), [why, setWhy] = useState<string | null>(null);
  const close = () => go(bot ? botPath(bot, 'fill') : 'data');
  // opened from a bot's True fill: the form says what the candles are for
  const title = <span style={{ fontSize: 28, fontWeight: 650, letterSpacing: '-.035em', maxWidth: 340, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{bot ? `Candles for ${bot.replace(/\.py$/, '')}` : 'Add data'}</span>;
  const testOn = async (file: string, m: Market) => { setWhy(null); try { await rpc('bots.meta', { file, market: m }); go(botPath(file, 'report')); } catch (e) { setWhy((e as RpcError).message); } };

  const all = list?.markets || [], ql = q.trim().toLowerCase();
  const shown = (ql ? all.filter((m) => m.symbol.toLowerCase().includes(ql) || m.name.toLowerCase().includes(ql)) : [...all.filter((m) => picked.includes(m.symbol)), ...all.filter((m) => !picked.includes(m.symbol))]).slice(0, SHOWN);
  const nameOf = (symbol: string) => all.find((m) => m.symbol === symbol)?.name || symbol;
  const ban = list?.banned_until || p?.banned_until || v?.banned_until || (dl.error?.code === 'banned' ? dl.error.detail && (dl.error.detail as any).until_ms : null) || null;
  const lost = !ban && list?.problem ? list.problem : null;

  const job = dl.job;
  if (job) {
    const pr = job.progress, items: Item[] = job.result?.items || pr?.items || [], running = job.state === 'running';
    const got = job.result?.bars_new ?? pr?.bars_new ?? 0;
    const first = items.find((i) => (i.bars || 0) > 0 && i.state !== 'waiting' && i.state !== 'running');
    const openChart = (m: Market) => { void set({ market: m }).then(() => go('')); };
    return (
      <>
        <DataBody />
        <Sheet w={820} top={76} label="Add data" onClose={close}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 14, padding: '18px 18px 14px 24px' }}>
            {title}
            <span style={{ fontSize: 14, color: 'var(--mid)', marginLeft: 8 }}>{v?.name}</span>
            <span style={{ flex: 1 }} /><Close />
          </div>
          <div className="scroll" style={{ padding: '0 24px 8px', maxHeight: 372 }}>
            {items.map((it) => {
              const ended = !running && (it.bars || 0) > 0;
              const name = <><Coin s={it.market.symbol} z={24} /><span style={{ fontSize: 17, fontWeight: 650, letterSpacing: '-.02em' }}>{nameOf(it.market.symbol)}</span><span style={{ color: 'var(--mid)' }}>{tfName(it.market.tf)}</span></>;
              const box = { display: 'flex', alignItems: 'center', gap: 10, minWidth: 0, whiteSpace: 'nowrap' } as const;
              return (
                <div key={it.market.symbol + it.market.tf} style={{ display: 'grid', gridTemplateColumns: '200px minmax(0,1fr) 250px', gap: 16, alignItems: 'center', height: 52, borderTop: '1px solid var(--grid)', fontSize: 14 }}>
                  {ended ? <button type="button" title="Open on the chart" onClick={() => openChart(it.market)} style={{ ...box, border: 0, background: 'transparent', padding: 0, color: 'var(--ink)', textAlign: 'left' }}>{name}</button> : <span style={box}>{name}</span>}
                  <Meter share={it.state === 'done' ? 1 : it.share} w="100%" />
                  <span title={it.error?.message} style={{ display: 'flex', alignItems: 'center', justifyContent: 'flex-end', gap: 7, minWidth: 0, color: it.state === 'failed' ? 'var(--dn)' : it.state === 'waiting' ? 'var(--mid)' : 'var(--ink)' }}>
                    {it.state === 'done' ? <Icon n="check" s={14} c="var(--up)" w={2.2} /> : null}
                    <span style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{it.state === 'failed' && it.error ? trouble(v?.name || 'The venue', it.error) : itemText(it)}</span>
                  </span>
                </div>
              );
            })}
          </div>
          {job.state === 'failed' && job.error ? <div role="alert" style={{ padding: '4px 24px 14px', fontSize: 13.5, color: 'var(--mid)', lineHeight: 1.45 }}>{job.error.message}</div> : null}
          {why ? <div role="alert" style={{ padding: '4px 24px 14px', fontSize: 13.5, color: 'var(--dn)', lineHeight: 1.45 }}>{why}</div> : null}
          <div style={{ display: 'flex', alignItems: 'center', gap: 14, padding: '14px 20px 16px 24px', borderTop: '1px solid var(--ln)' }}>
            <span style={{ fontSize: 48, lineHeight: 1, fontWeight: 650, letterSpacing: '-.036em', whiteSpace: 'nowrap' }}>{running ? `${Math.round((pr?.share || 0) * 100)}%` : num(got)}</span>
            <span style={{ fontSize: 14, color: job.state === 'failed' ? 'var(--dn)' : 'var(--mid)', minWidth: 0 }}>
              {running ? (pr?.phase === 'waiting' ? `Waiting for ${plural(pr.ahead || 1, 'other download')} on ${v?.name}` : pr && pr.left_s !== null ? `${about(pr.left_s)} left` : 'Starting')
                : job.state === 'done' ? `new ${got === 1 ? 'bar' : 'bars'} on ${HERE}` : job.state === 'cancelled' ? `new ${got === 1 ? 'bar' : 'bars'} kept, the download was stopped` : (got ? `new ${got === 1 ? 'bar' : 'bars'} kept. ` : '') + trouble(v?.name || 'The venue', job.error || { code: 'failed' })}
            </span>
            <span style={{ flex: 1 }} />
            {running ? <B2 icon="stop" h={50} style={{ fontSize: 17, borderRadius: 11, padding: '0 28px' }} onClick={dl.stop}>Stop</B2> : <>
              <B2 h={50} style={{ fontSize: 16, borderRadius: 11 }} onClick={dl.clear}>{job.state === 'done' ? 'Add more' : 'Back'}</B2>
              {first && bot ? <B2 kind="main" icon="flask" h={50} style={{ fontSize: 17, borderRadius: 11, padding: '0 28px' }} onClick={() => void testOn(bot, first.market)}>Test the bot on it</B2>
                : first ? <B2 kind="main" icon="chart" h={50} style={{ fontSize: 17, borderRadius: 11, padding: '0 28px' }} onClick={() => openChart(first.market)}>Open the chart</B2> : null}
            </>}
          </div>
        </Sheet>
      </>
    );
  }

  const tile = { height: 88, flexDirection: 'column', alignItems: 'flex-start', justifyContent: 'space-between', padding: 14, borderRadius: 14 } as const;
  return (
    <>
      <DataBody />
      <Sheet w={820} top={76} label="Add data" onClose={close}>
        <div style={{ display: 'flex', alignItems: 'center', gap: 14, padding: '18px 18px 14px 24px' }}>
          {title}
          <div role="group" aria-label="Venue" style={{ display: 'flex', gap: 2, marginLeft: 8 }}>{venues.map((x) => <Opt key={x.id} on={x.id === venue} onClick={() => pickVenue(x.id)} off="none" fg="mid" style={{ height: 34 }}>{x.name}</Opt>)}</div>
          <span style={{ flex: 1 }} /><Close />
        </div>
        <div style={{ padding: '0 24px 16px' }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 10, height: 46, borderRadius: 11, background: 'var(--rai)', padding: '0 14px', color: 'var(--low)', marginBottom: 8 }}>
            <Icon n="search" s={17} />
            <input autoFocus aria-label="Search markets" placeholder="Search markets" value={q} spellCheck={false} autoComplete="off" onChange={(e) => setQ(e.target.value)} style={{ flex: 1, minWidth: 0, border: 0, outline: 0, background: 'transparent', color: 'var(--ink)', font: '500 16px/1 var(--font)' }} />
            {list ? <span style={{ fontSize: 13 }}>{plural(all.length, 'market')}</span> : null}
          </div>
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(6,minmax(0,1fr))', gridAutoRows: 88, gap: 8, height: 184 }}>
            {!list ? (asked.error ? (
              <div style={{ gridColumn: '1 / -1', gridRow: '1 / 3', display: 'flex' }}><Note title={trouble(v?.name || 'The venue', asked.error)} action={<B2 onClick={() => void retry()} disabled={asking}>Try again</B2>}>{asked.error.message}</Note></div>
            ) : Array.from({ length: SHOWN }, (_, i) => <span key={i} style={{ borderRadius: 14, background: 'var(--rai)', opacity: 0.5 }} />)) : shown.length ? shown.map((m) => {
              const on = picked.includes(m.symbol), more = rest(m);
              return (
                <Opt key={m.symbol} on={on} onc="yel" onClick={() => setPicked((s) => toggle(s, m.symbol))} title={`${m.symbol}, ${v?.name}`} style={tile}>
                  <span style={{ display: 'flex', width: '100%', alignItems: 'flex-start', justifyContent: 'space-between' }}><Coin s={m.symbol} z={30} />{m.held.length ? <span title={`On ${HERE}`} style={{ fontSize: 12, fontWeight: 600, opacity: 0.75, whiteSpace: 'nowrap' }}>{m.held.map(tfName).join(' ')}</span> : null}</span>
                  <span style={{ display: 'flex', width: '100%', alignItems: 'baseline', justifyContent: 'space-between', gap: 6 }}>
                    <span style={{ fontSize: 18, fontWeight: 650, letterSpacing: '-.02em', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{m.name}</span>
                    {more ? <span style={{ fontSize: 12.5, fontWeight: 500, opacity: 0.75 }}>{more}</span> : null}
                  </span>
                </Opt>
              );
            }) : <div style={{ gridColumn: '1 / -1', gridRow: '1 / 3', display: 'grid', placeItems: 'center', color: 'var(--mid)', fontSize: 14 }}>No market on {v?.name} matches “{q.trim()}”</div>}
          </div>
        </div>
        <div role="group" aria-label="Timeframes" style={{ display: 'flex', gap: 8, padding: '0 24px 8px' }}>
          {(v?.timeframes || []).map((tf) => {
            const on = tfs.includes(tf), reach = v?.reach?.[tf];
            return (
              <Opt key={tf} on={on} onClick={() => setTfs((s) => toggle(s, tf))} style={{ height: 64, borderRadius: 12, fontSize: 16, flex: 1, flexDirection: 'column', alignItems: 'flex-start', justifyContent: 'center', gap: 3, padding: '0 16px' }}>
                {tfName(tf)}{reach ? <span style={{ fontSize: 12, fontWeight: 500, opacity: on ? 0.7 : 1, color: on ? undefined : 'var(--mid)', whiteSpace: 'nowrap' }}>{reachText(reach)}</span> : null}
              </Opt>
            );
          })}
        </div>
        <div role="group" aria-label="How far back" style={{ display: 'flex', gap: 8, padding: '0 24px 18px' }}>
          {LEN.map(([k, t]) => <Opt key={k} on={len === k} onClick={() => setLen(k)} style={{ height: 42, borderRadius: 10, flex: 1, fontSize: 15 }}>{t}</Opt>)}
        </div>
        {len === 'own' ? (
          <div role="group" aria-label="Dates" style={{ display: 'flex', gap: 16, padding: '0 24px 18px', marginTop: -6 }}>
            <Day label="From" value={own.from} onDay={(t) => { if (t > Date.now()) return false; setOwn({ from: t, to: t > own.to ? Math.min(t + (own.to - own.from), Math.floor(Date.now() / DAY) * DAY) : own.to }); return true; }} />
            <Day label="To" value={own.to} onDay={(t) => { if (t > Date.now()) return false; setOwn({ from: t < own.from ? t - (own.to - own.from) : own.from, to: t }); return true; }} />
          </div>
        ) : null}
        {ban ? (
          <div role="status" style={{ display: 'flex', gap: 10, padding: '0 24px 16px', fontSize: 13.5, lineHeight: 1.45 }}><Icon n="warn" s={16} c="var(--dn)" w={1.8} style={{ marginTop: 2 }} /><span><b style={{ fontWeight: 650 }}>{trouble(v?.name || 'The venue', { code: 'banned', detail: { until_ms: ban } })}.</b> <span style={{ color: 'var(--mid)' }}>Nothing is asked of it until then. {list ? `These are its markets as of ${dtime(list.t)} UTC.` : ''}</span></span></div>
        ) : lost ? (
          <div role="status" style={{ display: 'flex', alignItems: 'center', gap: 10, padding: '0 24px 16px', fontSize: 13.5, lineHeight: 1.45 }}><Icon n="warn" s={16} c="var(--dn)" w={1.8} /><span style={{ minWidth: 0 }}><b style={{ fontWeight: 650 }}>{trouble(v?.name || 'The venue', lost)}.</b> <span style={{ color: 'var(--mid)' }}>These are its markets as of {dtime(list!.t)} UTC.</span></span><span style={{ flex: 1 }} /><B2 h={30} onClick={() => void retry()} disabled={asking}>Try again</B2></div>
        ) : p && p.free != null && p.bytes > p.free ? (
          <div role="status" style={{ display: 'flex', gap: 10, padding: '0 24px 16px', fontSize: 13.5, lineHeight: 1.45 }}><Icon n="warn" s={16} c="var(--dn)" w={1.8} style={{ marginTop: 2 }} /><span><b style={{ fontWeight: 650 }}>Not enough room.</b> <span style={{ color: 'var(--mid)' }}>This takes {most ? 'up to ' : ''}{bytes(p.bytes)} and {bytes(p.free)} is free on this disk. Pick fewer markets, fewer days or a longer timeframe.</span></span></div>
        ) : p && p.cut.length ? (
          <div role="status" style={{ display: 'flex', gap: 10, padding: '0 24px 16px', fontSize: 13.5, lineHeight: 1.45, color: 'var(--tr)' }}><Icon n="warn" s={16} w={1.8} style={{ marginTop: 2 }} /><span>On {p.venue_name} {p.cut.map((c) => `${tfName(c.tf)} goes back ${c.days ? reachText(c.days * 86_400_000) : 'less'}`).join(', ')}. The download starts there.</span></div>
        ) : null}
        {dl.error && dl.error.code !== 'banned' ? <div role="alert" style={{ padding: '0 24px 16px', fontSize: 13.5, color: 'var(--dn)' }}>{(dl.error as RpcError).message}</div> : null}
        <div style={{ display: 'flex', alignItems: 'center', gap: 14, padding: '14px 20px 16px 24px', borderTop: '1px solid var(--ln)' }}>
          <span style={{ fontSize: 48, lineHeight: 1, fontWeight: 650, letterSpacing: '-.036em', whiteSpace: 'nowrap', color: p ? 'var(--ink)' : 'var(--low)' }}>{p ? bytes(p.bytes) : bytes(0)}</span>
          <span title={p ? 'Candles and funding. The figures of Binance and Hyperliquid that follow a download are not counted here.' : undefined} style={{ fontSize: 14, color: 'var(--mid)', lineHeight: 1.4 }}>
            {p ? <>
              <span style={{ display: 'block' }}>{plural(p.markets, 'market')}, {most ? 'up to ' : ''}{plural(p.bars_new, 'bar')}{p.held ? `, ${num(p.held)} here already` : ''}</span>
              <span style={{ display: 'block' }}>{plural(p.requests, 'request')}, {about(p.seconds)}</span>
            </> : plan.error ? <span style={{ color: 'var(--dn)' }}>{plan.error.message}</span> : !picked.length ? 'Pick a market' : !tfs.length ? 'Pick a timeframe' : ''}
          </span>
          <span style={{ flex: 1 }} />
          <B2 kind="main" icon="down2" h={50} disabled={!p || !!ban} style={{ fontSize: 17, borderRadius: 11, padding: '0 28px' }} onClick={() => void dl.start('market.download', { venue, symbols: picked, tfs, ...how })}>Download</B2>
        </div>
      </Sheet>
    </>
  );
}
