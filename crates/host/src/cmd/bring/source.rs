//! Which venue's candles a finished test was made of, on which clock, and whether it filled at a bar's open or its close.
//!
//! A file names an order's bar and never the moment in it, and its prices are another venue's. Beside OKX's candles an order
//! at the open and one filled inside the bar look alike, a few bps from the open, and no share of the price tells them apart.
//! On the candles the test ran on, an order at the market has the bar's price to the last digit. So the entries are laid on
//! each venue, clock and end of the bar (a [`Reading`]), and the one they equal is where the list comes from.
//!
//! A list can also be one price step off throughout: the slippage of the test. The opens of two venues are seldom equal on a
//! coin with a fine price step, but often on one whose step is large against its price: two venues then share many of their
//! opens, up to half. A match on such a bar says nothing about where the list comes from, so there only the bars on
//! which the venues differ say anything.

use serde::{Deserialize, Serialize};
use truefill_core::engine::Trade;
use truefill_data::Bar;

use super::{bar, STEPS, MINUTE};

/// The share of a list's entries that have to equal their bar's price, in hundredths, and how many at least.
const SAME: usize = 95;
pub const LEAST: usize = 8;
/// Fewer than `SAME` and still this many: the venue, and a bot that enters by stops or limits too. Two venues share half their
/// opens at most, so a list of a third one stays below it.
const MOSTLY: usize = 70;
/// How many of them have to stand on bars where the other venue has another price.
const TOLD: usize = 4;
/// The largest slippage asked about, as a share.
const FAR: f64 = 0.02;

/// The clocks a chart can be on, in minutes ahead of UTC. UTC first: of two that fit alike it is the likely one.
pub const CLOCKS: [i64; 34] = [0, 60, 120, 180, 210, 240, 270, 300, 330, 345, 360, 390, 420, 480, 540, 570, 600, 660, 720, 780, -60, -120, -180, -210, -240, -300, -360, -420, -480, -540, -570, -600, -660, -720];

/// The candles of one venue, in UTC and oldest first, `base` ms apart, in the coins the trades are counted in.
pub struct Candles { pub venue: &'static str, pub base: i64, pub bars: Vec<Bar> }

/// One way to read a list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    pub venue: String,
    /// The smallest step of the venue's prices.
    pub unit: f64,
    /// Minutes the file's clock is ahead of UTC, and the length of its bars on that clock.
    pub zone: i64,
    pub step: i64,
    /// Orders at the market fill at the close of the bar they name.
    pub at_close: bool,
}

/// How much worse than the bar's price a test filled every order: in the venue's smallest price unit, or as a share.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Slip { Steps(i64), Share(f64) }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Found {
    Yes(Reading),
    /// Every entry is worse than its bar's price by the same distance. A slippage the test added, or a bot that enters there: only the
    /// person knows.
    Off(Reading, Slip),
    /// The venue is clear, but more than one entry in twenty filled inside its bar.
    Mixed(Reading),
    /// Too few entries to tell anything.
    Few,
    /// No venue whose candles we read, or too many of the entries filled inside their bars to tell.
    No,
}

/// The smallest unit all these prices are written in.
pub fn unit(bars: &[Bar]) -> f64 {
    (0..=12).map(|d| 10f64.powi(-d)).find(|k| bars.iter().flat_map(|b| [b.o, b.h, b.l, b.c]).all(|p| p / k > 0.5 && (p / k - (p / k).round()).abs() < 1e-4)).unwrap_or(1e-12)
}

/// The finer bars that make up the one from `t` on, or nothing when one of them is missing or `t` is not the start of one.
pub fn within(bars: &[Bar], base: i64, t: i64, step: i64) -> Option<&[Bar]> {
    let i = bars.partition_point(|b| b.t < t);
    let own = &bars[i..i + bars[i..].partition_point(|b| b.t < t + step)];
    (own.first().is_some_and(|b| b.t == t) && own.len() as i64 * base == step).then_some(own)
}

/// A price without the slippage the test added: `way` is +1 for a buy, -1 for a sell.
pub fn bare_price(p: f64, way: i8, slip: Option<Slip>, unit: f64) -> f64 {
    match slip { None => p, Some(Slip::Steps(n)) => p - way as f64 * n as f64 * unit, Some(Slip::Share(s)) => p / (1.0 + way as f64 * s) }
}

/// A reading laid on the entries: the price the bar has where an order at the market fills, and whether the entry has it too.
struct Laid { r: Reading, at: Vec<Option<f64>>, same: Vec<bool>, n: usize }

