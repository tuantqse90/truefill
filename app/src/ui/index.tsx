// The small parts every screen is made of. They are the design kit's helpers (lib.py: ico, mark, coin, btn, panel,
// table, seg, field, check) as components; sizes and colours are the kit's.
import { CSSProperties, ReactNode, useEffect, useRef, useState } from 'react';
import { IC, IconName } from './icons';

export type { IconName };
type Css = CSSProperties;

export function Icon({ n, s = 16, c = 'currentColor', w = 1.5, style }: { n: IconName; s?: number; c?: string; w?: number; style?: Css }) {
  return <svg aria-hidden="true" width={s} height={s} viewBox="0 0 20 20" fill="none" stroke={c} strokeWidth={w} strokeLinecap="round" strokeLinejoin="round" style={{ flex: 'none', display: 'block', ...style }}><path d={IC[n]} /></svg>;
}

/** The Truefill mark: a candle with a filled body. */
export function Mark({ s = 18, body = 'var(--ink)', fill }: { s?: number; body?: string; fill?: string }) {
  const f = fill || (document.documentElement.dataset.theme === 'light' ? '#D9AE1E' : '#EBC84B');
  return (
    <svg aria-hidden="true" width={s} height={s} viewBox="0 0 24 24" style={{ flex: 'none', display: 'block' }}>
      <path d="M12 1.2v3.3M12 19.5v3.3" stroke={body} strokeWidth="2.2" strokeLinecap="round" />
      <rect x="5.1" y="5.1" width="13.8" height="13.8" rx="2.4" fill="none" stroke={body} strokeWidth="2.2" />
      <rect x="7.8" y="10.6" width="8.4" height="5.6" rx=".6" fill={f} />
    </svg>
  );
}

const HAVE = new Set(['AAPL', 'AMZN', 'ANT', 'AVAX', 'BNB', 'BRENTOIL', 'BTC', 'DOGE', 'ETH', 'GOOGL', 'HYPE', 'LINK', 'LIT', 'MON', 'MU', 'NVDA', 'SNDK', 'SOL', 'SOXL', 'XRP', 'ZEC']);
/** The base coin of a venue's symbol: SOLUSDT, SOL-USD, SOL-USDT-SWAP, kPEPE, 1000PEPE -> SOL, SOL, SOL, PEPE, PEPE. */
export function baseOf(symbol: string) { return symbol.replace(/-SWAP$/i, '').replace(/[-_/:]?(USDT|USDC|USD|PERP)$/i, '').replace(/^(1000000|1000|k)(?=[A-Z])/, '') || symbol; }
/** A venue's symbol as it is printed in a narrow place: OKX ends every perpetual with -SWAP, which says nothing here. */
export function tidy(symbol: string) { return symbol.replace(/-SWAP$/i, ''); }
/** The coin a wrapped or bridged token stands for, for its picture only (its name stays the venue's: Kuru's WETH). */
const PICTURE_OF: Record<string, string> = { WETH: 'ETH', cbBTC: 'BTC', XAUt0: 'XAU', NVDAx: 'NVDA', SPYx: 'SPY', TSLAx: 'TSLA', QQQx: 'QQQ', EWYx: 'EWY', ANTx: 'ANT' };
/** A market's round logo. A coin with no picture gets its first letter. */
export function Coin({ s, z = 16 }: { s: string; z?: number }) {
  const b = PICTURE_OF[baseOf(s)] || baseOf(s), round: Css = { width: z, height: z, borderRadius: '50%', flex: 'none', display: 'grid', placeItems: 'center' };
  if (b === 'ETH' || b === 'XRP') { const k = b === 'ETH' ? 1 : 0.62; return <span style={{ ...round, background: '#E9EAEC' }}><img src={`./coins/${b}.svg`} alt="" style={{ width: z * k, height: z * k, display: 'block' }} /></span>; }
  if (b === 'HYPE') return <span style={{ ...round, background: '#0B2B27' }}><img src="./coins/HYPE.svg" alt="" style={{ width: z * 0.68, height: z * 0.68, display: 'block' }} /></span>;
  if (HAVE.has(b)) return <img src={`./coins/${b}.svg`} alt="" style={{ width: z, height: z, borderRadius: '50%', flex: 'none', display: 'block' }} />;
  const t = ({ XAU: 'Au', XAG: 'Ag', US100: 'US', US500: 'US', SPY: 'S', QQQ: 'Q', WTI: 'W' } as Record<string, string>)[b] || b[0];
  return <span style={{ ...round, background: 'var(--ln)', color: 'var(--ink)', fontSize: Math.round(z * 0.5), fontWeight: 600 }}>{t}</span>;
}

