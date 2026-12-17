//! Kuru: a spot order book on Monad (chain 143) whose every order lives on the chain. Measured on 17 Dec 2026:
//!
//! * Its second generation made its markets on 15 Oct 2026 (blocks 113,639,072 to 113,639,202). Four of its USDC
//!   markets are served here, the ones Truefill's archive has candles for: MON, WETH, cbBTC, XAUt0. The other six
//!   (stock tokens, ANTx) have no candles there.
//! * Candles: Kuru publishes none. They come from Truefill's archive (`GET https://api.getchord.xyz/v1/candles`, no
//!   key, shared with the pace of `archive.rs`): the token's price on Monad, made from the trades of every exchange
//!   of the chain, in USD. Its volume is in USD and is turned into coins here with the candle's typical price. MON is
//!   priced by its wrapped token. The route takes seconds, `[from, to)`, and keeps the newest 1,000 candles when more
//!   are asked: a page here never asks for more. A minute without a trade has no candle there (MON in October: 655 of
//!   1,000 minutes), so `fill=1` is asked: such a candle comes flat at the last close with no volume, as an exchange
//!   writes it. Served from the day the markets were made (`OPENED`).
//! * The book is read from the chain through Monad's public RPC (`https://rpc.monad.xyz`, no key): `kuru/chain.rs`.
//! * Spot: no funding. The taker fee a match paid (`effectiveTakerFeePps` of the market's trade logs, 2.5 hours of
//!   the four markets) was 3.5, 9.5 or 20 bps by the taker's tier; 9.5 bps was the middle of the trades.
//! * Every request carries the generic `User-Agent` and nothing about the computer or its user.

use std::collections::HashMap;
use std::sync::Mutex;
use std::thread::sleep;
use std::time::Duration;

use serde_json::{json, Value};

use crate::archive;
use crate::net::{busiest_first, json_of, lock, now_ms, num, patient, Limiter, Req};
use crate::{ceil_to, floor_to, step_ms, Bar, Error, Market, Venue, DAY, HOUR};

mod chain;

pub use chain::Replay;

const RPC: &str = "https://rpc.monad.xyz";
const CANDLES: &str = "https://api.getchord.xyz/v1/candles";
const CANDLES_PATH: &str = "/v1/candles";
/// Candles in one answer of the archive.
const PAGE: i64 = 1_000;
/// 15 Oct 2026, the day the markets were made. The first whole day of their book is the next one.
pub(crate) const OPENED: i64 = 1_792_022_400_000;
/// The archive keeps 1m candles this long; longer timeframes for good.
const ONE_MINUTE_KEPT: i64 = 180 * DAY;
/// What a match paid most often (see above): the market list's taker fee.
const TAKER_FEE: f64 = 0.00095;

/// Least time between two POSTs to the RPC; a "too many" that names no time stops the calls for ten seconds.
static PACE: Limiter = Limiter::holding("kuru", 100, 10_000);

/// One market: its symbol here, the contract that is its book, the token the archive prices it by.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Spot {
    pub symbol: &'static str,
    pub market: &'static str,
    pub token: &'static str,
}

const SPOTS: [Spot; 4] = [
    // MON is the chain's own coin: the archive prices it by WMON
    Spot { symbol: "MON", market: "0xc9de998e272d59a19cea3783c8dd44f87a86405d", token: "0x3bd359c1119da7da1d913d1c4d2b7c461115433a" },
    Spot { symbol: "WETH", market: "0x8121ee960066e4344a213f9ac7502395502aee7a", token: "0xee8c0e9f1bffb4eb878d8f15f368a02a35481242" },
    Spot { symbol: "cbBTC", market: "0xae8e0cf4a9ff696b5f6ec0b1339200eb4c09e422", token: "0xd18b7ec58cdf4876f6afebd3ed1730e4ce10414b" },
    Spot { symbol: "XAUt0", market: "0x9d29630ae2dcf02cb0cf05e17f45d95f01f15798", token: "0x01bff41798a0bcf287b996046ca68b395dbc1071" },
];

/// A market's units as its contract reports them (`getMarketParams()`): price = raw / `price`, size in coins =
/// raw / `size`, prices move by `tick` raw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Scale {
    pub price: u128,
    pub size: u128,
    pub tick: u128,
}

impl Scale {
    pub fn price(&self, raw: u32) -> f64 {
        raw as f64 / self.price as f64
    }
    pub fn size(&self, raw: u128) -> f64 {
        raw as f64 / self.size as f64
    }
}

