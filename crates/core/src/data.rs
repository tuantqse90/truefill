//! Bars and the extra series that travel with them (funding, open interest, …).

use std::collections::BTreeMap;

use crate::series::{nul, S};

/// One market on one timeframe. All series have `n` values; a missing value is NaN.
#[derive(Clone, Debug, Default)]
pub struct Data {
    pub n: usize,
    /// Bar open time, milliseconds since 1970 UTC.
    pub t: Vec<i64>,
    pub o: S,
    pub h: S,
    pub l: S,
    pub c: S,
    /// Volume in coins.
    pub v: S,
    /// Extra series by key: `f` funding in percent, `f2` the other venue's funding, `c2` the other venue's close,
    /// `oi` open interest, `ls` accounts long in percent, `top` top traders long, `buy` / `sell` taker volume,
    /// `pr` premium in percent.
    pub x: BTreeMap<String, S>,
    /// True when the series is one line (an indicator stacked on another), not candles.
    pub line: bool,
}

impl Data {
    pub fn new(t: Vec<i64>, o: S, h: S, l: S, c: S, v: S) -> Self {
        let n = t.len();
        Data { n, t, o, h, l, c, v, x: BTreeMap::new(), line: false }
    }
    /// Bars from rows of `[time, open, high, low, close]`, volume given apart (or missing).
    pub fn from_rows(rows: &[[f64; 5]], v: Option<S>) -> Self {
        let n = rows.len();
        let g = |k: usize| -> S { rows.iter().map(|r| r[k]).collect() };
        Data { n, t: rows.iter().map(|r| r[0] as i64).collect(), o: g(1), h: g(2), l: g(3), c: g(4), v: v.unwrap_or_else(|| nul(n)), x: BTreeMap::new(), line: false }
    }
    pub fn with(mut self, key: &str, s: S) -> Self {
        self.x.insert(key.to_string(), s);
        self
    }
    /// An extra series, or all NaN when the venue does not publish it.
    pub fn ext(&self, key: &str) -> S {
        self.x.get(key).cloned().unwrap_or_else(|| nul(self.n))
    }
    pub fn has(&self, key: &str) -> bool {
        self.x.get(key).map(|s| s.iter().any(|x| !x.is_nan())).unwrap_or(false)
    }
    /// The same bars seen through one series: used to compute an indicator on another indicator's line.
    pub fn of_line(&self, y: &[f64]) -> Data {
        let mut s = y.to_vec();
        s.resize(self.n, f64::NAN);
        Data { n: self.n, t: self.t.clone(), o: s.clone(), h: s.clone(), l: s.clone(), c: s, v: self.v.clone(), x: self.x.clone(), line: true }
    }
    /// The first `n` bars (what a bot sees when bar `n - 1` has just closed).
    pub fn head(&self, n: usize) -> Data {
        let n = n.min(self.n);
        let cut = |s: &S| s[..n.min(s.len())].to_vec();
        Data { n, t: self.t[..n].to_vec(), o: cut(&self.o), h: cut(&self.h), l: cut(&self.l), c: cut(&self.c), v: cut(&self.v),
            x: self.x.iter().map(|(k, s)| (k.clone(), cut(s))).collect(), line: self.line }
    }
    /// Milliseconds between two bars (0 when there are fewer than two): the shortest time between any two of them. The
    /// first two may have a hole between them (a coin nobody traded in its second hour), and 1h candles were read as 6h.
    pub fn step_ms(&self) -> i64 {
        self.t.windows(2).map(|w| w[1] - w[0]).filter(|x| *x > 0).min().unwrap_or(0)
    }
    /// How many bars `hours` hours are on this timeframe: 24 on 1h, 6 on 4h, 96 on 15m. At least one bar; the
    /// hours themselves when the timeframe is not known. A value an indicator calls "Hours" goes through here,
    /// so it means hours on every timeframe.
    pub fn bars_in(&self, hours: usize) -> usize {
        let s = self.step_ms();
        if s <= 0 { return hours.max(1); }
        ((hours as f64 * 3_600_000.0 / s as f64).round() as usize).max(1)
    }
    /// Bars in a year: 8,760 on 1h. What turns a rate per bar into a yearly one.
    pub fn bars_a_year(&self) -> f64 {
        let s = self.step_ms();
        if s <= 0 { 8760.0 } else { 8760.0 * 3_600_000.0 / s as f64 }
    }
}
