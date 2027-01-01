//! `truefill._core`: the compiled half of the Python library. It holds one market's bars, runs a bot over them
//! with the same engine the app uses, and computes every indicator with the same code the chart draws.
//!
//! A bot only ever sees closed bars. The session keeps a cursor (the bar about to open); a `Series` reads up to
//! the bar before it, so one cached `Series` object stays correct as the test moves forward.
//!
//! A maker bot (`maker.rs`) runs here too: the app's quoter, asking the bot when it may act.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use pyo3::basic::CompareOp;
use pyo3::exceptions::{PyAttributeError, PyIndexError, PyRuntimeError, PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PyTuple};

use truefill_core::engine::{Act, Cfg, Market, Sim, Size};
use truefill_core::ind::{needs, registry, thirty_days, Ind, PVal, Params, END_FIGURE, NOT_LIVE};
use truefill_core::rules::{self, Rule, Way};
use truefill_core::{dataset, Data};

mod maker;
mod names;

/// Which indicator made a series, so a rule can read it again (`above(rsi(14), 50)`).
struct Tag {
    id: &'static str,
    p: Params,
    src: Option<Arc<Vec<f64>>>,
}

/// A series of numbers, one per bar, as of the last closed bar.
#[pyclass(frozen, module = "truefill._core")]
pub struct Series {
    v: Arc<Vec<f64>>,
    cur: Arc<AtomicUsize>,
    tag: Option<Arc<Tag>>,
}

impl Series {
    fn seen(&self) -> usize { self.cur.load(Ordering::Relaxed).min(self.v.len()) }
    fn at(&self, k: isize) -> PyResult<f64> {
        let n = self.cur.load(Ordering::Relaxed) as isize;
        let i = if k < 0 { n + k } else { k };
        if i < 0 { return Err(PyIndexError::new_err(format!("there are only {n} closed bars, [{k}] is before the first"))); }
        if k >= 0 && i >= n { return Err(PyIndexError::new_err(format!("bar {k} has not closed yet (the last closed bar is {})", n - 1))); }
        Ok(self.v.get(i as usize).copied().unwrap_or(f64::NAN))
    }
    fn with(&self, v: Vec<f64>) -> Series { Series { v: Arc::new(v), cur: self.cur.clone(), tag: None } }
    fn zip(&self, other: &Bound<'_, PyAny>, f: impl Fn(f64, f64) -> f64) -> PyResult<Series> {
        if let Ok(s) = other.cast::<Series>() {
            let b = &s.get().v;
            Ok(self.with((0..self.v.len()).map(|i| f(self.v[i], b.get(i).copied().unwrap_or(f64::NAN))).collect()))
        } else if let Ok(l) = other.cast::<Lines>() {
            let b = l.get().value.get().v.clone();
            Ok(self.with((0..self.v.len()).map(|i| f(self.v[i], b.get(i).copied().unwrap_or(f64::NAN))).collect()))
        } else {
            let x: f64 = other.extract().map_err(|_| PyTypeError::new_err("a series works with a number or another series"))?;
            Ok(self.with(self.v.iter().map(|a| f(*a, x)).collect()))
        }
    }
    fn other_last(other: &Bound<'_, PyAny>) -> PyResult<f64> {
        if let Ok(s) = other.cast::<Series>() { s.get().at(-1) }
        else if let Ok(l) = other.cast::<Lines>() { l.get().value.get().at(-1) }
        else { other.extract::<f64>().map_err(|_| PyTypeError::new_err("compare a series with a number or another series")) }
    }
}

