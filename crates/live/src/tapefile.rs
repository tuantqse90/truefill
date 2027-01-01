//! A recording on disk: the events of one market, in blocks.
//!
//! The file is `TFTAPE1\n` and then blocks, each `[t0: i64][bytes: u32][events: u32]` (little endian) followed by
//! the events as `truefill_core::tape::encode` writes them. A block is written whole or not at all from the
//! reader's point of view: a file cut in the middle of a block (the app was killed) reads up to the last whole one.
//!
//! The next bit down says the events are deflated (every block this writer makes is; a book changes a few prices
//! many times, so a block shrinks to about a fifth).
//!
//! The top bit of `events` says the block begins with a whole book. The recorder writes one every few minutes
//! ([`Writer::wants_book`]), so a reader that wants an hour out of a week starts at the nearest such block and
//! does not decode what came before.
//!
//! The last event of a file that was closed in order is a block of its own: the end of the file is then the start
//! of its last block, which [`info`] reads from the headers alone.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::Serialize;
use truefill_core::tape::{decode, encode, Event};

const MAGIC: &[u8; 8] = b"TFTAPE1\n";

/// What a recording holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Recorded {
    /// The venue's time of the first and of the last event (0 when the file is empty).
    pub from: i64,
    pub to: i64,
    pub events: u64,
    pub bytes: u64,
}

/// Appends events to a recording, a block every two seconds or every 4,096 events.
pub struct Writer {
    path: PathBuf,
    file: File,
    buf: Vec<Event>,
    since: Instant,
    last_t: i64,
    done: Recorded,
    booked: Instant,
    /// Events in a block at most.
    block: usize,
}

/// Events in a block of a recording written as it happens.
const BLOCK: usize = 4096;

/// The top bit of a block's event count: the block begins with a whole book.
const WHOLE: u32 = 1 << 31;
/// The next bit: the block's events are deflated.
const PACKED: u32 = 1 << 30;
/// The bits of the count that are flags.
const FLAGS: u32 = WHOLE | PACKED;
/// How often the recorder is asked for a whole book.
const BOOK_EVERY_MS: u128 = 5 * 60 * 1000;

impl Writer {
    /// A new file, or an old one to add to (its last, cut block is dropped first).
    pub fn open(path: &Path) -> io::Result<Writer> {
        if let Some(d) = path.parent() { std::fs::create_dir_all(d)?; }
        let mut file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?;
        let (done, good) = scan(&mut file, |_| {})?;
        if good == 0 { file.set_len(0)?; file.seek(SeekFrom::Start(0))?; file.write_all(MAGIC)?; } else { file.set_len(good)?; file.seek(SeekFrom::Start(good))?; }
        let last_t = done.to;
        Ok(Writer { path: path.to_path_buf(), file, buf: Vec::new(), since: Instant::now(), last_t, done: Recorded { bytes: good.max(MAGIC.len() as u64), ..done }, booked: Instant::now(), block: BLOCK })
    }
    pub fn path(&self) -> &Path { &self.path }
    /// A recording whose file takes no write, for the tests (a full disk can not be had there).
    #[cfg(test)]
    pub(crate) fn refused(path: &Path) -> Writer {
        let mut w = Writer::open(path).expect("the test's own file");
        w.file = File::open(path).expect("the test's own file");
        w
    }

    /// Blocks of up to `n` events. A file written in one go (a day read from a venue's own files) takes large
    /// ones: a reader starts at a whole book anyway, and a day is then a few hundred blocks, not thousands.
    pub fn blocks_of(mut self, n: usize) -> Writer {
        self.block = n.clamp(1, 1 << 20);
        self
    }

    /// Closes the file in order and says what it holds. (Dropping the writer does the same and says nothing.)
    pub fn finish(mut self) -> io::Result<Recorded> {
        self.end()?;
        Ok(self.done.clone())
    }

    /// Writes what waits in memory, the last event as a block of its own.
    fn end(&mut self) -> io::Result<()> {
        if self.buf.len() > 1 {
            let last = self.buf.pop();
            self.flush()?;
            self.buf.extend(last);
        }
        self.flush()
    }

