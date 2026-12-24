//! How much of a backtest's profit survives the order book (`docs/proof-2026-12.md`).
//!
//! Every starter bot is tested on candles and then priced trade by trade on the venue's own book of the same days, at
//! several order sizes. Everything goes through `dispatch`, the calls the True fill screen makes: `live.past` and
//! `live.fetch` (the venue's past days), `market.download` (the candles), `settings.set` (the deposit of a new test),
//! `bots.new` (a starter as New bot makes it) and `fill.start` (the candle test, then every trade on the book). This
//! file prices nothing: it adds up what `fill.start` answers.
//!
//! ```text
//! cargo run --release -p truefill-host --example proof -- run --root <folder> --python .venv/bin/python \
//!     --market okx/SOL-USDT-SWAP/15m --days 2026-12-01..2026-12-14 --sizes 1000,10000,100000,1000000 --out sol.json
//! cargo run --release -p truefill-host --example proof -- table sol.json btc.json
//! ```
//!
//! `run` uses a folder of its own (`--root`): the candles must start at the warm-up before the first day, so every
//! test starts on the first day with the deposit given (a bot trades its whole balance). Days already in the folder
//! are not fetched again, and a market's candles are only brought up to now. The days must be among the last 28
//! (`live.past`). `book` prices one order at one moment (`fill.click`, the book view's click) and prints the book
//! around it; `moments` prices the same order, a buy and a sell, at four moments of every bar of the days.
//!
//! `real` sets true fill against orders that really happened (`docs/real-orders.md`). A Kuru order is a transaction
//! hash: what it filled is read from its receipt, the market's book from the chain up to the block before it, and
//! the same order is priced on that book. It needs no folder and no Python. A Hyperliquid order is a line of
//! `scripts/real_orders.py` (what the venue says happened) and is priced on Truefill's own recording of that coin,
//! `<tapes>/<COIN>.tape` (`cargo run -p truefill-live --example watch -- hyperliquid AAVE 5400 tapes/AAVE.tape`).
//!
//! ```text
//! cargo run --release -p truefill-host --example proof -- real --orders orders.txt --tapes tapes --out real.json
//! ```
//!
//! The lines, one an order, times in ms:
//! `kuru,<transaction hash>`
//! `hyperliquid,<coin>,<buy|sell>,<coins>,<average price>,<time>`
//! `hyperliquid-limit,<coin>,<buy|sell>,<price>,<coins>,<placed>,<cancelled, or when it would have been>,<filled, or ->`

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use truefill_host::cmd::bots::TEMPLATES;
use truefill_host::{dispatch, Config, Host};

const DAY_MS: i64 = 86_400_000;
/// The bars a test reads before its first trade (`cmd/test.rs` `Setup::read`, `warm`).
const WARM: i64 = 300;
/// Two distances from the real price nearer than this, in bps, are the same (`docs/real-orders.md`: a tie counts for neither).
const TIE: f64 = 1e-6;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("run") => run(&args[1..]),
        Some("table") => table(&args[1..]),
        Some("book") => book(&args[1..]),
        Some("moments") => moments(&args[1..]),
        Some("real") => real(&args[1..]),
        _ => {
            eprintln!("proof run --root <folder> --python <python> --market venue/symbol/tf --days yyyy-mm-dd..yyyy-mm-dd --sizes 1000,10000 --out <file.json> [--bots a,b] [--at-once 6] [--long-only] [--limit-bps 100 [--limit-ref mid]]");
            eprintln!("proof table <file.json>...");
            eprintln!("proof book --root <folder> --python <python> --market venue/symbol/tf --at <ms> --side 1|-1 --usd 1000");
            eprintln!("proof moments --root <folder> --python <python> --market venue/symbol/tf --days yyyy-mm-dd..yyyy-mm-dd --usd 100");
            eprintln!("proof real --orders <file> [--tapes <folder>] [--blocks 2000] [--fee 0.0002] --out <file.json>");
            std::process::exit(2);
        }
    }
}

fn opt<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(String::as_str)
}

fn need<'a>(args: &'a [String], name: &str) -> &'a str {
    opt(args, name).unwrap_or_else(|| { eprintln!("{name} is missing"); std::process::exit(2) })
}

/// Milliseconds at midnight UTC of `yyyy-mm-dd`.
fn day_ms(s: &str) -> i64 {
    let p: Vec<i64> = s.split('-').filter_map(|x| x.parse().ok()).collect();
    assert!(p.len() == 3, "a day is yyyy-mm-dd: {s}");
    let (y, m, d) = (if p[1] <= 2 { p[0] - 1 } else { p[0] }, p[1], p[2]);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    (era * 146_097 + doe - 719_468) * DAY_MS
}

fn date(t: i64) -> String {
    let z = t.div_euclid(DAY_MS) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:04}-{:02}-{:02}", yoe + era * 400 + if m <= 2 { 1 } else { 0 }, m, d)
}

fn call(h: &Arc<Host>, cmd: &str, args: Value) -> Value {
    let a = dispatch(h, cmd, args.clone());
    if a["ok"] != true { panic!("{cmd} {args}: {}", a["error"]); }
    a["result"].clone()
}

/// Waits for a job and hands back its answer; `say` gets its progress now and then.
fn wait(h: &Arc<Host>, id: &Value, say: &mut dyn FnMut(&Value)) -> Value {
    let mut told = Instant::now();
    loop {
        let j = call(h, "job.get", json!({ "id": id }));
        match j["state"].as_str() {
            Some("running") => {
                if told.elapsed() > Duration::from_secs(20) { say(&j["progress"]); told = Instant::now(); }
                std::thread::sleep(Duration::from_millis(300));
            }
            Some("done") => return j["result"].clone(),
            _ => panic!("job {id}: {j}"),
        }
    }
}

fn step_ms(tf: &str) -> i64 {
    match tf { "1m" => 60_000, "5m" => 300_000, "15m" => 900_000, "1h" => 3_600_000, "4h" => 14_400_000, "1d" => DAY_MS, _ => panic!("timeframe {tf}") }
}

