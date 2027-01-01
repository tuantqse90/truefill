//! The store: a folder of bars, funding and extra series. Nothing about the user is ever written in it.
//!
//! ```text
//! {root}/markets/{venue}/list.json                the last market list of the venue, with its time
//! {root}/markets/{venue}/{symbol}/{tf}.bars       48-byte records: time ms, open, high, low, close, volume (coins)
//! {root}/markets/{venue}/{symbol}/funding.bin     16-byte records: time ms, percent
//! {root}/markets/{venue}/{symbol}/funding.way     which reading of the venue's funding that is (no file: the first)
//! {root}/markets/{venue}/{symbol}/funding.from    from which candle on the venue was asked for all of it (no file: not to its end)
//! {root}/markets/{venue}/{symbol}/x_{key}.bin     16-byte records: time ms, value (an extra series: f2, ...)
//! {root}/markets/{venue}/{symbol}/x_{key}{tf}.bin the same for a figure kept a timeframe at a time (oi1h, buy5m, ...)
//! {root}/markets/{venue}/{symbol}/figures_{tf}.json  what was asked of the venues those figures come from ([`Asked`])
//! {root}/binance.banned                           "banned until", when Binance blocked this address
//! ```
//!
//! Every number is a little-endian `f64`. Records are sorted by time and no time is there twice. A file is never
//! changed in place: the new content is written beside it and renamed over it, so a crash leaves the old file or
//! the new one, never half of each. Each timeframe is kept as it was downloaded.
//!
//! A symbol becomes a folder name that is safe on every file system and reads back exactly: capital letters,
//! digits, `_` and `-` stay, every other byte is written `%XX` (`kPEPE` is `%6BPEPE`, so it cannot collide with a
//! `KPEPE` on a disk that ignores case).

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use truefill_core::Data;

use crate::net::{lock, now_ms, set_state_dir};
use crate::{floor_to, step_ms, Bar, Error, Market, HOUR, MINUTE, TIMEFRAMES};

const BAR_BYTES: usize = 48;
const POINT_BYTES: usize = 16;
/// The figures a venue gives for bars of one length, kept a timeframe at a time: what was downloaded for the 5 minute bars
/// of a market never changes a test on its hours.
pub(crate) const BY_TF: [&str; 7] = ["oi", "ls", "top", "buy", "sell", "pr", "c2"];
/// Of these, the ones that ADD UP inside a bar. Of every other series but `f2` a bar takes the last point.
const SUM_KEYS: [&str; 2] = ["buy", "sell"];
/// Two payments of the second venue further apart than this have a hole between them: no venue settles less often than
/// every 8 hours.
const QUIET_MS: i64 = 9 * HOUR;

/// One writer at a time in the process: two merges of one file must not lose each other's bars.
static WRITE: Mutex<()> = Mutex::new(());

/// A run of missing bars: `from` and `to` are the open times of the first and the last bar that is not there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Gap {
    pub from: i64,
    pub to: i64,
    pub bars: usize,
}

/// One market on one timeframe as it is on disk.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Held {
    pub venue: String,
    pub symbol: String,
    pub tf: String,
    /// How many bars.
    pub bars: usize,
    /// Open time of the first and of the last bar.
    pub first: i64,
    pub last: i64,
    /// Size of the bars file.
    pub bytes: u64,
    /// Runs of missing bars between the first and the last.
    pub gaps: Vec<Gap>,
    /// Whether the market has funding on disk.
    pub funding: bool,
    /// The extra series the market has on disk by name (`oi`, `ls`, ...), whatever timeframe they were kept for.
    pub series: Vec<String>,
    /// When the bars file was last written.
    pub updated_ms: i64,
}

#[derive(Serialize, Deserialize)]
struct MarketList {
    t: i64,
    markets: Vec<Market>,
}

/// Why the figures of one venue are not there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "why", content = "text", rename_all = "snake_case")]
pub enum NoFigures {
    /// The venue lists no perpetual of the coin.
    NoMarket,
    /// It lists one under the same letters whose price is another coin's.
    OtherCoin,
    /// It did not answer, in its own words.
    Refused(String),
}

/// What was asked of the venues that give the figures of one timeframe of a market (`figures.rs`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Asked {
    /// When they were last asked.
    pub t: i64,
    /// By series: the earliest bar it was asked for. What is not on disk after it, the venue does not have.
    #[serde(default)]
    pub from: BTreeMap<String, i64>,
    /// By venue: why it gave nothing the last time.
    #[serde(default)]
    pub none: BTreeMap<String, NoFigures>,
}

/// A candle file [`Store::mend`] found damaged: how many bars are still there and how many could not be read.
#[derive(Clone, Debug, PartialEq)]
pub struct Damaged {
    pub venue: String,
    pub symbol: String,
    pub tf: String,
    pub kept: usize,
    pub lost: usize,
}

/// The data folder.
#[derive(Clone, Debug)]
pub struct Store {
    root: PathBuf,
}

