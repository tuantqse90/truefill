//! The store and the download logic, without the network. Run with `cargo test -p truefill-data`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use truefill_data::{download, fill_gaps, funding_is_old, mend_funding, step_ms, Bar, Error, Gap, Market, Progress, Store, Venue};

const M: i64 = 60_000;
const H: i64 = 3_600_000;
/// 1 Jun 2026 00:00 UTC: the start of a day, long before now, so nothing here is "still forming".
const T0: i64 = 1_780_272_000_000;

/// A fresh folder under the system's temporary one.
fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("truefill-data-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn done(store: &Store) {
    let _ = std::fs::remove_dir_all(store.root());
}

/// A bar that depends only on its time.
fn bar(t: i64) -> Bar {
    let k = (t / M) as f64;
    let (o, c) = (100.0 + (k * 0.37).sin() * 5.0, 100.0 + ((k + 1.0) * 0.37).sin() * 5.0);
    Bar { t, o, h: o.max(c) + 0.5, l: o.min(c) - 0.5, c, v: 10.0 + (t / M % 7) as f64 }
}

/// The funding of the hour that starts at `t`, in percent.
fn rate(t: i64) -> f64 {
    ((t / H % 11) as f64 - 5.0) / 10_000.0
}

#[test]
fn round_trip_sorted_unique_and_replaced() {
    let store = Store::open(temp("round"));
    // Ten bars with a wrong close first, then all 50 hourly bars in a scrambled order: ten times are given twice.
    let mut given: Vec<Bar> = (0..10).map(|k| Bar { c: -1.0, ..bar(T0 + k * 5 * H) }).collect();
    given.extend((0..50).map(|k| bar(T0 + (k * 37 % 50) * H)));
    assert!(given.windows(2).any(|w| w[1].t < w[0].t) && given.len() == 60);
    assert_eq!(store.merge("lighter", "SOL", "1h", &given).unwrap(), 50);
    let back = store.bars("lighter", "SOL", "1h").unwrap();
    assert_eq!(back, (0..50).map(|k| bar(T0 + k * H)).collect::<Vec<_>>(), "sorted, each time once, the later of two given bars stays");

    // On disk: 48 bytes a bar, six little-endian f64, time first.
    let file = store.root().join("markets/lighter/SOL/1h.bars");
    let bytes = std::fs::read(&file).unwrap();
    assert_eq!(bytes.len(), 50 * 48);
    let f = |i: usize| f64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap());
    let b0 = bar(T0);
    assert_eq!([f(0), f(1), f(2), f(3), f(4), f(5)], [T0 as f64, b0.o, b0.h, b0.l, b0.c, b0.v]);
    assert_eq!(f(6), (T0 + H) as f64);
    assert!(!file.with_file_name("1h.bars.tmp").exists(), "the temporary file is renamed away");

    // Merging again replaces what is there and counts only what is new: 10 changed bars, 5 after the end, 2 before.
    let mut again: Vec<Bar> = (20..30).map(|k| Bar { v: 999.0, ..bar(T0 + k * H) }).collect();
    again.extend((50..55).map(|k| bar(T0 + k * H)));
    again.extend((-2..0).map(|k| bar(T0 + k * H)));
    assert_eq!(store.merge("lighter", "SOL", "1h", &again).unwrap(), 7);
    let back = store.bars("lighter", "SOL", "1h").unwrap();
    assert_eq!(back.len(), 57);
    assert!(back.windows(2).all(|w| w[1].t - w[0].t == H));
    assert!(back.iter().all(|b| (b.v == 999.0) == (b.t >= T0 + 20 * H && b.t < T0 + 30 * H)));
    // Bars only after the last one take the short way (append to a copy): same result.
    assert_eq!(store.merge("lighter", "SOL", "1h", &[bar(T0 + 56 * H), bar(T0 + 55 * H)]).unwrap(), 2);
    assert_eq!(store.bars("lighter", "SOL", "1h").unwrap().len(), 59);
    assert_eq!(store.merge("lighter", "SOL", "1h", &[]).unwrap(), 0);

    let info = store.info("lighter", "SOL", "1h").unwrap();
    assert_eq!((info.bars, info.first, info.last, info.bytes, info.gaps.len(), info.funding, info.series.len()), (59, T0 - 2 * H, T0 + 56 * H, 59 * 48, 0, false, 0));
    assert!(info.updated_ms > 1_700_000_000_000);
    assert_eq!(store.held(), vec![info]);
    assert!(store.info("lighter", "SOL", "4h").is_none() && store.info("lighter", "BTC", "1h").is_none());
    // Names that cannot be a venue, a market or a timeframe are refused, not written somewhere odd.
    assert!(matches!(store.merge("../x", "SOL", "1h", &[bar(T0)]), Err(Error::Unknown(_))));
    assert!(matches!(store.merge("lighter", "", "1h", &[bar(T0)]), Err(Error::Unknown(_))));
    assert!(matches!(store.merge("lighter", "SOL", "2h", &[bar(T0)]), Err(Error::Unknown(_))));
    done(&store);
}

#[test]
fn cut_a_stretch_and_gaps_report_exactly_it() {
    let store = Store::open(temp("cut"));
    store.merge("binance", "SOLUSDT", "1h", &(0..100).map(|k| bar(T0 + k * H)).collect::<Vec<_>>()).unwrap();
    assert_eq!(store.gaps("binance", "SOLUSDT", "1h"), []);
    assert_eq!(store.cut("binance", "SOLUSDT", "1h", T0 + 40 * H, T0 + 69 * H).unwrap(), 30);
    assert_eq!(store.gaps("binance", "SOLUSDT", "1h"), [Gap { from: T0 + 40 * H, to: T0 + 69 * H, bars: 30 }]);
    assert_eq!(store.cut("binance", "SOLUSDT", "1h", T0 + 40 * H, T0 + 69 * H).unwrap(), 0);
    // Cutting everything of another market leaves no file behind, and its funding stays for the next download.
    store.merge("binance", "BTCUSDT", "1h", &[bar(T0), bar(T0 + H)]).unwrap();
    store.merge_funding("binance", "BTCUSDT", &[(T0 - M, 0.01)]).unwrap();
    assert_eq!(store.cut("binance", "BTCUSDT", "1h", i64::MIN, i64::MAX).unwrap(), 2);
    assert!(store.info("binance", "BTCUSDT", "1h").is_none() && !store.root().join("markets/binance/BTCUSDT/1h.bars").exists());
    assert_eq!((store.bars("binance", "BTCUSDT", "1h").unwrap().len(), store.funding("binance", "BTCUSDT").unwrap().len()), (0, 1));
    // A second, single missing bar; cutting at an end leaves no gap there (gaps are between the first and last bar).
    assert_eq!(store.cut("binance", "SOLUSDT", "1h", T0 + 10 * H, T0 + 10 * H).unwrap(), 1);
    assert_eq!(store.cut("binance", "SOLUSDT", "1h", T0 + 95 * H, T0 + 200 * H).unwrap(), 5);
    let info = store.info("binance", "SOLUSDT", "1h").unwrap();
    assert_eq!(info.gaps, [Gap { from: T0 + 10 * H, to: T0 + 10 * H, bars: 1 }, Gap { from: T0 + 40 * H, to: T0 + 69 * H, bars: 30 }]);
    assert_eq!((info.bars, info.last), (64, T0 + 94 * H));
    // Putting the bars back closes the gap.
    assert_eq!(store.merge("binance", "SOLUSDT", "1h", &(40..70).map(|k| bar(T0 + k * H)).collect::<Vec<_>>()).unwrap(), 30);
    assert_eq!(store.gaps("binance", "SOLUSDT", "1h"), [Gap { from: T0 + 10 * H, to: T0 + 10 * H, bars: 1 }]);
    done(&store);
}

