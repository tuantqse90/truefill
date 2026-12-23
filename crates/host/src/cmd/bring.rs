//! A finished test's list of trades, from another tester's file, as the trades true fill prices. The bot itself is not
//! needed: when, which way, how much and at what price is all `truefill_fill::check_paged` asks for.
//!
//! Read here: the JSON a Freqtrade backtest writes, the trades of backtesting.py (`stats._trades.to_csv()`) and of vectorbt
//! (`pf.trades.records_readable.to_csv()`), Truefill's own Export report, and any CSV whose first line names its columns.
//!
//! What a file does not say is said in the answer, never filled in: no market (`symbol` is `None`), no time zone
//! (`zoned` is false and the times were read as UTC), a bar length worked out from the times (`step`). Then `fit` lays the
//! list on the market's candles. Price it with `truefill_fill::Cfg { exit_bar: true, .. }`: a file has a stop's last price only.

use serde_json::Value;
use truefill_core::engine::Trade;
use truefill_data::Bar;

use super::import::{bare, when};

/// The trades of one market of a file, oldest first.
#[derive(Debug)]
pub struct Market {
    /// The market as the file writes it (`BTC/USDT:USDT`), when it names one.
    pub symbol: Option<String>,
    pub trades: Vec<Trade>,
}

/// What a file held.
#[derive(Debug)]
pub struct Brought {
    /// The tester that wrote it, `None` for a CSV of no tester we know.
    pub from: Option<&'static str>,
    /// The market with the most trades first.
    pub markets: Vec<Market>,
    /// The length of a bar in ms: what the file says, else the longest bar every time in it can stand on.
    pub step: Option<i64>,
    /// Every time in the file carried its zone (or was a count since 1970).
    pub zoned: bool,
    /// The taker fee its test paid a side, as a share; `None` when the file has no fees.
    pub fee: Option<f64>,
    /// Lines that are trades, trades still open at the end (left out), lines that could not be read (the first with
    /// its number and why).
    pub rows: usize,
    pub open: usize,
    pub skipped: usize,
    pub first_bad: Option<(usize, String)>,
}

const MINUTE: i64 = 60_000;
const STEPS: [i64; 13] = [1, 3, 5, 15, 30, 60, 120, 240, 360, 480, 720, 1440, 10_080];

/// One trade as a file has it, before anything is worked out from it.
#[derive(Default)]
struct Raw {
    symbol: Option<String>,
    side: i8,
    t_in: i64,
    t_out: i64,
    inp: f64,
    out: f64,
    q: f64,
    fee: Option<f64>,
    fund: f64,
    net: Option<f64>,
    /// The stop's and the take's price, and the reason the file gives for the exit.
    stop: Option<f64>,
    take: Option<f64>,
    why: String,
}

impl Raw {
    /// True fill asks one thing of an exit: a stop (the first moment its price was reached, then the book), a take (an order
    /// resting at its price) or an order at a time. A file that gives the two prices and no reason says it with the exit.
    fn trade(self) -> Result<Trade, &'static str> {
        if self.side == 0 { return Err("it does not say long or short"); }
        if !(self.inp > 0.0 && self.out > 0.0 && self.inp.is_finite() && self.out.is_finite()) { return Err("a price is zero, less, or not a number"); }
        if !(self.q > 0.0) || !self.q.is_finite() { return Err("its size is zero or not a number"); }
        if self.t_out < self.t_in { return Err("it closes before it opens"); }
        let (s, word) = (self.side as f64, bare(&self.why));
        let past = |level: f64, way: f64| (self.out - level) * s * way >= -level.abs() * 1e-9;
        let why = if word.contains("liquidat") { "Liquidated" } else if word.contains("stop") && !word.contains("profit") { "Stop" }
            else if ["roi", "take", "tp", "takeprofit", "target"].contains(&word.as_str()) { "Take" }
            else if !word.is_empty() { self.why.trim() }
            else if self.stop.is_some_and(|x| past(x, -1.0)) { "Stop" }
            else if self.take.is_some_and(|x| past(x, 1.0)) { "Take" }
            else { "Close" };
        let gross = s * self.q * (self.out - self.inp);
        let fee = self.fee.unwrap_or(0.0);
        Ok(Trade { side: self.side, i: 0, j: 0, t_in: self.t_in, t_out: self.t_out, inp: self.inp, out: self.out, q: self.q, why: why.to_string(), gross, fee, fund: self.fund,
            net: self.net.unwrap_or(gross - fee - self.fund), stop: self.stop, take: self.take })
    }
}

/// Read a file by what is in it, whatever it is called.
pub fn read(text: &str) -> Result<Brought, String> {
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if text.is_empty() { return Err("The file is empty.".into()); }
    if text.starts_with("PK") { return Err("That is a zip. Open it and bring the .json file inside.".into()); }
    if text.starts_with('{') { return freqtrade(text); }
    table(text)
}