impl Store {
    /// Opens the folder, creating it when it is not there. It also becomes the place where a venue's ban is
    /// remembered across restarts, so open the store before the first call to a venue: only then does a ban from
    /// an earlier run stop the calls of this one.
    pub fn open(root: impl Into<PathBuf>) -> Store {
        let root = root.into();
        let _ = fs::create_dir_all(root.join("markets"));
        set_state_dir(&root);
        Store { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    // ---- paths ---------------------------------------------------------------------------------------------

    fn venue_dir(&self, venue: &str) -> Result<PathBuf, Error> {
        let ok = !venue.is_empty() && venue.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-'));
        if !ok {
            return Err(Error::Unknown(format!("\"{venue}\" is not the name of a venue.")));
        }
        Ok(self.root.join("markets").join(venue))
    }

    fn market_dir(&self, venue: &str, symbol: &str) -> Result<PathBuf, Error> {
        if symbol.is_empty() || symbol.len() > 80 {
            return Err(Error::Unknown("A market needs a name of 1 to 80 bytes.".into()));
        }
        Ok(self.venue_dir(venue)?.join(enc_symbol(symbol)))
    }

    fn bars_file(&self, venue: &str, symbol: &str, tf: &str) -> Result<PathBuf, Error> {
        step_of(tf)?;
        Ok(self.market_dir(venue, symbol)?.join(format!("{tf}.bars")))
    }

    fn series_file(&self, venue: &str, symbol: &str, key: &str) -> Result<PathBuf, Error> {
        let ok = !key.is_empty() && key.len() <= 24 && key.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9'));
        if !ok {
            return Err(Error::Unknown(format!("\"{key}\" cannot name a series: small letters and digits only.")));
        }
        if key == "f" {
            return Err(Error::Unknown("\"f\" is the market's own funding, which has its own file (merge_funding).".into()));
        }
        Ok(self.market_dir(venue, symbol)?.join(format!("x_{key}.bin")))
    }

    /// An I/O failure as an error that names the file by its place in the store, not on the disk.
    fn io(&self, path: &Path, e: io::Error) -> Error {
        let place = path.strip_prefix(&self.root).unwrap_or(path);
        Error::Io(format!("{}: {e}", place.display()))
    }

    fn read_bars(&self, path: &Path) -> Result<Vec<Bar>, Error> {
        let rows = read_rows::<6>(path).map_err(|e| self.io(path, e))?;
        Ok(rows.into_iter().map(|r| Bar { t: r[0] as i64, o: r[1], h: r[2], l: r[3], c: r[4], v: r[5] }).collect())
    }

    fn read_points(&self, path: &Path) -> Result<Vec<(i64, f64)>, Error> {
        let rows = read_rows::<2>(path).map_err(|e| self.io(path, e))?;
        Ok(rows.into_iter().map(|r| (r[0] as i64, r[1])).collect())
    }

    fn merge_points(&self, path: &Path, points: &[(i64, f64)]) -> Result<usize, Error> {
        let new = sort_unique(points.iter().copied().filter(|p| p.1.is_finite()).collect(), |p| p.0);
        if new.is_empty() {
            return Ok(0);
        }
        let _w = lock(&WRITE);
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| self.io(dir, e))?;
        }
        let old = self.read_points(path)?;
        let (all, added) = merge_sorted(&old, &new, |p| p.0);
        let bytes: Vec<u8> = all.iter().flat_map(|p| [(p.0 as f64).to_le_bytes(), p.1.to_le_bytes()].concat()).collect();
        write_atomic(path, &bytes).map_err(|e| self.io(path, e))?;
        Ok(added)
    }

    // ---- what is on disk -----------------------------------------------------------------------------------

