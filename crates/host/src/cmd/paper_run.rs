//! The paper engine: the tester run forward.
//!
//! A paper bot is a copy of a bot's code, its parameters, its market, its paper money and the bar it started at.
//! When a bar has closed on the venue, the new candles and funding are fetched into the store and the bot is run
//! through its Python process on the stored bars from its start bar to the last closed one. What the tester says
//! for those bars IS the paper bot: same engine, same fees, fills at the next bar's open. The trades that were
//! not there the run before are the fills.
//!
//! Nothing here places, signs or sends an order anywhere. A venue is only ever asked for candles, funding and
//! its list of prices.
//!
//! * One fetch per market per bar, however many bots share the market. Never the bar that is still forming.
//! * A venue that fails marks its bots as waiting, with the reason. Nothing is filled on stale bars; when the
//!   venue answers again the bots take in every bar they missed.
//! * State is on disk (`paper/<id>.json` and the code copy `paper/<id>.py`): a bot goes on after a restart.
//! * A bot that is stopped and started again begins a new stretch with the balance it had: each stretch is one
//!   run of the tester.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use truefill_data::{self as data, Bar, Venue};

use crate::ctx::{now_ms, Fail, Host, Key};

/// How long after a bar closed the venue is asked for it.
const GRACE_MS: i64 = 3_000;
/// Binance's own candle is not final for some seconds after its minute: of 8 minutes of SOLUSDT asked again (31 Dec 2026) 5 changed after
/// 3 seconds, the close in 3 of them, 1 after 6 and none after 10. The other venues' were final at 3.
fn grace(venue: &str) -> i64 { if venue == "binance" { 10_000 } else { GRACE_MS } }
const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
/// When the venue does not have the bar that just closed yet, or the funding it charged at that close: ask again
/// after these pauses, then let it be. Lighter's funding record comes between 3 and 10 s after the hour (measured
/// 11 Dec 2026): later than its candle.
const AGAIN_MS: [i64; 3] = [5_000, 15_000, 30_000];
/// The live price of a venue is asked at most this often, and only while a screen wants it.
const LIVE_EVERY_MS: i64 = 15_000;
/// A live price older than this is not shown as live.
const LIVE_FRESH_MS: i64 = 60_000;

/// One stretch a bot ran without being stopped. Its figures are the tester's for the bars in `ts`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Seg {
    /// Open time of the first bar it may trade.
    pub t0: i64,
    /// The balance it began with.
    pub cap: f64,
    /// When it was stopped (clock time). Missing while it runs.
    #[serde(default)]
    pub end: Option<i64>,
    /// Open time of every bar taken in, and the equity at the close of each.
    #[serde(default)]
    pub ts: Vec<i64>,
    #[serde(default)]
    pub eq: Vec<f64>,
    /// The tester's trades, as it wrote them. A position still open is the last one, with `why = "End"`.
    #[serde(default)]
    pub trades: Vec<Value>,
    /// What the tester says the stretch made, the open position closed at the last close.
    #[serde(default)]
    pub net: f64,
    #[serde(default)]
    pub fees: f64,
    #[serde(default)]
    pub fund: f64,
    #[serde(default)]
    pub dd: f64,
    /// What the person did by hand in this stretch, in the order they did it: `(open time of the last bar that had
    /// closed then, "pause" | "resume" | "close" | "stop")`. The tester is given them with every run (`Session.run`
    /// `hands`); "stop" ends the stretch at that bar and is kept only when the bot had bars to take in first.
    #[serde(default)]
    pub hands: Vec<(i64, String)>,
    /// How many of them the figures above include.
    #[serde(default)]
    pub done: usize,
}

fn one() -> f64 { 1.0 }
fn yes() -> bool { true }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Bot {
    pub id: String,
    /// The bot file it was copied from, and the class in it.
    pub file: String,
    pub name: String,
    pub market: Key,
    /// The parameters it was started with (what the code does not say itself).
    pub params: Value,
    /// Every parameter as it runs, from the last run.
    #[serde(default)]
    pub values: Value,
    /// The paper money it was given.
    pub cap: f64,
    pub fee: f64,
    /// As in the tester: every order times this, funding charged or left out.
    #[serde(default = "one")]
    pub lev: f64,
    #[serde(default = "yes")]
    pub funding: bool,
    /// Stop the bot when a stretch has lost this share of what it began with. 0 = never.
    #[serde(default)]
    pub limit: f64,
    pub created: i64,
    /// `running`, `stopped` or `failed`.
    pub state: String,
    #[serde(default)]
    pub why: String,
    #[serde(default)]
    pub error: Value,
    pub segs: Vec<Seg>,
    /// What its newest saved test said when it was started.
    #[serde(default)]
    pub test: Value,
    #[serde(default)]
    pub log: Vec<Value>,
    #[serde(default)]
    pub printed: String,
    /// Counts the changes made by hand, so a run that began before one is thrown away.
    #[serde(skip)]
    pub gen: u64,
}

/// One fill: an entry or an exit of a trade.
#[derive(Clone, Debug, Serialize)]
pub struct Fill {
    pub t: i64,
    /// `in` or `out`.
    pub kind: &'static str,
    pub side: i64,
    pub price: f64,
    pub q: f64,
    pub net: Option<f64>,
    pub why: String,
    pub seg: usize,
}

