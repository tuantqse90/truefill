//! What the reason a file gives for an exit says about the order: a stop, a take, a margin close, or an order the test sent by
//! itself. Every tester writes it its own way (`sl`, `[sl 1.0834]`, `s/l`, `StopLoss`, `trailing_stop_loss`, `Stop Loss 2`), so it is
//! read word by word. A reason with a word that is not known here is `Unknown`, and is said to the person: it is never taken
//! for the nearest one.
//!
//! Where the words come from: MetaTrader 4 (`s/l`, `t/p`, `[sl]`, `[tp]`, `so: 49%`, `close at stop`), MetaTrader 5 (`sl 1.0834`,
//! `[tp 1.0912]`, `DEAL_REASON_SL`, `_TP`, `_SO`), cTrader (`StopLoss`, `TakeProfit`, `StopOut`, `Closed`), Freqtrade (its `ExitType`),
//! vectorbt (`SL`, `TSL`, `TTP`, `TP`), NinjaTrader (`Stop loss`, `Profit target`, `Trail stop`, `Exit on session close`).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Stop,
    Take,
    /// The venue closed the position: its margin was used up.
    Liquidated,
    /// A stop or a take, and the word does not say which (`TP/SL`): the price does.
    Level,
    /// An order the test sent by itself: a signal, a time, the end of the test.
    Order,
    Unknown,
}

/// Words that say nothing about the kind of the order.
const PLAIN: &[&str] = &["hit", "reached", "triggered", "filled", "executed", "at", "on", "by", "in", "the", "of", "a", "order", "trade", "position", "long", "short", "price", "level", "loss",
    "profit", "full", "part", "first", "second", "third", "all", "half", "deal", "reason", "exchange", "atm", "initial", "fixed", "hard"];
/// Words for an order the test sent by itself.
const ORDER: &[&str] = &["exit", "exits", "exited", "close", "closed", "closing", "signal", "sell", "sold", "buy", "bought", "cover", "reverse", "reversed", "reversal", "turn", "flip", "opposite",
    "end", "final", "last", "market", "manual", "manually", "force", "forced", "emergency", "time", "timed", "timeout", "bars", "session", "eod", "expiry", "expired", "expiration", "rollover", "client",
    "expert", "mobile", "web", "custom", "partial", "rebalance"];
const STOP: &[&str] = &["sl", "stop", "stops", "stopped", "stoploss", "breakeven"];
/// A stop that follows the price. One on a profit (`TTP`, a trailing take profit) sells when the price turns, as a stop does.
const TRAIL: &[&str] = &["trail", "trailing", "trailed", "tsl", "ttp", "trailingstop", "trailstop", "trailingstoploss"];
const TAKE: &[&str] = &["tp", "take", "takeprofit", "target", "targets", "roi"];
const MARGIN: &[&str] = &["liquidated", "liquidation", "liquidate", "stopout", "margincall", "adl", "autodeleveraging"];
const TIME: &[&str] = &["time", "timed", "timeout", "bars", "session", "eod"];

/// The letters of a reason as words, in lower case: `[sl 1.0834]` is `sl`, `StopLoss2` is `stop loss`, `s/l` is `sl`.
fn words(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let (mut open, mut low) = (false, false);
    for c in s.chars() {
        if !c.is_alphabetic() { open = false; continue; }
        // StopLoss: a capital after a small letter begins a word
        if !open || (low && c.is_uppercase()) { out.push(String::new()); }
        (open, low) = (true, c.is_lowercase());
        if let Some(w) = out.last_mut() { w.extend(c.to_lowercase()); }
    }
    // s/l, S.L., t/p
    let mut k = 0;
    while k + 1 < out.len() {
        if matches!((out[k].as_str(), out[k + 1].as_str()), ("s", "l") | ("t", "p")) { let b = out.remove(k + 1); out[k].push_str(&b); }
        k += 1;
    }
    out
}

