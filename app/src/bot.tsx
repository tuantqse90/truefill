// What every screen of one bot shares: the bar under the top bar (the bot's name, its market, the steps Code,
// Report, Replay, Optimise, True fill, and the next thing to do) and the bot's own settings.
import { ReactNode, useCallback, useEffect, useRef, useState } from 'react';
import { tfName } from './fmt';
import { A, seg } from './router';
import { rpc } from './rpc';
import { B2, baseOf, Coin, Icon, IconName } from './ui';
import { HERE } from './ui/os';

export type Market = { venue: string; symbol: string; tf: string };
export type BotMeta = {
  /** `maker`: a file of maker bots only (Market making runs it), so the steps on candles are not offered. */
  file: string; market: Market; name: string | null; maker?: boolean; error: any | null; last: any | null;
  done: { code: boolean; report: boolean; optimise: boolean; fill: boolean };
  /** How many numbers its first bot has for Optimise; 0 = nothing to optimise. */
  numbers?: number;
};
export type Step = 'Code' | 'Report' | 'Replay' | 'Optimise' | 'True fill';

const STEPS: [Step, string, IconName][] = [['Code', 'code', 'code'], ['Report', 'report', 'chart'], ['Replay', 'replay', 'play'], ['Optimise', 'optimise', 'cube'], ['True fill', 'fill', 'layers']];
/** The route of one step of one bot: `bot/ma_cross.py/report`. */
export const botPath = (file: string, step: string) => `bot/${seg(file)}/${step}`;
export const VENUE: Record<string, string> = { lighter: 'Lighter', hyperliquid: 'Hyperliquid', binance: 'Binance', okx: 'OKX', kuru: 'Kuru', file: 'Imported' };

/** A bot's settings from the host. `setMarket` changes the market it is tested on. `reload` after a step saved a result. */
export function useBot(file: string) {
  const [meta, setMeta] = useState<BotMeta | null>(null), [error, setError] = useState<string | null>(null);
  const reload = useCallback(() => rpc<BotMeta>('bots.meta', { file }).then((m) => { setMeta(m); setError(null); }, (e) => setError(e.message || String(e))), [file]);
  useEffect(() => { setMeta(null); void reload(); }, [reload]);
  const setMarket = useCallback(async (market: Market) => { setMeta(await rpc<BotMeta>('bots.meta', { file, market })); }, [file]);
  return { meta, error, reload, setMarket };
}

type Held = { venue: string; symbol: string; tf: string; bars: number; first: number; last: number };

/** The market a bot is tested on: a button that opens the markets held on this Mac. */
export function MarketPick({ market, onPick }: { market: Market; onPick: (m: Market) => void }) {
  const [open, setOpen] = useState(false), [held, setHeld] = useState<Held[] | null>(null), box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    rpc<Held[]>('market.held').then(setHeld, () => setHeld([]));
    const out = (e: PointerEvent) => { if (box.current && !box.current.contains(e.target as Node)) setOpen(false); };
    const esc = (e: KeyboardEvent) => { if (e.key === 'Escape') setOpen(false); };
    window.addEventListener('pointerdown', out); window.addEventListener('keydown', esc);
    return () => { window.removeEventListener('pointerdown', out); window.removeEventListener('keydown', esc); };
  }, [open]);
  const name = (m: Market) => `${baseOf(m.symbol)} ${tfName(m.tf)}, ${VENUE[m.venue] || m.venue}`;
  return (
    <div ref={box} style={{ position: 'relative' }}>
      <button type="button" aria-haspopup="listbox" aria-expanded={open} onClick={() => setOpen((o) => !o)} style={{ display: 'flex', alignItems: 'center', gap: 7, height: 32, padding: '0 11px', border: 0, borderRadius: 8, background: 'var(--rai)', color: 'var(--ink)', font: '550 12.5px/1 var(--font)' }}>
        <Coin s={market.symbol} z={16} />{name(market)}<Icon n="down" s={12} c="var(--low)" />
      </button>
      {open ? (
        <div role="listbox" style={{ position: 'absolute', zIndex: 30, top: 38, left: 0, minWidth: 260, maxHeight: 320, overflow: 'auto', background: 'var(--pan)', border: '1px solid var(--ln)', borderRadius: 10, padding: 5, boxShadow: '0 12px 32px rgba(0,0,0,.35)' }}>
          {held === null ? null : held.length === 0 ? <div style={{ padding: '10px 12px', color: 'var(--mid)', fontSize: 12.5 }}>No market on {HERE} yet</div> : held.map((h) => {
            const on = h.venue === market.venue && h.symbol === market.symbol && h.tf === market.tf;
            return (
              <button key={`${h.venue}/${h.symbol}/${h.tf}`} type="button" role="option" aria-selected={on} onClick={() => { setOpen(false); if (!on) onPick({ venue: h.venue, symbol: h.symbol, tf: h.tf }); }}
                style={{ display: 'flex', alignItems: 'center', gap: 8, width: '100%', height: 32, padding: '0 9px', border: 0, borderRadius: 7, background: on ? 'var(--sel)' : 'transparent', color: 'var(--ink)', font: '500 12.5px/1 var(--font)', textAlign: 'left' }}>
                <Coin s={h.symbol} z={16} /><span style={{ flex: 1, whiteSpace: 'nowrap' }}>{name(h)}</span><span style={{ color: 'var(--low)' }}>{h.bars.toLocaleString('en-US')} bars</span>
              </button>
            );
          })}
          <A to="data/add" style={{ display: 'flex', alignItems: 'center', gap: 8, height: 32, padding: '0 9px', borderTop: '1px solid var(--ln)', marginTop: 4, color: 'var(--mid)', fontSize: 12.5 }}><Icon n="plus" s={14} />Add data</A>
        </div>
      ) : null}
    </div>
  );
}

