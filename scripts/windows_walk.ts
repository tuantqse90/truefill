#!/usr/bin/env bun
// The installed Windows app, walked once as a person would: first start (Set up, then Skip), the Chart, the bots, a test
// of the starter bot and its Report, Data, Data import, Settings and Docs. A screenshot of each, and the run fails on
// what a person would see as broken. Run by .github/workflows/windows.yml after the silent install and the self-check.
//
//   bun scripts/windows_walk.ts <the installed Truefill .exe> [folder for the screenshots]   (default target/walk)
//   bun scripts/windows_walk.ts --attach <port> [folder]   walk a page already open on that DevTools port instead (the
//        screens through the dev bridge in headless Chrome, on any system: a stand-in for Tauri's invoke is put in the
//        page, so the walk itself can be tried without Windows)
//
// How: the app is started with WebView2's DevTools port open (WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS, and the machine's registry value
// for this one program, taken away again at the end: since version 150 WebView2 does not listen to the variable, nor to the user's own
// registry, in a program that runs as administrator, and a runner always does; github.com/MicrosoftEdge/WebView2Feedback/issues/5640), and this script
// drives its window over Chrome's DevTools protocol: it sets the route (#/...), waits until the screen's own calls to
// the host have answered, and looks. Nothing is clicked but Set up's Skip. No account, no order, no money: Truefill has
// no orders, and the walk never signs in.
//
// The window gets a browser folder of its own (WEBVIEW2_USER_DATA_FOLDER): the self-check has just closed the app, and a
// browser process still open on the same folder with other arguments would leave this one without its DevTools port.
// desktop.png is the whole Windows desktop, taken before the app is closed, also when the walk failed: it shows whether
// the window stood when the script could not reach it. No picture of the desktop is not a fault of the app.
//
// A screen fails on: an uncaught exception or a console error in the page, a host answer with an error that is not a
// venue's (a venue a runner can not reach is not the app's fault), an empty main area, the window's own error texts,
// a text it must show (WANT below), or no answer in its time. Exit code 0 only when every screen passed.
//
// Windows only in practice (WebView2). The DevTools client is the one of scripts/screens.ts, made smaller.
import { existsSync, mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, join, resolve } from 'node:path';

const PKG = resolve(import.meta.dir, '..');
const T0 = performance.now();
const say = (s: string) => console.log(`[${((performance.now() - T0) / 1000).toFixed(1).padStart(6)} s] ${s}`);
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

/** Host error codes that mean a venue did not answer: a runner may be out of a venue's reach, the screen must still draw. */
const VENUE_CODES = new Set(['offline', 'banned', 'limited', 'venue']);
/** Texts of the window that mean a screen did not draw (scripts/screens.ts has the same list). */
const BROKEN = ['There is no such screen', 'Truefill could not start', 'Truefill hit a fault'];

/** The walk: [route, its name, a text it must show or '', seconds it may take]. The Report runs the test when it opens. */
const WALK: [string, string, string, number][] = [
  ['', 'Chart', '', 90],
  ['bots', 'Bots', '', 45],
  ['bot/ma_cross.py/code', 'The starter bot', 'Run on paper', 45],
  ['bot/ma_cross.py/report', 'A test and its Report', 'Run on paper', 600],
  ['data', 'Data', '', 45],
  ['data/add', 'Data import', '', 45],
  ['settings', 'Settings', '', 45],
  ['docs', 'Docs', 'A maker bot', 45],
];

