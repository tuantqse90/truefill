// First setup, three picks: the markets to download (the sample is on this Mac already), the paper money a test
// starts with, the look. Every pick is saved when it is made; the button downloads what was picked and opens the chart.
import { CSSProperties, ReactNode, useEffect, useState } from 'react';
import { useApp } from '../../app';
import { and, bytes, price, tfName } from '../../fmt';
import { go } from '../../router';
import { Market, useJob, useRpc } from '../../rpc';
import { Theme } from '../../theme';
import { B2, Coin, Grow, Icon, IconName, Named, Pills, baseOf, useDebounced } from '../../ui';
import { noRegion, trouble } from '../data/kit';
import { many } from '../settings/api';
import { H1, Lights, LINK, useEnter, Wrong } from './parts';
import { HERE, SYSTEM } from '../../ui/os';

type Css = CSSProperties;
type Row = { venue: string; symbol: string; name: string; price: number | null; held: string[] };
type Held = { venue: string; symbol: string; tf: string };
/** `market.plan`: what a download comes to before it starts. Only markets that are not here yet are picked, and how old one is comes with
 *  its candles: the size is the most it can be. */
type Plan = { markets: number; bytes: number };
type Item = { market: Market; state: 'waiting' | 'running' | 'done' | 'failed' | 'stopped'; error?: { message: string } | null };
/** The progress of `market.download`: `share` is how much of the whole job is behind it, `at` the item it is on. */
type Progress = { phase: 'waiting' | 'candles' | 'funding'; at: number; share: number; items: Item[] };
type Done = { items: Item[]; cancelled: boolean };
type Span = '3 months' | '1 year' | 'Everything';

/** How far back each choice of history reaches, as `market.plan` and `market.download` take it. */
const HOW: Record<Span, Record<string, unknown>> = { '3 months': { days: 91 }, '1 year': { days: 365 }, Everything: { all: true } };
const CASH = [1000, 10000, 50000];
const LOOKS: [Theme, string, IconName | 'moon'][] = [['dark', 'Dark', 'moon'], ['light', 'Light', 'sun'], ['system', `Same as ${SYSTEM}`, 'laptop']];
const TILES = 12;

/** A choice (the kit's `opt`): yellow when it is on. */
function Opt({ on, onClick, children, style, disabled, label }: { on: boolean; onClick?: () => void; children: ReactNode; style?: Css; disabled?: boolean; label?: string }) {
  return (
    <button type="button" aria-pressed={on} aria-label={label} onClick={onClick} disabled={disabled}
      style={{ display: 'flex', alignItems: 'center', justifyContent: 'center', gap: 8, border: 0, borderRadius: 8, background: on ? 'var(--yel)' : 'var(--rai)', color: on ? '#060708' : 'var(--ink)', font: '600 13px/1.2 var(--font)', padding: '0 14px', height: 36, minWidth: 0, cursor: disabled ? 'default' : 'pointer', ...style }}>{children}</button>
  );
}

function Step({ k, children, right }: { k: number; children: ReactNode; right?: ReactNode }) {
  return (
    <div style={{ display: 'flex', alignItems: 'center', gap: 12, fontSize: 22, fontWeight: 650, letterSpacing: '-.025em', minHeight: 30 }}>
      <span style={{ width: 30, height: 30, borderRadius: 9, background: 'var(--ink)', color: 'var(--app)', display: 'grid', placeItems: 'center', fontSize: 16, flex: 'none' }}>{k}</span>
      {children}
      {right ? <><Grow />{right}</> : null}
    </div>
  );
}

const TILE: Css = { flexDirection: 'column', alignItems: 'flex-start', justifyContent: 'space-between', padding: 14, borderRadius: 14 };
const Moon = () => <svg aria-hidden="true" width={26} height={26} viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth={1.5} strokeLinecap="round" strokeLinejoin="round" style={{ flex: 'none', display: 'block' }}><path d="M16 11.500A6.500 6.500 0 0 1 8.500 4a6.500 6.500 0 1 0 7.500 7.500z" /></svg>;