    /// True when it is time to push the whole book again (as an `Event::Book`), so the file can be read from here.
    pub fn wants_book(&self) -> bool { self.booked.elapsed().as_millis() >= BOOK_EVERY_MS }

    /// Add an event. A whole book always starts a block of its own, which is what lets a reader begin there.
    pub fn push(&mut self, e: Event) -> io::Result<()> {
        if matches!(e, Event::Book { .. }) { self.flush()?; self.booked = Instant::now(); }
        self.buf.push(e);
        if self.buf.len() >= self.block { self.flush()?; }
        Ok(())
    }
    /// Call often: writes the block when two seconds have passed since the last one.
    pub fn tick(&mut self) -> io::Result<()> {
        if !self.buf.is_empty() && self.since.elapsed().as_millis() >= 2000 { self.flush()?; }
        Ok(())
    }
    pub fn flush(&mut self) -> io::Result<()> {
        self.since = Instant::now();
        if self.buf.is_empty() { return Ok(()); }
        // times never go back inside a file: a block starts where the one before ended
        let t0 = self.buf[0].t().max(self.last_t);
        let bytes = pack(&encode(&self.buf, t0))?;
        let mut head = Vec::with_capacity(16 + bytes.len());
        head.extend_from_slice(&t0.to_le_bytes());
        head.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        let whole = if matches!(self.buf[0], Event::Book { .. }) { WHOLE } else { 0 };
        head.extend_from_slice(&(self.buf.len() as u32 | whole | PACKED).to_le_bytes());
        head.extend_from_slice(&bytes);
        self.file.write_all(&head)?;
        self.file.flush()?;
        let last = self.buf.iter().map(|e| e.t()).fold(t0, i64::max);
        if self.done.events == 0 { self.done.from = t0; }
        self.done.to = last;
        self.last_t = last;
        self.done.events += self.buf.len() as u64;
        self.done.bytes += head.len() as u64;
        self.buf.clear();
        Ok(())
    }
    /// What is on disk so far, plus what waits in memory.
    pub fn recorded(&self) -> Recorded {
        let mut r = self.done.clone();
        if let Some(e) = self.buf.last() { r.to = r.to.max(e.t()); if r.events == 0 { r.from = self.buf[0].t(); } }
        r.events += self.buf.len() as u64;
        r
    }
}

impl Drop for Writer {
    fn drop(&mut self) { let _ = self.end(); }
}

/// One block of a file: where its events start, how long they are, its first time, whether it begins with a whole
/// book, whether its events are deflated.
#[derive(Clone, Copy)]
struct Block {
    at: u64,
    len: u64,
    t0: i64,
    whole: bool,
    packed: bool,
}

fn pack(raw: &[u8]) -> io::Result<Vec<u8>> {
    let mut z = flate2::write::DeflateEncoder::new(Vec::with_capacity(raw.len() / 3), flate2::Compression::new(6));
    z.write_all(raw)?;
    z.finish()
}

fn unpack(b: &[u8]) -> io::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(b.len() * 5);
    flate2::read::DeflateDecoder::new(b).read_to_end(&mut out)?;
    Ok(out)
}

/// Walk the headers of the whole blocks of a file (no events are read). Gives what the file holds and where the
/// last whole block ends (0 = not a recording).
fn scan(file: &mut File, mut each: impl FnMut(Block)) -> io::Result<(Recorded, u64)> {
    let len = file.metadata()?.len();
    file.seek(SeekFrom::Start(0))?;
    let mut magic = [0u8; 8];
    if len < 8 || file.read_exact(&mut magic).is_err() || &magic != MAGIC { return Ok((Recorded::default(), 0)); }
    let (mut at, mut r, mut head) = (8u64, Recorded::default(), [0u8; 16]);
    while at + 16 <= len {
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(&mut head)?;
        let t0 = i64::from_le_bytes(head[0..8].try_into().unwrap());
        let n = u32::from_le_bytes(head[8..12].try_into().unwrap()) as u64;
        let events = u32::from_le_bytes(head[12..16].try_into().unwrap());
        if n > 64 << 20 || at + 16 + n > len { break; }
        each(Block { at: at + 16, len: n, t0, whole: events & WHOLE != 0, packed: events & PACKED != 0 });
        if r.events == 0 { r.from = t0; }
        r.events += (events & !FLAGS) as u64;
        r.to = r.to.max(t0);
        at += 16 + n;
    }
    r.bytes = at;
    Ok((r, at))
}

