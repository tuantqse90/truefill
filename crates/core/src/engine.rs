//! The bar engine. Every test, every optimise run and every paper bot moves money through this one file.
//!
//! The contract (it is the design's `engine.js`, rule for rule):
//! * a bot decides when bar `i - 1` has closed; what it placed fills at the **open of bar `i`**;
//! * a size is an amount in USD or a share of the balance at the moment of the fill;
//! * the taker fee is paid on the notional at entry and at exit;
//! * inside bar `i` a stop is checked before a take; a stop fills at the worse of the open and the stop price;
//! * funding is paid at the close of every bar a position is open, on the notional at that close;
//! * a position still open at the end is closed at the last close.
//!
//! Two things the design's engine does not have, both off in `Cfg::default()` so its figures stay as they are:
//! * leverage: every order is `lev` times the size the bot asked for;
//! * a position whose loss, with the fee of closing it, reaches the whole balance is closed by the venue at that
//!   price (`Liquidated`) and the balance is gone: nothing is opened after it. Inside a bar it comes after the stop
//!   and before the take, and a stop that fills beyond that price fills at it. A bar that opens beyond it is that too,
//!   before anything the bot placed for that open, and so is funding that takes the last of the account. An order whose
//!   two fees the balance can not pay is not opened. So no account ends below zero. (A real venue closes earlier, at
//!   its maintenance margin, so this is the kindest reading of a liquidation.)

use serde::Serialize;

/// The bars a test runs on. `fund[i]` is the funding of bar `i` in percent (missing = 0).
#[derive(Clone, Copy)]
pub struct Market<'a> {
    pub t: &'a [i64],
    pub o: &'a [f64],
    pub h: &'a [f64],
    pub l: &'a [f64],
    pub c: &'a [f64],
    pub fund: &'a [f64],
}

impl<'a> Market<'a> {
    pub fn of(d: &'a crate::Data, fund: &'a [f64]) -> Self {
        Market { t: &d.t, o: &d.o, h: &d.h, l: &d.l, c: &d.c, fund }
    }
    pub fn len(&self) -> usize { self.c.len() }
    pub fn is_empty(&self) -> bool { self.c.is_empty() }
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Cfg {
    /// Starting balance.
    pub cap: f64,
    /// Taker fee as a share of notional (0.00028 = 0.028 %).
    pub fee: f64,
    /// Every order is this many times the size the bot asked for (1.0 = as asked).
    pub lev: f64,
    /// Funding is charged. Off = holding a position costs nothing.
    pub funding: bool,
}

impl Default for Cfg {
    fn default() -> Self { Cfg { cap: 10_000.0, fee: 0.00028, lev: 1.0, funding: true } }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    /// Notional in USD.
    Usd(f64),
    /// A share of the balance when the order fills (1.0 = all of it).
    Share(f64),
}

/// What a bot can ask for. It happens at the next open, in the order asked.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// Close the position, if there is one.
    Close { why: String },
    /// Open `side` (1 long, -1 short). Ignored when already on that side; an opposite position is closed first.
    /// `stop` and `take` are shares of the entry price (0.02 = 2 %).
    Open { side: i8, size: Size, stop: Option<f64>, take: Option<f64> },
}

#[derive(Clone, Debug, Serialize)]
pub struct Trade {
    pub side: i8,
    /// Bar of the entry and of the exit.
    pub i: usize,
    pub j: usize,
    pub t_in: i64,
    pub t_out: i64,
    pub inp: f64,
    pub out: f64,
    /// Size in coins.
    pub q: f64,
    /// Why it closed: `Stop`, `Take`, `Turn`, `End`, `Liquidated`, or the bot's own word.
    pub why: String,
    pub gross: f64,
    /// Entry fee plus exit fee.
    pub fee: f64,
    pub fund: f64,
    pub net: f64,
    /// The prices of the stop and of the take it carried.
    pub stop: Option<f64>,
    pub take: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub net: f64,
    /// Worst drop from a peak, as a share. The deposit is the first peak.
    pub dd: f64,
    pub sharpe: f64,
    /// Profit factor: money won over money lost.
    pub pf: f64,
    pub win: f64,
    pub fees: f64,
    pub fund: f64,
    pub n: usize,
    pub i0: usize,
    pub i1: usize,
    pub cap: f64,
    pub trades: Vec<Trade>,
    /// Equity at the close of every bar from `i0`.
    pub eq: Vec<f64>,
    /// Drop from the peak at every bar, as a negative share.
    pub dn: Vec<f64>,
    pub orders: Orders,
}

