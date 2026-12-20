//! Price levels (15): pivots, swings, ranges and zones drawn on the price. The category string is `lev`.

use super::{num, pc, pf, Opts, PSpec, Params, Registry};
use crate::data::Data;
use crate::plot::{bxs, fl, hz, lnc, mks, sgs, Plot};
use crate::series::*;

/// `Z(...)` of the reference: an entry of this group.
#[allow(clippy::too_many_arguments)]
fn z(r: &mut Registry, id: &'static str, name: &'static str, py: &'static str, prm: Vec<PSpec>,
    f: impl Fn(&Data, &Params) -> Vec<Plot> + Send + Sync + 'static, w: &'static str, o: Opts) {
    r.add("lev", id, name, py, prm, f, w, o);
}

/// `a[i]` of the reference: NaN outside the series.
fn at(a: &[f64], i: usize) -> f64 { a.get(i).copied().unwrap_or(f64::NAN) }
/// The close of the last bar.
fn last_close(d: &Data) -> f64 { d.c.last().copied().unwrap_or(f64::NAN) }
/// The value closest to `c`, the first one on a tie: `sort((a, b) => abs(a - c) - abs(b - c))[0]` of the reference.
fn nearest(v: impl Iterator<Item = f64>, c: f64) -> f64 {
    let mut best: Option<f64> = None;
    for x in v {
        if best.map(|b| abs(x - c) < abs(b - c)).unwrap_or(true) { best = Some(x); }
    }
    best.unwrap_or(f64::NAN)
}

/// `PR`: pivots are made from the day or the week before.
fn pr() -> PSpec { pc("g", "From each", "Day", &["Day", "Week"]) }
/// `piv(f)`: the levels `f(high, low, close, this open, last open)` gives, the first one in the accent colour.
fn piv(f: fn(f64, f64, f64, f64, f64) -> Vec<f64>) -> impl Fn(&Data, &Params) -> Vec<Plot> + Send + Sync + 'static {
    move |d, p| {
        prev(d, p.s("g"), f).into_iter().enumerate()
            .map(|(j, y)| lnc(y, if j == 0 { "y" } else if j % 2 == 1 { "d" } else { "u" }, if j == 0 { 1.8 } else { 1.2 }).step())
            .collect()
    }
}
/// `pivV`: the close against the pivot (nothing when there is no block before the first one).
fn piv_v(d: &Data, e: &[Plot], i: usize) -> f64 { sign(d.c[i] - e.first().map(|x| x.at(i)).unwrap_or(f64::NAN)) }

