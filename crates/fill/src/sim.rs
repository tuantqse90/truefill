//! The venue that fills our orders: the order book exchange simulator of Monte (Apache 2.0, pinned in Cargo.toml).
//! This is the only file that names it. Nothing here reaches a user: no message, no field name, no serialised value.
//!
//! How it is driven:
//! * One simulator per order. It is told the instrument `OKX.TAPE`. The simulator picks its queue model from the
//!   venue prefix of the instrument, and this prefix selects the model our recordings fit: a venue that sends
//!   whole books and level changes (not order by order), whose public trades come before the book message that
//!   shows them, with no hold of its own on taker orders. Lighter's own prefix would add its account speed bump
//!   (140 ms or 300 ms) on top of the delay asked for, so `delay_ms` is the whole delay and the caller owns it.
//! * It is fed three things, in the tape's order: a whole book (`on_book_snapshot` through a market data
//!   update), level changes (every change of one moment as one message) and public trades. One exception,
//!   for a venue that sends the book first (`book_first`): Hyperliquid sends a block's book and the block's trades
//!   just after, with one time for both, and the book already shows them (measured 22 Dec 2026: 120 of 871
//!   trades). Fed as they came, the queue in front of an order would lose the same coins twice. Not so on Lighter:
//!   there 289 of 441 trades came after a book of their time too, and that book did not show them yet.
//! * Config: `OrderBookExchangeSimulatorConfig::new(delay_ms, delay_ms)`, receive clock, no fees (fees are
//!   computed by this crate, because the brief charges the taker fee on a take profit too). "Latency" there is
//!   the time from a request being sent to the moment of the market data timeline at which it takes effect:
//!   an order sent at `t` meets the book of `t + delay_ms`.
//! * A market order does not exist there: only resting limit orders and immediate-or-cancel orders with a limit
//!   price. A taker order is sent as immediate-or-cancel with a limit beyond any price (the largest number for
//!   a buy, the smallest above zero for a sell), so the limit never binds: it walks the levels and what is left
//!   expires.
//! * Time there is nanoseconds. An event stamped `t` ms is fed at `t * 1e6`; an order decided at `t` is sent at
//!   `t * 1e6 + 1`, so it comes after every event stamped `t` and before any stamped later.
//! * Quotes (`quote.rs`): one simulator for the whole stretch, fed every event once, with post-only limit orders
//!   (the venue refuses one that would take) and cancels. A quote and a cancel each have their own delay
//!   (`OrderBookExchangeSimulatorConfig::new(submit, cancel)`); everything the venue answers comes back as
//!   [`Said`], each order known by the number [`Sim::post`] gave it.

use monte_core::{ActorId, InstrumentId, InternalOrderId, OrderType, Side, TimeInForce};
use monte_engine::{BookSnapshot, MarketDataUpdate};
use monte_execution::{CancelOrderRequest, ExecutionVenue, FillLiquidity, OrderEvent, SubmitOrderRequest};
use monte_feed::{BookUpdate, FeedBookLevel, MultiLevelBookUpdate, PublicTradeUpdate, TradeUpdate};
use monte_simulator::{OrderBookExchangeSimulator, OrderBookExchangeSimulatorConfig};
use truefill_core::tape::{Book, Event};

const INSTRUMENT: &str = "OKX.TAPE";
const NS: u64 = 1_000_000;

/// One fill the venue reported.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Got {
    /// When, in ms.
    pub t: i64,
    pub price: f64,
    pub coins: f64,
}

/// What the venue said about a quote of ours (an order [`Sim::post`] sent), in the order it happened.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Said {
    /// It rests on the book from `t` on.
    Rested { id: u64, t: i64 },
    /// It was refused at `t`: resting at its price would have taken liquidity.
    Refused { id: u64, t: i64 },
    /// Its cancel took effect at `t`.
    Gone { id: u64, t: i64 },
    /// `coins` of it traded at `price` at `t`; `maker` when it was the resting side. The fill that takes the last
    /// of an order is exactly what was left of it.
    Filled { id: u64, t: i64, price: f64, coins: f64, maker: bool },
}

pub(crate) struct Sim {
    inner: OrderBookExchangeSimulator,
    instrument: InstrumentId,
    orders: u64,
    book_first: bool,
    crossed: usize,
}

fn ns(t: i64) -> u64 { (t.max(0) as u64).saturating_mul(NS) }
fn id_of(n: u64) -> InternalOrderId { InternalOrderId::from(format!("o{n}")) }
fn number(id: &InternalOrderId) -> Option<u64> { id.as_str().strip_prefix('o')?.parse().ok() }
fn side_of(side: i8) -> Side { if side > 0 { Side::Buy } else { Side::Sell } }

