//! `test.*`: run a bot on past bars and say what happened.
//!
//! A test is three runs of the same bot: the whole range, the stretch the person tuned on (`search`) and the last
//! days kept unseen. The bot runs in a Python process; the figures around the runs (holding the coin instead,
//! months, where the money went, the four checks) are computed here. So is everything the Test screens show next
//! to a run: the bars and open profit Replay plays (`replay`), the grid of Optimise with its best and its honest
//! cell (`optimise`, kept as `optimise/<bot>.json`), two saved tests side by side (`compare`), a report as a file
//! (`export`).

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Map, Value};
use truefill_core::Data;

use super::helpers::{Code, Frozen};
use crate::ctx::{bad, failed, flag, int_or, missing, now_ms, num_or, safe_name, str_of, write_atomic, Fail, Host, Key, Res};

/// Everything this area writes (saved tests and their list, a finished search, an export) goes through here one at
/// a time: a screen may ask twice at once, and two writers of one file would trip over each other.
static WRITES: Mutex<()> = Mutex::new(());

const DAY: f64 = 86_400_000.0;
/// The way a saved test's figures were worked out. 2 (0.1.4): a day of the Sharpe ratio is 24 hours, no longer 24 bars.
/// A test saved before has none.
const REV: u64 = 2;
/// Volatilities that say they are yearly, and were so on 1h candles only before `REV` 2.
const YEARLY: [&str; 4] = ["hist_vol", "parkinson", "garman_klass", "yang_zhang"];

pub fn call(h: &Arc<Host>, verb: &str, a: &Value) -> Res {
    match verb {
        "run" => { let s = Setup::read(h, a)?; run(h, &s, Duration::from_secs(30), None, &mut |_| {}) }
        "start" => start(h, a),
        "optimise" => optimise(h, a),
        "optimised" => { let stem = safe_name(str_of(a, "file")?, ".py")?; Ok(h.read::<Value>(&format!("optimise/{}.json", stem.trim_end_matches(".py"))).unwrap_or(Value::Null)) }
        "replay" => replay(h, a),
        "compare" => compare(h, a),
        "export" => export(h, a),
        "get" => saved(h, &a["id"]),
        "list" => Ok(list(h, a["file"].as_str())),
        "delete" => { let _one = WRITES.lock().unwrap_or_else(|e| e.into_inner()); let id = safe_name(str_of(a, "id")?, "")?; let _ = std::fs::remove_file(h.path(&format!("tests/{id}.json"))); index_drop(h, &id)?; Ok(list(h, None)) }
        _ => super::unknown("test", verb),
    }
}

/// Everything that decides a test's result.
#[derive(Clone)]
pub struct Setup {
    pub file: String,
    pub path: String,
    pub class: Option<String>,
    pub key: Key,
    pub params: Value,
    pub cap: f64,
    pub fee: f64,
    /// Every order is this many times what the bot asked for; funding charged or left out.
    pub lev: f64,
    pub funding: bool,
    /// First bar traded, bar after the last, first unseen bar.
    pub i0: usize,
    pub i1: usize,
    pub split: usize,
    /// Bars left out at the end because numbers are being tried (`seen`): the answer names them and has no figure of theirs.
    pub kept: usize,
    pub save: bool,
}

impl Setup {
    pub fn read(h: &Arc<Host>, a: &Value) -> Result<(Setup, Arc<Data>), Fail> {
        let file = safe_name(str_of(a, "file")?, ".py")?;
        let path = super::bots::path(h, &file)?;
        if !path.exists() { return Err(missing(format!("there is no bot file {file}"))); }
        // no market given: the bot's own
        let (key, d) = if a["market"].is_object() { h.market(a)? } else { h.market(&json!({ "market": super::bots::market_of(h, &file) }))? };
        Ok((Setup::on(h, a, file, path.display().to_string(), key, &d)?, d))
    }

    /// The same for a file and bars the caller already has.
    pub fn on(h: &Arc<Host>, a: &Value, file: String, path: String, key: Key, d: &Data) -> Result<Setup, Fail> {
        let set = super::app::settings(h);
        let step = step_of(&key, d);
        let warm = int_or(a, "warm", 300).min(d.n.saturating_sub(2)).max(2);
        // the range: bar numbers (`i0`, `i1`) or times (`from`, `to`), else everything after the warm-up
        let at = |t: i64| d.t.partition_point(|x| *x < t);
        let i0 = a["i0"].as_u64().map(|x| x as usize).or_else(|| a["from"].as_i64().map(at)).unwrap_or(warm).clamp(2.min(d.n), d.n);
        let end = closed(h, &key, d, step).max(i0);
        let i1 = a["i1"].as_u64().map(|x| x as usize).or_else(|| a["to"].as_i64().map(|t| at(t + 1))).unwrap_or(end).clamp(i0, end);
        if i1 <= i0 + 1 {
            // the dates the person typed hold none: say which ones there are
            if let (true, Some(x), Some(y)) = (a["from"].as_i64().or(a["to"].as_i64()).is_some(), d.t.first(), d.t.last()) {
                let on = |t: i64| { let (y, m, d, ..) = civil(t); format!("{d} {} {y}", super::market::MON[m as usize - 1]) };
                return Err(bad(format!("No candles to test between those dates. This market has them from {} to {}.", on(*x), on(*y))));
            }
            return Err(bad("the range holds no bars to trade"));
        }
        let days = num_or(a, "unseen_days", set["unseen_days"].as_f64().unwrap_or(100.0)).max(0.0);
        let unseen = ((days * DAY) / step as f64).round() as usize;
        // the unseen stretch is never more than half the range, and none at all on a range too short to split
        let split = if unseen == 0 || i1 - i0 < 40 { i1 } else { i1 - unseen.min((i1 - i0) / 2) };
        let fee = a["fee"].as_f64().or_else(|| super::app::taker_fee(h, &key.venue, &key.symbol)).unwrap_or(0.00028);
        let lev = lev_of(a, &set)?;
        let s = Setup { path, file, class: a["name"].as_str().map(String::from), key, params: if a["params"].is_object() { a["params"].clone() } else { json!({}) },
            cap: num_or(a, "cap", set["cash"].as_f64().unwrap_or(10_000.0)), fee, lev, funding: a["funding"].as_bool().unwrap_or(true), i0, i1, split, kept: 0, save: flag(a, "save") };
        // `seen`: the Report while its sliders are off the bot's numbers. Such a run is never a saved test
        Ok(if flag(a, "seen") { Setup { kept: i1 - split, save: false, ..s.seen(d).0 } } else { s })
    }

    /// The same without the days kept unseen, and how many days those are: what a screen shows while a bot is chosen or
    /// its numbers are tuned (New bot, Code). The Report shows the whole range and both parts.
    pub fn seen(&self, d: &Data) -> (Setup, f64) {
        (Setup { i1: self.split, ..self.clone() }, (self.i1 - self.split) as f64 * step_of(&self.key, d) as f64 / DAY)
    }
}

/// The most a test's orders are multiplied by.
pub const LEV_MOST: f64 = 100.0;

/// The leverage asked for, else the one new tests start with.
pub fn lev_of(a: &Value, set: &Value) -> Result<f64, Fail> {
    let lev = num_or(a, "lev", set["lev"].as_f64().unwrap_or(1.0));
    if !(lev >= 1.0 && lev <= LEV_MOST) { return Err(bad(format!("Leverage is between 1x and {LEV_MOST:.0}x."))); }
    Ok(lev)
}

/// Milliseconds one bar lasts.
pub fn step_of(key: &Key, d: &Data) -> i64 {
    truefill_data::step_ms(&key.tf).unwrap_or_else(|| match d.step_ms() { 0 => 3_600_000, s => s })
}

/// How many bars had closed when they were saved. One that had not is not history yet, and stays half made on the disk until the next
/// download, also after its end: no test trades it, and nothing that shows a test's figure does (`combine.rs`).
pub fn closed(h: &Host, key: &Key, d: &Data, step: i64) -> usize {
    let saved = h.store.whole_to(&key.venue, &key.symbol, &key.tf).map_or_else(now_ms, |t| t.min(now_ms()));
    d.t.partition_point(|x| x.saturating_add(step) <= saved)
}

fn one(h: &Arc<Host>, s: &Setup, path: &str, data: &str, i0: usize, i1: usize, limit: Duration, cancel: Option<&AtomicBool>, on_event: &mut dyn FnMut(&Value)) -> Result<Value, Fail> {
    h.workers.call(&json!({ "cmd": "test", "file": path, "data": data, "params": s.params, "i0": i0, "i1": i1, "cap": s.cap, "fee": s.fee, "lev": s.lev, "funding": s.funding, "name": s.class }), limit, cancel, on_event)
}

/// A bot's own mistake, or its process running out of time, as the answer the Code screen shows.
fn trouble(file: &str, e: Fail) -> Value {
    json!({ "error": { "type": match e.code { "timeout" => "Timeout", "cancelled" => "Stopped", "python" => "Python", _ => "Error" }, "message": e.message, "file": file, "line": null, "function": null, "text": "", "trace": [] }, "printed": e.detail })
}