fn run(args: &[String]) {
    let root = PathBuf::from(need(args, "--root"));
    let python = PathBuf::from(need(args, "--python"));
    let out = PathBuf::from(need(args, "--out"));
    let m: Vec<&str> = need(args, "--market").split('/').collect();
    assert!(m.len() == 3, "--market is venue/symbol/tf");
    let (venue, symbol, tf) = (m[0], m[1], m[2]);
    let (a, b) = need(args, "--days").split_once("..").expect("--days is yyyy-mm-dd..yyyy-mm-dd");
    let days: Vec<i64> = (day_ms(a) / DAY_MS..=day_ms(b) / DAY_MS).map(|d| d * DAY_MS).collect();
    let sizes: Vec<f64> = need(args, "--sizes").split(',').map(|s| s.parse().expect("a size is a number of USD")).collect();
    let only: Option<Vec<&str>> = opt(args, "--bots").map(|s| s.split(',').collect());
    let at_once: usize = opt(args, "--at-once").and_then(|s| s.parse().ok()).unwrap_or(6).max(1);
    // the Kuru study of 0.1.5: long only (a spot market has no short), and a price limit on every order, counted from
    // the last trade the bot knew (`trade`, the close of the bar before) or from the book's mid (`mid`)
    let long_only = args.iter().any(|a| a == "--long-only");
    let limit_bps: Option<f64> = opt(args, "--limit-bps").map(|s| s.parse().expect("--limit-bps is a number of bps"));
    let limit_ref = opt(args, "--limit-ref").unwrap_or("trade");
    assert!(limit_ref == "trade" || limit_ref == "mid", "--limit-ref is trade or mid");

    // a new folder without the app's example bots: two of them have a starter's name, and the study writes its own
    let mark = root.join("bots/.seeded");
    if !root.join("bots").exists() {
        std::fs::create_dir_all(root.join("bots")).expect("the folder can be made");
        std::fs::write(mark, b"1").expect("the folder can be written to");
    }
    let h = Host::open(Config { root, python, pythonpath: None }).expect("the folder can be made");
    let mk = json!({ "venue": venue, "symbol": symbol });
    let key = json!({ "venue": venue, "symbol": symbol, "tf": tf });

    // 1. the venue's own book of those days, as the True fill screen's "Past days" fetches it
    let past = call(&h, "live.past", json!({ "market": mk, "days": days }));
    let listed: Vec<i64> = past["days"].as_array().unwrap().iter().filter_map(|d| d["t"].as_i64()).collect();
    let missing: Vec<&i64> = days.iter().filter(|d| !listed.contains(d)).collect();
    assert!(missing.is_empty(), "the venue does not list {:?}", missing.iter().map(|d| date(**d)).collect::<Vec<_>>());
    if past["plan"]["days"].as_u64().unwrap_or(0) > 0 {
        eprintln!("fetching {} days of {symbol}'s book ({} MB served)", past["plan"]["days"], past["plan"]["bytes"].as_u64().unwrap_or(0) / 1_000_000);
        let job = call(&h, "live.fetch", json!({ "market": mk, "days": days }));
        let got = wait(&h, &job["job"], &mut |p| eprintln!("  book {}/{} share {:.2}", p["n"], p["days"], p["share"].as_f64().unwrap_or(0.0)));
        assert!(got["failed"].is_null(), "a day failed: {}", got["failed"]);
    }
    let rec = call(&h, "live.recordings", json!({ "market": mk }));
    let rec = &rec["list"][0];
    eprintln!("recording {} to {} ({} events, {} MB)", rec["from"], rec["to"], rec["events"], rec["bytes"].as_u64().unwrap_or(0) / 1_000_000);

    // 2. candles from the warm-up before the first day, so each test's first bar is the first day's midnight
    let step = step_ms(tf);
    let from = days[0] - WARM * step;
    let job = call(&h, "market.download", json!({ "market": key, "from": from }));
    wait(&h, &job["job"], &mut |_| {});
    let info = call(&h, "market.info", json!({ "market": key }));
    assert!(info["first"].as_i64() == Some(from), "the candles start at {} and should start at {from}: use a folder of its own (--root)", info["first"]);
    assert!(info["gaps"].as_array().is_none_or(|g| g.is_empty()), "the candles have gaps: {}", info["gaps"]);

    // 3. every starter, as New bot makes it; long only, with one line after its code that turns a short signal into a
    // close, so the bot stays flat (a bot made of rules sells through `self.sell` too)
    let bots: Vec<(&str, &str, &str)> = TEMPLATES.iter().filter(|t| t.0 != "blank").filter(|t| only.as_ref().is_none_or(|o| o.contains(&t.0))).map(|t| (t.0, t.1, t.2)).collect();
    for (id, class, _) in &bots {
        let file = h.path("bots").join(format!("{id}.py"));
        let code = TEMPLATES.iter().find(|t| t.0 == *id).unwrap().4;
        let code = if long_only {
            format!("{}\n\n# Long only: a spot market has no short. A short signal closes, and the bot stays flat.\n{class}.sell = lambda self, *a, **k: self.close(\"Short signal\")\n", code.trim_end())
        } else { code.to_string() };
        match std::fs::read_to_string(&file) {
            Ok(c) => assert!(c == code, "{id}.py in the folder is not the starter's code{}: use a folder of its own (--root)", if long_only { " made long only" } else { "" }),
            Err(_) => {
                let made = call(&h, "bots.new", json!({ "name": id, "template": id }));
                assert_eq!(made["file"], format!("{id}.py"));
                if long_only { std::fs::write(&file, &code).expect("the bot can be made long only"); }
            }
        }
    }
    // the candles, for the age of the last trade at each order: the bar before it had none
    let d = h.store.data(venue, symbol, tf).expect("the candles are on disk");

    // 4. each size: the deposit of a new test, then every bot through true fill, a few at once
    let settings = call(&h, "settings.get", json!({}));
    let fee = settings["fees"][venue].clone();
    let mut runs: Vec<Value> = Vec::new();
    let started = Instant::now();
    for &size in &sizes {
        call(&h, "settings.set", json!({ "cash": size }));
        let mut queue = bots.iter();
        let mut going: Vec<(&(&str, &str, &str), Value)> = Vec::new();
        loop {
            while going.len() < at_once {
                let Some(bot) = queue.next() else { break };
                let mut fa = json!({ "file": format!("{}.py", bot.0), "market": key });
                if let Some(b) = limit_bps { fa["limit_bps"] = json!(b); fa["limit_ref"] = json!(limit_ref); }
                let job = call(&h, "fill.start", fa);
                going.push((bot, job["job"].clone()));
            }
            if going.is_empty() { break; }
            std::thread::sleep(Duration::from_millis(200));
            let mut k = 0;
            while k < going.len() {
                let j = call(&h, "job.get", json!({ "id": going[k].1 }));
                match j["state"].as_str() {
                    Some("running") => { k += 1; }
                    Some("done") => {
                        let (bot, _) = going.remove(k);
                        // the candle test once more, the same call the Report makes, for the price each trade was
                        // filled at on candles (its size in USD is coins at that price)
                        let test = call(&h, "test.run", json!({ "file": format!("{}.py", bot.0), "market": key }));
                        let r = brief(bot, size, &j["result"], &test, &d);
                        eprintln!("[{:>5.0}s] ${size:<9} {:<18} trades {:>4} inside {:>4} priced {:>4} skipped {:>3}  candles {:>11.2}  true {:>11.2}",
                            started.elapsed().as_secs_f64(), bot.0, r["trades"], r["inside"], r["covered"], r["skipped"], r["candles"].as_f64().unwrap_or(0.0), r["true_net"].as_f64().unwrap_or(0.0));
                        runs.push(r);
                    }
                    _ => panic!("{} at ${size}: {j}", going[k].0 .0),
                }
            }
        }
    }

    let mut all = json!({
        "venue": venue, "symbol": symbol, "tf": tf, "days": days.iter().map(|d| date(*d)).collect::<Vec<_>>(),
        "recording": { "from": rec["from"], "to": rec["to"], "events": rec["events"], "bytes": rec["bytes"] },
        "candles_from": from, "fee": fee, "sizes": sizes, "made": truefill_host::ctx::now_ms(), "runs": runs,
        "long_only": long_only, "limit_bps": limit_bps, "limit_ref": limit_bps.map(|_| limit_ref),
    });
    // the delay every check ran with: the venue's default, as the screen starts from
    all["delay_ms"] = call(&h, "fill.state", json!({ "market": key }))["delay_ms"].clone();
    std::fs::write(&out, serde_json::to_vec(&all).unwrap()).expect("the answer can be written");
    eprintln!("written {} ({} runs, {:.0} s)", out.display(), all["runs"].as_array().map(|r| r.len()).unwrap_or(0), started.elapsed().as_secs_f64());
}

