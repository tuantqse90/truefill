//! A brought list of trades priced day by day on a venue's files of its order book. A list can span a year, which is too
//! much book to keep: each day is read once, the minutes around the orders are held until their trades are priced, and the
//! rest is dropped as it passes.

use std::collections::BTreeMap;
use truefill_core::engine::Trade;
use truefill_core::tape::Event;
use truefill_fill::{check_one, not_made, orders, Cfg, FillError, Order, Row};

const DAY_MS: i64 = 86_400_000;
/// A day's file begins with a whole book a few ms after midnight. An order at midnight is priced on that book, so the
/// first book of a day stands for the day's start when it is no later than this.
const FIRST_BOOK_MS: i64 = 1_000;
/// Read a stop's or a take's bar this far at a time.
const PAGE_MS: i64 = 60_000;
/// An order that may stand behind an exit nobody knows has no price when that would change its trade by more than this share of its size.
const BEHIND: f64 = 0.0002;

/// A trade that a second moves further than this (a share of its size) is shown as "about". The light file
/// (`Okx::light_days`) holds the book once a second: the further the price ran in that second, the less one price
/// from it says about the moment of the order.
pub const ABOUT: f64 = 0.0005;

/// One trade at true fill.
#[derive(Clone, Debug)]
pub struct Priced {
    pub row: Row,
    /// How far its result moves when both orders arrive a second later, as a share of its size. The light file has the
    /// book once a second: a trade that a second moves far is known about that well, and no better. For a stop at least the distance
    /// of the two books it was priced between (`Row::apart`).
    pub second: f64,
}

impl Priced {
    pub fn about(&self) -> bool { self.second > ABOUT }
}

/// Why a trade has no price: its day is not among the days read, or the book of that day can not say, or says that an order was
/// not filled whole (with the share of it that was), or an exit that is not known may have gone first at that moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unpriced { NoBook, Failed(FillError, f64), Beside }

/// Whether the exit is a price reached somewhere in its bar, not an order at the bar's start.
pub fn in_bar(t: &Trade) -> bool { matches!(t.why.as_str(), "Stop" | "Take" | "Liquidated") }

/// Whether the exit is an order the venue sends when its price is reached.
fn waits(t: &Trade) -> bool { matches!(t.why.as_str(), "Stop" | "Liquidated") }

/// A stop of the list that has its price already: its place in the list, when it filled, the side of its position, its level, its order's coins.
pub struct Gone { i: usize, t_exit: i64, side: i8, level: f64, coins: f64 }

impl Gone {
    /// `None` for a trade that did not leave by a stop.
    pub fn of(i: usize, t: &Trade, t_exit: i64, own: &[Order; 2]) -> Option<Gone> { waits(t).then(|| Gone { i, t_exit, side: t.side.signum(), level: t.out, coins: own[1].coins }) }
}

/// The day starts a trade needs: the entry's, and the exit's (for a stop or a take, every day its bar touches).
pub fn days_of(t: &Trade, step: i64) -> Vec<i64> {
    let day = |t: i64| t - t.rem_euclid(DAY_MS);
    let last = if in_bar(t) { t.t_out + step.max(1) - 1 } else { t.t_out };
    let mut v = vec![day(t.t_in)];
    let mut d = day(t.t_out);
    while d <= last { if v.last() != Some(&d) { v.push(d); } d += DAY_MS; }
    v
}

/// How many of the trades the given days (their starts, sorted) price.
pub fn covered(trades: &[Trade], step: i64, days: &[i64]) -> usize {
    trades.iter().filter(|t| days_of(t, step).iter().all(|d| days.binary_search(d).is_ok())).count()
}

