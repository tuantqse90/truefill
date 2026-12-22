//! True fill worked out twice: random orders on two real recordings and a made-up one, against a book kept here that
//! shares no code with the crate. An order is never filled better than the book of the moment it arrived at, never with
//! more coins than were there, the delay is counted in full, and what happens later changes nothing. It is dearer than
//! that book only by the coins public trades had just taken from it, and the levels a trade at a worse price shows gone.

mod common;

use common::{made_up, Rng};
use std::collections::BTreeMap;
use std::path::Path;
use truefill_core::tape::{decode, Event};
use truefill_fill::{market, venue, Cfg, FillError};

/// Price levels by price, in hundred-millionths of a dollar; asks have a minus sign in front of the bids' order.
#[derive(Default, Clone)]
struct Levels { bids: BTreeMap<i64, f64>, asks: BTreeMap<i64, f64> }
fn key(p: f64) -> i64 { (p * 1e8).round() as i64 }

impl Levels {
    fn see(&mut self, e: &Event) {
        match e {
            Event::Book { bids, asks, .. } => {
                self.bids = bids.iter().filter(|x| x.1 > 0.0).map(|x| (key(x.0), x.1)).collect();
                self.asks = asks.iter().filter(|x| x.1 > 0.0).map(|x| (key(x.0), x.1)).collect();
            }
            Event::Level { side, price, size, .. } => {
                let m = if *side > 0 { &mut self.bids } else { &mut self.asks };
                if *size > 0.0 { m.insert(key(*price), *size); } else { m.remove(&key(*price)); }
            }
            Event::Trade { .. } => {}
        }
    }
    /// What an order meets, best price first.
    fn against(&self, side: i8) -> Vec<(f64, f64)> {
        let f = |x: (&i64, &f64)| (*x.0 as f64 / 1e8, *x.1);
        if side > 0 { self.asks.iter().map(f).collect() } else { self.bids.iter().rev().map(f).collect() }
    }
}

/// The least money (a buy) or the most (a sell) those coins could cost on these levels.
fn best(levels: &[(f64, f64)], coins: f64) -> f64 {
    let (mut left, mut money) = (coins, 0.0);
    for (p, q) in levels { let x = left.min(*q); money += x * p; left -= x; if left <= 0.0 { break; } }
    money
}

/// The same levels once every one better than `through` is gone and `gone` coins are taken off the front.
fn after(levels: &[(f64, f64)], side: i8, through: Option<f64>, mut gone: f64) -> Vec<(f64, f64)> {
    let s = side as f64;
    levels.iter().filter(|x| through.is_none_or(|p| s * x.0 >= s * p - 1e-9)).filter_map(|(p, q)| { let x = gone.min(*q); gone -= x; (q - x > 0.0).then_some((*p, q - x)) }).collect()
}

fn recordings() -> Vec<(&'static str, Vec<Event>, i64)> {
    use std::io::{BufRead, BufReader};
    let file = |n: &str| Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(n);
    let lighter = decode(&std::fs::read(file("sol_lighter_20s.tape")).unwrap(), 0).unwrap();
    let mut hl = Vec::new();
    for l in BufReader::new(flate2::read::GzDecoder::new(std::fs::File::open(file("hl_sol_75s.jsonl.gz")).unwrap())).lines() {
        let (_, v, m): (i64, String, serde_json::Value) = serde_json::from_str(&l.unwrap()).unwrap();
        if v == "H" { hl.extend(venue::hyperliquid(&m, "SOL")); }
    }
    vec![("Lighter, 20 s", lighter, 1_000), ("Hyperliquid, 75 s", venue::tape(hl), 30_000), ("made up, 12 min", made_up(), 1_000)]
}

