//! A helper file beside a bot may have the name of one of Python's own modules (python/tests/test_names.py tries every
//! name; this is the same through the app). It needs the package's Python environment (`.venv`).

use std::path::PathBuf;

use serde_json::json;
use truefill_host::cmd::bots::TEMPLATES;
use truefill_host::{dispatch, Config, Host};

fn python() -> PathBuf {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(if cfg!(windows) { "../../.venv/Scripts/python.exe" } else { "../../.venv/bin/python" });
    assert!(p.exists(), "the test runs bots: make the Python environment first (README.md, Build and run)");
    p
}

/// The starter bot with its two lengths read from a file beside it.
fn sharing(module: &str) -> String {
    let cross = TEMPLATES.iter().find(|t| t.0 == "ma_cross").expect("the starter bot").4;
    cross.replacen("from truefill import", &format!("import {module}\nfrom truefill import"), 1)
        .replace("Param(15, 5, 60)", &format!("Param({module}.FAST, 5, 60)")).replace("Param(140, 40, 260)", &format!("Param({module}.SLOW, 40, 260)"))
}

#[test]
fn a_helper_called_signal_is_read_and_one_called_math_is_explained() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("names-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let h = Host::open(Config { root: root.clone(), python: python(), pythonpath: None }).expect("the data folder can be made");
    let bots = root.join("bots");
    std::fs::create_dir_all(&bots).unwrap();
    for m in ["signal", "math"] {
        std::fs::write(bots.join(format!("{m}.py")), "FAST = 15\nSLOW = 140\n").unwrap();
        std::fs::write(bots.join(format!("with_{m}.py")), sharing(m)).unwrap();
    }
    let a = dispatch(&h, "test.run", json!({ "file": "with_signal.py" }));
    assert!((a["result"]["all"]["net"].as_f64().unwrap_or(0.0) - 5066.73).abs() < 0.01, "{a}");
    let a = dispatch(&h, "bots.read", json!({ "file": "with_math.py" }));
    let e = format!("{a}");
    assert!(e.contains("Python reads its own math, not your math.py") && e.contains("Rename your file, for example `my_math.py`"), "{a}");
    assert!(bots.join("math.py").exists() && bots.join("signal.py").exists(), "no file of the person's is moved or removed");
    h.workers.stop();
    let _ = std::fs::remove_dir_all(root);
}

/// A file without a bot in it is listed as what it is: the Bots page counted `my_tools.py` and offered to test it.
#[test]
fn a_helper_file_is_no_bot() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("names-list-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let h = Host::open(Config { root: root.clone(), python: python(), pythonpath: None }).expect("the data folder can be made");
    let bots = root.join("bots");
    std::fs::write(bots.join("my_tools.py"), "FAST = 15\nSLOW = 140\n").unwrap();
    std::fs::write(bots.join("shares.py"), sharing("my_tools")).unwrap();
    std::fs::write(bots.join("notes.py"), "x = 1\n").unwrap();
    std::fs::write(bots.join("broken.py"), "x = \n").unwrap();
    let all = dispatch(&h, "bots.list", json!({}))["result"].clone();
    let row = |f: &str| all.as_array().unwrap().iter().find(|b| b["file"] == f).unwrap_or_else(|| panic!("{f} is not in {all}")).clone();
    let is = |f: &str| (row(f)["helper"].clone(), row(f)["used_by"].clone());
    assert_eq!(is("my_tools.py"), (json!(true), json!(["shares.py"])));
    assert_eq!(is("notes.py"), (json!(true), json!([])), "nobody imports it, and it is still no bot");
    assert_eq!(is("shares.py"), (json!(false), json!([])));
    assert_eq!(is("ma_cross.py"), (json!(false), json!([])));
    assert!(is("broken.py").0 == json!(false) && !row("broken.py")["error"].is_null(), "a file Python can not read is shown with its mistake");
    h.workers.stop();
    let _ = std::fs::remove_dir_all(root);
}
