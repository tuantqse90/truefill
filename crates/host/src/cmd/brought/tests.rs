//! The tests of `brought.rs`, in a file of their own.

use super::*;
use std::path::PathBuf;

const T0: i64 = 1_796_083_200_000; // 2026-12-01 00:00 UTC

fn host(name: &str) -> (Arc<Host>, PathBuf) {
    let root = std::env::temp_dir().join(format!("truefill-brought-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let h = Host::open(crate::ctx::Config { root: root.clone(), python: "python3".into(), pythonpath: None }).unwrap();
    // OKX's list as it is kept on disk: nothing here goes out
    let m = |s: &str| truefill_data::Market { venue: VENUE.into(), symbol: s.into(), name: s.into(), price: 1.0, change_24h: 0.0, volume_24h: 0.0, funding: 0.0, open_interest: 0.0, taker_fee: 0.0005, price_decimals: 2, size_decimals: 2, stock: None };
    h.store.save_markets(VENUE, &[m("SOL-USDT-SWAP"), m("BTC-USDT-SWAP"), m("PEPE-USDT-SWAP")]);
    (h, root)
}
fn ok(h: &Arc<Host>, cmd: &str, a: Value) -> Value { let v = crate::dispatch(h, cmd, a); assert_eq!(v["ok"], true, "{cmd}: {v}"); v["result"].clone() }
fn no(h: &Arc<Host>, cmd: &str, a: Value) -> String { let v = crate::dispatch(h, cmd, a); assert_eq!(v["ok"], false, "{cmd}: {v}"); v["error"]["message"].as_str().unwrap().to_string() }

const CSV: &str = "entry_time,exit_time,entry_price,exit_price,size,side,fee\n2026-12-01 01:00,2026-12-01 03:00,100,102,2,long,0.2\n2026-12-02 01:00,2026-12-02 03:00,102,101,2,long,0.2\n";

#[test]
fn a_list_is_laid_beside_a_saved_test() {
    let (h, root) = host("beside");
    // two saved tests as `cmd/test.rs` writes them, with the fields that are read here
    let trade = |k: i64, side: i64| json!({ "side": side, "i": k, "j": k + 2, "t_in": T0 + k * HOUR, "t_out": T0 + (k + 2) * HOUR, "inp": 100.5, "out": 101.0, "q": 1.0, "why": "Close", "gross": 0.5, "fee": 0.1, "fund": 0.0, "net": 0.4, "stop": null, "take": null });
    let hours: Vec<i64> = (0..20).map(|k: i64| 6 + k * 7 + k * k % 5).collect();
    let test = |id: &str, symbol: &str, trades: Vec<Value>| {
        let t = json!({ "id": id, "rev": 2, "bot": { "file": "ma_cross.py", "name": "MaCross" }, "market": { "venue": "okx", "symbol": symbol, "tf": "1h" }, "i0": 40, "i1": 240, "t0": T0, "t1": T0 + 199 * HOUR,
            "times": (0..200).map(|k| T0 + k * HOUR).collect::<Vec<_>>(), "all": { "trades": trades }, "checks": [] });
        h.write(&format!("tests/{id}.json"), &t).unwrap();
        json!({ "id": id, "file": "ma_cross.py", "name": "MaCross", "market": t["market"], "t0": t["t0"], "t1": t["t1"], "n": 20, "net": 8.0 })
    };
    let index = vec![test("one", "SOL-USDT-SWAP", hours.iter().map(|k| trade(*k, 1)).collect()), test("two", "BTC-USDT-SWAP", vec![trade(6, 1)])];
    h.write("tests/index.json", &index).unwrap();
    let bars: Vec<Bar> = (0..200).map(|k| Bar { t: T0 + k * HOUR, o: 100.0, h: 102.0, l: 99.0, c: 101.0, v: 1.0 }).collect();
    h.store.merge("okx", "SOL-USDT-SWAP", "1h", &bars).unwrap();

    // the same trades from another tester, on a clock `ahead` hours from UTC; the one at place `odd` opens two hours later
    let stamp = |t: i64| { let c = super::super::test::civil(t); format!("{:04}-{:02}-{:02} {:02}:{:02}", c.0, c.1, c.2, c.3, c.4) };
    let file = |ahead: i64, odd: usize| hours.iter().enumerate().fold("entry_time,exit_time,entry_price,exit_price,size,side,symbol\n".to_string(), |s, (n, k)| {
        let k = k + ahead + if n == odd { 2 } else { 0 };
        s + &format!("{},{},100.4,101,1,long,SOLUSDT\n", stamp(T0 + k * HOUR), stamp(T0 + (k + 2) * HOUR))
    });
    let bring = |text: String| ok(&h, "bring.read", json!({ "name": "SOL.csv", "text": text }))["id"].as_str().unwrap().to_string();

    let id = bring(file(0, 12));
    let v = ok(&h, "bring.tests", json!({ "id": id }));
    assert_eq!((v["coin"].as_str(), v["other"].as_u64(), v["tests"].as_array().unwrap().len(), v["tests"][0]["id"].as_str()), (Some("SOL"), Some(1), 1, Some("one")), "{v}");
    let v = ok(&h, "bring.beside", json!({ "id": id, "test": "one" }));
    assert_eq!((v["same"].as_u64(), v["first"].as_u64(), v["off"].is_null(), v["none"].as_bool(), v["fees"].as_bool()), (Some(12), Some(12), true, Some(false), Some(false)), "{v}");
    let r = &v["rows"][12];
    assert_eq!((r["t"].as_i64(), r["a"]["did"].as_str(), r["b"]["did"].as_str(), r["b"]["price"].as_f64()), (Some(T0 + hours[12] * HOUR), Some("none"), Some("open"), Some(100.5)));
    assert_eq!((r["next"][0].as_i64(), v["replay"].as_i64(), v["a"]["n"].as_u64(), v["b"]["n"].as_u64()), (Some(T0 + (hours[12] + 2) * HOUR), Some(40 + hours[12]), Some(20), Some(20)));
    // the candles are those round that very bar
    let at = v["candles"]["at"].as_u64().unwrap() as usize;
    assert_eq!((v["candles"]["t"][at].as_i64(), v["candles"]["t"].as_array().unwrap().len()), (r["t"].as_i64(), 55));

    // seven hours ahead: the clock is named, and with it set the same twelve are found
    let id = bring(file(7, 12));
    let v = ok(&h, "bring.beside", json!({ "id": id, "test": "one" }));
    assert_eq!((v["off"]["zone"].as_i64(), v["off"]["same"].as_u64(), v["off"]["bar"].as_bool(), v["known"].as_bool()), (Some(420), Some(12), Some(false), Some(false)), "{v}");
    ok(&h, "bring.set", json!({ "id": id, "zone": 420 }));
    let v = ok(&h, "bring.beside", json!({ "id": id, "test": "one" }));
    assert_eq!((v["off"].is_null(), v["same"].as_u64()), (true, Some(12)));

    // another coin, bars between the test's, a test that is gone
    assert_eq!(no(&h, "bring.beside", json!({ "id": id, "test": "two" })), "The file's trades are on SOL and this test ran on BTC.");
    let half = file(0, 99).lines().enumerate().map(|(n, l)| if n % 2 == 1 { l.replace(":00", ":30") } else { l.to_string() }).collect::<Vec<_>>().join("\n");
    assert!(no(&h, "bring.beside", json!({ "id": bring(half), "test": "one" })).contains("between the bars of this test, which are 1 hour long"));
    assert!(no(&h, "bring.beside", json!({ "id": id, "test": "three" })).contains("gone"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_market_of_a_file_is_found_or_asked_for() {
    let known: Vec<String> = ["SOL-USDT-SWAP", "BTC-USDT-SWAP", "PEPE-USDT-SWAP"].map(String::from).to_vec();
    let m = |s: &str| on_okx(s, &known).map(|x| (x.0.split('-').next().unwrap().to_string(), x.1));
    for s in ["BTC/USDT:USDT", "BTCUSDT", "BTC-USD", "BTC", "btc_usdt", "BTCUSDT.P", "BTC-USDT-SWAP", "BTCPERP"] { assert_eq!(m(s), Some(("BTC".into(), 1.0)), "{s}"); }
    assert_eq!((m("1000PEPE/USDT:USDT"), m("kPEPE"), m("1000PEPEUSDT")), (Some(("PEPE".into(), 1e3)), Some(("PEPE".into(), 1e3)), Some(("PEPE".into(), 1e3))));
    assert_eq!((m("AAPL"), m(""), m("USDT"), m("Ж/USDT")), (None, None, None, None));
    let n = |s: &str| in_name(s, &known).map(|x| x.0);
    assert_eq!((n("SOL_1h.csv"), n("bt-SOLUSDT-2026.csv")), (Some("SOL-USDT-SWAP".into()), Some("SOL-USDT-SWAP".into())));
    assert_eq!(n("My_breakout_v2_BINANCE_SOLUSDT.P_2026-12-22_a1b2c.csv"), Some("SOL-USDT-SWAP".into()));
    // a word is not a market, and two markets are none
    assert_eq!((n("trades.csv"), n("sol.csv"), n("BTC_SOL.csv")), (None, None, None));
}

#[test]
fn a_file_is_kept_as_data_and_what_it_does_not_say_is_asked() {
    let (h, root) = host("keep");
    let v = ok(&h, "bring.read", json!({ "name": "trades.csv", "text": CSV }));
    assert_eq!((v["trades"].as_u64(), v["okx"].is_null(), v["zoned"].as_bool(), v["result"].is_null()), (Some(2), true, Some(false), true));
    assert!((v["net"].as_f64().unwrap() - 1.6).abs() < 1e-9, "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    assert!(no(&h, "bring.start", json!({ "id": id })).contains("Pick the market"));
    assert!(no(&h, "bring.plan", json!({ "id": id })).contains("Pick the market"));
    assert!(no(&h, "bring.set", json!({ "id": id, "okx": "AAPL-USDT-SWAP" })).contains("no perpetual market named AAPL"));
    let v = ok(&h, "bring.set", json!({ "id": id, "okx": "SOL-USDT-SWAP", "zone": 420 }));
    assert_eq!((v["okx"].as_str(), v["okx_by"].as_str(), v["t0"].as_i64()), (Some("SOL-USDT-SWAP"), Some("you"), Some(T0 + HOUR - 7 * HOUR)));
    assert!(no(&h, "bring.set", json!({ "id": id, "zone": 2000 })).contains("14 hours"));
    // bars of four hours, written on a clock seven hours ahead
    let far = "entry_time,exit_time,entry_price,exit_price,size\n2026-12-01 03:00,2026-12-01 11:00,100,102,2\n2026-12-02 07:00,2026-12-02 19:00,102,101,2\n";
    let v = ok(&h, "bring.read", json!({ "name": "far.csv", "text": far }));
    assert_eq!(v["step"].as_i64(), Some(HOUR));
    assert_eq!(ok(&h, "bring.set", json!({ "id": v["id"], "zone": 420 }))["step"].as_i64(), Some(4 * HOUR));
    ok(&h, "bring.remove", json!({ "id": v["id"] }));
    // never a path
    for bad in ["../settings", "a/b", "", "x.list"] { assert!(no(&h, "bring.view", json!({ "id": bad })).contains("no such list") || bad.is_empty()); }
    // the list, and gone for good
    assert_eq!(ok(&h, "bring.list", json!({}))["lists"].as_array().unwrap().len(), 1);
    assert_eq!(ok(&h, "bring.remove", json!({ "id": id }))["lists"], json!([]));
    assert_eq!(std::fs::read_dir(root.join("brought")).unwrap().count(), 0);
    // too much is said, and nothing of it is kept
    let long = format!("{}{}", CSV.lines().next().unwrap(), "\n2026-12-01 01:00,2026-12-01 03:00,100,102,2,long,0.2".repeat(MOST_ROWS + 1));
    assert!(no(&h, "bring.read", json!({ "name": "long.csv", "text": long })).contains("20001 trades"));
    assert!(no(&h, "bring.read", json!({ "name": "x.csv", "text": "hello\nworld" })).contains("The first line is \"hello\""));
    assert_eq!(std::fs::read_dir(root.join("brought")).unwrap().count(), 0);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn prices_are_shown_beside_the_test_and_dropped_when_the_market_changes() {
    let (h, root) = host("show");
    let id = ok(&h, "bring.read", json!({ "name": "SOL.csv", "text": CSV }))["id"].as_str().unwrap().to_string();
    let mut x: Head = h.read(&head_file(&id)).unwrap();
    assert_eq!((x.okx.as_deref(), x.okx_by.as_deref()), (Some("SOL-USDT-SWAP"), Some("name")));
    x.got = vec![Got { i: 0, net: 3.5, delay: -0.1, stop: 0.0, book: -0.2, entry: 100.1, exit: 101.9, t_exit: T0, second: 0.003, full: false, made_by: "0.1.5".into() }];
    x.none = vec![(1, "No book for that day".into())];
    save(&h, &x).unwrap();
    let r = ok(&h, "bring.view", json!({ "id": id }))["result"].clone();
    assert_eq!((r["priced"].as_u64(), r["none"].as_u64(), r["left"].as_u64(), r["about"].as_u64()), (Some(1), Some(1), Some(0), Some(1)));
    assert!((r["mine"].as_f64().unwrap() - 3.8).abs() < 1e-9 && (r["kept"].as_f64().unwrap() - 3.5 / 3.8).abs() < 1e-9);
    assert_eq!(r["made_by"], json!(["0.1.5"]));
    // a trade without a book has a reason and no figure
    assert_eq!((r["rows"][1]["none"].as_str(), r["rows"][1].get("true")), (Some("No book for that day"), None));
    // and an order the book could not hold, or a hole in it, is no day without a book
    for (e, want) in [(FillError::Thin, (1, 0)), (FillError::Turn, (1, 0)), (FillError::Gap, (0, 1)), (FillError::Outside, (0, 1)), (FillError::NoBook, (0, 1)), (FillError::Crossed, (0, 1))] {
        x.none = vec![(1, sentence(Unpriced::Failed(e, 0.0)))];
        save(&h, &x).unwrap();
        let r = ok(&h, "bring.view", json!({ "id": id }))["result"].clone();
        assert_eq!((r["thin"].as_u64(), r["gap"].as_u64()), (Some(want.0), Some(want.1)), "{r}");
    }
    assert!(ok(&h, "bring.set", json!({ "id": id, "okx": "BTC-USDT-SWAP" }))["result"].is_null());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_share_kept_is_of_a_profit_that_can_be_compared() {
    let (h, root) = host("fits");
    // one bitcoin, 60,000 to 60,600, and a real fill that leaves $540 of it: the file's profit before its charge, after it, and neither
    let show = |rows: &str, net: f64| {
        let id = ok(&h, "bring.read", json!({ "name": "BTC.csv", "text": format!("entry_time,exit_time,entry_price,exit_price,size,side,commission,profit\n2026-12-01 01:00,2026-12-01 03:00,60000,60600,1,long,{rows}\n") }))["id"].as_str().unwrap().to_string();
        let mut x: Head = h.read(&head_file(&id)).unwrap();
        x.got = vec![Got { i: 0, net, delay: 0.0, stop: 0.0, book: 0.0, entry: 60_000.0, exit: 60_600.0, t_exit: T0, second: 0.0, full: true, made_by: "0.1.8".into() }];
        save(&h, &x).unwrap();
        (ok(&h, "bring.view", json!({ "id": id })), x)
    };
    let (v, _) = show("-60,600", 540.0);
    assert_eq!((v["result"]["mine"].as_f64(), v["result"]["kept"].as_f64(), v["note"].as_str(), v["unfit"].is_null()), (Some(540.0), Some(1.0), Some("The profit in the file is before its fees, so they are taken off."), true), "{v}");
    let (v, mut x) = show("60,540", 540.0);
    assert_eq!((v["result"]["mine"].as_f64(), v["result"]["kept"].as_f64(), v["note"].is_null(), v["unfit"].is_null()), (Some(540.0), Some(1.0), true, true), "{v}");
    // neither: the figure stands, no share of it does, and the reason is given
    let (v, _) = show("60,400", 540.0);
    assert!(v["result"]["net"] == 540.0 && v["result"]["kept"].is_null() && v["unfit"].as_str().unwrap().contains("neither before its fees nor after them"), "{v}");
    // a profit a hundred times what the size makes of the move
    let (v, _) = show("0,60000", 540.0);
    assert!(v["result"]["kept"].is_null() && v["unfit"] == "The sizes in this file do not look like coins: $60,000 of profit in the file, $600 by its sizes.", "{v}");
    // a list an older version kept with the charge as money received: seen when it is opened
    let mut l: List = h.read(&list_file(&x.id)).unwrap();
    (l.markets[0].trades[0].fee, l.markets[0].trades[0].net, x.fee) = (-60.0, 600.0, Some(-60.0 / 120_600.0));
    h.write(&list_file(&x.id), &l).unwrap();
    save(&h, &x).unwrap();
    let v = ok(&h, "bring.view", json!({ "id": x.id }));
    assert!(v["result"]["kept"].is_null() && v["unfit"].is_string(), "{v}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_list_says_if_it_has_funding() {
    let (h, root) = host("funded");
    let funded = |head: &str, cell: &str| ok(&h, "bring.read", json!({ "name": "SOL.csv", "text": format!("entry_time,exit_time,entry_price,exit_price,size,side{head}\n2026-12-01 01:00,2026-12-01 03:00,100,102,2,long{cell}\n") }))["funded"].as_bool();
    assert_eq!((funded("", ""), funded(",funding", ",0.1"), funded(",funding", ",0")), (Some(false), Some(true), Some(false)));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_list_without_fees_whose_profits_are_not_its_prices_has_no_share_kept() {
    let (h, root) = host("apart");
    // two trades of $4 and -$2 by their prices, no fee in the file: profits that are the prices, then ones something was taken off
    for (pnl, apart) in [([4.0, -2.0], false), ([4.004, -2.004], false), ([3.8, -2.2], true), ([4.0, -2.5], true)] {
        let text = format!("entry_time,exit_time,entry_price,exit_price,size,side,pnl\n2026-12-01 01:00,2026-12-01 03:00,100,102,2,long,{}\n2026-12-02 01:00,2026-12-02 03:00,102,101,2,long,{}\n", pnl[0], pnl[1]);
        let id = ok(&h, "bring.read", json!({ "name": "SOL.csv", "text": text }))["id"].as_str().unwrap().to_string();
        let mut x: Head = h.read(&head_file(&id)).unwrap();
        x.got = vec![Got { i: 0, net: 3.5, delay: -0.1, stop: 0.0, book: -0.4, entry: 100.1, exit: 101.9, t_exit: T0, second: 0.0, full: true, made_by: "0.1.8".into() }];
        save(&h, &x).unwrap();
        let v = ok(&h, "bring.view", json!({ "id": id }));
        // the figure stays, and is not measured against the file's
        assert_eq!((v["fee"].is_null(), v["unfit"].is_string(), v["result"]["net"].as_f64(), v["result"]["kept"].is_null()), (true, apart, Some(3.5), apart), "{pnl:?} {v}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

fn found(venue: &str, at_close: bool) -> Reading { Reading { venue: venue.into(), unit: 0.01, zone: 0, step: HOUR, at_close } }
/// 23 made-up hours of one coin.
fn hours() -> Vec<Bar> { (0..23).map(|i| { let o = 61.0 + (i % 5) as f64 * 0.31; Bar { t: T0 + i * HOUR, o, h: o + 0.47, l: o - 0.44, c: o + 0.13, v: 1.0 } }).collect() }
/// Trades of three hours: the bar, how far from its open the entry was, how far from the open three bars on the exit was.
fn list(bars: &[Bar], v: &[(usize, f64, f64)]) -> String {
    v.iter().fold("entry_time,exit_time,entry_price,exit_price,size\n".to_string(), |s, (i, a, b)|
        s + &format!("2026-12-01 {i:02}:00,2026-12-01 {:02}:00,{:.3},{:.3},10\n", i + 3, bars[*i].o + a, bars[i + 3].o + b))
}
/// The list judged with its venue known, and what `laid` then makes of its trades.
fn judged(h: &Arc<Host>, v: &[(usize, f64, f64)], source: Found, slip: Option<bool>) -> (Vec<usize>, Head, Vec<Trade>) { judged_on(h, &hours(), v, source, slip) }
fn judged_on(h: &Arc<Host>, bars: &[Bar], v: &[(usize, f64, f64)], source: Found, slip: Option<bool>) -> (Vec<usize>, Head, Vec<Trade>) {
    let id = ok(h, "bring.read", json!({ "name": "SOL.csv", "text": list(bars, v) }))["id"].as_str().unwrap().to_string();
    let mut x: Head = h.read(&head_file(&id)).unwrap();
    (x.source, x.slip, x.step) = (Some(source), slip, Some(HOUR));
    let l = lot(h, &x).unwrap();
    let named: Vec<Trade> = l.trades.iter().map(|t| t.laid(0, 1.0)).collect();
    let good = judge(&mut x, &(0..v.len()).collect::<Vec<_>>(), &named, bars, HOUR, named.iter().map(|t| t.t_out).max().unwrap(), named.iter().any(|t| t.why != "Close"));
    loosen(&mut x, &named, &good, bars, HOUR);
    let t = laid(&x, &l);
    (good, x, t)
}

#[test]
fn only_an_order_with_exactly_its_bars_price_has_a_moment() {
    let (h, root) = host("inside");
    let mut day: Vec<(usize, f64, f64)> = (0..12).map(|i| (i, 0.0, 0.0)).collect();
    // one step from the open; at a price its bar never had; then exits without a reason: below the open, above it, above it
    // again, and at a price no bar had
    day.extend([(13, 0.01, 0.0), (14, 2.0, 0.0), (15, 0.0, -0.01), (16, 0.0, 0.3), (17, 0.0, 0.2), (18, 0.0, 3.0), (19, 0.0, 0.0)]);
    let (good, mut x, t) = judged(&h, &day, Found::Yes(found("binance", false)), None);
    assert_eq!((good.len(), &good[12..]), (16, &[14, 15, 16, 18][..]));
    assert_eq!(good.iter().map(|i| (t[*i].why.as_str(), (t[*i].t_out - t[*i].t_in) / HOUR)).collect::<Vec<_>>()[11..], [("Close", 3), ("Stop", 3), ("Take", 3), ("Take", 3), ("Close", 3)]);
    x.got = good.iter().map(|i| Got { i: *i, net: 1.0, delay: 0.0, stop: 0.0, book: -0.5, entry: 61.0, exit: 61.0, t_exit: T0, second: 0.0, full: true, made_by: "0.1.6".into() }).collect();
    // three of the priced ones did not fill after all
    x.got.truncate(13);
    x.none.extend([(15, sentence(Unpriced::Failed(FillError::Untouched, 0.0))), (16, sentence(Unpriced::Failed(FillError::Unfilled, 0.0))), (18, sentence(Unpriced::Failed(FillError::Part, 0.437)))]);
    save(&h, &x).unwrap();
    let v = ok(&h, "bring.view", json!({ "id": x.id }));
    let r = &v["result"];
    assert_eq!(["priced", "none", "inside", "never", "no_bar", "untouched", "unfilled", "part", "left"].map(|k| r[k].as_u64().unwrap()), [13, 6, 1, 2, 0, 1, 1, 1, 0]);
    assert_eq!((r["rows"][18]["none"].as_str(), v["source"]["venue"].as_str(), v["shut"].is_null()), (Some("44% filled, no more"), Some("Binance"), true));
    // the test's own sum is of the priced trades only, and what it booked on the unfilled ones stands apart
    let l = lot(&h, &x).unwrap();
    let sum = |v: &[usize]| v.iter().map(|i| l.trades[*i].net).sum::<f64>();
    assert!((r["mine"].as_f64().unwrap() - sum(&good[..13])).abs() < 1e-9 && (r["short"].as_f64().unwrap() - sum(&[15, 16, 18])).abs() < 1e-9 && r["net"] == 13.0 && r["book"] == -6.5, "{r}");
    // a bar its venue has no candle of says nothing about the moment
    let mut y = Head { step: Some(HOUR), scale: 1.0, source: Some(Found::Yes(found("okx", false))), ..Head::default() };
    assert_eq!((judge(&mut y, &[8], &[l.trades[8].laid(0, 1.0)], &hours()[..10], HOUR, 0, false), y.none), (vec![], vec![(8, NO_BAR.to_string())]));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_exit_at_the_close_is_a_level_by_chance_or_the_tests_own_way() {
    let (h, root) = host("closes");
    let how = |v: &[(usize, f64, f64)]| judged(&h, v, Found::Yes(found("binance", false)), None).2.iter().map(|t| (t.why.clone(), (t.t_out - t.t_in) / HOUR)).collect::<Vec<_>>();
    let (at_open, at_close) = (("Close".to_string(), 3), ("Close".to_string(), 4));
    // half of the exits at the close: the test sells there
    let v: Vec<(usize, f64, f64)> = (0..12).map(|i| (i, 0.0, if i % 2 == 0 { 0.13 } else { 0.0 })).collect();
    assert!(how(&v).iter().enumerate().all(|(i, t)| *t == if i % 2 == 0 { at_close.clone() } else { at_open.clone() }));
    // one: not known, unless it is where the list ends
    let mut v: Vec<(usize, f64, f64)> = (0..12).map(|i| (i, 0.0, 0.0)).collect();
    v[5].2 = 0.13;
    assert_eq!(judged(&h, &v, Found::Yes(found("binance", false)), None).1.none, [(5, MAYBE.to_string())]);
    (v[5].2, v[11].2) = (0.0, 0.13);
    assert_eq!(how(&v)[11], at_close);
    // the same one with reasons in the file: neither a stop nor a take, so the test sold there. A blank one is no stop either
    // where others have a reason, and a stop at the close is a stop
    let mut w = v[..11].to_vec();
    w[5].2 = 0.13;
    for (why, kept, hours_on) in [("exit_signal", "exit_signal", 4), ("", "Close", 4), ("stop_loss", "Stop", 3)] {
        let text: String = list(&hours(), &w).lines().enumerate().map(|(i, l)| format!("{l},{}\n", match i { 0 => "reason", 6 => why, _ => "exit_signal" })).collect();
        let id = ok(&h, "bring.read", json!({ "name": "SOL.csv", "text": text }))["id"].as_str().unwrap().to_string();
        let mut x: Head = h.read(&head_file(&id)).unwrap();
        (x.source, x.step) = (Some(Found::Yes(found("binance", false))), Some(HOUR));
        let l = lot(&h, &x).unwrap();
        let named: Vec<Trade> = l.trades.iter().map(|t| t.laid(0, 1.0)).collect();
        judge(&mut x, &(0..11).collect::<Vec<_>>(), &named, &hours(), HOUR, named[10].t_out, true);
        let t = laid(&x, &l);
        assert_eq!((t[5].why.as_str(), (t[5].t_out - t[5].t_in) / HOUR), (kept, hours_on));
    }
    // 18 levels on a coin with 13 prices a bar: one or four at the close are chance, nine are not
    let e = NEAR * 18.0 / 13.0;
    assert!(chance(0, e) == 1.0 && chance(1, e) > 0.7 && chance(4, e) > 0.04 && chance(9, e) < 0.001 && chance(2, 0.02) < 0.001);
    // one position closed in six parts is one exit at the close, not six
    // on a coin with six prices a bar, all of them new to the trade, one at the close is a take
    let few: Vec<Bar> = (0..23).map(|i| { let o = 61.0 + i as f64 * 0.05; Bar { t: T0 + i * HOUR, o, h: o + 0.03, l: o - 0.02, c: o + 0.02, v: 1.0 } }).collect();
    let six: Vec<(usize, f64, f64)> = (0..12).map(|i| if i < 6 { (4, 0.0, 0.02) } else { (i, 0.0, 0.0) }).collect();
    let (good, mut x, t) = judged_on(&h, &few, &six, Found::Yes(found("binance", false)), None);
    assert!(good.len() == 12 && x.none.is_empty() && t[..6].iter().all(|t| t.why == "Take" && t.t_out - t.t_in == 3 * HOUR));
    // the page says that a price told it, and not in a list that only sells at the open
    let said = |x: &mut Head| { x.got = vec![Got { i: 0, net: 1.0, delay: 0.0, stop: 0.0, book: 0.0, entry: 61.0, exit: 61.0, t_exit: T0, second: 0.0, full: true, made_by: "0.1.6".into() }]; save(&h, x).unwrap(); ok(&h, "bring.view", json!({ "id": x.id }))["result"]["by_price"].clone() };
    assert_eq!(said(&mut x), json!(true));
    let mut x = judged_on(&h, &few, &(0..12).map(|i| (i, 0.0, 0.0)).collect::<Vec<_>>(), Found::Yes(found("binance", false)), None).1;
    assert_eq!(said(&mut x), json!(false));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_list_at_the_close_and_a_report_of_ours() {
    let (h, root) = host("close");
    // entries at the close, and exits at the close, below the open and at the open
    let (good, _, t) = judged(&h, &[(0, 0.13, 0.13), (4, 0.13, -0.2), (8, 0.13, 0.0), (12, 0.0, 0.13)], Found::Yes(found("okx", true)), None);
    assert_eq!(good, [0, 1, 2]);
    assert_eq!(t[..3].iter().map(|t| (t.why.as_str(), (t.t_in - T0) / HOUR, (t.t_out - T0) / HOUR)).collect::<Vec<_>>(), [("Close", 1, 4), ("Stop", 5, 7), ("Close", 9, 11)]);
    // in a report of ours every order is at an open: no venue is looked for, and the end of the test is its last bar's close
    let bars = hours();
    let rows = (0..8).map(|i| format!("2026-12-01 {i:02}:00,2026-12-01 {:02}:00,Buy,10,{:.3},{:.3},{},0,0,0,0\n", i + 3, bars[i].o + 0.1, bars[i + 3].o, if i == 7 { "End" } else { "Close" })).collect::<String>();
    let ours = format!("Bot,Breakout\n\nOpened (UTC),Closed (UTC),Side,Size,Entry,Exit,Exit reason,Before costs,Fee,Funding,Profit\n{rows}");
    let id = ok(&h, "bring.read", json!({ "name": "SOL.csv", "text": ours }))["id"].as_str().unwrap().to_string();
    let mut x: Head = h.read(&head_file(&id)).unwrap();
    let l = lot(&h, &x).unwrap();
    let named: Vec<Trade> = l.trades.iter().map(|t| t.laid(0, 1.0)).collect();
    assert_eq!((judge(&mut x, &(0..8).collect::<Vec<_>>(), &named, &bars, HOUR, 0, true).len(), x.none.len(), x.zoned, shut(&h, &x)), (8, 0, true, None));
    let t = laid(&x, &l);
    assert_eq!((t[6].t_out - named[6].t_out, t[7].t_out - named[7].t_out), (0, HOUR));
    // and the check gives it no second bar more
    assert_eq!((to_price(&x, &l)[7].t_out, to_price(&x, &l)[7].why.as_str()), (t[7].t_out, "Close"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_word_of_an_exit_decides_and_one_not_known_is_said() {
    let (h, root) = host("words");
    let bars = hours();
    // every trade enters at an open and leaves three bars later, long: at the open, at the close (0.13 above it), under the open, above it
    let of = |rows: &[(&str, f64)]| {
        let text = rows.iter().enumerate().map(|(i, (why, d))| format!("2026-12-01 {i:02}:00,2026-12-01 {:02}:00,Buy,10,{:.3},{:.3},{why}\n", i + 3, bars[i].o, bars[i + 3].o + d)).collect::<String>();
        let id = ok(&h, "bring.read", json!({ "name": "SOL.csv", "text": format!("entry_time,exit_time,side,size,entry_price,exit_price,reason\n{text}") }))["id"].as_str().unwrap().to_string();
        let mut x: Head = h.read(&head_file(&id)).unwrap();
        (x.source, x.step) = (Some(Found::Yes(found("binance", false))), Some(HOUR));
        let l = lot(&h, &x).unwrap();
        let named: Vec<Trade> = l.trades.iter().map(|t| t.laid(0, 1.0)).collect();
        let good = judge(&mut x, &(0..rows.len()).collect::<Vec<_>>(), &named, &bars, HOUR, 0, true);
        let t = to_price(&x, &l);
        let how = (0..rows.len()).map(|i| match x.none.iter().find(|n| n.0 == i) { Some(n) => n.1.clone(), None => format!("{} {}", t[i].why, (t[i].t_out - t[i].t_in) / HOUR) }).collect::<Vec<_>>();
        assert_eq!(good.len() + x.none.len(), rows.len());
        (how, x)
    };
    // a stop at its bar's close is a stop in its bar, whatever the tester calls it: never a sale at the bar's end
    let (how, _) = of(&[("sl", -0.13), ("[sl 61.18]", -0.2), ("SL hit", -0.2), ("StopLoss", -0.2), ("trailing_stop_loss", -0.2), ("tp1", 0.13), ("t/p", 0.3), ("so: 49.9%", -0.2)]);
    assert_eq!(how, ["Stop 3", "Stop 3", "Stop 3", "Stop 3", "Stop 3", "Take 3", "Take 3", "Liquidated 3"]);
    // both in one word: the price says which, at the close too
    let (how, _) = of(&[("TP/SL", 0.13), ("TP/SL", -0.2), ("TP/SL", 0.0), ("exit", 0.0), ("exit", 0.13), ("close at stop", 0.13), ("exit", 0.2), ("sl", 0.2)]);
    assert_eq!(how, ["Take 3", "Stop 3", "TP/SL 3", "exit 3", "exit 4", "close at stop 4", CLOSED, MOVED]);
    // not known: an order where this test's own orders fill, and nothing elsewhere
    let (how, mut x) = of(&[("XL", 0.0), ("XL", 0.13), ("XL", -0.2), ("XL", 0.2), ("my rule", 0.2), ("XL", 3.0), ("exit", 0.0), ("exit", 0.0)]);
    assert_eq!(how, ["XL 3", WORD, WORD, WORD, WORD, NEVER, "exit 3", "exit 3"]);
    x.got = vec![Got { i: 0, net: 1.0, delay: 0.0, stop: 0.0, book: 0.0, entry: 61.0, exit: 61.0, t_exit: T0, second: 0.0, full: true, made_by: "0.1.6".into() }];
    save(&h, &x).unwrap();
    let r = ok(&h, "bring.view", json!({ "id": x.id }))["result"].clone();
    assert_eq!((r["unknown"].as_u64(), &r["words"], r["closed"].as_u64(), r["moved"].as_u64()), (Some(4), &json!([["XL", 3], ["my rule", 1]]), Some(0), Some(0)));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_price_the_trade_had_been_beyond_was_no_waiting_level() {
    let (h, root) = host("beyond");
    // thirteen prices a bar, each bar five higher than the last. At +0.04 nobody had been: a take. At the close, 0.02 under
    // the open, the bars before had been lower: a stop waiting there would have filled in them
    let bars: Vec<Bar> = (0..23).map(|i| { let o = 61.0 + i as f64 * 0.05; Bar { t: T0 + i * HOUR, o, h: o + 0.06, l: o - 0.06, c: o - 0.02, v: 1.0 } }).collect();
    let run = |at_close: &[usize], moved: &[usize]| {
        let v: Vec<(usize, f64, f64)> = (0..19).map(|i| (i, 0.0, if at_close.contains(&i) { -0.02 } else if moved.contains(&i) { -0.03 } else { 0.04 })).collect();
        let (good, x, t) = judged_on(&h, &bars, &v, Found::Yes(found("binance", false)), None);
        (good, x.none, t.iter().map(|t| (t.t_out - t.t_in) / HOUR).collect::<Vec<_>>())
    };
    // six of eighteen at the close could be chance; six of the six it had been beyond are not. They were sold there
    let six = [1, 4, 7, 10, 13, 16];
    assert!(chance(6, 18.0 * NEAR / 13.0) > 0.01);
    let (good, none, hours_on) = run(&six, &[]);
    assert!(good.len() == 19 && none.is_empty() && hours_on.iter().enumerate().all(|(i, n)| *n == if six.contains(&i) { 4 } else { 3 }));
    // two are too few to say so, and no price is guessed for them: the takes keep theirs
    let (good, none, _) = run(&[4, 10], &[]);
    assert_eq!((good.len(), none), (17, vec![(4, MAYBE.to_string()), (10, MAYBE.to_string())]));
    // a stop that follows the price leaves at prices it had been beyond, and now and then at a close: only that one is open
    let (good, none, _) = run(&[4], &[1, 2, 5, 6, 7, 8, 10, 11, 13, 14]);
    assert_eq!((good.len(), none), (18, vec![(4, MAYBE.to_string())]));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_exit_at_its_bars_open_and_close_is_read_from_the_others() {
    let (h, root) = host("ties");
    // bars whose exits are named here close where they open
    let run = |v: &[(usize, f64, f64)], tied: &[usize], why: &str, last: bool| {
        let mut bars = hours();
        for i in tied { bars[i + 3].c = bars[i + 3].o; }
        let text: String = list(&bars, v).lines().enumerate().map(|(i, l)| if why.is_empty() { format!("{l}\n") } else { format!("{l},{}\n", if i == 0 { "reason" } else { why }) }).collect();
        let id = ok(&h, "bring.read", json!({ "name": "SOL.csv", "text": text }))["id"].as_str().unwrap().to_string();
        let mut x: Head = h.read(&head_file(&id)).unwrap();
        (x.source, x.step) = (Some(Found::Yes(found("binance", false))), Some(HOUR));
        let l = lot(&h, &x).unwrap();
        let named: Vec<Trade> = l.trades.iter().map(|t| t.laid(0, 1.0)).collect();
        let ends = if last { named.iter().map(|t| t.t_out).max().unwrap() } else { i64::MAX };
        let good = judge(&mut x, &(0..v.len()).collect::<Vec<_>>(), &named, &bars, HOUR, ends, !why.is_empty());
        let t = to_price(&x, &l);
        let how = (0..v.len()).map(|i| match x.none.iter().find(|n| n.0 == i) { Some(n) => { assert!(!good.contains(&i)); n.1.clone() }, None => { assert!(good.contains(&i)); format!("{}", (t[i].t_out - t[i].t_in) / HOUR) } }).collect::<Vec<_>>();
        (how, x)
    };
    // `n` trades with every exit `d` from its bar's open, but for the bars that are tied
    let all = |n: usize, d: f64, tied: &[usize]| (0..n).map(|i| (i, 0.0, if tied.contains(&i) { 0.0 } else { d })).collect::<Vec<_>>();
    for why in ["", "exit"] {
        // a list that sells at the close: 4 hours on, the end of the bar
        assert_eq!(run(&all(12, 0.13, &[2, 7]), &[2, 7], why, true).0, ["4"; 12], "{why}");
        // one that sells at the open: 3 hours on
        assert_eq!(run(&all(12, 0.0, &[2, 7]), &[2, 7], why, true).0, ["3"; 12], "{why}");
        // where that list ends the test may have closed it: not known
        let (how, _) = run(&all(12, 0.0, &[11]), &[11], why, true);
        assert!(how[..11].iter().all(|h| h == "3") && how[11] == BOTH, "{why}: {how:?}");
        // both kinds in one list, and a list that shows neither
        let mixed: Vec<(usize, f64, f64)> = (0..12).map(|i| (i, 0.0, if i % 2 == 0 && i != 4 { 0.13 } else { 0.0 })).collect();
        assert_eq!(run(&mixed, &[4], why, false).0[4], BOTH, "{why}");
        assert_eq!(run(&all(1, 0.0, &[0]), &[0], why, false).0, [BOTH], "{why}");
    }
    // it is said and counted
    let (_, mut x) = run(&all(12, 0.0, &[11]), &[11], "", true);
    x.got = vec![Got { i: 0, net: 1.0, delay: 0.0, stop: 0.0, book: 0.0, entry: 61.0, exit: 61.0, t_exit: T0, second: 0.0, full: true, made_by: "0.1.6".into() }];
    save(&h, &x).unwrap();
    assert_eq!(ok(&h, "bring.view", json!({ "id": x.id }))["result"]["both"], 1);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_distance_every_entry_has_is_asked_about() {
    let (h, root) = host("slip");
    let off = Found::Off(found("binance", false), Slip::Steps(2));
    // each entry two steps up, an exit two steps down, a stop two steps past its level
    let day = [(0, 0.02, -0.02), (4, 0.02, -0.02), (8, 0.02, -0.2), (12, 0.03, -0.02)];
    let (good, x, _) = judged(&h, &day, off.clone(), None);
    assert_eq!(good, Vec::<usize>::new(), "not taken off before the person says so");
    let mut x = Head { none: vec![], ..x };
    save(&h, &x).unwrap();
    let v = ok(&h, "bring.view", json!({ "id": x.id }));
    assert_eq!((v["asks"]["steps"].as_i64(), v["shut"].is_null(), v["slip"].is_null()), (Some(2), true, true));
    // no: they were orders inside their bars
    let v = ok(&h, "bring.set", json!({ "id": x.id, "slip": false }));
    assert!(v["asks"].is_null() && v["shut"].as_str().unwrap().contains("inside their bars"), "{v}");
    let v = ok(&h, "bring.set", json!({ "id": x.id, "slip": true }));
    assert!(v["asks"].is_null() && v["shut"].is_null(), "{v}");
    // yes: the entries are at the open, and the stop waits at its own level
    let (good, y, t) = judged(&h, &day, off, Some(true));
    assert_eq!((good, y.slip_out), (vec![0, 1, 2], Some(true)));
    assert!(t[2].why == "Stop" && (t[2].out - (hours()[11].o - 0.18)).abs() < 1e-9, "{:?}", t[2]);
    // another clock is another question
    x = h.read(&head_file(&x.id)).unwrap();
    ok(&h, "bring.set", json!({ "id": x.id, "zone": 60 }));
    let x: Head = h.read(&head_file(&x.id)).unwrap();
    assert_eq!((x.source, x.slip), (None, None));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_exit_nobody_knows_is_a_doubt_for_the_orders_of_its_moment() {
    let (h, root) = host("doubt");
    // the exit of trade 2 lies at the close of the bar that opens at 5:00. Trade 6 enters where that bar ends
    let v: Vec<(usize, f64, f64)> = (0..12).map(|i| (i, 0.0, if i == 2 { 0.13 } else { 0.0 })).collect();
    let (good, x, t) = judged(&h, &v, Found::Yes(found("binance", false)), None);
    assert_eq!((good.contains(&2), &x.unsure[..]), (false, &[(2, T0 + 6 * HOUR)][..]));
    // it sells there: a long that opens then buys and has no doubt, a short that opens does, and so has a long that closes
    let short = Trade { side: -1, ..t[6].clone() };
    let mut all = t.clone();
    assert_eq!(doubts(&x.unsure, &all, &[6, 3, 4]), [[0.0, 0.0], [0.0, 10.0], [0.0, 0.0]]);
    all[6] = short;
    assert_eq!(doubts(&x.unsure, &all, &[6]), [[10.0, 0.0]]);
    // a stop fills when its price is there, not at the end of a bar
    all[3].why = "Stop".into();
    assert_eq!(doubts(&x.unsure, &all, &[3]), [[0.0, 0.0]]);
    // nor was it at the open of its bar: a short that opens there, trade 5, goes behind nobody. Trade 1 left at an open for sure
    for i in [4, 5] { all[i] = Trade { side: -1, ..t[i].clone() }; }
    let ahead = |x: &Head| [4, 5].map(|i| truefill_fill::orders(&in_line(x, &all))[i][0].ahead);
    assert_eq!((&x.loose[..], ahead(&x), ahead(&Head::default())), (&[2][..], [10.0, 0.0], [10.0, 10.0]));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_row_without_a_price_stands_in_line_only_where_its_exit_is_known() {
    let (h, root) = host("loose");
    // entries one step off the open have no price. Their exits: at the open, at a level, at the close, at a price no bar had
    let mut v: Vec<(usize, f64, f64)> = (0..12).map(|i| (i, 0.0, 0.0)).collect();
    v.extend([(13, 0.01, 0.0), (14, 0.01, 0.05), (15, 0.01, 0.13), (16, 0.01, 3.0)]);
    let (good, mut x, t) = judged(&h, &v, Found::Yes(found("binance", false)), None);
    let at = |i: usize| t[i].t_out;
    assert_eq!((good.len(), &x.loose[..]), (12, &[13, 14, 15][..]));
    assert_eq!(x.unsure, [(14, at(14) + HOUR), (15, at(15)), (15, at(15) + HOUR)]);
    // a later check that has no candles of that time forgets nothing, and one that prices the row takes it out
    let (l, was) = (t.clone(), (x.loose.clone(), x.unsure.clone()));
    loosen(&mut x, &l, &good, &[], HOUR);
    assert_eq!((x.loose.clone(), x.unsure.clone()), was);
    loosen(&mut x, &l, &(0..16).collect::<Vec<_>>(), &hours(), HOUR);
    assert!(x.loose.is_empty() && x.unsure.is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn what_can_not_be_priced_is_said_in_a_sentence() {
    let (h, root) = host("shut");
    let x = |s: Found| shut(&h, &Head { step: Some(HOUR), source: Some(s), ..Head::default() });
    assert!(x(Found::No).unwrap().contains("Too few entries match") && !x(Found::No).unwrap().contains("clock"));
    // a clock the person or the file named is the only one that was tried
    let clocked = |x: Head| shut(&h, &Head { step: Some(HOUR), source: Some(Found::No), ..x }).unwrap().contains("its times are on another clock");
    assert!(clocked(Head { zone_by: Some("you".into()), ..Head::default() }) && clocked(Head { zoned: true, ..Head::default() }) && !clocked(Head { zone_by: Some("prices".into()), ..Head::default() }));
    assert!(x(Found::Few).unwrap().contains("at least 8 separate entries"));
    assert!(x(Found::Mixed(found("binance", false))).unwrap().contains("The prices are Binance's"));
    assert_eq!((x(Found::Yes(found("okx", false))), shut(&h, &Head::default())), (None, None));
    let known = ["SOLUSDT", "1000PEPEUSDT"].map(String::from);
    let p = |s: &str| on_binance(s, &known).map(|p| (p.symbol, p.coins));
    assert_eq!((p("SOL-USDT-SWAP"), p("PEPE-USDT-SWAP"), p("ATOM-USDT-SWAP")), (Some(("SOLUSDT".into(), 1.0)), Some(("1000PEPEUSDT".into(), 1e3)), None));
    // a version that does not ask Binance: refused before its list of markets is read, OKX as ever, and the sentence names no venue it asked
    h.state::<Asks>().0.store(false, Ordering::Relaxed);
    assert_eq!(place(&h, "binance", "SOL-USDT-SWAP").err().map(|e| e.code), Some(OFF));
    assert_eq!(place(&h, VENUE, "SOL-USDT-SWAP").ok().flatten().map(|p| p.symbol).as_deref(), Some("SOL-USDT-SWAP"));
    assert!(x(Found::No).unwrap().contains("Binance is not available in this version"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn what_is_offered_fits_the_list() {
    let t = |d: i64| Line { side: 1, t_in: T0 + d * DAY + HOUR, t_out: T0 + d * DAY + 2 * HOUR, inp: 100.0, out: 101.0, q: 1.0, why: "Close".into(), fee: 0.0, fund: 0.0, net: 1.0, stop: None, take: None }.laid(0, 1.0);
    let trades: Vec<Trade> = [-200, -60, -40, -10, -3, 0].map(t).to_vec();
    let days = |v: &[i64]| v.iter().map(|d| (T0 + d * DAY, (BookDay { day: T0 + d * DAY, bytes: 10, url: String::new() }, true))).collect::<BTreeMap<_, _>>();
    // no book 200 days back, and the newest day is not out yet: the 28 days are counted from the newest one that is
    let l = Look { days: days(&[-60, -40, -10, -3]), known: 6, odd: 0 };
    let x = Head { step: Some(HOUR), scale: 1.0, got: vec![Got { i: 3, net: 0.0, delay: 0.0, stop: 0.0, book: 0.0, entry: 1.0, exit: 1.0, t_exit: 0, second: 0.0, full: false, made_by: String::new() }], ..Head::default() };
    let v = offers(&x, &trades, &l);
    assert_eq!((v["none"].as_u64(), v["trades"].as_u64()), (Some(2), Some(6)));
    // 90 days would be the whole list: offered once
    let c: Vec<(i64, u64, u64, u64)> = v["choices"].as_array().unwrap().iter().map(|c| (c["days"].as_i64().unwrap(), c["trades"].as_u64().unwrap(), c["left"].as_u64().unwrap(), c["bytes"].as_u64().unwrap())).collect();
    assert_eq!(c, [(28, 2, 1, 10), (0, 4, 3, 30)]);
    assert_eq!(offers(&Head { scale: 1.0, ..Head::default() }, &trades, &Look { days: days(&[]), known: 0, odd: 0 })["choices"], json!([]));
}

#[test]
fn a_thousand_of_a_coin_is_priced_as_the_coin() {
    let t = Line { side: -1, t_in: T0 + HOUR, t_out: T0 + 2 * HOUR, inp: 0.012, out: 0.010, q: 50.0, why: "Close".into(), fee: 0.0, fund: 0.0, net: 0.1, stop: Some(0.013), take: None }.laid(HOUR, 1000.0);
    assert!((t.inp - 0.000_012).abs() < 1e-12 && t.q == 50_000.0 && (t.gross - 0.1).abs() < 1e-9 && t.stop == Some(0.013 / 1000.0) && t.t_in == T0);
}

#[test]
fn a_bar_is_made_of_finer_ones() {
    let f = |step: i64, most: i64| frame(step, most).map(|f| f.0);
    assert_eq!([f(30 * 60_000, DAY), f(2 * HOUR, DAY), f(DAY, DAY), f(3 * 60_000, DAY), f(7 * DAY, DAY), f(DAY, 4 * HOUR), f(6 * HOUR, 4 * HOUR)],
        [Some("15m"), Some("1h"), Some("1d"), Some("1m"), Some("1d"), Some("4h"), Some("1h")]);
    let b = hours();
    assert_eq!(within(&b, HOUR, T0 + 2 * HOUR, 4 * HOUR).map(|v| (v.len(), v[0].t, v[3].t)), Some((4, T0 + 2 * HOUR, T0 + 5 * HOUR)));
    // one is missing at the end, and a moment inside a bar is the start of none
    assert!(within(&b, HOUR, T0 + 21 * HOUR, 4 * HOUR).is_none() && within(&b, HOUR, T0 + 60_000, HOUR).is_none());
}
