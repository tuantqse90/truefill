//! The paper engine against the tester. A paper bot fed bars a few at a time must end exactly where one test of
//! the same bot on the same bars ends: same trades, same net to the cent. Also: a restart in the middle, a venue
//! that fails for a while, stop / start again / delete, and the loss limit.
//!
//! No network: the venue is a fake that holds the sample market (SOL on Lighter, 1h, 9,600 bars) and the clock is
//! the test's own. It needs the package's Python environment (`.venv`, see README.md "Build and run").

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::Arc;

use serde_json::{json, Value};
use truefill_data::{Bar, Error, Market, Venue};
use truefill_host::cmd::paper;
use truefill_host::{dispatch, Config, Host};

const STEP: i64 = 3_600_000;
const START: usize = 9_000;

/// The sample market as a venue. Like a real one it also hands over the bar that is still forming (unfinished),
/// whatever `to` says: the engine must never keep it.
struct Fake {
    bars: Vec<Bar>,
    funding: Vec<(i64, f64)>,
    now: Arc<AtomicI64>,
    down: AtomicBool,
    /// The venue has banned this address until then (0 = it has not).
    banned_until: AtomicI64,
    candle_calls: AtomicUsize,
    /// How long after it charged the venue shows a funding record (0 = at once).
    funding_late: AtomicI64,
    /// How long after the charge the second half of a payment is listed: a stock's dividend beside the regular one (0 = with it).
    second_late: AtomicI64,
}

impl Venue for Fake {
    fn id(&self) -> &'static str { "lighter" }
    fn name(&self) -> &'static str { "Lighter" }
    fn timeframes(&self) -> &'static [&'static str] { &["1m", "5m", "15m", "1h", "4h", "1d"] }
    fn markets(&self) -> Result<Vec<Market>, Error> { Ok(Vec::new()) }
    fn candles(&self, _symbol: &str, _tf: &str, from: i64, _to: i64, on_page: &mut dyn FnMut(&[Bar]) -> bool) -> Result<(), Error> {
        self.candle_calls.fetch_add(1, Ordering::Relaxed);
        if self.down.load(Ordering::Relaxed) { return Err(Error::Offline("the fake venue is off".into())); }
        let now = self.now.load(Ordering::Relaxed);
        let until = self.banned_until.load(Ordering::Relaxed);
        if now < until { return Err(Error::Banned { venue: "lighter".into(), until_ms: until }); }
        let mut page: Vec<Bar> = self.bars.iter().copied().filter(|b| b.t >= from && b.t <= now).collect();
        if let Some(b) = page.last_mut() { if b.t + STEP > now { b.h = b.o; b.l = b.o; b.c = b.o; b.v = 0.0; } }
        for chunk in page.chunks(50) { if !on_page(chunk) { break; } }
        Ok(())
    }
    fn funding(&self, _symbol: &str, from: i64, to: i64) -> Result<Vec<(i64, f64)>, Error> {
        if self.down.load(Ordering::Relaxed) { return Err(Error::Offline("the fake venue is off".into())); }
        let now = self.now.load(Ordering::Relaxed);
        // a payment is filed one minute before the venue charges it: it is not there before the charge
        let late = self.funding_late.load(Ordering::Relaxed);
        Ok(self.funding.iter().copied().filter(|e| e.0 >= from && e.0 <= to && e.0 + 60_000 + late <= now)
            .map(|e| if e.0 + 60_000 + self.second_late.load(Ordering::Relaxed) <= now { e } else { (e.0, e.1 / 2.0) }).collect())
    }
    fn reach(&self, _tf: &str) -> Option<i64> { None }
}

fn open(root: &PathBuf) -> Arc<Host> {
    let python = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(if cfg!(windows) { "../../.venv/Scripts/python.exe" } else { "../../.venv/bin/python" });
    assert!(python.exists(), "the test runs bots: make the Python environment first (README.md, Build and run)");
    Host::open(Config { root: root.clone(), python, pythonpath: None }).expect("the data folder can be made")
}

fn call(h: &Arc<Host>, cmd: &str, args: Value) -> Value {
    let a = dispatch(h, cmd, args);
    assert!(a["ok"] == true, "{cmd}: {a}");
    a["result"].clone()
}

/// A fresh app folder whose store holds the first 9,000 bars of the sample, the fake venue that holds all of
/// them, and the clock, standing just after bar 8,999 closed.
struct World {
    root: PathBuf,
    h: Arc<Host>,
    fake: Fake,
    now: Arc<AtomicI64>,
    all: Vec<Bar>,
    funding: Vec<(i64, f64)>,
}

