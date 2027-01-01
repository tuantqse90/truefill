//! `paper.*`: bots running on live bars with pretend money.
//!
//! The engine is in `paper_run.rs` (the tester run forward: fetch the bars that closed, run the bot on them, the
//! new trades are the fills). This file is what the screens ask: start one, the account, one bot, stop, start
//! again, delete, and the figures of the menu bar item. Nothing here or there sends an order to a venue.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::{json, Map, Value};
use truefill_data as data;

use crate::ctx::{bad, flag, missing, num_or, safe_name, str_of, Fail, Host, Key, Res};

#[path = "paper_run.rs"]
pub(crate) mod run;

pub use run::{advance, drive, resume, Bot, Fill, Paper, Seg};

const DAY: f64 = 86_400_000.0;
/// More paper bots than this is a mistake, not a plan.
const MOST: usize = 50;

pub fn call(h: &Arc<Host>, verb: &str, a: &Value) -> Res {
    // the loop starts with the first question when the app's owner has not started it
    run::resume(h);
    // a bot published from here sends its paper trades from a thread of its own (`publish.rs`)
    super::publish::wake(h);
    match verb {
        "plan" => plan(h, a),
        "start" => start(h, a),
        "list" => list(h, a),
        "get" => get(h, a),
        "stop" => stop(h, a),
        "again" => again(h, a),
        "pause" => hand(h, a, "pause"),
        "resume" => hand(h, a, "resume"),
        "close" => hand(h, a, "close"),
        "delete" => delete(h, a),
        "retry" => retry(h, a),
        "summary" => summary(h),
        _ => super::unknown("paper", verb),
    }
}

fn f(v: &Value, k: &str) -> f64 { v[k].as_f64().unwrap_or(0.0) }
fn venue_name(id: &str) -> &str { match id { "lighter" => "Lighter", "hyperliquid" => "Hyperliquid", "binance" => "Binance", "okx" => "OKX", "kuru" => "Kuru", super::import::VENUE => super::import::NAME, other => other } }
/// `H1` for `1h`: the way the screens name a timeframe.
pub fn tf_name(tf: &str) -> String {
    let (n, u) = tf.split_at(tf.len().saturating_sub(1));
    if n.chars().all(|c| c.is_ascii_digit()) && !n.is_empty() { format!("{}{n}", u.to_uppercase()) } else { tf.to_string() }
}

// ---- before a start: what would run, and whether it can

fn market_for(h: &Arc<Host>, a: &Value, file: &str) -> Result<Key, Fail> {
    if a["market"].is_object() { return h.key(a); }
    serde_json::from_value(super::bots::market_of(h, file)).map_err(|_| bad("market is {venue, symbol, tf}"))
}

/// The money a run of a bot is made on. Two runs say something of each other only on the same one: a bot that buys for dollars
/// makes the same dollars on any deposit, leverage multiplies every order, and the fee is taken off every trade.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Account { cap: f64, lev: f64, fee: f64, funding: bool }

impl Account {
    /// The one a saved test ran on: the fee is the one it paid, whoever set it. A test from before there was leverage has none.
    fn of(t: &Value) -> Option<Account> {
        Some(Account { cap: t["cap"].as_f64()?, lev: t["lev"].as_f64().unwrap_or(1.0), fee: t["fee"].as_f64()?, funding: t["funding"].as_bool().unwrap_or(true) })
    }

    /// What sets a test on this account apart from a paper bot on `bot`, as a sentence. Nothing when both ran on the same.
    fn unlike(&self, bot: &Account) -> Option<String> {
        let near = |a: f64, b: f64| (a - b).abs() <= 1e-6 * a.abs().max(b.abs());
        let num = |x: f64| { let s = format!("{x:.4}"); s.trim_end_matches('0').trim_end_matches('.').to_string() };
        let usd = |x: f64| run::usd0(x).trim_start_matches('+').to_string();
        let charged = |on: bool| if on { "funding" } else { "no funding" }.to_string();
        let mut v: Vec<(String, String)> = Vec::new();
        if !near(self.cap, bot.cap) { v.push((format!("a deposit of {}", usd(self.cap)), usd(bot.cap))); }
        if !near(self.lev, bot.lev) { v.push((format!("{}x leverage", num(self.lev)), format!("{}x", num(bot.lev)))); }
        if !near(self.fee, bot.fee) { v.push((format!("a fee of {}%", num(self.fee * 100.0)), format!("{}%", num(bot.fee * 100.0)))); }
        if self.funding != bot.funding { v.push((charged(self.funding), charged(bot.funding))); }
        if v.is_empty() { return None; }
        let (test, paper): (Vec<String>, Vec<String>) = v.into_iter().unzip();
        Some(format!("No comparison: its last test had {}, this bot has {}.", test.join(" and "), paper.join(" and ")))
    }
}

/// The accounts of the saved tests looked at so far, by id: a saved test does not change, and its file can be large.
#[derive(Default)]
struct Accounts(Mutex<HashMap<String, Account>>);

fn account_of(h: &Host, id: &str) -> Option<Account> {
    let seen = h.state::<Accounts>();
    if let Some(a) = seen.0.lock().unwrap().get(id) { return Some(*a); }
    let a = Account::of(&h.read::<Value>(&format!("tests/{id}.json"))?)?;
    seen.0.lock().unwrap().insert(id.to_string(), a);
    Some(a)
}

/// The newest saved test of a bot file on this market: what the test promised. With `values`, the newest one that
/// ran with those numbers, so a paper bot is never held against a test of other numbers. With `on`, the newest one on that
/// account too.
fn last_test(h: &Host, file: &str, key: &Key, values: Option<&Map<String, Value>>, on: Option<&Account>) -> Value {
    let same = |t: &Value| values.is_none_or(|v| v.iter().all(|(k, x)| match (x.as_f64(), t["params"][k].as_f64()) {
        (Some(a), Some(b)) => (a - b).abs() <= 1e-9 * a.abs().max(1.0),
        _ => *x == t["params"][k],
    }));
    let account = |t: &Value| t["id"].as_str().and_then(|id| account_of(h, id));
    let fits = |t: &Value| on.is_none_or(|on| account(t).is_some_and(|a| a.unlike(on).is_none()));
    let Some(t) = super::test::lines(h).into_iter().find(|t| t["file"] == file && t["market"] == json!(key) && same(t) && fits(t)) else { return Value::Null };
    let a = account(&t);
    let (net, days) = (f(&t, "net"), f(&t, "days"));
    json!({ "id": t["id"], "t": t["t"], "net": net, "n": t["n"], "days": days, "dd": t["dd"], "win": t["win"], "unseen": t["unseen"], "score": t["score"], "of": t["of"],
        "params": t["params"], "cap": a.map(|a| a.cap), "lev": a.map_or(1.0, |a| a.lev), "fee": a.map(|a| a.fee), "funding": a.is_none_or(|a| a.funding),
        "per_day": if days > 0.0 { Some(net / days) } else { None } })
}

