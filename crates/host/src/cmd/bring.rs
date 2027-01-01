//! A finished test's list of trades, from another tester's file, as the trades true fill prices. The bot itself is not
//! needed: when, which way, how much and at what price is all `truefill_fill::check_one` asks for.
//!
//! Read here: the JSON a Freqtrade backtest writes, the trades of backtesting.py (`stats._trades.to_csv()`) and of vectorbt
//! (`pf.trades.records_readable.to_csv()`), TradingView's list of trades (`bring/tradingview.rs`), Truefill's own Export report, and any CSV whose first line names its columns.
//!
//! What a file does not say is said in the answer, never filled in: no market (`symbol` is `None`), no time zone
//! (`zoned` is false and the times were read as UTC), a bar length worked out from the times (`step`). Then `source::find`
//! says which venue's candles the test was made of. Price it with `truefill_fill::Cfg { exit_bar: true, .. }`: a file has a stop's last price only.

use serde_json::Value;
use truefill_core::engine::Trade;

use super::import::{bare, when};
use super::paper::run::usd0;
use reason::Reason;

pub mod beside;
pub mod reason;
pub mod source;
pub mod tradingview;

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
    /// How its fees and its profits were read, when the file's own words would say something else.
    pub note: Option<String>,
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
    /// What it turned at both ends; nothing for a line that is no trade.
    fn turned(&self) -> f64 { if self.side == 0 { 0.0 } else { self.q * (self.inp + self.out) } }
    /// Its prices beside the file's own profit on it, when it has one.
    fn told(&self) -> Option<Told> { Some(Told { gross: self.side as f64 * self.q * (self.out - self.inp) - self.fund, net: self.net?, fee: self.fee, turned: self.turned() }) }
    /// How much less than its prices give the file's own profit is.
    fn short(&self) -> Option<f64> { self.told().map(|t| t.gross - t.net) }

    /// True fill asks one thing of an exit: a stop (the first moment its price was reached, then the book), a take (an order
    /// resting at its price) or an order at a time. A file that gives the two prices and no reason says it with the exit, and so does
    /// one whose reason is not known here (`reason.rs`): that word stays as it is, for `judge` and for the person. A report of our own
    /// (`ours`) has the engine's words, and a bot's own word in it is an order whatever it says.
    fn trade(self, ours: bool) -> Result<Trade, &'static str> {
        if self.side == 0 { return Err("it does not say long or short"); }
        if !(self.inp > 0.0 && self.out > 0.0 && self.inp.is_finite() && self.out.is_finite()) { return Err("a price is zero, less, or not a number"); }
        if !(self.q > 0.0) || !self.q.is_finite() { return Err("its size is zero or not a number"); }
        if self.t_out < self.t_in { return Err("it closes before it opens"); }
        let (s, said) = (self.side as f64, if ours { None } else { reason::of(&self.why) });
        let past = |level: f64, way: f64| (self.out - level) * s * way >= -level.abs() * 1e-9;
        let why = match said {
            _ if ours && !self.why.trim().is_empty() => self.why.trim(),
            Some(Reason::Stop) => "Stop",
            Some(Reason::Take) => "Take",
            Some(Reason::Liquidated) => "Liquidated",
            Some(Reason::Order) => self.why.trim(),
            _ if self.stop.is_some_and(|x| past(x, -1.0)) => "Stop",
            _ if self.take.is_some_and(|x| past(x, 1.0)) => "Take",
            None => "Close",
            Some(_) => self.why.trim(),
        };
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
    if text.starts_with("PK") { return Err("That is a zip or a spreadsheet. From Freqtrade's zip, bring the .json file inside. Save a spreadsheet as CSV first.".into()); }
    if text.starts_with('{') { return freqtrade(text); }
    tradingview::read(text).unwrap_or_else(|| table(text))
}

/// What rounding can take from the sums of trades that turned this much each: a cent of a profit or a fee, and the last figure of a
/// price that has four or five. It goes up as often as down, so together it grows with the root of how many there are.
fn lost(turned: impl Iterator<Item = f64>) -> f64 { 1.5 * turned.map(|t| (0.01 + t * 1e-4).powi(2)).sum::<f64>().sqrt() }

