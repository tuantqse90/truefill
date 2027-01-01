//! Hyperliquid. Everything is `POST /info` with a JSON body. Measured on 11 Dec 2026:
//!
//! * `candleSnapshot` answers at most 5,000 candles, and only the LATEST 5,000 of each timeframe exist: an older
//!   stretch answers an empty list. That is 3.5 days of 1m, 17 days of 5m, 52 days of 15m, 208 days of 1h, 833 days
//!   of 4h; 1d goes back to the start (2023). The stretch before those comes from the archive (`archive.rs`): 1m
//!   and 5m since 18 Sep 2026, 15m since 1 Aug 2026, 1h since 26 Feb 2026, 4h since 11 Jun 2024.
//! * `fundingHistory` answers 500 events, oldest first from `startTime`; SOL goes back to May 2023. The time is
//!   the settlement, a few milliseconds after the hour (in 2023 sometimes minutes late, and every 8 hours).
//! * The venue counts weights, 1,200 a minute for one address: 20 a request, plus 1 for every 60 candles or every
//!   20 funding events answered. Two requests a second at most, and a budget of weights kept well under that.
//! * The taker fee (0.045 %) is not in the API.

use serde_json::{json, Value};

use crate::net::{busiest_first, fig, int, json_of, now_ms, num, Limiter, Req};
use crate::{archive, ceil_to, floor_to, step_ms, Bar, Error, Market, Venue, MINUTE};

const URL: &str = "https://api.hyperliquid.xyz/info";
const PATH: &str = "/info";
/// Candles in one answer, and the number of candles of a timeframe that exist at all.
const PAGE: i64 = 5_000;
/// Funding events in one answer.
const FUNDING_PAGE: usize = 500;
const TAKER_FEE: f64 = 0.00045;

/// At most 2 requests a second; a budget of 500 weights that refills by 10 a second, so no minute sees more than
/// 1,100 of the 1,200 the venue allows.
static PACE: Limiter = Limiter::new("hyperliquid", 500, Some((500.0, 10.0)), None);

/// The Hyperliquid client.
#[derive(Default)]
pub struct Hyperliquid;

impl Hyperliquid {
    pub fn new() -> Hyperliquid {
        Hyperliquid
    }

    /// One call. `cost` is the weight expected; `per` is how many answered items cost one more weight.
    fn info(&self, body: Value, cost: f64, per: f64) -> Result<Value, Error> {
        let text = body.to_string();
        let bytes = PACE.call(&Req { url: URL, body: Some(&text), cost, gap_ms: 0 }, || Ok(()), |reply| PACE.body(reply, PATH))?;
        let v = json_of(&bytes)?;
        if per > 0.0 {
            let real = 20.0 + v.as_array().map(|a| a.len()).unwrap_or(0) as f64 / per;
            PACE.spend(real - cost);
        }
        Ok(v)
    }
}

/// Decimals a price can carry: at most five significant figures, and at most `6 - size decimals` after the point.
fn price_decimals(price: f64, size_decimals: u32) -> u32 {
    let most = 6u32.saturating_sub(size_decimals);
    if !price.is_finite() || price <= 0.0 {
        return most;
    }
    let before_point = price.log10().floor() as i32 + 1;
    most.min((5 - before_point).clamp(0, 12) as u32)
}

/// Markets out of `[{universe: [{name, szDecimals, isDelisted?}]}, [{funding, openInterest, prevDayPx, dayNtlVlm,
/// markPx, midPx}]]`, the two lists in the same order. The price is the mark price, which the venue makes out of several
/// prices: the middle of the book is halfway to nowhere when one side of it is all but empty.
/// `funding` is a share per hour; open interest is in coins.
fn parse_markets(v: &Value) -> Result<Vec<Market>, Error> {
    let (Some(universe), Some(ctxs)) = (v[0]["universe"].as_array(), v[1].as_array()) else {
        return Err(Error::Shape("Hyperliquid's market list is not the two lists expected".into()));
    };
    let mut out = Vec::new();
    for (u, c) in universe.iter().zip(ctxs) {
        if u["isDelisted"].as_bool() == Some(true) {
            continue;
        }
        let Some(name) = u["name"].as_str() else { continue };
        let mark = fig(&c["markPx"]);
        let size_decimals = int(&u["szDecimals"]).unwrap_or(0).max(0) as u32;
        out.push(Market {
            venue: "hyperliquid".into(),
            symbol: name.to_string(),
            name: name.to_string(),
            price: mark,
            change_24h: match num(&c["prevDayPx"]) {
                Some(prev) if prev > 0.0 => mark / prev - 1.0,
                _ => f64::NAN,
            },
            volume_24h: fig(&c["dayNtlVlm"]),
            funding: fig(&c["funding"]) * 100.0,
            open_interest: fig(&c["openInterest"]) * mark,
            taker_fee: TAKER_FEE,
            price_decimals: price_decimals(mark, size_decimals),
            size_decimals,
            stock: None,
        });
    }
    busiest_first(&mut out);
    Ok(out)
}

