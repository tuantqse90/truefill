//! True fill: replay a recorded order book and price orders on it.
//!
//! A candle test fills every order at one price. This crate takes a recording of the real market (`truefill_core::tape`:
//! whole books, level changes, public trades) and says what the same orders would have paid: an order decided at
//! `t` reaches the venue `delay_ms` later, takes the best level, then the next, until it is filled.
//!
//! * [`market`]: one taker order at one moment. [`click`] and [`moments`] are the same order in USD, for the
//!   Check screen.
//! * [`check`]: every trade of a candle test priced again, and where the difference went.
//! * [`coverage`], [`stage`]: what a recording holds, and its picture.
//! * [`venue`]: raw venue messages into events.
//! * [`quote`], [`quote_paged`], [`Quoter`]: paper market making, a quoting rule (or a maker bot, [`Maker`]) whose
//!   resting orders the same venue fills (queue position, refused quotes, cancels that take time), over a recording
//!   or a live stream.
//!
//! What a recording must look like: events in time order (a time that goes back is taken as no gap, as
//! `tape::encode` stores it), a whole book first, and at equal times a trade before the book events that show it
//! gone. A live recording holds events as they came, and one venue sends them the other way round: see
//! [`Cfg::book_first`]. [`venue::tape`] sorts a session of raw events.
//!
//! How an order is filled: by an order book exchange simulator (`sim.rs`). For each order it is given the
//! recorded book as it stood 2 s before the decision, then every event up to the moment the venue acts, and
//! the order with its delay. Its fills are the answer. The result is a walk of the recorded book at that moment,
//! with one difference that is on purpose: coins a public trade has just taken, which the book has not shown
//! gone yet, are not there to be taken again.
//!
//! What is not modelled:
//! * An order is priced on the recorded market: an earlier order of the same test has not moved the book. Only orders of one
//!   moment see each other ([`orders`]): the parts of one order, and the close and the open of a reversal. Two stops at
//!   different prices that one jump of the price sets off together do not, which is a little too kind. The bar engine has
//!   one position, so that is only in a list brought from elsewhere, and its pricer puts them in line (`bring_price.rs`).
//! * A trade is closed the way the candle test closed it. If the recording reaches a trade's other level first
//!   (the take of a trade the candle test stopped), true fill does not know: a trade carries one exit level.
//! * Funding is taken as the candle test had it.

mod check;
mod quote;
mod replay;
mod sim;
mod stage;
pub mod venue;

use replay::{sound, Tape};
use serde::Serialize;
use truefill_core::tape::Book;
pub use truefill_core::tape::Event;

pub use check::{not_made, orders, Bars, Check, Load, Order, Row, Skip};
pub use quote::{pages, quote, quote_paged, quote_paged_by, Glance, Heard, Maker, Markout, Point, QFill, QuoteCfg, Quoted, Quoter, Rule, Seen, Sides, Size, Spread, Want, Why, Working, AFTER_MS, KEEP_FILLS, MOST_A_SIDE};
pub use stage::{Coverage, Gap, Stage, StageTrade};

/// A stretch with no event longer than this is a hole in the recording, unless the caller says otherwise.
pub const GAP_MS: i64 = 5_000;

/// How far before an order the venue starts replaying, so that it knows the trades the book has not shown yet.
pub(crate) const LEAD_MS: i64 = 2_000;

