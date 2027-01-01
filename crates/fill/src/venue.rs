//! Raw venue messages into events, so the recorder and true fill agree on what a message means.
//!
//! Each function takes one WebSocket message as the venue sent it and returns its events in the message's own
//! order, stamped with the venue's time. A message that is not about the market asked for gives nothing.
//! [`tape`] then puts a session's events in the order true fill replays them.

use serde_json::Value;
use truefill_core::tape::Event;

/// A number the venue sent as text or as a number.
fn num(v: &Value) -> Option<f64> {
    match v {
        Value::String(s) => s.parse().ok(),
        Value::Number(n) => n.as_f64(),
        _ => None,
    }
    .filter(|x: &f64| x.is_finite())
}

fn time(v: &Value) -> Option<i64> { v.as_i64().or_else(|| v.as_f64().map(|x| x as i64)) }

/// Levels as (price, size), with what has no price or size left out.
fn levels(v: &Value, price: &str, size: &str) -> Vec<(f64, f64)> {
    v.as_array().into_iter().flatten().filter_map(|x| Some((num(x.get(price)?)?, num(x.get(size)?)?))).filter(|x| x.0 > 0.0 && x.1 >= 0.0).collect()
}

/// A whole book in the order `Event::Book` wants: bids from the highest price down, asks from the lowest up,
/// empty levels left out.
fn whole(t: i64, mut bids: Vec<(f64, f64)>, mut asks: Vec<(f64, f64)>) -> Event {
    bids.retain(|x| x.1 > 0.0);
    asks.retain(|x| x.1 > 0.0);
    bids.sort_by(|a, b| b.0.total_cmp(&a.0));
    asks.sort_by(|a, b| a.0.total_cmp(&b.0));
    Event::Book { t, bids, asks }
}

/// Lighter (`wss://mainnet.zklighter.elliot.ai/stream`), channels `order_book/{market_id}` and `trade/{market_id}`.
///
/// * `subscribed/order_book` is the whole book: one `Event::Book`.
/// * `update/order_book` is the levels that changed (size 0 removes): one `Event::Level` each, all stamped with
///   the message's `timestamp`.
/// * `update/trade` is public trades (liquidations too): one `Event::Trade` each, stamped with the trade's own
///   `timestamp`. The taker bought when the maker was the ask.
/// * `subscribed/trade` replays old trades from before the session: nothing.
///
/// A missed book message leaves a wrong book until the next whole one: see [`lighter_seq`].
pub fn lighter(msg: &Value, market_id: u64) -> Vec<Event> {
    let kind = msg.get("type").and_then(Value::as_str).unwrap_or("");
    let channel = msg.get("channel").and_then(Value::as_str).unwrap_or("");
    let about = |name: &str| channel.strip_prefix(name).and_then(|x| x.strip_prefix(':').or_else(|| x.strip_prefix('/'))).is_some_and(|x| x.parse() == Ok(market_id));
    match kind {
        "subscribed/order_book" | "update/order_book" if about("order_book") => {
            let Some(book) = msg.get("order_book") else { return Vec::new(); };
            // The venue's time in ms; `last_updated_at` is the same moment in microseconds.
            let Some(t) = msg.get("timestamp").and_then(time).or_else(|| msg.get("last_updated_at").and_then(time).map(|x| x / 1000)) else { return Vec::new(); };
            let side = |name: &str| book.get(name).map(|x| levels(x, "price", "size")).unwrap_or_default();
            let (bids, asks) = (side("bids"), side("asks"));
            if kind == "subscribed/order_book" { return vec![whole(t, bids, asks)]; }
            // Asks first, then bids, as the message lists them.
            asks.into_iter().map(|(price, size)| Event::Level { t, side: -1, price, size })
                .chain(bids.into_iter().map(|(price, size)| Event::Level { t, side: 1, price, size })).collect()
        }
        // The venue lists the newest trade first, and a liquidation in both lists: by number, each once, they are in the order they
        // happened (31 Dec 2026: 3,002 of 3,002 messages with several trades). A taker that went through a price took all of it first.
        "update/trade" if about("trade") => in_order(["trades", "liquidation_trades"].iter()
            .flat_map(|k| msg.get(*k).and_then(Value::as_array).into_iter().flatten())
            .filter(|x| x.get("market_id").and_then(Value::as_u64).is_none_or(|id| id == market_id))
            .filter_map(|x| {
                let (price, size) = (num(x.get("price")?)?, num(x.get("size")?)?);
                if !(price > 0.0 && size > 0.0) { return None; }
                Some((x.get("trade_id").and_then(Value::as_u64), Event::Trade { t: time(x.get("timestamp")?)?, price, size, side: if x.get("is_maker_ask")?.as_bool()? { 1 } else { -1 }, hidden: false }))
            }).collect()),
        _ => Vec::new(),
    }
}