/// Was the bar that had closed last before `at` without a trade: the last trade the bot knew is older than a bar.
fn quiet(d: &truefill_core::data::Data, at: i64) -> Option<bool> {
    let step = d.t.get(1).zip(d.t.first()).map(|(b, a)| b - a)?;
    let k = d.t.partition_point(|x| x + step <= at).checked_sub(1)?;
    Some(!(d.v[k] > 0.0))
}

/// What one `fill.start` answered, with each priced trade's size, kept for the tables.
fn brief(bot: &(&str, &str, &str), size: f64, r: &Value, test: &Value, d: &truefill_core::data::Data) -> Value {
    if !r["error"].is_null() { panic!("{} did not run: {}", bot.0, r["error"]); }
    // matched by time and side: a bar that closed since may add a trade at the end, never inside the days checked
    let candle: Vec<&Value> = test["all"]["trades"].as_array().map(|t| t.iter().collect()).unwrap_or_default();
    let rows: Vec<Value> = r["rows"].as_array().into_iter().flatten().map(|x| {
        let c = candle.iter().find(|c| c["t_in"] == x["t_in"] && c["side"] == x["side"]).unwrap_or_else(|| panic!("{}: no candle trade at {}", bot.0, x["t_in"]));
        json!({
            "t_in": x["t_in"], "t_out": x["t_out"], "t_entry": x["t_entry"], "t_exit": x["t_exit"], "side": x["side"], "why": x["why"], "q": x["q"],
            "inp": c["inp"], "out": c["out"], "entry": x["entry"], "exit": x["exit"],
            "candles": x["candles"], "true_net": x["true_net"], "delay": x["delay"], "stop": x["stop"], "book": x["book"],
            "tries": x["tries"], "asked": x["asked"],
        })
    }).collect();
    // a skip with its candle trade: its dollars (an exit still not sold when the recording ends is listed with them), and
    // what a reader needs to price it by hand: the size (a turn's close takes its coins first, priced or not), the prices
    // and how it ended (`exit_why`: `why` is the skip's reason). A skip names no side, so a trade of its time that a priced
    // row already is does not count; `same_time` says how many candle trades were left to choose from (1: no doubt).
    let priced = |c: &Value| rows.iter().any(|x| x["t_in"] == c["t_in"] && x["side"] == c["side"]);
    let skips: Vec<Value> = r["skips"].as_array().into_iter().flatten().map(|x| {
        let left: Vec<&&Value> = candle.iter().filter(|c| c["t_in"] == x["t_in"] && !priced(c)).collect();
        let c = left.first();
        let of = |k: &str| c.map(|c| c[k].clone());
        json!({ "t_in": x["t_in"], "at": x["at"], "why": x["why"], "side": of("side"), "candles": of("net"), "t_out": of("t_out"),
            "q": of("q"), "inp": of("inp"), "out": of("out"), "exit_why": of("why"), "same_time": left.len() })
    }).collect();
    // the age of the last trade at each order counted from it: every entry, and every exit a bot asked for at a bar's open
    let mut moments: Vec<i64> = rows.iter().chain(skips.iter()).filter_map(|x| x["t_in"].as_i64()).collect();
    moments.extend(rows.iter().filter(|x| !matches!(x["why"].as_str(), Some("Stop" | "Take" | "Liquidated"))).filter_map(|x| x["asked"].as_i64()));
    let older = moments.iter().filter(|t| quiet(d, **t) == Some(true)).count();
    json!({
        "bot": bot.0, "class": bot.1, "title": bot.2, "size": size, "params": r["params"], "delay_ms": r["delay_ms"], "fee": r["fee"],
        "trades": r["trades"], "inside": r["inside"], "covered": r["covered"], "skipped": r["skipped"],
        "candles": r["candles"], "true_net": r["true_net"], "delay": r["delay"], "stop": r["stop"], "book": r["book"],
        "rows": rows, "skips": skips, "orders": moments.len(), "older": older,
    })
}

/// One order at one recorded moment (`fill.click`, the book view's click), and the best bid and ask every few
/// seconds of the minute around it (`fill.stage`): what a worst case looked like on the book.
fn book(args: &[String]) {
    let h = Host::open(Config { root: PathBuf::from(need(args, "--root")), python: PathBuf::from(need(args, "--python")), pythonpath: None }).expect("the folder");
    let m: Vec<&str> = need(args, "--market").split('/').collect();
    let key = json!({ "venue": m[0], "symbol": m[1], "tf": m.get(2).copied().unwrap_or("1h") });
    let at: i64 = need(args, "--at").parse().expect("--at is a time in ms");
    let side: i64 = need(args, "--side").parse().expect("--side is 1 or -1");
    let usd: f64 = need(args, "--usd").parse().expect("--usd is the order's size");
    let (t0, t1) = (at - 60_000, at + 60_000);
    let c = call(&h, "fill.click", json!({ "market": key, "t0": t0, "t1": t1, "t": at, "side": side, "usd": usd }));
    println!("{}", serde_json::to_string_pretty(&c).unwrap());
    let s = call(&h, "fill.stage", json!({ "market": key, "t0": t0, "t1": t1, "cols": 24, "rows": 20 }));
    if s["empty"] == true { println!("no recording there"); return; }
    for (k, (b, a)) in s["bid"].as_array().unwrap().iter().zip(s["ask"].as_array().unwrap()).enumerate() {
        println!("{:>+6.1}s  bid {:<12} ask {}", (t0 + k as i64 * s["step_ms"].as_i64().unwrap_or(0) - at) as f64 / 1000.0, b, a);
    }
}

