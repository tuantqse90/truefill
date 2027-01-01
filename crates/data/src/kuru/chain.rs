//! Kuru's book read from the chain: every change of a market is a log of its contract, and the contract answers
//! what its book was at any block. Measured on 17 Dec 2026, on Monad's public RPC:
//!
//! * `eth_getLogs` spans at most 100 blocks a call ("block range too large" past it), and a POST may carry a list of
//!   calls: 50 came back in 0.4 to 0.9 s, and forty POSTs in a row were all served. A block comes about every 302 ms
//!   (300 to 304 over any stretch measured); a log carries its block's time in whole seconds (`blockTimestamp`).
//! * `getL2Book(levels)` answers the book, resting orders and passive bands together, at any block back to the
//!   markets' first day, each side padded to `levels` with zeros. The books hold tens of levels a side.
//! * The logs are those of Kuru's indexing reference, which Monte decodes too: `BookUpdatesPacked` (39-byte records:
//!   an order rested, an order removed, a marker), `TradesPacked` (64-byte records, one fill each, with the resting
//!   order's id and what is left of it), `PassiveBandUpdated` (a pool's liquidity on the book; none in the hours read).
//! * Rebuilt from the book at one block and the logs after it, order by order, the book equals the chain's own at the
//!   end, level for level: MON and WETH over 3,000 blocks, cbBTC and XAUt0 over 30,000 (95,000 logs). Over 30,000
//!   blocks of MON in November two levels were off: an order may carry `minSizeAfterBlock` (a block number, most
//!   often the next block), and the contract shows less of it after that block without a log. Taking such an order
//!   off at that block (size 0) made five levels off, not two: how much it shows is not known here, and Monte does
//!   not model it either. So the book is read from the chain again every 1,000 blocks (about five minutes), and at
//!   every block where a passive band moved, and the chain's levels win: in those 30,000 blocks 22 levels were set
//!   in 30 checks, in 3,000 blocks of WETH none.
//!
//! **What is written is the stream kind of recording**: the book read at the day's start, then for each log its
//! trades and the new size of every level it changed, at its block's time; a whole book every minute.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{json, Value};
use truefill_core::tape::Event;

use super::{hex_bytes, hex_u64, rpc, scale, spot, view, Kuru, Scale, Spot};
use crate::net::now_ms;
use crate::{BookDay, BookGot, BookProgress, Error, DAY};

const T_BOOK: &str = "0x6e2244ce87961f72e8c2ee9b591b21e76de1f24c3bea5f2a46f4220b0b33b696";
const T_TRADES: &str = "0xd126230928993abffb76b037ac3715a8c9048d698c12fc0b17b0bc7647c81b79";
const T_BAND: &str = "0xa09abb59f91c24fe2d0168e22f37e1753dea9034387bbec333a589f9f26f2e04";
const BOOK_REC: usize = 39;
const TRADE_REC: usize = 64;
/// Blocks one log call spans, and log calls one POST carries.
const SPAN: u64 = 100;
const CALLS: u64 = 40;
/// The book is read from the chain every this many blocks.
const CHECK_EVERY: u64 = 1_000;
/// Levels a side asked for: the book a day starts from, and the checks (a side that fills them all may go deeper,
/// and is compared only as deep as it was read).
const SEED_LEVELS: u32 = 400;
const CHECK_LEVELS: u32 = 64;
/// A whole book is written this often.
const WHOLE_EVERY: i64 = 60 * 1000;
/// About how long a block is, for a first guess of where a time is on the chain.
const BLOCK_MS: f64 = 302.0;
/// A day is listed once it is over by this much: the RPC has its last block by then.
const SETTLE_MS: i64 = 5 * 60 * 1000;

// ---- the records

/// One record of `BookUpdatesPacked`: an order rested (`Live`; an id seen before replaces that order), an order
/// left the book (`Gone`), or a marker that changes nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Rec {
    Live { id: u64, buy: bool, price: u32, size: u128 },
    Gone { id: u64, buy: bool, price: u32, size: u128 },
    Mark,
}

/// One record of `TradesPacked`: a resting order (`id`, on the side `maker_buy`) filled by `size` at `price`, with
/// `left` of it after. `passive` = a band's liquidity: its own log already moved the book.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Fill {
    pub id: u64,
    pub maker_buy: bool,
    pub passive: bool,
    pub price: u32,
    pub size: u128,
    pub left: u128,
}

/// The bits `high..=low` of a 32-byte big-endian word (bit 255 first); no field is wider than 96 bits.
fn bits(w: &[u8], high: u32, low: u32) -> u128 {
    let hi = u128::from_be_bytes(w[..16].try_into().expect("16 bytes"));
    let lo = u128::from_be_bytes(w[16..32].try_into().expect("16 bytes"));
    let width = high - low + 1;
    let mask = if width >= 128 { u128::MAX } else { (1u128 << width) - 1 };
    let v = if low >= 128 {
        hi >> (low - 128)
    } else if high < 128 {
        lo >> low
    } else {
        (lo >> low) | (hi << (128 - low))
    };
    v & mask
}

fn word_at(d: &[u8], at: usize) -> Result<&[u8], String> {
    d.get(at..at + 32).ok_or_else(|| format!("a log is cut short at byte {at}"))
}

fn usize_at(d: &[u8], at: usize) -> Result<usize, String> {
    let w = word_at(d, at)?;
    if w[..24].iter().any(|b| *b != 0) {
        return Err(format!("a log has an offset out of range at byte {at}"));
    }
    Ok(u64::from_be_bytes(w[24..].try_into().expect("8 bytes")) as usize)
}

/// The `bytes` argument whose offset is the `index`th word of a log's data.
fn dynamic(d: &[u8], index: usize) -> Result<&[u8], String> {
    let at = usize_at(d, index * 32)?;
    let len = usize_at(d, at)?;
    d.get(at + 32..at + 32 + len).ok_or_else(|| "a log's records overrun its data".to_string())
}

