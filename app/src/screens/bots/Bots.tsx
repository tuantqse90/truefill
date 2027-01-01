// All bots: every bot file with what its last saved test made, how far it is checked, and whether it runs on paper.
import { useState } from 'react';
import { botPath } from '../../bot';
import { holdsUnseen, money, pct, tone } from '../../fmt';
import { A } from '../../router';
import { rpc, RpcError, useRpc } from '../../rpc';
import { B2, Coin, Confirm, Grow, Icon, Named, Note } from '../../ui';
import { BRING } from '../bring';
import { daysText } from '../test/common';
import { BotRow, makerOnly, marketName, sameMarket, Spark, troubleLine } from './parts';
import { HERE } from '../../ui/os';

type PaperBot = { id: string; file: string; state: string };
type Filter = 'All' | 'On paper' | 'Tested' | 'Not tested';
const FILTERS: Filter[] = ['All', 'On paper', 'Tested', 'Not tested'];
const COLS = 'minmax(0,1.15fr) 190px minmax(0,1fr) 190px 110px 150px 84px';
const NONE: Record<Filter, string> = { All: 'No bots yet', 'On paper': 'No bot runs on paper', Tested: 'No bot has a saved test', 'Not tested': 'Every bot has a saved test' };

/** Code gives a test 30 seconds, the Report 30 minutes: a bot that needed longer there is slow, not broken. */
const slow = (b: BotRow) => b.error?.type === 'Timeout' && !!b.bots?.length;
/** How far a bot is: Code, Report, Replay, Optimise, True fill, each lit when it is done, and what comes next (a bot
 *  with no numbers has nothing to optimise: its next step is true fill). The third is for a tooltip. */
function steps(b: BotRow): [boolean[], string, string?] {
  const d = b.done, lit = [d.code, d.report, d.report, d.optimise, d.fill];
  if (makerOnly(b) && !b.error) return [[true, false, false, false, false], 'Next: Market making'];
  if (slow(b)) return [lit, 'Took over 30 s in Code', 'The Report gives it 30 minutes.'];
  const next = b.error ? 'Stopped on an error' : !d.code ? 'Not tested' : !d.report ? 'Next: test' : !d.optimise && b.numbers !== 0 ? 'Next: optimise' : !d.fill ? 'Next: true fill' : null;
  // only that a check is kept is known here, not whether it is of the numbers and the market the bot has now
  return next ? [lit, next] : [lit, 'Was checked at true fill', 'With the numbers and the market the bot had then. The Report says whether it counts for the test you see.'];
}

const iconBtn = { width: 28, height: 28, display: 'grid', placeItems: 'center', border: 0, borderRadius: 7, background: 'transparent', color: 'var(--low)', padding: 0, position: 'relative', zIndex: 1 } as const;

