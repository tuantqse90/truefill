//! A maker bot through the app, as Market making runs it: a Python `Maker` class quoting on a written recording, read
//! a page at a time and handed to the bot's own process. However long the pages, the answer is the same fill for
//! fill; the bot's mistake stops the test with the line it is on. It needs the package's Python environment (`.venv`).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use truefill_host::{check, dispatch, Config, Host};

fn call(h: &Arc<Host>, cmd: &str, args: Value) -> Value {
    let a = dispatch(h, cmd, args);
    assert!(a["ok"] == true, "{cmd}: {a}");
    a["result"].clone()
}

/// A job to its end: its line (`state`, `result`, `error`).
fn finish(h: &Arc<Host>, job: &Value) -> Value {
    let id = job["job"].as_str().unwrap().to_string();
    let until = Instant::now() + Duration::from_secs(120);
    loop {
        let j = h.jobs.get(&id).unwrap();
        if j["state"] != "running" || Instant::now() > until { return j; }
        std::thread::sleep(Duration::from_millis(20));
    }
}


const BROKEN: &str = r#"from truefill import Maker


class Broken(Maker):
    """Stops on the fifth call."""

    n = 0

    def on_book(self, book):
        self.n += 1
        if self.n == 5:
            return book.mid / 0
        return [self.bid(book.bid, 1), self.ask(book.ask, 1)]
"#;


#[test]
fn a_maker_bot_on_a_recording_answers_the_same_however_it_is_read() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("maker-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let python = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.venv/bin/python");
    assert!(python.exists(), "the test runs bots: make the Python environment first (README.md, Build and run)");
    let h = Host::open(Config { root: root.clone(), python, pythonpath: None }).expect("the data folder can be made");
    let m = json!({ "venue": "hyperliquid", "symbol": "SOL" });

    let dir = root.join("tapes/hyperliquid/SOL");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("market"), "SOL").unwrap();
    let ev = check::book_stream();
    let mut w = truefill_live::Writer::open(&dir.join(format!("{}.tape", ev[0].t()))).unwrap();
    for e in &ev { w.push(e.clone()).unwrap(); }
    w.flush().unwrap();
    drop(w);
    std::fs::create_dir_all(root.join("bots")).unwrap();
    std::fs::write(root.join("bots/lean.py"), check::MAKER_BOT).unwrap();
    std::fs::write(root.join("bots/broken.py"), BROKEN).unwrap();

    // the screen lists the folder's maker bots; the list of bots names a file of them by its first
    let st = call(&h, "quote.state", json!({ "market": m }));
    let names: Vec<&str> = st["makers"].as_array().unwrap().iter().filter_map(|b| b["name"].as_str()).collect();
    assert!(names.contains(&"Lean") && names.contains(&"Broken"), "{}", st["makers"]);
    assert_eq!(st["keep_tests"], 20, "the screen says how many tests are kept before the oldest goes");
    let rows = call(&h, "bots.list", json!({}));
    let row = rows.as_array().unwrap().iter().find(|r| r["file"] == "lean.py").unwrap();
    assert_eq!((row["name"].as_str(), row["done"]["code"].as_bool()), (Some("Lean"), Some(true)), "{row}");
    // the Code screen does not test it on candles
    let a = dispatch(&h, "bots.try", json!({ "file": "lean.py" }));
    assert_eq!(a["error"]["code"], "maker", "{a}");

    let bot = json!({ "file": "lean.py" });
    let mut answers = Vec::new();
    for page in [1_000, 7_000, 3_600_000] {
        let t = Instant::now();
        let job = call(&h, "quote.test", json!({ "market": m, "bot": bot, "page_ms": page }));
        let done = finish(&h, &job);
        assert_eq!(done["state"], "done", "{done}");
        let r = done["result"].clone();
        println!("pages of {page} ms: {} looks, {} fills, {} quotes, pnl {}, {:.2} s", r["answer"]["looks"], r["answer"]["fills_n"], r["answer"]["orders"], r["answer"]["pnl"], t.elapsed().as_secs_f64());
        assert_eq!(r["bot"]["name"], "Lean");
        assert!(r["printed"].as_str().unwrap().contains("held"), "what the bot printed is kept");
        answers.push(r["answer"].clone());
    }
    let a = &answers[0];
    assert!(a["fills_n"].as_u64().unwrap() > 20 && a["looks"].as_u64().unwrap() > 500, "{}", a["fills_n"]);
    assert!(answers.iter().all(|x| x == a), "the answer moved with the length of the pages");
    // the rule's own test of the same stretch is not the bot's
    let rule = finish(&h, &call(&h, "quote.test", json!({ "market": m, "page_ms": 7_000 })));
    assert_ne!(rule["result"]["answer"]["fills"], a["fills"]);
    assert!(rule["result"]["bot"].is_null());

    // a mistake stops the test, with the line it is on
    let job = call(&h, "quote.test", json!({ "market": m, "bot": { "file": "broken.py" } }));
    let done = finish(&h, &job);
    assert_eq!(done["state"], "failed", "{done}");
    let e = &done["error"];
    assert_eq!(e["code"], "bot", "{e}");
    assert_eq!((e["detail"]["error"]["type"].as_str(), e["detail"]["error"]["line"].as_u64(), e["detail"]["error"]["here"].as_bool()), (Some("ZeroDivisionError"), Some(12), Some(true)), "{e}");
    // a file with no maker bot is refused in words
    let e = dispatch(&h, "quote.test", json!({ "market": m, "bot": { "file": "lean.py", "name": "Nope" } }));
    assert!(e["error"]["message"].as_str().unwrap().contains("no maker bot called Nope"), "{e}");
    drop(h);
    let _ = std::fs::remove_dir_all(root);
}
