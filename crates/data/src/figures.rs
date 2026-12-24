//! The figures eleven indicators read and a market's own candles do not hold: open interest, who is long, what takers
//! bought and sold, the premium over the index (from Binance), and the funding and the closes of a second venue
//! (Hyperliquid). This computer asks the two venues itself, for the bars it already has, and keeps the answer beside them.
//!
//! What holds for all of them:
//! * A bar without a figure stays without one. Nothing is carried on, and nothing is taken for zero.
//! * They are asked for after the candles and never stand in their way: a venue that refuses is remembered in words
//!   ([`Asked::none`]) and the market is there all the same.
//! * The coin is checked by its price, not by its letters alone: two venues can list two coins under one name.
//! * Open interest and the two shares of longs reach 30 days back, which is what Binance keeps. They are readings AT a
//!   time, so a bar takes the one of its opening. The rest belongs to the whole bar and is asked for once it is over.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::binance::{Stat, PAGE, STAT_PAGE, STAT_REACH};
use crate::fetch::funding_holes;
use crate::net::now_ms;
use crate::store::{by_tf, Asked, NoFigures, Store};
use crate::{ceil_to, floor_to, step_ms, Bar, Binance, Error, Hyperliquid, Venue, DAY};

/// Bars of one timeframe the candles of Binance are read for: 60 calls each. 62 days of 1 minute, 312 days of 5.
const MOST_BARS: i64 = 90_000;
/// How far back the second venue is asked: ten calls for its funding.
const SECOND_REACH: i64 = 200 * DAY;
/// Candles of one timeframe Hyperliquid itself still has.
const SECOND_BARS: i64 = 4_999;
/// The closes of one coin on two venues are this close to each other at the middle bar.
const SAME_COIN: f64 = 0.03;

/// One kind of question. [`What::of`] has the order: the one that brings closes comes first, since the coin is checked on them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Takers,
    Premium,
    Interest,
    Accounts,
    Top,
    Closes,
    Payments,
}

impl What {
    fn of(venue: &str, tf: &str) -> &'static [What] {
        match venue {
            // the venue's own readings are 5 minutes apart at the finest
            "binance" if tf == "1m" => &[What::Takers, What::Premium],
            "binance" => &[What::Takers, What::Premium, What::Interest, What::Accounts, What::Top],
            _ => &[What::Closes, What::Payments],
        }
    }

    /// The series that says how far it has come.
    fn key(self) -> &'static str {
        match self {
            What::Takers => "buy",
            What::Premium => "pr",
            What::Interest => "oi",
            What::Accounts => "ls",
            What::Top => "top",
            What::Closes => "c2",
            What::Payments => "f2",
        }
    }

    /// The first bar that is worth asking for, of bars from `first` to `last`.
    fn earliest(self, first: i64, last: i64, step: i64, now: i64) -> i64 {
        let reach = match self {
            What::Takers | What::Premium => last - (MOST_BARS - 1) * step,
            What::Interest | What::Accounts | What::Top => now - STAT_REACH + step,
            What::Closes | What::Payments => now - SECOND_REACH.min(SECOND_BARS * step),
        };
        first.max(ceil_to(reach, step))
    }

    /// How long a stretch one call covers.
    fn span(self, step: i64) -> i64 {
        match self {
            What::Takers | What::Premium => PAGE as i64 * step,
            What::Interest | What::Accounts | What::Top => STAT_PAGE as i64 * step,
            What::Closes => (SECOND_BARS + 1) * step,
            // 480 payments, one an hour: one answer
            What::Payments => 20 * DAY,
        }
    }
}

/// What one call brought: points by series, and the closes of the bars where the answer has them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub series: Vec<(&'static str, Vec<(i64, f64)>)>,
    pub closes: Vec<(i64, f64)>,
}

/// Whoever answers the calls: the two venues, or a test that stands in for them.
pub trait Source {
    /// The bars of `symbol` that open in `[from, to]`, a stretch of one call.
    fn page(&self, what: What, symbol: &str, tf: &str, from: i64, to: i64) -> Result<Page, Error>;
}