/// What a recording holds, without decoding it. The end time is the start of its last block: the exact end of a
/// file that was closed in order, up to a block early for one that was cut (the app was killed).
pub fn info(path: &Path) -> io::Result<Recorded> {
    let mut f = File::open(path)?;
    Ok(scan(&mut f, |_| {})?.0)
}

/// The events of a recording whose time is in `[from, to]`, in order. Because a book change means nothing without
/// the book it changes, the answer starts at the last whole book at or before `from` (or the first one after).
pub fn read(path: &Path, from: i64, to: i64) -> io::Result<Vec<Event>> {
    Reader::open(path)?.read(from, to)
}

/// A recording opened to be read many times: its blocks are found once, then any stretch is read from them. What
/// is added to the file after it was opened is not seen.
pub struct Reader {
    file: File,
    blocks: Vec<Block>,
    recorded: Recorded,
}

impl Reader {
    pub fn open(path: &Path) -> io::Result<Reader> {
        let mut file = File::open(path)?;
        let mut blocks: Vec<Block> = Vec::new();
        let recorded = scan(&mut file, |b| blocks.push(b))?.0;
        Ok(Reader { file, blocks, recorded })
    }

    /// What the file held when it was opened (see [`info`]).
    pub fn info(&self) -> &Recorded { &self.recorded }

    /// The events whose time is in `[from, to]`, as [`read`] gives them.
    pub fn read(&mut self, from: i64, to: i64) -> io::Result<Vec<Event>> {
        // blocks are in time order: those that begin at or before `to`
        let n = self.blocks.partition_point(|b| b.t0 <= to);
        let blocks = &self.blocks[..n];
        // decode from the last block that begins with a whole book and is not after `from`
        let first = blocks.iter().rposition(|b| b.whole && b.t0 <= from).or_else(|| blocks.iter().position(|b| b.whole)).unwrap_or(0);
        let mut all: Vec<Event> = Vec::new();
        for b in &blocks[first.min(blocks.len())..] { all.append(&mut events_of(&mut self.file, b)?); }
        let start = all.iter().rposition(|e| matches!(e, Event::Book { .. }) && e.t() <= from).or_else(|| all.iter().position(|e| matches!(e, Event::Book { .. }))).unwrap_or(all.len());
        let end = all.partition_point(|e| e.t() <= to);
        if start >= end { return Ok(Vec::new()); }
        all.truncate(end);
        all.drain(..start);
        Ok(all)
    }

    /// Every event of the file, first to last, a block in memory at a time.
    pub fn each(&mut self, f: &mut dyn FnMut(Event) -> io::Result<()>) -> io::Result<()> {
        for b in &self.blocks { for e in events_of(&mut self.file, b)? { f(e)?; } }
        Ok(())
    }
}

