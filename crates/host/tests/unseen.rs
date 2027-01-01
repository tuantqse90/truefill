//! The days kept unseen stay unseen: whatever a choice may look at (Optimise's search, the figures of Combine, the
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

/// ETH and BTC with the same candles up to the unseen days and other prices from their first bar on, and the starter bot as
/// `drag.py`. Whatever a person chooses by has to be the same on both. The answer: the first unseen bar, and the candles.
fn two_markets(h: &Arc<Host>) -> (usize, Vec<Bar>) {
    let bars = walk(2400, HOUR);
    h.store.merge("okx", "ETH", "1h", &bars).unwrap();
    call(h, "bots.new", json!({ "name": "drag", "template": "ma_cross" }));
    let split = call(h, "test.run", json!({ "file": "drag.py", "market": market("ETH", "1h") }))["split"].as_u64().unwrap() as usize;
    assert!(split < bars.len(), "days are kept unseen");
    let other: Vec<Bar> = bars.iter().enumerate().map(|(i, b)| if i < split { *b } else { let k = 1.0 + 0.4 * ((i - split) as f64 / 40.0).sin(); Bar { o: b.o * k, h: b.h * k, l: b.l * k, c: b.c * k, ..*b } }).collect();
    h.store.merge("okx", "BTC", "1h", &other).unwrap();
    (split, bars)
}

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
    // a split of a stock has a name of its own: under this one it took the place of the bar where the unseen days begin
    assert!(a.get("stock_split").is_some_and(Value::is_null), "no stock, no split: {}", a["stock_split"]);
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
    assert_eq!(pa["cells"], pb["cells"], "its squares");

    // it is no accident of these candles: ranked with the unseen days in view (none are kept now) the partners are others
    let peek = call(&h, "combine.pairs", json!({ "market": market("ETH", "1h") }));
    assert_eq!((peek["split"].as_u64(), peek["rules"].as_array().unwrap().len()), (Some(bars.len() as u64), pa["rules"].as_array().unwrap().len()));
    assert_ne!(pa["best"], peek["best"]);
    let _ = std::fs::remove_dir_all(root);
}

