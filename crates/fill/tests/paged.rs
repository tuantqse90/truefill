//! A recording read a stretch at a time gives the check the whole recording gives, bit for bit.
//!
//! Three recordings: 20 s of Lighter SOL, 75 s of Hyperliquid SOL (whole books only) and twelve made-up minutes
//! with a whole book every 30 s, two holes (one a reconnect with a new whole book, one silent) and a thin stretch.
//! Hundreds of trades of every exit kind are priced twice: on `load(from, to)` of the trade's whole reach at once,
//! and through `check_paged` with pages from 40 ms (a second on the long one) to an hour.

use flate2::read::GzDecoder;
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::Path;
use truefill_core::engine::Trade;
use truefill_core::tape::{decode, Event};
use truefill_fill::{check, check_paged, reach, venue, Cfg, FillError};

/// What a reader of recordings hands over: the events up to `to`, from the last whole book at or before `from`
/// (or the first one after it).
fn load(ev: &[Event], from: i64, to: i64) -> Vec<Event> {
    let start = ev.iter().rposition(|e| matches!(e, Event::Book { .. }) && e.t() <= from).or_else(|| ev.iter().position(|e| matches!(e, Event::Book { .. }))).unwrap_or(ev.len());
    let end = ev.partition_point(|e| e.t() <= to);
    if start < end { ev[start..end].to_vec() } else { Vec::new() }
}

fn trade(side: i8, t_in: i64, t_out: i64, inp: f64, out: f64, q: f64, why: &str) -> Trade {
    let gross = side as f64 * q * (out - inp);
    let fee = 0.00028 * q * (inp + out);
    Trade { side, i: 0, j: 1, t_in, t_out, inp, out, q, why: why.into(), gross, fee, fund: 0.0, net: gross - fee, stop: None, take: None }
}

/// A small generator of the same numbers every run.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 { self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); self.0 >> 33 }
    fn below(&mut self, n: u64) -> u64 { self.next() % n }
}

