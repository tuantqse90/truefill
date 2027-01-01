//! Orders of one moment on one side of the book use it up once: the parts of a position, and the close and the open of a
//! reversal. Every expected price is worked out by hand from the five levels below.

use truefill_core::engine::Trade;
use truefill_core::tape::Event;
use truefill_fill::{check, check_bars, check_one, held, not_made, orders, Bars, Cfg, Check, FillError, Limit, Order};

/// Ten seconds of a book that never changes: 1 coin at the touch, 2 behind it, 5 behind those.
fn still() -> Vec<Event> {
    (0..=10).map(|s| Event::Book { t: s * 1_000, bids: vec![(99.9, 1.0), (99.7, 2.0), (99.0, 5.0)], asks: vec![(100.1, 1.0), (100.3, 2.0), (101.0, 5.0)] }).collect()
}

fn trade(side: i8, t_in: i64, t_out: i64, q: f64, inp: f64, out: f64, why: &str) -> Trade {
    let gross = side as f64 * q * (out - inp);
    Trade { side, i: 0, j: 0, t_in, t_out, inp, out, q, why: why.into(), gross, fee: 0.0, fund: 0.0, net: gross, stop: None, take: None }
}

fn at(coins: f64, ahead: f64) -> Order { Order { coins, ahead } }
fn near(a: f64, b: f64) -> bool { (a - b).abs() < 1e-9 }

/// The list checked at once, and one trade at a time as the app does it: both have to say the same.
fn both(ev: &[Event], list: &[Trade], cfg: &Cfg) -> Check { both_on(ev, list, cfg, None) }

/// The same with the candles a price limit is counted from.
fn both_on(ev: &[Event], list: &[Trade], cfg: &Cfg, bars: Option<&Bars>) -> Check {
    let all = match bars { Some(b) => check_bars(ev, list, b, cfg), None => check(ev, list, 1_000, cfg) };
    let mut busy = i64::MIN;
    let mut own = orders(list);
    let (mut rows, mut skips) = (Vec::new(), Vec::new());
    for (i, t) in list.iter().enumerate() {
        let mut one = if t.t_in < busy { held(t) } else { check_one(&mut |_, to| ev.iter().filter(|e| e.t() <= to).cloned().collect(), t, own[i], 1_000, bars, cfg, 60_000) };
        busy = busy.max(one.busy);
        for r in &mut one.rows { r.i = i; }
        for s in &mut one.skips { s.i = i; if s.at == "entry" { not_made(&mut own, list, i, s.why); } }
        rows.append(&mut one.rows);
        skips.append(&mut one.skips);
    }
    assert_eq!((&all.rows, &all.skips), (&rows, &skips));
    all
}

#[test]
fn a_reversal_closes_first_and_opens_on_what_is_left() {
    let cfg = Cfg::new(300, 0.0);
    // a long of 2 closes at the moment a short of 3 opens. The word of the exit is the bot's own: a bot may close and sell itself
    let list = [trade(1, 2_000, 5_000, 2.0, 100.0, 100.0, "my own word"), trade(-1, 5_000, 8_000, 3.0, 100.0, 100.0, "Close")];
    assert_eq!(orders(&list), [[at(2.0, 0.0), at(2.0, 0.0)], [at(3.0, 2.0), at(3.0, 0.0)]]);
    let c = both(&still(), &list, &cfg);
    // the close sells 1 at 99.9 and 1 at 99.7; the open the other one at 99.7 and 2 at 99
    assert!(near(c.rows[0].entry, 100.2) && near(c.rows[0].exit, 99.8), "{:?}", c.rows);
    assert!(near(c.rows[1].entry, (99.7 + 2.0 * 99.0) / 3.0) && near(c.rows[1].exit, (100.1 + 2.0 * 100.3) / 3.0), "{:?}", c.rows);
    // the two together sold what one order of 5 sells
    assert!(near(2.0 * c.rows[0].exit + 3.0 * c.rows[1].entry, 99.9 + 2.0 * 99.7 + 2.0 * 99.0));
    for r in &c.rows { assert!(near(r.delay + r.stop + r.book, r.true_net - r.candles)); }
}

