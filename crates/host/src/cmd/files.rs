//! `files.*`: what the app keeps on this machine, for the screen Your files and for Settings.
//!
//! * `files.local`: how many bots, tests, paper bots and markets there are, and their sizes.
//! * `files.open_folder`: the app's folder, or one file of it, in Finder (Explorer on Windows).
//! * `files.export`: the person's own work in one zip.
//!
//! Up to 0.1.4 the app had an account: a name, and a random key in the system keychain. It is gone (Dec 2026). Somebody who
//! made one still has `account.json`, perhaps `account.known.json`, and the keychain item `xyz.truefill.account`: nothing
//! reads them, nothing removes them, and an export leaves them out as it always did.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Value};

use crate::ctx::{failed, now_ms, write_atomic, Host, Res};

pub fn call(h: &Arc<Host>, verb: &str, a: &Value) -> Res {
    match verb {
        "local" => Ok(local(h)),
        "open_folder" => open_folder(h, a),
        "export" => export(h),
        _ => super::unknown("files", verb),
    }
}

/// Files and bytes under a folder. Links are not followed.
fn weigh(p: &Path, depth: usize) -> (u64, u64) {
    let (mut files, mut bytes) = (0, 0);
    let Ok(dir) = std::fs::read_dir(p) else { return (0, 0) };
    for e in dir.filter_map(|e| e.ok()) {
        let Ok(m) = e.metadata() else { continue };
        if m.is_dir() { if depth < 12 { let (f, b) = weigh(&e.path(), depth + 1); files += f; bytes += b; } }
        else if m.is_file() { files += 1; bytes += m.len(); }
    }
    (files, bytes)
}

/// Files in a folder (not below it) whose name passes `keep`, and their bytes.
fn count(p: &Path, keep: impl Fn(&str) -> bool) -> (u64, u64) {
    let Ok(dir) = std::fs::read_dir(p) else { return (0, 0) };
    dir.filter_map(|e| e.ok()).filter(|e| e.file_name().to_str().map(|n| !n.starts_with('.') && keep(n)).unwrap_or(false))
        .filter_map(|e| e.metadata().ok()).filter(|m| m.is_file()).fold((0, 0), |(n, b), m| (n + 1, b + m.len()))
}

/// How many markets are on this Mac: a market counts once, whatever timeframes are held of it.
pub fn markets(h: &Host) -> usize {
    h.store.held().into_iter().map(|x| (x.venue, x.symbol)).collect::<std::collections::HashSet<_>>().len()
}

fn local(h: &Host) -> Value {
    let (bots, bots_bytes) = count(&h.path("bots"), |n| n.ends_with(".py"));
    let (tests, _) = count(&h.path("tests"), |n| n.ends_with(".json") && n != "index.json");
    let (_, tests_bytes) = weigh(&h.path("tests"), 0);
    let (paper, _) = count(&h.path("paper"), |n| n.ends_with(".json"));
    let (_, data_bytes) = weigh(&h.path("data"), 0);
    let (_, tapes_bytes) = weigh(&h.path("tapes"), 0);
    let (_, all) = weigh(&h.path(""), 0);
    json!({
        "folder": h.cfg.root.display().to_string(),
        "bots": { "files": bots, "bytes": bots_bytes },
        "tests": { "count": tests, "bytes": tests_bytes },
        "paper": { "count": paper },
        "data": { "markets": markets(h), "bytes": data_bytes },
        "recordings": { "bytes": tapes_bytes },
        "other_bytes": all.saturating_sub(bots_bytes + tests_bytes + data_bytes + tapes_bytes),
        "bytes": all,
    })
}

/// The folders an export takes (the files in them, no folder below them), and what is left where it is: market data and
/// the book's recordings (they are large, and most recordings can not be loaded again: README.txt says so), the rules of
/// Combine, the cache, earlier exports, and what an account of 0.1.4 or older left behind.
const EXPORTED: [&str; 8] = ["bots", "indicators", "tests", "optimise", "fills", "paper", "quotes", "brought"];

