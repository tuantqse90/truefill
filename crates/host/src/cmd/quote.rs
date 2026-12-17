//! `quote.*`: paper market making. A quoting rule (`truefill_fill::Rule`) run over a recorded stretch of a market's
//! order book (`quote.test`, a job like true fill's), or forward on the live book (`quote.start`, a quote bot on
//! paper).
//!
//! Every fill comes from `truefill-fill` (`Quoter`, on the simulated venue true fill uses). This file finds the
//! events, says what a venue's delays and fee are, and keeps the runs: `quotes/<id>.json`, one file per test or bot
//! (`kind` `test` or `live`) with its market, its rule, the venue's delays and fee, and the answer (`Quoted`). A bot
//! that was on when the app closed goes on when it opens again; the time between is a hole, and what rested then
//! is gone.
//!
//! Nothing here places, signs or sends an order. A quote only ever rests on the simulated venue; the venue is only
//! listened to (its public book, `truefill-live`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use truefill_fill::{self as tf, QuoteCfg, Quoted, Quoter, Rule, Sides, Size, Spread};
use truefill_live::{Feed, Tap};

use super::live::{self, Mk};
use crate::ctx::{bad, missing, now_ms, Fail, Host, Res};

/// A test reads the recording this much at a time (a busy day is tens of millions of events).
const PAGE_MS: i64 = 120_000;
const DAY_MS: i64 = 86_400_000;
/// The longest stretch one test reads.
const MOST_DAYS: i64 = 31;
/// The tests kept: the oldest go as new ones come. A bot is kept until it is deleted.
const KEEP_TESTS: usize = 20;
/// A bot takes in what the feed heard this often, shows its answer this often, and writes it to disk this often
/// (and at every new fill).
const TAKE_MS: u64 = 200;
const SHOW_MS: u128 = 1_000;
const SAVE_MS: u128 = 10_000;

pub fn call(h: &Arc<Host>, verb: &str, a: &Value) -> Res {
    match verb {
        "state" => state(h, a),
        "test" => test(h, a),
        "start" => start(h, a),
        "stop" => stop(h, a),
        "get" => get(h, a),
        "list" => Ok(json!({ "list": list(h) })),
        "delete" => delete(h, a),
        _ => super::unknown("quote", verb),
    }
}

/// One test or bot, as it is kept.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Run {
    pub id: String,
    /// `test` (a recorded stretch) or `live` (a bot on the live book).
    pub kind: String,
    pub market: Mk,
    pub cfg: QuoteCfg,
    /// Where the maker fee came from: `venue` (its fee page), `set` (by hand), `unknown` (0: the venue's fee is not
    /// known here).
    pub fee_from: String,
    /// When it was made (clock time).
    pub t: i64,
    /// A bot: whether it runs, and when it was stopped.
    #[serde(default)]
    pub on: bool,
    #[serde(default)]
    pub stopped: Option<i64>,
    /// A bot: the line to the venue as last seen (`connecting`, `live`, `quiet`, `offline`), and why it is down.
    #[serde(default)]
    pub line: Option<String>,
    #[serde(default)]
    pub why: Option<String>,
    pub answer: Quoted,
}

// ---- a venue's delays and fee

/// What a resting order pays on a venue's base account, as the venue's own fee page gives it (read 18 Dec 2026):
/// `(fee, from, sentence)`. Kuru sets a fee per market on the chain, which this app does not read yet.
fn maker_fee(venue: &str) -> (f64, &'static str, &'static str) {
    match venue {
        "lighter" => (0.0, "venue", "Lighter's standard account charges no fee."),
        "hyperliquid" => (0.00015, "venue", "Hyperliquid's base tier: 0.015% on a resting order."),
        "binance" => (0.0002, "venue", "Binance futures, regular account: 0.02% on a resting order."),
        "okx" => (0.0002, "venue", "OKX swaps, regular account: 0.02% on a resting order."),
        _ => (0.0, "unknown", "This venue's fee on a resting order is not known here: 0 until you set it."),
    }
}

/// How long a quote takes to reach the book and a cancel to take effect: `(quote, cancel, sentence)`. Lighter holds
/// a standard account's cancels 300 ms and lets an order that only rests through at once; on Kuru each is a
/// transaction.
fn delays(venue: &str) -> (u64, u64, &'static str) {
    match venue {
        "lighter" => (50, 350, "Lighter holds a cancel 300 ms there, and lets a quote that only rests straight through."),
        "kuru" => (400, 400, "On Kuru each is a transaction, in a block about every 300 ms."),
        _ => (100, 100, "That is the time to the venue and back."),
    }
}

