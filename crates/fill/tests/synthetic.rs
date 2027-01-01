//! True fill on recordings written by hand, where every answer can be worked out on paper.

use truefill_core::engine::{self, Act, Market, Size, Trade};
use truefill_core::tape::{Book, Event, Walk};
use truefill_fill::{check, check_bars, check_one, click, coverage, market, moments, orders, stage, Bars, Cfg, FillError, Limit};

fn cfg(delay_ms: u64) -> Cfg { Cfg::new(delay_ms, 0.00028) }

/// The book after every event stamped at or before `at`, walked by hand.
fn hand(events: &[Event], at: i64, side: i8, coins: f64) -> Walk {
    let mut book = Book::default();
    for e in events.iter().filter(|e| e.t() <= at) { book.apply(e); }
    book.walk(side, coins)
}

/// A small recording: a whole book, level changes, and one trade followed at once by the change that shows it.
fn small() -> Vec<Event> {
    vec![
        Event::Book { t: 1_000, bids: vec![(99.0, 2.0), (98.5, 5.0), (98.0, 10.0)], asks: vec![(100.0, 1.0), (100.5, 4.0), (101.0, 10.0)] },
        Event::Level { t: 1_100, side: -1, price: 100.0, size: 3.0 },
        Event::Level { t: 1_200, side: 1, price: 99.5, size: 3.0 },
        Event::Trade { t: 1_300, price: 100.0, size: 1.0, side: 1, hidden: false },
        Event::Level { t: 1_300, side: -1, price: 100.0, size: 2.0 },
        Event::Level { t: 1_500, side: -1, price: 100.0, size: 0.0 },
        Event::Level { t: 1_500, side: -1, price: 100.25, size: 2.0 },
        Event::Level { t: 2_000, side: 1, price: 99.5, size: 0.0 },
        Event::Level { t: 2_400, side: 1, price: 99.25, size: 1.5 },
        Event::Level { t: 3_000, side: -1, price: 100.25, size: 2.5 },
    ]
}

#[test]
fn a_market_order_equals_walking_the_recorded_book_by_hand() {
    let ev = small();
    let mut compared = 0;
    for delay in [0u64, 100, 250, 700] {
        for t in (1_000..=3_000).step_by(50) {
            for side in [1i8, -1] {
                for coins in [0.5, 2.0, 7.5, 100.0] {
                    let at = t + delay as i64;
                    let got = market(&ev, t, side, coins, &cfg(delay));
                    if at > 3_000 { assert_eq!(got, Err(FillError::Outside)); continue; }
                    let (f, w) = (got.unwrap(), hand(&ev, at, side, coins));
                    // Exact: the same bits, not close.
                    assert_eq!(f.avg.to_bits(), w.avg.to_bits(), "average at t {t} delay {delay} side {side} coins {coins}: {} against {}", f.avg, w.avg);
                    assert_eq!((f.levels, f.worst, f.filled, f.left), (w.levels, w.worst, w.filled, w.left), "t {t} delay {delay} side {side} coins {coins}");
                    assert_eq!((f.t, f.t_fill, f.side, f.coins), (t, at, side, coins));
                    compared += 1;
                }
            }
        }
    }
    println!("market order against a hand walk: {compared} orders, all equal bit for bit");
    assert!(compared > 1_000);
}

#[test]
fn delay_moves_the_fill_to_a_later_book() {
    let ev = vec![
        Event::Book { t: 1_000, bids: vec![(99.0, 5.0)], asks: vec![(100.0, 5.0), (100.5, 5.0)] },
        Event::Level { t: 1_200, side: -1, price: 100.0, size: 0.0 },
        Event::Level { t: 2_000, side: 1, price: 99.0, size: 4.0 },
    ];
    let now = market(&ev, 1_100, 1, 1.0, &cfg(0)).unwrap();
    assert_eq!((now.avg, now.t_fill, now.touch, now.mid_before, now.mid_at), (100.0, 1_100, 100.0, 99.5, 99.5));
    // 200 ms later the 100.0 ask is gone: the same order pays 100.5.
    let late = market(&ev, 1_100, 1, 1.0, &cfg(200)).unwrap();
    assert_eq!((late.avg, late.t_fill, late.touch, late.mid_before, late.mid_at), (100.5, 1_300, 100.5, 99.5, 99.75));
    // An event stamped at the very moment the venue acts is already in the book it acts on.
    let edge = market(&ev, 1_100, 1, 1.0, &cfg(100)).unwrap();
    assert_eq!((edge.avg, edge.t_fill), (100.5, 1_200));
    let before = market(&ev, 1_100, 1, 1.0, &cfg(99)).unwrap();
    assert_eq!((before.avg, before.t_fill), (100.0, 1_199));
}

#[test]
fn a_trade_the_book_has_not_shown_yet_is_taken_off_the_level_first() {
    // 0.6 of the 1.0 at 100.0 trades at 1,400. The book message that shows it only comes at 1,600.
    let ev = vec![
        Event::Book { t: 1_000, bids: vec![(99.0, 5.0)], asks: vec![(100.0, 1.0), (100.5, 5.0)] },
        Event::Trade { t: 1_400, price: 100.0, size: 0.6, side: 1, hidden: false },
        Event::Level { t: 1_600, side: -1, price: 100.0, size: 0.4 },
        Event::Level { t: 1_900, side: 1, price: 99.0, size: 4.0 },
    ];
    let between = market(&ev, 1_450, 1, 1.0, &cfg(0)).unwrap();
    let shown = market(&ev, 1_600, 1, 1.0, &cfg(0)).unwrap();
    // The recorded book still says 1.0 at 100.0 at 1,450, but 0.6 of it is gone: the venue fills as it will
    // once the book catches up, and that is worse than a walk of the stale book.
    assert_eq!(hand(&ev, 1_450, 1, 1.0).avg, 100.0);
    assert_eq!((between.avg.to_bits(), between.levels), (shown.avg.to_bits(), 2));
    assert_eq!(shown.avg.to_bits(), hand(&ev, 1_600, 1, 1.0).avg.to_bits());
    assert!(between.avg > 100.0);
}

