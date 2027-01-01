//! Binance USDT perpetual futures (`fapi.binance.com`). Measured on 11 Dec 2026:
//!
//! * `klines` answers up to 1,500 candles from `startTime` on, oldest first, back to the listing of the market
//!   (SOLUSDT 1m: 14 Sep 2020). There is a candle for every interval, traded or not.
//! * `fundingRate` answers up to 1,000 settlements, oldest first; the time is a millisecond or two after the hour.
//!   It and `fundingInfo` share a limit of 500 calls in 5 minutes, so they are paced at one in 1.2 s.
//! * Open interest has no call for every market at once, so a market list carries NaN for it.
//! * Markets: `contractType` is `PERPETUAL` for crypto and `TRADIFI_PERPETUAL` for stocks and metals. Both are
//!   listed here: both are perpetual contracts quoted in USDT.
//!
//! **Binance bans the address after a burst.** The rules kept here:
//! * one request at a time, 550 ms between two starts (under 2 a second);
//! * `X-MBX-USED-WEIGHT-1M` is read on every answer: above 1,200 the pace drops to one request in five seconds,
//!   above 2,000 nothing goes out until the minute is over (the venue's limit is 2,400);
//! * a 429, a 418 or a 403 is a ban: the time it ends (`Retry-After`, or the time the answer names) is kept in
//!   memory and in `binance.banned` in the data folder, every later call returns [`Error::Banned`] at once until
//!   then, without touching the network, and nothing is tried again or by another route.

use std::collections::HashMap;

use serde_json::Value;

use crate::net::{busiest_first, fig, int, json_of, now_ms, num, query, state_dir, Limiter, Reply, Req, BINANCE_BAN};
use crate::{ceil_to, floor_to, hyperliquid::filed_under, step_ms, Bar, Error, Market, Venue, DAY, MINUTE};

const BASE: &str = "https://fapi.binance.com";
/// Candles in one answer.
pub(crate) const PAGE: usize = 1_500;
/// Settlements in one answer.
const FUNDING_PAGE: usize = 1_000;
/// Points in one answer of the figures under `/futures/data`.
pub(crate) const STAT_PAGE: usize = 500;
/// How far back the figures under `/futures/data` go.
pub(crate) const STAT_REACH: i64 = 30 * DAY;
/// The first stock perpetual was listed here (TSLAUSDT, 28 Jan 2026 14:30 UTC); metals came before it and pay no dividend.
const FIRST_STOCK: i64 = 1_769_610_600_000;
/// The gap after a call to an endpoint with its own, tighter limit (funding: 500 calls in 5 minutes).
const SLOW_GAP_MS: u64 = 1_200;

static PACE: Limiter = Limiter::new("binance", 550, None, Some(1_200));

/// The Binance futures client.
#[derive(Default)]
pub struct Binance;

impl Binance {
    /// What a regular account pays a side on a coin's contract: resting, taking.
    pub const FEES: (f64, f64) = (0.0002, 0.0005);
    /// The same on a contract that is marked `stock` (stocks, funds, metals, currencies). An offer of the venue since 31 March 2026
    /// 02:00 UTC "until further notice" (its notice "Trading Fee Discount for TradFi Perps", 4 November 2026): it can end any day.
    pub const STOCK_FEES: (f64, f64) = (0.0, 0.0004);

    pub fn new() -> Binance {
        Binance
    }

    fn get(&self, path: &str, query: &str, gap_ms: u64) -> Result<Value, Error> {
        let url = if query.is_empty() { format!("{BASE}{path}") } else { format!("{BASE}{path}?{query}") };
        let banned = || match BINANCE_BAN.until(now_ms()) {
            Some(until_ms) => Err(Error::Banned { venue: "binance".into(), until_ms }),
            None => Ok(()),
        };
        // A quick look first, so that a banned call does not even wait for its turn.
        banned()?;
        let body = PACE.call(&Req { url: &url, body: None, cost: 0.0, gap_ms }, banned, |reply| judge(reply, path, now_ms()))?;
        json_of(&body)
    }

