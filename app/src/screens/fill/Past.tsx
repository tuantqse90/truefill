// Past days: a sheet over the True fill screen. A venue that publishes its own record of the order book (one
// file a market a day) gives a recording of days that are over. The host lists the days and what they come to
// (`live.past`), reads the ones picked as one job (`live.fetch`) and says how far it is; this sheet asks and draws.
import { Fragment, useCallback, useEffect, useRef, useState } from 'react';
import { bytes, dday } from '../../fmt';
import { follow, Job, Market, rpc } from '../../rpc';
import { B2, Icon, Note } from '../../ui';
import { about, Meter, Opt, plural, Sheet } from '../data/kit';
import { Past as Listed, PastDone, PastProg } from './types';
import { HERE } from '../../ui/os';

const QUICK: [number, string][] = [[1, 'Newest day'], [3, '3 days'], [7, '7 days'], [14, '14 days']];
const same = (a: number[], b: number[]) => a.length === b.length && a.every((x) => b.includes(x));

export function Past({ file, market, name, venue, onClose, onGot }: { file: string; market: Market; name: string; venue: string; onClose: () => void; onGot: () => void }) {
  const [past, setPast] = useState<Listed | null>(null), [err, setErr] = useState<string | null>(null), [picked, setPicked] = useState<number[]>([]);
  const [job, setJob] = useState<Job<PastDone, PastProg> | null>(null), [said, setSaid] = useState<string | null>(null);
  const live = useRef(true), turn = useRef(0), got = useRef(onGot), shut = useRef(onClose);
  got.current = onGot; shut.current = onClose;
  useEffect(() => { live.current = true; return () => { live.current = false; }; }, []);
  const mk = `${market.venue}/${market.symbol}`;

  const ask = useCallback(async (days: number[], refresh = false) => {
    const me = ++turn.current;
    try {
      const r = await rpc<Listed>('live.past', { market, file, days, again: true, refresh });
      if (live.current && me === turn.current) { setPast(r); setErr(null); }
      return r;
    } catch (e) { if (live.current && me === turn.current) setErr((e as Error).message); return null; }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [mk, file]);

  const watch = useCallback(async (id: string) => {
    const j = await follow<PastDone, PastProg>(id, (x) => { if (live.current) setJob(x); }, 250);
    if (!live.current) return;
    setJob(null); setPicked([]);
    got.current();
    const r = j.result, bad = j.state === 'failed' ? j.error?.message : r?.failed?.message;
    await ask([]);
    if (!live.current) return;
    if (bad) setSaid(bad);
    // every day asked for is here: the sheet has nothing left to say
    else if (j.state === 'done' && r && !r.stopped) shut.current();
  }, [ask]);

  // the list, and a download this sheet started before it was closed
  const found = useRef(false);
  useEffect(() => {
    if (found.current) return;
    found.current = true;
    void ask([]).then((r) => { if (r?.job) void watch(r.job); });
  }, [ask, watch]);

  const pick = (days: number[]) => { setSaid(null); setPicked(days); void ask(days); };
  const start = async () => {
    setSaid(null);
    try { const { job: id } = await rpc<{ job: string }>('live.fetch', { market, days: picked, again: true }); void watch(id); }
    catch (e) { setSaid((e as Error).message); }
  };
  const stop = () => { if (job) void rpc('job.cancel', { id: job.id }).catch(() => {}); };

  const days = past?.days || [], open = days.filter((d) => !d.held), plan = past?.plan, p = job?.progress || null, running = !!job;
  // Kuru's days are read from the chain: their sizes are measured on a sample
  const chain = past?.source === 'chain';
  const asked = p?.list || [], at = p ? asked.indexOf(p.day) : -1;
  // with a saved test of this bot every day says how many of its trades opened then
  const counts = days.some((d) => d.trades !== null), high = counts ? 78 : 64;
  const made = (d: Listed['days'][number]) => (counts ? <span style={{ fontSize: 12.5, fontWeight: 500, whiteSpace: 'nowrap', opacity: d.trades ? 1 : 0.6 }}>{d.trades === null ? 'Not tested' : d.trades ? plural(d.trades, 'trade') : 'No trade'}</span> : null);
  const head = (
    <div style={{ display: 'flex', alignItems: 'center', gap: 12, padding: '18px 18px 6px 24px' }}>
      <span style={{ fontSize: 28, fontWeight: 650, letterSpacing: '-.035em' }}>Past days</span>
      <span style={{ fontSize: 14, color: 'var(--mid)', marginTop: 8 }}>{name} on {venue}</span>
      <span style={{ flex: 1 }} />
      <button type="button" aria-label="Close" onClick={onClose} style={{ width: 30, height: 30, borderRadius: 8, display: 'grid', placeItems: 'center', background: 'var(--rai)', color: 'var(--mid)', border: 0, flex: 'none' }}><Icon n="x" s={14} /></button>
    </div>
  );

  if (!past) {
    return (
      <Sheet w={820} top={76} label="Past days" onClose={onClose}>
        {head}
        {err ? <div style={{ height: 240, display: 'flex' }}><Note title={`${venue} did not list its days`} action={<B2 onClick={() => void ask([], true)}>Try again</B2>}>{err}</Note></div>
          : <div style={{ display: 'grid', gridTemplateColumns: 'repeat(7,minmax(0,1fr))', gridAutoRows: 64, gap: 8, padding: '18px 24px 24px' }}>{Array.from({ length: 14 }, (_, i) => <span key={i} style={{ borderRadius: 12, background: 'var(--rai)', opacity: 0.5 }} />)}</div>}
      </Sheet>
    );
  }

  return (
    <Sheet w={820} top={76} label="Past days" onClose={onClose}>
      {head}
      <div style={{ padding: '0 24px 14px', fontSize: 13.5, color: 'var(--mid)', lineHeight: 1.45, maxWidth: 640 }}>
        {chain ? `${venue}'s order book is on the chain: a day is read from it once the day is over, every change of every block. Sizes are measured on a sample of each day.` : `${venue} publishes its own record of the order book, a day at a time, two to three days after the day.`} A day from there is priced like one recorded here.
      </div>
      <div role="group" aria-label="How many days" style={{ display: 'flex', gap: 8, padding: '0 24px 10px', opacity: running ? 0.5 : 1, pointerEvents: running ? 'none' : undefined }}>
        {QUICK.filter(([n]) => n <= open.length).map(([n, t]) => { const set = open.slice(0, n).map((d) => d.t); return <Opt key={n} on={!running && same(picked, set)} onClick={() => { if (!running) pick(set); }} style={{ height: 36, flex: 1 }}>{t}</Opt>; })}
        {open.length > 1 ? <Opt on={!running && same(picked, open.map((d) => d.t))} onClick={() => { if (!running) pick(open.map((d) => d.t)); }} style={{ height: 36, flex: 1 }}>All {open.length}</Opt> : null}
      </div>
      <div role="group" aria-label="Days" style={{ display: 'grid', gridTemplateColumns: 'repeat(7,minmax(0,1fr))', gridAutoRows: high, gap: 8, padding: '0 24px 18px', maxHeight: high * 4 + 24, overflow: 'auto' }}>
        {days.map((d) => {
          const tile = { height: high, flexDirection: 'column', alignItems: 'flex-start', justifyContent: 'space-between', padding: '10px 12px', borderRadius: 12 } as const;
          const i = asked.indexOf(d.t), now = running && p?.day === d.t, waits = running && i > at && at >= 0;
          if (running && !waits && !now && (d.held || i >= 0)) {
            return (
              <div key={d.t} title={`On ${HERE}`} style={{ ...tile, display: 'flex', boxSizing: 'border-box', border: '1px solid var(--ln)', padding: '9px 11px' }}>
                <span style={{ fontSize: 15, fontWeight: 650 }}>{dday(d.t)}</span>{made(d)}
                <span style={{ display: 'flex', alignItems: 'center', gap: 5, fontSize: 12.5, fontWeight: 500, color: 'var(--mid)', whiteSpace: 'nowrap' }}><Icon n="check" s={13} w={2} c="var(--up)" />{bytes(d.keeps)}</span>
              </div>
            );
          }
          if (now) {
            return (
              <div key={d.t} style={{ ...tile, display: 'flex', boxSizing: 'border-box', background: 'var(--rai)' }}>
                <span style={{ fontSize: 15, fontWeight: 650 }}>{dday(d.t)}</span>{made(d)}
                <Meter share={p!.day_share} w="100%" />
              </div>
            );
          }
          return (
            // a day that is here can be loaded once more: one from before 0.1.8 does not know which trades were with hidden orders
            <Opt key={d.t} on={!running && picked.includes(d.t)} onc="yel" off={d.held ? 'none' : 'rai'} title={d.held ? `On ${HERE}. Pick it to load it again` : undefined} onClick={() => { if (!running) pick(picked.includes(d.t) ? picked.filter((x) => x !== d.t) : [...picked, d.t]); }} style={{ ...tile, ...(d.held && !picked.includes(d.t) ? { border: '1px solid var(--ln)', padding: '9px 11px' } : null), opacity: running && !waits ? 0.5 : 1 }}>
              <span style={{ fontSize: 15, fontWeight: 650 }}>{dday(d.t)}</span>{made(d)}
              {d.held && !waits && !picked.includes(d.t) ? <span style={{ display: 'flex', alignItems: 'center', gap: 5, fontSize: 12.5, fontWeight: 500, color: 'var(--mid)', whiteSpace: 'nowrap' }}><Icon n="check" s={13} w={2} c="var(--up)" />{bytes(d.keeps)}</span>
              : <span style={{ fontSize: 12.5, fontWeight: 500, opacity: 0.75 }}>{waits ? 'Waiting' : chain && !d.bytes ? 'Counting' : `${chain ? '~' : ''}${bytes(d.bytes)}`}</span>}
            </Opt>
          );
        })}
      </div>
      {said ? <div role="alert" style={{ display: 'flex', gap: 10, padding: '0 24px 16px', fontSize: 13.5, lineHeight: 1.45 }}><Icon n="warn" s={16} c="var(--dn)" w={1.8} style={{ marginTop: 2 }} /><span>{said}</span></div> : null}
      <div style={{ display: 'flex', alignItems: 'center', gap: 14, padding: '14px 20px 16px 24px', borderTop: '1px solid var(--ln)' }}>
        {running ? <Fragment key="running">
          <span style={{ fontSize: 48, lineHeight: 1, fontWeight: 650, letterSpacing: '-.036em', whiteSpace: 'nowrap', minWidth: 116 }}>{Math.round((p?.share || 0) * 100)}%</span>
          <span style={{ fontSize: 14, color: 'var(--mid)', lineHeight: 1.4 }}>
            <span style={{ display: 'block' }}>{p ? `Day ${p.n + 1} of ${p.days}, ${dday(p.day)}` : 'Starting'}</span>
            <span style={{ display: 'block' }}>{p && p.left_s !== null ? `${about(p.left_s)} left` : chain ? `Reading ${venue}'s book from the chain` : `Reading ${venue}'s files`}</span>
          </span>
          <span style={{ flex: 1 }} />
          <B2 h={50} style={{ fontSize: 17, borderRadius: 11, padding: '0 28px' }} onClick={stop}>Stop</B2>
        </Fragment> : <Fragment key="idle">
          <span style={{ fontSize: 48, lineHeight: 1, fontWeight: 650, letterSpacing: '-.036em', whiteSpace: 'nowrap', color: plan?.days ? 'var(--ink)' : 'var(--low)' }}>{chain && plan?.days ? '~' : ''}{bytes(plan?.bytes || 0)}</span>
          <span style={{ fontSize: 14, color: 'var(--mid)', lineHeight: 1.4 }}>
            {plan?.days ? <>
              <span style={{ display: 'block' }}>{plural(plan.days, 'day')} to download, {about(plan.seconds)}</span>
              <span style={{ display: 'block' }}>{days.some((d) => d.held && picked.includes(d.t)) ? 'Your own recordings stay as they are' : `${bytes(plan.keeps)} on ${HERE} after`}</span>
              {plan.trades === null ? null : <span style={{ display: 'block', color: 'var(--ink)' }}>{plan.trades ? `${plural(plan.trades, 'more trade')} of the last test can be checked` : 'No more trade of the last test can be checked'}</span>}
            </> : !days.length ? `${venue} lists no day for ${name}` : !open.length ? `Every day listed is on ${HERE}. Pick one to load it again` : past.held?.days ? `${plural(past.held.days, 'day')} on ${HERE}, ${bytes(past.held.bytes)}. Pick more days, or one of these to load it again` : 'Pick the days'}
          </span>
          <span style={{ flex: 1 }} />
          <B2 kind="main" icon="down2" h={50} disabled={!plan?.days} style={{ fontSize: 17, borderRadius: 11, padding: '0 28px' }} onClick={() => void start()}>Download</B2>
        </Fragment>}
      </div>
    </Sheet>
  );
}
