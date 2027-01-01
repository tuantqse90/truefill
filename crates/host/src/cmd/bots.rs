//! `bots.*`: the bot files on this Mac. A bot is one Python file in the bots folder.
//!
//! Besides the files themselves this area keeps what the Code screen needs while a file is edited: the live result
//! of the file as it is now (`bots.try`), the version it is compared with (`bots.keep`, `bots.undo`), and what a
//! Python error means in plain words.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use serde_json::{json, Map, Value};
use truefill_core::Data;

use super::helpers::Code;
use super::test::Setup;
use crate::ctx::{bad, failed, flag, missing, safe_name, str_of, write_atomic, Fail, Host, Res};

/// A starter: its id (the file in `bots/`), the class it defines, its name on the card, its group, its code.
pub type Starter = (&'static str, &'static str, &'static str, &'static str, &'static str);
macro_rules! starter {
    ($id:literal, $class:literal, $title:literal, $group:literal) => { ($id, $class, $title, $group, include_str!(concat!("../../../../bots/", $id, ".py"))) };
}

/// The starter bots, in the order New bot shows them: textbook strategies, each short enough to read whole. They
/// trade on candles and funding alone, so each runs on every venue (`tests/starters.rs` runs them all). The groups
/// are the tabs of New bot; the blank file has none.
pub const TEMPLATES: &[Starter] = &[
    starter!("ma_cross", "MaCross", "Average cross", "Trend"),
    starter!("ma_cross_trend", "MaCrossTrend", "Cross with the trend", "Trend"),
    starter!("three_averages", "ThreeAverages", "Three averages", "Trend"),
    starter!("long_average", "AboveTheAverage", "Above the average", "Trend"),
    starter!("supertrend", "Supertrend", "Supertrend", "Trend"),
    starter!("parabolic_sar", "ParabolicSar", "Parabolic SAR", "Trend"),
    starter!("ichimoku_cloud", "Cloud", "Ichimoku cloud", "Trend"),
    starter!("strong_trend", "StrongTrend", "Strong trend only", "Trend"),
    starter!("hull_turn", "HullTurn", "Hull turn", "Trend"),
    starter!("alligator", "Alligator", "Alligator", "Trend"),
    starter!("rules_bot", "SupertrendConfirmed", "Rules that agree", "Trend"),
    starter!("channel_breakout", "ChannelBreakout", "Channel breakout", "Breakout"),
    starter!("band_breakout", "BandBreakout", "Band breakout", "Breakout"),
    starter!("squeeze", "Squeeze", "Squeeze", "Breakout"),
    starter!("opening_range", "OpeningRange", "Opening range", "Breakout"),
    starter!("big_bar", "BigBar", "Big bar", "Breakout"),
    starter!("inside_bar", "InsideBar", "Inside bar", "Breakout"),
    starter!("yesterday", "Yesterday", "Yesterday's range", "Breakout"),
    starter!("rsi_bounce", "RsiBounce", "RSI bounce", "Reversal"),
    starter!("band_fade", "BackToTheMiddle", "Back to the middle", "Reversal"),
    starter!("stochastic_turn", "StochasticTurn", "Stochastic turn", "Reversal"),
    starter!("dip_in_a_trend", "DipInATrend", "Dip in a trend", "Reversal"),
    starter!("back_to_vwap", "BackToVwap", "Back to VWAP", "Reversal"),
    starter!("cci_turn", "CciTurn", "CCI turn", "Reversal"),
    starter!("three_bars_down", "ThreeBarsDown", "Three bars down", "Reversal"),
    starter!("macd_cross", "MacdCross", "MACD cross", "Momentum"),
    starter!("momentum", "Momentum", "Momentum", "Momentum"),
    starter!("awesome_zero", "AwesomeZero", "Awesome zero", "Momentum"),
    starter!("volume_agrees", "VolumeAgrees", "Volume agrees", "Momentum"),
    starter!("strong_rsi", "StrongRsi", "Strong RSI", "Momentum"),
    starter!("funding_fade", "FundingFade", "Funding fade", "Funding"),
    starter!("collect_funding", "CollectFunding", "Collect funding", "Funding"),
    starter!("crowded_side", "CrowdedSide", "Crowded side", "Funding"),
    starter!("buy_and_hold", "BuyAndHold", "Buy and hold", "Other"),
    starter!("coin_flip", "CoinFlip", "Coin flip", "Other"),
    starter!("time_of_day", "TimeOfDay", "Time of day", "Other"),
    starter!("day_of_the_week", "DayOfTheWeek", "Day of the week", "Other"),
    starter!("blank", "MyBot", "Blank file", ""),
];
/// The starters copied into the bots folder the first time the app runs.
const SEEDED: [&str; 3] = ["ma_cross", "ma_cross_trend", "funding_fade"];
/// How many starters New bot tests at once: each is one Python process for a tenth of a second.
const AT_ONCE: usize = 6;

/// How long the Code screen waits for a test of the file being edited.
const LIMIT: Duration = Duration::from_secs(30);

/// What a file defines, kept until the file changes (asking Python costs a few milliseconds a file).
#[derive(Default)]
struct Seen(Mutex<HashMap<String, (u64, Value)>>);

/// The saved version of a file while it is edited: its code when the Code screen first opened it (or at the last Keep) and
/// what that code makes on the setup named by `sig`. No figures with a `sig` means it was tried there and failed. While the
/// file differs from it, its code is also in `kept/`, so closing the app does not lose it.
#[derive(Clone, Default)]
struct Keep {
    code: String,
    sig: String,
    figures: Option<Value>,
    /// This code never finished a test (it was stopped, or ran out of time): it is not tested again.
    dead: bool,
}
#[derive(Default)]
struct Kept(Mutex<HashMap<String, Keep>>);

/// The test a Code screen is waiting for, by file: the flag that stops it.
#[derive(Default)]
struct Live(Mutex<HashMap<String, Arc<AtomicBool>>>);

/// Starters already tested (by starter and setup) and the small equity pictures of saved tests (by test id).
#[derive(Default)]
struct Tried(Mutex<HashMap<String, Value>>);
#[derive(Default)]
struct Sparks(Mutex<HashMap<String, Value>>);

/// One change of `bots/.meta.json` at a time.
#[derive(Default)]
struct MetaLock(Mutex<()>);

/// What the Python library says about itself. Asked once: it does not change while the app runs.
#[derive(Default)]
struct Library(Mutex<Option<Value>>);

/// `{version, guide, names, types, markdown}` from the library (`truefill.api()` and `truefill.docs()`): the editor
/// suggests from it, the Docs screen shows it, "Copy for AI" hands over the page. Nothing of it is written here.
fn library(h: &Arc<Host>) -> Result<Value, Fail> {
    let cell = h.state::<Library>();
    let mut held = cell.0.lock().unwrap();
    if let Some(v) = held.as_ref() { return Ok(v.clone()); }
    let ans = h.workers.call(&json!({ "cmd": "api" }), Duration::from_secs(10), None, &mut |_| {})?;
    if ans["ok"] != true { return Err(failed(format!("the library could not describe itself: {}", ans["error"]["message"].as_str().unwrap_or("no reason given")))); }
    *held = Some(ans["result"].clone());
    Ok(ans["result"].clone())
}

pub fn call(h: &Arc<Host>, verb: &str, a: &Value) -> Res {
    match verb {
        "list" => list(h),
        "templates" => Ok(Value::Array(TEMPLATES.iter().map(|t| json!({ "id": t.0, "class": t.1, "title": t.2, "group": t.3, "doc": doc_of(t), "code": t.4 })).collect())),
        "starters" => starters(h, a),
        "read" => read(h, str_of(a, "file")?),
        "describe" => describe(h, str_of(a, "file")?),
        "api" => { let mut v = library(h)?; if let Some(o) = v.as_object_mut() { o.remove("markdown"); } Ok(v) }
        "docs" => Ok(json!({ "markdown": library(h)?["markdown"] })),
        "write" => write(h, a),
        "new" => new(h, a),
        "rename" => rename(h, a),
        "meta" => meta(h, a),
        "delete" => delete(h, a),
        "try" => try_now(h, a),
        "stop" => { let f = safe_name(str_of(a, "file")?, ".py")?; let on = h.state::<Live>().0.lock().unwrap().get(&f).map(|s| s.store(true, Ordering::Relaxed)).is_some(); Ok(json!({ "stopped": on })) }
        "keep" => keep(h, a),
        "undo" => undo(h, a),
        _ => super::unknown("bots", verb),
    }
}

/// What a starter does, in its own words (its docstring). The blank one says what is in the file.
fn doc_of(t: &Starter) -> String {
    if t.0 == "blank" { return "An empty bot: the class, one number to tune, and an on_bar that does nothing yet.".to_string(); }
    t.4.split("\"\"\"").nth(1).unwrap_or("").trim().to_string()
}

pub fn seed(h: &Arc<Host>) {
    let dir = h.path("bots");
    if h.path("bots/.seeded").exists() { return; }
    for t in TEMPLATES.iter().filter(|t| SEEDED.contains(&t.0)) {
        let p = dir.join(format!("{}.py", t.0));
        if !p.exists() { let _ = std::fs::write(p, t.4); }
    }
    let _ = std::fs::write(h.path("bots/.seeded"), b"1");
}

/// The file of a bot, from the bare name the screen sends. Never a path of the person's choosing.
pub fn path(h: &Host, file: &str) -> Result<PathBuf, Fail> { Ok(h.path("bots").join(safe_name(file, ".py")?)) }

fn stamp(p: &PathBuf) -> u128 {
    std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis()).unwrap_or(0)
}

