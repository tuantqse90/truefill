//! Rules: an indicator read as a vote on every bar, and bots that trade when their rules agree.
//! The Rust form of the design's `rules.js` and `combo.js`.

use serde::Serialize;

use crate::engine::{self, Act, Cfg, Market, Report, Size};
use crate::ind::{num, registry, Ind, PVal, Params};
use crate::Data;

/// How a rule reads its indicator.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Way {
    /// The indicator's own direction.
    Side,
    /// Above a level is up; below the mirrored level is down.
    Over,
    /// Below a level is up (buy the fall); above the mirrored level is down.
    Dip,
    /// A filter: lets both sides through while the value is above the level.
    Gate,
    /// A filter: lets both sides through while the value is below the level.
    Cap,
    /// A filter: volume above `level` times its own average.
    Busy,
}

impl Way {
    pub fn parse(s: &str) -> Option<Way> {
        Some(match s { "side" => Way::Side, "over" => Way::Over, "dip" => Way::Dip, "gate" => Way::Gate, "cap" => Way::Cap, "busy" => Way::Busy, _ => return None })
    }
    pub fn key(self) -> &'static str {
        match self { Way::Side => "side", Way::Over => "over", Way::Dip => "dip", Way::Gate => "gate", Way::Cap => "cap", Way::Busy => "busy" }
    }
    /// The word on the screen.
    pub fn name(self) -> &'static str {
        match self { Way::Side => "Its direction", Way::Over => "Above", Way::Dip => "Below", Way::Gate => "At least", Way::Cap => "At most", Way::Busy => "Busier than usual" }
    }
    pub fn role(self) -> &'static str {
        match self { Way::Side | Way::Over => "Direction", Way::Dip => "Timing", _ => "Filter" }
    }
    /// A filter never picks a side.
    pub fn gate(self) -> bool { matches!(self, Way::Gate | Way::Cap | Way::Busy) }
}

#[derive(Clone, Debug)]
pub struct Rule {
    pub id: String,
    pub way: Way,
    pub lv: f64,
    pub p: Params,
}

/// The bars `busy(1.5)` averages.
const BUSY_BARS: f64 = 20.0;
const GATES: &[&str] = &["adx", "adxw", "chop", "vhf", "natr", "bbw", "hv", "atr"];

fn lv_of(id: &str) -> Option<f64> {
    Some(match id { "adx" | "adxw" => 25.0, "chop" => 50.0, "natr" => 1.2, "bbw" => 4.0, "hv" => 60.0, "rsi" | "mfi" | "stoch" => 50.0, "cci" => 0.0, "fyr" => -5.0, "bbp" => 0.05, "cmf" => 0.1, "wpr" => -50.0, "volu" => 1.5, _ => return None })
}
fn dip_of(id: &str) -> Option<f64> {
    Some(match id { "rsi" => 40.0, "mfi" => 30.0, "stoch" => 20.0, "cci" => -100.0, "wpr" => -80.0, "bbp" => 0.05, "fyr" => -5.0, "dem" => 0.3, "srsi" => 20.0, _ => return None })
}
/// The middle a rule mirrors its level around. Yearly funding has no middle of its own; rules use zero.
fn mid_of(x: &Ind) -> Option<f64> { if x.id == "fyr" { Some(0.0) } else { x.o.mid } }

/// The ways an indicator can be read.
pub fn ways(x: &Ind) -> Vec<Way> {
    if x.id == "volu" { vec![Way::Busy] }
    else if GATES.contains(&x.id) { vec![Way::Gate, Way::Cap] }
    else if x.o.own && (mid_of(x).is_some() || (x.o.rg.is_some() && !x.o.lv.is_empty())) { vec![Way::Side, Way::Over, Way::Dip] }
    else { vec![Way::Side] }
}
/// The level a new rule starts with.
pub fn level(x: &Ind, w: Way) -> f64 {
    let v = match w {
        Way::Dip => dip_of(x.id).or_else(|| lv_of(x.id)),
        Way::Cap if x.id == "adx" => Some(20.0),
        _ => lv_of(x.id),
    };
    v.or_else(|| mid_of(x)).unwrap_or(0.0)
}

