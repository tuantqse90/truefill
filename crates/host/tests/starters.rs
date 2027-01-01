//! Every starter bot, run as New bot runs it: on the sample market (SOL on Lighter, 1h, 9,600 bars), through
//! `bots.starters`. A starter must load, define the class its row names, run without a mistake and trade; the
//! golden one must still make the golden figure. It needs the package's Python environment (`.venv`).

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{json, Value};
use truefill_host::cmd::bots::TEMPLATES;
use truefill_host::{dispatch, Config, Host};

fn call(h: &Arc<Host>, cmd: &str, args: Value) -> Value {
    let a = dispatch(h, cmd, args);
    assert!(a["ok"] == true, "{cmd}: {a}");
    a["result"].clone()
}

#[test]
fn every_starter_runs_and_trades_on_the_sample() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("starters-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let python = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(if cfg!(windows) { "../../.venv/Scripts/python.exe" } else { "../../.venv/bin/python" });
    assert!(python.exists(), "the test runs bots: make the Python environment first (README.md, Build and run)");
    let h = Host::open(Config { root: root.clone(), python, pythonpath: None }).expect("the data folder can be made");
    let market = json!({ "venue": "lighter", "symbol": "SOL", "tf": "1h" });

    // the table itself: one id, one class and one title each, a group that New bot has a tab for, a sentence to read
    let (mut ids, mut classes, mut titles) = (HashSet::new(), HashSet::new(), HashSet::new());
    for t in TEMPLATES.iter() {
        assert!(ids.insert(t.0) && classes.insert(t.1) && titles.insert(t.2), "{} is listed twice (id, class or title)", t.0);
        assert!(t.4.contains(&format!("class {}(Bot):", t.1)), "{}.py does not define {}", t.0, t.1);
        if t.0 == "blank" { continue; }
        assert!(["Trend", "Breakout", "Reversal", "Momentum", "Funding", "Other"].contains(&t.3), "{}: New bot has no tab called {}", t.0, t.3);
        let doc = t.4.split("\"\"\"").nth(1).unwrap_or("").trim();
        assert!(doc.len() >= 30 && doc.len() <= 150, "{}: the sentence under New bot's title is {} characters", t.0, doc.len());
        assert!(!doc.contains('\u{2014}') && !doc.contains('\n'), "{}: one line, no long dash", t.0);
    }

    // the whole sample, as the golden figure has it: New bot leaves the days kept unseen out (tests/unseen.rs)
    call(&h, "settings.set", json!({ "unseen_days": 0 }));
    let r = call(&h, "bots.starters", json!({ "market": market }));
    assert_eq!(r["kept"], json!(0.0));
    let list = r["list"].as_array().unwrap();
    assert_eq!(list.len(), TEMPLATES.len());
    let mut bad = Vec::new();
    for (row, t) in list.iter().zip(TEMPLATES.iter()) {
        assert_eq!(row["id"], t.0);
        assert_eq!(row["group"], t.3);
        if t.0 == "blank" { assert!(row["net"].is_null()); continue; }
        if !row["error"].is_null() { bad.push(format!("{}: {}", t.0, row["error"])); continue; }
        let n = row["n"].as_u64().unwrap_or(0);
        // buy and hold is one trade by design; every other starter must find something to do in 400 days
        if n < if t.0 == "buy_and_hold" { 1 } else { 8 } { bad.push(format!("{}: {n} trades in 400 days", t.0)); }
        if row["spark"].as_array().map(|s| s.len()).unwrap_or(0) < 2 { bad.push(format!("{}: no picture of its balance", t.0)); }
    }
    assert!(bad.is_empty(), "starters that do not work on the sample:\n{}", bad.join("\n"));

    // the golden bot is one of them and its figure has not moved
    let golden = list.iter().find(|x| x["id"] == "ma_cross").unwrap();
    assert!((golden["net"].as_f64().unwrap() - 5066.727568038899).abs() < 1e-6 && golden["n"] == 118, "MaCross on the sample: {golden}");

    // asked again, nothing is tested twice: the answer is the same and comes at once
    let t0 = std::time::Instant::now();
    let again = call(&h, "bots.starters", json!({ "market": market }));
    assert_eq!(again["list"], r["list"]);
    assert!(t0.elapsed().as_millis() < 500, "the second answer took {} ms", t0.elapsed().as_millis());

    // a bot made from a starter is that starter's code under the person's name
    let made = call(&h, "bots.new", json!({ "name": "my_breakout", "template": "channel_breakout" }));
    let code = call(&h, "bots.read", json!({ "file": made["file"] }));
    assert!(code["code"].as_str().unwrap_or("").contains("class ChannelBreakout(Bot):"), "{code}");
    let _ = std::fs::remove_dir_all(&root);
}
