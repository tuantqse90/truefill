//! Tests that call the venues. They are ignored by default; run them one at a time:
//!
//! ```text
//! cargo test -p truefill-data --test live -- --ignored --test-threads=1 --nocapture
//! ```
//!
//! Each of the three small tests makes a handful of requests (SOL, 1h, the last 10 days). The reference test
//! makes about 40 to Lighter and takes about a minute. The data folder they use stays in the system's temporary
//! folder between runs, so that a ban Binance hands out in one run is still known to the next.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use truefill_data::{banned_until, download, fill_gaps, venue, Bar, Binance, Error, Gap, Okx, Progress, Store, Venue};

const H: i64 = 3_600_000;
const DAY: i64 = 24 * H;

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64
}

/// One folder for every live test (a ban file must outlive a run).
fn live_root() -> PathBuf {
    std::env::temp_dir().join("truefill-data-live")
}

/// The live folder with the venue's own markets wiped.
fn live_store(venue: &str) -> Store {
    let _ = std::fs::remove_dir_all(live_root().join("markets").join(venue));
    Store::open(live_root())
}

/// Opening the store is what makes a ban written by an earlier run known to this one.
fn stop_if_banned(venue: &str) {
    let _ = Store::open(live_root());
    if let Some(until) = banned_until(venue) {
        panic!("{venue} blocked this address until {until} ms: the live test did NOT run and made no call");
    }
}

/// Markets, a 10 day download, a cut and a refill, funding. `funding_minute` is the minute of the hour funding
/// events are filed under: 59 on every venue, a charge on the hour moved one minute back.
fn small(v: &dyn Venue, symbol: &str, funding_minute: i64, least_funding: usize) {
    stop_if_banned(v.id());
    let store = live_store(v.id());
    let never = AtomicBool::new(false);

    // ---- the market list ----
    let list = v.markets().unwrap_or_else(|e| panic!("{} markets: {e}", v.name()));
    let m = list.iter().find(|m| m.symbol == symbol).unwrap_or_else(|| panic!("{} lists no {symbol}", v.name()));
    println!("{}: {} markets; {symbol} price {} change {:+.2} % volume ${:.0} funding {:+.5} %/h open interest ${:.0} taker fee {} decimals {}/{}",
        v.name(), list.len(), m.price, m.change_24h * 100.0, m.volume_24h, m.funding, m.open_interest, m.taker_fee, m.price_decimals, m.size_decimals);
    assert!(list.len() > 50, "{} markets", list.len());
    assert!(m.price > 1.0 && m.price < 10_000.0, "a sane SOL price, got {}", m.price);
    assert!(m.change_24h.abs() < 0.9 && m.volume_24h > 100_000.0, "change {} volume {}", m.change_24h, m.volume_24h);
    assert!(m.funding.abs() < 1.0, "funding in percent per hour, got {}", m.funding);
    assert!((0.0..0.01).contains(&m.taker_fee) && m.price_decimals <= 8 && m.size_decimals <= 8);
    assert!(list.windows(2).all(|w| w[1].volume_24h.is_nan() || w[0].volume_24h >= w[1].volume_24h), "the busiest market first");
    store.save_markets(v.id(), &list);
    assert_eq!(store.markets(v.id()).map(|(_, l)| l.len()), Some(list.len()));

    // ---- 10 days of 1h ----
    let now = now_ms();
    let (from, to) = (now - 10 * DAY, now);
    let mut pages = 0;
    let s = download(&store, v, symbol, "1h", from, to, &mut |p: Progress| if p.phase == "candles" && p.done > 0 && p.done < p.total { pages += 1 }, &never).unwrap_or_else(|e| panic!("{} download: {e}", v.name()));
    let bars = store.bars(v.id(), symbol, "1h").unwrap();
    let (a, b) = ((from + H - 1) / H * H, to / H * H);
    let expected = ((b - a) / H + 1) as usize;
    println!("{}: asked {expected} bars, got {} ({} new, {} funding events), first {} last {}", v.name(), bars.len(), s.bars_new, s.funding_new, s.first, s.last);
    // The hour that just started may have no candle yet at the venue; every closed hour must be there.
    assert!(bars.len() == expected || (bars.len() == expected - 1 && bars.last().map(|x| x.t) == Some(b - H)), "{} bars for {expected} hours", bars.len());
    assert_eq!(bars[0].t, a);
    assert!(bars.windows(2).all(|w| w[1].t - w[0].t == H), "times step by exactly one hour");
    assert!(s.gaps.is_empty() && store.gaps(v.id(), symbol, "1h").is_empty() && !s.cancelled);
    assert_eq!((s.bars, s.bars_new), (bars.len(), bars.len()));
    assert!(bars.iter().all(|x| x.h >= x.o.max(x.c) && x.l <= x.o.min(x.c) && x.l > 0.0 && x.v >= 0.0), "candles make sense");
    assert_eq!(std::fs::metadata(store.root().join("markets").join(v.id()).join(symbol).join("1h.bars")).unwrap().len(), bars.len() as u64 * 48);

    // ---- cut 30 bars from the middle, find the gap, fill it ----
    let cut_from = a + 100 * H;
    let before: Vec<Bar> = bars.iter().copied().filter(|x| x.t >= cut_from && x.t < cut_from + 30 * H).collect();
    assert_eq!(store.cut(v.id(), symbol, "1h", cut_from, cut_from + 29 * H).unwrap(), 30);
    assert_eq!(store.gaps(v.id(), symbol, "1h"), [Gap { from: cut_from, to: cut_from + 29 * H, bars: 30 }]);
    let s = fill_gaps(&store, v, symbol, "1h", &mut |_| {}, &never).unwrap_or_else(|e| panic!("{} fill_gaps: {e}", v.name()));
    assert_eq!((s.bars_new, s.gaps.len(), s.bars), (30, 0, bars.len()));
    let after: Vec<Bar> = store.bars(v.id(), symbol, "1h").unwrap().into_iter().filter(|x| x.t >= cut_from && x.t < cut_from + 30 * H).collect();
    assert_eq!(after, before, "the same 30 bars with the same values");
    println!("{}: cut 30 bars, the gap was found and filled with identical bars", v.name());

    // ---- funding ----
    let funding = store.funding(v.id(), symbol).unwrap();
    println!("{}: {} funding events, first {:?} last {:?}", v.name(), funding.len(), funding.first(), funding.last());
    assert!(funding.len() >= least_funding, "{} funding events", funding.len());
    assert!(funding.iter().all(|(t, pct)| *t >= a && *t <= now && pct.abs() < 2.0 && t % H == funding_minute * 60_000), "events inside the stretch, filed under minute {funding_minute}");
    let d = store.data(v.id(), symbol, "1h").unwrap();
    let f = &d.x["f"];
    assert_eq!((d.n, f.len()), (bars.len(), bars.len()));
    assert!(f.iter().all(|x| x.is_finite()));
    let paid = f.iter().filter(|x| **x != 0.0).count();
    assert!(paid >= least_funding * 9 / 10, "{paid} bars carry funding");
    let total: f64 = funding.iter().map(|e| e.1).sum();
    assert!((f.iter().sum::<f64>() - total).abs() < 1e-9, "every event is on exactly one bar");
    println!("{}: {paid} of {} bars carry funding, {total:+.4} % over the 10 days; download pages in between: {pages}", v.name(), d.n);

    // ---- again: nothing is missing, so at most the bar still forming is asked ----
    let s = download(&store, v, symbol, "1h", from, to, &mut |_| {}, &never).unwrap();
    assert!(s.bars_new <= 1 && s.gaps.is_empty());
}

