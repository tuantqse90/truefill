//! OKX USDT perpetual swaps (`www.okx.com/api/v5`, the public calls). Measured on 11 Dec 2026:
//!
//! * `market/history-candles` answers up to 300 candles of a window `before < time < after`, newest first, back to
//!   the first trade of the market (SOL-USDT-SWAP 1m: 22 Jan 2021). There is a candle for every interval, traded or
//!   not, and the candle still open is in the answer. A window with no candle in it (before the listing) answers
//!   an empty list, so the first candle of a stretch is found by halving ([`first_from`]), not by walking windows.
//! * **Sizes are in CONTRACTS on this venue.** A candle's seventh figure (`volCcy`) is its volume in coins; a
//!   level of the live book and a trade are in contracts, to be multiplied by the contract's size
//!   ([`Okx::contract`]: 1 SOL, 0.01 BTC).
//! * The daily candle `1D` opens at 16:00 UTC. `1Dutc` opens at midnight UTC and is the one read here.
//! * `public/funding-rate-history` keeps about 94 days, 400 settlements an answer. Older settlements are in the
//!   venue's own monthly files (`public/market-data-history`, module 3: a zip of one CSV per market and month). A
//!   month there runs from 16:00 UTC of the day before its first. Their rates equal the API's on every settlement
//!   both have (Oct and Nov 2026: 183 of 183).
//! * **The files have no hole from 25 Feb 2022 16:00 UTC on.** Read whole for SOL, BTC, ETH, DOGE, XRP and LTC:
//!   September 2021 is there, October to December 2021 are not, January 2022 starts on the 16th, and February
//!   2022 lacks the settlement of the 25th at 08:00 (SOL and DOGE lack ten, from the 22nd). After that none is
//!   missing in any of the six. Candles go back further, but a bar whose funding is not known would be tested as
//!   if it cost nothing, so this client serves the venue from that instant ([`SINCE`]): every bar it hands over
//!   has its funding.
//! * A settlement is stamped a second or two after the hour in 2022, and on 18 Dec 2022 the venue settled late
//!   (08:03 to 08:48, then 18:54). They are filed where they were charged, like any other.
//! * A market settles every 8, 4, 2 or 1 hours; the rate is for that interval.
//! * An unknown market is a 200 with `code` 51001; every answer carries `code`, `"0"` when it went well.
//! * Limits by address (the venue's documentation, read that day): 20 calls in 2 s for candles, 10 in 2 s for
//!   funding, 5 in 2 s for the list of files. One request at a time here, 150 ms between two starts, longer after
//!   the two tighter ones.
//! * **"Too many" names no time.** Provoked on 12 Dec 2026 (eight calls of the list of files at once): HTTP 429,
//!   body `{"msg":"Too Many Requests","code":"50011"}`, no `Retry-After`. The limits are counted over two seconds,
//!   so the calls stop for 2.5 s ([`HOLD_MS`]) and the one refused is asked again, at most twice. This client's
//!   own pace never reaches a limit: it is another program on the same address that does.

use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::sync::Mutex;

use serde_json::Value;

use crate::net::{busiest_first, fig, int, json_of, lock, now_ms, num, patient, query, wait_out, Limiter, Reply, Req};
use crate::{ceil_to, floor_to, hyperliquid::filed_under, step_ms, Bar, Error, Market, Venue, DAY, HOUR, MINUTE};

mod book;
#[cfg(test)]
mod made;
pub use book::{BookDay, BookGot, BookProgress};

const BASE: &str = "https://www.okx.com";
/// 25 Feb 2022 16:00 UTC: the first settlement from which the venue's funding record has no hole. Nothing older is
/// served (see the note at the top).
const SINCE: i64 = 1_645_804_800_000;
/// Candles in one answer.
const PAGE: i64 = 300;
/// Settlements in one answer.
const FUNDING_PAGE: usize = 400;
/// The funding call holds about 94 days. What is older than this is read from the monthly files, which leaves a
/// week of both, so no settlement falls between them.
const FUNDING_KEPT: i64 = 87 * DAY;
/// One list of files may span 10 months at most.
const LIST_SPAN: i64 = 280 * DAY;
/// A list is asked this much wider than the stretch needed, so the months at its ends are in it.
const LIST_MARGIN: i64 = 40 * DAY;
const TAKER_FEE: f64 = 0.0005;
/// The gap after a funding call (10 in 2 s) and after a list of files (5 in 2 s).
const FUNDING_GAP_MS: u64 = 250;
const LIST_GAP_MS: u64 = 450;
/// No funding file is this large unpacked (a month of hourly settlements is about 35 KB).
const FILE_LIMIT: u64 = 8 << 20;

/// How long the calls stop after "too many": the venue counts its limits over two seconds and names no time.
const HOLD_MS: i64 = 2_500;
static PACE: Limiter = Limiter::holding("okx", 150, HOLD_MS);

/// The size of one contract of every swap in the last list seen, in coins.
static CONTRACTS: Mutex<Option<HashMap<String, f64>>> = Mutex::new(None);

/// What is known of one market's funding files: the address of each month's file by the start of the month, the
/// stretches a list was already asked for, and the files already read.
#[derive(Default)]
struct Files {
    urls: BTreeMap<i64, String>,
    listed: Vec<(i64, i64)>,
    rows: HashMap<i64, Vec<(i64, f64)>>,
}

static FILES: Mutex<Option<HashMap<String, Files>>> = Mutex::new(None);

/// The OKX client.
#[derive(Default)]
pub struct Okx;

impl Okx {
    pub fn new() -> Okx {
        Okx
    }

