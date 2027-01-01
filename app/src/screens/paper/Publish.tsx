// Publish a paper bot on getchord.xyz (board #704, drawing d2). What anyone will read, what stays on this computer, and
// what the host found in the code, before anything leaves. Continue sends the draft and opens its link: the person
// presses Publish there, signed in. The host collects the page's key by itself and sends the bot's paper trades from
// then on (`publish.rs`). Every figure and sentence of the check is the host's.
import { CSSProperties, ReactNode, useEffect, useState } from 'react';
import { pct } from '../../fmt';
import { rpc, useEvents } from '../../rpc';
import { B2, Icon } from '../../ui';
import { HERE } from '../../ui/os';

type State = {
  state: 'none' | 'waiting' | 'published'; name: string; by: string; say: string; lines: number; code: string;
  test: { pct: number; trades: number; stays: boolean } | null; found: { line: number | null; message: string } | null; why: string | null;
  url: string | null; expires: number | null; page: { id: string; url: string; account: string; changed: boolean } | null;
};

const BY = 'truefill.publish.by';
const box: CSSProperties = { height: 44, boxSizing: 'border-box', width: '100%', padding: '0 14px', borderRadius: 10, border: '1px solid var(--ln)', background: 'var(--well)', color: 'var(--ink)', font: '15px var(--font)', outline: 'none' };
const label: CSSProperties = { fontSize: 13.5, color: 'var(--mid)', margin: '0 0 8px' };
const row: CSSProperties = { display: 'flex', alignItems: 'center', gap: 12, minHeight: 32, fontSize: 14.5 };

function Row({ icon, children }: { icon: 'up' | 'lock' | 'check'; children: ReactNode }) {
  return <div style={row}><Icon n={icon} s={17} c={icon === 'lock' ? 'var(--low)' : 'var(--ink)'} w={1.7} />{children}</div>;
}