#[test]
fn a_longer_timeframe_is_built_from_a_stored_shorter_one() {
    let store = Store::open(temp("agg"));
    // 1m bars for minutes 0..=22, with minutes 6 and 7 missing: a hole inside the second 5m bucket.
    let minutes: Vec<i64> = (0..23).filter(|k| *k != 6 && *k != 7).collect();
    store.merge("lighter", "SOL", "1m", &minutes.iter().map(|k| bar(T0 + k * M)).collect::<Vec<_>>()).unwrap();
    // Funding stamped on minutes 1 and 3 (first bucket), 7 (in the hole of the 1m bars), 21 (last bucket).
    store.merge_funding("lighter", "SOL", &[(T0 + M, 0.01), (T0 + 3 * M, 0.02), (T0 + 7 * M, 0.005), (T0 + 21 * M, -0.004)]).unwrap();

    let d = store.data("lighter", "SOL", "5m").unwrap();
    assert_eq!(d.t, [T0, T0 + 5 * M, T0 + 10 * M, T0 + 15 * M, T0 + 20 * M], "the bucket with a hole and the unfinished last one are both built");
    let bucket = |ks: &[i64]| {
        let b: Vec<Bar> = ks.iter().map(|k| bar(T0 + k * M)).collect();
        (b[0].o, b.iter().map(|x| x.h).fold(f64::MIN, f64::max), b.iter().map(|x| x.l).fold(f64::MAX, f64::min), b[b.len() - 1].c, b.iter().map(|x| x.v).sum::<f64>())
    };
    for (i, ks) in [&[0, 1, 2, 3, 4][..], &[5, 8, 9], &[10, 11, 12, 13, 14], &[15, 16, 17, 18, 19], &[20, 21, 22]].iter().enumerate() {
        assert_eq!((d.o[i], d.h[i], d.l[i], d.c[i], d.v[i]), bucket(ks), "5m bucket {i}");
    }
    let f = &d.x["f"];
    assert!((f[0] - 0.03).abs() < 1e-15 && f[1] == 0.005 && f[2] == 0.0 && f[3] == 0.0 && f[4] == -0.004, "{f:?}");
    assert!(f.iter().all(|x| !x.is_nan()));
    assert_eq!(d.n, 5);

    // The 1m bars themselves: the event of minute 7 has no bar, the others sit on their minute.
    let d1 = store.data("lighter", "SOL", "1m").unwrap();
    assert_eq!(d1.n, 21);
    assert_eq!((d1.x["f"][1], d1.x["f"][3], d1.x["f"].iter().sum::<f64>()), (0.01, 0.02, 0.01 + 0.02 - 0.004));

    // 1h to 4h, with a funding event every hour: 9 hours make two whole bars and one of a single hour.
    store.merge("lighter", "BTC", "1h", &(0..9).map(|k| bar(T0 + k * H)).collect::<Vec<_>>()).unwrap();
    store.merge_funding("lighter", "BTC", &(0..9).map(|k| (T0 + k * H, rate(T0 + k * H))).collect::<Vec<_>>()).unwrap();
    let d = store.data("lighter", "BTC", "4h").unwrap();
    assert_eq!(d.t, [T0, T0 + 4 * H, T0 + 8 * H]);
    for (i, ks) in [0..4, 4..8, 8..9].into_iter().enumerate() {
        let b: Vec<Bar> = ks.clone().map(|k| bar(T0 + k * H)).collect();
        assert_eq!(d.o[i], b[0].o);
        assert_eq!(d.h[i], b.iter().map(|x| x.h).fold(f64::MIN, f64::max));
        assert_eq!(d.l[i], b.iter().map(|x| x.l).fold(f64::MAX, f64::min));
        assert_eq!(d.c[i], b[b.len() - 1].c);
        assert_eq!(d.v[i], b.iter().map(|x| x.v).sum::<f64>());
        let want: f64 = ks.map(|k| rate(T0 + k * H)).sum();
        assert!((d.x["f"][i] - want).abs() < 1e-15, "funding of 4h bar {i}: {} vs {want}", d.x["f"][i]);
    }
    // 1d from the same hours: one bar, still forming.
    let day = store.data("lighter", "BTC", "1d").unwrap();
    assert_eq!((day.n, day.t[0], day.o[0], day.c[0]), (1, T0, bar(T0).o, bar(T0 + 8 * H).c));

    // A timeframe that IS on disk is used as stored, never rebuilt.
    store.merge("lighter", "BTC", "4h", &[Bar { t: T0, o: 1.0, h: 2.0, l: 0.5, c: 1.5, v: 7.0 }]).unwrap();
    let stored = store.data("lighter", "BTC", "4h").unwrap();
    assert_eq!((stored.n, stored.o[0], stored.v[0]), (1, 1.0, 7.0));
    assert!((stored.x["f"][0] - (0..4).map(|k| rate(T0 + k * H)).sum::<f64>()).abs() < 1e-15);

    // Bars that start in the middle of a bucket: that first bucket is left out, its open would be wrong.
    store.merge("lighter", "ETH", "1m", &(2..12).map(|k| bar(T0 + k * M)).collect::<Vec<_>>()).unwrap();
    let d = store.data("lighter", "ETH", "5m").unwrap();
    assert_eq!((d.t.clone(), d.o[0]), (vec![T0 + 5 * M, T0 + 10 * M], bar(T0 + 5 * M).o));
    assert!(!d.x.contains_key("f"), "no funding on disk: no funding series, rather than a made-up zero");
    // A shorter timeframe is never built from a longer one. Nothing on disk is an empty market, not an error;
    // a timeframe the app does not know is an error.
    assert_eq!(store.data("lighter", "BTC", "15m").unwrap().n, 0);
    let none = store.data("lighter", "DOGE", "1h").unwrap();
    assert!(none.n == 0 && none.t.is_empty() && none.x.is_empty());
    assert_eq!(store.data("lighter", "BTC", "2h").unwrap_err().to_string(), "\"2h\" is not a timeframe the app knows (1m, 5m, 15m, 1h, 4h, 1d).");
    done(&store);
}

