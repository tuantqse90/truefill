//! OKX's own record of its order book: one file a market a day, and the trades of the same day. Measured on
//! 12 Dec 2026 (SOL-USDT-SWAP, the day of 9 Dec):
//!
//! * `public/market-data-history` module 4 lists a `tar.gz` for every UTC day (135 to 305 MB for SOL, 560 to 720 MB
//!   for BTC, 0.2 MB for a small market), back to Nov 2023 for SOL. A day is published two to three days later.
//! * The file holds one `.data` of JSON lines (1.27 GB for that day): a `snapshot` of 400 levels a side at
//!   midnight, then an `update` every 10 or 20 ms (`{action, ts, asks: [[price, size, orders]], bids}`, size 0
//!   removes a level). Rebuilt from its first 29 minutes the book is never crossed and never deeper than 400.
//! * Module 1 lists the trades as a zip of one CSV a day (`instrument_name, trade_id, side, price, size,
//!   created_time, source`), and its day runs from 16:00 UTC of the day before: a UTC day of book needs two of them.
//!   In those 29 minutes 9,263 of 10,569 trades print exactly at the touch of the book before them; the rest
//!   are the later fills of an order that walked several levels, and a few that differ by the order of two
//!   messages of the same millisecond.
//! * `source` 1 is a trade with a retail price improvement order, which neither book file nor stream shows (the stream
//!   says the same in `source`).
//! * Sizes are in contracts in both files, like the stream's.
//!
//! **What is written is the stream's kind of recording.** The public stream sends the book's changes every 100 ms;
//! the file has them every 10 ms. The changes of each 100 ms are merged into one moment (a level's last size), so
//! a day read here and a day recorded live are the same thing to everything that reads a recording, at a fraction
//! of the size. The book at the end of every moment is the venue's book at that instant, level for level.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use serde::de::{IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use truefill_core::tape::Event;

use super::{zip_entry, Okx, LIST_GAP_MS};
use crate::net::{int, num, open, query};
use crate::{Error, DAY};

/// The changes of this long are one moment of the recording: the public stream's own step.
const STEP: i64 = 100;
/// A whole book is written this often (in the venue's time). A reader starts at a whole book: with one a minute
/// (a recording made live has one every five) any moment of a day is at most a minute of changes away, for
/// about 5 % more on disk.
const WHOLE_EVERY: i64 = 60 * 1000;
/// One list of daily files may span 10 days.
const LIST_SPAN: i64 = 9 * DAY;
/// No line of a book file is near this long (a snapshot of 400 levels is 18 KB).
const LINE_LIMIT: u64 = 32 << 20;
/// No day of trades is near this large packed (SOL: 5 to 20 MB).
const TRADES_LIMIT: u64 = 1 << 30;

/// One day of order book the venue publishes.
#[derive(Clone, Debug, PartialEq)]
pub struct BookDay {
    /// 00:00 UTC of the day, in ms.
    pub day: i64,
    /// The size of the file to download.
    pub bytes: u64,
    pub url: String,
}

/// Where the reading of a day stands.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BookProgress {
    /// Bytes of the file that arrived, and its size.
    pub read: u64,
    pub total: u64,
    /// The venue's time reached.
    pub t: i64,
    pub events: u64,
}

/// What a day became.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BookGot {
    pub events: u64,
    pub trades: u64,
    /// The first whole book and the last event, in the venue's time.
    pub from: i64,
    pub to: i64,
    /// True when `cancel` stopped it: what was handed over is a part of the day.
    pub cancelled: bool,
}

/// A public trade: time, price, size in coins, the taker's side, and whether it filled an order the book never shows.
type Print = (i64, f64, f64, i8, bool);

impl Okx {
    /// The days of `[from, to]` whose order book the venue publishes for a market, oldest first. Its trades come a file
    /// later (a day of them starts at 16:00 UTC), so the newest day is left out until they are there too: it could not be
    /// read yet.
    pub fn book_days(&self, symbol: &str, from: i64, to: i64) -> Result<Vec<BookDay>, Error> { self.days_of(4, symbol, from, to) }

    /// The same days as a lighter file: the book once a second and 5,000 levels deep instead of every 10 ms and 400,
    /// since 1 Nov 2025. [`Okx::book_day`] reads both.
    ///
    /// A price from the lighter file is the book's of the last whole second, not of the moment itself. Over many trades that
    /// evens out; for one trade, while the price runs, it can be well off.
    ///
    /// So the lighter file is for pricing a long list of trades. The caller says which of them a second moves far, and the
    /// file is dropped after it was read: it is not kept as a recording.
    pub fn light_days(&self, symbol: &str, from: i64, to: i64) -> Result<Vec<BookDay>, Error> { self.days_of(5, symbol, from, to) }