/// What became of the orders a bot asked for (`Act::Open`). Each one that filled is a trade: `asked` = trades + `held` +
/// `unpaid` once the run has ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Orders {
    pub asked: usize,
    /// Did nothing: the bot already held that side.
    pub held: usize,
    /// Of `held`, those the balance had money for beside the position (1% of it to spare: half and half is both, after the
    /// first fee too). Such an order may have been meant to add to the position, which this engine never does. A bot that says
    /// "be long" with the whole balance on every bar has none.
    pub room: usize,
    /// Did nothing: the balance was gone, or could not pay the fees of getting in and out.
    pub unpaid: usize,
}

pub struct Sim<'a> {
    m: Market<'a>,
    cfg: Cfg,
    i0: usize,
    cash: f64,
    pos: i8,
    ent: f64,
    qty: f64,
    stop: Option<f64>,
    take: Option<f64>,
    open: Option<Trade>,
    trades: Vec<Trade>,
    eq: Vec<f64>,
    dn: Vec<f64>,
    fees: f64,
    fund: f64,
    pk: f64,
    dd: f64,
    queue: Vec<Act>,
    last: Option<usize>,
    orders: Orders,
}

impl<'a> Sim<'a> {
    pub fn new(m: Market<'a>, cfg: Cfg, i0: usize) -> Self {
        Sim { m, cfg, i0, cash: cfg.cap, pos: 0, ent: 0.0, qty: 0.0, stop: None, take: None, open: None, trades: Vec::new(), eq: Vec::new(), dn: Vec::new(),
            fees: 0.0, fund: 0.0, pk: cfg.cap, dd: 0.0, queue: Vec::new(), last: None, orders: Orders::default() }
    }
    /// 1 long, -1 short, 0 flat.
    pub fn position(&self) -> i8 { self.pos }
    pub fn cash(&self) -> f64 { self.cash }
    pub fn entry(&self) -> f64 { self.ent }
    pub fn qty(&self) -> f64 { self.qty }
    /// Bar the open position was entered on.
    pub fn entry_bar(&self) -> Option<usize> { self.open.as_ref().map(|t| t.i) }
    pub fn trades(&self) -> &[Trade] { &self.trades }
    pub fn equity(&self) -> &[f64] { &self.eq }
    /// Equity at the last processed close (the starting balance before the first bar).
    pub fn equity_now(&self) -> f64 { self.eq.last().copied().unwrap_or(self.cfg.cap) }
    pub fn place(&mut self, a: Act) { self.queue.push(a); }
    pub fn pending(&self) -> usize { self.queue.len() }

    fn close(&mut self, px: f64, i: usize, why: &str) {
        let Some(mut t) = self.open.take() else { return; };
        let g = self.pos as f64 * self.qty * (px - self.ent);
        let f = self.qty * px * self.cfg.fee;
        self.cash += g - f;
        self.fees += f;
        t.out = px;
        t.j = i;
        t.t_out = self.m.t.get(i).copied().unwrap_or(0);
        t.why = why.to_string();
        t.gross = g;
        t.fee += f;
        t.net = g - t.fee - t.fund;
        self.trades.push(t);
        self.pos = 0;
        self.stop = None;
        self.take = None;
    }

    /// The price where closing the position leaves nothing: balance + side * q * (x - entry) - q * x * fee = 0.
    fn ruin(&self) -> f64 {
        let p = self.pos as f64;
        (self.qty * self.ent - p * self.cash) / (self.qty * (1.0 - p * self.cfg.fee))
    }

    /// The venue closes the position at the price that leaves nothing.
    fn wiped(&mut self, px: f64, i: usize) {
        self.close(px, i, "Liquidated");
        self.cash = 0.0;
    }