impl Laid {
    fn of(c: &Candles, r: Reading, trades: &[Trade], slip: Option<Slip>) -> Laid {
        let at: Vec<Option<f64>> = trades.iter().map(|t| within(&c.bars, c.base, t.t_in - r.zone * MINUTE, r.step).map(|own| if r.at_close { own[own.len() - 1].c } else { own[0].o })).collect();
        let same: Vec<bool> = trades.iter().zip(&at).map(|(t, x)| x.is_some_and(|x| (bare_price(t.inp, t.side, slip, r.unit) - x).abs() < r.unit / 2.0)).collect();
        let n = same.iter().filter(|x| **x).count();
        Laid { r, at, same, n }
    }

    /// The moment its orders fill at, counted from the times in the file.
    fn moment(&self) -> i64 { (if self.r.at_close { self.r.step } else { 0 }) - self.r.zone * MINUTE }

    /// Whether the entries speak for this reading and against the other. Beside stops one may have the other venue's price by
    /// chance (`mixed`): that names the venue in a sentence, and never lets a price through.
    fn beats(&self, other: &Laid, mixed: bool) -> bool {
        // another moment has to fit far worse. The close of a bar and the open of the next are one moment on one venue
        if self.moment() != other.moment() { return other.n * 2 <= self.n; }
        if self.r.venue == other.r.venue { return true; }
        let half = self.r.unit.min(other.r.unit) / 2.0;
        let apart = |i: usize| match (self.at[i], other.at[i]) { (Some(a), Some(b)) => (a - b).abs() >= half, _ => true };
        let told = (0..self.same.len()).filter(|i| self.same[*i] && apart(*i)).count();
        let against = (0..self.same.len()).filter(|i| other.same[*i] && !self.same[*i]).count();
        told >= TOLD && (against == 0 || mixed && against * TOLD <= told)
    }

    /// The one distance every entry is worse than its bar's price by, if there is one.
    fn off(&self, trades: &[Trade]) -> Option<Slip> {
        let mut d: Vec<(f64, f64)> = trades.iter().zip(&self.at).filter_map(|(t, x)| x.map(|x| (t.side as f64 * (t.inp - x), x))).collect();
        if d.len() < LEAST { return None; }
        d.sort_by(|a, b| a.0.total_cmp(&b.0));
        let unit = self.r.unit;
        let steps = (d[d.len() / 2].0 / unit).round() as i64;
        d.sort_by(|a, b| (a.0 / a.1).total_cmp(&(b.0 / b.1)));
        let share = d[d.len() / 2].0 / d[d.len() / 2].1;
        if share > FAR { return None; }
        // how far the entries are from either, when all but one in twenty are within half a step of it
        let miss = |f: &dyn Fn(f64) -> f64| {
            let near: Vec<f64> = d.iter().map(|(d, x)| (d - f(*x)).abs()).filter(|m| *m < unit / 2.0).collect();
            (near.len() * 100 >= trades.len() * SAME).then(|| near.iter().sum::<f64>() / near.len() as f64)
        };
        let step = if steps > 0 { miss(&|_| steps as f64 * unit) } else { None };
        let part = if share > 1e-7 { miss(&|x| x * share) } else { None };
        match (step, part) { (Some(a), Some(b)) if b < a => Some(Slip::Share(share)), (Some(_), _) => Some(Slip::Steps(steps)), (None, Some(_)) => Some(Slip::Share(share)), _ => None }
    }
}

/// The trades that say something of their own about where a list comes from. A position closed in three parts is three rows of a
/// file with one entry: its price matches three times or not at all, and is one fact.
pub fn entries(trades: &[Trade]) -> Vec<Trade> {
    let mut seen = std::collections::HashSet::new();
    trades.iter().filter(|t| seen.insert((t.t_in, t.inp.to_bits(), t.side))).cloned().collect()
}

