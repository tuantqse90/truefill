//! What an indicator draws. The UI knows these shapes and nothing about any formula.
//!
//! Colours are short codes, resolved by the theme: `u` up, `d` down, `y` the accent, `i` ink, `m` mid, `l` low,
//! `v` violet, `t` teal, `ud` up above the base and down below it, or a `#rrggbb` value.

use serde::Serialize;

use crate::series::S;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Plot {
    /// `l` line, `h` histogram, `a` area, `f` fill between two lines, `d` dots, `m` markers, `b` boxes,
    /// `s` segments, `z` levels, `c` candles, `p` volume profile.
    /// `x` is a series carried for the vote or a bot (squeeze on / off) and never drawn.
    pub k: char,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y: Option<S>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub a: Option<S>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub b: Option<S>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub o: Option<S>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub h: Option<S>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub l: Option<S>,
    /// Candle closes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cl: Option<S>,
    /// One colour for the whole plot.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub col: Option<String>,
    /// One colour code per bar (a space where the bar has none).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cb: Option<String>,
    /// Line width.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub w: Option<f64>,
    /// Step line: flat over each bar.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub st: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub dash: bool,
    /// Opacity of a fill or of histogram bars.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub al: Option<f64>,
    /// Dot radius.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub r: Option<f64>,
    /// The value histogram bars and areas grow from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base: Option<f64>,
    /// Area filled down to the bottom of the pane instead of to the base.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub lo: bool,
    /// Markers: bar, price, 1 below the bar pointing up / -1 above pointing down.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub m: Vec<(usize, f64, i8)>,
    /// Boxes: first bar, last bar (they may sit half a bar outside the bars they cover), low, high, colour, label.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bx: Vec<(f64, f64, f64, f64, String, String)>,
    /// Segments: bar, price, bar, price, colour, width.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sg: Vec<(f64, f64, f64, f64, String, f64)>,
    /// Levels: price, colour, label, first bar.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub zs: Vec<(f64, String, String, usize)>,
    /// Volume profile rows: (bought, sold) per price row, lowest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub q: Vec<(f64, f64)>,
    /// Volume profile: lowest price, row height, first and last row of the value area.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prof: Option<(f64, f64, usize, usize)>,
    /// The line is drawn back in time: its value at a bar comes from bars after it (Ichimoku's lagging line).
    /// The chart draws it; a bot is never handed it (`Run::lines`).
    #[serde(skip)]
    pub back: bool,
}

impl Plot {
    fn of(k: char) -> Plot { Plot { k, ..Default::default() } }
    /// The plot's main series (`y`, or the close of candles).
    pub fn y(&self) -> &[f64] {
        self.y.as_deref().or(self.cl.as_deref()).unwrap_or(&[])
    }
    /// Value of the main series at bar `i`, NaN outside it.
    pub fn at(&self, i: usize) -> f64 { self.y().get(i).copied().unwrap_or(f64::NAN) }
    /// The colour code at bar `i` of a plot coloured per bar.
    pub fn col_at(&self, i: usize) -> char {
        self.cb.as_ref().and_then(|s| s.as_bytes().get(i)).map(|b| *b as char).unwrap_or(' ')
    }
    pub fn c(mut self, c: &str) -> Plot { self.col = Some(c.to_string()); self.cb = None; self }
    /// Colour per bar: `f(i)` returns the code.
    pub fn cf(mut self, n: usize, f: impl Fn(usize) -> char) -> Plot {
        self.cb = Some((0..n).map(|i| f(i)).collect());
        self.col = None;
        self
    }
    pub fn w(mut self, w: f64) -> Plot { self.w = Some(w); self }
    pub fn step(mut self) -> Plot { self.st = true; self }
    /// Drawn back in time from later bars: for the chart only.
    pub fn back(mut self) -> Plot { self.back = true; self }
    pub fn dashed(mut self) -> Plot { self.dash = true; self }
    pub fn alpha(mut self, a: f64) -> Plot { self.al = Some(a); self }
    pub fn radius(mut self, r: f64) -> Plot { self.r = Some(r); self }
    pub fn base(mut self, b: f64) -> Plot { self.base = Some(b); self }
    pub fn to_bottom(mut self) -> Plot { self.lo = true; self }
}

/// Line. Default: the accent colour, 1.8 wide.
pub fn ln(y: S) -> Plot { Plot { y: Some(y), col: Some("y".into()), w: Some(1.8), ..Plot::of('l') } }
/// Line with a colour and a width.
pub fn lnc(y: S, c: &str, w: f64) -> Plot { ln(y).c(c).w(w) }
/// Histogram. Default colour `ud`.
pub fn hs(y: S) -> Plot { Plot { y: Some(y), col: Some("ud".into()), ..Plot::of('h') } }
/// Area. Default colour `u`.
pub fn ar(y: S) -> Plot { Plot { y: Some(y), col: Some("u".into()), ..Plot::of('a') } }
/// Fill between two lines. Default colour `u`.
pub fn fl(a: S, b: S) -> Plot { Plot { a: Some(a), b: Some(b), col: Some("u".into()), ..Plot::of('f') } }
/// Dots. Default colour the accent.
pub fn dt(y: S) -> Plot { Plot { y: Some(y), col: Some("y".into()), ..Plot::of('d') } }
pub fn mks(m: Vec<(usize, f64, i8)>) -> Plot { Plot { m, ..Plot::of('m') } }
pub fn bxs(bx: Vec<(f64, f64, f64, f64, String, String)>) -> Plot { Plot { bx, ..Plot::of('b') } }
pub fn sgs(sg: Vec<(f64, f64, f64, f64, String, f64)>) -> Plot { Plot { sg, ..Plot::of('s') } }
pub fn hz(zs: Vec<(f64, String, String, usize)>) -> Plot { Plot { zs, ..Plot::of('z') } }
/// Candles coloured per bar.
pub fn cds(o: S, h: S, l: S, c: S, col: impl Fn(usize) -> char) -> Plot {
    let n = c.len();
    Plot { o: Some(o), h: Some(h), l: Some(l), cl: Some(c), cb: Some((0..n).map(|i| col(i)).collect()), ..Plot::of('c') }
}
/// Colour per bar for histograms: up when the value is at or above zero.
pub fn ud(y: &[f64]) -> impl Fn(usize) -> char + '_ { move |i| if y[i] >= 0.0 { 'u' } else { 'd' } }
/// Colour per bar: up when the value did not fall from the bar before (the first bar compares with zero).
pub fn grow(y: &[f64]) -> impl Fn(usize) -> char + '_ {
    move |i| if y[i] >= (if i > 0 { y[i - 1] } else { 0.0 }) { 'u' } else { 'd' }
}
