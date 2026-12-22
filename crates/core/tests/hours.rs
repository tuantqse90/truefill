//! A value an indicator calls "Hours" is hours on every timeframe. The same market is built on 1h, on 4h and on
//! 15m bars the way the store builds them (funding and taker volume added up per bar, open interest and premium
//! the last point of the bar), and every such indicator must read the same on a bar that closes at the same moment.

use truefill_core::ind::Params;
use truefill_core::{registry, Data};

const H: i64 = 3_600_000;

/// A made-up market on 1h bars with every series the "Hours" indicators read.
fn hourly(n: usize) -> Data {
    let mut seed = 11u64;
    let mut rnd = move || { seed = (seed * 1103515245 + 12345) % 2147483648; seed as f64 / 2147483648.0 };
    let (mut t, mut o, mut h, mut l, mut c, mut v) = (vec![], vec![], vec![], vec![], vec![], vec![]);
    let (mut f, mut f2, mut oi, mut buy, mut sell, mut pr) = (vec![], vec![], vec![], vec![], vec![], vec![]);
    let mut px = 100.0;
    for i in 0..n {
        let open = px;
        px *= 1.0 + (rnd() - 0.5) * 0.02;
        t.push(1_700_006_400_000 + i as i64 * H);   // a day's first hour is a multiple of 24 h
        o.push(open); c.push(px); h.push(open.max(px) * 1.002); l.push(open.min(px) * 0.998); v.push(900.0 + 400.0 * rnd());
        f.push((rnd() - 0.4) * 0.004); f2.push((rnd() - 0.4) * 0.004); oi.push(50_000.0 + 2_000.0 * rnd() + i as f64 * 3.0);
        buy.push(400.0 + 300.0 * rnd()); sell.push(400.0 + 300.0 * rnd()); pr.push((rnd() - 0.5) * 0.1);
    }
    Data::new(t, o, h, l, c, v).with("f", f).with("f2", f2).with("oi", oi).with("buy", buy).with("sell", sell).with("pr", pr)
}

/// The same market on bars of `k` hours, as the store builds a longer timeframe.
fn longer(d: &Data, k: usize) -> Data {
    let n = d.n / k;
    let pick = |s: &Vec<f64>, f: &dyn Fn(&[f64]) -> f64| -> Vec<f64> { (0..n).map(|j| f(&s[j * k..(j + 1) * k])).collect() };
    let (first, last) = (|a: &[f64]| a[0], |a: &[f64]| a[a.len() - 1]);
    let (hi, lo) = (|a: &[f64]| a.iter().cloned().fold(f64::MIN, f64::max), |a: &[f64]| a.iter().cloned().fold(f64::MAX, f64::min));
    let add = |a: &[f64]| a.iter().sum::<f64>();
    let x = |key: &str| d.x[key].clone();
    Data::new((0..n).map(|j| d.t[j * k]).collect(), pick(&d.o, &first), pick(&d.h, &hi), pick(&d.l, &lo), pick(&d.c, &last), pick(&d.v, &add))
        .with("f", pick(&x("f"), &add)).with("f2", pick(&x("f2"), &add)).with("oi", pick(&x("oi"), &last))
        .with("buy", pick(&x("buy"), &add)).with("sell", pick(&x("sell"), &add)).with("pr", pick(&x("pr"), &last))
}

/// The same market on 15m bars: an hour's funding is charged in its last quarter, its volume is spread evenly, and
/// open interest and premium are known once an hour (the last quarter holds the point, as on the 1h bar).
fn quarters(d: &Data) -> Data {
    let n = d.n * 4;
    let hour = |j: usize| j / 4;
    let at_end = |s: &Vec<f64>, none: f64| -> Vec<f64> { (0..n).map(|j| if j % 4 == 3 { s[hour(j)] } else { none }).collect() };
    let even = |s: &Vec<f64>| -> Vec<f64> { (0..n).map(|j| s[hour(j)] / 4.0).collect() };
    let x = |key: &str| d.x[key].clone();
    // price: a straight line inside the hour, so the hour's close is the last quarter's close
    let c: Vec<f64> = (0..n).map(|j| d.o[hour(j)] + (d.c[hour(j)] - d.o[hour(j)]) * ((j % 4) as f64 + 1.0) / 4.0).collect();
    let o: Vec<f64> = (0..n).map(|j| if j % 4 == 0 { d.o[hour(j)] } else { c[j - 1] }).collect();
    // the hour's wick is in its first quarter
    let hi: Vec<f64> = (0..n).map(|j| if j % 4 == 0 { d.h[hour(j)] } else { o[j].max(c[j]) }).collect();
    let lo: Vec<f64> = (0..n).map(|j| if j % 4 == 0 { d.l[hour(j)] } else { o[j].min(c[j]) }).collect();
    Data::new((0..n).map(|j| d.t[hour(j)] + (j % 4) as i64 * H / 4).collect(), o, hi, lo, c, even(&d.v))
        .with("f", at_end(&x("f"), 0.0)).with("f2", at_end(&x("f2"), 0.0)).with("oi", at_end(&x("oi"), f64::NAN))
        .with("buy", even(&x("buy"))).with("sell", even(&x("sell"))).with("pr", at_end(&x("pr"), f64::NAN))
}

fn figure(d: &Data, id: &str, hours: f64, i: usize) -> f64 {
    let x = registry().get(id).expect("the indicator");
    let p = Params::default().set("n", hours);
    x.run(d, Some(&p)).val(d, i)
}

fn near(a: f64, b: f64) -> bool { (a.is_nan() && b.is_nan()) || (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0) }

