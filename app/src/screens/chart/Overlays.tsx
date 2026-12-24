// Search (⌘K) and the bell's list: drawn over whatever screen is open.
import { ReactNode, useEffect, useRef, useState } from 'react';
import { useApp } from '../../app';
import { ago, money, price } from '../../fmt';
import { go } from '../../router';
import { Market, rpc, useRpc } from '../../rpc';
import { Coin, Icon, IconName, tidy, useDebounced } from '../../ui';
import { IC } from '../../ui/icons';
import { openMarket } from './open';
import { HERE } from '../../ui/os';

type Hit = { kind: 'market' | 'bot' | 'ind' | 'do'; title: string; sub?: string | null; value?: number | null; to?: string; market?: Market | null; symbol?: string; icon?: string; held?: boolean; error?: boolean };
type Found = { q: string; groups: { group: string; items: Hit[] }[] };
type Note = { id: string; t: number; title: string; text?: string | null; link?: string | null; icon?: string | null; tone?: string | null; read: boolean };

function Veil({ children, align, top = 96, onClose }: { children: ReactNode; align: 'center' | 'flex-end'; top?: number; onClose: () => void }) {
  return (
    <div onPointerDown={(e) => { if (e.target === e.currentTarget) onClose(); }} style={{ position: 'fixed', inset: 0, zIndex: 50, background: 'color-mix(in srgb, var(--app) 77%, transparent)', display: 'flex', justifyContent: align, boxSizing: 'border-box',
      ...(align === 'center' ? { alignItems: 'flex-start', paddingTop: top } : { alignItems: 'stretch', padding: '60px 8px 34px' }) }}>{children}</div>
  );
}
const sheet = (w: number, more: React.CSSProperties = {}): React.CSSProperties => ({ width: w, maxWidth: 'calc(100vw - 16px)', background: 'var(--pan)', border: '1px solid var(--ln)', borderRadius: 16, display: 'flex', flexDirection: 'column', overflow: 'hidden', boxSizing: 'border-box', ...more });
const X = ({ onClose }: { onClose: () => void }) => <button type="button" aria-label="Close" onClick={onClose} style={{ width: 30, height: 30, borderRadius: 8, display: 'grid', placeItems: 'center', background: 'var(--rai)', color: 'var(--mid)', flex: 'none', border: 0, padding: 0 }}><Icon n="x" s={14} /></button>;
const tile = (n: IconName, s = 26, r = 7, bg = 'var(--rai)', fg = 'var(--mid)') => <span style={{ width: s, height: s, borderRadius: r, background: bg, display: 'grid', placeItems: 'center', color: fg, flex: 'none' }}><Icon n={n} s={s > 30 ? 17 : 14} /></span>;