/// Twelve minutes of a made-up market: a moment every 100 ms, a mid that walks a tick at a time, 30 levels a side,
/// trades at the touch, a whole book every 30 s. A reconnect at 03:00 (8 s of silence, then a whole book), 9 s of
/// silence at 07:00 with no book after it, and from 09:00 to 09:20 only three levels a side.
fn made_up() -> Vec<Event> {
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
            if let Some(p) = price { ev.push(Event::Trade { t, price: tick(p), size: 1.0 + rng.below(6) as f64, side }); }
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

fn lighter() -> Vec<Event> {
    decode(&std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sol_lighter_20s.tape")).expect("the Lighter fixture"), 0).unwrap()
}

fn hyperliquid() -> Vec<Event> {
    let file = std::fs::File::open(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hl_sol_75s.jsonl.gz")).expect("the Hyperliquid fixture");
    let mut ev = Vec::new();
    for line in BufReader::new(GzDecoder::new(file)).lines() {
        let (_, v, m): (i64, String, Value) = serde_json::from_str(&line.unwrap()).unwrap();
        if v == "H" { ev.extend(venue::hyperliquid(&m, "SOL")); }
    }
    venue::tape(ev)
}

/// Trades of every exit kind, entered every `every` ms of the recording: stops and takes near and far (some
/// never reached), exits by signal after a while, and the end of the test.
fn trades(ev: &[Event], every: i64, coins: f64, tick: f64, holds: &[i64]) -> Vec<Trade> {
    let (from, to) = (ev.first().unwrap().t(), ev.last().unwrap().t());
    let mut book = truefill_core::tape::Book::default();
    let (mut out, mut i, mut n) = (Vec::new(), 0, 0usize);
    let mut t = from - every;
    while t <= to + every {
        while i < ev.len() && ev[i].t() <= t { book.apply(&ev[i]); i += 1; }
        let mid = book.mid().unwrap_or(100.0);
        for side in [1i8, -1] {
            let s = side as f64;
            let hold = holds[n % holds.len()];
            n += 1;
            for ticks in [1.0, 4.0, 15.0, 400.0] {
                out.push(trade(side, t, t + hold, mid, mid - s * ticks * tick, coins, "Stop"));
                out.push(trade(side, t, t + hold, mid, mid + s * ticks * tick, coins, "Take"));
            }
            out.push(trade(side, t, t + hold, mid, mid + tick, coins, "Signal"));
            out.push(trade(side, t, t + hold, mid, mid - tick, coins, "End"));
            // an order the book is too thin for, and one that makes no sense
            out.push(trade(side, t, t + hold, mid, mid, coins * 1e6, "Signal"));
        }
        t += every;
    }
    out.push(trade(0, from + 1_000, from + 2_000, 1.0, 1.0, 1.0, "Signal"));
    out
}

/// Every trade twice: on its whole reach at once, and a stretch at a time with each page. Returns what the whole
/// way found: `(priced, skipped by reason)`.
fn same(name: &str, ev: &[Event], list: &[Trade], step: i64, cfg: &Cfg, pages: &[i64]) -> (usize, Vec<(FillError, usize)>) {
    let mut whole = Vec::new();
    for t in list {
        let (a, b) = reach(t, step, cfg);
        whole.push(check(&load(ev, a, b), std::slice::from_ref(t), step, cfg));
    }
    for &page in pages {
        let (mut asked, mut longest, mut beyond) = (0usize, 0i64, 0usize);
        for (t, w) in list.iter().zip(&whole) {
            let (_, hi) = reach(t, step, cfg);
            let mut read = |from: i64, to: i64| { asked += 1; longest = longest.max(to - from); if to > hi { beyond += 1; } load(ev, from, to) };
            let p = check_paged(&mut read, std::slice::from_ref(t), step, cfg, page);
            assert_eq!(p.rows, w.rows, "{name}, page {page} ms: the {} of {} entered at {}", t.why, t.out, t.t_in);
            assert_eq!(p.skips, w.skips, "{name}, page {page} ms: the {} of {} entered at {}", t.why, t.out, t.t_in);
            assert_eq!((p.candles.to_bits(), p.true_net.to_bits(), p.kept.map(f64::to_bits)), (w.candles.to_bits(), w.true_net.to_bits(), w.kept.map(f64::to_bits)));
        }
        // nothing after a trade's reach is read, and no stretch is longer than a page and its lead
        let pad = cfg.gap_ms.max(2_000) + 1_000;
        assert_eq!(beyond, 0);
        assert!(longest <= (pad + page.max(pad)).max(2 * pad + cfg.delay_ms as i64), "{name}, page {page}: a stretch of {longest} ms");
        assert!(asked >= list.len());
    }
    let rows: usize = whole.iter().map(|c| c.rows.len()).sum();
    let mut why: Vec<(FillError, usize)> = Vec::new();
    for s in whole.iter().flat_map(|c| &c.skips) {
        match why.iter_mut().find(|w| w.0 == s.why) { Some(w) => w.1 += 1, None => why.push((s.why, 1)) }
    }
    let kinds = |k: &str| whole.iter().flat_map(|c| &c.rows).filter(|r| r.why == k).count();
    println!("{name}: {} trades, {rows} priced ({} stops, {} takes, {} by signal, {} at the end), skipped {why:?}; the same with pages of {pages:?} ms", list.len(), kinds("Stop"), kinds("Take"), kinds("Signal"), kinds("End"));
    (rows, why)
}

fn count(why: &[(FillError, usize)], e: FillError) -> usize { why.iter().find(|w| w.0 == e).map(|w| w.1).unwrap_or(0) }

#[test]
fn twelve_made_up_minutes_with_holes() {
    let ev = made_up();
    let books = ev.iter().filter(|e| matches!(e, Event::Book { .. })).count();
    println!("made up: {} events, {books} whole books", ev.len());
    assert!(ev.len() > 50_000 && books >= 20);
    let list = trades(&ev, 19_700, 40.0, 0.01, &[3_000, 20_000, 70_000, 240_000]);
    for (delay, gap, pages) in [(300u64, 5_000i64, &[1_000i64, 6_100, 30_000, 3_600_000][..]), (0, 5_000, &[30_000][..]), (1_500, 2_000, &[2_500, 3_600_000][..])] {
        let cfg = Cfg { gap_ms: gap, ..Cfg::new(delay, 0.00028) };
        let (rows, why) = same(&format!("made up, delay {delay} ms, hole {gap} ms"), &ev, &list, 60_000, &cfg, pages);
        // every way a trade can end is in it, and every reason one can be refused
        assert!(rows > list.len() / 3, "{rows} of {}", list.len());
        for e in [FillError::Outside, FillError::Gap, FillError::Thin, FillError::BadOrder] { assert!(count(&why, e) > 0, "no trade was refused with {e:?}"); }
    }
}

#[test]
fn twenty_seconds_of_lighter() {
    let ev = lighter();
    let list = trades(&ev, 700, 265.0, 0.001, &[900, 4_000, 11_000]);
    for (delay, gap) in [(350u64, 5_000i64), (0, 300)] {
        let cfg = Cfg { gap_ms: gap, ..Cfg::new(delay, 0.00028) };
        let (rows, _) = same(&format!("Lighter SOL 20 s, delay {delay} ms, hole {gap} ms"), &ev, &list, 2_000, &cfg, &[40, 333, 3_000, 3_600_000]);
        assert!(rows > 50, "{rows}");
    }
}

#[test]
fn seventy_five_seconds_of_hyperliquid() {
    let ev = hyperliquid();
    let list = trades(&ev, 2_300, 30.0, 0.01, &[1_500, 9_000, 40_000]);
    let cfg = Cfg::new(100, 0.00045);
    let (rows, _) = same("Hyperliquid SOL 75 s", &ev, &list, 5_000, &cfg, &[40, 2_500, 20_000, 3_600_000]);
    assert!(rows > 50, "{rows}");
}

/// A cut recording: the hole the whole recording shows is a hole to the paged check too, even when the stretch
/// it holds ends in silence.
#[test]
fn a_hole_is_a_hole_whatever_the_stretch() {
    let mut ev = lighter();
    let from = ev[0].t();
    // seven seconds of silence in the middle
    ev.retain(|e| e.t() < from + 6_000 || e.t() > from + 13_000);
    let cfg = Cfg::new(300, 0.00028);
    let list = trades(&ev, 450, 100.0, 0.001, &[600, 9_000]);
    let (rows, why) = same("Lighter SOL 20 s with 7 s cut out", &ev, &list, 1_000, &cfg, &[40, 500, 2_000, 3_600_000]);
    assert!(rows > 20 && count(&why, FillError::Gap) > 20, "{rows} priced, {why:?}");
}