#[test]
#[ignore = "calls Lighter (about 6 requests)"]
fn lighter_sol_1h_10_days() {
    small(venue("lighter").unwrap().as_ref(), "SOL", 59, 230);
}

#[test]
#[ignore = "calls Hyperliquid (about 5 requests)"]
fn hyperliquid_sol_1h_10_days() {
    small(venue("hyperliquid").unwrap().as_ref(), "SOL", 59, 230);
}

#[test]
#[ignore = "calls Binance (about 8 requests)"]
fn binance_sol_1h_10_days() {
    // SOLUSDT settles every 8 hours: 30 events in 10 days.
    small(venue("binance").unwrap().as_ref(), "SOLUSDT", 59, 28);
}

#[test]
#[ignore = "calls OKX (about 8 requests)"]
fn okx_sol_1h_10_days() {
    // SOL-USDT-SWAP settles every 8 hours: 30 events in 10 days.
    small(venue("okx").unwrap().as_ref(), "SOL-USDT-SWAP", 59, 28);
}

#[test]
#[ignore = "calls Binance (5 requests)"]
fn binance_extras_sol_1h_10_days() {
    stop_if_banned("binance");
    let store = live_store("binance");
    let now = now_ms();
    let (from, to) = (now - 10 * DAY, now);
    let extras = Binance::new().extras("SOLUSDT", "1h", from, to).unwrap_or_else(|e| panic!("Binance extras: {e}"));
    assert_eq!(extras.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["oi", "ls", "top", "buy", "sell", "pr"]);
    for (key, points) in &extras {
        let (lo, hi) = points.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p.1), hi.max(p.1)));
        println!("Binance {key}: {} points, first {:?} last {:?}, least {lo} most {hi}", points.len(), points.first(), points.last());
        assert!(points.len() >= 230 && points.len() <= 241, "{key}: {} points for 10 days of hours", points.len());
        assert!(points.windows(2).all(|w| w[1].0 - w[0].0 == H) && points.iter().all(|p| p.0 % H == 0 && p.0 >= from && p.0 <= to), "{key}: one point an hour, on the hour");
        match key.as_str() {
            "oi" => assert!(lo > 1e6, "open interest in USD"),
            "ls" | "top" => assert!(lo > 1.0 && hi < 99.0, "percent of longs"),
            "buy" | "sell" => assert!(lo >= 0.0 && hi > 1000.0, "taker volume in coins"),
            _ => assert!(lo > -5.0 && hi < 5.0, "premium in percent"),
        }
        assert_eq!(store.merge_series("binance", "SOLUSDT", key, points).unwrap(), points.len());
    }
    // On bars: every series lands on the bars of its hours.
    let bars: Vec<Bar> = extras[0].1.iter().map(|p| Bar { t: p.0, o: 1.0, h: 1.0, l: 1.0, c: 1.0, v: 0.0 }).collect();
    store.merge("binance", "SOLUSDT", "1h", &bars).unwrap();
    let d = store.data("binance", "SOLUSDT", "1h").unwrap();
    for key in ["oi", "ls", "top", "buy", "sell", "pr"] {
        let known = d.x[key].iter().filter(|x| !x.is_nan()).count();
        assert!(known + 2 >= d.n, "{key}: {known} of {} bars have a value", d.n);
    }
    assert_eq!(store.series_keys("binance", "SOLUSDT"), ["buy", "ls", "oi", "pr", "sell", "top"]);
    store.remove("binance", "SOLUSDT", None).unwrap();
}

/// The reference: `golden/ref/sol.js`, SOL H1 on Lighter up to 11 Dec 2026, packed from the venue's own records.
/// Bars as `[t, open, high, low, close]` with prices in thousandths, funding per bar in 1/10,000 of a percent (the
/// payment charged at the bar's close).
fn reference() -> (Vec<[i64; 5]>, Vec<i64>) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../golden/ref/sol.js");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let quoted = |after: &str| -> (&str, &str) {
        let a = text.find(after).unwrap_or_else(|| panic!("no {after} in sol.js")) + after.len();
        let b = a + text[a..].find('\'').expect("the closing quote");
        (&text[a..b], &text[b + 1..])
    };
    let dec36 = |s: &str| -> Vec<i64> { s.split(',').map(|x| i64::from_str_radix(x.trim(), 36).unwrap_or_else(|_| panic!("not base 36: {x}"))).collect() };
    // const SOL = bars('<open - previous close, close - open, high above the body, low below it, ...>', <first time>);
    let (pack, rest) = quoted("bars('");
    let t0: i64 = rest.trim_start_matches([',', ' ']).split(')').next().unwrap().trim().parse().expect("the first bar's time");
    let (mut bars, mut prev) = (Vec::new(), 0);
    for (n, q) in dec36(pack).chunks(4).enumerate() {
        let o = prev + q[0];
        let c = o + q[1];
        bars.push([t0 + n as i64 * H, o, o.max(c) + q[2], o.min(c) - q[3], c]);
        prev = c;
    }
    // const FUND = dec36('...').map((x) => x / 10000);
    let (pack, _) = quoted("const FUND = dec36('");
    (bars, dec36(pack))
}

