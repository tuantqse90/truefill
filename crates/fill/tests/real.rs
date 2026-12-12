//! True fill on real venue messages.
//!
//! * `tests/fixtures/sol_lighter_20s.tape`: 20 s of Lighter SOL (a whole book, then every level change and
//!   trade), cut from the design's recording by `make_the_lighter_fixture` and stored with `tape::encode`.
//! * `tests/fixtures/hl_sol_75s.jsonl.gz`: 75 s of Hyperliquid SOL WebSocket messages (`l2Book` and `trades`),
//!   recorded on 11 Dec 2026, one `[local_ms, "H", message]` a line, the traders' addresses taken out.
//! * the design's 10 minute recording (`raw.jsonl.gz`, not in the repo): `TRUEFILL_RAW=<path>` names it. Tests on
//!   it are skipped when the variable is not set.
//!
//! Run with `-- --nocapture` to read the figures.

use flate2::read::GzDecoder;
use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use truefill_core::engine::Trade;
use truefill_core::tape::{decode, encode, Book, Event, Walk};
use truefill_fill::{check, click, coverage, market, moments, stage, venue, Cfg, FillError};

/// The long recording, when `TRUEFILL_RAW` names one.
fn raw() -> Option<Vec<(i64, String, Value)>> { lines(Path::new(&std::env::var("TRUEFILL_RAW").ok()?)) }
const SOL: u64 = 2;

fn fixture(name: &str) -> PathBuf { Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name) }

/// The lines of a recording: (local ms, venue letter, message).
fn lines(path: &Path) -> Option<Vec<(i64, String, Value)>> {
    let file = std::fs::File::open(path).ok()?;
    Some(BufReader::new(GzDecoder::new(file)).lines().map(|l| serde_json::from_str(&l.unwrap()).unwrap()).collect())
}

/// The book at the end of every moment of a recording (a moment is the events of one timestamp).
fn each_moment(ev: &[Event], mut f: impl FnMut(i64, &Book)) {
    let mut book = Book::default();
    for (i, e) in ev.iter().enumerate() {
        book.apply(e);
        if i + 1 == ev.len() || ev[i + 1].t() > e.t() { f(e.t(), &book); }
    }
}

fn hand(ev: &[Event], at: i64, side: i8, coins: f64) -> Walk {
    let mut book = Book::default();
    for e in ev.iter().filter(|e| e.t() <= at) { book.apply(e); }
    book.walk(side, coins)
}

fn mid_at(ev: &[Event], at: i64) -> f64 {
    let mut book = Book::default();
    for e in ev.iter().filter(|e| e.t() <= at) { book.apply(e); }
    book.mid().unwrap()
}

/// Never crossed, never one-sided, and the spread: (median, largest) as a share of the mid.
fn spreads(ev: &[Event]) -> (f64, f64) {
    let mut all = Vec::new();
    each_moment(ev, |t, book| {
        assert!(!book.is_empty(), "one side of the book is empty at {t}");
        assert!(!book.crossed(), "the book is crossed at {t}: bid {:?} ask {:?}", book.bid(), book.ask());
        all.push(book.spread().unwrap());
    });
    all.sort_by(f64::total_cmp);
    (all[all.len() / 2], *all.last().unwrap())
}

fn lighter_sol(raw: &[(i64, String, Value)]) -> Vec<Event> {
    let mut ev = Vec::new();
    for (_, v, m) in raw { if v == "L" { ev.extend(venue::lighter(m, SOL)); } }
    venue::tape(ev)
}

/// A candle trade with the bar engine's own sums.
fn trade(side: i8, t_in: i64, t_out: i64, inp: f64, out: f64, q: f64, why: &str, fee: f64) -> Trade {
    let gross = side as f64 * q * (out - inp);
    let fee = fee * q * (inp + out);
    Trade { side, i: 0, j: 0, t_in, t_out, inp, out, q, why: why.into(), gross, fee, fund: 0.0, net: gross - fee, stop: None, take: None }
}