    /// Run bar `i`: fill what was placed at its open, check stop and take inside it, pay funding and mark
    /// equity at its close.
    pub fn step(&mut self, i: usize) {
        let (o, h, l, c) = (self.m.o[i], self.m.h[i], self.m.l[i], self.m.c[i]);
        let queue = std::mem::take(&mut self.queue);
        // the bar opens beyond the price that leaves nothing: the position was gone before any order could fill there
        if self.pos != 0 {
            let liq = self.ruin();
            if liq > 0.0 && ((self.pos > 0 && o <= liq) || (self.pos < 0 && o >= liq)) { self.wiped(liq, i); }
        }
        for a in queue {
            match a {
                Act::Close { why } => { if self.pos != 0 { self.close(o, i, &own(why)); } }
                Act::Open { side, size, stop, take } => {
                    if side == 0 { continue; }
                    self.orders.asked += 1;
                    if side == self.pos {
                        self.orders.held += 1;
                        let more = match size { Size::Usd(x) => x, Size::Share(s) => s * self.cash } * self.cfg.lev;
                        if more + self.qty * self.ent <= self.cash * self.cfg.lev * 1.01 { self.orders.room += 1; }
                        continue;
                    }
                    if self.pos != 0 { self.close(o, i, "Turn"); }
                    // a balance that is gone opens nothing
                    if !(self.cash > 0.0) { self.orders.unpaid += 1; continue; }
                    let notional = match size { Size::Usd(x) => x, Size::Share(s) => s * self.cash } * self.cfg.lev;
                    if !(notional > 0.0) || !(o > 0.0) { self.orders.unpaid += 1; continue; }
                    // nor does one that can not pay for getting in and out ($30,000 at 5x on a balance of $45)
                    if notional * self.cfg.fee * 2.0 >= self.cash { self.orders.unpaid += 1; continue; }
                    self.pos = side;
                    self.ent = o;
                    self.qty = notional / o;
                    let f = self.qty * o * self.cfg.fee;
                    self.cash -= f;
                    self.fees += f;
                    self.stop = stop;
                    self.take = take;
                    let p = side as f64;
                    self.open = Some(Trade { side, i, j: i, t_in: self.m.t.get(i).copied().unwrap_or(0), t_out: 0, inp: o, out: 0.0, q: self.qty, why: String::new(), gross: 0.0, fee: f, fund: 0.0, net: 0.0,
                        stop: stop.map(|s| o * (1.0 - p * s)), take: take.map(|s| o * (1.0 + p * s)) });
                }
            }
        }
        if self.pos != 0 {
            let p = self.pos as f64;
            let sl = self.stop.map(|s| self.ent * (1.0 - p * s));
            let tp = self.take.map(|s| self.ent * (1.0 + p * s));
            let hit_stop = sl.map(|sl| (self.pos > 0 && l <= sl) || (self.pos < 0 && h >= sl)).unwrap_or(false);
            let hit_take = tp.map(|tp| (self.pos > 0 && h >= tp) || (self.pos < 0 && l <= tp)).unwrap_or(false);
            let liq = self.ruin();
            let gone = |x: f64| liq > 0.0 && ((p > 0.0 && x <= liq) || (p < 0.0 && x >= liq));
            if hit_stop {
                let sl = sl.unwrap();
                let px = if self.pos > 0 { o.min(sl) } else { o.max(sl) };
                if gone(px) { self.wiped(liq, i); } else { self.close(px, i, "Stop"); }
            } else if gone(if self.pos > 0 { l } else { h }) {
                self.wiped(liq, i);
            } else if hit_take {
                self.close(tp.unwrap(), i, "Take");
            }
        }
        if self.pos != 0 && self.cfg.funding {
            let r = self.m.fund.get(i).copied().filter(|x| !x.is_nan()).unwrap_or(0.0);
            let p = self.pos as f64 * self.qty * c * r / 100.0;
            self.cash -= p;
            self.fund += p;
            if let Some(t) = self.open.as_mut() { t.fund += p; }
            let liq = self.ruin();
            if liq > 0.0 && ((self.pos > 0 && c <= liq) || (self.pos < 0 && c >= liq)) { self.wiped(liq, i); }
        }
        let e = self.cash + if self.pos != 0 { self.pos as f64 * self.qty * (c - self.ent) } else { 0.0 };
        self.eq.push(e);
        self.pk = self.pk.max(e);
        self.dn.push(e / self.pk - 1.0);
        self.dd = self.dd.max(1.0 - e / self.pk);
        self.last = Some(i);
    }

