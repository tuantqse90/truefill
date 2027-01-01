//! `bring.*`: a finished test of another tester, priced on the order book OKX publishes.
//!
//! `bring.read` takes the text of a file (`cmd/bring.rs` reads it) and keeps its trades here, `bring.set` says which market
//! it is on OKX, which clock it was written in and whether the test added slippage, `bring.plan` finds the venue whose candles
//! the test was made of (`bring/source.rs`) and asks which days OKX has and what they weigh, `bring.start` reads those days one after the other and prices each trade as its days come (`cmd/bring_price.rs`). No day is kept: what
//! stays is the list and the prices. A trade whose day OKX does not have says so and gets no figure.
//!
//! `bring.tests` names the saved tests a list can be laid beside, `bring.beside` lays it beside one of them, trade by trade
//! (`bring/beside.rs`). Both read what is on this Mac and nothing else. `bring.candles` says whose candles a test ran on, for the days
//! its trades would be priced on (`brought/candles.rs`, the command line's).
//!
//! On this Mac: `brought/<id>.list.json` = the trades of the file, `brought/<id>.json` = what was read, chosen and priced.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use truefill_core::engine::Trade;
use truefill_data::{step_ms, Bar, BookDay, BookProgress, Error};
use truefill_fill::{Cfg, FillError};

use super::bring::beside::{self, Clock, Did, Grid, Move};
use super::bring::reason::{self, Reason};
use super::bring::source::{bare_price, entries, find, within, Candles, Found, Reading, Slip, CLOCKS, LEAST};
use super::bring::{bar, late, read, unfit, Brought, Told};
use super::bring_price::{days_of, in_bar, Gone, Pricer, Unpriced, ABOUT};
use crate::ctx::{bad, failed, missing, now_ms, str_of, Fail, Host, Key, Res};
use crate::jobs::Run;

mod candles;

const DAY: i64 = 86_400_000;
const HOUR: i64 = 3_600_000;
const VENUE: &str = "okx";
/// Whether a list that is not OKX's is looked for on Binance too. `false` = Binance is never asked: OKX's own lists are priced as before,
/// and any other is told that it can not be checked, because nothing is said of a venue nobody asked.
const ASKS_BINANCE: bool = true;
/// What [`ASKS_BINANCE`] says, by data folder, so that a test has both.
struct Asks(AtomicBool);
impl Default for Asks { fn default() -> Asks { Asks(AtomicBool::new(ASKS_BINANCE)) } }
fn asks_binance(h: &Host) -> bool { h.state::<Asks>().0.load(Ordering::Relaxed) }
/// The code of the answer in place of Binance's when it is not asked.
const OFF: &str = "off";
/// The largest file and the longest list taken: more is a mistake, or a list to be cut by date.
const MOST_BYTES: usize = 64_000_000;
const MOST_ROWS: usize = 20_000;
/// What is offered: the newest days of the list, 0 = all of it.
const CHOICES: [i64; 3] = [28, 90, 0];
/// Bytes a second a day is expected to be read at (`live.rs`, `past_seconds`), and what a day costs on top: its trades.
const RATE: f64 = 5_000_000.0;
const DAY_S: f64 = 3.0;
/// How far, as a share, OKX's price of a market may be from another venue's before a price is called one it never had.
const SLACK: f64 = 0.003;
/// Why a trade of a day with a book has no price: what the candles say of it. A figure is never made from a guess at the moment.
const INSIDE: &str = "Opened inside its bar";
const NEVER: &str = "A price its bar never had";
const NO_BAR: &str = "No candle for its bar";
/// The reason of its exit is no word `reason.rs` knows, and its price could be more than one kind of order.
const WORD: &str = "Its reason is not known here";
/// The file says the test closed it by itself, and the price is neither its bar's open nor its close.
const CLOSED: &str = "Closed inside its bar";
/// Its bar opened and closed at its price, and the other exits do not say at which of the two this test sells.
const BOTH: &str = "Open or close: not known";
/// It has its bar's close, and the list does not say whether a stop or a take lay there or the test sold at the close.
const MAYBE: &str = "Level or close: not known";
/// It was sent at the moment one of those may have been, on the same side of the book, and behind it the price is another.
const BESIDE: &str = "Another exit may go first";
/// A stop better than its bar's open: it was moved there within the bar.
const MOVED: &str = "Its stop moved inside its bar";
/// What the book says of a stop or a take that did not fill in its bar. The next trades of the file take the position for
/// closed, so it is not priced later: it is counted, with what the test booked on it.
const UNTOUCHED: &str = "OKX never got to its price";
const UNFILLED: &str = "Reached, not filled";
const PART: &str = "% filled, no more";
/// The book was there and could not hold the order, or had nothing to say at its moment.
const THIN: [&str; 2] = ["Larger than the whole book", "Too thin to close, so no turn"];
const GAP: [&str; 4] = ["The book ends before that", "A hole in the book there", "The book was empty there", "The book is broken there"];
/// Days in a row that could not be read before a check gives up.
const BAD_DAYS: usize = 3;

/// A trade as it is kept. The place in the list is its name everywhere else.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Line { side: i8, t_in: i64, t_out: i64, inp: f64, out: f64, q: f64, why: String, fee: f64, fund: f64, net: f64, stop: Option<f64>, take: Option<f64> }

impl Line {
    fn of(t: &Trade) -> Line {
        Line { side: t.side, t_in: t.t_in, t_out: t.t_out, inp: t.inp, out: t.out, q: t.q, why: t.why.clone(), fee: t.fee, fund: t.fund, net: t.net, stop: t.stop, take: t.take }
    }
    /// On OKX's clock and in OKX's coins: a file that counts in thousands of a coin has a thousandth of the size.
    fn laid(&self, offset: i64, scale: f64) -> Trade {
        let (inp, out, q) = (self.inp / scale, self.out / scale, self.q * scale);
        Trade { side: self.side, i: 0, j: 0, t_in: self.t_in - offset, t_out: self.t_out - offset, inp, out, q, why: self.why.clone(), gross: self.side as f64 * q * (out - inp),
            fee: self.fee, fund: self.fund, net: self.net, stop: self.stop.map(|x| x / scale), take: self.take.map(|x| x / scale) }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct List { markets: Vec<Lot> }
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Lot { symbol: Option<String>, trades: Vec<Line> }

/// One trade's price: `i` is its place in the market's list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Got { i: usize, net: f64, delay: f64, stop: f64, book: f64, entry: f64, exit: f64, t_exit: i64,
    /// How far a second moves it, as a share of its size, and whether it was priced on the full file.
    second: f64, full: bool,
    /// The version of Truefill that priced it: a list is priced in several goes, and an update can come between two.
    made_by: String }

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Head {
    id: String,
    name: String,
    at: i64,
    from: Option<String>,
    step: Option<i64>,
    zoned: bool,
    fee: Option<f64>,
    /// How the file's fees and profits were read, when its own words would say something else.
    #[serde(default)]
    note: Option<String>,
    rows: usize,
    open: usize,
    skipped: usize,
    first_bad: Option<(usize, String)>,
    markets: Vec<(Option<String>, usize)>,
    /// Which of the markets, the market on OKX and who said so (`file`, `name` = the file's name, `you`).
    market: usize,
    okx: Option<String>,
    okx_by: Option<String>,
    scale: f64,
    /// Minutes the file's clock is ahead of UTC.
    zone: i64,
    /// Who said so: `prices` = found on the candles, `you`. `None` = nobody yet, and it is read as UTC.
    #[serde(default)]
    zone_by: Option<String>,
    /// Which venue's candles the test was made of, once it was looked for.
    #[serde(default)]
    source: Option<Found>,
    /// The person's answer when every entry is the same distance from its bar's price: their test added that as slippage.
    #[serde(default)]
    slip: Option<bool>,
    /// The exits carry that slippage too.
    #[serde(default)]
    slip_out: Option<bool>,
    #[serde(default)]
    got: Vec<Got>,
    /// Trades the book can not speak for, and why.
    #[serde(default)]
    none: Vec<(usize, String)>,
    /// Trades at a price their bar never had.
    #[serde(default)]
    never: Vec<usize>,
    /// Exits the candles showed to be a `Stop` or a `Take`, where the file does not say so, or an order at its bar's `Open` or
    /// `Close` where the list's others are at the other end.
    #[serde(default)]
    exits: Vec<(usize, String)>,
    /// Trades without a price that may have left at the open or the close of a bar, and the moment.
    #[serde(default)]
    unsure: Vec<(usize, i64)>,
    /// Trades without a price whose exit is not known to be an order where this test's own orders fill ([`loosen`]).
    #[serde(default)]
    loose: Vec<usize>,
}

/// What OKX has for a list: the light file of a day, or the full one where there is no light one.
struct Look { days: BTreeMap<i64, (BookDay, bool)>, known: usize, odd: usize }

#[derive(Default)]
struct Seen(Mutex<HashMap<String, (i64, Arc<Look>)>>);
/// One change to a list at a time.
#[derive(Default)]
struct Turn(Mutex<()>);

pub fn call(h: &Arc<Host>, verb: &str, a: &Value) -> Res {
    match verb {
        "read" => take(h, a),
        "view" => view(h, &head(h, a)?),
        "list" => Ok(list(h)),
        "set" => set(h, a),
        "plan" => plan(h, a),
        "start" => start(h, a),
        "remove" => remove(h, a),
        "tests" => which(h, a),
        "beside" => lay(h, a),
        "candles" => candles::call(h, a),
        _ => super::unknown("bring", verb),
    }
}

// ---- the files

fn id_of(a: &Value) -> Result<&str, Fail> {
    let id = str_of(a, "id")?;
    if id.is_empty() || id.len() > 40 || !id.chars().all(|c| c.is_ascii_alphanumeric()) { return Err(bad("There is no such list of trades.")); }
    Ok(id)
}
fn head_file(id: &str) -> String { format!("brought/{id}.json") }
fn list_file(id: &str) -> String { format!("brought/{id}.list.json") }
fn head(h: &Host, a: &Value) -> Result<Head, Fail> { h.read::<Head>(&head_file(id_of(a)?)).ok_or_else(|| missing(format!("That list of trades is not on {} any more.", crate::ctx::HERE))) }
fn lot(h: &Host, x: &Head) -> Result<Lot, Fail> {
    let mut l = h.read::<List>(&list_file(&x.id)).ok_or_else(|| missing(format!("The trades of that file are not on {} any more. Bring the file again.", crate::ctx::HERE)))?;
    if x.market >= l.markets.len() { return Err(bad("The file has no such market.")); }
    Ok(l.markets.swap_remove(x.market))
}
fn save(h: &Host, x: &Head) -> Result<(), Fail> { h.write(&head_file(&x.id), x) }
fn running(h: &Host) -> Option<Value> {
    h.jobs.list(None).as_array().into_iter().flatten().find(|j| j["state"] == "running" && j["kind"] == "bring").cloned()
}

// ---- which market it is on OKX

/// OKX's name of a market and how many of its coins the file's coin is. `known` holds OKX's markets.
fn on_okx(name: &str, known: &[String]) -> Option<(String, f64)> {
    let name = name.trim();
    if !name.is_ascii() { return None; }
    if known.iter().any(|k| k.eq_ignore_ascii_case(name)) { return Some((name.to_ascii_uppercase(), 1.0)); }
    let pair = name.split(':').next()?.trim_end_matches(".P");
    let mut base = pair.split(['/', '-', '_', ' ', '.']).next()?;
    // written as one word: BTCUSDT
    if base.len() == pair.len() {
        let up = base.to_ascii_uppercase();
        if let Some(n) = ["USDT", "USDC", "BUSD", "PERP", "USD"].iter().filter(|e| up.ends_with(**e)).map(|e| up.len() - e.len()).find(|n| *n > 0) { base = &base[..n]; }
    }
    let has = |b: &str| { let s = format!("{}-USDT-SWAP", b.to_ascii_uppercase()); known.contains(&s).then_some(s) };
    if base.is_empty() { return None; }
    if let Some(s) = has(base) { return Some((s, 1.0)); }
    // a thousand (or a million) of a small coin sold as one: 1000PEPE, kPEPE
    for (lead, n) in [("1000000", 1e6), ("10000", 1e4), ("1000", 1e3), ("1M", 1e6), ("k", 1e3)] {
        if let Some(s) = base.strip_prefix(lead).filter(|b| !b.is_empty()).and_then(has) { return Some((s, n)); }
    }
    None
}

/// A market in the name of a file: one word of it in capitals, or a pair. Two different ones say nothing.
fn in_name(file: &str, known: &[String]) -> Option<(String, f64)> {
    let stem = file.rsplit_once('.').map_or(file, |x| x.0);
    let mut hit: Vec<(String, f64)> = stem.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| w.len() >= 2 && w.chars().any(|c| c.is_ascii_uppercase()) && !w.chars().any(|c| c.is_ascii_lowercase()))
        .filter_map(|w| on_okx(w, known)).collect();
    hit.dedup_by(|a, b| a.0 == b.0);
    if hit.len() == 1 { hit.pop() } else { None }
}

