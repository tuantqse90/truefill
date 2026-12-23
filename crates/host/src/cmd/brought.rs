//! `bring.*`: a finished test of another tester, priced on the order book OKX publishes.
//!
//! `bring.read` takes the text of a file (`cmd/bring.rs` reads it) and keeps its trades here, `bring.set` says which market
//! it is on OKX and which clock it was written in, `bring.plan` asks which days OKX has and what they weigh, `bring.start`
//! reads those days one after the other and prices each trade as its days come (`cmd/bring_price.rs`). No day is kept: what
//! stays is the list and the prices. A trade whose day OKX does not have says so and gets no figure.
//!
//! On this Mac: `brought/<id>.list.json` = the trades of the file, `brought/<id>.json` = what was read, chosen and priced.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use truefill_core::engine::Trade;
use truefill_data::{step_ms, Bar, BookDay, BookProgress, Error};
use truefill_fill::{Cfg, FillError};

use super::bring::{bar, fit, inside, late, read, Brought};
use super::bring_price::{days_of, Pricer, Unpriced, ABOUT};
use crate::ctx::{bad, failed, missing, now_ms, str_of, Fail, Host, Res};
use crate::jobs::Run;

const DAY: i64 = 86_400_000;
const VENUE: &str = "okx";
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
const MAYBE: &str = "May have opened inside its bar";
const NEVER: &str = "A price its bar never had";
const NO_BAR: &str = "No candle for its bar";
/// Markets whose once-a-second file was measured against the full one (`Okx::light_days`).
const MEASURED: [&str; 4] = ["BTC-USDT-SWAP", "SOL-USDT-SWAP", "ATOM-USDT-SWAP", "SUSHI-USDT-SWAP"];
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
    /// Every order at the close of the bar it names, once the candles said so.
    late: Option<bool>,
    #[serde(default)]
    got: Vec<Got>,
    /// Trades the book can not speak for, and why.
    #[serde(default)]
    none: Vec<(usize, String)>,
    /// Trades laid on candles, and those of them at a price their bar never had.
    #[serde(default)]
    laid: usize,
    #[serde(default)]
    never: Vec<usize>,
    /// Exits the candles showed to be a stop or a take, where the file does not say so.
    #[serde(default)]
    exits: Vec<(usize, String)>,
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
fn head(h: &Host, a: &Value) -> Result<Head, Fail> { h.read::<Head>(&head_file(id_of(a)?)).ok_or_else(|| missing("That list of trades is not on this Mac any more.")) }
fn lot(h: &Host, x: &Head) -> Result<Lot, Fail> {
    let mut l = h.read::<List>(&list_file(&x.id)).ok_or_else(|| missing("The trades of that file are not on this Mac any more. Bring the file again."))?;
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

fn okx_markets(h: &Arc<Host>) -> Result<Vec<String>, Fail> {
    let v = super::market::call(h, "list", &json!({ "venue": VENUE, "max_age": 86_400 }))?;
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
    let mut x = Head { id: h.id(), name, at: now_ms(), from: b.from.map(str::to_string), step: b.step, zoned: b.zoned, fee: b.fee, rows: b.rows, open: b.open, skipped: b.skipped,
        first_bad: b.first_bad.clone(), markets: b.markets.iter().map(|m| (m.symbol.clone(), m.trades.len())).collect(), scale: 1.0, ..Head::default() };
    // with no network the file is read all the same, and the market is asked for
    if let Ok(known) = okx_markets(h) { guess(&mut x, &known); }
    let l = List { markets: b.markets.iter().map(|m| Lot { symbol: m.symbol.clone(), trades: m.trades.iter().map(Line::of).collect() }).collect() };
    h.write(&list_file(&x.id), &l)?;
    save(h, &x)?;
    view(h, &x)
}

/// `bring.set {id, market?, okx?, zone?}`: which market of the file, which market on OKX, how many minutes its clock is ahead
/// of UTC. Prices found under another answer are dropped.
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
        x.zone = z;
        // four-hour bars on a clock seven hours ahead begin at 03:00: their length shows on the right clock only
        if !x.zoned && was.3 != z {
            let l = h.read::<List>(&list_file(&x.id)).ok_or_else(|| missing("The trades of that file are not on this Mac any more. Bring the file again."))?;
            x.step = bar(l.markets.iter().flat_map(|m| &m.trades).flat_map(|t| [t.t_in - z * 60_000, t.t_out - z * 60_000]));
        }
    }
    if was != (x.market, x.okx.clone(), x.scale, x.zone) { (x.got, x.none, x.never, x.exits, x.laid, x.late) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), 0, None); }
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
    let made_by: BTreeSet<&str> = x.got.iter().map(|g| g.made_by.as_str()).collect();
    let result = (!rows.is_empty()).then(|| json!({
        "made_by": made_by, "inside": why(INSIDE), "maybe": why(MAYBE), "odd": why(NEVER) + why(NO_BAR),
        "priced": x.got.len(), "none": x.none.len(), "left": t.len().saturating_sub(x.got.len() + x.none.len()), "mine": mine, "net": net, "kept": (mine > 0.0).then(|| net / mine),
        "book": book, "delay": delay, "stop": stop, "about": about, "full": full, "never": x.never.len(), "laid": x.laid, "late": x.late, "delay_ms": super::fill::delays(VENUE).0, "rows": rows,
        "from": rows.iter().filter(|r| r["none"].is_null()).filter_map(|r| r["t"].as_i64()).min(), "to": rows.iter().filter(|r| r["none"].is_null()).filter_map(|r| r["t"].as_i64()).max(),
    }));
    Ok(json!({
        "id": x.id, "name": x.name, "at": x.at, "from": x.from, "step": x.step, "zoned": x.zoned, "zone": x.zone, "fee": x.fee, "rows": x.rows, "open": x.open, "skipped": x.skipped,
        "first_bad": x.first_bad.as_ref().map(|(n, why)| json!({ "line": (*n > 0).then_some(*n), "why": why })),
        "markets": x.markets.iter().map(|(s, n)| json!({ "symbol": s, "trades": n })).collect::<Vec<_>>(), "market": x.market, "okx": x.okx, "okx_by": x.okx_by, "scale": x.scale,
        "measured": x.okx.as_deref().is_some_and(|s| MEASURED.contains(&s)), "trades": t.len(), "net": t.iter().map(|t| t.net).sum::<f64>(), "t0": t0, "t1": t1, "result": result,
        "job": running(h).filter(|j| j["about"]["id"] == x.id.as_str()).map(|j| j["id"].clone()),
    }))
}

