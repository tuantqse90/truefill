// What the start screens share: the frame (the name on the left, a picture of the market on the right), the
// large title, the way out to the chart. The design kit's `start`, `h1`, `para` (v2b.py).
import { CSSProperties, ReactNode, useEffect, useMemo, useRef } from 'react';
import { useApp } from '../../app';
import { Bars, nums } from '../../chart/draw';
import { Surface, SurfaceHandle } from '../../chart/Surface';
import { go } from '../../router';
import { useRpc } from '../../rpc';
import { P } from '../../theme';
import { B2, Mark } from '../../ui';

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

export function Para({ children, w = 440, s = 16 }: { children: ReactNode; w?: number; s?: number }) {
  return <p style={{ margin: 0, fontSize: s, lineHeight: 1.5, color: 'var(--mid)', maxWidth: w }}>{children}</p>;
}

/** A text link of the start screens (underlined, the kit's plain `a`). */
export const LINK: Css = { color: 'var(--mid)', textDecoration: 'underline', border: 0, background: 'transparent', padding: 0, font: 'inherit', cursor: 'pointer' };

/** Leave the start screens for the app: the first visit is over, so they do not come back by themselves. */
export function useEnter() {
  const { set } = useApp();
  return async (to = '') => { try { await set({ setup_done: true }); } catch { /* the chart still opens */ } go(to); };
}

/** The way past every start screen: nothing in the app needs an account. */
export function Without({ style }: { style?: Css }) {
  const enter = useEnter();
  return <button type="button" onClick={() => void enter()} style={{ ...LINK, fontSize: 15, alignSelf: 'flex-start', ...style }}>Continue without an account</button>;
}

type BarsAnswer = { n: number; t: number[]; o: (number | null)[]; h: (number | null)[]; l: (number | null)[]; c: (number | null)[] };
const SPAN = 72;

