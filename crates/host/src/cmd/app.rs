//! `app.*`, `job.*`, `settings.*`: what the window frame needs.

use std::sync::Arc;

use serde_json::{json, Map, Value};
use truefill_core::ind::registry;

use crate::ctx::{bad, str_of, Host, Res};

pub fn call(h: &Arc<Host>, area: &str, verb: &str, a: &Value) -> Res {
    match (area, verb) {
        ("app", "state") => state(h),
        ("app", "events") => Ok(h.events(a["after"].as_u64().unwrap_or(0))),
        ("job", "get") => h.jobs.get(str_of(a, "id")?),
        ("job", "cancel") => h.jobs.cancel(str_of(a, "id")?),
        ("job", "list") => { h.jobs.sweep(); Ok(h.jobs.list(a["kind"].as_str())) }
        ("app", "search") => search(h, a["q"].as_str().unwrap_or("")),
        ("app", "open") => open(str_of(a, "url")?),
        ("notify", "list") => Ok(h.notes(None)),
        ("notify", "read") => Ok(h.notes(Some(&a["id"]))),
        ("notify", "add") => { let t = str_of(a, "title")?; h.emit("notify", json!({ "title": t, "text": a["text"], "link": a["link"], "icon": a["icon"], "tone": a["tone"] })); Ok(h.notes(None)) }
        ("settings", "get") => Ok(settings(h)),
        ("settings", "set") => set(h, a),
        _ => super::unknown(area, verb),
    }
}

/// The only addresses the app opens in the browser: a paper bot's position handed to Chord (`paper.rs` `hand_off`),
/// and Truefill's own releases and download page (What's new, `update.rs`).
const OPENS: [&str; 3] = ["https://getchord.xyz/ask/", "https://github.com/tuantqse90/truefill/releases/", "https://getchord.xyz/truefill"];

/// Where an error report the person has read goes, when they choose to send it (`ui/report.ts`): a mail their own mail program
/// writes, or a new issue their browser shows. Both hold the text and wait for the person to send it.
const REPORTS: [&str; 2] = ["mailto:hello@getchord.xyz?subject=", "https://github.com/tuantqse90/truefill/issues/new?title="];

/// Whether `url` is an address the app may open: one of those, printable, nothing that a shell or the browser reads twice.
fn opens(url: &str) -> bool {
    if REPORTS.iter().any(|o| url.starts_with(o)) {
        // a second question mark or a second address would make it another mail (cc, bcc, attach)
        let rest = url.split_once('?').map_or("", |x| x.1);
        let keys: Vec<&str> = rest.split('&').map(|p| p.split('=').next().unwrap_or("")).collect();
        return url.len() < 7_800 && (keys == ["subject", "body"] || keys == ["title", "body"]) && rest.chars().all(|c| c.is_ascii_alphanumeric() || "&=._-%".contains(c));
    }
    let place = OPENS.iter().any(|o| url.starts_with(o) && (o.ends_with('/') || url.len() == o.len() || url[o.len()..].starts_with(['#', '?'])));
    place && url.len() < 600 && url.chars().all(|c| c.is_ascii_alphanumeric() || "/:?&=._-%#".contains(c))
}

#[cfg(test)]
pub fn opens_for_test(url: &str) -> bool {
    opens(url)
}

#[cfg(test)]
mod opens_tests {
    #[test]
    fn only_chords_links_open() {
        assert!(super::opens("https://getchord.xyz/ask/trade/0x0000000000000000000000000000000000000000?chain=143&side=buy&usd=10.00&from=truefill"));
        assert!(super::opens("https://github.com/tuantqse90/truefill/releases/download/v0.1.1/Truefill_0.1.1_aarch64.dmg"));
        assert!(super::opens("https://github.com/tuantqse90/truefill/releases/tag/v0.1.1"));
        assert!(super::opens("https://getchord.xyz/truefill") && super::opens("https://getchord.xyz/truefill#download"));
        for bad in ["https://getchord.xyz.evil.com/ask/", "http://getchord.xyz/ask/x", "https://getchord.xyz/admin", "file:///etc/passwd",
            "https://getchord.xyz/truefillx", "https://getchord.xyz/truefill.evil.com", "https://github.com/tuantqse90/truefill/releases.evil.com/x", "https://github.com/someone/truefill/releases/x",
            "https://getchord.xyz/ask/x y", "https://getchord.xyz/ask/x\"`id`\"", "https://getchord.xyz/ask/x;open -a Calculator", ""] {
            assert!(!super::opens(bad), "{bad}");
        }
        // an error report: only to us, only a subject and a text
        assert!(super::opens("mailto:hello@getchord.xyz?subject=Truefill%20error%20report&body=Truefill%200.1.6%0Aline%202"));
        assert!(super::opens("https://github.com/tuantqse90/truefill/issues/new?title=Error%20report&body=x"));
        for bad in ["mailto:someone@else.com?subject=a&body=b", "mailto:hello@getchord.xyz?subject=a&body=b&bcc=x%40y.com", "mailto:hello@getchord.xyz?subject=a&attach=%2Fetc%2Fpasswd",
            "mailto:hello@getchord.xyz?subject=a&body=b?c", "mailto:hello@getchord.xyz?subject=a&body=b c", "https://github.com/tuantqse90/truefill/issues/new?title=a&body=b&labels=x", "https://github.com/tuantqse90/truefill/issues/1"] {
            assert!(!super::opens(bad), "{bad}");
        }
        assert!(!super::opens(&format!("mailto:hello@getchord.xyz?subject=a&body={}", "x".repeat(8_000))));
    }
}