fn brief(r: &Value) -> Value {
    json!({ "net": r["net"], "n": r["n"], "dd": r["dd"], "win": r["win"], "pf": r["pf"], "sharpe": r["sharpe"], "fees": r["fees"], "fund": r["fund"] })
}

/// The numbers of a bot (its `Param`s, `about` = what its file defines) with the range each may take: `{name, value, lo, hi, step, percent, whole,
/// line, col, end}`. With `used` (the values one run had) `value` is the run's and `saved` the file's.
fn numbers(about: Value, class: &Value, used: Option<&Value>) -> Value {
    let bots = about["bots"].as_array().cloned().unwrap_or_default();
    let Some(c) = bots.iter().find(|b| b["name"] == *class).or(bots.first()) else { return json!([]) };
    Value::Array(c["params"].as_array().map(|ps| ps.iter().map(|p| {
        let mut p = p.clone();
        p["saved"] = p["value"].clone();
        if let Some(v) = used.map(|u| &u[p["name"].as_str().unwrap_or("")]).filter(|v| !v.is_null()) { p["value"] = v.clone(); }
        p
    }).collect()).unwrap_or_default())
}

fn rounded(v: &Value, k: f64) -> Value {
    Value::Array(v.as_array().map(|a| a.iter().map(|x| x.as_f64().map(|f| json!((f * k).round() / k)).unwrap_or(Value::Null)).collect()).unwrap_or_default())
}

/// Run the test. A mistake in the bot is an answer (`{error: {type, message, line, …}}`), not a failure.
pub fn run(h: &Arc<Host>, (s, d): &(Setup, Arc<Data>), limit: Duration, cancel: Option<&AtomicBool>, on_event: &mut dyn FnMut(&Value)) -> Res {
    let pinned = h.pin(&s.key, d)?;
    let data = pinned.path();
    let mut bot = Frozen::new(&s.path, h.path("cache").join(format!("run-{}", h.id())));
    let all = match one(h, s, &s.path, &data, s.i0, s.i1, limit, cancel, on_event) {
        Ok(a) if a["ok"] == true => a,
        Ok(a) => return Ok(json!({ "error": a["error"], "printed": a["printed"], "file": s.file })),
        Err(e) if e.code == "cancelled" => return Err(e),
        Err(e) => { let mut t = trouble(&s.path, e); t["file"] = json!(s.file); return Ok(t); }
    };
    let r = &all["result"];
    // the two stretches run after the whole: their bars count on from it in what a job says (`start`)
    // a bot can go through the whole and stop when a stretch runs alone: that stretch has no result, and `alone` says why
    let mut alone: Vec<Value> = Vec::new();
    let mut part = |what: &str, i0: usize, i1: usize| -> Res {
        if i1 <= i0 + 1 { return Ok(Value::Null); }
        let before = (s.i1 - s.i0 + i0 - s.i0) as u64;
        let ran = match bot.copy() {
            Ok(copy) => one(h, s, copy.as_deref().unwrap_or(&s.path), &data, i0, i1, limit, cancel, &mut |e| { let mut e = e.clone(); e["done"] = json!(before + e["done"].as_u64().unwrap_or(0)); on_event(&e); }),
            Err(e) => Err(e.into()),
        };
        let error = match ran {
            Ok(a) if a["ok"] == true => return Ok(brief(&a["result"])),
            Ok(a) => a["error"].clone(),
            Err(e) if e.code == "cancelled" => return Err(e),
            Err(e) => trouble(&s.path, e)["error"].clone(),
        };
        // the file by its name: the stretch may have run a copy in the cache folder
        let file = error["file"].as_str().and_then(|p| std::path::Path::new(p).file_name()).and_then(|n| n.to_str()).unwrap_or(&s.file).to_string();
        alone.push(json!({ "stretch": what, "type": error["type"], "message": error["message"], "file": file, "line": error["line"], "function": error["function"] }));
        Ok(Value::Null)
    };
    let (search, unseen) = if s.split < s.i1 { (part("search", s.i0, s.split)?, part("unseen", s.split, s.i1)?) } else { (Value::Null, Value::Null) };
    let f = |k: &str| r[k].as_f64().unwrap_or(0.0);
    let (net, n) = (f("net"), r["n"].as_u64().unwrap_or(0));

    // holding the coin instead, from the same bar with the same money
    let c0 = d.c[s.i0];
    let hold: Vec<f64> = (s.i0..s.i1).map(|i| s.cap * d.c[i] / c0).collect();
    let hold_net = hold.last().copied().unwrap_or(s.cap) - s.cap;

    // equity by calendar month (UTC): where it stood when the month began and when it ended
    let eq: Vec<f64> = r["eq"].as_array().map(|a| a.iter().map(|x| x.as_f64().unwrap_or(f64::NAN)).collect()).unwrap_or_default();
    let (mut months, mut prev, mut pm): (Vec<Value>, f64, i64) = (Vec::new(), s.cap, -1);
    let mut cur: Option<(i64, f64, f64)> = None;
    for (k, e) in eq.iter().enumerate() {
        let t = d.t[s.i0 + k];
        let m = month_of(t);
        if m != pm { if let Some((t0, a, z)) = cur.take() { months.push(json!({ "t": t0, "start": a, "end": z, "ret": z / a - 1.0 })); } cur = Some((t, prev, prev)); pm = m; }
        if let Some(c) = cur.as_mut() { c.2 = *e; }
        prev = *e;
    }
    if let Some((t0, a, z)) = cur { months.push(json!({ "t": t0, "start": a, "end": z, "ret": z / a - 1.0 })); }

    // longs and shorts apart
    let empty = Vec::new();
    let trades = r["trades"].as_array().unwrap_or(&empty);
    let side = |sgn: i64| -> Value {
        let l: Vec<f64> = trades.iter().filter(|t| t["side"].as_i64() == Some(sgn)).map(|t| t["net"].as_f64().unwrap_or(0.0)).collect();
        let sum: f64 = l.iter().sum();
        json!({ "n": l.len(), "win": l.iter().filter(|x| **x > 0.0).count() as f64 / l.len().max(1) as f64, "avg": sum / l.len().max(1) as f64, "net": sum })
    };

    let (big, gone) = larger(trades, s.cap, s.lev);
    let small = tiny(trades, s.cap, s.lev);
    let twice = both(trades, d, s.fee);
    let stock_split = super::split::seen(h, &s.key, d, step_of(&s.key, d), s.i0, s.i1, trades);

    // can you trust it: profit on the unseen days, better than holding, enough trades, and (once checked) true fill
    let un = unseen["net"].as_f64();
    let fill = h.read::<Value>(&format!("fills/{}.json", s.file.trim_end_matches(".py"))).filter(|v| (v["params"] == s.params || v["params"] == r["params"]) && v["market"] == json!(s.key));
    let account = json!({ "cap": s.cap, "lev": s.lev, "fee": s.fee, "funding": s.funding });
    let mut checks = vec![
        json!({ "key": "unseen", "label": "Profit on unseen days", "ok": un.map(|x| x > 0.0), "value": un }),
        json!({ "key": "hold", "label": format!("Beats holding {}", super::tell::coin(&s.key.symbol)), "ok": net > hold_net, "value": hold_net }),
        json!({ "key": "trades", "label": "Enough trades", "ok": n >= 30, "value": n }),
    ];
    checks.push(fill_check(fill.as_ref(), &s.key.venue, &r["trades"], &account));
    // no figure for the unseen days because the bot stopped there, and not because none were kept
    if let Some(e) = alone.iter().find(|e| e["stretch"] == "unseen") { checks[0]["stopped"] = json!(format!("{}: {}", e["type"].as_str().unwrap_or("Error"), e["message"].as_str().unwrap_or(""))); }
    // a check that has not been made is not a pass: the score is out of all four
    let score = checks.iter().filter(|c| c["ok"] == true).count();

    // how long each stretch is: its bars times the length of one bar
    let step = step_of(&s.key, d);
    let days = |a: usize, b: usize| b.saturating_sub(a) as f64 * step as f64 / DAY;

    let about = match bot.copy()? { Some(p) => super::bots::describe_at(h, &p), None => super::bots::describe(h, &s.file).unwrap_or(Value::Null) };
    // the first test since those four are yearly on every timeframe: a bot that compares one with a number reads another
    let before = step != 3_600_000 && index(h).iter().find(|t| t["file"] == s.file && t["market"] == json!(s.key)).is_some_and(|t| t["rev"].is_null());
    let yearly: Vec<&str> = if before { YEARLY.into_iter().filter(|n| reads(&bot.code, n)).collect() } else { vec![] };
    let mut out = json!({
        "rev": REV, "yearly": yearly,
        "bot": { "file": s.file, "name": r["bot"] }, "market": s.key, "params": r["params"], "numbers": numbers(about, &r["bot"], Some(&r["params"])), "cap": s.cap, "fee": s.fee,
        "lev": s.lev, "funding": s.funding,
        "i0": s.i0, "i1": s.i1, "split": s.split, "t0": d.t[s.i0], "t1": d.t[s.i1 - 1], "t_split": d.t.get(s.split).copied(), "step": step,
        "days": days(s.i0, s.i1), "span": { "all": days(s.i0, s.i1), "search": days(s.i0, s.split), "unseen": days(s.split, s.i1) },
        "data": { "bars": d.n, "first": d.t[0], "last": d.t[d.n - 1] }, "times": &d.t[s.i0..s.i1],
        "all": r, "ret": net / s.cap, "search": search, "unseen": unseen, "hold": hold.iter().map(|x| (x * 100.0).round() / 100.0).collect::<Vec<_>>(), "hold_net": hold_net, "months": months,
        "money": { "gross": net + f("fees") + f("fund"), "fees": f("fees"), "fund": f("fund"), "net": net },
        "sides": { "long": side(1), "short": side(-1) }, "larger": big, "tiny": small, "both": twice, "stock_split": stock_split, "gone": gone, "checks": checks, "score": score, "of": checks.len(),
        "log": r["log"], "printed": all["printed"], "t": now_ms(),
    });
    if !alone.is_empty() { out["alone"] = json!(alone); }
    // numbers being tried: how many days this leaves out, and where the range they were asked for ends
    if s.kept > 0 {
        let end = (s.i1 + s.kept).min(d.n);
        out["kept"] = json!(days(s.i1, end));
        out["span"]["unseen"] = out["kept"].clone();
        out["t_end"] = json!(d.t[end - 1]);
    }
    // the curves are for drawing: cents and millionths are enough, and a saved test stays small
    let (e2, d2) = (rounded(&r["eq"], 100.0), rounded(&r["dn"], 1e6));
    if let Some(o) = out["all"].as_object_mut() { o.remove("log"); o.remove("params"); o.remove("bot"); o.insert("eq".into(), e2); o.insert("dn".into(), d2); }
    if s.save {
        // one save at a time: two at once would both read the list of tests before either wrote it
        let _one = WRITES.lock().unwrap_or_else(|e| e.into_inner());
        // the same code, numbers, market and range tested again is the same test: it keeps its id. One that came out
        // another way is not: whatever made the difference, what was saved stays as it was
        let sig = sig_of(s, &bot.code, d, r, &out["numbers"]);
        let id = index(h).iter().find(|t| t["sig"] == sig.as_str() && same(t, &out)).and_then(|t| t["id"].as_str().map(String::from)).unwrap_or_else(|| h.id());
        out["id"] = json!(id);
        out["sig"] = json!(sig);
        h.write(&format!("tests/{id}.json"), &out)?;
        index_add(h, &out)?;
    }
    Ok(out)
}

