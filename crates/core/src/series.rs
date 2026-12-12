//! Series maths. Every function here mirrors one helper of the design's `ind.js`, name for name, so a formula can
//! be read next to its reference. A series is a `Vec<f64>`; a missing value is NaN, never zero.
//!
//! JavaScript rules that differ from Rust's defaults and are kept on purpose:
//! `max` / `min` return NaN when either side is NaN, `sign(0)` is 0, `round` goes half up.

use crate::data::Data;

pub type S = Vec<f64>;

#[inline]
pub fn max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else if a > b { a } else { b }
}
#[inline]
pub fn min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else if a < b { a } else { b }
}
#[inline]
pub fn max3(a: f64, b: f64, c: f64) -> f64 { max(max(a, b), c) }
#[inline]
pub fn min3(a: f64, b: f64, c: f64) -> f64 { min(min(a, b), c) }
#[inline]
pub fn sign(x: f64) -> f64 {
    if x.is_nan() { f64::NAN } else if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { 0.0 }
}
#[inline]
pub fn round(x: f64) -> f64 { (x + 0.5).floor() }
#[inline]
pub fn abs(x: f64) -> f64 { x.abs() }
#[inline]
pub fn sq(x: f64) -> f64 { x.sqrt() }
/// A JavaScript condition on a number: false for zero and for NaN.
#[inline]
pub fn yes(x: f64) -> bool { x != 0.0 && !x.is_nan() }
/// `x === x` in the reference: true when the value is a number.
#[inline]
pub fn ok(x: f64) -> bool { !x.is_nan() }

pub fn nul(n: usize) -> S { vec![f64::NAN; n] }
pub fn mk(n: usize, mut f: impl FnMut(usize) -> f64) -> S { (0..n).map(|i| f(i)).collect() }
/// Index of the first value that is a number (the length when there is none).
pub fn beg(a: &[f64]) -> usize { a.iter().position(|x| !x.is_nan()).unwrap_or(a.len()) }
pub fn m1(a: &[f64], mut f: impl FnMut(f64, usize) -> f64) -> S { (0..a.len()).map(|i| f(a[i], i)).collect() }
pub fn m2(a: &[f64], b: &[f64], mut f: impl FnMut(f64, f64, usize) -> f64) -> S {
    (0..a.len()).map(|i| f(a[i], if i < b.len() { b[i] } else { f64::NAN }, i)).collect()
}
pub fn sub(a: &[f64], b: &[f64]) -> S { m2(a, b, |x, y, _| x - y) }
pub fn add(a: &[f64], b: &[f64]) -> S { m2(a, b, |x, y, _| x + y) }

