//! `publish.*`: a paper bot on a page of its own at getchord.xyz, for anyone to read (board #704, drawing d2; Chord's
//! `docs/seams.md` 28 (m)).
//!
//! The sheet shows what anyone will read and what stays on this computer, and what [`secrets`] found in the code (the
//! server's own rules, looked at here before anything leaves). Continue sends the draft and the window opens its link:
//! the person signs in on getchord.xyz and presses Publish there. Nothing is public before that press. This host then
//! collects the page's own key by itself (`/drafts/:draft/key` with the claim, every 3 seconds while the link lasts) and
//! from then on posts the bot's paper trades as they happen, and every 5 minutes that it is there. Truefill has no
//! sign-in: the claim, and the part of the link after `#`, are what tie the page to this computer and to the person
//! who opened the link. The key and the claim stay in `published.json` (readable by this user only) and are never
//! shown, logged or put in an event. Take it down deletes the page with that key.
//!
//! Only paper trades opened after the moment of Publish go, the way the bot made them; nothing is ever sent to a venue.
//! A bot whose code is no longer the code that was published sends nothing more: the page keeps what it had.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use truefill_data::publish as server;

use super::paper::{Bot, Paper};
use super::secrets;
use crate::ctx::{bad, missing, now_ms, safe_name, str_of, Fail, Host, Key, Res};

const FILE: &str = "published.json";
/// How often it says it is there, while it runs.
const SEEN_MS: i64 = 5 * 60_000;
/// The paper money a published bot may have: the server takes no single order over $10,000.
const CAP: (f64, f64) = (10.0, 10_000.0);
/// What a published bot may be tested on: the server's own list.
const TFS: [&str; 7] = ["1m", "5m", "15m", "30m", "1h", "4h", "1d"];

/// One paper bot sent to getchord.xyz: `waiting` for the press there, then `published`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Rec {
    state: String,
    name: String,
    by: String,
    say: String,
    draft: String,
    claim: String,
    url: String,
    /// When the link runs out (unix seconds).
    expires: i64,
    /// sha-256 of the code sent.
    code: String,
    #[serde(default)]
    page: String,
    #[serde(default)]
    page_url: String,
    /// How the page says who published it: a masked email or a short wallet.
    #[serde(default)]
    account: String,
    #[serde(default)]
    key: String,
    /// When Publish was pressed, as heard here (ms): a trade opened before it never goes.
    #[serde(default)]
    at: i64,
    /// The orders already sent, or refused for good.
    #[serde(default)]
    sent: Vec<String>,
    /// The running number of the last order the page took.
    #[serde(default)]
    n: u64,
    #[serde(default)]
    seen: i64,
}

/// By paper bot.
type Book = BTreeMap<String, Rec>;

/// One read-change-write of the file at a time: the window's questions and the thread that sends.
static FILE_LOCK: Mutex<()> = Mutex::new(());
static RUNNING: AtomicBool = AtomicBool::new(false);

fn load(h: &Host) -> Book { h.read::<Book>(FILE).unwrap_or_default() }
fn save(h: &Host, b: &Book) -> Result<(), Fail> { Ok(crate::ctx::write_private(&h.path(FILE), &serde_json::to_vec(b)?)?) }
fn change(h: &Host, f: impl FnOnce(&mut Book)) -> Result<(), Fail> {
    let _one = FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut b = load(h);
    f(&mut b);
    save(h, &b)
}

pub fn call(h: &Arc<Host>, verb: &str, a: &Value) -> Res {
    match verb {
        "state" => state(h, a),
        "send" => send(h, a),
        "down" => down(h, a),
        _ => super::unknown("publish", verb),
    }
}

/// Starts the thread that collects keys and sends paper trades, once, when there is something for it to do.
pub fn wake(h: &Arc<Host>) {
    if RUNNING.load(Ordering::Relaxed) || load(h).is_empty() { return; }
    if RUNNING.swap(true, Ordering::SeqCst) { return; }
    let h = h.clone();
    std::thread::spawn(move || loop {
        let pause = tick(&h);
        std::thread::sleep(pause);
    });
}

// ---- what the sheet reads