    /// One page of one figure: the bars that open in `[from, to]`, at most [`STAT_PAGE`] of them.
    /// Under `/futures/data` the venue keeps about 30 days ([`STAT_REACH`]) and counts the calls by themselves.
    pub(crate) fn stat(&self, what: Stat, symbol: &str, tf: &str, from: i64, to: i64) -> Result<Vec<(i64, f64)>, Error> {
        let (path, field, scale) = match what {
            Stat::Interest => ("/futures/data/openInterestHist", "sumOpenInterest", 1.0),
            Stat::Accounts => ("/futures/data/globalLongShortAccountRatio", "longAccount", 100.0),
            Stat::Top => ("/futures/data/topLongShortPositionRatio", "longAccount", 100.0),
        };
        let v = self.get(path, &format!("symbol={}&period={tf}&limit={STAT_PAGE}&startTime={from}&endTime={to}", query(symbol)), SLOW_GAP_MS)?;
        parse_stat(&v, field, scale)
    }

    /// One page of the premium of the mark over the index at the close of each bar, in percent, back to the listing.
    pub(crate) fn premium(&self, symbol: &str, tf: &str, from: i64, to: i64) -> Result<Vec<(i64, f64)>, Error> {
        let v = self.get("/fapi/v1/premiumIndexKlines", &format!("symbol={}&interval={tf}&startTime={from}&endTime={to}&limit={PAGE}", query(symbol)), 0)?;
        Ok(parse_klines(&v)?.into_iter().map(|b| (b.t, b.c * 100.0)).collect())
    }

    /// One page of what takers bought and sold in each bar, read out of the candles: they carry it back to the listing,
    /// where `takerlongshortRatio` keeps 30 days. Both count the same trades.
    pub(crate) fn takers(&self, symbol: &str, tf: &str, from: i64, to: i64) -> Result<Vec<Taken>, Error> {
        let v = self.get("/fapi/v1/klines", &format!("symbol={}&interval={tf}&startTime={from}&endTime={to}&limit={PAGE}", query(symbol)), 0)?;
        parse_takers(&v)
    }
}

/// A figure of `/futures/data`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stat {
    /// Open interest in contracts, AT the time. Never its value in dollars: that grows with the price when nobody opened anything.
    Interest,
    /// Accounts that are long, in percent.
    Accounts,
    /// Top traders' positions that are long, in percent.
    Top,
}

/// One bar of Binance: its close, and the coins its takers bought and sold.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Taken {
    pub t: i64,
    pub close: f64,
    pub buy: f64,
    pub sell: f64,
}

/// Reads an answer: the body of a success; a ban for 418 (banned), 429 (too many) and 403 (the firewall's limit),
/// recorded before anything else can be sent; an error with the status for the rest (451 = region not served).
fn judge(reply: Reply, path: &str, now: i64) -> Result<Vec<u8>, Error> {
    match reply.status {
        200..=299 => Ok(reply.body),
        418 | 429 | 403 => Err(BINANCE_BAN.refuse(&reply, now, state_dir().as_deref())),
        status => Err(Error::Http { status, url_path: path.to_string() }),
    }
}

/// Decimals of a step written as text: `"0.0100"` has 2, `"1"` has 0, `"0.00001000"` has 5.
fn decimals_of(step: &str) -> Option<u32> {
    let s = step.trim();
    s.parse::<f64>().ok().filter(|x| *x > 0.0)?;
    Some(match s.split_once('.') {
        Some((_, frac)) => frac.trim_end_matches('0').len() as u32,
        None => 0,
    })
}

