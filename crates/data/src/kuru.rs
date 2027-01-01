//! Kuru: a spot order book on Monad (chain 143) whose every order lives on the chain. Measured on 17 and 18 Dec 2026:
//!
//! * Its second generation made its markets on 15 Oct 2026 (blocks 113,639,072 to 113,639,202), ANTx on 17 Nov. All
//!   ten of its USDC markets are served here: MON, WETH, cbBTC, XAUt0, and the stock tokens NVDAx, SPYx, TSLAx, QQQx,
//!   EWYx, ANTx.
//! * Candles and the market list are Kuru's own (`https://api.mainnet.kuru.io/api/v1/markets`, its "Data Source", no
//!   key): only the trades of its own book. `/{market}/candles` serves 1m, 5m, 1h, 6h and 1d, 5,000 a call, bounds on
//!   the candle's start in seconds, both inclusive, prices as integers in the market's price precision, volume in
//!   USDC times 1e18 (turned into coins here with the candle's typical price). A quiet bucket comes flat at the close
//!   before it with no volume, even before the start of the call; nothing comes before the market's first trade. 15m
//!   and 4h are made here from 5m and 1h. Fifteen calls in a row were all answered (18 Dec 2026); a "too many" stops
//!   the calls for ten seconds.
//! * The book is read from the chain through Monad's public RPC (`https://rpc.monad.xyz`, no key): `kuru/chain.rs`.
//! * Spot: no funding. Fees are rates in parts of 10,000,000 (1 bp = 1,000), charged in USDC. The market's own
//!   `makerFeePps()` and `takerFeePps()` (100,000 each, 1%, on all ten) are caps; what an account pays is the market's
//!   AccountCore's `effectiveSpotMakerFeePps` / `effectiveSpotTakerFeePps` for it, which for an account with no tier of
//!   its own is the default: 1.5 bps on a resting order, 4.5 bps on a taking one ([`Kuru::fees`], read 31 Dec 2026), and
//!   1 and 2 bps up to block 133,092,924 (22 Dec 2026, 19:04:28 UTC). The trade logs' `effectiveTakerFeePps` (3,000 blocks of four markets) were 350, 950 and
//!   2,000: 0.35, 0.95 and 2 bps (checked against the USDC two transactions moved), and the resting orders' own maker
//!   fee (`BookUpdatesPacked`, bytes 36 to 38) was 0 on 12,424 of 12,425 orders: the makers there have tiers of their
//!   own. Before 18 Dec 2026 this file read those logs as ten times as much (9.5 bps).
//! * Every request carries the generic `User-Agent` and nothing about the computer or its user.

use std::collections::HashMap;
use std::sync::Mutex;
use std::thread::sleep;
use std::time::Duration;

use serde_json::{json, Value};

use crate::net::{busiest_first, json_of, lock, num, patient, Limiter, Req};
use crate::{ceil_to, floor_to, step_ms, Bar, Error, Market, Venue, DAY, HOUR};

mod chain;

pub use chain::{Replay, Taker};

const RPC: &str = "https://rpc.monad.xyz";
const API: &str = "https://api.mainnet.kuru.io/api/v1/markets";
const API_PATH: &str = "/api/v1/markets";
/// Candles in one answer of Kuru's API.
const PAGE: i64 = 5_000;
/// Fee rates are parts of this.
const PPS: f64 = 10_000_000.0;
/// The fees read from the chain are asked again after this long.
const FEES_MS: i64 = 3_600_000;

/// Least time between two POSTs to the RPC; a "too many" that names no time stops the calls for ten seconds.
static PACE: Limiter = Limiter::holding("monad", 100, 10_000);
/// The same for Kuru's own API.
static DATA: Limiter = Limiter::holding("kuru", 200, 10_000);

/// One market: its symbol here, the contract that is its book, its base token (the zero address = MON, the chain's
/// own coin, as Kuru lists it), the day it was made (00:00 UTC, ms). The first whole day of its book is the next one.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Spot {
    pub symbol: &'static str,
    pub market: &'static str,
    pub token: &'static str,
    pub opened: i64,
}

/// 15 Oct 2026, the day the first markets were made.
const OCT15: i64 = 1_792_022_400_000;

