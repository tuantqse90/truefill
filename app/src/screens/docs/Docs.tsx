// Docs: the Python library, as the library describes itself (`bots.api`). A guide to read first, then every name a
// bot may type. "Copy for AI" hands the whole of it over as one page (`bots.docs`), so an assistant that has read
// nothing else can write a bot. Nothing about the library is written on this screen.
import { ReactNode, useEffect, useMemo, useRef, useState } from 'react';
import { GRID } from '../../app';
import { go } from '../../router';
import { rpc, useRpc } from '../../rpc';
import { B2, Card, copyText, Grow, Icon, Input, Note } from '../../ui';
import { CodeEditor } from '../../ui/CodeEditor';
import { Block, Entry, Library, Member } from '../../ui/library';

const KIND: Record<string, string> = { Bot: 'Bot, what self has', Bar: 'Bar, what bar has', Series: 'Series', Lines: 'Lines', Cash: 'Cash', Indicator: 'Indicator of your own' };
const mono = { fontFamily: 'var(--mono)', fontSize: 12.5 } as const;

/** Text with `code` marks. */
function Rich({ text }: { text: string }) {
  return <>{text.split('`').map((part, i) => (i % 2 ? <code key={i} style={{ ...mono, color: 'var(--ink)', background: 'var(--rai)', borderRadius: 4, padding: '1px 5px' }}>{part}</code> : part))}</>;
}

function Code({ code, whole }: { code: string; whole?: string }) {
  const [done, setDone] = useState(false), lines = code.replace(/\n+$/, '').split('\n').length;
  const copy = () => { void copyText(code).then((ok) => { if (ok) { setDone(true); setTimeout(() => setDone(false), 1400); } }); };
  return (
    <div style={{ position: 'relative', borderRadius: 10, overflow: 'hidden', background: 'var(--well)', height: lines * 21 + 16 }}>
      <CodeEditor value={code.replace(/\n+$/, '')} readOnly label={whole || 'An example'} />
      <button type="button" onClick={copy} aria-label="Copy the code" style={{ position: 'absolute', right: 8, top: 8, height: 26, padding: '0 10px', display: 'flex', alignItems: 'center', gap: 6, border: 0, borderRadius: 6, background: 'var(--rai)', color: done ? 'var(--up)' : 'var(--mid)', font: '550 12px/1 var(--font)' }}>
        <Icon n={done ? 'check' : 'copy'} s={13} />{done ? 'Copied' : 'Copy'}
      </button>
    </div>
  );
}

function Blocks({ blocks }: { blocks: Block[] }) {
  return (
    <div style={{ display: 'flex', flexDirection: 'column', gap: 14, maxWidth: 860, fontSize: 14.5, lineHeight: 1.55, color: 'var(--mid)' }}>
      {blocks.map((b, i) => 'p' in b ? <p key={i} style={{ margin: 0 }}><Rich text={b.p} /></p>
        : 'list' in b ? <ul key={i} style={{ margin: 0, paddingLeft: 20, display: 'flex', flexDirection: 'column', gap: 7 }}>{b.list.map((x, k) => <li key={k}><Rich text={x} /></li>)}</ul>
        : <Code key={i} code={b.code} whole={b.maker ? 'A whole maker bot' : b.run ? 'A whole bot' : undefined} />)}
    </div>
  );
}

const row = { padding: '13px 0', borderTop: '1px solid var(--grid)', display: 'flex', flexDirection: 'column', gap: 4 } as const;
const tag = (text: string, c = 'var(--low)') => <span style={{ fontSize: 11.5, fontWeight: 600, color: c, whiteSpace: 'nowrap' }}>{text}</span>;

