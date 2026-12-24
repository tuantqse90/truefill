//! Every indicator against the design's reference (`golden/out/ind.json`): each plot, the vote, the value.
//! `TF_CAT=trend cargo test --test golden_ind -- --nocapture` checks one group.

mod common;

use common::{close, golden, ind_data, series};
use serde_json::Value;
use truefill_core::{registry, Plot};

fn cmp_series(what: &str, got: Option<&Vec<f64>>, want: &Value, out: &mut Vec<String>) {
    if want.is_null() { return; }
    let w = series(want);
    let Some(g) = got else { out.push(format!("{what}: missing")); return; };
    if g.len() != w.len() { out.push(format!("{what}: length {} want {}", g.len(), w.len())); return; }
    for i in 0..w.len() {
        if !close(g[i], w[i]) { out.push(format!("{what}[{i}]: {} want {}", g[i], w[i])); return; }
    }
}

fn cmp_plot(i: usize, g: &Plot, w: &Value, out: &mut Vec<String>) {
    let p = |s: &str| format!("plot {i} {s}");
    let k = w["k"].as_str().unwrap_or("");
    let gk = if g.k == 'x' { String::new() } else { g.k.to_string() };
    if gk != k { out.push(format!("plot {i}: kind {} want {k}", g.k)); return; }
    cmp_series(&p("y"), g.y.as_ref(), &w["y"], out);
    cmp_series(&p("a"), g.a.as_ref(), &w["a"], out);
    if k != "b" { cmp_series(&p("b"), g.b.as_ref(), &w["b"], out); }
    cmp_series(&p("o"), g.o.as_ref(), &w["o"], out);
    cmp_series(&p("h"), g.h.as_ref(), &w["h"], out);
    cmp_series(&p("l"), g.l.as_ref(), &w["l"], out);
    if k == "c" { cmp_series(&p("close"), g.cl.as_ref(), &w["c"], out); }
    else if let Some(c) = w["c"].as_str() { if g.col.as_deref() != Some(c) { out.push(format!("{}: {:?} want {c}", p("colour"), g.col)); } }
    if let Some(cb) = w["cb"].as_str() {
        match &g.cb {
            None => out.push(p("colour per bar: missing")),
            Some(s) => {
                let (a, b): (Vec<char>, Vec<char>) = (s.chars().collect(), cb.chars().collect());
                if a.len() != b.len() { out.push(format!("{}: length {} want {}", p("colour per bar"), a.len(), b.len())); }
                else if let Some(j) = (0..a.len()).find(|j| b[*j] != '?' && a[*j] != b[*j]) { out.push(format!("{}[{j}]: {:?} want {:?}", p("colour per bar"), a[j], b[j])); }
            }
        }
    }
    let num = |name: &str, got: Option<f64>, key: &str, out: &mut Vec<String>| {
        if let Some(x) = w[key].as_f64() { if !got.map(|g| close(g, x)).unwrap_or(false) { out.push(format!("{}: {:?} want {x}", p(name), got)); } }
    };
    num("width", g.w, "w", out);
    num("opacity", g.al, if k == "h" { "alpha" } else { "al" }, out);
    num("radius", g.r, "r", out);
    num("base", g.base, "base", out);
    if w["st"].as_f64().unwrap_or(0.0) != 0.0 || w["st"].as_bool().unwrap_or(false) { if !g.st { out.push(p("step: missing")); } }
    if w["dash"].as_f64().unwrap_or(0.0) != 0.0 || w["dash"].as_bool().unwrap_or(false) { if !g.dash { out.push(p("dash: missing")); } }
    if k == "a" && (w["lo"].as_f64().unwrap_or(0.0) != 0.0 || w["lo"].as_bool().unwrap_or(false)) && !g.lo { out.push(p("to bottom: missing")); }
    if let Some(m) = w["m"].as_array() {
        if m.len() != g.m.len() { out.push(format!("{}: {} want {}", p("markers"), g.m.len(), m.len())); }
        else { for (j, x) in m.iter().enumerate() {
            let (a, y, s) = (x[0].as_f64().unwrap() as usize, x[1].as_f64().unwrap_or(f64::NAN), x[2].as_f64().unwrap() as i8);
            if g.m[j].0 != a || !close(g.m[j].1, y) || g.m[j].2 != s { out.push(format!("{}[{j}]: {:?} want {:?}", p("markers"), g.m[j], (a, y, s))); break; }
        } }
    }
    if k == "b" { if let Some(b) = w["b"].as_array() {
        if b.len() != g.bx.len() { out.push(format!("{}: {} want {}", p("boxes"), g.bx.len(), b.len())); }
        else { for (j, x) in b.iter().enumerate() {
            let q = &g.bx[j];
            let okk = close(q.0, x[0].as_f64().unwrap()) && close(q.1, x[1].as_f64().unwrap()) && close(q.2, x[2].as_f64().unwrap()) && close(q.3, x[3].as_f64().unwrap())
                && q.4 == x[4].as_str().unwrap_or("") && q.5 == x[5].as_str().unwrap_or("");
            if !okk { out.push(format!("{}[{j}]: {:?} want {}", p("boxes"), q, x)); break; }
        } }
    } }
    if let Some(s) = w["s"].as_array() {
        if s.len() != g.sg.len() { out.push(format!("{}: {} want {}", p("segments"), g.sg.len(), s.len())); }
        else { for (j, x) in s.iter().enumerate() {
            let q = &g.sg[j];
            let okk = close(q.0, x[0].as_f64().unwrap()) && close(q.1, x[1].as_f64().unwrap()) && close(q.2, x[2].as_f64().unwrap()) && close(q.3, x[3].as_f64().unwrap())
                && q.4 == x[4].as_str().unwrap_or("") && x[5].as_f64().map(|v| close(q.5, v)).unwrap_or(true);
            if !okk { out.push(format!("{}[{j}]: {:?} want {}", p("segments"), q, x)); break; }
        } }
    }
    if k == "z" { if let Some(z) = w["z"].as_array() {
        if z.len() != g.zs.len() { out.push(format!("{}: {} want {}", p("levels"), g.zs.len(), z.len())); }
        else { for (j, x) in z.iter().enumerate() {
            let q = &g.zs[j];
            let okk = close(q.0, x[0].as_f64().unwrap()) && q.1 == x[1].as_str().unwrap_or("") && q.2 == x[2].as_str().unwrap_or("") && q.3 == x[3].as_f64().unwrap_or(0.0) as usize;
            if !okk { out.push(format!("{}[{j}]: {:?} want {}", p("levels"), q, x)); break; }
        } }
    } }
    if k == "p" {
        let q = w["q"].as_array().unwrap();
        if q.len() != g.q.len() { out.push(format!("{}: {} rows want {}", p("profile"), g.q.len(), q.len())); }
        else if let Some(j) = (0..q.len()).find(|j| !close(g.q[*j].0, q[*j][0].as_f64().unwrap()) || !close(g.q[*j].1, q[*j][1].as_f64().unwrap())) { out.push(format!("{}[{j}]: {:?} want {}", p("profile"), g.q[j], q[j])); }
        match g.prof {
            Some(f) => if !close(f.0, w["plo"].as_f64().unwrap()) || !close(f.1, w["z"].as_f64().unwrap()) || f.2 != w["pa"].as_f64().unwrap() as usize || f.3 != w["pb"].as_f64().unwrap() as usize { out.push(format!("{}: {:?}", p("profile frame"), f)); },
            None => out.push(p("profile frame: missing")),
        }
    }
}

