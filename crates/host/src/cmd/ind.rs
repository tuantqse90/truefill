//! `ind.*`: the indicators, computed by the same code the tester and the Python library use, and the person's own
//! indicators: Python files under `indicators/` that run in a worker process, never inside the app.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use serde_json::{json, Value};
use truefill_core::ind::{registry, By, Ind, PVal, Params, Run, MT5};
use truefill_core::Data;

use crate::ctx::{bad, int_or, missing, safe_name, str_of, write_atomic, Fail, Host, Res};

pub fn call(h: &Arc<Host>, verb: &str, a: &Value) -> Res {
    match verb {
        "list" => Ok(list()),
        "run" => run(h, a),
        "many" => many(h, a),
        "alert" => super::tell::cross_alert(h, a),
        "alerts" => Ok(super::tell::crossing_list(h)),
        "own_list" => own_list(h),
        "own_read" => own_read(h, a),
        "own_write" => own_write(h, a),
        "own_new" => own_new(h, a),
        "own_delete" => {
            let p = own_path(h, str_of(a, "file")?)?;
            if p.exists() { std::fs::remove_file(&p)?; }
            if let Some(n) = p.file_name().and_then(|n| n.to_str()) { on_chart(h, n, None)?; }
            own_list(h)
        }
        "own_rename" => own_rename(h, a),
        "own_run" => own_run(h, a),
        _ => super::unknown("ind", verb),
    }
}

/// What the screens need to know about one indicator: names, group, parameters with their ranges, how it is drawn.
pub fn about(x: &Ind) -> Value {
    let d = x.defs(None);
    json!({
        "id": x.id, "name": x.name, "py": x.py, "group": x.cat, "about": x.w, "mt5": MT5.contains(&x.id), "lookahead": x.lookahead(),
        "own": x.o.own, "range": x.o.rg, "levels": x.o.lv, "mid": x.o.mid, "unit": x.o.u, "future": x.o.fut, "source": x.o.src, "rule": super::combine::fits(x),
        "label": x.label(&d), "code": x.code(&d),
        "params": x.prm.iter().map(|q| match &q.def {
            PVal::Num(v) => json!({ "key": q.key, "label": q.label, "value": v, "min": q.min, "max": q.max, "step": q.step }),
            PVal::Str(s) => json!({ "key": q.key, "label": q.label, "value": s, "choices": q.choices }),
        }).collect::<Vec<_>>(),
    })
}

/// The nine that read the order book are not in the registry: they run on a recording of the book, not on
/// candles (`truefill_core::book`, answered by `live.ind`). Here they are only named, for the lists.
fn book_list() -> Vec<Value> {
    use truefill_core::book;
    let set = book::Set::default();
    book::LIST.iter().map(|b| json!({ "id": b.0, "name": b.1, "label": book::label(b.0, &set), "about": b.2 })).collect()
}

const GROUPS: [(&str, &str); 9] = [("mt5", "MT5"), ("avg", "Averages"), ("trend", "Trend"), ("mom", "Momentum"), ("vol", "Volatility"), ("flow", "Volume"), ("lev", "Levels"), ("perp", "Perps"), ("book", "Order book")];

/// How many there are, for every place that says a number: each once, with the nine of the order book.
pub fn total() -> usize { registry().list.iter().filter(|x| x.cat != "mt5").count() + truefill_core::book::LIST.len() }

/// Every indicator, the groups with how many each holds, MetaTrader 5's set in its own order (`mt5`), and the
/// nine of the order book. `total` counts an indicator once (the MT5 wall shows ones that also sit in their own
/// group) and includes the nine.
fn list() -> Value {
    let r = registry();
    let count = |g: &str| match g { "mt5" => r.list.iter().filter(|x| MT5.contains(&x.id)).count(), "book" => truefill_core::book::LIST.len(), _ => r.list.iter().filter(|x| x.cat == g).count() };
    let counts: serde_json::Map<String, Value> = GROUPS.iter().map(|(g, _)| (g.to_string(), json!(count(g)))).collect();
    json!({ "indicators": r.list.iter().map(about).collect::<Vec<_>>(),
        "groups": GROUPS.iter().map(|(g, t)| json!([g, t])).collect::<Vec<_>>(),
        "counts": counts,
        "mt5": MT5,
        "total": total(),
        "book": book_list() })
}

/// Parameters as the screen sends them (`{"n": 14, "m": "EMA"}`), over the indicator's defaults. A number out of
/// range is pulled back into it.
pub fn params(x: &Ind, v: &Value) -> Result<Params, Fail> {
    let mut p = Params::default();
    let Some(o) = v.as_object() else { return Ok(x.defs(None)) };
    for q in &x.prm {
        let Some(val) = o.get(q.key) else { continue };
        if q.choices.is_empty() {
            let n = val.as_f64().ok_or_else(|| bad(format!("{} is a number", q.label)))?;
            p = p.set(q.key, n.clamp(q.min, q.max));
        } else {
            let s = val.as_str().ok_or_else(|| bad(format!("{} is one of {}", q.label, q.choices.join(", "))))?;
            let c = q.choices.iter().find(|c| c.eq_ignore_ascii_case(s)).ok_or_else(|| bad(format!("{} is one of {}", q.label, q.choices.join(", "))))?;
            p = p.set_s(q.key, c);
        }
    }
    Ok(x.defs(Some(&p)))
}

