//! Two tests of one market, trade by trade (#952): the list another tester wrote and a saved test of Truefill.
//!
//! The same = opened on the same bar, on the same side. The prices may differ a little: the two venues do. The figure is how
//! many are the same from the start. After the first that differs the two hold different positions, so what follows is shown
//! and not judged. Nothing here says why: each side's part in a bar is told as it was (`Did`).
//!
//! An export carries the chart's own clock. Seven hours off, the very first trade "differs" and people look for the fault in
//! their bot. So the clock is looked at first: every trade off by the same time (`Clock::Off`), none on the same bar
//! (`Clock::None`), or an hour off from some day on, which is what summer time does to a file (`turned`).

use std::collections::HashSet;

use truefill_core::engine::Trade;

use super::source::{CLOCKS, LEAST};
use super::MINUTE;

const HOUR: i64 = 60 * MINUTE;
/// Of fewer trades than `LEAST` all have to fall on the same bars under another clock, and at least this many.
const FEW: usize = 3;
/// How many trades after the first that differs are asked whether they are all an hour off.
const NEXT: usize = 16;

/// The bars of Truefill's test: where the first one starts, and how long each is.
#[derive(Clone, Copy, Debug)]
pub struct Grid { pub start: i64, pub bar: i64 }

impl Grid {
    fn floor(&self, t: i64) -> i64 { t - (t - self.start).rem_euclid(self.bar) }
    fn on(&self, t: i64) -> bool { (t - self.start).rem_euclid(self.bar) == 0 }
}

/// What one side opened on one bar: the rows of a position closed in parts, or opened in parts on one bar, are one.
#[derive(Clone, Debug, PartialEq)]
pub struct Move { pub t: i64, pub side: i8, pub price: f64, pub q: f64, pub end: i64, pub why: String, pub net: f64, pub fee: f64, pub fund: f64 }

/// The moves of a list, oldest first, `by` ms earlier than written. `whole`: its times are moments, so each is taken to its bar.
pub fn moves(trades: &[Trade], by: i64, grid: Grid, whole: bool) -> Vec<Move> {
    let mut out: Vec<Move> = Vec::with_capacity(trades.len());
    let mut trades: Vec<&Trade> = trades.iter().collect();
    trades.sort_by_key(|t| t.t_in);
    for t in trades {
        let (at, end) = (t.t_in - by, t.t_out - by);
        let at = if whole { grid.floor(at) } else { at };
        match out.iter_mut().rev().take_while(|m| m.t == at).find(|m| m.side == t.side) {
            Some(m) => {
                m.price = (m.price * m.q + t.inp * t.q) / (m.q + t.q);
                (m.q, m.net, m.fee, m.fund) = (m.q + t.q, m.net + t.net, m.fee + t.fee, m.fund + t.fund);
                if end >= m.end { (m.end, m.why) = (end, t.why.clone()); }
            }
            None => out.push(Move { t: at, side: t.side, price: t.inp, q: t.q, end, why: t.why.clone(), net: t.net, fee: t.fee, fund: t.fund }),
        }
    }
    out
}

/// What the list's times could be off by: another clock than the one it was read on (`zone`, minutes ahead of UTC), or one bar,
/// when it names the bar before the one its order filled on. The nearest first.
fn tries(zone: i64, bar: i64) -> Vec<i64> {
    let mut v: Vec<i64> = CLOCKS.iter().map(|z| (z - zone) * MINUTE).chain([bar, -bar]).filter(|s| *s != 0).collect();
    v.sort_by_key(|s| (s.abs(), -s));
    v.dedup();
    v
}

/// Whether the list's trades can stand on the test's bars at all, on some clock. A list that changes to summer time stands on
/// them on two clocks, an hour apart.
pub fn stands(trades: &[Trade], grid: Grid, zone: i64) -> bool {
    std::iter::once(0).chain(tries(zone, grid.bar)).any(|by| trades.iter().filter(|t| grid.on(t.t_in - by) || grid.on(t.t_in - by - HOUR)).count() * 10 >= trades.len() * 9)
}