/// Candles out of `[{t, T, s, i, o, c, h, l, v, n}]`, prices and volume (coins) written as text.
fn parse_candles(v: &Value) -> Result<Vec<Bar>, Error> {
    let rows = v.as_array().ok_or_else(|| Error::Shape("Hyperliquid's candles are not a list".into()))?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        match (int(&r["t"]), num(&r["o"]), num(&r["h"]), num(&r["l"]), num(&r["c"]), num(&r["v"])) {
            (Some(t), Some(o), Some(h), Some(l), Some(c), Some(v)) => out.push(Bar { t, o, h, l, c, v }),
            _ => return Err(Error::Shape("a Hyperliquid candle lacks its time or one of its prices".into())),
        }
    }
    out.sort_by_key(|b| b.t);
    out.dedup_by_key(|b| b.t);
    Ok(out)
}

/// Funding out of `[{coin, fundingRate, premium, time}]` as `(settlement ms, percent)`: the rate is a share.
fn parse_funding(v: &Value) -> Result<Vec<(i64, f64)>, Error> {
    let rows = v.as_array().ok_or_else(|| Error::Shape("Hyperliquid's funding history is not a list".into()))?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        match (int(&r["time"]), num(&r["fundingRate"])) {
            (Some(t), Some(rate)) => out.push((t, rate * 100.0)),
            _ => return Err(Error::Shape("a Hyperliquid funding row lacks its time or rate".into())),
        }
    }
    out.sort_by_key(|e| e.0);
    Ok(out)
}

/// A settlement instant as the time the store files it under: rounded to the nearest minute, then one minute back.
/// With the store's rule (`open <= time < open + step`) that is the bar that closes at the settlement.
pub(crate) fn filed_under(settled_ms: i64) -> i64 {
    floor_to(settled_ms + MINUTE / 2, MINUTE) - MINUTE
}

type OnPage<'a> = &'a mut dyn FnMut(&[Bar]) -> bool;

/// The two sources of a stretch `(first, last)` of bar open times, in order: the archive for what is older than
/// `oldest` (the first candle the venue itself still has), then the venue from there on.
/// * `older(a, z, on_page)` fetches `[a, z]` from the archive; `Ok(false)` = `on_page` said stop, and nothing more is
///   asked.
/// * When the archive fails, the venue's own candles are still fetched, and the archive's failure is the answer
///   (worded by `archive::failed`). A failure of the venue itself comes first.
fn older_then_own(
    (first, last): (i64, i64),
    oldest: i64,
    step: i64,
    on_page: OnPage,
    older: impl FnOnce(i64, i64, OnPage) -> Result<bool, Error>,
    own: impl FnOnce(i64, OnPage) -> Result<(), Error>,
) -> Result<(), Error> {
    let mut archive_said = Ok(());
    if first < oldest && first <= last {
        match older(first, last.min(oldest - step), on_page) {
            Ok(true) => {}
            Ok(false) => return Ok(()),
            Err(e) => archive_said = Err(archive::failed(e)),
        }
    }
    own(first.max(oldest), on_page)?;
    archive_said
}