/// Markets out of four answers: `exchangeInfo` (which markets, their decimals), `ticker/24hr` (price, change,
/// volume), `premiumIndex` (the last funding rate) and `fundingInfo` (how many hours that rate is for: 8 when the
/// market is not listed there). The last three may be missing: their figures are then NaN.
fn parse_markets(info: &Value, tickers: Option<&Value>, premium: Option<&Value>, funding_info: Option<&Value>) -> Result<Vec<Market>, Error> {
    let symbols = info["symbols"].as_array().ok_or_else(|| Error::Shape("Binance's exchange info has no list of symbols".into()))?;
    fn by_symbol(v: Option<&Value>) -> HashMap<&str, &Value> {
        v.and_then(|v| v.as_array()).into_iter().flatten().filter_map(|r| r["symbol"].as_str().map(|s| (s, r))).collect()
    }
    let (tick, prem, hours) = (by_symbol(tickers), by_symbol(premium), by_symbol(funding_info));
    let mut out = Vec::new();
    for s in symbols {
        let perpetual = matches!(s["contractType"].as_str(), Some("PERPETUAL") | Some("TRADIFI_PERPETUAL"));
        if !perpetual || s["status"].as_str() != Some("TRADING") || s["quoteAsset"].as_str() != Some("USDT") {
            continue;
        }
        let Some(symbol) = s["symbol"].as_str() else { continue };
        let filter = |kind: &str, field: &str| s["filters"].as_array().into_iter().flatten().find(|f| f["filterType"].as_str() == Some(kind)).and_then(|f| f[field].as_str()).and_then(decimals_of);
        let t = tick.get(symbol);
        let interval_hours = hours.get(symbol).and_then(|h| num(&h["fundingIntervalHours"])).filter(|h| *h > 0.0).unwrap_or(8.0);
        let stock = s["contractType"].as_str() == Some("TRADIFI_PERPETUAL");
        out.push(Market {
            venue: "binance".into(),
            symbol: symbol.to_string(),
            name: s["baseAsset"].as_str().unwrap_or(symbol).to_string(),
            price: t.map(|t| fig(&t["lastPrice"])).unwrap_or(f64::NAN),
            change_24h: t.map(|t| fig(&t["priceChangePercent"]) / 100.0).unwrap_or(f64::NAN),
            volume_24h: t.map(|t| fig(&t["quoteVolume"])).unwrap_or(f64::NAN),
            funding: prem.get(symbol).map(|p| fig(&p["lastFundingRate"]) * 100.0 / interval_hours).unwrap_or(f64::NAN),
            open_interest: f64::NAN,
            taker_fee: if stock { Binance::STOCK_FEES.1 } else { Binance::FEES.1 },
            // The step a price or a size moves by; `pricePrecision` alone says 4 for SOL, whose prices move by 0.01.
            price_decimals: filter("PRICE_FILTER", "tickSize").or_else(|| int(&s["pricePrecision"]).map(|x| x.max(0) as u32)).unwrap_or(0),
            size_decimals: filter("LOT_SIZE", "stepSize").or_else(|| int(&s["quantityPrecision"]).map(|x| x.max(0) as u32)).unwrap_or(0),
            stock: Some(stock),
        });
    }
    busiest_first(&mut out);
    Ok(out)
}

/// Candles out of rows `[openTime, open, high, low, close, volume (coins), closeTime, quoteVolume, ...]`.
fn parse_klines(v: &Value) -> Result<Vec<Bar>, Error> {
    let rows = v.as_array().ok_or_else(|| Error::Shape(format!("Binance's candles are not a list{}", said(v))))?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        match (int(&r[0]), num(&r[1]), num(&r[2]), num(&r[3]), num(&r[4]), num(&r[5])) {
            (Some(t), Some(o), Some(h), Some(l), Some(c), Some(v)) => out.push(Bar { t, o, h, l, c, v }),
            _ => return Err(Error::Shape("a Binance candle lacks its time or one of its prices".into())),
        }
    }
    out.sort_by_key(|b| b.t);
    out.dedup_by_key(|b| b.t);
    Ok(out)
}

/// The takers' side of the same rows: field 9 is what they bought, in coins, and the rest of the volume is what they sold.
fn parse_takers(v: &Value) -> Result<Vec<Taken>, Error> {
    let rows = v.as_array().ok_or_else(|| Error::Shape(format!("Binance's candles are not a list{}", said(v))))?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        match (int(&r[0]), num(&r[4]), num(&r[5]), num(&r[9])) {
            (Some(t), Some(close), Some(all), Some(buy)) => out.push(Taken { t, close, buy, sell: (all - buy).max(0.0) }),
            _ => return Err(Error::Shape("a Binance candle lacks its time, its close or what takers bought".into())),
        }
    }
    out.sort_by_key(|x| x.t);
    out.dedup_by_key(|x| x.t);
    Ok(out)
}