/// A bot that stops only on the unseen days: the search it made before them is kept and the same, and each pair that stopped
/// says why. (The whole search was lost.) A bot that stops in the search is still an error.
#[test]
fn a_search_is_kept_when_the_bot_stops_on_the_unseen_days() {
    let (h, root) = host("stops");
    let (split, bars) = two_markets(&h);
    let code = TEMPLATES.iter().find(|t| t.0 == "ma_cross").expect("the starter bot").4;
    let write = |file: &str, when: String| {
        let now = code.replacen("        fast = ema(self.fast)\n", &format!("        if {when}:\n            raise ValueError('no such day')\n        fast = ema(self.fast)\n"), 1);
        assert_ne!(now, code, "the line is in the code");
        std::fs::write(root.join("bots").join(file), now).unwrap();
    };
    write("late.py", format!("bar.time >= {}", bars[split].t));
    write("one.py", format!("bar.time >= {} and self.fast == 10", bars[split].t));
    write("early.py", "bar.time > 0".into());
    let search = |file: &str| -> Value {
        let job = call(&h, "test.optimise", json!({ "file": file, "market": market("ETH", "1h"), "grid": { "fast": [5, 10, 20], "slow": [40, 80] } }))["job"].clone();
        let t = Instant::now();
        loop {
            let j = call(&h, "job.get", json!({ "id": job }));
            if j["state"] != "running" { return j; }
            assert!(t.elapsed() < Duration::from_secs(60), "waited a minute for the search");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let part = |j: &Value, k: &str| -> Vec<Value> { j["result"]["rows"].as_array().unwrap_or_else(|| panic!("{j}")).iter().map(|r| r[k].clone()).collect() };
    let (plain, late, one, early) = (search("drag.py"), search("late.py"), search("one.py"), search("early.py"));
    assert!(part(&plain, "unseen").iter().all(|u| u["net"].is_number()) && part(&plain, "stopped").iter().all(|s| s.is_null()), "{plain}");
    for j in [&late, &one] {
        assert_eq!((part(j, "params"), part(j, "search")), (part(&plain, "params"), part(&plain, "search")));
        assert_eq!((&j["result"]["best"], &j["result"]["top"]), (&plain["result"]["best"], &plain["result"]["top"]));
    }
    assert!(part(&late, "unseen").iter().all(|u| u.is_null()) && part(&late, "stopped").iter().all(|s| s == "ValueError: no such day"), "{late}");
    assert_eq!((&late["result"]["both"], &late["result"]["honest"]), (&json!(0), &Value::Null));
    for ((p, u), (s, was)) in part(&one, "params").iter().zip(part(&one, "unseen")).zip(part(&one, "stopped").into_iter().zip(part(&plain, "unseen"))) {
        if p["fast"] == 10 { assert!(u.is_null() && s == "ValueError: no such day", "{p}"); } else { assert_eq!((u, s), (was, Value::Null), "{p}"); }
    }
    assert_eq!((&early["state"], &early["error"]["code"]), (&json!("failed"), &json!("bot")), "{early}");

    // one day of day candles kept unseen is one bar: no test, so there is no figure and nobody says that the bot stopped
    h.store.merge("okx", "SOL", "1d", &walk(420, 24 * HOUR)).unwrap();
    let job = call(&h, "test.optimise", json!({ "file": "drag.py", "market": market("SOL", "1d"), "unseen_days": 1, "grid": { "fast": [5, 10], "slow": [40] } }))["job"].clone();
    let t = Instant::now();
    let j = loop {
        let j = call(&h, "job.get", json!({ "id": job }));
        if j["state"] != "running" { break j; }
        assert!(t.elapsed() < Duration::from_secs(60), "waited a minute for the search");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!((&j["result"]["days"]["unseen"], part(&j, "unseen"), part(&j, "stopped")), (&json!(1.0), vec![Value::Null; 2], vec![Value::Null; 2]), "{j}");
    h.workers.stop();
    let _ = std::fs::remove_dir_all(root);
}

/// #899: Code showed the figure of the whole range, so whoever dragged a number there tuned on the days kept unseen, and
/// New bot ranked the starters on them. Two markets with the same candles up to those days and others from there on:
/// whatever number is tried, both screens say the same about both.
#[test]
fn dragging_a_number_never_reads_the_unseen_days() {
    let (h, root) = host("drag");
    let (split, bars) = two_markets(&h);
    let code = TEMPLATES.iter().find(|t| t.0 == "ma_cross").expect("the starter bot").4;

    let mut nets = std::collections::HashSet::new();
    for fast in [5, 10, 15, 25, 40, 60] {
        let now = code.replacen("Param(15, 5, 60)", &format!("Param({fast}, 5, 60)"), 1);
        assert!(fast == 15 || now != code, "the number is in the code");
        call(&h, "bots.write", json!({ "file": "drag.py", "code": now }));
        let (a, b) = (call(&h, "bots.try", json!({ "file": "drag.py", "market": market("ETH", "1h") })), call(&h, "bots.try", json!({ "file": "drag.py", "market": market("BTC", "1h") })));
        for k in ["bars", "days", "kept", "net", "n", "dd", "sharpe", "win", "pf", "eq", "trades", "log", "saved", "against"] { assert_eq!(a[k], b[k], "fast {fast}: {k}"); }
        assert!(a["n"].as_u64() > Some(3), "it trades");
        assert_eq!(a["bars"].as_u64(), Some(split as u64 - 300));
        assert!((a["kept"].as_f64().unwrap() - (bars.len() - split) as f64 / 24.0).abs() < 1e-9, "it says how many days it leaves out: {}", a["kept"]);
        assert!(a["trades"].as_array().unwrap().iter().all(|t| t["t_out"].as_i64().unwrap() < bars[split].t), "no trade of those days is listed");
        // the Report has them, and there the two markets differ: its searched part is Code's figure
        let (ra, rb) = (call(&h, "test.run", json!({ "file": "drag.py", "market": market("ETH", "1h") })), call(&h, "test.run", json!({ "file": "drag.py", "market": market("BTC", "1h") })));
        assert_eq!((&ra["search"]["net"], &ra["search"]["n"]), (&a["net"], &a["n"]), "the Report's searched part");
        assert_ne!(ra["unseen"]["net"], rb["unseen"]["net"]);
        nets.insert(a["net"].to_string());
    }
    assert!(nets.len() > 3, "the numbers do change the figure");

    let (a, b) = (call(&h, "bots.starters", json!({ "market": market("ETH", "1h") })), call(&h, "bots.starters", json!({ "market": market("BTC", "1h") })));
    assert_eq!(a["list"], b["list"], "New bot's figures");
    assert_eq!((&a["bars"], &a["kept"]), (&json!(split - 300), &b["kept"]));
    h.workers.stop();
    let _ = std::fs::remove_dir_all(root);
}

/// #899: the Report's sliders showed the profit of the unseen days with every step. While its numbers are not the bot's the
/// screen asks with `seen`: nothing in the answer may come from those days, and it is never kept as a test.
#[test]
fn the_reports_sliders_never_read_the_unseen_days() {
    let (h, root) = host("sliders");
    let (split, _) = two_markets(&h);
    let ask = |sym: &str, fast: u32, more: Value| {
        let mut a = json!({ "file": "drag.py", "market": market(sym, "1h"), "params": { "fast": fast } });
        a.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        call(&h, "test.run", a)
    };
    let mut nets = std::collections::HashSet::new();
    for fast in [10, 15, 25, 40] {
        let (a, b, whole) = (ask("ETH", fast, json!({ "seen": true })), ask("BTC", fast, json!({ "seen": true })), ask("ETH", fast, json!({})));
        for (k, v) in a.as_object().unwrap() {
            // when it ran, on which market, and how far the candles go
            if !["t", "market", "data", "checks"].contains(&k.as_str()) { assert_eq!(v, &b[k], "fast {fast}: {k}"); }
        }
        for (x, y) in a["checks"].as_array().unwrap().iter().zip(b["checks"].as_array().unwrap()) { assert_eq!((&x["key"], &x["ok"], &x["value"]), (&y["key"], &y["ok"], &y["value"])); }
        assert_eq!((&a["all"]["net"], &a["all"]["n"], &a["i1"]), (&whole["search"]["net"], &whole["search"]["n"], &json!(split)), "it is the searched part");
        assert_eq!((&a["unseen"], &a["checks"][0]["value"]), (&Value::Null, &Value::Null));
        assert_eq!((&a["kept"], &a["span"]["unseen"], &a["t_end"]), (&whole["span"]["unseen"], &whole["span"]["unseen"], &whole["t1"]), "it says what it leaves out and where the range ends");
        assert!(whole["kept"].is_null() && whole["unseen"]["net"] != ask("BTC", fast, json!({}))["unseen"]["net"], "the whole test has them");
        nets.insert(a["all"]["net"].to_string());
    }
    assert!(nets.len() > 2, "the numbers do change the figure");

    // asked to be kept it is not: a test in the list always has its unseen days
    assert_eq!(ask("ETH", 25, json!({ "seen": true, "save": true }))["id"], Value::Null);
    assert_eq!(call(&h, "test.list", json!({})), json!([]));
    // nothing kept unseen: nothing to leave out
    let none = ask("ETH", 25, json!({ "seen": true, "unseen_days": 0 }));
    assert_eq!((&none["kept"], none["i1"].as_u64()), (&Value::Null, Some(2400)));
    h.workers.stop();
    let _ = std::fs::remove_dir_all(root);
}

/// #899: one of two tests is kept, so they are compared on the days before the unseen ones, and no version is named the better
/// one for those days.
#[test]
fn compare_reads_the_days_before_the_unseen_ones() {
    let (h, root) = host("compare");
    two_markets(&h);
    let save = |sym: &str, fast: u32, more: Value| {
        let mut a = json!({ "file": "drag.py", "market": market(sym, "1h"), "params": { "fast": fast }, "save": true });
        a.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        call(&h, "test.run", a)
    };
    let rows = |a: &Value, b: &Value| call(&h, "test.compare", json!({ "a": a["id"], "b": b["id"] }));
    let (a, b) = (save("ETH", 10, json!({})), save("ETH", 40, json!({})));
    let (one, two) = (rows(&a, &b), rows(&save("BTC", 10, json!({})), &save("BTC", 40, json!({}))));
    assert_eq!((&one["on"], &two["on"]), (&json!("search"), &json!("search")));
    for (x, y) in one["rows"].as_array().unwrap().iter().zip(two["rows"].as_array().unwrap()) {
        if x["key"] == "unseen" { assert!(x["a"] != y["a"] && x["better"].is_null() && y["better"].is_null(), "{x} {y}"); } else { assert_eq!(x, y); }
    }
    let row = |v: &Value, k: &str| v["rows"].as_array().unwrap().iter().find(|r| r["key"] == k).unwrap().clone();
    let same = |x: &Value, y: &Value| assert!(x.is_number() && x.as_f64() == y.as_f64(), "{x} {y}");
    same(&row(&one, "search")["a"], &a["search"]["net"]);
    same(&row(&one, "dd")["b"], &b["search"]["dd"]);
    same(&row(&one, "n")["a"], &a["search"]["n"]);
    assert!(row(&one, "search")["better"].is_string());

    // one of the two kept no days unseen: both are read whole, and the answer says so
    let whole = rows(&a, &save("ETH", 40, json!({ "unseen_days": 0 })));
    assert_eq!(whole["on"], "all");
    same(&row(&whole, "dd")["a"], &a["all"]["dd"]);
    same(&row(&whole, "n")["a"], &a["all"]["n"]);
    h.workers.stop();
    let _ = std::fs::remove_dir_all(root);
}

/// #899: where a figure of the whole test stands in a list, the line says that the unseen days are in it, and only then.
#[test]
fn search_says_when_the_unseen_days_are_in_a_figure() {
    let (h, root) = host("words");
    let (split, bars) = two_markets(&h);
    let line = |days: u32| {
        call(&h, "test.run", json!({ "file": "drag.py", "market": market("ETH", "1h"), "save": true, "unseen_days": days }));
        call(&h, "app.search", json!({ "q": "drag" }))["groups"].to_string()
    };
    assert!(line(100).contains("unseen days in it"), "{}", line(100));
    assert!(!line(0).contains("unseen days in it"), "{}", line(0));
    // a bot that runs through the whole range and stops when the unseen days run alone has no figure of them, and its net profit holds them
    let code = TEMPLATES.iter().find(|t| t.0 == "ma_cross").expect("the starter bot").4;
    let alone = code.replacen("        fast = ema(self.fast)\n", "        if self.first is None:\n            self.first = bar.time\n        if self.first >= DAY0:\n            raise ValueError('no such day')\n        fast = ema(self.fast)\n", 1)
        .replacen("    def on_bar(", "    first = None\n\n    def on_bar(", 1).replace("DAY0", &bars[split - 1].t.to_string()); // a run asks the bot first at the bar before its range
    std::fs::write(root.join("bots").join("alone.py"), alone).unwrap();
    let t = call(&h, "test.run", json!({ "file": "alone.py", "market": market("ETH", "1h"), "save": true, "unseen_days": 100 }));
    assert!(t["all"]["net"].is_number() && t["search"]["net"].is_number() && t["unseen"].is_null(), "{} {}", t["unseen"], t["error"]);
    let last = &call(&h, "test.list", json!({ "file": "alone.py" }))[0];
    assert!(last["unseen"].is_null() && last["unseen_days"].as_f64() > Some(1.0), "{last}");
    let said = call(&h, "app.search", json!({ "q": "alone" }))["groups"].to_string();
    assert!(said.contains("unseen days in it"), "{said}");
    // a line written before 0.1.8 has no count of them: its figure of those days says it
    let old = |l: Value| truefill_host::cmd::test::holds_unseen(&l);
    assert!(old(json!({ "unseen": 3.5 })) && !old(json!({ "unseen": null })) && !old(json!({ "unseen": null, "unseen_days": 0.0 })));
    h.workers.stop();
    let _ = std::fs::remove_dir_all(root);
}

/// #846: Combine showed a rule at 1x whatever leverage Settings has, and the bot made of it was tested at that leverage.
/// "Make it a bot" goes on to a bot whose Code and searched part say what Combine said.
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
        assert!(b["search"]["n"].as_u64() > Some(3) && b["search"]["n"] == cell[3], "{py}: {} trades, Combine has {}", b["search"]["n"], cell[3]);
        assert!((b["search"]["net"].as_f64().unwrap() - cell[2].as_f64().unwrap()).abs() < 1e-6, "{py}: {} and Combine {}", b["search"]["net"], cell[2]);
        let t = call(&h, "bots.try", json!({ "file": "rule.py", "market": market("ETH", "1h") }));
        assert_eq!((&t["net"], &t["n"]), (&b["search"]["net"], &b["search"]["n"]), "{py}: Code's figure");
    }
    h.workers.stop();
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

/// Combine is where rules, sets and pairs are chosen by their figures, and those were of the whole range. Two markets with
/// the same candles up to the unseen days and others from there on: whatever a person chooses by is the same on both, and
/// what the choice made on those days is not.
#[test]
fn a_choice_on_combine_never_reads_the_unseen_days() {
    let (h, root) = host("combine");
    let bars = walk(2400, HOUR);
    h.store.merge("okx", "ETH", "1h", &bars).unwrap();
    let ask = |cmd: &str, sym: &str, mut more: Value| { more["market"] = market(sym, "1h"); call(&h, cmd, more) };
    let split = ask("combine.pairs", "ETH", json!({}))["split"].as_u64().unwrap() as usize;
    assert!(split < bars.len(), "days are kept unseen");
    let other: Vec<Bar> = bars.iter().enumerate().map(|(i, b)| if i < split { *b } else { let k = 1.0 + 0.4 * ((i - split) as f64 / 40.0).sin(); Bar { o: b.o * k, h: b.h * k, l: b.l * k, c: b.c * k, ..*b } }).collect();
    h.store.merge("okx", "BTC", "1h", &other).unwrap();
    let both = |cmd: &str, more: Value| (ask(cmd, "ETH", more.clone()), ask(cmd, "BTC", more));

    // Ready made: the figure and the order of the twelve, how many made money, each against the best of its own parts
    let (a, b) = both("combine.sets", json!({}));
    for k in ["made", "days", "split"] { assert_eq!(a[k], b[k], "the sets' {k}"); }
    let (sa, sb) = (a["sets"].as_array().unwrap(), b["sets"].as_array().unwrap());
    for (x, y) in sa.iter().zip(sb) { for k in ["name", "rules", "search", "vs_best", "alone"] { assert_eq!(x[k], y[k], "{}: {k}", x["name"]); } }
    assert!(sa.iter().filter(|x| x["search"]["n"].as_u64() > Some(3)).count() > 3, "the sets trade");
    assert!(sa.iter().zip(sb).filter(|(x, y)| x["unseen"] != y["unseen"]).count() > 3, "their unseen days differ");

    // Rules: the large figure, the account, the trades drawn, and rule by rule
    for (x, y) in sa.iter().zip(sb) {
        for mode in ["all", "most"] {
            let (a, b) = both("combine.run", json!({ "rules": x["rules"], "mode": mode }));
            for k in ["ok", "search", "steps", "days", "split"] { assert_eq!(a[k], b[k], "{}, {mode}: {k}", x["name"]); }
            assert_eq!(a["search"]["eq"].as_array().unwrap().len(), split - 300);
            assert!(a["search"]["trades"].as_array().unwrap().iter().all(|t| t[2].as_u64().unwrap() < split as u64), "no trade of those days is drawn");
            if mode == "all" {
                // a set opens on Rules with the figures it was picked by
                for k in ["net", "n", "win", "dd"] { assert_eq!(a["search"][k], x["search"][k], "{}: {k}", x["name"]); }
                assert_eq!((&a["unseen"], &b["unseen"]), (&x["unseen"], &y["unseen"]), "{}", x["name"]);
            }
        }
    }

    // Vote: how often the price was higher after each level of agreement
    let (a, b) = both("combine.vote", json!({}));
    for k in ["follow", "days", "unseen_days"] { assert_eq!(a[k], b[k], "the vote's {k}"); }
    assert_eq!(a["follow"].as_array().unwrap().iter().map(|x| x["n"].as_u64().unwrap()).sum::<u64>(), split as u64 - 300 - a["later"].as_u64().unwrap(), "every searched hour once, up to the last one whose day after is searched too");
    assert_ne!(a["c"], b["c"], "the newest bars differ");

    // Pairs: the squares and the partners named; the picked pair has its unseen figure beside it
    let (a, b) = both("combine.pairs", json!({}));
    for k in ["rules", "cells", "best", "top", "days", "split"] { assert_eq!(a[k], b[k], "the pairs' {k}"); }
    for (i, j) in [(0, 13), (4, 10), (9, 9)] {
        let (x, y) = both("combine.pair", json!({ "a": i, "b": j }));
        assert_eq!(x["eq"], y["eq"], "the account of {i} and {j}");
        assert_ne!(x["unseen"], y["unseen"], "the unseen days of {i} and {j}");
        let cell = a["cells"].as_array().unwrap().iter().find(|c| c[0] == json!(i) && c[1] == json!(j)).unwrap();
        let made = x["eq"]["both"]["last"].as_f64().unwrap() - x["cap"].as_f64().unwrap();
        assert!((made - cell[2].as_f64().unwrap()).abs() < 1e-6, "{made} on the account, {} in the square", cell[2]);
    }
    let _ = std::fs::remove_dir_all(root);
}

/// With nothing kept unseen Combine shows the whole range, as a test does, and has no figure of unseen days.
#[test]
fn with_no_days_kept_unseen_combine_shows_the_whole_range() {
    let (h, root) = host("combine-whole");
    let bars = walk(2400, HOUR);
    h.store.merge("okx", "ETH", "1h", &bars).unwrap();
    let ask = |cmd: &str, mut more: Value| { more["market"] = market("ETH", "1h"); call(&h, cmd, more) };
    let part = ask("combine.pairs", json!({}));
    call(&h, "settings.set", json!({ "unseen_days": 0 }));

    let (p, s, one) = (ask("combine.pairs", json!({})), ask("combine.sets", json!({})), ask("combine.pair", json!({ "a": 0, "b": 0 })));
    for x in [&p, &s, &one] { assert_eq!((x["split"].as_u64(), &x["days"]["search"], x["days"]["unseen"].as_f64()), (Some(bars.len() as u64), &x["days"]["all"], Some(0.0))); }
    assert_ne!(p["cells"], part["cells"], "the squares hold more days than before");
    assert!(s["sets"].as_array().unwrap().iter().all(|x| x["unseen"].is_null() && x["search"]["eq"]["n"].as_u64() == Some(bars.len() as u64 - 300)), "every set, to the last bar");
    assert!(one["unseen"].is_null() && one["eq"]["both"]["n"].as_u64() == Some(bars.len() as u64 - 300), "a pair, to the last bar");

    // Rules shows what the bot made of them tests to on the whole range
    let rules = json!([p["rules"][0]]);
    let r = ask("combine.run", json!({ "rules": rules }));
    assert!(r["unseen"].is_null());
    assert_eq!((&p["cells"][0][2], &p["cells"][0][3]), (&r["search"]["net"], &r["search"]["n"]));
    let made = ask("combine.bot", json!({ "rules": rules, "name": "Rule" }));
    std::fs::write(root.join("bots").join("rule.py"), made["code"].as_str().unwrap()).unwrap();
    let b = ask("test.run", json!({ "file": "rule.py" }));
    assert!(b["all"]["n"].as_u64() > Some(3) && b["all"]["n"] == r["search"]["n"], "{} trades, Combine has {}", b["all"]["n"], r["search"]["n"]);
    assert!((b["all"]["net"].as_f64().unwrap() - r["search"]["net"].as_f64().unwrap()).abs() < 1e-6, "{} and Combine {}", b["all"]["net"], r["search"]["net"]);
    h.workers.stop();
    let _ = std::fs::remove_dir_all(root);
}
