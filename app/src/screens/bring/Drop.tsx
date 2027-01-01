// Bring trades: drop the file another tester wrote. Its trades are read as data (`bring.read`), never run; the lists
// brought before stay below until they are removed.
import { useRef, useState } from 'react';
import { dday, money, tone } from '../../fmt';
import { A, go, Screen } from '../../router';
import { rpc, RpcError, useRpc } from '../../rpc';
import { B2, Card, Coin, Confirm, Icon, tidy } from '../../ui';
import { Brought, Kept, MOST_BYTES, trades } from './api';
import { HERE } from '../../ui/os';

const HOW: [string, string][] = [
  ['backtesting.py', "stats._trades.to_csv('trades.csv')"],
  ['Freqtrade', 'The .json inside the zip in user_data/backtest_results'],
  ['vectorbt', "pf.trades.records_readable.to_csv('trades.csv')"],
  ['TradingView', 'Strategy Tester, Download data, List of trades as a CSV'],
  ['Any CSV', 'entry_time, entry_price, exit_time, exit_price, size, side. Size in coins'],
];

export const Drop: Screen = () => {
  const list = useRpc<{ lists: Kept[] }>('bring.list');
  const [over, setOver] = useState(false), [busy, setBusy] = useState(false), [err, setErr] = useState<string | null>(null), [gone, setGone] = useState<Kept | null>(null);
  const pick = useRef<HTMLInputElement>(null);
  const bring = async (f: File | undefined) => {
    if (!f || busy) return;
    if (f.size > MOST_BYTES) { setErr('That file is larger than 64 MB. Bring a shorter test.'); return; }
    setErr(null); setBusy(true);
    try { const r = await rpc<Brought>('bring.read', { name: f.name, text: await f.text() }); go(`bring/${r.id}`); } catch (e) { setErr((e as RpcError).message || 'The file could not be read.'); setBusy(false); }
  };
  const remove = async () => { if (!gone) return; try { await rpc('bring.remove', { id: gone.id }); } catch (e) { setErr((e as RpcError).message); } setGone(null); list.reload(); };
  const kept = list.data?.lists ?? [];
  return (
    <main className="scroll" style={{ flex: 1, padding: '24px max(24px, calc(50vw - 660px))', display: 'flex', flexDirection: 'column', gap: 14 }}>
      <h1 style={{ margin: 0, fontSize: 44, lineHeight: 1.1, fontWeight: 650, letterSpacing: '-.036em' }}>Your trades, on the real book</h1>
      <div style={{ display: 'grid', gridTemplateColumns: 'minmax(0,1.1fr) minmax(0,1fr)', gap: 8, flex: 'none' }}>
        <button type="button" onClick={() => pick.current?.click()} disabled={busy}
          onDragOver={(e) => { e.preventDefault(); setOver(true); }} onDragLeave={() => setOver(false)} onDrop={(e) => { e.preventDefault(); setOver(false); void bring(e.dataTransfer.files[0]); }}
          style={{ minHeight: 312, border: 0, borderRadius: 12, background: over ? 'var(--yel)' : 'var(--pan)', color: over ? '#060708' : 'var(--ink)', display: 'flex', flexDirection: 'column', alignItems: 'flex-start', justifyContent: 'space-between', padding: '22px 24px', textAlign: 'left' }}>
          <Icon n="file" s={44} w={1.2} />
          <span>
            <span style={{ display: 'block', fontSize: 30, fontWeight: 650, letterSpacing: '-.03em' }}>{busy ? 'Reading it' : 'Drop the list of trades here'}</span>
            <span style={{ display: 'block', marginTop: 6, fontSize: 14, color: over ? 'inherit' : 'var(--mid)' }}>Or click to pick the file. It stays on {HERE}.</span>
          </span>
        </button>
        <input ref={pick} type="file" accept=".csv,.txt,.tsv,.json,text/csv,text/plain,application/json" aria-label="A list of trades" style={{ display: 'none' }} onChange={(e) => { const f = e.target.files?.[0]; e.target.value = ''; void bring(f); }} />
        <Card style={{ borderRadius: 12, padding: '10px 24px' }}>
          {HOW.map(([who, how], i) => (
            <div key={who} style={{ flex: 1, display: 'flex', flexDirection: 'column', justifyContent: 'center', gap: 5, padding: '10px 0', borderTop: i ? '1px solid var(--ln)' : undefined }}>
              <span style={{ fontSize: 16, fontWeight: 650 }}>{who}</span>
              <span className="sel" style={{ font: i === 1 ? undefined : '12.5px/1.4 var(--mono)', fontSize: 12.5, color: 'var(--mid)', overflowWrap: 'anywhere' }}>{how}</span>
            </div>
          ))}
        </Card>
      </div>
      {err ? <div role="alert" style={{ flex: 'none', padding: '12px 16px', borderRadius: 10, background: 'var(--dn)', color: 'var(--inkon)', fontSize: 14, fontWeight: 600, overflowWrap: 'anywhere' }}>{err}</div> : null}
      {list.error ? <div role="alert" style={{ color: 'var(--dn)' }}>{list.error.message}</div> : null}
      {kept.map((k) => (
        <div key={k.id} style={{ position: 'relative', flex: 'none', display: 'grid', gridTemplateColumns: 'minmax(0,1.4fr) minmax(0,1fr) minmax(0,.8fr) 230px 32px', gap: 18, alignItems: 'center', minHeight: 62, padding: '0 12px 0 24px', borderRadius: 12, background: 'var(--pan)', fontSize: 14 }}>
          <A to={`bring/${k.id}`} label={`Open ${k.name}`} style={{ position: 'absolute', inset: 0, borderRadius: 12 }} />
          <span style={{ fontSize: 17, fontWeight: 650, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{k.name || 'A list of trades'}</span>
          <span style={{ color: 'var(--mid)' }}>{k.from ? `${k.from}, ` : ''}{dday(k.at)}</span>
          <span style={{ display: 'flex', alignItems: 'center', gap: 8, color: 'var(--mid)' }}>{k.okx ? <><Coin s={k.okx} z={18} />{tidy(k.okx)}</> : 'No market yet'}</span>
          <span style={{ textAlign: 'right', whiteSpace: 'nowrap' }}>{k.priced ? <><b style={{ fontSize: 17, fontWeight: 650, color: tone(k.net) }}>{money(k.net, 0)}</b><span style={{ color: 'var(--mid)' }}> on {trades(k.priced)}</span></> : <span style={{ color: 'var(--mid)' }}>{trades(k.trades)}, no price yet</span>}</span>
          <button type="button" aria-label={`Remove ${k.name}`} title="Remove" onClick={() => setGone(k)} style={{ position: 'relative', width: 30, height: 30, border: 0, borderRadius: 8, background: 'transparent', color: 'var(--low)', display: 'grid', placeItems: 'center' }}><Icon n="trash" s={15} /></button>
        </div>
      ))}
      <div style={{ flex: 'none' }}><B2 to="bots" kind="ghost" style={{ paddingLeft: 0 }}>Back to bots</B2></div>
      {gone ? <Confirm title={`Remove ${gone.name || 'this list'}?`} yes="Remove" onYes={remove} onNo={() => setGone(null)}>Its trades and what was checked of them leave {HERE}. Your own file stays where it is.</Confirm> : null}
    </main>
  );
};
export default Drop;
