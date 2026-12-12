//! Averages (20) and MetaTrader's "Moving average" with its four methods.

use super::{pc, pf, pn, Opts, Registry};
use crate::plot::{ln, lnc, mks};
use crate::series::*;

fn dema_f(a: &[f64], n: usize) -> S {
    let e = ema(a, n);
    m2(&e, &ema(&e, n), |x, y, _| 2.0 * x - y)
}
fn tema_f(a: &[f64], n: usize) -> S {
    let e = ema(a, n);
    let f = ema(&e, n);
    let g = ema(&f, n);
    mk(a.len(), |i| 3.0 * e[i] - 3.0 * f[i] + g[i])
}
fn hma_f(a: &[f64], n: usize) -> S {
    let (x, y) = (wma(a, n / 2), wma(a, n));
    wma(&m2(&x, &y, |p, q, _| 2.0 * p - q), (n as f64).sqrt().floor() as usize)
}
fn zlema_f(a: &[f64], n: usize) -> S {
    let k = (n - 1) / 2;
    ema(&mk(a.len(), |i| if i >= k { 2.0 * a[i] - a[i - k] } else { f64::NAN }), n)
}
fn trima_f(a: &[f64], n: usize) -> S {
    if n % 2 == 1 { sma(&sma(a, (n + 1) / 2), (n + 1) / 2) } else { sma(&sma(a, n / 2), n / 2 + 1) }
}
fn median_f(a: &[f64], n: usize) -> S {
    win(a, n, |s, e| {
        let mut q: Vec<f64> = a[s..=e].to_vec();
        q.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
        let h = n >> 1;
        if n % 2 == 1 { q[h] } else { (q[h - 1] + q[h]) / 2.0 }
    })
}

/// `one(id, name, py, f, w, n)` of the reference: one line over the close, one parameter.
fn one(r: &mut Registry, id: &'static str, name: &'static str, py: &'static str, f: fn(&[f64], usize) -> S, w: &'static str, n: f64) {
    r.add("avg", id, name, py, vec![pn(n)], move |d, p| vec![ln(f(&d.c, p.u("n")))], w, Opts::new());
}