pub fn find(id: &str) -> Result<&'static Ind, Fail> { registry().get(id).ok_or_else(|| missing(format!("there is no indicator {id}"))) }

/// A colour code the chart knows: one of the palette's letters, or `#rrggbb`.
fn colour(c: &str) -> bool {
    matches!(c, "y" | "u" | "d" | "t" | "v" | "i" | "m" | "l") || (c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|x| x.is_ascii_hexdigit()))
}

/// One indicator on a market: `{id, p}`. `on` computes it on another indicator's line (`{id, p}`, nested as deep
/// as needed). Returns the plots, its figure and its direction at every bar. `last` keeps only the newest bars.
///
/// What the person set on the settings sheet travels in the same spec: `col` (`{"0": "t"}`: the colour of a plot
/// that has one colour), `lv` (the levels across its pane, as many as it has by default). `cross` (`{level, dir}`,
/// or `{}` for the usual one) adds a study of the bars where it crossed a level: see [`cross`].
pub fn compute(d: &Data, spec: &Value, last: usize) -> Res {
    let x = find(spec["id"].as_str().ok_or_else(|| bad("id is missing"))?)?;
    let p = params(x, &spec["p"])?;
    let under;
    let d: &Data = if spec["on"].is_object() {
        let below = find(spec["on"]["id"].as_str().ok_or_else(|| bad("on.id is missing"))?)?;
        let inner = if spec["on"]["on"].is_object() { line_of(d, &spec["on"])? } else { let r = below.run(d, Some(&params(below, &spec["on"]["p"])?)); (0..d.n).map(|i| r.val(d, i)).collect() };
        under = d.of_line(&inner);
        &under
    } else { d };
    let mut r = x.run(d, Some(&p));
    if let Some(o) = spec["col"].as_object() {
        for (k, c) in o {
            let (Ok(i), Some(c)) = (k.parse::<usize>(), c.as_str()) else { continue };
            if let Some(e) = r.e.get_mut(i) { if colour(c) && matches!(e.k, 'l' | 'a' | 'h') && e.col.as_deref().map(|q| q != "ud").unwrap_or(false) { e.col = Some(c.to_string()); } }
        }
    }
    let levels: Vec<f64> = match spec["lv"].as_array() {
        Some(a) if a.len() == x.o.lv.len() && a.iter().all(|v| v.as_f64().map(|q| q.is_finite()).unwrap_or(false)) => a.iter().filter_map(|v| v.as_f64()).collect(),
        _ => x.o.lv.clone(),
    };
    let from = d.n.saturating_sub(last);
    let value: Vec<f64> = (from..d.n).map(|i| r.val(d, i)).collect();
    let vote = r.vote(d).map(|v| v[from..].to_vec());
    let study = if spec["cross"].is_null() { Value::Null } else { cross(&r, d, &spec["cross"], from) };
    let mut plots = serde_json::to_value(&r.e)?;
    if from > 0 { if let Some(a) = plots.as_array_mut() { for e in a { trim(e, from); } } }
    Ok(json!({ "id": x.id, "name": x.name, "p": show(&p), "label": x.label(&p), "code": x.code(&p), "own": x.o.own || d.line, "range": x.o.rg, "levels": levels, "mid": x.o.mid, "unit": x.o.u,
        "future": x.o.fut, "from": from, "n": d.n - from, "plots": plots, "value": value, "vote": vote, "cross": study }))
}

/// The figure of an indicator at every bar, as one line (what another indicator is stacked on).
fn line_of(d: &Data, spec: &Value) -> Result<Vec<f64>, Fail> {
    let v = compute(d, spec, d.n)?;
    Ok(v["value"].as_array().map(|a| a.iter().map(|x| x.as_f64().unwrap_or(f64::NAN)).collect()).unwrap_or_default())
}

