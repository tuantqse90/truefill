// Account: who is signed in on this Mac, the way back in (the recovery key), what is kept here, and the way out.
// Signed out it says what an account is and offers to make one or sign in; nothing else in the app needs it.
import { ReactNode, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { useApp } from '../../app';
import { bytes, dday, dfull } from '../../fmt';
import { A, go } from '../../router';
import { Loaded, rpc, useRpc } from '../../rpc';
import { FONT } from '../../theme';
import { B2, Card, Confirm, Icon, Note } from '../../ui';
import { TRUE_OF_AN_ACCOUNT } from '../start/parts';
import { Acc, Got, initial, keep, Local, many } from './api';
import { BigRow, CARD, Page, Ttl } from './parts';

/** The account and what is on this Mac, asked together. */
export function useAccount() {
  const got = useRpc<Got>('account.get'), local = useRpc<Local>('account.local');
  return { got, local, reload: () => { got.reload(); local.reload(); } };
}

/** About the largest size (up to 112 px) at which a name fits the yellow tile on one line: a first guess, the tile then checks itself. */
function fit(name: string, room: number) {
  const g = document.createElement('canvas').getContext('2d');
  if (!g) return 112;
  g.font = `700 112px ${FONT}`;
  const w = g.measureText(name).width - 0.055 * 112 * name.length;
  return Math.max(30, Math.min(112, Math.floor((112 * room) / Math.max(1, w))));
}

const HERO_BTN = { flex: 1, height: 44, borderRadius: 10, font: '600 15px/1 var(--font)', boxSizing: 'border-box', display: 'grid', placeItems: 'center' } as const;

function Stat({ n, what }: { n: number | undefined; what: string }) {
  return <span><span style={{ display: 'block', fontSize: 40, lineHeight: 1.05, fontWeight: 700, letterSpacing: '-.05em' }}>{n === undefined ? ' ' : n.toLocaleString('en-US')}</span>{what}</span>;
}

function Hero({ me, local, onChanged }: { me: Acc; local: Local | null; onChanged: () => void }) {
  const { reload } = useApp();
  const [edit, setEdit] = useState<string | null>(null), [ask, setAsk] = useState(false), [err, setErr] = useState<string | null>(null);
  // the name is as large as fits on one line: guessed from its width, then shrunk if the tile still clips it
  const shown = edit ?? me.name, guess = useMemo(() => fit(shown, 328), [shown]);
  const line = useRef<HTMLDivElement & HTMLInputElement>(null), [less, setLess] = useState<{ name: string; size: number } | null>(null);
  const size = less && less.name === shown ? less.size : guess;
  useLayoutEffect(() => {
    const el = line.current;
    if (el && size > 30 && el.scrollWidth > el.clientWidth + 1) setLess({ name: shown, size: Math.max(30, Math.floor((size * el.clientWidth) / el.scrollWidth) - 1) });
  });
  const save = async () => {
    if (edit === null) return;
    if (edit.trim() === me.name) { setEdit(null); return; }
    try { await rpc('account.rename', { name: edit }); setEdit(null); setErr(null); onChanged(); void reload(); } catch (e: any) { setErr(e?.message || 'The name could not be changed.'); }
  };
  const out = async () => {
    try { await rpc('account.signout'); setAsk(false); go('welcome'); void reload(); } catch (e: any) { setAsk(false); setErr(e?.message || 'Signing out did not work.'); }
  };
  const big = { fontSize: size, lineHeight: 1, fontWeight: 700, letterSpacing: '-.055em', margin: '22px 0 4px -5px', whiteSpace: 'nowrap' } as const;
  return (
    <div style={{ ...CARD, background: 'var(--yel)', color: '#060708', padding: 26, display: 'flex', flexDirection: 'column', minHeight: 0, minWidth: 0, overflow: 'hidden' }}>
      <div style={{ width: 112, height: 112, borderRadius: '50%', background: '#060708', color: 'var(--yel)', display: 'grid', placeItems: 'center', fontSize: 54, fontWeight: 700, flex: 'none' }}>{initial(edit ?? me.name)}</div>
      {edit === null ? <div ref={line} style={{ ...big, overflow: 'hidden', textOverflow: 'ellipsis', paddingBottom: '.08em' }}>{me.name}</div>
        : <input ref={line} value={edit} onChange={(e) => setEdit(e.target.value)} onKeyDown={(e) => { if (e.key === 'Enter') void save(); if (e.key === 'Escape') { e.stopPropagation(); setEdit(null); setErr(null); } }} aria-label="Name" maxLength={20} autoFocus spellCheck={false} autoComplete="off"
            style={{ ...big, width: 'calc(100% + 5px)', boxSizing: 'border-box', border: 0, borderBottom: '3px solid #060708', background: 'transparent', color: '#060708', padding: 0, outline: 'none', fontFamily: 'var(--font)' }} />}
      <div style={{ fontSize: 16, fontWeight: 550 }}>Since {dfull(me.created)}</div>
      <div className="sel" style={{ fontSize: 13, fontWeight: 550, opacity: 0.7, marginTop: 2, fontFamily: 'var(--mono)' }} title="The number of this account. It says nothing about the key.">{me.id.replace(/(.{4})(?=.)/g, '$1 ')}</div>
      {err ? <div role="alert" style={{ fontSize: 14, fontWeight: 600, marginTop: 10 }}>{err}</div> : null}
      <div style={{ flex: 1 }} />
      <div style={{ display: 'grid', gridTemplateColumns: 'repeat(3,auto)', justifyContent: 'space-between', fontSize: 14, fontWeight: 550 }}>
        <Stat n={local?.bots.files} what={local?.bots.files === 1 ? 'bot' : 'bots'} />
        <Stat n={local?.tests.count} what={local?.tests.count === 1 ? 'test' : 'tests'} />
        <Stat n={local?.paper.count} what="on paper" />
      </div>
      <div style={{ display: 'flex', gap: 8, marginTop: 24 }}>
        {edit === null ? <>
          <button type="button" onClick={() => { setEdit(me.name); setErr(null); }} style={{ ...HERO_BTN, border: 0, background: '#060708', color: '#F6F7F8' }}>Change name</button>
          <button type="button" onClick={() => setAsk(true)} style={{ ...HERO_BTN, border: '2px solid #060708', background: 'transparent', color: '#060708' }}>Sign out</button>
        </> : <>
          <button type="button" onClick={() => void save()} disabled={!edit.trim()} style={{ ...HERO_BTN, border: 0, background: '#060708', color: '#F6F7F8', opacity: edit.trim() ? 1 : 0.45 }}>Save</button>
          <button type="button" onClick={() => { setEdit(null); setErr(null); }} style={{ ...HERO_BTN, border: '2px solid #060708', background: 'transparent', color: '#060708' }}>Cancel</button>
        </>}
      </div>
      {ask ? (
        <div style={{ color: 'var(--ink)' }}>
          <Confirm title={`Sign out ${me.name}?`} yes="Sign out" onYes={out} onNo={() => setAsk(false)}>
            {me.key_saved ? 'Signing in again takes the recovery key. Bots, tests and data stay on this Mac.'
              : <>You have not saved the recovery key. Without it this account can not be opened again. <A to="recovery" style={{ color: 'var(--up)', textDecoration: 'underline' }}>Save the key first</A></>}
          </Confirm>
        </div>
      ) : null}
    </div>
  );
}

function NoOne() {
  return (
    <div style={{ ...CARD, background: 'var(--pan)', padding: 26, display: 'flex', flexDirection: 'column', minHeight: 0, minWidth: 0 }}>
      <div style={{ width: 112, height: 112, borderRadius: '50%', background: 'var(--rai)', color: 'var(--mid)', display: 'grid', placeItems: 'center', flex: 'none' }}><Icon n="user" s={54} w={1.3} /></div>
      <div style={{ fontSize: 64, lineHeight: 1, fontWeight: 700, letterSpacing: '-.055em', margin: '22px 0 8px -3px' }}>No account</div>
      <div style={{ fontSize: 16, fontWeight: 550, color: 'var(--mid)' }}>Everything works without one</div>
      <div style={{ flex: 1 }} />
      <div style={{ display: 'flex', flexDirection: 'column', gap: 9, fontSize: 15, color: 'var(--mid)' }}>
        {TRUE_OF_AN_ACCOUNT.map((t) => <span key={t} style={{ display: 'flex', alignItems: 'center', gap: 10 }}><Icon n="check" s={15} c="var(--up)" w={2.2} />{t}</span>)}
      </div>
      <div style={{ display: 'flex', gap: 8, marginTop: 24 }}>
        <B2 kind="main" to="signup" h={44} style={{ flex: 1, borderRadius: 10 }}>Create account</B2>
        <B2 to="signin" h={44} style={{ flex: 1, borderRadius: 10 }}>Sign in</B2>
      </div>
    </div>
  );
}

const Open = ({ to }: { to: string }) => <B2 kind="ghost" to={to}>Open</B2>;

/** The whole screen under the two tabs. The Delete sheet draws it behind itself. */
export function Body({ got, local, reload }: { got: Loaded<Got>; local: Loaded<Local>; reload: () => void }) {
  const [show, setShow] = useState(false), [err, setErr] = useState<string | null>(null);
  const [zip, setZip] = useState<{ path: string; name: string; files: number; bytes: number } | null>(null), [packing, setPacking] = useState(false);
  const me = got.data?.account ?? null, l = local.data;
  if (got.error) return <Note title="The account could not be read" tone="dn" action={<B2 onClick={reload}>Try again</B2>}>{got.error.message}</Note>;
  if (!got.data) return <div style={{ flex: 1 }} />;
  const system = got.data.keychain === 'system';
  const reveal = async () => {
    try { keep((await rpc<{ key: string }>('account.key', { sure: true })).key); setShow(false); go('recovery'); } catch (e: any) { setShow(false); setErr(e?.message || 'The key could not be read.'); }
  };
  const folder = async (path?: string) => { try { setErr(null); await rpc('account.open_folder', path ? { path } : {}); } catch (e: any) { setErr(e?.message || 'The folder could not be opened.'); } };
  const exportAll = async () => {
    setPacking(true); setErr(null);
    try { setZip(await rpc('account.export')); } catch (e: any) { setErr(e?.message || 'The export could not be made.'); } finally { setPacking(false); }
  };
  const fig = (s: ReactNode) => (l ? s : ' ');

  const ways = me ? (
    <Card style={CARD}>
      <Ttl>Ways in</Ttl>
      <BigRow first icon="laptop" title={system ? 'Keychain' : 'Data folder'} sub="This Mac" right={<span style={{ color: 'var(--up)', fontWeight: 650 }}>On</span>} />
      <BigRow icon="key" title="Recovery key" sub={me.key_saved ? `Saved ${dday(me.key_saved)}` : 'Not saved yet'} right={<B2 onClick={() => { setErr(null); setShow(true); }}>Show</B2>} />
    </Card>
  ) : (
    <Card style={CARD}>
      <Ttl>What an account is</Ttl>
      <BigRow first icon="user" title="A name" sub="Shown here and in the top bar" />
      <BigRow icon="key" title="A key only you hold" sub={system ? 'Made on this Mac, kept in its keychain' : 'Made on this Mac, kept in its data folder'} />
      <BigRow icon="laptop" title="The same account on another Mac" sub="Type the recovery key there" />
    </Card>
  );
  const take = (
    <Card style={CARD}>
      <Ttl>Yours to take</Ttl>
      <BigRow first icon="fold" title="Every file" sub="Bots, tests and data in one folder" right={<B2 onClick={() => void folder()}>Open in Finder</B2>} />
      <BigRow icon="down2" title="Export everything" sub={zip ? <span className="sel" title={zip.path}>{zip.name}, {many(zip.files, 'file')}, {bytes(zip.bytes)}</span> : 'Bots, tests and journal in one zip'}
        right={zip ? <B2 onClick={() => void folder(zip.path)}>Show in Finder</B2> : <B2 disabled={packing} onClick={() => void exportAll()}>Export</B2>} />
      {me ? <BigRow icon="trash" title="Delete account" sub="Files on this Mac stay" right={<B2 kind="ghost" to="account/delete" style={{ color: 'var(--dn)' }}>Delete</B2>} /> : null}
      {err ? <div role="alert" style={{ padding: '0 20px 16px', fontSize: 13.5, color: 'var(--dn)' }}>{err}</div> : null}
    </Card>
  );
  const here = (
    <Card style={CARD}>
      <Ttl>On this Mac</Ttl>
      <BigRow first icon="bot" title="Bots" sub={fig(l ? `${many(l.bots.files, 'file')}, ${bytes(l.bots.bytes)}` : '')} right={<Open to="bots" />} />
      <BigRow icon="chart" title="Results" sub={fig(l ? `${many(l.tests.count, 'test')}, ${bytes(l.tests.bytes)}` : '')} />
      <BigRow icon="play" title="On paper" sub={fig(l ? many(l.paper.count, 'bot') : '')} right={<Open to="paper" />} />
      <BigRow icon="db" title="Market data" sub={fig(l ? `${many(l.data.markets, 'market')}, ${bytes(l.data.bytes)}` : '')} right={<Open to="data" />} />
      {local.error ? <div role="alert" style={{ padding: '0 20px 16px', fontSize: 13.5, color: 'var(--dn)' }}>{local.error.message}</div> : null}
    </Card>
  );
  return (
    <div style={{ flex: 1, minHeight: 0, display: 'grid', gridTemplateColumns: '380px minmax(0,1fr) minmax(0,1fr)', gap: 8 }}>
      {me ? <Hero me={me} local={l} onChanged={reload} /> : <NoOne />}
      <div style={{ display: 'grid', gridTemplateRows: '1fr 1fr', gap: 8, minHeight: 0 }}>{ways}{take}</div>
      <div style={{ display: 'grid', gridTemplateRows: 'minmax(0,1fr)', gap: 8, minHeight: 0 }}>{here}</div>
      {show && me ? <Confirm bad={false} title="Show the recovery key?" yes="Show the key" onYes={reveal} onNo={() => setShow(false)}>Anyone who sees it can open this account.</Confirm> : null}
    </div>
  );
}

export default function Account() {
  const { state } = useApp(), a = useAccount();
  // the top bar and this screen name the same account: when one changes (sign in, sign out), ask again
  const who = state.account ? state.account.name + ((state.account as any).id || '') : '';
  const first = useRef(true);
  useEffect(() => { if (first.current) first.current = false; else a.got.reload(); /* eslint-disable-next-line react-hooks/exhaustive-deps */ }, [who]);
  return <Page on="Account"><Body got={a.got} local={a.local} reload={a.reload} /></Page>;
}
