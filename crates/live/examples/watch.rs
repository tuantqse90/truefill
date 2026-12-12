//! Listen to one market for a few seconds and print what arrives:
//!   cargo run -p truefill-live --example watch -- lighter 2 8 [file.tape]
//!   cargo run -p truefill-live --example watch -- hyperliquid SOL 8
//!   cargo run -p truefill-live --example watch -- binance SOLUSDT 8
//!   cargo run -p truefill-live --example watch -- okx SOL-USDT-SWAP 8      (a fifth word = coins in one contract: 0.01 for BTC)
//!   cargo run -p truefill-live --example watch -- read file.tape           (a recording read back, nothing asked from a venue)
use std::time::Duration;
use truefill_live::{read, Feed, Sub};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.get(1).map(String::as_str) == Some("read") { return replay(std::path::Path::new(a.get(2).expect("a recording"))); }
    let sub = match a.get(1).map(String::as_str) {
        Some("lighter") => Sub::Lighter { market_id: a[2].parse().expect("a market number") },
        Some("hyperliquid") => Sub::Hyperliquid { coin: a[2].clone() },
        Some("binance") => Sub::Binance { symbol: a[2].clone() },
        Some("okx") => Sub::Okx { inst: a[2].clone(), contract: a.get(5).and_then(|s| s.parse().ok()).unwrap_or(1.0) },
        _ => { eprintln!("watch <lighter|hyperliquid|binance|okx> <market> [seconds] [file]"); return; }
    };
    let secs: u64 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(8);
    let file = a.get(4).map(std::path::PathBuf::from);
    let f = Feed::start(sub);
    let mut on = false;
    for k in 0..secs * 2 {
        std::thread::sleep(Duration::from_millis(500));
        let s = f.snapshot(3, 2);
        if !on { if let (Some(p), true) = (&file, s.mid.is_some()) { f.record(p).expect("the file can be written"); on = true; } }
        if k % 2 == 1 { println!("{:?} events {} mid {:?} spread {:?} bid {:?} ask {:?} last {:?} rec {:?} {}", s.state, s.events, s.mid, s.spread, s.bids.first(), s.asks.first(), s.trades.first().map(|t| (t.price, t.size, t.side)), s.recording.as_ref().map(|r| (r.events, r.bytes)), s.why.unwrap_or_default()); }
    }
    let rec = f.stop_recording();
    f.stop();
    if let (Some(p), Some(r)) = (file, rec) {
        println!("recorded {r:?}");
        replay(&p);
    }
}

/// Reads a recording back and says how often its book was crossed: after any event (half a message can look
/// crossed) and at the end of a moment, when every event of one time stamp is in. Only the second is a fault.
fn replay(p: &std::path::Path) {
    let ev = read(p, 0, i64::MAX).expect("the recording reads back");
    let mut book = truefill_core::tape::Book::default();
    let (mut mid_way, mut ends) = (0, 0);
    for (i, e) in ev.iter().enumerate() {
        book.apply(e);
        if !book.crossed() { continue; }
        if ev.get(i + 1).is_none_or(|n| n.t() != e.t()) { ends += 1; } else { mid_way += 1; }
    }
    println!("read back {} events, crossed {} times inside a moment and {} times at the end of one, final mid {:?}, buy 100 coins {:?}", ev.len(), mid_way, ends, book.mid(), book.walk(1, 100.0));
}
