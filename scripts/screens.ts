#!/usr/bin/env bun
// Every screen of the window, opened in headless Chrome, in both themes, on a new data folder with no network.
//
//   bun scripts/screens.ts [folder for the screenshots]        (from packages/truefill; default target/screens)
//         --keep           keep the data folder and the logs (their place is printed)
//         --only <text>    only the routes whose path holds the text
//
// What it starts, and stops again whatever happens (by the processes it spawned, nothing else):
// 1. `cargo build` of the bridge and of `crates/host/examples/screens_seed.rs`, which writes into a new data folder the
//    self-check's order-book recording and maker bot (`lean.py`) and a paper bot holding a Lighter position (no
//    network: its venue is the sample market on a clock of its own).
// 2. The bridge on that folder, with every venue out of reach: the venues' HTTP client goes through a proxy of this
//    script that refuses every connection, so a call fails at once with the host's `offline` answer (the live book's
//    WebSocket is not proxied: online it may connect, offline it fails; neither is a fault). Through the
//    bridge: a test of the starter bot, a quote test with the rule and one with the maker bot.
// 3. The screens' Vite server (this process, the app's own vite.config.ts) pointed at the bridge.
// 4. Headless Chrome (Chrome, Chromium or Edge; CHROME_PATH names another), driven over its DevTools protocol.
//
// The routes are read from app/src/app.tsx when it runs: a new screen is opened without a change here, and a route
// with a part like `:id` must have its seeded value in DETAIL below or the run fails. First launch is checked once (it
// opens Set up, Skip goes on to the chart), then every route in the dark theme and again in the light one.
//
// A route fails on: an uncaught exception or promise rejection, a console error, a request to the bridge or the Vite
// server that failed or answered >= 400, an answer of the host with an error that is not a venue's (a venue out of
// reach, banned or limiting is what this run sets up; the screen must still draw), an empty main area, the window's
// own error texts, Vite's error overlay, a reload nobody asked for, a text it must show (WANT below), or words and buttons
// cut off and drawings left empty in the smallest window the app allows (each screen is looked at there too, `-smallest.png`). Nothing is
// ever clicked but Set up's Skip; a call that would open the person's browser (`app.open`, the hand-off to Chord) is
// refused inside the page and fails the run.
//
// Exit code 0 only when every route passed in both themes.

import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import type { Subprocess } from 'bun';
import { HAVE } from '../app/src/ui/coins';

const PKG = resolve(import.meta.dir, '..');
const APP = join(PKG, 'app');
const WIN = process.platform === 'win32';
const T0 = performance.now();
const secs = () => ((performance.now() - T0) / 1000).toFixed(1);
const say = (s: string) => console.log(`[${secs().padStart(6)} s] ${s}`);
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const THEMES = ['dark', 'light'] as const;
type Theme = (typeof THEMES)[number];

// ---- the rules of a pass

/** Error codes of the host that mean a venue did not answer: what this run sets up, so not a screen's fault. */
const VENUE_CODES = new Set(['offline', 'banned', 'limited', 'venue']);
/** Calls the frame makes on its own (top bar, footer, the venue lists at start): a screen is drawn without waiting for them. */
const BACKGROUND = new Set(['app.events', 'notify.list', 'market.list', 'market.venues', 'market.held', 'update.state', 'app.state']);
/** Texts of the window that mean a screen did not draw. */
const BROKEN = ['There is no such screen', 'Truefill could not start', 'Truefill hit a fault'];
/** Answers of the host with an error code a screen branches on: [command, code, why that is no fault]. */
const EXPECTED: [string, string, string][] = [
  ['bots.try', 'maker', 'the Code screen learns from it that a file is a maker bot, and says so'],
];
/** Routes that move on by design in this run: [path, where to, why]. */
const MOVES: [string, string, string][] = [];

type Seeded = { paper: string; paperFile: string; maker: string; onBook: string; tape: { venue: string; symbol: string }; quoteRule: string; quoteBot: string; ind: string; tests: [string, string]; lists: [string, string] };

/** Whether the app offers Bring trades (`app/src/screens/bring/index.ts`): off, it has no route. */
const BRING = /export const BRING: boolean = true;/.test(readFileSync(join(APP, 'src', 'screens', 'bring', 'index.ts'), 'utf8'));

/** The routes with a part like `:id`, and the paths they are opened at with what was seeded. */
const DETAIL = (s: Seeded): Record<string, string[]> => ({
  // the starter bot (tested), and the maker bot: its Code screen has the same tabs
  'bot/:file/code': ['bot/ma_cross.py/code', `bot/${s.maker}/code`],
  'bot/:file/report': ['bot/ma_cross.py/report', `bot/${s.maker}/report`],
  'bot/:file/replay': ['bot/ma_cross.py/replay', `bot/${s.maker}/replay`],
  'bot/:file/optimise': ['bot/ma_cross.py/optimise', `bot/${s.maker}/optimise`],
  'bot/:file/fill': ['bot/ma_cross.py/fill', `bot/${s.maker}/fill`, `bot/${s.onBook}/fill`],
  'bot/:file/paper': ['bot/ma_cross.py/paper', `bot/${s.maker}/paper`],
  'paper/:id': [`paper/${s.paper}`],
  'quote/:id': [`quote/${s.quoteRule}`, `quote/${s.quoteBot}`],
  'ind/:id': [`ind/${s.ind}`],
  // a list just dropped, and one with prices
  ...(BRING ? { 'bring/:id': s.lists.map((id) => `bring/${id}`), 'bring/:id/beside': [`bring/${s.lists[0]}/beside?choose=1`, `bring/${s.lists[1]}/beside?test=${s.tests[0]}`] } : {}),
  'data/gap/:venue/:symbol/:tf': ['data/gap/lighter/SOL/1h'],
});

