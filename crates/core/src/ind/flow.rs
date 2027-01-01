//! Volume (20): what the traded size says about a move. Each has its own pane, except the VWAPs and the profile.

use super::vol::{band_opts, width};
use super::{pc, pf, pn, Opts, PSpec, Params, Registry};
use crate::data::Data;
use crate::plot::{ar, fl, hs, hz, ln, lnc, mks, Plot};
use crate::series::*;

/// The vote of a running total: above or below its own 20 bar exponential average.
fn vs_avg(_: &Data, e: &[Plot]) -> Vec<f64> {
    let y = e[0].y();
    let m = ema(y, 20);
    (0..y.len()).map(|i| sign(y[i] - m[i])).collect()
}

/// `vw` of the reference: (volume weighted price, how far price strays from it), starting again each time `f(i)`
/// changes. A bar where `f` gives `None` is left out.
fn vw(d: &Data, f: impl Fn(usize) -> Option<i64>) -> (S, S) {
    let t = typ(d);
    let (mut o, mut s) = (nul(d.n), nul(d.n));
    let (mut a, mut b, mut c) = (0.0, 0.0, 0.0);
    let mut k: Option<i64> = None;
    for i in 0..d.n {
        let Some(q) = f(i) else { continue };
        if k != Some(q) {
            (a, b, c) = (0.0, 0.0, 0.0);
            k = Some(q);
        }
        a += t[i] * d.v[i];
        b += d.v[i];
        c += t[i] * t[i] * d.v[i];
        o[i] = a / b;
        s[i] = sq(max(0.0, c / b - o[i] * o[i]));
    }
    (o, s)
}
/// `PER` of the reference: when a VWAP starts again.
fn per() -> PSpec { pc("g", "Starts each", "Day", &["Day", "Week"]) }
/// The day or week each bar belongs to.
fn period<'a>(d: &'a Data, p: &Params) -> impl Fn(usize) -> Option<i64> + 'a {
    let week = p.s("g") == "Week";
    move |i| Some(if week { wk_no(d.t[i]) } else { day_no(d.t[i]) })
}

/// `vi` of the reference: an index from 1000 that follows price only on bars whose volume moved the way `s` says.
fn vi(d: &Data, s: f64) -> S {
    let mut q = 1000.0;
    mk(d.n, |i| {
        if i > 0 && (d.v[i] - d.v[i - 1]) * s > 0.0 { q *= d.c[i] / d.c[i - 1]; }
        q
    })
}
/// The index and its average; it votes with the index against that average.
fn vi_plots(d: &Data, p: &Params, s: f64) -> Vec<Plot> {
    let a = vi(d, s);
    let m = ema(&a, p.u("n"));
    vec![ln(a), lnc(m, "d", 1.3)]
}
fn vi_vote(_: &Data, e: &[Plot], i: usize) -> f64 { sign(e[0].at(i) - e[1].at(i)) }

/// `clamp` of the design's engine: NaN stays NaN.
fn clamp(v: f64, a: f64, b: f64) -> f64 { max(a, min(b, v)) }

/// Volume at each price over the last `bars` bars, in `rows` rows, and its three levels.
fn profile(d: &Data, bars: usize, rows: usize) -> Vec<Plot> {
    let s = d.n.saturating_sub(bars);
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for i in s..d.n {
        lo = min(lo, d.l[i]);
        hi = max(hi, d.h[i]);
    }
    let z = (hi - lo) / rows as f64;
    let last = rows as i64 - 1;
    // (bought, sold) per row: a bar's volume is shared equally by the rows its range covers
    let mut q = vec![(0.0, 0.0); rows];
    for i in s..d.n {
        let a = clamp(((d.l[i] - lo) / z).floor(), 0.0, last as f64);
        let b = clamp(((d.h[i] - lo) / z).floor(), 0.0, last as f64);
        if rows == 0 || a.is_nan() || b.is_nan() || a > b { continue; }
        let part = d.v[i] / (b - a + 1.0);
        for row in &mut q[a as usize..=b as usize] {
            if d.c[i] >= d.o[i] { row.0 += part; } else { row.1 += part; }
        }
    }
    let t: S = q.iter().map(|x| x.0 + x.1).collect();
    let all = t.iter().fold(0.0, |x, y| x + y);
    // the busiest row; -1 when a volume is missing, which is what `indexOf(NaN)` gives the reference
    let top = t.iter().fold(f64::NEG_INFINITY, |x, y| max(x, *y));
    let poc = t.iter().position(|x| *x == top).map_or(-1, |x| x as i64);
    // the value area grows from the busiest row, taking the bigger neighbour, until it holds 70 % of the volume
    let (mut a, mut b) = (poc, poc);
    if poc >= 0 {
        let mut g = t[poc as usize];
        while g < all * 0.7 && (a > 0 || b < last) {
            if b == last || (a > 0 && t[(a - 1) as usize] >= t[(b + 1) as usize]) {
                a -= 1;
                g += t[a as usize];
            } else {
                b += 1;
                g += t[b as usize];
            }
        }
    }
    let level = |k: f64, c: &str, label: &str| (lo + k * z, c.to_string(), label.to_string(), s);
    vec![
        Plot { k: 'p', q, prof: Some((lo, z, a.max(0) as usize, b.max(0) as usize)), ..Default::default() },
        hz(vec![level(poc as f64 + 0.5, "y", "Busiest"), level(b as f64 + 1.0, "l", ""), level(a as f64, "l", "")]),
    ]
}

