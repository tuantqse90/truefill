//! Lighter (zkLighter mainnet). Measured on 11 Dec 2026:
//!
//! * 60 requests a minute from one address: one request at a time, 1.1 s between two starts.
//! * `GET /orderBookDetails` with no id lists every market with its last price, daily volume and open interest.
//! * `GET /candles` serves at most 500 candles an answer, for every timeframe, back to the first trade of the
//!   market (SOL: 17 Jan 2025, 1m included). It returns the candles with `start <= t < end`, and when `count_back`
//!   asks for more than that it adds older ones, so every answer is cut to the window here. The older path
//!   `/candlesticks` answers 403 and is not used.
//! * `GET /fundings` takes SECONDS, returns the hours with `start + 3600 <= timestamp < end`, at most about 750
//!   hours an answer. Percent for the hour = `rate`, negative when `direction` is `"short"`.

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::Value;

use crate::net::{busiest_first, fig, int, json_of, lock, now_ms, num, Limiter, Req};
use crate::{ceil_to, floor_to, hyperliquid::filed_under, step_ms, Bar, Error, Market, Venue, DAY, HOUR, MINUTE};

const BASE: &str = "https://mainnet.zklighter.elliot.ai";
const API: &str = "/api/v1";
/// Candles in one answer.
const PAGE: i64 = 500;
/// Hours of funding asked in one request (the venue serves about 750).
const FUNDING_PAGE: i64 = 600;

static PACE: Limiter = Limiter::new("lighter", 1_100, None, None);

/// What the calls need to know of a market: its number at the venue and when it was listed.
#[derive(Clone, Copy)]
struct Listed {
    id: i64,
    created_ms: i64,
}

static LISTED: Mutex<Option<HashMap<String, Listed>>> = Mutex::new(None);

/// The Lighter client.
#[derive(Default)]
pub struct Lighter;

impl Lighter {
    pub fn new() -> Lighter {
        Lighter
    }

    fn get(&self, path: &str, query: &str) -> Result<Value, Error> {
        let url_path = format!("{API}{path}");
        let url = if query.is_empty() { format!("{BASE}{url_path}") } else { format!("{BASE}{url_path}?{query}") };
        let body = PACE.call(&Req { url: &url, body: None, cost: 0.0, gap_ms: 0 }, || Ok(()), |reply| PACE.body(reply, &url_path))?;
        json_of(&body)
    }

    /// The venue's number for a perpetual market (its live streams are named by it): `SOL` is 2.
    pub fn market_id(&self, symbol: &str) -> Result<u64, Error> {
        self.listed(symbol).map(|m| m.id as u64)
    }

    /// The venue's number for a symbol, from the last list seen, asking for the list when it is not known yet.
    fn listed(&self, symbol: &str) -> Result<Listed, Error> {
        if let Some(m) = lock(&LISTED).as_ref().and_then(|m| m.get(symbol).copied()) {
            return Ok(m);
        }
        let v = self.get("/orderBooks", "")?;
        let rows = v["order_books"].as_array().ok_or_else(|| shape("orderBooks", &v))?;
        remember(rows);
        lock(&LISTED).as_ref().and_then(|m| m.get(symbol).copied()).ok_or_else(|| Error::Unknown(format!("Lighter has no perpetual market named {symbol}.")))
    }
}

/// Keeps the number and the listing time of every perpetual market in a list.
fn remember(rows: &[Value]) {
    let mut map = HashMap::new();
    for o in rows {
        if o["market_type"].as_str() != Some("perp") {
            continue;
        }
        if let (Some(symbol), Some(id)) = (o["symbol"].as_str(), int(&o["market_id"])) {
            map.insert(symbol.to_string(), Listed { id, created_ms: int(&o["created_at"]).unwrap_or(0) });
        }
    }
    if !map.is_empty() {
        *lock(&LISTED) = Some(map);
    }
}

fn shape(what: &str, v: &Value) -> Error {
    // The venue's own message when it sent one (`{"code": 20001, "message": "invalid param"}`), cut short.
    let said = v["message"].as_str().map(|m| format!(" (the venue says: {})", m.trim().chars().take(120).collect::<String>())).unwrap_or_default();
    Error::Shape(format!("Lighter's {what} has no list where one is expected{said}"))
}

