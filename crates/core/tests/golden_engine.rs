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

/// Bars an even step apart (or at the times given), flat unless told otherwise: (open, high, low, close).
fn made(t: Vec<i64>, b: &[(f64, f64, f64, f64)]) -> Data {
    let col = |f: fn(&(f64, f64, f64, f64)) -> f64| b.iter().map(f).collect::<Vec<f64>>();
    Data::new(t, col(|x| x.0), col(|x| x.1), col(|x| x.2), col(|x| x.3), vec![1.0; b.len()])
}
fn long(share: f64) -> Act { Act::Open { side: 1, size: Size::Share(share), stop: None, take: None } }

/// The engine's words say how a trade ended: a stop fills at its level inside the bar, a close of the bot at the open. True fill
/// prices the one as a trigger and the other as an order at the market, and told them apart by the word alone, so a bot that
/// closed with "Stop" was priced at a level that was long passed.
#[test]
fn a_bots_own_close_is_never_named_as_one_of_the_engines() {
    let bar = |x: f64| (x, x, x, x);
    let d = made((0..6).map(|i| i * 3_600_000).collect(), &[bar(100.0), bar(100.0), bar(100.0), bar(103.0), bar(103.0), bar(103.0)]);
    let word = |why: &str| {
        let r = engine::run(Market::of(&d, &[0.0; 6]), Cfg { fee: 0.0, ..Cfg::default() }, 1, 6, |i, sim| {
            if i == 2 { sim.place(long(1.0)); }
            if i == 3 { sim.place(Act::Close { why: why.into() }); }
        });
        assert_eq!((r.n, r.trades[0].out), (1, 103.0));
        r.trades[0].why.clone()
    };
    assert_eq!(["Stop", "Take", "End", "Liquidated", "Turn", "By hand"].map(word), ["Own stop", "Own take", "Own end", "Own liquidated", "Own turn", "Own by hand"]);
    assert_eq!(["Trail", "stop", "Stop 2", ""].map(word), ["Trail", "stop", "Stop 2", ""], "any other word stays as the bot gave it");
}

/// #846: a bot closed (or turned) at an open far beyond the price that leaves nothing, and the account ended at -$5,000.
#[test]
fn no_order_loses_more_than_the_account_has() {
    let flat = (100.0, 100.0, 100.0, 100.0);
    let d = made((0..5).map(|i| i * 3_600_000).collect(), &[flat, flat, flat, (85.0, 85.0, 85.0, 85.0), flat]);
    let short = Act::Open { side: -1, size: Size::Share(1.0), stop: None, take: None };
    for (name, act) in [("close", Act::Close { why: "Out".into() }), ("turn", short)] {
        let r = engine::run(Market::of(&d, &[0.0; 5]), Cfg { fee: 0.0, lev: 10.0, ..Cfg::default() }, 1, 5, |i, sim| {
            if i == 2 { sim.place(long(1.0)); }
            if i == 3 { sim.place(act.clone()); }
        });
        assert_eq!((r.n, r.trades[0].why.as_str()), (1, "Liquidated"), "{name}");
        assert!(close(r.net, -10_000.0) && close(r.dd, 1.0) && close(r.eq[3], 0.0), "{name}: net {} drop {} account {}", r.net, r.dd, r.eq[3]);
        assert!(close(r.trades[0].out, 90.0), "{name}: gone at 90, not at the open of 85: {}", r.trades[0].out);
        assert!(r.sharpe.is_finite());
    }
}