impl World {
    fn new(name: &str) -> World {
        let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("paper-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let h = open(&root);
        let all = h.store.bars("lighter", "SOL", "1h").unwrap();
        assert_eq!(all.len(), 9_600, "the sample market");
        let funding = h.store.funding("lighter", "SOL").unwrap();
        let series: Vec<(String, Vec<(i64, f64)>)> = h.store.series_keys("lighter", "SOL").into_iter().map(|k| { let p = h.store.series("lighter", "SOL", &k).unwrap(); (k, p) }).collect();
        h.store.remove("lighter", "SOL", None).unwrap();
        h.store.merge("lighter", "SOL", "1h", &all[..START]).unwrap();
        h.store.merge_funding("lighter", "SOL", &funding.iter().copied().filter(|e| e.0 < all[START].t).collect::<Vec<_>>()).unwrap();
        for (k, p) in &series { h.store.merge_series("lighter", "SOL", k, p).unwrap(); }
        assert_eq!(h.store.bars("lighter", "SOL", "1h").unwrap().len(), START);
        let now = Arc::new(AtomicI64::new(all[START - 1].t + STEP + 5_000));
        let fake = Fake { bars: all.clone(), funding: funding.clone(), now: now.clone(), down: AtomicBool::new(false), banned_until: AtomicI64::new(0), candle_calls: AtomicUsize::new(0), funding_late: AtomicI64::new(0), second_late: AtomicI64::new(0) };
        let w = World { root, h, fake, now, all, funding };
        w.by_hand();
        w
    }
    /// The engine without its loop, on the test's clock. Called before any `paper.*` command, so the real loop
    /// (real venues) never starts.
    fn by_hand(&self) {
        let clock = self.now.clone();
        paper::drive(&self.h, move || clock.load(Ordering::Relaxed));
    }
    /// Quit and open again: everything in memory is gone, the engine reads its bots from disk.
    fn restart(&mut self) {
        self.h = open(&self.root);
        self.by_hand();
    }
    /// Move the clock to just after bar `k - 1` closed (bars `..k` are closed) and let the engine take a pass.
    fn feed_to(&self, k: usize) {
        self.now.store(self.all[k - 1].t + STEP + 5_000, Ordering::Relaxed);
        paper::advance(&self.h, &self.fake);
    }
    /// The app was closed until just after bar `k - 1` closed; nothing is fetched yet.
    fn opened_at(&mut self, k: usize) {
        self.now.store(self.all[k - 1].t + STEP + 5_000, Ordering::Relaxed);
        self.restart();
    }
    fn bot(&self, id: &str) -> paper::Bot { self.h.state::<paper::Paper>().bots.lock().unwrap().get(id).cloned().expect("the bot is there") }
    fn row(&self, id: &str) -> Value {
        call(&self.h, "paper.list", json!({}))["bots"].as_array().unwrap().iter().find(|b| b["id"] == id).cloned().expect("the bot is listed")
    }
    fn done(self) { drop(self.h); let _ = std::fs::remove_dir_all(&self.root); }
}

fn cents(x: f64) -> i64 { (x * 100.0).round() as i64 }

/// One stretch of a paper bot against one test: the same trades, the same equity at every bar, the same net.
fn same_as_test(seg: &paper::Seg, test: &Value, what: &str) {
    let want = test["all"]["trades"].as_array().unwrap();
    assert_eq!(seg.trades.len(), want.len(), "{what}: how many trades");
    for (a, b) in seg.trades.iter().zip(want) {
        for k in ["side", "t_in", "t_out", "why", "i", "j"] { assert_eq!(a[k], b[k], "{what}: {k} of a trade"); }
        for k in ["inp", "out", "q", "net", "fee", "fund"] { assert_eq!(cents(a[k].as_f64().unwrap()), cents(b[k].as_f64().unwrap()), "{what}: {k} of a trade, to the cent"); }
        assert_eq!(a, b, "{what}: a trade, every figure");
    }
    assert_eq!(cents(seg.net), cents(test["all"]["net"].as_f64().unwrap()), "{what}: net to the cent");
    // the test's answer carries its equity in cents
    let eq: Vec<i64> = test["all"]["eq"].as_array().unwrap().iter().map(|x| cents(x.as_f64().unwrap())).collect();
    assert_eq!(seg.eq.iter().map(|x| cents(*x)).collect::<Vec<_>>(), eq, "{what}: equity at every bar, to the cent");
    assert_eq!(seg.ts.len(), eq.len(), "{what}: one bar time for every equity");
}

/// Feed bars `START..9600` in uneven steps. `at(k, to)` runs before each pass (bars `k..to` are about to arrive).
fn feed_all(w: &mut World, mut at: impl FnMut(&mut World, usize, usize)) -> usize {
    let strides = [1, 1, 2, 5, 13, 1, 40, 3, 24, 7, 1, 19];
    let (mut k, mut n) = (START, 0);
    while k < w.all.len() {
        let to = (k + strides[n % strides.len()]).min(w.all.len());
        at(w, k, to);
        w.feed_to(to);
        k = to;
        n += 1;
    }
    n
}

fn start(w: &World, extra: Value) -> (String, i64) {
    let mut args = json!({ "file": "ma_cross.py", "cap": 10_000.0 });
    for (k, v) in extra.as_object().unwrap() { args[k] = v.clone(); }
    let s = call(&w.h, "paper.start", args);
    let (id, t0) = (s["id"].as_str().unwrap().to_string(), s["bot"]["t0"].as_i64().unwrap());
    // the bar that is forming when it starts is not traded: its first bar is the next one
    assert_eq!(t0, w.all[START + 1].t);
    assert_eq!(s["bot"]["state"], "running");
    (id, t0)
}

/// The store was rebuilt bar for bar: it holds the sample again, and the sample's golden figure comes out of it.
fn store_is_the_sample(w: &World) {
    assert_eq!(w.h.store.bars("lighter", "SOL", "1h").unwrap(), w.all, "the bars fetched are the sample's, none unfinished");
    assert_eq!(w.h.store.funding("lighter", "SOL").unwrap(), w.funding, "the funding fetched is the sample's");
    let golden = call(&w.h, "test.run", json!({ "file": "ma_cross.py" }));
    assert_eq!((cents(golden["all"]["net"].as_f64().unwrap()), golden["all"]["n"].as_u64().unwrap()), (506_673, 118), "MaCross 15 / 140 on the sample");
}

#[test]
fn paper_equals_the_tester() {
    let mut w = World::new("plain");
    let (id, t0) = start(&w, json!({}));
    // a second bot on the same market, with other settings and other money: it shares the first one's bars
    let other = json!({ "fast": 5, "slow": 40 });
    let (id2, _) = start(&w, json!({ "params": other, "cap": 2_500.0 }));
    let passes = feed_all(&mut w, |_, _, _| {});
    let b = w.bot(&id);
    assert_eq!((b.state.as_str(), b.segs.len(), b.bars()), ("running", 1, 9_600 - START - 1));
    let test = call(&w.h, "test.run", json!({ "file": "ma_cross.py", "from": t0, "cap": 10_000.0 }));
    assert!(test["all"]["trades"].as_array().unwrap().len() >= 5, "the stretch holds trades to compare");
    same_as_test(&b.segs[0], &test, "paper against one test of the same bars");
    let test2 = call(&w.h, "test.run", json!({ "file": "ma_cross.py", "from": t0, "cap": 2_500.0, "params": other }));
    assert_ne!(test2["all"]["n"], test["all"]["n"], "the second bot trades differently");
    same_as_test(&w.bot(&id2).segs[0], &test2, "the second bot against its own test");
    store_is_the_sample(&w);
    // one fetch per market per bar however many bots share it, and a notification for the fills
    assert_eq!(w.fake.candle_calls.load(Ordering::Relaxed), passes, "one candle call a pass for the two bots");
    let ev = w.h.events(0);
    let kinds = |k: &str| ev["events"].as_array().unwrap().iter().filter(|e| e["kind"] == k).count();
    assert!(kinds("paper") >= 50 && kinds("notify") >= 5, "the window hears about bars and fills: {} paper, {} notify", kinds("paper"), kinds("notify"));
    // the account's figures are the tester's: its value is the equity at the last close
    let row = w.row(&id);
    assert_eq!(cents(row["value"].as_f64().unwrap()), cents(*b.segs[0].eq.last().unwrap()));
    let sum = call(&w.h, "paper.summary", json!({}));
    assert_eq!(sum["running"], 2);
    assert!(sum["title"].as_str().unwrap().contains('$'));
    w.done();
}

/// Lighter shows the funding it charged on the hour a few seconds later than the candle (measured 11 Dec 2026: not
/// there 3 s after the hour, there at 10 s). A bot takes a bar in only once the payment charged at its close is in
/// the store, also when it is catching up; a record that never comes is waited for three times, then the bar is
/// taken in without it and the figures take the payment in when it does come.
#[test]
fn funding_that_comes_after_the_candle_is_waited_for() {
    let w = World::new("late");
    let often = json!({ "fast": 5, "slow": 40 });
    let (id, t0) = start(&w, json!({ "params": often }));
    let taken = |w: &World| w.bot(&id).segs.last().and_then(|s| s.ts.last().copied());
    let pass = |w: &World, at: i64| { w.now.store(at, Ordering::Relaxed); paper::advance(&w.h, &w.fake); };
    let (first, away, never, end) = (START + 2, START + 30, START + 60, START + 140);
    w.fake.funding_late.store(8_000, Ordering::Relaxed);
    for k in first..end {
        // bar k - 1 has just closed
        let (bar, close) = (w.all[k - 1].t, w.all[k - 1].t + STEP);
        if k == never { w.fake.funding_late.store(1_000_000_000, Ordering::Relaxed); }
        // the app was not looking for two bars
        if k == away || k == away + 1 { continue; }
        pass(&w, close + 3_000);
        assert_ne!(taken(&w), Some(bar), "bar {k}: taken in 3 s after its close, before its funding was there");
        // a bot that is catching up takes in the bars it missed, and stops before the one that waits for its funding
        if k == away + 2 { assert_eq!(taken(&w), Some(w.all[k - 2].t), "catching up: every bar but the newest"); }
        if k == never {
            // asked again three times (5, 15 and 30 s apart), then it goes on without the payment
            pass(&w, close + 9_000);
            pass(&w, close + 25_000);
            assert_ne!(taken(&w), Some(bar), "the bar whose funding never came: still waited for after two more asks");
            pass(&w, close + 56_000);
            assert_eq!(taken(&w), Some(bar), "the bar whose funding never came: taken in after the last ask");
            let want = close - 60_000;
            assert!(!w.h.store.funding("lighter", "SOL").unwrap().iter().any(|e| e.0 == want), "that payment is not in the store");
            // the venue shows it later: the next fetch brings it and the bot's figures take it in
            w.fake.funding_late.store(8_000, Ordering::Relaxed);
        } else {
            pass(&w, close + 9_000);
            assert_eq!(taken(&w), Some(bar), "bar {k}: taken in once its funding was there");
        }
    }
    let b = w.bot(&id);
    let last = w.all[end - 2].t;
    assert_eq!((b.state.as_str(), b.segs.len(), b.segs[0].ts.last().copied()), ("running", 1, Some(last)));
    let upto = |e: &(i64, f64)| e.0 <= last + STEP - 60_000;
    assert_eq!(w.h.store.funding("lighter", "SOL").unwrap().iter().copied().filter(upto).collect::<Vec<_>>(), w.funding.iter().copied().filter(upto).collect::<Vec<_>>(), "every payment is in the store in the end");
    let test = call(&w.h, "test.run", json!({ "file": "ma_cross.py", "from": t0, "to": last, "cap": 10_000.0, "params": often }));
    assert!(test["all"]["trades"].as_array().unwrap().len() >= 5, "the stretch holds trades to compare");
    assert!(test["all"]["fund"].as_f64().unwrap().abs() > 0.0, "and funding was paid in it");
    same_as_test(&b.segs[0], &test, "paper with funding that came late against the test");
    w.done();
}

#[test]
fn a_restart_in_the_middle_changes_nothing() {
    let mut w = World::new("restart");
    let (id, t0) = start(&w, json!({}));
    let mut seen = 0;
    feed_all(&mut w, |w, k, to| {
        if k < 9_300 && to >= 9_300 {
            let before = w.bot(&id);
            w.restart();
            let after = w.bot(&id);
            assert_eq!((after.state.as_str(), after.bars(), after.segs[0].trades.len()), ("running", before.bars(), before.segs[0].trades.len()), "the bot came back from disk as it was");
            assert_eq!(after.segs[0].eq, before.segs[0].eq);
            seen += 1;
        }
    });
    assert_eq!(seen, 1);
    let b = w.bot(&id);
    let test = call(&w.h, "test.run", json!({ "file": "ma_cross.py", "from": t0, "cap": 10_000.0 }));
    same_as_test(&b.segs[0], &test, "after a restart");
    store_is_the_sample(&w);
    w.done();
}

#[test]
fn a_venue_that_fails_makes_bots_wait_then_they_catch_up() {
    let mut w = World::new("offline");
    let (id, t0) = start(&w, json!({}));
    let (mut waited, mut frozen) = (0, None);
    feed_all(&mut w, |w, k, to| {
        let off = to > 9_200 && to <= 9_420;
        w.fake.down.store(off, Ordering::Relaxed);
        if k > 9_200 && k <= 9_420 {
            // the pass before this one failed: the bot waits, with the reason, and has taken nothing in since
            let row = w.row(&id);
            assert_eq!(row["state"], "waiting", "{row}");
            assert!(row["why"].as_str().unwrap().contains("fake venue is off"));
            let list = call(&w.h, "paper.list", json!({}));
            assert_eq!((list["offline"][0]["venue"].as_str(), list["offline"][0]["bots"].as_u64()), (Some("lighter"), Some(1)));
            let bars = w.bot(&id).bars();
            assert_eq!(*frozen.get_or_insert(bars), bars, "nothing is filled while the venue is off");
            waited += 1;
        }
    });
    assert!(waited >= 5, "the venue was off for several passes");
    let row = w.row(&id);
    assert_eq!(row["state"], "running");
    assert_eq!(call(&w.h, "paper.list", json!({}))["offline"].as_array().unwrap().len(), 0);
    let b = w.bot(&id);
    assert!(b.bars() > frozen.unwrap());
    let test = call(&w.h, "test.run", json!({ "file": "ma_cross.py", "from": t0, "cap": 10_000.0 }));
    same_as_test(&b.segs[0], &test, "after the venue came back");
    store_is_the_sample(&w);
    w.done();
}

#[test]
fn stop_start_again_delete() {
    let w = World::new("stop");
    let (id, t0) = start(&w, json!({}));
    for k in [9_050, 9_120, 9_200] { w.feed_to(k); }
    // stop: what the tester says for the bars so far stands, the position closed at the last close
    let list = call(&w.h, "paper.stop", json!({ "id": id }));
    let row = list["bots"][0].clone();
    assert_eq!((row["state"].as_str(), row["position"].is_null()), (Some("stopped"), true));
    let b = w.bot(&id);
    let first = call(&w.h, "test.run", json!({ "file": "ma_cross.py", "from": t0, "to": w.all[9_199].t, "cap": 10_000.0 }));
    same_as_test(&b.segs[0], &first, "the stretch before the stop");
    assert_eq!(cents(row["value"].as_f64().unwrap()), cents(10_000.0 + b.segs[0].net));
    // a stopped bot takes no bars in
    w.feed_to(9_260);
    assert_eq!(w.bot(&id).bars(), b.bars());
    // start again: a new stretch from the next bar with the balance it had; each stretch is one run of the tester
    let list = call(&w.h, "paper.again", json!({ "id": id }));
    assert_eq!(list["bots"][0]["state"], "running");
    for k in [9_300, 9_480, 9_600] { w.feed_to(k); }
    let b = w.bot(&id);
    assert_eq!(b.segs.len(), 2);
    assert_eq!(b.segs[1].t0, w.all[9_261].t);
    assert_eq!(cents(b.segs[1].cap), cents(10_000.0 + b.segs[0].net));
    let second = call(&w.h, "test.run", json!({ "file": "ma_cross.py", "from": b.segs[1].t0, "cap": b.segs[1].cap }));
    same_as_test(&b.segs[1], &second, "the stretch after starting again");
    // one bot: the screen's answer holds the bars, both stretches' trades and the orders
    let one = call(&w.h, "paper.get", json!({ "id": id }));
    assert_eq!(one["bars"]["trades"].as_array().unwrap().len(), b.segs[0].trades.len() + b.segs[1].trades.len());
    assert!(one["orders"].as_array().unwrap().len() >= one["closed"].as_array().unwrap().len());
    assert_eq!(one["bars"]["eq"].as_array().unwrap().len(), one["bars"]["n"].as_u64().unwrap() as usize);
    // delete: gone from the account and from the disk
    let (state, code) = (w.root.join(format!("paper/{id}.json")), w.root.join(format!("paper/{id}.py")));
    assert!(state.exists() && code.exists());
    let list = call(&w.h, "paper.delete", json!({ "id": id }));
    assert_eq!(list["bots"].as_array().unwrap().len(), 0);
    assert!(!state.exists() && !code.exists(), "a deleted bot's files are gone");
    assert_eq!(dispatch(&w.h, "paper.get", json!({ "id": id }))["error"]["code"], "not_found");
    w.done();
}

/// Feed one bar at a time from `k` until `until` says so; the number of the first bar not yet closed.
fn feed_until(w: &World, mut k: usize, what: &str, until: impl Fn(&paper::Bot) -> bool, id: &str) -> usize {
    loop {
        assert!(k < w.all.len(), "the sample ran out before {what}");
        k += 1;
        w.feed_to(k);
        if until(&w.bot(id)) { return k; }
    }
}

#[test]
fn pause_resume_and_close_position_by_hand() {
    let mut w = World::new("hands");
    let (id, t0) = start(&w, json!({}));
    w.feed_to(START + 2);
    if w.bot(&id).open().is_none() {
        let no = dispatch(&w.h, "paper.close", json!({ "id": id }));
        assert_eq!((no["error"]["code"].as_str(), no["error"]["message"].as_str()), (Some("bad_request"), Some("MaCross holds nothing now.")));
    }
    // ---- close position: what it holds ends at the last close, exactly as a test up to that bar ends it
    let k = feed_until(&w, START + 2, "the bot held something", |b| b.open().is_some(), &id);
    let held = w.bot(&id);
    let last = *held.segs[0].ts.last().unwrap();
    assert_eq!(last, w.all[k - 1].t);
    let list = call(&w.h, "paper.close", json!({ "id": id }));
    let row = list["bots"][0].clone();
    assert_eq!((row["state"].as_str(), row["paused"].as_bool(), row["position"].is_null()), (Some("running"), Some(false), true), "{row}");
    let b = w.bot(&id);
    assert_eq!((b.segs[0].hands.clone(), b.segs[0].done), (vec![(last, "close".to_string())], 1));
    let by_hand = b.segs[0].trades.last().unwrap().clone();
    let test = call(&w.h, "test.run", json!({ "file": "ma_cross.py", "from": t0, "to": last, "cap": 10_000.0 }));
    let mut want = test["all"]["trades"].as_array().unwrap().clone();
    assert_eq!(want.last().unwrap()["why"], "End");
    want.last_mut().unwrap()["why"] = json!("By hand");
    assert_eq!(b.segs[0].trades, want, "the trades are the test's, the open one closed at the same close");
    assert_eq!((by_hand["out"].as_f64(), by_hand["t_out"].as_i64()), (Some(w.all[k - 1].c), Some(last)));
    assert_eq!(cents(b.segs[0].net), cents(test["all"]["net"].as_f64().unwrap()));
    assert_eq!(cents(row["value"].as_f64().unwrap()), cents(10_000.0 + b.segs[0].net), "its value is the balance after the closing fee");
    assert_eq!(b.segs[0].eq[..b.segs[0].eq.len() - 1], held.segs[0].eq[..held.segs[0].eq.len() - 1], "nothing before that bar moved");
    // the bot goes on, and the trade it was made to close stays as it is in every later run
    let k = feed_until(&w, k, "it held something again", |b| b.open().is_some(), &id);
    let b = w.bot(&id);
    assert_eq!(b.segs[0].trades.iter().filter(|t| t["why"] == "By hand").collect::<Vec<_>>(), vec![&by_hand]);
    assert!(b.open().unwrap()["t_in"].as_i64().unwrap() > last, "what it holds now was opened after the close by hand");

    // ---- pause: it is shown no new bar; what it holds keeps its stop and take
    let paused_at = *b.segs[0].ts.last().unwrap();
    let list = call(&w.h, "paper.pause", json!({ "all": true }));
    assert_eq!((list["bots"][0]["paused"].as_bool(), list["bots"][0]["state"].as_str()), (Some(true), Some("running")));
    assert_eq!(call(&w.h, "paper.pause", json!({ "id": id }))["bots"][0]["paused"], true, "pausing twice is pausing once");
    assert_eq!(w.bot(&id).segs[0].hands.len(), 2);
    let k = feed_until(&w, k, "its stop or take closed what it held", |b| b.open().is_none(), &id);
    let b = w.bot(&id);
    let out = b.segs[0].trades.last().unwrap();
    assert!(matches!(out["why"].as_str(), Some("Stop" | "Take")), "a paused bot closes nothing itself: {out}");
    let n = b.segs[0].trades.len();
    w.feed_to(k + 80);
    let b = w.bot(&id);
    assert_eq!((b.segs[0].trades.len(), b.open().is_none()), (n, true), "nothing new while it is paused");
    assert_eq!(*b.segs[0].ts.last().unwrap(), w.all[k + 79].t, "the bars are still taken in");

    // ---- quit and open again: what was done by hand is kept
    w.restart();
    assert_eq!(w.row(&id)["paused"], true);
    w.feed_to(k + 90);
    assert_eq!((w.bot(&id).segs[0].trades.len(), w.bot(&id).segs[0].hands.len()), (n, 2));

    // ---- resume: it is shown bars again from the next one
    let resumed_at = *w.bot(&id).segs[0].ts.last().unwrap();
    assert_eq!(call(&w.h, "paper.resume", json!({ "id": id }))["bots"][0]["paused"], false);
    w.feed_to(w.all.len());
    let b = w.bot(&id);
    let ins: Vec<i64> = b.segs[0].trades.iter().map(|t| t["t_in"].as_i64().unwrap()).collect();
    assert!(!ins.iter().any(|t| *t > paused_at && *t <= resumed_at), "no order while it was paused: {ins:?}");
    assert!(ins.iter().any(|t| *t > resumed_at), "it trades again after it was resumed");
    assert_eq!(b.segs[0].trades.iter().filter(|t| t["why"] == "By hand").collect::<Vec<_>>(), vec![&by_hand]);
    assert_eq!(b.segs[0].done, 3);
    w.done();
}

/// The app was closed for days and a button is pressed before the bot has taken in what it missed: the press counts from
/// now. It once counted from the last bar the bot had seen, so a morning's Pause held for the whole night before it.
#[test]
fn a_button_pressed_while_bars_are_missing_counts_from_now() {
    let mut w = World::new("latepause");
    let (id, t0) = start(&w, json!({}));
    w.feed_to(9_050);
    let upto = |w: &World, k: usize| call(&w.h, "test.run", json!({ "file": "ma_cross.py", "from": t0, "to": w.all[k - 1].t, "cap": 10_000.0 }));

    // ---- pause: shown at once, the missed bars are run as they would have been
    w.opened_at(9_200);
    let row = call(&w.h, "paper.pause", json!({ "id": id }))["bots"][0].clone();
    assert_eq!((row["paused"].as_bool(), row["behind"].as_bool(), row["last_bar"].as_i64()), (Some(true), Some(true), Some(w.all[9_049].t)), "{row}");
    w.feed_to(9_200);
    let b = w.bot(&id);
    same_as_test(&b.segs[0], &upto(&w, 9_200), "the bars it missed, taken in before the pause");
    assert_eq!((b.segs[0].hands.clone(), b.segs[0].done, b.paused()), (vec![(w.all[9_199].t, "pause".to_string())], 1, true));
    assert_eq!(w.row(&id)["behind"], false);
    w.feed_to(9_260);
    let n = w.bot(&id).segs[0].trades.iter().filter(|t| t["t_in"].as_i64() > Some(w.all[9_200].t)).count();
    assert_eq!(n, 0, "and from then on it opens nothing");
    w.done();
}

/// Close position pressed while the bot is behind and its venue does not answer: at the last close there is now, of what
/// it holds now, never at the price of the hour the app was closed.
#[test]
fn close_position_pressed_while_bars_are_missing_closes_at_the_price_of_now() {
    // what the bot does on its own, to know when it holds something
    let w = World::new("lateclose-plain");
    let (id, _) = start(&w, json!({}));
    w.feed_to(w.all.len());
    let plain: Vec<(i64, i64)> = w.bot(&id).segs[0].trades.iter().map(|t| (t["t_in"].as_i64().unwrap(), t["t_out"].as_i64().unwrap())).collect();
    let at = |t: i64| w.all.partition_point(|b| b.t < t);
    let long: Vec<(usize, usize)> = plain.iter().map(|(a, b)| (at(*a), at(*b))).filter(|(a, b)| b - a >= 6).collect();
    assert!(long.len() >= 2, "two trades that last six hours");
    let (first, second) = (long[0], long[1]);
    w.done();

    let mut w = World::new("lateclose");
    let (id, _) = start(&w, json!({}));
    w.feed_to(first.0 + 3);
    assert!(w.bot(&id).open().is_some());
    let late = second.0 + 3;
    w.fake.down.store(true, Ordering::Relaxed);
    w.opened_at(late);
    paper::advance(&w.h, &w.fake);
    let row = call(&w.h, "paper.close", json!({ "id": id }))["bots"][0].clone();
    assert_eq!((row["state"].as_str(), row["closing"].as_bool(), row["behind"].as_bool(), row["position"].is_null()), (Some("waiting"), Some(true), Some(true), false), "{row}");
    assert_eq!(call(&w.h, "paper.close", json!({ "id": id }))["bots"][0]["closing"], true);
    assert_eq!(w.bot(&id).segs[0].hands.len(), 1, "pressed twice is pressed once");
    w.fake.down.store(false, Ordering::Relaxed);
    call(&w.h, "paper.retry", json!({}));
    paper::advance(&w.h, &w.fake);
    let b = w.bot(&id);
    let out = b.segs[0].trades.last().unwrap();
    assert_eq!((out["why"].as_str(), out["t_in"].as_i64()), (Some("By hand"), Some(w.all[second.0].t)), "what it holds now is closed, the old trade ended by itself");
    assert_eq!((out["t_out"].as_i64(), out["out"].as_f64()), (Some(w.all[late - 1].t), Some(w.all[late - 1].c)));
    assert_eq!((w.row(&id)["closing"].as_bool(), b.segs[0].hands.clone()), (Some(false), vec![(w.all[late - 1].t, "close".to_string())]));
    // opened once more: nothing that was done changes
    let before = b.segs[0].trades.clone();
    w.restart();
    w.feed_to(late);
    assert_eq!(w.bot(&id).segs[0].trades, before);
    w.done();
}

#[test]
fn stopped_while_bars_are_missing_it_takes_them_in_first() {
    let mut w = World::new("latestop");
    let (id, t0) = start(&w, json!({}));
    w.feed_to(9_050);
    w.opened_at(9_200);
    let row = call(&w.h, "paper.stop", json!({ "all": true }))["bots"][0].clone();
    assert_eq!((row["state"].as_str(), row["stopping"].as_bool()), (Some("running"), Some(true)), "{row}");
    // quit in between: it is still told to stop
    w.restart();
    assert_eq!(w.row(&id)["stopping"], true);
    // the loop comes by later: the bars after the press are not taken in
    w.feed_to(9_300);
    let b = w.bot(&id);
    assert_eq!((b.state.as_str(), b.why.as_str(), b.last_bar()), ("stopped", "You stopped it", Some(w.all[9_199].t)));
    let test = call(&w.h, "test.run", json!({ "file": "ma_cross.py", "from": t0, "to": w.all[9_199].t, "cap": 10_000.0 }));
    same_as_test(&b.segs[0], &test, "the stretch up to the stop");
    // a venue that does not come back: stopped once more it stops where it stands
    call(&w.h, "paper.again", json!({ "id": id }));
    w.feed_to(9_320);
    let bars = w.bot(&id).bars();
    w.opened_at(9_400);
    assert_eq!(call(&w.h, "paper.stop", json!({ "id": id }))["bots"][0]["stopping"], true);
    let row = call(&w.h, "paper.stop", json!({ "id": id }))["bots"][0].clone();
    assert_eq!((row["state"].as_str(), row["stopping"].as_bool(), w.bot(&id).bars()), (Some("stopped"), Some(false), bars));
    w.done();
}

#[test]
fn the_loss_limit_stops_the_bot_at_the_bar_it_was_crossed() {
    let w = World::new("limit");
    // averages 5 / 40 are down 2% thirty bars into this stretch (and end it up: the limit, not the end, stops them)
    let params = json!({ "fast": 5, "slow": 40 });
    let (id, t0) = start(&w, json!({ "limit": 0.02, "params": params }));
    // every bar at once: the bar that crossed the floor is found, and nothing after it is traded
    w.feed_to(9_600);
    let b = w.bot(&id);
    assert_eq!(b.state, "stopped", "MaCross 5 / 40 loses 2% somewhere in these 600 bars");
    assert!(b.bars() < 100, "it stopped early: {} bars", b.bars());
    assert!(b.why.contains("2%"));
    let seg = &b.segs[0];
    let floor = 10_000.0 * 0.98;
    assert!(*seg.eq.last().unwrap() <= floor && seg.eq[..seg.eq.len() - 1].iter().all(|e| *e > floor), "it stopped at the first bar under the floor");
    let test = call(&w.h, "test.run", json!({ "file": "ma_cross.py", "from": t0, "to": *seg.ts.last().unwrap(), "cap": 10_000.0, "params": params }));
    same_as_test(seg, &test, "up to the bar the limit was crossed");
    assert!(call(&w.h, "paper.list", json!({}))["bots"][0]["position"].is_null(), "a stopped bot holds nothing");
    w.done();
}

#[test]
fn a_market_deleted_from_the_mac_stops_its_bots_not_the_venue() {
    let w = World::new("gone");
    let (id, _) = start(&w, json!({}));
    w.feed_to(9_050);
    assert_eq!(w.bot(&id).bars(), 9_050 - START - 1);
    w.h.store.remove("lighter", "SOL", Some("1h")).unwrap();
    w.feed_to(9_060);
    let row = w.row(&id);
    assert_eq!(row["state"], "failed", "{row}");
    assert!(row["why"].as_str().unwrap().contains(&format!("not on {} any more", truefill_host::ctx::HERE)));
    let list = call(&w.h, "paper.list", json!({}));
    assert_eq!(list["offline"].as_array().unwrap().len(), 0, "the venue answered: it is not shown as quiet");
    // what it had made stays; it can not start again without its market
    assert_eq!(w.bot(&id).bars(), 9_050 - START - 1);
    assert_eq!(dispatch(&w.h, "paper.again", json!({ "id": id }))["error"]["code"], "not_found");
    w.done();
}

#[test]
fn a_ban_is_waited_out_and_try_now_does_not_ask_inside_it() {
    let w = World::new("ban");
    let (id, t0) = start(&w, json!({}));
    w.feed_to(9_050);
    // the venue bans this address until bar 9,057 opens (the clock of `feed_to(k)` stands 5 s after bar k opened)
    let until = w.all[9_057].t;
    w.fake.banned_until.store(until, Ordering::Relaxed);
    w.feed_to(9_051);
    let list = call(&w.h, "paper.list", json!({}));
    assert_eq!((list["bots"][0]["state"].as_str(), list["offline"][0]["code"].as_str()), (Some("waiting"), Some("banned")));
    let asked = w.fake.candle_calls.load(Ordering::Relaxed);
    // bars close, the person presses Try now: nothing is asked before the time the venue named
    for k in [9_052, 9_054, 9_056] {
        w.feed_to(k);
        call(&w.h, "paper.retry", json!({ "venue": "lighter" }));
        paper::advance(&w.h, &w.fake);
    }
    assert_eq!(w.fake.candle_calls.load(Ordering::Relaxed), asked, "no call inside the ban");
    assert_eq!(w.bot(&id).bars(), 9_050 - START - 1);
    // the ban is over: it catches up
    w.feed_to(9_600);
    assert_eq!(w.row(&id)["state"], "running");
    let test = call(&w.h, "test.run", json!({ "file": "ma_cross.py", "from": t0, "cap": 10_000.0 }));
    same_as_test(&w.bot(&id).segs[0], &test, "after the ban");
    w.done();
}

/// A download hands its pages oldest first. Until it ends a bot would show a months-old bar's price as today's, so it
/// does not start; a market that is only being brought up to date is near enough.
#[test]
fn a_bot_waits_for_a_market_that_is_still_downloading() {
    let w = World::new("arriving");
    let key = json!({ "venue": "lighter", "symbol": "SOL", "tf": "1h" });
    let go = Arc::new(AtomicBool::new(false));
    let (end, item) = (go.clone(), key.clone());
    let job = w.h.jobs.start(&w.h, "download", json!({ "venue": "lighter", "why": "add", "items": [key] }), move |_, run| {
        run.progress(json!({ "phase": "candles", "share": 0.45, "items": [{ "market": item, "state": "running", "share": 0.45, "phase": "candles", "done": 9, "total": 20 }] }));
        while !end.load(Ordering::Relaxed) { std::thread::sleep(std::time::Duration::from_millis(5)); }
        Ok(json!({}))
    });
    while call(&w.h, "job.get", json!({ "id": job }))["progress"].is_null() { std::thread::sleep(std::time::Duration::from_millis(5)); }
    let problem = || call(&w.h, "paper.plan", json!({ "file": "ma_cross.py" }))["problem"].clone();
    assert!(problem().is_null(), "the last bar is an hour old: it may start");
    w.now.store(w.all[START - 1].t + 2_000 * STEP, Ordering::Relaxed);
    let p = problem();
    assert_eq!(p["code"], "arriving", "{p}");
    assert_eq!(p["message"], "SOL H1 is still downloading, 45% so far. The bot can start when it is here.");
    assert_eq!(dispatch(&w.h, "paper.start", json!({ "file": "ma_cross.py", "cap": 10_000.0 }))["error"]["code"], "not_found");
    go.store(true, Ordering::Relaxed);
    while call(&w.h, "job.get", json!({ "id": job }))["state"] == "running" { std::thread::sleep(std::time::Duration::from_millis(5)); }
    assert!(problem().is_null(), "no download runs any more: the engine itself fetches what is missing");
    w.done();
}

/// A bot on paper runs on the code it was started with, the helper files it imports included: what it did stays what
/// it was when one of them is changed, also after a restart.
#[test]
fn a_changed_helper_file_changes_no_paper_bot() {
    let mut w = World::new("helper");
    let bots = w.root.join("bots");
    let code = std::fs::read_to_string(bots.join("ma_cross.py")).unwrap();
    let code = code.replacen("from truefill import", "import my_tools\nfrom truefill import", 1).replace("ema(self.fast)", "ema(my_tools.FAST)").replace("ema(self.slow)", "ema(my_tools.SLOW)");
    std::fs::write(bots.join("shares.py"), code).unwrap();
    std::fs::write(bots.join("my_tools.py"), "FAST = 5\nSLOW = 40\n").unwrap();
    let (id, t0) = start(&w, json!({ "file": "shares.py" }));
    let (plain, _) = start(&w, json!({ "params": { "fast": 5, "slow": 40 } }));
    w.feed_to(START + 200);
    let before = w.bot(&id).segs[0].clone();
    assert!(before.trades.len() >= 3, "it traded: {}", before.trades.len());
    std::fs::write(bots.join("my_tools.py"), "FAST = 30\nSLOW = 200\n").unwrap();
    w.feed_to(START + 300);
    let after = w.bot(&id).segs[0].clone();
    assert_eq!(after.trades[..before.trades.len() - 1], before.trades[..before.trades.len() - 1], "what it had done");
    w.restart();
    w.feed_to(START + 400);
    std::fs::remove_file(bots.join("my_tools.py")).unwrap();
    w.feed_to(w.all.len());
    let (b, p) = (w.bot(&id), w.bot(&plain));
    assert_eq!((b.state.as_str(), b.segs[0].trades.len(), cents(b.segs[0].net)), ("running", p.segs[0].trades.len(), cents(p.segs[0].net)), "{}", b.error);
    // the bots folder holds the new file: a test of the bot is another thing from now on
    std::fs::write(bots.join("my_tools.py"), "FAST = 30\nSLOW = 200\n").unwrap();
    let test = call(&w.h, "test.run", json!({ "file": "shares.py", "from": t0, "cap": 10_000.0 }));
    assert_ne!(cents(test["all"]["net"].as_f64().unwrap()), cents(b.segs[0].net));
    // deleted, nothing of it is left
    call(&w.h, "paper.stop", json!({ "id": id }));
    call(&w.h, "paper.delete", json!({ "id": id }));
    assert!(!w.root.join(format!("paper/{id}.py")).exists() && !w.root.join(format!("paper/{id}")).exists());
    w.done();
}

/// Two payments of one minute (a stock and its dividend on Binance), the second listed 20 s after the first: the bot takes the bar in with
/// the first, the next question starts at that payment and not after it, and the bot's figures are the test's.
#[test]
fn a_second_payment_listed_later_is_taken_in_with_the_next_bar() {
    let w = World::new("second");
    let often = json!({ "fast": 5, "slow": 40 });
    let (id, t0) = start(&w, json!({ "params": often }));
    w.fake.second_late.store(20_000, Ordering::Relaxed);
    let end = START + 140;
    for k in START + 2..end {
        w.feed_to(k);
        let (at, all) = (w.all[k - 1].t + STEP - 60_000, w.h.store.funding("lighter", "SOL").unwrap());
        let n = all.binary_search_by_key(&at, |e| e.0).expect("the payment at this close is there");
        let real = |i: usize| w.funding[w.funding.binary_search_by_key(&all[i].0, |e| e.0).unwrap()].1;
        assert_eq!((all[n].1, all[n - 1].1), (real(n) / 2.0, real(n - 1)), "bar {k}: half of the newest, the whole of the one before");
    }
    // with the next bar, and nothing late any more, every payment is whole
    w.fake.second_late.store(0, Ordering::Relaxed);
    w.feed_to(end);
    let b = w.bot(&id);
    let to = b.segs[0].ts.last().copied().unwrap();
    assert_eq!(to, w.all[end - 1].t);
    let test = call(&w.h, "test.run", json!({ "file": "ma_cross.py", "from": t0, "to": to, "cap": 10_000.0, "params": often }));
    assert!(test["all"]["fund"].as_f64().unwrap().abs() > 0.0);
    same_as_test(&b.segs[0], &test, "paper with a second payment that came late against the test");
    w.done();
}

/// The note on the disk that all funding of the market was asked for. Paper takes in candles too: the note stays while their funding was
/// asked for as well, and goes when the funding on the disk ends days before them, so that the next download asks for what is missing.
#[test]
fn the_note_that_all_funding_is_there_stays_only_while_it_is_true() {
    let w = World::new("note");
    let first = w.all[0].t;
    let note = |w: &World| w.h.store.funding_from("lighter", "SOL").unwrap();
    w.h.store.note_funding_from("lighter", "SOL", Some(first)).unwrap();
    start(&w, json!({}));
    w.feed_to(START + 3);
    assert_eq!(w.h.store.bars("lighter", "SOL", "1h").unwrap().len(), START + 3);
    assert_eq!(note(&w), Some(first), "the candles came with their funding");
    w.done();

    let w = World::new("note-gone");
    w.h.store.remove("lighter", "SOL", None).unwrap();
    w.h.store.merge("lighter", "SOL", "1h", &w.all[..START]).unwrap();
    w.h.store.merge_funding("lighter", "SOL", &w.funding.iter().copied().filter(|e| e.0 < w.all[START - 100].t).collect::<Vec<_>>()).unwrap();
    w.h.store.note_funding_from("lighter", "SOL", Some(first)).unwrap();
    start(&w, json!({}));
    w.feed_to(START + 3);
    assert_eq!(w.h.store.bars("lighter", "SOL", "1h").unwrap().len(), START + 3);
    assert_eq!(note(&w), None, "100 hours without funding on the disk, and Paper asks two days back");
    w.done();
}