/// Bars behind now from which a market that is downloading is not started on yet.
const FAR_BARS: i64 = 500;

/// Why a bot can not start on a market, said for the person: `{code: code | market | data | arriving | maker, message}`.
fn problem(h: &Host, about: &Value, bot: Option<&Value>, key: &Key) -> Option<Value> {
    if !about["error"].is_null() {
        let line = about["error"]["line"].as_u64().map(|l| format!(" on line {l}")).unwrap_or_default();
        return Some(json!({ "code": "code", "message": format!("The code stops{line}: {}", about["error"]["message"].as_str().unwrap_or("it has an error")) }));
    }
    if let Some(call) = bot.and_then(|b| b["figures"][0].as_str()) {
        return Some(json!({ "code": "code", "message": format!("{call}() {}, so a paper bot can not use it.", truefill_core::ind::NOT_LIVE) }));
    }
    if bot.is_none() {
        // a file of maker bots: they quote on the live book on paper, from Market making
        if let Some(name) = about["makers"][0]["name"].as_str() {
            return Some(json!({ "code": "maker", "message": format!("{name} is a maker bot: Market making runs it on paper, quoting on the live book.") }));
        }
        return Some(json!({ "code": "code", "message": "This file has no bot in it." }));
    }
    if key.venue == super::import::VENUE { return Some(json!({ "code": "market", "message": "A paper bot needs a venue that sends it new bars. This market came from a file." })); }
    let Some(v) = data::venue(&key.venue) else { return Some(json!({ "code": "market", "message": format!("There is no venue called {}.", key.venue) })) };
    if data::step_ms(&key.tf).is_none() || !v.timeframes().contains(&key.tf.as_str()) {
        return Some(json!({ "code": "market", "message": format!("{} does not serve {} candles.", v.name(), tf_name(&key.tf)) }));
    }
    let Some(held) = h.store.info(&key.venue, &key.symbol, &key.tf) else {
        return Some(json!({ "code": "data", "message": format!("{} {} on {} is not on {} yet.", key.symbol, tf_name(&key.tf), v.name(), crate::ctx::HERE) }));
    };
    // A download hands its pages oldest first: until it ends the last bar here can be months old, and the bot's screen
    // would show that bar's price as today's. A market that is only being brought up to date is close enough to start on.
    let far = data::step_ms(&key.tf).is_some_and(|step| h.state::<Paper>().now() - held.last > FAR_BARS * step);
    if let Some(share) = super::market::arriving(h, key).filter(|_| far) {
        return Some(json!({ "code": "arriving", "message": format!("{} {} is still downloading, {:.0}% so far. The bot can start when it is here.", key.symbol, tf_name(&key.tf), share * 100.0) }));
    }
    None
}

fn pick<'a>(about: &'a Value, name: Option<&str>) -> Option<&'a Value> {
    let bots = about["bots"].as_array()?;
    match name { Some(n) => bots.iter().find(|b| b["name"] == n), None => bots.first() }
}

/// What Start on paper shows: the bot, its market, the money, the parameters it will run with, what its test said.
fn plan(h: &Arc<Host>, a: &Value) -> Res {
    let st = h.state::<Paper>();
    let file = safe_name(str_of(a, "file")?, ".py")?;
    let about = super::bots::describe(h, &file)?;
    let bot = pick(&about, a["name"].as_str());
    let key = market_for(h, a, &file)?;
    let set = super::app::settings(h);
    let now = st.now();
    let step = data::step_ms(&key.tf).unwrap_or(3_600_000);
    let test = last_test(h, &file, &key, None, None);
    // the parameters of the test it shows, else the ones the code says
    let params: Vec<Value> = bot.and_then(|b| b["params"].as_array()).map(|ps| ps.iter().map(|p| {
        let tested = p["name"].as_str().map(|n| &test["params"][n]).filter(|v| !v.is_null());
        json!({ "name": p["name"], "value": tested.unwrap_or(&p["value"]), "percent": p["percent"], "whole": p["whole"] })
    }).collect()).unwrap_or_default();
    let same: Vec<Value> = st.bots.lock().unwrap().values().filter(|b| b.file == file && b.market == key && b.running()).map(|b| json!(b.id)).collect();
    Ok(json!({
        "file": file, "name": bot.map(|b| b["name"].clone()), "market": key, "venue_name": venue_name(&key.venue),
        "cash": set["cash"], "fee": super::app::taker_fee(h, &key.venue, &key.symbol).unwrap_or(0.00028),
        // a paper bot runs as its test ran
        "lev": test["lev"].as_f64().unwrap_or(1.0), "funding": test["funding"].as_bool().unwrap_or(true),
        "params": params, "from_test": !test.is_null(), "test": test,
        "now": now, "step": step, "first_bar": now.div_euclid(step) * step + step, "first_close": now.div_euclid(step) * step + 2 * step,
        "problem": problem(h, &about, bot, &key), "running": same,
    }))
}