#[test]
fn orders_outside_the_recording_or_on_a_broken_book_are_refused() {
    let mut ev = small();
    assert_eq!(market(&ev, 999, 1, 1.0, &cfg(0)), Err(FillError::Outside));
    assert_eq!(market(&ev, 3_001, 1, 1.0, &cfg(0)), Err(FillError::Outside));
    assert_eq!(market(&ev, 2_900, 1, 1.0, &cfg(200)), Err(FillError::Outside));
    assert_eq!(market(&ev, 1_500, 0, 1.0, &cfg(0)), Err(FillError::BadOrder));
    assert_eq!(market(&ev, 1_500, 1, 0.0, &cfg(0)), Err(FillError::BadOrder));
    assert_eq!(market(&ev, 1_500, 1, f64::NAN, &cfg(0)), Err(FillError::BadOrder));
    assert_eq!(market(&[], 1_500, 1, 1.0, &cfg(0)), Err(FillError::Outside));
    // Level changes before any whole book can not be priced.
    assert_eq!(market(&ev[1..], 1_500, 1, 1.0, &cfg(0)), Err(FillError::Outside));
    // A bid above the best ask: a crossed book.
    ev.push(Event::Level { t: 3_500, side: 1, price: 100.75, size: 1.0 });
    ev.push(Event::Level { t: 4_000, side: 1, price: 100.75, size: 0.0 });
    assert_eq!(market(&ev, 3_600, 1, 1.0, &cfg(0)), Err(FillError::Crossed));
    assert_eq!(market(&ev, 3_400, 1, 1.0, &cfg(200)), Err(FillError::Crossed));
    assert!(market(&ev, 4_000, 1, 1.0, &cfg(0)).is_ok());
    // No asks at all.
    let one_sided = vec![Event::Book { t: 1_000, bids: vec![(99.0, 1.0)], asks: vec![] }, Event::Level { t: 2_000, side: 1, price: 98.0, size: 1.0 }];
    assert_eq!(market(&one_sided, 1_500, 1, 1.0, &cfg(0)), Err(FillError::NoBook));
    // A hole: nothing for 60 s, then the feed is back with a whole book.
    let mut holed = small();
    holed.push(Event::Book { t: 63_000, bids: vec![(99.0, 2.0)], asks: vec![(100.0, 1.0)] });
    holed.push(Event::Level { t: 63_100, side: 1, price: 99.0, size: 3.0 });
    assert_eq!(market(&holed, 30_000, 1, 1.0, &cfg(0)), Err(FillError::Gap));
    assert_eq!(market(&holed, 2_900, 1, 1.0, &cfg(500)), Err(FillError::Gap));
    assert!(market(&holed, 3_000, 1, 1.0, &cfg(0)).is_ok());
    assert!(market(&holed, 63_000, 1, 1.0, &cfg(0)).is_ok());
    // The caller decides how long a silence is a hole.
    assert!(market(&holed, 30_000, 1, 1.0, &Cfg { gap_ms: 120_000, ..cfg(0) }).is_ok());
    let c = coverage(&holed, 5_000);
    assert_eq!((c.from, c.to, c.events, c.books, c.levels, c.trades), (1_000, 63_100, 12, 2, 9, 1));
    assert_eq!((c.gaps.len(), c.gaps[0].from, c.gaps[0].to, c.covered_ms, c.starts_with_book, c.first_book), (1, 3_000, 63_000, 2_100, true, Some(1_000)));
    assert!(!coverage(&holed[1..], 5_000).starts_with_book);
}

#[test]
fn a_click_is_an_order_in_usd_against_the_price_on_screen() {
    let ev = small();
    // At 1,600 the asks are 2.0 at 100.25, 4.0 at 100.5, 10.0 at 101.0. $401 at 100.25 is 4 coins.
    let c = click(&ev, 1_600, 1, 401.0, &cfg(0)).unwrap();
    let got = (2.0 * 100.25 + 2.0 * 100.5) / 4.0;
    assert_eq!((c.saw, c.coins, c.got, c.levels, c.t_fill, c.left), (100.25, 4.0, got, 2, 1_600, 0.0));
    assert!((c.cost - 4.0 * (got - 100.25)).abs() < 1e-12 && (c.bps - (got / 100.25 - 1.0) * 1e4).abs() < 1e-9);
    assert!((c.filled_usd - 4.0 * got).abs() < 1e-9);
    // A sell loses when it fills below the bid it saw.
    let s = click(&ev, 1_600, -1, 495.0, &cfg(0)).unwrap();
    assert_eq!((s.saw, s.levels), (99.5, 2));
    assert!(s.got < 99.5 && s.cost > 0.0 && s.bps > 0.0);
    // The same order at every 100 ms: the average and the worst moment.
    let m = moments(&ev, 1, 401.0, &cfg(0), 100);
    let each: Vec<(i64, f64)> = (1_000..=3_000).step_by(100).map(|t| (t, click(&ev, t, 1, 401.0, &cfg(0)).unwrap().bps)).collect();
    let worst = each.iter().fold(each[0], |a, x| if x.1 > a.1 { *x } else { a });
    assert_eq!((m.n, m.thin, m.every_ms), (each.len(), 0, 100));
    assert!((m.avg_bps - each.iter().map(|x| x.1).sum::<f64>() / each.len() as f64).abs() < 1e-9);
    assert_eq!((m.worst_bps, m.worst_t), (worst.1, worst.0));
    // An order bigger than the book is counted apart.
    assert_eq!(moments(&ev, 1, 1e7, &cfg(0), 100).thin, each.len());
}

fn trade(side: i8, t_in: i64, t_out: i64, inp: f64, out: f64, q: f64, why: &str) -> Trade {
    let gross = side as f64 * q * (out - inp);
    let fee = 0.00028 * q * (inp + out);
    Trade { side, i: 0, j: 0, t_in, t_out, inp, out, q, why: why.into(), gross, fee, fund: 0.0, net: gross - fee, stop: None, take: None }
}