fn f(v: &Value, k: &str) -> f64 { v[k].as_f64().unwrap_or(0.0) }

impl Bot {
    pub fn running(&self) -> bool { self.state == "running" }
    /// Running, but held back by hand: it is shown no new bar until it is resumed.
    pub fn paused(&self) -> bool {
        self.running() && self.seg().is_some_and(|s| s.hands.iter().filter(|x| x.1 == "pause" || x.1 == "resume").next_back().is_some_and(|x| x.1 == "pause"))
    }
    /// Told to do `what` ("close", "stop") and not there yet: it takes in the bars it missed first.
    pub fn told(&self, what: &str) -> bool {
        self.running() && self.seg().is_some_and(|s| s.hands.iter().skip(s.done).any(|x| x.1 == what))
    }
    /// Stopped by the person: what it holds is closed at the last close it took in.
    pub fn stop(&mut self, st: &Paper) {
        if let Some(s) = self.segs.last_mut() { s.end = Some(st.now()); }
        self.state = "stopped".into();
        self.why = "You stopped it".into();
        self.gen = st.next_gen();
    }
    pub fn step(&self) -> i64 { data::step_ms(&self.market.tf).unwrap_or(HOUR) }
    pub fn seg(&self) -> Option<&Seg> { self.segs.last() }
    /// Open time of the last bar taken in.
    pub fn last_bar(&self) -> Option<i64> { self.segs.iter().rev().find_map(|s| s.ts.last().copied()) }
    pub fn bars(&self) -> usize { self.segs.iter().map(|s| s.ts.len()).sum() }
    /// What it is worth at the last close: a running bot's open position at that price, a stopped one closed.
    pub fn value(&self) -> f64 {
        match self.seg() {
            None => self.cap,
            Some(s) if self.running() => s.eq.last().copied().unwrap_or(s.cap),
            Some(s) => s.cap + s.net,
        }
    }
    /// The position still open: the tester's last trade when it is `End` and the bot runs.
    pub fn open(&self) -> Option<&Value> {
        if !self.running() { return None; }
        self.seg()?.trades.last().filter(|t| t["why"] == "End")
    }
    /// Trades that are over, oldest first. The position a stop closed counts.
    pub fn closed(&self) -> Vec<(&Value, bool)> {
        let mut out = Vec::new();
        for (k, s) in self.segs.iter().enumerate() {
            let live = k + 1 == self.segs.len() && self.running();
            for t in &s.trades {
                let end = t["why"] == "End";
                if end && live { continue; }
                out.push((t, end));
            }
        }
        out
    }
    /// Every entry and exit, oldest first. The journal, the orders of one bot and the notifications are this list.
    pub fn fills(&self) -> Vec<Fill> {
        let step = self.step();
        let mut out = Vec::new();
        for (k, s) in self.segs.iter().enumerate() {
            let live = k + 1 == self.segs.len() && self.running();
            for t in &s.trades {
                let side = t["side"].as_i64().unwrap_or(0);
                out.push(Fill { t: t["t_in"].as_i64().unwrap_or(0), kind: "in", side, price: f(t, "inp"), q: f(t, "q"), net: None, why: String::new(), seg: k });
                let why = t["why"].as_str().unwrap_or("");
                let t_out = t["t_out"].as_i64().unwrap_or(0);
                if why == "End" {
                    // the tester closes what is open at the last close: real only once the bot was stopped there
                    if !live { out.push(Fill { t: t_out + step, kind: "out", side, price: f(t, "out"), q: f(t, "q"), net: Some(f(t, "net")), why: "Stopped".into(), seg: k }); }
                } else {
                    // a close by hand is at its bar's close, like a stop of the bot; the tester dates a trade by its bar's open
                    let at = if why == "By hand" { t_out + step } else { t_out };
                    out.push(Fill { t: at, kind: "out", side, price: f(t, "out"), q: f(t, "q"), net: Some(f(t, "net")), why: why.to_string(), seg: k });
                }
            }
        }
        out
    }
    /// Its value over time: `(time, value)` at the close of every bar taken in, and where a stop closed it.
    pub fn curve(&self) -> Vec<(i64, f64)> {
        let step = self.step();
        let mut out = Vec::with_capacity(self.bars() + self.segs.len());
        for s in &self.segs {
            for (t, e) in s.ts.iter().zip(&s.eq) { out.push((t + step, *e)); }
            if let Some(end) = s.end { out.push((end.max(s.ts.last().map(|t| t + step).unwrap_or(end)), s.cap + s.net)); }
        }
        out
    }
}

type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

enum Mode {
    Off,
    /// The app: real venues, the real clock, a loop of its own.
    Auto,
    /// Driven by hand (a test): the caller's clock, no loop, no pauses.
    Manual(Clock),
}

#[derive(Default)]
struct Feed {
    /// The closed bar the last good fetch reached.
    fetched: i64,
    /// Open time of the newest stored bar that has closed, as of that fetch.
    have: i64,
    tries: u32,
    next: i64,
    /// The closed bar funding was last asked for.
    fund_for: i64,
}

/// A venue that is not answering.
#[derive(Clone, Debug, Default)]
pub struct Link {
    pub since: i64,
    pub why: String,
    pub code: &'static str,
    next: i64,
    fails: u32,
}