pub(crate) fn book_records(d: &[u8]) -> Result<Vec<Rec>, String> {
    let p = dynamic(d, 1)?;
    if p.len() % BOOK_REC != 0 {
        return Err(format!("a book log holds {} bytes of records, not a multiple of {BOOK_REC}", p.len()));
    }
    Ok(p.chunks(BOOK_REC)
        .map(|r| {
            let flags = bits(r, 207, 200) as u8;
            let (user, buy) = (bits(r, 255, 216), flags & 1 == 1);
            let (id, price, size) = (bits(r, 71, 8) as u64, bits(r, 199, 168) as u32, bits(r, 167, 72));
            match (flags & 0x80 != 0, user) {
                (true, _) => Rec::Live { id, buy, price, size },
                (false, 0) => Rec::Mark,
                (false, _) => Rec::Gone { id, buy, price, size },
            }
        })
        .collect())
}

/// The fills of a trade log, and the taker fee the match paid (parts of 10,000,000).
pub(crate) fn fills(d: &[u8]) -> Result<(u32, Vec<Fill>), String> {
    let fee = bits(word_at(d, 32)?, 31, 0) as u32;
    let p = dynamic(d, 4)?;
    if p.len() % TRADE_REC != 0 {
        return Err(format!("a trade log holds {} bytes of records, not a multiple of {TRADE_REC}", p.len()));
    }
    Ok((
        fee,
        p.chunks(TRADE_REC)
            .map(|r| {
                let (a, b) = (&r[..32], &r[32..]);
                let flags = bits(a, 207, 200) as u8;
                Fill { id: bits(a, 71, 8) as u64, maker_buy: flags & 1 == 1, passive: flags & 2 != 0, price: bits(a, 199, 168) as u32, size: bits(a, 167, 72), left: bits(b, 255, 160) }
            })
            .collect(),
    ))
}

// ---- the book as the contract answers it

/// `getL2Book(levels)`.
pub(crate) fn l2_data(levels: u32) -> String {
    format!("0xb4cc4b1a{levels:064x}")
}

/// A book read from the chain, raw: bids from the best down, asks from the best up, levels with a size only.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Image {
    pub bids: Vec<(u32, u128)>,
    pub asks: Vec<(u32, u128)>,
    /// What was asked: a side with this many levels may go deeper than was read.
    pub levels: u32,
}

impl Image {
    pub fn read(v: &Value, levels: u32) -> Result<Image, Error> {
        let b = hex_bytes(v)?;
        let bad = |why: &str| Error::Shape(format!("a book read from a Kuru market is not understood ({why})"));
        let word = |at: usize| -> Result<u128, Error> {
            let w = b.get(at..at + 32).ok_or_else(|| bad("cut short"))?;
            if w[..16].iter().any(|c| *c != 0) {
                return Err(bad("a figure out of range"));
            }
            Ok(u128::from_be_bytes(w[16..].try_into().expect("16 bytes")))
        };
        let mut arrays = Vec::with_capacity(4);
        for k in 0..4 {
            let at = word(k * 32)? as usize;
            let n = word(at)? as usize;
            if n > 100_000 {
                return Err(bad("a list too long"));
            }
            arrays.push((0..n).map(|i| word(at + 32 + 32 * i)).collect::<Result<Vec<u128>, Error>>()?);
        }
        let side = |p: &[u128], s: &[u128]| -> Result<Vec<(u32, u128)>, Error> {
            p.iter().zip(s).filter(|(p, s)| **p != 0 && **s != 0).map(|(p, s)| u32::try_from(*p).map(|p| (p, *s)).map_err(|_| bad("a price out of range"))).collect()
        };
        Ok(Image { bids: side(&arrays[0], &arrays[1])?, asks: side(&arrays[2], &arrays[3])?, levels })
    }
}

// ---- the book rebuilt from the logs

/// The book kept order by order: the size of every level, and every order seen resting since the start.
#[derive(Default)]
pub(crate) struct Rebuilt {
    levels: HashMap<(i8, u32), i128>,
    orders: HashMap<u64, (i8, u32, u128)>,
    /// Records that named an order not seen resting since the start (it rested before): taken off by their own
    /// figures, which is right but for an order the contract had already shrunk.
    pub unknown: u64,
}

fn side_of(buy: bool) -> i8 {
    if buy { 1 } else { -1 }
}

impl Rebuilt {
    pub fn seeded(img: &Image) -> Rebuilt {
        let mut b = Rebuilt::default();
        for (side, list) in [(1i8, &img.bids), (-1, &img.asks)] {
            for (p, s) in list {
                *b.levels.entry((side, *p)).or_default() += *s as i128;
            }
        }
        b
    }

    fn add(&mut self, side: i8, price: u32, d: i128, changed: &mut Vec<(i8, u32)>) {
        if d == 0 {
            return;
        }
        let e = self.levels.entry((side, price)).or_default();
        *e += d;
        if *e == 0 {
            self.levels.remove(&(side, price));
        }
        changed.push((side, price));
    }

    pub fn rec(&mut self, r: &Rec, changed: &mut Vec<(i8, u32)>) {
        match *r {
            Rec::Mark => {}
            Rec::Live { id, buy, price, size } => {
                if let Some((s0, p0, z0)) = self.orders.remove(&id) {
                    self.add(s0, p0, -(z0 as i128), changed);
                }
                self.orders.insert(id, (side_of(buy), price, size));
                self.add(side_of(buy), price, size as i128, changed);
            }
            Rec::Gone { id, buy, price, size } => match self.orders.remove(&id) {
                Some((s0, p0, z0)) => self.add(s0, p0, -(z0 as i128), changed),
                None => {
                    self.unknown += 1;
                    self.add(side_of(buy), price, -(size as i128), changed);
                }
            },
        }
    }

    pub fn fill(&mut self, f: &Fill, changed: &mut Vec<(i8, u32)>) {
        if f.passive {
            return;
        }
        match self.orders.get(&f.id).copied() {
            // what the order had less what is left: a fill that leaves nothing takes a dust tail with it
            Some((s0, p0, z0)) => {
                self.add(s0, p0, -(z0 as i128 - f.left as i128), changed);
                if f.left == 0 {
                    self.orders.remove(&f.id);
                } else {
                    self.orders.insert(f.id, (s0, p0, f.left));
                }
            }
            None => {
                self.unknown += 1;
                self.add(side_of(f.maker_buy), f.price, -(f.size as i128), changed);
            }
        }
    }

    /// The size shown for a level: a level taken below nothing (an order the contract had shrunk) shows nothing.
    pub fn size(&self, side: i8, price: u32) -> u128 {
        self.levels.get(&(side, price)).copied().unwrap_or(0).max(0) as u128
    }