/// The venues themselves.
#[derive(Default)]
pub struct Venues;

impl Source for Venues {
    fn page(&self, what: What, symbol: &str, tf: &str, from: i64, to: i64) -> Result<Page, Error> {
        let stat = |s: Stat| Binance::new().stat(s, symbol, tf, from, to);
        let one = |points: Vec<(i64, f64)>| Page { series: vec![(what.key(), points)], closes: Vec::new() };
        Ok(match what {
            What::Takers => {
                let v = Binance::new().takers(symbol, tf, from, to)?;
                Page { series: vec![("buy", v.iter().map(|x| (x.t, x.buy)).collect()), ("sell", v.iter().map(|x| (x.t, x.sell)).collect())], closes: v.iter().map(|x| (x.t, x.close)).collect() }
            }
            What::Premium => one(Binance::new().premium(symbol, tf, from, to)?),
            What::Interest => one(stat(Stat::Interest)?),
            What::Accounts => one(stat(Stat::Accounts)?),
            What::Top => one(stat(Stat::Top)?),
            What::Closes => {
                let mut closes = Vec::new();
                Hyperliquid::new().candles(symbol, tf, from, to, &mut |page| {
                    closes.extend(page.iter().map(|b| (b.t, b.c)));
                    true
                })?;
                Page { series: vec![("c2", closes.clone())], closes }
            }
            What::Payments => one(Hyperliquid::new().funding(symbol, from, to)?),
        })
    }
}

/// The market's coin on a venue that gives figures.
#[derive(Clone, Debug, PartialEq)]
pub struct Twin {
    pub symbol: String,
    /// Its price times this is the price on the market: 1000 for a market sold by the thousand whose twin is not.
    pub scale: f64,
}

/// A venue that is asked, and the coin's market there or why there is none.
#[derive(Clone, Debug, PartialEq)]
pub struct Giver {
    /// `"binance"` or `"hyperliquid"`.
    pub venue: &'static str,
    pub twin: Result<Twin, NoFigures>,
}

/// Brings the figures of one timeframe of a market up to its bars, and longer back where its bars go longer back. Only what
/// was never asked for is asked. Answers what is remembered of it; the only error is a data folder that can not be written.
/// `on` hears how many calls are done and how many there are for the venue at work.
pub fn figures(store: &Store, src: &dyn Source, (venue, symbol, tf): (&str, &str, &str), givers: &[Giver], on: &mut dyn FnMut(usize, usize), cancel: &AtomicBool) -> Result<Asked, Error> {
    let step = step_ms(tf).ok_or_else(|| Error::Unknown(format!("\"{tf}\" is not a timeframe the app knows.")))?;
    let mut asked = store.asked(venue, symbol, tf).unwrap_or_default();
    asked.t = now_ms();
    // a bar still forming has no figure yet: what takers bought in it is not known before it ends
    let bars: Vec<Bar> = store.bars(venue, symbol, tf)?.into_iter().filter(|b| b.t + step <= asked.t).collect();
    if bars.is_empty() {
        return Ok(asked);
    }
    for g in givers {
        let why = match &g.twin {
            Err(why) => Some(why.clone()),
            Ok(twin) => match ask(store, src, (venue, symbol, tf, step), g.venue, twin, &bars, &mut asked, on, cancel) {
                Err(e @ Error::Io(_)) => return Err(e),
                Err(e) => Some(NoFigures::Refused(e.to_string())),
                Ok(why) => why,
            },
        };
        match why {
            Some(why) => asked.none.insert(g.venue.to_string(), why),
            None => asked.none.remove(g.venue),
        };
        store.save_asked(venue, symbol, tf, &asked)?;
        if cancel.load(Ordering::Relaxed) {
            break;
        }
    }
    Ok(asked)
}