/// The fourth check: the bot's true fill check on this market, once one was made. One made by a Truefill that priced
/// the venue, a stop or a turn another way is not counted (`ok` null) and says so (`old`: `fill::old_check`, #879, #844). `trades`
/// are the test's own; `made_by` is kept so that the check of a saved test can be told from an older one.
fn fill_check(fill: Option<&Value>, venue: &str, trades: &Value, account: &Value) -> Value {
    let label = "Keeps half at true fill";
    let Some(v) = fill else { return json!({ "key": "fill", "label": label, "ok": null, "value": null }) };
    // with which price limit it was made, how many trades that left out, and what it says without the trades filled far away
    let more = json!({ "limit_bps": v["limit_bps"], "trades": v["inside"], "left_out": v["skipped"], "far": v["far"] });
    let mut out = match super::fill::old_check(venue, v, || Some(trades.clone())) {
        Some(old) => json!({ "key": "fill", "label": label, "ok": null, "value": v["kept"], "made": true, "made_by": v["made_by"], "old": old }),
        None => json!({ "key": "fill", "label": label, "ok": v["kept"].as_f64().map(|k| k >= 0.5), "value": v["kept"], "made": true, "made_by": v["made_by"] }),
    };
    // made with another deposit, leverage or fee: what it kept is not what this account keeps
    if !one_account(v, account, trades) { out["ok"] = Value::Null; out["account"] = json!(true); }
    // under a limit most trades may not have been made at all: what the few others kept says nothing about this test
    let few = !v["limit_bps"].is_null() && v["covered"].as_u64().unwrap_or(0) * 2 < v["inside"].as_u64().unwrap_or(0);
    if few { out["ok"] = Value::Null; out["few"] = json!(true); }
    // a check from before these were written has none of them
    if let (Some(o), Value::Object(m)) = (out.as_object_mut(), more) { o.extend(m.into_iter().filter(|(k, x)| !x.is_null() && (k != "trades" && k != "left_out" || !v["limit_bps"].is_null()))); }
    out
}

/// The same deposit, fee or leverage, however its last digits were worked out.
fn near(a: &Value, b: &Value) -> bool { match (a.as_f64(), b.as_f64()) { (Some(a), Some(b)) => (a - b).abs() <= 1e-6 * a.abs().max(b.abs()), _ => false } }

/// Whether the saved true fill check `v` was made on the account of the test it stands beside: at ten times the leverage the same
/// book takes ten times as much, and a check at 1x says nothing of that. One from before 0.1.8 names no deposit and no leverage: there
/// the size of a trade that both hold tells.
fn one_account(v: &Value, account: &Value, trades: &Value) -> bool {
    if !near(&v["fee"], &account["fee"]) { return false; }
    if v["cap"].is_number() { return near(&v["cap"], &account["cap"]) && near(&v["lev"], &account["lev"]) && v["funding"] == account["funding"]; }
    let all = trades.as_array().map(Vec::as_slice).unwrap_or_default();
    v["rows"].as_array().into_iter().flatten().any(|r| all.iter().any(|t| t["t_in"] == r["t_in"] && t["side"] == r["side"] && near(&t["q"], &r["q"])))
}

/// A saved test of a venue that a later Truefill priced anew reads the bot's true fill check as it is now, and its
/// score with it: the check it was saved with may be out of date (#879). So does a test with a stop or a turn in it whose check
/// is from before 0.1.5 (#844). Other saved tests stay as they were saved, and no file changes.
fn fill_now(h: &Host, mut t: Value) -> Value {
    let venue = t["market"]["venue"].as_str().unwrap_or("").to_string();
    let trades = t["all"]["trades"].clone();
    // 0.1.0 and 0.1.1 wrote no `made`: there a check with a figure was made
    let made_before = t["checks"].as_array().into_iter().flatten().any(|c| c["key"] == "fill" && (c["made"] == true || !c["value"].is_null()) && super::fill::before_stops_and_turns(c["made_by"].as_str()));
    let touched = made_before && (super::fill::stops(&trades) || super::fill::turns(&trades).is_none_or(|t| !t.is_empty()));
    let file = t["bot"]["file"].as_str().unwrap_or("").trim_end_matches(".py").to_string();
    // the numbers the test ran with: a saved test keeps those, not the ones it was asked with
    let fill = h.read::<Value>(&format!("fills/{file}.json")).filter(|v| v["params"] == t["params"] && v["market"] == t["market"]);
    let account = json!({ "cap": t["cap"], "lev": t["lev"].as_f64().unwrap_or(1.0), "fee": t["fee"], "funding": t["funding"].as_bool().unwrap_or(true) });
    // the very check it was saved with, made on another account: saved as passed by 0.1.7 and before
    let other = |v: &Value| t["checks"].as_array().into_iter().flatten().any(|c| c["key"] == "fill" && c["ok"].is_boolean() && c["value"] == v["kept"]) && !one_account(v, &account, &trades);
    if super::fill::out_of_date(&venue, None).is_none() && !touched && !fill.as_ref().is_some_and(other) { return t; }
    let Some(checks) = t.get_mut("checks").and_then(Value::as_array_mut) else { return t };
    for c in checks.iter_mut().filter(|c| c["key"] == "fill") { *c = fill_check(fill.as_ref(), &venue, &trades, &account); }
    let score = checks.iter().filter(|c| c["ok"] == true).count();
    t["score"] = json!(score);
    t
}

/// Orders larger than the balance at the test's leverage (`buy("200%")`, `buy(20000)` on $10,000): they are filled,
/// because a bot may mean it, and the report has to say so: `{n, most}`, the largest in balances, or nothing. Beside
/// it, when a loss took the whole balance: that moment; nothing was opened after it.
fn larger(trades: &[Value], cap: f64, lev: f64) -> (Value, Value) {
    let (mut cash, mut n, mut most, mut gone) = (cap, 0, 1.0f64, Value::Null);
    for t in trades {
        let x = t["q"].as_f64().unwrap_or(0.0) * t["inp"].as_f64().unwrap_or(0.0) / (cash * lev);
        if x.is_finite() && x > 1.001 { n += 1; most = most.max(x); }
        cash += t["net"].as_f64().unwrap_or(0.0);
        if t["why"] == "Liquidated" { gone = t["t_out"].clone(); }
    }
    (if n > 0 { json!({ "n": n, "most": (most * 100.0).round() / 100.0 }) } else { Value::Null }, gone)
}