/// Keep only bars `from..` of a plot (plots drawn ahead of the last bar are longer than `n`: the tail stays).
/// Everything that names a bar moves with them: series, the colour per bar, markers, boxes, segments, levels.
fn trim(e: &mut Value, from: usize) {
    let Some(o) = e.as_object_mut() else { return };
    for k in ["y", "a", "b", "o", "h", "l", "cl"] {
        if let Some(Value::Array(s)) = o.get_mut(k) { let n = from.min(s.len()); s.drain(..n); }
    }
    if let Some(Value::String(s)) = o.get_mut("cb") { *s = s.chars().skip(from).collect(); }
    let f = from as f64;
    // which cell of a row is its last bar (rows that end before `from` go), and which cells are bars
    for (k, end, bars) in [("m", 0usize, &[0usize][..]), ("bx", 1, &[0, 1][..]), ("sg", 2, &[0, 2][..])] {
        if let Some(Value::Array(rows)) = o.get_mut(k) {
            rows.retain(|r| r.get(end).and_then(|x| x.as_f64()).map(|i| i >= f).unwrap_or(true));
            for r in rows.iter_mut() { if let Some(r) = r.as_array_mut() { for &c in bars { if let Some(x) = r.get_mut(c) { if let Some(i) = x.as_f64() { *x = json!(i - f); } } } } }
        }
    }
    if let Some(Value::Array(rows)) = o.get_mut("zs") {
        for r in rows.iter_mut() { if let Some(x) = r.get_mut(3) { if let Some(i) = x.as_f64() { *x = json!((i - f).max(0.0)); } } }
    }
}

fn show(p: &Params) -> Value {
    Value::Object(p.0.iter().map(|(k, v)| (k.clone(), match v { PVal::Num(n) => json!(n), PVal::Str(s) => json!(s) })).collect())
}

/// A number rounded to one digit that counts (0.0137 -> 0.01): the step of a slider.
fn one_digit(v: f64) -> f64 { format!("{v:.0e}").parse().unwrap_or(v) }

/// What price did after each event (a bar): how many there were in the last 50 days, how often the close was
/// higher one day later, and the average move by then (a share: 0.01 is 1 %). `days` is how far back it looked
/// (fewer than 50 when the market is shorter, or when there was nothing to see before bar `known`), `ahead` how many bars a day is.
fn after(d: &Data, events: &[usize], known: usize) -> Value {
    let day = ((86_400_000 / d.step_ms().max(1)) as usize).max(1);
    let first = d.n.saturating_sub(50 * day).max(known.min(d.n));
    let seen: Vec<usize> = events.iter().copied().filter(|i| *i >= first && *i < d.n).collect();
    let done: Vec<usize> = seen.iter().copied().filter(|i| i + day < d.n).collect();
    let (higher, mv) = if done.is_empty() { (Value::Null, Value::Null) } else {
        let k = done.len() as f64;
        (json!(done.iter().filter(|&&i| d.c[i + day] > d.c[i]).count() as f64 / k), json!(done.iter().map(|&i| d.c[i + day] / d.c[i] - 1.0).sum::<f64>() / k))
    };
    json!({ "times": seen.len(), "measured": done.len(), "higher": higher, "move": mv, "days": ((d.n - first) / day).max(1), "ahead": day })
}

/// The bars where an indicator crossed a level. In its own pane: the figure it shows crosses `level` going `dir`
/// (1 up, -1 down). Drawn on price: the close crosses it, where its entry says (`By`: the line it shows, the top or the
/// bottom of a band, the turn of a stop). With no `level` or `dir` the usual ones are
/// taken (the lower of two levels going down, else its line or middle going up, else a level it is rarely above).
/// `min`, `max`, `step` are the range of the level's slider; `events` are bars counted from `from`; the rest is
/// [`after`]. Null when the indicator has no line to cross.
fn cross(r: &Run, d: &Data, ask: &Value, from: usize) -> Value {
    if !r.e.iter().any(|p| p.y.is_some()) { return Value::Null }
    let (x, own) = (r.x, r.x.o.own);
    let figure: Vec<f64> = (0..d.n).map(|i| r.val(d, i)).collect();
    let recent: Vec<f64> = { let mut q: Vec<f64> = figure.iter().rev().filter(|v| v.is_finite()).take(400).copied().collect(); q.sort_by(|a, b| a.total_cmp(b)); q };
    let usual = if !own { 1.0 }
        else if let Some(l) = x.o.lv.first().copied().or(x.o.mid) { l }
        else if recent.is_empty() { 1.0 } else { recent[(recent.len() as f64 * 0.85) as usize] };
    let level = ask["level"].as_f64().filter(|v| v.is_finite()).unwrap_or(usual);
    let dir: i64 = match ask["dir"].as_i64() { Some(s) if s != 0 => s.signum(), _ => if own && x.o.lv.len() == 2 { -1 } else { 1 } };
    let slider = if !own { Value::Null } else {
        let (lo, hi) = x.o.rg.unwrap_or_else(|| (recent.first().copied().unwrap_or(0.0), recent.last().copied().unwrap_or(1.0)));
        let step = { let s = one_digit((hi - lo) / 100.0); if s > 0.0 && s.is_finite() { s } else { 0.01 } };
        let tidy = |v: f64| (v * 1e6).round() / 1e6;
        json!({ "min": tidy((lo / step).floor() * step), "max": tidy((hi / step).ceil() * step), "step": step })
    };
    let side: Vec<f64> = if own { figure.iter().map(|y| y - level).collect() } else { r.past(d, dir) };
    let events: Vec<usize> = (1..d.n).filter(|&i| { let (a, b) = (side[i - 1], side[i]); !a.is_nan() && !b.is_nan() && if dir > 0 { a <= 0.0 && b > 0.0 } else { a >= 0.0 && b < 0.0 } }).collect();
    // a figure of another venue can be younger than the market: Binance keeps 30 days of some
    let known = if x.o.src.is_empty() { 0 } else { side.iter().position(|v| !v.is_nan()).unwrap_or(d.n) };
    let mut out = after(d, &events, known);
    out["own"] = json!(own);
    out["edge"] = json!(matches!(x.o.by, By::Edge(_)));
    // one with several lines (Alligator, a ribbon) is watched at its first, and the sheet says so
    out["first"] = json!(!own && matches!(x.o.by, By::Line) && x.o.val.is_none() && r.e.iter().filter(|p| p.y.is_some()).count() > 1);
    out["level"] = json!(level);
    out["dir"] = json!(dir);
    out["slider"] = slider;
    out["unit"] = json!(x.o.u);
    out["events"] = json!(events.iter().filter(|i| **i >= from).map(|i| i - from).collect::<Vec<_>>());
    out
}