function EntryRow({ e }: { e: Entry }) {
  const gives = e.kind !== 'indicator' ? (e.returns && e.kind !== 'class' ? `gives ${e.returns}` : '') : e.returns === 'Lines' ? `lines ${(e.lines || []).map((n) => '.' + n).join(' ')}${e.direction ? ' .direction' : ''}` : 'a series';
  return (
    <div style={row} data-name={e.name}>
      <div style={{ display: 'flex', alignItems: 'baseline', gap: 12 }}>
        <span style={{ ...mono, fontSize: 13.5, fontWeight: 650, color: 'var(--ink)', overflowWrap: 'anywhere' }}>{e.sig}</span><Grow />
        {!e.bot ? tag('Refused in a bot', 'var(--dn)') : e.figure === false ? tag('For the chart only', 'var(--dn)') : null}{gives ? tag(gives) : null}
      </div>
      <div style={{ fontSize: 13.5, lineHeight: 1.5, color: 'var(--mid)' }}>{e.title ? <span style={{ color: 'var(--ink)', fontWeight: 600 }}>{e.title}. </span> : null}<Rich text={e.doc} />{e.more ? <> <Rich text={e.more.replace(/\s+/g, ' ')} /></> : null}{e.notes?.length ? <> <Rich text={e.notes.join(' ')} /></> : null}</div>
      {e.params?.length ? <div style={{ display: 'flex', flexWrap: 'wrap', gap: '2px 18px', fontSize: 12.5, color: 'var(--low)' }}>{e.params.map((p) => <span key={p.name}><span style={{ ...mono, color: 'var(--mid)' }}>{p.name}</span> {p.choices ? p.choices.join(' or ') : `${p.min} to ${p.max}`}</span>)}</div> : null}
    </div>
  );
}

/** `owner`: the type it belongs to. `named`: say so on the row (a search mixes the types). */
function MemberRow({ m, owner, named }: { m: Member; owner: string; named?: boolean }) {
  return (
    <div style={row} data-name={m.name}>
      <div style={{ display: 'flex', alignItems: 'baseline', gap: 12 }}>
        <span style={{ ...mono, fontSize: 13.5, fontWeight: 650, color: 'var(--ink)' }}>{m.write ? m.write : (owner === 'Bot' || owner === 'Indicator' ? 'self.' : '.') + (m.sig || m.name)}</span><Grow />
        {m.write ? tag('You write it') : null}{named ? tag(owner) : null}{m.returns ? tag('gives ' + m.returns) : null}
      </div>
      <div style={{ fontSize: 13.5, lineHeight: 1.5, color: 'var(--mid)' }}><Rich text={m.doc} />{m.more ? <> <Rich text={m.more.replace(/\s+/g, ' ')} /></> : null}</div>
    </div>
  );
}

type Item = { id: string; title: string; count?: number };