#[allow(clippy::too_many_arguments)]
fn ask(store: &Store, src: &dyn Source, (venue, symbol, tf, step): (&str, &str, &str, i64), giver: &str, twin: &Twin, bars: &[Bar], asked: &mut Asked, on: &mut dyn FnMut(usize, usize),
    cancel: &AtomicBool) -> Result<Option<NoFigures>, Error> {
    let (first, last) = (bars[0].t, bars[bars.len() - 1].t);
    let file = |key: &str| if key == "f2" { key.to_string() } else { by_tf(key, tf) };
    let kinds = What::of(giver, tf);
    // what each kind lacks, cut into calls
    let mut calls: Vec<(What, i64, Vec<(i64, i64)>)> = Vec::new();
    for &what in kinds {
        let from = what.earliest(first, last, step, asked.t);
        let held = store.series(venue, symbol, &file(what.key()))?;
        let runs = lacks(what, &held, asked.from.get(what.key()).copied(), from, last, step);
        let span = what.span(step);
        let cut = runs.iter().flat_map(|(a, z)| (0..).map(move |k| (a + k * span, (a + (k + 1) * span - 1).min(*z))).take_while(move |(a, _)| *a <= *z)).collect();
        calls.push((what, from, cut));
    }
    let (all, mut done) = (calls.iter().map(|c| c.2.len()).sum::<usize>(), 0);
    // checked on the first closes that ever came, and not again on every bar that follows
    let mut same = asked.from.contains_key(kinds[0].key());
    on(0, all);
    for (what, from, cut) in calls {
        for (a, z) in cut {
            if cancel.load(Ordering::Relaxed) || !store.holds(venue, symbol, tf) {
                return Ok(None);
            }
            let page = src.page(what, &twin.symbol, tf, a, z)?;
            if !same {
                match same_coin(bars, &page.closes, twin.scale) {
                    Some(true) => same = true,
                    Some(false) => return Ok(Some(NoFigures::OtherCoin)),
                    None => {}
                }
            }
            if same {
                for (key, points) in page.series {
                    let scaled = |x: f64| match key { "c2" => x * twin.scale, "buy" | "sell" => x / twin.scale, _ => x };
                    let points: Vec<(i64, f64)> = points.into_iter().filter(|p| p.0 >= a && p.0 <= z).map(|p| (p.0, scaled(p.1))).collect();
                    store.merge_series(venue, symbol, &file(key), &points)?;
                }
            }
            done += 1;
            on(done, all);
        }
        if !same {
            // not one bar in common: nothing says it is the same coin
            return Ok(None);
        }
        let known = asked.from.get(what.key()).copied().unwrap_or(from);
        asked.from.insert(what.key().to_string(), known.min(from));
    }
    Ok(None)
}

/// The stretches of `[from, last]` a kind was never asked for: before what was asked first, and after the newest point held.
/// The ends of a payment's stretch are times, not bars: it falls anywhere inside one.
fn lacks(what: What, held: &[(i64, f64)], asked: Option<i64>, from: i64, last: i64, step: i64) -> Vec<(i64, i64)> {
    if from > last {
        return Vec::new();
    }
    if what == What::Payments {
        let end = last + step - 1;
        let known = asked.is_some_and(|a| a <= from) && held.iter().any(|p| p.0 >= from && p.0 <= end);
        // a coin that is younger than the bars: what lies before its first payment was asked for already
        return funding_holes(held, from, end).into_iter().filter(|h| !(known && h.0 == from)).collect();
    }
    let (Some(asked), Some(newest)) = (asked, held.last()) else { return vec![(from, last)] };
    let next = (floor_to(newest.0, step) + step).max(asked).max(from);
    [(from, asked - step), (next, last)].into_iter().filter(|(a, z)| a <= z).collect()
}

