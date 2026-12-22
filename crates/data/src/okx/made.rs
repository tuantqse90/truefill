//! Made-up files in the shape of OKX's own, for the tests: the venue's terms do not let its files be passed on, so none lies
//! in this repository. Prices, sizes and times come from a counter; what is copied is the form, and what the readers
//! had trouble with in the real ones (looked at on 22 Dec 2026):
//!
//! * the book: a tar of one file, a snapshot of 400 levels a side 3 ms after midnight, then a line every 10 ms, now and
//!   then 20 or 30, most of them one to three levels and often of one side only; numbers as text without closing zeros; a
//!   level that leaves and is back inside 100 ms; a level that goes twice; the price moving on while an order eats levels;
//! * the trades: a CSV with Windows line ends whose first line is seconds before midnight, several trades in one
//!   millisecond, one order at several prices;
//! * the funding: a zip of one CSV, three rates a day, from the hour the venue's month begins.

use std::fmt::Write as _;
use std::io::Write as _;

/// 9 Dec 2026 00:00 UTC.
pub const DAY0: i64 = 1_796_774_400_000;
pub const SYMBOL: &str = "MADE-USDT-SWAP";
/// The levels of a side in the snapshot, and how long the lines go on.
const DEEP: i64 = 400;
const LONG_MS: i64 = 8_000;

struct Dice(u64);
impl Dice {
    /// 0 to `n` - 1.
    fn roll(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % n
    }
}

fn price(tick: i64) -> String { format!("{}", tick as f64 / 100.0) }

fn levels(list: &[(i64, u64)]) -> String {
    let one: Vec<String> = list.iter().map(|(p, s)| format!("[\"{}\",\"{}\",\"{}\"]", price(*p), *s as f64 / 100.0, s.div_ceil(4_000))).collect();
    format!("[{}]", one.join(","))
}

/// The book's lines and the trades' CSV of the same seconds.
pub fn book_and_trades() -> (String, String) {
    let mut dice = Dice(0x5eed_0f_b00c);
    // the best bid; the best ask is a tick above it
    let mut bid = 10_000i64;
    let mut book = String::new();
    let mut trades = String::from("instrument_name,trade_id,side,price,size,created_time,source\r\n");
    let mut id = 1_000u64;
    let mut sold = |trades: &mut String, side: &str, tick: i64, size: u64, t: i64| {
        id += 1;
        let _ = write!(trades, "{SYMBOL},{id},{side},{},{},{t},0\r\n", price(tick), size as f64 / 100.0);
    };
    let mut line = |t: i64, action: &str, asks: &[(i64, u64)], bids: &[(i64, u64)]| {
        let _ = writeln!(book, "{{\"instId\":\"{SYMBOL}\",\"action\":\"{action}\",\"ts\":\"{t}\",\"asks\":{},\"bids\":{}}}", levels(asks), levels(bids));
    };
    let full = |dice: &mut Dice, from: i64, way: i64| -> Vec<(i64, u64)> { (0..DEEP).map(|k| (from + way * k, 100 + dice.roll(200_000))).collect() };
    let (asks, first_bids) = (full(&mut dice, bid + 1, 1), full(&mut dice, bid, -1));
    sold(&mut trades, "buy", bid + 1, 60, DAY0 - 1_126);
    line(DAY0 + 3, "snapshot", &asks, &first_bids);
    // inside the first moment: before the first book a reader has, so it is left out
    sold(&mut trades, "buy", bid + 1, 1, DAY0 + 4);

    let (mut t, mut n) = (DAY0 + 3, 0u64);
    while t < DAY0 + LONG_MS {
        t += match dice.roll(100) { 0 => 30, 1..=18 => 20, _ => 10 };
        n += 1;
        let size = |dice: &mut Dice| 100 + dice.roll(200_000);
        if n % 70 == 0 {
            // one order eats two levels, and the price stays there: up, then down, then up again
            let up = n % 140 == 0;
            let (a, b) = (size(&mut dice), size(&mut dice));
            for k in 0..2 {
                let tick = if up { bid + 1 + k } else { bid - k };
                sold(&mut trades, if up { "buy" } else { "sell" }, tick, 100 + 300 * k as u64, t);
            }
            if up { line(t, "update", &[(bid + 1, 0), (bid + 2, 0)], &[(bid + 1, a), (bid + 2, b)]); bid += 2; }
            else { line(t, "update", &[(bid, a), (bid - 1, b)], &[(bid, 0), (bid - 1, 0)]); bid -= 2; }
            continue;
        }
        if n % 23 == 0 {
            // a level far from the price goes, goes once more, and is back 2 ms later as it was
            let (far, was) = first_bids[300 + (n / 23) as usize];
            line(t, "update", &[], &[(far, 0)]);
            line(t + 1, "update", &[], &[(far, 0)]);
            line(t + 2, "update", &[], &[(far, was)]);
            t += 10;
            continue;
        }
        let many = [1, 1, 1, 2, 2, 3, 5][dice.roll(7) as usize];
        let (mut asks, mut bids) = (Vec::new(), Vec::new());
        for _ in 0..many {
            // near the price most of the time; the best level itself changes its size and never goes here
            let off = (dice.roll(12) * dice.roll(4)) as i64;
            let s = if off > 0 && dice.roll(6) == 0 { 0 } else { size(&mut dice) };
            let (side, tick) = if dice.roll(2) == 0 { (&mut asks, bid + 1 + off) } else { (&mut bids, bid - off) };
            if !side.iter().any(|x: &(i64, u64)| x.0 == tick) { side.push((tick, s)); }
        }
        asks.sort();
        bids.sort_by_key(|x| -x.0);
        line(t, "update", &asks, &bids);
        if dice.roll(5) == 0 && t < DAY0 + LONG_MS - 200 {
            let buy = dice.roll(2) == 0;
            for _ in 0..1 + dice.roll(4) { sold(&mut trades, if buy { "buy" } else { "sell" }, if buy { bid + 1 } else { bid }, 1 + dice.roll(900), t + 4); }
        }
    }
    (book, trades)
}

