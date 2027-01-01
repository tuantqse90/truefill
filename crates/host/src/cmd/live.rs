//! `live.*`: the order book and the public trades of a market as they happen, and recordings of them.
//!
//! A feed starts the first time a screen asks for a market's book and stops a little after the last screen stopped
//! asking, unless the market is being recorded. A recording is what true fill replays: it is written to
//! `tapes/<venue>/<symbol>/<start>.tape` and goes on again when the app starts.
//!
//! A venue that gives its own record of the book (OKX: one file a market a day; Kuru: its book is on the chain)
//! gives a recording of the past too: `live.past` lists the days, `live.fetch` reads the ones asked for into
//! `<day>.day.tape`, the same kind of file, so everything that reads a recording reads them.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use truefill_core::tape::{Book, Event};
use truefill_data::BookDay;
use truefill_live::{Feed, Recorded, State, Sub, Writer};

use crate::ctx::{bad, failed, now_ms, Fail, Host, Res};

/// A feed nobody has asked about for this long is stopped (when it is not recording).
const IDLE_MS: i64 = 45_000;

#[derive(Default)]
pub struct Live {
    feeds: Mutex<HashMap<String, Arc<Feed>>>,
    /// The days a venue publishes of a market's book, as last listed: `(when, days)`.
    listed: Mutex<HashMap<String, (i64, Vec<BookDay>)>>,
    /// The markets that are on and could not be started, since when and why ([`look`]).
    stuck: Mutex<HashMap<String, Stuck>>,
}

#[derive(Clone, Debug, Default)]
struct Stuck { since: i64, why: String, tries: u32, told: bool }

/// How often the markets that are on are looked at.
const LOOK_MS: u64 = 60_000;
/// Less room than this, and no recording is started: the first block would be the last.
const ROOM: u64 = 20_000_000;

/// A market without its timeframe: the book is the same on every timeframe.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mk {
    pub venue: String,
    pub symbol: String,
}

impl Mk {
    fn id(&self) -> String { format!("{}/{}", self.venue, self.symbol) }
    /// The folder of this market's recordings. A symbol can hold characters a folder can not (`xyz:XYZ100`).
    fn dir(&self, h: &Host) -> PathBuf {
        let safe: String = self.symbol.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
        h.cfg.root.join("tapes").join(&self.venue).join(safe)
    }
}

pub fn call(h: &Arc<Host>, verb: &str, a: &Value) -> Res {
    match verb {
        "book" => book(h, a),
        "record" => record(h, a),
        "recordings" => Ok(json!({ "list": recordings(h, a)? })),
        "status" => Ok(status(h)),
        "ind" => ind(h, a),
        "remove" => remove(h, a),
        "past" => past(h, a),
        "fetch" => fetch(h, a),
        _ => super::unknown("live", verb),
    }
}

/// The market a verb is about. An order book has no timeframe: `{venue, symbol}` is a whole answer here, and with no
/// market at all it is the chart's.
pub(super) fn mk(h: &Host, a: &Value) -> Result<Mk, Fail> {
    if let (Some(venue), Some(symbol)) = (a["market"]["venue"].as_str(), a["market"]["symbol"].as_str()) {
        // the venue becomes a folder name: only a venue this app knows
        if venue == super::import::VENUE { return Err(bad("A market that came from a file has no order book: true fill needs a venue's.")); }
        if symbol.is_empty() || truefill_data::venue(venue).is_none() { return Err(bad("market is {venue, symbol}, on a venue this app reads")); }
        return Ok(Mk { venue: venue.to_string(), symbol: symbol.to_string() });
    }
    let k = h.key(a)?;
    Ok(Mk { venue: k.venue, symbol: k.symbol })
}

/// What to subscribe to. Lighter names its streams by the market's number, and OKX counts in contracts whose size
/// differs by market: each takes a call the first time.
fn sub(m: &Mk) -> Result<Sub, Fail> {
    match m.venue.as_str() {
        "lighter" => truefill_data::Lighter::new().market_id(&m.symbol).map(|market_id| Sub::Lighter { market_id }).map_err(Fail::from),
        "hyperliquid" => Ok(Sub::Hyperliquid { coin: m.symbol.clone() }),
        "binance" => Ok(Sub::Binance { symbol: m.symbol.clone() }),
        "okx" => truefill_data::Okx::new().contract(&m.symbol).map(|contract| Sub::Okx { inst: m.symbol.clone(), contract }).map_err(Fail::from),
        "kuru" => Ok(Sub::Kuru { symbol: m.symbol.clone() }),
        v if v == super::import::VENUE => Err(bad("A market that came from a file has no order book.")),
        v => Err(bad(format!("there is no venue {v}"))),
    }
}

/// The feed of a market, started when it is not running. Feeds nobody watches are stopped on the way (a feed a
/// paper quote bot reads, `quote.rs`, is watched).
pub(super) fn feed(h: &Arc<Host>, m: &Mk) -> Result<Arc<Feed>, Fail> {
    let live = h.state::<Live>();
    {
        let mut feeds = live.feeds.lock().unwrap();
        feeds.retain(|id, f| {
            let keep = *id == m.id() || f.recording().is_some() || f.tapped() || f.idle_ms() < IDLE_MS;
            if !keep { f.stop(); }
            keep && !f.stopped()
        });
        if let Some(f) = feeds.get(&m.id()) { return Ok(f.clone()); }
    }
    // the venue call (Lighter's list, OKX's contracts) happens outside the lock
    let s = sub(m)?;
    let mut feeds = live.feeds.lock().unwrap();
    Ok(feeds.entry(m.id()).or_insert_with(|| match &s {
        // Kuru has no stream: its book is followed on the chain's finalized blocks, about once a second
        Sub::Kuru { symbol } => {
            let symbol = symbol.clone();
            Feed::follow(s, Box::new(move |hand, stop| truefill_data::Kuru::new().follow(&symbol, hand, stop).map_err(|e| e.to_string())))
        }
        _ => Feed::start(s),
    }).clone())
}

/// One side of the book for the screen: price, size, the running total from the best price out, and that total as
/// a share of the deeper side's (the width of the bar behind the row).
fn side(levels: &[(f64, f64)], most: f64) -> Vec<Value> {
    let mut sum = 0.0;
    levels.iter().map(|&(p, s)| { sum += s; json!({ "price": p, "size": s, "total": sum, "part": if most > 0.0 { sum / most } else { 0.0 } }) }).collect()
}

fn book(h: &Arc<Host>, a: &Value) -> Res {
    let m = mk(h, a)?;
    let levels = a["levels"].as_u64().unwrap_or(9).clamp(1, 200) as usize;
    let trades = a["trades"].as_u64().unwrap_or(30).min(400) as usize;
    let f = feed(h, &m)?;
    let s = f.snapshot(levels, trades);
    let total = |v: &[(f64, f64)]| v.iter().map(|x| x.1).sum::<f64>();
    let most = total(&s.bids).max(total(&s.asks));
    Ok(json!({
        "venue": m.venue, "symbol": m.symbol, "state": s.state, "why": s.why, "t": s.t, "heard": s.heard, "now": now_ms(),
        "bids": side(&s.bids, most), "asks": side(&s.asks, most),
        "mid": s.mid, "spread": s.spread, "spread_pct": match (s.spread, s.mid) { (Some(x), Some(m)) if m > 0.0 => Some(x / m), _ => None },
        "trades": s.trades.iter().map(|t| json!({ "t": t.t, "price": t.price, "size": t.size, "side": t.side, "usd": t.price * t.size })).collect::<Vec<_>>(),
        "events": s.events, "recording": s.recording,
    }))
}

// ---- recordings

fn on_list(h: &Host) -> Vec<Mk> { h.read::<Vec<Mk>>("recording.json").unwrap_or_default() }

/// Turn the recording of a market on or off. On stays on across restarts until it is turned off.
fn record(h: &Arc<Host>, a: &Value) -> Res {
    let m = mk(h, a)?;
    let on = a["on"].as_bool().ok_or_else(|| bad("say on: true or false"))?;
    let mut list = on_list(h);
    list.retain(|x| *x != m);
    if on {
        start_recording(h, &m)?;
        list.push(m.clone());
    }
    // off the list first: [`look`] starts what is on the list, and must not start this one again behind the stop
    h.write("recording.json", &list)?;
    if !on { if let Some(f) = h.state::<Live>().feeds.lock().unwrap().get(&m.id()) { f.stop_recording(); } }
    Ok(json!({ "venue": m.venue, "symbol": m.symbol, "on": on, "list": recordings(h, a)? }))
}