fn bot_of(h: &Host, id: &str) -> Result<Bot, Fail> {
    h.state::<Paper>().bots.lock().unwrap().get(id).cloned().ok_or_else(|| missing("That paper bot is gone."))
}
/// The code the paper bot runs: the copy kept when it started.
fn code_of(h: &Host, id: &str) -> String {
    std::fs::read_to_string(super::helpers::kept(&h.path(&format!("paper/{id}.py")))).unwrap_or_default()
}
fn sha(s: &str) -> String { Sha256::digest(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect() }

/// The coin as Hyperliquid names it, which is how the page prices a perp's trades: `SOL-USDT-SWAP` and `SOLUSDT` are
/// `SOL`, `1000PEPEUSDT` is `kPEPE`.
fn coin_of(k: &Key) -> String {
    if k.venue == "hyperliquid" { return k.symbol.clone(); }
    let s = k.symbol.trim_end_matches("-SWAP");
    let s = ["USDT", "USDC", "USD", "PERP"].iter().find_map(|q| s.strip_suffix(q)).map(|x| x.trim_end_matches(['-', '_', '/', ':'])).filter(|x| !x.is_empty()).unwrap_or(s);
    if let Some(r) = s.strip_prefix("1000000").filter(|r| r.starts_with(|c: char| c.is_ascii_uppercase())) { return r.to_string(); }
    if let Some(r) = s.strip_prefix("1000").filter(|r| r.starts_with(|c: char| c.is_ascii_uppercase())) { return format!("k{r}"); }
    s.to_string()
}

/// Where the page reads the price of its trades, or why this bot can not have one.
fn asset_of(k: &Key) -> Result<String, String> {
    match k.venue.as_str() {
        super::import::VENUE => Err("A bot on an imported market can not be published: nothing outside this computer can price its trades.".into()),
        "kuru" => Err("A bot on Kuru can not be published yet. One on Hyperliquid, Lighter, Binance or OKX can.".into()),
        _ => {
            let c = coin_of(k);
            let (head, name) = c.split_once(':').map_or(("", c.as_str()), |(a, b)| (a, b));
            let ok = (head.is_empty() || head == "xyz") && (1..=12).contains(&name.len()) && name.chars().all(|x| x.is_ascii_alphanumeric());
            if ok { Ok(format!("hl:{c}")) } else { Err(format!("{} can not be published: its page could not price it.", k.symbol)) }
        }
    }
}

/// Why this bot can not be published as it is, in a sentence; `None` = it can.
fn why_not(b: &Bot) -> Option<String> {
    if let Err(w) = asset_of(&b.market) { return Some(w); }
    if !(CAP.0..=CAP.1).contains(&b.cap) { return Some(format!("A bot with paper money of $10 to $10,000 can be published. This one has ${:.0}.", b.cap)); }
    None
}

fn found_of(code: &str, also: &[&str]) -> Value {
    secrets::find(code, also, &[]).map(|f| json!({ "line": f.line, "message": f.words() })).unwrap_or(Value::Null)
}

/// The settings as the page shows them: the bot's own names, its values as it runs. At most 12.
fn params_of(b: &Bot) -> Map<String, Value> {
    let text = |v: &Value| match v { Value::String(s) => s.clone(), Value::Number(n) => n.as_f64().map(|x| format!("{}", (x * 1e6).round() / 1e6)).unwrap_or_default(), other => other.to_string() };
    b.values.as_object().map(|o| o.iter().take(12).map(|(k, v)| (k.chars().take(24).collect::<String>(), json!(text(v).chars().take(40).collect::<String>()))).collect()).unwrap_or_default()
}

fn state(h: &Arc<Host>, a: &Value) -> Res {
    let id = safe_name(str_of(a, "id")?, "")?;
    let b = bot_of(h, &id)?;
    let code = code_of(h, &id);
    let now = now_ms();
    let r = load(h).remove(&id);
    let live = r.as_ref().filter(|r| r.state == "published" || (r.state == "waiting" && r.expires * 1000 > now));
    let st = live.map_or("none", |r| r.state.as_str());
    let (name, by, say) = live.map_or((b.name.clone(), String::new(), String::new()), |r| (r.name.clone(), r.by.clone(), r.say.clone()));
    let test = if b.test.is_null() { Value::Null } else {
        let cap = b.test["cap"].as_f64().filter(|c| *c > 0.0).unwrap_or(b.cap);
        json!({ "pct": b.test["net"].as_f64().unwrap_or(0.0) / cap, "trades": b.test["n"], "stays": stays(&b, &saved_test(h, &b).unwrap_or(Value::Null)) })
    };
    let page = live.filter(|r| r.state == "published").map(|r| json!({ "id": r.page, "url": r.page_url, "account": r.account, "changed": sha(&code) != r.code }));
    if live.is_some() { wake(h); }
    Ok(json!({
        "state": st, "name": name, "by": by, "say": say, "lines": code.lines().count(), "code": code,
        "test": test, "found": found_of(&code, &[&b.name]), "why": why_not(&b),
        "url": live.filter(|r| r.state == "waiting").map(|r| r.url.clone()), "expires": live.map(|r| r.expires), "page": page,
    }))
}

// ---- Continue: the draft, sent

/// The saved test the bot was started against, whole.
fn saved_test(h: &Host, b: &Bot) -> Option<Value> { b.test["id"].as_str().and_then(|id| h.read::<Value>(&format!("tests/{id}.json"))) }

/// Does its test stay on this computer? One made on Binance does: the page then has the code, the settings and the paper
/// trades. Asked of the bot's market and of the test's own, so neither can bring one along.
fn stays(b: &Bot, t: &Value) -> bool { b.market.venue == "binance" || t["market"]["venue"] == "binance" }

/// The test the bot was started against, as the page shows an author's test: parts, its line from 0. Null = none goes.
fn author_test(h: &Host, b: &Bot) -> Value {
    let Some(t) = saved_test(h, b).filter(|t| !stays(b, t)) else { return Value::Null };
    let cap = t["cap"].as_f64().filter(|c| *c > 0.0).unwrap_or(b.cap);
    let (t0, t1, step) = (t["t0"].as_i64().unwrap_or(0), t["t1"].as_i64().unwrap_or(0), t["step"].as_i64().unwrap_or(0));
    if t1 <= t0 { return Value::Null; }
    let line = |v: &Value| -> Vec<f64> { v.as_array().map(|a| a.iter().filter_map(Value::as_f64).map(|x| ((x / cap - 1.0) * 1e5).round() / 1e5).collect()).unwrap_or_default() };
    let thin = |xs: Vec<f64>| -> Vec<f64> { if xs.len() <= 160 { xs } else { (0..160).map(|i| xs[((i * (xs.len() - 1)) as f64 / 159.0).round() as usize]).collect() } };
    let empty = Vec::new();
    let trades = t["all"]["trades"].as_array().unwrap_or(&empty);
    let orders: usize = trades.iter().map(|x| if x["why"] == "End" { 1 } else { 2 }).sum();
    let held = t["hold"].as_array().and_then(|a| a.last()).and_then(Value::as_f64).map(|x| x / cap - 1.0);
    json!({ "from": t0 / 1000, "to": (t1 + step) / 1000, "pct": t["ret"].as_f64().unwrap_or(0.0), "held": held, "orders": orders,
        "curve": thin(line(&t["all"]["eq"])), "held_curve": thin(line(&t["hold"])), "cost": t["money"]["fees"].as_f64().map(|f| f / cap) })
}

/// The server's answer to a refusal, said for the person.
fn refused(status: u16, v: &Value) -> Fail {
    let said = v["message"].as_str().filter(|m| !m.is_empty()).map(String::from).unwrap_or_else(|| format!("getchord.xyz answered {status}."));
    // a line number means something only for code that holds a secret
    let line = if v["error"] == "HOLDS_SECRET" { v["line"].clone() } else { Value::Null };
    Fail::new("publish", said).with(json!({ "error": v["error"], "line": line }))
}
fn offline(e: truefill_data::Error) -> Fail { Fail::new("offline", e.to_string()) }

fn send(h: &Arc<Host>, a: &Value) -> Res {
    let id = safe_name(str_of(a, "id")?, "")?;
    let words = |k: &str| a[k].as_str().unwrap_or("").trim().to_string();
    let (name, by, say) = (words("name"), words("by"), words("say"));
    if name.is_empty() || by.is_empty() { return Err(bad("A name and who it is by, first.")); }
    let b = bot_of(h, &id)?;
    if let Some(w) = why_not(&b) { return Err(bad(w)); }
    let code = code_of(h, &id);
    if code.trim().is_empty() { return Err(missing("The code this paper bot runs is not on this computer any more.")); }
    let params = params_of(&b);
    let shown: Vec<String> = params.iter().flat_map(|(k, v)| [k.clone(), v.as_str().unwrap_or("").to_string()]).collect();
    let mut also: Vec<&str> = vec![&name, &by, &say];
    also.extend(shown.iter().map(String::as_str));
    if let Some(f) = secrets::find(&code, &also, &[]) { return Err(Fail::new("holds_secret", f.words()).with(json!({ "line": f.line }))); }
    let asset = asset_of(&b.market).map_err(|w| bad(w))?;
    let tf = if TFS.contains(&b.market.tf.as_str()) { b.market.tf.clone() } else { String::new() };
    let body = json!({ "from": "truefill", "job": "other", "name": name, "by": by, "say": say, "assets": [asset], "tf": tf, "basis": "capital",
        "size_usd": b.cap, "params": params, "code": code, "test": author_test(h, &b) });
    let (status, v) = server::call("POST", "/drafts", &[], Some(&body)).map_err(offline)?;
    if !(200..300).contains(&status) { return Err(refused(status, &v)); }
    let (draft, url, claim) = (v["draft"].as_str().unwrap_or(""), v["url"].as_str().unwrap_or(""), v["claim"].as_str().unwrap_or(""));
    if draft.is_empty() || claim.is_empty() || !url.starts_with("https://getchord.xyz/ask/publish/") { return Err(Fail::new("publish", "getchord.xyz sent back something this version does not read.")); }
    let expires = v["expires"].as_i64().unwrap_or(now_ms() / 1000 + 900);
    let r = Rec { state: "waiting".into(), name, by, say, draft: draft.into(), claim: claim.into(), url: url.into(), expires, code: sha(&code), ..Rec::default() };
    change(h, |book| { book.insert(id.clone(), r); })?;
    wake(h);
    Ok(json!({ "url": url, "expires": expires }))
}

// ---- Take it down

fn down(h: &Arc<Host>, a: &Value) -> Res {
    let id = safe_name(str_of(a, "id")?, "")?;
    let Some(r) = load(h).remove(&id) else { return Ok(json!({ "ok": true })) };
    if r.state == "published" && !r.key.is_empty() {
        let (status, v) = server::call("DELETE", &format!("/{}", r.page), &[("X-Page-Key", r.key.as_str())], None).map_err(offline)?;
        // 404: it is gone already (taken down from its page, or by Chord)
        if !(200..300).contains(&status) && status != 404 { return Err(refused(status, &v)); }
    }
    // a link still waiting dies by itself in 15 minutes: forgetting its claim is enough
    change(h, |book| { book.remove(&id); })?;
    h.emit("publish", json!({ "id": id }));
    Ok(json!({ "ok": true }))
}

// ---- the thread: keys collected, trades sent

/// One round over every published or waiting bot. How long to wait before the next.
fn tick(h: &Arc<Host>) -> Duration {
    let now = now_ms();
    let book = { let _one = FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner()); load(h) };
    if book.is_empty() { return Duration::from_secs(60); }
    let mut soon = false;
    for (id, before) in book {
        let mut r = before.clone();
        let mut gone = false;
        match r.state.as_str() {
            "waiting" if r.expires * 1000 <= now => gone = true,
            "waiting" => {
                soon = true;
                match server::call("GET", &format!("/drafts/{}/key", r.draft), &[("X-Claim", r.claim.as_str())], None) {
                    Ok((200, v)) if v["state"] == "published" && v["key"].is_string() => {
                        r.state = "published".into();
                        r.page = v["id"].as_str().unwrap_or("").into();
                        r.key = v["key"].as_str().unwrap_or("").into();
                        r.page_url = v["url"].as_str().unwrap_or("").into();
                        r.account = v["account"].as_str().unwrap_or("").into();
                        r.at = now;
                        r.claim.clear();
                        h.emit("notify", json!({ "title": format!("{} is published", r.name), "text": "Its page shows its paper trades from now on.", "link": format!("paper/{id}"), "icon": "check", "tone": "up" }));
                    }
                    Ok((404, _)) => gone = true,
                    _ => {}
                }
            }
            "published" => push(h, &id, &mut r, now),
            _ => {}
        }
        if gone || r.state != before.state || r.sent.len() != before.sent.len() || r.seen != before.seen {
            // what the window did meanwhile wins: a bot taken down, or sent again, is not written back
            let _ = change(h, |book| {
                if book.get(&id).is_some_and(|cur| cur.draft == before.draft && cur.state == before.state) {
                    if gone { book.remove(&id); } else { book.insert(id.clone(), r.clone()); }
                }
            });
            h.emit("publish", json!({ "id": id }));
        }
    }
    Duration::from_secs(if soon { 3 } else { 30 })
}

