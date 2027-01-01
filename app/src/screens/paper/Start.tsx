// Start on paper: how much pretend money, on which market, with which settings, and when to give up. Start saves a
// copy of the bot's code and the paper bot begins with the next bar. Nothing is ever sent to a venue.
import { CSSProperties, ReactNode, useEffect, useState } from 'react';
import { BotBar, botPath, useBot } from '../../bot';
import { dtime, fix, money, tfName } from '../../fmt';
import { A, go } from '../../router';
import { Market, rpc, useRpc } from '../../rpc';
import { B2, baseOf, Coin, Icon, Note, Pills } from '../../ui';
import { TRAY } from '../../ui/os';

type Param = { name: string; value: number | string | boolean | null; percent: boolean; whole: boolean };
type Plan = {
  file: string; name: string | null; market: Market; venue_name: string; cash: number; fee: number; lev: number; funding: boolean; params: Param[]; from_test: boolean;
  test: { id: string; t: number; net: number; n: number; days: number; per_day: number | null } | null;
  now: number; step: number; first_bar: number; first_close: number;
  problem: { code: 'code' | 'market' | 'data' | 'arriving' | 'maker'; message: string } | null; running: string[];
};

const MONEY = [1000, 10000, 50000];
const show = (p: Param) => `${p.name} ${typeof p.value === 'number' ? (p.percent ? +(p.value * 100).toFixed(2) + '%' : String(+p.value.toFixed(6))) : String(p.value)}`;

