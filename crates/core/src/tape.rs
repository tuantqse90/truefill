//! A recording of a market: order book changes and public trades, in the order they arrived.
//!
//! The recorder writes these, true fill replays them, the order book indicators read them. This file is the
//! events, their bytes, and a book that applies them. No files and no compression here.

use std::collections::BTreeMap;

/// One thing that happened. Time is milliseconds since 1970 UTC (the venue's time when it gives one).
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The whole book: replaces every level. Bids from the highest price down, asks from the lowest up; (price, size in coins).
    Book { t: i64, bids: Vec<(f64, f64)>, asks: Vec<(f64, f64)> },
    /// One level changed. `side` 1 is a bid, -1 an ask. Size 0 removes the level.
    Level { t: i64, side: i8, price: f64, size: f64 },
    /// A public trade. `side` is the taker's: 1 bought, -1 sold. `hidden` = it filled an order the venue's public book
    /// never shows (a retail price improvement order): a trade like any other, but nothing left the book for it.
    Trade { t: i64, price: f64, size: f64, side: i8, hidden: bool },
}

impl Event {
    pub fn t(&self) -> i64 { match self { Event::Book { t, .. } | Event::Level { t, .. } | Event::Trade { t, .. } => *t } }
}

fn put_var(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 { out.push((v as u8) | 0x80); v >>= 7; }
    out.push(v as u8);
}
fn get_var(b: &[u8], p: &mut usize) -> Result<u64, String> {
    let (mut v, mut s) = (0u64, 0);
    loop {
        let x = *b.get(*p).ok_or("recording is cut short")?;
        *p += 1;
        v |= ((x & 0x7f) as u64) << s;
        if x & 0x80 == 0 { return Ok(v); }
        s += 7;
        if s > 63 { return Err("recording has a broken number".into()); }
    }
}
fn put_f(out: &mut Vec<u8>, v: f64) { out.extend_from_slice(&v.to_le_bytes()); }
fn get_f(b: &[u8], p: &mut usize) -> Result<f64, String> {
    let s = b.get(*p..*p + 8).ok_or("recording is cut short")?;
    *p += 8;
    Ok(f64::from_le_bytes(s.try_into().unwrap()))
}

/// Events as bytes. Times are stored as the gap since the event before (the first against `t0`), so a block can be
/// decoded on its own when its `t0` is known. Events must be in time order; a time that goes back is stored as no gap.
pub fn encode(events: &[Event], t0: i64) -> Vec<u8> {
    let mut out = Vec::with_capacity(events.len() * 12);
    let mut last = t0;
    for e in events {
        let t = e.t().max(last);
        let gap = (t - last) as u64;
        last = t;
        match e {
            Event::Book { bids, asks, .. } => {
                out.push(0); put_var(&mut out, gap); put_var(&mut out, bids.len() as u64); put_var(&mut out, asks.len() as u64);
                for (p, s) in bids.iter().chain(asks) { put_f(&mut out, *p); put_f(&mut out, *s); }
            }
            Event::Level { side, price, size, .. } => { out.push(if *side > 0 { 1 } else { 2 }); put_var(&mut out, gap); put_f(&mut out, *price); put_f(&mut out, *size); }
            // 5 and 6 are since 0.1.8: a version before it refuses a recording that holds one, it never reads it wrong
            Event::Trade { side, price, size, hidden, .. } => { out.push(if *side > 0 { 3 } else { 4 } + if *hidden { 2 } else { 0 }); put_var(&mut out, gap); put_f(&mut out, *price); put_f(&mut out, *size); }
        }
    }
    out
}

