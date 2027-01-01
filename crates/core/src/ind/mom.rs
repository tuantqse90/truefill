//! Momentum (24): oscillators, each in its own pane.

use super::{pc, pf, pn, Opts, PSpec, Params, Registry};
use crate::data::Data;
use crate::plot::{ar, grow, hs, ln, lnc};
use crate::series::*;


/// `MP` of the reference: the parameters MACD, its histogram and (the first three) the percent form share.
fn mp() -> Vec<PSpec> {
    vec![pf("f", "Fast", 12.0, 2.0, 100.0, 1.0), pf("s", "Slow", 26.0, 5.0, 200.0, 1.0), pf("q", "Signal", 9.0, 2.0, 50.0, 1.0),
        pc("g", "Signal line", "Simple", &["Simple", "Exponential"])]
}
/// (the gap between the two averages, its signal line).
fn macd(d: &Data, p: &Params) -> (S, S) {
    let m = sub(&ema(&d.c, p.u("f")), &ema(&d.c, p.u("s")));
    let g = avg(p.s("g"), &m, p.u("q"));
    (m, g)
}
/// Awesome oscillator: fast minus slow average of the middle price.
fn ao_f(d: &Data) -> S {
    let m = med(d);
    sub(&sma(&m, 5), &sma(&m, 34))
}