/// `files.export`: the person's own work in one zip under `exports/`: bots, own indicators, tests, optimise
/// results, true fill answers, paper bots, market making runs, brought lists of trades, the settings, both kinds of alert, and the paper journal as a CSV. `{path, name, files, bytes}`.
fn export(h: &Arc<Host>) -> Res {
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for dir in EXPORTED {
        let Ok(list) = std::fs::read_dir(h.path(dir)) else { continue };
        let mut names: Vec<String> = list.filter_map(|e| e.ok()).filter(|e| e.metadata().map(|m| m.is_file()).unwrap_or(false))
            .filter_map(|e| e.file_name().to_str().map(String::from)).filter(|n| !n.starts_with('.') && !n.ends_with(".tmp")).collect();
        names.sort();
        for n in names { if let Ok(b) = std::fs::read(h.path(dir).join(&n)) { files.push((format!("{dir}/{n}"), b)); } }
    }
    for f in ["settings.json", "alerts.json", "crossings.json"] { if let Ok(b) = std::fs::read(h.path(f)) { files.push((f.into(), b)); } }
    let kept = files.len();
    files.push(("journal.csv".into(), super::paper::journal_csv(h).into_bytes()));
    files.push(("README.txt".into(), format!("Truefill export, {} files.\n\nbots/        your bots (Python)\nindicators/  your own indicators (Python)\ntests/       saved tests\noptimise/    the last optimise run of each bot\nfills/       the last true fill check of each bot\npaper/       paper bots: their state and the code each one runs\nquotes/      market making: tests on recordings and the quote bots on paper\nbrought/     trades of other testers and their prices on the real book\nsettings.json\nalerts.json  the Tell me at 80% alerts that are on\ncrossings.json  the Tell me when alerts: a price crossing a line or an indicator\njournal.csv  every entry and exit of the paper bots, oldest first\n\nNot here: candles, order book recordings, a folder of helper files beside a bot, and the rules of Combine.\nCandles of a venue download again. Candles you imported and most recordings can not be loaded again.\nTo move to another computer, copy Truefill's whole data folder instead of this zip.\n\nTo bring it back, copy the folders into Truefill's data folder (Your files, Every file, Open in {}).\n", kept, if cfg!(target_os = "macos") { "Finder" } else if cfg!(windows) { "File Explorer" } else { "the file manager" }).into_bytes()));
    let now = now_ms();
    let (y, m, d, hh, mm) = super::test::civil(now);
    let zip = crate::zip::pack(&files, (y, m, d, hh, mm)).map_err(|e| failed(format!("The export could not be packed: {e}.")))?;
    std::fs::create_dir_all(h.path("exports")).map_err(|e| failed(format!("The export could not be saved: {e}.")))?;
    let name = format!("truefill-{y:04}-{m:02}-{d:02}-{hh:02}{mm:02}.zip");
    let p = h.path("exports").join(&name);
    write_atomic(&p, &zip).map_err(|e| failed(format!("The export could not be saved: {e}.")))?;
    Ok(json!({ "path": p.display().to_string(), "name": name, "files": files.len(), "bytes": zip.len() }))
}