/// The days both know: from the list's first trade or the test's first bar, whichever is later, to the earlier of their ends.
/// A list does not say when its test began. What lies outside is counted and not compared.
pub fn stretch(a: &[Move], test: (i64, i64)) -> (i64, i64) {
    (a.first().map_or(test.0, |m| m.t.max(test.0)), a.iter().map(|m| m.end.max(m.t)).max().map_or(test.1, |t| t.min(test.1)))
}
fn inside(v: &[Move], (from, to): (i64, i64)) -> &[Move] {
    let i = v.partition_point(|m| m.t < from);
    // no day in common: nothing, wherever the two ends lie
    &v[i..v.partition_point(|m| m.t <= to).max(i)]
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Clock {
    /// Trades fall on the same bars as they are read.
    Fits,
    /// They do when every one is taken this many ms earlier.
    Off(i64),
    /// None falls on the same bar, and no clock changes that.
    None,
}

/// Look at the clock before the bot. Another one is named only when it fits far better than this one and than any third.
pub fn clock(trades: &[Trade], b: &[Move], test: (i64, i64), grid: Grid, whole: bool, zone: i64) -> Clock {
    let has: HashSet<(i64, i8)> = b.iter().map(|m| (m.t, m.side)).collect();
    // how many fall on the same bar and side, and how many could
    let fit = |by: i64| {
        let a = moves(trades, by, grid, whole);
        let days = stretch(&a, test);
        (inside(&a, days).iter().filter(|m| has.contains(&(m.t, m.side))).count(), inside(&a, days).len().min(inside(b, days).len()))
    };
    let now = fit(0).0;
    let all: Vec<(i64, usize, usize)> = tries(zone, grid.bar).into_iter().map(|by| { let (n, of) = fit(by); (by, n, of) }).collect();
    // of two that fit alike the first, which is the nearer
    if let Some(&(by, n, of)) = all.iter().rev().max_by_key(|x| x.1) {
        let enough = if of < LEAST { of >= FEW && n == of } else { n >= LEAST && n * 4 >= of };
        // moments are taken to their bars, so a clock less than a bar away fits nearly as well and says the same
        let others = all.iter().filter(|x| x.0 != by && !(whole && (x.0 - by).abs() < grid.bar)).map(|x| x.1).max().unwrap_or(0);
        if enough && now * 2 <= n && others * 2 <= n { return Clock::Off(by); }
    }
    if now == 0 { Clock::None } else { Clock::Fits }
}

/// From the bar `at` on, nearly every trade of the list is off by one hour: the ms to take it earlier by.
pub fn turned(a: &[Move], b: &[Move], at: i64, last: i64) -> Option<i64> {
    let has: HashSet<(i64, i8)> = b.iter().map(|m| (m.t, m.side)).collect();
    let next: Vec<&Move> = a.iter().filter(|m| m.t >= at && m.t <= last).take(NEXT).collect();
    let n = |by: i64| next.iter().filter(|m| has.contains(&(m.t - by, m.side))).count();
    if next.len() < LEAST { return None; }
    [HOUR, -HOUR].into_iter().find(|by| n(*by) * 100 >= next.len() * 90 && n(0) * 2 <= n(*by))
}

/// What one side did on a bar.
#[derive(Clone, Debug, PartialEq)]
pub enum Did {
    Opened(Move),
    /// It closed what it held, and opened nothing.
    Closed { side: i8, why: String },
    Held { side: i8, since: i64 },
    Nothing,
}

/// `next`: when each side opened again after this bar.
#[derive(Clone, Debug, PartialEq)]
pub struct Row { pub t: i64, pub same: bool, pub a: Did, pub b: Did, pub next: (Option<i64>, Option<i64>) }

#[derive(Clone, Debug, PartialEq)]
pub struct Beside {
    pub from: i64,
    pub to: i64,
    /// How many are the same from the start, and how many of those closed on another bar.
    pub same: usize,
    pub closed: usize,
    /// The first row that differs.
    pub first: Option<usize>,
    pub rows: Vec<Row>,
    /// Trades of each side outside the days both know.
    pub left: (usize, usize),
}

fn did(all: &[Move], t: i64, grid: Grid) -> Did {
    let before = &all[..all.partition_point(|m| m.t < t)];
    let bar = grid.floor(t);
    // a few back: a list can hold several at once
    let mut near = before.iter().rev().take(8);
    if let Some(m) = near.clone().find(|m| grid.floor(m.end) > bar) { return Did::Held { side: m.side, since: m.t }; }
    near.find(|m| grid.floor(m.end) == bar).map_or(Did::Nothing, |m| Did::Closed { side: m.side, why: m.why.clone() })
}

/// Lay the two lists beside each other, bar by bar. `a` = the list, `b` = Truefill's test, `test` = its first and last bar.
pub fn beside(a: &[Move], b: &[Move], test: (i64, i64), grid: Grid) -> Beside {
    let days = stretch(a, test);
    let (x, y) = (inside(a, days), inside(b, days));
    let mut out = Beside { from: days.0, to: days.1, same: 0, closed: 0, first: None, rows: Vec::new(), left: (a.len() - x.len(), b.len() - y.len()) };
    let after = |v: &[Move], t: i64| v.get(v.partition_point(|m| m.t <= t)).map(|m| m.t);
    let (mut i, mut j) = (0, 0);
    while i < x.len() || j < y.len() {
        let t = x.get(i).map_or(i64::MAX, |m| m.t).min(y.get(j).map_or(i64::MAX, |m| m.t));
        let mine: Vec<&Move> = x[i..].iter().take_while(|m| m.t == t).collect();
        let mut theirs: Vec<&Move> = y[j..].iter().take_while(|m| m.t == t).collect();
        (i, j) = (i + mine.len(), j + theirs.len());
        // the same side first, then what is left against what is left
        let mut pairs: Vec<(Option<&Move>, Option<&Move>)> = Vec::new();
        let mut odd: Vec<&Move> = Vec::new();
        for m in mine { match theirs.iter().position(|n| n.side == m.side) { Some(k) => pairs.push((Some(m), Some(theirs.remove(k)))), None => odd.push(m) } }
        for k in 0..odd.len().max(theirs.len()) { pairs.push((odd.get(k).copied(), theirs.get(k).copied())); }
        for (m, n) in pairs {
            let same = matches!((m, n), (Some(m), Some(n)) if m.side == n.side);
            if !same && out.first.is_none() { out.first = Some(out.rows.len()); }
            if let (true, None, Some(m), Some(n)) = (same, out.first, m, n) {
                out.same += 1;
                // where a test ends, both are closed by that and not by the bot
                if m.why != "End" && n.why != "End" && grid.floor(m.end) != grid.floor(n.end) { out.closed += 1; }
            }
            let part = |m: Option<&Move>, all: &[Move]| m.map_or_else(|| did(all, t, grid), |m| Did::Opened(m.clone()));
            out.rows.push(Row { t, same, a: part(m, a), b: part(n, b), next: (after(a, t), after(b, t)) });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: i64 = 1_796_083_200_000; // 2026-12-01 00:00 UTC
    const H1: Grid = Grid { start: T0, bar: HOUR };
    const TEST: (i64, i64) = (T0, T0 + 2000 * HOUR);

    /// A made-up trade: the hour it opens and closes, its side.
    fn tr(i: i64, j: i64, side: i8) -> Trade {
        Trade { side, i: 0, j: 0, t_in: T0 + i * HOUR, t_out: T0 + j * HOUR, inp: 100.0 + i as f64 / 100.0, out: 101.0, q: 2.0, why: "Close".into(), gross: 0.0, fee: 0.1, fund: 0.0, net: 1.0, stop: None, take: None }
    }
    /// `n` made-up trades that no step of hours repeats: the gap changes with each.
    fn list(n: usize) -> Vec<Trade> {
        let (mut at, mut x) = (5i64, 7u64);
        (0..n).map(|_| { x = x * 48_271 % 2_147_483_647; let t = tr(at, at + 2, if x % 5 < 2 { -1 } else { 1 }); at += 3 + (x / 7 % 19) as i64; t }).collect()
    }
    fn on(v: &[Trade], by: i64) -> Vec<Trade> { v.iter().cloned().map(|mut t| { t.t_in += by; t.t_out += by; t }).collect() }
    fn mv(v: &[Trade]) -> Vec<Move> { moves(v, 0, H1, false) }
    fn both(a: &[Trade], b: &[Trade]) -> Beside { beside(&mv(a), &mv(b), TEST, H1) }

    #[test]
    fn the_same_bar_and_the_same_side_and_nothing_about_the_price() {
        let a = list(41);
        let mut b = a.clone();
        for t in &mut b { t.inp *= 1.0004; t.net -= 0.3; }
        let x = both(&a, &b);
        assert_eq!((x.same, x.closed, x.first, x.left, x.rows.len()), (41, 0, None, (0, 0), 41));
        assert!(x.rows.iter().all(|r| r.same));
        // the other side on the same bar is another trade
        b[10].side = -b[10].side;
        let x = both(&a, &b);
        assert_eq!((x.same, x.first), (10, Some(10)));
        assert!(matches!((&x.rows[10].a, &x.rows[10].b), (Did::Opened(m), Did::Opened(n)) if m.side == -n.side && m.t == n.t));
        assert!(x.rows[11].same, "what follows is shown as it is");
        // one that closed on another bar is still the same, and is counted
        let mut b = a.clone();
        b[3].t_out += HOUR; b[40].t_out += HOUR; b[40].why = "End".into();
        assert_eq!((both(&a, &b).same, both(&a, &b).closed), (41, 1));
    }

    #[test]
    fn the_first_bar_that_differs_says_what_each_side_did() {
        // the list goes long at 14:00, the test only at 21:00
        let a = [tr(1, 3, 1), tr(5, 8, -1), tr(14, 19, 1), tr(30, 33, 1)];
        let b = [tr(1, 3, 1), tr(5, 8, -1), tr(21, 24, 1), tr(30, 33, 1)];
        let x = both(&a, &b);
        let r = &x.rows[x.first.unwrap()];
        assert_eq!((x.same, r.t, &r.b, r.next), (2, T0 + 14 * HOUR, &Did::Nothing, (Some(T0 + 30 * HOUR), Some(T0 + 21 * HOUR))));
        // it still held the one before
        let b = [tr(1, 3, 1), tr(5, 16, -1), tr(30, 33, 1)];
        let x = both(&a, &b);
        assert_eq!((x.same, x.closed, &x.rows[2].b), (2, 1, &Did::Held { side: -1, since: T0 + 5 * HOUR }));
        // it closed on that very bar and opened nothing, and so did nothing after
        let b = [tr(1, 3, 1), tr(5, 14, -1)];
        let r = both(&a, &b).rows[2].clone();
        assert_eq!((r.b, r.next.1), (Did::Closed { side: -1, why: "Close".into() }, None));
    }

    #[test]
    fn a_position_in_parts_is_one_trade() {
        // closed in two goes, and opened in two orders on one bar
        let a = [tr(1, 3, 1), tr(1, 6, 1), tr(9, 12, -1)];
        let b = [tr(1, 6, 1), tr(9, 12, -1)];
        let x = both(&a, &b);
        assert_eq!((x.same, x.first, x.closed), (2, None, 0));
        let m = &mv(&a)[0];
        assert_eq!((m.q, m.net, m.fee, m.end), (4.0, 2.0, 0.2, T0 + 6 * HOUR));
        // both sides on one bar, written in another order
        let (a, b) = ([tr(1, 1, 1), tr(1, 2, -1), tr(5, 6, 1)], [tr(1, 2, -1), tr(1, 1, 1), tr(5, 6, 1)]);
        assert_eq!((both(&a, &b).same, both(&a, &b).first), (3, None));
    }

    #[test]
    fn only_the_days_both_know_are_compared() {
        let all = list(60);
        // the test began at trade 20 and the list ends with trade 49
        let x = beside(&mv(&all[..50]), &mv(&all[20..]), (all[20].t_in, TEST.1), H1);
        assert_eq!((x.same, x.first, x.left), (30, None, (20, 10)));
        // a file that begins later than the test does not say why: the test's trades before it are left out, and counted
        assert_eq!((both(&all[5..], &all).same, both(&all[5..], &all).left), (55, (0, 5)));
        // no day in common
        let x = beside(&mv(&all), &mv(&all), (T0 + 5000 * HOUR, T0 + 6000 * HOUR), H1);
        assert_eq!((x.same, x.rows.len(), x.left), (0, 0, (60, 60)));
    }

    #[test]
    fn another_clock_is_named_before_the_first_trade_is() {
        let b = list(90);
        for hours in [7, -5, 1, -1, 10] {
            assert_eq!(clock(&on(&b, hours * HOUR), &mv(&b), TEST, H1, false, 0), Clock::Off(hours * HOUR), "{hours}");
            // read on a wrong clock already: what is named is how far off it still is
            assert_eq!(clock(&on(&b, hours * HOUR), &mv(&b), TEST, H1, false, 120), Clock::Off(hours * HOUR), "{hours}");
        }
        // India is half an hour off the bars
        assert_eq!(clock(&on(&b, 330 * MINUTE), &mv(&b), TEST, H1, false, 0), Clock::Off(330 * MINUTE));
        // the bots part after 30 trades: the clock is still the first thing to name
        let mut a = on(&b, 7 * HOUR);
        for (k, t) in a.iter_mut().enumerate().skip(30) { if k % 2 == 0 { t.side = -t.side; } }
        assert_eq!(clock(&a, &mv(&b), TEST, H1, false, 0), Clock::Off(7 * HOUR));
        // a short list has to fit whole
        assert_eq!(clock(&on(&b[..4], 7 * HOUR), &mv(&b[..4]), TEST, H1, false, 0), Clock::Off(7 * HOUR));
        assert_eq!(clock(&on(&b[..2], 7 * HOUR), &mv(&b[..2]), TEST, H1, false, 0), Clock::None);
    }

    #[test]
    fn a_clock_that_is_right_is_not_blamed() {
        let b = list(90);
        assert_eq!(clock(&b, &mv(&b), TEST, H1, false, 0), Clock::Fits);
        // two bots that part after 12 trades and never meet again
        let mut a = b.clone();
        for (k, t) in a.iter_mut().enumerate().skip(12) { let by = (1 + k as i64 % 5) * HOUR; t.t_in += by; t.t_out += by; }
        assert_eq!(clock(&a, &mv(&b), TEST, H1, false, 0), Clock::Fits);
        assert_eq!(both(&a, &b).same, 12);
        // no bar in common, and every trade off by another time: no clock is made up
        let mut a = b.clone();
        for (k, t) in a.iter_mut().enumerate() { let by = (20 + k as i64 * 7 % 11) * HOUR; t.t_in += by; t.t_out += by; t.side = if k % 2 == 0 { 1 } else { -1 }; }
        let c = clock(&a, &mv(&b), TEST, H1, false, 0);
        assert!(matches!(c, Clock::None | Clock::Fits), "{c:?}");
        // a bot that trades every bar fits every clock alike
        let every: Vec<Trade> = (0..300).map(|k| tr(k, k + 1, 1)).collect();
        assert_eq!(clock(&on(&every, 7 * HOUR), &mv(&every), TEST, H1, false, 0), Clock::Fits);
    }

    #[test]
    fn times_that_are_moments_are_taken_to_their_bar() {
        let b = list(40);
        let a: Vec<Trade> = b.iter().enumerate().map(|(k, t)| { let mut t = t.clone(); t.t_in += 7_000 + k as i64 * 61_000; t }).collect();
        assert_eq!(beside(&moves(&a, 0, H1, true), &mv(&b), TEST, H1).same, 40);
        assert_eq!(clock(&a, &mv(&b), TEST, H1, true, 0), Clock::Fits);
        assert!(matches!(clock(&on(&a, 7 * HOUR), &mv(&b), TEST, H1, true, 0), Clock::Off(x) if (x - 7 * HOUR).abs() < HOUR));
    }

    #[test]
    fn summer_time_shows_as_an_hour_from_one_day_on() {
        let b = list(80);
        for by in [HOUR, -HOUR] {
            let mut a = b.clone();
            for t in a.iter_mut().skip(41) { t.t_in += by; t.t_out += by; }
            let (x, m) = (both(&a, &b), mv(&a));
            assert_eq!(x.same, 41);
            assert_eq!(clock(&a, &mv(&b), TEST, H1, false, 0), Clock::Fits);
            assert_eq!(turned(&m, &mv(&b), x.rows[x.first.unwrap()].t, x.to), Some(by));
        }
        // one trade that differs is one trade
        let mut a = b.clone();
        a[41].t_in += HOUR; a[41].t_out += HOUR;
        let x = both(&a, &b);
        assert_eq!(turned(&mv(&a), &mv(&b), x.rows[x.first.unwrap()].t, x.to), None);
    }

    #[test]
    fn bars_shorter_than_the_tests_are_refused_and_a_clock_is_not() {
        let four = Grid { start: T0, bar: 4 * HOUR };
        let a: Vec<Trade> = (0..40).map(|k| tr(4 * (k * 3 + k % 2), 4 * (k * 3 + k % 2 + 1), 1)).collect();
        assert!(stands(&a, four, 0) && stands(&on(&a, 7 * HOUR), four, 0) && stands(&on(&a, 330 * MINUTE), four, 0));
        // summer time in the middle of it
        let mut two = on(&a, -5 * HOUR);
        for t in two.iter_mut().skip(20) { t.t_in += HOUR; }
        assert!(stands(&two, four, 0));
        // an hour's list on four-hour bars, a half hour's on an hour's
        assert!(!stands(&list(40), four, 0));
        let half: Vec<Trade> = list(40).into_iter().enumerate().map(|(k, mut t)| { t.t_in += (k as i64 % 2) * 30 * MINUTE; t }).collect();
        assert!(!stands(&half, H1, 0));
    }
}