#[test]
fn lighter_sol_from_the_raw_recording() {
    let Some(raw) = raw() else { println!("skipped: TRUEFILL_RAW names no recording"); return; };

    // The venue numbers its book messages: none was missed inside a connection.
    let (mut prev, mut books, mut updates, mut missed) = (None, 0, 0, 0);
    for (_, v, m) in &raw {
        if v != "L" || m["channel"] != "order_book:2" { continue; }
        let Some((begin, nonce)) = venue::lighter_seq(m) else { continue; };
        if m["type"] == "subscribed/order_book" { books += 1; } else { updates += 1; if prev != Some(begin) { missed += 1; } }
        prev = Some(nonce);
    }
    assert_eq!(missed, 0);

    let ev = lighter_sol(&raw);
    let c = coverage(&ev, 1_000);
    assert!(c.starts_with_book && c.books == books && c.trades > 500 && c.levels > 9_000);
    let (median, widest) = spreads(&ev);
    assert!(widest < 0.002, "spread {widest}");
    println!("Lighter SOL, raw recording: {} messages of the book ({books} whole, {updates} changes, none missed), {} events ({} level changes, {} trades), {:.1} s, {} holes longer than 1 s {:?}",
        books + updates, c.events, c.levels, c.trades, (c.to - c.from) as f64 / 1000.0, c.gaps.len(), c.gaps.iter().map(|g| g.to - g.from).collect::<Vec<_>>());
    println!("Lighter SOL: never crossed at the end of a moment; spread median {:.3} bps, widest {:.3} bps", median * 1e4, widest * 1e4);

    // The cost of a market buy against the ask on screen, at every second of the recording.
    for delay in [0u64, 300] {
        let cfg = Cfg { delay_ms: delay, taker_fee: 0.0, gap_ms: 1_000 };
        let small = moments(&ev, 1, 15_000.0, &cfg, 1_000);
        let big = moments(&ev, 1, 150_000.0, &cfg, 1_000);
        assert!(small.n > 500 && small.thin == 0 && big.thin == 0);
        assert!(small.worst_bps < 20.0, "a $15,000 buy cost {} bps at {}", small.worst_bps, small.worst_t);
        assert!(small.avg_bps <= big.avg_bps);
        println!("Lighter SOL, delay {delay} ms, {} moments: $15k buy costs {:.3} bps on average, {:.3} at worst (at {}); $150k buy {:.3} on average, {:.3} at worst (at {})",
            small.n, small.avg_bps, small.worst_bps, small.worst_t, big.avg_bps, big.worst_bps, big.worst_t);
    }
    let t = c.from + 60_000;
    for usd in [15_000.0, 150_000.0] {
        let k = click(&ev, t, 1, usd, &Cfg { delay_ms: 0, taker_fee: 0.0, gap_ms: 1_000 }).unwrap();
        println!("Lighter SOL at {t}: ${usd} buy saw {:.3}, got {:.5}, {:.3} bps, {:.2} USD, {} levels used", k.saw, k.got, k.bps, k.cost, k.levels);
        assert!(k.left == 0.0 && k.bps >= 0.0);
    }
    // Inside a reconnect nothing is priced.
    let hole = c.gaps.iter().max_by_key(|g| g.to - g.from).unwrap();
    assert_eq!(market(&ev, (hole.from + hole.to) / 2, 1, 10.0, &Cfg::new(0, 0.0)), Err(FillError::Gap));

    let started = std::time::Instant::now();
    let m = moments(&ev, 1, 15_000.0, &Cfg::new(300, 0.0), 250);
    println!("Lighter SOL: {} moments at every 250 ms priced in {} ms", m.n, started.elapsed().as_millis());
}