fn run(h: &Arc<Host>, a: &Value) -> Res {
    let (k, d) = h.market(a)?;
    if let Some(file) = own_of(a) { return own_spec(h, a, file, int_or(a, "last", d.n)); }
    let last = int_or(a, "last", d.n);
    let of = super::figures::Why::of(h, &k, &d);
    if !a["cross"].is_object() { return Ok(figures(&of, &d, compute(&d, a, last)?)); }
    // the sheet asks what a crossing did: it opens on the alert this indicator has here, and says whether it has one
    let id = a["id"].as_str().unwrap_or("");
    let alert = super::tell::crossing(h, &k, id);
    let mut a = a.clone();
    if let Some(x) = &alert { for q in ["level", "dir"] { if a["cross"][q].is_null() { a["cross"][q] = x[q].clone(); } } }
    let mut r = compute(&d, &a, last)?;
    if !r["cross"].is_null() {
        let no = super::figures::no_alert(find(id)?);
        r["cross"]["can_tell"] = json!(no.is_none() && !redraws(id)?);
        r["cross"]["no_alert"] = json!(no);
        r["cross"]["alert"] = json!(alert);
    }
    Ok(figures(&of, &d, r))
}

/// One that reads figures of another venue says so with its answer: `whose` they are and how far back they go, or in `none`
/// why this market has none.
fn figures(of: &super::figures::Why, d: &Data, mut r: Value) -> Value {
    let Some(x) = r["id"].as_str().and_then(|id| find(id).ok()) else { return r };
    r["none"] = json!(of.none(x));
    r["whose"] = json!(super::figures::whose(d, x));
    r
}

/// Whether an indicator draws its past again as bars come in: a crossing it shows now may be gone later.
pub fn redraws(id: &str) -> Result<bool, Fail> { Ok(find(id)?.lookahead()) }

/// The file of a chart item that is one of the person's own indicators: its id is `own:<file>`.
fn own_of(spec: &Value) -> Option<&str> { spec["id"].as_str().and_then(|id| id.strip_prefix(OWN)) }
const OWN: &str = "own:";

/// One of the person's own indicators as an item of the chart: the answer of `own_run` in the shape every
/// indicator has. A mistake in the file is the item's error, so the rest of the chart still draws.
fn own_spec(h: &Arc<Host>, a: &Value, file: &str, last: usize) -> Res {
    let r = own_run(h, &json!({ "file": file, "market": a["market"], "last": last }))?;
    let id = format!("{OWN}{}", r["file"].as_str().unwrap_or(file));
    if r["ok"] != true {
        let line = r["error"]["line"].as_u64().map(|l| format!(" (line {l})")).unwrap_or_default();
        return Err(Fail::new("own", format!("{}{line}", r["error"]["message"].as_str().unwrap_or("it did not run"))));
    }
    Ok(json!({ "id": id, "name": r["label"], "label": r["label"], "code": "", "p": {}, "own": r["own"], "range": null, "levels": r["levels"], "mid": null, "unit": "", "future": 0,
        "from": r["from"], "n": r["n"], "plots": r["plots"], "value": r["value"], "vote": null, "cross": null, "file": r["file"] }))
}

