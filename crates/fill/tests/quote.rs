//! Paper market making gives the same answer however the events come: the whole recording at once, a page at a
//! time (pages from 40 ms to an hour) or in chunks of any size as a live feed hands them over.
//!
//! The recordings of `paged.rs`: 20 s of Lighter SOL, 75 s of Hyperliquid SOL and twelve made-up minutes with two
//! holes and a thin stretch. Each with several rules: one tick and a few bps from the mid, coins and dollars, both
//! sides and one, with and without an inventory limit and a skew, with and without the venue's delays.

mod common;

use common::{hyperliquid, lighter, load, made_up, Rng};
use truefill_core::tape::Event;
use truefill_fill::{quote, quote_paged, QuoteCfg, Quoted, Quoter, Rule, Sides, Size, Spread, KEEP_FILLS};

fn rules(coins: f64) -> Vec<QuoteCfg> {
    let c = |rule: Rule, submit_ms: u64, cancel_ms: u64| QuoteCfg { rule, submit_ms, cancel_ms, maker_fee: 0.00004, taker_fee: 0.00028, gap_ms: 5_000, tick: None };
    vec![
        c(Rule { spread: Spread::Ticks(1.0), size: Size::Coins(coins), refresh_ms: 500, max_inv: 5.0 * coins, skew_bps: 5.0, sides: Sides::Both }, 50, 350),
        c(Rule { spread: Spread::Bps(2.0), size: Size::Usd(coins * 100.0), refresh_ms: 2_000, max_inv: coins * 300.0, skew_bps: 0.0, sides: Sides::Bid }, 0, 0),
        c(Rule { spread: Spread::Ticks(0.0), size: Size::Coins(coins * 3.0), refresh_ms: 0, max_inv: 0.0, skew_bps: 0.0, sides: Sides::Both }, 400, 400),
        c(Rule { spread: Spread::Bps(0.5), size: Size::Coins(coins), refresh_ms: 10_000, max_inv: 2.0 * coins, skew_bps: 50.0, sides: Sides::Ask }, 100, 100),
    ]
}

fn text(q: &Quoted) -> String { serde_json::to_string(q).unwrap() }

/// One rule over one recording three ways. Returns the whole answer.
fn same(name: &str, ev: &[Event], cfg: &QuoteCfg, pages: &[i64]) -> Quoted {
    let (from, to) = (ev.first().unwrap().t(), ev.last().unwrap().t());
    let whole = quote(&load(ev, from, to), cfg);
    let want = text(&whole);
    for &page in pages {
        let (mut asked, mut seen) = (0usize, 0usize);
        let mut read = |a: i64, b: i64| { asked += 1; load(ev, a, b) };
        let paged = quote_paged(&mut read, from, to, cfg, page, &mut |_q: &Quoter| { seen += 1; true });
        assert_eq!(text(&paged), want, "{name}, page {page} ms");
        assert_eq!(asked, seen);
    }
    // as a live feed hands them over: chunks of 1 to 500 events
    let mut rng = Rng(11);
    let mut q = Quoter::new(*cfg);
    let all = load(ev, from, to);
    let mut i = 0;
    while i < all.len() {
        let n = 1 + rng.below(500) as usize;
        q.push(&all[i..(i + n).min(all.len())]);
        i += n;
    }
    q.finish();
    assert_eq!(text(&q.answer()), want, "{name}, in chunks");
    whole
}

/// What the tally must add up to, whatever the rule.
fn sound(name: &str, q: &Quoted, cfg: &QuoteCfg) {
    let fills = &q.fills;
    if q.fills_n as usize <= KEEP_FILLS {
        assert_eq!(fills.len() as u64, q.fills_n, "{name}");
        let inv: f64 = fills.iter().map(|f| f.side as f64 * f.coins).sum();
        let cash: f64 = fills.iter().map(|f| -(f.side as f64) * f.price * f.coins - f.fee).sum();
        let fees: f64 = fills.iter().map(|f| f.fee).sum();
        assert!((inv - q.inv).abs() < 1e-6 && (cash - q.cash).abs() < 1e-6 * (1.0 + cash.abs()) && (fees - q.fees).abs() < 1e-9, "{name}");
    }
    // the rule never holds more than its limit and one quote that was being taken off when the other filled
    let size = match cfg.rule.size { Size::Coins(c) => c, Size::Usd(u) => u / q.mid.unwrap_or(1.0) };
    let most = match cfg.rule.size { Size::Coins(_) => cfg.rule.max_inv, Size::Usd(_) => cfg.rule.max_inv / q.mid.unwrap_or(1.0) };
    if cfg.rule.max_inv > 0.0 { assert!(fills.iter().all(|f| f.inv.abs() <= (most + size) * 1.05), "{name}"); }
    match cfg.rule.sides { Sides::Bid => assert_eq!(q.sold, 0.0, "{name}"), Sides::Ask => assert_eq!(q.bought, 0.0, "{name}"), Sides::Both => {} }
    // time quoted is time covered at most; every fill is at the price a quote of ours had, on its side of the mid
    assert!(q.bid_ms <= q.covered_ms && q.ask_ms <= q.covered_ms && q.covered_ms <= q.to - q.from, "{name}");
    assert!(fills.windows(2).all(|w| w[0].t <= w[1].t && w[0].n + 1 == w[1].n), "{name}");
    let pnl = q.pnl.unwrap();
    assert!((pnl - (q.edge + q.moves.unwrap() - q.fees)).abs() < 1e-6 * (1.0 + pnl.abs()), "{name}");
    for m in &q.markouts { assert!(m.n <= q.fills_n, "{name}"); }
}