/// Whether a bot's code, or a helper file it imports, names this function.
fn reads(code: &Code, name: &str) -> bool {
    std::iter::once(&code.own).chain(code.beside.iter().map(|b| &b.1))
        .any(|c| String::from_utf8_lossy(c).split(|x: char| !(x.is_alphanumeric() || x == '_')).any(|w| w == name))
}

/// Orders of a dollar or less from a bot that had more than $100 to use: how many, or nothing. A plain number is dollars
/// here, while in backtesting.py `buy(size=0.5)` is half the balance: a bot brought over that way makes every trade it
/// should and a profit of a few cents, and nothing else in the report says why.
fn tiny(trades: &[Value], cap: f64, lev: f64) -> Value {
    let (mut cash, mut n) = (cap, 0);
    for t in trades {
        let usd = t["q"].as_f64().unwrap_or(0.0) * t["inp"].as_f64().unwrap_or(0.0) / lev;
        if usd > 0.0 && usd <= 1.001 && cash > 100.0 { n += 1; }
        cash += t["net"].as_f64().unwrap_or(0.0);
    }
    if n > 0 { json!(n) } else { Value::Null }
}

/// Trades whose last bar reached the stop and the take: `{n, more}`, or nothing. A candle does not say which came first and
/// the test counts the stop, so `more` is what these trades would have made on top with the take first, their sizes kept. A
/// bar that opened beyond the stop is not one of them: there the stop came first.
fn both(trades: &[Value], d: &Data, fee: f64) -> Value {
    let (mut n, mut more) = (0, 0.0);
    for t in trades.iter().filter(|t| t["why"] == "Stop") {
        let f = |k: &str| t[k].as_f64();
        let (Some(stop), Some(take), Some(out), Some(q), Some(j)) = (f("stop"), f("take"), f("out"), f("q"), t["j"].as_u64()) else { continue };
        let (Some(o), Some(h), Some(l)) = (d.o.get(j as usize), d.h.get(j as usize), d.l.get(j as usize)) else { continue };
        let long = t["side"].as_i64() == Some(1);
        let hit = if long { *o > stop && *h >= take } else { *o < stop && *l <= take };
        if hit {
            n += 1;
            more += q * (take - out) * (if long { 1.0 } else { -1.0 } - fee);
        }
    }
    if n > 0 { json!({ "n": n, "more": more }) } else { Value::Null }
}

/// Whether a line of the list of saved tests has the figures of this one.
fn same(line: &Value, t: &Value) -> bool {
    ["net", "n", "dd"].iter().all(|k| match (line[k].as_f64(), t["all"][k].as_f64()) { (Some(a), Some(b)) => (a - b).abs() <= 1e-6 * a.abs().max(1.0), (a, b) => a.is_none() && b.is_none() })
}

/// What decides a result, as one short string: the bot's code and the helper files it imports, its numbers, the market,
/// the range, the money.
fn sig_of(s: &Setup, code: &Code, d: &Data, r: &Value, numbers: &Value) -> String {
    let mut x: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |b: &[u8]| for c in b { x ^= *c as u64; x = x.wrapping_mul(0x0000_0100_0000_01b3); };
    // the code with its numbers blanked: 15 / 140 written in the file and 15 / 140 tried from the Report are one test
    let mut lines: Vec<Vec<u8>> = code.own.split(|c| *c == b'\n').map(|l| l.to_vec()).collect();
    let mut spans: Vec<(usize, usize, usize)> = numbers.as_array().map(|n| n.iter().filter_map(|p| Some((p["line"].as_u64()? as usize, p["col"].as_u64()? as usize, p["end"].as_u64()? as usize))).collect()).unwrap_or_default();
    spans.sort_by(|a, b| b.cmp(a));
    for (line, col, end) in spans { if let Some(l) = lines.get_mut(line.wrapping_sub(1)) { if col <= end && end <= l.len() { l.splice(col..end, *b"_"); } } }
    for l in &lines { eat(l); eat(b"\n"); }
    eat(format!("|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}", s.key.id(), r["bot"], r["params"], s.cap, s.fee, s.i0, s.i1, s.split, d.n, d.t[s.i0], d.c[s.i1 - 1]).as_bytes());
    // a test at 1x with funding keeps the id it had before these two existed
    if s.lev != 1.0 || !s.funding { eat(format!("|{}|{}", s.lev, s.funding).as_bytes()); }
    // and so does one whose bot imports no file of the person's
    for (name, text) in &code.beside { eat(format!("|{name}|").as_bytes()); eat(text); }
    format!("{x:016x}")
}

/// Year, month (1 to 12), day, hour, minute of a time, UTC (civil-from-days, Howard Hinnant).
pub fn civil(t: i64) -> (i64, i64, i64, i64, i64) {
    let z = t.div_euclid(86_400_000) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    let ms = t.rem_euclid(86_400_000);
    (y, m, day, ms / 3_600_000, ms / 60_000 % 60)
}

/// Months since 1970.
fn month_of(t: i64) -> i64 { let (y, m, ..) = civil(t); y * 12 + m - 1 }

/// The same test as a job: the Report watches it, shows how far it is and can stop it. A bot may take half an hour here
/// (`test.run` gives it 30 seconds). It is saved and read with `test.get`; with `save: false` the result is the whole
/// answer. A bot asked for again with the same settings while it runs is the same job.
fn start(h: &Arc<Host>, a: &Value) -> Res {
    let mut a = a.clone();
    if a["save"].is_null() { a["save"] = json!(true); }
    let s = Setup::read(h, &a)?;
    let code = std::fs::read(&s.0.path).unwrap_or_default().iter().fold(0xcbf2_9ce4_8422_2325u64, |x, c| (x ^ *c as u64).wrapping_mul(0x0000_0100_0000_01b3));
    let about = json!({ "file": s.0.file, "market": s.0.key, "bars": s.0.i1 - s.0.i0, "asked": a, "code": format!("{code:016x}") });
    // not the number of bars: a candle that came in meanwhile makes it no other test
    let same = |j: &Value| ["file", "market", "asked", "code"].iter().all(|k| j[*k] == about[*k]);
    if let Some(j) = h.jobs.list(Some("test")).as_array().into_iter().flatten().find(|j| j["state"] == "running" && same(&j["about"])) { return Ok(json!({ "job": j["id"], "already": true })); }
    let save = s.0.save;
    let id = h.jobs.start(h, "test", about, move |h, job| {
        // with days kept unseen every bar runs twice: once in the whole, once in its stretch
        let (total, began) = ((s.0.i1 - s.0.i0) * if s.0.split < s.0.i1 { 2 } else { 1 }, now_ms());
        let r = run(h, &s, Duration::from_secs(1800), Some(&job.cancel), &mut |e| { job.progress(json!({ "done": e["done"], "total": total, "equity": e["equity"], "trades": e["trades"], "t": e["t"] })); })?;
        if !job.cancelled() {
            // the file's name, as every screen: two copies of one bot have the same class
            let (name, late) = (s.0.file.trim_end_matches(".py"), if s.0.split < s.0.i1 { ", unseen days in it" } else { "" });
            let link = format!("bot/{}/report", s.0.file);
            match (r["error"].is_null(), r["all"]["net"].as_f64()) {
                (true, Some(net)) => super::tell::done(h, began, format!("{name}: the test is done"), match (r["all"]["n"].as_u64().unwrap_or(0), r["all"]["note"].as_str()) { (0, Some(why)) => why.to_string(), (n, _) => format!("{} in {n} {}{late}", super::paper::run::usd0(net), if n == 1 { "trade" } else { "trades" }) }, link, Some(if net >= 0.0 { "up" } else { "dn" })),
                _ => super::tell::done(h, began, format!("{name}: the test stopped"), r["error"]["message"].as_str().unwrap_or("The bot made a mistake").to_string(), link, Some("dn")),
            }
        }
        Ok(if save { json!({ "id": r["id"], "error": r["error"], "printed": r["printed"], "file": r["file"], "net": r["all"]["net"], "n": r["all"]["n"] }) } else { r })
    });
    Ok(json!({ "job": id }))
}

/// Values of one parameter to try: a list, or `{from, to, step}`.
fn values(v: &Value) -> Result<Vec<Value>, Fail> {
    if let Some(a) = v.as_array() { return Ok(a.clone()); }
    let (a, z, s) = (num_or(v, "from", f64::NAN), num_or(v, "to", f64::NAN), num_or(v, "step", f64::NAN));
    if !(s > 0.0) || !(z >= a) { return Err(bad("a range is {from, to, step}")); }
    let n = ((z - a) / s + 1e-9).floor() as usize + 1;
    if n > 400 { return Err(bad("a range is at most 400 values")); }
    Ok((0..n).map(|k| { let x = a + k as f64 * s; if x.fract().abs() < 1e-9 && s.fract() == 0.0 && a.fract() == 0.0 { json!(x.round() as i64) } else { json!((x * 1e9).round() / 1e9) } }).collect())
}