static SCALES: Mutex<Option<HashMap<&'static str, Scale>>> = Mutex::new(None);

/// The Kuru client.
#[derive(Default)]
pub struct Kuru;

impl Kuru {
    pub fn new() -> Kuru {
        Kuru
    }
}

pub(crate) fn spot(symbol: &str) -> Result<Spot, Error> {
    SPOTS.iter().find(|s| s.symbol == symbol).copied().ok_or_else(|| Error::Unknown(format!("Kuru has no market named {symbol} here (MON, WETH, cbBTC and XAUt0 are).")))
}

// ---- the chain

/// Sends `calls` (`(method, params)`) as one POST and hands back their results in the same order. A call the RPC
/// refuses fails the whole list; a "too many" is waited out twice when it is short, and a passing failure of the
/// RPC's own (one of its nodes without the block: the same calls a second later are answered) is asked again
/// three times.
pub(crate) fn rpc(calls: &[(&str, Value)]) -> Result<Vec<Value>, Error> {
    let mut tries = 0;
    loop {
        match rpc_once(calls) {
            Err(Error::Offline(_)) if tries < 3 => {
                tries += 1;
                sleep(Duration::from_millis(800 * tries));
            }
            out => return out,
        }
    }
}

fn rpc_once(calls: &[(&str, Value)]) -> Result<Vec<Value>, Error> {
    if calls.is_empty() {
        return Ok(Vec::new());
    }
    let list: Vec<Value> = calls.iter().enumerate().map(|(i, (m, p))| json!({ "jsonrpc": "2.0", "id": i, "method": m, "params": p })).collect();
    let body = Value::Array(list).to_string();
    patient(
        || {
            let raw = PACE.call(&Req { url: RPC, body: Some(&body), cost: 0.0, gap_ms: 0 }, || Ok(()), |reply| PACE.body(reply, "/"))?;
            let answers = match json_of(&raw)? {
                Value::Array(a) => a,
                one => return Err(refused(&one["error"])),
            };
            let mut out = vec![Value::Null; calls.len()];
            let mut seen = vec![false; calls.len()];
            for a in answers {
                let i = a["id"].as_u64().map(|i| i as usize).filter(|i| *i < calls.len()).ok_or_else(|| Error::Shape("an answer of Monad's RPC names no call of ours".into()))?;
                if !a["error"].is_null() {
                    return Err(refused(&a["error"]));
                }
                out[i] = a["result"].clone();
                seen[i] = true;
            }
            if seen.iter().any(|s| !s) {
                return Err(Error::Shape("Monad's RPC left a call unanswered".into()));
            }
            Ok(out)
        },
        |ms| sleep(Duration::from_millis(ms)),
    )
}

/// What a refusal of the RPC is: a "slow down" (the calls stop for ten seconds), a passing failure of its own
/// ("Internal error: error getting block header from triedb and archive", 17 Dec 2026), or a sentence.
fn refused(e: &Value) -> Error {
    let said: String = e["message"].as_str().unwrap_or("no reason given").trim().chars().take(160).collect();
    let low = said.to_lowercase();
    if low.contains("limit") && !low.contains("range") || low.contains("too many") || low.contains("rate") {
        PACE.hold(10_000);
        return Error::Limited { venue: "kuru".into(), wait_ms: 10_000 };
    }
    if e["code"].as_i64() == Some(-32603) || low.starts_with("internal error") {
        return Error::Offline(format!("Monad's RPC failed a call ({said})"));
    }
    Error::Shape(format!("Monad's RPC refused a call ({said})"))
}

pub(crate) fn hex_u64(v: &Value) -> Option<u64> {
    u64::from_str_radix(v.as_str()?.strip_prefix("0x")?, 16).ok()
}

pub(crate) fn hex_bytes(v: &Value) -> Result<Vec<u8>, Error> {
    let s = v.as_str().and_then(|s| s.strip_prefix("0x")).ok_or_else(|| Error::Shape("Monad's RPC sent no data where some is expected".into()))?;
    if s.len() % 2 != 0 {
        return Err(Error::Shape("Monad's RPC sent data of an odd length".into()));
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|_| Error::Shape("Monad's RPC sent data that is not hex".into()))).collect()
}

/// A view call to a market at a block (`None` = the newest).
pub(crate) fn view(market: &str, data: String, block: Option<u64>) -> (&'static str, Value) {
    let at = block.map(|b| json!(format!("0x{b:x}"))).unwrap_or(json!("latest"));
    ("eth_call", json!([{ "to": market, "data": data }, at]))
}

