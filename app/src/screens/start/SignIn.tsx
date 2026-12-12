// Sign in: type the recovery key. A key this Mac has seen brings its name back; a key from another Mac asks for
// the name to show here (nothing is fetched from anywhere).
import { useState } from 'react';
import { useApp } from '../../app';
import { A } from '../../router';
import { rpc, useRpc } from '../../rpc';
import { B2 } from '../../ui';
import { Acc, Got, initial } from '../account/api';
import { BIG, Col, H1, LINK, SignedIn, Start, useEnter, Without, Wrong } from './parts';

/** The key as it is written: capitals in groups of four. */
const tidy = (raw: string) => raw.toUpperCase().replace(/[^0-9A-Z]/g, '').replace(/(.{4})(?=.)/g, '$1 ');
const HINT = Array.from({ length: 15 }, () => '0000').join(' ');

export default function SignIn() {
  const { state, reload } = useApp(), enter = useEnter();
  const got = useRpc<Got>('account.get');
  const [key, setKey] = useState(''), [name, setName] = useState(''), [ask, setAsk] = useState(false), [busy, setBusy] = useState(false), [err, setErr] = useState<string | null>(null);
  const open = async () => {
    if (busy || !key.trim() || (ask && !name.trim())) return;
    setBusy(true);
    setErr(null);
    try {
      const r = await rpc<{ account?: Acc; need_name?: boolean }>('account.signin', ask ? { key, name } : { key });
      if (r.need_name) { setAsk(true); setBusy(false); return; }
      setKey('');
      await enter();
      void reload();
    } catch (e: any) { setErr(e?.message || 'That key did not open an account.'); setBusy(false); }
  };
  if (state.account && !busy) return <Start t0={66}><SignedIn name={state.account.name} /></Start>;
  const last = got.data?.last;
  return (
    <Start t0={66}>
      <Col gap={18} bottom={30}>
        <H1 s={64}>Welcome back</H1>
        {last ? <span style={{ fontSize: 15, color: 'var(--mid)' }}>{last.name} on this Mac</span> : null}
        <div style={{ padding: '18px 20px 20px', borderRadius: 16, background: 'var(--pan)', display: 'flex', flexDirection: 'column', gap: 12 }}>
          <label htmlFor="rk" style={{ display: 'block', fontSize: 20, fontWeight: 650, letterSpacing: '-.02em' }}>Recovery key</label>
          <textarea id="rk" value={key} placeholder={HINT} rows={2} maxLength={140} autoFocus spellCheck={false} autoComplete="off" autoCapitalize="characters"
            onChange={(e) => { const el = e.target, end = el.selectionStart === el.value.length; setKey(end ? tidy(el.value) : el.value.toUpperCase()); setErr(null); if (ask) setAsk(false); }}
            onKeyDown={(e) => { if (e.key === 'Enter') { e.preventDefault(); void open(); } }}
            style={{ display: 'block', width: '100%', height: 72, boxSizing: 'border-box', resize: 'none', border: `1px solid ${err ? 'var(--dn)' : 'var(--ln)'}`, borderRadius: 10, background: 'var(--well)', color: 'var(--ink)', padding: '11px 14px', font: '600 14px/24px var(--mono)', outline: 'none' }} />
          {ask ? (
            <div style={{ display: 'flex', flexDirection: 'column', gap: 10 }}>
              <span style={{ fontSize: 14, color: 'var(--mid)' }}>This Mac has not seen that key. Pick the name to show here.</span>
              <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
                <span style={{ width: 44, height: 44, borderRadius: '50%', display: 'grid', placeItems: 'center', background: 'var(--yel)', color: '#060708', fontWeight: 700, fontSize: 19, flex: 'none' }}>{initial(name || 'K')}</span>
                <input value={name} onChange={(e) => setName(e.target.value)} onKeyDown={(e) => { if (e.key === 'Enter') void open(); }} aria-label="Name" placeholder="Kai" maxLength={20} autoFocus spellCheck={false} autoComplete="off"
                  style={{ flex: 1, minWidth: 0, height: 44, boxSizing: 'border-box', border: '1px solid var(--ln)', borderRadius: 10, background: 'var(--well)', color: 'var(--ink)', padding: '0 14px', font: '600 16px/1 var(--font)', outline: 'none' }} />
              </div>
            </div>
          ) : null}
          <Wrong>{err}</Wrong>
          <B2 kind="main" h={54} style={BIG} onClick={() => void open()} disabled={busy || !key.trim() || (ask && !name.trim())}>Open</B2>
        </div>
        <span style={{ fontSize: 14, color: 'var(--mid)' }}>New here? <A to="signup" style={{ ...LINK, color: 'var(--ink)' }}>Create account</A></span>
        <Without style={{ fontSize: 14 }} />
      </Col>
    </Start>
  );
}