pub fn decode(b: &[u8], t0: i64) -> Result<Vec<Event>, String> {
    let (mut p, mut t, mut out) = (0usize, t0, Vec::new());
    while p < b.len() {
        let tag = b[p];
        p += 1;
        t += get_var(b, &mut p)? as i64;
        match tag {
            0 => {
                let (nb, na) = (get_var(b, &mut p)? as usize, get_var(b, &mut p)? as usize);
                if (nb + na).saturating_mul(16) > b.len() - p { return Err("recording is cut short".into()); }
                let mut side = |n: usize| -> Result<Vec<(f64, f64)>, String> { (0..n).map(|_| Ok((get_f(b, &mut p)?, get_f(b, &mut p)?))).collect() };
                let bids = side(nb)?;
                let asks = side(na)?;
                out.push(Event::Book { t, bids, asks });
            }
            1 | 2 => out.push(Event::Level { t, side: if tag == 1 { 1 } else { -1 }, price: get_f(b, &mut p)?, size: get_f(b, &mut p)? }),
            3..=6 => out.push(Event::Trade { t, side: if tag % 2 == 1 { 1 } else { -1 }, price: get_f(b, &mut p)?, size: get_f(b, &mut p)?, hidden: tag > 4 }),
            _ => return Err(format!("recording has an unknown event {tag}")),
        }
    }
    Ok(out)
}

/// Prices as map keys: the bits of the float, which sort like the number for prices above zero.
fn key(p: f64) -> u64 { p.to_bits() }

/// The order book as the recording has it so far.
#[derive(Clone, Debug, Default)]
pub struct Book {
    pub t: i64,
    bids: BTreeMap<u64, f64>,
    asks: BTreeMap<u64, f64>,
}

/// The widest spread, as a share of the middle, at which the middle of a book is still a price. With one side all but
/// empty the middle is halfway to an order nobody trades at. The Chart's large price goes by the same number
/// (`app/src/screens/chart/now.ts`).
pub const WIDE: f64 = 0.02;

/// What an order that takes liquidity would get.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Walk {
    /// Coins filled, and what was left when the book ran out.
    pub filled: f64,
    pub left: f64,
    /// Average price paid, and the last (worst) price touched.
    pub avg: f64,
    pub worst: f64,
    /// Price levels used.
    pub levels: usize,
}