#[test]
fn a_book_too_thin_for_the_open_leaves_the_close_its_price() {
    let list = |q: f64, open: f64| [trade(1, 2_000, 5_000, q, 100.0, 100.0, "Turn"), trade(-1, 5_000, 8_000, open, 100.0, 100.0, "Close")];
    for l in [list(2.0, 7.0), list(8.0, 1.0)] {
        let c = both(&still(), &l, &Cfg::new(300, 0.0));
        assert_eq!((c.rows.len(), c.rows[0].i, c.skips.len()), (1, 0, 1), "{c:?}");
        assert_eq!((c.skips[0].i, c.skips[0].at, c.skips[0].why), (1, "entry", FillError::Thin));
    }
}

#[test]
fn a_neighbour_without_a_price_still_took_its_coins() {
    // the long was opened before the recording begins
    let list = [trade(1, -9_000, 5_000, 2.0, 100.0, 100.0, "Turn"), trade(-1, 5_000, 8_000, 3.0, 100.0, 100.0, "Close")];
    let c = both(&still(), &list, &Cfg::new(300, 0.0));
    assert_eq!((c.skips.len(), c.skips[0].i, c.skips[0].why), (1, 0, FillError::Outside));
    assert!(near(c.rows[0].entry, (99.7 + 2.0 * 99.0) / 3.0), "{:?}", c.rows);
}

#[test]
fn orders_that_do_not_meet_stay_alone() {
    let alone = (99.9 + 2.0 * 99.7) / 3.0;
    // closed and opened again the same way: one sells, the other buys
    let same = [trade(1, 2_000, 5_000, 2.0, 100.0, 100.0, "Close"), trade(1, 5_000, 8_000, 3.0, 100.0, 100.0, "Close")];
    // a stop is hit somewhere in the bar, not at the moment its bar begins
    let stop = [trade(1, 2_000, 5_000, 2.0, 100.0, 99.95, "Stop"), trade(-1, 5_000, 8_000, 3.0, 100.0, 100.0, "Close")];
    // a moment apart
    let later = [trade(1, 2_000, 5_000, 2.0, 100.0, 100.0, "Close"), trade(-1, 5_001, 8_000, 3.0, 100.0, 100.0, "Close")];
    for l in [&same, &stop, &later] { assert!(orders(l).iter().flatten().all(|o| o.ahead == 0.0), "{l:?}"); }
    assert!(near(both(&still(), &later, &Cfg::new(0, 0.0)).rows[1].entry, alone));
    // a stop and a take at one price are two orders, and so are a long and a short, and two prices
    let four = [trade(1, 0, 5_000, 1.0, 100.0, 101.0, "Take"), trade(1, 0, 5_000, 1.0, 100.0, 101.0, "Stop"), trade(-1, 0, 5_000, 1.0, 100.0, 101.0, "Stop"), trade(1, 0, 5_000, 1.0, 100.5, 101.5, "Stop")];
    assert_eq!(orders(&four).iter().map(|o| (o[0].coins, o[1].coins)).collect::<Vec<_>>(), [(2.0, 1.0), (2.0, 1.0), (1.0, 1.0), (1.0, 1.0)]);
}

#[test]
fn a_position_closed_in_parts_is_one_order_in_and_what_leaves_together_one_out() {
    // three rows of one entry, two of them closed together, for two reasons
    let list = [trade(1, 2_000, 5_000, 1.0, 100.0, 100.0, "Close"), trade(1, 2_000, 5_000, 1.0, 100.0, 100.0, "exit_signal"), trade(1, 2_000, 8_000, 1.0, 100.0, 100.0, "Close")];
    let c = both(&still(), &list, &Cfg::new(300, 0.0));
    for r in &c.rows { assert!(near(r.entry, (100.1 + 2.0 * 100.3) / 3.0), "{r:?}"); }
    assert_eq!(c.rows.iter().map(|r| (r.exit * 10.0).round() / 10.0).collect::<Vec<_>>(), [99.8, 99.8, 99.9]);
    // each is worth its own coin
    assert!(near(c.rows[2].true_net, 99.9 - (100.1 + 2.0 * 100.3) / 3.0));
}

