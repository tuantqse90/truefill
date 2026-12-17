//! Hyperliquid candles older than the venue itself keeps.
//!
//! Hyperliquid's API answers only the latest 5,000 candles of a timeframe. Chord's API has stored every closed
//! candle since September 2026 and serves them at `GET /v1/hl/candles`, without a key. The route and the shape of
//! its answer live in `packages/api/src/services/hlCandles.ts`: a change there is a change here. Measured on
//! 11 Dec 2026:
//!
//! * The answer is `{coin, interval, candles: [[t, o, h, l, c, v], …], next}`: closed candles oldest first, 5,000
//!   at most, numbers written as numbers. `next` is the `from` of the next page, `null` when nothing more is
//!   stored up to `to`. A coin it never stored answers an empty list.
//! * The first candle it holds is in `SINCE`. 1d is not there: the venue serves every day of a market itself.
//! * Walked whole and compared with the venue's own latest 5,000 of the same timeframe: SOL 1m is 120,697 candles
//!   without a hole, and every candle the two share is equal on 1m, 5m, 15m, 1h and 4h (SOL), on 1m, 5m, 15m
//!   (kPEPE) and on 1m, 5m, 1h of TNSR, the least traded coin that day. 5m is built there from 1m by the venue's
//!   own rule (a minute without a trade adds nothing).
//! * Without a key the API allows 60 requests a minute for one address, shared with whatever else that address
//!   asks there. One request every 1.5 s here.
//! * The request holds the coin, the timeframe and two times. Nothing about the computer or its user.

use serde_json::Value;

use crate::net::{int, json_of, num, Limiter, Req};
use crate::{Bar, Error};

const URL: &str = "https://api.getchord.xyz/v1/hl/candles";
const PATH: &str = "/v1/hl/candles";
/// Candles in one answer.
const PAGE: i64 = 5_000;

/// The day (UTC) of the first candle held, by timeframe. Measured on 11 Dec 2026: SOL's 1m starts on 18 Sep 2026
/// at 20:07 (5m at 20:10), 15m on 1 Aug 2026 at 05:45, 1h on 26 Feb 2026, 4h on 11 Jun 2024; other coins within the
/// hour of those. A coin listed later starts later; a coin it never stored has nothing.
const SINCE: [(&str, i64); 5] = [
    ("1m", 1_789_689_600_000),
    ("5m", 1_789_689_600_000),
    ("15m", 1_785_542_400_000),
    ("1h", 1_772_064_000_000),
    ("4h", 1_718_064_000_000),
];
/// Seconds between two calls, for the estimate the host makes of a download (`cmd/market.rs` mirrors it).
const GAP_MS: u64 = 1_500;

/// Shared with `kuru.rs`, whose candles come from the same API: one pace for every call there.
pub(crate) static PACE: Limiter = Limiter::new("archive", GAP_MS, None, None);

/// Where the archive's candles of a timeframe start. `None` = it is not asked for that timeframe.
pub(crate) fn since(tf: &str) -> Option<i64> {
    SINCE.iter().find(|x| x.0 == tf).map(|x| x.1)
}