    /// Close what is open at bar `i`'s close, once `step(i)` has run: the way a run ends, in the middle of one
    /// (a paper bot's "Close position"). The closing fee comes off the equity marked at that close.
    pub fn close_now(&mut self, i: usize, why: &str) {
        if self.pos == 0 || self.last != Some(i) { return; }
        self.close(self.m.c[i], i, why);
        let e = self.cash;
        if let Some(x) = self.eq.last_mut() { *x = e; }
        if let Some(x) = self.dn.last_mut() { *x = e / self.pk - 1.0; }
        self.dd = self.dd.max(1.0 - e / self.pk);
    }

    /// Close what is open at the last close and add everything up.
    pub fn finish(mut self) -> Report {
        let i1 = self.last.map(|i| i + 1).unwrap_or(self.i0);
        if i1 > 0 { self.close_now(i1 - 1, "End"); } // the account ends at its balance, closing fee paid: start + net
        let sharpe = sharpe(&self.eq, self.m.t.get(self.i0..).unwrap_or(&[]));
        stats(self.cash, &self.cfg, sharpe, self.trades, self.eq, self.dn, self.dd, self.fees, self.fund, self.i0, i1, self.orders)
    }
}

/// Sharpe from the account taken once a day by the clock, counted from the first bar (`t`: when each bar opened), 365 days
/// a year. A day without candles (a weekend, a hole) is a day the account did not move, so it is a year on every
/// timeframe and on a market that rests. What is left after the last whole day counts as the part of a day it is: left
/// out, the same trades gave 1.38 or 1.49 by the hour the test ended (#733), and counted as a whole day the figure would
/// jump at each new one. With whole days alone this is mean / deviation of the days.
pub fn sharpe(eq: &[f64], t: &[i64]) -> f64 {
    const DAY: i64 = 86_400_000;
    let last = eq.len().min(t.len()).saturating_sub(1);
    if last == 0 { return 0.0; }
    let mut d: Vec<(f64, f64)> = Vec::new();
    let (mut a, mut at) = (0usize, t[0]);
    while at < t[last] {
        let to = (at + DAY).min(t[last]);
        // the newest bar that had opened by then
        let mut b = a;
        while b < last && t[b + 1] <= to { b += 1; }
        // an account that is gone stays where it is
        d.push((if eq[a] > 0.0 { eq[b] / eq[a] - 1.0 } else { 0.0 }, (to - at) as f64 / DAY as f64));
        (a, at) = (b, to);
    }
    if d.len() < 2 { return 0.0; }
    let days: f64 = d.iter().map(|x| x.1).sum();
    let m = d.iter().map(|x| x.0).sum::<f64>() / days;
    let s = (d.iter().map(|(r, f)| (r - m * f) * (r - m * f)).sum::<f64>() / days).sqrt();
    if s > 0.0 { m / s * 365f64.sqrt() } else { 0.0 }
}

/// The word of a bot's own close. The engine's words say how a trade ended (at its level, inside the bar), and whatever reads them
/// takes them for that: a bot that says "Stop" gets "Own stop".
fn own(why: String) -> String { if matches!(why.as_str(), "Stop" | "Take" | "End" | "Liquidated" | "Turn" | "By hand") { format!("Own {}", why.to_lowercase()) } else { why } }