/// What is left of an order below this many coins is float dust, not an unfilled order.
pub(crate) const DUST: f64 = 1e-9;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Cfg {
    /// Time from the bot's decision to the venue acting on the order, in ms. It is the whole delay: the network,
    /// and any hold the venue puts on taker orders.
    pub delay_ms: u64,
    /// Taker fee as a share of notional (0.00028 = 0.028 %).
    pub taker_fee: f64,
    /// A stretch with no event longer than this is a hole: no order is priced inside one, because the book
    /// there is not known. [`GAP_MS`] unless the venue's feed is slower.
    pub gap_ms: i64,
    /// Look for a stop's or a take's price from the bar the test left in, not from the entry on. For a list of another
    /// tester: it gives the last price of a stop that moved, and before its last move that price was often reached already.
    pub exit_bar: bool,
    /// The venue sends the book of a moment first and the trades that book already shows after it, with one time
    /// for both, as Hyperliquid does. Such trades are taken in before their book, or they would count twice.
    pub book_first: bool,
    /// A price limit on every taker order. Off unless a caller sets it: the switch on the True fill screen and the study of
    /// `docs/proof-2026-12.md` do. See [`Limit`].
    pub limit: Option<Limit>,
    /// The recording has the book only now and then (OKX's lighter file: once a second), not every change of it. A stop goes off
    /// while the price runs, and the book before it is the one from before the run: too good a price. With this set, a stop gets
    /// the worse of two books the venue published: the last one before it acts, and the first one after, when that comes within so
    /// many ms. `None` for a recording that has every change.
    pub sparse_ms: Option<i64>,
}

/// A price limit on a taker order: a buy never pays above the reference by more than `share`, a sale never gets
/// below it by more. The venue takes nothing beyond the limit, and an order the book can not fill whole inside it
/// is not filled ([`FillError::Limit`]).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Limit {
    /// 0.01 = 1 %.
    pub share: f64,
    /// The reference is the book's mid when the bot decided, not the price the caller gives. A check gives the candle
    /// test's own price for each order: the entry's, the exit's, a stop's level. With no price given, the touch.
    pub mid: bool,
}

impl Cfg {
    pub fn new(delay_ms: u64, taker_fee: f64) -> Self { Cfg { delay_ms, taker_fee, gap_ms: GAP_MS, exit_bar: false, book_first: false, limit: None, sparse_ms: None } }
    pub(crate) fn delay(&self) -> i64 { i64::try_from(self.delay_ms).unwrap_or(i64::MAX) }
}

impl Default for Cfg {
    fn default() -> Self { Cfg::new(300, 0.00028) }
}

/// Why an order could not be priced.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FillError {
    /// Before the recording's first whole book or after its last event.
    Outside,
    /// In a hole of the recording.
    Gap,
    /// One side of the book is empty.
    NoBook,
    /// The best bid is at or above the best ask: a message was missed.
    Crossed,
    /// The order makes no sense: no side, or a size that is not above zero.
    BadOrder,
    /// The recorded book ran out before the order was filled. Only [`check`] says this; [`market`] returns the
    /// part that filled.
    Thin,
    /// The book could not fill the order whole inside its price limit ([`Cfg::limit`]).
    Limit,
    /// The exit's bar is in the recording to its end, and nobody traded at the stop's level or the take's price.
    Untouched,
    /// The bot turned around, and the book could not fill the close whole: the position stayed, so the open was not made.
    Turn,
    /// Under a price limit: the position before it was not closed yet, so this one was not opened.
    Held,
    /// A take's price was reached, and what traded there went to the orders waiting before it.
    Unfilled,
    /// A take was filled in part when its bar was over ([`Skip::filled`]).
    Part,
}

impl std::fmt::Display for FillError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            FillError::Outside => "That moment is outside the recording.",
            FillError::Gap => "The recording has no word from the venue at that moment.",
            FillError::NoBook => "The order book is empty on one side at that moment.",
            FillError::Crossed => "The recorded order book is crossed at that moment.",
            FillError::BadOrder => "The order needs a side and a size above zero.",
            FillError::Thin => "The order needs more of the order book than was recorded.",
            FillError::Limit => "The order book could not fill the order inside its price limit.",
            FillError::Turn => "The book was too thin to close the position, so the turn was not made.",
            FillError::Held => "The position before it was not closed yet, so this one was not opened.",
            FillError::Untouched => "Nobody traded at the order's price in that bar.",
            FillError::Unfilled => "The price got to the order, and it was not filled.",
            FillError::Part => "The order was filled only in part.",
        })
    }
}

