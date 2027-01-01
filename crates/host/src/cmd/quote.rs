//! `quote.*`: paper market making. A quoting rule (`truefill_fill::Rule`), or a person's maker bot (a `Maker` class
//! of a bot file), run over a recorded stretch of a market's order book (`quote.test`, a job like true fill's), or
//! forward on the live book (`quote.start`, a quote bot on paper).
//!
//! Every fill comes from `truefill-fill` (`Quoter`, on the simulated venue true fill uses). The rule runs here; a
//! maker bot runs in a Python process of its own (`Workers::own`), which holds the same `Quoter` and asks the bot
//! when it may act: this file hands it the book's events a page at a time (the recording's own bytes, base64, over
//! the worker's JSON lines) and reads back its answer. This file finds the events, says what a venue's delays and
//! fee are, and keeps the runs: `quotes/<id>.json`, one file per test or bot (`kind` `test` or `live`) with its
//! market, its rule or maker bot, the venue's delays and fee, and the answer (`Quoted`); a maker bot on the live
//! book runs a copy of its file made when it started (`quotes/<id>.py`). A bot that was on when the app closed goes
//! on when it opens again; the time between is a hole, what rested then is gone, and a maker bot starts again
//! from its class (what it kept on `self` is not kept).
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
use truefill_core::tape::{self, Event};
use truefill_fill::{self as tf, QuoteCfg, Quoted, Quoter, Rule, Sides, Size, Spread};
use truefill_live::{Feed, Tap};

use super::live::{self, Mk};
use crate::ctx::{bad, failed, missing, now_ms, Fail, Host, Res};
use crate::worker::Own;

/// A test reads the recording this much at a time (a busy day is tens of millions of events).
const PAGE_MS: i64 = 120_000;
/// The longest a maker bot may take over one page of a test, over what a bot on the live book heard since it last
/// took in, and to load.
const BOT_PAGE: Duration = Duration::from_secs(600);
const BOT_LIVE: Duration = Duration::from_secs(60);
const BOT_OPEN: Duration = Duration::from_secs(30);
/// What a maker bot printed that a run keeps: the newest this many characters.
const PRINTED: usize = 20_000;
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
        "again" => again(h, a),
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
    /// Where the maker fee came from: `venue` (its fee page), `chain` (the market's contracts), `set` (by hand),
    /// `unknown` (0: the venue's fee is not known here).
    pub fee_from: String,
    /// The maker bot that quotes, when it is not the rule.
    #[serde(default)]
    pub bot: Option<Maker>,
    /// What the maker bot printed (the newest part), and the mistake it stopped on.
    #[serde(default)]
    pub printed: String,
    #[serde(default)]
    pub error: Option<Value>,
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
    /// A test: recordings that could not be read. What they hold is left out.
    #[serde(default)]
    pub unread: Vec<String>,
    /// The Truefill that made it. A Kuru run made before 0.1.4 was priced on a book that already showed the next
    /// change at each minute mark (#846); a run saved before 0.1.4 has none.
    #[serde(default)]
    pub made_by: Option<String>,
}

/// A maker bot of a run: its file (a bare name in the bots folder), its class, what it says it does, and the values
/// of its parameters.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Maker {
    pub file: String,
    pub name: String,
    #[serde(default)]
    pub doc: String,
    #[serde(default)]
    pub params: Value,
}

// ---- a venue's delays and fee

/// What a resting order pays on a venue's base account: `(fee, from, sentence)`. The venue's own fee page (read
/// 18 Dec 2026); on Kuru the market's contracts, which set it per market (`truefill_data::Kuru::fees`).
fn maker_fee(h: &Host, venue: &str, symbol: &str) -> (f64, &'static str, String) {
    match venue {
        "lighter" => (0.0, "venue", "Lighter's Standard account pays no fee.".into()),
        "hyperliquid" => (0.00015, "venue", "Hyperliquid's base tier: 0.015% on a resting order.".into()),
        "binance" if super::app::binance_stock(h, venue, symbol) => (truefill_data::Binance::STOCK_FEES.0, "venue", "Binance takes no fee on a resting order in its contracts on stocks, metals and currencies. It says so since 31 March 2026, until further notice.".into()),
        "binance" => (truefill_data::Binance::FEES.0, "venue", "Binance futures, regular account: 0.02% on a resting order.".into()),
        "okx" => (0.0002, "venue", "OKX swaps, regular account: 0.02% on a resting order.".into()),
        "kuru" => match truefill_data::Kuru::new().fees(symbol) {
            Ok(f) => (f.maker, "chain", format!("Read from Kuru's {symbol} market on the chain: {} on a resting order for an account with no fee tier, {} on a taking one.", pct(f.maker), pct(f.taker))),
            Err(_) => (0.00015, "venue", "Kuru's base tier: 0.015% on a resting order. The market's own rate could not be read from the chain just now.".into()),
        },
        _ => (0.0, "unknown", "This venue's fee on a resting order is not known here: 0 until you set it.".into()),
    }
}

