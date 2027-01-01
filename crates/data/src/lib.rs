//! Market data: venue clients, the local store, gaps.
//!
//! * [`Venue`]: one client per venue ([`Lighter`], [`Hyperliquid`], [`Binance`], [`Okx`]). Blocking calls, one request at a
//!   time per venue, paced below what the venue allows. Every request carries `User-Agent: truefill/0.1` and nothing
//!   else that tells who is asking: no cookies, no key, no account.
//! * [`Store`]: a folder of bars, funding and extra series. Nothing about the user is ever written in it.
//! * [`download`] / [`fill_gaps`]: fetch what the store lacks, page by page, so a cancel or a crash keeps what arrived.
//!
//! Funding has ONE rule in the store: an event at time `t` belongs to the bar with `open <= t < open + step`, and a
//! bar's funding is the sum of its events. And ONE rule for the venues: a payment belongs to the bar that CLOSES
//! when the venue charges it, so each client returns the charge moved one minute back (see [`Venue::funding`]).

mod archive;
mod binance;
mod error;
mod fetch;
pub mod figures;
mod hyperliquid;
mod kuru;
mod lighter;
mod net;
mod okx;
pub mod publish;
pub mod release;
mod store;

use serde::{Deserialize, Deserializer, Serialize};

pub use binance::Binance;
pub use error::{Error, DISK_FULL};
pub use fetch::{download, fill_gaps, funding_is_old, mend_funding, Progress, Summary};
pub use hyperliquid::Hyperliquid;
pub use kuru::{Fees as KuruFees, Kuru, Replay, Taker as KuruTaker};
pub use lighter::Lighter;
pub use net::banned_until;
pub use okx::{BookDay, BookGot, BookProgress, Okx};
pub use store::{by_tf, Asked, Damaged, Gap, Held, NoFigures, Store};

/// Every timeframe the app knows, shortest first.
pub const TIMEFRAMES: [&str; 6] = ["1m", "5m", "15m", "1h", "4h", "1d"];

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// Milliseconds in one bar of a timeframe, `None` for a timeframe the app does not know.
pub fn step_ms(tf: &str) -> Option<i64> {
    Some(match tf {
        "1m" => MINUTE,
        "5m" => 5 * MINUTE,
        "15m" => 15 * MINUTE,
        "1h" => HOUR,
        "4h" => 4 * HOUR,
        "1d" => DAY,
        _ => return None,
    })
}

/// One candle. `t` is the open time in milliseconds UTC, `v` the volume in coins.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bar {
    pub t: i64,
    pub o: f64,
    pub h: f64,
    pub l: f64,
    pub c: f64,
    pub v: f64,
}

/// One perpetual market as its venue describes it now. A figure the venue does not publish is NaN, which JSON
/// writes as `null` (and `null` reads back as NaN).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Market {
    pub venue: String,
    /// The venue's own name for the market, the one every other call takes (`SOL`, `kPEPE`, `SOLUSDT`,
    /// `SOL-USDT-SWAP`).
    pub symbol: String,
    /// The coin, for display (`SOL`).
    pub name: String,
    #[serde(default = "nan", deserialize_with = "nan_null")]
    pub price: f64,
    /// Change over 24 hours as a share: 0.01 = 1 %.
    #[serde(default = "nan", deserialize_with = "nan_null")]
    pub change_24h: f64,
    /// Volume over 24 hours in USD.
    #[serde(default = "nan", deserialize_with = "nan_null")]
    pub volume_24h: f64,
    /// Funding now, in percent per hour. Longs pay when it is above zero.
    #[serde(default = "nan", deserialize_with = "nan_null")]
    pub funding: f64,
    /// Open interest in USD, one side (longs, which equal shorts).
    #[serde(default = "nan", deserialize_with = "nan_null")]
    pub open_interest: f64,
    /// Taker fee as a share: 0.0005 = 0.05 %.
    #[serde(default = "nan", deserialize_with = "nan_null")]
    pub taker_fee: f64,
    pub price_decimals: u32,
    pub size_decimals: u32,
    /// A contract on a stock, a fund or a metal, which can split. `None` where the venue does not say, and in a list kept by 0.1.7 or
    /// older.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stock: Option<bool>,
}

