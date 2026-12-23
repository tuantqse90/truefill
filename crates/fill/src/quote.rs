//! Paper market making: a quoting rule run over a stream of book and trade events, on the venue that fills true
//! fill's orders (`sim.rs`).
//!
//! The rule: a bid and an ask around a centre (the mid, moved against what is held when `skew_bps` is set), each
//! `spread` away from it (bps of the mid, or ticks), rounded away from the centre onto the book's price grid and
//! never through the other side's best price. Each quote is `size` (coins, or USD at the mid), less when it would
//! take the inventory past `max_inv`. The quotes are looked at again every `refresh_ms` of the stream's time: one
//! whose price is still right keeps its place in the queue, any other is cancelled and a new one sent.
//!
//! The venue: ONE simulator for the whole stream, fed every event once. A quote is a post-only limit order: it
//! reaches the book `submit_ms` after it was decided and is refused there if it would take at once; it joins the
//! back of its level's queue and fills when trades reach it through what was ahead, or when the book shows the
//! other side at or through it. A cancel takes `cancel_ms`, and the quote can fill until it lands. Nothing here
//! prices a fill: every fill is the venue's. The fee is computed here (`maker_fee` on a resting fill).
//!
//! What it says: every fill, the inventory and the profit marked to the mid over time, cash, fees, how each fill
//! looked 1 s, 10 s and 60 s later (markouts: the mid then against the fill's price, for the side that filled), and
//! the share of the stream's time each side had a quote resting. Profit = `edge` (each fill against the mid when it
//! came) + `moves` (what the inventory made as the price moved) - fees.
//!
//! Holes: a stretch with no event longer than `gap_ms` is a moment the book is not known. Every quote is taken as
//! gone (nothing fills in the hole), the venue is started again from the book the stream shows after it, a markout
//! that falls inside it is not known, and its time is not counted. A restart of a live quoter is a hole too.
//!
//! The answer depends only on the events, in order: fed whole, a page at a time ([`quote_paged`]) or as they
//! arrive live, it is the same (`tests/quote.rs` holds it bit for bit).
//!
//! A maker bot ([`Maker`], a person's Python class through `truefill._core`) can decide the quotes instead of the
//! rule. It is asked only when it may act: every `refresh_ms` of the stream's time, at a moment one of its quotes
//! filled, and at a moment the best bid or ask price moved (each can be turned off). It sees the book, what it holds,
//! its quotes and the public trades since it was last asked ([`Seen`]), and answers the quotes it wants resting
//! ([`Want`], any number a side up to [`MOST_A_SIDE`]) or nothing (leave them). The same venue fills them the same
//! way: a quote already resting at a wanted price keeps its place, any other is cancelled, a new price is sent.
//! A bot that is asked the same things answers the same, so whole = paged holds for it too.

use std::collections::{BTreeMap, VecDeque};

use serde::{Deserialize, Serialize};
use truefill_core::tape::{Book, Event};

use crate::check::Load;
use crate::sim::{Said, Sim};
use crate::DUST;

/// How far each quote sits from the centre.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Spread {
    /// Basis points of the mid.
    Bps(f64),
    /// Price steps of the book.
    Ticks(f64),
}

/// The size of each quote, and the unit of `max_inv`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Size {
    Coins(f64),
    /// Dollars at the mid when the quote is sent.
    Usd(f64),
}

/// Which sides are quoted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sides {
    Both,
    Bid,
    Ask,
}

/// The quoting rule.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    pub spread: Spread,
    pub size: Size,
    /// The quotes are looked at again this often, in the stream's time (ms).
    pub refresh_ms: i64,
    /// The most held either way, in the size's unit (coins, or USD at the mid). 0 is no limit.
    pub max_inv: f64,
    /// At the full `max_inv` the centre moves this many bps of the mid against what is held (held long: lower, so
    /// the bid is less likely and the ask more likely to fill). Scaled by the share of the limit held.
    pub skew_bps: f64,
    pub sides: Sides,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuoteCfg {
    pub rule: Rule,
    /// From a decision to the quote reaching the book, and to a cancel taking effect (ms).
    pub submit_ms: u64,
    pub cancel_ms: u64,
    /// Fee on a resting fill and on a fill the venue calls taking, as a share of notional (negative is a rebate).
    pub maker_fee: f64,
    pub taker_fee: f64,
    /// A stretch with no event longer than this is a hole.
    pub gap_ms: i64,
    /// The venue sends the book of a moment before the trades it already shows ([`crate::Cfg::book_first`]).
    #[serde(default)]
    pub book_first: bool,
    /// The book's price step. `None`: read from the first whole book (the largest step every price is a multiple of).
    pub tick: Option<f64>,
}

/// The markouts measured, ms after each fill.
pub const AFTER_MS: [i64; 3] = [1_000, 10_000, 60_000];
/// The newest fills an answer lists (the totals count every one).
pub const KEEP_FILLS: usize = 2_000;
/// The most quotes a maker bot may want on one side.
pub const MOST_A_SIDE: usize = 20;
/// The public trades a maker bot is handed at most (the newest since it was last asked).
const HEARD: usize = 1_000;
/// The inventory line keeps between this many and twice this many points: when it has twice, every other one goes
/// and the step doubles.
const POINTS: usize = 600;
const FIRST_STEP_MS: i64 = 1_000;

/// One fill of a quote.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QFill {
    /// Its number, from 1.
    pub n: u64,
    pub t: i64,
    /// 1 the bid filled (bought), -1 the ask (sold).
    pub side: i8,
    pub price: f64,
    pub coins: f64,
    /// The quote was the resting side (always, unless the venue says otherwise).
    pub maker: bool,
    /// USD, negative is a rebate.
    pub fee: f64,
    /// The mid just before the fill, when the book was known.
    pub mid: Option<f64>,
    /// Coins held after it.
    pub inv: f64,
    /// Markouts in bps of the fill's price at each of [`AFTER_MS`]: `side * (mid then / price - 1)`. Above zero, the
    /// fill looked good afterwards. `None` until known, or for good when the stream ended or had a hole then.
    pub after: [Option<f64>; 3],
}

/// The markouts at one time after the fills.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Markout {
    pub after_ms: i64,
    /// Fills measured.
    pub n: u64,
    /// USD: `side * (mid then - price) * coins`, summed.
    pub usd: f64,
    /// The notional of the fills measured, and `usd` over it in bps.
    pub notional: f64,
    pub bps: Option<f64>,
}