/// `rngE(per)`: high, low and close of the block before.
fn rng_e(per: &'static str) -> impl Fn(&Data, &Params) -> Vec<Plot> + Send + Sync + 'static {
    move |d, _| {
        let mut v = prev(d, per, |a, b, e, _, _| vec![a, b, e]).into_iter();
        let mut next = || v.next().unwrap_or_else(|| nul(d.n));
        let (h, l, c) = (next(), next(), next());
        vec![fl(h.clone(), l.clone()).c("l").alpha(0.1).step(), lnc(h, "d", 1.7).step(), lnc(l, "u", 1.7).step(), lnc(c, "l", 1.0).step().dashed()]
    }
}
/// `rgV`: up above the old high, down under the old low.
fn rg_v(d: &Data, e: &[Plot], i: usize) -> f64 {
    if d.c[i] > e[1].at(i) { 1.0 } else if d.c[i] < e[2].at(i) { -1.0 } else { 0.0 }
}

type FBox = (f64, f64, f64, f64, String, String);

/// `orng`: the box of the first `n` bars of each day, then its high and low held to the end of the day.
fn orng_f(d: &Data, n: usize) -> (Vec<FBox>, S, S) {
    let (mut b, mut vh, mut vl) = (Vec::new(), nul(d.n), nul(d.n));
    for q in blocks(d, "Day") {
        let (mut h, mut l) = (f64::NEG_INFINITY, f64::INFINITY);
        // the first bar after the opening range (`e + 1` of the reference)
        let after = (q.a + n).min(q.z + 1);
        for i in q.a..after {
            h = max(h, d.h[i]);
            l = min(l, d.l[i]);
        }
        b.push((q.a as f64 - 0.5, after as f64 - 0.5, l, h, "y".to_string(), String::new()));
        for i in after..=q.z {
            vh[i] = h;
            vl[i] = l;
        }
    }
    (b, vh, vl)
}

/// `sess`: one box per run of bars inside Asia (0 to 8 UTC), Europe (8 to 14) or the US (14 to 21).
/// Nothing on bars longer than two hours.
fn sess_f(d: &Data) -> Vec<FBox> {
    const S3: [(i64, i64, &str, &str); 3] = [(0, 8, "t", "Asia"), (8, 14, "v", "Europe"), (14, 21, "y", "US")];
    let mut b: Vec<FBox> = Vec::new();
    if d.n > 1 && d.t[1] - d.t[0] > 7_200_000 { return b; }
    // the last bar of the box being built, None between sessions
    let mut cur: Option<usize> = None;
    for i in 0..d.n {
        let h = d.t[i].div_euclid(3_600_000) % 24;
        let Some(s) = S3.iter().find(|x| h >= x.0 && h < x.1) else { cur = None; continue; };
        let new = match (cur, b.last()) { (Some(z), Some(c)) => c.5 != s.3 || i - z > 1, _ => true };
        if new { b.push((i as f64 - 0.5, i as f64, d.l[i], d.h[i], s.2.to_string(), s.3.to_string())); }
        if let Some(c) = b.last_mut() {
            c.1 = i as f64;
            c.2 = min(c.2, d.l[i]);
            c.3 = max(c.3, d.h[i]);
        }
        cur = Some(i);
    }
    for x in b.iter_mut() { x.1 += 0.5; }
    b
}

pub fn register(r: &mut Registry) {
    z(r, "piv", "Classic pivots", "pivots", vec![pr()], piv(|h, l, c, _, _| {
        let p = (h + l + c) / 3.0;
        vec![p, 2.0 * p - l, 2.0 * p - h, p + h - l, p - h + l, h + 2.0 * (p - l), l - 2.0 * (h - p)]
    }), "Yesterday turned into levels for today.", Opts::new().vt(piv_v));
    z(r, "pfib", "Fibonacci pivots", "pivots_fib", vec![pr()], piv(|h, l, c, _, _| {
        let (p, r) = ((h + l + c) / 3.0, h - l);
        vec![p, p + 0.382 * r, p - 0.382 * r, p + 0.618 * r, p - 0.618 * r, p + r, p - r]
    }), "Pivots spaced by 38.2, 61.8 and 100 percent.", Opts::new().vt(piv_v));
    z(r, "pcam", "Camarilla pivots", "pivots_camarilla", vec![pr()], piv(|h, l, c, _, _| {
        let r = (h - l) * 1.1;
        vec![(h + l + c) / 3.0, c + r / 12.0, c - r / 12.0, c + r / 6.0, c - r / 6.0, c + r / 4.0, c - r / 4.0, c + r / 2.0, c - r / 2.0]
    }), "Tight levels for trading inside the day.", Opts::new().vt(piv_v));
    z(r, "pwood", "Woodie pivots", "pivots_woodie", vec![pr()], piv(|h, l, _, o, _| {
        let p = (h + l + 2.0 * o) / 4.0;
        vec![p, 2.0 * p - l, 2.0 * p - h, p + h - l, p - h + l]
    }), "Pivots that lean on today's open.", Opts::new().vt(piv_v));
    z(r, "frac", "Fractals", "fractals", vec![pf("n", "Each side", 2.0, 1.0, 10.0, 1.0)], |d, p| {
        let k = p.u("n");
        let mut m = Vec::new();
        for i in k..d.n.saturating_sub(k) {
            let (mut a, mut b) = (true, true);
            for j in 1..=k {
                if !(d.h[i] > d.h[i - j] && d.h[i] >= d.h[i + j]) { a = false; }
                if !(d.l[i] < d.l[i - j] && d.l[i] <= d.l[i + j]) { b = false; }
            }
            if a { m.push((i, d.h[i], -1)); }
            if b { m.push((i, d.l[i], 1)); }
        }
        vec![mks(m)]
    }, "Marks every high and low with lower neighbours.", Opts::new().no_vote().val(|_, e, _| e[0].m.last().map(|x| x.1).unwrap_or(f64::NAN)));
    z(r, "zz", "ZigZag", "zigzag", vec![pf("n", "Turn, %", 4.0, 0.5, 15.0, 0.5)], |d, p| {
        let t = zig(d, p.f("n"));
        vec![sgs(t.windows(2).map(|w| (w[0].0 as f64, w[0].1, w[1].0 as f64, w[1].1, "y".to_string(), 2.0)).collect())]
    }, "Joins the big turns and hides the rest.", Opts::new().no_vote().val(|_, e, _| e[0].sg.last().map(|x| x.3).unwrap_or(f64::NAN)));
    z(r, "fib", "Fibonacci", "fibonacci", vec![pf("n", "Bars", 160.0, 20.0, 600.0, 1.0)], |d, p| {
        // a: the highest bar of the window, b: the lowest
        let s = d.n.saturating_sub(p.u("n"));
        let (mut a, mut b) = (s, s);
        for i in s..d.n {
            if d.h[i] > d.h[a] { a = i; }
            if d.l[i] < d.l[b] { b = i; }
        }
        let (ha, lb) = (at(&d.h, a), at(&d.l, b));
        // the swing runs from the older extreme to the newer one; 0% is where it ends
        let up = b < a;
        let (x, y) = if up { (ha, lb) } else { (lb, ha) };
        let first = a.min(b);
        let swing = (first as f64, if up { lb } else { ha }, a.max(b) as f64, if up { ha } else { lb }, "l".to_string(), 1.2);
        const F: [(f64, &str); 7] = [(0.0, "0%"), (0.236, "23.6%"), (0.382, "38.2%"), (0.5, "50%"), (0.618, "61.8%"), (0.786, "78.6%"), (1.0, "100%")];
        let lv = F.iter().map(|&(f, t)| (x + (y - x) * f, (if f == 0.618 { "y" } else if f == 0.0 || f == 1.0 { "i" } else { "u" }).to_string(), t.to_string(), first)).collect();
        vec![sgs(vec![swing]), hz(lv)]
    }, "Splits the last big swing. 61.8 is the one people watch.", Opts::new().no_vote().val(|_, e, _| e[1].zs.get(4).map(|x| x.0).unwrap_or(f64::NAN)));
    z(r, "sr", "Support and resistance", "support_resistance", vec![pf("n", "Bars", 400.0, 60.0, 1000.0, 10.0), pf("q", "Touches", 3.0, 2.0, 8.0, 1.0)], |d, p| {
        const W: usize = 4;
        let s = d.n.saturating_sub(p.u("n")).max(5);
        // turns closer than 0.6 of the last ATR are one level
        let z = atr(d, 14).last().copied().unwrap_or(f64::NAN) * 0.6;
        // every high / low that no bar within W on either side beats: (price, bar)
        let mut a: Vec<(f64, usize)> = Vec::new();
        for i in s..d.n.saturating_sub(W) {
            let (mut u, mut v) = (true, true);
            for j in 1..=W {
                if d.h[i] < max(d.h[i - j], d.h[i + j]) { u = false; }
                if d.l[i] > min(d.l[i - j], d.l[i + j]) { v = false; }
            }
            if u { a.push((d.h[i], i)); }
            if v { a.push((d.l[i], i)); }
        }
        a.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap_or(std::cmp::Ordering::Equal));
        let mut g: Vec<Vec<(f64, usize)>> = Vec::new();
        for x in a {
            match g.last_mut() {
                Some(q) if x.0 - q[0].0 <= z => q.push(x),
                _ => g.push(vec![x]),
            }
        }
        // the seven levels touched most often
        let mut g: Vec<Vec<(f64, usize)>> = g.into_iter().filter(|q| q.len() as f64 >= p.f("q")).collect();
        g.sort_by_key(|q| std::cmp::Reverse(q.len()));
        let c = last_close(d);
        vec![bxs(g.iter().take(7).map(|q| {
            let (l, h) = (q[0].0, q[q.len() - 1].0);
            let first = q.iter().map(|x| x.1).min().unwrap_or(0);
            (first as f64, (d.n + 4) as f64, l, h, (if (l + h) / 2.0 > c { "d" } else { "u" }).to_string(), format!("{} touches", q.len()))
        }).collect())]
    }, "Prices that stopped the market more than once.", Opts::new().no_vote().val(|d, e, _| nearest(e[0].bx.iter().map(|b| (b.2 + b.3) / 2.0), last_close(d))));
    z(r, "pday", "Yesterday", "prev_day", vec![], rng_e("Day"), "High, low and close of the day before.", Opts::new().vt(rg_v).edge(|_, e, i| (e[1].at(i), e[2].at(i))).val(|_, e, i| e[1].at(i)));
    z(r, "pweek", "Last week", "prev_week", vec![], rng_e("Week"), "High, low and close of the week before.", Opts::new().vt(rg_v).edge(|_, e, i| (e[1].at(i), e[2].at(i))).val(|_, e, i| e[1].at(i)));
    z(r, "orng", "Opening range", "opening_range", vec![pf("n", "Hours", 4.0, 1.0, 12.0, 1.0)], |d, p| {
        let (b, vh, vl) = orng_f(d, d.bars_in(p.u("n")));
        vec![bxs(b), lnc(vh, "u", 1.4).step(), lnc(vl, "d", 1.4).step()]
    }, "The first hours set a box. Trade the break.", Opts::new().edge(|_, e, i| (e[1].at(i), e[2].at(i)))
        .vt(|d, e, i| if d.c[i] > e[1].at(i) { 1.0 } else if d.c[i] < e[2].at(i) { -1.0 } else { 0.0 })
        .val(|_, e, i| e[1].at(i)));
    z(r, "sess", "Sessions", "sessions", vec![], |d, _| vec![bxs(sess_f(d))],
        "Asia, Europe and the US, each in its own box.", Opts::new().no_vote().val(|_, e, _| e[0].bx.last().map(|b| b.3).unwrap_or(f64::NAN)));
    z(r, "fvg", "Fair value gaps", "fair_value_gaps", vec![pf("n", "Smallest, %", 0.3, 0.05, 3.0, 0.05)], |d, p| {
        let mut b = Vec::new();
        for i in 2..d.n {
            // a gap up: this low is above the high two bars back (and the mirror for a gap down)
            let (u, w) = (d.l[i] > d.h[i - 2], d.h[i] < d.l[i - 2]);
            if !u && !w { continue; }
            let (lo, hi) = if u { (d.h[i - 2], d.l[i]) } else { (d.h[i], d.l[i - 2]) };
            if (hi - lo) / d.c[i] * 100.0 < p.f("n") { continue; }
            // it stays open until a later bar trades back into it
            let mut j = i + 1;
            while j < d.n && (if u { d.l[j] > lo } else { d.h[j] < hi }) { j += 1; }
            b.push(((i - 1) as f64, (if j < d.n { j } else { d.n + 4 }) as f64, lo, hi, (if u { "u" } else { "d" }).to_string(), String::new()));
        }
        vec![bxs(b)]
    }, "Prices the market jumped over, until it comes back.", Opts::new().no_vote().val(|_, e, _| e[0].bx.last().map(|b| b.2).unwrap_or(f64::NAN)));
    z(r, "cdl", "Candle patterns", "candle_patterns", vec![pc("g", "Show", "All", &["All", "Engulfing", "Hammer", "Star"])], |d, p| {
        let show = p.s("g");
        let a = atr(d, 14);
        let mut m = Vec::new();
        for i in 15..d.n {
            // b: this body, q: the body before, r: the range, up / dw: the wicks
            let (b, r, q) = (d.c[i] - d.o[i], d.h[i] - d.l[i], d.c[i - 1] - d.o[i - 1]);
            let (up, dw, bb) = (d.h[i] - max(d.o[i], d.c[i]), min(d.o[i], d.c[i]) - d.l[i], abs(b));
            if r < a[i] * 0.8 { continue; }
            // the first pattern that fits is the bar's pattern, shown or not
            let hit = if b > 0.0 && q < 0.0 && d.c[i] >= d.o[i - 1] && d.o[i] <= d.c[i - 1] && bb > abs(q) * 1.2 { Some((1, "Engulfing")) }
                else if b < 0.0 && q > 0.0 && d.c[i] <= d.o[i - 1] && d.o[i] >= d.c[i - 1] && bb > abs(q) * 1.2 { Some((-1, "Engulfing")) }
                else if dw > 2.0 * bb && up < r * 0.15 && bb > 0.0 && d.l[i] <= min3(d.l[i - 1], d.l[i - 2], d.l[i - 3]) { Some((1, "Hammer")) }
                else if up > 2.0 * bb && dw < r * 0.15 && bb > 0.0 && d.h[i] >= max3(d.h[i - 1], d.h[i - 2], d.h[i - 3]) { Some((-1, "Star")) }
                else { None };
            if let Some((s, t)) = hit {
                if show == "All" || show == t { m.push((i, if s > 0 { d.l[i] } else { d.h[i] }, s)); }
            }
        }
        vec![mks(m)]
    }, "Finds engulfing bars, hammers and shooting stars.", Opts::new().no_vote().val(|_, e, _| e[0].m.last().map(|q| q.1).unwrap_or(f64::NAN)));
    z(r, "round", "Round numbers", "round_numbers", vec![pf("n", "Every", 5.0, 1.0, 25.0, 1.0)], |d, p| {
        let n = p.f("n");
        let lo = d.l.iter().fold(f64::INFINITY, |m, x| min(m, *x));
        let hi = d.h.iter().fold(f64::NEG_INFINITY, |m, x| max(m, *x));
        let mut z = Vec::new();
        // a step that is not positive, or a range without an end, never finishes in the reference: no levels here
        if n > 0.0 && lo.is_finite() && hi.is_finite() {
            let mut v = (lo / n).floor() * n;
            while v <= hi {
                z.push((v, (if v % (n * 2.0) == 0.0 { "y" } else { "u" }).to_string(), num(v), 0));
                v += n;
            }
        }
        vec![hz(z)]
    }, "Where people like to place orders.", Opts::new().no_vote().val(|d, e, _| nearest(e[0].zs.iter().map(|x| x.0), last_close(d))));
}