    /// One call of the API: the answer's `data`.
    fn get(&self, path: &str, query: &str, gap_ms: u64) -> Result<Value, Error> {
        let url = format!("{BASE}{path}?{query}");
        patient(|| {
            let body = PACE.call(&Req { url: &url, body: None, cost: 0.0, gap_ms }, || Ok(()), |reply| judge(reply, path))?;
            let out = answer(json_of(&body)?);
            // "too many" said in a 200's body stops the calls like a 429 does
            if let Err(Error::Limited { wait_ms, .. }) = &out { PACE.hold(*wait_ms); }
            out
        }, wait_out("okx"))
    }

    /// The size of one contract in coins (`SOL-USDT-SWAP`: 1, `BTC-USDT-SWAP`: 0.01). The live streams count in
    /// contracts. Asks for the list of markets when this one is not known yet.
    pub fn contract(&self, symbol: &str) -> Result<f64, Error> {
        let known = |symbol: &str| lock(&CONTRACTS).as_ref().and_then(|m| m.get(symbol).copied());
        if let Some(size) = known(symbol) {
            return Ok(size);
        }
        let v = self.get("/api/v5/public/instruments", "instType=SWAP", 0)?;
        remember(&v);
        known(symbol).ok_or_else(|| Error::Unknown(format!("OKX has no perpetual market named {symbol}.")))
    }

    /// Settlements in `[s0, s1]` from the funding call, `(settlement ms, percent)`. It answers the newest 400 of a
    /// window, so the window's end moves back until an answer is short.
    fn funding_api(&self, symbol: &str, s0: i64, s1: i64) -> Result<Vec<(i64, f64)>, Error> {
        let sym = query(symbol);
        let mut out = Vec::new();
        let mut after = s1 + 1;
        loop {
            let v = self.get("/api/v5/public/funding-rate-history", &format!("instId={sym}&before={}&after={after}&limit={FUNDING_PAGE}", s0 - 1), FUNDING_GAP_MS)?;
            let rows = parse_funding(&v)?;
            let Some(oldest) = rows.iter().map(|e| e.0).min() else { break };
            let full = rows.len() >= FUNDING_PAGE;
            out.extend(rows);
            if !full || oldest >= after {
                break;
            }
            after = oldest;
        }
        Ok(out)
    }

    /// Settlements in `[s0, s1]` from the venue's monthly files. A month with no file (before the venue began to
    /// publish them, or not published yet) is simply absent.
    fn funding_files(&self, symbol: &str, s0: i64, s1: i64) -> Result<Vec<(i64, f64)>, Error> {
        // which months are there: one list covers this stretch and the ones a download asks for next
        let listed = lock(&FILES).as_ref().and_then(|m| m.get(symbol)).is_some_and(|f| f.listed.iter().any(|(a, b)| *a <= s0 && s1 <= *b));
        if !listed {
            let Some(family) = symbol.strip_suffix("-SWAP") else { return Err(Error::Unknown(format!("OKX has no perpetual market named {symbol}."))) };
            let mut begin = s0 - LIST_MARGIN;
            while begin < s1 + LIST_MARGIN {
                let end = begin + LIST_SPAN;
                let v = self.get("/api/v5/public/market-data-history", &format!("module=3&instType=SWAP&instFamilyList={}&dateAggrType=monthly&begin={begin}&end={end}", query(family)), LIST_GAP_MS)?;
                let found = parse_files(&v, symbol);
                let mut all = lock(&FILES);
                let f = all.get_or_insert_with(HashMap::new).entry(symbol.to_string()).or_default();
                f.urls.extend(found);
                f.listed.push((begin + LIST_MARGIN, end - LIST_MARGIN));
                begin = end - 2 * LIST_MARGIN;
            }
            // one stretch out of the pieces just listed, so a need that spans two of them is known as listed
            let mut all = lock(&FILES);
            if let Some(f) = all.as_mut().and_then(|m| m.get_mut(symbol)) {
                f.listed.push((s0, s1));
            }
        }
        // a month's file holds the settlements from its start to the start of the next: 32 days reach past any month
        let months: Vec<(i64, String)> = lock(&FILES).as_ref().and_then(|m| m.get(symbol)).map(|f| f.urls.range(s0 - 32 * DAY..=s1).map(|(t, u)| (*t, u.clone())).collect()).unwrap_or_default();
        let mut out = Vec::new();
        for (month, url) in months {
            let held = lock(&FILES).as_ref().and_then(|m| m.get(symbol)).and_then(|f| f.rows.get(&month).cloned());
            let rows = match held {
                Some(rows) => rows,
                None => {
                    let path = url.split_once("://").and_then(|(_, rest)| rest.split_once('/')).map(|(_, p)| format!("/{}", p.split('?').next().unwrap_or(p))).unwrap_or_default();
                    let zip = PACE.call(&Req { url: &url, body: None, cost: 0.0, gap_ms: 0 }, || Ok(()), |reply| judge(reply, &path))?;
                    let rows = parse_file(&unzip(&zip)?, symbol)?;
                    if let Some(f) = lock(&FILES).as_mut().and_then(|m| m.get_mut(symbol)) {
                        f.rows.insert(month, rows.clone());
                    }
                    rows
                }
            };
            out.extend(rows.into_iter().filter(|e| e.0 >= s0 && e.0 <= s1));
        }
        Ok(out)
    }
}

/// Reads an answer by its status: the body of a success, "slow down" for 429, the status for the rest.
fn judge(reply: Reply, path: &str) -> Result<Vec<u8>, Error> {
    match reply.status {
        200..=299 => Ok(reply.body),
        429 => Err(Error::Limited { venue: "okx".into(), wait_ms: PACE.wait_ms(&reply) }),
        status => Err(Error::Http { status, url_path: path.to_string() }),
    }
}

