//! Downloading: fetch what the store lacks, page by page.

use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;

use crate::net::now_ms;
use crate::store::{Gap, Store};
use crate::{ceil_to, floor_to, step_ms, venue_name, Bar, Error, Venue, DAY, HOUR};

/// Two missing runs with fewer stored bars than this between them are fetched as one: asking for the bars in
/// between again costs less than a request of its own for each run.
const JOIN_BARS: i64 = 300;
/// Two funding events further apart than this have a hole between them (no venue settles less often than every
/// 8 hours), and the hole is asked for again.
const FUNDING_HOLE_MS: i64 = 2 * DAY;

/// How far a download is. `phase` is `"candles"` (done and total count bars) or `"funding"` (they count calls).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    pub phase: &'static str,
}

/// What a download did and what the store holds after it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Summary {
    pub venue: String,
    pub symbol: String,
    pub tf: String,
    /// Open times of the first and the last bar that were wanted, after `from` was moved up to what the venue
    /// serves and `to` down to now.
    pub from: i64,
    pub to: i64,
    /// Bars that were not on disk before.
    pub bars_new: usize,
    /// Funding events that were not on disk before.
    pub funding_new: usize,
    /// On disk now: how many bars, the open time of the first and of the last (0 when there are none).
    pub bars: usize,
    pub first: i64,
    pub last: i64,
    /// Runs of bars still missing between the first and the last (the venue has no candle there, or the download
    /// was stopped).
    pub gaps: Vec<Gap>,
    /// True when `cancel` stopped it. What had arrived is on disk; calling again goes on from there.
    pub cancelled: bool,
}

/// Fetches what is missing of `[from, to]` (bar open times, ms) and merges it into the store page by page, then the
/// funding of the same stretch. Calling it again fills gaps and goes on where a cancel, a crash or an error
/// stopped: only bars that are not on disk are asked for.
///
/// Two stored bars are asked for again, because they may have been saved while they were still forming: the bar
/// right before each missing run, and the last bar on disk when it was written before it closed.
#[allow(clippy::too_many_arguments)]
pub fn download(store: &Store, v: &dyn Venue, symbol: &str, tf: &str, from: i64, to: i64, progress: &mut dyn FnMut(Progress), cancel: &AtomicBool) -> Result<Summary, Error> {
    let step = step_for(v, tf)?;
    let now = now_ms();
    let from = match v.reach(tf) {
        Some(reach) => from.max(now - reach),
        None => from,
    };
    let (a, b) = (ceil_to(from, step), floor_to(to.min(now), step));
    let held = store.bars(v.id(), symbol, tf)?;
    let times: Vec<i64> = held.iter().map(|x| x.t).collect();
    let runs = missing(&times, a, b, step);
    work(store, v, symbol, tf, step, (a, b), runs, &times, progress, cancel)
}

/// Fills the runs of missing bars between the first and the last bar on disk, and the funding of the same
/// stretch. A run the venue has no candle for stays a gap.
pub fn fill_gaps(store: &Store, v: &dyn Venue, symbol: &str, tf: &str, progress: &mut dyn FnMut(Progress), cancel: &AtomicBool) -> Result<Summary, Error> {
    let step = step_for(v, tf)?;
    let held = store.bars(v.id(), symbol, tf)?;
    let times: Vec<i64> = held.iter().map(|x| x.t).collect();
    let (Some(a), Some(b)) = (times.first().copied(), times.last().copied()) else {
        return Err(Error::Unknown(format!("No {tf} bars of {symbol} on {} are on disk yet.", venue_name(v.id()))));
    };
    let runs = missing(&times, a, b, step);
    work(store, v, symbol, tf, step, (a, b), runs, &times, progress, cancel)
}

/// The last bar on disk when the file was written before that bar closed: it was saved unfinished. Asked for again by whatever writes the
/// file, also when that brings other days: from then on the file's time says that the bar is whole ([`Store::whole_to`]).
fn unfinished(store: &Store, v: &dyn Venue, symbol: &str, tf: &str, step: i64, times: &[i64]) -> Option<i64> {
    let written = store.whole_to(v.id(), symbol, tf).unwrap_or(0);
    times.last().copied().filter(|t| t + step > written)
}

fn step_for(v: &dyn Venue, tf: &str) -> Result<i64, Error> {
    step_ms(tf).filter(|_| v.timeframes().contains(&tf)).ok_or_else(|| Error::Unknown(format!("{} does not serve {tf} candles.", v.name())))
}