/// A coin name the archive can hold: its files are named by it, so letters and digits only.
fn held_name(coin: &str) -> bool {
    !coin.is_empty() && coin.len() <= 24 && coin.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// The candles of `[from, to]` (bar open times) page by page, oldest first. `Ok(false)` = `on_page` said stop.
/// A timeframe or a coin the archive does not hold is nothing to fetch, not an error.
pub(crate) fn candles(coin: &str, tf: &str, step: i64, from: i64, to: i64, on_page: &mut dyn FnMut(&[Bar]) -> bool) -> Result<bool, Error> {
    if since(tf).is_none() || !held_name(coin) {
        return Ok(true);
    }
    walk(from, to, step, PAGE, &mut |a| get(coin, tf, a, to), on_page)
}

fn get(coin: &str, tf: &str, from: i64, to: i64) -> Result<Value, Error> {
    let url = format!("{URL}?coin={coin}&interval={tf}&from={from}&to={to}&limit={PAGE}");
    let bytes = PACE.call(&Req { url: &url, body: None, cost: 0.0, gap_ms: 0 }, || Ok(()), |reply| PACE.body(reply, PATH))?;
    json_of(&bytes)
}

/// Pages of `page` candles from `from` on, each asked with `get(from of the page)`, until the archive names no next
/// page.
fn walk(from: i64, to: i64, step: i64, page: i64, get: &mut dyn FnMut(i64) -> Result<Value, Error>, on_page: &mut dyn FnMut(&[Bar]) -> bool) -> Result<bool, Error> {
    let mut a = from;
    // Never more pages than the stretch can fill, whatever the answers say.
    let most = ((to - from).max(0) / step / page + 2) as usize;
    for _ in 0..most {
        if a > to {
            break;
        }
        let (mut bars, next) = parse_page(&get(a)?)?;
        bars.retain(|x| x.t >= a && x.t <= to && x.t.rem_euclid(step) == 0);
        if !bars.is_empty() && !on_page(&bars) {
            return Ok(false);
        }
        match next {
            Some(n) if n > a => a = n,
            _ => break,
        }
    }
    Ok(true)
}

/// Candles and the next page's start out of `{candles: [[t, o, h, l, c, v], …], next}`.
fn parse_page(v: &Value) -> Result<(Vec<Bar>, Option<i64>), Error> {
    let rows = v["candles"].as_array().ok_or_else(|| Error::Shape("the archive's candles are not a list".into()))?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        match (int(&r[0]), num(&r[1]), num(&r[2]), num(&r[3]), num(&r[4]), num(&r[5])) {
            (Some(t), Some(o), Some(h), Some(l), Some(c), Some(v)) => out.push(Bar { t, o, h, l, c, v }),
            _ => return Err(Error::Shape("a candle of the archive lacks its time or one of its figures".into())),
        }
    }
    out.sort_by_key(|b| b.t);
    out.dedup_by_key(|b| b.t);
    let next = match &v["next"] {
        Value::Null => None,
        n => Some(int(n).ok_or_else(|| Error::Shape("the archive's next page is not a time".into()))?),
    };
    Ok((out, next))
}