/// A point of the inventory line.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub t: i64,
    /// Coins held, and the profit marked to the mid then (USD).
    pub inv: f64,
    pub pnl: f64,
}

/// What the quoting did. Also the tally a live quoter keeps on disk and goes on from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Quoted {
    /// The first and the last moment taken in.
    pub from: i64,
    pub to: i64,
    /// Time the book was known (holes left out), and of it, the time a quote rested on each side; the shares.
    pub covered_ms: i64,
    pub bid_ms: i64,
    pub ask_ms: i64,
    pub bid_share: Option<f64>,
    pub ask_share: Option<f64>,
    /// Fills, and how many of them were resting; coins bought and sold; USD traded.
    pub fills_n: u64,
    pub maker_n: u64,
    pub bought: f64,
    pub sold: f64,
    pub volume: f64,
    /// Coins held now, and cash (USD, starts at 0, after fees).
    pub inv: f64,
    pub cash: f64,
    pub fees: f64,
    /// Each fill against the mid just before it (USD), summed: what the quotes earned on the spread.
    pub edge: f64,
    /// The mid now (the last known), what is held at it, the profit marked to it (`cash + inv * mid`), and the
    /// part of it the inventory made as the price moved (`pnl - edge + fees`); the profit in bps of what traded.
    pub mid: Option<f64>,
    pub inv_usd: Option<f64>,
    pub pnl: Option<f64>,
    pub moves: Option<f64>,
    pub pnl_bps: Option<f64>,
    /// The book's spread now in bps of the mid. A wide one (a side that emptied, a far level left alone) puts the mid
    /// far from any price a trade could happen at; then the profit marked to the touch says more: what is held valued
    /// at the best price on the side it would be closed on (the bid when long, the ask when short), before a fee.
    #[serde(default)]
    pub spread_bps: Option<f64>,
    #[serde(default)]
    pub touch: Option<f64>,
    #[serde(default)]
    pub pnl_touch: Option<f64>,
    pub markouts: Vec<Markout>,
    /// Times the quotes were looked at (by the rule, or a maker bot asked); quotes sent, cancels sent, quotes the
    /// venue refused (they would have taken), holes in the stream.
    #[serde(default)]
    pub looks: u64,
    pub orders: u64,
    pub cancels: u64,
    pub refused: u64,
    pub holes: u64,
    /// The price step quotes were put on, and where it came from: `book` or `set`.
    pub tick: Option<f64>,
    pub tick_from: Option<String>,
    /// The newest [`KEEP_FILLS`] fills, oldest first.
    pub fills: Vec<QFill>,
    /// The inventory line, and its step now.
    pub points: Vec<Point>,
    pub every_ms: i64,
}

/// A few figures of a quoter at work, cheap to ask for every page.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Glance {
    pub t: Option<i64>,
    pub fills: u64,
    pub inv: f64,
    pub pnl: Option<f64>,
}

/// A quote a maker bot has working: its side (1 bid, -1 ask), its price, the coins left of it, and whether the
/// venue said it rests on the book (false while it is on its way).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Working {
    pub side: i8,
    pub price: f64,
    pub coins: f64,
    pub resting: bool,
}

/// A public trade of the stream: `side` is the taker's (1 bought, -1 sold).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    pub t: i64,
    pub price: f64,
    pub coins: f64,
    pub side: i8,
}

/// Why a maker bot is asked now: one of its quotes filled at this moment, the best bid or ask price moved since it
/// was last asked, or its time came.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Fill,
    Touch,
    Time,
}

impl Why {
    pub fn as_str(self) -> &'static str {
        match self {
            Why::Fill => "fill",
            Why::Touch => "touch",
            Why::Time => "time",
        }
    }
}

/// What a maker bot is shown when it is asked.
pub struct Seen<'a> {
    pub t: i64,
    pub book: &'a Book,
    /// The price step quotes are put on.
    pub tick: f64,
    /// Coins held (above zero: long), cash (USD, from 0, after fees), fees paid, fills so far, the profit marked to
    /// the mid now.
    pub inv: f64,
    pub cash: f64,
    pub fees: f64,
    pub fills: u64,
    pub pnl: f64,
    /// Its quotes working now, bids first.
    pub quotes: Vec<Working>,
    /// The public trades since it was last asked, oldest first (the newest [`HEARD`]).
    pub trades: &'a VecDeque<Heard>,
    pub why: Why,
}

/// A quote a maker bot wants resting: side 1 a bid, -1 an ask; the price is put on the book's step (a bid down, an
/// ask up), never better than asked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Want {
    pub side: i8,
    pub price: f64,
    pub coins: f64,
}

/// A bot that decides the quotes instead of the rule. `decide` answers the quotes wanted, `None` to leave them as
/// they are, or a mistake (the quoting stops there: [`Quoter::failed`]).
pub trait Maker: Send {
    /// How often it is asked, in ms of the stream's time.
    fn refresh_ms(&self) -> i64;
    /// Asked also at a moment one of its quotes filled; at a moment the best bid or ask price moved.
    fn on_fill(&self) -> bool;
    fn on_touch(&self) -> bool;
    fn decide(&mut self, seen: &Seen) -> Result<Option<Vec<Want>>, String>;
}

/// The price grid quotes are put on: multiples of `tick`, written with `places` decimals so a price is the very
/// number the venue's own text of it reads as (the venue's levels are matched bit for bit).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Grid {
    tick: f64,
    places: usize,
}

/// A little under a step: a price a hair off the grid from float noise is still on it.
const NOISE: f64 = 1e-7;

impl Grid {
    fn of(tick: f64) -> Option<Grid> {
        if !(tick > 0.0 && tick.is_finite()) { return None; }
        let places = (0..=12).find(|&p| { let x = tick * 10f64.powi(p); (x - x.round()).abs() < 1e-6 })?;
        Some(Grid { tick, places: places as usize })
    }

    /// The step of a book: the fewest decimals every price is written with, and the largest whole number of those
    /// that divides every price.
    fn from_book(book: &Book) -> Option<Grid> {
        let prices: Vec<f64> = book.bids(usize::MAX).into_iter().chain(book.asks(usize::MAX)).map(|x| x.0).collect();
        if prices.is_empty() { return None; }
        let places = (0..=12).find(|&p| {
            let k = 10f64.powi(p);
            prices.iter().all(|x| { let y = x * k; y < 1e14 && (y - y.round()).abs() < 1e-4 })
        })?;
        let k = 10f64.powi(places);
        let g = prices.iter().fold(0u64, |g, x| gcd(g, (x * k).round() as u64));
        if g == 0 { return None; }
        let tick: f64 = format!("{:.*}", places as usize, g as f64 / k).parse().ok()?;
        Grid::of(tick)
    }

