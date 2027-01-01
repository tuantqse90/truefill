//! `market.*`: venues, the markets they list, what is on this Mac, bars for the chart, downloads, gaps.
//!
//! Downloads are jobs, and what other venues say of the same coin comes after them (`figures.rs`). One job covers one venue and runs its items (a market on a timeframe) one after another;
//! two jobs on one venue wait their turn in the order they were asked for ([`Lines`]), so a venue never sees two
//! downloads at once. Its progress is `{done, total, phase}` of the item at work (the shape `market.download` had
//! from the start) plus `at`, `share`, `left_s`, `ahead` and `items` (one entry per market and timeframe).

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use truefill_core::dataset;
use truefill_data::{self as data, Bar};

use crate::ctx::{bad, failed, flag, int_or, missing, now_ms, num_or, str_of, Fail, Host, Key, Res};
use crate::jobs::Run;

const SAMPLE: &[u8] = include_bytes!("../../assets/sample_sol_lighter_1h.tfd");
const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;
/// Gaps sent with one row of the Data screen (to draw them), and with the gap screen (to list them).
const GAPS_DRAWN: usize = 120;
const GAPS_LISTED: usize = 300;
/// Markets times timeframes one download may ask for.
const MOST_ITEMS: usize = 240;
/// The stretches a venue was asked for and had no candle in, per market: `{"lighter/SOL/1h": [[from, to], …]}`.
const NO_CANDLES: &str = "data/.no_candles.json";

