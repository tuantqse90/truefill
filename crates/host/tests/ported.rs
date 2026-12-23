//! A bot brought over from another tester: what the app says about a package its Python does not have, and about orders
//! that were meant as a share of the balance. It needs the package's Python environment (`.venv`).

use std::path::PathBuf;

use serde_json::{json, Value};
use truefill_host::cmd::bots::explain;
use truefill_host::{dispatch, Config, Host};

fn python() -> PathBuf {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(if cfg!(windows) { "../../.venv/Scripts/python.exe" } else { "../../.venv/bin/python" });
    assert!(p.exists(), "the test runs bots: make the Python environment first (README.md, Build and run)");
    p
}

/// The quick start of backtesting.py as a bot of ours, with the size it is given.
fn cross(size: &str) -> String {
    format!("from truefill import Bot, sma, cross_up, cross_down\n\n\nclass Cross(Bot):\n    def on_bar(self, bar):\n        fast, slow = sma(10), sma(20)\n        if cross_up(fast, slow):\n            self.buy({size})\n        elif cross_down(fast, slow):\n            self.sell({size})\n")
}

#[test]
fn a_package_that_is_not_there_is_not_called_missing_from_the_computer() {
    let said = |m: &str| explain(&json!({ "type": "ModuleNotFoundError", "message": format!("No module named '{m}'"), "line": 1, "file": "x.py" }), "x.py", false);
    let e = said("pandas");
    assert_eq!(e["short"], "There is no module pandas");
    let means = e["means"].as_str().unwrap();
    assert!(means.contains("Truefill's own Python") && !means.contains("this Mac"), "{means}");
    for (m, name) in [("backtesting", "backtesting.py"), ("freqtrade.vendor", "Freqtrade"), ("AlgorithmImports", "QuantConnect")] {
        assert_eq!(said(m)["short"], format!("This bot is written for {name}"));
        assert!(said(m)["means"].as_str().unwrap().contains("Copy for AI"));
    }
}

#[test]
fn orders_of_a_dollar_are_counted_and_shares_are_not() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ported-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let h = Host::open(Config { root: root.clone(), python: python(), pythonpath: None }).expect("the data folder can be made");
    std::fs::create_dir_all(root.join("bots")).unwrap();
    let mut run = |file: &str, size: &str| {
        std::fs::write(root.join("bots").join(file), cross(size)).unwrap();
        let a = dispatch(&h, "test.run", json!({ "file": file }));
        assert!(a["ok"] == true, "{a}");
        (a["result"]["all"]["n"].clone(), a["result"]["tiny"].clone())
    };
    let (n, tiny) = run("half_a_dollar.py", "0.5");
    assert!(n.as_u64().unwrap() > 100);
    assert_eq!(tiny, n, "every one of them");
    assert_eq!(run("half_the_balance.py", "\"50%\"").1, Value::Null);
    assert_eq!(run("two_thousand.py", "2000").1, Value::Null);
    h.workers.stop();
    let _ = std::fs::remove_dir_all(root);
}
