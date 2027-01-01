//! What the bell says on its own: a long test that is done, a recording that lost its venue for a while, the Vote
//! screen's "Tell me at 80%" and an indicator's "Tell me when" (it crosses a level). One thread looks while the app is open; nothing here reaches outside the Mac
//! but the update of a market an alert is about.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::ctx::{bad, now_ms, Host, Key, Res};

/// A test or an optimise run that took less than this is not "long".
pub const LONG_MS: i64 = 20_000;
/// A recording that lost its venue for less than this says nothing (a venue closes a line now and then).
pub const GAP_MS: i64 = 60_000;
/// "Tell me at 80%": the share of the voters that say the same.
pub const LEVEL: f64 = 80.0;
const LOOK_MS: u64 = 2_000;
/// The vote is asked again this often, and a market that fell behind is updated at most this often.
const VOTE_MS: i64 = 60_000;
const UPDATE_MS: i64 = 300_000;

/// The switch of the Settings card "Tell me when" (`settings.notify.<what>`).
pub fn wants(h: &Host, what: &str, or: bool) -> bool { super::app::settings(h)["notify"][what].as_bool().unwrap_or(or) }

fn hm(t: i64) -> String { let c = super::test::civil(t); format!("{:02}:{:02}", c.3, c.4) }
/// "19 Dec 15:41": a time of the last days, the way the screens write it.
fn day_hm(t: i64) -> String { let c = super::test::civil(t); format!("{:02} {} {}", c.2, super::market::MON[(c.1 - 1) as usize], hm(t)) }

/// The coin of a venue's symbol, for a sentence: SOLUSDT, SOL-USDT-SWAP, SOLUSD and kPEPE, 1000PEPEUSDT are SOL and PEPE
/// (the screens' own rule, `baseOf` in app/src/ui/index.tsx).
pub fn coin(symbol: &str) -> &str {
    let up = symbol.to_ascii_uppercase();
    let mut s = if up.ends_with("-SWAP") { &symbol[..symbol.len() - 5] } else { symbol };
    let u = s.to_ascii_uppercase();
    if let Some(q) = ["USDT", "USDC", "USD", "PERP"].iter().find(|q| u.ends_with(**q)) {
        s = &s[..s.len() - q.len()];
        s = s.strip_suffix(|c| matches!(c, '-' | '_' | '/' | ':')).unwrap_or(s);
    }
    for p in ["1000000", "1000", "k"] {
        if let Some(r) = s.strip_prefix(p) { if r.starts_with(|c: char| c.is_ascii_uppercase()) { s = r; } break; }
    }
    if s.is_empty() { symbol } else { s }
}

/// A price as the venue gave it, with its thousands apart: 47,347.5.
fn exact(x: f64) -> String {
    let s = x.to_string();
    let (i, f) = s.split_once('.').map(|(i, f)| (i, Some(f))).unwrap_or((&s, None));
    let Ok(n) = i.parse::<u64>() else { return s };
    format!("{}{}", super::paper::run::group(n), f.map(|f| format!(".{f}")).unwrap_or_default())
}

/// "4 min", "1 h 20 min", "2 days".
pub fn span(ms: i64) -> String {
    let m = (ms as f64 / 60_000.0).round() as i64;
    if m < 60 { return format!("{} min", m.max(1)); }
    if m < 48 * 60 { return if m % 60 == 0 { format!("{} h", m / 60) } else { format!("{} h {} min", m / 60, m % 60) }; }
    format!("{} days", (m as f64 / 1440.0).round() as i64)
}

/// A job that took long is done: one line in the bell, when the person asked for it.
pub fn done(h: &Host, started: i64, title: String, text: String, link: String, tone: Option<&str>) {
    if now_ms() - started < LONG_MS || !wants(h, "test_done", false) { return; }
    h.emit("notify", json!({ "kind": "test", "title": title, "text": text, "link": link, "icon": "flask", "tone": tone }));
}