    /// One side from the best level, raw.
    pub fn side(&self, side: i8) -> Vec<(u32, u128)> {
        let mut v: Vec<(u32, u128)> = self.levels.iter().filter(|((s, _), z)| *s == side && **z > 0).map(|((_, p), z)| (*p, *z as u128)).collect();
        if side == 1 { v.sort_by_key(|x| std::cmp::Reverse(x.0)) } else { v.sort_by_key(|x| x.0) }
        v
    }

    /// Sets every level the chain read to its figure, as deep as it was read. Returns how many differed.
    pub fn set_to(&mut self, img: &Image, changed: &mut Vec<(i8, u32)>) -> u64 {
        let mut n = 0;
        for (side, list) in [(1i8, &img.bids), (-1, &img.asks)] {
            let deep = (list.len() as u32 >= img.levels).then(|| list.last().map(|x| x.0)).flatten();
            let inside = |p: u32| match deep { None => true, Some(d) => if side == 1 { p >= d } else { p <= d } };
            let chain: BTreeMap<u32, u128> = list.iter().copied().collect();
            let ours: Vec<u32> = self.levels.keys().filter(|(s, p)| *s == side && inside(*p)).map(|(_, p)| *p).collect();
            for p in ours.into_iter().chain(chain.keys().copied()).collect::<std::collections::BTreeSet<u32>>() {
                let want = chain.get(&p).copied().unwrap_or(0) as i128;
                let have = self.levels.get(&(side, p)).copied().unwrap_or(0);
                if have != want {
                    n += 1;
                    if want == 0 { self.levels.remove(&(side, p)); } else { self.levels.insert((side, p), want); }
                    changed.push((side, p));
                }
            }
        }
        n
    }
}

// ---- time on the chain

/// A block's time in ms: a straight line between blocks whose time was read (at the middle of their second), held
/// inside the block's own second. It is off by less than a block, and never goes back.
pub(crate) struct Clock {
    anchors: Vec<(u64, i64)>,
}

impl Clock {
    pub fn new(mut anchors: Vec<(u64, i64)>) -> Clock {
        anchors.sort();
        anchors.dedup_by_key(|a| a.0);
        Clock { anchors }
    }

    pub fn ms(&self, block: u64, sec: i64) -> i64 {
        let a = &self.anchors;
        let line = if a.len() < 2 {
            sec * 1000 + 500
        } else {
            let i = a.partition_point(|x| x.0 <= block).clamp(1, a.len() - 1);
            let ((b0, s0), (b1, s1)) = (a[i - 1], a[i]);
            s0 * 1000 + 500 + (block as i64 - b0 as i64) * (s1 - s0) * 1000 / (b1 as i64 - b0 as i64).max(1)
        };
        line.clamp(sec * 1000, sec * 1000 + 999)
    }

    pub fn sec(&self, block: u64) -> Option<i64> {
        self.anchors.binary_search_by_key(&block, |a| a.0).ok().map(|i| self.anchors[i].1)
    }
}

fn header_call(block: u64) -> (&'static str, Value) {
    ("eth_getBlockByNumber", json!([format!("0x{block:x}"), false]))
}

fn header_sec(v: &Value) -> Result<i64, Error> {
    hex_u64(&v["timestamp"]).map(|t| t as i64).ok_or_else(|| Error::Shape("a block of Monad's RPC has no time".into()))
}

/// The times of blocks, 50 to a POST.
fn times(blocks: &[u64]) -> Result<Vec<(u64, i64)>, Error> {
    let mut out = Vec::with_capacity(blocks.len());
    for part in blocks.chunks(50) {
        let got = rpc(&part.iter().map(|b| header_call(*b)).collect::<Vec<_>>())?;
        for (b, v) in part.iter().zip(&got) {
            out.push((*b, header_sec(v)?));
        }
    }
    Ok(out)
}

/// The newest block and its time.
fn head() -> Result<(u64, i64), Error> {
    let got = rpc(&[("eth_blockNumber", json!([]))])?;
    let n = hex_u64(&got[0]).ok_or_else(|| Error::Shape("Monad's RPC gave no block number".into()))?;
    Ok((n, times(&[n])?[0].1))
}

/// The first block whose time is `sec` or later (`head` = the newest block and its time).
fn first_at(sec: i64, head: (u64, i64)) -> Result<u64, Error> {
    if sec > head.1 {
        return Err(Error::Unknown("That time is not on the chain yet.".into()));
    }
    let guess = |from: (u64, i64)| -> u64 { (from.0 as i64 + ((sec - from.1) as f64 * 1000.0 / BLOCK_MS) as i64).clamp(1, head.0 as i64) as u64 };
    let mut at = guess(head);
    for _ in 0..8 {
        let t = times(&[at])?[0];
        if (t.1 - sec).abs() <= 3 {
            break;
        }
        at = guess(t);
    }
    // the answer is within a few blocks: read a window around it, moved until it holds the change of second
    for _ in 0..40 {
        let lo = at.saturating_sub(24).max(1);
        let w = times(&(lo..=(lo + 48).min(head.0)).collect::<Vec<_>>())?;
        match w.iter().position(|x| x.1 >= sec) {
            Some(0) if lo > 1 => at = lo.saturating_sub(20),
            Some(i) => return Ok(w[i].0),
            None if lo + 48 < head.0 => at = lo + 68,
            None => return Err(Error::Unknown("That time is not on the chain yet.".into())),
        }
    }
    Err(Error::Shape("the blocks of Monad's RPC do not go forward in time".into()))
}

// ---- a stretch of the book

/// What reading a stretch of the chain gave.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Replay {
    pub got: BookGot,
    /// Logs read, and books read from the chain to check the rebuilt one (every 1,000 blocks and the last block).
    pub logs: u64,
    pub checks: u64,
    /// Levels the checks found different and set to the chain's figure (the contract shrinking an order without
    /// a log does that), and books read where a passive band moved.
    pub set: u64,
    pub bands: u64,
    /// Records that named an order which rested before the stretch.
    pub unknown: u64,
}

struct Log {
    block: u64,
    sec: i64,
    topic: String,
    data: Vec<u8>,
}

fn logs_call(market: &str, a: u64, b: u64) -> (&'static str, Value) {
    ("eth_getLogs", json!([{ "address": market, "fromBlock": format!("0x{a:x}"), "toBlock": format!("0x{b:x}") }]))
}

