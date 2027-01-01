// The report of a screen that stopped, all of it, in a field the person can change. Nothing leaves this Mac from here: the two
// buttons open their mail program or GitHub with the text in it, and they send it there or not.
import { ReactNode, useEffect, useState } from 'react';
import { rpc } from '../rpc';
import { B2, Grow } from './index';
import { Facts, issue, mail, stamp, write } from './report';
import { HERE } from './os';

const NEVER = ['Your code and your bots\' names', 'Your trades, results and balances', 'Keys and wallet addresses', 'Your name and your folders'];

export default function ErrorReport({ error, whole, at, text, onText, onClose, onDelete }: { error: Error; whole: boolean; at: number; /** null = not written yet */ text: string | null; onText: (t: string) => void; onClose: () => void; onDelete: () => void }) {
  const [note, setNote] = useState<{ bad: boolean; text: string } | null>(null), [saved, setSaved] = useState<string | null>(null);
  useEffect(() => {
    // opened again: the text as the person left it
    if (text !== null) return;
    let live = true;
    // a host that does not answer must not keep the report away
    const late = new Promise<null>((r) => setTimeout(() => r(null), 3000));
    void Promise.race([rpc<Facts>('report.facts').catch(() => null), late]).then((f) => { if (live) onText(write(error, whole, at, f)); });
    return () => { live = false; };
  }, [error, whole, at]);
  useEffect(() => { const f = (e: KeyboardEvent) => { if (e.key === 'Escape') onClose(); }; window.addEventListener('keydown', f); return () => window.removeEventListener('keydown', f); }, [onClose]);

  const out = async (url: string | null) => {
    if (!url) { setNote({ bad: true, text: 'This text is too long for a link. Save it as a file and attach it.' }); return; }
    try { await rpc('app.open', { url }); setNote(null); } catch (e) { setNote({ bad: true, text: e instanceof Error ? e.message : String(e) }); }
  };
  const save = async () => {
    try { const r = await rpc<{ path: string; name: string }>('report.save', { text, stamp: stamp(Date.now()) }); setSaved(r.path); setNote({ bad: false, text: `Saved as ${r.name}` }); } catch (e) { setNote({ bad: true, text: e instanceof Error ? e.message : String(e) }); }
  };
  const none = !text?.trim();
  const way = (button: ReactNode, said: string) => <div style={{ display: 'grid', gridTemplateColumns: '204px minmax(0,1fr)', gap: 14, alignItems: 'center', marginTop: 14 }}>{button}<span style={{ fontSize: 13, lineHeight: 1.4, color: 'var(--mid)' }}>{said}</span></div>;
  return (
    <div style={{ position: 'fixed', inset: 0, zIndex: 70, background: 'color-mix(in srgb, var(--app) 77%, transparent)', display: 'grid', placeItems: 'center' }}>
      <section role="dialog" aria-modal="true" aria-label="Error report" style={{ width: 1000, maxWidth: 'calc(100vw - 32px)', height: 'min(748px, calc(100vh - 40px))', textAlign: 'left', background: 'var(--pan)', border: '1px solid var(--ln)', borderRadius: 14, display: 'flex', flexDirection: 'column', overflow: 'hidden', color: 'var(--ink)' }}>
        <div style={{ flex: 1, minHeight: 0, display: 'grid', gridTemplateColumns: 'minmax(0,1fr) 372px', gap: 26, padding: '22px 24px 20px' }}>
          <div style={{ minHeight: 0, display: 'flex', flexDirection: 'column' }}>
            <h2 style={{ margin: 0, fontSize: 20, fontWeight: 650, letterSpacing: '-.02em' }}>Error report</h2>
            <p style={{ margin: '5px 0 14px', fontSize: 14, color: 'var(--mid)' }}>All of it is here. You can change or remove any line.</p>
            <textarea aria-label="The text of the report" value={text ?? ''} onChange={(e) => { onText(e.target.value); setSaved(null); setNote(null); }} spellCheck={false}
              style={{ flex: 1, minHeight: 0, resize: 'none', border: 0, borderRadius: 10, background: 'var(--well)', color: 'var(--ink)', padding: '14px 16px', font: '500 12.5px/1.55 var(--mono)', outline: 'none' }} />
          </div>
          <div style={{ paddingTop: 34, fontSize: 14 }}>
            <div style={{ fontWeight: 650 }}>Never in it</div>
            {NEVER.map((n) => <div key={n} style={{ padding: '9px 0', borderBottom: '1px solid var(--grid)', color: 'var(--mid)' }}>{n}</div>)}
            <div style={{ fontWeight: 650, marginTop: 26 }}>Send it yourself, if you want to</div>
            {way(<B2 kind="ink" h={40} disabled={none} onClick={() => void out(mail(text!))}>Write a mail</B2>, 'To hello@getchord.xyz. We see your address and can answer.')}
            {way(<B2 h={40} disabled={none} onClick={() => void out(issue(text!))}>Open an issue on GitHub</B2>, 'Public. Everybody can read it, with your GitHub name.')}
            {way(<B2 h={40} disabled={none} onClick={() => void save()}>Save as a file</B2>, `Stays on ${HERE}.`)}
            {note ? <div role="status" style={{ marginTop: 16, fontSize: 13, lineHeight: 1.4, color: note.bad ? 'var(--dn)' : 'var(--ink)' }}>{note.text}{saved ? <> <button type="button" onClick={() => void rpc('files.open_folder', { path: saved }).catch(() => {})} style={{ border: 0, padding: 0, background: 'none', color: 'var(--ink)', font: 'inherit', textDecoration: 'underline', textUnderlineOffset: 3, cursor: 'pointer' }}>Show it</button></> : null}</div> : null}
          </div>
        </div>
        <footer style={{ flex: 'none', display: 'flex', alignItems: 'center', gap: 8, padding: '12px 16px 12px 24px', borderTop: '1px solid var(--ln)', fontSize: 13, color: 'var(--mid)' }}>
          Truefill sends nothing by itself. Mail and GitHub open with the text in them, and you press Send there.
          <Grow /><B2 onClick={onDelete}>Delete the report</B2><B2 onClick={onClose}>Close</B2>
        </footer>
      </section>
    </div>
  );
}