// ---- "Tell me at 80%"

#[derive(Clone, Serialize, Deserialize)]
struct Alert {
    venue: String,
    symbol: String,
    /// The bars the vote is taken on: H1, H4 or D1.
    tf: String,
    /// The voters left out when it was set.
    #[serde(default)]
    out: Vec<String>,
    /// It was true the last time it was looked at: the bell rings when it becomes true, not while it stays so.
    #[serde(default)]
    was: bool,
}

fn alerts(h: &Host) -> Vec<Alert> { h.read::<Vec<Alert>>("alerts.json").unwrap_or_default() }
fn bars(tf: Option<&str>) -> &'static str { match tf { Some("H4") => "H4", Some("D1") => "D1", _ => "H1" } }

/// Whether the vote of this market on these bars has its alert on.
pub fn has(h: &Host, k: &Key, tf: &str) -> bool { alerts(h).iter().any(|a| a.venue == k.venue && a.symbol == k.symbol && a.tf == bars(Some(tf))) }

/// `combine.alert {market, tf, out, on}`: turn "Tell me at 80%" on or off for a market's vote. `now` says whether
/// it is true already; the bell rings the next time it becomes true.
pub fn alert(h: &Arc<Host>, a: &Value) -> Res {
    let k = h.key(a)?;
    let tf = bars(a["tf"].as_str());
    let on = a["on"].as_bool().ok_or_else(|| bad("say on: true or false"))?;
    let mut list = alerts(h);
    list.retain(|x| !(x.venue == k.venue && x.symbol == k.symbol && x.tf == tf));
    let mut now = false;
    if on {
        if list.len() >= 50 { return Err(bad("There are 50 of these already. Turn one off first.")); }
        let out: Vec<String> = a["out"].as_array().map(|l| l.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        let mut x = Alert { venue: k.venue.clone(), symbol: k.symbol.clone(), tf: tf.into(), out, was: false };
        now = look(h, &x)?.agree();
        x.was = now;
        list.push(x);
    }
    h.write("alerts.json", &list)?;
    Ok(json!({ "on": on, "now": now, "level": LEVEL }))
}

/// The newest bar of a vote: the share that says up, and how many say up and down.
struct Now { share: f64, up: u64, down: u64, voters: usize }
impl Now {
    fn agree(&self) -> bool { self.share >= LEVEL || self.share <= 100.0 - LEVEL }
}

fn look(h: &Arc<Host>, a: &Alert) -> Result<Now, crate::ctx::Fail> {
    let v = super::combine::call(h, "vote", &json!({ "market": { "venue": a.venue, "symbol": a.symbol, "tf": "1h" }, "tf": a.tf, "out": a.out }))?;
    let last = |k: &str| v[k].as_array().and_then(|l| l.last()).cloned().unwrap_or(Value::Null);
    let voters = v["voters"].as_array().map(|l| l.iter().filter(|x| x["out"] != true).count()).unwrap_or(0);
    Ok(Now { share: last("share").as_f64().unwrap_or(50.0), up: last("up").as_u64().unwrap_or(0), down: last("down").as_u64().unwrap_or(0), voters })
}

/// One look at every alert: bring its market's hours up to now when a bar closed since, ring when the vote
/// reaches the level. A market that is not on this Mac any more keeps its alert and says nothing.
fn votes(h: &Arc<Host>, asked: &mut HashMap<String, i64>) {
    let mut list = alerts(h);
    if list.is_empty() { return; }
    let (now, held) = (now_ms(), h.store.held());
    let mut changed = false;
    for a in list.iter_mut() {
        let id = format!("{}/{}", a.venue, a.symbol);
        if let Some(x) = held.iter().find(|x| x.venue == a.venue && x.symbol == a.symbol && x.tf == "1h") {
            // the bar after the last one held has opened: the last one is closed and can be fetched
            if now - x.last >= 3_600_000 + 30_000 && now - asked.get(&id).copied().unwrap_or(0) >= UPDATE_MS {
                asked.insert(id, now);
                let _ = super::market::call(h, "update", &json!({ "market": { "venue": a.venue, "symbol": a.symbol, "tf": "1h" } }));
            }
        }
        let Ok(v) = look(h, a) else { continue };
        let is = v.agree();
        if is && !a.was {
            let up = v.share >= LEVEL;
            let n = if up { v.up } else { v.down };
            h.emit("notify", json!({ "kind": "vote", "tone": if up { "up" } else { "dn" }, "icon": a.symbol,
                "title": format!("{}: {n} of {} indicators say {}", coin(&a.symbol), v.voters, if up { "up" } else { "down" }),
                "text": format!("{:.0}% of the ones that vote, on {} bars", if up { v.share } else { 100.0 - v.share }, a.tf),
                "link": format!("combine/vote?venue={}&symbol={}&tf={}", a.venue, enc(&a.symbol), a.tf) }));
        }
        if is != a.was { a.was = is; changed = true; }
    }
    // the list may have changed on the screen meanwhile: only the marks of the ones still there are written
    if changed {
        let mut fresh = alerts(h);
        for f in fresh.iter_mut() { if let Some(a) = list.iter().find(|a| a.venue == f.venue && a.symbol == f.symbol && a.tf == f.tf) { f.was = a.was; } }
        let _ = h.write("alerts.json", &fresh);
    }
}

/// A symbol as part of a link (`xyz:XYZ100`, `BTC-USDT`).
fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

// ---- "Tell me when" of an indicator: it crosses a level

/// One alert of an indicator's settings sheet: one per market, timeframe and indicator.
#[derive(Clone, Serialize, Deserialize)]
struct Crossing {
    market: Key,
    /// The indicator and its numbers.
    id: String,
    #[serde(default)]
    p: Value,
    /// What its name was with those numbers ("RSI 14").
    label: String,
    /// The level its line crosses; nothing for one drawn on the price, whose line the close crosses.
    #[serde(default)]
    level: Option<f64>,
    /// 1 up, -1 down.
    dir: i64,
    /// Open time of the newest bar that was looked at: every bar is looked at once, after it is over.
    seen: i64,
}

const CROSSINGS: &str = "crossings.json";
/// The ones that are kept. One set on a figure of another venue, when the sample market still had them, can not ring any more.
fn crossings(h: &Host) -> Vec<Crossing> {
    h.read::<Vec<Crossing>>(CROSSINGS).unwrap_or_default().into_iter().filter(|c| truefill_core::ind::needs(&c.id).is_none()).collect()
}

impl Crossing {
    fn same(&self, k: &Key, id: &str) -> bool { self.market == *k && self.id == id }
    fn number(v: f64) -> String { format!("{}", (v * 1e6).round() / 1e6) }
    /// "RSI 14 crosses below 30", "the price crosses above Exponential average 15".
    fn words(&self, verb: &str) -> String {
        let way = if self.dir > 0 { "above" } else { "below" };
        match self.level { Some(l) => format!("{} {verb} {way} {}", self.label, Self::number(l)), None => format!("the price {verb} {way} {}", self.label) }
    }
    fn show(&self) -> Value { json!({ "market": self.market, "id": self.id, "label": self.label, "level": self.level, "dir": self.dir, "p": self.p, "text": self.words("crosses") }) }
}

/// The alert an indicator has on this market and timeframe, for its settings sheet.
pub fn crossing(h: &Host, k: &Key, id: &str) -> Option<Value> { crossings(h).iter().find(|c| c.same(k, id)).map(|c| c.show()) }

/// `ind.alerts`: every one that is on, for Settings.
pub fn crossing_list(h: &Host) -> Value { json!({ "alerts": crossings(h).iter().map(|c| c.show()).collect::<Vec<_>>() }) }

/// `ind.alert {market, id, p, level, dir, on}`: keep "Tell me when" for this indicator on this market's bars, or
/// take it off. The bell rings for bars that end after this.
pub fn cross_alert(h: &Arc<Host>, a: &Value) -> Res {
    let k = h.key(a)?;
    let id = a["id"].as_str().ok_or_else(|| bad("id is missing"))?;
    let on = a["on"].as_bool().ok_or_else(|| bad("say on: true or false"))?;
    let mut list = crossings(h);
    list.retain(|c| !c.same(&k, id));
    if on {
        if list.len() >= 50 { return Err(bad("There are 50 of these already. Turn one off first.")); }
        if super::ind::redraws(id)? { return Err(bad("This indicator draws its past again as bars come in, so a crossing may be taken back. It has no alert.")); }
        if let Some(no) = super::figures::no_alert(super::ind::find(id)?) { return Err(bad(no)); }
        let d = h.data(&k)?;
        let r = super::ind::compute(&d, &json!({ "id": id, "p": a["p"], "cross": { "level": a["level"], "dir": a["dir"] } }), 1)?;
        let c = &r["cross"];
        if c.is_null() { return Err(bad("This indicator has no line that crosses a level.")); }
        list.push(Crossing { market: k.clone(), id: id.into(), p: r["p"].clone(), label: r["label"].as_str().unwrap_or(id).into(),
            level: if c["own"] == true { c["level"].as_f64() } else { None }, dir: c["dir"].as_i64().unwrap_or(1),
            seen: over(h, &k, &d).map(|i| d.t[i]).unwrap_or(0) });
    }
    h.write(CROSSINGS, &list)?;
    Ok(json!({ "alert": crossing(h, &k, id) }))
}

/// The bars file a market's candles come from: its own timeframe, or the longest shorter one it is built from.
fn file_of(h: &Host, k: &Key) -> Option<truefill_data::Held> {
    let step = truefill_data::step_ms(&k.tf)?;
    truefill_data::TIMEFRAMES.iter().rev().filter(|t| truefill_data::step_ms(t).is_some_and(|s| s <= step && step % s == 0)).find_map(|t| h.store.info(&k.venue, &k.symbol, t))
}

/// The newest bar that is over. The last one on disk may have been saved while it was still forming: it counts once
/// the file was written after its end.
fn over(h: &Host, k: &Key, d: &truefill_core::Data) -> Option<usize> {
    let (step, written) = (truefill_data::step_ms(&k.tf)?, file_of(h, k)?.updated_ms);
    (0..d.n).rev().find(|i| d.t[*i] + step <= written)
}

/// Bring the market of every crossing up to now when a bar of it ended since.
fn catch_up(h: &Arc<Host>, asked: &mut HashMap<String, i64>) {
    let now = now_ms();
    for c in crossings(h) {
        let Some(f) = file_of(h, &c.market) else { continue };
        let step = truefill_data::step_ms(&f.tf).unwrap_or(3_600_000);
        let id = format!("{}/{}/{}", f.venue, f.symbol, f.tf);
        // the bar after the last one held has ended, or the last one was saved before its end
        let due = now >= f.last + 2 * step + 5_000 || (f.updated_ms < f.last + step && now >= f.last + step + 5_000);
        if due && now - asked.get(&id).copied().unwrap_or(0) >= step.clamp(VOTE_MS, UPDATE_MS) {
            asked.insert(id, now);
            let _ = super::market::call(h, "update", &json!({ "market": { "venue": f.venue, "symbol": f.symbol, "tf": f.tf } }));
        }
    }
}

/// One look at every crossing: ring for a bar that is over, was not looked at before and is one where the line crossed.
fn ring(h: &Arc<Host>) {
    let mut seen: Vec<(Key, String, i64)> = Vec::new();
    for c in &crossings(h) {
        let Some((bar, rings)) = news(h, c) else { continue };
        if let Some(d) = rings {
            let up = c.dir > 0;
            h.emit("notify", json!({ "kind": "cross", "tone": if up { "up" } else { "dn" }, "icon": c.market.symbol,
                "title": format!("{}: {}", coin(&c.market.symbol), c.words("crossed")),
                "text": format!("The {} bar of {} UTC closed at {}", super::paper::tf_name(&c.market.tf), day_hm(d.t), exact(d.c)),
                "link": format!("chart?venue={}&symbol={}&tf={}", c.market.venue, enc(&c.market.symbol), c.market.tf) }));
        }
        seen.push((c.market.clone(), c.id.clone(), bar));
    }
    if seen.is_empty() { return; }
    // the sheet may have changed the list meanwhile: only the marks of the ones still there are written
    let mut fresh = crossings(h);
    for (k, id, bar) in &seen { if let Some(c) = fresh.iter_mut().find(|c| c.same(k, id)) { c.seen = c.seen.max(*bar); } }
    let _ = h.write(CROSSINGS, &fresh);
}

/// A bar that rang: when it opened and what it closed at.
struct Rang { t: i64, c: f64 }

/// The bars that ended since the last look: the newest of them, and the newest one where the line crossed. Nothing when
/// no bar ended (or the market is not on this Mac any more: the alert waits).
fn news(h: &Arc<Host>, c: &Crossing) -> Option<(i64, Option<Rang>)> {
    let d = h.data(&c.market).ok()?;
    let end = over(h, &c.market, &d)?;
    if d.t[end] <= c.seen { return None; }
    let from = (0..=end).rev().take_while(|i| d.t[*i] > c.seen).last()?;
    let r = super::ind::compute(&d, &json!({ "id": c.id, "p": c.p, "cross": { "level": c.level, "dir": c.dir } }), d.n - from).ok()?;
    let i = r["cross"]["events"].as_array()?.iter().filter_map(|x| x.as_u64()).map(|x| x as usize + from).filter(|i| *i <= end).max();
    Some((d.t[end], i.map(|i| Rang { t: d.t[i], c: d.c[i] })))
}

// ---- a recording that lost its venue

/// One look at the lines of the recordings (`(venue, symbol, up)`): the ones that are back after being down for
/// `GAP_MS` or longer, with the time they went down. `away` remembers who is down between two looks; a recording
/// that was turned off is forgotten.
fn back(now: i64, lines: &[(String, String, bool)], away: &mut HashMap<String, i64>) -> Vec<(String, String, i64)> {
    away.retain(|id, _| lines.iter().any(|(v, s, _)| format!("{v}/{s}") == *id));
    let mut out = Vec::new();
    for (venue, symbol, up) in lines {
        let id = format!("{venue}/{symbol}");
        if !up { away.entry(id).or_insert(now); continue; }
        let Some(since) = away.remove(&id) else { continue };
        if now - since >= GAP_MS { out.push((venue.clone(), symbol.clone(), since)); }
    }
    out
}

/// What a gap in a recording means for the trades in it. `past`: the venue has the whole day once it is over.
fn between(past: bool) -> &'static str {
    if past { "Load the day under Past days to check trades in between." } else { "Trades in between can not be checked at true fill." }
}

