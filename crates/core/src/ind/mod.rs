//! The indicator registry: one entry per indicator, one way to run, value and vote them.
//!
//! Each group file (`avg.rs`, `trend.rs`, …) adds its entries in `register`. An entry is the Rust form of one
//! `A(...)` line of the design's `ind.js`; `tests/golden_ind.rs` compares every plot with that reference.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use serde::Serialize;

use crate::data::Data;
use crate::plot::Plot;
use crate::series::sign;

mod avg;
mod flow;
mod lvl;
mod mom;
mod perp;
mod trend;
mod vol;

/// A parameter value: a number, or one of a list of choices.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum PVal {
    Num(f64),
    Str(String),
}

/// One parameter of an indicator, as the settings sheet shows it.
#[derive(Clone, Debug, Serialize)]
pub struct PSpec {
    pub key: &'static str,
    pub label: &'static str,
    pub def: PVal,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    /// Not empty when the parameter is a choice.
    pub choices: Vec<&'static str>,
}

/// `N()` of the reference: "Bars", 2 to 200, step 1, key `n`.
pub fn pn(v: f64) -> PSpec { pf("n", "Bars", v, 2.0, 200.0, 1.0) }
/// A numeric parameter: key, label, default, min, max, step.
pub fn pf(key: &'static str, label: &'static str, v: f64, min: f64, max: f64, step: f64) -> PSpec {
    PSpec { key, label, def: PVal::Num(v), min, max, step, choices: vec![] }
}
/// A choice parameter: key, label, default, choices.
pub fn pc(key: &'static str, label: &'static str, v: &'static str, choices: &[&'static str]) -> PSpec {
    PSpec { key, label, def: PVal::Str(v.to_string()), min: 0.0, max: 0.0, step: 0.0, choices: choices.to_vec() }
}

/// The values an indicator runs with.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Params(pub BTreeMap<String, PVal>);

impl Params {
    /// A number (NaN when the key is missing or a choice).
    pub fn f(&self, key: &str) -> f64 {
        match self.0.get(key) { Some(PVal::Num(v)) => *v, _ => f64::NAN }
    }
    /// A number as a count of bars.
    pub fn u(&self, key: &str) -> usize {
        let v = self.f(key);
        if v.is_nan() || v < 0.0 { 0 } else { v as usize }
    }
    /// A choice.
    pub fn s(&self, key: &str) -> &str {
        match self.0.get(key) { Some(PVal::Str(v)) => v.as_str(), _ => "" }
    }
    pub fn set(mut self, key: &str, v: f64) -> Self { self.0.insert(key.to_string(), PVal::Num(v)); self }
    pub fn set_s(mut self, key: &str, v: &str) -> Self { self.0.insert(key.to_string(), PVal::Str(v.to_string())); self }
}

pub type RunFn = Arc<dyn Fn(&Data, &Params) -> Vec<Plot> + Send + Sync>;
pub type AtFn = Arc<dyn Fn(&Data, &[Plot], usize) -> f64 + Send + Sync>;
pub type EdgeFn = Arc<dyn Fn(&Data, &[Plot], usize) -> (f64, f64) + Send + Sync>;
pub type AllFn = Arc<dyn Fn(&Data, &[Plot]) -> Vec<f64> + Send + Sync>;

/// Which way an indicator points on a bar.
#[derive(Clone)]
pub enum Vote {
    /// Its own pane: above or below its middle. On price: the close above or below its first line.
    Default,
    /// It has no direction (volatility, volume, …).
    Never,
    /// A rule per bar: positive up, negative down, zero or NaN nothing.
    At(AtFn),
    /// A rule for all bars at once (when it needs a series of its own).
    All(AllFn),
}

/// Where price crosses an indicator drawn on it ("Tell me when").
#[derive(Clone)]
pub enum By {
    /// The close crosses the line it shows.
    Line,
    /// It has a top and a bottom (bands, a channel, a cloud, yesterday's range): the two lines at bar `i`, in either
    /// order. The close crosses above it at the higher one and below it at the lower one.
    Edge(EdgeFn),
    /// A stop that jumps to the other side of price once price is through it: the bar that turns it.
    Turn,
}