class Stop extends Error {}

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
    ws.onclose = () => { for (const w of this.wait.values()) w.no(new Error('the window closed the connection')); this.wait.clear(); };
  }
  static open(url: string): Promise<CDP> {
    return new Promise((ok, no) => { const ws = new WebSocket(url); ws.onopen = () => ok(new CDP(ws)); ws.onerror = () => no(new Stop(`the window's DevTools did not answer at ${url}`)); });
  }
  send(method: string, params: Record<string, unknown> = {}): Promise<any> {
    const id = ++this.n;
    return new Promise((ok, no) => {
      const timer = setTimeout(() => { if (this.wait.delete(id)) no(new Error(`${method}: no answer in 60 s`)); }, 60_000);
      this.wait.set(id, { ok: (v) => { clearTimeout(timer); ok(v); }, no: (e) => { clearTimeout(timer); no(e); }, method });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }
  on(f: (m: any) => void) { this.subs.push(f); }
  close() { try { this.ws.close(); } catch { /* gone */ } }
}

// In the page: every call to the host through Tauri's invoke is written down with the route it started on (its command
// and the host's error code), and counted while it is out. rpc.ts reads window.__TAURI_INTERNALS__.invoke at each call,
// so wrapping it here holds from the next call on. app.open (the person's browser) never leaves the page.
const GUARD = `(() => {
  if (window.__walk) return 'again';
  const T = window.__TAURI_INTERNALS__;
  if (!T || typeof T.invoke !== 'function') return 'no Tauri in this page';
  const w = window.__walk = { calls: [], inflight: 0, seen: {}, last: performance.now(), route: '' };
  const real = T.invoke.bind(T);
  T.invoke = async (cmd, args, opts) => {
    if (cmd !== 'rpc') return real(cmd, args, opts);
    const c = (args && args.cmd) || '?', route = w.route, seen = w.seen[route] || (w.seen[route] = {});
    if (c === 'app.open') return { ok: false, error: { code: 'blocked', message: 'The walk opens no browser.' } };
    const counted = !seen[c]; seen[c] = true;
    if (counted) { w.inflight++; w.last = performance.now(); }
    const rec = { route, cmd: c, ok: null, code: null, message: null };
    try { const a = await real(cmd, args, opts); rec.ok = !!(a && a.ok); if (a && !a.ok && a.error) { rec.code = a.error.code; rec.message = a.error.message; } return a; }
    catch (e) { rec.ok = false; rec.code = 'invoke'; rec.message = String(e); throw e; }
    finally { if (counted) { w.inflight--; w.last = performance.now(); } w.calls.push(rec); }
  };
  return 'ok';
})()`;

// --attach only: a page in a browser has no Tauri; this stands in for its invoke, through the dev bridge's /rpc.
const SHIM = `(() => {
  if (window.__TAURI_INTERNALS__) return 'has Tauri';
  window.__TAURI_INTERNALS__ = { invoke: async (cmd, args) => {
    if (cmd === 'other_open') return null;
    if (cmd !== 'rpc') throw new Error('no ' + cmd + ' outside the app');
    const r = await fetch('/rpc', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(args) });
    return r.json();
  } };
  return 'shim';
})()`;

// The state of the page: its route, whether the frame and the main area drew, the calls still out.
const PROBE = `(() => {
  const root = document.getElementById('root'), frame = root && root.firstElementChild;
  const header = frame && frame.querySelector(':scope > header');
  const main = header ? header.nextElementSibling : frame;
  const text = main ? (main.innerText || '').trim() : '';
  const canvases = main ? [...main.querySelectorAll('canvas')].filter((c) => c.width > 0 && c.height > 0).length : 0;
  const w = window.__walk || { inflight: 0, last: 0 };
  return { hash: location.hash, up: !!frame, drawn: text.length > 0 || canvases > 0, canvases, body: document.body.innerText || '',
    inflight: w.inflight, idle: performance.now() - w.last };
})()`;

async function freePort(lo: number, hi: number): Promise<number> {
  for (let p = lo; p <= hi; p++) {
    try { const s = Bun.listen({ hostname: '127.0.0.1', port: p, socket: { data() {} } }); s.stop(true); return p; } catch { /* taken */ }
  }
  throw new Stop(`no free port between ${lo} and ${hi}`);
}

/** The whole desktop as a picture, and the title of the app's window ('' = the process has none). Windows only. */
async function desktop(pid: number, file: string): Promise<string> {
  const ps = `$ErrorActionPreference = 'Stop'
$p = Get-Process -Id ${pid} -ErrorAction SilentlyContinue
if ($p) { "window: '$($p.MainWindowTitle)' handle $($p.MainWindowHandle) responding $($p.Responding)" } else { 'the process is gone' }
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$b = [System.Windows.Forms.SystemInformation]::VirtualScreen
$i = New-Object System.Drawing.Bitmap $b.Width, $b.Height
$g = [System.Drawing.Graphics]::FromImage($i)
$g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
$i.Save('${file.replace(/'/g, "''")}')
"desktop $($b.Width)x$($b.Height)"`;
  const run = Bun.spawn(['powershell', '-NoProfile', '-NonInteractive', '-Command', ps], { stdout: 'pipe', stderr: 'pipe' });
  const timer = setTimeout(() => run.kill(), 30_000);
  const [out, err] = await Promise.all([new Response(run.stdout).text(), new Response(run.stderr).text()]);
  clearTimeout(timer);
  return [out, err.split('\n')[0]].map((t) => t.trim().replace(/\s*\r?\n\s*/g, '; ')).filter(Boolean).join('; ');
}

const powershell = async (ps: string) => {
  const run = Bun.spawn(['powershell', '-NoProfile', '-NonInteractive', '-Command', ps], { stdout: 'pipe', stderr: 'pipe' });
  const timer = setTimeout(() => run.kill(), 30_000);
  const [o, e] = await Promise.all([new Response(run.stdout).text(), new Response(run.stderr).text()]);
  clearTimeout(timer);
  return (o + e).trim();
};
const KEY = 'HKLM:\\Software\\Policies\\Microsoft\\Edge\\WebView2\\AdditionalBrowserArguments';
/** What the browser processes were started with, and the port they wrote down: said when no page answered. */
const BROWSERS = (dir: string) => `Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" | Where-Object { $_.CommandLine -notlike '*--type=*' } | ForEach-Object { "browser $($_.ProcessId): $($_.CommandLine)" }
Get-ChildItem '${dir}' -Recurse -Filter DevToolsActivePort -ErrorAction SilentlyContinue | ForEach-Object { "$($_.FullName): $(Get-Content $_.FullName -TotalCount 1)" }`;

async function main() {
  const attach = process.argv[2] === '--attach';
  const exe = attach ? '' : process.argv[2];
  const out = resolve(process.argv[attach ? 4 : 3] || join(PKG, 'target', 'walk'));
  if (!exe && !attach) throw new Stop('usage: bun scripts/windows_walk.ts <the installed Truefill .exe> [folder for the screenshots]');
  mkdirSync(out, { recursive: true });
  const port = attach ? Number(process.argv[3]) : await freePort(9333, 9399);
  // Tauri's own WebView2 arguments, then the DevTools port (the variable replaces what the app would pass)
  const dir = attach ? '' : mkdtempSync(join(tmpdir(), 'truefill-walk-'));
  const args = `--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --remote-debugging-port=${port}`;
  const env = { ...process.env, WEBVIEW2_USER_DATA_FOLDER: dir, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: args };
  if (!attach) {
    const r = await powershell(`New-Item -Path '${KEY}' -Force | Out-Null; Set-ItemProperty -Path '${KEY}' -Name '${basename(exe)}' -Value '${args}'; 'the registry value is set'`);
    say(r.split('\n')[0]); // without administrator rights this fails, and there the variable is enough
  }
  say(attach ? `attaching to the page on :${port}` : `starting ${exe} with DevTools on :${port}`);
  const app = attach ? null : Bun.spawn([exe], { env, stdout: 'inherit', stderr: 'inherit' });
  const fails: string[] = [];
  const rows: [string, string, string][] = [];
  let cdp: CDP | null = null;
  try {
    // the window's page (Tauri serves it from tauri.localhost on Windows)
    let target: any = null, seen = 'nothing answered on the port';
    for (let i = 0; i < 120 && !target; i++) {
      if (app && app.exitCode !== null) throw new Stop(`the app quit at its start (exit ${app.exitCode})`);
      try {
        const list = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json() as any[];
        seen = `the port answered with ${list.length} page(s): ${list.map((t) => `${t.type} ${t.url}`).join(', ').slice(0, 300) || 'none'}`;
        target = list.find((t) => t.type === 'page' && (attach || /^(https?:\/\/tauri\.localhost|tauri:)/.test(t.url))) ?? null;
      } catch { /* not up yet */ }
      if (!target) await sleep(1000);
    }
    if (!target && !attach) say(`the browsers: ${await powershell(BROWSERS(dir)) || 'none is running'}`);
    if (!target) throw new Stop(`no window page on :${port} after 120 s: ${seen}`);
    say(`window: ${target.url}`);
    cdp = await CDP.open(target.webSocketDebuggerUrl);
    let route = '(start)';
    const pageFaults: string[] = [];
    cdp.on((m) => {
      if (m.method === 'Runtime.exceptionThrown') pageFaults.push(`${route}: uncaught ${m.params.exceptionDetails?.exception?.description?.split('\n')[0] ?? m.params.exceptionDetails?.text}`);
      if (m.method === 'Runtime.consoleAPICalled' && m.params.type === 'error') pageFaults.push(`${route}: console error ${m.params.args?.map((a: any) => a.value ?? a.description ?? '').join(' ').slice(0, 200)}`);
    });
    await cdp.send('Runtime.enable');
    await cdp.send('Page.enable');
    const evalIn = async (expr: string) => (await cdp!.send('Runtime.evaluate', { expression: expr, returnByValue: true, awaitPromise: true })).result?.value;
    const shot = async (name: string) => {
      const r = await cdp!.send('Page.captureScreenshot', { format: 'png' });
      const f = join(out, `${name}.png`);
      writeFileSync(f, Buffer.from(r.data, 'base64'));
      return f;
    };
    // the frame drew
    for (let i = 0; i < 60; i++) { const p = await evalIn(PROBE); if (p?.up) break; await sleep(1000); }
    if (attach) await evalIn(SHIM);
    const guard = await evalIn(GUARD);
    if (guard !== 'ok') throw new Stop(`could not watch the host calls: ${guard}`);
    // first start: Set up, then Skip goes on to the chart
    const first = await evalIn(PROBE);
    if (/^#\/?setup/.test(first?.hash ?? '') || /\bSkip\b/.test(first?.body ?? '')) {
      rows.push(['setup', 'First start: Set up', await shot('00-setup')]);
      const skipped = await evalIn(`(() => { const b = [...document.querySelectorAll('button')].find((e) => e.innerText.trim() === 'Skip'); if (!b) return false; b.click(); return true; })()`);
      if (!skipped) fails.push('Set up: no Skip button');
      await sleep(2000);
    } else say(`no Set up at the first start (route ${first?.hash || '#/'})`);

    for (const [i, [path, name, want, secs]] of WALK.entries()) {
      route = path || '(chart)';
      await evalIn(`window.__walk.route = ${JSON.stringify(path)}; location.hash = ${JSON.stringify('#/' + path)}; 'ok'`);
      await sleep(800);
      const t0 = performance.now();
      let p: any = null, why = '';
      for (;;) {
        p = await evalIn(PROBE);
        const settled = p && p.up && p.drawn && p.inflight === 0 && p.idle > 1500 && (!want || p.body.includes(want)) && (path !== '' || p.canvases > 0);
        if (settled) break;
        if ((performance.now() - t0) / 1000 > secs) {
          why = !p?.up ? 'the frame is gone' : !p.drawn ? 'the main area stayed empty' : p.inflight ? `${p.inflight} call(s) to the host never answered` : want && !p.body.includes(want) ? `no "${want}"` : path === '' && !p.canvases ? 'no chart drawn' : 'it did not settle';
          break;
        }
        await sleep(500);
      }
      const took = ((performance.now() - t0) / 1000).toFixed(1);
      const f = await shot(`${String(i + 1).padStart(2, '0')}-${(path || 'chart').replace(/[^a-z0-9]+/gi, '-')}`);
      const mine: string[] = [];
      if (why) mine.push(why);
      for (const b of BROKEN) if (p?.body?.includes(b)) mine.push(`the window says "${b}"`);
      const calls: any[] = (await evalIn(`window.__walk.calls.filter((c) => c.route === ${JSON.stringify(path)})`)) ?? [];
      for (const c of calls) if (c.ok === false && !VENUE_CODES.has(c.code)) mine.push(`${c.cmd} answered ${c.code}: ${String(c.message).slice(0, 160)}`);
      const venues = calls.filter((c) => c.ok === false && VENUE_CODES.has(c.code)).map((c) => `${c.cmd} ${c.code}`);
      if (path === 'bot/ma_cross.py/report') {
        const net = (p?.body?.match(/[+−-]\$[\d,]+\.\d\d/) ?? [])[0];
        say(`the starter bot's test: ${net ? 'net ' + net : 'no net figure read'}`);
      }
      say(`${mine.length ? 'FAIL' : 'ok  '} ${name} (#/${path}) in ${took} s${venues.length ? `; venues out of reach: ${[...new Set(venues)].join(', ')}` : ''}`);
      for (const m of mine) { say(`       ${m}`); fails.push(`${name}: ${m}`); }
      rows.push([path, name, f]);
    }
    for (const f of pageFaults) fails.push(f);
  } finally {
    cdp?.close();
    if (app && process.platform === 'win32') {
      const f = join(out, 'desktop.png');
      const told = await desktop(app.pid, f).catch((e) => String(e));
      say(`${told}${existsSync(f) ? '' : ' (no picture of the desktop)'}`);
    }
    if (app) { app.kill(); await Promise.race([app.exited, sleep(10_000)]); }
    if (!attach) await powershell(`Remove-ItemProperty -Path '${KEY}' -Name '${basename(exe)}' -ErrorAction SilentlyContinue`);
  }
  console.log(`\n${rows.length} screens, screenshots in ${out}`);
  if (fails.length) { console.log(`${fails.length} fault(s):\n  ${fails.join('\n  ')}`); process.exit(1); }
  console.log('every screen passed');
}

main().catch((e) => { console.error(e instanceof Stop ? e.message : e); process.exit(1); });
