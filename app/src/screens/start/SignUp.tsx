// Create account: a name, nothing else. The host makes the key on this Mac and puts it in the keychain;
// the next screen shows it once.
import { useState } from 'react';
import { useApp } from '../../app';
import { A, go } from '../../router';
import { rpc } from '../../rpc';
import { B2, Icon } from '../../ui';
import { Acc, initial, keep } from '../account/api';
import { BIG, Col, H1, LINK, SignedIn, Start, TRUE_OF_AN_ACCOUNT, Without, Wrong } from './parts';

export default function SignUp() {
  const { state, reload } = useApp();
  const [name, setName] = useState(''), [busy, setBusy] = useState(false), [err, setErr] = useState<string | null>(null);
  const make = async () => {
    if (busy || !name.trim()) return;
    setBusy(true);
    setErr(null);
    try {
      const r = await rpc<{ account: Acc; key: string }>('account.create', { name });
      keep(r.key);
      go('recovery');
      void reload();
    } catch (e: any) { setErr(e?.message || 'The account could not be made.'); setBusy(false); }
  };
  if (state.account && !busy) return <Start t0={26}><SignedIn name={state.account.name} /></Start>;
  return (
    <Start t0={26}>
      <Col gap={24}>
        <H1 s={64}>Pick a name</H1>
        <div style={{ display: 'flex', alignItems: 'center', gap: 14 }}>
          <span style={{ width: 64, height: 64, borderRadius: '50%', display: 'grid', placeItems: 'center', background: 'var(--yel)', color: '#060708', fontWeight: 700, fontSize: 28, flex: 'none' }}>{initial(name || 'K')}</span>
          <input value={name} onChange={(e) => setName(e.target.value)} onKeyDown={(e) => { if (e.key === 'Enter') void make(); }} aria-label="Name" placeholder="Kai" maxLength={20} autoFocus spellCheck={false} autoComplete="off"
            style={{ width: 300, height: 64, boxSizing: 'border-box', border: '2px solid var(--ln)', borderRadius: 14, background: 'var(--pan)', color: 'var(--ink)', padding: '0 18px', font: '600 26px/1 var(--font)', letterSpacing: '-.02em', outline: 'none' }} />
        </div>
        <div style={{ display: 'flex', flexDirection: 'column', gap: 10, width: 378 }}>
          <B2 kind="main" h={54} style={BIG} onClick={() => void make()} disabled={busy || !name.trim()}>Create account</B2>
          <Wrong>{err}</Wrong>
        </div>
        <div style={{ display: 'flex', flexDirection: 'column', gap: 9, fontSize: 15, color: 'var(--mid)' }}>
          {TRUE_OF_AN_ACCOUNT.map((t) => <span key={t} style={{ display: 'flex', alignItems: 'center', gap: 10 }}><Icon n="check" s={15} c="var(--up)" w={2.2} />{t}</span>)}
        </div>
        <span style={{ fontSize: 14, color: 'var(--mid)' }}>Have an account? <A to="signin" style={{ ...LINK, color: 'var(--ink)' }}>Sign in</A></span>
        <Without style={{ fontSize: 14 }} />
      </Col>
    </Start>
  );
}