impl Sim {
    pub fn new(delay_ms: u64, book_first: bool) -> Self { Sim::with(delay_ms, delay_ms, book_first) }

    /// A venue where an order reaches the book `submit_ms` after it is sent and a cancel `cancel_ms` after.
    /// `book_first`: see [`crate::Cfg::book_first`].
    pub fn with(submit_ms: u64, cancel_ms: u64, book_first: bool) -> Self {
        let instrument = InstrumentId::from(INSTRUMENT);
        let mut inner = OrderBookExchangeSimulator::new(instrument.clone(), OrderBookExchangeSimulatorConfig::new(submit_ms, cancel_ms));
        // We read fills from the events; the logs would only grow.
        inner.set_log_retention(false);
        Sim { inner, instrument, orders: 0, crossed: 0, book_first }
    }

    /// The whole book as the recording had it at `t`.
    pub fn seed(&mut self, t: i64, book: &Book) {
        let side = |levels: Vec<(f64, f64)>| levels.into_iter().map(|(p, s)| FeedBookLevel::aggregate(p, s)).collect::<Vec<_>>();
        let snapshot = BookSnapshot::new(ns(t), self.instrument.clone(), side(book.bids(usize::MAX)), side(book.asks(usize::MAX)));
        self.inner.on_market_data_update(&MarketDataUpdate::book_snapshot(snapshot));
    }

    /// Events in tape order with their times. Level changes of one moment go in as one message, as the venue
    /// sent them: a message is read whole before the book is judged.
    pub fn feed(&mut self, events: &[Event], times: &[i64]) { self.feed_by(events, |i| times[i]) }

    /// The events of one moment `t` (a quote reads the recording a moment at a time).
    pub fn feed_at(&mut self, t: i64, events: &[Event]) { self.feed_by(events, |_| t) }

    fn feed_by(&mut self, events: &[Event], time: impl Fn(usize) -> i64) {
        let mut a = 0;
        while a < events.len() {
            let mut b = a + 1;
            while b < events.len() && time(b) == time(a) { b += 1; }
            // Trades that came after the last book of their moment are already gone from it on a venue that sends
            // the book first: they go in before it, so no trade is taken from a level twice.
            let trades = |e: &Event| matches!(e, Event::Trade { .. });
            let book = if self.book_first { events[a..b].iter().rposition(|e| !trades(e)).map_or(a, |k| a + k + 1) } else { b };
            self.feed_moment(&events[book..b], ns(time(a)));
            self.feed_moment(&events[a..book], ns(time(a)));
            a = b;
        }
    }

    /// Events of one moment, `at` in the venue's nanoseconds, in the order given.
    fn feed_moment(&mut self, events: &[Event], at: u64) {
        let mut i = 0;
        while i < events.len() {
            match &events[i] {
                Event::Book { bids, asks, .. } => {
                    let side = |levels: &[(f64, f64)]| levels.iter().filter(|x| x.0 > 0.0 && x.1 > 0.0).map(|x| FeedBookLevel::aggregate(x.0, x.1)).collect::<Vec<_>>();
                    let snapshot = BookSnapshot::new(at, self.instrument.clone(), side(bids), side(asks));
                    self.inner.on_market_data_update(&MarketDataUpdate::book_snapshot(snapshot));
                    i += 1;
                }
                Event::Trade { price, size, side, hidden, .. } => {
                    let trade = TradeUpdate::new(at, side_of(*side), *price, *size);
                    // A hidden order was never in the book, so its trade takes nothing from a level and moves no queue. Whoever
                    // traded with it would have met an order of ours at a better price first: those it fills, at their own price.
                    let update = if *hidden { MarketDataUpdate::public_trade_update(self.instrument.clone(), PublicTradeUpdate::Rpi(trade)) } else { MarketDataUpdate::trade_update(self.instrument.clone(), trade) };
                    self.inner.on_market_data_update(&update);
                    i += 1;
                }
                Event::Level { .. } => {
                    let mut changes = Vec::new();
                    while i < events.len() {
                        let Event::Level { side, price, size, .. } = &events[i] else { break; };
                        // A level with no price is nothing, as `Book::apply` takes it. The size before is not
                        // known to the tape and not read by the venue for a level feed.
                        if *price > 0.0 { changes.push(BookUpdate::new(at, side_of(*side), *price, 0.0, if *size > 0.0 { *size } else { 0.0 })); }
                        i += 1;
                    }
                    if !changes.is_empty() {
                        self.inner.on_market_data_update(&MarketDataUpdate::multi_level_book_update(self.instrument.clone(), MultiLevelBookUpdate::new(at, changes)));
                    }
                }
            }
        }
    }

