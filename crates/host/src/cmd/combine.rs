//! `combine.*`: indicators combined into a signal without code. Rules that must agree, the twelve ready-made
//! sets, the 16 x 16 pair table, the vote of every indicator that has a direction, and indicators stacked on
//! each other. The maths is `truefill_core::rules` and `ind`; this file runs it on a market and shapes the answers.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use truefill_core::engine::{self, Act, Cfg, Market, Report, Size};
use truefill_core::ind::{num, registry, Ind, PVal, Params, Vote};
use truefill_core::rules::{self, Rule, Way};
use truefill_core::{Data, Plot};

use crate::ctx::{bad, failed, missing, Fail, Host, Key, Res};

pub fn call(h: &Arc<Host>, verb: &str, a: &Value) -> Res {
    match verb {
        "options" => Ok(options()),
        "rules" => saved(h, a),
        "save" => save(h, a),
        "run" => run(h, a),
        "bot" => bot(h, a),
        "sets" => sets(h, a),
        "pairs" => pairs(h, a),
        "pair" => pair(h, a),
        "vote" => vote(h, a),
        "alert" => super::tell::alert(h, a),
        "stack" => stack(h, a),
        "stack_sets" => stack_sets(h, a),
        _ => super::unknown("combine", verb),
    }
}

/// A rule bot's stop and take, as shares of the entry price. The design fixes them: "Stop 2%, take 4%".
const STOP: f64 = 0.02;
const TAKE: f64 = 0.04;
/// Bars skipped at the start so every indicator has warmed up.
const WARM: usize = 300;

/// A market ready to trade rules on: the bars, funding, the money rules of the tester and the three stretches.
struct Ctx {
    key: Key,
    d: Arc<Data>,
    fund: Vec<f64>,
    cfg: Cfg,
    i0: usize,
    i1: usize,
    /// First unseen bar (`i1` when nothing is kept unseen).
    split: usize,
    step: i64,
}

impl Ctx {
    fn of(h: &Host, key: Key, d: Arc<Data>) -> Result<Ctx, Fail> {
        let step = super::test::step_of(&key, &d);
        // the bar still running is left out, as in a bot's test: the vote reads it, no result here does
        let i1 = super::test::closed(&d, step);
        if i1 < 60 { return Err(failed(format!("{} {} has too few bars to test rules on. Download more history.", key.symbol, key.tf))); }
        let set = super::app::settings(h);
        // the same range, deposit, fee, leverage and unseen days as a bot's test, so a rule bot tests to the figure shown here
        let i0 = WARM.min(i1 - 2);
        let days = set["unseen_days"].as_f64().unwrap_or(100.0).max(0.0);
        let unseen = ((days * 86_400_000.0) / step as f64).round() as usize;
        let split = if unseen == 0 || i1 - i0 < 40 { i1 } else { i1 - unseen.min((i1 - i0) / 2) };
        let cap = set["cash"].as_f64().unwrap_or(10_000.0);
        let fee = set["fees"][&key.venue].as_f64().unwrap_or(0.00028);
        let lev = super::test::lev_of(&Value::Null, &set)?;
        let fund = d.x.get("f").cloned().unwrap_or_else(|| vec![0.0; d.n]);
        Ok(Ctx { key, d, fund, cfg: Cfg { cap, fee, lev, ..Cfg::default() }, i0, i1, split, step })
    }
    fn open(h: &Host, a: &Value) -> Result<Ctx, Fail> {
        let (key, d) = h.market(a)?;
        Ctx::of(h, key, d)
    }
    /// Trade a signal the way `rules::trade` does (enter when it turns to a side, at the next open), with this
    /// market's deposit and fee.
    fn trade(&self, sig: &[i8], i0: usize, i1: usize) -> Report {
        engine::run(Market::of(&self.d, &self.fund), self.cfg, i0, i1, |i, sim| {
            let s = if i >= 1 { sig[i - 1] } else { 0 };
            let before = if i >= 2 { sig[i - 2] } else { 0 };
            if s != 0 && s != before && s != sim.position() { sim.place(Act::Open { side: s, size: Size::Share(1.0), stop: Some(STOP), take: Some(TAKE) }); }
        })
    }
    fn days(&self, bars: usize) -> f64 { bars as f64 * self.step as f64 / 86_400_000.0 }
    /// What decides every figure here: the bars, the money rules, the split.
    fn stamp(&self) -> String {
        format!("{}:{}:{}:{}:{}:{}:{}:{}:{}", self.key.id(), self.d.n, self.i1, self.d.t.last().copied().unwrap_or(0), self.d.c.last().copied().unwrap_or(0.0), self.cfg.cap, self.cfg.fee, self.cfg.lev, self.split)
    }
    fn frame(&self) -> Value {
        json!({ "market": self.key, "n": self.d.n, "i0": self.i0, "i1": self.i1, "split": self.split, "cap": self.cfg.cap, "step": self.step,
            "days": { "all": self.days(self.i1 - self.i0), "search": self.days(self.split - self.i0), "unseen": self.days(self.i1 - self.split) } })
    }
}

/// Answers that take a moment and change only when the bars do, kept by name.
#[derive(Default)]
struct Kept(Mutex<HashMap<String, (String, Value)>>);

fn kept(h: &Host, name: String, stamp: String, make: impl FnOnce() -> Res) -> Res {
    let k = h.state::<Kept>();
    if let Some((s, v)) = k.0.lock().unwrap().get(&name) { if *s == stamp { return Ok(v.clone()); } }
    let v = make()?;
    k.0.lock().unwrap().insert(name, (stamp, v.clone()));
    Ok(v)
}

fn brief(r: &Report) -> Value { json!({ "net": r.net, "n": r.n, "win": r.win, "dd": r.dd }) }