/// The rule a new test starts from: a quote a tick from the mid either side, a few hundred dollars each.
fn rule0(venue: &str) -> Rule {
    let usd = if venue == "kuru" { 200.0 } else { 1_000.0 };
    Rule { spread: Spread::Ticks(1.0), size: Size::Usd(usd), refresh_ms: 1_000, max_inv: usd * 5.0, skew_bps: 2.0, sides: Sides::Both }
}

fn rule_of(a: &Value, venue: &str) -> Result<Rule, Fail> {
    if a["rule"].is_null() { return Ok(rule0(venue)); }
    let r: Rule = serde_json::from_value(a["rule"].clone())
        .map_err(|_| bad("rule is {spread: {bps} or {ticks}, size: {coins} or {usd}, refresh_ms, max_inv, skew_bps, sides: both, bid or ask}"))?;
    let ok = |x: f64, lo: f64, hi: f64| x.is_finite() && x > lo && x <= hi;
    match r.spread {
        Spread::Bps(x) if ok(x, 0.0, 1_000.0) => {}
        Spread::Ticks(x) if ok(x, 0.0, 1e6) => {}
        _ => return Err(bad("The half spread is above 0, and at most 1,000 bps.")),
    }
    match r.size {
        Size::Coins(x) | Size::Usd(x) if ok(x, 0.0, 1e12) => {}
        _ => return Err(bad("The size of a quote is above 0.")),
    }
    if !(0..=3_600_000).contains(&r.refresh_ms) { return Err(bad("Look again every 0 ms to an hour.")); }
    if !(r.max_inv.is_finite() && r.max_inv >= 0.0) { return Err(bad("The most to hold is 0 (no limit) or above.")); }
    if !(r.skew_bps.is_finite() && (0.0..=1_000.0).contains(&r.skew_bps)) { return Err(bad("The skew is 0 to 1,000 bps.")); }
    Ok(r)
}

/// The whole setup of a run from a call's args: the rule, the delays and the fee (the venue's unless set).
fn cfg_of(h: &Host, a: &Value, venue: &str) -> Result<(QuoteCfg, String), Fail> {
    let rule = rule_of(a, venue)?;
    let (fee, from, _) = maker_fee(venue);
    let (maker_fee, fee_from) = match a["maker_fee"].as_f64() {
        Some(x) if x.is_finite() && x.abs() < 0.01 => (x, "set"),
        Some(_) => return Err(bad("The maker fee is a share of each trade, under 1% either way.")),
        None => (fee, from),
    };
    let (q, c, _) = delays(venue);
    let taker_fee = super::app::settings(h)["fees"][venue].as_f64().unwrap_or(0.0);
    let cfg = QuoteCfg {
        rule, maker_fee, taker_fee,
        submit_ms: a["submit_ms"].as_u64().unwrap_or(q).min(60_000),
        cancel_ms: a["cancel_ms"].as_u64().unwrap_or(c).min(60_000),
        gap_ms: super::fill::hole_ms(venue),
        tick: a["tick"].as_f64().filter(|x| x.is_finite() && *x > 0.0),
    };
    Ok((cfg, fee_from.to_string()))
}

/// The market of a call (the chart's when none is named). Only a venue's: a market from a file has no book.
fn market_of(h: &Host, a: &Value) -> Result<Mk, Fail> {
    let file = || bad("A market that came from a file has no order book: market making needs a venue's.");
    if a["market"]["venue"].as_str() == Some(super::import::VENUE) { return Err(file()); }
    let m = live::mk(h, a)?;
    if m.venue == super::import::VENUE || truefill_data::venue(&m.venue).is_none() { return Err(file()); }
    Ok(m)
}

/// The recorded stretches of a market, oldest first (files that follow each other without a hole are one).
fn stretches(h: &Host, m: &Mk) -> Result<(Value, Vec<(i64, i64)>), Fail> {
    let rec = live::recordings(h, &json!({ "market": m }))?.into_iter().next().unwrap_or(Value::Null);
    let parts = super::fill::parts(&rec);
    Ok((rec, parts))
}