/**
 * The bar of a bot's screens. `on` is the step shown; `next` is the yellow button on the right (label, route, icon),
 * by default "Run on paper". `right` puts something else there instead. While another step is the yellow one, "Run on
 * paper" stands beside it: a paper run needs no recorded order book, so it can not wait for the true fill check.
 */
export function BotBar({ file, on, meta, onMarket, next, right }: { file: string; on: Step | null; meta: BotMeta | null; onMarket?: (m: Market) => void; next?: [string, string, IconName] | null; right?: ReactNode }) {
  const done = meta?.done, ok = (s: Step) => !!done && (s === 'Code' ? done.code : s === 'Report' || s === 'Replay' ? done.report : s === 'Optimise' ? done.optimise : done.fill);
  const nx = next !== undefined ? next : meta?.maker ? (['Market making', `quote?bot=${encodeURIComponent(file)}`, 'layers'] as [string, string, IconName]) : (['Run on paper', botPath(file, 'paper'), 'play'] as [string, string, IconName]);
  const paper = on && meta && !meta.maker && right === undefined && nx?.[1] !== botPath(file, 'paper');
  // a maker bot is not tested on candles: its only step here is its code
  // two copies of one bot have the same class: the file's name tells them apart, the class stands behind it when it says something else
  const own = file.replace(/\.py$/, ''), plain = (s: string) => s.toLowerCase().replace(/[^\p{L}\p{N}]/gu, '');
  const steps = meta?.maker ? STEPS.filter(([s]) => s === 'Code') : STEPS;
  return (
    <div style={{ height: 52, flex: 'none', display: 'flex', alignItems: 'center', gap: 12, padding: '0 8px 0 16px', margin: '8px 8px 0', borderRadius: 10, background: 'var(--pan)' }}>
      <A to="bots" label="All bots" style={{ color: 'var(--low)', display: 'grid', placeItems: 'center', width: 20, height: 28 }}><Icon n="back" s={17} /></A>
      <span title={file} style={{ fontSize: 19, fontWeight: 650, letterSpacing: '-.02em', whiteSpace: 'nowrap', minWidth: 60, overflow: 'hidden', textOverflow: 'ellipsis' }}>{own}</span>
      {meta?.name && plain(meta.name) !== plain(own) ? <span title={`The class in ${file}`} style={{ fontSize: 13, color: 'var(--low)', whiteSpace: 'nowrap', minWidth: 0, flexShrink: 4, overflow: 'hidden', textOverflow: 'ellipsis' }}>{meta.name}</span> : null}
      {meta ? <MarketPick market={meta.market} onPick={(m) => onMarket?.(m)} /> : null}
      <span style={{ flex: 1 }} />
      <nav aria-label="Steps" style={{ display: 'flex', gap: 2 }}>
        {steps.map(([s, to, icon]) => {
          const a = s === on, d = ok(s) && !a;
          return (
            <A key={s} to={botPath(file, to)} style={{ display: 'flex', alignItems: 'center', gap: 7, height: 32, padding: '0 13px', borderRadius: 7, fontSize: 13, fontWeight: a ? 650 : 550, background: a ? 'var(--ink)' : 'transparent', color: a ? 'var(--app)' : ok(s) ? 'var(--ink)' : 'var(--mid)', whiteSpace: 'nowrap' }}>
              <Icon n={d ? 'check' : icon} s={14} c={a ? 'currentColor' : d ? 'var(--up)' : 'var(--low)'} w={d ? 2.2 : 1.5} />{s}
            </A>
          );
        })}
      </nav>
      <span style={{ flex: 1 }} />
      {paper ? <B2 icon="play" to={botPath(file, 'paper')}>Run on paper</B2> : null}
      {right !== undefined ? right : nx ? (
        <A to={nx[1]} style={{ display: 'inline-flex', alignItems: 'center', justifyContent: 'center', gap: 8, height: 34, padding: '0 14px', borderRadius: 8, background: 'var(--yel)', color: '#060708', font: '650 13px/1 var(--font)', whiteSpace: 'nowrap' }}><Icon n={nx[2]} s={15} />{nx[0]}</A>
      ) : null}
    </div>
  );
}