/// Read the fees of a file as money paid and its profits as after them. What the two columns mean is told by their sums. Its profits
/// are short of its prices by about its fees: they are after them. By about nothing: they are before them, and the fees are taken
/// off. They are above its prices by about its fees: those were paid to the person. A fee with a minus is a charge in the first two,
/// as brokers write it, and in a file that has no profit. When none of the three fits, the profits stay as they are ([`unfit`]).
/// What a person would not see from the file's own words is given back as a sentence.
fn settle(raws: &mut [(usize, Result<Raw, String>)]) -> Option<&'static str> {
    let with: Vec<&Raw> = raws.iter().filter_map(|r| r.1.as_ref().ok()).filter(|r| r.fee.is_some() && r.turned() > 0.0).collect();
    let both: Vec<(f64, f64, f64)> = with.iter().filter_map(|r| Some((r.short()?, r.fee?, r.turned()))).collect();
    let fees: f64 = if both.is_empty() { with.iter().filter_map(|r| r.fee).sum() } else { both.iter().map(|x| x.1).sum() };
    let (short, size) = (both.iter().map(|x| x.0).sum::<f64>(), fees.abs());
    if size == 0.0 { return None; }
    let (mut before, mut rebate) = (false, false);
    if !both.is_empty() {
        let noise = lost(both.iter().map(|x| x.2));
        let off = |x: f64| (short - x).abs();
        let fits = |x: f64| off(x) <= size / 10.0 + noise;
        // fees no larger than what rounding hides show no rebate
        rebate = size > 2.0 * noise && off(-size) < off(0.0) && fits(-size);
        before = !rebate && off(0.0) < off(size) && fits(0.0);
    }
    let turn = (fees > 0.0) == rebate;
    for r in raws.iter_mut().filter_map(|r| r.1.as_mut().ok()) {
        if turn { r.fee = r.fee.map(|f| 0.0 - f); }
        if before { r.net = r.net.map(|n| n - r.fee.unwrap_or(0.0)); }
    }
    if rebate { Some("The profit in the file is above its prices by its fees, so they count as paid to you.") }
        else if before { Some("The profit in the file is before its fees, so they are taken off.") }
        else if turn && (both.is_empty() || (short - size).abs() > size / 2.0) { Some("The fees in the file have a minus and were read as paid.") }
        else { None }
}

/// A trade by its prices, less its funding, beside the file's own profit on it and its fee.
#[derive(Clone, Copy, Debug)]
pub struct Told { pub gross: f64, pub net: f64, pub fee: Option<f64>, pub turned: f64 }

/// The least a price has to move, as a share of what both ends turned, before a profit is held against it: under it a fee can be more
/// than the move.
const MOVED: f64 = 0.004;

/// The middle one of some figures.
fn middle(mut v: Vec<f64>) -> Option<f64> { v.sort_by(f64::total_cmp); v.get(v.len() / 2).copied() }

/// How many dollars of the file's profit there are for one dollar its sizes make of a move: 1 when the sizes are coins, whatever
/// fee was taken, one hundredth for contracts of a hundredth of a coin, and about 1 / price for sizes in dollars. It is how fast the
/// profit grows with the move between trades that moved far apart, the middle one of all such pairs. When every trade moved alike it
/// is the middle one of profit against move.
fn per_dollar(v: &[Told]) -> Option<f64> {
    let mut p: Vec<(f64, f64)> = v.iter().filter(|t| t.turned > 0.0).map(|t| (t.gross / t.turned, t.net / t.turned)).collect();
    p.sort_by(|a, b| a.0.total_cmp(&b.0));
    let half = p.len().div_ceil(2);
    let pairs: Vec<f64> = p.iter().zip(p.iter().skip(half)).filter(|(a, b)| b.0 - a.0 > MOVED / 4.0).map(|(a, b)| (b.1 - a.1) / (b.0 - a.0)).collect();
    if !pairs.is_empty() { return middle(pairs); }
    middle(v.iter().filter(|t| t.gross.abs() > t.turned * MOVED).map(|t| (t.net + t.fee.unwrap_or(0.0)) / t.gross).collect())
}