impl std::error::Error for FillError {}

/// A taker order priced on the recording at one moment.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Fill {
    /// When the bot decided (the `t` asked for) and when the venue acted on the order (`t + delay_ms`).
    pub t: i64,
    pub t_fill: i64,
    /// 1 bought, -1 sold.
    pub side: i8,
    /// Coins asked for, coins filled, and what was left when the book ran out.
    pub coins: f64,
    pub filled: f64,
    pub left: f64,
    /// Average price paid, the last (worst) price, and the price levels used.
    pub avg: f64,
    pub worst: f64,
    pub levels: usize,
    /// The mid price when the bot decided, and when the venue acted.
    pub mid_before: f64,
    pub mid_at: f64,
    /// The best ask for a buy, the best bid for a sell, when the venue acted.
    pub touch: f64,
}

/// The best price an order on `side` meets: the lowest ask for a buy, the highest bid for a sell.
pub(crate) fn touch(book: &Book, side: i8) -> Option<f64> {
    if side > 0 { book.ask().map(|x| x.0) } else { book.bid().map(|x| x.0) }
}

pub(crate) enum Amount {
    Coins(f64),
    /// USD at the touch of the moment the bot decided.
    Usd(f64),
}

/// The order, and the touch at the moment the bot decided.
pub(crate) fn take_on(tape: &Tape, t: i64, side: i8, amount: Amount, cfg: &Cfg) -> Result<(Fill, f64), FillError> {
    take_after(tape, t, side, amount, 0.0, cfg, None)
}

/// The same for an order that comes right after another one of `ahead` coins on its side of the book, at the same moment: it
/// gets what that one leaves. `reference` is the price a [`Limit`] is counted from.
pub(crate) fn take_after(tape: &Tape, t: i64, side: i8, amount: Amount, ahead: f64, cfg: &Cfg, reference: Option<f64>) -> Result<(Fill, f64), FillError> {
    if side == 0 { return Err(FillError::BadOrder); }
    let side = side.signum();
    let n0 = tape.fresh(t, cfg.gap_ms)?;
    let before = tape.book(n0);
    sound(&before)?;
    let (Some(mid_before), Some(saw)) = (before.mid(), touch(&before, side)) else { return Err(FillError::NoBook); };
    let coins = match amount { Amount::Coins(c) => c, Amount::Usd(u) => u / saw };
    if !(coins > 0.0) || !coins.is_finite() { return Err(FillError::BadOrder); }

    let t_fill = t.saturating_add(cfg.delay());
    let n1 = tape.fresh(t_fill, cfg.gap_ms)?;
    let at = if n1 == n0 { before } else { tape.book(n1) };
    sound(&at)?;
    let (Some(mid_at), Some(touch_at)) = (at.mid(), touch(&at, side)) else { return Err(FillError::NoBook); };

    // The venue: the recorded book a little before the decision, every event up to it, the order, every event
    // until the venue acts, then the fills it reports.
    let first = tape.first.ok_or(FillError::Outside)?;
    let ns = tape.upto(t.saturating_sub(LEAD_MS)).max(first + 1).min(n0);
    let mut exch = sim::Sim::new(cfg.delay_ms, cfg.book_first);
    exch.seed(tape.at[ns - 1], &tape.book(ns));
    exch.feed(&tape.ev[ns..n0], &tape.at[ns..n0]);
    exch.take(t, side, ahead + coins).map_err(|_| FillError::BadOrder)?;
    exch.feed(&tape.ev[n0..n1], &tape.at[n0..n1]);
    exch.settle(t_fill);

    // Added up the way `Book::walk` adds a hand walk, so the two can be compared bit for bit.
    let fills = exch.fills();
    if let Some(lim) = cfg.limit {
        let r = if lim.mid { mid_before } else { reference.filter(|x| x.is_finite() && *x > 0.0).unwrap_or(saw) };
        let edge = r * (1.0 + side as f64 * lim.share);
        // a fill on the limit itself is inside it; the float noise of a sum is not a step beyond
        if fills.iter().any(|g| side as f64 * (g.price - edge) > edge.abs() * 1e-12) { return Err(FillError::Limit); }
    }
    let (mut left, mut cost, mut worst, mut levels, mut theirs) = (coins, 0.0, f64::NAN, 0usize, ahead);
    for mut got in fills {
        if theirs > 0.0 {
            let used = theirs.min(got.coins);
            theirs -= used;
            got.coins -= used;
            if got.coins <= DUST { continue; }
        }
        cost += got.coins * got.price;
        left -= got.coins;
        worst = got.price;
        levels += 1;
    }
    let left = left.max(0.0);
    let filled = coins - left;
    if !(filled > 0.0) { return Err(if ahead > 0.0 { FillError::Thin } else { FillError::NoBook }); }
    Ok((Fill { t, t_fill, side, coins, filled, left, avg: cost / filled, worst, levels, mid_before, mid_at, touch: touch_at }, saw))
}

