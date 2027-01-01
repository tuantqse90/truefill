//! What the tests that read a recording a page at a time share: the reader, and the recordings.
#![allow(dead_code)]

use flate2::read::GzDecoder;
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::Path;
use truefill_core::tape::{decode, Event};
use truefill_fill::venue;

/// What a reader of recordings hands over: the events up to `to`, from the last whole book at or before `from`
/// (or the first one after it).
pub fn load(ev: &[Event], from: i64, to: i64) -> Vec<Event> {
    let start = ev.iter().rposition(|e| matches!(e, Event::Book { .. }) && e.t() <= from).or_else(|| ev.iter().position(|e| matches!(e, Event::Book { .. }))).unwrap_or(ev.len());
    let end = ev.partition_point(|e| e.t() <= to);
    if start < end { ev[start..end].to_vec() } else { Vec::new() }
}

/// A small generator of the same numbers every run.
pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 { self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); self.0 >> 33 }
    pub fn below(&mut self, n: u64) -> u64 { self.next() % n }
}

/// Twelve minutes of a made-up market: a moment every 100 ms, a mid that walks a tick at a time, 30 levels a side,
/// trades at the touch, a whole book every 30 s. A reconnect at 03:00 (8 s of silence, then a whole book), 9 s of
/// silence at 07:00 with no book after it, and from 09:00 to 09:20 only three levels a side.
pub fn made_up() -> Vec<Event> {
    const T0: i64 = 1_800_000_000_000;
    let tick = |n: i64| n as f64 / 100.0;
    let mut rng = Rng(7);
    let (mut mid, mut ev): (i64, Vec<Event>) = (10_000, Vec::new());
    let mut book: std::collections::BTreeMap<(i8, i64), f64> = Default::default();
    let mut whole_due = true;
    for n in 0..7_200i64 {
        let t = T0 + n * 100 + rng.below(40) as i64;
        let s = n / 10;
        if (180..188).contains(&s) || (420..429).contains(&s) { if s == 187 { whole_due = true; } continue; }
        if n % 300 == 0 { whole_due = true; }
        match rng.below(7) { 0 | 1 => mid += 1, 2 | 3 => mid -= 1, 4 if n % 2 == 0 => mid += 3, _ => {} }
        let depth = if (540..560).contains(&s) { 3 } else { 30 };
        let mut now: std::collections::BTreeMap<(i8, i64), f64> = Default::default();
        for k in 1..=depth {
            now.insert((1, mid - k), 5.0 + ((mid - k) % 13) as f64 + (n % 5) as f64 * if k % 4 == 0 { 1.0 } else { 0.0 });
            now.insert((-1, mid + k), 4.0 + ((mid + k) % 11) as f64 + (n % 3) as f64 * if k % 5 == 0 { 1.0 } else { 0.0 });
        }
        // a trade prints before the book that shows it
        if !whole_due && rng.below(3) == 0 {
            let side = if rng.below(2) == 0 { 1i8 } else { -1 };
            let price = book.keys().filter(|k| k.0 == -side).map(|k| k.1).reduce(|a, b| if side > 0 { a.min(b) } else { a.max(b) });
            if let Some(p) = price { ev.push(Event::Trade { t, price: tick(p), size: 1.0 + rng.below(6) as f64, side, hidden: false }); }
        }
        if whole_due {
            let bids = now.iter().rev().filter(|(k, _)| k.0 == 1).map(|(k, s)| (tick(k.1), *s)).collect();
            let asks = now.iter().filter(|(k, _)| k.0 == -1).map(|(k, s)| (tick(k.1), *s)).collect();
            ev.push(Event::Book { t, bids, asks });
            whole_due = false;
        } else {
            for (k, _) in book.iter().filter(|(k, _)| !now.contains_key(k)) { ev.push(Event::Level { t, side: k.0, price: tick(k.1), size: 0.0 }); }
            for (k, s) in now.iter().filter(|(k, s)| book.get(k) != Some(s)) { ev.push(Event::Level { t, side: k.0, price: tick(k.1), size: *s }); }
        }
        book = now;
    }
    ev
}

/// Twenty made-up seconds, every level change and trade (`scripts/made_up_books.py`).
pub fn twenty_seconds() -> Vec<Event> {
    decode(&std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/made_up_20s.tape")).expect("the 20 s recording"), 0).unwrap()
}

/// Seventy-five made-up seconds in the shape of Hyperliquid's messages: a whole book about every 18 s.
pub fn seventy_five_seconds() -> Vec<Event> {
    let file = std::fs::File::open(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/made_up_75s.jsonl.gz")).expect("the 75 s recording");
    let mut ev = Vec::new();
    for line in BufReader::new(GzDecoder::new(file)).lines() {
        let (_, v, m): (i64, String, Value) = serde_json::from_str(&line.unwrap()).unwrap();
        if v == "H" { ev.extend(venue::hyperliquid(&m, "SOL")); }
    }
    venue::tape(ev)
}