    /// Every (venue, symbol, timeframe) on disk, by venue, then symbol, then timeframe from the shortest.
    pub fn held(&self) -> Vec<Held> {
        let mut out = Vec::new();
        let names = |dir: &Path| -> Vec<String> {
            let mut v: Vec<String> = fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.path().is_dir()).filter_map(|e| e.file_name().into_string().ok()).collect();
            v.sort();
            v
        };
        let markets = self.root.join("markets");
        for venue in names(&markets) {
            for folder in names(&markets.join(&venue)) {
                let Some(symbol) = dec_symbol(&folder) else { continue };
                out.extend(TIMEFRAMES.iter().filter_map(|tf| self.info(&venue, &symbol, tf)));
            }
        }
        out
    }

    /// Candle files of which a part can not be read (a disk fault, a copy that stopped halfway): the file as it was is
    /// put aside as `<tf>.bars.damaged-<ms>`, the bars before the fault stay, and the next update brings the rest
    /// again. Reads every file once, so it is for the start of the app. Answers what each one lost.
    pub fn mend(&self) -> Vec<Damaged> {
        let mut out = Vec::new();
        let dirs = |p: &Path| -> Vec<PathBuf> { fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect() };
        for venue in dirs(&self.root.join("markets")) {
            for market in dirs(&venue) {
                let name = |p: &Path| p.file_name().and_then(|n| n.to_str()).map(String::from);
                let (Some(v), Some(symbol)) = (name(&venue), name(&market).and_then(|n| dec_symbol(&n))) else { continue };
                for tf in TIMEFRAMES {
                    let path = market.join(format!("{tf}.bars"));
                    let _w = lock(&WRITE);
                    let (Ok(meta), Ok(bars)) = (fs::metadata(&path), self.read_bars(&path)) else { continue };
                    let held = meta.len() as usize / BAR_BYTES;
                    if bars.len() >= held { continue; }
                    let ms = std::time::SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
                    if fs::rename(&path, market.join(format!("{tf}.bars.damaged-{ms}"))).is_err() { continue; }
                    if !bars.is_empty() && write_atomic(&path, &bar_bytes(&bars)).is_err() { continue; }
                    out.push(Damaged { venue: v.clone(), symbol: symbol.clone(), tf: tf.to_string(), kept: bars.len(), lost: held - bars.len() });
                }
            }
        }
        out
    }

    /// Whether there is a file of bars of this timeframe.
    pub(crate) fn holds(&self, venue: &str, symbol: &str, tf: &str) -> bool {
        self.bars_file(venue, symbol, tf).is_ok_and(|p| p.is_file())
    }

    /// The timeframe [`Store::data`] reads a market's bars from: the one asked for, or the longest shorter one it is built from.
    pub fn read_from(&self, venue: &str, symbol: &str, tf: &str) -> Option<&'static str> {
        let step = step_ms(tf)?;
        TIMEFRAMES.into_iter().rev().filter(|t| step_ms(t).is_some_and(|s| s <= step && step % s == 0)).find(|t| self.holds(venue, symbol, t))
    }

    /// One market on one timeframe, `None` when it has no bar on disk.
    pub fn info(&self, venue: &str, symbol: &str, tf: &str) -> Option<Held> {
        let step = step_ms(tf)?;
        let path = self.bars_file(venue, symbol, tf).ok()?;
        let meta = fs::metadata(&path).ok()?;
        let bars = self.read_bars(&path).ok()?;
        let (first, last) = (bars.first()?.t, bars.last()?.t);
        let times: Vec<i64> = bars.iter().map(|b| b.t).collect();
        let funding = fs::metadata(path.with_file_name("funding.bin")).map(|m| m.len() >= POINT_BYTES as u64).unwrap_or(false);
        let updated_ms = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(0);
        Some(Held { venue: venue.to_string(), symbol: symbol.to_string(), tf: tf.to_string(), bars: bars.len(), first, last, bytes: meta.len(),
            gaps: gaps_in(&times, step), funding, series: self.series_names(venue, symbol), updated_ms })
    }

    /// Up to when the bars [`Store::data`] gives are whole: one that ends later was still forming when it was saved. For a timeframe with a
    /// file of its own that is when the file was written, for one built from a shorter one the end of its last whole bar.
    pub fn whole_to(&self, venue: &str, symbol: &str, tf: &str) -> Option<i64> {
        let saved = |tf: &str| -> Option<i64> {
            let at = fs::metadata(self.bars_file(venue, symbol, tf).ok()?).ok()?.modified().ok()?;
            Some(at.duration_since(UNIX_EPOCH).ok()?.as_millis() as i64)
        };
        if let Some(at) = saved(tf) { return Some(at); }
        let step = step_ms(tf)?;
        TIMEFRAMES.iter().rev().filter_map(|x| Some((*x, step_ms(x)?))).filter(|(_, s)| *s < step && step % s == 0).find_map(|(x, s)| {
            let last = self.bars(venue, symbol, x).ok()?.last()?.t;
            Some(if last + s <= saved(x)? { last + s } else { last })
        })
    }

    /// A number that changes when anything [`Store::data`] reads for this market changes on disk: the bars of this
    /// timeframe, the market's funding, its extra series. 0 when the timeframe has no file of its own (it is built
    /// from a shorter one), which a caller takes as "read it again".
    pub fn stamp(&self, venue: &str, symbol: &str, tf: &str) -> u64 {
        let Ok(bars) = self.bars_file(venue, symbol, tf) else { return 0 };
        if !bars.is_file() { return 0; }
        let Some(dir) = bars.parent() else { return 0 };
        let mut files: Vec<PathBuf> = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path())
            .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n == "funding.bin" || (n.starts_with("x_") && n.ends_with(".bin")))).collect();
        files.sort();
        files.push(bars);
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut mix = |x: u64| h = (h ^ x).wrapping_mul(0x0000_0100_0000_01b3);
        for f in &files {
            let Ok(meta) = fs::metadata(f) else { continue };
            for b in f.file_name().and_then(|n| n.to_str()).unwrap_or("").bytes() { mix(b as u64); }
            mix(meta.len());
            mix(meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos() as u64).unwrap_or(0));
        }
        h.max(1)
    }

    /// The bars of one timeframe as stored, sorted by time. Empty when there are none.
    pub fn bars(&self, venue: &str, symbol: &str, tf: &str) -> Result<Vec<Bar>, Error> {
        self.read_bars(&self.bars_file(venue, symbol, tf)?)
    }

    /// One market for the engine: bars, funding per bar as `x["f"]`, and every stored extra series as `x[key]`.
    /// A market with no bars on disk (and no shorter timeframe to build them from) comes back empty: `n == 0`.
    ///
    /// * Bars: the timeframe as stored. When it is not on disk it is built from the longest stored shorter one
    ///   (4h from 1h, 5m from 1m): open of the first bar, highest high, lowest low, close of the last, volumes
    ///   added. A bucket with a hole inside is built from what is there, and so is the last one, still forming.
    ///   Only a FIRST bucket whose start is missing is left out, since its open would not be the bucket's open.
    /// * `f`: a funding event at time `t` belongs to the bar with `open <= t < open + step`, and a bar's `f` is
    ///   the sum of its events: 0 when it has none, never NaN. Left out when the market has no funding on disk.
    /// * `f2` adds up the same way, but where it is not known (before the first point, after the last, in a silence no
    ///   venue's payments leave) a bar is NaN. `buy` and `sell` add up the points a bar has, NaN when it has none. Of
    ///   every other series a bar takes the LAST point in `[open, open + step)`, NaN when none.
    /// * The figures of [`BY_TF`] are the ones kept for the timeframe the bars were read from.
    pub fn data(&self, venue: &str, symbol: &str, tf: &str) -> Result<Data, Error> {
        let step = step_of(tf)?;
        let (mut bars, mut read) = (self.bars(venue, symbol, tf)?, tf);
        if bars.is_empty() {
            for shorter in TIMEFRAMES.iter().rev() {
                let s = step_ms(shorter).unwrap_or(step);
                if s < step && step % s == 0 {
                    bars = aggregate(&self.bars(venue, symbol, shorter)?, step);
                    if !bars.is_empty() {
                        read = *shorter;
                        break;
                    }
                }
            }
        }
        if bars.is_empty() {
            // Not on disk is not a failure: the answer is a market with no bars (`n == 0`), as `bars` answers an
            // empty list. The caller says "not downloaded yet" in its own words.
            return Ok(Data::default());
        }
        let col = |f: fn(&Bar) -> f64| -> Vec<f64> { bars.iter().map(f).collect() };
        let times: Vec<i64> = bars.iter().map(|b| b.t).collect();
        let mut d = Data::new(times.clone(), col(|b| b.o), col(|b| b.h), col(|b| b.l), col(|b| b.c), col(|b| b.v));
        let funding = self.funding(venue, symbol)?;
        if !funding.is_empty() {
            d.x.insert("f".to_string(), sum_per_bar(&times, step, &funding, false));
        }
        for key in self.series_names(venue, symbol) {
            let points = self.figure(venue, symbol, &key, read)?;
            if points.is_empty() {
                continue;
            }
            let s = match key.as_str() {
                "f2" => sum_per_bar(&times, step, &points, true),
                k if SUM_KEYS.contains(&k) => add_per_bar(&times, step, &points),
                _ => last_per_bar(&times, step, &points),
            };
            d.x.insert(key, s);
        }
        Ok(d)
    }

    /// The points of a series for the bars of one timeframe: the ones kept for it, after what an older version kept
    /// for all of them.
    fn figure(&self, venue: &str, symbol: &str, key: &str, tf: &str) -> Result<Vec<(i64, f64)>, Error> {
        let mut points = self.series(venue, symbol, key)?;
        if BY_TF.contains(&key) {
            let own = self.series(venue, symbol, &by_tf(key, tf))?;
            if let Some(first) = own.first() {
                points.retain(|p| p.0 < first.0);
            }
            points.extend(own);
        }
        Ok(points)
    }

    /// Runs of missing bars between the first and the last bar held.
    pub fn gaps(&self, venue: &str, symbol: &str, tf: &str) -> Vec<Gap> {
        let (Some(step), Ok(bars)) = (step_ms(tf), self.bars(venue, symbol, tf)) else { return Vec::new() };
        gaps_in(&bars.iter().map(|b| b.t).collect::<Vec<_>>(), step)
    }

    // ---- writing -------------------------------------------------------------------------------------------

    /// Adds bars to a timeframe: the file stays sorted by time, a bar already there is replaced (of two given
    /// bars with one time the later in the slice stays). Returns how many bars were not there before.
    pub fn merge(&self, venue: &str, symbol: &str, tf: &str, bars: &[Bar]) -> Result<usize, Error> {
        let path = self.bars_file(venue, symbol, tf)?;
        let new = sort_unique(bars.to_vec(), |b| b.t);
        if new.is_empty() {
            return Ok(0);
        }
        let _w = lock(&WRITE);
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| self.io(dir, e))?;
        }
        // A download hands pages oldest first, so nearly every merge only adds bars after the last one: the file
        // is then copied (a clone on APFS, which costs nothing) and the page appended to the copy.
        if last_time(&path, BAR_BYTES).is_some_and(|last| new[0].t > last) {
            append_atomic(&path, &bar_bytes(&new)).map_err(|e| self.io(&path, e))?;
            return Ok(new.len());
        }
        let old = self.read_bars(&path)?;
        let (all, added) = merge_sorted(&old, &new, |b| b.t);
        write_atomic(&path, &bar_bytes(&all)).map_err(|e| self.io(&path, e))?;
        Ok(added)
    }

    /// Adds funding events `(time ms, percent)`, as [`crate::Venue::funding`] returns them. An event already
    /// there (same time) is replaced. Returns how many were not there before.
    pub fn merge_funding(&self, venue: &str, symbol: &str, events: &[(i64, f64)]) -> Result<usize, Error> {
        let path = self.market_dir(venue, symbol)?.join("funding.bin");
        self.merge_points(&path, events)
    }

    /// Puts right a store written before 11 Dec 2026. Until then a Lighter payment was filed under the venue's own
    /// stamp, an hour on the clock, which put it on the bar AFTER the one that paid. Every such record of every
    /// Lighter market moves one minute back, where the client files it now; the `f2` series packed with the sample
    /// (the other venue's funding) was filed the same way and moves with it. Where a record is already there (the
    /// same payment, written since), that one stays. No record of these files sits on the hour afterwards, so
    /// running it again changes nothing. Returns how many records moved.
    pub fn refile_hour_stamps(&self) -> Result<usize, Error> {
        let _w = lock(&WRITE);
        let mut moved = 0;
        let dir = self.root.join("markets").join("lighter");
        for market in fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
            for path in [market.join("funding.bin"), market.join("x_f2.bin")] {
                let old = match self.read_points(&path) { Ok(v) if v.iter().any(|p| p.0 % HOUR == 0) => v, _ => continue };
                let kept: Vec<(i64, f64)> = old.iter().copied().filter(|p| p.0 % HOUR != 0).collect();
                let late: Vec<(i64, f64)> = old.iter().filter(|p| p.0 % HOUR == 0).map(|p| (p.0 - MINUTE, p.1)).collect();
                moved += late.len();
                // `merge_sorted` lets the second list win: the records already filed the new way are the second
                let (all, _) = merge_sorted(&late, &kept, |p| p.0);
                let bytes: Vec<u8> = all.iter().flat_map(|p| [(p.0 as f64).to_le_bytes(), p.1.to_le_bytes()].concat()).collect();
                write_atomic(&path, &bytes).map_err(|e| self.io(&path, e))?;
            }
        }
        Ok(moved)
    }

    /// In which of the client's ways ([`crate::Venue::funding_way`]) the funding on disk was read. No note of it is the first.
    pub(crate) fn funding_way(&self, venue: &str, symbol: &str) -> Result<u32, Error> {
        let path = self.market_dir(venue, symbol)?.join("funding.way");
        Ok(fs::read_to_string(path).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(1))
    }

    pub(crate) fn note_funding_way(&self, venue: &str, symbol: &str, way: u32) -> Result<(), Error> {
        let path = self.market_dir(venue, symbol)?.join("funding.way");
        let _w = lock(&WRITE);
        // a market with no folder has nothing on disk that was read in any way
        if !path.parent().is_some_and(|d| d.is_dir()) { return Ok(()); }
        write_atomic(&path, way.to_string().as_bytes()).map_err(|e| self.io(&path, e))
    }

    /// From which time on the venue has been asked for all the funding of a market's candles. None while a download is under way, after
    /// one that did not come to its end, and for a store of 0.1.7 or older.
    pub fn funding_from(&self, venue: &str, symbol: &str) -> Result<Option<i64>, Error> {
        let path = self.market_dir(venue, symbol)?.join("funding.from");
        Ok(fs::read_to_string(path).ok().and_then(|s| s.trim().parse().ok()))
    }

    pub fn note_funding_from(&self, venue: &str, symbol: &str, from: Option<i64>) -> Result<(), Error> {
        let path = self.market_dir(venue, symbol)?.join("funding.from");
        let _w = lock(&WRITE);
        match from {
            // a market with no folder has no candles either
            Some(_) if !path.parent().is_some_and(|d| d.is_dir()) => Ok(()),
            Some(t) => write_atomic(&path, t.to_string().as_bytes()).map_err(|e| self.io(&path, e)),
            None => match fs::remove_file(&path) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(self.io(&path, e)), _ => Ok(()) },
        }
    }

    /// The funding events of a market, sorted by time. Empty when there are none.
    pub fn funding(&self, venue: &str, symbol: &str) -> Result<Vec<(i64, f64)>, Error> {
        self.read_points(&self.market_dir(venue, symbol)?.join("funding.bin"))
    }

    /// Adds points `(time ms, value)` to an extra series of a market: `f2`, or a figure of one timeframe ([`by_tf`]:
    /// `oi1h`, `buy5m`, ...). The key is small letters and digits only. A point already there (same time) is replaced,
    /// a point that is not a number is left out. Returns how many were not there before.
    pub fn merge_series(&self, venue: &str, symbol: &str, key: &str, points: &[(i64, f64)]) -> Result<usize, Error> {
        let path = self.series_file(venue, symbol, key)?;
        self.merge_points(&path, points)
    }

    /// The points of an extra series, sorted by time. Empty when there are none.
    pub fn series(&self, venue: &str, symbol: &str, key: &str) -> Result<Vec<(i64, f64)>, Error> {
        self.read_points(&self.series_file(venue, symbol, key)?)
    }

    /// The extra series a market has on disk, by their files' keys (`f2`, `oi1h`, `oi5m`).
    pub fn series_keys(&self, venue: &str, symbol: &str) -> Vec<String> {
        let Ok(dir) = self.market_dir(venue, symbol) else { return Vec::new() };
        let mut keys: Vec<String> = fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok())
            .filter_map(|name| name.strip_prefix("x_").and_then(|n| n.strip_suffix(".bin")).map(str::to_string))
            .filter(|key| self.series_file(venue, symbol, key).is_ok())
            .collect();
        keys.sort();
        keys
    }

    /// The same by the names the indicators read them under, each once (`f2`, `oi`).
    pub fn series_names(&self, venue: &str, symbol: &str) -> Vec<String> {
        let mut names: Vec<String> = self.series_keys(venue, symbol).iter().map(|k| plain(k).to_string()).collect();
        names.sort();
        names.dedup();
        names
    }

    /// What was asked of the venues that give the figures of this timeframe, `None` before the first time.
    pub fn asked(&self, venue: &str, symbol: &str, tf: &str) -> Option<Asked> {
        serde_json::from_slice(&fs::read(self.asked_file(venue, symbol, tf).ok()?).ok()?).ok()
    }

    pub(crate) fn save_asked(&self, venue: &str, symbol: &str, tf: &str, a: &Asked) -> Result<(), Error> {
        let path = self.asked_file(venue, symbol, tf)?;
        let bytes = serde_json::to_vec(a).map_err(|e| Error::Io(e.to_string()))?;
        let _w = lock(&WRITE);
        // a market that was deleted meanwhile does not come back as a folder with this in it
        if !path.parent().is_some_and(|d| d.is_dir()) {
            return Ok(());
        }
        write_atomic(&path, &bytes).map_err(|e| self.io(&path, e))
    }

    fn asked_file(&self, venue: &str, symbol: &str, tf: &str) -> Result<PathBuf, Error> {
        step_of(tf)?;
        Ok(self.market_dir(venue, symbol)?.join(format!("figures_{tf}.json")))
    }

    /// Deletes one timeframe of a market with the figures kept for it, or with `None` the whole market. When the last
    /// timeframe goes, the market's funding and extra series go with it.
    pub fn remove(&self, venue: &str, symbol: &str, tf: Option<&str>) -> Result<(), Error> {
        let dir = self.market_dir(venue, symbol)?;
        let _w = lock(&WRITE);
        if let Some(tf) = tf {
            let path = self.bars_file(venue, symbol, tf)?;
            match fs::remove_file(&path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(self.io(&path, e)),
                _ => {}
            }
            for name in BY_TF.iter().map(|key| format!("x_{}.bin", by_tf(key, tf))).chain([format!("figures_{tf}.json")]) {
                let _ = fs::remove_file(dir.join(name));
            }
            if TIMEFRAMES.iter().any(|other| dir.join(format!("{other}.bars")).exists()) {
                return Ok(());
            }
        }
        match fs::remove_dir_all(&dir) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(self.io(&dir, e)),
            _ => Ok(()),
        }
    }

    /// Deletes the bars whose open time is in `[from, to]`. Returns how many went. Funding and extra series are
    /// not touched.
    pub fn cut(&self, venue: &str, symbol: &str, tf: &str, from: i64, to: i64) -> Result<usize, Error> {
        let path = self.bars_file(venue, symbol, tf)?;
        let _w = lock(&WRITE);
        let old = self.read_bars(&path)?;
        let kept: Vec<Bar> = old.iter().copied().filter(|b| b.t < from || b.t > to).collect();
        let gone = old.len() - kept.len();
        if gone > 0 && kept.is_empty() {
            // Nothing left of this timeframe: no file, rather than an empty one. Funding and series stay.
            fs::remove_file(&path).map_err(|e| self.io(&path, e))?;
        } else if gone > 0 {
            write_atomic(&path, &bar_bytes(&kept)).map_err(|e| self.io(&path, e))?;
        }
        Ok(gone)
    }

    // ---- the market list -----------------------------------------------------------------------------------

    /// The last market list saved for a venue, with the time it was saved.
    pub fn markets(&self, venue: &str) -> Option<(i64, Vec<Market>)> {
        let bytes = fs::read(self.venue_dir(venue).ok()?.join("list.json")).ok()?;
        let list: MarketList = serde_json::from_slice(&bytes).ok()?;
        Some((list.t, list.markets))
    }

    /// Keeps a venue's market list, stamped with the time now. It is only a convenience for the next start, so a
    /// failure to write it is not reported.
    pub fn save_markets(&self, venue: &str, markets: &[Market]) {
        let Ok(dir) = self.venue_dir(venue) else { return };
        let Ok(bytes) = serde_json::to_vec(&MarketList { t: now_ms(), markets: markets.to_vec() }) else { return };
        let _w = lock(&WRITE);
        if fs::create_dir_all(&dir).is_ok() {
            let _ = write_atomic(&dir.join("list.json"), &bytes);
        }
    }
}