/// A taker order of `coins` decided at `t`: `side` 1 buys, -1 sells. The venue acts on it `cfg.delay_ms` later.
pub fn market(events: &[Event], t: i64, side: i8, coins: f64, cfg: &Cfg) -> Result<Fill, FillError> {
    take_on(&Tape::new(events), t, side, Amount::Coins(coins), cfg).map(|x| x.0)
}

/// The Check screen's "click the book": an order of `usd` at time `t`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Click {
    /// The price on screen at the click: the touch at `t` (the best ask for a buy, the best bid for a sell).
    pub saw: f64,
    /// The mid price at the click.
    pub mid: f64,
    /// Average fill price.
    pub got: f64,
    /// USD lost against `saw` (a gain is negative), and the same in bps of `saw`.
    pub cost: f64,
    pub bps: f64,
    pub levels: usize,
    /// Coins ordered (`usd / saw`), USD filled, and coins left when the book ran out.
    pub coins: f64,
    pub filled_usd: f64,
    pub left: f64,
    pub t_fill: i64,
}

pub(crate) fn click_on(tape: &Tape, t: i64, side: i8, usd: f64, cfg: &Cfg) -> Result<Click, FillError> {
    let (f, saw) = take_on(tape, t, side, Amount::Usd(usd), cfg)?;
    let s = f.side as f64;
    Ok(Click { saw, mid: f.mid_before, got: f.avg, cost: s * (f.avg - saw) * f.filled, bps: s * (f.avg / saw - 1.0) * 1e4, levels: f.levels,
        coins: f.coins, filled_usd: f.avg * f.filled, left: f.left, t_fill: f.t_fill })
}

pub fn click(events: &[Event], t: i64, side: i8, usd: f64, cfg: &Cfg) -> Result<Click, FillError> {
    click_on(&Tape::new(events), t, side, usd, cfg)
}

/// The same order at every `every_ms` of the recording: the screen's "Average moment" and "Worst moment".
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Moments {
    /// Moments priced in full.
    pub n: usize,
    /// The average cost and the worst cost in bps, and when the worst was.
    pub avg_bps: f64,
    pub worst_bps: f64,
    pub worst_t: i64,
    /// Moments where the book ran out before the order was filled. They are not in the figures above.
    pub thin: usize,
    /// The step really used: wider than asked when the recording has more than [`MAX_MOMENTS`] steps.
    pub every_ms: i64,
}

/// The most moments one call prices.
pub const MAX_MOMENTS: i64 = 20_000;