/// A file read to its end: the trades by market, and the figures that hold for all of them.
fn done(from: Option<&'static str>, raws: Vec<(usize, Result<Raw, String>)>, open: usize, zoned: bool, step: Option<i64>) -> Result<Brought, String> {
    let (rows, mut skipped, mut first_bad, mut markets) = (raws.len() + open, 0, None, Vec::<Market>::new());
    let (mut paid, mut turned) = (0.0, 0.0);
    for (line, r) in raws {
        let read = r.and_then(|r| { let (symbol, had) = (r.symbol.clone(), r.fee.is_some()); r.trade().map(|t| (symbol, had, t)).map_err(str::to_string) });
        match read {
            Ok((symbol, had, t)) => {
                if had { paid += t.fee; turned += t.q * (t.inp + t.out); }
                match markets.iter_mut().find(|m| m.symbol == symbol) { Some(m) => m.trades.push(t), None => markets.push(Market { symbol, trades: vec![t] }) }
            }
            Err(why) => { skipped += 1; if first_bad.is_none() { first_bad = Some((line, why)); } }
        }
    }
    let n: usize = markets.iter().map(|m| m.trades.len()).sum();
    if n == 0 {
        let why = first_bad.map(|(l, w)| if l > 0 { format!(" Line {l}: {w}.") } else { format!(" The first: {w}.") }).unwrap_or_default();
        return Err(if open > 0 && skipped == 0 { "Every trade in the file is still open.".into() } else { format!("No trade could be read from the file.{why}") });
    }
    for m in &mut markets { m.trades.sort_by_key(|t| t.t_in); }
    markets.sort_by_key(|m| std::cmp::Reverse(m.trades.len()));
    let step = step.or_else(|| bar(markets.iter().flat_map(|m| &m.trades).flat_map(|t| [t.t_in, t.t_out])));
    Ok(Brought { from, markets, step, zoned, fee: (turned > 0.0).then(|| paid / turned), rows, open, skipped, first_bad })
}

/// The longest bar every time can stand on, or nothing when they do not stand on whole minutes.
pub fn bar(times: impl Iterator<Item = i64>) -> Option<i64> {
    fn gcd(a: i64, b: i64) -> i64 { if b == 0 { a } else { gcd(b, a % b) } }
    let g = times.fold(0, |g, t| gcd(g, t.abs()));
    STEPS.iter().rev().map(|m| m * MINUTE).find(|s| g > 0 && g % s == 0)
}

/// Freqtrade's `5m`, `1h`, `1d`, `1w`.
fn frame(s: &str) -> Option<i64> {
    let (n, unit) = s.split_at(s.len().checked_sub(1)?);
    let m = match unit { "m" => 1, "h" => 60, "d" => 1440, "w" => 10_080, _ => return None };
    n.parse::<i64>().ok().filter(|n| *n > 0).map(|n| n * m * MINUTE)
}

fn freqtrade(text: &str) -> Result<Brought, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("The file is cut short or is not JSON ({e})."))?;
    let all = v["strategy"].as_object().ok_or("This JSON is not a Freqtrade backtest: it has no strategy in it.")?;
    if all.len() > 1 { return Err(format!("This file holds {} strategies. Run the backtest with one of them and bring that file.", all.len())); }
    let one = all.values().next().ok_or("The file names no strategy.")?;
    let list = one["trades"].as_array().ok_or("The strategy in this file has no list of trades.")?;
    let (mut raws, mut open) = (Vec::new(), 0);
    for (i, t) in list.iter().enumerate() {
        if t["is_open"] == true { open += 1; continue; }
        // more than one buy or one sell: the file's prices are averages of orders at different times
        let filled = t["orders"].as_array().map_or(0, |o| o.iter().filter(|x| !x["order_filled_timestamp"].is_null()).count());
        if filled > 2 { raws.push((0, Err(format!("trade {}, it was filled in {filled} orders, and their prices are averages", i + 1)))); continue; }
        let num = |k: &str| t[k].as_f64();
        let at = |ms: &str, date: &str| num(ms).map(|x| x as i64).or_else(|| t[date].as_str().and_then(when));
        let raw = (|| -> Result<Raw, String> {
            let (inp, out, q) = (num("open_rate").ok_or("it has no open_rate")?, num("close_rate").ok_or("it has no close_rate")?, num("amount").ok_or("it has no amount")?);
            let fee = match (num("fee_open"), num("fee_close")) { (Some(a), Some(b)) => Some(q * (inp * a + out * b)), _ => None };
            // `funding_fees` is what the position received: below zero, it paid
            Ok(Raw { symbol: t["pair"].as_str().map(str::to_string), side: if t["is_short"] == true { -1 } else { 1 }, t_in: at("open_timestamp", "open_date").ok_or("its open_date could not be read")?,
                t_out: at("close_timestamp", "close_date").ok_or("its close_date could not be read")?, inp, out, q, fee, fund: -num("funding_fees").unwrap_or(0.0), net: num("profit_abs"),
                stop: num("stop_loss_abs").filter(|x| *x > 0.0), take: None, why: t["exit_reason"].as_str().or(t["sell_reason"].as_str()).unwrap_or("").to_string() })
        })();
        raws.push((0, raw.map_err(|e| format!("trade {}, {e}", i + 1))));
    }
    if list.is_empty() { return Err("The backtest in this file made no trade.".into()); }
    done(Some("Freqtrade"), raws, open, true, one["timeframe"].as_str().and_then(frame))
}