/// The `data` of an answer `{code, msg, data}`. A `code` other than `"0"` is the venue saying no: an unknown
/// market in plain words, anything else with the venue's own message.
fn answer(mut v: Value) -> Result<Value, Error> {
    match v["code"].as_str() {
        Some("0") => Ok(v["data"].take()),
        Some("51001") => Err(Error::Unknown("OKX has no market of that name.".into())),
        Some("50011") => Err(Error::Limited { venue: "okx".into(), wait_ms: HOLD_MS }),
        code => {
            let said = match v["msg"].as_str() {
                Some(m) if !m.trim().is_empty() && !m.contains("IP") => format!(" (the venue says: {})", m.trim().chars().take(120).collect::<String>()),
                _ => String::new(),
            };
            Err(Error::Shape(format!("OKX answered code {}{said}", code.unwrap_or("none"))))
        }
    }
}

/// OKX's name of a timeframe.
fn bar_of(tf: &str) -> Option<&'static str> {
    Some(match tf {
        "1m" => "1m",
        "5m" => "5m",
        "15m" => "15m",
        "1h" => "1H",
        "4h" => "4H",
        "1d" => "1Dutc",
        _ => return None,
    })
}

/// Decimals a figure is written with: 0.0001 has 4, 0.01 has 2, 1 and 100 have 0.
fn decimals_of(x: f64) -> u32 {
    if !(x > 0.0 && x.is_finite()) {
        return 0;
    }
    let s = format!("{x:.10}");
    s.trim_end_matches('0').split_once('.').map_or(0, |(_, frac)| frac.len() as u32)
}

/// Keeps the contract size of every swap in a list of instruments.
fn remember(instruments: &Value) {
    let mut map = HashMap::new();
    for r in instruments.as_array().into_iter().flatten() {
        if let (Some(id), Some(size)) = (r["instId"].as_str(), contract_of(r)) {
            map.insert(id.to_string(), size);
        }
    }
    if !map.is_empty() {
        *lock(&CONTRACTS) = Some(map);
    }
}

/// Coins in one contract: `ctVal` times `ctMult`.
fn contract_of(r: &Value) -> Option<f64> {
    let size = num(&r["ctVal"])? * num(&r["ctMult"]).unwrap_or(1.0);
    (size > 0.0).then_some(size)
}

/// Markets out of four answers: `instruments` (which markets, their steps and contract), `tickers` (price, change,
/// volume), `funding-rate` (the rate of the period that is running, and how long a period is) and `open-interest`.
/// The last three may be missing: their figures are then NaN.
fn parse_markets(instruments: &Value, tickers: Option<&Value>, funding: Option<&Value>, interest: Option<&Value>) -> Result<Vec<Market>, Error> {
    let rows = instruments.as_array().ok_or_else(|| Error::Shape("OKX's list of instruments is not a list".into()))?;
    fn by_id(v: Option<&Value>) -> HashMap<&str, &Value> {
        v.and_then(|v| v.as_array()).into_iter().flatten().filter_map(|r| r["instId"].as_str().map(|s| (s, r))).collect()
    }
    let (tick, fund, oi) = (by_id(tickers), by_id(funding), by_id(interest));
    let mut out = Vec::new();
    for r in rows {
        // perpetual, quoted and settled in USDT, trading now
        if r["instType"].as_str() != Some("SWAP") || r["ctType"].as_str() != Some("linear") || r["settleCcy"].as_str() != Some("USDT") || r["state"].as_str() != Some("live") {
            continue;
        }
        let (Some(id), Some(contract)) = (r["instId"].as_str(), contract_of(r)) else { continue };
        let t = tick.get(id);
        let last = t.map(|t| fig(&t["last"])).unwrap_or(f64::NAN);
        let open = t.map(|t| fig(&t["open24h"])).unwrap_or(f64::NAN);
        // the rate is for one period: the time from this settlement to the next
        let per_hour = fund.get(id).and_then(|f| {
            let hours = (int(&f["nextFundingTime"])? - int(&f["fundingTime"])?) as f64 / HOUR as f64;
            (hours > 0.0).then(|| fig(&f["fundingRate"]) * 100.0 / hours)
        });
        out.push(Market {
            venue: "okx".into(),
            symbol: id.to_string(),
            name: r["ctValCcy"].as_str().filter(|s| !s.is_empty()).or_else(|| id.split('-').next()).unwrap_or(id).to_string(),
            price: last,
            change_24h: if open > 0.0 { last / open - 1.0 } else { f64::NAN },
            // `volCcy24h` is in coins
            volume_24h: t.map(|t| fig(&t["volCcy24h"]) * last).unwrap_or(f64::NAN),
            funding: per_hour.unwrap_or(f64::NAN),
            open_interest: oi.get(id).map(|o| fig(&o["oiUsd"])).unwrap_or(f64::NAN),
            taker_fee: TAKER_FEE,
            price_decimals: num(&r["tickSz"]).map(decimals_of).unwrap_or(0),
            // an order moves by `lotSz` contracts
            size_decimals: num(&r["lotSz"]).map(|lot| decimals_of(lot * contract)).unwrap_or(0),
            // 1 is crypto, 3 stocks and funds
            stock: r["instCategory"].as_str().filter(|c| !c.is_empty()).map(|c| c == "3"),
        });
    }
    busiest_first(&mut out);
    Ok(out)
}

/// Candles out of rows `[time, open, high, low, close, contracts, coins, quote, closed]`, oldest first. The volume
/// kept is the one in coins.
fn parse_candles(v: &Value) -> Result<Vec<Bar>, Error> {
    let rows = v.as_array().ok_or_else(|| Error::Shape("OKX's candles are not a list".into()))?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        match (int(&r[0]), num(&r[1]), num(&r[2]), num(&r[3]), num(&r[4]), num(&r[6])) {
            (Some(t), Some(o), Some(h), Some(l), Some(c), Some(v)) => out.push(Bar { t, o, h, l, c, v }),
            _ => return Err(Error::Shape("an OKX candle lacks its time or one of its figures".into())),
        }
    }
    out.sort_by_key(|b| b.t);
    out.dedup_by_key(|b| b.t);
    Ok(out)
}

