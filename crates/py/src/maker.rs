//! A maker bot's half of paper market making: the quoter of `truefill-fill` (the one the app's own quoting rule runs
//! on, over the same simulated venue) driven from inside the bot's process, asking the bot's `on_book` instead of the
//! rule. The app hands this process the book's events a page at a time (`truefill.worker`, `maker_push`); nothing
//! else crosses the pipe per event, so a bot is only called when it may act.

use std::sync::{Arc, Mutex};

use pyo3::exceptions::{PyRuntimeError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyList, PyTuple};

use truefill_core::tape::{self, Event};
use truefill_fill::{Maker, QuoteCfg, Quoted, Quoter, Seen, Want, Working};

/// The most levels a side of `Book` holds.
const LEVELS: usize = 50;

/// The order book as it is when your bot is asked: the recorded book of the venue (your own quotes are not in it).
#[pyclass(frozen, module = "truefill._core")]
pub struct Book {
    t: i64,
    tick: f64,
    bids: Vec<(f64, f64)>,
    asks: Vec<(f64, f64)>,
    trades: Vec<(i64, f64, f64, i8)>,
    why: &'static str,
    held: f64,
    cash: f64,
    fills: u64,
    pnl: f64,
    quotes: Vec<Working>,
}

#[pymethods]
impl Book {
    /// The stream's time now, in milliseconds since 1970, UTC.
    #[getter]
    fn t(&self) -> i64 { self.t }
    /// The best bid's price.
    #[getter]
    fn bid(&self) -> f64 { self.bids.first().map_or(f64::NAN, |x| x.0) }
    /// The best ask's price.
    #[getter]
    fn ask(&self) -> f64 { self.asks.first().map_or(f64::NAN, |x| x.0) }
    /// The coins others rest at the best bid.
    #[getter]
    fn bid_size(&self) -> f64 { self.bids.first().map_or(0.0, |x| x.1) }
    /// The coins others rest at the best ask.
    #[getter]
    fn ask_size(&self) -> f64 { self.asks.first().map_or(0.0, |x| x.1) }
    /// Halfway between the best bid and the best ask.
    #[getter]
    fn mid(&self) -> f64 { (self.bid() + self.ask()) / 2.0 }
    /// The best ask less the best bid, in bps of the mid.
    #[getter]
    fn spread_bps(&self) -> f64 { (self.ask() - self.bid()) / self.mid() * 1e4 }
    /// The book's price step. A quote is put on it: a bid's price rounded down, an ask's up.
    #[getter]
    fn tick(&self) -> f64 { self.tick }
    /// The best `n` bid levels, best first, as `(price, coins)` pairs (at most 50).
    #[pyo3(signature = (n=10))]
    fn bids(&self, n: usize) -> Vec<(f64, f64)> { self.bids.iter().take(n).copied().collect() }
    /// The best `n` ask levels, best first, as `(price, coins)` pairs (at most 50).
    #[pyo3(signature = (n=10))]
    fn asks(&self, n: usize) -> Vec<(f64, f64)> { self.asks.iter().take(n).copied().collect() }
    /// The public trades since your bot was last asked, oldest first, as `(time, price, coins, side)` tuples (the
    /// newest 1,000). `side` is the taker's: 1 a buyer who took an ask, -1 a seller who hit a bid.
    #[getter]
    fn trades(&self) -> Vec<(i64, f64, f64, i8)> { self.trades.clone() }
    /// Why your bot is asked now: `"fill"` (one of its quotes filled at this moment), `"touch"` (the best bid or ask
    /// price moved since it was last asked) or `"time"`.
    #[getter]
    fn why(&self) -> &'static str { self.why }
    #[getter(_held)]
    fn own_held(&self) -> f64 { self.held }
    #[getter(_cash)]
    fn own_cash(&self) -> f64 { self.cash }
    #[getter(_fills)]
    fn own_fills(&self) -> u64 { self.fills }
    #[getter(_pnl)]
    fn own_pnl(&self) -> f64 { self.pnl }
    #[getter(_quotes)]
    fn own_quotes(&self) -> Vec<Quote> { self.quotes.iter().map(|w| Quote { side: w.side, price: w.price, coins: w.coins, resting: w.resting }).collect() }
    fn __repr__(&self) -> String { format!("Book(t={}, bid={}, ask={}, why={:?})", self.t, self.bid(), self.ask(), self.why) }
}