/// The same order at every bar's open and at moments inside the bars (`fill.click`, the book view's click), buys and
/// sells: whether a bar's open is a worse moment to meet the book than any other.
fn moments(args: &[String]) {
    let h = Host::open(Config { root: PathBuf::from(need(args, "--root")), python: PathBuf::from(need(args, "--python")), pythonpath: None }).expect("the folder");
    let m: Vec<&str> = need(args, "--market").split('/').collect();
    let key = json!({ "venue": m[0], "symbol": m[1], "tf": m[2] });
    let step = step_ms(m[2]);
    let (a, b) = need(args, "--days").split_once("..").expect("--days is yyyy-mm-dd..yyyy-mm-dd");
    let usd: f64 = need(args, "--usd").parse().expect("--usd is the order's size");
    let offsets: [(i64, &str); 4] = [(0, "the bar's open"), (2_000, "2 s after it"), (30_000, "30 s after it"), (step / 2, "the middle of the bar")];
    // per moment kind: the cost of each order filled whole (bps of the touch), the touch's distance from the mid
    // (bps; half the spread), and the orders the book could not fill whole
    let mut got: Vec<(Vec<f64>, Vec<f64>, usize)> = vec![(Vec::new(), Vec::new(), 0); offsets.len()];
    let (d0, d1) = (day_ms(a), day_ms(b) + DAY_MS);
    let mut hour = d0;
    while hour < d1 {
        let (t0, t1) = (hour, hour + 3_600_000);
        for (k, (off, _)) in offsets.iter().enumerate() {
            let mut t = hour + off;
            while t < t1 - 2_000 {
                for side in [1, -1] {
                    let c = call(&h, "fill.click", json!({ "market": key, "t0": t0, "t1": t1, "t": t, "side": side, "usd": usd }));
                    match c["fill"]["bps"].as_f64() {
                        Some(bps) if f(&c["fill"]["left"]) <= 1e-9 => {
                            got[k].0.push(bps);
                            got[k].1.push((f(&c["fill"]["saw"]) - f(&c["fill"]["mid"])) / f(&c["fill"]["mid"]) * 1e4 * side as f64);
                        }
                        _ if c["fill"]["left"].as_f64().is_some_and(|l| l > 1e-9) => got[k].2 += 1,
                        _ => {}
                    }
                }
                t += step;
            }
        }
        hour = t1;
    }
    println!("| {} {} {}, ${usd} at | Orders | Too thin | Best price from the mid, bps: median | Best price over 50 bps from the mid | Walked the book over 100 bps |", venue_name(m[0]), m[1].trim_end_matches("-USDT-SWAP"), m[2]);
    println!("|---|---|---|---|---|---|");
    for (k, (_, name)) in offsets.iter().enumerate() {
        let (cost, half, thin) = &got[k];
        let n = cost.len() + thin;
        let share = |x: usize| format!("{x} ({:.1}%)", 100.0 * x as f64 / n.max(1) as f64);
        println!("| {name} | {n} | {thin} | {:.1} | {} | {} |", median(half), share(half.iter().filter(|b| **b > 50.0).count()), share(cost.iter().filter(|b| **b > 100.0).count()));
    }
}

// ---- the tables

fn f(v: &Value) -> f64 { v.as_f64().unwrap_or(0.0) }

fn usd(x: f64) -> String {
    let s = format!("{:.0}", x.abs());
    let mut o = String::new();
    for (i, c) in s.chars().enumerate() { if i > 0 && (s.len() - i) % 3 == 0 { o.push(','); } o.push(c); }
    format!("{}${o}", if x < 0.0 && o != "0" { "-" } else { "" })
}

fn size_name(x: f64) -> String {
    if x >= 1e6 { format!("${}M", x / 1e6) } else if x >= 1e3 { format!("${}k", x / 1e3) } else { format!("${x}") }
}

/// The trades of a set of runs: each one's gap in bps of its size (coins times the candle's entry price).
struct Sum {
    bots: usize,
    trades: usize,
    candles: f64,
    true_net: f64,
    delay: f64,
    stop: f64,
    book: f64,
    notional: f64,
    gaps: Vec<f64>,
    /// Trades that lost more than [`TAIL_BPS`] to the book, and their gap in USD.
    tail: usize,
    tail_usd: f64,
    skips: BTreeMap<String, usize>,
    up: usize,
    still_up: usize,
    up_candles: f64,
    up_true: f64,
}

const TAIL_BPS: f64 = 100.0;

fn gap_bps(x: &Value) -> f64 { (f(&x["true_net"]) - f(&x["candles"])) / (f(&x["q"]) * f(&x["inp"])) * 1e4 }

fn sum(runs: &[&Value], only: &dyn Fn(&Value) -> bool) -> Sum {
    let mut s = Sum { bots: 0, trades: 0, candles: 0.0, true_net: 0.0, delay: 0.0, stop: 0.0, book: 0.0, notional: 0.0, gaps: Vec::new(), tail: 0, tail_usd: 0.0, skips: BTreeMap::new(), up: 0, still_up: 0, up_candles: 0.0, up_true: 0.0 };
    for r in runs {
        for k in r["skips"].as_array().into_iter().flatten() { *s.skips.entry(k["why"].as_str().unwrap_or("?").to_string()).or_default() += 1; }
        let rows: Vec<&Value> = r["rows"].as_array().unwrap().iter().filter(|x| only(x)).collect();
        if rows.is_empty() { continue; }
        s.bots += 1;
        let (mut c, mut t) = (0.0, 0.0);
        for x in rows {
            s.trades += 1;
            c += f(&x["candles"]);
            t += f(&x["true_net"]);
            s.delay += f(&x["delay"]);
            s.stop += f(&x["stop"]);
            s.book += f(&x["book"]);
            s.notional += f(&x["q"]) * f(&x["inp"]);
            let g = gap_bps(x);
            s.gaps.push(g);
            if g < -TAIL_BPS { s.tail += 1; s.tail_usd += f(&x["true_net"]) - f(&x["candles"]); }
        }
        s.candles += c;
        s.true_net += t;
        if c > 0.0 { s.up += 1; s.up_candles += c; s.up_true += t; if t > 0.0 { s.still_up += 1; } }
    }
    s
}