/// Settlements out of `[{fundingTime, fundingRate, realizedRate}]` as `(settlement ms, percent for the period)`.
/// `realizedRate` is what was charged (the monthly files hold the same figure); an older row has `fundingRate` only.
fn parse_funding(v: &Value) -> Result<Vec<(i64, f64)>, Error> {
    let rows = v.as_array().ok_or_else(|| Error::Shape("OKX's funding history is not a list".into()))?;
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        match (int(&r["fundingTime"]), num(&r["realizedRate"]).or_else(|| num(&r["fundingRate"]))) {
            (Some(t), Some(rate)) => out.push((t, rate * 100.0)),
            _ => return Err(Error::Shape("an OKX funding row lacks its time or rate".into())),
        }
    }
    Ok(out)
}

/// The monthly funding files of one market in a list: `(start of the month ms, address)`.
fn parse_files(v: &Value, symbol: &str) -> Vec<(i64, String)> {
    let mut out = Vec::new();
    let prefix = format!("{symbol}-");
    for group in v.as_array().into_iter().flatten() {
        for detail in group["details"].as_array().into_iter().flatten() {
            for f in detail["groupDetails"].as_array().into_iter().flatten() {
                if let (Some(t), Some(name), Some(url)) = (int(&f["dateTs"]), f["filename"].as_str(), f["url"].as_str()) {
                    if name.starts_with(&prefix) && url.starts_with("https://") {
                        out.push((t, url.to_string()));
                    }
                }
            }
        }
    }
    out
}

/// Settlements out of a month's CSV (`instrument_name,funding_rate,funding_time`, read by its header) as
/// `(settlement ms, percent for the period)`.
fn parse_file(csv: &[u8], symbol: &str) -> Result<Vec<(i64, f64)>, Error> {
    let text = std::str::from_utf8(csv).map_err(|_| Error::Shape("an OKX funding file is not text".into()))?;
    let mut lines = text.lines().map(|l| l.trim()).filter(|l| !l.is_empty());
    let head: Vec<&str> = lines.next().unwrap_or("").split(',').map(|s| s.trim()).collect();
    let col = |name: &str| head.iter().position(|h| h.eq_ignore_ascii_case(name));
    let (Some(rate), Some(time)) = (col("funding_rate"), col("funding_time")) else {
        return Err(Error::Shape("an OKX funding file has no funding_rate and funding_time columns".into()));
    };
    let name = col("instrument_name");
    let mut out = Vec::new();
    for line in lines {
        let f: Vec<&str> = line.split(',').map(|s| s.trim()).collect();
        if name.is_some_and(|k| f.get(k).is_some_and(|n| *n != symbol)) {
            continue;
        }
        match (f.get(time).and_then(|s| s.parse::<i64>().ok()), f.get(rate).and_then(|s| s.parse::<f64>().ok()).filter(|x| x.is_finite())) {
            (Some(t), Some(r)) => out.push((t, r * 100.0)),
            _ => return Err(Error::Shape("a row of an OKX funding file lacks its time or rate".into())),
        }
    }
    Ok(out)
}

/// The first file of a zip, unpacked (a small one: a month of funding).
fn unzip(zip: &[u8]) -> Result<Vec<u8>, Error> {
    let bad = || Error::Shape("an OKX file is not a zip this app can read".into());
    let (packed, data) = zip_entry(zip)?;
    if !packed {
        return if data.len() as u64 > FILE_LIMIT { Err(bad()) } else { Ok(data.to_vec()) };
    }
    let mut out = Vec::new();
    flate2::read::DeflateDecoder::new(data).take(FILE_LIMIT + 1).read_to_end(&mut out).map_err(|_| bad())?;
    if out.len() as u64 > FILE_LIMIT {
        return Err(bad());
    }
    Ok(out)
}

/// The first file of a zip as it lies in it: whether it is deflated, and its bytes. Read by the zip's own
/// directory at its end: where the file starts, how long it is and how it was packed (stored or deflated, the
/// only two ways the venue's files use).
fn zip_entry(zip: &[u8]) -> Result<(bool, &[u8]), Error> {
    let bad = || Error::Shape("an OKX file is not a zip this app can read".into());
    let u16_at = |at: usize| zip.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize);
    let u32_at = |at: usize| zip.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    // the end record is the last 22 bytes, or sits before a comment
    let end = (0..=zip.len().saturating_sub(22)).rev().take(66_000).find(|at| zip[*at..].starts_with(b"PK\x05\x06")).ok_or_else(bad)?;
    let dir = u32_at(end + 16).ok_or_else(bad)?;
    if !zip.get(dir..).is_some_and(|d| d.starts_with(b"PK\x01\x02")) {
        return Err(bad());
    }
    let (method, packed, local) = (u16_at(dir + 10).ok_or_else(bad)?, u32_at(dir + 20).ok_or_else(bad)?, u32_at(dir + 42).ok_or_else(bad)?);
    if !zip.get(local..).is_some_and(|d| d.starts_with(b"PK\x03\x04")) {
        return Err(bad());
    }
    let start = local + 30 + u16_at(local + 26).ok_or_else(bad)? + u16_at(local + 28).ok_or_else(bad)?;
    let data = zip.get(start..start + packed).ok_or_else(bad)?;
    match method {
        0 => Ok((false, data)),
        8 => Ok((true, data)),
        _ => Err(bad()),
    }
}

