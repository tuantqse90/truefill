// What's new: this version's changelog entry, whether a newer Truefill is out (GitHub, read by the host once a day or
// on "Check now"), and the versions before. Nothing installs itself: Download opens the disk image for this Mac's
// chip (on Windows the installer) in the browser, and the person drags it over the old app (or runs the installer). The host answers `update.state`; nothing is
// computed here.
import { CSSProperties, ReactNode, useEffect, useRef, useState } from 'react';
import { GRID, useApp } from '../../app';
import { ago, bytes } from '../../fmt';
import { rpc, useRpc } from '../../rpc';
import { B2, Card, Grow, Icon, Note } from '../../ui';
import { Switch } from '../settings/parts';

type Css = CSSProperties;
type Entry = { version: string; date: string; summary: string; items: string[] };
type Image = { name: string; url: string; bytes: number };
type State = {
  version: string; chip: string; on: boolean; checked: number | null; error: string | null; latest: string | null;
  newer: { version: string; date: string; page: string; image: Image | null } | null;
  news: Entry[]; whats_new: boolean; changes: Entry[];
};

const RELEASES = 'https://github.com/tuantqse90/truefill/releases';
const mono: Css = { fontFamily: 'var(--mono)', fontSize: '.88em', color: 'var(--ink)', background: 'var(--rai)', borderRadius: 4, padding: '1px 5px' };

/** Text with `code` marks. */
function Rich({ text }: { text: string }) {
  return <>{text.split('`').map((part, i) => (i % 2 ? <code key={i} style={mono}>{part}</code> : part))}</>;
}

function Items({ e, size = 15 }: { e: Entry; size?: number }) {
  return (
    <>
      {e.summary ? <p style={{ margin: '0 0 14px', fontSize: size + 1, lineHeight: 1.45, color: 'var(--ink)' }}><Rich text={e.summary} /></p> : null}
      <ul style={{ margin: 0, padding: 0, listStyle: 'none', display: 'flex', flexDirection: 'column', gap: 10 }}>
        {e.items.map((t, i) => (
          <li key={i} style={{ display: 'grid', gridTemplateColumns: '14px minmax(0,1fr)', gap: 8, fontSize: size, lineHeight: 1.45, color: 'var(--mid)' }}>
            <span aria-hidden style={{ width: 6, height: 6, borderRadius: 2, background: 'var(--yel)', marginTop: '.55em' }} />
            <span><Rich text={t} /></span>
          </li>
        ))}
      </ul>
    </>
  );
}

const Head = ({ children, right }: { children: ReactNode; right?: ReactNode }) => (
  <div style={{ display: 'flex', alignItems: 'center', gap: 10, padding: '18px 22px 10px', fontSize: 20, fontWeight: 650, letterSpacing: '-.025em', flex: 'none' }}>{children}<Grow />{right}</div>
);