/// What to tell the person when the archive could not be read: the venue's own candles are not affected.
pub(crate) fn failed(e: Error) -> Error {
    let why = match &e {
        Error::Offline(why) => why.replace("the venue's", "its").replace("to the venue", "to it").replace("the venue", "it"),
        Error::Limited { wait_ms, .. } => format!("it asks to slow down for {} seconds", (wait_ms.max(&0) + 999) / 1000),
        Error::Http { status, .. } => format!("it answered {status}"),
        Error::Shape(why) => format!("its answer was not understood ({why})"),
        other => return other.clone(),
    };
    Error::Unknown(format!("Candles older than the latest 5,000 of a timeframe come from Truefill's archive, and {why}. Download again later for them."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const M: i64 = 60_000;

    fn page(times: &[i64], next: Option<i64>) -> Value {
        json!({ "coin": "SOL", "interval": "1m", "candles": times.iter().map(|t| json!([t, 100.5, 101.0, 99.25, 100.0, 12.5])).collect::<Vec<_>>(), "next": next })
    }

    #[test]
    fn a_page_of_the_archive() {
        let v = json!({ "coin": "kPEPE", "interval": "5m", "candles": [[1_796_000_100_000i64, 0.00368, 0.003682, 0.003675, 0.003675, 394726], [1_796_000_400_000i64, 0.003675, 0.003675, 0.003675, 0.003675, 0]], "next": 1_796_000_700_000i64 });
        let (bars, next) = parse_page(&v).unwrap();
        assert_eq!(bars, vec![
            Bar { t: 1_796_000_100_000, o: 0.00368, h: 0.003682, l: 0.003675, c: 0.003675, v: 394726.0 },
            Bar { t: 1_796_000_400_000, o: 0.003675, h: 0.003675, l: 0.003675, c: 0.003675, v: 0.0 },
        ]);
        assert_eq!(next, Some(1_796_000_700_000));
        assert_eq!(parse_page(&json!({ "candles": [], "next": null })).unwrap(), (vec![], None));
        // an answer that is not a page (an error body, a candle cut short) is said, not read as "no candles"
        assert!(matches!(parse_page(&json!({ "error": "STORE_UNAVAILABLE" })), Err(Error::Shape(_))));
        assert!(matches!(parse_page(&json!({ "candles": [[1, 2, 3]], "next": null })), Err(Error::Shape(_))));
        assert!(matches!(parse_page(&json!({ "candles": [], "next": "soon" })), Err(Error::Shape(_))));
    }

    #[test]
    fn pages_are_walked_until_there_is_no_next() {
        let mut asked = Vec::new();
        let mut got = Vec::new();
        let done = walk(0, 9 * M, M, 3, &mut |a| {
            asked.push(a);
            Ok(match a { 0 => page(&[0, M, 2 * M], Some(3 * M)), 180_000 => page(&[3 * M, 5 * M], Some(6 * M)), _ => page(&[6 * M, 9 * M], None) })
        }, &mut |p| { got.extend(p.iter().map(|b| b.t)); true });
        assert_eq!(done, Ok(true));
        assert_eq!(asked, vec![0, 3 * M, 6 * M]);
        assert_eq!(got, vec![0, M, 2 * M, 3 * M, 5 * M, 6 * M, 9 * M]);
    }

    #[test]
    fn only_whole_candles_of_the_stretch_are_kept() {
        let mut got = Vec::new();
        // a candle before the page's start, one after `to`, one off the timeframe's grid
        walk(2 * M, 4 * M, M, 3, &mut |_| Ok(page(&[M, 2 * M, 2 * M + 1, 3 * M, 4 * M, 5 * M], None)), &mut |p| { got.extend(p.iter().map(|b| b.t)); true }).unwrap();
        assert_eq!(got, vec![2 * M, 3 * M, 4 * M]);
    }

    #[test]
    fn a_stop_or_an_error_ends_the_walk() {
        let mut calls = 0;
        let done = walk(0, 9 * M, M, 2, &mut |_| { calls += 1; Ok(page(&[0, M], Some(2 * M))) }, &mut |_| false);
        assert_eq!((done, calls), (Ok(false), 1));
        let mut seen = 0;
        let r = walk(0, 9 * M, M, 1, &mut |a| if a == 0 { Ok(page(&[0], Some(M))) } else { Err(Error::Offline("the venue did not answer in time".into())) }, &mut |_| { seen += 1; true });
        assert_eq!((r, seen), (Err(Error::Offline("the venue did not answer in time".into())), 1));
    }

    #[test]
    fn an_archive_that_keeps_naming_a_next_page_does_not_loop() {
        let mut calls = 0;
        // `next` that does not move forward ends it
        walk(0, 9 * M, M, 1, &mut |_| { calls += 1; Ok(page(&[0], Some(0))) }, &mut |_| true).unwrap();
        assert_eq!(calls, 1);
        // and so does the count of pages the stretch could fill at all: 10 candles, 5 a page
        let mut calls = 0;
        walk(0, 9 * M, M, 5, &mut |a| { calls += 1; Ok(page(&[], Some(a + 1))) }, &mut |_| true).unwrap();
        assert_eq!(calls, 3);
    }

    #[test]
    fn what_is_not_held_is_not_asked() {
        assert!(since("1d").is_none());
        assert!(held_name("kPEPE") && held_name("SOL") && held_name("1000BONK"));
        assert!(!held_name("xyz:TSLA") && !held_name("") && !held_name("SOL/USDC") && !held_name(&"A".repeat(25)));
        // no call goes out for these: `get` would need the network, and the test has none
        assert_eq!(candles("xyz:TSLA", "1m", M, 0, 9 * M, &mut |_| panic!("no page")), Ok(true));
        assert_eq!(candles("SOL", "1d", 86_400_000, 0, 9 * 86_400_000, &mut |_| panic!("no page")), Ok(true));
    }

    #[test]
    fn a_failure_is_said_as_the_archives() {
        let text = |e: Error| failed(e).to_string();
        assert_eq!(text(Error::Offline("the venue did not answer in time".into())), "Candles older than the latest 5,000 of a timeframe come from Truefill's archive, and it did not answer in time. Download again later for them.");
        assert_eq!(text(Error::Offline("the venue's address was not found (is this computer online?)".into())), "Candles older than the latest 5,000 of a timeframe come from Truefill's archive, and its address was not found (is this computer online?). Download again later for them.");
        assert_eq!(text(Error::Offline("the connection to the venue failed".into())), "Candles older than the latest 5,000 of a timeframe come from Truefill's archive, and the connection to it failed. Download again later for them.");
        assert_eq!(text(Error::Limited { venue: "archive".into(), wait_ms: 41_200 }), "Candles older than the latest 5,000 of a timeframe come from Truefill's archive, and it asks to slow down for 42 seconds. Download again later for them.");
        assert_eq!(text(Error::Http { status: 503, url_path: PATH.into() }), "Candles older than the latest 5,000 of a timeframe come from Truefill's archive, and it answered 503. Download again later for them.");
        // never the venue's own states: the host marks a venue offline or banned on those kinds
        assert!(matches!(failed(Error::Offline("x".into())), Error::Unknown(_)));
        assert!(matches!(failed(Error::Limited { venue: "archive".into(), wait_ms: 1 }), Error::Unknown(_)));
    }
}
