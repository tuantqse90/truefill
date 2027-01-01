// New bot: pick a starter that runs (each one tested on the market chosen), name it, create it, land on Code.
// The starters come in groups (`cmd/bots.rs` `TEMPLATES`): a tab for each, every card with what it made here.
import { ReactNode, useEffect, useMemo, useRef, useState } from 'react';
import { useApp } from '../../app';
import { botPath, VENUE } from '../../bot';
import { money, tfName, tone } from '../../fmt';
import { A, go } from '../../router';
import { rpc, RpcError, useRpc } from '../../rpc';
import { B2, baseOf, Coin, Confirm, Grow, Icon } from '../../ui';
import { agreed, THEIRS } from '../../ui/theirs';
import { daysText } from '../test/common';
import { keptText, Market, sameMarket, Spark } from './parts';

type Held = { venue: string; symbol: string; tf: string; bars: number };
type Starter = { id: string; class: string; title: string; group?: string; doc?: string; net: number | null; n: number | null; spark: number[] | null; error: string | null };
type Starters = { market: Market; bars: number | null; days: number | null; kept?: number; funding?: boolean; list: Starter[] };
type Template = { id: string; class: string; title: string; group?: string; doc?: string };
/** The tabs over the starters, in the order the host lists its groups. */
const GROUPS = ['All', 'Trend', 'Breakout', 'Reversal', 'Momentum', 'Funding', 'Other'];

const clean = (s: string) => s.replace(/\s+/g, '_').replace(/[^A-Za-z0-9_-]/g, '').replace(/^[-_]+/, '').slice(0, 60);

/** One of the two big choices under the name: what is chosen, and the list it opens. */
function Drop({ label, children, list }: { label: string; children: ReactNode; list: (close: () => void) => ReactNode }) {
  const [open, setOpen] = useState(false), box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const out = (e: PointerEvent) => { if (box.current && !box.current.contains(e.target as Node)) setOpen(false); };
    const esc = (e: KeyboardEvent) => { if (e.key === 'Escape') setOpen(false); };
    window.addEventListener('pointerdown', out); window.addEventListener('keydown', esc);
    return () => { window.removeEventListener('pointerdown', out); window.removeEventListener('keydown', esc); };
  }, [open]);
  return (
    <div ref={box} style={{ position: 'relative' }}>
      <button type="button" aria-label={label} aria-haspopup="listbox" aria-expanded={open} onClick={() => setOpen((o) => !o)} style={{ display: 'flex', alignItems: 'center', gap: 8, height: 44, padding: '0 14px', border: 0, borderRadius: 10, background: 'var(--rai)', color: 'var(--ink)', font: '600 15px/1 var(--font)', whiteSpace: 'nowrap' }}>{children}<Icon n="down" s={13} c="var(--low)" /></button>
      {open ? <div role="listbox" aria-label={label} style={{ position: 'absolute', zIndex: 30, top: 50, left: 0, minWidth: 220, maxHeight: 300, overflow: 'auto', background: 'var(--pan)', border: '1px solid var(--ln)', borderRadius: 10, padding: 5, boxShadow: '0 12px 32px rgba(0,0,0,.35)' }}>{list(() => setOpen(false))}</div> : null}
    </div>
  );
}
const item = (on: boolean) => ({ display: 'flex', alignItems: 'center', gap: 9, width: '100%', height: 36, padding: '0 10px', border: 0, borderRadius: 7, background: on ? 'var(--sel)' : 'transparent', color: 'var(--ink)', font: '500 14px/1 var(--font)', textAlign: 'left', whiteSpace: 'nowrap' }) as const;