    fn at(&self, k: f64) -> f64 { let x = k * self.tick; format!("{:.*}", self.places, x).parse().unwrap_or(x) }
    /// The grid price at or below `x`, at or above, strictly below, strictly above.
    fn down(&self, x: f64) -> f64 { self.at((x / self.tick + NOISE).floor()) }
    fn up(&self, x: f64) -> f64 { self.at((x / self.tick - NOISE).ceil()) }
    fn below(&self, x: f64) -> f64 { self.at((x / self.tick - NOISE).ceil() - 1.0) }
    fn above(&self, x: f64) -> f64 { self.at((x / self.tick + NOISE).floor() + 1.0) }
}

fn gcd(a: u64, b: u64) -> u64 { if b == 0 { a } else { gcd(b, a % b) } }

/// The mid of a book that can be priced on: both sides there and not crossed.
fn sound_mid(book: &Book) -> Option<f64> { if book.is_empty() || book.crossed() { None } else { book.mid() } }

/// A quote the venue may still speak of.
#[derive(Clone, Copy, Debug)]
struct Order {
    side: i8,
    price: f64,
    left: f64,
    /// The venue said it rests on the book.
    rested: bool,
}

/// A markout waiting for its time.
#[derive(Clone, Copy, Debug)]
struct Due {
    at: i64,
    n: u64,
    side: i8,
    price: f64,
    coins: f64,
}

/// The quoting rule at work on a stream of events. Feed it with [`Quoter::push`] (any number of events, in time
/// order, each once); a moment is taken in once the next one begins, or at [`Quoter::close`].
pub struct Quoter {
    cfg: QuoteCfg,
    q: Quoted,
    book: Book,
    /// The last moment taken in.
    last: Option<i64>,
    /// The next moment comes after a hole whatever its time (a restart, a reader that fell behind).
    broke: bool,
    /// The moment being gathered: its events and its time.
    held: Vec<Event>,
    held_t: i64,
    sim: Option<Sim>,
    orders: BTreeMap<u64, Order>,
    /// The quotes each side is working: bids, asks (the rule works one a side).
    cur: [Vec<u64>; 2],
    next_look: i64,
    grid: Option<Grid>,
    dues: [VecDeque<Due>; 3],
    next_point: i64,
    /// A maker bot that decides instead of the rule, what it has not heard yet, the touch when it was last asked
    /// (the bits of the best bid and ask), and its mistake once it made one.
    maker: Option<Box<dyn Maker>>,
    heard: VecDeque<Heard>,
    touch: Option<(u64, u64)>,
    failed: Option<String>,
}

impl Quoter {
    pub fn new(cfg: QuoteCfg) -> Quoter {
        let grid = cfg.tick.and_then(Grid::of);
        let q = Quoted {
            markouts: AFTER_MS.iter().map(|&after_ms| Markout { after_ms, ..Markout::default() }).collect(),
            every_ms: FIRST_STEP_MS,
            tick: grid.map(|g| g.tick),
            tick_from: grid.map(|_| "set".to_string()),
            ..Quoted::default()
        };
        Quoter { cfg, q, book: Book::default(), last: None, broke: false, held: Vec::new(), held_t: i64::MIN, sim: None, orders: BTreeMap::new(),
            cur: [Vec::new(), Vec::new()], next_look: i64::MIN, grid, dues: Default::default(), next_point: i64::MIN,
            maker: None, heard: VecDeque::new(), touch: None, failed: None }
    }

    /// The quotes decided by `maker` instead of the rule.
    pub fn with_maker(mut self, maker: Box<dyn Maker>) -> Quoter {
        self.maker = Some(maker);
        self
    }

    /// The maker bot's mistake, once it made one: nothing more is taken in after it.
    pub fn failed(&self) -> Option<&str> { self.failed.as_deref() }

    /// A quoter that goes on from a tally it kept (a live one after a restart). What rested is gone and markouts
    /// that were waiting are not known: the restart is a hole.
    pub fn resume(cfg: QuoteCfg, kept: Quoted) -> Quoter {
        let mut me = Quoter::new(cfg);
        if me.grid.is_none() { me.grid = kept.tick.and_then(Grid::of); }
        me.next_point = kept.points.last().map_or(i64::MIN, |p| p.t.saturating_add(kept.every_ms.max(1)));
        me.last = if kept.fills_n > 0 || kept.covered_ms > 0 || kept.to > 0 { Some(kept.to) } else { None };
        me.broke = me.last.is_some();
        me.q = Quoted { markouts: if kept.markouts.len() == AFTER_MS.len() { kept.markouts.clone() } else { me.q.markouts.clone() }, every_ms: kept.every_ms.max(FIRST_STEP_MS), ..kept };
        me
    }

    /// The next moment is taken as coming after a hole (events were lost on the way here).
    pub fn broken(&mut self) { self.broke = true; }

    /// Events in time order, each once. A time that goes back is taken as no gap.
    pub fn push(&mut self, events: &[Event]) {
        for e in events {
            if self.failed.is_some() { return; }
            let t = if self.held.is_empty() { self.last.map_or(e.t(), |l| l.max(e.t())) } else { self.held_t.max(e.t()) };
            if !self.held.is_empty() && t > self.held_t { self.flush(); }
            if self.held.is_empty() { self.held_t = t; }
            self.held.push(e.clone());
        }
    }

    /// Take in the moment being gathered: no more events of its time will come.
    pub fn close(&mut self) { if !self.held.is_empty() && self.failed.is_none() { self.flush(); } }

    fn flush(&mut self) {
        let ev = std::mem::take(&mut self.held);
        self.moment(self.held_t, &ev);
        self.held = ev;
        self.held.clear();
    }

    /// The end of the stream: the markouts due by its last moment are taken on its last book; later ones are not known.
    pub fn finish(&mut self) {
        self.close();
        let Some(last) = self.last else { return };
        let mid = sound_mid(&self.book);
        self.mark(|at| at <= last, mid);
        for d in self.dues.iter_mut() { d.clear(); }
        if let (Some(m), Some(p)) = (mid, self.q.points.last()) {
            if p.t < last { self.q.points.push(Point { t: last, inv: self.q.inv, pnl: self.q.cash + self.q.inv * m }); }
        }
    }