impl Book {
    pub fn apply(&mut self, e: &Event) {
        match e {
            Event::Book { t, bids, asks } => {
                self.t = *t;
                self.bids = bids.iter().filter(|x| x.1 > 0.0 && x.0 > 0.0).map(|x| (key(x.0), x.1)).collect();
                self.asks = asks.iter().filter(|x| x.1 > 0.0 && x.0 > 0.0).map(|x| (key(x.0), x.1)).collect();
            }
            Event::Level { t, side, price, size } => {
                self.t = *t;
                let m = if *side > 0 { &mut self.bids } else { &mut self.asks };
                if *size > 0.0 && *price > 0.0 { m.insert(key(*price), *size); } else { m.remove(&key(*price)); }
            }
            Event::Trade { t, .. } => self.t = *t,
        }
    }
    pub fn bid(&self) -> Option<(f64, f64)> { self.bids.iter().next_back().map(|(k, s)| (f64::from_bits(*k), *s)) }
    pub fn ask(&self) -> Option<(f64, f64)> { self.asks.iter().next().map(|(k, s)| (f64::from_bits(*k), *s)) }
    pub fn mid(&self) -> Option<f64> { Some((self.bid()?.0 + self.ask()?.0) / 2.0) }
    /// The middle where it is a price: both sides there, not crossed, and no further apart than [`WIDE`].
    pub fn middle(&self) -> Option<f64> { if self.crossed() || self.spread()? > WIDE { None } else { self.mid() } }
    /// The spread as a share of the mid price.
    pub fn spread(&self) -> Option<f64> { let (b, a) = (self.bid()?.0, self.ask()?.0); Some((a - b) / ((a + b) / 2.0)) }
    /// The best `n` levels: bids from the highest down, asks from the lowest up.
    pub fn bids(&self, n: usize) -> Vec<(f64, f64)> { self.bids.iter().rev().take(n).map(|(k, s)| (f64::from_bits(*k), *s)).collect() }
    pub fn asks(&self, n: usize) -> Vec<(f64, f64)> { self.asks.iter().take(n).map(|(k, s)| (f64::from_bits(*k), *s)).collect() }
    pub fn is_empty(&self) -> bool { self.bids.is_empty() || self.asks.is_empty() }
    /// One side from the best price out, without copying it: `side` 1 is the bids (highest first), -1 the asks
    /// (lowest first).
    pub fn side(&self, side: i8) -> Box<dyn Iterator<Item = (f64, f64)> + '_> {
        if side > 0 { Box::new(self.bids.iter().rev().map(|(k, s)| (f64::from_bits(*k), *s))) } else { Box::new(self.asks.iter().map(|(k, s)| (f64::from_bits(*k), *s))) }
    }
    /// A book whose best bid is at or above its best ask is broken (a missed message): do not price on it.
    pub fn crossed(&self) -> bool { matches!((self.bid(), self.ask()), (Some(b), Some(a)) if b.0 >= a.0) }

    /// Take `coins` from the book right now: `side` 1 buys from the asks, -1 sells into the bids.
    pub fn walk(&self, side: i8, coins: f64) -> Walk {
        let (mut left, mut cost, mut worst, mut levels) = (coins.max(0.0), 0.0, f64::NAN, 0);
        let mut take = |p: f64, s: f64| -> bool {
            if left <= 0.0 { return false; }
            let q = s.min(left);
            cost += q * p;
            left -= q;
            worst = p;
            levels += 1;
            left > 0.0
        };
        if side > 0 { for (k, s) in self.asks.iter() { if !take(f64::from_bits(*k), *s) { break; } } } else { for (k, s) in self.bids.iter().rev() { if !take(f64::from_bits(*k), *s) { break; } } }
        let filled = coins.max(0.0) - left;
        Walk { filled, left, avg: if filled > 0.0 { cost / filled } else { f64::NAN }, worst, levels }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_round_trip() {
        let ev = vec![
            Event::Book { t: 1_000, bids: vec![(99.0, 2.0), (98.5, 5.0)], asks: vec![(100.0, 1.0), (100.5, 4.0)] },
            Event::Level { t: 1_010, side: 1, price: 99.5, size: 3.0 },
            Event::Trade { t: 1_010, price: 100.0, size: 0.4, side: 1, hidden: false },
            Event::Level { t: 1_250, side: -1, price: 100.0, size: 0.0 },
            Event::Trade { t: 90_000_000, price: 99.5, size: 1.5, side: -1, hidden: false },
            Event::Trade { t: 90_000_000, price: 99.7, size: 2.5, side: 1, hidden: true },
            Event::Trade { t: 90_000_001, price: 99.6, size: 3.5, side: -1, hidden: true },
        ];
        assert_eq!(decode(&encode(&ev, 1_000), 1_000).unwrap(), ev);
        // an ordinary trade is the byte it always was, so a recording without a hidden one is the same file as before
        let tag = |side: i8, hidden: bool| encode(&[Event::Trade { t: 5, price: 1.0, size: 1.0, side, hidden }], 5)[0];
        assert_eq!([tag(1, false), tag(-1, false), tag(1, true), tag(-1, true)], [3, 4, 5, 6]);
        assert!(decode(&encode(&ev, 1_000)[..7], 1_000).is_err());
    }

    #[test]
    fn book_applies_and_walks() {
        let mut b = Book::default();
        b.apply(&Event::Book { t: 1, bids: vec![(99.0, 2.0), (98.0, 5.0)], asks: vec![(100.0, 1.0), (101.0, 4.0)] });
        assert_eq!((b.bid(), b.ask()), (Some((99.0, 2.0)), Some((100.0, 1.0))));
        b.apply(&Event::Level { t: 2, side: 1, price: 99.5, size: 3.0 });
        b.apply(&Event::Level { t: 3, side: -1, price: 100.0, size: 0.0 });
        assert_eq!((b.bid(), b.ask()), (Some((99.5, 3.0)), Some((101.0, 4.0))));
        // buy 2 coins: all at 101
        assert_eq!(b.walk(1, 2.0), Walk { filled: 2.0, left: 0.0, avg: 101.0, worst: 101.0, levels: 1 });
        // sell 4 coins: 3 at 99.5, 1 at 99
        let w = b.walk(-1, 4.0);
        assert_eq!((w.filled, w.worst, w.levels), (4.0, 99.0, 2));
        assert!((w.avg - (3.0 * 99.5 + 99.0) / 4.0).abs() < 1e-12);
        // more than the book holds
        let w = b.walk(1, 10.0);
        assert_eq!((w.filled, w.left), (4.0, 6.0));
        assert!(!b.crossed());
    }
}