#[test]
#[ignore = "calls Lighter (about 40 requests, a minute)"]
fn lighter_sol_1h_400_days_against_the_reference() {
    let (ref_bars, ref_fund) = reference();
    assert_eq!(ref_bars.len(), ref_fund.len());
    let (ref_first, ref_last) = (ref_bars[0][0], ref_bars[ref_bars.len() - 1][0]);
    println!("reference: {} hours, {ref_first} to {ref_last}", ref_bars.len());

    let v = venue("lighter").unwrap();
    let store = live_store("lighter");
    let never = AtomicBool::new(false);
    let now = now_ms();
    // The last 400 days, and no later than the reference's first hour, so that all of it is compared.
    let from = (now - 400 * DAY).min(ref_first);
    let (mut candle_pages, mut funding_calls) = (0, 0);
    let s = download(&store, v.as_ref(), "SOL", "1h", from, now, &mut |p: Progress| match p.phase {
        "candles" if p.done > 0 => candle_pages += 1,
        "funding" if p.done > 0 => funding_calls += 1,
        _ => {}
    }, &never).unwrap_or_else(|e| panic!("Lighter download: {e}"));
    println!("downloaded {} bars ({} funding events), {} to {}, gaps {:?}; progress steps: {candle_pages} candle pages, {funding_calls} funding calls", s.bars, s.funding_new, s.first, s.last, s.gaps);
    assert!(s.gaps.is_empty(), "no hour is missing in 400 days");
    assert!(s.bars >= 9_590);

    let d = store.data("lighter", "SOL", "1h").unwrap();
    let f = &d.x["f"];
    let thousandths = |x: f64| (x * 1000.0).round() as i64;
    let (mut both, mut bars_equal, mut fund_equal) = (0, 0, 0);
    let (mut bars_differ, mut fund_differ) = (Vec::new(), Vec::new());
    for (r, rf) in ref_bars.iter().zip(&ref_fund) {
        let Ok(i) = d.t.binary_search(&r[0]) else { continue };
        both += 1;
        let got = [d.t[i], thousandths(d.o[i]), thousandths(d.h[i]), thousandths(d.l[i]), thousandths(d.c[i])];
        if got == *r {
            bars_equal += 1;
        } else {
            bars_differ.push((r[0], *r, got));
        }
        let got_f = (f[i] * 10_000.0).round() as i64;
        if got_f == *rf {
            fund_equal += 1;
        } else {
            fund_differ.push((r[0], *rf, got_f));
        }
    }
    println!("hours in both: {both} of {} in the reference", ref_bars.len());
    println!("open / high / low / close equal: {bars_equal}; different: {}", bars_differ.len());
    for (t, want, got) in bars_differ.iter().take(20) {
        println!("  bar {t}: reference {:?} venue {:?}", &want[1..], &got[1..]);
    }
    // The first packing of the reference (the design kit's) had two faults this test found on 11 Dec 2026: the first
    // hour of every 480-hour page carried 0 instead of the venue's rate, and its last bar was still forming. It was
    // packed again from the venue's records that day, so a download and the reference are now the same data.
    println!("funding equal: {fund_equal}; different: {}", fund_differ.len());
    for (t, want, got) in fund_differ.iter().take(20) {
        println!("  funding {t}: reference {want} venue {got} (1/10,000 %)");
    }
    assert!(both >= 9_000 || now > ref_last + 40 * DAY, "only {both} hours in both");
    assert!(bars_differ.is_empty(), "{} bars differ from the reference", bars_differ.len());
    assert!(fund_differ.is_empty(), "{} funding hours differ from the reference", fund_differ.len());
}

// ---- paging: stretches long enough to need more than one answer -------------------------------------------------

fn hourly(events: &[(i64, f64)], what: &str) {
    assert!(events.windows(2).all(|w| w[1].0 - w[0].0 == H), "{what}: one event an hour, none twice, none missing");
}

#[test]
#[ignore = "calls Lighter (3 requests)"]
fn lighter_paging() {
    let v = venue("lighter").unwrap();
    let now = now_ms();
    // 40 days of funding is 960 hours: two answers of at most 600 hours. (Candle pages: the 400 day test.)
    let f = v.funding("SOL", now - 40 * DAY, now).unwrap_or_else(|e| panic!("Lighter funding: {e}"));
    println!("Lighter: {} funding events over 40 days, first {:?} last {:?}", f.len(), f.first(), f.last());
    assert!(f.len() == 960 || f.len() == 961, "{} events", f.len());
    hourly(&f, "Lighter funding");
    // the charge is handed over one minute before Lighter's stamp, on the bar that closes at it (the rule of every venue)
    assert!(f.iter().all(|e| e.0 % H == 59 * 60_000 && e.0 >= now - 40 * DAY - 60_000 && e.0 <= now), "{:?}", f.iter().find(|e| e.0 % H != 59 * 60_000));
    assert_eq!(v.reach("1m"), None);
}

#[test]
#[ignore = "calls Hyperliquid (4 requests)"]
fn hyperliquid_paging() {
    let v = venue("hyperliquid").unwrap();
    let now = now_ms();
    // 30 days of funding is 720 events: two answers of 500.
    let f = v.funding("SOL", now - 30 * DAY, now).unwrap_or_else(|e| panic!("Hyperliquid funding: {e}"));
    println!("Hyperliquid: {} funding events over 30 days, first {:?} last {:?}", f.len(), f.first(), f.last());
    assert!(f.len() == 719 || f.len() == 720, "{} events", f.len());
    hourly(&f, "Hyperliquid funding");
    assert!(f.iter().all(|e| e.0 % H == 59 * 60_000));
    // Inside the venue's own latest 5,000 candles of a timeframe, one answer and nothing from the archive.
    let mut bars: Vec<Bar> = Vec::new();
    let mut pages = 0;
    v.candles("SOL", "1h", now - 200 * DAY, now, &mut |page| {
        pages += 1;
        bars.extend_from_slice(page);
        true
    }).unwrap_or_else(|e| panic!("Hyperliquid candles: {e}"));
    println!("Hyperliquid: 200 days of 1h asked, {} bars in {pages} page(s), first {} last {}", bars.len(), bars[0].t, bars[bars.len() - 1].t);
    assert!((4_800..=4_801).contains(&bars.len()) && pages == 1, "{} bars in {pages} pages", bars.len());
    assert!(bars.windows(2).all(|w| w[1].t - w[0].t == H));
    // 1m: two days are inside what exists (about 3.5 days).
    let mut minutes = 0;
    v.candles("SOL", "1m", now - 2 * DAY, now, &mut |page| {
        minutes += page.len();
        true
    }).unwrap();
    println!("Hyperliquid: 2 days of 1m asked, {minutes} bars");
    assert!((2_870..=2_881).contains(&minutes), "{minutes} minutes");
}