#[allow(clippy::too_many_arguments)]
fn stats(cash: f64, cfg: &Cfg, sharpe: f64, trades: Vec<Trade>, eq: Vec<f64>, dn: Vec<f64>, dd: f64, fees: f64, fund: f64, i0: usize, i1: usize, orders: Orders) -> Report {
    let won: f64 = trades.iter().filter(|t| t.net > 0.0).map(|t| t.net).sum();
    let lost: f64 = trades.iter().filter(|t| !(t.net > 0.0)).map(|t| t.net).sum();
    let wins = trades.iter().filter(|t| t.net > 0.0).count();
    Report { net: cash - cfg.cap, dd, sharpe, pf: won / (-lost).max(1e-9), win: wins as f64 / trades.len().max(1) as f64, fees, fund, n: trades.len(), i0, i1, cap: cfg.cap, trades, eq, dn, orders }
}

/// Run a strategy given as a closure: `decide(i, sim)` is called before bar `i` opens and sees bars up to `i - 1`.
pub fn run(m: Market, cfg: Cfg, i0: usize, i1: usize, mut decide: impl FnMut(usize, &mut Sim)) -> Report {
    let mut sim = Sim::new(m, cfg, i0);
    for i in i0..i1.min(m.len()) {
        decide(i, &mut sim);
        sim.step(i);
    }
    sim.finish()
}

