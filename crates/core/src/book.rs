//! The nine indicators that read the order book.
//!
//! They do not run on candles: they look at a recorded book (`tape`) at even steps of a stretch of time, a few
//! looks a second. [`look`] makes every series in one pass over the events; [`plots`] says how each indicator is
//! drawn. The heat map itself (every resting order over time) is the grid of `truefill-fill`'s `stage`.
//!
//! Formulas are the design kit's (`indbook.js`): "near" means within some bps of the mid price.

use crate::plot::{ar, hs, lnc, Plot};
use crate::tape::{Book, Event};

/// The numbers of the indicators that have one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Set {
    /// Walls: how far from the mid price a wall is looked for, in bps.
    pub walls_bps: f64,
    /// Imbalance: how far from the mid price orders count, in bps.
    pub imb_bps: f64,
    /// Depth: the same for depth.
    pub depth_bps: f64,
    /// Cost of an order: its size in USD.
    pub cost_usd: f64,
    /// Trade bubbles: the smallest trade shown, in coins.
    pub bubble_min: f64,
}

impl Default for Set {
    fn default() -> Self { Set { walls_bps: 10.0, imb_bps: 5.0, depth_bps: 10.0, cost_usd: 100_000.0, bubble_min: 5.0 } }
}

/// Every series, one value a look. NaN where the book is not known (before the first whole book, or crossed).
#[derive(Clone, Debug, Default)]
pub struct Looked {
    pub t: Vec<i64>,
    pub mid: Vec<f64>,
    /// Ask minus bid, in bps of the mid price.
    pub spread: Vec<f64>,
    /// Share of the coins resting near the price that are bids, in percent. Over 50: more buyers wait.
    pub imbalance: Vec<f64>,
    /// USD resting near the price on each side.
    pub depth_bid: Vec<f64>,
    pub depth_ask: Vec<f64>,
    /// The touch prices weighted by the size on the other side, against the mid price, in bps.
    pub micro: Vec<f64>,
    /// Coins bought by takers minus coins sold by takers, added up from the start of the stretch.
    pub delta: Vec<f64>,
    /// What a market order of `cost_usd` loses against the mid price, in bps. NaN when the book is too thin.
    pub cost_buy: Vec<f64>,
    pub cost_sell: Vec<f64>,
    /// The price of the biggest resting order near the price, each side.
    pub wall_bid: Vec<f64>,
    pub wall_ask: Vec<f64>,
    /// Public trades at or above the smallest size: time, price, coins, taker's side.
    pub bubbles: Vec<(i64, f64, f64, i8)>,
    /// All public trades in the stretch.
    pub trades: usize,
}

/// Coins resting within `within` (a price distance) of `mid` on one side, and the price of the biggest level there.
fn near(book: &Book, side: i8, mid: f64, within: f64) -> (f64, f64) {
    let (mut sum, mut big, mut at) = (0.0, 0.0, f64::NAN);
    for (p, s) in book.side(side) {
        if (p - mid).abs() > within { break; }
        sum += s;
        if s > big { big = s; at = p; }
    }
    (sum, at)
}

/// What an order of `usd` loses against `mid`, in bps (`side` 1 buys from the asks).
fn cost(book: &Book, side: i8, mid: f64, usd: f64) -> f64 {
    let (mut left, mut pay, mut coins) = (usd, 0.0, 0.0);
    for (p, s) in book.side(-side) {
        let u = left.min(s * p);
        pay += u;
        coins += u / p;
        left -= u;
        if left <= 0.0 { break; }
    }
    // a dollar left over is rounding; more means the book ran out
    if left > 1.0 || coins <= 0.0 { f64::NAN } else { side as f64 * (pay / coins / mid - 1.0) * 1e4 }
}