/// The file is not there any more, or the disk's own reason why it still is.
fn gone(p: &Path) -> std::io::Result<()> { match std::fs::remove_file(p) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e), _ => Ok(()) } }

/// `live.remove {market}`: stop recording a market and delete what was recorded of it. With `days: [t]` only those
/// days read from the venue's files go, and the recording is left as it is.
fn remove(h: &Arc<Host>, a: &Value) -> Res {
    let m = mk(h, a)?;
    if let Some(days) = a["days"].as_array() {
        for d in days.iter().filter_map(|d| d.as_i64()).filter(|d| d.rem_euclid(DAY_MS) == 0) {
            gone(&day_file(h, &m, d))?;
        }
        h.emit("data", json!({ "market": { "venue": m.venue, "symbol": m.symbol }, "state": "removed" }));
        return Ok(json!({ "venue": m.venue, "symbol": m.symbol, "removed": true, "list": recordings(h, a)? }));
    }
    let mut list = on_list(h);
    list.retain(|x| *x != m);
    h.write("recording.json", &list)?;
    if let Some(f) = h.state::<Live>().feeds.lock().unwrap().get(&m.id()) { f.stop_recording(); }
    let dir = m.dir(h);
    // only ever a folder of recordings: it must sit under `tapes/` and hold nothing but recordings and the name file
    if dir.starts_with(h.cfg.root.join("tapes")) && dir.is_dir() {
        for e in std::fs::read_dir(&dir)?.flatten() {
            let p = e.path();
if p.extension().is_some_and(|x| x == "tape" || x == "part") || p.file_name().is_some_and(|x| x == "market" || x == MENDED || x == ORDERED) { std::fs::remove_file(&p)?; }
        }
        let _ = std::fs::remove_dir(&dir);
    }
    h.emit("data", json!({ "market": { "venue": m.venue, "symbol": m.symbol }, "state": "removed" }));
    Ok(json!({ "venue": m.venue, "symbol": m.symbol, "removed": true }))
}

fn start_recording(h: &Arc<Host>, m: &Mk) -> Result<(), Fail> {
    let f = feed(h, m)?;
    if f.recording().is_some() { return Ok(()); }
    if disk_free(&m.dir(h)).is_some_and(|free| free < ROOM) { return Err(Fail::new("io", "The disk is full.")); }
    name_dir(h, m);
    let path = m.dir(h).join(format!("{}.tape", now_ms()));
    if m.venue == "kuru" { note(&path, MENDED)?; }
    if m.venue == "lighter" { note(&path, ORDERED)?; }
    f.record(&path).map_err(|e| {
        // a file of this very moment, with nothing in it
        let _ = std::fs::remove_file(&path);
        Fail::new("io", truefill_live::unwritten(&e))
    })
}

/// One look at every market that is on: one that is not written is started again, so that a venue out of reach at
/// the start of the app, or a disk that was full for an hour, costs that hour and not every day after it. Until it
/// runs the screens say since when and why, and the bell says it once, at the second try. `start` is
/// [`start_recording`]; a test gives its own.
fn look(h: &Arc<Host>, start: &dyn Fn(&Mk) -> Result<(), Fail>) {
    let live = h.state::<Live>();
    let list = on_list(h);
    live.stuck.lock().unwrap().retain(|id, _| list.iter().any(|m| m.id() == *id));
    for m in list {
        let id = m.id();
        let f = live.feeds.lock().unwrap().get(&id).cloned();
        if f.as_ref().is_some_and(|f| f.recording().is_some() && !f.stopped()) {
            // it has been written since the look before: that is over
            let was = live.stuck.lock().unwrap().remove(&id);
            if let Some(s) = was.filter(|s| s.told) { super::tell::recorded_again(h, &m.venue, &m.symbol, s.since); }
            continue;
        }
        let lost = f.and_then(|f| f.lost());
        let tried = start(&m);
        if tried.is_ok() && !on_list(h).contains(&m) {
            // turned off while the venue was asked
            if let Some(f) = live.feeds.lock().unwrap().get(&id) { f.stop_recording(); }
            continue;
        }
        let told = {
            let mut g = live.stuck.lock().unwrap();
            if tried.is_ok() && lost.is_none() && !g.contains_key(&id) { continue; }
            let s = g.entry(id).or_insert_with(|| Stuck { since: lost.as_ref().map_or_else(now_ms, |x| x.0), ..Stuck::default() });
            if let Some(why) = tried.err().map(|e| e.message).or(lost.map(|x| x.1)) { s.why = why; }
            s.tries += 1;
            if s.tries != 2 || s.told { continue; }
            s.told = true;
            s.clone()
        };
        super::tell::not_recorded(h, &m.venue, &m.symbol, told.since, &told.why);
    }
}

/// The markets being recorded, `(venue, symbol, up)`: `up` is false while the line to the venue is down, which is
/// when nothing is written (`tell.rs` watches it).
pub fn lines(h: &Host) -> Vec<(String, String, bool)> {
    h.state::<Live>().feeds.lock().unwrap().iter().filter(|(_, f)| f.recording().is_some() && !f.stopped()).filter_map(|(id, f)| {
        let (v, s) = id.split_once('/')?;
        Some((v.to_string(), s.to_string(), !matches!(f.peek(0, 0).state, State::Connecting | State::Offline)))
    }).collect()
}

/// Recordings that were on when the app closed go on again. Called once at start, off the main thread: a venue
/// that does not answer must not hold the window.
pub fn resume(h: &Arc<Host>) {
    let list = on_list(h);
    let kuru = h.cfg.root.join("tapes").join("kuru");
    let old: Vec<PathBuf> = names(&kuru).into_iter().map(|s| kuru.join(s)).collect();
    let h = h.clone();
    let _ = std::thread::Builder::new().name("truefill-record".into()).spawn(move || {
        if !list.is_empty() { look(&h, &|m| start_recording(&h, m)); }
        for d in old { mend(&d); }
        if cfg!(test) { return; } // the unit tests look themselves
        loop {
            std::thread::sleep(Duration::from_millis(LOOK_MS));
            look(&h, &|m| start_recording(&h, m));
        }
    });
}

/// The recording files of one market (or of all of them), oldest first, with what each holds.
fn files(h: &Host, only: Option<&Mk>) -> Vec<(Mk, PathBuf, Recorded)> {
    let mut out = Vec::new();
    let root = h.cfg.root.join("tapes");
    let venues: Vec<String> = match only { Some(m) => vec![m.venue.clone()], None => names(&root) };
    for v in venues {
        let dirs: Vec<PathBuf> = match only { Some(m) => vec![m.dir(h)], None => names(&root.join(&v)).into_iter().map(|s| root.join(&v).join(s)).collect() };
        for d in dirs {
            // the symbol as the venue writes it is in the folder's `market` file; the folder name is only a safe form of it
            let symbol = std::fs::read_to_string(d.join("market")).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
                .or_else(|| only.map(|m| m.symbol.clone())).unwrap_or_else(|| d.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
            let mut tapes: Vec<PathBuf> = std::fs::read_dir(&d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "tape")).collect();
            tapes.sort();
            for p in tapes {
                if let Ok(r) = truefill_live::info(&p) { if r.events > 0 { out.push((Mk { venue: v.clone(), symbol: symbol.clone() }, p, r)); } }
            }
        }
    }
    out
}