fn read_logs(v: &Value, out: &mut Vec<Log>) -> Result<(), Error> {
    let list = v.as_array().ok_or_else(|| Error::Shape("Monad's RPC gave no list of logs".into()))?;
    for l in list {
        let (Some(block), Some(sec), Some(topic)) = (hex_u64(&l["blockNumber"]), hex_u64(&l["blockTimestamp"]), l["topics"][0].as_str()) else {
            return Err(Error::Shape("a log of Monad's RPC lacks its block, its time or its kind".into()));
        };
        if l["removed"].as_bool() == Some(true) {
            continue;
        }
        out.push(Log { block, sec: sec as i64, topic: topic.to_lowercase(), data: hex_bytes(&l["data"])? });
    }
    Ok(())
}
/// Where the events go, and what was written.
struct Out<'a> {
    on: &'a mut dyn FnMut(Event) -> io::Result<()>,
    sc: Scale,
    r: Replay,
    next_whole: i64,
}

impl Out<'_> {
    fn push(&mut self, e: Event) -> Result<(), Error> {
        self.r.got.events += 1;
        if matches!(e, Event::Trade { .. }) {
            self.r.got.trades += 1;
        }
        self.r.got.to = e.t();
        (self.on)(e).map_err(|e| Error::Io(e.to_string()))
    }

    fn whole(&mut self, book: &Rebuilt, t: i64) -> Result<(), Error> {
        let (sc, side) = (self.sc, |s: i8| book.side(s));
        let bids = side(1).iter().map(|(p, z)| (sc.price(*p), sc.size(*z))).collect();
        let asks = side(-1).iter().map(|(p, z)| (sc.price(*p), sc.size(*z))).collect();
        self.next_whole = (t.div_euclid(WHOLE_EVERY) + 1) * WHOLE_EVERY;
        self.push(Event::Book { t, bids, asks })
    }

    /// The book whole at every minute mark up to `t`, quiet minutes too: the chain's silence is a book that did
    /// not change (every block was read), and true fill calls a minute without an event a hole.
    fn marks(&mut self, book: &Rebuilt, t: i64) -> Result<(), Error> {
        while self.next_whole <= t {
            self.whole(book, self.next_whole)?;
        }
        Ok(())
    }

    /// The trades of one moment, then the new size of every level changed. The caller wrote the minute marks up to
    /// `t` before it changed `book`: a whole book of an earlier minute must not hold what happened after it.
    fn moment(&mut self, book: &Rebuilt, t: i64, prints: Vec<Event>, changed: &mut Vec<(i8, u32)>) -> Result<(), Error> {
        for e in prints {
            self.push(e)?;
        }
        changed.sort();
        changed.dedup();
        for (side, p) in changed.drain(..) {
            let size = self.sc.size(book.size(side, p));
            self.push(Event::Level { t, side, price: self.sc.price(p), size })?;
        }
        Ok(())
    }
}

/// The books read from the chain at blocks before `upto`, applied in block order: the chain's levels win.
fn apply_checks(out: &mut Out, book: &mut Rebuilt, images: &mut BTreeMap<u64, (Image, bool)>, upto: u64, secs: &HashMap<u64, i64>, clock: &Clock) -> Result<(), Error> {
    while let Some(entry) = images.first_entry() {
        if *entry.key() >= upto {
            break;
        }
        let (c, (img, regular)) = entry.remove_entry();
        let sec = secs.get(&c).copied().or_else(|| clock.sec(c)).unwrap_or(out.r.got.to / 1000);
        let t = clock.ms(c, sec).max(out.r.got.to);
        out.marks(book, t)?;
        let mut changed = Vec::new();
        let n = book.set_to(&img, &mut changed);
        if regular {
            out.r.checks += 1;
            out.r.set += n;
        }
        out.moment(book, t, Vec::new(), &mut changed)?;
    }
    Ok(())
}

/// A market's book kept from its logs, and where its events go.
struct Follower<'a> {
    s: Spot,
    book: Rebuilt,
    out: Out<'a>,
}