/// An equity line thinned to every `k`-th bar. Its last value is kept apart and is the account after the closing fee:
/// the bar's own value is before it, and the page said +$1,712 beside an account of $11,716.
fn thin(r: &Report, k: usize) -> Value {
    json!({ "step": k, "n": r.eq.len(), "y": r.eq.iter().step_by(k.max(1)).collect::<Vec<_>>(), "last": if r.eq.is_empty() { None } else { Some(r.cap + r.net) } })
}

/// `x` rounded to `digits` significant digits.
fn prec(x: f64, digits: i32) -> f64 {
    if x == 0.0 || !x.is_finite() { return x; }
    let k = 10f64.powi(digits - 1 - x.abs().log10().floor() as i32);
    (x * k).round() / k
}

// ---- rules as the screen sends them: {id, way?, lv?, p?, on?}

fn find(id: &str) -> Result<&'static Ind, Fail> { registry().get(id).ok_or_else(|| missing(format!("there is no indicator {id}"))) }

/// Parameters over the indicator's defaults; a number out of range is pulled back into it.
fn params_of(x: &Ind, v: &Value) -> Result<Params, Fail> {
    let mut p = Params::default();
    if let Some(o) = v.as_object() {
        for q in &x.prm {
            let Some(val) = o.get(q.key) else { continue };
            if q.choices.is_empty() {
                let n = val.as_f64().ok_or_else(|| bad(format!("{} is a number", q.label)))?;
                p = p.set(q.key, n.clamp(q.min, q.max));
            } else {
                let s = val.as_str().unwrap_or("");
                let c = q.choices.iter().find(|c| c.eq_ignore_ascii_case(s)).ok_or_else(|| bad(format!("{} is one of {}", q.label, q.choices.join(", "))))?;
                p = p.set_s(q.key, c);
            }
        }
    }
    Ok(x.defs(Some(&p)))
}

fn show(p: &Params) -> Value {
    Value::Object(p.0.iter().map(|(k, v)| (k.clone(), match v { PVal::Num(n) => json!(n), PVal::Str(s) => json!(s) })).collect())
}

/// The first two numbers of an indicator, as sliders.
fn sliders(x: &Ind, p: &Params) -> Vec<Value> {
    x.prm.iter().filter(|q| q.choices.is_empty()).take(2).map(|q| json!({ "key": q.key, "label": q.label, "value": p.f(q.key), "min": q.min, "max": q.max, "step": q.step })).collect()
}

fn rule_of(v: &Value) -> Result<Rule, Fail> {
    let x = find(v["id"].as_str().ok_or_else(|| bad("a rule names its indicator"))?)?;
    let ways = rules::ways(x);
    let way = match v["way"].as_str() {
        None => ways[0],
        Some(w) => Way::parse(w).filter(|w| ways.contains(w)).ok_or_else(|| bad(format!("{} can not be read that way", x.name)))?,
    };
    let p = params_of(x, &v["p"])?;
    Rule::new(x.id, Some(way), v["lv"].as_f64(), Some(&p)).ok_or_else(|| missing(format!("there is no indicator {}", x.id)))
}

/// A rule as it is saved and sent back to `combine.run`.
fn spec(r: &Rule, on: bool) -> Value { json!({ "id": r.id, "way": r.way.key(), "lv": r.lv, "p": show(&r.p), "on": on }) }

/// The slider of a rule's level: from, to, step. Known indicators have a fixed range; any other gets the range
/// its own values lie in (2nd to 98th percentile).
fn level_range(r: &Rule, d: &Data) -> (f64, f64, f64) {
    let x = r.ind();
    if r.way == Way::Busy { return (0.5, 4.0, 0.1); }
    if let Some((a, b)) = x.o.rg { return (a, b, (b - a) / 100.0); }
    match x.id {
        "cci" => (-300.0, 300.0, 10.0), "fyr" => (-60.0, 60.0, 1.0), "bbp" => (-0.5, 1.5, 0.05), "natr" => (0.2, 4.0, 0.1),
        "bbw" => (1.0, 20.0, 0.5), "hv" => (10.0, 200.0, 5.0), "atr" => (0.1, 3.0, 0.1), "cmf" => (-0.5, 0.5, 0.02),
        _ => {
            let run = x.run(d, Some(&r.p));
            let mut y: Vec<f64> = run.e.iter().find(|e| e.y.is_some()).map(|e| e.y().iter().copied().filter(|v| v.is_finite()).collect()).unwrap_or_default();
            if y.is_empty() { return (0.0, 1.0, 0.01); }
            y.sort_by(f64::total_cmp);
            let at = |q: f64| y[((y.len() as f64 * q) as usize).min(y.len() - 1)];
            let (a, b) = (at(0.02), at(0.98));
            let s = prec((b - a) / 100.0, 1);
            if !(s > 0.0) { return (a - 1.0, a + 1.0, 0.02); }
            ((a / s).floor() * s, (b / s).ceil() * s, s)
        }
    }
}

/// Everything the screen shows of one rule (its card, its words, its Python).
fn rule_json(r: &Rule, on: bool, d: &Data) -> Value {
    let x = r.ind();
    let level = if r.way == Way::Side { Value::Null } else {
        let (a, z, s) = level_range(r, d);
        json!({ "label": if r.way == Way::Busy { "Times usual" } else { r.way.name() }, "min": a, "max": z, "step": prec(s, 2), "unit": if x.o.u == "%" { "%" } else { "" } })
    };
    json!({ "id": r.id, "name": x.name, "about": x.w, "way": r.way.key(), "role": r.way.role(), "gate": r.way.gate(), "own": x.o.own, "on": on,
        "ways": rules::ways(x).iter().map(|w| json!([w.key(), w.name()])).collect::<Vec<_>>(),
        "lv": rules::num4(r.lv).parse::<f64>().unwrap_or(r.lv), "level": level, "params": sliders(x, &r.p), "p": show(&r.p), "say": r.say(), "py": r.py() })
}

