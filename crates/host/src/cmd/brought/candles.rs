//! `bring.candles {id, market, days}`: whose candles a test of ours ran on, the venue of its prices, day by day.
//!
//! The report of a test of ours is priced as it stands (`own`): its orders are known to be at a bar's open, and nothing compares its
//! prices with a venue's. In the app the test ran on a venue's market. On the command line it ran on a CSV from anywhere, so the
//! candles themselves are compared, to the last digit, over exactly the days that would be priced, and each of those days has to
//! pass by itself: a file can be right for its newest month and an hour off before the clocks changed (a second reader, #899).

use std::collections::BTreeSet;
use std::sync::Arc;

use serde_json::{json, Value};
use truefill_data::{step_ms, Bar};

use super::{around, chosen, days_of, head, look, lot, name_of, no_binance, place, step_of, to_price, CHOICES, DAY, OFF, VENUE};
use crate::ctx::{bad, Host, Res};

/// Of a day's candles so many in 100 are the venue's.
const SAME: usize = 95;

/// A job. Its result: `{venue, near, asked, days, off}`: the venue every one of the `days` is of, or none; then the venue that
/// comes nearest and the days that are not its own.
pub(super) fn call(h: &Arc<Host>, a: &Value) -> Res {
    let x = head(h, a)?;
    let okx = x.okx.clone().ok_or_else(|| bad("Pick the market these trades were on first."))?;
    let (key, d) = h.market(a)?;
    let n = a["days"].as_i64().unwrap_or(CHOICES[0]);
    if !CHOICES.contains(&n) { return Err(bad("days is 28, 90 or 0 for all of them")); }
    let ms = step_ms(&key.tf).ok_or_else(|| bad("Those candles have no length."))?;
    let id = h.jobs.start(h, "bring_candles", json!({ "id": x.id }), move |h, job| {
        let trades = to_price(&x, &lot(h, &x)?);
        let (seen, step) = (look(h, &x, &trades)?, step_of(&x));
        let mine: Vec<(i64, f64, f64)> = (0..d.n).map(|i| (d.t[i], d.o[i] / x.scale, d.c[i] / x.scale)).collect();
        let days = to_compare(chosen(&trades, step, &seen.days, n).into_iter().flat_map(|i| days_of(&trades[i], step)), &mine);
        let (mut asked, mut near): (Vec<&str>, Option<(&str, Vec<i64>)>) = (Vec::new(), None);
        for venue in [VENUE, "binance"] {
            let got = place(h, venue, &okx).and_then(|p| p.map(|p| around(&p, (&key.tf, ms), days.iter().map(|d| (*d, d + DAY - ms)).collect(), job)).transpose());
            let bars = match got {
                Ok(Some(b)) => b,
                Ok(None) => { asked.push(name_of(venue)); continue; }
                Err(e) if e.code == OFF => continue,
                Err(e) if venue == VENUE || e.code == "cancelled" => return Err(e),
                Err(e) => return Err(no_binance(e)),
            };
            asked.push(name_of(venue));
            let off = off(&days, &mine, &bars);
            if off.is_empty() { return Ok(json!({ "venue": name_of(venue), "near": name_of(venue), "asked": asked, "days": days.len(), "off": off })); }
            if near.as_ref().is_none_or(|n| off.len() < n.1.len()) { near = Some((name_of(venue), off)); }
        }
        let (near, off) = near.map_or((Value::Null, Vec::new()), |(v, o)| (json!(v), o));
        Ok(json!({ "venue": null, "near": near, "asked": asked, "days": days.len(), "off": off }))
    });
    Ok(json!({ "job": id }))
}

fn of_day<T>(v: &[T], day: i64, t: impl Fn(&T) -> i64) -> &[T] { &v[v.partition_point(|x| t(x) < day)..v.partition_point(|x| t(x) < day + DAY)] }

/// The days of the orders. The end of a test sells at its last candle's close, which can be the first moment of a day the file does
/// not hold: the price is the day's before.
fn to_compare(orders: impl Iterator<Item = i64>, mine: &[(i64, f64, f64)]) -> BTreeSet<i64> {
    orders.map(|d| if of_day(mine, d, |x| x.0).is_empty() { d - DAY } else { d }).collect()
}