/// Candles older than Hyperliquid's own latest 5,000 come from the archive (`archive.rs`), then the venue's own
/// follow: one unbroken run, each candle once, on a timeframe the archive stores and on the one it builds.
#[test]
#[ignore = "calls the archive (5 requests, 10 seconds) and Hyperliquid (about 10 requests)"]
fn hyperliquid_older_candles_come_from_the_archive() {
    let v = venue("hyperliquid").unwrap();
    let now = now_ms();
    const M: i64 = 60_000;
    // The archive's 1h starts on 26 Feb 2026 and the venue's own 5,000 hours about 208 days back: a year asked
    // comes back from that first day, without a hole at the seam.
    let reach = v.reach("1h").unwrap();
    assert!(reach > 5_000 * H, "the archive adds to the venue's own 5,000 hours: {reach}");
    let mut bars: Vec<Bar> = Vec::new();
    let mut pages = 0;
    v.candles("SOL", "1h", now - 365 * DAY, now, &mut |page| {
        pages += 1;
        bars.extend_from_slice(page);
        true
    }).unwrap_or_else(|e| panic!("Hyperliquid 1h with the archive: {e}"));
    println!("Hyperliquid: a year of 1h asked, {} bars in {pages} page(s), first {} last {}", bars.len(), bars[0].t, bars[bars.len() - 1].t);
    assert!(bars.len() > 5_000 && pages >= 2, "{} bars in {pages} pages", bars.len());
    assert_eq!(bars[0].t, 1_772_064_000_000, "SOL's first hour in the archive is 26 Feb 2026 00:00 UTC");
    assert!(bars.windows(2).all(|w| w[1].t - w[0].t == H), "an hour is missing or twice");
    assert!(now - bars[bars.len() - 1].t < 2 * H);
    assert!(bars.iter().all(|b| b.l <= b.o.min(b.c) && b.h >= b.o.max(b.c) && b.l > 0.0 && b.v >= 0.0));

    // 1m, 10 days: about 9,400 minutes from the archive (2 answers) and the venue's own 5,000.
    let (mut bars, mut pages): (Vec<Bar>, usize) = (Vec::new(), 0);
    v.candles("SOL", "1m", now - 10 * DAY, now, &mut |page| {
        pages += 1;
        bars.extend_from_slice(page);
        true
    }).unwrap_or_else(|e| panic!("Hyperliquid 1m with the archive: {e}"));
    println!("Hyperliquid: 10 days of 1m asked, {} bars in {pages} page(s)", bars.len());
    assert!((14_390..=14_401).contains(&bars.len()) && pages == 3, "{} bars in {pages} pages", bars.len());
    assert!(bars.windows(2).all(|w| w[1].t - w[0].t == M), "a minute is missing or twice at the seam");

    // 5m, 30 days: the archive builds it from 1m. The venue's own 5,000 follow, and the two meet without a hole.
    let (mut bars, mut pages): (Vec<Bar>, usize) = (Vec::new(), 0);
    v.candles("SOL", "5m", now - 30 * DAY, now, &mut |page| {
        pages += 1;
        bars.extend_from_slice(page);
        true
    }).unwrap_or_else(|e| panic!("Hyperliquid 5m with the archive: {e}"));
    println!("Hyperliquid: 30 days of 5m asked, {} bars in {pages} page(s)", bars.len());
    assert!((8_630..=8_641).contains(&bars.len()) && pages == 2, "{} bars in {pages} pages", bars.len());
    assert!(bars.windows(2).all(|w| w[1].t - w[0].t == 5 * M), "five minutes are missing or twice at the seam");

    // A whole download through the store: 100 days of 15m on another coin, candles and funding, no gap.
    let store = live_store("hyperliquid");
    let stop = AtomicBool::new(false);
    let sum = download(&store, v.as_ref(), "kPEPE", "15m", now - 100 * DAY, now, &mut |_p: Progress| {}, &stop).unwrap_or_else(|e| panic!("download: {e}"));
    println!("Hyperliquid: 100 days of kPEPE 15m: {} bars, {} funding events, gaps {:?}", sum.bars, sum.funding_new, sum.gaps);
    assert!((9_590..=9_601).contains(&sum.bars), "{} bars", sum.bars);
    assert_eq!(sum.gaps, Vec::<Gap>::new());
    assert!(sum.funding_new >= 2_390, "{} funding events", sum.funding_new);
}

#[test]
#[ignore = "calls Binance (4 requests)"]
fn binance_paging() {
    stop_if_banned("binance");
    let v = venue("binance").unwrap();
    let now = now_ms();
    // 2,000 minutes of 1m: an answer of 1,500 and one of 500.
    let mut bars: Vec<Bar> = Vec::new();
    let mut pages: Vec<usize> = Vec::new();
    v.candles("SOLUSDT", "1m", now - 2_000 * 60_000, now, &mut |page| {
        pages.push(page.len());
        bars.extend_from_slice(page);
        true
    }).unwrap_or_else(|e| panic!("Binance candles: {e}"));
    println!("Binance: 2,000 minutes of 1m asked, {} bars in pages of {pages:?}", bars.len());
    assert_eq!(pages[0], 1_500);
    // the newest minute may not be there yet when the request lands in its first moments: only that one may be missing
    let first = (now - 2_000 * 60_000 + 59_999) / 60_000 * 60_000;
    assert!(bars.len() == 2_000 || bars.len() == 2_001 || (bars.len() == 1_999 && bars[0].t == first), "{} bars", bars.len());
    assert!(bars.windows(2).all(|w| w[1].t - w[0].t == 60_000), "no minute twice, none missing across the two pages");
    // 400 days of funding at one settlement every 8 hours is 1,200 events: an answer of 1,000 and one of 200.
    let f = v.funding("SOLUSDT", now - 400 * DAY, now).unwrap_or_else(|e| panic!("Binance funding: {e}"));
    println!("Binance: {} funding events over 400 days, first {:?} last {:?}", f.len(), f.first(), f.last());
    assert!((1_195..=1_205).contains(&f.len()), "{} events", f.len());
    assert!(f.windows(2).all(|w| w[1].0 - w[0].0 == 8 * H) && f.iter().all(|e| e.0 % H == 59 * 60_000), "one settlement every 8 hours, filed one minute before it");
    assert_eq!(v.reach("1m"), None);
}

