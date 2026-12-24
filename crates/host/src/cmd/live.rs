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

use crate::ctx::{bad, now_ms, Fail, Host, Res};

/// A feed nobody has asked about for this long is stopped (when it is not recording).
const IDLE_MS: i64 = 45_000;

#[derive(Default)]
pub struct Live {
    feeds: Mutex<HashMap<String, Arc<Feed>>>,
    /// The days a venue publishes of a market's book, as last listed: `(when, days)`.
    listed: Mutex<HashMap<String, (i64, Vec<BookDay>)>>,
}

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
    } else if let Some(f) = h.state::<Live>().feeds.lock().unwrap().get(&m.id()) {
        f.stop_recording();
    }
    h.write("recording.json", &list)?;
    Ok(json!({ "venue": m.venue, "symbol": m.symbol, "on": on, "list": recordings(h, a)? }))
}

/// `live.remove {market}`: stop recording a market and delete what was recorded of it. With `days: [t]` only those
/// days read from the venue's files go, and the recording is left as it is.
fn remove(h: &Arc<Host>, a: &Value) -> Res {
    let m = mk(h, a)?;
    if let Some(days) = a["days"].as_array() {
        for d in days.iter().filter_map(|d| d.as_i64()).filter(|d| d.rem_euclid(DAY_MS) == 0) {
            let _ = std::fs::remove_file(day_file(h, &m, d));
        }
        h.emit("data", json!({ "market": { "venue": m.venue, "symbol": m.symbol }, "state": "removed" }));
        return Ok(json!({ "venue": m.venue, "symbol": m.symbol, "removed": true, "list": recordings(h, a)? }));
    }
    let mut list = on_list(h);
    list.retain(|x| *x != m);
    if let Some(f) = h.state::<Live>().feeds.lock().unwrap().get(&m.id()) { f.stop_recording(); }
    h.write("recording.json", &list)?;
    let dir = m.dir(h);
    // only ever a folder of recordings: it must sit under `tapes/` and hold nothing but recordings and the name file
    if dir.starts_with(h.cfg.root.join("tapes")) && dir.is_dir() {
        for e in std::fs::read_dir(&dir)?.flatten() {
            let p = e.path();
if p.extension().is_some_and(|x| x == "tape" || x == "part") || p.file_name().is_some_and(|x| x == "market" || x == MENDED) { std::fs::remove_file(&p)?; }
        }
        let _ = std::fs::remove_dir(&dir);
    }
    h.emit("data", json!({ "market": { "venue": m.venue, "symbol": m.symbol }, "state": "removed" }));
    Ok(json!({ "venue": m.venue, "symbol": m.symbol, "removed": true }))
}