export default function Setup() {
  const { state, venues, set, reload } = useApp(), enter = useEnter();
  const s = state.settings;
  const [venue, setVenue] = useState(s.market.venue), [span, setSpan] = useState<Span>('1 year'), [picked, setPicked] = useState<string[]>([]);
  const [err, setErr] = useState<string | null>(null), [busy, setBusy] = useState(false);
  const dl = useJob<Done, Progress>();
  const list = useRpc<{ markets: Row[]; why: string | null }>('market.list', { venue }, [venue]);
  const held = useRpc<Held[]>('market.held');
  // asking a venue for its list is how the host learns whether it answers: show that on the venue marks
  useEffect(() => { if (list.data || list.error) void reload(); }, [list.data, list.error, reload]);
  const v = venues.find((x) => x.id === venue), tf = v && !v.timeframes.includes(s.market.tf) ? '1h' : s.market.tf;
  const rows = (list.data?.markets || []).slice(0, TILES);
  const flip = (sym: string) => setPicked((p) => (p.includes(sym) ? p.filter((x) => x !== sym) : [...p, sym]));
  const name = (id: string) => venues.find((x) => x.id === id)?.name || id;
  // a download is one job on one venue: another venue starts the picks again
  const pickVenue = (id: string) => { if (id !== venue) { setVenue(id); setPicked([]); setErr(null); } };

  const ask = { venue, symbols: picked, tfs: [tf], ...HOW[span] };
  const want = JSON.stringify(ask), settled = useDebounced(want, 140);
  const plan = useRpc<Plan>(picked.length ? 'market.plan' : null, ask, [settled]);
  const pl = plan.data && settled === want && picked.length ? plan.data : null;

  const start = async () => {
    if (!picked.length) { await enter(); return; }
    setErr(null);
    setBusy(true);
    try {
      const end = await dl.start('market.download', ask);
      const items = end.result?.items || end.progress?.items || [];
      const failed = items.find((i) => i.state === 'failed'), first = items.find((i) => i.state === 'done');
      // what is still missing stays picked, so that Start asks for it again
      setPicked((l) => l.filter((sym) => !items.some((i) => i.state === 'done' && i.market.symbol === sym)));
      if (end.state === 'failed' || failed) {
        setErr(failed ? `${failed.market.symbol} on ${name(venue)}: ${failed.error?.message || 'the download failed'}` : end.error?.message || 'The download failed.');
      } else if (end.state === 'done' && !end.result?.cancelled) {
        try { await set(first ? { setup_done: true, market: first.market } : { setup_done: true }); } catch { /* the chart still opens */ }
        go('');
        return;
      }
    } catch (e: any) { setErr(e?.message || 'The download could not start.'); }
    // stopped or failed: what arrived stays on this Mac, the tiles say so
    dl.clear();
    setBusy(false);
    held.reload(); list.reload(); void reload();
  };

  const sample = held.data?.[0], books = venues.filter((x) => x.past).map((x) => x.name);
  const p = busy ? dl.job?.progress : null, at = p?.items[p.at];
  const big = busy ? `${Math.floor((p?.share || 0) * 100)}%` : !picked.length ? 'No download' : pl ? bytes(pl.bytes) : plan.error ? many(picked.length, 'market') : '\u00a0';
  const small = busy ? (!p || p.phase === 'waiting' || !at ? `Waiting for ${name(venue)}` : <Named s={at.market.symbol} z={18} style={{ minWidth: 0 }}>{baseOf(at.market.symbol)}, {p.phase}{p.items.length > 1 ? `, ${p.at + 1} of ${p.items.length}` : ''}</Named>)
    : picked.length ? (plan.error ? plan.error.message : `${many(picked.length, 'market')}, ${tfName(tf)} candles${venue === 'kuru' ? '' : ' and funding'}${pl ? ', at most' : ''}`)
    : sample ? <Named s={sample.symbol} z={18} style={{ minWidth: 0 }}>You have {baseOf(sample.symbol)} on {name(sample.venue)}</Named> : 'Pick a market to start with';

  return (
    <div style={{ flex: 1, minHeight: 0, position: 'relative', overflow: 'auto', background: 'var(--app)', color: 'var(--ink)', fontSize: 14, lineHeight: 1.45 }}>
      <div data-tauri-drag-region style={{ position: 'absolute', left: 0, right: 0, top: 0, height: 52 }} />
      <Lights />
      <div style={{ position: 'absolute', right: 24, top: 16, zIndex: 2 }}><button type="button" onClick={() => void enter()} style={{ ...LINK, fontSize: 14 }}>Skip</button></div>
      <div style={{ position: 'relative', width: 1080, margin: '0 auto', minHeight: '100%', display: 'flex', flexDirection: 'column', justifyContent: 'center', gap: 24, boxSizing: 'border-box', padding: '56px 0 40px' }}>
        <H1 s={60}>Set up in three picks</H1>

        <div style={{ display: 'flex', flexDirection: 'column', gap: 12 }}>
          <Step k={1} right={<div style={{ display: 'flex', gap: 8, letterSpacing: 0 }}>
            <Pills list={venues.map((x) => [x.id, x.name] as [string, string])} value={venue} onChange={(id) => { if (!busy) pickVenue(id); }} label="Venue" />
            <Pills list={Object.keys(HOW) as Span[]} value={span} onChange={(x) => { if (!busy) setSpan(x); }} label="History" />
          </div>}>Markets</Step>
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(6,minmax(0,1fr))', gridAutoRows: 92, gap: 8, minHeight: 192 }}>
            {list.error && !rows.length ? (
              <div style={{ gridColumn: '1 / -1', gridRow: '1 / span 2', borderRadius: 14, background: 'var(--rai)', display: 'flex', flexDirection: 'column', alignItems: 'center', justifyContent: 'center', gap: 10, padding: 20, textAlign: 'center' }}>
                <span style={{ fontSize: 18, fontWeight: 650, letterSpacing: '-.02em' }}>{trouble(name(venue), list.error)}</span>
                <span style={{ color: 'var(--mid)', maxWidth: 560 }}>{noRegion(list.error) ? 'Pick another venue.' : list.error.message} You can start without a download and add markets later.</span>
                {noRegion(list.error) ? null : <B2 onClick={list.reload}>Try again</B2>}
              </div>
            ) : rows.length ? rows.map((r) => {
              const here = r.held.includes(tf), on = picked.includes(r.symbol);
              return (
                <Opt key={r.symbol} on={on} disabled={here || busy} onClick={() => flip(r.symbol)} label={here ? `${r.name}, on ${HERE}` : r.name} style={{ ...TILE, height: 92 }}>
                  <span style={{ display: 'flex', width: '100%', alignItems: 'center', justifyContent: 'space-between', gap: 8 }}>
                    <Coin s={r.symbol} z={30} />
                    {here ? <span style={{ display: 'flex', alignItems: 'center', gap: 5, fontSize: 12.5, fontWeight: 500, color: 'var(--mid)', whiteSpace: 'nowrap' }}><Icon n="check" s={13} c="var(--up)" w={2.2} />Downloaded</span> : null}
                  </span>
                  <span style={{ display: 'flex', width: '100%', alignItems: 'baseline', justifyContent: 'space-between', gap: 8 }}>
                    <span style={{ fontSize: 18, fontWeight: 650, letterSpacing: '-.02em', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{r.name}</span>
                    {here ? null : <span style={{ fontSize: 12.5, fontWeight: 500, whiteSpace: 'nowrap' }}>{r.price === null ? '' : price(r.price)}</span>}
                  </span>
                </Opt>
              );
            }) : Array.from({ length: TILES }, (_, i) => <div key={i} style={{ borderRadius: 14, background: 'var(--rai)', opacity: list.loading ? 0.5 : 1 }} />)}
          </div>
          {books.length ? <div style={{ fontSize: 13.5, color: 'var(--mid)' }}>True fill checks a bot on real order books. {and(books)} {books.length === 1 ? 'has' : 'have'} past ones to load. On the others you record one first.</div> : null}
        </div>

        <div style={{ display: 'grid', gridTemplateColumns: 'minmax(0,1fr) minmax(0,1.6fr)', gap: 24 }}>
          <div style={{ display: 'flex', flexDirection: 'column', gap: 12 }}>
            <Step k={2}>Paper money</Step>
            <div style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
              {CASH.map((c) => <Opt key={c} on={s.cash === c} onClick={() => void set({ cash: c })} style={{ height: 42, borderRadius: 10, fontSize: 15 }}>${c.toLocaleString('en-US')}</Opt>)}
            </div>
          </div>
          <div style={{ display: 'flex', flexDirection: 'column', gap: 12 }}>
            <Step k={3}>Look</Step>
            <div style={{ display: 'grid', gridTemplateColumns: 'repeat(3,minmax(0,1fr))', gap: 8 }}>
              {LOOKS.map(([id, t, ic]) => (
                <Opt key={id} on={s.theme === id} onClick={() => void set({ theme: id })} style={{ ...TILE, height: 104 }}>
                  {ic === 'moon' ? <Moon /> : <Icon n={ic} s={26} />}
                  <span style={{ fontSize: 18, fontWeight: 650, letterSpacing: '-.02em' }}>{t}</span>
                </Opt>
              ))}
            </div>
          </div>
        </div>

        <div style={{ display: 'flex', alignItems: 'center', gap: 22, paddingTop: 6 }}>
          <div style={{ display: 'flex', alignItems: 'baseline', gap: 12, minWidth: 0 }}>
            <span style={{ fontSize: 44, fontWeight: 650, letterSpacing: '-.04em', whiteSpace: 'nowrap' }}>{big}</span>
            <span style={{ display: 'flex', minWidth: 0, fontSize: 16, color: 'var(--mid)', whiteSpace: 'nowrap' }}>{small}</span>
          </div>
          <Grow />
          {busy ? null : (
            <span style={{ display: 'flex', gap: 16, fontSize: 14, color: 'var(--mid)' }}>
              {venues.map((x) => <span key={x.id} title={x.why || undefined} style={{ display: 'flex', gap: 7, alignItems: 'center', whiteSpace: 'nowrap' }}>
                {x.state === 'ok' ? <Icon n="check" s={14} c="var(--up)" w={2.2} /> : x.state === 'unknown' ? <span style={{ width: 6, height: 6, borderRadius: '50%', background: 'var(--low)' }} /> : <Icon n="warn" s={14} c="var(--dn)" w={2} />}
                {x.name}{x.state === 'offline' ? ', offline' : x.state === 'banned' ? ', paused' : x.state === 'region' ? ', not in your region' : ''}
              </span>)}
            </span>
          )}
          {busy ? <B2 key="stop" h={54} style={{ fontSize: 17, borderRadius: 12, padding: '0 28px' }} onClick={dl.stop}>Stop</B2>
            : <B2 key="go" kind="main" h={54} style={{ fontSize: 17, borderRadius: 12, padding: '0 28px' }} onClick={() => void start()}>{picked.length ? 'Download and start' : 'Start'}</B2>}
        </div>
        <Wrong>{err}</Wrong>
      </div>
    </div>
  );
}