#[test]
fn one_traded_volume_fills_a_take_once() {
    // the market stands around 100.5, and a coin and a half is bought there in the bar of the take
    let ev: Vec<Event> = (0..=10i64).flat_map(|s| {
        let book = Event::Book { t: s * 1_000, bids: vec![(100.3, 5.0)], asks: vec![(100.7, 5.0)] };
        if s == 5 { vec![book, Event::Trade { t: 5_500, price: 100.5, size: 1.5, side: 1, hidden: false }] } else { vec![book] }
    }).collect();
    let cfg = Cfg::new(0, 0.0);
    let take = trade(1, 2_000, 5_000, 1.0, 100.7, 100.5, "Take");
    let one = both(&ev, std::slice::from_ref(&take), &cfg);
    assert_eq!((one.rows.len(), one.rows[0].exit, one.rows[0].t_exit), (1, 100.5, 5_500), "{one:?}");
    // two parts of one coin each are two coins waiting there, and only three quarters of them were bought
    let two = both(&ev, &[take.clone(), take], &cfg);
    assert_eq!((two.rows.len(), two.skips.len()), (0, 2), "{two:?}");
    assert!(two.skips.iter().all(|s| s.why == FillError::Part && near(s.filled, 0.75)), "{two:?}");
}

/// The book of [`still`] to 12 seconds, with the side a close of `side` meets holding only `left` (best first) from 5 to 7.
fn thin_close(side: i8, left: Vec<(f64, f64)>) -> Vec<Event> {
    (0..=12).map(|s| {
        let (mut bids, mut asks) = (vec![(99.9, 1.0), (99.7, 2.0), (99.0, 5.0)], vec![(100.1, 1.0), (100.3, 2.0), (101.0, 5.0)]);
        if (5..=7).contains(&s) { if side > 0 { bids = left.clone() } else { asks = left.clone() } }
        Event::Book { t: s * 1_000, bids, asks }
    }).collect()
}

#[test]
fn a_turn_whose_close_the_book_cannot_fill_is_not_made() {
    // the position stays as it was, the other side is not opened, and the book is not touched. A position of 2
    // turns at 5 s into one of 3 the other way, and that one turns back at 9 s, when the book is whole again.
    for side in [1i8, -1] {
        let list = [trade(side, 2_000, 5_000, 2.0, 100.0, 100.0, "Turn"), trade(-side, 5_000, 9_000, 3.0, 100.0, 100.0, "Turn"), trade(side, 9_000, 10_000, 1.0, 100.0, 100.0, "Close")];
        let best = |s: i8| if s > 0 { 99.9 } else { 100.1 };
        // nothing there for the close, and a part of it
        for left in [vec![], vec![(best(side), 1.0)]] {
            let c = both(&thin_close(side, left.clone()), &list, &Cfg::new(300, 0.0));
            let skips: Vec<_> = c.skips.iter().map(|s| (s.i, s.at, s.why)).collect();
            let close = if left.is_empty() { FillError::NoBook } else { FillError::Thin };
            assert_eq!(skips, [(0, "exit", close), (1, "entry", FillError::Turn)], "{side} {left:?}");
            // the close of a turn does with the position what a close alone does: a book that fills a part of it sells none
            let alone = both(&thin_close(side, left.clone()), &list[..1], &Cfg::new(300, 0.0));
            assert_eq!((alone.rows.len(), alone.skips.iter().map(|s| (s.i, s.at, s.why)).collect::<Vec<_>>()), (0, vec![(0, "exit", close)]));
            // the turn that was not made took nothing: the last trade opens on the whole book, at its best price
            assert_eq!((c.rows.len(), c.rows[0].i), (1, 2), "{c:?}");
            assert!(near(c.rows[0].entry, if side > 0 { 100.1 } else { 99.9 }) && near(c.rows[0].exit, if side > 0 { 99.9 } else { 100.1 }), "{:?}", c.rows);
        }
        // the close made whole: the turn is made, and the open gets what is left (a_reversal_closes_first_and_opens_on_what_is_left)
        let c = both(&thin_close(side, if side > 0 { vec![(99.9, 2.0)] } else { vec![(100.1, 2.0)] }), &list, &Cfg::new(300, 0.0));
        assert_eq!(c.skips.iter().map(|s| (s.i, s.at, s.why)).collect::<Vec<_>>(), [(1, "entry", FillError::Thin)], "{c:?}");
        assert!(near(c.rows[0].exit, if side > 0 { 99.9 } else { 100.1 }), "{:?}", c.rows);
    }
}