/// A price level as a share of the entry, the way the page takes a stop or a take.
fn part(level: &Value, entry: f64) -> Value {
    level.as_f64().filter(|_| entry > 0.0).map(|l| ((l / entry - 1.0).abs() * 1e6).round() / 1e6).filter(|p| *p > 0.0 && *p <= 0.95).map_or(Value::Null, |p| json!(p))
}

/// The bot's paper trades opened at or after `since`, as orders: an entry, and its exit once it has one. A stop or a take
/// hit inside a bar is known when that bar closes.
fn orders_of(b: &Bot, since: i64) -> Vec<Value> {
    let step = b.step();
    let mut out = Vec::new();
    for (k, s) in b.segs.iter().enumerate() {
        for t in &s.trades {
            let t_in = t["t_in"].as_i64().unwrap_or(0);
            if t_in < since { continue; }
            let (side, q, entry) = (t["side"].as_i64().unwrap_or(0), t["q"].as_f64().unwrap_or(0.0), t["inp"].as_f64().unwrap_or(0.0));
            let (open, shut) = if side > 0 { ("buy", "sell") } else { ("sell", "buy") };
            let uid = format!("{k}:{}", t_in / 1000);
            out.push(json!({ "uid": format!("{uid}:in"), "at": t_in / 1000, "side": open, "usd": (q * entry * 100.0).round() / 100.0, "said": entry,
                "stop": part(&t["stop"], entry), "take": part(&t["take"], entry) }));
            let why = t["why"].as_str().unwrap_or("");
            if why != "End" {
                let t_out = t["t_out"].as_i64().unwrap_or(t_in);
                let at = if matches!(why, "Stop" | "Take" | "Liquidated") { t_out + step } else { t_out };
                out.push(json!({ "uid": format!("{uid}:out"), "at": at / 1000, "side": shut, "share": 1, "said": t["out"] }));
            }
        }
    }
    out.sort_by_key(|o| o["at"].as_i64().unwrap_or(0));
    out
}