impl<'a> Follower<'a> {
    /// The chain's book at block `at`, written whole at `t0`.
    fn seeded(s: &Spot, sc: Scale, at: u64, t0: i64, on: &'a mut dyn FnMut(Event) -> io::Result<()>) -> Result<Follower<'a>, Error> {
        let seed = Image::read(&rpc(&[view(s.market, l2_data(SEED_LEVELS), Some(at))])?[0], SEED_LEVELS)?;
        let book = Rebuilt::seeded(&seed);
        let mut out = Out { on, sc, r: Replay::default(), next_whole: 0 };
        out.whole(&book, t0)?;
        out.r.got.from = t0;
        Ok(Follower { s: *s, book, out })
    }

    /// The logs of `[a, b]` (at most `SPAN * CALLS` blocks), the chain's book read at the blocks of `checks` and
    /// at every block where a passive band moved.
    fn stretch(&mut self, a: u64, b: u64, checks: &[u64], clock: &Clock) -> Result<(), Error> {
        let s = self.s;
        let pages: Vec<(u64, u64)> = (a..=b).step_by(SPAN as usize).map(|x| (x, (x + SPAN - 1).min(b))).collect();
        // two POSTs: in one with book reads, the logs of an older stretch fail ("error getting block header from
        // triedb and archive" for 31 of 40 calls, November's blocks, 17 Dec 2026); apart, both are served
        let mut logs = Vec::new();
        for v in &rpc(&pages.iter().map(|(x, y)| logs_call(s.market, *x, *y)).collect::<Vec<_>>())? {
            read_logs(v, &mut logs)?;
        }
        let mut images: BTreeMap<u64, (Image, bool)> = BTreeMap::new();
        for (c, v) in checks.iter().zip(&rpc(&checks.iter().map(|c| view(s.market, l2_data(CHECK_LEVELS), Some(*c))).collect::<Vec<_>>())?) {
            images.insert(*c, (Image::read(v, CHECK_LEVELS)?, true));
        }
        // where a passive band moved, the book after that block is the chain's (no view tells a band's past)
        let mut bands: Vec<u64> = logs.iter().filter(|l| l.topic == T_BAND).map(|l| l.block).collect();
        bands.dedup();
        for part in bands.chunks(40) {
            let got = rpc(&part.iter().map(|c| view(s.market, l2_data(CHECK_LEVELS), Some(*c))).collect::<Vec<_>>())?;
            for (c, v) in part.iter().zip(&got) {
                let img = Image::read(v, CHECK_LEVELS)?;
                images.entry(*c).or_insert((img, false));
                self.out.r.bands += 1;
            }
        }
        self.apply(&logs, images, b, clock)
    }

    /// The logs of a stretch that ends at block `b`, and the chain's books read in it, turned into events.
    fn apply(&mut self, logs: &[Log], mut images: BTreeMap<u64, (Image, bool)>, b: u64, clock: &Clock) -> Result<(), Error> {
        let sc = self.out.sc;
        let secs: HashMap<u64, i64> = logs.iter().map(|l| (l.block, l.sec)).collect();
        let (out, book) = (&mut self.out, &mut self.book);
        let mut changed = Vec::new();
        for l in logs {
            apply_checks(out, book, &mut images, l.block, &secs, clock)?;
            out.r.logs += 1;
            let t = clock.ms(l.block, l.sec).max(out.r.got.to);
            // the minutes before this log are written from the book as it was, before the log changes it
            out.marks(book, t)?;
            let mut prints = Vec::new();
            if l.topic == T_BOOK {
                for rec in book_records(&l.data).map_err(not_understood)? {
                    book.rec(&rec, &mut changed);
                }
            } else if l.topic == T_TRADES {
                for f in fills(&l.data).map_err(not_understood)?.1 {
                    book.fill(&f, &mut changed);
                    prints.push(Event::Trade { t, price: sc.price(f.price), size: sc.size(f.size), side: if f.maker_buy { -1 } else { 1 }, hidden: false });
                }
            }
            out.moment(book, t, prints, &mut changed)?;
        }
        apply_checks(out, book, &mut images, b + 1, &secs, clock)?;
        out.r.unknown = book.unknown;
        Ok(())
    }
}

/// The checks of `[a, b]`: every 1,000th block.
fn checks_in(a: u64, b: u64) -> Vec<u64> {
    (a.div_ceil(CHECK_EVERY) * CHECK_EVERY..=b).step_by(CHECK_EVERY as usize).collect()
}

/// Writes the events of the logs of `[first, last]` of a market, from its book at `first - 1` (written as a whole
/// book at `t0`), checked against the chain's own book every 1,000 blocks and at `last`. `progress` hears the
/// blocks done, the time reached and the events written after every POST; `cancel` stops between two.
#[allow(clippy::too_many_arguments)]
pub(crate) fn replay(
    s: &Spot,
    sc: Scale,
    first: u64,
    last: u64,
    clock: &Clock,
    t0: i64,
    on: &mut dyn FnMut(Event) -> io::Result<()>,
    progress: &mut dyn FnMut(u64, i64, u64),
    cancel: &AtomicBool,
) -> Result<Replay, Error> {
    let mut f = Follower::seeded(s, sc, first - 1, t0, on)?;
    let mut a = first;
    while a <= last {
        if cancel.load(Ordering::Relaxed) {
            f.out.r.got.cancelled = true;
            return Ok(f.out.r);
        }
        let b = (a + SPAN * CALLS - 1).min(last);
        let mut checks = checks_in(a, b);
        if b == last && checks.last() != Some(&last) {
            checks.push(last);
        }
        f.stretch(a, b, &checks, clock)?;
        progress(b - first + 1, f.out.r.got.to, f.out.r.got.events);
        a = b + 1;
    }
    // the book as the stretch ends, whole
    let t_end = clock.ms(last, clock.sec(last).unwrap_or(f.out.r.got.to / 1000)).max(f.out.r.got.to);
    f.out.marks(&f.book, t_end)?;
    if f.out.r.got.to < t_end {
        f.out.whole(&f.book, t_end)?;
    }
    Ok(f.out.r)
}

// ---- live

/// How often the chain is asked for new blocks.
const POLL_MS: i64 = 1_000;
/// Block times kept to place a block in its second.
const ANCHORS: usize = 64;

/// The newest finalized block and its time: about two blocks behind the newest (18 Dec 2026), and never taken back.
fn finalized() -> Result<(u64, i64), Error> {
    let got = rpc(&[("eth_getBlockByNumber", json!(["finalized", false]))])?;
    let n = hex_u64(&got[0]["number"]).ok_or_else(|| Error::Shape("Monad's RPC gave no finalized block".into()))?;
    Ok((n, header_sec(&got[0])?))
}

fn not_understood(e: String) -> Error {
    Error::Shape(format!("a Kuru log is not understood: {e}"))
}

// ---- days

/// Blocks in a day, about.
fn blocks_a_day() -> u64 {
    (DAY as f64 / BLOCK_MS) as u64
}

/// Sizes of the days of a market already measured: a day that is over does not change.
static SIZED: std::sync::Mutex<Option<HashMap<(String, i64), u64>>> = std::sync::Mutex::new(None);

impl Kuru {
    /// The days of `[from, to]` whose book can be read from the chain, oldest first: every whole day since the
    /// markets were made that is over. `bytes` is what reading a day downloads, about: three samples of 100 blocks
    /// in the day, a POST for every 16 days the first time a day is listed.
    pub fn book_days(&self, symbol: &str, from: i64, to: i64) -> Result<Vec<BookDay>, Error> {
        let s = spot(symbol)?;
        let first = (s.opened + DAY).max(from.div_euclid(DAY) * DAY);
        let last = (to.min(now_ms() - SETTLE_MS)).div_euclid(DAY) * DAY - DAY;
        let days: Vec<i64> = (first..=last).step_by(DAY as usize).collect();
        let known = |d: i64| crate::net::lock(&SIZED).as_ref().and_then(|m| m.get(&(symbol.to_string(), d)).copied());
        let missing: Vec<i64> = days.iter().copied().filter(|d| known(*d).is_none()).collect();
        if !missing.is_empty() {
            let h = head()?;
            for part in missing.chunks(16) {
                let mut calls = Vec::new();
                for d in part {
                    let start = (h.0 as i64 - ((h.1 * 1000 - d) as f64 / BLOCK_MS) as i64).max(1) as u64;
                    for q in [1u64, 2, 3] {
                        let at = start + blocks_a_day() * q / 4;
                        calls.push(logs_call(s.market, at, at + SPAN - 1));
                    }
                }
                let got = rpc(&calls)?;
                for (i, d) in part.iter().enumerate() {
                    let sampled: usize = got[i * 3..i * 3 + 3].iter().map(|v| v.to_string().len()).sum();
                    let bytes = (sampled as f64 / (3 * SPAN) as f64 * blocks_a_day() as f64) as u64;
                    crate::net::lock(&SIZED).get_or_insert_with(HashMap::new).insert((symbol.to_string(), *d), bytes.max(1));
                }
            }
        }
        Ok(days.into_iter().map(|d| BookDay { day: d, bytes: known(d).unwrap_or(1), url: s.market.to_string() }).collect())
    }