/// #846: $30,000 at 5x on a balance of $45 was opened, and its two fees alone left the account at -$255. And funding took
/// what an account no longer had.
#[test]
fn fees_and_funding_do_not_take_an_account_below_zero() {
    let flat = (100.0, 100.0, 100.0, 100.0);
    let d = made((0..5).map(|i| i * 3_600_000).collect(), &[flat; 5]);
    let usd = |x: f64| Act::Open { side: 1, size: Size::Usd(x), stop: None, take: None };
    let run = |cap: f64, fee: f64, lev: f64, fund: f64, x: f64| engine::run(Market::of(&d, &[fund; 5]), Cfg { cap, fee, lev, ..Cfg::default() }, 1, 5, |i, sim| {
        if i == 2 { sim.place(usd(x)); }
        if i == 3 { sim.place(Act::Close { why: "Out".into() }); }
    });
    let r = run(45.0, 0.001, 5.0, 0.0, 30_000.0);
    assert_eq!((r.n, r.net), (0, 0.0), "it can not pay for getting in and out");
    // 3 % of a position fifty times the balance: the first charge takes it all
    let r = run(1_000.0, 0.0, 50.0, 3.0, 1_000.0);
    assert_eq!((r.n, r.trades[0].why.as_str()), (1, "Liquidated"));
    assert!(close(r.net, -1_000.0) && close(r.dd, 1.0) && r.eq.iter().all(|e| *e >= 0.0), "net {} drop {}", r.net, r.dd);
}

/// #846: the high the worst drop is counted from began at the first bar's close, so a loss on the first bar was not in it.
#[test]
fn the_worst_drop_counts_from_the_deposit() {
    let flat = (100.0, 100.0, 100.0, 100.0);
    let d = made((0..5).map(|i| i * 3_600_000).collect(), &[flat, flat, (100.0, 100.0, 90.0, 90.0), (90.0, 90.0, 90.0, 90.0), (90.0, 90.0, 90.0, 90.0)]);
    let r = engine::run(Market::of(&d, &[0.0; 5]), Cfg { fee: 0.0, ..Cfg::default() }, 2, 5, |i, sim| if i == 2 { sim.place(long(1.0)); });
    assert!(close(r.net, -1_000.0) && close(r.dd, 0.1) && close(r.dn[0], -0.1), "net {} drop {} {}", r.net, r.dd, r.dn[0]);
}

/// #846: a day was 24 bars on every timeframe, so 1d candles gave a Sharpe about five times too large and 1m ones a
/// tenth of it. The same account must read about the same, whatever the candles it is looked at through.
#[test]
fn the_sharpe_ratio_is_the_same_on_every_timeframe() {
    const H: i64 = 3_600_000;
    // a price known every quarter of an hour, held from the first bar: 200 days
    let mut seed = 7u64;
    let mut px = 100.0;
    let q: Vec<f64> = (0..200 * 96).map(|_| { seed = (seed * 1_103_515_245 + 12_345) % 2_147_483_648; px *= 1.0 + (seed as f64 / 2_147_483_648.0 - 0.495) * 0.01; px }).collect();
    let held = |k: usize, keep: fn(i64) -> bool| {
        let (mut t, mut b, mut last) = (Vec::new(), Vec::new(), 100.0);
        for (j, w) in q.chunks(k).enumerate() {
            let at = 1_699_833_600_000 + (j * k) as i64 * H / 4; // a Monday, 00:00 UTC
            if !keep(at) { continue; }
            let c = w[w.len() - 1];
            t.push(at);
            b.push((last, f64::max(last, c), f64::min(last, c), c));
            last = c;
        }
        let (d, n) = (made(t, &b), b.len());
        engine::run(Market::of(&d, &vec![0.0; n]), Cfg { fee: 0.0, ..Cfg::default() }, 0, n, |i, sim| if i == 0 { sim.place(long(1.0)); }).sharpe
    };
    let day = held(96, |_| true);
    for k in [1usize, 2, 4, 16] {
        let s = held(k, |_| true);
        assert!((s - day).abs() < 0.12 * day.abs(), "bars of {} minutes: {s:.3}, days: {day:.3}", k * 15);
    }
    // candles that rest at the weekend (a file of currencies or stocks): the days they rest are days of the year too
    let week = |t: i64| (t / (24 * H) + 3).rem_euclid(7) < 5;
    let (hours, days) = (held(4, week), held(96, week));
    assert!((hours - days).abs() < 0.12 * days.abs(), "weekdays only, on hours {hours:.3}, on days {days:.3}");
    assert!((days - day).abs() < 0.12 * day.abs(), "a weekend's move comes on Monday: {days:.3}, every day {day:.3}");
}