/// Trades by their number, each once. Without numbers they stay as they came.
fn in_order(mut list: Vec<(Option<u64>, Event)>) -> Vec<Event> {
    if list.iter().all(|x| x.0.is_some()) {
        list.sort_by_key(|x| x.0);
        list.dedup_by_key(|x| x.0);
    }
    list.into_iter().map(|x| x.1).collect()
}

/// The sequence numbers of a Lighter order book message: (`begin_nonce`, `nonce`). Each message's `begin_nonce`
/// is the `nonce` of the one before; when it is not, a message was missed and the book is wrong until the next
/// whole one.
pub fn lighter_seq(msg: &Value) -> Option<(u64, u64)> {
    let book = msg.get("order_book")?;
    Some((book.get("begin_nonce")?.as_u64()?, book.get("nonce")?.as_u64()?))
}

/// Hyperliquid (`wss://api.hyperliquid.xyz/ws`), subscriptions `l2Book` and `trades`.
///
/// * `l2Book` is the whole book as far as the venue shows it (20 levels a side unless asked otherwise): one
///   `Event::Book`, stamped with its `time`.
/// * `trades` is public trades: one `Event::Trade` each. Side `B` means the taker bought.
///
/// Takes the message whole (`{"channel": .., "data": ..}`) or only its `data`. The first `trades` message after
/// subscribing replays old trades: [`tape`] drops what comes before the first whole book.
pub fn hyperliquid(msg: &Value, coin: &str) -> Vec<Event> {
    let data = msg.get("data").unwrap_or(msg);
    if let Some(trades) = data.as_array() {
        return trades.iter().filter(|x| x.get("coin").and_then(Value::as_str) == Some(coin)).filter_map(|x| {
            let (price, size) = (num(x.get("px")?)?, num(x.get("sz")?)?);
            if !(price > 0.0 && size > 0.0) { return None; }
            let side = match x.get("side")?.as_str()? { "B" => 1, "A" => -1, _ => return None };
            Some(Event::Trade { t: time(x.get("time")?)?, price, size, side, hidden: false })
        }).collect();
    }
    if data.get("coin").and_then(Value::as_str) != Some(coin) { return Vec::new(); }
    let (Some(sides), Some(t)) = (data.get("levels").and_then(Value::as_array), data.get("time").and_then(time)) else { return Vec::new(); };
    let side = |i: usize| sides.get(i).map(|x| levels(x, "px", "sz")).unwrap_or_default();
    vec![whole(t, side(0), side(1))]
}

/// A session's events in the order true fill replays them: by the venue's time, and at equal times a trade
/// before a book event, so that a trade is never replayed after the book message that shows it gone (a venue's
/// book messages show a trade at its own time or later: on Lighter up to about 100 ms later). Book events keep
/// the order they came in. What is stamped before the first whole book is dropped: it can not be priced, and a
/// venue replays old trades when a client subscribes.
pub fn tape(mut events: Vec<Event>) -> Vec<Event> {
    events.sort_by_key(|e| (e.t(), !matches!(e, Event::Trade { .. })));
    let Some(first) = events.iter().position(|e| matches!(e, Event::Book { .. })) else { return Vec::new(); };
    events.drain(..first);
    events
}