fn nan() -> f64 {
    f64::NAN
}

fn nan_null<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    Ok(Option::<f64>::deserialize(d)?.unwrap_or(f64::NAN))
}

/// A venue's public market data. Calls block; one request at a time per venue, across every instance in the process.
pub trait Venue: Send + Sync {
    /// `"lighter"`, `"hyperliquid"`, `"binance"` or `"okx"`.
    fn id(&self) -> &'static str;
    /// `"Lighter"`, `"Hyperliquid"`, `"Binance"` or `"OKX"`.
    fn name(&self) -> &'static str;
    /// Of `1m 5m 15m 1h 4h 1d`, the ones the venue serves.
    fn timeframes(&self) -> &'static [&'static str];
    /// Every perpetual market that trades now, the busiest first.
    fn markets(&self) -> Result<Vec<Market>, Error>;
    /// Candles whose open time is in `[from, to]`, handed over in pages, oldest first, each page sorted by time.
    /// `on_page` returns `false` to stop. A stretch the venue has no candle for is simply absent.
    fn candles(&self, symbol: &str, tf: &str, from: i64, to: i64, on_page: &mut dyn FnMut(&[Bar]) -> bool) -> Result<(), Error>;
    /// Funding events `(time ms, percent for that interval)` with `from <= time <= to`, sorted by time. Longs pay
    /// when the percent is above zero.
    ///
    /// The time is NOT the venue's own stamp. It is the time the store files the payment under, so that the
    /// store's one rule (`open <= time < open + step`) puts it on the bar that CLOSES at the charge, on every
    /// timeframe: the position held through that bar is the one that paid.
    /// * Lighter stamps the hour on the clock at which it charged: one minute is taken off.
    /// * Hyperliquid, Binance and OKX stamp the settlement (on the hour, or a few milliseconds after it): it is
    ///   rounded to the nearest minute, then one minute is taken off.
    fn funding(&self, symbol: &str, from: i64, to: i64) -> Result<Vec<(i64, f64)>, Error>;
    /// How far back from now the venue serves this timeframe, in milliseconds. `None` = the whole life of a market.
    fn reach(&self, tf: &str) -> Option<i64>;
    /// How long a stretch one `funding` call should cover so that it stays a request or two. [`download`] asks for
    /// funding in pieces of this length, which lets it report progress and stop between them.
    fn funding_span(&self) -> i64 {
        20 * DAY
    }
    /// When this client began to read the venue's funding in another way than an earlier version did: the number of this way (the
    /// first is 1), and when the first market was listed whose payments the two can read differently: a market with older payments on disk is
    /// not one of them. [`download`] and [`mend_funding`] ask once more for what an older way left on disk.
    fn funding_way(&self) -> (u32, i64) {
        (1, i64::MAX)
    }
}

/// The client of one venue by its id.
pub fn venue(id: &str) -> Option<Box<dyn Venue>> {
    match id {
        "lighter" => Some(Box::new(Lighter::new())),
        "hyperliquid" => Some(Box::new(Hyperliquid::new())),
        "binance" => Some(Box::new(Binance::new())),
        "okx" => Some(Box::new(Okx::new())),
        "kuru" => Some(Box::new(Kuru::new())),
        _ => None,
    }
}

/// Every venue, in the order the app lists them.
pub fn venues() -> Vec<Box<dyn Venue>> {
    vec![Box::new(Lighter::new()), Box::new(Hyperliquid::new()), Box::new(Binance::new()), Box::new(Okx::new()), Box::new(Kuru::new())]
}

/// Whether a venue gives the order book of days that are over: OKX publishes a file a day, Kuru's book is on the chain.
pub fn publishes_book(venue: &str) -> bool {
    matches!(venue, "okx" | "kuru")
}

/// The days of `[from, to]` of a market's book that a venue gives, oldest first (none for the other venues).
pub fn book_days(venue: &str, symbol: &str, from: i64, to: i64) -> Result<Vec<BookDay>, Error> {
    match venue {
        "okx" => Okx::new().book_days(symbol, from, to),
        "kuru" => Kuru::new().book_days(symbol, from, to),
        _ => Ok(Vec::new()),
    }
}

