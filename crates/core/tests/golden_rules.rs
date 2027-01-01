//! Rules and combinations against the design: the twelve ready-made sets (all rules, most rules, each rule alone,
//! search and unseen stretches, the signal bar by bar) and the 16 x 16 pair table.

mod common;
use common::{close, golden, sol};
use serde_json::Value;
use truefill_core::engine::{Market, Report};
use truefill_core::rules::{self, Rule, TradeCfg};

const Q: TradeCfg = TradeCfg { stop: Some(0.02), take: Some(0.04), exit: false };

fn same_res(what: &str, r: &Report, w: &Value, bad: &mut Vec<String>) {
    let ok = close(r.net, w["net"].as_f64().unwrap()) && r.n as u64 == w["n"].as_u64().unwrap() && close(r.dd, w["dd"].as_f64().unwrap())
        && close(r.win, w["win"].as_f64().unwrap()) && close(r.fees, w["fees"].as_f64().unwrap());
    if !ok { bad.push(format!("{what}: {:.2} / {} dd {:.6}, want {} / {} dd {}", r.net, r.n, r.dd, w["net"], w["n"], w["dd"])); }
}

fn check_rule(what: &str, r: &Rule, w: &Value, bad: &mut Vec<String>) {
    if r.id != w["id"].as_str().unwrap() || r.way.key() != w["way"].as_str().unwrap() { bad.push(format!("{what}: rule {} {}", r.id, r.way.key())); }
    if r.say() != w["say"].as_str().unwrap() { bad.push(format!("{what}: says {:?}, want {}", r.say(), w["say"])); }
    if r.py() != w["py"].as_str().unwrap() { bad.push(format!("{what}: python {:?}, want {}", r.py(), w["py"])); }
}

/// The bot has the average the rule was tested with: `busy(1.5)` alone is the one of 20 bars.
#[test]
fn a_volume_rule_writes_its_average() {
    let py = |n| Rule::busy(1.5, n).unwrap().py();
    assert_eq!((py(None), py(Some(20.0)), py(Some(100.0))), ("busy(1.5)".to_string(), "busy(1.5)".to_string(), "busy(1.5, 100)".to_string()));
    let (d, _) = sol();
    assert_ne!(Rule::busy(1.5, Some(5.0)).unwrap().read(&d), Rule::busy(1.5, None).unwrap().read(&d), "the two averages are the same rule here, so the test shows nothing");
}

#[test]
fn ready_made_sets() {
    let (d, fund) = sol();
    let g = golden("combos.json");
    let m = || Market::of(&d, &fund);
    let mut bad = Vec::new();
    let sets = rules::ready_made();
    let want = g["sets"].as_array().unwrap();
    assert_eq!(sets.len(), want.len());
    for ((name, rs, w1), w) in sets.iter().zip(want) {
        assert_eq!(*name, w["name"].as_str().unwrap());
        assert_eq!(*w1, w["w"].as_str().unwrap());
        for (r, x) in rs.iter().zip(w["rules"].as_array().unwrap()) { check_rule(name, r, x, &mut bad); }
        let votes: Vec<Vec<i8>> = rs.iter().map(|r| r.read(&d)).collect();
        let gate: Vec<bool> = rs.iter().map(|r| r.way.gate()).collect();
        for (j, v) in votes.iter().enumerate() {
            let x: Vec<i64> = w["votes"][j].as_array().unwrap().iter().map(|q| q.as_i64().unwrap()).collect();
            if let Some(i) = (0..d.n).find(|i| v[*i] as i64 != x[*i]) { bad.push(format!("{name}: vote of rule {j} at bar {i} is {}, want {}", v[i], x[i])); }
            assert_eq!(gate[j], w["gate"][j].as_bool().unwrap());
        }
        let all = rules::join(&votes, &gate, d.n, true);
        let sig: Vec<i64> = w["sig"].as_array().unwrap().iter().map(|q| q.as_i64().unwrap()).collect();
        if let Some(i) = (0..d.n).find(|i| all[*i] as i64 != sig[*i]) { bad.push(format!("{name}: signal at bar {i} is {}, want {}", all[i], sig[i])); }
        same_res(&format!("{name} all"), &rules::trade(m(), &all, Q, 300, d.n), &w["all"], &mut bad);
        same_res(&format!("{name} search"), &rules::trade(m(), &all, Q, 300, 7200), &w["search"], &mut bad);
        same_res(&format!("{name} unseen"), &rules::trade(m(), &all, Q, 7200, d.n), &w["unseen"], &mut bad);
        let most = rules::join(&votes, &gate, d.n, false);
        same_res(&format!("{name} most"), &rules::trade(m(), &most, Q, 300, d.n), &w["most"], &mut bad);
        for (j, v) in votes.iter().enumerate() {
            if gate[j] { assert!(w["alone"][j].is_null()); continue; }
            let one = rules::join(&[v.clone()], &[false], d.n, true);
            same_res(&format!("{name} rule {j} alone"), &rules::trade(m(), &one, Q, 300, d.n), &w["alone"][j], &mut bad);
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn pair_table() {
    let (d, fund) = sol();
    let g = golden("combos.json");
    let k = rules::pair_rules();
    let mut bad = Vec::new();
    for (r, x) in k.iter().zip(g["pairs"]["k"].as_array().unwrap()) { check_rule("pair rule", r, x, &mut bad); }
    let v: Vec<Vec<i8>> = k.iter().map(|r| r.read(&d)).collect();
    let rows = g["pairs"]["m"].as_array().unwrap();
    assert_eq!(rows.len(), 136);
    for w in rows {
        let (i, j) = (w[0].as_u64().unwrap() as usize, w[1].as_u64().unwrap() as usize);
        let votes = if i == j { vec![v[i].clone()] } else { vec![v[i].clone(), v[j].clone()] };
        let s = rules::join(&votes, &vec![false; votes.len()], d.n, true);
        let a = rules::trade(Market::of(&d, &fund), &s, Q, 300, d.n);
        let u = rules::trade(Market::of(&d, &fund), &s, Q, 7200, d.n);
        let ok = close(a.net, w[2].as_f64().unwrap()) && a.n as u64 == w[3].as_u64().unwrap() && close(u.net, w[4].as_f64().unwrap()) && u.n as u64 == w[5].as_u64().unwrap()
            && close(rules::same(&v[i], &v[j]), w[6].as_f64().unwrap());
        if !ok { bad.push(format!("{} x {}: {:.2} / {}, unseen {:.2} / {}, same {:.4}; want {}", k[i].id, k[j].id, a.net, a.n, u.net, u.n, rules::same(&v[i], &v[j]), w)); }
    }
    assert!(bad.is_empty(), "{} of 136 differ\n{}", bad.len(), bad.join("\n"));
}