    pub fn glance(&self) -> Glance {
        let pnl = sound_mid(&self.book).map(|m| self.q.cash + self.q.inv * m);
        Glance { t: self.last, fills: self.q.fills_n, inv: self.q.inv, pnl }
    }

    /// The answer as it stands.
    pub fn answer(&self) -> Quoted {
        let mut a = self.q.clone();
        if a.fills.len() > KEEP_FILLS { a.fills.drain(..a.fills.len() - KEEP_FILLS); }
        if let Some(m) = sound_mid(&self.book) { a.mid = Some(m); }
        a.inv_usd = a.mid.map(|m| a.inv * m);
        a.pnl = a.mid.map(|m| a.cash + a.inv * m);
        a.moves = a.pnl.map(|p| p - a.edge + a.fees);
        a.pnl_bps = a.pnl.filter(|_| a.volume > 0.0).map(|p| p / a.volume * 1e4);
        if let (Some(m), Some((b, _)), Some((k, _))) = (sound_mid(&self.book), self.book.bid(), self.book.ask()) {
            a.spread_bps = Some((k - b) / m * 1e4);
            a.touch = Some(if a.inv > 0.0 { b } else if a.inv < 0.0 { k } else { m });
        }
        a.pnl_touch = a.touch.map(|x| a.cash + a.inv * x);
        let share = |ms: i64| if a.covered_ms > 0 { Some(ms as f64 / a.covered_ms as f64) } else { None };
        (a.bid_share, a.ask_share) = (share(a.bid_ms), share(a.ask_ms));
        for m in a.markouts.iter_mut() { m.bps = if m.notional > 0.0 { Some(m.usd / m.notional * 1e4) } else { None }; }
        a
    }

    // ---- one moment

    fn moment(&mut self, t: i64, ev: &[Event]) {
        let before = sound_mid(&self.book);
        match self.last {
            Some(last) if self.broke || t - last > self.cfg.gap_ms => self.hole(last, t),
            Some(last) => {
                // the time since the last moment, with the quotes as they rested then
                let gap = t - last;
                self.q.covered_ms += gap;
                if self.rests(1) { self.q.bid_ms += gap; }
                if self.rests(-1) { self.q.ask_ms += gap; }
                // the markouts due before this moment: the book as it stood then
                self.mark(|at| at < t, before);
            }
            None => self.q.from = t,
        }
        self.broke = false;
        self.last = Some(t);
        self.q.to = t;

        if self.maker.is_some() {
            for e in ev {
                if let Event::Trade { t, price, size, side } = e {
                    if self.heard.len() >= HEARD { self.heard.pop_front(); }
                    self.heard.push_back(Heard { t: *t, price: *price, coins: *size, side: *side });
                }
            }
        }
        for e in ev { self.book.apply(e); }
        match self.sim.as_mut() {
            Some(sim) => sim.feed_at(t, ev),
            None => {
                // the venue starts from the first book that can be priced on, as it stands after this moment
                if sound_mid(&self.book).is_some() {
                    let mut sim = Sim::with(self.cfg.submit_ms, self.cfg.cancel_ms, self.cfg.book_first);
                    sim.seed(t, &self.book);
                    self.sim = Some(sim);
                    if self.grid.is_none() {
                        self.grid = Grid::from_book(&self.book);
                        if let Some(g) = self.grid { (self.q.tick, self.q.tick_from) = (Some(g.tick), Some("book".into())); }
                    }
                }
            }
        }
        let said = match self.sim.as_mut() { Some(sim) => { sim.settle(t); sim.said() } None => Vec::new() };
        let filled = said.iter().any(|s| matches!(s, Said::Filled { id, .. } if self.orders.contains_key(id)));
        for s in said { self.take(s, before); }

        let (refresh, why) = match self.maker.as_ref() {
            None => (self.cfg.rule.refresh_ms, Why::Time),
            Some(m) => {
                let moved = self.touch.is_some() && self.touch != self.book.bid().zip(self.book.ask()).map(|(b, a)| (b.0.to_bits(), a.0.to_bits()));
                let (fill, touch) = (filled && m.on_fill(), moved && m.on_touch());
                let why = if fill { Why::Fill } else if touch { Why::Touch } else { Why::Time };
                if (fill || touch) && self.sim.is_some() { self.next_look = self.next_look.min(t); }
                (m.refresh_ms(), why)
            }
        };
        if t >= self.next_look && self.sim.is_some() && self.failed.is_none() && self.look(t, why) {
            self.next_look = t.saturating_add(refresh.max(0));
            // a quote with no delay is on the book at once; one with a delay joins at the first event after it lands
            let said = match self.sim.as_mut() { Some(sim) => { sim.settle(t); sim.said() } None => Vec::new() };
            for s in said { self.take(s, before); }
        }
        self.point(t);
    }

    /// Whether a quote of ours rests on `side` now.
    fn rests(&self, side: i8) -> bool { self.orders.values().any(|o| o.side == side && o.rested) }

    /// A hole from `last` to `t`: what happened in it is not known.
    fn hole(&mut self, last: i64, t: i64) {
        let mid = sound_mid(&self.book);
        self.mark(|at| at <= last, mid);
        for d in self.dues.iter_mut() { while d.front().is_some_and(|x| x.at < t) { d.pop_front(); } }
        self.sim = None;
        self.orders.clear();
        self.cur = [Vec::new(), Vec::new()];
        self.q.holes += 1;
        self.next_look = i64::MIN;
        self.heard.clear();
        self.touch = None;
    }

    /// The markouts whose time `due` says has come, on the mid `mid` (not known when `None`).
    fn mark(&mut self, due: impl Fn(i64) -> bool, mid: Option<f64>) {
        for k in 0..AFTER_MS.len() {
            while let Some(d) = self.dues[k].front().copied() {
                if !due(d.at) { break; }
                self.dues[k].pop_front();
                let Some(m) = mid else { continue };
                let s = d.side as f64;
                let mo = &mut self.q.markouts[k];
                mo.n += 1;
                mo.usd += s * (m - d.price) * d.coins;
                mo.notional += d.price * d.coins;
                let bps = s * (m / d.price - 1.0) * 1e4;
                if let Some(first) = self.q.fills.first().map(|f| f.n) {
                    if d.n >= first { if let Some(f) = self.q.fills.get_mut((d.n - first) as usize) { f.after[k] = Some(bps); } }
                }
            }
        }
    }