/// A recording whose venue was out of reach for a while leaves a line in the bell once it is back.
fn recordings(h: &Arc<Host>, away: &mut HashMap<String, i64>) {
    let now = now_ms();
    for (venue, symbol, since) in back(now, &super::live::lines(h), away) {
        if !wants(h, "recording_gap", true) { continue; }
        let past = super::live::publishes(&venue);
        let name = truefill_data::venue(&venue).map(|v| v.name().to_string()).unwrap_or(venue);
        h.emit("notify", json!({ "kind": "recording", "tone": "yel", "icon": symbol, "link": "data",
            "title": format!("{}: {} were not recorded", coin(&symbol), span(now - since)),
            "text": format!("{name} was out of reach from {} to {} UTC. {}", hm(since), hm(now), between(past)) }));
    }
}

/// A recording that is on and could not be started twice in a row (`live.rs` looks once a minute).
pub fn not_recorded(h: &Host, venue: &str, symbol: &str, since: i64, why: &str) {
    if !wants(h, "recording_gap", true) { return; }
    let name = truefill_data::venue(venue).map(|v| v.name().to_string()).unwrap_or_else(|| venue.to_string());
    h.emit("notify", json!({ "kind": "recording", "tone": "yel", "icon": symbol, "link": "data",
        "title": format!("{} is not being recorded", coin(symbol)),
        "text": format!("{name}, since {} UTC. {why} Truefill tries again every minute.", day_hm(since)) }));
}