export default function Docs({ query }: { query: URLSearchParams }) {
  const lib = useRpc<Library>('bots.api'), d = lib.data;
  const [at, setAt] = useState(query.get('at') || 'start'), [q, setQ] = useState(query.get('q') || '');
  const [copied, setCopied] = useState(false), [failed, setFailed] = useState(false), body = useRef<HTMLDivElement>(null);
  const asked = query.toString();
  useEffect(() => { setAt(query.get('at') || 'start'); setQ(query.get('q') || ''); }, [asked]);   // a link to a page or a word while Docs is open
  useEffect(() => { body.current?.scrollTo(0, 0); }, [at, q]);

  const groups = useMemo(() => {
    if (!d) return [] as [string, Item[]][];
    const count = (g: string) => d.names.filter((e) => e.group === g).length, inds = [...new Set(d.names.filter((e) => e.kind === 'indicator').map((e) => e.group))];
    return [
      ['Guide', d.guide.map((s) => ({ id: s.id, title: s.title }))],
      ['What a bot has', [...d.order.filter((t) => t !== 'Indicator' && d.types[t]).map((t) => ({ id: 't:' + t, title: KIND[t] || t, count: d.types[t].members.length })),
        ...['Classes', 'Functions', 'Rules'].map((g) => ({ id: 'g:' + g, title: g, count: count(g) }))]],
      ['Indicators', [...inds.map((g) => ({ id: 'g:' + g, title: g, count: count(g) })), { id: 't:Indicator', title: KIND.Indicator, count: d.types.Indicator?.members.length }]],
    ] as [string, Item[]][];
  }, [d]);

  const word = q.trim().toLowerCase();
  const found = useMemo(() => {
    if (!d || !word) return null;
    const has = (...t: (string | undefined)[]) => t.some((x) => x && x.toLowerCase().includes(word));
    const names = d.names.filter((e) => has(e.name, e.title, e.doc)).sort((a, b) => Number(b.name.startsWith(word)) - Number(a.name.startsWith(word)));
    const members = Object.entries(d.types).flatMap(([t, x]) => x.members.filter((m) => has(m.name, m.sig, m.doc, m.more)).map((m) => ({ m, t })));
    return { names, members };
  }, [d, word]);

  const copy = async () => {
    try {
      const r = await rpc<{ markdown: string }>('bots.docs');
      if (await copyText(r.markdown)) { setCopied(true); setFailed(false); } else setFailed(true);
    } catch { setFailed(true); }
  };

  let title = 'Docs', main: ReactNode = null;
  if (d && found) {
    const n = found.names.length + found.members.length;
    title = n ? `${n} for ${q.trim()}` : `Nothing for ${q.trim()}`;
    main = n ? <div>{found.members.map(({ m, t }) => <MemberRow key={t + m.name} m={m} owner={t} named />)}{found.names.map((e) => <EntryRow key={e.name} e={e} />)}</div>
      : <Note title="No name in the reference holds that word">The Guide on the left is not searched. Try a shorter word, or look there.</Note>;
  } else if (d) {
    const sec = d.guide.find((s) => s.id === at), type = at.startsWith('t:') ? d.types[at.slice(2)] : null, group = at.startsWith('g:') ? at.slice(2) : null;
    if (sec) { title = sec.title; main = <Blocks blocks={sec.blocks} />; }
    else if (type) { title = KIND[at.slice(2)] || at.slice(2); main = <><p style={{ margin: '0 0 14px', maxWidth: 860, fontSize: 14.5, lineHeight: 1.55, color: 'var(--mid)' }}><Rich text={type.doc} /></p><div>{type.members.map((m) => <MemberRow key={m.name} m={m} owner={at.slice(2)} />)}</div></>; }
    else if (group) { const list = d.names.filter((e) => e.group === group); title = `${group}, ${list.length}`; main = <div>{list.map((e) => <EntryRow key={e.name} e={e} />)}</div>; }
  }

  return (
    <main style={{ ...GRID, gridTemplateColumns: '256px minmax(0,1fr)' }}>
      <Card>
        <div style={{ padding: 12, borderBottom: '1px solid var(--ln)' }}>
          <Input value={q} onChange={setQ} placeholder="Find a name or a word" label="Find in the docs" style={{ width: '100%', height: 32 }} />
        </div>
        <nav aria-label="Docs" style={{ flex: 1, minHeight: 0, overflow: 'auto', padding: '4px 8px 12px' }}>
          {groups.map(([name, items]) => (
            <div key={name}>
              <div style={{ padding: '14px 8px 6px', fontSize: 11.5, fontWeight: 600, color: 'var(--low)' }}>{name}</div>
              {items.map((it) => {
                const on = !word && at === it.id;
                return <button key={it.id} type="button" aria-current={on ? 'page' : undefined} onClick={() => { setQ(''); setAt(it.id); }}
                  style={{ display: 'flex', alignItems: 'center', width: '100%', height: 30, padding: '0 8px', border: 0, borderRadius: 6, background: on ? 'var(--rai)' : 'transparent', color: on ? 'var(--ink)' : 'var(--mid)', font: `${on ? 600 : 500} 13px/1 var(--font)`, textAlign: 'left' }}>
                  {it.title}<Grow />{it.count != null ? <span style={{ color: 'var(--low)', fontWeight: 500, fontSize: 12 }}>{it.count}</span> : null}
                </button>;
              })}
            </div>
          ))}
        </nav>
      </Card>
      <Card>
        <header style={{ flex: 'none', display: 'flex', alignItems: 'center', gap: 14, padding: '18px 28px 16px', borderBottom: '1px solid var(--ln)' }}>
          <h1 style={{ flex: 'none', maxWidth: '62%', margin: 0, fontSize: 34, lineHeight: 1.1, fontWeight: 650, letterSpacing: '-0.03em', whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>{title}</h1>
          <span role="status" style={{ flex: '1 1 0', minWidth: 0, fontSize: 12.5, lineHeight: 1.4, color: failed ? 'var(--dn)' : 'var(--mid)', textAlign: 'right' }}>
            {failed ? 'The page could not be copied.' : copied ? 'Copied. Paste it into Claude or another assistant and ask for a bot.' : 'The whole library as one page, for Claude or another assistant.'}
          </span>
          {copied ? <B2 h={40} icon="plus" onClick={() => go('bots/new')}>New bot</B2> : null}
          <B2 kind="main" h={40} icon={copied ? 'check' : 'copy'} onClick={() => void copy()}>Copy for AI</B2>
        </header>
        <div ref={body} style={{ flex: 1, minHeight: 0, overflow: 'auto', padding: '20px 28px 40px' }}>
          {lib.error ? <Note title="The library could not be read" tone="dn">{lib.error.message}</Note> : !d ? null : main}
        </div>
      </Card>
    </main>
  );
}
