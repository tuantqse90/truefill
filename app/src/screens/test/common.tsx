// What the Test screens share: the shape of the host's answers (`test.*`), how a bot's numbers are written, the
// states every one of them has (a mistake in the bot, the host saying no), and writing numbers back into a bot file.
import { useEffect, useState } from 'react';
import { botPath, Market, VENUE } from '../../bot';
import { tfName } from '../../fmt';
import { RpcError, rpc } from '../../rpc';
import { onTheme, P } from '../../theme';
import { B2, baseOf, Card, Icon, IconName } from '../../ui';
import type { Far, Old } from '../fill/types';
import { HERE } from '../../ui/os';

export type Trade = { i: number; j: number; side: number; q: number; inp: number; out: number; net: number; gross: number; fee: number; fund: number; why: string; t_in: number; t_out: number; stop?: number | null; take?: number | null };
export type Brief = { net: number; n: number; dd: number; win: number; pf: number; sharpe: number; fees: number | null; fund: number | null };
/** One `Param` of a bot: the value a run used, the one in the file, the range it may take, where its literal sits. */
export type Num = { name: string; value: number; saved?: number; lo: number | null; hi: number | null; step: number | null; percent: boolean; whole: boolean; line?: number; col?: number; end?: number };
export type BotError = { type: string; message: string; file?: string | null; line?: number | null; function?: string | null; text?: string };
export type Failed = { error: BotError; printed?: string | null; file: string };
type Side = { n: number; win: number; avg: number; net: number };
export type Check = { key: 'unseen' | 'hold' | 'trades' | 'fill'; label: string; ok: boolean | null; value: number | null; /** true fill only: a check of this bot at these numbers is kept */ made?: boolean; /** unseen only: why the bot stopped when those days ran alone */ stopped?: string;
  /** true fill only: the kept check was made by a Truefill that priced the venue another way, so it is not counted (#879) */ old?: Old;
  /** true fill only: the price limit it was made with, the trades it looked at and those left out of it, and what it says without the trades filled far away */ limit_bps?: number; trades?: number; left_out?: number; far?: Far;
  /** true fill only: under its limit fewer than half of the trades were made, so it is not counted */ few?: boolean;
  /** true fill only: it was made with another deposit, leverage, fee or funding than this test, so it is not counted */ account?: boolean };
/** The answer of `test.run` / `test.get`: one bot on one market over one range. */
export type Test = {
  /** none in a test saved before 0.1.4 */ rev?: number;
  id?: string; bot: { file: string; name: string }; market: Market; params: Record<string, number>; numbers: Num[]; cap: number; fee: number; lev?: number; funding?: boolean;
  i0: number; i1: number; split: number; t0: number; t1: number; t_split: number | null; step: number; days: number; span: { all: number; search: number; unseen: number };
  data: { bars: number; first: number; last: number }; times: number[];
  /** `orders`: what became of every order the bot asked for. `note`: the library's sentence beside the figures (why there is no trade, or that
   *  orders did nothing which there was money for). A test saved before 0.1.6 has neither. */
  all: Brief & { eq: number[]; dn: number[]; trades: Trade[]; orders?: { asked: number; held: number; room: number; unpaid: number }; note?: string | null }; ret: number; search: Brief | null; unseen: Brief | null; hold: number[]; hold_net: number;
  months: { t: number; start: number; end: number; ret: number }[]; money: { gross: number; fees: number; fund: number; net: number }; sides: { long: Side; short: Side };
  checks: Check[]; score: number; of: number; t: number; error?: undefined;
  /** Numbers being tried (`seen`): this many days at the end are in no figure here, and the range asked for ends at `t_end`. */
  kept?: number; t_end?: number;
  /** Orders larger than the balance at this leverage, and when a loss took the whole balance (a test saved by 0.1.1 has neither). */
  larger?: { n: number; most: number } | null; gone?: number | null;
  /** The Sharpe ratio this test was saved with, when 0.1.4 works out another one from the same account. */
  sharpe_was?: number;
  /** Yearly volatilities the bot reads whose figure is another since its last test (0.1.4, off 1h only). */
  yearly?: string[];
  /** Orders of a dollar or less while the bot had more than $100: a plain number was meant as a share. */
  tiny?: number | null;
  /** Trades whose last bar reached the stop and the take, and what they would have made more with the take first. */
  both?: { n: number; more: number } | null;
  /** Splits of a stock in these candles, the first at `t`, and the trades held over one. `sure` is false where it may be one. */
  stock_split?: { n: number; t: number; times: number; sure: boolean; trades: number } | null;
};

export const isFailed = (x: unknown): x is Failed => !!x && typeof x === 'object' && !!(x as Failed).error;