export default function Bots() {
  const list = useRpc<BotRow[]>('bots.list');
  // the paper engine may not answer yet: then no bot is on paper
  const paper = useRpc<{ bots?: PaperBot[] } | PaperBot[]>('paper.list');
  const [filter, setFilter] = useState<Filter>('All');
  const [naming, setNaming] = useState<{ file: string; to: string; why: string | null } | null>(null);
  const [gone, setGone] = useState<BotRow | null>(null), [fail, setFail] = useState<string | null>(null);
  const runs = new Map<string, PaperBot>();
  for (const p of Array.isArray(paper.data) ? paper.data : paper.data?.bots || []) if (p && p.file && (p.state === 'running' || p.state === 'waiting' || !runs.has(p.file))) runs.set(p.file, p);
  const onPaper = (f: string) => { const p = runs.get(f); return p && (p.state === 'running' || p.state === 'waiting') ? p : null; };
  // a file without a bot in it is no bot: it stands under them, and only where every file is asked for
  const files = list.data || [], all = files.filter((b) => !b.helper), helpers = filter === 'All' ? files.filter((b) => b.helper) : [];
  const rows = all.filter((b) => (filter === 'All' ? true : filter === 'On paper' ? !!onPaper(b.file) : filter === 'Tested' ? !!b.last : !b.last));

  const rename = async () => {
    if (!naming) return;
    const to = naming.to.trim();
    if (!to || to + '.py' === naming.file) { setNaming(null); return; }
    try { await rpc('bots.rename', { file: naming.file, to }); setNaming(null); list.reload(); } catch (e) { setNaming({ ...naming, why: e instanceof RpcError ? e.message : String(e) }); }
  };
  const remove = async () => {
    if (!gone) return;
    try { await rpc('bots.delete', { file: gone.file }); setFail(null); } catch (e) { setFail(e instanceof RpcError ? e.message : String(e)); }
    setGone(null); list.reload();
  };

  const row = (b: BotRow) => {
    const helper = !!b.helper, name = helper ? b.file : b.name || b.file.replace(/\.py$/, ''), [lit, next, more] = steps(b), run = onPaper(b.file), last = b.error ? null : b.last, edit = naming && naming.file === b.file ? naming : null;
    return (
      <div key={b.file} style={{ position: 'relative', flex: 'none', minHeight: helper ? 68 : 115, display: 'grid', gridTemplateColumns: COLS, gap: 22, alignItems: 'center', borderRadius: 10, background: 'var(--pan)', padding: '0 20px', boxSizing: 'border-box' }}>
        <A to={botPath(b.file, last ? 'report' : 'code')} label={`Open ${name}`} style={{ position: 'absolute', inset: 0, borderRadius: 10 }} />
        <span style={{ display: 'flex', alignItems: 'center', gap: 14, minWidth: 0 }}>
          {b.error ? <span style={{ width: 38, height: 38, borderRadius: '50%', background: 'var(--dn)', color: 'var(--inkon)', display: 'grid', placeItems: 'center', flex: 'none' }}><Icon n="warn" s={19} w={2} /></span> : helper || makerOnly(b) ? <span style={{ width: 38, height: 38, borderRadius: '50%', background: 'var(--ln)', color: 'var(--mid)', display: 'grid', placeItems: 'center', flex: 'none' }}><Icon n={helper ? 'file' : 'layers'} s={18} /></span> : <Coin s={b.market.symbol} z={38} />}
          {edit ? (
            <span style={{ position: 'relative', zIndex: 1, minWidth: 0, flex: 1 }}>
              <span style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
                <input autoFocus aria-label="File name" value={edit.to} spellCheck={false} onChange={(e) => setNaming({ ...edit, to: e.target.value.replace(/\s+/g, '_').replace(/[^A-Za-z0-9_-]/g, ''), why: null })}
                  onKeyDown={(e) => { if (e.key === 'Enter') void rename(); else if (e.key === 'Escape') setNaming(null); }}
                  style={{ flex: 1, minWidth: 0, height: 32, boxSizing: 'border-box', padding: '0 9px', borderRadius: 8, border: '1px solid var(--ln)', background: 'var(--well)', color: 'var(--ink)', fontSize: 15, fontWeight: 600, outline: 'none' }} />
                <span style={{ color: 'var(--low)', fontSize: 13 }}>.py</span>
                <button type="button" aria-label="Save the name" onClick={() => void rename()} style={{ ...iconBtn, color: 'var(--ink)', background: 'var(--rai)' }}><Icon n="check" s={15} w={2} /></button>
                <button type="button" aria-label="Keep the old name" onClick={() => setNaming(null)} style={iconBtn}><Icon n="x" s={14} /></button>
              </span>
              {edit.why ? <span role="alert" style={{ display: 'block', marginTop: 4, fontSize: 12.5, lineHeight: 1.3, color: 'var(--dn)', overflowWrap: 'anywhere' }}>{edit.why}</span> : null}
            </span>
          ) : (
            <span style={{ minWidth: 0 }}>
              <span style={{ display: 'block', fontSize: helper ? 16 : 21, fontWeight: 650, letterSpacing: '-.025em', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>{name}</span>
              <span style={{ display: 'block', fontSize: 13, color: 'var(--mid)', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>{helper ? (b.used_by?.length ? `Used by ${b.used_by.join(', ')}` : 'No bot in it') : <>{b.file}, {makerOnly(b) ? 'a maker bot' : marketName(b.market)}</>}</span>
            </span>
          )}
        </span>
        {helper ? <span /> : <span style={{ display: 'flex', flexDirection: 'column', gap: 8, fontSize: 12.5, color: 'var(--mid)' }}>
          <span style={{ display: 'flex', gap: 4 }}>{lit.map((y, i) => <span key={i} style={{ width: 26, height: 6, borderRadius: 3, background: y && !b.error ? 'var(--ink)' : 'var(--ln)' }} />)}</span>
          {more ? <A to={botPath(b.file, last ? 'report' : 'code')} title={more} style={{ position: 'relative', zIndex: 1, alignSelf: 'flex-start', color: 'inherit' }}>{next}</A> : next}
        </span>}
        {b.error ? (
          <span style={{ font: '500 13px/1.4 var(--mono)', color: 'var(--dn)', gridColumn: '3 / span 3', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>{troubleLine(b.error)}</span>
        ) : last ? (
          <>
            <span>{b.spark ? <Spark v={b.spark} w={260} h={58} c={tone(last.net)} /> : null}</span>
            <span style={{ textAlign: 'right' }}>
              <span style={{ display: 'block', fontSize: 36, lineHeight: 1.05, fontWeight: 650, letterSpacing: '-.036em', color: tone(last.net) }}>{money(last.net, 0)}</span>
              <span style={{ fontSize: 12.5, color: 'var(--low)' }}>{daysText(last.days)}{holdsUnseen(last) ? ', unseen days in it' : ''}{sameMarket(last.market, b.market) ? null : <>, <Named s={last.market.symbol}>{marketName(last.market)}</Named></>}</span>
            </span>
            <span style={{ textAlign: 'right', fontSize: 13, color: 'var(--mid)' }}>Drop<span style={{ display: 'block', fontSize: 17, fontWeight: 650, color: 'var(--ink)' }}>{pct(last.dd, 1, false)}</span></span>
          </>
        ) : <span style={{ gridColumn: '3 / span 3' }} />}
        {b.error ? (
          <span style={{ justifySelf: 'end', height: 30, display: 'grid', placeItems: 'center', padding: '0 14px', borderRadius: 8, background: 'var(--dn)', color: 'var(--inkon)', fontSize: 13, fontWeight: 650 }}>{slow(b) ? 'Slow' : 'Fix'}</span>
        ) : run ? (
          <A to={`paper/${encodeURIComponent(run.id)}`} style={{ position: 'relative', zIndex: 1, justifySelf: 'end', display: 'flex', alignItems: 'center', gap: 8, height: 30, padding: '0 12px', borderRadius: 8, background: 'var(--sel)', color: 'var(--ink)', fontSize: 13, fontWeight: 600, whiteSpace: 'nowrap' }}>
            <span style={{ width: 8, height: 8, borderRadius: '50%', background: run.state === 'running' ? 'var(--up)' : 'var(--low)' }} />{run.state === 'running' ? 'On paper' : 'Paper waits'}
          </A>
        ) : <span />}
        <span style={{ display: 'flex', alignItems: 'center', justifyContent: 'flex-end', color: 'var(--low)' }}>
          <button type="button" aria-label={`Rename ${b.file}`} title="Rename" onClick={() => setNaming({ file: b.file, to: b.file.replace(/\.py$/, ''), why: null })} style={iconBtn}><Icon n="text" s={15} /></button>
          <button type="button" aria-label={`Delete ${b.file}`} title="Delete" onClick={() => setGone(b)} style={iconBtn}><Icon n="trash" s={15} /></button>
          <Icon n="fwd" s={18} style={{ marginLeft: 6 }} />
        </span>
      </div>
    );
  };

  return (
    <main style={{ flex: 1, minHeight: 0, display: 'flex', flexDirection: 'column', padding: 8 }}>
      <div style={{ display: 'flex', alignItems: 'center', gap: 16, padding: '16px 12px 8px', flex: 'none' }}>
        <span style={{ fontSize: 52, lineHeight: 1, fontWeight: 650, letterSpacing: '-.036em', whiteSpace: 'nowrap' }}>{list.data ? `${all.length} ${all.length === 1 ? 'bot' : 'bots'}` : 'Bots'}</span>
        <span style={{ width: 8 }} />
        {all.length ? (
          <div role="radiogroup" aria-label="Which bots" style={{ display: 'flex', gap: 4 }}>
            {FILTERS.map((t) => <button key={t} type="button" role="radio" aria-checked={t === filter} onClick={() => setFilter(t)} style={{ display: 'flex', alignItems: 'center', justifyContent: 'center', border: 0, borderRadius: 8, background: t === filter ? 'var(--ink)' : 'transparent', color: t === filter ? 'var(--app)' : 'var(--mid)', font: '600 13px/1.2 var(--font)', padding: '0 14px', height: 34 }}>{t}</button>)}
          </div>
        ) : null}
        <Grow />
        {all.filter((b) => b.last).length > 1 ? <B2 to="compare" icon="copy" h={42} style={{ borderRadius: 10 }}>Compare</B2> : null}
        {BRING ? <B2 to="bring" icon="file" h={42} style={{ borderRadius: 10 }} title="A list of trades from backtesting.py, Freqtrade, vectorbt or a CSV, priced on the real order book">Bring trades</B2> : null}
        <B2 kind="main" to="bots/new" icon="plus" h={42} style={{ borderRadius: 10 }}>New bot</B2>
      </div>
      {fail ? <div role="alert" style={{ flex: 'none', margin: '0 0 8px', padding: '10px 14px', borderRadius: 10, background: 'var(--dn)', color: 'var(--inkon)', fontSize: 13, fontWeight: 600 }}>{fail}</div> : null}
      {list.error ? <Note title="The bots could not be read" tone="dn" action={<B2 onClick={list.reload}>Try again</B2>}>{list.error.message}</Note>
        : !list.data ? <div style={{ flex: 1 }} />
        : !rows.length && !helpers.length ? <Note title={NONE[filter]} action={filter === 'All' ? <B2 kind="main" to="bots/new" icon="plus">New bot</B2> : <B2 onClick={() => setFilter('All')}>Show all</B2>} />
        : <div className="scroll" style={{ flex: 1, minHeight: 0, display: 'flex', flexDirection: 'column', gap: 8 }}>{[...rows, ...helpers].map(row)}</div>}
      {gone ? <Confirm title={`Delete ${gone.file}?`} yes="Delete" onYes={remove} onNo={() => setGone(null)}>{gone.used_by?.length ? `${gone.used_by.join(', ')} ${gone.used_by.length === 1 ? 'imports' : 'import'} it. ` : ''}The file is removed from {HERE}{gone.helper || makerOnly(gone) ? '' : ', and with it its saved tests, its search and its true fill check'}. This can not be undone.{onPaper(gone.file) ? ' Its paper bot goes on.' : ''}</Confirm> : null}
    </main>
  );
}