/// Whether the closes are the same coin's: `None` when the two have no bar in common.
fn same_coin(bars: &[Bar], closes: &[(i64, f64)], scale: f64) -> Option<bool> {
    let mut off: Vec<f64> = closes.iter().filter_map(|(t, c)| bars.binary_search_by_key(t, |b| b.t).ok().map(|i| c * scale / bars[i].c - 1.0)).filter(|x| x.is_finite()).collect();
    if off.is_empty() {
        return None;
    }
    off.sort_by(|a, b| a.total_cmp(b));
    Some(off[off.len() / 2].abs() <= SAME_COIN)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HOUR;

    #[test]
    fn only_what_was_never_asked_for() {
        let h = HOUR;
        let held = [(10 * h, 1.0), (20 * h, 1.0)];
        assert_eq!(lacks(What::Premium, &[], None, 0, 30 * h, h), [(0, 30 * h)]);
        assert_eq!(lacks(What::Premium, &held, Some(10 * h), 10 * h, 30 * h, h), [(21 * h, 30 * h)]);
        // the market's bars go further back now
        assert_eq!(lacks(What::Premium, &held, Some(10 * h), 0, 20 * h, h), [(0, 9 * h)]);
        // a cancel before the end of the first time left no mark: all of it again
        assert_eq!(lacks(What::Premium, &held, None, 0, 20 * h, h), [(0, 20 * h)]);
        // nobody looked for longer than the venue keeps: the days between are not asked for, they are gone
        assert_eq!(lacks(What::Interest, &held, Some(10 * h), 25 * h, 30 * h, h), [(25 * h, 30 * h)]);
        assert_eq!(lacks(What::Interest, &held, Some(10 * h), 31 * h, 30 * h, h), []);
        // payments: every eight hours leaves no hole; a coin younger than the bars is not asked about its past twice
        let paid: Vec<(i64, f64)> = (2..5).map(|k| (k * 8 * h - 60_000, 0.1)).collect();
        assert_eq!(lacks(What::Payments, &paid, None, 0, 31 * h, h), [(0, 16 * h - 60_001)]);
        assert_eq!(lacks(What::Payments, &paid, Some(0), 0, 31 * h, h), []);
        assert_eq!(lacks(What::Payments, &paid, Some(0), 0, 40 * h, h), [(32 * h - 59_999, 41 * h - 1)]);
    }

    #[test]
    fn a_coin_is_known_by_its_price() {
        let bar = |t: i64, c: f64| Bar { t, o: c, h: c, l: c, c, v: 1.0 };
        let bars: Vec<Bar> = (0..5).map(|k| bar(k * HOUR, 10.0 + k as f64)).collect();
        let closes = |by: f64| -> Vec<(i64, f64)> { (0..5).map(|k| (k * HOUR, (10.0 + k as f64) * by)).collect() };
        assert_eq!(same_coin(&bars, &closes(1.001), 1.0), Some(true));
        assert_eq!(same_coin(&bars, &closes(1.2), 1.0), Some(false));
        assert_eq!(same_coin(&bars, &closes(0.001), 1000.0), Some(true), "sold by the thousand here and one by one there");
        assert_eq!(same_coin(&bars, &closes(0.001), 1.0), Some(false));
        // one bar in which the two venues ran apart does not make another coin of it
        let mut odd = closes(1.0);
        odd[2].1 *= 1.5;
        assert_eq!(same_coin(&bars, &odd, 1.0), Some(true));
        assert_eq!(same_coin(&bars, &[(90 * HOUR, 10.0)], 1.0), None);
    }

    #[test]
    fn what_each_venue_is_asked_and_how_far_back() {
        assert_eq!(What::of("binance", "1m"), [What::Takers, What::Premium]);
        assert_eq!(What::of("binance", "1h").len(), 5);
        assert_eq!(What::of("hyperliquid", "1h"), [What::Closes, What::Payments]);
        let (now, h) = (1_000 * DAY, HOUR);
        let (first, last) = (now - 400 * DAY, now - h);
        assert_eq!(What::Premium.earliest(first, last, h, now), first);
        assert_eq!(What::Premium.earliest(first, last, 60_000, now), last - 89_999 * 60_000);
        assert_eq!(What::Interest.earliest(first, last, h, now), now - 30 * DAY + h);
        assert_eq!(What::Closes.earliest(first, last, h, now), now - 200 * DAY);
        assert_eq!(What::Payments.earliest(first, last, 5 * 60_000, now), now - 4_999 * 5 * 60_000);
        assert_eq!(What::Closes.earliest(now - DAY, last, h, now), now - DAY);
    }
}