/// Opens a link in the person's own browser. Nothing is sent from the app: the page opens, the person does the rest.
fn open(url: &str) -> Res {
    if !opens(url) {
        return Err(bad("only a Chord link of a paper bot, Truefill's own release page or an error report is opened from here"));
    }
    #[cfg(target_os = "macos")]
    let run = std::process::Command::new("open").arg(url).spawn();
    #[cfg(target_os = "windows")]
    let run = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let run = std::process::Command::new("xdg-open").arg(url).spawn();
    run.map_err(|e| bad(format!("the browser could not be opened: {e}")))?;
    Ok(json!({ "opened": true }))
}

/// Settings with their defaults. A key the file does not have reads as its default.
pub fn settings(h: &Host) -> Value {
    let mut s = json!({
        "theme": "dark",            // dark | light | system
        "cash": 10000.0,            // deposit of a new test
        "unseen_days": 100,         // the last days a test keeps unseen
        "lev": 1.0,                 // leverage of a new test
        "fees": { "lighter": 0.00028, "hyperliquid": 0.00045, "binance": 0.0005, "okx": 0.0005, "kuru": 0.0002 },
        "market": { "venue": "lighter", "symbol": "SOL", "tf": "1h" },
        "chart": { "indicators": [], "chosen": false, "tabs": [], "bot": null },   // indicators on the chart, other markets open as tabs, the bot whose trades are drawn
        "notify": { "paper_trades": true, "venue_offline": true, "test_done": false, "recording_gap": true },
        "setup_done": false,
        "updates": true,            // look for a newer Truefill once a day (update.rs)
    });
    if let Some(Value::Object(saved)) = h.read::<Value>("settings.json") {
        let o = s.as_object_mut().unwrap();
        // a group (fees, chart, notify, market) keeps the defaults of the keys the file does not have
        for (k, v) in saved {
            match (o.get_mut(&k), v) {
                (Some(Value::Object(d)), Value::Object(m)) => { for (kk, vv) in m { d.insert(kk, vv); } }
                (_, v) => { o.insert(k, v); }
            }
        }
    }
    s
}

fn set(h: &Host, a: &Value) -> Res {
    let Value::Object(change) = a else { return Err(bad("settings.set takes the keys to change")) };
    let mut saved: Map<String, Value> = h.read::<Map<String, Value>>("settings.json").unwrap_or_default();
    // a group changes key by key (`{chart: {bot: "x.py"}}` keeps the chart's indicators); `null` puts a key back to its default
    for (k, v) in change {
        match (saved.get_mut(k), v) {
            (_, Value::Null) => { saved.remove(k); }
            (Some(Value::Object(old)), Value::Object(new)) => { for (kk, vv) in new { if vv.is_null() { old.remove(kk); } else { old.insert(kk.clone(), vv.clone()); } } }
            _ => { saved.insert(k.clone(), v.clone()); }
        }
    }
    h.write("settings.json", &saved)?;
    Ok(settings(h))
}

fn state(h: &Arc<Host>) -> Res {
    Ok(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "settings": settings(h),
        "markets_held": super::files::markets(h),
        "indicators": super::ind::total(),
        "folder": h.cfg.root.display().to_string(),
    }))
}

