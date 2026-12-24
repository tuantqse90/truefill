// An error report the person reads before anybody else (#922). It is not a log with the private parts taken out: every line is one of the
// sentences below, and what goes into their gaps is a count, a time, a version, or a name from Truefill's own code. A step
// that does not fit is left out and counted. The words of an error are never in it, because they can hold a bot's code,
// a file's name or a figure; its kind and the place in our code are. `scripts/report_check.ts` puts made-up private words
// everywhere and looks for them in the text.
import type { Route } from '../router';

export type Facts = { version?: unknown; system?: unknown; system_version?: unknown; apple?: unknown; memory_gb?: unknown; free_gb?: unknown; bots?: unknown; paper?: unknown };

/** What an error is called, when it is one of these. Anything else is "another kind of error". */
const KINDS = ['TypeError', 'RangeError', 'ReferenceError', 'SyntaxError', 'URIError', 'Error', 'RpcError', 'NotFoundError', 'QuotaExceededError', 'SecurityError', 'AbortError', 'NetworkError'];
const ENDS = ['done', 'failed', 'cancelled'];
const SYSTEMS = ['macOS', 'Windows', 'Linux'];
/** The commands of the host by area (`cmd/mod.rs` `route`), and the codes its errors have (`ctx.rs` `Fail`). One that is new
 *  there and not here is left out and counted: that is the safe side. */
export const AREAS = ['app', 'job', 'settings', 'notify', 'market', 'ind', 'combine', 'bots', 'test', 'paper', 'publish', 'fill', 'live', 'quote', 'files', 'bring', 'update', 'report'];
export const CODES = ['bad_request', 'banned', 'bot', 'bridge', 'cancelled', 'crashed', 'failed', 'holds_secret', 'io', 'json', 'limited', 'maker', 'not_found', 'offline', 'own', 'publish', 'python', 'stale', 'timeout', 'venue'];

/** The last things a report tells: a day of work is not in it. */
export const MOST = 14;

const opened = Date.now();
let screens = new Set<string>(), left = 0;
let steps: { t: number; text: string }[] = [];

/** `bot/:file/report` is "bot report": the parts of the address that a person's own words can not be in. */
export const screenName = (path: string) => path.split('/').filter((p) => p && p[0] !== ':').join(' ') || 'chart';
export function know(routes: Route[]) { screens = new Set(routes.map((r) => screenName(r.path))); }

const command = (s: unknown): s is string => typeof s === 'string' && /^[a-z]+\.[a-z_]{2,20}$/.test(s) && AREAS.includes(s.split('.')[0]);
const code = (s: unknown): s is string => CODES.includes(s as string);
const kind = (e: unknown) => { const n = e instanceof Error ? e.name : ''; return KINDS.includes(n) ? n : 'another kind of error'; };

function step(text: string | null) {
  if (text === null) { left++; return; }
  // the same again (a venue that is asked every few seconds and does not answer) is one line with its last time
  const last = steps[steps.length - 1];
  if (last?.text === text) { last.t = Date.now(); return; }
  steps.push({ t: Date.now(), text });
  if (steps.length > MOST) steps = steps.slice(-MOST);
}
/** What the app did, for the last lines of a report. It stays in this window's memory and ends with it. */
export const did = {
  screen: (path: string) => { const n = screenName(path); step(screens.has(n) ? `opened the screen ${n}` : null); },
  started: (cmd: string) => step(command(cmd) ? `started ${cmd}` : null),
  ended: (cmd: string, how: string) => step(command(cmd) && ENDS.includes(how) ? `${cmd} ended: ${how}` : null),
  refused: (cmd: string, why: string) => step(command(cmd) && code(why) ? `${cmd} answered with an error: ${why}` : null),
  uncaught: (e: unknown) => { const w = places(e)[0]; step(`${kind(e)} that nothing caught${w ? `, in ${w}` : ''}`); },
};

/** The places in our own code an error came through, newest first: `Report-BcX12abc.js line 3, column 12001`. */
export function places(e: unknown): string[] {
  if (!(e instanceof Error) || typeof e.stack !== 'string') return [];
  // Chrome puts the error's words before the places, Safari does not: they are taken off first
  const at = e.message ? e.stack.split(e.message).join('') : e.stack, out: string[] = [];
  for (const m of at.matchAll(/\/(?:assets\/([A-Za-z]{2,24}-[A-Za-z0-9_-]{8}\.js)|src\/(?:[a-z]+\/)*([A-Za-z]{2,24}\.tsx?)(?:\?[\w=.&-]*)?):(\d{1,7})(?::(\d{1,7}))?/g)) {
    const p = `${m[1] || m[2]} line ${m[3]}${m[4] ? `, column ${m[4]}` : ''}`;
    if (out[out.length - 1] !== p) out.push(p);
    if (out.length === 4) break;
  }
  return out;
}