// ---- bring.plan: which days OKX has, and what they weigh

/// The bar a stop's price is looked for in: the file's, a minute when its times stand on no bar.
fn step_of(x: &Head) -> i64 { x.step.unwrap_or(60_000) }

fn laid(x: &Head, l: &Lot) -> Vec<Trade> {
    let mut t: Vec<Trade> = l.trades.iter().map(|t| t.laid(x.zone * 60_000, x.scale)).collect();
    for (i, why) in &x.exits { if let Some(t) = t.get_mut(*i) { t.why = why.clone(); } }
    if x.late == Some(true) { late(&mut t, step_of(x)); }
    t
}

fn candles(symbol: &str, tf: &str, from: i64, to: i64) -> Result<Vec<Bar>, Fail> {
    let v = truefill_data::venue(VENUE).ok_or_else(|| failed("OKX is not here."))?;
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
    let bars = candles(symbol, "1d", first, last)?;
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
    let id = h.jobs.start(h, "bring_plan", json!({ "id": x.id }), move |h, _| {
        let trades = laid(&x, &lot(h, &x)?);
        let l = look(h, &x, &trades)?;
        Ok(offers(&x, &trades, &l))
    });
    Ok(json!({ "job": id }))
}

// ---- bring.start: the days, one after the other

fn sentence(u: Unpriced) -> &'static str {
    match u {
        Unpriced::NoBook => "No book for that day",
        Unpriced::Failed(FillError::Outside | FillError::Gap) => "A hole in the book there",
        Unpriced::Failed(FillError::NoBook) => "The book was empty there",
        Unpriced::Failed(FillError::Crossed) => "The book is broken there",
        Unpriced::Failed(FillError::Thin) => "Larger than the whole book",
        Unpriced::Failed(FillError::BadOrder) => "Its size makes no sense",
        // Bring trades sets no price limit: here for the match only
        Unpriced::Failed(FillError::Limit) => "Outside its price limit",
        Unpriced::Failed(FillError::Untouched) => "Nobody traded at its stop",
        Unpriced::Failed(FillError::Turn) => "Too thin to close, so no turn",
    }
}

