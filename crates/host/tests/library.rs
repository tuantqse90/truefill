//! What the screens are told about the Python library (`bots.api`, `bots.docs`): it comes from the library itself,
//! it covers every indicator the app lists, and every starter is written with names it describes. It needs the
//! package's Python environment (`.venv`).

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use serde_json::{json, Value};
use truefill_host::cmd::bots::TEMPLATES;
use truefill_host::{dispatch, Config, Host};

fn call(h: &Arc<Host>, cmd: &str, args: Value) -> Value {
    let a = dispatch(h, cmd, args);
    assert!(a["ok"] == true, "{cmd}: {a}");
    a["result"].clone()
}

#[test]
fn the_library_describes_itself_to_the_screens() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("library-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let python = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(if cfg!(windows) { "../../.venv/Scripts/python.exe" } else { "../../.venv/bin/python" });
    assert!(python.exists(), "the test asks the library: make the Python environment first (README.md, Build and run)");
    let h = Host::open(Config { root: root.clone(), python, pythonpath: None }).expect("the data folder can be made");

    let api = call(&h, "bots.api", json!({}));
    assert!(api.get("markdown").is_none(), "the page is its own verb, the editor does not carry it");
    let names: Vec<&Value> = api["names"].as_array().expect("names").iter().collect();
    let by_name: HashSet<&str> = names.iter().filter_map(|e| e["name"].as_str()).collect();
    for e in &names {
        assert!(e["doc"].as_str().is_some_and(|d| !d.is_empty()) && e["sig"].as_str().is_some_and(|s| s.contains(e["name"].as_str().unwrap())), "{e}");
    }

    // every indicator of the app's own list can be typed, under a group the list has a name for
    let list = call(&h, "ind.list", json!({}));
    let groups: HashSet<&str> = list["groups"].as_array().unwrap().iter().filter_map(|g| g[1].as_str()).collect();
    let (mut n, mut typed) = (0, 0);
    for x in list["indicators"].as_array().expect("the list of indicators") {
        let Some(py) = x["py"].as_str().filter(|p| !p.is_empty()) else { continue };
        n += 1;
        if by_name.contains(py) { typed += 1; } else { panic!("{py} is on the indicators screen and not in the library's description"); }
    }
    assert!(n >= 132 && typed == n, "{typed} of {n}");
    for e in names.iter().filter(|e| e["kind"] == "indicator") {
        assert!(groups.contains(e["group"].as_str().unwrap()), "the group of {} has no name on the indicators screen", e["name"]);
    }

    // what follows a dot
    for t in ["Bot", "Bar", "Series", "Lines", "Cash", "Indicator"] {
        assert!(api["types"][t]["members"].as_array().is_some_and(|m| !m.is_empty()), "{t}");
    }
    assert!(api["guide"].as_array().is_some_and(|g| g.len() >= 5));

    // every starter is written with names the description has
    for t in TEMPLATES.iter() {
        for line in t.4.lines().filter(|l| l.starts_with("from truefill import ")) {
            for name in line["from truefill import ".len()..].split(',').map(str::trim).filter(|s| !s.is_empty()) {
                assert!(by_name.contains(name), "{}.py imports {name}, which the library does not describe", t.0);
            }
        }
    }

    // the page for a person or an assistant, and the second ask is from memory
    let page = call(&h, "bots.docs", json!({}));
    let text = page["markdown"].as_str().expect("the page");
    assert!(text.starts_with("# Truefill bot library") && text.contains("## A bot in one file") && text.contains("`supertrend(bars=10, width=3)`"), "{}", &text[..200.min(text.len())]);
    let t = Instant::now();
    assert_eq!(call(&h, "bots.api", json!({})), api);
    assert!(t.elapsed().as_millis() < 200, "the description is asked once");
    let _ = std::fs::remove_dir_all(&root);
}
