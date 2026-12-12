//! One market's bars and extra series as bytes: how the app hands data to a bot's process.
//!
//! Layout: `TFD1`, a little-endian `u32` header length, the header as JSON
//! (`{"n": bars, "cols": ["t", "o", "h", "l", "c", "v", "f", …], "meta": {...}}`), then each column as `n`
//! little-endian `f64`. Time is milliseconds; `f` is funding in percent per bar.

use serde_json::{json, Value};

use crate::Data;

const MAGIC: &[u8; 4] = b"TFD1";
const BASE: [&str; 6] = ["t", "o", "h", "l", "c", "v"];

pub fn to_bytes(d: &Data, meta: &Value) -> Vec<u8> {
    let mut cols: Vec<String> = BASE.iter().map(|s| s.to_string()).collect();
    cols.extend(d.x.keys().cloned());
    let head = serde_json::to_vec(&json!({ "n": d.n, "cols": cols, "meta": meta })).expect("header is JSON");
    let mut out = Vec::with_capacity(8 + head.len() + cols.len() * d.n * 8);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(head.len() as u32).to_le_bytes());
    out.extend_from_slice(&head);
    let mut put = |s: &mut dyn Iterator<Item = f64>| { for x in s { out.extend_from_slice(&x.to_le_bytes()); } };
    put(&mut d.t.iter().map(|t| *t as f64));
    for s in [&d.o, &d.h, &d.l, &d.c, &d.v] { put(&mut (0..d.n).map(|i| s.get(i).copied().unwrap_or(f64::NAN))); }
    for s in d.x.values() { put(&mut (0..d.n).map(|i| s.get(i).copied().unwrap_or(f64::NAN))); }
    out
}

pub fn from_bytes(b: &[u8]) -> Result<(Data, Value), String> {
    if b.len() < 8 || &b[..4] != MAGIC { return Err("not a Truefill dataset".into()); }
    let hl = u32::from_le_bytes([b[4], b[5], b[6], b[7]]) as usize;
    if b.len() < 8 + hl { return Err("dataset header is cut short".into()); }
    let head: Value = serde_json::from_slice(&b[8..8 + hl]).map_err(|e| format!("dataset header: {e}"))?;
    let n = head["n"].as_u64().ok_or("dataset header has no bar count")? as usize;
    let cols: Vec<String> = head["cols"].as_array().ok_or("dataset header has no columns")?.iter().filter_map(|c| c.as_str().map(String::from)).collect();
    let body = &b[8 + hl..];
    if body.len() < cols.len() * n * 8 { return Err(format!("dataset is cut short: {} columns of {} bars need {} bytes, found {}", cols.len(), n, cols.len() * n * 8, body.len())); }
    let col = |k: usize| -> Vec<f64> { (0..n).map(|i| { let p = (k * n + i) * 8; f64::from_le_bytes(body[p..p + 8].try_into().unwrap()) }).collect() };
    let mut d = Data::default();
    d.n = n;
    for (k, name) in cols.iter().enumerate() {
        let s = col(k);
        match name.as_str() {
            "t" => d.t = s.iter().map(|x| *x as i64).collect(),
            "o" => d.o = s,
            "h" => d.h = s,
            "l" => d.l = s,
            "c" => d.c = s,
            "v" => d.v = s,
            _ => { d.x.insert(name.clone(), s); }
        }
    }
    if d.t.len() != n || d.c.len() != n { return Err("dataset has no time or close column".into()); }
    for s in [&mut d.o, &mut d.h, &mut d.l, &mut d.v] { if s.len() != n { *s = vec![f64::NAN; n]; } }
    Ok((d, head["meta"].clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let d = Data::new(vec![0, 3_600_000], vec![1.0, 2.0], vec![1.5, 2.5], vec![0.5, 1.5], vec![1.2, 2.2], vec![10.0, f64::NAN]).with("f", vec![0.001, -0.002]);
        let (e, meta) = from_bytes(&to_bytes(&d, &json!({ "symbol": "SOL" }))).unwrap();
        assert_eq!((e.n, e.t.clone(), e.c.clone()), (2, d.t.clone(), d.c.clone()));
        assert_eq!(e.x["f"], d.x["f"]);
        assert!(e.v[1].is_nan());
        assert_eq!(meta["symbol"], "SOL");
        assert!(from_bytes(b"nope").is_err());
    }
}