/// Rolling window: `f(first, last)` for every bar that has `n` values behind it.
pub fn win(a: &[f64], n: usize, mut f: impl FnMut(usize, usize) -> f64) -> S {
    let mut o = nul(a.len());
    let s = beg(a);
    if n == 0 { return o; }
    let mut i = s + n - 1;
    while i < a.len() {
        o[i] = f(i + 1 - n, i);
        i += 1;
    }
    o
}
pub fn sum(a: &[f64], n: usize) -> S {
    win(a, n, |s, e| { let mut q = 0.0; for k in s..=e { q += a[k]; } q })
}
pub fn sma(a: &[f64], n: usize) -> S { let nf = n as f64; m1(&sum(a, n), |x, _| x / nf) }
pub fn ema(a: &[f64], n: usize) -> S { ema_k(a, 2.0 / (n as f64 + 1.0)) }
/// Exponential average with an explicit factor (the reference's third argument).
pub fn ema_k(a: &[f64], k: f64) -> S {
    let mut o = nul(a.len());
    let s = beg(a);
    if s >= a.len() { return o; }
    let mut e = a[s];
    for i in s..a.len() {
        if ok(a[i]) { e += (a[i] - e) * k; }
        o[i] = e;
    }
    o
}
/// Wilder's smoothing: a plain average of the first `n`, then `1 / n` of each new value.
pub fn rma(a: &[f64], n: usize) -> S {
    let mut o = nul(a.len());
    let s = beg(a);
    let nf = n as f64;
    let mut e = 0.0;
    for i in s..a.len() {
        if i < s + n {
            e += a[i] / nf;
            if i == s + n - 1 { o[i] = e; }
        } else {
            e += (a[i] - e) / nf;
            o[i] = e;
        }
    }
    o
}
pub fn wma(a: &[f64], n: usize) -> S {
    let d = (n * (n + 1)) as f64 / 2.0;
    win(a, n, |s, e| { let mut q = 0.0; for k in s..=e { q += a[k] * (k - s + 1) as f64; } q / d })
}
/// The four averages a "method" parameter can name.
pub fn avg(kind: &str, a: &[f64], n: usize) -> S {
    match kind {
        "Exponential" => ema(a, n),
        "Smoothed" => rma(a, n),
        "Weighted" => wma(a, n),
        _ => sma(a, n),
    }
}
/// Standard deviation over `n` values; `u = 1` for the sample form.
pub fn dev(a: &[f64], n: usize, u: usize) -> S {
    let nf = n as f64;
    win(a, n, |s, e| {
        let mut m = 0.0;
        for k in s..=e { m += a[k]; }
        m /= nf;
        let mut q = 0.0;
        for k in s..=e { q += (a[k] - m) * (a[k] - m); }
        (q / (nf - u as f64)).sqrt()
    })
}
pub fn hh(a: &[f64], n: usize) -> S {
    win(a, n, |s, e| { let mut m = f64::NEG_INFINITY; for k in s..=e { m = max(m, a[k]); } m })
}
pub fn ll(a: &[f64], n: usize) -> S {
    win(a, n, |s, e| { let mut m = f64::INFINITY; for k in s..=e { m = min(m, a[k]); } m })
}
pub fn ago(a: &[f64], k: usize) -> S { mk(a.len(), |i| if i >= k { a[i - k] } else { f64::NAN }) }
pub fn chg(a: &[f64], k: usize) -> S { mk(a.len(), |i| if i >= k { a[i] - a[i - k] } else { f64::NAN }) }
pub fn roc(a: &[f64], n: usize) -> S { mk(a.len(), |i| if i >= n { (a[i] / a[i - n] - 1.0) * 100.0 } else { f64::NAN }) }
/// Shift forward by `k` bars. The result is `k` longer than the input: the part past the last bar is the future.
pub fn fwd(a: &[f64], k: usize) -> S {
    let mut o = nul(a.len() + k);
    for i in 0..a.len() { o[i + k] = a[i]; }
    o
}
/// Running total that skips missing values.
pub fn cum(a: &[f64]) -> S { let mut q = 0.0; m1(a, |x, _| { if ok(x) { q += x; } q }) }
pub fn div(a: &[f64], b: &[f64]) -> S { div_z(a, b, 0.0) }
pub fn div_z(a: &[f64], b: &[f64], z: f64) -> S { m2(a, b, |x, y, _| if y == 0.0 { z } else { x / y }) }
pub fn pick(a: &[f64], s: &[f64], w: f64) -> S { mk(a.len(), |i| if s[i] == w { a[i] } else { f64::NAN }) }

pub fn tr(d: &Data) -> S {
    mk(d.n, |i| if i > 0 { max3(d.h[i] - d.l[i], abs(d.h[i] - d.c[i - 1]), abs(d.l[i] - d.c[i - 1])) } else { d.h[i] - d.l[i] })
}
pub fn atr(d: &Data, n: usize) -> S { rma(&tr(d), n) }
pub fn med(d: &Data) -> S { mk(d.n, |i| (d.h[i] + d.l[i]) / 2.0) }
pub fn typ(d: &Data) -> S { mk(d.n, |i| (d.h[i] + d.l[i] + d.c[i]) / 3.0) }

