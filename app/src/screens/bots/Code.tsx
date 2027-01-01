// Code: the bot's file in the middle, the files on the left, what the code makes on the right. Every change is
// written to the file and tested again at once; a mistake in the code marks its line and says what it means.
import { CSSProperties, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { GRID, R } from '../../app';
import { BotBar, botPath, useBot } from '../../bot';
import { ticks } from '../../chart/draw';
import { Paint, Surface } from '../../chart/Surface';
import { dtime, money, pct, price, tone } from '../../fmt';
import { A, go, Params } from '../../router';
import { rpc, RpcError, useRpc } from '../../rpc';
import { alpha, FONT, P } from '../../theme';
import { B2, Card, Grow, Icon, Note, Panel, Sp } from '../../ui';
import { CodeEditor, Num } from '../../ui/CodeEditor';
import { useLibrary } from '../../ui/library';
import { usePasted } from '../../ui/theirs';
import { daysText } from '../test/common';
import { About, BotRow, Changed, keptText, Market, Trouble, troubleLine, marketName } from './parts';
import { HERE } from '../../ui/os';

type Trade = { t_in: number; t_out: number; side: number; inp: number; out: number; why: string; net: number };
type Figures = { net: number; n: number; eq: number[] };
type Good = { market: Market; bars: number; days: number; kept: number; net: number; n: number; dd: number; sharpe: number; win: number; eq: number[]; trades: Trade[]; log: [number, string][]; printed: string; note?: string | null; saved: Figures | null; against: number | null; changed: Changed; error?: undefined };
type Bad = { market: Market; error: Trouble; printed: string | null; saved: Figures | null; changed: Changed };
type Read = { file: string; code: string; about: About; changed: Changed };
type Template = { id: string; title: string };

const say = (e: unknown) => (e instanceof RpcError ? e.message : String(e));

/** Python counts columns in bytes, the editor in characters: the same on a line of plain letters, not on others. */
function column(line: string, bytes: number) {
  if (!/[^\x00-\x7f]/.test(line)) return bytes;
  const enc = new TextEncoder();
  let b = 0, i = 0;
  for (const ch of line) { if (b >= bytes) break; b += enc.encode(ch).length; i += ch.length; }
  return i;
}
/** The numbers of the first bot in the file that can be dragged: the defaults of its `Param`s, where they sit in `code`. */
function numsOf(about: About, code: string): Num[] {
  const lines = code.split('\n'), out: Num[] = [];
  for (const p of about.bots[0]?.params || []) {
    if (!p.line || p.col === undefined || p.end === undefined || p.line > lines.length) continue;
    const l = lines[p.line - 1];
    out.push({ name: p.name, line: p.line, col: column(l, p.col), end: column(l, p.end), value: p.value, lo: p.lo, hi: p.hi, step: p.step, percent: p.percent, whole: p.whole });
  }
  return out;
}

const fileRow = (d: number, on: boolean): CSSProperties => ({ display: 'flex', alignItems: 'center', gap: 7, height: 27, width: '100%', boxSizing: 'border-box', padding: `0 12px 0 ${12 + d * 16}px`, border: 0, fontSize: 12.5, textAlign: 'left',
  color: on || d === 0 ? 'var(--ink)' : 'var(--mid)', fontWeight: d === 0 ? 600 : 500, background: on ? 'var(--sel)' : 'transparent', whiteSpace: 'nowrap' });
const stat = (l: string, v: string) => <div><div style={{ fontSize: 12, color: 'var(--low)' }}>{l}</div><div style={{ fontSize: 17, fontWeight: 650 }}>{v}</div></div>;
/** Plain words from the host; what stands between backticks is code. */
const words = (t: string) => t.split('`').map((x, i) => (i % 2 ? <span key={i} style={{ fontFamily: 'var(--mono)', fontSize: '0.93em' }}>{x}</span> : x));
const axis = (v: number) => (Math.abs(v) >= 1000 ? '$' + +(v / 1000).toFixed(1) + 'k' : '$' + Math.round(v));

/** The equity of the code as it is now over the saved version's (grey). */
function Equity({ now, was, up }: { now: number[]; was: number[] | null; up: boolean }) {
  const paint: Paint = (g, w, h) => {
    const p = P(), ax = 52, W = w - ax;
    let lo = Infinity, hi = -Infinity;
    for (const a of [now, was]) if (a) for (const v of a) { if (v < lo) lo = v; if (v > hi) hi = v; }
    // a line that never moves still gets a scale around it
    if (!(hi - lo > Math.abs(hi) * 1e-6)) { const m = Math.abs(hi) * 0.01 || 1; lo -= m; hi += m; }
    const pad = (hi - lo) * 0.07; lo -= pad; hi += pad;
    const Y = (v: number) => (hi - v) / (hi - lo) * (h - 6) + 3;
    g.fillStyle = p.pan; g.fillRect(0, 0, w, h);
    g.font = '11px ' + FONT; g.textBaseline = 'middle'; g.strokeStyle = p.grid; g.lineWidth = 1; g.fillStyle = p.low;
    for (const v of ticks(lo, hi, 3)) { const y = Math.round(Y(v)) + 0.5; g.beginPath(); g.moveTo(0, y); g.lineTo(W, y); g.stroke(); g.fillText(axis(v), W + 8, y); }
    const line = (a: number[], c: string, lw: number) => { const n = a.length; g.beginPath(); for (let i = 0; i < n; i++) { const x = n > 1 ? i / (n - 1) * W : 0; if (i) g.lineTo(x, Y(a[i])); else g.moveTo(0, Y(a[0])); } g.strokeStyle = c; g.lineWidth = lw; g.lineJoin = 'round'; g.stroke(); };
    if (was && was.length) line(was, p.low, 1.4);
    if (!now.length) return;
    const c = up ? p.up : p.dn;
    line(now, c, 2.4); g.lineTo(W, h); g.lineTo(0, h); g.fillStyle = alpha(c, 0.13); g.fill();
  };
  return <Surface paint={paint} label="Equity now against the saved version" />;
}

/** What the code makes: net profit, against the saved version, the equity line, four figures. `dim` greys a result that is not the code's any more. */
function Result({ r, dim }: { r: Good; dim?: boolean }) {
  const text = money(r.net, 0), same = r.against !== null && money(r.against, 0).replace(/[+-]/, '') === '$0';
  return (
    <div style={{ opacity: dim ? 0.4 : 1 }}>
      <div style={{ padding: '16px 18px 0' }}>
        <div style={{ fontSize: 13, color: 'var(--mid)' }}>{dim ? 'The last result that ran' : `Net profit, ${daysText(r.days)}`}</div>
        <div style={{ fontSize: text.length > 9 ? 48 : text.length > 7 ? 60 : 72, lineHeight: 0.98, fontWeight: 650, letterSpacing: '-.04em', whiteSpace: 'nowrap', color: tone(r.net), marginTop: dim ? 6 : 0 }}>{text}</div>
        {r.against === null || dim ? null : <div style={{ fontSize: 14, fontWeight: 600, marginTop: 8, color: same ? 'var(--mid)' : tone(r.against) }}>{same ? 'Same as saved' : `${money(r.against, 0)} against saved`}</div>}
        {r.kept > 0 && !dim ? <div style={{ fontSize: 12.5, lineHeight: 1.45, color: 'var(--mid)', marginTop: 6 }}>{keptText(r.kept)} kept out of this figure. Report shows them.</div> : null}
      </div>
      {dim ? null : <div style={{ height: 176, padding: '10px 4px 0 18px', boxSizing: 'content-box' }}><Equity now={r.eq} was={r.saved ? r.saved.eq : null} up={r.net >= 0} /></div>}
      <div style={{ display: 'flex', justifyContent: 'space-between', padding: '12px 18px 14px' }}>{stat('Worst drop', pct(r.dd, 1, false))}{stat('Sharpe', r.sharpe === null || r.sharpe === undefined ? 'n/a' : r.sharpe.toFixed(2))}{stat('Trades', String(r.n))}{stat('Won', pct(r.win, 0, false))}</div>
    </div>
  );
}

const CELLS = '78px 32px 58px 58px minmax(0,1fr) 62px';
function Trades({ list, note }: { list: Trade[]; note?: string | null }) {
  if (!list.length) return <Note title="No trades">{note}</Note>;
  const cell = (right = true): CSSProperties => ({ textAlign: right ? 'right' : 'left', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' });
  return (
    <div className="scroll" style={{ flex: 1, fontSize: 12 }}>
      <div style={{ display: 'grid', gridTemplateColumns: CELLS, gap: 7, alignItems: 'center', height: 26, padding: '0 12px', color: 'var(--low)', fontSize: 11.5, position: 'sticky', top: 0, background: 'var(--pan)' }}>
        <span>Closed</span><span>Side</span><span style={cell()}>Entry</span><span style={cell()}>Exit</span><span style={cell(false)}>Why</span><span style={cell()}>Profit</span>
      </div>
      {list.map((t, i) => (
        <div key={i} style={{ display: 'grid', gridTemplateColumns: CELLS, gap: 7, alignItems: 'center', height: 25, padding: '0 12px', borderTop: '1px solid var(--grid)' }}>
          <span style={cell(false)}>{dtime(t.t_out)}</span><Sp c={t.side > 0 ? 'var(--up)' : 'var(--dn)'}>{t.side > 0 ? 'Long' : 'Short'}</Sp>
          <span style={cell()}>{price(t.inp)}</span><span style={cell()}>{price(t.out)}</span><span style={{ ...cell(false), color: 'var(--mid)' }}>{t.why}</span><Sp c={tone(t.net)} w={600} style={cell()}>{money(t.net, Math.abs(t.net) < 1000 ? 2 : 0)}</Sp>
        </div>
      ))}
    </div>
  );
}
const PRE: CSSProperties = { margin: 0, font: '500 12px/1.6 var(--mono)', color: 'var(--mid)', whiteSpace: 'pre-wrap', overflowWrap: 'anywhere' };
function Log({ log, printed }: { log: [number, string][]; printed: string }) {
  if (!log.length && !printed) return <Note title="Nothing logged"><span className="sel" style={{ fontFamily: 'var(--mono)', fontSize: 12 }}>self.log("text")</span> in the bot writes a line here.</Note>;
  return (
    <div className="scroll sel" style={{ flex: 1, padding: '8px 12px' }}>
      {log.map(([t, s], i) => <div key={i} style={{ display: 'grid', gridTemplateColumns: '82px minmax(0,1fr)', gap: 8, font: '500 12px/1.6 var(--mono)' }}><span style={{ color: 'var(--low)', fontFamily: 'var(--font)' }}>{dtime(t)}</span><span style={{ overflowWrap: 'anywhere' }}>{s}</span></div>)}
      {printed ? <pre style={{ ...PRE, marginTop: log.length ? 8 : 0 }}>{printed}</pre> : null}
    </div>
  );
}

/** What a closing screen had to write, by file, until it is written. A write that failed (a full disk) has no screen left to say so:
 *  the next opening puts the text back, as long as the file is still the one it changed. */
const unwritten = new Map<string, { was: string; text: string }>();

export default function Code({ params }: { params: Params; query: URLSearchParams }) {
  return <Editor key={params.file} file={params.file} />;
}

function Editor({ file }: { file: string }) {
  const bot = useBot(file), files = useRpc<BotRow[]>('bots.list'), starters = useRpc<Template[]>('bots.templates'), library = useLibrary();
  // the text the editor was given (a load, an undo); what the person types lives in the editor and in `S.text`
  const [doc, setDoc] = useState<{ code: string; n: number } | null>(null);
  const [nums, setNums] = useState<Num[]>([]), [name, setName] = useState<string | null>(null);
  const [res, setRes] = useState<Good | null>(null), [bad, setBad] = useState<Bad | null>(null), [changed, setChanged] = useState<Changed>(null);
  const [gone, setGone] = useState<RpcError | null>(null), [hostFail, setHostFail] = useState<RpcError | null>(null), [saveFail, setSaveFail] = useState<string | null>(null);
  const [run, setRun] = useState<number | null>(null), [now, setNow] = useState(0), [stopped, setStopped] = useState(false), [tab, setTab] = useState('Trades');
  // a file of maker bots only: its name (Market making runs it)
  const [maker, setMaker] = useState<string | null>(null);
  const S = useRef({ text: '', written: '', ready: false, live: true, timer: 0 as any, due: 0, grace: 0 as any, busy: false, again: false, since: 0, dragged: false, key: 0 }).current;
  // code was pasted: nothing is written or run until the person says so
  const { held, ask, box } = usePasted('bots/' + file, useCallback(() => (S.ready ? S.text : null), [S]), (before, run) => {
    if (!run) { S.text = before; setDoc((d) => ({ code: before, n: (d?.n || 0) + 1 })); }
    flush();
  });

  const told = useCallback((about: About, text: string) => {
    if (about.error) return;
    setName(about.bots[0]?.name || null);
    if (S.text === text) setNums(numsOf(about, text));
  }, [S]);

  const show = useCallback((r: Good | Bad, stale: boolean) => {
    setChanged(r.changed); setHostFail(null); setStopped(false); setMaker(null);
    if (r.error) {
      // a mistake half way through a word is not worth saying: wait until the typing has stopped
      if (stale) return;
      clearTimeout(S.grace);
      const put = () => { if (S.live) setBad(r as Bad); };
      if (Date.now() - S.key < 1200) S.grace = setTimeout(put, 400); else put();
    } else { clearTimeout(S.grace); setBad(null); setRes(r as Good); }
  }, [S]);

  /** Write the file if the text moved, then test it. One at a time: a call while one runs makes it run once more. */
  const cycle = useCallback(async () => {
    if (!S.ready || held.current !== null) return;
    if (S.busy) { S.again = true; return; }
    S.busy = true;
    try {
      do {
        S.again = false;
        if (held.current !== null) return;
        const text = S.text;
        if (text !== S.written) {
          try {
            const w = await rpc<{ about: About; changed: Changed }>('bots.write', { file, code: text });
            S.written = text;
            if (!S.live) return;
            setChanged(w.changed); setSaveFail(null); told(w.about, text);
          } catch (e) { if (S.live) setSaveFail(say(e)); return; }
        }
        S.since = Date.now(); setRun(S.since);
        try {
          const r = await rpc<Good | Bad>('bots.try', { file });
          if (!S.live) return;
          show(r, S.again);
        } catch (e) {
          if (!S.live) return;
          if (e instanceof RpcError && e.code === 'cancelled') { if (!S.again) setStopped(true); }
          else if (e instanceof RpcError && e.code === 'maker') { setMaker(String((e.detail as { name?: string } | undefined)?.name || 'Maker bot')); setHostFail(null); setBad(null); setRes(null); }
          else if (e instanceof RpcError) setHostFail(e); else setHostFail(new RpcError('bridge', String(e)));
        }
      } while (S.again);
    } finally { S.busy = false; if (S.live) setRun(null); }
  }, [S, file, show, told]);

  // open the file: it becomes the saved version the result is compared with, unless an earlier change was never kept
  useEffect(() => {
    let mine = true;
    S.live = true; S.ready = false;
    (async () => {
      try {
        const r = await rpc<Read>('bots.read', { file });
        const k = await rpc<{ changed: Changed }>('bots.keep', { file, open: true });
        if (!mine) return;
        const left = unwritten.get(file);
        unwritten.delete(file);
        S.written = r.code; S.text = left && left.was === r.code ? left.text : r.code; S.ready = true;
        setDoc({ code: S.text, n: 0 }); setChanged(k.changed); told(r.about, r.code);
        void cycle(); // writes a text that was put back, and says so when it fails again
      } catch (e) { if (mine) setGone(e instanceof RpcError ? e : new RpcError('bridge', String(e))); }
    })();
    return () => {
      mine = false; S.live = false; clearTimeout(S.timer); clearTimeout(S.grace);
      // nothing typed is lost when the screen closes, and a test nobody waits for is stopped
      const text = held.current ?? S.text;
      if (S.ready && text !== S.written) {
        const it = { was: S.written, text };
        unwritten.set(file, it); S.written = text;
        void rpc('bots.write', { file, code: text }).then(() => { if (unwritten.get(file) === it) unwritten.delete(file); }, () => {});
      }
      if (S.busy && Date.now() - S.since > 1000) void rpc('bots.stop', { file }).catch(() => {});
    };
  }, [S, file, cycle, told]);

  // while a test runs, the seconds it has taken
  useEffect(() => {
    if (run === null) return;
    setNow(Date.now());
    const t = setInterval(() => setNow(Date.now()), 250);
    return () => clearInterval(t);
  }, [run]);

  const fire = useCallback(() => {
    S.timer = 0;
    // a test that has run this long is of code that is gone: stop it instead of waiting for it
    if (S.busy && Date.now() - S.since > 1500) void rpc('bots.stop', { file }).catch(() => {});
    void cycle();
  }, [S, file, cycle]);
  const onChange = useCallback((text: string) => {
    if (!S.ready || text === S.text) return;
    S.text = text; clearTimeout(S.grace);
    // the editor says "a number was dragged" right after the change: wait for it before choosing how soon to test
    queueMicrotask(() => {
      const drag = S.dragged, ms = drag ? 40 : 300, t = Date.now();
      S.dragged = false;
      if (!drag) S.key = t;
      if (drag && S.timer && S.due - t <= ms) return;
      clearTimeout(S.timer); S.due = t + ms; S.timer = setTimeout(fire, ms);
    });
  }, [S, fire]);
  const onNum = useCallback(() => { S.dragged = true; }, [S]);
  const flush = useCallback(() => { clearTimeout(S.timer); S.timer = 0; void cycle(); }, [S, cycle]);

  const keep = async () => {
    if (held.current !== null) return;
    clearTimeout(S.timer); S.timer = 0;
    try {
      if (S.text !== S.written) { const text = S.text, w = await rpc<{ about: About }>('bots.write', { file, code: text }); S.written = text; told(w.about, text); }
      await rpc('bots.keep', { file }); setChanged(null); void cycle();
    } catch (e) { setSaveFail(say(e)); }
  };
  const undo = async () => {
    clearTimeout(S.timer); S.timer = 0;
    try {
      const r = await rpc<Read>('bots.undo', { file });
      S.text = S.written = r.code; S.key = 0;
      setDoc((d) => ({ code: r.code, n: (d?.n || 0) + 1 })); setChanged(null); told(r.about, r.code); void cycle();
    } catch (e) { setSaveFail(say(e)); }
  };
  const market = async (m: Market) => { try { await bot.setMarket(m); setRes(null); void cycle(); } catch (e) { setHostFail(e instanceof RpcError ? e : new RpcError('bridge', String(e))); } };
  const example = async (id: string) => {
    try {
      const r = await rpc<{ file: string }>('bots.new', { template: id, name: id === 'blank' ? 'my_bot' : id });
      if (bot.meta) await rpc('bots.meta', { file: r.file, market: bot.meta.market });
      go(botPath(r.file, 'code'));
    } catch (e) { setSaveFail(say(e)); }
  };

  // the bar on top and the list on the left hear when the bot's name or its trouble changes
  const err = bad ? bad.error : null, wrong = !!err, reloadBot = bot.reload, reloadFiles = files.reload, first = useRef(true);
  useEffect(() => { if (first.current) { first.current = false; return; } void reloadBot(); reloadFiles(); }, [wrong, name, reloadBot, reloadFiles]);
  // too slow for this screen, which waits 30 seconds: the Report waits 30 minutes, so the way there stays open
  const late = err?.type === 'Timeout';
  const problem = useMemo(() => (err && err.here && err.line ? { line: err.line, message: err.short || err.message } : null), [err]);

  if (gone) return <Note title={gone.code === 'not_found' ? `There is no bot file ${file}` : 'The file could not be opened'} action={<B2 to="bots" icon="back">All bots</B2>}>{gone.code === 'not_found' ? undefined : gone.message}</Note>;

  const slow = run !== null && now - run >= 300, secs = run !== null ? Math.floor((now - run) / 1000) : 0;
  const mine = (files.data || []).map((f) => ({ ...f, error: f.file === file ? (wrong ? err : null) : f.error }));
  const next: [string, string, 'chart' | 'layers'] = maker ? ['Market making', `quote?bot=${encodeURIComponent(file)}`, 'layers'] : ['Next: read the report', botPath(file, 'report'), 'chart'];
  const nextStyle: CSSProperties = { display: 'inline-flex', alignItems: 'center', justifyContent: 'center', gap: 8, height: 34, padding: '0 14px', borderRadius: 8, background: 'var(--yel)', color: '#060708', font: '650 13px/1 var(--font)', whiteSpace: 'nowrap', opacity: 0.4 };

  const left = (
    <Panel title="Files" style={R} right={<A to="bots/new" label="New bot" style={{ color: 'var(--low)' }}><Icon n="plus" s={14} /></A>}>
      <div className="scroll" style={{ flex: 1, padding: '5px 0' }}>
        <div style={fileRow(0, false)}><Icon n="fold" s={14} c="var(--low)" />My bots</div>
        {mine.map((f) => (
          <A key={f.file} to={botPath(f.file, 'code')} title={f.error ? troubleLine(f.error) : undefined} style={fileRow(1, f.file === file)}>
            <Icon n="file" s={14} c="var(--low)" /><span style={{ overflow: 'hidden', textOverflow: 'ellipsis' }}>{f.file}</span><Grow />
            {f.error ? <span aria-label="One error" style={{ width: 16, height: 16, borderRadius: 5, background: 'var(--dn)', color: 'var(--inkon)', display: 'grid', placeItems: 'center', fontSize: 11, fontWeight: 700, flex: 'none' }}>1</span> : null}
          </A>
        ))}
        {starters.data ? <div style={fileRow(0, false)}><Icon n="fold" s={14} c="var(--low)" />Examples</div> : null}
        {(starters.data || []).map((t) => <button key={t.id} type="button" className="row-hover" title={`${t.title}: open a copy as a new bot`} onClick={() => void example(t.id)} style={fileRow(1, false)}><Icon n="file" s={14} c="var(--low)" /><span style={{ overflow: 'hidden', textOverflow: 'ellipsis' }}>{t.id}.py</span></button>)}
      </div>
    </Panel>
  );

  const status = saveFail ? <><Icon n="warn" s={14} c="var(--dn)" /><span style={{ color: 'var(--dn)' }}>The file could not be saved: {saveFail}</span></>
    : slow ? <><span style={{ width: 8, height: 8, borderRadius: '50%', background: 'var(--yel)', flex: 'none' }} /><span>{secs >= 1 ? `Testing, ${secs} s` : 'Testing'}</span><Grow />{secs >= 1 ? <B2 h={26} icon="stop" onClick={() => void rpc('bots.stop', { file }).catch(() => {})}>Stop</B2> : null}</>
    : stopped ? <><Icon n="stop" s={13} c="var(--low)" /><span style={{ color: 'var(--mid)' }}>Stopped before it finished</span><Grow /><B2 h={26} icon="play" onClick={flush}>Test again</B2></>
    : err ? <><Icon n="warn" s={15} w={2} /><span style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{troubleLine(err)}</span></>
    : maker ? <><Icon n="layers" s={14} c="var(--low)" /><span style={{ color: 'var(--mid)' }}>A maker bot: Market making tests it</span></>
    : hostFail ? <><Icon n="warn" s={14} c="var(--dn)" /><span style={{ color: 'var(--dn)' }}>Not tested</span></>
    : res ? <><Icon n="check" s={14} c="var(--up)" w={2.2} /><span>Tested {res.bars.toLocaleString('en-US')} bars, {res.n.toLocaleString('en-US')} {res.n === 1 ? 'trade' : 'trades'}, {money(res.net, 0)}</span></> : null;
  const loud = !saveFail && !slow && !stopped && wrong;

  const middle = (
    <Card>
      <header style={{ height: 40, flex: 'none', display: 'flex', alignItems: 'center', gap: 8, padding: '0 16px', borderBottom: '1px solid var(--ln)', fontSize: 13, fontWeight: 600 }}>
        <Icon n="file" s={14} c="var(--low)" />{file}<Grow />{nums.length && !wrong ? <span style={{ fontWeight: 500, fontSize: 12.5, color: 'var(--mid)' }}>Drag a yellow number</span> : null}
        <B2 h={26} kind="ghost" icon="book" to="docs" title="Everything a bot may use. F1 on a word looks it up." style={{ padding: '0 8px' }}>Docs</B2>
      </header>
      <div style={{ height: 46, flex: 'none', display: 'flex', alignItems: 'center', gap: 10, padding: '0 8px 0 16px', borderBottom: '1px solid var(--ln)', fontSize: 13 }}>
        {changed ? <><span style={{ fontWeight: 600 }}>Changed since saved</span><Sp c="var(--up)" w={600}>+{changed.added}</Sp><Sp c="var(--dn)" w={600}>-{changed.removed}</Sp><Grow /><B2 h={30} title="Go back to the saved version" onClick={() => void undo()}>Undo</B2><B2 kind="ink" icon="check" h={30} title="Make this the saved version. Until then the earlier one stays, also when you close this screen." onClick={() => void keep()}>Keep</B2></>
          : <span style={{ fontWeight: 600, color: 'var(--mid)' }}>{doc ? 'Saved' : ''}</span>}
      </div>
      <div {...box} style={{ flex: 1, minHeight: 0, background: 'var(--well)' }}>
        {doc ? <CodeEditor key={doc.n} value={doc.code} onChange={onChange} nums={nums} onNum={onNum} problem={problem} onSave={flush} label={`Code of ${file}`} library={library} onHelp={(w) => go(w ? 'docs?q=' + encodeURIComponent(w) : 'docs')} /> : null}
      </div>
      <div role="status" style={{ height: 36, flex: 'none', display: 'flex', alignItems: 'center', gap: 10, padding: '0 8px 0 16px', borderTop: loud ? 0 : '1px solid var(--ln)', fontSize: 12.5, background: loud ? 'var(--dn)' : 'transparent', color: loud ? 'var(--inkon)' : 'var(--ink)', fontWeight: loud ? 600 : 400 }}>{status}</div>
    </Card>
  );

  const right = maker ? (
    <Card style={{ gridRow: '1 / span 2' }}>
      <Note title={`${maker} is a maker bot`} action={<B2 kind="main" icon="layers" to={`quote?bot=${encodeURIComponent(file)}`}>Market making</B2>}>
        It keeps quotes on an order book instead of trading on candles. Market making tests it on a recorded book, and runs it on the live book on paper.
      </Note>
    </Card>
  ) : hostFail ? (
    <Card style={{ gridRow: '1 / span 2' }}>
      {hostFail.code === 'not_found' && bot.meta
        ? <Note title={`${marketName(bot.meta.market)} is not on ${HERE}`} action={<B2 kind="main" to="data/add" icon="db">Get the data</B2>} />
        : <Note title="The test could not start" action={<B2 onClick={flush}>Try again</B2>}>{hostFail.message}</Note>}
    </Card>
  ) : err && bad ? (
    <>
      <Card>
        <div className="sel" style={{ padding: 20 }}>
          <div style={{ fontSize: 15, fontWeight: 600, color: 'var(--dn)' }}>{err.title}</div>
          <div style={{ fontSize: 84, lineHeight: 1, fontWeight: 650, letterSpacing: '-.05em', margin: '6px 0 14px', whiteSpace: 'nowrap' }}>{err.here && err.line ? `Line ${err.line}` : 'Stopped'}</div>
          <div style={{ fontSize: 15, lineHeight: 1.5 }}>{words(err.means || err.short)}</div>
          {err.hint ? <div style={{ fontSize: 15, lineHeight: 1.5, marginTop: 6, fontWeight: 600 }}>{err.hint}</div> : null}
          {late ? <div style={{ fontSize: 15, lineHeight: 1.5, marginTop: 6, fontWeight: 600 }}>The Report gives it 30 minutes.</div> : (
            <div style={{ marginTop: 16, background: 'var(--well)', borderRadius: 10, padding: '12px 14px', font: '500 12.5px/1.6 var(--mono)', color: 'var(--mid)', overflowWrap: 'anywhere' }}>
              {err.line ? <>{(err.file || file).split('/').pop()}, line {err.line}{err.function && !err.function.startsWith('<') ? `, ${err.function}` : ''}<br /></> : null}{err.type}: {err.message}
            </div>
          )}
          {bad.printed ? <><div style={{ fontSize: 12, color: 'var(--low)', margin: '14px 0 6px' }}>Printed before it stopped</div><div className="scroll" style={{ maxHeight: 132, background: 'var(--well)', borderRadius: 10, padding: '10px 14px' }}><pre style={PRE}>{bad.printed}</pre></div></> : null}
        </div>
      </Card>
      {res ? <Card style={{ alignSelf: 'start' }}><Result r={res} dim /></Card> : <span />}
    </>
  ) : res ? (
    <>
      <Card><Result r={res} /></Card>
      <Panel tabs={['Trades', 'Log']} tab={tab} onTab={setTab} style={R} right={tab === 'Trades' && res.n > res.trades.length ? <span style={{ color: 'var(--low)' }}>The last {res.trades.length} of {res.n.toLocaleString('en-US')}</span> : null}>
        {tab === 'Trades' ? <Trades list={res.trades} note={res.note} /> : <Log log={res.log} printed={res.printed} />}
      </Panel>
    </>
  ) : <><Card style={{ height: 362 }} /><Card /></>;

  return (
    <>
      <BotBar file={file} on="Code" meta={bot.meta} onMarket={(m) => void market(m)} next={next} right={wrong && !late ? <span aria-disabled="true" title="The code has to run first" style={nextStyle}><Icon n="chart" s={15} />{next[0]}</span> : undefined} />
      {ask}
      <main style={{ ...GRID, gridTemplateColumns: '200px minmax(0,1fr) 384px' }}>
        {left}
        {middle}
        <div style={{ display: 'grid', gridTemplateRows: 'auto minmax(0,1fr)', gap: 8, minHeight: 0, minWidth: 0 }}>{right}</div>
      </main>
    </>
  );
}
