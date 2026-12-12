//! What the bell says on its own: a long test that is done, a recording that lost its venue for a while, and the
//! Vote screen's "Tell me at 80%". One thread looks while the app is open; nothing here reaches outside the Mac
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
                "title": format!("{}: {n} of {} indicators say {}", a.symbol, v.voters, if up { "up" } else { "down" }),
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

/// A recording whose venue was out of reach for a while leaves a line in the bell once it is back.
fn recordings(h: &Arc<Host>, away: &mut HashMap<String, i64>) {
    let now = now_ms();
    for (venue, symbol, since) in back(now, &super::live::lines(h), away) {
        if !wants(h, "recording_gap", true) { continue; }
        let name = truefill_data::venue(&venue).map(|v| v.name().to_string()).unwrap_or(venue);
        h.emit("notify", json!({ "kind": "recording", "tone": "yel", "icon": "warn", "link": "data",
            "title": format!("{symbol}: {} were not recorded", span(now - since)),
            "text": format!("{name} was out of reach from {} to {} UTC. Trades in between can not be checked at true fill.", hm(since), hm(now)) }));
    }
}

/// Start looking. Called once when the host starts.
pub fn resume(h: &Arc<Host>) {
    let h = h.clone();
    let _ = std::thread::Builder::new().name("truefill-tell".into()).spawn(move || {
        let (mut away, mut asked, mut voted) = (HashMap::new(), HashMap::new(), 0i64);
        loop {
            std::thread::sleep(Duration::from_millis(LOOK_MS));
            recordings(&h, &mut away);
            if now_ms() - voted >= VOTE_MS { voted = now_ms(); votes(&h, &mut asked); }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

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
