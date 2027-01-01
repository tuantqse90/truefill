// Fix a gap: a sheet over the Data screen with the gaps of one market on its time line. "Fill it" asks the venue for
// every missing stretch again (`market.fix`, a job); a stretch the venue has no candles for stays and is said to be so.
import { useEffect, useRef } from 'react';
import { dfull, dtime, pct, span, tfName } from '../../fmt';
import { go, Params } from '../../router';
import { Market, useRpc } from '../../rpc';
import { B2, Coin, Icon, Note } from '../../ui';
import { DataBody } from './Data';
import { about, Close, Gaps, Meter, num, Sheet, trouble, useDownload } from './kit';
import { HERE } from '../../ui/os';

const year = (t: number) => new Date(t).getUTCFullYear();
/** "15 Jun 16:00", or "15 Jun 2025 16:00" where the year has to be said. */
const when = (t: number, y: boolean) => (y ? `${dfull(t)} ${dtime(t).slice(-5)}` : dtime(t));

export default function Gap({ params }: { params: Params; query: URLSearchParams }) {
  const market: Market = { venue: params.venue, symbol: params.symbol, tf: params.tf };
  const g = useRpc<Gaps>('market.gaps', { market }, [market.venue, market.symbol, market.tf]);
  const dl = useDownload(() => g.reload());
  const close = () => go('data');
  // a fill that was started before this sheet was closed is still running: follow it again
  const seen = useRef<string | null>(null);
  useEffect(() => {
    const id = g.data?.job?.id;
    if (id && !dl.job && seen.current !== id) { seen.current = id; void dl.watch(id); }
  }, [g.data, dl]);

  const d = g.data, job = dl.job, running = job?.state === 'running';
  const head = (title: string) => (
    <div style={{ display: 'flex', alignItems: 'center', gap: 12, padding: '20px 20px 0 28px', fontSize: 17, fontWeight: 600 }}><Coin s={market.symbol} z={24} />{title}<span style={{ flex: 1 }} /><Close /></div>
  );
  let body;
  if (!d) {
    body = g.error ? <>{head(`${market.symbol} ${tfName(market.tf)}`)}<div style={{ display: 'flex', minHeight: 260 }}><Note title={g.error.code === 'not_found' ? `This market is not on ${HERE}` : 'The gaps could not be read'} action={<B2 kind="main" icon="plus" to="data/add">Add data</B2>}>{g.error.message}</Note></div></> : <>{head(`${market.symbol} ${tfName(market.tf)}`)}<div style={{ height: 420 }} /></>;
  } else {
    const x = (t: number) => ((t - d.first) / (d.end - d.first)) * 100;
    const it = job?.progress?.items?.[0], failed = job && job.state === 'failed' ? job.error : !job && d.error ? d.error : null;
    const title = `${d.name} ${tfName(market.tf)}, ${d.venue_name}`;
    // the year is written out when the market's bars reach over more than one
    const years = year(d.first) !== year(d.end);
    body = d.count === 0 && !running ? (
      <>
        {head(title)}
        <div style={{ padding: '10px 28px 22px', display: 'flex', alignItems: 'flex-end', gap: 18 }}>
          <span style={{ fontSize: 120, lineHeight: 0.95, fontWeight: 650, letterSpacing: '-.05em', whiteSpace: 'nowrap' }}>No gaps</span>
        </div>
        <div style={{ padding: '0 28px 22px' }}>
          <div style={{ height: 52, borderRadius: 10, background: 'var(--up)' }} />
          <div style={{ display: 'flex', justifyContent: 'space-between', fontSize: 13, color: 'var(--low)', marginTop: 8 }}><span>{dfull(d.first)}</span><span>{dfull(d.last)}</span></div>
        </div>
        <div style={{ display: 'flex', alignItems: 'center', gap: 14, padding: '16px 28px 20px', borderTop: '1px solid var(--ln)' }}>
          <span style={{ fontSize: 15, color: 'var(--mid)' }}>{num(d.bars)} bars, every one from {dfull(d.first)} to {dfull(d.last)}{job?.state === 'done' && job.result ? `. ${num(job.result.bars_new)} arrived just now` : ''}</span>
          <span style={{ flex: 1 }} />
          <B2 kind="ink" to="data" h={50} style={{ fontSize: 17, borderRadius: 11, padding: '0 40px' }}>Done</B2>
        </div>
      </>
    ) : (
      <>
        {head(title)}
        <div style={{ padding: '10px 28px 22px', display: 'flex', alignItems: 'flex-end', gap: 18 }}>
          <span style={{ fontSize: 120, lineHeight: 0.95, fontWeight: 650, letterSpacing: '-.05em', whiteSpace: 'nowrap' }}>{num(d.missing)}</span>
          <span style={{ fontSize: 17, color: 'var(--mid)', paddingBottom: 12 }}>{d.missing === 1 ? 'bar' : 'bars'} missing in {span(d.end - d.first)}, {pct(d.share, d.share > 0.999 ? 3 : 1, false)} on {HERE}</span>
        </div>
        <div style={{ padding: '0 28px 22px' }}>
          <div role="img" aria-label={`${d.count} gaps on the time line`} style={{ position: 'relative', height: 52, borderRadius: 10, background: 'var(--up)', overflow: 'hidden' }}>
            {d.gaps.map((q) => <span key={q.from} style={{ position: 'absolute', top: 0, bottom: 0, left: `${x(q.from)}%`, width: `max(${x(q.end) - x(q.from)}%, 2px)`, background: q.empty ? 'var(--well)' : 'var(--dn)' }} />)}
          </div>
          <div style={{ display: 'flex', justifyContent: 'space-between', fontSize: 13, color: 'var(--low)', marginTop: 8 }}><span>{dfull(d.first)}</span><span>{dfull(d.last)}</span></div>
        </div>
        <div className="scroll" style={{ padding: '0 28px', maxHeight: 226, flex: 'none' }}>
          {d.gaps.map((q) => (
            <div key={q.from} style={{ display: 'grid', gridTemplateColumns: `${years ? 172 : 132}px ${years ? 170 : 132}px 138px minmax(0,1fr)`, alignItems: 'center', height: 56, borderTop: '1px solid var(--grid)', fontSize: 16, whiteSpace: 'nowrap' }}>
              <span style={{ fontWeight: 600 }}>{when(q.from, years)}</span>
              <span style={{ color: 'var(--mid)' }}>to {when(q.to, years && year(q.to) !== year(q.from))}</span>
              <span style={{ fontSize: 24, fontWeight: 650, letterSpacing: '-.03em', color: q.empty ? 'var(--low)' : 'var(--dn)' }}>{num(q.bars)} {q.bars === 1 ? 'bar' : 'bars'}</span>
              <span style={{ color: 'var(--mid)', fontSize: 14, overflow: 'hidden', textOverflow: 'ellipsis' }}>{q.empty ? 'The venue has no candles here' : ''}</span>
            </div>
          ))}
          {d.count > d.gaps.length ? <div style={{ height: 44, display: 'flex', alignItems: 'center', borderTop: '1px solid var(--grid)', color: 'var(--mid)', fontSize: 14 }}>and {num(d.count - d.gaps.length)} more</div> : null}
        </div>
        {failed ? <div role="alert" style={{ display: 'flex', gap: 10, padding: '16px 28px 0', fontSize: 14, lineHeight: 1.45 }}><Icon n="warn" s={17} c="var(--dn)" w={1.8} style={{ marginTop: 2 }} /><span><b style={{ fontWeight: 650 }}>{trouble(d.venue_name, failed)}.</b> <span style={{ color: 'var(--mid)' }}>{failed.message} What is on {HERE} stays.</span></span></div> : null}
        {dl.error ? <div role="alert" style={{ padding: '16px 28px 0', fontSize: 14, color: 'var(--dn)' }}>{dl.error.message}</div> : null}
        <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'flex-end', gap: 14, padding: '16px 28px 20px', marginTop: 20, borderTop: '1px solid var(--ln)' }}>
          {running ? <>
            <Meter share={job!.progress?.share || 0} w={220} />
            <span style={{ fontSize: 15, color: 'var(--mid)', whiteSpace: 'nowrap' }}>{job!.progress?.phase === 'waiting' ? `Waiting for another download on ${d.venue_name}` : it && it.total ? (it.phase === 'funding' ? `Funding, ${num(it.done)} of ${num(it.total)}` : `${num(it.done)} of ${num(it.total)} bars asked for`) : 'Starting'}{job!.progress && job!.progress.left_s !== null && job!.progress.phase !== 'waiting' ? `, ${about(job!.progress.left_s)} left` : ''}</span>
            <span style={{ flex: 1 }} />
            <B2 icon="stop" h={50} style={{ fontSize: 17, borderRadius: 11, padding: '0 28px' }} onClick={dl.stop}>Stop</B2>
          </> : <>
            <span style={{ fontSize: 15, color: 'var(--mid)' }}>{market.venue === 'file' ? 'The file has no candles there.' : d.banned_until ? `${trouble(d.venue_name, { code: 'banned', detail: { until_ms: d.banned_until } })}. Nothing is asked of it until then.` : d.open === 0 ? `${d.venue_name} was asked and has no candles for ${d.count === 1 ? 'this stretch' : 'these stretches'}` : job?.state === 'cancelled' ? 'Stopped. What arrived is kept.' : ''}</span>
            <span style={{ flex: 1 }} />
            {market.venue === 'file' ? null : d.open === 0 ? <B2 h={50} disabled={!!d.banned_until} style={{ fontSize: 16, borderRadius: 11 }} onClick={() => void dl.start('market.fix', { market })}>Ask again</B2>
              : <B2 kind="main" h={50} disabled={!!d.banned_until} style={{ fontSize: 17, borderRadius: 11, padding: '0 40px' }} onClick={() => void dl.start('market.fix', { market })}>Fill it</B2>}
          </>}
        </div>
      </>
    );
  }
  return (
    <>
      <DataBody />
      <Sheet w={760} top={70} label={market.venue === 'file' ? 'Gaps' : 'Fix a gap'} onClose={close}>{body}</Sheet>
    </>
  );
}
