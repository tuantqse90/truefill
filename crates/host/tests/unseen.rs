//! The days kept unseen stay unseen: whatever a choice may look at (Optimise's search, the partners Pairs names, the
//! searched part of a test) comes out the same when the candles end where the unseen days begin. And a test saved before
//! 0.1.4 says what changed. It needs the package's Python environment (`.venv`).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use truefill_data::Bar;
use truefill_host::cmd::bots::TEMPLATES;
use truefill_host::{dispatch, Config, Host};

const HOUR: i64 = 3_600_000;

fn host(name: &str) -> (Arc<Host>, PathBuf) {
    let python = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(if cfg!(windows) { "../../.venv/Scripts/python.exe" } else { "../../.venv/bin/python" });
    assert!(python.exists(), "the test runs bots: make the Python environment first (README.md, Build and run)");
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("unseen-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let h = Host::open(Config { root: root.clone(), python, pythonpath: None }).expect("the data folder can be made");
    (h, root)
}

fn call(h: &Arc<Host>, cmd: &str, args: Value) -> Value {
    let a = dispatch(h, cmd, args);
    assert!(a["ok"] == true, "{cmd}: {a}");
    a["result"].clone()
}

/// A walk of `n` candles that ended long ago.
fn walk(n: usize, step: i64) -> Vec<Bar> {
    let mut seed = 5u64;
    let mut rnd = move || { seed = (seed * 1_103_515_245 + 12_345) % 2_147_483_648; seed as f64 / 2_147_483_648.0 - 0.5 };
    let mut px = 100.0;
    (0..n).map(|i| {
        let o = px;
        px *= 1.0 + rnd() * 0.02;
        Bar { t: 1_700_006_400_000 + i as i64 * step, o, h: o.max(px) * (1.0 + rnd().abs() * 0.01), l: o.min(px) * (1.0 - rnd().abs() * 0.01), c: px, v: 100.0 + 50.0 * rnd() }
    }).collect()
}

fn market(sym: &str, tf: &str) -> Value { json!({ "venue": "okx", "symbol": sym, "tf": tf }) }

#[test]
fn a_choice_does_not_see_the_unseen_days() {
    let (h, root) = host("choice");
    let bars = walk(2400, HOUR);
    h.store.merge("okx", "ETH", "1h", &bars).unwrap();
    std::fs::write(root.join("bots").join("cross.py"), TEMPLATES.iter().find(|t| t.0 == "ma_cross").expect("the starter bot").4).unwrap();
    let test = |sym: &str| call(&h, "test.run", json!({ "file": "cross.py", "market": market(sym, "1h") }));
    let search = |sym: &str| -> Vec<Value> {
        let job = call(&h, "test.optimise", json!({ "file": "cross.py", "market": market(sym, "1h"), "grid": { "fast": [5, 10, 15, 20], "slow": [40, 80, 140] } }))["job"].clone();
        let t = Instant::now();
        loop {
            let j = call(&h, "job.get", json!({ "id": job }));
            if j["state"] != "running" { return j["result"]["rows"].as_array().unwrap_or_else(|| panic!("{j}")).iter().map(|r| r["search"].clone()).collect(); }
            assert!(t.elapsed() < Duration::from_secs(60), "waited a minute for the search");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let (a, sa, pa) = (test("ETH"), search("ETH"), call(&h, "combine.pairs", json!({ "market": market("ETH", "1h") })));
    let split = a["split"].as_u64().unwrap() as usize;
    assert!(split < bars.len() && pa["split"].as_u64() == Some(split as u64), "both keep days unseen, from the same bar");

    // the same candles, ending where the unseen days begin, and nothing kept unseen
    h.store.merge("okx", "BTC", "1h", &bars[..split]).unwrap();
    call(&h, "settings.set", json!({ "unseen_days": 0 }));
    let (b, sb, pb) = (test("BTC"), search("BTC"), call(&h, "combine.pairs", json!({ "market": market("BTC", "1h") })));
    assert_eq!(b["split"], b["i1"]);
    assert!(b["all"]["n"].as_u64() > Some(3), "it trades");
    for k in ["net", "n", "dd", "win", "pf", "sharpe", "fees"] { assert_eq!(a["search"][k], b["all"][k], "the searched part's {k}"); }
    assert_eq!(sa, sb, "Optimise's search");
    assert_eq!(pa["best"], pb["best"], "the partners Pairs names");

    // it is no accident of these candles: ranked with the unseen days in view the partners are others
    let n = pa["rules"].as_array().unwrap().len();
    let mut net = vec![vec![0.0; n]; n];
    for c in pa["cells"].as_array().unwrap() { let (i, j, x) = (c[0].as_u64().unwrap() as usize, c[1].as_u64().unwrap() as usize, c[2].as_f64().unwrap()); net[i][j] = x; net[j][i] = x; }
    let peek: Vec<Vec<usize>> = (0..n).map(|i| { let mut o: Vec<usize> = (0..n).filter(|j| *j != i).collect(); o.sort_by(|x, y| net[i][*y].total_cmp(&net[i][*x])); o.truncate(5); o }).collect();
    assert_ne!(pa["best"], json!(peek));
    let _ = std::fs::remove_dir_all(root);
}

/// #846: Combine showed a rule at 1x whatever leverage Settings has, and the bot made of it was tested at that leverage.
#[test]
fn combine_tests_at_the_leverage_of_settings_as_a_bot_does() {
    let (h, root) = host("leverage");
    h.store.merge("okx", "ETH", "1h", &walk(2400, HOUR)).unwrap();
    call(&h, "settings.set", json!({ "lev": 3 }));
    let p = call(&h, "combine.pairs", json!({ "market": market("ETH", "1h") }));
    for (k, r) in p["rules"].as_array().unwrap().iter().enumerate().take(3) {
        let cell = p["cells"].as_array().unwrap().iter().find(|c| c[0].as_u64() == Some(k as u64) && c[1].as_u64() == Some(k as u64)).unwrap();
        // the bot "Make it a bot" writes
        let made = call(&h, "combine.bot", json!({ "market": market("ETH", "1h"), "rules": [r], "name": "Rule" }));
        std::fs::write(root.join("bots").join("rule.py"), made["code"].as_str().unwrap()).unwrap();
        let py = &r["id"];
        let b = call(&h, "test.run", json!({ "file": "rule.py", "market": market("ETH", "1h") }));
        assert_eq!(b["lev"], json!(3.0));
        assert!(b["all"]["n"].as_u64() > Some(3) && b["all"]["n"] == cell[3], "{py}: {} trades, Combine has {}", b["all"]["n"], cell[3]);
        assert!((b["all"]["net"].as_f64().unwrap() - cell[2].as_f64().unwrap()).abs() < 1e-6, "{py}: {} and Combine {}", b["all"]["net"], cell[2]);
    }
    let _ = std::fs::remove_dir_all(root);
}

/// #846: until 0.1.4 a day was 24 bars on every timeframe, for the Sharpe ratio and for four volatilities.
#[test]
fn a_test_saved_before_says_what_changed() {
    let (h, root) = host("before");
    h.store.merge("okx", "ETH", "4h", &walk(1500, 4 * HOUR)).unwrap();
    std::fs::write(root.join("bots").join("calm.py"), "from truefill import *\n\nclass Calm(Bot):\n    def on_bar(self, bar):\n        if self.position == 0 and hist_vol(20).last > 10: self.buy(self.cash, stop=0.03, take=0.03)\n").unwrap();
    let run = || call(&h, "test.run", json!({ "file": "calm.py", "market": market("ETH", "4h"), "save": true }));
    let a = run();
    assert!(a["all"]["n"].as_u64() > Some(5), "it trades: {}", a["all"]["n"]);
    assert_eq!(a["yearly"], json!([]), "nothing was tested before");
    let (id, sharpe) = (a["id"].as_str().unwrap().to_string(), a["all"]["sharpe"].as_f64().unwrap());
    assert_eq!(call(&h, "test.get", json!({ "id": id }))["sharpe_was"], Value::Null);

    // as 0.1.3 left it: no mark of how it was worked out, and the ratio of days that were 24 bars long
    let change = |path: String, f: &dyn Fn(&mut Value)| { let p = root.join(path); let mut v: Value = serde_json::from_slice(&std::fs::read(&p).unwrap()).unwrap(); f(&mut v); std::fs::write(p, v.to_string()).unwrap(); };
    change(format!("tests/{id}.json"), &|v| { v.as_object_mut().unwrap().remove("rev"); v["all"]["sharpe"] = json!(9.99); });
    change("tests/index.json".into(), &|v| { v[0].as_object_mut().unwrap().remove("rev"); v[0]["sharpe"] = json!(9.99); });
    let old = call(&h, "test.get", json!({ "id": id }));
    assert!((old["all"]["sharpe"].as_f64().unwrap() - sharpe).abs() < 1e-4, "worked out again: {} for {sharpe}", old["all"]["sharpe"]);
    assert_eq!(old["sharpe_was"], json!(9.99), "and it says what stood there");
    assert_eq!(call(&h, "test.list", json!({ "file": "calm.py" }))[0]["sharpe"], Value::Null, "no list goes on with the old one");

    // its next test names what reads another figure now; the one after it does not
    assert_eq!(run()["yearly"], json!(["hist_vol"]));
    assert_eq!(run()["yearly"], json!([]));
    let _ = std::fs::remove_dir_all(root);
}