/// Find where a list comes from. `zone` is the clock when the file or the person says it; `slip` what the person said the test
/// added. `candles` reach 14 hours and a day past the entries when the clock is not known.
pub fn find(trades: &[Trade], candles: &[Candles], zone: Option<i64>, slip: Option<Slip>) -> Found {
    let trades = &entries(trades)[..];
    if trades.len() < LEAST { return Found::Few; }
    let one = zone.map(|z| [z]);
    let zones: &[i64] = one.as_ref().map_or(&CLOCKS, |z| z);
    let readings = |slip: Option<Slip>| -> Vec<Laid> {
        let mut out: Vec<Laid> = Vec::new();
        for c in candles {
            let unit = unit(&c.bars);
            for z in zones {
                // the longest bar every time stands on. A list that closes on a shorter one is tried on that too
                let Some(step) = bar(trades.iter().flat_map(|t| [t.t_in - z * MINUTE, t.t_out - z * MINUTE])).filter(|s| s % c.base == 0) else { continue };
                let read = |step: i64, at_close: bool| Reading { venue: c.venue.to_string(), unit, zone: *z, step, at_close };
                out.push(Laid::of(c, read(step, false), trades, slip));
                for s in STEPS.iter().map(|m| m * MINUTE).filter(|s| step % s == 0 && s % c.base == 0) { out.push(Laid::of(c, read(s, true), trades, slip)); }
            }
        }
        out
    };
    let laid = readings(slip);
    // the first of those that fit best: UTC before another clock, an open before a close
    let Some(k) = (0..laid.len()).rev().max_by_key(|i| laid[*i].n) else { return Found::No };
    let best = &laid[k];
    let clear = |mixed: bool| best.n >= LEAST && laid.iter().enumerate().all(|(i, o)| i == k || best.beats(o, mixed));
    if clear(false) && best.n * 100 >= trades.len() * SAME { return Found::Yes(best.r.clone()); }
    if slip.is_none() {
        // the same distance everywhere: the reading that has one is the one that is found once it is taken off
        let mut off: Vec<(Reading, Slip)> = Vec::new();
        for l in &laid {
            let Some(s) = l.off(trades) else { continue };
            if let Found::Yes(r) = find(trades, candles, zone, Some(s)) { if !off.iter().any(|o| o.0 == r) { off.push((r, s)); } }
        }
        if off.len() == 1 { let (r, s) = off.remove(0); return Found::Off(r, s); }
    }
    if (trades.len() * MOSTLY..trades.len() * SAME).contains(&(best.n * 100)) && clear(true) { Found::Mixed(best.r.clone()) } else { Found::No }
}

#[cfg(test)]
mod tests {
    use super::super::Raw;
    use super::*;

    const HOUR: i64 = 60 * MINUTE;
    const T0: i64 = 1_796_083_200_000; // 2026-12-01 00:00 UTC

    /// Made-up hours of one coin on the two venues we read and on one we do not: one walk of prices, each venue a little beside it,
    /// written in steps of `unit`.
    fn three(unit: f64, beside: f64) -> Vec<Candles> {
        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        let mut die = move || { x ^= x << 13; x ^= x >> 7; x ^= x << 17; (x >> 11) as f64 / (1u64 << 53) as f64 - 0.5 };
        let mut p = 100.0;
        let mut out: Vec<Candles> = ["okx", "binance", "bybit"].into_iter().map(|venue| Candles { venue, base: HOUR, bars: Vec::new() }).collect();
        for i in 0..900 {
            let (o, c) = (p, p + die() * 1.6);
            let (h, l) = (f64::max(o, c) + (die() + 0.5) * 0.9, f64::min(o, c) - (die() + 0.5) * 0.9);
            for v in &mut out { let mut at = |p: f64| ((p + die() * beside) / unit).round() * unit; let (o, c) = (at(o), at(c)); v.bars.push(Bar { t: T0 + i * HOUR, o, h: at(h).max(o).max(c), l: at(l).min(o).min(c), c, v: 1.0 }); }
            p = c + die() * 0.1;
        }
        out
    }

    fn venues(unit: f64, beside: f64) -> Vec<Candles> { let mut v = three(unit, beside); v.pop(); v }

    /// Longs and shorts of three hours each, `gap` hours apart, written on a clock `zone` minutes ahead.
    fn list(c: &Candles, n: usize, gap: usize, zone: i64, price: impl Fn(usize, &Bar, i8) -> f64) -> Vec<Trade> {
        (0..n).map(|k| {
            let (i, side) = (40 + k * gap, if k % 3 == 0 { -1 } else { 1 });
            let at = |i: usize| c.bars[i].t + zone * MINUTE;
            Raw { side, t_in: at(i), t_out: at(i + 3), inp: price(k, &c.bars[i], side), out: c.bars[i + 3].o, q: 1.0, ..Raw::default() }.trade(false).unwrap()
        }).collect()
    }

    fn yes(f: Found) -> (String, i64, bool) { match f { Found::Yes(r) => (r.venue, r.zone, r.at_close), x => panic!("{x:?}") } }