/// Look at the book `cols` times from `t0` to `t1` (the first look at `t0`, the last at `t1`). `events` must hold
/// the whole book at or before `t0` (a recording read from its nearest whole book does).
pub fn look(events: &[Event], t0: i64, t1: i64, cols: usize, set: &Set) -> Looked {
    let cols = cols.max(2);
    let mut o = Looked::default();
    let (mut book, mut whole, mut i, mut delta) = (Book::default(), false, 0usize, 0.0);
    let nan = f64::NAN;
    for c in 0..cols {
        let tc = t0 + ((t1 - t0) as f64 * c as f64 / (cols - 1) as f64).round() as i64;
        while i < events.len() && events[i].t() <= tc {
            let e = &events[i];
            match e {
                Event::Book { .. } => whole = true,
                Event::Trade { t, price, size, side, .. } if *t >= t0 => {
                    delta += *size * *side as f64;
                    o.trades += 1;
                    if *size >= set.bubble_min { o.bubbles.push((*t, *price, *size, *side)); }
                }
                _ => {}
            }
            book.apply(e);
            i += 1;
        }
        o.t.push(tc);
        o.delta.push(delta);
        let known = whole && !book.is_empty() && !book.crossed();
        let (Some(bid), Some(ask), true) = (book.bid(), book.ask(), known) else {
            for v in [&mut o.mid, &mut o.spread, &mut o.imbalance, &mut o.depth_bid, &mut o.depth_ask, &mut o.micro, &mut o.cost_buy, &mut o.cost_sell, &mut o.wall_bid, &mut o.wall_ask] { v.push(nan); }
            continue;
        };
        let mid = (bid.0 + ask.0) / 2.0;
        o.mid.push(mid);
        o.spread.push((ask.0 - bid.0) / mid * 1e4);
        let (a, b) = (near(&book, -1, mid, mid * set.imb_bps / 1e4).0, near(&book, 1, mid, mid * set.imb_bps / 1e4).0);
        o.imbalance.push(if a + b > 0.0 { 100.0 * b / (a + b) } else { 50.0 });
        let e = mid * set.depth_bps / 1e4;
        o.depth_bid.push(near(&book, 1, mid, e).0 * mid);
        o.depth_ask.push(near(&book, -1, mid, e).0 * mid);
        o.micro.push(if ask.1 + bid.1 > 0.0 { ((bid.0 * ask.1 + ask.0 * bid.1) / (ask.1 + bid.1) / mid - 1.0) * 1e4 } else { 0.0 });
        o.cost_buy.push(cost(&book, 1, mid, set.cost_usd));
        o.cost_sell.push(cost(&book, -1, mid, set.cost_usd));
        let e = mid * set.walls_bps / 1e4;
        o.wall_bid.push(near(&book, 1, mid, e).1);
        o.wall_ask.push(near(&book, -1, mid, e).1);
    }
    o
}

/// The nine, in the order of the wall: id, name, what it says, the unit of its value.
pub const LIST: [(&str, &str, &str, &str); 9] = [
    ("heat", "Book heatmap", "Every resting order over time. Bright lines are big orders.", ""),
    ("walls", "Walls", "The biggest order on each side, close to price.", ""),
    ("bub", "Trade bubbles", "Market orders of 5 coins or more, as circles sized by amount.", ""),
    ("spr", "Spread", "What it costs to cross from bid to ask.", " bps"),
    ("imb", "Imbalance", "Over 50, more buyers are waiting than sellers.", "%"),
    ("dep", "Depth", "Dollars resting on each side near price.", ""),
    ("mic", "Microprice", "Where price wants to go, from the sizes at the top.", " bps"),
    ("tdel", "Live delta", "Market buys minus market sells, trade by trade.", ""),
    ("cost", "Cost of an order", "What a market order of this size would lose.", " bps"),
];

/// The number in an indicator's name ("Walls 10"), for the five that have one.
pub fn number(id: &str, set: &Set) -> Option<f64> {
    match id { "walls" => Some(set.walls_bps), "bub" => Some(set.bubble_min), "imb" => Some(set.imb_bps), "dep" => Some(set.depth_bps), "cost" => Some(set.cost_usd / 1000.0), _ => None }
}

/// An indicator's name with its number.
pub fn label(id: &str, set: &Set) -> String {
    let name = LIST.iter().find(|x| x.0 == id).map(|x| x.1).unwrap_or(id);
    match number(id, set) { Some(x) if x == x.round() => format!("{name} {x:.0}"), Some(x) => format!("{name} {x}"), None => name.to_string() }
}

/// How one of the nine is drawn from the looks. `heat`, `walls` and `bub` sit on the price (over the heat map);
/// the others have a pane of their own.
pub fn plots(id: &str, o: &Looked) -> Vec<Plot> {
    match id {
        "walls" => vec![lnc(o.wall_ask.clone(), "d", 2.2).step(), lnc(o.wall_bid.clone(), "u", 2.2).step()],
        "spr" => vec![ar(o.spread.clone()).c("v")],
        "imb" => vec![ar(o.imbalance.clone()).c("ud").base(50.0)],
        "dep" => vec![lnc(o.depth_bid.clone(), "u", 1.8), lnc(o.depth_ask.clone(), "d", 1.8)],
        "mic" => vec![hs(o.micro.clone())],
        "tdel" => vec![ar(o.delta.clone()).c("ud").base(0.0)],
        "cost" => vec![lnc(o.cost_buy.clone(), "u", 1.8), lnc(o.cost_sell.clone(), "d", 1.8)],
        _ => Vec::new(),
    }
}

