// The error report (app/src/ui/report.ts) holds nothing of the person's (#922): made-up private words go into every place a report is
// built from, and the text must have none of them. No app, no browser: `bun scripts/report_check.ts`. A step of check_all.sh.
import { match, Route } from '../app/src/router';
import { rpc } from '../app/src/rpc';
import { AREAS, CODES, did, Facts, forget, issue, know, mail, MOST, places, screenName, stamp, write } from '../app/src/ui/report';

// put together here, so that no line of this file looks like a path of a real machine
const HOME = '/' + ['Users', 'nina'].join('/');
const SECRETS = ['Nina', 'nina_the_owner', `${HOME}/Desktop/plan`, 'C:' + ['', 'Users', 'nina'].join('\\'), 'my_secret_edge.py', 'class SecretEdge', 'self.buy(size=0.37)', 'sk-live-51Habc', '0x52908400098527886E0F7030069857D2E4169EE7',
  'abandon ability able about', 'someone@mail.com', '$12,345.67', '192.168.1.20', 'BTC-USDT-SWAP', 'Zebra/USDT'];
let bad = 0;
const ok = (what: string, yes: boolean, more = '') => { if (!yes && bad++ < 5) console.log('FAILED', what, more); };
const clean = (what: string, text: string) => { for (const s of SECRETS) ok(`${what}: "${s}" is in the report`, !text.includes(s)); ok(`${what}: a word of the person`, !/nina|secret|zebra/i.test(text), text); };

know([{ path: '', screen: (() => null) as any }, { path: 'bot/:file/report', screen: (() => null) as any }, { path: 'data/add', screen: (() => null) as any }]);
ok('a screen is named without its file', screenName('bot/:file/report') === 'bot report');

for (const s of SECRETS) {
  forget();
  // the words of an error, its name, its stack as Chrome (words first) and Safari write it, and a word made to look like a place of ours
  const words = `${s} at x (http://127.0.0.1/assets/Nina-abcdefgh.js:1:1) /src/screens/Nina.tsx:1:1`;
  const chrome = new TypeError(words); chrome.stack = `TypeError: ${words}\n    at Report (tauri://localhost/assets/Report-BcX12_-c.js:3:12001)\n    at ${s} (${HOME}/x.js:1:2)\n    at a (tauri://localhost/assets/index-Zz9Yy8Xx.js:1:230)`;
  const safari = new RangeError(words); safari.stack = `Report@tauri://localhost/assets/Report-BcX12_-c.js:3:12001\n${s}@file://${HOME}/my_secret_edge.js:4:5\n@tauri://localhost/assets/index-Zz9Yy8Xx.js:1:230`;
  const named = new Error(s); named.name = s;
  const facts: Facts = { version: s, system: s, system_version: s, apple: s, memory_gb: s, free_gb: { [s]: 1 }, bots: s, paper: [s] };
  did.screen('bot/:file/report'); did.screen(`bot/${s}/report`); did.started(s); did.started('test.start'); did.ended('test.start', s); did.ended('test.start', 'done');
  did.refused('bots.write', s); did.refused(`${s}.start`, 'python'); did.started('nina_the_owner.start'); did.refused('bots.write', 'python'); did.uncaught(named); did.uncaught(s); did.uncaught({ message: s }); did.uncaught(chrome);
  for (const e of [chrome, safari, named, s, null, { stack: s }]) for (const f of [facts, null]) clean(`error with ${s}`, write(e, false, Date.now(), f));
  const t = write(safari, true, Date.now(), facts);
  ok('the place in our code is there', t.includes('Report-BcX12_-c.js line 3, column 12001\ncalled from index-Zz9Yy8Xx.js line 1, column 230'), t);
  ok('what did not fit is counted', /Left out\n6 lines/.test(t), t);
  ok('Chrome and Safari give the same places', places(chrome).join() === places(safari).join(), places(chrome).join());
}