/** Texts a screen must show with what was seeded. */
const WANT = (s: Seeded): [string, string, string][] => [
  ['quote', `Lean, ${s.maker}`, 'Market making lists the maker bot'],
  [`quote/${s.quoteBot}`, 'Lean', 'a maker bot run names its bot'],
  [`bot/${s.maker}/code`, 'A maker bot: Market making tests it', 'the Code screen knows a maker bot'],
  [`bot/${s.maker}/paper`, 'is a maker bot: Market making runs it on paper', 'Run on paper says what a maker bot file is'],
  ['', 'Lean', "the chart's Navigator names the maker bot by its class"],
  ['bot/ma_cross.py/code', 'Run on paper', 'a bot goes on paper from its code'],
  ['bot/ma_cross.py/report', 'Run on paper', 'a bot goes on paper from its report, with no order book recorded'],
  [`bot/${s.onBook}/fill`, 'Worst moment', 'True fill draws the recorded book and what an order costs on it'],
  ['docs', 'A maker bot', 'Docs has the maker bot section'],
  [`compare?a=${s.tests[0]}&b=${s.tests[1]}`, 'Profit factor', 'Compare puts two tests side by side'],
  ['paper', 'BuyAndHold', 'the paper account lists the paper bot'],
  ...(BRING ? [
    ['bring', 'Drop the list of trades here', 'Bring trades takes a file'],
    [`bring/${s.lists[0]}`, '2 trades', 'a dropped list says what was read from it'],
    [`bring/${s.lists[1]}`, 'What a real fill leaves', 'a priced list opens on what is left'],
    [`bring/${s.lists[1]}/beside?test=${s.tests[0]}`, 'The same for', 'a list is laid beside a saved test'],
  ] as [string, string, string][] : []),
  ['files', 'Export everything', 'Your files offers the zip of the work of the person'],
  [`paper/${s.paper}`, 'Place it yourself in Chord', 'a paper bot holding a Lighter position offers the hand-off'],
];

/** The smallest window the app allows (tauri.conf.json), where every screen is looked at once more. */
const SMALLEST = JSON.parse(readFileSync(join(APP, 'src-tauri', 'tauri.conf.json'), 'utf8')).app.windows[0] as { minWidth: number; minHeight: number };

/** In the page: words and controls that reach past the box that cuts them, with nothing there to scroll. A text that ends in
 * "..." by design (text-overflow) is no fault, nor is what a person can scroll to. And a drawing of one colour only: a
 * chart that gave up for want of room (the Report's curve once did) has no word that could be cut. */
const CUT = `(() => {
  const out = [], W = innerWidth, seen = new Set();
  const name = (e) => (e.getAttribute('aria-label') || e.innerText || e.getAttribute('title') || e.tagName).replace(/\\s+/g, ' ').trim().slice(0, 48);
  for (const e of document.querySelectorAll('body *')) {
    const st = getComputedStyle(e);
    if (st.visibility === 'hidden' || +st.opacity === 0) continue;
    const boxes = [];
    if (e.matches('button, a[href], input, select, textarea')) boxes.push(e.getBoundingClientRect());
    for (const n of e.childNodes) if (n.nodeType === 3 && n.textContent.trim()) { const g = document.createRange(); g.selectNodeContents(n); boxes.push(...g.getClientRects()); }
    for (const b of boxes) {
      if (b.width < 2 || b.height < 2) continue;
      let over = Math.max(b.right - W, -b.left), by = 'the window';
      for (let a = e; a && a !== document.documentElement; a = a.parentElement) {
        const s = getComputedStyle(a);
        if (s.textOverflow === 'ellipsis' && s.overflowX !== 'visible') { over = 0; break; }
        if (s.overflowX === 'visible') continue;
        if (a !== e && (s.overflowX === 'auto' || s.overflowX === 'scroll')) { over = 0; break; }
        const c = a.getBoundingClientRect(), o = Math.max(b.right - c.right, c.left - b.left);
        if (a !== e && o > over) { over = o; by = 'its card'; }
      }
      if (over > 1.5 && !seen.has(name(e))) { seen.add(name(e)); out.push('"' + name(e) + '" is cut by ' + Math.round(over) + ' px at the edge of ' + by); }
    }
  }
  for (const c of document.querySelectorAll('canvas')) {
    const b = c.getBoundingClientRect();
    if (b.width < 120 || b.height < 60 || !c.width || !c.height) continue;
    const px = new Uint32Array(c.getContext('2d').getImageData(0, 0, c.width, c.height).data.buffer);
    let same = true;
    for (let i = 1; same && i < px.length; i += 3) same = px[i] === px[0];
    if (same) out.push('the drawing "' + (c.getAttribute('aria-label') || 'with no name') + '" is empty');
  }
  return out;
})()`;

// ---- arguments

const argv = process.argv.slice(2);
const flag = (n: string) => { const i = argv.indexOf(n); if (i < 0) return false; argv.splice(i, 1); return true; };
const opt = (n: string) => { const i = argv.indexOf(n); if (i < 0) return null; const v = argv[i + 1] ?? null; argv.splice(i, 2); return v; };
const KEEP = flag('--keep');
const ONLY = opt('--only');
const SHOTS = resolve(argv[0] || join(PKG, 'target', 'screens'));

// ---- what this run started, stopped in `cleanup` whatever happens

const started: { name: string; proc: Subprocess }[] = [];
let vite: { close: () => Promise<void> } | null = null;
let refuser: { stop: (closeActive?: boolean) => void } | null = null;
let cdp: CDP | null = null;
let tmp = '';
let cleaning: Promise<void> | null = null;

