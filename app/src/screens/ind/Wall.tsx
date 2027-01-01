// The picture walls: one wall per group, every indicator drawn on the chart's market with its usual settings.
// Point at a tile and every tile shows that moment; click one for its settings; the round button puts it on the
// chart. The same screen holds the settings sheet (`ind/:id`), open over the wall it was called from.
import { memo, useCallback, useMemo, useRef, useState } from 'react';
import { useApp } from '../../app';
import { Bars, fixPlots, pane, PaneOut, Plot } from '../../chart/draw';
import { pt, Surface } from '../../chart/Surface';
import { clamp, dtime, short } from '../../fmt';
import { A, go, Params } from '../../router';
import { Market, useRpc } from '../../rpc';
import { P } from '../../theme';
import { B2, Icon, Named, Note } from '../../ui';
import { BookWall } from '../../chart/BookInd';
import { Answer, IndBar, Info, marketName, newest, px, Spec, useBars, useChartList, useFigures, useIndList, VIEWS } from './shared';
import { Sheet } from './Sheet';
import { HERE } from '../../ui/os';

/** Bars asked for: the widest picture shows 400 of them. */
const LAST = 402;
/** Columns, rows and pixels per bar of each wall (the design's grids). */
const GRID: Record<string, [number, number, number]> = { mt5: [8, 5, 2.1], avg: [5, 4, 2.5], trend: [5, 4, 2.5], mom: [6, 4, 2.3], vol: [5, 4, 2.5], flow: [5, 4, 2.5], lev: [5, 3, 2.5], perp: [4, 3, 2.5], book: [3, 3, 2.5] };
/** Short names for the small tiles of the MT5 wall, and the names a few go by on their own wall. */
const SHORT: Record<string, string> = { ama: 'AMA', adx: 'ADX', adxw: 'ADX Wilder', dema: 'DEMA', tema: 'TEMA', frama: 'FRAMA', vidya: 'VIDYA', std: 'Deviation', atr: 'ATR', cci: 'CCI', cho: 'Chaikin', osma: 'OsMA', obv: 'OBV', bwm: 'BW MFI', rvi: 'RVI', mfi: 'MFI', ad: 'Acc/Dist' };
const LONG: Record<string, string> = { osma: 'MACD histogram', cci: 'Commodity channel', ppo: 'Percent price', cmo: 'Chande momentum' };

type TileProps = { x: Info; name: string; cat: string; sm: boolean; tw: number; d: Bars | null; ans: Answer | null; back: number | null; on: boolean; venue: string; onBack: (b: number) => void; onOpen: (id: string) => void; onToggle: (id: string) => void };