/// When a bot's code last changed, its helper files counted: a mistake found in a file it imports is gone once that
/// file is mended. A bot that imports none has its own file's time.
fn stamp_all(p: &PathBuf) -> u64 {
    let dir = p.parent().map(PathBuf::from).unwrap_or_default();
    Code::read(p).beside.iter().fold(stamp(p) as u64, |t, b| t.wrapping_add(stamp(&dir.join(&b.0)) as u64))
}

/// What a file defines: `{bots: [{name, params, market, timeframe, rules, line, doc}], indicators: […], makers:
/// [{name, params, market, refresh_ms, look_on_fill, look_on_touch, line, doc}]}`, or `{error: {type, message, line,
/// …}}` when Python can not even load it.
pub fn describe(h: &Arc<Host>, file: &str) -> Res {
    let p = path(h, file)?;
    if !p.exists() { return Err(missing(format!("there is no bot file {file}"))); }
    let (key, st) = (p.display().to_string(), stamp_all(&p));
    if let Some((s, v)) = h.state::<Seen>().0.lock().unwrap().get(&key) { if *s == st { return Ok(v.clone()); } }
    let v = describe_at(h, &key);
    h.state::<Seen>().0.lock().unwrap().insert(key, (st, v.clone()));
    Ok(v)
}

/// The same for a file anywhere, asked each time.
pub fn describe_at(h: &Arc<Host>, path: &str) -> Value {
    let (p, file) = (PathBuf::from(path), path);
    let ans = h.workers.call(&json!({ "cmd": "describe", "file": path }), Duration::from_secs(10), None, &mut |_| {});
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or(file).to_string();
    match ans {
        Ok(a) if a["ok"] == true => a["result"].clone(),
        Ok(a) => json!({ "bots": [], "indicators": [], "error": explain(&a["error"], &name, false), "printed": a["printed"] }),
        Err(e) => json!({ "bots": [], "indicators": [], "error": explain(&json!({ "type": if e.code == "timeout" { "Timeout" } else { "Error" }, "message": e.message, "line": null }), &name, false) }),
    }
}