/// Markets out of `/orderBookDetails` and, for the funding now, `/funding-rates`.
///
/// * Open interest: the venue's `open_interest` is the coins of ONE side; its `open_interest_usd` counts both
///   sides. One side is used, as on the other venues.
/// * Funding now: `/funding-rates` gives a share per 8 hours for every venue it lists; the row of `lighter` is
///   used, as percent per hour.
/// * Fees are written in percent (`liquidation_fee` is `"1.0000"`): the taker fee is `"0.0000"` today.
fn parse_markets(details: &Value, rates: Option<&Value>) -> Result<Vec<Market>, Error> {
    let rows = details["order_book_details"].as_array().ok_or_else(|| shape("orderBookDetails", details))?;
    let mut now_rate: HashMap<i64, f64> = HashMap::new();
    for r in rates.and_then(|r| r["funding_rates"].as_array()).into_iter().flatten() {
        if r["exchange"].as_str() == Some("lighter") {
            if let (Some(id), Some(rate)) = (int(&r["market_id"]), num(&r["rate"])) {
                now_rate.insert(id, rate * 100.0 / 8.0);
            }
        }
    }
    let mut out = Vec::new();
    for o in rows {
        if o["market_type"].as_str() != Some("perp") || o["status"].as_str() != Some("active") {
            continue;
        }
        let (Some(symbol), Some(id)) = (o["symbol"].as_str(), int(&o["market_id"])) else { continue };
        let price = num(&o["last_trade_price"]).filter(|p| *p > 0.0).unwrap_or_else(|| fig(&o["mark_price"]));
        let mark = num(&o["mark_price"]).unwrap_or(price);
        out.push(Market {
            venue: "lighter".into(),
            symbol: symbol.to_string(),
            name: symbol.to_string(),
            price,
            change_24h: fig(&o["daily_price_change"]) / 100.0,
            volume_24h: fig(&o["daily_quote_token_volume"]),
            funding: now_rate.get(&id).copied().unwrap_or(f64::NAN),
            open_interest: fig(&o["open_interest"]) * mark,
            taker_fee: fig(&o["taker_fee"]) / 100.0,
            price_decimals: int(&o["price_decimals"]).or_else(|| int(&o["supported_price_decimals"])).unwrap_or(0).max(0) as u32,
            size_decimals: int(&o["size_decimals"]).or_else(|| int(&o["supported_size_decimals"])).unwrap_or(0).max(0) as u32,
            stock: None,
        });
    }
    busiest_first(&mut out);
    Ok(out)
}

/// Candles out of `{"c": [{t, o, h, l, c, v, V, i}]}`: `t` in ms, `v` in coins, in any order.
fn parse_candles(v: &Value) -> Result<Vec<Bar>, Error> {
    let rows = v["c"].as_array().ok_or_else(|| shape("candles", v))?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        match (int(&r["t"]), num(&r["o"]), num(&r["h"]), num(&r["l"]), num(&r["c"]), num(&r["v"])) {
            (Some(t), Some(o), Some(h), Some(l), Some(c), Some(v)) => out.push(Bar { t, o, h, l, c, v }),
            _ => return Err(Error::Shape("a Lighter candle lacks its time or one of its prices".into())),
        }
    }
    out.sort_by_key(|b| b.t);
    out.dedup_by_key(|b| b.t);
    Ok(out)
}

/// Funding out of `{"fundings": [{timestamp (seconds), value, rate, direction}]}` as `(ms, percent)`.
/// `rate` is the percent for the hour and carries no sign: it is negative when `direction` is `"short"`.
fn parse_fundings(v: &Value) -> Result<Vec<(i64, f64)>, Error> {
    let rows = v["fundings"].as_array().ok_or_else(|| shape("fundings", v))?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        match (int(&r["timestamp"]), num(&r["rate"]), r["direction"].as_str()) {
            (Some(s), Some(rate), Some(direction)) => out.push((s * 1000, if direction == "short" { -rate } else { rate })),
            _ => return Err(Error::Shape("a Lighter funding row lacks its time, rate or direction".into())),
        }
    }
    out.sort_by_key(|e| e.0);
    out.dedup_by_key(|e| e.0);
    Ok(out)
}