/// Options of an entry (the last argument of `A(...)` in the reference).
#[derive(Clone)]
pub struct Opts {
    /// Drawn in its own pane under the price.
    pub own: bool,
    /// Fixed range of the pane.
    pub rg: Option<(f64, f64)>,
    /// Levels drawn across the pane.
    pub lv: Vec<f64>,
    /// The middle a default vote compares with.
    pub mid: Option<f64>,
    /// Unit shown after the value.
    pub u: &'static str,
    /// Bars drawn past the last one (lines shifted forward).
    pub fut: usize,
    /// Where the data comes from, when it is not candles.
    pub src: &'static str,
    pub vt: Vote,
    /// The figure shown for bar `i`; default: the first plot with a series.
    pub val: Option<AtFn>,
    /// What price crosses, for one drawn on price.
    pub by: By,
}

impl Default for Opts {
    fn default() -> Self {
        Opts { own: false, rg: None, lv: vec![], mid: None, u: "", fut: 0, src: "", vt: Vote::Default, val: None, by: By::Line }
    }
}

impl Opts {
    pub fn new() -> Self { Self::default() }
    pub fn own(mut self) -> Self { self.own = true; self }
    pub fn rg(mut self, a: f64, b: f64) -> Self { self.rg = Some((a, b)); self }
    pub fn lv(mut self, v: &[f64]) -> Self { self.lv = v.to_vec(); self }
    pub fn mid(mut self, m: f64) -> Self { self.mid = Some(m); self }
    pub fn u(mut self, u: &'static str) -> Self { self.u = u; self }
    pub fn fut(mut self, n: usize) -> Self { self.fut = n; self }
    pub fn src(mut self, s: &'static str) -> Self { self.src = s; self }
    /// `vt: 0` of the reference.
    pub fn no_vote(mut self) -> Self { self.vt = Vote::Never; self }
    pub fn vt(mut self, f: impl Fn(&Data, &[Plot], usize) -> f64 + Send + Sync + 'static) -> Self { self.vt = Vote::At(Arc::new(f)); self }
    pub fn vt_all(mut self, f: impl Fn(&Data, &[Plot]) -> Vec<f64> + Send + Sync + 'static) -> Self { self.vt = Vote::All(Arc::new(f)); self }
    pub fn edge(mut self, f: impl Fn(&Data, &[Plot], usize) -> (f64, f64) + Send + Sync + 'static) -> Self { self.by = By::Edge(Arc::new(f)); self }
    pub fn turns(mut self) -> Self { self.by = By::Turn; self }
    pub fn val(mut self, f: impl Fn(&Data, &[Plot], usize) -> f64 + Send + Sync + 'static) -> Self { self.val = Some(Arc::new(f)); self }
}

#[derive(Clone)]
pub struct Ind {
    /// Group: `avg`, `trend`, `mom`, `vol`, `flow`, `lvl`, `perp`, `book`, or `mt5` for the one entry only MT5 names.
    pub cat: &'static str,
    pub id: &'static str,
    pub name: &'static str,
    /// The function's name in the Python library.
    pub py: &'static str,
    pub prm: Vec<PSpec>,
    pub f: RunFn,
    /// One sentence for the library.
    pub w: &'static str,
    pub o: Opts,
}

/// Indicators that read bars after the one they draw on, or redraw old bars: never in a bot, never in a vote.
/// The anchored VWAP is one of them: its anchor is counted back from the newest bar, so it moves with every bar.
pub const LOOKAHEAD: &[&str] = &["frac", "zz", "fib", "vp", "sr", "regch", "avwap"];

/// Boxes, marks and levels: the one figure the chart shows for them is read off the newest bar, whatever bar is
/// asked. A bot is handed no figure for them (`Run::seen`); their direction is worked out bar by bar and holds.
pub const END_FIGURE: &[&str] = &["sess", "fvg", "cdl", "round"];

/// The series an indicator reads that a market's own candles and funding do not hold: a figure of another venue
/// (`truefill-data`, `figures.rs`). `None` for every other one.
pub fn needs(id: &str) -> Option<&'static str> {
    Some(match id {
        "oi" | "oic" | "oip" => "oi",
        "ls" => "ls",
        "top" => "top",
        "taker" | "delta" | "cvd" => "buy",
        "prem" => "pr",
        "fgap" => "f2",
        "vgap" => "c2",
        _ => return None,
    })
}

/// Whether that figure is one Binance keeps for the last 30 days only.
pub fn thirty_days(id: &str) -> bool { matches!(needs(id), Some("oi" | "ls" | "top")) }

/// Why a paper bot does not get them: a rule that decides at the close of a bar can not wait for a figure that comes minutes
/// later, or with the next update.
pub const NOT_LIVE: &str = "reads figures that come when the market is updated, not with every bar";

/// The 38 indicators built into MetaTrader 5.
pub const MT5: &[&str] = &["ama", "adx", "adxw", "bb", "dema", "env", "frama", "ichi", "ma", "psar", "std", "tema", "vidya", "atr", "bears", "bulls",
    "cho", "cci", "dem", "force", "macd", "mom", "osma", "rsi", "rvi", "stoch", "trix", "wpr", "ad", "mfi", "obv", "volu", "ac", "alli", "ao", "frac", "gator", "bwm"];

#[derive(Default)]
pub struct Registry {
    pub list: Vec<Ind>,
    by: BTreeMap<&'static str, usize>,
}

impl Registry {
    /// `A(cat, id, name, py, prm, fn, w, o)` of the reference.
    #[allow(clippy::too_many_arguments)]
    pub fn add(&mut self, cat: &'static str, id: &'static str, name: &'static str, py: &'static str, prm: Vec<PSpec>,
        f: impl Fn(&Data, &Params) -> Vec<Plot> + Send + Sync + 'static, w: &'static str, o: Opts) {
        self.by.insert(id, self.list.len());
        self.list.push(Ind { cat, id, name, py, prm, f: Arc::new(f), w, o });
    }
    pub fn get(&self, id: &str) -> Option<&Ind> { self.by.get(id).map(|i| &self.list[*i]) }
    pub fn by_py(&self, py: &str) -> Option<&Ind> { self.list.iter().find(|x| x.py == py) }
}

/// Every indicator, in the order of the library.
pub fn registry() -> &'static Registry {
    static R: OnceLock<Registry> = OnceLock::new();
    R.get_or_init(|| {
        let mut r = Registry::default();
        avg::register(&mut r);
        trend::register(&mut r);
        mom::register(&mut r);
        vol::register(&mut r);
        flow::register(&mut r);
        lvl::register(&mut r);
        perp::register(&mut r);
        r
    })
}

/// The result of running one indicator.
pub struct Run<'a> {
    pub x: &'a Ind,
    pub p: Params,
    pub e: Vec<Plot>,
}

impl Ind {
    /// Defaults, with `p` on top.
    pub fn defs(&self, p: Option<&Params>) -> Params {
        let mut o = BTreeMap::new();
        for q in &self.prm {
            let v = p.and_then(|p| p.0.get(q.key)).cloned().unwrap_or_else(|| q.def.clone());
            o.insert(q.key.to_string(), v);
        }
        Params(o)
    }
    pub fn run(&self, d: &Data, p: Option<&Params>) -> Run<'_> {
        let q = self.defs(p);
        let e = (self.f)(d, &q);
        Run { x: self, p: q, e }
    }
    pub fn lookahead(&self) -> bool { LOOKAHEAD.contains(&self.id) }
    /// "RSI 14": the name and its numeric parameters.
    pub fn label(&self, p: &Params) -> String {
        let a: Vec<String> = self.prm.iter().filter(|q| q.choices.is_empty()).map(|q| num(p.f(q.key))).collect();
        if a.is_empty() { self.name.to_string() } else { format!("{} {}", self.name, a.join(", ")) }
    }
    /// The call in Python: `macd(12, 26, 9, "simple")`.
    pub fn code(&self, p: &Params) -> String {
        let a: Vec<String> = self.prm.iter().map(|q| match p.0.get(q.key) {
            Some(PVal::Str(s)) => format!("\"{}\"", s.to_lowercase()),
            Some(PVal::Num(v)) => num(*v),
            None => String::new(),
        }).collect();
        format!("{}({})", self.py, a.join(", "))
    }
}

impl Run<'_> {
    /// The series a bot reads, in the order they are drawn: every plot that carries one, but not a line drawn
    /// back in time from later bars. `crates/core/tests/no_future.rs` holds these, `seen` and the direction to
    /// one rule: nothing a bot reads at a bar changes when later bars arrive.
    pub fn lines(&self) -> Vec<&[f64]> {
        self.e.iter().filter(|e| (e.y.is_some() || e.cl.is_some()) && !e.back).map(|e| e.y()).collect()
    }
    /// The figure a bot reads at bar `i`: the chart's figure, or nothing where that figure is read off the
    /// newest bar.
    pub fn seen(&self, d: &Data, i: usize) -> f64 {
        if END_FIGURE.contains(&self.x.id) { f64::NAN } else { self.val(d, i) }
    }
    /// The figure shown for bar `i`.
    pub fn val(&self, d: &Data, i: usize) -> f64 {
        match &self.x.o.val {
            Some(f) => f(d, &self.e, i),
            None => self.e.iter().find(|e| e.y.is_some()).map(|e| e.at(i)).unwrap_or(f64::NAN),
        }
    }
    /// For one drawn on price: how far the close is past it on every bar, on the way up (`dir` 1) or down (-1). Over zero
    /// is above it, under zero below it, NaN where it has no line yet.
    pub fn past(&self, d: &Data, dir: i64) -> Vec<f64> {
        let all = 0..d.n;
        match &self.x.o.by {
            By::Line => all.map(|i| d.c[i] - self.val(d, i)).collect(),
            By::Edge(f) => all.map(|i| { let (a, b) = f(d, &self.e, i); if a.is_nan() || b.is_nan() { f64::NAN } else { d.c[i] - if dir > 0 { a.max(b) } else { a.min(b) } } }).collect(),
            By::Turn => self.vote(d).unwrap_or_default().iter().enumerate().map(|(i, v)| if self.val(d, i).is_nan() { f64::NAN } else { *v as f64 }).collect(),
        }
    }
    /// Which way it points on every bar: 1 up, -1 down, 0 nothing. `None` when it has no direction.
    pub fn vote(&self, d: &Data) -> Option<Vec<i8>> {
        let x = self.x;
        let conv = |q: f64| -> i8 { if q.is_nan() { 0 } else if q > 0.0 { 1 } else if q < 0.0 { -1 } else { 0 } };
        match &x.o.vt {
            Vote::Never => None,
            Vote::At(f) => Some((0..d.n).map(|i| conv(f(d, &self.e, i))).collect()),
            Vote::All(f) => { let v = f(d, &self.e); Some((0..d.n).map(|i| conv(v.get(i).copied().unwrap_or(f64::NAN))).collect()) }
            Vote::Default => {
                let e0 = self.e.first()?;
                if x.o.own {
                    let mid = x.o.mid?;
                    Some((0..d.n).map(|i| conv(sign(e0.at(i) - mid))).collect())
                } else {
                    Some((0..d.n).map(|i| conv(sign(d.c[i] - e0.at(i)))).collect())
                }
            }
        }
    }
}

/// A number the way JavaScript prints it: no trailing `.0`.
pub fn num(v: f64) -> String {
    if v.is_nan() { return String::new(); }
    if v == v.trunc() && v.abs() < 1e15 { format!("{}", v as i64) } else { format!("{}", v) }
}

fn fixed(v: f64, d: usize) -> String { format!("{:.*}", d, v) }

/// A value for a label: short, with a unit. Empty when there is no number.
pub fn fmt(v: f64, u: &str) -> String {
    if v.is_nan() || !v.is_finite() { return String::new(); }
    let a = v.abs();
    let s = if a >= 1e9 { fixed(v / 1e9, 2) + "B" }
        else if a >= 1e6 { fixed(v / 1e6, 2) + "M" }
        else if a >= 1e4 { fixed(v / 1e3, 1) + "k" }
        else if a >= 1000.0 { fixed(v, 0) }
        else if a >= 100.0 { fixed(v, 1) }
        else if a >= 1.0 { fixed(v, 2) }
        else if a >= 0.01 { fixed(v, 3) }
        else if a < 5e-6 { "0".to_string() }
        else { fixed(v, 5) };
    s + u
}
