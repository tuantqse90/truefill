//! Bots run in their own Python processes, never inside the app. A process that hangs or dies is killed and
//! replaced; the app only ever waits with a limit.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::ctx::{failed, Config, Fail};

struct Proc {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    err: Arc<Mutex<String>>,
}

impl Drop for Proc {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub struct Workers {
    python: PathBuf,
    pythonpath: Option<PathBuf>,
    cwd: PathBuf,
    idle: Mutex<Vec<Proc>>,
}

impl Workers {
    pub fn new(cfg: &Config) -> Workers {
        Workers { python: cfg.python.clone(), pythonpath: cfg.pythonpath.clone(), cwd: cfg.root.join("bots"), idle: Mutex::new(Vec::new()) }
    }

    fn spawn(&self) -> Result<Proc, Fail> {
        let mut c = Command::new(&self.python);
        c.args(["-m", "truefill.worker"]).current_dir(&self.cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
            .env("PYTHONDONTWRITEBYTECODE", "1").env("PYTHONUNBUFFERED", "1").env("PYTHONIOENCODING", "utf-8").env_remove("PYTHONHOME").env_remove("PYTHONSTARTUP");
        match &self.pythonpath { Some(p) => { c.env("PYTHONPATH", p); } None => { c.env_remove("PYTHONPATH"); } }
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
        Ok(Proc { child, stdin, lines, err })
    }

    /// Send one command to a bot process and wait for its answer: at most `limit`, and not past `cancel`.
    /// The answer is the worker's own (`{ok, result, printed}` or `{ok: false, error: {type, message, file, line, …}}`):
    /// a mistake in the bot is an answer, not a failure. A failure is the process not starting, dying or running out of time.
    /// `on_event` hears the progress lines it sends while it works.
    pub fn call(&self, cmd: &Value, limit: Duration, cancel: Option<&AtomicBool>, on_event: &mut dyn FnMut(&Value)) -> Result<Value, Fail> {
        let mut p = match self.idle.lock().unwrap().pop() { Some(p) => p, None => self.spawn()? };
        while p.lines.try_recv().is_ok() {}
        let mut line = serde_json::to_string(cmd)?;
        line.push('\n');
        if p.stdin.write_all(line.as_bytes()).and_then(|_| p.stdin.flush()).is_err() {
            // it died while idle: one fresh process, one more try
            p = self.spawn()?;
            p.stdin.write_all(line.as_bytes()).and_then(|_| p.stdin.flush()).map_err(|e| failed(format!("the bot's process is not listening: {e}")))?;
        }
        let end = Instant::now() + limit;
        loop {
            if cancel.map(|c| c.load(Ordering::Relaxed)).unwrap_or(false) { return Err(Fail::new("cancelled", "Stopped")); }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() { return Err(Fail::new("timeout", format!("The bot did not finish in {} seconds, so it was stopped. A loop that never ends is the usual cause.", limit.as_secs().max(1)))); }
            match p.lines.recv_timeout(left.min(Duration::from_millis(100))) {
                Ok(l) => {
                    let Ok(v) = serde_json::from_str::<Value>(&l) else { continue };
                    if v.get("event").is_some() { on_event(&v); continue; }
                    if v.get("ok").is_some() { self.idle.lock().unwrap().push(p); return Ok(v); }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    std::thread::sleep(Duration::from_millis(50));
                    let tail = p.err.lock().unwrap().trim().to_string();
                    let last = tail.lines().last().unwrap_or("").to_string();
                    return Err(Fail::new("crashed", if last.is_empty() { "The bot's process ended before it answered.".to_string() } else { format!("The bot's process ended: {last}") }).with(Value::String(tail)));
                }
            }
        }
    }

    /// Stop every idle process (on quit).
    pub fn stop(&self) { self.idle.lock().unwrap().clear(); }
}
