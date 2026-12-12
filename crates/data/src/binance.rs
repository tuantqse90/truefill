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
const PAGE: usize = 1_500;
/// Settlements in one answer.
const FUNDING_PAGE: usize = 1_000;
/// Points in one answer of the figures under `/futures/data`.
const EXTRA_PAGE: i64 = 500;
/// How far back the figures under `/futures/data` go.
const EXTRA_REACH: i64 = 30 * DAY;
const TAKER_FEE: f64 = 0.0005;
/// The gap after a call to an endpoint with its own, tighter limit (funding: 500 calls in 5 minutes).
const SLOW_GAP_MS: u64 = 1_200;

static PACE: Limiter = Limiter::new("binance", 550, None, Some(1_200));

/// The Binance futures client.
#[derive(Default)]
pub struct Binance;

impl Binance {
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

    /// Extra series of one market over `[from, to]`, each as `(key, points)` with points `(time ms, value)`:
    ///
    /// * `oi`: open interest in USD (`openInterestHist`, `sumOpenInterestValue`), the figure AT the time;
    /// * `ls`: accounts that are long, in percent (`globalLongShortAccountRatio`, `longAccount` x 100);
    /// * `top`: top traders' positions that are long, in percent (`topLongShortPositionRatio`, `longAccount` x 100);
    /// * `buy`, `sell`: taker volume in coins over the period that STARTS at the time (`takerlongshortRatio`);
    /// * `pr`: premium of the mark over the index at the close of the period, in percent (`premiumIndexKlines`).
    ///
    /// `period` is one of `5m 15m 30m 1h 2h 4h 6h 12h 1d`; with `1m` only `pr` comes back, the others are not
    /// published that fine. The venue keeps about the last 30 days of the first five and answers 500 points a
    /// call; `from` is moved up to what it keeps. Same pace and same ban rules as every other call.
    #[allow(clippy::type_complexity)]
    pub fn extras(&self, symbol: &str, period: &str, from: i64, to: i64) -> Result<Vec<(String, Vec<(i64, f64)>)>, Error> {
        let step = period_ms(period).ok_or_else(|| Error::Unknown(format!("Binance has no figures every {period}.")))?;
        let now = now_ms();
        let to = to.min(now);
        let mut out: Vec<(String, Vec<(i64, f64)>)> = Vec::new();
        let sym = query(symbol);

        // Windows of at most 500 periods, oldest first: whatever end of a longer stretch the venue would cut, a
        // window this size comes back whole.
        let windows = |from: i64| -> Vec<(i64, i64)> {
            let (mut a, b, mut w) = (ceil_to(from, step), floor_to(to, step), Vec::new());
            while a <= b {
                let last = (a + (EXTRA_PAGE - 1) * step).min(b);
                w.push((a, last));
                a = last + step;
            }
            w
        };

        if period != "1m" {
            let kept_from = from.max(now - EXTRA_REACH + step);
            // The call, and the series read out of its answer as (key, field, scale).
            type Field = (&'static str, &'static str, f64);
            let stats: [(&str, &[Field]); 4] = [
                ("openInterestHist", &[("oi", "sumOpenInterestValue", 1.0)]),
                ("globalLongShortAccountRatio", &[("ls", "longAccount", 100.0)]),
                ("topLongShortPositionRatio", &[("top", "longAccount", 100.0)]),
                ("takerlongshortRatio", &[("buy", "buyVol", 1.0), ("sell", "sellVol", 1.0)]),
            ];
            for (name, fields) in stats {
                let path = format!("/futures/data/{name}");
                let mut series: Vec<Vec<(i64, f64)>> = vec![Vec::new(); fields.len()];
                for (a, last) in windows(kept_from) {
                    let v = self.get(&path, &format!("symbol={sym}&period={period}&limit={EXTRA_PAGE}&startTime={a}&endTime={last}"), SLOW_GAP_MS)?;
                    for (k, (_, field, scale)) in fields.iter().enumerate() {
                        series[k].extend(parse_stat(&v, field, *scale)?.into_iter().filter(|p| p.0 >= from && p.0 <= to));
                    }
                }
                for ((key, _, _), mut points) in fields.iter().zip(series) {
                    points.sort_by_key(|p| p.0);
                    points.dedup_by_key(|p| p.0);
                    out.push((key.to_string(), points));
                }
            }
        }

        let mut pr: Vec<(i64, f64)> = Vec::new();
        for (a, last) in windows(from) {
            let v = self.get("/fapi/v1/premiumIndexKlines", &format!("symbol={sym}&interval={period}&startTime={a}&endTime={last}&limit={EXTRA_PAGE}"), 0)?;
            pr.extend(parse_klines(&v)?.into_iter().filter(|b| b.t >= from && b.t <= to).map(|b| (b.t, b.c * 100.0)));
        }
        pr.sort_by_key(|p| p.0);
        pr.dedup_by_key(|p| p.0);
        out.push(("pr".to_string(), pr));
        Ok(out)
    }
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

/// Milliseconds of a period of the figures under `/futures/data` (and `1m`, which only the premium serves).
fn period_ms(period: &str) -> Option<i64> {
    Some(match period {
        "1m" => MINUTE,
        "5m" => 5 * MINUTE,
        "15m" => 15 * MINUTE,
        "30m" => 30 * MINUTE,
        "1h" => 60 * MINUTE,
        "2h" => 120 * MINUTE,
        "4h" => 240 * MINUTE,
        "6h" => 360 * MINUTE,
        "12h" => 720 * MINUTE,
        "1d" => DAY,
        _ => return None,
    })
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
        out.push(Market {
            venue: "binance".into(),
            symbol: symbol.to_string(),
            name: s["baseAsset"].as_str().unwrap_or(symbol).to_string(),
            price: t.map(|t| fig(&t["lastPrice"])).unwrap_or(f64::NAN),
            change_24h: t.map(|t| fig(&t["priceChangePercent"]) / 100.0).unwrap_or(f64::NAN),
            volume_24h: t.map(|t| fig(&t["quoteVolume"])).unwrap_or(f64::NAN),
            funding: prem.get(symbol).map(|p| fig(&p["lastFundingRate"]) * 100.0 / interval_hours).unwrap_or(f64::NAN),
            open_interest: f64::NAN,
            taker_fee: TAKER_FEE,
            // The step a price or a size moves by; `pricePrecision` alone says 4 for SOL, whose prices move by 0.01.
            price_decimals: filter("PRICE_FILTER", "tickSize").or_else(|| int(&s["pricePrecision"]).map(|x| x.max(0) as u32)).unwrap_or(0),
            size_decimals: filter("LOT_SIZE", "stepSize").or_else(|| int(&s["quantityPrecision"]).map(|x| x.max(0) as u32)).unwrap_or(0),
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
    fn funding(&self, symbol: &str, from: i64, to: i64) -> Result<Vec<(i64, f64)>, Error> {
        let end = to.min(now_ms()) + MINUTE + MINUTE / 2;
        let mut start = from + MINUTE / 2;
        let sym = query(symbol);
        let mut out: Vec<(i64, f64)> = Vec::new();
        while start <= end {
            let v = self.get("/fapi/v1/fundingRate", &format!("symbol={sym}&startTime={start}&endTime={end}&limit={FUNDING_PAGE}"), SLOW_GAP_MS)?;
            let rows = parse_funding(&v)?;
            let Some(last) = rows.last().map(|e| e.0) else { break };
            out.extend(rows.iter().map(|(t, pct)| (filed_under(*t), *pct)).filter(|e| e.0 >= from && e.0 <= to));
            if rows.len() < FUNDING_PAGE || last < start {
                break;
            }
            start = last + 1;
        }
        out.sort_by_key(|e| e.0);
        out.dedup_by_key(|e| e.0);
        Ok(out)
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
        assert_eq!(b.extras("SOLUSDT", "1h", now - 10 * DAY, now).unwrap_err(), banned);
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
        assert!(matches!(parse_klines(&json!({ "code": -1121, "msg": "Invalid symbol." })), Err(Error::Shape(s)) if s.contains("Invalid symbol.")));
        assert!(matches!(parse_klines(&json!({ "code": -1003, "msg": "Way too many requests; IP(203.0.113.7) banned until 1796988200000." })), Err(Error::Shape(s)) if !s.contains("203.0.113.7")));

        let v = json!([ { "symbol": "SOLUSDT", "fundingTime": 1796745600000i64, "fundingRate": "0.00004820", "markPrice": "58.74" },
                        { "symbol": "SOLUSDT", "fundingTime": 1796774400001i64, "fundingRate": "-0.00003211", "markPrice": "56.64" } ]);
        let f = parse_funding(&v).unwrap();
        assert_eq!((f[0].0, f[1].0), (1796745600000, 1796774400001));
        assert!((f[0].1 - 0.00482).abs() < 1e-12 && (f[1].1 + 0.003211).abs() < 1e-12);
        // Both settlements are filed one minute before the hour they were charged at.
        assert_eq!((filed_under(f[0].0), filed_under(f[1].0)), (1796745600000 - 60_000, 1796774400000 - 60_000));

        let v = json!([ { "symbol": "SOLUSDT", "sumOpenInterest": "10308863.52", "sumOpenInterestValue": "585450345.59", "timestamp": 1796979600000i64 } ]);
        assert_eq!(parse_stat(&v, "sumOpenInterestValue", 1.0).unwrap(), [(1796979600000, 585450345.59)]);
        let v = json!([ { "symbol": "SOLUSDT", "longAccount": "0.7476", "longShortRatio": "2.9620", "shortAccount": "0.2524", "timestamp": 1796979600000i64 } ]);
        let ls = parse_stat(&v, "longAccount", 100.0).unwrap();
        assert!((ls[0].1 - 74.76).abs() < 1e-9);
        assert!(parse_stat(&v, "buyVol", 1.0).is_err());
        assert_eq!((period_ms("30m"), period_ms("12h"), period_ms("3m")), (Some(1_800_000), Some(43_200_000), None));
    }
}