/// A file as the venue packs a day of book: one `.data` in a tar, ended by zeros up to a full record.
pub fn tar(name: &str, body: &[u8]) -> Vec<u8> {
    let mut head = [0u8; 512];
    head[..name.len()].copy_from_slice(name.as_bytes());
    for (at, text) in [(100, "0000644\0"), (108, "0000000\0"), (116, "0000000\0"), (148, "        "), (156, "0"), (257, "ustar\x0000")] { head[at..at + text.len()].copy_from_slice(text.as_bytes()); }
    head[124..136].copy_from_slice(format!("{:011o}\0", body.len()).as_bytes());
    head[136..148].copy_from_slice(format!("{:011o}\0", DAY0 / 1000).as_bytes());
    let sum: u32 = head.iter().map(|b| *b as u32).sum();
    head[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    let mut out = [&head[..], body].concat();
    out.resize((out.len() + 1_024).next_multiple_of(10_240), 0);
    out
}

pub fn gz(body: &[u8]) -> Vec<u8> {
    let mut w = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    w.write_all(body).unwrap();
    w.finish().unwrap()
}

/// The start of the venue's month of funding: 16:00 UTC of 31 Oct 2026.
pub const MONTH0: i64 = 1_793_462_400_000;

/// Ninety rates, three a day; the first is the venue's usual one, some are below zero, most have a long tail of digits.
pub fn funding_csv() -> String {
    let mut dice = Dice(0xfee5);
    let mut out = String::from("instrument_name,funding_rate,funding_time\r\n");
    for k in 0..90i64 {
        let rate = match k { 0 => "0.0001".to_string(), 1 => "0.0000123456789012".to_string(), _ => format!("{}0.0000{:012}", if dice.roll(4) == 0 { "-" } else { "" }, 1 + dice.roll(999_999_999_999)) };
        let _ = write!(out, "{SYMBOL},{rate},{}\r\n", MONTH0 + k * 8 * 3_600_000);
    }
    out
}

/// A zip of one deflated file.
pub fn zip(name: &str, body: &[u8]) -> Vec<u8> {
    let mut w = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    w.write_all(body).unwrap();
    let packed = w.finish().unwrap();
    let mut crc = flate2::Crc::new();
    crc.update(body);
    // version, flags, method, time, day, crc, packed, size, the name's length, no extra field
    let mut about = Vec::new();
    for x in [20u16, 0, 8, 0, 0x5b9e] { about.extend(x.to_le_bytes()); }
    for x in [crc.sum(), packed.len() as u32, body.len() as u32] { about.extend(x.to_le_bytes()); }
    for x in [name.len() as u16, 0] { about.extend(x.to_le_bytes()); }
    let mut out = [&b"PK\x03\x04"[..], &about, name.as_bytes(), &packed].concat();
    let dir = out.len() as u32;
    out.extend([&b"PK\x01\x02"[..], &20u16.to_le_bytes(), &about, &[0u8; 14], name.as_bytes()].concat());
    let long = out.len() as u32 - dir;
    out.extend(b"PK\x05\x06\0\0\0\0\x01\0\x01\0");
    for x in [long, dir] { out.extend(x.to_le_bytes()); }
    out.extend([0, 0]);
    out
}