/** Stop everything this run started. Called again (a signal while it runs), it waits for the same work. */
function cleanup(): Promise<void> { return (cleaning ??= stopAll()); }

async function stopAll() {
  if (cdp) { await Promise.race([cdp.send('Browser.close').catch(() => {}), sleep(2000)]); cdp.close(); }
  // Chrome first (it was started last), then the bridge: nothing is asked of a process that is gone
  for (const { proc } of started.reverse()) {
    if (proc.exitCode !== null || proc.signalCode !== null) continue;
    proc.kill('SIGTERM');
    const gone = await Promise.race([proc.exited.then(() => true), sleep(5000).then(() => false)]);
    if (!gone) { proc.kill('SIGKILL'); await Promise.race([proc.exited, sleep(2000)]); }
  }
  // Vite's close waits for every open connection: it is given a few seconds, then left to the exit
  if (vite) await Promise.race([vite.close().catch(() => {}), sleep(3000)]);
  refuser?.stop(true);
  if (tmp && !KEEP) rmSync(tmp, { recursive: true, force: true });
}
for (const [sig, code] of [['SIGINT', 130], ['SIGTERM', 143]] as const) process.on(sig, () => { void cleanup().then(() => process.exit(code)); });

class Stop extends Error {}

function spawn(name: string, cmd: string[], env: Record<string, string | undefined>, log?: string): Subprocess {
  const out = log ? Bun.file(`${log}.out`) : 'inherit', err = log ? Bun.file(`${log}.err`) : 'inherit';
  const proc = Bun.spawn(cmd, { cwd: PKG, env: env as Record<string, string>, stdout: out, stderr: err, stdin: 'ignore' });
  started.push({ name, proc });
  return proc;
}

async function runToEnd(name: string, cmd: string[], env = process.env, quiet = false): Promise<string> {
  const proc = Bun.spawn(cmd, { cwd: PKG, env: env as Record<string, string>, stdout: 'pipe', stderr: quiet ? 'pipe' : 'inherit', stdin: 'ignore' });
  started.push({ name, proc });
  const [out, err] = await Promise.all([new Response(proc.stdout).text(), quiet ? new Response(proc.stderr as ReadableStream).text() : Promise.resolve('')]);
  const code = await proc.exited;
  if (code !== 0) throw new Stop(`${name} failed (exit ${code})${err ? `:\n${err.trim().split('\n').slice(-20).join('\n')}` : ''}`);
  return out;
}

async function freePort(lo: number, hi: number, skip: number[] = []): Promise<number> {
  for (let p = lo; p <= hi; p++) {
    if (skip.includes(p)) continue;
    try { const s = Bun.listen({ hostname: '127.0.0.1', port: p, socket: { data() {} } }); s.stop(true); return p; } catch { /* taken */ }
  }
  throw new Stop(`no free port between ${lo} and ${hi}`);
}

async function until<T>(what: string, ms: number, f: () => Promise<T | null | undefined | false>): Promise<T> {
  const end = performance.now() + ms;
  let last: unknown = null;
  while (performance.now() < end) {
    try { const v = await f(); if (v) return v; } catch (e) { last = e; }
    await sleep(150);
  }
  throw new Stop(`${what}: no answer in ${Math.round(ms / 1000)} s${last ? ` (${(last as Error).message})` : ''}`);
}

function findChrome(): string | null {
  const named = process.env.CHROME_PATH || process.env.CHROME;
  if (named) return existsSync(named) ? named : null;
  const c: string[] = [];
  if (process.platform === 'darwin') {
    for (const base of ['/Applications', join(homedir(), 'Applications')]) {
      for (const app of ['Google Chrome', 'Chromium', 'Google Chrome Canary', 'Microsoft Edge', 'Brave Browser']) c.push(join(base, `${app}.app`, 'Contents', 'MacOS', app));
    }
  } else if (WIN) {
    for (const base of [process.env.ProgramFiles, process.env['ProgramFiles(x86)'], process.env.LOCALAPPDATA]) {
      if (base) c.push(join(base, 'Google', 'Chrome', 'Application', 'chrome.exe'), join(base, 'Chromium', 'Application', 'chrome.exe'), join(base, 'Microsoft', 'Edge', 'Application', 'msedge.exe'));
    }
  } else {
    for (const n of ['google-chrome', 'google-chrome-stable', 'chromium', 'chromium-browser', 'microsoft-edge']) { const p = Bun.which(n); if (p) c.push(p); }
  }
  return c.find((p) => existsSync(p)) ?? null;
}

// ---- Chrome's DevTools protocol over a WebSocket

class CDP {
  private n = 0;
  private wait = new Map<number, { ok: (v: any) => void; no: (e: Error) => void; method: string }>();
  private subs: ((m: any) => void)[] = [];
  private constructor(private ws: WebSocket) {
    ws.onmessage = (e) => {
      const m = JSON.parse(String(e.data));
      if (m.id) {
        const w = this.wait.get(m.id);
        if (w) { this.wait.delete(m.id); if (m.error) w.no(new Error(`${w.method}: ${m.error.message}`)); else w.ok(m.result); }
      } else this.subs.forEach((f) => f(m));
    };
    ws.onclose = () => { for (const w of this.wait.values()) w.no(new Error('Chrome closed the connection')); this.wait.clear(); };
  }
  static open(url: string): Promise<CDP> {
    return new Promise((ok, no) => { const ws = new WebSocket(url); ws.onopen = () => ok(new CDP(ws)); ws.onerror = () => no(new Stop(`Chrome's DevTools did not answer at ${url}`)); });
  }
  send(method: string, params: Record<string, unknown> = {}, sessionId?: string): Promise<any> {
    const id = ++this.n;
    return new Promise((ok, no) => {
      const timer = setTimeout(() => { if (this.wait.delete(id)) no(new Error(`${method}: no answer from Chrome in 60 s`)); }, 60_000);
      this.wait.set(id, { ok: (v) => { clearTimeout(timer); ok(v); }, no: (e) => { clearTimeout(timer); no(e); }, method });
      this.ws.send(JSON.stringify(sessionId ? { id, method, params, sessionId } : { id, method, params }));
    });
  }
  on(f: (m: any) => void) { this.subs.push(f); }
  close() { try { this.ws.close(); } catch { /* gone */ } }
}