pub fn register(r: &mut Registry) {
    r.add("mom", "rsi", "RSI", "rsi", vec![pn(14.0)], |d, p| vec![ln(rsi(&d.c, p.u("n")))],
        "Over 70 ran up fast, under 30 fell fast.", Opts::new().own().rg(0.0, 100.0).lv(&[30.0, 70.0]).mid(50.0));
    r.add("mom", "stoch", "Stochastic", "stochastic", vec![pf("n", "Bars", 5.0, 2.0, 100.0, 1.0), pf("s", "Slow", 3.0, 1.0, 20.0, 1.0), pf("q", "Signal", 3.0, 1.0, 20.0, 1.0)], |d, p| {
        let (a, b) = (hh(&d.h, p.u("n")), ll(&d.l, p.u("n")));
        let (x, y) = (sum(&sub(&d.c, &b), p.u("s")), sum(&sub(&a, &b), p.u("s")));
        // the reference reads 100 where the range is flat and also where it is not known yet (the first bars)
        let k = m2(&x, &y, |u, v, _| if yes(v) { 100.0 * u / v } else { 100.0 });
        let g = sma(&k, p.u("q"));
        vec![ln(k), lnc(g, "d", 1.3)]
    }, "Where the close sits between the recent low and high.", Opts::new().own().rg(0.0, 100.0).lv(&[20.0, 80.0]).mid(50.0));
    r.add("mom", "srsi", "Stochastic RSI", "stoch_rsi", vec![pn(14.0), pf("s", "Slow", 3.0, 1.0, 20.0, 1.0)], |d, p| {
        let n = p.u("n");
        let x = rsi(&d.c, n);
        let (a, b) = (hh(&x, n), ll(&x, n));
        let k = sma(&mk(d.n, |i| if a[i] == b[i] { 50.0 } else { 100.0 * (x[i] - b[i]) / (a[i] - b[i]) }), p.u("s"));
        let g = sma(&k, 3);
        vec![ln(k), lnc(g, "d", 1.3)]
    }, "The stochastic of RSI. Its second line always averages 3 bars.", Opts::new().own().rg(0.0, 100.0).lv(&[20.0, 80.0]).mid(50.0));
    r.add("mom", "macd", "MACD", "macd", mp(), |d, p| {
        let (m, g) = macd(d, p);
        vec![hs(m).alpha(0.55), lnc(g, "y", 1.6)]
    }, "The gap between two averages, and its own average.", Opts::new().own().mid(0.0).vt(|_, e, i| sign(e[0].at(i) - e[1].at(i))));
    r.add("mom", "osma", "MACD histogram", "osma", mp(), |d, p| {
        let (m, g) = macd(d, p);
        vec![hs(sub(&m, &g))]
    }, "MACD minus its signal. Crosses zero when MACD crosses its signal.", Opts::new().own().mid(0.0));
    r.add("mom", "cci", "Commodity channel", "cci", vec![pn(14.0)], |d, p| {
        let n = p.u("n");
        let t = typ(d);
        let m = sma(&t, n);
        // distance from the average, in units of the mean absolute deviation
        vec![ln(win(&t, n, |s, e| {
            let mut q = 0.0;
            for k in s..=e { q += abs(t[k] - m[e]); }
            if yes(q) { (t[e] - m[e]) / (0.015 * q / n as f64) } else { 0.0 }
        }))]
    }, "How far price is from its usual spread.", Opts::new().own().lv(&[-100.0, 100.0]).mid(0.0));
    r.add("mom", "mom", "Momentum", "momentum", vec![pn(14.0)], |d, p| {
        let n = p.u("n");
        vec![ln(mk(d.n, |i| if i >= n { d.c[i] / d.c[i - n] * 100.0 } else { f64::NAN }))]
    }, "Price now as a percent of price then.", Opts::new().own().lv(&[100.0]).mid(100.0));
    r.add("mom", "roc", "Rate of change", "roc", vec![pn(12.0)], |d, p| vec![ar(roc(&d.c, p.u("n"))).c("ud")],
        "Percent gained or lost over the last bars.", Opts::new().own().lv(&[0.0]).mid(0.0).u("%"));
    r.add("mom", "wpr", "Williams %R", "williams_r", vec![pn(14.0)], |d, p| vec![ln(m1(&stoch(d, p.u("n")), |x, _| x - 100.0))],
        "The stochastic read from the top down.", Opts::new().own().rg(-100.0, 0.0).lv(&[-80.0, -20.0]).mid(-50.0));
    r.add("mom", "dem", "DeMarker", "demarker", vec![pn(14.0)], |d, p| {
        let n = p.u("n");
        let a = sma(&mk(d.n, |i| if i > 0 { max(d.h[i] - d.h[i - 1], 0.0) } else { f64::NAN }), n);
        let b = sma(&mk(d.n, |i| if i > 0 { max(d.l[i - 1] - d.l[i], 0.0) } else { f64::NAN }), n);
        // 0, not NaN, before there are enough bars: as the reference
        vec![ln(m2(&a, &b, |x, y, _| if yes(x + y) { x / (x + y) } else { 0.0 }))]
    }, "Compares new highs with new lows.", Opts::new().own().rg(0.0, 1.0).lv(&[0.3, 0.7]).mid(0.5));
    r.add("mom", "trix", "TRIX", "trix", vec![pn(14.0)], |d, p| {
        let n = p.u("n");
        let e = ema(&ema(&ema(&d.c, n), n), n);
        vec![ar(roc(&e, 1)).c("ud")]
    }, "Speed of a triple average, with the noise gone.", Opts::new().own().lv(&[0.0]).mid(0.0).u("%"));
    r.add("mom", "rvi", "Relative vigor", "rvi", vec![pn(10.0)], |d, p| {
        let n = p.u("n");
        // weights 1 2 2 1 over four bars
        let q = |a: &[f64]| mk(a.len(), |i| if i > 2 { (a[i] + 2.0 * a[i - 1] + 2.0 * a[i - 2] + a[i - 3]) / 6.0 } else { f64::NAN });
        let v = div(&sum(&q(&sub(&d.c, &d.o)), n), &sum(&q(&sub(&d.h, &d.l)), n));
        let g = q(&v);
        vec![ln(v), lnc(g, "d", 1.3)]
    }, "Do bars close stronger than they open?", Opts::new().own().lv(&[0.0]).mid(0.0).vt(|_, e, i| sign(e[0].at(i) - e[1].at(i))));
    r.add("mom", "bulls", "Bulls power", "bulls", vec![pn(13.0)], |d, p| vec![hs(sub(&d.h, &ema(&d.c, p.u("n"))))],
        "How far buyers push over the average.", Opts::new().own().mid(0.0));
    r.add("mom", "bears", "Bears power", "bears", vec![pn(13.0)], |d, p| vec![hs(sub(&d.l, &ema(&d.c, p.u("n"))))],
        "How far sellers push under the average.", Opts::new().own().mid(0.0));
    r.add("mom", "ao", "Awesome", "awesome", vec![], |d, _| {
        let a = ao_f(d);
        vec![hs(a.clone()).cf(d.n, grow(&a))]
    }, "Fast minus slow average of the middle price.", Opts::new().own().mid(0.0));
    r.add("mom", "ac", "Accelerator", "accelerator", vec![], |d, _| {
        let a = ao_f(d);
        let b = sub(&a, &sma(&a, 5));
        vec![hs(b.clone()).cf(d.n, grow(&b))]
    }, "Speed of the awesome oscillator. Turns first.", Opts::new().own().mid(0.0));
    r.add("mom", "uo", "Ultimate", "ultimate", vec![pf("a", "Short", 7.0, 2.0, 50.0, 1.0), pf("b", "Middle", 14.0, 5.0, 100.0, 1.0), pf("c", "Long", 28.0, 10.0, 200.0, 1.0)], |d, p| {
        // buying pressure and true range, both measured from the lower of this low and the last close
        let x = mk(d.n, |i| if i > 0 { d.c[i] - min(d.l[i], d.c[i - 1]) } else { f64::NAN });
        let t = mk(d.n, |i| if i > 0 { max(d.h[i], d.c[i - 1]) - min(d.l[i], d.c[i - 1]) } else { f64::NAN });
        let f = |n: usize| div(&sum(&x, n), &sum(&t, n));
        let (a, b, c) = (f(p.u("a")), f(p.u("b")), f(p.u("c")));
        vec![ln(mk(d.n, |i| 100.0 * (4.0 * a[i] + 2.0 * b[i] + c[i]) / 7.0))]
    }, "Three speeds in one line, fewer false turns.", Opts::new().own().rg(0.0, 100.0).lv(&[30.0, 70.0]).mid(50.0));
    r.add("mom", "tsi", "True strength", "tsi", vec![pf("a", "Long", 25.0, 5.0, 100.0, 1.0), pf("b", "Short", 13.0, 2.0, 50.0, 1.0)], |d, p| {
        let c = chg(&d.c, 1);
        let f = |x: &[f64]| ema(&ema(x, p.u("a")), p.u("b"));
        let t = m2(&f(&c), &f(&m1(&c, |x, _| abs(x))), |x, y, _| if yes(y) { 100.0 * x / y } else { 0.0 });
        let g = ema(&t, 13);
        vec![ln(t), lnc(g, "d", 1.3)]
    }, "Momentum smoothed twice. Its signal always averages 13 bars.", Opts::new().own().lv(&[0.0]).mid(0.0));
    r.add("mom", "cmo", "Chande momentum", "cmo", vec![pn(14.0)], |d, p| {
        let n = p.u("n");
        let c = chg(&d.c, 1);
        let a = sum(&m1(&c, |x, _| if x.is_nan() { x } else { max(x, 0.0) }), n);
        let b = sum(&m1(&c, |x, _| if x.is_nan() { x } else { max(-x, 0.0) }), n);
        vec![ar(m2(&a, &b, |x, y, _| if yes(x + y) { 100.0 * (x - y) / (x + y) } else { 0.0 })).c("ud")]
    }, "Gains minus losses, from -100 to 100.", Opts::new().own().rg(-100.0, 100.0).lv(&[-50.0, 50.0]).mid(0.0));
    r.add("mom", "ppo", "Percent price", "ppo", mp()[..3].to_vec(), |d, p| {
        let s = ema(&d.c, p.u("s"));
        let m = m2(&ema(&d.c, p.u("f")), &s, |x, y, _| 100.0 * (x - y) / y);
        let g = ema(&m, p.u("q"));
        vec![hs(sub(&m, &g)).alpha(0.5), ln(m), lnc(g, "d", 1.3)]
    }, "MACD in percent, so you can compare two coins.", Opts::new().own().mid(0.0).u("%").vt(|_, e, i| sign(e[0].at(i))).val(|_, e, i| e[1].at(i)));
    r.add("mom", "kst", "Know sure thing", "kst", vec![pf("q", "Signal", 9.0, 2.0, 40.0, 1.0)], |d, p| {
        let f = |n: usize, s: usize| sma(&roc(&d.c, n), s);
        let (a, b, c, e) = (f(10, 10), f(15, 10), f(20, 10), f(30, 15));
        let k = mk(d.n, |i| a[i] + 2.0 * b[i] + 3.0 * c[i] + 4.0 * e[i]);
        let g = sma(&k, p.u("q"));
        vec![ln(k), lnc(g, "d", 1.3)]
    }, "Four speeds of change added together.", Opts::new().own().lv(&[0.0]).mid(0.0));
    r.add("mom", "fish", "Fisher transform", "fisher", vec![pn(9.0)], |d, p| {
        let n = p.u("n");
        let m = med(d);
        let (a, b) = (hh(&m, n), ll(&m, n));
        let mut o = nul(d.n);
        let (mut v, mut f) = (0.0_f64, 0.0_f64);
        for i in beg(&a)..d.n {
            // where the middle price sits in its range, smoothed and kept inside (-1, 1), then stretched by atanh. No range
            // at all is the middle; a smallest range in dollars would leave a coin of $0.0001 at the bottom for good (#846)
            let w = a[i] - b[i];
            v = 0.66 * (if w > 0.0 { (m[i] - b[i]) / w - 0.5 } else { 0.0 }) + 0.67 * v;
            if v > 0.99 { v = 0.999; }
            if v < -0.99 { v = -0.999; }
            f = 0.5 * (((1.0 + v) / (1.0 - v)).ln() + f);
            o[i] = f;
        }
        let g = ago(&o, 1);
        vec![ln(o), lnc(g, "d", 1.3)]
    }, "Makes turning points sharp and easy to see.", Opts::new().own().lv(&[0.0]).mid(0.0));
    r.add("mom", "crsi", "Connors RSI", "connors_rsi", vec![pf("n", "RSI", 3.0, 2.0, 20.0, 1.0), pf("s", "Streak", 2.0, 2.0, 20.0, 1.0), pf("r", "Rank", 100.0, 20.0, 300.0, 1.0)], |d, p| {
        // the streak: bars in a row the close rose (positive) or fell (negative)
        let mut q = 0.0;
        let s = mk(d.n, |i| {
            let c = if i > 0 { sign(d.c[i] - d.c[i - 1]) } else { 0.0 };
            q = if c == 0.0 { 0.0 } else if sign(q) == c { q + c } else { c };
            q
        });
        let (a, b, x) = (rsi(&d.c, p.u("n")), rsi(&s, p.u("s")), roc(&d.c, 1));
        // the rank: percent of the last `r` one-bar changes that were smaller than this one
        let w = p.u("r");
        let mut k = nul(d.n);
        for i in (w + 1)..d.n {
            let mut z = 0.0;
            for j in (i - w)..i { if x[j] < x[i] { z += 1.0; } }
            k[i] = 100.0 * z / w as f64;
        }
        vec![ln(mk(d.n, |i| (a[i] + b[i] + k[i]) / 3.0))]
    }, "Built for quick dips. Under 10 is very stretched.", Opts::new().own().rg(0.0, 100.0).lv(&[10.0, 90.0]).mid(50.0));
    r.add("mom", "copp", "Coppock", "coppock", vec![pf("n", "Smooth", 10.0, 2.0, 40.0, 1.0)], |d, p| vec![ar(wma(&add(&roc(&d.c, 14), &roc(&d.c, 11)), p.u("n"))).c("ud")],
        "A slow curve made to find long bottoms.", Opts::new().own().lv(&[0.0]).mid(0.0));
}