// a report as it should be, and its two links
forget(); did.screen(''); did.screen('data/add'); did.started('market.download'); did.ended('market.download', 'failed');
for (let i = 0; i < 40; i++) did.refused('market.list', 'limited');
const t = write(new TypeError('x'), false, Date.now(), { version: '0.1.6', system: 'macOS', system_version: '26.5', apple: true, memory_gb: 16, free_gb: 41, bots: 12, paper: 1 });
for (const line of ['Truefill 0.1.6 on an Apple chip, macOS 26.5', '16 GB of memory, 41 GB of disk free', '12 bot files, 1 running on paper', 'opened the screen data add', 'market.download ended: failed']) ok(`says "${line}"`, t.includes(line), t);
ok('the same answer again is one line', t.split('market.list answered').length === 2, t);
ok('nothing left out, nothing said of it', !t.includes('Left out'));
for (const url of [mail(t), issue(t)]) ok('a link holds the whole text and nothing a shell reads', !!url && /^[A-Za-z0-9:/?&=._%@-]+$/.test(url) && decodeURIComponent(url).includes(t), String(url));
ok('a text too long for a link is said', mail('x'.repeat(9000)) === null);
// what a person types: a word in Search, a market, a file, a note, sent through the app's own `rpc`, answered and refused
let no = false;
(globalThis as any).window ??= {};
globalThis.fetch = (async () => new Response(JSON.stringify(no ? { ok: false, error: { code: 'not_found', message: SECRETS.join(' ') } } : { ok: true, result: { job: SECRETS[0] + Math.random(), name: SECRETS[1] } }))) as any;
const last = () => write(new Error('x'), false, Date.now(), null);
for (const s of SECRETS) for (no of [false, true]) {
  forget();
  for (const cmd of ['app.search', 'market.list', 'market.download', 'bots.new', 'test.start', 'notify.add']) await rpc(cmd, { q: s, symbol: s, venue: s, file: s, name: s, text: s, code: s }).catch(() => {});
  clean(`typed "${s}"`, last());
  ok('the command itself is told', last().includes(no ? 'app.search answered with an error: not_found' : 'started app.search'), last());
}
// every address of the app with typed words in all of its places
const routes: Route[] = [];
for await (const f of new Bun.Glob('*/index.ts*').scan(import.meta.dir + '/../app/src/screens')) for (const m of (await Bun.file(`${import.meta.dir}/../app/src/screens/${f}`).text()).matchAll(/path: '([^']*)'/g)) routes.push({ path: m[1], screen: (() => null) as any });
ok('the screens of the app were found', routes.length > 25 && routes.some((r) => r.path.includes(':')), String(routes.length));
know(routes);
for (const s of SECRETS) for (const r of routes) {
  forget();
  const hit = match(routes, r.path.split('/').map((p) => (p[0] === ':' ? encodeURIComponent(s) : p)).join('/'));
  ok(`${r.path} is found`, !!hit); if (hit) did.screen(hit.route.path);
  clean(`the screen ${r.path} on "${s}"`, last());
}
// a long day: only the newest are told
forget(); for (let i = 0; i < 5000; i++) { did.screen(routes[i % routes.length].path); did.started('test.start'); }
ok('the last things are capped', last().split('The last things Truefill did\n')[1].split('\n\n')[0].split('\n').length === MOST, last());
// one clock: the name of the saved file has the time of the text
const when = new Date(2026, 11, 22, 21, 14).getTime();
ok('the file and the text have one clock', stamp(when) === '2026-12-22-2114' && write(new Error('x'), false, when, null, when).includes('on 22 Dec 2026 at 21:14, its own time.'), stamp(when));

// the two lists are the host's own: one that is new there would only ever be counted as left out
const root = import.meta.dir + '/../crates/host/src', rust = async (p: string) => await Bun.file(`${root}/${p}`).text();
const route = (await rust('cmd/mod.rs')).split('pub fn route')[1].split('_ => Err')[0];
for (const m of route.matchAll(/"([a-z]+)"(?= \||\s*=>| if)/g)) ok(`the area ${m[1]} of the host is known`, AREAS.includes(m[1]));
let codes = 0;
for await (const f of new Bun.Glob('**/*.rs').scan(root)) for (const m of (await rust(f)).matchAll(/Fail::new\("([a-z_]+)"/g)) { codes++; ok(`the code ${m[1]} of ${f} is known`, CODES.includes(m[1])); }
for (const m of (await rust('ctx.rs')).split('let code = match &e')[1].split(';')[0].matchAll(/=> "([a-z_]+)"/g)) { codes++; ok(`the code ${m[1]} of a venue is known`, CODES.includes(m[1])); }
ok('the codes of the host were found', codes > 25, String(codes));
if (bad) { console.log(`${bad} failed`); process.exit(1); }
console.log(`the error report holds nothing of the person's: ${SECRETS.length} made-up words, every place\n\n${t}`);