#[test]
fn a_stop_that_gaps_fills_worse_than_the_stop() {
    // Long 2 coins from 100.0 with a stop at 98.0. At 5,000 the market drops through the stop in one step: a
    // sale prints at 97.0 and the book is around 96.75.
    let ev = vec![
        Event::Book { t: 1_000, bids: vec![(99.75, 5.0), (99.5, 5.0)], asks: vec![(100.0, 5.0), (100.25, 5.0)] },
        Event::Level { t: 3_000, side: 1, price: 99.75, size: 4.0 },
        Event::Trade { t: 5_000, price: 97.0, size: 3.0, side: -1, hidden: false },
        Event::Book { t: 5_000, bids: vec![(96.5, 1.0), (96.25, 5.0)], asks: vec![(97.0, 5.0)] },
        Event::Level { t: 5_200, side: 1, price: 96.5, size: 0.5 },
        Event::Level { t: 6_000, side: 1, price: 96.0, size: 5.0 },
    ];
    let t = trade(1, 1_000, 5_000, 100.0, 98.0, 2.0, "Stop");
    let c = check(&ev, &[t.clone()], 1_000, &cfg(250));
    assert_eq!((c.covered, c.skipped), (1, 0));
    let r = &c.rows[0];
    // The stop is hit at 5,000; the order reaches the venue at 5,250 and sells 0.5 at 96.5 and 1.5 at 96.25.
    let exit = (0.5 * 96.5 + 1.5 * 96.25) / 2.0;
    assert_eq!((r.entry, r.exit, r.t_entry, r.t_exit), (100.0, exit, 1_250, 5_250));
    assert!(r.exit < t.out, "the stop was at {}, the fill at {}", t.out, r.exit);
    assert!((r.stop - 2.0 * (exit - 98.0)).abs() < 1e-9 && r.stop < -3.0);
    // The entry cost nothing against the candle price and nothing moved while it travelled.
    assert_eq!(r.delay, 0.0);
    assert!((r.delay + r.stop + r.book - (r.true_net - r.candles)).abs() < 1e-9);
    println!("stop at {:.2}, filled at {:.4}: {:.2} USD past the stop on 2 coins", t.out, r.exit, r.stop);

    // The book alone does not trigger it: the bids are pulled under the stop, and nobody trades there in its bar.
    let quiet: Vec<Event> = ev.iter().filter(|e| !matches!(e, Event::Trade { .. })).cloned().collect();
    let c = check(&quiet, &[t.clone()], 1_000, &cfg(250));
    assert_eq!((c.covered, c.skips[0].at, c.skips[0].why), (0, "exit", FillError::Untouched));
    assert_eq!(FillError::Untouched.to_string(), "Nobody traded at the order's price in that bar.");
    // A short's stop is above: it is hit when the price rises to it.
    let up = vec![
        Event::Book { t: 1_000, bids: vec![(99.75, 5.0)], asks: vec![(100.0, 5.0), (100.25, 5.0)] },
        Event::Level { t: 2_000, side: 1, price: 99.75, size: 4.0 },
        Event::Trade { t: 3_000, price: 102.0, size: 1.0, side: 1, hidden: false },
        Event::Book { t: 3_000, bids: vec![(102.0, 5.0)], asks: vec![(102.5, 1.0), (103.0, 5.0)] },
        Event::Level { t: 4_000, side: 1, price: 102.0, size: 4.0 },
    ];
    let s = check(&up, &[trade(-1, 1_000, 3_000, 99.75, 101.0, 2.0, "Stop")], 1_000, &cfg(0));
    let r = &s.rows[0];
    assert_eq!((r.entry, r.exit, r.t_exit), (99.75, (102.5 + 103.0) / 2.0, 3_000));
    assert!((r.stop - -2.0 * (r.exit - 101.0)).abs() < 1e-9 && r.stop < 0.0);
    // A stop the recording never shows reached can not be priced.
    let never = check(&ev[..2], &[t], 1_000, &cfg(250));
    assert_eq!((never.covered, never.skipped, never.skips[0].at, never.skips[0].why), (0, 1, "exit", FillError::Outside));
    // Its bar is in the recording to the end and the price stayed above: that is said, and not that something is missing.
    let stay = vec![ev[0].clone(), Event::Level { t: 3_000, side: 1, price: 98.75, size: 4.0 }, Event::Level { t: 5_500, side: 1, price: 98.75, size: 5.0 }];
    let t = trade(1, 1_000, 3_000, 100.0, 90.0, 2.0, "Stop");
    let why = |ev: &[Event], gap_ms: i64| { let c = check(ev, &[t.clone()], 1_000, &Cfg { gap_ms, ..cfg(250) }); (c.covered, c.skips[0].at, c.skips[0].why) };
    assert_eq!(why(&stay, 5_000), (0, "exit", FillError::Untouched));
    // With a silence in it longer than a hole, nobody knows.
    assert_eq!(why(&stay, 2_100), (0, "exit", FillError::Gap));
}