pub struct Pricer<'a> {
    trades: &'a [Trade],
    /// What [`orders`] says of each. Of the whole list, when `trades` is only a part of it.
    pub orders: Vec<[Order; 2]>,
    /// The stops of the list that were priced before, when `trades` is only a part of it.
    pub gone: Vec<Gone>,
    /// Those of them that a stop priced here goes before: the price they have is too good (their places in the list).
    pub late: Vec<usize>,
    /// For each trade the coins that may have been taken before its entry and before its exit, by exits whose moment is not known.
    pub doubt: Vec<[f64; 2]>,
    step: i64,
    cfg: Cfg,
    /// Trades not priced yet, with the stretches of book each asks about.
    todo: Vec<(usize, [(i64, i64); 2])>,
    /// The stretches of every trade in `todo`, merged and in time order.
    want: Vec<(i64, i64)>,
    /// The events since the last whole book, and the stretches kept: each begins with a whole book.
    open: Vec<Event>,
    kept: Vec<Vec<Event>>,
    /// The day being read, and the days read to their end.
    day: i64,
    read: Vec<i64>,
    pub priced: Vec<Priced>,
    pub unpriced: Vec<(usize, Unpriced)>,
}

impl<'a> Pricer<'a> {
    /// `cfg.exit_bar` is on for a brought list whatever is given: its file has a stop's last price only.
    pub fn new(trades: &'a [Trade], step: i64, cfg: Cfg) -> Pricer<'a> {
        let cfg = Cfg { exit_bar: true, ..cfg };
        let todo = trades.iter().enumerate().map(|(i, t)| {
            let (from, to) = truefill_fill::reach(t, step, &cfg);
            let pad = t.t_in - from;
            // a second more: each trade is priced twice, the second time with its orders a second later
            let end = |at: i64| at + cfg.delay_ms as i64 + 1_000 + pad;
            let exit = if in_bar(t) { to + 1_000 } else { end(t.t_out) };
            (i, [(from, end(t.t_in)), (t.t_out - pad, exit)])
        }).collect();
        let mut p = Pricer { trades, orders: orders(trades), gone: Vec::new(), late: Vec::new(), doubt: vec![[0.0; 2]; trades.len()], step, cfg, todo, want: Vec::new(), open: Vec::new(), kept: Vec::new(), day: 0, read: Vec::new(), priced: Vec::new(), unpriced: Vec::new() };
        p.plan();
        p
    }

    fn plan(&mut self) {
        let mut all: Vec<(i64, i64)> = self.todo.iter().flat_map(|(_, w)| *w).collect();
        all.sort();
        self.want.clear();
        for (a, b) in all { match self.want.last_mut() { Some(w) if a <= w.1 => w.1 = w.1.max(b), _ => self.want.push((a, b)) } }
    }

    fn wanted(&self, a: i64, b: i64) -> bool {
        let k = self.want.partition_point(|w| w.1 < a);
        self.want.get(k).is_some_and(|w| w.0 <= b)
    }

    /// The days still to be read, oldest first.
    pub fn days(&self) -> Vec<i64> {
        let mut v: Vec<i64> = self.todo.iter().flat_map(|(i, _)| days_of(&self.trades[*i], self.step)).filter(|d| !self.read.contains(d)).collect();
        v.sort();
        v.dedup();
        v
    }

    pub fn begin(&mut self, day: i64) { self.day = day; self.open.clear(); }

    /// The next event of the day.
    pub fn push(&mut self, e: Event) {
        let e = match e {
            Event::Book { t, bids, asks } if self.open.is_empty() && t - self.day <= FIRST_BOOK_MS && t >= self.day => Event::Book { t: self.day, bids, asks },
            e => e,
        };
        if matches!(e, Event::Book { .. }) { self.turn(e.t()); }
        self.open.push(e);
    }

    /// Forget what came of the day being read: it broke off, and is read again or left out.
    pub fn undo(&mut self) {
        self.open.clear();
        let day = self.day;
        self.kept.retain(|c| c[0].t() < day);
    }

    fn turn(&mut self, until: i64) {
        let Some(a) = self.open.first().map(Event::t) else { return };
        if self.wanted(a, until) { self.kept.push(std::mem::take(&mut self.open)); } else { self.open.clear(); }
    }

    /// The day is read to its end: price every trade that has all its days.
    pub fn end(&mut self) {
        let last = self.open.last().map_or(self.day, Event::t);
        self.turn(last);
        self.read.push(self.day);
        self.read.sort();
        let (read, trades, step) = (&self.read, self.trades, self.step);
        let (now, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.todo).into_iter().partition(|(i, _)| days_of(&trades[*i], step).iter().all(|d| read.binary_search(d).is_ok()));
        let mut with = Vec::new();
        let these: Vec<usize> = now.iter().map(|n| n.0).collect();
        for (i, _) in now { let own = self.orders[i][1]; if self.price(i) { with.push((i, own)); } }
        // one the book did not open, further down the list, is no part of the order this one left with: price it again
        for (i, own) in with {
            if self.orders[i][1] == own { continue; }
            self.priced.retain(|p| p.row.i != i);
            self.unpriced.retain(|u| u.0 != i);
            self.price(i);
        }
        self.line_up(&these);
        self.todo = later;
        self.plan();
        let mut kept = std::mem::take(&mut self.kept);
        kept.retain(|c| self.wanted(c[0].t(), c[c.len() - 1].t()));
        self.kept = kept;
    }

    /// Stops at different prices that one trade of the market set off together take from one book, one after another. No file tells
    /// their order: the one whose price is reached first goes first. Each of `these` that comes later is priced again on what is left.
    fn line_up(&mut self, these: &[usize]) {
        let mut at: BTreeMap<(i64, i8), Vec<usize>> = BTreeMap::new();
        for r in self.priced.iter().map(|p| &p.row).filter(|r| these.contains(&r.i) && waits(&self.trades[r.i])) { at.entry((r.t_exit, r.side)).or_default().push(r.i); }
        for ((t, side), rows) in at {
            // rows of one level are one order, and its coins are all of theirs
            let mut line: Vec<(f64, f64)> = Vec::new();
            for l in self.gone.iter().filter(|g| g.t_exit == t && g.side == side).map(|g| (g.level, g.coins)).chain(rows.iter().map(|i| (self.trades[*i].out, self.orders[*i][1].coins))) {
                if !line.iter().any(|k| k.0 == l.0) { line.push(l); }
            }
            let before = |a: f64, b: f64| if side > 0 { a > b } else { a < b };
            self.late.extend(self.gone.iter().filter(|g| g.t_exit == t && g.side == side && rows.iter().any(|i| before(self.trades[*i].out, g.level))).map(|g| g.i));
            for i in rows {
                let level = self.trades[i].out;
                let ahead: f64 = line.iter().filter(|k| before(k.0, level)).map(|k| k.1).sum();
                if !(ahead > 0.0) { continue; }
                self.orders[i][1].ahead = ahead;
                self.priced.retain(|p| p.row.i != i);
                self.price(i);
            }
        }
    }

    /// Whether it was opened.
    fn price(&mut self, i: usize) -> bool {
        let kept = &self.kept;
        let mut load = |from: i64, to: i64| -> Vec<Event> {
            let k = kept.partition_point(|c| c[0].t() <= from).saturating_sub(1);
            kept[k..].iter().take_while(|c| c[0].t() <= to).flatten().filter(|e| e.t() <= to).cloned().collect()
        };
        let (one, own) = (&self.trades[i], self.orders[i]);
        let mut now = check_one(&mut load, one, own, self.step, None, &self.cfg, PAGE_MS);
        let then = check_one(&mut load, one, own, self.step, None, &Cfg { delay_ms: self.cfg.delay_ms + 1_000, ..self.cfg }, PAGE_MS);
        let doubt = self.doubt[i];
        let behind = doubt.iter().any(|d| *d > 0.0).then(|| {
            let mut o = own;
            for k in 0..2 { o[k].ahead += doubt[k]; }
            check_one(&mut load, one, o, self.step, None, &self.cfg, PAGE_MS).rows.first().map(|r| r.true_net)
        });
        match (now.rows.pop(), now.skips.pop()) {
            (Some(mut row), _) => {
                row.i = i;
                let size = self.trades[i].q * self.trades[i].inp;
                if behind.is_some_and(|b| b.is_none_or(|b| (b - row.true_net).abs() / size > BEHIND)) {
                    self.unpriced.push((i, Unpriced::Beside));
                    return true;
                }
                let second = then.rows.first().map_or(f64::INFINITY, |r| (r.true_net - row.true_net).abs() / size).max(row.apart);
                self.priced.push(Priced { row, second });
            }
            (None, Some(s)) => {
                self.unpriced.push((i, Unpriced::Failed(s.why, s.filled)));
                if s.at == "entry" { not_made(&mut self.orders, self.trades, i, s.why); return false; }
            }
            (None, None) => {}
        }
        true
    }

    /// No more days are read: what is left has no book.
    pub fn close(mut self) -> (Vec<Priced>, Vec<(usize, Unpriced)>) {
        self.unpriced.extend(self.todo.iter().map(|(i, _)| (*i, Unpriced::NoBook)));
        self.unpriced.sort_by_key(|x| x.0);
        self.priced.sort_by_key(|p| p.row.i);
        (self.priced, self.unpriced)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const D: i64 = 20_000 * DAY_MS;
    const HOUR: i64 = 3_600_000;

    fn trade(t_in: i64, t_out: i64, side: i8, inp: f64, out: f64, why: &str) -> Trade {
        let gross = side as f64 * (out - inp);
        Trade { side, i: 0, j: 0, t_in, t_out, inp, out, q: 1.0, why: why.into(), gross, fee: 0.0, fund: 0.0, net: gross, stop: None, take: None }
    }

    /// A market whose mid is 100 plus the hours since `D`, a tenth of a dollar wide on each side: a whole book a minute, a
    /// changed level a second, a trade at the mid's side every ten seconds. As the venue's file, a day begins 3 ms late.
    fn day(d: i64) -> Vec<Event> {
        let mid = |t: i64| 100.0 + (t - D) as f64 / HOUR as f64;
        let mut out = Vec::new();
        for s in 0..86_400i64 {
            let t = d + s * 1_000 + 3;
            let m = mid(t);
            // the book is written whole every second here, which a recording may do; every 60th one opens a stretch
            out.push(Event::Book { t, bids: vec![(m - 0.1, 50.0)], asks: vec![(m + 0.1, 50.0)] });
            if s % 10 == 5 { out.push(Event::Trade { t: t + 1, price: m - 0.1, size: 1.0, side: -1, hidden: false }); }
        }
        out
    }

    fn run(trades: &[Trade], days: &[i64]) -> (Vec<Priced>, Vec<(usize, Unpriced)>) {
        let mut p = Pricer::new(trades, HOUR, Cfg::new(300, 0.0));
        for d in days { p.begin(*d); for e in day(*d) { p.push(e); } p.end(); assert!(p.kept.iter().map(Vec::len).sum::<usize>() < 9_000, "the day is held"); }
        p.close()
    }

    #[test]
    fn a_list_is_priced_as_its_days_come_and_the_rest_has_no_book() {
        let list = [
            trade(D, D + 2 * HOUR, 1, 100.0, 102.0, "Close"),                       // opens at midnight, on the day's first book
            trade(D + 5 * HOUR, D + DAY_MS + HOUR, 1, 105.0, 125.0, "Close"),        // closes a day later
            trade(D + 6 * HOUR, D + 9 * HOUR, 1, 106.0, 109.5, "Take"),              // its bar opens at 109 and reaches 109.5
            trade(D + 7 * HOUR, D + 10 * HOUR, -1, 107.0, 110.5, "Stop"),
            trade(D + 3 * DAY_MS, D + 3 * DAY_MS + HOUR, 1, 172.0, 173.0, "Close"),  // no such day here
        ];
        assert_eq!(covered(&list, HOUR, &[D]), 3);
        assert_eq!(covered(&list, HOUR, &[D, D + DAY_MS]), 4);
        assert_eq!(Pricer::new(&list, HOUR, Cfg::default()).days(), [D, D + DAY_MS, D + 3 * DAY_MS]);
        let (priced, unpriced) = run(&list, &[D, D + DAY_MS]);
        assert_eq!(unpriced, [(4, Unpriced::NoBook)]);
        assert_eq!(priced.iter().map(|p| p.row.i).collect::<Vec<_>>(), [0, 1, 2, 3]);
        // bought a tenth above the mid and sold a tenth below it
        for (k, want) in [(0, 2.0 - 0.2), (1, 20.0 - 0.2)] { assert!((priced[k].row.true_net - want).abs() < 0.001, "{k}: {}", priced[k].row.true_net); }
        // the stop's price is looked for in the bar it was hit in, not from the entry on
        assert!(priced[3].row.t_exit >= D + 10 * HOUR && priced[3].row.t_exit < D + 11 * HOUR);
        assert!(priced[2].row.t_exit >= D + 9 * HOUR && priced[2].row.t_exit < D + 10 * HOUR);
        // a second moves this market by next to nothing
        assert!(priced.iter().all(|p| p.second < 1e-5));
    }

    #[test]
    fn a_stop_between_two_books_that_differ_says_about() {
        // one level near the mid and one far off; after 1:30:00 the book moves by `gap` for good, and between the two books a trade
        // reaches the stop
        let at = D + HOUR + HOUR / 2;
        let run = |side: i8, gap: f64| {
            let (s, far) = (side as f64, |t: i64| if t > at { gap } else { 0.0 });
            let list = [trade(D + HOUR / 2, D + HOUR, side, 100.0, 100.0 - s, "Stop")];
            let mut p = Pricer::new(&list, HOUR, Cfg { sparse_ms: Some(30_000), ..Cfg::new(100, 0.0) });
            p.begin(D);
            for k in 0..86_400i64 {
                let t = D + k * 1_000;
                let m = 100.0 - s * far(t);
                p.push(Event::Book { t, bids: vec![(m - 0.01, 50.0), (m - 2.0, 50.0)], asks: vec![(m + 0.01, 50.0), (m + 2.0, 50.0)] });
                if t == at { p.push(Event::Trade { t: t + 500, price: 100.0 - s, size: 0.1, side: -side, hidden: false }); }
            }
            p.end();
            let (priced, unpriced) = p.close();
            assert!(unpriced.is_empty() && priced.len() == 1 && priced[0].row.t_exit == at + 600, "{priced:?} {unpriced:?}");
            (priced[0].about(), (100.0 - priced[0].row.exit) * s)
        };
        for side in [1i8, -1] {
            // 6 bps and more apart: about, whichever way it went. 4 bps: not
            for (gap, about) in [(0.06, true), (-0.06, true), (1.0, true), (0.04, false), (-0.04, false), (0.0, false)] {
                let (said, lost) = run(side, gap);
                assert_eq!(said, about, "side {side} gap {gap}");
                assert!((lost - (0.01 + gap.max(0.0))).abs() < 1e-9, "side {side} gap {gap}: {lost}");
            }
        }
    }

    #[test]
    fn the_parts_of_an_order_walk_the_book_together() {
        // three rows of one entry; two of them leave in one order, the third an hour later
        let list = [trade(D + HOUR, D + 2 * HOUR, 1, 101.1, 101.9, "Close"), trade(D + HOUR, D + 2 * HOUR, 1, 101.1, 101.9, "Close"), trade(D + HOUR, D + 3 * HOUR, 1, 101.1, 102.9, "Close")];
        // one coin at a tenth from the mid, the rest at three tenths
        let thin = || day(D).into_iter().map(|e| match e { Event::Book { t, bids, asks } => Event::Book { t, bids: vec![(bids[0].0, 1.0), (bids[0].0 - 0.2, 50.0)], asks: vec![(asks[0].0, 1.0), (asks[0].0 + 0.2, 50.0)] }, e => e });
        let priced = |trades: &[Trade], whole: Option<Vec<[Order; 2]>>| {
            let mut p = Pricer::new(trades, HOUR, Cfg::new(300, 0.0));
            if let Some(w) = whole { p.orders = w; }
            p.begin(D);
            for e in thin() { p.push(e); }
            p.end();
            p.close().0.iter().map(|p| (p.row.entry - 101.0, (p.row.exit - p.row.exit.round()).abs(), p.row.true_net)).collect::<Vec<_>>()
        };
        let near = |a: f64, b: f64| (a - b).abs() < 1e-3;
        let all = priced(&list, None);
        assert!(all.iter().all(|r| near(r.0, 0.7 / 3.0)), "{all:?}");
        assert!(near(all[0].1, 0.2) && near(all[1].1, 0.2) && near(all[2].1, 0.1), "{all:?}");
        // the result is on the row's own coin
        assert!(near(all[0].2, 1.0 - 0.2 - 0.7 / 3.0) && near(all[2].2, 2.0 - 0.1 - 0.7 / 3.0), "{all:?}");
        // a row priced later, alone, still belongs to its whole order
        assert_eq!(priced(&list[..1], Some(orders(&list)[..1].to_vec()))[0], all[0]);
        assert!(near(priced(&list[..1], None)[0].0, 0.1));
    }

    #[test]
    fn stops_that_go_off_together_share_the_book() {
        // where the stops sell, a coin 1.3 from their entry, one at 1.5, the rest at 1.7. At 1:30 one trade reaches every stop but
        // the last, and at 1:40 one reaches that too. Neither takes a coin of the book
        for (side, sparse_ms) in [(1i8, None), (1, Some(30_000)), (-1, None), (-1, Some(30_000))] {
            let s = side as f64;
            let stop = |below: f64, q: f64| Trade { q, ..trade(D + HOUR / 2, D + HOUR, side, 100.0, 100.0 - s * below, "Stop") };
            let day = || {
                let mut v = Vec::new();
                for k in 0..86_400i64 {
                    let t = D + k * 1_000;
                    let away = |x: f64| { let d = if x == -s { 1.3 } else { 0.1 }; vec![(100.0 + x * d, 1.0), (100.0 + x * (d + 0.2), 1.0), (100.0 + x * (d + 0.4), 50.0)] };
                    v.push(Event::Book { t, bids: away(-1.0), asks: away(1.0) });
                    for (at, reach) in [(5_400, 1.05), (6_000, 1.25)] { if k == at { v.push(Event::Trade { t: t + 500, price: 100.0 - s * reach, size: 0.1, side: -side, hidden: false }); } }
                }
                v
            };
            let cfg = Cfg { sparse_ms, ..Cfg::new(100, 0.0) };
            let priced = |list: &[Trade], whole: Option<(Vec<[Order; 2]>, Vec<Gone>)>| {
                let mut p = Pricer::new(list, HOUR, cfg);
                if let Some((o, g)) = whole { (p.orders, p.gone) = (o, g); }
                p.begin(D);
                for e in day() { p.push(e); }
                p.end();
                let (priced, unpriced) = p.close();
                assert!(unpriced.is_empty(), "{unpriced:?}");
                priced.iter().map(|p| (((100.0 - p.row.exit) * s * 1e6).round() / 1e6, p.row.t_exit)).collect::<Vec<_>>()
            };
            let (first, later) = (D + 5_400_600, D + 6_000_600);
            // whatever their place in the list, the stop reached first gets the best price; the one of 1:40 finds a whole book again
            let list = [stop(1.0, 1.0), stop(0.8, 1.0), stop(1.2, 1.0), stop(0.9, 1.0)];
            assert_eq!(priced(&list, None), [(1.7, first), (1.3, first), (1.3, later), (1.5, first)], "side {side} {sparse_ms:?}");
            // two rows of one level are one order and get one price, behind the coin that goes first
            let list = [stop(0.9, 0.5), stop(0.8, 1.0), stop(0.9, 1.5)];
            assert_eq!(priced(&list, None), [(1.6, first), (1.3, first), (1.6, first)], "side {side} {sparse_ms:?}");
            // one priced later, alone, keeps its place in the line
            let (own, all) = (orders(&list), priced(&list, None));
            let gone = || list[1..].iter().zip(&own[1..]).enumerate().map(|(k, (t, o))| Gone::of(k + 1, t, first, o).unwrap()).collect::<Vec<_>>();
            assert_eq!(priced(&list[..1], Some((own[..1].to_vec(), gone()))), all[..1], "side {side} {sparse_ms:?}");
            // and the stop at 0.9 that had its price before the one at 0.8 came: that price is too good, and is named
            let mut p = Pricer::new(&list[1..2], HOUR, cfg);
            p.gone = Gone::of(7, &list[0], first, &own[0]).into_iter().collect();
            p.begin(D);
            for e in day() { p.push(e); }
            p.end();
            assert_eq!((p.priced.len(), &p.late[..]), (1, &[7][..]));
        }
    }

    #[test]
    fn an_order_beside_an_exit_nobody_knows_has_a_price_only_when_it_makes_no_difference() {
        // one coin at a tenth from the mid, the rest at three tenths: behind another coin an order gets the second price
        let one = [trade(D + HOUR, D + 3 * HOUR, 1, 101.1, 102.9, "Close")];
        let run = |first: f64, doubt: [f64; 2]| {
            let mut p = Pricer::new(&one, HOUR, Cfg::new(300, 0.0));
            p.doubt = vec![doubt];
            p.begin(D);
            for e in day(D) { p.push(match e { Event::Book { t, bids, asks } => Event::Book { t, bids: vec![(bids[0].0, first), (bids[0].0 - 0.2, 50.0)], asks: vec![(asks[0].0, first), (asks[0].0 + 0.2, 50.0)] }, e => e }); }
            p.end();
            let (priced, unpriced) = p.close();
            (priced.first().map(|p| (p.row.true_net * 1e3).round()), unpriced)
        };
        let alone = run(1.0, [0.0; 2]);
        assert!(alone.0.is_some() && alone.1.is_empty());
        for doubt in [[1.0, 0.0], [0.0, 1.0], [90.0, 0.0]] { assert_eq!(run(1.0, doubt), (None, vec![(0, Unpriced::Beside)]), "{doubt:?}"); }
        // with coins for both at the first price it does not matter who went first
        for doubt in [[1.0, 0.0], [0.0, 1.0], [1.0, 1.0]] { assert_eq!(run(5.0, doubt), alone, "{doubt:?}"); }
    }

    #[test]
    fn one_the_book_did_not_open_is_no_part_of_what_leaves_with_another() {
        // a coin and ninety of them close in one order at 3:00; the book had fifty at 2:00, so the ninety never were
        let many = |t: Trade, q: f64| Trade { q, gross: t.gross * q, net: t.net * q, ..t };
        let first = trade(D + HOUR, D + 3 * HOUR, 1, 101.0, 103.0, "Close");
        for list in [vec![first.clone(), many(trade(D + 2 * HOUR, D + 3 * HOUR, 1, 102.0, 103.0, "Close"), 90.0)], vec![many(trade(D, D + 3 * HOUR, 1, 100.0, 103.0, "Close"), 90.0), first.clone()]] {
            let (priced, unpriced) = run(&list, &[D]);
            assert_eq!(unpriced.iter().map(|u| u.1).collect::<Vec<_>>(), [Unpriced::Failed(FillError::Thin, 0.0)], "{unpriced:?}");
            // the other one is sold alone, at a tenth below the mid; with the ninety the book would have been too thin for it
            assert_eq!(priced.len(), 1);
            assert!((priced[0].row.exit - 102.9).abs() < 0.001, "{}", priced[0].row.exit);
        }
        // and an open the other way at that moment has the whole book
        let turn = [many(trade(D, D + 3 * HOUR, 1, 100.0, 103.0, "Turn"), 90.0), many(trade(D + 3 * HOUR, D + 4 * HOUR, -1, 103.0, 104.0, "Close"), 40.0)];
        let (priced, _) = run(&turn, &[D]);
        assert!(priced.len() == 1 && (priced[0].row.entry - 102.9).abs() < 0.001, "{priced:?}");
    }

    #[test]
    fn the_days_a_trade_needs() {
        let t = |a: i64, b: i64, why: &str| days_of(&trade(a, b, 1, 1.0, 1.0, why), DAY_MS);
        assert_eq!(t(D, D + HOUR, "Close"), [D]);
        assert_eq!(t(D, D + 3 * DAY_MS, "Close"), [D, D + 3 * DAY_MS]);
        assert_eq!(t(D, D + DAY_MS + HOUR, "Stop"), [D, D + DAY_MS, D + 2 * DAY_MS]);
        assert_eq!(t(D, D, "Stop"), [D]);
    }
}