/// Try every combination of `grid` on the search stretch, then run each on the unseen days too: a job.
/// Result: `{keys, values, rows: [{params, search: {net, n, dd, …}, unseen: {…}}], best, honest, both, top, days}`.
/// A combination that stops only on the unseen days has `unseen: null` and `stopped`, the reason: the search is kept.
/// `best` is the row that earned most in the search; `honest` the one that earned on both stretches and whose
/// weaker stretch (profit a day) is the strongest; `both` how many rows earned on both; `top` the nine best of the
/// search; `asked` the grid as it was asked (to fill the form again). `order` names the parameters in the order
/// their axes are wanted. A finished run is kept as `optimise/<bot>.json` (`test.optimised` reads it); a stopped
/// one keeps nothing.
fn optimise(h: &Arc<Host>, a: &Value) -> Res {
    let s = Setup::read(h, a)?;
    let grid = a["grid"].as_object().ok_or_else(|| bad("grid is {parameter: values}"))?;
    // the axes in the order the person chose them (`order`), else by name
    let mut keys: Vec<String> = grid.keys().cloned().collect();
    if let Some(order) = a["order"].as_array() { keys.sort_by_key(|k| order.iter().position(|o| o.as_str() == Some(k.as_str())).unwrap_or(usize::MAX)); }
    let vals: Vec<Vec<Value>> = keys.iter().map(|k| values(&grid[k])).collect::<Result<_, _>>()?;
    let asked = a["grid"].clone();
    let cells: usize = vals.iter().map(|v| v.len()).product();
    if cells == 0 || cells > 20_000 { return Err(bad("an optimise run is 1 to 20,000 combinations")); }
    let about = json!({ "file": s.0.file, "market": s.0.key, "cells": cells, "keys": keys });
    let id = h.jobs.start(h, "optimise", about, move |h, job| {
        let (s, d) = &s;
        let began = now_ms();
        let pinned = h.pin(&s.key, d)?;
        let data = pinned.path();
        let mut bot = Frozen::new(&s.path, h.path("cache").join(format!("run-{}", h.id())));
        let grid: Map<String, Value> = keys.iter().cloned().zip(vals.iter().map(|v| Value::Array(v.clone()))).collect();
        // one bar alone is no test, there as in `part` of `run`
        let two = s.split + 1 < s.i1;
        let total = if two { cells * 2 } else { cells };
        job.progress(json!({ "done": 0, "total": total }));
        let mut ask = |i0: usize, i1: usize, base: usize, job: &crate::jobs::Run| -> Result<Vec<Value>, Fail> {
            let path = bot.copy()?.unwrap_or_else(|| s.path.clone());
            let cmd = json!({ "cmd": "optimise", "file": path, "data": data, "grid": grid, "fixed": s.params, "i0": i0, "i1": i1, "cap": s.cap, "fee": s.fee, "lev": s.lev, "funding": s.funding, "name": s.class, "soft": base > 0 });
            let a = h.workers.call(&cmd, Duration::from_secs(3600), Some(&job.cancel), &mut |e| { job.progress(json!({ "done": base + e["done"].as_u64().unwrap_or(0) as usize * cells / 100, "total": total })); })?;
            if a["ok"] != true { return Err(Fail::new("bot", a["error"]["message"].as_str().unwrap_or("the bot failed").to_string()).with(a["error"].clone())); }
            Ok(a["result"]["rows"].as_array().cloned().unwrap_or_default())
        };
        let search = ask(s.i0, s.split, 0, job)?;
        let unseen = if two { ask(s.split, s.i1, cells, job)? } else { Vec::new() };
        if job.cancelled() { return Err(Fail::new("cancelled", "Stopped")); }
        let rows: Vec<Value> = search.iter().enumerate().map(|(k, r)| {
            let (late, why) = (unseen.get(k), unseen.get(k).and_then(|u| u["stopped"].as_str()));
            let mut row = json!({ "params": r["params"], "search": brief(r), "unseen": late.filter(|_| why.is_none()).map(brief) });
            if let Some(w) = why { row["stopped"] = json!(w); }
            row
        }).collect();
        let net = |r: &Value, k: &str| r[k]["net"].as_f64();
        let best = rows.iter().enumerate().max_by(|a, b| net(a.1, "search").unwrap_or(f64::MIN).total_cmp(&net(b.1, "search").unwrap_or(f64::MIN))).map(|(k, _)| k);
        let step = step_of(&s.key, d);
        let (ds, du) = ((s.split - s.i0) as f64 * step as f64 / DAY, (s.i1 - s.split) as f64 * step as f64 / DAY);
        let good = |r: &Value| -> Option<f64> { let (a, b) = (net(r, "search")?, net(r, "unseen")?); if a > 0.0 && b > 0.0 && ds > 0.0 && du > 0.0 { Some((a / ds).min(b / du)) } else { None } };
        let both = rows.iter().filter(|r| good(r).is_some()).count();
        let honest = rows.iter().enumerate().filter_map(|(k, r)| good(r).map(|g| (k, g))).max_by(|a, b| a.1.total_cmp(&b.1)).map(|x| x.0);
        let mut top: Vec<usize> = (0..rows.len()).collect();
        top.sort_by(|a, b| net(&rows[*b], "search").unwrap_or(f64::MIN).total_cmp(&net(&rows[*a], "search").unwrap_or(f64::MIN)));
        top.truncate(9);
        let out = json!({ "keys": keys, "values": vals, "rows": rows, "best": best, "honest": honest, "both": both, "top": top, "cells": cells, "days": { "search": ds, "unseen": du },
            "i0": s.i0, "split": s.split, "i1": s.i1, "t0": d.t[s.i0], "t1": d.t[s.i1 - 1], "market": s.key, "file": s.file, "fixed": s.params, "cap": s.cap, "fee": s.fee, "lev": s.lev, "funding": s.funding,
            "numbers": numbers(super::bots::describe(h, &s.file).unwrap_or(Value::Null), &json!(s.class), None), "asked": asked, "t": now_ms() });
        { let _one = WRITES.lock().unwrap_or_else(|e| e.into_inner()); h.write(&format!("optimise/{}.json", s.file.trim_end_matches(".py")), &out)?; }
        super::tell::done(h, began, format!("{}: the optimise run is done", s.file.trim_end_matches(".py")),
            if two { format!("{cells} combinations, {both} earned on both stretches") } else { format!("{cells} combinations tested, no days kept unseen") }, format!("bot/{}/optimise", s.file), None);
        Ok(out)
    });
    Ok(json!({ "job": id }))
}

pub(super) fn saved(h: &Host, id: &Value) -> Res {
    let id = safe_name(id.as_str().ok_or_else(|| bad("say which test"))?, "")?;
    h.read::<Value>(&format!("tests/{id}.json")).map(again).map(|t| fill_now(h, t)).ok_or_else(|| missing("that test is gone"))
}

/// A test saved before `REV` 2 has the Sharpe ratio of a day of 24 bars: right on 1h, five times too large on 1d. It is
/// worked out again from the account it saved, and `sharpe_was` keeps the old one so the screen can say so. The file
/// stays as it is.
fn again(mut t: Value) -> Value {
    if !t["rev"].is_null() { return t; }
    let eq: Vec<f64> = t["all"]["eq"].as_array().map(|a| a.iter().filter_map(|x| x.as_f64()).collect()).unwrap_or_default();
    let at: Vec<i64> = t["times"].as_array().map(|a| a.iter().filter_map(|x| x.as_i64()).collect()).unwrap_or_default();
    let Some(was) = t["all"]["sharpe"].as_f64() else { return t };
    if eq.len() < 2 || eq.len() != at.len() { return t; }
    let now = truefill_core::engine::sharpe(&eq, &at);
    if (now - was).abs() >= 0.005 { t["all"]["sharpe"] = json!(now); t["sharpe_was"] = json!(was); }
    t
}

