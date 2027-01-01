//! TradingView's list of trades: the CSV its Strategy Tester downloads.
//!
//! A trade is two lines with the same number, one for the entry and one for the exit, in either order. The columns were
//! renamed over the years and carry the currency ("Price USD", "Net P&L USDT"), so they are known by how they begin. The
//! times are the chart's, and the file does not say which clock that is: `source::find` finds it on the candles.
//!
//! The signal of an exit is a name the author of the script gave it. It is not taken for a stop or a take: the
//! candles tell that (`brought::judge`).

use super::{cells, done, figure, from_profits, when, Brought, Raw};

/// The most a side a commission can be before a profit is taken for one of a contract worth more than its price.
const DEAR: f64 = 0.01;

/// Where each figure of a line is. `abroad`: the profit and the commission are in another money than the prices, and are left out.
struct Cols { number: usize, kind: usize, time: usize, signal: Option<usize>, price: usize, size: usize, net: Option<usize>, fee: Option<usize>, abroad: Option<String> }

const NET: [&str; 3] = ["net pnl", "net p&l", "profit"];

/// The money a heading ends with, if it names one: the USDT of `price usdt` and of `net p&l usdt`.
fn money(name: &str, want: &[&str]) -> Option<String> {
    want.iter().find_map(|w| name.strip_prefix(w)).map(|m| m.trim().to_uppercase()).filter(|m| !m.is_empty())
}

/// A dollar is a dollar here, whichever stablecoin holds it: they are a fraction of a percent apart.
fn dollar(m: &str) -> bool { matches!(m, "USD" | "USDT" | "USDC") }

fn cols(names: &[String]) -> Result<Cols, String> {
    // a column beside its share ("Net P&L %") is never the share
    let find = |want: &[&str]| want.iter().find_map(|w| names.iter().position(|n| n.starts_with(w) && !n.ends_with('%')));
    let need = |want: &[&str], what: &str| find(want).ok_or(format!("This looks like TradingView's list of trades, but no column is the {what}. Download it again from the Strategy Tester, as a CSV."));
    let price = need(&["price"], "price")?;
    let (mut net, mut fee) = (find(&NET), find(&["commission"]));
    // a strategy can count in the money of the account: its profit and commission are then in that one, its prices in the chart's
    let (chart, account) = (money(&names[price], &["price"]), net.and_then(|i| money(&names[i], &NET)).or(fee.and_then(|i| money(&names[i], &["commission"]))));
    let abroad = chart.zip(account).filter(|(c, a)| c != a && !(dollar(c) && dollar(a)))
        .map(|(c, a)| format!("Its prices are in {c} and its profits and fees in {a}: both figures here are by its prices, before any fee."));
    if abroad.is_some() { (net, fee) = (None, None); }
    Ok(Cols { number: 0, kind: need(&["type"], "type")?, time: need(&["date and time", "date/time"], "date and time")?, signal: find(&["signal"]), price,
        size: need(&["size (qty)", "position size (qty)", "contracts", "quantity", "qty"], "size")?, net, fee, abroad })
}

/// The first line of its file, in any of its English forms.
fn is_head(names: &[String]) -> bool { matches!(names.first().map(String::as_str), Some("trade #" | "trade number")) }

/// The same file with the headings of another language: every trade is two lines that begin with its number and hold a time.
fn is_foreign(lines: &[Vec<String>]) -> bool {
    let timed = |l: &[String]| l.iter().skip(1).take(4).any(|c| c.contains('-') && when(c).is_some());
    lines.len() >= 3 && lines[0].len() >= 8 && lines[0][0].parse::<f64>().is_err() && lines[1..3].iter().all(|l| l.len() == lines[0].len() && l[0].parse::<u32>().is_ok() && timed(l)) && lines[1][0] == lines[2][0]
}

/// The trades of a file, or `None` when it is not TradingView's.
pub(super) fn read(text: &str) -> Option<Result<Brought, String>> {
    let lines: Vec<(usize, Vec<String>)> = text.lines().enumerate().map(|(i, l)| (i + 1, l.trim_end_matches('\r'))).filter(|(_, l)| !l.trim().is_empty()).map(|(i, l)| (i, cells(l, ','))).collect();
    let names: Vec<String> = lines.first()?.1.iter().map(|n| n.to_lowercase()).collect();
    if !is_head(&names) {
        let few: Vec<Vec<String>> = lines.iter().take(3).map(|l| l.1.clone()).collect();
        return is_foreign(&few).then(|| Err("This looks like TradingView's list of trades with headings in another language. Set TradingView to English and download it again.".into()));
    }
    Some(cols(&names).and_then(|c| trades(&c, &lines[1..])))
}

/// The two lines of a trade, by where they stand in the file.
#[derive(Default)]
struct Pair { first: usize, entry: Option<usize>, exit: Option<usize> }