/// `getMarketParams()`.
fn params_call(market: &str) -> (&'static str, Value) {
    view(market, "0x90c9427c".into(), None)
}

fn read_scale(v: &Value) -> Result<Scale, Error> {
    let b = hex_bytes(v)?;
    let w = |i: usize| -> Result<u128, Error> {
        let x = b.get(i * 32..i * 32 + 32).ok_or_else(|| Error::Shape("a market's units are cut short".into()))?;
        if x[..16].iter().any(|c| *c != 0) {
            return Err(Error::Shape("a market's units are out of range".into()));
        }
        Ok(u128::from_be_bytes(x[16..].try_into().expect("16 bytes")))
    };
    let s = Scale { price: w(0)?, size: w(1)?, tick: w(2)? };
    if s.price == 0 || s.size == 0 || s.tick == 0 {
        return Err(Error::Shape("a market's units are zero".into()));
    }
    Ok(s)
}

/// The units of a market, asked of its contract the first time (they do not change).
pub(crate) fn scale(s: &Spot) -> Result<Scale, Error> {
    if let Some(x) = lock(&SCALES).as_ref().and_then(|m| m.get(s.symbol).copied()) {
        return Ok(x);
    }
    let x = read_scale(&rpc(&[params_call(s.market)])?[0])?;
    lock(&SCALES).get_or_insert_with(HashMap::new).insert(s.symbol, x);
    Ok(x)
}

/// Decimals that show one step of a market's price or size.
fn decimals(precision: u128, step: u128) -> u32 {
    let mut n = 0;
    let mut p = precision / step.max(1);
    while p >= 10 {
        p /= 10;
        n += 1;
    }
    n
}

// ---- candles

/// One page of candles. The archive counts the calls of an address in each minute of the clock, shared with whatever
/// else that address asks there, and says "too many" with no time: a page waits that out, up to three times, rather
/// than end a download of a hundred pages.
fn candles_page(s: &Spot, tf: &str, from: i64, to: i64) -> Result<Value, Error> {
    let url = format!("{CANDLES}?chain=143&token={}&tf={tf}&from={}&to={}&limit={PAGE}&fill=1", s.token, from / 1000, to / 1000);
    let mut tries = 0;
    let bytes = loop {
        match archive::PACE.call(&Req { url: &url, body: None, cost: 0.0, gap_ms: 0 }, || Ok(()), |reply| archive::PACE.body(reply, CANDLES_PATH)) {
            Err(Error::Limited { wait_ms, .. }) if tries < 3 && wait_ms <= 61_000 => {
                tries += 1;
                sleep(Duration::from_millis(wait_ms.max(0) as u64 + 250));
            }
            out => break out?,
        }
    };
    json_of(&bytes)
}

/// Candles out of `{candles: [{t, o, h, l, c, v}, …]}` (`t` in seconds, `v` in USD), with open times in `[a, b)`.
fn parse_candles(v: &Value, step: i64, a: i64, b: i64) -> Result<Vec<Bar>, Error> {
    let rows = v["candles"].as_array().ok_or_else(|| Error::Shape("the archive's candles are not a list".into()))?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let (Some(t), Some(o), Some(h), Some(l), Some(c), Some(usd)) = (num(&r["t"]), num(&r["o"]), num(&r["h"]), num(&r["l"]), num(&r["c"]), num(&r["v"])) else {
            return Err(Error::Shape("a candle of the archive lacks its time or one of its figures".into()));
        };
        let t = (t * 1000.0) as i64;
        if t < a || t >= b || t.rem_euclid(step) != 0 {
            continue;
        }
        let typical = (h + l + c) / 3.0;
        out.push(Bar { t, o, h, l, c, v: if typical > 0.0 { usd / typical } else { 0.0 } });
    }
    out.sort_by_key(|x| x.t);
    out.dedup_by_key(|x| x.t);
    Ok(out)
}

/// The archive's `fill=1` carries a close through the empty buckets after the first trade of the window it is
/// asked, never before it ("never invents a candle before the first trade in range"): a page that starts in a
/// quiet stretch would leave a hole at its start, every page. The close before the page fills it the same way
/// (flat, no volume), and a page with no trade at all is that close throughout, up to `b`.
fn carry(bars: Vec<Bar>, prev: Option<f64>, a: i64, b: i64, step: i64) -> Vec<Bar> {
    let Some(c) = prev else { return bars };
    let upto = bars.first().map_or(b, |x| x.t);
    if upto <= a {
        return bars;
    }
    let flat = (0..).map(|i| a + i * step).take_while(|t| *t < upto).map(|t| Bar { t, o: c, h: c, l: c, c, v: 0.0 });
    flat.chain(bars).collect()
}