    /// Reads a day of a market's book from the chain into a recording's events (`on`), oldest first.
    pub fn book_day(&self, symbol: &str, day: &BookDay, on: &mut dyn FnMut(Event) -> io::Result<()>, progress: &mut dyn FnMut(BookProgress), cancel: &AtomicBool) -> Result<BookGot, Error> {
        let total = day.bytes.max(1);
        Ok(self.replay_day(symbol, day.day, on, &mut |done, all, t, events| progress(BookProgress { read: total * done / all.max(1), total, t, events }), cancel)?.got)
    }

    /// A day (`day` = its 00:00 UTC in ms) of a market's book, with what the reading found. `progress` hears the
    /// blocks done, the day's blocks, the time reached and the events written.
    pub fn replay_day(&self, symbol: &str, day: i64, on: &mut dyn FnMut(Event) -> io::Result<()>, progress: &mut dyn FnMut(u64, u64, i64, u64), cancel: &AtomicBool) -> Result<Replay, Error> {
        if day.rem_euclid(DAY) != 0 || day <= spot(symbol)?.opened {
            return Err(Error::Unknown("Kuru's book is read a whole day at a time, from the day after its market was made.".into()));
        }
        let h = head()?;
        if (day + DAY) / 1000 > h.1 {
            return Err(Error::Unknown("That day is not over on the chain yet.".into()));
        }
        let first = first_at(day / 1000, h)?;
        let last = first_at((day + DAY) / 1000, h)? - 1;
        self.replay_blocks(symbol, first, last, Some(day), on, progress, cancel)
    }

    /// A market's book as it changes, from the chain's finalized blocks: the book at the newest one written whole,
    /// then the logs of the blocks after it about once a second, read against the chain's book every 1,000 blocks
    /// and written whole at every minute mark, as a past day is. `hand` gets the events of each read (none when
    /// nothing happened: the market is still followed). Runs until `cancel`, or until the RPC fails for good (the
    /// caller starts it again, from a new book).
    pub fn follow(&self, symbol: &str, hand: &mut dyn FnMut(Vec<Event>), cancel: &AtomicBool) -> Result<(), Error> {
        let s = spot(symbol)?;
        let sc = scale(&s)?;
        let (mut last, sec) = finalized()?;
        let mut anchors = vec![(last, sec)];
        let batch = std::cell::RefCell::new(Vec::new());
        let mut push = |e: Event| -> io::Result<()> {
            batch.borrow_mut().push(e);
            Ok(())
        };
        let mut f = Follower::seeded(&s, sc, last, Clock::new(anchors.clone()).ms(last, sec), &mut push)?;
        hand(batch.take());
        loop {
            let until = now_ms() + POLL_MS;
            while now_ms() < until && !cancel.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            if cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            let (head, sec) = finalized()?;
            if head > last {
                anchors.push((head, sec));
                if anchors.len() > ANCHORS {
                    anchors.drain(..anchors.len() - ANCHORS);
                }
                let clock = Clock::new(anchors.clone());
                // after a long wait (a slow answer, a sleeping Mac) the blocks missed are read in stretches
                let mut a = last + 1;
                while a <= head && !cancel.load(Ordering::Relaxed) {
                    let b = (a + SPAN * CALLS - 1).min(head);
                    f.stretch(a, b, &checks_in(a, b), &clock)?;
                    last = b;
                    a = b + 1;
                }
                // the minutes that passed without a log are a book that did not change
                let t = clock.ms(last, clock.sec(last).unwrap_or(sec)).max(f.out.r.got.to);
                f.out.marks(&f.book, t)?;
            }
            hand(batch.take());
        }
    }

    /// Blocks `[first, last]` of a market's book (a day, or any stretch: the tests read one). The first whole book
    /// is at `t0`, or at the first block's time.
    #[allow(clippy::too_many_arguments)]
    pub fn replay_blocks(&self, symbol: &str, first: u64, last: u64, t0: Option<i64>, on: &mut dyn FnMut(Event) -> io::Result<()>, progress: &mut dyn FnMut(u64, u64, i64, u64), cancel: &AtomicBool) -> Result<Replay, Error> {
        let s = spot(symbol)?;
        let sc = scale(&s)?;
        if last < first || first < 2 {
            return Err(Error::Unknown("That stretch of blocks is empty.".into()));
        }
        let clock = Clock::new(times(&marks(first, last))?);
        let t0 = t0.unwrap_or_else(|| clock.ms(first, clock.sec(first).unwrap_or(0)));
        let all = last - first + 1;
        replay(&s, sc, first, last, &clock, t0, on, &mut |done, t, ev| progress(done, all, t, ev), cancel)
    }
}

/// The blocks whose times a stretch's clock is drawn from: the block before it, its first, every 1,000th and its last.
fn marks(first: u64, last: u64) -> Vec<u64> {
    let mut marks: Vec<u64> = vec![first - 1, first];
    marks.extend((first.div_ceil(CHECK_EVERY) * CHECK_EVERY..=last).step_by(CHECK_EVERY as usize));
    marks.push(last);
    marks.sort();
    marks.dedup();
    marks
}

// ---- one real order (`proof real`, docs/real-orders.md)

/// Kuru's own contracts on Monad (docs.kuru.io, mainnet deployment of 15 Oct 2026): AccountCore holds what a trader
/// deposited, the WithdrawalLimiter sits beside it, and USDC is every market's quote. WMON wraps the native MON a MON
/// order pays or gets (on 22 Dec 2026 the simplest MON trades wrote only its Deposit, Withdrawal and Transfer). With
/// the market and its base token, they are all a trade on one book writes logs from.
const KURU_OWN: [&str; 4] = [
    "0x264123a9b96cc1193944cc25c188f1bd3dfa670e",
    "0xf059f4aab49bd3afb62134145eeaf38fe103f0ea",
    "0x754704bc059f8c67012fed69bc8a327a5aafb603",
    "0x3bd359c1119da7da1d913d1c4d2b7c461115433a",
];

/// A transaction that took liquidity from a Kuru market, as the chain recorded it.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Taker {
    pub symbol: &'static str,
    pub block: u64,
    /// The block's second on the chain.
    pub sec: i64,
    /// 1 bought, -1 sold.
    pub side: i8,
    /// Coins filled, and their average price before the fee.
    pub coins: f64,
    pub avg: f64,
    pub fills: usize,
    /// Contracts that wrote a log in the transaction and are none of the market, its base token, Kuru's own
    /// contracts or the sender: a router or another pool took part, so the order was not one book's alone.
    pub others: Vec<String>,
    /// Logs the market wrote earlier in the same block, from other transactions: the book had moved inside it.
    pub before: usize,
}