#[derive(Default)]
struct Live {
    t: i64,
    tried: i64,
    px: HashMap<String, f64>,
}

/// Everything the paper engine keeps while the app is open.
pub struct Paper {
    pub bots: Mutex<BTreeMap<String, Bot>>,
    feeds: Mutex<HashMap<String, Feed>>,
    links: Mutex<HashMap<String, Link>>,
    live: Mutex<HashMap<String, Live>>,
    mode: Mutex<Mode>,
    busy: Mutex<BTreeSet<String>>,
    gates: Mutex<HashMap<String, Instant>>,
    asked: AtomicI64,
    gen: AtomicU64,
}

impl Default for Paper {
    fn default() -> Self {
        Paper { bots: Mutex::default(), feeds: Mutex::default(), links: Mutex::default(), live: Mutex::default(), mode: Mutex::new(Mode::Off), busy: Mutex::default(),
            gates: Mutex::default(), asked: AtomicI64::new(0), gen: AtomicU64::new(1) }
    }
}

impl Paper {
    pub fn now(&self) -> i64 {
        match &*self.mode.lock().unwrap() { Mode::Manual(c) => c(), _ => now_ms() }
    }
    pub fn by_hand(&self) -> bool { matches!(&*self.mode.lock().unwrap(), Mode::Manual(_)) }
    pub fn next_gen(&self) -> u64 { self.gen.fetch_add(1, Ordering::Relaxed) }
    /// The venue's trouble, when it has any.
    pub fn link(&self, venue: &str) -> Option<Link> { self.links.lock().unwrap().get(venue).cloned() }
    pub fn links(&self) -> Vec<(String, Link)> {
        let mut v: Vec<(String, Link)> = self.links.lock().unwrap().iter().map(|(k, l)| (k.clone(), l.clone())).collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    }
    /// A screen wants live prices: the loop fetches them for a while.
    pub fn want_live(&self) { self.asked.store(self.now(), Ordering::Relaxed); }
    /// The venue's price of a market, when it was heard less than a minute ago. Shown, never filled on.
    pub fn price(&self, venue: &str, symbol: &str) -> Option<(f64, i64)> {
        let now = self.now();
        let l = self.live.lock().unwrap();
        let v = l.get(venue)?;
        if now - v.t > LIVE_FRESH_MS { return None; }
        v.px.get(symbol).map(|p| (*p, v.t))
    }
    /// Forget the pauses of a venue, so the next pass asks it at once ("Try now"). Not when the venue itself named
    /// a time to stay away until: asking inside a ban makes the ban longer.
    pub fn hurry(&self, venue: &str) {
        if let Some(l) = self.links.lock().unwrap().get_mut(venue) {
            if l.code == "banned" || l.code == "limited" { return; }
            l.next = 0;
        }
        for (k, fd) in self.feeds.lock().unwrap().iter_mut() { if k.starts_with(&format!("{venue}/")) { fd.next = 0; } }
    }
    /// At most one call a second to a venue (none of the waiting when driven by hand).
    fn gate(&self, venue: &str) {
        if self.by_hand() { return; }
        let pace = Duration::from_millis(1_000);
        let wait = {
            let mut g = self.gates.lock().unwrap();
            let now = Instant::now();
            let at = g.get(venue).map(|t| *t + pace).filter(|t| *t > now).unwrap_or(now);
            g.insert(venue.to_string(), at);
            at - now
        };
        if !wait.is_zero() { std::thread::sleep(wait); }
    }
    /// The bar a press counts from: the last one that had closed. What the bot missed before it (the app was closed, the
    /// venue was away) is taken in as if nobody had pressed anything. The bar that closed a moment ago may still be on
    /// its way: then it is the one before it, the price the screen shows.
    pub fn pressed(&self, b: &Bot) -> i64 {
        let step = b.step();
        let closed = self.now().div_euclid(step) * step - step;
        let fetched = self.feed(&b.market, |fd| fd.fetched);
        if fetched >= closed - step { fetched.min(closed) } else { closed }
    }
    /// The bot has bars to take in before it stands at `t`. A market can have no bar for an hour nobody traded in:
    /// nothing is missing then.
    pub fn behind(&self, b: &Bot, t: i64) -> bool {
        let Some(s) = b.seg() else { return false };
        let last = s.ts.last().copied().unwrap_or(s.t0 - b.step());
        last < t && self.feed(&b.market, |fd| fd.fetched < t || last < fd.have)
    }
    fn feed<T>(&self, k: &Key, with: impl FnOnce(&mut Feed) -> T) -> T { with(self.feeds.lock().unwrap().entry(k.id()).or_default()) }
}

// ---- disk

pub fn save(h: &Host, b: &Bot) -> Result<(), Fail> { h.write(&format!("paper/{}.json", b.id), b) }

fn load(h: &Host, st: &Paper) {
    let mut found = BTreeMap::new();
    if let Ok(dir) = std::fs::read_dir(h.path("paper")) {
        for e in dir.flatten() {
            let Some(name) = e.file_name().to_str().map(String::from) else { continue };
            let Some(id) = name.strip_suffix(".json") else { continue };
            if let Some(b) = h.read::<Bot>(&format!("paper/{name}")) { if b.id == id && !b.segs.is_empty() { found.insert(b.id.clone(), b); } }
        }
    }
    let mut g = st.bots.lock().unwrap();
    for (id, b) in found { g.entry(id).or_insert(b); }
}