// Put in every page before its own scripts: each call to the host is written down with the route the test was on when
// it started (its command, the HTTP status, the host's error code), and `app.open` never leaves the page. A route is
// drawn when the first call of each command it made has answered: one it asks again and again (the live book, a
// job's progress) does not hold it.
const GUARD = `(() => {
  const tf = window.__tf = { calls: [], inflight: 0, open: new Map(), n: 0, seen: {}, last: performance.now(), blocked: [] };
  window.__tfRoute = window.__tfRoute || '';
  const BG = ${JSON.stringify([...BACKGROUND])};
  const real = window.fetch.bind(window);
  window.fetch = async (input, init) => {
    const url = typeof input === 'string' ? input : (input && input.url) || '';
    if (!/\\/rpc$/.test(url.split('?')[0])) return real(input, init);
    let cmd = '?', args = null;
    try { const b = JSON.parse((init && init.body) || '{}'); cmd = b.cmd; args = b.args; } catch {}
    const route = window.__tfRoute;
    if (cmd === 'app.open') {
      tf.blocked.push({ route, url: args && args.url });
      return new Response(JSON.stringify({ ok: false, error: { code: 'blocked', message: 'The screens test opens no browser.' } }), { status: 200, headers: { 'Content-Type': 'application/json' } });
    }
    const seen = tf.seen[route] || (tf.seen[route] = {});
    const counted = !BG.includes(cmd) && !seen[cmd];
    seen[cmd] = true;
    const me = ++tf.n;
    tf.open.set(me, { cmd, t0: performance.now(), counted });
    if (counted) { tf.inflight++; tf.last = performance.now(); }
    const rec = { route, cmd, args: JSON.stringify(args || {}).slice(0, 160), status: 0, ok: null, code: null, message: null };
    try {
      const r = await real(input, init);
      rec.status = r.status;
      try { const a = await r.clone().json(); rec.ok = !!a.ok; if (!a.ok) { rec.code = a.error && a.error.code; rec.message = a.error && a.error.message; } }
      catch { rec.ok = false; rec.code = 'not_json'; }
      return r;
    } catch (e) { rec.status = -1; rec.code = 'network'; rec.message = String(e); throw e; }
    finally { tf.open.delete(me); if (counted) { tf.inflight--; tf.last = performance.now(); } tf.calls.push(rec); }
  };
})();`;

// The state of the page: where it is, its theme, whether the main area drew, calls in flight.
const PROBE = `(() => {
  const root = document.getElementById('root'), frame = root && root.firstElementChild;
  const header = frame && frame.querySelector(':scope > header');
  const main = header ? header.nextElementSibling : frame;
  const text = main ? (main.innerText || '').trim() : '';
  const canvases = main ? [...main.querySelectorAll('canvas')].filter((c) => c.width > 0 && c.height > 0).length : 0;
  const tf = window.__tf || { inflight: 0, open: new Map(), last: 0 };
  return { hash: location.hash, theme: document.documentElement.dataset.theme || '', up: !!frame, bare: !!frame && !header,
    drawn: text.length > 0 || canvases > 0, text: main ? main.textContent || '' : '', body: document.body.innerText || '',
    overlay: !!document.querySelector('vite-error-overlay'), inflight: tf.inflight, open: [...tf.open.values()].map((c) => c.cmd + ' ' + ((performance.now() - c.t0) / 1000).toFixed(1) + ' s' + (c.counted ? '' : ' (frame)')), idle: performance.now() - tf.last };
})()`;

// ---- one run

type Row = { path: string; theme: Theme; fails: string[]; ms: number; shot: string };