fn start(h: &Arc<Host>, a: &Value) -> Res {
    let st = h.state::<Paper>();
    let file = safe_name(str_of(a, "file")?, ".py")?;
    let code = super::helpers::Code::read(&super::bots::path(h, &file)?);
    if code.own.is_empty() { return Err(missing(format!("there is no bot file {file}"))); }
    let about = super::bots::describe(h, &file)?;
    let key = market_for(h, a, &file)?;
    let bot = pick(&about, a["name"].as_str());
    if let Some(p) = problem(h, &about, bot, &key) {
        let m = p["message"].as_str().unwrap_or("It can not start.").to_string();
        return Err(if matches!(p["code"].as_str(), Some("data" | "arriving")) { missing(m) } else { bad(m) });
    }
    let bot = bot.ok_or_else(|| bad("This file has no bot in it."))?;
    let name = bot["name"].as_str().unwrap_or("Bot").to_string();
    let step = data::step_ms(&key.tf).ok_or_else(|| bad("that timeframe is not known"))?;
    let params = if a["params"].is_object() { a["params"].clone() } else { json!({}) };
    let known: Vec<&Value> = bot["params"].as_array().map(|p| p.iter().collect()).unwrap_or_default();
    if let Some(k) = params.as_object().and_then(|o| o.keys().find(|k| !known.iter().any(|p| p["name"] == k.as_str()))) { return Err(bad(format!("{name} has no parameter called {k}"))); }
    let set = super::app::settings(h);
    let cap = num_or(a, "cap", set["cash"].as_f64().unwrap_or(10_000.0));
    if !(1.0..=1e9).contains(&cap) { return Err(bad("Paper money is between $1 and $1,000,000,000.")); }
    let fee = a["fee"].as_f64().or_else(|| super::app::taker_fee(h, &key.venue, &key.symbol)).unwrap_or(0.00028);
    let limit = num_or(a, "limit", 0.0);
    if !(0.0..=0.95).contains(&limit) { return Err(bad("The loss limit is a share between 0 and 0.95.")); }
    if st.bots.lock().unwrap().len() >= MOST { return Err(bad(format!("{MOST} paper bots is the most. Delete one first."))); }

    let id = h.id();
    super::helpers::keep(&code, &h.path(&format!("paper/{id}.py")))?;
    let now = st.now();
    // it decides for the first time when the bar that is forming now has closed, and fills at the open after it
    let t0 = now.div_euclid(step) * step + step;
    let values: Map<String, Value> = known.iter().filter_map(|p| p["name"].as_str().map(|n| (n.to_string(), params.get(n).cloned().unwrap_or_else(|| p["value"].clone())))).collect();
    let test = last_test(h, &file, &key, Some(&values), None);
    // it runs as its last test ran, unless told otherwise
    let lev = num_or(a, "lev", test["lev"].as_f64().unwrap_or(1.0));
    if !(lev >= 1.0 && lev <= super::test::LEV_MOST) { return Err(bad(format!("Leverage is between 1x and {:.0}x.", super::test::LEV_MOST))); }
    let funding = a["funding"].as_bool().unwrap_or_else(|| test["funding"].as_bool().unwrap_or(true));
    let b = Bot { id: id.clone(), test, file, name, market: key, params, values: Value::Object(values), cap, fee, lev, funding, limit, created: now, state: "running".into(), why: String::new(),
        error: Value::Null, segs: vec![Seg { t0, cap, ..Seg::default() }], log: Vec::new(), printed: String::new(), gen: st.next_gen() };
    run::save(h, &b)?;
    let view = brief(&b, &st, now);
    st.bots.lock().unwrap().insert(id.clone(), b);
    h.emit("paper", json!({ "what": "state", "id": id }));
    Ok(json!({ "id": id, "bot": view }))
}

// ---- what a bot looks like to a screen

fn share(v: &Value) -> Option<f64> { v.as_f64().filter(|x| *x > 0.0 && *x < 1.0) }

/// The open position, valued at the venue's price when one was heard since the last close, else at the last close.
/// Its profit is after the entry fee and the funding paid so far (the exit fee is paid when it closes).
pub(crate) fn position(b: &Bot, st: &Paper) -> Option<Value> {
    let t = b.open()?;
    let (side, q, entry, last) = (t["side"].as_i64()? as f64, f(t, "q"), f(t, "inp"), f(t, "out"));
    let last_t = b.last_bar().map(|x| x + b.step()).unwrap_or(0);
    let (price, price_t, live) = match st.price(&b.market.venue, &b.market.symbol) { Some((p, at)) if at >= last_t => (p, at, true), _ => (last, last_t, false) };
    let (fee, fund) = (q * entry * b.fee, f(t, "fund"));
    // the bot's own `stop` and `take` parameters, the way the library's bots pass them to buy() and sell()
    // the levels the tester wrote on the trade; a stretch run before it wrote them has the bot's own `stop` and `take`
    let stop = t["stop"].as_f64().or_else(|| share(&b.values["stop"]).map(|s| entry * (1.0 - side * s)));
    let take = t["take"].as_f64().or_else(|| share(&b.values["take"]).map(|s| entry * (1.0 + side * s)));
    Some(json!({ "side": side as i64, "q": q, "entry": entry, "t": t["t_in"], "price": price, "price_t": price_t, "live": live, "last": last,
        "profit": side * q * (price - entry) - fee - fund, "fee": fee, "fund": fund, "stop": stop, "take": take }))
}

/// Where a paper position is handed over: Chord's ticket, its orders that run later and its perp ticket, filled in by a
/// link the person opens in their browser and places there themselves (Chord's `docs/seams.md` 23 (f): the link's shape
/// may only grow there). Nothing is sent from Truefill.
const HAND_OFF: &str = "https://getchord.xyz/ask";