/// Indicators that never make a rule: they have no direction to read, or they look ahead.
const NOT_RULES: &[&str] = &["regch", "avwap", "vp", "sr", "fib", "zz", "frac", "delta", "cvd", "oip", "oi", "oic", "ls", "top", "taker", "prem", "fgap", "vgap"];
/// Filters offered first: they do not pick a side, they let trades through.
const FILTERS: &[&str] = &["volu", "adx", "chop", "natr", "bbw"];

fn votes(x: &Ind) -> bool {
    match x.o.vt { Vote::Never => false, Vote::Default => !x.o.own || x.o.mid.is_some(), _ => true }
}
fn listed(x: &Ind) -> bool { !x.cat.is_empty() && x.cat != "mt5" && x.cat != "book" }

/// What "Add a rule" offers: the filters, then every indicator with a direction.
fn options() -> Value {
    let r = registry();
    let row = |x: &Ind| json!({ "id": x.id, "name": x.name, "py": x.py, "about": x.w });
    let mut out: Vec<Value> = FILTERS.iter().filter_map(|id| r.get(id)).map(row).collect();
    out.extend(r.list.iter().filter(|x| listed(x) && votes(x) && !NOT_RULES.contains(&x.id) && x.id != "adx").map(row));
    Value::Array(out)
}

// ---- the rules the person is working on, kept between visits

const FILE: &str = "combine/rules.json";

fn start() -> Value {
    let (name, rs, _) = rules::ready_made().swap_remove(5);
    json!({ "name": name, "mode": "all", "rules": rs.iter().map(|r| spec(r, true)).collect::<Vec<_>>() })
}

/// `{name, mode, rules}`. `add: <indicator>` puts one more rule under the others first.
/// One change of the rules file at a time: an added rule is read, appended and written back, and two at once would lose one.
#[derive(Default)]
struct Writing(Mutex<()>);

/// Whether an indicator can be a rule: what "Add a rule" offers, a filter, or another that points somewhere.
pub(super) fn fits(x: &Ind) -> bool {
    FILTERS.contains(&x.id) || rules::ways(x)[0].gate() || (!x.cat.is_empty() && x.cat != "book" && votes(x) && !NOT_RULES.contains(&x.id))
}

fn saved(h: &Host, a: &Value) -> Res {
    let one = h.state::<Writing>();
    let _held = one.0.lock().unwrap();
    let mut s = h.read::<Value>(FILE).filter(|v| v["rules"].as_array().map(|l| l.iter().all(|r| rule_of(r).is_ok())).unwrap_or(false)).unwrap_or_else(start);
    if let Some(id) = a["add"].as_str() {
        let x = find(id)?;
        if !fits(x) { return Err(bad(format!("{} has no direction to trade on, so it can not be a rule.", x.name))); }
        let r = Rule::new(x.id, None, None, None).ok_or_else(|| missing(format!("there is no indicator {id}")))?;
        if let Some(l) = s["rules"].as_array_mut() { if l.len() >= 12 { return Err(bad("twelve rules is the most")); } l.push(spec(&r, true)); }
        h.write(FILE, &s)?;
    }
    Ok(s)
}

fn save(h: &Host, a: &Value) -> Res {
    let list = a["rules"].as_array().ok_or_else(|| bad("rules is missing"))?;
    if list.len() > 12 { return Err(bad("twelve rules is the most")); }
    let rs: Vec<Value> = list.iter().map(|v| rule_of(v).map(|r| spec(&r, v["on"].as_bool().unwrap_or(true)))).collect::<Result<_, _>>()?;
    let s = json!({ "name": a["name"].as_str().unwrap_or("My rules").chars().take(80).collect::<String>(), "mode": if a["mode"] == "most" { "most" } else { "all" }, "rules": rs });
    let one = h.state::<Writing>();
    let _held = one.0.lock().unwrap();
    h.write(FILE, &s)?;
    Ok(s)
}

/// The rules that are switched on, with the way they are joined.
fn live(a: &Value) -> Result<(Vec<Rule>, bool), Fail> {
    let list = a["rules"].as_array().ok_or_else(|| bad("rules is missing"))?;
    if list.len() > 12 { return Err(bad("twelve rules is the most")); }
    let rs = list.iter().filter(|v| v["on"].as_bool().unwrap_or(true)).map(rule_of).collect::<Result<Vec<_>, _>>()?;
    Ok((rs, a["mode"] != "most"))
}