/// The same recording, written again.
pub fn recorded_again(h: &Host, venue: &str, symbol: &str, since: i64) {
    if !wants(h, "recording_gap", true) { return; }
    let (now, name) = (now_ms(), truefill_data::venue(venue).map(|v| v.name().to_string()).unwrap_or_else(|| venue.to_string()));
    h.emit("notify", json!({ "kind": "recording", "tone": "yel", "icon": symbol, "link": "data",
        "title": format!("{} is recorded again: {} are missing", coin(symbol), span(now - since)),
        "text": format!("{name}, from {} to {} UTC. {}", day_hm(since), day_hm(now), between(super::live::publishes(venue))) }));
}

/// Start looking. Called once when the host starts.
pub fn resume(h: &Arc<Host>) {
    if cfg!(test) { return; } // the unit tests look themselves, and never ask a venue
    let h = h.clone();
    let _ = std::thread::Builder::new().name("truefill-tell".into()).spawn(move || {
        let (mut away, mut asked, mut voted) = (HashMap::new(), HashMap::new(), 0i64);
        loop {
            std::thread::sleep(Duration::from_millis(LOOK_MS));
            recordings(&h, &mut away);
            if now_ms() - voted >= VOTE_MS { voted = now_ms(); votes(&h, &mut asked); ring(&h); catch_up(&h, &mut asked); }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bell_names_a_market_the_way_the_screens_do() {
        for (s, want) in [("SOL", "SOL"), ("BTC-USDT-SWAP", "BTC"), ("1000PEPEUSDT", "PEPE"), ("kBONK", "BONK"), ("EURUSD", "EUR"), ("USDC", "USDC"), ("USDCUSDT", "USDC"), ("WETH", "WETH"), ("BTCUSD_H1", "BTCUSD_H1"), ("4USDT", "4"), ("币安人生USDT", "币安人生")] {
            assert_eq!(coin(s), want, "{s}");
        }
        assert_eq!((exact(47_347.5), exact(0.0000123), exact(60.0), exact(1_234_567.0)), ("47,347.5".into(), "0.0000123".into(), "60".into(), "1,234,567".into()));
        assert_eq!(day_hm(1_797_694_860_000), "19 Dec 15:41");
    }

    #[test]
    fn a_line_that_was_down_for_a_minute_is_a_gap_once_it_is_back() {
        let line = |up: bool| vec![("okx".to_string(), "SOL-USDT-SWAP".to_string(), up), ("lighter".to_string(), "SOL".to_string(), true)];
        let mut away = HashMap::new();
        assert!(back(0, &line(true), &mut away).is_empty());
        // down: nothing is said while it is down, however long
        assert!(back(10_000, &line(false), &mut away).is_empty() && back(200_000, &line(false), &mut away).is_empty());
        // back after 240 s: one gap, from the look that first saw it down
        assert_eq!(back(250_000, &line(true), &mut away), vec![("okx".to_string(), "SOL-USDT-SWAP".to_string(), 10_000)]);
        assert!(back(252_000, &line(true), &mut away).is_empty());
        // a venue that closes the line and is back within the minute says nothing
        assert!(back(300_000, &line(false), &mut away).is_empty() && back(302_000, &line(true), &mut away).is_empty());
        // a recording turned off while its line was down is forgotten
        assert!(back(400_000, &line(false), &mut away).is_empty());
        assert!(back(402_000, &[], &mut away).is_empty() && away.is_empty());
        assert!(back(900_000, &line(true), &mut away).is_empty());
    }

    fn host(name: &str) -> (Arc<Host>, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("truefill-tell-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        (Host::open(crate::ctx::Config { root: root.clone(), python: "python3".into(), pythonpath: None }).unwrap(), root)
    }
    fn sol() -> Value { json!({ "venue": "lighter", "symbol": "SOL", "tf": "1h" }) }
    fn bell(h: &Host) -> Vec<Value> { h.notes(None)["list"].as_array().unwrap().iter().filter(|n| n["kind"] == "cross").cloned().collect() }

    #[test]
    fn an_indicators_alert_is_kept_and_rings_once_for_a_bar_that_crossed() {
        let (h, root) = host("cross");
        let ask = |level: Value, on: bool| cross_alert(&h, &json!({ "market": sol(), "id": "rsi", "p": { "n": 14 }, "level": level, "dir": -1, "on": on })).unwrap();
        let a = ask(json!(30), true);
        assert_eq!((a["alert"]["text"].as_str(), a["alert"]["dir"].as_i64()), (Some("RSI 14 crosses below 30"), Some(-1)));
        // the sheet opens on it, also when it asks for nothing in particular, and the usual level is back once it is off
        let sheet = |q: Value| super::super::ind::call(&h, "run", &json!({ "market": sol(), "id": "rsi", "last": 50, "cross": q })).unwrap()["cross"].clone();
        ask(json!(25), true);
        let s = sheet(json!({}));
        assert_eq!((s["level"].as_f64(), s["can_tell"].as_bool(), s["alert"]["level"].as_f64()), (Some(25.0), Some(true), Some(25.0)));
        assert_eq!(crossing_list(&h)["alerts"].as_array().unwrap().len(), 1, "one per market, timeframe and indicator");
        // set now, it does not ring for what is already past
        ring(&h);
        assert!(bell(&h).is_empty());
        // ten days ago it was looked at last: the newest crossing since then rings, once
        ask(json!(30), true);
        let d = h.data(&serde_json::from_value(sol()).unwrap()).unwrap();
        let mut list = crossings(&h);
        list[0].seen = d.t[d.n - 1 - 40 * 24];
        h.write(CROSSINGS, &list).unwrap();
        let r = super::super::ind::compute(&d, &json!({ "id": "rsi", "p": { "n": 14 }, "cross": { "level": 30, "dir": -1 } }), 40 * 24).unwrap();
        let i = r["cross"]["events"].as_array().unwrap().last().expect("the sample falls below 30 within its last 40 days").as_u64().unwrap() as usize + d.n - 40 * 24;
        ring(&h);
        ring(&h);
        let b = bell(&h);
        assert_eq!(b.len(), 1, "{b:?}");
        assert_eq!(b[0]["title"], "SOL: RSI 14 crossed below 30");
        assert!(b[0]["text"].as_str().unwrap().ends_with(&format!("closed at {}", d.c[i])), "{} {}", b[0]["text"], d.c[i]);
        assert_eq!(b[0]["link"], "chart?venue=lighter&symbol=SOL&tf=1h");
        assert_eq!(crossings(&h)[0].seen, d.t[d.n - 1]);
        // taken off: nothing is left, and the sheet shows the usual level again
        assert!(ask(Value::Null, false)["alert"].is_null() && crossings(&h).is_empty());
        assert_eq!(sheet(json!({}))["level"].as_f64(), Some(30.0));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn one_drawn_on_the_price_has_no_level_and_one_that_redraws_has_no_alert() {
        let (h, root) = host("price");
        let a = cross_alert(&h, &json!({ "market": sol(), "id": "ema", "p": { "n": 15 }, "dir": 1, "on": true })).unwrap();
        assert_eq!((a["alert"]["text"].as_str(), a["alert"]["level"].is_null()), (Some("the price crosses above Exponential average 15"), true));
        // a timeframe without a file of its own is built from the hours, and its alert looks at those
        let day = json!({ "venue": "lighter", "symbol": "SOL", "tf": "4h" });
        assert!(cross_alert(&h, &json!({ "market": day, "id": "ema", "p": { "n": 15 }, "dir": 1, "on": true })).unwrap()["alert"]["text"].is_string());
        assert_eq!(file_of(&h, &serde_json::from_value(day).unwrap()).unwrap().tf, "1h");
        assert_eq!(cross_alert(&h, &json!({ "market": sol(), "id": "avwap", "on": true })).err().unwrap().code, "bad_request");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_bar_counts_once_it_is_over() {
        let (h, root) = host("over");
        let k: Key = serde_json::from_value(sol()).unwrap();
        let d = h.data(&k).unwrap();
        // the sample was written long after its last bar ended
        assert_eq!(over(&h, &k, &d), Some(d.n - 1));
        // the same file written in the middle of the last bar: that bar is not over
        let path = walk(&root.join("data")).into_iter().find(|p| p.to_string_lossy().contains("1h")).expect("the bars file");
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(std::time::UNIX_EPOCH + Duration::from_millis(d.t[d.n - 1] as u64 + 1_800_000)).unwrap();
        assert_eq!(over(&h, &k, &d), Some(d.n - 2));
        let _ = std::fs::remove_dir_all(root);
    }

    fn walk(p: &std::path::Path) -> Vec<std::path::PathBuf> {
        std::fs::read_dir(p).into_iter().flatten().flatten().flat_map(|e| if e.path().is_dir() { walk(&e.path()) } else { vec![e.path()] }).collect()
    }

    #[test]
    fn a_file_that_can_not_be_read_is_kept_and_said_once() {
        let (h, root) = host("damaged");
        std::fs::write(root.join("alerts.json"), b"[{\"venue\": \"ligh").unwrap();
        assert!(alerts(&h).is_empty() && alerts(&h).is_empty());
        let said: Vec<Value> = h.notes(None)["list"].as_array().unwrap().iter().filter(|n| n["kind"] == "file").cloned().collect();
        assert_eq!(said.len(), 1);
        assert_eq!(said[0]["title"], "Your alerts could not be read");
        assert!(std::fs::read_dir(&root).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("alerts.damaged-")));
        // a file this version reads differently is left where it is: an older or newer Truefill may still want it
        std::fs::write(root.join("alerts.json"), b"{\"later\": true}").unwrap();
        assert!(alerts(&h).is_empty() && root.join("alerts.json").exists());
        // the bell's own list: no line about itself, and no waiting for itself
        std::fs::write(root.join("notifications.json"), b"not a list").unwrap();
        h.emit("notify", json!({ "kind": "test", "title": "still rings" }));
        assert_eq!(h.notes(None)["list"].as_array().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_span_reads_like_a_person_says_it() {
        assert_eq!(span(20_000), "1 min");
        assert_eq!(span(4 * 60_000), "4 min");
        assert_eq!(span(80 * 60_000), "1 h 20 min");
        assert_eq!(span(120 * 60_000), "2 h");
        assert_eq!(span(3 * 86_400_000), "3 days");
        assert_eq!(enc("xyz:XYZ100"), "xyz%3AXYZ100");
        assert!(Now { share: 80.0, up: 8, down: 2, voters: 10 }.agree() && Now { share: 20.0, up: 2, down: 8, voters: 10 }.agree() && !Now { share: 79.9, up: 0, down: 0, voters: 0 }.agree());
    }
}
