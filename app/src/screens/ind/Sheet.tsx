// The sheet behind every indicator: its numbers, lines and colours, what price did after it crossed a level, the
// timeframes it shows on, the Python that calls it. The chart redraws as a slider moves: the host computes every
// figure (`ind.run`), this file only draws.
import { CSSProperties, ReactNode, useEffect, useMemo, useRef, useState } from 'react';
import { useApp } from '../../app';
import { fixPlots, Item, StackOut } from '../../chart/draw';
import { StackChart } from '../../chart/StackChart';
import { clamp, pct, short, tfName } from '../../fmt';
import { Market, rpc, useRpc } from '../../rpc';
import { FONT, P } from '../../theme';
import { B2, Grow, Icon, Named, Note, useDebounced } from '../../ui';
import { Switch } from '../settings/parts';
import { Answer, css, Info, marketName, newest, Spec, useBars, useChartList, useFigures, useIndList, VIEWS } from './shared';
import { HERE } from '../../ui/os';

/** Bars asked for: the picture shows the newest 150 to 900 of them, the rest is there to drag back into. */
const LAST = 1200;
const PAL = ['y', 'u', 'd', 't', 'v', 'i', 'l'];
const TFS = ['1m', '5m', '15m', '1h', '4h', '1d'];

const defaults = (x: Info) => Object.fromEntries(x.params.map((q) => [q.key, q.value])) as Record<string, number | string>;
const sh = (q: number) => (Math.abs(q) >= 1e4 ? short(q) : String(+(+q).toFixed(4)));

function Sect({ title, first, right, children }: { title: string; first?: boolean; right?: ReactNode; children: ReactNode }) {
  return <div style={{ padding: '14px 18px', borderTop: first ? 0 : '1px solid var(--ln)' }}><div style={{ fontSize: 14, fontWeight: 650, marginBottom: 8, display: 'flex', alignItems: 'center', minHeight: 24 }}><span style={{ flex: 1 }}>{title}</span>{right}</div>{children}</div>;
}

