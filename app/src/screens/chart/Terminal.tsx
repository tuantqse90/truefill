// The strip under the chart: the trades of the bot picked in the Navigator, and the journal of what happened.
import { useState } from 'react';
import { R } from '../../app';
import { botPath } from '../../bot';
import { Trade } from '../../chart/trades';
import { ago, dtime, money, price } from '../../fmt';
import { A } from '../../router';
import { useRpc } from '../../rpc';
import { Coin, Note, Panel, Sp, Table } from '../../ui';

export type BotRun = { loading: boolean; file: string | null; name: string | null; trades: Trade[]; error: { type: string; message: string; line: number | null } | null; net: number | null; /** days at the end of the test which it keeps unseen: they are in `net` */ unseen?: number; note?: string | null };
type Notes = { list: { id: string; t: number; title: string; text?: string | null; link?: string | null }[]; unread: number };

const two = (x: number) => x.toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 });

export function Terminal({ run, symbol, onPick, narrow }: { run: BotRun; symbol: string; onPick: (t: Trade) => void; narrow?: boolean }) {
  const [tab, setTab] = useState('Trades');
  const notes = useRpc<Notes>(tab === 'Journal' ? 'notify.list' : null, {}, [tab]);
  const trades = run.trades.slice().reverse();
  const right = run.file ? <><span style={{ color: 'var(--low)' }}>{run.name}{run.net !== null ? <Sp c={run.net >= 0 ? 'var(--up)' : 'var(--dn)'} w={600} style={{ marginLeft: 8 }}>{money(run.net, 0)}</Sp> : null}{run.net !== null && run.unseen ? ' with the unseen days' : ''}</span><A to={botPath(run.file, run.error ? 'code' : 'report')} style={{ display: 'inline-flex', alignItems: 'center', height: 26, padding: '0 10px', borderRadius: 6, color: 'var(--mid)', fontWeight: 550, fontSize: 12.5 }}>{run.error ? 'Open the code' : 'Open report'}</A></> : null;
  return (
    <Panel tabs={['Trades', 'Journal']} tab={tab} onTab={setTab} right={right} style={{ ...R, gridColumn: narrow ? '2' : '2 / -1', gridRow: 2 }}>
      <div className="scroll" style={{ flex: 1 }}>
        {tab === 'Trades' ? (
          !run.file ? <Note title="Pick a bot in the Navigator">Its trades on this market show here and on the chart.</Note>
          : run.error ? <Note title={`${run.name || run.file} stopped with an error`} tone="dn">{run.error.message}{run.error.line ? `, line ${run.error.line}` : ''}</Note>
          : run.loading && !trades.length ? null
          : !trades.length ? <Note title="No trades on this market">{run.note || 'The bot ran over these bars and never traded.'}</Note>
          : <Table head={['Opened', 'Market', 'Side', 'Size', 'Entry', 'Exit', 'Closed', 'Exit reason', 'Fee', 'Funding', 'Profit']} widths={[12, 8, 6, 8, 9, 9, 12, 10, 7, 8, 11]} onRow={(i) => onPick(trades[i])}
              rows={trades.slice(0, 300).map((t) => [dtime(t.t_in), <span style={{ display: 'inline-flex', alignItems: 'center', gap: 6 }}><Coin s={symbol} z={14} />{symbol}</span>, <Sp c={t.side > 0 ? 'var(--up)' : 'var(--dn)'}>{t.side > 0 ? 'Long' : 'Short'}</Sp>, two(t.q), price(t.inp), price(t.out), dtime(t.t_out), t.why,
                two(-t.fee), (t.fund > 0 ? '-' : t.fund < 0 ? '+' : '') + two(Math.abs(t.fund)), <Sp c={t.net >= 0 ? 'var(--up)' : 'var(--dn)'} w={600}>{money(t.net)}</Sp>])} />
        ) : notes.data && !notes.data.list.length ? <Note title="Nothing has happened yet">Paper trades, alerts and true fill results are written here.</Note>
          : <Table head={['When', 'What', '']} widths={[14, 56, 30]} rows={(notes.data?.list || []).map((n) => [ago(n.t), <span style={{ fontWeight: 600 }}>{n.title}</span>, <span style={{ color: 'var(--mid)' }}>{n.text || ''}</span>])} />}
      </div>
    </Panel>
  );
}