type BtnProps = { kind?: 'plain' | 'main' | 'ghost'; icon?: IconName; href?: string; label?: string; style?: Css; children?: ReactNode; onClick?: () => void; disabled?: boolean; title?: string; big?: boolean };
/** A button. `main` is the yellow one: one per screen, always the next step. */
export function Btn({ kind = 'plain', icon, href, label, style, children, onClick, disabled, title, big }: BtnProps) {
  const [bg, fg, bd] = { plain: ['var(--rai)', 'var(--ink)', 'var(--ln)'], main: ['var(--btn)', 'var(--btnt)', 'var(--btn)'], ghost: ['transparent', 'var(--mid)', 'transparent'] }[kind];
  const css: Css = { display: 'inline-flex', alignItems: 'center', justifyContent: 'center', gap: 6, height: big ? 36 : 28, padding: `0 ${children ? (big ? 16 : 11) : 6}px`, borderRadius: big ? 8 : 6, border: `1px solid ${bd}`, background: bg, color: fg,
    font: `${big ? 600 : 500} ${big ? 13 : 12}px/1 var(--font)`, textDecoration: 'none', whiteSpace: 'nowrap', boxSizing: 'border-box', opacity: disabled ? 0.45 : 1, pointerEvents: disabled ? 'none' : undefined, ...style };
  const body = <>{icon ? <Icon n={icon} s={14} /> : null}{children}</>;
  if (href) return <a href={href} style={css} aria-label={children ? undefined : label} title={title}>{body}</a>;
  return <button type="button" style={css} aria-label={children ? undefined : label} title={title} onClick={onClick} disabled={disabled}>{body}</button>;
}

/** A panel: a 34 px header (a title or tabs, then things on the right) over a body. */
export function Panel({ title, tabs, tab, onTab, right, style, pad = 0, children, bodyStyle }: { title?: ReactNode; tabs?: string[]; tab?: string; onTab?: (t: string) => void; right?: ReactNode; style?: Css; pad?: number; children?: ReactNode; bodyStyle?: Css }) {
  return (
    <section style={{ background: 'var(--pan)', display: 'flex', flexDirection: 'column', minWidth: 0, minHeight: 0, overflow: 'hidden', ...style }}>
      <header style={{ height: 34, flex: 'none', display: 'flex', alignItems: 'center', gap: 16, padding: '0 12px', borderBottom: '1px solid var(--ln)', fontSize: 12, whiteSpace: 'nowrap' }}>
        {tabs ? tabs.map((t, k) => { const on = tab ? t === tab : k === 0; return <button key={t} type="button" onClick={() => onTab?.(t)} style={{ padding: '0 2px', height: 34, display: 'flex', alignItems: 'center', border: 0, background: 'transparent', color: on ? 'var(--ink)' : 'var(--low)', boxShadow: on ? 'inset 0 -2px 0 var(--ink)' : 'none', fontWeight: on ? 600 : 500, fontSize: 12 }}>{t}</button>; })
          : <span style={{ fontWeight: 600, color: 'var(--ink)' }}>{title}</span>}
        <span style={{ flex: 1 }} />
        {right}
      </header>
      <div style={{ flex: 1, minHeight: 0, minWidth: 0, display: 'flex', flexDirection: 'column', padding: pad, boxSizing: 'border-box', ...bodyStyle }}>{children}</div>
    </section>
  );
}

/** A row of choices where one is on (timeframes, venues, modes). */
/** `fill`: the choices share the width; when they do not fit (five venues in Market Watch) the row scrolls sideways
 *  and the chosen one is brought into view. */
export function Seg<T extends string>({ list, value, onChange, h = 26, fill, style, label }: { list: readonly T[] | readonly [T, ReactNode][]; value: T; onChange: (v: T) => void; h?: number; fill?: boolean; style?: Css; label?: string }) {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const b = fill ? box.current?.querySelector<HTMLElement>('[aria-checked="true"]') : null;
    if (b && box.current && box.current.scrollWidth > box.current.clientWidth) b.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }, [value, fill]);
  return (
    <div ref={box} role="radiogroup" aria-label={label} style={{ display: 'flex', gap: 2, background: 'var(--rai)', borderRadius: 8, padding: 3, ...(fill ? { overflowX: 'auto', scrollbarWidth: 'none' } : {}), ...style }}>
      {list.map((x) => { const [v, t] = Array.isArray(x) ? (x as [T, ReactNode]) : [x as T, x as ReactNode]; const on = v === value; return (
        <button key={v} type="button" role="radio" aria-checked={on} onClick={() => onChange(v)} style={{ flex: fill ? '1 0 auto' : undefined, height: h, padding: fill ? '0 5px' : '0 10px', border: 0, borderRadius: 6, font: '600 12px/1 var(--font)', whiteSpace: 'nowrap', background: on ? 'var(--ink)' : 'transparent', color: on ? 'var(--app)' : 'var(--mid)' }}>{t}</button>); })}
    </div>
  );
}

