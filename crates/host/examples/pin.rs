//! Did a new version of the order book simulator (`crates/fill/Cargo.toml`) move an answer? The same recordings through
//! both builds: single orders of three sizes with three delays every 20 seconds, and 18 quoting rules.
//!
//! ```text
//! cargo run --release -p truefill-host --example pin -- run old.json hyperliquid tapes/AAVE.tape ...   # before
//! cargo run --release -p truefill-host --example pin -- run new.json hyperliquid tapes/AAVE.tape ...   # after
//! cargo run --release -p truefill-host --example pin -- compare old.json new.json
//! ```
//!
//! `compare` ends with 1 when an answer differs by more than one part in a billion. A difference needs its cause before
//! the new version stays: orders that really happened decide who is right (`docs/real-orders.md`, `crates/fill/tests/orders.rs`).

use serde_json::{json, Value};
use truefill_fill::{click, quote, Cfg, QuoteCfg, Rule, Sides, Size, Spread, GAP_MS};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("run") if args.len() > 3 => run(&args[1], &args[2], &args[3..]),
        Some("compare") if args.len() == 3 => compare(&args[1], &args[2]),
        _ => {
            eprintln!("pin run <out.json> <venue> <tape>... | pin compare <old.json> <new.json>");
            std::process::exit(2);
        }
    }
}

fn run(out: &str, venue: &str, tapes: &[String]) {
    let book_first = venue == "hyperliquid";
    let gap_ms = if venue == "kuru" { 65_000 } else { GAP_MS };
    let mut all: Vec<Value> = Vec::new();
    for tape in tapes {
        let ev = truefill_live::read(std::path::Path::new(tape), 0, i64::MAX).expect("a recording");
        let (Some(first), Some(last)) = (ev.first(), ev.last()) else { continue };
        let (from, to) = (first.t() + 60_000, last.t() - 60_000);
        let mut orders: Vec<Value> = Vec::new();
        for (usd, delay) in [(100.0, 0u64), (100.0, 300), (20_000.0, 0), (20_000.0, 300), (200_000.0, 100)] {
            let cfg = Cfg { gap_ms, book_first, ..Cfg::new(delay, 0.00045) };
            for side in [1i8, -1] {
                orders.extend((from..to).step_by(20_017).map(|t| {
                    let answer = click(&ev, t, side, usd, &cfg).map_or_else(|e| json!(e.to_string()), |x| json!(x));
                    json!({ "t": t, "side": side, "usd": usd, "delay_ms": delay, "answer": answer })
                }));
            }
        }
        let mut quotes: Vec<Value> = Vec::new();
        for spread in [Spread::Ticks(1.0), Spread::Bps(1.0), Spread::Bps(3.0)] {
            for usd in [50.0, 5_000.0] {
                for (delay, refresh_ms) in [(0u64, 1_000i64), (100, 1_000), (100, 30_000)] {
                    let rule = Rule { spread, size: Size::Usd(usd), refresh_ms, max_inv: usd * 10.0, skew_bps: 1.0, sides: Sides::Both };
                    let cfg = QuoteCfg { rule, submit_ms: delay, cancel_ms: delay, maker_fee: 0.00015, taker_fee: 0.00045, gap_ms, book_first, tick: None };
                    quotes.push(json!({ "rule": rule, "delay_ms": delay, "answer": quote(&ev, &cfg) }));
                }
            }
        }
        println!("{tape}: {} events, {} orders, {} quoting runs", ev.len(), orders.len(), quotes.len());
        all.push(json!({ "tape": tape, "orders": orders, "quotes": quotes }));
    }
    std::fs::write(out, serde_json::to_string(&all).unwrap()).expect("the answers are written");
}

/// Two answers alike: every number to one part in a billion, everything else exactly.
fn alike(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => match (x.as_f64(), y.as_f64()) { (Some(x), Some(y)) => (x - y).abs() <= 1e-9 * x.abs().max(1.0), _ => x == y },
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(x, y)| alike(x, y)),
        (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().all(|(k, x)| y.get(k).is_some_and(|y| alike(x, y))),
        _ => a == b,
    }
}

fn compare(old: &str, new: &str) {
    let read = |p: &str| -> Vec<Value> { serde_json::from_str(&std::fs::read_to_string(p).expect("a file of `pin run`")).expect("a file of `pin run`") };
    let (a, b) = (read(old), read(new));
    assert_eq!(a.len(), b.len(), "the same recordings in both");
    let mut moved = 0;
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x["tape"], y["tape"], "the same recordings in the same order");
        let tape = x["tape"].as_str().unwrap_or("");
        for kind in ["orders", "quotes"] {
            let (Some(x), Some(y)) = (x[kind].as_array(), y[kind].as_array()) else { panic!("a file of `pin run`") };
            let other: Vec<_> = x.iter().zip(y).filter(|(x, y)| !alike(x, y)).collect();
            println!("{} {kind}: {} compared, {} differ", tape, x.len(), other.len() + x.len().abs_diff(y.len()));
            if let Some((x, y)) = other.first() { println!("  old {}\n  new {}", short(x), short(y)); }
            moved += other.len() + x.len().abs_diff(y.len());
        }
    }
    if moved > 0 { std::process::exit(1); }
}

fn short(v: &Value) -> String { v.to_string().chars().take(400).collect() }