async function main() {
  // a logo in the list without its file is a broken picture, a file that is not in the list is never shown
  const files = new Set(readdirSync(join(APP, 'public', 'coins')).filter((f) => !f.startsWith('.')).map((f) => f.replace(/\.webp$/, '')));
  const odd = [...[...HAVE].filter((b) => !files.has(b)), ...[...files].filter((b) => !HAVE.has(b))];
  if (odd.length) throw new Stop(`app/src/ui/coins.ts and app/public/coins differ: ${odd.slice(0, 12).join(', ')}`);
  // what it needs before anything starts
  const python = process.env.TRUEFILL_PYTHON || join(PKG, '.venv', WIN ? 'Scripts/python.exe' : 'bin/python');
  if (!existsSync(python)) throw new Stop(`no Python environment at ${python}: make it first (README.md, Build and run: uv venv .venv ... maturin develop)`);
  const chrome = findChrome();
  if (!chrome) throw new Stop('no Chrome found: install Google Chrome (or Chromium / Edge), or set CHROME_PATH to its program');
  if (!existsSync(join(APP, 'node_modules', 'vite'))) {
    say('app/node_modules is missing: bun install');
    await runToEnd('bun install', [process.execPath, 'install', '--frozen-lockfile'].map(String), process.env, true).catch((e) => { throw new Stop(`bun install in app/ failed: ${e.message}`); });
  }
  const target = process.env.CARGO_TARGET_DIR ? resolve(PKG, process.env.CARGO_TARGET_DIR) : join(PKG, 'target');
  const exe = WIN ? '.exe' : '';

  say('cargo build: the bridge and the seed');
  await runToEnd('cargo build', ['cargo', 'build', '-q', '-p', 'truefill-dev', '--bin', 'truefill-dev', '-p', 'truefill-host', '--example', 'screens_seed']);

  tmp = mkdtempSync(join(tmpdir(), 'truefill-screens-'));
  const root = join(tmp, 'root'), logs = join(tmp, 'logs');
  mkdirSync(logs);
  const [bridgePort, vitePort, chromePort] = [await freePort(4720, 4729), await freePort(5320, 5329), await freePort(9350, 9359)];
  // every venue out of reach: the venues' HTTP client goes through a proxy here that refuses every connection at once,
  // so a call fails as on a machine with no network (code `offline`), without the pauses of a dropped connection
  const proxyPort = await freePort(9350, 9359, [chromePort]);
  refuser = Bun.listen({ hostname: '127.0.0.1', port: proxyPort, socket: {
    data(sock) { sock.write('HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n'); sock.end(); },
    error() {},
  } });
  const dead = `http://127.0.0.1:${proxyPort}`;
  const env: Record<string, string | undefined> = { ...process.env, ALL_PROXY: dead, HTTPS_PROXY: dead, HTTP_PROXY: dead, all_proxy: dead, https_proxy: dead, http_proxy: dead, NO_PROXY: undefined, no_proxy: undefined };
  for (const k of Object.keys(env)) if (env[k] === undefined) delete env[k];

  say('seed: a recording and a paper bot holding a Lighter position');
  const seedOut = await runToEnd('seed', [join(target, 'debug', 'examples', `screens_seed${exe}`), '--root', root, '--python', python], env, true);
  const seed = JSON.parse(seedOut.trim().split('\n').pop() || '{}');

  say(`bridge on :${bridgePort}`);
  const bridge = spawn('bridge', [join(target, 'debug', `truefill-dev${exe}`), '--root', root, '--python', python, '--port', String(bridgePort)], env, join(logs, 'bridge'));
  const BRIDGE = `http://127.0.0.1:${bridgePort}`;
  const rpc = async (cmd: string, args: Record<string, unknown> = {}): Promise<any> => {
    const r = await fetch(`${BRIDGE}/rpc`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ cmd, args }) });
    const a: any = await r.json();
    if (!a.ok) throw new Stop(`${cmd}: ${a.error.code}: ${a.error.message}`);
    return a.result;
  };
  await until('the bridge', 30_000, async () => { if (bridge.exitCode !== null) throw new Stop(`the bridge stopped (exit ${bridge.exitCode}): ${tailOf(join(logs, 'bridge.err'))}`); return rpc('app.state'); });
  const job = async (id: string, what: string): Promise<any> => {
    const j = await until(what, 180_000, async () => { const j = await rpc('job.get', { id }); return j.state !== 'running' ? j : null; });
    if (j.state !== 'done') throw new Stop(`${what}: ${j.state}: ${JSON.stringify(j.error)}`);
    return j.result;
  };

  say('seed through the bridge: a test, two quote tests');
  const test = await job((await rpc('test.start', { file: 'ma_cross.py' })).job, 'the test of ma_cross.py');
  if (!test?.id || test.error) throw new Stop(`the test of ma_cross.py: ${JSON.stringify(test)}`);
  const market = { venue: seed.tape.venue, symbol: seed.tape.symbol };
  const q1 = await rpc('quote.test', { market });
  const q2 = await rpc('quote.test', { market, bot: { file: seed.maker } });
  const [r1, r2] = [await job(q1.job, 'the quote test with the rule'), await job(q2.job, 'the quote test with the maker bot')];
  if (!r1.answer?.fills_n || !r2.answer?.fills_n || r2.bot?.name !== 'Lean') throw new Stop(`the quote tests filled nothing: ${r1.answer?.fills_n} / ${r2.answer?.fills_n}`);
  // a bot on the recorded market: True fill opens on the book, not on "needs the order book"
  const onBook = (await rpc('bots.new', { template: 'ma_cross', name: 'on_book' })).file;
  await rpc('bots.meta', { file: onBook, market: { ...market, tf: '1m' } });
  const inds = await rpc('ind.list');
  const list: any[] = inds?.indicators || [];
  const ind = (list.find((x) => x?.id === 'rsi') || list.find((x) => x?.id))?.id;
  if (!ind) throw new Stop('ind.list named no indicator');
  // a second bot's test, so Compare opens on two tests and not only on its list
  const trend = (await rpc('bots.new', { template: 'ma_cross_trend', name: 'trend' })).file;
  const other = await job((await rpc('test.start', { file: trend })).job, `the test of ${trend}`);
  if (!other?.id || other.error) throw new Stop(`the test of ${trend}: ${JSON.stringify(other)}`);
  // two lists of trades of another tester. No book can be read here, so the second gets its prices written beside it
  const csv = 'entry_time,exit_time,entry_price,exit_price,size,side,fee\n2026-12-01 01:00,2026-12-01 03:00,100,102,2,long,0.2\n2026-12-02 01:00,2026-12-02 03:00,102,101,2,long,0.2\n';
  const lists: [string, string] = !BRING ? ['', ''] : [(await rpc('bring.read', { name: 'trades.csv', text: csv })).id, (await rpc('bring.read', { name: 'priced.csv', text: csv })).id];
  if (BRING) {
    const head = join(root, 'brought', `${lists[1]}.json`);
    writeFileSync(head, JSON.stringify({ ...JSON.parse(readFileSync(head, 'utf8')), okx: 'SOL-USDT-SWAP', okx_by: 'you', none: [[1, 'No book for that day']],
      got: [{ i: 0, net: 3.1, delay: -0.2, stop: 0, book: -0.5, entry: 100.2, exit: 101.9, t_exit: 1796094000000, second: 0.003, full: false, made_by: '0.1.5' }] }));
  }
  const seeded: Seeded = { paper: seed.paper, paperFile: seed.paper_file, maker: seed.maker, onBook, tape: seed.tape, quoteRule: q1.id, quoteBot: q2.id, ind, tests: [test.id, other.id], lists };

  say(`screens on :${vitePort} (Vite)`);
  process.env.TRUEFILL_BRIDGE = BRIDGE;
  const { createServer } = await import(Bun.resolveSync('vite', APP));
  const server = await createServer({
    root: APP, configFile: join(APP, 'vite.config.ts'), logLevel: 'warn', clearScreen: false,
    server: { port: vitePort, strictPort: true, host: '127.0.0.1' },
    // every module the screens import is found at start, so no dependency is bundled late and the page never reloads
    optimizeDeps: { entries: ['index.html', 'src/**/*.ts', 'src/**/*.tsx'] },
  });
  vite = server;
  await server.listen();
  const WEB = `http://127.0.0.1:${vitePort}`;

  say(`headless Chrome on :${chromePort} (${chrome.split(/[\\/]/).pop()})`);
  const browser = spawn('chrome', [chrome, '--headless=new', `--remote-debugging-port=${chromePort}`, `--user-data-dir=${join(tmp, 'chrome')}`, '--no-first-run',
    '--no-default-browser-check', '--disable-extensions', '--disable-background-networking', '--disable-sync', '--disable-component-update', '--mute-audio',
    '--hide-scrollbars', '--force-color-profile=srgb', '--window-size=1440,900', 'about:blank'], process.env, join(logs, 'chrome'));
  const ver: any = await until('Chrome', 30_000, async () => { if (browser.exitCode !== null) throw new Stop(`Chrome stopped (exit ${browser.exitCode})`); return (await fetch(`http://127.0.0.1:${chromePort}/json/version`)).json(); });
  cdp = await CDP.open(ver.webSocketDebuggerUrl);
  const { targetId } = await cdp.send('Target.createTarget', { url: 'about:blank' });
  const { sessionId } = await cdp.send('Target.attachToTarget', { targetId, flatten: true });
  const page = (method: string, params: Record<string, unknown> = {}) => cdp!.send(method, params, sessionId);
  const js = async <T = any>(expression: string): Promise<T> => {
    const r = await page('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (r.exceptionDetails) throw new Error(`in the page: ${r.exceptionDetails.exception?.description || r.exceptionDetails.text}`);
    return r.result.value as T;
  };

  // what the page says, given to the route the test is on
  let here = '(start)', loads = 0, ours = 0;
  const heard = new Map<string, string[]>();
  const note = (s: string) => { const l = heard.get(here) || []; l.push(s); heard.set(here, l); };
  cdp.on((m) => {
    if (m.sessionId !== sessionId) return;
    const p = m.params || {};
    switch (m.method) {
      case 'Runtime.exceptionThrown': note(`exception: ${oneLine(p.exceptionDetails?.exception?.description || p.exceptionDetails?.text)}`); break;
      case 'Runtime.consoleAPICalled': if (p.type === 'error' || p.type === 'assert') note(`console.${p.type}: ${oneLine((p.args || []).map((a: any) => a.value ?? a.description ?? '').join(' '))}`); break;
      case 'Log.entryAdded': if (p.entry?.level === 'error' && p.entry.source !== 'console-api') note(`log (${p.entry.source}): ${oneLine(p.entry.text)}${p.entry.url ? ` ${p.entry.url}` : ''}`); break;
      case 'Network.loadingFailed': if (!p.canceled) note(`request failed: ${p.errorText} (${p.type})`); break;
      case 'Network.responseReceived': if (p.response?.status >= 400) note(`HTTP ${p.response.status}: ${p.response.url}`); break;
      case 'Page.frameNavigated': if (!p.frame?.parentId) { loads++; if (loads > ours) note('the page reloaded by itself'); } break;
    }
  });
  for (const d of ['Page', 'Runtime', 'Network', 'Log']) await page(`${d}.enable`);
  await page('Page.addScriptToEvaluateOnNewDocument', { source: GUARD });
  const size = (width: number, height: number) => page('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false });
  await size(1440, 900);

  /** A new document (not a move inside the old one: the query changes every time), and the window drawn in it. */
  const load = async (hash: string) => {
    const before = await js<number>('performance.timeOrigin').catch(() => 0);
    ours++;
    await page('Page.navigate', { url: `${WEB}/?load=${ours}#/${hash}` });
    await until('the window', 30_000, async () => (await js<number>('performance.timeOrigin')) !== before && (await js(PROBE)).up);
  };
  /** Wait until the route drew and nothing it asked is in flight (at most 20 s). */
  const settle = async (want: string): Promise<{ ok: boolean; s: any }> => {
    const end = performance.now() + 20_000;
    let calm = 0, s: any = null;
    while (performance.now() < end) {
      s = await js(PROBE);
      const still = s.inflight > 0 || s.idle < 400 || !s.drawn || s.hash !== want;
      if (still) calm = 0; else if (!calm) calm = performance.now(); else if (performance.now() - calm >= 300) return { ok: true, s };
      await sleep(100);
    }
    return { ok: false, s };
  };
  /** The page's record of calls to the host since the last look. */
  const calls = async (): Promise<any[]> => js(`(() => { const t = window.__tf; if (!t) return []; const c = t.calls.concat(t.blocked.map((b) => ({ blocked: true, route: b.route, url: b.url }))); t.calls = []; t.blocked = []; return c; })()`);

  const rows: Row[] = [];
  const failsOf = new Map<string, string[]>();
  const add = (key: string, s: string) => { const l = failsOf.get(key) || []; l.push(s); failsOf.set(key, l); };
  const judge = (theme: Theme, list: any[]) => {
    for (const c of list) {
      const key = c.route || `${theme} (load)`;
      if (c.blocked) add(key, `tried to open the browser: ${c.url}`);
      else if (c.status !== 200) add(key, `${c.cmd}: the bridge answered ${c.status === -1 ? c.message : `HTTP ${c.status}`}`);
      else if (c.ok === false && !VENUE_CODES.has(c.code) && !EXPECTED.some(([cmd, code]) => cmd === c.cmd && code === c.code)) add(key, `${c.cmd} ${c.args}: ${c.code}: ${oneLine(c.message)}`);
    }
  };

  // first launch: the chart's address opens Set up, and Skip goes on to the chart
  await rpc('settings.set', { theme: THEMES[0] });
  here = 'first launch';
  await load('');
  await js(`window.__tfRoute = ${JSON.stringify(here)}`);
  const s0 = await until('Set up on first launch', 20_000, async () => { const s = await js(PROBE); return s.hash === '#/setup' && s.drawn ? s : null; }).catch((e) => { add(here, e.message); return null; });
  if (s0) {
    const clicked = await js(`(() => { const b = [...document.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Skip'); if (!b) return false; b.click(); return true; })()`);
    if (!clicked) add(here, 'Set up has no Skip');
    else {
      await until('the chart after Skip', 20_000, async () => { const s = await js(PROBE); return (s.hash === '#/' || s.hash === '' || s.hash === '#') && s.drawn; }).catch((e) => add(here, e.message));
      if ((await rpc('settings.get')).setup_done !== true) add(here, 'Skip did not keep setup_done');
    }
  }
  // the routes, as app.tsx lists them, read from the page Skip led to
  const routes = await readRoutes(js);
  for (const c of await calls()) judge(THEMES[0], [{ ...c, route: c.route || here }]);
  rows.push({ path: '(first launch: Set up, Skip)', theme: THEMES[0], fails: [...(failsOf.get(here) || []), ...(heard.get(here) || [])], ms: 0, shot: '' });
  const detail = DETAIL(seeded);
  const paths: string[] = [];
  const problems: string[] = [];
  for (const r of routes) {
    if (!r.path.includes(':')) paths.push(r.path, ...(r.path === 'compare' ? [`compare?a=${seeded.tests[0]}&b=${seeded.tests[1]}`] : []));
    else if (detail[r.path]) paths.push(...detail[r.path]);
    else problems.push(`the route ${r.path} has no seeded value: add it to DETAIL in scripts/screens.ts`);
  }
  for (const k of Object.keys(detail)) if (!routes.some((r) => r.path === k)) problems.push(`DETAIL names ${k}, which app.tsx no longer has`);
  if (problems.length) throw new Stop(problems.join('\n'));
  const todo = ONLY ? paths.filter((p) => p.includes(ONLY)) : paths;
  if (!todo.length) throw new Stop(`no path holds "${ONLY}"`);
  const want = WANT(seeded);
  say(`${routes.length} routes in app.tsx, ${paths.length} paths with the seeded ones${ONLY ? `, ${todo.length} with "${ONLY}"` : ''}`);
  mkdirSync(join(SHOTS, 'dark'), { recursive: true });
  mkdirSync(join(SHOTS, 'light'), { recursive: true });

  for (const theme of THEMES) {
    await rpc('settings.set', { theme });
    here = `${theme} (load)`;
    await load('');
    const th = (await js(PROBE)).theme;
    if (th !== theme) throw new Stop(`the ${theme} theme was asked for, the window shows ${th || 'none'}`);
    say(`${theme}: ${todo.length} paths`);
    /** Open one path, wait for it, judge what it shows and take its picture. */
    const visit = async (n: number, path: string) => {
      const key = `${theme} ${path}`;
      here = key;
      const t = performance.now();
      const moves = MOVES.find(([p]) => p === path);
      const to = moves ? moves[1] : `#/${path}`;
      await js(`window.__tfRoute = ${JSON.stringify(key)}; location.hash = ${JSON.stringify(`#/${path}`)}`);
      const { ok, s } = await settle(to);
      if (!ok) {
        if (s?.hash !== to) add(key, `the window went to ${s?.hash || 'nowhere'} instead of ${to}`);
        else if (!s?.drawn) add(key, 'the main area stayed empty');
        else add(key, `still asking the host after 20 s${s.open.length ? `: ${s.open.join(', ')}` : ' (one call after another)'}`);
      }
      if (s?.overlay) add(key, "Vite's error overlay is up");
      for (const b of BROKEN) if (s?.body.includes(b)) add(key, `the window says "${b}"`);
      for (const [at, text, why] of want) if (at === path && !s?.text.includes(text)) add(key, `no "${text}" (${why})`);
      const shot = join(SHOTS, theme, `${String(n).padStart(2, '0')}-${path.replace(/[^A-Za-z0-9._-]+/g, '_') || 'home'}.png`);
      const png = await page('Page.captureScreenshot', { format: 'png' });
      writeFileSync(shot, Buffer.from(png.data, 'base64'));
      // the same screen in the smallest window: nothing may be cut off there (once: the themes do not differ in size)
      if (theme === THEMES[0]) {
        await size(SMALLEST.minWidth, SMALLEST.minHeight);
        await sleep(250);
        const cut = await js<string[]>(CUT);
        for (const c of cut) add(key, `in the smallest window ${c}`);
        const small = await page('Page.captureScreenshot', { format: 'png' });
        writeFileSync(shot.replace(/\.png$/, '-smallest.png'), Buffer.from(small.data, 'base64'));
        await size(1440, 900);
        await sleep(100);
      }
      judge(theme, await calls());
      rows.push({ path, theme, fails: [], ms: performance.now() - t, shot });
    };
    for (const [i, path] of todo.entries()) await visit(i + 1, path);
    // what was still in flight when the last route ended
    here = `${theme} (end)`;
    await until('the last calls', 20_000, async () => (await js(PROBE)).inflight === 0).catch(() => {});
    judge(theme, await calls());
    for (const r of rows) if (r.theme === theme && r.shot) r.fails = [...(failsOf.get(`${theme} ${r.path}`) || []), ...(heard.get(`${theme} ${r.path}`) || [])];
    const loose = [`${theme} (load)`, `${theme} (end)`].flatMap((k) => [...(heard.get(k) || []), ...(failsOf.get(k) || [])]);
    if (loose.length) rows.push({ path: '(between routes)', theme, fails: loose, ms: 0, shot: '' });
  }
  return { rows, todo, routes: routes.length, seeded };
}

/** The routes of app.tsx: the area lists ROUTES spreads, read from the modules the window itself loads. */
async function readRoutes(js: <T = any>(e: string) => Promise<T>): Promise<{ path: string; bare: boolean }[]> {
  const src = readFileSync(join(APP, 'src', 'app.tsx'), 'utf8');
  const m = src.match(/const ROUTES\s*:\s*Route\[\]\s*=\s*\[([^\]]*)\]/);
  if (!m) throw new Stop('app.tsx has no `const ROUTES: Route[] = [...]` any more: teach scripts/screens.ts where the routes are');
  const names = [...m[1].matchAll(/\.\.\.(\w+)/g)].map((x) => x[1]);
  const other = m[1].replace(/\.\.\.\w+/g, '').replace(/[\s,]/g, '');
  if (other) throw new Stop(`ROUTES in app.tsx holds more than area lists (${other}): teach scripts/screens.ts to read it`);
  const from = new Map([...src.matchAll(/^import\s+(\w+)(?:\s*,\s*\{[^}]*\})?\s+from\s+'(\.\/screens\/[\w-]+)';/gm)].map((x) => [x[1], x[2]]));
  const urls = names.map((n) => {
    const p = from.get(n);
    if (!p) throw new Stop(`ROUTES spreads ${n}, which app.tsx does not import from ./screens/`);
    const file = ['index.ts', 'index.tsx'].find((f) => existsSync(join(APP, 'src', p, f)));
    if (!file) throw new Stop(`${p} has no index.ts`);
    return `/src/${p.slice(2)}/${file}`;
  });
  const got = await js<{ path: string; bare: boolean }[][]>(`Promise.all(${JSON.stringify(urls)}.map((u) => import(u).then((m) => m.default.map((r) => ({ path: r.path, bare: !!r.bare })))))`);
  return got.flat();
}