/** A label and its value on one 28 px row. `input` draws the value as a field the person can change. */
export function Field({ label, children, input, style }: { label: ReactNode; children?: ReactNode; input?: boolean; style?: Css }) {
  return (
    <div style={{ display: 'flex', alignItems: 'center', gap: 10, minHeight: 28, fontSize: 12.5, ...style }}>
      <span style={{ color: 'var(--mid)', flex: 'none', width: 92, whiteSpace: 'nowrap' }}>{label}</span>
      <span style={{ flex: 1, minWidth: 0, display: 'flex', alignItems: 'center', gap: 7, height: 28, boxSizing: 'border-box', padding: input ? '0 9px' : 0, borderRadius: 6, border: input ? '1px solid var(--ln)' : 0, background: input ? 'var(--well)' : 'transparent', whiteSpace: 'nowrap', overflow: 'hidden', fontWeight: 500 }}>{children}</span>
    </div>
  );
}

/** A text or number field in the kit's look. */
export function Input({ value, onChange, style, type = 'text', placeholder, label, onEnter, autoFocus, mono }: { value: string; onChange: (v: string) => void; style?: Css; type?: string; placeholder?: string; label?: string; onEnter?: () => void; autoFocus?: boolean; mono?: boolean }) {
  return <input value={value} type={type} placeholder={placeholder} aria-label={label} autoFocus={autoFocus} spellCheck={false} autoComplete="off" onChange={(e) => onChange(e.target.value)} onKeyDown={(e) => { if (e.key === 'Enter') onEnter?.(); }}
    style={{ height: 28, boxSizing: 'border-box', padding: '0 9px', borderRadius: 6, border: '1px solid var(--ln)', background: 'var(--well)', color: 'var(--ink)', fontSize: 12.5, fontFamily: mono ? 'var(--mono)' : 'var(--font)', minWidth: 0, outline: 'none', ...style }} />;
}

export function Check({ on, onChange, children, style }: { on: boolean; onChange?: (v: boolean) => void; children?: ReactNode; style?: Css }) {
  return (
    <button type="button" role="checkbox" aria-checked={on} onClick={() => onChange?.(!on)} style={{ display: 'flex', alignItems: 'center', gap: 8, minHeight: 24, border: 0, background: 'transparent', padding: 0, fontSize: 12.5, color: 'var(--ink)', textAlign: 'left', ...style }}>
      <span style={{ width: 15, height: 15, borderRadius: 4, flex: 'none', display: 'grid', placeItems: 'center', background: on ? 'var(--up)' : 'transparent', border: `1px solid ${on ? 'var(--up)' : 'var(--low)'}`, color: 'var(--inkon)' }}>{on ? <Icon n="check" s={12} w={2.2} /> : null}</span>
      {children}
    </button>
  );
}

export const Grow = () => <span style={{ flex: 1 }} />;

/** Put text on the clipboard: the modern way, then the old one (a web view may refuse the first). */
export async function copyText(text: string): Promise<boolean> {
  try { await navigator.clipboard.writeText(text); return true; } catch { /* try the old way */ }
  const t = document.createElement('textarea');
  t.value = text;
  t.style.cssText = 'position:fixed;left:0;top:0;opacity:0';
  document.body.appendChild(t);
  t.select();
  let ok = false;
  try { ok = document.execCommand('copy'); } catch { ok = false; }
  t.remove();
  return ok;
}