#[test]
fn extra_series_round_trip_and_both_alignment_rules() {
    let store = Store::open(temp("series"));
    store.merge("binance", "SOLUSDT", "1h", &(0..6).map(|k| bar(T0 + k * H)).collect::<Vec<_>>()).unwrap();

    // Round trip: sorted by time, a time once (the later given stays), stored as 16-byte records.
    assert_eq!(store.merge_series("binance", "SOLUSDT", "oi", &[(T0 + 2 * H, 5.0), (T0 + H, 4.0), (T0 + 2 * H, 6.0), (T0 + 90 * M, 4.5)]).unwrap(), 3);
    assert_eq!(store.series("binance", "SOLUSDT", "oi").unwrap(), [(T0 + H, 4.0), (T0 + 90 * M, 4.5), (T0 + 2 * H, 6.0)]);
    assert_eq!(store.merge_series("binance", "SOLUSDT", "oi", &[(T0 + H, 4.1), (T0 + 4 * H, 8.0), (T0 + 5 * H, f64::NAN)]).unwrap(), 1, "one new point; one replaced; a NaN is left out");
    assert_eq!(store.series("binance", "SOLUSDT", "oi").unwrap(), [(T0 + H, 4.1), (T0 + 90 * M, 4.5), (T0 + 2 * H, 6.0), (T0 + 4 * H, 8.0)]);
    let bytes = std::fs::read(store.root().join("markets/binance/SOLUSDT/x_oi.bin")).unwrap();
    assert_eq!(bytes.len(), 4 * 16);
    assert_eq!((f64::from_le_bytes(bytes[0..8].try_into().unwrap()), f64::from_le_bytes(bytes[8..16].try_into().unwrap())), ((T0 + H) as f64, 4.1));

    // Keys are small letters and digits; "f" is the market's own funding and has its own file.
    for key in ["OI", "o-i", "o_i", "", "../x", "f", "oi.bin"] {
        assert!(matches!(store.merge_series("binance", "SOLUSDT", key, &[(T0, 1.0)]), Err(Error::Unknown(_))), "{key:?} must be refused");
        assert!(store.series("binance", "SOLUSDT", key).is_err());
    }
    store.merge_series("binance", "SOLUSDT", "buy", &[(T0 + H, 10.0), (T0 + H + 15 * M, 1.0), (T0 + H + 45 * M, 2.0), (T0 + 3 * H, 7.0)]).unwrap();
    store.merge_series("binance", "SOLUSDT", "f2", &[(T0 + 2 * H, 0.001), (T0 + 4 * H, -0.002)]).unwrap();
    store.merge_series("binance", "SOLUSDT", "c2", &[(T0, 57.0), (T0 + 5 * H + 59 * M, 58.0), (T0 + 6 * H, 59.0)]).unwrap();
    assert_eq!(store.series_keys("binance", "SOLUSDT"), ["buy", "c2", "f2", "oi"]);
    assert_eq!(store.info("binance", "SOLUSDT", "1h").unwrap().series, ["buy", "c2", "f2", "oi"]);
    assert!(store.series_keys("binance", "NOPE").is_empty() && store.series("binance", "SOLUSDT", "ls").unwrap().is_empty());

    let d = store.data("binance", "SOLUSDT", "1h").unwrap();
    let nan = f64::NAN;
    let same = |got: &[f64], want: &[f64]| got.len() == want.len() && got.iter().zip(want).all(|(a, b)| (a.is_nan() && b.is_nan()) || a == b);
    // Rule "last": a bar takes the LAST point in [open, open + step), NaN when it has none.
    assert!(same(&d.x["oi"], &[nan, 4.5, 6.0, nan, 8.0, nan]), "{:?}", d.x["oi"]);
    assert!(same(&d.x["c2"], &[57.0, nan, nan, nan, nan, 58.0]), "{:?}", d.x["c2"]);
    // Rule "sum" (buy, sell): a bar takes the SUM of its points, NaN when it has none: a missing hour is not a zero.
    assert!(same(&d.x["buy"], &[nan, 13.0, nan, 7.0, nan, nan]), "{:?}", d.x["buy"]);
    // f2 comes a few times a day: 0 between two payments, NaN before the first and after the last.
    assert!(same(&d.x["f2"], &[nan, nan, 0.001, 0.0, -0.002, nan]), "{:?}", d.x["f2"]);
    assert!(!d.x.contains_key("f") && !d.x.contains_key("ls"));
    assert_eq!(d.ext("ls").len(), 6);

    // The same series on 4h bars built from the 1h ones: sums add across the hours, "last" takes the latest point.
    let d4 = store.data("binance", "SOLUSDT", "4h").unwrap();
    assert_eq!(d4.t, [T0, T0 + 4 * H]);
    assert!(same(&d4.x["buy"], &[20.0, nan]) && same(&d4.x["f2"], &[0.001, -0.002]) && same(&d4.x["oi"], &[6.0, 8.0]) && same(&d4.x["c2"], &[57.0, 59.0]));
    done(&store);
}

#[test]
fn figures_belong_to_the_timeframe_they_were_asked_for() {
    let store = Store::open(temp("figures"));
    let nan = f64::NAN;
    let same = |got: &[f64], want: &[f64]| got.len() == want.len() && got.iter().zip(want).all(|(a, b)| (a.is_nan() && b.is_nan()) || a == b);
    store.merge("okx", "SOL-USDT-SWAP", "1h", &(0..4).map(|k| bar(T0 + k * H)).collect::<Vec<_>>()).unwrap();
    store.merge_series("okx", "SOL-USDT-SWAP", "oi1h", &[(T0, 1.0), (T0 + H, 2.0), (T0 + 3 * H, 4.0)]).unwrap();
    store.merge_series("okx", "SOL-USDT-SWAP", "buy1h", &[(T0, 10.0), (T0 + H, 20.0)]).unwrap();
    let before = store.data("okx", "SOL-USDT-SWAP", "1h").unwrap();
    assert!(same(&before.x["oi"], &[1.0, 2.0, nan, 4.0]) && same(&before.x["buy"], &[10.0, 20.0, nan, nan]));

    // The 5 minute bars of the market and their figures arrive: the hours read what they read before.
    store.merge("okx", "SOL-USDT-SWAP", "5m", &(0..24).map(|k| bar(T0 + k * 5 * M)).collect::<Vec<_>>()).unwrap();
    store.merge_series("okx", "SOL-USDT-SWAP", "oi5m", &(0..24).map(|k| (T0 + k * 5 * M, 100.0 + k as f64)).collect::<Vec<_>>()).unwrap();
    store.merge_series("okx", "SOL-USDT-SWAP", "buy5m", &(0..24).map(|k| (T0 + k * 5 * M, 0.5)).collect::<Vec<_>>()).unwrap();
    let after = store.data("okx", "SOL-USDT-SWAP", "1h").unwrap();
    assert!(same(&after.x["oi"], &before.x["oi"]) && same(&after.x["buy"], &before.x["buy"]));
    // Four hours are built from the hours, fifteen minutes from the five: each with the figures of the bars it is made of.
    let (d4, d15) = (store.data("okx", "SOL-USDT-SWAP", "4h").unwrap(), store.data("okx", "SOL-USDT-SWAP", "15m").unwrap());
    assert!(same(&d4.x["buy"], &[30.0]) && same(&d4.x["oi"], &[4.0]));
    assert!(d15.n == 8 && d15.x["buy"].iter().all(|x| *x == 1.5) && d15.x["oi"][0] == 102.0);
    // By name each is there once, and `c2` ends in a number of its own.
    store.merge_series("okx", "SOL-USDT-SWAP", "c21h", &[(T0, 57.0)]).unwrap();
    store.merge_series("okx", "SOL-USDT-SWAP", "f2", &[(T0 + 59 * M, 0.001)]).unwrap();
    assert_eq!(store.series_names("okx", "SOL-USDT-SWAP"), ["buy", "c2", "f2", "oi"]);
    assert_eq!(store.info("okx", "SOL-USDT-SWAP", "5m").unwrap().series, ["buy", "c2", "f2", "oi"]);

    // What an older version kept for every timeframe stands until the first figure of this one.
    store.merge_series("okx", "SOL-USDT-SWAP", "top", &[(T0, 60.0), (T0 + H, 61.0), (T0 + 2 * H, 62.0)]).unwrap();
    store.merge_series("okx", "SOL-USDT-SWAP", "top1h", &[(T0 + H, 71.0)]).unwrap();
    assert!(same(&store.data("okx", "SOL-USDT-SWAP", "1h").unwrap().x["top"], &[60.0, 71.0, nan, nan]));

    // A timeframe takes its figures with it.
    store.remove("okx", "SOL-USDT-SWAP", Some("5m")).unwrap();
    assert_eq!(store.series_keys("okx", "SOL-USDT-SWAP"), ["buy1h", "c21h", "f2", "oi1h", "top", "top1h"]);
    assert!(same(&store.data("okx", "SOL-USDT-SWAP", "1h").unwrap().x["oi"], &before.x["oi"]));
    done(&store);
}

