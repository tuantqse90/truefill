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
    let was = call(&h, "account.local", json!({}))["data"]["markets"].as_u64().unwrap();
    let bars: Vec<Bar> = (0..3).map(|i| Bar { t: 1_797_552_000_000 + i * 3_600_000, o: 1.0, h: 2.0, l: 0.5, c: 1.5, v: 1.0 }).collect();
    for (sym, tf) in [("ETH", "1h"), ("ETH", "1m"), ("ETH", "1d"), ("BTC", "1h")] { h.store.merge("okx", sym, tf, &bars).unwrap(); }
    let (state, local) = (call(&h, "app.state", json!({})), call(&h, "account.local", json!({})));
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
