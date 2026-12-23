//! Every trade of a candle test, priced again on the recording.
//!
//! * The entry is a taker order decided at `t_in` (the open of the entry bar).
//! * A `Stop` exit: from the entry's fill to the end of the exit's bar, the first public trade at or beyond the stop
//!   level, then a taker order decided at that moment. The stop level is the trade's `out`. Lighter and Hyperliquid go by their mark price, which
//!   a recording does not have. Kuru has no stop orders: this is the sale the bot sends itself.
//! * A `Take` exit: a limit order resting at the take price (`out`) from the entry's fill on. The venue keeps
//!   its place in the queue: it fills when trades reach it through what was ahead of it, when a trade prints
//!   through its price, or when the book shows the other side at or through it. At its price or better.
//! * Any other exit is a taker order decided at `t_out` (the open of the exit bar; for `End`, the close of the
//!   last bar, one bar later).
//!
//! `true_net - candles` splits into three parts, each in USD, negative when lost:
//! * `delay`: the mid price moved between the decision and the venue acting (entry, and exits that are not a
//!   stop or a take);
//! * `stop`: a stop order's fill against its stop level, everything in it;
//! * `book`: the rest: spread and depth (the candle's price against the mid, the touch, the levels walked), a
//!   take order's better price, and the fee on the changed notional.
//!
//! A recording can be a day of a busy market: twenty million events. A trade is priced on it a stretch at a time
//! ([`Roll::Paged`]): the moments around its orders, and for a stop or a take the stretches after the entry one
//! after the other until the order is done. The answer is the one the whole recording gives at once, bit for bit
//! (`tests/paged.rs`).

use crate::replay::Tape;
use crate::{sim, take_after, Amount, Cfg, Fill, FillError, Limit, DUST, LEAD_MS};
use std::collections::HashMap;
use std::ops::Deref;
use serde::Serialize;
use truefill_core::engine::Trade;
use truefill_core::tape::{Book, Event};

/// An order a trade was a part of, as the venue got it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Order {
    /// Its whole size in coins. More than the trade's when it opened or closed other trades of the list too.
    pub coins: f64,
    /// Coins another order of the list took from the same side of the book just before it, at the same moment.
    pub ahead: f64,
}

impl Order {
    fn alone(q: f64) -> Order { Order { coins: q, ahead: 0.0 } }
}

/// The entry and the exit order of every trade of a list. Given one trade at a time, a check does not see that the book was used
/// already, so every way to check a list takes them from here.
///
/// * Trades that open at one moment, on one side and at one price are one order, and so are trades that close together: a list
///   names a position that was closed in parts once for each part. All of them get the average price of the whole.
/// * A trade that closes at the moment another opens the other way takes from the side of the book the new one needs. The close
///   goes first, the open gets what is left. It is seen by the time and the side, whatever word the exit has.
///
/// A neighbour outside the recording or in a hole of it counts though it has no price itself: its order was sent. One whose entry
/// the book did not make had no position to close, and takes nothing ([`not_made`]).
pub fn orders(trades: &[Trade]) -> Vec<[Order; 2]> {
    let entry = |t: &Trade| (t.t_in, t.side.signum(), t.inp.to_bits());
    let (mut open, mut close, mut turned) = (HashMap::new(), HashMap::new(), HashMap::<(i64, i8), f64>::new());
    for t in trades.iter().filter(|t| t.q > 0.0 && t.q.is_finite()) {
        *open.entry(entry(t)).or_insert(0.0) += t.q;
        *close.entry(exit(t)).or_insert(0.0) += t.q;
        if kind(t).is_empty() { *turned.entry((t.t_out, t.side.signum())).or_insert(0.0) += t.q; }
    }
    trades.iter().map(|t| [
        Order { coins: open.get(&entry(t)).copied().unwrap_or(t.q), ahead: turned.get(&(t.t_in, -t.side.signum())).copied().unwrap_or(0.0) },
        Order::alone(close.get(&exit(t)).copied().unwrap_or(t.q)),
    ]).collect()
}

// an order at the market has no word here: two reasons can be one order. The end of a test is a bar later than its time says
fn kind(t: &Trade) -> String { match t.why.as_str() { w @ ("Stop" | "Liquidated" | "Take" | "End") => w.to_string(), _ => String::new() } }
fn exit(t: &Trade) -> (i64, i8, u64, String) { (t.t_out, t.side.signum(), t.out.to_bits(), kind(t)) }

