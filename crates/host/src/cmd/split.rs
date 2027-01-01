//! A stock split in the candles of a stock or fund contract, or a rebase of a contract on a company that is not listed yet. The venue
//! carries a position over one: eight times the coins at an eighth of the price. The candles of Binance and OKX are the plain prices, so a test counts the jump as profit or loss. Nothing
//! is put right here: the report says that it is so (SNDK on Binance, 20 Nov 2026, 8 for 1: 736.99, then 91.74).

use serde_json::{json, Value};
use truefill_core::Data;

use crate::ctx::Host;
use crate::Key;

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;
/// The bars before the first one traded that are looked at too: the indicators of the first trades are made of them.
const WARM: usize = 300;
/// Between two bars: how many times the price at least changed, and how far from a whole number that may be. Open and close are
/// two trades, so 8 for 1 reads 8.03 or 8.32, and 2 for 1 1.975.
const TIMES: f64 = 1.5;
const NEAR: f64 = 0.10;
/// Inside a bar, the high or the low against the open: a venue does not wait for the full hour. Under this it can be real: SNXX closed a
/// day 73% up and another 42% down with no split.
const INSIDE: f64 = 2.7;
/// Changes the venue announced that no rule finds, because the price moved by less than a split does: the contract and the day (UTC).
const KNOWN: [(&str, &str, i64); 1] = [("okx", "ANTHROPIC-USDT-SWAP", 1_794_441_600_000)];
/// Less than this on such a day, and the candles hold it no more.
const LEAST: f64 = 1.2;

struct Jump {
    at: usize,
    times: f64,
    /// It lies inside the bar, whose open is still the old price.
    inside: bool,
    /// It is one of [`KNOWN`].
    known: bool,
}

/// How many times the price changed: from the bar before to the open of bar `i`, and from its open to its high or low.
fn moves(d: &Data, i: usize) -> Option<(f64, f64)> {
    let (o, was) = (d.o[i], d.c[i - 1]);
    if !(o > 0.0 && was > 0.0) { return None; }
    Some(((o / was).max(was / o), (d.h[i] / o).max(if d.l[i] > 0.0 { o / d.l[i] } else { 0.0 })))
}

/// The bar of an announced change: the one of that day with the largest move. The candles do not show it at the minute of the notice.
fn known(d: &Data, step: i64, from: usize, to: usize, day: i64) -> Option<Jump> {
    (from.max(1)..to.min(d.n)).filter(|&i| d.t[i] + step > day && d.t[i] < day + DAY).filter_map(|i| moves(d, i).map(|(x, most)| Jump { at: i, times: x.max(most), inside: most > x, known: true }))
        .filter(|j| j.times >= LEAST).max_by(|a, b| a.times.total_cmp(&b.times))
}

fn jumps(d: &Data, from: usize, to: usize) -> Vec<Jump> {
    let mut out = Vec::new();
    for i in from.max(1)..to.min(d.n) {
        let Some((x, most)) = moves(d, i) else { continue };
        let whole = x.round();
        if x >= TIMES && whole >= 2.0 && (x / whole - 1.0).abs() <= NEAR { out.push(Jump { at: i, times: whole, inside: false, known: false }); continue; }
        if most >= INSIDE { out.push(Jump { at: i, times: most, inside: true, known: false }); }
    }
    out
}

/// What a report says of the bars `i0..i1` and the ones that warmed its indicators up: `{n, t, times, sure, trades}`, or nothing.
/// `n` splits, the first at `t`; `trades` were held over one of them. `sure` is false where it only looks like one: the jump lies inside
/// a long bar or after a hole, or the market's list is from before it said which markets are stocks.
pub fn seen(h: &Host, key: &Key, d: &Data, step: i64, i0: usize, i1: usize, trades: &[Value]) -> Value {
    if !matches!(key.venue.as_str(), "binance" | "okx") { return Value::Null; }
    let stock = h.store.markets(&key.venue).and_then(|(_, list)| list.into_iter().find(|m| m.symbol == key.symbol)).and_then(|m| m.stock);
    let day = KNOWN.iter().find(|k| k.0 == key.venue && k.1 == key.symbol).map(|k| k.2);
    told(stock, day, d, step, i0, i1, trades)
}