/// The largest timeframe OKX has that a bar of `step` is made of.
fn frame(step: i64) -> Option<(&'static str, i64)> {
    if step > DAY { return None; }
    ["1d", "4h", "1h", "15m", "5m", "1m"].into_iter().filter_map(|tf| Some((tf, step_ms(tf)?))).find(|(_, ms)| *ms <= step && step % ms == 0)
}

/// Bars of `step` out of finer ones.
fn joined(bars: &[Bar], step: i64) -> Vec<Bar> {
    let mut out: Vec<Bar> = Vec::new();
    for b in bars {
        let t = b.t - b.t.rem_euclid(step);
        match out.last_mut() {
            Some(x) if x.t == t => { x.h = x.h.max(b.h); x.l = x.l.min(b.l); x.c = b.c; x.v += b.v; }
            _ => out.push(Bar { t, ..*b }),
        }
    }
    out
}

/// The bars the trades open and close in, runs near each other in one call.
fn bars_of(symbol: &str, trades: &[Trade], step: i64, stop: &Run) -> Result<Vec<Bar>, Fail> {
    let Some((tf, ms)) = frame(step) else { return Ok(Vec::new()) };
    let mut at: Vec<i64> = trades.iter().flat_map(|t| [t.t_in, t.t_out]).map(|t| t - t.rem_euclid(step)).collect();
    at.sort();
    at.dedup();
    let mut runs: Vec<(i64, i64)> = Vec::new();
    for t in at { match runs.last_mut() { Some(r) if t - r.1 <= 100 * ms => r.1 = t + step - ms, _ => runs.push((t, t + step - ms)) } }
    let mut out = Vec::new();
    for (a, b) in runs { if stop.cancelled() { break; } out.extend(candles(symbol, tf, a, b)?); }
    Ok(joined(&out, step))
}