const two = (n: number) => String(n).padStart(2, '0');
// one clock for the text and the saved file's name: the person's own. It is not said how far from UTC it is, which would say where they are
const clock = (t: number) => { const d = new Date(t); return `${two(d.getHours())}:${two(d.getMinutes())}`; };
/** `2026-12-22-2114`, for the name of a saved report. */
export const stamp = (t: number) => { const d = new Date(t); return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}-${two(d.getHours())}${two(d.getMinutes())}`; };
const day = (t: number) => { const d = new Date(t); return `${d.getDate()} ${['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'][d.getMonth()]} ${d.getFullYear()}`; };
const long = (ms: number) => { const m = Math.max(0, Math.floor(ms / 60_000)); return m >= 60 ? `${Math.floor(m / 60)} h ${m % 60} min` : m === 1 ? '1 minute' : `${m} minutes`; };
const num = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v) && v >= 0 && v < 1e6;
const many = (n: number, one: string) => `${n} ${one}${n === 1 ? '' : 's'}`;

/** The whole text. `whole`: the window stopped, not one screen. */
export function write(error: unknown, whole: boolean, stopped: number, facts: Facts | null, now = Date.now()): string {
  const f = facts || {}, where = places(error), out: string[] = [];
  const mac: string[] = [], here = f.system === 'Windows' || f.system === 'Linux' ? 'computer' : 'Mac';
  if (typeof f.version === 'string' && /^\d{1,3}(\.\d{1,3}){2}$/.test(f.version)) {
    const sys = SYSTEMS.includes(f.system as string) ? `, ${f.system}${typeof f.system_version === 'string' && /^[\d.]{1,10}$/.test(f.system_version) ? ` ${f.system_version}` : ''}` : '';
    mac.push(`Truefill ${f.version}${f.system === 'macOS' ? ` on an ${f.apple === true ? 'Apple' : 'Intel'} chip` : ''}${sys}`);
  }
  const room = [num(f.memory_gb) ? `${Math.round(f.memory_gb)} GB of memory` : '', num(f.free_gb) ? `${Math.round(f.free_gb)} GB of disk free` : ''].filter(Boolean).join(', ');
  if (room) mac.push(room);
  out.push('Truefill error report', `Written on this ${here} on ${day(now)} at ${clock(now)}, its own time. Nothing has been sent.`, '',
    'What happened', `${whole ? 'The whole window stopped' : 'A screen stopped'} while it was drawn, at ${clock(stopped)}.`, `Truefill had been open for ${long(stopped - opened)}.`, `The kind of error: ${kind(error)}`, '',
    'Where', ...(where.length ? where.map((p, i) => (i ? `called from ${p}` : p)) : ['The error did not say']), '',
    `This ${here}`, ...(mac.length ? mac : ['Truefill could not ask it']), '');
  if (num(f.bots)) out.push('Bots, counted', `${many(Math.round(f.bots), 'bot file')}${num(f.paper) ? `, ${Math.round(f.paper)} running on paper` : ''}`, '');
  out.push('The last things Truefill did', ...(steps.length ? steps.map((s) => `${clock(s.t)}  ${s.text}`) : ['Nothing yet']), '');
  if (left) out.push('Left out', `${many(left, 'line')} that Truefill could not be sure about`, '');
  out.push('What you were doing (write here, or leave it empty)', '');
  return out.join('\n');
}

const enc = (s: string) => encodeURIComponent(s).replace(/[!'()*~]/g, (c) => '%' + c.charCodeAt(0).toString(16).toUpperCase());
/** The two ways out, both with the text in them and both waiting for the person to send. Null: too long for a link. */
export const mail = (text: string) => fits(`mailto:hello@getchord.xyz?subject=${enc('Truefill error report')}&body=${enc(text)}`);
export const issue = (text: string) => fits(`https://github.com/tuantqse90/truefill/issues/new?title=${enc('Error report')}&body=${enc('```\n' + text + '\n```')}`);
const fits = (url: string) => (url.length < 7800 ? url : null);

/** For the check only. */
export const forget = () => { steps = []; left = 0; };