fn step_of(tf: &str) -> Result<i64, Error> {
    step_ms(tf).ok_or_else(|| Error::Unknown(format!("\"{tf}\" is not a timeframe the app knows (1m, 5m, 15m, 1h, 4h, 1d).")))
}

/// The key of a figure kept for one timeframe: `oi` for `1h` is `oi1h`.
pub fn by_tf(key: &str, tf: &str) -> String {
    format!("{key}{tf}")
}

/// The name behind a file's key: `oi1h` and `oi` are `oi`. Looked up, never taken apart (`c2` ends in a number too).
fn plain(key: &str) -> &str {
    BY_TF.into_iter().find(|k| key.strip_prefix(k).is_some_and(|tf| TIMEFRAMES.contains(&tf))).unwrap_or(key)
}

// ---- names -----------------------------------------------------------------------------------------------------

/// Names a folder may not have on Windows, whatever follows a dot.
const RESERVED: [&str; 22] = ["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
    "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9"];

/// A symbol as a folder name: capital letters, digits, `_` and `-` stay, every other byte becomes `%XX`.
pub(crate) fn enc_symbol(symbol: &str) -> String {
    let mut out = String::with_capacity(symbol.len());
    let reserved = RESERVED.contains(&symbol);
    for (i, b) in symbol.bytes().enumerate() {
        match b {
            b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'-' if !(reserved && i == 0) => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The symbol a folder name stands for, `None` when the folder was not named by [`enc_symbol`].
pub(crate) fn dec_symbol(name: &str) -> Option<String> {
    let bytes = name.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                let hex = name.get(i + 1..i + 3)?;
                if !hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'A'..=b'F')) {
                    return None;
                }
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            }
            b @ (b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'-') => {
                out.push(b);
                i += 1;
            }
            _ => return None,
        }
    }
    let symbol = String::from_utf8(out).ok()?;
    // Only the one spelling this crate writes is accepted, so two folders never stand for one symbol.
    (!symbol.is_empty() && enc_symbol(&symbol) == name).then_some(symbol)
}