/// The orders of the trades after trade `i` of a list, once its entry was refused for `why`: it had no position, so its close
/// takes nothing from an open the other way at that moment. A refusal outside the recording or in a hole of it changes nothing:
/// the order was sent all the same. Every way to check a list calls this after each trade it could not open, in the list's
/// order, and so must a caller of [`crate::check_one`]. (Parts of a position that leave together stay one order of all their
/// coins: a part priced before the one refused is priced already.)
pub fn not_made(own: &mut [[Order; 2]], trades: &[Trade], i: usize, why: FillError) {
    let Some(t) = trades.get(i) else { return };
    if matches!(why, FillError::Outside | FillError::Gap) || !kind(t).is_empty() || !(t.q > 0.0) || !t.q.is_finite() { return; }
    for (u, o) in trades.iter().zip(own.iter_mut()) {
        if u.t_in == t.t_out && u.side.signum() == -t.side.signum() { o[0].ahead = if o[0].ahead - t.q > DUST { o[0].ahead - t.q } else { 0.0 }; }
    }
}

/// One trade of a candle test, priced again.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Row {
    /// Index in the trades given.
    pub i: usize,
    pub t_in: i64,
    pub side: i8,
    pub why: String,
    /// Its net on candles, and its net at true fill.
    pub candles: f64,
    pub true_net: f64,
    /// USD, negative = lost. The three parts add up to `true_net - candles`.
    pub delay: f64,
    pub stop: f64,
    pub book: f64,
    /// True prices, and when they filled.
    pub entry: f64,
    pub exit: f64,
    pub t_entry: i64,
    pub t_exit: i64,
    /// Orders sent to close it, and when the first was decided: more than one only under a price limit
    /// ([`Cfg::limit`]), where an exit is tried until it is sold.
    pub tries: u32,
    pub asked: i64,
}

/// The candles of the test: open times and closes, and the length of a bar. Under a price limit an order is counted
/// from the close of the last bar that had closed when the bot decided, the last trade it knew.
#[derive(Clone, Copy, Debug)]
pub struct Bars<'a> {
    pub t: &'a [i64],
    pub c: &'a [f64],
    pub step: i64,
    /// Where the recording ends: an order under a price limit is tried until then, and nothing after it is asked for.
    pub end: i64,
}

impl Bars<'_> {
    /// The close of the last bar closed at or before `at`.
    pub fn before(&self, at: i64) -> Option<f64> {
        let k = self.t.partition_point(|x| x.saturating_add(self.step) <= at).min(self.c.len());
        k.checked_sub(1).map(|k| self.c[k]).filter(|x| x.is_finite() && *x > 0.0)
    }
    /// The open of the first bar after `at`.
    fn next(&self, at: i64) -> Option<i64> { self.t.get(self.t.partition_point(|x| *x <= at)).copied() }
}

/// A trade that could not be priced.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Skip {
    /// Index in the trades given.
    pub i: usize,
    pub t_in: i64,
    /// Which order failed: `entry` or `exit`.
    pub at: &'static str,
    pub why: FillError,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Check {
    pub rows: Vec<Row>,
    /// Trades priced, and trades the recording can not speak for (outside it, in a hole, on a broken or too
    /// thin book).
    pub covered: usize,
    pub skipped: usize,
    pub skips: Vec<Skip>,
    /// Totals of the trades priced: net on candles, net at true fill, the share kept.
    pub candles: f64,
    pub true_net: f64,
    /// `true_net / candles` when the candle test made money on these trades.
    pub kept: Option<f64>,
    pub delay: f64,
    pub stop: f64,
    pub book: f64,
    /// The recording's span: its first whole book and its last event.
    pub from: i64,
    pub to: i64,
}

/// The events of a recording between two times, in time order, from the last whole book at or before the first
/// time on (so the book of every moment asked for is known).
pub type Load<'a> = dyn FnMut(i64, i64) -> Vec<Event> + 'a;

/// Where a check reads the recording from.
pub(crate) enum Roll<'a> {
    /// All of it, in memory.
    Whole(&'a Tape<'a>),
    /// A stretch at a time, up to `hi`: nothing after `hi` is ever asked for, as if the recording ended there.
    Paged { load: &'a mut Load<'a>, hi: i64, page: i64, pad: i64, span: (i64, i64) },
}