fn names(dir: &std::path::Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

/// Since when and why a market that is on is not written: `{since, why}`, or `None` while it is.
fn stuck(live: &Live, m: &Mk) -> Option<Value> {
    let f = live.feeds.lock().unwrap().get(&m.id()).cloned();
    if f.as_ref().is_some_and(|f| f.recording().is_some()) { return None; }
    let known = live.stuck.lock().unwrap().get(&m.id()).map(|s| (s.since, s.why.clone()));
    known.or_else(|| f.and_then(|f| f.lost())).map(|(since, why)| json!({ "since": since, "why": why }))
}

/// `live.recordings {market?: {venue, symbol}, all?: true}`: one row per market with its stretches.
pub fn recordings(h: &Host, a: &Value) -> Result<Vec<Value>, Fail> {
    let only = if a["all"].as_bool() == Some(true) { None } else { Some(mk(h, a)?) };
    let on = on_list(h);
    let live = h.state::<Live>();
    let mut by: Vec<(Mk, Vec<Value>, u64, u64)> = Vec::new();
    for (m, p, r) in files(h, only.as_ref()) {
let name = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        // where a stretch comes from: recorded here as it happened, or a day read from the venue's own files
        let row = json!({ "from": r.from, "to": r.to, "events": r.events, "bytes": r.bytes, "kind": if name.ends_with(DAY_TAPE) { "venue" } else { "live" }, "file": name });
        match by.iter_mut().find(|x| x.0 == m) { Some(x) => { x.1.push(row); x.2 += r.events; x.3 += r.bytes; } None => by.push((m, vec![row], r.events, r.bytes)) }
    }
    // a market that is on but has nothing on disk yet still shows
    for m in on.iter().filter(|m| only.as_ref().is_none_or(|o| o == *m)) { if !by.iter().any(|x| x.0 == *m) { by.push((m.clone(), Vec::new(), 0, 0)); } }
    if let Some(m) = &only { if by.is_empty() { by.push((m.clone(), Vec::new(), 0, 0)); } }
    Ok(by.into_iter().map(|(m, parts, events, bytes)| {
        let f = live.feeds.lock().unwrap().get(&m.id()).cloned();
        let state = f.as_ref().filter(|f| f.recording().is_some()).map(|f| f.peek(0, 0).state);
        // on and not written: since when and why, for the screens to say instead of "Recording"
        let stuck = if on.contains(&m) { stuck(live.as_ref(), &m) } else { None };
        json!({
            "venue": m.venue, "symbol": m.symbol, "on": on.contains(&m), "state": state, "stuck": stuck,
            "from": parts.first().map(|p| p["from"].clone()), "to": parts.last().map(|p| p["to"].clone()),
            "events": events, "bytes": bytes, "parts": parts,
        })
    }).collect())
}

/// Every feed that is running: the footer's dots and the "recording" mark read this.
fn status(h: &Arc<Host>) -> Value {
    let live = h.state::<Live>();
    let feeds = live.feeds.lock().unwrap();
    let mut list: Vec<Value> = feeds.iter().map(|(id, f)| {
        let s = f.peek(0, 0);
        let (venue, symbol) = id.split_once('/').unwrap_or((id, ""));
        json!({ "venue": venue, "symbol": symbol, "state": s.state, "why": s.why, "heard": s.heard, "events": s.events, "recording": s.recording })
    }).collect();
    list.sort_by(|a, b| a["venue"].as_str().cmp(&b["venue"].as_str()).then(a["symbol"].as_str().cmp(&b["symbol"].as_str())));
    json!({ "feeds": list, "recording": on_list(h) })
}

/// The recorded events of a market between two times, in order, for true fill. Files are read oldest first; each
/// begins with a whole book, so a hole between two files does not carry a stale book across.
/// A stretch that is empty because its file can not be read says so.
pub fn events(h: &Host, m: &Mk, from: i64, to: i64) -> Result<Vec<Event>, Fail> {
    let mut src = source(h, m);
    let ev = src.events(from, to);
    match src.unread().first() { Some(f) if ev.is_empty() => Err(failed(format!("This version can't read this recording: {f}. A newer Truefill may have made it, or the file is damaged."))), _ => Ok(ev) }
}

/// The recordings of one market, opened once: what a long check reads a stretch at a time.
pub struct Source {
    /// Each with what its headers say it holds. No reader: a file that would not open, or an old Kuru one that could not be put right.
    files: Vec<(String, Recorded, Option<truefill_live::Reader>)>,
    /// The files whose trades of one moment stand newest first ([`ORDERED`]).
    newest_first: HashSet<String>,
    /// Files of which a stretch was asked that could not be read: damaged there, or made by a newer Truefill whose events this one does not know.
    unread: std::collections::BTreeSet<String>,
    /// The last stretch could not be read: whoever reads on still has the book from before it.
    lost: bool,
}

pub fn source(h: &Host, m: &Mk) -> Source {
    // a file that could not be put right prices nothing: better no recording than a wrong book
    let right = (m.venue == "kuru").then(|| mend(&m.dir(h)));
    let ordered = named(&m.dir(h), ORDERED);
    let mut newest_first = HashSet::new();
    let files = files(h, Some(m)).into_iter().map(|(_, p, r)| {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let reader = if right.as_ref().is_none_or(|x| x.contains(&name)) { truefill_live::Reader::open(&p).ok() } else { None };
        if m.venue == "lighter" && !ordered.contains(&name) { newest_first.insert(name.clone()); }
        (name, reader.as_ref().map_or(r, |x| x.info().clone()), reader)
    }).collect();
    Source { files, newest_first, unread: Default::default(), lost: false }
}

impl Source {
    /// The events of `[from, to]`, from the last whole book at or before `from` on.
    pub fn events(&mut self, from: i64, to: i64) -> Vec<Event> {
        let (mut out, mut lost) = (Vec::new(), false);
        for (name, r, f) in &mut self.files {
            if r.events == 0 || r.from > to || r.to < from - HELD_BACK_MS { continue; }
            match f.as_mut().map(|f| f.read(from, to)) {
                Some(Ok(ev)) if ev.last().is_some_and(|e| e.t() < from) => {}
                Some(Ok(mut ev)) => {
                    if self.newest_first.contains(name) { oldest_first(&mut ev); }
                    join(&mut out, ev)
                }
                // one that by its headers ended before the stretch is not blamed for it
                _ if r.to < from => {}
                _ => { self.unread.insert(name.clone()); lost = true; }
            }
        }
        // a reader that goes on page by page skips what it was handed before, the whole book at the front too: after a stretch that was lost
        // it gets the book as it stands at the first new event (also one with an empty side), else it would go on with the one from before the loss
        let cut = if self.lost || lost { out.partition_point(|e| e.t() <= from) } else { out.len() };
        if cut < out.len() {
            if cut > 0 {
                let mut book = Book::default();
                for e in &out[..cut] { book.apply(e); }
                out.insert(cut, Event::Book { t: out[cut].t(), bids: book.bids(usize::MAX), asks: book.asks(usize::MAX) });
            }
            self.lost = false;
        }
        self.lost |= lost;
        out
    }

    /// The names of the files that could not be read so far.
    pub fn unread(&self) -> Vec<String> { self.unread.iter().cloned().collect() }
}

/// A file's end as its headers give it can be this much before its real end (a file that was cut is known up to
/// the start of its last block): a file is only left unread when it ends well before the stretch asked for.
const HELD_BACK_MS: i64 = 600_000;

/// Adds the events of a later file to what earlier files gave. Files rarely overlap; a day read from the venue's
/// files and a recording made here during the same hours do. The later file then goes on from where the earlier
/// one ends: its events up to that time become the whole book they add up to, so time never goes back and no
/// trade is counted twice.
fn join(out: &mut Vec<Event>, ev: Vec<Event>) {
    let Some(end) = out.last().map(|e| e.t()) else { *out = ev; return };
    if ev.first().is_none_or(|e| e.t() > end) { out.extend(ev); return; }
    let cut = ev.partition_point(|e| e.t() <= end);
    if cut == ev.len() { return; }
    let mut book = Book::default();
    for e in &ev[..cut] { book.apply(e); }
    if !book.is_empty() { out.push(Event::Book { t: end, bids: book.bids(usize::MAX), asks: book.asks(usize::MAX) }); }
    out.extend_from_slice(&ev[cut..]);
}

/// Lighter lists the trades of one moment newest first, and up to 0.1.7 a recording holds them so: the trades of a taker that went
/// through a price came out backwards, and a quote was filled by coins that others ahead of it had taken. Turned around as it is read.
fn oldest_first(ev: &mut [Event]) {
    let at = |e: &Event| match e { Event::Trade { t, .. } => Some(*t), _ => None };
    for run in ev.chunk_by_mut(|a, b| at(a).is_some() && at(a) == at(b)) { run.reverse(); }
}

/// The recordings of a Lighter market whose trades stand in the order they happened, by file name, a line each: those made since 0.1.8.
const ORDERED: &str = "order";

/// Write the market's name beside its recordings (the folder name is a safe form of the symbol, not the symbol).
fn name_dir(h: &Host, m: &Mk) {
    let d = m.dir(h);
    if std::fs::create_dir_all(&d).is_ok() && !d.join("market").exists() { let _ = std::fs::write(d.join("market"), &m.symbol); }
}

// ---- Kuru recordings made before 0.1.4

/// The recordings of a Kuru market whose minute books are right, by file name, a line each. This version writes the
/// name of every file it makes; a file that is not named here is older.
const MENDED: &str = "minutes";

fn named(dir: &Path, mark: &str) -> HashSet<String> { std::fs::read_to_string(dir.join(mark)).unwrap_or_default().lines().map(str::to_string).collect() }

fn note(path: &Path, mark: &str) -> std::io::Result<()> {
    use std::io::Write;
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else { return Ok(()) };
    std::fs::OpenOptions::new().create(true).append(true).open(dir.join(mark))?.write_all(format!("{}\n", name.to_string_lossy()).as_bytes())
}

fn tapes_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "tape")).collect();
    v.sort();
    v
}

