//! One Python process per run: nothing one bot imports or changes reaches the next, and none is left behind when the
//! app goes. It needs the package's Python environment (`.venv`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use truefill_host::cmd::bots::TEMPLATES;
use truefill_host::{dispatch, Config, Host};

fn python() -> PathBuf {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(if cfg!(windows) { "../../.venv/Scripts/python.exe" } else { "../../.venv/bin/python" });
    assert!(p.exists(), "the test runs bots: make the Python environment first (README.md, Build and run)");
    p
}

fn host(name: &str) -> (Arc<Host>, PathBuf) {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("workers-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let h = Host::open(Config { root: root.clone(), python: python(), pythonpath: None }).expect("the data folder can be made");
    std::fs::create_dir_all(root.join("bots")).unwrap();
    (h, root)
}

fn net(h: &Arc<Host>, file: &str) -> f64 {
    let a = dispatch(h, "test.run", json!({ "file": file }));
    a["result"]["all"]["net"].as_f64().unwrap_or_else(|| panic!("{file}: {a}"))
}

fn cross() -> &'static str { TEMPLATES.iter().find(|t| t.0 == "ma_cross").expect("the starter bot").4 }

/// The starter bot with its two lengths read from a file beside it.
fn sharing() -> String {
    cross().replacen("from truefill import", "import my_tools\nfrom truefill import", 1)
        .replace("Param(15, 5, 60)", "Param(my_tools.FAST, 5, 60)").replace("Param(140, 40, 260)", "Param(my_tools.SLOW, 40, 260)")
}

#[test]
fn a_helper_file_is_read_again_for_every_test() {
    let (h, root) = host("helper");
    let bots = root.join("bots");
    std::fs::write(bots.join("shares.py"), sharing()).unwrap();
    std::fs::write(bots.join("written.py"), cross().replace("Param(15, 5, 60)", "Param(30, 5, 60)").replace("Param(140, 40, 260)", "Param(200, 40, 260)")).unwrap();
    std::fs::write(bots.join("my_tools.py"), "FAST = 15\nSLOW = 140\n").unwrap();
    let first = net(&h, "shares.py");
    assert!((first - 5066.73).abs() < 0.01, "the starter bot's own figure: {first}");
    std::fs::write(bots.join("my_tools.py"), "FAST = 30\nSLOW = 200\n").unwrap();
    let (second, want) = (net(&h, "shares.py"), net(&h, "written.py"));
    assert!((second - want).abs() < 0.01 && (second - first).abs() > 1.0, "{second}, the same numbers written in the bot: {want}");
    h.workers.stop();
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_bot_that_changes_the_library_changes_only_itself() {
    let (h, root) = host("patch");
    let bots = root.join("bots");
    std::fs::write(bots.join("plain.py"), cross()).unwrap();
    std::fs::write(bots.join("patches.py"), format!("import truefill\ntruefill.ema = lambda *a, **k: truefill.sma(*a, **k)\n{}", cross())).unwrap();
    let before = net(&h, "plain.py");
    assert!((net(&h, "patches.py") - before).abs() > 1.0, "the change is felt in the bot that makes it");
    for _ in 0..4 { assert_eq!(net(&h, "plain.py"), before); }
    h.workers.stop();
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_bot_may_have_the_name_of_a_python_module() {
    let (h, root) = host("names");
    let bots = root.join("bots");
    for n in ["token", "types", "inspect", "enum"] { std::fs::write(bots.join(format!("{n}.py")), cross()).unwrap(); }
    std::fs::write(bots.join("my_tools.py"), "FAST = 15\nSLOW = 140\n").unwrap();
    std::fs::write(bots.join("shares.py"), sharing()).unwrap();
    for f in ["token.py", "types.py", "shares.py"] { let n = net(&h, f); assert!((n - 5066.73).abs() < 0.01, "{f}: {n}"); }
    h.workers.stop();
    let _ = std::fs::remove_dir_all(root);
}

/// A bot that writes down its process and never ends. It writes on its first bar, not when the file is read: the process that
/// reads a bot's settings ends right away, and its number is not the one at work.
fn endless(bots: &Path) -> PathBuf {
    let pid = bots.join("pid.txt");
    std::fs::write(bots.join("endless.py"), format!("import os\nfrom truefill import Bot\n\n\nclass Endless(Bot):\n    def on_bar(self, bar):\n        open({:?}, 'w').write(str(os.getpid()))\n        while True:\n            pass\n", pid.display().to_string())).unwrap();
    pid
}

fn until(what: &str, limit: Duration, mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() { assert!(t.elapsed() < limit, "{what}"); std::thread::sleep(Duration::from_millis(50)); }
}

#[cfg(unix)]
fn alive(pid: &str) -> bool {
    // a child that ended and was not waited for yet answers kill -0 too: ask for its state
    let o = std::process::Command::new("ps").args(["-o", "stat=", "-p", pid]).output().unwrap();
    let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
    !s.is_empty() && !s.starts_with('Z')
}

#[cfg(unix)]
#[test]
fn quit_ends_a_bot_whose_loop_never_does() {
    let (h, root) = host("quit");
    let pid = endless(&root.join("bots"));
    let h2 = h.clone();
    let t = std::thread::spawn(move || dispatch(&h2, "test.run", json!({ "file": "endless.py" })));
    until("the bot starts", Duration::from_secs(20), || std::fs::read_to_string(&pid).is_ok_and(|s| !s.is_empty()));
    let p = std::fs::read_to_string(&pid).unwrap();
    assert!(alive(&p));
    h.workers.stop();
    assert!(!alive(&p), "Quit left the bot's process {p} at work");
    let a: Value = t.join().unwrap();
    assert!(a["ok"] == false || a["result"]["error"].is_object(), "{a}");
    let again = dispatch(&h, "test.run", json!({ "file": "endless.py" }));
    assert!(again["ok"] == false, "no process starts after Quit: {again}");
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(unix)]
#[test]
fn a_bot_ends_when_the_app_is_gone() {
    use std::io::Write;
    let (h, root) = host("gone");
    let bots = root.join("bots");
    let pid = endless(&bots);
    // what the app does, without an app that could still end it: after a crash only the closed pipe is left
    let mut c = std::process::Command::new(python()).args(["-m", "truefill.worker"]).current_dir(&bots).env("TRUEFILL_APP", "1").env("PYTHONSAFEPATH", "1")
        .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap();
    let mut pipe = c.stdin.take().unwrap();
    let file = bots.join("endless.py").display().to_string();
    let data = root.join("sample.tfd");
    std::fs::write(&data, include_bytes!("../assets/sample_sol_lighter_1h.tfd")).unwrap();
    writeln!(pipe, "{}", json!({ "cmd": "test", "file": file, "data": data.display().to_string() })).unwrap();
    until("the bot starts", Duration::from_secs(20), || std::fs::read_to_string(&pid).is_ok_and(|s| !s.is_empty()));
    std::thread::sleep(Duration::from_millis(500));
    assert!(c.try_wait().unwrap().is_none(), "it is in its loop");
    drop(pipe);
    until("the bot's process outlived the app", Duration::from_secs(5), || c.try_wait().unwrap().is_some());
    h.workers.stop();
    let _ = std::fs::remove_dir_all(root);
}

/// The Report's own way to run a bot: as a job, with its progress, and a way to end a bot that never does.
#[test]
fn a_test_as_a_job_is_the_same_test_and_can_be_stopped() {
    let (h, root) = host("job");
    let bots = root.join("bots");
    std::fs::write(bots.join("cross.py"), cross()).unwrap();
    std::fs::write(bots.join("broken.py"), cross().replacen("def on_bar(self, bar):", "def on_bar(self, bar):\n        print('here')\n        self.nothing.at_all", 1)).unwrap();
    std::fs::write(bots.join("endless.py"), cross().replacen("def on_bar(self, bar):", "def on_bar(self, bar):\n        while True: pass", 1)).unwrap();
    let start = |args: Value| { let a = dispatch(&h, "test.start", args); a["result"]["job"].as_str().unwrap_or_else(|| panic!("{a}")).to_string() };
    let job = |id: &str| dispatch(&h, "job.get", json!({ "id": id }))["result"].clone();
    let end = |id: &str| { let t = Instant::now(); loop { let j = job(id); if j["state"] != "running" { return j; } assert!(t.elapsed() < Duration::from_secs(60), "{j}"); std::thread::sleep(Duration::from_millis(20)); } };

    let j = end(&start(json!({ "file": "cross.py" })));
    let p = &j["progress"];
    assert!(p["done"].as_f64().unwrap() / p["total"].as_f64().unwrap() > 0.9 && p["done"].as_u64() <= p["total"].as_u64(), "the stretches count too: {p}");
    let saved = dispatch(&h, "test.get", json!({ "id": j["result"]["id"] }));
    assert!((saved["result"]["all"]["net"].as_f64().unwrap() - 5066.73).abs() < 0.01, "{j}");
    let j = end(&start(json!({ "file": "cross.py", "save": false, "cap": 20000 })));
    assert!(j["result"]["id"].is_null() && j["result"]["cap"] == 20000.0 && j["result"]["all"]["eq"].is_array(), "the whole answer, not saved");
    let j = end(&start(json!({ "file": "broken.py" })));
    assert!(j["result"]["error"]["type"] == "AttributeError" && j["result"]["printed"].as_str().unwrap().contains("here") && j["result"]["file"] == "broken.py", "{j}");

    let id = start(json!({ "file": "endless.py" }));
    assert_eq!(start(json!({ "file": "endless.py" })), id, "asked for again while it runs: the same job");
    let held = h.data(&h.key(&json!({})).unwrap()).unwrap();
    let last = held.n - 1;
    let next = truefill_data::Bar { t: 2 * held.t[last] - held.t[last - 1], o: held.o[last], h: held.h[last], l: held.l[last], c: held.c[last], v: 1.0 };
    let k = h.key(&json!({})).unwrap();
    h.store.merge(&k.venue, &k.symbol, &k.tf, &[next]).unwrap();
    assert_eq!(h.data(&k).unwrap().n, last + 2);
    assert_eq!(start(json!({ "file": "endless.py" })), id, "a candle came in meanwhile: still the same job");
    assert_ne!(start(json!({ "file": "endless.py", "cap": 5000 })), id);
    std::thread::sleep(Duration::from_millis(1500));
    for j in dispatch(&h, "job.list", json!({ "kind": "test" }))["result"].as_array().unwrap().iter().filter(|j| j["state"] == "running") { dispatch(&h, "job.cancel", json!({ "id": j["id"] })); }
    let t = Instant::now();
    assert_eq!(end(&id)["state"], "cancelled");
    assert!(t.elapsed() < Duration::from_secs(5));
    assert_ne!(start(json!({ "file": "endless.py" })), id, "stopped: the next one is new");
    h.workers.stop();
    let _ = std::fs::remove_dir_all(root);
}

/// #655: what was downloaded is there at the next start, also on a new install.
#[test]
fn a_second_start_finds_every_candle() {
    let (h, root) = host("again");
    let bars: Vec<truefill_data::Bar> = (0..500).map(|k| truefill_data::Bar { t: 1_780_272_000_000 + k * 60_000, o: 1.0, h: 2.0, l: 0.5, c: 1.5, v: 10.0 }).collect();
    h.store.merge("kuru", "MON", "1m", &bars).unwrap();
    h.workers.stop();
    drop(h);
    for _ in 0..2 {
        let h = Host::open(Config { root: root.clone(), python: python(), pythonpath: None }).unwrap();
        let a = dispatch(&h, "market.bars", json!({ "market": { "venue": "kuru", "symbol": "MON", "tf": "1m" } }));
        assert_eq!(a["result"]["n"], 500, "{a}");
        let a = dispatch(&h, "market.bars", json!({ "market": { "venue": "kuru", "symbol": "WETH", "tf": "1m" } }));
        assert_eq!(a["error"]["message"], format!("WETH 1m on Kuru is not on {} yet", truefill_host::ctx::HERE));
        h.workers.stop();
    }
    let _ = std::fs::remove_dir_all(root);
}