#[test]
#[ignore = "calls OKX (about 60 requests, 20 seconds)"]
fn okx_paging() {
    let v = venue("okx").unwrap();
    let now = now_ms();
    let fetch = |symbol: &str, tf: &str, from: i64, to: i64| -> (Vec<Bar>, Vec<usize>) {
        let (mut bars, mut pages) = (Vec::new(), Vec::new());
        v.candles(symbol, tf, from, to, &mut |page: &[Bar]| {
            pages.push(page.len());
            bars.extend_from_slice(page);
            true
        }).unwrap_or_else(|e| panic!("OKX candles: {e}"));
        (bars, pages)
    };
    // 700 minutes of 1m: answers of 300, 300 and what is left.
    let (bars, pages) = fetch("SOL-USDT-SWAP", "1m", now - 700 * 60_000, now);
    println!("OKX: 700 minutes of 1m asked, {} bars in pages of {pages:?}", bars.len());
    assert_eq!((pages[0], pages[1], pages.len()), (300, 300, 3));
    assert!(bars.len() == 700 || bars.len() == 701, "{} bars", bars.len());
    assert!(bars.windows(2).all(|w| w[1].t - w[0].t == 60_000), "no minute twice, none missing across the pages");
    assert!(bars.iter().all(|b| b.l <= b.o.min(b.c) && b.h >= b.o.max(b.c) && b.l > 1.0 && b.v >= 0.0));

    // Days open at midnight UTC (the venue's plain daily candle opens at 16:00). Asked from 2019: the venue is
    // served from 25 Feb 2022 16:00 UTC, where its funding record is whole, so the first day is the 26th.
    let (days, pages) = fetch("SOL-USDT-SWAP", "1d", 1_546_300_800_000, now);
    println!("OKX: SOL 1d asked from 1 Jan 2019, {} bars in {} pages, first {} last {}", days.len(), pages.len(), days[0].t, days[days.len() - 1].t);
    assert_eq!(days[0].t, 1_645_833_600_000, "26 Feb 2022");
    assert!(days.iter().all(|b| b.t % DAY == 0) && days.windows(2).all(|w| w[1].t - w[0].t == DAY), "one candle a day, at midnight UTC");
    assert_eq!(days.len() as i64, (now / DAY * DAY - 1_645_833_600_000) / DAY + 1);
    assert!(v.reach("1d").is_some_and(|r| (now_ms() - r - 1_645_804_800_000).abs() < 60_000));

    // A market listed later than that, asked from before its listing: the first candle is found by halving, not by
    // walking empty windows. The youngest market of the list that is at least 40 days old is taken.
    let list = v.markets().unwrap_or_else(|e| panic!("OKX markets: {e}"));
    let started = std::time::Instant::now();
    let mut young: Option<(String, Vec<Bar>)> = None;
    for m in list.iter().rev().take(40) {
        let (h1, _) = fetch(&m.symbol, "1d", now - 400 * DAY, now);
        if h1.len() >= 40 && h1.len() < 380 { young = Some((m.symbol.clone(), h1)); break; }
    }
    if let Some((symbol, d1)) = young {
        let calls_before = started.elapsed();
        let t0 = std::time::Instant::now();
        let (m1, pages) = fetch(&symbol, "1m", d1[0].t - 300 * DAY, d1[0].t + 2 * DAY);
        println!("OKX: {symbol} is {} days old; its minutes asked from 300 days before: {} bars in {} pages, first {} ({:.1} s; the search for it took {:.1} s)", d1.len(), m1.len(), pages.len(), m1[0].t, t0.elapsed().as_secs_f64(), calls_before.as_secs_f64());
        assert!(m1[0].t > d1[0].t - 2 * DAY && m1[0].t < d1[0].t + DAY, "the first minute is within a day or two of the first daily candle");
        assert!(m1.windows(2).all(|w| w[1].t - w[0].t == 60_000), "unbroken from the first minute");
        assert!(t0.elapsed().as_secs() < 25, "432,000 empty minutes are 1,440 windows: they were not walked");
    } else {
        println!("OKX: no market between 40 and 380 days old among the 40 least traded: the listing search was not run live");
    }

    // The volume is in coins, not in contracts: a day of BTC is tens of thousands of coins, and millions of
    // contracts of 0.01.
    let (btc, _) = fetch("BTC-USDT-SWAP", "1d", now - 3 * DAY, now - DAY);
    let size = Okx::new().contract("BTC-USDT-SWAP").unwrap();
    println!("OKX: BTC 1d volume {:?} coins, one contract is {size} BTC", btc.iter().map(|b| b.v).collect::<Vec<_>>());
    assert_eq!(size, 0.01);
    assert!(btc.iter().all(|b| b.v > 1_000.0 && b.v < 2_000_000.0), "coins a day");
    assert_eq!(Okx::new().contract("SOL-USDT-SWAP").unwrap(), 1.0);

    // 400 days of funding at one settlement every 8 hours is 1,200 events: the last 87 days from the funding call,
    // the rest from the venue's monthly files, with nothing lost or doubled where the two meet.
    let f = v.funding("SOL-USDT-SWAP", now - 400 * DAY, now).unwrap_or_else(|e| panic!("OKX funding: {e}"));
    println!("OKX: {} funding events over 400 days, first {:?} last {:?}", f.len(), f.first(), f.last());
    assert!((1_198..=1_201).contains(&f.len()), "{} events", f.len());
    assert!(f.windows(2).all(|w| w[1].0 - w[0].0 == 8 * H) && f.iter().all(|e| e.0 % H == 59 * 60_000), "one settlement every 8 hours, filed one minute before it");
    assert!(f.iter().all(|e| e.1.abs() < 1.0), "percent for 8 hours");
    // Where the venue is served from, 25 Feb 2022 16:00 UTC: SOL's record has nothing in the three days before
    // (ten settlements are not in the venue's files), and three a day from that instant on.
    let since = 1_645_804_800_000;
    let first = v.funding("SOL-USDT-SWAP", since - 3 * DAY, since + 20 * DAY).unwrap_or_else(|e| panic!("OKX first funding: {e}"));
    println!("OKX: {} funding events in [25 Feb 2022 16:00 - 3 days, + 20 days], first {:?}", first.len(), first.first());
    assert_eq!((first.first().map(|e| e.0), first.len()), (Some(since - 60_000), 61), "the first settlement served, then three a day");
    assert!(first.windows(2).all(|w| w[1].0 - w[0].0 == 8 * H));

    // A market the venue does not have is said in plain words.
    let e = v.candles("NOPE-USDT-SWAP", "1h", now - DAY, now, &mut |_| true).unwrap_err();
    assert_eq!(e, Error::Unknown("OKX has no perpetual market named NOPE-USDT-SWAP.".into()));
    assert_eq!(v.funding("NOPE-USDT-SWAP", now - DAY, now).unwrap_err(), e);
}

#[test]
#[ignore = "calls OKX (about 80 requests, 40 seconds)"]
fn okx_funding_has_no_hole_since_it_begins() {
    // Every settlement of SOL and BTC since 25 Feb 2022 16:00 UTC, most of them from the monthly files: three a
    // day, none missing, none twice. On 18 Dec 2022 the venue settled late (near 08:00, then 18:54): the steps
    // around it are 10.9 and 5.1 hours, and that day still has its three.
    let v = venue("okx").unwrap();
    let (now, since) = (now_ms(), 1_645_804_800_000);
    for symbol in ["SOL-USDT-SWAP", "BTC-USDT-SWAP"] {
        let t0 = std::time::Instant::now();
        let mut all: Vec<(i64, f64)> = Vec::new();
        let mut a = since - H;
        while a <= now {
            let b = (a + v.funding_span() - 1).min(now);
            all.extend(v.funding(symbol, a, b).unwrap_or_else(|e| panic!("OKX funding of {symbol}: {e}")));
            a = b + 1;
        }
        let steps: std::collections::BTreeMap<i64, usize> = all.windows(2).fold(Default::default(), |mut m, w| { *m.entry((w[1].0 - w[0].0) / H).or_default() += 1; m });
        println!("OKX: {symbol} {} settlements since 25 Feb 2022, first {:?}, hours between two: {steps:?}, {:.1} s", all.len(), all.first(), t0.elapsed().as_secs_f64());
        assert_eq!(all[0].0, since - 60_000);
        let odd: Vec<(i64, i64)> = all.windows(2).filter(|w| w[1].0 - w[0].0 != 8 * H).map(|w| (w[0].0, w[1].0)).collect();
        assert!(odd.iter().all(|(a, b)| b - a < 12 * H && *a > 1_671_300_000_000 && *b < 1_671_500_000_000), "the only steps that are not 8 hours are on 18 Dec 2022: {odd:?}");
        assert_eq!(all.len() as i64, (now + 60_000 - since) / (8 * H) + 1, "three a day over the whole record");
    }
}