/// Several indicators in one call (`list: [{id, p, on}]`): the chart's stack, or a wall of pictures. One that
/// fails gives `{error}` in its place and the rest still come. One the person hid (`hide: true`), or keeps off
/// this timeframe (`tfs: ["1h", "4h"]` without the market's), is not computed: `{hidden: true, error}` in its place.
fn many(h: &Arc<Host>, a: &Value) -> Res {
    let (k, d) = h.market(a)?;
    let last = int_or(a, "last", d.n);
    let list = a["list"].as_array().ok_or_else(|| bad("list is missing"))?;
    let of = super::figures::Why::of(h, &k, &d);
    Ok(Value::Array(list.iter().map(|s| {
        let off = s["hide"] == true || s["tfs"].as_array().map(|t| !t.iter().any(|x| x.as_str() == Some(k.tf.as_str()))).unwrap_or(false);
        if let Some(file) = own_of(s) {
            if off { return json!({ "id": s["id"], "name": words(file.trim_end_matches(".py")), "label": words(file.trim_end_matches(".py")), "hidden": true, "error": { "code": "hidden", "message": "Hidden", "detail": null } }); }
            return own_spec(h, &json!({ "market": a["market"] }), file, last).unwrap_or_else(|e| json!({ "id": s["id"], "name": words(file.trim_end_matches(".py")), "label": words(file.trim_end_matches(".py")), "error": e.json() }));
        }
        if off {
            // still named, so a list of what is on the chart can show it
            let named = s["id"].as_str().and_then(|id| find(id).ok()).map(|x| (x.name, x.label(&params(x, &s["p"]).unwrap_or_else(|_| x.defs(None)))));
            return json!({ "id": s["id"], "name": named.as_ref().map(|n| n.0), "label": named.as_ref().map(|n| n.1.clone()), "hidden": true, "error": { "code": "hidden", "message": "Hidden", "detail": null } });
        }
        compute(&d, s, last).map(|r| figures(&of, &d, r)).unwrap_or_else(|e| json!({ "id": s["id"], "error": e.json() }))
    }).collect()))
}

// ---- my own: an `Indicator` class in a Python file of the person's

/// The example a new folder starts with, and what "New" writes.
const DIP_SCORE: &str = r#"from truefill import Indicator, Param
from truefill import rsi, bollinger, ema

class DipScore(Indicator):
    bars = Param(14, min=2, max=60)
    base = Param(20, min=5, max=120)
    width = Param(2, min=0.5, max=4)
    smooth = Param(3, min=1, max=30)

    pane = True
    lines = (0, 100)

    def compute(self, price):
        strength = rsi(price, self.bars)
        band = bollinger(strength, self.base, self.width)

        # 0 is the lower band, 100 is the upper band
        score = 100 * (strength - band.low) / band.size

        return ema(score, self.smooth)

    def mark(self, score):
        return score.crossed_under(0)
"#;
const BLANK: &str = r#"from truefill import Indicator, Param
from truefill import ema

class MyIndicator(Indicator):
    bars = Param(20, min=2, max=200)

    def compute(self, price):
        return ema(price, self.bars)
"#;

/// How long a person's indicator may take before its process is stopped.
const LIMIT: Duration = Duration::from_secs(5);
/// The colours of its lines, in order.
const LINES: [&str; 6] = ["y", "u", "d", "t", "v", "i"];

/// The file of an indicator, from the bare name the screen sends. Never a path of the person's choosing.
fn own_path(h: &Host, file: &str) -> Result<PathBuf, Fail> { Ok(h.path("indicators").join(safe_name(file, ".py")?)) }

fn own_files(h: &Host) -> Vec<(String, u64)> {
    let dir = h.path("indicators");
    let mut v: Vec<(String, u64)> = std::fs::read_dir(&dir).map(|d| d.filter_map(|e| e.ok()).filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".py") && !n.starts_with('.') && !n.starts_with('_'))
        .map(|n| { let t = std::fs::metadata(dir.join(&n)).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0); (n, t) }).collect()).unwrap_or_default();
    v.sort();
    v
}

/// The person's indicator files. The first time, the folder gets the example.
fn own_list(h: &Arc<Host>) -> Res {
    if !h.path("indicators/.seeded").exists() {
        std::fs::create_dir_all(h.path("indicators"))?;
        let p = h.path("indicators/dip_score.py");
        if own_files(h).is_empty() { write_atomic(&p, DIP_SCORE.as_bytes())?; }
        std::fs::write(h.path("indicators/.seeded"), b"1")?;
    }
    Ok(json!({ "files": own_files(h).iter().map(|(f, t)| json!({ "file": f, "modified": t })).collect::<Vec<_>>() }))
}

fn own_read(h: &Arc<Host>, a: &Value) -> Res {
    let file = str_of(a, "file")?;
    let p = own_path(h, file)?;
    let code = std::fs::read_to_string(&p).map_err(|_| missing(format!("there is no indicator file {file}")))?;
    Ok(json!({ "file": p.file_name().and_then(|n| n.to_str()), "code": code }))
}

fn own_save(h: &Host, file: &str, code: &str) -> Result<PathBuf, Fail> {
    if code.len() > 1_000_000 { return Err(bad("an indicator file is at most 1 MB")); }
    let p = own_path(h, file)?;
    std::fs::create_dir_all(h.path("indicators"))?;
    write_atomic(&p, code.as_bytes())?;
    Ok(p)
}