impl Rule {
    /// A rule with the defaults of the design: the first way the indicator allows, its usual level.
    pub fn new(id: &str, way: Option<Way>, lv: Option<f64>, p: Option<&Params>) -> Option<Rule> {
        let x = registry().get(id)?;
        let way = way.unwrap_or_else(|| ways(x)[0]);
        Some(Rule { id: id.to_string(), way, lv: lv.unwrap_or_else(|| level(x, way)), p: x.defs(p) })
    }
    /// "Busier than usual" against the average of `bars` (the volume's own number).
    pub fn busy(times: f64, bars: Option<f64>) -> Option<Rule> {
        let p = bars.map(|n| Params(std::collections::BTreeMap::from([("n".to_string(), PVal::Num(n))])));
        Rule::new("volu", Some(Way::Busy), Some(times), p.as_ref())
    }
    fn bars(&self) -> Option<f64> { match self.p.0.get("n") { Some(PVal::Num(n)) => Some(*n), _ => None } }
    pub fn ind(&self) -> &'static Ind { registry().get(&self.id).expect("rule names a known indicator") }
    /// "RSI 14 above 50".
    pub fn say(&self) -> String {
        let x = self.ind();
        let mut n = x.label(&self.p);
        // `read` takes the first plot. For Percent price that is the histogram, not the line its value is
        if self.id == "ppo" && self.way != Way::Side { n.push_str(" minus its signal"); }
        match self.way {
            Way::Side => n,
            Way::Busy => format!("Volume {}x usual", num4(self.lv)),
            w => format!("{} {} {}{}", n, match w { Way::Over => "above", Way::Dip => "below", Way::Gate => "at least", _ => "at most" }, num4(self.lv), x.o.u),
        }
    }
    /// The same rule in Python: `above(rsi(14), 50)`.
    pub fn py(&self) -> String {
        let c = self.ind().code(&self.p);
        match self.way {
            Way::Side => format!("direction({c})"),
            // the average is written when it is not the usual one: without it the bot would trade on other bars than were tested
            Way::Busy => match self.bars() { Some(n) if n != BUSY_BARS => format!("busy({}, {})", num4(self.lv), num4(n)), _ => format!("busy({})", num4(self.lv)) },
            w => format!("{}({c}, {})", match w { Way::Over => "above", Way::Dip => "below", Way::Gate => "at_least", _ => "at_most" }, num4(self.lv)),
        }
    }
    /// The rule's vote on every bar: 1 up, -1 down, 0 nothing, 2 "a filter that lets both sides through".
    pub fn read(&self, d: &Data) -> Vec<i8> {
        let x = self.ind();
        let r = x.run(d, Some(&self.p));
        if self.way == Way::Side { return r.vote(d).unwrap_or_else(|| vec![0; d.n]); }
        let mut o = vec![0i8; d.n];
        let Some(e0) = r.e.first() else { return o; };
        let lv = self.lv;
        let mid = mid_of(x).unwrap_or(f64::NAN);
        for i in 0..d.n {
            let v = e0.at(i);
            if v.is_nan() { continue; }
            o[i] = match self.way {
                Way::Gate => if v > lv { 2 } else { 0 },
                Way::Cap => if v < lv { 2 } else { 0 },
                Way::Busy => if v > lv * r.e.get(1).map(|e| e.at(i)).unwrap_or(f64::NAN) { 2 } else { 0 },
                w => {
                    let s = if w == Way::Dip { -1.0 } else { 1.0 };
                    let k = if s > 0.0 { v > lv } else { v < lv };
                    let m = 2.0 * mid - lv;
                    let q = if s > 0.0 { v < m } else { v > m };
                    if k { 1 } else if q { -1 } else { 0 }
                }
            };
        }
        o
    }
}

/// Four significant digits, the way JavaScript prints them.
pub fn num4(v: f64) -> String {
    if v == 0.0 || !v.is_finite() { return num(v); }
    let e = v.abs().log10().floor() as i32;
    let k = 10f64.powi(3 - e);
    let r = (v * k).round() / k;
    // strip float noise by printing with enough decimals for four digits
    let d = (3 - e).max(0) as usize;
    let s = format!("{:.*}", d, r);
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    if s == "-0" { "0".into() } else { s }
}

/// Every rule that points somewhere points the same way, and every filter passes.
pub fn agree(votes: &[Vec<i8>], n: usize) -> Vec<i8> {
    let mut o = vec![0i8; n];
    for i in 0..n {
        let mut s = 2i8;
        for v in votes {
            let a = v[i];
            if a == 2 { continue; }
            if a == 0 { s = 0; break; }
            if s == 2 { s = a; } else if s != a { s = 0; break; }
        }
        o[i] = if s == 2 { 0 } else { s };
    }
    o
}

/// At least `need` of the rules that pick a side pick the same one (and more than the other side); filters must pass.
pub fn most(votes: &[Vec<i8>], gate: &[bool], n: usize, need: usize) -> Vec<i8> {
    let mut o = vec![0i8; n];
    for i in 0..n {
        let (mut u, mut w, mut pass) = (0usize, 0usize, true);
        for (k, v) in votes.iter().enumerate() {
            let a = v[i];
            if gate[k] { if a == 0 { pass = false; break; } }
            else if a > 0 { u += 1; } else if a < 0 { w += 1; }
        }
        o[i] = if !pass { 0 } else if u >= need && u > w { 1 } else if w >= need && w > u { -1 } else { 0 };
    }
    o
}