/// Show the app's folder in Finder (Explorer on Windows); with `path`, a file of that folder, selected.
fn open_folder(h: &Host, a: &Value) -> Res {
    let tool = if cfg!(target_os = "macos") { "open" } else if cfg!(target_os = "windows") { "explorer" } else { "xdg-open" };
    let mut cmd = std::process::Command::new(tool);
    // only a file inside the data folder is shown
    match a["path"].as_str().map(PathBuf::from).filter(|p| p.starts_with(&h.cfg.root) && !p.components().any(|c| c == std::path::Component::ParentDir) && p.exists()) {
        Some(p) if cfg!(target_os = "macos") => { cmd.arg("-R").arg(p); }
        Some(p) if cfg!(target_os = "windows") => { cmd.arg(format!("/select,{}", p.display())); }
        Some(p) => { cmd.arg(p.parent().unwrap_or(&h.cfg.root)); }
        None => { cmd.arg(&h.cfg.root); }
    }
    let done = cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
    match done {
        // Explorer answers 1 even when the window opened.
        Ok(s) if s.success() || cfg!(target_os = "windows") => Ok(json!({ "ok": true, "folder": h.cfg.root.display().to_string() })),
        _ => Err(failed(format!("The folder could not be opened. It is at {}.", h.cfg.root.display()))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("truefill-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        root
    }
    fn open(root: &Path) -> Arc<Host> { Host::open(crate::ctx::Config { root: root.into(), python: "python3".into(), pythonpath: None }).unwrap() }

    #[test]
    fn export_takes_the_tell_me_when_alerts_too() {
        let root = folder("export");
        let h = open(&root);
        let before = export(&h).unwrap()["files"].as_u64().unwrap();
        std::fs::write(root.join("crossings.json"), b"[]").unwrap();
        let after = export(&h).unwrap();
        assert_eq!(after["files"].as_u64().unwrap(), before + 1);
        let zip = std::fs::read(after["path"].as_str().unwrap()).unwrap();
        assert!(zip.windows(14).any(|w| w == b"crossings.json"));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A folder as 0.1.3 left it, with an account (the two account files are what its own code wrote): a new version opens
    /// it and every file is there as it was, byte for byte.
    #[test]
    fn a_folder_with_an_account_of_an_older_version_stays_as_it_was() {
        let root = folder("had-account");
        let old: [(&str, &str); 9] = [
            ("account.json", r#"{"created":1797940653817,"id":"e01e252bb541695c","key_saved":null,"name":"Somebody"}"#),
            ("account.known.json", r#"[{"created":1797940653810,"id":"ca114dfe90831335","key_saved":null,"name":"First one"}]"#),
            ("account.secret", "not a key"),
            ("bots/mine.py", "from truefill import Bot\n\n\nclass Mine(Bot):\n    def on_bar(self, bar):\n        self.buy()\n"),
            ("indicators/own.py", "# mine\n"),
            ("tests/20261220-1.json", r#"{"id":"20261220-1","net":12.5}"#),
            ("optimise/mine.json", "{}"),
            ("fills/mine.json", "{}"),
            ("settings.json", r#"{"cash":2500,"setup_done":true}"#),
        ];
        for (f, text) in old { std::fs::create_dir_all(root.join(f).parent().unwrap()).unwrap(); std::fs::write(root.join(f), text).unwrap(); }
        let h = open(&root);
        let call = |m: &str, a: Value| crate::dispatch(&h, m, a);
        let state = call("app.state", json!({}));
        assert_eq!((state["ok"].as_bool(), state["result"]["settings"]["cash"].as_f64(), state["result"].get("account")), (Some(true), Some(2500.0), None), "{state}");
        let local = call("files.local", json!({}));
        assert!(local["result"]["bots"]["files"].as_u64() >= Some(1) && local["result"]["tests"]["count"] == 1, "{local}");
        // the zip takes the person's work and nothing of the account
        let zip = call("files.export", json!({}));
        let bytes = std::fs::read(zip["result"]["path"].as_str().unwrap()).unwrap();
        let has = |w: &str| bytes.windows(w.len()).any(|x| x == w.as_bytes());
        assert!(has("bots/mine.py") && has("tests/20261220-1.json") && has("indicators/own.py"));
        assert!(!has("account."), "the zip names a file of the account");
        // the old commands are gone, in words, and nothing on the disk moved
        assert_eq!(call("account.get", json!({}))["ok"], false);
        for (f, text) in old { assert_eq!(std::fs::read_to_string(root.join(f)).unwrap(), text, "{f}"); }
        let _ = std::fs::remove_dir_all(&root);
    }
}
