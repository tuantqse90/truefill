// The working chart: bars with indicators stacked under them. Drag to move, wheel to zoom, point to read values.
import { CSSProperties, ReactNode, useEffect, useRef, useState } from 'react';
import { clamp } from '../fmt';
import { Bars, Item, stack, StackOpts, StackOut } from './draw';
import { pt, Surface, SurfaceHandle } from './Surface';

export type View = { n: number; to: number };
type Props = {
  bars: Bars; items: Item[];
  /** Bars shown and the bar at the right edge. Left out: the last 190 bars. Change `resetKey` to go back to it. */
  start?: View; resetKey?: unknown;
  opts?: StackOpts; style?: CSSProperties;
  /** Hears the bar under the pointer (or the last bar) and the layout after every paint. */
  onPaint?: (g: StackOut, i: number) => void;
  /** Draw more on top (trades, levels). Gets the layout of the panes. */
  over?: (g: CanvasRenderingContext2D, out: StackOut, view: View) => void;
  onPick?: (i: number, price: number) => void;
  /** How many pixels at the top the words over the chart take. Asked after every paint, since their rows depend on what they say. */
  words?: () => number;
  children?: ReactNode;
};

export function StackChart({ bars, items, start, resetKey, opts, style, onPaint, over, onPick, words, children }: Props) {
  const view = useRef<View>(start || { n: Math.min(190, Math.max(30, bars.n)), to: bars.n + 8 });
  const s = useRef<SurfaceHandle>(null), hov = useRef<[number, number] | null>(null), drag = useRef<[number, number, boolean] | null>(null), G = useRef<StackOut | null>(null), top = useRef(0);
  const [, bump] = useState(0);
  useEffect(() => { view.current = start || { n: Math.min(190, Math.max(30, bars.n)), to: bars.n + 8 }; s.current?.paint();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [resetKey, bars.n]);
  const paint = (g: CanvasRenderingContext2D, w: number, h: number) => {
    if (!bars.n) return;
    const v = view.current;
    const draw = () => {
      const out = stack(g, w, h, bars, items, [v.to - v.n, v.to], { ...opts, top: top.current, hov: hov.current });
      G.current = out;
      over?.(g, out, v);
      onPaint?.(out, out.i ?? bars.n - 1);
    };
    draw();
    const t = words?.() ?? 0;
    if (t !== top.current) { top.current = t; draw(); }
  };
  const again = () => s.current?.paint();
  return (
    <div style={{ position: 'relative', minWidth: 0, minHeight: 0, flex: 1, ...style }}>
      <Surface ref={s} paint={paint} label="Price chart" style={{ cursor: 'crosshair' }}
        onPointerMove={(e) => { const c = e.currentTarget, q = pt(c, e), g = G.current; if (drag.current && g) { if (Math.abs(q[0] - drag.current[0]) > 3) drag.current[2] = true; view.current.to = clamp(drag.current[1] - (q[0] - drag.current[0]) / g[0].bw, view.current.n * 0.6, bars.n + view.current.n * 0.5); } hov.current = q; again(); }}
        onPointerLeave={() => { hov.current = null; again(); }}
        onPointerDown={(e) => { const c = e.currentTarget; drag.current = [pt(c, e)[0], view.current.to, false]; try { c.setPointerCapture(e.pointerId); } catch { /* not a real pointer */ } }}
        onPointerUp={(e) => { const d = drag.current, g = G.current; drag.current = null; if (d && !d[2] && g && onPick) { const q = pt(e.currentTarget, e); if (q[0] < g.W && q[1] < g[0].h) onPick(clamp(g[0].at(q[0]), 0, bars.n - 1), g[0].inv(q[1])); } }}
        onWheel={(e) => { const g = G.current; if (!g) return; const v = view.current, a = g[0].at(pt(e.currentTarget, e)[0]), n = clamp(v.n * (e.deltaY > 0 ? 1.1 : 0.9), 30, Math.max(60, Math.min(3000, bars.n * 1.2))); v.to = a + (v.to - a) * n / v.n; v.n = n; again(); bump((x) => x + 1); }} />
      {children}
    </div>
  );
}