/// "All" or "Most" of the rules, as the Combine screen joins them.
pub fn join(votes: &[Vec<i8>], gate: &[bool], n: usize, all: bool) -> Vec<i8> {
    let p = gate.iter().filter(|g| !**g).count();
    if p == 0 { return vec![0; n]; }
    most(votes, gate, n, if all { p } else { p / 2 + 1 })
}

/// Share of bars (after the warm-up) where two votes both point somewhere and point the same way.
pub fn same(a: &[i8], b: &[i8]) -> f64 {
    let (mut k, mut n) = (0usize, 0usize);
    for i in 300..a.len().min(b.len()) {
        if a[i] != 0 && b[i] != 0 { n += 1; if a[i] == b[i] { k += 1; } }
    }
    if n > 0 { k as f64 / n as f64 } else { 0.0 }
}

#[derive(Clone, Copy, Debug)]
pub struct TradeCfg {
    pub stop: Option<f64>,
    pub take: Option<f64>,
    /// Also close when the rules stop agreeing with the position.
    pub exit: bool,
}

/// A bot made of a signal: enter when the signal turns to a side, with the same money rules as any test.
pub fn trade(m: Market, sig: &[i8], q: TradeCfg, i0: usize, i1: usize) -> Report {
    engine::run(m, Cfg::default(), i0, i1, |i, sim| {
        let s = if i >= 1 { sig[i - 1] } else { 0 };
        let before = if i >= 2 { sig[i - 2] } else { 0 };
        let pos = sim.position();
        if q.exit && pos != 0 && s != pos { sim.place(Act::Close { why: "Rules".into() }); }
        if s != 0 && s != before && s != pos { sim.place(Act::Open { side: s, size: Size::Share(1.0), stop: q.stop, take: q.take }); }
    })
}

/// The twelve ready-made sets of the Combine screen: name, rules as (id, way, level, parameters), one sentence.
pub fn ready_made() -> Vec<(&'static str, Vec<Rule>, &'static str)> {
    let r = |id: &str, way: Option<Way>, lv: Option<f64>| Rule::new(id, way, lv, None).expect("ready-made rule");
    let s = |id: &str| r(id, None, None);
    vec![
        ("Trend with money behind it", vec![s("cross"), s("obv")], "Two averages pick the side. On balance volume has to agree."),
        ("Donchian and heavy volume", vec![s("donch"), r("volu", Some(Way::Busy), Some(1.5))], "Price is in the upper or lower half of its range while volume is 1.5 times normal."),
        ("Trailing stop in a trend", vec![s("chand"), s("cross")], "The stop and the slow trend point the same way."),
        ("Two kinds of momentum", vec![s("tsi"), s("cross")], "A quick measure and a slow one say the same."),
        ("Stretched twice", vec![r("bbp", Some(Way::Dip), Some(0.05)), r("rsi", Some(Way::Dip), Some(30.0))], "At the edge of the Bollinger band and RSI is stretched too. Buys the fall, sells the rise."),
        ("Supertrend, confirmed", vec![s("super"), r("rsi", Some(Way::Over), Some(50.0)), r("volu", Some(Way::Busy), Some(1.5))], "Trend, momentum and volume together."),
        ("Buy the dip in a trend", vec![s("cross"), r("rsi", Some(Way::Dip), Some(40.0))], "The trend is up and RSI has cooled off, or the other way round."),
        ("Bill Williams pair", vec![s("alli"), s("ao")], "Alligator is open and Awesome agrees."),
        ("Triple screen", vec![s("macd"), r("stoch", Some(Way::Dip), Some(20.0)), Rule::new("ema", Some(Way::Side), Some(0.0), Some(&Params::default().set("n", 200.0))).expect("ema rule")], "Long trend, then momentum, then a dip."),
        ("Trend, only when strong", vec![s("cross"), r("adx", Some(Way::Gate), Some(25.0))], "The filter every course teaches."),
        ("Cloud and strength", vec![s("ichi"), r("adx", Some(Way::Gate), Some(25.0))], "Ichimoku picks the side, ADX has to be high."),
        ("MACD and RSI", vec![s("macd"), r("rsi", Some(Way::Over), Some(50.0))], "The first pair most people try."),
    ]
}

/// The sixteen direction rules of the pair table.
pub fn pair_rules() -> Vec<Rule> {
    ["cross", "ema", "super", "chand", "ichi", "psar", "alli", "donch", "bb", "macd", "rsi", "tsi", "ao", "obv", "cmf", "vwap"].iter().map(|id| {
        let p = if *id == "ema" { Some(Params::default().set("n", 200.0)) } else { None };
        Rule::new(id, Some(Way::Side), None, p.as_ref()).expect("pair rule")
    }).collect()
}
