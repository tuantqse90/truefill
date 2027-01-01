//! A saved test stays what it was: the bot's helper files, a file written while a test runs and candles that arrive
//! meanwhile make new tests, never other figures under an old one. It needs the package's Python environment (`.venv`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use truefill_host::cmd::bots::TEMPLATES;
use truefill_host::{dispatch, Config, Host};

fn host(name: &str) -> (Arc<Host>, PathBuf) {
    let python = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(if cfg!(windows) { "../../.venv/Scripts/python.exe" } else { "../../.venv/bin/python" });
    assert!(python.exists(), "the test runs bots: make the Python environment first (README.md, Build and run)");
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("saved-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let h = Host::open(Config { root: root.clone(), python, pythonpath: None }).expect("the data folder can be made");
    (h, root)
}

fn call(h: &Arc<Host>, cmd: &str, args: Value) -> Value {
    let a = dispatch(h, cmd, args);
    assert!(a["ok"] == true, "{cmd}: {a}");
    a["result"].clone()
}

fn net(v: &Value) -> f64 { v["all"]["net"].as_f64().unwrap_or_else(|| panic!("no figure: {v}")) }
fn near(a: f64, b: f64) -> bool { (a - b).abs() < 0.01 }
fn cross() -> &'static str { TEMPLATES.iter().find(|t| t.0 == "ma_cross").expect("the starter bot").4 }
fn numbers(fast: u32, slow: u32) -> String { cross().replace("Param(15, 5, 60)", &format!("Param({fast}, 5, 60)")).replace("Param(140, 40, 260)", &format!("Param({slow}, 40, 260)")) }

/// The starter bot with its stop read from a file beside it: no `Param` of the bot changes with the file.
fn sharing() -> String {
    let s = cross().replacen("from truefill import", "import my_tools\nfrom truefill import", 1);
    let on = s.find("    def ").expect("the bot has a method");
    format!("{}    my_stop = my_tools.STOP\n\n{}", &s[..on], s[on..].replace("stop=self.stop", "stop=self.my_stop"))
}

fn wait(what: &str, f: impl Fn() -> bool) {
    let t = Instant::now();
    while !f() { assert!(t.elapsed() < Duration::from_secs(60), "waited a minute for {what}"); std::thread::sleep(Duration::from_millis(5)); }
}
fn left(root: &Path) -> Vec<String> {
    std::fs::read_dir(root.join("cache")).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("run-")).collect()
}

