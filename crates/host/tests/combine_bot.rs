//! "Make it a bot" writes the rules that were on the screen: every rule Combine offers, read in every way it can be, at its usual
//! numbers and at moved ones, tests to the figure Combine showed. It needs the package's Python environment (`.venv`).
//!
//! It is here because one did not: the volume rule's average was counted on the screen and left out of the bot, which went on with
//! 20 bars (0.1.7 and before).

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use truefill_host::{dispatch, Config, Host};

fn call(h: &Arc<Host>, cmd: &str, args: Value) -> Result<Value, String> {
    let a = dispatch(h, cmd, args);
    if a["ok"] == true { Ok(a["result"].clone()) } else { Err(format!("{cmd}: {}", a["error"]["message"])) }
}

/// A number a slider can stand on, about `share` of the way along it.
fn along(s: &Value, share: f64) -> f64 {
    let f = |k: &str| s[k].as_f64().unwrap();
    let (a, z, step) = (f("min"), f("max"), f("step"));
    let v = a + (((z - a) * share) / step).round() * step;
    (v.clamp(a, z) * 1e9).round() / 1e9
}

/// One rule on the screen and as a bot. A filter picks no side, so it stands behind a rule that does.
fn both(h: &Arc<Host>, rule: &Value, file: &str) -> Result<(Value, String), String> {
    let mut rules = vec![rule.clone()];
    let alone = call(h, "combine.run", json!({ "rules": rules, "mode": "all" }))?;
    if alone["ok"] != true { rules.insert(0, json!({ "id": "super" })); }
    let shown = if rules.len() == 1 { alone.clone() } else { call(h, "combine.run", json!({ "rules": rules, "mode": "all" }))? };
    let code = call(h, "combine.bot", json!({ "rules": rules, "mode": "all", "name": "One rule" }))?["code"].as_str().unwrap().to_string();
    std::fs::write(h.path("bots").join(file), &code).unwrap();
    let t = call(h, "test.run", json!({ "file": file, "save": false }))?;
    if !t["error"].is_null() { return Err(format!("the bot stopped: {}", t["error"]["message"])); }
    let line = code.lines().filter(|l| l.starts_with("            ")).map(str::trim).collect::<Vec<_>>().join(" ");
    let (a, b) = (&shown["search"], &t["search"]);
    let same = (a["net"].as_f64().unwrap() - b["net"].as_f64().unwrap_or(f64::NAN)).abs() < 0.01 && a["n"] == b["n"];
    if !same { return Err(format!("{line} shows {} in {} trades, its bot makes {} in {}", a["net"], a["n"], b["net"], b["n"])); }
    Ok((shown["rules"].as_array().unwrap().last().unwrap().clone(), line))
}

#[test]
fn every_rule_of_combine_is_the_bot_it_writes() {
    let python = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(if cfg!(windows) { "../../.venv/Scripts/python.exe" } else { "../../.venv/bin/python" });
    assert!(python.exists(), "the test runs bots: make the Python environment first (README.md, Build and run)");
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("combine-bot-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let h = Host::open(Config { root: root.clone(), python, pythonpath: None }).expect("the data folder can be made");
    let ids: Vec<String> = call(&h, "combine.options", json!({})).unwrap().as_array().unwrap().iter().map(|o| o["id"].as_str().unwrap().to_string()).collect();
    assert!(ids.len() > 60, "{} rules", ids.len());
    let (next, ran, traded, bad) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0), Mutex::new(Vec::<String>::new()));
    std::thread::scope(|sc| {
        for w in 0..3 {
            let (h, ids, next, ran, traded, bad) = (&h, &ids, &next, &ran, &traded, &bad);
            sc.spawn(move || {
                let file = format!("one_rule_{w}.py");
                let look = |rule: &Value| match both(h, rule, &file) {
                    Ok((r, _)) => { ran.fetch_add(1, Ordering::Relaxed); if r["vote"].as_array().is_some_and(|v| v.iter().any(|x| *x != 0)) { traded.fetch_add(1, Ordering::Relaxed); } Some(r) }
                    Err(e) => { bad.lock().unwrap().push(format!("{rule}: {e}")); None }
                };
                while let Some(id) = ids.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let Some(first) = look(&json!({ "id": id })) else { continue };
                    for way in first["ways"].as_array().unwrap() {
                        let way = &way[0];
                        let Some(r) = look(&json!({ "id": id, "way": way })) else { continue };
                        // both sliders of its numbers moved, then its level
                        for share in [0.1, 0.4] {
                            let mut p = r["p"].clone();
                            for s in r["params"].as_array().unwrap() { p[s["key"].as_str().unwrap()] = json!(along(s, share)); }
                            if p != r["p"] { look(&json!({ "id": id, "way": way, "p": p })); }
                            if r["level"].is_object() { look(&json!({ "id": id, "way": way, "lv": along(&r["level"], share + 0.13) })); }
                        }
                    }
                }
            });
        }
    });
    let bad = bad.into_inner().unwrap();
    println!("{} rules, {} runs the same as their bot, {} of them with a vote, {} not", ids.len(), ran.load(Ordering::Relaxed), traded.load(Ordering::Relaxed), bad.len());
    assert!(bad.is_empty(), "{} differ:\n{}", bad.len(), bad.join("\n"));
    assert!(traded.load(Ordering::Relaxed) > 200, "too few of the rules ever voted for this to show anything");
    h.workers.stop();
    let _ = std::fs::remove_dir_all(&root);
}