/// Equity of simply holding the coin from bar `i0`, for the "better than holding" check.
pub fn hold(m: &Market, cap: f64, i0: usize, i1: usize) -> Vec<f64> {
    (i0..i1.min(m.len())).map(|i| cap * m.c[i] / m.c[i0]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bars as (open, high, low, close), an hour apart, funding in percent a bar.
    fn bars(b: &[(f64, f64, f64, f64)], fund: f64) -> (Vec<i64>, Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>) {
        ((0..b.len() as i64).map(|i| i * 3_600_000).collect(), b.iter().map(|x| x.0).collect(), b.iter().map(|x| x.1).collect(), b.iter().map(|x| x.2).collect(),
            b.iter().map(|x| x.3).collect(), vec![fund; b.len()])
    }
    fn go(b: &[(f64, f64, f64, f64)], fund: f64, cfg: Cfg, acts: &[(usize, Act)]) -> Report {
        let (t, o, h, l, c, f) = bars(b, fund);
        run(Market { t: &t, o: &o, h: &h, l: &l, c: &c, fund: &f }, cfg, 0, b.len(), |i, sim| for (k, a) in acts { if *k == i { sim.place(a.clone()); } })
    }
    fn open(side: i8, stop: Option<f64>, take: Option<f64>) -> Act { Act::Open { side, size: Size::Share(1.0), stop, take } }
    const FLAT: (f64, f64, f64, f64) = (100.0, 100.0, 100.0, 100.0);

    #[test]
    fn leverage_multiplies_the_order() {
        let cfg = Cfg { fee: 0.001, lev: 3.0, ..Cfg::default() };
        let r = go(&[FLAT, FLAT, (100.0, 101.0, 100.0, 101.0)], 0.0, cfg, &[(1, open(1, None, None))]);
        let t = &r.trades[0];
        assert_eq!(t.q, 300.0);
        assert!((t.gross - 300.0).abs() < 1e-9 && (t.fee - (30.0 + 30.3)).abs() < 1e-9, "{t:?}");
        assert!((r.net - (300.0 - 60.3)).abs() < 1e-9);
        // a size in USD is multiplied the same way
        let r = go(&[FLAT, FLAT, FLAT], 0.0, cfg, &[(1, Act::Open { side: -1, size: Size::Usd(2_000.0), stop: None, take: None })]);
        assert_eq!(r.trades[0].q, 60.0);
    }

    #[test]
    fn every_order_is_a_trade_or_is_counted_as_one_that_did_nothing() {
        let part = |side: i8, s: f64| Act::Open { side, size: Size::Share(s), stop: None, take: None };
        let all = Cfg { fee: 0.001, ..Cfg::default() };
        let b = [FLAT; 8];
        // "be long" with all of the balance on every bar: one trade, and nothing was left for another
        let every: Vec<(usize, Act)> = (1..8).map(|i| (i, open(1, None, None))).collect();
        let r = go(&b, 0.0, all, &every);
        assert_eq!((r.n, r.orders), (1, Orders { asked: 7, held: 6, room: 0, unpaid: 0 }));
        // a tenth at each step down: the same count, and there was money for each of them
        let steps: Vec<(usize, Act)> = (1..8).map(|i| (i, part(1, 0.1))).collect();
        assert_eq!(go(&b, 0.0, all, &steps).orders, Orders { asked: 7, held: 6, room: 6, unpaid: 0 });
        // half and half is both, after the fee of the first too; at 3x as at 1x
        for lev in [1.0, 3.0] { assert_eq!(go(&b, 0.0, Cfg { lev, ..all }, &[(1, part(1, 0.5)), (2, part(1, 0.5)), (3, part(1, 0.6))]).orders, Orders { asked: 3, held: 2, room: 1, unpaid: 0 }); }
        // closed and bought again on one bar, and a turn, are orders that filled
        let r = go(&b, 0.0, all, &[(1, open(1, None, None)), (3, Act::Close { why: "Out".into() }), (3, open(1, None, None)), (5, open(-1, None, None))]);
        assert_eq!((r.n, r.orders), (3, Orders { asked: 3, held: 0, room: 0, unpaid: 0 }));
        // $30,000 on a balance that can not pay its fees
        let r = go(&b, 0.0, Cfg { cap: 45.0, ..all }, &[(1, Act::Open { side: 1, size: Size::Usd(30_000.0), stop: None, take: None })]);
        assert_eq!((r.n, r.orders), (0, Orders { asked: 1, held: 0, room: 0, unpaid: 1 }));
        // and what is asked after the balance is gone
        let r = go(&[FLAT, FLAT, (100.0, 100.0, 70.0, 75.0), FLAT, FLAT], 0.0, Cfg { fee: 0.0, lev: 5.0, ..Cfg::default() }, &[(1, open(1, None, None)), (3, open(1, None, None)), (4, open(-1, None, None))]);
        assert_eq!((r.n, r.orders), (1, Orders { asked: 3, held: 0, room: 0, unpaid: 2 }));
    }

    #[test]
    fn a_loss_that_reaches_the_balance_is_a_liquidation() {
        // 5 times 10,000 at 100 = 500 coins; with no fee the balance is gone 20 lower, at 80
        let cfg = Cfg { fee: 0.0, lev: 5.0, ..Cfg::default() };
        let r = go(&[FLAT, FLAT, (100.0, 100.0, 70.0, 75.0), FLAT, FLAT], 0.0, cfg, &[(1, open(1, None, None)), (3, open(1, None, None))]);
        assert_eq!(r.n, 1, "nothing is opened once the balance is gone");
        let t = &r.trades[0];
        assert_eq!((t.why.as_str(), t.out, t.j), ("Liquidated", 80.0, 2));
        assert_eq!(r.net, -10_000.0);
        assert_eq!(r.eq.last().copied(), Some(0.0));
        // with a fee the price is the one where the fee of closing is still paid: 500 x - 50,000 + 9,950 = 500 x 0.001
        let r = go(&[FLAT, FLAT, (100.0, 100.0, 70.0, 75.0)], 0.0, Cfg { fee: 0.001, lev: 5.0, ..Cfg::default() }, &[(1, open(1, None, None))]);
        let t = &r.trades[0];
        assert!((t.out - 40_050.0 / 499.5).abs() < 1e-9 && (t.net + 10_000.0).abs() < 1e-9, "{t:?}");
        // a short at 1x: 100 coins sold at 100, gone when the price has doubled
        let r = go(&[FLAT, FLAT, (100.0, 250.0, 100.0, 240.0)], 0.0, Cfg { fee: 0.0, ..Cfg::default() }, &[(1, open(-1, None, None))]);
        assert_eq!((r.trades[0].why.as_str(), r.trades[0].out), ("Liquidated", 200.0));
        // a long at 1x can not lose it all
        let r = go(&[FLAT, FLAT, (100.0, 100.0, 1.0, 2.0)], 0.0, Cfg { fee: 0.0, ..Cfg::default() }, &[(1, open(1, None, None))]);
        assert_eq!((r.trades[0].why.as_str(), r.net), ("End", -9_800.0));
    }

    #[test]
    fn a_stop_comes_first_unless_it_fills_beyond_the_balance() {
        let cfg = Cfg { fee: 0.0, lev: 5.0, ..Cfg::default() };
        // stop at 90, the bar goes to 85: stopped, half the balance left
        let r = go(&[FLAT, FLAT, (100.0, 100.0, 85.0, 86.0)], 0.0, cfg, &[(1, open(1, Some(0.1), None))]);
        assert_eq!((r.trades[0].why.as_str(), r.trades[0].out, r.net), ("Stop", 90.0, -5_000.0));
        // the bar opens at 75, under the stop and under 80: the stop would fill at 75, the venue closes at 80
        let r = go(&[FLAT, FLAT, (75.0, 76.0, 74.0, 75.0)], 0.0, cfg, &[(1, open(1, Some(0.1), None))]);
        assert_eq!((r.trades[0].why.as_str(), r.trades[0].out, r.net), ("Liquidated", 80.0, -10_000.0));
        // a bar that reaches both the take and the liquidation: the liquidation, as a stop comes before a take
        let r = go(&[FLAT, FLAT, (100.0, 130.0, 70.0, 100.0)], 0.0, cfg, &[(1, open(1, None, Some(0.2)))]);
        assert_eq!(r.trades[0].why, "Liquidated");
    }

    #[test]
    fn a_position_closed_by_hand_ends_at_that_bars_close_and_the_run_goes_on() {
        let b = [FLAT, FLAT, (100.0, 110.0, 100.0, 110.0), (110.0, 120.0, 110.0, 120.0), (120.0, 130.0, 120.0, 130.0)];
        let (t, o, h, l, c, f) = bars(&b, 0.0);
        let mut sim = Sim::new(Market { t: &t, o: &o, h: &h, l: &l, c: &c, fund: &f }, Cfg { fee: 0.001, ..Cfg::default() }, 0);
        sim.step(0);
        sim.place(open(1, None, None));
        sim.step(1);
        sim.step(2);
        sim.close_now(1, "By hand");                      // not the bar that just ran: nothing happens
        assert_eq!(sim.position(), 1);
        sim.close_now(2, "By hand");
        assert_eq!(sim.position(), 0);
        sim.close_now(2, "By hand");                      // nothing is open any more
        sim.place(open(1, None, None));                   // the bot goes on: in again at the next open
        sim.step(3);
        sim.step(4);
        let r = sim.finish();
        assert_eq!(r.n, 2);
        let (a, z) = (&r.trades[0], &r.trades[1]);
        assert_eq!((a.why.as_str(), a.out, a.j, a.t_out), ("By hand", 110.0, 2, 2 * 3_600_000));
        assert!((a.gross - 1_000.0).abs() < 1e-9 && (a.fee - (10.0 + 11.0)).abs() < 1e-9, "{a:?}");
        // the equity at that close is the balance after the closing fee, and the next trade begins from it
        assert!((r.eq[2] - (10_000.0 + 1_000.0 - 21.0)).abs() < 1e-9, "{}", r.eq[2]);
        assert_eq!((z.why.as_str(), z.inp, z.out), ("End", 110.0, 130.0));   // bar 3 opens at 110
        assert!((r.net - (a.net + z.net)).abs() < 1e-9);
    }

    #[test]
    fn funding_can_be_left_out_and_a_trade_carries_its_levels() {
        let b = [FLAT, FLAT, FLAT, FLAT];
        let on = go(&b, 0.01, Cfg { fee: 0.0, ..Cfg::default() }, &[(1, open(1, Some(0.02), Some(0.04)))]);
        let off = go(&b, 0.01, Cfg { fee: 0.0, funding: false, ..Cfg::default() }, &[(1, open(-1, Some(0.02), Some(0.04)))]);
        assert!((on.fund - 3.0).abs() < 1e-9 && (on.net + 3.0).abs() < 1e-9, "{}", on.fund);
        assert_eq!((off.fund, off.net), (0.0, 0.0));
        assert_eq!((on.trades[0].stop, on.trades[0].take), (Some(98.0), Some(104.0)));
        assert_eq!((off.trades[0].stop, off.trades[0].take), (Some(102.0), Some(96.0)));
    }
}