/// Candles of `[a, b]` (open times on the grid of `step`) in pages of `page` bars, oldest first. `get(lo, hi, n)`
/// answers the NEWEST `n` candles with `lo <= time <= hi`, sorted by time. An empty window does not end the walk:
/// the first candle after it is looked for, and the walk goes on from there (a market asked from before its
/// listing, or a stretch the venue has nothing for).
fn walk(mut a: i64, b: i64, step: i64, page: i64, get: &mut dyn FnMut(i64, i64, i64) -> Result<Vec<Bar>, Error>, on_page: &mut dyn FnMut(&[Bar]) -> bool) -> Result<(), Error> {
    while a <= b {
        let end = (a + (page - 1) * step).min(b);
        let bars = get(a, end, page)?;
        if bars.is_empty() {
            match first_from(end + step, b, step, get)? {
                Some(t) => a = t,
                None => break,
            }
            continue;
        }
        if !on_page(&bars) {
            return Ok(());
        }
        a = end + step;
    }
    Ok(())
}

/// The time of the first candle in `[lo, hi]`, `None` when there is none. One call says whether there is any (it
/// answers the newest); halving the stretch before that one finds the first, in about as many calls as the stretch
/// has binary digits (23 for six years of minutes).
fn first_from(mut lo: i64, hi: i64, step: i64, get: &mut dyn FnMut(i64, i64, i64) -> Result<Vec<Bar>, Error>) -> Result<Option<i64>, Error> {
    if lo > hi {
        return Ok(None);
    }
    let Some(mut known) = get(lo, hi, 1)?.last().map(|x| x.t) else { return Ok(None) };
    while lo < known {
        let mid = lo + (known - lo) / step / 2 * step;
        match get(lo, mid, 1)?.last().map(|x| x.t) {
            Some(t) => known = t,
            None => lo = mid + step,
        }
    }
    Ok(Some(known))
}

impl Venue for Okx {
    fn id(&self) -> &'static str {
        "okx"
    }

    fn name(&self) -> &'static str {
        "OKX"
    }

    fn timeframes(&self) -> &'static [&'static str] {
        &["1m", "5m", "15m", "1h", "4h", "1d"]
    }

    fn markets(&self) -> Result<Vec<Market>, Error> {
        let instruments = self.get("/api/v5/public/instruments", "instType=SWAP", 0)?;
        remember(&instruments);
        // The three that follow only add figures. One that fails leaves its figures NaN, but "slow down" stops the
        // list: the caller must see it.
        let more = |r: Result<Value, Error>| match r {
            Ok(v) => Ok(Some(v)),
            Err(e @ Error::Limited { .. }) => Err(e),
            Err(_) => Ok(None),
        };
        let tickers = more(self.get("/api/v5/market/tickers", "instType=SWAP", 0))?;
        let funding = more(self.get("/api/v5/public/funding-rate", "instId=ANY", FUNDING_GAP_MS))?;
        let interest = more(self.get("/api/v5/public/open-interest", "instType=SWAP", 0))?;
        parse_markets(&instruments, tickers.as_ref(), funding.as_ref(), interest.as_ref())
    }

    fn candles(&self, symbol: &str, tf: &str, from: i64, to: i64, on_page: &mut dyn FnMut(&[Bar]) -> bool) -> Result<(), Error> {
        let (Some(step), Some(bar)) = (step_ms(tf), bar_of(tf)) else { return Err(Error::Unknown(format!("OKX does not serve {tf} candles."))) };
        let sym = query(symbol);
        let mut get = |lo: i64, hi: i64, n: i64| -> Result<Vec<Bar>, Error> {
            let v = self.get("/api/v5/market/history-candles", &format!("instId={sym}&bar={bar}&before={}&after={}&limit={n}", lo - 1, hi + 1), 0).map_err(|e| unknown_market(e, symbol))?;
            let mut page = parse_candles(&v)?;
            page.retain(|x| x.t >= lo && x.t <= hi);
            Ok(page)
        };
        walk(ceil_to(from.max(SINCE), step), floor_to(to.min(now_ms()), step), step, PAGE, &mut get, on_page)
    }

    /// OKX stamps the settlement on the hour, and the percent is for the whole period it closes (8, 4, 2 or 1
    /// hours). The time returned is that instant rounded to the nearest minute and moved one minute back, so the
    /// payment lands on the bar that CLOSES at the settlement, on every timeframe. The last 87 days come from the
    /// funding call, what is older from the venue's monthly files (a month with no file is simply absent: before
    /// 2022 only September 2021 has one).
    fn funding(&self, symbol: &str, from: i64, to: i64) -> Result<Vec<(i64, f64)>, Error> {
        let now = now_ms();
        // settlements whose filed time is in [from, to]
        let (s0, s1) = (from + MINUTE / 2, to.min(now) + MINUTE + MINUTE / 2);
        let edge = now - FUNDING_KEPT;
        let mut settled = Vec::new();
        if s0 <= edge {
            settled.extend(self.funding_files(symbol, s0, s1.min(edge)).map_err(|e| unknown_market(e, symbol))?);
        }
        if s1 > edge {
            settled.extend(self.funding_api(symbol, s0.max(edge), s1).map_err(|e| unknown_market(e, symbol))?);
        }
        let mut out: Vec<(i64, f64)> = settled.into_iter().map(|(t, pct)| (filed_under(t), pct)).filter(|e| e.0 >= from && e.0 <= to).collect();
        out.sort_by_key(|e| e.0);
        out.dedup_by_key(|e| e.0);
        Ok(out)
    }

    /// Every timeframe goes back to the first trade of the market, or to 25 Feb 2022 for a market older than the
    /// whole part of the venue's funding record.
    fn reach(&self, _tf: &str) -> Option<i64> {
        Some(now_ms() - SINCE)
    }

    fn funding_span(&self) -> i64 {
        // 400 settlements an answer: 16 days when a market settles every hour, 133 days at 8 hours; a stretch of
        // this length is two month files when it is old.
        60 * DAY
    }
}

