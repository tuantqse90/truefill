// The indicators panel of the Chart: what is on the chart (set its numbers, hide it, take it off) and every
// indicator the app has, each with a small picture on the chart's market, to search and add with one click.
// The Chart screen mounts it and decides where it sits; it reads and writes `settings.chart.indicators`.
import { CSSProperties, memo, useCallback, useMemo, useRef, useState } from 'react';
import { useApp } from '../../app';
import { Bars, fixPlots, pane, Plot } from '../../chart/draw';
import { Surface } from '../../chart/Surface';
import { short } from '../../fmt';
import { A, seg } from '../../router';
import { Market, useRpc } from '../../rpc';
import { B2, Card, Grow, Icon } from '../../ui';
import { Answer, CATS, css, Ic, Info, marketName, ownFile, Spec, useBars, useChartList, useIndList, VIEWS } from './shared';
import { HERE } from '../../ui/os';

/** Bars asked for: a small picture shows at most 200 of them. */
const LAST = 202;
const ib: CSSProperties = { width: 24, height: 24, border: 0, borderRadius: 6, background: 'transparent', color: 'var(--mid)', display: 'grid', placeItems: 'center', padding: 0, flex: 'none' };

const Row = memo(function Row({ x, d, ans, on, flip }: { x: Info; d: Bars | null; ans: Answer | null; on: boolean; flip: (id: string) => void }) {
  const plots: Plot[] | null = useMemo(() => (ans && !ans.error ? fixPlots(ans.plots) : null), [ans]);
  const ok = !!(d && plots && ans && ans.n === d.n);
  return (
    <button type="button" data-row={x.id} className="row-hover" aria-pressed={on} title={on ? 'Take it off the chart' : 'Put it on the chart'} onClick={() => flip(x.id)}
      style={{ display: 'flex', alignItems: 'center', gap: 12, width: '100%', height: 64, flex: 'none', padding: '0 12px 0 10px', border: 0, borderRadius: 10, background: 'transparent', color: 'var(--ink)', textAlign: 'left', font: '500 13px/1.25 var(--font)' }}>
      <span style={{ width: 88, height: 48, flex: 'none', borderRadius: 7, background: 'var(--well)', overflow: 'hidden', display: 'block' }}>
        <Surface style={{ touchAction: 'auto', pointerEvents: 'none' }} paint={(g, w, h) => { if (ok) pane(g, [0, 2, w, h - 4], d!, plots!, [d!.n - Math.min(VIEWS[x.id] || 80, 200), d!.n + (x.future || 1)], { own: x.own, rg: x.range, grey: 1, tiny: 1, thin: 0.75, keep: 0.5 }); }} />
      </span>
      <span style={{ flex: 1, minWidth: 0 }}>
        <span style={{ display: 'block', fontSize: 14, fontWeight: 650, letterSpacing: '-.01em', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>{x.name}</span>
        <span style={{ display: 'block', color: 'var(--mid)', fontSize: 12, lineHeight: 1.25, marginTop: 1 }}>{x.about}</span>
      </span>
      <span style={{ width: 26, height: 26, borderRadius: '50%', display: 'grid', placeItems: 'center', flex: 'none', background: on ? 'var(--up)' : 'var(--rai)', color: on ? 'var(--inkon)' : 'var(--mid)' }}><Icon n={on ? 'check' : 'plus'} s={14} w={on ? 2.6 : 2} /></span>
    </button>
  );
});

export function IndicatorsPanel({ onClose }: { onClose: () => void }) {
  const { state } = useApp();
  const m: Market = state.settings.market, mk = `${m.venue}/${m.symbol}/${m.tf}`;
  const all = useIndList(), L = all.data;
  const { list, put } = useChartList();
  const [find, setFind] = useState(''), [cat, setCat] = useState('');
  const bars = useBars(m, LAST), d = bars.d;
  // the small pictures: every indicator once, with its usual settings
  const ids = L ? L.indicators.map((x) => x.id) : [];
  const many = useRpc<Answer[]>(L ? 'ind.many' : null, { market: m, last: LAST, list: ids.map((id) => ({ id })) }, [ids.length, mk]);
  const by = useMemo(() => { const o: Record<string, Answer> = {}; if (many.data && bars.raw) for (const a of many.data) if (a.error || a.from === bars.raw.from) o[a.id] = a; return o; }, [many.data, bars.raw]);
  // the ones on the chart, as they are set (a hidden one is still named and still has a value here)
  const mine = useRpc<Answer[]>('ind.many', { market: m, last: 2, list: list.map(({ id, p, col, lv, on }) => ({ id, p, col, lv, on })) }, [JSON.stringify(list.map(({ id, p, col, lv, on }) => [id, p, col, lv, on])), mk]);
  const onChart = new Set(list.map((s) => s.id));
  const cur = useRef(list); cur.current = list;
  const flip = useCallback((id: string) => { const l = cur.current; void put(l.some((s) => s.id === id) ? l.filter((s) => s.id !== id) : [...l, { id } as Spec]); }, [put]);

  const q = find.trim().toLowerCase();
  const rows = (L?.indicators || []).filter((x) => (q ? (x.name + ' ' + x.py + ' ' + x.about).toLowerCase().includes(q) : cat === 'mt5' ? x.mt5 : cat ? x.group === cat : x.group !== 'mt5'));
  const book = L?.book || [];
  const showBook = q ? 'order book'.includes(q) || book.some((b) => (b.name + ' ' + b.about).toLowerCase().includes(q)) : !cat;
  const found = rows.length + (!q && showBook ? book.length : 0);
  const same = mine.data && mine.data.length === list.length ? mine.data : null;

  return (
    <Card style={{ width: 372, flex: 'none', minHeight: 0, height: '100%' }}>
      <div style={{ padding: '14px 14px 10px', display: 'flex', flexDirection: 'column', gap: 10, flex: 'none' }}>
        <div style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
          <span style={{ fontSize: 22, fontWeight: 650, letterSpacing: '-.03em' }}>Indicators</span>
          <Grow />
          <span style={{ fontSize: 13, color: 'var(--mid)' }}>{list.length} on the chart</span>
          <button type="button" aria-label="Close the indicators" onClick={onClose} style={{ ...ib, width: 28, height: 28, borderRadius: 8, background: 'var(--rai)' }}><Icon n="x" s={14} /></button>
        </div>
        <div data-k="mine" style={{ display: 'flex', flexDirection: 'column', gap: 2, maxHeight: 190, overflowY: 'auto', margin: '0 -4px' }}>
          {list.map((s, k) => {
            const a = same ? same[k] : null, x = L?.indicators.find((i) => i.id === s.id);
            const c0 = a && !a.error ? (a.plots.find((e: any) => typeof e.col === 'string' && e.col !== 'ud') || {}).col : null;
            const v = a && !a.error ? a.value[a.value.length - 1] : null;
            const under = s.on ? L?.indicators.find((i) => i.id === s.on!.id)?.name : null;   // one from Stacked reads another one, not the price
            const name = (a && !a.error ? a.label : x?.name || s.id) + (under ? ` on ${under}` : '');   // without the host's answer, the plain name: the usual label would show the wrong numbers
            return (
              <div key={k} data-mine={s.id} style={{ display: 'flex', alignItems: 'center', gap: 7, height: 30, padding: '0 2px 0 8px', borderRadius: 7, fontSize: 13, fontWeight: 600, color: s.hide ? 'var(--low)' : 'var(--ink)', whiteSpace: 'nowrap' }}>
                <span style={{ width: 8, height: 8, borderRadius: '50%', flex: 'none', background: c0 ? css(c0) : 'var(--up)', opacity: s.hide ? 0.4 : 1 }} />
                <span style={{ overflow: 'hidden', textOverflow: 'ellipsis' }}>{name}</span>
                <span style={{ fontWeight: 500, color: a?.error ? 'var(--dn)' : 'var(--mid)' }}>{a?.error ? a.error.message : s.hide ? 'hidden' : v === null || v === undefined ? '' : short(v, a!.unit)}</span>
                <Grow />
                <A to={ownFile(s.id) ? 'ind/own?file=' + seg(ownFile(s.id)!) : `ind/${s.id}?at=${k}`} label={ownFile(s.id) ? `Open the code of ${name}` : `Set the numbers of ${name}`} style={ib}><Icon n={ownFile(s.id) ? 'code' : 'gear'} s={14} /></A>
                <button type="button" aria-label={s.hide ? `Show ${name}` : `Hide ${name}`} aria-pressed={!!s.hide} onClick={() => void put(list.map((z, i) => { if (i !== k) return z; const { hide, ...rest } = z; return hide ? rest : { ...rest, hide: true }; }))} style={ib}><Ic n={s.hide ? 'eyeoff' : 'eye'} s={15} /></button>
                <button type="button" aria-label={`Take ${name} off the chart`} onClick={() => void put(list.filter((_, i) => i !== k))} style={ib}><Icon n="x" s={13} /></button>
              </div>
            );
          })}
          {!list.length ? <span style={{ padding: '4px 8px', fontSize: 13, color: 'var(--mid)' }}>Nothing on the chart yet.</span> : null}
        </div>
        <label style={{ display: 'flex', alignItems: 'center', gap: 8, height: 38, borderRadius: 9, background: 'var(--rai)', padding: '0 12px', color: 'var(--low)' }}>
          <Icon n="search" s={15} />
          <input value={find} onChange={(e) => setFind(e.target.value)} aria-label="Search indicators" placeholder={L ? `Search ${L.total} indicators` : 'Search indicators'} style={{ flex: 1, minWidth: 0, border: 0, outline: 0, background: 'transparent', color: 'var(--ink)', font: '500 14px/1 var(--font)' }} />
        </label>
        <div style={{ display: 'flex', flexWrap: 'wrap', gap: 4 }}>
          {CATS.filter(([c]) => c !== 'book').map(([c, t]) => <button key={c} type="button" aria-pressed={cat === c} onClick={() => setCat(cat === c ? '' : c)} style={{ height: 28, padding: '0 10px', border: 0, borderRadius: 7, background: cat === c && !q ? 'var(--ink)' : 'var(--rai)', color: cat === c && !q ? 'var(--app)' : 'var(--mid)', font: '600 12px/1 var(--font)' }}>{t}</button>)}
        </div>
      </div>
      <div data-k="rows" style={{ flex: 1, minHeight: 0, overflowY: 'auto', padding: '0 6px', display: 'flex', flexDirection: 'column', borderTop: '1px solid var(--ln)' }}>
        {all.error ? <div role="alert" style={{ padding: '18px 10px', fontSize: 13, color: 'var(--dn)' }}>The indicators could not be listed. {all.error.message}</div> : null}
        {bars.error || many.error ? <div role="alert" style={{ padding: '10px 10px 4px', fontSize: 12.5, color: 'var(--mid)' }}>{bars.error?.code === 'not_found' ? `No pictures: ${marketName(m)} is not on ${HERE} yet.` : `No pictures: ${(bars.error || many.error)!.message}`}</div> : null}
        {rows.map((x) => <Row key={x.id} x={x} d={d} ans={by[x.id] || null} on={onChart.has(x.id)} flip={flip} />)}
        {showBook && book.length ? (
          <A to="ind?cat=book" style={{ display: 'flex', alignItems: 'center', gap: 12, height: 54, flex: 'none', margin: '4px 2px 8px', padding: '0 12px', borderRadius: 10, background: 'var(--rai)', color: 'var(--ink)', fontSize: 14, fontWeight: 650 }}>
            <Icon n="layers" s={18} c="var(--mid)" /><span style={{ flex: 1 }}>{book.length === 9 ? 'Nine' : book.length} that read the order book</span><Icon n="chev" s={14} c="var(--mid)" />
          </A>
        ) : null}
        {L && !rows.length && !showBook ? <div style={{ padding: '18px 10px', fontSize: 13, color: 'var(--mid)' }}>No indicator is called that.</div> : null}
      </div>
      <div style={{ display: 'flex', alignItems: 'center', gap: 8, padding: '10px 12px', borderTop: '1px solid var(--ln)', flex: 'none' }}>
        <span data-k="found" style={{ fontSize: 12.5, color: 'var(--mid)' }}>{L ? `${found} ${found === 1 ? 'indicator' : 'indicators'}` : ''}</span>
        <Grow />
        <B2 to="ind"><Ic n="grid" s={15} />All as pictures</B2>
        <B2 to="ind/own" icon="code">My own</B2>
      </div>
    </Card>
  );
}