fn okx_markets(h: &Arc<Host>) -> Result<Vec<String>, Fail> { markets_of(h, VENUE) }
pub(super) fn markets_of(h: &Arc<Host>, venue: &str) -> Result<Vec<String>, Fail> {
    let v = super::market::call(h, "list", &json!({ "venue": venue, "max_age": 86_400 }))?;
    Ok(v["markets"].as_array().into_iter().flatten().filter_map(|m| m["symbol"].as_str().map(str::to_string)).collect())
}

/// The market the file names, else the one its name does. Nothing is taken for granted: with neither, the person says it.
fn guess(x: &mut Head, known: &[String]) {
    let named = x.markets[x.market].0.clone();
    let found = match &named { Some(n) => on_okx(n, known).map(|m| (m, "file")), None => in_name(&x.name, known).map(|m| (m, "name")) };
    (x.okx, x.okx_by, x.scale) = match found { Some(((s, n), by)) => (Some(s), Some(by.to_string()), n), None => (None, None, 1.0) };
}

// ---- bring.read, bring.set, bring.list, bring.remove

/// `bring.read {name, text}`: what the file holds, kept under a new `id`.
fn take(h: &Arc<Host>, a: &Value) -> Res {
    let text = str_of(a, "text")?;
    if text.len() > MOST_BYTES { return Err(bad("That file is larger than 64 MB. Bring a shorter test.")); }
    let b: Brought = read(text).map_err(bad)?;
    if b.rows > MOST_ROWS { return Err(bad(format!("That file holds {} trades and {MOST_ROWS} is the most. Bring a shorter test.", b.rows))); }
    let name: String = a["name"].as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(120).collect();
    let mut x = Head { id: h.id(), name, at: now_ms(), from: b.from.map(str::to_string), step: b.step, zoned: b.zoned, fee: b.fee, note: b.note.clone(), rows: b.rows, open: b.open, skipped: b.skipped,
        first_bad: b.first_bad.clone(), markets: b.markets.iter().map(|m| (m.symbol.clone(), m.trades.len())).collect(), scale: 1.0, ..Head::default() };
    // with no network the file is read all the same, and the market is asked for
    if let Ok(known) = okx_markets(h) { guess(&mut x, &known); }
    let l = List { markets: b.markets.iter().map(|m| Lot { symbol: m.symbol.clone(), trades: m.trades.iter().map(Line::of).collect() }).collect() };
    h.write(&list_file(&x.id), &l)?;
    save(h, &x)?;
    view(h, &x)
}

/// Read a list's times on a clock `z` minutes ahead of UTC. Four-hour bars on a clock seven hours ahead begin at 03:00: the
/// length of a bar shows on the right clock only.
fn on_clock(h: &Host, x: &mut Head, z: i64) -> Result<(), Fail> {
    if x.zoned || x.zone == z { x.zone = z; return Ok(()); }
    let l = h.read::<List>(&list_file(&x.id)).ok_or_else(|| missing(format!("The trades of that file are not on {} any more. Bring the file again.", crate::ctx::HERE)))?;
    x.zone = z;
    x.step = bar(l.markets.iter().flat_map(|m| &m.trades).flat_map(|t| [t.t_in - z * 60_000, t.t_out - z * 60_000]));
    Ok(())
}

/// `bring.set {id, market?, okx?, zone?, slip?}`: which market of the file, which market on OKX, how many minutes its clock is
/// ahead of UTC, whether the test added the slippage its prices show. Prices found under another answer are dropped.
fn set(h: &Arc<Host>, a: &Value) -> Res {
    let turn = h.state::<Turn>();
    let _one = turn.0.lock().unwrap_or_else(|e| e.into_inner());
    let mut x = head(h, a)?;
    if running(h).is_some_and(|j| j["about"]["id"] == x.id.as_str()) { return Err(bad("These trades are being checked. Stop that first.")); }
    let was = (x.market, x.okx.clone(), x.scale, x.zone);
    if let Some(m) = a["market"].as_u64() {
        if m as usize >= x.markets.len() { return Err(bad("The file has no such market.")); }
        if m as usize != x.market { x.market = m as usize; let known = okx_markets(h)?; guess(&mut x, &known); }
    }
    if let Some(s) = a["okx"].as_str() {
        let known = okx_markets(h)?;
        if !known.iter().any(|k| k == s) { return Err(bad(format!("OKX has no perpetual market named {s}."))); }
        // 1000PEPE of the file stays a thousand PEPE when PEPE is what was picked
        let n = x.markets[x.market].0.as_deref().and_then(|n| on_okx(n, &known)).filter(|m| m.0 == s).map_or(1.0, |m| m.1);
        (x.okx, x.okx_by, x.scale) = (Some(s.to_string()), Some("you".into()), n);
    }
    if let Some(z) = a["zone"].as_i64() {
        if !(-14 * 60..=14 * 60).contains(&z) { return Err(bad("A clock is at most 14 hours from UTC.")); }
        x.zone_by = Some("you".into());
        on_clock(h, &mut x, z)?;
    }
    // a clock the prices told is told anew by another market's
    if (was.0, &was.1) != (x.market, &x.okx) && x.zone_by.as_deref() == Some("prices") { x.zone_by = None; }
    let moved = was != (x.market, x.okx.clone(), x.scale, x.zone) || a["zone"].is_i64();
    if moved { (x.source, x.slip) = (None, None); }
    let said = a["slip"].as_bool().filter(|_| matches!(x.source, Some(Found::Off(..))));
    if said.is_some() { x.slip = said; }
    if moved || said.is_some() { (x.got, x.none, x.never, x.exits, x.unsure, x.loose, x.slip_out) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), None); }
    save(h, &x)?;
    view(h, &x)
}