pub fn files(h: &Host) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(h.path("bots")).map(|d| d.filter_map(|e| e.ok()).filter_map(|e| e.file_name().into_string().ok()).filter(|n| n.ends_with(".py") && !n.starts_with('.') && !n.starts_with('_')).collect()).unwrap_or_default();
    v.sort();
    v
}

// ---- what the app remembers about a bot besides its code (`bots/.meta.json`): its market, and the trouble its last
// ---- live test ran into
fn meta_all(h: &Host) -> Map<String, Value> { h.read::<Map<String, Value>>("bots/.meta.json").unwrap_or_default() }

fn meta_change(h: &Host, f: impl FnOnce(&mut Map<String, Value>) -> bool) -> Result<(), Fail> {
    let lock = h.state::<MetaLock>();
    let _one = lock.0.lock().unwrap();
    let mut all = meta_all(h);
    if f(&mut all) { h.write("bots/.meta.json", &all)?; }
    Ok(())
}

fn market_in(all: &Map<String, Value>, h: &Arc<Host>, file: &str) -> Value {
    if let Some(m) = all.get(file).map(|m| m["market"].clone()).filter(|m| m.is_object()) { return m; }
    let chart = super::app::settings(h)["market"].clone();
    // what the code says (`market = "SOL"`, `timeframe = "1h"`), when this Mac holds that market on the chart's venue
    let Ok(d) = describe(h, file) else { return chart };
    let (sym, tf) = (d["bots"][0]["market"].as_str().filter(|s| !s.is_empty()), d["bots"][0]["timeframe"].as_str().filter(|t| truefill_data::step_ms(t).is_some()));
    if sym.is_none() && tf.is_none() { return chart; }
    let held = h.store.held();
    let has = |s: &str, t: &str| held.iter().any(|x| Some(x.venue.as_str()) == chart["venue"].as_str() && x.symbol == s && x.tf == t);
    let (cs, ct) = (chart["symbol"].as_str().unwrap_or_default(), chart["tf"].as_str().unwrap_or_default());
    for (s, t) in [(sym.unwrap_or(cs), tf.unwrap_or(ct)), (cs, tf.unwrap_or(ct))] {
        if has(s, t) { return json!({ "venue": chart["venue"], "symbol": s, "tf": t }); }
    }
    chart
}

/// The market a bot is tested on: the one chosen for it; else the one its code names, when it is on this Mac; else
/// the chart's.
pub fn market_of(h: &Arc<Host>, file: &str) -> Value { market_in(&meta_all(h), h, file) }

/// What is wrong with a file, if anything is known: Python can not load it, or its last live test stopped on an
/// error and the file has not changed since.
fn error_of(about: &Value, all: &Map<String, Value>, file: &str, st: u64) -> Value {
    if !about["error"].is_null() { return about["error"].clone(); }
    match all.get(file).map(|m| &m["trouble"]) { Some(t) if t["stamp"].as_u64() == Some(st) => t["error"].clone(), _ => Value::Null }
}

/// How many numbers the file's first bot has for Optimise to search: none = the step is skipped.
fn numbers(about: &Value) -> usize { about["bots"][0]["params"].as_array().map_or(0, Vec::len) }

fn done_of(h: &Host, file: &str, about: &Value, error: &Value, tested: bool) -> Value {
    let stem = file.trim_end_matches(".py");
    let some = |k: &str| about[k].as_array().map(|b| !b.is_empty()).unwrap_or(false);
    json!({ "code": (some("bots") || some("makers")) && error.is_null(), "report": tested,
        "optimise": h.path(&format!("optimise/{stem}.json")).exists(), "fill": h.path(&format!("fills/{stem}.json")).exists() })
}

/// Every file of the bots folder: `{file, modified, name, bots, error, market, done, numbers, last, spark, helper, used_by}`.
/// `last` is the newest saved test (its line of the index), `spark` that test's equity in about 110 points. `helper` is
/// true for a file that loads and has no bot in it: it is no bot of the person's, and no count of them holds it.
/// `used_by` names the files that import it.
fn list(h: &Arc<Host>) -> Res {
    let tests = super::test::latest(h);
    let all = meta_all(h);
    let files = files(h);
    let code: Vec<(&String, Code)> = files.iter().map(|f| (f, Code::read(&h.path("bots").join(f)))).collect();
    Ok(Value::Array(files.iter().map(|f| {
        let d = describe(h, f).unwrap_or(Value::Null);
        let st = stamp(&h.path("bots").join(f));
        let last = tests.get(f.as_str());
        let error = error_of(&d, &all, f, stamp_all(&h.path("bots").join(f)));
        // a file of maker bots only goes by its first one's name
        let name = if d["bots"][0]["name"].is_null() { d["makers"][0]["name"].clone() } else { d["bots"][0]["name"].clone() };
        let none = |k: &str| d[k].as_array().is_none_or(|b| b.is_empty());
        let helper = error.is_null() && none("bots") && none("makers");
        let used_by: Vec<&String> = if helper { code.iter().filter(|(_, c)| c.beside.iter().any(|b| b.0 == *f)).map(|(n, _)| *n).collect() } else { vec![] };
        json!({ "file": f, "modified": st as u64, "name": name, "helper": helper, "used_by": used_by, "bots": d["bots"], "makers": d["makers"], "error": error, "market": market_in(&all, h, f),
            "done": done_of(h, f, &d, &error, last.is_some()), "numbers": numbers(&d), "last": last, "spark": last.and_then(|t| t["id"].as_str()).map(|id| spark(h, id)) })
    }).collect()))
}

