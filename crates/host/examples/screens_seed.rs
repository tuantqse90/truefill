//! What the screens test (`scripts/screens.ts`) needs in a fresh data folder before the bridge opens it, made with no
//! network: the self-check's order-book recording and maker bot (`check.rs`: Market making has a book to quote on and
//! a bot to list) and a paper bot that holds a position on Lighter (the Paper screens have a bot, its chart, and the
//! "Place it yourself in Chord" card).
//!
//! The paper bot is the starter Buy and hold, run on the sample market by the paper engine itself: the store keeps the
//! first 9,000 bars, a venue that holds the rest hands them over on a clock of this program, and the engine catches up
//! to the sample's last bar. The bridge then opens the folder with the real clock; with the venues out of reach the
//! bot waits, holding what it bought.
//!
//!   cargo run -p truefill-host --example screens_seed -- --root <folder> --python <python>
//!
//! Prints one line of JSON: `{"paper": <id>, "paper_file": <file>, "maker": <file>, "tape": {"venue", "symbol"}}`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

use serde_json::{json, Value};
use truefill_data::{Bar, Error, Market, Venue};
use truefill_host::cmd::paper;
use truefill_host::{check, dispatch, Config, Host};

const STEP: i64 = 3_600_000;
/// Bars of the sample the store keeps before the paper bot starts; the venue below hands over the rest.
const START: usize = 9_000;

fn arg(name: &str) -> Option<String> {
    let a: Vec<String> = std::env::args().collect();
    a.iter().position(|x| x == name).and_then(|i| a.get(i + 1).cloned())
}

fn call(h: &Arc<Host>, cmd: &str, args: Value) -> Value {
    let a = dispatch(h, cmd, args);
    if a["ok"] != true {
        eprintln!("screens_seed: {cmd} failed: {a}");
        std::process::exit(1);
    }
    a["result"].clone()
}

/// The sample market as a venue that answers on this program's clock: every bar that has closed by then, and the
/// funding charged by then.
struct Sample {
    bars: Vec<Bar>,
    funding: Vec<(i64, f64)>,
    now: Arc<AtomicI64>,
}

impl Venue for Sample {
    fn id(&self) -> &'static str { "lighter" }
    fn name(&self) -> &'static str { "Lighter" }
    fn timeframes(&self) -> &'static [&'static str] { &["1m", "5m", "15m", "1h", "4h", "1d"] }
    fn markets(&self) -> Result<Vec<Market>, Error> { Ok(Vec::new()) }
    fn candles(&self, _symbol: &str, _tf: &str, from: i64, _to: i64, on_page: &mut dyn FnMut(&[Bar]) -> bool) -> Result<(), Error> {
        let now = self.now.load(Ordering::Relaxed);
        let page: Vec<Bar> = self.bars.iter().copied().filter(|b| b.t >= from && b.t + STEP <= now).collect();
        for chunk in page.chunks(500) { if !on_page(chunk) { break; } }
        Ok(())
    }
    fn funding(&self, _symbol: &str, from: i64, to: i64) -> Result<Vec<(i64, f64)>, Error> {
        let now = self.now.load(Ordering::Relaxed);
        Ok(self.funding.iter().copied().filter(|e| e.0 >= from && e.0 <= to && e.0 + 60_000 <= now).collect())
    }
    fn reach(&self, _tf: &str) -> Option<i64> { None }
}

fn main() {
    let root = PathBuf::from(arg("--root").expect("--root <folder>"));
    let python = PathBuf::from(arg("--python").expect("--python <python>"));
    let h = Host::open(Config { root: root.clone(), python, pythonpath: None }).expect("the data folder can be made");

    // the recording (Hyperliquid SOL) and the maker bot of the app's self-check
    check::write_recording(&root).expect("the recording is written");
    let maker = call(&h, "bots.write", json!({ "file": "lean.py", "code": check::MAKER_BOT }))["file"].as_str().unwrap().to_string();

    // the paper bot: the store keeps the first bars of the sample, the venue above holds them all
    let all = h.store.bars("lighter", "SOL", "1h").expect("the sample market");
    assert!(all.len() > START + 100, "the sample market has {} bars", all.len());
    let funding = h.store.funding("lighter", "SOL").expect("the sample's funding");
    let series: Vec<(String, Vec<(i64, f64)>)> = h.store.series_keys("lighter", "SOL").into_iter().map(|k| { let p = h.store.series("lighter", "SOL", &k).expect("a series"); (k, p) }).collect();
    h.store.remove("lighter", "SOL", None).expect("the sample can be cut");
    h.store.merge("lighter", "SOL", "1h", &all[..START]).expect("bars");
    h.store.merge_funding("lighter", "SOL", &funding.iter().copied().filter(|e| e.0 < all[START].t).collect::<Vec<_>>()).expect("funding");
    for (k, p) in &series { h.store.merge_series("lighter", "SOL", k, p).expect("a series"); }

    let now = Arc::new(AtomicI64::new(all[START - 1].t + STEP + 5_000));
    let clock = now.clone();
    paper::drive(&h, move || clock.load(Ordering::Relaxed));
    let venue = Sample { bars: all.clone(), funding, now: now.clone() };

    let file = call(&h, "bots.new", json!({ "template": "buy_and_hold", "name": "buy_and_hold" }))["file"].as_str().unwrap().to_string();
    let market = json!({ "venue": "lighter", "symbol": "SOL", "tf": "1h" });
    let id = call(&h, "paper.start", json!({ "file": file, "market": market }))["id"].as_str().unwrap().to_string();
    // the sample's last bar closes: the engine fetches every bar since, and the bot takes them in
    now.store(all[all.len() - 1].t + STEP + 5_000, Ordering::Relaxed);
    paper::advance(&h, &venue);

    let got = call(&h, "paper.get", json!({ "id": id }));
    let bot = &got["bot"];
    let held = h.store.bars("lighter", "SOL", "1h").map(|b| b.len()).unwrap_or(0);
    if bot["position"].is_null() || bot["hand_off"].is_null() || held != all.len() {
        eprintln!("screens_seed: the paper bot holds no position, or the market was not filled again ({held} of {} bars): {bot}", all.len());
        std::process::exit(1);
    }
    println!("{}", json!({ "paper": id, "paper_file": file, "maker": maker, "tape": { "venue": "hyperliquid", "symbol": "SOL" } }));
}