/// A line of a CSV, cell by cell: a cell in quotes may hold the separator, and two quotes in it are one.
fn cells(line: &str, sep: char) -> Vec<String> {
    let (mut out, mut cell, mut quoted, mut it) = (Vec::new(), String::new(), false, line.chars().peekable());
    while let Some(c) = it.next() {
        match c {
            '"' if quoted && it.peek() == Some(&'"') => { cell.push('"'); it.next(); }
            '"' => quoted = !quoted,
            c if c == sep && !quoted => out.push(std::mem::take(&mut cell)),
            c => cell.push(c),
        }
    }
    out.push(cell);
    out.iter().map(|c| c.trim().to_string()).collect()
}

/// A figure as a spreadsheet may write it: `1,234.5`, `$12`, `+3`.
fn figure(s: &str) -> Option<f64> {
    let s: String = s.chars().filter(|c| !matches!(c, ',' | '$' | ' ' | '+')).collect();
    s.parse::<f64>().ok().filter(|x| x.is_finite())
}

// the names a column goes by, bare (`import::bare`): no capitals, blanks or underscores, and no `(utc)`
const T_IN: &[&str] = &["entrytime", "entrytimestamp", "opened", "opentime", "opendate", "entrydate", "timein", "entryat"];
const T_OUT: &[&str] = &["exittime", "exittimestamp", "closed", "closetime", "closedate", "exitdate", "timeout", "exitat"];
const P_IN: &[&str] = &["entryprice", "avgentryprice", "entry", "openprice", "openrate", "pricein"];
const P_OUT: &[&str] = &["exitprice", "avgexitprice", "exit", "closeprice", "closerate", "priceout"];
const SIZE: &[&str] = &["size", "qty", "quantity", "amount", "coins", "volume", "contracts"];
const SIDE: &[&str] = &["side", "direction", "type", "position"];
const NET: &[&str] = &["pnl", "netpnl", "netprofit", "profit", "net"];
const FEE: &[&str] = &["commission", "fee", "fees"];
const SYMBOL: &[&str] = &["symbol", "pair", "market", "instrument", "ticker"];

fn table(text: &str) -> Result<Brought, String> {
    let lines: Vec<(usize, &str)> = text.lines().enumerate().map(|(i, l)| (i + 1, l.trim_end_matches('\r'))).filter(|(_, l)| !l.trim().is_empty()).collect();
    // the line that names the columns: the first, or further down in a file that opens with a summary (our own export)
    let named = lines.iter().take(80).enumerate().find_map(|(k, (_, l))| {
        let sep = [',', ';', '\t'].into_iter().max_by_key(|s| l.matches(*s).count())?;
        let names: Vec<String> = cells(l, sep).iter().map(|c| bare(c).replace("(utc)", "")).collect();
        let has = |want: &[&str]| names.iter().any(|n| want.contains(&n.as_str()));
        (has(T_IN) && has(P_IN)).then_some((k, sep, names))
    });
    let Some((k, sep, names)) = named else {
        let first: String = lines.first().map_or("", |x| x.1).chars().filter(|c| !c.is_control()).take(60).collect();
        return Err(format!("No line names the columns. The first line is \"{first}\". A list of trades needs an entry time, an entry price, an exit time, an exit price and a size: entry_time, entry_price, exit_time, exit_price, size, side."));
    };
    let find = |want: &[&str]| want.iter().find_map(|w| names.iter().position(|n| n == w));
    let need = |want: &[&str], what: &str| find(want).ok_or(format!("No column is the {what}. Call it {}.", what.replace(' ', "_")));
    let (t_in, t_out, inp, out, size) = (need(T_IN, "entry time")?, need(T_OUT, "exit time")?, need(P_IN, "entry price")?, need(P_OUT, "exit price")?, need(SIZE, "size")?);
    let (side, net, fee, symbol) = (find(SIDE), find(NET), find(FEE), find(SYMBOL));
    let (fees_in, fees_out, status, funding) = (find(&["entryfees"]), find(&["exitfees"]), find(&["status"]), find(&["funding"]));
    let (stop, take, reason) = (find(&["sl", "stop", "stoploss", "stopprice"]), find(&["tp", "take", "takeprofit", "takeprice"]), find(&["exitreason", "reason", "why"]));
    let vectorbt = find(&["exittradeid"]).is_some() && fees_in.is_some();
    let from = if vectorbt { Some("vectorbt") } else if find(&["entrybar"]).is_some() && find(&["exitbar"]).is_some() { Some("backtesting.py") }
        else if names[0] == "opened" && find(&["beforecosts"]).is_some() { Some("Truefill") } else { None };

    let (mut raws, mut open, mut zoned) = (Vec::new(), 0, true);
    for (n, line) in &lines[k + 1..] {
        let c = cells(line, sep);
        let get = |i: usize| c.get(i).map(String::as_str).unwrap_or("");
        let num = |i: Option<usize>| i.and_then(|i| figure(get(i)));
        if status.is_some_and(|i| bare(get(i)) == "open") || get(t_out).is_empty() { open += 1; continue; }
        // a clock with no zone after it: `+02:00`, `Z`, or a count since 1970
        let said = |s: &str| s.ends_with(['Z', 'z']) || !s.contains(':') || s.rfind(['+', '-']).is_some_and(|i| s.find(':').is_some_and(|c| i > c));
        zoned &= said(get(t_in)) && said(get(t_out));
        let raw = (|| -> Result<Raw, String> {
            let time = |i: usize, what: &str| when(get(i)).ok_or(format!("its {what} time could not be read (write 2026-03-01 14:00)"));
            let q = num(Some(size)).ok_or("its size is not a number")?;
            let way = match side.map(|i| bare(get(i))) {
                Some(w) if ["long", "buy", "1"].contains(&w.as_str()) => 1,
                Some(w) if ["short", "sell", "-1"].contains(&w.as_str()) => -1,
                Some(_) => 0,
                // backtesting.py: a size below zero is a short
                None => if q < 0.0 { -1 } else { 1 },
            };
            let both = match (num(fees_in), num(fees_out)) { (Some(a), Some(b)) => Some(a + b), _ => None };
            Ok(Raw { symbol: symbol.map(|i| get(i).to_string()).filter(|s| !s.is_empty()), side: way, t_in: time(t_in, "entry")?, t_out: time(t_out, "exit")?,
                inp: num(Some(inp)).ok_or("its entry price is not a number")?, out: num(Some(out)).ok_or("its exit price is not a number")?, q: q.abs(), fee: num(fee).or(both),
                fund: num(funding).unwrap_or(0.0), net: num(net), stop: num(stop), take: num(take), why: reason.map(|i| get(i).to_string()).unwrap_or_default() })
        })();
        raws.push((*n, raw));
    }
    done(from, raws, open, zoned, None)
}