#[test]
fn a_stop_waits_for_a_trade_at_its_level() {
    // Long 2 coins with a stop at 98. The bid is under it at 3,000; the first sale there prints at 5,000, when the bid is at 96.
    let ev = vec![
        Event::Book { t: 1_000, bids: vec![(99.75, 5.0)], asks: vec![(100.0, 5.0)] },
        Event::Book { t: 3_000, bids: vec![(97.75, 5.0)], asks: vec![(98.5, 5.0)] },
        Event::Trade { t: 4_000, price: 98.5, size: 1.0, side: 1, hidden: false },
        Event::Trade { t: 5_000, price: 98.0, size: 1.0, side: -1, hidden: false },
        Event::Book { t: 5_000, bids: vec![(96.0, 5.0)], asks: vec![(97.0, 5.0)] },
        Event::Level { t: 6_500, side: 1, price: 96.0, size: 4.0 },
    ];
    let t = trade(1, 1_000, 2_000, 100.0, 98.0, 2.0, "Stop");
    // with a price limit too wide to bind, every answer below is the same
    let exit = |ev: &[Event], t: &Trade, k: Cfg| { let c = check(ev, &[t.clone()], 4_000, &k); let held = check(ev, &[t.clone()], 4_000, &Cfg { limit: Some(Limit { share: 0.5, mid: false }), ..k }); assert_eq!((&c.rows, &c.skips), (&held.rows, &held.skips)); c.rows.first().map(|r| (r.t_exit, r.exit)).ok_or_else(|| (c.skips[0].at, c.skips[0].why)) };
    assert_eq!(exit(&ev, &t, cfg(0)), Ok((5_000, 96.0)));
    // nobody traded there in its bar
    let quiet: Vec<Event> = ev.iter().filter(|e| !matches!(e, Event::Trade { price, .. } if *price == 98.0)).cloned().collect();
    assert_eq!(exit(&quiet, &t, cfg(0)), Err(("exit", FillError::Untouched)));
    // somebody did, when it was over: a trade of its last moment counts, one of the next bar's first does not
    let late = |at: i64| { let mut e = quiet.clone(); e.insert(4, Event::Trade { t: at, price: 97.9, size: 0.5, side: -1, hidden: false }); e };
    assert_eq!(exit(&late(5_999), &t, cfg(0)).map(|x| x.0), Ok(5_999));
    assert_eq!(exit(&late(6_000), &t, cfg(0)), Err(("exit", FillError::Untouched)));
    // a silence that runs across the end of the bar is a hole in it, one after it is not
    let still = |last: i64| { let mut e = quiet[..4].to_vec(); if last > 5_000 { e.push(Event::Level { t: last, side: 1, price: 96.0, size: 4.0 }); } e.push(Event::Level { t: 12_000, side: 1, price: 96.0, size: 3.0 }); e };
    assert_eq!(exit(&still(5_000), &t, cfg(0)), Err(("exit", FillError::Gap)));
    assert_eq!(exit(&still(5_900), &t, cfg(0)), Err(("exit", FillError::Untouched)));
    // and when the recording ends inside the bar, it has no word
    assert_eq!(exit(&quiet[..3], &t, cfg(0)), Err(("exit", FillError::Outside)));
    // a trade before the position is there sets nothing off, one of the very moment does
    // (a sale printed at 97.9 takes every bid above it: a bid at 97.75 comes back at once, or the stop's own sale meets none)
    let early = |at: i64| { let mut e = ev.clone(); e.insert(1, Event::Trade { t: at, price: 97.9, size: 0.5, side: -1, hidden: false }); e.insert(2, Event::Level { t: at, side: 1, price: 97.75, size: 5.0 }); e };
    assert_eq!(exit(&early(1_100), &t, cfg(200)).map(|x| x.0), Ok(5_200));
    assert_eq!(exit(&early(1_200), &t, cfg(200)).map(|x| x.0), Ok(1_400));
    // opened and stopped in one bar, [1,000, 5,000): the only trade there came before the entry was filled
    assert_eq!(exit(&early(1_100), &Trade { t_out: 1_000, ..t.clone() }, cfg(200)), Err(("exit", FillError::Untouched)));
    // a hole: the book comes back under the stop, so somebody may have traded there, and nobody knows when
    let hole = Cfg { gap_ms: 1_500, ..cfg(0) };
    assert_eq!(exit(&ev, &t, hole), Err(("exit", FillError::Gap)));
}

#[test]
fn a_take_rests_in_the_queue_and_fills_when_trades_reach_it() {
    // Long 1 coin from 100.0, take at 101.0, where 5 coins already rest ahead of ours.
    let mut ev = vec![
        Event::Book { t: 1_000, bids: vec![(99.0, 5.0)], asks: vec![(100.0, 5.0), (101.0, 5.0), (102.0, 5.0)] },
        // 2 coins trade at 101.0: the price is touched, 3 are still ahead of us.
        Event::Trade { t: 2_000, price: 101.0, size: 2.0, side: 1, hidden: false },
        Event::Level { t: 2_000, side: -1, price: 101.0, size: 3.0 },
        // 3.5 more: the 3 ahead go, 0.5 of ours fills.
        Event::Trade { t: 3_000, price: 101.0, size: 3.5, side: 1, hidden: false },
        Event::Level { t: 3_000, side: -1, price: 101.0, size: 0.0 },
        Event::Level { t: 3_500, side: 1, price: 99.0, size: 4.0 },
    ];
    let t = trade(1, 1_000, 3_000, 100.0, 101.0, 1.0, "Take");
    // So far only half is filled: the exit is not in the recording.
    let open = check(&ev, &[t.clone()], 1_000, &cfg(0));
    assert_eq!((open.covered, open.skipped, open.skips[0].why), (0, 1, FillError::Outside));
    // Its bar is over, and half is what it got. With less traded it got nothing, and with no trade there it was never reached.
    let quiet = Event::Level { t: 4_200, side: 1, price: 99.0, size: 5.0 };
    let missed = |n: usize| {
        let ev: Vec<Event> = ev.iter().filter(|e| !matches!(e, Event::Trade { t, .. } if *t as usize > 1_000 * (n + 1))).cloned().chain([quiet.clone()]).collect();
        let c = check(&ev, &[t.clone()], 1_000, &cfg(0));
        (c.skips[0].why, (c.skips[0].filled * 1e6).round() / 1e6)
    };
    assert_eq!((missed(2), missed(0)), ((FillError::Part, 0.5), (FillError::Untouched, 0.0)));
    assert_eq!(missed(1).0, FillError::Unfilled);
    // A trade prints through 101.0: the rest fills, at 101.0 and not at the better price that printed.
    ev.push(Event::Trade { t: 4_000, price: 101.5, size: 1.0, side: 1, hidden: false });
    ev.push(Event::Level { t: 4_500, side: 1, price: 99.0, size: 5.0 });
    // The first moment of the next bar is too late for the bar the test took its profit in, its own last one is not.
    let c = check(&ev, &[t.clone()], 1_000, &cfg(0));
    assert_eq!((c.covered, c.skips[0].why, (c.skips[0].filled * 1e6).round() / 1e6), (0, FillError::Part, 0.5));
    assert_eq!(check(&ev, &[t.clone()], 1_001, &cfg(0)).rows[0].t_exit, 4_000);
    let t = trade(1, 1_000, 4_000, 100.0, 101.0, 1.0, "Take");
    let c = check(&ev, &[t.clone()], 1_000, &cfg(0));
    assert_eq!((c.covered, c.skipped), (1, 0));
    let r = &c.rows[0];
    assert_eq!((r.entry, r.exit, r.t_exit, r.stop, r.delay), (100.0, 101.0, 4_000, 0.0, 0.0));
    assert!((r.delay + r.stop + r.book - (r.true_net - r.candles)).abs() < 1e-9);
    // The same prices as the candle test: nothing lost, nothing won.
    assert!((r.true_net - r.candles).abs() < 1e-9);

    // When the market is already through the take as the order arrives, it fills at once at the better price.
    let through = vec![
        Event::Book { t: 1_000, bids: vec![(99.0, 5.0)], asks: vec![(100.0, 5.0)] },
        Event::Book { t: 1_500, bids: vec![(101.5, 5.0)], asks: vec![(102.0, 5.0)] },
        Event::Level { t: 3_000, side: 1, price: 101.5, size: 4.0 },
    ];
    let c = check(&through, &[t], 1_000, &cfg(1_000));
    let r = &c.rows[0];
    // Entry decided at 1,000 reaches the venue at 2,000 and pays 102.0; the take sent then arrives at 3,000 and
    // sells into the 101.5 bid: better than its 101.0.
    assert_eq!((r.entry, r.exit, r.t_entry, r.t_exit), (102.0, 101.5, 2_000, 3_000));
    assert!(r.exit >= 101.0);
    assert!((r.delay + r.stop + r.book - (r.true_net - r.candles)).abs() < 1e-9);
}