const Tile = memo(function Tile({ x, name, cat, sm, tw, d, ans, back, on, venue, onBack, onOpen, onToggle }: TileProps) {
  const [over, setOver] = useState(false), R = useRef<PaneOut | null>(null);
  const plots: Plot[] | null = useMemo(() => (ans && !ans.error ? fixPlots(ans.plots) : null), [ans]);
  const ok = !!(d && plots && ans && ans.n === d.n);
  const none = ok ? ans!.none : null, i = ok ? d!.n - 1 - (back || 0) : -1, v = !ok || none ? null : back ? ans!.value[i] : newest(ans!), side = ok && !none && ans!.vote ? ans!.vote[i] : 0;
  // nothing to show at all: the market has no such data (open interest on a venue that does not publish it), or Sessions on long
  // bars (`sess_f` in lvl.rs draws none over 2 hours)
  const blank = ok && ans!.value.every((q) => q === null) && !plots!.some((e) => e.m?.length || e.bx?.length || e.sg?.length || e.zs?.length || e.q?.length);
  return (
    <div data-tile={x.id} onPointerEnter={() => setOver(true)} onPointerLeave={() => setOver(false)} style={{ position: 'relative', background: 'var(--pan)', borderRadius: 12, overflow: 'hidden', display: 'flex', flexDirection: 'column', minWidth: 0, minHeight: 0 }}>
      <div style={{ display: 'flex', alignItems: 'center', gap: 8, padding: sm ? '7px 8px 0 10px' : '9px 10px 0 14px', height: sm ? 24 : 26, flex: 'none' }}>
        <A to={`ind/${x.id}?cat=${cat}`} title={x.about} style={{ fontSize: sm ? 12 : 13.5, fontWeight: 650, letterSpacing: '-.01em', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis', color: 'inherit' }}>{name}{ok && ans!.whose && x.source !== venue ? <span style={{ fontWeight: 500, color: 'var(--low)' }}> on {x.source}</span> : null}</A>
        <span style={{ flex: 1 }} />
        <span data-v="" style={{ fontSize: sm ? 11.5 : 13, fontWeight: 600, whiteSpace: 'nowrap', color: side > 0 ? 'var(--up)' : side < 0 ? 'var(--dn)' : 'var(--mid)' }}>{v === null || v === undefined ? '' : short(v, x.unit)}</span>
      </div>
      <div style={{ flex: 1, minHeight: 0, padding: '4px 0 6px', position: 'relative' }}>
        {ans?.error || none || blank ? <div style={{ position: 'absolute', inset: 0, display: 'grid', placeItems: 'center', padding: '0 14px', textAlign: 'center', fontSize: 12, color: 'var(--low)' }}>{ans?.error ? ans.error.message : none || (x.id === 'sess' ? 'Shows on bars of up to 2 hours' : `${venue} has no data for it`)}</div> : null}
        <Surface label={`${name}: ${x.about}`} style={{ cursor: 'pointer', touchAction: 'auto' }}
          paint={(g, w, h) => {
            if (!ok || none) return;
            const n = Math.round(w / tw), k = VIEWS[x.id], view: [number, number] = [d!.n - (k ? Math.min(k, x.id === 'cross' ? 260 : 400) : n), d!.n + (x.future || 1)];
            const r = pane(g, [0, 0, w, h], d!, plots!, view, { own: x.own, rg: x.range, lv: x.levels, grey: 1, tiny: 1, pad: 0.07, keep: 0.5, thin: w < 220 ? 0.85 : 1 });
            R.current = r;
            if (back !== null) { const j = d!.n - 1 - back; if (j >= view[0]) { const X = r.X(j); g.strokeStyle = P().ink; g.lineWidth = 1; g.beginPath(); g.moveTo(X, 0); g.lineTo(X, h); g.stroke(); } }
          }}
          onPointerMove={(e) => { if (ok && R.current) onBack(d!.n - 1 - clamp(R.current.at(pt(e.currentTarget, e)[0]), 0, d!.n - 1)); }}
          onClick={() => onOpen(x.id)} />
      </div>
      <button type="button" aria-label={on ? `Take ${name} off the chart` : `Put ${name} on the chart`} aria-pressed={on} onClick={() => onToggle(x.id)} onFocus={() => setOver(true)} onBlur={() => setOver(false)}
        style={{ position: 'absolute', right: 8, bottom: 8, width: 24, height: 24, border: 0, borderRadius: '50%', display: 'grid', placeItems: 'center', padding: 0, background: on ? 'var(--up)' : 'var(--rai)', color: on ? 'var(--inkon)' : 'var(--mid)', opacity: on || over ? 1 : 0 }}>
        <Icon n={on ? 'check' : 'plus'} s={14} w={on ? 2.6 : 2} />
      </button>
    </div>
  );
});


export default function Wall({ params, query }: { params: Params; query: URLSearchParams }) {
  const { state, venues } = useApp();
  const m: Market = state.settings.market;
  const all = useIndList(), L = all.data;
  const open: Info | null = params.id && L ? L.indicators.find((x) => x.id === params.id) || null : null;
  const asked = query.get('cat');
  const cat = asked && GRID[asked] ? asked : open ? (open.group === 'mt5' ? 'mt5' : open.group) : 'mt5';
  const [cols, rows, tw] = GRID[cat];
  const members: Info[] = useMemo(() => {
    if (!L || cat === 'book') return [];
    if (cat === 'mt5') return L.mt5.map((id) => L.indicators.find((x) => x.id === id)).filter((x): x is Info => !!x);
    return L.indicators.filter((x) => x.group === cat);
  }, [L, cat]);
  const ids = members.map((x) => x.id).join(',');
  const bars = useBars(m, LAST), d = bars.d;
  const many = useRpc<Answer[]>(members.length ? 'ind.many' : null, { market: m, last: LAST, list: members.map((x) => ({ id: x.id })) }, [ids, m.venue, m.symbol, m.tf]);
  useFigures(m, many.reload);
  // answers by id, only once they belong to this wall and to the bars on screen
  const by = useMemo(() => { const o: Record<string, Answer> = {}; if (many.data && bars.raw) for (const a of many.data) if (a.error || a.from === bars.raw.from) o[a.id] = a; return o; }, [many.data, bars.raw]);
  const [back, setBack] = useState<number | null>(null);
  const { list, put } = useChartList();
  const onChart = new Set(list.map((s) => s.id));
  const listRef = useRef(list); listRef.current = list;
  const catRef = useRef(cat); catRef.current = cat;
  const onBack = useCallback((b: number) => setBack(b), []);
  const onOpen = useCallback((id: string) => go(`ind/${id}?cat=${catRef.current}`), []);
  const onToggle = useCallback((id: string) => { const cur = listRef.current; void put(cur.some((s) => s.id === id) ? cur.filter((s) => s.id !== id) : [...cur, { id } as Spec]); }, [put]);
  // a tile's link names its wall (`?cat=`), so the sheet closes back onto it; a link from anywhere else (the
  // chart's own list with `?at=`, the Navigator, search) goes back to the chart
  const at = query.get('at'), fromWall = at === null && asked !== null;
  const close = useCallback(() => go(fromWall ? `ind?cat=${catRef.current}` : ''), [fromWall]);

  const i = d ? d.n - 1 - (back || 0) : -1;
  const now = d && i >= 0 ? (
    <span style={{ display: 'flex', alignItems: 'baseline', gap: 8, whiteSpace: 'nowrap', fontSize: 13, color: 'var(--mid)' }}>
      <Named s={m.symbol}>{back === null ? marketName(m) : dtime(d.t[i])}</Named><span style={{ fontSize: 17, fontWeight: 650, color: 'var(--ink)' }}>{px(d.c[i])}</span>
    </span>
  ) : null;
  const missing = bars.error?.code === 'not_found';
  const venue = venues.find((v) => v.id === m.venue)?.name || m.venue;
  const n = cat === 'book' ? L?.book.length || 0 : members.length + (cat === 'mt5' ? 2 : 0);

  return (
    <main style={{ flex: 1, minHeight: 0, display: 'flex', flexDirection: 'column', padding: '0 8px 8px' }}>
      <IndBar on={cat} list={L} right={now} />
      {all.error ? <Note title="The indicators could not be listed" tone="dn">{all.error.message}</Note>
        : params.id && L && !open ? <Note title="There is no such indicator" action={<B2 to="ind">All indicators</B2>} />
        : bars.error && cat !== 'book' ? <Note title={missing ? `${marketName(m)} is not on ${HERE} yet` : 'The chart could not be read'} action={<B2 kind="main" to="data/add">Get the data</B2>}>{missing ? 'Download its candles once and every indicator draws on them.' : bars.error.message}</Note>
        : many.error && cat !== 'book' ? <Note title="The indicators could not be computed" tone="dn">{many.error.message}</Note>
        : cat === 'book' ? <BookWall market={m} />
        : (
          <div data-k="grid" onPointerLeave={() => setBack(null)} style={{ flex: 1, minHeight: 0, display: 'grid', gridTemplateColumns: `repeat(${cols},minmax(0,1fr))`, gridTemplateRows: `repeat(${Math.max(rows, Math.ceil(n / cols))},minmax(0,1fr))`, gap: 8 }}>
            {cat === 'mt5' && L ? (
              <div style={{ gridColumn: 'span 2', background: 'var(--yel)', color: '#060708', borderRadius: 12, padding: '12px 16px', display: 'flex', flexDirection: 'column', justifyContent: 'space-between', minWidth: 0, minHeight: 0, overflow: 'hidden' }}>
                <span style={{ fontSize: 70, lineHeight: 0.9, fontWeight: 650, letterSpacing: '-.055em', whiteSpace: 'nowrap' }}>{members.length} of {L.counts.mt5}</span>
                <span style={{ fontSize: 15, fontWeight: 600 }}>Every indicator MetaTrader 5 comes with</span>
              </div>
            ) : null}
            {members.map((x) => <Tile key={x.id} x={x} cat={cat} sm={cat === 'mt5'} name={cat === 'mt5' ? SHORT[x.id] || x.name : LONG[x.id] || x.label} tw={tw} d={d} ans={by[x.id] || null} back={back} on={onChart.has(x.id)} venue={venue} onBack={onBack} onOpen={onOpen} onToggle={onToggle} />)}
          </div>
        )}
      {open ? <Sheet key={open.id + (at || '')} info={open} at={at === null || isNaN(+at) ? null : +at} onClose={close} /> : null}
    </main>
  );
}
