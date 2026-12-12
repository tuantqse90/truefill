//! Names of the lines of indicators that draw more than one, in the order they are drawn:
//! `bollinger(20, 2).low`, `macd(12, 26, 9).signal`. An indicator not listed here gives `line0`, `line1`, ….

pub fn lines(id: &str) -> &'static [&'static str] {
    match id {
        "cross" => &["fast", "slow"],
        "adx" | "adxw" => &["adx", "plus", "minus"],
        "super" | "chand" | "aroon" | "orng" => &["up", "down"],
        "alli" => &["jaw", "teeth", "lips"],
        "gator" => &["upper", "lower"],
        "vortex" => &["plus", "minus"],
        "rwi" => &["high", "low"],
        "stoch" | "srsi" => &["k", "d"],
        "macd" => &["macd", "signal"],
        "ppo" => &["hist", "ppo", "signal"],
        "rvi" | "tsi" | "kst" | "fish" | "nvi" | "pvi" | "kvo" => &["line", "signal"],
        "bb" | "env" | "kelt" | "donch" | "starc" | "vwapb" | "avwap" => &["high", "low", "mid"],
        "sqz" => &["momentum", "zero", "on"],
        "volu" => &["volume", "average"],
        "ichi" => &["turn", "base"],
        "cks" => &["long", "short"],
        "regch" => &["mid", "high", "low"],
        "piv" | "pfib" => &["pivot", "r1", "s1", "r2", "s2", "r3", "s3"],
        "pcam" => &["pivot", "r1", "s1", "r2", "s2", "r3", "s3", "r4", "s4"],
        "pwood" => &["pivot", "r1", "s1", "r2", "s2"],
        "pday" | "pweek" => &["high", "low", "close"],
        _ => &[],
    }
}

/// Lines made from two others: (name, a, b) means `a - b`.
pub fn made(id: &str) -> &'static [(&'static str, &'static str, &'static str)] {
    match id {
        "bb" | "env" | "kelt" | "donch" | "starc" | "vwapb" | "avwap" => &[("size", "high", "low")],
        "macd" => &[("hist", "macd", "signal")],
        _ => &[],
    }
}