/// A stretch that ends days ago keeps its last day, in both kinds of file: the day's trades start at 16:00 UTC, so they
/// have to be looked for after the stretch's own end. (Found on a list of trades whose newest day was said to have no book.)
#[test]
#[ignore]
fn okx_one_day_of_the_past_is_found_alone() {
    let okx = Okx::new();
    let day = (now_ms() - 10 * DAY).div_euclid(DAY) * DAY;
    for days in [okx.light_days("SOL-USDT-SWAP", day, day), okx.book_days("SOL-USDT-SWAP", day, day), okx.book_days("SOL-USDT-SWAP", day - DAY, day)] {
        assert_eq!(days.unwrap().last().map(|d| d.day), Some(day));
    }
}

/// One whole day of OKX's published order book, read while it arrives (about 190 MB for SOL, a minute or two).
/// Set `TRUEFILL_OKX_BOOK` to another market (`BTC-USDT-SWAP` is three times the size).
#[test]
#[ignore]
fn okx_a_day_of_order_book() {
    use truefill_core::tape::{Book, Event};
    let okx = Okx::new();
    let symbol = std::env::var("TRUEFILL_OKX_BOOK").unwrap_or_else(|_| "SOL-USDT-SWAP".to_string());
    let now = now_ms();
    let days = okx.book_days(&symbol, now - 12 * DAY, now).unwrap();
    println!("{symbol}: {} days listed: {:?}", days.len(), days.iter().map(|d| ((now - d.day) / DAY, d.bytes / 1_000_000)).collect::<Vec<_>>());
    // a day is published two to three days later, and every day before it is there
    assert!(days.len() >= 8, "{}", days.len());
    assert!(days.windows(2).all(|w| w[1].day - w[0].day == DAY), "a day is missing in the list");
    assert!(days.iter().all(|d| d.day % DAY == 0 && d.bytes > 100_000 && d.url.starts_with("https://")));
    let day = days.last().unwrap();
    assert!(now - day.day < 5 * DAY, "the newest day is {} days old", (now - day.day) / DAY);

    let contract = okx.contract(&symbol).unwrap();
    let started = std::time::Instant::now();
    let mut book = Book::default();
    let (mut last, mut last_was_trade) = (0i64, true);
    let (mut books, mut levels, mut trades, mut at_edge, mut near, mut far, mut crossed, mut back, mut widest, mut deepest) = (0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0i64, 0usize);
    let (mut volume, mut said) = (0.0f64, 0u64);
    let mut progress = truefill_data::BookProgress::default();
    let got = okx.book_day(&symbol, day, &mut |e| {
        let t = e.t();
        if t < last { back += 1; }
        // the book is judged when a moment is over: at the first event of the next
        if t != last && !last_was_trade && book.crossed() { crossed += 1; }
        if t != last && last != 0 && !matches!(e, Event::Trade { .. }) { widest = widest.max(t - last); }
        match &e {
            Event::Book { bids, asks, .. } => { books += 1; deepest = deepest.max(bids.len()).max(asks.len()); }
            Event::Level { .. } => levels += 1,
            Event::Trade { price, size, side, .. } => {
                trades += 1;
                volume += size;
                let edge = if *side > 0 { book.ask() } else { book.bid() };
                if edge.is_some_and(|x| x.0 == *price) { at_edge += 1; }
                if edge.is_some_and(|x| (x.0 / *price - 1.0).abs() < 0.0005) { near += 1; }
                if edge.is_none_or(|x| (x.0 / *price - 1.0).abs() > 0.005) { far += 1; }
            }
        }
        last_was_trade = matches!(e, Event::Trade { .. });
        last = t;
        book.apply(&e);
        Ok(())
    }, &mut |p| { said += 1; progress = p; }, &AtomicBool::new(false)).unwrap();
    let secs = started.elapsed().as_secs_f64();
    println!("{symbol} {}: {} events ({books} whole books, {levels} levels, {trades} trades) in {secs:.0} s; file {} MB", day.day / DAY, got.events, progress.total / 1_000_000);
    println!("  first book {} ms after midnight, last event {} ms before the next; at the edge {:.1} % of trades, within 5 bps of it {:.2} %, further than 50 bps {far}; crossed {crossed}; went back {back}; widest step {widest} ms; deepest side {deepest}", got.from - day.day, day.day + DAY - got.to, at_edge as f64 / trades.max(1) as f64 * 100.0, near as f64 / trades.max(1) as f64 * 100.0);
    println!("  volume {volume:.2} coins (contract {contract}); progress told {said} times, the last {progress:?}");
    assert_eq!(got.events, books + levels + trades);
    assert!(!got.cancelled && got.trades == trades);
    // the whole day: from midnight to midnight
    assert!(got.from - day.day < 1_000 && day.day + DAY - got.to < 5_000 && got.to < day.day + DAY, "{got:?}");
    // a whole book every minute of the venue's time
    assert!((1_440..=1_500).contains(&books), "{books}");
    assert_eq!((crossed, back), (0, 0));
    assert!(deepest <= 400 && deepest > 100, "{deepest}");
    // a trade prints at the edge of the book as it is then; the book here is up to 100 ms older. On a market whose
    // tick is large (SOL) 71 % of the trades are exactly at that older edge, on one whose tick is tiny (BTC) 21 %;
    // on both about 95 % are within 5 bps of it (the rest are the bursts of a fast move) and next to none is half
    // a percent away: the trades and the book are the same market at the same time
    assert!(near * 10 >= trades * 9, "{near} of {trades} within 5 bps of the edge");
    assert!(far * 1000 <= trades, "{far} of {trades} further than 50 bps from the edge");
    assert!(at_edge * 10 >= trades, "{at_edge} of {trades} at the edge");
    assert!(progress.read >= progress.total && progress.total > 100_000 && progress.events == got.events);

    // the day's trades are the venue's: their volume is the sum of the venue's own daily candle (in coins)
    let candles = small_candles(&okx, &symbol, "1d", day.day, day.day);
    assert_eq!(candles.len(), 1);
    println!("  the venue's daily candle: volume {:.2} coins", candles[0].v);
    assert!((volume / candles[0].v - 1.0).abs() < 0.002, "trades {volume} against the candle's {}", candles[0].v);
}