#[test]
fn no_order_does_better_than_the_recorded_book() {
    for (name, ev, gap) in recordings() {
        let began = std::time::Instant::now();
        let (t0, t1) = (ev[0].t(), ev[ev.len() - 1].t());
        // the book after each moment, kept once for all orders
        let mut now = Levels::default();
        let mut books: Vec<(i64, Levels)> = Vec::new();
        for (i, e) in ev.iter().enumerate() { now.see(e); if i + 1 == ev.len() || ev[i + 1].t() > e.t() { books.push((e.t(), now.clone())); } }
        let at = |t: i64| &books[books.partition_point(|b| b.0 <= t) - 1].1;

        let mut r = Rng(7);
        let (mut filled, mut same, mut dearer, mut thin, mut refused) = (0, 0, 0, 0, 0);
        let orders = match name { "Lighter, 20 s" => 400, "Hyperliquid, 75 s" => 1_500, _ => 100 };
        for _ in 0..orders {
            let t = t0 + r.below((t1 - t0) as u64 + 1) as i64;
            let side = if r.below(2) == 0 { 1i8 } else { -1 };
            let delay = [0u64, 50, 300, 1_500][r.below(4) as usize];
            let there: f64 = at(t).against(side).iter().map(|x| x.1).sum();
            let coins = [0.01, 1.0, 25.0, there * 0.2, there * 0.9, there * 1.5][r.below(6) as usize];
            let cfg = |delay_ms: u64| Cfg { delay_ms, taker_fee: 0.0, gap_ms: gap };
            let f = match market(&ev, t, side, coins, &cfg(delay)) { Ok(f) => f, Err(FillError::BadOrder) if coins <= 0.0 => continue, Err(_) => { refused += 1; continue; } };
            filled += 1;
            let arrives = t + delay as i64;
            assert_eq!(f.t_fill, arrives, "{name}: the whole delay is counted");
            let book = at(arrives).against(side);
            let all: f64 = book.iter().map(|x| x.1).sum();
            let what = format!("{name}: {coins} coins, side {side}, at {t} + {delay} ms: {f:?}");
            assert!(f.filled <= coins * (1.0 + 1e-9) && f.filled <= all * (1.0 + 1e-9), "more coins than there were ({all}): {what}");
            assert!((f.filled + f.left - coins).abs() <= 1e-9 * coins, "{what}");
            // money against the best those levels allow, to a billionth
            let (paid, least) = (f.avg * f.filled, best(&book, f.filled));
            let worse = side as f64 * (paid - least) / least;
            assert!(worse >= -1e-9, "better than the book allowed ({least}): {what}");
            // dearer only by what trades on this side had taken since 2 s before the decision (the book may not show it yet)
            let trades: Vec<(f64, f64)> = ev.iter().filter_map(|e| match e { Event::Trade { t: x, price, size, side: s } if *x >= t - 2_000 && *x <= arrives && *s == side => Some((*price, *size)), _ => None }).collect();
            let took: f64 = trades.iter().map(|x| x.1).sum();
            let through = trades.iter().map(|x| x.0).reduce(|a, b| if side > 0 { a.max(b) } else { a.min(b) });
            let left = after(&book, side, through, took);
            let most = best(&left, f.filled);
            if left.iter().map(|x| x.1).sum::<f64>() >= f.filled { assert!(side as f64 * (paid - most) <= 1e-9 * most, "dearer than trades explain ({took} coins, {most}): {what}"); }
            if worse <= 1e-9 { same += 1; } else { dearer += 1; assert!(took > 0.0, "dearer with no trade before it: {what}"); }
            if f.left > 1e-9 { thin += 1; }
            // no level is better than the first, none was used that the order's average does not show
            assert!(side as f64 * (f.avg - book[0].0) >= -1e-9 * f.avg && side as f64 * (f.worst - f.avg) >= -1e-9 * f.avg, "{what}");
            // the recording cut off at the first moment after the order arrived: the same fill
            let next = ev.iter().map(|e| e.t()).find(|x| *x > arrives).unwrap_or(arrives);
            let cut = ev.partition_point(|e| e.t() <= next);
            assert_eq!(market(&ev[..cut], t, side, coins, &cfg(delay)), Ok(f), "what came later changed it: {what}");
            // twice the coins never cost less a coin
            if let Ok(g) = market(&ev, t, side, coins * 2.0, &cfg(delay)) { assert!(side as f64 * (g.avg - f.avg) >= -1e-9 * f.avg, "{what} against {g:?}"); }
        }
        println!("{name}: {filled} orders filled, {same} at the book's own price, {dearer} dearer (coins a trade had just taken), {thin} in part, {refused} refused, {:.1} s, {} events", began.elapsed().as_secs_f64(), ev.len());
        assert!(filled * 10 > orders * 8 && same > filled / 2 && dearer > 0 && thin > 0, "{name}: every kind of order was among them");
    }
}