/// Trade the rules: `{rules, mode: "all" | "most"}`. The signal, each rule's vote on every bar, the result on the
/// whole range, the searched part and the unseen days, and what the result is after each rule is added.
fn run(h: &Host, a: &Value) -> Res {
    let c = Ctx::open(h, a)?;
    let d = &c.d;
    let list = a["rules"].as_array().ok_or_else(|| bad("rules is missing"))?;
    if list.len() > 12 { return Err(bad("twelve rules is the most")); }
    let all_mode = a["mode"] != "most";
    let (mut out, mut used, mut vs, mut gate): (Vec<Value>, Vec<Rule>, Vec<Vec<i8>>, Vec<bool>) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for s in list {
        let r = rule_of(s)?;
        let on = s["on"].as_bool().unwrap_or(true);
        let mut j = rule_json(&r, on, d);
        // whatever the screen uses to tell its rules apart comes back with each
        j["uid"] = s["uid"].clone();
        if on {
            let v = r.read(d);
            j["vote"] = json!(v);
            let x = r.ind();
            // what it draws over the price (an indicator with a pane of its own shows only its lane)
            if !x.o.own { j["plots"] = serde_json::to_value(x.run(d, Some(&r.p)).e.into_iter().filter(|e| e.k != 'm').collect::<Vec<Plot>>())?; }
            gate.push(r.way.gate());
            vs.push(v);
            used.push(r);
        }
        out.push(j);
    }
    let sig = rules::join(&vs, &gate, d.n, all_mode);
    let all = c.trade(&sig, c.i0, c.i1);
    let parts = c.split < c.i1 && c.split > c.i0;
    let (search, unseen) = if parts { (brief(&c.trade(&sig, c.i0, c.split)), brief(&c.trade(&sig, c.split, c.i1))) } else { (Value::Null, Value::Null) };
    let steps: Vec<Value> = (0..used.len()).map(|i| {
        let picks = gate[..=i].iter().any(|g| !*g);
        let res = if !picks { Value::Null } else if i + 1 == used.len() { brief(&all) } else { brief(&c.trade(&rules::join(&vs[..=i], &gate[..=i], d.n, all_mode), c.i0, c.i1)) };
        json!({ "say": used[i].say(), "res": res })
    }).collect();
    let mut o = c.frame();
    o["mode"] = json!(if all_mode { "all" } else { "most" });
    o["rules"] = json!(out);
    o["sig"] = json!(sig);
    o["ok"] = json!(gate.iter().any(|g| !*g));
    let mut whole = brief(&all);
    whole["trades"] = json!(all.trades.iter().map(|t| json!([t.side, t.i, t.j, t.inp, t.out, t.net])).collect::<Vec<_>>());
    whole["eq"] = json!(all.eq);
    o["all"] = whole;
    o["search"] = search;
    o["unseen"] = unseen;
    o["steps"] = json!(steps);
    Ok(o)
}

/// "Trend with money behind it" -> `TrendWithMoneyBehindIt`.
fn class_name(name: &str) -> String {
    let w: String = name.chars().filter_map(|c| if c.is_ascii_alphanumeric() { Some(c) } else if matches!(c, ' ' | '_' | '-') { Some(' ') } else { None }).collect::<String>().split(' ').filter(|s| !s.is_empty())
        .map(|s| { let mut c = s.chars(); c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default() }).collect();
    if w.is_empty() { "MyBot".into() } else if w.starts_with(|c: char| c.is_ascii_digit()) { format!("Bot{w}") } else { w }
}

/// "Trend with money behind it" -> `trend_with_money_behind_it`, a name the bots folder takes.
fn file_stem(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { ' ' }).collect::<String>().split_whitespace().collect::<Vec<_>>().join("_");
    let s: String = s.chars().take(48).collect();
    if s.is_empty() { "my_bot".into() } else { s.trim_end_matches('_').to_string() }
}

/// The Python these rules make: `{rules, mode, name}` -> `{code, class, file}`.
fn bot(h: &Host, a: &Value) -> Res {
    let key = h.key(a)?;
    let (rs, all_mode) = live(a)?;
    if !rs.iter().any(|r| !r.way.gate()) { return Err(bad("Start with one rule that picks a side.")); }
    let name = a["name"].as_str().unwrap_or("");
    let class = class_name(name);
    let join = if all_mode { "agree" } else { "most" };
    // what the file imports: the joiner, each rule's helper, then each indicator
    let mut fns: Vec<String> = vec![join.to_string()];
    let mut add = |s: &str| { if !fns.iter().any(|f| f == s) { fns.push(s.to_string()); } };
    for r in &rs { add(r.py().split('(').next().unwrap_or("")); }
    for r in rs.iter().filter(|r| r.way != Way::Busy) { add(r.ind().py); }
    let lines: Vec<String> = rs.iter().map(|r| format!("            {},", r.py())).collect();
    let code = format!("from truefill import Bot, {}\n\nclass {}(Bot):\n    market = \"{}\"\n    timeframe = \"{}\"\n    stop = \"2%\"\n    take = \"4%\"\n\n    def signal(self):\n        return {}(\n{}\n        )\n",
        fns.join(", "), class, key.symbol.replace(['"', '\\'], ""), key.tf.replace(['"', '\\'], ""), join, lines.join("\n"));
    Ok(json!({ "code": code, "class": class, "file": file_stem(name), "market": key }))
}

// ---- ready made

/// The name of a rule's indicator as a set lists it ("EMA 200" for an average with its own length).
fn part(r: &Rule) -> String {
    match r.id.as_str() { "ema" => format!("EMA {}", num(r.p.f("n"))), "adx" => "ADX".to_string(), _ => r.ind().name.to_string() }
}