impl Venue for Hyperliquid {
    fn id(&self) -> &'static str {
        "hyperliquid"
    }

    fn name(&self) -> &'static str {
        "Hyperliquid"
    }

    fn timeframes(&self) -> &'static [&'static str] {
        &["1m", "5m", "15m", "1h", "4h", "1d"]
    }

    fn markets(&self) -> Result<Vec<Market>, Error> {
        parse_markets(&self.info(json!({ "type": "metaAndAssetCtxs" }), 20.0, 0.0)?)
    }

    fn candles(&self, symbol: &str, tf: &str, from: i64, to: i64, on_page: &mut dyn FnMut(&[Bar]) -> bool) -> Result<(), Error> {
        let step = step_ms(tf).filter(|_| self.timeframes().contains(&tf)).ok_or_else(|| Error::Unknown(format!("Hyperliquid does not serve {tf} candles.")))?;
        let now = now_ms();
        // Only the latest 5,000 candles exist here: asking for older ones would be a request for an empty list.
        let oldest = floor_to(now, step) - (PAGE - 1) * step;
        let (first, last) = (ceil_to(from, step), floor_to(to.min(now), step));
        older_then_own(
            (first, last),
            oldest,
            step,
            on_page,
            |a, z, on_page| archive::candles(symbol, tf, step, a, z, on_page),
            |mut a, on_page| {
                while a <= last {
                    let n = ((last - a) / step + 1).min(PAGE);
                    let end = a + (n - 1) * step;
                    let v = self.info(json!({ "type": "candleSnapshot", "req": { "coin": symbol, "interval": tf, "startTime": a, "endTime": end } }), 20.0 + n as f64 / 60.0, 60.0)?;
                    let mut page = parse_candles(&v)?;
                    // The answer also holds the candle that was open at `startTime`: keep the window only.
                    page.retain(|x| x.t >= a && x.t <= end);
                    if !page.is_empty() && !on_page(&page) {
                        return Ok(());
                    }
                    a = end + step;
                }
                Ok(())
            },
        )
    }

    /// Hyperliquid stamps the settlement, a few milliseconds after the hour. The time returned is that instant
    /// rounded to the nearest minute and moved one minute back, so the payment lands on the bar that CLOSES at
    /// the settlement, on every timeframe.
    fn funding(&self, symbol: &str, from: i64, to: i64) -> Result<Vec<(i64, f64)>, Error> {
        // Settlements whose filed time is in [from, to]: half a minute of slack on both sides, then an exact cut.
        let end = to.min(now_ms()) + MINUTE + MINUTE / 2;
        let mut start = from + MINUTE / 2;
        let mut out: Vec<(i64, f64)> = Vec::new();
        while start <= end {
            let v = self.info(json!({ "type": "fundingHistory", "coin": symbol, "startTime": start, "endTime": end }), 20.0 + FUNDING_PAGE as f64 / 20.0, 20.0)?;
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

    /// The latest 5,000 candles of a timeframe from the venue, and before them what the archive has kept.
    fn reach(&self, tf: &str) -> Option<i64> {
        step_ms(tf).map(|step| (PAGE * step).max(archive::since(tf).map_or(0, |first| now_ms() - first)))
    }

    fn funding_span(&self) -> i64 {
        // 480 hourly events: one answer.
        20 * crate::DAY
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_archive_first_then_the_venue() {
        use std::cell::RefCell;
        const H: i64 = 3_600_000;
        let bar = |t: i64| Bar { t, o: 1.0, h: 1.0, l: 1.0, c: 1.0, v: 0.0 };
        // hours 0..=9 asked; the venue itself still has hour 6 and later
        let run = |first: i64, older: Result<bool, Error>, own: Result<(), Error>, keep: bool| {
            let calls: RefCell<Vec<String>> = RefCell::new(Vec::new());
            let mut seen: Vec<i64> = Vec::new();
            let r = older_then_own(
                (first * H, 9 * H),
                6 * H,
                H,
                &mut |p: &[Bar]| { seen.extend(p.iter().map(|b| b.t / H)); keep },
                |a, z, on_page| {
                    calls.borrow_mut().push(format!("archive {}..{}", a / H, z / H));
                    let go = on_page(&[bar(a), bar(z)]);
                    older.clone().map(|ok| ok && go)
                },
                |a, on_page| {
                    calls.borrow_mut().push(format!("venue {}..", a / H));
                    on_page(&[bar(a)]);
                    own.clone()
                },
            );
            (r, calls.into_inner(), seen)
        };
        // the archive's stretch ends one bar before the venue's first
        assert_eq!(run(0, Ok(true), Ok(()), true), (Ok(()), vec!["archive 0..5".to_string(), "venue 6..".to_string()], vec![0, 5, 6]));
        // nothing older than the venue has is asked for: the archive is left alone
        assert_eq!(run(7, Ok(true), Ok(()), true), (Ok(()), vec!["venue 7..".to_string()], vec![7]));
        // `on_page` said stop during the archive's part: the venue is not called
        assert_eq!(run(0, Ok(true), Ok(()), false).1, vec!["archive 0..5".to_string()]);
        // the archive failed: the venue's own candles still come, and the answer is the archive's failure in words
        let (r, calls, seen) = run(0, Err(Error::Offline("the venue did not answer in time".into())), Ok(()), true);
        assert_eq!(calls, vec!["archive 0..5".to_string(), "venue 6..".to_string()]);
        assert!(seen.contains(&6));
        assert_eq!(r.unwrap_err().to_string(), "Candles older than the latest 5,000 of a timeframe come from Truefill's archive, and it did not answer in time. Download again later for them.");
        // the venue's own failure comes first
        let venue_down = Error::Offline("the connection to the venue failed".into());
        assert_eq!(run(0, Err(Error::Http { status: 503, url_path: "/v1/hl/candles".into() }), Err(venue_down.clone()), true).0, Err(venue_down));
    }

    #[test]
    fn markets_from_the_venue_answer() {
        let v = json!([
            { "universe": [ { "szDecimals": 5, "name": "BTC", "maxLeverage": 40 }, { "szDecimals": 2, "name": "SOL", "maxLeverage": 20 },
                            { "szDecimals": 1, "name": "MATIC", "isDelisted": true }, { "szDecimals": 0, "name": "kPEPE", "maxLeverage": 10 } ] },
            [ { "funding": "0.0000125", "openInterest": "41230.29682", "prevDayPx": "48210.0", "dayNtlVlm": "2739905717.0", "markPx": "46939.0", "midPx": "46938.5" },
              { "funding": "0.0000060548", "openInterest": "4417129.52", "prevDayPx": "59.925", "dayNtlVlm": "156052304.94", "markPx": "57.416", "midPx": "57.4165" },
              { "funding": "0.0", "openInterest": "0.0", "prevDayPx": "0.37621", "dayNtlVlm": "0.0", "markPx": "0.37621", "midPx": null },
              { "funding": "-0.0000070758", "openInterest": "3967128238.0", "prevDayPx": "0.003621", "dayNtlVlm": "4561850.80", "markPx": "0.003591", "midPx": null } ]
        ]);
        let list = parse_markets(&v).unwrap();
        assert_eq!(list.iter().map(|m| m.symbol.as_str()).collect::<Vec<_>>(), ["BTC", "SOL", "kPEPE"]);
        let sol = &list[1];
        assert_eq!((sol.price, sol.size_decimals, sol.price_decimals, sol.taker_fee), (57.416, 2, 3, 0.00045));
        assert!((sol.funding - 0.00060548).abs() < 1e-12, "a share per hour, as percent: {}", sol.funding);
        assert!((sol.change_24h - (57.416 / 59.925 - 1.0)).abs() < 1e-12);
        assert!((sol.open_interest - 4417129.52 * 57.416).abs() < 1e-3);
        assert_eq!((list[0].price_decimals, list[2].price_decimals, list[2].price), (0, 6, 0.003591));
        assert!(parse_markets(&json!({ "error": "x" })).is_err());
    }

    #[test]
    fn candles_and_funding_from_the_venue_answer() {
        let v = json!([ { "t": 1796986800000i64, "T": 1796990399999i64, "s": "SOL", "i": "1h", "o": "57.333", "c": "57.416", "h": "57.497", "l": "57.158", "v": "39810.35", "n": 1315 },
                        { "t": 1796122800000i64, "T": 1796126399999i64, "s": "SOL", "i": "1h", "o": "73.676", "c": "73.62", "h": "73.934", "l": "73.606", "v": "45770.06", "n": 2334 } ]);
        let bars = parse_candles(&v).unwrap();
        assert_eq!(bars[0], Bar { t: 1796122800000, o: 73.676, h: 73.934, l: 73.606, c: 73.62, v: 45770.06 });
        assert_eq!(bars[1].t, 1796986800000);
        assert!(parse_candles(&json!({})).is_err());

        let v = json!([ { "coin": "SOL", "fundingRate": "0.0000125", "premium": "-0.0002589578", "time": 1796126400038i64 },
                        { "coin": "SOL", "fundingRate": "-0.0000482788", "premium": "-0.0003862303", "time": 1796130000201i64 } ]);
        let f = parse_funding(&v).unwrap();
        assert_eq!(f[0].0, 1796126400038);
        assert!((f[0].1 - 0.00125).abs() < 1e-15 && (f[1].1 + 0.00482788).abs() < 1e-15);
    }

    #[test]
    fn a_settlement_is_filed_one_minute_before_it() {
        let h = 1_796_126_400_000; // 12:00:00 UTC
        assert_eq!(filed_under(h + 38), h - 60_000);
        assert_eq!(filed_under(h - 20), h - 60_000);
        assert_eq!(filed_under(h + 29_999), h - 60_000);
        // In 2023 some settlements came minutes late: they stay in the hour they were charged in.
        assert_eq!(filed_under(h + 1_433_040), h + 23 * 60_000);
    }

    #[test]
    fn decimals_of_a_price() {
        assert_eq!(price_decimals(57.416, 2), 3);
        assert_eq!(price_decimals(46939.0, 5), 0);
        assert_eq!(price_decimals(0.003591, 0), 6);
        assert_eq!(price_decimals(1460.5, 4), 1);
        assert_eq!(price_decimals(f64::NAN, 2), 4);
    }
}