fn push(h: &Arc<Host>, id: &str, r: &mut Rec, now: i64) {
    let Ok(b) = bot_of(h, id) else { return };
    // one changed byte and it is another bot: the page keeps what it had
    if sha(&code_of(h, id)) != r.code { return; }
    let Ok(asset) = asset_of(&b.market) else { return };
    let key = r.key.clone();
    let head = [("X-Page-Key", key.as_str())];
    for mut o in orders_of(&b, r.at) {
        let uid = format!("{}:{}", id.chars().take(24).collect::<String>(), o["uid"].as_str().unwrap_or(""));
        if r.sent.contains(&uid) { continue; }
        o["uid"] = json!(uid);
        o["n"] = json!(r.n + 1);
        o["asset"] = json!(asset);
        match server::call("POST", &format!("/{}/orders", r.page), &head, Some(&o)) {
            Ok((s, _)) if (200..300).contains(&s) => { r.sent.push(uid); r.n += 1; }
            // refused for good: never again, and an exit of an entry that was refused does not go either
            Ok((400, _)) => { if let Some(base) = uid.strip_suffix(":in") { r.sent.push(format!("{base}:out")); } r.sent.push(uid); }
            // a key the page no longer takes, too many, the server or the network: the rest waits for the next round
            _ => return,
        }
    }
    if b.running() && now - r.seen >= SEEN_MS {
        let st = h.state::<Paper>();
        let holds: Vec<Value> = super::paper::position(&b, &st).map(|p| {
            let worth = p["q"].as_f64().unwrap_or(0.0) * p["price"].as_f64().unwrap_or(0.0) * p["side"].as_f64().unwrap_or(0.0);
            vec![json!({ "asset": asset, "usd": (worth * 100.0).round() / 100.0 })]
        }).unwrap_or_default();
        let body = json!({ "items": [{ "id": r.page, "n": r.n, "holds": holds }] });
        if let Ok((s, _)) = server::call("POST", "/seen", &head, Some(&body)) { if (200..300).contains(&s) { r.seen = now; } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(venue: &str, symbol: &str) -> Key { Key { venue: venue.into(), symbol: symbol.into(), tf: "1h".into() } }

    #[test]
    fn each_venue_names_the_coin_as_the_page_prices_it() {
        assert_eq!(asset_of(&key("hyperliquid", "SOL")).unwrap(), "hl:SOL");
        assert_eq!(asset_of(&key("hyperliquid", "kPEPE")).unwrap(), "hl:kPEPE");
        assert_eq!(asset_of(&key("binance", "SOLUSDT")).unwrap(), "hl:SOL");
        assert_eq!(asset_of(&key("binance", "1000PEPEUSDT")).unwrap(), "hl:kPEPE");
        assert_eq!(asset_of(&key("okx", "BTC-USDT-SWAP")).unwrap(), "hl:BTC");
        assert_eq!(asset_of(&key("lighter", "ETH")).unwrap(), "hl:ETH");
        assert!(asset_of(&key("kuru", "MON-USDC")).is_err());
        assert!(asset_of(&key(super::super::import::VENUE, "MINE")).is_err());
    }

    #[test]
    fn a_test_made_on_binance_stays_on_this_computer() {
        let root = std::env::temp_dir().join(format!("truefill-publish-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let h = Host::open(crate::ctx::Config { root: root.clone(), python: "python3".into(), pythonpath: None }).unwrap();
        let bot = |venue: &str, test: &str| -> Bot {
            serde_json::from_value(json!({ "id": "b", "file": "x.py", "name": "X", "market": { "venue": venue, "symbol": "SOL", "tf": "1h" },
                "params": {}, "cap": 1000.0, "fee": 0.0, "created": 0, "state": "running", "segs": [], "test": { "id": test, "net": 50.0, "n": 3, "cap": 1000.0 } })).unwrap()
        };
        for venue in ["binance", "hyperliquid"] {
            h.write(&format!("tests/{venue}.json"), &json!({ "market": { "venue": venue, "symbol": "SOL", "tf": "1h" }, "cap": 1000.0, "t0": 0, "t1": 7_200_000, "step": 3_600_000,
                "ret": 0.05, "hold": [1000.0, 1010.0], "all": { "eq": [1000.0, 1050.0], "trades": [{ "why": "Signal" }] }, "money": { "fees": 1.0 } })).unwrap();
        }
        // neither the bot's market nor the test's own brings one along
        assert!(author_test(&h, &bot("binance", "binance")).is_null());
        assert!(author_test(&h, &bot("hyperliquid", "binance")).is_null());
        assert!(author_test(&h, &bot("binance", "hyperliquid")).is_null());
        // every other venue as before, and no test is no test
        let t = author_test(&h, &bot("hyperliquid", "hyperliquid"));
        assert_eq!((t["pct"].clone(), t["orders"].clone(), t["curve"].clone()), (json!(0.05), json!(2), json!([0.0, 0.05])));
        assert!(author_test(&h, &bot("hyperliquid", "gone")).is_null());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn trades_become_orders_from_the_moment_of_publish() {
        let t = |t_in: i64, t_out: i64, side: i64, why: &str| json!({ "t_in": t_in, "t_out": t_out, "side": side, "q": 2.0, "inp": 100.0, "out": 110.0, "why": why, "stop": 98.0, "take": null });
        let seg = super::super::paper::Seg { trades: vec![t(1_000_000, 4_600_000, 1, "Signal"), t(8_200_000, 11_800_000, -1, "Stop"), t(15_400_000, 0, 1, "End")], ..Default::default() };
        let mut b: Bot = serde_json::from_value(json!({ "id": "b", "file": "x.py", "name": "X", "market": { "venue": "hyperliquid", "symbol": "SOL", "tf": "1h" },
            "params": {}, "cap": 1000.0, "fee": 0.0, "created": 0, "state": "running", "segs": [] })).unwrap();
        b.segs = vec![seg];
        let all = orders_of(&b, 0);
        assert_eq!(all.len(), 5);
        assert_eq!(all[0], json!({ "uid": "0:1000:in", "at": 1000, "side": "buy", "usd": 200.0, "said": 100.0, "stop": 0.02, "take": null }));
        assert_eq!(all[1], json!({ "uid": "0:1000:out", "at": 4600, "side": "sell", "share": 1, "said": 110.0 }));
        // a stop hit inside a bar is known when the bar closes, an hour later
        assert_eq!(all[3]["at"], (11_800_000 + 3_600_000) / 1000);
        assert_eq!(all[3]["side"], "buy");
        // the open one has its entry only
        assert_eq!(all[4]["uid"], "0:15400:in");
        // published after the first trade opened: the first never goes, in or out
        assert_eq!(orders_of(&b, 2_000_000).len(), 3);
    }

    #[test]
    fn a_stop_or_take_is_a_share_of_the_entry() {
        assert_eq!(part(&json!(98.0), 100.0), json!(0.02));
        assert_eq!(part(&json!(104.0), 100.0), json!(0.04));
        assert_eq!(part(&Value::Null, 100.0), Value::Null);
        assert_eq!(part(&json!(1.0), 100.0), Value::Null);
    }
}