/// The days of `[from, to]` a venue also gives as a lighter file (OKX: the book once a second), to price a long list of
/// trades on. [`book_day`] reads them like the others. None for the other venues.
pub fn light_days(venue: &str, symbol: &str, from: i64, to: i64) -> Result<Vec<BookDay>, Error> {
    match venue {
        "okx" => Okx::new().light_days(symbol, from, to),
        _ => Ok(Vec::new()),
    }
}

/// Reads one of those days into a recording's events, oldest first.
pub fn book_day(
    venue: &str,
    symbol: &str,
    day: &BookDay,
    on: &mut dyn FnMut(truefill_core::tape::Event) -> std::io::Result<()>,
    progress: &mut dyn FnMut(BookProgress),
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<BookGot, Error> {
    match venue {
        "okx" => Okx::new().book_day(symbol, day, on, progress, cancel),
        "kuru" => Kuru::new().book_day(symbol, day, on, progress, cancel),
        other => Err(Error::Unknown(format!("{} does not give its past order book.", venue_name(other)))),
    }
}

/// The display name of a venue id (the id itself when it is not one of ours).
pub(crate) fn venue_name(id: &str) -> &str {
    match id {
        "lighter" => "Lighter",
        "hyperliquid" => "Hyperliquid",
        "binance" => "Binance",
        "okx" => "OKX",
        "kuru" => "Kuru",
        "archive" => "Truefill's archive",
        "github" => "GitHub",
        "monad" => error::CHAIN,
        other => other,
    }
}

/// `x` moved down to a multiple of `step`.
pub(crate) fn floor_to(x: i64, step: i64) -> i64 {
    x.div_euclid(step) * step
}

/// `x` moved up to a multiple of `step`.
pub(crate) fn ceil_to(x: i64, step: i64) -> i64 {
    floor_to(x + step - 1, step)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps() {
        assert_eq!(step_ms("1m"), Some(60_000));
        assert_eq!(step_ms("4h"), Some(14_400_000));
        assert_eq!(step_ms("1d"), Some(86_400_000));
        assert_eq!(step_ms("2h"), None);
        assert!(TIMEFRAMES.iter().all(|tf| step_ms(tf).is_some()));
        assert_eq!((floor_to(-1, 10), ceil_to(-1, 10), floor_to(25, 10), ceil_to(25, 10), ceil_to(30, 10)), (-10, 0, 20, 30, 30));
    }

    #[test]
    fn venues_by_id() {
        let ids: Vec<&str> = venues().iter().map(|v| v.id()).collect();
        assert_eq!(ids, ["lighter", "hyperliquid", "binance", "okx", "kuru"]);
        for id in ids {
            let v = venue(id).unwrap();
            assert_eq!(v.id(), id);
            assert_eq!(v.name(), venue_name(id));
            assert!(v.timeframes().iter().all(|tf| step_ms(tf).is_some()));
        }
        assert!(venue("nope").is_none());
    }

    #[test]
    fn a_missing_figure_is_null_in_json() {
        let m = Market { venue: "binance".into(), symbol: "SOLUSDT".into(), name: "SOL".into(), price: 57.4, change_24h: -0.04, volume_24h: 1e9,
            funding: 0.0007, open_interest: f64::NAN, taker_fee: 0.0005, price_decimals: 2, size_decimals: 2, stock: None };
        let s = serde_json::to_string(&m).unwrap();
        assert!(s.contains("\"open_interest\":null"), "{s}");
        let back: Market = serde_json::from_str(&s).unwrap();
        assert!(back.open_interest.is_nan());
        assert_eq!((back.price, back.symbol.as_str(), back.size_decimals), (57.4, "SOLUSDT", 2));
        let short: Market = serde_json::from_str(r#"{"venue":"x","symbol":"A","name":"A","price_decimals":1,"size_decimals":0}"#).unwrap();
        assert!(short.price.is_nan() && short.taker_fee.is_nan());
    }
}