/** The right side: the candles of the market on this Mac, drifting slowly. Nothing is drawn until the host answers. */
function Stage({ still, t0 }: { still: boolean; t0: number }) {
  const { state } = useApp(), m = state.settings.market;
  const bars = useRpc<BarsAnswer>('market.bars', { market: m, last: 480, x: [] }, [m.venue, m.symbol, m.tf]);
  const d: Bars | null = useMemo(() => (bars.data && bars.data.n > 1 ? { n: bars.data.n, t: bars.data.t, o: nums(bars.data.o), h: nums(bars.data.h), l: nums(bars.data.l), c: nums(bars.data.c) } : null), [bars.data]);
  const surf = useRef<SurfaceHandle>(null), t = useRef(t0), view = useRef<[number, number] | null>(null);
  useEffect(() => { view.current = null; }, [d]);
  useEffect(() => {
    if (still || !d || matchMedia('(prefers-reduced-motion: reduce)').matches) return;
    let raf = 0, last = 0;
    const tick = (now: number) => {
      raf = requestAnimationFrame(tick);
      if (document.hidden || now - last < 1000 / 24 - 2) return;
      t.current += last ? Math.min(100, now - last) / 1000 : 0.016;
      last = now;
      surf.current?.paint();
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [still, d]);
  const paint = (g: CanvasRenderingContext2D, w: number, h: number) => {
    const p = P();
    g.fillStyle = p.app;
    g.fillRect(0, 0, w, h);
    if (!d) return;
    const span = Math.min(SPAN, d.n), room = d.n - span, at = ((1 - Math.cos(t.current * 0.045)) / 2) * room;
    const a = Math.max(0, Math.floor(at) - 1), z = Math.min(d.n, Math.ceil(at + span) + 1);
    // the price range of the bars in view, followed softly so the picture never jumps
    let lo = Infinity, hi = -Infinity;
    for (let i = a; i < z; i++) { if (d.l[i] < lo) lo = d.l[i]; if (d.h[i] > hi) hi = d.h[i]; }
    if (!(hi > lo)) return;
    const v = view.current;
    if (v) { lo = v[0] + (lo - v[0]) * 0.06; hi = v[1] + (hi - v[1]) * 0.06; }
    view.current = [lo, hi];
    const pad = (hi - lo) * 0.16, Y = (x: number) => ((hi + pad - x) / (hi - lo + 2 * pad)) * h, bw = w / span, body = Math.max(1, bw * 0.66);
    for (let i = a; i < z; i++) {
      const o = d.o[i], c = d.c[i];
      if (o !== o || c !== c) continue;
      const x = (i - at + 0.5) * bw, top = Y(Math.max(o, c)), end = Y(Math.min(o, c));
      g.fillStyle = c >= o ? p.up : p.dn;
      g.fillRect(x - 1, Y(d.h[i]), 2, Math.max(1, Y(d.l[i]) - Y(d.h[i])));
      g.fillRect(x - body / 2, top, body, Math.max(2, end - top));
    }
  };
  return <Surface ref={surf} paint={paint} label={d ? `${m.symbol} candles on this Mac` : undefined} />;
}

/** The frame of Welcome, Create account, Recovery key and Sign in: 620 px of words on the left, the market on the right. */
export function Start({ children, still = true, t0 = 6 }: { children: ReactNode; still?: boolean; t0?: number }) {
  return (
    <div style={{ flex: 1, minHeight: 0, position: 'relative', overflow: 'hidden', background: 'var(--app)', color: 'var(--ink)', fontSize: 14, lineHeight: 1.45 }}>
      <div data-tauri-drag-region style={{ position: 'absolute', left: 0, right: 0, top: 0, height: 52, zIndex: 1 }} />
      <Lights />
      <div style={{ position: 'absolute', inset: '0 0 0 620px' }}><Stage still={still} t0={t0} /></div>
      <div style={{ position: 'absolute', left: 0, top: 0, bottom: 0, width: 620, boxSizing: 'border-box', padding: '0 72px', background: 'var(--app)', display: 'flex', flexDirection: 'column', overflowY: 'auto' }}>
        <div style={{ height: 120, flex: 'none', display: 'flex', alignItems: 'flex-end', gap: 10, fontSize: 22, fontWeight: 650, letterSpacing: '-.02em' }}><Mark s={28} />Truefill</div>
        {children}
      </div>
    </div>
  );
}

/** The column under the name: centred, the kit's gaps. */
export function Col({ children, gap, bottom = 40 }: { children: ReactNode; gap: number; bottom?: number }) {
  return <div style={{ flex: 1, position: 'relative', zIndex: 2, display: 'flex', flexDirection: 'column', justifyContent: 'center', gap, paddingBottom: bottom }}>{children}</div>;
}

/** The start screens' large buttons (the kit's 54 px `b2`). */
export const BIG: Css = { width: '100%', fontSize: 17, borderRadius: 12 };

/** A start screen opened by someone who is signed in already: say so, and show the ways on. */
export function SignedIn({ name }: { name: string }) {
  const enter = useEnter();
  return (
    <Col gap={24}>
      <H1 s={64}>Signed in as {name}</H1>
      <div style={{ display: 'flex', flexDirection: 'column', gap: 10, width: 320 }}>
        <B2 kind="main" h={54} style={BIG} onClick={() => void enter()}>Open the chart</B2>
        <B2 to="account" h={54} style={BIG}>Account</B2>
      </div>
    </Col>
  );
}

/** What went wrong, under the control that caused it. */
export function Wrong({ children }: { children: ReactNode }) {
  return children ? <div role="alert" style={{ fontSize: 14, lineHeight: 1.45, color: 'var(--dn)', maxWidth: 440 }}>{children}</div> : null;
}

/** The three things true of an account in this version. */
export const TRUE_OF_AN_ACCOUNT = ['No email, no phone, no password', 'The key stays in the keychain of this Mac', 'Nothing is sent anywhere'];