/// Least squares line over the last `n` values: `.0` is the slope per bar, `.1` the line's value at the last bar.
pub fn lin(a: &[f64], n: usize) -> (S, S) {
    let len = a.len();
    let (mut b, mut v) = (nul(len), nul(len));
    let nf = n as f64;
    let sx = nf * (nf - 1.0) / 2.0;
    let xx = (nf - 1.0) * nf * (2.0 * nf - 1.0) / 6.0;
    let mut i = beg(a) + n.saturating_sub(1);
    while i < len {
        let (mut y, mut xy) = (0.0, 0.0);
        for k in 0..n {
            let q = a[i + 1 - n + k];
            y += q;
            xy += q * k as f64;
        }
        b[i] = (nf * xy - sx * y) / (nf * xx - sx * sx);
        v[i] = (y - b[i] * sx) / nf + b[i] * (nf - 1.0);
        i += 1;
    }
    (b, v)
}

pub fn rsi(a: &[f64], n: usize) -> S {
    let c = chg(a, 1);
    let u = rma(&m1(&c, |x, _| if x.is_nan() { x } else { max(x, 0.0) }), n);
    let w = rma(&m1(&c, |x, _| if x.is_nan() { x } else { max(-x, 0.0) }), n);
    m2(&u, &w, |x, y, _| if x + y == 0.0 { 50.0 } else { 100.0 * x / (x + y) })
}
pub fn stoch(d: &Data, n: usize) -> S {
    let (a, b) = (hh(&d.h, n), ll(&d.l, n));
    mk(d.n, |i| if a[i] == b[i] { 50.0 } else { 100.0 * (d.c[i] - b[i]) / (a[i] - b[i]) })
}
/// Directional movement: (plus, minus).
pub fn dm(d: &Data) -> (S, S) {
    let (mut p, mut m) = (nul(d.n), nul(d.n));
    for i in 1..d.n {
        let u = max(d.h[i] - d.h[i - 1], 0.0);
        let w = max(d.l[i - 1] - d.l[i], 0.0);
        p[i] = if u > w { u } else { 0.0 };
        m[i] = if w > u { w } else { 0.0 };
    }
    (p, m)
}
/// Where the close sits in the bar's range, from -1 to 1.
pub fn clv(d: &Data) -> S {
    mk(d.n, |i| if d.h[i] == d.l[i] { 0.0 } else { (2.0 * d.c[i] - d.h[i] - d.l[i]) / (d.h[i] - d.l[i]) })
}
pub fn adl(d: &Data) -> S { cum(&m2(&clv(d), &d.v, |x, v, _| x * v)) }

/// Parabolic SAR: (the dots, the direction 1 / -1).
pub fn sar_of(d: &Data, st: f64, mx: f64) -> (S, S) {
    let (mut o, mut dir) = (nul(d.n), nul(d.n));
    if d.n < 2 { return (o, dir); }
    let mut up = d.c[1] >= d.c[0];
    let mut af = st;
    let mut ep = if up { d.h[1] } else { d.l[1] };
    let mut s = if up { d.l[0] } else { d.h[0] };
    o[1] = s;
    dir[1] = if up { 1.0 } else { -1.0 };
    for i in 2..d.n {
        s += af * (ep - s);
        if up {
            s = min3(s, d.l[i - 1], d.l[i - 2]);
            if d.l[i] < s {
                up = false;
                s = max3(ep, d.h[i - 1], d.h[i]);
                ep = d.l[i];
                af = st;
            } else if d.h[i] > ep {
                ep = d.h[i];
                af = min(mx, af + st);
            }
        } else {
            s = max3(s, d.h[i - 1], d.h[i - 2]);
            if d.h[i] > s {
                up = true;
                s = min3(ep, d.l[i - 1], d.l[i]);
                ep = d.h[i];
                af = st;
            } else if d.l[i] < ep {
                ep = d.l[i];
                af = min(mx, af + st);
            }
        }
        o[i] = s;
        dir[i] = if up { 1.0 } else { -1.0 };
    }
    (o, dir)
}