pub fn register(r: &mut Registry) {
    one(r, "sma", "Simple average", "sma", sma, "The plain average of the last closes.", 20.0);
    one(r, "ema", "Exponential average", "ema", ema, "Newer closes count more, so it turns sooner.", 20.0);
    one(r, "smma", "Smoothed average", "smma", rma, "A slow average that never fully drops old closes.", 20.0);
    one(r, "lwma", "Weighted average", "lwma", wma, "The last close counts most, the oldest counts least.", 20.0);
    one(r, "dema", "Double exponential", "dema", dema_f, "Two averages combined to remove most of the delay.", 20.0);
    one(r, "tema", "Triple exponential", "tema", tema_f, "Three averages combined, faster again than the double.", 20.0);
    r.add("avg", "ama", "Adaptive average", "ama", vec![pn(9.0), pf("f", "Fast", 2.0, 2.0, 30.0, 1.0), pf("s", "Slow", 30.0, 10.0, 100.0, 1.0)], |d, p| {
        let (n, a) = (p.u("n"), &d.c);
        let mut o = nul(d.n);
        let (f, s) = (2.0 / (p.f("f") + 1.0), 2.0 / (p.f("s") + 1.0));
        if n >= d.n { return vec![ln(o)]; }
        let mut v = a[n];
        for i in n..d.n {
            let mut q = 0.0;
            for k in (i + 1 - n)..=i { q += abs(a[k] - a[k - 1]); }
            let e = if q != 0.0 { abs(a[i] - a[i - n]) / q } else { 0.0 };
            v += (e * (f - s) + s).powi(2) * (a[i] - v);
            o[i] = v;
        }
        vec![ln(o)]
    }, "Runs with a trend, sits still when price goes nowhere.", Opts::new());
    r.add("avg", "frama", "Fractal adaptive", "frama", vec![pf("n", "Bars", 14.0, 4.0, 100.0, 2.0)], |d, p| {
        let n = p.u("n");
        let nf = n as f64;
        let mut o = nul(d.n);
        let (h1, l1, h2, l2) = (hh(&d.h, n), ll(&d.l, n), hh(&d.h, 2 * n), ll(&d.l, 2 * n));
        if 2 * n > d.n || n == 0 { return vec![ln(o)]; }
        let mut v = d.c[2 * n - 1];
        for i in (2 * n - 1)..d.n {
            let a = (h1[i] - l1[i]) / nf;
            let b = (h1[i - n] - l1[i - n]) / nf;
            let c = (h2[i] - l2[i]) / (2.0 * nf);
            let dd = ((a + b).ln() - c.ln()) / std::f64::consts::LN_2;
            let k = (-4.6 * (dd - 1.0)).exp();
            v = k * d.c[i] + (1.0 - k) * v;
            o[i] = v;
        }
        vec![ln(o)]
    }, "Uses how jagged price is to set its own speed.", Opts::new());
    r.add("avg", "vidya", "Variable index", "vidya", vec![pf("n", "Momentum bars", 9.0, 2.0, 200.0, 1.0), pf("m", "Average bars", 12.0, 2.0, 200.0, 1.0)], |d, p| {
        let n = p.u("n");
        let c = chg(&d.c, 1);
        let u = sum(&m1(&c, |x, _| max(x, 0.0)), n);
        let w = sum(&m1(&c, |x, _| max(-x, 0.0)), n);
        let mut o = nul(d.n);
        let k = 2.0 / (p.f("m") + 1.0);
        if n >= d.n { return vec![ln(o)]; }
        let mut v = d.c[n];
        for i in n..d.n {
            let q = if u[i] + w[i] != 0.0 { abs(u[i] - w[i]) / (u[i] + w[i]) } else { 0.0 };
            v += k * q * (d.c[i] - v);
            o[i] = v;
        }
        vec![ln(o)]
    }, "Speeds up when momentum is strong.", Opts::new());
    one(r, "hma", "Hull average", "hma", hma_f, "Very smooth and very quick, can overshoot turns.", 20.0);
    one(r, "zlema", "Zero lag average", "zlema", zlema_f, "Adds back the move the average missed.", 20.0);
    r.add("avg", "t3", "T3", "t3", vec![pn(10.0), pf("v", "Volume factor", 0.7, 0.0, 1.0, 0.05)], |d, p| {
        let mut e: Vec<S> = vec![d.c.clone()];
        for k in 0..6 { let x = ema(&e[k], p.u("n")); e.push(x); }
        let a = p.f("v");
        let (a2, a3) = (a * a, a * a * a);
        vec![ln(mk(d.n, |i| -a3 * e[6][i] + (3.0 * a2 + 3.0 * a3) * e[5][i] + (-6.0 * a2 - 3.0 * a - 3.0 * a3) * e[4][i] + (1.0 + 3.0 * a + a3 + 3.0 * a2) * e[3][i]))]
    }, "Six passes of smoothing with little delay.", Opts::new());
    r.add("avg", "alma", "Arnaud Legoux", "alma", vec![pn(20.0), pf("o", "Offset", 0.85, 0.0, 1.0, 0.05), pf("s", "Sigma", 6.0, 1.0, 12.0, 1.0)], |d, p| {
        let n = p.u("n");
        let m = p.f("o") * (n as f64 - 1.0);
        let s = n as f64 / p.f("s");
        let w = mk(n, |k| (-((k as f64 - m).powi(2)) / (2.0 * s * s)).exp());
        let q: f64 = w.iter().sum();
        vec![ln(win(&d.c, n, |a, _| { let mut z = 0.0; for k in 0..n { z += w[k] * d.c[a + k]; } z / q }))]
    }, "A bell curve decides which closes count.", Opts::new());
    r.add("avg", "vwma", "Volume weighted average", "vwma", vec![pn(20.0)], |d, p| {
        let n = p.u("n");
        vec![ln(div(&sum(&m2(&d.c, &d.v, |x, v, _| x * v), n), &sum(&d.v, n)))]
    }, "Busy hours count more than quiet ones.", Opts::new());
    one(r, "lsma", "Least squares average", "lsma", |a, n| lin(a, n).1, "Where the best straight line ends right now.", 25.0);
    r.add("avg", "mcg", "McGinley", "mcginley", vec![pn(14.0)], |d, p| {
        let mut o = nul(d.n);
        if d.n == 0 { return vec![ln(o)]; }
        let n = p.f("n");
        let mut v = d.c[0];
        for i in 0..d.n {
            v += (d.c[i] - v) / (0.6 * n * (d.c[i] / v).powi(4));
            o[i] = v;
        }
        vec![ln(o)]
    }, "Follows falls faster than rises.", Opts::new());
    one(r, "trima", "Triangular average", "trima", trima_f, "An average of an average, smoothest of all.", 20.0);
    one(r, "mdn", "Moving median", "median", median_f, "The middle close, so one spike changes nothing.", 20.0);
    r.add("avg", "ribbon", "Ribbon of averages", "ribbon", vec![pf("n", "First", 10.0, 3.0, 30.0, 1.0), pf("s", "Step", 10.0, 2.0, 30.0, 1.0)], |d, p| {
        const C: [&str; 8] = ["y", "#E8C63F", "#C9B85A", "#A6A87A", "#7F97A0", "#5F8BC4", "#4C8FE2", "u"];
        (0..8).map(|k| lnc(ema(&d.c, p.u("n") + k * p.u("s")), C[k], 1.3)).collect()
    }, "Eight averages. Spread means trend, knots mean none.", Opts::new());
    r.add("avg", "cross", "Two averages", "cross", vec![pf("f", "Fast", 15.0, 2.0, 100.0, 1.0), pf("s", "Slow", 140.0, 10.0, 300.0, 1.0)], |d, p| {
        let (a, b) = (ema(&d.c, p.u("f")), ema(&d.c, p.u("s")));
        let mut m = Vec::new();
        for i in 2..d.n {
            if (a[i] > b[i]) != (a[i - 1] > b[i - 1]) { m.push((i, b[i], if a[i] > b[i] { 1 } else { -1 })); }
        }
        vec![ln(a), lnc(b, "i", 1.5), mks(m)]
    }, "Buy where the fast one crosses above the slow one.", Opts::new().vt(|_, e, i| sign(e[0].at(i) - e[1].at(i))));
    // MetaTrader's "Moving Average": one indicator, four methods.
    r.add("mt5", "ma", "Moving average", "ma", vec![pn(14.0), pc("g", "Method", "Simple", &["Simple", "Exponential", "Smoothed", "Weighted"])],
        |d, p| vec![ln(avg(p.s("g"), &d.c, p.u("n")))], "One average, four ways to count it.", Opts::new());
}