#[test]
fn indicators_match_the_reference() {
    let g = golden("ind.json");
    let list = golden("ind_list.json");
    let d = ind_data(&g);
    let only = std::env::var("TF_CAT").ok();
    let reg = registry();
    let (mut ok, mut missing, mut bad) = (0, Vec::new(), Vec::new());
    for m in list["list"].as_array().unwrap() {
        let (id, cat) = (m["id"].as_str().unwrap(), m["cat"].as_str().unwrap());
        if cat == "book" { continue; }
        if let Some(o) = &only { if o != cat { continue; } }
        let Some(x) = reg.get(id) else { missing.push(id.to_string()); continue; };
        let mut out = Vec::new();
        let r = x.run(&d, None);
        let w = &g["ind"][id];
        let wp = w["plots"].as_array().unwrap();
        if wp.len() != r.e.len() { out.push(format!("{} plots want {}", r.e.len(), wp.len())); }
        else { for (i, e) in r.e.iter().enumerate() { cmp_plot(i, e, &wp[i], &mut out); } }
        // the vote on every bar
        match (r.vote(&d), w["vote"].as_array()) {
            (None, None) => {}
            (Some(a), Some(b)) => { if let Some(j) = (0..b.len()).find(|j| a[*j] as i64 != b[*j].as_i64().unwrap()) { out.push(format!("vote[{j}]: {} want {}", a[j], b[j])); } }
            (a, b) => out.push(format!("vote: {} want {}", if a.is_some() { "some" } else { "none" }, if b.is_some() { "some" } else { "none" })),
        }
        // the value, its label, the Python call, the options the UI reads
        let v = r.val(&d, d.n - 1);
        if !close(v, w["val"].as_f64().unwrap_or(f64::NAN)) { out.push(format!("value: {v} want {}", w["val"])); }
        let chk = |name: &str, got: String, want: &Value, out: &mut Vec<String>| { if Some(got.as_str()) != want.as_str() { out.push(format!("{name}: {got:?} want {want}")); } };
        chk("label", x.label(&r.p), &m["label"], &mut out);
        chk("code", x.code(&r.p), &m["code"], &mut out);
        chk("fmt", truefill_core::ind::fmt(v, x.o.u), &m["fmt"], &mut out);
        chk("name", x.name.to_string(), &m["name"], &mut out);
        chk("py", x.py.to_string(), &m["py"], &mut out);
        chk("sentence", x.w.to_string(), &m["w"], &mut out);
        if (x.o.own as i64) != m["own"].as_i64().unwrap_or(0) { out.push(format!("own pane: {}", x.o.own)); }
        if x.o.mid != m["mid"].as_f64() { out.push(format!("mid: {:?} want {}", x.o.mid, m["mid"])); }
        if x.o.u != m["u"].as_str().unwrap_or("") { out.push(format!("unit: {:?} want {}", x.o.u, m["u"])); }
        if x.o.src != m["src"].as_str().unwrap_or("") { out.push(format!("source: {:?} want {}", x.o.src, m["src"])); }
        if x.o.fut as i64 != m["fut"].as_i64().unwrap_or(0) { out.push(format!("future bars: {} want {}", x.o.fut, m["fut"])); }
        let lv: Vec<f64> = m["lv"].as_array().map(|a| a.iter().map(|v| v.as_f64().unwrap()).collect()).unwrap_or_default();
        if x.o.lv != lv { out.push(format!("levels: {:?} want {:?}", x.o.lv, lv)); }
        let rg = m["rg"].as_array().map(|a| (a[0].as_f64().unwrap(), a[1].as_f64().unwrap()));
        if x.o.rg != rg { out.push(format!("range: {:?} want {:?}", x.o.rg, rg)); }
        let wprm = m["prm"].as_array().unwrap();
        if wprm.len() != x.prm.len() { out.push(format!("{} parameters want {}", x.prm.len(), wprm.len())); }
        else { for (q, wq) in x.prm.iter().zip(wprm) {
            let same = if wq[3].is_array() { q.key == wq[0].as_str().unwrap() && q.label == wq[1].as_str().unwrap() && q.choices.len() == wq[3].as_array().unwrap().len() }
                else { q.key == wq[0].as_str().unwrap() && q.label == wq[1].as_str().unwrap() && close(q.min, wq[3].as_f64().unwrap()) && close(q.max, wq[4].as_f64().unwrap()) && close(q.step, wq[5].as_f64().unwrap()) };
            if !same { out.push(format!("parameter {}: {:?} want {}", q.key, q, wq)); }
        } }
        if out.is_empty() { ok += 1; } else { bad.push(format!("{id}: {}", out.join("; "))); }
    }
    println!("match {ok}, differ {}, not ported {}", bad.len(), missing.len());
    for b in &bad { println!("  DIFFER {b}"); }
    if !missing.is_empty() { println!("  NOT PORTED {}", missing.join(" ")); }
    assert!(bad.is_empty(), "{} indicators differ from the reference", bad.len());
    if std::env::var("TF_ALLOW_MISSING").is_err() { assert!(missing.is_empty(), "{} indicators are not ported", missing.len()); }
}

/// The figures of other venues an indicator reads, and the venue its page names: one without the other would leave a tile empty
/// with no reason given.
#[test]
fn one_that_reads_another_venue_names_it() {
    use truefill_core::ind::{needs, thirty_days};
    let reads: Vec<&str> = registry().list.iter().filter(|x| needs(x.id).is_some()).map(|x| x.id).collect();
    let names: Vec<&str> = registry().list.iter().filter(|x| !x.o.src.is_empty()).map(|x| x.id).collect();
    assert_eq!(reads, names);
    assert_eq!(reads.len(), 11);
    assert_eq!(registry().list.iter().filter(|x| thirty_days(x.id)).count(), 5);
}
