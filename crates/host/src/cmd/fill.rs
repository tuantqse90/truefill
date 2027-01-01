//! `fill.*`: true fill. A bot's trades from the candle test are priced again on the order book that was recorded
//! while they happened (`live.record`), and one order can be tried at any recorded moment.
//!
//! Every price comes from `truefill-fill`; this file finds the recorded events, runs the candle test, adds up
//! and keeps the answer in `fills/<bot>.json`, which the Report reads for its fourth check.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use truefill_core::engine::Trade;
use truefill_fill::{self as tf, Cfg, Event};

use super::live::{self, Mk};
use crate::ctx::{bad, now_ms, Fail, Host, Key, Res};

/// How far before an order the events are read, so the venue replay has its lead.
const LEAD_MS: i64 = 6_000;
const DAY_MS: i64 = 86_400_000;
/// A check reads the recording this much at a time: a trade that is held for days is never in memory whole (a day
/// of a busy market is twenty million events).
const PAGE_MS: i64 = 120_000;

pub fn call(h: &Arc<Host>, verb: &str, a: &Value) -> Res {
    match verb {
        "state" => state(h, a),
        "start" => start(h, a),
        "stage" => stage(h, a),
        "click" => click(h, a),
        "costs" => costs(h, a),
        _ => super::unknown("fill", verb),
    }
}

/// The delay a new check starts from, and the part of it the venue itself adds. Lighter holds the taker orders of
/// a standard account for 300 ms before they reach the book. On Kuru an order is a transaction: it reaches the book
/// in a block, and Monad makes one about every 300 ms.
pub(super) fn delays(venue: &str) -> (u64, u64) {
    match venue { "lighter" => (350, 300), "kuru" => (400, 300), _ => (100, 0) }
}

/// How long without an event is a hole in a recording. A day read from Kuru's chain has no event while nothing
/// changes (every block was read: the silence is a book that did not move) and its book whole at every minute.
pub(super) fn hole_ms(venue: &str) -> i64 {
    match venue { "kuru" => 65_000, _ => tf::GAP_MS }
}

/// The order sizes the book view offers, in USD (the second is where it starts). Kuru's books on the chain hold a few
/// thousand dollars near the middle (MON on 16 Dec: a $5,000 buy ate its 19 ask levels), so its sizes start lower.
fn sizes(venue: &str) -> &'static [u64] {
    match venue { "kuru" => &[500, 1_000, 2_000, 5_000, 15_000, 50_000, 100_000], _ => &[5_000, 15_000, 50_000, 100_000, 200_000, 300_000, 500_000] }
}

/// Whether a venue sends the book of a moment before the trades that book already shows (`Cfg::book_first`).
/// Measured on live streams, 22 Dec 2026: on Hyperliquid 120 of 871 trades came after the book that shows them. On
/// Lighter 289 of 441 came after a book of their time that does not show them yet, on Binance and OKX hardly any
/// did, and a day of Kuru holds every trade in its true place.
pub(super) fn book_first(venue: &str) -> bool { venue == "hyperliquid" }

fn cfg(h: &Host, k: &Key, a: &Value) -> Cfg {
    let venue = k.venue.as_str();
    let fee = a["fee"].as_f64().or_else(|| super::app::taker_fee(h, venue, &k.symbol)).unwrap_or(0.00028);
    // a price limit only when asked for: `limit_bps` (the switch on the True fill screen, and the study), `limit_ref: "mid"` (the study)
    let limit = a["limit_bps"].as_f64().filter(|x| x.is_finite() && *x > 0.0).map(|b| tf::Limit { share: b / 1e4, mid: a["limit_ref"] == "mid" });
    Cfg { gap_ms: hole_ms(venue), book_first: book_first(venue), limit, ..Cfg::new(a["delay_ms"].as_u64().unwrap_or(delays(venue).0).min(60_000), fee) }
}

fn stem(file: &str) -> &str { file.trim_end_matches(".py") }

// ---- results an older Truefill made

/// The versions that changed how a venue's orders are priced, oldest first: the venue, the first version that prices
/// it the new way, and what changed. A true fill check or a quoting test that an older Truefill saved on that venue
/// (no `made_by`: 0.1.3 or older) is out of date: the screens say so beside it and offer to run it again, and the
/// Report does not count it (#879). A change of how a venue is priced adds its line here, in the same commit.
/// Bring trades prices on OKX only and keeps each trade's `made_by` (`bring.view` in brought.rs answers them as a list): a line for
/// `okx` here would need the same `old` there.
/// Hyperliquid has no line, on purpose: its 0.1.5 repairs (#871) are in what a recording holds, not in how it is read.
/// A recording made before 0.1.5 lacks the quiet minutes, so running a test again on it gives almost the same figure;
/// the market has to be recorded again, and the quoting screen says so beside the holes. True fill on Hyperliquid
/// moved 42 of 27,462 orders by 1.2 bps at most: no reason to set aside every check.
/// OKX and Binance have none for the mark on trades with hidden orders (0.1.8) either: it is in what a recording holds. A day
/// loaded before has no mark, and running a test again on it gives the same figure.
/// A change of how one kind of order is priced has no line either: it is looked for in the check itself ([`old_check`]).
/// A line would also mark every quoting test of the venue, which has no such order.
pub(super) const REPRICED: &[(&str, &str, &str)] = &[
    ("kuru", "0.1.4", "The book at each minute was read just after its next change."),
];