/// A tape a check holds for a while: the whole recording, or one stretch of it.
pub(crate) enum Held<'a> {
    Whole(&'a Tape<'a>),
    Own(Box<Tape<'static>>),
}

impl<'a> Deref for Held<'a> {
    type Target = Tape<'a>;
    fn deref(&self) -> &Tape<'a> {
        match self { Held::Whole(t) => t, Held::Own(t) => t }
    }
}

/// How far around an order a stretch reaches: longer than a hole, so that silence up to a stretch's end with
/// events after it IS a hole, and the venue replay has its lead.
pub(crate) fn pad(cfg: &Cfg) -> i64 { cfg.gap_ms.max(LEAD_MS).saturating_add(1_000) }

impl<'a> Roll<'a> {
    pub fn paged(load: &'a mut Load<'a>, hi: i64, page_ms: i64, cfg: &Cfg) -> Roll<'a> {
        let pad = pad(cfg);
        Roll::Paged { load, hi, page: page_ms.max(1), pad, span: (i64::MAX, i64::MIN) }
    }

    /// The stretch `[from, to]`, cut at `hi`: the tape and the time its knowledge ends at.
    fn get(&mut self, from: i64, to: i64) -> (Held<'a>, i64) {
        match self {
            Roll::Whole(t) => (Held::Whole(*t), i64::MAX),
            Roll::Paged { load, hi, span, .. } => {
                let to = to.min(*hi);
                let mut ev = load(from, to);
                // a reader that hands over more than it was asked is cut: a stretch ends where it says it ends
                let n = ev.partition_point(|e| e.t() <= to);
                ev.truncate(n);
                let tape = Tape::owned(ev);
                if let (Some(a), Some(b)) = (tape.from(), tape.to()) { *span = (span.0.min(a), span.1.max(b)); }
                (Held::Own(Box::new(tape)), to)
            }
        }
    }

    /// The recording around an order decided at `t` that the venue acts on at `t1`.
    fn near(&mut self, t: i64, t1: i64) -> (Held<'a>, i64) {
        let pad = match self { Roll::Paged { pad, .. } => *pad, _ => 0 };
        self.get(t.saturating_sub(pad), t1.saturating_add(pad))
    }

    /// The first stretch of a walk forward from `t0`: what came before `t0` and the moments after it. It reaches
    /// further than a hole whatever the page, so its silence can be told from the recording's end.
    fn from(&mut self, t0: i64) -> (Held<'a>, i64) {
        let (pad, page) = match self { Roll::Paged { pad, page, .. } => (*pad, *page), _ => (0, 0) };
        self.get(t0.saturating_sub(pad), t0.saturating_add(page.max(pad)))
    }

    /// The stretch after the one that ended at `end`; its moments are those after `end`. `None` at the end of the
    /// recording.
    fn next(&mut self, end: i64) -> Option<(Held<'a>, i64)> {
        let (hi, page) = match self { Roll::Paged { hi, page, .. } => (*hi, *page), _ => return None };
        if end >= hi { return None; }
        Some(self.get(end, end.saturating_add(page)))
    }

    /// Whether the recording goes on after `end`, the end of a stretch that was silent to its last moment.
    fn later(&mut self, end: i64) -> bool {
        let mut at = end;
        while let Some((tape, to)) = self.next(at) {
            if tape.to().is_some_and(|t| t > end) { return true; }
            at = to;
        }
        false
    }

    /// The first whole book and the last event of what was read.
    pub fn span(&self) -> (i64, i64) {
        match self {
            Roll::Whole(t) => (t.from().unwrap_or(0), t.to().unwrap_or(0)),
            Roll::Paged { span, .. } => if span.0 <= span.1 { *span } else { (0, 0) },
        }
    }
}

/// `Outside` from a stretch that was silent to its end, about a moment after its first book, is "the recording
/// has a hole there" when the recording goes on later: the whole recording would have shown the hole.
fn seen_whole<T>(roll: &mut Roll, r: Result<T, FillError>, began: bool, end: i64) -> Result<T, FillError> {
    match r {
        Err(FillError::Outside) if began && roll.later(end) => Err(FillError::Gap),
        r => r,
    }
}