    #[test]
    fn the_venue_the_clock_and_the_end_of_the_bar_are_found_together() {
        // a fine price step, and a coarse one where the two venues' opens are often the same
        for (unit, beside) in [(0.01, 0.08), (0.1, 0.12)] {
            let v = venues(unit, beside);
            let equal = v[0].bars.iter().zip(&v[1].bars).filter(|(a, b)| (a.o - b.o).abs() < unit / 2.0).count();
            assert!(if unit < 0.05 { equal < 180 } else { equal > 270 && equal < 600 }, "{unit}: {equal} of 900 opens are equal");
            for (k, c) in v.iter().enumerate() {
                for zone in [0, 480, -300] {
                    assert_eq!(yes(find(&list(c, 40, 13, zone, |_, b, _| b.o), &v, None, None)), (v[k].venue.to_string(), zone, false), "{unit} {zone}");
                    assert_eq!(yes(find(&list(c, 40, 13, zone, |_, b, _| b.c), &v, Some(zone), None)), (v[k].venue.to_string(), zone, true), "{unit} {zone}");
                }
            }
        }
    }

    #[test]
    fn a_position_closed_in_parts_is_one_entry() {
        let v = venues(0.01, 0.08);
        let parts = |n: usize| -> Vec<Trade> { list(&v[0], n, 13, 0, |_, b, _| b.o).into_iter().flat_map(|t| (0..3).map(move |k| Trade { t_out: t.t_out + k * HOUR, ..t.clone() })).collect() };
        // 21 rows of seven entries tell nothing, 24 of eight do
        assert_eq!(find(&parts(7), &v, Some(0), None), Found::Few);
        assert_eq!(yes(find(&parts(8), &v, Some(0), None)), ("okx".to_string(), 0, false));
        // one entry inside its bar among twelve is more than one in twenty, in however many parts the others closed
        let mut t = parts(12);
        for t in &mut t[..3] { t.inp += 0.07; }
        assert!(matches!(find(&t, &v, Some(0), None), Found::Mixed(_)));
    }

    #[test]
    fn a_list_of_a_venue_we_can_not_read_is_not_given_a_name() {
        for (unit, beside) in [(0.01, 0.08), (0.1, 0.12)] {
            let mut v = three(unit, beside);
            let third = v.pop().unwrap();
            assert_eq!(find(&list(&third, 40, 13, 0, |_, b, _| b.o), &v, Some(0), None), Found::No, "{unit}");
        }
        let v = venues(0.01, 0.08);
        assert_eq!(find(&list(&v[0], 7, 13, 0, |_, b, _| b.o), &v, Some(0), None), Found::Few);
    }

    #[test]
    fn stops_among_the_entries_are_said_and_one_in_twenty_is_left_to_the_judge() {
        let v = venues(0.01, 0.08);
        let mixed = |every: usize| list(&v[0], 40, 13, 0, |k, b, side| if k % every == 1 { b.o + side as f64 * 0.07 } else { b.o });
        assert_eq!(yes(find(&mixed(39), &v, Some(0), None)), ("okx".to_string(), 0, false));
        assert!(matches!(find(&mixed(4), &v, Some(0), None), Found::Mixed(r) if r.venue == "okx"));
        // a bot that enters by stops only has no order at an open, and so no venue
        assert_eq!(find(&list(&v[0], 40, 13, 0, |k, b, side| b.o + side as f64 * (0.05 + k as f64 * 0.01)), &v, Some(0), None), Found::No);
    }

    #[test]
    fn one_distance_everywhere_is_asked_about_and_never_taken_off() {
        let v = venues(0.01, 0.08);
        let steps = list(&v[1], 40, 13, 0, |_, b, side| b.o + side as f64 * 0.02);
        assert!(matches!(find(&steps, &v, Some(0), None), Found::Off(r, Slip::Steps(2)) if r.venue == "binance" && !r.at_close));
        assert_eq!(yes(find(&steps, &v, Some(0), Some(Slip::Steps(2)))), ("binance".to_string(), 0, false));
        // a price better than the open is no slippage
        assert_eq!(find(&list(&v[1], 40, 13, 0, |_, b, side| b.o - side as f64 * 0.02), &v, Some(0), None), Found::No);
        // a share of the price, as vectorbt and backtesting.py add it
        let share = list(&v[0], 40, 13, 0, |_, b, side| b.o * (1.0 + side as f64 * 0.001));
        let Found::Off(r, Slip::Share(s)) = find(&share, &v, Some(0), None) else { panic!("no share was found") };
        assert!(r.venue == "okx" && (s - 0.001).abs() < 1e-9, "{r:?} {s}");
        assert_eq!(yes(find(&share, &v, Some(0), Some(Slip::Share(s)))), ("okx".to_string(), 0, false));
    }
}