/// `1.2.3` as numbers, and `1.2.3-dev` as the version it is on the way to; anything else is `None`.
fn version(s: &str) -> Option<(u32, u32, u32)> {
    let mut p = s.trim().split('-').next()?.split('.').map(|x| x.parse::<u32>().ok());
    let v = (p.next()??, p.next()??, p.next()??);
    p.next().is_none().then_some(v)
}

/// Why a result that `made_by` saved on `venue` is out of date (`{made_by, since, what}`), or `None` when today's
/// Truefill prices that venue as it did then. No `made_by`, or one that can not be read, is older than every line.
pub(super) fn out_of_date(venue: &str, made_by: Option<&str>) -> Option<Value> {
    let made = made_by.and_then(version);
    REPRICED.iter().rev()
        .find(|(v, since, _)| *v == venue && made.is_none_or(|m| version(since).is_some_and(|s| s > m)))
        .map(|(_, since, what)| json!({ "made_by": made_by, "since": since, "what": what }))
}

/// The first version where a book with one side has no price of its own, and the quoting rule takes its quotes back there
/// (`truefill_core::tape::Book::middle`).
const ONE_SIDED: &str = "0.1.8";

/// Why a saved quoting test is not today's figure: its venue was priced anew ([`out_of_date`]), or it is from before [`ONE_SIDED`]
/// and its market is one where the book is known to stand open: Kuru, or a test that ended in such a book (`apart`). A saved test
/// does not hold how its book stood on the way, so on another venue a thin market can go unmarked. `bot`: a maker bot decided the
/// quotes, which keeps them (unless it decides by its own profit); only what it holds is valued anew.
pub(super) fn old_quotes(venue: &str, made_by: Option<&str>, apart: bool, bot: bool) -> Option<Value> {
    if let Some(old) = out_of_date(venue, made_by) { return Some(old); }
    if made_by == Some(super::update::VERSION) || !(venue == "kuru" || apart) { return None; }
    if made_by.and_then(version).is_some_and(|m| version(ONE_SIDED).is_some_and(|s| s <= m)) { return None; }
    let what = if bot { "Its profit was taken at the middle of the order book, also while its two sides stood far apart." }
        else { "The rule quoted around the middle of the order book, also while its two sides stood far apart." };
    Some(json!({ "made_by": made_by, "since": ONE_SIDED, "what": what, "apart": if bot { "bot" } else { "rule" } }))
}

/// The first version where a stop goes off at the first trade at its level, and where the close and the open of a bot that turns
/// around use one book (`truefill_fill::orders`), #844. Before it a stop went off at the first quote there, 26 bps too good on
/// Kuru's MON, and both orders of a turn took the best price.
const STOPS_AND_TURNS: &str = "0.1.5";

/// Whether a true fill check that `made_by` saved is from before that. What this very build saved never is, whatever it is called.
pub(super) fn before_stops_and_turns(made_by: Option<&str>) -> bool {
    made_by != Some(super::update::VERSION) && made_by.and_then(version).is_none_or(|m| version(STOPS_AND_TURNS).is_some_and(|s| s > m))
}

/// Whether one of these trades (of a saved check or a saved test) was closed by a stop.
pub(super) fn stops(trades: &Value) -> bool { trades.as_array().into_iter().flatten().any(|t| matches!(t["why"].as_str(), Some("Stop" | "Liquidated"))) }

/// The entries among these trades that a turn made dearer, or `None` when they do not hold the times and sides to tell.
pub(super) fn turns(trades: &Value) -> Option<Vec<(i64, i8)>> {
    let list: Vec<Trade> = trades.as_array()?.iter().map(|v| Some(Trade {
        side: v["side"].as_i64()? as i8, i: 0, j: 0, t_in: v["t_in"].as_i64()?, t_out: v["t_out"].as_i64()?, inp: 0.0, out: 0.0, q: v["q"].as_f64()?,
        why: v["why"].as_str()?.to_string(), gross: 0.0, fee: 0.0, fund: 0.0, net: 0.0, stop: None, take: None,
    })).collect::<Option<_>>()?;
    Some(list.iter().zip(tf::orders(&list)).filter(|(_, o)| o[0].ahead > 0.0).map(|(t, _)| (t.t_in, t.side)).collect())
}