/// `quote.state {market?}`: what the screen opens on. The markets that have a recording, the chosen one's stretches,
/// the rule a test starts from, the venue's delays and fee with where they come from, and the runs.
fn state(h: &Arc<Host>, a: &Value) -> Res {
    let all = live::recordings(h, &json!({ "all": true }))?;
    let markets: Vec<Value> = all.iter().filter(|r| r["events"].as_u64().unwrap_or(0) > 0).map(|r| json!({
        "venue": r["venue"], "symbol": r["symbol"], "events": r["events"], "bytes": r["bytes"],
        "stretches": super::fill::parts(r).iter().map(|(f, t)| json!([f, t])).collect::<Vec<_>>(),
    })).collect();
    // the market asked for; else the chart's when it is a venue's; else the first one recorded
    let m = market_of(h, a).ok().or_else(|| markets.first().map(|r| Mk { venue: r["venue"].as_str().unwrap_or("").into(), symbol: r["symbol"].as_str().unwrap_or("").into() }));
    let Some(m) = m else { return Ok(json!({ "market": null, "markets": markets, "runs": list(h) })) };
    let (_, parts) = stretches(h, &m)?;
    let (fee, fee_from, fee_note) = maker_fee(&m.venue);
    let (q, c, delay_note) = delays(&m.venue);
    Ok(json!({
        "market": m, "markets": markets,
        "stretches": parts.iter().map(|(f, t)| json!([f, t])).collect::<Vec<_>>(),
        "rule": rule0(&m.venue), "submit_ms": q, "cancel_ms": c, "delay_note": delay_note,
        "maker_fee": fee, "fee_from": fee_from, "fee_note": fee_note,
        "gap_ms": super::fill::hole_ms(&m.venue),
        // the book can be quoted on live here, and recorded or read from the venue's past days for a test
        "live": live::records(&m.venue), "past": live::publishes(&m.venue), "past_from": live::past_from(&m.venue),
        "runs": list(h),
    }))
}

// ---- a test on a recording

/// `quote.test {market, rule?, from?, to?, maker_fee?, submit_ms?, cancel_ms?, tick?}`: a job. The rule over the
/// recorded stretch `[from, to]` (the newest stretch when not given), read a page at a time. Kept as `quotes/<id>`.
fn test(h: &Arc<Host>, a: &Value) -> Res {
    let m = market_of(h, a)?;
    let (_, parts) = stretches(h, &m)?;
    let (Some(&(first, _)), Some(&(newest_from, last))) = (parts.first(), parts.last()) else {
        return Err(bad(format!("There is no recording of {} yet. Record its order book, or read a past day, first.", m.symbol)));
    };
    let from = a["from"].as_i64().unwrap_or(newest_from).max(first);
    let to = a["to"].as_i64().unwrap_or(last).min(last);
    if to <= from { return Err(bad("The stretch to test has no recording in it.")); }
    if to - from > MOST_DAYS * DAY_MS { return Err(bad(format!("A test reads at most {MOST_DAYS} days."))); }
    let (cfg, fee_from) = cfg_of(h, a, &m.venue)?;
    let id = h.id();
    let id2 = id.clone();
    let job = h.jobs.start(h, "quote", json!({ "market": m, "id": id }), move |h, job| {
        let mut src = live::source(h, &m);
        let span = (to - from).max(1) as f64;
        let answer = tf::quote_paged(&mut |lo, hi| if job.cancelled() { Vec::new() } else { src.events(lo, hi) }, from, to, &cfg, PAGE_MS, &mut |q| {
            let g = q.glance();
            job.progress(json!({ "t": g.t, "share": g.t.map(|t| ((t - from) as f64 / span).clamp(0.0, 1.0)), "fills": g.fills, "inv": g.inv, "pnl": g.pnl }));
            !job.cancelled()
        });
        if job.cancelled() { return Err(Fail::new("cancelled", "stopped")); }
        let run = Run { id: id2, kind: "test".into(), market: m, cfg, fee_from, t: now_ms(), on: false, stopped: None, line: None, why: None, answer };
        // a stretch with no book that could be quoted on says nothing: it is shown, not kept
        if run.answer.covered_ms > 0 {
            save(h, &run)?;
            prune(h);
            let pnl = run.answer.pnl.map(|p| format!("{}{:.2} USD", if p < 0.0 { "-" } else { "+" }, p.abs())).unwrap_or_else(|| "no profit known".into());
            h.emit("notify", json!({ "title": format!("Market making on {}: {pnl}, {} fills", run.market.symbol, run.answer.fills_n), "link": format!("quote/{}", run.id), "icon": "layers" }));
        }
        Ok(json!(run))
    });
    Ok(json!({ "job": job, "id": id }))
}