/// Every `k`th value so about `n` are left, the last one always among them. For pictures only.
fn thin(v: &Value, n: usize) -> Value {
    let Some(a) = v.as_array() else { return Value::Null };
    if a.is_empty() { return Value::Null; }
    let k = (a.len() / n.max(1)).max(1);
    let cents = |x: &Value| x.as_f64().map(|f| json!((f * 100.0).round() / 100.0)).unwrap_or(Value::Null);
    let mut out: Vec<Value> = a.iter().step_by(k).map(cents).collect();
    if (a.len() - 1) % k != 0 { out.push(cents(&a[a.len() - 1])); }
    Value::Array(out)
}

fn spark(h: &Host, id: &str) -> Value {
    if !id.chars().all(|c| c.is_ascii_alphanumeric()) { return Value::Null; }
    let cache = h.state::<Sparks>();
    if let Some(v) = cache.0.lock().unwrap().get(id) { return v.clone(); }
    let v = h.read::<Value>(&format!("tests/{id}.json")).map(|t| thin(&t["all"]["eq"], 110)).unwrap_or(Value::Null);
    let mut m = cache.0.lock().unwrap();
    if m.len() > 400 { m.clear(); }
    m.insert(id.to_string(), v.clone());
    v
}

/// The lines added and removed between the saved version and the code now; null when they are the same.
fn changed(old: &str, new: &str) -> Value {
    if old == new { return Value::Null; }
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let pre = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let post = a[pre..].iter().rev().zip(b[pre..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[pre..a.len() - post], &b[pre..b.len() - post]);
    // the longest run of lines both keep, in order; a change too large to line up counts every line
    let same = if a.len() * b.len() > 4_000_000 { 0 } else {
        let mut row = vec![0usize; b.len() + 1];
        for x in a {
            let mut diag = 0;
            for (j, y) in b.iter().enumerate() { let up = row[j + 1]; row[j + 1] = if x == y { diag + 1 } else { up.max(row[j]) }; diag = up; }
        }
        row[b.len()]
    };
    if a.len() == same && b.len() == same { return Value::Null; }
    json!({ "added": b.len() - same, "removed": a.len() - same })
}

fn kept_code(h: &Host, file: &str) -> Option<String> {
    let kept = h.state::<Kept>();
    let mut m = kept.0.lock().unwrap();
    if let Some(k) = m.get(file) { return Some(k.code.clone()); }
    // the app was closed while the file differed from its saved version
    let code = std::fs::read_to_string(h.path("kept").join(file)).ok()?;
    m.insert(file.to_string(), Keep { code: code.clone(), ..Keep::default() });
    Some(code)
}

/// The saved version is on disk only while the file differs from it.
fn hold(h: &Host, file: &str, now: &str) -> Result<Value, Fail> {
    let (Some(old), at) = (kept_code(h, file), h.path("kept").join(file)) else { return Ok(Value::Null) };
    let ch = changed(&old, now);
    if ch.is_null() { let _ = std::fs::remove_file(&at); } else if !at.exists() { write_atomic(&at, old.as_bytes())?; }
    Ok(ch)
}

/// Nothing is kept for this name any more.
fn unkeep(h: &Host, file: &str) {
    h.state::<Kept>().0.lock().unwrap().remove(file);
    let _ = std::fs::remove_file(h.path("kept").join(file));
}

/// The text of a person's file, or why there is none: a file that is there and is no UTF-8 (saved by an old editor on
/// Windows) is not called missing. `kind` is "bot" or "indicator".
pub(super) fn text_of(p: &std::path::Path, kind: &str) -> Result<String, Fail> {
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("The file");
    std::fs::read_to_string(p).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => missing(format!("there is no {kind} file {name}")),
        std::io::ErrorKind::InvalidData => bad(format!("{name} is there but could not be read as text. Save it as UTF-8.")),
        _ => failed(format!("{name} is there but could not be read: {e}")),
    })
}

/// `{file, code, about, changed}`: `changed` counts the lines that differ from the saved version, if there is one.
fn read(h: &Arc<Host>, file: &str) -> Res {
    let p = path(h, file)?;
    let code = text_of(&p, "bot")?;
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or(file).to_string();
    let ch = kept_code(h, &name).map(|k| changed(&k, &code)).unwrap_or(Value::Null);
    Ok(json!({ "file": name, "code": code, "about": describe(h, file)?, "changed": ch }))
}

fn write(h: &Arc<Host>, a: &Value) -> Res {
    let file = str_of(a, "file")?;
    let code = str_of(a, "code")?;
    if code.len() > 1_000_000 { return Err(bad("a bot file is at most 1 MB")); }
    let p = path(h, file)?;
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or(file).to_string();
    // the saved version is safe before the file changes
    let ch = hold(h, &name, code)?;
    write_atomic(&p, code.as_bytes())?;
    Ok(json!({ "file": name, "about": describe(h, file)?, "changed": ch }))
}

/// The file as it is now becomes the saved version the Code screen compares with. `open`: the screen only opened, so a saved
/// version the file differs from stays, and `changed` counts the lines. A change nobody kept is in the file since the
/// screen closed, and the code before it must not be gone with that.
fn keep(h: &Arc<Host>, a: &Value) -> Res {
    let file = safe_name(str_of(a, "file")?, ".py")?;
    let code = text_of(&path(h, &file)?, "bot")?;
    if flag(a, "open") {
        let ch = hold(h, &file, &code)?;
        if !ch.is_null() { return Ok(json!({ "file": file, "changed": ch })); }
    }
    unkeep(h, &file);
    h.state::<Kept>().0.lock().unwrap().insert(file.clone(), Keep { code, ..Keep::default() });
    Ok(json!({ "file": file, "changed": null }))
}

/// Put the saved version back into the file. Answers like `bots.read`.
fn undo(h: &Arc<Host>, a: &Value) -> Res {
    let file = safe_name(str_of(a, "file")?, ".py")?;
    let code = kept_code(h, &file).ok_or_else(|| missing("there is no saved version to go back to"))?;
    write_atomic(&path(h, &file)?, code.as_bytes())?;
    hold(h, &file, &code)?;
    read(h, &file)
}