export default function Start({ params }: { params: Record<string, string> }) {
  const file = params.file;
  const { meta, error: gone, setMarket } = useBot(file);
  const m = meta?.market;
  const plan = useRpc<Plan>(m ? 'paper.plan' : null, { file, market: m }, [file, m?.venue, m?.symbol, m?.tf]);
  const [cap, setCap] = useState<number | null>(null), [cut, setCut] = useState(10), [busy, setBusy] = useState(false), [fail, setFail] = useState<string | null>(null);
  const p = plan.data;
  useEffect(() => { if (p && cap === null) setCap(p.cash); }, [p, cap]);
  // its market is downloading: say how far it is, and let it start when the last bar is here
  const arriving = p?.problem?.code === 'arriving', ask = plan.reload;
  useEffect(() => { if (!arriving) return; const t = window.setInterval(ask, 2000); return () => window.clearInterval(t); }, [arriving, ask]);
  const back = () => { if (history.length > 1) history.back(); else go(botPath(file, 'code')); };

  if (gone) return <Note title="That bot is not here" tone="dn" action={<B2 to="bots" icon="back">All bots</B2>}>{gone}</Note>;
  const bar = <BotBar file={file} on={null} meta={meta} onMarket={(x) => void setMarket(x)} next={null} />;
  if (!p) return <>{bar}{plan.error ? <Note title="It can not be started yet" tone="dn" action={<B2 onClick={plan.reload}>Try again</B2>}>{plan.error.message}</Note> : null}</>;

  const money_ = cap ?? p.cash, list = MONEY.includes(p.cash) ? MONEY : [...MONEY, p.cash].sort((a, b) => a - b);
  const name = p.name || file.replace(/\.py$/, '');
  const start = async () => {
    setBusy(true); setFail(null);
    try {
      const r = await rpc<{ id: string }>('paper.start', { file, market: p.market, cap: money_, limit: cut / 100, params: Object.fromEntries(p.params.map((x) => [x.name, x.value])) });
      go('paper/' + r.id);
    } catch (e: any) { setFail(e.message || String(e)); setBusy(false); }
  };
  const row = (l: string, r: ReactNode) => <div style={{ display: 'flex', alignItems: 'center', gap: 16, minHeight: 52, padding: '0 24px', borderTop: '1px solid var(--ln)', fontSize: 15, whiteSpace: 'nowrap' }}><span>{l}</span><span style={{ flex: 1 }} />{r}</div>;
  const strong: CSSProperties = { fontWeight: 600, display: 'flex', alignItems: 'center', gap: 8, minWidth: 0 };
  const note = p.problem
    ? { text: p.problem.message, to: p.problem.code === 'data' ? 'data/add' : p.problem.code === 'arriving' ? 'data' : p.problem.code === 'code' ? botPath(file, 'code') : p.problem.code === 'maker' ? `quote?bot=${encodeURIComponent(file)}` : null, say: p.problem.code === 'data' ? 'Add data' : p.problem.code === 'arriving' ? 'See it' : p.problem.code === 'maker' ? 'Market making' : 'Open the code' }
    : fail ? { text: fail, to: null, say: '' } : null;

  return (
    <>
      {bar}
      <div className="scroll" style={{ flex: 1, display: 'flex', justifyContent: 'center', alignItems: 'flex-start', padding: '28px 8px 16px' }}>
        <section aria-label="Run on paper" style={{ width: 600, maxWidth: '100%', flex: 'none', background: 'var(--pan)', border: '1px solid var(--ln)', borderRadius: 16, overflow: 'hidden', boxSizing: 'border-box' }}>
          <div style={{ display: 'flex', alignItems: 'center', gap: 12, padding: '20px 20px 4px 24px' }}>
            <span style={{ fontSize: 28, fontWeight: 650, letterSpacing: '-.035em', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>Run {name} on paper</span>
            <span style={{ flex: 1 }} />
            <button type="button" aria-label="Close" onClick={back} style={{ width: 30, height: 30, borderRadius: 8, display: 'grid', placeItems: 'center', background: 'var(--rai)', color: 'var(--mid)', flex: 'none', border: 0, padding: 0 }}><Icon n="x" s={14} /></button>
          </div>
          <div style={{ padding: '8px 24px 18px', fontSize: 96, lineHeight: 1, fontWeight: 650, letterSpacing: '-.055em', whiteSpace: 'nowrap' }}>${fix(money_, 0)}</div>
          {row('Paper money', <Pills list={list.map((v) => [String(v), '$' + fix(v, 0)] as [string, string])} value={String(money_)} onChange={(v) => setCap(+v)} h={40} label="Paper money" />)}
          {row('Market', <span style={strong}><Coin s={p.market.symbol} z={20} />{baseOf(p.market.symbol)} {tfName(p.market.tf)}, {p.venue_name}</span>)}
          {row('Runs with', <span style={{ ...strong, gap: 10 }} title={p.from_test ? 'The settings of its last test on this market' : 'The settings written in its code'}><span style={{ overflow: 'hidden', textOverflow: 'ellipsis' }}>{p.params.length ? p.params.map(show).join(', ') : 'No settings'}</span><span style={{ fontWeight: 500, color: 'var(--low)', fontSize: 13 }}>{p.from_test ? 'as last tested' : 'as in the code'}</span></span>)}
          {p.lev !== 1 || !p.funding ? row('As in its test', <span style={strong}>{[p.lev !== 1 ? `Leverage ${+p.lev.toFixed(2)}x` : '', p.funding ? '' : 'no funding charged'].filter(Boolean).join(', ')}</span>) : null}
          {row('Fill orders at', <span style={strong}>Candle price<span style={{ fontWeight: 500, color: 'var(--low)', fontSize: 13 }}>the open of the next bar, as in a test</span></span>)}
          {row('Taker fee', <span style={strong} title="A test can have another fee. Then the two are not compared.">{+(p.fee * 100).toFixed(4)}%<span style={{ fontWeight: 500, color: 'var(--low)', fontSize: 13 }}>from Settings</span></span>)}
          {row('First bar', <span style={strong} title="As of when this screen opened. If you wait, it is the next bar after you press Start.">{dtime(p.first_bar)} UTC<span style={{ fontWeight: 500, color: 'var(--low)', fontSize: 13 }}>first fills when it closes</span></span>)}
          {row('Stop the bot after losing', (
            <span title="Looked at when a bar closes, so the loss can be larger. After Start again it counts from what was left." style={{ display: 'flex', alignItems: 'center', gap: 12 }}>
              <input aria-label="Loss limit" type="range" min={2} max={50} step={1} value={cut} onChange={(e) => setCut(+e.target.value)} style={{ width: 150 }} />
              <span style={{ fontWeight: 650, width: 36, textAlign: 'right' }}>{cut}%</span>
              <span style={{ color: 'var(--mid)', width: 64, textAlign: 'right' }}>{money(money_ * cut / 100, 0, false)}</span>
            </span>
          ))}
          {row('When the window is closed', <span style={strong}>Keeps running in the {TRAY}</span>)}
          {p.running.length && !note ? (
            <div style={{ display: 'flex', alignItems: 'center', gap: 10, padding: '12px 24px', borderTop: '1px solid var(--ln)', fontSize: 13.5, color: 'var(--mid)' }}>
              {name} already runs on paper on this market.<A to={'paper/' + p.running[0]} style={{ color: 'var(--up)', fontWeight: 600 }}>Open it</A>
            </div>
          ) : null}
          {note ? (
            <div role="alert" style={{ display: 'flex', alignItems: 'center', gap: 10, padding: '12px 24px', borderTop: '1px solid var(--ln)', fontSize: 13.5, fontWeight: 550, color: 'var(--dn)' }}>
              <Icon n="warn" s={16} w={1.8} /><span className="sel" style={{ flex: 1, minWidth: 0 }}>{note.text}</span>{note.to ? <A to={note.to} style={{ color: 'var(--ink)', fontWeight: 600, whiteSpace: 'nowrap' }}>{note.say}</A> : null}
            </div>
          ) : null}
          <div style={{ display: 'flex', gap: 10, padding: '18px 24px 22px', borderTop: '1px solid var(--ln)' }}>
            <B2 h={50} onClick={back} style={{ fontSize: 16, borderRadius: 11, width: 140 }}>Cancel</B2>
            <B2 kind="main" icon="play" h={50} disabled={busy || !!p.problem} onClick={() => void start()} style={{ fontSize: 17, borderRadius: 11, flex: 1 }}>{busy ? 'Starting' : 'Start'}</B2>
          </div>
        </section>
      </div>
    </>
  );
}