impl Venue for Lighter {
    fn id(&self) -> &'static str {
        "lighter"
    }

    fn name(&self) -> &'static str {
        "Lighter"
    }

    fn timeframes(&self) -> &'static [&'static str] {
        &["1m", "5m", "15m", "1h", "4h", "1d"]
    }

    fn markets(&self) -> Result<Vec<Market>, Error> {
        let details = self.get("/orderBookDetails", "")?;
        if let Some(rows) = details["order_book_details"].as_array() {
            remember(rows);
        }
        // The list is worth having without the funding of this hour: a failure of the second call leaves it NaN.
        let rates = self.get("/funding-rates", "").ok();
        parse_markets(&details, rates.as_ref())
    }

    fn candles(&self, symbol: &str, tf: &str, from: i64, to: i64, on_page: &mut dyn FnMut(&[Bar]) -> bool) -> Result<(), Error> {
        let step = step_ms(tf).filter(|_| self.timeframes().contains(&tf)).ok_or_else(|| Error::Unknown(format!("Lighter does not serve {tf} candles.")))?;
        let m = self.listed(symbol)?;
        // Nothing exists before the market was listed: start there instead of asking for empty pages.
        let mut a = ceil_to(from.max(floor_to(m.created_ms, step)), step);
        let b = floor_to(to.min(now_ms()), step);
        while a <= b {
            let n = ((b - a) / step + 1).min(PAGE);
            let end = a + n * step;
            let v = self.get("/candles", &format!("market_id={}&resolution={tf}&start_timestamp={a}&end_timestamp={end}&count_back={n}", m.id))?;
            let mut page = parse_candles(&v)?;
            page.retain(|x| x.t >= a && x.t < end);
            if !page.is_empty() && !on_page(&page) {
                return Ok(());
            }
            a = end;
        }
        Ok(())
    }

    /// Lighter stamps each hour's funding with the hour on the clock at which it charged it, for the hour that had
    /// just ended (measured on 11 Dec 2026: the record stamped 11:00 was there, and final, at 11:26). The time
    /// returned is one minute before the stamp, so the payment lands on the bar that CLOSES at the charge, on every
    /// timeframe: the same rule as Hyperliquid and Binance. The record of an hour appears a few seconds after it
    /// (measured at 14:00 UTC that day: not there after 3 s, there after 10 s), later than the hour's candle.
    ///
    /// Until 11 Dec 2026 the stamp was returned as it is, which put the payment one bar late. A store written then
    /// is put right by [`crate::Store::refile_hour_stamps`].
    fn funding(&self, symbol: &str, from: i64, to: i64) -> Result<Vec<(i64, f64)>, Error> {
        let m = self.listed(symbol)?;
        // The stamps whose filed time is in [from, to]: hours on the clock, in seconds, first and last wanted.
        let mut a = ceil_to((from + MINUTE).max(floor_to(m.created_ms, HOUR)), HOUR) / 1000;
        let b = floor_to((to + MINUTE).min(now_ms()), HOUR) / 1000;
        let mut out = Vec::new();
        while a <= b {
            let n = ((b - a) / 3600 + 1).min(FUNDING_PAGE);
            let last = a + (n - 1) * 3600;
            let v = self.get("/fundings", &format!("market_id={}&resolution=1h&start_timestamp={}&end_timestamp={}&count_back={n}", m.id, a - 3601, last + 1))?;
            out.extend(parse_fundings(&v)?.into_iter().filter(|e| e.0 >= a * 1000 && e.0 <= last * 1000).map(|(stamp, pct)| (filed_under(stamp), pct)));
            a = last + 3600;
        }
        out.retain(|e| e.0 >= from && e.0 <= to);
        Ok(out)
    }

    /// Every timeframe goes back to the first trade of the market.
    fn reach(&self, _tf: &str) -> Option<i64> {
        None
    }

    fn funding_span(&self) -> i64 {
        FUNDING_PAGE * HOUR - DAY
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn markets_from_the_venue_answer() {
        // Two rows of the answer of 11 Dec 2026, cut to the fields read, plus a spot row and an inactive one.
        let details = json!({ "code": 200, "order_book_details": [
            { "symbol": "SOL", "market_id": 2, "market_type": "perp", "status": "active", "taker_fee": "0.0000", "created_at": "1737098461127",
              "size_decimals": 3, "price_decimals": 3, "mark_price": "57.390", "last_trade_price": 57.379, "daily_quote_token_volume": 36964020.602703,
              "daily_price_change": -4.313320106040649, "open_interest": 91998.272, "open_interest_usd": "10559561.660160" },
            { "symbol": "BTC", "market_id": 1, "market_type": "perp", "status": "active", "taker_fee": "0.0200", "created_at": "1737098461127",
              "supported_size_decimals": 5, "supported_price_decimals": 1, "mark_price": "46950.8", "last_trade_price": 46952.7, "daily_quote_token_volume": 736623788.57,
              "daily_price_change": -2.636414161523658, "open_interest": 1978.22749 },
            { "symbol": "MKR", "market_id": 30, "market_type": "perp", "status": "inactive", "last_trade_price": 1.0 },
            { "symbol": "ETH/USDC", "market_id": 2048, "market_type": "spot", "status": "active", "last_trade_price": 1460.0 } ] });
        let rates = json!({ "funding_rates": [ { "market_id": 2, "exchange": "binance", "symbol": "SOL", "rate": 4.847e-05 }, { "market_id": 2, "exchange": "lighter", "symbol": "SOL", "rate": 3.2e-05 } ] });
        let list = parse_markets(&details, Some(&rates)).unwrap();
        assert_eq!(list.iter().map(|m| m.symbol.as_str()).collect::<Vec<_>>(), ["BTC", "SOL"]);
        let sol = &list[1];
        assert_eq!((sol.venue.as_str(), sol.price, sol.price_decimals, sol.size_decimals, sol.taker_fee), ("lighter", 57.379, 3, 3, 0.0));
        assert!((sol.change_24h + 0.04313320106040649).abs() < 1e-12);
        assert!((sol.open_interest - 91998.272 * 57.39).abs() < 1e-6, "one side, in USD: {}", sol.open_interest);
        assert!((sol.funding - 0.0004).abs() < 1e-12, "3.2e-05 per 8 hours is 0.0004 % an hour: {}", sol.funding);
        let btc = &list[0];
        assert!(btc.funding.is_nan() && (btc.taker_fee - 0.0002).abs() < 1e-12 && btc.price_decimals == 1 && btc.size_decimals == 5);
        // Without the second answer the list still comes, funding unknown.
        assert!(parse_markets(&details, None).unwrap()[1].funding.is_nan());
        assert!(matches!(parse_markets(&json!({ "code": 20001, "message": "invalid param " }), None), Err(Error::Shape(s)) if s.contains("invalid param")));
    }

    #[test]
    fn candles_and_fundings_from_the_venue_answer() {
        let v = json!({ "code": 200, "r": "1h", "c": [
            { "t": 1796986800000i64, "o": 57.321, "h": 57.504, "l": 57.151, "c": 57.408, "v": 13161.766, "V": 754150.06, "i": 43046636630i64 },
            { "t": 1796126400000i64, "o": 73.599, "h": 74.225, "l": 73.556, "c": 73.919, "v": 21458.945, "V": 1584727.06, "i": 43018605812i64 } ] });
        let bars = parse_candles(&v).unwrap();
        assert_eq!(bars, [Bar { t: 1796126400000, o: 73.599, h: 74.225, l: 73.556, c: 73.919, v: 21458.945 }, Bar { t: 1796986800000, o: 57.321, h: 57.504, l: 57.151, c: 57.408, v: 13161.766 }]);
        assert!(parse_candles(&json!({ "c": [{ "t": 1, "o": 1.0 }] })).is_err());
        assert!(parse_candles(&json!({ "code": 20001, "message": "invalid param " })).is_err());

        let v = json!({ "code": 200, "resolution": "1h", "fundings": [
            { "timestamp": 1796979600, "value": "0.00028407", "rate": "0.0005", "direction": "short" },
            { "timestamp": 1796976000, "value": "0.00022665", "rate": "0.0004", "direction": "long" } ] });
        assert_eq!(parse_fundings(&v).unwrap(), [(1796976000000, 0.0004), (1796979600000, -0.0005)]);
        assert!(parse_fundings(&json!({ "fundings": [{ "timestamp": 1, "rate": "0.1" }] })).is_err());
    }
}