/// A new bot from a starter (`template`) or from code the screen made (`code`). The name is made free by adding a number.
fn new(h: &Arc<Host>, a: &Value) -> Res {
    let want = a["name"].as_str().unwrap_or("my_bot");
    let code = match a["code"].as_str() {
        Some(c) => c.to_string(),
        None => { let id = a["template"].as_str().unwrap_or("blank"); TEMPLATES.iter().find(|t| t.0 == id).ok_or_else(|| bad("there is no such starter"))?.4.to_string() }
    };
    if code.len() > 1_000_000 { return Err(bad("a bot file is at most 1 MB")); }
    let stem = safe_name(want, ".py")?.trim_end_matches(".py").to_string();
    if stem.starts_with('_') { return Err(bad("a name starts with a letter or a digit")); }
    let mut name = format!("{stem}.py");
    let mut k = 2;
    while h.path("bots").join(&name).exists() { name = format!("{stem}_{k}.py"); k += 1; }
    unkeep(h, &name); // of a file of this name that was taken away outside the app
    write_atomic(&h.path("bots").join(&name), code.as_bytes())?;
    Ok(json!({ "file": name, "about": describe(h, &name)? }))
}

/// What the app remembers about a bot besides its code: the market it is tested on, and which steps have a result.
/// `{file}` reads; `{file, market: {venue, symbol, tf}}` changes the market. A bot with no market of its own uses
/// the chart's.
fn meta(h: &Arc<Host>, a: &Value) -> Res {
    let file = safe_name(str_of(a, "file")?, ".py")?;
    if a["market"].is_object() {
        let key = json!(h.key(a)?);
        meta_change(h, |all| { all.entry(file.clone()).or_insert_with(|| json!({}))["market"] = key; true })?;
    }
    let all = meta_all(h);
    let p = path(h, &file)?;
    let about = if p.exists() { describe(h, &file)? } else { Value::Null };
    let error = error_of(&about, &all, &file, stamp_all(&p));
    let last = super::test::latest(h).remove(&file);
    // a file of maker bots only: Market making runs it, none of the steps on candles
    let maker = about["bots"].as_array().is_some_and(|b| b.is_empty()) && about["makers"].as_array().is_some_and(|m| !m.is_empty());
    let name = if maker { about["makers"][0]["name"].clone() } else { about["bots"][0]["name"].clone() };
    Ok(json!({ "file": file, "market": market_in(&all, h, &file), "name": name, "maker": maker, "error": error, "last": last, "done": done_of(h, &file, &about, &error, last.is_some()), "numbers": numbers(&about) }))
}

/// The file under another name. Its market goes with it; a name already taken is refused.
fn rename(h: &Arc<Host>, a: &Value) -> Res {
    let (old, new) = (safe_name(str_of(a, "file")?, ".py")?, safe_name(str_of(a, "to")?, ".py")?);
    if new.starts_with('_') { return Err(bad("a name starts with a letter or a digit")); }
    let (from, to) = (path(h, &old)?, path(h, &new)?);
    if !from.exists() { return Err(missing("there is no such bot file")); }
    // on a disk that does not tell A from a, another spelling of the same name is the same file: a rename, not a clash. The
    // folder's own list says whether a second file of that spelling is there
    let respelled = new.eq_ignore_ascii_case(&old) && !files(h).contains(&new);
    if to.exists() && !respelled { return Err(bad(format!("there is already a bot called {new}"))); }
    std::fs::rename(&from, &to)?;
    meta_change(h, |all| match all.remove(&old) { Some(mut m) => { if let Some(o) = m.as_object_mut() { o.remove("trouble"); } all.insert(new.clone(), m); true } None => false })?;
    let kept = h.state::<Kept>();
    let mut k = kept.0.lock().unwrap();
    k.remove(&new);
    if let Some(v) = k.remove(&old) { k.insert(new.clone(), v); }
    drop(k);
    if !respelled { let _ = std::fs::remove_file(h.path("kept").join(&new)); }
    let _ = std::fs::rename(h.path("kept").join(&old), h.path("kept").join(&new));
    super::test::moved(h, &old, &new)?;
    Ok(json!({ "file": new }))
}

fn delete(h: &Arc<Host>, a: &Value) -> Res {
    let file = safe_name(str_of(a, "file")?, ".py")?;
    let p = path(h, &file)?;
    if p.exists() { std::fs::remove_file(p)?; }
    meta_change(h, |all| all.remove(&file).is_some())?;
    unkeep(h, &file);
    super::test::gone(h, &file)?;
    list(h)
}

// ---- the live result of the Code screen

/// What decides a test's figures besides the code: the market, the range, the money.
fn sig(s: &Setup, d: &Data) -> String { format!("{}|{}|{}|{}|{}|{}|{}|{}", s.key.id(), s.i0, s.i1, s.cap, s.fee, s.lev, s.funding, d.t.last().copied().unwrap_or(0)) }

fn figures(r: &Value) -> Option<Value> {
    if !r["error"].is_null() { return None; }
    Some(json!({ "net": r["all"]["net"], "n": r["all"]["n"], "eq": thin(&r["all"]["eq"], 600) }))
}

/// Test `code` on the setup `like` without it being one of the person's files: it is written beside them under a name
/// the list never shows, tested, and removed. Its first bot, with the numbers its code says.
fn test_code(h: &Arc<Host>, code: &str, like: &(Setup, Arc<Data>), limit: Duration, stop: Option<&AtomicBool>) -> Res {
    let name = format!("_try_{}.py", h.id());
    let p = h.path("bots").join(&name);
    write_atomic(&p, code.as_bytes())?;
    let s = Setup { path: p.display().to_string(), file: name, class: None, params: json!({}), save: false, ..like.0.clone() };
    let out = super::test::run(h, &(s, like.1.clone()), limit, stop, &mut |_| {});
    let _ = std::fs::remove_file(&p);
    out
}