/// A price as a link writes it: six significant figures, never e-notation, no trailing zeros.
fn price_text(x: f64) -> String {
    let places = (5 - x.abs().log10().floor() as i32).clamp(0, 18) as usize;
    let s = format!("{x:.places$}");
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

/// A running bot's position as links to Chord, where the same trade can be placed: a LONG on Kuru (spot on Monad, chain
/// 143: buy the same dollars of the token now, its stop and take as sales that wait for their price; a short can not be
/// held on spot) or either side on Lighter (Chord's perps run on Lighter, on its exchange on Robinhood Chain: the same
/// coin's market there, a book apart from the one read here; open the same side, the same dollars at the same leverage;
/// Chord's perp ticket takes no stop or take, so none is linked). A position on Hyperliquid, Binance or OKX gets none:
/// Chord does not trade perps on those venues, and a market of another venue would not be the same trade.
fn hand_off(b: &Bot, pos: &Option<Value>) -> Value {
    let Some(p) = pos else { return Value::Null };
    if !b.running() {
        return Value::Null;
    }
    let (side, worth) = (f(p, "side"), f(p, "q") * f(p, "price"));
    match b.market.venue.as_str() {
        "kuru" if side > 0.0 => {
            let Some(token) = data::Kuru::new().token(&b.market.symbol) else { return Value::Null };
            links(token, worth, p["stop"].as_f64(), p["take"].as_f64())
        }
        "lighter" if side != 0.0 => perp_link(&b.market.symbol, side > 0.0, worth, b.lev),
        _ => Value::Null,
    }
}

/// Dollars as a link carries them: rounded down to the cent, or None outside what Chord takes in a link ($0.01 to $100,000).
fn link_usd(x: f64) -> Option<f64> {
    let usd = (x * 100.0).floor() / 100.0;
    (0.01..=100_000.0).contains(&usd).then_some(usd)
}

/// The links of a long position worth `worth` dollars of `token`.
fn links(token: &str, worth: f64, stop: Option<f64>, take: Option<f64>) -> Value {
    let Some(usd) = link_usd(worth) else { return Value::Null };
    let order = |when: &str, price: Option<f64>| {
        price.filter(|x| x.is_finite() && *x > 0.0).map(|x| format!("{HAND_OFF}/orders?new=limit&chain=143&token={token}&side=sell&when={when}&price={}&usd={usd:.2}&from=truefill", price_text(x)))
    };
    json!({
        "kind": "spot",
        "usd": usd,
        "open": format!("{HAND_OFF}/trade/{token}?chain=143&side=buy&usd={usd:.2}&from=truefill"),
        "stop": order("below", stop),
        "take": order("above", take),
    })
}

/// The link of a perp position worth `worth` dollars of `symbol` at `lev`: Chord's perp ticket opens on the market, the side,
/// the dollars put in (the position over the leverage, what its amount means) and the leverage. Chord takes 1x to 100x in a
/// link and picks the nearest its market offers at or under it, saying so.
fn perp_link(symbol: &str, long: bool, worth: f64, lev: f64) -> Value {
    let symbol_ok = !symbol.is_empty() && symbol.len() <= 20 && symbol.chars().all(|c| c.is_ascii_alphanumeric());
    if !symbol_ok || !(1.0..=100.0).contains(&lev) {
        return Value::Null;
    }
    // the link carries the dollars put in, the card shows the position too
    let (lev, usd) = ((lev * 100.0).floor() / 100.0, (worth * 100.0).floor() / 100.0);
    let Some(margin) = link_usd(worth / lev) else { return Value::Null };
    let side = if long { "long" } else { "short" };
    let lev_text = price_text(lev);
    json!({
        "kind": "perp",
        "side": side,
        "usd": usd,
        "margin": margin,
        "lev": lev,
        "open": format!("{HAND_OFF}/perp/{symbol}?side={side}&usd={margin:.2}&lev={lev_text}&from=truefill"),
        "stop": Value::Null,
        "take": Value::Null,
    })
}

/// What the bot is worth now: its value at the last close, the open position moved to the price shown.
fn worth(b: &Bot, pos: &Option<Value>) -> f64 {
    b.value() + pos.as_ref().map(|p| f(p, "side") * f(p, "q") * (f(p, "price") - f(p, "last"))).unwrap_or(0.0)
}

fn brief(b: &Bot, st: &Paper, now: i64) -> Value {
    let pos = position(b, st);
    let value = worth(b, &pos);
    let step = b.step();
    // a running bot whose venue does not answer is waiting
    let link = if b.running() { st.link(&b.market.venue) } else { None };
    let (state, why, since) = match &link { Some(l) => ("waiting", l.why.clone(), Some(l.since)), None => (b.state.as_str(), b.why.clone(), None) };
    json!({
        "id": b.id, "name": b.name, "file": b.file, "market": b.market, "venue_name": venue_name(&b.market.venue), "state": state, "why": why, "since": since, "paused": b.paused(),
        // the bars it missed come first: a press waits for them
        "behind": b.running() && st.behind(b, st.pressed(b)), "closing": b.told("close"), "stopping": b.told("stop"),
        "cap": b.cap, "value": value, "net": value - b.cap, "limit": b.limit, "fee": b.fee, "lev": b.lev, "funding": b.funding, "created": b.created, "t0": b.segs.first().map(|s| s.t0),
        "last_bar": b.last_bar(), "bars": b.bars(), "step": step, "next_close": if b.running() { Some(now.div_euclid(step) * step + step) } else { None },
        "trades": b.closed().len(), "hand_off": hand_off(b, &pos), "position": pos, "error": b.error, "params": if b.values.is_object() { &b.values } else { &b.params },
    })
}

fn fill_row(b: &Bot, x: &Fill) -> Value {
    json!({ "t": x.t, "id": b.id, "name": b.name, "symbol": b.market.symbol, "kind": x.kind, "side": x.side, "price": x.price, "q": x.q, "net": x.net, "why": x.why })
}

/// Every entry and exit of every paper bot, oldest first, as a CSV a spreadsheet opens (the export's `journal.csv`).
pub fn journal_csv(h: &Arc<Host>) -> String {
    run::resume(h);
    let st = h.state::<Paper>();
    let g = st.bots.lock().unwrap();
    let mut rows: Vec<(i64, String)> = Vec::new();
    for b in g.values() {
        for x in b.fills() {
            let (y, m, d, hh, mm) = super::test::civil(x.t);
            let cell = |s: &str| if s.contains(',') || s.contains('"') { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() };
            rows.push((x.t, format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02},{},{},{},{},{},{},{},{},{}\n", cell(&b.name), cell(&b.market.symbol), b.market.tf, venue_name(&b.market.venue),
                if x.kind == "in" { "open" } else { "close" }, if x.side > 0 { "long" } else { "short" }, x.price, x.q,
                [x.net.map(|n| format!("{n:.2}")).unwrap_or_default(), cell(&x.why)].join(","))));
        }
    }
    rows.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let mut out = String::from("Time (UTC),Bot,Market,Timeframe,Venue,Action,Side,Price,Size,Net,Why\n");
    for (_, r) in rows { out.push_str(&r); }
    out
}

fn trade_row(b: &Bot, t: &Value, ended: bool) -> Value {
    // closed at its bar's close (the bot was stopped, or the person closed it by hand): the tester dates it by the bar's open
    let step = if ended || t["why"] == "By hand" { b.step() } else { 0 };
    json!({ "id": b.id, "name": b.name, "symbol": b.market.symbol, "side": t["side"], "q": t["q"], "entry": t["inp"], "exit": t["out"], "t_in": t["t_in"],
        "t_out": t["t_out"].as_i64().map(|x| x + step), "why": if ended { json!("Stopped") } else { t["why"].clone() }, "net": t["net"], "fee": t["fee"], "fund": t["fund"] })
}

/// The value of the account over time: every bot's value added up, a bot counting its paper money before it began.
struct Curves(Vec<(f64, Vec<(i64, f64)>)>);

impl Curves {
    fn of(bots: &[&Bot]) -> Curves { Curves(bots.iter().map(|b| (b.cap, b.curve())).collect()) }
    fn at(&self, t: i64) -> f64 {
        self.0.iter().map(|(cap, pts)| { let k = pts.partition_point(|p| p.0 <= t); if k == 0 { *cap } else { pts[k - 1].1 } }).fold(0.0, |a, x| a + x)
    }
    /// At most `most` points, evenly picked from every moment a bot's value changed.
    fn series(&self, from: Option<i64>, most: usize) -> (Vec<i64>, Vec<f64>) {
        let mut ts: Vec<i64> = self.0.iter().flat_map(|(_, p)| p.iter().map(|x| x.0)).collect();
        if let Some(t) = from { ts.push(t); }
        ts.sort_unstable();
        ts.dedup();
        if ts.len() > most { let n = ts.len(); ts = (0..most).map(|k| ts[k * (n - 1) / (most - 1)]).collect(); ts.dedup(); }
        let mut at = vec![0usize; self.0.len()];
        let vs = ts.iter().map(|t| self.0.iter().enumerate().map(|(j, (cap, pts))| {
            while at[j] < pts.len() && pts[at[j]].0 <= *t { at[j] += 1; }
            if at[j] == 0 { *cap } else { pts[at[j] - 1].1 }
        }).fold(0.0, |a, x| a + x)).collect();
        (ts, vs)
    }
}