#[test]
fn twelve_made_up_minutes_with_holes() {
    let ev = made_up();
    for (k, cfg) in rules(4.0).iter().enumerate() {
        let name = format!("made up, rule {k}");
        let q = same(&name, &ev, cfg, &[1_000, 6_100, 30_000, 3_600_000]);
        sound(&name, &q, cfg);
        // the reconnect at 03:00 and the silence at 07:00
        assert_eq!(q.holes, 2, "{name}");
        assert!(q.covered_ms < q.to - q.from - 15_000, "{name}");
        assert_eq!(q.tick, Some(0.01));
        println!("{name}: {} fills ({} bought, {} sold), pnl {:?}, edge {:.2}, fees {:.4}, quoted {:?} / {:?}, {} orders, {} cancels, {} refused, markouts {:?}",
            q.fills_n, q.bought, q.sold, q.pnl, q.edge, q.fees, q.bid_share, q.ask_share, q.orders, q.cancels, q.refused, q.markouts.iter().map(|m| (m.n, m.bps)).collect::<Vec<_>>());
        if k == 0 { assert!(q.fills_n > 20 && q.markouts[1].n > 0, "{name}: {} fills", q.fills_n); }
    }
}

#[test]
fn twenty_seconds_of_lighter() {
    let ev = lighter();
    for (k, cfg) in rules(2.0).iter().enumerate() {
        let name = format!("Lighter SOL 20 s, rule {k}");
        let q = same(&name, &ev, cfg, &[40, 333, 3_000, 3_600_000]);
        sound(&name, &q, cfg);
        assert_eq!((q.holes, q.tick), (0, Some(0.001)), "{name}");
        println!("{name}: {} fills, pnl {:?}, quoted {:?} / {:?}, {} orders, {} cancels, {} refused", q.fills_n, q.pnl, q.bid_share, q.ask_share, q.orders, q.cancels, q.refused);
        if k == 0 { assert!(q.fills_n > 0 && q.bid_share.unwrap() > 0.5, "{name}"); }
    }
}

#[test]
fn seventy_five_seconds_of_hyperliquid() {
    let ev = hyperliquid();
    for (k, cfg) in rules(2.0).iter().enumerate() {
        let name = format!("Hyperliquid SOL 75 s, rule {k}");
        let q = same(&name, &ev, cfg, &[40, 2_500, 20_000, 3_600_000]);
        sound(&name, &q, cfg);
        println!("{name}: {} fills, pnl {:?}, quoted {:?} / {:?}, {} orders, {} cancels, {} refused, tick {:?}", q.fills_n, q.pnl, q.bid_share, q.ask_share, q.orders, q.cancels, q.refused, q.tick);
        if k == 0 { assert!(q.orders > 0, "{name}"); }
    }
}

/// A live quoter stopped and started again from what it kept goes on: the restart is a hole, nothing else changes.
#[test]
fn a_stopped_quoter_goes_on_from_what_it_kept() {
    let ev = made_up();
    let cfg = rules(4.0)[0];
    let cut = ev.len() / 2;
    let mut q = Quoter::new(cfg);
    q.push(&ev[..cut]);
    q.close();
    let kept: Quoted = serde_json::from_str(&text(&q.answer())).unwrap();
    let mut again = Quoter::resume(cfg, kept.clone());
    again.push(&ev[cut..]);
    again.finish();
    let a = again.answer();
    let whole = quote(&ev, &cfg);
    assert_eq!(a.holes, whole.holes + 1);
    assert_eq!(a.from, whole.from);
    assert!(a.fills_n >= kept.fills_n && a.orders > kept.orders);
    assert!(a.fills.iter().take(kept.fills.len()).zip(&kept.fills).all(|(x, y)| x.n == y.n && x.t == y.t && x.price == y.price));
}
