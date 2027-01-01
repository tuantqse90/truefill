// Your files: the folder everything is in, one zip of the person's own work, and what is on this Mac with its size.
import { ReactNode, useState } from 'react';
import { bytes } from '../../fmt';
import { rpc, useRpc } from '../../rpc';
import { B2, Card } from '../../ui';
import { Local, many } from './api';
import { BigRow, CARD, Page, Ttl } from './parts';
import { FILES, HERE } from '../../ui/os';

const Open = ({ to }: { to: string }) => <B2 kind="ghost" to={to}>Open</B2>;
const Said = ({ children }: { children: ReactNode }) => <div role="alert" style={{ padding: '0 20px 16px', fontSize: 13.5, color: 'var(--dn)' }}>{children}</div>;

export default function Files() {
  const local = useRpc<Local>('files.local'), l = local.data;
  const [err, setErr] = useState<string | null>(null);
  const [zip, setZip] = useState<{ path: string; name: string; files: number; bytes: number } | null>(null), [packing, setPacking] = useState(false);
  const folder = async (path?: string) => { try { setErr(null); await rpc('files.open_folder', path ? { path } : {}); } catch (e: any) { setErr(e?.message || 'The folder could not be opened.'); } };
  const exportAll = async () => {
    setPacking(true); setErr(null);
    try { setZip(await rpc('files.export')); } catch (e: any) { setErr(e?.message || 'The export could not be made.'); } finally { setPacking(false); }
  };
  return (
    <Page on="Your files">
      <div style={{ flex: 1, minHeight: 0, display: 'grid', gridTemplateColumns: 'minmax(0,1fr) minmax(0,1fr)', alignItems: 'start', gap: 8 }}>
        <Card style={CARD}>
          <Ttl>Yours to take</Ttl>
          <BigRow first icon="fold" title="Every file" sub="Bots, tests and data in one folder" right={<B2 onClick={() => void folder()}>Open in {FILES}</B2>} />
          <BigRow icon="down2" title="Export everything" sub={zip ? <span className="sel" title={zip.path}>{zip.name}, {many(zip.files, 'file')}, {bytes(zip.bytes)}</span>
            : <span title="Imported candles and most recordings can not be loaded again. To move to another computer, copy the whole folder.">Bots, tests and journal, without candles and recordings</span>}
            right={zip ? <B2 onClick={() => void folder(zip.path)}>Show in {FILES}</B2> : <B2 disabled={packing} onClick={() => void exportAll()}>Export</B2>} />
          {err ? <Said>{err}</Said> : null}
        </Card>
        <Card style={CARD}>
          <Ttl>On {HERE}</Ttl>
          <BigRow first icon="bot" title="Bots" sub={l ? `${many(l.bots.files, 'file')}, ${bytes(l.bots.bytes)}` : ' '} right={<Open to="bots" />} />
          <BigRow icon="chart" title="Results" sub={l ? `${many(l.tests.count, 'test')}, ${bytes(l.tests.bytes)}` : ' '} />
          <BigRow icon="play" title="On paper" sub={l ? many(l.paper.count, 'bot') : ' '} right={<Open to="paper" />} />
          <BigRow icon="db" title="Market data" sub={l ? `${many(l.data.markets, 'market')}, ${bytes(l.data.bytes)}` : ' '} right={<Open to="data" />} />
          {l?.recordings?.bytes ? <BigRow icon="layers" title="Order book recordings" sub={bytes(l.recordings.bytes)} right={<Open to="data" />} /> : null}
          {local.error ? <Said>{local.error.message}</Said> : null}
        </Card>
      </div>
    </Page>
  );
}
