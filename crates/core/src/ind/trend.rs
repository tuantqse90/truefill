//! Trend (20): which way price is going and how strongly.

use super::{pf, pn, Opts, Params, Registry};
use crate::data::Data;
use crate::plot::{ar, cds, dt, fl, grow, hs, ln, lnc, Plot};
use crate::series::*;

/// `e.a[i]` of the reference for a series a plot may not have: NaN outside it.
fn at(s: &Option<S>, i: usize) -> f64 { s.as_ref().and_then(|v| v.get(i)).copied().unwrap_or(f64::NAN) }
/// True range with the first bar missing (it has no close before it).
fn tr1(d: &Data) -> S {
    let mut t = tr(d);
    if let Some(x) = t.first_mut() { *x = f64::NAN; }
    t
}

/// `adxOf`: (ADX, plus line, minus line). `w` is Wilder's order: smooth the movement and the range, then divide.
fn adx_of(d: &Data, n: usize, f: fn(&[f64], usize) -> S, w: bool) -> (S, S, S) {
    let (p, m) = dm(d);
    let t = tr1(d);
    let (a, b) = if w {
        let s = f(&t, n);
        (m2(&f(&p, n), &s, |x, y, _| 100.0 * x / y), m2(&f(&m, n), &s, |x, y, _| 100.0 * x / y))
    } else {
        let pct = |x: f64, y: f64, _: usize| if yes(y) { 100.0 * x / y } else { 0.0 };
        (f(&m2(&p, &t, pct), n), f(&m2(&m, &t, pct), n))
    };
    let dx = m2(&a, &b, |x, y, _| if yes(x + y) { 100.0 * abs(x - y) / (x + y) } else { 0.0 });
    (f(&dx, n), a, b)
}
/// `adxE`: the three lines of either ADX.
fn adx_e(f: fn(&[f64], usize) -> S, w: bool) -> impl Fn(&Data, &Params) -> Vec<Plot> + Send + Sync + 'static {
    move |d, p| {
        let (x, a, b) = adx_of(d, p.u("n"), f, w);
        vec![lnc(x, "y", 2.2), lnc(a, "u", 1.3), lnc(b, "d", 1.3)]
    }
}
/// `diV`: the plus line against the minus line.
fn di_v(_: &Data, e: &[Plot], i: usize) -> f64 { sign(e[1].at(i) - e[2].at(i)) }

/// `aroonF`: (up, down). 100 when the highest high / lowest low of the last `n + 1` bars is the bar itself.
fn aroon_f(d: &Data, n: usize) -> (S, S) {
    let (mut u, mut w) = (nul(d.n), nul(d.n));
    for i in n..d.n {
        let (mut a, mut b) = (i - n, i - n);
        for k in (i - n)..=i {
            if d.h[k] >= d.h[a] { a = k; }
            if d.l[k] <= d.l[b] { b = k; }
        }
        u[i] = 100.0 * (n + a - i) as f64 / n as f64;
        w[i] = 100.0 * (n + b - i) as f64 / n as f64;
    }
    (u, w)
}

