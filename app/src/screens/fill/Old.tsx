// A saved result made by a Truefill that priced its venue another way (#879): one plain sentence, the same on the True
// fill screen, in the Report's check and beside a quoting test, and a way to run it again.
import { VENUE } from '../../bot';
import { B2, Card } from '../../ui';
import { Old } from './types';

/** "Made by Truefill 0.1.3 or older. Truefill 0.1.4 prices Kuru another way, so this is not today's figure." */
export const oldSaid = (o: Old, venue: string) =>
  `Made by Truefill ${o.made_by ?? '0.1.3 or older'}. ` + (
    o.apart === 'rule' ? `If the two sides of the order book stood far apart, its rule quoted on. Since ${o.since} it takes its quotes back there, so a new test can give another result.`
    : o.apart === 'bot' ? `Its profit was taken at the middle of the order book, also while its two sides stood far apart. Since ${o.since} the last price counts there. The bot keeps its quotes, unless it decides by self.pnl.`
    : o.stop || o.turn != null ? `${o.stop ? `Its stops went off as soon as the best price in the book got there, not at the first trade at their level.${o.turn ? ' And when the bot turned around, its close and its open were each given the best price of the same book.' : ''}`
      : o.turn ? 'The bot turned around, and its close and its open were each given the best price of the same order book.'
      : 'This check does not hold all of its trades, so Truefill cannot tell whether the bot turned around and took the best price of one order book twice.'} This figure can be too good. Run it again.`
    : `Truefill ${o.since} prices ${VENUE[venue] || venue} another way, so this is not today's figure.`);

/** Recordings that are damaged somewhere, or whose events this Truefill does not know: said where their figures would stand, never shown as empty. */
export const unreadSaid = (files: string[]) =>
  `This version can't read all of ${files.length === 1 ? 'this recording' : 'these recordings'}: ${files.join(', ')}. What it can't read is left out here. A newer Truefill may have made ${files.length === 1 ? 'it, or the file is damaged' : 'them, or the files are damaged'}.`;
export function UnreadNote({ files }: { files?: string[] }) {
  return files?.length ? <Card style={{ padding: '12px 16px', flex: 'none', fontSize: 12.5, lineHeight: 1.5, color: 'var(--tr)' }}>{unreadSaid(files)}</Card> : null;
}

/** The sentence over the result it is about; `onAgain` adds the button that runs it again. */
export function OldNote({ old, venue, onAgain, busy }: { old: Old; venue: string; onAgain?: () => void; busy?: boolean }) {
  return (
    <Card style={{ padding: '12px 16px', gap: 10, flex: 'none' }}>
      <div title={old.what} style={{ fontSize: 12.5, lineHeight: 1.5, color: 'var(--tr)' }}>{oldSaid(old, venue)}</div>
      {onAgain ? <B2 kind="main" icon="layers" onClick={onAgain} disabled={busy}>Run it again</B2> : null}
    </Card>
  );
}
