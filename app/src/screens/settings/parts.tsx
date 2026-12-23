// What Settings and Your files share: the two large tabs, the titled card, the row with an icon, the switch.
// The design kit's `subnav`, `ttl`, `big_row`, `sw` (v2b.py).
import { CSSProperties, ReactNode } from 'react';
import { A } from '../../router';
import { Coin, Grow, Icon, IconName } from '../../ui';

type Css = CSSProperties;

export const CARD: Css = { borderRadius: 14 };

type Tab = 'Settings' | 'Your files';
const TABS: [Tab, string][] = [['Settings', 'settings'], ['Your files', 'files']];

/** Settings and Your files, as two large words: the one in ink is the screen you are on. */
export function Subnav({ on }: { on: Tab }) {
  return (
    <nav aria-label="Settings" style={{ display: 'flex', gap: 4, padding: '16px 12px 8px', alignItems: 'center', flex: 'none' }}>
      {TABS.map(([t, to]) => <A key={t} to={to} style={{ fontSize: 34, lineHeight: 1.1, fontWeight: 650, letterSpacing: '-.04em', padding: '0 14px 0 0', color: t === on ? 'var(--ink)' : 'var(--low)' }}>{t}</A>)}
    </nav>
  );
}

/** The title of a card, with something on its right. */
export function Ttl({ children, right }: { children: ReactNode; right?: ReactNode }) {
  return <div style={{ display: 'flex', alignItems: 'center', padding: '18px 20px 8px', fontSize: 20, fontWeight: 650, letterSpacing: '-.025em', flex: 'none', minHeight: 30 }}>{children}<Grow />{right}</div>;
}

/** A row of a card: an icon in a rounded square, a name over a line of detail, a control on the right. */
/** `wrap`: a title of unknown length takes a second line instead of being cut off. */
/** A setting on one line. `coin` (a market's symbol) puts that market's logo where the icon is. */
export function BigRow({ icon, coin, title, sub, right, first, wrap }: { icon: IconName; coin?: string; title: ReactNode; sub?: ReactNode; right?: ReactNode; first?: boolean; wrap?: boolean }) {
  return (
    <div style={{ display: 'flex', alignItems: 'center', gap: 14, minHeight: 64, flex: 1, maxHeight: 112, padding: '0 20px', borderTop: first ? 0 : '1px solid var(--grid)' }}>
      {coin ? <Coin s={coin} z={38} /> : <span style={{ width: 38, height: 38, borderRadius: 11, background: 'var(--rai)', display: 'grid', placeItems: 'center', color: 'var(--ink)', flex: 'none' }}><Icon n={icon} s={19} /></span>}
      <span style={{ minWidth: 0 }}>
        <span style={{ display: 'block', fontSize: 16, fontWeight: 600, ...(wrap ? { lineHeight: 1.3 } : { whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }) }}>{title}</span>
        {sub ? <span style={{ display: 'block', fontSize: 13.5, color: 'var(--mid)', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>{sub}</span> : null}
      </span>
      <Grow />
      {right}
    </div>
  );
}

/** On or off. */
export function Switch({ on, onChange, label }: { on: boolean; onChange: (v: boolean) => void; label: string }) {
  return (
    <button type="button" role="switch" aria-checked={on} aria-label={label} onClick={() => onChange(!on)} style={{ width: 42, height: 24, border: 0, borderRadius: 12, background: on ? 'var(--up)' : 'var(--ln)', padding: 3, boxSizing: 'border-box', flex: 'none' }}>
      <span style={{ display: 'block', width: 18, height: 18, borderRadius: '50%', background: '#FFFFFF', transform: on ? 'translateX(18px)' : 'none', transition: 'transform .15s' }} />
    </button>
  );
}

/** The frame both screens sit in. */
export function Page({ on, children }: { on: Tab; children: ReactNode }) {
  return <main style={{ flex: 1, minHeight: 0, display: 'flex', flexDirection: 'column', padding: 8 }}><Subnav on={on} />{children}</main>;
}