/// A quote: an order that only rests on the book. `self.bid(price, coins)` and `self.ask(price, coins)` make one;
/// `self.quotes` lists those working.
#[pyclass(frozen, module = "truefill._core")]
#[derive(Clone)]
pub struct Quote {
    side: i8,
    price: f64,
    coins: f64,
    resting: bool,
}

#[pymethods]
impl Quote {
    #[new]
    fn new(side: i8, price: f64, coins: f64) -> PyResult<Quote> {
        if side != 1 && side != -1 { return Err(PyValueError::new_err("a quote's side is 1 (a bid) or -1 (an ask)")); }
        Ok(Quote { side, price, coins, resting: false })
    }
    /// 1 a bid (it buys), -1 an ask (it sells).
    #[getter]
    fn side(&self) -> i8 { self.side }
    /// Its price.
    #[getter]
    fn price(&self) -> f64 { self.price }
    /// The coins it buys or sells; of a quote working, what is left of it.
    #[getter]
    fn coins(&self) -> f64 { self.coins }
    /// True once the venue said it rests on the book; False while it is on its way.
    #[getter]
    fn resting(&self) -> bool { self.resting }
    fn __repr__(&self) -> String { format!("{}({}, {})", if self.side > 0 { "bid" } else { "ask" }, self.price, self.coins) }
}

/// A mistake of the bot, kept until the call that asked it returns.
type Slot = Arc<Mutex<Option<PyErr>>>;

/// The bot, asked by the quoter.
struct PyMaker {
    bot: Py<PyAny>,
    refresh: i64,
    fill: bool,
    touch: bool,
    err: Slot,
}

impl PyMaker {
    fn wants(list: &Bound<'_, PyAny>) -> PyResult<Vec<Want>> {
        let bad = || PyTypeError::new_err("on_book returns a list of quotes made with self.bid(price, coins) and self.ask(price, coins), or None to leave the quotes as they are");
        let mut out = Vec::new();
        for x in list.try_iter().map_err(|_| bad())? {
            let x = x?;
            if let Ok(q) = x.cast::<Quote>() {
                let q = q.get();
                out.push(Want { side: q.side, price: q.price, coins: q.coins });
            } else if let Ok(t) = x.cast::<PyTuple>() {
                let (side, price, coins): (i8, f64, f64) = t.extract().map_err(|_| bad())?;
                out.push(Want { side, price, coins });
            } else {
                return Err(bad());
            }
        }
        Ok(out)
    }
}

impl Maker for PyMaker {
    fn refresh_ms(&self) -> i64 { self.refresh }
    fn on_fill(&self) -> bool { self.fill }
    fn on_touch(&self) -> bool { self.touch }

    fn decide(&mut self, s: &Seen) -> Result<Option<Vec<Want>>, String> {
        Python::attach(|py| {
            let book = Book {
                t: s.t, tick: s.tick, bids: s.book.bids(LEVELS), asks: s.book.asks(LEVELS),
                trades: s.trades.iter().map(|x| (x.t, x.price, x.coins, x.side)).collect(), why: s.why.as_str(),
                held: s.inv, cash: s.cash, fills: s.fills, pnl: s.pnl, quotes: s.quotes.clone(),
            };
            let asked = (|| -> PyResult<Option<Vec<Want>>> {
                let book = Py::new(py, book)?;
                let bot = self.bot.bind(py);
                bot.setattr(pyo3::intern!(py, "_book"), &book)?;
                let got = bot.call_method1(pyo3::intern!(py, "on_book"), (book,))?;
                if got.is_none() { return Ok(None); }
                Ok(Some(PyMaker::wants(&got)?))
            })();
            asked.map_err(|e| {
                let m = e.to_string();
                *self.err.lock().unwrap() = Some(e);
                m
            })
        })
    }
}

/// A quoter in this process: the app's quoting rule, or a maker bot asked through `on_book`. The answer is the
/// app's `Quoted`, as JSON.
#[pyclass(unsendable, module = "truefill._core")]
pub struct Quoting {
    q: Quoter,
    err: Slot,
}