#[test]
fn payments_of_the_second_venue_leave_no_zero_in_a_hole() {
    let store = Store::open(temp("quiet"));
    store.merge("okx", "SOL-USDT-SWAP", "1h", &(0..40).map(|k| bar(T0 + k * H)).collect::<Vec<_>>()).unwrap();
    // every 8 hours, then a day nobody asked for
    let paid: Vec<(i64, f64)> = [0, 8, 16, 38].iter().map(|k| (T0 + k * H + 59 * M, 0.001)).collect();
    store.merge_series("okx", "SOL-USDT-SWAP", "f2", &paid).unwrap();
    let f2 = &store.data("okx", "SOL-USDT-SWAP", "1h").unwrap().x["f2"];
    assert!(f2[0] == 0.001 && f2[1..8].iter().all(|x| *x == 0.0) && f2[16] == 0.001, "nothing is paid between two settlements");
    assert!(f2[17..38].iter().all(|x| x.is_nan()) && f2[38] == 0.001 && f2[39].is_nan(), "{f2:?}");
    done(&store);
}

#[test]
fn market_list_symbols_and_remove() {
    let store = Store::open(temp("list"));
    assert!(store.markets("hyperliquid").is_none());
    let m = Market { venue: "hyperliquid".into(), symbol: "kPEPE".into(), name: "kPEPE".into(), price: 0.003591, change_24h: -0.008, volume_24h: 4.5e6,
        funding: -0.0007, open_interest: f64::NAN, taker_fee: 0.00045, price_decimals: 6, size_decimals: 0, stock: None };
    store.save_markets("hyperliquid", std::slice::from_ref(&m));
    let (t, list) = store.markets("hyperliquid").unwrap();
    assert!(t > 1_700_000_000_000);
    assert_eq!((list.len(), list[0].symbol.as_str(), list[0].price, list[0].price_decimals), (1, "kPEPE", 0.003591, 6));
    assert!(list[0].open_interest.is_nan(), "a figure the venue lacks is null on disk and NaN in memory");
    assert!(std::fs::read_to_string(store.root().join("markets/hyperliquid/list.json")).unwrap().contains("\"open_interest\":null"));

    // Symbols with characters a path cannot carry, or that differ only by case.
    for symbol in ["kPEPE", "KPEPE", "ETH/USDC", "BTC:USDT", "币安人生USDT", "1000PEPEUSDT", ".."] {
        store.merge("hyperliquid", symbol, "1h", &[bar(T0), bar(T0 + H)]).unwrap();
        store.merge_funding("hyperliquid", symbol, &[(T0, 0.001)]).unwrap();
    }
    let mut held: Vec<String> = store.held().into_iter().map(|h| h.symbol).collect();
    held.sort();
    assert_eq!(held, ["..", "1000PEPEUSDT", "BTC:USDT", "ETH/USDC", "KPEPE", "kPEPE", "币安人生USDT"]);
    assert!(store.held().iter().all(|h| h.bars == 2 && h.funding && h.venue == "hyperliquid" && h.tf == "1h"));
    assert!(store.root().join("markets/hyperliquid/%6BPEPE/1h.bars").exists() && store.root().join("markets/hyperliquid/ETH%2FUSDC/funding.bin").exists());
    // Nothing was written outside the market folders.
    let top: Vec<String> = std::fs::read_dir(store.root()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(top, ["markets"]);

    // Remove one timeframe: the market stays while another timeframe is there, and goes with its last one.
    store.merge("hyperliquid", "kPEPE", "4h", &[bar(T0)]).unwrap();
    store.remove("hyperliquid", "kPEPE", Some("1h")).unwrap();
    assert!(store.info("hyperliquid", "kPEPE", "1h").is_none() && store.info("hyperliquid", "kPEPE", "4h").is_some());
    assert_eq!(store.funding("hyperliquid", "kPEPE").unwrap().len(), 1);
    store.remove("hyperliquid", "kPEPE", Some("4h")).unwrap();
    assert!(!store.root().join("markets/hyperliquid/%6BPEPE").exists(), "the last timeframe takes funding and series with it");
    store.remove("hyperliquid", "ETH/USDC", None).unwrap();
    store.remove("hyperliquid", "ETH/USDC", None).unwrap();
    assert!(store.info("hyperliquid", "ETH/USDC", "1h").is_none() && store.info("hyperliquid", "KPEPE", "1h").is_some());
    assert!(store.markets("hyperliquid").is_some(), "the market list is not a market");
    done(&store);
}

/// The market the app ships with (`crates/host/assets`), put into a store the way the host seeds it, comes back
/// out of `data()` value for value: bars, funding and every extra series, with NaN where the sample has none.
#[test]
fn the_sample_market_survives_the_store() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../host/assets/sample_sol_lighter_1h.tfd");
    let Ok(bytes) = std::fs::read(&path) else {
        eprintln!("no sample market at {}: nothing to check", path.display());
        return;
    };
    let (d, _) = truefill_core::dataset::from_bytes(&bytes).expect("the sample is a dataset");
    let store = Store::open(temp("sample"));
    let bars: Vec<Bar> = (0..d.n).map(|i| Bar { t: d.t[i], o: d.o[i], h: d.h[i], l: d.l[i], c: d.c[i], v: d.v[i] }).collect();
    assert_eq!(store.merge("lighter", "SOL", "1h", &bars).unwrap(), d.n);
    for (key, s) in &d.x {
        // as the app files it: a funding payment one minute before the close of its bar, where a download files it
        let at = |i: usize| if key == "f" || key == "f2" { d.t[i] + H - M } else { d.t[i] };
        let points: Vec<(i64, f64)> = (0..d.n).filter(|i| !s[*i].is_nan()).map(|i| (at(i), s[i])).collect();
        let added = if key == "f" { store.merge_funding("lighter", "SOL", &points) } else { store.merge_series("lighter", "SOL", key, &points) };
        assert_eq!(added.unwrap(), points.len(), "{key}");
    }
    let back = store.data("lighter", "SOL", "1h").unwrap();
    let same = |a: &[f64], b: &[f64]| a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x.is_nan() && y.is_nan()) || x == y);
    assert_eq!((back.n, &back.t), (d.n, &d.t));
    assert!(same(&back.o, &d.o) && same(&back.h, &d.h) && same(&back.l, &d.l) && same(&back.c, &d.c) && same(&back.v, &d.v));
    assert_eq!(back.x.keys().collect::<Vec<_>>(), d.x.keys().collect::<Vec<_>>());
    for (key, s) in &d.x {
        let differ = (0..d.n).filter(|i| !same(&back.x[key][*i..*i + 1], &s[*i..*i + 1])).count();
        assert_eq!(differ, 0, "series {key}: {differ} of {} bars differ after the round trip", d.n);
    }
    assert!(store.gaps("lighter", "SOL", "1h").is_empty());
    done(&store);
}