/// What the last call to each venue said, for the dots in the footer.
#[derive(Default)]
pub struct Health(pub Mutex<Vec<(String, &'static str, i64, String)>>);

/// What went wrong the last time each market was asked for, until it works again (not kept across restarts).
#[derive(Default)]
struct Trouble(Mutex<HashMap<String, (Fail, i64)>>);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

pub fn call(h: &Arc<Host>, verb: &str, a: &Value) -> Res {
    match verb {
        "venues" => Ok(venues(h)),
        "list" => list(h, a),
        "held" => Ok(json!(h.store.held())),
        "import" => super::import::import(h, a),
        "info" => { let k = h.key(a)?; Ok(json!(h.store.info(&k.venue, &k.symbol, &k.tf))) }
        "bars" => bars(h, a),
        "overview" => Ok(overview(h)),
        "jobs" => Ok(json!({ "jobs": live_jobs(h) })),
        "plan" => plan(h, a),
        "download" => download(h, a),
        "update" => update(h, a),
        "fix" => fix(h, a),
        "gaps" => gaps(h, a),
        "stop" => stop(h, a),
        "remove" => remove(h, a),
        #[cfg(debug_assertions)]
        "debug_cut" => debug_cut(h, a),
        #[cfg(debug_assertions)]
        "debug_offline" => debug_offline(h, a),
        _ => super::unknown("market", verb),
    }
}

/// Funding an older version read in another way (a stock's dividend on Binance, left out before 0.1.8) is asked for once more soon after the
/// app starts: a test on it would be wrong and not say so. The app and the development bridge start this once; it ends when nothing is left.
pub fn watch(h: &Arc<Host>) {
    let weak = Arc::downgrade(h);
    let _ = std::thread::Builder::new().name("truefill-funding".into()).spawn(move || {
        // looked at before anything else can put one of them right (a chart that opens on its market): the bell tells of it all the same
        let Some(mut left) = weak.upgrade().map(|h| short_funding(&h, &data::venue)) else { return };
        let mut wait = Duration::from_secs(4);
        while !left.is_empty() {
            std::thread::sleep(wait);
            let Some(h) = weak.upgrade() else { break };
            right_funding(&h, &data::venue, &mut left);
            wait = Duration::from_secs(600);
        }
    });
}

/// A market whose funding an older version read in another way, with its payments as they were then.
pub type Short = (String, String, Vec<(i64, f64)>);
type Venues<'a> = &'a dyn Fn(&str) -> Option<Box<dyn data::Venue>>;

/// The list of [`short_funding`] while it is being worked off: the app may be closed when half of a market's payments are right.
const SHORT: &str = "data/.funding-before";

fn keep_short(h: &Host, left: &[Short]) {
    if left.is_empty() { let _ = std::fs::remove_file(h.path(SHORT)); } else { let _ = h.write(SHORT, &left); }
}

pub fn short_funding(h: &Host, venue: Venues) -> Vec<Short> {
    let markets: std::collections::BTreeSet<(String, String)> = h.store.held().into_iter().map(|x| (x.venue, x.symbol)).collect();
    // begun and not told yet at the last start: as those payments were then
    let mut left: Vec<Short> = h.read(SHORT).unwrap_or_default();
    left.retain(|x| markets.contains(&(x.0.clone(), x.1.clone())));
    for (id, symbol) in markets {
        let Some(v) = venue(&id) else { continue };
        if left.iter().any(|x| x.0 == id && x.1 == symbol) || !data::funding_is_old(&h.store, v.as_ref(), &symbol).unwrap_or(false) { continue; }
        let mut had = h.store.funding(&id, &symbol).unwrap_or_default();
        had.retain(|e| e.0 >= v.funding_way().1);
        left.push((id, symbol, had));
    }
    keep_short(h, &left);
    left
}

/// One round of [`watch`]. What stays in `left` is asked again later: its venue was away or had trouble. A market the venue refuses or does not
/// have any more is left out until the next start.
pub fn right_funding(h: &Arc<Host>, venue: Venues, left: &mut Vec<Short>) {
    let (mut away, mut changed) = (std::collections::BTreeSet::new(), Vec::new());
    left.retain(|(id, symbol, had)| {
        let Some(v) = venue(id) else { return false };
        if away.contains(id) || super::paper::run::switched_off(id) { return true; }
        let stays = match data::mend_funding(&h.store, v.as_ref(), symbol, &AtomicBool::new(false)) {
            Ok(_) => false,
            Err(data::Error::Http { status, .. }) if status < 500 => false,
            Err(data::Error::Unknown(_)) => false,
            Err(data::Error::Shape(_) | data::Error::Io(_)) => true,
            Err(_) => { away.insert(id.clone()); true }
        };
        // told once nothing more is asked for this market, also when only a part of it could be put right. A payment that was there has
        // another figure: one that was missing altogether is not what this is about
        let now = h.store.funding(id, symbol).unwrap_or_default();
        if !stays && had.iter().any(|e| now.binary_search_by_key(&e.0, |x| x.0).is_ok_and(|k| now[k].1 != e.1)) { changed.push(symbol.clone()); }
        stays
    });
    keep_short(h, left);
    if !changed.is_empty() {
        let text = "A stock pays its dividend with the funding, and dividends were missing. Run a test again: a saved one keeps its old figure.";
        h.emit("notify", json!({ "kind": "file", "tone": "yel", "icon": "check", "title": format!("Funding put right: {}", changed.join(", ")), "text": text, "link": "data" }));
    }
}

/// The sample's version, kept in `data/.seeded`. 2 (11 Dec 2026): every bar's funding is the payment charged at its
/// close, the 19 hours the first packing left at zero are the venue's, and the last bar is the finished candle.
const SAMPLE_VERSION: &str = "2";

/// The sample market: SOL on Lighter, one hour bars, 400 days. Real data, packed with the app.
pub fn seed(h: &Arc<Host>) {
    // a folder written before the funding rule changed: its Lighter payments move to the bar that paid them
    let _ = h.store.refile_hour_stamps();
    for d in h.store.mend() {
        let name = format!("{} {}, {}", d.symbol, d.tf, venue_name(&d.venue));
        // candles from a file have no venue to come from again; a market with nothing left has no row on Data to press
        let file = d.venue == super::import::VENUE;
        let text = match (d.kept, file) {
            (0, true) => "Import its file again on Data.".to_string(),
            (0, false) => "Download it again with Add data.".to_string(),
            (kept, true) => format!("The first {kept} candles are still here. Import its file again to get the other {}.", d.lost),
            (kept, false) => format!("The first {kept} candles are still here. Bring it up to date on Data to get the other {} again.", d.lost),
        };
        h.emit("notify", json!({ "kind": "file", "tone": "dn", "icon": "warn", "title": format!("A candle file could not be read: {name}"), "text": text, "link": "data" }));
    }
    let mark = h.path("data/.seeded");
    let had = std::fs::read_to_string(&mark).ok();
    let held = h.store.held();
    let fresh = had.is_none() && held.is_empty();
    // an older sample is written over while its market is still there: one the person deleted stays deleted
    let older = had.as_deref().is_some_and(|v| v.trim() != SAMPLE_VERSION);
    let there = held.iter().any(|m| m.venue == "lighter" && m.symbol == "SOL" && m.tf == "1h");
    if fresh || (older && there) {
        let Ok((d, _)) = dataset::from_bytes(SAMPLE) else { return };
        let bars: Vec<Bar> = (0..d.n).map(|i| Bar { t: d.t[i], o: d.o[i], h: d.h[i], l: d.l[i], c: d.c[i], v: d.v[i] }).collect();
        if h.store.merge("lighter", "SOL", "1h", &bars).is_err() { return; }
        let step = data::step_ms("1h").unwrap_or(3_600_000);
        for (k, s) in &d.x {
            // a funding payment is filed one minute before the close of its bar: where a download files the same one
            let at = |i: usize| if k == "f" || k == "f2" { d.t[i] + step - 60_000 } else { d.t[i] };
            let pts: Vec<(i64, f64)> = (0..d.n).filter(|i| !s[*i].is_nan()).map(|i| (at(i), s[i])).collect();
            let _ = if k == "f" { h.store.merge_funding("lighter", "SOL", &pts) } else { h.store.merge_series("lighter", "SOL", k, &pts) };
        }
    }
    if fresh || older { let _ = std::fs::write(&mark, SAMPLE_VERSION); }
}

// ---- venues ----------------------------------------------------------------------------------------------------

fn note(h: &Host, venue: &str, state: &'static str, why: String) {
    let s = h.state::<Health>();
    let changed = {
        let mut v = lock(&s.0);
        let before = v.iter().find(|x| x.0 == venue).map(|x| x.1);
        v.retain(|x| x.0 != venue);
        v.push((venue.to_string(), state, now_ms(), why));
        before != Some(state)
    };
    if changed && state == "ok" {
        // the venue answers again: what was said about its markets while it did not is no longer true
        let of_venue = format!("{venue}/");
        lock(&h.state::<Trouble>().0).retain(|id, (f, _)| !(id.starts_with(&of_venue) && matches!(f.code, "offline" | "banned" | "limited")));
    }
    // the footer's dots and the Data screen listen for this
    if changed { h.emit("venue", json!({ "venue": venue, "state": state })); }
}

/// Remember what a venue call said, and pass the result on.
pub fn heard<T>(h: &Host, venue: &str, r: Result<T, data::Error>) -> Result<T, data::Error> {
    match &r {
        Ok(_) => note(h, venue, "ok", String::new()),
        Err(data::Error::Banned { .. }) => note(h, venue, "banned", r.as_ref().err().map(|e| e.to_string()).unwrap_or_default()),
        Err(data::Error::Offline(_)) => note(h, venue, "offline", r.as_ref().err().map(|e| e.to_string()).unwrap_or_default()),
        // 451: every call of this computer ends like this. Any other status is about the one thing asked for
        Err(data::Error::Http { status: 451, .. }) => note(h, venue, "region", r.as_ref().err().map(|e| e.to_string()).unwrap_or_default()),
        Err(_) => {}
    }
    r
}

/// A failure of the data crate as an answer: the code the screens branch on, the sentence for the person, and for
/// a ban or a "slow down" the time it ends.
fn fail_of(e: data::Error) -> Fail {
    let detail = match &e {
        data::Error::Banned { venue, until_ms } => json!({ "venue": venue, "until_ms": until_ms }),
        data::Error::Limited { venue, wait_ms } => json!({ "venue": venue, "until_ms": now_ms() + wait_ms }),
        _ => Value::Null,
    };
    Fail::from(e).with(detail)
}

fn banned(venue: &str, until_ms: i64) -> Fail { fail_of(data::Error::Banned { venue: venue.to_string(), until_ms }) }

/// Every venue: its timeframes, how far back it serves each (`reach`, ms, `null` = a market's whole life), what the
/// last call to it said, when its ban ends if it blocked this computer, and where its past order books come from
/// (`past`: `files`, `chain`, or `null` when it gives none: True fill then waits for a book recorded here).
fn venues(h: &Host) -> Value {
    let s = h.state::<Health>();
    let seen = lock(&s.0);
    Value::Array(data::venues().iter().map(|v| {
        let x = seen.iter().find(|x| x.0 == v.id());
        let until = data::banned_until(v.id());
        let state = match (until, x.map(|x| x.1)) { (Some(_), _) => "banned", (None, Some("banned")) | (None, None) => "unknown", (None, Some(s)) => s };
        let why = match (until, x) { (Some(t), _) => Some(data::Error::Banned { venue: v.id().into(), until_ms: t }.to_string()), (None, Some(x)) if state != "unknown" => Some(x.3.clone()), _ => None };
        // how far back each timeframe goes: the venue's rule, and never further than the venue is old
        let age = (now_ms() - pace(v.id()).opened).max(0);
        let reach: serde_json::Map<String, Value> = v.timeframes().iter().map(|tf| (tf.to_string(), json!(v.reach(tf).map(|r| r.min(age))))).collect();
        json!({ "id": v.id(), "name": v.name(), "timeframes": v.timeframes(), "state": state, "checked": x.map(|x| x.2), "why": why.filter(|w| !w.is_empty()), "banned_until": until, "reach": reach,
            "past": super::live::past_from(v.id()) })
    }).collect())
}

/// A venue that can not be reached: every call fails the way a dead network does. Used by `market.debug_offline`
/// (development builds only) and by the tests, to see what the screens say without pulling the cable.
#[cfg(any(debug_assertions, test))]
struct Unreachable(Box<dyn data::Venue>);

#[cfg(any(debug_assertions, test))]
impl Unreachable {
    fn err<T>() -> Result<T, data::Error> { Err(data::Error::Offline("the venue's address was not found (is this computer online?)".into())) }
}

#[cfg(any(debug_assertions, test))]
impl data::Venue for Unreachable {
    fn id(&self) -> &'static str { self.0.id() }
    fn name(&self) -> &'static str { self.0.name() }
    fn timeframes(&self) -> &'static [&'static str] { self.0.timeframes() }
    fn markets(&self) -> Result<Vec<data::Market>, data::Error> { Self::err() }
    fn candles(&self, _: &str, _: &str, _: i64, _: i64, _: &mut dyn FnMut(&[Bar]) -> bool) -> Result<(), data::Error> { Self::err() }
    fn funding(&self, _: &str, _: i64, _: i64) -> Result<Vec<(i64, f64)>, data::Error> { Self::err() }
    fn reach(&self, tf: &str) -> Option<i64> { self.0.reach(tf) }
    fn funding_span(&self) -> i64 { self.0.funding_span() }
}

/// Venues `market.debug_offline` cut off.
#[cfg(any(debug_assertions, test))]
#[derive(Default)]
struct CutOff(Mutex<Vec<String>>);

fn the_venue(h: &Host, id: &str) -> Result<Box<dyn data::Venue>, Fail> {
    if id == super::import::VENUE { return Err(bad("This market came from a file: there is no venue to ask for more of it.")); }
    let v = data::venue(id).ok_or_else(|| missing(format!("there is no venue called {id}")))?;
    #[cfg(any(debug_assertions, test))]
    if lock(&h.state::<CutOff>().0).iter().any(|x| x == id) { return Ok(Box::new(Unreachable(v))); }
    let _ = h;
    Ok(v)
}

fn venue_name(id: &str) -> String {
    if id == super::import::VENUE { return super::import::NAME.to_string(); }
    data::venue(id).map(|v| v.name().to_string()).unwrap_or_else(|| id.to_string())
}

/// The markets of one venue. Answers from the last list kept on disk unless it is older than `max_age` seconds
/// (default 300) or `refresh` is set; when the venue can not be reached the old list is still the answer, with
/// `why` (the sentence) and `problem` (`{code, message, detail}`) saying what happened. A venue that banned this
/// computer is not called at all until the ban ends.
fn list(h: &Host, a: &Value) -> Res {
    let id = str_of(a, "venue")?;
    if id == super::import::VENUE { return Ok(super::import::list(h)); }
    let v = the_venue(h, id)?;
    list_from(h, a, v.as_ref())
}

/// How long a venue that did not answer is taken as away when its market list is asked for.
const AWAY_MS: i64 = 60_000;

fn list_from(h: &Host, a: &Value, v: &dyn data::Venue) -> Res {
    let id = v.id();
    let kept = h.store.markets(id);
    let stale = kept.as_ref().map(|(t, _)| now_ms() - t > (num_or(a, "max_age", 300.0) * 1000.0) as i64).unwrap_or(true);
    // a venue that did not answer a moment ago is not waited for again (a dead line takes half a minute to say so):
    // the list kept here is the answer, with the reason, or the reason alone. "Try again" (`refresh`) asks
    let away = lock(&h.state::<Health>().0).iter().find(|x| x.0 == id && x.1 == "offline" && now_ms() - x.2 < AWAY_MS).map(|x| x.3.clone());
    let (t, list, fresh, problem) = if let (Some(why), false) = (away, flag(a, "refresh")) {
        match kept { Some((t, m)) => (t, m, false, Some(Fail::new("offline", why))), None => return Err(Fail::new("offline", why)) }
    } else if flag(a, "refresh") || stale {
        let asked = match data::banned_until(id) { Some(until_ms) => Err(data::Error::Banned { venue: id.into(), until_ms }), None => v.markets() };
        match heard(h, id, asked) {
            Ok(m) => { h.store.save_markets(id, &m); (now_ms(), m, true, None) }
            Err(e) => match kept { Some((t, m)) => (t, m, false, Some(fail_of(e))), None => return Err(fail_of(e)) },
        }
    } else { let (t, m) = kept.unwrap(); (t, m, false, None) };
    let held = h.store.held();
    let rows: Vec<Value> = list.iter().map(|m| {
        let mut o = json!(m);
        o["held"] = json!(held.iter().filter(|x| x.venue == m.venue && x.symbol == m.symbol).map(|x| x.tf.clone()).collect::<Vec<_>>());
        o
    }).collect();
    Ok(json!({ "venue": id, "t": t, "fresh": fresh, "why": problem.as_ref().map(|p| p.message.clone()), "problem": problem.as_ref().map(|p| p.json()),
        "banned_until": data::banned_until(id), "markets": rows }))
}

/// Bars as columns. `last` keeps only the newest bars; `x` names extra series to send with them.
fn bars(h: &Host, a: &Value) -> Res {
    let (k, d) = h.market(a)?;
    let from = d.n.saturating_sub(int_or(a, "last", d.n));
    let cut = |s: &[f64]| s[from.min(s.len())..].to_vec();
    let mut x = serde_json::Map::new();
    for key in a["x"].as_array().map(|v| v.iter().filter_map(|k| k.as_str()).collect::<Vec<_>>()).unwrap_or_else(|| vec!["f"]) {
        if let Some(s) = d.x.get(key) { x.insert(key.to_string(), json!(cut(s))); }
    }
    Ok(json!({ "market": k, "n": d.n - from, "from": from, "total": d.n, "step": data::step_ms(&k.tf), "t": d.t[from..], "o": cut(&d.o), "h": cut(&d.h), "l": cut(&d.l), "c": cut(&d.c), "v": cut(&d.v),
        "x": x, "series": d.x.keys().collect::<Vec<_>>() }))
}

// ---- how long a download takes -----------------------------------------------------------------------------------

/// What one call to a venue carries and how often one may go out. These mirror the pace kept in `truefill-data`
/// (`lighter.rs`, `hyperliquid.rs`, `binance.rs`, `okx.rs`, `kuru.rs`), which does not publish them: a change there is a change
/// here.
struct Pace {
    /// Candles in one answer.
    page: f64,
    /// Seconds between two calls for candles, and for funding.
    gap: f64,
    funding_gap: f64,
    /// Time between two funding payments.
    funding_every: i64,
    /// Where "everything" starts: the venue's first day. A market listed later simply has no candle before its own.
    opened: i64,
    /// Hyperliquid also counts weights: 20 a call, plus 1 for every 60 candles or 20 funding events answered; this
    /// crate's client spends at most 500 at once and 10 a second after that.
    weights: bool,
    /// Hyperliquid itself serves only this many of the latest candles of a timeframe. Older ones come from the
    /// archive (`truefill-data` `archive.rs`): 5,000 a call, a call every 1.5 s, no weights. 0 = the venue serves all.
    own: i64,
}

/// Candles in one answer of the archive, and seconds between two calls to it.
const ARCHIVE_PAGE: f64 = 5000.0;
const ARCHIVE_GAP: f64 = 1.5;

fn pace(venue: &str) -> Pace {
    match venue {
        "lighter" => Pace { page: 500.0, gap: 1.1, funding_gap: 1.1, funding_every: HOUR, opened: 1_737_072_000_000, weights: false, own: 0 },      // 17 Jan 2025
        "hyperliquid" => Pace { page: 5000.0, gap: 0.5, funding_gap: 0.5, funding_every: HOUR, opened: 1_672_531_200_000, weights: true, own: 5000 }, // 1 Jan 2023
        // 300 candles a call. The gap kept is 0.15 s, but a call takes about 0.2 s to come back, and one after the
        // other that is the pace (437 calls in 86 s through the Add data screen, from Asia, Dec 2026). A stretch of
        // funding is one call when it is recent, a list and two month files when it is old. Served from 25 Feb 2022
        // 16:00 UTC (`okx.rs` `SINCE`).
        "okx" => Pace { page: 300.0, gap: 0.2, funding_gap: 0.6, funding_every: 8 * HOUR, opened: 1_645_804_800_000, weights: false, own: 0 },
        // Kuru's own candles (`kuru.rs`): 5,000 a call, one every 0.2 s; spot, so no funding and no call for it.
        // Served from the day the first markets were made, 15 Oct 2026 (a market made later has none before its own)
        "kuru" => Pace { page: 5000.0, gap: 0.2, funding_gap: 0.0, funding_every: i64::MAX, opened: 1_792_022_400_000, weights: false, own: 0 },
        _ => Pace { page: 1500.0, gap: 0.55, funding_gap: 1.2, funding_every: 8 * HOUR, opened: 1_567_900_800_000, weights: false, own: 0 },         // 8 Sep 2019
    }
}

/// One market on one timeframe to fetch: a stretch `(from, to)`, or with `None` the gaps between its first and last bar.
#[derive(Clone)]
struct Item {
    key: Key,
    span: Option<(i64, i64)>,
}

/// What fetching one item is expected to take.
#[derive(Clone, Copy, Default)]
struct Est {
    from: i64,
    to: i64,
    /// Bars in the stretch, how many of them are on disk already, how many are not.
    bars: usize,
    held: usize,
    new: usize,
    /// Calls for candles and for funding.
    req_c: f64,
    req_f: f64,
    weight: f64,
    secs: f64,
    bytes: u64,
    /// The venue serves less of this timeframe than was asked for.
    cut: bool,
}

fn estimate(h: &Host, v: &dyn data::Venue, it: &Item, now: i64) -> Result<Est, Fail> {
    let k = &it.key;
    let step = data::step_ms(&k.tf).filter(|_| v.timeframes().contains(&k.tf.as_str())).ok_or_else(|| bad(format!("{} does not serve {} candles", v.name(), k.tf)))?;
    let on_disk: Vec<i64> = h.store.bars(&k.venue, &k.symbol, &k.tf).map(|b| b.iter().map(|x| x.t).collect()).unwrap_or_default();
    let (from, to, bars, held, cut) = match it.span {
        Some((want, to)) => {
            let oldest = v.reach(&k.tf).map(|r| now - r);
            // nothing is served from before the venue opened (Kuru's markets are two months old: "1 year" is them all)
            let from = oldest.map_or(want, |o| want.max(o)).max(pace(v.id()).opened);
            let (a, b) = ((from + step - 1).div_euclid(step) * step, to.min(now).div_euclid(step) * step);
            let bars = if b >= a { ((b - a) / step + 1) as usize } else { 0 };
            (a, b, bars, on_disk.iter().filter(|t| **t >= a && **t <= b).count().min(bars), oldest.is_some_and(|o| want < o))
        }
        None => {
            let (a, b) = (on_disk.first().copied().unwrap_or(0), on_disk.last().copied().unwrap_or(0));
            let bars = if on_disk.is_empty() { 0 } else { ((b - a) / step + 1) as usize };
            (a, b, bars, on_disk.len().min(bars), false)
        }
    };
    let new = bars - held;
    let p = pace(v.id());
    // bars older than the venue's own candles come from the archive, at the archive's pace
    let old = if p.own > 0 && bars > 0 {
        let edge = now.div_euclid(step) * step - (p.own - 1) * step;
        let last = to.min(edge - step);
        if last >= from { ((last - from) / step + 1) as usize - on_disk.iter().filter(|t| **t >= from && **t <= last).count().min(((last - from) / step + 1) as usize) } else { 0 }
    } else { 0 }.min(new);
    let req_old = (old as f64 / ARCHIVE_PAGE).ceil();
    // even with nothing new one call goes out: the last bar on disk may have been saved before it closed
    // Kuru makes no 15m or 4h candle: those come from its 5m and 1h, three and four to a bar (`kuru.rs` `native`)
    let per_call = match (v.id(), k.tf.as_str()) { ("kuru", "15m") => p.page / 3.0, ("kuru", "4h") => p.page / 4.0, _ => p.page };
    let req_own = ((new - old) as f64 / per_call).ceil().max(1.0);
    let req_c = req_old + req_own;
    // funding is asked for the new bars and for every stretch of the span that has none on disk
    let paid = h.store.funding(&k.venue, &k.symbol).unwrap_or_default();
    let stretch = (new as i64 * step).max(funding_missing(&paid, from, (to + step - 1).min(now)));
    // a spot venue charges no funding and is never asked for it
    let req_f = if stretch < HOUR || p.funding_every == i64::MAX { 0.0 } else { (stretch as f64 / v.funding_span().max(HOUR) as f64).ceil() };
    let events = (stretch / p.funding_every) as f64;
    let weight = if p.weights { req_own * 20.0 + (new - old) as f64 / 60.0 + req_f * 20.0 + events / 20.0 } else { 0.0 };
    Ok(Est { from, to, bars, held, new, req_c, req_f, weight, secs: req_old * ARCHIVE_GAP + req_own * p.gap + req_f * p.funding_gap, bytes: new as u64 * 48 + events as u64 * 16, cut })
}

/// How much of `[a, b]` has no funding on disk, in milliseconds, by the data crate's own rule: before the first
/// event, after the last one, and between two events more than two days apart.
fn funding_missing(events: &[(i64, f64)], a: i64, b: i64) -> i64 {
    if b < a { return 0; }
    let inside: Vec<i64> = events.iter().map(|e| e.0).filter(|t| *t >= a && *t <= b).collect();
    let (Some(first), Some(last)) = (inside.first().copied(), inside.last().copied()) else { return b - a };
    let mut ms = 0;
    if first - a >= HOUR { ms += first - a; }
    ms += inside.windows(2).map(|w| w[1] - w[0]).filter(|d| *d > 2 * 24 * HOUR).sum::<i64>();
    if b - last >= HOUR { ms += b - last; }
    ms
}

/// Seconds for a list of items on one venue: the calls one after another, or, on Hyperliquid, the weights when
/// they take longer.
fn seconds(venue: &str, list: &[Est]) -> f64 {
    let calls: f64 = list.iter().map(|e| e.secs).sum();
    if !pace(venue).weights { return calls; }
    calls.max((list.iter().map(|e| e.weight).sum::<f64>() - 500.0) / 10.0)
}

/// The items a screen asked for: `{venue, symbols, tfs}` with how far back (`days`, `from`, or `all` for everything
/// the venue has), or one `market`.
fn asked(h: &Host, a: &Value) -> Result<(String, Vec<Item>, i64), Fail> {
    let now = now_ms();
    let names = |k: &str| -> Vec<String> { a[k].as_array().map(|v| v.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default() };
    let keys: Vec<Key> = if a["symbols"].is_array() {
        let venue = str_of(a, "venue")?;
        let tfs = names("tfs");
        // shortest timeframe first, whatever order they were picked in
        let tfs: Vec<&str> = data::TIMEFRAMES.iter().copied().filter(|t| tfs.iter().any(|x| x.as_str() == *t)).collect();
        names("symbols").iter().flat_map(|s| tfs.iter().map(move |tf| Key { venue: venue.to_string(), symbol: s.clone(), tf: tf.to_string() })).collect()
    } else { vec![h.key(a)?] };
    if keys.len() > MOST_ITEMS { return Err(bad(format!("that is {} downloads at once: pick fewer markets or timeframes ({MOST_ITEMS} at most)", keys.len()))); }
    let venue = keys.first().map(|k| k.venue.clone()).or_else(|| a["venue"].as_str().map(String::from)).ok_or_else(|| bad("venue is missing"))?;
    let to = a["to"].as_i64().unwrap_or(now);
    let from = match (a["from"].as_i64(), a["days"].as_f64()) {
        _ if flag(a, "all") => pace(&venue).opened,
        (Some(f), _) => f,
        (None, Some(d)) if d > 0.0 => to - (d * DAY as f64) as i64,
        _ => return Err(bad("say how far back: days, or from")),
    };
    Ok((venue, keys.into_iter().map(|key| Item { key, span: Some((from, to)) }).collect(), now))
}

/// Bytes free on the disk of the data folder. None where `df` is not there to ask (Windows).
fn room(root: &std::path::Path) -> Option<u64> {
    let o = std::process::Command::new("df").arg("-Pk").arg(root).output().ok().filter(|o| o.status.success())?;
    String::from_utf8_lossy(&o.stdout).lines().nth(1)?.split_whitespace().nth(3)?.parse::<u64>().ok().map(|kb| kb * 1024)
}

/// What a download would fetch, before it is started: per market and timeframe the stretch, the bars (and how many
/// are on this Mac already), and in total the calls, the seconds and the bytes. `cut` lists the timeframes the venue
/// serves less of than was asked for, with how far back it does go. `open_ended` says the figures are the most there
/// can be (with `all`, a market younger than the venue has fewer bars).
fn plan(h: &Host, a: &Value) -> Res {
    let (venue, items, now) = asked(h, a)?;
    let v = the_venue(h, &venue)?;
    let mut ests = Vec::with_capacity(items.len());
    for it in &items { ests.push(estimate(h, v.as_ref(), it, now)?); }
    let mut cut: Vec<Value> = Vec::new();
    for (it, e) in items.iter().zip(&ests) {
        if e.cut && !cut.iter().any(|c| c["tf"] == it.key.tf.as_str()) {
            cut.push(json!({ "tf": it.key.tf, "bars": e.bars, "from": e.from, "days": v.reach(&it.key.tf).map(|r| r as f64 / DAY as f64) }));
        }
    }
    let rows: Vec<Value> = items.iter().zip(&ests).map(|(it, e)| json!({ "symbol": it.key.symbol, "tf": it.key.tf, "from": e.from, "to": e.to, "bars": e.bars, "held": e.held, "bars_new": e.new,
        "requests": e.req_c + e.req_f, "bytes": e.bytes, "cut": e.cut })).collect();
    let mut symbols: Vec<&str> = items.iter().map(|i| i.key.symbol.as_str()).collect();
    symbols.dedup();
    Ok(json!({ "venue": venue, "venue_name": v.name(), "items": rows, "markets": symbols.len(),
        "bars": ests.iter().map(|e| e.bars).sum::<usize>(), "held": ests.iter().map(|e| e.held).sum::<usize>(), "bars_new": ests.iter().map(|e| e.new).sum::<usize>(),
        "requests": ests.iter().map(|e| e.req_c + e.req_f).sum::<f64>(), "seconds": seconds(&venue, &ests), "bytes": ests.iter().map(|e| e.bytes).sum::<u64>(),
        "cut": cut, "open_ended": flag(a, "all"), "banned_until": data::banned_until(&venue), "free": room(&h.cfg.root) }))
}

// ---- one download at a time on a venue ----------------------------------------------------------------------------

/// The line of downloads in front of each venue.
#[derive(Default)]
struct Lines {
    q: Mutex<HashMap<String, VecDeque<u64>>>,
    moved: Condvar,
    seq: AtomicU64,
}

/// A place in a venue's line. Dropping it lets the next one go, however the download ended.
pub(super) struct Turn {
    lines: Arc<Lines>,
    venue: String,
    ticket: u64,
}

impl Lines {
    fn join(self: &Arc<Self>, venue: &str) -> Turn {
        let ticket = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
        lock(&self.q).entry(venue.to_string()).or_default().push_back(ticket);
        Turn { lines: self.clone(), venue: venue.to_string(), ticket }
    }
}

/// A place at the end of a venue's line, for calls that are no download of its candles.
pub(super) fn turn(h: &Host, venue: &str) -> Turn { h.state::<Lines>().join(venue) }

impl Turn {
    /// Waits until this download is first in its venue's line. `false` when `stop` came before its turn.
    pub(super) fn wait(&self, stop: impl Fn() -> bool, mut ahead: impl FnMut(usize)) -> bool {
        let mut q = lock(&self.lines.q);
        let mut said = usize::MAX;
        loop {
            let pos = q.get(&self.venue).and_then(|v| v.iter().position(|t| *t == self.ticket)).unwrap_or(0);
            if pos == 0 { return true; }
            if stop() { return false; }
            if pos != said { said = pos; ahead(pos); }
            q = self.lines.moved.wait_timeout(q, Duration::from_millis(150)).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        if let Some(v) = lock(&self.lines.q).get_mut(&self.venue) { v.retain(|t| *t != self.ticket); }
        self.lines.moved.notify_all();
    }
}

// ---- the job --------------------------------------------------------------------------------------------------

struct Row {
    key: Key,
    /// `waiting`, `running`, `done`, `failed` or `stopped`.
    state: &'static str,
    done: usize,
    total: usize,
    phase: &'static str,
    /// Calls expected for candles and for funding: the item's weight in the job's progress.
    req: (f64, f64),
    share: f64,
    secs: f64,
    bars_new: usize,
    funding_new: usize,
    bars: usize,
    gaps: usize,
    error: Option<Fail>,
}

struct Board {
    rows: Vec<Row>,
    at: usize,
    /// Downloads in front of this one in the venue's line, while it waits.
    ahead: usize,
    waiting: bool,
    started: Option<Instant>,
    page: f64,
    /// Seconds the whole job was expected to take when it started (the venue's pace, its weights included).
    planned: f64,
}

impl Board {
    fn tick(&mut self, i: usize, p: data::Progress) {
        let page = self.page;
        let r = &mut self.rows[i];
        (r.done, r.total, r.phase) = (p.done, p.total, p.phase);
        let f = if p.total > 0 { p.done as f64 / p.total as f64 } else { 1.0 };
        if p.phase == "candles" {
            r.req.0 = (p.total as f64 / page).ceil().max(1.0);
            r.share = f * r.req.0 / (r.req.0 + r.req.1);
        } else {
            r.req.1 = (p.total as f64).max(1.0);
            r.share = (r.req.0 + f * r.req.1) / (r.req.0 + r.req.1);
        }
    }

    /// How much of the whole job is behind it, each item weighing the calls it takes.
    fn share(&self) -> f64 {
        let w = |r: &Row| r.req.0 + r.req.1;
        let all: f64 = self.rows.iter().map(w).sum();
        if all <= 0.0 { return 0.0; }
        self.rows.iter().map(|r| w(r) * if r.state == "waiting" { 0.0 } else if r.state == "running" { r.share } else { 1.0 }).sum::<f64>() / all
    }

    /// Seconds left. Early on the venue's pace decides (a venue that counts weights lets the first calls through
    /// fast and slows down after, so the pace so far says too little); the further the job is, the more its own
    /// pace so far decides.
    fn left(&self) -> f64 {
        let s = self.share();
        let calls: f64 = self.rows.iter().map(|r| r.secs * if r.state == "waiting" { 1.0 } else if r.state == "running" { 1.0 - r.share } else { 0.0 }).sum();
        let plan = calls.max(self.planned * (1.0 - s));
        match self.started {
            Some(t) if s > 0.02 => { let pace = t.elapsed().as_secs_f64() * (1.0 - s) / s; (1.0 - s) * plan.max(pace) + s * pace }
            _ => plan,
        }
    }

    fn items(&self) -> Vec<Value> {
        self.rows.iter().map(|r| json!({ "market": r.key, "state": r.state, "done": r.done, "total": r.total, "phase": r.phase, "share": if r.state == "done" { 1.0 } else { r.share },
            "bars_new": r.bars_new, "funding_new": r.funding_new, "bars": r.bars, "gaps": r.gaps, "error": r.error.as_ref().map(|e| e.json()) })).collect()
    }

    fn json(&self) -> Value {
        let cur = &self.rows[self.at.min(self.rows.len() - 1)];
        json!({ "done": cur.done, "total": cur.total, "phase": if self.waiting { "waiting" } else { cur.phase }, "at": self.at, "ahead": self.ahead,
            "share": self.share(), "left_s": self.left(), "bars_new": self.rows.iter().map(|r| r.bars_new).sum::<usize>(), "items": self.items() })
    }
}

/// Starts a job that fetches `items` (all of one venue) one after another, once the venue's line reaches it.
fn start(h: &Arc<Host>, kind: &str, why: &str, items: Vec<Item>) -> Result<String, Fail> {
    let venue = items.first().map(|i| i.key.venue.clone()).ok_or_else(|| bad("pick at least one market and one timeframe"))?;
    let v = the_venue(h, &venue)?;
    // with a venue's own candles come the figures other venues have of the same coin, once these are here
    let asked = why != "update";
    launch(h, kind, why, items, v, Some(Box::new(move |h: &Arc<Host>, keys: Vec<Key>| super::figures::after(h, keys, asked))))
}

type Then = Option<Box<dyn FnOnce(&Arc<Host>, Vec<Key>) + Send>>;

/// The same on a client that is given, with nothing after it.
#[cfg(test)]
fn start_on(h: &Arc<Host>, kind: &str, why: &str, items: Vec<Item>, v: Box<dyn data::Venue>) -> Result<String, Fail> { launch(h, kind, why, items, v, None) }

/// `then` hears which markets were fetched to their end.
fn launch(h: &Arc<Host>, kind: &str, why: &str, items: Vec<Item>, v: Box<dyn data::Venue>, then: Then) -> Result<String, Fail> {
    let venue = v.id().to_string();
    if items.is_empty() { return Err(bad("pick at least one market and one timeframe")); }
    if let Some(until) = data::banned_until(&venue) { return Err(banned(&venue, until)); }
    let now = now_ms();
    let (mut rows, mut ests) = (Vec::with_capacity(items.len()), Vec::with_capacity(items.len()));
    for it in &items {
        let e = estimate(h, v.as_ref(), it, now)?;
        rows.push(Row { key: it.key.clone(), state: "waiting", done: 0, total: 0, phase: "candles", req: (e.req_c, e.req_f), share: 0.0, secs: e.secs, bars_new: 0, funding_new: 0, bars: e.held, gaps: 0, error: None });
        ests.push(e);
    }
    let board = Board { rows, at: 0, ahead: 0, waiting: true, started: None, page: pace(&venue).page, planned: seconds(&venue, &ests) };
    let turn = h.state::<Lines>().join(&venue);
    let span = items[0].span;
    let about = json!({ "venue": venue, "why": why, "market": items[0].key, "from": span.map(|s| s.0), "to": span.map(|s| s.1), "items": items.iter().map(|i| json!(i.key)).collect::<Vec<_>>() });
    let id = h.jobs.start(h, kind, about, move |h, run| work(h, run, turn, items, board, v, then));
    h.emit("data", json!({ "job": id, "state": "started" }));
    Ok(id)
}

/// A failure that stops every item after it: the venue as a whole does not answer, or the disk does not take more.
fn stops_all(f: &Fail) -> bool { matches!(f.code, "offline" | "banned" | "limited" | "io") }

fn work(h: &Arc<Host>, run: &Run, turn: Turn, items: Vec<Item>, mut board: Board, v: Box<dyn data::Venue>, then: Then) -> Res {
    let venue = v.id().to_string();
    run.progress(board.json());
    let free = turn.wait(|| run.cancelled(), |ahead| { board.ahead = ahead; run.progress(board.json()); });
    (board.waiting, board.ahead) = (false, 0);
    let mut last: Option<(usize, data::Summary)> = None;
    let mut fatal: Option<Fail> = None;
    if free {
        board.started = Some(Instant::now());
        for (i, it) in items.iter().enumerate() {
            if run.cancelled() { break; }
            board.at = i;
            board.rows[i].state = "running";
            run.progress(board.json());
            let had = h.store.info(&it.key.venue, &it.key.symbol, &it.key.tf).map(|x| x.bars).unwrap_or(0);
            let r = {
                let mut say = |p: data::Progress| { board.tick(i, p); run.progress(board.json()); };
                match it.span {
                    Some((from, to)) => data::download(&h.store, v.as_ref(), &it.key.symbol, &it.key.tf, from, to, &mut say, &run.cancel),
                    None => data::fill_gaps(&h.store, v.as_ref(), &it.key.symbol, &it.key.tf, &mut say, &run.cancel),
                }
            };
            let trouble = h.state::<Trouble>();
            match heard(h, &venue, r) {
                Ok(sum) => {
                    let r = &mut board.rows[i];
                    (r.state, r.bars_new, r.funding_new, r.bars, r.gaps) = (if sum.cancelled { "stopped" } else { "done" }, sum.bars_new, sum.funding_new, sum.bars, sum.gaps.len());
                    if !sum.cancelled { remember_empty(h, &it.key, &sum); }
                    lock(&trouble.0).remove(&it.key.id());
                    last = Some((i, sum));
                }
                Err(e) => {
                    let f = fail_of(e);
                    lock(&trouble.0).insert(it.key.id(), (f.clone(), now_ms()));
                    (board.rows[i].state, board.rows[i].error) = ("failed", Some(f.clone()));
                    // its first pages are on this Mac: a full disk once said 0 over 3,000 bars
                    let now_here = h.store.info(&it.key.venue, &it.key.symbol, &it.key.tf).map(|x| x.bars).unwrap_or(0);
                    board.rows[i].bars_new = now_here.saturating_sub(had);
                    if stops_all(&f) { fatal = Some(f); }
                }
            }
            h.emit("data", json!({ "market": it.key, "state": board.rows[i].state }));
            run.progress(board.json());
            if fatal.is_some() { break; }
        }
    }
    for r in &mut board.rows { if r.state == "waiting" || r.state == "running" { r.state = "stopped"; } }
    run.progress(board.json());
    drop(turn);
    let came: Vec<Key> = board.rows.iter().filter(|r| r.state == "done").map(|r| r.key.clone()).collect();
    if let Some(then) = then.filter(|_| !came.is_empty()) { then(h, came); }
    let items_out = board.items();
    // one failure that is the venue's (or the only item's) fails the job; a market that failed among others that worked is said in `items`
    let first_error = board.rows.iter().find_map(|r| r.error.clone());
    if let Some(f) = fatal.or_else(|| first_error.filter(|_| board.rows.iter().all(|r| r.state == "failed"))) {
        let mut detail = if f.detail.is_object() { f.detail.clone() } else { json!({}) };
        detail["items"] = json!(items_out);
        return Err(f.with(detail));
    }
    let (summary, held) = match &last { Some((i, s)) => (json!(s), json!(h.store.info(&items[*i].key.venue, &items[*i].key.symbol, &items[*i].key.tf))), None => (Value::Null, Value::Null) };
    Ok(json!({ "summary": summary, "held": held, "items": items_out, "bars_new": board.rows.iter().map(|r| r.bars_new).sum::<usize>(), "cancelled": run.cancelled() }))
}

/// Download markets (only what is missing). A job: `job.get` says how far it is, `job.cancel` stops it and keeps
/// what arrived. Takes one `market`, or `{venue, symbols, tfs}`; how far back is `days`, `from` or `all`.
fn download(h: &Arc<Host>, a: &Value) -> Res {
    let (_, items, _) = asked(h, a)?;
    Ok(json!({ "job": start(h, "download", "add", items)? }))
}

/// Download again every stretch that is missing between the first and the last bar held. A stretch the venue has
/// no candle for stays a gap and is remembered as one the venue can not fill.
fn fix(h: &Arc<Host>, a: &Value) -> Res {
    let k = h.key(a)?;
    if h.store.info(&k.venue, &k.symbol, &k.tf).is_none() { return Err(not_here(&k)); }
    if busy(h, &k) { return Err(failed(format!("{} {} is being downloaded already", k.symbol, k.tf))); }
    Ok(json!({ "job": start(h, "fix", "fix", vec![Item { key: k, span: None }])? }))
}

/// Bring what is on this Mac up to now: one `market`, or with `all` every market, one job a venue. A venue that
/// banned this computer is left alone and named in `skipped`.
fn update(h: &Arc<Host>, a: &Value) -> Res {
    let now = now_ms();
    let held = h.store.held();
    let one = if flag(a, "all") { None } else { Some(h.key(a)?) };
    if let Some(k) = &one {
        if !held.iter().any(|x| x.venue == k.venue && x.symbol == k.symbol && x.tf == k.tf) { return Err(not_here(k)); }
    }
    let (mut jobs, mut skipped) = (Vec::new(), Vec::new());
    for v in data::venues() {
        let items: Vec<Item> = held.iter().filter(|x| x.venue == v.id()).map(|x| Key { venue: x.venue.clone(), symbol: x.symbol.clone(), tf: x.tf.clone() })
            .filter(|k| one.as_ref().is_none_or(|o| o == k)).filter(|k| !busy(h, k))
            .map(|key| { let last = held.iter().find(|x| x.venue == key.venue && x.symbol == key.symbol && x.tf == key.tf).map(|x| x.last).unwrap_or(now); Item { key, span: Some((last, now)) } }).collect();
        if items.is_empty() { continue; }
        match start(h, "download", "update", items) {
            Ok(id) => jobs.push(json!(id)),
            Err(f) if one.is_some() => return Err(f),
            Err(f) => skipped.push(json!({ "venue": v.id(), "venue_name": v.name(), "code": f.code, "message": f.message, "detail": f.detail })),
        }
    }
    Ok(json!({ "job": jobs.first(), "jobs": jobs, "skipped": skipped }))
}

/// Stop the downloads that are running or waiting: all of them, or the ones that hold `market`.
fn stop(h: &Arc<Host>, a: &Value) -> Res {
    let one = if a["market"].is_null() { None } else { Some(h.key(a)?) };
    let mut stopped = Vec::new();
    for j in live_jobs(h) {
        let has = |k: &Key| j["items"].as_array().is_some_and(|v| v.iter().any(|i| i["market"] == json!(k) && matches!(i["state"].as_str(), Some("waiting" | "running"))));
        if one.as_ref().is_none_or(has) {
            if let Some(id) = j["id"].as_str() { let _ = h.jobs.cancel(id); stopped.push(json!(id)); }
        }
    }
    Ok(json!({ "stopped": stopped }))
}

/// The downloads that are running or waiting, oldest first, with each item's state. Nothing is read from disk.
fn live_jobs(h: &Host) -> Vec<Value> {
    let mut out = Vec::new();
    for kind in ["download", "fix"] {
        for j in h.jobs.list(Some(kind)).as_array().cloned().unwrap_or_default() {
            if j["state"] != "running" { continue; }
            let p = &j["progress"];
            // a job that has not said anything yet: every item waits
            let mut items = if p["items"].is_array() { p["items"].clone() } else {
                Value::Array(j["about"]["items"].as_array().map(|v| v.iter().map(|k| json!({ "market": k, "state": "waiting", "done": 0, "total": 0, "phase": "candles", "share": 0.0 })).collect()).unwrap_or_default())
            };
            // the market's name as the venue's list has it: a market that is arriving for the first time has no row to take it from
            let venue = j["about"]["venue"].as_str().unwrap_or_default();
            let known = names(h, venue);
            for it in items.as_array_mut().into_iter().flatten() {
                let symbol = it["market"]["symbol"].as_str().unwrap_or_default().to_string();
                it["name"] = json!(known.get(&symbol).cloned().unwrap_or(symbol));
                it["venue_name"] = json!(venue_name(venue));
            }
            out.push(json!({ "id": j["id"], "kind": j["kind"], "why": j["about"]["why"], "venue": j["about"]["venue"], "started": j["started"],
                "phase": if p.is_null() { json!("waiting") } else { p["phase"].clone() }, "at": p["at"], "ahead": p["ahead"], "share": p["share"].as_f64().unwrap_or(0.0), "left_s": p["left_s"], "items": items }));
        }
    }
    // oldest first; two started in the same millisecond go by their number (`j12`)
    out.sort_by_key(|j| (j["started"].as_i64().unwrap_or(0), j["id"].as_str().and_then(|s| s[1..].parse::<u64>().ok()).unwrap_or(0)));
    out
}

/// What a running job says about one market, if one holds it.
fn job_of(jobs: &[Value], k: &Key) -> Option<Value> {
    let want = json!(k);
    jobs.iter().find_map(|j| {
        let it = j["items"].as_array()?.iter().find(|i| i["market"] == want && matches!(i["state"].as_str(), Some("waiting" | "running")))?;
        Some(json!({ "id": j["id"], "kind": j["kind"], "why": j["why"], "state": it["state"], "phase": it["phase"], "done": it["done"], "total": it["total"], "share": it["share"] }))
    })
}

fn busy(h: &Host, k: &Key) -> bool { job_of(&live_jobs(h), k).is_some() }

/// How much of a market a running download has brought in (0 to 1), when one holds it.
pub(super) fn arriving(h: &Host, k: &Key) -> Option<f64> { job_of(&live_jobs(h), k).map(|j| j["share"].as_f64().unwrap_or(0.0)) }

pub fn not_here(k: &Key) -> Fail { missing(format!("{} {} on {} is not on {} yet", k.symbol, k.tf, venue_name(&k.venue), crate::ctx::HERE)) }

// ---- gaps -----------------------------------------------------------------------------------------------------

type Empties = HashMap<String, Vec<(i64, i64)>>;

fn empties(h: &Host) -> Empties { h.read::<Empties>(NO_CANDLES).unwrap_or_default() }

fn is_empty(known: &[(i64, i64)], g: &data::Gap) -> bool { known.iter().any(|(a, b)| *a <= g.from && g.to <= *b) }

/// After a fetch that ran to its end: a gap still inside the stretch that was asked for is one the venue has no
/// candle for. Kept so the screens stop offering to fill it.
fn remember_empty(h: &Host, k: &Key, sum: &data::Summary) {
    let mut all = empties(h);
    let before = all.get(&k.id()).cloned().unwrap_or_default();
    // what is still a gap of what was known, and every gap inside what was just asked for
    let mut now: Vec<(i64, i64)> = sum.gaps.iter().filter(|g| is_empty(&before, g) || (g.from >= sum.from && g.to <= sum.to)).map(|g| (g.from, g.to)).collect();
    now.sort();
    if now == before { return; }
    if now.is_empty() { all.remove(&k.id()); } else { all.insert(k.id(), now); }
    let _ = h.write(NO_CANDLES, &all);
}

fn forget(h: &Host, venue: &str, symbol: &str, tf: Option<&str>) {
    let hit = |id: &str| { let mut p = id.splitn(3, '/'); p.next() == Some(venue) && p.next() == Some(symbol) && tf.is_none_or(|t| p.next() == Some(t)) };
    lock(&h.state::<Trouble>().0).retain(|id, _| !hit(id));
    let mut all = empties(h);
    let n = all.len();
    all.retain(|id, _| !hit(id));
    if all.len() != n { let _ = h.write(NO_CANDLES, &all); }
}

/// The gaps of one market: each with `from` and `to` (open times of the first and the last missing bar), `end`
/// (where bars go on), `bars`, and `empty` when the venue was asked and has no candle there. `count` is how many
/// there are (the list stops at 300), `open` how many are still worth asking for, `missing` the bars not there,
/// `share` the part of the stretch that is on this Mac.
fn gaps(h: &Host, a: &Value) -> Res {
    let k = h.key(a)?;
    let info = h.store.info(&k.venue, &k.symbol, &k.tf).ok_or_else(|| not_here(&k))?;
    let step = data::step_ms(&k.tf).unwrap_or(HOUR);
    let known = empties(h).remove(&k.id()).unwrap_or_default();
    let missing: usize = info.gaps.iter().map(|g| g.bars).sum();
    let open: Vec<&data::Gap> = info.gaps.iter().filter(|g| !is_empty(&known, g)).collect();
    let list: Vec<Value> = info.gaps.iter().take(GAPS_LISTED).map(|g| json!({ "from": g.from, "to": g.to, "end": g.to + step, "bars": g.bars, "empty": is_empty(&known, g) })).collect();
    let trouble = lock(&h.state::<Trouble>().0).get(&k.id()).map(|(f, t)| json!({ "code": f.code, "message": f.message, "detail": f.detail, "t": t }));
    Ok(json!({ "market": k, "venue_name": venue_name(&k.venue), "name": names(h, &k.venue).get(&k.symbol).cloned().unwrap_or_else(|| k.symbol.clone()), "step": step,
        "bars": info.bars, "first": info.first, "last": info.last, "end": info.last + step, "count": info.gaps.len(), "open": open.len(), "missing": missing,
        "missing_open": open.iter().map(|g| g.bars).sum::<usize>(), "share": info.bars as f64 / (info.bars + missing).max(1) as f64, "gaps": list,
        "job": job_of(&live_jobs(h), &k), "error": trouble, "banned_until": data::banned_until(&k.venue) }))
}

// ---- what is on this Mac ---------------------------------------------------------------------------------------

/// The display names of a venue's markets, from the last list kept (`SOLUSDT` is `SOL`).
fn names(h: &Host, venue: &str) -> HashMap<String, String> {
    h.store.markets(venue).map(|(_, l)| l.into_iter().map(|m| (m.symbol, m.name)).collect()).unwrap_or_default()
}

pub const MON: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// The month a time is in, counted from year 0: `year * 12 + month - 1`.
fn month_of(ms: i64) -> i64 {
    let z = ms.div_euclid(DAY) + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + if m <= 2 { 1 } else { 0 }) * 12 + m - 1
}

/// The first instant of a month counted from year 0.
fn month_start(index: i64) -> i64 {
    let (y, m) = (index.div_euclid(12), index.rem_euclid(12) + 1);
    let y = if m <= 2 { y - 1 } else { y };
    let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5;
    (era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468) * DAY
}

/// The time line of the Data screen: from the start of the month, quarter, half or year that holds the first bar
/// on this Mac to the end of the one that holds now, with at most eight marks.
fn axis(first: i64, now: i64) -> Value {
    let (a, b) = (month_of(first.min(now)), month_of(now) + 1);
    let step = [1, 3, 6, 12, 24, 60, 120].into_iter().find(|s| (b + s - 1).div_euclid(*s) - a.div_euclid(*s) <= 8).unwrap_or(120);
    let (a, b) = (a.div_euclid(step) * step, (b + step - 1).div_euclid(step) * step);
    let ticks: Vec<Value> = (a..b).step_by(step as usize).map(|i| {
        let (y, m) = (i.div_euclid(12), i.rem_euclid(12) as usize);
        let label = if step >= 12 { y.to_string() } else if m == 0 || i == a { format!("{} {y}", MON[m]) } else { MON[m].to_string() };
        json!({ "t": month_start(i), "label": label })
    }).collect();
    json!({ "from": month_start(a), "to": month_start(b), "ticks": ticks })
}

/// Everything the Data screen draws: `rows` (candles per market and timeframe, then the market's funding and its
/// perp figures), the bytes in total and by kind, the time line, the folder, the venues, the downloads at work.
fn overview(h: &Host) -> Value {
    let now = now_ms();
    let held = h.store.held();
    let known = empties(h);
    let jobs = live_jobs(h);
    let trouble = h.state::<Trouble>();
    let trouble = lock(&trouble.0);
    let order: Vec<&'static str> = data::venues().iter().map(|v| v.id()).collect();
    let rank = |v: &str| order.iter().position(|x| *x == v).unwrap_or(order.len());
    let mut markets: Vec<(String, String)> = Vec::new();
    for x in &held { if !markets.iter().any(|m| m.0 == x.venue && m.1 == x.symbol) { markets.push((x.venue.clone(), x.symbol.clone())); } }
    markets.sort_by(|a, b| rank(&a.0).cmp(&rank(&b.0)).then_with(|| a.1.cmp(&b.1)));
    let mut name_of: HashMap<String, HashMap<String, String>> = HashMap::new();
    let (mut rows, mut sizes, mut first) = (Vec::new(), [0u64; 4], now);
    for (venue, symbol) in &markets {
        let names = name_of.entry(venue.clone()).or_insert_with(|| names(h, venue));
        let base = json!({ "venue": venue, "venue_name": venue_name(venue), "symbol": symbol, "name": names.get(symbol).cloned().unwrap_or_else(|| symbol.clone()) });
        let with = |more: Value| { let mut o = base.clone(); for (k, v) in more.as_object().into_iter().flatten() { o[k.as_str()] = v.clone(); } o };
        for x in held.iter().filter(|x| &x.venue == venue && &x.symbol == symbol) {
            let k = Key { venue: x.venue.clone(), symbol: x.symbol.clone(), tf: x.tf.clone() };
            let step = data::step_ms(&x.tf).unwrap_or(HOUR);
            let empty = known.get(&k.id()).map(|v| v.as_slice()).unwrap_or(&[]);
            let open: Vec<&data::Gap> = x.gaps.iter().filter(|g| !is_empty(empty, g)).collect();
            sizes[0] += x.bytes;
            first = first.min(x.first);
            rows.push(with(json!({ "kind": "candles", "tf": x.tf, "first": x.first, "last": x.last, "end": x.last + step, "bars": x.bars, "bytes": x.bytes, "updated_ms": x.updated_ms,
                "gaps": x.gaps.iter().take(GAPS_DRAWN).map(|g| json!([g.from, g.to + step, is_empty(empty, g)])).collect::<Vec<_>>(), "gaps_n": x.gaps.len(), "gaps_open": open.len(),
                "missing": x.gaps.iter().map(|g| g.bars).sum::<usize>(), "missing_open": open.iter().map(|g| g.bars).sum::<usize>(),
                // closed bars between the last one held and now
                "behind": ((now - x.last) / step - 1).max(0), "job": job_of(&jobs, &k),
                "error": trouble.get(&k.id()).map(|(f, t)| json!({ "code": f.code, "message": f.message, "detail": f.detail, "t": t })) })));
        }
        let f = h.store.funding(venue, symbol).unwrap_or_default();
        if let (Some(a), Some(b)) = (f.first(), f.last()) {
            sizes[1] += f.len() as u64 * 16;
            first = first.min(a.0);
            rows.push(with(json!({ "kind": "funding", "first": a.0, "last": b.0, "end": b.0 + HOUR, "count": f.len(), "bytes": f.len() * 16 })));
        }
        let (mut n, mut span) = (0usize, None::<(i64, i64)>);
        for key in h.store.series_keys(venue, symbol) {
            let p = h.store.series(venue, symbol, &key).unwrap_or_default();
            let (Some(a), Some(b)) = (p.first(), p.last()) else { continue };
            span = Some(span.map_or((a.0, b.0), |s| (s.0.min(a.0), s.1.max(b.0))));
            n += p.len();
        }
        if let Some((a, b)) = span {
            sizes[2] += n as u64 * 16;
            first = first.min(a);
            rows.push(with(json!({ "kind": "perp", "first": a, "last": b, "end": b + HOUR, "count": n, "bytes": n * 16, "series": h.store.series_names(venue, symbol) })));
        }
    }
    // the order book recordings (`live.record`): one row a market, its stretches on the time line
    for r in super::live::recordings(h, &json!({ "all": true })).unwrap_or_default() {
        let (venue, symbol) = (r["venue"].as_str().unwrap_or_default().to_string(), r["symbol"].as_str().unwrap_or_default().to_string());
        let names = name_of.entry(venue.clone()).or_insert_with(|| names(h, &venue));
        let parts: Vec<(i64, i64)> = r["parts"].as_array().into_iter().flatten().filter_map(|p| Some((p["from"].as_i64()?, p["to"].as_i64()?))).collect();
        let (from, to) = (parts.first().map_or(now, |p| p.0), parts.last().map_or(now, |p| p.1));
        let bytes = r["bytes"].as_u64().unwrap_or(0);
        sizes[3] += bytes;
        rows.push(json!({ "kind": "book", "venue": venue, "venue_name": venue_name(&venue), "symbol": symbol, "name": names.get(&symbol).cloned().unwrap_or_else(|| symbol.clone()),
            "first": from, "last": to, "end": to, "bytes": bytes, "count": r["events"], "on": r["on"], "state": r["state"], "seconds": parts.iter().map(|p| (p.1 - p.0) / 1000).sum::<i64>(),
            // it is on and nothing is being written: since when, and why (`live::recordings`)
            "stuck": r["stuck"],
            // whether the book can be recorded from here as it happens (`live::records`), and whether any of this was: the
            // rest is past days read from the venue
            "live": super::live::records(&venue), "own": r["parts"].as_array().is_some_and(|l| l.iter().any(|p| p["kind"] == "live")),
            // the time between two stretches was not recorded: drawn as empty, it is not a fault
            "gaps": parts.windows(2).take(GAPS_DRAWN).map(|w| json!([w[0].1, w[1].0, true])).collect::<Vec<_>>(), "gaps_n": parts.len().saturating_sub(1) }));
    }
    let total = sizes.iter().sum::<u64>();
    let part = |i: usize, kind: &str| json!({ "kind": kind, "bytes": sizes[i], "share": if total > 0 { sizes[i] as f64 / total as f64 } else { 0.0 } });
    json!({ "now": now, "folder": h.store.root().display().to_string(), "bytes": total, "kinds": [part(0, "candles"), part(1, "funding"), part(2, "perp"), part(3, "book")],
        "axis": axis(first, now), "rows": rows, "jobs": jobs, "venues": venues(h) })
}

/// Delete one timeframe of a market, or with `all` the whole market. Answers what is still held.
fn remove(h: &Host, a: &Value) -> Res {
    let k = h.key(a)?;
    let all = flag(a, "all");
    let jobs = live_jobs(h);
    let at_work = h.store.held().iter().filter(|x| x.venue == k.venue && x.symbol == k.symbol && (all || x.tf == k.tf))
        .any(|x| job_of(&jobs, &Key { venue: x.venue.clone(), symbol: x.symbol.clone(), tf: x.tf.clone() }).is_some());
    if at_work { return Err(failed(format!("{} is being downloaded. Stop the download first.", k.symbol))); }
    h.store.remove(&k.venue, &k.symbol, if all { None } else { Some(&k.tf) })?;
    // when the last timeframe went, the market's funding and figures went with it: nothing of it is left to remember
    let gone = !h.store.held().iter().any(|x| x.venue == k.venue && x.symbol == k.symbol);
    forget(h, &k.venue, &k.symbol, if all || gone { None } else { Some(&k.tf) });
    h.emit("data", json!({ "market": k, "state": "removed" }));
    Ok(json!(h.store.held()))
}

// ---- development only ---------------------------------------------------------------------------------------------

/// Delete the bars of `market` whose open time is in `[from, to]`, to make a gap on purpose. Not in the shipped app.
#[cfg(debug_assertions)]
fn debug_cut(h: &Host, a: &Value) -> Res {
    let k = h.key(a)?;
    let (from, to) = (a["from"].as_i64().ok_or_else(|| bad("from is missing"))?, a["to"].as_i64().ok_or_else(|| bad("to is missing"))?);
    let n = h.store.cut(&k.venue, &k.symbol, &k.tf, from, to)?;
    h.emit("data", json!({ "market": k, "state": "cut" }));
    Ok(json!({ "cut": n, "held": h.store.info(&k.venue, &k.symbol, &k.tf) }))
}

/// Make a venue unreachable (`on: true`) or reachable again, as if the network were down. Not in the shipped app.
#[cfg(debug_assertions)]
fn debug_offline(h: &Host, a: &Value) -> Res {
    let id = str_of(a, "venue")?;
    data::venue(id).ok_or_else(|| missing(format!("there is no venue called {id}")))?;
    let s = h.state::<CutOff>();
    let mut v = lock(&s.0);
    v.retain(|x| x != id);
    if flag(a, "on") { v.push(id.to_string()); }
    Ok(json!({ "offline": *v }))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::AtomicBool;

    use super::*;
    use crate::ctx::Config;

    fn host(name: &str) -> Arc<Host> {
        let root = std::env::temp_dir().join(format!("truefill-host-market-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        Host::open(Config { root, python: PathBuf::from("python3"), pythonpath: None }).unwrap()
    }
    /// The walk of 28 Dec 2026: a venue that refuses the region kept the grey mark of one not asked yet.
    #[test]
    fn a_venue_says_when_it_refuses_the_region_and_which_have_past_books() {
        let h = host("region");
        let of = |id: &str| venues(&h).as_array().unwrap().iter().find(|v| v["id"] == id).unwrap().clone();
        let http = |status: u16| Err::<(), _>(data::Error::Http { status, url_path: "/fapi/v1/klines".into() });
        // a refusal of one question says nothing about the venue
        assert!(heard(&h, "binance", http(400)).is_err());
        assert_eq!((of("binance")["state"].as_str(), of("binance")["why"].is_null()), (Some("unknown"), true));
        assert!(heard(&h, "binance", http(451)).is_err());
        assert_eq!(of("binance")["state"], "region");
        assert!(of("binance")["why"].as_str().unwrap().starts_with("The venue does not serve this region"));
        assert_eq!(of("lighter")["state"], "unknown", "the others are as they were");
        assert!(heard(&h, "binance", Ok(())).is_ok());
        assert_eq!(of("binance")["state"], "ok");
        // what True fill and Set up offer: the venues whose past days can be loaded
        let past: Vec<Value> = venues(&h).as_array().unwrap().iter().filter(|v| !v["past"].is_null()).map(|v| v["id"].clone()).collect();
        assert_eq!(past, [json!("okx"), json!("kuru")]);
        assert!(past.iter().all(|id| super::super::live::publishes(id.as_str().unwrap())));
    }
    #[test]
    fn a_damaged_candle_file_is_kept_aside_and_said_once() {
        let h = host("mend");
        let file = h.store.root().join("markets/lighter/SOL/1h.bars");
        let whole = std::fs::read(&file).unwrap();
        let n = whole.len() / 48;
        let files = |x: &str| h.notes(None)["list"].as_array().unwrap().iter().filter(|v| v["kind"] == "file").map(|v| v[x].as_str().unwrap().to_string()).collect::<Vec<_>>();
        seed(&h);
        assert!(files("title").is_empty(), "a good file is left alone");
        // a fault in the middle: the candles before it stay, the rest comes again with the next update
        let mut bad = whole.clone();
        bad[100 * 48..100 * 48 + 4096].fill(0);
        std::fs::write(&file, &bad).unwrap();
        seed(&h);
        seed(&h);
        assert_eq!(files("title"), ["A candle file could not be read: SOL 1h, Lighter"]);
        assert_eq!(files("text"), [format!("The first 100 candles are still here. Bring it up to date on Data to get the other {} again.", n - 100)]);
        assert_eq!((h.data(&sol_key()).unwrap().n, std::fs::read(&file).unwrap().len()), (100, 100 * 48));
        let aside = std::fs::read_dir(file.parent().unwrap()).unwrap().flatten().find(|e| e.file_name().to_string_lossy().starts_with("1h.bars.damaged-")).expect("the file as it was");
        assert_eq!(std::fs::read(aside.path()).unwrap(), bad);
        // nothing of it can be read: the market is gone from the list, and the bell says what to do
        std::fs::write(&file, vec![0xffu8; 4800]).unwrap();
        seed(&h);
        assert!(!file.exists() && files("text").iter().any(|t| t == "Download it again with Add data."));
        // a write that stopped inside one candle loses nothing a person would miss
        std::fs::write(&file, &whole[..whole.len() - 7]).unwrap();
        seed(&h);
        assert_eq!((files("title").len(), h.data(&sol_key()).unwrap().n), (2, n - 1));
        done(&h);
    }

    /// A stock on Binance whose dividend an older version left out: put right by itself after the start, and said once.
    #[test]
    fn funding_an_older_version_left_short_is_put_right_after_the_start() {
        struct Stock { away: bool, status: u16 }
        impl data::Venue for Stock {
            fn id(&self) -> &'static str { "binance" }
            fn name(&self) -> &'static str { "Binance" }
            fn timeframes(&self) -> &'static [&'static str] { &["1h"] }
            fn markets(&self) -> Result<Vec<data::Market>, data::Error> { Ok(Vec::new()) }
            fn candles(&self, _: &str, _: &str, _: i64, _: i64, _: &mut dyn FnMut(&[Bar]) -> bool) -> Result<(), data::Error> { panic!("no candle is asked for") }
            fn funding(&self, symbol: &str, from: i64, to: i64) -> Result<Vec<(i64, f64)>, data::Error> {
                if self.away || (self.status == 1 && symbol == "SPYUSDT" && to > T + 20 * HOUR) { return Err(data::Error::Offline("off".into())); }
                if self.status > 1 { return Err(data::Error::Http { status: self.status, url_path: "/fapi/v1/fundingRate".into() }); }
                Ok(paid(symbol, 0.0025 - 0.3262).into_iter().filter(|e| e.0 >= from && e.0 <= to).collect())
            }
            fn reach(&self, _: &str) -> Option<i64> { None }
            fn funding_way(&self) -> (u32, i64) { (2, 0) }
            fn funding_span(&self) -> i64 { 20 * HOUR }
        }
        const T: i64 = 1_797_552_000_000;
        fn paid(symbol: &str, second: f64) -> Vec<(i64, f64)> { (0..5).map(|k| (T + k * 8 * HOUR - 60_000, if k == 2 && symbol == "SPYUSDT" { second } else { 0.001 })).collect() }
        let h = host("dividend");
        for symbol in ["BTCUSDT", "SPYUSDT"] {
            h.store.merge("binance", symbol, "1h", &(0..40).map(|k| Fake::bar(T + k * HOUR)).collect::<Vec<_>>()).unwrap();
            h.store.merge_funding("binance", symbol, &paid(symbol, 0.0025)).unwrap();
        }
        let said = || h.notes(None)["list"].as_array().unwrap().iter().filter_map(|n| n["title"].as_str()).filter(|t| t.starts_with("Funding put right")).map(String::from).collect::<Vec<_>>();
        let of = |away: bool, status: u16| move |id: &str| (id == "binance").then(|| Box::new(Stock { away, status }) as Box<dyn data::Venue>);
        let mut left = short_funding(&h, &of(true, 0));
        assert_eq!(left.iter().map(|x| x.1.as_str()).collect::<Vec<_>>(), ["BTCUSDT", "SPYUSDT"]);
        // away, and then trouble on the venue's side: asked again later, nothing said
        for bad in [of(true, 0), of(false, 502)] { right_funding(&h, &bad, &mut left); }
        assert_eq!((left.len(), h.store.funding("binance", "SPYUSDT").unwrap(), said().len()), (2, paid("SPYUSDT", 0.0025), 0));
        // the network drops after the part with the dividend is in: still said once all of it is
        right_funding(&h, &of(false, 1), &mut left);
        assert_eq!((left.len(), h.store.funding("binance", "SPYUSDT").unwrap(), said().len()), (1, paid("SPYUSDT", 0.0025 - 0.3262), 0));
        // and also when the app was closed in between: the payments of then are kept beside the data until it is told
        let mut left = short_funding(&h, &of(true, 0));
        assert_eq!(left, [("binance".to_string(), "SPYUSDT".to_string(), paid("SPYUSDT", 0.0025))]);
        right_funding(&h, &of(false, 0), &mut left);
        assert_eq!((left.len(), said()), (0, vec!["Funding put right: SPYUSDT".to_string()]), "the coin had nothing to put right");
        assert!(short_funding(&h, &of(true, 0)).is_empty() && !h.path(SHORT).exists(), "nothing is asked any more");
        // one the venue refuses is left alone until the next start
        h.store.merge("binance", "GONEUSDT", "1h", &[Fake::bar(T)]).unwrap();
        h.store.merge_funding("binance", "GONEUSDT", &paid("GONEUSDT", 0.0)).unwrap();
        let mut left = short_funding(&h, &of(true, 0));
        right_funding(&h, &of(false, 400), &mut left);
        assert_eq!((left.len(), short_funding(&h, &of(true, 0)).len()), (0, 1));
        done(&h);
    }

    fn done(h: &Arc<Host>) { let _ = std::fs::remove_dir_all(&h.cfg.root); }
    fn sol() -> Value { json!({ "market": { "venue": "lighter", "symbol": "SOL", "tf": "1h" } }) }
    fn sol_key() -> Key { Key { venue: "lighter".into(), symbol: "SOL".into(), tf: "1h".into() } }

    /// A venue with a candle for every hour except the stretches in `holes`, answered in pages of `page` bars.
    /// `gate` holds every call until it is set, and `calls` counts them.
    struct Fake { holes: Vec<(i64, i64)>, page: usize, gate: Arc<AtomicBool>, calls: Arc<AtomicU64>, slow: Duration }
    impl Fake {
        fn new() -> Fake { Fake { holes: Vec::new(), page: 500, gate: Arc::new(AtomicBool::new(true)), calls: Arc::new(AtomicU64::new(0)), slow: Duration::ZERO } }
        fn bar(t: i64) -> Bar { let p = 50.0 + (t / HOUR % 97) as f64 / 10.0; Bar { t, o: p, h: p + 0.4, l: p - 0.4, c: p + 0.1, v: 1000.0 } }
        fn pass(&self) { while !self.gate.load(Ordering::Relaxed) { std::thread::sleep(Duration::from_millis(5)); } self.calls.fetch_add(1, Ordering::Relaxed); std::thread::sleep(self.slow); }
    }
    impl data::Venue for Fake {
        fn id(&self) -> &'static str { "lighter" }
        fn name(&self) -> &'static str { "Lighter" }
        fn timeframes(&self) -> &'static [&'static str] { &["1h", "4h"] }
        fn markets(&self) -> Result<Vec<data::Market>, data::Error> { Ok(Vec::new()) }
        fn candles(&self, _: &str, tf: &str, from: i64, to: i64, on_page: &mut dyn FnMut(&[Bar]) -> bool) -> Result<(), data::Error> {
            let step = data::step_ms(tf).unwrap();
            let all: Vec<Bar> = (0..).map(|k| (from + step - 1).div_euclid(step) * step + k * step).take_while(|t| *t <= to.min(now_ms())).filter(|t| !self.holes.iter().any(|(a, b)| t >= a && t <= b)).map(Fake::bar).collect();
            for page in all.chunks(self.page) {
                self.pass();
                if !on_page(page) { return Ok(()); }
            }
            Ok(())
        }
        fn funding(&self, _: &str, from: i64, to: i64) -> Result<Vec<(i64, f64)>, data::Error> {
            self.pass();
            Ok((0..).map(|k| (from + HOUR - 1).div_euclid(HOUR) * HOUR + k * HOUR).take_while(|t| *t <= to.min(now_ms())).map(|t| (t, 0.001)).collect())
        }
        fn reach(&self, _: &str) -> Option<i64> { None }
    }

    /// Wait for a job to end and hand back how it ended.
    fn wait(h: &Arc<Host>, id: &str) -> Value {
        for _ in 0..2000 {
            let j = h.jobs.get(id).unwrap();
            if j["state"] != "running" { return j; }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the job did not end");
    }

    /// A dead line takes half a minute to say so: the page that asks next is not made to wait for it again.
    #[test]
    fn a_venue_found_away_a_moment_ago_is_answered_from_the_list_kept_here() {
        let h = host("away");
        let sol = data::Market { venue: "lighter".into(), symbol: "SOL".into(), name: "SOL".into(), price: 57.0, change_24h: 0.0, volume_24h: 1e6, funding: 0.0, open_interest: 1e6, taker_fee: 0.0003, price_decimals: 3, size_decimals: 2, stock: None };
        note(&h, "lighter", "offline", "No answer from the network".into());
        // nothing kept yet: the reason at once
        let e = list_from(&h, &json!({ "venue": "lighter" }), &Fake::new()).unwrap_err();
        assert_eq!((e.code, e.message.as_str()), ("offline", "No answer from the network"));
        h.store.save_markets("lighter", &[sol]);
        // this venue would answer (with no market at all), and is not asked
        let l = list_from(&h, &json!({ "venue": "lighter", "max_age": 0 }), &Fake::new()).unwrap();
        assert_eq!((l["fresh"].as_bool(), l["problem"]["code"].as_str(), l["why"].as_str(), l["markets"][0]["symbol"].as_str()), (Some(false), Some("offline"), Some("No answer from the network"), Some("SOL")));
        // "Try again" asks, and from then on it is there
        let l = list_from(&h, &json!({ "venue": "lighter", "refresh": true }), &Fake::new()).unwrap();
        assert_eq!((l["fresh"].as_bool(), l["problem"].is_null(), venues(&h)[0]["state"].as_str()), (Some(true), true, Some("ok")));
    }

    #[test]
    fn a_venue_that_can_not_be_reached_keeps_what_is_on_disk() {
        let h = host("offline");
        let off = Unreachable(data::venue("lighter").unwrap());
        // no list was ever kept: the failure is the answer, with the code the screens branch on
        let e = list_from(&h, &json!({ "venue": "lighter" }), &off).unwrap_err();
        assert_eq!(e.code, "offline");
        assert!(e.message.starts_with("No answer from the network"), "{}", e.message);
        // with a list kept from before, that list is still the answer and the failure rides along
        h.store.save_markets("lighter", &[data::Market { venue: "lighter".into(), symbol: "SOL".into(), name: "SOL".into(), price: 57.0, change_24h: 0.0, volume_24h: 1e6, funding: 0.0, open_interest: 1e6, taker_fee: 0.0003, price_decimals: 3, size_decimals: 2, stock: None }]);
        let l = list_from(&h, &json!({ "venue": "lighter", "refresh": true }), &off).unwrap();
        assert_eq!((l["fresh"].as_bool(), l["problem"]["code"].as_str(), l["markets"][0]["symbol"].as_str()), (Some(false), Some("offline"), Some("SOL")));
        assert_eq!(l["markets"][0]["held"], json!(["1h"]));
        // the footer's dot
        let v = venues(&h);
        assert_eq!((v[0]["id"].as_str(), v[0]["state"].as_str()), (Some("lighter"), Some("offline")));
        assert!(v[0]["why"].as_str().unwrap().contains("not found"));

        // bringing the sample up to date fails as a job, and the Data screen still lists every bar that was there
        let last = h.store.info("lighter", "SOL", "1h").unwrap().last;
        let id = start_on(&h, "download", "update", vec![Item { key: sol_key(), span: Some((last, now_ms())) }], Box::new(Unreachable(data::venue("lighter").unwrap()))).unwrap();
        let j = wait(&h, &id);
        assert_eq!((j["state"].as_str(), j["error"]["code"].as_str()), (Some("failed"), Some("offline")));
        assert_eq!(j["progress"]["items"][0]["state"], "failed");
        let o = overview(&h);
        let row = &o["rows"][0];
        assert_eq!((row["kind"].as_str(), row["bars"].as_u64(), row["error"]["code"].as_str(), row["job"].is_null()), (Some("candles"), Some(9600), Some("offline"), true));
        assert_eq!(o["venues"][0]["state"], "offline");
        assert_eq!(gaps(&h, &sol()).unwrap()["error"]["code"], "offline");

        // the development switch does the same through the commands themselves
        call(&h, "debug_offline", &json!({ "venue": "lighter", "on": true })).unwrap();
        assert_eq!(call(&h, "list", &json!({ "venue": "lighter", "refresh": true })).unwrap()["problem"]["code"], "offline");
        let id = call(&h, "update", &sol()).unwrap()["job"].as_str().unwrap().to_string();
        assert_eq!(wait(&h, &id)["error"]["code"], "offline");
        assert_eq!(h.store.info("lighter", "SOL", "1h").unwrap().bars, 9600);
        // once the venue answers again its rows no longer say it was not reached
        assert_eq!(overview(&h)["rows"][0]["error"]["code"], "offline");
        note(&h, "lighter", "ok", String::new());
        let o = overview(&h);
        assert!(o["rows"][0]["error"].is_null(), "{}", o["rows"][0]["error"]);
        assert_eq!(o["venues"][0]["state"], "ok");
        done(&h);
    }

    #[test]
    fn a_cut_stretch_is_a_gap_until_it_is_filled() {
        let h = host("gap");
        let first = h.store.info("lighter", "SOL", "1h").unwrap().first;
        let (a, b, c) = (first + 100 * HOUR, first + 123 * HOUR, first + 5000 * HOUR);
        assert_eq!(call(&h, "debug_cut", &json!({ "market": sol()["market"], "from": a, "to": b })).unwrap()["cut"], 24);
        assert_eq!(h.store.cut("lighter", "SOL", "1h", c, c + 2 * HOUR).unwrap(), 3);
        let g = gaps(&h, &sol()).unwrap();
        assert_eq!((g["count"].as_u64(), g["open"].as_u64(), g["missing"].as_u64(), g["bars"].as_u64()), (Some(2), Some(2), Some(27), Some(9573)));
        assert_eq!(g["gaps"][0], json!({ "from": a, "to": b, "end": b + HOUR, "bars": 24, "empty": false }));
        let o = overview(&h);
        assert_eq!((o["rows"][0]["gaps_n"].as_u64(), o["rows"][0]["gaps_open"].as_u64(), o["rows"][0]["gaps"][0].clone()), (Some(2), Some(2), json!([a, b + HOUR, false])));

        // the venue has candles for the first stretch and none for the second
        let mut v = Fake::new();
        v.holes = vec![(c, c + 2 * HOUR)];
        let id = start_on(&h, "fix", "fix", vec![Item { key: sol_key(), span: None }], Box::new(v)).unwrap();
        let j = wait(&h, &id);
        assert_eq!(j["state"], "done", "{j}");
        assert_eq!((j["result"]["items"][0]["state"].as_str(), j["result"]["summary"]["gaps"].as_array().map(|g| g.len())), (Some("done"), Some(1)));
        assert!(j["result"]["summary"]["bars_new"].as_u64().unwrap() >= 24);
        let g = gaps(&h, &sol()).unwrap();
        assert_eq!((g["count"].as_u64(), g["open"].as_u64(), g["missing"].as_u64(), g["missing_open"].as_u64()), (Some(1), Some(0), Some(3), Some(0)));
        assert_eq!(g["gaps"][0], json!({ "from": c, "to": c + 2 * HOUR, "end": c + 3 * HOUR, "bars": 3, "empty": true }), "what the venue has no candle for stays, marked");
        let o = overview(&h);
        assert_eq!((o["rows"][0]["gaps_n"].as_u64(), o["rows"][0]["gaps_open"].as_u64()), (Some(1), Some(0)));

        // a venue that has them after all: the gap goes, and so does the memory of it
        let id = call_fix(&h, Fake::new());
        assert_eq!(wait(&h, &id)["state"], "done");
        assert_eq!(gaps(&h, &sol()).unwrap()["count"], 0);
        assert!(empties(&h).is_empty());
        assert_eq!(h.store.info("lighter", "SOL", "1h").unwrap().bars, 9600);
        done(&h);
    }

    fn call_fix(h: &Arc<Host>, v: Fake) -> String { start_on(h, "fix", "fix", vec![Item { key: sol_key(), span: None }], Box::new(v)).unwrap() }

    #[test]
    fn stopping_half_way_keeps_what_arrived_and_two_downloads_take_turns() {
        let h = host("stop");
        let key = |tf: &str| Key { venue: "lighter".into(), symbol: "ETH".into(), tf: tf.into() };
        let now = now_ms();
        let mut slow = Fake::new();
        (slow.page, slow.slow) = (100, Duration::from_millis(15));
        let calls = slow.calls.clone();
        let first = start_on(&h, "download", "add", vec![Item { key: key("1h"), span: Some((now - 100 * DAY, now)) }, Item { key: key("4h"), span: Some((now - 100 * DAY, now)) }], Box::new(slow)).unwrap();
        // a second download on the same venue waits: it makes no call while the first one runs
        let second_venue = Fake::new();
        let second_calls = second_venue.calls.clone();
        let second = start_on(&h, "download", "add", vec![Item { key: Key { venue: "lighter".into(), symbol: "BTC".into(), tf: "1h".into() }, span: Some((now - 2 * DAY, now)) }], Box::new(second_venue)).unwrap();
        while calls.load(Ordering::Relaxed) < 8 { std::thread::sleep(Duration::from_millis(2)); }
        let p = h.jobs.get(&second).unwrap()["progress"].clone();
        assert_eq!((p["phase"].as_str(), p["ahead"].as_u64(), second_calls.load(Ordering::Relaxed)), (Some("waiting"), Some(1), 0));
        let live = live_jobs(&h);
        assert_eq!(live.len(), 2);
        assert_eq!((live[0]["items"][0]["state"].as_str(), live[0]["items"][1]["state"].as_str(), live[1]["items"][0]["state"].as_str()), (Some("running"), Some("waiting"), Some("waiting")));
        let mid = h.jobs.get(&first).unwrap()["progress"].clone();
        assert!(mid["share"].as_f64().unwrap() > 0.0 && mid["share"].as_f64().unwrap() < 1.0, "{mid}");
        assert_eq!((mid["phase"].as_str(), mid["total"].as_u64()), (Some("candles"), Some(2400)));
        // the old shape of a download's progress is still there
        assert!(mid["done"].as_u64().unwrap() >= 700);
        assert!(busy(&h, &key("4h")) && busy(&h, &key("1h")));
        assert_eq!(remove(&h, &json!({ "market": key("1h") })).unwrap_err().code, "failed", "a market at work is not deleted");

        // stop the first: what arrived stays, the second item never starts, and the line moves on
        call(&h, "stop", &json!({ "market": key("1h") })).unwrap();
        let j = wait(&h, &first);
        assert_eq!(j["state"], "cancelled");
        assert_eq!((j["result"]["items"][0]["state"].as_str(), j["result"]["items"][1]["state"].as_str(), j["result"]["cancelled"].as_bool()), (Some("stopped"), Some("stopped"), Some(true)));
        let kept = h.store.info("lighter", "ETH", "1h").unwrap().bars;
        assert!((800..2400).contains(&kept), "{kept} bars kept");
        assert_eq!(j["result"]["items"][0]["bars_new"].as_u64(), Some(kept as u64));
        assert!(h.store.info("lighter", "ETH", "4h").is_none());
        let j = wait(&h, &second);
        assert_eq!((j["state"].as_str(), j["result"]["items"][0]["state"].as_str()), (Some("done"), Some("done")));
        assert!(second_calls.load(Ordering::Relaxed) >= 2 && h.store.info("lighter", "BTC", "1h").unwrap().bars >= 48);
        assert!(live_jobs(&h).is_empty());

        // going on later fetches only what is missing
        let id = start_on(&h, "download", "add", vec![Item { key: key("1h"), span: Some((now - 100 * DAY, now)) }], Box::new(Fake::new())).unwrap();
        let j = wait(&h, &id);
        assert_eq!(j["state"], "done");
        let all = h.store.info("lighter", "ETH", "1h").unwrap();
        assert!(all.bars >= 2400 && all.gaps.is_empty(), "{} bars", all.bars);
        assert!(j["result"]["summary"]["bars_new"].as_u64().unwrap() <= (all.bars - kept) as u64 + 1);
        done(&h);
    }

    #[test]
    fn the_sample_is_brought_up_to_now() {
        let h = host("update");
        let before = h.store.info("lighter", "SOL", "1h").unwrap();
        let f_before = h.store.funding("lighter", "SOL").unwrap().len();
        let o = overview(&h);
        let behind = o["rows"][0]["behind"].as_i64().unwrap();
        assert!(behind > 0);
        let id = start_on(&h, "download", "update", vec![Item { key: sol_key(), span: Some((before.last, now_ms())) }], Box::new(Fake::new())).unwrap();
        let j = wait(&h, &id);
        assert_eq!(j["state"], "done", "{j}");
        let after = h.store.info("lighter", "SOL", "1h").unwrap();
        assert!(after.bars as i64 >= before.bars as i64 + behind && after.gaps.is_empty());
        assert!(h.store.funding("lighter", "SOL").unwrap().len() > f_before, "funding comes with the bars");
        assert_eq!(overview(&h)["rows"][0]["behind"], 0);
        done(&h);
    }

    #[test]
    fn a_plan_says_what_the_venue_cuts() {
        let h = host("plan");
        // Hyperliquid itself keeps 5,000 candles of a timeframe and the archive holds 1h since 26 Feb 2026: ten years
        // of 1h are cut to that, ten years of 1d are not (they are counted from 1 Jan 2023, when the venue opened)
        let reach = data::venues().into_iter().find(|v| v.id() == "hyperliquid").unwrap().reach("1h").unwrap();
        assert!(reach > 5000 * HOUR && reach < 3650 * DAY, "{reach}");
        let p = plan(&h, &json!({ "venue": "hyperliquid", "symbols": ["SOL", "ETH"], "tfs": ["1d", "1h"], "days": 3650 })).unwrap();
        assert_eq!((p["markets"].as_u64(), p["items"].as_array().unwrap().len()), (Some(2), 4));
        assert_eq!((p["items"][0]["tf"].as_str(), p["items"][0]["cut"].as_bool(), p["items"][1]["tf"].as_str(), p["items"][1]["cut"].as_bool()), (Some("1h"), Some(true), Some("1d"), Some(false)));
        let (hours, days) = (p["items"][0]["bars"].as_i64().unwrap(), p["items"][1]["bars"].as_i64().unwrap());
        assert!((reach / HOUR - 1..=reach / HOUR + 1).contains(&hours), "{}", p["items"][0]);
        let open_days = (crate::ctx::now_ms() - pace("hyperliquid").opened) / DAY;
        assert!((open_days..=open_days + 1).contains(&days), "{days} against {open_days}");
        assert_eq!(p["cut"].as_array().unwrap().len(), 1);
        assert_eq!(p["cut"][0]["tf"], "1h");
        assert!((p["cut"][0]["days"].as_f64().unwrap() - reach as f64 / DAY as f64).abs() < 0.01);
        // candles: one call to the archive for every 5,000 older than the venue's own 5,000, then one to the venue;
        // funding: one call for every 20 days
        let calls = |bars: i64, step: i64| ((bars - 5000).max(0) as f64 / 5000.0).ceil() + 1.0 + (bars as f64 * step as f64 / (20 * DAY) as f64).ceil();
        assert!(hours > 5000 && calls(hours, HOUR) >= 2.0 + 14.0, "an archive call is in it: {hours}");
        assert_eq!(p["items"][0]["requests"].as_f64(), Some(calls(hours, HOUR)));
        assert_eq!(p["items"][1]["requests"].as_f64(), Some(calls(days, DAY)));
        assert_eq!(p["requests"].as_f64(), Some(2.0 * (calls(hours, HOUR) + calls(days, DAY))));
        assert!(p["seconds"].as_f64().unwrap() > 32.0, "the weights make it slower than two calls a second: {}", p["seconds"]);
        // inside the venue's own 5,000 nothing is asked of the archive: 200 days of 1h is one call for candles
        let p = plan(&h, &json!({ "venue": "hyperliquid", "symbols": ["SOL"], "tfs": ["1h"], "days": 200 })).unwrap();
        let hours = p["items"][0]["bars"].as_i64().unwrap();
        assert!((4800..=4801).contains(&hours));
        assert_eq!((p["items"][0]["cut"].as_bool(), p["items"][0]["requests"].as_f64()), (Some(false), Some(1.0 + (hours as f64 / 480.0).ceil())));
        // 30 days of 1m: all but the last 5,000 minutes come from the archive, a call every 1.5 s
        let p = plan(&h, &json!({ "venue": "hyperliquid", "symbols": ["SOL"], "tfs": ["1m"], "days": 30 })).unwrap();
        let minutes = p["items"][0]["bars"].as_i64().unwrap();
        assert!((43_200..=43_201).contains(&minutes) && p["items"][0]["cut"] == false, "{}", p["items"][0]);
        assert_eq!(p["items"][0]["requests"].as_f64(), Some(8.0 + 1.0 + 2.0), "8 archive calls, 1 to the venue, 2 for funding");
        assert!(p["seconds"].as_f64().unwrap() >= 8.0 * 1.5 + 0.5 + 2.0 * 0.5);

        // Lighter serves everything; what is on this Mac already is not fetched again: the new bars are the hours since
        // the sample's last bar, a count that grows with the clock (a fixed bound here went red days after a packing)
        let p = plan(&h, &json!({ "venue": "lighter", "symbols": ["SOL"], "tfs": ["1h"], "days": 91 })).unwrap();
        let (bars, held, new) = (p["bars"].as_u64().unwrap(), p["held"].as_u64().unwrap(), p["bars_new"].as_u64().unwrap());
        let (sample, _) = dataset::from_bytes(SAMPLE).unwrap();
        let since = ((crate::ctx::now_ms() - sample.t[sample.n - 1]) / HOUR).min(bars as i64);
        assert!((2184..=2185).contains(&bars) && new == bars - held && (new as i64 - since).abs() <= 1, "{p} ({since} h since the sample)");
        assert_eq!(p["cut"], json!([]));
        let p = plan(&h, &json!({ "venue": "lighter", "symbols": ["ETH"], "tfs": ["1h", "1m"], "all": true })).unwrap();
        assert!(p["free"].as_u64().is_none_or(|b| b > 1 << 20), "{p}");
        assert!(room(std::path::Path::new("/")).is_some() || cfg!(windows));
        assert_eq!((p["open_ended"].as_bool(), p["items"][0]["tf"].as_str(), p["items"][0]["from"].as_i64()), (Some(true), Some("1m"), Some(1_737_072_000_000)));
        let minutes = p["items"][0]["bars_new"].as_u64().unwrap();
        assert_eq!(p["items"][0]["bytes"].as_u64(), Some(minutes * 48 + minutes / 60 * 16), "48 bytes a bar, 16 an hour of funding");
        assert_eq!(p["bytes"].as_u64(), Some(p["items"][0]["bytes"].as_u64().unwrap() + p["items"][1]["bytes"].as_u64().unwrap()));
        // OKX is served from 25 Feb 2022 16:00 UTC, where its funding record is whole: "everything" starts there and
        // is not a cut, ten years asked are cut to it; 300 candles a call, funding in stretches of 60 days
        let p = plan(&h, &json!({ "venue": "okx", "symbols": ["SOL-USDT-SWAP"], "tfs": ["1h"], "all": true })).unwrap();
        assert_eq!((p["venue_name"].as_str(), p["items"][0]["from"].as_i64(), p["items"][0]["cut"].as_bool(), p["cut"].as_array().map(|c| c.len())), (Some("OKX"), Some(1_645_804_800_000), Some(false), Some(0)));
        let hours = p["items"][0]["bars"].as_i64().unwrap();
        assert_eq!(p["items"][0]["requests"].as_f64(), Some((hours as f64 / 300.0).ceil() + (hours as f64 * HOUR as f64 / (60 * DAY) as f64).ceil()));
        let p = plan(&h, &json!({ "venue": "okx", "symbols": ["SOL-USDT-SWAP"], "tfs": ["1m"], "days": 3650 })).unwrap();
        assert_eq!((p["items"][0]["cut"].as_bool(), p["cut"][0]["tf"].as_str(), p["items"][0]["from"].as_i64()), (Some(true), Some("1m"), Some(1_645_804_800_000)));
        let p = plan(&h, &json!({ "venue": "okx", "symbols": ["SOL-USDT-SWAP"], "tfs": ["1m"], "days": 30 })).unwrap();
        assert_eq!((p["items"][0]["cut"].as_bool(), p["items"][0]["requests"].as_f64()), (Some(false), Some(144.0 + 1.0)), "43,200 minutes are 144 calls, and one stretch of funding: {}", p["items"][0]);
        assert!((p["seconds"].as_f64().unwrap() - (144.0 * 0.2 + 0.6)).abs() < 0.5, "{}", p["seconds"]);
        assert!(plan(&h, &json!({ "venue": "lighter", "symbols": ["ETH"], "tfs": ["1h"] })).is_err(), "how far back is not optional");
        assert_eq!(plan(&h, &json!({ "venue": "nope", "symbols": ["ETH"], "tfs": ["1h"], "days": 3 })).unwrap_err().code, "not_found");
        done(&h);
    }

    #[test]
    fn the_time_line_and_the_rows() {
        // 6 Nov 2025 to 11 Dec 2026: quarters from Oct 2025 to Jan 2027
        let a = axis(1_762_416_000_000, 1_796_990_000_000);
        assert_eq!((a["from"].as_i64(), a["to"].as_i64()), (Some(1_759_276_800_000), Some(1_798_761_600_000)));
        assert_eq!(a["ticks"].as_array().unwrap().iter().map(|t| t["label"].as_str().unwrap()).collect::<Vec<_>>(), ["Oct 2025", "Jan 2026", "Apr", "Jul", "Oct"]);
        // Jan 2020 to Dec 2026: years
        let a = axis(1_577_836_800_000, 1_796_990_000_000);
        assert_eq!(a["ticks"].as_array().unwrap().iter().map(|t| t["label"].as_str().unwrap()).collect::<Vec<_>>(), ["2020", "2021", "2022", "2023", "2024", "2025", "2026"]);
        assert_eq!((month_start(month_of(1_796_990_000_000)), month_of(0), month_start(1970 * 12)), (1_796_083_200_000, 1970 * 12, 0));

        let h = host("rows");
        let o = overview(&h);
        let kinds: Vec<&str> = o["rows"].as_array().unwrap().iter().map(|r| r["kind"].as_str().unwrap()).collect();
        // the sample carries its own candles and funding only (#904): no row of other figures
        assert_eq!(kinds, ["candles", "funding"]);
        assert_eq!((o["rows"][0]["bytes"].as_u64(), o["rows"][1]["bytes"].as_u64(), o["rows"][1]["count"].as_u64()), (Some(460_800), Some(153_600), Some(9600)));
        assert_eq!(o["bytes"].as_u64(), Some(460_800 + 153_600));
        assert!(o["folder"].as_str().unwrap().ends_with("data"));
        // deleting the only timeframe takes the funding with it
        let left = remove(&h, &sol()).unwrap();
        assert_eq!(left, json!([]));
        let o = overview(&h);
        assert_eq!((o["rows"].as_array().unwrap().len(), o["bytes"].as_u64()), (0, Some(0)));
        assert_eq!(update(&h, &sol()).unwrap_err().code, "not_found");
        assert_eq!(update(&h, &json!({ "all": true })).unwrap()["jobs"], json!([]));
        done(&h);
    }
}