/// How a list sits on the market's candles.
#[derive(Debug, Default, PartialEq)]
pub struct Fit {
    /// Trades whose entry and exit bars are both among the candles.
    pub known: usize,
    /// The list fills at the close of the bar it names (vectorbt does): `late` moves its orders to the bar's end.
    pub at_close: bool,
    /// Trades, by their place in the list, that opened or closed at a price their bar never had: another market or venue, a
    /// clock that is off, or a bot that read ahead.
    pub never: Vec<usize>,
}

/// Lay a list on the candles of the market it is priced on (`bars` oldest first, `step` apart). A tester writes a bar's
/// opening time whether it filled at the bar's open or at its close; the candles tell which. The list may be another venue's,
/// or carry a slippage, so its prices are only near a bar's: a price speaks where it is four times nearer to one end of the
/// bar than the bar is long from open to close. `slack` is how far, as a share, two venues' prices of one market may differ.
pub fn fit(trades: &[Trade], bars: &[Bar], step: i64, slack: f64) -> Fit {
    let at = |t: i64| { let k = t - t.rem_euclid(step); bars.binary_search_by_key(&k, |b| b.t).ok().map(|i| &bars[i]) };
    let (mut f, mut open, mut close) = (Fit::default(), 0usize, 0usize);
    for (i, t) in trades.iter().enumerate() {
        let (Some(a), Some(b)) = (at(t.t_in), at(t.t_out)) else { continue };
        f.known += 1;
        // an open is the close before it on most bars: only a bar where the two differ says which was meant
        let body = (a.o - a.c).abs();
        if body > 0.0 { open += ((t.inp - a.o).abs() * 4.0 < body) as usize; close += ((t.inp - a.c).abs() * 4.0 < body) as usize; }
        let had = |p: f64, b: &Bar| p >= b.l * (1.0 - slack) && p <= b.h * (1.0 + slack);
        if !had(t.inp, a) || !had(t.out, b) { f.never.push(i); }
    }
    f.at_close = close > open * 2 && close * 3 > f.known;
    f
}

/// How near to the open (or the close) of its bar an order filled there is, as a share, on another venue's candles. Two
/// venues open a bar at nearly the same price, so an order at the market is close to that open on both, while a stop or a
/// take is mostly much further away.
/// Where one price step is large against the price, two venues can be a step or two apart: `NEAR_STEPS` allows for that, up
/// to `NEAR_MOST`.
/// A stop or a take that filled as near as this to the open can not be told from an order there: it is the same price.
const NEAR: f64 = 0.001;
const NEAR_STEPS: f64 = 2.5;
const NEAR_MOST: f64 = 0.0025;
/// Entries it takes to tell a slippage the test added to every price from orders that happened to fill there, and the most a
/// slippage can be: it counts above `NEAR` only where the exits carry it too, as a breakout's distance would not.
const SLIPPED: usize = 10;
const SLIP_MOST: f64 = 0.005;
/// A list with more than one entry in this many inside its bar is of a bot that enters by stops or limits, and those of its
/// entries near an open are not taken for orders at the market: on short
/// bars many of the levels between a bar's open and its high or low are that near as well.
const MIXED: usize = 5;