    fn days_of(&self, module: u8, symbol: &str, from: i64, to: i64) -> Result<Vec<BookDay>, Error> {
        let mut out: Vec<BookDay> = Vec::new();
        for (t, url, mb) in self.daily(module, symbol, from.div_euclid(DAY) * DAY, to)? {
            if t >= from.div_euclid(DAY) * DAY && t <= to && t.rem_euclid(DAY) == 0 {
                out.push(BookDay { day: t, bytes: (mb * 1_048_576.0).max(0.0) as u64, url });
            }
        }
        out.sort_by_key(|d| d.day);
        out.dedup_by_key(|d| d.day);
        if let Some(newest) = out.last().map(|d| d.day) {
            // up to the end of that day, whatever was asked for: its second file of trades starts at 16:00
            let traded = self.daily(1, symbol, newest - 2 * DAY, newest + DAY)?;
            with_trades(&mut out, &traded.iter().map(|x| x.0).collect::<Vec<_>>());
        }
        Ok(out)
    }

    /// The daily files of one kind (`module` 4 = order book, 5 = the light one, 1 = trades) whose day starts in `[a, b]`:
    /// `(start of the day ms, address, size in MB)`.
    fn daily(&self, module: u8, symbol: &str, a: i64, b: i64) -> Result<Vec<(i64, String, f64)>, Error> {
        let Some(family) = symbol.strip_suffix("-SWAP") else { return Err(Error::Unknown(format!("OKX has no perpetual market named {symbol}."))) };
        let mut out = Vec::new();
        let mut begin = a;
        while begin <= b {
            let end = (begin + LIST_SPAN).min(b);
            let v = self.get("/api/v5/public/market-data-history", &format!("module={module}&instType=SWAP&instFamilyList={}&dateAggrType=daily&begin={begin}&end={end}", query(family)), LIST_GAP_MS)?;
            out.extend(parse_daily(&v, symbol));
            begin = end + 1;
        }
        Ok(out)
    }

    /// The public trades of `[a, b)`, in time order, sizes in coins. The venue's day of trades starts at 16:00 UTC,
    /// so a stretch is cut out of the files that overlap it; a stretch a file is missing for is an error, never a
    /// silent hole.
    fn prints(&self, symbol: &str, a: i64, b: i64, contract: f64) -> Result<Vec<Print>, Error> {
        let mut files: Vec<(i64, String)> = self.daily(1, symbol, a - DAY, b)?.into_iter().map(|(t, url, _)| (t, url)).filter(|(t, _)| *t < b && t + DAY > a).collect();
        files.sort();
        files.dedup_by_key(|f| f.0);
        let mut covered = a;
        for (t, _) in &files {
            if *t <= covered { covered = covered.max(t + DAY); }
        }
        if covered < b {
            return Err(Error::Unknown("OKX has published this day's order book but not all of its trades yet. Try again tomorrow.".into()));
        }
        let mut out = Vec::new();
        for (_, url) in files {
            let path = path_of(&url);
            let file = open(&url)?;
            if file.status != 200 {
                return Err(Error::Http { status: file.status, url_path: path });
            }
            let mut zip = Vec::with_capacity(file.length.unwrap_or(0).min(TRADES_LIMIT) as usize);
            file.body.take(TRADES_LIMIT).read_to_end(&mut zip).map_err(|e| Error::Offline(format!("a file of trades stopped arriving ({})", e.kind())))?;
            let (packed, data) = zip_entry(&zip)?;
            let reader: Box<dyn Read + '_> = if packed { Box::new(flate2::read::DeflateDecoder::new(data)) } else { Box::new(data) };
            read_prints(BufReader::with_capacity(1 << 20, reader), a, b, contract, &mut out)?;
        }
        out.sort_by_key(|p| p.0);
        Ok(out)
    }

    /// Reads one day of the venue's order book and its trades and hands them over as a recording's events, in time
    /// order: a whole book, then each moment's trades and changed levels, a whole book again every minute.
    /// Nothing of the file is kept: it is unpacked and read while it arrives. `progress` is told a few times a
    /// second; `cancel` stops it between two lines.
    pub fn book_day(&self, symbol: &str, day: &BookDay, on: &mut dyn FnMut(Event) -> std::io::Result<()>, progress: &mut dyn FnMut(BookProgress), cancel: &AtomicBool) -> Result<BookGot, Error> {
        let contract = self.contract(symbol)?;
        let prints = self.prints(symbol, day.day, day.day + DAY, contract)?;
        if cancel.load(Ordering::Relaxed) {
            return Ok(BookGot { cancelled: true, ..BookGot::default() });
        }
        let file = open(&day.url)?;
        if file.status != 200 {
            return Err(Error::Http { status: file.status, url_path: path_of(&day.url) });
        }
        let total = file.length.unwrap_or(day.bytes);
        let read = Arc::new(AtomicU64::new(0));
        let body = Counted { inner: file.body, read: read.clone() };
        read_day(body, prints, contract, (STEP, WHOLE_EVERY), on, &mut |t, events| progress(BookProgress { read: read.load(Ordering::Relaxed), total, t, events }), cancel)
    }
}

