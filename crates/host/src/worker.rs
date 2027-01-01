//! Bots run in their own Python processes, never inside the app. A process that hangs or dies is killed; the app only
//! ever waits with a limit. **One process per run**: what a bot imports and what it changes in the library stays in its
//! process, so a process that ran a bot's code never runs another (a helper file changed on disk was not read again,
//! and one bot's `truefill.ema = ...` changed the results of every other). Fresh ones wait ready, so a run starts as fast.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::ctx::{failed, Config, Fail};

/// How many started processes wait for the next run (a test and the chart's indicator may ask at the same time).
const READY: usize = 2;

type Kid = Arc<Mutex<Child>>;

/// Every process there is, a running one too: Quit has to end a bot whose loop never does.
#[derive(Default)]
struct All {
    closed: bool,
    kids: HashMap<u64, Kid>,
}

struct Proc {
    id: u64,
    child: Kid,
    all: Arc<Mutex<All>>,
    stdin: ChildStdin,
    lines: Receiver<String>,
    err: Arc<Mutex<String>>,
}

impl Drop for Proc {
    fn drop(&mut self) {
        end(&self.child);
        self.all.lock().unwrap().kids.remove(&self.id);
    }
}

fn end(child: &Kid) {
    let mut c = child.lock().unwrap();
    let _ = c.kill();
    let _ = c.wait();
}

pub struct Workers {
    python: PathBuf,
    pythonpath: Option<PathBuf>,
    cwd: PathBuf,
    ready: Mutex<Vec<Proc>>,
    all: Arc<Mutex<All>>,
    next: AtomicU64,
}

impl Workers {
    pub fn new(cfg: &Config) -> Workers {
        Workers { python: cfg.python.clone(), pythonpath: cfg.pythonpath.clone(), cwd: cfg.root.join("bots"), ready: Mutex::default(), all: Arc::default(), next: AtomicU64::new(1) }
    }

    fn spawn(&self) -> Result<Proc, Fail> {
        let mut c = Command::new(&self.python);
        c.args(["-m", "truefill.worker"]).current_dir(&self.cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
            .env("PYTHONDONTWRITEBYTECODE", "1").env("PYTHONUNBUFFERED", "1").env("PYTHONIOENCODING", "utf-8").env_remove("PYTHONHOME").env_remove("PYTHONSTARTUP")
            // the bots folder is added behind Python's own modules (worker.py): a bot saved as token.py or types.py stopped every bot
            .env("PYTHONSAFEPATH", "1")
            // the process ends when this pipe does, so none outlives the app, also after a crash
            .env("TRUEFILL_APP", "1");
        match &self.pythonpath { Some(p) => { c.env("PYTHONPATH", p); } None => { c.env_remove("PYTHONPATH"); } }
        // Windows: the app has no console, so each Python it starts would open a window of its own (CREATE_NO_WINDOW)
        #[cfg(windows)]
        { use std::os::windows::process::CommandExt; c.creation_flags(0x0800_0000); }
        let mut child = c.spawn().map_err(|e| Fail::new("python", format!("Python did not start ({}): {e}", self.python.display())))?;
        let stdin = child.stdin.take().ok_or_else(|| failed("no pipe to the bot's process"))?;
        let out = child.stdout.take().ok_or_else(|| failed("no pipe from the bot's process"))?;
        let mut errp = child.stderr.take().ok_or_else(|| failed("no pipe from the bot's process"))?;
        let (tx, lines) = channel();
        std::thread::spawn(move || { for l in BufReader::new(out).lines() { match l { Ok(l) => { if tx.send(l).is_err() { break; } } Err(_) => break } } });
        let err = Arc::new(Mutex::new(String::new()));
        let e2 = err.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = errp.read(&mut buf) {
                if n == 0 { break; }
                let mut s = e2.lock().unwrap();
                s.push_str(&String::from_utf8_lossy(&buf[..n]));
                if s.len() > 8000 { let cut = s.len() - 6000; let cut = (cut..s.len()).find(|i| s.is_char_boundary(*i)).unwrap_or(0); *s = s[cut..].to_string(); }
            }
        });
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let p = Proc { id, child: Arc::new(Mutex::new(child)), all: self.all.clone(), stdin, lines, err };
        let mut all = self.all.lock().unwrap();
        if all.closed { drop(all); return Err(Fail::new("cancelled", "Stopped")); }
        all.kids.insert(id, p.child.clone());
        drop(all);
        Ok(p)
    }

    /// A process no bot has touched, and others started for the runs after it.
    fn fresh(&self) -> Result<Proc, Fail> {
        let had = self.ready.lock().unwrap().pop();
        let p = match had { Some(p) => p, None => self.spawn()? };
        while self.ready.lock().unwrap().len() < READY {
            let Ok(q) = self.spawn() else { break };
            self.ready.lock().unwrap().insert(0, q);
        }
        Ok(p)
    }

    /// Send one command to a bot process and wait for its answer: at most `limit`, and not past `cancel`.
    /// The answer is the worker's own (`{ok, result, printed}` or `{ok: false, error: {type, message, file, line, …}}`):
    /// a mistake in the bot is an answer, not a failure. A failure is the process not starting, dying or running out of time.
    /// `on_event` hears the progress lines it sends while it works.
    pub fn call(&self, cmd: &Value, limit: Duration, cancel: Option<&AtomicBool>, on_event: &mut dyn FnMut(&Value)) -> Result<Value, Fail> {
        let mut p = self.fresh()?;
        let line = line_of(cmd)?;
        if send(&mut p, &line).is_err() {
            // it died while it waited: another one, one more try
            p = self.spawn()?;
            send(&mut p, &line).map_err(|e| failed(format!("the bot's process is not listening: {e}")))?;
        }
        wait(&p, cmd, limit, cancel, on_event)
    }

    /// A process of its own, for a bot that keeps what it knows between calls (a maker bot). It ends when dropped.
    pub fn own(&self) -> Result<Own, Fail> { Ok(Own(self.fresh()?)) }

    /// End every process, the ones at work too, and start no more (on quit).
    pub fn stop(&self) {
        let kids: Vec<Kid> = { let mut all = self.all.lock().unwrap(); all.closed = true; all.kids.values().cloned().collect() };
        for k in &kids { end(k); }
        self.ready.lock().unwrap().clear();
    }
}