    fn forget(&mut self, id: u64) { for c in self.cur.iter_mut() { c.retain(|x| *x != id); } }

    /// What the venue said. `mid` is the mid just before this moment.
    fn take(&mut self, s: Said, mid: Option<f64>) {
        match s {
            Said::Rested { id, .. } => { if let Some(o) = self.orders.get_mut(&id) { o.rested = true; } }
            Said::Refused { id, .. } => { if self.orders.remove(&id).is_some() { self.q.refused += 1; } self.forget(id); }
            Said::Gone { id, .. } => { self.orders.remove(&id); self.forget(id); }
            Said::Filled { id, t, price, coins, maker } => {
                let Some(o) = self.orders.get_mut(&id) else { return };
                o.left -= coins;
                let side = o.side;
                if o.left <= DUST { self.orders.remove(&id); self.forget(id); }
                self.fill(t, side, price, coins, maker, mid);
            }
        }
    }

    fn fill(&mut self, t: i64, side: i8, price: f64, coins: f64, maker: bool, mid: Option<f64>) {
        let s = side as f64;
        let fee = if maker { self.cfg.maker_fee } else { self.cfg.taker_fee } * price * coins;
        let q = &mut self.q;
        q.inv += s * coins;
        q.cash -= s * price * coins + fee;
        q.fees += fee;
        q.volume += price * coins;
        if side > 0 { q.bought += coins; } else { q.sold += coins; }
        q.fills_n += 1;
        if maker { q.maker_n += 1; }
        if let Some(m) = mid { q.edge += s * (m - price) * coins; }
        let n = q.fills_n;
        q.fills.push(QFill { n, t, side, price, coins, maker, fee, mid, inv: q.inv, after: [None; 3] });
        // the list is cut in steps, not at every fill; an answer lists the newest KEEP_FILLS
        if q.fills.len() >= KEEP_FILLS + KEEP_FILLS / 4 { q.fills.drain(..q.fills.len() - KEEP_FILLS); }
        for (k, after) in AFTER_MS.iter().enumerate() { self.dues[k].push_back(Due { at: t.saturating_add(*after), n, side, price, coins }); }
    }

    /// The quotes looked at again at `t`. False when the book can not be quoted on now (it is tried again at the
    /// next moment).
    fn look(&mut self, t: i64, why: Why) -> bool {
        let (Some(grid), Some(mid)) = (self.grid, sound_mid(&self.book)) else { return false };
        let (Some((bb, _)), Some((ba, _))) = (self.book.bid(), self.book.ask()) else { return false };
        let wants: [Vec<(f64, f64)>; 2] = match self.maker.take() {
            Some(mut m) => {
                let quotes = [0usize, 1].iter().flat_map(|&k| self.cur[k].iter().filter_map(|id| self.orders.get(id))).map(|o| Working { side: o.side, price: o.price, coins: o.left, resting: o.rested }).collect();
                let seen = Seen { t, book: &self.book, tick: grid.tick, inv: self.q.inv, cash: self.q.cash, fees: self.q.fees, fills: self.q.fills_n, pnl: self.q.cash + self.q.inv * mid, quotes, trades: &self.heard, why };
                let said = m.decide(&seen);
                self.maker = Some(m);
                self.q.looks += 1;
                self.touch = Some((bb.to_bits(), ba.to_bits()));
                self.heard.clear();
                match said.and_then(|w| w.map(|w| wanted(&grid, w)).transpose()) {
                    Ok(Some(w)) => w,
                    Ok(None) => return true,
                    Err(e) => { self.failed = Some(e); return true; }
                }
            }
            None => {
                self.q.looks += 1;
                let r = self.cfg.rule;
                let size = match r.size { Size::Coins(c) => c, Size::Usd(u) => u / mid };
                let most = match r.size { Size::Coins(_) => r.max_inv, Size::Usd(_) => r.max_inv / mid };
                let inv = self.q.inv;
                let lean = if most > 0.0 { (inv / most).clamp(-1.0, 1.0) } else { 0.0 };
                let centre = mid * (1.0 - r.skew_bps / 1e4 * lean);
                let half = match r.spread { Spread::Bps(b) => centre * b.max(0.0) / 1e4, Spread::Ticks(n) => n.max(0.0) * grid.tick };
                // away from the centre onto the grid, and never at or through the other side's best price
                let bid = grid.down(centre - half).min(grid.below(ba));
                let mut ask = grid.up(centre + half).max(grid.above(bb));
                if ask <= bid { ask = grid.above(bid); }
                let room = |side: f64| if most > 0.0 { (most - side * inv).max(0.0) } else { f64::INFINITY };
                let want = |on: bool, price: f64, side: f64| if on && price > 0.0 { Some((price, size.min(room(side)))).filter(|x| x.1 > size * 0.01) } else { None };
                [want(r.sides != Sides::Ask, bid, 1.0).into_iter().collect(), want(r.sides != Sides::Bid, ask, -1.0).into_iter().collect()]
            }
        };
        self.work(t, 1, &wants[0]);
        self.work(t, -1, &wants[1]);
        true
    }

    /// One side's quotes: each one whose price is still wanted is kept (it keeps its place in the queue), every other
    /// is cancelled, and a quote is sent for each price wanted that none rests at.
    fn work(&mut self, t: i64, side: i8, wants: &[(f64, f64)]) {
        let k = if side > 0 { 0 } else { 1 };
        let cur: Vec<(u64, f64)> = self.cur[k].iter().filter_map(|id| self.orders.get(id).map(|o| (*id, o.price))).collect();
        let mut matched = vec![false; wants.len()];
        let keep: Vec<Option<usize>> = cur.iter().map(|(_, p)| {
            let j = wants.iter().enumerate().position(|(j, w)| !matched[j] && w.0.to_bits() == p.to_bits());
            if let Some(j) = j { matched[j] = true; }
            j
        }).collect();
        if keep.iter().all(|j| j.is_some()) && matched.iter().all(|m| *m) { self.cur[k] = cur.iter().map(|x| x.0).collect(); return; }
        let Some(sim) = self.sim.as_mut() else { return };
        let mut now = Vec::with_capacity(wants.len());
        for ((id, _), j) in cur.iter().zip(&keep) {
            if j.is_some() { now.push(*id); continue; }
            if sim.cancel(t, *id, side).is_ok() { self.q.cancels += 1; }
        }
        for (j, &(price, coins)) in wants.iter().enumerate() {
            if matched[j] { continue; }
            if let Ok(id) = sim.post(t, side, price, coins) {
                self.orders.insert(id, Order { side, price, left: coins, rested: false });
                now.push(id);
                self.q.orders += 1;
            }
        }
        self.cur[k] = now;
    }