/// The twelve sets on this market: each with its result on the whole range and on the unseen days, the account
/// line of both, and what every rule does alone.
fn sets(h: &Host, a: &Value) -> Res {
    let c = Ctx::open(h, a)?;
    kept(h, format!("sets:{}", c.key.id()), c.stamp(), || {
        let d = &c.d;
        let unseen = c.split < c.i1 && c.split > c.i0;
        let res = |sig: &[i8], i0: usize, k: usize| -> Value { let r = c.trade(sig, i0, c.i1); let mut o = brief(&r); o["eq"] = thin(&r, k); o };
        let (mut made, mut made_u) = (0, 0);
        let list: Vec<Value> = rules::ready_made().iter().map(|(name, rs, why)| {
            let vs: Vec<Vec<i8>> = rs.iter().map(|r| r.read(d)).collect();
            let gate: Vec<bool> = rs.iter().map(|r| r.way.gate()).collect();
            let sig = rules::join(&vs, &gate, d.n, true);
            let all = res(&sig, c.i0, 12);
            let uns = if unseen { res(&sig, c.split, 4) } else { Value::Null };
            let alone: Vec<Value> = vs.iter().zip(&gate).map(|(v, g)| {
                if *g { return Value::Null; }
                let one = rules::join(std::slice::from_ref(v), &[false], d.n, true);
                json!({ "all": res(&one, c.i0, 12), "unseen": if unseen { res(&one, c.split, 4) } else { Value::Null } })
            }).collect();
            // how the set did against the best of its own parts
            let best = |k: &str| alone.iter().filter_map(|x| x[k]["net"].as_f64()).fold(f64::NEG_INFINITY, f64::max);
            let vs_best = |z: &Value, k: &str| z["net"].as_f64().filter(|_| best(k).is_finite()).map(|n| n - best(k));
            if all["net"].as_f64().unwrap_or(0.0) > 0.0 { made += 1; }
            if uns["net"].as_f64().unwrap_or(0.0) > 0.0 { made_u += 1; }
            json!({ "name": name, "why": why, "parts": rs.iter().map(part).collect::<Vec<_>>().join(", "),
                "rules": rs.iter().map(|r| { let mut s = spec(r, true); s["say"] = json!(r.say()); s["role"] = json!(r.way.role()); s["gate"] = json!(r.way.gate()); s }).collect::<Vec<_>>(),
                "vs_best": { "all": vs_best(&all, "all"), "unseen": vs_best(&uns, "unseen") }, "all": all, "unseen": uns, "alone": alone })
        }).collect();
        let mut o = c.frame();
        o["made"] = json!({ "all": made, "unseen": made_u });
        o["sets"] = json!(list);
        Ok(o)
    })
}

// ---- pairs

/// The sixteen direction rules, each one's vote, and their names on the table.
fn pair_votes(d: &Data) -> (Vec<Rule>, Vec<Vec<i8>>) {
    let k = rules::pair_rules();
    let v = k.iter().map(|r| r.read(d)).collect();
    (k, v)
}

fn pair_sig(v: &[Vec<i8>], i: usize, j: usize, n: usize) -> Vec<i8> {
    if i == j { rules::join(std::slice::from_ref(&v[i]), &[false], n, true) } else { rules::join(&[v[i].clone(), v[j].clone()], &[false, false], n, true) }
}

/// The 16 x 16 table: every pair traded together (the diagonal is one rule alone). A cell is
/// `[i, j, net, trades, unseen net, unseen trades, percent of bars they say the same]`. `best` picks each rule's
/// partners on the searched stretch alone: picked on the whole range they had seen the unseen days, and earned $1,071
/// there on average where an honest pick earns $401 (the sample, #846).
fn pairs(h: &Host, a: &Value) -> Res {
    let c = Ctx::open(h, a)?;
    kept(h, format!("pairs:{}", c.key.id()), c.stamp(), || {
        let d = &c.d;
        let (k, v) = pair_votes(d);
        let n = k.len();
        let unseen = c.split < c.i1 && c.split > c.i0;
        let mut cells = Vec::new();
        // what each pair earned where a choice may look
        let mut seen = vec![vec![0.0f64; n]; n];
        // the largest result of the table, either way: what the deepest colour stands for
        let (mut top, mut top_u) = (0.0f64, 0.0f64);
        for i in 0..n {
            for j in i..n {
                let s = pair_sig(&v, i, j, d.n);
                let all = c.trade(&s, c.i0, c.i1);
                top = top.max(all.net.abs());
                let (un, unn) = if unseen { let u = c.trade(&s, c.split, c.i1); top_u = top_u.max(u.net.abs()); (json!(u.net), json!(u.n)) } else { (Value::Null, Value::Null) };
                let s = if unseen { c.trade(&s, c.i0, c.split).net } else { all.net };
                seen[i][j] = s;
                seen[j][i] = s;
                cells.push(json!([i, j, all.net, all.n, un, unn, rules::same(&v[i], &v[j]) * 100.0]));
            }
        }
        // for each rule, the five partners it did best with before the unseen days
        let best: Vec<Vec<usize>> = (0..n).map(|i| { let mut o: Vec<usize> = (0..n).filter(|j| *j != i).collect(); o.sort_by(|x, y| seen[i][*y].total_cmp(&seen[i][*x])); o.truncate(5); o }).collect();
        let mut o = c.frame();
        o["rules"] = json!(k.iter().map(|r| { let mut s = spec(r, true); s["name"] = json!(part(r)); s }).collect::<Vec<_>>());
        o["cells"] = json!(cells);
        o["best"] = json!(best);
        o["top"] = json!({ "all": top, "unseen": top_u });
        Ok(o)
    })
}

/// The account of one pair: each rule alone and the two together. `{a, b}` are places in the table.
fn pair(h: &Host, a: &Value) -> Res {
    let c = Ctx::open(h, a)?;
    let (i, j) = (a["a"].as_u64().unwrap_or(99) as usize, a["b"].as_u64().unwrap_or(99) as usize);
    kept(h, format!("pair:{}:{i}:{j}", c.key.id()), c.stamp(), || {
        let d = &c.d;
        let (k, v) = pair_votes(d);
        if i >= k.len() || j >= k.len() { return Err(bad("there is no such pair")); }
        let eq = |x: usize, y: usize| thin(&c.trade(&pair_sig(&v, x, y, d.n), c.i0, c.i1), 4);
        let mut o = c.frame();
        o["a"] = json!(i);
        o["b"] = json!(j);
        o["eq"] = if i == j { json!({ "both": eq(i, i) }) } else { json!({ "a": eq(i, i), "b": eq(j, j), "both": eq(i, j) }) };
        Ok(o)
    })
}