/// What the search box finds for some typed text: markets (every venue's list as last heard), bots, indicators,
/// screens. Each item says where it goes: `to` is a route, `market` a market to open on the chart.
fn search(h: &Arc<Host>, q: &str) -> Res {
    let q = q.trim().to_lowercase();
    let hit = |s: &str| -> Option<u8> { let s = s.to_lowercase(); if q.is_empty() { Some(2) } else if s == q { Some(0) } else if s.starts_with(&q) { Some(1) } else if s.contains(&q) { Some(2) } else { None } };
    let tf = settings(h)["market"]["tf"].as_str().unwrap_or("1h").to_string();
    let held = h.store.held();
    // markets: the ones on this Mac first, then every venue's list
    let mut markets: Vec<(u8, f64, Value)> = Vec::new();
    for v in truefill_data::venues() {
        let Some((_, list)) = h.store.markets(v.id()) else { continue };
        for m in list {
            let Some(rank) = hit(&m.symbol).or_else(|| hit(&m.name)) else { continue };
            let have: Vec<&str> = held.iter().filter(|x| x.venue == m.venue && x.symbol == m.symbol).map(|x| x.tf.as_str()).collect();
            let use_tf = if have.contains(&tf.as_str()) || have.is_empty() { tf.clone() } else { have[0].to_string() };
            markets.push((rank * 2 + if have.is_empty() { 1 } else { 0 }, -m.volume_24h.max(0.0), json!({ "kind": "market", "title": m.symbol, "sub": v.name(), "symbol": m.symbol,
                "value": if m.price.is_finite() { json!(m.price) } else { Value::Null }, "held": !have.is_empty(), "market": { "venue": m.venue, "symbol": m.symbol, "tf": use_tf } })));
        }
    }
    // a market on this Mac whose venue has not been heard yet (the sample, before the first connection)
    for x in &held {
        if markets.iter().any(|m| m.2["market"]["venue"] == x.venue && m.2["symbol"] == x.symbol) { continue; }
        if let Some(rank) = hit(&x.symbol) {
            markets.push((rank * 2, 0.0, json!({ "kind": "market", "title": x.symbol, "sub": truefill_data::venue(&x.venue).map(|v| v.name()).unwrap_or("Venue"), "symbol": x.symbol, "value": null, "held": true,
                "market": { "venue": x.venue, "symbol": x.symbol, "tf": x.tf } })));
        }
    }
    markets.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    markets.dedup_by(|a, b| a.2["market"]["venue"] == b.2["market"]["venue"] && a.2["symbol"] == b.2["symbol"]);
    let markets: Vec<Value> = markets.into_iter().take(if q.is_empty() { 4 } else { 6 }).map(|m| m.2).collect();

    let mut bots = Vec::new();
    if let Ok(Value::Array(list)) = super::bots::call(h, "list", &json!({})) {
        for b in list {
            let (file, name) = (b["file"].as_str().unwrap_or(""), b["bots"][0]["name"].as_str().unwrap_or(""));
            if hit(file).or_else(|| hit(name)).is_none() { continue; }
            let last = &b["last"];
            bots.push(json!({ "kind": "bot", "title": if name.is_empty() { file } else { name }, "file": file, "error": !b["error"].is_null(),
                "sub": if !b["error"].is_null() { json!("Has an error") } else if last.is_object() { json!(format!("{} {}", last["market"]["symbol"].as_str().unwrap_or(""), last["market"]["tf"].as_str().unwrap_or(""))) } else { json!("Not tested yet") },
                "value": last["net"], "to": format!("bot/{}/{}", enc(file), if last.is_object() && b["error"].is_null() { "report" } else { "code" }) }));
        }
    }
    bots.truncate(5);

    let mut inds = Vec::new();
    if !q.is_empty() {
        let mut found: Vec<(u8, &truefill_core::ind::Ind)> = registry().list.iter().filter_map(|x| hit(x.name).or_else(|| hit(x.py)).or_else(|| hit(x.id)).map(|r| (r, x))).collect();
        found.sort_by_key(|x| x.0);
        for (_, x) in found.into_iter().take(5) { inds.push(json!({ "kind": "ind", "title": x.name, "sub": x.py, "to": format!("ind/{}", x.id) })); }
    }

    // things to do: with the market the text names when there is one, else with the chart's
    let m0 = markets.first().filter(|_| !q.is_empty()).map(|m| m["market"].clone());
    let sym = m0.as_ref().and_then(|m| m["symbol"].as_str()).map(String::from);
    let mut go: Vec<Value> = Vec::new();
    let screens: [(&str, &str, &str); 10] = [("Test a bot", "bots/new", "flask"), ("Download data", "data/add", "down2"), ("All bots", "bots", "bot"), ("Paper account", "paper", "play"), (if cfg!(target_os = "macos") { "Data on this Mac" } else { "Data on this computer" }, "data", "db"),
        ("Indicators", "ind", "ind"), ("Combine indicators", "combine", "layers"), ("Settings", "settings", "gear"), ("Your files", "files", "fold"), ("What's new", "update", "book")];
    for (i, (t, to, icon)) in screens.iter().enumerate() {
        let title = match (&sym, i) { (Some(s), 0) => format!("Test a bot on {s}"), (Some(s), 1) => format!("Download {s} data"), _ => t.to_string() };
        if q.is_empty() && i > 3 { continue; }
        if !q.is_empty() && i > 1 && hit(t).is_none() { continue; }
        if !q.is_empty() && i <= 1 && sym.is_none() && hit(t).is_none() { continue; }
        go.push(json!({ "kind": "do", "title": title, "to": to, "icon": icon, "market": if i <= 1 { m0.clone().unwrap_or(Value::Null) } else { Value::Null } }));
    }
    let mut out = Vec::new();
    for (name, items) in [("Markets", markets), ("Bots", bots), ("Indicators", inds), ("Do", go)] { if !items.is_empty() { out.push(json!({ "group": name, "items": items })); } }
    Ok(json!({ "q": q, "groups": out }))
}

/// A part of a route, as the screens' `seg()` writes it.
fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