pub fn moments(events: &[Event], side: i8, usd: f64, cfg: &Cfg, every_ms: i64) -> Moments {
    let tape = Tape::new(events);
    let mut out = Moments { n: 0, avg_bps: 0.0, worst_bps: 0.0, worst_t: 0, thin: 0, every_ms: every_ms.max(1) };
    let (Some(from), Some(to)) = (tape.from(), tape.to()) else { return out; };
    out.every_ms = out.every_ms.max((to - from) / MAX_MOMENTS + 1);
    let (mut t, mut sum) = (from, 0.0);
    while t <= to {
        if let Ok(c) = click_on(&tape, t, side, usd, cfg) {
            if c.left > DUST { out.thin += 1; } else {
                if out.n == 0 || c.bps > out.worst_bps { out.worst_bps = c.bps; out.worst_t = t; }
                out.n += 1;
                sum += c.bps;
            }
        }
        t += out.every_ms;
    }
    if out.n > 0 { out.avg_bps = sum / out.n as f64; }
    out
}

/// What the same order costs at each `every_ms` of the recording: `(t, bps)`, with `None` where it can not be
/// priced in full (a hole, a broken book, or a book too thin for the order). The strip under the Check screen's
/// book; [`moments`] is its summary.
pub fn costs(events: &[Event], side: i8, usd: f64, cfg: &Cfg, every_ms: i64) -> Vec<(i64, Option<f64>)> {
    let tape = Tape::new(events);
    let (Some(from), Some(to)) = (tape.from(), tape.to()) else { return Vec::new(); };
    let every = every_ms.max(1).max((to - from) / MAX_MOMENTS + 1);
    let (mut t, mut out) = (from, Vec::new());
    while t <= to {
        out.push((t, click_on(&tape, t, side, usd, cfg).ok().filter(|c| c.left <= DUST).map(|c| c.bps)));
        t += every;
    }
    out
}

/// Every trade of a candle test priced again on the recording. `bars_step_ms` is the length of one bar.
pub fn check(events: &[Event], trades: &[truefill_core::engine::Trade], bars_step_ms: i64, cfg: &Cfg) -> Check {
    check::run(&Tape::new(events), trades, bars_step_ms, cfg, None)
}

/// [`check`] under a price limit ([`Cfg::limit`]), counted from the candles: every order from the last trade the bot
/// knew when it decided, and every exit tried until it is sold (see `check.rs`, `sell`).
pub fn check_bars(events: &[Event], trades: &[truefill_core::engine::Trade], bars: &Bars, cfg: &Cfg) -> Check {
    check::run(&Tape::new(events), trades, bars.step, cfg, Some(bars))
}

/// The same check on a recording too long to hold at once (a day of a busy market is twenty million events):
/// `load(from, to)` hands over the events of a stretch, from the last whole book at or before `from` on, and the
/// check asks for the moments around each order and walks a stop or a take forward `page_ms` at a time. Every
/// trade is priced exactly as [`check`] prices it on `load(t_in - reach, t_out + a bar + the delay + reach)`,
/// where the reach is a second more than a hole ([`Cfg::gap_ms`]). `from` and `to` of the answer are the first
/// book and the last event that were read.
pub fn check_paged(load: &mut Load, trades: &[truefill_core::engine::Trade], bars_step_ms: i64, cfg: &Cfg, page_ms: i64) -> Check {
    check::run_paged(load, trades, orders(trades), bars_step_ms, cfg, page_ms, None)
}

/// A trade that was not opened, because the position before it was still open ([`Check::busy`]).
pub fn held(trade: &truefill_core::engine::Trade) -> Check { check::held(trade) }

/// One trade of a list, as [`check_paged`] prices it among the others: `own` is its place in [`orders`] of the whole list, after
/// [`not_made`] for every trade before it that could not open, and `bars` the candles a price limit is counted from (see
/// [`check_bars`]). Under a price limit a trade that opens before [`Check::busy`] of those before it is [`held`].
pub fn check_one(load: &mut Load, trade: &truefill_core::engine::Trade, own: [Order; 2], bars_step_ms: i64, bars: Option<&Bars>, cfg: &Cfg, page_ms: i64) -> Check {
    check::run_paged(load, std::slice::from_ref(trade), vec![own], bars_step_ms, cfg, page_ms, bars)
}

