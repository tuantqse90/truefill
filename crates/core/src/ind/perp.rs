//! Perps (12): funding, open interest, positioning and taker flow, read from the extra series of the dataset.
//! A series the venue does not publish is all NaN, so its plot is empty instead of wrong.
//! A value called "Hours" is hours on every timeframe (`Data::bars_in`); the design's reference counts bars, which is
//! the same thing on its 1h sample.

use super::{pf, Opts, Registry};
use crate::plot::{ar, cds, hs, ln};
use crate::series::*;

pub fn register(r: &mut Registry) {
    r.add("perp", "fund", "Funding rate", "funding", vec![], |d, _| vec![hs(d.ext("f"))],
        "Over zero, longs pay shorts, every 1 to 8 hours by venue.", Opts::new().own().mid(0.0).u("%").no_vote());
    r.add("perp", "fcum", "Funding paid", "funding_paid", vec![pf("n", "Hours", 168.0, 24.0, 720.0, 24.0)], |d, p| vec![ar(sum(&d.ext("f"), d.bars_in(p.u("n")))).c("ud")],
        "What a long paid over the hours you set, in percent.", Opts::new().own().lv(&[0.0]).no_vote().u("%"));
    // `mid` is not on this line of the reference: `combo.js` sets `IX.BY.fyr.mid = 0` when it loads, and the UI reads it.
    r.add("perp", "fyr", "Funding, yearly", "funding_yearly", vec![pf("n", "Hours", 24.0, 1.0, 168.0, 1.0)], |d, p| { let k = d.bars_a_year(); vec![ar(m1(&sma(&d.ext("f"), d.bars_in(p.u("n"))), |x, _| x * k)).c("ud")] },
        "The same rate held for a year.", Opts::new().own().lv(&[0.0]).mid(0.0).no_vote().u("%"));
    r.add("perp", "fgap", "Funding gap", "funding_gap", vec![pf("n", "Hours", 8.0, 1.0, 72.0, 1.0)], |d, p| {
        let k = d.bars_a_year();
        vec![ar(m1(&sma(&sub(&d.ext("f"), &d.ext("f2")), d.bars_in(p.u("n"))), |x, _| x * k)).c("ud")]
    }, "Against the funding of Hyperliquid, as a yearly rate.", Opts::new().own().lv(&[0.0]).no_vote().u("%").src("Hyperliquid"));
    r.add("perp", "oi", "Open interest", "open_interest", vec![], |d, _| vec![ar(d.ext("oi")).c("v").to_bottom()],
        "How many contracts are still open.", Opts::new().own().no_vote().src("Binance"));
    r.add("perp", "oic", "Interest change", "oi_change", vec![pf("n", "Hours", 24.0, 1.0, 168.0, 1.0)], |d, p| vec![hs(roc(&d.ext("oi"), d.bars_in(p.u("n"))))],
        "Growing means new money is coming in.", Opts::new().own().no_vote().u("%").src("Binance"));
    // drawn on the price (`own: 0` in the reference): the candles themselves, recoloured
    r.add("perp", "oip", "Price and interest", "oi_price", vec![pf("n", "Hours", 12.0, 1.0, 72.0, 1.0)], |d, p| {
        let n = d.bars_in(p.u("n"));
        let (a, b) = (chg(&d.c, n), chg(&d.ext("oi"), n));
        let up = |s: &[f64], i: usize| s.get(i).is_some_and(|x| *x > 0.0);
        // price up + interest up: new longs; price up + interest down: shorts closing; price down + interest up: new shorts; both down: longs closing
        vec![cds(d.o.clone(), d.h.clone(), d.l.clone(), d.c.clone(), |i| {
            if b.get(i).is_some_and(|x| x.is_nan()) { 'l' } else if up(&a, i) { if up(&b, i) { 'u' } else { 't' } } else if up(&b, i) { 'd' } else { 'v' }
        })]
    }, "Colours each bar by who is entering and who is leaving.", Opts::new().no_vote().val(|d, _, i| d.c.get(i).copied().unwrap_or(f64::NAN)).src("Binance"));
    r.add("perp", "ls", "Accounts long", "accounts_long", vec![], |d, _| vec![ln(d.ext("ls"))],
        "Percent of accounts that are long.", Opts::new().own().lv(&[50.0]).no_vote().u("%").src("Binance"));
    r.add("perp", "top", "Top traders long", "top_long", vec![], |d, _| vec![ln(d.ext("top"))],
        "The same for the biggest accounts, by size.", Opts::new().own().lv(&[50.0]).no_vote().u("%").src("Binance"));
    r.add("perp", "taker", "Buyers against sellers", "taker_ratio", vec![pf("n", "Hours", 6.0, 1.0, 72.0, 1.0)], |d, p| {
        let n = d.bars_in(p.u("n"));
        vec![ar(div(&sum(&d.ext("buy"), n), &sum(&d.ext("sell"), n))).c("ud").base(1.0)]
    }, "Over 1, market buyers are the bigger side.", Opts::new().own().lv(&[1.0]).mid(1.0).src("Binance"));
    r.add("perp", "prem", "Premium", "premium", vec![pf("n", "Hours", 4.0, 1.0, 72.0, 1.0)], |d, p| vec![ar(sma(&d.ext("pr"), d.bars_in(p.u("n")))).c("ud")],
        "Perp price against the spot index.", Opts::new().own().lv(&[0.0]).no_vote().u("%").src("Binance"));
    r.add("perp", "vgap", "Gap between venues", "venue_gap", vec![], |d, _| vec![hs(m2(&d.c, &d.ext("c2"), |x, y, _| (x / y - 1.0) * 1e4))],
        "Against the price on Hyperliquid, in hundredths of a percent.", Opts::new().own().no_vote().u(" bps").src("Hyperliquid"));
}