fn heads(h: &Host) -> Vec<Head> {
    let mut v: Vec<Head> = std::fs::read_dir(h.path("brought")).into_iter().flatten().flatten().filter_map(|e| {
        let n = e.file_name().to_string_lossy().into_owned();
        let id = n.strip_suffix(".json").filter(|n| !n.contains('.'))?.to_string();
        h.read::<Head>(&head_file(&id))
    }).collect();
    v.sort_by_key(|x| -x.at);
    v
}

/// The lists brought so far, newest first, with what a real fill left of each.
fn list(h: &Host) -> Value {
    json!({ "job": running(h), "lists": heads(h).iter().map(|x| {
        let (net, mine) = (x.got.iter().map(|g| g.net).sum::<f64>(), x.markets.get(x.market).map_or(0, |m| m.1));
        json!({ "id": x.id, "name": x.name, "at": x.at, "from": x.from, "okx": x.okx, "trades": mine, "priced": x.got.len(), "net": net })
    }).collect::<Vec<_>>() })
}

fn remove(h: &Arc<Host>, a: &Value) -> Res {
    let id = id_of(a)?;
    if running(h).is_some_and(|j| j["about"]["id"] == id) { return Err(bad("These trades are being checked. Stop that first.")); }
    for f in [head_file(id), list_file(id)] { match std::fs::remove_file(h.path(&f)) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()), _ => {} } }
    Ok(list(h))
}

// ---- what a screen shows

fn view(h: &Host, x: &Head) -> Res {
    let l = lot(h, x)?;
    let t = &l.trades;
    let off = x.zone * 60_000;
    let (t0, t1) = (t.iter().map(|t| t.t_in).min().unwrap_or(0) - off, t.iter().map(|t| t.t_out).max().unwrap_or(0) - off);
    let row = |i: usize| t.get(i).map(|t| json!({ "i": i, "t": t.t_in - off, "side": t.side, "why": t.why, "net": t.net, "never": x.never.contains(&i) }));
    let mut rows: Vec<Value> = Vec::new();
    let (mut mine, mut net, mut delay, mut stop, mut book, mut about, mut full) = (0.0, 0.0, 0.0, 0.0, 0.0, 0usize, 0usize);
    for g in &x.got {
        let Some(mut r) = row(g.i) else { continue };
        let wild = !g.full && g.second > ABOUT;
        mine += t[g.i].net; net += g.net; delay += g.delay; stop += g.stop; book += g.book; about += wild as usize; full += g.full as usize;
        (r["true"], r["about"], r["full"]) = (json!(g.net), json!(wild), json!(g.full));
        rows.push(r);
    }
    for (i, why) in &x.none { if let Some(mut r) = row(*i) { r["none"] = json!(why); rows.push(r); } }
    rows.sort_by_key(|r| (r["t"].as_i64(), r["i"].as_u64()));
    let why = |w: &str| x.none.iter().filter(|n| n.1 == w).count();
    let short = |w: &str| w == UNTOUCHED || w == UNFILLED || w.ends_with(PART);
    // the words themselves, the most used first
    let mut words: Vec<(&str, usize)> = Vec::new();
    for t in x.none.iter().filter(|n| n.1 == WORD).filter_map(|n| t.get(n.0)) { match words.iter_mut().find(|w| w.0 == t.why) { Some(w) => w.1 += 1, None => words.push((&t.why, 1)) } }
    words.sort_by_key(|w| std::cmp::Reverse(w.1));
    // a stop or a take only its price tells: the file gives no reason ("Close" here, `bring.rs`)
    let by_price = x.exits.iter().any(|e| matches!(e.1.as_str(), "Stop" | "Take") && t.get(e.0).is_some_and(|t| t.why == "Close"));
    // looked at here and not when the file was read: a list kept by an older version was not looked at then
    let unfit = unfit(&t.iter().map(|t| Told { gross: t.side as f64 * t.q * (t.out - t.inp) - t.fund, net: t.net, fee: x.fee.map(|_| t.fee), turned: t.q * (t.inp + t.out) }).collect::<Vec<_>>());
    let made_by: BTreeSet<&str> = x.got.iter().map(|g| g.made_by.as_str()).collect();
    let result = (!rows.is_empty()).then(|| json!({
        "made_by": made_by, "inside": why(INSIDE), "no_bar": why(NO_BAR), "never": why(NEVER), "closed": why(CLOSED), "moved": why(MOVED), "both": why(BOTH), "maybe": why(MAYBE), "beside": why(BESIDE), "unknown": why(WORD), "words": words,
        "untouched": why(UNTOUCHED), "unfilled": why(UNFILLED), "part": x.none.iter().filter(|n| n.1.ends_with(PART)).count(),
        "thin": THIN.iter().map(|w| why(w)).sum::<usize>(), "gap": GAP.iter().map(|w| why(w)).sum::<usize>(),
        "short": x.none.iter().filter(|n| short(&n.1)).filter_map(|n| t.get(n.0)).map(|t| t.net).sum::<f64>(),
        "priced": x.got.len(), "none": x.none.len(), "left": t.len().saturating_sub(x.got.len() + x.none.len()), "mine": mine, "net": net, "kept": (mine > 0.0 && unfit.is_none()).then(|| net / mine),
        "book": book, "delay": delay, "stop": stop, "about": about, "full": full, "by_price": by_price, "delay_ms": super::fill::delays(VENUE).0, "rows": rows,
        "from": rows.iter().filter(|r| r["none"].is_null()).filter_map(|r| r["t"].as_i64()).min(), "to": rows.iter().filter(|r| r["none"].is_null()).filter_map(|r| r["t"].as_i64()).max(),
    }));
    Ok(json!({
        "id": x.id, "name": x.name, "at": x.at, "from": x.from, "step": x.step, "zoned": x.zoned, "zone": x.zone, "zone_by": x.zone_by, "fee": x.fee, "note": x.note, "unfit": unfit,
        // the real fill has the funding of the list and no other. A report of ours has what its test was charged, and that can be nothing
        "funded": x.from.as_deref() == Some("Truefill") || t.iter().any(|t| t.fund != 0.0), "rows": x.rows, "open": x.open, "skipped": x.skipped,
        "first_bad": x.first_bad.as_ref().map(|(n, why)| json!({ "line": (*n > 0).then_some(*n), "why": why })),
        "markets": x.markets.iter().map(|(s, n)| json!({ "symbol": s, "trades": n })).collect::<Vec<_>>(), "market": x.market, "okx": x.okx, "okx_by": x.okx_by, "scale": x.scale,
        "trades": t.len(), "net": t.iter().map(|t| t.net).sum::<f64>(), "t0": t0, "t1": t1, "result": result,
        "source": reading(x).map(|r| json!({ "venue": name_of(&r.venue), "at_close": r.at_close })), "asks": asks(x), "slip": x.slip, "shut": shut(h, x),
        "job": running(h).filter(|j| j["about"]["id"] == x.id.as_str()).map(|j| j["id"].clone()),
    }))
}

// ---- bring.tests, bring.beside: the list beside a saved test of Truefill (#952)

/// Rows of the comparison a screen gets, at most: some before the first that differs, the rest after it.
const ROWS_BEFORE: usize = 200;
const ROWS: usize = 1000;
/// Bars drawn before and after the bar that differs.
const BARS: (usize, usize) = (30, 24);

/// The coin of a list, for a sentence and to find its tests. `None`: the file names no market and nobody picked one.
fn coin_in(x: &Head, l: &Lot) -> Option<String> {
    let name = x.okx.as_deref().or(l.symbol.as_deref())?;
    let pair = name.split(':').next()?.trim_end_matches(".P").replace('/', "-");
    Some(super::tell::coin(&pair).to_ascii_uppercase()).filter(|c| !c.is_empty())
}
fn coin_of_test(k: &Value) -> Option<String> { k["symbol"].as_str().map(|s| super::tell::coin(s.split_once(':').map_or(s, |x| x.1)).to_ascii_uppercase()) }

/// `bring.tests {id}`: the saved tests on the list's coin that ran on days it has trades on, newest first.
fn which(h: &Host, a: &Value) -> Res {
    let x = head(h, a)?;
    let l = lot(h, &x)?;
    let (coin, t) = (coin_in(&x, &l), laid(&x, &l));
    let (from, to) = (t.iter().map(|t| t.t_in).min().unwrap_or(0), t.iter().map(|t| t.t_out).max().unwrap_or(0));
    let all = super::test::lines(h);
    let n = all.len();
    let fit: Vec<Value> = all.into_iter().filter(|t| coin.is_none() || coin_of_test(&t["market"]) == coin).filter(|t| t["t0"].as_i64().is_none_or(|x| x <= to) && t["t1"].as_i64().is_none_or(|x| x >= from)).collect();
    Ok(json!({ "coin": coin, "from": from, "to": to, "other": n - fit.len(), "tests": fit }))
}

fn part(d: &Did) -> Value {
    match d {
        Did::Opened(m) => json!({ "did": "open", "side": m.side, "price": m.price, "net": m.net, "end": m.end }),
        Did::Closed { side, why } => json!({ "did": "closed", "side": side, "why": why }),
        Did::Held { side, since } => json!({ "did": "held", "side": side, "since": since }),
        Did::Nothing => json!({ "did": "none" }),
    }
}