/// A reader that counts what went through it.
struct Counted<R> {
    inner: R,
    read: Arc<AtomicU64>,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.read.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

/// The path of an address: no host, no query (what an error may name).
/// Leaves out the newest days whose trades are not all published yet: `traded` = the starts of the trade files around
/// them. With no such file at all nothing is left out (the list says nothing then, and reading the day will).
fn with_trades(days: &mut Vec<BookDay>, traded: &[i64]) {
    let Some(until) = traded.iter().max().map(|t| t + DAY) else { return };
    while days.last().is_some_and(|d| d.day + DAY > until) { days.pop(); }
}

fn path_of(url: &str) -> String {
    url.split_once("://").and_then(|(_, rest)| rest.split_once('/')).map(|(_, p)| format!("/{}", p.split('?').next().unwrap_or(p))).unwrap_or_default()
}

/// The daily files of one market in a list: `(start of the day ms, address, size in MB)`.
fn parse_daily(v: &Value, symbol: &str) -> Vec<(i64, String, f64)> {
    let mut out = Vec::new();
    let prefix = format!("{symbol}-");
    for group in v.as_array().into_iter().flatten() {
        for detail in group["details"].as_array().into_iter().flatten() {
            for f in detail["groupDetails"].as_array().into_iter().flatten() {
                if let (Some(t), Some(name), Some(url)) = (int(&f["dateTs"]), f["filename"].as_str(), f["url"].as_str()) {
                    if name.starts_with(&prefix) && url.starts_with("https://") {
                        out.push((t, url.to_string(), num(&f["sizeMB"]).unwrap_or(0.0)));
                    }
                }
            }
        }
    }
    out
}

/// Trades of `[a, b)` out of a day's CSV, read by its header (an old file's header cells also carry Chinese words:
/// a cell is known by the English name inside it).
fn read_prints(mut csv: impl BufRead, a: i64, b: i64, contract: f64, out: &mut Vec<Print>) -> Result<(), Error> {
    let bad = || Error::Shape("an OKX file of trades is not what this app reads".into());
    let cut = |e: std::io::Error| Error::Shape(format!("an OKX file of trades could not be unpacked ({})", e.kind()));
    let mut line = String::new();
    csv.read_line(&mut line).map_err(cut)?;
    let head: Vec<String> = line.trim().trim_start_matches('\u{feff}').split(',').map(|s| s.trim().to_ascii_lowercase()).collect();
    let col = |name: &str| head.iter().position(|h| h.contains(name));
    let (Some(side), Some(price), Some(size), Some(time)) = (col("side"), col("price"), col("size"), col("created_time")) else { return Err(bad()) };
    // an older file may not have it: then no trade is known to be one
    let source = col("source");
    loop {
        line.clear();
        if csv.read_line(&mut line).map_err(cut)? == 0 {
            return Ok(());
        }
        let row = line.trim();
        if row.is_empty() {
            continue;
        }
        let cells: Vec<&str> = row.split(',').collect();
        let cell = |i: usize| cells.get(i).map(|s| s.trim()).ok_or_else(bad);
        let t = cell(time)?.parse::<i64>().map_err(|_| bad())?;
        if t < a || t >= b {
            continue;
        }
        let (p, s) = (cell(price)?.parse::<f64>().map_err(|_| bad())?, cell(size)?.parse::<f64>().map_err(|_| bad())?);
        let taker = match cell(side)? {
            x if x.eq_ignore_ascii_case("buy") => 1,
            x if x.eq_ignore_ascii_case("sell") => -1,
            _ => return Err(bad()),
        };
        if p > 0.0 && s > 0.0 && p.is_finite() && s.is_finite() {
            out.push((t, p, s * contract, taker, source.and_then(|i| cells.get(i)).is_some_and(|x| x.trim() == "1")));
        }
    }
}

/// A failure while a day's file is read: the file itself is wrong, or it stopped arriving.
fn broken(e: std::io::Error) -> Error {
    match e.kind() {
        std::io::ErrorKind::InvalidInput | std::io::ErrorKind::InvalidData => Error::Shape("an OKX order book file could not be unpacked".into()),
        kind => Error::Offline(format!("the order book file stopped arriving ({kind})")),
    }
}

/// The first file inside a tar, as a reader of exactly its bytes.
fn tar_first<R: Read>(mut tar: R) -> Result<std::io::Take<R>, Error> {
    let bad = || Error::Shape("an OKX order book file is not an archive this app can read".into());
    let cut = broken;
    loop {
        let mut head = [0u8; 512];
        tar.read_exact(&mut head).map_err(cut)?;
        if head.iter().all(|b| *b == 0) {
            return Err(bad());
        }
        // the size is octal text, ended by a space or a zero byte
        let text: String = head[124..136].iter().take_while(|b| **b != 0 && **b != b' ').map(|b| *b as char).collect();
        let size = u64::from_str_radix(text.trim(), 8).map_err(|_| bad())?;
        match head[156] {
            0 | b'0' => return Ok(tar.take(size)),
            // a header that only describes the next one (long names and the like): its body is skipped
            _ => {
                let skip = size.div_ceil(512) * 512;
                std::io::copy(&mut (&mut tar).take(skip), &mut std::io::sink()).map_err(cut)?;
            }
        }
    }
}

/// One level of a line: its price and size as written. Whatever follows them (the number of orders) is left.
struct Level<'a>(&'a str, &'a str);

impl<'de: 'a, 'a> Deserialize<'de> for Level<'a> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V<'a>(std::marker::PhantomData<&'a ()>);
        impl<'de: 'a, 'a> Visitor<'de> for V<'a> {
            type Value = Level<'a>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a level [price, size, ...]")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Level<'a>, A::Error> {
                let price: &'de str = seq.next_element()?.ok_or_else(|| serde::de::Error::custom("a level has no price"))?;
                let size: &'de str = seq.next_element()?.ok_or_else(|| serde::de::Error::custom("a level has no size"))?;
                while seq.next_element::<IgnoredAny>()?.is_some() {}
                Ok(Level(price, size))
            }
        }
        d.deserialize_seq(V(std::marker::PhantomData))
    }
}

