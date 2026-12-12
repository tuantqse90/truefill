// A canvas that stays sharp: sized to its box, scaled for the screen's pixel ratio, repainted when the box or the
// theme changes. `paint(g, w, h)` draws in CSS pixels.
import { CSSProperties, forwardRef, useEffect, useImperativeHandle, useRef } from 'react';
import { onTheme } from '../theme';

export type Paint = (g: CanvasRenderingContext2D, w: number, h: number) => void;
export type SurfaceHandle = { paint: () => void; el: HTMLCanvasElement | null };

type Props = { paint: Paint; style?: CSSProperties; label?: string } & Omit<React.CanvasHTMLAttributes<HTMLCanvasElement>, 'style'>;

export const Surface = forwardRef<SurfaceHandle, Props>(function Surface({ paint, style, label, ...rest }, ref) {
  const el = useRef<HTMLCanvasElement>(null), fn = useRef(paint), raf = useRef(0);
  fn.current = paint;
  const draw = () => {
    cancelAnimationFrame(raf.current);
    raf.current = requestAnimationFrame(() => {
      const c = el.current;
      if (!c) return;
      const r = c.getBoundingClientRect(), k = Math.min(window.devicePixelRatio || 1, 3), w = Math.max(1, Math.round(r.width)), h = Math.max(1, Math.round(r.height));
      if (c.width !== Math.round(w * k) || c.height !== Math.round(h * k)) { c.width = Math.round(w * k); c.height = Math.round(h * k); }
      const g = c.getContext('2d');
      if (!g) return;
      g.setTransform(k, 0, 0, k, 0, 0);
      g.clearRect(0, 0, w, h);
      fn.current(g, w, h);
    });
  };
  useImperativeHandle(ref, () => ({ paint: draw, get el() { return el.current; } }));
  useEffect(() => {
    const c = el.current;
    if (!c) return;
    const ro = new ResizeObserver(draw);
    ro.observe(c);
    const off = onTheme(draw);
    draw();
    return () => { ro.disconnect(); off(); cancelAnimationFrame(raf.current); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  useEffect(draw);
  return <canvas ref={el} role="img" aria-label={label} style={{ display: 'block', width: '100%', height: '100%', ...style }} {...rest} />;
});

/** Where the pointer is inside an element, in CSS pixels. */
export function pt(el: Element, e: { clientX: number; clientY: number }): [number, number] {
  const r = el.getBoundingClientRect();
  return [e.clientX - r.left, e.clientY - r.top];
}