pub fn register(r: &mut Registry) {
    r.add("flow", "volu", "Volume", "volume", vec![pf("n", "Average", 20.0, 2.0, 200.0, 1.0)], |d, p| {
        vec![hs(d.v.clone()).cf(d.n, |i| if d.c[i] >= d.o[i] { 'u' } else { 'd' }), lnc(sma(&d.v, p.u("n")), "y", 1.5)]
    }, "Blue bars closed up, orange bars closed down.", Opts::new().own().no_vote());
    r.add("flow", "obv", "On balance volume", "obv", vec![], |d, _| {
        vec![ln(cum(&mk(d.n, |i| if i > 0 { sign(d.c[i] - d.c[i - 1]) * d.v[i] } else { 0.0 })))]
    }, "Adds volume on up bars, takes it off on down bars.", Opts::new().own().vt_all(vs_avg));
    r.add("flow", "ad", "Accumulation", "acc_dist", vec![], |d, _| vec![ln(adl(d))], "Counts where in its range each bar closed.", Opts::new().own().vt_all(vs_avg));
    r.add("flow", "cho", "Chaikin oscillator", "chaikin_osc", vec![pf("f", "Fast", 3.0, 2.0, 30.0, 1.0), pf("s", "Slow", 10.0, 5.0, 60.0, 1.0)], |d, p| {
        let a = adl(d);
        vec![ar(sub(&ema(&a, p.u("f")), &ema(&a, p.u("s")))).c("ud")]
    }, "Speed of accumulation.", Opts::new().own().lv(&[0.0]).mid(0.0));
    r.add("flow", "mfi", "Money flow", "mfi", vec![pn(14.0)], |d, p| {
        let t = typ(d);
        let a = sum(&mk(d.n, |i| if i == 0 { f64::NAN } else if t[i] > t[i - 1] { t[i] * d.v[i] } else { 0.0 }), p.u("n"));
        let b = sum(&mk(d.n, |i| if i == 0 { f64::NAN } else if t[i] < t[i - 1] { t[i] * d.v[i] } else { 0.0 }), p.u("n"));
        // 50 where there is nothing to compare yet, as in the reference
        vec![ln(m2(&a, &b, |x, y, _| if yes(x + y) { 100.0 * x / (x + y) } else { 50.0 }))]
    }, "RSI with volume. Over 80 is crowded.", Opts::new().own().rg(0.0, 100.0).lv(&[20.0, 80.0]).mid(50.0));
    r.add("flow", "force", "Force index", "force", vec![pn(13.0)], |d, p| {
        let m = sma(&d.c, p.u("n"));
        vec![hs(m2(&chg(&m, 1), &d.v, |x, v, _| x * v))]
    }, "Size of the move times the volume behind it.", Opts::new().own().mid(0.0));
    r.add("flow", "bwm", "Market facilitation", "bw_mfi", vec![], |d, _| {
        let m = mk(d.n, |i| (d.h[i] - d.l[i]) / d.v[i] * 1e6);
        // each bar against the one before: did the move per unit grow, did the volume grow (the first bar: neither)
        let col = |i: usize| {
            let (a, b) = (i > 0 && m[i] > m[i - 1], i > 0 && d.v[i] > d.v[i - 1]);
            if a && b { 'u' } else if !a && !b { 'l' } else if a { 'v' } else { 'd' }
        };
        vec![hs(m.clone()).cf(d.n, col)]
    }, "How far price moves for each million units traded.", Opts::new().own().no_vote());
    r.add("flow", "cmf", "Chaikin money flow", "cmf", vec![pn(20.0)], |d, p| {
        vec![ar(div(&sum(&m2(&clv(d), &d.v, |x, v, _| x * v), p.u("n")), &sum(&d.v, p.u("n")))).c("ud")]
    }, "Over zero, buyers close the bars.", Opts::new().own().lv(&[0.0]).mid(0.0));
    r.add("flow", "vwap", "VWAP", "vwap", vec![per()], |d, p| vec![lnc(vw(d, period(d, p)).0, "y", 2.0)],
        "The average price everyone paid since the start.", Opts::new());
    r.add("flow", "vwapb", "VWAP bands", "vwap_bands", vec![per(), width(2.0)], |d, p| {
        let (o, s) = vw(d, period(d, p));
        let f = |k: f64| m2(&o, &s, |x, y, _| x + k * y);
        let (u, l) = (f(p.f("k")), f(-p.f("k")));
        vec![fl(u.clone(), l.clone()).c("u").alpha(0.08), lnc(u, "u", 1.2), lnc(l, "u", 1.2), lnc(o, "y", 1.8)]
    }, "VWAP and how far price usually strays from it.", band_opts());
    r.add("flow", "avwap", "Anchored VWAP", "vwap_from", vec![pf("n", "Bars back", 140.0, 10.0, 600.0, 1.0)], |d, p| {
        // the bar it starts from; before the first bar (so no marker) when there are fewer bars than asked
        let a = d.n as i64 - 1 - p.u("n") as i64;
        let (o, s) = vw(d, |i| if i as i64 >= a { Some(1) } else { None });
        let m = if a >= 0 { vec![(a as usize, d.l[a as usize], 1)] } else { vec![] };
        vec![lnc(m2(&o, &s, |x, y, _| x + y), "l", 1.0), lnc(m2(&o, &s, |x, y, _| x - y), "l", 1.0), lnc(o, "y", 2.0), mks(m)]
    }, "VWAP over the last bars you set. The start moves with each bar.", Opts::new().vt(|d, e, i| sign(d.c[i] - e[2].at(i))).val(|_, e, i| e[2].at(i)));
    r.add("flow", "vp", "Volume profile", "volume_profile", vec![pf("n", "Bars", 160.0, 20.0, 800.0, 1.0), pf("r", "Rows", 40.0, 12.0, 80.0, 2.0)],
        |d, p| profile(d, p.u("n"), p.u("r")), "Volume at each price. Yellow is the busiest price.", Opts::new().no_vote().val(|_, e, _| e[1].zs[0].0));
    r.add("flow", "pvt", "Price volume trend", "pvt", vec![], |d, _| {
        vec![ln(cum(&mk(d.n, |i| if i > 0 { (d.c[i] / d.c[i - 1] - 1.0) * d.v[i] } else { 0.0 })))]
    }, "Volume counted by the size of each move.", Opts::new().own().vt_all(vs_avg));
    r.add("flow", "emv", "Ease of movement", "emv", vec![pn(14.0)], |d, p| {
        let m = med(d);
        vec![ar(sma(&mk(d.n, |i| if i > 0 { (m[i] - m[i - 1]) * (d.h[i] - d.l[i]) / (d.v[i] / 1e5) } else { f64::NAN }), p.u("n"))).c("ud")]
    }, "High when price rises on little volume, low when it falls on little.", Opts::new().own().lv(&[0.0]).mid(0.0));
    r.add("flow", "nvi", "Negative volume", "nvi", vec![pf("n", "Average", 100.0, 10.0, 255.0, 1.0)], |d, p| vi_plots(d, p, -1.0),
        "Only counts quiet bars, where patient money trades.", Opts::new().own().vt(vi_vote));
    r.add("flow", "pvi", "Positive volume", "pvi", vec![pf("n", "Average", 100.0, 10.0, 255.0, 1.0)], |d, p| vi_plots(d, p, 1.0),
        "Only counts busy bars, where the crowd trades.", Opts::new().own().vt(vi_vote));
    r.add("flow", "kvo", "Klinger", "klinger", vec![pf("f", "Fast", 34.0, 5.0, 100.0, 1.0), pf("s", "Slow", 55.0, 10.0, 200.0, 1.0), pf("q", "Signal", 13.0, 2.0, 50.0, 1.0)], |d, p| {
        let h = mk(d.n, |i| d.h[i] + d.l[i] + d.c[i]);
        // volume signed by the direction of the bar's typical price
        let s = mk(d.n, |i| if i > 0 { d.v[i] * if h[i] > h[i - 1] { 1.0 } else { -1.0 } } else { f64::NAN });
        let k = sub(&ema(&s, p.u("f")), &ema(&s, p.u("s")));
        let sig = ema(&k, p.u("q"));
        vec![ar(k).c("ud"), lnc(sig, "y", 1.3)]
    }, "Long money flow against short money flow.", Opts::new().own().lv(&[0.0]).mid(0.0));
    r.add("flow", "vosc", "Volume oscillator", "volume_osc", vec![pf("f", "Fast", 5.0, 2.0, 50.0, 1.0), pf("s", "Slow", 10.0, 5.0, 100.0, 1.0)], |d, p| {
        let s = ema(&d.v, p.u("s"));
        vec![ar(m2(&ema(&d.v, p.u("f")), &s, |x, y, _| 100.0 * (x - y) / y)).c("ud")]
    }, "Is volume picking up or drying up?", Opts::new().own().lv(&[0.0]).no_vote().u("%"));
    r.add("flow", "delta", "Volume delta", "delta", vec![], |d, _| vec![hs(sub(&d.ext("buy"), &d.ext("sell")))],
        "Market buys minus market sells in each bar.", Opts::new().own().mid(0.0).src("Binance"));
    r.add("flow", "cvd", "Cumulative delta", "cvd", vec![], |d, _| {
        let y = sub(&d.ext("buy"), &d.ext("sell"));
        let s = beg(&y);
        // a bar whose takers are not known has no total either
        vec![ln(m1(&cum(&y), |x, i| if i < s || y[i].is_nan() { f64::NAN } else { x }))]
    }, "Delta added up. Price up while it falls is weak.", Opts::new().own().vt_all(vs_avg).src("Binance"));
}