fn blank() -> Check {
    Check { rows: Vec::new(), covered: 0, skipped: 0, skips: Vec::new(), candles: 0.0, true_net: 0.0, kept: None, delay: 0.0, stop: 0.0, book: 0.0, from: 0, to: 0 }
}

impl Check {
    fn add(&mut self, i: usize, tr: &Trade, r: Result<Row, (&'static str, FillError)>) {
        match r {
            Ok(row) => {
                self.candles += row.candles;
                self.true_net += row.true_net;
                self.delay += row.delay;
                self.stop += row.stop;
                self.book += row.book;
                self.rows.push(row);
            }
            Err((at, why)) => self.skips.push(Skip { i, t_in: tr.t_in, at, why }),
        }
    }

    fn done(mut self) -> Check {
        self.covered = self.rows.len();
        self.skipped = self.skips.len();
        if self.candles > 0.0 { self.kept = Some(self.true_net / self.candles); }
        self
    }
}

pub(crate) fn run(tape: &Tape, trades: &[Trade], bars_step_ms: i64, cfg: &Cfg, bars: Option<&Bars>) -> Check {
    let mut out = blank();
    (out.from, out.to) = (tape.from().unwrap_or(0), tape.to().unwrap_or(0));
    let mut own = orders(trades);
    for (i, tr) in trades.iter().enumerate() {
        let r = price(&mut Roll::Whole(tape), i, tr, own[i], bars_step_ms, cfg, bars);
        if let Err(("entry", why)) = r { not_made(&mut own, trades, i, why); }
        out.add(i, tr, r);
    }
    out.done()
}

/// The last moment a trade's check can ask about: its exit, a bar more for an `End`, the delay, and the reach of
/// a stretch.
pub(crate) fn reach(tr: &Trade, bars_step_ms: i64, cfg: &Cfg) -> i64 {
    tr.t_out.saturating_add(bars_step_ms.max(0)).saturating_add(cfg.delay()).saturating_add(pad(cfg))
}

/// The same check with the recording read a stretch at a time. Each trade is priced as if the recording were
/// `load(t_in - pad, reach)`: nothing after its reach is asked for.
pub(crate) fn run_paged(load: &mut Load, trades: &[Trade], mut own: Vec<[Order; 2]>, bars_step_ms: i64, cfg: &Cfg, page_ms: i64, bars: Option<&Bars>) -> Check {
    let mut out = blank();
    let mut span = (i64::MAX, i64::MIN);
    for (i, tr) in trades.iter().enumerate() {
        let o = own[i];
        // an exit under a price limit is tried until it is sold: as far as the recording goes. Never further: a reader answers
        // for any time, with nothing, and a walk to the end of time does not end
        // A take is left alone by the limit (the Kuru study's rule): it rests as far as without one, so it gets the same price
        // or none, never a fill days after its bar.
        let tried = cfg.limit.is_some() && tr.why != "Take";
        let hi = reach(tr, bars_step_ms, cfg).max(match (tried, bars) { (true, Some(b)) => b.end, _ => i64::MIN });
        let mut roll = Roll::paged(&mut *load, hi, page_ms, cfg);
        let r = price(&mut roll, i, tr, o, bars_step_ms, cfg, bars);
        if let Err(("entry", why)) = r { not_made(&mut own, trades, i, why); }
        let s = roll.span();
        if s != (0, 0) { span = (span.0.min(s.0), span.1.max(s.1)); }
        out.add(i, tr, r);
    }
    if span.0 <= span.1 { (out.from, out.to) = span; }
    out.done()
}

/// A taker order that must fill whole. `reference` is the candle test's own price for it, what a price limit
/// ([`Cfg::limit`], off unless set) is counted from.
fn whole(roll: &mut Roll, t: i64, side: i8, o: Order, reference: f64, cfg: &Cfg) -> Result<Fill, FillError> {
    let (tape, end) = roll.near(t, t.saturating_add(cfg.delay()));
    let r = take_after(&tape, t, side, Amount::Coins(o.coins), o.ahead, cfg, Some(reference)).map(|x| x.0);
    let f = seen_whole(roll, r, tape.from().is_some_and(|f| f <= t), end)?;
    if f.left > DUST { return Err(FillError::Thin); }
    Ok(f)
}

/// An exit, sold whole. Under a price limit it is tried until it is, the rule of the Kuru study (docs/proof-2026-12.md):
/// at once, once more when the refusal is known (one delay later), then with twice the limit; then the same three at
/// the open of every next bar, from that bar's reference, while there are bars. What is still not sold when the
/// recording ends is [`FillError::Limit`]. Without a limit: one order, as always. The fill, the orders sent, when the
/// first was decided.
fn sell(roll: &mut Roll, at: i64, side: i8, o: Order, reference: f64, bars: Option<&Bars>, cfg: &Cfg) -> Result<(Fill, u32, i64), FillError> {
    let Some(lim) = cfg.limit else { return whole(roll, at, side, o, reference, cfg).map(|f| (f, 1, at)) };
    let wider = Cfg { limit: Some(Limit { share: lim.share * 2.0, ..lim }), ..*cfg };
    let (mut t, mut r, mut tries) = (at, reference, 0u32);
    loop {
        for (k, c) in [(0i64, cfg), (1, cfg), (2, &wider)] {
            tries += 1;
            match whole(roll, t.saturating_add(k * cfg.delay()), side, o, r, c) {
                Ok(f) => return Ok((f, tries, at)),
                Err(FillError::Limit) => {}
                // past the recording's end after a refusal: still not sold when it ends
                Err(FillError::Outside) if tries > 1 => return Err(FillError::Limit),
                Err(e) => return Err(e),
            }
        }
        let Some(next) = bars.and_then(|b| b.next(t)) else { return Err(FillError::Limit) };
        r = bars.and_then(|b| b.before(next)).unwrap_or(r);
        t = next;
    }
}

/// The book is walked for the orders the trade was a part of ([`orders`]). It gets their prices, and its costs on its own size.
fn price(roll: &mut Roll, i: usize, tr: &Trade, [mut first, last]: [Order; 2], bars_step_ms: i64, cfg: &Cfg, bars: Option<&Bars>) -> Result<Row, (&'static str, FillError)> {
    let s = tr.side.signum();
    let (sf, q) = (s as f64, tr.q);
    if s == 0 || !(q > 0.0) || !q.is_finite() || !tr.inp.is_finite() || !tr.out.is_finite() { return Err(("entry", FillError::BadOrder)); }

    // under a price limit, from the last trade the bot knew (with no candles given, the candle test's own price)
    let known = |at: i64, or: f64| bars.and_then(|b| b.before(at)).unwrap_or(or);
    let r_in = known(tr.t_in, tr.inp);
    // The close of a turn goes first. One the book cannot fill whole is not made: the position stays as it was, and this open is
    // not made either, nor does it take anything. A close its price limit refused took nothing, and the open gets the whole book.
    if first.ahead > 0.0 {
        match whole(roll, tr.t_in, s, Order::alone(first.ahead), r_in, cfg) {
            Err(FillError::Thin | FillError::NoBook) => return Err(("entry", FillError::Turn)),
            Err(FillError::Limit) => first.ahead = 0.0,
            _ => {}
        }
    }
    let e = whole(roll, tr.t_in, s, first, r_in, cfg).map_err(|x| ("entry", x))?;
    // Entry: the delay is the mid's move while the order travelled, the rest is spread and depth.
    let mut delay = -sf * q * (e.mid_at - e.mid_before);
    let mut book = -sf * q * (e.avg - tr.inp) - delay;
    let mut stop = 0.0;
    // the end of the exit's bar, and a moment so near to it that a quiet market is no reason to say the recording ended
    let step = bars_step_ms.max(0);
    let closes = tr.t_out.saturating_add(step);
    let over = closes.saturating_sub((step / 20).min(cfg.gap_ms.max(0)));
    let held = if cfg.exit_bar { e.t_fill.max(tr.t_out) } else { e.t_fill };

    let (exit, t_exit, tries, asked) = match tr.why.as_str() {
        // a liquidation is the venue's stop: it sells when the price is reached; a stop is counted from its own level
        "Stop" | "Liquidated" => {
            let at = trigger(roll, held, s, tr.out, (over, closes), cfg.gap_ms).map_err(|x| ("exit", x))?;
            let (x, n, asked) = sell(roll, at, -s, last, tr.stop.filter(|_| tr.why == "Stop").unwrap_or(tr.out), bars, cfg).map_err(|x| ("exit", x))?;
            stop = sf * q * (x.avg - tr.out);
            (x.avg, x.t_fill, n, asked)
        }
        "Take" => {
            let (px, at) = rest(roll, held, -s, tr.out, last.coins, cfg).map_err(|x| ("exit", x))?;
            book += sf * q * (px - tr.out);
            (px, at, 1, held)
        }
        why => {
            let at = if why == "End" { tr.t_out.saturating_add(bars_step_ms.max(0)) } else { tr.t_out };
            let (x, n, asked) = sell(roll, at, -s, last, known(at, tr.out), bars, cfg).map_err(|x| ("exit", x))?;
            let d = sf * q * (x.mid_at - x.mid_before);
            delay += d;
            book += sf * q * (x.avg - tr.out) - d;
            (x.avg, x.t_fill, n, asked)
        }
    };

    // The fee is paid on the true notional at entry and at exit; funding stays as the candle test had it.
    let fee = cfg.taker_fee * q * (e.avg + exit);
    book -= fee - tr.fee;
    let true_net = sf * q * (exit - e.avg) - fee - tr.fund;
    Ok(Row { i, t_in: tr.t_in, side: s, why: tr.why.clone(), candles: tr.net, true_net, delay, stop, book, entry: e.avg, exit, t_entry: e.t_fill, t_exit, tries, asked })
}

/// What a walk forward has seen of the recording's clock: the last event, and the holes it passed.
struct Seen {
    last: Option<i64>,
    holes: Vec<(i64, i64)>,
    gap_ms: i64,
}

impl Seen {
    /// `last` is the event before the walk's first moment, when the recording has one.
    fn new(last: Option<i64>, gap_ms: i64) -> Seen { Seen { last, holes: Vec::new(), gap_ms } }