fn told(stock: Option<bool>, day: Option<i64>, d: &Data, step: i64, i0: usize, i1: usize, trades: &[Value]) -> Value {
    let from = i0.saturating_sub(WARM);
    let mut js = if stock == Some(false) { Vec::new() } else { jumps(d, from, i1) };
    // a coin can fall by two thirds within a day: without knowing that this is a stock only a jump between two bars is named
    if stock.is_none() { js.retain(|j| !j.inside); }
    if let Some(k) = day.and_then(|t| known(d, step, from, i1, t)) {
        js.retain(|j| j.at != k.at);
        js.push(k);
        js.sort_by_key(|j| j.at);
    }
    let Some(first) = js.first() else { return Value::Null };
    let sure = first.known || stock == Some(true) && !first.inside && d.t[first.at] - d.t[first.at - 1] <= step.max(DAY);
    let over = |t: &&Value| {
        let (Some(i), Some(j)) = (t["i"].as_u64(), t["j"].as_u64()) else { return false };
        let shut = matches!(t["why"].as_str(), Some("Stop" | "Take" | "Liquidated" | "End"));
        js.iter().any(|x| { let at = x.at as u64; if x.inside { i <= at && (j > at || (j == at && shut)) } else { i < at && j >= at } })
    };
    json!({ "n": js.len(), "t": d.t[first.at], "times": first.times, "sure": sure, "trades": trades.iter().filter(over).count() })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bars `[open, high, low, close]`, one `step` apart.
    fn data(step: i64, bars: &[[f64; 4]]) -> Data {
        let col = |k: usize| bars.iter().map(|b| b[k]).collect::<Vec<_>>();
        Data::new((0..bars.len() as i64).map(|i| 1_795_132_800_000 + i * step).collect(), col(0), col(1), col(2), col(3), vec![1.0; bars.len()])
    }
    fn flat(x: f64) -> [f64; 4] { [x, x * 1.01, x * 0.99, x] }
    fn trade(i: u64, j: u64, why: &str) -> Value { json!({ "i": i, "j": j, "why": why }) }

    /// Binance's own candles: SNDK 8 for 1, BITO 1 for 2, SNXX 1 for 8.
    #[test]
    fn a_split_between_two_bars_is_named() {
        for (was, now, times) in [(736.99, 91.74, 8.0), (8.43, 16.65, 2.0), (2.063, 17.17, 8.0)] {
            let d = data(HOUR, &[flat(was), flat(was), flat(now), flat(now)]);
            let trades = [trade(1, 3, "Signal"), trade(1, 2, "Signal"), trade(2, 3, "Signal"), trade(0, 1, "Stop")];
            let v = told(Some(true), None, &d, HOUR, 0, 4, &trades);
            assert_eq!((v["n"].as_u64(), v["t"].as_i64(), v["times"].as_f64(), v["sure"].as_bool()), (Some(1), Some(d.t[2]), Some(times), Some(true)), "{was} to {now}: {v}");
            // held over it, and one that left at the first open after it; not the one opened there
            assert_eq!(v["trades"], 2, "{v}");
            assert_eq!(told(None, None, &d, HOUR, 0, 4, &trades)["sure"], false, "an older list does not say that it is a stock");
            assert!(told(Some(false), None, &d, HOUR, 0, 4, &trades).is_null(), "a coin");
        }
    }

    /// On 1d the open is still the old price. SNDK that day; SNXX up 73% and down 42% on days without a split, and its own split.
    #[test]
    fn inside_a_day_only_a_large_one_and_never_for_sure() {
        let day = |b: [f64; 4]| told(Some(true), None, &data(DAY, &[flat(b[0]), b, flat(b[3])]), DAY, 0, 3, &[trade(1, 1, "Stop"), trade(1, 1, "Signal"), trade(0, 2, "Signal")]);
        let v = day([749.10, 760.0, 78.37, 81.09]);
        assert_eq!((v["n"].as_u64(), v["sure"].as_bool(), v["trades"].as_u64()), (Some(1), Some(false), Some(2)), "{v}");
        assert_eq!(day([2.05, 17.4, 2.01, 16.9])["sure"], false);
        assert!(day([10.0, 17.35, 9.9, 17.29]).is_null() && day([10.0, 10.1, 5.8, 5.83]).is_null(), "real days");
    }

    /// A coin that falls 60% in an hour, a stock that opens a third lower: no split. One before the bars that count is not named.
    #[test]
    fn what_is_no_split_is_not_named() {
        let fall = data(HOUR, &[flat(100.0), [100.0, 100.0, 38.0, 40.0], flat(40.0)]);
        assert!(told(None, None, &fall, HOUR, 0, 3, &[]).is_null() && told(Some(true), None, &fall, HOUR, 0, 3, &[]).is_null());
        assert!(told(Some(true), None, &data(HOUR, &[flat(100.0), flat(66.0), flat(66.0)]), HOUR, 0, 3, &[]).is_null());
        let mut bars = vec![flat(800.0); 10];
        bars.extend(vec![flat(100.0); 400]);
        let d = data(HOUR, &bars);
        assert!(told(Some(true), None, &d, HOUR, 320, 410, &[]).is_null(), "older than what warms the indicators up");
        assert_eq!(told(Some(true), None, &d, HOUR, 300, 410, &[])["n"], 1, "the first trades' indicators read it");
        assert!(told(Some(true), None, &d, HOUR, 0, 10, &[]).is_null(), "after the test");
    }

    /// A rebase in the middle of an hour: the open of that bar is still the old price. (Prices of nobody's market.)
    #[test]
    fn a_rebase_inside_an_hour_is_named_too() {
        let d = data(HOUR, &[flat(500.0), [500.0, 502.0, 49.0, 50.5], flat(50.0)]);
        let v = told(Some(true), None, &d, HOUR, 0, 3, &[trade(0, 2, "Signal")]);
        assert_eq!((v["n"].as_u64(), v["sure"].as_bool(), v["trades"].as_u64(), v["t"].as_i64()), (Some(1), Some(false), Some(1), Some(d.t[1])), "{v}");
    }

    /// One the venue announced and no rule finds: 1.3 to 1. Named for sure, on every timeframe, on its day only, and only while the candles hold it.
    #[test]
    fn an_announced_one_is_named_by_its_day() {
        let bars = [flat(130.0), flat(130.0), flat(100.0), flat(100.0)];
        let d = data(HOUR, &bars);
        let day = d.t[0].div_euclid(DAY) * DAY;
        let trades = [trade(0, 3, "Signal"), trade(2, 3, "Signal")];
        let v = told(Some(true), Some(day), &d, HOUR, 0, 4, &trades);
        assert_eq!((v["n"].as_u64(), v["sure"].as_bool(), v["trades"].as_u64(), v["t"].as_i64()), (Some(1), Some(true), Some(1), Some(d.t[2])), "{v}");
        assert_eq!(told(Some(false), Some(day), &d, HOUR, 0, 4, &trades), v, "whatever the market's list says");
        assert!(told(Some(true), None, &d, HOUR, 0, 4, &trades).is_null() && told(Some(true), Some(day - DAY), &d, HOUR, 0, 4, &trades).is_null());
        // inside an hour
        let d = data(HOUR, &[flat(131.0), [131.0, 131.5, 99.5, 100.0], flat(100.0)]);
        let v = told(Some(true), Some(day), &d, HOUR, 0, 3, &[trade(0, 2, "Signal"), trade(2, 2, "End")]);
        assert_eq!((v["sure"].as_bool(), v["trades"].as_u64(), v["t"].as_i64()), (Some(true), Some(1), Some(d.t[1])), "{v}");
        // candles that are put right, on a day that moved by 8% for real
        assert!(told(Some(true), Some(day), &data(HOUR, &[flat(100.0), [100.0, 108.0, 99.0, 107.0], flat(107.0)]), HOUR, 0, 3, &[]).is_null());
        // on 1d it lies inside the bar
        let v = told(Some(true), Some(day), &data(DAY, &[flat(130.0), [130.0, 131.0, 99.0, 100.0], flat(100.0)]), DAY, 0, 3, &[trade(0, 2, "Signal")]);
        assert!(v.is_null(), "the day before");
        let v = told(Some(true), Some(day + DAY), &data(DAY, &[flat(130.0), [130.0, 131.0, 99.0, 100.0], flat(100.0)]), DAY, 0, 3, &[trade(0, 2, "Signal")]);
        assert_eq!((v["sure"].as_bool(), v["trades"].as_u64()), (Some(true), Some(1)), "{v}");
        let t = super::super::test::civil(KNOWN[0].2);
        assert_eq!((t.0, t.1, t.2, KNOWN[0].2 % DAY), (2026, 11, 12, 0));
    }

    /// Weeks without a candle: twice the price then may be real.
    #[test]
    fn after_a_hole_it_only_may_be_one() {
        let mut d = data(HOUR, &[flat(10.0), flat(10.0), flat(20.0), flat(20.0)]);
        for t in d.t.iter_mut().skip(2) { *t += 20 * DAY; }
        assert_eq!(told(Some(true), None, &d, HOUR, 0, 4, &[])["sure"], false);
    }
}