const T0: i64 = 1_700_000_000_000;
const TICK: f64 = 0.01;

/// The mid price in ticks at `ms` into the made-up market: flat, a rise, a fall, a drop in one step, a recovery.
fn mid_ticks(ms: i64) -> i64 {
    let s = ms as f64 / 1000.0;
    let v = if s < 10.0 { 10_000.0 } else if s < 20.0 { 10_000.0 + (s - 10.0) * 4.0 } else if s < 30.5 { 10_040.0 - (s - 20.0) * 5.0 }
        else if s < 31.0 { 9_927.0 } else if s < 45.0 { 9_927.0 + (s - 31.0) * 5.0 } else { 9_997.0 };
    // While it is flat it still ticks up and back now and then, so the recording is never silent.
    v.round() as i64 + if (s < 10.0 || s >= 45.0) && (ms / 50) % 7 == 3 { 1 } else { 0 }
}

/// Eight levels a side around the mid, one tick apart, sizes that vary with the price.
fn book_at(ms: i64) -> (Vec<(i64, f64)>, Vec<(i64, f64)>) {
    let m = mid_ticks(ms);
    let size = |p: i64| 20.0 + ((p * 7919) % 41) as f64;
    ((1..=8).map(|k| (m - k, size(m - k))).collect(), (1..=8).map(|k| (m + k, size(m + k) + 3.0)).collect())
}

/// 62 s of that market as a recording: a whole book, then every 50 ms the levels that changed, with a trade at
/// the old touch whenever the mid moved.
fn made_up() -> Vec<Event> {
    let px = |p: i64| p as f64 * TICK;
    let (b, a) = book_at(0);
    let mut ev = vec![Event::Book { t: T0, bids: b.iter().map(|x| (px(x.0), x.1)).collect(), asks: a.iter().map(|x| (px(x.0), x.1)).collect() }];
    let (mut pb, mut pa) = (b, a);
    for ms in (50..62_000).step_by(50) {
        let (b, a) = book_at(ms);
        let t = T0 + ms;
        let moved = mid_ticks(ms) - mid_ticks(ms - 50);
        if moved > 0 { ev.push(Event::Trade { t, price: px(pa[0].0), size: 0.5, side: 1, hidden: false }); }
        if moved < 0 { ev.push(Event::Trade { t, price: px(pb[0].0), size: 0.5, side: -1, hidden: false }); }
        // A drop of many ticks at once prints near the new price too.
        if moved < -5 { ev.push(Event::Trade { t, price: px(b[0].0 + 1), size: 4.0, side: -1, hidden: false }); }
        for (side, old, new) in [(1i8, &pb, &b), (-1i8, &pa, &a)] {
            for (p, _) in old.iter().filter(|x| !new.iter().any(|y| y.0 == x.0)) { ev.push(Event::Level { t, side, price: px(*p), size: 0.0 }); }
            for (p, s) in new.iter().filter(|x| !old.contains(x)) { ev.push(Event::Level { t, side, price: px(*p), size: *s }); }
        }
        (pb, pa) = (b, a);
    }
    ev
}

/// Four trades from the real bar engine on 1 s bars of that market: a take, a close by the bot, a stop that the
/// drop gaps through, and a position still open at the end.
fn bar_test() -> Vec<Trade> {
    let n = 60usize;
    let t: Vec<i64> = (0..n as i64).map(|i| T0 + i * 1_000).collect();
    let bar = |i: usize| (0..20).map(|k| mid_ticks(i as i64 * 1_000 + k * 50) as f64 * TICK).collect::<Vec<f64>>();
    let o: Vec<f64> = (0..n).map(|i| bar(i)[0]).collect();
    let h: Vec<f64> = (0..n).map(|i| bar(i).into_iter().fold(f64::MIN, f64::max)).collect();
    let l: Vec<f64> = (0..n).map(|i| bar(i).into_iter().fold(f64::MAX, f64::min)).collect();
    let c: Vec<f64> = (0..n).map(|i| bar(i)[19]).collect();
    let m = Market { t: &t, o: &o, h: &h, l: &l, c: &c, fund: &[] };
    let report = engine::run(m, engine::Cfg::default(), 0, n, |i, sim| match i {
        2 => sim.place(Act::Open { side: 1, size: Size::Usd(10_000.0), stop: Some(0.005), take: Some(0.003) }),
        21 => sim.place(Act::Open { side: -1, size: Size::Usd(10_000.0), stop: Some(0.02), take: None }),
        26 => sim.place(Act::Close { why: "Cross".into() }),
        28 => sim.place(Act::Open { side: 1, size: Size::Usd(10_000.0), stop: Some(0.004), take: None }),
        50 => sim.place(Act::Open { side: 1, size: Size::Usd(10_000.0), stop: None, take: None }),
        _ => {}
    });
    report.trades
}