/// A store written before 11 Dec 2026 filed Lighter's payments under the venue's stamp, one bar late.
#[test]
fn records_filed_under_the_hour_move_to_the_bar_that_paid() {
    let store = Store::open(temp("refile"));
    store.merge("lighter", "SOL", "1h", &(0..6).map(|k| bar(T0 + k * H)).collect::<Vec<_>>()).unwrap();
    // the old way: the charge stamped at an hour, filed under that hour
    store.merge_funding("lighter", "SOL", &[(T0 + H, 0.01), (T0 + 2 * H, 0.02), (T0 + 3 * H, 0.03)]).unwrap();
    // two payments filed the new way since; the first is the one stamped T0 + 3 h again, and it is the one that stays
    store.merge_funding("lighter", "SOL", &[(T0 + 3 * H - M, 0.035), (T0 + 4 * H - M, 0.04)]).unwrap();
    store.merge_series("lighter", "SOL", "f2", &[(T0 + H, 0.5)]).unwrap();
    store.merge_series("lighter", "SOL", "oi", &[(T0 + H, 7.0)]).unwrap();
    store.merge_funding("hyperliquid", "SOL", &[(T0 + H, 0.9)]).unwrap();

    assert_eq!(store.refile_hour_stamps().unwrap(), 4);
    assert_eq!(store.funding("lighter", "SOL").unwrap(), [(T0 + H - M, 0.01), (T0 + 2 * H - M, 0.02), (T0 + 3 * H - M, 0.035), (T0 + 4 * H - M, 0.04)]);
    assert_eq!(store.series("lighter", "SOL", "f2").unwrap(), [(T0 + H - M, 0.5)]);
    assert_eq!(store.series("lighter", "SOL", "oi").unwrap(), [(T0 + H, 7.0)], "only funding moves");
    assert_eq!(store.funding("hyperliquid", "SOL").unwrap(), [(T0 + H, 0.9)], "only Lighter was filed that way");
    // the payment charged at T0 + 1 h is on the bar that opened at T0: the one that closes at the charge
    let d = store.data("lighter", "SOL", "1h").unwrap();
    assert_eq!(d.x["f"][..5], [0.01, 0.02, 0.035, 0.04, 0.0]);
    assert_eq!(store.refile_hour_stamps().unwrap(), 0, "a second run finds nothing on the hour");
    done(&store);
}

// ---- downloads against a venue that lives in memory ------------------------------------------------------------

/// A venue with a candle for every bar (except in `holes`) and a funding event at the start of every hour.
struct Mock {
    page: usize,
    holes: Vec<(i64, i64)>,
    /// Fail the candle page with this number (counted from 1 over the life of the venue), once.
    fail_page: Mutex<Option<usize>>,
    /// What the failing page answers; `None` = the network dropped.
    fail_as: Mutex<Option<Error>>,
    pages: Mutex<usize>,
    candle_calls: Mutex<Vec<(i64, i64)>>,
    funding_calls: Mutex<Vec<(i64, i64)>>,
    /// `Venue::funding_way`.
    way: Mutex<(u32, i64)>,
    /// The funding call, counted from now, that finds no network.
    fail_funding: Mutex<Option<usize>>,
    /// A payment is filed this long before its hour, and none is listed after `until`.
    early: Mutex<i64>,
    until: Mutex<i64>,
}

impl Mock {
    fn new(page: usize) -> Mock {
        Mock { page, holes: Vec::new(), fail_page: Mutex::new(None), fail_as: Mutex::new(None), pages: Mutex::new(0), candle_calls: Mutex::new(Vec::new()), funding_calls: Mutex::new(Vec::new()), way: Mutex::new((1, i64::MAX)), fail_funding: Mutex::new(None), early: Mutex::new(0), until: Mutex::new(i64::MAX) }
    }
    fn candle_calls(&self) -> Vec<(i64, i64)> {
        std::mem::take(&mut *self.candle_calls.lock().unwrap())
    }
    fn funding_calls(&self) -> Vec<(i64, i64)> {
        std::mem::take(&mut *self.funding_calls.lock().unwrap())
    }
}

impl Venue for Mock {
    fn id(&self) -> &'static str {
        "mock"
    }
    fn name(&self) -> &'static str {
        "Mock"
    }
    fn timeframes(&self) -> &'static [&'static str] {
        &["1m", "1h"]
    }
    fn markets(&self) -> Result<Vec<Market>, Error> {
        Ok(Vec::new())
    }
    fn candles(&self, _symbol: &str, tf: &str, from: i64, to: i64, on_page: &mut dyn FnMut(&[Bar]) -> bool) -> Result<(), Error> {
        self.candle_calls.lock().unwrap().push((from, to));
        let step = step_ms(tf).unwrap();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
        let all: Vec<Bar> = (0..).map(|k| from + k * step).take_while(|t| *t <= to.min(now)).filter(|t| !self.holes.iter().any(|(a, b)| t >= a && t <= b)).map(bar).collect();
        for page in all.chunks(self.page) {
            let n = {
                let mut n = self.pages.lock().unwrap();
                *n += 1;
                *n
            };
            if self.fail_page.lock().unwrap().take_if(|at| *at == n).is_some() {
                return Err(self.fail_as.lock().unwrap().take().unwrap_or_else(|| Error::Offline("the connection to the venue failed".into())));
            }
            if !on_page(page) {
                break;
            }
        }
        Ok(())
    }
    fn funding(&self, _symbol: &str, from: i64, to: i64) -> Result<Vec<(i64, f64)>, Error> {
        self.funding_calls.lock().unwrap().push((from, to));
        let mut left = self.fail_funding.lock().unwrap();
        if let Some(n) = left.as_mut() {
            *n -= 1;
            if *n == 0 {
                *left = None;
                return Err(Error::Offline("the connection to the venue failed".into()));
            }
        }
        let (early, until) = (*self.early.lock().unwrap(), *self.until.lock().unwrap());
        Ok((0..).map(|k| (from + early + H - 1) / H * H + k * H).take_while(|t| *t - early <= to.min(until)).map(|t| (t - early, rate(t))).collect())
    }
    fn reach(&self, _tf: &str) -> Option<i64> {
        None
    }
    fn funding_span(&self) -> i64 {
        400 * H
    }
    fn funding_way(&self) -> (u32, i64) {
        *self.way.lock().unwrap()
    }
}

fn no_progress() -> impl FnMut(Progress) {
    |_| {}
}