// ---- records ---------------------------------------------------------------------------------------------------

/// Records of `N` numbers. A trailing piece of a record is ignored, and reading stops at the first record whose
/// time does not come after the one before it: what follows such a break cannot be trusted.
fn read_rows<const N: usize>(path: &Path) -> io::Result<Vec<[f64; N]>> {
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut out = Vec::with_capacity(bytes.len() / (N * 8));
    let mut before = f64::NEG_INFINITY;
    for rec in bytes.chunks_exact(N * 8) {
        let mut row = [0f64; N];
        for (k, x) in row.iter_mut().enumerate() {
            let mut b = [0u8; 8];
            b.copy_from_slice(&rec[k * 8..k * 8 + 8]);
            *x = f64::from_le_bytes(b);
        }
        if !row[0].is_finite() || row[0] <= before {
            break;
        }
        before = row[0];
        out.push(row);
    }
    Ok(out)
}

fn bar_bytes(bars: &[Bar]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bars.len() * BAR_BYTES);
    for b in bars {
        for x in [b.t as f64, b.o, b.h, b.l, b.c, b.v] {
            out.extend_from_slice(&x.to_le_bytes());
        }
    }
    out
}

/// The time of the last record of a file made of whole records, `None` when the file is missing, empty or torn.
fn last_time(path: &Path, record: usize) -> Option<i64> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    if len < record as u64 || len % record as u64 != 0 {
        return None;
    }
    f.seek(SeekFrom::Start(len - record as u64)).ok()?;
    let mut b = [0u8; 8];
    f.read_exact(&mut b).ok()?;
    let t = f64::from_le_bytes(b);
    t.is_finite().then_some(t as i64)
}