// ---- starting the engine

/// Start the paper engine: read the bots on disk and run the one background loop. The host's owner calls it when
/// the app opens; the first `paper.*` command calls it too. Calling it again does nothing.
pub fn resume(h: &Arc<Host>) {
    let st = h.state::<Paper>();
    {
        let mut m = st.mode.lock().unwrap();
        if !matches!(*m, Mode::Off) { return; }
        *m = Mode::Auto;
    }
    load(h, &st);
    let weak = Arc::downgrade(h);
    let _ = std::thread::Builder::new().name("paper".into()).spawn(move || loop {
        std::thread::sleep(Duration::from_millis(2_000));
        let Some(h) = weak.upgrade() else { break };
        let st = h.state::<Paper>();
        let venues: BTreeSet<String> = st.bots.lock().unwrap().values().filter(|b| b.running()).map(|b| b.market.venue.clone()).collect();
        // a venue nobody waits on any more has no trouble worth showing
        st.links.lock().unwrap().retain(|k, _| venues.contains(k));
        for id in venues {
            if st.busy.lock().unwrap().contains(&id) { continue; }
            let h2 = h.clone();
            // each venue in a thread of its own: one that hangs does not hold the others' bars back
            let _ = std::thread::Builder::new().name(format!("paper-{id}")).spawn(move || { if let Some(v) = data::venue(&id) { turn(&h2, v.as_ref(), true); } });
        }
    });
}

/// Read the bots on disk and run NO loop: the caller moves the clock and calls [`advance`] itself. For tests.
pub fn drive(h: &Arc<Host>, clock: impl Fn() -> i64 + Send + Sync + 'static) {
    let st = h.state::<Paper>();
    *st.mode.lock().unwrap() = Mode::Manual(Arc::new(clock));
    load(h, &st);
}

/// One pass over the bots of this venue: fetch the bars that closed since the last pass, run the bots that are
/// behind. The loop calls it with the real venues; a test with a fake one.
pub fn advance(h: &Arc<Host>, v: &dyn Venue) { turn(h, v, false) }

struct Busy<'a>(&'a Paper, String);
impl Drop for Busy<'_> { fn drop(&mut self) { self.0.busy.lock().unwrap().remove(&self.1); } }

fn turn(h: &Arc<Host>, v: &dyn Venue, live: bool) {
    let st = h.state::<Paper>();
    if !st.busy.lock().unwrap().insert(v.id().to_string()) { return; }
    let _busy = Busy(&st, v.id().to_string());
    pass(h, &st, v);
    if live { look(&st, v); }
}

/// A developer's switch: `TRUEFILL_FAKE_OFFLINE` names a file; the venues listed in it are treated as not answering.
/// Debug builds only: the app people get never reads it.
pub(crate) fn switched_off(venue: &str) -> bool {
    if !cfg!(debug_assertions) { return false; }
    let Ok(p) = std::env::var("TRUEFILL_FAKE_OFFLINE") else { return false };
    std::fs::read_to_string(p).map(|s| s.split(|c: char| !c.is_ascii_alphanumeric()).any(|x| x == venue)).unwrap_or(false)
}

fn pass(h: &Arc<Host>, st: &Paper, v: &dyn Venue) {
    let now = st.now();
    let venue = v.id();
    let mut markets: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for b in st.bots.lock().unwrap().values() {
        if b.running() && b.market.venue == venue { markets.entry((b.market.symbol.clone(), b.market.tf.clone())).or_default().push(b.id.clone()); }
    }
    if markets.is_empty() { return; }
    if st.link(venue).map(|l| now < l.next).unwrap_or(false) { return; }
    for ((symbol, tf), ids) in markets {
        let key = Key { venue: venue.to_string(), symbol, tf };
        let Some(step) = data::step_ms(&key.tf) else { continue };
        let forming = now.div_euclid(step) * step;
        let closed = forming - step;
        let (fetched, next) = st.feed(&key, |fd| (fd.fetched, fd.next));
        if fetched < closed && now >= forming + grace(venue) && now >= next {
            match pull(h, st, v, &key, step, closed, fetched) {
                // the market was deleted from this Mac: its bots can not go on, and the venue is not to blame
                Ok(None) => {
                    let why = format!("{} {} on {} is not on {} any more.", key.symbol, key.tf, venue_name(venue), crate::ctx::HERE);
                    for id in &ids {
                        let gen = st.bots.lock().unwrap().get(id).map(|b| b.gen);
                        if let Some(gen) = gen { fail(h, st, id, gen, json!({ "type": "Data", "message": why })); }
                    }
                    continue;
                }
                Ok(Some(have)) => {
                    back(h, st, venue);
                    // the bar is whole when its candle is in and, where the venue charged at its close, that payment
                    // too: a bot that took the bar in without it would be one payment short until the next bar
                    let whole = have >= closed && paid(h, &key, step, closed);
                    st.feed(&key, |fd| {
                        if whole || fd.tries as usize >= AGAIN_MS.len() { fd.have = have; fd.fetched = closed; fd.tries = 0; fd.next = 0; }
                        else {
                            // the bars before it can be taken in meanwhile
                            fd.have = have.min(closed - step);
                            fd.next = now + AGAIN_MS[fd.tries as usize];
                            fd.tries += 1;
                        }
                    });
                }
                Err(e) => { down(h, st, venue, &e, now); return; }
            }
        }
        // a bot runs when the store holds a closed bar it has not taken in (reading the bars costs: not every pass),
        // and only up to `have`: a bar that still waits for its funding is not taken in by a bot that is catching up
        let (have, fetched) = st.feed(&key, |fd| (fd.have, fd.fetched));
        for id in ids {
            let behind = st.bots.lock().unwrap().get(&id).and_then(|b| b.seg().map(|s| match s.ts.last() { Some(t) => *t < have || s.hands.get(s.done).is_some_and(|x| x.0 <= fetched), None => s.t0 <= have })).unwrap_or(false);
            if behind { run(h, st, &id, &key, have.min(closed)); }
        }
    }
}