/// Change and USD volume of the last 24 hours, from the hourly candles.
fn last_day(s: &Spot, now: i64) -> Result<(f64, f64), Error> {
    let to = floor_to(now, HOUR) + HOUR;
    let bars = parse_candles(&candles_page(s, "1h", to - 24 * HOUR, to)?, HOUR, to - 24 * HOUR, to)?;
    let (Some(first), Some(last)) = (bars.first(), bars.last()) else { return Ok((f64::NAN, f64::NAN)) };
    let usd: f64 = bars.iter().map(|b| b.v * (b.h + b.l + b.c) / 3.0).sum();
    Ok((if first.o > 0.0 { last.c / first.o - 1.0 } else { f64::NAN }, usd))
}

impl Venue for Kuru {
    fn id(&self) -> &'static str {
        "kuru"
    }

    fn name(&self) -> &'static str {
        "Kuru"
    }

    fn timeframes(&self) -> &'static [&'static str] {
        &["1m", "5m", "15m", "1h", "4h", "1d"]
    }

    /// The four markets: the price is the middle of the book on the chain now, change and volume of the day come
    /// from the archive's hourly candles (left out when it can not be read).
    fn markets(&self) -> Result<Vec<Market>, Error> {
        let mut calls = Vec::new();
        for s in &SPOTS {
            calls.push(params_call(s.market));
            calls.push(view(s.market, chain::l2_data(1), None));
        }
        let got = rpc(&calls)?;
        let now = now_ms();
        let mut out = Vec::new();
        for (i, s) in SPOTS.iter().enumerate() {
            let sc = read_scale(&got[2 * i])?;
            lock(&SCALES).get_or_insert_with(HashMap::new).insert(s.symbol, sc);
            let top = chain::Image::read(&got[2 * i + 1], 1)?;
            let price = match (top.bids.first(), top.asks.first()) {
                (Some(b), Some(a)) => (sc.price(b.0) + sc.price(a.0)) / 2.0,
                (Some(x), None) | (None, Some(x)) => sc.price(x.0),
                _ => f64::NAN,
            };
            let (change_24h, volume_24h) = last_day(s, now).unwrap_or((f64::NAN, f64::NAN));
            out.push(Market {
                venue: "kuru".into(),
                symbol: s.symbol.into(),
                name: s.symbol.into(),
                price,
                change_24h,
                volume_24h,
                funding: f64::NAN,
                open_interest: f64::NAN,
                taker_fee: TAKER_FEE,
                price_decimals: decimals(sc.price, sc.tick),
                size_decimals: decimals(sc.size, 1),
            });
        }
        busiest_first(&mut out);
        Ok(out)
    }

    fn candles(&self, symbol: &str, tf: &str, from: i64, to: i64, on_page: &mut dyn FnMut(&[Bar]) -> bool) -> Result<(), Error> {
        let s = spot(symbol)?;
        let step = step_ms(tf).filter(|_| self.timeframes().contains(&tf)).ok_or_else(|| Error::Unknown(format!("Kuru does not serve {tf} candles.")))?;
        let mut a = ceil_to(from.max(OPENED), step);
        let end = floor_to(to, step) + step;
        let mut prev: Option<f64> = None;
        while a < end {
            let b = (a + PAGE * step).min(end);
            let mut bars = parse_candles(&candles_page(&s, tf, a, b)?, step, a, b)?;
            // the first page of a download that does not start at the beginning: the close before it, once
            if prev.is_none() && a > ceil_to(OPENED, step) && bars.first().is_none_or(|x| x.t > a) {
                let back = parse_candles(&candles_page(&s, tf, a - PAGE * step, a)?, step, a - PAGE * step, a)?;
                prev = back.last().map(|x| x.c);
            }
            bars = carry(bars, prev, a, b.min(floor_to(now_ms(), step) + step), step);
            if let Some(x) = bars.last() {
                prev = Some(x.c);
            }
            if !bars.is_empty() && !on_page(&bars) {
                return Ok(());
            }
            a = b;
        }
        Ok(())
    }

    /// Spot: nothing is paid for holding.
    fn funding(&self, symbol: &str, _from: i64, _to: i64) -> Result<Vec<(i64, f64)>, Error> {
        spot(symbol)?;
        Ok(Vec::new())
    }

    fn reach(&self, tf: &str) -> Option<i64> {
        (tf == "1m").then_some(ONE_MINUTE_KEPT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quiet_start_of_a_page_carries_the_close_before_it() {
        let m = 60_000;
        let bar = |t: i64, c: f64, v: f64| Bar { t, o: c, h: c, l: c, c, v };
        // two quiet minutes, then a trade: the two take the close before the page
        let got = carry(vec![bar(2 * m, 5.0, 3.0), bar(3 * m, 5.5, 0.0)], Some(4.0), 0, 4 * m, m);
        assert_eq!(got.iter().map(|x| (x.t / m, x.c, x.v)).collect::<Vec<_>>(), vec![(0, 4.0, 0.0), (1, 4.0, 0.0), (2, 5.0, 3.0), (3, 5.5, 0.0)]);
        // no trade at all in the page: that close throughout, nothing past `b`
        assert_eq!(carry(vec![], Some(4.0), 0, 3 * m, m).len(), 3);
        // the very start of the market: nothing before its first trade
        assert_eq!(carry(vec![bar(2 * m, 5.0, 3.0)], None, 0, 4 * m, m).len(), 1);
        // a page that starts with a trade is left alone
        assert_eq!(carry(vec![bar(0, 5.0, 3.0)], Some(4.0), 0, 4 * m, m)[0].c, 5.0);
    }

    #[test]
    fn units_and_decimals() {
        // MON as its contract reports it on 17 Dec 2026: 1e8, 1e10, tick 100
        let b = hex_bytes(&json!(format!("0x{:064x}{:064x}{:064x}{:064x}", 100_000_000u64, 10_000_000_000u64, 100, 10_000_000))).unwrap();
        let s = read_scale(&json!(format!("0x{}", b.iter().map(|x| format!("{x:02x}")).collect::<String>()))).unwrap();
        assert_eq!(s, Scale { price: 100_000_000, size: 10_000_000_000, tick: 100 });
        assert_eq!((decimals(s.price, s.tick), decimals(s.size, 1)), (6, 10));
        assert_eq!(s.price(749_600), 0.007496);
        // WETH 1e4 / tick 100: cents; cbBTC 1000 / 100: dimes
        assert_eq!((decimals(10_000, 100), decimals(1_000, 100)), (2, 1));
        assert!(read_scale(&json!("0x00")).is_err());
    }

    #[test]
    fn candles_in_usd_become_coins() {
        let v = json!({ "candles": [
            { "t": 1765994400, "o": 10.0, "h": 12.0, "l": 9.0, "c": 9.0, "v": 2000.0, "n": 3 },
            { "t": 1765990800, "o": 8.0, "h": 10.0, "l": 8.0, "c": 9.0, "v": 900.0, "n": 1 },
            { "t": 1765998000, "o": 1.0, "h": 1.0, "l": 1.0, "c": 1.0, "v": 1.0, "n": 1 },
        ] });
        let bars = parse_candles(&v, HOUR, 1_765_990_800_000, 1_765_998_000_000).unwrap();
        assert_eq!(bars.len(), 2, "the candle at the end of the page is the next page's");
        assert_eq!((bars[0].t, bars[0].v), (1_765_990_800_000, 100.0));
        assert_eq!((bars[1].t, bars[1].v), (1_765_994_400_000, 200.0));
        assert!(parse_candles(&json!({ "candles": [{ "t": 1 }] }), HOUR, 0, i64::MAX).is_err());
    }

    #[test]
    fn a_refusal_is_a_sentence_or_a_slow_down() {
        assert!(matches!(refused(&json!({ "message": "block range too large" })), Error::Shape(s) if s.contains("block range too large")));
        assert!(matches!(refused(&json!({ "message": "rate limit exceeded" })), Error::Limited { .. }));
        assert!(matches!(refused(&json!({ "code": -32603, "message": "Internal error: error getting block header from triedb and archive" })), Error::Offline(_)));
    }

    #[test]
    fn only_the_four_markets() {
        assert_eq!(SPOTS.map(|s| s.symbol), ["MON", "WETH", "cbBTC", "XAUt0"]);
        assert!(spot("NVDAx").is_err());
        assert!(SPOTS.iter().all(|s| s.market.len() == 42 && s.token.len() == 42 && s.market == s.market.to_lowercase()));
    }
}