/// Runs `(first, last)` of bar open times in `[a, b]` that are not in `times` (sorted).
fn missing(times: &[i64], a: i64, b: i64, step: i64) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    let mut want = a;
    for t in times.iter().copied().filter(|t| *t >= a && *t <= b) {
        if t > want {
            out.push((want, floor_to(t - 1, step).max(want)));
        }
        want = want.max(floor_to(t, step) + step);
    }
    if want <= b {
        out.push((want, b));
    }
    out
}

/// Stretches of `[a, b]` where funding is not on disk: before the first event, after the last, and between two
/// events more than two days apart. An edge shorter than an hour is not a hole (no venue settles more often).
pub(crate) fn funding_holes(events: &[(i64, f64)], a: i64, b: i64) -> Vec<(i64, i64)> {
    let inside: Vec<i64> = events.iter().map(|e| e.0).filter(|t| *t >= a && *t <= b).collect();
    let (Some(first), Some(last)) = (inside.first().copied(), inside.last().copied()) else {
        return if a <= b { vec![(a, b)] } else { Vec::new() };
    };
    let mut out = Vec::new();
    if first - a >= HOUR {
        out.push((a, first - 1));
    }
    for w in inside.windows(2) {
        if w[1] - w[0] > FUNDING_HOLE_MS {
            out.push((w[0] + 1, w[1] - 1));
        }
    }
    if b - last >= HOUR {
        out.push((last + 1, b));
    }
    out
}

/// Sorted, and runs that touch, overlap or lie within `join` of each other made one.
fn joined(mut runs: Vec<(i64, i64)>, join: i64) -> Vec<(i64, i64)> {
    runs.sort();
    let mut out: Vec<(i64, i64)> = Vec::new();
    for (lo, hi) in runs {
        match out.last_mut() {
            Some(prev) if lo - prev.1 <= join => prev.1 = prev.1.max(hi),
            _ => out.push((lo, hi)),
        }
    }
    out
}

/// Whether the market's funding on disk was read in another way than the client reads it now, and the stretch to ask for again.
fn read_before(store: &Store, v: &dyn Venue, symbol: &str, on_disk: &[(i64, f64)]) -> Result<(bool, Option<(i64, i64)>), Error> {
    let (way, since) = v.funding_way();
    let anew = store.funding_way(v.id(), symbol)? < way;
    Ok((anew, on_disk.first().zip(on_disk.last()).map(|(a, b)| (a.0, b.0)).filter(|r| anew && r.0 >= since)))
}

/// Whether [`mend_funding`] has something to do for this market.
pub fn funding_is_old(store: &Store, v: &dyn Venue, symbol: &str) -> Result<bool, Error> {
    Ok(!store.funding(v.id(), symbol)?.is_empty() && store.funding_way(v.id(), symbol)? < v.funding_way().0)
}

/// Whether an answer leaves out what is on disk: a venue that has nothing any more for a stretch it once charged in.
fn silent(events: &[(i64, f64)], on_disk: &[(i64, f64)], (lo, hi): (i64, i64)) -> bool {
    events.is_empty() && on_disk.iter().any(|e| e.0 >= lo && e.0 <= hi)
}

/// Stretches cut into what one call to the venue covers.
fn pieces(want: &[(i64, i64)], span: i64) -> Vec<(i64, i64)> {
    want.iter().flat_map(|(lo, hi)| (0..).map(move |k| (lo + k * span, (lo + (k + 1) * span - 1).min(*hi))).take_while(|(x, _)| x <= hi)).collect()
}

/// Asks once more for the funding of a market that an older version read in another way ([`Venue::funding_way`]), and for nothing else.
/// True when what is on disk is read in today's way (also when it was before: that costs no call). False when it was stopped, or when the
/// venue has nothing any more for a stretch that has payments on disk: not noted as done, so a later call starts again.
pub fn mend_funding(store: &Store, v: &dyn Venue, symbol: &str, cancel: &AtomicBool) -> Result<bool, Error> {
    let on_disk = store.funding(v.id(), symbol)?;
    let (anew, run) = read_before(store, v, symbol, &on_disk)?;
    if !anew { return Ok(true); }
    let mut whole = true;
    for (lo, hi) in pieces(&Vec::from_iter(run), v.funding_span().max(HOUR)) {
        if cancel.load(Ordering::Relaxed) { return Ok(false); }
        let events = v.funding(symbol, lo, hi)?;
        whole &= !silent(&events, &on_disk, (lo, hi));
        // the market may have been deleted while the venue answered: nothing of it is written again
        if store.funding(v.id(), symbol)?.is_empty() { return Ok(false); }
        store.merge_funding(v.id(), symbol, &events)?;
    }
    if whole { store.note_funding_way(v.id(), symbol, v.funding_way().0)?; }
    Ok(whole)
}