/// Up to 0.1.3 the whole book that a Kuru recording holds at every minute mark already had the next change of the
/// book in it, also when that came much later: an order sent on the minute met a book of the future. Every change
/// is in the file on its own too, so the right book of a minute is the one that everything before it adds up to:
/// nothing is read from the chain again. Each older file is put right once, in the background after the start or
/// when a recording of its market is used. Gives the names of the files that are right: one that could not be
/// written or read stays as it was, prices nothing, and is tried again the next time.
fn mend(dir: &Path) -> HashSet<String> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    // the files first, then the names: a recording that starts between the two is named before it is there
    let tapes = tapes_in(dir);
    let known = named(dir, MENDED);
    let mut all = known.clone();
    for p in tapes {
        let name = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        if !known.contains(&name) && mend_tape(&p).and_then(|_| note(&p, MENDED)).is_ok() { all.insert(name); }
    }
    all
}

/// The file is written anew beside its place, read back, and only then moved there.
fn mend_tape(path: &Path) -> std::io::Result<()> {
    let part = path.with_extension("tape.part");
    let made = mended_copy(path, &part);
    if let Err(e) = made.and_then(|_| std::fs::rename(&part, path)) { let _ = std::fs::remove_file(&part); return Err(e); }
    Ok(())
}

fn mended_copy(path: &Path, part: &Path) -> std::io::Result<()> {
    // what a quit left half written is no start
    if part.exists() { std::fs::remove_file(part)?; }
    let mut w = Writer::open(part)?.blocks_of(1 << 16);
    let (mut book, mut whole, mut last, mut n) = (Book::default(), false, None::<i64>, 0u64);
    truefill_live::Reader::open(path)?.each(&mut |e| {
        let t = e.t();
        // a book after a hole, or off the minute, is one the chain gave when the market was followed anew: it stays
        let e = match e {
            Event::Book { .. } if whole && t.rem_euclid(60_000) == 0 && last.is_some_and(|l| t - l <= 65_000) => Event::Book { t, bids: book.bids(usize::MAX), asks: book.asks(usize::MAX) },
            e => e,
        };
        book.apply(&e);
        whole |= matches!(e, Event::Book { .. });
        (last, n) = (Some(t), n + 1);
        w.push(e)
    })?;
    w.finish()?;
    std::fs::File::open(part)?.sync_all()?;
    let mut back = 0u64;
    truefill_live::Reader::open(part)?.each(&mut |_| { back += 1; Ok(()) })?;
    if back != n { return Err(std::io::Error::other("the recording did not read back whole")); }
    Ok(())
}

// ---- the venue's own record of its order book

const DAY_MS: i64 = 86_400_000;
/// A day read from the venue's files is `<start of the day ms>.day.tape`: it sorts with the recordings made here
/// (which are `<start ms>.tape`) and is known by its name.
const DAY_TAPE: &str = ".day.tape";
/// How far back the list of days goes, and how long a list is believed.
const PAST_DAYS: i64 = 28;
const PAST_LIST_MS: i64 = 10 * 60 * 1000;
/// The most days one call may ask for.
const PAST_MOST: usize = 31;
/// What a day takes on this Mac from the size the venue serves for it, until a day of the market is here to measure
/// it. OKX: a whole book is written every minute whatever the day held, so a day keeps about 5.8 MB, plus about half
/// of its file. Measured on 17 Dec 2026 (MiB served, then kept): SUSHI 4.1, 8.3 · ATOM 5.2, 7.6 · AVAX 33, 24 ·
/// LINK 69, 38 · SOL 134, 63 · BTC 526, 345; this is within a fifth of each, a share alone was 3.1 for ATOM. Kuru:
/// what is served is JSON from the chain, about ten times what is kept.
fn past_keeps(venue: &str, bytes: u64) -> u64 {
    if venue == "kuru" { bytes / 10 } else { 5_800_000 + bytes / 100 * 52 }
}

/// Seconds a download of days is expected to take (only the estimate under the Download button uses it). OKX: 5 MB of
/// its file a second (a day of SOL: 29 s on a home line, most of it unpacking). Kuru: about 150 calls a day whatever
/// the day held, and the logs on top (MON, 17 Dec 2026: a quiet day listed at 33 MB took 86 s, a busy one in
/// November listed at 1,024 MB took 154 s).
const KURU_DAY_S: f64 = 84.0;
const KURU_RATE: f64 = 14_600_000.0;
fn past_seconds(venue: &str, days: usize, bytes: u64) -> f64 {
    if venue == "kuru" { days as f64 * KURU_DAY_S + bytes as f64 / KURU_RATE } else { bytes as f64 / 5_000_000.0 }
}

/// Whether a venue gives its own record of the order book.
pub fn publishes(venue: &str) -> bool { truefill_data::publishes_book(venue) }

/// Where a venue's past days come from: `files` it publishes, or the `chain` its book lives on.
pub fn past_from(venue: &str) -> Option<&'static str> {
    match venue { "okx" => Some("files"), "kuru" => Some("chain"), _ => None }
}

/// Whether a market's book can be recorded here as it happens: every venue's can (Kuru's since 18 Dec 2026, followed
/// on the chain). A venue that can not = false here, and the screens hide Record for it.
pub fn records(_venue: &str) -> bool { true }

fn day_file(h: &Host, m: &Mk, day: i64) -> PathBuf { m.dir(h).join(format!("{day}{DAY_TAPE}")) }

/// The days of a market's book that are on this Mac from the venue's files, with their size.
fn days_held(h: &Host, m: &Mk) -> HashMap<i64, u64> {
    std::fs::read_dir(m.dir(h)).into_iter().flatten().flatten().filter_map(|e| {
        let name = e.file_name().to_string_lossy().into_owned();
        let day = name.strip_suffix(DAY_TAPE)?.parse::<i64>().ok()?;
        Some((day, e.metadata().ok()?.len()))
    }).collect()
}

/// Whether a venue's days go back further than the newest list: OKX keeps its files for years. Kuru's come from the
/// chain, and how far back its public node answers is not known.
fn goes_back(venue: &str) -> bool { venue == "okx" }

/// The day an older list ends on, `None` for the newest one.
fn older(venue: &str, until: Option<i64>, now: i64) -> Option<i64> {
    until.filter(|t| goes_back(venue) && t.rem_euclid(DAY_MS) == 0 && *t <= now - (PAST_DAYS + 1) * DAY_MS)
}

/// The days the venue publishes for a market (asked again when the list is older than ten minutes): the newest ones,
/// or the 28 that end on `until`.
fn days_listed(h: &Arc<Host>, m: &Mk, fresh: bool, until: Option<i64>) -> Result<Vec<BookDay>, Fail> {
    if !publishes(&m.venue) { return Ok(Vec::new()); }
    let live = h.state::<Live>();
    let now = now_ms();
    let until = older(&m.venue, until, now);
    let id = match until { Some(t) => format!("{} until {t}", m.id()), None => m.id() };
    if !fresh { if let Some((at, days)) = live.listed.lock().unwrap().get(&id) { if now - at < PAST_LIST_MS { return Ok(days.clone()); } } }
    let (from, to) = match until { Some(t) => (t - (PAST_DAYS - 1) * DAY_MS, t), None => (now - PAST_DAYS * DAY_MS, now) };
    let days = truefill_data::book_days(&m.venue, &m.symbol, from, to)?;
    live.listed.lock().unwrap().insert(id, (now, days.clone()));
    Ok(days)
}

/// The lists that hold the days asked for (oldest first), as the day each ends on: the newest, then older ones.
fn lists_of(venue: &str, asked: &[i64], now: i64) -> Vec<Option<i64>> {
    let (mut out, mut left) = (Vec::new(), asked.to_vec());
    while let Some(last) = left.pop() {
        let until = older(venue, Some(last), now);
        let first = until.map_or(now - (PAST_DAYS + 1) * DAY_MS, |t| t - PAST_DAYS * DAY_MS);
        left.retain(|d| *d <= first);
        out.push(until);
    }
    out
}