function oneLine(s: unknown) { return String(s ?? '').replace(/\s+/g, ' ').trim().slice(0, 300); }
function tailOf(file: string) { try { return readFileSync(file, 'utf8').trim().split('\n').slice(-5).join(' | '); } catch { return ''; } }

function table(rows: Row[]) {
  const paths = [...new Set(rows.map((r) => r.path))];
  const w = Math.max(...paths.map((p) => p.length), 5) + 2;
  const cell = (r?: Row) => (!r ? '-' : r.fails.length ? `FAIL (${r.fails.length})` : 'ok');
  console.log(`\n${'route'.padEnd(w)}${THEMES.map((t) => t.padEnd(12)).join('')}`);
  for (const p of paths) console.log(`${(p === '' ? '(chart, #/)' : p).padEnd(w)}${THEMES.map((t) => cell(rows.find((r) => r.path === p && r.theme === t)).padEnd(12)).join('')}`);
  const bad = rows.filter((r) => r.fails.length);
  if (bad.length) {
    console.log('\nWhat failed:');
    for (const r of bad) {
      console.log(`  ${r.theme} ${r.path === '' ? '(chart, #/)' : r.path}`);
      for (const f of [...new Set(r.fails)].slice(0, 8)) console.log(`    - ${f}`);
      if (new Set(r.fails).size > 8) console.log(`    - and ${new Set(r.fails).size - 8} more`);
    }
  }
  return bad.length;
}

let code = 1;
try {
  const { rows, todo, routes } = await main();
  const bad = table(rows);
  const opened = rows.filter((r) => r.shot).length;
  console.log(`\n${routes} routes in app.tsx, ${todo.length} paths x ${THEMES.length} themes = ${opened} screens opened, ${bad ? `${bad} FAILED` : 'all passed'}, in ${secs()} s`);
  console.log(`screenshots: ${SHOTS}`);
  code = bad ? 1 : 0;
} catch (e) {
  console.error(`\nscreens: ${e instanceof Stop ? e.message : (e as Error)?.stack || e}`);
  code = 1;
} finally {
  if (KEEP && tmp) console.log(`kept: ${tmp} (data folder root/, logs/)`);
  await cleanup();
}
process.exit(code);