#[test]
fn hyperliquid_trades_from_the_raw_recording() {
    let Some(raw) = raw() else { println!("skipped: TRUEFILL_RAW names no recording"); return; };
    let mut books = 0;
    for coin in ["HYPE", "BTC", "ETH", "SOL"] {
        let (mut sent, mut got) = (0, Vec::new());
        for (_, v, m) in &raw {
            if v != "H" { continue; }
            if m.get("levels").is_some() || m["channel"] == "l2Book" { books += 1; }
            sent += m.as_array().map_or(0, |a| a.iter().filter(|x| x["coin"] == coin).count());
            let ev = venue::hyperliquid(m, coin);
            // One message is one batch of trades in time order.
            assert!(ev.windows(2).all(|w| w[0].t() <= w[1].t()));
            got.extend(ev);
        }
        assert_eq!(got.len(), sent);
        assert!(got.iter().all(|e| matches!(e, Event::Trade { price, size, side, t } if *price > 0.0 && *size > 0.0 && side.abs() == 1 && *t > 1_700_000_000_000)));
        let buys = got.iter().filter(|e| matches!(e, Event::Trade { side: 1, .. })).count();
        println!("Hyperliquid {coin}, raw recording: {} trades read ({buys} buys, {} sells)", got.len(), got.len() - buys);
        if coin != "SOL" { assert!(!got.is_empty()); }
    }
    // The design's recorder only asked Hyperliquid for trades of HYPE, BTC and ETH.
    assert_eq!(books, 0);
    println!("Hyperliquid, raw recording: no book message and no SOL in it, so no Hyperliquid book can be built from this file (see the 75 s fixture)");
}

#[test]
fn hyperliquid_sol_from_recorded_messages() {
    let raw = lines(&fixture("hl_sol_75s.jsonl.gz")).expect("the Hyperliquid fixture");
    let mut ev = Vec::new();
    for (_, v, m) in &raw { if v == "H" { ev.extend(venue::hyperliquid(m, "SOL")); } }
    let all_trades = ev.iter().filter(|e| matches!(e, Event::Trade { .. })).count();
    let ev = venue::tape(ev);
    let c = coverage(&ev, 5_000);
    assert!(c.starts_with_book && c.books >= 4 && c.trades > 0 && c.levels == 0);
    // The first trades message replays old trades: they are dropped.
    assert!(c.trades < all_trades);
    for e in &ev {
        if let Event::Book { bids, asks, .. } = e {
            assert!(bids.len() == 20 && asks.len() == 20);
            assert!(bids.windows(2).all(|w| w[0].0 > w[1].0) && asks.windows(2).all(|w| w[0].0 < w[1].0));
        }
    }
    let (median, widest) = spreads(&ev);
    assert!(widest < 0.002);
    let images: Vec<i64> = ev.iter().filter(|e| matches!(e, Event::Book { .. })).map(Event::t).collect();
    println!("Hyperliquid SOL, 75 s fixture: {} whole books {} ms apart, {} trades after the first book; never crossed; spread median {:.3} bps, widest {:.3} bps",
        c.books, images.windows(2).map(|w| (w[1] - w[0]).to_string()).collect::<Vec<_>>().join(" "), c.trades, median * 1e4, widest * 1e4);
    // The venue sent a whole book only every 18 s or so: priced at those moments.
    for t in &images {
        for usd in [15_000.0, 150_000.0] {
            let k = click(&ev, *t, 1, usd, &Cfg::new(0, 0.0)).unwrap();
            assert!(k.bps >= 0.0);
            if usd == 15_000.0 { assert!(k.left == 0.0 && k.bps < 20.0); }
            // With nothing between the book and the order, the venue's fill is the hand walk of that book.
            let w = hand(&ev, *t, 1, k.coins);
            assert_eq!((k.got.to_bits(), k.levels, k.left), (w.avg.to_bits(), w.levels, w.left));
            println!("Hyperliquid SOL at {t}: ${usd} buy saw {:.3}, got {:.5}, {:.3} bps, {} levels used, {:.2} SOL left unfilled by the 20 levels shown", k.saw, k.got, k.bps, k.levels, k.left);
        }
    }
    // Between two books 18 s apart the book is not known: the default hole of 5 s refuses most moments.
    let strict = moments(&ev, 1, 15_000.0, &Cfg::new(0, 0.0), 1_000);
    let loose = moments(&ev, 1, 15_000.0, &Cfg { gap_ms: 30_000, ..Cfg::new(0, 0.0) }, 1_000);
    println!("Hyperliquid SOL: {} of {} seconds can be priced with holes of 5 s, {} when a book may be 30 s old", strict.n, (c.to - c.from) / 1000 + 1, loose.n);
    assert!(strict.n < loose.n);
}