/// Until 0.1.7 the funding of candles whose download was stopped, or lost its network, was never asked for: the next one asks from the
/// last bar on, and a test charged nothing for all the bars before it.
#[test]
fn funding_that_did_not_come_is_asked_for_by_the_next_download() {
    let v = Mock::new(300);
    let never = AtomicBool::new(false);
    let (from, to) = (T0, T0 + 999 * H);
    let paid = |store: &Store| { let d = store.data("mock", "SOL", "1h").unwrap(); (d.n, (0..d.n).filter(|&i| d.x.get("f").is_some_and(|f| f[i] == rate(d.t[i]))).count()) };
    // stopped after the first page, then brought up to date from the last bar on
    let store = Store::open(temp("funding-stopped"));
    let stop = AtomicBool::new(false);
    let s = download(&store, &v, "SOL", "1h", from, to, &mut |p| if p.done >= 300 { stop.store(true, std::sync::atomic::Ordering::Relaxed) }, &stop).unwrap();
    assert!(s.cancelled && s.bars == 300 && v.funding_calls().is_empty());
    let last = store.info("mock", "SOL", "1h").unwrap().last;
    download(&store, &v, "SOL", "1h", last, to, &mut no_progress(), &never).unwrap();
    assert_eq!(paid(&store), (1000, 1000), "every bar carries the funding of its hour");
    // and once it is there nothing is asked again
    v.funding_calls();
    download(&store, &v, "SOL", "1h", to, to, &mut no_progress(), &never).unwrap();
    assert!(v.funding_calls().is_empty());
    done(&store);
    // a hole in the middle: the candles of an update came, its funding did not
    let store = Store::open(temp("funding-hole"));
    download(&store, &v, "SOL", "1h", from, from + 299 * H, &mut no_progress(), &never).unwrap();
    *v.fail_funding.lock().unwrap() = Some(1);
    assert!(download(&store, &v, "SOL", "1h", from + 299 * H, from + 799 * H, &mut no_progress(), &never).is_err());
    download(&store, &v, "SOL", "1h", from + 799 * H, to, &mut no_progress(), &never).unwrap();
    assert_eq!(paid(&store), (1000, 1000));
    done(&store);
    // a bar saved while it was forming is asked for again by a download of older days too: the file is newer than the bar's end then
    let store = Store::open(temp("half-bar"));
    download(&store, &v, "SOL", "1h", from + 100 * H, from + 199 * H, &mut no_progress(), &never).unwrap();
    let half = Bar { c: 0.5, ..bar(from + 199 * H) };
    store.merge("mock", "SOL", "1h", &[half]).unwrap();
    let file = std::fs::File::options().write(true).open(store.root().join("markets/mock/SOL/1h.bars")).unwrap();
    file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_millis((from + 199 * H + H / 2) as u64)).unwrap();
    assert_eq!(store.whole_to("mock", "SOL", "1h"), Some(from + 199 * H + H / 2));
    download(&store, &v, "SOL", "1h", from, from + 99 * H, &mut no_progress(), &never).unwrap();
    assert_eq!(store.bars("mock", "SOL", "1h").unwrap().last().copied(), Some(bar(from + 199 * H)));
    done(&store);
    // and first of all, so that a download of older days stopped after its first page has brought it already
    let store = Store::open(temp("half-bar-stopped"));
    download(&store, &v, "SOL", "1h", from + 900 * H, to, &mut no_progress(), &never).unwrap();
    store.merge("mock", "SOL", "1h", &[Bar { c: 0.5, ..bar(to) }]).unwrap();
    let file = std::fs::File::options().write(true).open(store.root().join("markets/mock/SOL/1h.bars")).unwrap();
    file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_millis((to + H / 2) as u64)).unwrap();
    let stop = AtomicBool::new(false);
    let s = download(&store, &v, "SOL", "1h", from, from + 899 * H, &mut |p| if p.done >= 300 { stop.store(true, std::sync::atomic::Ordering::Relaxed) }, &stop).unwrap();
    assert!(s.cancelled && s.bars < 1000);
    assert_eq!(store.bars("mock", "SOL", "1h").unwrap().last().copied(), Some(bar(to)));
    done(&store);
    // a venue that has no funding for the first bars is asked once, not with every download
    let store = Store::open(temp("funding-none"));
    *v.until.lock().unwrap() = from - 1;
    download(&store, &v, "SOL", "1h", from, from + 99 * H, &mut no_progress(), &never).unwrap();
    v.funding_calls();
    download(&store, &v, "SOL", "1h", from + 99 * H, from + 100 * H, &mut no_progress(), &never).unwrap();
    assert!(v.funding_calls().iter().all(|c| c.0 >= from + 98 * H), "only for the new bars");
    done(&store);
}

#[test]
fn download_fetches_only_what_is_missing() {
    let store = Store::open(temp("download"));
    let v = Mock::new(300);
    let never = AtomicBool::new(false);
    let (from, to) = (T0, T0 + 999 * H);

    // A first download: 1,000 bars in four pages, then funding in three pieces of 400 hours.
    let mut seen: Vec<Progress> = Vec::new();
    let s = download(&store, &v, "SOL", "1h", from, to + 5 * M, &mut |p| seen.push(p), &never).unwrap();
    assert_eq!((s.bars_new, s.bars, s.first, s.last, s.gaps.len(), s.cancelled, s.funding_new), (1000, 1000, from, to, 0, false, 1000));
    assert_eq!((s.venue.as_str(), s.symbol.as_str(), s.tf.as_str(), s.from, s.to), ("mock", "SOL", "1h", from, to));
    assert_eq!(v.candle_calls(), [(from, to)]);
    assert_eq!(v.funding_calls(), [(from, from + 400 * H - 1), (from + 400 * H, from + 800 * H - 1), (from + 800 * H, to + H - 1)]);
    let candles: Vec<&Progress> = seen.iter().filter(|p| p.phase == "candles").collect();
    assert_eq!(candles.iter().map(|p| p.done).collect::<Vec<_>>(), [0, 300, 600, 900, 1000, 1000]);
    assert!(candles.iter().all(|p| p.total == 1000));
    assert_eq!(seen.iter().filter(|p| p.phase == "funding").map(|p| (p.done, p.total)).collect::<Vec<_>>(), [(0, 3), (1, 3), (2, 3), (3, 3)]);
    assert_eq!(store.bars("mock", "SOL", "1h").unwrap(), (0..1000).map(|k| bar(from + k * H)).collect::<Vec<_>>());
    let d = store.data("mock", "SOL", "1h").unwrap();
    assert!((0..1000).all(|i| d.x["f"][i] == rate(d.t[i])), "every bar carries the funding of its hour");

    // Again: everything is there, so nothing is asked.
    let s = download(&store, &v, "SOL", "1h", from, to, &mut no_progress(), &never).unwrap();
    assert_eq!((s.bars_new, s.funding_new, s.bars), (0, 0, 1000));
    assert!(v.candle_calls().is_empty() && v.funding_calls().is_empty());

    // Cut 30 bars from the middle: gaps finds them, fill_gaps brings the same bars back. The bar before the
    // gap is asked again with them (it may have been saved unfinished), which adds nothing.
    assert_eq!(store.cut("mock", "SOL", "1h", from + 500 * H, from + 529 * H).unwrap(), 30);
    assert_eq!(store.gaps("mock", "SOL", "1h"), [Gap { from: from + 500 * H, to: from + 529 * H, bars: 30 }]);
    let s = fill_gaps(&store, &v, "SOL", "1h", &mut no_progress(), &never).unwrap();
    assert_eq!((s.bars_new, s.bars, s.gaps.len(), s.funding_new), (30, 1000, 0, 0));
    assert_eq!(v.candle_calls(), [(from + 499 * H, from + 529 * H)]);
    assert_eq!(v.funding_calls(), [(from + 499 * H, from + 530 * H - 1)]);
    assert_eq!(store.bars("mock", "SOL", "1h").unwrap(), (0..1000).map(|k| bar(from + k * H)).collect::<Vec<_>>());

    // A longer stretch on both sides: the two new ends are fetched, as one run when little lies between them.
    let s = download(&store, &v, "SOL", "1h", from - 50 * H, to + 50 * H, &mut no_progress(), &never).unwrap();
    assert_eq!((s.bars_new, s.bars, s.funding_new), (100, 1100, 100));
    assert_eq!(v.candle_calls(), [(from - 50 * H, from - H), (to, to + 50 * H)]);
    // Two close gaps are fetched in one call, a far one in its own.
    store.cut("mock", "SOL", "1h", from + 10 * H, from + 12 * H).unwrap();
    store.cut("mock", "SOL", "1h", from + 100 * H, from + 100 * H).unwrap();
    store.cut("mock", "SOL", "1h", from + 700 * H, from + 701 * H).unwrap();
    let s = fill_gaps(&store, &v, "SOL", "1h", &mut no_progress(), &never).unwrap();
    assert_eq!((s.bars_new, s.bars, s.gaps.len()), (6, 1100, 0));
    assert_eq!(v.candle_calls(), [(from + 9 * H, from + 100 * H), (from + 699 * H, from + 701 * H)]);

    assert!(matches!(download(&store, &v, "SOL", "4h", from, to, &mut no_progress(), &never), Err(Error::Unknown(m)) if m == "Mock does not serve 4h candles."));
    assert!(matches!(fill_gaps(&store, &v, "BTC", "1h", &mut no_progress(), &never), Err(Error::Unknown(_))));
    done(&store);
}

