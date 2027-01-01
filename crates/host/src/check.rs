//! What a packaged app proves about itself before it is shipped (`truefill-app --self-check`, run by
//! `scripts/make_dmg.sh` and the Windows workflow), with nothing from the machine and no network:
//!
//! 1. the starter bot MaCross on the sample, run by the app's own Python: the golden figure (+5,066.73 in 118 trades);
//! 2. the order book path: a written recording (the same twelve minutes every time, `book_stream`) quoted by the
//!    built-in rule and by a Python maker bot, through the same simulator as true fill. Their answers are pinned
//!    (`RULE`, `MAKER`): a build whose library, worker or simulator moved gives another answer and fails;
//! 3. a feature that is off is off: Bring trades answers only when its switch is on (`cmd::bring_switch`).
//!
//! `crates/host/tests/check.rs` runs it with the package's environment, so the pinned figures are checked by
//! `cargo test` before any release is built.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use truefill_core::tape::Event;

use crate::{dispatch, Host};

/// The golden figure of the starter bot on the sample.
pub const GOLDEN: (f64, usize) = (5066.73, 118);
/// The built-in rule on `book_stream` (fills, profit at the mid).
pub const RULE: (u64, f64) = (1003, -698.68);
/// The maker bot `MAKER_BOT` on `book_stream` (fills, profit at the mid).
pub const MAKER: (u64, f64) = (270, -87.93);

/// The maker bot the check writes: a tick outside the touch, leaning against what it holds.
pub const MAKER_BOT: &str = r#"from truefill import Maker, Param


class Lean(Maker):
    """A tick outside the best prices, leaning against what is held."""

    usd = Param(300, 50, 2000)
    refresh_ms = 700

    def on_book(self, book):
        coins = self.usd / book.mid
        lean = max(-2, min(2, round(self.held * book.mid / self.usd)))
        if book.why == "fill":
            print(book.t, "held", round(self.held, 4))
        bid = book.bid - (1 + max(lean, 0)) * book.tick
        ask = book.ask + (1 + max(-lean, 0)) * book.tick
        return [self.bid(bid, coins), self.bid(bid - 3 * book.tick, coins), self.ask(ask, coins)]
"#;

/// Twelve minutes of a SOL book a cent apart around a walking mid, with trades that take the touch and now and then a
/// few levels, a whole book every minute. The same events on every machine (a fixed seed, integer prices).
pub fn book_stream() -> Vec<Event> {
    let mut seed = 11u64;
    let mut rnd = |n: u64| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (seed >> 33) % n };
    let (t0, mut mid) = (1_800_000_000_000i64, 10_000i64);
    let mut book: std::collections::BTreeMap<(i8, i64), f64> = Default::default();
    let mut ev = Vec::new();
    for n in 0..7_200i64 {
        let t = t0 + n * 100 + rnd(40) as i64;
        mid += [1, -1, 0, 0, 1, -1, 2][rnd(7) as usize];
        let mut now: std::collections::BTreeMap<(i8, i64), f64> = Default::default();
        for k in 1..=20 {
            now.insert((1, mid - k), 5.0 + ((mid - k) % 13) as f64);
            now.insert((-1, mid + k), 4.0 + ((mid + k) % 11) as f64);
        }
        if n % 600 != 0 && rnd(3) == 0 {
            let side: i8 = if rnd(2) == 0 { 1 } else { -1 };
            let mut prices: Vec<i64> = book.keys().filter(|k| k.0 == -side).map(|k| k.1).collect();
            if side < 0 { prices.reverse(); }
            let deep = 1 + if rnd(8) == 0 { 1 + rnd(4) as usize } else { 0 };
            for (j, p) in prices.iter().take(deep).enumerate() {
                let size = if j + 1 == deep.min(prices.len()) { 1.0 + rnd(6) as f64 } else { book[&(-side, *p)] };
                ev.push(Event::Trade { t, price: *p as f64 / 100.0, size, side, hidden: false });
            }
        }
        if n % 600 == 0 {
            let bids = now.iter().rev().filter(|(k, _)| k.0 == 1).map(|(k, s)| (k.1 as f64 / 100.0, *s)).collect();
            let asks = now.iter().filter(|(k, _)| k.0 == -1).map(|(k, s)| (k.1 as f64 / 100.0, *s)).collect();
            ev.push(Event::Book { t, bids, asks });
        } else {
            for k in book.keys().filter(|k| !now.contains_key(k)) { ev.push(Event::Level { t, side: k.0, price: k.1 as f64 / 100.0, size: 0.0 }); }
            for (k, s) in now.iter().filter(|(k, s)| book.get(k) != Some(s)) { ev.push(Event::Level { t, side: k.0, price: k.1 as f64 / 100.0, size: *s }); }
        }
        book = now;
    }
    ev
}