#[allow(clippy::too_many_arguments)]
fn work(store: &Store, v: &dyn Venue, symbol: &str, tf: &str, step: i64, span: (i64, i64), runs: Vec<(i64, i64)>, held: &[i64], progress: &mut dyn FnMut(Progress), cancel: &AtomicBool) -> Result<Summary, Error> {
    let (a, b) = span;
    let stopped = || cancel.load(Ordering::Relaxed);
    let mut bars_new = 0;
    let mut funding_new = 0;
    let mut cancelled = false;
    // A failure of the candles after which funding is still worth asking for.
    let mut broke: Option<Error> = None;

    // ---- candles ----
    // Candles come first and their funding after them. When the funding does not come (stopped, no network, "slow down") the next
    // download may ask for the last bars only, and those in between would count no funding for good: so it is noted that it is
    // missing until it is there, and then the funding is looked for from the first candle on.
    let asked = store.funding_from(v.id(), symbol)?;
    let first = held.first().map_or(a, |t| a.min(*t));
    let from = if asked.is_some_and(|t| t <= first) { a } else { first };
    let half = unfinished(store, v, symbol, tf, step, held);
    if (half.is_some() || !runs.is_empty()) && asked.is_some() { store.note_funding_from(v.id(), symbol, None)?; }
    // Each run starts one bar early when that bar is on disk: it was the newest bar of some earlier download and
    // may have been saved before it closed.
    let runs: Vec<(i64, i64)> = runs.into_iter().map(|(lo, hi)| if held.binary_search(&(lo - step)).is_ok() { (lo - step, hi) } else { (lo, hi) }).collect();
    let mut runs = joined(runs, JOIN_BARS * step);
    // the bar saved unfinished is asked for before all others: one page of older days on disk, and the file's time says that it is whole.
    // With the one before it, which may have been saved at its very end, without its last trades
    if let Some(t) = half.filter(|t| runs.first().is_none_or(|r| r.0 != *t)) { runs.insert(0, (if held.binary_search(&(t - step)).is_ok() { t - step } else { t }, t)); }
    let total: usize = runs.iter().map(|(lo, hi)| ((hi - lo) / step + 1) as usize).sum();
    let mut done = 0;
    if total > 0 {
        progress(Progress { done: 0, total, phase: "candles" });
    }
    let mut fetched: Vec<(i64, i64)> = Vec::new();
    for (lo, hi) in &runs {
        if stopped() {
            cancelled = true;
            break;
        }
        let mut failed: Option<Error> = None;
        let mut reached = *lo - 1;
        let mut on_page = |page: &[Bar]| -> bool {
            match store.merge(v.id(), symbol, tf, page) {
                Ok(n) => bars_new += n,
                Err(e) => {
                    failed = Some(e);
                    return false;
                }
            }
            reached = page.last().map(|x| x.t).unwrap_or(reached).max(reached);
            done = (done + page.len()).min(total);
            progress(Progress { done, total, phase: "candles" });
            if stopped() {
                cancelled = true;
                return false;
            }
            true
        };
        let asked = v.candles(symbol, tf, *lo, *hi, &mut on_page);
        if reached >= *lo {
            fetched.push((*lo, if cancelled || failed.is_some() || asked.is_err() { reached } else { *hi }));
        }
        if let Some(e) = failed {
            return Err(e);
        }
        if let Err(e) = asked {
            // A dead network, a ban or a "slow down" would only fail again. Any other failure (one odd answer, a
            // second source of candles that is down) leaves the venue able to answer: the bars that did arrive
            // get their funding below, and the failure is told after it. Bars are never left without the funding
            // the venue could have given.
            if matches!(e, Error::Offline(_) | Error::Banned { .. } | Error::Limited { .. }) {
                return Err(e);
            }
            broke = Some(e);
            break;
        }
        if cancelled {
            break;
        }
    }
    if total > 0 && !cancelled && broke.is_none() {
        progress(Progress { done: total, total, phase: "candles" });
    }

    // ---- funding ----
    // For the bars just fetched, and for every stretch of the span where the store has none. A payment belongs
    // to the bar that holds its time, so the bars from `a` to `b` need the events up to the end of the last bar.
    if !cancelled {
        let end = (b + step - 1).min(now_ms());
        let on_disk = store.funding(v.id(), symbol)?;
        let mut want = funding_holes(&on_disk, from, end);
        want.extend(fetched.iter().map(|(lo, hi)| (*lo, (hi + step - 1).min(end))).filter(|(lo, hi)| lo <= hi));
        // The newest payment on disk is asked for again with what comes after it: it may have been read when the venue had listed only
        // the first of two that fall into its minute.
        if let Some(last) = on_disk.last() {
            for w in want.iter_mut().filter(|w| w.0 > last.0 && w.0 - last.0 <= FUNDING_HOLE_MS) { w.0 = last.0; }
        }
        // What an older version read in another way is asked once more.
        let (anew, run) = read_before(store, v, symbol, &on_disk)?;
        want.extend(run);
        let want = joined(want, 0);
        let pieces = pieces(&want, v.funding_span().max(HOUR));
        if !pieces.is_empty() {
            progress(Progress { done: 0, total: pieces.len(), phase: "funding" });
        }
        let mut whole = true;
        for (k, (lo, hi)) in pieces.iter().enumerate() {
            if stopped() {
                cancelled = true;
                break;
            }
            let events = match v.funding(symbol, *lo, *hi) {
                Ok(events) => events,
                // the first failure is the one to tell
                Err(e) => return Err(broke.unwrap_or(e)),
            };
            whole &= !silent(&events, &on_disk, (*lo, *hi));
            funding_new += store.merge_funding(v.id(), symbol, &events)?;
            progress(Progress { done: k + 1, total: pieces.len(), phase: "funding" });
        }
        if anew && !cancelled && whole { store.note_funding_way(v.id(), symbol, v.funding_way().0)?; }
        // what the venue has no payment for was asked once and is not asked again with every download
        let since = asked.map_or(first, |t| t.min(first));
        if !cancelled && broke.is_none() && (asked != Some(since) || !runs.is_empty()) { store.note_funding_from(v.id(), symbol, Some(since))?; }
    }
    if let Some(e) = broke {
        return Err(e);
    }

    let now_held = store.bars(v.id(), symbol, tf)?;
    let times: Vec<i64> = now_held.iter().map(|x| x.t).collect();
    Ok(Summary {
        venue: v.id().to_string(),
        symbol: symbol.to_string(),
        tf: tf.to_string(),
        from: a,
        to: b,
        bars_new,
        funding_new,
        bars: times.len(),
        first: times.first().copied().unwrap_or(0),
        last: times.last().copied().unwrap_or(0),
        gaps: crate::store::gaps_in(&times, step),
        cancelled,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_missing() {
        let h = 10;
        assert_eq!(missing(&[], 0, 50, h), [(0, 50)]);
        assert_eq!(missing(&[0, 10, 20, 30, 40, 50], 0, 50, h), []);
        assert_eq!(missing(&[0, 10, 40, 50], 0, 50, h), [(20, 30)]);
        assert_eq!(missing(&[20, 30], 0, 50, h), [(0, 10), (40, 50)]);
        // Bars outside the stretch do not count.
        assert_eq!(missing(&[-10, 0, 60], 0, 50, h), [(10, 50)]);
        assert_eq!(missing(&[0], 10, 0, h), []);
    }

    #[test]
    fn funding_not_on_disk() {
        let h = HOUR;
        let ev = |ts: &[i64]| ts.iter().map(|t| (*t, 0.001)).collect::<Vec<_>>();
        assert_eq!(funding_holes(&[], 0, 10 * h), [(0, 10 * h)]);
        assert_eq!(funding_holes(&ev(&[0, h, 2 * h]), 0, 2 * h + h - 1), [], "an edge shorter than an hour is not a hole");
        assert_eq!(funding_holes(&ev(&[3 * h, 4 * h]), 0, 9 * h), [(0, 3 * h - 1), (4 * h + 1, 9 * h)]);
        // 8 hours between settlements is not a hole, 3 days is.
        assert_eq!(funding_holes(&ev(&[0, 8 * h, 16 * h]), 0, 16 * h), []);
        assert_eq!(funding_holes(&ev(&[0, 72 * h]), 0, 72 * h), [(1, 72 * h - 1)]);
        assert_eq!(funding_holes(&ev(&[0]), 5, 4), []);
    }

    #[test]
    fn runs_made_one() {
        assert_eq!(joined(vec![(50, 60), (0, 10), (11, 20), (25, 30)], 0), [(0, 10), (11, 20), (25, 30), (50, 60)]);
        assert_eq!(joined(vec![(50, 60), (0, 10), (10, 20), (25, 30)], 5), [(0, 30), (50, 60)]);
        assert_eq!(joined(vec![(0, 100), (10, 20)], 0), [(0, 100)]);
    }
}