/// The paper account: the total, every bot, the open positions, the latest fills, the trades that are over, and
/// the venues that are not answering. `live: true` also asks the loop for the venues' prices.
fn list(h: &Arc<Host>, a: &Value) -> Res {
    let st = h.state::<Paper>();
    if flag(a, "live") { st.want_live(); }
    let now = st.now();
    let g = st.bots.lock().unwrap();
    let mut bots: Vec<&Bot> = g.values().collect();
    bots.sort_by_key(|b| (b.created, b.id.clone()));
    let rows: Vec<Value> = bots.iter().map(|b| brief(b, &st, now)).collect();
    // folded from 0.0: the sum of nothing is -0.0 in Rust, and a screen would write it as it is
    let (cap, value): (f64, f64) = (bots.iter().map(|b| b.cap).fold(0.0, |a, x| a + x), rows.iter().map(|r| f(r, "value")).fold(0.0, |a, x| a + x));
    let curves = Curves::of(&bots);
    let since = bots.iter().filter_map(|b| b.segs.first().map(|s| s.t0)).min();
    let (mut ts, mut vs) = curves.series(since, 500);
    if !bots.is_empty() { ts.push(now.max(ts.last().copied().unwrap_or(now))); vs.push(value); }

    let positions: Vec<Value> = bots.iter().zip(&rows).filter(|(_, r)| !r["position"].is_null()).map(|(b, r)| {
        let mut p = r["position"].clone();
        p["id"] = json!(b.id); p["name"] = json!(b.name); p["symbol"] = json!(b.market.symbol); p["venue"] = json!(b.market.venue); p["state"] = r["state"].clone();
        p
    }).collect();
    let mut journal: Vec<Value> = bots.iter().flat_map(|b| b.fills().iter().map(|x| fill_row(b, x)).collect::<Vec<_>>()).collect();
    journal.sort_by_key(|x| -x["t"].as_i64().unwrap_or(0));
    journal.truncate(60);
    let mut closed: Vec<Value> = bots.iter().flat_map(|b| b.closed().into_iter().map(|(t, ended)| trade_row(b, t, ended)).collect::<Vec<_>>()).collect();
    let n_closed = closed.len();
    closed.sort_by_key(|x| -x["t_out"].as_i64().unwrap_or(0));
    closed.truncate(200);
    let offline: Vec<Value> = st.links().into_iter().filter_map(|(venue, l)| {
        let n = bots.iter().filter(|b| b.running() && b.market.venue == venue).count();
        (n > 0).then(|| json!({ "venue": venue, "name": venue_name(&venue), "since": l.since, "why": l.why, "code": l.code, "bots": n }))
    }).collect();
    Ok(json!({
        "now": now, "bots": rows, "positions": positions, "journal": journal, "closed": closed, "closed_total": n_closed, "offline": offline,
        "total": { "cap": cap, "value": value, "net": value - cap, "day": value - curves.at(now - DAY as i64), "since": since, "running": bots.iter().filter(|b| b.running()).count() },
        "eq": { "t": ts, "v": vs, "base": cap },
    }))
}

/// What the menu bar item shows: the paper total at a glance. `title` is missing while no bot runs.
fn summary(h: &Arc<Host>) -> Res {
    let st = h.state::<Paper>();
    let now = st.now();
    let g = st.bots.lock().unwrap();
    let mut bots: Vec<&Bot> = g.values().collect();
    bots.sort_by_key(|b| (b.created, b.id.clone()));
    let rows: Vec<Value> = bots.iter().map(|b| { let r = brief(b, &st, now); json!({ "id": b.id, "name": b.name, "symbol": b.market.symbol, "state": r["state"], "net": r["net"] }) }).collect();
    let running = bots.iter().filter(|b| b.running()).count();
    let cap: f64 = bots.iter().map(|b| b.cap).fold(0.0, |a, x| a + x);
    let net: f64 = rows.iter().map(|r| f(r, "net")).fold(0.0, |a, x| a + x);
    Ok(json!({ "title": (running > 0).then(|| run::usd0(net)), "running": running, "bots": rows, "cap": cap, "value": cap + net, "net": net,
        "since": bots.iter().filter_map(|b| b.segs.first().map(|s| s.t0)).min(), "waiting": st.links().iter().map(|(v, _)| venue_name(v).to_string()).collect::<Vec<_>>() }))
}

// ---- one bot

/// What a saved test says about stretches as long as the paper run, kept by bot until the run grows by a bar or another test
/// is the one to look at.
#[derive(Default)]
struct Versus(Mutex<HashMap<String, (usize, Value, Value)>>);

/// Paper against what the test promised: the average a day of each, and where the paper run stands among every
/// stretch of the same length inside the test (`rank` = the share of them it beats, `bins` = how they spread). The test is one
/// on the paper bot's own account. When there is none, there is no figure, and `differs` says what sets its last test apart.
fn versus(h: &Host, b: &Bot) -> Value {
    let bars = b.bars();
    let days = bars as f64 * b.step() as f64 / DAY;
    let net = b.value() - b.cap;
    // an average a day is said once the run is a day long: before that it would be a guess stretched out
    let paper = json!({ "net": net, "days": days, "bars": bars, "per_day": if days >= 1.0 { Some(net / days) } else { None } });
    // the test it was started from, else the newest one with its numbers: one saved after the bot started is its test too
    let mine = Account { cap: b.cap, lev: b.lev, fee: b.fee, funding: b.funding };
    let account = |t: &Value| t["id"].as_str().and_then(|id| account_of(h, id)).or_else(|| Account::of(t));
    let last = |on: Option<&Account>| last_test(h, &b.file, &b.market, b.values.as_object(), on);
    let of = if account(&b.test).is_some_and(|a| a.unlike(&mine).is_none()) { b.test.clone() } else { last(Some(&mine)) };
    if of.is_null() {
        let newest = last(None);
        let differs = account(if newest.is_null() { &b.test } else { &newest }).and_then(|a| a.unlike(&mine));
        return json!({ "paper": paper, "test": null, "spread": null, "differs": differs });
    }
    let test = json!({ "id": of["id"], "t": of["t"], "net": f(&of, "net"), "days": of["days"], "n": of["n"], "per_day": of["per_day"] });
    let cache = h.state::<Versus>();
    if let Some((n, id, v)) = cache.0.lock().unwrap().get(&b.id) { if *n == bars && *id == of["id"] { return json!({ "paper": paper, "test": test, "spread": v, "differs": null }); } }
    let spread = (|| {
        if bars == 0 { return None; }
        let full: Value = h.read(&format!("tests/{}.json", of["id"].as_str()?))?;
        if full["market"]["tf"] != b.market.tf.as_str() { return None; }
        let eq: Vec<f64> = full["all"]["eq"].as_array()?.iter().filter_map(|x| x.as_f64()).collect();
        if eq.len() < bars + 12 { return None; }
        let stride = (bars / 28).max(1);
        let rs: Vec<f64> = (0..eq.len() - bars).step_by(stride).filter(|j| eq[*j] > 0.0).map(|j| eq[j + bars] / eq[j] - 1.0).collect();
        let (lo, hi) = rs.iter().fold((f64::MAX, f64::MIN), |(a, z), x| (a.min(*x), z.max(*x)));
        if rs.len() < 8 || !(hi > lo) { return None; }
        let me = net / b.cap;
        let nb = 26usize;
        let bin = |x: f64| (((x - lo) / (hi - lo) * nb as f64).floor().max(0.0) as usize).min(nb - 1);
        let mut bins = vec![0u32; nb];
        for x in &rs { bins[bin(*x)] += 1; }
        Some(json!({ "rank": rs.iter().filter(|x| **x < me).count() as f64 / rs.len() as f64, "lo": lo, "hi": hi, "bins": bins, "me": bin(me), "n": rs.len(), "bars": bars, "days": days }))
    })();
    let spread = json!(spread);
    cache.0.lock().unwrap().insert(b.id.clone(), (bars, of["id"].clone(), spread.clone()));
    json!({ "paper": paper, "test": test, "spread": spread, "differs": null })
}