/// Fetch the candles from the last stored bar to `closed` (never the bar that is forming) and the funding of the
/// same stretch into the store. Returns the open time of the newest stored bar that has closed; nothing when the
/// market holds no bars on this Mac any more.
fn pull(h: &Host, st: &Paper, v: &dyn Venue, k: &Key, step: i64, closed: i64, fetched: i64) -> Result<Option<i64>, data::Error> {
    let held = h.store.bars(&k.venue, &k.symbol, &k.tf)?;
    let Some(last) = held.last().map(|b| b.t) else { return Ok(None) };
    if switched_off(v.id()) { return Err(data::Error::Offline("the developer switch says this venue is off".into())); }
    let mut have = held.iter().rev().find(|b| b.t <= closed).map(|b| b.t).unwrap_or(i64::MIN);
    drop(held);
    // the last stored bar is asked for again, since a download may have saved it while it was still forming;
    // not when this loop fetched it itself, closed
    let from = if last == fetched { last + step } else { last.min(closed) };
    // as in a download: while candles are on the disk whose funding is not, the note that all of it was asked for is gone
    let whole = h.store.funding_from(&k.venue, &k.symbol)?.filter(|_| from <= closed);
    if whole.is_some() { h.store.note_funding_from(&k.venue, &k.symbol, None)?; }
    if from <= closed {
        st.gate(v.id());
        let mut fail: Option<data::Error> = None;
        v.candles(&k.symbol, &k.tf, from, closed, &mut |page: &[Bar]| {
            let keep: Vec<Bar> = page.iter().copied().filter(|b| b.t >= from && b.t <= closed).collect();
            if let Err(e) = h.store.merge(&k.venue, &k.symbol, &k.tf, &keep) { fail = Some(e); return false; }
            if let Some(t) = keep.iter().map(|b| b.t).max() { have = have.max(t); }
            st.gate(v.id());
            true
        })?;
        if let Some(e) = fail { return Err(e); }
    }
    // funding: a payment belongs to the bar that holds its time, so the bars up to `closed` need the events up
    // to the end of that bar. No venue settles more often than hourly: ask when the newest event is an hour old,
    // once a bar (on bars shorter than ten minutes, once in ten minutes).
    let end = closed + step - 1;
    let newest = h.store.funding(&k.venue, &k.symbol)?.last().map(|e| e.0);
    let due = newest.map(|t| end - t >= HOUR).unwrap_or(true);
    let asked = st.feed(k, |fd| fd.fund_for);
    // asked again inside the same bar only while the payment charged at its close is still missing
    if due && (closed - asked >= step.max(10 * MINUTE) || !paid(h, k, step, closed)) {
        // from the newest one on, not after it: a stock's dividend is a second payment of the same minute, and may not have been listed yet
        let lo = newest.unwrap_or(from - 2 * DAY).max(from - 2 * DAY);
        let span = v.funding_span().max(HOUR);
        let mut a = lo;
        while a <= end {
            let b = (a + span - 1).min(end);
            st.gate(v.id());
            let events = v.funding(&k.symbol, a, b)?;
            h.store.merge_funding(&k.venue, &k.symbol, &events)?;
            a = b + 1;
        }
        st.feed(k, |fd| fd.fund_for = closed);
    }
    // back, unless the pause was so long that a part of it was not asked for here: the next download does
    if whole.is_some() && newest.is_none_or(|t| t >= from - 2 * DAY) { h.store.note_funding_from(&k.venue, &k.symbol, whole)?; }
    Ok(Some(have))
}

/// Whether the funding of the bar that just closed is in the store, when one is due. Venues charge on the hour and
/// the store files the charge one minute before it. How often a venue charges is read from its last two payments
/// (an hour on Lighter and Hyperliquid, 8 or 4 hours on Binance and OKX): a payment is due when the close is a whole number
/// of those away from the newest one. A market with fewer than two payments on this Mac is not waited for.
fn paid(h: &Host, k: &Key, step: i64, closed: i64) -> bool {
    let close = closed + step;
    if close % HOUR != 0 { return true; }
    let want = close - MINUTE;
    let ev = h.store.funding(&k.venue, &k.symbol).unwrap_or_default();
    let n = ev.partition_point(|e| e.0 <= want);
    if n < 2 { return true; }
    let (last, every) = (ev[n - 1].0, ev[n - 1].0 - ev[n - 2].0);
    last == want || every < HOUR || (want - last) % every != 0
}

