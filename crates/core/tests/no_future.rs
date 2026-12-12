//! What a bot reads from an indicator at a bar must not move when later bars arrive: every indicator a bot may
//! use is computed on the whole data and on its first bars only, and the two must agree on those bars. This is
//! the view `crates/py` hands a bot (`Session.ind`): `Run::lines`, `Run::seen` and the direction.
//!
//! It found five on 12 Dec 2026: Ichimoku's lagging line (the close of 26 bars later), the anchored VWAP (its
//! anchor moves with the newest bar) and four whose figure was read off the end of the data for every bar.

mod common;

use common::{golden, ind_data};
use truefill_core::{registry, Data};

fn first(d: &Data, m: usize) -> Data {
    let cut = |v: &Vec<f64>| v[..m.min(v.len())].to_vec();
    let mut o = Data::new(d.t[..m].to_vec(), cut(&d.o), cut(&d.h), cut(&d.l), cut(&d.c), cut(&d.v));
    for (k, v) in &d.x { o.x.insert(k.clone(), cut(v)); }
    o
}

fn same(a: f64, b: f64) -> bool { (a.is_nan() && b.is_nan()) || a == b || (a - b).abs() <= 1e-9 * a.abs().max(b.abs()).max(1.0) }

#[test]
fn what_a_bot_reads_does_not_change_when_later_bars_arrive() {
    let g = golden("ind.json");
    let d = ind_data(&g);
    let mut bad = Vec::new();
    for x in &registry().list {
        if x.lookahead() { continue; }
        let whole = x.run(&d, None);
        let whole_vote = whole.vote(&d);
        for m in [700usize, 901, 1100] {
            let part_d = first(&d, m);
            let part = x.run(&part_d, None);
            let part_vote = part.vote(&part_d);
            let mut why: Vec<String> = Vec::new();
            let lines = |r: &truefill_core::ind::Run| -> Vec<Vec<f64>> { r.lines().into_iter().map(|l| l.to_vec()).collect() };
            let (a, b) = (lines(&whole), lines(&part));
            if a.len() != b.len() { why.push(format!("{} lines on the whole data, {} on its first {m} bars", a.len(), b.len())); }
            'all: for (j, (u, w)) in a.iter().zip(b.iter()).enumerate() {
                for i in 0..m {
                    let (p, q) = (u.get(i).copied().unwrap_or(f64::NAN), w.get(i).copied().unwrap_or(f64::NAN));
                    if !same(p, q) { why.push(format!("line {j} at bar {i} is {q} with {m} bars and {p} with all of them")); break 'all; }
                }
            }
            for i in 0..m {
                let (p, q) = (whole.seen(&d, i), part.seen(&part_d, i));
                if !same(p, q) { why.push(format!("the value at bar {i} is {q} with {m} bars and {p} with all of them")); break; }
            }
            if let (Some(u), Some(w)) = (&whole_vote, &part_vote) {
                for i in 0..m { if u[i] != w[i] { why.push(format!("the direction at bar {i} is {} with {m} bars and {} with all of them", w[i], u[i])); break; } }
            }
            if !why.is_empty() { bad.push(format!("{} ({}): {}", x.id, x.py, why.join("; "))); break; }
        }
    }
    assert!(bad.is_empty(), "{} indicators show a bot something that later bars change:\n{}", bad.len(), bad.join("\n"));
}
