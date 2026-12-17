// The right column of the Chart: the market's order book as it is now, and its public trades as they happen.
// Every figure is the host's (`live.book`); this file only draws rows. The Record switch keeps the book on disk
// so true fill can replay a bot's trades against it later.
import { useEffect, useRef, useState } from 'react';
import { R } from '../../app';
import { VENUE } from '../../bot';
import { fix, p2 } from '../../fmt';
import { Market, rpc } from '../../rpc';
import { Panel } from '../../ui';

type Level = { price: number; size: number; total: number; part: number };
type Tick = { t: number; price: number; size: number; side: number; usd: number };
type Book = {
  state: 'connecting' | 'live' | 'quiet' | 'offline' | 'stopped'; why: string | null;
  bids: Level[]; asks: Level[]; mid: number | null; spread: number | null; trades: Tick[];
  recording: { from: number; to: number; events: number; bytes: number } | null;
};

const clock = (t: number) => { const d = new Date(t); return p2(d.getUTCHours()) + ':' + p2(d.getUTCMinutes()) + ':' + p2(d.getUTCSeconds()); };

export function Depth({ m, pd, sd }: { m: Market; pd: number; sd: number }) {
  const [book, setBook] = useState<Book | null>(null);
  const [fail, setFail] = useState<string | null>(null);
  const busy = useRef(false);
  const market = { venue: m.venue, symbol: m.symbol, tf: m.tf };
  const key = m.venue + '/' + m.symbol;

  useEffect(() => {
    let live = true;
    setBook(null); setFail(null);
    const ask = async () => {
      if (busy.current || document.hidden) return;
      busy.current = true;
      try { const b = await rpc<Book>('live.book', { market, levels: 9, trades: 40 }); if (live) { setBook(b); setFail(null); } }
      catch (e) { if (live) setFail((e as Error).message); }
      finally { busy.current = false; }
    };
    void ask();
    const id = window.setInterval(ask, 600);
    return () => { live = false; window.clearInterval(id); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);

  const rec = !!book?.recording;
  const record = async () => { try { await rpc('live.record', { market, on: !rec }); setBook((b) => (b ? { ...b, recording: rec ? null : { from: 0, to: 0, events: 0, bytes: 0 } } : b)); } catch (e) { setFail((e as Error).message); } };
  const sz = Math.min(sd, 3);
  const line = (l: Level, c: string) => (
    <div key={l.price} style={{ position: 'relative', display: 'flex', justifyContent: 'space-between', height: 20, alignItems: 'center', padding: '0 10px', fontSize: 11.5 }}>
      <span aria-hidden="true" style={{ position: 'absolute', right: 0, top: 1, bottom: 1, width: `${Math.round(l.part * 100)}%`, background: c, opacity: 0.17 }} />
      <span style={{ color: c, position: 'relative' }}>{fix(l.price, pd)}</span>
      <span style={{ position: 'relative', color: 'var(--mid)' }}>{fix(l.size, sz)}</span>
    </div>
  );
  const quiet = (text: string) => <div style={{ flex: 1, display: 'grid', placeItems: 'center', padding: 16, textAlign: 'center', color: 'var(--low)', fontSize: 12, lineHeight: 1.5 }}>{text}</div>;
  const has = book && book.asks.length && book.bids.length;
  const venue = VENUE[m.venue] || m.venue;

  return (
    <Panel title="Depth" style={R} right={fail ? null : (
      <button type="button" aria-pressed={rec} onClick={() => void record()} title={rec ? 'Stop recording this order book' : 'Record this order book, so true fill can replay it'}
        style={{ display: 'flex', alignItems: 'center', gap: 6, height: 22, padding: '0 8px', border: '1px solid var(--ln)', borderRadius: 6, background: 'transparent', color: rec ? 'var(--ink)' : 'var(--low)', fontSize: 11.5, fontWeight: 500 }}>
        <span aria-hidden="true" style={{ width: 7, height: 7, borderRadius: 4, background: rec ? 'var(--tr)' : 'var(--low)' }} />{rec ? 'Recording' : 'Record'}
      </button>)}>
      {fail ? quiet(fail)
        : !has ? quiet(book?.state === 'offline' ? `${venue} can not be reached. Trying again.` : `Connecting to ${venue}`)
        : (
          <>
            <div style={{ flex: 'none', padding: '4px 0' }}>
              {book.asks.slice().reverse().map((l) => line(l, 'var(--dn)'))}
              <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', height: 30, padding: '0 10px', borderBlock: '1px solid var(--ln)', margin: '3px 0', fontSize: 11.5 }}>
                <span style={{ fontSize: 14, fontWeight: 600 }}>{book.mid === null ? '' : fix(book.mid, pd)}</span>
                <span style={{ color: 'var(--low)' }}>{book.state === 'quiet' ? 'Quiet' : book.spread === null ? '' : `Spread ${fix(book.spread, pd)}`}</span>
              </div>
              {book.bids.map((l) => line(l, 'var(--up)'))}
            </div>
            <div style={{ flex: 'none', height: 28, display: 'flex', alignItems: 'center', padding: '0 10px', borderBlock: '1px solid var(--ln)', color: 'var(--low)', fontSize: 11.5 }}>Trades</div>
            <div style={{ flex: 1, minHeight: 0, overflow: 'hidden', padding: '3px 0' }}>
              {book.trades.map((t, k) => (
                <div key={t.t + ':' + k} style={{ display: 'grid', gridTemplateColumns: '52px minmax(0,1fr) auto', gap: 6, height: 19, alignItems: 'center', padding: '0 10px', fontSize: 11.5 }}>
                  <span style={{ color: 'var(--low)' }}>{clock(t.t)}</span>
                  <span style={{ color: t.side > 0 ? 'var(--up)' : 'var(--dn)' }}>{fix(t.price, pd)}</span>
                  <span style={{ color: 'var(--mid)', textAlign: 'right' }}>{fix(t.size, sz)}</span>
                </div>
              ))}
            </div>
          </>
        )}
    </Panel>
  );
}
