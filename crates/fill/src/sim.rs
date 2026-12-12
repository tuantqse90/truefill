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
//!   update), level changes (every change of one moment as one message) and public trades.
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

use monte_core::{ActorId, InstrumentId, InternalOrderId, OrderType, Side, TimeInForce};
use monte_engine::{BookSnapshot, MarketDataUpdate};
use monte_execution::{ExecutionVenue, OrderEvent, SubmitOrderRequest};
use monte_feed::{BookUpdate, FeedBookLevel, MultiLevelBookUpdate, TradeUpdate};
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

pub(crate) struct Sim {
    inner: OrderBookExchangeSimulator,
    instrument: InstrumentId,
    orders: u64,
}

fn ns(t: i64) -> u64 { (t.max(0) as u64).saturating_mul(NS) }
fn side_of(side: i8) -> Side { if side > 0 { Side::Buy } else { Side::Sell } }

impl Sim {
    pub fn new(delay_ms: u64) -> Self {
        let instrument = InstrumentId::from(INSTRUMENT);
        let mut inner = OrderBookExchangeSimulator::new(instrument.clone(), OrderBookExchangeSimulatorConfig::new(delay_ms, delay_ms));
        // We read fills from the events; the logs would only grow.
        inner.set_log_retention(false);
        Sim { inner, instrument, orders: 0 }
    }

    /// The whole book as the recording had it at `t`.
    pub fn seed(&mut self, t: i64, book: &Book) {
        let side = |levels: Vec<(f64, f64)>| levels.into_iter().map(|(p, s)| FeedBookLevel::aggregate(p, s)).collect::<Vec<_>>();
        let snapshot = BookSnapshot::new(ns(t), self.instrument.clone(), side(book.bids(usize::MAX)), side(book.asks(usize::MAX)));
        self.inner.on_market_data_update(&MarketDataUpdate::book_snapshot(snapshot));
    }

    /// Events in tape order with their times. Level changes of one moment go in as one message, as the venue
    /// sent them: a message is read whole before the book is judged.
    pub fn feed(&mut self, events: &[Event], times: &[i64]) {
        let mut i = 0;
        while i < events.len() {
            let at = ns(times[i]);
            match &events[i] {
                Event::Book { bids, asks, .. } => {
                    let side = |levels: &[(f64, f64)]| levels.iter().filter(|x| x.0 > 0.0 && x.1 > 0.0).map(|x| FeedBookLevel::aggregate(x.0, x.1)).collect::<Vec<_>>();
                    let snapshot = BookSnapshot::new(at, self.instrument.clone(), side(bids), side(asks));
                    self.inner.on_market_data_update(&MarketDataUpdate::book_snapshot(snapshot));
                    i += 1;
                }
                Event::Trade { price, size, side, .. } => {
                    let trade = TradeUpdate::new(at, side_of(*side), *price, *size);
                    self.inner.on_market_data_update(&MarketDataUpdate::trade_update(self.instrument.clone(), trade));
                    i += 1;
                }
                Event::Level { .. } => {
                    let mut changes = Vec::new();
                    while i < events.len() && ns(times[i]) == at {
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

    fn submit(&mut self, t: i64, side: i8, price: f64, coins: f64, resting: bool) -> Result<(), String> {
        self.orders += 1;
        let request = SubmitOrderRequest {
            timestamp: ns(t) + 1,
            internal_order_id: InternalOrderId::from(format!("o{}", self.orders)),
            actor_id: ActorId::from("truefill"),
            instrument: self.instrument.clone(),
            side: side_of(side),
            order_type: if resting { OrderType::Limit } else { OrderType::Ioc },
            time_in_force: if resting { TimeInForce::Gtc } else { TimeInForce::Ioc },
            price,
            quantity: coins,
            post_only: false,
            reference_price: None,
        };
        self.inner.submit(request).map_err(|e| e.to_string())
    }

    /// A taker order decided at `t`: the venue acts on it `delay_ms` later.
    pub fn take(&mut self, t: i64, side: i8, coins: f64) -> Result<(), String> {
        self.submit(t, side, if side > 0 { f64::MAX } else { f64::MIN_POSITIVE }, coins, false)
    }

    /// A limit order that rests at `price` until it fills, decided at `t`.
    pub fn rest(&mut self, t: i64, side: i8, price: f64, coins: f64) -> Result<(), String> {
        self.submit(t, side, price, coins, true)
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