fn all(_: &Value) -> bool { true }

fn median(v: &[f64]) -> f64 {
    if v.is_empty() { return f64::NAN; }
    let mut v = v.to_vec();
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len();
    if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 }
}

fn skipped(s: &Sum) -> String {
    let n: usize = s.skips.values().sum();
    if n == 0 { return "0".into(); }
    format!("{n} ({})", s.skips.iter().map(|(k, v)| format!("{v} {k}")).collect::<Vec<_>>().join(", "))
}

fn market_name(set: &Value) -> String {
    format!("{} {} {}", venue_name(set["venue"].as_str().unwrap()), set["symbol"].as_str().unwrap().trim_end_matches("-USDT-SWAP"), set["tf"].as_str().unwrap())
}

fn at_size<'a>(set: &'a Value, size: &Value) -> Vec<&'a Value> { set["runs"].as_array().unwrap().iter().filter(|r| r["size"] == *size).collect() }

/// A close the bot asked for under a name of its own (`"Cross"`) is a close at the bar's open, like `Signal`. (`End`,
/// the close of the last bar, is never inside the days: a test runs up to now.)
fn exit_kind(why: &str) -> &str { match why { "Stop" | "Take" | "Liquidated" | "End" => why, _ => "Close" } }

/// A whole number with thousands marked, never "-0".
fn whole(x: f64) -> String { let r = x.round(); if r == 0.0 { "0".into() } else { usd(r).replacen('$', "", 1) } }

/// bps with one decimal, never "-0.0".
fn bp(x: f64) -> String { let s = format!("{x:.1}"); if s == "-0.0" { "0.0".into() } else { s } }