fn the_id(a: &Value) -> Result<String, Fail> { safe_name(str_of(a, "id")?, "") }

/// One paper bot: its bars with the fills on them, equity since the start, paper against the test, the orders,
/// the trades, the bot's own log.
fn get(h: &Arc<Host>, a: &Value) -> Res {
    let st = h.state::<Paper>();
    let id = the_id(a)?;
    if flag(a, "live") { st.want_live(); }
    let now = st.now();
    let b = st.bots.lock().unwrap().get(&id).cloned().ok_or_else(|| missing("That paper bot is gone."))?;
    let step = b.step();
    let mut out = json!({ "now": now, "bot": brief(&b, &st, now), "versus": versus(h, &b), "started": b.segs.iter().map(|s| s.t0).collect::<Vec<_>>() });
    // its venue is not answering: the same line the account shows
    out["offline"] = match st.link(&b.market.venue) {
        Some(l) if b.running() => {
            let n = st.bots.lock().unwrap().values().filter(|x| x.running() && x.market.venue == b.market.venue).count();
            json!({ "venue": b.market.venue, "name": venue_name(&b.market.venue), "since": l.since, "why": l.why, "code": l.code, "bots": n })
        }
        _ => Value::Null,
    };

    let mut fills: Vec<Value> = b.fills().iter().map(|x| fill_row(&b, x)).collect();
    fills.reverse();
    fills.truncate(300);
    out["orders"] = json!(fills);
    let mut closed: Vec<Value> = b.closed().into_iter().map(|(t, ended)| trade_row(&b, t, ended)).collect();
    closed.reverse();
    closed.truncate(300);
    out["closed"] = json!(closed);
    let mut log = b.log.clone();
    log.reverse();
    out["log"] = json!(log);
    out["printed"] = json!(b.printed);

    // the bars: a lead-in before its first bar, then everything it took in (the newest 2,000 when it has run long)
    match h.data(&b.market) {
        Err(e) => { out["bars"] = Value::Null; out["bars_error"] = json!(e.message); }
        Ok(d) => {
            let first = b.segs.first().map(|s| s.t0).unwrap_or(now);
            let end = d.t.partition_point(|t| *t <= now.div_euclid(step) * step - step).max(d.t.partition_point(|t| Some(*t) <= b.last_bar()));
            let from = d.t.partition_point(|t| *t < first).saturating_sub(300).max(end.saturating_sub(2_000)).min(end);
            let ts = &d.t[from..end];
            // where its first bar stands in this window: past the end while that bar is not stored yet
            let start = match ts.last() { Some(last) if first > *last => ts.len() as i64 - 1 + (first - last) / step.max(1), _ => ts.partition_point(|t| *t < first) as i64 };
            // equity on the same bars: missing before it began, flat while it was stopped
            let mut eq: Vec<Option<f64>> = vec![None; ts.len()];
            for s in &b.segs {
                for (t, e) in s.ts.iter().zip(&s.eq) { if let Ok(i) = ts.binary_search(t) { eq[i] = Some(*e); } }
                if s.end.is_some() { if let Some(i) = s.ts.last().and_then(|t| ts.binary_search(t).ok()) { eq[i] = Some(s.cap + s.net); } }
            }
            let mut carry = None;
            for (i, e) in eq.iter_mut().enumerate() { if e.is_some() { carry = *e; } else if ts[i] >= first { *e = carry.or(Some(b.cap)); } }
            // every trade in the tester's own shape, so the chart draws them the way a report does; the one still
            // open is marked, and a position closed by a stop of the bot says so
            let last_seg = b.segs.len().saturating_sub(1);
            let trades: Vec<Value> = b.segs.iter().enumerate().flat_map(|(k, s)| s.trades.iter().map(move |t| (k, t))).map(|(k, t)| {
                let open = t["why"] == "End" && k == last_seg && b.running();
                let mut t = t.clone();
                if t["why"] == "End" && !open { t["why"] = json!("Stopped"); }
                t["open"] = json!(open);
                t
            }).collect();
            out["bars"] = json!({ "from": from, "n": ts.len(), "step": step, "t": ts, "o": d.o[from..end], "h": d.h[from..end], "l": d.l[from..end], "c": d.c[from..end], "eq": eq, "start": start, "trades": trades });
        }
    }
    Ok(out)
}

// ---- stop, start again, delete

fn each(h: &Arc<Host>, a: &Value, mut act: impl FnMut(&Paper, &mut Bot) -> Result<bool, Fail>) -> Res {
    let st = h.state::<Paper>();
    let mut changed = Vec::new();
    {
        let mut g = st.bots.lock().unwrap();
        if flag(a, "all") {
            for b in g.values_mut() { if act(&st, b).unwrap_or(false) { run::save(h, b)?; changed.push(b.id.clone()); } }
        } else {
            let b = g.get_mut(&the_id(a)?).ok_or_else(|| missing("That paper bot is gone."))?;
            if act(&st, b)? { run::save(h, b)?; changed.push(b.id.clone()); }
        }
    }
    for id in &changed { h.emit("paper", json!({ "what": "state", "id": id })); }
    list(h, &json!({}))
}

