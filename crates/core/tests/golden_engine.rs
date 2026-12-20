//! The bar engine against the design's own runs (`golden/out/macross.json`): MaCross to the cent, trade by trade.

mod common;

use common::{close, golden, series, sol};
use serde_json::Value;
use truefill_core::engine::{self, Act, Cfg, Market, Report, Size};
use truefill_core::series::ema;
use truefill_core::Data;

/// MaCross as the design wrote it: cross of two averages, an optional slow trend line that must agree.
fn macross(d: &Data, fund: &[f64], fast: usize, slow: usize, trend: Option<usize>, i0: usize, i1: usize) -> Report {
    let (f, s) = (ema(&d.c, fast), ema(&d.c, slow));
    let x = trend.map(|n| ema(&d.c, n));
    engine::run(Market::of(d, fund), Cfg::default(), i0, i1, |i, sim| {
        let up = f[i - 1] > s[i - 1] && f[i - 2] <= s[i - 2];
        let down = f[i - 1] < s[i - 1] && f[i - 2] >= s[i - 2];
        let sg: i8 = if down { -1 } else if up { 1 } else { 0 };
        if sg == 0 || sg == sim.position() { return; }
        sim.place(Act::Close { why: "Cross".into() });
        let with_trend = x.as_ref().map(|x| (sg > 0) == (d.c[i - 1] > x[i - 1])).unwrap_or(true);
        if with_trend { sim.place(Act::Open { side: sg, size: Size::Share(1.0), stop: Some(0.02), take: Some(0.04) }); }
    })
}

fn check(name: &str, r: &Report, w: &Value) {
    for (k, got) in [("net", r.net), ("dd", r.dd), ("sharpe", r.sharpe), ("pf", r.pf), ("win", r.win), ("fees", r.fees), ("fund", r.fund)] {
        assert!(close(got, w[k].as_f64().unwrap()), "{name} {k}: {got} want {}", w[k]);
    }
    let wt = w["trades"].as_array().unwrap();
    assert_eq!(r.trades.len(), wt.len(), "{name}: trades");
    for (j, (t, x)) in r.trades.iter().zip(wt).enumerate() {
        let same = t.side as i64 == x["side"].as_i64().unwrap() && t.i as i64 == x["i"].as_i64().unwrap() && t.j as i64 == x["j"].as_i64().unwrap()
            && close(t.inp, x["inp"].as_f64().unwrap()) && close(t.out, x["out"].as_f64().unwrap()) && close(t.q, x["q"].as_f64().unwrap())
            && close(t.gross, x["gross"].as_f64().unwrap()) && close(t.fee, x["fee"].as_f64().unwrap()) && close(t.fund, x["fund"].as_f64().unwrap()) && close(t.net, x["net"].as_f64().unwrap())
            && (t.why == x["why"].as_str().unwrap());
        assert!(same, "{name} trade {j}: {t:?} want {x}");
    }
    if let Some(eq) = w.get("eq").filter(|e| e.is_array()) {
        let e = series(eq);
        assert_eq!(e.len(), r.eq.len(), "{name}: equity length");
        for i in 0..e.len() { assert!(close(e[i], r.eq[i]), "{name} equity[{i}]: {} want {}", r.eq[i], e[i]); }
    }
}

#[test]
fn macross_is_the_design_to_the_cent() {
    let (d, fund) = sol();
    let g = golden("macross.json");
    let n = d.n;
    let sp = g["split"].as_u64().unwrap() as usize;
    for (name, trend) in [("plain", None), ("trend", Some(480usize))] {
        for (rg, a, b) in [("all", 300, n), ("search", 300, sp), ("unseen", sp, n)] {
            let key = format!("{name}_{rg}");
            check(&key, &macross(&d, &fund, 15, 140, trend, a, b), &g["runs"][&key]);
        }
    }
    let r = macross(&d, &fund, 15, 140, None, 300, n);
    assert_eq!(r.n, 118);
    assert_eq!(format!("{:.2}", r.net), "5066.73");
}

#[test]
fn the_optimise_grid_matches() {
    let (d, fund) = sol();
    let g = golden("macross.json");
    let (n, sp) = (d.n, g["split"].as_u64().unwrap() as usize);
    for row in g["grid"].as_array().unwrap() {
        let (f, s) = (row[0].as_u64().unwrap() as usize, row[1].as_u64().unwrap() as usize);
        let (a, u) = (macross(&d, &fund, f, s, None, 300, sp), macross(&d, &fund, f, s, None, sp, n));
        assert!(close(a.net, row[2].as_f64().unwrap()) && a.n as u64 == row[3].as_u64().unwrap(), "{f}/{s} search: {} / {}", a.net, a.n);
        assert!(close(u.net, row[4].as_f64().unwrap()) && u.n as u64 == row[5].as_u64().unwrap(), "{f}/{s} unseen: {} / {}", u.net, u.n);
    }
}

/// #733: MaCross on the sample, ended at each hour of three days. The figure used to leave out what came after the last whole
/// day, so the same trades gave another Sharpe by the hour the test ended, and a trade of the last hours was not in it.
#[test]
fn the_last_part_of_a_day_counts_in_the_sharpe_ratio() {
    let (d, fund) = sol();
    let runs: Vec<Report> = (d.n - 240..=d.n).map(|e| macross(&d, &fund, 15, 140, None, 300, e)).collect();
    let mut still = 0;
    for w in runs.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        let moved = (b.eq[b.eq.len() - 1] / a.eq[a.eq.len() - 1] - 1.0).abs();
        // one more hour moves it by what the account did in that hour, whatever the hour of the day
        assert!((b.sharpe - a.sharpe).abs() < 0.004 + 30.0 * moved, "{} to {}: {:.4} to {:.4}, the account moved {:.4}", a.i1, b.i1, a.sharpe, b.sharpe, moved);
        if moved == 0.0 { still += 1; assert!((b.sharpe - a.sharpe).abs() < 0.004); }
        // what is written beside the curve is where it ends
        assert!(close(a.eq[a.eq.len() - 1], a.cap + a.net), "the account ends at start + net: {} want {}", a.eq[a.eq.len() - 1], a.cap + a.net);
    }
    println!("{still} hours without a move; {:.4} .. {:.4}", runs[0].sharpe, runs[240].sharpe);
}