/// Supertrend: (the active line, the direction 1 / -1).
pub fn super_t(d: &Data, n: usize, k: f64) -> (S, S) {
    let (a, m) = (atr(d, n), med(d));
    let (mut o, mut dir) = (nul(d.n), nul(d.n));
    let (mut fu, mut fl) = (f64::NAN, f64::NAN);
    let mut w = 1.0;
    for i in beg(&a)..d.n {
        let (u, l) = (m[i] + k * a[i], m[i] - k * a[i]);
        let pc = if i > 0 { d.c[i - 1] } else { f64::NAN };
        let u1 = if ok(fu) { fu } else { u };
        let l1 = if ok(fl) { fl } else { l };
        fu = if pc < u1 { min(u, u1) } else { u };
        fl = if pc > l1 { max(l, l1) } else { l };
        if w < 0.0 && d.c[i] > u1 { w = 1.0; } else if w > 0.0 && d.c[i] < l1 { w = -1.0; }
        dir[i] = w;
        o[i] = if w > 0.0 { fl } else { fu };
    }
    (o, dir)
}

pub const DAY: i64 = 86_400_000;
pub fn day_no(t: i64) -> i64 { t.div_euclid(DAY) }
pub fn wk_no(t: i64) -> i64 { ((t as f64 / DAY as f64 + 3.0) / 7.0).floor() as i64 }

/// One day or week of bars: first index, last index, high, low, open, close.
#[derive(Clone, Copy, Debug)]
pub struct Block { pub a: usize, pub z: usize, pub h: f64, pub l: f64, pub o: f64, pub c: f64 }

pub fn blocks(d: &Data, per: &str) -> Vec<Block> {
    let f = |t: i64| if per == "Week" { wk_no(t) } else { day_no(t) };
    let mut o: Vec<Block> = Vec::new();
    let mut k: Option<i64> = None;
    for i in 0..d.n {
        let q = f(d.t[i]);
        if k != Some(q) {
            o.push(Block { a: i, z: i, h: d.h[i], l: d.l[i], o: d.o[i], c: d.c[i] });
            k = Some(q);
        }
        let b = o.last_mut().unwrap();
        b.z = i;
        b.h = max(b.h, d.h[i]);
        b.l = min(b.l, d.l[i]);
        b.c = d.c[i];
    }
    o
}
/// Levels made from the block before, held flat over the current block. `f(high, low, close, this open, last open)`.
pub fn prev(d: &Data, per: &str, f: impl Fn(f64, f64, f64, f64, f64) -> Vec<f64>) -> Vec<S> {
    let bl = blocks(d, per);
    let mut o: Vec<S> = Vec::new();
    for b in 1..bl.len() {
        let p = bl[b - 1];
        let v = f(p.h, p.l, p.c, bl[b].o, p.o);
        for (j, x) in v.iter().enumerate() {
            while o.len() <= j { o.push(nul(d.n)); }
            for i in bl[b].a..=bl[b].z { o[j][i] = *x; }
        }
    }
    o
}
/// Zigzag turning points: (bar, price, 1 for a high / -1 for a low). The last one moves until price turns.
pub fn zig(d: &Data, p: f64) -> Vec<(usize, f64, i8)> {
    let mut z = Vec::new();
    let (mut up, mut e) = (1i8, 0usize);
    for i in 1..d.n {
        if up > 0 {
            if d.h[i] > d.h[e] { e = i; } else if d.l[i] < d.h[e] * (1.0 - p / 100.0) { z.push((e, d.h[e], 1)); up = -1; e = i; }
        } else if d.l[i] < d.l[e] { e = i; } else if d.h[i] > d.l[e] * (1.0 + p / 100.0) { z.push((e, d.l[e], -1)); up = 1; e = i; }
    }
    if d.n > 0 { z.push((e, if up > 0 { d.h[e] } else { d.l[e] }, up)); }
    z
}