export default function NewBot() {
  const { state } = useApp();
  const held = useRpc<Held[]>('market.held');
  const [market, setMarket] = useState<Market | null>(null);
  const [pick, setPick] = useState('ma_cross'), [name, setName] = useState(''), [busy, setBusy] = useState(false), [why, setWhy] = useState<string | null>(null);
  const [group, setGroup] = useState('All');
  const file = useRef<HTMLInputElement>(null), [theirs, setTheirs] = useState<{ name: string; code: string } | null>(null);
  // the market the chart shows when its candles are here, else the first one that is
  useEffect(() => {
    if (!held.data || market) return;
    const m = state.settings.market, h = held.data.find((x) => sameMarket(x, m)) || held.data[0];
    if (h) setMarket({ venue: h.venue, symbol: h.symbol, tf: h.tf });
  }, [held.data, market, state.settings.market]);
  const tested = useRpc<Starters>(market ? 'bots.starters' : null, { market }, [market?.venue, market?.symbol, market?.tf]);
  const plain = useRpc<Template[]>('bots.templates');
  const list: Starter[] = useMemo(() => {
    const t = tested.data && market && sameMarket(tested.data.market, market) ? tested.data.list : null;
    return t || (plain.data || []).map((x) => ({ ...x, net: null, n: null, spark: null, error: null }));
  }, [tested.data, plain.data, market]);
  const picked = list.find((x) => x.id === pick);
  const real = list.filter((s) => s.id !== 'blank'), shown = group === 'All' ? real : real.filter((s) => s.group === group);
  const count = (g: string) => (g === 'All' ? real.length : real.filter((s) => s.group === g).length);
  const days = tested.data && market && sameMarket(tested.data.market, market) ? tested.data.days : null;
  const pairs = useMemo(() => { const seen = new Map<string, Held>(); for (const h of held.data || []) if (!seen.has(h.venue + '/' + h.symbol)) seen.set(h.venue + '/' + h.symbol, h); return [...seen.values()]; }, [held.data]);
  const tfs = (held.data || []).filter((h) => market && h.venue === market.venue && h.symbol === market.symbol);

  const make = async (args: Record<string, unknown>) => {
    if (busy) return;
    setBusy(true); setWhy(null);
    try {
      const r = await rpc<{ file: string }>('bots.new', args);
      if (args.code) agreed('bots/' + r.file);
      if (market) await rpc('bots.meta', { file: r.file, market });
      go(botPath(r.file, 'code'));
    } catch (e) { setWhy(e instanceof RpcError ? e.message : String(e)); setBusy(false); }
  };
  const create = () => void make({ name: name || (pick === 'blank' ? 'my_bot' : pick), template: pick });
  const opened = async (f: File | undefined) => {
    if (!f) return;
    if (f.size > 1_000_000) { setWhy('A bot file is at most 1 MB.'); return; }
    // reading a bot's numbers runs its file, so the question comes before the app takes it
    setTheirs({ name: f.name, code: await f.text() });
  };

  const card = (s: Starter) => {
    const on = s.id === pick;
    return (
      <button key={s.id} type="button" aria-pressed={on} onClick={() => setPick(s.id)} onDoubleClick={create}
        style={{ borderRadius: 12, background: 'var(--pan)', color: 'var(--ink)', display: 'flex', flexDirection: 'column', overflow: 'hidden', border: 0, padding: 0, textAlign: 'left', height: 148, boxShadow: on ? 'inset 0 0 0 2px var(--ink)' : 'none' }}>
        <span style={{ padding: '13px 16px 4px', display: 'flex', alignItems: 'baseline', gap: 8 }}>
          <span style={{ fontSize: 15, fontWeight: 650, letterSpacing: '-.015em', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>{s.title}</span><Grow />
          {s.n !== null ? <span style={{ fontSize: 12.5, color: 'var(--mid)', whiteSpace: 'nowrap' }}>{s.n === 1 ? '1 trade' : `${s.n.toLocaleString('en-US')} trades`}</span> : null}
        </span>
        {s.net !== null ? <span style={{ padding: '0 16px', fontSize: 28, lineHeight: 1.15, fontWeight: 650, letterSpacing: '-.03em', color: tone(s.net) }}>{money(s.net, 0)}</span>
          : s.error ? <span style={{ padding: '0 16px', fontSize: 12.5, lineHeight: 1.4, color: 'var(--dn)', overflow: 'hidden' }}>{s.error}</span> : null}
        {s.spark && s.net !== null ? <span style={{ marginTop: 'auto', display: 'block', minHeight: 0 }}><Spark v={s.spark} w={260} h={58} c={tone(s.net)} /></span> : null}
      </button>
    );
  };

  return (
    <main style={{ flex: 1, minHeight: 0, display: 'flex', flexDirection: 'column', gap: 16, padding: '26px 60px 22px' }}>
      {theirs ? <Confirm title={`Open ${theirs.name}?`} yes="Open it" bad={false} onNo={() => setTheirs(null)}
        onYes={() => { const f = theirs; setTheirs(null); void make({ name: name || clean(f.name.replace(/\.py$/i, '')) || 'my_bot', code: f.code }); }}>{THEIRS}</Confirm> : null}
      <h1 style={{ margin: 0, fontSize: 60, lineHeight: 1.02, fontWeight: 650, letterSpacing: '-.036em' }}>New bot</h1>
      <div style={{ flex: 'none', borderRadius: 16, background: 'var(--pan)', padding: '22px 24px 18px', display: 'flex', flexDirection: 'column', gap: 16 }}>
        <div style={{ minHeight: 78, font: '600 30px/1.3 var(--font)', letterSpacing: '-.03em', color: 'var(--mid)' }}>{picked?.doc || ''}</div>
        <div style={{ display: 'flex', alignItems: 'center', gap: 8, borderTop: '1px solid var(--ln)', paddingTop: 16 }}>
          <input aria-label="Name of the bot" placeholder="Name it" value={name} autoFocus spellCheck={false} autoComplete="off" onChange={(e) => { setName(clean(e.target.value)); setWhy(null); }} onKeyDown={(e) => { if (e.key === 'Enter') create(); }}
            style={{ width: 240, height: 44, padding: '0 14px', border: 0, borderRadius: 10, outline: 'none', background: 'var(--rai)', color: 'var(--ink)', font: '600 15px/1 var(--font)' }} />
          {market ? (
            <>
              <Drop label="Market" list={(close) => pairs.map((h) => { const on = h.venue === market.venue && h.symbol === market.symbol; return (
                <button key={h.venue + h.symbol} type="button" role="option" aria-selected={on} style={item(on)} onClick={() => { close(); if (!on) { const t = (held.data || []).filter((x) => x.venue === h.venue && x.symbol === h.symbol); setMarket({ venue: h.venue, symbol: h.symbol, tf: (t.find((x) => x.tf === market.tf) || t[0]).tf }); } }}><Coin s={h.symbol} z={18} />{baseOf(h.symbol)}, {VENUE[h.venue] || h.venue}</button>); })}>
                <Coin s={market.symbol} z={20} />{baseOf(market.symbol)}, {VENUE[market.venue] || market.venue}
              </Drop>
              <Drop label="Timeframe" list={(close) => tfs.map((h) => <button key={h.tf} type="button" role="option" aria-selected={h.tf === market.tf} style={item(h.tf === market.tf)} onClick={() => { close(); setMarket({ ...market, tf: h.tf }); }}>{tfName(h.tf)}<Grow /><span style={{ color: 'var(--low)', fontSize: 12.5 }}>{h.bars.toLocaleString('en-US')} bars</span></button>)}>{tfName(market.tf)}</Drop>
            </>
          ) : held.data ? <A to="data/add" style={{ display: 'flex', alignItems: 'center', gap: 8, height: 44, padding: '0 14px', borderRadius: 10, background: 'var(--rai)', color: 'var(--ink)', font: '600 15px/1 var(--font)' }}><Icon n="db" s={16} />Add data to test on</A> : null}
          <Grow />
          {why ? <span role="alert" style={{ fontSize: 13.5, color: 'var(--dn)', fontWeight: 600, marginRight: 8 }}>{why}</span> : null}
          <B2 kind="main" h={48} disabled={busy} onClick={create} style={{ fontSize: 16, borderRadius: 11, padding: '0 26px' }}>Create the bot</B2>
        </div>
      </div>
      <div style={{ flex: 'none', display: 'flex', alignItems: 'center', gap: 8, paddingTop: 8 }}>
        <span style={{ fontSize: 22, fontWeight: 650, letterSpacing: '-.025em' }}>Start from one that runs</span>
        <span style={{ color: tested.error ? 'var(--dn)' : 'var(--mid)', fontSize: 14, marginLeft: 6 }}>{tested.error ? tested.error.message : market && days !== null ? `${baseOf(market.symbol)}, ${daysText(days)}, ${tested.data?.funding === false ? 'fees paid' : 'fees and funding paid'}${tested.data?.kept ? `. ${keptText(tested.data.kept)} kept out` : ''}` : market && tested.loading ? `Testing each one on ${baseOf(market.symbol)}` : ''}</span>
        <Grow />
        <input ref={file} type="file" accept=".py,text/x-python,text/plain" hidden onChange={(e) => { const f = e.target.files?.[0]; e.target.value = ''; void opened(f); }} />
        <B2 icon="file" onClick={() => file.current?.click()}>Open a .py file</B2>
        <B2 icon="plus" kind={pick === 'blank' ? 'ink' : 'plain'} onClick={() => setPick('blank')}>Blank file</B2>
      </div>
      <div role="radiogroup" aria-label="Kind of starter" style={{ flex: 'none', display: 'flex', gap: 4, marginTop: -4 }}>
        {GROUPS.filter((g) => g === 'All' || count(g)).map((g) => (
          <button key={g} type="button" role="radio" aria-checked={g === group} onClick={() => setGroup(g)} style={{ display: 'flex', alignItems: 'center', gap: 7, border: 0, borderRadius: 8, background: g === group ? 'var(--ink)' : 'transparent', color: g === group ? 'var(--app)' : 'var(--mid)', font: '600 13px/1.2 var(--font)', padding: '0 13px', height: 34 }}>
            {g}<span style={{ fontWeight: 500, opacity: 0.7 }}>{count(g)}</span>
          </button>
        ))}
      </div>
      <div style={{ flex: 1, minHeight: 0, overflow: 'auto', display: 'grid', gridTemplateColumns: 'repeat(auto-fill,minmax(236px,1fr))', gridAutoRows: 'max-content', alignContent: 'start', gap: 8, paddingBottom: 2 }}>{shown.map(card)}</div>
    </main>
  );
}