export default function Update() {
  const { set } = useApp();
  const st = useRpc<State>('update.state');
  const [busy, setBusy] = useState(false), [fail, setFail] = useState<string | null>(null), [fresh, setFresh] = useState<State | null>(null);
  const s = fresh || st.data;
  // opening this screen is what reading What's new means: the app stops opening it at start
  const marked = useRef(false);
  useEffect(() => { if (s?.whats_new && !marked.current) { marked.current = true; void rpc('update.seen').catch(() => {}); } }, [s?.whats_new]);
  if (!s) return st.error ? <Note title="What's new could not be read" tone="dn" action={<B2 onClick={st.reload}>Try again</B2>}>{st.error.message}</Note> : <main style={{ ...GRID, gridTemplateColumns: 'minmax(0,1.1fr) minmax(0,1fr)' }}><Card /><Card /></main>;

  const check = async () => {
    setBusy(true); setFail(null);
    try { setFresh(await rpc<State>('update.check')); } catch (e: any) { setFail(e?.message || 'GitHub could not be asked.'); } finally { setBusy(false); }
  };
  const open = (url: string) => { setFail(null); rpc('app.open', { url }).catch((e) => setFail(e?.message || 'The browser could not be opened.')); };
  const toggle = async (on: boolean) => { try { await set({ updates: on }); setFresh({ ...s, on }); } catch (e: any) { setFail(e?.message || 'The setting could not be saved.'); } };

  const mine = s.changes.find((e) => e.version === s.version) || null;
  const before = s.changes.filter((e) => e !== mine);
  const n = s.newer;
  const checked = s.checked ? `Checked ${ago(s.checked)}` : 'Not checked yet';

  const current = (
    <Card style={{ borderRadius: 14 }}>
      <div className="scroll" style={{ flex: 1, minHeight: 0, padding: '22px 26px 26px' }}>
        <div style={{ fontSize: 14, fontWeight: 600, color: 'var(--mid)' }}>{s.whats_new ? 'New in this version' : 'This version'}</div>
        <div style={{ display: 'flex', alignItems: 'baseline', gap: 14, flexWrap: 'wrap', margin: '6px 0 4px' }}>
          <span className="sel" style={{ fontSize: 64, lineHeight: 1.02, fontWeight: 650, letterSpacing: '-.045em' }}>{s.version}</span>
          <span style={{ fontSize: 15, color: 'var(--mid)', whiteSpace: 'nowrap' }}>{[mine?.date, s.chip].filter(Boolean).join(', ')}</span>
        </div>
        <div style={{ height: 1, background: 'var(--grid)', margin: '18px 0 20px' }} />
        {mine ? <Items e={mine} size={15.5} /> : <span style={{ fontSize: 15, color: 'var(--mid)' }}>This build has no entry in its changelog.</span>}
      </div>
    </Card>
  );

  const status = (
    <Card style={{ borderRadius: 14, flex: 'none' }}>
      <Head right={<B2 kind="ghost" h={30} onClick={() => void check()} disabled={busy}>{busy ? 'Checking' : 'Check now'}</B2>}>{n ? `Truefill ${n.version} is out` : 'New versions'}</Head>
      <div style={{ padding: '0 22px 20px', display: 'flex', flexDirection: 'column', gap: 14 }}>
        {n ? (
          <>
            {s.news.length ? s.news.map((e) => <div key={e.version}><div style={{ fontSize: 13, fontWeight: 600, color: 'var(--mid)', marginBottom: 8 }}>{e.version}{e.date ? `, ${e.date}` : ''}</div><Items e={e} size={14} /></div>)
              : <span style={{ fontSize: 14, color: 'var(--mid)' }}>Published {n.date}. Its changes are on the release page.</span>}
            <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
              {n.image ? <B2 kind="main" h={40} icon="down2" onClick={() => open(n.image!.url)}>Download for {s.chip}, {bytes(n.image.bytes)}</B2> : null}
              <B2 h={40} onClick={() => open(n.page || `${RELEASES}/`)}>Release page</B2>
            </div>
            <span style={{ fontSize: 13.5, color: 'var(--mid)', lineHeight: 1.5 }}>{s.chip === 'Windows' ? 'Run the installer: it replaces this version.' : s.chip === 'Linux' ? 'Allow the new file to run and use it in place of this one.' : 'Open the disk image and drag Truefill onto Applications, replacing this one.'} Your bots, tests, recordings and data stay where they are.</span>
          </>
        ) : (
          <span style={{ display: 'flex', alignItems: 'center', gap: 8, fontSize: 15 }}>
            {s.error ? <><Icon n="warn" s={16} c="var(--dn)" />GitHub did not answer the last check.</> : s.checked ? <><Icon n="check" s={16} c="var(--up)" w={2.2} />Nothing newer than {s.version} is out.</> : 'Truefill has not looked yet.'}
          </span>
        )}
        <span style={{ fontSize: 13, color: 'var(--low)' }}>{checked}{s.error ? `: ${s.error}` : ''}</span>
        {fail ? <span role="alert" style={{ fontSize: 13.5, color: 'var(--dn)' }}>{fail}</span> : null}
      </div>
      <div style={{ display: 'flex', alignItems: 'center', gap: 12, minHeight: 56, padding: '0 22px', borderTop: '1px solid var(--grid)' }}>
        <span style={{ display: 'flex', flexDirection: 'column' }}>
          <span style={{ fontSize: 15, fontWeight: 600 }}>Look once a day</span>
          <span style={{ fontSize: 13, color: 'var(--mid)' }}>Asks GitHub only, and only says it in the bell</span>
        </span>
        <Grow />
        <Switch on={s.on} onChange={(v) => void toggle(v)} label="Look for a new version once a day" />
      </div>
    </Card>
  );

  const earlier = (
    <Card style={{ borderRadius: 14 }}>
      <Head right={<B2 kind="ghost" h={30} onClick={() => open(`${RELEASES}/`)}>All releases</B2>}>Before</Head>
      <div className="scroll" style={{ flex: 1, minHeight: 0, padding: '0 22px 22px' }}>
        {before.length ? before.map((e, i) => (
          <div key={e.version} style={{ paddingTop: i ? 18 : 4, marginTop: i ? 18 : 0, borderTop: i ? '1px solid var(--grid)' : 0 }}>
            <div style={{ display: 'flex', alignItems: 'baseline', gap: 10, marginBottom: 8 }}>
              <span style={{ fontSize: 22, fontWeight: 650, letterSpacing: '-.03em' }}>{e.version}</span>
              <span style={{ fontSize: 13.5, color: 'var(--mid)' }}>{e.date}</span>
            </div>
            <Items e={e} size={14} />
          </div>
        )) : <span style={{ fontSize: 14, color: 'var(--mid)' }}>This is the first version.</span>}
      </div>
    </Card>
  );

  return (
    <main style={{ ...GRID, gridTemplateColumns: 'minmax(0,1.1fr) minmax(0,1fr)' }}>
      {current}
      <div style={{ display: 'flex', flexDirection: 'column', gap: 8, minHeight: 0 }}>{status}{earlier}</div>
    </main>
  );
}