/// Why the sizes or the sides of a file are not what they were read as, when its own profits say so.
fn misread(v: &[Told]) -> Option<String> {
    // before its fee, a profit where the prices give the same loss, or the other way round: a short that was read as a long
    let far: Vec<&Told> = v.iter().filter(|t| t.gross.abs() > t.turned * MOVED).collect();
    let flipped = |t: &Told| { let p = t.net + t.fee.unwrap_or(0.0); 2.0 * (p + t.gross).abs() < (p - t.gross).abs() };
    // a loss where the prices give a profit can be a high fee the file does not name. A profit where they give a loss can not
    if far.iter().filter(|t| flipped(t)).count() * 4 > far.len() && far.iter().any(|t| t.gross < 0.0 && flipped(t)) { return Some("Many profits in this file go against their prices. Is the side of every trade right? Without a side, a trade is read as a long.".into()); }
    let k = per_dollar(v)?;
    if (0.5..=2.0).contains(&k) { return None; }
    let money = |f: &dyn Fn(&Told) -> f64| usd0(v.iter().map(f).sum::<f64>()).trim_start_matches('+').to_string();
    Some(format!("The sizes in this file do not look like coins: {} of profit in the file, {} by its sizes.", money(&|t| t.net), money(&|t| t.gross)))
}

/// Why the file's own profits can not stand beside a real fill, when that is so: they are not what its prices give less its fees.
pub fn unfit(v: &[Told]) -> Option<String> {
    if let Some(why) = misread(v) { return Some(why); }
    let sum = |f: &dyn Fn(&Told) -> f64| v.iter().map(f).sum::<f64>();
    let (rest, fees) = (sum(&|t| t.gross - t.fee.unwrap_or(0.0) - t.net), sum(&|t| t.fee.unwrap_or(0.0)).abs());
    if rest.abs() <= fees / 10.0 + lost(v.iter().map(|t| t.turned)) { return None; }
    Some(if v.iter().any(|t| t.fee.is_some()) { "The profit in this file is neither before its fees nor after them, so the real fill can not be compared with it." }
        else if rest > 0.0 { "The real fill is before fees, and the profit in this file may be after them: the two can not be compared." }
        else { "The profit in this file is more than its prices give, so the real fill can not be compared with it." }.into())
}

/// Said of a file without fees whose profits tell them.
fn from_profits(fee: f64) -> String {
    let rate = format!("{:.3}", fee * 100.0);
    format!("The file has no fees. What its profits are short of its prices was read as its fee: {}% a side.", rate.trim_end_matches('0').trim_end_matches('.'))
}

/// A file read to its end: the trades by market, and the figures that hold for all of them.
fn done(from: Option<&'static str>, mut raws: Vec<(usize, Result<Raw, String>)>, open: usize, zoned: bool, step: Option<i64>) -> Result<Brought, String> {
    let note = settle(&mut raws).map(str::to_string);
    let (rows, mut skipped, mut first_bad, mut markets) = (raws.len() + open, 0, None, Vec::<Market>::new());
    let (mut paid, mut turned) = (0.0, 0.0);
    for (line, r) in raws {
        let read = r.and_then(|r| { let (symbol, had) = (r.symbol.clone(), r.fee.is_some()); r.trade(from == Some("Truefill")).map(|t| (symbol, had, t)).map_err(str::to_string) });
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
    Ok(Brought { from, markets, step, zoned, fee: (turned > 0.0).then(|| paid / turned), note, rows, open, skipped, first_bad })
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
        return Err(format!("No line names the columns. The first line is \"{first}\". A list of trades needs an entry time, an entry price, an exit time, an exit price and a size in coins: entry_time, entry_price, exit_time, exit_price, size, side."));
    };
    let find = |want: &[&str]| want.iter().find_map(|w| names.iter().position(|n| n == w));
    let need = |want: &[&str], what: &str| find(want).ok_or(format!("No column is the {what}. Call it {}.", what.replace(' ', "_")));
    let (t_in, t_out, inp, out, size) = (need(T_IN, "entry time")?, need(T_OUT, "exit time")?, need(P_IN, "entry price")?, need(P_OUT, "exit price")?, need(SIZE, "size")?);
    let (side, net, fee, symbol) = (find(SIDE), find(NET), find(FEE), find(SYMBOL));
    let (fees_in, fees_out, status, funding) = (find(&["entryfees"]), find(&["exitfees"]), find(&["status"]), find(&["funding"]));
    let (stop, take, reason) = (find(&["sl", "stop", "stoploss", "stopprice"]), find(&["tp", "take", "takeprofit", "takeprice"]), find(&["exitreason", "reason", "why"]));
    // a heading that says UTC says it for every time below it
    let utc = [t_in, t_out].iter().all(|i| cells(lines[k].1, sep).get(*i).is_some_and(|c| c.to_ascii_lowercase().contains("(utc)")));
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
    let b = done(from, raws, open, zoned || utc, None)?;
    // a contract can be a hundredth of a coin or ten of them: without a profit in the file nothing here shows it (`misread`)
    let lots = names[size] == "contracts" && net.is_none();
    let note: Vec<String> = b.note.into_iter().chain(lots.then(|| "A contract in the file was read as one coin.".to_string())).collect();
    Ok(Brought { note: (!note.is_empty()).then(|| note.join(" ")), ..b })
}