/// The taker side and the size of the fills of one transaction on `market`, out of its receipt's logs.
fn taken(logs: &[Value], market: &str, sc: Scale) -> Result<(i8, f64, f64, usize), Error> {
    let (mut side, mut coins, mut cost, mut n) = (0i8, 0.0, 0.0, 0usize);
    for l in logs {
        let addr = l["address"].as_str().unwrap_or("").to_lowercase();
        if addr.as_str() != market || l["topics"][0].as_str().map(str::to_lowercase).as_deref() != Some(T_TRADES) {
            continue;
        }
        for f in fills(&hex_bytes(&l["data"])?).map_err(not_understood)?.1 {
            // the resting order is the maker's: the taker is on the other side
            let s = if f.maker_buy { -1 } else { 1 };
            if side != 0 && s != side {
                return Err(Error::Unknown("That transaction both bought and sold on one market: it is not one order.".into()));
            }
            side = s;
            let q = sc.size(f.size);
            coins += q;
            cost += q * sc.price(f.price);
            n += 1;
        }
    }
    if n == 0 || !(coins > 0.0) {
        return Err(Error::Unknown("That transaction took nothing from a Kuru book.".into()));
    }
    Ok((side, coins, cost / coins, n))
}

impl Kuru {
    /// The time `replay_blocks(symbol, first, last, ..)` gives the events of `block`, in ms: the same clock.
    pub fn block_ms(&self, first: u64, last: u64, block: u64) -> Result<i64, Error> {
        let clock = Clock::new(times(&marks(first, last))?);
        let sec = match clock.sec(block) {
            Some(s) => s,
            None => times(&[block])?[0].1,
        };
        Ok(clock.ms(block, sec))
    }