fn trades(c: &Cols, lines: &[(usize, Vec<String>)]) -> Result<Brought, String> {
    let cell = |k: usize, i: usize| lines[k].1.get(i).map(String::as_str).unwrap_or("");
    let (mut pairs, mut place) = (Vec::<Pair>::new(), std::collections::HashMap::<&str, usize>::new());
    for k in 0..lines.len() {
        let p = *place.entry(cell(k, c.number)).or_insert_with(|| { pairs.push(Pair { first: k, ..Pair::default() }); pairs.len() - 1 });
        let kind = cell(k, c.kind).to_lowercase();
        if kind.starts_with("entry") { pairs[p].entry = Some(k); } else if kind.starts_with("exit") { pairs[p].exit = Some(k); }
    }
    let (mut raws, mut open) = (Vec::new(), 0);
    for p in &pairs {
        let line = lines[p.first].0;
        let Some(a) = p.entry else { raws.push((line, Err("its trade has no entry line".to_string()))); continue };
        // a trade still open has no exit line, or one whose signal is empty or "Open"
        let Some(b) = p.exit.filter(|b| c.signal.is_none_or(|s| !matches!(cell(*b, s).to_lowercase().as_str(), "" | "open"))) else { open += 1; continue };
        raws.push((line, (|| {
            let time = |k: usize, what: &str| when(cell(k, c.time)).ok_or(format!("its {what} time could not be read"));
            let num = |k: usize, i: usize, what: &str| figure(cell(k, i)).ok_or(format!("its {what} is not a number"));
            let side = match cell(a, c.kind).to_lowercase() { k if k.ends_with("long") => 1, k if k.ends_with("short") => -1, _ => 0 };
            Ok(Raw { side, t_in: time(a, "entry")?, t_out: time(b, "exit")?, inp: num(a, c.price, "entry price")?, out: num(b, c.price, "exit price")?, q: num(a, c.size, "size")?.abs(),
                fee: c.fee.and_then(|i| figure(cell(b, i))), net: c.net.and_then(|i| figure(cell(b, i))), ..Raw::default() })
        })()));
    }
    // before 2026 the file had no commission: what a trade made less than its prices say is one, if every trade agrees
    let mut told = false;
    if c.fee.is_none() {
        let paid = |r: &Raw| r.net.map(|n| r.side as f64 * r.q * (r.out - r.inp) - n);
        let turned = |r: &Raw| r.q * (r.inp + r.out);
        // a cent of the profit and half a unit of the size's last figure are lost to rounding
        let fair = |r: &Raw| paid(r).is_some_and(|f| f >= -0.02 - turned(r) * 1e-6 && f <= turned(r) * DEAR + 0.02);
        if raws.iter().filter_map(|r| r.1.as_ref().ok()).all(fair) { told = true; for r in raws.iter_mut().filter_map(|r| r.1.as_mut().ok()) { r.fee = paid(r).map(|f| f.max(0.0)); } }
    }
    done(Some("TradingView"), raws, open, false, None).map(|b| {
        // under a thousandth of a percent it is rounding, and the strategy had no commission
        let said = b.fee.filter(|f| told && *f > 1e-5).map(from_profits);
        Brought { note: c.abroad.clone().or(said).or(b.note), ..b }
    })
}

#[cfg(test)]
mod tests {
    use super::super::read;

    const HOUR: i64 = 3_600_000;