// ---- vote

/// Indicators with a direction that still do not vote: they look ahead, need a series most venues lack, or point
/// somewhere too seldom to count.
const NO_VOTE: &[&str] = &["regch", "avwap", "vp", "sr", "fib", "zz", "frac", "delta", "cvd", "oip", "ls", "top", "taker", "prem", "fgap", "oi", "oic", "vgap", "round", "fvg", "cdl", "imp", "ma"];
/// A voter must point somewhere on at least this many bars after the warm-up.
const FLOOR: usize = 500;
/// "A day later" on one hour bars.
const LATER: usize = 24;

/// Bars of `k` hours built from one hour bars, starting at the first midnight UTC. Funding adds up.
fn agg(d: &Data, k: usize) -> Data {
    if k <= 1 || d.n == 0 { return d.clone(); }
    let day = 86_400_000i64;
    let mut i = (((day - d.t[0].rem_euclid(day)) % day) as f64 / 3_600_000.0).round() as usize;
    let (mut t, mut o, mut h, mut l, mut c, mut v) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let sum = |s: &[f64], i: usize, e: usize| s[i..e].iter().fold(0.0, |q, x| q + x);
    let (f, f2) = (d.x.get("f"), d.x.get("f2"));
    let (mut fs, mut f2s) = (Vec::new(), Vec::new());
    while i < d.n {
        let e = (i + k).min(d.n);
        let close = d.c[e - 1];
        t.push(d.t[i]);
        o.push(d.o[i]);
        h.push(d.h[i..e].iter().copied().fold(f64::NEG_INFINITY, f64::max));
        l.push(d.l[i..e].iter().copied().fold(f64::INFINITY, f64::min));
        c.push(close);
        // the kit carries volume in thousands of dollars and turns it back into coins
        v.push(sum(&d.v, i, e) * close / 1000.0 * 1000.0 / close);
        if let Some(s) = f { fs.push(sum(s, i, e)); }
        if let Some(s) = f2 { f2s.push(sum(s, i, e)); }
        i += k;
    }
    let mut out = Data::new(t, o, h, l, c, v);
    if f.is_some() { out = out.with("f", fs); }
    if f2.is_some() { out = out.with("f2", f2s); }
    out
}

/// Who votes on a market (decided on its one hour bars) and what followed each level of agreement.
struct Voters {
    stamp: String,
    ids: Vec<&'static str>,
    follow: Value,
    /// Every voter's vote on every bar, by hours per bar (1, 4, 24).
    views: Mutex<HashMap<usize, Arc<(Data, Vec<Vec<i8>>)>>>,
}
#[derive(Default)]
struct VoteState(Mutex<HashMap<String, Arc<Voters>>>);

fn voters(h: &Host, c: &Ctx) -> Arc<Voters> {
    let st = c.stamp();
    let state = h.state::<VoteState>();
    if let Some(v) = state.0.lock().unwrap().get(&c.key.id()) { if v.stamp == st { return v.clone(); } }
    let d = &c.d;
    let (mut ids, mut vs) = (Vec::new(), Vec::new());
    for x in &registry().list {
        if !listed(x) || NO_VOTE.contains(&x.id) { continue; }
        let Some(v) = x.run(d, None).vote(d) else { continue };
        if v.iter().skip(WARM).filter(|q| **q != 0).count() < FLOOR { continue; }
        ids.push(x.id);
        vs.push(v);
    }
    // the share that says up on every bar, then by tenth of that share: how often the close was higher a day later
    let share: Vec<f64> = (0..d.n).map(|i| {
        if i < WARM { return f64::NAN; }
        let (mut u, mut n) = (0usize, 0usize);
        for v in &vs { if v[i] != 0 { n += 1; if v[i] > 0 { u += 1; } } }
        if n > 0 { u as f64 / n as f64 } else { f64::NAN }
    }).collect();
    let rows: Vec<Value> = (0..10usize).map(|b| {
        let (mut n, mut up, mut m, mut n2, mut m2) = (0usize, 0usize, 0.0f64, 0usize, 0.0f64);
        for i in WARM..d.n.saturating_sub(LATER) {
            if share[i].is_nan() || ((share[i] * 10.0).floor() as usize).min(9) != b { continue; }
            let ch = d.c[i + LATER] / d.c[i] - 1.0;
            n += 1;
            if ch > 0.0 { up += 1; }
            m += ch;
            if i >= c.split { n2 += 1; m2 += ch; }
        }
        let pc = |x: f64, n: usize| if n > 0 { json!(x / n as f64 * 100.0) } else { Value::Null };
        json!({ "from": b * 10, "n": n, "up": pc(up as f64, n), "move": pc(m, n), "unseen_n": n2, "unseen_move": pc(m2, n2) })
    }).collect();
    let v = Arc::new(Voters { stamp: st, ids, follow: json!(rows), views: Mutex::new(HashMap::from([(1, Arc::new(((**d).clone(), vs)))])) });
    state.0.lock().unwrap().insert(c.key.id(), v.clone());
    v
}