fn venue_name(id: &str) -> &str {
    match id { "lighter" => "Lighter", "hyperliquid" => "Hyperliquid", "binance" => "Binance", "okx" => "OKX", "kuru" => "Kuru", other => other }
}

fn wants(h: &Host, what: &str) -> bool { super::super::app::settings(h)["notify"][what].as_bool().unwrap_or(true) }

fn down(h: &Arc<Host>, st: &Paper, venue: &str, e: &data::Error, now: i64) {
    let (code, wait) = match e {
        data::Error::Banned { until_ms, .. } => ("banned", (*until_ms - now).max(15_000)),
        data::Error::Limited { wait_ms, .. } => ("limited", (*wait_ms).max(5_000)),
        data::Error::Offline(_) => ("offline", 0),
        data::Error::Io(_) => ("io", 0),
        _ => ("venue", 0),
    };
    let first = {
        let mut g = st.links.lock().unwrap();
        let first = !g.contains_key(venue);
        let l = g.entry(venue.to_string()).or_insert_with(|| Link { since: now, ..Link::default() });
        l.why = e.to_string();
        l.code = code;
        l.fails += 1;
        // ask again after 15 s, then 30 s, then every minute; a venue that named a time is left alone until then
        l.next = now + if wait > 0 { wait } else { [15_000, 30_000, 60_000][(l.fails as usize - 1).min(2)] };
        first
    };
    // the footer's dots are about the venues: a disk that refused a write is not one of them going quiet
    if code != "io" { let _ = super::super::market::heard::<()>(h, venue, Err(e.clone())); }
    if first {
        let n = st.bots.lock().unwrap().values().filter(|b| b.running() && b.market.venue == venue).count();
        h.emit("venue", json!({ "venue": venue, "state": code }));
        h.emit("paper", json!({ "what": "venue", "venue": venue }));
        if wants(h, "venue_offline") {
            let title = match code {
                "io" => "The disk gave an error".to_string(),
                "banned" | "limited" => format!("{} asks to slow down", venue_name(venue)),
                "offline" => format!("{} stopped answering", venue_name(venue)),
                _ => format!("{} answered with an error", venue_name(venue)),
            };
            h.emit("notify", json!({ "kind": "venue", "tone": "dn", "title": title, "text": if n == 1 { "1 paper bot waits until it is back".to_string() } else { format!("{n} paper bots wait until it is back") }, "link": "paper", "icon": "warn" }));
        }
    }
}

fn back(h: &Arc<Host>, st: &Paper, venue: &str) {
    let _ = super::super::market::heard(h, venue, Ok(()));
    if st.links.lock().unwrap().remove(venue).is_none() { return; }
    h.emit("venue", json!({ "venue": venue, "state": "ok" }));
    h.emit("paper", json!({ "what": "venue", "venue": venue }));
    if wants(h, "venue_offline") {
        h.emit("notify", json!({ "kind": "venue", "tone": "up", "title": format!("{} is back", venue_name(venue)), "text": "Paper bots take in the bars they missed", "link": "paper", "icon": "check" }));
    }
}

/// The venue's prices, for the screens only: at most every 15 s, and only while a screen asked lately.
fn look(st: &Paper, v: &dyn Venue) {
    let now = st.now();
    if now - st.asked.load(Ordering::Relaxed) > 30_000 { return; }
    if st.link(v.id()).is_some() || switched_off(v.id()) { return; }
    {
        let mut g = st.live.lock().unwrap();
        let l = g.entry(v.id().to_string()).or_default();
        if now - l.tried < LIVE_EVERY_MS { return; }
        l.tried = now;
    }
    st.gate(v.id());
    if let Ok(list) = v.markets() {
        let mut g = st.live.lock().unwrap();
        let l = g.entry(v.id().to_string()).or_default();
        l.t = st.now();
        l.px = list.into_iter().filter(|m| m.price.is_finite() && m.price > 0.0).map(|m| (m.symbol, m.price)).collect();
    }
}

// ---- running a bot

pub fn group(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() { if i > 0 && (s.len() - i) % 3 == 0 { out.push(','); } out.push(c); }
    out
}
/// `+$1,234` / `-$12` / `$0`
pub fn usd0(x: f64) -> String {
    let r = x.round();
    format!("{}${}", if r > 0.0 { "+" } else if r < 0.0 { "-" } else { "" }, group(r.abs() as u64))
}
/// A price with the decimals its size calls for (the paper screens' own rule, `px` in screens/paper/parts.tsx).
pub fn px(x: f64) -> String {
    let a = x.abs();
    let d = if a >= 10000.0 { 0 } else if a >= 100.0 { 2 } else if a >= 1.0 { 3 } else if a >= 0.01 { 5 } else { 7 };
    let s = format!("{a:.d$}");
    let (i, fr) = s.split_once('.').unwrap_or((&s, ""));
    format!("{}{}{}{}", if x < 0.0 { "-" } else { "" }, group(i.parse().unwrap_or(0)), if fr.is_empty() { "" } else { "." }, fr)
}