#[test]
fn hours_are_bars_on_the_hourly_timeframe() {
    let d = hourly(24 * 40);
    assert_eq!((d.bars_in(24), d.bars_in(1), d.bars_in(168)), (24, 1, 168));
    assert_eq!(d.bars_a_year(), 8760.0);
    // what the design's reference computes: a plain sum over the last 24 bars
    let f = &d.x["f"];
    for i in [100usize, 500, 959] {
        let want: f64 = f[i - 23..=i].iter().sum();
        assert!(near(figure(&d, "fcum", 24.0, i), want), "funding paid at bar {i}");
        assert!(near(figure(&d, "fyr", 24.0, i), want / 24.0 * 8760.0), "yearly funding at bar {i}");
    }
}

#[test]
fn hours_mean_hours_on_a_longer_timeframe() {
    let d = hourly(24 * 40);
    let d4 = longer(&d, 4);
    assert_eq!((d4.bars_in(24), d4.bars_in(1), d4.bars_in(6), d4.bars_in(168)), (6, 1, 2, 42));
    assert_eq!(d4.bars_a_year(), 2190.0);
    let mut read = 0;
    // funding and taker volume add up, so 24 hours are the same sum on both; open interest is read at the same two moments
    for (id, hours) in [("fcum", 24.0), ("fcum", 168.0), ("fyr", 24.0), ("fgap", 8.0), ("oic", 24.0), ("taker", 12.0)] {
        for j in (60..d4.n).step_by(7) {
            let i = j * 4 + 3;   // the 1h bar that closes with the 4h bar
            let (a, b) = (figure(&d, id, hours, i), figure(&d4, id, hours, j));
            assert!(near(a, b), "{id} over {hours} hours: {a} on 1h, {b} on 4h (bar {j})");
            if !a.is_nan() { read += 1; }
        }
    }
    assert!(read > 150, "{read} figures compared");
}

#[test]
fn hours_mean_hours_on_a_shorter_timeframe() {
    let d = hourly(24 * 40);
    let q = quarters(&d);
    assert_eq!((q.bars_in(24), q.bars_in(1), q.bars_in(4)), (96, 4, 16));
    assert_eq!(q.bars_a_year(), 35040.0);
    let mut read = 0;
    for (id, hours) in [("fcum", 24.0), ("fyr", 24.0), ("fgap", 8.0), ("oic", 24.0), ("taker", 6.0)] {
        for i in (200..d.n).step_by(11) {
            let j = i * 4 + 3;   // the quarter that closes with the hour
            let (a, b) = (figure(&d, id, hours, i), figure(&q, id, hours, j));
            assert!(near(a, b), "{id} over {hours} hours: {a} on 1h, {b} on 15m (hour {i})");
            if !a.is_nan() { read += 1; }
        }
    }
    assert!(read > 300, "{read} figures compared");
    // the opening range of 4 hours is the same box on both: its high and low, read once the range is over
    let (x, p) = (registry().get("orng").unwrap(), Params::default().set("n", 4.0));
    let (a, b) = (x.run(&d, Some(&p)), x.run(&q, Some(&p)));
    let (la, lb) = (a.lines(), b.lines());
    let mut boxes = 0;
    for i in (30..d.n).step_by(5) {
        let j = i * 4 + 3;
        for k in 0..2 {
            let (u, w) = (la[k][i], lb[k][j]);
            assert!(near(u, w), "opening range edge at hour {i}: {u} on 1h, {w} on 15m");
            if !u.is_nan() { boxes += 1; }
        }
    }
    assert!(boxes > 200, "{boxes} edges compared");
}

/// #846: the four yearly volatilities counted 8,760 bars a year on every timeframe: 79 % on 1h read 362 % on 1d.
#[test]
fn a_yearly_volatility_is_yearly_on_every_timeframe() {
    let d = hourly(24 * 200);
    let year = |d: &Data, id: &str, bars: f64| figure(d, id, bars, d.n - 1);
    for id in ["hv", "park", "gk", "yz"] {
        let (h1, h4, d1) = (year(&d, id, 150.0), year(&longer(&d, 4), id, 150.0), year(&longer(&d, 24), id, 150.0));
        assert!(h1 > 10.0, "{id}: {h1}");
        for (tf, x) in [("4h", h4), ("1d", d1)] { assert!((x / h1 - 1.0).abs() < 0.3, "{id}: {h1:.1} % on 1h and {x:.1} % on {tf}"); }
    }
}

/// #846: the timeframe was read off the first two bars, so a market with a hole right after its first one was 6h, not 1h.
#[test]
fn a_hole_after_the_first_bar_does_not_change_the_timeframe() {
    let d = hourly(24 * 40);
    let keep: Vec<usize> = (0..d.n).filter(|i| *i == 0 || *i > 5).collect();
    let pick = |s: &Vec<f64>| -> Vec<f64> { keep.iter().map(|i| s[*i]).collect() };
    let mut h = Data::new(keep.iter().map(|i| d.t[*i]).collect(), pick(&d.o), pick(&d.h), pick(&d.l), pick(&d.c), pick(&d.v));
    for key in ["f", "f2", "oi", "buy", "sell", "pr"] { h = h.with(key, pick(&d.x[key])); }
    assert_eq!((h.step_ms(), h.bars_in(24)), (H, 24));
    for (id, hours) in [("fcum", 168.0), ("fyr", 24.0), ("oic", 24.0), ("taker", 12.0), ("prem", 4.0)] {
        assert!(near(figure(&d, id, hours, d.n - 1), figure(&h, id, hours, h.n - 1)), "{id}");
    }
}