/// What a taking fill pays: on Kuru the market's rate from the chain, elsewhere the app's setting for the venue.
fn taker_fee(h: &Host, venue: &str, symbol: &str) -> f64 {
    if venue == "kuru" { if let Ok(f) = truefill_data::Kuru::new().fees(symbol) { return f.taker; } }
    super::app::taker_fee(h, venue, symbol).unwrap_or(0.0)
}

/// A share as a percent for a sentence: 0.0001 is "0.01%".
fn pct(x: f64) -> String {
    let s = format!("{:.4}", x * 100.0);
    format!("{}%", s.trim_end_matches('0').trim_end_matches('.'))
}

/// How long a quote takes to reach the book and a cancel to take effect: `(quote, cancel, sentence)`. Lighter holds
/// a standard account's cancels 300 ms and lets an order that only rests through at once; on Kuru each is a
/// transaction.
fn delays(venue: &str) -> (u64, u64, &'static str) {
    match venue {
        "lighter" => (50, 350, "Lighter holds a cancel 300 ms there, and lets a quote that only rests straight through."),
        "kuru" => (400, 400, "On Kuru each is a transaction, in a block about every 300 ms."),
        _ => (100, 100, "That is a guess of the time to the venue."),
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
fn cfg_of(h: &Host, a: &Value, m: &Mk) -> Result<(QuoteCfg, String), Fail> {
    let venue = m.venue.as_str();
    let rule = rule_of(a, venue)?;
    let (fee, from, _) = maker_fee(h, venue, &m.symbol);
    let (maker_fee, fee_from) = match a["maker_fee"].as_f64() {
        Some(x) if x.is_finite() && x.abs() < 0.01 => (x, "set"),
        Some(_) => return Err(bad("The maker fee is a share of each trade, under 1% either way.")),
        None => (fee, from),
    };
    let (q, c, _) = delays(venue);
    let taker_fee = taker_fee(h, venue, &m.symbol);
    let cfg = QuoteCfg {
        rule, maker_fee, taker_fee,
        submit_ms: a["submit_ms"].as_u64().unwrap_or(q).min(60_000),
        cancel_ms: a["cancel_ms"].as_u64().unwrap_or(c).min(60_000),
        gap_ms: super::fill::hole_ms(venue),
        book_first: super::fill::book_first(venue),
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

/// The maker bots of the bots folder: `{file, name, doc, params, market}` for every `Maker` class of every file that
/// loads.
fn makers(h: &Arc<Host>) -> Vec<Value> {
    super::bots::files(h).iter().flat_map(|f| {
        let d = super::bots::describe(h, f).unwrap_or(Value::Null);
        d["makers"].as_array().cloned().unwrap_or_default().into_iter()
            .map(|m| json!({ "file": f, "name": m["name"], "doc": m["doc"], "params": m["params"], "market": m["market"] })).collect::<Vec<_>>()
    }).collect()
}

/// The maker bot a call names (`bot: {file, name?, params?}`), checked against what its file defines; `None` when
/// the rule quotes.
fn maker_of(h: &Arc<Host>, a: &Value) -> Result<Option<Maker>, Fail> {
    let b = &a["bot"];
    if b.is_null() { return Ok(None); }
    let file = b["file"].as_str().ok_or_else(|| bad("bot is {file, name?, params?}: a file of the bots folder"))?;
    let d = super::bots::describe(h, file)?;
    if let Some(e) = d.get("error").filter(|e| !e.is_null()) {
        return Err(Fail::new("bot", e["short"].as_str().unwrap_or("The file does not load.").to_string()).with(e.clone()));
    }
    let list = d["makers"].as_array().cloned().unwrap_or_default();
    let m = match b["name"].as_str() {
        Some(n) => list.iter().find(|m| m["name"] == n).ok_or_else(|| bad(format!("{file} has no maker bot called {n}.")))?,
        None => list.first().ok_or_else(|| bad(format!("{file} has no maker bot: a class that extends Maker.")))?,
    };
    let params = if b["params"].is_object() { b["params"].clone() } else { json!({}) };
    Ok(Some(Maker { file: super::bots::path(h, file)?.file_name().and_then(|n| n.to_str()).unwrap_or(file).to_string(),
        name: m["name"].as_str().unwrap_or("").to_string(), doc: m["doc"].as_str().unwrap_or("").to_string(), params }))
}

/// A maker bot's process, loaded and quoting: `file` is the code it runs, `kept` an answer to go on from.
fn open_bot(h: &Host, bot: &Maker, file: &std::path::Path, cfg: &QuoteCfg, kept: Option<&Quoted>, cancel: Option<&AtomicBool>) -> Result<Own, Fail> {
    let mut w = h.workers.own()?;
    let a = w.call(&json!({ "cmd": "maker_open", "file": file.display().to_string(), "name": bot.name, "params": bot.params, "cfg": cfg, "kept": kept }), BOT_OPEN, cancel, &mut |_| {})?;
    if a["ok"] != true { return Err(bot_fail(&a, &bot.file)); }
    Ok(w)
}

/// A maker bot's mistake, as the screens show a bot's.
fn bot_fail(a: &Value, file: &str) -> Fail {
    let e = super::bots::explain(&a["error"], file, true);
    Fail::new("bot", e["short"].as_str().unwrap_or("The maker bot stopped.").to_string()).with(json!({ "error": e, "printed": a["printed"] }))
}

/// Events into a maker bot's process; it answers where it is (`{t, fills, inv, pnl}`).
fn push_bot(w: &mut Own, ev: &[Event], broken: bool, limit: Duration, cancel: Option<&AtomicBool>, printed: &mut String, file: &str) -> Result<Value, Fail> {
    let a = w.call(&json!({ "cmd": "maker_push", "tape": b64(&tape::encode(ev, 0)), "broken": broken }), limit, cancel, &mut |_| {})?;
    keep_printed(printed, &a);
    if a["ok"] != true { return Err(bot_fail(&a, file)); }
    Ok(a["result"].clone())
}

/// A maker bot's answer as it stands (after the end of the stream when `finish`).
fn answer_of(w: &mut Own, finish: bool, cancel: Option<&AtomicBool>, printed: &mut String, file: &str) -> Result<Quoted, Fail> {
    let a = w.call(&json!({ "cmd": "maker_answer", "finish": finish }), BOT_LIVE, cancel, &mut |_| {})?;
    keep_printed(printed, &a);
    if a["ok"] != true { return Err(bot_fail(&a, file)); }
    serde_json::from_value(a["result"].clone()).map_err(|e| failed(format!("a maker bot's answer was not understood: {e}")))
}

fn keep_printed(printed: &mut String, a: &Value) {
    let Some(p) = a["printed"].as_str().filter(|p| !p.is_empty()) else { return };
    printed.push_str(p);
    if printed.len() > PRINTED {
        let cut = printed.len() - PRINTED;
        let cut = (cut..printed.len()).find(|i| printed.is_char_boundary(*i)).unwrap_or(0);
        printed.drain(..cut);
    }
}

/// Bytes as base64 (the worker reads them with Python's `base64`).
fn b64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            out.push(if k <= c.len() { A[(n >> (18 - 6 * k) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// `quote.state {market?}`: what the screen opens on. The markets that have a recording, the chosen one's stretches,
/// the rule a test starts from, the venue's delays and fee with where they come from, the maker bots of the bots
/// folder, and the runs.
fn state(h: &Arc<Host>, a: &Value) -> Res {
    let all = live::recordings(h, &json!({ "all": true }))?;
    let markets: Vec<Value> = all.iter().filter(|r| r["events"].as_u64().unwrap_or(0) > 0).map(|r| json!({
        "venue": r["venue"], "symbol": r["symbol"], "events": r["events"], "bytes": r["bytes"],
        "stretches": super::fill::parts(r).iter().map(|(f, t)| json!([f, t])).collect::<Vec<_>>(),
    })).collect();
    // the market asked for; else the chart's when it is a venue's; else the first one recorded
    let m = market_of(h, a).ok().or_else(|| markets.first().map(|r| Mk { venue: r["venue"].as_str().unwrap_or("").into(), symbol: r["symbol"].as_str().unwrap_or("").into() }));
    let Some(m) = m else { return Ok(json!({ "market": null, "markets": markets, "makers": makers(h), "runs": list(h) })) };
    let (_, parts) = stretches(h, &m)?;
    let (fee, fee_from, fee_note) = maker_fee(h, &m.venue, &m.symbol);
    let (q, c, delay_note) = delays(&m.venue);
    Ok(json!({
        "market": m, "markets": markets,
        "stretches": parts.iter().map(|(f, t)| json!([f, t])).collect::<Vec<_>>(),
        "rule": rule0(&m.venue), "submit_ms": q, "cancel_ms": c, "delay_note": delay_note,
        "maker_fee": fee, "fee_from": fee_from, "fee_note": fee_note, "taker_fee": taker_fee(h, &m.venue, &m.symbol),
        "gap_ms": super::fill::hole_ms(&m.venue), "makers": makers(h),
        // the book can be quoted on live here, and recorded or read from the venue's past days for a test
        "live": live::records(&m.venue), "past": live::publishes(&m.venue), "past_from": live::past_from(&m.venue),
        // how many tests are kept: the screen says so before a new one takes the place of the oldest
        "runs": list(h), "keep_tests": KEEP_TESTS,
    }))
}

// ---- a test on a recording

/// `quote.test {market, rule?, bot?, from?, to?, maker_fee?, submit_ms?, cancel_ms?, tick?, page_ms?}`: a job. The
/// rule, or the maker bot `bot: {file, name?, params?}`, over the recorded stretch `[from, to]` (the newest stretch
/// when not given), read a page at a time. Kept as `quotes/<id>`.
fn test(h: &Arc<Host>, a: &Value) -> Res {
    let m = market_of(h, a)?;
    let (_, parts) = stretches(h, &m)?;
    let (Some(&(first, _)), Some(&(newest_from, last))) = (parts.first(), parts.last()) else {
        return Err(bad(format!("There is no recording of {} yet. Record its order book, or read a past day, first.", m.symbol)));
    };
    let from = a["from"].as_i64().unwrap_or(newest_from).max(first);
    let to = a["to"].as_i64().unwrap_or(last).min(last);
    if to <= from { return Err(bad("The stretch to test has no recording in it.")); }
    if to - from > MOST_DAYS * DAY_MS {
        // the days between two recordings count too: the whole of them is asked for with "Every recorded stretch"
        let days = (to - from + DAY_MS - 1) / DAY_MS;
        return Err(bad(if parts.iter().any(|p| p.0 <= from && p.1 >= to) { format!("This stretch is {days} days long. A test takes at most {MOST_DAYS}.") }
            else { format!("From the first to the last recording is {days} days. A test takes at most {MOST_DAYS}: pick one stretch.") }));
    }
    let (cfg, fee_from) = cfg_of(h, a, &m)?;
    let bot = maker_of(h, a)?;
    let page_ms = match a["page_ms"].as_i64() { None => PAGE_MS, Some(p) if (1_000..=3_600_000).contains(&p) => p, Some(_) => return Err(bad("page_ms is 1,000 to 3,600,000.")) };
    let id = h.id();
    let id2 = id.clone();
    let job = h.jobs.start(h, "quote", json!({ "market": m, "id": id }), move |h, job| {
        let mut src = live::source(h, &m);
        let span = (to - from).max(1) as f64;
        let show = |g: Value| job.progress(json!({ "t": g["t"], "share": g["t"].as_i64().map(|t| ((t - from) as f64 / span).clamp(0.0, 1.0)), "fills": g["fills"], "inv": g["inv"], "pnl": g["pnl"] }));
        let mut printed = String::new();
        let answer = match &bot {
            None => tf::quote_paged(&mut |lo, hi| if job.cancelled() { Vec::new() } else { src.events(lo, hi) }, from, to, &cfg, page_ms, &mut |q| {
                show(json!(q.glance()));
                !job.cancelled()
            }),
            Some(b) => {
                // the same pages, read here and taken in by the quoter in the bot's process
                let mut w = open_bot(h, b, &super::bots::path(h, &b.file)?, &cfg, None, Some(&job.cancel))?;
                let mut fail = None;
                tf::pages(&mut |lo, hi| if job.cancelled() { Vec::new() } else { src.events(lo, hi) }, from, to, page_ms, &mut |ev| {
                    match push_bot(&mut w, ev, false, BOT_PAGE, Some(&job.cancel), &mut printed, &b.file) {
                        Ok(g) => { show(g); !job.cancelled() }
                        Err(e) => { fail = Some(e); false }
                    }
                });
                if let Some(e) = fail { return Err(e); }
                if job.cancelled() { return Err(Fail::new("cancelled", "stopped")); }
                answer_of(&mut w, true, Some(&job.cancel), &mut printed, &b.file)?
            }
        };
        if job.cancelled() { return Err(Fail::new("cancelled", "stopped")); }
        let run = Run { id: id2, kind: "test".into(), market: m, cfg, fee_from, bot, printed, error: None, t: now_ms(), on: false, stopped: None, line: None, why: None, answer, unread: src.unread(), made_by: Some(super::update::VERSION.into()) };
        // a stretch with no book that could be quoted on says nothing: it is shown, not kept
        if run.answer.covered_ms > 0 {
            save(h, &run)?;
            prune(h);
            let pnl = run.answer.pnl.map(|p| format!("{}{:.2} USD", if p < 0.0 { "-" } else { "+" }, p.abs())).unwrap_or_else(|| "no profit known".into());
            h.emit("notify", json!({ "title": format!("Market making on {}: {pnl}, {} fills", super::tell::coin(&run.market.symbol), run.answer.fills_n), "link": format!("quote/{}", run.id), "icon": run.market.symbol }));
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

/// `quote.start {market, rule?, bot?, maker_fee?, submit_ms?, cancel_ms?, tick?}`: a quote bot on paper. It quotes
/// on the live book as it happens, from now until it is stopped. With `bot` a maker bot quotes, from a copy of its
/// file made now.
fn start(h: &Arc<Host>, a: &Value) -> Res {
    let m = market_of(h, a)?;
    if !live::records(&m.venue) { return Err(bad(format!("{}'s book can not be followed here.", m.venue))); }
    let (cfg, fee_from) = cfg_of(h, a, &m)?;
    let bot = maker_of(h, a)?;
    let id = h.id();
    if let Some(b) = &bot {
        std::fs::create_dir_all(h.path("quotes"))?;
        super::helpers::keep(&super::helpers::Code::read(&super::bots::path(h, &b.file)?), &code_of(h, &id))?;
    }
    // the feed starts now, so a venue that refuses the market says so here; the bot hears it from here on (from its
    // first whole book, as a recording started now does)
    let f = live::feed(h, &m)?;
    let tap = f.tap();
    let run = Run { id, kind: "live".into(), market: m, cfg, fee_from, bot, printed: String::new(), error: None, t: now_ms(), on: true, stopped: None, line: Some("connecting".into()), why: None, answer: Quoted::default(), unread: Vec::new(), made_by: Some(super::update::VERSION.into()) };
    save(h, &run)?;
    go(h, run.clone(), Some((f, tap)));
    Ok(json!(run))
}

/// The copy of a maker bot's file a bot on the live book runs.
fn code_of(h: &Host, id: &str) -> std::path::PathBuf { h.path(&format!("quotes/{id}.py")) }

fn go(h: &Arc<Host>, run: Run, tap: Option<(Arc<Feed>, Arc<Tap>)>) {
    let going = Arc::new(Going::default());
    *going.now.lock().unwrap() = Some(run.clone());
    h.state::<Bots>().on.lock().unwrap().insert(run.id.clone(), going.clone());
    let (weak, g) = (Arc::downgrade(h), going.clone());
    if let Ok(t) = std::thread::Builder::new().name("truefill-quote".into()).spawn(move || work(weak, run, g, tap)) {
        *going.thread.lock().unwrap() = Some(t);
    }
}

/// Where a bot's quotes are decided: the rule here, or a maker bot in its own process.
enum Side {
    Rule(Box<Quoter>),
    Bot(Own),
}

/// A bot's thread: what the feed heard, into the quoter, every [`TAKE_MS`]. A feed that stopped (nobody else
/// watched it and the app stopped it, or it was dropped) is started again; the time between is a hole. A maker bot
/// that makes a mistake, or whose process ends, stops the bot; what it did is kept with the mistake.
fn work(weak: Weak<Host>, mut run: Run, going: Arc<Going>, mut tap: Option<(Arc<Feed>, Arc<Tap>)>) {
    let kept = std::mem::take(&mut run.answer);
    let mut fills = kept.fills_n;
    let opened = match (&run.bot, weak.upgrade()) {
        (None, _) => Ok(Side::Rule(Box::new(Quoter::resume(run.cfg, kept.clone())))),
        (Some(b), Some(h)) => open_bot(&h, b, &super::helpers::kept(&code_of(&h, &run.id)), &run.cfg, (kept.covered_ms > 0 || kept.fills_n > 0).then_some(&kept), Some(&going.stop)).map(Side::Bot),
        (Some(_), None) => return,
    };
    run.answer = kept;
    let mut side = match opened {
        Ok(s) => s,
        Err(e) => return end(&weak, run, &going, Some(e)),
    };
    let (mut shown, mut saved) = (Instant::now(), Instant::now());
    let (mut broken, mut unsaved) = (false, false);
    let mut failure = None;
    loop {
        if going.stop.load(Ordering::Relaxed) { break; }
        // the app is closing: what is on disk stands, and the bot goes on when it opens again
        let Some(h) = weak.upgrade() else { return };
        if tap.as_ref().is_none_or(|(f, _)| f.stopped()) {
            if tap.take().is_some() { broken = true; }
            match live::feed(&h, &run.market) {
                Ok(f) => { let t = f.tap(); tap = Some((f, t)); }
                Err(e) => { run.line = Some("offline".into()); run.why = Some(e.message); }
            }
        }
        if let Some((f, t)) = &tap {
            let (ev, lost) = t.take();
            broken |= lost;
            match &mut side {
                Side::Rule(q) => { if broken { q.broken(); } q.push(&ev); }
                Side::Bot(w) => if broken || !ev.is_empty() {
                    let file = run.bot.as_ref().map(|b| b.file.clone()).unwrap_or_default();
                    if let Err(e) = push_bot(w, &ev, broken, BOT_LIVE, Some(&going.stop), &mut run.printed, &file) { failure = Some(e); break; }
                },
            }
            broken = false;
            let s = f.peek(0, 0);
            run.line = serde_json::to_value(s.state).ok().and_then(|v| v.as_str().map(String::from));
            run.why = s.why;
        }
        if shown.elapsed().as_millis() >= SHOW_MS {
            shown = Instant::now();
            match answer(&mut side, false, &mut run, &going) {
                Ok(a) => run.answer = a,
                Err(e) => { failure = Some(e); break; }
            }
            let new = run.answer.fills_n != fills;
            fills = run.answer.fills_n;
            if new || saved.elapsed().as_millis() >= SAVE_MS {
                saved = Instant::now();
                match save(&h, &run) {
                    Ok(_) => unsaved = false,
                    // told once, until a save works again
                    Err(e) => if !std::mem::replace(&mut unsaved, true) { not_saved(&h, &run, &e); }
                }
            }
            if new { h.emit("quote", json!({ "id": run.id, "fills": fills })); }
            *going.now.lock().unwrap() = Some(run.clone());
        }
        drop(h);
        std::thread::sleep(Duration::from_millis(TAKE_MS));
    }
    // stopped: the moment it was gathering is taken in, the markouts still due are not known
    if failure.is_none() {
        match answer(&mut side, true, &mut run, &going) {
            Ok(a) => run.answer = a,
            Err(e) if e.code != "cancelled" => failure = Some(e),
            Err(_) => {}
        }
    }
    end(&weak, run, &going, failure)
}

/// The answer of a bot's quoter as it stands (after the end of the stream when `finish`).
fn answer(side: &mut Side, finish: bool, run: &mut Run, going: &Going) -> Result<Quoted, Fail> {
    match side {
        Side::Rule(q) => { if finish { q.finish(); } Ok(q.answer()) }
        Side::Bot(w) => {
            let file = run.bot.as_ref().map(|b| b.file.clone()).unwrap_or_default();
            // asked to stop: the last answer is still read
            let stop = going.stop.load(Ordering::Relaxed);
            answer_of(w, finish, if stop { None } else { Some(&going.stop) }, &mut run.printed, &file)
        }
    }
}

/// The bell says that a bot's figures did not reach the disk.
fn not_saved(h: &Host, run: &Run, e: &Fail) {
    h.emit("notify", json!({ "title": format!("Market making on {} could not be saved", super::tell::coin(&run.market.symbol)), "text": e.message, "tone": "dn", "link": format!("quote/{}", run.id), "icon": run.market.symbol }));
}

/// A bot is off: kept as it ended, with the maker bot's mistake when that is why.
fn end(weak: &Weak<Host>, mut run: Run, going: &Going, failure: Option<Fail>) {
    (run.on, run.stopped, run.line, run.why) = (false, Some(now_ms()), None, None);
    if let Some(e) = failure {
        run.error = Some(e.detail.get("error").cloned().unwrap_or_else(|| json!({ "title": "Stopped", "short": e.message, "means": "" })));
        if let Some(p) = e.detail.get("printed").and_then(|p| p.as_str()) { if !run.printed.ends_with(p) { keep_printed(&mut run.printed, &json!({ "printed": p })); } }
    }
    if let Some(h) = weak.upgrade() {
        if let Err(e) = save(&h, &run) { not_saved(&h, &run, &e); }
        h.emit("quote", json!({ "id": run.id, "fills": run.answer.fills_n }));
        if let Some(e) = &run.error {
            h.emit("notify", json!({ "title": format!("Market making on {} stopped: {}", super::tell::coin(&run.market.symbol), e["short"].as_str().unwrap_or("the maker bot made a mistake")), "link": format!("quote/{}", run.id), "icon": run.market.symbol }));
        }
    }
    *going.now.lock().unwrap() = Some(run);
}

/// Bots that were on when the app closed go on. Called once at start.
pub fn resume(h: &Arc<Host>) {
    for mut run in runs(h) {
        if run.kind != "live" || !run.on { continue; }
        // a bot started before 0.1.5 does not know yet how its venue orders a moment
        run.cfg.book_first = super::fill::book_first(&run.market.venue);
        go(h, run, None);
    }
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

/// `quote.get {id}`: a test or bot whole: its setup and its answer, and `old` when a Truefill that priced its venue
/// another way made it (#879).
fn get(h: &Arc<Host>, a: &Value) -> Res {
    let id = id_of(a)?;
    let run = match running(h, &id) { Some(r) => r, None => read(h, &id)? };
    let old = old_of(&run);
    let mut v = json!(run);
    v["old"] = json!(old);
    Ok(v)
}

/// A test made by a Truefill that priced its venue another way: why it is not today's answer. A bot on the live book
/// is priced by the Truefill it runs in, so it has none.
fn old_of(r: &Run) -> Option<Value> {
    if r.kind != "test" { return None; }
    super::fill::old_quotes(&r.market.venue, r.made_by.as_deref(), r.answer.spread_bps.map_or(r.answer.covered_ms > 0, |s| s > truefill_core::tape::WIDE * 1e4), r.bot.is_some())
}

/// `quote.again {id}`: a saved test run once more as it was set up (market, stretch, rule or maker bot, delays, a fee
/// set by hand, a tick set by hand), by today's Truefill: a job, as `quote.test`. The old one stays until deleted.
fn again(h: &Arc<Host>, a: &Value) -> Res {
    let r = read(h, &id_of(a)?)?;
    if r.kind != "test" { return Err(bad("Only a test is run again; a bot on the live book runs on as it is.")); }
    let mut b = json!({
        "market": r.market, "rule": r.cfg.rule, "from": r.answer.from, "to": r.answer.to,
        "submit_ms": r.cfg.submit_ms, "cancel_ms": r.cfg.cancel_ms, "tick": r.cfg.tick,
    });
    if r.fee_from == "set" { b["maker_fee"] = json!(r.cfg.maker_fee); }
    if let Some(m) = &r.bot { b["bot"] = json!({ "file": m.file, "name": m.name, "params": m.params }); }
    test(h, &b)
}

/// The runs newest first, without their fills and lines: the list the screen shows.
fn list(h: &Host) -> Vec<Value> {
    runs(h).into_iter().map(|r| {
        let r = if r.on { running(h, &r.id).unwrap_or(r) } else { r };
        let q = &r.answer;
        json!({
            "id": r.id, "kind": r.kind, "market": r.market, "t": r.t, "on": r.on, "stopped": r.stopped, "line": r.line,
            "rule": r.cfg.rule, "bot": r.bot.as_ref().map(|b| &b.name), "error": r.error.as_ref().map(|e| &e["short"]),
            "from": q.from, "to": q.to, "covered_ms": q.covered_ms, "fills_n": q.fills_n,
            "volume": q.volume, "inv": q.inv, "pnl": q.pnl, "pnl_bps": q.pnl_bps, "old": old_of(&r),
        })
    }).collect()
}

/// `quote.delete {id}`: a test, or a bot (stopped first).
fn delete(h: &Arc<Host>, a: &Value) -> Res {
    let id = id_of(a)?;
    if running(h, &id).is_some() { stop(h, a)?; }
    h.state::<Bots>().on.lock().unwrap().remove(&id);
    match std::fs::remove_file(h.path(&format!("quotes/{id}.json"))) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(failed(format!("It could not be deleted: {e}."))),
        _ => {}
    }
    super::helpers::forget(&code_of(h, &id));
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
            w.push(Event::Trade { t, price: p, size: 30.0, side, hidden: false }).unwrap();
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
        assert_eq!(got["unread"], json!([]));
        // a second recording, damaged in its middle (or of a newer version): its name is said, and what it holds is left out
        let broken = dir.join("1800000700000.tape");
        let mut w = truefill_live::Writer::open(&broken).unwrap();
        for k in 0..600i64 { w.push(Event::Book { t: t0 + 700_000 + k * 500, bids: vec![(99.0 + (k % 7) as f64 * 0.01, 50.0)], asks: vec![(101.0, 50.0 + k as f64)] }).unwrap(); }
        w.finish().unwrap();
        let mut b = std::fs::read(&broken).unwrap();
        let mid = b.len() / 2;
        b[mid..mid + 64].fill(0xff);
        std::fs::write(&broken, b).unwrap();
        let src = &mut live::source(&h, &m);
        assert!(src.unread().is_empty() && !src.events(t0, t0 + 600_000).is_empty() && src.unread().is_empty(), "a file nobody asked is not judged");
        assert!(src.events(t0 + 700_000, t0 + 900_000).is_empty());
        assert_eq!(src.unread(), ["1800000700000.tape"]);
        assert_eq!(live::events(&h, &m, t0 + 700_000, t0 + 900_000).unwrap_err().message, "This version can't read this recording: 1800000700000.tape. A newer Truefill may have made it, or the file is damaged.");
        assert!(live::events(&h, &m, t0 + 2_000_000_000, t0 + 2_000_100_000).unwrap().is_empty(), "no recording there at all is not that");
        std::fs::remove_file(&broken).unwrap();
        // damaged for a moment only: what comes after it is read on with the book of then, not with the one from before. The second time it has no asks
        for bare in [false, true] {
            let events = |to: i64| (0..=to).map(|s| {
                let t = t0 + 1_000_000 + s * 1_000;
                if s % 300 == 0 { Event::Book { t, bids: vec![(99.0, 5.0 + s as f64)], asks: if s > 0 && bare { Vec::new() } else { vec![(101.0, 5.0)] } } } else { Event::Level { t, side: 1, price: 98.0 - (s % 50) as f64 * 0.01, size: 1.0 + s as f64 } }
            }).collect::<Vec<_>>();
            let tape = |path: &std::path::Path, to: i64| { let mut w = truefill_live::Writer::open(path).unwrap().blocks_of(50); for e in events(to) { w.push(e).unwrap(); } w.finish().unwrap(); std::fs::metadata(path).unwrap().len() as usize };
            let (at, part) = (tape(&root.join("part.tape"), 130), dir.join("1800001000000.tape"));
            assert!(tape(&part, 700) > at + 200);
            let good = live::source(&h, &m).events(t0 + 1_360_000, t0 + 1_480_000);
            let mut b = std::fs::read(&part).unwrap();
            b[at - 24..at - 4].fill(0xff);
            std::fs::write(&part, b).unwrap();
            let mut src = live::source(&h, &m);
            assert!(!src.events(t0 + 1_000_000, t0 + 1_095_000).is_empty() && src.unread().is_empty());
            assert!(src.events(t0 + 1_095_000, t0 + 1_240_000).is_empty());
            assert_eq!(src.unread(), ["1800001000000.tape"]);
            assert!(src.events(t0 + 1_359_500, t0 + 1_359_900).iter().all(|e| e.t() < t0 + 1_359_500), "nothing new in it: the book is still owed");
            let on = src.events(t0 + 1_360_000, t0 + 1_480_000);
            let new = on.iter().position(|e| e.t() > t0 + 1_360_000).unwrap();
            let book_of = |ev: &[Event]| { let mut k = truefill_core::tape::Book::default(); for e in ev { k.apply(e); } (k.bids(usize::MAX), k.asks(usize::MAX)) };
            assert!(matches!(&on[new], Event::Book { bids, asks, .. } if (bids.clone(), asks.clone()) == book_of(&good[..new])), "the first thing that is new is the whole book");
            assert_eq!((on.len(), &on[..new], &on[new + 1..]), (good.len() + 1, &good[..new], &good[new..]));
            assert_eq!(src.events(t0 + 1_480_000, t0 + 1_590_000).iter().filter(|e| matches!(e, Event::Book { .. })).count(), 1, "said once");
            for f in [&part, &root.join("part.tape")] { std::fs::remove_file(f).unwrap(); }
        }
        // the Truefill that made it is kept; a run saved before 0.1.4 has none and still opens whole (#879)
        assert_eq!(got["made_by"], super::super::update::VERSION);
        let mut old: Value = serde_json::from_slice(&std::fs::read(root.join(format!("quotes/{id}.json"))).unwrap()).unwrap();
        assert!(old.as_object_mut().unwrap().remove("made_by").is_some());
        old["id"] = json!("old1");
        std::fs::write(root.join("quotes/old1.json"), serde_json::to_vec(&old).unwrap()).unwrap();
        let back = call(&h, "get", &json!({ "id": "old1" })).unwrap();
        assert!(back["made_by"].is_null(), "{back}");
        assert_eq!(back["answer"], r["answer"]);
        // a Hyperliquid test of 0.1.3 is still right; the same test on Kuru is not today's answer, and says why
        assert!(back["old"].is_null(), "{back}");
        let mut kuru = old.clone();
        kuru["id"] = json!("old2");
        kuru["market"]["venue"] = json!("kuru");
        std::fs::write(root.join("quotes/old2.json"), serde_json::to_vec(&kuru).unwrap()).unwrap();
        assert_eq!(call(&h, "get", &json!({ "id": "old2" })).unwrap()["old"]["since"], "0.1.4");
        let listed = call(&h, "list", &json!({})).unwrap()["list"].as_array().unwrap().clone();
        let old_in = |id: &str| listed.iter().find(|l| l["id"] == id).unwrap()["old"].clone();
        assert_eq!((old_in("old1").is_null(), old_in("old2")["since"].as_str()), (true, Some("0.1.4")));
        // a test of 0.1.7 keeps its figures; on Kuru, or when it ended in a book with one side, it says what is another way now
        for (venue, spread, made_by, says) in [("kuru", Some(3.0), "0.1.7", Some("rule")), ("hyperliquid", Some(3.0), "0.1.7", None), ("hyperliquid", Some(900.0), "0.1.7", Some("rule")), ("hyperliquid", None, "0.1.7", Some("rule")), ("kuru", Some(900.0), "0.1.8", None)] {
            let mut x = old.clone();
            (x["id"], x["market"]["venue"], x["answer"]["spread_bps"], x["made_by"]) = (json!("old3"), json!(venue), json!(spread), json!(made_by));
            if made_by == "0.1.7" { for k in ["apart_ms", "apart_share", "apart_n", "still_ms", "still_share"] { x["answer"].as_object_mut().unwrap().remove(k); } }
            std::fs::write(root.join("quotes/old3.json"), serde_json::to_vec(&x).unwrap()).unwrap();
            let got = call(&h, "get", &json!({ "id": "old3" })).unwrap();
            assert_eq!(got["old"]["apart"].as_str(), says, "{venue} {spread:?} {made_by}");
            // the screen tells an answer of before 0.1.8 by this: not known is not 0
            assert_eq!(got["answer"]["apart_ms"].is_null(), made_by == "0.1.7", "{got}");
            assert_eq!(got["answer"]["pnl"], x["answer"]["pnl"]);
        }
        std::fs::remove_file(root.join("quotes/old3.json")).unwrap();
        // run once more as it was set up, by today's Truefill: the same answer on the same recording, and its maker
        let job = call(&h, "again", &json!({ "id": "old1" })).unwrap();
        let jid = job["job"].as_str().unwrap().to_string();
        let until = Instant::now() + Duration::from_secs(30);
        let done = loop {
            let j = h.jobs.get(&jid).unwrap();
            if j["state"] != "running" || Instant::now() > until { break j; }
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(done["state"], "done", "{done}");
        let redone = done["result"].clone();
        assert_eq!((&redone["answer"]["fills_n"], &redone["answer"]["pnl"]), (&r["answer"]["fills_n"], &r["answer"]["pnl"]), "{redone}");
        assert_eq!(redone["made_by"], super::super::update::VERSION);
        assert!(redone["id"] != json!("old1"), "the old test stays until it is deleted");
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