/** A slider row: label, range, value (the kit's `row`). */
function Row({ label, min, max, step, value, unit = '', onChange }: { label: string; min: number; max: number; step: number; value: number; unit?: string; onChange: (v: number) => void }) {
  return (
    <div style={{ display: 'grid', gridTemplateColumns: '104px minmax(0,1fr) minmax(52px,auto)', gap: 12, alignItems: 'center', height: 32, fontSize: 13 }}>
      <span style={{ color: 'var(--mid)', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>{label}</span>
      <input type="range" min={min} max={max} step={step} value={value} aria-label={label} onChange={(e) => onChange(+e.target.value)} />
      <span style={{ textAlign: 'right', fontWeight: 650, fontSize: 15, whiteSpace: 'nowrap' }}>{sh(value)}{unit}</span>
    </div>
  );
}

const segBox: CSSProperties = { display: 'flex', flexWrap: 'wrap', gap: 2, background: 'var(--rai)', borderRadius: 8, padding: 3 };
const segBtn = (on: boolean): CSSProperties => ({ flex: 1, height: 26, padding: '0 8px', border: 0, borderRadius: 6, font: '600 12px/1 var(--font)', whiteSpace: 'nowrap', background: on ? 'var(--ink)' : 'transparent', color: on ? 'var(--app)' : 'var(--mid)' });
const big: CSSProperties = { fontSize: 34, lineHeight: 1, fontWeight: 650, letterSpacing: '-.04em' };

/** `at` is the place of the indicator in the chart's list when the person came to change that one. */
export function Sheet({ info, at, onClose }: { info: Info; at: number | null; onClose: () => void }) {
  const { state, venues } = useApp();
  const m: Market = state.settings.market, venue = venues.find((v) => v.id === m.venue);
  const { list, put } = useChartList();
  // the one being changed: the place named, else the first of its kind on the chart that reads the price, else a new one
  const k = at !== null && list[at]?.id === info.id ? at : list.findIndex((s) => s.id === info.id && !s.on);
  const was: Spec | null = k >= 0 ? list[k] : null;
  // one from Stacked reads the line of another one: no crossing of the price, no Python line and no rule fit it here
  const on = was?.on || null, all = useIndList().data, under = on ? all?.indicators.find((x) => x.id === on.id)?.name || on.id : '';
  const allTfs = venue?.timeframes.length ? venue.timeframes : TFS;
  const [p, setP] = useState<Record<string, number | string>>(() => ({ ...defaults(info), ...(was?.p || {}) }));
  const [first] = useState(p);   // the numbers this sheet opened with
  const [col, setCol] = useState<Record<string, string>>(() => ({ ...(was?.col || {}) }));
  const [lv, setLv] = useState<number[]>(() => (was?.lv && was.lv.length === info.levels.length ? was.lv : info.levels));
  const [tfs, setTfs] = useState<string[]>(() => was?.tfs || allTfs);
  const [ask, setAsk] = useState<{ level?: number; dir?: number }>({});
  // "Tell me when": as it is kept until the switch is touched; like everything on this sheet it is written by Save
  const [tell, setTell] = useState<boolean | null>(null);
  const [copied, setCopied] = useState(false), [busy, setBusy] = useState(false), [fail, setFail] = useState<string | null>(null);

  const key = useDebounced(JSON.stringify(on ? { id: info.id, p, col, lv, on } : { id: info.id, p, col, lv, cross: ask }), 40);
  const bars = useBars(m, LAST);
  const run = useRpc<Answer>('ind.run', { market: m, last: LAST, ...JSON.parse(key) }, [key, m.venue, m.symbol, m.tf]);
  useFigures(m, run.reload);
  const ans = run.data && run.data.id === info.id ? run.data : null, d = bars.d, cross = ans?.cross || null;
  const item: (Item & Answer) | null = useMemo(() => (ans ? { ...ans, rg: ans.range, lv: ans.levels, e: fixPlots(ans.plots) } : null), [ans]);
  const ready = !!(d && item && bars.raw && ans && bars.raw.from === ans.from);

  const box = useRef<HTMLDivElement>(null), [h, setH] = useState(0);
  useEffect(() => { const el = box.current; if (!el) return; const ro = new ResizeObserver(() => setH(el.clientHeight)); ro.observe(el); setH(el.clientHeight); return () => ro.disconnect(); }, []);
  useEffect(() => { const f = (e: KeyboardEvent) => { if (e.key === 'Escape') onClose(); }; window.addEventListener('keydown', f); return () => window.removeEventListener('keydown', f); }, [onClose]);

  const fut = info.future ? info.future + 2 : 5, view = { n: Math.max(150, VIEWS[info.id] || 0) + fut, to: (d?.n || 0) + fut };
  const over = (g: CanvasRenderingContext2D, out: StackOut) => {
    if (!d || !item) return;
    const c = P(), q = out[0];
    for (const i of cross?.events || []) {
      const X = q.X(i);
      if (X < 0 || X > out.W || i >= d.n) continue;
      const y = cross!.dir > 0 ? q.Y(d.l[i]) + 10 : q.Y(d.h[i]) - 10;
      g.fillStyle = c.ink; g.beginPath(); g.arc(X, clamp(y, 6, q.h - 6), 3.6, 0, 7); g.fill(); g.strokeStyle = c.well; g.lineWidth = 1.5; g.stroke();
    }
    if (item.own && out[1]) {
      const i = clamp(out.i ?? d.n - 1, 0, item.value.length - 1), v = item.value[i];
      g.font = '600 13px ' + FONT; g.textAlign = 'left'; g.textBaseline = 'middle'; g.fillStyle = c.ink; g.fillText(item.label, 14, out[1].y + 13);
      g.fillStyle = c.mid; g.fillText(v === null || v === undefined ? '' : short(v, item.unit), 24 + g.measureText(item.label).width, out[1].y + 13);
    }
  };

  // one alert is kept for each kind of indicator, market and timeframe: with two averages on the chart it is the one's or the
  // other's. Saving the other one leaves it alone, unless it is turned on there
  const kept = cross?.alert || null, mine = !!kept && Object.entries(kept.p || {}).every(([q, v]) => first[q] === v), other = kept && !mine ? kept.label : '';
  const level = ask.level ?? cross?.level ?? 0, dir = ask.dir ?? cross?.dir ?? 1, telling = tell ?? mine;
  const reset = () => { setP(defaults(info)); setCol({}); setLv(info.levels); setTfs(allTfs); setAsk({}); setTell(null); };
  const save = async () => {
    const spec: Spec = { id: info.id, p };
    if (Object.keys(col).length) spec.col = col;
    if (lv.some((v, i) => v !== info.levels[i])) spec.lv = lv;
    if (allTfs.some((t) => !tfs.includes(t))) spec.tfs = tfs;
    if (was?.hide) spec.hide = true;
    if (on) spec.on = on;
    setBusy(true); setFail(null);
    try {
      // the alert first: a refusal (no such line, fifty already) keeps the sheet open with the reason
      if (cross?.can_tell && (telling || mine)) await rpc('ind.alert', { market: m, id: info.id, p, level, dir, on: telling });
      await put(k >= 0 ? list.map((s, i) => (i === k ? spec : s)) : [...list, spec]); onClose();
    } catch (e: any) { setFail(e?.message || 'It could not be saved.'); setBusy(false); }
  };
  const copy = () => { void navigator.clipboard?.writeText(ans?.code || info.code).catch(() => {}); setCopied(true); setTimeout(() => setCopied(false), 1200); };

  const last = ans ? newest(ans) : null;
  const lines = (ans?.plots || []).map((e: any, i: number) => [i, e] as [number, any]).filter(([, e]) => (e.k === 'l' || e.k === 'a' || e.k === 'h') && typeof e.col === 'string' && e.col !== 'ud').slice(0, 3);
  const lvRange = info.range || [Math.min(...info.levels, 0) * 2, Math.max(...info.levels, 0.0001) * 2], lvStep = +((lvRange[1] - lvRange[0]) / 200).toPrecision(1);
  const light = document.documentElement.dataset.theme === 'light';

  return (
    <div onPointerDown={(e) => { if (e.target === e.currentTarget) onClose(); }} style={{ position: 'fixed', inset: 0, zIndex: 40, background: 'color-mix(in srgb, var(--app) 77%, transparent)', display: 'flex', alignItems: 'center', justifyContent: 'center' }}>
      <section role="dialog" aria-modal="true" aria-label="Indicator settings" style={{ width: 1280, height: 780, maxWidth: 'calc(100vw - 32px)', maxHeight: 'calc(100vh - 32px)', background: 'var(--pan)', border: '1px solid var(--ln)', borderRadius: 16, overflow: 'hidden', display: 'flex', flexDirection: 'column', boxShadow: `0 24px 80px ${light ? '#0000002E' : '#000000AA'}` }}>
        <header style={{ height: 76, flex: 'none', display: 'flex', alignItems: 'center', gap: 16, padding: '0 18px 0 22px' }}>
          <div style={{ minWidth: 0 }}><div style={{ display: 'flex', alignItems: 'baseline', gap: 12 }}>
            <span style={{ fontSize: 30, fontWeight: 650, letterSpacing: '-.035em', whiteSpace: 'nowrap' }}>{info.name}</span>
            <span style={{ fontSize: 22, fontWeight: 650, letterSpacing: '-.02em', color: 'var(--mid)', whiteSpace: 'nowrap' }}>{last === null || last === undefined ? '' : short(last, info.unit)}</span>
          </div></div>
          <span style={{ fontSize: 15, color: 'var(--mid)', minWidth: 0, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{info.about}</span>
          <Grow />
          <span style={{ fontSize: 12.5, color: 'var(--low)', whiteSpace: 'nowrap' }}>{info.source ? ans?.none || ans?.whose || '' : <Named s={m.symbol}>{marketName(m)}, {venue?.name || m.venue}</Named>}</span>
          <button type="button" aria-label="Close" onClick={onClose} style={{ width: 32, height: 32, border: 0, borderRadius: 8, display: 'grid', placeItems: 'center', background: 'var(--rai)', color: 'var(--mid)', flex: 'none' }}><Icon n="x" s={14} /></button>
        </header>
        <div style={{ flex: 1, minHeight: 0, display: 'grid', gridTemplateColumns: 'minmax(0,1fr) 372px', borderTop: '1px solid var(--ln)' }}>
          <div ref={box} style={{ minWidth: 0, minHeight: 0, display: 'flex', flexDirection: 'column', background: 'var(--well)' }}>
            {bars.error ? <Note title={bars.error.code === 'not_found' ? `${marketName(m)} is not on ${HERE} yet` : 'The chart could not be read'} action={<B2 kind="main" to="data/add">Get the data</B2>}>{bars.error.code === 'not_found' ? null : bars.error.message}</Note>
              : run.error ? <Note title="It could not be computed" tone="dn">{run.error.message}</Note>
              : ready && h ? <StackChart bars={d!} items={[item!]} start={view} resetKey={info.id + m.venue + m.symbol + m.tf} opts={{ ph: item!.own ? Math.round(h * 0.44) : 0, head: 1.2 }} over={over} /> : null}
          </div>
          <div style={{ borderLeft: '1px solid var(--ln)', display: 'flex', flexDirection: 'column', minHeight: 0, overflowY: 'auto' }}>
            <Sect title="Numbers" first>
              {info.params.length ? info.params.map((q) => (q.choices ? (
                <div key={q.key} style={{ display: 'grid', gridTemplateColumns: '104px minmax(0,1fr)', gap: 12, alignItems: 'center', minHeight: 36, fontSize: 13 }}>
                  <span style={{ color: 'var(--mid)' }}>{q.label}</span>
                  <div role="radiogroup" aria-label={q.label} style={segBox}>{q.choices.map((t) => <button key={t} type="button" role="radio" aria-checked={p[q.key] === t} onClick={() => setP({ ...p, [q.key]: t })} style={segBtn(p[q.key] === t)}>{t}</button>)}</div>
                </div>
              ) : <Row key={q.key} label={q.label} min={q.min!} max={q.max!} step={q.step!} value={+p[q.key]} onChange={(v) => setP({ ...p, [q.key]: v })} />))
                : <div style={{ fontSize: 13, color: 'var(--mid)', height: 28 }}>Nothing to set. It has one form.</div>}
            </Sect>
            {info.levels.length ? (
              <Sect title="Lines">
                {lv.map((v, i) => <Row key={i} label={lv.length === 1 ? 'Line' : lv.length > 2 ? `Line ${i + 1}` : i ? 'Upper line' : 'Lower line'} min={lvRange[0]} max={lvRange[1]} step={lvStep} value={v} onChange={(x) => setLv(lv.map((y, j) => (j === i ? x : y)))} />)}
              </Sect>
            ) : null}
            {lines.length ? (
              <Sect title="Colours">
                {lines.map(([i, e], n) => (
                  <div key={i} style={{ display: 'grid', gridTemplateColumns: '104px minmax(0,1fr)', gap: 12, alignItems: 'center', height: 32, fontSize: 13 }}>
                    <span style={{ color: 'var(--mid)' }}>{lines.length === 1 ? 'Line' : `Line ${n + 1}`}</span>
                    <div style={{ display: 'flex', gap: 7 }}>
                      {PAL.map((c) => { const on = (col[i] || e.col) === c; return <button key={c} type="button" aria-label={`Colour ${c}`} aria-pressed={on} onClick={() => setCol({ ...col, [i]: c })} style={{ width: 22, height: 22, border: 0, borderRadius: '50%', padding: 0, background: css(c), boxShadow: on ? '0 0 0 2px var(--pan),0 0 0 4px var(--ink)' : 'none' }} />; })}
                    </div>
                  </div>
                ))}
              </Sect>
            ) : null}
            {cross ? (
              <Sect title={cross.can_tell ? 'Tell me when' : 'What price did after'} right={cross.can_tell ? <Switch on={telling} onChange={setTell} label="Tell me when" /> : null}>
                <div style={{ display: 'grid', gridTemplateColumns: '104px minmax(0,1fr)', gap: 12, alignItems: 'center', fontSize: 13, marginBottom: 4 }}>
                  <span style={{ color: 'var(--mid)' }}>{cross.own ? 'Crosses' : cross.edge ? 'Price breaks out' : cross.first && lines.length > 1 ? 'Price crosses line 1' : 'Price crosses the line'}</span>
                  <div role="radiogroup" aria-label="Which way" style={{ display: 'flex', gap: 2, background: 'var(--rai)', borderRadius: 8, padding: 3 }}>
                    {([['Down', -1], ['Up', 1]] as [string, number][]).map(([t, s]) => <button key={t} type="button" role="radio" aria-checked={dir === s} onClick={() => setAsk({ ...ask, dir: s })} style={{ ...segBtn(dir === s), padding: 0 }}>{t}</button>)}
                  </div>
                </div>
                {cross.slider ? <Row label="Level" min={cross.slider.min} max={cross.slider.max} step={cross.slider.step} value={+(+level).toFixed(4)} unit={cross.unit === '%' ? '%' : ''} onChange={(v) => setAsk({ ...ask, level: v })} /> : null}
                <div style={{ display: 'grid', gridTemplateColumns: 'auto auto minmax(0,1fr)', gap: '4px 18px', marginTop: 10, alignItems: 'end' }}>
                  <div style={big}>{cross.times}</div>
                  <div style={{ ...big, visibility: cross.measured ? 'visible' : 'hidden' }}>{cross.higher === null ? '' : Math.round(cross.higher * 100) + '%'}</div>
                  <div style={{ ...big, visibility: cross.measured ? 'visible' : 'hidden', color: (cross.move || 0) >= 0 ? 'var(--up)' : 'var(--dn)' }}>{cross.move === null ? '' : pct(cross.move)}</div>
                  <div style={{ fontSize: 12, color: 'var(--mid)' }}>{cross.times === 1 ? 'time' : 'times'}<br />in the last {cross.days} days</div>
                  <div style={{ fontSize: 12, color: 'var(--mid)', width: 84, visibility: cross.measured ? 'visible' : 'hidden' }}>higher a day later</div>
                  <div style={{ fontSize: 12, color: 'var(--mid)', visibility: cross.measured ? 'visible' : 'hidden' }}>average<br />move</div>
                </div>
                {cross.can_tell ? <div style={{ fontSize: 12, lineHeight: 1.45, color: 'var(--mid)', marginTop: 8 }}>{telling ? `One line in the bell when a bar of ${marketName(m)} ends past it, while Truefill is open. ${other ? `Save moves the alert here from ${other}.` : 'Save keeps it.'}` : other ? `The alert is on ${other}. Turn it on here and Save moves it.` : 'Off. Turn it on for a line in the bell.'}</div> : cross.no_alert ? <div style={{ fontSize: 12, lineHeight: 1.45, color: 'var(--mid)', marginTop: 8 }}>{cross.no_alert}</div> : null}
              </Sect>
            ) : null}
            <Sect title="Show on">
              <div style={{ display: 'flex', gap: 4 }}>
                {allTfs.map((t) => { const on = tfs.includes(t); return <button key={t} type="button" aria-pressed={on} onClick={() => setTfs(on ? tfs.filter((x) => x !== t) : [...tfs, t])} style={{ flex: 1, height: 28, border: 0, borderRadius: 7, background: on ? 'var(--ink)' : 'var(--rai)', color: on ? 'var(--app)' : 'var(--mid)', font: '600 12px/1 var(--font)' }}>{tfName(t)}</button>; })}
              </div>
            </Sect>
          </div>
        </div>
        <footer style={{ height: 68, flex: 'none', display: 'flex', alignItems: 'center', gap: 10, padding: '0 18px 0 22px', borderTop: '1px solid var(--ln)' }}>
          {on ? <span title="It comes from Combine, Stacked. To read another line, make it there again." style={{ fontSize: 13, color: 'var(--mid)', whiteSpace: 'nowrap' }}>It reads {under}, not the price</span> : <>
          <span style={{ fontSize: 13, color: 'var(--mid)', whiteSpace: 'nowrap' }}>In Python</span>
          <code className="sel" style={{ font: '600 14px/1 var(--mono)', background: 'var(--well)', borderRadius: 8, padding: '11px 14px', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis', minWidth: 0 }}>{ans?.code || info.code}</code>
          <button type="button" onClick={copy} style={{ height: 34, border: 0, borderRadius: 8, background: 'transparent', color: 'var(--mid)', font: '550 13px/1 var(--font)', display: 'flex', alignItems: 'center', gap: 7, flex: 'none' }}><Icon n="copy" s={15} /><span>{copied ? 'Copied' : 'Copy'}</span></button>
          {info.lookahead ? <span style={{ fontSize: 13, color: 'var(--mid)', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis', minWidth: 0 }}>For drawing only. It redraws the past, so a bot can not use it.</span> : null}
          </>}
          <Grow />
          {fail ? <span role="alert" style={{ fontSize: 13, color: 'var(--dn)', whiteSpace: 'nowrap' }}>{fail}</span> : null}
          <B2 kind="ghost" h={40} onClick={reset}>Reset</B2>
          {info.rule && !on ? <B2 h={40} icon="layers" to={`combine?add=${info.id}`}>Use in a rule</B2> : null}
          <B2 kind="main" h={40} onClick={() => void save()} disabled={busy} style={{ padding: '0 22px', fontSize: 15 }}>{was ? 'Save' : 'Add to chart'}</B2>
        </footer>
      </section>
    </div>
  );
}