fn small_candles(v: &dyn Venue, symbol: &str, tf: &str, from: i64, to: i64) -> Vec<Bar> {
    let mut out = Vec::new();
    v.candles(symbol, tf, from, to, &mut |bars: &[Bar]| { out.extend_from_slice(bars); true }).unwrap();
    out
}

/// Kuru's ten markets and its own candles: a week of MON hours, the first days of WETH, a quiet stretch of MON
/// minutes, NVDAx's 15m and 4h made here from its 5m and 1h, ANTx from the day it was made.
#[test]
#[ignore]
fn kuru_markets_and_candles() {
    let k = truefill_data::Kuru::new();
    let list = k.markets().unwrap();
    for m in &list { println!("{} {} price {} change {:.4} volume ${:.0} fee {} decimals {}/{}", m.venue, m.symbol, m.price, m.change_24h, m.volume_24h, m.taker_fee, m.price_decimals, m.size_decimals); }
    let mut names: Vec<&str> = list.iter().map(|m| m.symbol.as_str()).collect();
    names.sort();
    assert_eq!(names, ["ANTx", "EWYx", "MON", "NVDAx", "QQQx", "SPYx", "TSLAx", "WETH", "XAUt0", "cbBTC"]);
    assert!(list.iter().all(|m| m.price > 0.0 && m.funding.is_nan() && m.taker_fee == 0.0002));
    // what each market charges, from its contracts: a new account's rates under the market's caps
    for name in &names {
        let f = k.fees(name).unwrap();
        println!("{name} fees: maker {} taker {} (caps {} / {})", f.maker, f.taker, f.maker_cap, f.taker_cap);
        assert!(f.maker >= 0.0 && f.maker <= f.maker_cap && f.taker > 0.0 && f.taker <= f.taker_cap && f.taker_cap <= 0.01, "{name}: {f:?}");
    }
    let now = now_ms();
    let bars = small_candles(&k, "MON", "1h", now - 7 * DAY, now);
    println!("MON 1h: {} candles, first {:?}, last {:?}", bars.len(), bars.first(), bars.last());
    assert!(bars.len() >= 150 && bars.windows(2).all(|w| w[0].t < w[1].t) && bars.iter().all(|b| b.t % H == 0 && b.v >= 0.0));
    // the price of the list and of the candles are the same market
    let m = list.iter().find(|m| m.symbol == "MON").unwrap();
    assert!((bars.last().unwrap().c / m.price - 1.0).abs() < 0.05, "{} against {}", bars.last().unwrap().c, m.price);
    // nothing before the market's first trade, and pages of 5,000 join without a hole or a double
    let early = small_candles(&k, "WETH", "1m", 1_792_022_400_000 - 2 * DAY, 1_792_022_400_000 + 5 * DAY);
    println!("WETH 1m from the start: {} candles, first {:?}", early.len(), early.first().map(|b| b.t));
    assert!(early.first().is_some_and(|b| b.t >= 1_792_022_400_000), "{:?}", early.first());
    assert!(early.windows(2).all(|w| w[1].t - w[0].t == 60_000), "a hole or a double across pages");
    // a quiet stretch (MON in late October: most minutes without a trade) comes back one candle every minute,
    // including the minutes a page starts with, and a download that starts in the middle of it too
    let (from, to) = (1_793_491_200_000, 1_793_491_200_000 + 3 * DAY);
    for start in [from, from + 37 * 60_000] {
        let quiet = small_candles(&k, "MON", "1m", start, to);
        let holes = quiet.windows(2).filter(|w| w[1].t - w[0].t != 60_000).count();
        println!("MON 1m from {start}: {} candles, {} holes, {} flat", quiet.len(), holes, quiet.iter().filter(|b| b.v == 0.0).count());
        assert_eq!((quiet.first().map(|b| b.t), holes), (Some(start), 0));
    }
    // 15m and 4h are made here from Kuru's 5m and 1h: the same week adds up to the same volume and range
    let five = small_candles(&k, "NVDAx", "5m", from, from + 7 * DAY - 1);
    let fifteen = small_candles(&k, "NVDAx", "15m", from, from + 7 * DAY - 1);
    let hour = small_candles(&k, "NVDAx", "1h", from, from + 7 * DAY - 1);
    let four = small_candles(&k, "NVDAx", "4h", from, from + 7 * DAY - 1);
    println!("NVDAx: {} 5m, {} 15m, {} 1h, {} 4h", five.len(), fifteen.len(), hour.len(), four.len());
    let vol = |b: &[Bar]| b.iter().map(|x| x.v).sum::<f64>();
    let top = |b: &[Bar]| b.iter().map(|x| x.h).fold(f64::MIN, f64::max);
    assert!(fifteen.iter().all(|b| b.t % (15 * 60_000) == 0) && four.iter().all(|b| b.t % (4 * H) == 0));
    assert!((vol(&five) - vol(&fifteen)).abs() <= 1e-6 * vol(&five).max(1.0) && top(&five) == top(&fifteen));
    assert!((vol(&hour) - vol(&four)).abs() <= 1e-6 * vol(&hour).max(1.0) && top(&hour) == top(&four));
    assert!(vol(&five) > 0.0, "NVDAx traded that week");
    // ANTx was made on 17 Nov: nothing before
    let ant = small_candles(&k, "ANTx", "1h", 1_792_022_400_000, 1_794_873_600_000 + 3 * DAY);
    assert!(ant.first().is_some_and(|b| b.t >= 1_794_873_600_000), "{:?}", ant.first());
    assert!(k.funding("MON", now - DAY, now).unwrap().is_empty());
}