/// What the candles say of the trades `which`, `named` as the file has them and `bars` theirs: whether the list fills at the
/// open or the close, which exits were a stop or a take, and which trades can not be priced, because the moment they opened is
/// inside a bar or their price is one no bar had. Returns those that can.
fn judge(x: &mut Head, which: &[usize], named: &[Trade], bars: &[Bar], step: i64) -> Vec<usize> {
    let f = fit(named, bars, step, SLACK);
    if x.late.is_none() && f.known > 0 { x.late = Some(f.at_close); }
    x.laid += f.known;
    x.never.extend(f.never.iter().map(|k| which[*k]));
    x.never.sort();
    x.never.dedup();
    let within = inside(named, bars, step, x.late == Some(true));
    let has = |t: i64| bars.binary_search_by_key(&(t - t.rem_euclid(step)), |b| b.t).is_ok();
    let mut good = Vec::new();
    for (k, i) in which.iter().enumerate() {
        let no = if !has(named[k].t_in) || !has(named[k].t_out) { NO_BAR } else if f.never.contains(&k) { NEVER } else if within.opened.contains(&k) { INSIDE } else if within.unsure.contains(&k) { MAYBE } else { good.push(*i); continue };
        x.none.push((*i, no.to_string()));
    }
    x.exits.extend(within.closed.iter().filter(|c| good.contains(&which[c.0])).map(|c| (which[c.0], c.1.to_string())));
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

fn run(h: &Arc<Host>, job: &Run, mut x: Head, n: i64, exact: Option<Vec<usize>>) -> Res {
    let l = lot(h, &x)?;
    let symbol = x.okx.clone().unwrap_or_default();
    let step = step_of(&x);
    job.progress(json!({ "phase": "candles" }));
    let mut trades = laid(&x, &l);
    let seen = look(h, &x, &trades)?;
    let mut which: Vec<usize> = match &exact {
        Some(v) => v.iter().copied().filter(|i| *i < trades.len()).collect(),
        None => chosen(&trades, step, &seen.days, n).into_iter().filter(|i| !x.got.iter().any(|g| g.i == *i) && !x.none.iter().any(|m| m.0 == *i)).collect(),
    };
    if which.is_empty() {
        return Err(bad(if exact.is_none() && chosen(&trades, step, &seen.days, 0).is_empty() { "OKX has no order book of those days." } else { "Every one of those trades is checked already." }));
    }
    let of = which.len();
    if exact.is_none() && x.step.is_some() {
        // the bar a trade names is the one it was written with, before any order moved to its end
        let named: Vec<Trade> = which.iter().map(|i| l.trades[*i].laid(x.zone * 60_000, x.scale)).collect();
        let bars = bars_of(&symbol, &named, step, job)?;
        if job.cancelled() { return Err(Fail::new("cancelled", "Stopped.")); }
        which = judge(&mut x, &which, &named, &bars, step);
        trades = laid(&x, &l);
        if which.is_empty() {
            save(h, &x)?;
            return Ok(json!({ "id": x.id, "priced": 0, "of": of, "stopped": false, "failed": null, "bad_days": [], "secs": 0.0 }));
        }
    }
    let mine: Vec<Trade> = which.iter().map(|i| trades[*i].clone()).collect();
    let cfg = Cfg { gap_ms: super::fill::hole_ms(VENUE), ..Cfg::new(super::fill::delays(VENUE).0, x.fee.unwrap_or(0.0)) };
    let mut p = Pricer::new(&mine, step, cfg);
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
        let mut none: Vec<(usize, String)> = p.unpriced.iter().map(|(k, why)| (which[*k], sentence(*why).to_string())).collect();
        if over {
            // a day OKX does not have. One that could not be read is not said to be missing: its trades wait for another try
            let done: Vec<usize> = p.priced.iter().map(|g| g.row.i).chain(p.unpriced.iter().map(|u| u.0)).collect();
            none.extend((0..mine.len()).filter(|k| !done.contains(k) && days_of(&mine[*k], step).iter().any(|d| !files.contains_key(d))).map(|k| (which[k], sentence(Unpriced::NoBook).to_string())));
        }
        let got = p.priced.iter().map(|g| Got { i: which[g.row.i], net: g.row.true_net, delay: g.row.delay, stop: g.row.stop, book: g.row.book, entry: g.row.entry, exit: g.row.exit,
            t_exit: g.row.t_exit, second: if g.second.is_finite() { g.second } else { 1.0 }, full: full_of(which[g.row.i]), made_by: super::update::VERSION.into() }).collect::<Vec<_>>();
        x.got.retain(|g| !got.iter().any(|n| n.i == g.i));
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
mod tests {
    use super::*;
    use std::path::PathBuf;

    const HOUR: i64 = 3_600_000;
    const T0: i64 = 1_796_083_200_000; // 2026-12-01 00:00 UTC

    fn host(name: &str) -> (Arc<Host>, PathBuf) {
        let root = std::env::temp_dir().join(format!("truefill-brought-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let h = Host::open(crate::ctx::Config { root: root.clone(), python: "python3".into(), pythonpath: None }).unwrap();
        // OKX's list as it is kept on disk: nothing here goes out
        let m = |s: &str| truefill_data::Market { venue: VENUE.into(), symbol: s.into(), name: s.into(), price: 1.0, change_24h: 0.0, volume_24h: 0.0, funding: 0.0, open_interest: 0.0, taker_fee: 0.0005, price_decimals: 2, size_decimals: 2 };
        h.store.save_markets(VENUE, &[m("SOL-USDT-SWAP"), m("BTC-USDT-SWAP"), m("PEPE-USDT-SWAP")]);
        (h, root)
    }
    fn ok(h: &Arc<Host>, cmd: &str, a: Value) -> Value { let v = crate::dispatch(h, cmd, a); assert_eq!(v["ok"], true, "{cmd}: {v}"); v["result"].clone() }
    fn no(h: &Arc<Host>, cmd: &str, a: Value) -> String { let v = crate::dispatch(h, cmd, a); assert_eq!(v["ok"], false, "{cmd}: {v}"); v["error"]["message"].as_str().unwrap().to_string() }

    const CSV: &str = "entry_time,exit_time,entry_price,exit_price,size,side,fee\n2026-12-01 01:00,2026-12-01 03:00,100,102,2,long,0.2\n2026-12-02 01:00,2026-12-02 03:00,102,101,2,long,0.2\n";

    #[test]
    fn the_market_of_a_file_is_found_or_asked_for() {
        let known: Vec<String> = ["SOL-USDT-SWAP", "BTC-USDT-SWAP", "PEPE-USDT-SWAP"].map(String::from).to_vec();
        let m = |s: &str| on_okx(s, &known).map(|x| (x.0.split('-').next().unwrap().to_string(), x.1));
        for s in ["BTC/USDT:USDT", "BTCUSDT", "BTC-USD", "BTC", "btc_usdt", "BTCUSDT.P", "BTC-USDT-SWAP", "BTCPERP"] { assert_eq!(m(s), Some(("BTC".into(), 1.0)), "{s}"); }
        assert_eq!((m("1000PEPE/USDT:USDT"), m("kPEPE"), m("1000PEPEUSDT")), (Some(("PEPE".into(), 1e3)), Some(("PEPE".into(), 1e3)), Some(("PEPE".into(), 1e3))));
        assert_eq!((m("AAPL"), m(""), m("USDT"), m("Ж/USDT")), (None, None, None, None));
        let n = |s: &str| in_name(s, &known).map(|x| x.0);
        assert_eq!((n("SOL_1h.csv"), n("bt-SOLUSDT-2026.csv")), (Some("SOL-USDT-SWAP".into()), Some("SOL-USDT-SWAP".into())));
        // a word is not a market, and two markets are none
        assert_eq!((n("trades.csv"), n("sol.csv"), n("BTC_SOL.csv")), (None, None, None));
    }

    #[test]
    fn a_file_is_kept_as_data_and_what_it_does_not_say_is_asked() {
        let (h, root) = host("keep");
        let v = ok(&h, "bring.read", json!({ "name": "trades.csv", "text": CSV }));
        assert_eq!((v["trades"].as_u64(), v["okx"].is_null(), v["zoned"].as_bool(), v["result"].is_null()), (Some(2), true, Some(false), true));
        assert!((v["net"].as_f64().unwrap() - 1.6).abs() < 1e-9, "{v}");
        let id = v["id"].as_str().unwrap().to_string();
        assert!(no(&h, "bring.start", json!({ "id": id })).contains("Pick the market"));
        assert!(no(&h, "bring.plan", json!({ "id": id })).contains("Pick the market"));
        assert!(no(&h, "bring.set", json!({ "id": id, "okx": "AAPL-USDT-SWAP" })).contains("no perpetual market named AAPL"));
        let v = ok(&h, "bring.set", json!({ "id": id, "okx": "SOL-USDT-SWAP", "zone": 420 }));
        assert_eq!((v["okx"].as_str(), v["okx_by"].as_str(), v["t0"].as_i64(), v["measured"].as_bool()), (Some("SOL-USDT-SWAP"), Some("you"), Some(T0 + HOUR - 7 * HOUR), Some(true)));
        assert!(no(&h, "bring.set", json!({ "id": id, "zone": 2000 })).contains("14 hours"));
        // bars of four hours, written on a clock seven hours ahead
        let far = "entry_time,exit_time,entry_price,exit_price,size\n2026-12-01 03:00,2026-12-01 11:00,100,102,2\n2026-12-02 07:00,2026-12-02 19:00,102,101,2\n";
        let v = ok(&h, "bring.read", json!({ "name": "far.csv", "text": far }));
        assert_eq!(v["step"].as_i64(), Some(HOUR));
        assert_eq!(ok(&h, "bring.set", json!({ "id": v["id"], "zone": 420 }))["step"].as_i64(), Some(4 * HOUR));
        ok(&h, "bring.remove", json!({ "id": v["id"] }));
        // never a path
        for bad in ["../settings", "a/b", "", "x.list"] { assert!(no(&h, "bring.view", json!({ "id": bad })).contains("no such list") || bad.is_empty()); }
        // the list, and gone for good
        assert_eq!(ok(&h, "bring.list", json!({}))["lists"].as_array().unwrap().len(), 1);
        assert_eq!(ok(&h, "bring.remove", json!({ "id": id }))["lists"], json!([]));
        assert_eq!(std::fs::read_dir(root.join("brought")).unwrap().count(), 0);
        // too much is said, and nothing of it is kept
        let long = format!("{}{}", CSV.lines().next().unwrap(), "\n2026-12-01 01:00,2026-12-01 03:00,100,102,2,long,0.2".repeat(MOST_ROWS + 1));
        assert!(no(&h, "bring.read", json!({ "name": "long.csv", "text": long })).contains("20001 trades"));
        assert!(no(&h, "bring.read", json!({ "name": "x.csv", "text": "hello\nworld" })).contains("The first line is \"hello\""));
        assert_eq!(std::fs::read_dir(root.join("brought")).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn prices_are_shown_beside_the_test_and_dropped_when_the_market_changes() {
        let (h, root) = host("show");
        let id = ok(&h, "bring.read", json!({ "name": "SOL.csv", "text": CSV }))["id"].as_str().unwrap().to_string();
        let mut x: Head = h.read(&head_file(&id)).unwrap();
        assert_eq!((x.okx.as_deref(), x.okx_by.as_deref()), (Some("SOL-USDT-SWAP"), Some("name")));
        x.got = vec![Got { i: 0, net: 3.5, delay: -0.1, stop: 0.0, book: -0.2, entry: 100.1, exit: 101.9, t_exit: T0, second: 0.003, full: false, made_by: "0.1.5".into() }];
        x.none = vec![(1, "No book for that day".into())];
        save(&h, &x).unwrap();
        let r = ok(&h, "bring.view", json!({ "id": id }))["result"].clone();
        assert_eq!((r["priced"].as_u64(), r["none"].as_u64(), r["left"].as_u64(), r["about"].as_u64()), (Some(1), Some(1), Some(0), Some(1)));
        assert!((r["mine"].as_f64().unwrap() - 3.8).abs() < 1e-9 && (r["kept"].as_f64().unwrap() - 3.5 / 3.8).abs() < 1e-9);
        assert_eq!(r["made_by"], json!(["0.1.5"]));
        // a trade without a book has a reason and no figure
        assert_eq!((r["rows"][1]["none"].as_str(), r["rows"][1].get("true")), (Some("No book for that day"), None));
        assert!(ok(&h, "bring.set", json!({ "id": id, "okx": "BTC-USDT-SWAP" }))["result"].is_null());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A day in the shape of SOL's 7 Dec 2026, with made-up bars: eight breakouts bought on their way up. Priced at their bar's
    /// open, a test of $13 became a real fill of $40 that day.
    #[test]
    fn a_trade_opened_inside_its_bar_is_in_no_sum() {
        let bars: Vec<Bar> = (0..23).map(|i| { let o = 61.0 + (i % 5) as f64 * 0.31; Bar { t: T0 + i * HOUR, o, h: o + 0.47, l: o - 0.44, c: o + 0.13, v: 1.0 } }).collect();
        // bar, how far from its open the entry was, how far from the open three bars on the exit was
        let list = |v: &[(usize, f64, f64)]| v.iter().fold("entry_time,exit_time,entry_price,exit_price,size\n".to_string(), |s, (i, a, b)|
            s + &format!("2026-12-01 {i:02}:00,2026-12-01 {:02}:00,{:.3},{:.3},10\n", i + 3, bars[*i].o + a, bars[i + 3].o + b));
        let (h, root) = host("inside");
        let judged = |v: &[(usize, f64, f64)]| {
            let id = ok(&h, "bring.read", json!({ "name": "SOL.csv", "text": list(v) }))["id"].as_str().unwrap().to_string();
            let mut x: Head = h.read(&head_file(&id)).unwrap();
            let l = lot(&h, &x).unwrap();
            let good = judge(&mut x, &(0..v.len()).collect::<Vec<_>>(), &l.trades.iter().map(|t| t.laid(0, 1.0)).collect::<Vec<_>>(), &bars, HOUR);
            x.got = good.iter().map(|i| Got { i: *i, net: 1.0, delay: 0.0, stop: 0.0, book: -0.5, entry: 61.0, exit: 61.0, t_exit: T0, second: 0.0, full: true, made_by: "0.1.5".into() }).collect();
            save(&h, &x).unwrap();
            let why = laid(&x, &l).into_iter().map(|t| t.why).collect::<Vec<_>>();
            (good, why, l, ok(&h, "bring.view", json!({ "id": id }))["result"].clone())
        };
        let n = |r: &Value| ["priced", "none", "inside", "maybe", "odd", "left", "never"].map(|k| r[k].as_u64().unwrap());
        // the breakouts, and two entries near an open that may be breakouts too: no figure at all
        let mut day: Vec<(usize, f64, f64)> = (0..8).map(|i| (i, 0.28, 0.0)).collect();
        day.extend([(9, 0.0, 0.0), (12, 0.02, 0.0)]);
        let (good, _, _, r) = judged(&day);
        assert_eq!((good.len(), n(&r)), (0, [0, 10, 8, 2, 0, 0, 0]));
        assert!(r["mine"] == 0.0 && r["net"] == 0.0 && r["book"] == 0.0 && r["kept"].is_null(), "{r}");
        assert_eq!((r["rows"][0]["none"].as_str(), r["rows"][9]["none"].as_str(), r["rows"][0].get("true")), (Some(INSIDE), Some(MAYBE), None));
        // a bot that enters at the open: one entry inside its bar, one at a price its bar never had, one exit stopped inside a bar
        let mut day: Vec<(usize, f64, f64)> = (0..12).map(|i| (i, 0.0, 0.0)).collect();
        day.extend([(13, 0.28, 0.0), (14, 2.0, 0.0), (15, 0.0, -0.3)]);
        let (good, why, l, r) = judged(&day);
        assert_eq!((good.len(), good[12], n(&r)), (13, 14, [13, 2, 1, 0, 1, 0, 1]));
        assert_eq!(why[11..], ["Close", "Close", "Close", "Stop"]);
        // the test's own sum is of the priced trades only, so it stands beside the same ones
        let mine: f64 = good.iter().map(|i| l.trades[*i].net).sum();
        assert!((r["mine"].as_f64().unwrap() - mine).abs() < 1e-9 && r["net"] == 13.0 && r["book"] == -6.5, "{r}");
        // a bar OKX has no candle of says nothing about the moment
        let mut y = Head { step: Some(HOUR), scale: 1.0, ..Head::default() };
        assert_eq!((judge(&mut y, &[8], &[l.trades[8].laid(0, 1.0)], &bars[..10], HOUR), y.none), (vec![], vec![(8, NO_BAR.to_string())]));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn what_is_offered_fits_the_list() {
        let t = |d: i64| Line { side: 1, t_in: T0 + d * DAY + HOUR, t_out: T0 + d * DAY + 2 * HOUR, inp: 100.0, out: 101.0, q: 1.0, why: "Close".into(), fee: 0.0, fund: 0.0, net: 1.0, stop: None, take: None }.laid(0, 1.0);
        let trades: Vec<Trade> = [-200, -60, -40, -10, -3, 0].map(t).to_vec();
        let days = |v: &[i64]| v.iter().map(|d| (T0 + d * DAY, (BookDay { day: T0 + d * DAY, bytes: 10, url: String::new() }, true))).collect::<BTreeMap<_, _>>();
        // no book 200 days back, and the newest day is not out yet: the 28 days are counted from the newest one that is
        let l = Look { days: days(&[-60, -40, -10, -3]), known: 6, odd: 0 };
        let x = Head { step: Some(HOUR), scale: 1.0, got: vec![Got { i: 3, net: 0.0, delay: 0.0, stop: 0.0, book: 0.0, entry: 1.0, exit: 1.0, t_exit: 0, second: 0.0, full: false, made_by: String::new() }], ..Head::default() };
        let v = offers(&x, &trades, &l);
        assert_eq!((v["none"].as_u64(), v["trades"].as_u64()), (Some(2), Some(6)));
        // 90 days would be the whole list: offered once
        let c: Vec<(i64, u64, u64, u64)> = v["choices"].as_array().unwrap().iter().map(|c| (c["days"].as_i64().unwrap(), c["trades"].as_u64().unwrap(), c["left"].as_u64().unwrap(), c["bytes"].as_u64().unwrap())).collect();
        assert_eq!(c, [(28, 2, 1, 10), (0, 4, 3, 30)]);
        assert_eq!(offers(&Head { scale: 1.0, ..Head::default() }, &trades, &Look { days: days(&[]), known: 0, odd: 0 })["choices"], json!([]));
    }

    #[test]
    fn a_thousand_of_a_coin_is_priced_as_the_coin() {
        let t = Line { side: -1, t_in: T0 + HOUR, t_out: T0 + 2 * HOUR, inp: 0.012, out: 0.010, q: 50.0, why: "Close".into(), fee: 0.0, fund: 0.0, net: 0.1, stop: Some(0.013), take: None }.laid(HOUR, 1000.0);
        assert!((t.inp - 0.000_012).abs() < 1e-12 && t.q == 50_000.0 && (t.gross - 0.1).abs() < 1e-9 && t.stop == Some(0.013 / 1000.0) && t.t_in == T0);
    }

    #[test]
    fn bars_are_made_of_finer_ones() {
        assert_eq!((frame(30 * 60_000).map(|f| f.0), frame(2 * HOUR).map(|f| f.0), frame(DAY).map(|f| f.0), frame(3 * 60_000).map(|f| f.0), frame(7 * DAY)), (Some("15m"), Some("1h"), Some("1d"), Some("1m"), None));
        let b = |k: i64, o: f64, c: f64| Bar { t: T0 + k * HOUR, o, h: o.max(c) + 1.0, l: o.min(c) - 1.0, c, v: 1.0 };
        let j = joined(&[b(0, 10.0, 12.0), b(1, 12.0, 9.0), b(2, 9.0, 9.5)], 2 * HOUR);
        assert_eq!(j.iter().map(|b| (b.t, b.o, b.h, b.l, b.c, b.v)).collect::<Vec<_>>(), [(T0, 10.0, 13.0, 8.0, 9.0, 2.0), (T0 + 2 * HOUR, 9.0, 10.5, 8.0, 9.5, 1.0)]);
    }
}