    #[test]
    fn its_three_headings_are_read() {
        // made-up trades in the forms of 2024, 2025 and 2026: entry first or exit first, with and without the commission
        let old = "Trade #,Type,Signal,Date/Time,Price USDT,Contracts,Profit USDT,Profit %,Cum. Profit USDT,Cum. Profit %,Run-up USDT,Run-up %,Drawdown USDT,Drawdown %\n\
            1,Entry Long,go,2026-03-01 08:00,100,2,3.798,1.90,3.8,0.04,5,2,1,1\n1,Exit Long,\"out, now\",2026-03-01 11:00,102,2,3.798,1.90,3.8,0.04,5,2,1,1\n\
            2,Entry Short,go,2026-03-02 08:00,102,2,1,0,4.8,0,0,0,0,0\n2,Exit Short,Open,2026-03-02 09:00,,2,1,0,4.8,0,0,0,0,0\n";
        let mid = "\u{feff}Trade #,Type,Date and time,Signal,Price USDT,Position size (qty),Position size (value),Net P&L USDT,Net P&L %,Favorable excursion USDT\n\
            1,Exit long,2026-03-01 11:00,\"out, now\",102,2,200,3.798,1.90,5\n1,Entry long,2026-03-01 08:00,go,100,2,200,3.798,1.90,5\n";
        let new = "Trade number,Type,Date and time,Signal,Price USDT,Size (qty),Size (value),Net PnL USDT,Return %,Commission USDT,Favorable excursion USDT\n\
            2,Exit short,2026-03-02 09:00,,101,2,204,1,0,0,1\n2,Entry short,2026-03-02 08:00,go,102,2,204,1,0,0,1\n\
            1,Exit long,2026-03-01 11:00,SL,102,2,200,3.798,1.90,0.202,5\n1,Entry long,2026-03-01 08:00,go,100,2,200,3.798,1.90,0.202,5\n";
        for (text, open) in [(old, 1), (mid, 0), (new, 1)] {
            let b = read(text).unwrap();
            assert_eq!((b.from, b.rows, b.open, b.skipped, b.zoned, b.step), (Some("TradingView"), 1 + open, open, 0, false, Some(HOUR)), "{text}");
            let t = &b.markets[0].trades[0];
            // the exit's name is the author's: "SL" says nothing yet
            assert_eq!((b.markets[0].symbol.as_deref(), t.side, t.inp, t.out, t.q, t.net, t.why.as_str()), (None, 1, 100.0, 102.0, 2.0, 3.798, "Close"));
            assert_eq!(t.t_out - t.t_in, 3 * HOUR);
            assert!((t.fee - 0.202).abs() < 1e-9 && (b.fee.unwrap() - 0.0005).abs() < 1e-9, "{} {:?}", t.fee, b.fee);
            // a file with a commission is taken at its word; one without says where its fee is from
            assert_eq!(b.note.as_deref(), (text != new).then_some("The file has no fees. What its profits are short of its prices was read as its fee: 0.05% a side."));
        }
    }

    #[test]
    fn a_profit_in_another_money_than_the_prices_is_left_out() {
        // one bitcoin, 60,000 to 60,600 USDT, 0.05% a side, and an account in euros at 1.17
        let list = |account: &str, net: f64, fee: Option<f64>| {
            let (head, cell) = (fee.map(|_| format!(",Commission {account}")).unwrap_or_default(), fee.map(|f| format!(",{f}")).unwrap_or_default());
            let mut b = read(&format!("Trade number,Type,Date and time,Signal,Price USDT,Size (qty),Net PnL {account},Return %{head}\n\
                1,Exit long,2026-03-01 11:00,x,60600,1,{net},0.9{cell}\n1,Entry long,2026-03-01 08:00,go,60000,1,{net},0.9{cell}\n")).unwrap();
            let t = b.markets.remove(0).trades.remove(0);
            (b.fee, t.net, b.note)
        };
        for fee in [Some(51.54), None] {
            let (rate, net, note) = list("EUR", 461.28, fee);
            assert_eq!((rate, net, note.as_deref()), (None, 600.0, Some("Its prices are in USDT and its profits and fees in EUR: both figures here are by its prices, before any fee.")), "{fee:?}");
        }
        // the same money, and dollars in another coat
        for account in ["USDT", "USD"] {
            let (rate, net, note) = list(account, 539.7, Some(60.3));
            assert!((rate.unwrap() - 0.0005).abs() < 1e-9 && net == 539.7 && note.is_none(), "{account} {rate:?} {net} {note:?}");
        }
    }

    #[test]
    fn what_is_not_read_is_said() {
        let head = "Trade #,Type,Date and time,Signal,Price USD,Position size (qty),Net P&L USD\n";
        // a contract worth twenty times its price: its profit is no commission
        let b = read(&format!("{head}1,Exit short,2026-03-01 11:00,x,6676.5,1,455\n1,Entry short,2026-03-01 08:00,s,6699.25,1,455\n")).unwrap();
        assert_eq!((b.fee, b.markets[0].trades[0].net), (None, 455.0));
        // one bad trade among good ones is named by its line
        let b = read(&format!("{head}1,Exit long,2026-03-01 11:00,x,11,1,1\n1,Entry long,2026-03-01 08:00,s,10,1,1\n2,Exit long,2026-03-01 14:00,x,11,1,1\n")).unwrap();
        assert_eq!((b.rows, b.skipped, b.first_bad), (2, 1, Some((4, "its trade has no entry line".to_string()))));
        assert!(read("Trade #,Type,Signal,Price USD\n1,Entry long,go,10\n").unwrap_err().contains("no column is the date and time"));
        let french = "N° de trade,Type,Date et heure,Signal,Prix USD,Taille,Valeur,P&L net USD\n1,Sortie longue,2026-03-01 11:00,x,11,1,11,1\n1,Entrée longue,2026-03-01 08:00,s,10,1,10,1\n";
        assert!(read(french).unwrap_err().contains("Set TradingView to English"));
        // a list of another tester is not taken for one
        assert_eq!(read("entry_time,exit_time,entry_price,exit_price,size\n2026-03-01 00:00,2026-03-01 01:00,1,2,1\n").unwrap().from, None);
    }
}