/// "No market of that name" with the name in it.
fn unknown_market(e: Error, symbol: &str) -> Error {
    match e {
        Error::Unknown(m) if m == "OKX has no market of that name." => Error::Unknown(format!("OKX has no perpetual market named {symbol}.")),
        e => e,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn markets_from_the_venue_answers() {
        let instruments = json!([
            { "instId": "SOL-USDT-SWAP", "instType": "SWAP", "instCategory": "1", "ctType": "linear", "settleCcy": "USDT", "state": "live", "ctVal": "1", "ctMult": "1", "ctValCcy": "SOL", "tickSz": "0.01", "lotSz": "0.01" },
            { "instId": "BTC-USDT-SWAP", "instType": "SWAP", "instCategory": "3", "ctType": "linear", "settleCcy": "USDT", "state": "live", "ctVal": "0.01", "ctMult": "1", "ctValCcy": "BTC", "tickSz": "0.1", "lotSz": "0.01" },
            { "instId": "PEPE-USDT-SWAP", "instType": "SWAP", "ctType": "linear", "settleCcy": "USDT", "state": "live", "ctVal": "10000000", "ctMult": "1", "ctValCcy": "PEPE", "tickSz": "0.000000001", "lotSz": "0.1" },
            { "instId": "BTC-USD-SWAP", "instType": "SWAP", "ctType": "inverse", "settleCcy": "BTC", "state": "live", "ctVal": "100", "ctMult": "1", "ctValCcy": "USD", "tickSz": "0.1", "lotSz": "1" },
            { "instId": "OLD-USDT-SWAP", "instType": "SWAP", "ctType": "linear", "settleCcy": "USDT", "state": "suspend", "ctVal": "1", "ctMult": "1", "ctValCcy": "OLD", "tickSz": "0.1", "lotSz": "1" } ]);
        let tickers = json!([ { "instId": "SOL-USDT-SWAP", "last": "56.91", "open24h": "59.2", "vol24h": "10937313.61", "volCcy24h": "10937313.61" },
                              { "instId": "BTC-USDT-SWAP", "last": "46614.1", "open24h": "47510.2", "vol24h": "14104277.21", "volCcy24h": "141042.7721" } ]);
        let funding = json!([ { "instId": "SOL-USDT-SWAP", "fundingRate": "0.0000186380644303", "fundingTime": "1797019200000", "nextFundingTime": "1797048000000" },
                              { "instId": "PEPE-USDT-SWAP", "fundingRate": "0.0001", "fundingTime": "1797019200000", "nextFundingTime": "1797033600000" } ]);
        let interest = json!([ { "instId": "SOL-USDT-SWAP", "oi": "2717399.62", "oiCcy": "2717399.62", "oiUsd": "154647212.37" } ]);
        let list = parse_markets(&instruments, Some(&tickers), Some(&funding), Some(&interest)).unwrap();
        // the busiest first: BTC trades 141,042 coins at 46,614, SOL 10.9 million at 56.91
        assert_eq!(list.iter().map(|m| m.symbol.as_str()).collect::<Vec<_>>(), ["BTC-USDT-SWAP", "SOL-USDT-SWAP", "PEPE-USDT-SWAP"]);
        let (btc, sol, pepe) = (&list[0], &list[1], &list[2]);
        assert_eq!((sol.venue.as_str(), sol.name.as_str(), sol.price, sol.price_decimals, sol.size_decimals, sol.taker_fee, sol.open_interest), ("okx", "SOL", 56.91, 2, 2, 0.0005, 154647212.37));
        assert!((sol.change_24h - (56.91 / 59.2 - 1.0)).abs() < 1e-12);
        assert!((sol.volume_24h - 10937313.61 * 56.91).abs() < 1.0);
        assert!((sol.funding - 0.00186380644303 / 8.0).abs() < 1e-15, "the rate is for the 8 hours to the next settlement: {}", sol.funding);
        // the volume is the one in coins, not in contracts; an order moves by 0.01 contract of 0.01 BTC
        assert!((btc.volume_24h - 141042.7721 * 46614.1).abs() < 1.0);
        assert_eq!((btc.price_decimals, btc.size_decimals), (1, 4));
        assert!(btc.funding.is_nan() && btc.open_interest.is_nan());
        // 0.1 contract of ten million coins is a million coins: no decimals; and a period of 4 hours
        assert_eq!((pepe.price_decimals, pepe.size_decimals), (9, 0));
        assert!((pepe.funding - 0.01 / 4.0).abs() < 1e-15 && pepe.price.is_nan());
        assert_eq!((sol.stock, btc.stock, pepe.stock), (Some(false), Some(true), None), "a stock where the list says 3, not known where it says nothing");
        assert!(parse_markets(&json!({ "x": 1 }), None, None, None).is_err());
        assert_eq!((decimals_of(0.0001), decimals_of(0.01), decimals_of(1.0), decimals_of(100.0), decimals_of(0.0), decimals_of(0.01 * 0.01)), (4, 2, 0, 0, 0, 4));

        // the contract sizes are remembered for the live streams
        remember(&instruments);
        let o = Okx::new();
        assert_eq!((o.contract("SOL-USDT-SWAP"), o.contract("BTC-USDT-SWAP"), o.contract("PEPE-USDT-SWAP")), (Ok(1.0), Ok(0.01), Ok(10_000_000.0)));
    }

    #[test]
    fn an_answer_is_its_data_or_what_the_venue_said() {
        assert_eq!(answer(json!({ "code": "0", "msg": "", "data": [1, 2] })), Ok(json!([1, 2])));
        assert_eq!(answer(json!({ "code": "51001", "data": [], "msg": "Instrument ID, Instrument ID code, or Spread ID doesn't exist." })), Err(Error::Unknown("OKX has no market of that name.".into())));
        assert_eq!(unknown_market(Error::Unknown("OKX has no market of that name.".into()), "NOPE-USDT-SWAP").to_string(), "OKX has no perpetual market named NOPE-USDT-SWAP.");
        assert_eq!(answer(json!({ "code": "50011", "msg": "Too Many Requests" })), Err(Error::Limited { venue: "okx".into(), wait_ms: 2_500 }));
        assert!(matches!(answer(json!({ "code": "51000", "data": [], "msg": "Parameter bar error" })), Err(Error::Shape(s)) if s == "OKX answered code 51000 (the venue says: Parameter bar error)"));
        assert!(matches!(answer(json!({ "code": "50110", "msg": "Your IP 203.0.113.7 is not allowed" })), Err(Error::Shape(s)) if !s.contains("203.0.113.7")));
        assert!(matches!(answer(json!([1])), Err(Error::Shape(_))));
        let reply = |status: u16, retry_after: Option<i64>| Reply { status, body: b"{}".to_vec(), retry_after, used_weight: None };
        assert_eq!(judge(reply(200, None), "/p"), Ok(b"{}".to_vec()));
        // the venue's real refusal names no time: its limits are counted over two seconds
        assert_eq!(judge(reply(429, None), "/p"), Err(Error::Limited { venue: "okx".into(), wait_ms: 2_500 }));
        assert_eq!(judge(reply(429, Some(2)), "/p"), Err(Error::Limited { venue: "okx".into(), wait_ms: 2_000 }));
        assert_eq!(judge(reply(403, None), "/p"), Err(Error::Http { status: 403, url_path: "/p".into() }));
    }

    #[test]
    fn candles_and_funding_from_the_venue_answers() {
        // newest first, the open candle among them; BTC: 518,954 contracts are 5,189 coins
        let v = json!([ ["1797004800000", "46680.8", "46938", "46533.1", "46614.1", "518954.01", "5189.5401", "242333529.92858", "0"],
                        ["1797001200000", "45702.4", "47000", "45610.7", "46680.8", "1780146.23", "17801.4623", "824550803.19977", "1"] ]);
        let bars = parse_candles(&v).unwrap();
        assert_eq!(bars, [Bar { t: 1797001200000, o: 45702.4, h: 47000.0, l: 45610.7, c: 46680.8, v: 17801.4623 }, Bar { t: 1797004800000, o: 46680.8, h: 46938.0, l: 46533.1, c: 46614.1, v: 5189.5401 }]);
        assert!(parse_candles(&json!([["1797004800000", "1", "2"]])).is_err());
        assert!(parse_candles(&json!({})).is_err());
        assert_eq!((bar_of("1h"), bar_of("4h"), bar_of("1d"), bar_of("2h")), (Some("1H"), Some("4H"), Some("1Dutc"), None));
        // served from 25 Feb 2022 16:00 UTC, on every timeframe
        let o = Okx::new();
        let reach = o.reach("1m").unwrap();
        assert!((now_ms() - reach - SINCE).abs() < 1_000 && o.reach("1d").is_some() && SINCE % (8 * HOUR) == 0);
        assert_eq!(SINCE, 19_048 * DAY + 16 * HOUR, "day 19,048 since 1970 is 25 Feb 2022");

        let v = json!([ { "instId": "SOL-USDT-SWAP", "fundingRate": "0.0000690349665664", "realizedRate": "0.0000690349665664", "fundingTime": "1797004800000" },
                        { "instId": "SOL-USDT-SWAP", "fundingRate": "-0.0001", "fundingTime": "1796976000000" } ]);
        let f = parse_funding(&v).unwrap();
        assert_eq!((f[0].0, f[1].0), (1797004800000, 1796976000000));
        assert!((f[0].1 - 0.00690349665664).abs() < 1e-15 && (f[1].1 + 0.01).abs() < 1e-15);
        assert_eq!(filed_under(f[0].0), 1797004800000 - 60_000);
        assert!(parse_funding(&json!([{ "fundingTime": "1" }])).is_err());
    }

    #[test]
    fn a_month_of_funding_from_the_venue_file() {
        // a made-up month in the form of the venue's file (okx/made.rs)
        let zip = made::zip("MADE-USDT-SWAP-fundingrates-2026-11.csv", made::funding_csv().as_bytes());
        let csv = unzip(&zip).unwrap();
        assert_eq!(csv, made::funding_csv().as_bytes());
        assert!(csv.starts_with(b"instrument_name,funding_rate,funding_time"));
        let rows = parse_file(&csv, made::SYMBOL).unwrap();
        assert_eq!(rows.len(), 90, "three settlements a day for 30 days");
        // the month starts at 16:00 UTC of 31 Oct and ends before 16:00 UTC of 30 Nov
        assert_eq!((rows[0].0, rows[89].0), (1_793_462_400_000, 1_796_025_600_000));
        assert!((rows[0].1 - 0.01).abs() < 1e-15 && (rows[1].1 - 0.00123456789012).abs() < 1e-15);
        assert!(rows.iter().any(|r| r.1 < 0.0));
        assert!(rows.windows(2).all(|w| w[1].0 - w[0].0 == 8 * HOUR));
        // another market's rows are left out, a file without the columns is refused, and so is a broken zip
        assert!(parse_file(&csv, "ETH-USDT-SWAP").unwrap().is_empty());
        assert!(parse_file(b"a,b\n1,2\n", "SOL-USDT-SWAP").is_err());
        assert!(parse_file(b"funding_time,funding_rate\r\n1793462400000,0.0001\r\n", "SOL-USDT-SWAP").unwrap() == [(1_793_462_400_000, 0.01)]);
        assert!(unzip(&zip[..600]).is_err() && unzip(b"not a zip").is_err() && unzip(&[]).is_err());

        let list = json!([ { "dateAggrType": "monthly", "details": [ { "instFamily": "SOL-USDT", "groupDetails": [
            { "dateTs": "1793462400000", "filename": "SOL-USDT-SWAP-fundingrates-2026-11.zip", "sizeMB": "0", "url": "https://static.okx.com/cdn/okex/traderecords/swaprates/monthly/202611/SOL-USDT-SWAP-fundingrates-2026-11.zip?v=1001" },
            { "dateTs": "1790784000000", "filename": "SOL-USDT-SWAP-fundingrates-2026-10.zip", "sizeMB": "0", "url": "https://static.okx.com/cdn/okex/traderecords/swaprates/monthly/202610/SOL-USDT-SWAP-fundingrates-2026-10.zip?v=1001" },
            { "dateTs": "1790784000000", "filename": "SOL-USDT-260327-fundingrates-2026-10.zip", "url": "https://static.okx.com/x.zip" },
            { "dateTs": "1790784000000", "filename": "SOL-USDT-SWAP-fundingrates-2026-09.zip", "url": "ftp://elsewhere/x.zip" } ] } ] } ]);
        let files = parse_files(&list, "SOL-USDT-SWAP");
        assert_eq!(files.iter().map(|f| f.0).collect::<Vec<_>>(), [1_793_462_400_000, 1_790_784_000_000]);
        assert!(parse_files(&json!([{ "details": [] }]), "SOL-USDT-SWAP").is_empty());
    }

    /// A venue with one candle an hour from `first` on, answering as OKX does: the newest `n` of a window.
    fn fake<'a>(first: i64, holes: &[(i64, i64)], calls: &'a std::cell::Cell<usize>) -> impl FnMut(i64, i64, i64) -> Result<Vec<Bar>, Error> + 'a {
        let holes = holes.to_vec();
        move |lo, hi, n| {
            calls.set(calls.get() + 1);
            let mut out: Vec<Bar> = (ceil_to(lo.max(first), HOUR)..=hi).step_by(HOUR as usize).filter(|t| !holes.iter().any(|(a, b)| t >= a && t <= b))
                .map(|t| Bar { t, o: 1.0, h: 1.0, l: 1.0, c: 1.0, v: 0.0 }).collect();
            let cut = out.len().saturating_sub(n as usize);
            Ok(out.split_off(cut))
        }
    }

    #[test]
    fn pages_come_oldest_first_and_an_empty_stretch_is_jumped() {
        let calls = std::cell::Cell::new(0);
        let seen = |from: i64, to: i64, first: i64, holes: &[(i64, i64)]| -> (Vec<(i64, i64, usize)>, usize) {
            calls.set(0);
            let mut pages = Vec::new();
            let mut get = fake(first, holes, &calls);
            walk(from, to, HOUR, 300, &mut get, &mut |p: &[Bar]| { pages.push((p[0].t / HOUR, p[p.len() - 1].t / HOUR, p.len())); true }).unwrap();
            (pages, calls.get())
        };
        // 700 hours, all there: three pages, three calls
        assert_eq!(seen(0, 699 * HOUR, 0, &[]), (vec![(0, 299, 300), (300, 599, 300), (600, 699, 100)], 3));
        // asked from six years before the listing: the first candle is found by halving, then pages from it
        let listed = 52_560 * HOUR;
        let (pages, n) = seen(0, listed + 449 * HOUR, listed, &[]);
        assert_eq!(pages, vec![(52_560, 52_859, 300), (52_860, 53_009, 150)]);
        assert!(n <= 2 + 2 + 17, "one empty window, one look for anything later, 16 halvings, two pages: {n}");
        // a hole of 1,000 hours inside: jumped the same way, nothing after it is lost
        let (pages, _) = seen(0, 1_999 * HOUR, 0, &[(450 * HOUR, 1_449 * HOUR)]);
        assert_eq!(pages, vec![(0, 299, 300), (300, 449, 150), (1_450, 1_749, 300), (1_750, 1_999, 250)]);
        // nothing at all in the stretch (a market that ended, or asked before a listing that is later still)
        assert_eq!(seen(0, 999 * HOUR, 5_000 * HOUR, &[]), (vec![], 2));
        // `on_page` saying stop ends it, and a failure is passed on
        calls.set(0);
        let mut get = fake(0, &[], &calls);
        let mut got = 0;
        walk(0, 999 * HOUR, HOUR, 300, &mut get, &mut |_| { got += 1; false }).unwrap();
        assert_eq!((got, calls.get()), (1, 1));
        let mut fails = |_: i64, _: i64, _: i64| -> Result<Vec<Bar>, Error> { Err(Error::Offline("x".into())) };
        assert_eq!(walk(0, 999 * HOUR, HOUR, 300, &mut fails, &mut |_| true), Err(Error::Offline("x".into())));
        // the first candle of a stretch, whatever its place
        for first in [0, 1, 2, 3, 7, 63, 64, 65, 999, 1_000] {
            calls.set(0);
            let mut get = fake(first * HOUR, &[], &calls);
            assert_eq!(first_from(0, 1_000 * HOUR, HOUR, &mut get), Ok(Some(first * HOUR)), "first at {first}");
            assert!(calls.get() <= 12, "{} calls for a stretch of 1,001 bars", calls.get());
        }
        let mut get = fake(2_000 * HOUR, &[], &calls);
        assert_eq!((first_from(0, 1_000 * HOUR, HOUR, &mut get), first_from(5, 4, HOUR, &mut get)), (Ok(None), Ok(None)));
    }
}
