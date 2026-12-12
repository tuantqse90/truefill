// A bot's trades on the price pane: the stretch each trade was open (tinted by whether it won), an arrow where it
// went in, its profit where it came out. Ported from the design kit's candleChart.
import { alpha, FONT, P } from '../theme';
import { clamp, money } from '../fmt';
import { Bars, PaneOut } from './draw';

/** A trade as the tester reports it. `open` marks the one still open at the end of a paper run. */
export type Trade = { side: number; t_in: number; t_out: number; inp: number; out: number; q: number; why: string; fee: number; fund: number; net: number; open?: boolean };

/** The bar that holds a time (bars are sorted). */
export function barAt(t: ArrayLike<number>, when: number): number {
  let a = 0, b = t.length - 1;
  while (a < b) { const m = (a + b + 1) >> 1; if (t[m] <= when) a = m; else b = m - 1; }
  return a;
}

/**
 * Draw trades over a price pane that `pane` / `stack` has just drawn. `box` is the pane's rectangle [x, y, w, h];
 * `v` the bars in view [from, to]; `upTo` hides everything after that bar (Replay); `labels` = profit boxes.
 */
export function drawTrades(g: CanvasRenderingContext2D, R: PaneOut, box: [number, number, number, number], d: Bars, trades: Trade[], v: [number, number], o: { upTo?: number; px?: number; labels?: boolean } = {}) {
  const p = P(), [x0, y0, W, H] = box, last = o.upTo, { X, Y, bw } = R;
  const at = trades.map((t) => [barAt(d.t, t.t_in), barAt(d.t, t.t_out)] as const);
  g.save(); g.beginPath(); g.rect(x0, y0, W, H); g.clip();
  trades.forEach((t, k) => {
    const i = at[k][0], j = t.open ? (last ?? d.n - 1) : at[k][1];
    if (j < v[0] - 2 || i > v[1] || (last !== undefined && i > last)) return;
    const cut = last !== undefined && j > last, e = cut ? last! : j, px = cut || t.open ? (o.px ?? d.c[Math.min(e, d.n - 1)]) : t.out;
    const c = t.side * (px - t.inp) >= 0 ? p.up : p.dn, x = X(i), x2 = Math.max(x + 3, X(e)), y = Y(t.inp), y2 = Y(px);
    g.fillStyle = alpha(c, 0.2); g.fillRect(x, Math.min(y, y2), x2 - x, Math.abs(y2 - y));
    g.strokeStyle = alpha(c, 0.9); g.lineWidth = 1; g.beginPath(); g.moveTo(x, y); g.lineTo(x2, y); g.moveTo(x, y2); g.lineTo(x2, y2); g.stroke();
  });
  trades.forEach((t, k) => {
    const i = at[k][0];
    if (i < v[0] || i > v[1] || (last !== undefined && i > last)) return;
    const s = t.side > 0 ? 1 : -1, x = X(i), y = s > 0 ? Y(d.l[i]) + 8 : Y(d.h[i]) - 8;
    g.fillStyle = s > 0 ? p.up : p.dn; g.beginPath(); g.moveTo(x, y); g.lineTo(x - 5.5, y + s * 9); g.lineTo(x + 5.5, y + s * 9); g.fill();
  });
  if (o.labels !== false && bw >= 2) {
    const boxes: [number, number, number][] = [];
    g.font = '600 12px ' + FONT; g.textAlign = 'center'; g.textBaseline = 'middle';
    trades.forEach((t, k) => {
      const j = at[k][1];
      if (t.open || j < v[0] || j > v[1] || (last !== undefined && j > last)) return;
      const s = t.side > 0 ? 1 : -1, tx = money(t.net, 0), tw = g.measureText(tx).width + 12, x = clamp(X(j), x0 + tw / 2, x0 + W - tw / 2);
      let y = s > 0 ? Y(d.h[j]) - 18 : Y(d.l[j]) + 18;
      for (let q = 0; q < 6 && boxes.some((b) => Math.abs(b[0] - x) < (b[2] + tw) / 2 + 3 && Math.abs(b[1] - y) < 23); q++) y += s > 0 ? -23 : 23;
      boxes.push([x, y, tw]);
      g.fillStyle = t.net >= 0 ? p.up : p.dn; g.beginPath(); g.roundRect(x - tw / 2, y - 10, tw, 20, 5); g.fill();
      g.fillStyle = p.well; g.fillText(tx, x, y + 0.5);
    });
  }
  g.restore();
}
