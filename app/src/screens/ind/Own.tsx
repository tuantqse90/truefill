// My own: an `Indicator` class in a Python file of the person's, drawn on the chart's market while they type.
// The file lives in the app's `indicators/` folder; it runs in a worker process (`ind.own_run`), never in the app,
// and one that never ends is stopped after a few seconds. A mistake comes back as an answer naming its line.
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useApp } from '../../app';
import { fixPlots, Item, StackOut } from '../../chart/draw';
import { StackChart } from '../../chart/StackChart';
import { clamp, pct, short } from '../../fmt';
import { go, Params, seg } from '../../router';
import { Market, rpc, RpcError, useRpc } from '../../rpc';
import { FONT, P } from '../../theme';
import { B2, Card, Confirm, Grow, Icon, Note } from '../../ui';
import { CodeEditor, Num } from '../../ui/CodeEditor';
import { useLibrary } from '../../ui/library';
import { usePasted } from '../../ui/theirs';
import { After, IndBar, marketName, useBars, useChartList, useIndList } from './shared';
import { HERE } from '../../ui/os';

/** Bars asked for: the picture shows the newest 190, the rest is there to drag back into. */
const LAST = 600;

type Mistake = { type: string; message: string; line: number | null; text: string | null };
type Run = { file: string; ok: boolean; error?: Mistake; params: Num[]; name: string; label: string; own: boolean; levels: number[]; plots: any[]; value: (number | null)[]; marks: number[]; after: After; from: number; n: number };
type Files = { files: { file: string; modified: number }[] };

function Fig({ v, label, c }: { v: string; label: string; c?: string }) {
  return <div style={{ minWidth: 0 }}><span style={{ display: 'block', fontSize: 38, lineHeight: 1.05, fontWeight: 650, letterSpacing: '-.04em', whiteSpace: 'nowrap', color: c || 'var(--ink)' }}>{v}</span><span style={{ display: 'block', marginTop: 5, fontSize: 13, color: 'var(--mid)', whiteSpace: 'nowrap' }}>{label}</span></div>;
}