/// What Replay plays: one test (`test` = a saved one's id, else the bot as its file is now, run once), the bars it
/// ran on with some before them, the profit of the open position at every close, and the lines of the indicators
/// the bot's file defines itself. Bars are numbered as the test numbered them: `bars.from` is the number of the
/// first one sent, so a trade's `i` is `bars.t[i - bars.from]`.
fn replay(h: &Arc<Host>, a: &Value) -> Res {
    let mut test = if a["test"].is_string() { saved(h, &a["test"])? } else { let s = Setup::read(h, a)?; run(h, &s, Duration::from_secs(30), None, &mut |_| {})? };
    if !test["error"].is_null() { return Ok(test); }
    let key: Key = serde_json::from_value(test["market"].clone()).map_err(|_| failed("this test does not say which market it ran on"))?;
    let d = h.data(&key)?;
    let (i0, i1) = (test["i0"].as_u64().unwrap_or(0) as usize, test["i1"].as_u64().unwrap_or(0) as usize);
    let (t0, t1) = (test["t0"].as_i64().unwrap_or(0), test["t1"].as_i64().unwrap_or(0));
    // where the test's first bar is among the bars held today (more history may have arrived since it ran)
    let at = d.t.partition_point(|x| *x < t0);
    if i1 <= i0 || at + (i1 - i0) > d.n || d.t[at] != t0 || d.t[at + (i1 - i0) - 1] != t1 {
        return Err(Fail::new("stale", "The bars of this market changed since this test ran. Run the test again."));
    }
    let (lo, hi) = (at.saturating_sub(240), at + (i1 - i0));
    let shift = at as i64 - i0 as i64;

    let empty = Vec::new();
    let mut open = vec![0.0; i1 - i0];
    for t in test["all"]["trades"].as_array().unwrap_or(&empty) {
        let (i, j) = (t["i"].as_u64().unwrap_or(0) as usize, t["j"].as_u64().unwrap_or(0) as usize);
        let (side, q, inp) = (t["side"].as_f64().unwrap_or(0.0), t["q"].as_f64().unwrap_or(0.0), t["inp"].as_f64().unwrap_or(0.0));
        for k in i.max(i0)..j.min(i1) { open[k - i0] = ((side * q * (d.c[(k as i64 + shift) as usize] - inp)) * 100.0).round() / 100.0; }
    }

    // the indicators the bot's file defines itself, computed by the bot's own process
    let (mut plots, mut failed_plots) = (Vec::new(), Vec::new());
    let file = test["bot"]["file"].as_str().unwrap_or("").to_string();
    if let Some(p) = super::bots::path(h, &file).ok().filter(|p| p.exists()) {
        let about = super::bots::describe(h, &file).unwrap_or(Value::Null);
        let inds = about["indicators"].as_array().cloned().unwrap_or_default();
        let data = if inds.is_empty() { String::new() } else { h.dataset(&key)?.display().to_string() };
        for ind in &inds {
            let name = ind["name"].as_str().unwrap_or("");
            match h.workers.call(&json!({ "cmd": "draw", "file": p.display().to_string(), "data": data, "params": {}, "name": name }), Duration::from_secs(10), None, &mut |_| {}) {
                Ok(v) if v["ok"] == true => {
                    let r = &v["result"];
                    let cut = |y: &Value| -> Value { y.as_array().map(|y| json!(y[lo.min(y.len())..hi.min(y.len())])).unwrap_or_else(|| json!([])) };
                    plots.push(json!({ "name": r["name"], "pane": r["pane"], "levels": r["levels"],
                        "lines": r["lines"].as_array().map(|ls| ls.iter().map(|l| json!({ "name": l["name"], "y": cut(&l["y"]) })).collect::<Vec<_>>()).unwrap_or_default(),
                        "marks": r["marks"].as_array().map(|m| m.iter().filter_map(|x| x.as_i64()).filter(|x| *x >= lo as i64 && *x < hi as i64).map(|x| x - shift).collect::<Vec<_>>()).unwrap_or_default() }));
                }
                Ok(v) => failed_plots.push(json!({ "name": name, "message": v["error"]["message"] })),
                Err(e) => failed_plots.push(json!({ "name": name, "message": e.message })),
            }
        }
    }

    if let Some(o) = test.as_object_mut() { for k in ["hold", "months", "times", "log", "printed"] { o.remove(k); } }
    if let Some(o) = test["all"].as_object_mut() { o.remove("dn"); }
    let cut = |s: &[f64]| s[lo..hi].to_vec();
    Ok(json!({ "test": test, "bars": { "from": lo as i64 - shift, "t": &d.t[lo..hi], "o": cut(&d.o), "h": cut(&d.h), "l": cut(&d.l), "c": cut(&d.c) },
        "open": open, "plots": plots, "plot_errors": failed_plots, "step": step_of(&key, &d) }))
}

/// Two saved tests side by side: both (with their equity lines), the figures row by row with which one is better,
/// and the numbers that differ between them. `same` says what else they share. On two accounts (another deposit, leverage or fee,
/// funding charged or not) no figure is called better: $5,000 made on $50,000 is no more than $1,000 on $10,000. Neither is one over
/// other days (`same.days`): $1,000 in 300 days is no more than $500 in 30. The candle that came between two tests is not other days.
fn compare(h: &Arc<Host>, a: &Value) -> Res {
    let (mut x, mut y) = (saved(h, &a["a"])?, saved(h, &a["b"])?);
    // one of the two is kept: they are compared on the days before the unseen ones. A test without such days has only its whole range
    let on = if x["search"].is_object() && y["search"].is_object() { "search" } else { "all" };
    // a row: its key, where the figure is, and whether more of it is better (1), less (-1) or neither (0). The unseen days name no better one
    let rows: [(&str, &[&str], i32); 8] = [("search", &["search", "net"], 1), ("unseen", &["unseen", "net"], 0), ("dd", &[on, "dd"], -1), ("sharpe", &[on, "sharpe"], 1),
        ("pf", &[on, "pf"], 1), ("n", &[on, "n"], 0), ("win", &[on, "win"], 1), ("fees", &[on, "fees"], -1)];
    let at = |t: &Value, path: &[&str]| -> Option<f64> {
        // only the whole test's Sharpe ratio is worked out again for a test from before `REV` 2 (`again`)
        if path == ["search", "sharpe"] && t["rev"].is_null() && t["step"].as_i64() != Some(3_600_000) { return None; }
        let mut v = t; for k in path { v = &v[*k]; } v.as_f64()
    };
    // a test saved before there was a leverage or a switch for funding ran without the one and with the other
    let (lev, funding) = (|t: &Value| json!(t["lev"].as_f64().unwrap_or(1.0)), |t: &Value| t["funding"].as_bool().unwrap_or(true));
    let (cap, lev, fee, funding) = (near(&x["cap"], &y["cap"]), near(&lev(&x), &lev(&y)), near(&x["fee"], &y["fee"]), funding(&x) == funding(&y));
    // the days the rows are of. A new candle moves the end (and the split with it), so both ends may lie 1% of the shorter stretch apart
    let end = if on == "search" { "t_split" } else { "t1" };
    let days = match (x["t0"].as_i64(), x[end].as_i64(), y["t0"].as_i64(), y[end].as_i64()) {
        (Some(p0), Some(p1), Some(q0), Some(q1)) => (p0 - q0).abs().max((p1 - q1).abs()) <= (p1 - p0).min(q1 - q0) / 100,
        _ => x["t0"] == y["t0"] && x[end] == y[end],
    };
    let one = cap && lev && fee && funding && days;
    let rows: Vec<Value> = rows.iter().map(|(key, path, way)| {
        let (p, q) = (at(&x, path), at(&y, path));
        let better = match (p, q) { (Some(p), Some(q)) if one && *way != 0 && p != q => Some(if (q - p) * *way as f64 > 0.0 { "b" } else { "a" }), _ => None };
        json!({ "key": key, "a": p, "b": q, "better": better })
    }).collect();
    let none = Map::new();
    let (pa, pb) = (x["params"].as_object().unwrap_or(&none), y["params"].as_object().unwrap_or(&none));
    let percent = |name: &str| -> bool { [&x, &y].iter().any(|t| t["numbers"].as_array().map(|n| n.iter().any(|p| p["name"] == name && p["percent"] == true)).unwrap_or(false)) };
    let mut names: Vec<&String> = pa.keys().collect();
    for k in pb.keys() { if !pa.contains_key(k) { names.push(k); } }
    let changed: Vec<Value> = names.iter().filter(|k| pa.get(**k) != pb.get(**k)).map(|k| json!({ "name": k, "a": pa.get(*k), "b": pb.get(*k), "percent": percent(k) })).collect();
    let same = json!({ "bot": x["bot"]["file"] == y["bot"]["file"], "market": x["market"] == y["market"], "range": x["t0"] == y["t0"] && x["t1"] == y["t1"], "split": x["t_split"] == y["t_split"],
        "days": days, "cap": cap, "lev": lev, "fee": fee, "funding": funding });
    for t in [&mut x, &mut y] {
        if let Some(o) = t.as_object_mut() { for k in ["hold", "months", "log", "printed"] { o.remove(k); } }
        if let Some(o) = t["all"].as_object_mut() { o.remove("dn"); o.remove("trades"); }
    }
    Ok(json!({ "a": x, "b": y, "on": on, "rows": rows, "changed": changed, "same": same }))
}

