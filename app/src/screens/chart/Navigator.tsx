// The Navigator under Market Watch: the bots (click one to see its trades on the chart, open it from its arrow)
// and the indicators that are on the chart.
import { useApp } from '../../app';
import { botPath } from '../../bot';
import { A, seg } from '../../router';
import { makerOnly } from '../bots/parts';
import { ownFile } from '../ind/shared';
import { useRpc } from '../../rpc';
import { Icon, Panel } from '../../ui';
import { R } from '../../app';

type BotRow = { file: string; name: string | null; helper?: boolean; bots: { name: string }[] | null; makers?: { name: string }[] | null; error: any | null; last: any | null };
type PaperBot = { id: string; file: string; state: string };

const row = (d: number, on: boolean): React.CSSProperties => ({ display: 'flex', alignItems: 'center', gap: 7, height: 24, padding: `0 10px 0 ${10 + d * 16}px`, fontSize: 12, color: d === 0 || on ? 'var(--ink)' : 'var(--mid)', fontWeight: d === 0 ? 600 : 500, background: on ? 'var(--sel)' : 'transparent', border: 0, width: '100%', textAlign: 'left', boxSizing: 'border-box' });

export function Navigator({ labels, onIndicators }: { labels: { id: string; label: string; at: number }[]; onIndicators: () => void }) {
  const { state, set } = useApp(), sel: string | null = state.settings.chart.bot || null;
  const bots = useRpc<BotRow[]>('bots.list');
  // a paper bot that runs lights its bot's dot; until the paper engine answers, nothing is lit
  const paper = useRpc<{ bots?: PaperBot[] } | PaperBot[]>('paper.list');
  const running = new Set((Array.isArray(paper.data) ? paper.data : paper.data?.bots || []).filter((b) => b.state === 'running').map((b) => b.file));
  return (
    <Panel title="Navigator" style={R} right={<A to="bots/new" label="New bot" style={{ color: 'var(--low)' }}><Icon n="plus" s={14} /></A>}>
      <div className="scroll" style={{ flex: 1, padding: '4px 0' }}>
        <A to="bots" style={row(0, false)}><Icon n="down" s={14} c="var(--low)" />Bots</A>
        {(bots.data || []).filter((b) => !b.helper).map((b) => {
          const on = b.file === sel, name = b.name || b.bots?.[0]?.name || b.file.replace(/\.py$/, '');
          const label = <><Icon n={makerOnly(b) ? 'layers' : 'bot'} s={14} c="var(--low)" /><span style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{name}</span><span style={{ flex: 1 }} /></>;
          return (
            <div key={b.file} style={{ display: 'flex', alignItems: 'stretch', background: on ? 'var(--sel)' : 'transparent' }}>
              {makerOnly(b) ? (
                // a maker bot trades nothing on candles: it opens Market making, which runs it
                <A to={`quote?bot=${seg(b.file)}`} title="A maker bot: Market making runs it" style={{ ...row(1, false), flex: 1, minWidth: 0 }}>{label}{b.error ? <span style={{ color: 'var(--dn)' }}>Error</span> : null}</A>
              ) : (
                <button type="button" aria-pressed={on} title={on ? 'Hide its trades' : 'Show its trades on the chart'} onClick={() => void set({ chart: { bot: on ? null : b.file } })} style={{ ...row(1, on), background: 'transparent', flex: 1, minWidth: 0 }}>
                  {label}
                  {b.error ? <span style={{ color: 'var(--dn)' }}>Error</span> : running.has(b.file) ? <span title="Running on paper" style={{ width: 7, height: 7, borderRadius: '50%', background: 'var(--up)' }} /> : null}
                </button>
              )}
              <A to={botPath(b.file, 'code')} label={`Open ${name}`} style={{ display: 'grid', placeItems: 'center', width: 26, color: 'var(--low)' }}><Icon n="fwd" s={13} /></A>
            </div>
          );
        })}
        {bots.data && !bots.data.some((b) => !b.helper) ? <A to="bots/new" style={{ ...row(1, false), color: 'var(--up)' }}>Make the first bot</A> : null}
        <button type="button" onClick={onIndicators} style={row(0, false)}><Icon n="down" s={14} c="var(--low)" />Indicators</button>
        {labels.map((x, i) => <A key={i} to={ownFile(x.id) ? 'ind/own?file=' + seg(ownFile(x.id)!) : `ind/${x.id}?at=${x.at}`} style={row(1, false)}><Icon n="ind" s={14} c="var(--low)" />{x.label}</A>)}
      </div>
    </Panel>
  );
}