/// The end of what a bot printed: the last 4,000 bytes, cut at a whole character.
fn tail(p: &str) -> String {
    let cut = p.len().saturating_sub(4_000);
    let cut = (cut..p.len()).find(|i| p.is_char_boundary(*i)).unwrap_or(p.len());
    p[cut..].to_string()
}

/// What a run needs of a bot, copied out so the bots are not held while Python works.
struct Job { id: String, gen: u64, t0: i64, cap: f64, len: usize, last: Option<i64>, params: Value, fee: f64, lev: f64, funding: bool, name: String, limit: f64, hands: Vec<(i64, String)>, done: usize }

fn ask(h: &Arc<Host>, b: &Job, key: &Key, i0: usize, i1: usize) -> Result<Value, Fail> {
    let data = h.dataset(key)?.display().to_string();
    let file = super::super::helpers::kept(&h.path(&format!("paper/{}.py", b.id))).display().to_string();
    let limit = Duration::from_secs((30 + (i1 - i0) / 1_000).min(600) as u64);
    h.workers.call(&json!({ "cmd": "test", "file": file, "data": data, "params": b.params, "i0": i0, "i1": i1, "cap": b.cap, "fee": b.fee, "lev": b.lev, "funding": b.funding, "name": b.name, "hands": b.hands, "live": true }), limit, None, &mut |_| {})
}

/// Run a bot again on the bars it has taken in, right now: what the person just did by hand shows without waiting
/// for the next bar or for the venue. A bot that has taken no bar in yet has nothing to run.
pub fn now(h: &Arc<Host>, id: &str) {
    let st = h.state::<Paper>();
    let at = st.bots.lock().unwrap().get(id).filter(|b| b.running()).and_then(|b| b.seg().and_then(|s| s.ts.last().copied()).map(|t| (b.market.clone(), t)));
    if let Some((key, last)) = at { run(h, &st, id, &key, last); }
}

/// The bot can not go on: keep what it had made, say why.
fn fail(h: &Arc<Host>, st: &Paper, id: &str, gen: u64, error: Value) {
    let done = {
        let mut g = st.bots.lock().unwrap();
        let Some(b) = g.get_mut(id) else { return };
        if b.gen != gen || !b.running() { return; }
        let now = st.now();
        b.state = "failed".into();
        b.why = error["message"].as_str().unwrap_or("The bot stopped on an error").to_string();
        b.error = error;
        if let Some(s) = b.segs.last_mut() { s.end = Some(now); }
        b.gen = st.next_gen();
        let _ = save(h, b);
        b.clone()
    };
    h.emit("paper", json!({ "what": "state", "id": id }));
    if wants(h, "paper_trades") {
        let line = done.error["line"].as_u64().map(|l| format!("Line {l}: ")).unwrap_or_default();
        h.emit("notify", json!({ "kind": "paper", "tone": "dn", "title": format!("{} stopped on an error", done.name), "text": format!("{line}{}", done.why), "link": format!("paper/{id}"), "icon": done.market.symbol }));
    }
}