/// Why a saved true fill check is not today's figure: its venue was priced anew ([`out_of_date`]), it has a stop in it (`stop`), or a
/// turn (`turn` true), or it may have a turn (`turn` false). A check with neither keeps standing. It holds the trades inside the
/// recording only, so the one before its first may be missing: then `test` is asked for the trades of the test it was made on.
pub(super) fn old_check(venue: &str, v: &Value, test: impl FnOnce() -> Option<Value>) -> Option<Value> {
    let made_by = v["made_by"].as_str();
    if let Some(old) = out_of_date(venue, made_by) { return Some(old); }
    if !before_stops_and_turns(made_by) { return None; }
    let stop = stops(&v["rows"]);
    let turn = match turns(&v["rows"]) {
        Some(t) if !t.is_empty() => Some(true),
        _ if stop => None,
        Some(_) if v["covered"].is_u64() && v["covered"] == v["trades"] => None,
        Some(_) => {
            let all = test();
            let places = |x: &Value| -> Option<Vec<(i64, i8)>> { x.as_array()?.iter().map(|r| Some((r["t_in"].as_i64()?, r["side"].as_i64()? as i8))).collect() };
            match (places(&v["rows"]), all.as_ref().and_then(places), all.as_ref().and_then(turns)) {
                (Some(rows), Some(known), Some(t)) if rows.iter().all(|r| known.contains(r)) => rows.iter().any(|r| t.contains(r)).then_some(true),
                _ => Some(false),
            }
        }
        None => Some(false),
    };
    if !stop && turn.is_none() { return None; }
    let what = if stop { "A stop went off as soon as the best price in the book got there; now at the first trade at its level." } else { "The close and the open of a turn use one order book." };
    Some(json!({ "made_by": made_by, "since": STOPS_AND_TURNS, "stop": stop, "turn": turn, "what": what }))
}

/// The market of a call: `args.market`, else the bot's own, else the chart's.
fn key(h: &Arc<Host>, a: &Value) -> Result<Key, Fail> {
    if a["market"].is_object() { return h.key(a); }
    match a["file"].as_str() { Some(f) => h.key(&json!({ "market": super::bots::market_of(h, f) })), None => h.key(a) }
}

/// The recorded stretches of a market, oldest first: `(from, to)` of each file, two files that follow each other
/// without a hole counted as one (two days read from the venue's files, a day and a recording made inside it).
pub(super) fn parts(rec: &Value) -> Vec<(i64, i64)> {
    let mut files: Vec<(i64, i64)> = rec["parts"].as_array().into_iter().flatten().filter_map(|p| Some((p["from"].as_i64()?, p["to"].as_i64()?))).collect();
    files.sort();
    let mut out: Vec<(i64, i64)> = Vec::new();
    for (from, to) in files {
        match out.last_mut() {
            Some(last) if from - last.1 <= tf::GAP_MS => last.1 = last.1.max(to),
            _ => out.push((from, to)),
        }
    }
    out
}

fn recording(h: &Arc<Host>, k: &Key) -> Result<Value, Fail> {
    let r = live::call(h, "recordings", &json!({ "market": k }))?;
    Ok(r["list"].get(0).cloned().unwrap_or(Value::Null))
}

fn state(h: &Arc<Host>, a: &Value) -> Res {
    let k = key(h, a)?;
    let rec = recording(h, &k)?;
    let (delay, hold) = delays(&k.venue);
    let last = a["file"].as_str().and_then(|f| h.read::<Value>(&format!("fills/{}.json", stem(f)))).filter(|v| v["market"] == json!(k));
    // the newest saved test of this bot and market, when it is not the one the check was made on
    let newer = last.as_ref().and_then(|v| super::test::lines(h).into_iter()
        .find(|t| t["file"] == v["file"] && t["market"] == v["market"])
        .filter(|t| t["t"].as_i64() > v["t"].as_i64() && (t["n"] != v["trades"] || t["params"] != v["params"]))
        .map(|t| json!({ "t": t["t"], "trades": t["n"], "numbers": t["params"] != v["params"] })));
    // the stretch the board opens on: the newest 100 seconds on record
    let window = parts(&rec).last().map(|&(from, to)| json!({ "t0": (to - 100_000).max(from), "t1": to }));
    Ok(json!({
        "market": k, "recording": rec, "delay_ms": delay, "hold_ms": hold, "fee": cfg(h, &k, a).taker_fee,
        // the venue publishes its own book of past days: `live.past` lists them
        "past": live::publishes(&k.venue), "past_from": live::past_from(&k.venue),
        // the book can be recorded here as it happens
        "live": live::records(&k.venue),
        "sizes": sizes(&k.venue), "window": window, "last": last, "newer": newer,
        // the saved check was made by a Truefill that priced this venue another way: not today's figure (#879)
        "old": last.as_ref().and_then(|v| old_check(&k.venue, v, || super::test::trades_of(h, v))),
    }))
}

// ---- the recorded events of a stretch, kept for the next call (the board asks about the same stretch many times)