/// The days whose candles are not the venue's. A candle the venue does not have is not its own. The newest of the file may have been
/// open still when the file was written: of that one the open counts, which moves no more.
fn off(days: &BTreeSet<i64>, mine: &[(i64, f64, f64)], bars: &[Bar]) -> Vec<i64> {
    let eq = |x: f64, y: f64| (x - y).abs() <= 1e-9 * x.abs().max(y.abs());
    let newest = mine.last().map_or(0, |x| x.0);
    days.iter().copied().filter(|d| {
        let (a, b) = (of_day(mine, *d, |x| x.0), of_day(bars, *d, |x| x.t));
        let same = a.iter().filter(|x| b.binary_search_by_key(&x.0, |y| y.t).is_ok_and(|i| eq(x.1, b[i].o) && (x.0 == newest || eq(x.2, b[i].c)))).count();
        a.is_empty() || same * 100 < SAME * a.len()
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: i64 = 3_600_000;
    const T0: i64 = 20_000 * DAY;
    /// Ten days of a venue's candles of 15 minutes: no two of them with one price.
    fn venue() -> Vec<Bar> { (0..960).map(|i| { let o = 60.0 + i as f64 * 0.01; Bar { t: T0 + i * HOUR / 4, o, h: o + 1.0, l: o - 1.0, c: o + 0.004, v: 1.0 } }).collect() }
    fn file(bars: &[Bar]) -> Vec<(i64, f64, f64)> { bars.iter().map(|b| (b.t, b.o, b.c)).collect() }
    fn days(v: &[i64]) -> BTreeSet<i64> { v.iter().map(|d| T0 + d * DAY).collect() }
    fn odd(d: &[i64], mine: &[(i64, f64, f64)]) -> Vec<i64> { off(&days(d), mine, &venue()).iter().map(|x| (x - T0) / DAY).collect() }

    #[test]
    fn every_day_with_an_order_has_to_be_the_venues() {
        let all: Vec<i64> = (0..10).collect();
        let good = file(&venue());
        assert!(odd(&all, &good).is_empty());
        // a clock that was an hour ahead until the fifth day: the newest half is right and says nothing of the older one
        // (the hour that comes twice: of two lines of one time the later counts, `import.rs`)
        let london: std::collections::BTreeMap<i64, (f64, f64)> = good.iter().map(|x| (if x.0 < T0 + 5 * DAY { x.0 + HOUR } else { x.0 }, (x.1, x.2))).collect();
        let london: Vec<_> = london.into_iter().map(|(t, (o, c))| (t, o, c)).collect();
        assert_eq!(odd(&all, &london), [0, 1, 2, 3, 4]);
        assert!(odd(&[5, 7, 9], &london).is_empty(), "days that are not priced are not asked about");
        // one day in the middle from another venue: 1 of 10, and 95 of 100 over the whole file would let one of 28 through
        let one: Vec<_> = good.iter().map(|x| if (T0 + 4 * DAY..T0 + 5 * DAY).contains(&x.0) { (x.0, x.1 + 0.002, x.2) } else { *x }).collect();
        assert_eq!((odd(&all, &one), odd(&[3, 5], &one)), (vec![4], vec![]));
        // four candles of a day's 96 may differ, five may not
        let some = |k: usize| good.iter().enumerate().map(|(i, x)| if (96..96 + k).contains(&i) { (x.0, x.1, x.2 + 0.01) } else { *x }).collect::<Vec<_>>();
        assert_eq!((odd(&all, &some(4)), odd(&all, &some(5))), (vec![], vec![1]));
    }

    #[test]
    fn a_candle_the_venue_does_not_have_and_the_one_still_open() {
        let good = file(&venue());
        // the venue's candles begin on the third day
        let late: Vec<Bar> = venue().into_iter().filter(|b| b.t >= T0 + 2 * DAY).collect();
        assert_eq!(off(&days(&[0, 1, 2, 3]), &good, &late).len(), 2);
        // the last candle of the file: its close has moved since, its open has not. On a day of six candles one other is too many
        let mut open: Vec<_> = good.iter().step_by(16).copied().collect();
        let k = open.len() - 1;
        open[k].2 += 0.5;
        assert!(odd(&[9], &open).is_empty());
        open[k].1 += 0.5;
        assert_eq!(odd(&[9], &open), [9]);
        // sold at the end of the test, at the first moment of a day the file does not hold
        assert_eq!(to_compare([T0 + 9 * DAY, T0 + 10 * DAY].into_iter(), &good), days(&[9]));
        assert_eq!(off(&days(&[12]), &good, &venue()).len(), 1, "no candles at all");
    }
}