// ---- a bot on the live book

#[derive(Default)]
struct Bots {
    on: Mutex<HashMap<String, Arc<Going>>>,
}

#[derive(Default)]
struct Going {
    stop: AtomicBool,
    /// The bot as it is now: what `quote.get` answers while it runs.
    now: Mutex<Option<Run>>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

/// `quote.start {market, rule?, maker_fee?, submit_ms?, cancel_ms?, tick?}`: a quote bot on paper. It quotes on the
/// live book as it happens, from now until it is stopped.
fn start(h: &Arc<Host>, a: &Value) -> Res {
    let m = market_of(h, a)?;
    if !live::records(&m.venue) { return Err(bad(format!("{}'s book can not be followed here.", m.venue))); }
    let (cfg, fee_from) = cfg_of(h, a, &m.venue)?;
    // the feed starts now, so a venue that refuses the market says so here
    live::feed(h, &m)?;
    let run = Run { id: h.id(), kind: "live".into(), market: m, cfg, fee_from, t: now_ms(), on: true, stopped: None, line: Some("connecting".into()), why: None, answer: Quoted::default() };
    save(h, &run)?;
    go(h, run.clone());
    Ok(json!(run))
}

fn go(h: &Arc<Host>, run: Run) {
    let going = Arc::new(Going::default());
    *going.now.lock().unwrap() = Some(run.clone());
    h.state::<Bots>().on.lock().unwrap().insert(run.id.clone(), going.clone());
    let (weak, g) = (Arc::downgrade(h), going.clone());
    if let Ok(t) = std::thread::Builder::new().name("truefill-quote".into()).spawn(move || work(weak, run, g)) {
        *going.thread.lock().unwrap() = Some(t);
    }
}

/// A bot's thread: what the feed heard, into the quoter, every [`TAKE_MS`]. A feed that stopped (nobody else
/// watched it and the app stopped it, or it was dropped) is started again; the time between is a hole.
fn work(weak: Weak<Host>, mut run: Run, going: Arc<Going>) {
    let mut q = Quoter::resume(run.cfg, std::mem::take(&mut run.answer));
    let mut tap: Option<(Arc<Feed>, Arc<Tap>)> = None;
    let (mut shown, mut saved) = (Instant::now(), Instant::now());
    let mut fills = run.answer.fills_n;
    loop {
        if going.stop.load(Ordering::Relaxed) { break; }
        // the app is closing: what is on disk stands, and the bot goes on when it opens again
        let Some(h) = weak.upgrade() else { return };
        if tap.as_ref().is_none_or(|(f, _)| f.stopped()) {
            if tap.take().is_some() { q.broken(); }
            match live::feed(&h, &run.market) {
                Ok(f) => { let t = f.tap(); tap = Some((f, t)); }
                Err(e) => { run.line = Some("offline".into()); run.why = Some(e.message); }
            }
        }
        if let Some((f, t)) = &tap {
            let (ev, lost) = t.take();
            if lost { q.broken(); }
            q.push(&ev);
            let s = f.peek(0, 0);
            run.line = serde_json::to_value(s.state).ok().and_then(|v| v.as_str().map(String::from));
            run.why = s.why;
        }
        if shown.elapsed().as_millis() >= SHOW_MS {
            shown = Instant::now();
            run.answer = q.answer();
            let new = run.answer.fills_n != fills;
            fills = run.answer.fills_n;
            if new || saved.elapsed().as_millis() >= SAVE_MS {
                saved = Instant::now();
                let _ = save(&h, &run);
            }
            if new { h.emit("quote", json!({ "id": run.id, "fills": fills })); }
            *going.now.lock().unwrap() = Some(run.clone());
        }
        drop(h);
        std::thread::sleep(Duration::from_millis(TAKE_MS));
    }
    // stopped: the moment it was gathering is taken in, the markouts still due are not known
    q.finish();
    run.answer = q.answer();
    (run.on, run.stopped, run.line, run.why) = (false, Some(now_ms()), None, None);
    if let Some(h) = weak.upgrade() { let _ = save(&h, &run); h.emit("quote", json!({ "id": run.id, "fills": run.answer.fills_n })); }
    *going.now.lock().unwrap() = Some(run);
}

/// Bots that were on when the app closed go on. Called once at start.
pub fn resume(h: &Arc<Host>) {
    for run in runs(h) { if run.kind == "live" && run.on { go(h, run); } }
}

/// `quote.stop {id}`: stop a bot for good. What it did is kept.
fn stop(h: &Arc<Host>, a: &Value) -> Res {
    let id = id_of(a)?;
    let going = h.state::<Bots>().on.lock().unwrap().remove(&id);
    match going {
        Some(g) => {
            g.stop.store(true, Ordering::Relaxed);
            let t = g.thread.lock().unwrap().take();
            if let Some(t) = t { let _ = t.join(); }
        }
        None => {
            let mut run = read(h, &id)?;
            if run.on { (run.on, run.stopped, run.line, run.why) = (false, Some(now_ms()), None, None); save(h, &run)?; }
        }
    }
    get(h, a)
}

// ---- the runs

fn id_of(a: &Value) -> Result<String, Fail> {
    let id = a["id"].as_str().ok_or_else(|| bad("id is the test or bot"))?;
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric()) { return Err(bad("id is the test or bot")); }
    Ok(id.to_string())
}