/// `bots.try {file}`: test the file as it is now on the bot's market and say how it stands against the saved
/// version. One test of a file at a time: a newer call stops the older one, and so does `bots.stop {file}`.
///
/// The last days a test keeps unseen are not in it (`kept` = how many), so no number is tuned on them: the Report shows them.
///
/// It ran: `{file, market, bars, days, kept, net, n, dd, sharpe, win, pf, eq, trades, log, printed, saved, against, changed}`
/// (`eq` in at most about 600 points, `trades` the last 60 newest first, `saved` = `{net, n, eq}` of the saved
/// version or null, `against` = net less the saved net). The bot stopped on a mistake: `{file, market, error,
/// printed, saved, changed}` with `error` = Python's `{type, message, file, line, function, text, trace}` plus
/// `{title, short, means, hint, here}` in plain words (`here`: the line is in this file).
fn try_now(h: &Arc<Host>, a: &Value) -> Res {
    // a file of maker bots only is not tested on candles: Market making runs it on an order book
    if let Some(f) = a["file"].as_str() {
        let d = describe(h, f).unwrap_or(Value::Null);
        if d["bots"].as_array().is_some_and(|b| b.is_empty()) && d["makers"].as_array().is_some_and(|m| !m.is_empty()) {
            return Err(Fail::new("maker", "A maker bot quotes on an order book: Market making tests it.").with(json!({ "name": d["makers"][0]["name"] })));
        }
    }
    let s = Setup::read(h, a)?;
    let file = s.0.file.clone();
    let stop = Arc::new(AtomicBool::new(false));
    if let Some(old) = h.state::<Live>().0.lock().unwrap().insert(file.clone(), stop.clone()) { old.store(true, Ordering::Relaxed); }
    let out = try_run(h, &s, &stop);
    let live = h.state::<Live>();
    let mut m = live.0.lock().unwrap();
    if m.get(&file).map(|f| Arc::ptr_eq(f, &stop)).unwrap_or(false) { m.remove(&file); }
    out
}

fn try_run(h: &Arc<Host>, s: &(Setup, Arc<Data>), stop: &AtomicBool) -> Res {
    let (seen, kept) = s.0.seen(&s.1);
    let s = &(seen, s.1.clone());
    let (set, d) = s;
    let p = PathBuf::from(&set.path);
    let (code, st) = (std::fs::read_to_string(&p).unwrap_or_default(), stamp_all(&p));
    // the helper files it imports are part of the setup: the saved version is tested again once one of them changed
    let sg = format!("{}|{}", sig(set, d), st.wrapping_sub(stamp(&p) as u64));
    let mut k = h.state::<Kept>().0.lock().unwrap().get(&set.file).cloned().unwrap_or_else(|| Keep { code: code.clone(), ..Keep::default() });
    // a Keep or an Undo that came while a test ran wins: its code is the saved one now
    let store = |k: &Keep| { let kept = h.state::<Kept>(); let mut m = kept.0.lock().unwrap(); if m.get(&set.file).map(|now| now.code == k.code).unwrap_or(true) { m.insert(set.file.clone(), k.clone()); } };
    let r = match super::test::run(h, s, LIMIT, Some(stop), &mut |_| {}) {
        Ok(r) => r,
        // the saved version itself was stopped before it finished: there is nothing to compare with, and it is not tried again
        Err(e) => { if e.code == "cancelled" && k.code == code { k.dead = true; store(&k); } return Err(e); }
    };
    let loads = describe(h, &set.file).map(|d| d["error"].is_null()).unwrap_or(true);
    let error = if r["error"].is_null() { Value::Null } else { explain(&r["error"], &set.file, loads) };

    // the list of bots says what is wrong with a file without testing it again
    let note = if error.is_null() { Value::Null } else { json!({ "stamp": st, "error": { "type": error["type"], "message": error["message"], "line": error["line"], "here": error["here"], "short": error["short"], "title": error["title"] } }) };
    meta_change(h, |all| {
        let had = all.get(&set.file).map(|m| m["trouble"].clone()).unwrap_or(Value::Null);
        if had == note { return false; }
        let e = all.entry(set.file.clone()).or_insert_with(|| json!({}));
        if note.is_null() { if let Some(o) = e.as_object_mut() { o.remove("trouble"); } } else { e["trouble"] = note.clone(); }
        if all.get(&set.file).and_then(|m| m.as_object()).map(|o| o.is_empty()).unwrap_or(false) { all.remove(&set.file); }
        true
    })?;

    // the saved version on this setup: this very run when the code has not changed, else one more test of that code
    let mine = figures(&r);
    if k.code == code && r["error"]["type"] == "Timeout" { k.dead = true; }
    if k.sig != sg && !k.dead {
        k.figures = if k.code == code { mine.clone() } else {
            match test_code(h, &k.code, s, LIMIT, Some(stop)) {
                Ok(v) => { if v["error"]["type"] == "Timeout" { k.dead = true; } figures(&v) }
                Err(e) if e.code == "cancelled" => { k.dead = true; store(&k); return Err(e); }
                Err(_) => None,
            }
        };
        k.sig = sg;
    }
    if k.dead { k.figures = None; }
    store(&k);
    let saved = k.figures.clone().unwrap_or(Value::Null);
    let ch = changed(&k.code, &code);

    if !error.is_null() {
        return Ok(json!({ "file": set.file, "market": set.key, "error": error, "printed": r["printed"], "saved": saved, "changed": ch }));
    }
    let all = &r["all"];
    let trades: Vec<Value> = all["trades"].as_array().map(|t| t.iter().rev().take(60).cloned().collect()).unwrap_or_default();
    let log: Vec<Value> = r["log"].as_array().map(|l| l[l.len().saturating_sub(300)..].to_vec()).unwrap_or_default();
    let against = match (all["net"].as_f64(), saved["net"].as_f64()) { (Some(x), Some(y)) => json!(x - y), _ => Value::Null };
    Ok(json!({ "file": set.file, "market": set.key, "bars": set.i1 - set.i0, "days": r["days"], "kept": kept, "net": all["net"], "n": all["n"], "dd": all["dd"], "sharpe": all["sharpe"], "win": all["win"], "pf": all["pf"],
        "eq": mine.map(|m| m["eq"].clone()), "trades": trades, "log": log, "printed": r["printed"], "saved": saved, "against": against, "changed": ch, "note": all["note"] }))
}