/// `bring.beside {id, test}`: the list beside a saved test, trade by trade. Its prices are the file's own, on its own venue.
fn lay(h: &Arc<Host>, a: &Value) -> Res {
    let x = head(h, a)?;
    let l = lot(h, &x)?;
    let t = super::test::saved(h, &a["test"])?;
    let key: Key = serde_json::from_value(t["market"].clone()).map_err(|_| failed("This test does not say which market it ran on."))?;
    let (coin, other) = (coin_in(&x, &l), coin_of_test(&t["market"]));
    if let (Some(a), Some(b)) = (&coin, &other) { if a != b { return Err(bad(format!("The file's trades are on {a} and this test ran on {b}."))); } }
    let (Some(bar), Some(t0), Some(t1)) = (step_ms(&key.tf), t["t0"].as_i64(), t["t1"].as_i64()) else { return Err(failed("This test does not say which bars it ran on. Run it again.")) };
    let (grid, span, whole) = (Grid { start: t0, bar }, (t0, t1), x.step.is_none());
    let mut mine = laid(&x, &l);
    for (t, was) in mine.iter_mut().zip(&l.trades) { (t.inp, t.out, t.q) = (was.inp, was.out, was.q); }
    if !whole && !beside::stands(&mine, grid, x.zone) {
        return Err(bad(format!("The file's trades open between the bars of this test, which are {} long. Test the bot on the bars the file was made on.", length(bar))));
    }
    let theirs: Vec<Trade> = t["all"]["trades"].as_array().into_iter().flatten().filter_map(super::fill::trade).collect();
    let (a, b) = (beside::moves(&mine, 0, grid, whole), beside::moves(&theirs, 0, grid, false));
    let r = beside::beside(&a, &b, span, grid);

    // the clock before the bot. The file or its prices may have told it already
    let known = x.zoned || own(&x) || reading(&x).is_some();
    let look = if r.from > r.to { Clock::Fits } else { beside::clock(&mine, &b, span, grid, whole, x.zone) };
    let off = if let Clock::Off(by) = look { Some(json!({ "ms": by, "zone": x.zone + by / 60_000, "bar": by.abs() == bar, "same": beside::beside(&beside::moves(&mine, by, grid, whole), &b, span, grid).same })) } else { None };
    let turned = r.first.filter(|_| off.is_none()).and_then(|k| beside::turned(&a, &b, r.rows[k].t, r.to));

    // the bar to look at: the first that differs, or the last one the two share
    let at = r.first.or(r.rows.len().checked_sub(1)).map(|k| r.rows[k].t);
    let candles = at.and_then(|at| {
        let d = h.data(&key).ok()?;
        let k = d.t.partition_point(|t| *t <= at).checked_sub(1).filter(|k| at < d.t[*k] + bar)?;
        let (i, j) = (k.saturating_sub(BARS.0), (k + BARS.1 + 1).min(d.n));
        Some(json!({ "at": k - i, "t": &d.t[i..j], "o": &d.o[i..j], "h": &d.h[i..j], "l": &d.l[i..j], "c": &d.c[i..j] }))
    });
    // the same bar in Replay, which counts from the first bar the test had
    let replay = at.map(|at| t["i0"].as_u64().unwrap_or(0) + t["times"].as_array().into_iter().flatten().filter_map(Value::as_i64).filter(|x| *x <= at).count().saturating_sub(1) as u64);

    let skip = r.first.unwrap_or(0).saturating_sub(ROWS_BEFORE);
    let rows: Vec<Value> = r.rows.iter().skip(skip).take(ROWS).map(|r| json!({ "t": r.t, "same": r.same, "a": part(&r.a), "b": part(&r.b), "next": [r.next.0, r.next.1] })).collect();
    let sum = |v: &[Move]| { let v = v.iter().filter(|m| m.t >= r.from && m.t <= r.to); let f = v.fold((0usize, 0.0, 0.0, 0.0), |s, m| (s.0 + 1, s.1 + m.net, s.2 + m.fee, s.3 + m.fund)); json!({ "n": f.0, "net": f.1, "fee": f.2, "fund": f.3 }) };
    Ok(json!({
        "id": x.id, "name": x.name, "from": x.from, "test": t["id"], "bot": t["bot"]["name"], "file": t["bot"]["file"], "market": key, "coin": other, "named": coin.is_some(),
        "zone": x.zone, "known": known, "checked": !(x.got.is_empty() && x.none.is_empty()), "off": off, "none": look == Clock::None, "turned": turned,
        "t0": r.from, "t1": r.to, "same": r.same, "closed": r.closed, "first": r.first.map(|k| k - skip), "before": skip, "after": r.rows.len().saturating_sub(skip + rows.len()), "rows": rows,
        "a": sum(&a), "b": sum(&b), "fees": x.fee.is_some(), "left": [r.left.0, r.left.1],
        // a list that stands on longer bars than the test's is another test: said beside the clock
        "bars": x.step.filter(|s| *s > bar && a.len() >= LEAST), "bar": bar, "candles": candles, "replay": replay,
    }))
}