fn save(h: &Host, run: &Run) -> Result<(), Fail> { h.write(&format!("quotes/{}.json", run.id), run) }

fn read(h: &Host, id: &str) -> Result<Run, Fail> {
    h.read::<Run>(&format!("quotes/{id}.json")).ok_or_else(|| missing("There is no such test or bot. It may have been deleted."))
}

/// Every run on disk; a bot that runs as it is now.
fn runs(h: &Host) -> Vec<Run> {
    let mut out: Vec<Run> = std::fs::read_dir(h.path("quotes")).into_iter().flatten().flatten()
        .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_suffix(".json")).map(String::from))
        .filter_map(|id| h.read::<Run>(&format!("quotes/{id}.json"))).collect();
    out.sort_by(|a, b| b.t.cmp(&a.t).then(b.id.cmp(&a.id)));
    out
}

fn running(h: &Host, id: &str) -> Option<Run> {
    let g = h.state::<Bots>().on.lock().unwrap().get(id).cloned()?;
    let now = g.now.lock().unwrap().clone();
    now
}

/// `quote.get {id}`: a test or bot whole: its setup and its answer.
fn get(h: &Arc<Host>, a: &Value) -> Res {
    let id = id_of(a)?;
    let run = match running(h, &id) { Some(r) => r, None => read(h, &id)? };
    Ok(json!(run))
}

/// The runs newest first, without their fills and lines: the list the screen shows.
fn list(h: &Host) -> Vec<Value> {
    runs(h).into_iter().map(|r| {
        let r = if r.on { running(h, &r.id).unwrap_or(r) } else { r };
        let q = &r.answer;
        json!({
            "id": r.id, "kind": r.kind, "market": r.market, "t": r.t, "on": r.on, "stopped": r.stopped, "line": r.line,
            "rule": r.cfg.rule, "from": q.from, "to": q.to, "covered_ms": q.covered_ms, "fills_n": q.fills_n,
            "volume": q.volume, "inv": q.inv, "pnl": q.pnl, "pnl_bps": q.pnl_bps,
        })
    }).collect()
}

/// `quote.delete {id}`: a test, or a bot (stopped first).
fn delete(h: &Arc<Host>, a: &Value) -> Res {
    let id = id_of(a)?;
    if running(h, &id).is_some() { stop(h, a)?; }
    h.state::<Bots>().on.lock().unwrap().remove(&id);
    let _ = std::fs::remove_file(h.path(&format!("quotes/{id}.json")));
    Ok(json!({ "id": id, "deleted": true, "list": list(h) }))
}

