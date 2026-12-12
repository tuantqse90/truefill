//! Work that takes longer than a click: a download, an optimise run. The screen starts it, then asks how far it is.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

use crate::ctx::{missing, now_ms, Fail, Host, Res};

struct Cell {
    kind: String,
    about: Value,
    state: &'static str,
    progress: Value,
    result: Value,
    error: Value,
    started: i64,
    ended: i64,
}

#[derive(Default)]
pub struct Jobs {
    map: Mutex<HashMap<String, (Arc<Mutex<Cell>>, Arc<AtomicBool>)>>,
    seq: AtomicU64,
}

/// What a running job holds: a place to say how far it is, and the flag that says "stop".
pub struct Run {
    cell: Arc<Mutex<Cell>>,
    pub cancel: Arc<AtomicBool>,
}

impl Run {
    pub fn progress(&self, p: Value) { self.cell.lock().unwrap().progress = p; }
    pub fn cancelled(&self) -> bool { self.cancel.load(Ordering::Relaxed) }
}

impl Jobs {
    /// Start `work` on its own thread. `about` is whatever the screen wants back with the job (which bot, which market).
    pub fn start(&self, host: &Arc<Host>, kind: &str, about: Value, work: impl FnOnce(&Arc<Host>, &Run) -> Res + Send + 'static) -> String {
        let id = format!("j{}", self.seq.fetch_add(1, Ordering::Relaxed) + 1);
        let cell = Arc::new(Mutex::new(Cell { kind: kind.into(), about, state: "running", progress: Value::Null, result: Value::Null, error: Value::Null, started: now_ms(), ended: 0 }));
        let cancel = Arc::new(AtomicBool::new(false));
        self.map.lock().unwrap().insert(id.clone(), (cell.clone(), cancel.clone()));
        let (h, jid, k) = (host.clone(), id.clone(), kind.to_string());
        std::thread::Builder::new().name(format!("job-{kind}")).spawn(move || {
            let run = Run { cell: cell.clone(), cancel };
            let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&h, &run))).unwrap_or_else(|_| Err(Fail::new("crashed", "this stopped because of a fault in Truefill")));
            let mut c = cell.lock().unwrap();
            c.ended = now_ms();
            match out {
                Ok(v) => { c.state = if run.cancelled() { "cancelled" } else { "done" }; c.result = v; }
                Err(e) => { c.state = if run.cancelled() || e.code == "cancelled" { "cancelled" } else { "failed" }; c.error = e.json(); }
            }
            let state = c.state;
            drop(c);
            h.emit("job", json!({ "id": jid, "kind": k, "state": state }));
        }).expect("a thread can start");
        id
    }

    pub fn get(&self, id: &str) -> Res {
        let m = self.map.lock().unwrap();
        let (c, _) = m.get(id).ok_or_else(|| missing("that job is gone"))?;
        let out = show(id, &c.lock().unwrap(), true);
        Ok(out)
    }
    pub fn cancel(&self, id: &str) -> Res {
        let m = self.map.lock().unwrap();
        let (c, flag) = m.get(id).ok_or_else(|| missing("that job is gone"))?;
        flag.store(true, Ordering::Relaxed);
        let out = show(id, &c.lock().unwrap(), false);
        Ok(out)
    }
    /// Every job of one kind (or all), newest first, without results.
    pub fn list(&self, kind: Option<&str>) -> Value {
        let m = self.map.lock().unwrap();
        let mut v: Vec<Value> = m.iter().filter(|(_, (c, _))| kind.map(|k| c.lock().unwrap().kind == k).unwrap_or(true)).map(|(id, (c, _))| show(id, &c.lock().unwrap(), false)).collect();
        v.sort_by_key(|x| -x["started"].as_i64().unwrap_or(0));
        Value::Array(v)
    }
    /// Forget jobs that ended more than an hour ago.
    pub fn sweep(&self) {
        let t = now_ms() - 3_600_000;
        self.map.lock().unwrap().retain(|_, (c, _)| { let c = c.lock().unwrap(); c.state == "running" || c.ended > t });
    }
}

fn show(id: &str, c: &Cell, full: bool) -> Value {
    json!({ "id": id, "kind": c.kind, "about": c.about, "state": c.state, "progress": c.progress, "started": c.started, "ended": c.ended,
        "result": if full { c.result.clone() } else { Value::Null }, "error": c.error })
}