/// `None` when the file gives no reason.
pub fn of(said: &str) -> Option<Reason> {
    if said.trim().trim_matches(['"', '\'']).is_empty() { return None; }
    let w = words(said);
    let any = |list: &[&str]| w.iter().any(|x| list.contains(&x.as_str()));
    let next = |a: &str, b: &str| w.windows(2).any(|p| p[0] == a && p[1] == b);
    // every word is known, those of `list` too
    let only = |list: &[&str]| !w.is_empty() && w.iter().all(|x| list.contains(&x.as_str()) || PLAIN.contains(&x.as_str()) || ORDER.contains(&x.as_str()));
    let is = |list: &[&str]| w.iter().map(String::as_str).eq(list.iter().copied());
    // MetaTrader 4's word for a position that was open when the test ended
    if is(&["close", "at", "stop"]) { return Some(Reason::Order); }
    // MetaTrader's "so: 49.9%" is a stop out: "so" alone, or after "deal reason"
    if any(MARGIN) || next("stop", "out") || next("margin", "call") || next("margin", "close") || next("margin", "stop") || is(&["so"]) || is(&["deal", "reason", "so"]) { return Some(Reason::Liquidated); }
    let (trail, stop, take) = (any(TRAIL), any(STOP) || next("break", "even"), any(TAKE));
    Some(match (stop, take) {
        _ if trail => Reason::Stop,
        // "time stop": the test sold when the time was over
        (true, false) if any(TIME) => if only(STOP) { Reason::Order } else { Reason::Unknown },
        // "stop profit" is a take in some languages and a stop in others
        (true, false) if w.iter().any(|x| x == "profit") => Reason::Unknown,
        (true, false) => Reason::Stop,
        (true, true) => Reason::Level,
        // "target" and "take" are words of a strategy too ("target weight"): a take only when every other word is known
        (false, true) if any(TIME) || !only(TAKE) => Reason::Unknown,
        (false, true) => Reason::Take,
        (false, false) if only(&[]) && any(ORDER) => Reason::Order,
        (false, false) => Reason::Unknown,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(want: Reason, said: &[&str]) {
        for s in said {
            for form in [s.to_string(), s.to_uppercase(), s.to_lowercase(), format!("\"{s}\""), format!("  {s} ")] {
                assert_eq!(of(&form), Some(want), "{form:?} is {:?}", words(&form));
            }
        }
    }

    #[test]
    fn a_stop_in_every_testers_words() {
        // MetaTrader 4, MetaTrader 5
        all(Reason::Stop, &["s/l", "[sl]", "sl", "sl 1.0834", "[sl 1.0834]", "DEAL_REASON_SL"]);
        // cTrader, Freqtrade, vectorbt, NinjaTrader
        all(Reason::Stop, &["StopLoss", "Stop Loss", "stop_loss", "stoploss_on_exchange", "stoploss", "trailing_stop_loss", "TSL", "TTP", "Stop loss", "Trail stop", "Stop1"]);
        // as people write it
        all(Reason::Stop, &["SL hit", "sl_hit", "SL2", "S.L.", "Stop", "stopped out by price", "Stop order", "exit stop", "Trailing Stop", "trailing", "TrailingStop", "Break even stop", "breakeven", "trailing take profit"]);
    }

    #[test]
    fn a_take_in_every_testers_words() {
        all(Reason::Take, &["t/p", "[tp]", "tp", "tp 1.0912", "[tp 1.0912]", "DEAL_REASON_TP"]);
        all(Reason::Take, &["TakeProfit", "Take Profit", "take_profit", "roi", "Profit target", "Target1"]);
        all(Reason::Take, &["tp1", "TP2", "TP1 hit", "T.P.", "Take", "take profit 1", "takeprofit", "Partial TP", "partial_take_profit", "target reached"]);
    }

    #[test]
    fn a_margin_close_in_every_testers_words() {
        all(Reason::Liquidated, &["so: 49.9%/120.5/241.4", "[so 49.91%]", "so", "DEAL_REASON_SO", "StopOut", "Stop Out", "stop_out", "liquidation", "Liquidated Isolated Long", "margin call", "Margin close-out", "ADL"]);
    }

    #[test]
    fn an_order_the_test_sent_by_itself() {
        // MetaTrader 4's end of a test is no stop
        all(Reason::Order, &["close at stop", "close", "Closed", "DEAL_REASON_EXPERT", "DEAL_REASON_CLIENT"]);
        all(Reason::Order, &["exit_signal", "sell_signal", "force_exit", "emergency_exit", "custom_exit", "partial_exit", "sold_on_exchange", "Exit on session close", "time stop", "exit", "Exit long", "signal", "Turn", "End", "Reversal"]);
    }

    #[test]
    fn a_word_that_does_not_say_which_one() {
        all(Reason::Level, &["TP/SL", "SL/TP", "tp_sl", "stop or take", "Stop loss / Take profit"]);
    }

    #[test]
    fn a_word_that_is_not_known_is_not_guessed() {
        all(Reason::Unknown, &["XL", "ema_cross", "rsi > 70", "slow cross", "tpr", "so what", "target weight", "take over", "stop profit", "stop trading time", "1", "?", "DEAL_REASON_VMARGIN", "c\u{1eaf}t l\u{1ed7}"]);
        assert_eq!((of(""), of("  "), of("\"\"")), (None, None, None));
    }
}
