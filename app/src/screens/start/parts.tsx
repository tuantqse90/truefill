// What the start screens share: the window's buttons, the large title, the way out to the chart.
import { CSSProperties, ReactNode } from 'react';
import { useApp } from '../../app';
import { go } from '../../router';

type Css = CSSProperties;
const inApp = () => !!(window as any).__TAURI_INTERNALS__;

/** The window's three buttons, drawn only in a browser (the app's window has real ones). */
export function Lights() {
  if (inApp()) return null;
  return <div aria-hidden="true" style={{ position: 'absolute', left: 20, top: 20, zIndex: 2, display: 'flex', gap: 8 }}>{['#EC6A5E', '#F4BF4F', '#61C554'].map((c) => <span key={c} style={{ width: 12, height: 12, borderRadius: '50%', background: c }} />)}</div>;
}

export function H1({ children, s = 60 }: { children: ReactNode; s?: number }) {
  return <h1 style={{ margin: 0, fontSize: s, lineHeight: 1.02, fontWeight: 650, letterSpacing: '-.036em', textWrap: 'balance' } as Css}>{children}</h1>;
}

/** A text link of the start screens (underlined, the kit's plain `a`). */
export const LINK: Css = { color: 'var(--mid)', textDecoration: 'underline', border: 0, background: 'transparent', padding: 0, font: 'inherit', cursor: 'pointer' };

/** Leave the start screens for the app: the first visit is over, so they do not come back by themselves. */
export function useEnter() {
  const { set } = useApp();
  return async (to = '') => { try { await set({ setup_done: true }); } catch { /* the chart still opens */ } go(to); };
}

/** What went wrong, under the control that caused it. */
export function Wrong({ children }: { children: ReactNode }) {
  return children ? <div role="alert" style={{ fontSize: 14, lineHeight: 1.45, color: 'var(--dn)', maxWidth: 440 }}>{children}</div> : null;
}