/// "1 hour", "15 minutes", "1 day": the length of a bar in a sentence.
fn length(ms: i64) -> String {
    let (n, word) = if ms % DAY == 0 { (ms / DAY, "day") } else if ms % HOUR == 0 { (ms / HOUR, "hour") } else { (ms / 60_000, "minute") };
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

// ---- bring.plan: which days OKX has, and what they weigh

/// The bar a stop's price is looked for in: the file's, a minute when its times stand on no bar.
fn step_of(x: &Head) -> i64 { x.step.unwrap_or(60_000) }

/// The trades as the check gets them. It gives an exit called "End" a bar more, as the engine names it; every time here is the
/// moment itself, whatever the file calls its exit.
fn to_price(x: &Head, l: &Lot) -> Vec<Trade> {
    let mut t = laid(x, l);
    for t in t.iter_mut().filter(|t| t.why == "End") { t.why = "Close".into(); }
    t
}

fn laid(x: &Head, l: &Lot) -> Vec<Trade> {
    let mut t: Vec<Trade> = l.trades.iter().map(|t| t.laid(x.zone * 60_000, x.scale)).collect();
    let (named, step): (Vec<i64>, i64) = (t.iter().map(|t| t.t_out).collect(), step_of(x));
    for (i, how) in &x.exits { if matches!(how.as_str(), "Stop" | "Take") { if let Some(t) = t.get_mut(*i) { t.why = how.clone(); } } }
    if reading(x).is_some_and(|r| r.at_close) { late(&mut t, step); }
    for (i, how) in &x.exits { if let Some(t) = t.get_mut(*i) { t.t_out = (named[*i] + if how == "Close" { step } else { 0 }).max(t.t_in); } }
    // the end of a test closes what is open at its last bar's close, and names the bar by its start
    if own(x) { for t in t.iter_mut().filter(|t| t.why == "End") { t.t_out += step; } }
    // a stop waits at its price, not at the one the test's slippage made of it
    if let (Some(r), Some(s), Some(true)) = (reading(x), slip_of(x), x.slip_out) { for t in t.iter_mut().filter(|t| matches!(t.why.as_str(), "Stop" | "Liquidated")) { t.out = bare_price(t.out, -t.side, Some(s), r.unit); } }
    t
}

// ---- which venue's candles the test was made of

/// How the list's entries are read, when a venue was found.
fn reading(x: &Head) -> Option<&Reading> { match x.source.as_ref()? { Found::Yes(r) | Found::Off(r, _) | Found::Mixed(r) => Some(r), _ => None } }
/// The slippage the person said their test added.
fn slip_of(x: &Head) -> Option<Slip> { match (&x.source, x.slip) { (Some(Found::Off(_, s)), Some(true)) => Some(*s), _ => None } }
fn name_of(venue: &str) -> &str { match venue { "okx" => "OKX", "binance" => "Binance", v => v } }

/// What only the person knows: whether the distance every entry is worse by is a slippage of their test.
fn asks(x: &Head) -> Option<Value> {
    let (Some(Found::Off(r, s)), None) = (&x.source, x.slip) else { return None };
    let (steps, share) = match s { Slip::Steps(n) => (Some(*n), None), Slip::Share(s) => (None, Some(*s)) };
    Some(json!({ "steps": steps, "share": share, "at_close": r.at_close }))
}

/// Why nothing of a list can be priced, when that is so. Times that stand on no bar are moments, and need no candle.
fn shut(h: &Host, x: &Head) -> Option<String> {
    if own(x) || x.step.is_none() { return None; }
    // only the clock somebody named was tried, so that one can be the reason
    let named = x.zoned || x.zone_by.as_deref() == Some("you");
    match x.source.as_ref()? {
        Found::Off(..) if x.slip == Some(false) => Some("Then these orders filled inside their bars, at moments the file does not give. Nothing can be checked, and no figure is guessed.".into()),
        Found::Yes(_) | Found::Off(..) => None,
        Found::Mixed(r) => Some(format!("The prices are {}'s, but more than 1 entry in 20 filled inside its bar, by a stop or limit order. The file does not say when, so nothing can be checked.", name_of(&r.venue))),
        Found::Few => Some("It takes at least 8 separate entries to tell which venue a test was made on.".into()),
        Found::No if !asks_binance(h) => Some(format!("Too few entries match the prices of OKX perpetuals exactly. Look at the market{} first. Binance is not available in this version, so a test made there can't be checked. No figure is guessed.", if named { " and the clock" } else { "" })),
        Found::No => Some(format!("Too few entries match the prices of OKX or Binance perpetuals exactly. The test ran on another venue or market{}, or its bot enters by stops or limits. No figure is guessed.", if named { ", its times are on another clock" } else { "" })),
    }
}

/// A market whose candles are read, how many of OKX's coins one of its is, and how many candles the venue sends at once.
struct Place { venue: &'static str, symbol: String, coins: f64, page: i64 }

/// The coin of a market of OKX on Binance, which sells small ones by the thousand.
fn on_binance(okx: &str, known: &[String]) -> Option<Place> {
    let coin = okx.strip_suffix("-USDT-SWAP")?;
    [("", 1.0), ("1000", 1e3), ("1000000", 1e6), ("1M", 1e6)].iter().map(|(lead, coins)| Place { venue: "binance", symbol: format!("{lead}{coin}USDT"), coins: *coins, page: 1000 }).find(|p| known.contains(&p.symbol))
}

fn place(h: &Arc<Host>, venue: &str, okx: &str) -> Result<Option<Place>, Fail> {
    if venue == VENUE { return Ok(Some(Place { venue: VENUE, symbol: okx.into(), coins: 1.0, page: 300 })); }
    if !asks_binance(h) { return Err(Fail::new(OFF, "Lists made on Binance are not available in this version. What is checked already stays.")); }
    let known = markets_of(h, "binance")?;
    if known.is_empty() { return Err(Fail::new("offline", "Its list of markets could not be read.")); }
    Ok(on_binance(okx, &known))
}

/// A market's candles over some stretches of time (each from a bar's start to its last bar's), near ones in one call (what lies
/// between them costs nothing while it fits the venue's answer), in OKX's coins.
fn around(p: &Place, (tf, ms): (&str, i64), mut near: Vec<(i64, i64)>, stop: &Run) -> Result<Vec<Bar>, Fail> {
    near.sort();
    let mut runs: Vec<(i64, i64)> = Vec::new();
    for (a, b) in near { match runs.last_mut() { Some(r) if a <= r.1 + p.page * ms / 2 => r.1 = r.1.max(b), _ => runs.push((a, b)) } }
    let mut out = Vec::new();
    for (a, b) in runs { if stop.cancelled() { return Err(Fail::new("cancelled", "Stopped.")); } out.extend(candles(p.venue, &p.symbol, tf, a - a.rem_euclid(ms), b.min(now_ms()))?); }
    if p.coins != 1.0 { for b in &mut out { (b.o, b.h, b.l, b.c) = (b.o / p.coins, b.h / p.coins, b.l / p.coins, b.c / p.coins); } }
    Ok(out)
}

/// The newest trades that say where a list comes from, and how many of them find its clock first. From 20 on the right venue was
/// named every time (`bring/source.rs`). Binance is asked twice a second at most, and trades weeks apart are a question each.
const TRACED: usize = 32;
const TIMED: usize = 12;

/// How long OKX's published book may say nothing before that is a hole. A live recording has 5 seconds, because a lost
/// connection looks like that; a file of the venue is only silent while nothing changes. The less a coin is
/// traded, the longer its book is silent without anything missing. A coin with some trading stays well under this; one that is
/// hardly traded at all can be silent for longer, and then the silence counts as a hole and its trades get no price.
const SILENT: i64 = 30_000;

fn no_binance(e: Fail) -> Fail { Fail::new(e.code, format!("OKX's prices alone do not tell where this list was made, and Binance could not be asked. {}", e.message)) }

/// Find the venue a list was made on, and the clock it was written in when nobody has said it, or keep that neither was found.
fn traced(h: &Arc<Host>, x: Head, job: &Run) -> Result<Head, Fail> {
    if own(&x) || x.source.is_some() { return Ok(x); }
    let (Some(symbol), Some(step)) = (x.okx.clone(), x.step) else { return Ok(x) };
    let Some((tf, ms)) = frame(step, 4 * HOUR) else { return Ok(x) };
    let mut t: Vec<Trade> = lot(h, &x)?.trades.iter().map(|t| t.laid(0, x.scale)).collect();
    t.sort_by_key(|t| std::cmp::Reverse(t.t_in));
    let t = entries(&t);
    let look = |n: usize, zone: Option<i64>, venues: &[&'static str]| -> Result<Found, Fail> {
        let t = &t[..n.min(t.len())];
        // the bar's length on its own clock: four-hour bars on UTC+7 stand on whole hours only
        let zones: &[i64] = zone.as_ref().map_or(&CLOCKS, std::slice::from_ref);
        let long = zones.iter().filter_map(|z| bar(t.iter().flat_map(|t| [t.t_in - z * 60_000, t.t_out - z * 60_000]))).max().unwrap_or(step).max(step);
        let (first, last) = (zones.iter().max().unwrap_or(&0) * 60_000, zones.iter().min().unwrap_or(&0) * 60_000);
        let near: Vec<(i64, i64)> = t.iter().map(|t| (t.t_in - first, t.t_in - last + long - ms)).collect();
        let (near, symbol) = (&near, &symbol);
        let got: Vec<_> = std::thread::scope(|s| {
            let each: Vec<_> = venues.iter().map(|v| s.spawn(move || place(h, v, symbol).and_then(|p| p.map(|p| around(&p, (tf, ms), near.clone(), job)).transpose()))).collect();
            each.into_iter().map(|j| j.join().unwrap_or_else(|_| Err(failed("The candles could not be read.")))).collect()
        });
        let (mut all, mut away) = (Vec::new(), None);
        for (venue, got) in venues.iter().copied().zip(got) {
            match got {
                Ok(Some(bars)) => all.push(Candles { venue, base: ms, bars }),
                Ok(None) => {}
                Err(e) if venue == VENUE || e.code == "cancelled" => return Err(e),
                Err(e) => away = Some(e),
            }
        }
        match (find(t, &all, zone, None), away) {
            // OKX's own list needs no other venue. Anything else would be said of a venue nobody asked
            (f @ Found::Yes(_), _) | (f, None) => Ok(f),
            (_, Some(e)) if e.code == OFF => Ok(Found::No),
            (_, Some(e)) => Err(no_binance(e)),
        }
    };
    let clock = if x.zoned || x.zone_by.as_deref() == Some("you") { Some(x.zone) } else { None };
    let both = [VENUE, "binance"];
    // the clock first, over a day of candles around each trade: Binance sends many at once, OKX is asked when it is not its list
    let (mut zone, mut away) = (clock, None);
    if zone.is_none() {
        for v in [&both[1..], &both[..1]] {
            match look(TIMED, None, v) {
                Ok(Found::Yes(r) | Found::Off(r, _) | Found::Mixed(r)) => { zone = Some(r.zone); break; }
                Ok(_) => {}
                Err(e) if v[0] == VENUE || e.code == "cancelled" => return Err(e),
                Err(e) => away = Some(e),
            }
        }
    }
    let found = match (zone, away) {
        (Some(z), _) => look(TRACED, Some(z), &both)?,
        _ if t.len() < LEAST => Found::Few,
        (None, Some(e)) if e.code != OFF => return Err(no_binance(e)),
        (None, _) => Found::No,
    };
    // the person may have chosen while the candles came
    let turn = h.state::<Turn>();
    let _one = turn.0.lock().unwrap_or_else(|e| e.into_inner());
    let mut now = head(h, &json!({ "id": x.id }))?;
    if (now.market, &now.okx, now.zone, &now.zone_by, &now.source) != (x.market, &x.okx, x.zone, &x.zone_by, &x.source) { return Ok(now); }
    if let Found::Yes(r) | Found::Off(r, _) | Found::Mixed(r) = &found {
        if clock.is_none() { on_clock(h, &mut now, r.zone)?; now.zone_by = Some("prices".into()); }
        if r.at_close { now.step = Some(r.step); }
    }
    // where only OKX was asked, "not found" is not kept: a version that asks Binance too looks again
    let keep = asks_binance(h) || !matches!(found, Found::No);
    now.source = Some(found);
    if keep { save(h, &now)?; }
    Ok(now)
}

/// The report of a test of ours: every order of a bot is at the next bar's open, and the reason of an exit is the engine's.
fn own(x: &Head) -> bool { x.from.as_deref() == Some("Truefill") }

fn candles(venue: &str, symbol: &str, tf: &str, from: i64, to: i64) -> Result<Vec<Bar>, Fail> {
    let v = truefill_data::venue(venue).ok_or_else(|| failed("That venue is not here."))?;
    let mut out = Vec::new();
    v.candles(symbol, tf, from, to, &mut |b| { out.extend_from_slice(b); true })?;
    out.sort_by_key(|b| b.t);
    out.dedup_by_key(|b| b.t);
    Ok(out)
}

fn look(h: &Arc<Host>, x: &Head, trades: &[Trade]) -> Result<Arc<Look>, Fail> {
    let symbol = x.okx.as_deref().ok_or_else(|| bad("Pick the market these trades were on first."))?;
    let key = format!("{} {} {symbol} {}", x.id, x.market, x.zone);
    let seen = h.state::<Seen>();
    if let Some((at, l)) = seen.0.lock().unwrap_or_else(|e| e.into_inner()).get(&key) { if now_ms() - at < 10 * 60_000 { return Ok(l.clone()); } }
    let day = |t: i64| t - t.rem_euclid(DAY);
    let step = step_of(x);
    let (first, last) = (trades.iter().map(|t| day(t.t_in)).min().unwrap_or(0), trades.iter().map(|t| day(t.t_out + step)).max().unwrap_or(0));
    let last = last.min(day(now_ms()));
    let mut days: BTreeMap<i64, (BookDay, bool)> = truefill_data::light_days(VENUE, symbol, first, last)?.into_iter().map(|d| (d.day, (d, true))).collect();
    // before the light file there is the full one
    let from = days.keys().next().copied().unwrap_or(last + DAY);
    if first < from { for d in truefill_data::book_days(VENUE, symbol, first, from - DAY)? { days.entry(d.day).or_insert((d, false)); } }
    // the market's own daily range: a list of another market, or of a clock days off, is known by it before a byte is read
    let bars = candles(VENUE, symbol, "1d", first, last)?;
    let (mut known, mut odd) = (0, 0);
    for t in trades {
        let Ok(k) = bars.binary_search_by_key(&day(t.t_in), |b| b.t) else { continue };
        known += 1;
        odd += (t.inp < bars[k].l * (1.0 - SLACK) || t.inp > bars[k].h * (1.0 + SLACK)) as usize;
    }
    let l = Arc::new(Look { days, known, odd });
    seen.0.lock().unwrap_or_else(|e| e.into_inner()).insert(key, (now_ms(), l.clone()));
    Ok(l)
}

/// The trades of the newest `n` days of the list (0 = all) whose days OKX has all of.
fn chosen(trades: &[Trade], step: i64, days: &BTreeMap<i64, (BookDay, bool)>, n: i64) -> Vec<usize> {
    let have: Vec<usize> = (0..trades.len()).filter(|i| days_of(&trades[*i], step).iter().all(|d| days.contains_key(d))).collect();
    if n == 0 { return have; }
    let Some(newest) = have.iter().map(|i| trades[*i].t_in).max() else { return have };
    let from = newest - newest.rem_euclid(DAY) - (n - 1) * DAY;
    have.into_iter().filter(|i| trades[*i].t_in >= from).collect()
}

/// The days those trades need and their size.
fn weight(trades: &[Trade], step: i64, days: &BTreeMap<i64, (BookDay, bool)>, which: &[usize]) -> (usize, u64) {
    let mut need: Vec<i64> = which.iter().flat_map(|i| days_of(&trades[*i], step)).collect();
    need.sort();
    need.dedup();
    (need.len(), need.iter().filter_map(|d| days.get(d)).map(|d| d.0.bytes).sum())
}

fn seconds(days: usize, bytes: u64) -> f64 { days as f64 * DAY_S + bytes as f64 / RATE }

fn offers(x: &Head, trades: &[Trade], l: &Look) -> Value {
    let step = step_of(x);
    let done = |i: &usize| x.got.iter().any(|g| g.i == *i) || x.none.iter().any(|n| n.0 == *i);
    let mut out: Vec<Value> = Vec::new();
    let mut before = usize::MAX;
    for n in CHOICES {
        let all = chosen(trades, step, &l.days, n);
        // a shorter list than the offer is one offer: all of it
        if n != 0 && all.len() == chosen(trades, step, &l.days, 0).len() { continue; }
        if all.is_empty() || all.len() == before { continue; }
        before = all.len();
        let left: Vec<usize> = all.iter().copied().filter(|i| !done(i)).collect();
        let (days, bytes) = weight(trades, step, &l.days, &left);
        out.push(json!({ "days": n, "trades": all.len(), "left": left.len(), "files": days, "bytes": bytes, "seconds": seconds(days, bytes) }));
    }
    let have = chosen(trades, step, &l.days, 0).len();
    json!({ "id": x.id, "choices": out, "trades": trades.len(), "none": trades.len() - have, "full": l.days.values().filter(|d| !d.1).count(), "known": l.known, "odd": l.odd })
}

/// `bring.plan {id}`: a job, because OKX is asked. Its result is what can be checked and what it takes.
fn plan(h: &Arc<Host>, a: &Value) -> Res {
    let x = head(h, a)?;
    if x.okx.is_none() { return Err(bad("Pick the market these trades were on first.")); }
    let id = h.jobs.start(h, "bring_plan", json!({ "id": x.id }), move |h, job| {
        job.progress(json!({ "phase": "source" }));
        let x = traced(h, x, job)?;
        let trades = to_price(&x, &lot(h, &x)?);
        // OKX names ten days at a time: a list of a year takes 20 seconds
        job.progress(json!({ "phase": "days" }));
        let l = look(h, &x, &trades)?;
        let mut o = offers(&x, &trades, &l);
        // what the candles told: the clock and the venue
        o["view"] = view(h, &x)?;
        Ok(o)
    });
    Ok(json!({ "job": id }))
}

// ---- bring.start: the days, one after the other

fn sentence(u: Unpriced) -> String {
    match u {
        Unpriced::NoBook => "No book for that day",
        Unpriced::Beside => BESIDE,
        Unpriced::Failed(FillError::Outside, _) => GAP[0],
        Unpriced::Failed(FillError::Gap, _) => GAP[1],
        Unpriced::Failed(FillError::NoBook, _) => GAP[2],
        Unpriced::Failed(FillError::Crossed, _) => GAP[3],
        Unpriced::Failed(FillError::Thin, _) => THIN[0],
        Unpriced::Failed(FillError::BadOrder, _) => "Its size makes no sense",
        // Bring trades sets no price limit: here for the match only
        Unpriced::Failed(FillError::Limit | FillError::Held, _) => "Outside its price limit",
        Unpriced::Failed(FillError::Untouched, _) => UNTOUCHED,
        Unpriced::Failed(FillError::Turn, _) => THIN[1],
        Unpriced::Failed(FillError::Unfilled, _) => UNFILLED,
        Unpriced::Failed(FillError::Part, share) => return format!("{:.0}{PART}", (share * 100.0).clamp(1.0, 99.0)),
    }.into()
}

/// What is known of the exits of the rows that get no price (`good` have one or are about to), all of the list in `named`. One
/// with exactly the price at which this test's own orders fill was sent there and goes before an open of that moment. Any other
/// stands in no line for sure (`loose`): in a bar's middle it was at a level, at the other end of its bar, at a price of both or
/// at one its bar never had it may have been there (`unsure`).
fn loosen(x: &mut Head, named: &[Trade], good: &[usize], bars: &[Bar], base: i64) {
    let Some(r) = reading(x).cloned() else { return };
    let (step, slip, half) = (step_of(x), slip_of(x), r.unit / 2.0);
    let priced: std::collections::HashSet<usize> = good.iter().copied().chain(x.got.iter().map(|g| g.i)).collect();
    let (mut loose, mut unsure) = (Vec::new(), Vec::new());
    for (i, t) in named.iter().enumerate().filter(|(i, t)| !priced.contains(i) && !in_bar(t)) {
        let Some(b) = within(bars, base, t.t_out, step) else {
            // no candles of that time in this check: what an earlier one saw stays
            if x.loose.contains(&i) { loose.push(i); unsure.extend(x.unsure.iter().filter(|u| u.0 == i).copied()); }
            continue;
        };
        let bare = bare_price(t.out, -t.side, slip, r.unit);
        let end = |at: f64| [t.out, bare].iter().any(|p| (p - at).abs() < half);
        let (o, c) = (end(b[0].o), end(b[b.len() - 1].c));
        if if r.at_close { c && !o } else { o && !c } { continue; }
        let never = !b.iter().any(|b| [t.out, bare].iter().any(|p| *p > b.l - half && *p < b.h + half));
        loose.push(i);
        if o || never { unsure.push((i, t.t_out)); }
        if c || never { unsure.push((i, t.t_out + step)); }
    }
    (x.loose, x.unsure) = (loose, unsure);
}

/// The list as its orders stand in line: a loose exit is no order at the market at the time its row names.
fn in_line(x: &Head, trades: &[Trade]) -> Vec<Trade> {
    let mut t = trades.to_vec();
    for i in &x.loose { if let Some(t) = t.get_mut(*i) { t.why = "End".into(); } }
    t
}

/// For each of the trades `which` the coins that exits of unknown moment (`unsure`) may have taken before it: at its entry and, when
/// it left at the market, at its exit, from the same side of the book.
fn doubts(unsure: &[(usize, i64)], trades: &[Trade], which: &[usize]) -> Vec<[f64; 2]> {
    which.iter().map(|i| {
        let t = &trades[*i];
        let coins = |at: i64, side: i8| unsure.iter().filter(|u| u.1 == at && u.0 != *i).filter_map(|u| trades.get(u.0)).filter(|u| u.side.signum() == side).map(|u| u.q).sum::<f64>();
        [coins(t.t_in, -t.side.signum()), if in_bar(t) { 0.0 } else { coins(t.t_out, t.side.signum()) }]
    }).collect()
}

/// The largest timeframe of OKX and Binance, `most` at most, that a bar of `step` is made of.
fn frame(step: i64, most: i64) -> Option<(&'static str, i64)> {
    ["1d", "4h", "1h", "15m", "5m", "1m"].into_iter().filter_map(|tf| Some((tf, step_ms(tf)?))).find(|(_, ms)| *ms <= most && step % ms == 0)
}

/// A bar that reached a stop or a take was on its way there, so it closes at that price more often than at any other price it
/// had. How much more often depends on the coin and on the bar; this is the upper end, so that chance is not made too small.
const NEAR: f64 = 1.5;

/// How likely `n` or more are where `expected` are by chance (Poisson).
fn chance(n: usize, expected: f64) -> f64 {
    let (mut term, mut below) = ((-expected).exp(), 0.0);
    for k in 0..n { below += term; term *= expected / (k + 1) as f64; }
    (1.0 - below).max(0.0)
}

/// What the candles of the list's own venue (`base` ms apart) say of the trades `which`, `named` as the file has them; the last
/// exit of the whole list is at `ends`, and `reasons` when it tells some exits' reasons. A file names an order's bar, never the moment in it: an entry with exactly the bar's
/// price filled there, any other was waiting at its price and filled at a moment nobody knows. Of the exits whose reason the
/// file does not give, one with the bar's open filled there, one worse than the open was a stop and one better a take. One with
/// the close filled there where the entries do too, where the list ends, and where more exits have it than `chance` explains: of
/// all of them, or of those at a price the trade had been beyond before, where a waiting stop or take would have filled. Where
/// chance is an explanation and not a good one, and for each exit at a price the trade had been beyond, it has no moment.
/// One in a bar that opened and closed at its price filled where the list's other exits do; when they show neither or both, it
/// has no moment.
/// Returns the trades that can be priced.
fn judge(x: &mut Head, which: &[usize], named: &[Trade], bars: &[Bar], base: i64, ends: i64, reasons: bool) -> Vec<usize> {
    let Some(r) = reading(x).cloned() else { return which.to_vec() };
    let (step, slip, half) = (step_of(x), slip_of(x), r.unit / 2.0);
    let is = |p: f64, at: f64| (p - at).abs() < half;
    let had = |own: &[Bar], p: f64, way: i8| {
        let (lo, hi) = own.iter().fold((f64::MAX, 0.0f64), |(l, h), b| (l.min(b.l), h.max(b.h)));
        [p, bare_price(p, way, slip, r.unit)].iter().any(|p| *p > lo - half && *p < hi + half)
    };
    let (mut good, mut with, mut without) = (Vec::new(), 0usize, 0usize);
    // exits at the close of their bar in a list that enters at the open, and how many of the levels would lie there by chance.
    // Rows that close in one bar at one price are one position in parts, and count once
    // `past`: the same two of those the trade had been beyond before
    let (mut closes, mut at_c, mut expected, mut counted, mut past) = (Vec::new(), 0usize, 0.0f64, std::collections::HashSet::new(), (0usize, 0.0f64));
    // exits the test sent itself in a bar that opened and closed at their price (and whether the list ends there), and how many
    // others lie at the open only and, with a reason, at the close only
    let (mut ties, mut own_open, mut own_close) = (Vec::new(), 0usize, 0usize);
    'trades: for (t, i) in named.iter().zip(which) {
        let no = 'no: {
            let Some(a) = within(bars, base, t.t_in, step) else { break 'no NO_BAR };
            let at = if r.at_close { a[a.len() - 1].c } else { a[0].o };
            if !is(bare_price(t.inp, t.side, slip, r.unit), at) { break 'no if had(a, t.inp, t.side) { INSIDE } else { NEVER }; }
            if matches!(t.why.as_str(), "Stop" | "Liquidated") {
                // a stop waits below a long's price and above a short's. One on the other side of its bar's open followed the price within
                // the bar, and the moment it was reached is after a move the file does not tell
                if within(bars, base, t.t_out, step).is_some_and(|b| (bare_price(t.out, -t.side, slip, r.unit) - b[0].o) * t.side as f64 > half) { break 'no MOVED; }
            } else if t.why != "Take" {
                let Some(b) = within(bars, base, t.t_out, step) else { break 'no NO_BAR };
                let (o, c, bare) = (b[0].o, b[b.len() - 1].c, bare_price(t.out, -t.side, slip, r.unit));
                let end = |at: f64| is(t.out, at) || is(bare, at);
                // a blank reason reads "Close" here (`bring.rs`)
                let word = if t.why == "Close" { None } else { reason::of(&t.why) };
                // a reason that is neither a stop nor a take: the test sold there itself
                let told = reasons || t.why != "Close";
                // where this test's own orders fill, any word is an order there; elsewhere a word that is not known says nothing, and the
                // price alone would be a guess: a level is often its bar's close, and a stop that moved is above the open as a take is
                let at_own = if r.at_close { end(c) } else { end(o) };
                let how = match (r.at_close, end(o), end(c)) {
                    _ if word == Some(Reason::Level) && !end(o) => { if !had(b, t.out, -t.side) { break 'no NEVER; } if (t.out - o) * (t.side as f64) < 0.0 { "Stop" } else { "Take" } }
                    _ if word == Some(Reason::Unknown) && !at_own => break 'no if had(b, t.out, -t.side) { WORD } else { NEVER },
                    (true, _, true) | (false, true, _) => "", (true, true, _) => "Open", (false, _, true) if t.t_out == ends || told => "Close",
                    _ if !had(b, t.out, -t.side) => break 'no NEVER,
                    _ if word == Some(Reason::Order) => break 'no CLOSED,
                    _ if (t.out - o) * (t.side as f64) < 0.0 => "Stop", _ => "Take" };
                if end(o) || end(c) { with += (is(bare, o) || is(bare, c)) as usize; without += (is(t.out, o) || is(t.out, c)) as usize; }
                if !r.at_close && !end(o) && t.t_out != ends && !told {
                    let (lo, hi) = b.iter().fold((f64::MAX, 0.0f64), |(l, h), b| (l.min(b.l), h.max(b.h)));
                    let first = counted.insert((t.t_out, t.out.to_bits()));
                    // a stop or a take waits from the entry on: beyond its price it would have filled there
                    let held = &bars[bars.partition_point(|b| b.t < t.t_in)..bars.partition_point(|b| b.t < t.t_out)];
                    let been = held.iter().any(|b| if bare > o { b.h > bare + half } else { b.l < bare - half });
                    if first {
                        let e = NEAR / ((hi - lo) / r.unit + 1.0);
                        expected += e;
                        if been { past.1 += e; }
                    }
                    if end(c) { closes.push((*i, been)); at_c += first as usize; past.0 += (first && been) as usize; }
                }
                if !how.is_empty() { x.exits.push((*i, how.into())); }
                if !r.at_close && word != Some(Reason::Level) {
                    match (end(o), end(c)) { (true, true) => ties.push((*i, t.t_out == ends)), (true, false) => own_open += 1, (false, true) if told && t.t_out != ends => own_close += 1, _ => {} }
                }
            }
            good.push(*i);
            continue 'trades;
        };
        if no == NEVER { x.never.push(*i); }
        x.none.push((*i, no.to_string()));
    }
    // on a coin with few prices a level is often the close of its bar too, and it was reached before that
    let by_chance = chance(at_c, expected).min(chance(past.0, past.1));
    if by_chance < 0.001 {
        for e in x.exits.iter_mut().filter(|e| closes.iter().any(|c| c.0 == e.0)) { e.1 = "Close".into(); }
        own_close += at_c;
    } else {
        for (i, _) in closes.iter().filter(|c| c.1 || by_chance < 0.1) {
            good.retain(|g| g != i);
            x.exits.retain(|e| e.0 != *i);
            x.none.push((*i, MAYBE.into()));
        }
    }
    // the last exit of a list is often the end of the test, at the close: exits at the open say nothing about it
    for (i, last) in ties {
        match (own_open > 0, own_close > 0) {
            (false, true) => x.exits.push((i, "Close".into())),
            (true, false) if !last => {}
            _ => { good.retain(|g| *g != i); x.none.push((i, BOTH.into())); }
        }
    }
    // backtesting.py makes an entry worse and leaves the exits as they are; TradingView and vectorbt add it to both
    if slip.is_some() && x.slip_out.is_none() { x.slip_out = Some(if with + without > 0 { with >= without } else { x.from.as_deref() != Some("backtesting.py") }); }
    x.never.sort();
    x.never.dedup();
    good
}

/// `bring.start {id, days: 28 | 90 | 0}`, or `{id, exact: [i, …]}` = those trades again on the full file.
fn start(h: &Arc<Host>, a: &Value) -> Res {
    let x = head(h, a)?;
    if x.okx.is_none() { return Err(bad("Pick the market these trades were on first.")); }
    if let Some(j) = running(h) {
        if j["about"]["id"] == x.id.as_str() { return Ok(json!({ "job": j["id"], "already": true })); }
        return Err(bad("Another list is being checked. One at a time: stop it, or wait for it."));
    }
    let exact: Option<Vec<usize>> = a["exact"].as_array().map(|v| v.iter().filter_map(|i| i.as_u64().map(|i| i as usize)).collect());
    let n = a["days"].as_i64().unwrap_or(CHOICES[0]);
    if exact.is_none() && !CHOICES.contains(&n) { return Err(bad("days is 28, 90 or 0 for all of them")); }
    let id = h.jobs.start(h, "bring", json!({ "id": x.id, "exact": exact.is_some() }), move |h, job| run(h, job, x, n, exact));
    Ok(json!({ "job": id }))
}

/// A price that something found later puts in doubt: the row says "about", and it can be priced exactly.
fn unsettle(g: &mut Got) { (g.second, g.full) = (1.0, false); }

fn run(h: &Arc<Host>, job: &Run, x: Head, n: i64, exact: Option<Vec<usize>>) -> Res {
    job.progress(json!({ "phase": "candles" }));
    let mut x = traced(h, x, job)?;
    if let Some(why) = shut(h, &x) { return Err(bad(why)); }
    if asks(&x).is_some() { return Err(bad("Say first whether your test added slippage.")); }
    let l = lot(h, &x)?;
    let symbol = x.okx.clone().unwrap_or_default();
    let step = step_of(&x);
    let mut trades = to_price(&x, &l);
    let seen = look(h, &x, &trades)?;
    let mut which: Vec<usize> = match &exact {
        Some(v) => v.iter().copied().filter(|i| *i < trades.len()).collect(),
        None => chosen(&trades, step, &seen.days, n).into_iter().filter(|i| !x.got.iter().any(|g| g.i == *i) && !x.none.iter().any(|m| m.0 == *i)).collect(),
    };
    if which.is_empty() {
        return Err(bad(if exact.is_none() && chosen(&trades, step, &seen.days, 0).is_empty() { "OKX has no order book of those days." } else { "Every one of those trades is checked already." }));
    }
    let of = which.len();
    if let (None, Some(r), Some((tf, ms))) = (&exact, reading(&x).cloned(), frame(step, DAY)) {
        // the bar a trade names is the one it was written with, before any order moved to its end
        let named: Vec<Trade> = which.iter().map(|i| l.trades[*i].laid(x.zone * 60_000, x.scale)).collect();
        let p = place(h, &r.venue, &symbol)?.ok_or_else(|| failed(format!("{} does not sell that coin any more.", name_of(&r.venue))))?;
        let bars = around(&p, (tf, ms), named.iter().flat_map(|t| [t.t_in, t.t_out]).map(|t| (t, t + step - ms)).collect(), job)?;
        let ends = l.trades.iter().map(|t| t.laid(x.zone * 60_000, x.scale).t_out).max().unwrap_or(0);
        // a stop known from the file's column of stops is not a reason the file gave, and says nothing about the other exits
        let reasons = l.trades.iter().any(|t| t.why != "Close" && t.stop.is_none() && t.take.is_none());
        let known = x.unsure.clone();
        which = judge(&mut x, &which, &named, &bars, ms, ends, reasons);
        let all: Vec<Trade> = l.trades.iter().map(|t| t.laid(x.zone * 60_000, x.scale)).collect();
        loosen(&mut x, &all, &which, &bars, ms);
        trades = to_price(&x, &l);
        // a trade of an earlier check beside an exit that turned out not to be known: its price is not sure any more
        let had: Vec<usize> = x.got.iter().map(|g| g.i).collect();
        let new = doubts(&x.unsure.iter().filter(|u| !known.contains(u)).copied().collect::<Vec<_>>(), &trades, &had);
        for (g, _) in x.got.iter_mut().zip(new).filter(|(_, d)| d[0] + d[1] > 0.0) { unsettle(g); }
        if which.is_empty() {
            save(h, &x)?;
            return Ok(json!({ "id": x.id, "priced": 0, "of": of, "stopped": false, "failed": null, "bad_days": [], "secs": 0.0 }));
        }
    }
    let mine: Vec<Trade> = which.iter().map(|i| trades[*i].clone()).collect();
    // the lighter file has the book once a second; one trade alone is priced on the whole one
    let cfg = Cfg { gap_ms: SILENT, sparse_ms: exact.is_none().then_some(SILENT), ..Cfg::new(super::fill::delays(VENUE).0, x.fee.unwrap_or(0.0)) };
    let mut p = Pricer::new(&mine, step, cfg);
    // the orders of the whole list, with the rows that are priced already or get no price
    let whole = truefill_fill::orders(&in_line(&x, &trades));
    p.orders = which.iter().map(|i| whole[*i]).collect();
    p.gone = x.got.iter().filter(|g| !which.contains(&g.i)).filter_map(|g| Gone::of(g.i, trades.get(g.i)?, g.t_exit, &whole[g.i])).collect();
    p.doubt = doubts(&x.unsure, &trades, &which);
    let need = p.days();
    let files: BTreeMap<i64, (BookDay, bool)> = match (&exact, need.first(), need.last()) {
        (Some(_), Some(a), Some(b)) => truefill_data::book_days(VENUE, &symbol, *a, *b)?.into_iter().map(|d| (d.day, (d, false))).collect(),
        _ => seen.days.iter().filter(|d| need.contains(d.0)).map(|(k, v)| (*k, v.clone())).collect(),
    };
    let read: Vec<(BookDay, bool)> = need.iter().filter_map(|d| files.get(d).cloned()).collect();
    if read.is_empty() { return Err(bad("OKX has no order book of those days.")); }
    let total: u64 = read.iter().map(|d| d.0.bytes).sum();
    let (begun, mut before, mut kept_at, mut failed_day, mut bad_days, mut in_a_row) = (Instant::now(), 0u64, Instant::now(), Value::Null, Vec::<i64>::new(), 0usize);
    let full_of = |i: usize| exact.is_some() || days_of(&trades[i], step).iter().all(|d| files.get(d).is_some_and(|f| !f.1));
    let mut stored = 0;
    let base = (x.got.clone(), x.none.clone());
    let store = |x: &mut Head, p: &Pricer, over: bool| {
        (x.got, x.none) = base.clone();
        let mut none: Vec<(usize, String)> = p.unpriced.iter().map(|(k, why)| (which[*k], sentence(*why))).collect();
        if over {
            // a day OKX does not have. One that could not be read is not said to be missing: its trades wait for another try
            let done: Vec<usize> = p.priced.iter().map(|g| g.row.i).chain(p.unpriced.iter().map(|u| u.0)).collect();
            none.extend((0..mine.len()).filter(|k| !done.contains(k) && days_of(&mine[*k], step).iter().any(|d| !files.contains_key(d))).map(|k| (which[k], sentence(Unpriced::NoBook))));
        }
        // a stop is priced from its own level, and its part counts from the price the test booked, its slippage included
        let booked = |k: usize| { let (t, l) = (&mine[k], &l.trades[which[k]]); t.side as f64 * t.q * (t.out - l.out / x.scale) };
        let got = p.priced.iter().map(|g| Got { i: which[g.row.i], net: g.row.true_net, delay: g.row.delay, stop: g.row.stop + booked(g.row.i), book: g.row.book, entry: g.row.entry, exit: g.row.exit,
            t_exit: g.row.t_exit, second: if g.second.is_finite() { g.second } else { 1.0 }, full: full_of(which[g.row.i]), made_by: super::update::VERSION.into() }).collect::<Vec<_>>();
        x.got.retain(|g| !got.iter().any(|n| n.i == g.i));
        if exact.is_none() { for g in x.got.iter_mut().filter(|g| p.late.contains(&g.i)) { unsettle(g); } }
        // a trade the full file can not price keeps the price it had
        none.retain(|n| !x.got.iter().any(|g| g.i == n.0));
        x.none.retain(|n| !got.iter().any(|g| g.i == n.0) && !none.iter().any(|m| m.0 == n.0));
        x.got.extend(got);
        x.none.extend(none);
        x.got.sort_by_key(|g| g.i);
        x.none.sort_by_key(|n| n.0);
    };
    'days: for (k, (d, _)) in read.iter().enumerate() {
        let mut tries = 0;
        loop {
            if job.cancelled() { break 'days; }
            p.begin(d.day);
            let (priced, sum) = (p.priced.len(), p.priced.iter().map(|g| g.row.true_net).sum::<f64>());
            let told = &mut |b: BookProgress| {
                let got = before + b.read.min(b.total.max(1));
                let (all, secs) = (total.max(got), begun.elapsed().as_secs_f64());
                let left = (secs >= 2.0 && got > 0).then(|| ((all - got) as f64 * secs / got as f64).round());
                job.progress(json!({ "phase": "book", "day": d.day, "n": k, "days": read.len(), "read": got, "total": all, "share": got as f64 / all.max(1) as f64, "left_s": left, "priced": priced, "of": mine.len(), "net": sum }));
            };
            let r = truefill_data::book_day(VENUE, &symbol, d, &mut |e| { p.push(e); Ok(()) }, told, &job.cancel);
            match r {
                Ok(g) if g.cancelled => { p.undo(); break 'days; }
                Ok(_) => { p.end(); in_a_row = 0; break; }
                Err(Error::Offline(_) | Error::Limited { .. }) if tries < 2 && !job.cancelled() => { p.undo(); tries += 1; std::thread::sleep(Duration::from_secs(5 * tries)); }
                Err(e) => {
                    p.undo();
                    failed_day = json!({ "day": d.day, "message": e.to_string() });
                    bad_days.push(d.day);
                    in_a_row += 1;
                    // no network, or a venue that says no to everything: what is checked stays, the rest waits
                    if matches!(e, Error::Offline(_) | Error::Limited { .. } | Error::Banned { .. }) || in_a_row >= BAD_DAYS { break 'days; }
                    break;
                }
            }
        }
        before += d.bytes;
        if p.priced.len() > stored && kept_at.elapsed().as_secs() >= 60 { store(&mut x, &p, false); save(h, &x)?; stored = p.priced.len(); kept_at = Instant::now(); }
    }
    let priced = p.priced.len();
    store(&mut x, &p, !job.cancelled());
    save(h, &x)?;
    if priced == 0 && p.unpriced.is_empty() { if let Some(m) = failed_day["message"].as_str() { return Err(Fail::new("venue", m)); } }
    Ok(json!({ "id": x.id, "priced": priced, "of": of, "stopped": job.cancelled(), "failed": failed_day, "bad_days": bad_days, "secs": begun.elapsed().as_secs_f64() }))
}

#[cfg(test)]
mod tests;