/// The vote: `{tf: "H1" | "H4" | "D1", out: [ids left out]}`. Longer bars are built from the one hour ones.
/// Sends the newest bars with the share that says up on each, every voter's vote on them, and what followed.
fn vote(h: &Host, a: &Value) -> Res {
    let mut key = h.key(a)?;
    key.tf = "1h".into();
    let d = h.data(&key)?;
    let c = Ctx::of(h, key, d)?;
    let who = voters(h, &c);
    let (k, show) = match a["tf"].as_str().unwrap_or("H1") { "H4" => (4usize, 220usize), "D1" => (24, 48), _ => (1, 260) };
    let view = {
        let mut m = who.views.lock().unwrap();
        match m.get(&k) {
            Some(v) => v.clone(),
            None => {
                let dk = agg(&c.d, k);
                let vs = who.ids.iter().map(|id| registry().get(id).and_then(|x| x.run(&dk, None).vote(&dk)).unwrap_or_else(|| vec![0; dk.n])).collect();
                let v = Arc::new((dk, vs));
                m.insert(k, v.clone());
                v
            }
        }
    };
    let (d, vs) = (&view.0, &view.1);
    if d.n == 0 { return Err(failed("There are too few bars here for bars this long.")); }
    let out: Vec<&str> = a["out"].as_array().map(|l| l.iter().filter_map(|x| x.as_str()).collect()).unwrap_or_default();
    let skip: Vec<bool> = who.ids.iter().map(|id| out.contains(id)).collect();
    let from = d.n - show.min(d.n);
    let (mut share, mut ups, mut downs) = (Vec::new(), Vec::new(), Vec::new());
    for i in from..d.n {
        let (mut u, mut w) = (0usize, 0usize);
        for (j, v) in vs.iter().enumerate() { if !skip[j] { if v[i] > 0 { u += 1; } else if v[i] < 0 { w += 1; } } }
        share.push(if u + w > 0 { u as f64 / (u + w) as f64 * 100.0 } else { 50.0 });
        ups.push(u);
        downs.push(w);
    }
    let list: Vec<Value> = who.ids.iter().enumerate().map(|(j, id)| {
        let x = registry().get(id).expect("a voter is a known indicator");
        json!({ "id": id, "name": x.name, "group": x.cat, "out": skip[j], "v": vs[j][from..] })
    }).collect();
    Ok(json!({ "market": c.key, "tf": a["tf"].as_str().unwrap_or("H1"), "hours": k, "from": from, "n": d.n - from, "total": d.n, "step": d.step_ms(),
        "t": d.t[from..], "o": d.o[from..], "h": d.h[from..], "l": d.l[from..], "c": d.c[from..],
        "voters": list, "share": share, "up": ups, "down": downs,
        // "Tell me at 80%": whether it is on for this market on these bars, and whether the newest bar is there already
        "alert": { "on": super::tell::has(h, &c.key, a["tf"].as_str().unwrap_or("H1")), "level": super::tell::LEVEL,
            "now": share.last().is_some_and(|s| *s >= super::tell::LEVEL || *s <= 100.0 - super::tell::LEVEL) },
        "follow": who.follow, "later": LATER, "days": c.days(c.i1 - c.i0), "unseen_days": c.days(c.i1 - c.split) }))
}

// ---- stacked: an indicator of an indicator

/// One pane of the stacked chart: price, or an indicator with a scale of its own and whatever is drawn over it.
struct Pane {
    x: Option<&'static Ind>,
    /// Something was put over it, so its fixed range no longer holds.
    free: bool,
    over: bool,
    e: Vec<Plot>,
    layers: Vec<usize>,
}

/// A line with its gaps closed: the first value is carried back to the start, the last known value forward.
/// Returns the line and where its first real value is.
fn flat(y: &[f64]) -> (Vec<f64>, usize) {
    let i = y.iter().position(|v| !v.is_nan()).unwrap_or(y.len());
    let f = y.get(i).copied().unwrap_or(0.0);
    let mut last = f;
    let c = y.iter().enumerate().map(|(k, v)| { if !v.is_nan() { last = *v; } if k < i { f } else { last } }).collect();
    (c, i)
}

