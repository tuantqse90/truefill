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
    if text.starts_with("PK") { return Err("That is a zip. Open it and bring the .json file inside.".into()); }
    if text.starts_with('{') { return freqtrade(text); }
    tradingview::read(text).unwrap_or_else(|| table(text))
}

/// A file read to its end: the trades by market, and the figures that hold for all of them.
fn done(from: Option<&'static str>, raws: Vec<(usize, Result<Raw, String>)>, open: usize, zoned: bool, step: Option<i64>) -> Result<Brought, String> {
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
    done(from, raws, open, zoned || utc, None)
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