#[test]
fn venue_messages_by_shape() {
    // Lighter: the whole book, a change, a trade, and what must give nothing.
    let book: Value = serde_json::from_str(r#"{"channel":"order_book:2","offset":1,"order_book":{"code":0,"asks":[{"price":"56.771","size":"336.015"},{"price":"56.769","size":"6.250"}],"bids":[{"price":"56.760","size":"2.000"},{"price":"56.768","size":"34.280"},{"price":"56.700","size":"0.000"}],"nonce":7,"begin_nonce":5},"timestamp":1796979355265,"type":"subscribed/order_book"}"#).unwrap();
    assert_eq!(venue::lighter(&book, 2), [Event::Book { t: 1796979355265, bids: vec![(56.768, 34.28), (56.76, 2.0)], asks: vec![(56.769, 6.25), (56.771, 336.015)] }]);
    assert_eq!(venue::lighter_seq(&book), Some((5, 7)));
    assert!(venue::lighter(&book, 3).is_empty());
    let change: Value = serde_json::from_str(r#"{"channel":"order_book:2","order_book":{"code":0,"asks":[{"price":"56.769","size":"0.000"}],"bids":[{"price":"56.768","size":"34.280"}],"nonce":9,"begin_nonce":7},"timestamp":1796979355310,"type":"update/order_book"}"#).unwrap();
    assert_eq!(venue::lighter(&change, 2), [Event::Level { t: 1796979355310, side: -1, price: 56.769, size: 0.0 }, Event::Level { t: 1796979355310, side: 1, price: 56.768, size: 34.28 }]);
    let trades: Value = serde_json::from_str(r#"{"channel":"trade:2","liquidation_trades":[{"market_id":2,"size":"0.5","price":"56.700","is_maker_ask":false,"timestamp":1796979355400}],"trades":[{"market_id":2,"size":"0.994","price":"56.769","is_maker_ask":true,"timestamp":1796979355348}],"type":"update/trade"}"#).unwrap();
    assert_eq!(venue::lighter(&trades, 2), [Event::Trade { t: 1796979355348, price: 56.769, size: 0.994, side: 1 }, Event::Trade { t: 1796979355400, price: 56.7, size: 0.5, side: -1 }]);
    let mut old = trades.clone();
    old["type"] = "subscribed/trade".into();
    assert!(venue::lighter(&old, 2).is_empty() && venue::lighter(&trades, 0).is_empty());
    assert!(venue::lighter(&serde_json::json!({"type": "connected"}), 2).is_empty());

    // Hyperliquid: the message whole, or only its data as the design's recorder kept it.
    let book: Value = serde_json::from_str(r#"{"channel":"l2Book","data":{"coin":"SOL","time":1796990125630,"levels":[[{"px":"57.312","sz":"790.14","n":13},{"px":"57.311","sz":"73.33","n":2}],[{"px":"57.313","sz":"71.98","n":2},{"px":"57.316","sz":"10.0","n":1}]]}}"#).unwrap();
    let want = [Event::Book { t: 1796990125630, bids: vec![(57.312, 790.14), (57.311, 73.33)], asks: vec![(57.313, 71.98), (57.316, 10.0)] }];
    assert_eq!(venue::hyperliquid(&book, "SOL"), want);
    assert_eq!(venue::hyperliquid(&book["data"], "SOL"), want);
    assert!(venue::hyperliquid(&book, "ETH").is_empty());
    let trades: Value = serde_json::from_str(r#"{"channel":"trades","data":[{"coin":"SOL","side":"A","px":"57.321","sz":"0.22","time":1796990126047,"tid":1},{"coin":"SOL","side":"B","px":"57.344","sz":"0.21","time":1796990147015,"tid":2},{"coin":"ETH","side":"B","px":"1441.0","sz":"1","time":1796990147015,"tid":3}]}"#).unwrap();
    let want = [Event::Trade { t: 1796990126047, price: 57.321, size: 0.22, side: -1 }, Event::Trade { t: 1796990147015, price: 57.344, size: 0.21, side: 1 }];
    assert_eq!(venue::hyperliquid(&trades, "SOL"), want);
    assert_eq!(venue::hyperliquid(&trades["data"], "SOL"), want);
    assert!(venue::hyperliquid(&serde_json::json!({"channel": "subscriptionResponse", "data": {"method": "subscribe"}}), "SOL").is_empty());

    // A session in replay order: by the venue's time, a trade before the book event of the same moment, and
    // nothing from before the first whole book.
    let session = vec![
        Event::Trade { t: 900, price: 1.0, size: 1.0, side: 1 },
        Event::Level { t: 950, side: 1, price: 1.0, size: 1.0 },
        Event::Book { t: 1_000, bids: vec![(1.0, 1.0)], asks: vec![(2.0, 1.0)] },
        Event::Level { t: 1_100, side: 1, price: 1.0, size: 2.0 },
        Event::Level { t: 1_100, side: -1, price: 2.0, size: 2.0 },
        Event::Trade { t: 1_100, price: 2.0, size: 0.5, side: 1 },
        Event::Trade { t: 1_050, price: 2.0, size: 0.1, side: 1 },
        Event::Trade { t: 1_000, price: 2.0, size: 0.2, side: 1 },
    ];
    let kinds: Vec<(i64, char)> = venue::tape(session).iter().map(|e| (e.t(), match e { Event::Book { .. } => 'B', Event::Level { side: 1, .. } => 'b', Event::Level { .. } => 'a', Event::Trade { .. } => 'T' })).collect();
    assert_eq!(kinds, [(1_000, 'B'), (1_050, 'T'), (1_100, 'T'), (1_100, 'b'), (1_100, 'a')]);
}

/// Cuts the fixture from the design's recording. Run by hand: `cargo test -p truefill-fill -- --ignored make_the_lighter_fixture`.
#[test]
#[ignore]
fn make_the_lighter_fixture() {
    let raw = raw().expect("TRUEFILL_RAW names the raw recording");
    let ev = lighter_sol(&raw);
    // 20 s from 25 s into the stretch the design drew, with the sweep of sells in the middle.
    let (from, to) = (1_796_979_397_765i64, 1_796_979_417_765i64);
    let mut book = Book::default();
    for e in ev.iter().filter(|e| e.t() <= from) { book.apply(e); }
    let mut cut = vec![Event::Book { t: from, bids: book.bids(usize::MAX), asks: book.asks(usize::MAX) }];
    cut.extend(ev.iter().filter(|e| e.t() > from && e.t() <= to).cloned());
    let bytes = encode(&cut, 0);
    assert!(bytes.len() < 300_000, "{} bytes", bytes.len());
    assert_eq!(decode(&bytes, 0).unwrap(), cut);
    std::fs::write(fixture("sol_lighter_20s.tape"), &bytes).unwrap();
    println!("wrote {} events, {} bytes", cut.len(), bytes.len());
}

#[test]
fn twenty_seconds_of_lighter_sol() {
    let bytes = std::fs::read(fixture("sol_lighter_20s.tape")).expect("the Lighter fixture");
    assert!(bytes.len() < 300_000);
    let ev = decode(&bytes, 0).unwrap();
    let c = coverage(&ev, 1_000);
    assert!(c.starts_with_book && c.gaps.is_empty() && c.books == 1 && c.trades > 20 && c.levels > 500);
    assert!((19_000..=20_000).contains(&(c.to - c.from)));
    let (median, widest) = spreads(&ev);
    assert!(widest < 0.002);
    println!("Lighter SOL, 20 s fixture: {} events ({} level changes, {} trades) in {} bytes; never crossed; spread median {:.3} bps, widest {:.3} bps",
        c.events, c.levels, c.trades, bytes.len(), median * 1e4, widest * 1e4);

    // Every 100 ms, both sides, three sizes: the venue's fill against a hand walk of the recorded book.
    let cfg = Cfg::new(0, 0.00028);
    let trades: Vec<(i64, f64, f64, i8)> = ev.iter().filter_map(|e| match e { Event::Trade { t, price, size, side } => Some((*t, *price, *size, *side)), _ => None }).collect();
    let (mut same, mut worse) = (0, 0);
    for t in (c.from..=c.to).step_by(100) {
        for side in [1i8, -1] {
            for coins in [10.0, 265.0, 2_650.0] {
                let f = market(&ev, t, side, coins, &cfg).unwrap();
                let w = hand(&ev, t, side, coins);
                assert!(f.left == 0.0 && w.left == 0.0);
                if f.avg.to_bits() == w.avg.to_bits() && f.levels == w.levels { same += 1; continue; }
                // It differs only where a trade took coins the book had not shown yet, and only for the worse.
                worse += 1;
                assert!(side as f64 * (f.avg - w.avg) > 0.0, "better than the book at {t}: {} against {}", f.avg, w.avg);
                assert!(trades.iter().any(|x| x.0 <= t && x.0 > t - 1_500 && x.3 == side), "no trade before {t} explains {} against {}", f.avg, w.avg);
            }
        }
    }
    println!("Lighter SOL, 20 s fixture: {same} orders equal a hand walk of the recorded book bit for bit, {worse} are worse because a trade had taken coins the book had not shown yet");
    assert!(same > 10 * worse.max(1));

    // The Check screen's figures on it.
    for delay in [0u64, 300] {
        let cfg = Cfg::new(delay, 0.00028);
        let small = moments(&ev, 1, 15_000.0, &cfg, 250);
        let big = moments(&ev, 1, 150_000.0, &cfg, 250);
        assert!(small.n >= 75 && small.thin == 0 && small.worst_bps < 20.0 && small.avg_bps <= big.avg_bps);
        println!("Lighter SOL, 20 s fixture, delay {delay} ms: $15k buy {:.3} bps on average, {:.3} at worst; $150k buy {:.3} on average, {:.3} at worst ({} moments)",
            small.avg_bps, small.worst_bps, big.avg_bps, big.worst_bps, small.n);
    }
    let k = click(&ev, c.from + 5_000, 1, 15_000.0, &Cfg::new(300, 0.00028)).unwrap();
    assert_eq!(k.t_fill, c.from + 5_300);
    println!("Lighter SOL, 20 s fixture: a $15k buy clicked 5 s in saw {:.3}, got {:.5} 300 ms later: {:.3} bps, {:.2} USD, {} levels", k.saw, k.got, k.bps, k.cost, k.levels);

    // A candle test's trades on it: one closed by the bot, one stopped where the sweep of sells went through.
    let cfg = Cfg::new(300, 0.00028);
    let (t_in, t_out) = (c.from + 2_000, c.from + 16_000);
    let lowest = { let mut low = f64::MAX; each_moment(&ev, |t, b| if t > t_in + 1_000 { low = low.min(b.mid().unwrap()); }); low };
    let entry = mid_at(&ev, t_in);
    let level = ((lowest + 0.004) * 1000.0).round() / 1000.0;
    assert!(level < entry, "the fixture has no fall after the entry: {entry} then {lowest}");
    let list = [
        trade(1, t_in, t_out, entry, mid_at(&ev, t_out), 265.0, "Cross", 0.00028),
        trade(1, t_in, t_out, entry, level, 265.0, "Stop", 0.00028),
        trade(1, c.to - 100, c.to + 5_000, entry, entry, 265.0, "Cross", 0.00028),
    ];
    let r = check(&ev, &list, 1_000, &cfg);
    assert_eq!((r.covered, r.skipped, r.skips[0].i, r.skips[0].why), (2, 1, 2, FillError::Outside));
    for row in &r.rows {
        assert!((row.delay + row.stop + row.book - (row.true_net - row.candles)).abs() < 1e-9);
        println!("Lighter SOL, 20 s fixture, {} of 265 SOL: candles {:.2}, true fill {:.2} (delay {:.2}, stop {:.2}, spread and depth {:.2}); in {:.3} -> {:.5}, out {:.3} -> {:.5}",
            row.why, row.candles, row.true_net, row.delay, row.stop, row.book, list[row.i].inp, row.entry, list[row.i].out, row.exit);
    }
    // Everything between the stop level and the stop's fill is the stop part, whichever way the market went
    // in the 300 ms the order travelled.
    let stop = &r.rows[1];
    assert!((stop.stop - 265.0 * (stop.exit - level)).abs() < 1e-9 && stop.t_exit > t_in + 300);
    assert!((r.delay + r.stop + r.book - (r.true_net - r.candles)).abs() < 1e-9);

    // The picture of it.
    let s = stage(&ev, c.from, c.to, 80, 120);
    assert!(s.mid.iter().all(Option::is_some) && s.trades.len() == c.trades && s.max > 0.0);
    assert!(s.depth.iter().any(|v| *v > 0.0) && s.depth.iter().any(|v| *v < 0.0));
}