/// The stretch of the recording [`check_paged`] may read for one trade: `(from, to)`.
pub fn reach(trade: &truefill_core::engine::Trade, bars_step_ms: i64, cfg: &Cfg) -> (i64, i64) {
    (trade.t_in.saturating_sub(check::pad(cfg)), check::reach(trade, bars_step_ms, cfg))
}

/// What the recording covers: first and last time, events, holes (stretches with no event longer than
/// `gap_ms`), whether it starts with a whole book.
pub fn coverage(events: &[Event], gap_ms: i64) -> Coverage { stage::coverage(events, gap_ms) }

/// The picture of the stage: the book's depth over time as a grid (`cols` time steps by `rows` price steps
/// around the mid), the mid line, the trades.
pub fn stage(events: &[Event], t0: i64, t1: i64, cols: usize, rows: usize) -> Stage { stage::stage(&Tape::new(events), t0, t1, cols, rows) }

#[cfg(test)]
mod tests {
    use super::*;

    /// The venue is not fed a recording from its start for every order: it is seeded with the recorded book
    /// `LEAD_MS` before the order and fed from there. On real data both give the same fills.
    fn short_against_whole(ev: &[Event], every: usize, name: &str) {
        let tape = Tape::new(ev);
        let cfg = Cfg::new(300, 0.0);
        let (from, to) = (tape.from().unwrap(), tape.to().unwrap());
        let (mut same, mut refused) = (0, 0);
        for t in (from..=to - 300).step_by(every) {
            for (side, coins) in [(1i8, 265.0), (-1i8, 265.0), (1i8, 2_650.0), (-1i8, 2_650.0)] {
                let Ok((short, _)) = take_on(&tape, t, side, Amount::Coins(coins), &cfg) else { refused += 1; continue; };
                let (n0, n1) = (tape.upto(t), tape.upto(t + 300));
                let mut exch = sim::Sim::new(cfg.delay_ms, cfg.book_first);
                exch.feed(&tape.ev[..n0], &tape.at[..n0]);
                exch.take(t, side, coins).unwrap();
                exch.feed(&tape.ev[n0..n1], &tape.at[n0..n1]);
                exch.settle(t + 300);
                let fills = exch.fills();
                let (mut left, mut cost) = (coins, 0.0);
                for got in &fills { cost += got.coins * got.price; left -= got.coins; }
                assert_eq!((short.avg.to_bits(), short.levels, short.left), ((cost / (coins - left)).to_bits(), fills.len(), left), "{name} at {t} side {side} coins {coins}");
                same += 1;
            }
        }
        println!("{name}: {same} orders fill the same from a book 2 s before as from the start of the recording ({refused} in holes)");
        assert!(same > 100);
    }

    #[test]
    fn a_short_replay_fills_like_a_replay_from_the_start() {
        let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/made_up_20s.tape")).expect("the 20 s recording");
        short_against_whole(&truefill_core::tape::decode(&bytes, 0).unwrap(), 130, "20 made-up seconds");
    }

    /// The same on the design's 10 minute recording, where the start is minutes and four reconnects away.
    #[test]
    fn a_short_replay_fills_like_a_replay_from_the_start_of_ten_minutes() {
        use std::io::BufRead;
        // the long recording is not in the repo: `TRUEFILL_RAW` names it
        let Ok(path) = std::env::var("TRUEFILL_RAW") else { println!("skipped: TRUEFILL_RAW names no recording"); return; };
        let Ok(file) = std::fs::File::open(&path) else { println!("skipped: {path} is not here"); return; };
        let mut ev = Vec::new();
        for line in std::io::BufReader::new(flate2::read::GzDecoder::new(file)).lines() {
            let (_, v, m): (i64, String, serde_json::Value) = serde_json::from_str(&line.unwrap()).unwrap();
            if v == "L" { ev.extend(venue::lighter(&m, 2)); }
        }
        short_against_whole(&venue::tape(ev), 4_000, "Lighter SOL, raw recording");
    }
}
