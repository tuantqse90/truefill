//! Shared by the golden tests: reading `golden/out/*.json` (written by `node golden/export.mjs`).
#![allow(dead_code)]

use std::path::PathBuf;

use serde_json::Value;
use truefill_core::Data;

pub fn golden(name: &str) -> Value {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../golden/out").join(name);
    let s = std::fs::read_to_string(&p).unwrap_or_else(|_| panic!("{} is missing: run `node golden/export.mjs` in packages/truefill", p.display()));
    serde_json::from_str(&s).expect("golden file is JSON")
}

/// A JSON array of numbers and nulls as a series (null = NaN).
pub fn series(v: &Value) -> Vec<f64> {
    v.as_array().map(|a| a.iter().map(|x| x.as_f64().unwrap_or(f64::NAN)).collect()).unwrap_or_default()
}

/// The 1,200 hour dataset every indicator reference was computed on.
pub fn ind_data(g: &Value) -> Data {
    let d = &g["data"];
    let t: Vec<i64> = series(&d["t"]).iter().map(|x| *x as i64).collect();
    let mut o = Data::new(t, series(&d["o"]), series(&d["h"]), series(&d["l"]), series(&d["c"]), series(&d["v"]));
    for (k, v) in d["x"].as_object().unwrap() { o.x.insert(k.clone(), series(v)); }
    o
}

/// The full SOL H1 dataset: bars, funding in percent per bar, volume in coins.
pub fn sol() -> (Data, Vec<f64>) {
    let g = golden("sol_h1.json");
    let rows: Vec<[f64; 5]> = g["bars"].as_array().unwrap().iter().map(|r| { let a = series(r); [a[0], a[1], a[2], a[3], a[4]] }).collect();
    let fund = series(&g["fund"]);
    let vol = series(&g["vol"]);
    let c: Vec<f64> = rows.iter().map(|r| r[4]).collect();
    let v: Vec<f64> = (0..rows.len()).map(|i| vol.get(i).copied().unwrap_or(f64::NAN) * 1000.0 / c[i]).collect();
    (Data::from_rows(&rows, Some(v)).with("f", fund.clone()), fund)
}

pub fn close(a: f64, b: f64) -> bool {
    if a.is_nan() && b.is_nan() { return true; }
    if a.is_nan() != b.is_nan() { return false; }
    let d = (a - b).abs();
    d <= 1e-9 * a.abs().max(b.abs()).max(1.0)
}