/// What the disk under `at` has free, in bytes. `None` when it does not say (and on Windows, where it is not asked).
pub(super) fn disk_free(at: &std::path::Path) -> Option<u64> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let at = at.ancestors().find(|p| p.exists())?;
        let c = std::ffi::CString::new(at.as_os_str().as_bytes()).ok()?;
        let mut s = std::mem::MaybeUninit::<libc::statvfs>::uninit();
        // SAFETY: `c` ends in a zero byte and `s` is as large as the call writes; it is read only when the call said 0
        let s = unsafe { if libc::statvfs(c.as_ptr(), s.as_mut_ptr()) != 0 { return None; } s.assume_init() };
        #[allow(clippy::unnecessary_cast)] // the widths differ between macOS and Linux
        Some(s.f_bavail as u64 * s.f_frsize as u64)
    }
    #[cfg(not(unix))]
    { let _ = at; None }
}

/// Left alone on the disk by a download of days: a Mac without room is slow long before it is full.
const DISK_REST: u64 = 2_000_000_000;

/// Why days that take `keeps` do not fit beside what must stay free, or nothing.
fn no_room(keeps: u64, free: Option<u64>) -> Option<String> {
    let gb = |b: u64| if b < 950_000_000 { format!("{} MB", (b as f64 / 1e6).round()) } else { format!("{:.1} GB", b as f64 / 1e9) };
    let free = free.filter(|f| keeps.saturating_add(DISK_REST) > *f)?;
    Some(format!("These days take about {} here and {} is free. 2 GB is left alone. Pick fewer days, or make room.", gb(keeps), gb(free)))
}

/// The day starts named in `args.days`, oldest first, each once.
fn days_asked(a: &Value) -> Vec<i64> {
    let mut v: Vec<i64> = a["days"].as_array().into_iter().flatten().filter_map(|d| d.as_i64()).filter(|d| d.rem_euclid(DAY_MS) == 0).collect();
    v.sort();
    v.dedup();
    v
}

fn past_job(h: &Host, m: &Mk) -> Option<Value> {
    h.jobs.list(Some("past")).as_array().into_iter().flatten().find(|j| j["state"] == "running" && j["about"]["market"]["venue"] == m.venue.as_str() && j["about"]["market"]["symbol"] == m.symbol.as_str()).map(|j| j["id"].clone())
}

/// The bot's newest saved test on a market, as far as days go: the stretch it ran on, and when each trade opened and closed.
#[derive(Deserialize)]
struct Tested { t0: i64, t1: i64, all: TestedAll }
#[derive(Deserialize)]
struct TestedAll { trades: Vec<Span> }
#[derive(Deserialize)]
struct Span { t_in: i64, t_out: i64 }

impl Tested {
    /// The one of `args.file` on `args.market`, its timeframe included. `None` when that bot has no saved test there.
    fn read(h: &Host, a: &Value) -> Option<Tested> {
        let (file, m) = (a["file"].as_str()?, &a["market"]);
        let line = super::test::lines(h).into_iter().find(|t| t["file"] == file && ["venue", "symbol", "tf"].iter().all(|k| t["market"][*k] == m[*k]))?;
        h.read(&format!("tests/{}.json", line["id"].as_str()?))
    }

    /// How many trades opened on a day; `None` for a day the test did not run on, which is not the same as none.
    fn on(&self, day: i64) -> Option<usize> {
        (day + DAY_MS > self.t0 && day <= self.t1).then(|| self.all.trades.iter().filter(|t| t.t_in.div_euclid(DAY_MS) * DAY_MS == day).count())
    }

    /// How many trades true fill can price when it has these days: every day from the opening to the close is there. A
    /// venue's day begins a moment after midnight, so a trade opened at 00:00 needs the day before as well.
    fn inside(&self, has: impl Fn(i64) -> bool) -> usize {
        self.all.trades.iter().filter(|t| ((t.t_in - 1).div_euclid(DAY_MS)..=t.t_out.div_euclid(DAY_MS)).all(|d| has(d * DAY_MS))).count()
    }
}

/// `live.past {market, days?: [t], again?, refresh?, until?: t, file?}`: the days of order book the venue itself publishes for a
/// market (`until` = the 28 days that end on that one, where the venue `goes_back`), newest first, each with the size of its file, what it takes on this Mac and whether it is here already; and
/// what the days named in `days` add up to, with what the disk has `free` (days that are here count only with `again`). A venue that publishes none answers `can: false`.
/// With `file` (a bot) each day has `trades`, how many of its newest saved test on this market opened then, and the plan
/// has `trades`, how many more of them can be priced with those days than without. Both null when there is no such test.
fn past(h: &Arc<Host>, a: &Value) -> Res {
    let m = mk(h, a)?;
    if !publishes(&m.venue) { return Ok(json!({ "can": false, "venue": m.venue, "symbol": m.symbol, "days": [] })); }
    let listed = days_listed(h, &m, a["refresh"].as_bool() == Some(true), a["until"].as_i64())?;
    let held = days_held(h, &m);
    // what the days of this market that are here took of their files, when any is
    let (kept, served) = listed.iter().filter_map(|d| held.get(&d.day).map(|b| (*b, d.bytes))).fold((0u64, 0u64), |a, x| (a.0 + x.0, a.1 + x.1));
    let share = (served > 0).then(|| kept as f64 / served as f64);
    let keeps = |d: &BookDay| held.get(&d.day).copied().unwrap_or_else(|| share.map_or_else(|| past_keeps(&m.venue, d.bytes), |s| (d.bytes as f64 * s) as u64));
    let asked = days_asked(a);
    let again = a["again"].as_bool() == Some(true);
    let picked: Vec<&BookDay> = listed.iter().filter(|d| asked.contains(&d.day) && (again || !held.contains_key(&d.day))).collect();
    let tested = Tested::read(h, a);
    let more = tested.as_ref().map(|t| t.inside(|d| held.contains_key(&d) || picked.iter().any(|p| p.day == d)) - t.inside(|d| held.contains_key(&d)));
    Ok(json!({
        "can": true, "venue": m.venue, "symbol": m.symbol, "now": now_ms(), "job": past_job(h, &m), "goes_back": goes_back(&m.venue),
        "until": older(&m.venue, a["until"].as_i64(), now_ms()), "free": disk_free(&m.dir(h)),
        "days": listed.iter().rev().map(|d| json!({ "t": d.day, "bytes": d.bytes, "keeps": keeps(d), "held": held.contains_key(&d.day), "trades": tested.as_ref().and_then(|t| t.on(d.day)) })).collect::<Vec<_>>(),
        "held": { "days": held.len(), "bytes": held.values().sum::<u64>() },
        "plan": { "days": picked.len(), "bytes": picked.iter().map(|d| d.bytes).sum::<u64>(), "keeps": picked.iter().map(|d| keeps(d)).sum::<u64>(),
            "seconds": past_seconds(&m.venue, picked.len(), picked.iter().map(|d| d.bytes).sum::<u64>()).ceil(), "trades": more },
        // where the days come from: a file of the venue's (its size), or the chain (a size measured on a sample)
        "source": past_from(&m.venue),
    }))
}

