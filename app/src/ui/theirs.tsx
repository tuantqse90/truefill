// Code from somewhere else is asked about before the app takes it: reading a bot's numbers already runs its file, with
// everything the person may do on this Mac. Once per file, while the app is open.
import { ClipboardEvent, DragEvent, ReactNode, useCallback, useRef, useState } from 'react';
import { Confirm } from './index';
import { THING } from './os';

export const THEIRS = `If somebody else wrote this file: Chord has not read it. It runs with full access to your ${THING}.`;

const asked = new Set<string>();
/** The person said yes to this file (`bots/…` or `indicators/…`). */
export const agreed = (file: string) => { asked.add(file); };

/** The last text copied or cut in an editor of the app: pasting it again brings nothing new. */
let ours = '';

/** An editor whose text is saved and run as it changes. `held.current` is the text before a paste nobody has answered yet:
 *  while it is not null, write nothing and run nothing. `box` goes around the editor, `ask` anywhere on the screen. */
export function usePasted(file: string, text: () => string | null, onAnswer: (before: string, run: boolean) => void) {
  const held = useRef<string | null>(null), [open, setOpen] = useState(false);
  const incoming = useCallback((e: ClipboardEvent | DragEvent) => {
    const now = text(), t = ('clipboardData' in e ? e.clipboardData : e.dataTransfer).getData('text/plain');
    // one word or number is no program; two lines, or a long one, can be
    if (now === null || held.current !== null || asked.has(file) || t === ours || (t.length <= 80 && !t.trim().includes('\n'))) return;
    held.current = now; setOpen(true);
  }, [file, text]);
  const copied = useCallback((e: ClipboardEvent) => { ours = e.clipboardData.getData('text/plain') || ours; }, []);
  const answer = (run: boolean) => {
    const before = held.current ?? '';
    held.current = null; setOpen(false);
    if (run) agreed(file);
    onAnswer(before, run);
  };
  const ask: ReactNode = open ? <Confirm title="Run the pasted code?" yes="Run it" bad={false} onNo={() => answer(false)} onYes={() => answer(true)}>{THEIRS}</Confirm> : null;
  return { held, ask, box: { onPasteCapture: incoming, onDropCapture: incoming, onCopy: copied, onCut: copied } };
}