fn start_recording(h: &Arc<Host>, m: &Mk) -> Result<(), Fail> {
    let f = feed(h, m)?;
    if f.recording().is_some() { return Ok(()); }
    name_dir(h, m);
    let path = m.dir(h).join(format!("{}.tape", now_ms()));
    if m.venue == "kuru" { is_right(&path)?; }
    f.record(&path).map_err(|e| Fail::from(std::io::Error::new(e.kind(), format!("the recording could not be written: {e}"))))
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
    if list.is_empty() && old.is_empty() { return; }
    let h = h.clone();
    let _ = std::thread::Builder::new().name("truefill-record".into()).spawn(move || {
        for m in list { let _ = start_recording(&h, &m); }
        for d in old { mend(&d); }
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
        let state = live.feeds.lock().unwrap().get(&m.id()).filter(|f| f.recording().is_some()).map(|f| f.peek(0, 0).state);
        json!({
            "venue": m.venue, "symbol": m.symbol, "on": on.contains(&m), "state": state,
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
pub fn events(h: &Host, m: &Mk, from: i64, to: i64) -> Vec<Event> { source(h, m).events(from, to) }

/// The recordings of one market, opened once: what a long check reads a stretch at a time.
pub struct Source {
    files: Vec<truefill_live::Reader>,
}

pub fn source(h: &Host, m: &Mk) -> Source {
    // a file that could not be put right prices nothing: better no recording than a wrong book
    let right = (m.venue == "kuru").then(|| mend(&m.dir(h)));
    let ok = |p: &Path| right.as_ref().is_none_or(|r| p.file_name().is_some_and(|n| r.contains(n.to_string_lossy().as_ref())));
    Source { files: files(h, Some(m)).into_iter().filter(|(_, p, _)| ok(p)).filter_map(|(_, p, _)| truefill_live::Reader::open(&p).ok()).collect() }
}

impl Source {
    /// The events of `[from, to]`, from the last whole book at or before `from` on.
    pub fn events(&mut self, from: i64, to: i64) -> Vec<Event> {
        let mut out = Vec::new();
        for f in &mut self.files {
            let r = f.info();
            if r.events == 0 || r.from > to || r.to < from - HELD_BACK_MS { continue; }
            if let Ok(ev) = f.read(from, to) {
                if ev.last().is_some_and(|e| e.t() < from) { continue; }
                join(&mut out, ev);
            }
        }
        out
    }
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

/// Write the market's name beside its recordings (the folder name is a safe form of the symbol, not the symbol).
fn name_dir(h: &Host, m: &Mk) {
    let d = m.dir(h);
    if std::fs::create_dir_all(&d).is_ok() && !d.join("market").exists() { let _ = std::fs::write(d.join("market"), &m.symbol); }
}

// ---- Kuru recordings made before 0.1.4

/// The recordings of a Kuru market whose minute books are right, by file name, a line each. This version writes the
/// name of every file it makes; a file that is not named here is older.
const MENDED: &str = "minutes";

fn mended(dir: &Path) -> HashSet<String> { std::fs::read_to_string(dir.join(MENDED)).unwrap_or_default().lines().map(str::to_string).collect() }

fn is_right(path: &Path) -> std::io::Result<()> {
    use std::io::Write;
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else { return Ok(()) };
    std::fs::OpenOptions::new().create(true).append(true).open(dir.join(MENDED))?.write_all(format!("{}\n", name.to_string_lossy()).as_bytes())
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
    let known = mended(dir);
    let mut all = known.clone();
    for p in tapes {
        let name = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        if !known.contains(&name) && mend_tape(&p).and_then(|_| is_right(&p)).is_ok() { all.insert(name); }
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

/// `live.past {market, days?: [t], refresh?, until?: t}`: the days of order book the venue itself publishes for a
/// market (`until` = the 28 days that end on that one, where the venue `goes_back`), newest first, each with the size of its file, what it takes on this Mac and whether it is here already; and
/// what the days named in `days` add up to, with what the disk has `free`. A venue that publishes none answers `can: false`.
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
    let picked: Vec<&BookDay> = listed.iter().filter(|d| asked.contains(&d.day) && !held.contains_key(&d.day)).collect();
    Ok(json!({
        "can": true, "venue": m.venue, "symbol": m.symbol, "now": now_ms(), "job": past_job(h, &m), "goes_back": goes_back(&m.venue),
        "until": older(&m.venue, a["until"].as_i64(), now_ms()), "free": disk_free(&m.dir(h)),
        "days": listed.iter().rev().map(|d| json!({ "t": d.day, "bytes": d.bytes, "keeps": keeps(d), "held": held.contains_key(&d.day) })).collect::<Vec<_>>(),
        "held": { "days": held.len(), "bytes": held.values().sum::<u64>() },
        "plan": { "days": picked.len(), "bytes": picked.iter().map(|d| d.bytes).sum::<u64>(), "keeps": picked.iter().map(|d| keeps(d)).sum::<u64>(),
            "seconds": past_seconds(&m.venue, picked.len(), picked.iter().map(|d| d.bytes).sum::<u64>()).ceil() },
        // where the days come from: a file of the venue's (its size), or the chain (a size measured on a sample)
        "source": past_from(&m.venue),
    }))
}

/// `live.fetch {market, days: [t]}`: a job. Reads each day named (oldest first, those not here yet) from the
/// venue's files into a recording. A day is on disk whole or not at all: it is written beside its place and
/// moved there when its last event is in. Stopping keeps the days that were finished.
fn fetch(h: &Arc<Host>, a: &Value) -> Res {
    let m = mk(h, a)?;
    if !publishes(&m.venue) { return Err(bad(format!("{} does not give its past order book.", truefill_data::venue(&m.venue).map(|v| v.name().to_string()).unwrap_or_else(|| m.venue.clone())))); }
    let asked = days_asked(a);
    if asked.is_empty() || asked.len() > PAST_MOST { return Err(bad(format!("days is 1 to {PAST_MOST} day starts (UTC, in ms)"))); }
    if let Some(id) = past_job(h, &m) { return Ok(json!({ "job": id, "already": true })); }
    let held = days_held(h, &m);
    let wanted: Vec<i64> = asked.into_iter().filter(|d| !held.contains_key(d)).collect();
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
            if m.venue == "kuru" { is_right(&path)?; }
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
    let all = files(h, Some(&m));
    let Some(newest) = all.last().map(|x| (x.2.from, x.2.to)) else { return Ok(json!({ "empty": true, "on": on, "venue": m.venue, "symbol": m.symbol })) };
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
    let ev = events(h, &m, t0 - 6_000, t1);
    if ev.is_empty() { return Ok(json!({ "empty": true, "on": on, "venue": m.venue, "symbol": m.symbol, "t0": t0, "t1": t1 })); }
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
        "venue": m.venue, "symbol": m.symbol, "on": on, "t0": t0, "t1": t1, "cols": cols, "t": o.t, "mid": o.mid, "last": o.mid.iter().rev().copied().find(|x| x.is_finite()),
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
    fn trade(t: i64) -> Event { Event::Trade { t, price: 100.0, size: 1.0, side: 1 } }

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