#[test]
fn the_parts_of_a_check_add_up() {
    let (ev, trades) = (made_up(), bar_test());
    let whys: Vec<&str> = trades.iter().map(|t| t.why.as_str()).collect();
    assert_eq!(whys, ["Take", "Cross", "Stop", "End"]);
    let cfg = cfg(300);
    let c = check(&ev, &trades, 1_000, &cfg);
    assert_eq!((c.covered, c.skipped, c.rows.len()), (4, 0, 4), "{:?}", c.skips);
    assert_eq!((c.from, c.to), (T0, ev.last().unwrap().t()));
    println!("{:>5} {:>5} {:>9} {:>9} {:>8} {:>8} {:>8} {:>9} {:>9} {:>9} {:>9}", "why", "side", "candles", "true", "delay", "stop", "book", "in", "true in", "out", "true out");
    for r in &c.rows {
        let t = &trades[r.i];
        println!("{:>5} {:>5} {:>9.2} {:>9.2} {:>8.2} {:>8.2} {:>8.2} {:>9.4} {:>9.4} {:>9.4} {:>9.4}", r.why, r.side, r.candles, r.true_net, r.delay, r.stop, r.book, t.inp, r.entry, t.out, r.exit);
        // Each part is worked out on its own, so this is a real check.
        assert!((r.delay + r.stop + r.book - (r.true_net - r.candles)).abs() < 1e-9, "{} parts {} against {}", r.why, r.delay + r.stop + r.book, r.true_net - r.candles);
        assert_eq!((r.candles, r.t_in, r.side), (t.net, t.t_in, t.side));
        // The true net is the true prices, the fee on them, and the candle test's funding.
        let fee = cfg.taker_fee * t.q * (r.entry + r.exit);
        assert!((r.true_net - (t.side as f64 * t.q * (r.exit - r.entry) - fee - t.fund)).abs() < 1e-9);
        assert_eq!(r.t_entry, t.t_in + 300);
    }
    println!("total: candles {:.2}, true fill {:.2}, kept {:?}, delay {:.2}, stops {:.2}, spread and depth {:.2}", c.candles, c.true_net, c.kept, c.delay, c.stop, c.book);
    assert!((c.delay + c.stop + c.book - (c.true_net - c.candles)).abs() < 1e-9);
    assert!((c.candles - trades.iter().map(|t| t.net).sum::<f64>()).abs() < 1e-9);
    assert_eq!(c.kept.is_some(), c.candles > 0.0);
    if let Some(k) = c.kept { assert!((k - c.true_net / c.candles).abs() < 1e-12); }

    let (take, cross, stop, end) = (&c.rows[0], &c.rows[1], &c.rows[2], &c.rows[3]);
    // The take rests at its price: filled there, nothing slips.
    assert!((take.exit - trades[0].out).abs() < 1e-9 && take.stop == 0.0);
    // The bot's own close is a taker order at the open of the exit bar.
    assert_eq!((cross.t_exit, cross.stop), (trades[1].t_out + 300, 0.0));
    // The stop is gapped through: the fill is far under the stop level, and all of that is the stop part.
    assert!(stop.exit < trades[2].out - 0.2 && stop.stop < -20.0, "stop {} exit {}", trades[2].out, stop.exit);
    assert!((stop.stop - trades[2].q * (stop.exit - trades[2].out)).abs() < 1e-9);
    // A position open at the end closes at the last close: one bar after the last bar's open.
    assert_eq!(end.t_exit, trades[3].t_out + 1_000 + 300);
    // An order pays the spread and walks levels, and the fee: the book part is a loss on every row but the take's.
    for r in [cross, end] { assert!(r.book < 0.0, "{} book {}", r.why, r.book); }

    // With no delay the delay part is nothing at all.
    let now = check(&ev, &trades, 1_000, &Cfg { delay_ms: 0, ..cfg });
    assert!(now.rows.iter().all(|r| r.delay == 0.0));
    assert!((now.stop + now.book - (now.true_net - now.candles)).abs() < 1e-9);

    // A recording that stops early: the trades after it are counted, not priced.
    let cut: Vec<Event> = ev.iter().filter(|e| e.t() < T0 + 27_000).cloned().collect();
    let c = check(&cut, &trades, 1_000, &cfg);
    assert_eq!((c.covered, c.skipped), (2, 2));
    assert!(c.skips.iter().all(|s| s.why == FillError::Outside) && c.skips[0].at == "entry");
    assert!((c.delay + c.stop + c.book - (c.true_net - c.candles)).abs() < 1e-9);
    assert!((c.candles - (trades[0].net + trades[1].net)).abs() < 1e-9);
    // A hole over an entry: that trade is skipped.
    let mut holed: Vec<Event> = ev.iter().filter(|e| e.t() < T0 + 19_000 || e.t() >= T0 + 27_000).cloned().collect();
    let k = holed.iter().position(|e| e.t() >= T0 + 27_000).unwrap();
    let (b, a) = book_at(27_000);
    holed.insert(k, Event::Book { t: T0 + 27_000, bids: b.iter().map(|x| (x.0 as f64 * TICK, x.1)).collect(), asks: a.iter().map(|x| (x.0 as f64 * TICK, x.1)).collect() });
    let c = check(&holed, &trades, 1_000, &cfg);
    assert_eq!(c.skips.iter().map(|s| (s.i, s.at, s.why)).collect::<Vec<_>>(), [(1, "entry", FillError::Gap)]);
    assert_eq!(c.covered, 3);
}

