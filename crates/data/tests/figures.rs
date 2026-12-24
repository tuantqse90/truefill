//! The figures of other venues, without the network: a stand-in answers the calls. Run with `cargo test -p truefill-data`.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use truefill_data::figures::{figures, Giver, Page, Source, Twin, What};
use truefill_data::{Bar, Error, NoFigures, Store};

const M: i64 = 60_000;
const H: i64 = 60 * M;
const DAY: i64 = 24 * H;
const AT: (&str, &str, &str) = ("lighter", "SOL", "1h");

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64
}

fn store(name: &str) -> Store {
    let dir: PathBuf = std::env::temp_dir().join(format!("truefill-figures-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    Store::open(dir)
}

/// A made-up price that depends only on the time.
fn price(t: i64) -> f64 {
    50.0 + ((t / H) as f64 * 0.21).sin() * 4.0
}

fn hours(from: i64, to: i64) -> Vec<Bar> {
    (from / H..=to / H).map(|k| k * H).map(|t| Bar { t, o: price(t), h: price(t) + 0.2, l: price(t) - 0.2, c: price(t), v: 10.0 }).collect()
}

/// Both venues: a figure for every bar asked for, and a note of every call.
struct Fake {
    calls: RefCell<Vec<(What, i64, i64)>>,
    /// Their price is the market's times this.
    by: f64,
    /// They list the coin since.
    since: i64,
    /// This question is refused.
    refuse: Option<What>,
    /// `cancel` is set during this call, counted from 1.
    stop_at: usize,
    cancel: AtomicBool,
}

impl Fake {
    fn new() -> Fake {
        Fake { calls: RefCell::new(Vec::new()), by: 1.0, since: 0, refuse: None, stop_at: 0, cancel: AtomicBool::new(false) }
    }
    /// The questions put since the last look, each once.
    fn asked(&self) -> Vec<What> {
        let mut out: Vec<What> = self.calls.take().into_iter().map(|c| c.0).collect();
        out.dedup();
        out
    }
}

impl Source for Fake {
    fn page(&self, what: What, _: &str, tf: &str, from: i64, to: i64) -> Result<Page, Error> {
        self.calls.borrow_mut().push((what, from, to));
        if self.calls.borrow().len() == self.stop_at {
            self.cancel.store(true, Ordering::Relaxed);
        }
        if self.refuse == Some(what) {
            return Err(Error::Offline("the connection to the venue failed".into()));
        }
        assert_eq!(tf, "1h");
        let bars: Vec<i64> = ((from + H - 1) / H..=to / H).map(|k| k * H).filter(|t| *t >= self.since).collect();
        let of = |f: &dyn Fn(i64) -> f64| -> Vec<(i64, f64)> { bars.iter().map(|t| (*t, f(*t))).collect() };
        let closes = of(&|t| price(t) * self.by);
        Ok(match what {
            What::Takers => Page { series: vec![("buy", of(&|_| 30.0)), ("sell", of(&|_| 20.0))], closes },
            What::Closes => Page { series: vec![("c2", closes.clone())], closes },
            What::Payments => Page { series: vec![("f2", bars.iter().map(|t| (t + 59 * M, 0.001)).filter(|p| p.0 <= to).collect())], closes: vec![] },
            What::Premium => Page { series: vec![("pr", of(&|_| -0.05))], closes: vec![] },
            What::Interest => Page { series: vec![("oi", of(&|t| 1e6 + (t / H) as f64))], closes: vec![] },
            What::Accounts => Page { series: vec![("ls", of(&|_| 70.0))], closes: vec![] },
            What::Top => Page { series: vec![("top", of(&|_| 60.0))], closes: vec![] },
        })
    }
}

fn both(scale: f64) -> [Giver; 2] {
    let twin = |symbol: &str| Ok(Twin { symbol: symbol.into(), scale });
    [Giver { venue: "binance", twin: twin("SOLUSDT") }, Giver { venue: "hyperliquid", twin: twin("SOL") }]
}

fn known(s: &[f64]) -> usize {
    s.iter().filter(|x| !x.is_nan()).count()
}

#[test]
fn every_bar_that_is_over_gets_its_figures_and_only_new_bars_are_asked_for_again() {
    let (s, src) = (store("all"), Fake::new());
    let last = now() / H * H; // the bar that is forming now
    s.merge("lighter", "SOL", "1h", &hours(last - 60 * DAY, last)).unwrap();
    let mut said = Vec::new();
    let a = figures(&s, &src, AT, &both(1.0), &mut |done, all| said.push((done, all)), &src.cancel).unwrap();
    assert!(a.none.is_empty() && a.t > 0);
    assert_eq!(said.first().map(|x| x.0), Some(0));
    assert!(said.iter().any(|(done, all)| done == all && *all > 0));
    let d = s.data("lighter", "SOL", "1h").unwrap();
    let n = d.n;
    for key in ["buy", "sell", "pr", "c2"] {
        assert_eq!(known(&d.x[key]), n - 1, "{key}: every bar but the one still forming");
        assert!(d.x[key][n - 1].is_nan());
    }
    assert_eq!((d.x["buy"][5], d.x["sell"][5], d.x["pr"][5]), (30.0, 20.0, -0.05));
    // Binance keeps 30 days of these: before that a bar has none, not a zero
    for key in ["oi", "ls", "top"] {
        let first = d.x[key].iter().position(|x| !x.is_nan()).unwrap();
        assert!((29 * 24..=30 * 24).contains(&(n - 1 - first)), "{key} begins {} bars before the last", n - 1 - first);
        assert_eq!(known(&d.x[key]), n - 1 - first);
    }
    assert!(known(&d.x["f2"]) >= n - 2);

    // Nothing new on disk: nothing is asked. (The top of the hour may pass between the two: one bar more at most.)
    src.asked();
    figures(&s, &src, AT, &both(1.0), &mut |_, _| {}, &src.cancel).unwrap();
    assert!(src.calls.take().iter().all(|c| c.2 - c.1 <= H));
    // The market's bars go 10 days further back: only those are asked for, and nothing Binance no longer has.
    s.merge("lighter", "SOL", "1h", &hours(last - 70 * DAY, last - 60 * DAY)).unwrap();
    figures(&s, &src, AT, &both(1.0), &mut |_, _| {}, &src.cancel).unwrap();
    let calls = src.calls.take();
    let older = |w: What| calls.iter().any(|c| c.0 == w && c.1 == last - 70 * DAY && c.2 < last - 59 * DAY);
    assert!(older(What::Takers) && older(What::Premium) && older(What::Closes) && older(What::Payments), "{calls:?}");
    assert!(!calls.iter().any(|c| matches!(c.0, What::Interest | What::Accounts | What::Top) && c.2 - c.1 > H));
    assert_eq!(known(&s.data("lighter", "SOL", "1h").unwrap().x["buy"]), n - 1 + 240);
    let _ = std::fs::remove_dir_all(s.root());
}

#[test]
fn another_coin_under_the_same_letters_gives_nothing() {
    let (s, mut src) = (store("coin"), Fake::new());
    let last = now() / H * H;
    s.merge("lighter", "SOL", "1h", &hours(last - 20 * DAY, last)).unwrap();
    src.by = 1.4;
    let a = figures(&s, &src, AT, &both(1.0), &mut |_, _| {}, &src.cancel).unwrap();
    assert_eq!((a.none.get("binance"), a.none.get("hyperliquid")), (Some(&NoFigures::OtherCoin), Some(&NoFigures::OtherCoin)));
    assert_eq!(src.asked(), [What::Takers, What::Closes], "one look at the price each, and no more");
    assert!(s.series_keys("lighter", "SOL").is_empty(), "nothing of it is kept");

    // Sold by the thousand here and one by one there: the closes and the coins are put in this market's own measure.
    src.by = 0.001;
    let a = figures(&s, &src, AT, &both(1000.0), &mut |_, _| {}, &src.cancel).unwrap();
    assert!(a.none.is_empty());
    let d = s.data("lighter", "SOL", "1h").unwrap();
    assert!((d.x["c2"][3] - d.c[3]).abs() < 1e-9 && (d.x["buy"][3] - 0.03).abs() < 1e-12);
    let _ = std::fs::remove_dir_all(s.root());
}

#[test]
fn a_venue_that_refuses_is_remembered_and_the_other_one_still_answers() {
    let (s, mut src) = (store("refuse"), Fake::new());
    let last = now() / H * H;
    s.merge("lighter", "SOL", "1h", &hours(last - 5 * DAY, last)).unwrap();
    src.refuse = Some(What::Premium);
    let a = figures(&s, &src, AT, &both(1.0), &mut |_, _| {}, &src.cancel).unwrap();
    assert_eq!(a.none.get("binance"), Some(&NoFigures::Refused("No answer from the network: the connection to the venue failed.".into())));
    assert!(!a.none.contains_key("hyperliquid"));
    assert_eq!(src.asked(), [What::Takers, What::Premium, What::Closes, What::Payments], "after a refusal the venue is left alone");
    assert_eq!(s.asked("lighter", "SOL", "1h").unwrap(), a);
    // It answers again: what is on disk already is not asked for a second time, and the reason is gone.
    src.refuse = None;
    let a = figures(&s, &src, AT, &both(1.0), &mut |_, _| {}, &src.cancel).unwrap();
    assert!(a.none.is_empty());
    assert_eq!(src.calls.borrow().iter().filter(|c| c.0 == What::Takers && c.2 - c.1 > H).count(), 0);
    assert_eq!(s.series_names("lighter", "SOL"), ["buy", "c2", "f2", "ls", "oi", "pr", "sell", "top"]);
    // No market of the coin there: said so, without a call.
    src.calls.take();
    let none = [Giver { venue: "binance", twin: Err(NoFigures::NoMarket) }];
    assert_eq!(figures(&s, &src, AT, &none, &mut |_, _| {}, &src.cancel).unwrap().none.get("binance"), Some(&NoFigures::NoMarket));
    assert!(src.calls.borrow().is_empty());
    let _ = std::fs::remove_dir_all(s.root());
}

#[test]
fn stopped_halfway_leaves_no_hole_behind() {
    let (s, mut src) = (store("stop"), Fake::new());
    let last = now() / H * H;
    // 130 days of hours: what takers did takes three calls
    s.merge("lighter", "SOL", "1h", &hours(last - 130 * DAY, last)).unwrap();
    src.stop_at = 1;
    figures(&s, &src, AT, &both(1.0), &mut |_, _| {}, &src.cancel).unwrap();
    assert_eq!(src.calls.borrow().len(), 1);
    assert!(!s.asked("lighter", "SOL", "1h").unwrap().from.contains_key("buy"), "not asked to its end: no mark");
    (src.stop_at, src.cancel) = (0, AtomicBool::new(false));
    figures(&s, &src, AT, &both(1.0), &mut |_, _| {}, &src.cancel).unwrap();
    let d = s.data("lighter", "SOL", "1h").unwrap();
    assert_eq!((known(&d.x["buy"]), known(&d.x["pr"])), (d.n - 1, d.n - 1));
    let _ = std::fs::remove_dir_all(s.root());
}

#[test]
fn a_coin_listed_later_there_has_figures_from_that_day_on() {
    let (s, mut src) = (store("later"), Fake::new());
    let last = now() / H * H;
    s.merge("lighter", "SOL", "1h", &hours(last - 100 * DAY, last)).unwrap();
    src.since = last - 10 * DAY;
    let a = figures(&s, &src, AT, &both(1.0), &mut |_, _| {}, &src.cancel).unwrap();
    assert!(a.none.is_empty());
    let d = s.data("lighter", "SOL", "1h").unwrap();
    assert_eq!(d.x["buy"].iter().position(|x| !x.is_nan()), Some(d.n - 1 - 240));
    // what lies before its first day was asked for once
    src.calls.take();
    figures(&s, &src, AT, &both(1.0), &mut |_, _| {}, &src.cancel).unwrap();
    assert!(src.calls.borrow().iter().all(|c| c.2 - c.1 <= H), "{:?}", src.calls.borrow());
    let _ = std::fs::remove_dir_all(s.root());
}
