//! A brought list of trades priced day by day on a venue's files of its order book. A list can span a year, which is too
//! much book to keep: each day is read once, the minutes around the orders are held until their trades are priced, and the
//! rest is dropped as it passes.

use truefill_core::engine::Trade;
use truefill_core::tape::Event;
use truefill_fill::{check_paged, Cfg, FillError, Row};

const DAY_MS: i64 = 86_400_000;
/// A day's file begins with a whole book a few ms after midnight. An order at midnight is priced on that book, so the
/// first book of a day stands for the day's start when it is no later than this.
const FIRST_BOOK_MS: i64 = 1_000;
/// Read a stop's or a take's bar this far at a time.
const PAGE_MS: i64 = 60_000;

/// A trade that a second moves further than this (a share of its size) is shown as "about". The light file
/// (`Okx::light_days`) holds the book once a second: the further the price ran in that second, the less one price
/// from it says about the moment of the order.
pub const ABOUT: f64 = 0.0005;

/// One trade at true fill.
#[derive(Clone, Debug)]
pub struct Priced {
    pub row: Row,
    /// How far its result moves when both orders arrive a second later, as a share of its size. The light file has the
    /// book once a second: a trade that a second moves far is known about that well, and no better.
    pub second: f64,
}

impl Priced {
    pub fn about(&self) -> bool { self.second > ABOUT }
}

/// Why a trade has no price: its day is not among the days read, or the book of that day can not say.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unpriced { NoBook, Failed(FillError) }

/// Whether the exit is a price reached somewhere in its bar, not an order at the bar's start.
fn in_bar(t: &Trade) -> bool { matches!(t.why.as_str(), "Stop" | "Take" | "Liquidated") }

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
        let mut p = Pricer { trades, step, cfg, todo, want: Vec::new(), open: Vec::new(), kept: Vec::new(), day: 0, read: Vec::new(), priced: Vec::new(), unpriced: Vec::new() };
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
        for (i, _) in now { self.price(i); }
        self.todo = later;
        self.plan();
        let mut kept = std::mem::take(&mut self.kept);
        kept.retain(|c| self.wanted(c[0].t(), c[c.len() - 1].t()));
        self.kept = kept;
    }

    fn price(&mut self, i: usize) {
        let kept = &self.kept;
        let mut load = |from: i64, to: i64| -> Vec<Event> {
            let k = kept.partition_point(|c| c[0].t() <= from).saturating_sub(1);
            kept[k..].iter().take_while(|c| c[0].t() <= to).flatten().filter(|e| e.t() <= to).cloned().collect()
        };
        let one = std::slice::from_ref(&self.trades[i]);
        let mut now = check_paged(&mut load, one, self.step, &self.cfg, PAGE_MS);
        let then = check_paged(&mut load, one, self.step, &Cfg { delay_ms: self.cfg.delay_ms + 1_000, ..self.cfg }, PAGE_MS);
        match (now.rows.pop(), now.skips.pop()) {
            (Some(mut row), _) => {
                row.i = i;
                let size = self.trades[i].q * self.trades[i].inp;
                let second = then.rows.first().map_or(f64::INFINITY, |r| (r.true_net - row.true_net).abs() / size);
                self.priced.push(Priced { row, second });
            }
            (None, Some(s)) => self.unpriced.push((i, Unpriced::Failed(s.why))),
            (None, None) => {}
        }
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
            if s % 10 == 5 { out.push(Event::Trade { t: t + 1, price: m - 0.1, size: 1.0, side: -1 }); }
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
    fn the_days_a_trade_needs() {
        let t = |a: i64, b: i64, why: &str| days_of(&trade(a, b, 1, 1.0, 1.0, why), DAY_MS);
        assert_eq!(t(D, D + HOUR, "Close"), [D]);
        assert_eq!(t(D, D + 3 * DAY_MS, "Close"), [D, D + 3 * DAY_MS]);
        assert_eq!(t(D, D + DAY_MS + HOUR, "Stop"), [D, D + DAY_MS, D + 2 * DAY_MS]);
        assert_eq!(t(D, D, "Stop"), [D]);
    }
}