/// One line of a book file.
#[derive(Deserialize)]
struct Line<'a> {
    #[serde(borrow)]
    action: &'a str,
    #[serde(borrow)]
    ts: &'a str,
    #[serde(borrow, default)]
    asks: Vec<Level<'a>>,
    #[serde(borrow, default)]
    bids: Vec<Level<'a>>,
}

/// The book as the file has it so far, and the moment that is being put together.
struct Merger {
    contract: f64,
    step: i64,
    whole_every: i64,
    /// Price (as its bits: positive prices sort like their bits) to size in coins.
    bids: BTreeMap<u64, f64>,
    asks: BTreeMap<u64, f64>,
    /// Levels changed in the open moment, with the size each had before it.
    touched: HashMap<(i8, u64), f64>,
    /// The open moment: its number (`time / step`) and the time of its last line. `None` before the first line.
    open: Option<(i64, i64)>,
    /// The open moment must be written as a whole book: a snapshot was in it.
    whole: bool,
    next_whole: i64,
    prints: Vec<Print>,
    next_print: usize,
    got: BookGot,
}

impl Merger {
    fn new(prints: Vec<Print>, contract: f64, (step, whole_every): (i64, i64)) -> Merger {
        Merger { contract, step: step.max(1), whole_every, bids: BTreeMap::new(), asks: BTreeMap::new(), touched: HashMap::new(), open: None, whole: false, next_whole: i64::MIN, prints, next_print: 0, got: BookGot::default() }
    }

    /// Takes one line in. A line of a later moment first closes the open one.
    fn line(&mut self, text: &[u8], on: &mut dyn FnMut(Event) -> std::io::Result<()>) -> Result<(), Error> {
        let bad = || Error::Shape("a line of an OKX order book file is not what this app reads".into());
        let l: Line = serde_json::from_slice(text).map_err(|_| bad())?;
        let t = l.ts.parse::<i64>().map_err(|_| bad())?;
        // changes mean nothing before the book they change: a file begins with a snapshot
        if self.open.is_none() && self.got.events == 0 && l.action != "snapshot" {
            return Err(Error::Shape("an OKX order book file does not begin with a whole book".into()));
        }
        if let Some((id, last)) = self.open {
            // a time that goes back stays in the open moment
            if t.div_euclid(self.step) > id {
                self.close(on)?;
                self.open = Some((t.div_euclid(self.step), t));
            } else {
                self.open = Some((id, last.max(t)));
            }
        } else {
            self.open = Some((t.div_euclid(self.step), t));
        }
        match l.action {
            "snapshot" => {
                self.bids.clear();
                self.asks.clear();
                self.touched.clear();
                self.whole = true;
            }
            "update" => {}
            _ => return Err(bad()),
        }
        for (side, levels) in [(1i8, &l.bids), (-1i8, &l.asks)] {
            for Level(price, size) in levels {
                let (p, s) = (price.parse::<f64>().map_err(|_| bad())?, size.parse::<f64>().map_err(|_| bad())?);
                if !(p > 0.0) || !p.is_finite() || !s.is_finite() {
                    return Err(bad());
                }
                let coins = if s > 0.0 { s * self.contract } else { 0.0 };
                let book = if side > 0 { &mut self.bids } else { &mut self.asks };
                let before = if coins > 0.0 { book.insert(p.to_bits(), coins) } else { book.remove(&p.to_bits()) }.unwrap_or(0.0);
                if !self.whole {
                    self.touched.entry((side, p.to_bits())).or_insert(before);
                }
            }
        }
        Ok(())
    }

