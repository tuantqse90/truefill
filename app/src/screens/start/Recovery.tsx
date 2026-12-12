// Recovery key: the account's key, shown once after the account is made (and again only when the person asks).
// It is the one way back in on another Mac, so Continue lights up when it has been saved or copied.
import { useEffect, useState } from 'react';
import { useApp } from '../../app';
import { go } from '../../router';
import { rpc } from '../../rpc';
import { B2, Confirm, copyText, Icon } from '../../ui';
import { forget, peek } from '../account/api';
import { BIG, Col, H1, LINK, Para, Start, Without, Wrong } from './parts';

const HIDDEN = Array.from({ length: 15 }, () => '••••');
const SMALL = { flex: 1, height: 46, border: 0, borderRadius: 10, background: 'var(--rai)', color: 'var(--ink)', font: '600 15px/1 var(--font)', display: 'flex', alignItems: 'center', justifyContent: 'center', gap: 8 } as const;

export default function Recovery() {
  const { state } = useApp();
  const [key, setKey] = useState<string | null>(() => peek());
  const [saved, setSaved] = useState<string | null>(null), [copied, setCopied] = useState(false), [busy, setBusy] = useState(false), [ask, setAsk] = useState(false), [err, setErr] = useState<string | null>(null);
  useEffect(() => () => forget(), []);
  const next = () => go(state.settings.setup_done ? 'account' : 'setup');
  const me = state.account;

  if (!me && !key) {
    return (
      <Start t0={44}>
        <Col gap={22}>
          <H1 s={60}>No account on this Mac</H1>
          <div style={{ display: 'flex', flexDirection: 'column', gap: 10, width: 320 }}>
            <B2 kind="main" to="signup" h={54} style={BIG}>Create account</B2>
            <B2 to="signin" h={54} style={BIG}>Sign in</B2>
          </div>
          <Without />
        </Col>
      </Start>
    );
  }

  const act = async (what: () => Promise<void>) => {
    if (busy) return;
    setBusy(true);
    setErr(null);
    try { await what(); } catch (e: any) { setErr(e?.message || 'That did not work.'); }
    setBusy(false);
  };
  const show = async () => { setAsk(false); await act(async () => { setKey((await rpc<{ key: string }>('account.key', { sure: true })).key); }); };
  const save = () => act(async () => { const r = await rpc<{ folder: string }>('account.save_key'); setSaved(`Saved to ${r.folder}`); });
  const copy = () => act(async () => { if (!key) return; if (await copyText(key)) setCopied(true); else setErr('The key could not be copied. Select it and copy it by hand.'); });
  const done = () => act(async () => { await rpc('account.kept'); next(); });
  const ready = !!key && (!!saved || copied);

  return (
    <Start t0={44}>
      <Col gap={22}>
        <H1 s={60}>Save your recovery key</H1>
        <Para w={430}>It opens your account if this Mac is lost. Nobody can send it to you again.</Para>
        <div data-k="keytext" className={key ? 'sel' : undefined} aria-label={key ? 'Recovery key' : 'Recovery key, hidden'}
          style={{ background: 'var(--yel)', color: '#060708', borderRadius: 16, padding: '22px 24px', display: 'grid', gridTemplateColumns: 'repeat(3,auto)', justifyContent: 'space-between', gap: '8px 16px', font: '700 34px/1.2 var(--mono)', letterSpacing: '.01em', opacity: key ? 1 : 0.55 }}>
          {(key ? key.split(' ') : HIDDEN).map((g, i) => <span key={i}>{g}</span>)}
        </div>
        {key ? (
          <div style={{ display: 'flex', gap: 10 }}>
            <button type="button" onClick={() => void save()} style={SMALL}><Icon n={saved ? 'check' : 'down2'} s={16} />{saved || 'Save to a file'}</button>
            <button type="button" onClick={() => void copy()} style={SMALL}><Icon n={copied ? 'check' : 'copy'} s={16} />{copied ? 'Copied' : 'Copy'}</button>
          </div>
        ) : (
          <div style={{ display: 'flex', gap: 10 }}>
            <button type="button" onClick={() => setAsk(true)} style={SMALL}><Icon n="key" s={16} />Show the key</button>
          </div>
        )}
        <Wrong>{err}</Wrong>
        <div style={{ display: 'flex', alignItems: 'center', gap: 16 }}>
          <button type="button" onClick={() => void done()} disabled={!ready} aria-disabled={!ready}
            style={{ flex: 1, height: 54, border: 0, borderRadius: 12, background: 'var(--yel)', color: '#060708', fontSize: 17, fontWeight: 650, fontFamily: 'var(--font)', opacity: ready ? 1 : 0.4, pointerEvents: ready ? 'auto' : 'none' }}>Continue</button>
          <button type="button" onClick={next} style={{ ...LINK, fontSize: 14 }}>Later</button>
        </div>
      </Col>
      {ask ? <Confirm bad={false} title="Show the recovery key?" yes="Show the key" onYes={show} onNo={() => setAsk(false)}>Anyone who sees it can open this account.</Confirm> : null}
    </Start>
  );
}