#[derive(Default)]
struct Held {
    last: Mutex<Option<(String, i64, i64, Arc<Vec<Event>>)>>,
}

fn events(h: &Arc<Host>, k: &Key, t0: i64, t1: i64) -> Result<Arc<Vec<Event>>, Fail> {
    let held = h.state::<Held>();
    let id = format!("{}/{}", k.venue, k.symbol);
    if let Some((i, a, b, ev)) = held.last.lock().unwrap().as_ref() { if *i == id && *a == t0 && *b == t1 { return Ok(ev.clone()); } }
    let ev = Arc::new(live::events(h, &Mk { venue: k.venue.clone(), symbol: k.symbol.clone() }, t0, t1)?);
    *held.last.lock().unwrap() = Some((id, t0, t1, ev.clone()));
    Ok(ev)
}

fn span(a: &Value) -> Result<(i64, i64), Fail> {
    match (a["t0"].as_i64(), a["t1"].as_i64()) {
        (Some(t0), Some(t1)) if t1 > t0 && t1 - t0 <= 3_600_000 => Ok((t0, t1)),
        (Some(_), Some(_)) => Err(bad("the stretch is at most one hour")),
        _ => Err(bad("say the stretch: t0 and t1")),
    }
}

/// `fill.stage {market, t0, t1, cols?, rows?}`: the recorded book over a stretch, as a grid the screen paints.
/// Cells are scaled here (the strongest rows at 255, asks above zero and bids below), so the screen maps a number
/// to a colour and computes nothing.
fn stage(h: &Arc<Host>, a: &Value) -> Res {
    let k = key(h, a)?;
    let (t0, t1) = span(a)?;
    let cols = a["cols"].as_u64().unwrap_or(360).clamp(20, 800) as usize;
    let rows = a["rows"].as_u64().unwrap_or(140).clamp(20, 400) as usize;
    let ev = events(h, &k, t0 - LEAD_MS, t1)?;
    if ev.is_empty() { return Ok(json!({ "empty": true, "t0": t0, "t1": t1 })); }
    let s = tf::stage(&ev, t0, t1, cols, rows);
    let cells = cells(&s.depth);
    let cover = tf::coverage(&ev, hole_ms(&k.venue));
    Ok(json!({
        "t0": s.t0, "t1": s.t1, "cols": s.cols, "rows": s.rows, "step_ms": s.step_ms, "lo": s.lo, "tick": s.tick, "cells": cells,
        "bid": s.bid, "ask": s.ask, "mid": s.mid, "trades": s.trades, "gaps": cover.gaps, "events": cover.events,
    }))
}

/// The grid's cells for the screen: -255 to 255, asks above zero and bids below. Scaled by the 97th percentile of
/// the cells that hold anything, so one huge wall does not dim the rest.
pub(super) fn cells(depth: &[f32]) -> Vec<i16> {
    let mut sizes: Vec<f32> = depth.iter().map(|x| x.abs()).filter(|x| *x > 0.0).collect();
    sizes.sort_by(|a, b| a.total_cmp(b));
    let top = sizes.get(sizes.len().saturating_sub(1) * 97 / 100).copied().unwrap_or(1.0).max(f32::MIN_POSITIVE);
    depth.iter().map(|x| ((x.abs() / top).min(1.0).sqrt() * 255.0).round() as i16 * if *x < 0.0 { -1 } else { 1 }).collect()
}

fn order(a: &Value) -> Result<(i8, f64), Fail> {
    let side = match a["side"].as_i64() { Some(x) if x > 0 => 1, Some(x) if x < 0 => -1, _ => return Err(bad("side is 1 (buy) or -1 (sell)")) };
    let usd = a["usd"].as_f64().filter(|x| *x > 0.0).ok_or_else(|| bad("usd is the order's size"))?;
    Ok((side, usd))
}

/// `fill.click {market, t0, t1, t, side, usd, delay_ms?}`: one order at one recorded moment.
fn click(h: &Arc<Host>, a: &Value) -> Res {
    let k = key(h, a)?;
    let (t0, t1) = span(a)?;
    let (side, usd) = order(a)?;
    let t = a["t"].as_i64().ok_or_else(|| bad("t is the moment of the order"))?;
    let ev = events(h, &k, t0 - LEAD_MS, t1)?;
    Ok(match tf::click(&ev, t, side, usd, &cfg(h, &k, a)) {
        Ok(c) => json!({ "t": t, "side": side, "usd": usd, "fill": c }),
        Err(e) => json!({ "t": t, "side": side, "usd": usd, "fill": null, "why": e, "message": e.to_string() }),
    })
}

