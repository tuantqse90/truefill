// Make it a bot: the Python the rules make (written by the host), a name, and the button that saves it as a bot
// and opens its report.
import { ReactNode, useEffect, useRef, useState } from 'react';
import { botPath } from '../../bot';
import { go } from '../../router';
import { Market, rpc, RpcError, useRpc } from '../../rpc';
import { B2, Icon, useDebounced } from '../../ui';
import { Fig, Kept, Unseen, usd } from './parts';
import type { Run, Spec } from './Rules';

type Made = { code: string; class: string; file: string; market: Market };

const KW = /("[^"]*")|\b(from|import|class|def|return|self)\b|(\b\d+(?:\.\d+)?\b)|([A-Za-z_]\w*)(?=\()|([\s\S])/g;
/** Python in the kit's four colours: text, keywords, numbers, calls. */
function paint(s: string): ReactNode[] {
  const out: [string, string][] = [];
  let m: RegExpExecArray | null;
  KW.lastIndex = 0;
  while ((m = KW.exec(s))) {
    const c = m[1] ? 'var(--syn-s)' : m[2] ? 'var(--syn-k)' : m[3] ? 'var(--syn-n)' : m[4] ? 'var(--syn-f)' : 'var(--ink)', l = out[out.length - 1];
    if (l && l[0] === c) l[1] += m[0]; else out.push([c, m[0]]);
  }
  return out.map(([c, t], i) => <span key={i} style={{ color: c }}>{t}</span>);
}

export default function BotSheet({ market, mode, rules, name, onName, run, onClose }: { market: Market; mode: string; rules: Spec[]; name: string; onName: (s: string) => void; run: Run | null; onClose: () => void }) {
  const ask = useDebounced(name, 150);
  const made = useRpc<Made>('combine.bot', { market, mode, rules, name: ask }, [ask, mode, JSON.stringify(rules), market.venue, market.symbol, market.tf]);
  const [busy, setBusy] = useState(false), [fail, setFail] = useState<string | null>(null), box = useRef<HTMLInputElement>(null);
  useEffect(() => {
    const esc = (e: KeyboardEvent) => { if (e.key === 'Escape') onClose(); };
    window.addEventListener('keydown', esc);
    return () => window.removeEventListener('keydown', esc);
  }, [onClose]);
  const b = made.data, tone = (x: number) => (x > 0 ? 'var(--up)' : 'var(--dn)');
  const save = async () => {
    if (!b || busy) return;
    setBusy(true); setFail(null);
    try {
      const { file } = await rpc<{ file: string }>('bots.new', { name: b.file, code: b.code });
      await rpc('bots.meta', { file, market: b.market });
      go(botPath(file, 'report'));
    } catch (e) { setFail((e as RpcError).message || String(e)); setBusy(false); }
  };
  return (
    <div onPointerDown={(e) => { if (e.target === e.currentTarget) onClose(); }} style={{ position: 'fixed', inset: 0, zIndex: 50, background: 'color-mix(in srgb, var(--app) 77%, transparent)', display: 'flex', alignItems: 'center', justifyContent: 'center' }}>
      <section role="dialog" aria-modal="true" aria-label="Make it a bot" style={{ width: 820, maxWidth: 'calc(100vw - 32px)', maxHeight: 'calc(100vh - 32px)', display: 'flex', flexDirection: 'column', background: 'var(--pan)', border: '1px solid var(--ln)', borderRadius: 16, overflow: 'hidden', boxShadow: '0 24px 80px #000000AA' }}>
        <header style={{ display: 'flex', alignItems: 'center', gap: 14, padding: '18px 18px 14px 24px', flex: 'none' }}>
          <input ref={box} value={name} onChange={(e) => onName(e.target.value.slice(0, 60))} aria-label="Name of the bot" placeholder="My bot" spellCheck={false} autoComplete="off" style={{ flex: 1, minWidth: 0, border: 0, outline: 'none', background: 'transparent', color: 'var(--ink)', font: '650 30px/1.2 var(--font)', letterSpacing: '-.035em' }} />
          <button type="button" aria-label="Close" onClick={onClose} style={{ width: 32, height: 32, border: 0, borderRadius: 8, display: 'grid', placeItems: 'center', background: 'var(--rai)', color: 'var(--mid)' }}><Icon n="x" s={14} /></button>
        </header>
        <div style={{ display: 'flex', gap: 44, padding: '0 24px 18px', flex: 'none' }}>
          <Fig v={run ? usd(run.search.net) : ''} c={run ? tone(run.search.net) : undefined} l={run ? `${Math.round(run.days.search)} days` : 'Days'} />
          <Fig v={run ? String(run.search.n) : ''} l="Trades" />
          {run ? <div style={{ alignSelf: 'flex-end' }}><Kept f={run} style={{ fontSize: 13, color: 'var(--mid)' }} />{run.search.n ? <Unseen r={run.unseen} style={{ marginTop: 3 }} /> : null}</div> : null}
        </div>
        <pre className="sel scroll" style={{ margin: 0, flex: '1 1 auto', background: 'var(--well)', borderTop: '1px solid var(--ln)', borderBottom: '1px solid var(--ln)', padding: '18px 24px', font: '14px/23px var(--mono)', whiteSpace: 'pre', overflow: 'auto', minHeight: 340 }}>
          {b ? paint(b.code.replace(/\n$/, '')) : made.error ? <span style={{ color: 'var(--mid)', font: '500 14px/23px var(--font)' }}>{made.error.message}</span> : null}
        </pre>
        <footer style={{ display: 'flex', alignItems: 'center', gap: 10, padding: '14px 18px 14px 24px', flex: 'none' }}>
          <span role={fail ? 'alert' : undefined} style={{ fontSize: 13.5, color: fail ? 'var(--dn)' : 'var(--mid)' }}>{fail || 'You can change the code later'}</span>
          <span style={{ flex: 1 }} />
          <B2 kind="main" h={42} style={{ padding: '0 24px', fontSize: 15 }} disabled={!b || busy} onClick={() => void save()}>Save bot</B2>
        </footer>
      </section>
    </div>
  );
}