/** A table in the kit's 25 px rows. `widths` are percents; a cell may be anything. `onRow` makes rows clickable. */
export function Table({ head, rows, widths, onRow, rowStyle, style }: { head: ReactNode[]; rows: ReactNode[][]; widths?: number[]; onRow?: (i: number) => void; rowStyle?: (i: number) => Css | undefined; style?: Css }) {
  return (
    <table className="t" style={style}>
      <thead><tr>{head.map((h, i) => <th key={i} scope="col" style={{ width: widths ? widths[i] + '%' : undefined }}>{h || <br />}</th>)}</tr></thead>
      <tbody>{rows.map((r, i) => <tr key={i} className={onRow ? 'pick' : undefined} onClick={onRow ? () => onRow(i) : undefined} style={rowStyle?.(i)}>{r.map((c, j) => <td key={j}>{c}</td>)}</tr>)}</tbody>
    </table>
  );
}

/** Text in a colour (and weight): the kit's `sp`. */
export function Sp({ c, w, children, style }: { c?: string; w?: number; children?: ReactNode; style?: Css }) { return <span style={{ color: c || 'var(--ink)', fontWeight: w, ...style }}>{children}</span>; }

/** The one very large figure of a screen. */
export function Big({ children, size = 72, c, style }: { children?: ReactNode; size?: number; c?: string; style?: Css }) {
  return <div style={{ fontSize: size, lineHeight: 1.02, fontWeight: 650, letterSpacing: '-.035em', color: c || 'var(--ink)', whiteSpace: 'nowrap', ...style }}>{children}</div>;
}

/** A solid tile with dark text, for figures read from far away. */
export function Tile({ label, children, bg = 'var(--up)', style }: { label: ReactNode; children?: ReactNode; bg?: string; style?: Css }) {
  return <div style={{ background: bg, color: '#060708', borderRadius: 8, padding: '9px 12px', minWidth: 0, ...style }}><div style={{ fontSize: 11.5, fontWeight: 500, opacity: 0.8, whiteSpace: 'nowrap' }}>{label}</div><div style={{ fontSize: 22, fontWeight: 650, letterSpacing: '-.02em', whiteSpace: 'nowrap' }}>{children}</div></div>;
}

/** What a screen shows while it waits, when it has nothing, or when something failed: said plainly, with a way out. */
export function Note({ title, children, action, tone = 'low' }: { title: ReactNode; children?: ReactNode; action?: ReactNode; tone?: 'low' | 'dn' }) {
  return (
    <div style={{ flex: 1, minHeight: 0, display: 'grid', placeItems: 'center', padding: 24 }}>
      <div style={{ maxWidth: 420, textAlign: 'center', display: 'flex', flexDirection: 'column', alignItems: 'center', gap: 8 }}>
        <div style={{ fontSize: 15, fontWeight: 600, color: tone === 'dn' ? 'var(--dn)' : 'var(--ink)' }}>{title}</div>
        {children ? <div style={{ fontSize: 12.5, color: 'var(--mid)', lineHeight: 1.5 }}>{children}</div> : null}
        {action ? <div style={{ marginTop: 6, display: 'flex', gap: 8 }}>{action}</div> : null}
      </div>
    </div>
  );
}

/** A value that follows another after a pause: for search boxes and sliders that ask the host. */
export function useDebounced<T>(v: T, ms = 120): T {
  const [d, set] = useState(v);
  useEffect(() => { const t = setTimeout(() => set(v), ms); return () => clearTimeout(t); }, [v, ms]);
  return d;
}