/** "SOL H1, Lighter" */
export const marketName = (m: Market) => `${baseOf(m.symbol)} ${tfName(m.tf)}, ${VENUE[m.venue] || m.venue}`;
/** "hist_vol now reads 2x lower on H4": what the yearly volatilities of a bot do since 0.1.4 on this timeframe. */
export const yearlyText = (names: string[], step: number, m: Market) => {
  const k = Math.sqrt(step / 3_600_000), x = k > 1 ? k : 1 / k;
  return `${names.join(' and ')} now ${names.length > 1 ? 'read' : 'reads'} ${+x.toFixed(1)}x ${k > 1 ? 'lower' : 'higher'} on ${tfName(m.tf)}`;
};
/** A stock split in the candles, or a rebase of a contract on a company not listed yet, in a line over the curve. */
export const splitLine = (s: { sure: boolean; trades: number }, on: string) => !s.sure ? `Maybe a stock split or rebase on ${on}. If so, this result is wrong`
  : s.trades ? `Stock split or rebase on ${on}, counted as a price move: this result is wrong` : `Stock split or rebase on ${on}: the indicators of this test read it as a price move`;
/** What it did to the result, for the line's tooltip. */
export const splitText = (s: { n: number; times: number; sure: boolean; trades: number }) => {
  const x = +s.times.toFixed(1), first = s.sure ? `The price changed about ${x} times.` : `The price changed about ${x} times at once. It may be a split or rebase, or a real move: check the date.`;
  return `${first} A venue changes the size of a position with it, so it makes no profit or loss there. These candles are the plain prices, so the test counts the jump as one${s.trades ? `, in ${s.trades === 1 ? '1 trade' : `${s.trades.toLocaleString('en-US')} trades`}` : ''}.${s.n > 1 ? ` ${s.n} such jumps are in these candles.` : ''} Test the days before or after it.`;
};
/** A parameter's name as a label: "fast" -> "Fast", "take_profit" -> "Take profit". */
export const paramName = (s: string) => { const t = s.replace(/_/g, ' '); return t.charAt(0).toUpperCase() + t.slice(1); };
const trim = (x: number, d = 6) => String(+x.toFixed(d));
/** A parameter's value as text: 15, 2.5, "2.0%" for a share. */
export const numText = (v: number, n?: { percent?: boolean; whole?: boolean }) => {
  if (!n?.percent) return trim(v, 4);
  const p = v * 100;
  return (Math.abs(p * 10 - Math.round(p * 10)) < 1e-7 ? p.toFixed(1) : trim(p, 3)) + '%';
};
/** A stretch in whole days: 387.5 -> "388 days". Under a day in hours, under an hour in minutes. */
export const daysText = (d: number) => {
  const [n, unit]: [number, string] = d > 0.98 ? [Math.round(d), 'day'] : d * 24 >= 1 ? [Math.round(d * 24), 'hour'] : [Math.round(d * 1440), 'minute'];
  return `${n.toLocaleString('en-US')} ${unit}${n === 1 ? '' : 's'}`;
};
/** The values of some parameters in one line: "15 / 140". */
export const pairText = (names: string[], values: Record<string, number>, info: Num[]) => names.map((k) => numText(values[k], info.find((n) => n.name === k))).join(' / ');

/** Repaint a component when the theme changes (for colours worked out from the palette, not CSS variables). */
export function useTheme() {
  const [, bump] = useState(0);
  useEffect(() => onTheme(() => bump((n) => n + 1)), []);
  return P();
}

/** True when the person asked their system for less motion. */
export const calm = () => typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;

/**
 * Write new values of a bot's numbers into its file: each `Param(…)` literal is replaced where `bots.read` says it
 * sits. Returns how many changed.
 */
export async function writeNumbers(file: string, values: Record<string, number>): Promise<number> {
  const { code, about } = await rpc<{ code: string; about: { bots: { params: Num[] }[] } }>('bots.read', { file });
  const ps = about.bots[0]?.params || [];
  const todo = ps.filter((p) => values[p.name] !== undefined && p.line && p.col !== undefined && p.end !== undefined && Math.abs(values[p.name] - p.value) > 1e-12)
    .sort((a, b) => b.line! - a.line! || b.col! - a.col!);
  if (!todo.length) return 0;
  // the positions are counted in bytes (Python's parser): cut the line as bytes, so a letter outside ASCII before the number does not shift it
  const enc = new TextEncoder(), dec = new TextDecoder(), lines = code.split('\n');
  for (const p of todo) {
    const b = enc.encode(lines[p.line! - 1]), v = values[p.name];
    const text = p.percent ? `"${trim(v * 100)}%"` : p.whole ? String(Math.round(v)) : trim(v);
    lines[p.line! - 1] = dec.decode(b.slice(0, p.col)) + text + dec.decode(b.slice(p.end));
  }
  await rpc('bots.write', { file, code: lines.join('\n') });
  return todo.length;
}