fn own_write(h: &Arc<Host>, a: &Value) -> Res {
    let p = own_save(h, str_of(a, "file")?, str_of(a, "code")?)?;
    Ok(json!({ "file": p.file_name().and_then(|n| n.to_str()) }))
}

/// A new file: `name` (made free by adding a number), holding `code`, or the example (`example: true`), or the
/// shortest indicator there is.
fn own_new(h: &Arc<Host>, a: &Value) -> Res {
    let example = a["example"] == true;
    let stem = safe_name(a["name"].as_str().unwrap_or(if example { "dip_score" } else { "my_indicator" }), ".py")?.trim_end_matches(".py").to_string();
    let code = a["code"].as_str().unwrap_or(if example { DIP_SCORE } else { BLANK });
    let mut name = format!("{stem}.py");
    let mut k = 2;
    while h.path("indicators").join(&name).exists() { name = format!("{stem}_{k}.py"); k += 1; }
    own_save(h, &name, code)?;
    Ok(json!({ "file": name, "code": code }))
}

/// The chart's list after a file was renamed (`to`) or deleted (`None`): its item follows the file or goes.
fn on_chart(h: &Arc<Host>, file: &str, to: Option<&str>) -> Result<(), Fail> {
    let set = super::app::settings(h);
    let Some(list) = set["chart"]["indicators"].as_array() else { return Ok(()) };
    let old = format!("{OWN}{file}");
    if !list.iter().any(|s| s["id"] == old.as_str()) { return Ok(()); }
    let next: Vec<Value> = list.iter().filter_map(|s| {
        if s["id"] != old.as_str() { return Some(s.clone()); }
        to.map(|t| { let mut s = s.clone(); s["id"] = json!(format!("{OWN}{t}")); s })
    }).collect();
    super::app::call(h, "settings", "set", &json!({ "chart": { "indicators": next } })).map(|_| ())
}

/// `ind.own_rename {file, to}`: the file under another name (a name that is taken is refused). The chart follows.
fn own_rename(h: &Arc<Host>, a: &Value) -> Res {
    let (from, to) = (own_path(h, str_of(a, "file")?)?, own_path(h, str_of(a, "to")?)?);
    let name = |p: &PathBuf| p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
    if !from.exists() { return Err(missing(format!("there is no indicator file {}", name(&from)))); }
    if name(&to).starts_with('_') || name(&to) == ".py" { return Err(bad("Give it a name of letters and digits.")); }
    if from != to {
        // on a disk that does not tell A from a, another spelling of the same name is the same file: that is a rename, not a clash
        let same = name(&from).eq_ignore_ascii_case(&name(&to));
        if to.exists() && !same { return Err(bad(format!("There is already an indicator called {}.", name(&to)))); }
        std::fs::rename(&from, &to)?;
        on_chart(h, &name(&from), Some(&name(&to)))?;
    }
    Ok(json!({ "file": name(&to) }))
}

/// A mistake in the person's file, as the screen shows it: what Python said and the line of their file it
/// happened on (null when it happened nowhere in their file).
fn mistake(e: &Value, path: &str) -> Value {
    let name = path.rsplit('/').next().unwrap_or(path);
    let mine = e["file"].as_str().map(|f| f == path || f.rsplit(['/', '\\']).next() == Some(name)).unwrap_or(false);
    json!({ "type": e["type"].as_str().unwrap_or("Error"), "message": e["message"].as_str().unwrap_or("It could not be run."), "line": if mine { e["line"].clone() } else { Value::Null }, "text": if mine { e["text"].clone() } else { Value::Null } })
}

/// Ask the worker one thing about the person's file. `Ok(Err(..))` is a mistake in the file (an answer for the
/// screen); `Err(..)` is Python itself not starting.
fn ask(h: &Host, cmd: Value, path: &str) -> Result<Result<Value, Value>, Fail> {
    match h.workers.call(&cmd, LIMIT, None, &mut |_| {}) {
        Ok(a) if a["ok"] == true => Ok(Ok(a["result"].clone())),
        Ok(a) => Ok(Err(mistake(&a["error"], path))),
        Err(e) if e.code == "timeout" => Ok(Err(json!({ "type": "Timeout", "message": format!("It did not finish in {} seconds, so it was stopped. A loop that never ends is the usual cause.", LIMIT.as_secs()), "line": null, "text": null }))),
        Err(e) if e.code == "crashed" => Ok(Err(json!({ "type": "Crash", "message": e.message, "line": null, "text": null }))),
        Err(e) => Err(e),
    }
}