/// The orders of a list that filled inside the bar they name, by their place in the list: a stop or a limit order, at a moment
/// the file does not say.
#[derive(Debug, Default, PartialEq)]
pub struct Inside {
    pub opened: Vec<usize>,
    /// Entries near the open of a bot that mostly does not enter there (`MIXED`).
    pub unsure: Vec<usize>,
    /// Exits whose reason the file does not give as a stop or a take, and which of the two each was.
    pub closed: Vec<(usize, &'static str)>,
}

/// A file names an order's bar, never the moment in it. An order at the market filled at the bar's open, or at its close
/// (`at_close`): one that is not near it was waiting at its price. An exit below the open was a long's stop and one above it a
/// take (a stop that trailed up through the open is taken for one, at the same price).
pub fn inside(trades: &[Trade], bars: &[Bar], step: i64, at_close: bool) -> Inside {
    let at = |t: i64| { let k = t - t.rem_euclid(step); bars.binary_search_by_key(&k, |b| b.t).ok().map(|i| &bars[i]) };
    let tick = (0..=12).map(|d| 10f64.powi(-d)).find(|k| bars.iter().flat_map(|b| [b.o, b.h, b.l, b.c]).all(|p| p / k > 0.5 && (p / k - (p / k).round()).abs() < 1e-4)).unwrap_or(0.0);
    // how much worse than its bar's price an order filled, for the one who sent it, and how much is still near
    let off = |b: &Bar, p: f64, way: i8| way as f64 * (p / if at_close { b.c } else { b.o } - 1.0);
    let near = |b: &Bar| (NEAR_STEPS * tick / b.o).clamp(NEAR, NEAR_MOST);
    let mut paid: Vec<f64> = trades.iter().filter_map(|t| at(t.t_in).map(|b| off(b, t.inp, t.side))).collect();
    paid.sort_by(f64::total_cmp);
    let usual = paid.get(paid.len() / 2).copied().unwrap_or(0.0);
    let same = |v: &[f64]| v.iter().filter(|x| (*x - usual).abs() <= NEAR / 2.0).count();
    let left: Vec<f64> = trades.iter().filter(|t| !matches!(t.why.as_str(), "Stop" | "Take" | "Liquidated")).filter_map(|t| at(t.t_out).map(|b| off(b, t.out, -t.side))).collect();
    let both = usual > 0.0 && usual <= SLIP_MOST && !left.is_empty() && same(&left) * 2 >= left.len();
    let slip = if paid.len() >= SLIPPED && same(&paid) * 4 >= paid.len() * 3 && (usual.abs() <= NEAR || both) { usual } else { 0.0 };
    let mut out = Inside::default();
    for (i, t) in trades.iter().enumerate() {
        if at(t.t_in).is_some_and(|b| (off(b, t.inp, t.side) - slip).abs() > near(b)) { out.opened.push(i); }
        if matches!(t.why.as_str(), "Stop" | "Take" | "Liquidated") { continue; }
        let Some(b) = at(t.t_out).filter(|b| (off(b, t.out, -t.side) - slip).abs() > near(b)) else { continue };
        out.closed.push((i, if (t.out - b.o) * (t.side as f64) < 0.0 { "Stop" } else { "Take" }));
    }
    if out.opened.len() * MIXED > paid.len() { out.unsure = (0..trades.len()).filter(|i| at(trades[*i].t_in).is_some() && !out.opened.contains(i)).collect(); }
    out
}

/// Move every order of a list that fills at the close of the bar it names (`Fit::at_close`) to that bar's end. A stop, a take
/// or a liquidation stays in its bar: it was reached there.
pub fn late(trades: &mut [Trade], step: i64) {
    for t in trades {
        t.t_in += step;
        if !matches!(t.why.as_str(), "Stop" | "Take" | "Liquidated") { t.t_out += step; }
        t.t_out = t.t_out.max(t.t_in);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: i64 = 3_600_000;
    const T0: i64 = 1_772_323_200_000; // 2026-03-01 00:00 UTC

    fn one(text: &str) -> (Brought, Vec<Trade>) { let mut b = read(text).unwrap(); let t = b.markets.remove(0).trades; (b, t) }

    #[test]
    fn backtesting_py_writes_a_short_as_a_size_below_zero() {
        let (b, t) = one("Size,EntryBar,ExitBar,EntryPrice,ExitPrice,SL,TP,PnL,Commission,ReturnPct,EntryTime,ExitTime,Duration,Tag\n\
            2.0,1,3,100.0,97.0,97.0,110.0,-6.2,0.2,-0.03,2026-03-01 00:00:00,2026-03-01 02:00:00,0 days 02:00:00,\n\
            -2.0,4,6,98.0,90.0,,90.0,15.8,0.2,0.08,2026-03-01 04:00:00,2026-03-01 06:00:00,0 days 02:00:00,\n\
            2.0,7,9,91.0,92.0,,,1.8,0.2,0.01,2026-03-01 07:00:00,2026-03-01 09:00:00,0 days 02:00:00,\n");
        assert_eq!((b.from, b.rows, b.skipped, b.zoned, b.step), (Some("backtesting.py"), 3, 0, false, Some(HOUR)));
        assert_eq!(t.iter().map(|t| (t.side, t.why.as_str(), t.q)).collect::<Vec<_>>(), [(1, "Stop", 2.0), (-1, "Take", 2.0), (1, "Close", 2.0)]);
        assert_eq!((t[0].t_in, t[0].t_out, t[0].net, t[0].fee), (T0, T0 + 2 * HOUR, -6.2, 0.2));
        assert!((b.fee.unwrap() - 0.6 / (2.0 * (197.0 + 188.0 + 183.0))).abs() < 1e-12);
    }

    #[test]
    fn vectorbt_names_its_columns_in_words_and_leaves_open_trades_out() {
        let (b, t) = one("Exit Trade Id,Column,Size,Entry Timestamp,Avg Entry Price,Entry Fees,Exit Timestamp,Avg Exit Price,Exit Fees,PnL,Return,Direction,Status,Position Id\n\
            0,0,1.5,2026-03-01 01:00:00,100.0,0.1,2026-03-01 05:00:00,104.0,0.1,5.8,0.04,Long,Closed,0\n\
            1,0,1.5,2026-03-01 06:00:00,104.0,0.1,2026-03-01 08:00:00,101.0,0.1,4.3,0.03,Short,Closed,1\n\
            2,0,1.5,2026-03-01 09:00:00,101.0,0.1,2026-03-01 10:00:00,103.0,0.0,2.9,0.02,Long,Open,2\n");
        assert_eq!((b.from, b.rows, b.open, b.skipped), (Some("vectorbt"), 3, 1, 0));
        assert_eq!(t.iter().map(|t| (t.side, t.fee, t.net)).collect::<Vec<_>>(), [(1, 0.2, 5.8), (-1, 0.2, 4.3)]);
    }

    #[test]
    fn freqtrade_says_why_a_trade_closed_and_names_its_pairs() {
        let trade = |pair: &str, h: i64, short: bool, open: f64, close: f64, why: &str, extra: &str| format!(
            r#"{{"pair":"{pair}","amount":2.0,"open_timestamp":{},"close_timestamp":{},"open_rate":{open},"close_rate":{close},"fee_open":0.001,"fee_close":0.001,"exit_reason":"{why}","profit_abs":1.0,"is_short":{short},"is_open":false{extra}}}"#,
            T0 + h * HOUR, T0 + (h + 1) * HOUR);
        let list = [trade("BTC/USDT:USDT", 5, true, 100.0, 90.0, "roi", r#","funding_fees":-0.5"#), trade("BTC/USDT:USDT", 1, false, 100.0, 97.0, "stop_loss", ""),
            trade("ETH/USDT:USDT", 2, false, 10.0, 11.0, "trailing_stop_loss", ""), trade("BTC/USDT:USDT", 7, false, 90.0, 91.0, "exit_signal", ""),
            trade("BTC/USDT:USDT", 9, false, 90.0, 91.0, "exit_signal", r#","orders":[{"order_filled_timestamp":1},{"order_filled_timestamp":2},{"order_filled_timestamp":3}]"#)].join(",");
        let b = read(&format!(r#"{{"strategy":{{"Mine":{{"timeframe":"1h","trades":[{list}]}}}}}}"#)).unwrap();
        assert_eq!((b.from, b.step, b.zoned, b.rows, b.skipped), (Some("Freqtrade"), Some(HOUR), true, 5, 1));
        assert!(b.first_bad.unwrap().1.contains("trade 5, it was filled in 3 orders"));
        assert_eq!(b.markets.iter().map(|m| (m.symbol.as_deref().unwrap(), m.trades.len())).collect::<Vec<_>>(), [("BTC/USDT:USDT", 3), ("ETH/USDT:USDT", 1)]);
        // oldest first, and the reasons true fill knows
        assert_eq!(b.markets[0].trades.iter().map(|t| (t.side, t.why.as_str())).collect::<Vec<_>>(), [(1, "Stop"), (-1, "Take"), (1, "exit_signal")]);
        // it paid 0.5 of funding
        assert_eq!(b.markets[0].trades[1].fund, 0.5);
        assert!((b.markets[0].trades[1].fee - 0.38).abs() < 1e-12);
    }

    #[test]
    fn our_own_report_and_a_plain_list() {
        let (b, t) = one("Truefill report\nBot,MaCross\nMarket,SOL\n\nOpened (UTC),Closed (UTC),Side,Size,Entry,Exit,Exit reason,Before costs,Fee,Funding,Profit\n\
            2026-03-01 00:00,2026-03-01 04:00,Long,3,\"1,000.5\",990,Stop,-31.5,1,0.1,-32.6\n");
        assert_eq!((b.from, t[0].inp, t[0].why.as_str(), t[0].fund, t[0].net), (Some("Truefill"), 1000.5, "Stop", 0.1, -32.6));
        let (b, t) = one("entry_time;exit_time;side;size;entry_price;exit_price;symbol\n2026-03-01T00:00:00Z;2026-03-01T00:05:00Z;sell;1;10;9;SOL\n");
        assert_eq!((b.from, b.fee, b.zoned, b.step, t[0].side, t[0].net), (None, None, true, Some(5 * MINUTE), -1, 1.0));
    }

    #[test]
    fn what_cannot_be_read_is_said() {
        for (text, says) in [
            ("", "The file is empty."), ("PK\u{3}\u{4}", "That is a zip."), ("{\"a\":1}", "not a Freqtrade backtest"), ("{\"strategy\":{", "cut short or is not JSON"),
            ("time,open,high,low,close\n2026-03-01 00:00,1,2,1,2\n", "No line names the columns."),
            ("entry_time,entry_price,exit_price,size\n2026-03-01 00:00,1,2,1\n", "No column is the exit time. Call it exit_time."),
            ("entry_time,exit_time,entry_price,exit_price,size\n03/01/2026,03/02/2026,1,2,1\n", "Line 2: its entry time could not be read"),
            ("entry_time,exit_time,entry_price,exit_price,size,side\n2026-03-01 00:00,2026-03-01 01:00,1,2,1,up\n", "Line 2: it does not say long or short"),
        ] { let e = read(text).unwrap_err(); assert!(e.contains(says), "{text:?}: {e}"); }
        // one bad line among good ones is left out and named
        let (b, t) = one("entry_time,exit_time,entry_price,exit_price,size\n2026-03-01 00:00,2026-03-01 01:00,1,2,1\n2026-03-01 03:00,2026-03-01 02:00,1,2,1\n");
        assert_eq!((t.len(), b.skipped, b.first_bad), (1, 1, Some((3, "it closes before it opens".to_string()))));
    }

    #[test]
    fn the_candles_say_whether_a_list_fills_at_the_open_or_the_close() {
        let bars: Vec<Bar> = (0..10).map(|i| { let o = 100.0 + i as f64; Bar { t: T0 + i * HOUR, o, h: o + 2.0, l: o - 1.0, c: o + 1.0, v: 1.0 } }).collect();
        let csv = |a: f64| format!("entry_time,exit_time,entry_price,exit_price,size\n2026-03-01 01:00,2026-03-01 03:00,{},{},1\n2026-03-01 04:00,2026-03-01 06:00,{},{},1\n", 101.0 + a, 103.0 + a, 104.0 + a, 106.0 + a);
        // at the open, and at the open of a venue a few cents away
        for a in [0.0, 0.05, -0.05] { let (_, t) = one(&csv(a)); assert_eq!(fit(&t, &bars, HOUR, 0.0), Fit { known: 2, at_close: false, never: vec![] }, "{a}"); }
        for a in [1.0, 0.95, 1.05] {
            let (_, mut t) = one(&csv(a));
            assert_eq!(fit(&t, &bars, HOUR, 0.0), Fit { known: 2, at_close: true, never: vec![] }, "{a}");
            late(&mut t, HOUR);
            assert_eq!((t[0].t_in, t[0].t_out), (T0 + 2 * HOUR, T0 + 4 * HOUR));
        }
        // in the middle of its bar: nothing is taken for granted
        let (_, t) = one(&csv(0.5));
        assert!(!fit(&t, &bars, HOUR, 0.0).at_close);
        // prices the bars never had, unless two venues may differ by that much
        let (_, t) = one(&csv(5.0));
        assert_eq!(fit(&t, &bars, HOUR, 0.0), Fit { known: 2, at_close: false, never: vec![0, 1] });
        assert_eq!(fit(&t, &bars, HOUR, 0.04).never, Vec::<usize>::new());
        // a list that goes past the candles is not judged there
        assert_eq!(fit(&t, &bars[..4], HOUR, 0.0).known, 1);
        // a stop stays in the bar it was hit in, and nothing closes before it opens
        let (_, mut t) = one("entry_time,exit_time,entry_price,exit_price,size,reason\n2026-03-01 01:00,2026-03-01 03:00,101,99,1,stop loss\n2026-03-01 04:00,2026-03-01 04:00,101,99,1,stop loss\n");
        late(&mut t, HOUR);
        assert_eq!(t.iter().map(|t| (t.t_in, t.t_out)).collect::<Vec<_>>(), [(T0 + 2 * HOUR, T0 + 3 * HOUR), (T0 + 5 * HOUR, T0 + 5 * HOUR)]);
    }

    #[test]
    fn an_order_inside_its_bar_is_told_from_one_at_its_open() {
        // every bar opens at 100 + i, goes 1 up and 1 down, and closes 0.5 higher; a price step is 0.001
        let bars: Vec<Bar> = (0..40).map(|i| { let o = 100.0 + i as f64; Bar { t: T0 + i * HOUR, o, h: o + 1.001, l: o - 1.0, c: o + 0.5, v: 1.0 } }).collect();
        let t = |i: i64, side: i8, a: f64, b: f64, why: &str| Raw { side, t_in: T0 + i * HOUR, t_out: T0 + (i + 2) * HOUR, inp: 100.0 + i as f64 + a, out: 102.0 + i as f64 + b, q: 1.0, why: why.into(), ..Raw::default() }.trade().unwrap();
        // at the open, and at the open of a venue 9 bps away
        for a in [0.0, 0.09, -0.09] { assert_eq!(inside(&[t(1, 1, a, a, ""), t(4, -1, a, a, "flat")], &bars, HOUR, false), Inside::default(), "{a}"); }
        // a breakout buys above the open, a limit order below it: neither moment is known
        assert_eq!(inside(&[t(1, 1, 0.6, 0.0, ""), t(4, 1, -0.6, 0.0, ""), t(7, -1, -0.6, 0.0, "")], &bars, HOUR, false).opened, [0, 1, 2]);
        // an exit without a reason, or with a name of the author's: a long's below the open is a stop, above it a take; a short's the other way
        let l = [t(1, 1, 0.0, -0.6, "bracket"), t(4, 1, 0.0, 0.6, "bracket"), t(7, -1, 0.0, 0.6, ""), t(10, -1, 0.0, -0.6, "")];
        assert_eq!(inside(&l, &bars, HOUR, false), Inside { closed: vec![(0, "Stop"), (1, "Take"), (2, "Stop"), (3, "Take")], ..Inside::default() });
        // the file's own word stands
        assert_eq!(inside(&[t(1, 1, 0.0, 0.6, "stop_loss")], &bars, HOUR, false), Inside::default());
        // a list at the close: its orders are near the close, and a stop is still told by the open
        assert_eq!(inside(&[t(1, 1, 0.5, 0.5, ""), t(4, 1, 0.5, -0.6, "")], &bars, HOUR, true), Inside { closed: vec![(1, "Stop")], ..Inside::default() });
        // a test that adds 0.1% to every price: the same step on ten entries or more is its slippage
        let slipped = |n: i64, by: f64, out: f64| (0..n).map(|i| { let o = 100.0 + i as f64; t(i, 1, o * by, -(o + 2.0) * out, "") }).collect::<Vec<_>>();
        let mut l = slipped(12, 0.001, 0.001);
        l.push(t(20, 1, 0.3, 0.0, ""));
        assert_eq!(inside(&l, &bars, HOUR, false), Inside { opened: vec![12], ..Inside::default() });
        // one entry in five inside its bar is an odd one; more, and the bot enters by stops: its entries near an open are not sure
        let mix = |n: i64| (0..10).map(|i| t(i * 3, 1, if i < n { 0.6 } else { 0.0 }, 0.0, "")).collect::<Vec<_>>();
        assert_eq!(inside(&mix(2), &bars, HOUR, false), Inside { opened: vec![0, 1], ..Inside::default() });
        assert_eq!(inside(&mix(3), &bars, HOUR, false), Inside { opened: vec![0, 1, 2], unsure: vec![3, 4, 5, 6, 7, 8, 9], ..Inside::default() });
        // a larger one has to be on the exits too: a breakout 0.3% above every open is not a slippage
        assert_eq!(inside(&slipped(12, 0.003, 0.003), &bars, HOUR, false), Inside::default());
        assert_eq!(inside(&slipped(12, 0.003, 0.0), &bars, HOUR, false).opened.len(), 12);
        // and three trades are too few to tell
        assert_eq!(inside(&slipped(3, 0.003, 0.003), &bars, HOUR, false).opened.len(), 3);
        // a price step of 10 bps: two venues are up to two steps apart there
        let coarse: Vec<Bar> = (0..10).map(|i| Bar { t: T0 + i * HOUR, o: 1.0, h: 1.013, l: 0.987, c: 1.004, v: 1.0 }).collect();
        let c = |a: f64| Raw { side: 1, t_in: T0, t_out: T0 + HOUR, inp: 1.0 + a, out: 1.0, q: 1.0, ..Raw::default() }.trade().unwrap();
        assert_eq!((inside(&[c(0.002)], &coarse, HOUR, false).opened, inside(&[c(0.003)], &coarse, HOUR, false).opened), (vec![], vec![0]));
        // a coin of a few millionths of a dollar has its own small step, not one of a dollar
        let small: Vec<Bar> = coarse.iter().map(|b| Bar { o: 4.123e-6, h: 4.2e-6, l: 4.1e-6, c: 4.15e-6, ..*b }).collect();
        let c = |a: f64| Raw { side: 1, t_in: T0, t_out: T0 + HOUR, inp: 4.123e-6 * (1.0 + a), out: 4.123e-6, q: 1.0, ..Raw::default() }.trade().unwrap();
        assert_eq!((inside(&[c(0.0009)], &small, HOUR, false).opened, inside(&[c(0.0015)], &small, HOUR, false).opened), (vec![], vec![0]));
    }

    /// A file of the person's own machine: `BROUGHT=/path cargo test -p truefill-host --lib bring::tests::a_real -- --nocapture`.
    #[test]
    fn a_real_file_when_one_is_given() {
        let Ok(path) = std::env::var("BROUGHT") else { return };
        for p in path.split(',') {
            let b = read(&std::fs::read_to_string(p).unwrap()).unwrap();
            println!("{:?} rows {} open {} skipped {} {:?} step {:?} zoned {} fee {:?}", b.from, b.rows, b.open, b.skipped, b.first_bad, b.step, b.zoned, b.fee);
            for m in b.markets.iter().take(4) {
                let mut why: Vec<(&str, usize)> = Vec::new();
                for t in &m.trades { match why.iter_mut().find(|x| x.0 == t.why) { Some(x) => x.1 += 1, None => why.push((&t.why, 1)) } }
                println!("  {:?} {} trades, net {:.2}, gross-fee-fund {:.2}, {why:?}", m.symbol, m.trades.len(), m.trades.iter().map(|t| t.net).sum::<f64>(), m.trades.iter().map(|t| t.gross - t.fee - t.fund).sum::<f64>());
            }
        }
    }
}