impl Quoting {
    /// The bot's mistake, or the quoter's own, once there is one.
    fn check(&self) -> PyResult<()> {
        if let Some(e) = self.err.lock().unwrap().take() { return Err(e); }
        match self.q.failed() { Some(m) => Err(PyValueError::new_err(m.to_string())), None => Ok(()) }
    }
}

#[pymethods]
impl Quoting {
    /// `cfg`: the setup as JSON (`QuoteCfg`); `kept`: an answer to go on from (a bot that was stopped by a restart);
    /// `bot`: an instance of a `Maker` subclass (None: the rule of `cfg`).
    #[new]
    #[pyo3(signature = (cfg, kept=None, bot=None))]
    fn new(cfg: &str, kept: Option<&str>, bot: Option<&Bound<'_, PyAny>>) -> PyResult<Quoting> {
        let cfg: QuoteCfg = serde_json::from_str(cfg).map_err(|e| PyValueError::new_err(format!("the quoting setup is not understood: {e}")))?;
        let mut q = match kept {
            Some(k) => Quoter::resume(cfg, serde_json::from_str::<Quoted>(k).map_err(|e| PyValueError::new_err(format!("the kept answer is not understood: {e}")))?),
            None => Quoter::new(cfg),
        };
        let err: Slot = Arc::new(Mutex::new(None));
        if let Some(bot) = bot {
            let refresh: f64 = bot.getattr("refresh_ms")?.extract().map_err(|_| PyTypeError::new_err("refresh_ms is a number of milliseconds"))?;
            if !(refresh.is_finite() && (0.0..=3_600_000.0).contains(&refresh)) { return Err(PyValueError::new_err("refresh_ms is 0 to 3,600,000 (an hour)")); }
            let fill: bool = bot.getattr("look_on_fill")?.is_truthy()?;
            let touch: bool = bot.getattr("look_on_touch")?.is_truthy()?;
            q = q.with_maker(Box::new(PyMaker { bot: bot.clone().unbind(), refresh: refresh as i64, fill, touch, err: err.clone() }));
        }
        Ok(Quoting { q, err })
    }

    /// Events as bytes (the recording's own encoding, times from 0), in time order, each once.
    fn push(&mut self, tape_bytes: &[u8]) -> PyResult<()> {
        let ev = tape::decode(tape_bytes, 0).map_err(|e| PyValueError::new_err(format!("the events are not understood: {e}")))?;
        self.q.push(&ev);
        self.check()
    }

    /// Events as tuples, for tests: `("book", t, bids, asks)`, `("level", t, side, price, coins)`,
    /// `("trade", t, price, coins, side)`.
    fn push_events(&mut self, events: &Bound<'_, PyList>) -> PyResult<()> {
        let mut ev = Vec::with_capacity(events.len());
        for x in events.iter() {
            let kind: String = x.get_item(0)?.extract()?;
            ev.push(match kind.as_str() {
                "book" => { let (_, t, bids, asks): (String, i64, Vec<(f64, f64)>, Vec<(f64, f64)>) = x.extract()?; Event::Book { t, bids, asks } }
                "level" => { let (_, t, side, price, size): (String, i64, i8, f64, f64) = x.extract()?; Event::Level { t, side, price, size } }
                "trade" => { let (_, t, price, size, side): (String, i64, f64, f64, i8) = x.extract()?; Event::Trade { t, price, size, side, hidden: false } }
                k => return Err(PyValueError::new_err(format!("no event is called {k}"))),
            });
        }
        self.q.push(&ev);
        self.check()
    }

    /// The next events come after a hole (some were lost on the way).
    fn broken(&mut self) { self.q.broken(); }

    /// Take in the moment being gathered.
    fn close(&mut self) -> PyResult<()> { self.q.close(); self.check() }

    /// The end of the stream.
    fn finish(&mut self) -> PyResult<()> { self.q.finish(); self.check() }

    /// `(time reached, fills, coins held, profit marked to the mid)`.
    fn glance(&self) -> (Option<i64>, u64, f64, Option<f64>) { let g = self.q.glance(); (g.t, g.fills, g.inv, g.pnl) }

    /// The answer as it stands, as JSON.
    fn answer(&self) -> PyResult<String> { serde_json::to_string(&self.q.answer()).map_err(|e| PyRuntimeError::new_err(e.to_string())) }
}