#[test]
fn a_price_limit_is_off_unless_set_and_refuses_only_what_lies_beyond_it() {
    // Off unless a caller sets it, so no figure the app shows can move; one too wide to bind changes nothing either.
    assert_eq!((Cfg::default().limit, cfg(300).limit), (None, None));
    let (ev, trades) = (made_up(), bar_test());
    let free = check(&ev, &trades, 1_000, &cfg(300));
    assert!(free.rows.iter().all(|r| r.tries == 1));
    for mid in [false, true] {
        assert_eq!(check(&ev, &trades, 1_000, &Cfg { limit: Some(Limit { share: 0.5, mid }), ..cfg(300) }), free);
    }
    // The gapping stop above: long 2 from 100.0, stop at 98.0, sold 0.5 at 96.5 and 1.5 at 96.25, 1.786 % under it.
    let mut ev = vec![
        Event::Book { t: 1_000, bids: vec![(99.75, 5.0), (99.5, 5.0)], asks: vec![(100.0, 5.0), (100.25, 5.0)] },
        Event::Level { t: 3_000, side: 1, price: 99.75, size: 4.0 },
        Event::Trade { t: 5_000, price: 97.0, size: 3.0, side: -1, hidden: false },
        Event::Book { t: 5_000, bids: vec![(96.5, 1.0), (96.25, 5.0)], asks: vec![(97.0, 5.0)] },
        Event::Level { t: 5_200, side: 1, price: 96.5, size: 0.5 },
        Event::Level { t: 6_000, side: 1, price: 96.0, size: 5.0 },
    ];
    let t = trade(1, 1_000, 5_000, 100.0, 98.0, 2.0, "Stop");
    let exit = (0.5 * 96.5 + 1.5 * 96.25) / 2.0;
    let at = |ev: &[Event], share: f64, mid: bool| check(ev, &[t.clone()], 1_000, &Cfg { limit: Some(Limit { share, mid }), ..cfg(250) });
    // the worst fill decides: 96.25 lies inside 1.79 % of the stop, so one order as without a limit
    assert_eq!(at(&ev, 0.0179, false), check(&ev, &[t.clone()], 1_000, &cfg(250)));
    // beyond 1.78 %: refused at 5,000, refused once more at 5,250, sold with twice the limit at 5,500 (venue 5,750)
    let r = &at(&ev, 0.0178, false).rows[0];
    assert_eq!((r.tries, r.asked, r.t_exit, r.exit), (3, 5_000, 5_750, exit));
    assert_eq!(FillError::Limit.to_string(), "The order book could not fill the order inside its price limit.");
    // from the mid instead: 96.75 when the stop was hit, so 96.25 is 0.517 % under it
    assert_eq!(at(&ev, 0.006, true).rows[0].tries, 1);
    assert_eq!(at(&ev, 0.005, true).rows[0].tries, 3);
    // with no candles there is no next bar: refused three times, it is still open when the recording ends
    let open = at(&ev, 0.001, false);
    assert_eq!((open.covered, open.skipped, open.skips[0].at, open.skips[0].why), (0, 1, "exit", FillError::Limit));
    // with candles it is tried again at the next bar's open (6,000), from that bar's close: 96.30, so 96.25 is inside
    ev.push(Event::Level { t: 7_000, side: -1, price: 97.0, size: 4.0 });
    let (bt, bc): (Vec<i64>, Vec<f64>) = ((0..8).map(|k| k * 1_000).collect(), vec![100.0, 100.0, 100.0, 99.0, 98.5, 96.3, 96.0, 96.0]);
    let bars = Bars { t: &bt, c: &bc, step: 1_000, end: 7_000 };
    assert_eq!(bars.before(5_999), Some(98.5));
    assert_eq!(bars.before(6_000), Some(96.3));
    let tight = Cfg { limit: Some(Limit { share: 0.001, mid: false }), ..cfg(250) };
    let r = &check_bars(&ev, &[t.clone()], &bars, &tight).rows[0];
    assert_eq!((r.tries, r.asked, r.t_exit, r.exit), (4, 5_000, 6_250, exit));
    // a stretch at a time says the same, and stops where the recording does, sold or not
    let never = Cfg { limit: Some(Limit { share: 1e-6, mid: false }), ..cfg(250) };
    let far = trade(1, 1_000, 4_000, 100.0, 50.0, 2.0, "Stop");
    let flat = Bars { c: &[200.0; 8], ..bars };
    // its bar is [2,000, 3,000), and the price got there at 5,000: also under a limit that is another bar's
    let missed = trade(1, 1_000, 2_000, 100.0, 98.0, 2.0, "Stop");
    let loose = Cfg { limit: Some(Limit { share: 0.5, mid: false }), ..cfg(250) };
    assert_eq!(check_bars(&ev, std::slice::from_ref(&missed), &bars, &loose).skips.iter().map(|s| (s.at, s.why)).collect::<Vec<_>>(), [("exit", FillError::Untouched)]);
    for (t, c, b) in [(&t, &tight, &bars), (&missed, &loose, &bars), (&t, &never, &flat), (&far, &Cfg { limit: Some(Limit { share: 1.0, mid: false }), ..cfg(250) }, &bars)] {
        let mut asked = 0;
        let one = check_one(&mut |_, to| { asked += 1; assert!(asked < 1_000, "it reads on past the end"); ev.iter().filter(|e| e.t() <= to).cloned().collect() }, t, orders(std::slice::from_ref(t))[0], 1_000, Some(b), c, 1_000);
        let all = check_bars(&ev, std::slice::from_ref(t), b, c);
        assert_eq!((&one.rows, &one.skips), (&all.rows, &all.skips));
    }
    // a take is left alone: it rests to the end of its bar, as without a limit. Long 2 from 100.0, take at 101.0, first traded
    // through at 20,000, long after its bar, the recording talking all along (a silence over 5 s is a hole): no price, on the
    // whole recording, a stretch at a time, and with a limit, though the recording goes on to then
    let late = trade(1, 1_000, 4_000, 100.0, 101.0, 2.0, "Take");
    let mut far_ev = ev.clone();
    for t in [11_000, 15_000, 19_000] { far_ev.push(Event::Level { t, side: 1, price: 96.0, size: t as f64 / 1_000.0 }); }
    far_ev.push(Event::Trade { t: 20_000, price: 101.5, size: 5.0, side: 1, hidden: false });
    far_ev.push(Event::Book { t: 20_000, bids: vec![(101.5, 5.0)], asks: vec![(101.75, 5.0)] });
    let whole = check(&far_ev, std::slice::from_ref(&late), 1_000, &cfg(250));
    assert_eq!(whole.skips.iter().map(|s| s.why).collect::<Vec<_>>(), [FillError::Untouched]);
    assert!(check(&far_ev, std::slice::from_ref(&late), 17_000, &cfg(250)).rows.first().is_some_and(|r| r.t_exit >= 20_000));
    let wide = Cfg { limit: Some(Limit { share: 0.5, mid: false }), ..cfg(250) };
    let to_the_end = Bars { end: 20_000, ..bars };
    let paged = |c: &Cfg, b: Option<&Bars>| check_one(&mut |_, to| far_ev.iter().filter(|e| e.t() <= to).cloned().collect(), &late,
        orders(std::slice::from_ref(&late))[0], 1_000, b, c, 500);
    let (free, held) = (paged(&cfg(250), None), paged(&wide, Some(&to_the_end)));
    assert_eq!((free.covered, &held.rows, &held.skips), (0, &free.rows, &free.skips));
    assert_eq!(free.skips, whole.skips);
    // an entry is held to the limit once, from the close before it: a buy at 100.0 against 99.0 is 1.01 % above
    let (dc, dear) = (vec![99.0; 8], trade(1, 1_000, 4_000, 100.0, 98.0, 2.0, "Stop"));
    let c = check_bars(&ev, &[dear], &Bars { t: &bt, c: &dc, step: 1_000, end: 7_000 }, &Cfg { limit: Some(Limit { share: 0.01, mid: false }), ..cfg(250) });
    assert_eq!((c.covered, c.skips[0].at, c.skips[0].why), (0, "entry", FillError::Limit));
}