/// Move every order of a list that fills at the close of the bar it names (`Reading::at_close`) to that bar's end. A stop, a take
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
        assert!(b.zoned, "its heading says UTC");
        let (b, t) = one("entry_time;exit_time;side;size;entry_price;exit_price;symbol\n2026-03-01T00:00:00Z;2026-03-01T00:05:00Z;sell;1;10;9;SOL\n");
        assert_eq!((b.from, b.fee, b.zoned, b.step, t[0].side, t[0].net), (None, None, true, Some(5 * MINUTE), -1, 1.0));
    }

    #[test]
    fn what_a_fee_and_a_profit_mean_is_told_by_their_sums() {
        // rows of (side, entry, exit, size, fee, profit). What comes out: the fee a side, each trade's fee and profit, what is said, whether the two fit
        type Row = (i8, f64, f64, f64, f64, Option<f64>);
        let read = |rows: &[Row]| {
            let head = if rows[0].5.is_some() { ",profit" } else { "" };
            let text: String = rows.iter().enumerate().map(|(k, r)| format!("2026-03-{:02} 01:00,2026-03-{:02} 05:00,{},{},{},{},{}{}\n", k + 1, k + 1, if r.0 > 0 { "long" } else { "short" }, r.3, r.1, r.2, r.4, r.5.map(|p| format!(",{p}")).unwrap_or_default())).collect();
            let (b, t) = one(&format!("entry_time,exit_time,side,size,entry_price,exit_price,commission{head}\n{text}"));
            let told: Vec<Told> = t.iter().map(|t| Told { gross: t.gross - t.fund, net: t.net, fee: b.fee.map(|_| t.fee), turned: t.q * (t.inp + t.out) }).collect();
            let cents = |x: f64| (x * 100.0).round() / 100.0;
            (b.fee.unwrap(), t.iter().map(|t| (cents(t.fee), cents(t.net))).collect::<Vec<_>>(), b.note.unwrap_or_default(), unfit(&told))
        };
        let (before, paid, back) = ("The profit in the file is before its fees, so they are taken off.", "The fees in the file have a minus and were read as paid.", "The profit in the file is above its prices by its fees, so they count as paid to you.");

        // one bitcoin, 60,000 to 60,600, as a broker writes it: the profit is the prices, and the charge stands beside it with a minus
        let (fee, t, note, odd) = read(&[(1, 60_000.0, 60_600.0, 1.0, -60.0, Some(600.0))]);
        assert!((fee - 60.0 / 120_600.0).abs() < 1e-12 && t == [(60.0, 540.0)] && note == before && odd.is_none(), "{fee} {t:?} {note} {odd:?}");
        // the same with a plus: gross 10, fee 1, profit 10
        let (fee, t, note, odd) = read(&[(1, 100.0, 101.0, 10.0, 1.0, Some(10.0))]);
        assert!(fee > 0.0 && t == [(1.0, 9.0)] && note == before && odd.is_none(), "{fee} {t:?} {note} {odd:?}");

        // a long and a short that make $20 each by their prices and turn $2,020 each
        let two = |fees: [f64; 2], profit: Option<[f64; 2]>| read(&[(1, 100.0, 102.0, 10.0, fees[0], profit.map(|p| p[0])), (-1, 102.0, 100.0, 10.0, fees[1], profit.map(|p| p[1]))]);
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        // after the fees, with a plus and with a minus: nothing to say
        for f in [1.01, -1.01] {
            let (fee, t, note, odd) = two([f; 2], Some([18.99; 2]));
            assert!(near(fee, 0.0005) && t == [(1.01, 18.99); 2] && note.is_empty() && odd.is_none(), "{fee} {t:?} {note} {odd:?}");
        }
        // no profit in the file: nothing speaks against money that went out
        let (fee, t, note, odd) = two([-1.01; 2], None);
        assert!(near(fee, 0.0005) && t == [(1.01, 18.99); 2] && note == paid && odd.is_none(), "{fee} {t:?} {note} {odd:?}");
        // a profit above its prices by the fee: a rebate, whichever sign it has
        for f in [-1.01, 1.01] {
            let (fee, t, note, odd) = two([f; 2], Some([21.01; 2]));
            assert!(near(fee, -0.0005) && t == [(-1.01, 21.01); 2] && note == back && odd.is_none(), "{fee} {t:?} {note} {odd:?}");
        }
        // half of the fee is missing, or three times as much: none of the three, and the file's profits stay its own
        for (f, p) in [(1.01, 19.495), (-1.01, 19.495), (1.01, 16.97)] {
            let (fee, t, _, odd) = two([f; 2], Some([p; 2]));
            assert!(near(fee, 0.0005) && t.iter().all(|t| near(t.1, (p * 100.0f64).round() / 100.0)) && odd.is_some(), "{fee} {t:?} {odd:?}");
        }
        // many small rebates among a few large fees: more of them are below zero, the sum is not, and each keeps its sign
        let many: Vec<Row> = (0..20).map(|k| { let f = if k < 2 { 5.0 } else { -0.2 }; (1, 100.0, 102.0, 10.0, f, Some(20.0 - f)) }).collect();
        let (fee, t, note, odd) = read(&many);
        assert!(fee > 0.0 && t[0] == (5.0, 15.0) && t[19] == (-0.2, 20.2) && note.is_empty() && odd.is_none(), "{fee} {t:?} {note} {odd:?}");
    }

    #[test]
    fn sizes_that_are_not_coins_are_seen_in_the_profits() {
        // twelve trades of $1,000 and more, up and down, long and short, 0.05% a side. `written` is what stands in the file for so many coins at that price
        let list = |price: f64, written: &dyn Fn(f64, f64) -> f64, side: bool, fees: bool| {
            let rows: String = (0..12usize).map(|k| {
                let (s, a, coins) = (if k % 3 == 0 { -1.0 } else { 1.0 }, price * (1.0 + k as f64 * 0.01), (1000.0 + 100.0 * k as f64) / price);
                let b = a * (1.0 + [0.012, -0.007, 0.021, -0.015][k % 4]);
                let fee = coins * (a + b) * 0.0005;
                format!("2026-03-{:02} 01:00,2026-03-{:02} 05:00,{a:.6},{b:.6},{:.6},{:.2}{}{}\n", k + 1, k + 1, written(coins, a), s * coins * (b - a) - fee,
                    if fees { format!(",{fee:.2}") } else { String::new() }, if side { if s > 0.0 { ",long" } else { ",short" } } else { "" })
            }).collect();
            let (b, t) = one(&format!("entry_time,exit_time,entry_price,exit_price,size,pnl{}{}\n{rows}", if fees { ",fee" } else { "" }, if side { ",side" } else { "" }));
            misread(&t.iter().map(|t| Told { gross: t.gross - t.fund, net: t.net, fee: b.fee.map(|_| t.fee), turned: t.q * (t.inp + t.out) }).collect::<Vec<_>>())
        };
        // dollars, on a cheap coin and on a dear one, and contracts of a hundredth of a coin
        let (dollars, contracts) = (|coins: f64, a: f64| coins * a, |coins: f64, _: f64| coins * 100.0);
        let odd: [(f64, &dyn Fn(f64, f64) -> f64); 3] = [(0.1, &dollars), (60_000.0, &dollars), (60_000.0, &contracts)];
        for fees in [true, false] {
            for price in [0.1, 60.0, 60_000.0] { assert_eq!(list(price, &|coins, _| coins, true, fees), None, "{price} {fees}"); }
            for (price, written) in odd {
                let why = list(price, written, true, fees).unwrap();
                assert!(why.starts_with("The sizes in this file do not look like coins: "), "{price} {fees} {why}");
            }
            // coins, and the shorts of the list are not told
            assert!(list(60.0, &|coins, _| coins, false, fees).unwrap().contains("Is the side of every trade right?"));
        }
        // one trade says it too: 1,000 dollars of a coin at $0.10 that made $10
        let (_, t) = one("entry_time,exit_time,entry_price,exit_price,size,pnl\n2026-03-01 01:00,2026-03-01 05:00,0.10,0.101,1000,10\n");
        let told = [Told { gross: t[0].gross, net: t[0].net, fee: None, turned: t[0].q * (t[0].inp + t[0].out) }];
        assert_eq!(unfit(&told).as_deref(), Some("The sizes in this file do not look like coins: $10 of profit in the file, $1 by its sizes."));
        // contracts with no profit to hold them against: how they were read is said
        let bare = |size: &str| one(&format!("entry_time,exit_time,entry_price,exit_price,{size}\n2026-03-01 01:00,2026-03-01 05:00,100,101,10\n")).0.note;
        assert_eq!((bare("contracts").as_deref(), bare("size")), (Some("A contract in the file was read as one coin."), None));
    }

    #[test]
    fn profits_without_fees_that_are_not_the_prices_are_not_compared() {
        // ten trades of about $1,000, long and short. `less` is what the profit of trade k is short of its prices, of what it turned
        let list = |less: &dyn Fn(usize, f64) -> f64| {
            let rows: String = (0..10usize).map(|k| {
                let (a, b, s) = (100.0 + k as f64, 101.5 + k as f64 * 0.7, if k % 3 == 0 { -1.0 } else { 1.0 });
                format!("2026-03-{:02} 01:00,2026-03-{:02} 05:00,{},10,{a},{b},{:.2}\n", k + 1, k + 1, if s < 0.0 { "short" } else { "long" }, s * 10.0 * (b - a) - less(k, 10.0 * (a + b)))
            }).collect();
            let (b, t) = one(&format!("entry_time,exit_time,side,size,entry_price,exit_price,pnl\n{rows}"));
            let why = unfit(&t.iter().map(|t| Told { gross: t.gross, net: t.net, fee: b.fee.map(|_| t.fee), turned: t.q * (t.inp + t.out) }).collect::<Vec<_>>());
            (b.fee, b.note, why)
        };
        // the profits are the prices: both are before any fee
        assert_eq!(list(&|_, _| 0.0), (None, None, None));
        // 0.05% a side on every one, another share on each as with a swap in it, and 2% a side: no fee is made up, and the two are not compared
        let (fair, swap, dear) = (|_: usize, turned: f64| turned * 0.0005, |k: usize, turned: f64| turned * 0.0002 * (1 + k % 4) as f64, |_: usize, turned: f64| turned * 0.02);
        let odd: [&dyn Fn(usize, f64) -> f64; 3] = [&fair, &swap, &dear];
        for less in odd {
            let (fee, note, why) = list(less);
            assert!(fee.is_none() && note.is_none() && why.as_deref().is_some_and(|w| w.starts_with("The real fill is before fees, and the profit in this file may be after them")), "{fee:?} {note:?} {why:?}");
        }
        let (fee, _, why) = list(&|_, turned| turned * -0.0005);
        assert!(fee.is_none() && why.as_deref().is_some_and(|w| w.starts_with("The profit in this file is more than its prices give")), "{fee:?} {why:?}");
    }

    #[test]
    fn what_cannot_be_read_is_said() {
        for (text, says) in [
            ("", "The file is empty."), ("PK\u{3}\u{4}", "Save a spreadsheet as CSV first."), ("{\"a\":1}", "not a Freqtrade backtest"), ("{\"strategy\":{", "cut short or is not JSON"),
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
    fn orders_at_the_close_move_to_the_end_of_their_bar() {
        // a stop stays in the bar it was hit in, and nothing closes before it opens
        let (_, mut t) = one("entry_time,exit_time,entry_price,exit_price,size,reason\n2026-03-01 01:00,2026-03-01 03:00,101,99,1,\n2026-03-01 01:00,2026-03-01 03:00,101,99,1,stop loss\n2026-03-01 04:00,2026-03-01 04:00,101,99,1,stop loss\n");
        late(&mut t, HOUR);
        assert_eq!(t.iter().map(|t| (t.t_in, t.t_out)).collect::<Vec<_>>(), [(T0 + 2 * HOUR, T0 + 4 * HOUR), (T0 + 2 * HOUR, T0 + 3 * HOUR), (T0 + 5 * HOUR, T0 + 5 * HOUR)]);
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
