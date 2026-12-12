// Delete account: a sheet over the Account screen. It says what goes and what stays, and asks for the name to be
// typed before the button works. Bots, tests and market data stay on this Mac.
import { useEffect, useState } from 'react';
import { useApp } from '../../app';
import { bytes } from '../../fmt';
import { go } from '../../router';
import { rpc } from '../../rpc';
import { B2, Icon } from '../../ui';
import { H1 } from '../start/parts';
import { Body, useAccount } from './Account';
import { many } from './api';
import { Page } from './parts';

function Item({ icon, c, children }: { icon: 'x' | 'check'; c: string; children: React.ReactNode }) {
  return <div style={{ display: 'flex', alignItems: 'center', gap: 12, fontSize: 17, height: 40 }}><Icon n={icon} s={18} w={2.2} c={c} />{children}</div>;
}

export default function Delete() {
  const { reload } = useApp(), a = useAccount();
  const [typed, setTyped] = useState(''), [busy, setBusy] = useState(false), [err, setErr] = useState<string | null>(null);
  const me = a.got.data?.account ?? null, l = a.local.data;
  const back = () => go('account');
  useEffect(() => {
    const f = (e: KeyboardEvent) => { if (e.key === 'Escape') go('account'); };
    window.addEventListener('keydown', f);
    return () => window.removeEventListener('keydown', f);
  }, []);
  // nobody is signed in: there is nothing to delete, the Account screen says the rest
  useEffect(() => { if (a.got.data && !a.got.data.account && !busy) go('account', true); }, [a.got.data, busy]);
  const ok = !!me && typed.trim().toLowerCase() === me.name.trim().toLowerCase();
  const del = async () => {
    if (!ok || busy) return;
    setBusy(true);
    setErr(null);
    try { await rpc('account.delete', { name: typed }); go('welcome'); void reload(); } catch (e: any) { setErr(e?.message || 'The account could not be deleted.'); setBusy(false); }
  };
  const light = document.documentElement.dataset.theme === 'light';
  return (
    <Page on="Account">
      <Body got={a.got} local={a.local} reload={a.reload} />
      {me ? (
        <div style={{ position: 'fixed', inset: 0, zIndex: 50, display: 'flex', justifyContent: 'center', alignItems: 'flex-start', paddingTop: 110, boxSizing: 'border-box', fontSize: 14, lineHeight: 1.45 }}>
          <div onClick={back} style={{ position: 'absolute', inset: 0, background: 'var(--app)', opacity: 0.77 }} />
          <section role="dialog" aria-modal="true" aria-label="Delete account" style={{ position: 'relative', width: 640, maxWidth: '100%', background: 'var(--pan)', border: '1px solid var(--ln)', borderRadius: 14, overflow: 'hidden', display: 'flex', flexDirection: 'column', boxShadow: `0 24px 80px ${light ? '#0000002E' : '#000000AA'}`, boxSizing: 'border-box' }}>
            <div style={{ padding: '28px 32px 0', overflowWrap: 'anywhere' }}><H1 s={me.name.length > 9 ? 48 : 72}>Delete {me.name}?</H1></div>
            <div style={{ padding: '22px 32px 8px', display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 24 }}>
              <div>
                <div style={{ fontSize: 14, color: 'var(--mid)', marginBottom: 6 }}>Goes away</div>
                <Item icon="x" c="var(--dn)">The account and its name</Item>
                <Item icon="x" c="var(--dn)">Its key on this Mac</Item>
              </div>
              <div>
                <div style={{ fontSize: 14, color: 'var(--mid)', marginBottom: 6 }}>Stays on this Mac</div>
                <Item icon="check" c="var(--up)">{l ? many(l.bots.files, 'bot') : ' '}</Item>
                <Item icon="check" c="var(--up)">{l ? many(l.tests.count, 'test') : ' '}</Item>
                <Item icon="check" c="var(--up)">{l ? `${bytes(l.data.bytes)} of data` : ' '}</Item>
              </div>
            </div>
            <div style={{ padding: '14px 32px 24px' }}>
              <label htmlFor="nm" style={{ display: 'block', fontSize: 15, marginBottom: 10 }}>Type {me.name} to confirm</label>
              <input id="nm" value={typed} onChange={(e) => setTyped(e.target.value)} onKeyDown={(e) => { if (e.key === 'Enter') void del(); }} autoComplete="off" spellCheck={false} autoFocus
                style={{ width: '100%', height: 56, boxSizing: 'border-box', border: '2px solid var(--ln)', borderRadius: 12, background: 'var(--well)', color: 'var(--ink)', padding: '0 18px', font: '600 22px/1 var(--font)', outline: 'none' }} />
              {err ? <div role="alert" style={{ marginTop: 10, fontSize: 14, color: 'var(--dn)' }}>{err}</div> : null}
            </div>
            <div style={{ display: 'flex', gap: 10, padding: '18px 32px 24px', borderTop: '1px solid var(--ln)' }}>
              <B2 to="account" h={50} style={{ fontSize: 16, borderRadius: 11, flex: 1 }}>Keep it</B2>
              <button type="button" onClick={() => void del()} disabled={!ok || busy} aria-disabled={!ok || busy}
                style={{ flex: 1, height: 50, border: 0, borderRadius: 11, background: 'var(--dn)', color: 'var(--inkon)', fontSize: 16, fontWeight: 650, fontFamily: 'var(--font)', opacity: ok && !busy ? 1 : 0.4, pointerEvents: ok && !busy ? 'auto' : 'none' }}>Delete account</button>
            </div>
          </section>
        </div>
      ) : null}
    </Page>
  );
}