/// Kuru's market list on 18 Dec 2026 (`marketAddress`, the base token's symbol and `tokenAddress`, `createdAt`).
const SPOTS: [Spot; 10] = [
    Spot { symbol: "MON", market: "0xc9de998e272d59a19cea3783c8dd44f87a86405d", token: "0x0000000000000000000000000000000000000000", opened: OCT15 },
    Spot { symbol: "WETH", market: "0x8121ee960066e4344a213f9ac7502395502aee7a", token: "0xee8c0e9f1bffb4eb878d8f15f368a02a35481242", opened: OCT15 },
    Spot { symbol: "cbBTC", market: "0xae8e0cf4a9ff696b5f6ec0b1339200eb4c09e422", token: "0xd18b7ec58cdf4876f6afebd3ed1730e4ce10414b", opened: OCT15 },
    Spot { symbol: "XAUt0", market: "0x9d29630ae2dcf02cb0cf05e17f45d95f01f15798", token: "0x01bff41798a0bcf287b996046ca68b395dbc1071", opened: OCT15 },
    Spot { symbol: "NVDAx", market: "0xf3fb2ec6ffb2a24506769bfaa3ad9b1eeb7d41eb", token: "0xc845b2894dbddd03858fd2d643b4ef725fe0849d", opened: OCT15 },
    Spot { symbol: "SPYx", market: "0xbb180c8b6d3ee0b4316b224c53b80dc4e354d24f", token: "0x90a2a4c76b5d8c0bc892a69ea28aa775a8f2dd48", opened: OCT15 },
    Spot { symbol: "TSLAx", market: "0xf884c7631a7150f28c139a3a9f8b669258b5b285", token: "0x8ad3c73f833d3f9a523ab01476625f269aeb7cf0", opened: OCT15 },
    Spot { symbol: "QQQx", market: "0xedf008258139ee23cf2bdb9c360f69131dc72708", token: "0xa753a7395cae905cd615da0b82a53e0560f250af", opened: OCT15 },
    Spot { symbol: "EWYx", market: "0xed3727e833200c849fbd18e15ed0d091c9b0f3af", token: "0x299c95eb52bfd5bc98d924bce17197b64864589b", opened: OCT15 },
    // made at 12:51 UTC on 17 Nov 2026
    Spot { symbol: "ANTx", market: "0xf2f7aa2d909af0791cb32e1fabae84aa3ffd834a", token: "0x909369940f22dc1c143ac78753a33f41597138b1", opened: 1_794_873_600_000 },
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

/// What a market charges, read from the chain ([`Kuru::fees`]). Rates are shares of the trade's USDC (0.0001 = 0.01%).
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct Fees {
    /// What an account with no fee tier of its own pays on a resting order, and on a taking one.
    pub maker: f64,
    pub taker: f64,
    /// The market's own caps (`makerFeePps()`, `takerFeePps()`): no account pays more.
    pub maker_cap: f64,
    pub taker_cap: f64,
    /// When it was read (ms).
    pub t: i64,
}

static FEES: Mutex<Option<HashMap<&'static str, Fees>>> = Mutex::new(None);

/// The Kuru client.
#[derive(Default)]
pub struct Kuru;

impl Kuru {
    /// What a taking order of an account with no tier of its own pays (`defaultSpotTakerFeePps`, see above): the market
    /// list's taker fee, and the app's default for Kuru.
    pub const TAKER_FEE: f64 = 0.00045;

    pub fn new() -> Kuru {
        Kuru
    }
}

pub(crate) fn spot(symbol: &str) -> Result<Spot, Error> {
    SPOTS.iter().find(|s| s.symbol == symbol).copied().ok_or_else(|| Error::Unknown(format!("Kuru has no market named {symbol}.")))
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
            let raw = PACE.call(&Req { url: RPC, body: Some(&body), cost: 0.0, gap_ms: 0 }, || Ok(()), |reply| PACE.body(reply, crate::error::CHAIN))?;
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
        return Error::Limited { venue: "monad".into(), wait_ms: 10_000 };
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

// ---- Kuru's own API

/// One GET of Kuru's API, a short "too many" waited out.
fn get(url: &str) -> Result<Value, Error> {
    let bytes = patient(|| DATA.call(&Req { url, body: None, cost: 0.0, gap_ms: 0 }, || Ok(()), |reply| DATA.body(reply, API_PATH)), |ms| sleep(Duration::from_millis(ms)))?;
    json_of(&bytes)
}

/// A market as Kuru's list gives it: units and the last day.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Listed {
    price_precision: f64,
    size_precision: f64,
    tick: f64,
    last: f64,
    change_pct: f64,
    volume_usd: f64,
}

/// The list (`?status=active`), by market address; the units are kept for the candles of the process.
fn listing() -> Result<HashMap<String, Listed>, Error> {
    let v = get(&format!("{API}?status=active"))?;
    let rows = v["data"].as_array().ok_or_else(|| Error::Shape("Kuru's market list is not a list".into()))?;
    let mut out = HashMap::new();
    for r in rows {
        let (Some(addr), Some(pp), Some(sp)) = (r["marketAddress"].as_str(), num(&r["pricePrecision"]), num(&r["sizePrecision"])) else { continue };
        if pp <= 0.0 || sp <= 0.0 {
            continue;
        }
        out.insert(addr.to_lowercase(), Listed {
            price_precision: pp,
            size_precision: sp,
            tick: num(&r["tickSize"]).unwrap_or(1.0),
            last: num(&r["lastPrice"]).map_or(f64::NAN, |x| x / pp),
            change_pct: num(&r["priceChange24hPct"]).unwrap_or(f64::NAN),
            volume_usd: num(&r["volume24h"]).map_or(f64::NAN, |x| x / 1e18),
        });
    }
    *lock(&PRECISION) = Some(out.iter().map(|(k, l)| (k.clone(), l.price_precision)).collect());
    Ok(out)
}

static PRECISION: Mutex<Option<HashMap<String, f64>>> = Mutex::new(None);

/// A market's price precision, from the list the first time.
fn precision(s: &Spot) -> Result<f64, Error> {
    if let Some(p) = lock(&PRECISION).as_ref().and_then(|m| m.get(s.market).copied()) {
        return Ok(p);
    }
    listing()?;
    lock(&PRECISION).as_ref().and_then(|m| m.get(s.market).copied()).ok_or_else(|| Error::Shape(format!("Kuru's market list has no {} market", s.symbol)))
}

/// The candles Kuru makes that a timeframe here is made of.
fn native(tf: &str) -> Option<(&'static str, i64)> {
    Some(match tf {
        "1m" => ("1m", 60_000),
        "5m" | "15m" => ("5m", 300_000),
        "1h" | "4h" => ("1h", HOUR),
        "1d" => ("1d", DAY),
        _ => return None,
    })
}

/// One answer of `/{market}/candles` (`{data: {t, o, h, l, c, v}}`, columns) as bars in coins, open times in `[a, b)`.
fn parse_candles(v: &Value, pp: f64, a: i64, b: i64) -> Result<Vec<Bar>, Error> {
    let d = &v["data"];
    let col = |k: &str| d[k].as_array().ok_or_else(|| Error::Shape(format!("Kuru's candles have no column {k}")));
    let (t, o, h, l, c, vol) = (col("t")?, col("o")?, col("h")?, col("l")?, col("c")?, col("v")?);
    let n = t.len();
    if [o.len(), h.len(), l.len(), c.len(), vol.len()].iter().any(|x| *x != n) {
        return Err(Error::Shape("Kuru's candle columns differ in length".into()));
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let (Some(ts), Some(o), Some(h), Some(l), Some(c), Some(q)) = (num(&t[i]), num(&o[i]), num(&h[i]), num(&l[i]), num(&c[i]), num(&vol[i])) else {
            return Err(Error::Shape("a candle of Kuru lacks its time or one of its figures".into()));
        };
        let ts = (ts * 1000.0) as i64;
        if ts < a || ts >= b {
            continue;
        }
        let (o, h, l, c) = (o / pp, h / pp, l / pp, c / pp);
        let typical = (h + l + c) / 3.0;
        let usd = q / 1e18;
        out.push(Bar { t: ts, o, h, l, c, v: if typical > 0.0 { usd / typical } else { 0.0 } });
    }
    out.sort_by_key(|x| x.t);
    out.dedup_by_key(|x| x.t);
    Ok(out)
}

/// Bars of a longer timeframe made from shorter ones (sorted): the first open, the highest high, the lowest low,
/// the last close, the volume added up.
fn combine(bars: &[Bar], step: i64) -> Vec<Bar> {
    let mut out: Vec<Bar> = Vec::new();
    for x in bars {
        let t = floor_to(x.t, step);
        match out.last_mut() {
            Some(y) if y.t == t => {
                y.h = y.h.max(x.h);
                y.l = y.l.min(x.l);
                y.c = x.c;
                y.v += x.v;
            }
            _ => out.push(Bar { t, ..*x }),
        }
    }
    out
}

/// One page: the native candles of `[a, b)`.
fn candles_page(s: &Spot, src: &str, src_step: i64, pp: f64, a: i64, b: i64) -> Result<Vec<Bar>, Error> {
    let url = format!("{API}/{}/candles?interval={src}&from={}&to={}&limit={PAGE}", s.market, a / 1000, (b - src_step) / 1000);
    parse_candles(&get(&url)?, pp, a, b)
}

/// One word of a view's answer as a number that fits 64 bits.
fn word(v: &Value, what: &str) -> Result<u64, Error> {
    let b = hex_bytes(v)?;
    let w = b.get(..32).ok_or_else(|| Error::Shape(format!("a Kuru market's {what} is cut short")))?;
    if w[..24].iter().any(|c| *c != 0) {
        return Err(Error::Shape(format!("a Kuru market's {what} is out of range")));
    }
    Ok(u64::from_be_bytes(w[24..].try_into().expect("8 bytes")))
}

/// `makerFeePps()`, `takerFeePps()`, `accountCore()` of a market; then its AccountCore's
/// `effectiveSpotMakerFeePps(0, cap)` and `effectiveSpotTakerFeePps(0, cap)`. Account 0 has no tier and no
/// referral, so the answer is the default rate held under the market's cap: what a new account pays.
fn read_fees(s: &Spot) -> Result<Fees, Error> {
    let got = rpc(&[view(s.market, "0x3299a291".into(), None), view(s.market, "0xeb7b683b".into(), None), view(s.market, "0x15b5b207".into(), None)])?;
    let (maker_cap, taker_cap) = (word(&got[0], "maker fee")?, word(&got[1], "taker fee")?);
    let core = hex_bytes(&got[2])?;
    let core = core.get(12..32).ok_or_else(|| Error::Shape("a Kuru market names no AccountCore".into()))?;
    let core = format!("0x{}", core.iter().map(|b| format!("{b:02x}")).collect::<String>());
    let ask = |sel: &str, cap: u64| view(&core, format!("{sel}{:064x}{cap:064x}", 0), None);
    let got = rpc(&[ask("0x0ad77aeb", maker_cap), ask("0xce3be2dc", taker_cap)])?;
    let (maker, taker) = (word(&got[0], "maker fee")?, word(&got[1], "taker fee")?);
    let share = |pps: u64| pps as f64 / PPS;
    let f = Fees { maker: share(maker), taker: share(taker), maker_cap: share(maker_cap), taker_cap: share(taker_cap), t: crate::net::now_ms() };
    if !(f.maker <= f.maker_cap && f.taker <= f.taker_cap && f.maker_cap <= 0.1 && f.taker_cap <= 0.1) {
        return Err(Error::Shape(format!("the fees read from Kuru's {} market are out of range", s.symbol)));
    }
    Ok(f)
}

impl Kuru {
    /// What a market charges an account with no fee tier of its own, and its caps, read from the chain (kept an
    /// hour). Two POSTs to Monad's RPC.
    pub fn fees(&self, symbol: &str) -> Result<Fees, Error> {
        let s = spot(symbol)?;
        if let Some(f) = lock(&FEES).as_ref().and_then(|m| m.get(s.symbol).copied()) {
            if crate::net::now_ms() - f.t < FEES_MS {
                return Ok(f);
            }
        }
        let f = read_fees(&s)?;
        lock(&FEES).get_or_insert_with(HashMap::new).insert(s.symbol, f);
        Ok(f)
    }

    /// The base token of a market (a paper bot's position handed to a trading app is named by it).
    pub fn token(&self, symbol: &str) -> Option<&'static str> {
        spot(symbol).ok().map(|s| s.token)
    }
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

    /// The ten markets, as Kuru's list gives them now: the last price, the change and the USD volume of the day.
    fn markets(&self) -> Result<Vec<Market>, Error> {
        let list = listing()?;
        let mut out = Vec::new();
        for s in &SPOTS {
            let Some(l) = list.get(s.market) else { continue };
            out.push(Market {
                venue: "kuru".into(),
                symbol: s.symbol.into(),
                name: s.symbol.into(),
                price: l.last,
                change_24h: l.change_pct / 100.0,
                volume_24h: l.volume_usd,
                funding: f64::NAN,
                open_interest: f64::NAN,
                taker_fee: Kuru::TAKER_FEE,
                price_decimals: decimals(l.price_precision as u128, l.tick as u128),
                size_decimals: decimals(l.size_precision as u128, 1),
                stock: None,
            });
        }
        busiest_first(&mut out);
        Ok(out)
    }

    fn candles(&self, symbol: &str, tf: &str, from: i64, to: i64, on_page: &mut dyn FnMut(&[Bar]) -> bool) -> Result<(), Error> {
        let s = spot(symbol)?;
        let step = step_ms(tf).filter(|_| self.timeframes().contains(&tf)).ok_or_else(|| Error::Unknown(format!("Kuru does not serve {tf} candles.")))?;
        let (src, src_step) = native(tf).ok_or_else(|| Error::Unknown(format!("Kuru does not serve {tf} candles.")))?;
        let pp = precision(&s)?;
        // a page holds whole bars of the timeframe asked
        let span = (PAGE * src_step / step).max(1) * step;
        let mut a = ceil_to(from.max(s.opened), step);
        let end = floor_to(to, step) + step;
        while a < end {
            let b = (a + span).min(end);
            let got = candles_page(&s, src, src_step, pp, a, b)?;
            let bars = if src_step == step { got } else { combine(&got, step) };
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

    fn reach(&self, _tf: &str) -> Option<i64> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shorter_candles_make_longer_ones() {
        let m5 = 300_000;
        let bar = |t: i64, o: f64, h: f64, l: f64, c: f64, v: f64| Bar { t, o, h, l, c, v };
        let got = combine(&[bar(0, 1.0, 2.0, 0.5, 1.5, 1.0), bar(m5, 1.5, 3.0, 1.0, 2.0, 2.0), bar(2 * m5, 2.0, 2.5, 0.2, 2.2, 3.0), bar(3 * m5, 2.2, 2.4, 2.1, 2.3, 4.0)], 3 * m5);
        assert_eq!(got.len(), 2);
        assert_eq!((got[0].t, got[0].o, got[0].h, got[0].l, got[0].c, got[0].v), (0, 1.0, 3.0, 0.2, 2.2, 6.0));
        assert_eq!((got[1].t, got[1].o, got[1].c, got[1].v), (3 * m5, 2.2, 2.3, 4.0));
        // an hour that starts in the middle of its 4h bar still lands in it
        assert_eq!(combine(&[bar(HOUR, 1.0, 1.0, 1.0, 1.0, 1.0)], 4 * HOUR)[0].t, 0);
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
    fn kurus_columns_become_bars_in_coins() {
        // the shape of /{market}/candles on 18 Dec 2026: integer prices in the market's precision, USDC volume x 1e18
        let v = json!({ "feedEpoch": 1, "marketSeq": 2, "data": {
            "t": [1797200040, 1797200100, 1797200160],
            "o": ["683800", "683800", "690000"], "h": ["700000", "683800", "690000"], "l": ["600000", "683800", "690000"],
            "c": ["650000", "683800", "690000"], "v": ["650000000000000000000", "0", "1"],
        } });
        let bars = parse_candles(&v, 1e8, 1_797_200_040_000, 1_797_200_160_000).unwrap();
        assert_eq!(bars.len(), 2, "the candle at the end of the page is the next page's");
        assert_eq!((bars[0].o, bars[0].h, bars[0].l, bars[0].c), (0.006838, 0.007, 0.006, 0.0065));
        // $650 at a typical price of 0.0065 = 100,000 coins
        assert!((bars[0].v - 100_000.0).abs() < 1e-6);
        assert_eq!((bars[1].c, bars[1].v), (0.006838, 0.0), "a quiet minute: flat at the close before, no volume");
        assert!(parse_candles(&json!({ "data": { "t": [1], "o": [] } }), 1e8, 0, i64::MAX).is_err());
        assert!(parse_candles(&json!({ "data": {} }), 1e8, 0, i64::MAX).is_err());
    }

    #[test]
    fn every_timeframe_has_kurus_candles_under_it() {
        for tf in Kuru.timeframes() {
            let (_, src) = native(tf).unwrap();
            assert_eq!(step_ms(tf).unwrap() % src, 0, "{tf}");
        }
        assert!(native("1w").is_none());
    }

    #[test]
    fn a_refusal_is_a_sentence_or_a_slow_down() {
        assert!(matches!(refused(&json!({ "message": "block range too large" })), Error::Shape(s) if s.contains("block range too large")));
        assert!(matches!(refused(&json!({ "message": "rate limit exceeded" })), Error::Limited { .. }));
        assert!(matches!(refused(&json!({ "code": -32603, "message": "Internal error: error getting block header from triedb and archive" })), Error::Offline(_)));
    }

    #[test]
    fn the_ten_markets() {
        assert_eq!(SPOTS.map(|s| s.symbol), ["MON", "WETH", "cbBTC", "XAUt0", "NVDAx", "SPYx", "TSLAx", "QQQx", "EWYx", "ANTx"]);
        assert!(spot("AAPLx").is_err());
        assert!(SPOTS.iter().all(|s| s.market.len() == 42 && s.market == s.market.to_lowercase() && s.opened % DAY == 0 && s.opened >= OCT15));
        assert!(SPOTS.iter().all(|s| s.token.len() == 42 && s.token == s.token.to_lowercase() && s.token != s.market));
        assert_eq!(Kuru.token("MON"), Some("0x0000000000000000000000000000000000000000"));
    }
}
