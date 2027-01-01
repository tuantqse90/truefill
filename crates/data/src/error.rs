//! What can go wrong, said in plain words.

use std::fmt;

use serde::Serialize;

use crate::net::now_ms;
use crate::venue_name;

/// What is said when a write finds no room. The host says the same of its own files (`ctx.rs`), and the screens look for its first words.
pub const DISK_FULL: &str = "The disk is full, so this was not saved. Make room and try again.";
/// Where Kuru's book and fees are read: not at Kuru. Stands as the `url_path` of a refusal there.
pub(crate) const CHAIN: &str = "Monad's public RPC, where Kuru's book is read,";

/// An error of this crate. `Display` is a sentence fit to show to the person using the app.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", content = "detail", rename_all = "snake_case")]
pub enum Error {
    /// The venue answered with a status that is not a success. `url_path` is the path alone: no host, no query.
    Http { status: u16, url_path: String },
    /// The venue refuses this computer's address (a block, too many calls, or its firewall). No call goes out before `until_ms`.
    Banned { venue: String, until_ms: i64 },
    /// The venue asked to slow down. Calls are refused here for `wait_ms` more.
    Limited { venue: String, wait_ms: i64 },
    /// The network did not answer (after two more tries).
    Offline(String),
    /// The venue answered something this crate does not understand.
    Shape(String),
    /// The data folder could not be read or written.
    Io(String),
    /// Anything else: an unknown market, an unknown timeframe, nothing on disk.
    Unknown(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Http { status, url_path } if url_path == CHAIN && *status >= 500 => write!(f, "{CHAIN} has trouble (it answered {status}). Try again later."),
            Error::Http { status, url_path } if url_path == CHAIN => write!(f, "{CHAIN} refused the request (it answered {status})."),
            Error::Http { status: 451, url_path } => write!(f, "The venue does not serve this region (it answered 451 to {url_path})."),
            Error::Http { status, url_path } if *status >= 500 => write!(f, "The venue has trouble on its side (it answered {status} to {url_path}). Try again later."),
            Error::Http { status, url_path } => write!(f, "The venue refused the request (it answered {status} to {url_path})."),
            // a block, a "slow down" or a firewall, and the time is Truefill's own when the venue names none
            Error::Banned { venue, until_ms } => write!(f, "{} refuses calls from this computer's address for now. Truefill asks nothing until {} UTC ({}).",
                venue_name(venue), utc(*until_ms), span(*until_ms - now_ms())),
            Error::Limited { venue, wait_ms } => write!(f, "{} asks to slow down. Try again in {}.", venue_name(venue), span(*wait_ms)),
            Error::Offline(why) => write!(f, "No answer from the network: {why}."),
            Error::Shape(why) => write!(f, "The venue's answer is not in the shape expected: {why}."),
            // no room left: on a Mac or Linux, and on Windows
            Error::Io(why) if why.contains("(os error 28)") || why.contains("(os error 112)") => f.write_str(DISK_FULL),
            Error::Io(why) => write!(f, "The data folder could not be read or written: {why}."),
            Error::Unknown(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for Error {}

/// A length of time in words: "in 40 seconds" style, without the "in".
fn span(ms: i64) -> String {
    let s = (ms.max(0) + 999) / 1000;
    let plural = |n: i64, unit: &str| format!("{n} {unit}{}", if n == 1 { "" } else { "s" });
    if s < 90 {
        plural(s, "second")
    } else if s < 90 * 60 {
        plural((s + 59) / 60, "minute")
    } else if s < 48 * 3600 {
        plural((s + 3599) / 3600, "hour")
    } else {
        plural((s + 86_399) / 86_400, "day")
    }
}

/// `2026-12-11 11:26`, the time of day in UTC.
pub(crate) fn utc(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let rest = ms.rem_euclid(86_400_000);
    // Days since 1970 to a date of the calendar in use today (Howard Hinnant's method).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", rest / 3_600_000, rest / 60_000 % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(utc(0), "1970-01-01 00:00");
        assert_eq!(utc(1_796_988_367_000), "2026-12-11 11:26");
        assert_eq!(utc(1_709_164_800_000), "2024-02-29 00:00");
        assert_eq!(utc(1_762_416_000_000), "2025-11-06 08:00");
    }

    #[test]
    fn plain_words() {
        let e = Error::Http { status: 400, url_path: "/api/v1/candles".into() };
        assert_eq!(e.to_string(), "The venue refused the request (it answered 400 to /api/v1/candles).");
        let e = Error::Limited { venue: "lighter".into(), wait_ms: 40_000 };
        assert_eq!(e.to_string(), "Lighter asks to slow down. Try again in 40 seconds.");
        let e = Error::Banned { venue: "binance".into(), until_ms: now_ms() + 5 * 60_000 };
        let s = e.to_string();
        assert!(s.starts_with("Binance refuses calls from this computer's address") && s.contains("UTC (5 minutes)"), "{s}");
        let e = Error::Limited { venue: "monad".into(), wait_ms: 10_000 };
        assert_eq!(e.to_string(), "Monad's public RPC, where Kuru's book is read, asks to slow down. Try again in 10 seconds.");
        let e = Error::Http { status: 503, url_path: CHAIN.into() };
        assert_eq!(e.to_string(), "Monad's public RPC, where Kuru's book is read, has trouble (it answered 503). Try again later.");
        assert_eq!(Error::Io("markets/lighter/SOL/1h.bars: No space left on device (os error 28)".into()).to_string(), DISK_FULL);
        assert_eq!((span(1), span(1000), span(89_000), span(3_600_000), span(3 * 86_400_000)), ("1 second".into(), "1 second".into(), "89 seconds".into(), "60 minutes".into(), "3 days".into()));
        let j = serde_json::to_value(Error::Banned { venue: "binance".into(), until_ms: 5 }).unwrap();
        assert_eq!(j["kind"], "banned");
        assert_eq!(j["detail"]["until_ms"], 5);
        let j = serde_json::to_value(Error::Offline("x".into())).unwrap();
        assert_eq!((j["kind"].as_str(), j["detail"].as_str()), (Some("offline"), Some("x")));
        let _: &dyn std::error::Error = &e;
    }
}
