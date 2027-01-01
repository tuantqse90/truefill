//! Volatility (20): bands around price, the range of a bar, and yearly volatility estimates.

use std::f64::consts::LN_2;

use super::{pc, pf, pn, Opts, PSpec, Params, Registry};
use crate::data::Data;
use crate::plot::{ar, dt, fl, hs, ln, lnc, Plot};
use crate::series::*;

/// `W(v)` of the reference: a band's width, in deviations or in ranges.
pub(super) fn width(v: f64) -> PSpec { pf("k", "Width", v, 0.5, 5.0, 0.5) }

/// `band(u, m, l)` of the reference: the fill, the upper line, the lower line, the middle.
fn band(u: S, m: S, l: S) -> Vec<Plot> {
    vec![fl(u.clone(), l.clone()).c("u").alpha(0.1), lnc(u, "u", 1.5), lnc(l, "u", 1.5), lnc(m, "y", 1.5)]
}
/// `bV` of the reference: the close against the middle of a band (its fourth plot).
fn band_vote(d: &Data, e: &[Plot], i: usize) -> f64 { sign(d.c[i] - e[3].at(i)) }
/// What every band shares: it votes with its middle line, and that line is the figure it shows; price leaves it over
/// the upper line or under the lower one.
pub(super) fn band_opts() -> Opts { Opts::new().vt(band_vote).val(|_, e, i| e[3].at(i)).edge(|_, e, i| (e[1].at(i), e[2].at(i))) }

/// (`m + k * s`, `m - k * s`): a middle line with `k` times a spread on each side.
fn spread(m: &[f64], s: &[f64], k: f64) -> (S, S) {
    (m2(m, s, |x, y, _| x + k * y), m2(m, s, |x, y, _| x - k * y))
}
/// `bbF` of the reference: Bollinger's (upper, middle, lower).
fn bb_f(d: &Data, p: &Params) -> (S, S, S) {
    let n = p.u("n");
    let m = sma(&d.c, n);
    let (u, l) = spread(&m, &dev(&d.c, n, 0), p.f("k"));
    (u, m, l)
}