export default function Own({ query }: { params: Params; query: URLSearchParams }) {
  const { state, reload: reloadApp } = useApp();
  const m: Market = state.settings.market, mk = `${m.venue}/${m.symbol}/${m.tf}`;
  const all = useIndList();
  const files = useRpc<Files>('ind.own_list');
  const library = useLibrary();
  const list = files.data?.files || [];
  const asked = query.get('file');
  const file = list.some((f) => f.file === asked) ? asked! : list[0]?.file || null;
  const [code, setCode] = useState<string | null>(null), [of, setOf] = useState<string | null>(null);   // the text in the editor and the file it belongs to
  const [ans, setAns] = useState<Run | null>(null), [good, setGood] = useState<Run | null>(null), [err, setErr] = useState<RpcError | null>(null);
  const [menu, setMenu] = useState(false), [del, setDel] = useState(false), [note, setNote] = useState<string | null>(null);
  const [named, setNamed] = useState<string | null>(null);   // the new name while the file is being renamed
  const chart = useChartList();
  const [slow, setSlow] = useState(false);   // a run that takes long says so
  const [nums, setNums] = useState<Num[]>([]), shown = useRef<string | null>(null);   // the yellow numbers, and the text on screen now
  shown.current = code;
  const bars = useBars(m, LAST), d = bars.d;

  // one run at a time; while one is out, only the newest wish waits
  const cur = useRef<string | null>(null), line = useRef<{ busy: boolean; next: (() => Promise<void>) | null }>({ busy: false, next: null }), typed = useRef(false);
  cur.current = file;
  const run = useCallback((f: string, text: string | null) => {
    const task = async () => {
      const wait = setTimeout(() => setSlow(true), 400);
      try {
        const a = await rpc<Run>('ind.own_run', { file: f, market: m, last: LAST, ...(text === null ? {} : { code: text }) });
        if (cur.current !== f) return;
        setAns(a); setErr(null);
        if (a.ok) setGood(a);
        // the yellow numbers sit at places in the text: take them only from an answer about the text on screen
        if ((a.ok || a.params.length) && (text === null || text === shown.current)) setNums(a.params);
      } catch (e) { if (cur.current === f) setErr(e as RpcError); }
      clearTimeout(wait); setSlow(false);
    };
    const q = line.current;
    if (q.busy) { q.next = task; return; }
    q.busy = true;
    void (async () => { let t: (() => Promise<void>) | null = task; while (t) { await t(); t = q.next; q.next = null; } q.busy = false; })();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [mk]);

  // another file (or another market): read it, draw it as it is
  useEffect(() => {
    if (!file) { setCode(null); setOf(null); return; }
    let live = true;
    typed.current = false;
    setAns(null); setGood(null); setErr(null); setNums([]);
    rpc<{ file: string; code: string }>('ind.own_read', { file }).then((r) => { if (!live) return; setCode(r.code); setOf(file); run(file, null); }, (e) => { if (live) setErr(e); });
    return () => { live = false; };
  }, [file, run]);
  // code was pasted: nothing is saved or run until the person says so
  const [said, setSaid] = useState(0);
  const { held, ask, box: pasteBox } = usePasted('indicators/' + file, useCallback(() => (of === file ? shown.current : null), [of, file]), (before, yes) => {
    if (!yes) setCode(before);
    setSaid((n) => n + 1);
  });
  // typing: save and draw again, a moment after the last key
  useEffect(() => {
    if (!typed.current || code === null || !of || of !== file || held.current !== null) return;
    const t = setTimeout(() => run(of, code), 150);
    return () => clearTimeout(t);
  }, [code, of, file, run, said, held]);

  const pick = (f: string) => { setMenu(false); go('ind/own?file=' + seg(f), true); };
  const fresh = async (example: boolean) => {
    setMenu(false);
    try { const r = await rpc<{ file: string }>('ind.own_new', example ? { example: true } : {}); files.reload(); go('ind/own?file=' + seg(r.file), true); } catch (e: any) { setNote(e?.message || 'The file could not be made.'); }
  };
  // on the chart it is one more item of the list, by its file
  const onChart = !!file && chart.list.some((s) => s.id === 'own:' + file);
  const toChart = () => { if (file) void chart.put(onChart ? chart.list.filter((s) => s.id !== 'own:' + file) : [...chart.list, { id: 'own:' + file }]); };
  const rename = async () => {
    // a file name has no spaces: "Dip score 2" is saved as Dip_score_2
    const to = (named || '').trim().replace(/\.py$/i, '').replace(/\s+/g, '_');
    setNamed(null);
    if (!file || !to || to === file || to + '.py' === file) return;
    try { const r = await rpc<{ file: string }>('ind.own_rename', { file, to }); setNote(null); files.reload(); await reloadApp(); go('ind/own?file=' + seg(r.file), true); } catch (e: any) { setNote(e?.message || 'The file could not be renamed.'); }
  };
  const remove = async () => {
    if (!file) return;
    try { await rpc('ind.own_delete', { file }); setDel(false); files.reload(); go('ind/own', true); } catch (e: any) { setDel(false); setNote(e?.message || 'The file could not be deleted.'); }
  };

  const bad = ans && !ans.ok ? ans.error! : null;
  const item: Item | null = useMemo(() => (good ? { own: good.own, rg: null, lv: good.levels, e: fixPlots(good.plots) } : null), [good]);
  const ready = !!(d && item && good && bars.raw && bars.raw.from === good.from);
  const box = useRef<HTMLDivElement>(null), [h, setH] = useState(0);
  useEffect(() => { const el = box.current; if (!el) return; const ro = new ResizeObserver(() => setH(el.clientHeight)); ro.observe(el); setH(el.clientHeight); return () => ro.disconnect(); }, [file]);
  const over = (g: CanvasRenderingContext2D, out: StackOut) => {
    if (!d || !good) return;
    const c = P(), q = out[0];
    for (const i of good.marks) {
      const x = q.X(i);
      if (x < 0 || x > out.W || i >= d.n) continue;
      const y = Math.min(q.Y(d.l[i]) + 11, q.h - 8);
      g.fillStyle = c.yel; g.beginPath(); g.moveTo(x, y - 5); g.lineTo(x - 6, y + 6); g.lineTo(x + 6, y + 6); g.fill();
    }
    const i = clamp(out.i ?? d.n - 1, 0, good.value.length - 1), v = good.value[i], y = (good.own && out[1] ? out[1].y : 0) + 15;
    g.font = '650 14px ' + FONT; g.textAlign = 'left'; g.textBaseline = 'middle'; g.fillStyle = c.ink; g.fillText(good.label, 14, y);
    g.fillStyle = c.mid; g.fillText(v === null || v === undefined ? '' : short(v), 24 + g.measureText(good.label).width, y);
  };
  const af = good?.after;
  const missing = err?.code === 'not_found' || bars.error?.code === 'not_found';

  return (
    <main style={{ flex: 1, minHeight: 0, display: 'flex', flexDirection: 'column', padding: '0 8px 8px' }}>
      <IndBar on="own" list={all.data} />
      {ask}
      {files.error ? <Note title="Your indicators could not be read" tone="dn">{files.error.message}</Note>
        : !files.data ? <div style={{ flex: 1 }} />
        : !file ? <Note title="No indicator of your own yet" action={<><B2 kind="main" onClick={() => void fresh(false)}>New indicator</B2><B2 onClick={() => void fresh(true)}>Start from the example</B2></>}>{note}</Note>
        : (
          <div style={{ flex: 1, minHeight: 0, display: 'grid', gridTemplateColumns: 'minmax(0,620px) minmax(0,1fr)', gap: 8 }}>
            <Card style={{ position: 'relative' }}>
              <header style={{ height: 44, flex: 'none', display: 'flex', alignItems: 'center', gap: 8, padding: '0 8px 0 8px', borderBottom: '1px solid var(--ln)', fontSize: 13.5, fontWeight: 600 }}>
                {named !== null ? (
                  <input aria-label="Name of the file" autoFocus value={named} spellCheck={false} onChange={(e) => setNamed(e.target.value)} onBlur={() => void rename()}
                    onKeyDown={(e) => { if (e.key === 'Enter') e.currentTarget.blur(); else if (e.key === 'Escape') { e.stopPropagation(); setNamed(null); } }}
                    style={{ height: 30, width: 220, boxSizing: 'border-box', border: '1px solid var(--ln)', borderRadius: 7, background: 'var(--well)', color: 'var(--ink)', font: '600 13.5px/1 var(--font)', padding: '0 8px', outline: 'none' }} />
                ) : (
                  <button type="button" aria-haspopup="menu" aria-expanded={menu} onClick={() => setMenu(!menu)} style={{ display: 'flex', alignItems: 'center', gap: 8, height: 30, padding: '0 8px', border: 0, borderRadius: 7, background: menu ? 'var(--rai)' : 'transparent', color: 'var(--ink)', fontSize: 13.5, fontWeight: 600 }}>
                    <Icon n="file" s={14} c="var(--low)" />{file}<Icon n="down" s={12} c="var(--low)" />
                  </button>
                )}
                <Grow />
                {note ? <span role="alert" style={{ fontWeight: 500, fontSize: 13, color: 'var(--dn)', paddingRight: 8 }}>{note}</span> : nums.length ? <span style={{ fontWeight: 500, fontSize: 13, color: 'var(--mid)', paddingRight: 8 }}>Drag a yellow number</span> : null}
                <B2 h={30} icon={onChart ? 'check' : 'chart'} onClick={toChart} title={onChart ? 'Take it off the chart' : undefined}>{onChart ? 'On the chart' : 'Put on the chart'}</B2>
              </header>
              {menu ? (
                <div role="menu" style={{ position: 'absolute', left: 8, top: 40, zIndex: 5, minWidth: 250, maxHeight: 360, overflowY: 'auto', background: 'var(--rai)', border: '1px solid var(--ln)', borderRadius: 10, padding: 4, boxShadow: '0 12px 40px rgba(0,0,0,.35)' }}>
                  {list.map((f) => <button key={f.file} type="button" role="menuitem" className="row-hover" onClick={() => pick(f.file)} style={{ display: 'flex', alignItems: 'center', gap: 8, width: '100%', height: 30, padding: '0 8px', border: 0, borderRadius: 6, background: f.file === file ? 'var(--sel)' : 'transparent', color: 'var(--ink)', fontSize: 13, fontWeight: f.file === file ? 600 : 500, textAlign: 'left' }}><Icon n="file" s={14} c="var(--low)" />{f.file}</button>)}
                  <div style={{ height: 1, background: 'var(--ln)', margin: '4px 0' }} />
                  <button type="button" role="menuitem" className="row-hover" onClick={() => void fresh(false)} style={{ display: 'flex', alignItems: 'center', gap: 8, width: '100%', height: 30, padding: '0 8px', border: 0, borderRadius: 6, background: 'transparent', color: 'var(--ink)', fontSize: 13, textAlign: 'left' }}><Icon n="plus" s={14} c="var(--low)" />New indicator</button>
                  <button type="button" role="menuitem" className="row-hover" onClick={() => { setMenu(false); setNamed(file.replace(/\.py$/, '')); }} style={{ display: 'flex', alignItems: 'center', gap: 8, width: '100%', height: 30, padding: '0 8px', border: 0, borderRadius: 6, background: 'transparent', color: 'var(--ink)', fontSize: 13, textAlign: 'left' }}><Icon n="code" s={14} c="var(--low)" />Rename {file}</button>
                  <button type="button" role="menuitem" className="row-hover" onClick={() => { setMenu(false); setDel(true); }} style={{ display: 'flex', alignItems: 'center', gap: 8, width: '100%', height: 30, padding: '0 8px', border: 0, borderRadius: 6, background: 'transparent', color: 'var(--dn)', fontSize: 13, textAlign: 'left' }}><Icon n="trash" s={14} />Delete {file}</button>
                </div>
              ) : null}
              <div {...pasteBox} style={{ flex: 1, minHeight: 0, overflow: 'hidden', background: 'var(--well)' }}>
                {code !== null && of === file ? <CodeEditor key={file} value={code} onChange={(t) => { typed.current = true; setNote(null); setCode(t); }} nums={nums} problem={bad ? { line: bad.line, message: bad.message } : null} label={`The code of ${file}`} library={library} onHelp={(w) => go(w ? 'docs?q=' + encodeURIComponent(w) : 'docs')} /> : null}
              </div>
              <div role="status" style={{ minHeight: 40, flex: 'none', display: 'flex', alignItems: 'center', gap: 10, padding: '0 16px', borderTop: '1px solid var(--ln)', fontSize: 13, boxSizing: 'border-box' }}>
                {slow ? <><Icon n="clock" s={14} c="var(--mid)" /><span style={{ color: 'var(--mid)' }}>Running</span></>
                  : bad ? <><Icon n="warn" s={14} c="var(--dn)" /><span className="sel" style={{ padding: '8px 0', lineHeight: 1.35 }}>{bad.line ? `Line ${bad.line}: ` : ''}{bad.message}</span></>
                  : ans?.ok ? <><Icon n="check" s={14} c="var(--up)" w={2.2} />Works on {marketName(m)}</> : null}
              </div>
            </Card>
            <div style={{ minWidth: 0, minHeight: 0, display: 'flex', flexDirection: 'column', gap: 8 }}>
              <Card style={{ flex: 1, minHeight: 0 }}>
                <div ref={box} style={{ flex: 1, minHeight: 0, minWidth: 0, display: 'flex', flexDirection: 'column', background: 'var(--well)', opacity: bad && good ? 0.45 : 1 }}>
                  {missing ? <Note title={`${marketName(m)} is not on ${HERE} yet`} action={<B2 kind="main" to="data/add">Get the data</B2>}>Download its candles once and your indicator draws on them.</Note>
                    : err || bars.error ? <Note title="It could not be run" tone="dn">{(err || bars.error)!.message}</Note>
                    : ready && h ? <StackChart bars={d!} items={[item!]} start={{ n: 195, to: d!.n + 5 }} resetKey={file + mk} opts={{ ph: good!.own ? Math.round(h * 0.44) : 0, head: 1.2 }} over={over} />
                    : bad && !good ? <Note title="Nothing to draw yet">The picture comes back when the code runs.</Note> : null}
                </div>
              </Card>
              <Card style={{ height: 112, flex: 'none' }}>
                <div style={{ flex: 1, display: 'flex', alignItems: 'center', gap: 54, padding: '0 24px', opacity: bad && good ? 0.45 : 1 }}>
                  <div style={{ fontSize: 19, lineHeight: 1.2, fontWeight: 650, letterSpacing: '-.025em', width: 150 }}>On the bars it marks</div>
                  {af ? <>
                    <Fig v={String(af.times)} label={`${af.times === 1 ? 'time' : 'times'} in ${af.days} days`} />
                    {af.measured ? <><Fig v={Math.round((af.higher || 0) * 100) + '%'} label="higher a day later" /><Fig v={pct(af.move || 0)} label="average move" c={(af.move || 0) >= 0 ? 'var(--up)' : 'var(--dn)'} /></>
                      : !af.times && !/\bdef\s+mark\s*\(/.test(code || '') ? <span style={{ fontSize: 13, color: 'var(--mid)', maxWidth: 300, lineHeight: 1.4 }}>Write mark(self, out) to mark bars, and what price did after them is counted here.</span> : null}
                  </> : null}
                </div>
              </Card>
            </div>
          </div>
        )}
      {del && file ? <Confirm title={`Delete ${file}?`} yes="Delete" onYes={remove} onNo={() => setDel(false)}>The file is removed from {HERE}. This can not be undone.</Confirm> : null}
    </main>
  );
}