/** A slider row: label, range, value. The kit's `row`. */
export function Slider({ label, value, min, max, step = 1, unit = '', onChange, show }: { label: ReactNode; value: number; min: number; max: number; step?: number; unit?: string; onChange: (v: number) => void; show?: (v: number) => string }) {
  const text = show ? show(value) : (Math.abs(value) >= 1e4 ? String(Math.round(value)) : String(+(+value).toFixed(4))) + unit;
  return (
    <div style={{ display: 'grid', gridTemplateColumns: '104px minmax(0,1fr) 62px', gap: 12, alignItems: 'center', height: 32, fontSize: 13 }}>
      <span style={{ color: 'var(--mid)', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>{label}</span>
      <input type="range" min={min} max={max} step={step} value={value} aria-label={typeof label === 'string' ? label : undefined} onChange={(e) => onChange(+e.target.value)} />
      <span style={{ textAlign: 'right', fontWeight: 650, fontSize: 15, whiteSpace: 'nowrap' }}>{text}</span>
    </div>
  );
}

// ---- the second set of the design kit (v2a.py: card, pills, b2), used by the bot, test and paper screens

/** A rounded panel with no header: the screens of one bot are made of these. */
export function Card({ children, style }: { children?: ReactNode; style?: Css }) {
  return <section style={{ borderRadius: 10, background: 'var(--pan)', minWidth: 0, minHeight: 0, overflow: 'hidden', display: 'flex', flexDirection: 'column', ...style }}>{children}</section>;
}

/** A row of choices where one is lit (the kit's `pills`). `onBg` / `onFg` colour the lit one (Buy is blue, Sell orange). */
export function Pills<T extends string>({ list, value, onChange, h = 30, onBg = 'var(--ink)', onFg = 'var(--app)', label }: { list: readonly T[] | readonly [T, ReactNode][]; value: T; onChange: (v: T) => void; h?: number; onBg?: string; onFg?: string; label?: string }) {
  return (
    <div role="radiogroup" aria-label={label} style={{ display: 'flex', gap: 2, background: 'var(--rai)', borderRadius: 8, padding: 3 }}>
      {list.map((it) => {
        const [v, t] = (Array.isArray(it) ? it : [it, it]) as [T, ReactNode], on = v === value;
        return <button key={v} type="button" role="radio" aria-checked={on} onClick={() => onChange(v)} style={{ height: h - 6, padding: '0 11px', border: 0, borderRadius: 6, background: on ? onBg : 'transparent', color: on ? onFg : 'var(--mid)', font: '600 12px/1 var(--font)', whiteSpace: 'nowrap' }}>{t}</button>;
      })}
    </div>
  );
}

type B2Props = { kind?: 'plain' | 'main' | 'ghost' | 'ink' | 'bad'; icon?: IconName; to?: string; h?: number; style?: Css; children?: ReactNode; onClick?: () => void; disabled?: boolean; label?: string; title?: string };
/** The kit's second button (`b2`): 34 px, or 44 px when `h` is 40 or more. `main` is the yellow one: one per screen. `to` makes it a link to a route. */
export function B2({ kind = 'plain', icon, to, h = 34, style, children, onClick, disabled, label, title }: B2Props) {
  const [bg, fg] = { plain: ['var(--rai)', 'var(--ink)'], main: ['var(--yel)', '#060708'], ghost: ['transparent', 'var(--mid)'], ink: ['var(--ink)', 'var(--app)'], bad: ['var(--dn)', 'var(--inkon)'] }[kind];
  const css: Css = { display: 'inline-flex', alignItems: 'center', justifyContent: 'center', gap: 8, height: h, padding: `0 ${h < 40 ? 14 : 20}px`, border: 0, borderRadius: 8, background: bg, color: fg,
    font: `${kind === 'main' ? 650 : 550} ${h < 40 ? 13 : 15}px/1 var(--font)`, textDecoration: 'none', whiteSpace: 'nowrap', boxSizing: 'border-box', opacity: disabled ? 0.45 : 1, pointerEvents: disabled ? 'none' : undefined, ...style };
  const body = <>{icon ? <Icon n={icon} s={15} /> : null}{children}</>;
  if (to !== undefined) return <a href={'#/' + to} style={css} aria-label={children ? undefined : label} title={title}>{body}</a>;
  return <button type="button" style={css} aria-label={children ? undefined : label} title={title} onClick={onClick} disabled={disabled}>{body}</button>;
}

/** Ask before something that can not be undone. `onYes` may be async; the box closes when it is done. */
export function Confirm({ title, children, yes, onYes, onNo, bad = true }: { title: ReactNode; children?: ReactNode; yes: string; onYes: () => void | Promise<void>; onNo: () => void; bad?: boolean }) {
  return (
    <div role="dialog" aria-modal="true" onClick={(e) => { if (e.target === e.currentTarget) onNo(); }} style={{ position: 'fixed', inset: 0, zIndex: 60, background: 'rgba(0,0,0,.5)', display: 'grid', placeItems: 'center' }}>
      <div style={{ width: 400, maxWidth: '90vw', background: 'var(--pan)', border: '1px solid var(--ln)', borderRadius: 14, padding: 20, boxSizing: 'border-box' }}>
        <div style={{ fontSize: 17, fontWeight: 650, letterSpacing: '-.02em' }}>{title}</div>
        {children ? <div style={{ fontSize: 13, color: 'var(--mid)', lineHeight: 1.5, marginTop: 8 }}>{children}</div> : null}
        <div style={{ display: 'flex', justifyContent: 'flex-end', gap: 8, marginTop: 18 }}><B2 onClick={onNo}>Cancel</B2><B2 kind={bad ? 'bad' : 'ink'} onClick={() => void onYes()}>{yes}</B2></div>
      </div>
    </div>
  );
}
