//! A number that stands in two places is the same in both, and a true fill check says when the test beside it is newer.

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{json, Value};
use truefill_data::Bar;
use truefill_host::{dispatch, Config, Host};

fn call(h: &Arc<Host>, cmd: &str, args: Value) -> Value {
    let a = dispatch(h, cmd, args);
    assert!(a["ok"] == true, "{cmd}: {a}");
    a["result"].clone()
}

fn host(name: &str) -> (Arc<Host>, PathBuf) {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let h = Host::open(Config { root: root.clone(), python: PathBuf::from("python3"), pythonpath: None }).expect("the data folder can be made");
    (h, root)
}

#[test]
fn settings_count_markets_and_indicators_as_every_other_screen() {
    let (h, root) = host("counts");
    let was = call(&h, "files.local", json!({}))["data"]["markets"].as_u64().unwrap();
    let bars: Vec<Bar> = (0..3).map(|i| Bar { t: 1_797_552_000_000 + i * 3_600_000, o: 1.0, h: 2.0, l: 0.5, c: 1.5, v: 1.0 }).collect();
    for (sym, tf) in [("ETH", "1h"), ("ETH", "1m"), ("ETH", "1d"), ("BTC", "1h")] { h.store.merge("okx", sym, tf, &bars).unwrap(); }
    let (state, local) = (call(&h, "app.state", json!({})), call(&h, "files.local", json!({})));
    assert_eq!(local["data"]["markets"], json!(was + 2), "ETH counts once, with its three timeframes");
    assert_eq!(state["markets_held"], local["data"]["markets"]);
    assert_eq!(state["indicators"], call(&h, "ind.list", json!({}))["total"]);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_true_fill_check_older_than_the_test_says_so() {
    let (h, root) = host("older-check");
    let (m, other) = (json!({ "venue": "lighter", "symbol": "SOL", "tf": "1m" }), json!({ "venue": "lighter", "symbol": "SOL", "tf": "1h" }));
    let put = |path: &str, v: Value| { let p = root.join(path); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, v.to_string()).unwrap(); };
    let line = |id: &str, t: i64, n: u64, m: &Value, p: Value| json!({ "id": id, "t": t, "file": "flip.py", "market": m, "params": p, "n": n });
    let newer = || call(&h, "fill.state", json!({ "file": "flip.py", "market": m }))["newer"].clone();
    put("fills/flip.json", json!({ "t": 1_000, "file": "flip.py", "market": m, "params": {}, "trades": 7053, "kept": null }));
    assert_eq!(newer(), Value::Null, "no test is kept");
    // the same test again, another market's and another bot's: the check still stands
    put("tests/index.json", json!([line("d", 2_500, 9, &other, json!({})), { "id": "c", "t": 2_400, "file": "x.py", "market": m, "params": {}, "n": 1 }, line("b", 2_000, 7053, &m, json!({}))]));
    assert_eq!(newer(), Value::Null);
    put("tests/index.json", json!([line("b", 2_000, 7346, &m, json!({})), line("a", 900, 7053, &m, json!({}))]));
    assert_eq!(newer(), json!({ "t": 2_000, "trades": 7346, "numbers": false }));
    put("tests/index.json", json!([line("b", 2_000, 7053, &m, json!({ "Fast": 9 }))]));
    assert_eq!(newer()["numbers"], true);
    // the check was made after that test
    put("fills/flip.json", json!({ "t": 3_000, "file": "flip.py", "market": m, "params": {}, "trades": 7400, "kept": null }));
    assert_eq!(newer(), Value::Null);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_true_fill_check_an_older_truefill_made_says_so_where_the_venue_was_priced_anew() {
    let (h, root) = host("old-check");
    let put = |path: &str, v: Value| { let p = root.join(path); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, v.to_string()).unwrap(); };
    let (kuru, okx) = (json!({ "venue": "kuru", "symbol": "MON", "tf": "5m" }), json!({ "venue": "okx", "symbol": "SOL", "tf": "5m" }));
    let state = |m: &Value| call(&h, "fill.state", json!({ "file": "flip.py", "market": m }));
    let saved = |m: &Value, made_by: Option<&str>| {
        let mut v = json!({ "t": 1_000, "file": "flip.py", "market": m, "params": {}, "trades": 0, "covered": 0, "rows": [], "kept": 0.7 });
        if let Some(x) = made_by { v["made_by"] = json!(x); }
        v
    };
    // saved before 0.1.4 (no made_by): Kuru's figure is not today's, and the check says which version changed it
    put("fills/flip.json", saved(&kuru, None));
    let s = state(&kuru);
    assert_eq!((s["last"]["kept"].as_f64(), s["old"]["since"].as_str(), s["old"]["made_by"].is_null()), (Some(0.7), Some("0.1.4"), true), "{s}");
    // saved by this Truefill (the host crate's version is the app's): today's
    put("fills/flip.json", saved(&kuru, Some(env!("CARGO_PKG_VERSION"))));
    assert!(state(&kuru)["old"].is_null(), "{}", state(&kuru));
    // OKX was priced the same way all along: a check of 0.1.3 stays as it is
    put("fills/flip.json", saved(&okx, None));
    let s = state(&okx);
    assert_eq!((s["last"]["kept"].as_f64(), s["old"].is_null()), (Some(0.7), true), "{s}");
    // but not one with a stop or a turn in it (#844). One that holds a part of its trades asks the saved test, and is marked when there is none
    let row = |side: i64, a: i64, b: i64, why: &str| json!({ "i": 0, "side": side, "t_in": a, "t_out": b, "q": 1.0, "why": why });
    let with = |rows: Value, trades: u64| { let mut v = saved(&okx, Some("0.1.3")); v["covered"] = json!(rows.as_array().unwrap().len()); (v["rows"], v["trades"]) = (rows, json!(trades)); v };
    put("fills/flip.json", with(json!([row(1, 100, 200, "Stop")]), 1));
    assert_eq!((state(&okx)["old"]["stop"].clone(), state(&okx)["old"]["turn"].is_null()), (json!(true), true));
    put("fills/flip.json", with(json!([row(1, 100, 200, "Close"), row(-1, 200, 300, "Close")]), 2));
    assert_eq!((state(&okx)["old"]["stop"].clone(), state(&okx)["old"]["turn"].clone()), (json!(false), json!(true)));
    put("fills/flip.json", with(json!([row(-1, 200, 300, "Close")]), 2));
    assert_eq!(state(&okx)["old"]["turn"], false);
    put("tests/index.json", json!([{ "id": "x", "file": "flip.py", "market": okx, "params": {}, "t": 1 }]));
    put("tests/x.json", json!({ "all": { "trades": [row(1, 100, 200, "Close"), row(-1, 200, 300, "Close")] } }));
    assert_eq!(state(&okx)["old"]["turn"], true);
    put("tests/x.json", json!({ "all": { "trades": [row(1, 100, 190, "Close"), row(-1, 200, 300, "Close")] } }));
    assert!(state(&okx)["old"].is_null());
    // the saved test itself: 0.1.0 and 0.1.1 wrote its check without `made`, and a stop in it takes the tick away all the same
    let test = |why: &str, check: Value| {
        put("fills/flip.json", with(json!([row(1, 100, 200, why)]), 1));
        put("tests/y.json", json!({ "id": "y", "bot": { "file": "flip.py" }, "market": okx, "params": {}, "score": 2, "of": 2, "all": { "trades": [row(1, 100, 200, why)] },
            "checks": [{ "key": "trades", "label": "30 trades", "ok": true, "value": 40 }, check] }));
        let t = call(&h, "test.get", json!({ "id": "y" }));
        (t["score"].as_u64().unwrap(), t["checks"][1]["ok"].clone(), t["checks"][1]["old"]["stop"].clone())
    };
    let first = json!({ "key": "fill", "label": "Keeps half at true fill", "ok": true, "value": 0.7 });
    let mut later = first.clone();
    (later["made"], later["made_by"]) = (json!(true), json!("0.1.3"));
    for check in [first, later] {
        assert_eq!(test("Stop", check.clone()), (1, Value::Null, json!(true)), "{check}");
        assert_eq!(test("Close", check.clone()), (2, json!(true), Value::Null), "{check}");
    }
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn combine_leaves_out_the_bar_still_running_as_a_bots_test_does() {
    let (h, root) = host("running-bar");
    let m = json!({ "venue": "okx", "symbol": "ETH", "tf": "1h" });
    let hour = 3_600_000i64;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64 / hour * hour;
    let n = 900i64;
    // a walk with swings, so that the rules trade; the last bar began this hour
    let px = |i: i64| 100.0 + 12.0 * (i as f64 / 17.0).sin() + 5.0 * (i as f64 / 5.0).sin() + i as f64 * 0.01;
    let bar = |i: i64, c: f64| Bar { t: now - (n - 1 - i) * hour, o: px(i - 1), h: px(i - 1).max(c) + 0.4, l: px(i - 1).min(c) - 0.4, c, v: 10.0 };
    h.store.merge("okx", "ETH", "1h", &(0..n).map(|i| bar(i, px(i))).collect::<Vec<_>>()).unwrap();
    let read = || (call(&h, "combine.sets", json!({ "market": m })), call(&h, "combine.pairs", json!({ "market": m })));
    let (s, p) = read();
    assert_eq!((s["n"].as_i64(), s["i1"].as_i64(), p["i1"].as_i64()), (Some(n), Some(n - 1), Some(n - 1)));
    assert!(s["sets"].as_array().unwrap().iter().any(|x| x["all"]["n"].as_u64() > Some(3)), "the sets trade on these bars");
    // the hour goes on and the price runs 20 %: no result moves. The rules are read on every bar, so only the results are held
    h.store.merge("okx", "ETH", "1h", &[bar(n - 1, px(n - 1) * 1.2)]).unwrap();
    let (s2, p2) = read();
    let nets = |x: &Value| x["sets"].as_array().unwrap().iter().map(|q| json!([q["all"], q["unseen"], q["alone"]])).collect::<Vec<_>>();
    assert_eq!(nets(&s), nets(&s2));
    let cells = |x: &Value| x["cells"].as_array().unwrap().iter().map(|c| json!(c.as_array().unwrap()[..6])).collect::<Vec<_>>();
    assert_eq!(cells(&p), cells(&p2));
    let _ = std::fs::remove_dir_all(root);
}