    /// One transaction that took from a Kuru market: which market, its block, its side, what it filled and at what
    /// average price, and whether anything but that one book took part. Three POSTs to Monad's RPC.
    pub fn taker(&self, tx: &str) -> Result<Taker, Error> {
        let r = rpc(&[("eth_getTransactionReceipt", json!([tx]))])?.remove(0);
        if r.is_null() {
            return Err(Error::Unknown(format!("Monad has no transaction {tx}.")));
        }
        if r["status"].as_str() != Some("0x1") {
            return Err(Error::Unknown(format!("The transaction {tx} failed on the chain.")));
        }
        let logs = r["logs"].as_array().cloned().unwrap_or_default();
        let addr = |l: &Value| l["address"].as_str().unwrap_or("").to_lowercase();
        let books: BTreeSet<String> = logs.iter().filter(|l| l["topics"][0].as_str().map(str::to_lowercase).as_deref() == Some(T_TRADES)).map(addr).collect();
        let s = match books.iter().filter_map(|a| super::SPOTS.iter().find(|s| s.market == a.as_str())).collect::<Vec<_>>()[..] {
            [one] => *one,
            [] => return Err(Error::Unknown(format!("The transaction {tx} took nothing from a Kuru market this app knows."))),
            _ => return Err(Error::Unknown(format!("The transaction {tx} took from more than one Kuru market: it is not one order."))),
        };
        let (side, coins, avg, fills) = taken(&logs, s.market, scale(&s)?)?;
        let from = r["from"].as_str().unwrap_or("").to_lowercase();
        let others: Vec<String> = logs
            .iter()
            .map(addr)
            .filter(|a| a.as_str() != s.market && a.as_str() != s.token && *a != from && !KURU_OWN.contains(&a.as_str()))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let (Some(block), Some(index)) = (hex_u64(&r["blockNumber"]), hex_u64(&r["transactionIndex"])) else {
            return Err(Error::Shape("a receipt of Monad's RPC lacks its block".into()));
        };
        let same = rpc(&[logs_call(s.market, block, block)])?.remove(0);
        let before = same.as_array().map_or(0, |a| a.iter().filter(|l| hex_u64(&l["transactionIndex"]).is_some_and(|i| i < index)).count());
        Ok(Taker { symbol: s.symbol, block, sec: times(&[block])?[0].1, side, coins, avg, fills, others, before })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A record of a book log as the contract packs it (`flags` bit 7 = resting, bit 0 = a bid).
    fn book_rec(user: u64, live: bool, buy: bool, price: u32, size: u128, id: u64) -> Vec<u8> {
        let mut w = [0u8; 32];
        let put = |w: &mut [u8; 32], v: u128, low: u32, width: u32| {
            for i in 0..width {
                if (v >> i) & 1 == 1 {
                    let bit = low + i;
                    w[31 - (bit / 8) as usize] |= 1 << (bit % 8);
                }
            }
        };
        put(&mut w, user as u128, 216, 40);
        put(&mut w, (if live { 0x80 } else { 0 }) | (buy as u128), 200, 8);
        put(&mut w, price as u128, 168, 32);
        put(&mut w, size, 72, 96);
        put(&mut w, id as u128, 8, 64);
        let mut r = w.to_vec();
        r.extend_from_slice(&[0u8; 7]);
        r
    }

    fn book_log(recs: &[Vec<u8>]) -> Vec<u8> {
        let payload: Vec<u8> = recs.concat();
        let mut d = vec![0u8; 32];
        let mut w = [0u8; 32];
        w[31] = 64;
        d.extend_from_slice(&w);
        let mut len = [0u8; 32];
        len[24..].copy_from_slice(&(payload.len() as u64).to_be_bytes());
        d.extend_from_slice(&len);
        d.extend_from_slice(&payload);
        d.resize(d.len().div_ceil(32) * 32, 0);
        d
    }

    #[test]
    fn records_read_back() {
        let d = book_log(&[book_rec(7, true, true, 749_600, 12_345_678_901_234, 99), book_rec(7, false, false, 751_900, 5, 100), book_rec(0, false, false, 0, 0, 0)]);
        let r = book_records(&d).unwrap();
        assert_eq!(r, vec![
            Rec::Live { id: 99, buy: true, price: 749_600, size: 12_345_678_901_234 },
            Rec::Gone { id: 100, buy: false, price: 751_900, size: 5 },
            Rec::Mark,
        ]);
        assert!(book_records(&d[..64]).is_err());
        // a field across the two halves of the word: size spans bits 72 to 167
        let big = (1u128 << 95) | 3;
        assert_eq!(book_records(&book_log(&[book_rec(1, true, false, 1, big, 1)])).unwrap()[0], Rec::Live { id: 1, buy: false, price: 1, size: big });
    }

    #[test]
    fn a_book_kept_order_by_order() {
        let mut b = Rebuilt::seeded(&Image { bids: vec![(100, 50)], asks: vec![(110, 40)], levels: 400 });
        let mut ch = Vec::new();
        b.rec(&Rec::Live { id: 1, buy: true, price: 100, size: 10 }, &mut ch);
        b.rec(&Rec::Live { id: 2, buy: false, price: 111, size: 7 }, &mut ch);
        assert_eq!((b.size(1, 100), b.size(-1, 111)), (60, 7));
        // the same id again replaces the order
        b.rec(&Rec::Live { id: 1, buy: true, price: 99, size: 4 }, &mut ch);
        assert_eq!((b.size(1, 100), b.size(1, 99)), (50, 4));
        // a fill leaves what the record says is left, dust included
        b.fill(&Fill { id: 2, maker_buy: false, passive: false, price: 111, size: 6, left: 0 }, &mut ch);
        assert_eq!(b.size(-1, 111), 0);
        // an order that rested before the start goes by its record's figures
        b.rec(&Rec::Gone { id: 77, buy: true, price: 100, size: 30 }, &mut ch);
        b.fill(&Fill { id: 78, maker_buy: false, passive: false, price: 110, size: 15, left: 25 }, &mut ch);
        assert_eq!((b.size(1, 100), b.size(-1, 110), b.unknown), (20, 25, 2));
        // a passive fill moves nothing: its band's own log did
        b.fill(&Fill { id: 0, maker_buy: true, passive: true, price: 99, size: 4, left: 0 }, &mut ch);
        assert_eq!(b.size(1, 99), 4);
        assert_eq!(b.side(1), vec![(100, 20), (99, 4)]);
        assert_eq!(b.side(-1), vec![(110, 25)]);
        // the chain wins where it was read, and only as deep as it was read
        let n = b.set_to(&Image { bids: vec![(100, 21)], asks: vec![(110, 25), (112, 3)], levels: 2 }, &mut ch);
        assert_eq!(n, 3, "100 differs, 99 is gone, 112 is new; the asks were read two deep");
        assert_eq!((b.size(1, 100), b.size(1, 99), b.size(-1, 112)), (21, 0, 3));
    }

    #[test]
    fn a_whole_book_of_a_minute_holds_nothing_that_came_after_it() {
        // a block a second, block 100 in the 60th
        let clock = Clock::new(vec![(100, 60), (300, 260), (400, 360)]);
        let log = |block: u64, recs: &[Vec<u8>]| Log { block, sec: block as i64 - 40, topic: T_BOOK.into(), data: book_log(recs) };
        let (gone, new) = (book_rec(7, false, false, 110, 40, 5), book_rec(7, true, false, 105, 9, 6));
        let mut ev: Vec<Event> = Vec::new();
        {
            let mut on = |e: Event| -> io::Result<()> { ev.push(e); Ok(()) };
            let sc = Scale { price: 1, size: 1, tick: 1 };
            let book = Rebuilt::seeded(&Image { bids: vec![(100, 50)], asks: vec![(110, 40), (120, 80)], levels: 400 });
            let mut f = Follower { s: spot("MON").unwrap(), book, out: Out { on: &mut on, sc, r: Replay::default(), next_whole: 0 } };
            f.out.whole(&f.book, 60_500).unwrap();
            // nothing for more than two minutes, then the best ask goes; the chain's own book a while later says 7 at 120
            let img = Image { bids: vec![(100, 50)], asks: vec![(105, 9), (120, 7)], levels: 64 };
            f.apply(&[log(230, &[gone]), log(240, &[new])], BTreeMap::from([(300, (img, true))]), 300, &clock).unwrap();
        }
        let best = |t0: i64, t1: i64| -> Vec<(i64, Vec<(f64, f64)>)> {
            ev.iter().filter_map(|e| match e { Event::Book { t, asks, .. } if (t0..t1).contains(t) => Some((*t, asks.clone())), _ => None }).collect()
        };
        let before = vec![(110.0, 40.0), (120.0, 80.0)];
        assert_eq!(best(60_000, 190_000), vec![(60_500, before.clone()), (120_000, before.clone()), (180_000, before)], "quiet minutes: the book did not change yet");
        // an order sent right on the third minute, ten seconds before the change: it takes the ask of 110
        let mut book = truefill_core::tape::Book::default();
        ev.iter().take_while(|e| e.t() <= 180_000).for_each(|e| book.apply(e));
        assert_eq!(book.walk(1, 10.0).avg, 110.0);
        assert_eq!(best(190_000, 300_000), vec![(240_000, vec![(105.0, 9.0), (120.0, 80.0)])], "after both logs, before the chain's book was read");
        assert!(ev.windows(2).all(|w| w[0].t() <= w[1].t()));
    }

    #[test]
    fn block_times_go_forward_inside_their_second() {
        let c = Clock::new(vec![(1_000, 100), (2_000, 402)]);
        // 302 ms a block: block 1,010 is 3 s after block 1,000
        assert_eq!(c.ms(1_010, 103), 103_520);
        // held inside its own second
        assert_eq!(c.ms(1_010, 104), 104_000);
        assert_eq!(c.ms(1_010, 102), 102_999);
        let ts: Vec<i64> = (1_000..2_000).map(|b| c.ms(b, 100 + ((b - 1_000) as i64 * 302 + 500) / 1000)).collect();
        assert!(ts.windows(2).all(|w| w[0] <= w[1]));
        assert_eq!(c.sec(2_000), Some(402));
    }
}