/// A class name as people read it: `DipScore` is "Dip score", `RSI2Fast` is "RSI2 fast".
fn words(name: &str) -> String {
    let c: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for (i, &ch) in c.iter().enumerate() {
        let new_word = i > 0 && ch.is_uppercase() && (c[i - 1].is_lowercase() || c[i - 1].is_ascii_digit() || (c[i - 1].is_uppercase() && c.get(i + 1).is_some_and(|n| n.is_lowercase())));
        if ch == '_' { if !out.ends_with(' ') && !out.is_empty() { out.push(' '); } continue; }
        if new_word && !out.ends_with(' ') { out.push(' '); }
        // a word after the first starts small, unless it is an abbreviation (the next letter is a capital too)
        let abbr = ch.is_uppercase() && c.get(i + 1).map_or(i > 0 && c[i - 1].is_uppercase(), |n| n.is_uppercase() || n.is_ascii_digit());
        if new_word && !abbr { out.extend(ch.to_lowercase()); } else { out.push(ch); }
    }
    out
}

/// Run the person's indicator on a market: `{file, code?, market?, last?}`. `code` is saved to the file first
/// (the screen sends it as the person types). The answer draws like any indicator (`plots`, `value`, `own`,
/// `levels`, `from`, `n`), with `marks` (the bars its `mark()` picked, counted from `from`), `after` (what price
/// did after those bars: see [`after`]) and `params` (its `Param` numbers and where they sit in the code).
/// A mistake in the file is an answer too: `{ok: false, error: {type, message, line, text}}`.
fn own_run(h: &Arc<Host>, a: &Value) -> Res {
    let file = str_of(a, "file")?;
    let p = match a["code"].as_str() { Some(code) => own_save(h, file, code)?, None => own_path(h, file)? };
    if !p.exists() { return Err(missing(format!("there is no indicator file {file}"))); }
    let (k, d) = h.market(a)?;
    let (name, path) = (p.file_name().and_then(|n| n.to_str()).unwrap_or(file).to_string(), p.display().to_string());
    let fail = |e: Value, params: Value| Ok(json!({ "file": name, "ok": false, "error": e, "params": params }));
    let about = match ask(h, json!({ "cmd": "describe", "file": path }), &path)? { Ok(v) => v, Err(e) => return fail(e, json!([])) };
    let Some(cls) = about["indicators"].as_array().and_then(|l| l.first()).cloned() else {
        return fail(json!({ "type": "LookupError", "message": "This file has no Indicator class. Write one: class MyIndicator(Indicator), with compute(self, price).", "line": null, "text": null }), json!([]));
    };
    let data = h.dataset(&k)?;
    let out = match ask(h, json!({ "cmd": "draw", "file": path, "data": data.display().to_string(), "name": cls["name"] }), &path)? { Ok(v) => v, Err(e) => return fail(e, cls["params"].clone()) };
    let from = d.n.saturating_sub(int_or(a, "last", d.n));
    let cut = |y: &Value| -> Vec<Value> { y.as_array().map(|s| s.iter().skip(from).cloned().collect()).unwrap_or_default() };
    let lines = out["lines"].as_array().cloned().unwrap_or_default();
    let plots: Vec<Value> = lines.iter().enumerate().map(|(i, l)| json!({ "k": "l", "y": cut(&l["y"]), "col": LINES[i % LINES.len()], "w": if i == 0 { 2.0 } else { 1.8 }, "name": l["name"] })).collect();
    let marks: Vec<usize> = out["marks"].as_array().map(|m| m.iter().filter_map(|x| x.as_u64().map(|i| i as usize)).filter(|i| *i < d.n).collect()).unwrap_or_default();
    Ok(json!({ "file": name, "ok": true, "name": out["name"], "label": words(out["name"].as_str().unwrap_or("")), "own": out["pane"] == true, "levels": out["levels"], "range": null, "unit": "",
        "plots": plots, "value": lines.first().map(|l| cut(&l["y"])).unwrap_or_default(), "lines": lines.iter().map(|l| l["name"].clone()).collect::<Vec<_>>(),
        "marks": marks.iter().filter(|i| **i >= from).map(|i| i - from).collect::<Vec<_>>(), "marked": out["marks"].as_array().map(|m| !m.is_empty()).unwrap_or(false),
        "after": after(&d, &marks, 0), "from": from, "n": d.n - from, "params": cls["params"], "values": out["params"], "doc": cls["doc"] }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Data { truefill_core::dataset::from_bytes(include_bytes!("../../assets/sample_sol_lighter_1h.tfd")).unwrap().0 }
    /// The sample and the series eleven indicators read, which it does not have: made up here, other figures each bar.
    fn sample_with_series() -> Data {
        let d = sample();
        let (n, mut seed) = (d.n, 904u64);
        let mut around = |mid: f64, reach: f64| -> Vec<f64> {
            (0..n).map(|_| {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                mid + reach * (((seed >> 33) % 2_001) as f64 / 1_000.0 - 1.0)
            }).collect()
        };
        let c2: Vec<f64> = around(1.0, 0.001).iter().zip(&d.c).map(|(gap, c)| gap * c).collect();
        let (f2, oi, ls, top) = (around(0.0, 0.002), around(1e7, 1e6), around(60.0, 10.0), around(55.0, 10.0));
        let (buy, sell, pr) = (around(3e5, 2e5), around(3e5, 2e5), around(-0.03, 0.05));
        d.with("c2", c2).with("f2", f2).with("oi", oi).with("ls", ls).with("top", top).with("buy", buy).with("sell", sell).with("pr", pr)
    }
    fn events(d: &Data, id: &str, ask: Value) -> Vec<usize> {
        let v = compute(d, &json!({ "id": id, "cross": ask }), d.n).unwrap();
        v["cross"]["events"].as_array().map(|a| a.iter().map(|x| x.as_u64().unwrap() as usize).collect()).unwrap_or_default()
    }

    /// An alert that can be turned on must be able to ring: Supertrend's and, going up, Donchian's never did.
    #[test]
    fn every_indicator_with_an_alert_rings_both_ways() {
        let d = sample_with_series();
        let mut silent = Vec::new();
        for x in registry().list.iter().filter(|x| !x.lookahead()) {
            let v = compute(&d, &json!({ "id": x.id, "cross": {} }), d.n).unwrap();
            if v["cross"].is_null() { assert!(v["plots"].as_array().unwrap().iter().all(|p| p["y"].is_null()), "{} has a line and no alert", x.id); continue; }
            // in its own pane the level is the person's: the middle of what it did on this market
            let mut q: Vec<f64> = v["value"].as_array().unwrap().iter().filter_map(|y| y.as_f64()).collect();
            q.sort_by(|a, b| a.total_cmp(b));
            let level = if x.o.own { json!(q[q.len() / 2]) } else { Value::Null };
            for dir in [1, -1] {
                let n = events(&d, x.id, json!({ "dir": dir, "level": level })).len();
                if n < 3 { silent.push(format!("{} {}: {n} times in {} bars", x.id, if dir > 0 { "up" } else { "down" }, d.n)); }
            }
        }
        assert!(silent.is_empty(), "alerts that do not ring:\n{}", silent.join("\n"));
    }

    /// The bell says "the price crossed above X": what it rang for has to be that.
    #[test]
    fn a_crossing_is_what_the_words_say() {
        let d = sample();
        // a stop that changes sides is crossed by the bar that turns it, and at no other time
        for id in ["super", "chand", "psar"] {
            let r = find(id).unwrap().run(&d, None);
            let side = r.vote(&d).unwrap();
            for dir in [1i8, -1] {
                let turns: Vec<usize> = (1..d.n).filter(|&i| r.val(&d, i - 1).is_finite() && side[i] == dir && side[i - 1] == -dir).collect();
                assert_eq!(events(&d, id, json!({ "dir": dir })), turns, "{id} {dir}");
            }
        }
        // one with a top and a bottom: over the top going up, under the bottom going down
        for (id, top, bottom) in [("bb", 1, 2), ("env", 1, 2), ("kelt", 1, 2), ("starc", 1, 2), ("vwapb", 1, 2), ("pday", 1, 2), ("pweek", 1, 2), ("orng", 1, 2)] {
            let r = find(id).unwrap().run(&d, None);
            let (up, down) = (events(&d, id, json!({ "dir": 1 })), events(&d, id, json!({ "dir": -1 })));
            assert!(up.iter().all(|&i| d.c[i] > r.e[top].at(i) && d.c[i - 1] <= r.e[top].at(i - 1)), "{id} up");
            assert!(down.iter().all(|&i| d.c[i] < r.e[bottom].at(i) && d.c[i - 1] >= r.e[bottom].at(i - 1)), "{id} down");
        }
        // Donchian's is a close over every high of the 20 bars before it
        for i in events(&d, "donch", json!({ "dir": 1 })) { assert!(d.h[i - 20..i].iter().all(|h| d.c[i] > *h), "bar {i}"); }
        for i in events(&d, "donch", json!({ "dir": -1 })) { assert!(d.l[i - 20..i].iter().all(|l| d.c[i] < *l), "bar {i}"); }
        // one with several lines is watched at its first, and the sheet says that it is
        let r = find("alli").unwrap().run(&d, None);
        for i in events(&d, "alli", json!({ "dir": 1 })) { assert!(d.c[i] > r.e[0].at(i) && d.c[i - 1] <= r.e[0].at(i - 1), "bar {i}"); }
        let first = |id: &str| compute(&d, &json!({ "id": id, "cross": { "dir": 1 } }), d.n).unwrap()["cross"]["first"] == true;
        assert!(first("alli") && !first("sma") && !first("bb") && !first("rsi"));
        // in its own pane it is the figure the sheet shows that crosses (PPO draws its bars first)
        let v = compute(&d, &json!({ "id": "ppo", "cross": { "dir": 1, "level": 0.0 } }), d.n).unwrap();
        let y = v["value"].as_array().unwrap();
        for i in v["cross"]["events"].as_array().unwrap().iter().map(|i| i.as_u64().unwrap() as usize) { assert!(y[i].as_f64().unwrap() > 0.0 && y[i - 1].as_f64().unwrap() <= 0.0); }
    }
}