#[test]
fn a_neighbour_the_book_did_not_open_takes_nothing() {
    // A long of 9 the asks can not fill (8 coins there) never was, so it closes nothing at 5 s, and the short of 3 that a candle test
    // opened at that moment sells on the whole book: before, it sold after 9 coins, past every bid there, on what a book far below holds.
    for side in [1i8, -1] {
        let list = [trade(side, 2_000, 5_000, 9.0, 100.0, 100.0, "Turn"), trade(-side, 5_000, 8_000, 3.0, 100.0, 100.0, "Close")];
        let c = both(&still(), &list, &Cfg::new(300, 0.0));
        assert_eq!(c.skips.iter().map(|s| (s.i, s.at, s.why)).collect::<Vec<_>>(), [(0, "entry", FillError::Thin)], "{c:?}");
        let (sells, buys) = ((99.9 + 2.0 * 99.7) / 3.0, (100.1 + 2.0 * 100.3) / 3.0);
        assert!(near(c.rows[0].entry, if side > 0 { sells } else { buys }) && near(c.rows[0].exit, if side > 0 { buys } else { sells }), "{:?}", c.rows);
    }
    // one outside the recording was sent all the same (a_neighbour_without_a_price_still_took_its_coins), and a part of a position
    // that turns is no turn of its own: closed by a stop, a long of 9 leaves the open alone
    let stop = [trade(1, 2_000, 5_000, 9.0, 100.0, 99.95, "Stop"), trade(-1, 5_000, 8_000, 3.0, 100.0, 100.0, "Close")];
    let mut own = orders(&stop);
    not_made(&mut own, &stop, 0, FillError::Thin);
    assert_eq!(own, orders(&stop));
    let turn = [trade(1, 2_000, 5_000, 9.0, 100.0, 100.0, "Turn"), trade(-1, 5_000, 8_000, 3.0, 100.0, 100.0, "Close")];
    for why in [FillError::Outside, FillError::Gap] { let mut own = orders(&turn); not_made(&mut own, &turn, 0, why); assert_eq!(own[1][0].ahead, 9.0); }
}

/// The book of [`still`] to 12 seconds, with everything on the side a close of `side` meets 3 % away from 5 s until `back` (after
/// 12 s: to the end of the recording).
fn far_close(side: i8, back: i64) -> Vec<Event> {
    let mut ev: Vec<Event> = (0..=12).map(|s| s * 1_000).chain((back <= 12_000).then_some(back)).map(|t| {
        let (mut bids, mut asks) = (vec![(99.9, 1.0), (99.7, 2.0), (99.0, 5.0)], vec![(100.1, 1.0), (100.3, 2.0), (101.0, 5.0)]);
        if (5_000..back).contains(&t) { if side > 0 { bids = vec![(97.0, 9.0)] } else { asks = vec![(103.0, 9.0)] } }
        Event::Book { t, bids, asks }
    }).collect();
    ev.sort_by_key(|e| e.t());
    ev
}