/// `live.fetch {market, days: [t], again?}`: a job. Reads each day named (oldest first; one that is here already only with `again`: a day an
/// older version loaded does not know which trades were with hidden orders, and stays as it is until the new one is whole) from the
/// venue's files into a recording. A day is on disk whole or not at all: it is written beside its place and
/// moved there when its last event is in. Stopping keeps the days that were finished.
fn fetch(h: &Arc<Host>, a: &Value) -> Res {
    let m = mk(h, a)?;
    if !publishes(&m.venue) { return Err(bad(format!("{} does not give its past order book.", truefill_data::venue(&m.venue).map(|v| v.name().to_string()).unwrap_or_else(|| m.venue.clone())))); }
    let asked = days_asked(a);
    if asked.is_empty() || asked.len() > PAST_MOST { return Err(bad(format!("days is 1 to {PAST_MOST} day starts (UTC, in ms)"))); }
    if let Some(id) = past_job(h, &m) { return Ok(json!({ "job": id, "already": true })); }
    let held = days_held(h, &m);
    let again = a["again"].as_bool() == Some(true);
    let wanted: Vec<i64> = asked.into_iter().filter(|d| again || !held.contains_key(d)).collect();
    let mut days: Vec<BookDay> = Vec::new();
    for until in lists_of(&m.venue, &wanted, now_ms()) { days.extend(days_listed(h, &m, false, until)?.into_iter().filter(|d| wanted.contains(&d.day))); }
    days.sort_by_key(|d| d.day);
    days.dedup_by_key(|d| d.day);
    if days.is_empty() { return Err(bad(format!("Those days are on {} already, or the venue has not published them.", crate::ctx::HERE))); }
    if let Some(why) = no_room(days.iter().map(|d| past_keeps(&m.venue, d.bytes)).sum(), disk_free(&m.dir(h))) { return Err(bad(why)); }
    name_dir(h, &m);
    let mk_json = json!({ "venue": m.venue, "symbol": m.symbol });
    let id = h.jobs.start(h, "past", json!({ "market": mk_json }), move |h, job| {
        let total: u64 = days.iter().map(|d| d.bytes).sum();
        let list: Vec<i64> = days.iter().map(|d| d.day).collect();
        let (started, mut before, mut done, mut failed) = (Instant::now(), 0u64, Vec::<Value>::new(), Value::Null);
        for (n, d) in days.iter().enumerate() {
            if job.cancelled() { break; }
            // something else may have filled the disk since the first day
            if let Some(why) = no_room(past_keeps(&m.venue, d.bytes), disk_free(&m.dir(h))) { failed = json!({ "day": d.day, "message": why }); break; }
            let (path, part) = (day_file(h, &m, d.day), m.dir(h).join(format!("{}{DAY_TAPE}.part", d.day)));
            let mut tries = 0;
            let got = loop {
                let _ = std::fs::remove_file(&part);
                let mut w = Writer::open(&part)?.blocks_of(1 << 16);
                let told = &mut |p: truefill_data::BookProgress| {
                    // the file's own size replaces the listed one once it is known
                    let read = before + p.read.min(p.total.max(1));
                    let secs = started.elapsed().as_secs_f64();
                    let left = if secs >= 2.0 && read > 0 { Some(((total.max(read) - read) as f64 * secs / read as f64).round()) } else { None };
                    job.progress(json!({ "day": d.day, "n": n, "days": days.len(), "list": list, "read": read, "total": total.max(read), "share": read as f64 / total.max(read).max(1) as f64, "day_share": p.read.min(p.total) as f64 / p.total.max(1) as f64, "t": p.t, "events": p.events, "left_s": left }));
                };
                let r = truefill_data::book_day(&m.venue, &m.symbol, d, &mut |e| w.push(e), told, &job.cancel);
                match r {
                    Ok(got) if got.cancelled => { drop(w); let _ = std::fs::remove_file(&part); break None; }
                    Ok(got) => { let rec = w.finish()?; break Some((got, rec)); }
                    // a connection that broke in the middle of a long file: once more, from its start
                    Err(truefill_data::Error::Offline(_)) if tries == 0 && !job.cancelled() => { drop(w); tries += 1; std::thread::sleep(Duration::from_secs(3)); }
                    Err(e) => { drop(w); let _ = std::fs::remove_file(&part); failed = json!({ "day": d.day, "message": e.to_string() }); break None; }
                }
            };
            let Some((got, rec)) = got else { break };
            if m.venue == "kuru" { note(&path, MENDED)?; }
            std::fs::rename(&part, &path)?;
            before += d.bytes;
            done.push(json!({ "t": d.day, "from": got.from, "to": got.to, "events": got.events, "trades": got.trades, "bytes": rec.bytes }));
            h.emit("data", json!({ "market": mk_json, "state": "recorded" }));
        }
        // nothing arrived and the venue said why: that is the job's failure, not an empty success
        if done.is_empty() { if let Some(msg) = failed["message"].as_str() { return Err(Fail::new("venue", msg)); } }
        Ok(json!({ "market": mk_json, "asked": days.len(), "done": done, "stopped": job.cancelled(), "failed": failed, "secs": started.elapsed().as_secs_f64() }))
    });
    Ok(json!({ "job": id }))
}

// ---- the nine indicators that read the order book