#[test]
fn funding_an_older_version_read_in_another_way_is_asked_once_more() {
    let store = Store::open(temp("way"));
    let v = Mock::new(300);
    let never = AtomicBool::new(false);
    let (from, to) = (T0, T0 + 999 * H);
    download(&store, &v, "SOL", "1h", from, to, &mut no_progress(), &never).unwrap();
    v.funding_calls();
    // an older version left one of the payments wrong
    store.merge_funding("mock", "SOL", &[(from + 600 * H, 9.0)]).unwrap();

    // all of it is asked again, and no candle
    *v.way.lock().unwrap() = (2, from);
    let cancel = AtomicBool::new(false);
    download(&store, &v, "SOL", "1h", from, to, &mut |p| if p.done == 1 { cancel.store(true, Ordering::Relaxed) }, &cancel).unwrap();
    v.candle_calls();
    assert_eq!(v.funding_calls(), [(from, from + 400 * H - 1)], "stopped after the first piece");
    let s = download(&store, &v, "SOL", "1h", from, to, &mut no_progress(), &never).unwrap();
    assert_eq!((s.bars_new, s.funding_new, v.candle_calls().len()), (0, 0, 0));
    assert_eq!(v.funding_calls(), [(from, from + 400 * H - 1), (from + 400 * H, from + 800 * H - 1), (from + 800 * H, to)], "a stopped one starts again");
    assert_eq!(store.funding("mock", "SOL").unwrap()[600], (from + 600 * H, rate(from + 600 * H)));
    // once is enough, and a market that is new here needs it not at all
    download(&store, &v, "SOL", "1h", from, to, &mut no_progress(), &never).unwrap();
    assert!(v.funding_calls().is_empty());
    download(&store, &v, "ETH", "1h", from, to, &mut no_progress(), &never).unwrap();
    assert_eq!(v.funding_calls().len(), 3);
    download(&store, &v, "ETH", "1h", from, to, &mut no_progress(), &never).unwrap();
    assert!(v.funding_calls().is_empty());
    // a market deleted and loaded again is new
    store.remove("mock", "ETH", None).unwrap();
    download(&store, &v, "ETH", "1h", from, to, &mut no_progress(), &never).unwrap();
    assert_eq!(v.funding_calls().len(), 3);
    done(&store);
}

/// The same without an update of the market: what the app does by itself after it starts.
#[test]
fn funding_read_in_another_way_is_put_right_without_a_download() {
    let store = Store::open(temp("mend-funding"));
    let v = Mock::new(300);
    let never = AtomicBool::new(false);
    let (from, to) = (T0, T0 + 999 * H);
    download(&store, &v, "SOL", "1h", from, to, &mut no_progress(), &never).unwrap();
    assert!(mend_funding(&store, &v, "SOL", &never).unwrap() && !funding_is_old(&store, &v, "SOL").unwrap(), "read in today's way");
    v.funding_calls();
    v.candle_calls();
    store.merge_funding("mock", "SOL", &[(from + 600 * H, 9.0)]).unwrap();
    *v.way.lock().unwrap() = (2, from);
    // the network drops on the second of three calls: not done, so the next round starts again
    *v.fail_funding.lock().unwrap() = Some(2);
    assert!(mend_funding(&store, &v, "SOL", &never).is_err() && funding_is_old(&store, &v, "SOL").unwrap());
    assert_eq!((v.funding_calls().len(), store.funding("mock", "SOL").unwrap()[600].1), (2, 9.0));
    // the venue has nothing for a stretch it once charged in: what is on disk stays, and it is not taken for done
    *v.until.lock().unwrap() = from + 700 * H;
    assert!(!mend_funding(&store, &v, "SOL", &never).unwrap() && funding_is_old(&store, &v, "SOL").unwrap());
    assert_eq!((v.funding_calls().len(), store.funding("mock", "SOL").unwrap().len()), (3, 1000));
    *v.until.lock().unwrap() = i64::MAX;
    assert!(mend_funding(&store, &v, "SOL", &never).unwrap());
    assert_eq!((v.funding_calls().len(), v.candle_calls().len(), store.funding("mock", "SOL").unwrap()[600].1), (3, 0, rate(from + 600 * H)));
    assert!(mend_funding(&store, &v, "SOL", &never).unwrap() && v.funding_calls().is_empty(), "once is enough");
    // a market older than the first the two ways can differ on costs no call; one that is not here is not made
    *v.way.lock().unwrap() = (3, from + H);
    assert!(funding_is_old(&store, &v, "SOL").unwrap() && mend_funding(&store, &v, "SOL", &never).unwrap() && !funding_is_old(&store, &v, "SOL").unwrap());
    assert!(!funding_is_old(&store, &v, "NONE").unwrap() && mend_funding(&store, &v, "NONE", &never).unwrap());
    assert!(v.funding_calls().is_empty() && store.funding("mock", "NONE").unwrap().is_empty());
    done(&store);
}

/// Two payments of one minute, asked for between them: the venue had listed only the first.
#[test]
fn the_newest_payment_is_asked_for_again() {
    let store = Store::open(temp("between"));
    let v = Mock::new(300);
    let never = AtomicBool::new(false);
    let from = T0;
    // charged on the hour and filed a minute before it. At 100:00 the bar of that hour has begun, and the newest payment is the one that
    // closed the bar before: only its first half is listed
    *v.early.lock().unwrap() = M;
    *v.until.lock().unwrap() = from + 100 * H;
    download(&store, &v, "SPY", "1h", from, from + 100 * H, &mut no_progress(), &never).unwrap();
    let newest = from + 100 * H - M;
    assert_eq!(store.funding("mock", "SPY").unwrap().last().unwrap().0, newest);
    store.merge_funding("mock", "SPY", &[(newest, 9.0)]).unwrap();
    v.funding_calls();
    *v.until.lock().unwrap() = i64::MAX;
    download(&store, &v, "SPY", "1h", from, from + 105 * H, &mut no_progress(), &never).unwrap();
    assert_eq!(v.funding_calls(), [(newest, from + 106 * H - 1)], "one call, and it starts at the newest payment");
    let now = store.funding("mock", "SPY").unwrap();
    // the hours 1 to 106
    assert_eq!((now.len(), now[now.partition_point(|e| e.0 < newest)]), (106, (newest, rate(from + 100 * H))));
    done(&store);
}