/// Stop a bot (`{id}`) or every running one (`{all: true}`). What it holds is closed at the last close, the way the
/// tester closes a test: the stretch is over. A bot that still has bars to take in (the app was closed, its venue was
/// away) takes them in first, so the stretch ends when the person ended it; stopped once more it stops at once.
fn stop(h: &Arc<Host>, a: &Value) -> Res {
    each(h, a, |st, b| {
        if !b.running() { return Ok(false); }
        let t = st.pressed(b);
        if b.told("stop") || !st.behind(b, t) { b.stop(st); } else {
            b.segs.last_mut().expect("it runs").hands.push((t, "stop".into()));
            b.gen = st.next_gen();
        }
        Ok(true)
    })
}

/// What a person does to a running bot by hand (`{id}`, or `{all: true}` for pause and resume). `pause`: it is
/// shown no new bar, what it holds keeps its stop and take; `resume`: it is shown bars again from the next one;
/// `close`: what it holds is closed at the last close and the bot goes on. The tester is run again at once on the
/// bars already taken in, so the answer shows it. A bot that is behind takes the bars it missed in first: the press
/// counts from the last bar that has closed, never from the last one the bot had seen (a morning's Pause once held
/// for the whole night before it).
fn hand(h: &Arc<Host>, a: &Value, what: &str) -> Res {
    let st = h.state::<Paper>();
    let mut changed = Vec::new();
    {
        let mut g = st.bots.lock().unwrap();
        let ids: Vec<String> = if flag(a, "all") && what != "close" { g.keys().cloned().collect() } else { vec![the_id(a)?] };
        for id in ids {
            let one = !flag(a, "all");
            let Some(b) = g.get_mut(&id) else { if one { return Err(missing("That paper bot is gone.")); } continue };
            if !b.running() { if one { return Err(bad(format!("{} is not running.", b.name))); } continue; }
            let (paused, holds, t) = (b.paused(), b.open().is_some(), st.pressed(b));
            match what {
                _ if b.told("stop") => continue,
                "close" if b.told("close") => continue,
                "pause" if paused => continue,
                "resume" if !paused => continue,
                "close" if !holds => return Err(bad(format!("{} holds nothing now.", b.name))),
                _ => {}
            }
            let Some(s) = b.segs.last_mut() else { continue };
            s.hands.push((t, what.to_string()));
            b.gen = st.next_gen();
            run::save(h, b)?;
            changed.push(id);
        }
    }
    for id in &changed {
        run::now(h, id);
        h.emit("paper", json!({ "what": "state", "id": id }));
    }
    list(h, &json!({}))
}

/// Start a stopped bot again (`{id}`, or `{all: true}`): a new stretch from the next bar, with the balance it had.
fn again(h: &Arc<Host>, a: &Value) -> Res {
    each(h, a, |st, b| {
        if b.running() { return Ok(false); }
        if h.store.info(&b.market.venue, &b.market.symbol, &b.market.tf).is_none() { return Err(missing(format!("{} {} on {} is not on {} any more.", b.market.symbol, tf_name(&b.market.tf), venue_name(&b.market.venue), crate::ctx::HERE))); }
        let balance = b.value();
        if !(balance >= 1.0) { return Err(bad(format!("{} has no paper money left.", b.name))); }
        let (now, step) = (st.now(), b.step());
        let t0 = now.div_euclid(step) * step + step;
        match b.segs.last_mut() {
            // a stretch that never took a bar in is simply moved
            Some(s) if s.ts.is_empty() => { s.t0 = t0; s.end = None; s.hands.clear(); s.done = 0; }
            _ => b.segs.push(Seg { t0, cap: balance, ..Seg::default() }),
        }
        b.state = "running".into();
        b.why.clear();
        b.error = Value::Null;
        b.gen = st.next_gen();
        Ok(true)
    })
}

/// Delete a bot for good: its state, its code copy, its history in the account.
fn delete(h: &Arc<Host>, a: &Value) -> Res {
    let st = h.state::<Paper>();
    let id = the_id(a)?;
    st.bots.lock().unwrap().remove(&id);
    let p = h.path(&format!("paper/{id}.json"));
    if p.exists() { std::fs::remove_file(p)?; }
    super::helpers::forget(&h.path(&format!("paper/{id}.py")));
    h.state::<Versus>().0.lock().unwrap().remove(&id);
    h.emit("paper", json!({ "what": "state", "id": id }));
    list(h, &json!({}))
}