    /// A new moment `m` is walked into. True when it is the first after a hole: what happened inside the hole is
    /// not known.
    fn moment(&mut self, m: i64) -> bool {
        let hole = self.last.filter(|p| m - p > self.gap_ms);
        if let Some(p) = hole { self.holes.push((p, m)); }
        self.last = Some(m);
        hole.is_some()
    }

    /// Whether `t`, a time the walk has passed, is a moment the recording can speak for.
    fn fresh(&self, t: i64) -> Result<(), FillError> {
        if self.last.is_none_or(|l| t > l) { return Err(FillError::Outside); }
        if self.holes.iter().any(|(p, q)| t > *p && t < *q) { return Err(FillError::Gap); }
        Ok(())
    }

    /// Whether the walk can say that nothing happened up to `over`: it was seen to then, and without a hole.
    fn all(&self, over: i64) -> Result<(), FillError> {
        if self.last.is_none_or(|l| l < over) { return Err(FillError::Outside); }
        if !self.holes.is_empty() { return Err(FillError::Gap); }
        Ok(())
    }
}

/// The first public trade from `t0` on at or beyond `level`, the stop of a position on `side` (1 long: the price falls to it,
/// -1 short: the price rises to it), before `closes`, the end of the bar the candle test was stopped in. A trade after it is
/// another bar's. When the recording was seen to `over`, just before that end, it can say that nobody traded there.
///
/// Not the first quote there: a candle is made of trades, and the book gets to a level before anybody trades at it, sometimes
/// minutes before. A stop sent then was filled at its own level, which no venue gives (22 Dec 2026: on Kuru's MON 26 bps a stop).
fn trigger(roll: &mut Roll, t0: i64, side: i8, level: f64, (over, closes): (i64, i64), gap_ms: i64) -> Result<i64, FillError> {
    let beyond = |p: f64| if side > 0 { p <= level } else { p >= level };
    let traded = |e: &Event| matches!(e, Event::Trade { price, .. } if beyond(*price));
    // The touch the exit order would meet: the best bid for a long's sell, the best ask for a short's buy.
    let touched = |b: &Book| !b.is_empty() && !b.crossed() && crate::touch(b, -side).is_some_and(beyond);
    let (mut tape, mut end) = roll.from(t0);
    let mut i = tape.upto(t0);
    // a trade of the very moment the position was there counts
    if t0 < closes && (0..i).rev().take_while(|&k| tape.at[k] == t0).any(|k| traded(&tape.ev[k])) { return Ok(t0); }
    let mut book = tape.book(i);
    let mut seen = Seen::new(i.checked_sub(1).map(|n| tape.at[n]), gap_ms);
    let mut after_hole = false;
    loop {
        while i < tape.ev.len() {
            let e = &tape.ev[i];
            if tape.at[i] >= closes {
                // a silence across the end of the bar may be a hole in it; one that begins after `over` is not
                if seen.last.is_none_or(|l| l < over) { seen.moment(tape.at[i]); }
                return seen.all(over).and(Err(FillError::Untouched));
            }
            if seen.last != Some(tape.at[i]) { after_hole = seen.moment(tape.at[i]); }
            book.apply(e);
            // Right after a hole the level was reached somewhere inside it, by a trade nobody recorded: when and at what
            // price is not known. The book is judged once a moment's events are all in: half a message can look crossed.
            // (A stretch ends between two moments, never inside one.)
            let moment_done = i + 1 == tape.ev.len() || tape.at[i + 1] > tape.at[i];
            if after_hole && (traded(e) || (moment_done && touched(&book))) { return Err(FillError::Gap); }
            if traded(e) { return Ok(tape.at[i]); }
            i += 1;
        }
        let Some((next, to)) = roll.next(end) else { return seen.all(over).and(Err(FillError::Untouched)) };
        i = next.upto(end);
        (tape, end) = (next, to);
    }
}

/// A limit order on `side` resting at `price` from `t0` on, until it is filled whole: its average price and the
/// time of its last fill.
fn rest(roll: &mut Roll, t0: i64, side: i8, price: f64, coins: f64, cfg: &Cfg) -> Result<(f64, i64), FillError> {
    if !(price > 0.0) { return Err(FillError::BadOrder); }
    let (mut tape, mut end) = roll.from(t0);
    let n0 = seen_whole(roll, tape.fresh(t0, cfg.gap_ms), tape.from().is_some_and(|f| f <= t0), end)?;
    let first = tape.first.ok_or(FillError::Outside)?;
    let ns = tape.upto(t0.saturating_sub(LEAD_MS)).max(first + 1).min(n0);
    let mut exch = sim::Sim::new(cfg.delay_ms, cfg.book_first);
    exch.seed(tape.at[ns - 1], &tape.book(ns));
    exch.feed(&tape.ev[ns..n0], &tape.at[ns..n0]);
    exch.rest(t0, side, price, coins).map_err(|_| FillError::BadOrder)?;

    let mut order = Resting { coins, left: coins, cost: 0.0, last: t0 };
    let mut seen = Seen::new(n0.checked_sub(1).map(|n| tape.at[n]), cfg.gap_ms);
    let mut i = n0;
    loop {
        while i < tape.ev.len() {
            // One moment's events at a time, so a fill is known as soon as it happens.
            let mut j = i + 1;
            while j < tape.ev.len() && tape.at[j] == tape.at[i] { j += 1; }
            exch.feed(&tape.ev[i..j], &tape.at[i..j]);
            let after_hole = seen.moment(tape.at[i]);
            if let Some(done) = order.absorb(&mut exch, &seen, Some((tape.at[i], after_hole)))? { return Ok(done); }
            i = j;
        }
        let Some((next, to)) = roll.next(end) else { break };
        i = next.upto(end);
        (tape, end) = (next, to);
    }
    if let Some(to) = seen.last {
        exch.settle(to);
        if let Some(done) = order.absorb(&mut exch, &seen, None)? { return Ok(done); }
    }
    Err(FillError::Outside)
}

/// A resting order as its fills come in.
struct Resting {
    coins: f64,
    left: f64,
    cost: f64,
    last: i64,
}

impl Resting {
    /// Take the fills the venue reported since the last call (`now` is the moment just fed, and whether it is
    /// the first after a hole). Once the order is filled whole: its average price and the time of its last fill.
    fn absorb(&mut self, exch: &mut sim::Sim, seen: &Seen, now: Option<(i64, bool)>) -> Result<Option<(f64, i64)>, FillError> {
        for got in exch.fills() {
            // A fill at the first events after a hole happened somewhere inside it. One on arrival must be at a
            // moment the recording can speak for.
            match now {
                Some((m, after_hole)) if got.t == m => { if after_hole { return Err(FillError::Gap); } }
                _ => seen.fresh(got.t)?,
            }
            self.cost += got.coins * got.price;
            self.left -= got.coins;
            self.last = got.t;
        }
        if self.left > DUST { return Ok(None); }
        Ok(Some((self.cost / (self.coins - self.left.max(0.0)), self.last)))
    }
}
