// The palette as plain colours, for canvas code (CSS variables can not be read by a 2D context).
export type Palette = Record<'inkon' | 'app' | 'pan' | 'rai' | 'well' | 'ln' | 'ink' | 'mid' | 'low' | 'up' | 'dn' | 'tr' | 'yel' | 'sel' | 'btn' | 'btnt' | 'grid', string> & { dark: boolean };

const KEYS = ['inkon', 'app', 'pan', 'rai', 'well', 'ln', 'ink', 'mid', 'low', 'up', 'dn', 'tr', 'yel', 'sel', 'btn', 'btnt', 'grid'] as const;
let cache: Palette | null = null;
const heard = new Set<() => void>();

/** The colours of the theme in use. Cheap: read once, dropped when the theme changes. */
export function P(): Palette {
  if (cache) return cache;
  const s = getComputedStyle(document.documentElement), o: any = {};
  for (const k of KEYS) o[k] = s.getPropertyValue('--' + k).trim() || '#000000';
  o.dark = document.documentElement.dataset.theme !== 'light';
  return (cache = o);
}

export type Theme = 'dark' | 'light' | 'system';

let chosen: Theme = 'dark';
// "Same as macOS" follows the system while the app is open
if (typeof matchMedia === 'function') matchMedia('(prefers-color-scheme: light)').addEventListener('change', () => { if (chosen === 'system') setTheme('system'); });

export function setTheme(t: Theme) {
  chosen = t;
  const real = t === 'system' ? (matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark') : t;
  document.documentElement.dataset.theme = real;
  cache = null;
  heard.forEach((f) => f());
}

/** Call `f` whenever the theme changes (canvases repaint). Returns the way to stop. */
export function onTheme(f: () => void) { heard.add(f); return () => { heard.delete(f); }; }

export const FONT = "-apple-system,BlinkMacSystemFont,Inter,'Segoe UI',sans-serif";
export const MONO = "ui-monospace,'SF Mono',Menlo,Consolas,monospace";

/** A `#rrggbb` colour with opacity. */
export const alpha = (c: string, a: number) => { const n = parseInt(c.slice(1), 16); return `rgba(${n >> 16},${(n >> 8) & 255},${n & 255},${a})`; };