function Search({ onClose }: { onClose: () => void }) {
  const { state, set } = useApp();
  const [q, setQ] = useState(''), dq = useDebounced(q, 90), [at, setAt] = useState(0);
  const found = useRpc<Found>('app.search', { q: dq }, [dq]);
  const keep = useRef<Found | null>(null);
  if (found.data) keep.current = found.data;
  const groups = keep.current?.groups || [], flat = groups.flatMap((g) => g.items);
  useEffect(() => { setAt(0); }, [dq]);
  const act = async (h: Hit) => {
    onClose();
    if (h.market) await set(openMarket(state.settings.chart as any, state.settings.market, h.market, 'tab'));
    go(h.kind === 'market' ? '' : h.to || '');
  };
  let k = -1;
  return (
    <Veil align="center" onClose={onClose}>
      <div role="dialog" aria-label="Search" style={sheet(680)}>
        <div style={{ display: 'flex', alignItems: 'center', gap: 12, height: 68, flex: 'none', padding: '0 20px', borderBottom: '1px solid var(--ln)' }}>
          <Icon n="search" s={20} c="var(--mid)" />
          <input autoFocus aria-label="Search" value={q} placeholder="A market, a bot, an indicator" onChange={(e) => setQ(e.target.value)}
            onKeyDown={(e) => { if (e.key === 'ArrowDown') { e.preventDefault(); setAt((a) => Math.min(flat.length - 1, a + 1)); } else if (e.key === 'ArrowUp') { e.preventDefault(); setAt((a) => Math.max(0, a - 1)); } else if (e.key === 'Enter' && flat[at]) { e.preventDefault(); void act(flat[at]); } }}
            style={{ flex: 1, minWidth: 0, border: 0, outline: 0, background: 'transparent', color: 'var(--ink)', font: '600 24px/1 var(--font)', letterSpacing: '-.02em' }} />
          <X onClose={onClose} />
        </div>
        <div className="scroll" style={{ maxHeight: 'calc(100vh - 300px)', paddingBottom: 4 }}>
          {groups.map((g) => (
            <div key={g.group}>
              <div style={{ padding: '14px 22px 6px', fontSize: 12.5, color: 'var(--low)' }}>{g.group}</div>
              {g.items.map((h) => {
                k++;
                const on = k === at, me = k;
                return (
                  <button key={g.group + me} type="button" onClick={() => void act(h)} onPointerMove={() => { if (at !== me) setAt(me); }} style={{ display: 'flex', alignItems: 'center', gap: 12, height: 46, width: 'calc(100% - 16px)', padding: '0 14px', margin: '0 8px', border: 0, borderRadius: 9, background: on ? 'var(--sel)' : 'transparent', color: 'var(--ink)', fontSize: 15, textAlign: 'left', boxSizing: 'border-box' }}>
                    {h.kind === 'market' ? <Coin s={h.symbol || h.title} z={26} /> : tile((h.kind === 'bot' ? 'bot' : h.kind === 'ind' ? 'ind' : h.icon && h.icon in IC ? h.icon : 'fwd') as IconName)}
                    <span style={{ fontWeight: 600, whiteSpace: 'nowrap' }}>{h.kind === 'market' ? tidy(h.title) : h.title}</span>
                    <span style={{ color: h.error ? 'var(--dn)' : 'var(--mid)', fontSize: 13.5, whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>{h.sub}{h.kind === 'market' && h.held ? `, on ${HERE}` : ''}</span>
                    <span style={{ flex: 1 }} />
                    {h.value === null || h.value === undefined ? null : h.kind === 'bot' ? <span style={{ fontSize: 14, fontWeight: 650, color: h.value >= 0 ? 'var(--up)' : 'var(--dn)' }}>{money(h.value, 0)}</span> : <span style={{ fontSize: 14 }}>{price(h.value)}</span>}
                    {on ? <span aria-hidden="true" style={{ width: 24, height: 24, borderRadius: 6, background: 'var(--ink)', color: 'var(--app)', display: 'grid', placeItems: 'center', fontSize: 13 }}>↵</span> : null}
                  </button>
                );
              })}
            </div>
          ))}
          {keep.current && !flat.length ? <div style={{ padding: '26px 22px', color: 'var(--mid)', fontSize: 14 }}>Nothing is called "{q}"</div> : null}
        </div>
        <div style={{ display: 'flex', gap: 18, alignItems: 'center', height: 42, flex: 'none', padding: '0 22px', borderTop: '1px solid var(--ln)', fontSize: 12.5, color: 'var(--low)' }}><span>↑↓ move</span><span>↵ open</span><span>esc close</span></div>
      </div>
    </Veil>
  );
}

function Notifications({ onClose }: { onClose: () => void }) {
  const notes = useRpc<{ list: Note[]; unread: number }>('notify.list');
  const read = async (id: string | true) => { await rpc('notify.read', { id }); notes.reload(); window.dispatchEvent(new Event('truefill:notes')); };
  const icon = (n: Note) => {
    const bg = n.tone === 'yel' ? 'var(--yel)' : n.tone === 'dn' ? 'var(--dn)' : n.tone === 'up' ? 'var(--up)' : 'var(--rai)', fg = n.tone === 'yel' ? '#060708' : n.tone ? 'var(--inkon)' : 'var(--mid)';
    if (n.icon && !(n.icon in IC)) return <Coin s={n.icon} z={34} />;
    return tile(((n.icon as IconName) || 'bell'), 34, 10, bg, fg);
  };
  const list = notes.data?.list || [];
  return (
    <Veil align="flex-end" onClose={onClose}>
      <div role="dialog" aria-label="Notifications" style={sheet(400, { alignSelf: 'stretch' })}>
        <div style={{ display: 'flex', alignItems: 'center', gap: 10, padding: '14px 14px 12px 18px', flex: 'none' }}>
          <span style={{ fontSize: 22, fontWeight: 650, letterSpacing: '-.03em' }}>Notifications</span><span style={{ flex: 1 }} />
          {notes.data?.unread ? <button type="button" onClick={() => void read(true)} style={{ height: 30, padding: '0 14px', border: 0, borderRadius: 8, background: 'transparent', color: 'var(--mid)', font: '550 13px/1 var(--font)' }}>Read all</button> : null}
          <X onClose={onClose} />
        </div>
        <div className="scroll" style={{ flex: 1, minHeight: 0 }}>
          {list.map((n) => (
            <button key={n.id} type="button" onClick={() => { void read(n.id); if (n.link) { onClose(); go(n.link); } }} style={{ display: 'grid', gridTemplateColumns: '34px minmax(0,1fr) 10px', gap: 12, alignItems: 'center', minHeight: 62, width: '100%', padding: '6px 16px', border: 0, borderTop: '1px solid var(--grid)', background: 'transparent', color: 'var(--ink)', textAlign: 'left', boxSizing: 'border-box' }}>
              {icon(n)}
              <span style={{ minWidth: 0 }}><span title={n.title} style={{ display: '-webkit-box', WebkitBoxOrient: 'vertical', WebkitLineClamp: 2, fontSize: 14, lineHeight: 1.3, fontWeight: 600, overflow: 'hidden' }}>{n.title}</span><span style={{ fontSize: 12.5, color: 'var(--low)' }}>{n.text ? `${n.text}, ` : ''}{ago(n.t)}</span></span>
              {n.read ? <span /> : <span aria-label="Not read" style={{ width: 9, height: 9, borderRadius: '50%', background: 'var(--yel)' }} />}
            </button>
          ))}
          {notes.data && !list.length ? <div style={{ padding: '30px 18px', color: 'var(--mid)', fontSize: 14, lineHeight: 1.5 }}>Nothing yet. Paper trades, finished downloads and venue trouble show here.</div> : null}
        </div>
        <div style={{ padding: '12px 16px', borderTop: '1px solid var(--ln)', flex: 'none' }}>
          <a href="#/settings" onClick={onClose} style={{ display: 'flex', alignItems: 'center', justifyContent: 'center', height: 34, borderRadius: 8, background: 'var(--rai)', color: 'var(--ink)', font: '550 13px/1 var(--font)' }}>Choose what to hear about</a>
        </div>
      </div>
    </Veil>
  );
}

export function Overlays() {
  const { overlay, open } = useApp();
  if (overlay === 'search') return <Search onClose={() => open(null)} />;
  if (overlay === 'notifications') return <Notifications onClose={() => open(null)} />;
  return null;
}