/// Write `book_stream` as a recording of Hyperliquid SOL in the data folder `root` (where `Host` reads recordings).
pub fn write_recording(root: &Path) -> std::io::Result<()> {
    let dir = root.join("tapes/hyperliquid/SOL");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("market"), "SOL")?;
    let ev = book_stream();
    let mut w = truefill_live::Writer::open(&dir.join(format!("{}.tape", ev[0].t())))?;
    for e in &ev { w.push(e.clone())?; }
    w.flush()?;
    Ok(())
}

/// A job to its end, at most two minutes: its line (`state`, `result`, `error`).
fn finish(h: &Arc<Host>, started: &Value) -> Value {
    let Some(id) = started["result"]["job"].as_str() else { return json!({ "state": "failed", "error": started["error"] }) };
    let until = Instant::now() + Duration::from_secs(120);
    loop {
        let j = h.jobs.get(id).unwrap_or(Value::Null);
        if j["state"] != "running" || Instant::now() > until { return j; }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn same(a: f64, b: f64) -> bool { (a - b).abs() < 0.005 }

/// One quote test on the written recording: `{fills, pnl, ok, error}` against the pinned `(fills, pnl)`.
fn quoted(h: &Arc<Host>, args: Value, pinned: (u64, f64)) -> Value {
    let done = finish(h, &dispatch(h, "quote.test", args));
    let a = &done["result"]["answer"];
    let (fills, pnl) = (a["fills_n"].as_u64(), a["pnl"].as_f64());
    let ok = done["state"] == "done" && fills == Some(pinned.0) && pnl.is_some_and(|p| same(p, pinned.1));
    json!({ "ok": ok, "fills": fills, "pnl": pnl, "want": { "fills": pinned.0, "pnl": pinned.1 }, "error": done["error"] })
}

/// Run every check in the data folder `root` (made for the check; written to, never read from the user's own).
/// The answer is one JSON object; `ok` is true only when all of them hold. `net` and `trades` stay at the top
/// level: the Windows workflow reads them.
pub fn self_check(h: &Arc<Host>, root: &Path) -> Value {
    let a = dispatch(h, "test.run", json!({ "file": "ma_cross.py" }));
    let all = &a["result"]["all"];
    let (net, trades) = (all["net"].as_f64(), all["trades"].as_array().map(|t| t.len()));
    let golden = net.is_some_and(|n| same(n, GOLDEN.0)) && trades == Some(GOLDEN.1);

    let book = match write_recording(root).and_then(|_| {
        std::fs::create_dir_all(root.join("bots"))?;
        std::fs::write(root.join("bots/self_check_maker.py"), MAKER_BOT)
    }) {
        Err(e) => json!({ "ok": false, "error": format!("the recording could not be written: {e}") }),
        Ok(()) => {
            let m = json!({ "venue": "hyperliquid", "symbol": "SOL" });
            let rule = quoted(h, json!({ "market": m }), RULE);
            let maker = quoted(h, json!({ "market": m, "bot": { "file": "self_check_maker.py" } }), MAKER);
            json!({ "ok": rule["ok"] == true && maker["ok"] == true, "rule": rule, "maker": maker })
        }
    };
    // a feature that is off answers nothing: Bring trades (#844) is refused unless its switch is on
    let answers = dispatch(h, "bring.list", json!({}))["ok"] == true;
    let bring = json!({ "ok": answers == crate::cmd::bring_switch(), "switch": crate::cmd::bring_switch(), "answers": answers });
    json!({
        "ok": golden && book["ok"] == true && bring["ok"] == true,
        "bot": "ma_cross.py", "net": net, "trades": trades, "golden": golden, "error": a["error"],
        "book": book, "bring": bring,
    })
}