/// The events of one block.
fn events_of(file: &mut File, b: &Block) -> io::Result<Vec<Event>> {
    let mut body = vec![0u8; b.len as usize];
    file.seek(SeekFrom::Start(b.at))?;
    file.read_exact(&mut body)?;
    let raw = if b.packed { unpack(&body)? } else { body };
    decode(&raw, b.t0).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("truefill-live-{}-{name}", std::process::id()));
        let _ = std::fs::remove_file(&p);
        p
    }

    #[test]
    fn write_then_read() {
        let p = tmp("a.tape");
        let book = |t: i64, px: f64| Event::Book { t, bids: vec![(px - 1.0, 2.0)], asks: vec![(px + 1.0, 3.0)] };
        let mut w = Writer::open(&p).unwrap();
        w.push(book(1_000, 100.0)).unwrap();
        w.push(Event::Level { t: 1_100, side: 1, price: 99.5, size: 4.0 }).unwrap();
        w.flush().unwrap();
        w.push(Event::Trade { t: 2_000, price: 101.0, size: 1.0, side: 1, hidden: false }).unwrap();
        w.push(book(3_000, 110.0)).unwrap();
        w.push(Event::Level { t: 3_500, side: -1, price: 111.0, size: 0.0 }).unwrap();
        assert_eq!(w.recorded().events, 5);
        drop(w);
        assert_eq!(info(&p).unwrap().events, 5);
        // everything
        let all = read(&p, 0, i64::MAX).unwrap();
        assert_eq!(all.len(), 5);
        assert_eq!(all[0], book(1_000, 100.0));
        // from the middle: starts at the whole book before
        assert_eq!(read(&p, 2_500, 2_900).unwrap().len(), 3);
        // from after the second book: starts there
        let late = read(&p, 3_200, 9_000).unwrap();
        assert_eq!((late.len(), late[0].clone()), (2, book(3_000, 110.0)));
        // a file cut inside its last block reads up to the block before, and more can be added
        let len = std::fs::metadata(&p).unwrap().len();
        OpenOptions::new().write(true).open(&p).unwrap().set_len(len - 5).unwrap();
        // (the last event closed a block of its own: that block is the one lost, the whole book before it is kept)
        assert_eq!(read(&p, 0, i64::MAX).unwrap().len(), 4);
        let mut w = Writer::open(&p).unwrap();
        w.push(Event::Trade { t: 4_000, price: 1.0, size: 1.0, side: -1, hidden: false }).unwrap();
        drop(w);
        assert_eq!(read(&p, 0, i64::MAX).unwrap().len(), 5);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn a_closed_file_knows_its_end_and_large_blocks_read_the_same() {
        let (p, q) = (tmp("c.tape"), tmp("d.tape"));
        let events: Vec<Event> = (0..10_000i64).map(|i| if i % 2_500 == 0 { Event::Book { t: 1_000 + i, bids: vec![(99.0, 1.0)], asks: vec![(101.0, 1.0)] } } else { Event::Level { t: 1_000 + i, side: 1, price: 99.0, size: i as f64 } }).collect();
        let mut small = Writer::open(&p).unwrap();
        let mut large = Writer::open(&q).unwrap().blocks_of(1 << 16);
        for e in &events { small.push(e.clone()).unwrap(); large.push(e.clone()).unwrap(); }
        let done = large.finish().unwrap();
        drop(small);
        // the end is the last event's time, from the headers alone, whatever the size of a block
        assert_eq!((done.from, done.to, done.events), (1_000, 10_999, 10_000));
        assert_eq!(info(&q).unwrap(), done);
        assert_eq!((info(&p).unwrap().to, info(&p).unwrap().events), (10_999, 10_000));
        // the same events come back, whole or from the middle
        assert_eq!(read(&q, 0, i64::MAX).unwrap(), events);
        assert_eq!(read(&p, 0, i64::MAX).unwrap(), events);
        let (a, b) = (read(&p, 6_200, 7_000).unwrap(), read(&q, 6_200, 7_000).unwrap());
        assert_eq!(a, b);
        assert_eq!((a[0].t(), a.last().unwrap().t()), (6_000, 7_000));
        // large blocks: a whole book still starts one, so there are few of them
        let mut f = File::open(&q).unwrap();
        let mut n = 0;
        scan(&mut f, |_| n += 1).unwrap();
        assert_eq!(n, 5);
        // more can be added to a closed file, and it closes in order again
        let mut w = Writer::open(&q).unwrap();
        w.push(Event::Trade { t: 20_000, price: 1.0, size: 1.0, side: 1, hidden: false }).unwrap();
        w.push(Event::Trade { t: 20_500, price: 1.0, size: 1.0, side: 1, hidden: false }).unwrap();
        drop(w);
        assert_eq!(info(&q).unwrap().to, 20_500);
        let _ = (std::fs::remove_file(&p), std::fs::remove_file(&q));
    }

    #[test]
    fn not_a_recording() {
        let p = tmp("b.tape");
        std::fs::write(&p, b"hello").unwrap();
        assert_eq!(info(&p).unwrap(), Recorded::default());
        assert!(read(&p, 0, 10).unwrap().is_empty());
        let _ = std::fs::remove_file(&p);
    }
}