const centre = { flex: 1, minHeight: 0, display: 'grid', placeItems: 'center', padding: 24 } as const;

/** One message in the middle of the screen's panel: what happened, in plain words, with the button that fixes it. */
export function Say({ icon, tone, title, children, actions }: { icon?: IconName; tone?: 'dn'; title: string; children?: React.ReactNode; actions?: React.ReactNode }) {
  return (
    <main style={{ flex: 1, minHeight: 0, display: 'flex', padding: 8, boxSizing: 'border-box' }}>
      <Card style={{ flex: 1 }}>
        <div style={centre}>
          <div style={{ maxWidth: 560, display: 'flex', flexDirection: 'column', alignItems: 'center', gap: 10, textAlign: 'center' }}>
            {icon ? <span style={{ width: 40, height: 40, borderRadius: 11, display: 'grid', placeItems: 'center', background: tone === 'dn' ? 'var(--dn)' : 'var(--rai)', color: tone === 'dn' ? 'var(--inkon)' : 'var(--mid)' }}><Icon n={icon} s={20} /></span> : null}
            <div style={{ fontSize: 22, fontWeight: 650, letterSpacing: '-.02em' }}>{title}</div>
            {children ? <div className="sel" style={{ fontSize: 13.5, color: 'var(--mid)', lineHeight: 1.5, overflowWrap: 'anywhere' }}>{children}</div> : null}
            {actions ? <div style={{ display: 'flex', gap: 8, marginTop: 8 }}>{actions}</div> : null}
          </div>
        </div>
      </Card>
    </main>
  );
}

/** The bot itself went wrong (its code raised, or it ran out of time): say what and where, and open the code. */
export function BotTrouble({ file, error, printed, more }: { file: string; error: BotError; printed?: string | null; more?: React.ReactNode }) {
  const where = error.line ? `Line ${error.line}${error.function && error.function !== '<module>' ? `, in ${error.function}` : ''}` : null;
  return (
    <Say icon="warn" tone="dn" title={error.type === 'Timeout' ? `${file} took too long` : `${file} did not run`} actions={<><B2 kind="ink" icon="code" to={botPath(file, 'code')}>Open the code</B2>{more}</>}>
      <div style={{ color: 'var(--ink)', fontWeight: 600 }}>{error.type}: {error.message}</div>
      {where ? <div style={{ marginTop: 4 }}>{where}</div> : null}
      {error.text ? <pre style={{ margin: '10px 0 0', padding: '8px 12px', borderRadius: 8, background: 'var(--well)', color: 'var(--ink)', font: '12.5px/1.5 var(--mono)', textAlign: 'left', whiteSpace: 'pre-wrap' }}>{error.text.trim()}</pre> : null}
      {printed && printed.trim() ? <pre style={{ margin: '10px 0 0', padding: '8px 12px', borderRadius: 8, background: 'var(--well)', color: 'var(--mid)', font: '12px/1.5 var(--mono)', textAlign: 'left', whiteSpace: 'pre-wrap', maxHeight: 120, overflow: 'auto' }}>{printed.trim().slice(-1200)}</pre> : null}
    </Say>
  );
}

/** The host could not do it: no such bot, no bars for the market, an old test whose bars changed. */
export function Problem({ file, error, again }: { file: string; error: RpcError; again?: () => void }) {
  const m = error.message || '';
  if (error.code === 'not_found' && /not on this (Mac|computer)/.test(m)) return <Say icon="db" title={`This market has no bars on ${HERE} yet`} actions={<B2 kind="ink" icon="down2" to="data/add">Get the data</B2>}>The bot is tested on bars kept on {HERE}. Download them once, or pick another market in the bar above.</Say>;
  if (error.code === 'not_found' && /no bot file/.test(m)) return <Say icon="bot" title={`There is no bot called ${file}`} actions={<B2 kind="ink" to="bots">All bots</B2>} />;
  if (error.code === 'not_found') return <Say icon="warn" title="That saved test is gone" actions={<B2 kind="ink" to={botPath(file, 'report')}>Test it again</B2>} />;
  if (error.code === 'stale') return <Say icon="warn" title="The bars changed since this test ran" actions={<B2 kind="ink" icon="play" to={botPath(file, 'report')}>Test it again</B2>}>{m}</Say>;
  return <Say icon="warn" tone="dn" title="That did not work" actions={again ? <B2 kind="ink" onClick={again}>Try again</B2> : undefined}>{m.charAt(0).toUpperCase() + m.slice(1)}</Say>;
}