/// `bots.starters {market}`: every starter tested on a market, for New bot, without the last days a test keeps unseen
/// (`kept` = how many): the one with the best figure is not picked on them. `{market, bars, days, kept, list: [{id, class,
/// title, group, doc, net, n, spark, error}]}`; the blank starter has no figures. Tested once per market and kept;
/// the ones not tested yet run a few at a time.
fn starters(h: &Arc<Host>, a: &Value) -> Res {
    let (key, d) = h.market(a)?;
    // every starter on the same bars, whatever arrives while they run: their figures stand side by side
    let (like, kept) = match Setup::on(h, &json!({}), String::new(), String::new(), key.clone(), &d) { Ok(s) => { let (s, k) = s.seen(&d); (Ok((s, d.clone())), k) } Err(e) => (Err(e), 0.0) };
    let mark = match &like { Ok((s, _)) => format!("{}|{}|{}|{}|{}", sig(s, &d), d.n, d.t[0], s.split, s.i1), Err(_) => format!("{}|{}", key.id(), d.n) };
    let id_of = |t: &Starter| format!("{}|{mark}", t.0);
    let tried = h.state::<Tried>();
    let todo: Vec<&Starter> = { let m = tried.0.lock().unwrap(); TEMPLATES.iter().filter(|t| t.0 != "blank" && !m.contains_key(&id_of(t))).collect() };
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|sc| {
        for _ in 0..AT_ONCE.min(todo.len()) {
            sc.spawn(|| loop {
                let Some(t) = todo.get(next.fetch_add(1, Ordering::Relaxed)) else { break };
                let r = match like.as_ref().map_err(|e| e.clone()).and_then(|like| test_code(h, t.4, like, Duration::from_secs(15), None)) {
                    Ok(v) if v["error"].is_null() => json!({ "net": v["all"]["net"], "n": v["all"]["n"], "spark": thin(&v["all"]["eq"], 110), "bars": v["i1"].as_u64().unwrap_or(0) - v["i0"].as_u64().unwrap_or(0), "days": v["days"] }),
                    Ok(v) => json!({ "error": explain(&v["error"], "", true)["short"] }),
                    Err(e) => json!({ "error": e.message }),
                };
                tried.0.lock().unwrap().insert(id_of(t), r);
            });
        }
    });
    let (mut bars, mut days, mut out) = (Value::Null, Value::Null, Vec::new());
    let m = tried.0.lock().unwrap();
    for t in TEMPLATES.iter() {
        let mut row = json!({ "id": t.0, "class": t.1, "title": t.2, "group": t.3, "doc": doc_of(t), "net": null, "n": null, "spark": null, "error": null });
        if let Some(r) = m.get(&id_of(t)) {
            for k in ["net", "n", "spark", "error"] { if !r[k].is_null() { row[k] = r[k].clone(); } }
            if bars.is_null() && !r["bars"].is_null() { bars = r["bars"].clone(); days = r["days"].clone(); }
        }
        out.push(row);
    }
    // whether holding this market costs funding at all (a spot market, Kuru's, never does)
    let funding = d.x.get("f").is_some_and(|f| f.iter().any(|v| v.is_finite() && *v != 0.0));
    Ok(json!({ "market": key, "bars": bars, "days": days, "kept": kept, "funding": funding, "list": out }))
}

// ---- a Python error in plain words

/// The `n`th thing Python put between quotes in a message.
fn quoted(s: &str, n: usize) -> &str { s.split('\'').nth(1 + 2 * n).unwrap_or("") }

/// Other testers a bot may have been written for, by the module it imports.
const TESTERS: [(&str, &str); 9] = [("backtesting", "backtesting.py"), ("freqtrade", "Freqtrade"), ("vectorbt", "vectorbt"), ("vectorbtpro", "vectorbt"), ("backtrader", "Backtrader"),
    ("nautilus_trader", "NautilusTrader"), ("hftbacktest", "hftbacktest"), ("AlgorithmImports", "QuantConnect"), ("MetaTrader5", "MetaTrader 5")];

/// A module that is not there: `(short, means)`. The app runs bots in the Python it carries, so a package the person
/// did install is not found either, and "not on this computer" would be untrue.
fn no_module(module: &str) -> (String, String) {
    let top = module.split('.').next().unwrap_or(module);
    if let Some((_, name)) = TESTERS.iter().find(|(m, _)| *m == top) {
        return (format!("This bot is written for {name}"), "Truefill runs its own kind of bot: a class with `on_bar`. To have an assistant rewrite this one, press Copy for AI in Docs and give it that page with your file.".to_string());
    }
    (format!("There is no module {top}"), format!("Bots run in Truefill's own Python. It has the standard library without its windows (tkinter), and truefill, so a package you installed yourself is not found. If {top} is a file of yours, put {top}.py beside the bot."))
}