    fn point(&mut self, t: i64) {
        if t < self.next_point { return; }
        let Some(m) = sound_mid(&self.book) else { return };
        self.q.points.push(Point { t, inv: self.q.inv, pnl: self.q.cash + self.q.inv * m });
        if self.q.points.len() >= 2 * POINTS {
            let kept: Vec<Point> = self.q.points.iter().step_by(2).copied().collect();
            self.q.points = kept;
            self.q.every_ms = self.q.every_ms.saturating_mul(2);
        }
        self.next_point = t.saturating_add(self.q.every_ms);
    }
}

/// A maker bot's quotes, checked and put on the grid by side: a bid down, an ask up; one quote a price (two at a
/// price are one of both sizes).
fn wanted(grid: &Grid, list: Vec<Want>) -> Result<[Vec<(f64, f64)>; 2], String> {
    let mut out: [Vec<(f64, f64)>; 2] = [Vec::new(), Vec::new()];
    for w in list {
        if !(w.price.is_finite() && w.price > 0.0) { return Err(format!("a quote's price must be a number above 0, not {}", w.price)); }
        if !(w.coins.is_finite() && w.coins > 0.0) { return Err(format!("a quote's size must be a number of coins above 0, not {}", w.coins)); }
        let (k, price) = match w.side { 1 => (0, grid.down(w.price)), -1 => (1, grid.up(w.price)), s => return Err(format!("a quote's side is 1 (a bid) or -1 (an ask), not {s}")) };
        if !(price > 0.0) { continue; }
        match out[k].iter_mut().find(|x| x.0.to_bits() == price.to_bits()) {
            Some(x) => x.1 += w.coins,
            None => out[k].push((price, w.coins)),
        }
        if out[k].len() > MOST_A_SIDE { return Err(format!("at most {MOST_A_SIDE} quotes a side")); }
    }
    Ok(out)
}

/// The rule over a stretch held in memory whole.
pub fn quote(events: &[Event], cfg: &QuoteCfg) -> Quoted {
    let mut q = Quoter::new(*cfg);
    q.push(events);
    q.finish();
    q.answer()
}

/// The rule over a recording too long to hold at once, from `from` to `to`, `page_ms` at a time: `load(a, b)` hands
/// over the events of `[a, b]` from the last whole book at or before `a` on (as [`crate::check_paged`] reads them).
/// The answer is [`quote`]'s on `load(from, to)`, bit for bit. `each` is called after every page; false stops the
/// work (what was taken in is answered).
pub fn quote_paged(load: &mut Load, from: i64, to: i64, cfg: &QuoteCfg, page_ms: i64, each: &mut dyn FnMut(&Quoter) -> bool) -> Quoted {
    quote_paged_by(Quoter::new(*cfg), load, from, to, page_ms, each)
}

/// [`quote_paged`] with a quoter made beforehand (one with a maker bot).
pub fn quote_paged_by(mut q: Quoter, load: &mut Load, from: i64, to: i64, page_ms: i64, each: &mut dyn FnMut(&Quoter) -> bool) -> Quoted {
    pages(load, from, to, page_ms, &mut |ev| { q.push(ev); q.failed().is_none() && each(&q) });
    q.finish();
    q.answer()
}