/// Each layer reads the line of the one under it (the first reads the bars). Gives the panes and every layer's
/// own figure on every bar.
fn build(d: &Data, ls: &[(&'static Ind, Params)]) -> (Vec<Pane>, Vec<Vec<f64>>) {
    let n = d.n;
    let mut ps = vec![Pane { x: None, free: false, over: false, e: Vec::new(), layers: Vec::new() }];
    let (mut cur, mut warm) = (0usize, 0usize);
    let mut src: Option<Data> = None;
    let mut ys = Vec::new();
    for (k, (x, p)) in ls.iter().enumerate() {
        let s = src.as_ref().unwrap_or(d);
        let r = x.run(s, Some(p));
        let y: Vec<f64> = (0..n).map(|i| if i < warm { f64::NAN } else { r.val(s, i) }).collect();
        let mut els = r.e;
        // nothing is drawn before the layer under it has a value
        for e in &mut els { for q in [&mut e.y, &mut e.a, &mut e.b].into_iter().flatten() { if q.len() >= n { for z in q.iter_mut().take(warm) { *z = f64::NAN; } } } }
        if x.o.own {
            ps.push(Pane { x: Some(x), free: false, over: false, e: els, layers: vec![k] });
            cur = ps.len() - 1;
        } else {
            let pane = &mut ps[cur];
            let two = pane.over;
            pane.over = true;
            if pane.x.is_some() {
                for e in &mut els { if e.k == 'l' && e.col.as_deref() == Some("y") { e.col = Some(if two { "i" } else { "t" }.to_string()); } }
                pane.free = true;
            }
            pane.e.extend(els);
            pane.layers.push(k);
        }
        let (c, w) = flat(&y);
        warm = warm.max(w);
        src = Some(d.of_line(&c));
        ys.push(y);
    }
    (ps, ys)
}

/// Keep bars `from..` of a plot.
fn cut(e: &mut Plot, from: usize) {
    if from == 0 { return; }
    for s in [&mut e.y, &mut e.a, &mut e.b, &mut e.o, &mut e.h, &mut e.l, &mut e.cl].into_iter().flatten() { if s.len() >= from { s.drain(..from); } }
    if let Some(cb) = &mut e.cb { *cb = cb.chars().skip(from).collect(); }
    let f = from as f64;
    e.m.retain(|m| m.0 >= from);
    for m in &mut e.m { m.0 -= from; }
    for b in &mut e.bx { b.0 -= f; b.1 -= f; }
    e.bx.retain(|b| b.1 >= 0.0);
    for s in &mut e.sg { s.0 -= f; s.2 -= f; }
    e.sg.retain(|s| s.2 >= 0.0);
    for z in &mut e.zs { z.3 = z.3.saturating_sub(from); }
}

fn layers_of(a: &Value) -> Result<Vec<(&'static Ind, Params)>, Fail> {
    let list = a.as_array().filter(|l| !l.is_empty()).ok_or_else(|| bad("layers is missing"))?;
    if list.len() > 6 { return Err(bad("six layers is the most")); }
    list.iter().map(|v| { let x = find(v["id"].as_str().ok_or_else(|| bad("a layer names its indicator"))?)?; Ok((x, params_of(x, &v["p"])?)) }).collect()
}

/// `ema(obv(), 50)`: each layer's call wrapped around the one under it.
fn stack_py(ls: &[(&'static Ind, Params)]) -> String {
    ls.iter().fold(String::new(), |a, (x, p)| {
        let c = x.code(p);
        let q = &c[x.py.len() + 1..c.len() - 1];
        format!("{}({}{}{})", x.py, a, if !a.is_empty() && !q.is_empty() { ", " } else { "" }, q)
    })
}

fn panes_json(ps: Vec<Pane>, from: usize) -> Result<Vec<Value>, Fail> {
    ps.into_iter().map(|mut p| {
        for e in &mut p.e { cut(e, from); }
        Ok(json!({ "price": p.x.is_none(), "range": p.x.filter(|_| !p.free).and_then(|x| x.o.rg), "levels": p.x.map(|x| x.o.lv.clone()).unwrap_or_default(), "layers": p.layers, "plots": serde_json::to_value(&p.e)? }))
    }).collect()
}

/// The stacked chart: `{layers: [{id, p}], last}`. The newest `last` bars, a pane for price and one for every
/// layer with a scale of its own, each layer's figure on every bar, and the same thing as one line of Python.
fn stack(h: &Host, a: &Value) -> Res {
    let (key, d) = h.market(a)?;
    let ls = layers_of(&a["layers"])?;
    let (ps, ys) = build(&d, &ls);
    let from = d.n.saturating_sub(a["last"].as_u64().map(|x| x as usize).unwrap_or(1200).max(50));
    let names: Vec<&str> = ls.iter().map(|(x, _)| x.name).collect();
    let layers: Vec<Value> = ls.iter().enumerate().map(|(k, (x, p))| json!({ "id": x.id, "name": x.name, "own": x.o.own, "label": x.label(p), "unit": x.o.u,
        "reads": if k == 0 { "price" } else { names[k - 1] }, "params": sliders(x, p), "p": show(p), "value": ys[k][from..] })).collect();
    Ok(json!({ "market": key, "from": from, "n": d.n - from, "total": d.n, "step": d.step_ms(),
        "t": d.t[from..], "o": d.o[from..], "h": d.h[from..], "l": d.l[from..], "c": d.c[from..],
        "panes": panes_json(ps, from)?, "layers": layers, "py": stack_py(&ls), "what": names.iter().rev().copied().collect::<Vec<_>>().join(" of ") }))
}

/// The six stacks offered ready: a title and its layers, lowest first.
fn ready_stacks() -> Vec<(&'static str, Vec<(&'static str, Option<(&'static str, f64)>)>)> {
    vec![
        ("Bollinger on RSI", vec![("rsi", None), ("bb", None)]),
        ("Average of volume flow", vec![("obv", None), ("ema", Some(("n", 50.0)))]),
        ("RSI of RSI, smoothed", vec![("rsi", None), ("rsi", Some(("n", 7.0))), ("sma", Some(("n", 9.0)))]),
        ("MACD of money flow", vec![("cmf", None), ("macd", None)]),
        ("Range of the range", vec![("natr", None), ("donch", Some(("n", 40.0)))]),
        ("Stochastic of RSI", vec![("rsi", None), ("stoch", Some(("n", 14.0)))]),
    ]
}

/// The six ready stacks with a small picture of each: its top pane over the newest 130 bars.
fn stack_sets(h: &Host, a: &Value) -> Res {
    let (key, d) = h.market(a)?;
    let stamp = format!("{}:{}:{}", d.n, d.t.last().copied().unwrap_or(0), d.c.last().copied().unwrap_or(0.0));
    kept(h, format!("stacks:{}", key.id()), stamp, || {
        let from = d.n.saturating_sub(132);
        let list = ready_stacks().into_iter().map(|(title, ls)| {
            let ls: Vec<(&'static Ind, Params)> = ls.into_iter().map(|(id, p)| { let x = find(id)?; Ok((x, x.defs(p.map(|(k, v)| Params::default().set(k, v)).as_ref()))) }).collect::<Result<_, Fail>>()?;
            let (ps, _) = build(&d, &ls);
            let top = panes_json(ps, from)?.pop().unwrap_or(Value::Null);
            Ok(json!({ "title": title, "layers": ls.iter().map(|(x, p)| json!({ "id": x.id, "p": show(p) })).collect::<Vec<_>>(), "pane": top }))
        }).collect::<Result<Vec<Value>, Fail>>()?;
        Ok(json!({ "market": key, "from": from, "n": d.n - from, "o": d.o[from..], "h": d.h[from..], "l": d.l[from..], "c": d.c[from..], "t": d.t[from..], "sets": list }))
    })
}