    fn submit(&mut self, t: i64, side: i8, price: f64, coins: f64, resting: bool, post_only: bool) -> Result<(), String> {
        self.orders += 1;
        let request = SubmitOrderRequest {
            timestamp: ns(t) + 1,
            internal_order_id: id_of(self.orders),
            actor_id: ActorId::from("truefill"),
            instrument: self.instrument.clone(),
            side: side_of(side),
            order_type: if resting { OrderType::Limit } else { OrderType::Ioc },
            time_in_force: if resting { TimeInForce::Gtc } else { TimeInForce::Ioc },
            price,
            quantity: coins,
            post_only,
            reference_price: None,
        };
        self.inner.submit(request).map_err(|e| e.to_string())
    }

    /// A taker order decided at `t`: the venue acts on it `delay_ms` later.
    pub fn take(&mut self, t: i64, side: i8, coins: f64) -> Result<(), String> {
        self.submit(t, side, if side > 0 { f64::MAX } else { f64::MIN_POSITIVE }, coins, false, false)
    }

    /// A limit order that rests at `price` until it fills, decided at `t`.
    pub fn rest(&mut self, t: i64, side: i8, price: f64, coins: f64) -> Result<(), String> {
        self.submit(t, side, price, coins, true, false)
    }

    /// A quote decided at `t`: a limit order that only rests (the venue refuses it when it would take at once).
    /// Its number, by which [`Sim::said`] names it.
    pub fn post(&mut self, t: i64, side: i8, price: f64, coins: f64) -> Result<u64, String> {
        self.submit(t, side, price, coins, true, true)?;
        Ok(self.orders)
    }

    /// Take quote `id` (on `side`) off the book, decided at `t`. Until the cancel reaches the venue it can still fill.
    pub fn cancel(&mut self, t: i64, id: u64, side: i8) -> Result<(), String> {
        let request = CancelOrderRequest {
            timestamp: ns(t) + 1,
            internal_order_id: id_of(id),
            venue_order_id: None,
            actor_id: ActorId::from("truefill"),
            instrument: self.instrument.clone(),
            side: side_of(side),
        };
        self.inner.cancel(request).map_err(|e| e.to_string())
    }

    /// What the venue said since the last call, about quotes ([`Sim::post`]). A refused cancel (the order had
    /// filled or gone already) says nothing new and is left out.
    pub fn said(&mut self) -> Vec<Said> {
        if !self.inner.has_pending_events() { return Vec::new(); }
        let ms = |ts: u64| (ts / NS) as i64;
        self.inner.poll_events().into_iter().filter_map(|e| {
            let id = number(e.internal_order_id())?;
            Some(match e {
                OrderEvent::Accepted { timestamp, .. } => Said::Rested { id, t: ms(timestamp) },
                OrderEvent::Rejected { timestamp, .. } => Said::Refused { id, t: ms(timestamp) },
                OrderEvent::CancelAccepted { timestamp, .. } | OrderEvent::Expired { timestamp, .. } => Said::Gone { id, t: ms(timestamp) },
                OrderEvent::Filled { timestamp, price, quantity, liquidity, .. } =>
                    Said::Filled { id, t: ms(timestamp), price, coins: quantity, maker: liquidity != FillLiquidity::Aggressive },
                // the last two are only for a real venue (an answer that names several orders, a trade the venue takes
                // back after it reported it); the simulator never says them
                OrderEvent::CancelRejected { .. } | OrderEvent::GroupFill { .. } | OrderEvent::FillReversed { .. } => return None,
            })
        }).collect()
    }

    /// How many of the fills handed over since the last call came from the other side of the book moving to or through the order,
    /// not from a trade. The trade may follow a moment later, or the quote there would never have traded.
    pub fn crossed(&mut self) -> u64 {
        let n = self.inner.book_cross_fills().map_or(0, |f| f.count);
        let new = n.saturating_sub(self.crossed);
        self.crossed = n;
        new as u64
    }

    /// Let the venue act on everything due by `t` (after the events stamped `t`).
    pub fn settle(&mut self, t: i64) { self.inner.advance_to(ns(t) + 1); }

    /// Fills reported since the last call.
    pub fn fills(&mut self) -> Vec<Got> {
        if !self.inner.has_pending_events() { return Vec::new(); }
        self.inner.poll_events().into_iter().filter_map(|e| match e {
            OrderEvent::Filled { timestamp, price, quantity, .. } => Some(Got { t: (timestamp / NS) as i64, price, coins: quantity }),
            _ => None,
        }).collect()
    }
}