#[test]
fn under_a_price_limit_nothing_opens_before_the_old_position_is_closed() {
    // a bot holds one position. A long of 2 turns at 5 s into a short of 3, which turns back at 9 s.
    let (times, closes): (Vec<i64>, Vec<f64>) = ((0..=12).map(|s| s * 1_000).collect(), vec![100.0; 13]);
    let bars = Bars { t: &times, c: &closes, step: 1_000, end: 12_000 };
    let free = Cfg::new(300, 0.0);
    let cfg = Cfg { limit: Some(Limit { share: 0.01, mid: false }), ..free };
    for side in [1i8, -1] {
        let list = [trade(side, 2_000, 5_000, 2.0, 100.0, 100.0, "Turn"), trade(-side, 5_000, 9_000, 3.0, 100.0, 100.0, "Turn"), trade(side, 9_000, 10_000, 1.0, 100.0, 100.0, "Close")];
        let said = |c: &Check| c.skips.iter().map(|s| (s.i, s.at, s.why)).collect::<Vec<_>>();
        let (sold, best_in, best_out) = if side > 0 { (99.8, 100.1, 99.9) } else { (100.2, 99.9, 100.1) };
        // without a limit, as always: everything is filled, the close 3 % away
        let c = both_on(&far_close(side, 7_500), &list, &free, Some(&bars));
        assert_eq!((c.rows.len(), c.rows[0].exit, c.busy), (3, if side > 0 { 97.0 } else { 103.0 }, i64::MIN));
        // The close is refused at 5 s and 6 s, three orders each, and by the first of 7 s; the second, sent at 7.3 s, reaches a book
        // that is whole again since 7.5 s. The turn is not made and takes nothing from the book: the next trade opens at its best price.
        let c = both_on(&far_close(side, 7_500), &list, &cfg, Some(&bars));
        assert_eq!(said(&c), [(1, "entry", FillError::Held)], "{c:?}");
        assert_eq!((c.rows[0].tries, c.rows[0].asked, c.rows[0].t_exit, c.busy), (8, 5_000, 7_600, 7_600), "{c:?}");
        assert!(near(c.rows[0].exit, sold) && near(c.rows[1].entry, best_in) && near(c.rows[1].exit, best_out), "{c:?}");
        // sold by the second order, 0.6 s after the bot turned: it still held the old position when it asked for the new one
        let c = both_on(&far_close(side, 5_400), &list, &cfg, Some(&bars));
        assert_eq!((c.rows[0].tries, c.rows[0].t_exit, said(&c)), (2, 5_600, vec![(1, "entry", FillError::Held)]), "{c:?}");
        // never sold while the recording lasts: nothing after it opens
        let c = both_on(&far_close(side, 60_000), &list, &cfg, Some(&bars));
        assert_eq!((c.rows.len(), said(&c)), (0, vec![(0, "exit", FillError::Limit), (1, "entry", FillError::Held), (2, "entry", FillError::Held)]), "{c:?}");
        // refused at 5 s and 6 s, then the recording is silent from 6.5 s to 12 s: nobody knows what became of the close, so it has no
        // price; until the last order that was refused the bot held the position, so what opens at 6 s is not made
        let mut hole: Vec<Event> = far_close(side, 60_000).into_iter().filter(|e| e.t() <= 6_000 || e.t() == 12_000).collect();
        hole.insert(hole.len() - 1, Event::Trade { t: 6_500, price: 100.0, size: 1.0, side: 1, hidden: false });
        let next = [list[0].clone(), trade(side, 6_000, 6_200, 1.0, 100.0, 100.0, "Close"), trade(side, 12_000, 12_000, 1.0, 100.0, 100.0, "Close")];
        let c = both_on(&hole, &next, &cfg, Some(&bars));
        assert_eq!(said(&c)[..2], [(0, "exit", FillError::Gap), (1, "entry", FillError::Held)], "{c:?}");
        assert!(c.busy > 6_000 && c.busy < 12_000, "{c:?}");
        // the old position has no price itself, it was opened before the recording: its close is refused all the same
        let early = [trade(side, -9_000, 5_000, 2.0, 100.0, 100.0, "Turn"), list[1].clone(), list[2].clone()];
        let c = both_on(&far_close(side, 7_500), &early, &cfg, Some(&bars));
        assert_eq!(said(&c), [(0, "entry", FillError::Outside), (1, "entry", FillError::Held)], "{c:?}");
        // a stop that is refused holds the bot up the same way, though the next trade is no turn
        let mut stopped = list.clone();
        stopped[0] = trade(side, 2_000, 4_000, 2.0, 100.0, if side > 0 { 98.0 } else { 102.0 }, "Stop");
        let mut ev = far_close(side, 7_500);
        ev.insert(ev.iter().position(|e| e.t() == 5_000).unwrap(), Event::Trade { t: 4_900, price: if side > 0 { 98.0 } else { 102.0 }, size: 1.0, side: -side, hidden: false });
        let c = both_on(&ev, &stopped, &Cfg { limit: Some(Limit { share: 0.001, mid: false }), ..free }, Some(&bars));
        assert_eq!(said(&c).first(), Some(&(0, "entry", FillError::Limit)), "{c:?}");
        let c = both_on(&ev, &stopped, &Cfg { limit: Some(Limit { share: 0.004, mid: false }), ..free }, Some(&bars));
        assert_eq!((c.rows[0].tries > 1, said(&c)), (true, vec![(1, "entry", FillError::Held)]), "{c:?}");
    }
}