#[test]
fn the_stage_is_the_book_over_time() {
    let ev = made_up();
    // Rows finer than the spread, so no price step holds both sides.
    let (t0, t1, cols, rows) = (T0 + 5_000, T0 + 35_000, 61, 400);
    let s = stage(&ev, t0, t1, cols, rows);
    assert_eq!((s.cols, s.rows, s.depth.len(), s.step_ms), (cols, rows, cols * rows, 500.0));
    assert_eq!((s.bid.len(), s.ask.len(), s.mid.len()), (cols, cols, cols));
    let mut book = Book::default();
    let mut k = 0;
    for c in 0..cols {
        let t = t0 + c as i64 * 500;
        while k < ev.len() && ev[k].t() <= t { book.apply(&ev[k]); k += 1; }
        // The lines are the recorded touch at that time.
        assert_eq!((s.bid[c], s.ask[c], s.mid[c]), (book.bid().map(|x| x.0), book.ask().map(|x| x.0), book.mid()));
        // Every level inside the grid is in exactly one cell, asks above zero and bids below.
        let hi = s.lo + s.tick * rows as f64;
        let asks: f64 = book.asks(99).iter().filter(|x| x.0 >= s.lo && x.0 < hi).map(|x| x.1).sum();
        let bids: f64 = book.bids(99).iter().filter(|x| x.0 >= s.lo && x.0 < hi).map(|x| x.1).sum();
        let col = |keep: fn(f32) -> bool| (0..rows).map(|r| s.depth[r * cols + c]).filter(|v| keep(*v)).map(|v| v.abs() as f64).sum::<f64>();
        assert!((col(|v| v > 0.0) - asks).abs() < 1e-3 && (col(|v| v < 0.0) - bids).abs() < 1e-3, "column {c}");
        // Bids sit under the mid, asks over it.
        let mid_row = ((book.mid().unwrap() - s.lo) / s.tick) as usize;
        assert!((0..rows).all(|r| { let v = s.depth[r * cols + c]; v == 0.0 || (v > 0.0) == (r >= mid_row) }), "column {c}");
    }
    assert!(s.lo < 99.27 && s.lo + s.tick * rows as f64 > 100.40 && s.max > 0.0);
    let trades = ev.iter().filter(|e| matches!(e, Event::Trade { .. }) && e.t() >= t0 && e.t() <= t1).count();
    assert_eq!(s.trades.len(), trades);
    assert!(s.trades.iter().all(|x| x.t >= t0 && x.t <= t1 && x.size > 0.0 && x.side != 0));
    // A row that holds both sides shows the larger one.
    let one = stage(&ev, t0, t1, 3, 1);
    let mut first = Book::default();
    for e in ev.iter().filter(|e| e.t() <= t0) { first.apply(e); }
    let (bids, asks): (f64, f64) = (first.bids(99).iter().map(|x| x.1).sum(), first.asks(99).iter().map(|x| x.1).sum());
    assert_eq!(one.depth[0] as f64, if asks >= bids { asks } else { -bids });
    // Outside the recording there is no line and no depth.
    let out = stage(&ev, T0 - 10_000, T0 - 1_000, 10, 10);
    assert!(out.mid.iter().all(Option::is_none) && out.depth.iter().all(|v| *v == 0.0) && out.trades.is_empty());
    // It serialises: the screens get JSON.
    let json = serde_json::to_string(&s).unwrap();
    assert!(json.contains("\"depth\"") && json.contains("\"mid\""));
}

#[test]
fn nothing_a_user_reads_names_the_simulator() {
    let ev = small();
    let c = check(&ev, &[trade(1, 1_000, 2_000, 100.0, 100.5, 1.0, "Cross"), trade(1, 9_000, 9_500, 100.0, 100.5, 1.0, "Cross")], 1_000, &cfg(0));
    let mut text = serde_json::to_string(&c).unwrap();
    text += &serde_json::to_string(&market(&ev, 1_500, 1, 1.0, &cfg(0)).unwrap()).unwrap();
    text += &serde_json::to_string(&click(&ev, 1_500, 1, 100.0, &cfg(0)).unwrap()).unwrap();
    text += &serde_json::to_string(&moments(&ev, 1, 100.0, &cfg(0), 500)).unwrap();
    text += &serde_json::to_string(&coverage(&ev, 5_000)).unwrap();
    text += &serde_json::to_string(&stage(&ev, 1_000, 3_000, 5, 5)).unwrap();
    let rule = truefill_fill::Rule { spread: truefill_fill::Spread::Ticks(1.0), size: truefill_fill::Size::Coins(1.0), refresh_ms: 500, max_inv: 5.0, skew_bps: 2.0, sides: truefill_fill::Sides::Both };
    let qc = truefill_fill::QuoteCfg { rule, submit_ms: 50, cancel_ms: 300, maker_fee: 0.0, taker_fee: 0.0, gap_ms: 5_000, book_first: false, tick: None };
    let q = truefill_fill::quote(&ev, &qc);
    assert!(q.orders > 0);
    text += &serde_json::to_string(&q).unwrap();
    text += &serde_json::to_string(&qc).unwrap();
    for e in [FillError::Outside, FillError::Gap, FillError::NoBook, FillError::Crossed, FillError::BadOrder, FillError::Thin, FillError::Limit, FillError::Turn, FillError::Held, FillError::Untouched, FillError::Unfilled, FillError::Part] {
        text += &e.to_string();
        text += &serde_json::to_string(&e).unwrap();
    }
    let low = text.to_lowercase();
    assert!(!low.contains("monte") && !low.contains("okx"), "{text}");
    assert!(low.contains("\"why\":\"outside\""));
}