    /// Writes the open moment: the trades up to its time, then a whole book or the levels that changed in it
    /// (those that left first, so the book is never crossed between two events of one moment).
    fn close(&mut self, on: &mut dyn FnMut(Event) -> std::io::Result<()>) -> Result<(), Error> {
        let Some((_, t)) = self.open.take() else { return Ok(()) };
        let io = |e: std::io::Error| Error::Io(format!("the recording could not be written ({e})"));
        let first = self.got.events == 0;
        // trades before the first book are left out: a trade means nothing to a reader without a book
        while self.next_print < self.prints.len() && self.prints[self.next_print].0 <= t {
            let (at, price, size, side, hidden) = self.prints[self.next_print];
            self.next_print += 1;
            if first {
                continue;
            }
            on(Event::Trade { t: at, price, size, side, hidden }).map_err(io)?;
            self.got.events += 1;
            self.got.trades += 1;
        }
        if self.whole || first || t >= self.next_whole {
            let bids: Vec<(f64, f64)> = self.bids.iter().rev().map(|(k, s)| (f64::from_bits(*k), *s)).collect();
            let asks: Vec<(f64, f64)> = self.asks.iter().map(|(k, s)| (f64::from_bits(*k), *s)).collect();
            on(Event::Book { t, bids, asks }).map_err(io)?;
            self.got.events += 1;
            self.next_whole = t + self.whole_every;
            if first {
                self.got.from = t;
            }
        } else {
            let mut changed: Vec<(bool, i8, u64, f64)> = Vec::with_capacity(self.touched.len());
            for (&(side, key), &before) in &self.touched {
                let now = if side > 0 { &self.bids } else { &self.asks }.get(&key).copied().unwrap_or(0.0);
                if now != before {
                    changed.push((now > 0.0, side, key, now));
                }
            }
            // removed levels first, then by side and price: the same file always gives the same recording
            changed.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)).then(a.2.cmp(&b.2)));
            for (_, side, key, size) in changed {
                on(Event::Level { t, side, price: f64::from_bits(key), size }).map_err(io)?;
                self.got.events += 1;
            }
        }
        self.touched.clear();
        self.whole = false;
        self.got.to = t;
        Ok(())
    }

    /// The end of the file: the open moment, then the trades after the last line.
    fn finish(&mut self, end: i64, on: &mut dyn FnMut(Event) -> std::io::Result<()>) -> Result<(), Error> {
        self.close(on)?;
        if self.got.events == 0 {
            return Ok(());
        }
        while self.next_print < self.prints.len() && self.prints[self.next_print].0 < end {
            let (at, price, size, side, hidden) = self.prints[self.next_print];
            self.next_print += 1;
            on(Event::Trade { t: at, price, size, side, hidden }).map_err(|e| Error::Io(format!("the recording could not be written ({e})")))?;
            self.got.events += 1;
            self.got.trades += 1;
            self.got.to = self.got.to.max(at);
        }
        Ok(())
    }
}