/// "Try now": ask a venue that is not answering again at once (`{venue}`, or every one that is down).
fn retry(h: &Arc<Host>, a: &Value) -> Res {
    let st = h.state::<Paper>();
    let ids: Vec<String> = match a["venue"].as_str() { Some(v) => vec![v.to_string()], None => st.links().into_iter().map(|(v, _)| v).collect() };
    for id in ids {
        st.hurry(&id);
        if st.by_hand() { continue; }
        if let Some(v) = data::venue(&id) { run::advance(h, v.as_ref()); }
    }
    list(h, a)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bot that buys for $1,000 makes $10 a day on any deposit: its test on $10,000 says nothing in percent of a paper run on $1,000.
    #[test]
    fn a_paper_bot_is_held_against_a_test_on_its_own_account_only() {
        let root = std::env::temp_dir().join(format!("truefill-versus-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let h = Host::open(crate::ctx::Config { root: root.clone(), python: "python3".into(), pythonpath: None }).unwrap();
        let market = json!({ "venue": "okx", "symbol": "SOL-USDT-SWAP", "tf": "1h" });
        // tests of 50 days and +$500, newest first, on the accounts named here
        let save = |tests: &[(&str, f64, f64, f64, bool)]| {
            let lines: Vec<Value> = tests.iter().map(|(id, cap, ..)| json!({ "id": id, "t": 1, "file": "x.py", "market": market, "params": { "fast": 9 }, "net": 500.0, "n": 40, "days": 50.0, "cap": cap })).collect();
            for (id, cap, lev, fee, funding) in tests {
                // two steps up and one down an hour, never two stretches alike
                let eq: Vec<f64> = (0..1200).map(|k| cap + 500.0 * k as f64 / 1200.0 + (k % 3) as f64 * 4.0 + (k * k % 7) as f64).collect();
                h.write(&format!("tests/{id}.json"), &json!({ "id": id, "market": market, "cap": cap, "lev": lev, "fee": fee, "funding": funding, "all": { "eq": eq } })).unwrap();
            }
            h.write("tests/index.json", &lines).unwrap();
        };
        // ten days on paper with $1,000: +$100, exactly what the test makes in ten days
        let bot = |id: &str, test: Value| -> Bot {
            let ts: Vec<i64> = (0..240).map(|k| k * 3_600_000).collect();
            serde_json::from_value(json!({ "id": id, "file": "x.py", "name": "X", "market": market, "params": {}, "values": { "fast": 9 }, "cap": 1000.0, "lev": 1.0, "fee": 0.0005, "funding": true, "created": 0, "state": "running", "test": test,
                "segs": [{ "t0": 0, "cap": 1000.0, "ts": ts, "eq": (0..240).map(|k| 1000.0 + 100.0 * (k + 1) as f64 / 240.0).collect::<Vec<_>>() }] })).unwrap()
        };
        let says = |v: &Value| (v["test"].is_null(), v["spread"].is_null(), v["differs"].as_str().unwrap_or("").to_string());

        // the only test is on another deposit: no figure, no rank, and it is said, also when the bot was started from that very test
        save(&[("ten", 10_000.0, 1.0, 0.0005, true)]);
        let from = last_test(&h, "x.py", &serde_json::from_value(market.clone()).unwrap(), None, None);
        assert_eq!((from["id"].as_str(), from["cap"].as_f64(), from["fee"].as_f64()), (Some("ten"), Some(10_000.0), Some(0.0005)));
        for (id, test) in [("a", Value::Null), ("b", from)] {
            assert_eq!(says(&versus(&h, &bot(id, test))), (true, true, "No comparison: its last test had a deposit of $10,000, this bot has $1,000.".to_string()));
        }
        // leverage, the fee it ran with, funding: each is named, and two together
        for (lev, fee, funding, words) in [(5.0, 0.0005, true, "5x leverage, this bot has 1x."), (1.0, 0.0, true, "a fee of 0%, this bot has 0.05%."), (1.0, 0.0005, false, "no funding, this bot has funding."), (5.0, 0.00028, true, "5x leverage and a fee of 0.028%, this bot has 1x and 0.05%.")] {
            let id = format!("t{lev}{fee}{funding}");
            save(&[(id.as_str(), 1000.0, lev, fee, funding)]);
            assert_eq!(says(&versus(&h, &bot("c", Value::Null))), (true, true, format!("No comparison: its last test had {words}")));
        }
        // one on its own account behind a newer one of another: that is the one, with its own dollars a day and a rank
        save(&[("five", 1000.0, 5.0, 0.0005, true), ("own", 1000.0, 1.0, 0.0005, true)]);
        let v = versus(&h, &bot("d", Value::Null));
        assert_eq!((v["test"]["id"].as_str(), v["test"]["per_day"].as_f64(), v["differs"].is_null()), (Some("own"), Some(10.0), true), "{v}");
        let rank = v["spread"]["rank"].as_f64().unwrap();
        assert!(rank > 0.0 && rank < 1.0, "the run is one of its test's own stretches: {rank}");
        // no test at all is no sentence about one
        save(&[]);
        assert_eq!(says(&versus(&h, &bot("e", Value::Null))), (true, true, String::new()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_long_position_becomes_chords_links() {
        let mon = "0x0000000000000000000000000000000000000000";
        let l = links(mon, 1234.5678, Some(0.0075), Some(0.0089));
        assert_eq!((l["kind"].as_str(), l["usd"].as_f64()), (Some("spot"), Some(1234.56)));
        assert_eq!(l["open"], "https://getchord.xyz/ask/trade/0x0000000000000000000000000000000000000000?chain=143&side=buy&usd=1234.56&from=truefill");
        assert_eq!(l["stop"], "https://getchord.xyz/ask/orders?new=limit&chain=143&token=0x0000000000000000000000000000000000000000&side=sell&when=below&price=0.0075&usd=1234.56&from=truefill");
        assert_eq!(l["take"].as_str().map(|s| s.contains("&when=above&price=0.0089&")), Some(true));
        // no stop of its own: no link for it; Chord's limits on the dollars hold
        assert!(links(mon, 50.0, None, Some(f64::NAN))["stop"].is_null() && links(mon, 50.0, None, Some(f64::NAN))["take"].is_null());
        assert!(links(mon, 0.004, None, None).is_null() && links(mon, 100_000.01, None, None).is_null());
        // every link is one the app opens
        for k in ["open", "stop", "take"] {
            assert!(super::super::app::opens_for_test(l[k].as_str().unwrap()), "{k}");
        }
    }

    #[test]
    fn a_perp_position_becomes_chords_perp_link() {
        // a short worth $1,234.5678 at 3x: $411.52 put in, as Chord's ticket counts its amount
        let l = perp_link("SOL", false, 1234.5678, 3.0);
        assert_eq!((l["kind"].as_str(), l["side"].as_str()), (Some("perp"), Some("short")));
        assert_eq!((l["usd"].as_f64(), l["margin"].as_f64(), l["lev"].as_f64()), (Some(1234.56), Some(411.52), Some(3.0)));
        assert_eq!(l["open"], "https://getchord.xyz/ask/perp/SOL?side=short&usd=411.52&lev=3&from=truefill");
        // Chord's perp ticket takes no stop or take: none is linked
        assert!(l["stop"].is_null() && l["take"].is_null());
        assert!(super::super::app::opens_for_test(l["open"].as_str().unwrap()));
        // a long at 1x: the dollars put in are the position; a leverage that is not whole is written as it is
        assert_eq!(perp_link("BTC", true, 50.0, 1.0)["open"], "https://getchord.xyz/ask/perp/BTC?side=long&usd=50.00&lev=1&from=truefill");
        assert_eq!(perp_link("ETH", true, 100.0, 2.5)["open"], "https://getchord.xyz/ask/perp/ETH?side=long&usd=40.00&lev=2.5&from=truefill");
        assert_eq!(perp_link("1000PEPE", true, 100.0, 2.0)["margin"], 50.0);
        // outside what Chord takes in a link, or a name a path should not carry: no link
        assert!(perp_link("SOL", true, 0.004, 1.0).is_null() && perp_link("SOL", true, 300_000.0, 2.0).is_null());
        assert_eq!(perp_link("SOL", true, 150_000.0, 3.0)["open"], "https://getchord.xyz/ask/perp/SOL?side=long&usd=50000.00&lev=3&from=truefill");
        assert!(perp_link("SOL", true, 0.02, 3.0).is_null(), "$0.006 put in is under a cent");
        assert!(perp_link("SOL", true, 50.0, 0.5).is_null() && perp_link("SOL", true, 50.0, 101.0).is_null());
        for bad in ["", "SOL/USDC", "SOL-PERP", "SOL?x=1", "SOL USD", "ÉTH"] {
            assert!(perp_link(bad, true, 50.0, 1.0).is_null(), "{bad}");
        }
    }

    #[test]
    fn prices_as_a_link_writes_them() {
        for (x, s) in [(0.007989, "0.007989"), (1490.6789, "1490.68"), (46221.2, "46221.2"), (0.000000475, "0.000000475"), (136.12, "136.12"), (100.0, "100")] {
            assert_eq!(price_text(x), s);
        }
    }
}