/// Settlements out of `[{symbol, fundingTime, fundingRate, markPrice}]` as `(settlement ms, percent for the
/// interval)`: the rate is a share for the 8, 4 or 1 hours it covers.
fn parse_funding(v: &Value) -> Result<Vec<(i64, f64)>, Error> {
    let rows = v.as_array().ok_or_else(|| Error::Shape(format!("Binance's funding history is not a list{}", said(v))))?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        match (int(&r["fundingTime"]), num(&r["fundingRate"])) {
            (Some(t), Some(rate)) => out.push((t, rate * 100.0)),
            _ => return Err(Error::Shape("a Binance funding row lacks its time or rate".into())),
        }
    }
    out.sort_by_key(|e| e.0);
    Ok(out)
}

/// Payments at the venue's own times as the store files them: one record a minute, the sum of what was paid in it. A row that comes
/// twice, the same time and the same rate, is one payment.
fn per_minute(mut rows: Vec<(i64, f64)>) -> Vec<(i64, f64)> {
    rows.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    rows.dedup();
    let mut out: Vec<(i64, f64)> = Vec::with_capacity(rows.len());
    for (t, pct) in rows {
        let t = filed_under(t);
        match out.last_mut() {
            Some(last) if last.0 == t => last.1 += pct,
            _ => out.push((t, pct)),
        }
    }
    out
}

/// One figure of a `/futures/data` answer `[{timestamp, <field>, ...}]` as `(ms, value x scale)`.
fn parse_stat(v: &Value, field: &str, scale: f64) -> Result<Vec<(i64, f64)>, Error> {
    let rows = v.as_array().ok_or_else(|| Error::Shape(format!("Binance's {field} figures are not a list{}", said(v))))?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        match (int(&r["timestamp"]), num(&r[field])) {
            (Some(t), Some(x)) => out.push((t, x * scale)),
            _ => return Err(Error::Shape(format!("a Binance row lacks its time or {field}"))),
        }
    }
    Ok(out)
}

/// The venue's own message when it sent one (`{"code": -1121, "msg": "Invalid symbol."}`), cut short. A message
/// that names an address is left out.
fn said(v: &Value) -> String {
    match v["msg"].as_str() {
        Some(m) if !m.contains("IP") => format!(" (the venue says: {})", m.trim().chars().take(120).collect::<String>()),
        _ => String::new(),
    }
}