/// A recording from `from` to `to` as a quoter takes it in, `page_ms` at a time: each event once, in order. `each` is
/// handed every page (perhaps empty); false stops the reading. A quoter in another process is fed this way.
pub fn pages(load: &mut Load, from: i64, to: i64, page_ms: i64, each: &mut dyn FnMut(&[Event]) -> bool) {
    let page = page_ms.max(1);
    let (mut lo, mut end): (i64, Option<i64>) = (from, None);
    loop {
        let hi = lo.saturating_add(page).min(to);
        let ev = load(lo, hi);
        // a reader that hands over more than it was asked is cut; what an earlier page had is not taken twice
        let n = ev.partition_point(|e| e.t() <= hi);
        let start = end.map_or(0, |e| ev[..n].partition_point(|x| x.t() <= e));
        end = Some(hi);
        if !each(&ev[start..n]) || hi >= to { break; }
        lo = hi;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(rule: Rule, submit_ms: u64, cancel_ms: u64) -> QuoteCfg {
        QuoteCfg { rule, submit_ms, cancel_ms, maker_fee: 0.0002, taker_fee: 0.0005, gap_ms: 5_000, book_first: false, tick: None }
    }
    fn rule(spread: Spread, size: Size) -> Rule { Rule { spread, size, refresh_ms: 1_000_000, max_inv: 0.0, skew_bps: 0.0, sides: Sides::Both } }
    fn book(t: i64, bids: &[(f64, f64)], asks: &[(f64, f64)]) -> Event { Event::Book { t, bids: bids.to_vec(), asks: asks.to_vec() } }
    fn lv(t: i64, side: i8, price: f64, size: f64) -> Event { Event::Level { t, side, price, size } }
    fn tr(t: i64, price: f64, size: f64, side: i8) -> Event { Event::Trade { t, price, size, side } }

    #[test]
    fn the_grid_is_the_books_own() {
        let mut b = Book::default();
        b.apply(&book(1, &[(130.12, 1.0), (130.11, 1.0), (130.05, 2.0)], &[(130.14, 1.0), (130.2, 1.0)]));
        let g = Grid::from_book(&b).unwrap();
        assert_eq!((g.tick, g.places), (0.01, 2));
        // a price is the same number the venue's text of it is
        assert_eq!(g.down(130.1349).to_bits(), "130.13".parse::<f64>().unwrap().to_bits());
        assert_eq!(g.up(130.1301).to_bits(), "130.14".parse::<f64>().unwrap().to_bits());
        assert_eq!(g.below(130.14), 130.13);
        assert_eq!(g.above(130.12), 130.13);
        assert_eq!(g.down(130.13), 130.13);
        // a book of whole dollars, and one of a coin at three cents
        b.apply(&book(2, &[(98_765.0, 1.0), (98_760.0, 1.0)], &[(98_771.0, 1.0)]));
        assert_eq!(Grid::from_book(&b).unwrap().tick, 1.0);
        b.apply(&book(3, &[(0.029_1, 1.0), (0.029_05, 1.0)], &[(0.029_15, 1.0), (0.029_3, 1.0)]));
        let g = Grid::from_book(&b).unwrap();
        assert_eq!((g.tick, g.places), (0.000_05, 5));
        assert_eq!(g.up(0.029_12).to_bits(), "0.02915".parse::<f64>().unwrap().to_bits());
    }

    /// A bid joins behind what rests at its price: a trade takes what is ahead first, the rest fills it.
    #[test]
    fn a_quote_waits_its_turn_in_the_queue() {
        let ev = vec![
            book(1_000, &[(99.0, 5.0), (98.0, 10.0)], &[(101.0, 5.0), (102.0, 10.0)]),
            // 3 of the 5 ahead trade
            tr(2_000, 99.0, 3.0, -1), lv(2_000, 1, 99.0, 2.0),
            // 4 more: the last 2 ahead, then 2 of ours
            tr(3_000, 99.0, 4.0, -1), lv(3_000, 1, 99.0, 0.0),
            // the price rises: the mid is 100.5 a second after the fill
            lv(3_500, 1, 100.0, 1.0),
            lv(4_500, -1, 102.0, 9.0),
            lv(8_000, -1, 102.0, 8.0),
            lv(12_000, -1, 102.0, 7.0),
            lv(14_000, -1, 102.0, 6.0),
        ];
        let a = quote(&ev, &cfg(rule(Spread::Ticks(1.0), Size::Coins(2.0)), 0, 0));
        assert_eq!((a.tick, a.tick_from.as_deref()), (Some(1.0), Some("book")));
        assert_eq!(a.fills_n, 1, "{:?}", a.fills);
        let f = &a.fills[0];
        assert_eq!((f.t, f.side, f.price, f.coins, f.maker, f.mid), (3_000, 1, 99.0, 2.0, true, Some(100.0)));
        assert_eq!(a.inv, 2.0);
        assert!((a.cash - (-198.0 - 0.0002 * 198.0)).abs() < 1e-9);
        // 1 s later the mid was (100 + 101) / 2; 10 s later the same; 60 s later is past the end
        let m1 = (100.5 / 99.0 - 1.0) * 1e4;
        assert!((f.after[0].unwrap() - m1).abs() < 1e-9 && (f.after[1].unwrap() - m1).abs() < 1e-9 && f.after[2].is_none(), "{:?}", f.after);
        assert_eq!((a.markouts[0].n, a.markouts[2].n), (1, 0));
        // profit = the spread earned against the mid + what the inventory made - fees
        let p = a.pnl.unwrap();
        assert!((p - (a.cash + 2.0 * 100.5)).abs() < 1e-9 && (a.edge - 2.0).abs() < 1e-9 && (a.moves.unwrap() - 1.0).abs() < 1e-9);
        // held long: at the touch it is the bid's worth; the spread is the book's at the end
        assert_eq!(a.touch, Some(100.0));
        assert!((a.pnl_touch.unwrap() - (a.cash + 200.0)).abs() < 1e-9 && (a.spread_bps.unwrap() - 1.0 / 100.5 * 1e4).abs() < 1e-9);
        // both sides rested from the first moment to the end
        assert_eq!((a.covered_ms, a.bid_ms, a.ask_ms), (13_000, 2_000, 13_000));
        assert_eq!((a.orders, a.cancels, a.refused, a.holes), (2, 0, 0, 0));
    }

    /// Hyperliquid sends the book of a block first and the block's trades after it, with one time. The book already
    /// shows the trade: the 3 coins sold are gone from the queue once, not twice.
    #[test]
    fn a_trade_after_the_book_that_shows_it_is_counted_once() {
        let first = book(1_000, &[(99.0, 5.0), (98.0, 10.0)], &[(101.0, 5.0), (102.0, 10.0)]);
        let end = |left: f64| vec![lv(3_000, 1, 99.0, left), lv(4_000, -1, 102.0, 9.0)];
        let ask = QuoteCfg { book_first: true, ..cfg(rule(Spread::Ticks(1.0), Size::Coins(1.0)), 0, 0) };
        for sold in [3.0, 5.0] {
            let left = 5.0 - sold;
            let as_it_came = [vec![first.clone(), lv(2_000, 1, 99.0, left), tr(2_000, 99.0, sold, -1)], end(left)].concat();
            let trade_first = [vec![first.clone(), tr(2_000, 99.0, sold, -1), lv(2_000, 1, 99.0, left)], end(left)].concat();
            let (a, b) = (quote(&as_it_came, &ask), quote(&trade_first, &ask));
            assert_eq!((a.fills_n, b.fills_n), (0, 0), "{sold} sold of the 5 ahead: {:?}", a.fills);
            // one coin more than was ahead is ours, in either order
            let more = |ev: Vec<Event>| quote(&[ev, vec![tr(5_000, 99.0, left + 1.0, -1), lv(5_000, 1, 99.0, 0.0)]].concat(), &ask);
            for q in [more(as_it_came), more(trade_first)] { assert_eq!((q.fills_n, q.fills[0].t, q.fills[0].coins), (1, 5_000, 1.0)); }
        }
    }

    /// Lighter prints a trade up to 100 ms before the book that shows it, often just after a book of the same time that
    /// does not: there the order the events came in is the true one, and it stays.
    #[test]
    fn a_trade_the_book_does_not_show_yet_keeps_its_place() {
        let ev = vec![
            book(1_000, &[(99.0, 5.0), (98.0, 10.0)], &[(101.0, 5.0), (102.0, 10.0)]),
            // one more joins behind ours; the book of this moment does not show the sale of 3 yet, 100 ms later it does
            lv(2_000, 1, 99.0, 6.0), tr(2_000, 99.0, 3.0, -1), lv(2_100, 1, 99.0, 3.0),
            // 2 more: what was left ahead; and one more, ours
            tr(3_000, 99.0, 2.0, -1), lv(3_100, 1, 99.0, 1.0),
            tr(4_000, 99.0, 1.0, -1), lv(4_100, -1, 102.0, 9.0),
        ];
        let c = cfg(rule(Spread::Ticks(1.0), Size::Coins(1.0)), 0, 0);
        let q = quote(&ev, &c);
        assert_eq!((q.fills_n, q.fills[0].t, q.fills[0].coins), (1, 4_000, 1.0));
        // read as if the book came first, the sale would be taken for coins that left, and ours would fill too early
        assert_eq!(quote(&ev, &QuoteCfg { book_first: true, ..c }).fills[0].t, 3_000);
    }

    /// A quote that would take when it reaches the book is refused; a cancel takes its time and the quote can
    /// fill until it lands.
    #[test]
    fn refused_and_cancelled_quotes() {
        let ev = vec![
            book(1_000, &[(99.0, 5.0)], &[(101.0, 5.0)]),
            // before our quotes arrive (500 ms) the book jumps up: our ask at 101 would take the new bid
            lv(1_200, -1, 101.0, 0.0), lv(1_200, -1, 103.0, 5.0), lv(1_200, 1, 101.0, 3.0),
            lv(1_800, 1, 101.0, 2.0),
        ];
        let mut r = rule(Spread::Ticks(1.0), Size::Coins(1.0));
        r.sides = Sides::Ask;
        let a = quote(&ev, &cfg(r, 500, 500));
        assert_eq!((a.orders, a.refused, a.fills_n), (1, 1, 0));
        assert_eq!(a.ask_ms, 0);

        // a refresh moves the ask while a buyer comes: the old quote fills before its cancel lands
        let ev = vec![
            book(1_000, &[(99.0, 5.0)], &[(101.0, 5.0), (102.0, 5.0)]),
            lv(1_500, 1, 100.0, 1.0),
            lv(2_000, 1, 100.0, 2.0),
            // our ask joined at 101 behind 5; the refresh at 2 000 wants it at 102 (mid 100.5 + 1 tick = 101.5 up)
            tr(2_100, 101.0, 6.0, 1), lv(2_100, -1, 101.0, 0.0),
            lv(3_000, 1, 100.0, 3.0),
        ];
        let mut r = rule(Spread::Ticks(1.0), Size::Coins(1.0));
        (r.sides, r.refresh_ms) = (Sides::Ask, 1_000);
        let a = quote(&ev, &cfg(r, 0, 300));
        assert_eq!((a.orders, a.cancels), (2, 1));
        assert_eq!(a.fills.iter().map(|f| (f.t, f.price, f.coins)).collect::<Vec<_>>(), vec![(2_100, 101.0, 1.0)]);
        assert_eq!(a.inv, -1.0);
    }

    #[test]
    fn the_inventory_limit_and_one_side() {
        // sellers keep hitting the bid: once 3 coins are held no bid is quoted
        let mut ev = vec![book(1_000, &[(99.0, 1.0)], &[(101.0, 1.0)])];
        for k in 1..10 { let t = 1_000 + k * 1_000; ev.push(tr(t, 99.0, 2.0, -1)); ev.push(lv(t, 1, 99.0, 1.0)); }
        let mut r = rule(Spread::Ticks(1.0), Size::Coins(1.0));
        (r.max_inv, r.refresh_ms) = (3.0, 500);
        let a = quote(&ev, &cfg(r, 0, 0));
        assert_eq!((a.inv, a.fills_n, a.sold), (3.0, 3, 0.0));
        assert!(a.fills.iter().all(|f| f.side == 1));
        // the same in dollars: $300 at a mid of 100
        r.size = Size::Usd(100.0);
        r.max_inv = 300.0;
        assert_eq!(quote(&ev, &cfg(r, 0, 0)).inv, 3.0);
        // only the ask: nothing is bought
        r.sides = Sides::Ask;
        assert_eq!(quote(&ev, &cfg(r, 0, 0)).fills_n, 0);
        // a skew moves both quotes down once something is held: half the limit held, 100 bps at the full limit
        let mut q = Quoter::new(cfg(Rule { spread: Spread::Bps(10.0), size: Size::Coins(1.0), refresh_ms: 0, max_inv: 2.0, skew_bps: 100.0, sides: Sides::Both }, 0, 0));
        q.push(&[book(1_000, &[(99.9, 5.0), (99.0, 1.0)], &[(100.1, 5.0), (101.0, 1.0)])]);
        q.close();
        q.q.inv = 1.0;
        q.push(&[lv(2_000, 1, 99.8, 1.0)]);
        q.close();
        // centre 100 * (1 - 0.01 * 0.5) = 99.5; half 0.0995: bid 99.40, ask 99.60 is through the best bid, so 100.0
        let prices: Vec<(i8, f64)> = q.orders.values().map(|o| (o.side, o.price)).collect();
        assert!(prices.contains(&(1, 99.4)) && prices.contains(&(-1, 100.0)), "{prices:?}");
    }

    /// A hole forgets every quote, starts the venue again from the book after it, and its time is not counted.
    #[test]
    fn a_hole_is_not_quoted() {
        let ev = vec![
            book(1_000, &[(99.0, 1.0)], &[(101.0, 1.0)]),
            lv(2_000, 1, 99.0, 2.0),
            // nine seconds of nothing, then the book again; a trade through our old bid fills nothing
            book(11_000, &[(98.0, 1.0)], &[(100.0, 1.0)]),
            tr(11_500, 99.0, 5.0, -1),
            lv(12_000, 1, 98.0, 2.0),
        ];
        let a = quote(&ev, &cfg(rule(Spread::Ticks(1.0), Size::Coins(1.0)), 0, 0));
        assert_eq!(a.holes, 1);
        assert_eq!(a.covered_ms, 2_000);
        assert_eq!(a.fills_n, 0);
        // after the hole the quotes go out again, around the new book
        assert_eq!(a.orders, 4);
    }

    /// A tally kept and taken up again goes on from where it was.
    #[test]
    fn a_resumed_quoter_goes_on() {
        let ev = vec![book(1_000, &[(99.0, 1.0)], &[(101.0, 1.0)]), tr(2_000, 99.0, 3.0, -1), lv(2_000, 1, 99.0, 0.0), lv(2_500, 1, 98.0, 1.0)];
        let c = cfg(rule(Spread::Ticks(1.0), Size::Coins(1.0)), 0, 0);
        let mut q = Quoter::new(c);
        q.push(&ev);
        q.close();
        let kept = q.answer();
        assert_eq!(kept.fills_n, 1);
        let text = serde_json::to_string(&kept).unwrap();
        let mut again = Quoter::resume(c, serde_json::from_str(&text).unwrap());
        again.push(&[book(3_000, &[(98.0, 1.0)], &[(100.0, 1.0)]), lv(3_100, 1, 98.0, 2.0)]);
        again.close();
        let a = again.answer();
        assert_eq!((a.fills_n, a.inv, a.holes, a.from), (1, 1.0, 1, 1_000));
        assert_eq!(a.covered_ms, kept.covered_ms + 100);
        assert_eq!(a.tick, Some(1.0));
    }
}