pub fn register(r: &mut Registry) {
    r.add("vol", "bb", "Bollinger bands", "bollinger", vec![pn(20.0), width(2.0)], |d, p| {
        let (u, m, l) = bb_f(d, p);
        band(u, m, l)
    }, "Wide when price is wild, tight before a move.", band_opts());
    r.add("vol", "bbp", "Bollinger %B", "bollinger_b", vec![pn(20.0), width(2.0)], |d, p| {
        let (u, _, l) = bb_f(d, p);
        vec![ln(mk(d.n, |i| (d.c[i] - l[i]) / (u[i] - l[i])))]
    }, "Where price sits inside the bands. 1 is the top.", Opts::new().own().lv(&[0.0, 1.0]).mid(0.5));
    r.add("vol", "bbw", "Bollinger width", "bollinger_width", vec![pn(20.0), width(2.0)], |d, p| {
        let (u, m, l) = bb_f(d, p);
        vec![ar(mk(d.n, |i| 100.0 * (u[i] - l[i]) / m[i])).c("v")]
    }, "Lowest point often comes right before a big move.", Opts::new().own().no_vote().u("%"));
    r.add("vol", "env", "Envelopes", "envelopes", vec![pn(14.0), pf("k", "Distance, %", 1.5, 0.1, 10.0, 0.1)], |d, p| {
        let (m, k) = (sma(&d.c, p.u("n")), p.f("k"));
        let (u, l) = (m1(&m, |x, _| x * (1.0 + k / 100.0)), m1(&m, |x, _| x * (1.0 - k / 100.0)));
        band(u, m, l)
    }, "A fixed distance above and below an average.", band_opts());
    r.add("vol", "kelt", "Keltner channel", "keltner", vec![pn(20.0), width(2.0)], |d, p| {
        let m = ema(&d.c, p.u("n"));
        let (u, l) = spread(&m, &atr(d, 10), p.f("k"));
        band(u, m, l)
    }, "Like Bollinger, but the range is always averaged over 10 bars.", band_opts());
    r.add("vol", "donch", "Donchian channel", "donchian", vec![pn(20.0)], |d, p| {
        let (u, l) = (hh(&d.h, p.u("n")), ll(&d.l, p.u("n")));
        let m = m2(&u, &l, |x, y, _| (x + y) / 2.0);
        band(u, m, l)
    }, "The highest high and lowest low. Breaks start trends.",
        // a bar's own high is in the channel, so no close is ever over it: a break is one over the channel before the bar
        band_opts().edge(|_, e, i| if i > 0 { (e[1].at(i - 1), e[2].at(i - 1)) } else { (f64::NAN, f64::NAN) }));
    r.add("vol", "starc", "Starc bands", "starc", vec![pf("n", "Average", 6.0, 2.0, 60.0, 1.0), pf("a", "Range", 15.0, 2.0, 60.0, 1.0), width(2.0)], |d, p| {
        let m = sma(&d.c, p.u("n"));
        let (u, l) = spread(&m, &atr(d, p.u("a")), p.f("k"));
        band(u, m, l)
    }, "A short average with range around it.", band_opts());
    r.add("vol", "atr", "Average true range", "atr", vec![pn(14.0), pc("g", "Average", "Simple", &["Simple", "Smoothed"])],
        |d, p| vec![ar(avg(p.s("g"), &tr(d), p.u("n"))).c("v")], "How far one bar usually travels. Good for stops.", Opts::new().own().no_vote());
    r.add("vol", "natr", "Range in percent", "natr", vec![pn(14.0)],
        |d, p| vec![ar(m2(&atr(d, p.u("n")), &d.c, |x, y, _| 100.0 * x / y)).c("v")], "How far a bar travels, in percent of price. Smoothed average.", Opts::new().own().no_vote().u("%"));
    r.add("vol", "trng", "True range", "true_range", vec![], |d, _| vec![hs(tr(d)).c("v")], "The full travel of each bar, gaps included.", Opts::new().own().no_vote());
    r.add("vol", "std", "Standard deviation", "stdev", vec![pn(20.0)], |d, p| vec![ar(dev(&d.c, p.u("n"), 0)).c("v")], "How spread out the last closes are.", Opts::new().own().no_vote());
    // yearly figures count the bars a year of the timeframe has; the reference knows 1h only, where that is 8,760
    r.add("vol", "hv", "Historical volatility", "hist_vol", vec![pn(20.0)], |d, p| {
        let year = d.bars_a_year();
        let ret = mk(d.n, |i| if i > 0 { (d.c[i] / d.c[i - 1]).ln() } else { f64::NAN });
        vec![ar(m1(&dev(&ret, p.u("n"), 1), |x, _| x * sq(year) * 100.0)).c("v")]
    }, "Yearly volatility from closes.", Opts::new().own().no_vote().u("%"));
    r.add("vol", "park", "Parkinson", "parkinson", vec![pn(20.0)], |d, p| {
        let year = d.bars_a_year();
        let q = mk(d.n, |i| (d.h[i] / d.l[i]).ln().powi(2));
        vec![ar(m1(&sma(&q, p.u("n")), |x, _| sq(x / (4.0 * LN_2) * year) * 100.0)).c("v")]
    }, "Yearly volatility from highs and lows.", Opts::new().own().no_vote().u("%"));
    r.add("vol", "gk", "Garman Klass", "garman_klass", vec![pn(20.0)], |d, p| {
        let year = d.bars_a_year();
        let q = mk(d.n, |i| 0.5 * (d.h[i] / d.l[i]).ln().powi(2) - (2.0 * LN_2 - 1.0) * (d.c[i] / d.o[i]).ln().powi(2));
        vec![ar(m1(&sma(&q, p.u("n")), |x, _| sq(max(x, 0.0) * year) * 100.0)).c("v")]
    }, "Yearly volatility from all four prices.", Opts::new().own().no_vote().u("%"));
    r.add("vol", "yz", "Yang Zhang", "yang_zhang", vec![pn(20.0)], |d, p| {
        let year = d.bars_a_year();
        let n = p.u("n");
        let nf = n as f64;
        // overnight gaps, open to close moves, and the Rogers Satchell term of each bar
        let o = mk(d.n, |i| if i > 0 { (d.o[i] / d.c[i - 1]).ln() } else { f64::NAN });
        let c = mk(d.n, |i| if i > 0 { (d.c[i] / d.o[i]).ln() } else { f64::NAN });
        let rs = sma(&mk(d.n, |i| if i > 0 { (d.h[i] / d.o[i]).ln() * (d.h[i] / d.c[i]).ln() + (d.l[i] / d.o[i]).ln() * (d.l[i] / d.c[i]).ln() } else { f64::NAN }), n);
        let (so, sc) = (dev(&o, n, 1), dev(&c, n, 1));
        let k = 0.34 / (1.34 + (nf + 1.0) / (nf - 1.0));
        vec![ar(mk(d.n, |i| sq((so[i].powi(2) + k * sc[i].powi(2) + (1.0 - k) * rs[i]) * year) * 100.0)).c("v")]
    }, "The steadiest yearly estimate, counts gaps too.", Opts::new().own().no_vote().u("%"));
    r.add("vol", "chv", "Chaikin volatility", "chaikin_vol", vec![pn(10.0), pf("r", "Change", 10.0, 2.0, 60.0, 1.0)],
        |d, p| vec![ar(roc(&ema(&sub(&d.h, &d.l), p.u("n")), p.u("r"))).c("ud")], "Is the range growing or shrinking?", Opts::new().own().lv(&[0.0]).no_vote().u("%"));
    // `sqz` (Squeeze) is not ported: its third plot is a data-only carrier with an empty kind (`{ k: '', on }` in the
    // reference, the squeeze on / off flag per bar). `Plot.k` is a char and cannot be empty, and no field holds `on`.
    r.add("vol", "sqz", "Squeeze", "squeeze", vec![pn(20.0), width(2.0), pf("q", "Channel", 1.5, 0.5, 4.0, 0.5)], |d, p| {
        let n = p.u("n");
        let (s, m, a, u, l) = (dev(&d.c, n, 0), sma(&d.c, n), sma(&tr(d), n), hh(&d.h, n), ll(&d.l, n));
        // momentum: the close against the middle of its channel and its average, as a least squares line
        let h = lin(&mk(d.n, |i| d.c[i] - ((u[i] + l[i]) / 2.0 + m[i]) / 2.0), n).1;
        // the squeeze is on while the Bollinger bands sit inside the range channel
        let (k, q) = (p.f("k"), p.f("q"));
        let on = mk(d.n, |i| if k * s[i] < q * a[i] { 1.0 } else { 0.0 });
        let dots = dt(mk(d.n, |i| if ok(h[i]) { 0.0 } else { f64::NAN })).cf(d.n, |i| if on[i] != 0.0 { 'y' } else { 'l' }).radius(1.8);
        vec![hs(h), dots, Plot { k: 'x', y: Some(on), ..Default::default() }]
    }, "Yellow dots are the squeeze. The bars show which way it breaks.", Opts::new().own().mid(0.0));
    r.add("vol", "mass", "Mass index", "mass", vec![pf("n", "Average", 9.0, 2.0, 40.0, 1.0), pf("s", "Sum", 25.0, 5.0, 100.0, 1.0)], |d, p| {
        let e = ema(&sub(&d.h, &d.l), p.u("n"));
        vec![ln(sum(&div(&e, &ema(&e, p.u("n"))), p.u("s")))]
    }, "Over 27 and back under 26.5 warns of a turn.", Opts::new().own().lv(&[26.5, 27.0]).no_vote());
    r.add("vol", "ulc", "Ulcer index", "ulcer", vec![pn(14.0)], |d, p| {
        let h = hh(&d.c, p.u("n"));
        vec![ar(m1(&sma(&m2(&d.c, &h, |x, y, _| (100.0 * (x - y) / y).powi(2)), p.u("n")), |x, _| sq(x))).c("d")]
    }, "Only counts the pain, the depth of drops.", Opts::new().own().no_vote().u("%"));
    r.add("vol", "rvol", "Relative volatility", "rel_vol", vec![pn(14.0), pf("s", "Deviation", 10.0, 2.0, 60.0, 1.0)], |d, p| {
        let (s, c) = (dev(&d.c, p.u("s"), 0), chg(&d.c, 1));
        let a = ema(&m2(&s, &c, |x, y, _| if x.is_nan() { f64::NAN } else if y > 0.0 { x } else { 0.0 }), p.u("n"));
        let b = ema(&m2(&s, &c, |x, y, _| if x.is_nan() { f64::NAN } else if y <= 0.0 { x } else { 0.0 }), p.u("n"));
        // 50 where there is nothing to compare yet, as in the reference
        vec![ln(m2(&a, &b, |x, y, _| if yes(x + y) { 100.0 * x / (x + y) } else { 50.0 }))]
    }, "RSI, but counting volatility instead of price.", Opts::new().own().rg(0.0, 100.0).lv(&[40.0, 60.0]).mid(50.0));
}
