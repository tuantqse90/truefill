//! Resting orders that were really there, judged by the venue: does Truefill's queue fill them when Hyperliquid did?
//!
//! The recording is read from outside the repository: `TRUEFILL_ORDERS=<folder>` names the
//! folder that holds it, and without it the test says so and ends. Two tests with made books hold the same two rules
//! everywhere (`a_trade_after_the_book_that_shows_it_is_counted_once` in `src/quote.rs`, and
//! `a_quiet_market_is_no_hole_and_a_cut_line_is_one` in the live crate).
//!
//! `hl_aave_orders.csv`: 76 limit orders other people had at the best price of AAVE on Hyperliquid, $26 to
//! $2,995, in 13 minutes of 22 Dec 2026, from the venue's public answers (`side,price,coins,placed,cancelled,filled`,
//! times in ms, no account). `hl_aave_orders.tape.gz`: the public stream of those minutes, as the recorder
//! writes it, trades after the book of their own block among it.
//!
//! What it does not cover: one market on a quiet afternoon, orders at the best price only, and of the 46 orders that
//! did not fill all but one were taken off within 30 s, so what it really tests is the 30 fills and their times.

use flate2::read::GzDecoder;
use std::io::Read;
use std::path::Path;
use truefill_core::tape::{decode, Event};
use truefill_fill::{Maker, QuoteCfg, Quoter, Rule, Seen, Sides, Size, Spread, Want, GAP_MS};

/// One order, sent at the first moment from `from` on and left there until `to`.
struct One { side: i8, price: f64, coins: f64, from: i64, to: i64 }

impl Maker for One {
    fn refresh_ms(&self) -> i64 { 0 }
    fn on_fill(&self) -> bool { false }
    fn on_touch(&self) -> bool { false }
    fn decide(&mut self, seen: &Seen) -> Result<Option<Vec<Want>>, String> {
        let there = seen.t >= self.from && seen.t < self.to && (seen.fills == 0 || !seen.quotes.is_empty());
        Ok(Some(if there { vec![Want { side: self.side, price: self.price, coins: self.coins }] } else { Vec::new() }))
    }
}

/// When the order was filled whole, and the holes met on the way.
fn filled(ev: &[Event], one: One) -> (Option<i64>, u64) {
    let coins = one.coins;
    let start = ev.iter().rposition(|e| matches!(e, Event::Book { .. }) && e.t() < one.from).expect("a whole book before the order");
    let end = ev.partition_point(|e| e.t() <= one.to);
    let rule = Rule { spread: Spread::Ticks(1.0), size: Size::Coins(coins), refresh_ms: 0, max_inv: 0.0, skew_bps: 0.0, sides: Sides::Both };
    let cfg = QuoteCfg { rule, submit_ms: 0, cancel_ms: 0, maker_fee: 0.0, taker_fee: 0.0, gap_ms: GAP_MS, book_first: true, tick: Some(0.001) };
    let mut q = Quoter::new(cfg).with_maker(Box::new(one));
    q.push(&ev[start..end]);
    q.finish();
    let a = q.answer();
    assert_eq!(a.refused, 0);
    let whole = a.fills.iter().map(|f| f.coins).sum::<f64>() >= coins * (1.0 - 1e-9);
    (a.fills.last().filter(|_| whole).map(|f| f.t), a.holes)
}

#[test]
fn seventy_six_real_orders_fill_when_the_venue_filled_them() {
    let Ok(dir) = std::env::var("TRUEFILL_ORDERS") else { println!("skipped: TRUEFILL_ORDERS names no recording"); return; };
    let dir = Path::new(&dir);
    let mut raw = Vec::new();
    GzDecoder::new(std::fs::File::open(dir.join("hl_aave_orders.tape.gz")).unwrap()).read_to_end(&mut raw).unwrap();
    let ev = decode(&raw, 0).unwrap();
    let last = ev.last().unwrap().t();
    let (mut n, mut fills, mut close) = (0, 0, 0);
    for line in std::fs::read_to_string(dir.join("hl_aave_orders.csv")).unwrap().lines() {
        let x: Vec<&str> = line.split(',').collect();
        let time = |s: &str| s.parse::<i64>().ok();
        let (placed, cancelled, real) = (time(x[3]).unwrap(), time(x[4]), time(x[5]));
        // the order met the book of the last moment before it; one that filled is left there for a minute more
        let from = ev.iter().map(|e| e.t()).take_while(|t| *t < placed).last().unwrap();
        let to = cancelled.unwrap_or_else(|| (real.unwrap() + 60_000).min(last));
        let (ours, holes) = filled(&ev, One { side: x[0].parse().unwrap(), price: x[1].parse().unwrap(), coins: x[2].parse().unwrap(), from, to });
        assert_eq!(holes, 0, "a quiet market is no hole: {line}");
        assert_eq!(ours.is_some(), real.is_some(), "filled or not: {line}, ours {ours:?}");
        n += 1;
        if let (Some(a), Some(b)) = (ours, real) {
            fills += 1;
            assert!((a - b).abs() <= 30_000, "{line}: ours {a}");
            if (a - b).abs() <= 1_000 { close += 1; }
        }
    }
    println!("{n} orders, {fills} filled at the venue, {close} of them within a second of it");
    assert_eq!((n, fills), (76, 30));
    // measured the day it was written: 26; the other four came 4 to 11 s late, none early
    assert!(close >= 26, "{close} of {fills} within a second");
}