/// The figure a tile shows for one of the nine (its latest known value), and which way it leans: 1 up, -1 down,
/// 0 neither.
pub fn value(id: &str, o: &Looked) -> (Option<f64>, i8) {
    let last = |v: &[f64]| v.iter().rev().copied().find(|x| x.is_finite());
    let lean = |x: Option<f64>, mid: f64| x.map(|v| if v > mid { 1 } else if v < mid { -1 } else { 0 }).unwrap_or(0);
    match id {
        "heat" => (last(&o.mid), 0),
        "walls" => (last(&o.wall_ask), 0),
        "bub" => (Some(o.bubbles.len() as f64), 0),
        "spr" => (last(&o.spread), 0),
        "imb" => { let v = last(&o.imbalance); (v, lean(v, 50.0)) }
        "dep" => { let (b, a) = (last(&o.depth_bid), last(&o.depth_ask)); (b, match (b, a) { (Some(b), Some(a)) => lean(Some(b), a), _ => 0 }) }
        "mic" => { let v = last(&o.micro); (v, lean(v, 0.0)) }
        "tdel" => { let v = last(&o.delta); (v, lean(v, 0.0)) }
        "cost" => (last(&o.cost_buy), 0),
        _ => (None, 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(t: i64) -> Event {
        // mid 100: bids 99.99 (10), 99.95 (40), 99.5 (500); asks 100.01 (30), 100.05 (20), 100.5 (500)
        Event::Book { t, bids: vec![(99.99, 10.0), (99.95, 40.0), (99.5, 500.0)], asks: vec![(100.01, 30.0), (100.05, 20.0), (100.5, 500.0)] }
    }

    #[test]
    fn the_series_by_hand() {
        let ev = vec![book(0), Event::Trade { t: 500, price: 100.01, size: 7.0, side: 1, hidden: false }, Event::Trade { t: 600, price: 99.99, size: 2.0, side: -1, hidden: false }, Event::Level { t: 900, side: -1, price: 100.01, size: 0.0 }];
        let o = look(&ev, 0, 1000, 3, &Set { walls_bps: 10.0, imb_bps: 5.0, depth_bps: 10.0, cost_usd: 4_000.0, bubble_min: 5.0 });
        assert_eq!(o.t, vec![0, 500, 1000]);
        let near_eq = |a: f64, b: f64| (a - b).abs() < 1e-9;
        // first look: spread 0.02 on 100 = 2 bps
        assert!(near_eq(o.mid[0], 100.0) && near_eq(o.spread[0], 2.0));
        // within 5 bps (0.05): bids 10 + 40, asks 30 + 20: half each
        assert!(near_eq(o.imbalance[0], 50.0));
        // within 10 bps (0.10): the same levels, in USD at the mid
        assert!(near_eq(o.depth_bid[0], 5_000.0) && near_eq(o.depth_ask[0], 5_000.0));
        // microprice: (99.99 * 30 + 100.01 * 10) / 40 = 99.995, half a bps under the mid
        assert!(near_eq(o.micro[0], -0.5));
        // buying 4,000 USD: 30 coins at 100.01 (3,000.3) then 999.7 USD at 100.05
        let coins = 30.0 + 999.7 / 100.05;
        assert!(near_eq(o.cost_buy[0], (4_000.0 / coins / 100.0 - 1.0) * 1e4));
        // the biggest order within 10 bps: 40 at 99.95, 30 at 100.01
        assert!(near_eq(o.wall_bid[0], 99.95) && near_eq(o.wall_ask[0], 100.01));
        // trades: +7 at 500, -2 at 600; one bubble (7 >= 5)
        assert_eq!(o.delta, vec![0.0, 7.0, 5.0]);
        assert_eq!((o.trades, o.bubbles.len()), (2, 1));
        // the best ask left at 900: the last look sees 100.05 as the touch
        assert!(near_eq(o.mid[2], (99.99 + 100.05) / 2.0));
        assert_eq!(value("tdel", &o), (Some(5.0), 1));
        assert_eq!(plots("dep", &o).len(), 2);
        assert_eq!((label("walls", &Set::default()), label("cost", &Set::default()), label("spr", &Set::default())), ("Walls 10".to_string(), "Cost of an order 100".to_string(), "Spread".to_string()));
    }

    #[test]
    fn nothing_is_said_before_the_first_whole_book() {
        let ev = vec![Event::Level { t: 0, side: 1, price: 99.0, size: 1.0 }, Event::Level { t: 0, side: -1, price: 101.0, size: 1.0 }, book(600)];
        let o = look(&ev, 0, 1000, 3, &Set::default());
        assert!(o.mid[0].is_nan() && o.mid[1].is_nan() && o.mid[2] == 100.0);
        // an order bigger than the book has no cost
        let thin = look(&[book(0)], 0, 10, 2, &Set { cost_usd: 1e9, ..Set::default() });
        assert!(thin.cost_buy[0].is_nan());
    }
}