/// `live.ind {market?, t0?, t1?, cols?, rows?, set?: {walls, imb, dep, cost_k, bub}}`: the nine order book
/// indicators over a recorded stretch (the newest 100 seconds when none is named), each with its plots and its
/// latest value, plus the heat map three of them are drawn on. The maths is `truefill_core::book`.
fn ind(h: &Arc<Host>, a: &Value) -> Res {
    use truefill_core::book;
    let m = mk(h, a)?;
    let on = on_list(h).contains(&m);
    let stuck = if on { stuck(h.state::<Live>().as_ref(), &m) } else { None };
    let all = files(h, Some(&m));
    let Some(newest) = all.last().map(|x| (x.2.from, x.2.to)) else { return Ok(json!({ "empty": true, "on": on, "stuck": stuck, "venue": m.venue, "symbol": m.symbol })) };
    let (t0, t1) = match (a["t0"].as_i64(), a["t1"].as_i64()) {
        (Some(t0), Some(t1)) if t1 > t0 && t1 - t0 <= 3_600_000 => (t0, t1),
        _ => ((newest.1 - 100_000).max(newest.0), newest.1),
    };
    let cols = a["cols"].as_u64().unwrap_or(400).clamp(20, 800) as usize;
    let rows = a["rows"].as_u64().unwrap_or(120).clamp(20, 400) as usize;
    let d = book::Set::default();
    let f = |k: &str, v: f64, lo: f64, hi: f64| a["set"][k].as_f64().unwrap_or(v).clamp(lo, hi);
    let (walls, imb, dep, cost_k, bub) = (f("walls", d.walls_bps, 3.0, 25.0), f("imb", d.imb_bps, 1.0, 20.0), f("dep", d.depth_bps, 1.0, 25.0), f("cost_k", d.cost_usd / 1000.0, 5.0, 500.0), f("bub", d.bubble_min, 0.0, 1e9));
    let set = book::Set { walls_bps: walls, imb_bps: imb, depth_bps: dep, cost_usd: cost_k * 1000.0, bubble_min: bub };
    let ev = events(h, &m, t0 - 6_000, t1)?;
    if ev.is_empty() { return Ok(json!({ "empty": true, "on": on, "stuck": stuck, "venue": m.venue, "symbol": m.symbol, "t0": t0, "t1": t1 })); }
    let o = book::look(&ev, t0, t1, cols, &set);
    let s = truefill_fill::stage(&ev, t0, t1, cols, rows);
    let list: Vec<Value> = book::LIST.iter().map(|&(id, name, about, unit)| {
        let (value, lean) = book::value(id, &o);
        json!({
            "id": id, "name": name, "label": book::label(id, &set), "about": about, "unit": unit,
            // three sit on the price, over the heat map (and how strong the map is under them); the rest have a pane of their own
            "own": !matches!(id, "heat" | "walls" | "bub"), "heat": match id { "heat" => json!(1.0), "walls" | "bub" => json!(0.3), _ => Value::Null },
            "rg": if id == "imb" { json!([0, 100]) } else { Value::Null }, "lv": match id { "imb" => json!([50]), "tdel" => json!([0]), _ => json!([]) },
            "value": value, "lean": lean, "plots": book::plots(id, &o),
        })
    }).collect();
    Ok(json!({
        "venue": m.venue, "symbol": m.symbol, "on": on, "stuck": stuck, "t0": t0, "t1": t1, "cols": cols, "t": o.t, "mid": o.mid, "last": o.mid.iter().rev().copied().find(|x| x.is_finite()),
        "heat": { "rows": s.rows, "cols": s.cols, "lo": s.lo, "tick": s.tick, "cells": super::fill::cells(&s.depth) },
        "bubbles": o.bubbles.iter().map(|b| json!({ "t": b.0, "price": b.1, "size": b.2, "side": b.3 })).collect::<Vec<_>>(), "trades": o.trades,
        "set": { "walls": walls, "imb": imb, "dep": dep, "cost_k": cost_k, "bub": bub }, "list": list,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(t: i64, bid: f64) -> Event { Event::Book { t, bids: vec![(bid, 1.0)], asks: vec![(bid + 1.0, 1.0)] } }
    fn level(t: i64, price: f64, size: f64) -> Event { Event::Level { t, side: 1, price, size } }
    fn trade(t: i64) -> Event { Event::Trade { t, price: 100.0, size: 1.0, side: 1, hidden: false } }

    #[test]
    fn past_days_say_how_many_of_the_bots_trades_fall_on_them() {
        const HOUR: i64 = 3_600_000;
        let root = std::env::temp_dir().join(format!("truefill-past-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let h = Host::open(crate::ctx::Config { root: root.clone(), python: "python3".into(), pythonpath: None }).unwrap();
        // five days that are over, as the venue lists them: nothing here goes out
        let d0 = (now_ms().div_euclid(DAY_MS) - 8) * DAY_MS;
        let day = |k: i64| d0 + k * DAY_MS;
        let market = json!({ "venue": "okx", "symbol": "SOL-USDT-SWAP", "tf": "1h" });
        let m = Mk { venue: "okx".into(), symbol: "SOL-USDT-SWAP".into() };
        h.state::<Live>().listed.lock().unwrap().insert(m.id(), (now_ms(), (0..5).map(|k| BookDay { day: day(k), bytes: 1_000_000, url: String::new() }).collect()));
        // the test began on day 1. Day 1: one trade within the day, one held into day 2. Day 2: one opened at midnight. Day 3: none
        let trade = |from: i64, to: i64| json!({ "t_in": from, "t_out": to, "net": 1.0 });
        let trades = [trade(day(1) + 5 * HOUR, day(1) + 7 * HOUR), trade(day(1) + 22 * HOUR, day(2) + 3 * HOUR), trade(day(2), day(2) + HOUR), trade(day(4) + HOUR, day(4) + 2 * HOUR)];
        let save = |id: &str, tf: &str, trades: &[Value]| {
            h.write(&format!("tests/{id}.json"), &json!({ "id": id, "t0": day(1), "t1": day(4) + 5 * HOUR, "times": [day(1)], "all": { "net": 4.0, "trades": trades } })).unwrap();
            json!({ "id": id, "file": "ma_cross.py", "market": { "venue": "okx", "symbol": "SOL-USDT-SWAP", "tf": tf } })
        };
        // newest first: the one on another timeframe is not this one, nor is the older one
        h.write("tests/index.json", &json!([save("other", "5m", &[]), save("new", "1h", &trades), save("old", "1h", &trades[..1])])).unwrap();
        let ask = |file: Value, days: &[i64]| { let v = crate::dispatch(&h, "live.past", json!({ "market": market, "file": file, "days": days })); assert_eq!(v["ok"], true, "{v}"); v["result"].clone() };
        let on = |v: &Value| v["days"].as_array().unwrap().iter().rev().map(|d| d["trades"].as_u64()).collect::<Vec<_>>();

        let v = ask(json!("ma_cross.py"), &[]);
        assert_eq!(on(&v), [None, Some(2), Some(1), Some(0), Some(1)], "a day before the test says nothing, a day without a trade says 0");
        assert_eq!(v["plan"]["trades"], 0);
        // day 1 alone: only the trade that closed on it. With day 2 the one held over midnight and the one opened at midnight too
        for (days, n) in [(vec![1], 1), (vec![2], 0), (vec![1, 2], 3), (vec![3], 0), (vec![1, 2, 3, 4], 4)] {
            let days: Vec<i64> = days.into_iter().map(day).collect();
            assert_eq!(ask(json!("ma_cross.py"), &days)["plan"]["trades"], n, "{days:?}");
        }
        // with day 1 here already, day 2 adds the two that needed both
        std::fs::create_dir_all(m.dir(&h)).unwrap();
        std::fs::write(day_file(&h, &m, day(1)), b"x").unwrap();
        assert_eq!(ask(json!("ma_cross.py"), &[day(2)])["plan"]["trades"], 2);
        // a day that is here is not downloaded, unless it is asked for once more: that makes no more trades priced
        let plan = |again: bool| crate::dispatch(&h, "live.past", json!({ "market": market, "file": "ma_cross.py", "days": [day(1), day(2)], "again": again }))["result"]["plan"].clone();
        assert_eq!([plan(false), plan(true)].map(|p| (p["days"].as_u64(), p["bytes"].as_u64(), p["trades"].as_u64())), [(Some(1), Some(1_000_000), Some(2)), (Some(2), Some(2_000_000), Some(2))]);
        // a bot without a test here, and nobody's question about a bot
        for file in [json!("never.py"), Value::Null] {
            let v = ask(file, &[day(2)]);
            assert!(on(&v).iter().all(|n| n.is_none()) && v["plan"]["trades"].is_null() && v["plan"]["days"] == 1, "{v}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Three trades of one moment as Lighter sends them, newest first. An older file is turned around as it is read, one of this version is not.
    #[test]
    fn an_old_lighter_recording_gives_its_trades_in_the_order_they_happened() {
        let root = std::env::temp_dir().join(format!("truefill-order-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let h = Host::open(crate::ctx::Config { root: root.clone(), python: "python3".into(), pythonpath: None }).unwrap();
        let t0 = 1_800_000_000_000;
        let sold = |t: i64, price: f64| Event::Trade { t, price, size: 1.0, side: -1, hidden: false };
        let of = |m: &Mk, new: bool| {
            let path = m.dir(&h).join(format!("{t0}.tape"));
            let mut w = Writer::open(&path).unwrap();
            for e in [book(t0, 100.0), sold(t0 + 5, 98.0), sold(t0 + 5, 99.0), sold(t0 + 5, 100.0), level(t0 + 5, 100.0, 0.0), sold(t0 + 5, 97.0), sold(t0 + 9, 96.0), sold(t0 + 10, 95.0)] { w.push(e).unwrap(); }
            w.finish().unwrap();
            if new { note(&path, ORDERED).unwrap(); }
            events(&h, m, t0, t0 + 100).unwrap().iter().filter_map(|e| match e { Event::Trade { price, .. } => Some(*price), _ => None }).collect::<Vec<_>>()
        };
        let mk = |venue: &str, symbol: &str| Mk { venue: venue.into(), symbol: symbol.into() };
        assert_eq!(of(&mk("lighter", "OLD"), false), [100.0, 99.0, 98.0, 97.0, 96.0, 95.0]);
        assert_eq!(of(&mk("lighter", "NEW"), true), [98.0, 99.0, 100.0, 97.0, 96.0, 95.0]);
        assert_eq!(of(&mk("hyperliquid", "SOL"), false), [98.0, 99.0, 100.0, 97.0, 96.0, 95.0]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_market_that_is_on_and_not_written_is_started_again() {
        let root = std::env::temp_dir().join(format!("truefill-look-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let h = Host::open(crate::ctx::Config { root: root.clone(), python: "python3".into(), pythonpath: None }).unwrap();
        let m = Mk { venue: "lighter".into(), symbol: "SOL".into() };
        h.write("recording.json", &vec![m.clone()]).unwrap();
        let row = || recordings(&h, &json!({ "market": { "venue": "lighter", "symbol": "SOL" } })).unwrap()[0].clone();
        let bell = || -> Vec<String> { h.notes(None)["list"].as_array().unwrap().iter().rev().filter(|n| n["kind"] == "recording").map(|n| n["title"].as_str().unwrap().to_string()).collect() };
        // no network at the start: the row says so at once, the bell at the second try and only then
        let away = |_: &Mk| -> Result<(), Fail> { Err(Fail::new("offline", "Lighter did not answer.")) };
        look(&h, &away);
        let since = row()["stuck"]["since"].as_i64().expect("on, and not written");
        assert_eq!((row()["on"].as_bool(), row()["stuck"]["why"].as_str(), bell().len()), (Some(true), Some("Lighter did not answer."), 0));
        look(&h, &away);
        look(&h, &away);
        assert_eq!((row()["stuck"]["since"].as_i64(), bell()), (Some(since), vec!["SOL is not being recorded".to_string()]));
        // the venue answers: it is written, and the row has nothing to say any more
        let f = Feed::follow(Sub::Kuru { symbol: "SOL".into() }, Box::new(|hand, stop| {
            hand(vec![book(1_000, 1.0)]);
            while !stop.load(std::sync::atomic::Ordering::Relaxed) { std::thread::sleep(Duration::from_millis(5)); }
            Ok(())
        }));
        let until = now_ms() + 5_000;
        while f.peek(1, 1).bids.is_empty() && now_ms() < until { std::thread::sleep(Duration::from_millis(5)); }
        h.state::<Live>().feeds.lock().unwrap().insert(m.id(), f.clone());
        look(&h, &|m| start_recording(&h, m));
        assert!(row()["stuck"].is_null() && f.recording().is_some());
        look(&h, &|_| panic!("a recording that runs is left alone"));
        assert_eq!(bell().len(), 2, "{:?}", bell());
        assert!(h.state::<Live>().stuck.lock().unwrap().is_empty());
        // turned off while the venue was asked: it does not go on behind the person's back
        f.stop_recording();
        look(&h, &|m| { h.write("recording.json", &Vec::<Mk>::new()).unwrap(); start_recording(&h, m) });
        assert!(f.recording().is_none());
        f.stop();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_old_kuru_recording_gets_its_minute_books_right_once() {
        let dir = std::env::temp_dir().join(format!("truefill-mend-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("1800000000000.day.tape");
        // as 0.1.3 wrote it: nothing changes for two minutes, then at 150 s the bid of 99 goes and 98 comes, and the
        // books of 60 s and 120 s show that already. At 400 s, after a hole, the market was followed anew.
        let both = |t: i64, bids: &[(f64, f64)]| Event::Book { t, bids: bids.to_vec(), asks: vec![(101.0, 3.0)] };
        let (old, new) = ([(99.0, 5.0), (97.0, 1.0)], [(98.0, 2.0), (97.0, 1.0)]);
        let rest = [level(150_000, 99.0, 0.0), level(150_000, 98.0, 2.0), both(180_000, &new), trade(200_000), both(400_000, &old), level(410_000, 99.0, 1.0)];
        let tape = |a: Event, b: Event| -> Vec<Event> { [both(1_000, &old), a, b].into_iter().chain(rest.iter().cloned()).collect() };
        let write = |ev: &[Event]| { let _ = std::fs::remove_file(&file); let mut w = Writer::open(&file).unwrap(); for e in ev { w.push(e.clone()).unwrap(); } w.finish().unwrap(); };
        let read = || truefill_live::read(&file, 0, i64::MAX).unwrap();
        // `read` starts at the last whole book at or before its start: from 0 that is the first
        let (wrong, right) = (tape(both(60_000, &new), both(120_000, &new)), tape(both(60_000, &old), both(120_000, &old)));
        let name = "1800000000000.day.tape".to_string();
        let beside = || { let mut v: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect(); v.sort(); v };
        write(&wrong);
        assert_eq!(read(), wrong);
        // it can not be written (a folder stands in its way, as a full disk would): the old file stays whole, unnamed
        let part = dir.join("1800000000000.day.tape.part");
        std::fs::create_dir_all(part.join("x")).unwrap();
        assert!(mend(&dir).is_empty());
        assert_eq!(read(), wrong);
        std::fs::remove_dir_all(&part).unwrap();
        // the app was quit half way: the half written file is thrown away, the old one is the start again
        std::fs::write(&part, b"TFTAPE1\nhalf").unwrap();
        assert_eq!(mend(&dir), HashSet::from([name.clone()]));
        assert_eq!(read(), right);
        assert_eq!(beside(), [name.clone(), MENDED.to_string()], "nothing is left beside the recording");
        // a damaged recording stays as it was and is not named, the others are
        let bad = dir.join("1800086400000.day.tape");
        let mut bytes = std::fs::read(&file).unwrap();
        bytes[8 + 16] ^= 0xff;
        std::fs::write(&bad, &bytes).unwrap();
        assert_eq!(mend(&dir), HashSet::from([name.clone()]));
        assert_eq!(std::fs::read(&bad).unwrap(), bytes);
        std::fs::remove_file(&bad).unwrap();
        // once: a file that is named is not gone through again
        write(&wrong);
        assert_eq!(mend(&dir), HashSet::from([name]));
        assert_eq!(read(), wrong);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_later_file_goes_on_where_the_earlier_one_ends() {
        // two files one after the other: nothing changes
        let mut out = vec![book(1_000, 99.0), trade(1_500)];
        join(&mut out, vec![book(2_000, 98.0), trade(2_500)]);
        assert_eq!(out, vec![book(1_000, 99.0), trade(1_500), book(2_000, 98.0), trade(2_500)]);

        // the later file began inside the earlier one: its events up to the earlier end become the book they add
        // up to, at that end, and no trade is there twice
        let mut out = vec![book(1_000, 99.0), trade(1_500), level(3_000, 99.0, 5.0)];
        join(&mut out, vec![book(2_000, 97.0), trade(2_200), level(2_800, 96.0, 4.0), trade(3_000), level(3_400, 97.0, 0.0), trade(3_600)]);
        assert_eq!(out, vec![
            book(1_000, 99.0), trade(1_500), level(3_000, 99.0, 5.0),
            Event::Book { t: 3_000, bids: vec![(97.0, 1.0), (96.0, 4.0)], asks: vec![(98.0, 1.0)] },
            level(3_400, 97.0, 0.0), trade(3_600),
        ]);
        assert!(out.windows(2).all(|w| w[0].t() <= w[1].t()));
        assert_eq!(out.iter().filter(|e| matches!(e, Event::Trade { .. })).count(), 2);

        // a later file that ends inside the earlier one adds nothing; the first file is taken as it is
        let mut out = vec![book(1_000, 99.0), trade(5_000)];
        join(&mut out, vec![book(2_000, 97.0), trade(2_200)]);
        assert_eq!(out, vec![book(1_000, 99.0), trade(5_000)]);
        let mut out = Vec::new();
        join(&mut out, vec![book(2_000, 97.0)]);
        assert_eq!(out, vec![book(2_000, 97.0)]);
    }

    #[test]
    fn what_a_day_keeps_before_one_is_here() {
        // OKX days measured on 17 Dec 2026, in MiB served and kept: the guess is within a fifth of each
        const MIB: f64 = 1_048_576.0;
        for (served, kept) in [(4.12, 8.34), (5.16, 7.55), (33.41, 23.61), (68.52, 37.57), (134.10, 63.22), (526.39, 344.70)] {
            let guess = past_keeps("okx", (served * MIB) as u64) as f64 / MIB;
            assert!((guess / kept - 1.0).abs() < 0.2, "{served} MiB served, {kept} kept, guessed {guess:.2}");
        }
        assert_eq!(past_keeps("kuru", 33_000_000), 3_300_000);
    }

    #[test]
    fn days_older_than_the_newest_list() {
        let now = 1_000 * DAY_MS + 5;
        // only a venue that keeps its files, only a day start, and only a day the newest list has not
        assert_eq!(older("okx", Some(900 * DAY_MS), now), Some(900 * DAY_MS));
        for (venue, t) in [("kuru", 900 * DAY_MS), ("okx", 900 * DAY_MS + 1), ("okx", 980 * DAY_MS)] { assert_eq!(older(venue, Some(t), now), None); }
        // every day asked for is in one of the lists, and no list is asked for twice
        let asked: Vec<i64> = [400, 872, 873, 899, 900, 971, 972, 999].map(|d| d * DAY_MS).to_vec();
        let lists = lists_of("okx", &asked, now);
        let holds = |l: &Option<i64>, d: i64| match l { Some(t) => d <= *t && d >= t - (PAST_DAYS - 1) * DAY_MS, None => d >= (now - PAST_DAYS * DAY_MS).div_euclid(DAY_MS) * DAY_MS };
        for d in &asked { assert!(lists.iter().any(|l| holds(l, *d)), "{}", d / DAY_MS); }
        assert_eq!(lists, vec![None, Some(971 * DAY_MS), Some(900 * DAY_MS), Some(872 * DAY_MS), Some(400 * DAY_MS)]);
        assert_eq!(lists_of("kuru", &asked[6..], now), vec![None]);
    }

    #[test]
    fn days_that_do_not_fit_are_refused_before_the_download() {
        assert_eq!(no_room(1_100_000_000, Some(20_000_000_000)), None);
        assert_eq!(no_room(u64::MAX, None), None);
        assert_eq!(no_room(1_100_000_000, Some(3_000_000_000)).unwrap(), "These days take about 1.1 GB here and 3.0 GB is free. 2 GB is left alone. Pick fewer days, or make room.");
        assert!(no_room(80_000_000, Some(900_000_000)).unwrap().contains("80 MB here and 900 MB is free"));
        // the disk these tests run on says something, a folder that is not there yet too
        if cfg!(unix) { assert!(disk_free(&std::env::temp_dir().join("not/there/yet")).unwrap() > 0); }
    }

    #[test]
    fn the_days_asked_for() {
        // day starts only, each once, oldest first
        assert_eq!(days_asked(&json!({ "days": [2 * DAY_MS, DAY_MS, 2 * DAY_MS, DAY_MS + 5, "x", -DAY_MS] })), vec![-DAY_MS, DAY_MS, 2 * DAY_MS]);
        assert!(days_asked(&json!({})).is_empty());
    }
}