/// A recording with the book once a second. The price runs away from a position on `side` at 4.5 s; the book of 5 s is written level by
/// level, `then` away from the price before (3 = further away, -1 = better than it was), and the one of 6 s is as at first.
fn once_a_second(side: i8, then: f64) -> Vec<Event> {
    let s = side as f64;
    let far = |d: f64| 100.0 - s * d;
    let book = |t: i64| { let (own, other) = (vec![(far(0.1), 1.0), (far(0.3), 2.0), (far(1.0), 5.0)], vec![(far(-0.1), 9.0)]); if side > 0 { Event::Book { t, bids: own, asks: other } } else { Event::Book { t, bids: other, asks: own } } };
    let mut ev: Vec<Event> = (0..=4).map(|k| book(k * 1_000)).collect();
    ev.push(Event::Trade { t: 4_500, price: far(0.25), size: 1.0, side: -side, hidden: false });
    let level = |d: f64, size: f64| Event::Level { t: 5_000, side, price: far(d), size };
    ev.extend([level(0.1, 0.0), level(0.3, 0.0), level(1.0, 0.0), level(then, 1.0), level(then + 0.2, 2.0)]);
    if then < 0.0 { ev.insert(6, Event::Level { t: 5_000, side: -side, price: far(-0.1), size: 0.0 }); ev.push(Event::Level { t: 5_000, side: -side, price: far(-3.0), size: 9.0 }); }
    ev.extend((6..=10).map(|k| book(k * 1_000)));
    ev
}

#[test]
fn with_a_book_once_a_second_a_stop_gets_the_worse_of_the_two_around_it() {
    let every = Cfg::new(100, 0.0);
    let sparse = |ms: i64| Cfg { sparse_ms: Some(ms), ..every };
    for side in [1i8, -1] {
        let s = side as f64;
        let list = [trade(side, 1_000, 4_000, 2.0, 100.0, 100.0 - 0.2 * s, "Stop")];
        let sold = |ev: &[Event], cfg: &Cfg| { let c = both(ev, &list, cfg); assert_eq!((c.rows.len(), c.rows[0].t_exit), (1, 4_600), "{c:?}"); let r = &c.rows[0]; assert!(near(r.delay + r.stop + r.book, r.true_net - r.candles)); assert_eq!(r.apart > 0.001, cfg.sparse_ms.is_some_and(|ms| ms >= 400), "{r:?}"); (100.0 - r.exit) * s };
        // the last book has the two coins at 0.1 and 0.3 from 100, the next one at 3 and 3.2
        let away = once_a_second(side, 3.0);
        assert!(near(sold(&away, &sparse(30_000)), 3.1), "{}", sold(&away, &sparse(30_000)));
        // a book that comes later than that says nothing about this moment
        assert!(near(sold(&away, &sparse(399)), 0.2) && near(sold(&away, &sparse(400)), 3.1));
        // the next one is better: the last one counts
        assert!(near(sold(&once_a_second(side, -1.0), &sparse(30_000)), 0.2));
        // a recording that has every change is priced as ever (the trade took the first level), and so is every other order
        assert!(near(sold(&away, &every), 0.3));
        for why in ["Close", "Take"] {
            let other = [trade(side, 1_000, 7_000, 2.0, 100.0, if why == "Take" { 100.0 } else { 100.0 + s }, why)];
            assert_eq!(both(&away, &other, &sparse(30_000)), both(&away, &other, &every), "{why}");
        }
    }
}
