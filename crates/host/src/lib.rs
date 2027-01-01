//! The host: everything the Truefill window can ask for, behind one function.
//!
//! `Host::dispatch("area.verb", args)` answers `{"ok": true, "result": …}` or `{"ok": false, "error": {code, message, detail}}`.
//! The Tauri shell and the development bridge both call it and nothing else, so a screen that works through the
//! bridge works in the app.

pub mod check;
pub mod cmd;
pub mod ctx;
pub mod jobs;
pub mod worker;
pub mod zip;

use std::sync::Arc;

use serde_json::{json, Value};

pub use ctx::{bad, failed, missing, Config, Fail, Host, Key, Res};

/// Answer one command. Never panics: a fault inside a command becomes an error answer.
pub fn dispatch(host: &Arc<Host>, cmd: &str, args: Value) -> Value {
    let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| cmd::route(host, cmd, &args)))
        .unwrap_or_else(|_| Err(Fail::new("crashed", "Truefill hit a fault doing that. Look whether it was done. If this comes again, close Truefill and open it.")));
    match out {
        Ok(v) => json!({ "ok": true, "result": v }),
        Err(e) => json!({ "ok": false, "error": e.json() }),
    }
}