/// Run one bot on the stored bars from its start bar to `closed`, when there is a bar it has not taken in.
fn run(h: &Arc<Host>, st: &Paper, id: &str, key: &Key, closed: i64) {
    let job = {
        let g = st.bots.lock().unwrap();
        let Some(b) = g.get(id).filter(|b| b.running()) else { return };
        let Some(s) = b.seg() else { return };
        Job { id: b.id.clone(), gen: b.gen, t0: s.t0, cap: s.cap, len: s.ts.len(), last: s.ts.last().copied(), params: b.params.clone(), fee: b.fee, lev: b.lev, funding: b.funding, name: b.name.clone(), limit: b.limit, hands: s.hands.clone(), done: s.done }
    };
    let gen = job.gen;
    let d = match h.data(key) {
        Ok(d) => d,
        Err(e) => return fail(h, st, id, gen, json!({ "type": "Data", "message": e.message, "line": null })),
    };
    let i0 = d.t.partition_point(|t| *t < job.t0);
    let mut i1 = d.t.partition_point(|t| *t <= closed);
    if i1 <= i0 { return; }
    // what the person did by hand, each at the last bar there was then; one whose bars are not all here yet waits
    let fetched = st.feed(key, |fd| fd.fetched);
    let mut hands: Vec<(i64, String)> = Vec::new();
    for (k, (t, what)) in job.hands.iter().enumerate() {
        let at = match d.t.partition_point(|x| x <= t) { 0 => *t, n => d.t[n - 1] };
        if k >= job.done && (at > d.t[i1 - 1] || (*t > fetched && *t > at)) { break; }
        hands.push((at, what.clone()));
    }
    let done = hands.len();
    let halt = hands.iter().find(|x| x.1 == "stop").map(|x| x.0);
    if let Some(t) = halt { i1 = d.t.partition_point(|x| *x <= t).clamp(i0 + 1, i1); }
    if job.len == i1 - i0 && job.last == Some(d.t[i1 - 1]) && job.done == done { return; }
    let job = Job { hands: hands.iter().filter(|x| x.1 != "stop").cloned().collect(), ..job };
    if i0 < 2 { return fail(h, st, id, gen, json!({ "type": "Data", "message": "There are no bars before its start bar to warm the indicators up on.", "line": null })); }

    let mut ans = match ask(h, &job, key, i0, i1) {
        Ok(a) => a,
        Err(e) => return fail(h, st, id, gen, json!({ "type": match e.code { "timeout" => "Timeout", "python" => "Python", _ => "Error" }, "message": e.message, "line": null })),
    };
    if ans["ok"] != true {
        // what it printed before it broke is the first thing its author wants to read
        if let Some(p) = ans["printed"].as_str().filter(|p| !p.is_empty()) {
            if let Some(b) = st.bots.lock().unwrap().get_mut(id) { if b.gen == gen { b.printed = tail(p); } }
        }
        return fail(h, st, id, gen, ans["error"].clone());
    }
    let eq_of = |a: &Value| -> Vec<f64> { a["result"]["eq"].as_array().map(|v| v.iter().map(|x| x.as_f64().unwrap_or(f64::NAN)).collect()).unwrap_or_default() };
    let mut eq = eq_of(&ans);
    // the loss limit: the bot stops at the close of the first bar that leaves it below the floor, so the run
    // is made again up to that bar and the tester's own closing of the position stands
    let floor = job.cap * (1.0 - job.limit);
    let lost = if job.limit > 0.0 { eq.iter().position(|e| *e <= floor) } else { None };
    if let Some(k) = lost {
        if k + 1 < eq.len() {
            i1 = i0 + k + 1;
            ans = match ask(h, &job, key, i0, i1) {
                Ok(a) if a["ok"] == true => a,
                Ok(a) => return fail(h, st, id, gen, a["error"].clone()),
                Err(e) => return fail(h, st, id, gen, json!({ "type": "Error", "message": e.message, "line": null })),
            };
            eq = eq_of(&ans);
        }
    }
    let r = &ans["result"];
    // never a silent return here: the bot would be run again on every pass
    if eq.len() != i1 - i0 { return fail(h, st, id, gen, json!({ "type": "Error", "message": "The tester answered for other bars than it was given.", "line": null })); }

    let (fresh, name, state) = {
        let mut g = st.bots.lock().unwrap();
        let Some(b) = g.get_mut(id) else { return };
        if b.gen != gen || !b.running() { return; }
        let before = b.fills();
        let s = b.segs.last_mut().expect("a bot has a stretch");
        s.ts = d.t[i0..i1].to_vec();
        s.eq = eq;
        s.trades = r["trades"].as_array().cloned().unwrap_or_default();
        s.net = f(r, "net");
        s.fees = f(r, "fees");
        s.fund = f(r, "fund");
        s.dd = f(r, "dd");
        s.hands.splice(..done, hands);
        s.done = done;
        b.values = r["params"].clone();
        b.log = r["log"].as_array().map(|l| l[l.len().saturating_sub(300)..].to_vec()).unwrap_or_default();
        b.printed = ans["printed"].as_str().map(tail).unwrap_or_default();
        if lost.is_some() {
            b.segs.last_mut().expect("a bot has a stretch").end = Some(st.now());
            b.state = "stopped".into();
            b.why = format!("It passed its loss limit of {}%", (b.limit * 100.0).round());
            b.gen = st.next_gen();
        } else if halt.is_some() { b.stop(st); }
        let after = b.fills();
        let fresh: Vec<Fill> = after.into_iter().filter(|x| !before.iter().any(|y| y.seg == x.seg && y.t == x.t && y.kind == x.kind && y.side == x.side)).collect();
        let _ = save(h, b);
        (fresh, b.name.clone(), b.state.clone())
    };

    h.emit("paper", json!({ "what": "bar", "id": id, "fills": fresh.len(), "state": state }));
    if !wants(h, "paper_trades") { return; }
    let route = format!("paper/{id}");
    let coin = &key.symbol;
    if lost.is_some() {
        h.emit("notify", json!({ "kind": "paper", "tone": "dn", "title": format!("{name} was stopped"), "text": format!("It passed its loss limit of {}%", (job.limit * 100.0).round()), "link": route, "icon": coin }));
    }
    if fresh.len() > 3 {
        let net: f64 = fresh.iter().filter_map(|x| x.net).sum();
        h.emit("notify", json!({ "kind": "paper", "tone": if net >= 0.0 { "up" } else { "dn" }, "title": format!("{name} caught up: {} fills", fresh.len()), "text": format!("{} on the bars it missed", usd0(net)), "link": route, "icon": coin, "net": net }));
        return;
    }
    for x in fresh {
        // the person closed it themselves a moment ago: the bell has nothing to tell them
        if x.why == "By hand" { continue; }
        let n = match (x.kind, x.net) {
            ("out", Some(net)) => json!({ "kind": "paper", "tone": if net >= 0.0 { "up" } else { "dn" }, "title": format!("{name} closed {}", usd0(net)), "text": format!("{} at {}", match x.why.as_str() { "Stop" => "Stop", "Take" => "Take", "Liquidated" => "Liquidated", _ => "Closed" }, px(x.price)), "link": route, "icon": coin, "t": x.t, "net": net }),
            _ => json!({ "kind": "paper", "tone": null, "title": format!("{name} {} {coin}", if x.side > 0 { "bought" } else { "sold" }, coin = crate::cmd::tell::coin(coin)), "text": format!("At {}", px(x.price)), "link": route, "icon": coin, "t": x.t }),
        };
        h.emit("notify", n);
    }
}