/// A bot process that serves one run only ([`Workers::own`]). A call that fails leaves it unusable: the run stops.
pub struct Own(Proc);

impl Own {
    /// As [`Workers::call`], to this process.
    pub fn call(&mut self, cmd: &Value, limit: Duration, cancel: Option<&AtomicBool>, on_event: &mut dyn FnMut(&Value)) -> Result<Value, Fail> {
        let line = line_of(cmd)?;
        if send(&mut self.0, &line).is_err() { return Err(gone(&self.0)); }
        wait(&self.0, cmd, limit, cancel, on_event)
    }
}

fn line_of(cmd: &Value) -> Result<String, Fail> {
    let mut line = serde_json::to_string(cmd)?;
    line.push('\n');
    Ok(line)
}

fn send(p: &mut Proc, line: &str) -> std::io::Result<()> { p.stdin.write_all(line.as_bytes()).and_then(|_| p.stdin.flush()) }

/// The process ended: the last line it wrote to stderr says why.
fn gone(p: &Proc) -> Fail {
    std::thread::sleep(Duration::from_millis(50));
    let tail = p.err.lock().unwrap().trim().to_string();
    let last = tail.lines().last().unwrap_or("").to_string();
    Fail::new("crashed", if last.is_empty() { "The bot's process ended before it answered. It may have used too much memory: try fewer days.".to_string() } else { format!("The bot's process ended: {last}") }).with(Value::String(tail))
}

/// No answer in time, in words: no bot ran when the library's functions were asked for, or when a file was only loaded.
fn late(cmd: &Value, limit: Duration) -> Fail {
    let s = limit.as_secs().max(1);
    Fail::new("timeout", match cmd["cmd"].as_str() {
        Some("api") => format!("Python did not answer in {s} seconds. Try again."),
        // what a file defines is kept until the file changes, this answer too (cmd/bots.rs, `describe`)
        Some("describe") => format!("The file did not load in {s} seconds, so it was stopped. A loop outside the class may never end. It is tried again when the file changes."),
        _ => format!("The bot did not finish in {s} seconds, so it was stopped. It is a slow bot, or a loop that never ends."),
    })
}

fn wait(p: &Proc, cmd: &Value, limit: Duration, cancel: Option<&AtomicBool>, on_event: &mut dyn FnMut(&Value)) -> Result<Value, Fail> {
    let end = Instant::now() + limit;
    loop {
        if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) { return Err(Fail::new("cancelled", "Stopped")); }
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() { return Err(late(cmd, limit)); }
        match p.lines.recv_timeout(left.min(Duration::from_millis(100))) {
            Ok(l) => {
                let Ok(v) = serde_json::from_str::<Value>(&l) else { continue };
                if v.get("event").is_some() { on_event(&v); continue; }
                if v.get("ok").is_some() { return Ok(v); }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err(gone(p)),
        }
    }
}