#[test]
fn a_changed_helper_file_makes_a_new_test_and_the_old_one_stays() {
    let (h, root) = host("helper");
    let bots = root.join("bots");
    let code = sharing();
    assert!(code.contains("stop=self.my_stop"), "the starter bot opens with its stop:\n{code}");
    std::fs::write(bots.join("shares.py"), code).unwrap();
    std::fs::write(bots.join("my_tools.py"), "STOP = 0.02\n").unwrap();
    let run = || call(&h, "test.run", json!({ "file": "shares.py", "save": true }));
    let list = || call(&h, "test.list", json!({ "file": "shares.py" })).as_array().unwrap().clone();
    let spark = || call(&h, "bots.list", json!({})).as_array().unwrap().iter().find(|b| b["file"] == "shares.py").unwrap().clone();

    let a = run();
    assert!(near(net(&a), 5066.73), "{}", net(&a));
    let before = spark();
    assert_eq!(run()["id"], a["id"], "nothing changed: the same test");

    std::fs::write(bots.join("my_tools.py"), "STOP = 0.06\n").unwrap();
    let b = run();
    assert!(b["id"] != a["id"] && !near(net(&a), net(&b)), "{} {}, {} {}", a["id"], net(&a), b["id"], net(&b));
    assert!(near(net(&call(&h, "test.get", json!({ "id": a["id"] }))), 5066.73), "the saved test is what it was");
    assert_eq!(list().len(), 2);
    // the list of bots shows the newest test with its own line, not the line of the one before
    let after = spark();
    assert_eq!((&after["last"]["id"], &before["last"]["id"]), (&b["id"], &a["id"]));
    assert!(after["spark"] != before["spark"]);
    assert!((after["spark"].as_array().unwrap().last().unwrap().as_f64().unwrap() - 10_000.0 - net(&b)).abs() < 1.0, "the line ends where the test did");

    // the file as it was before: the first test again
    std::fs::write(bots.join("my_tools.py"), "STOP = 0.02\n").unwrap();
    assert_eq!(run()["id"], a["id"]);
    assert_eq!(list().len(), 2);
    h.workers.stop();
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_bot_without_helper_files_keeps_the_tests_it_had() {
    let (h, root) = host("plain");
    // what version 0.1.1 wrote for this very test: people's saved tests find their place again
    let a = call(&h, "test.run", json!({ "file": "ma_cross.py", "save": true }));
    assert_eq!(a["sig"], "36ceacbd29ec9c7b");
    // a test that came out another way is never written over, whatever made the difference
    let mut list: Vec<Value> = h.read("tests/index.json").unwrap();
    list[0]["net"] = json!(1.0);
    h.write("tests/index.json", &list).unwrap();
    let b = call(&h, "test.run", json!({ "file": "ma_cross.py", "save": true }));
    assert!(b["id"] != a["id"] && root.join(format!("tests/{}.json", a["id"].as_str().unwrap())).exists());
    h.workers.stop();
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_mistake_in_a_helper_file_is_gone_once_it_is_mended() {
    let (h, root) = host("mended");
    let bots = root.join("bots");
    std::fs::write(bots.join("shares.py"), sharing()).unwrap();
    let error = || call(&h, "bots.list", json!({})).as_array().unwrap().iter().find(|b| b["file"] == "shares.py").unwrap()["error"].clone();
    std::fs::write(bots.join("my_tools.py"), "STOP = 0.02 +\n").unwrap();
    assert!(!error().is_null());
    call(&h, "bots.try", json!({ "file": "shares.py" }));
    std::thread::sleep(Duration::from_millis(5));
    std::fs::write(bots.join("my_tools.py"), "STOP = 0.02\n").unwrap();
    assert!(error().is_null(), "{}", error());
    // the Code screen compares with the saved version on the same helper file: the code did not change, nor does the figure
    let one = call(&h, "bots.try", json!({ "file": "shares.py" }));
    std::thread::sleep(Duration::from_millis(5));
    std::fs::write(bots.join("my_tools.py"), "STOP = 0.06\n").unwrap();
    let two = call(&h, "bots.try", json!({ "file": "shares.py" }));
    assert!(!near(one["net"].as_f64().unwrap(), two["net"].as_f64().unwrap()));
    assert_eq!((two["against"].as_f64(), two["changed"].is_null()), (Some(0.0), true), "{}", two["saved"]["net"]);
    h.workers.stop();
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_test_goes_on_with_the_code_and_the_candles_it_began_with() {
    let (h, root) = host("during");
    let bots = root.join("bots");
    let (began, go) = (root.join("began"), root.join("go"));
    // the bot waits on its first bar until the test below has changed everything around it
    let waits = |code: &str| {
        let at = code.find("    def on_bar(self, bar):\n").expect("the starter bot's on_bar") + "    def on_bar(self, bar):\n".len();
        format!("import os, time\n{}        while not self.went:\n            open({:?}, \"w\").close()\n            self.went = os.path.exists({:?})\n            time.sleep(0.005)\n{}", code[..at].replacen("    def on_bar", "    went = False\n\n    def on_bar", 1), began.display(), go.display(), &code[at..])
    };
    let (mine, other) = (waits(&sharing()), waits(&numbers(30, 200)));
    std::fs::write(bots.join("slow.py"), &mine).unwrap();
    std::fs::write(bots.join("my_tools.py"), "STOP = 0.02\n").unwrap();
    // the second half of the sample as a market of its own: the first half arrives while the test runs
    let all = h.store.bars("lighter", "SOL", "1h").unwrap();
    let half = all.len() / 2;
    h.store.merge("lighter", "HALF", "1h", &all[half..]).unwrap();
    let ask = json!({ "file": "slow.py", "save": true, "market": { "venue": "lighter", "symbol": "HALF", "tf": "1h" } });

    std::fs::write(&go, "").unwrap();
    let alone = call(&h, "test.run", ask.clone());
    call(&h, "test.delete", json!({ "id": alone["id"] }));
    std::fs::remove_file(&go).unwrap();
    std::fs::remove_file(&began).unwrap();

    let during = std::thread::scope(|sc| {
        let t = sc.spawn(|| call(&h, "test.run", ask.clone()));
        wait("the bot's first bar", || began.exists());
        std::fs::write(bots.join("slow.py"), &other).unwrap();
        std::fs::write(bots.join("my_tools.py"), "STOP = 0.06\n").unwrap();
        h.store.merge("lighter", "HALF", "1h", &all[..half]).unwrap();
        // another screen reads the market meanwhile and writes its file again
        h.dataset(&serde_json::from_value(ask["market"].clone()).unwrap()).unwrap();
        std::fs::write(&go, "").unwrap();
        t.join().unwrap()
    });
    for k in ["all", "search", "unseen"] {
        assert!(near(during[k]["net"].as_f64().unwrap(), alone[k]["net"].as_f64().unwrap()) && during[k]["n"] == alone[k]["n"], "{k}: {} {}, on its own {} {}", during[k]["net"], during[k]["n"], alone[k]["net"], alone[k]["n"]);
    }
    assert_eq!((&during["t0"], &during["t1"], &during["sig"]), (&alone["t0"], &alone["t1"], &alone["sig"]));
    // the code as it is now is another test
    let now = call(&h, "test.run", ask.clone());
    assert!(now["id"] != during["id"] && !near(net(&now), net(&during)));
    assert!(left(&root).is_empty(), "a run leaves nothing behind: {:?}", left(&root));
    h.workers.stop();
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_starters_stand_side_by_side_on_the_same_bars() {
    let (h, root) = host("wall");
    let all = h.store.bars("lighter", "SOL", "1h").unwrap();
    let key = json!({ "venue": "lighter", "symbol": "PAGES", "tf": "1h" });
    h.store.merge("lighter", "PAGES", "1h", &all[6_000..]).unwrap();
    // older candles arrive a page at a time while the starters are tested
    let wall = std::thread::scope(|sc| {
        let t = sc.spawn(|| call(&h, "bots.starters", json!({ "market": key })));
        wait("the first starter", || std::fs::read_dir(root.join("bots")).unwrap().filter_map(|e| e.ok()).any(|e| e.file_name().to_string_lossy().starts_with("_try_")));
        for k in (0..6).rev() { h.store.merge("lighter", "PAGES", "1h", &all[k * 1_000..6_000]).unwrap(); std::thread::sleep(Duration::from_millis(60)); }
        t.join().unwrap()
    });
    // the last 100 days are kept unseen, or half of what there is
    let seen = |bars: usize| { let n = bars - 300; Some((n - 2_400.min(n / 2)) as u64) };
    assert_eq!(wall["bars"].as_u64(), seen(all.len() - 6_000));
    // the same wall on a market that held still
    h.store.merge("lighter", "STILL", "1h", &all[6_000..]).unwrap();
    let still = call(&h, "bots.starters", json!({ "market": { "venue": "lighter", "symbol": "STILL", "tf": "1h" } }));
    for (a, b) in wall["list"].as_array().unwrap().iter().zip(still["list"].as_array().unwrap()) {
        assert!(a["error"].is_null() && a["net"] == b["net"] && a["n"] == b["n"] && a["spark"] == b["spark"], "{}: {} in {} trades while candles arrived, {} in {} without", a["id"], a["net"], a["n"], b["net"], b["n"]);
    }
    // asked again, the whole market is there and every starter is tested on it
    let whole = call(&h, "bots.starters", json!({ "market": key }));
    assert_eq!(whole["bars"].as_u64(), seen(all.len()));
    assert!(left(&root).is_empty(), "{:?}", left(&root));
    h.workers.stop();
    let _ = std::fs::remove_dir_all(root);
}

/// Code was closed with a change nobody kept. The change is in the file, and the code before it is still the saved version, to
/// go back to: when the screen opens again, and after the app was closed.
#[test]
fn the_version_before_a_change_nobody_kept_is_still_there() {
    let (h, root) = host("kept");
    let (one, two, three) = (numbers(16, 140), numbers(20, 140), numbers(25, 140));
    let file = root.join("bots").join("mine.py");
    std::fs::write(&file, &one).unwrap();
    let open = |h: &Arc<Host>| call(h, "bots.keep", json!({ "file": "mine.py", "open": true }))["changed"].clone();
    let write = |h: &Arc<Host>, code: &str| call(h, "bots.write", json!({ "file": "mine.py", "code": code }));
    let undo = |h: &Arc<Host>| call(h, "bots.undo", json!({ "file": "mine.py" }));
    let line = json!({ "added": 1, "removed": 1 });
    assert!(open(&h).is_null(), "the first opening makes the file the saved version");
    write(&h, &two);
    assert_eq!(open(&h), line, "opened again: the saved version is the one before the change");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), two, "opening changes nothing in the file");

    h.workers.stop();
    drop(h);
    let h = Host::open(Config { root: root.clone(), python: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(if cfg!(windows) { "../../.venv/Scripts/python.exe" } else { "../../.venv/bin/python" }), pythonpath: None }).unwrap();
    assert_eq!(open(&h), line, "the app was closed in between");
    write(&h, &three);
    assert_eq!(open(&h), line, "a second change does not move it");
    let back = undo(&h);
    assert_eq!((back["code"].as_str().unwrap(), back["changed"].is_null()), (one.as_str(), true));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), one);
    assert!(open(&h).is_null() && !root.join("kept").join("mine.py").exists(), "nothing is left over once both are the same");

    // Keep makes the file the saved version, and the older one is gone because the person said so
    write(&h, &two);
    call(&h, "bots.keep", json!({ "file": "mine.py" }));
    assert!(open(&h).is_null());
    write(&h, &three);
    assert_eq!(undo(&h)["code"].as_str().unwrap(), two);

    // it goes with the file: under another name, and away when the bot is deleted
    write(&h, &three);
    call(&h, "bots.rename", json!({ "file": "mine.py", "to": "yours.py" }));
    assert!(!root.join("kept").join("mine.py").exists());
    assert_eq!(call(&h, "bots.undo", json!({ "file": "yours.py" }))["code"].as_str().unwrap(), two);
    // only the spelling changes: a rename, also where a disk takes both names for one file, and nothing kept is lost by it
    call(&h, "bots.write", json!({ "file": "yours.py", "code": three }));
    std::fs::create_dir_all(root.join("optimise")).unwrap();
    std::fs::write(root.join("optimise").join("yours.json"), r#"{"file":"yours.py"}"#).unwrap();
    call(&h, "bots.rename", json!({ "file": "yours.py", "to": "Yours" }));
    let names: Vec<Value> = call(&h, "bots.list", json!({})).as_array().unwrap().iter().map(|b| b["file"].clone()).collect();
    assert!(names.contains(&json!("Yours.py")) && !names.contains(&json!("yours.py")), "{names:?}");
    assert_eq!(std::fs::read_to_string(root.join("optimise").join("Yours.json")).unwrap(), r#"{"file":"Yours.py"}"#);
    assert_eq!(call(&h, "bots.undo", json!({ "file": "Yours.py" }))["code"].as_str().unwrap(), two);
    call(&h, "bots.rename", json!({ "file": "Yours.py", "to": "yours" }));
    std::fs::write(root.join("bots").join("other.py"), &one).unwrap();
    let taken = dispatch(&h, "bots.rename", json!({ "file": "other.py", "to": "yours" }));
    assert_eq!(taken["error"]["message"], "there is already a bot called yours.py");

    call(&h, "bots.write", json!({ "file": "yours.py", "code": three }));
    call(&h, "bots.delete", json!({ "file": "yours.py" }));
    assert!(!root.join("kept").join("yours.py").exists());
    std::fs::write(root.join("bots").join("yours.py"), &one).unwrap();
    assert!(call(&h, "bots.keep", json!({ "file": "yours.py", "open": true }))["changed"].is_null(), "a new file of an old name has no saved version yet");
    h.workers.stop();
    let _ = std::fs::remove_dir_all(&root);
}