/// Python's error with what it means: `title` (when it stopped), `short` (one line), `means` (what to know; code
/// between backticks),
/// `hint` (a "did you mean", only when Python's own message carries one), `here` (the line is in this file).
pub fn explain(e: &Value, file: &str, loads: bool) -> Value {
    let ty = e["type"].as_str().unwrap_or("Error");
    let msg = e["message"].as_str().unwrap_or("").trim();
    let (first, mut hint) = match msg.lines().next().unwrap_or("").split_once("Did you mean") {
        Some((a, b)) => (a.trim().trim_end_matches('.').to_string(), { let w = quoted(b, 0); if w.is_empty() { None } else { Some(format!("Did you mean {w}?")) } }),
        None => (msg.lines().next().unwrap_or("").to_string(), None),
    };
    let q = |n: usize| quoted(&first, n);
    let bare = |s: &str| s.rsplit('.').next().unwrap_or(s).to_string();
    let (short, means): (String, String) = match ty {
        "AttributeError" if first.contains("has no attribute") => {
            let (who, what) = (bare(q(0)), q(1).to_string());
            let means = if who == "Bar" && what.contains("fund") { "A bar holds prices and volume. Funding lives on the bot, as `self.funding.last`.".to_string() }
                else if who == "Bar" { "A bar holds time, open, high, low, close, volume and index, and nothing else.".to_string() }
                else { format!("The code asks {who} for {what}, and it has nothing by that name. Check the spelling.") };
            (format!("{who} has no attribute {what}"), means)
        }
        "NameError" | "UnboundLocalError" if !q(0).is_empty() => (format!("{} is not defined", q(0)), format!("The code uses {} before anything was given that name. Check the spelling, or import it from truefill.", q(0))),
        "ModuleNotFoundError" => no_module(q(0)),
        "ImportError" if first.starts_with("cannot import name") => (format!("{} has no {}", bare(q(1)), q(0)), format!("Nothing called {} can be imported from {}. Check the spelling.", q(0), bare(q(1)))),
        "IndentationError" | "TabError" => (first.clone(), "The spaces at the start of this line do not line up with the lines around it.".to_string()),
        "SyntaxError" => (first.clone(), "Python can not read this line as it is written. Look for a missing bracket, quote or colon, here or on the line above.".to_string()),
        "ZeroDivisionError" => ("Division by zero".to_string(), "A number is divided by zero on this line. Check the divisor before dividing.".to_string()),
        "IndexError" => (first.clone(), "The code asks a list or a series for an item it does not hold.".to_string()),
        "KeyError" => (format!("There is no key {first}"), "The code asks a dictionary for a key it does not hold.".to_string()),
        "TypeError" => (first.clone(), "A value of the wrong kind is used here, or a call is given the wrong things.".to_string()),
        "ValueError" => (first.clone(), "A value of the right kind is used here, but not one that is accepted.".to_string()),
        "RecursionError" => ("A function calls itself without end".to_string(), "Something on this line ends up calling itself again and again.".to_string()),
        // a class that extends Bot and has neither method (`_idle` in python/truefill/_run.py): the rest of the message says what it has instead
        "LookupError" if first.contains(" has no on_bar and no signal") => {
            let (who, rest) = first.split_once(" has no on_bar and no signal, so it would never trade.").unwrap_or((first.as_str(), ""));
            let rest = rest.trim();
            if let Some((_, want)) = rest.split_once("did you mean ") { hint = Some(format!("Did you mean {want}")); }
            else if rest.ends_with("here it is called on_bar.") { hint = Some(rest.to_string()); }
            let also = if rest.starts_with("This file also has") { format!(" {rest}") } else { String::new() };
            if rest.ends_with("did you mean signal?") { (format!("{who} has no signal"), "Write `signal(self)`: it returns 1 to be long, -1 to be short, 0 for neither.".to_string()) }
            else { (format!("{who} has no on_bar"), format!("Write `on_bar(self, bar)`: it is called once for every bar.{also}")) }
        }
        "LookupError" if first.starts_with("this file has no Maker") => ("This file has no maker bot".to_string(), "A maker bot is a class that extends Maker, for example class MyMaker(Maker).".to_string()),
        "LookupError" if first.starts_with("this file has no class called ") => (format!("T{}", &first[1..]), "It was renamed or taken out of the file.".to_string()),
        "LookupError" if first.starts_with("this file has no Bot") => ("This file has no bot".to_string(), "A bot is a class that extends Bot, for example class MyBot(Bot).".to_string()),
        "Timeout" => (if loads { "The bot ran out of time" } else { "The file took too long to load" }.to_string(), msg.to_string()),
        "Python" => ("Python did not start".to_string(), msg.to_string()),
        "Error" => ("The bot's process stopped".to_string(), msg.to_string()),
        _ => (if first.is_empty() { ty.to_string() } else { first.clone() }, String::new()),
    };
    // a helper file with the name of a module Python needs itself: Python's was read, not the person's
    let (short, means) = match e["beside"].as_str() {
        Some(f) => {
            let name = f.trim_end_matches(".py");
            (format!("Python reads its own {name}, not your {f}"), format!("Python has a module called {name} and always uses that one. Rename your file, for example `my_{f}`, and the import with it."))
        }
        None => (short, means),
    };
    let here = !e["line"].is_null() && e["file"].as_str().map(|f| f.rsplit('/').next().unwrap_or(f) == file || file.is_empty()).unwrap_or(true);
    let title = match (ty, loads, e["function"].as_str()) {
        ("Timeout", _, _) => "Ran out of time".to_string(),
        ("Python" | "Error", _, _) => "Did not run".to_string(),
        (_, false, _) => "The file does not load".to_string(),
        (_, true, Some(f)) if !f.starts_with('<') => format!("Stopped in {f}"),
        _ => "Stopped while it ran".to_string(),
    };
    let mut out = if e.is_object() { e.clone() } else { json!({ "type": ty, "message": msg }) };
    out["title"] = json!(title);
    out["short"] = json!(short.chars().take(160).collect::<String>());
    out["means"] = json!(means);
    out["hint"] = json!(hint);
    out["here"] = json!(here);
    out
}