export default function Publish({ id, market, onClose }: { id: string; market: string; onClose: () => void }) {
  const [s, setS] = useState<State | null>(null), [fail, setFail] = useState<string | null>(null);
  const [name, setName] = useState<string | null>(null), [by, setBy] = useState<string | null>(null), [say, setSay] = useState<string | null>(null);
  const [busy, setBusy] = useState(''), [code, setCode] = useState(false), [sure, setSure] = useState(false);
  const read = () => rpc<State>('publish.state', { id }).then((x) => { setS(x); }, (e) => setFail(e?.message || String(e)));
  useEffect(() => { void read(); }, [id]);
  // while the link waits for the press on getchord.xyz, the host collects the key: read again until it says so
  useEffect(() => { if (s?.state !== 'waiting') return; const t = setInterval(() => void read(), 3000); return () => clearInterval(t); }, [s?.state]);
  useEvents((e) => { if (e.kind === 'publish' && e.body?.id === id) void read(); });
  useEffect(() => { const k = (e: KeyboardEvent) => { if (e.key === 'Escape') onClose(); }; window.addEventListener('keydown', k); return () => window.removeEventListener('keydown', k); }, [onClose]);

  const open = (url: string) => rpc('app.open', { url }).catch((e) => setFail(e?.message || 'The browser could not be opened.'));
  const n = name ?? s?.name ?? '', b = by ?? (s?.by || localStorage.getItem(BY) || ''), w = say ?? s?.say ?? '';
  const send = async () => {
    setBusy('send'); setFail(null);
    try {
      localStorage.setItem(BY, b.trim());
      const r = await rpc<{ url: string }>('publish.send', { id, name: n, by: b, say: w });
      await open(r.url);
      await read();
    } catch (e: any) { setFail(e?.message || String(e)); }
    setBusy('');
  };
  const down = async () => {
    setBusy('down'); setFail(null);
    try { await rpc('publish.down', { id }); setSure(false); await read(); } catch (e: any) { setFail(e?.message || String(e)); }
    setBusy('');
  };

  const title = (t: string) => <div style={{ fontSize: 40, fontWeight: 700, letterSpacing: '-.045em', lineHeight: 1.1, overflowWrap: 'anywhere' }}>{t}</div>;
  const failLine = fail ? <div role="alert" style={{ marginTop: 18, fontSize: 14, color: 'var(--dn)', lineHeight: 1.45 }}>{fail}</div> : null;
  const foot = (kids: ReactNode) => <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 12, padding: '20px 32px 24px', borderTop: '1px solid var(--ln)' }}>{kids}</div>;
  const wide: CSSProperties = { width: '100%' };

  let body: ReactNode, feet: ReactNode;
  if (!s) {
    body = <>{title('Publish')}{failLine ?? <div style={{ marginTop: 18, color: 'var(--low)', fontSize: 14 }}>Reading the bot</div>}</>;
    feet = foot(<B2 h={48} style={wide} onClick={onClose}>Cancel</B2>);
  } else if (s.state === 'published' && s.page) {
    body = (
      <>
        {title(`${s.name} is up`)}
        <div style={{ marginTop: 16, fontSize: 16 }}>Published as <b>{s.page.account || 'your account'}</b></div>
        <div style={{ marginTop: 4, fontSize: 13.5, color: 'var(--mid)', lineHeight: 1.45 }}>Not you? Take it down now. If it is already down on getchord.xyz, take it down here too.</div>
        {s.page.changed ? <div style={{ marginTop: 16, fontSize: 14, color: 'var(--dn)', lineHeight: 1.45 }}>Changed since you published it: its page no longer gets its trades. Take it down and publish again.</div> : null}
        {sure ? <div style={{ marginTop: 16, fontSize: 14, color: 'var(--mid)', lineHeight: 1.45 }}>Its page, code and trades are deleted at once. This can not be undone.</div> : null}
        {failLine}
      </>
    );
    feet = foot(sure
      ? <><B2 h={48} style={wide} onClick={() => setSure(false)} disabled={!!busy}>Keep it</B2><B2 h={48} kind="bad" style={wide} disabled={!!busy} onClick={() => void down()}>{busy === 'down' ? 'Taking it down' : 'Take it down'}</B2></>
      : <><B2 h={48} style={wide} onClick={() => setSure(true)}>Take it down</B2><B2 h={48} kind="main" style={wide} onClick={() => void open(s.page!.url)}>See its page</B2></>);
  } else if (s.state === 'waiting') {
    const until = s.expires ? new Date(s.expires * 1000).toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit' }) : '';
    body = (
      <>
        {title(`Publish ${s.name}`)}
        <div style={{ marginTop: 20, fontSize: 16 }}>Waiting for you to press Publish on getchord.xyz.</div>
        <div style={{ marginTop: 6, fontSize: 13.5, color: 'var(--mid)', lineHeight: 1.45 }}>Sign in there, tick the box, press Publish. Nothing is public before that.{until ? ` The link runs out at ${until}.` : ''}</div>
        {failLine}
      </>
    );
    feet = foot(<><B2 h={48} style={wide} onClick={onClose}>Close</B2><B2 h={48} kind="main" style={wide} onClick={() => s.url && void open(s.url)}>Open it again</B2></>);
  } else {
    const stop = s.why || s.found?.message || null;
    body = (
      <>
        {title(`Publish ${s.name}`)}
        <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 16, marginTop: 26 }}>
          <label><div style={label}>Name</div><input style={box} value={n} maxLength={40} onChange={(e) => setName(e.target.value)} /></label>
          <label><div style={label}>By</div><input style={box} value={b} maxLength={40} placeholder="Your name, as the page shows it" onChange={(e) => setBy(e.target.value)} /></label>
        </div>
        <label style={{ display: 'block', marginTop: 16 }}><div style={label}>In a line</div><input style={box} value={w} maxLength={140} placeholder="What it does, in a sentence" onChange={(e) => setSay(e.target.value)} /></label>
        <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr', gap: 24, marginTop: 26 }}>
          <div>
            <div style={label}>Anyone can read</div>
            <Row icon="up">The code, {s.lines.toLocaleString('en-US')} lines <button type="button" onClick={() => setCode((x) => !x)} aria-expanded={code} style={{ border: 0, padding: 0, background: 'none', color: 'var(--mid)', font: 'inherit', textDecoration: 'underline', textUnderlineOffset: 4, cursor: 'pointer' }}>{code ? 'Hide it' : 'See it'}</button></Row>
            <Row icon="up">{market} and its inputs</Row>
            {s.test && !s.test.stays ? <Row icon="up">This test: {pct(s.test.pct, 1)}, {s.test.trades.toLocaleString('en-US')} trades</Row> : null}
            <Row icon="up">Its paper trades from now on</Row>
          </div>
          <div>
            <div style={label}>Stays on {HERE}</div>
            <Row icon="lock">Exchange keys</Row>
            <Row icon="lock">Real trades</Row>
            <Row icon="lock">Other bots and data</Row>
            <Row icon="lock">Where its file is</Row>
            {s.test?.stays ? <Row icon="lock">Its test, made on Binance</Row> : null}
          </div>
        </div>
        <div style={{ marginTop: 14, fontSize: 13.5, color: 'var(--mid)', lineHeight: 1.45 }}>Not on its page: orders over $10,000, and the close of a position when the bot is stopped.</div>
        {code ? <pre className="sel" style={{ margin: '16px 0 0', maxHeight: 240, overflow: 'auto', padding: '12px 14px', borderRadius: 10, background: 'var(--well)', font: '12px/1.6 var(--mono)', color: 'var(--mid)' }}>{s.code}</pre> : null}
        {stop ? <div role="alert" style={{ marginTop: 20, fontSize: 14.5, color: 'var(--dn)', lineHeight: 1.45 }}>{stop}</div>
          : <div style={{ marginTop: 20 }} title="Bot tokens, access keys and paths with your name are looked for too. A wallet's address is not: see the code yourself."><Row icon="check">No private key, wallet phrase or email found.</Row></div>}
        {failLine}
      </>
    );
    feet = foot(<><B2 h={48} style={wide} onClick={onClose}>Cancel</B2><B2 h={48} kind="main" style={wide} disabled={!!stop || !n.trim() || !b.trim() || !!busy} onClick={() => void send()}>{busy ? 'Sending' : 'Continue on getchord.xyz'}</B2></>);
  }

  return (
    <div role="dialog" aria-modal="true" aria-label="Publish" onClick={(e) => { if (e.target === e.currentTarget) onClose(); }} style={{ position: 'fixed', inset: 0, zIndex: 60, background: 'rgba(0,0,0,.55)', display: 'grid', placeItems: 'center' }}>
      <div style={{ width: 640, maxWidth: '92vw', maxHeight: '92vh', overflow: 'auto', background: 'var(--pan)', border: '1px solid var(--ln)', borderRadius: 18, boxSizing: 'border-box' }}>
        <div style={{ padding: '32px 32px 26px' }}>{body}</div>
        {feet}
      </div>
    </div>
  );
}