fn tmp_of(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".tmp");
    PathBuf::from(name)
}

/// Writes the new content beside the file, then renames it over the file.
fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = tmp_of(path);
    let done = (|| {
        let mut f = File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    done
}

/// Copies the file beside itself, appends to the copy, then renames the copy over the file.
fn append_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = tmp_of(path);
    let _ = fs::remove_file(&tmp);
    let done = (|| {
        fs::copy(path, &tmp)?;
        let mut f = OpenOptions::new().append(true).open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    done
}

/// Sorted by time, one item a time: of two with the same time, the one given later stays.
fn sort_unique<T: Copy>(mut items: Vec<T>, time: impl Fn(&T) -> i64) -> Vec<T> {
    items.sort_by_key(|x| time(x));
    let mut out: Vec<T> = Vec::with_capacity(items.len());
    for x in items {
        match out.last_mut() {
            Some(last) if time(last) == time(&x) => *last = x,
            _ => out.push(x),
        }
    }
    out
}

/// Two sorted lists as one; an item of `new` replaces the item of `old` with the same time. Also how many items
/// of `new` were not in `old`.
fn merge_sorted<T: Copy>(old: &[T], new: &[T], time: impl Fn(&T) -> i64) -> (Vec<T>, usize) {
    let mut out = Vec::with_capacity(old.len() + new.len());
    let (mut i, mut j, mut added) = (0, 0, 0);
    while i < old.len() || j < new.len() {
        if j == new.len() || (i < old.len() && time(&old[i]) < time(&new[j])) {
            out.push(old[i]);
            i += 1;
        } else {
            if i < old.len() && time(&old[i]) == time(&new[j]) {
                i += 1;
            } else {
                added += 1;
            }
            out.push(new[j]);
            j += 1;
        }
    }
    (out, added)
}

// ---- bars to bars, points to bars ------------------------------------------------------------------------------

/// Runs of missing bars between the first and the last of sorted open times.
pub(crate) fn gaps_in(times: &[i64], step: i64) -> Vec<Gap> {
    let mut out = Vec::new();
    for w in times.windows(2) {
        let missing = (w[1] - w[0]) / step - 1;
        if missing > 0 {
            out.push(Gap { from: w[0] + step, to: w[0] + missing * step, bars: missing as usize });
        }
    }
    out
}

/// Bars of a longer timeframe from sorted bars of a shorter one. Buckets start on multiples of `step` since 1970
/// UTC, as the venues' own candles do.
pub(crate) fn aggregate(bars: &[Bar], step: i64) -> Vec<Bar> {
    let mut out: Vec<Bar> = Vec::new();
    for b in bars {
        let open = floor_to(b.t, step);
        match out.last_mut() {
            Some(cur) if cur.t == open => {
                cur.h = cur.h.max(b.h);
                cur.l = cur.l.min(b.l);
                cur.c = b.c;
                cur.v += b.v;
            }
            _ => out.push(Bar { t: open, ..*b }),
        }
    }
    // A first bucket whose own start is missing would carry an open that is not the bucket's open.
    if bars.first().is_some_and(|b| b.t != floor_to(b.t, step)) {
        out.remove(0);
    }
    out
}

/// The bar a time belongs to: `open <= t < open + step`.
fn bar_of(times: &[i64], step: i64, t: i64) -> Option<usize> {
    let k = times.partition_point(|open| *open <= t).checked_sub(1)?;
    (t < times[k] + step).then_some(k)
}

/// For each bar the sum of the points in `[open, open + step)`, 0 when it has none. With `unknown_outside`, a bar
/// that ends before the first point or starts after the last is NaN instead, and so is one inside a silence that is
/// longer than payments leave ([`QUIET_MS`]).
fn sum_per_bar(times: &[i64], step: i64, points: &[(i64, f64)], unknown_outside: bool) -> Vec<f64> {
    let mut out = vec![0.0; times.len()];
    for (t, x) in points {
        if let Some(k) = bar_of(times, step, *t) {
            out[k] += x;
        }
    }
    if let (true, Some(first), Some(last)) = (unknown_outside, points.first(), points.last()) {
        for (k, open) in times.iter().enumerate() {
            if open + step <= first.0 || *open > last.0 {
                out[k] = f64::NAN;
            }
        }
        for w in points.windows(2).filter(|w| w[1].0 - w[0].0 > QUIET_MS) {
            let (a, b) = (times.partition_point(|open| *open <= w[0].0), times.partition_point(|open| open + step <= w[1].0));
            for x in out.iter_mut().take(b).skip(a) {
                *x = f64::NAN;
            }
        }
    }
    out
}

/// For each bar the sum of the points in `[open, open + step)`, NaN when it has none: nothing traded and nothing known
/// look the same here, and the second is not a zero.
fn add_per_bar(times: &[i64], step: i64, points: &[(i64, f64)]) -> Vec<f64> {
    let mut out = vec![f64::NAN; times.len()];
    for (t, x) in points {
        if let Some(k) = bar_of(times, step, *t) {
            out[k] = if out[k].is_nan() { *x } else { out[k] + x };
        }
    }
    out
}

/// For each bar the last point in `[open, open + step)`, NaN when it has none.
fn last_per_bar(times: &[i64], step: i64, points: &[(i64, f64)]) -> Vec<f64> {
    let mut out = vec![f64::NAN; times.len()];
    for (t, x) in points {
        if let Some(k) = bar_of(times, step, *t) {
            out[k] = *x;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_symbol_is_a_safe_folder_name_and_reads_back() {
        for (symbol, folder) in [("SOL", "SOL"), ("1000PEPEUSDT", "1000PEPEUSDT"), ("kPEPE", "%6BPEPE"), ("ETH/USDC", "ETH%2FUSDC"), ("BTC:USDT", "BTC%3AUSDT"),
            ("SOXS_DELISTED", "SOXS_DELISTED"), ("..", "%2E%2E"), ("a b", "%61%20%62"), ("CON", "%43ON"), ("币安人生USDT", "%E5%B8%81%E5%AE%89%E4%BA%BA%E7%94%9FUSDT"), ("100%", "100%25")] {
            assert_eq!(enc_symbol(symbol), folder);
            assert_eq!(dec_symbol(folder).as_deref(), Some(symbol), "{folder}");
        }
        // Folders this crate did not name are not markets.
        for folder in ["sol", "SOL%2", "SOL%zz", "SOL.bak", "%53OL", "CON", ""] {
            assert_eq!(dec_symbol(folder), None, "{folder}");
        }
        // On a disk that ignores case, two symbols that differ only by case still get two folders.
        assert_ne!(enc_symbol("kPEPE").to_lowercase(), enc_symbol("KPEPE").to_lowercase());
    }

    /// #655: 0.1.1 dropped every candle of Kuru at the second start of a new install, taking them for the ones a build of
    /// 17 Dec 2026 made in the hour before Kuru's own were read. No release ever wrote those: opening a folder drops nothing.
    #[test]
    fn opening_the_folder_again_keeps_every_candle() {
        let root = std::env::temp_dir().join(format!("truefill-open-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let bars: Vec<Bar> = (0..5).map(|k| Bar { t: k * MINUTE, o: 1.0, h: 2.0, l: 0.5, c: 1.5, v: 10.0 }).collect();
        for venue in ["kuru", "lighter"] {
            Store::open(&root).merge(venue, "MON", "1m", &bars).unwrap();
        }
        for _ in 0..3 {
            let mut held = Store::open(&root).held();
            held.sort_by(|a, b| a.venue.cmp(&b.venue));
            assert_eq!(held.iter().map(|h| (h.venue.as_str(), h.bars)).collect::<Vec<_>>(), [("kuru", 5), ("lighter", 5)]);
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn gaps_between_first_and_last() {
        let h = 3_600_000;
        assert_eq!(gaps_in(&[0, h, 2 * h], h), []);
        assert_eq!(gaps_in(&[0, h, 5 * h, 6 * h, 8 * h], h), [Gap { from: 2 * h, to: 4 * h, bars: 3 }, Gap { from: 7 * h, to: 7 * h, bars: 1 }]);
        assert_eq!(gaps_in(&[], h), []);
    }

    #[test]
    fn a_time_finds_its_bar() {
        let times = [100, 200, 400];
        assert_eq!(bar_of(&times, 100, 99), None);
        assert_eq!(bar_of(&times, 100, 100), Some(0));
        assert_eq!(bar_of(&times, 100, 199), Some(0));
        assert_eq!(bar_of(&times, 100, 200), Some(1));
        assert_eq!(bar_of(&times, 100, 300), None, "the bar that would hold it is missing");
        assert_eq!(bar_of(&times, 100, 499), Some(2));
        assert_eq!(bar_of(&times, 100, 500), None);
    }

    /// The two ways venues stamp funding, and the one rule of the store.
    #[test]
    fn funding_lands_on_the_right_bar_for_both_ways_of_stamping() {
        use crate::hyperliquid::filed_under;
        let (m, h) = (60_000, 3_600_000);
        let t0 = 1_780_272_000_000; // 1 Jun 2026 00:00 UTC, the start of a day
        let hours: Vec<i64> = (0..8).map(|k| t0 + k * h).collect();

        // Lighter stamps the start of an hour: the payment is on the bar that CONTAINS that instant.
        let lighter = [(t0 + 2 * h, 0.0012), (t0 + 3 * h, -0.0005)];
        assert_eq!(sum_per_bar(&hours, h, &lighter, false), [0.0, 0.0, 0.0012, -0.0005, 0.0, 0.0, 0.0, 0.0]);

        // Hyperliquid and Binance stamp the settlement, a few ms after the hour: the payment is on the bar that
        // CLOSES at that hour, so a settlement at 03:00:00.038 is on the bar that opened at 02:00.
        let settled = [(filed_under(t0 + 3 * h + 38), 0.0012), (filed_under(t0 + 4 * h + 1), -0.0005), (filed_under(t0 + 8 * h - 3), 0.002)];
        assert_eq!(sum_per_bar(&hours, h, &settled, false), [0.0, 0.0, 0.0012, -0.0005, 0.0, 0.0, 0.0, 0.002]);
        // A settlement at the very first open closes a bar that is not held: it is on no bar.
        assert_eq!(sum_per_bar(&hours, h, &[(filed_under(t0 + 2), 0.5)], false), [0.0; 8]);

        // The same events on other timeframes. 4h bars: the Lighter hours 02:00 and 03:00 are inside the first
        // bar; the settlements of 03:00 and 04:00 both close inside or at the end of the first bar, 08:00 ends
        // the second.
        let four = [t0, t0 + 4 * h];
        assert_eq!(sum_per_bar(&four, 4 * h, &lighter, false), [0.0012 - 0.0005, 0.0]);
        assert_eq!(sum_per_bar(&four, 4 * h, &settled, false), [0.0012 - 0.0005, 0.002]);
        // 1m bars around 03:00: the Lighter stamp is on the minute that starts at 03:00, the settlement on the
        // minute that ends at 03:00.
        let minutes: Vec<i64> = (-2..2).map(|k| t0 + 3 * h + k * m).collect();
        assert_eq!(sum_per_bar(&minutes, m, &[(t0 + 3 * h, 0.0012)], false), [0.0, 0.0, 0.0012, 0.0]);
        assert_eq!(sum_per_bar(&minutes, m, &[(filed_under(t0 + 3 * h + 38), 0.0012)], false), [0.0, 0.0012, 0.0, 0.0]);
        // A Binance payment for 8 hours is one event: on 1h bars the whole of it is on the bar that closes at the
        // settlement, and two events in one bar add up.
        let eight = [(filed_under(t0 + 8 * h + 1), 0.01), (filed_under(t0 + 7 * h + 30 * m), 0.001)];
        assert!((sum_per_bar(&hours, h, &eight, false)[7] - 0.011).abs() < 1e-15);
    }

    #[test]
    fn merging_sorted_lists() {
        let (all, added) = merge_sorted(&[(1, 1.0), (3, 3.0), (5, 5.0)], &[(0, 0.5), (3, 9.0), (6, 6.0)], |p| p.0);
        assert_eq!(all, [(0, 0.5), (1, 1.0), (3, 9.0), (5, 5.0), (6, 6.0)]);
        assert_eq!(added, 2);
        assert_eq!(sort_unique(vec![(2, 1.0), (1, 1.0), (2, 7.0)], |p| p.0), [(1, 1.0), (2, 7.0)]);
    }
}
