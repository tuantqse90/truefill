// The window: the top bar (Chart, Bots, Paper, Data, Docs, search, settings), the screen of the current route, the footer
// with the venues. Every area brings its own routes from screens/<area>/index.ts.
import { createContext, Suspense, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import { dtime } from './fmt';
import { A, go, match, Route, useRoute } from './router';
import { otherOpen, rpc, useEvents } from './rpc';
import { setTheme, Theme } from './theme';
import { Icon, IconName, Mark, Note } from './ui';
import { Fault } from './ui/Fault';
import { did, know } from './ui/report';
import chart, { Overlays } from './screens/chart';
import ind from './screens/ind';
import combine from './screens/combine';
import bots from './screens/bots';
import bring from './screens/bring';
import test from './screens/test';
import fill from './screens/fill';
import paper from './screens/paper';
import quote from './screens/quote';
import update from './screens/update';
import data from './screens/data';
import docs from './screens/docs';
import start from './screens/start';
import settings from './screens/settings';
import { HERE, MAC, TRAY } from './ui/os';

const ROUTES: Route[] = [...chart, ...ind, ...combine, ...bots, ...bring, ...test, ...fill, ...paper, ...quote, ...data, ...docs, ...start, ...settings, ...update];
know(ROUTES);

export type AppState = {
  version: string;
  settings: { theme: Theme; cash: number; unseen_days: number; lev: number; fees: Record<string, number>; market: { venue: string; symbol: string; tf: string }; chart: { indicators: any[]; tabs: { venue: string; symbol: string; tf: string }[]; bot: string | null }; notify: Record<string, boolean>; setup_done: boolean; [k: string]: any };
  markets_held: number; indicators: number; folder: string;
};
export type Venue = { id: string; name: string; timeframes: string[]; state: 'ok' | 'offline' | 'banned' | 'region' | 'unknown'; checked: number | null; why: string | null; banned_until?: number | null; reach?: Record<string, number>; /** where its past order books come from; null: it gives none */ past?: 'files' | 'chain' | null };
type Ctx = { state: AppState; venues: Venue[]; reload: () => Promise<void>; set: (change: Record<string, unknown>) => Promise<void>; overlay: string | null; open: (o: string | null) => void };
const AppCtx = createContext<Ctx | null>(null);
/** The app's state (settings, venues) and the way to change settings or open an overlay ('search', 'notifications'). */
export function useApp(): Ctx { const c = useContext(AppCtx); if (!c) throw new Error('useApp outside the app'); return c; }

const NAV: [Route['nav'] & string, string, IconName][] = [['Chart', '', 'chart'], ['Bots', 'bots', 'bot'], ['Paper', 'paper', 'play'], ['Data', 'data', 'db'], ['Docs', 'docs', 'book']];
const inApp = () => !!(window as any).__TAURI_INTERNALS__;

function Top({ active }: { active?: string }) {
  const { open } = useApp();
  // the bell's dot: asked when the app opens, when the host says something new, and when the list was read
  const [unread, setUnread] = useState(0);
  const count = useCallback(() => { rpc<{ unread: number }>('notify.list').then((n) => setUnread(n.unread), () => {}); }, []);
  useEffect(() => { count(); window.addEventListener('truefill:notes', count); return () => window.removeEventListener('truefill:notes', count); }, [count]);
  useEvents((e) => { if (e.kind === 'notify') count(); });
  return (
    <header data-tauri-drag-region style={{ height: 52, flex: 'none', display: 'flex', alignItems: 'center', gap: 16, padding: '0 16px', paddingLeft: inApp() && MAC ? 84 : 16, borderBottom: '1px solid var(--ln)', fontSize: 12.5, boxSizing: 'border-box' }}>
      {inApp() ? null : <div style={{ display: 'flex', gap: 8 }} aria-hidden="true">{['#EC6A5E', '#F4BF4F', '#61C554'].map((c) => <span key={c} style={{ width: 12, height: 12, borderRadius: '50%', background: c }} />)}</div>}
      <A to="" style={{ display: 'flex', alignItems: 'center', gap: 8, fontWeight: 650, fontSize: 15, letterSpacing: '-.01em', color: 'var(--ink)' }}><Mark s={18} />Truefill</A>
      <nav style={{ display: 'flex', gap: 2 }}>
        {NAV.map(([n, to, i]) => <A key={n} to={to} style={{ display: 'flex', alignItems: 'center', gap: 7, height: 28, padding: '0 13px', borderRadius: 6, fontWeight: n === active ? 600 : 500, color: n === active ? 'var(--ink)' : 'var(--mid)', background: n === active ? 'var(--rai)' : 'transparent' }}><Icon n={i} s={15} />{n}</A>)}
      </nav>
      <span style={{ flex: 1 }} data-tauri-drag-region />
      <button type="button" onClick={() => open('search')} style={{ display: 'flex', alignItems: 'center', gap: 9, width: 270, height: 32, boxSizing: 'border-box', padding: '0 10px', borderRadius: 8, border: 0, background: 'var(--rai)', color: 'var(--low)', fontSize: 12.5 }}><Icon n="search" s={14} />Search<span style={{ flex: 1 }} /><span>{MAC ? '⌘K' : 'Ctrl K'}</span></button>
      <button type="button" aria-label={unread ? `Notifications, ${unread} not read` : 'Notifications'} onClick={() => open('notifications')} style={{ position: 'relative', width: 32, height: 32, display: 'grid', placeItems: 'center', color: 'var(--mid)', border: 0, background: 'transparent' }}><Icon n="bell" s={17} />{unread ? <span style={{ position: 'absolute', top: 5, right: 5, width: 8, height: 8, borderRadius: '50%', background: 'var(--yel)', outline: '2px solid var(--app)' }} /> : null}</button>
      <A to="settings" label="Settings" style={{ width: 32, height: 32, display: 'grid', placeItems: 'center', color: 'var(--mid)' }}><Icon n="gear" s={17} /></A>
    </header>
  );
}

function Foot({ venues }: { venues: Venue[] }) {
  const [t, setT] = useState<number | null>(null);
  // the newest bar held, asked again whenever a market's data changes (the Chart brings its market up to date as it opens)
  const ask = useCallback(() => { rpc<any[]>('market.held').then((h) => setT(h.reduce((m, x) => Math.max(m, x.last || 0), 0) || null), () => {}); }, []);
  useEffect(ask, [ask]);
  const due = useRef<any>(null);
  useEvents((e) => { if (e.kind !== 'data' || due.current) return; due.current = setTimeout(() => { due.current = null; ask(); }, 400); });
  useEffect(() => () => clearTimeout(due.current), []);
  // #742: the Chart, tests, paper and alerts top their candles up without a 'data' event, so the newest bar is also asked
  // again each minute while the window is seen, and when it comes back
  useEffect(() => {
    const seen = () => { if (document.visibilityState === 'visible') ask(); };
    const id = window.setInterval(seen, 60_000);
    document.addEventListener('visibilitychange', seen);
    window.addEventListener('focus', seen);
    return () => { window.clearInterval(id); document.removeEventListener('visibilitychange', seen); window.removeEventListener('focus', seen); };
  }, [ask]);
  const dot = (s: Venue['state']) => (s === 'ok' ? 'var(--up)' : s === 'unknown' ? 'var(--low)' : 'var(--dn)');
  return (
    <footer style={{ height: 26, flex: 'none', display: 'flex', alignItems: 'center', gap: 18, padding: '0 16px', borderTop: '1px solid var(--ln)', fontSize: 11.5, color: 'var(--low)' }}>
      {venues.map((v) => <span key={v.id} title={v.why || undefined} style={{ display: 'flex', alignItems: 'center', gap: 6 }}><span style={{ width: 6, height: 6, borderRadius: '50%', background: dot(v.state) }} />{v.name}{v.state === 'offline' ? ', offline' : v.state === 'banned' ? ', paused' : v.state === 'region' ? ', not in your region' : ''}</span>)}
      <span style={{ flex: 1 }} />
      {t ? <span title="Of all the markets on it, not only the one you see">Newest candle on {HERE}: {dtime(t)} UTC</span> : null}
    </footer>
  );
}

export function App() {
  const { path, query } = useRoute();
  const [state, setState] = useState<AppState | null>(null), [venues, setVenues] = useState<Venue[]>([]), [err, setErr] = useState<string | null>(null), [overlay, open] = useState<string | null>(null);
  const [other, setOther] = useState<{ version: string | null } | null>(null);
  const reload = useCallback(async () => {
    try { const s = await rpc<AppState>('app.state'); setState(s); setTheme(s.settings.theme); setVenues(await rpc<Venue[]>('market.venues')); setErr(null); setOther(null); } catch (e: any) {
      if (e.code !== 'waits') { setErr(e.message || String(e)); return; }
      // another Truefill is at work on this data: this one starts once it is gone (or it is just starting: asked again at once)
      const o = await otherOpen().catch(() => null);
      if (o) setOther(o);
      setTimeout(() => void reload(), o ? 2000 : 250);
    }
  }, []);
  useEffect(() => { void reload(); }, [reload]);
  // The first time the app opens it starts on the set-up screen (markets, paper money, look; it can be skipped).
  // The first time an updated app opens it starts on What's new (the host says when: `update.state` `whats_new`).
  const first = useRef(true);
  useEffect(() => {
    if (!state || !first.current) return;
    first.current = false;
    if (path !== '') return;
    if (!state.settings.setup_done) { go('setup', true); void rpc('update.state').catch(() => {}); return; }
    void rpc<{ whats_new: boolean }>('update.state').then((u) => { if (u.whats_new && location.hash.replace(/^#\/?/, '') === '') go('update'); }).catch(() => {});
  }, [state, path]);
  // Once at start, ask each venue for its market list (kept an hour on disk): search then finds every market, and
  // the dots at the bottom say which venues answer. One venue after the other, never in a burst.
  useEffect(() => {
    let live = true;
    void (async () => {
      let ids: string[] = [];
      try { ids = (await rpc<Venue[]>('market.venues')).map((v) => v.id); } catch { return; }
      for (const id of ids) { if (!live) return; try { await rpc('market.list', { venue: id, max_age: 3600 }); } catch { /* the dot says it */ } }
      if (live) try { setVenues(await rpc<Venue[]>('market.venues')); } catch { /* keep the old dots */ }
    })();
    return () => { live = false; };
  }, []);
  useEvents((e) => { if (e.kind === 'venue') void reload(); });
  useEffect(() => {
    const f = (e: KeyboardEvent) => { if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') { e.preventDefault(); open((o) => (o === 'search' ? null : 'search')); } else if (e.key === 'Escape') open(null); };
    window.addEventListener('keydown', f);
    return () => window.removeEventListener('keydown', f);
  }, []);
  useEffect(() => { open(null); }, [path]);
  const set = useCallback(async (change: Record<string, unknown>) => { const s = await rpc<AppState['settings']>('settings.set', change); setState((p) => (p ? { ...p, settings: s } : p)); setTheme(s.theme); }, []);
  const ctx = useMemo(() => (state ? { state, venues, reload, set, overlay, open } : null), [state, venues, reload, set, overlay]);
  const hit = match(ROUTES, path);
  const pattern = hit?.route.path;
  useEffect(() => { if (pattern !== undefined) did.screen(pattern); }, [pattern]);
  useEffect(() => { document.title = hit?.route.title ? `${hit.route.title}, Truefill` : 'Truefill'; }, [hit?.route.title]);
  if (other && !state) return (
    <div style={{ height: '100%', display: 'flex' }} data-tauri-drag-region>
      <Note title="Another Truefill is open">
        {other.version ? `Truefill ${other.version}` : 'It'} has your bots and data now. Two at once would run every paper bot twice, so this one waits.
        Click its icon in the {TRAY} and choose Quit Truefill. This one starts then.
      </Note>
    </div>
  );
  if (err && !state) return <div style={{ height: '100%', display: 'flex' }}><Note title="Truefill could not start" tone="dn">{err}</Note></div>;
  if (!ctx) return null;
  const S = hit?.route.screen;
  // a screen that stops is caught here, so the top bar stays; another address clears it
  const body = S ? <Fault at={path}><Suspense fallback={null}><S params={hit!.params} query={query} /></Suspense></Fault> : <Note title="There is no such screen" action={<A to="" style={{ color: 'var(--up)' }}>Back to the chart</A>} />;
  return (
    <AppCtx.Provider value={ctx}>
      {hit?.route.bare ? <div style={{ height: '100%', display: 'flex', flexDirection: 'column', minHeight: 0 }}>{body}</div> : (
        <div style={{ width: '100%', minWidth: 1240, height: '100%', boxSizing: 'border-box', display: 'flex', flexDirection: 'column', overflow: 'hidden' }}>
          <Top active={hit?.route.nav} />
          <div style={{ flex: 1, minHeight: 0, minWidth: 0, display: 'flex', flexDirection: 'column' }}>{body}</div>
          <Foot venues={venues} />
        </div>
      )}
      <Overlays />
    </AppCtx.Provider>
  );
}

/** The frame of a normal screen: 8 px gaps, panels with 10 px corners. Screens put their grid in it. */
export const GRID = { flex: 1, minHeight: 0, display: 'grid', gap: 8, padding: 8, boxSizing: 'border-box' } as const;
/** The rounded corners of a panel inside the grid. */
export const R = { borderRadius: 10 } as const;
