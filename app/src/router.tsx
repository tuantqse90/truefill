// Hash routes (#/bots/ma_cross.py/code): they work the same in the app's window and in a browser.
import { ComponentType, CSSProperties, LazyExoticComponent, ReactNode, useEffect, useState } from 'react';

export type Params = Record<string, string>;
export type Screen = ComponentType<{ params: Params; query: URLSearchParams }>;
export type Route = {
  /** `bots`, `bot/:file/code`, … (no leading slash). `:name` matches one part. */
  path: string;
  screen: LazyExoticComponent<Screen> | Screen;
  /** Which item of the top bar is lit. */
  nav?: 'Chart' | 'Bots' | 'Paper' | 'Data' | 'Docs';
  /** A full-window screen with no top bar (welcome, sign in). */
  bare?: boolean;
  /** The window title. */
  title?: string;
};

export function here(): { path: string; query: URLSearchParams } {
  const h = location.hash.replace(/^#\/?/, ''), [p, q = ''] = h.split('?');
  return { path: p.replace(/\/+$/, ''), query: new URLSearchParams(q) };
}

/** Go to a screen: `go('bots')`, `go('bot/ma_cross.py/code')`. `replace` does not add a step to Back. */
export function go(path: string, replace = false) {
  const h = '#/' + path.replace(/^#?\/?/, '');
  if (replace) history.replaceState(null, '', h); else location.hash = h;
  if (replace) window.dispatchEvent(new HashChangeEvent('hashchange'));
}

export function useRoute() {
  const [r, set] = useState(here);
  useEffect(() => { const f = () => set(here()); window.addEventListener('hashchange', f); return () => window.removeEventListener('hashchange', f); }, []);
  return r;
}

export function match(routes: Route[], path: string): { route: Route; params: Params } | null {
  const parts = path ? path.split('/').map(decodeURIComponent) : [];
  for (const route of routes) {
    const want = route.path ? route.path.split('/') : [];
    if (want.length !== parts.length) continue;
    const params: Params = {};
    if (want.every((w, i) => (w[0] === ':' ? ((params[w.slice(1)] = parts[i]), true) : w === parts[i]))) return { route, params };
  }
  return null;
}

/** A link to a screen. */
export function A({ to, children, style, label, title, className, onClick }: { to: string; children?: ReactNode; style?: CSSProperties; label?: string; title?: string; className?: string; onClick?: () => void }) {
  return <a href={'#/' + to} aria-label={label} title={title} className={className} style={style} onClick={onClick}>{children}</a>;
}

/** A part of a path, safely (file names may hold dots and spaces). */
export const seg = (s: string) => encodeURIComponent(s);
