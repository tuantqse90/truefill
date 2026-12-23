// What the Python library says about itself (`bots.api`, read off the library by the host): every name a bot may
// type, what it takes and what it gives back, and the pages of the guide. The editor suggests from it and the Docs
// screen shows it; nothing about the library is written in the screens.
import { useEffect, useState } from 'react';
import { rpc } from '../rpc';

export type Prm = { name: string; label: string; default: string; min?: string; max?: string; choices?: string[] };
/** A name `from truefill import …` can name. */
export type Entry = {
  name: string; kind: 'class' | 'function' | 'rule' | 'indicator'; group: string; title?: string; sig: string; doc: string; more?: string;
  params?: Prm[]; returns?: string | null; lines?: string[]; direction?: boolean;
  /** False: a bot is refused it (it redraws old bars). */
  bot: boolean;
  /** False: a drawing for the chart, in a bot it has neither a figure nor a direction. */
  figure?: boolean;
  /** Sentences the library adds: which line is its figure, how its direction is read, where its rules start. */
  notes?: string[];
};
/** What follows a dot. `write` is the line a person starts it with when it is theirs to write (`def on_bar(self, bar):`). */
export type Member = { name: string; kind: 'method' | 'property' | 'attribute'; sig?: string; doc: string; more?: string; returns?: string | null; write?: string };
export type Block = { p: string } | { list: string[] } | { code: string; run?: boolean; maker?: boolean };
export type Section = { id: string; title: string; blocks: Block[] };
export type Library = { version: string; guide: Section[]; names: Entry[]; types: Record<string, { doc: string; members: Member[] }>; /** The types in the order to read them. */ order: string[] };

let held: Library | null = null, asked: Promise<Library> | null = null;

/** The library's description, asked once for the whole app. Null until it has arrived (or when Python can not be run). */
export function useLibrary(): Library | null {
  const [lib, setLib] = useState<Library | null>(held);
  useEffect(() => {
    if (held) return;
    let live = true;
    (asked ||= rpc<Library>('bots.api')).then((x) => { held = x; if (live) setLib(x); }, () => { asked = null; });
    return () => { live = false; };
  }, []);
  return lib;
}