/// Kuru followed live on the chain for 70 s (WETH, its busiest market): a whole book first, times that never go
/// back, a whole book at the minute mark, trades, the book near the market's price, events a second or two behind.
#[test]
#[ignore]
fn kuru_followed_live() {
    use std::sync::atomic::Ordering;
    use truefill_core::tape::{Book, Event};
    let k = truefill_data::Kuru::new();
    let price = k.markets().unwrap().into_iter().find(|m| m.symbol == "WETH").unwrap().price;
    let cancel = AtomicBool::new(false);
    let started = now_ms();
    let (mut events, mut reads, mut empty, mut lag) = (Vec::<Event>::new(), 0, 0, Vec::new());
    std::thread::scope(|sc| {
        sc.spawn(|| { std::thread::sleep(std::time::Duration::from_secs(70)); cancel.store(true, Ordering::Relaxed); });
        k.follow("WETH", &mut |got: Vec<Event>| {
            reads += 1;
            if got.is_empty() { empty += 1; }
            if let Some(e) = got.last() { lag.push(now_ms() - e.t()); }
            events.extend(got);
        }, &cancel).unwrap();
    });
    let mut book = Book::default();
    let (mut back, mut last) = (0, 0);
    for e in &events { if e.t() < last { back += 1; } last = e.t(); book.apply(e); }
    let wholes: Vec<i64> = events.iter().filter_map(|e| match e { Event::Book { t, .. } => Some(*t), _ => None }).collect();
    let trades = events.iter().filter(|e| matches!(e, Event::Trade { .. })).count();
    lag.sort();
    println!("{} events in {} reads ({} empty), {} trades, whole books at {:?}, lag p50 {:?} ms max {:?}, book {:?} / {:?}, list {}",
        events.len(), reads, empty, trades, wholes.iter().map(|t| t - started).collect::<Vec<_>>(), lag.get(lag.len() / 2), lag.last(), book.bid(), book.ask(), price);
    assert!(matches!(events.first(), Some(Event::Book { .. })), "the book comes whole first");
    assert_eq!(back, 0, "times go forward");
    assert!(wholes.len() >= 2 && wholes[1..].iter().all(|t| t % 60_000 == 0), "a whole book at every minute mark");
    assert!(reads >= 50, "about a read a second");
    let mid = book.mid().unwrap();
    assert!(!book.crossed() && (mid / price - 1.0).abs() < 0.01, "{mid} against {price}");
    assert!(lag.get(lag.len() / 2).is_some_and(|l| *l < 5_000));
}

/// Rebuilt from the logs, Kuru's book is the chain's own at every check: 3,000 blocks of WETH (about 15 minutes,
/// some 14,000 logs), not a level off. A busy stretch of MON in November (30,000 blocks, 150,000 logs) had 22 levels
/// set in its 30 checks on 17 Dec 2026: orders the contract shrank without a log (`kuru/chain.rs`).
#[test]
#[ignore]
fn kuru_a_stretch_rebuilt_is_the_chains_book() {
    use truefill_core::tape::{Book, Event};
    let k = truefill_data::Kuru::new();
    for (symbol, first, last, most_set) in [("WETH", 131_620_343u64, 131_623_342u64, 0u64), ("MON", 121_970_001, 122_000_000, 30)] {
        let started = std::time::Instant::now();
        let mut book = Book::default();
        let (mut events, mut back, mut last_t, mut crossed, mut said) = (Vec::new(), 0u64, 0i64, 0u64, 0u64);
        let r = k.replay_blocks(symbol, first, last, None, &mut |e| {
            if e.t() < last_t { back += 1; }
            if e.t() != last_t && book.crossed() { crossed += 1; }
            last_t = e.t();
            book.apply(&e);
            events.push(e);
            Ok(())
        }, &mut |done, all, _, _| { said += 1; assert!(done <= all); }, &AtomicBool::new(false)).unwrap();
        let trades = events.iter().filter(|e| matches!(e, Event::Trade { .. })).count() as u64;
        let books = events.iter().filter(|e| matches!(e, Event::Book { .. })).count();
        println!("{symbol} {first}..{last}: {r:?}; {} events, {books} whole books, {trades} trades, crossed {crossed}, back {back}, {said} POSTs of logs, {:.1} s",
            events.len(), started.elapsed().as_secs_f64());
        println!("  ends at {:?} / {:?}; minutes {:.1}", book.bid(), book.ask(), (r.got.to - r.got.from) as f64 / 60_000.0);
        assert_eq!(r.checks, (last / 1000 - (first - 1) / 1000) + u64::from(last % 1000 != 0));
        assert!(r.set <= most_set, "{} levels differed from the chain's", r.set);
        assert_eq!((back, r.got.trades, r.got.events as usize, r.got.cancelled), (0, trades, events.len(), false));
        assert!(trades > 0 && books >= 3 && !book.is_empty());
        assert_eq!(crossed, 0, "the book crossed between two moments");
    }
}

/// A whole day of Kuru's book from the chain (MON, the day before yesterday; `TRUEFILL_KURU_BOOK` names another
/// market, `TRUEFILL_KURU_DAYS_AGO` another day): the size listed against what came, the time it takes, the day
/// from midnight to midnight. 15 Dec 2026, MON: 286,277 blocks, 31,500 logs, 1,706 trades, 288 checks and not a
/// level set, 86 s.
#[test]
#[ignore]
fn kuru_a_day_of_order_book() {
    use truefill_core::tape::Event;
    let k = truefill_data::Kuru::new();
    let symbol = std::env::var("TRUEFILL_KURU_BOOK").unwrap_or_else(|_| "MON".to_string());
    let now = now_ms();
    let listed = std::time::Instant::now();
    let days = k.book_days(&symbol, now - 28 * DAY, now).unwrap();
    println!("{symbol}: {} days listed in {:.1} s: {:?}", days.len(), listed.elapsed().as_secs_f64(), days.iter().map(|d| d.bytes / 1_000_000).collect::<Vec<_>>());
    assert!(days.len() >= 27 && days.windows(2).all(|w| w[1].day - w[0].day == DAY));
    let ago: usize = std::env::var("TRUEFILL_KURU_DAYS_AGO").ok().and_then(|x| x.parse().ok()).unwrap_or(2);
    let day = &days[days.len() - ago.clamp(1, days.len())];
    let started = std::time::Instant::now();
    let (mut books, mut levels, mut trades, mut back, mut last, mut quiet) = (0u64, 0u64, 0u64, 0u64, 0i64, 0i64);
    let mut progress = truefill_data::BookProgress::default();
    let r = k.replay_day(&symbol, day.day, &mut |e| {
        if e.t() < last { back += 1; }
        if last > 0 { quiet = quiet.max(e.t() - last); }
        last = e.t();
        match e { Event::Book { .. } => books += 1, Event::Level { .. } => levels += 1, Event::Trade { .. } => trades += 1 }
        Ok(())
    }, &mut |done, all, t, events| { progress = truefill_data::BookProgress { read: done, total: all, t, events }; }, &AtomicBool::new(false)).unwrap();
    let secs = started.elapsed().as_secs_f64();
    println!("{symbol} day {}: {r:?}", day.day / DAY);
    println!("  {books} whole books, {levels} levels, {trades} trades in {secs:.0} s; listed {} MB; blocks {}", day.bytes / 1_000_000, progress.total);
    assert_eq!(back, 0);
    assert!(r.got.from == day.day && day.day + DAY - r.got.to < 2_000 && r.got.to < day.day + DAY, "{:?}", r.got);
    assert!((280_000..=292_000).contains(&progress.total) && progress.read == progress.total);
    // the book whole at every minute mark, quiet minutes too: true fill reads no silence longer than that as a hole
    assert!(books >= 1_440 && quiet <= 60_000 && r.checks >= 280, "{books} books, longest silence {quiet} ms, {} checks", r.checks);
    assert!(r.set <= r.checks, "{} levels set in {} checks", r.set, r.checks);
}