/// Only the newest [`KEEP_TESTS`] tests are kept.
fn prune(h: &Host) {
    for r in runs(h).into_iter().filter(|r| r.kind == "test").skip(KEEP_TESTS) {
        let _ = std::fs::remove_file(h.path(&format!("quotes/{}.json", r.id)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ctx::Config;
    use truefill_core::tape::Event;

    fn host() -> (Arc<Host>, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("truefill-quote-{}-{}", std::process::id(), now_ms()));
        let h = Host::open(Config { root: root.clone(), python: "python3".into(), pythonpath: None }).unwrap();
        (h, root)
    }

    /// A test reads a recording a page at a time and keeps what it found; a market from a file is refused.
    #[test]
    fn a_test_on_a_recording() {
        let (h, root) = host();
        let m = Mk { venue: "hyperliquid".into(), symbol: "SOL".into() };
        // ten minutes of a market whose bid is hit and ask lifted in turn, a whole book every minute
        let dir = root.join("tapes/hyperliquid/SOL");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("market"), "SOL").unwrap();
        let mut w = truefill_live::Writer::open(&dir.join("1800000000000.tape")).unwrap();
        let t0 = 1_800_000_000_000i64;
        for k in 0..1_200i64 {
            let t = t0 + k * 500;
            if k % 120 == 0 { w.push(Event::Book { t, bids: vec![(99.99, 50.0), (99.98, 80.0)], asks: vec![(100.01, 50.0), (100.02, 80.0)] }).unwrap(); continue; }
            let side = if k % 2 == 0 { 1i8 } else { -1 };
            let p = if side > 0 { 100.01 } else { 99.99 };
            w.push(Event::Trade { t, price: p, size: 30.0, side }).unwrap();
            w.push(Event::Level { t, side: -side, price: p, size: 50.0 }).unwrap();
        }
        w.flush().unwrap();
        drop(w);
        let st = call(&h, "state", &json!({ "market": m })).unwrap();
        assert_eq!(st["stretches"].as_array().unwrap().len(), 1);
        assert_eq!((st["fee_from"].as_str(), st["maker_fee"].as_f64()), (Some("venue"), Some(0.00015)));
        let rule = json!({ "spread": { "ticks": 1.0 }, "size": { "coins": 2.0 }, "refresh_ms": 1000, "max_inv": 10.0, "skew_bps": 0.0, "sides": "both" });
        let job = call(&h, "test", &json!({ "market": m, "rule": rule })).unwrap();
        let jid = job["job"].as_str().unwrap().to_string();
        let until = Instant::now() + Duration::from_secs(30);
        let done = loop {
            let j = h.jobs.get(&jid).unwrap();
            if j["state"] != "running" || Instant::now() > until { break j; }
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(done["state"], "done", "{done}");
        let r = &done["result"];
        assert!(r["answer"]["fills_n"].as_u64().unwrap() > 10, "{r}");
        assert_eq!(r["fee_from"], "venue");
        // kept, listed, and read back whole
        let id = job["id"].as_str().unwrap();
        let got = call(&h, "get", &json!({ "id": id })).unwrap();
        assert_eq!(got["answer"], r["answer"]);
        assert_eq!(call(&h, "list", &json!({})).unwrap()["list"][0]["id"], id);
        // a fee set by hand says so
        let job = call(&h, "test", &json!({ "market": m, "rule": rule, "maker_fee": -0.0001 })).unwrap();
        let jid = job["job"].as_str().unwrap().to_string();
        while h.jobs.get(&jid).unwrap()["state"] == "running" { std::thread::sleep(Duration::from_millis(20)); }
        let r = h.jobs.get(&jid).unwrap()["result"].clone();
        assert_eq!(r["fee_from"], "set");
        assert!(r["answer"]["fees"].as_f64().unwrap() < 0.0);
        // nothing a test answers names the simulator
        let text = serde_json::to_string(&r).unwrap().to_lowercase();
        assert!(!text.contains("monte") && !text.contains("okx"));
        // refused, with a sentence
        let e = call(&h, "test", &json!({ "market": { "venue": "file", "symbol": "X" } })).unwrap_err();
        assert!(e.message.contains("file"));
        let e = call(&h, "test", &json!({ "market": m, "rule": { "spread": { "bps": 0.0 }, "size": { "usd": 10.0 }, "refresh_ms": 0, "max_inv": 0.0, "skew_bps": 0.0, "sides": "both" } })).unwrap_err();
        assert!(e.message.contains("half spread"));
        assert!(call(&h, "test", &json!({ "market": { "venue": "binance", "symbol": "SOLUSDT" } })).unwrap_err().message.contains("no recording"));
        call(&h, "delete", &json!({ "id": id })).unwrap();
        assert!(call(&h, "get", &json!({ "id": id })).is_err());
        drop(h);
        let _ = std::fs::remove_dir_all(root);
    }
}