pub fn register(r: &mut Registry) {
    r.add("trend", "adx", "Average directional", "adx", vec![pn(14.0)], adx_e(ema, false),
        "Yellow over 25 means a real trend. The higher colour leads it.", Opts::new().own().lv(&[25.0]).vt(di_v));
    r.add("trend", "adxw", "Directional, Wilder", "adx_wilder", vec![pn(14.0)], adx_e(rma, true),
        "The original, slower version of the same idea.", Opts::new().own().lv(&[25.0]).vt(di_v));
    r.add("trend", "psar", "Parabolic SAR", "psar", vec![pf("s", "Step", 0.02, 0.005, 0.1, 0.005), pf("m", "Most", 0.2, 0.05, 0.5, 0.05)], |d, p| {
        let (s, w) = sar_of(d, p.f("s"), p.f("m"));
        vec![dt(s).cf(d.n, |i| if w[i] > 0.0 { 'u' } else { 'd' })]
    }, "Dots that trail price. They flip when the trend breaks.", Opts::new());
    r.add("trend", "ichi", "Ichimoku", "ichimoku", vec![pf("a", "Turn", 9.0, 3.0, 60.0, 1.0), pf("b", "Base", 26.0, 10.0, 120.0, 1.0), pf("s", "Span", 52.0, 20.0, 240.0, 1.0)], |d, p| {
        let b = p.u("b");
        // middle of the highest high and the lowest low
        let m = |n: usize| m2(&hh(&d.h, n), &ll(&d.l, n), |x, y, _| (x + y) / 2.0);
        let (t, k) = (m(p.u("a")), m(b));
        let a1 = fwd(&m2(&t, &k, |x, y, _| (x + y) / 2.0), b);
        let b1 = fwd(&m(p.u("s")), b);
        let lag = mk(d.n, |i| if i + b < d.n { d.c[i + b] } else { f64::NAN });
        vec![fl(a1, b1).c("ud"), lnc(t, "y", 1.6), lnc(k, "v", 1.6), lnc(lag, "t", 1.1).back()]
    }, "Above the cloud is up, below is down, inside is neither.", Opts::new().fut(26).edge(|_, e, i| (at(&e[0].a, i), at(&e[0].b, i))).vt(|d, e, i| {
        let (x, y) = (at(&e[0].a, i), at(&e[0].b, i));
        let (a, b) = (max(x, y), min(x, y));
        if d.c[i] > a { 1.0 } else if d.c[i] < b { -1.0 } else { 0.0 }
    }));
    r.add("trend", "super", "Supertrend", "supertrend", vec![pn(10.0), pf("k", "Width", 3.0, 1.0, 8.0, 0.5)], |d, p| {
        let (s, w) = super_t(d, p.u("n"), p.f("k"));
        let (up, dn) = (pick(&s, &w, 1.0), pick(&s, &w, -1.0));
        vec![fl(up.clone(), d.c.clone()).c("u").alpha(0.1), fl(dn.clone(), d.c.clone()).c("d").alpha(0.1), lnc(up, "u", 2.2), lnc(dn, "d", 2.2)]
    }, "One line under an up trend, over a down trend.", Opts::new().turns()
        .vt(|_, e, i| if ok(e[2].at(i)) { 1.0 } else if ok(e[3].at(i)) { -1.0 } else { 0.0 })
        .val(|_, e, i| if ok(e[2].at(i)) { e[2].at(i) } else { e[3].at(i) }));
    r.add("trend", "alli", "Alligator", "alligator", vec![pf("j", "Jaw", 13.0, 5.0, 60.0, 1.0), pf("t", "Teeth", 8.0, 3.0, 40.0, 1.0), pf("l", "Lips", 5.0, 2.0, 30.0, 1.0)], |d, p| {
        let m = med(d);
        vec![ln(fwd(&rma(&m, p.u("j")), 8)).c("u"), ln(fwd(&rma(&m, p.u("t")), 5)).c("d"), ln(fwd(&rma(&m, p.u("l")), 3)).c("t")]
    }, "Three lines. Apart it is feeding, tangled it sleeps.", Opts::new().fut(8).vt(|_, e, i| {
        let (a, b, c) = (e[0].at(i), e[1].at(i), e[2].at(i));
        if c > b && b > a { 1.0 } else if c < b && b < a { -1.0 } else { 0.0 }
    }));
    r.add("trend", "gator", "Gator", "gator", vec![pf("j", "Jaw", 13.0, 5.0, 60.0, 1.0), pf("t", "Teeth", 8.0, 3.0, 40.0, 1.0), pf("l", "Lips", 5.0, 2.0, 30.0, 1.0)], |d, p| {
        let m = med(d);
        let (j, t, l) = (fwd(&rma(&m, p.u("j")), 8), fwd(&rma(&m, p.u("t")), 5), fwd(&rma(&m, p.u("l")), 3));
        let a = mk(d.n, |i| abs(j[i] - t[i]));
        let b = mk(d.n, |i| -abs(t[i] - l[i]));
        let up = hs(a.clone()).cf(d.n, grow(&a));
        // the lower bars grow downwards; the first bar has nothing before it
        let down = hs(b.clone()).cf(d.n, |i| if i > 0 && b[i] <= b[i - 1] { 'u' } else { 'd' });
        vec![up, down]
    }, "Bars grow on both sides while the trend widens.", Opts::new().own().no_vote());
    r.add("trend", "aroon", "Aroon", "aroon", vec![pn(25.0)], |d, p| {
        let (u, w) = aroon_f(d, p.u("n"));
        vec![ln(u).c("u"), ln(w).c("d")]
    }, "How long since the last high and the last low.", Opts::new().own().rg(0.0, 100.0).lv(&[30.0, 70.0]).vt(|_, e, i| sign(e[0].at(i) - e[1].at(i))));
    r.add("trend", "aroono", "Aroon oscillator", "aroon_osc", vec![pn(25.0)], |d, p| {
        let (u, w) = aroon_f(d, p.u("n"));
        vec![ar(sub(&u, &w)).c("ud")]
    }, "Both Aroon lines as one. Over zero, highs are newer.", Opts::new().own().rg(-100.0, 100.0).lv(&[0.0]).mid(0.0));
    r.add("trend", "vortex", "Vortex", "vortex", vec![pn(14.0)], |d, p| {
        let n = p.u("n");
        let s = sum(&tr1(d), n);
        let a = sum(&mk(d.n, |i| if i > 0 { abs(d.h[i] - d.l[i - 1]) } else { f64::NAN }), n);
        let b = sum(&mk(d.n, |i| if i > 0 { abs(d.l[i] - d.h[i - 1]) } else { f64::NAN }), n);
        vec![ln(div(&a, &s)).c("u"), ln(div(&b, &s)).c("d")]
    }, "Two lines swap places when the trend turns.", Opts::new().own().lv(&[1.0]).vt(|_, e, i| sign(e[0].at(i) - e[1].at(i))));
    r.add("trend", "regch", "Regression channel", "reg_channel", vec![pf("n", "Bars", 100.0, 20.0, 400.0, 1.0), pf("k", "Width", 2.0, 0.5, 4.0, 0.5)], |d, p| {
        let n = p.u("n").min(d.n);
        let (s, e) = (d.n - n, d.n.saturating_sub(1));
        // slope of the line over the last n bars and its value at the last bar (nothing to read without bars)
        let q = lin(&d.c, n);
        let (b, v) = if d.n > 0 { (q.0[e], q.1[e]) } else { (f64::NAN, f64::NAN) };
        // width: the root mean square distance of the closes from the line
        let mut z = 0.0;
        for k in s..d.n { z += (d.c[k] - (v - b * (e - k) as f64)).powi(2); }
        let z = sq(z / n as f64) * p.f("k");
        let f = |o: f64| mk(d.n, |i| if i < s { f64::NAN } else { v - b * (e - i) as f64 + o });
        let (m, u, w) = (f(0.0), f(z), f(-z));
        let c = if b > 0.0 { "u" } else { "d" };
        vec![fl(u.clone(), w.clone()).c(c).alpha(0.12), lnc(m, "y", 1.6), lnc(u, c, 1.3), lnc(w, c, 1.3)]
    }, "The best straight line and how far price strays from it.", Opts::new().vt(|_, e, _| if e[0].col.as_deref() == Some("u") { 1.0 } else { -1.0 }));
    r.add("trend", "slope", "Regression slope", "slope", vec![pn(14.0)], |d, p| vec![hs(lin(&d.c, p.u("n")).0)],
        "How steep the best line is, in price per bar.", Opts::new().own().mid(0.0));
    r.add("trend", "chand", "Chandelier exit", "chandelier", vec![pn(22.0), pf("k", "Width", 3.0, 1.0, 8.0, 0.5)], |d, p| {
        let (n, k) = (p.u("n"), p.f("k"));
        let a = atr(d, n);
        let mut u = m2(&hh(&d.h, n), &a, |x, y, _| x - k * y);
        let mut w = m2(&ll(&d.l, n), &a, |x, y, _| x + k * y);
        let mut s = nul(d.n);
        // each stop only moves towards price while price stays on its side; q is the side in force
        let (mut q, mut lu, mut lw) = (1.0, f64::NEG_INFINITY, f64::INFINITY);
        for i in beg(&u)..d.n {
            let pc = if i > 0 { d.c[i - 1] } else { f64::NAN };
            let a1 = if pc > lu { max(u[i], lu) } else { u[i] };
            let b1 = if pc < lw { min(w[i], lw) } else { w[i] };
            q = if d.c[i] > lw { 1.0 } else if d.c[i] < lu { -1.0 } else { q };
            lu = a1;
            lw = b1;
            s[i] = q;
            u[i] = a1;
            w[i] = b1;
        }
        vec![lnc(pick(&u, &s, 1.0), "u", 2.0), lnc(pick(&w, &s, -1.0), "d", 2.0)]
    }, "A stop that hangs from the highest high.", Opts::new().turns()
        .vt(|_, e, i| if ok(e[0].at(i)) { 1.0 } else if ok(e[1].at(i)) { -1.0 } else { 0.0 })
        .val(|_, e, i| if ok(e[0].at(i)) { e[0].at(i) } else { e[1].at(i) }));
    r.add("trend", "cks", "Chande Kroll stop", "chande_kroll", vec![pn(10.0), pf("k", "Width", 1.0, 0.5, 5.0, 0.5), pf("q", "Smooth", 9.0, 2.0, 40.0, 1.0)], |d, p| {
        let (n, k, q) = (p.u("n"), p.f("k"), p.u("q"));
        let a = atr(d, n);
        let u = hh(&m2(&hh(&d.h, n), &a, |x, y, _| x - k * y), q);
        let w = ll(&m2(&ll(&d.l, n), &a, |x, y, _| x + k * y), q);
        vec![lnc(u, "d", 1.7), lnc(w, "u", 1.7)]
    }, "Two stops. Price above both is a clean up trend.", Opts::new().edge(|_, e, i| (e[0].at(i), e[1].at(i))).vt(|d, e, i| {
        let (a, b) = (e[0].at(i), e[1].at(i));
        if d.c[i] > max(a, b) { 1.0 } else if d.c[i] < min(a, b) { -1.0 } else { 0.0 }
    }));
    r.add("trend", "chop", "Choppiness", "choppiness", vec![pn(14.0)], |d, p| {
        let n = p.u("n");
        let (s, a, b) = (sum(&tr(d), n), hh(&d.h, n), ll(&d.l, n));
        let ln_n = p.f("n").log10();
        vec![ln(mk(d.n, |i| 100.0 * (s[i] / (a[i] - b[i])).log10() / ln_n))]
    }, "Over 61.8 goes nowhere, under 38.2 is trending.", Opts::new().own().lv(&[38.2, 61.8]).no_vote());
    r.add("trend", "vhf", "Horizontal filter", "vhf", vec![pn(28.0)], |d, p| {
        let n = p.u("n");
        let (a, b) = (hh(&d.c, n), ll(&d.c, n));
        let s = sum(&m1(&chg(&d.c, 1), |x, _| abs(x)), n);
        vec![ln(mk(d.n, |i| (a[i] - b[i]) / s[i]))]
    }, "High when price travels straight, low when it wanders.", Opts::new().own().lv(&[0.35]).no_vote());
    r.add("trend", "stc", "Schaff cycle", "stc", vec![pf("f", "Fast", 23.0, 5.0, 60.0, 1.0), pf("s", "Slow", 50.0, 20.0, 200.0, 1.0), pf("n", "Cycle", 10.0, 3.0, 40.0, 1.0)], |d, p| {
        let n = p.u("n");
        let m = sub(&ema(&d.c, p.u("f")), &ema(&d.c, p.u("s")));
        // where the series sits in its own range, 0 to 100; a flat range keeps the value before
        let k = |a: &[f64]| -> S {
            let (h, l) = (hh(a, n), ll(a, n));
            let mut q = 0.0;
            mk(d.n, |i| {
                if h[i].is_nan() { return f64::NAN; }
                if h[i] - l[i] > 1e-12 { q = 100.0 * (a[i] - l[i]) / (h[i] - l[i]); }
                q
            })
        };
        let f = |a: &[f64]| ema_k(a, 0.5);
        vec![ln(f(&k(&f(&k(&m)))))]
    }, "A faster MACD that swings between 0 and 100.", Opts::new().own().rg(0.0, 100.0).lv(&[25.0, 75.0]).mid(50.0));
    r.add("trend", "rwi", "Random walk", "rwi", vec![pf("n", "Bars", 14.0, 3.0, 40.0, 1.0)], |d, p| {
        let n = p.u("n");
        let t = tr(d);
        let (mut a, mut b) = (nul(d.n), nul(d.n));
        for i in n..d.n {
            let (mut q, mut u, mut w) = (0.0, 0.0, 0.0);
            for k in 1..n {
                // z: how far a random walk with this average range would get in k bars
                q += t[i + 1 - k];
                let z = q / k as f64 * sq(k as f64);
                u = max(u, (d.h[i] - d.l[i - k]) / z);
                w = max(w, (d.h[i - k] - d.l[i]) / z);
            }
            a[i] = u;
            b[i] = w;
        }
        vec![ln(a).c("u"), ln(b).c("d")]
    }, "Over 1 means the move beats pure chance.", Opts::new().own().lv(&[1.0]).vt(|_, e, i| sign(e[0].at(i) - e[1].at(i))));
    r.add("trend", "ha", "Heikin Ashi", "heikin_ashi", vec![], |d, _| {
        let c = mk(d.n, |i| (d.o[i] + d.h[i] + d.l[i] + d.c[i]) / 4.0);
        let mut o = nul(d.n);
        if d.n > 0 { o[0] = (d.o[0] + d.c[0]) / 2.0; }
        for i in 1..d.n { o[i] = (o[i - 1] + c[i - 1]) / 2.0; }
        let h = mk(d.n, |i| max3(d.h[i], o[i], c[i]));
        let l = mk(d.n, |i| min3(d.l[i], o[i], c[i]));
        let up: Vec<bool> = (0..d.n).map(|i| c[i] >= o[i]).collect();
        vec![cds(o, h, l, c, |i| if up[i] { 'u' } else { 'd' })]
    }, "Averaged candles. Long runs of one colour are the trend.", Opts::new()
        .vt(|_, e, i| sign(e[0].at(i) - at(&e[0].o, i)))
        .val(|_, e, i| e[0].at(i)));
    r.add("trend", "imp", "Elder impulse", "impulse", vec![pn(13.0)], |d, p| {
        let e = chg(&ema(&d.c, p.u("n")), 1);
        let m = sub(&ema(&d.c, 12), &ema(&d.c, 26));
        let h = chg(&sub(&m, &ema(&m, 9)), 1);
        vec![cds(d.o.clone(), d.h.clone(), d.l.clone(), d.c.clone(), |i| if e[i] > 0.0 && h[i] > 0.0 { 'u' } else if e[i] < 0.0 && h[i] < 0.0 { 'd' } else { 'l' })]
    }, "Blue when trend and momentum both rise, orange when both fall.", Opts::new()
        .vt(|_, e, i| match e[0].col_at(i) { 'u' => 1.0, 'd' => -1.0, _ => 0.0 })
        .val(|d, _, i| d.c.get(i).copied().unwrap_or(f64::NAN)));
}