fn table(files: &[String]) {
    let sets: Vec<Value> = files.iter().map(|p| serde_json::from_slice(&std::fs::read(p).expect("a file of `proof run`")).expect("JSON")).collect();

    println!("## The windows\n");
    println!("| Market | Days (UTC) | Recording | Taker fee | Delay | Sizes |");
    println!("|---|---|---|---|---|---|");
    for set in &sets {
        let days = set["days"].as_array().unwrap();
        println!("| {} | {} to {} ({} days) | {:.1} M events, {} MB | {:.3}% | {} ms | {} |", market_name(set), days[0].as_str().unwrap(), days[days.len() - 1].as_str().unwrap(), days.len(),
            f(&set["recording"]["events"]) / 1e6, set["recording"]["bytes"].as_u64().unwrap_or(0) / 1_000_000, f(&set["fee"]) * 100.0, set["delay_ms"],
            set["sizes"].as_array().unwrap().iter().map(|x| size_name(f(x))).collect::<Vec<_>>().join(", "));
    }

    println!("\n## Every market and size\n");
    println!("| Market | Size | Bots | Trades priced | Not priced | Candle net | True fill net | Gap | Gap per trade, bps: median / mean | Trades losing over {TAIL_BPS} bps | Bots up on candles: still up at true fill |");
    println!("|---|---|---|---|---|---|---|---|---|---|---|");
    for set in &sets {
        for size in set["sizes"].as_array().unwrap() {
            let s = sum(&at_size(set, size), &all);
            if s.trades == 0 { println!("| {} | {} | 0 | 0 | {} | | | | | | |", market_name(set), size_name(f(size)), skipped(&s)); continue; }
            println!("| {} | {} | {} | {} | {} | {} | {} | {} | {} / {} | {} ({}) | {} of {} ({} on candles, {} at true fill) |", market_name(set), size_name(f(size)), s.bots, s.trades, skipped(&s),
                usd(s.candles), usd(s.true_net), usd(s.true_net - s.candles), bp(median(&s.gaps)), bp((s.true_net - s.candles) / s.notional * 1e4), s.tail, usd(s.tail_usd),
                s.still_up, s.up, usd(s.up_candles), usd(s.up_true));
        }
    }

    // the Kuru study's price limit: an entry the book can not fill inside it is left out of both columns and counted;
    // an exit is tried until it is sold (see crates/fill/src/check.rs, `sell`), and one still open at the end is listed
    if sets.iter().any(|s| s["limit_bps"].is_number()) {
        println!("\n## The price limit\n");
        println!("| Market | Size | Limit | Entries not filled (left out of both columns) | Exits that took more than one order: trades, most orders, longest wait | Still open when the recording ends | Orders where the bar before had no trade |");
        println!("|---|---|---|---|---|---|---|");
        let mut still: Vec<String> = Vec::new();
        for set in &sets {
            let Some(bps) = set["limit_bps"].as_f64() else { continue };
            for size in set["sizes"].as_array().unwrap() {
                let runs = at_size(set, size);
                let skips: Vec<(&Value, &Value)> = runs.iter().flat_map(|r| r["skips"].as_array().into_iter().flatten().map(move |k| (*r, k))).collect();
                let entries = skips.iter().filter(|(_, k)| k["at"] == "entry" && k["why"] == "limit").count();
                let open: Vec<&(&Value, &Value)> = skips.iter().filter(|(_, k)| k["at"] == "exit" && k["why"] == "limit").collect();
                let rows: Vec<&Value> = runs.iter().flat_map(|r| r["rows"].as_array().into_iter().flatten()).collect();
                let again: Vec<&&Value> = rows.iter().filter(|x| x["tries"].as_u64().unwrap_or(1) > 1).collect();
                let most = again.iter().filter_map(|x| x["tries"].as_u64()).max().unwrap_or(0);
                let wait = again.iter().map(|x| x["t_exit"].as_i64().unwrap_or(0) - x["asked"].as_i64().unwrap_or(0)).max().unwrap_or(0);
                let (orders, older) = runs.iter().fold((0, 0), |(a, b), r| (a + r["orders"].as_u64().unwrap_or(0), b + r["older"].as_u64().unwrap_or(0)));
                let open_usd: f64 = open.iter().map(|(_, k)| f(&k["candles"])).sum();
                println!("| {} | {} | {} bps from {} | {} | {} | {} | {} of {} |", market_name(set), size_name(f(size)), bps,
                    if set["limit_ref"] == "mid" { "the mid" } else { "the last trade" }, entries,
                    if again.is_empty() { "0".to_string() } else { format!("{}, {} orders, {} min", again.len(), most, (wait + 59_999) / 60_000) },
                    if open.is_empty() { "0".to_string() } else { format!("{} ({} on candles)", open.len(), usd(open_usd)) }, older, orders);
                for (r, k) in open {
                    let t = k["t_in"].as_i64().unwrap_or(0);
                    still.push(format!("- {} {}, {}: in at {} {:02}:{:02} UTC, {} on candles, not sold by the end of the recording", market_name(set), size_name(f(size)),
                        r["title"].as_str().unwrap_or(""), date(t), t.rem_euclid(DAY_MS) / 3_600_000, t.rem_euclid(3_600_000) / 60_000, usd(f(&k["candles"]))));
                }
            }
        }
        if !still.is_empty() { println!("\n{}", still.join("\n")); }
    }

    println!("\n## Where the gap went (USD; delay + stop + book and fees = gap)\n");
    println!("| Market | Size | Delay | Stop | Book and fees | Gap |");
    println!("|---|---|---|---|---|---|");
    for set in &sets {
        for size in set["sizes"].as_array().unwrap() {
            let s = sum(&at_size(set, size), &all);
            if s.trades == 0 { continue; }
            println!("| {} | {} | {} | {} | {} | {} |", market_name(set), size_name(f(size)), usd(s.delay), usd(s.stop), usd(s.book), usd(s.true_net - s.candles));
        }
    }

    println!("\n## By how the trade ended (gap per trade, bps: median, and its sum in USD)\n");
    print!("| Market | Size |");
    let kinds = ["Close", "Stop", "Take"];
    for k in kinds { print!(" {k} |"); }
    println!();
    println!("|---|---|{}", "---|".repeat(kinds.len()));
    for set in &sets {
        for size in set["sizes"].as_array().unwrap() {
            if sum(&at_size(set, size), &all).trades == 0 { continue; }
            print!("| {} | {} |", market_name(set), size_name(f(size)));
            for k in kinds {
                let s = sum(&at_size(set, size), &|x: &Value| exit_kind(x["why"].as_str().unwrap_or("")) == k);
                if s.trades == 0 { print!(" |"); } else { print!(" {} trades, {} bps, {} |", s.trades, bp(median(&s.gaps)), usd(s.true_net - s.candles)); }
            }
            println!();
        }
    }

    for set in &sets {
        let sizes = set["sizes"].as_array().unwrap();
        let days = set["days"].as_array().unwrap();
        println!("\n## {}, {} to {}, every starter\n", market_name(set), days[0].as_str().unwrap(), days[days.len() - 1].as_str().unwrap());
        print!("| Bot | Trades in the days |");
        for s in sizes { print!(" {}: candles, true fill, gap bps |", size_name(f(s))); }
        println!();
        println!("|---|---|{}", "---|".repeat(sizes.len()));
        // in New bot's order, whatever order the checks finished in
        let ids: Vec<&str> = TEMPLATES.iter().map(|t| t.0).filter(|id| set["runs"].as_array().unwrap().iter().any(|r| r["bot"] == *id)).collect();
        for id in ids {
            let first = set["runs"].as_array().unwrap().iter().find(|r| r["bot"] == id).unwrap();
            print!("| {} | {} |", first["title"].as_str().unwrap(), first["inside"]);
            for size in sizes {
                let Some(r) = set["runs"].as_array().unwrap().iter().find(|r| r["bot"] == id && r["size"] == *size) else { print!(" |"); continue };
                let one = sum(&[r], &all);
                let n: usize = one.skips.values().sum();
                let note = if n > 0 { format!(", {n} not priced") } else { String::new() };
                if one.trades == 0 { print!(" {} |", if n > 0 { format!("{n} not priced") } else { "no trade".into() }); continue; }
                print!(" {}, {}, {}{note} |", usd(one.candles), usd(one.true_net), whole((one.true_net - one.candles) / one.notional * 1e4));
            }
            println!();
        }
    }

    println!("\n## The worst trades (gap in bps of the trade's size)\n");
    println!("| Market | Size | Bot | Entry (UTC) | Side | Exit | Candle net | True fill net | Gap, bps |");
    println!("|---|---|---|---|---|---|---|---|---|");
    for set in &sets {
        let sizes = set["sizes"].as_array().unwrap();
        for size in [&sizes[0], &sizes[sizes.len() - 1]] {
            let mut rows: Vec<(f64, &Value, &Value)> = Vec::new();
            for r in at_size(set, size) { for x in r["rows"].as_array().unwrap() { rows.push((gap_bps(x), r, x)); } }
            rows.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (g, r, x) in rows.iter().take(3) {
                let t = x["t_in"].as_i64().unwrap();
                println!("| {} | {} | {} | {} {:02}:{:02} | {} | {} | {} | {} | {} |", market_name(set), size_name(f(size)), r["title"].as_str().unwrap(), date(t), t.rem_euclid(DAY_MS) / 3_600_000, t.rem_euclid(3_600_000) / 60_000,
                    if x["side"].as_i64() == Some(1) { "long" } else { "short" }, x["why"].as_str().unwrap(), usd(f(&x["candles"])), usd(f(&x["true_net"])), whole(*g));
            }
        }
    }
}

fn venue_name(id: &str) -> &str {
    match id { "okx" => "OKX", "kuru" => "Kuru", "lighter" => "Lighter", "hyperliquid" => "Hyperliquid", "binance" => "Binance", x => x }
}

// ---- real orders (docs/real-orders.md)

/// What a gap is in bps of the real price.
fn bps(x: f64, real: f64) -> f64 { (x - real).abs() / real * 1e4 }