/// A saved test as a file a spreadsheet opens: the figures, then every trade. Written to `exports/` in the app's
/// folder; the answer says where.
fn export(h: &Arc<Host>, a: &Value) -> Res {
    let t = saved(h, &a["id"])?;
    let id = t["id"].as_str().unwrap_or("test");
    let stem = t["bot"]["file"].as_str().unwrap_or("bot").trim_end_matches(".py").to_string();
    let when = |v: &Value| v.as_i64().map(|t| { let (y, m, d, hh, mm) = civil(t); format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}") }).unwrap_or_default();
    let cell = |s: &str| if s.contains(',') || s.contains('"') || s.contains('\n') { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() };
    let num = |v: &Value, d: usize| v.as_f64().map(|x| format!("{x:.d$}")).unwrap_or_default();
    let mut s = String::new();
    let mut line = |k: &str, v: String| { s.push_str(&cell(k)); s.push(','); s.push_str(&cell(&v)); s.push('\n'); };
    line("Bot", format!("{} ({})", t["bot"]["name"].as_str().unwrap_or(""), t["bot"]["file"].as_str().unwrap_or("")));
    line("Market", format!("{} {} {}", t["market"]["symbol"].as_str().unwrap_or(""), t["market"]["tf"].as_str().unwrap_or(""), t["market"]["venue"].as_str().unwrap_or("")));
    line("From (UTC)", when(&t["t0"]));
    line("To (UTC)", when(&t["t1"]));
    // with no days kept unseen `t_split` is the bar after the range
    line("Unseen from (UTC)", if t["split"].as_u64() < t["i1"].as_u64() { when(&t["t_split"]) } else { String::new() });
    line("Deposit", num(&t["cap"], 2));
    line("Taker fee", num(&t["fee"], 6));
    line("Leverage", num(&json!(t["lev"].as_f64().unwrap_or(1.0)), 2));
    line("Funding charged", cell(if t["funding"].as_bool().unwrap_or(true) { "yes" } else { "no" }));
    if let Some(p) = t["params"].as_object() { for (k, v) in p { line(k, v.to_string()); } }
    line("Net profit", num(&t["all"]["net"], 2));
    line("Return", num(&t["ret"], 4));
    line("Worst drop", num(&t["all"]["dd"], 4));
    line("Sharpe", num(&t["all"]["sharpe"], 2));
    line("Profit factor", num(&t["all"]["pf"], 2));
    line("Trades", t["all"]["n"].to_string());
    line("Won", num(&t["all"]["win"], 4));
    line("Before costs", num(&t["money"]["gross"], 2));
    line("Fees", num(&t["money"]["fees"], 2));
    line("Funding", num(&t["money"]["fund"], 2));
    line("Net profit, searched", num(&t["search"]["net"], 2));
    line("Net profit, unseen", num(&t["unseen"]["net"], 2));
    line("Holding instead", num(&t["hold_net"], 2));
    s.push_str("\nOpened (UTC),Closed (UTC),Side,Size,Entry,Exit,Exit reason,Before costs,Fee,Funding,Profit\n");
    // every figure of a trade whole: Bring trades prices this file again, and a size cut to 4 decimals was 5% of $100 of BTC
    let full = |v: &Value| if v.is_number() { v.to_string() } else { String::new() };
    for x in t["all"]["trades"].as_array().into_iter().flatten() {
        let row = [when(&x["t_in"]), when(&x["t_out"]), if x["side"].as_f64().unwrap_or(0.0) > 0.0 { "Buy".into() } else { "Sell".into() }, full(&x["q"]), x["inp"].to_string(), x["out"].to_string(),
            cell(x["why"].as_str().unwrap_or("")), full(&x["gross"]), full(&x["fee"]), full(&x["fund"]), full(&x["net"])];
        s.push_str(&row.join(","));
        s.push('\n');
    }
    let name = format!("{stem}-{id}.csv");
    let p = h.path("exports").join(&name);
    std::fs::create_dir_all(h.path("exports"))?;
    { let _one = WRITES.lock().unwrap_or_else(|e| e.into_inner()); write_atomic(&p, s.as_bytes())?; }
    Ok(json!({ "path": p.display().to_string(), "name": name, "trades": t["all"]["n"] }))
}

// ---- what is kept under a bot's file name follows the file

/// A bot's file was renamed: its saved tests, its kept search and its true fill check follow it.
pub fn moved(h: &Host, old: &str, new: &str) -> Result<(), Fail> {
    let _one = WRITES.lock().unwrap_or_else(|e| e.into_inner());
    let (mut v, mut any) = (index(h), false);
    for t in v.iter_mut().filter(|t| t["file"] == old) {
        t["file"] = json!(new);
        any = true;
        let Some(id) = t["id"].as_str() else { continue };
        if let Some(mut full) = h.read::<Value>(&format!("tests/{id}.json")) { full["bot"]["file"] = json!(new); h.write(&format!("tests/{id}.json"), &full)?; }
    }
    if any { h.write("tests/index.json", &v)?; }
    for dir in ["optimise", "fills"] {
        let (from, to) = (format!("{dir}/{}.json", old.trim_end_matches(".py")), format!("{dir}/{}.json", new.trim_end_matches(".py")));
        let Some(mut kept) = h.read::<Value>(&from) else { continue };
        if kept["file"].is_string() { kept["file"] = json!(new); }
        // moved, then written: where A and a are one name, taking the old file away after the write would take the new one too
        std::fs::rename(h.path(&from), h.path(&to))?;
        h.write(&to, &kept)?;
    }
    Ok(())
}

/// A bot's file was deleted: its saved tests, its kept search and its true fill check go with it.
pub fn gone(h: &Host, file: &str) -> Result<(), Fail> {
    let _one = WRITES.lock().unwrap_or_else(|e| e.into_inner());
    let (keep, drop): (Vec<Value>, Vec<Value>) = index(h).into_iter().partition(|t| t["file"] != file);
    for id in drop.iter().filter_map(|t| t["id"].as_str()) { let _ = std::fs::remove_file(h.path(&format!("tests/{id}.json"))); }
    if !drop.is_empty() { h.write("tests/index.json", &keep)?; }
    for dir in ["optimise", "fills"] { let _ = std::fs::remove_file(h.path(&format!("{dir}/{}.json", file.trim_end_matches(".py")))); }
    Ok(())
}

// ---- the list of saved tests: one small file, newest first
fn index(h: &Host) -> Vec<Value> {
    let mut v = h.read::<Vec<Value>>("tests/index.json").unwrap_or_default();
    // lines written before 0.1.4 hold a Sharpe ratio that was right on 1h only; no screen reads it there
    for t in v.iter_mut() { if let Some(o) = t.as_object_mut() { o.remove("sharpe"); } }
    v
}

/// Does the figure of this line hold days kept unseen? `unseen` alone does not say it: it is empty too when the bot stopped on
/// those days run by themselves. Lines from before 0.1.8 have only that.
pub fn holds_unseen(line: &Value) -> bool { line["unseen_days"].as_f64().map(|d| d > 0.0).unwrap_or(!line["unseen"].is_null()) }

fn index_add(h: &Host, t: &Value) -> Result<(), Fail> {
    let mut v: Vec<Value> = index(h).into_iter().filter(|x| x["id"] != t["id"]).collect();
    // which of the numbers are shares, so a list can write 0.02 as 2%
    let percent: Vec<&Value> = t["numbers"].as_array().map(|n| n.iter().filter(|p| p["percent"] == true).map(|p| &p["name"]).collect()).unwrap_or_default();
    v.insert(0, json!({ "id": t["id"], "t": t["t"], "file": t["bot"]["file"], "name": t["bot"]["name"], "market": t["market"], "params": t["params"], "net": t["all"]["net"], "n": t["all"]["n"],
        "dd": t["all"]["dd"], "win": t["all"]["win"], "unseen": t["unseen"]["net"], "unseen_days": t["span"]["unseen"], "rev": t["rev"], "days": t["days"], "score": t["score"], "of": t["of"],
        "sig": t["sig"], "t0": t["t0"], "t1": t["t1"], "cap": t["cap"], "percent": percent }));
    // keep the newest 500; older result files go with their lines
    for old in v.drain(500.min(v.len())..).collect::<Vec<_>>() { if let Some(id) = old["id"].as_str() { let _ = std::fs::remove_file(h.path(&format!("tests/{id}.json"))); } }
    h.write("tests/index.json", &v)
}

fn index_drop(h: &Host, id: &str) -> Result<(), Fail> {
    let v: Vec<Value> = index(h).into_iter().filter(|t| t["id"] != id).collect();
    h.write("tests/index.json", &v)
}

fn list(h: &Host, file: Option<&str>) -> Value {
    Value::Array(index(h).into_iter().filter(|t| file.map(|f| t["file"] == f).unwrap_or(true)).collect())
}

/// Every saved test's line of the list, newest first.
pub fn lines(h: &Host) -> Vec<Value> { index(h) }

/// The trades of the newest saved test a true fill check was made on: the same bot, market and numbers.
pub(super) fn trades_of(h: &Host, check: &Value) -> Option<Value> {
    let line = index(h).into_iter().find(|t| ["file", "market", "params"].iter().all(|k| t[*k] == check[*k]))?;
    let mut t = h.read::<Value>(&format!("tests/{}.json", line["id"].as_str()?))?;
    Some(t["all"]["trades"].take())
}

/// The newest saved test of each bot file, for the list of bots.
pub fn latest(h: &Host) -> HashMap<String, Value> {
    let mut m = HashMap::new();
    for t in index(h) { if let Some(f) = t["file"].as_str() { m.entry(f.to_string()).or_insert(t.clone()); } }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account() -> Value { json!({ "cap": 10_000.0, "lev": 1.0, "fee": 0.0005, "funding": true }) }

    #[test]
    fn a_true_fill_check_of_an_older_truefill_is_not_counted_where_its_venue_was_priced_anew() {
        let now = super::super::update::VERSION;
        let check = |made_by: Option<&str>, venue: &str, kept: f64| {
            let mut v = json!({ "kept": kept, "rows": [], "covered": 0, "trades": 0, "cap": 10_000.0, "lev": 1.0, "fee": 0.0005, "funding": true });
            if let Some(m) = made_by { v["made_by"] = json!(m); }
            fill_check(Some(&v), venue, &json!([]), &account())
        };
        // Kuru before 0.1.4: shown with what it said, counted as not checked, and why
        let c = check(None, "kuru", 0.8);
        assert_eq!((c["ok"].clone(), c["value"].as_f64(), c["made"].clone()), (Value::Null, Some(0.8), json!(true)));
        assert_eq!(c["old"]["since"], "0.1.4");
        // made by this Truefill, or on a venue priced the same way all along: counted as before
        assert_eq!(check(Some(now), "kuru", 0.8)["ok"], true);
        assert_eq!(check(Some(now), "kuru", 0.2)["ok"], false);
        assert_eq!(check(None, "okx", 0.8)["ok"], true);
        assert!(check(None, "okx", 0.8)["old"].is_null());
        // but not one with a stop in it from before 0.1.5
        let stopped = json!({ "kept": 0.8, "rows": [{ "side": 1, "t_in": 1, "t_out": 2, "q": 1.0, "why": "Stop" }], "covered": 1, "trades": 1 });
        let c = fill_check(Some(&stopped), "okx", &json!([]), &account());
        assert_eq!((c["ok"].clone(), c["value"].as_f64(), c["old"]["stop"].clone()), (Value::Null, Some(0.8), json!(true)));
        // not checked at all
        assert_eq!(fill_check(None, "kuru", &json!([]), &account()), json!({ "key": "fill", "label": "Keeps half at true fill", "ok": null, "value": null }));
        // with a price limit it names the limit and what was left out, and is no pass when fewer than half of the trades were made
        let limited = |covered: u64| fill_check(Some(&json!({ "cap": 10_000.0, "lev": 1.0, "fee": 0.0005, "funding": true, "kept": 1.17, "made_by": "0.1.6", "limit_bps": 100.0, "inside": 11, "covered": covered, "skipped": 11 - covered, "far": null, "rows": [] })), "okx", &json!([]), &account());
        assert_eq!(limited(1), json!({ "key": "fill", "label": "Keeps half at true fill", "ok": null, "value": 1.17, "made": true, "made_by": "0.1.6", "few": true, "limit_bps": 100.0, "trades": 11, "left_out": 10 }));
        assert_eq!((limited(6)["ok"].as_bool(), limited(6)["few"].is_null(), limited(5)["ok"].is_null()), (Some(true), true, true));
        // without one, as before
        assert_eq!(fill_check(Some(&json!({ "cap": 10_000.0, "lev": 1.0, "fee": 0.0005, "funding": true, "kept": 0.7, "made_by": "0.1.6", "limit_bps": null, "inside": 11, "covered": 1, "skipped": 10, "far": null, "rows": [] })), "okx", &json!([]), &account()), json!({ "key": "fill", "label": "Keeps half at true fill", "ok": true, "value": 0.7, "made": true, "made_by": "0.1.6" }));
    }

    /// A check at 1x said "passed" beside a test at 10x, where the same book takes ten times as much.
    #[test]
    fn a_true_fill_check_made_on_another_account_is_shown_and_not_counted() {
        let trades = json!([{ "side": 1, "t_in": 1_000, "t_out": 2_000, "q": 5.0, "why": "Signal" }]);
        let made = |v: &Value| { let c = fill_check(Some(v), "okx", &trades, &account()); (c["ok"].as_bool(), c["account"].as_bool(), c["value"].as_f64()) };
        let with = |k: &str, x: Value| { let mut v = json!({ "kept": 0.8, "made_by": "0.1.8", "rows": [], "cap": 10_000.0, "lev": 1.0, "fee": 0.0005, "funding": true }); v[k] = x; v };
        assert_eq!(made(&with("kept", json!(0.8))), (Some(true), None, Some(0.8)));
        for (k, x) in [("lev", json!(10.0)), ("cap", json!(1_000.0)), ("fee", json!(0.0002)), ("funding", json!(false))] {
            assert_eq!(made(&with(k, x)), (None, Some(true), Some(0.8)), "another {k}");
        }
        // one from before 0.1.8 names its fee, no deposit and no leverage: the size of a trade both hold tells
        let old = |q: f64| json!({ "kept": 0.8, "made_by": "0.1.7", "fee": 0.0005, "rows": [{ "side": 1, "t_in": 1_000, "t_out": 2_000, "q": q, "why": "Signal" }], "covered": 1, "trades": 1 });
        assert_eq!(made(&old(5.0)), (Some(true), None, Some(0.8)));
        assert_eq!(made(&old(0.5)), (None, Some(true), Some(0.8)));
    }

    /// A day's candle downloaded at 14:00 counted as a finished day the next morning, with the price of 14:00 as its close.
    #[test]
    fn a_bar_saved_while_it_was_forming_is_no_history_after_its_end_either() {
        let root = std::env::temp_dir().join(format!("tf-half-bar-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let h = Host::open(crate::Config { root: root.clone(), python: "python3".into(), pythonpath: None }).unwrap();
        // SOL holds the sample the app comes with
        let (hour, t0) = (3_600_000, 1_797_379_200_000 - 40 * DAY as i64);
        let bar = |t: i64| truefill_data::Bar { t, o: 1.0, h: 1.0, l: 1.0, c: 1.0, v: 1.0 };
        let put = |tf: &str, step: i64, n: i64, at: i64| {
            h.store.merge("lighter", "ETH", tf, &(0..n).map(|i| bar(t0 + i * step)).collect::<Vec<_>>()).unwrap();
            let f = std::fs::File::options().write(true).open(root.join(format!("data/markets/lighter/ETH/{tf}.bars"))).unwrap();
            f.set_modified(std::time::UNIX_EPOCH + Duration::from_millis(at as u64)).unwrap();
        };
        let count = |tf: &str| { let (k, d) = h.market(&json!({ "market": { "venue": "lighter", "symbol": "ETH", "tf": tf } })).unwrap(); let step = step_of(&k, &d); (d.n, closed(&h, &k, &d, step)) };
        // 60 hours, the last one saved half way through
        put("1h", hour, 60, t0 + 59 * hour + hour / 2);
        assert_eq!(count("1h"), (60, 59));
        // 4h is built of them: its last bar has two whole hours and a half one
        assert_eq!(count("4h"), (15, 14));
        // saved again after the end of that hour: 60 whole hours, and 15 whole bars of four
        put("1h", hour, 60, t0 + 60 * hour + 3_000);
        assert_eq!((count("1h"), count("4h")), ((60, 60), (15, 15)));
        h.workers.stop();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn trades_whose_last_bar_reached_the_stop_and_the_take_are_counted() {
        // three bars: quiet, one that reaches 98 and 104, one that opens at 97 and reaches both
        let (o, h, l) = (vec![100.0, 100.0, 97.0], vec![101.0, 105.0, 105.0], vec![99.0, 97.0, 96.0]);
        let d = Data { n: 3, t: vec![0, 1, 2], c: o.clone(), v: vec![1.0; 3], o, h, l, ..Default::default() };
        let t = |side: i64, j: u64, why: &str, stop: f64, take: f64, out: f64| json!({ "side": side, "j": j, "why": why, "stop": stop, "take": take, "out": out, "q": 10.0 });
        let one = |x: Value| both(&[x], &d, 0.001);
        // a long out at 98 would have been out at 104: 60 more, less the fee on 60
        let b = one(t(1, 1, "Stop", 98.0, 104.0, 98.0));
        assert_eq!(b["n"], 1);
        assert!((b["more"].as_f64().unwrap() - 59.94).abs() < 1e-9, "{b}");
        // a short out at 104 would have been out at 98, and the lower price costs less in fees
        let b = one(t(-1, 1, "Stop", 104.0, 98.0, 104.0));
        assert!((b["more"].as_f64().unwrap() - 60.06).abs() < 1e-9, "{b}");
        // the bar opened beyond the stop, the take was not reached, it closed at its take, it had no take
        for x in [t(1, 2, "Stop", 98.0, 104.0, 97.0), t(1, 1, "Stop", 98.0, 106.0, 98.0), t(1, 1, "Take", 98.0, 104.0, 104.0), json!({ "side": 1, "j": 1, "why": "Stop", "stop": 98.0, "take": null, "out": 98.0, "q": 1.0 })] {
            assert_eq!(one(x.clone()), Value::Null, "{x}");
        }
    }
}
