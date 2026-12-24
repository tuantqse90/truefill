// The one way a screen talks to the host: rpc('area.verb', args). In the app it goes through Tauri, in a browser
// through the development bridge. A screen never computes a figure itself; it asks.
import { useCallback, useEffect, useRef, useState } from 'react';
import { did } from './ui/report';

export class RpcError extends Error {
  code: string; detail: unknown;
  constructor(code: string, message: string, detail?: unknown) { super(message); this.name = 'RpcError'; this.code = code; this.detail = detail; }
}

type Answer = { ok: true; result: any } | { ok: false; error: { code: string; message: string; detail?: unknown } };
const tauri = (): ((cmd: string, args: any) => Promise<any>) | null => (window as any).__TAURI_INTERNALS__?.invoke ?? null;

/** The command each job came from, for the last lines of an error report. */
const JOBS = new Map<string, string>();

export async function rpc<T = any>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  let a: Answer;
  const inv = tauri();
  if (inv) a = await inv('rpc', { cmd, args });
  else {
    const r = await fetch('/rpc', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ cmd, args }) });
    if (!r.ok) throw new RpcError('bridge', `The host did not answer (${r.status}).`);
    a = await r.json();
  }
  if (!a.ok) { did.refused(cmd, a.error.code); throw new RpcError(a.error.code, a.error.message, a.error.detail); }
  if (typeof a.result?.job === 'string' && !JOBS.has(a.result.job)) { JOBS.set(a.result.job, cmd); did.started(cmd); }
  return a.result as T;
}

/** The app only: another Truefill at work on the same data, which this copy waits for (owner.rs). Null = none, or not yet told. */
export async function otherOpen(): Promise<{ version: string | null } | null> {
  const inv = tauri();
  return inv ? await inv('other_open', {}) : null;
}

export type Market = { venue: string; symbol: string; tf: string };

export type Loaded<T> = { data: T | null; error: RpcError | null; loading: boolean; reload: () => void };

/** Ask once, and again when `deps` change. A newer question's answer always wins over an older one's. */
export function useRpc<T = any>(cmd: string | null, args: Record<string, unknown> = {}, deps: unknown[] = []): Loaded<T> {
  const [s, set] = useState<{ data: T | null; error: RpcError | null; loading: boolean }>({ data: null, error: null, loading: !!cmd });
  const turn = useRef(0), [again, setAgain] = useState(0);
  useEffect(() => {
    if (!cmd) { set({ data: null, error: null, loading: false }); return; }
    const me = ++turn.current;
    set((p) => ({ ...p, loading: true }));
    rpc<T>(cmd, args).then((data) => { if (me === turn.current) set({ data, error: null, loading: false }); }, (error) => { if (me === turn.current) set({ data: null, error, loading: false }); });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [cmd, again, ...deps]);
  return { ...s, reload: useCallback(() => setAgain((n) => n + 1), []) };
}

export type Job<R = any, Pr = any> = { id: string; kind: string; about: any; state: 'running' | 'done' | 'failed' | 'cancelled'; progress: Pr | null; started: number; ended: number; result: R | null; error: { code: string; message: string; detail?: any } | null };

/** Follow a job until it ends: `onTick` hears every look at it. Resolves with the finished job (done, failed or cancelled). */
export async function follow<R = any, Pr = any>(id: string, onTick?: (j: Job<R, Pr>) => void, every = 150): Promise<Job<R, Pr>> {
  for (;;) {
    const j = await rpc<Job<R, Pr>>('job.get', { id });
    onTick?.(j);
    if (j.state !== 'running') { const from = JOBS.get(id); if (from) { JOBS.delete(id); did.ended(from, j.state); } return j; }
    await new Promise((r) => setTimeout(r, every));
  }
}

/** A job a screen starts and watches: `start(cmd, args)` runs it, `job` is its latest state, `stop()` cancels it. */
export function useJob<R = any, Pr = any>() {
  const [job, setJob] = useState<Job<R, Pr> | null>(null);
  const live = useRef(true);
  useEffect(() => { live.current = true; return () => { live.current = false; }; }, []);
  const start = useCallback(async (cmd: string, args: Record<string, unknown>) => {
    const { job: id } = await rpc<{ job: string }>(cmd, args);
    return follow<R, Pr>(id, (j) => { if (live.current) setJob(j); });
  }, []);
  const stop = useCallback(() => { if (job && job.state === 'running') void rpc('job.cancel', { id: job.id }); }, [job]);
  return { job, start, stop, clear: () => setJob(null) };
}

/** What happened in the host since we last asked (a job ended, a paper bot traded, a venue went quiet). */
export function useEvents(on: (e: { seq: number; t: number; kind: string; body: any }) => void, every = 1000) {
  const f = useRef(on); f.current = on;
  useEffect(() => {
    let after = -1, stop = false, timer: any;
    const tick = async () => {
      try {
        const r = await rpc<{ seq: number; events: any[] }>('app.events', { after: after < 0 ? 0 : after });
        if (after >= 0) r.events.forEach((e) => f.current(e));
        after = r.seq;
      } catch { /* the host is restarting: ask again next time */ }
      if (!stop) timer = setTimeout(tick, every);
    };
    void tick();
    return () => { stop = true; clearTimeout(timer); };
  }, [every]);
}