/// `real --orders <file> [--blocks 2000] [--fee 0.0002] --out <file.json>`. One order a line, `#` starts a note:
/// `kuru,<transaction hash>`. Each is priced on the book of the block before it, read from `--blocks` blocks earlier
/// (2,000 blocks: about ten minutes), with no delay: the chain says when the venue acted, so only the book is tested.
/// The candle price is the last public trade before that block, the price a test on one-minute candles would see.
fn real(args: &[String]) {
    use truefill_core::tape::Event;
    use truefill_fill::Cfg;
    let text = std::fs::read_to_string(need(args, "--orders")).expect("the orders file");
    let blocks: u64 = opt(args, "--blocks").map_or(2_000, |b| b.parse().expect("--blocks is a number"));
    let fee: f64 = opt(args, "--fee").map_or(0.0002, |f| f.parse().expect("--fee is a share, 0.0002 = 2 bps"));
    let out = need(args, "--out");
    let kuru = truefill_data::Kuru::new();
    let cancel = AtomicBool::new(false);
    let mut rows: Vec<Value> = Vec::new();
    println!("{:>3}  {:<5} {:>4} {:>12} {:>12} {:>12} {:>12} {:>8} {:>8}  note", "n", "mkt", "side", "usd", "real", "true fill", "candle", "true bp", "cand bp");
    for (n, line) in text.lines().enumerate().map(|(i, l)| (i + 1, l.split('#').next().unwrap_or("").trim())) {
        if line.is_empty() { continue; }
        let parts: Vec<&str> = line.split(',').map(str::trim).collect();
        let row = match parts[..] {
            ["kuru", tx] => (|| -> Result<Value, String> {
                let tk = kuru.taker(tx).map_err(|e| e.to_string())?;
                let (first, last) = (tk.block.saturating_sub(blocks).max(2), tk.block + 1);
                let mut ev: Vec<Event> = Vec::new();
                kuru.replay_blocks(tk.symbol, first, last, None, &mut |e| { ev.push(e); Ok(()) }, &mut |_, _, _, _| {}, &cancel).map_err(|e| e.to_string())?;
                let t = kuru.block_ms(first, last, tk.block).map_err(|e| e.to_string())?;
                // the replay's own prints of this block: with nothing before it in the block, they are this order's fills
                let printed: f64 = ev.iter().filter_map(|e| match e { Event::Trade { t: at, size, .. } if *at == t => Some(*size), _ => None }).sum();
                let cfg = Cfg { gap_ms: 65_000, ..Cfg::new(0, fee) };
                let f = truefill_fill::market(&ev, t - 1, tk.side, tk.coins, &cfg).map_err(|e| e.to_string())?;
                let candle = ev.iter().rev().find_map(|e| match e { Event::Trade { t: at, price, .. } if *at < t => Some(*price), _ => None });
                let (tb, cb) = (bps(f.avg, tk.avg), candle.map(|c| bps(c, tk.avg)));
                let mut note = Vec::new();
                if !tk.others.is_empty() { note.push(format!("{} other contract(s): not one book's order", tk.others.len())); }
                if tk.before > 0 { note.push(format!("{} log(s) of others earlier in its block", tk.before)); }
                if f.left > 0.0 { note.push("the book ran out".to_string()); }
                if tk.before == 0 && (printed - tk.coins).abs() > tk.coins * 1e-9 { note.push(format!("the replay printed {printed} coins at its block, the receipt {}", tk.coins)); }
                let counted = tk.others.is_empty() && tk.before == 0;
                Ok(json!({ "n": n, "venue": "kuru", "symbol": tk.symbol, "tx": tx, "block": tk.block, "t": t, "side": tk.side, "coins": tk.coins,
                    "usd": tk.coins * tk.avg, "fills": tk.fills, "real": tk.avg, "true_fill": f.avg, "levels": f.levels, "touch": f.touch, "mid": f.mid_before,
                    "candle": candle, "true_bps": tb, "candle_bps": cb, "closer": cb.map(|c| tb < c - TIE), "further": cb.map(|c| tb > c + TIE), "counted": counted, "note": note }))
            })(),
            ["hyperliquid", coin, side, coins, avg, t] => hl_taker(args, n, coin, side, coins, avg, t),
            ["hyperliquid-limit", coin, side, price, coins, placed, ended, filled] => hl_limit(args, n, coin, side, price, coins, placed, ended, filled),
            _ => Err(format!("line {n}: not an order this reads (see the head of this file)")),
        };
        if let Ok(r) = &row {
            if r["kind"] == "limit" {
                let when = |k: &str| r[k].as_i64().map_or("not filled".to_string(), |x| format!("after {:.1} s", (x - r["placed"].as_i64().unwrap_or(x)) as f64 / 1e3));
                println!("{n:>3}  {:<5} {:>4} limit {} x {}: real {}, true fill {}  {}", r["symbol"].as_str().unwrap_or(""), if r["side"] == 1 { "buy" } else { "sell" },
                    r["coins"], r["price"], when("real_filled"), when("true_filled"), r["note"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join("; "));
                rows.push(r.clone());
                continue;
            }
        }
        match row {
            Ok(r) => {
                let f = |k: &str| r[k].as_f64().map_or("-".to_string(), |x| format!("{x:.6}"));
                let b = |k: &str| r[k].as_f64().map_or("-".to_string(), |x| format!("{x:.2}"));
                let notes: Vec<&str> = r["note"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                println!("{n:>3}  {:<5} {:>4} {:>12.2} {:>12} {:>12} {:>12} {:>8} {:>8}  {}", r["symbol"].as_str().unwrap_or(""), if r["side"] == 1 { "buy" } else { "sell" },
                    r["usd"].as_f64().unwrap_or(0.0), f("real"), f("true_fill"), f("candle"), b("true_bps"), b("candle_bps"), notes.join("; "));
                rows.push(r);
            }
            Err(e) => { println!("{n:>3}  {e}"); rows.push(json!({ "n": n, "error": e })); }
        }
    }
    let limits: Vec<&Value> = rows.iter().filter(|r| r["kind"] == "limit" && r["counted"] == true).collect();
    let counted: Vec<&Value> = rows.iter().filter(|r| r["counted"] == true && r["kind"] != "limit").collect();
    let closer = counted.iter().filter(|r| r["closer"] == true).count();
    let further = counted.iter().filter(|r| r["further"] == true).count();
    let mut gaps: Vec<f64> = counted.iter().filter_map(|r| r["true_bps"].as_f64()).collect();
    gaps.sort_by(f64::total_cmp);
    let median = if gaps.is_empty() { None } else { Some(gaps[gaps.len() / 2]) };
    println!("\ntaker orders counted {} of {}: true fill closer than the candle on {closer}, the same on {}, further on {further}; median true fill gap {} bps",
        counted.len(), rows.iter().filter(|r| r["kind"] != "limit").count(), counted.len() - closer - further, median.map_or("-".to_string(), |m| format!("{m:.2}")));
    let (right, in_time) = (limits.iter().filter(|r| r["right"] == true).count(), limits.iter().filter(|r| r["in_time"] == true).count());
    let both = limits.iter().filter(|r| r["in_time"].is_boolean()).count();
    if !limits.is_empty() { println!("limit orders counted {}: filled or not as predicted on {right}; of {both} filled in both, {in_time} within the time of the mark", limits.len()); }
    std::fs::write(out, serde_json::to_string_pretty(&json!({ "rows": rows, "counted": counted.len(), "closer": closer, "further": further, "median_true_bps": median,
        "limits": limits.len(), "limits_right": right, "limits_filled_in_both": both, "limits_in_time": in_time })).unwrap()).expect("the out file");
}

/// Hyperliquid's fees at the base tier.
const HL_TAKER: f64 = 0.00045;
const HL_MAKER: f64 = 0.00015;

fn side_of(s: &str) -> Result<i8, String> { match s { "buy" => Ok(1), "sell" => Ok(-1), _ => Err(format!("{s}: a side is buy or sell")) } }
fn number<T: std::str::FromStr>(s: &str) -> Result<T, String> { s.parse().map_err(|_| format!("{s} is not a number")) }

/// Truefill's recording of one coin around `[from, to]`.
fn hl_tape(args: &[String], coin: &str, from: i64, to: i64) -> Result<Vec<truefill_core::tape::Event>, String> {
    let file = PathBuf::from(opt(args, "--tapes").ok_or("a Hyperliquid order needs --tapes <folder>")?).join(format!("{coin}.tape"));
    let ev = truefill_live::read(&file, from, to).map_err(|e| format!("{}: {e}", file.display()))?;
    if ev.is_empty() { return Err(format!("{} holds nothing of that time", file.display())); }
    Ok(ev)
}

/// A taker order: priced on the last book before the venue's own time of it. That book is from an earlier block:
/// the venue stamps a book and the trades it already holds with the same time.
fn hl_taker(args: &[String], n: usize, coin: &str, side: &str, coins: &str, avg: &str, t: &str) -> Result<Value, String> {
    use truefill_core::tape::Event;
    use truefill_fill::Cfg;
    let (side, coins, real, t): (i8, f64, f64, i64) = (side_of(side)?, number(coins)?, number(avg)?, number(t)?);
    let ev = hl_tape(args, coin, t - 600_000, t + 10_000)?;
    let f = truefill_fill::market(&ev, t - 1, side, coins, &Cfg { book_first: true, ..Cfg::new(0, HL_TAKER) }).map_err(|e| e.to_string())?;
    let candle = ev.iter().rev().find_map(|e| match e { Event::Trade { t: at, price, .. } if *at < t => Some(*price), _ => None });
    let (tb, cb) = (bps(f.avg, real), candle.map(|c| bps(c, real)));
    let mut note = Vec::new();
    if f.left > 0.0 { note.push("the book ran out"); }
    if candle.is_none() { note.push("no trade before it in the recording"); }
    Ok(json!({ "n": n, "venue": "hyperliquid", "kind": "taker", "symbol": coin, "t": t, "side": side, "coins": coins, "usd": coins * real, "real": real,
        "true_fill": f.avg, "levels": f.levels, "touch": f.touch, "mid": f.mid_before, "candle": candle, "true_bps": tb, "candle_bps": cb,
        "closer": cb.map(|c| tb < c - TIE), "further": cb.map(|c| tb > c + TIE), "counted": candle.is_some(), "note": note }))
}

/// One order resting from a moment on until another, or until it is filled.
struct Resting {
    side: i8,
    price: f64,
    coins: f64,
    from: i64,
    to: i64,
}

impl truefill_fill::Maker for Resting {
    fn refresh_ms(&self) -> i64 { 0 }
    fn on_fill(&self) -> bool { false }
    fn on_touch(&self) -> bool { false }
    fn decide(&mut self, seen: &truefill_fill::Seen) -> Result<Option<Vec<truefill_fill::Want>>, String> {
        let there = seen.t >= self.from && seen.t < self.to && (seen.fills == 0 || !seen.quotes.is_empty());
        Ok(Some(if there { vec![truefill_fill::Want { side: self.side, price: self.price, coins: self.coins }] } else { Vec::new() }))
    }
}

/// A limit order: put on Truefill's quoting venue behind everything the last book before it showed at its price, with
/// no delay (the venue's own record says when it came and went), and left there as long as the real one.
#[allow(clippy::too_many_arguments)]
fn hl_limit(args: &[String], n: usize, coin: &str, side: &str, price: &str, coins: &str, placed: &str, ended: &str, filled: &str) -> Result<Value, String> {
    use truefill_fill::{QuoteCfg, Quoter, Rule, Sides, Size, Spread, GAP_MS};
    let (side, price, coins, placed, ended): (i8, f64, f64, i64, i64) = (side_of(side)?, number(price)?, number(coins)?, number(placed)?, number(ended)?);
    let real: Option<i64> = if filled == "-" { None } else { Some(number(filled)?) };
    let ev = hl_tape(args, coin, placed - 60_000, ended)?;
    let from = ev.iter().map(|e| e.t()).take_while(|t| *t < placed).fold(i64::MIN, i64::max);
    if from == i64::MIN { return Err("the recording begins after the order".into()); }
    // the venue's prices have five significant figures
    let tick = 10f64.powi((price.log10().floor() as i32 - 4).min(0));
    let rule = Rule { spread: Spread::Ticks(1.0), size: Size::Coins(coins), refresh_ms: 0, max_inv: 0.0, skew_bps: 0.0, sides: Sides::Both };
    let cfg = QuoteCfg { rule, submit_ms: 0, cancel_ms: 0, maker_fee: HL_MAKER, taker_fee: HL_TAKER, gap_ms: GAP_MS, book_first: true, tick: Some(tick) };
    let mut q = Quoter::new(cfg).with_maker(Box::new(Resting { side, price, coins, from, to: ended }));
    q.push(&ev);
    q.finish();
    let a = q.answer();
    // what is still open at the end was not filled
    let whole = a.fills.iter().map(|f| f.coins).sum::<f64>() >= coins * (1.0 - 1e-9);
    let sim = a.fills.last().filter(|_| whole).map(|f| f.t);
    let last = ev.iter().map(|e| e.t()).fold(i64::MIN, i64::max);
    let mut note: Vec<String> = Vec::new();
    if a.holes > 0 { note.push(format!("{} hole(s) in the recording", a.holes)); }
    if a.refused > 0 { note.push("it would have taken liquidity on the recorded book".into()); }
    if last < ended - GAP_MS && real.is_none_or(|r| last < r) { note.push("the recording ends before the order".into()); }
    let counted = a.holes == 0 && note.iter().all(|x| !x.starts_with("the recording ends"));
    let in_time = match (real, sim) { (Some(r), Some(s)) => Some((r - s).abs() as f64 <= f64::max(30_000.0, 0.25 * (r - placed) as f64)), _ => None };
    Ok(json!({ "n": n, "venue": "hyperliquid", "kind": "limit", "symbol": coin, "side": side, "price": price, "coins": coins, "usd": coins * price,
        "placed": placed, "ended": ended, "real_filled": real, "true_filled": sim, "right": real.is_some() == sim.is_some(), "in_time": in_time, "counted": counted, "note": note }))
}