#[pymethods]
impl Series {
    /// The value at the last closed bar.
    #[getter]
    fn last(&self) -> PyResult<f64> { self.at(-1) }
    /// `[-1]` is the last closed bar, `[-2]` the one before; `[0]` is the first bar of the data.
    fn __getitem__(&self, k: isize) -> PyResult<f64> { self.at(k) }
    fn __len__(&self) -> usize { self.seen() }
    fn __float__(&self) -> PyResult<f64> { self.at(-1) }
    fn __repr__(&self) -> String { format!("Series(last={}, bars={})", self.at(-1).unwrap_or(f64::NAN), self.seen()) }
    /// Every closed bar as a list of plain numbers, oldest first; a value that is not a number yet is `nan`. For Python's
    /// own `min`, `max` and `sum`: `min(x.tolist()[-120:])`.
    fn tolist(&self) -> Vec<f64> { self.v[..self.seen()].to_vec() }
    /// All values, including bars drawn ahead of the last one. For drawing, never for trading.
    fn _all(&self) -> Vec<f64> { self.v.to_vec() }
    fn __add__(&self, o: &Bound<'_, PyAny>) -> PyResult<Series> { self.zip(o, |a, b| a + b) }
    fn __radd__(&self, o: &Bound<'_, PyAny>) -> PyResult<Series> { self.zip(o, |a, b| b + a) }
    fn __sub__(&self, o: &Bound<'_, PyAny>) -> PyResult<Series> { self.zip(o, |a, b| a - b) }
    fn __rsub__(&self, o: &Bound<'_, PyAny>) -> PyResult<Series> { self.zip(o, |a, b| b - a) }
    fn __mul__(&self, o: &Bound<'_, PyAny>) -> PyResult<Series> { self.zip(o, |a, b| a * b) }
    fn __rmul__(&self, o: &Bound<'_, PyAny>) -> PyResult<Series> { self.zip(o, |a, b| b * a) }
    fn __truediv__(&self, o: &Bound<'_, PyAny>) -> PyResult<Series> { self.zip(o, |a, b| a / b) }
    fn __rtruediv__(&self, o: &Bound<'_, PyAny>) -> PyResult<Series> { self.zip(o, |a, b| b / a) }
    fn __neg__(&self) -> Series { self.with(self.v.iter().map(|a| -a).collect()) }
    fn __abs__(&self) -> Series { self.with(self.v.iter().map(|a| a.abs()).collect()) }
    /// Comparisons read the last closed bar: `rsi(14) > 70`.
    fn __richcmp__(&self, o: &Bound<'_, PyAny>, op: CompareOp) -> PyResult<bool> {
        let (a, b) = (self.at(-1)?, Series::other_last(o)?);
        Ok(match op { CompareOp::Lt => a < b, CompareOp::Le => a <= b, CompareOp::Gt => a > b, CompareOp::Ge => a >= b, CompareOp::Eq => a == b, CompareOp::Ne => a != b })
    }
    /// The same series `bars` bars ago.
    fn shift(&self, bars: usize) -> Series { self.with(truefill_core::series::ago(&self.v, bars)) }
    /// 1 on the bar the series goes from at or under `level` to over it, else 0.
    fn crossed_over(&self, level: &Bound<'_, PyAny>) -> PyResult<Series> {
        let l = self.zip(level, |_, b| b)?;
        Ok(self.with((0..self.v.len()).map(|i| if i > 0 && self.v[i] > l.v[i] && self.v[i - 1] <= l.v[i - 1] { 1.0 } else { 0.0 }).collect()))
    }
    /// 1 on the bar the series goes from at or over `level` to under it, else 0.
    fn crossed_under(&self, level: &Bound<'_, PyAny>) -> PyResult<Series> {
        let l = self.zip(level, |_, b| b)?;
        Ok(self.with((0..self.v.len()).map(|i| if i > 0 && self.v[i] < l.v[i] && self.v[i - 1] >= l.v[i - 1] { 1.0 } else { 0.0 }).collect()))
    }
}

/// An indicator that draws several lines: `macd(12, 26, 9).signal`, `bollinger(20, 2).low`.
#[pyclass(frozen, module = "truefill._core")]
pub struct Lines {
    names: Vec<String>,
    lines: Vec<Py<Series>>,
    value: Py<Series>,
    vote: Option<Py<Series>>,
    what: String,
}

#[pymethods]
impl Lines {
    fn __getattr__(&self, py: Python<'_>, name: &str) -> PyResult<Py<Series>> {
        match self.names.iter().position(|n| n == name) {
            Some(i) => Ok(self.lines[i].clone_ref(py)),
            None => Err(PyAttributeError::new_err(format!("{} has no line called {name}. It has: {}", self.what, self.names.join(", ")))),
        }
    }
    /// Every line it draws, in order.
    #[getter]
    fn lines(&self, py: Python<'_>) -> Vec<Py<Series>> { self.lines.iter().map(|l| l.clone_ref(py)).collect() }
    /// The name of each line, in order: `macd(12, 26, 9).names` is `["macd", "signal", "hist"]`.
    #[getter]
    fn names(&self) -> Vec<String> { self.names.clone() }
    /// The figure the chart shows for it, as a series: its first line unless the reference names another. The lines
    /// themselves stand for it in a comparison: `adx(14) > 25`.
    #[getter]
    fn value(&self, py: Python<'_>) -> Py<Series> { self.value.clone_ref(py) }
    /// 1 where it points up, -1 down, 0 nowhere.
    #[getter]
    fn direction(&self, py: Python<'_>) -> PyResult<Py<Series>> {
        self.vote.as_ref().map(|v| v.clone_ref(py)).ok_or_else(|| PyValueError::new_err(format!("{} has no direction", self.what)))
    }
    /// Its figure at the last closed bar: `adx(14).last` is `adx(14).adx.last`.
    #[getter]
    fn last(&self) -> PyResult<f64> { self.value.get().at(-1) }
    fn __getitem__(&self, k: isize) -> PyResult<f64> { self.value.get().at(k) }
    fn __float__(&self) -> PyResult<f64> { self.value.get().at(-1) }
    fn __richcmp__(&self, o: &Bound<'_, PyAny>, op: CompareOp) -> PyResult<bool> { self.value.get().__richcmp__(o, op) }
    fn __repr__(&self) -> String { format!("{}: {}", self.what, self.names.join(", ")) }
}

/// The bar that has just closed. It stays that bar: one a bot keeps on `self` is still the same bar later.
#[pyclass(frozen, module = "truefill._core")]
pub struct Bar {
    d: Arc<Data>,
    i: usize,
}

#[pymethods]
impl Bar {
    /// Open time in milliseconds since 1970, UTC.
    #[getter]
    fn time(&self) -> i64 { self.d.t[self.i] }
    /// The price it opened at.
    #[getter]
    fn open(&self) -> f64 { self.d.o[self.i] }
    /// Its highest price.
    #[getter]
    fn high(&self) -> f64 { self.d.h[self.i] }
    /// Its lowest price.
    #[getter]
    fn low(&self) -> f64 { self.d.l[self.i] }
    /// The price it closed at.
    #[getter]
    fn close(&self) -> f64 { self.d.c[self.i] }
    /// What traded during it, in coins.
    #[getter]
    fn volume(&self) -> f64 { self.d.v[self.i] }
    /// Its number in the data, from 0.
    #[getter]
    fn index(&self) -> usize { self.i }
    fn __repr__(&self) -> String { let i = self.i; format!("Bar(time={}, open={}, high={}, low={}, close={})", self.d.t[i], self.d.o[i], self.d.h[i], self.d.l[i], self.d.c[i]) }
}

#[derive(Clone, Copy, Default)]
struct Snap {
    cash: f64,
    pos: i8,
    entry: f64,
    qty: f64,
    entry_bar: usize,
    equity: f64,
}

/// One market's data and one account. A bot runs inside a session.
#[pyclass(frozen, module = "truefill._core")]
pub struct Session {
    d: Arc<Data>,
    fund: Arc<Vec<f64>>,
    cur: Arc<AtomicUsize>,
    cache: Mutex<HashMap<String, Py<PyAny>>>,
    votes: Mutex<HashMap<String, Arc<Vec<i8>>>>,
    queue: Mutex<Vec<Act>>,
    snap: Mutex<Snap>,
    cfg: Mutex<Cfg>,
    /// True while a bot runs: indicators that read unclosed bars are refused.
    strict: Mutex<bool>,
    /// True for a paper bot: indicators whose figures come later than the bar are refused.
    live: Mutex<bool>,
    /// The figures of other venues this session's indicators read, by Python name: the open times of the first and the last bar
    /// that has one.
    seen: Mutex<Vec<(&'static str, i64, i64)>>,
    meta: String,
}

impl Session {
    fn of(d: Data, meta: String) -> Session {
        let fund = d.x.get("f").cloned().unwrap_or_else(|| vec![0.0; d.n]);
        let n = d.n;
        let cfg = Cfg::default();
        Session { d: Arc::new(d), fund: Arc::new(fund), cur: Arc::new(AtomicUsize::new(n)), cache: Mutex::new(HashMap::new()), votes: Mutex::new(HashMap::new()), queue: Mutex::new(Vec::new()),
            snap: Mutex::new(Snap { cash: cfg.cap, equity: cfg.cap, ..Default::default() }), cfg: Mutex::new(cfg), strict: Mutex::new(false), live: Mutex::new(false), seen: Mutex::new(Vec::new()), meta }
    }
    fn series(&self, py: Python<'_>, v: Vec<f64>, tag: Option<Tag>) -> PyResult<Py<Series>> {
        Py::new(py, Series { v: Arc::new(v), cur: self.cur.clone(), tag: tag.map(Arc::new) })
    }
    fn now(&self) -> usize { self.cur.load(Ordering::Relaxed) }

    /// An indicator that reads a figure of another venue: refused where the market has none, or it would say nothing on every
    /// bar and the bot would only look idle. Otherwise the bars that have one are kept for the report.
    fn figures(&self, x: &'static Ind) -> PyResult<()> {
        let Some(key) = needs(x.id) else { return Ok(()) };
        if *self.live.lock().unwrap() { return Err(PyValueError::new_err(format!("{}() {NOT_LIVE}, so a paper bot can not use it", x.py))); }
        let s = self.d.x.get(key).map(|s| s.as_slice()).unwrap_or_default();
        let (Some(a), Some(b)) = (s.iter().position(|q| !q.is_nan()), s.iter().rposition(|q| !q.is_nan())) else {
            // the app says why with the dataset it writes
            let why = serde_json::from_str::<serde_json::Value>(&self.meta).ok().and_then(|m| m["none"][x.py].as_str().map(|w| format!(" {w}"))).unwrap_or_default();
            return Err(PyValueError::new_err(format!("{}() has no figures on this market.{why}", x.py)));
        };
        let mut seen = self.seen.lock().unwrap();
        if !seen.iter().any(|q| q.0 == x.py) { seen.push((x.py, self.d.t[a], self.d.t[b])); }
        Ok(())
    }
}

fn arg_key(a: &Bound<'_, PyAny>) -> PyResult<String> {
    if let Ok(s) = a.cast::<Series>() { return Ok(format!("@{:p}", Arc::as_ptr(&s.get().v))); }
    if let Ok(l) = a.cast::<Lines>() { return Ok(format!("@{:p}", Arc::as_ptr(&l.get().value.get().v))); }
    if let Ok(s) = a.extract::<String>() { return Ok(format!("{s:?}")); }
    let x: f64 = a.extract().map_err(|_| PyTypeError::new_err("an indicator takes numbers, a method name, or a series as its first argument"))?;
    Ok(format!("{x}"))
}

fn tag_of(x: &Bound<'_, PyAny>) -> Option<Arc<Tag>> {
    if let Ok(s) = x.cast::<Series>() { return s.get().tag.clone(); }
    if let Ok(l) = x.cast::<Lines>() { return l.get().value.get().tag.clone(); }
    None
}

#[pymethods]
impl Session {
    /// Open a dataset file written by the app.
    #[staticmethod]
    fn load(path: &str) -> PyResult<Session> {
        let b = std::fs::read(path).map_err(|e| PyRuntimeError::new_err(format!("can not read {path}: {e}")))?;
        let (d, meta) = dataset::from_bytes(&b).map_err(PyValueError::new_err)?;
        Ok(Session::of(d, meta.to_string()))
    }
    /// Build a session from columns: time in milliseconds, prices, volume, and extra series by key
    /// (`f` is funding in percent per bar).
    #[staticmethod]
    #[pyo3(signature = (t, o, h, l, c, v, extra=None))]
    fn from_columns(t: Vec<f64>, o: Vec<f64>, h: Vec<f64>, l: Vec<f64>, c: Vec<f64>, v: Vec<f64>, extra: Option<HashMap<String, Vec<f64>>>) -> PyResult<Session> {
        let n = t.len();
        if [o.len(), h.len(), l.len(), c.len(), v.len()].iter().any(|k| *k != n) { return Err(PyValueError::new_err("every column needs one value per bar")); }
        let mut d = Data::new(t.iter().map(|x| *x as i64).collect(), o, h, l, c, v);
        for (k, s) in extra.unwrap_or_default() {
            if s.len() != n { return Err(PyValueError::new_err(format!("the series {k} has {} values for {n} bars", s.len()))); }
            d.x.insert(k, s);
        }
        Ok(Session::of(d, "{}".into()))
    }
    /// What the dataset says about itself (venue, symbol, timeframe), as JSON.
    #[getter]
    fn meta(&self) -> String { self.meta.clone() }
    #[getter]
    fn bars(&self) -> usize { self.d.n }
    /// Starting balance and taker fee (a share of notional); `lev` multiplies every order, `funding` off leaves
    /// funding out.
    #[pyo3(signature = (cap, fee, lev=1.0, funding=true))]
    fn configure(&self, cap: f64, fee: f64, lev: f64, funding: bool) {
        let mut c = self.cfg.lock().unwrap();
        c.cap = cap;
        c.fee = fee;
        c.lev = if lev.is_finite() && lev > 0.0 { lev } else { 1.0 };
        c.funding = funding;
        *self.snap.lock().unwrap() = Snap { cash: cap, equity: cap, ..Default::default() };
    }
    /// A session of a paper bot: what is not known when a bar closes is refused.
    #[setter]
    fn set_live(&self, on: bool) {
        *self.live.lock().unwrap() = on;
        // a test begins: what the one before it read of other venues is not its own, and has to be asked for again to be seen
        self.seen.lock().unwrap().clear();
        self.cache.lock().unwrap().retain(|k, _| registry().by_py(k.split('|').next().unwrap_or_default()).is_none_or(|x| needs(x.id).is_none()));
    }
    /// The figures of other venues that were read, as `(name, open time of the first bar that has one, of the last)`.
    #[getter]
    fn figures_seen(&self) -> Vec<(&'static str, i64, i64)> { self.seen.lock().unwrap().clone() }
    /// Move the cursor: `bars` closed bars are visible. Used outside a run (drawing an indicator).
    fn seek(&self, bars: usize) { self.cur.store(bars.min(self.d.n), Ordering::Relaxed); }

    /// A bot is about to be built and run: from here on `bars` closed bars are visible and what a bot may not read is refused, in
    /// its `__init__` too. Without a number that is over, and the whole data is there again.
    #[pyo3(signature = (bars=None))]
    fn guard(&self, bars: Option<usize>) {
        *self.strict.lock().unwrap() = bars.is_some();
        self.seek(bars.unwrap_or(self.d.n));
    }

    /// Run `bot` from bar `i0` to `i1`: `bot.on_bar(bar)` is called once per bar, just after the bar before it
    /// closed. Returns the report as JSON.
    /// `progress(done_bars, equity, trades, time_ms)` is called every `every` bars when given.
    /// `hands` are the person's own moves on a paper bot, `(open time of the last bar taken in, what)`: after
    /// `"pause"` the bot is not shown the bars that follow (what it holds keeps its stop and take) until
    /// `"resume"`; `"close"` ends what it holds at that bar's close.
    #[pyo3(signature = (bot, i0=300, i1=None, progress=None, every=0, hands=None))]
    #[allow(clippy::too_many_arguments)]
    fn run(&self, py: Python<'_>, bot: &Bound<'_, PyAny>, i0: usize, i1: Option<usize>, progress: Option<&Bound<'_, PyAny>>, every: usize, hands: Option<Vec<(i64, String)>>) -> PyResult<String> {
        let hands = hands.unwrap_or_default();
        let (d, fund) = (self.d.clone(), self.fund.clone());
        let i1 = i1.unwrap_or(d.n).min(d.n);
        if i0 < 2 { return Err(PyValueError::new_err("a test starts at bar 2 or later")); }
        let cfg = *self.cfg.lock().unwrap();
        let mut sim = Sim::new(Market::of(&d, &fund), cfg, i0);
        *self.snap.lock().unwrap() = Snap { cash: cfg.cap, equity: cfg.cap, ..Default::default() };
        self.queue.lock().unwrap().clear();
        *self.strict.lock().unwrap() = true;
        let res: PyResult<()> = (|| {
            if bot.hasattr("_prime")? {
                self.cur.store(i0 - 1, Ordering::Relaxed);
                bot.call_method0("_prime")?;
            }
            let on_bar = bot.getattr("on_bar")?;
            for i in i0..i1 {
                self.cur.store(i, Ordering::Relaxed);
                // the bot is shown bar i - 1: held back when the newest pause or resume up to that bar is a pause
                let paused = !hands.is_empty() && hands.iter().filter(|(t, w)| *t <= d.t[i - 1] && w != "close").next_back().is_some_and(|(_, w)| w == "pause");
                if !paused { on_bar.call1((Py::new(py, Bar { d: d.clone(), i: i - 1 })?,))?; }
                for a in self.queue.lock().unwrap().drain(..) { sim.place(a); }
                sim.step(i);
                if hands.iter().any(|(t, w)| *t == d.t[i] && w == "close") { sim.close_now(i, "By hand"); }
                *self.snap.lock().unwrap() = Snap { cash: sim.cash(), pos: sim.position(), entry: sim.entry(), qty: sim.qty(), entry_bar: sim.entry_bar().unwrap_or(0), equity: sim.equity_now() };
                if i & 1023 == 0 { py.check_signals()?; }
                if every > 0 && (i - i0) % every == 0 { if let Some(p) = progress { p.call1((i - i0, sim.equity_now(), sim.trades().len(), d.t[i]))?; } }
            }
            Ok(())
        })();
        *self.strict.lock().unwrap() = false;
        self.cur.store(d.n, Ordering::Relaxed);
        res?;
        serde_json::to_string(&sim.finish()).map_err(|e| PyRuntimeError::new_err(e.to_string()))
    }

    /// Place an order for the next open. `kind` is `"share"` (of the balance at the fill) or `"usd"`.
    #[pyo3(signature = (side, kind, amount, stop=None, take=None))]
    fn order(&self, side: i8, kind: &str, amount: f64, stop: Option<f64>, take: Option<f64>) -> PyResult<()> {
        if !(amount > 0.0) { return Err(PyValueError::new_err("the size of an order must be more than zero")); }
        for (name, v) in [("stop", stop), ("take", take)] {
            if let Some(v) = v { if !(v > 0.0 && v < 1.0) { return Err(PyValueError::new_err(format!("{name} is a share of the entry price, for example \"2%\" or 0.02"))); } }
        }
        let size = match kind { "share" => Size::Share(amount), "usd" => Size::Usd(amount), _ => return Err(PyValueError::new_err("size is \"share\" or \"usd\"")) };
        self.queue.lock().unwrap().push(Act::Open { side: if side >= 0 { 1 } else { -1 }, size, stop, take });
        Ok(())
    }
    #[pyo3(signature = (why=None))]
    fn close(&self, why: Option<String>) { self.queue.lock().unwrap().push(Act::Close { why: why.unwrap_or_else(|| "Signal".into()) }); }
    #[getter]
    fn cash(&self) -> f64 { self.snap.lock().unwrap().cash }
    #[getter]
    fn equity(&self) -> f64 { self.snap.lock().unwrap().equity }
    /// 1 long, -1 short, 0 flat.
    #[getter]
    fn position(&self) -> i8 { self.snap.lock().unwrap().pos }
    #[getter]
    fn entry(&self) -> f64 { self.snap.lock().unwrap().entry }
    #[getter]
    fn qty(&self) -> f64 { self.snap.lock().unwrap().qty }
    /// Minutes one bar of this market lasts: 60 on 1h, 240 on 4h (0 when there are fewer than two bars).
    #[getter]
    fn bar_minutes(&self) -> f64 { self.d.step_ms() as f64 / 60_000.0 }
    /// Bars the open position has been held.
    #[getter]
    fn bars_held(&self) -> usize { let s = *self.snap.lock().unwrap(); if s.pos != 0 { self.now().saturating_sub(s.entry_bar) } else { 0 } }

    /// A column of the data: `open`, `high`, `low`, `close`, `volume`, `funding` (a share per bar), or an extra key.
    fn column(&self, py: Python<'_>, name: &str) -> PyResult<Py<PyAny>> {
        let key = format!("col:{name}");
        if let Some(o) = self.cache.lock().unwrap().get(&key) { return Ok(o.clone_ref(py)); }
        let v: Vec<f64> = match name {
            "open" => self.d.o.clone(), "high" => self.d.h.clone(), "low" => self.d.l.clone(), "close" => self.d.c.clone(), "volume" => self.d.v.clone(),
            "time" => self.d.t.iter().map(|t| *t as f64).collect(),
            "funding" => self.fund.iter().map(|x| x / 100.0).collect(),
            k => self.d.x.get(k).cloned().ok_or_else(|| PyValueError::new_err(format!("this market has no series called {k}")))?,
        };
        let o = self.series(py, v, None)?.into_any();
        self.cache.lock().unwrap().insert(key, o.clone_ref(py));
        Ok(o)
    }

    /// Compute an indicator by its Python name. The first argument may be a series to compute it on.
    #[pyo3(signature = (name, *args))]
    fn ind(&self, py: Python<'_>, name: &str, args: &Bound<'_, PyTuple>) -> PyResult<Py<PyAny>> {
        let mut key = String::from(name);
        for a in args.iter() { key.push('|'); key.push_str(&arg_key(&a)?); }
        let x: &'static Ind = registry().by_py(name).ok_or_else(|| PyValueError::new_err(format!("there is no indicator called {name}")))?;
        // before the ones already worked out: a drawing made on these bars earlier is no way around it
        if *self.strict.lock().unwrap() && x.lookahead() {
            return Err(PyValueError::new_err(format!("{name}() reads bars that have not closed yet or redraws old ones, so a bot can not use it")));
        }
        if let Some(o) = self.cache.lock().unwrap().get(&key) { return Ok(o.clone_ref(py)); }
        self.figures(x)?;
        // an optional series first, then the parameters in the order of the settings sheet
        let mut it = args.iter().peekable();
        let mut src: Option<Arc<Vec<f64>>> = None;
        if let Some(a) = it.peek() {
            if let Ok(s) = a.cast::<Series>() { src = Some(s.get().v.clone()); it.next(); }
            else if let Ok(l) = a.cast::<Lines>() { src = Some(l.get().value.get().v.clone()); it.next(); }
        }
        let mut p = Params::default();
        for (q, a) in x.prm.iter().zip(it.by_ref()) {
            if q.choices.is_empty() {
                let v: f64 = a.extract().map_err(|_| PyTypeError::new_err(format!("{name}(): {} is a number", q.label.to_lowercase())))?;
                p = p.set(q.key, v);
            } else {
                let s: String = a.extract().map_err(|_| PyTypeError::new_err(format!("{name}(): {} is one of {}", q.label.to_lowercase(), q.choices.join(", ").to_lowercase())))?;
                let c = q.choices.iter().find(|c| c.eq_ignore_ascii_case(&s)).ok_or_else(|| PyValueError::new_err(format!("{name}(): {} is one of {}", q.label.to_lowercase(), q.choices.join(", ").to_lowercase())))?;
                p = p.set_s(q.key, c);
            }
        }
        if it.next().is_some() { return Err(PyTypeError::new_err(format!("{name}() takes {} values: {}", x.prm.len(), x.prm.iter().map(|q| q.label.to_lowercase()).collect::<Vec<_>>().join(", ")))); }
        let line;
        let d: &Data = match &src { Some(s) => { line = self.d.of_line(s); &line } None => &self.d };
        let r = x.run(d, Some(&p));
        let tag = || Tag { id: x.id, p: r.p.clone(), src: src.clone() };
        // what a bot may read: no line drawn back from later bars, no figure read off the end of the data
        let ys: Vec<Vec<f64>> = r.lines().into_iter().map(|y| y.to_vec()).collect();
        let value: Vec<f64> = (0..d.n).map(|i| r.seen(d, i)).collect();
        let nm = names::lines(x.id);
        let out: Py<PyAny> = if ys.len() <= 1 && nm.is_empty() {
            self.series(py, value, Some(tag()))?.into_any()
        } else {
            let mut names: Vec<String> = Vec::new();
            let mut lines = Vec::new();
            for (j, y) in ys.into_iter().enumerate() {
                names.push(nm.get(j).map(|s| s.to_string()).unwrap_or_else(|| format!("line{j}")));
                lines.push(self.series(py, y, None)?);
            }
            // lines made of others (`size` of a band)
            for (n, a, b) in names::made(x.id) {
                if let (Some(i), Some(j)) = (names.iter().position(|q| q == a), names.iter().position(|q| q == b)) {
                    let (u, w) = (lines[i].get().v.clone(), lines[j].get().v.clone());
                    names.push(n.to_string());
                    lines.push(self.series(py, (0..u.len()).map(|k| u[k] - w.get(k).copied().unwrap_or(f64::NAN)).collect(), None)?);
                }
            }
            let vote = match r.vote(d) { Some(v) => Some(self.series(py, v.iter().map(|x| *x as f64).collect(), None)?), None => None };
            Py::new(py, Lines { names, lines, value: self.series(py, value, Some(tag()))?, vote, what: format!("{name}()") })?.into_any()
        };
        self.cache.lock().unwrap().insert(key, out.clone_ref(py));
        Ok(out)
    }

    /// A rule's vote at the last closed bar: 1 up, -1 down, 0 nothing, 2 a filter that passes.
    /// `way` is side, over, dip, gate, cap or busy. `bars`: the average busy compares with.
    #[pyo3(signature = (way, x=None, level=None, bars=None))]
    fn rule(&self, way: &str, x: Option<&Bound<'_, PyAny>>, level: Option<f64>, bars: Option<f64>) -> PyResult<i8> {
        let w = Way::parse(way).ok_or_else(|| PyValueError::new_err("unknown rule"))?;
        let i = self.now();
        if i == 0 { return Ok(0); }
        if w == Way::Busy {
            let lv = level.unwrap_or(1.5);
            if bars.is_some_and(|n| !(2.0..=200.0).contains(&n)) { return Err(PyValueError::new_err("busy() averages 2 to 200 bars")); }
            let key = format!("busy|{lv}|{bars:?}");
            let v = self.vote_of(&key, || Rule::busy(lv, bars).map(|r| r.read(&self.d)).unwrap_or_default());
            return Ok(v.get(i - 1).copied().unwrap_or(0));
        }
        let x = x.ok_or_else(|| PyTypeError::new_err("this rule reads an indicator"))?;
        match tag_of(x) {
            Some(t) => {
                let ind = registry().get(t.id).ok_or_else(|| PyValueError::new_err("unknown indicator"))?;
                let lv = level.unwrap_or_else(|| rules::level(ind, w));
                let key = format!("{way}|{}|{:?}|{lv}|{}", t.id, t.p, t.src.as_ref().map(|s| format!("{:p}", Arc::as_ptr(s))).unwrap_or_default());
                let v = self.vote_of(&key, || {
                    let r = Rule { id: t.id.to_string(), way: w, lv, p: t.p.clone() };
                    match &t.src { Some(s) => r.read(&self.d.of_line(s)), None => r.read(&self.d) }
                });
                Ok(v.get(i - 1).copied().unwrap_or(0))
            }
            None => {
                // a series of the user's own: no middle to mirror around, so it only ever says "yes" or nothing
                let v = Series::other_last(x)?;
                let lv = level.ok_or_else(|| PyTypeError::new_err("give the level to compare with"))?;
                Ok(match w {
                    Way::Over => (v > lv) as i8,
                    Way::Dip => (v < lv) as i8,
                    Way::Gate => if v > lv { 2 } else { 0 },
                    Way::Cap => if v < lv { 2 } else { 0 },
                    _ => return Err(PyTypeError::new_err("direction() reads an indicator, not a series of your own")),
                })
            }
        }
    }
}

impl Session {
    fn vote_of(&self, key: &str, make: impl FnOnce() -> Vec<i8>) -> Arc<Vec<i8>> {
        if let Some(v) = self.votes.lock().unwrap().get(key) { return v.clone(); }
        let v = Arc::new(make());
        self.votes.lock().unwrap().insert(key.to_string(), v.clone());
        v
    }
}

/// Every indicator: Python name, parameters, group. The library makes one function per entry from this.
#[pyfunction]
fn indicators(py: Python<'_>) -> PyResult<Py<PyList>> {
    let out = PyList::empty(py);
    for x in &registry().list {
        let d = PyDict::new(py);
        d.set_item("id", x.id)?;
        d.set_item("py", x.py)?;
        d.set_item("name", x.name)?;
        d.set_item("group", x.cat)?;
        d.set_item("about", x.w)?;
        d.set_item("lookahead", x.lookahead())?;
        // false = a drawing for the chart: its figure is read off the newest bar, so a bot gets none, and no direction either
        d.set_item("figure", !END_FIGURE.contains(&x.id))?;
        d.set_item("lines", names::lines(x.id).to_vec())?;
        // how `direction()` reads it: the close against its line, itself against its middle, a rule of its own, or not at all
        let side = match &x.o.vt {
            truefill_core::ind::Vote::Never => "none",
            truefill_core::ind::Vote::Default if !x.o.own => "price",
            truefill_core::ind::Vote::Default => if x.o.mid.is_some() { "middle" } else { "none" },
            _ => "own",
        };
        d.set_item("side", side)?;
        // whose figures it reads when the market's own candles do not hold them, and whether those reach 30 days back only
        d.set_item("source", needs(x.id).map(|_| x.o.src))?;
        d.set_item("thirty_days", thirty_days(x.id))?;
        d.set_item("mid", x.o.mid)?;
        // the rules that can read it, and the level each starts from when none is given
        let ways = PyDict::new(py);
        for w in rules::ways(x) { if w != Way::Side && w != Way::Busy { ways.set_item(w.key(), rules::level(x, w))?; } }
        d.set_item("levels", ways)?;
        let ps = PyList::empty(py);
        for q in &x.prm {
            let p = PyDict::new(py);
            p.set_item("label", q.label)?;
            match &q.def { PVal::Num(v) => p.set_item("default", *v)?, PVal::Str(s) => p.set_item("default", s.to_lowercase())? }
            if q.choices.is_empty() { p.set_item("min", q.min)?; p.set_item("max", q.max)?; } else { p.set_item("choices", q.choices.iter().map(|c| c.to_lowercase()).collect::<Vec<_>>())?; }
            ps.append(p)?;
        }
        d.set_item("params", ps)?;
        out.append(d)?;
    }
    Ok(out.unbind())
}

#[pymodule]
fn _core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Session>()?;
    m.add_class::<Series>()?;
    m.add_class::<Lines>()?;
    m.add_class::<Bar>()?;
    m.add_class::<maker::Book>()?;
    m.add_class::<maker::Quote>()?;
    m.add_class::<maker::Quoting>()?;
    m.add_function(wrap_pyfunction!(indicators, m)?)?;
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    Ok(())
}