#[test]
fn a_cancel_or_a_failure_keeps_what_arrived_and_the_next_call_goes_on() {
    let store = Store::open(temp("resume"));
    let v = Mock::new(300);
    let (from, to) = (T0, T0 + 999 * H);

    // Cancel as soon as the first page is in.
    let cancel = AtomicBool::new(false);
    let s = download(&store, &v, "SOL", "1h", from, to, &mut |p| if p.done >= 300 { cancel.store(true, Ordering::Relaxed) }, &cancel).unwrap();
    assert_eq!((s.cancelled, s.bars_new, s.bars, s.last, s.funding_new), (true, 300, 300, from + 299 * H, 0));
    assert!(v.funding_calls().is_empty(), "a cancelled download does not go on to funding");
    assert_eq!(v.candle_calls(), [(from, to)]);

    // Go on, and lose the network on the second page of this call: an error, but its first page is on disk.
    let never = AtomicBool::new(false);
    *v.fail_page.lock().unwrap() = Some(3);
    let e = download(&store, &v, "SOL", "1h", from, to, &mut no_progress(), &never).unwrap_err();
    assert_eq!(e, Error::Offline("the connection to the venue failed".into()));
    assert_eq!(v.candle_calls(), [(from + 299 * H, to)], "it starts at the last bar it has, not at the beginning");
    assert_eq!(store.bars("mock", "SOL", "1h").unwrap().len(), 599);

    // Go on again: the rest arrives, and the funding of the whole stretch (none was on disk).
    let s = download(&store, &v, "SOL", "1h", from, to, &mut no_progress(), &never).unwrap();
    assert_eq!((s.cancelled, s.bars_new, s.bars, s.gaps.len(), s.funding_new), (false, 401, 1000, 0, 1000));
    assert_eq!(v.candle_calls(), [(from + 598 * H, to)]);
    assert_eq!(v.funding_calls().len(), 3);
    assert_eq!(store.bars("mock", "SOL", "1h").unwrap(), (0..1000).map(|k| bar(from + k * H)).collect::<Vec<_>>());

    // A cancel before anything: nothing is asked.
    let stop = AtomicBool::new(true);
    let s = download(&store, &v, "ETH", "1h", from, to, &mut no_progress(), &stop).unwrap();
    assert_eq!((s.cancelled, s.bars, s.first, s.last), (true, 0, 0, 0));
    assert!(v.candle_calls().is_empty() && v.funding_calls().is_empty());
    done(&store);
}

#[test]
fn a_failure_that_is_not_the_network_still_fetches_the_funding_of_what_arrived() {
    let store = Store::open(temp("broke"));
    let v = Mock::new(300);
    let never = AtomicBool::new(false);
    let (from, to) = (T0, T0 + 999 * H);
    // The second page fails the way a second source of candles does (Hyperliquid's older candles): the venue is
    // alive, so the 300 bars that arrived get their funding, and the failure is what the call answers.
    let said = Error::Unknown("Candles older than the latest 5,000 of a timeframe come from Truefill's archive, and it answered 503. Download again later for them.".into());
    *v.fail_page.lock().unwrap() = Some(2);
    *v.fail_as.lock().unwrap() = Some(said.clone());
    let mut seen: Vec<Progress> = Vec::new();
    let e = download(&store, &v, "SOL", "1h", from, to, &mut |p| seen.push(p), &never).unwrap_err();
    assert_eq!(e, said);
    assert_eq!(store.bars("mock", "SOL", "1h").unwrap().len(), 300);
    assert_eq!(v.funding_calls().len(), 3, "funding of the stretch is asked although the candles failed");
    let d = store.data("mock", "SOL", "1h").unwrap();
    assert!((0..300).all(|i| d.x["f"][i] == rate(d.t[i])), "every bar on disk carries its funding");
    assert!(seen.iter().filter(|p| p.phase == "candles").all(|p| p.done < p.total), "the candles are not reported whole");

    // The same failure with funding failing too: the first failure is the one told.
    struct NoFunding(Mock);
    impl Venue for NoFunding {
        fn id(&self) -> &'static str { self.0.id() }
        fn name(&self) -> &'static str { self.0.name() }
        fn timeframes(&self) -> &'static [&'static str] { self.0.timeframes() }
        fn markets(&self) -> Result<Vec<truefill_data::Market>, Error> { self.0.markets() }
        fn candles(&self, symbol: &str, tf: &str, from: i64, to: i64, on_page: &mut dyn FnMut(&[Bar]) -> bool) -> Result<(), Error> { self.0.candles(symbol, tf, from, to, on_page) }
        fn funding(&self, _: &str, _: i64, _: i64) -> Result<Vec<(i64, f64)>, Error> { Err(Error::Http { status: 500, url_path: "/funding".into() }) }
        fn reach(&self, tf: &str) -> Option<i64> { self.0.reach(tf) }
    }
    let v = NoFunding(Mock::new(300));
    *v.0.fail_page.lock().unwrap() = Some(2);
    *v.0.fail_as.lock().unwrap() = Some(said.clone());
    assert_eq!(download(&store, &v, "ETH", "1h", from, to, &mut no_progress(), &never).unwrap_err(), said);
    assert_eq!(store.bars("mock", "ETH", "1h").unwrap().len(), 300);
    done(&store);
}

#[test]
fn a_stretch_the_venue_lacks_stays_a_gap() {
    let store = Store::open(temp("hole"));
    let mut v = Mock::new(300);
    v.holes = vec![(T0 + 40 * H, T0 + 44 * H)];
    let never = AtomicBool::new(false);
    let s = download(&store, &v, "SOL", "1h", T0, T0 + 99 * H, &mut no_progress(), &never).unwrap();
    assert_eq!((s.bars_new, s.bars), (95, 95));
    assert_eq!(s.gaps, [Gap { from: T0 + 40 * H, to: T0 + 44 * H, bars: 5 }]);
    // Funding does not depend on the candles: every hour of the stretch is there.
    assert_eq!(store.funding("mock", "SOL").unwrap().len(), 100);
    // Asking again asks the venue for the gap once more, and it stays.
    v.candle_calls();
    let s = fill_gaps(&store, &v, "SOL", "1h", &mut no_progress(), &never).unwrap();
    assert_eq!((s.bars_new, s.gaps.len()), (0, 1));
    assert_eq!(v.candle_calls(), [(T0 + 39 * H, T0 + 44 * H)]);
    done(&store);
}

#[test]
fn the_bar_still_forming_is_asked_again() {
    let store = Store::open(temp("forming"));
    let v = Mock::new(300);
    let never = AtomicBool::new(false);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let open = now / H * H;
    // Up to now: the last bar is the hour that is not over. A `to` in the future is cut to now.
    let first = download(&store, &v, "SOL", "1h", open - 9 * H, now + 30 * H, &mut no_progress(), &never).unwrap();
    let first_calls = v.candle_calls();
    // Again in the same hour: nothing is missing, but the last bar was saved before it closed, so it is asked
    // again (with the bar before it), and nothing else.
    let second = download(&store, &v, "SOL", "1h", open - 9 * H, now, &mut no_progress(), &never).unwrap();
    let second_calls = v.candle_calls();
    done(&store);
    let after = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    if after / H * H != open {
        return; // the hour turned while the test ran: the figures below would be about two different hours
    }
    assert_eq!((first.bars, first.last, first.to), (10, open, open));
    assert_eq!(first_calls.len(), 1);
    assert_eq!((second.bars_new, second.bars), (0, 10));
    assert_eq!(second_calls, [(open - H, open)]);
}