/// `fill.costs {market, t0, t1, side, usd, delay_ms?, n?}`: what the same order costs at `n` moments of the
/// stretch (the strip under the book), with the average and the worst.
fn costs(h: &Arc<Host>, a: &Value) -> Res {
    let k = key(h, a)?;
    let (t0, t1) = span(a)?;
    let (side, usd) = order(a)?;
    let n = a["n"].as_i64().unwrap_or(180).clamp(10, 600);
    let ev = events(h, &k, t0 - LEAD_MS, t1)?;
    let c = cfg(h, &k, a);
    let list: Vec<(i64, Option<f64>)> = tf::costs(&ev, side, usd, &c, ((t1 - t0) / n).max(1)).into_iter().filter(|x| x.0 >= t0).collect();
    let priced: Vec<(i64, f64)> = list.iter().filter_map(|x| x.1.map(|b| (x.0, b))).collect();
    let worst = priced.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1));
    Ok(json!({
        "list": list, "n": priced.len(), "thin": list.len() - priced.len(),
        "avg_bps": if priced.is_empty() { None } else { Some(priced.iter().map(|x| x.1).sum::<f64>() / priced.len() as f64) },
        "worst_bps": worst.map(|x| x.1), "worst_t": worst.map(|x| x.0), "most": priced.iter().map(|x| x.1.abs()).fold(0.0, f64::max),
    }))
}

// ---- the check

/// A trade of a saved test.
pub(super) fn trade(v: &Value) -> Option<Trade> {
    let f = |k: &str| v[k].as_f64();
    Some(Trade {
        side: v["side"].as_i64()? as i8, i: v["i"].as_u64()? as usize, j: v["j"].as_u64()? as usize, t_in: v["t_in"].as_i64()?, t_out: v["t_out"].as_i64()?,
        inp: f("inp")?, out: f("out")?, q: f("q")?, why: v["why"].as_str().unwrap_or("").to_string(), gross: f("gross")?, fee: f("fee")?, fund: f("fund")?, net: f("net")?,
        stop: f("stop"), take: f("take"),
    })
}

/// A fill this far from the candle test's price is counted by itself: there the book was all but empty, and a few such
/// trades can make most of a bot's loss.
const FAR: f64 = 0.05;

/// How far a trade's fills are from the candle test's prices, the farther of the two, when that is [`FAR`] or more.
fn far(row: &tf::Row, t: &Trade) -> Option<f64> {
    let off = |a: f64, b: f64| if b > 0.0 { (a / b - 1.0).abs() } else { 0.0 };
    Some(off(row.entry, t.inp).max(off(row.exit, t.out))).filter(|x| *x >= FAR)
}

/// What the priced trades add up to without the `n` that are [`far`]: beside the whole answer, never instead of it. Null when
/// there is none.
fn without(n: usize, candles: f64, true_net: f64) -> Value {
    if n == 0 { return Value::Null; }
    json!({ "n": n, "share": FAR, "candles": candles, "true_net": true_net, "kept": (candles > 0.0).then(|| true_net / candles) })
}

/// How many of the priced trades opened on the days the test keeps unseen, or null when it keeps none. Recordings are mostly of
/// the newest days: a price limit or a bot chosen by this figure is chosen by those days, and the screen says so.
fn of_unseen(rows: &[Value], test: &Value) -> Value {
    if test["split"].as_u64() >= test["i1"].as_u64() { return Value::Null; }
    let from = test["t_split"].as_i64();
    json!(rows.iter().filter(|v| v["t_in"].as_i64() >= from).count())
}

/// What stands beside a trade without a price. An exit its price limit refused was tried until the recording ended.
fn unpriced(s: &tf::Skip) -> String {
    match (s.at, s.why) { ("exit", tf::FillError::Limit) => "No order to close it was filled inside the price limit before the recording ended.".into(), _ => s.why.to_string() }
}