/// A day's file (`tar.gz` of JSON lines) and its trades, as a recording's events. `told(time reached, events)` is
/// called every few thousand lines.
fn read_day(file: impl Read, prints: Vec<Print>, contract: f64, steps: (i64, i64), on: &mut dyn FnMut(Event) -> std::io::Result<()>, told: &mut dyn FnMut(i64, u64), cancel: &AtomicBool) -> Result<BookGot, Error> {
    let cut = broken;
    let last = prints.last().map(|p| p.0 + 1).unwrap_or(i64::MIN);
    let entry = tar_first(flate2::read::MultiGzDecoder::new(BufReader::with_capacity(1 << 16, file)))?;
    let mut lines = BufReader::with_capacity(1 << 20, entry);
    let mut merger = Merger::new(prints, contract, steps);
    let (mut line, mut n) = (Vec::with_capacity(1 << 16), 0u64);
    loop {
        line.clear();
        if (&mut lines).take(LINE_LIMIT).read_until(b'\n', &mut line).map_err(cut)? == 0 {
            break;
        }
        if line.iter().all(|b| b.is_ascii_whitespace()) {
            continue;
        }
        merger.line(&line, on)?;
        n += 1;
        if n % 4096 == 0 {
            if cancel.load(Ordering::Relaxed) {
                return Ok(BookGot { cancelled: true, ..merger.got });
            }
            told(merger.open.map(|o| o.1).unwrap_or(0), merger.got.events);
        }
    }
    merger.finish(last, on)?;
    if merger.got.events == 0 {
        return Err(Error::Shape("an OKX order book file holds no book".into()));
    }
    told(merger.got.to, merger.got.events);
    Ok(merger.got)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HOUR;
    use truefill_core::tape::Book;

    use super::super::made::{self, DAY0};

    /// Eight seconds of a made-up market in the venue's form (`made.rs`): the day's file, and its trades.
    fn files() -> &'static (Vec<u8>, String) {
        static FILES: std::sync::OnceLock<(Vec<u8>, String)> = std::sync::OnceLock::new();
        FILES.get_or_init(|| {
            let (book, trades) = made::book_and_trades();
            (made::gz(&made::tar("MADE-USDT-SWAP-L2orderbook-400lv-2026-12-09.data", book.as_bytes())), trades)
        })
    }
    fn tar() -> &'static [u8] { &files().0 }

    fn prints() -> Vec<Print> {
        let mut out = Vec::new();
        read_prints(files().1.as_bytes(), DAY0, DAY0 + DAY, 1.0, &mut out).unwrap();
        out
    }

    /// The file's lines, unpacked.
    fn lines() -> Vec<Vec<u8>> {
        let mut text = Vec::new();
        tar_first(flate2::read::MultiGzDecoder::new(tar())).unwrap().read_to_end(&mut text).unwrap();
        text.split(|b| *b == b'\n').filter(|l| !l.is_empty()).map(|l| l.to_vec()).collect()
    }

    /// The book after every line with a time up to `t`, applied one by one with nothing merged.
    fn plain(lines: &[Vec<u8>], t: i64) -> (Vec<(f64, f64)>, Vec<(f64, f64)>) {
        let (mut bids, mut asks) = (BTreeMap::<u64, f64>::new(), BTreeMap::<u64, f64>::new());
        for l in lines {
            let v: Value = serde_json::from_slice(l).unwrap();
            if v["ts"].as_str().unwrap().parse::<i64>().unwrap() > t {
                break;
            }
            if v["action"] == "snapshot" {
                bids.clear();
                asks.clear();
            }
            for (side, book) in [("bids", &mut bids), ("asks", &mut asks)] {
                for lv in v[side].as_array().unwrap() {
                    let (p, s): (f64, f64) = (lv[0].as_str().unwrap().parse().unwrap(), lv[1].as_str().unwrap().parse().unwrap());
                    if s > 0.0 { book.insert(p.to_bits(), s); } else { book.remove(&p.to_bits()); }
                }
            }
        }
        (bids.iter().rev().map(|(k, s)| (f64::from_bits(*k), *s)).collect(), asks.iter().map(|(k, s)| (f64::from_bits(*k), *s)).collect())
    }

    fn day(steps: (i64, i64)) -> (Vec<Event>, BookGot) {
        let mut ev = Vec::new();
        let got = read_day(tar(), prints(), 1.0, steps, &mut |e| { ev.push(e); Ok(()) }, &mut |_, _| {}, &AtomicBool::new(false)).unwrap();
        (ev, got)
    }

    #[test]
    fn the_newest_day_waits_for_its_trades() {
        let day = |k: i64| BookDay { day: k * DAY, bytes: 1, url: String::new() };
        let left = |traded: &[i64]| { let mut v = vec![day(1), day(2), day(3)]; with_trades(&mut v, traded); v.iter().map(|d| d.day / DAY).collect::<Vec<_>>() };
        let at = |k: i64| k * DAY - 8 * crate::HOUR; // a file of trades starts at 16:00 the day before
        assert_eq!(left(&[at(2), at(3)]), [1, 2], "the last 8 hours of day 3 are in a file that is not there yet");
        assert_eq!(left(&[at(2), at(3), at(4)]), [1, 2, 3]);
        assert_eq!(left(&[at(2)]), [1]);
        assert_eq!(left(&[]), [1, 2, 3]);
    }

    #[test]
    fn a_day_becomes_a_recording_whose_book_is_the_files_book_at_every_moment() {
        let lines = lines();
        assert!(lines.len() > 400, "{}", lines.len());
        let (ev, got) = day((STEP, WHOLE_EVERY));
        // the file begins with 400 levels a side, three milliseconds after midnight
        let (first_bids, first_asks) = plain(&lines, DAY0 + 3);
        assert_eq!((first_bids.len(), first_asks.len()), (400, 400));
        // the recording begins with the whole book of its first moment: levels that left in that moment are not in it
        let Event::Book { t, bids, asks } = &ev[0] else { panic!("the first event is not a book") };
        // the snapshot is 3 ms after midnight; the moment it opens is stamped with its last line, inside 100 ms
        assert!(*t >= DAY0 + 3 && *t < DAY0 + 100, "{t}");
        let (then_bids, then_asks) = plain(&lines, *t);
        assert_eq!((bids, asks), (&then_bids, &then_asks));
        assert!(bids[0].0 > bids[1].0 && asks[0].0 < asks[1].0 && bids[0].0 < asks[0].0);
        assert_eq!((got.from, got.events, got.cancelled), (*t, ev.len() as u64, false));
        // times never go back
        assert!(ev.windows(2).all(|w| w[0].t() <= w[1].t()));
        // at the end of every moment the book is the file's book of that instant, level for level, and not crossed
        let mut book = Book::default();
        let mut moments = 0;
        for (i, e) in ev.iter().enumerate() {
            book.apply(e);
            let end = ev.get(i + 1).is_none_or(|n| n.t() != e.t());
            if end && !matches!(e, Event::Trade { .. }) {
                let (bids, asks) = plain(&lines, e.t());
                assert_eq!((book.bids(1000), book.asks(1000)), (bids, asks), "at {}", e.t());
                assert!(!book.crossed());
                moments += 1;
            }
        }
        // the file's lines come every 10 or 20 ms: far fewer moments than lines, one every 100 ms
        assert!(moments * 3 < lines.len() && moments > 30, "{moments} moments of {} lines", lines.len());
        // a level that changed and came back inside one moment is not written at all
        let levels = ev.iter().filter(|e| matches!(e, Event::Level { .. })).count();
        let written: usize = lines.iter().skip(1).map(|l| { let v: Value = serde_json::from_slice(l).unwrap(); v["asks"].as_array().unwrap().len() + v["bids"].as_array().unwrap().len() }).sum();
        assert!(levels < written, "{levels} of {written}");
    }

    #[test]
    fn the_trades_of_the_day_are_in_it_in_order_and_at_the_books_edge() {
        let all = prints();
        assert!(all.len() > 20, "{}", all.len());
        let (ev, got) = day((STEP, WHOLE_EVERY));
        let last = ev.iter().rev().find(|e| !matches!(e, Event::Trade { .. })).unwrap().t();
        // every trade from the first book on is there once, with its own time
        let inside: Vec<Print> = all.iter().copied().filter(|p| p.0 > got.from).collect();
        let written: Vec<Print> = ev.iter().filter_map(|e| match e { Event::Trade { t, price, size, side, hidden } => Some((*t, *price, *size, *side, *hidden)), _ => None }).collect();
        assert_eq!(written, inside);
        assert_eq!(got.trades as usize, inside.len());
        // a trade is written before the book of the moment that holds it
        let mut book = Book::default();
        let (mut at_edge, mut seen) = (0, 0);
        for e in &ev {
            if let Event::Trade { t, price, side, .. } = e {
                if *t <= last {
                    seen += 1;
                    let edge = if *side > 0 { book.ask() } else { book.bid() };
                    if edge.is_some_and(|x| x.0 == *price) { at_edge += 1; }
                }
            }
            book.apply(e);
        }
        // most print at the edge of the book of the moment before; the rest walked deeper inside the same 100 ms
        assert!(at_edge * 10 >= seen * 6, "{at_edge} of {seen}");
    }

    #[test]
    fn a_trade_with_a_hidden_order_is_known_as_one() {
        let read = |csv: &str| { let mut out = Vec::new(); read_prints(csv.as_bytes(), 0, DAY, 0.1, &mut out).unwrap(); out };
        let csv = "instrument_name,trade_id,side,price,size,created_time,source\r\nX,1,buy,2.5,30,100,0\r\nX,2,sell,2.4,20,101,1\r\n";
        assert_eq!(read(csv), [(100, 2.5, 3.0, 1, false), (101, 2.4, 2.0, -1, true)]);
        // a file from before the venue wrote it: none is known to be one
        assert_eq!(read("instrument_name,trade_id,side,price,size,created_time\nX,1,buy,2.5,30,100\n"), [(100, 2.5, 3.0, 1, false)]);
        // and it reaches the recording
        let mut all = prints();
        for (i, p) in all.iter_mut().enumerate() { p.4 = i % 3 == 0; }
        let mut ev = Vec::new();
        read_day(tar(), all.clone(), 1.0, (STEP, WHOLE_EVERY), &mut |e| { ev.push(e); Ok(()) }, &mut |_, _| {}, &AtomicBool::new(false)).unwrap();
        let first = ev[0].t();
        let want: Vec<(i64, bool)> = all.iter().filter(|p| p.0 > first).map(|p| (p.0, p.4)).collect();
        let got: Vec<(i64, bool)> = ev.iter().filter_map(|e| if let Event::Trade { t, hidden, .. } = e { Some((*t, *hidden)) } else { None }).collect();
        assert_eq!(got, want);
        assert!(got.iter().any(|x| x.1) && got.iter().any(|x| !x.1));
    }

    #[test]
    fn a_whole_book_comes_again_and_sizes_are_in_coins() {
        // a whole book every second of the venue's time instead of every minute
        let (ev, _) = day((STEP, 1_000));
        let books: Vec<i64> = ev.iter().filter_map(|e| if let Event::Book { t, .. } = e { Some(*t) } else { None }).collect();
        assert!(books.len() >= 3, "{books:?}");
        assert!(books.windows(2).all(|w| w[1] - w[0] >= 1_000 && w[1] - w[0] < 1_200), "{books:?}");
        // every whole book is the file's book of its instant
        let lines = lines();
        for e in &ev {
            if let Event::Book { t, bids, asks } = e {
                assert_eq!((bids.clone(), asks.clone()), plain(&lines, *t), "at {t}");
            }
        }
        // a contract of 0.01 coins: every size is a hundredth
        let mut small = Vec::new();
        read_day(tar(), Vec::new(), 0.01, (STEP, WHOLE_EVERY), &mut |e| { small.push(e); Ok(()) }, &mut |_, _| {}, &AtomicBool::new(false)).unwrap();
        let (one, _) = day((STEP, WHOLE_EVERY));
        let (Event::Book { bids: a, .. }, Event::Book { bids: b, .. }) = (&one[0], &small[0]) else { panic!() };
        assert!((a[0].1 * 0.01 - b[0].1).abs() < 1e-12 && a[0].0 == b[0].0);
    }

    #[test]
    fn a_file_that_is_cut_or_stopped_says_so() {
        // the connection breaks in the middle: not a day, and not "the venue's file is wrong"
        let cut = read_day(&tar()[..tar().len() / 2], Vec::new(), 1.0, (STEP, WHOLE_EVERY), &mut |_| Ok(()), &mut |_, _| {}, &AtomicBool::new(false));
        assert!(matches!(cut, Err(Error::Offline(_))), "{cut:?}");
        // not an archive at all
        let junk = read_day(&b"hello"[..], Vec::new(), 1.0, (STEP, WHOLE_EVERY), &mut |_| Ok(()), &mut |_, _| {}, &AtomicBool::new(false));
        assert!(matches!(junk, Err(Error::Shape(_)) | Err(Error::Offline(_))), "{junk:?}");
        // the disk is full: the failure is the disk's
        let full = read_day(tar(), Vec::new(), 1.0, (STEP, WHOLE_EVERY), &mut |_| Err(std::io::Error::other("no space")), &mut |_, _| {}, &AtomicBool::new(false));
        assert!(matches!(full, Err(Error::Io(_))), "{full:?}");
    }

    #[test]
    fn the_lists_of_daily_files() {
        let v: Value = serde_json::from_str(r#"[{"dateAggrType":"daily","details":[{"instFamily":"SOL-USDT","groupSizeMB":"364.29","groupDetails":[
            {"dateTs":"1796774400000","filename":"SOL-USDT-SWAP-L2orderbook-400lv-2026-12-09.tar.gz","sizeMB":"185.1","url":"https://static.okx.com/cdn/okx/match/orderbook/pro/L2/400lv/daily/20261209/SOL-USDT-SWAP-L2orderbook-400lv-2026-12-09.tar.gz"},
            {"dateTs":"1796688000000","filename":"SOL-USDT-SWAP-L2orderbook-400lv-2026-12-08.tar.gz","sizeMB":"179.19","url":"https://static.okx.com/x.tar.gz"},
            {"dateTs":"1796688000000","filename":"SOLX-USDT-SWAP-L2orderbook-400lv-2026-12-08.tar.gz","sizeMB":"1","url":"https://static.okx.com/y.tar.gz"},
            {"dateTs":"1796688000000","filename":"SOL-USDT-SWAP-L2orderbook-400lv-2026-12-08.tar.gz","sizeMB":"1","url":"http://plain.example/z.tar.gz"}]}]}]"#).unwrap();
        let days = parse_daily(&v, "SOL-USDT-SWAP");
        assert_eq!(days.len(), 2);
        assert_eq!((days[0].0, days[0].2), (DAY0, 185.1));
        assert_eq!(path_of(&days[0].1), "/cdn/okx/match/orderbook/pro/L2/400lv/daily/20261209/SOL-USDT-SWAP-L2orderbook-400lv-2026-12-09.tar.gz");
        assert_eq!(path_of("https://static.okx.com/a/b.zip?v=1001"), "/a/b.zip");
        // a header cell of an old file also carries Chinese words, and the order of the columns is the header's
        let mut out = Vec::new();
        let csv = "\u{feff}交易对/instrument_name,成交id/trade_id,price/价格,side/方向,size/数量,created_time/时间\r\nBTC-USDT-SWAP,1,47301.1,SELL,12,1796774400500\r\nBTC-USDT-SWAP,2,47301.2,buy,3,1796774399999\r\n\r\n";
        read_prints(csv.as_bytes(), DAY0, DAY0 + HOUR, 0.01, &mut out).unwrap();
assert_eq!(out.len(), 1);
        assert_eq!((out[0].0, out[0].1, out[0].3), (DAY0 + 500, 47301.1, -1));
        assert!((out[0].2 - 0.12).abs() < 1e-12);
        assert!(matches!(read_prints(&b"a,b,c\n1,2,3\n"[..], 0, 1, 1.0, &mut Vec::new()), Err(Error::Shape(_))));
    }
}