impl Venue for Binance {
    fn id(&self) -> &'static str {
        "binance"
    }

    fn name(&self) -> &'static str {
        "Binance"
    }

    fn timeframes(&self) -> &'static [&'static str] {
        &["1m", "5m", "15m", "1h", "4h", "1d"]
    }

    fn markets(&self) -> Result<Vec<Market>, Error> {
        let info = self.get("/fapi/v1/exchangeInfo", "", 0)?;
        // The three that follow only add figures. One that fails leaves its figures NaN, but a ban stops the list:
        // the caller must see it.
        let more = |r: Result<Value, Error>| match r {
            Ok(v) => Ok(Some(v)),
            Err(e @ Error::Banned { .. }) => Err(e),
            Err(_) => Ok(None),
        };
        let tickers = more(self.get("/fapi/v1/ticker/24hr", "", 0))?;
        let premium = more(self.get("/fapi/v1/premiumIndex", "", 0))?;
        let funding_info = more(self.get("/fapi/v1/fundingInfo", "", SLOW_GAP_MS))?;
        parse_markets(&info, tickers.as_ref(), premium.as_ref(), funding_info.as_ref())
    }

    fn candles(&self, symbol: &str, tf: &str, from: i64, to: i64, on_page: &mut dyn FnMut(&[Bar]) -> bool) -> Result<(), Error> {
        let step = step_ms(tf).filter(|_| self.timeframes().contains(&tf)).ok_or_else(|| Error::Unknown(format!("Binance does not serve {tf} candles.")))?;
        let mut a = ceil_to(from, step);
        let b = floor_to(to.min(now_ms()), step);
        let sym = query(symbol);
        while a <= b {
            let v = self.get("/fapi/v1/klines", &format!("symbol={sym}&interval={tf}&startTime={a}&endTime={b}&limit={PAGE}"), 0)?;
            let mut page = parse_klines(&v)?;
            let answered = page.len();
            page.retain(|x| x.t >= a && x.t <= b);
            let Some(last) = page.last().map(|x| x.t) else { break };
            if !on_page(&page) {
                return Ok(());
            }
            if answered < PAGE {
                break;
            }
            a = last + step;
        }
        Ok(())
    }

    /// Binance stamps the settlement, a millisecond or two after the hour, and the percent is for the whole
    /// interval it closes (8, 4 or 1 hours). The time returned is that instant rounded to the nearest minute and
    /// moved one minute back, so the payment lands on the bar that CLOSES at the settlement, on every timeframe.
    ///
    /// A stock's dividend is a payment of its own (`rateType` Special) a second after the regular one, or a few milliseconds: both
    /// fall into one minute and are added up. SPYUSDT, 18 Dec 2026 01:00 UTC: 0.0025 % and -0.3262 %.
    fn funding(&self, symbol: &str, from: i64, to: i64) -> Result<Vec<(i64, f64)>, Error> {
        let end = to.min(now_ms()) + MINUTE + MINUTE / 2;
        let mut start = from + MINUTE / 2;
        let sym = query(symbol);
        let mut out: Vec<(i64, f64)> = Vec::new();
        while start <= end {
            let v = self.get("/fapi/v1/fundingRate", &format!("symbol={sym}&startTime={start}&endTime={end}&limit={FUNDING_PAGE}"), SLOW_GAP_MS)?;
            let rows = parse_funding(&v)?;
            let Some(last) = rows.last().map(|e| e.0) else { break };
            let n = rows.len();
            out.extend(rows);
            if n < FUNDING_PAGE || last < start {
                break;
            }
            start = last + 1;
        }
        Ok(per_minute(out).into_iter().filter(|e| e.0 >= from && e.0 <= to).collect())
    }

    /// Before 0.1.8 the second payment of a minute was left out: only the stock markets have any, and the first of them was listed then.
    fn funding_way(&self) -> (u32, i64) {
        (2, FIRST_STOCK)
    }

    /// Every timeframe goes back to the listing of the market.
    fn reach(&self, _tf: &str) -> Option<i64> {
        None
    }

    fn funding_span(&self) -> i64 {
        // 1,000 settlements an answer: 41 days when a market settles every hour, most of a year at 8 hours.
        40 * DAY
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn markets_from_the_venue_answers() {
        let info = json!({ "symbols": [
            { "symbol": "SOLUSDT", "contractType": "PERPETUAL", "status": "TRADING", "baseAsset": "SOL", "quoteAsset": "USDT", "pricePrecision": 4, "quantityPrecision": 2,
              "filters": [ { "tickSize": "0.0100", "filterType": "PRICE_FILTER" }, { "filterType": "LOT_SIZE", "stepSize": "0.01" } ] },
            { "symbol": "GTCUSDT", "contractType": "PERPETUAL", "status": "TRADING", "baseAsset": "GTC", "quoteAsset": "USDT", "pricePrecision": 3, "quantityPrecision": 1, "filters": [] },
            { "symbol": "TSLAUSDT", "contractType": "TRADIFI_PERPETUAL", "status": "TRADING", "baseAsset": "TSLA", "quoteAsset": "USDT", "pricePrecision": 2, "quantityPrecision": 2, "filters": [] },
            { "symbol": "BTCUSDC", "contractType": "PERPETUAL", "status": "TRADING", "baseAsset": "BTC", "quoteAsset": "USDC" },
            { "symbol": "OLDUSDT", "contractType": "PERPETUAL", "status": "SETTLING", "baseAsset": "OLD", "quoteAsset": "USDT" },
            { "symbol": "BTCUSDT_270326", "contractType": "CURRENT_QUARTER", "status": "TRADING", "baseAsset": "BTC", "quoteAsset": "USDT" } ] });
        let tickers = json!([ { "symbol": "SOLUSDT", "lastPrice": "57.3600", "priceChangePercent": "-4.272", "quoteVolume": "1195087619.1087", "volume": "20421774.11" },
                              { "symbol": "GTCUSDT", "lastPrice": "0.300", "priceChangePercent": "1.5", "quoteVolume": "1000.0" } ]);
        let premium = json!([ { "symbol": "SOLUSDT", "markPrice": "57.38", "lastFundingRate": "0.00005356" }, { "symbol": "GTCUSDT", "lastFundingRate": "0.0001" } ]);
        let hours = json!([ { "symbol": "GTCUSDT", "fundingIntervalHours": 4 } ]);
        let list = parse_markets(&info, Some(&tickers), Some(&premium), Some(&hours)).unwrap();
        assert_eq!(list.iter().map(|m| m.symbol.as_str()).collect::<Vec<_>>(), ["SOLUSDT", "GTCUSDT", "TSLAUSDT"]);
        let sol = &list[0];
        assert_eq!((sol.name.as_str(), sol.price, sol.volume_24h, sol.price_decimals, sol.size_decimals, sol.taker_fee), ("SOL", 57.36, 1195087619.1087, 2, 2, 0.0005));
        assert!((sol.change_24h + 0.04272).abs() < 1e-12);
        assert!((sol.funding - 0.005356 / 8.0).abs() < 1e-12, "not listed in fundingInfo: the rate is for 8 hours: {}", sol.funding);
        assert!(sol.open_interest.is_nan());
        assert!((list[1].funding - 0.01 / 4.0).abs() < 1e-12, "listed with 4 hours");
        assert_eq!((list[1].price_decimals, list[1].size_decimals), (3, 1));
        assert!(list[2].price.is_nan() && list[2].funding.is_nan());
        assert_eq!(list.iter().map(|m| m.stock).collect::<Vec<_>>(), [Some(false), Some(false), Some(true)], "TSLA is a stock contract");
        assert_eq!(list.iter().map(|m| m.taker_fee).collect::<Vec<_>>(), [0.0005, 0.0005, 0.0004], "and a stock contract has its own fee");
        assert!(parse_markets(&json!({ "code": -1, "msg": "x" }), None, None, None).is_err());
        assert_eq!((decimals_of("0.0100"), decimals_of("1"), decimals_of("0.00001000"), decimals_of("x"), decimals_of("0")), (Some(2), Some(0), Some(5), None, None));
    }

    /// The one test that touches the process-wide ban. No test of this file calls the network, and no store is
    /// open here, so the ban stays in this process's memory.
    #[test]
    fn after_a_ban_every_call_is_refused_at_once_without_the_network() {
        let reply = |status: u16, retry_after: Option<i64>| Reply { status, body: b"{}".to_vec(), retry_after, used_weight: None };
        let now = now_ms();
        assert_eq!(judge(reply(200, None), "/fapi/v1/klines", now), Ok(b"{}".to_vec()));
        assert_eq!(judge(reply(400, None), "/fapi/v1/klines", now), Err(Error::Http { status: 400, url_path: "/fapi/v1/klines".into() }));
        assert_eq!(judge(reply(451, None), "/fapi/v1/klines", now), Err(Error::Http { status: 451, url_path: "/fapi/v1/klines".into() }));
        assert_eq!(crate::banned_until("binance"), None, "a plain error is not a ban");

        // 418 with Retry-After: 90: banned for 90 seconds from the answer.
        let until = now + 90_000;
        assert_eq!(judge(reply(418, Some(90)), "/fapi/v1/klines", now), Err(Error::Banned { venue: "binance".into(), until_ms: until }));
        assert_eq!(crate::banned_until("binance"), Some(until));

        // Every call of the client now returns the ban, without waiting for its turn and without a request.
        let b = Binance::new();
        let started = std::time::Instant::now();
        let banned = Error::Banned { venue: "binance".into(), until_ms: until };
        assert_eq!(b.markets().unwrap_err(), banned);
        assert_eq!(b.candles("SOLUSDT", "1h", now - 10 * DAY, now, &mut |_| true).unwrap_err(), banned);
        assert_eq!(b.funding("SOLUSDT", now - 10 * DAY, now).unwrap_err(), banned);
        assert_eq!(b.stat(Stat::Interest, "SOLUSDT", "1h", now - 10 * DAY, now).unwrap_err(), banned);
        assert_eq!(b.premium("SOLUSDT", "1h", now - 10 * DAY, now).unwrap_err(), banned);
        assert_eq!(b.takers("SOLUSDT", "1h", now - 10 * DAY, now).unwrap_err(), banned);
        assert_eq!(crate::venue("binance").unwrap().markets().unwrap_err(), banned, "another client of the venue too");
        assert!(started.elapsed() < std::time::Duration::from_millis(250), "no call was made and nothing waited");
        // A later, shorter refusal does not shorten it.
        assert_eq!(judge(reply(429, Some(1)), "/fapi/v1/klines", now + 5), Err(banned));
        assert_eq!(crate::banned_until("binance"), Some(until));
    }

    #[test]
    fn candles_funding_and_figures_from_the_venue_answers() {
        let v = json!([ [1796954400000i64, "58.3700", "58.3900", "57.8200", "57.9100", "545133.46", 1796957999999i64, "31644612.015700", 61965, "259419.05", "15061509.619000", "0"],
                        [1796958000000i64, "57.9100", "58.0000", "57.4000", "57.4900", "655256.83", 1796961599999i64, "37727525.911700", 55864, "331458.33", "19084875.389800", "0"] ]);
        let bars = parse_klines(&v).unwrap();
        assert_eq!(bars[0], Bar { t: 1796954400000, o: 58.37, h: 58.39, l: 57.82, c: 57.91, v: 545133.46 });
        assert_eq!(bars.len(), 2);
        // The same rows give what takers did: bought is field 9, sold is the rest of the volume.
        let took = parse_takers(&v).unwrap();
        assert_eq!((took.len(), took[0].t, took[0].close, took[0].buy), (2, 1796954400000, 57.91, 259419.05));
        assert!((took[0].sell - (545133.46 - 259419.05)).abs() < 1e-9 && (took[1].buy + took[1].sell - 655256.83).abs() < 1e-9);
        assert!(parse_takers(&json!([[1796954400000i64, "1", "1", "1", "1", "5"]])).is_err(), "a row without the takers' field is not read as zero");
        assert!(matches!(parse_klines(&json!({ "code": -1121, "msg": "Invalid symbol." })), Err(Error::Shape(s)) if s.contains("Invalid symbol.")));
        assert!(matches!(parse_klines(&json!({ "code": -1003, "msg": "Way too many requests; IP(203.0.113.7) banned until 1796988200000." })), Err(Error::Shape(s)) if !s.contains("203.0.113.7")));

        let v = json!([ { "symbol": "SOLUSDT", "fundingTime": 1796745600000i64, "fundingRate": "0.00004820", "markPrice": "58.74" },
                        { "symbol": "SOLUSDT", "fundingTime": 1796774400001i64, "fundingRate": "-0.00003211", "markPrice": "56.64" } ]);
        let f = parse_funding(&v).unwrap();
        assert_eq!((f[0].0, f[1].0), (1796745600000, 1796774400001));
        assert!((f[0].1 - 0.00482).abs() < 1e-12 && (f[1].1 + 0.003211).abs() < 1e-12);
        // a stock's dividend, a second after the regular payment (SPYUSDT, 18 Dec 2026) or milliseconds after it: both are paid
        let two = |gap: i64| per_minute(vec![(1797552000001, 0.0), (1797555600001, 0.002475), (1797555600001 + gap, -0.326173), (1797580800001, 0.013812)]);
        for gap in [1_001, 11, 0] {
            assert_eq!(two(gap).iter().map(|e| e.0).collect::<Vec<_>>(), [1797552000000 - 60_000, 1797555600000 - 60_000, 1797580800000 - 60_000]);
            assert!((two(gap)[1].1 - (0.002475 - 0.326173)).abs() < 1e-12);
        }
        // the same row handed over twice is one payment
        assert_eq!(per_minute(vec![(1797555600001, 0.5), (1797555600001, 0.5)]), [(1797555540000, 0.5)]);
        // Both settlements are filed one minute before the hour they were charged at.
        assert_eq!((filed_under(f[0].0), filed_under(f[1].0)), (1796745600000 - 60_000, 1796774400000 - 60_000));

        let v = json!([ { "symbol": "SOLUSDT", "sumOpenInterest": "10308863.52", "sumOpenInterestValue": "585450345.59", "timestamp": 1796979600000i64 } ]);
        assert_eq!(parse_stat(&v, "sumOpenInterest", 1.0).unwrap(), [(1796979600000, 10308863.52)]);
        let v = json!([ { "symbol": "SOLUSDT", "longAccount": "0.7476", "longShortRatio": "2.9620", "shortAccount": "0.2524", "timestamp": 1796979600000i64 } ]);
        let ls = parse_stat(&v, "longAccount", 100.0).unwrap();
        assert!((ls[0].1 - 74.76).abs() < 1e-9);
        assert!(parse_stat(&v, "buyVol", 1.0).is_err());
    }
}