/// `fill.start {file, market?, params?, delay_ms?, limit_bps?}`: a job. Brings the candles up to now, runs the candle test,
/// then prices every trade that happened while the order book was being recorded.
fn start(h: &Arc<Host>, a: &Value) -> Res {
    let file = a["file"].as_str().ok_or_else(|| bad("file is the bot"))?.to_string();
    let k = key(h, a)?;
    let rec = recording(h, &k)?;
    let stretches = parts(&rec);
    if stretches.is_empty() { return Err(bad(format!("There is no recording of {} yet. Record its order book, or read a past day, first.", k.symbol))); }
    let c = cfg(h, &k, a);
    let a = a.clone();
    let id = h.jobs.start(h, "fill", json!({ "file": file, "market": k }), move |h, job| {
        let say = |phase: &str, more: Value| { let mut p = json!({ "phase": phase }); if let (Some(o), Value::Object(m)) = (p.as_object_mut(), more) { o.extend(m); } job.progress(p); };

        // 1. candles up to now: a trade can only be checked when its bars are on this Mac
        say("candles", json!({}));
        let mut behind = Value::Null;
        if let (Some(v), Some(info)) = (truefill_data::venue(&k.venue), h.store.info(&k.venue, &k.symbol, &k.tf)) {
            if let Err(e) = truefill_data::download(&h.store, v.as_ref(), &k.symbol, &k.tf, info.last, now_ms(), &mut |_| {}, &job.cancel) {
                // the check runs on the candles that are here, and says so when a closed one of the recorded time is missing
                let one = truefill_data::step_ms(&k.tf).unwrap_or(3_600_000);
                let end = h.store.info(&k.venue, &k.symbol, &k.tf).map_or(info.last, |i| i.last) + one;
                if end + one <= stretches[stretches.len() - 1].1.min(now_ms()) { behind = json!({ "to": end, "why": e.to_string() }); }
            }
        }

        // 2. the candle test
        say("test", json!({}));
        let setup = super::test::Setup::read(h, &json!({ "file": file, "market": k, "params": a["params"] }))?;
        let r = super::test::run(h, &setup, Duration::from_secs(1800), Some(&job.cancel), &mut |_| {})?;
        if !r["error"].is_null() { return Ok(json!({ "error": r["error"], "file": file })); }
        let trades: Vec<Trade> = r["all"]["trades"].as_array().into_iter().flatten().filter_map(trade).collect();
        let step = truefill_data::step_ms(&k.tf).unwrap_or(3_600_000);

        // 3. each trade that lies inside one recorded stretch, on the book of its own hours
        let (first, last) = (stretches[0].0, stretches[stretches.len() - 1].1);
        let d0 = first.div_euclid(DAY_MS);
        let mut days: Vec<Value> = (d0..=last.div_euclid(DAY_MS)).map(|d| json!({ "t": d * DAY_MS, "trades": 0, "net": null, "done": false })).collect();
        // the orders of the whole test: one that lies outside the recording was sent all the same; one the book refused had no
        // position, and its close takes nothing (tf::not_made, after each trade in turn)
        let mut own = tf::orders(&trades);
        let inside: Vec<usize> = (0..trades.len()).filter(|&j| stretches.iter().any(|&(f, to)| trades[j].t_in >= f && trades[j].t_out <= to)).collect();
        let (mut rows, mut skips) = (Vec::<Value>::new(), Vec::<Value>::new());
        let (mut candles, mut true_net, mut delay, mut stop, mut book) = (0.0, 0.0, 0.0, 0.0, 0.0);
        let mut src = live::source(h, &Mk { venue: k.venue.clone(), symbol: k.symbol.clone() });
        // under a price limit: the candles every order is counted from, and until when a position is open whose exit it refused
        let mut busy = i64::MIN;
        // the trades filled near the candle test's prices, and how many were not
        let (mut away, mut near, mut near_true) = (0usize, 0.0, 0.0);
        let candles_of = if c.limit.is_some() { Some(h.store.data(&k.venue, &k.symbol, &k.tf).map_err(Fail::from)?) } else { None };
        let bars = candles_of.as_ref().map(|d| tf::Bars { t: &d.t, c: &d.c, step, end: last });
        for (n, &j) in inside.iter().enumerate() {
            let t = &trades[j];
            if job.cancelled() { return Err(Fail::new("cancelled", "stopped")); }
            let di = (t.t_in.div_euclid(DAY_MS) - d0) as usize;
            say("book", json!({ "done": n, "total": inside.len(), "covered": rows.len(), "true_net": true_net, "candles": candles, "day": t.t_in.div_euclid(DAY_MS) * DAY_MS, "days": days }));
            // a stretch at a time; once the job is stopped nothing more is read, and the answer is thrown away
            let mut load = |from: i64, to: i64| if job.cancelled() { Vec::new() } else { src.events(from, to) };
            let one = if t.t_in < busy { tf::held(t) } else { tf::check_one(&mut load, t, own[j], step, bars.as_ref(), &c, PAGE_MS) };
            busy = busy.max(one.busy);
            if job.cancelled() { return Err(Fail::new("cancelled", "stopped")); }
            for row in &one.rows {
                candles += row.candles; true_net += row.true_net; delay += row.delay; stop += row.stop; book += row.book;
                let mut v = json!(row);
                v["i"] = json!(n);
                v["t_out"] = json!(t.t_out);
                v["q"] = json!(t.q);
                match far(row, t) { Some(x) => { away += 1; v["far"] = json!(x); } None => { near += row.candles; near_true += row.true_net; } }
                rows.push(v);
                if let Some(day) = days.get_mut(di) { day["trades"] = json!(day["trades"].as_u64().unwrap_or(0) + 1); day["net"] = json!(day["net"].as_f64().unwrap_or(0.0) + row.true_net); }
            }
            for s in &one.skips {
                if s.at == "entry" { tf::not_made(&mut own, &trades, j, s.why); }
                skips.push(json!({ "i": n, "t_in": s.t_in, "at": s.at, "why": s.why, "filled": s.filled, "net": t.net, "message": unpriced(s) }));
            }
            // every day before this trade's has been read
            for day in days.iter_mut().take(di) { day["done"] = json!(true); }
        }
        for day in days.iter_mut() { day["done"] = json!(true); }
        let kept = if candles > 0.0 { Some(true_net / candles) } else { None };
        let out = json!({
            "t": now_ms(), "file": file, "market": k, "params": r["params"], "delay_ms": c.delay_ms, "fee": c.taker_fee,
            // the account it was made on: the Report counts it for a test on the same one only
            "cap": setup.0.cap, "lev": setup.0.lev, "funding": setup.0.funding,
            // the price limit every order had, or null
            "limit_bps": c.limit.map(|l| (l.share * 1e6).round() / 100.0), "limit_ref": c.limit.map(|l| if l.mid { "mid" } else { "trade" }),
            "from": first, "to": last, "trades": trades.len(), "inside": inside.len(), "covered": rows.len(), "skipped": skips.len(), "unseen": of_unseen(&rows, &r),
            "candles": candles, "true_net": true_net, "kept": kept, "delay": delay, "stop": stop, "book": book,
            "far": without(away, near, near_true),
            "rows": rows, "skips": skips, "days": days,
            // recordings that could not be read: what they hold is left out
            "unread": src.unread(),
            // candles that could not be brought up to now: where they end, and why. Trades after that are not in the check
            "behind": behind,
            // the Truefill that made it: a Kuru result made before 0.1.4 used a book that showed the next change (#846)
            "made_by": super::update::VERSION,
        });
        // a check that priced nothing says nothing about the bot: it is shown, not kept
        if !rows.is_empty() {
            h.write(&format!("fills/{}.json", stem(&file)), &out)?;
            let name = r["bot"]["name"].as_str().map(String::from).unwrap_or_else(|| stem(&file).to_string());
            let title = match kept { Some(x) => format!("{name} kept {:.0}% at true fill", x * 100.0), None => format!("{name} was checked at true fill") };
            h.emit("notify", json!({ "title": title, "link": format!("bot/{file}/fill"), "icon": "layers" }));
        }
        Ok(out)
    });
    Ok(json!({ "job": id }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #899: the words "from the unseen days" stand beside the figure exactly when a priced trade opened on one of them.
    #[test]
    fn true_fill_counts_its_trades_of_the_unseen_days() {
        let rows = [json!({ "t_in": 100 }), json!({ "t_in": 199 }), json!({ "t_in": 200 }), json!({ "t_in": 350 })];
        let test = |split: u64| json!({ "split": split, "i1": 40, "t_split": 200 });
        assert_eq!(of_unseen(&rows, &test(20)), json!(2));
        assert_eq!(of_unseen(&rows[..2], &test(20)), json!(0), "all of them opened before");
        // nothing kept unseen: `t_split` is then the bar after the range, or none
        assert_eq!(of_unseen(&rows, &test(40)), Value::Null);
    }

    #[test]
    fn a_result_is_out_of_date_only_where_a_later_version_priced_its_venue_anew() {
        // a Kuru check of 0.1.3 or older read a book that showed the next change (#846)
        let old = out_of_date("kuru", None).unwrap();
        assert_eq!((old["since"].as_str(), old["made_by"].is_null()), (Some("0.1.4"), true));
        assert!(out_of_date("kuru", Some("0.1.3")).is_some());
        assert!(out_of_date("kuru", Some("0.1.4")).is_none());
        assert!(out_of_date("kuru", Some("0.10.0")).is_none(), "numbers, not text: 0.10 is after 0.4");
        assert!(out_of_date("kuru", Some("dev")).is_some(), "a version that can not be read is taken as old");
        // OKX, Lighter, Hyperliquid, Binance have no line: an old quoting test of theirs stays quiet
        for v in ["okx", "lighter", "hyperliquid", "binance"] { assert!(out_of_date(v, None).is_none(), "{v}"); }
        // what this Truefill saves is never out of date, so no line may name a version after it
        let now = super::super::update::VERSION;
        for (v, since, what) in REPRICED {
            assert!(version(since).is_some() && !what.is_empty(), "{v} {since}");
            assert!(out_of_date(v, Some(now)).is_none(), "{v}: {since} is after this version, {now}");
        }
    }

    #[test]
    fn a_check_with_a_stop_or_a_turn_from_before_0_1_5_is_out_of_date() {
        let t = |side: i8, a: i64, b: i64, why: &str| json!({ "side": side, "t_in": a, "t_out": b, "q": 1.0, "why": why });
        let check = |made_by: &str, trades: u64, rows: &[Value]| json!({ "made_by": made_by, "trades": trades, "covered": rows.len(), "rows": rows });
        let old = |v: &Value, test: Option<Value>| old_check("okx", v, || test).map(|o| (o["stop"].as_bool().unwrap(), o["turn"].as_bool()));
        // a long closed at the moment a short opens, whatever the exit is called
        let (a, b, c) = (t(1, 0, 5, "Turn"), t(-1, 5, 9, "Take"), t(1, 20, 30, "my word"));
        let (stop, gone) = (t(1, 40, 50, "Stop"), t(1, 40, 50, "Liquidated"));
        assert_eq!(old(&check("0.1.3", 3, &[a.clone(), b.clone(), c.clone()]), None), Some((false, Some(true))));
        for v in ["0.1.5", "0.1.5-dev", "0.2.0", super::super::update::VERSION] {
            assert!(!before_stops_and_turns(Some(v)), "{v}");
            assert_eq!(old(&check(v, 4, &[a.clone(), b.clone(), stop.clone()]), None), None);
        }
        assert!(before_stops_and_turns(None) && before_stops_and_turns(Some("dev")) && before_stops_and_turns(Some("0.1.3")));
        // a stop is seen in the rows, whatever else is known
        for s in [&stop, &gone] {
            assert_eq!(old(&check("0.1.3", 2, &[c.clone(), s.clone()]), None), Some((true, None)));
            assert_eq!(old(&check("0.1.3", 9, std::slice::from_ref(s)), None), Some((true, None)));
        }
        assert_eq!(old(&check("0.1.3", 3, &[a.clone(), b.clone(), stop.clone()]), None), Some((true, Some(true))));
        // a whole test with neither keeps standing
        assert_eq!(old(&check("0.1.3", 2, &[a.clone(), c.clone()]), None), None);
        // a part of a test: the trade before the first row is not in it. The saved test knows, and without it nobody does
        let part = check("0.1.3", 3, &[b.clone(), c.clone()]);
        assert_eq!(old(&part, Some(json!([a, b, c]))), Some((false, Some(true))));
        assert_eq!(old(&check("0.1.3", 3, &[c.clone()]), Some(json!([a, b, c]))), None);
        assert_eq!(old(&part, None), Some((false, Some(false))));
        assert_eq!(old(&part, Some(json!([a, c]))), Some((false, Some(false))), "another test's trades say nothing");
        // rows that do not hold what it takes
        assert_eq!(old(&check("0.1.3", 1, &[json!({ "i": 0 })]), None), Some((false, Some(false))));
        // a venue that was priced anew says that first
        assert_eq!(old_check("kuru", &json!({ "rows": [] }), || None).unwrap()["since"], "0.1.4");
    }

    #[test]
    fn trades_filled_far_from_the_test_are_counted_and_taken_out() {
        let t = Trade { side: 1, i: 0, j: 1, t_in: 0, t_out: 1, inp: 100.0, out: 110.0, q: 1.0, why: "Close".into(), gross: 10.0, fee: 0.0, fund: 0.0, net: 10.0, stop: None, take: None };
        let row = |entry: f64, exit: f64| tf::Row { i: 0, t_in: 0, side: 1, why: "Close".into(), candles: 10.0, true_net: exit - entry, delay: 0.0, stop: 0.0, book: 0.0, entry, exit, t_entry: 0, t_exit: 1, tries: 1, asked: 1, apart: 0.0 };
        // either order, either way, from 5 % on
        assert_eq!(far(&row(104.99, 110.0), &t), None);
        assert!((far(&row(100.0, 99.0), &t).unwrap() - 0.1).abs() < 1e-12);
        assert!((far(&row(94.0, 108.0), &t).unwrap() - 0.06).abs() < 1e-12);
        assert!((far(&row(107.0, 121.0), &t).unwrap() - 0.1).abs() < 1e-12);
        // no such trade says nothing, and a share is only kept of a profit
        assert_eq!(without(0, 10.0, 9.0), Value::Null);
        assert_eq!(without(2, 10.0, 9.0), json!({ "n": 2, "share": 0.05, "candles": 10.0, "true_net": 9.0, "kept": 0.9 }));
        assert_eq!(without(2, -10.0, -19.0)["kept"], Value::Null);
    }

    #[test]
    fn files_that_follow_each_other_are_one_stretch() {
        let day = 86_400_000i64;
        let rec = json!({ "parts": [
            // newest first, as the list comes: a recording made here, then three days read from the venue's files
            { "from": 5 * day + 3_600_000, "to": 5 * day + 7_200_000 },
            { "from": 3 * day + 90, "to": 4 * day - 5 },
            { "from": 2 * day + 80, "to": 3 * day - 4 },
            { "from": 80, "to": day - 3 },
        ] });
        // days 2 and 3 touch (94 ms apart); day 0 is a day away, the recording an hour
        assert_eq!(parts(&rec), vec![(80, day - 3), (2 * day + 80, 4 * day - 5), (5 * day + 3_600_000, 5 * day + 7_200_000)]);
        // a recording made inside a day that is here too is part of that day
        let rec = json!({ "parts": [{ "from": 100, "to": day - 3 }, { "from": 50_000, "to": 90_000 }, { "from": day - 2_000, "to": day + 60_000 }] });
        assert_eq!(parts(&rec), vec![(100, day + 60_000)]);
        assert!(parts(&json!(null)).is_empty());
    }
}
