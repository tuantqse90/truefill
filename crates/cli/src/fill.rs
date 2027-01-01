//! `truefill fill <trades>` and `truefill test … --fill`: Bring trades without the window (#899). The host does all of it, as
//! for the app's screens (`bring.*` in crates/host/src/cmd/brought.rs): it reads the list, finds the venue its prices come
//! from, asks OKX which days it has, reads them one by one and prices the trades. What is here is the order of the steps, what
//! is said before anything is downloaded, and the answer in the words of the app's page (app/src/screens/bring/Bring.tsx; a
//! test below holds the two together). No figure is made here.
//!
//! A bot's trades are the report of its test (`test.export`), which the host takes as a list of ours. Such a list is not
//! compared with a venue's prices there, because its orders are known to be at a bar's open. Here the candles came from
//! anywhere, so they are compared before anything is priced (`whose`): candles of another venue, or on another clock, would put
//! that difference in the figure.

use serde_json::{json, Value};

use super::{f, file_name, group, left_out, n, plural, say, text_of, usd, wait, when, wrong, Args, Ask, Io, Stop, R};

/// What the command line says of the pricing.
pub struct Want { pub market: Option<String>, pub zone: Option<i64>, pub days: i64, pub slip: Option<bool>, pub yes: bool, pub trades: bool }
impl Default for Want { fn default() -> Want { Want { market: None, zone: None, days: 28, slip: None, yes: false, trades: false } } }


const PAID: &str = "The figure says what the orders would have paid on OKX.";
// The words of the app's page about what a figure is worth. Changed there and here in one commit.
const LIGHT: &str = "Priced on OKX's book, once a second. A trade that says about can be well off, because the price ran just then. A stop gets the worse of the two books around it; a few still come out too good, others too harsh. Over many trades this mostly evens out, so trust the total more than any one trade.";
const OWN: &str = "A report of Truefill is not compared with a venue's prices. If its test ran on another venue, the figure says what the orders would have paid on OKX.";
const MOMENTS: &str = "A list with seconds in its times is not compared with a venue's prices. If its test ran on another venue, the figure says what the orders would have paid on OKX.";
const FULL: &str = "Priced on OKX's full book.";
const BY_PRICE: &str = " Your file gives no reasons, so stops, takes and sales at the close were told by their price. A few can be the wrong one.";
const NO_FEES: &str = "The file has no fees, so none are taken.";
const NO_FUNDING: &str = " No funding is in this figure.";
const AHEAD: &str = "They opened or closed at a price their candle never had, so they are not priced. Your test may be reading ahead.";
/// Why trades have no price: the host's count, the words for one, the words for more, the rest of the sentence.
const REASONS: [(&str, &str, &str, &str); 14] = [
    ("inside", "opened inside its bar", "opened inside their bars", ", by a stop or limit order. The file does not say when."),
    ("never", "has", "have", " a price its bar never had."),
    ("unknown", "gives", "give", " a reason Truefill does not know: "),
    ("closed", "closed inside its bar", "closed inside their bars", ". The file does not say when."),
    ("both", "closed", "closed", " in a bar that opened and ended at the same price. The file does not say which of the two it was."),
    ("maybe", "left at the closing price of its bar", "left at the closing price of their bars", ". The file does not say if that was a stop, a take or a sale at the close."),
    ("beside", "was", "were", " sent at the moment of an exit that is not known. The price depends on which went first."),
    ("moved", "stop was moved inside its bar", "stops were moved inside their bars", ". The file does not say when."),
    ("no_bar", "has", "have", " no candle."),
    ("untouched", "stop or take was", "stops or takes were", " never reached on OKX."),
    ("unfilled", "take was", "takes were", " reached and not filled."),
    ("part", "take was", "takes were", " filled only in part."),
    ("thin", "was", "were", " larger than the whole book on OKX."),
    ("gap", "has", "have", " a hole in the book at that moment."),
];

pub fn days(v: &str) -> R<i64> {
    match v.trim() { "28" => Ok(28), "90" => Ok(90), "all" => Ok(0), v => Err(wrong(format!("--days is 28, 90 or all, not {v}."))) }
}

/// Minutes ahead of UTC: `+7`, `-3:30`, `UTC+05:30`, `UTC`.
pub fn zone(v: &str) -> R<i64> {
    let s = v.trim().to_ascii_uppercase();
    let s = s.strip_prefix("UTC").unwrap_or(&s);
    if s.is_empty() { return Ok(0); }
    let (sign, rest) = match s.strip_prefix('-') { Some(r) => (-1, r), None => (1, s.strip_prefix('+').unwrap_or(s)) };
    let (h, m) = rest.split_once(':').unwrap_or((rest, "0"));
    let part = |x: &str, most: i64| if x.is_empty() || x.len() > 2 { None } else { x.parse::<u8>().ok().map(i64::from).filter(|x| *x <= most) };
    match (part(h, 14), part(m, 59)) {
        (Some(h), Some(m)) if h * 60 + m <= 14 * 60 => Ok(sign * (h * 60 + m)),
        _ => Err(wrong(format!("--zone is the hours a clock is ahead of UTC, at most 14: +7, -3:30 or UTC, not {v}."))),
    }
}

/// The coin of a market's name: SOL of SOL/USDT:USDT, SOL-USDT-SWAP, SOLUSDT.P, sol.
fn coin(name: &str) -> String {
    let pair = name.trim().split(':').next().unwrap_or("").trim_end_matches(".P").to_ascii_uppercase();
    let base = pair.split(['/', '-', '_', ' ', '.']).next().unwrap_or("");
    if base.len() < pair.len() { return base.to_string(); }
    ["USDT", "USDC", "BUSD", "PERP", "USD"].iter().find_map(|e| base.strip_suffix(e)).filter(|b| !b.is_empty()).unwrap_or(base).to_string()
}

fn trades(k: u64) -> String { plural(k, "trade", "trades") }
/// Sizes and lengths of time as the app writes them (app/src/fmt.ts, `bytes` and `span`).
fn bytes(b: f64) -> String {
    if b >= 999.95e6 { format!("{:.1} GB", b / 1e9) } else if b >= 999.5e3 { format!("{:.1} MB", b / 1e6) } else if b >= 1e3 { format!("{:.0} KB", b / 1e3) } else { format!("{b:.0} B") }
}
fn about(s: f64) -> String {
    if s < 55.0 { return format!("about {:.0} s", ((s / 5.0).ceil() * 5.0).max(5.0)); }
    let m = (s.max(60.0) / 60.0).round();
    if m < 60.0 { format!("about {m:.0} min") } else if (m / 60.0).round() < 48.0 { format!("about {:.0} h", (m / 60.0).round()) } else { format!("about {:.0} days", (m / 1440.0).round()) }
}
fn clock(m: i64) -> String {
    let a = m.abs();
    if m == 0 { "UTC".into() } else { format!("UTC{}{}{}", if m < 0 { '-' } else { '+' }, a / 60, if a % 60 > 0 { format!(":{:02}", a % 60) } else { String::new() }) }
}
fn day(ms: &Value) -> String { when(ms.as_i64().unwrap_or(0))[..10].to_string() }

/// A question the venue could not be asked is no result; anything else is a wrong file or option.
fn no((code, m): (String, String)) -> Stop { if code == "bad_request" { wrong(m) } else { Stop(1, m) } }

/// `truefill fill <trades>`.
pub fn list(a: &Args, io: &mut Io, doc: &mut Value) -> R<()> {
    let file = a.file.as_deref().ok_or_else(|| wrong("Which trades? truefill fill trades.csv"))?;
    if !std::path::Path::new(file).is_file() { return Err(wrong(format!("There is no file {file}."))); }
    if file.ends_with(".py") { return Err(wrong(format!("{file} is a bot: truefill test {file} --data candles.csv --fill."))); }
    let text = text_of(file, "a list of trades")?;
    let run = super::open(a, false)?;
    let ask = |cmd: &str, args: Value| super::call(&run.h, cmd, args);
    let b = read(&ask, &a.want, file, &file_name(file), &text, io, a.json)?;
    price(&ask, a, b, None, io, doc)
}

/// `truefill test … --fill`: the trades of the test that just ran.
pub fn test(ask: &Ask, a: &Args, market: &Value, id: &Value, io: &mut Io, doc: &mut Value) -> R<()> {
    let data = a.data.as_deref().unwrap_or("");
    let x = ask("test.export", json!({ "id": id })).map_err(no)?;
    let text = text_of(x["path"].as_str().unwrap_or(""), "the report of the test")?;
    // the market is told by the name of the candles' file, as the app tells it by the name of a list's
    let b = read(ask, &a.want, data, &file_name(data), &text, io, a.json)?;
    price(ask, a, b, Some(market), io, doc)
}

/// The list read by the host, and its market on OKX: what the file says, or what the person does.
fn read(ask: &Ask, want: &Want, file: &str, name: &str, text: &str, io: &mut Io, json_out: bool) -> R<Value> {
    // the host reads a list without a network too and then knows no market: asked first, so that this is not said of the file
    let known = ask("market.list", json!({ "venue": "okx", "max_age": 86_400 })).map_err(|(_, m)| Stop(1, m))?;
    let known: Vec<&str> = known["markets"].as_array().into_iter().flatten().filter_map(|m| m["symbol"].as_str()).collect();
    let mut b = ask("bring.read", json!({ "name": name, "text": text })).map_err(|(_, m)| wrong(format!("{file}: {m}")))?;
    let markets = b["markets"].as_array().cloned().unwrap_or_default();
    let mut said = want.market.as_deref();
    if markets.len() > 1 {
        let of = |m: &Value| m["symbol"].as_str().unwrap_or("No name").to_string();
        let all = markets.iter().map(|m| format!("{}, {}", of(m), trades(n(&m["trades"])))).collect::<Vec<_>>().join("; ");
        let ask_one = || wrong(format!("{file} holds {} markets, one at a time: {all}. Say which: --market {}", markets.len(), of(&markets[0])));
        let w = said.take().ok_or_else(ask_one)?;
        let exact = markets.iter().position(|m| of(m).eq_ignore_ascii_case(w));
        let mut like = markets.iter().enumerate().filter(|(_, m)| coin(&of(m)) == coin(w)).map(|x| x.0);
        let i = match (exact, like.next(), like.next()) { (Some(i), ..) | (None, Some(i), None) => i, _ => return Err(ask_one()) };
        b = ask("bring.set", json!({ "id": b["id"], "market": i })).map_err(no)?;
        if b["okx"].is_null() { return Err(Stop(1, format!("OKX has no perpetual market of {}.", of(&markets[i])))); }
    }
    if let Some(w) = said {
        let up = w.to_ascii_uppercase();
        let hit = [up.clone(), format!("{up}-USDT-SWAP"), format!("{}-USDT-SWAP", coin(w))].into_iter().find(|s| known.contains(&s.as_str()))
            .ok_or_else(|| wrong(format!("OKX has no perpetual market named {w}.")))?;
        if b["okx"] != hit.as_str() { b = ask("bring.set", json!({ "id": b["id"], "okx": hit })).map_err(no)?; }
    }
    if b["okx"].is_null() {
        return Err(wrong(match markets.first().and_then(|m| m["symbol"].as_str()) {
            Some(s) => format!("The file says {s}. OKX has no such market. Say which: --market SOL"),
            None => format!("{file} names no market, and there is none in capitals in its name (SOL_1H.csv). Say which: --market SOL"),
        }));
    }
    if let Some(z) = want.zone {
        if b["zoned"] == true { return Err(wrong(format!("{file} names its time zone: leave --zone out."))); }
        b = ask("bring.set", json!({ "id": b["id"], "zone": z })).map_err(no)?;
    }
    if !json_out { let _ = io.out.flush(); }
    Ok(b)
}

/// The venue whose candles a bot was tested on, over the days that would be priced (`bring.candles`): each of them has to be its own.
fn whose(ask: &Ask, id: &Value, market: &Value, days: &Value, okx: &str, io: &mut Io) -> R<String> {
    let job = ask("bring.candles", json!({ "id": id, "market": market, "days": days })).map_err(no)?;
    let w = wait(ask, job["job"].as_str().unwrap_or(""), io, &|_| Some("comparing the candles".into())).map_err(|(_, m)| Stop(1, format!("The candles could not be compared. {m}")))?;
    if let Some(v) = w["venue"].as_str() { return Ok(v.into()); }
    let off = w["off"].as_array().cloned().unwrap_or_default();
    let asked = w["asked"].as_array().into_iter().flatten().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(" or ");
    Err(Stop(1, match (w["near"].as_str(), off.first()) {
        (Some(v), Some(d)) if (off.len() as u64) < n(&w["days"]) => format!("The candles of {} are not {v}'s{}. On every day with a trade at least 95 of 100 have to open and close at its prices, to the last digit. Is the file in UTC all year, and of one venue? No figure is guessed.",
            day(d), if off.len() > 1 { format!(", nor those of {}", plural(off.len() as u64 - 1, "more day", "more days")) } else { String::new() }),
        _ => format!("Too few candles match the prices of {asked} perpetuals of {} exactly. They are another venue's or spot prices, or their times are not UTC. No figure is guessed.", coin(okx)),
    }))
}

/// What can be checked, said before anything is downloaded; then the days, and what they leave of the list. `candles`: the market
/// a bot was tested on, when the list is its test's.
fn price(ask: &Ask, a: &Args, b: Value, candles: Option<&Value>, io: &mut Io, doc: &mut Value) -> R<()> {
    let (want, j) = (&a.want, a.json);
    let id = b["id"].clone();
    let own = candles.is_some();
    let job = ask("bring.plan", json!({ "id": id })).map_err(no)?;
    let plan = wait(ask, job["job"].as_str().unwrap_or(""), io, &|p| Some(if p["phase"] == "days" { "asking OKX which days it has" } else { "finding where the prices come from" }.into())).map_err(|(_, m)| Stop(1, m))?;
    let mut b = plan["view"].clone();
    doc["fill"] = json!({ "list": b, "plan": { "choices": plan["choices"], "trades": plan["trades"], "none": plan["none"], "full": plan["full"], "known": plan["known"], "odd": plan["odd"] } });
    let market = b["okx"].as_str().unwrap_or("").to_string();
    if !own {
        let from = b["from"].as_str().map(|x| format!(" from {x}")).unwrap_or_default();
        say(io, j, format!("{}: {}{from}, {} in your test, {} to {} UTC", a.file.as_deref().unwrap_or(""), trades(n(&b["trades"])), usd(f(&b["net"])), day(&b["t0"]), day(&b["t1"])));
        if let Some(l) = left_out(n(&b["skipped"]), &b["first_bad"], "trades") { say(io, j, l); }
        if n(&b["open"]) > 0 { say(io, j, format!("{} still open, left out.", plural(n(&b["open"]), "trade is", "trades are"))); }
        if b["zoned"] != true {
            let z = b["zone"].as_i64().unwrap_or(0);
            say(io, j, format!("Times read as {}{}.", clock(z), if b["zone_by"] == "prices" { ", as the prices say" } else { "" }));
        }
        if let Some(v) = b["source"]["venue"].as_str() { say(io, j, format!("The prices are {v}'s.{}", if v == "OKX" { String::new() } else { format!(" {PAID}") })); }
        // a report of ours is not compared with a venue's prices (`own` in brought.rs), so nobody knows here which they are
        if b["from"] == "Truefill" { say(io, j, OWN); } else if b["step"].is_null() { say(io, j, MOMENTS); }
        // why no share of the test is said to be kept, before anything is downloaded
        if let Some(why) = b["unfit"].as_str() { say(io, j, why); }
    }
    let (known, odd) = (n(&plan["known"]), n(&plan["odd"]));
    if known > 0 && odd * 5 > known {
        return Err(wrong(format!("{} was not at these prices on OKX: {} of {}. Give another market (--market){}.", coin(&market), group(odd), trades(known), if own || b["zoned"] == true { "" } else { ", or the clock these times were written in (--zone)" })));
    }
    if let Some(why) = b["shut"].as_str() { return Err(Stop(1, format!("These trades can't be checked. {why}"))); }
    if b["asks"].is_object() {
        let s = &b["asks"];
        let far = match (s["share"].as_f64(), n(&s["steps"])) { (Some(x), _) => format!("{}%", super::trim(x * 100.0)), (_, 1) => "one price step".into(), (_, k) => format!("{k} price steps") };
        let Some(yes) = want.slip else {
            return Err(wrong(format!("Did your test add slippage? Nearly every entry is {far} worse than its bar's {} on {}. If it did not, the orders filled inside their bars. Say --slippage yes or --slippage no.",
                if s["at_close"] == true { "close" } else { "open" }, b["source"]["venue"].as_str().unwrap_or("its venue"))));
        };
        b = ask("bring.set", json!({ "id": id, "slip": yes })).map_err(no)?;
        if let Some(why) = b["shut"].as_str() { return Err(Stop(1, format!("These trades can't be checked. {why}"))); }
    }
    let choices = plan["choices"].as_array().cloned().unwrap_or_default();
    if choices.is_empty() { return Err(Stop(1, "OKX has no order book of these days. Nothing can be checked, and no figure is guessed.".into())); }
    if n(&plan["none"]) > 0 { say(io, j, format!("OKX has no book for {}. No figure is guessed for them.", trades(n(&plan["none"])))); }
    let offer = |c: &Value| format!("{}: {}, {}, {}, {}", if c["days"] == 0 { "Every trade".into() } else { format!("Newest {} days", c["days"]) },
        trades(n(&c["trades"])), plural(n(&c["files"]), "file", "files"), bytes(f(&c["bytes"])), about(f(&c["seconds"])));
    // a list shorter than 28 days is one offer: all of it. 90 days that are the same as another offer are not taken for one of them
    let c = match choices.iter().find(|c| c["days"] == want.days) {
        Some(c) => c,
        None if want.days == 28 || choices.len() == 1 => &choices[0],
        None => return Err(wrong(format!("--days {} is no offer of its own here: {}.", if want.days == 0 { "all".into() } else { want.days.to_string() },
            choices.iter().map(|c| format!("--days {}", if c["days"] == 0 { "all".into() } else { c["days"].to_string() })).collect::<Vec<_>>().join(" or ")))),
    };
    if let Some(k) = candles {
        let v = whose(ask, &id, k, &c["days"], &market, io)?;
        doc["fill"]["candles"] = json!(v);
        if v != "OKX" { say(io, j, format!("The candles are {v}'s. {PAID}")); }
    }
    say(io, j, format!("On {market}. {}.", offer(c)));
    if !want.yes {
        for x in choices.iter().filter(|x| x["days"] != c["days"]) { say(io, j, format!("{} (--days {}).", offer(x), if x["days"] == 0 { "all".into() } else { x["days"].to_string() })); }
        return Err(Stop(1, "No day was read yet: add --yes. OKX sends the book, one file a day. Each file is read, then dropped, and nothing is kept for another run.".into()));
    }

    let job = ask("bring.start", json!({ "id": id, "days": c["days"] })).map_err(no)?;
    let done = wait(ask, job["job"].as_str().unwrap_or(""), io, &|p| Some(if p["phase"] != "book" { "laying the trades on the candles".into() } else {
        format!("reading {}  day {} of {}  {} of {} priced{}", day(&p["day"]), n(&p["n"]) + 1, n(&p["days"]), group(n(&p["priced"])), trades(n(&p["of"])), p["left_s"].as_f64().map(|s| format!("  {} left", about(s))).unwrap_or_default())
    })).map_err(|(_, m)| Stop(1, m))?;
    let b = ask("bring.view", json!({ "id": id })).map_err(no)?;
    doc["fill"]["list"] = b.clone();
    doc["fill"]["run"] = done.clone();
    let r = &b["result"];
    let fee = if own && a.fee.is_none() { dearer(ask, &b, &market) } else { None };
    tell(&b, r, fee, want.trades, io, j);
    if !done["failed"].is_null() {
        let (on, bad) = (day(&done["failed"]["day"]), done["bad_days"].as_array().map_or(0, Vec::len));
        let what = if bad > 1 { format!("{bad} days could not be read, the last {on}") } else { format!("{on} could not be read") };
        return Err(Stop(1, format!("{what}: {}", done["failed"]["message"].as_str().unwrap_or(""))));
    }
    if n(&r["priced"]) == 0 { return Err(Stop(1, "No trade has a price, so there is no figure.".into())); }
    Ok(())
}

/// The trades of a test are priced at the fee of the test. When nobody named one, that is the fee of a CSV and not the venue's own:
/// both are said, and how to give the venue's.
fn dearer(ask: &Ask, b: &Value, market: &str) -> Option<String> {
    let known = ask("market.list", json!({ "venue": "okx", "max_age": 86_400 })).ok()?;
    let venue = known["markets"].as_array()?.iter().find(|m| m["symbol"] == market)?["taker_fee"].as_f64()?;
    let paid = b["fee"].as_f64()?;
    let of = |x: f64| super::trim(x * 100.0);
    (of(paid) != of(venue)).then(|| format!("Fee {}% a side, as in the test. OKX takes {1}%: give --fee {1}%.", of(paid), of(venue)))
}

/// The app's page of a priced list, as lines. `fee`: what to say of a fee nobody named.
fn tell(b: &Value, r: &Value, fee: Option<String>, rows: bool, io: &mut Io, j: bool) {
    let k = |x: &str| n(&r[x]);
    let out = k("left") + k("none");
    if rows {
        for x in r["rows"].as_array().into_iter().flatten() {
            let real = match (x["true"].as_f64(), x["none"].as_str()) { (Some(t), _) => format!("{}{}", if x["about"] == true { "about " } else { "" }, usd(t)), (_, why) => why.unwrap_or("").to_string() };
            say(io, j, format!("{}  {:5}  {:>14}  {real}", when(x["t"].as_i64().unwrap_or(0)), if f(&x["side"]) > 0.0 { "Long" } else { "Short" }, usd(f(&x["net"]))));
        }
    }
    if k("priced") > 0 {
        say(io, j, format!("What a real fill leaves: {} of {} in your test, {}{}", usd(f(&r["net"])), usd(f(&r["mine"])), if out > 0 { format!("{} of {}", group(k("priced")), trades(k("priced") + out)) } else { trades(k("priced")) },
            r["kept"].as_f64().map(|x| format!(", {:.0}% kept", x * 100.0)).unwrap_or_default()));
        // which days the figure is of: the newest first, so after a bot's test the ones kept unseen
        if let (Some(from), Some(to)) = (r["from"].as_i64(), r["to"].as_i64()) { say(io, j, format!("These trades opened from {} to {} UTC.", &when(from)[..10], &when(to)[..10])); }
        if let Some(l) = fee { say(io, j, l); }
        say(io, j, format!("Where it went: spread, depth {}   delay {}   stops slip {}", usd(f(&r["book"])), usd(f(&r["delay"])), usd(f(&r["stop"]))));
    }
    let short = k("untouched") + k("unfilled") + k("part");
    if short > 0 { say(io, j, format!("Not in it: {} that did not fill, {} in your test", plural(short, "order", "orders"), usd(f(&r["short"])))); }
    if out > 0 {
        say(io, j, format!("{} no price:", plural(out, "trade has", "trades have")));
        for l in unchecked(r) { say(io, j, format!("  {l}")); }
        say(io, j, format!("  No figure is guessed, and {} in no sum here.", if out == 1 { "it is" } else { "they are" }));
    }
    if k("never") > 0 { say(io, j, format!("{} too good. {AHEAD}", plural(k("never"), "trade looks", "trades look"))); }
    if k("priced") > 0 {
        let fees = b["note"].as_str().or(b["fee"].is_null().then_some(NO_FEES));
        say(io, j, format!("{}{} {} ms from order to book.{}{}", if k("full") == k("priced") { FULL } else { LIGHT }, if r["by_price"] == true { BY_PRICE } else { "" }, r["delay_ms"], fees.map(|s| format!(" {s}")).unwrap_or_default(),
            if b["funded"] == true { "" } else { NO_FUNDING }));
    }
}

/// Why trades have no price, a sentence for each reason: `unchecked` of the app's page.
fn unchecked(r: &Value) -> Vec<String> {
    let mut v = Vec::new();
    for (key, one, many, rest) in REASONS {
        let k = n(&r[key]);
        if k == 0 { continue; }
        let mut s = format!("{}{rest}", plural(k, one, many));
        if key == "unknown" {
            let w: Vec<&str> = r["words"].as_array().into_iter().flatten().filter_map(|w| w[0].as_str()).collect();
            s += &w.iter().take(3).map(|w| format!("“{w}”")).collect::<Vec<_>>().join(", ");
            if w.len() > 3 { s += &format!(" and {} more", w.len() - 3); }
            s += ". Write Stop, Take or Exit there and bring the file again.";
        }
        v.push(s);
    }
    let book = n(&r["none"]).saturating_sub(REASONS.iter().map(|x| n(&r[x.0])).sum());
    if book > 0 { v.push(format!("{} no order book on OKX.", plural(book, "has", "have"))); }
    let left = n(&r["left"]);
    if left > 0 { v.push(format!("The {} of {} {} not read.", if left == 1 { "day" } else { "days" }, group(left), if left == 1 { "was" } else { "were" })); }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const PAGE: &str = include_str!("../../../app/src/screens/bring/Bring.tsx");

    /// The same words about a figure's limits here and in the app.
    #[test]
    fn the_words_are_the_words_of_the_apps_page() {
        for s in [LIGHT, FULL, OWN, MOMENTS, BY_PRICE, NO_FEES, NO_FUNDING, AHEAD, "What a real fill leaves", "Where it went", "No figure is guessed, and ", "that did not fill", "ms from order to book."] { assert!(PAGE.contains(s), "not in the app any more: {s}"); }
        for (key, one, many, rest) in REASONS {
            assert!(PAGE.contains(&format!("r.{key} ? `${{one(r.{key}, '{one}', '{many}')}}{rest}")), "not in the app any more: {key}, {one}{rest}");
        }
        assert_eq!(PAGE.matches("? `${one(").count(), REASONS.len() + 1, "the app has another reason (the last is a trade without a book)");
    }

    #[test]
    fn clocks_coins_and_sizes() {
        let z = |s: &str| zone(s).map_err(|e| (e.0, e.1));
        assert_eq!(["+7", "7", "-3:30", "UTC+05:30", "utc", "0", "-14"].map(|s| z(s).ok()), [Some(420), Some(420), Some(-210), Some(330), Some(0), Some(0), Some(-840)]);
        for s in ["15", "+14:30", "7:60", "seven", "+-7", "+", "7:"] { assert_eq!(z(s).err().map(|e| e.0), Some(2), "{s}"); }
        assert_eq!(["SOL/USDT:USDT", "SOL-USDT-SWAP", "SOLUSDT.P", "sol", "SOL_USDT", "1000PEPEUSDT", "USD"].map(coin), ["SOL", "SOL", "SOL", "SOL", "SOL", "1000PEPE", "USD"]);
        assert_eq!([0.0, 12_300.0, 48.4e6, 1.24e9].map(bytes), ["0 B", "12 KB", "48.4 MB", "1.2 GB"]);
        assert_eq!([3.0, 41.0, 60.0, 260.0, 7_300.0, 200_000.0].map(about), ["about 5 s", "about 45 s", "about 1 min", "about 4 min", "about 2 h", "about 2 days"]);
        assert_eq!([0, 420, -210].map(clock), ["UTC", "UTC+7", "UTC-3:30"]);
        assert_eq!((days("90").ok(), days("all").ok(), days("30").err().map(|e| e.0)), (Some(90), Some(0), Some(2)));
    }

    // ---- the steps, with a host that is made up

    struct Fake { candles: Value, view: Value, plan: Value, done: Value, result: Value, said: RefCell<Vec<String>> }
    impl Fake {
        fn new() -> Fake {
            let view = json!({ "id": "a1", "from": "backtesting.py", "step": 900_000, "trades": 40, "net": 1003.1, "t0": 1_794_182_400_000i64, "t1": 1_797_000_000_000i64, "skipped": 1, "first_bad": { "line": 7, "why": "its size is not a number" }, "open": 2,
                "zoned": false, "zone": 420, "zone_by": "prices", "markets": [{ "symbol": "SOLUSDT", "trades": 40 }], "market": 0, "okx": "SOL-USDT-SWAP", "scale": 1.0, "fee": null, "source": { "venue": "Binance", "at_close": false }, "asks": null, "shut": null, "result": null });
            let result = json!({ "priced": 10, "none": 4, "left": 1, "mine": 900.0, "net": 700.5, "kept": 0.778, "book": -120.0, "delay": -50.0, "stop": -29.5, "about": 1, "full": 0, "by_price": true, "inside": 1, "never": 1, "no_bar": 0,
                "closed": 0, "moved": 0, "both": 0, "maybe": 0, "beside": 0, "unknown": 1, "words": [["so: 49%", 1]], "untouched": 1, "unfilled": 0, "part": 0, "short": 33.0, "delay_ms": 100,
                "rows": [{ "i": 0, "t": 1_794_182_400_000i64, "side": 1, "why": "Stop", "net": 90.0, "never": false, "true": 70.25, "about": true }, { "i": 1, "t": 1_794_186_000_000i64, "side": -1, "why": "Close", "net": 5.0, "never": false, "none": "Opened inside its bar" }] });
            let plan = json!({ "choices": [{ "days": 28, "trades": 15, "left": 15, "files": 21, "bytes": 1.24e9, "seconds": 311.0 }, { "days": 0, "trades": 36, "left": 36, "files": 50, "bytes": 3.1e9, "seconds": 770.0 }], "trades": 40, "none": 4, "full": 0, "known": 40, "odd": 0 });
            Fake { candles: json!({ "venue": "OKX", "near": "OKX", "asked": ["OKX"], "days": 9, "off": [] }), view, plan, done: json!({ "priced": 10, "of": 15, "stopped": false, "failed": null }), result, said: RefCell::default() }
        }
        fn ask(&self, cmd: &str, a: Value) -> Result<Value, (String, String)> {
            if cmd != "job.get" { self.said.borrow_mut().push(format!("{cmd} {a}")); }
            let over = |k: &str, v: Value| { let mut x = self.view.clone(); x[k] = v; x };
            Ok(match cmd {
                "market.list" => json!({ "markets": [{ "symbol": "SOL-USDT-SWAP", "taker_fee": 0.0005 }, { "symbol": "BTC-USDT-SWAP", "taker_fee": 0.0005 }] }),
                "bring.read" => self.view.clone(),
                "bring.set" if a["okx"].is_string() => over("okx", a["okx"].clone()),
                "bring.set" if a["slip"] == false => over("shut", json!("Then these orders filled inside their bars.")),
                "bring.set" => self.view.clone(),
                "bring.plan" => json!({ "job": "plan" }),
                "bring.start" => json!({ "job": "start" }),
                "bring.candles" => json!({ "job": "candles" }),
                "bring.view" => over("result", self.result.clone()),
                "job.get" => { let mut p = self.plan.clone(); p["view"] = self.view.clone(); json!({ "state": "done", "result": if a["id"] == "plan" { p } else if a["id"] == "candles" { self.candles.clone() } else { self.done.clone() } }) }
                c => return Err(("x".into(), format!("not asked for: {c}"))),
            })
        }
        /// The exit code, the answer, the last words and the whole of it as JSON.
        fn run(&self, line: &str) -> (i32, String, String, Value) {
            let argv: Vec<String> = line.split_whitespace().map(String::from).collect();
            let a = match super::super::parse(&argv) { Ok(a) => a, Err(Stop(c, m)) => return (c, String::new(), m, Value::Null) };
            let (mut out, mut err, mut doc) = (Vec::new(), Vec::new(), json!({}));
            let mut io = Io { out: &mut out, err: &mut err, live: false };
            let ask = |c: &str, a: Value| self.ask(c, a);
            let r = read(&ask, &a.want, "t.csv", "t.csv", "", &mut io, a.json).and_then(|b| price(&ask, &a, b, a.fill.then_some(&json!({ "venue": "file", "symbol": "SOL", "tf": "15m" })), &mut io, &mut doc));
            let (code, m) = match r { Ok(()) => (0, String::new()), Err(Stop(c, m)) => (c, m) };
            (code, String::from_utf8(out).unwrap(), m, doc)
        }
        fn did(&self, cmd: &str) -> usize { self.said.borrow().iter().filter(|s| s.starts_with(cmd)).count() }
    }

    #[test]
    fn what_is_downloaded_is_said_first_and_nothing_is_read_without_a_yes() {
        let h = Fake::new();
        let (code, out, m, doc) = h.run("fill t.csv");
        assert_eq!((code, h.did("bring.start")), (1, 0), "{out}{m}");
        assert!(m.starts_with("No day was read yet: add --yes."), "{m}");
        for s in ["t.csv: 40 trades from backtesting.py, +$1,003.10 in your test, ", "1 line is not trades and was left out. Line 7: its size is not a number.", "2 trades are still open, left out.", "Times read as UTC+7, as the prices say.",
            "The prices are Binance's. The figure says what the orders would have paid on OKX.", "OKX has no book for 4 trades. No figure is guessed for them.",
            "On SOL-USDT-SWAP. Newest 28 days: 15 trades, 21 files, 1.2 GB, about 5 min.", "Every trade: 36 trades, 50 files, 3.1 GB, about 13 min (--days all)."] { assert!(out.contains(s), "{s}\n{out}"); }
        assert!(doc["fill"]["plan"]["choices"][0]["bytes"] == 1.24e9 && doc["fill"]["run"].is_null());
        // 90 days is no offer of this list: said, not taken for another
        let (code, _, m, _) = h.run("fill t.csv --days 90 --yes");
        assert!(code == 2 && m.contains("--days 28 or --days all") && h.did("bring.start") == 0, "{m}");
    }

    #[test]
    fn the_answer_is_the_apps_page_as_lines() {
        let h = Fake::new();
        let (code, out, m, doc) = h.run("fill t.csv --days all --yes --trades");
        assert_eq!((code, m.as_str()), (0, ""), "{out}");
        assert!(h.said.borrow().iter().any(|s| s == r#"bring.start {"days":0,"id":"a1"}"#), "{:?}", h.said.borrow());
        for s in ["What a real fill leaves: +$700.50 of +$900.00 in your test, 10 of 15 trades, 78% kept", "Where it went: spread, depth -$120.00   delay -$50.00   stops slip -$29.50", "Not in it: 1 order that did not fill, +$33.00 in your test",
            "5 trades have no price:", "  1 opened inside its bar, by a stop or limit order. The file does not say when.", "  1 has a price its bar never had.", "  1 gives a reason Truefill does not know: “so: 49%”. Write Stop, Take or Exit there and bring the file again.",
            "  1 stop or take was never reached on OKX.", "  The day of 1 was not read.", "  No figure is guessed, and they are in no sum here.", "1 trade looks too good. They opened", "about +$70.25", "Opened inside its bar", "100 ms from order to book. The file has no fees, so none are taken."] { assert!(out.contains(s), "{s}\n{out}"); }
        assert!(out.contains(LIGHT) && out.contains(BY_PRICE) && !out.contains(FULL));
        assert_eq!(doc["fill"]["list"]["result"]["net"], 700.5);
        assert!(!out.contains("A report of Truefill"));
        // an order the book could not hold is no order without a book
        let mut h = Fake::new();
        (h.result["none"], h.result["thin"], h.result["gap"]) = (json!(8), json!(2), json!(1));
        let out = h.run("fill t.csv --yes").1;
        for s in ["  2 were larger than the whole book on OKX.", "  1 has a hole in the book at that moment.", "  1 has no order book on OKX."] { assert!(out.contains(s), "{s}\n{out}"); }
        let h = Fake::new();
        // as JSON the lines go to the messages
        assert_eq!(h.run("fill t.csv --yes --json").1, "");
        // how the host read the fees, and why no share is kept, are the host's sentences
        let mut h = Fake::new();
        (h.view["fee"], h.view["note"], h.view["unfit"], h.result["kept"]) = (json!(0.0005), json!("The profit is before its fees."), json!("The two can not be compared."), Value::Null);
        let (_, out, _, _) = h.run("fill t.csv --yes");
        assert!(out.contains("from order to book. The profit is before its fees. No funding is in this figure.\n") && !out.contains(NO_FEES) && out.contains("10 of 15 trades\n"), "{out}");
        assert!(out.find("The two can not be compared.").unwrap() < out.find("Newest 28 days").unwrap(), "{out}");
        // a file with funding has it in the figure
        h.view["funded"] = json!(true);
        assert!(!h.run("fill t.csv --yes").1.contains(NO_FUNDING));
    }

    #[test]
    fn a_fee_nobody_named_is_said_beside_the_venues() {
        let mut h = Fake::new();
        h.view["fee"] = json!(0.00028);
        let line = "test b.py --data t.csv --fill --yes";
        let out = h.run(line).1;
        assert!(out.contains("10 of 15 trades, 78% kept\nFee 0.028% a side, as in the test. OKX takes 0.05%: give --fee 0.05%.\nWhere it went"), "{out}");
        // the person named one, or the list is a file's: nothing to say
        for line in ["test b.py --data t.csv --fill --yes --fee 0.028%", "fill t.csv --yes"] { let out = h.run(line).1; assert!(out.contains("What a real fill leaves") && !out.contains("as in the test"), "{out}"); }
        // the venue's already
        h.view["fee"] = json!(0.0005);
        assert!(!h.run(line).1.contains("as in the test"));
    }

    /// The second reader of #899: a file can be right for its newest month and wrong before.
    #[test]
    fn a_bots_candles_have_to_be_a_venues_on_every_day_that_is_priced() {
        let mut h = Fake::new();
        let line = "test b.py --data t.csv --fill --yes";
        let (code, out, m, doc) = h.run(line);
        assert!(code == 0 && !out.contains("The candles are") && doc["fill"]["candles"] == "OKX", "{out} {m}");
        assert!(h.said.borrow().iter().any(|s| s == r#"bring.candles {"days":28,"id":"a1","market":{"symbol":"SOL","tf":"15m","venue":"file"}}"#), "{:?}", h.said.borrow());
        h.candles["venue"] = json!("Binance");
        assert!(h.run(line).1.contains("The candles are Binance's. The figure says what the orders would have paid on OKX."));
        let begun = h.did("bring.start");
        h.candles = json!({ "venue": null, "near": "OKX", "asked": ["OKX", "Binance"], "days": 9, "off": [1_792_800_000_000i64, 1_792_886_400_000i64] });
        let (code, _, m, _) = h.run(line);
        assert!(code == 1 && m.starts_with("The candles of 2026-10-24 are not OKX's, nor those of 1 more day. ") && m.ends_with("No figure is guessed."), "{m}");
        h.candles["off"] = json!([1_792_800_000_000i64]);
        assert!(h.run(line).2.starts_with("The candles of 2026-10-24 are not OKX's. "));
        h.candles["days"] = json!(1);
        assert!(h.run(line).2.starts_with("Too few candles match the prices of OKX or Binance perpetuals of SOL exactly."));
        // a venue without the coin is asked and has no candles
        h.candles = json!({ "venue": null, "near": null, "asked": ["OKX"], "days": 9, "off": [] });
        assert!(h.run(line).2.starts_with("Too few candles match the prices of OKX perpetuals of SOL exactly."));
        assert_eq!(h.did("bring.start"), begun, "nothing is downloaded for a refused file");
        // a list of trades has its own look at the prices
        h.run("fill t.csv --yes");
        assert_eq!(h.did("bring.candles"), 6);
    }

    #[test]
    fn what_ends_without_a_figure_says_why() {
        let mut h = Fake::new();
        // a day that could not be read: the figure of the others stands, and it is no success
        h.done["failed"] = json!({ "day": 1_794_182_400_000i64, "message": "OKX can not be reached." });
        let (code, out, m, _) = h.run("fill t.csv --yes");
        assert!(code == 1 && out.contains("What a real fill leaves") && m == "2026-11-09 could not be read: OKX can not be reached.", "{code} {m}");
        h.done["bad_days"] = json!([1_794_096_000_000i64, 1_794_182_400_000i64]);
        assert_eq!(h.run("fill t.csv --yes").2, "2 days could not be read, the last 2026-11-09: OKX can not be reached.");
        h = Fake::new();
        (h.result["priced"], h.result["mine"], h.result["net"]) = (json!(0), json!(0.0), json!(0.0));
        let (code, out, m, _) = h.run("fill t.csv --yes");
        assert!(code == 1 && !out.contains("What a real fill leaves") && !out.contains("once a second") && m.contains("No trade has a price"), "{code} {out} {m}");
        h = Fake::new();
        h.view["shut"] = json!("The test ran on another venue. No figure is guessed.");
        let (code, _, m, _) = h.run("fill t.csv --yes");
        assert!((code, h.did("bring.start")) == (1, 0) && m == "These trades can't be checked. The test ran on another venue. No figure is guessed.", "{m}");
        h = Fake::new();
        h.plan["choices"] = json!([]);
        assert!(h.run("fill t.csv --yes").2.starts_with("OKX has no order book of these days."));
        h.plan = json!({ "choices": [], "known": 40, "odd": 9 });
        let (code, _, m, _) = h.run("fill t.csv --yes");
        assert!(code == 2 && m.starts_with("SOL was not at these prices on OKX: 9 of 40 trades."), "{m}");
    }

    #[test]
    fn what_only_the_person_knows_is_asked() {
        let mut h = Fake::new();
        h.view["asks"] = json!({ "steps": null, "share": 0.0005, "at_close": false });
        let (code, _, m, _) = h.run("fill t.csv --yes");
        assert!((code, h.did("bring.start")) == (2, 0) && m == "Did your test add slippage? Nearly every entry is 0.05% worse than its bar's open on Binance. If it did not, the orders filled inside their bars. Say --slippage yes or --slippage no.", "{m}");
        assert_eq!((h.run("fill t.csv --yes --slippage yes").0, h.did("bring.start")), (0, 1));
        let (code, _, m, _) = h.run("fill t.csv --yes --slippage no");
        assert!((code, h.did("bring.start")) == (1, 1) && m.starts_with("These trades can't be checked. Then these orders"), "{m}");

        h = Fake::new();
        (h.view["okx"], h.view["markets"]) = (Value::Null, json!([{ "symbol": null, "trades": 40 }]));
        assert_eq!((h.run("fill t.csv").0, h.run("fill t.csv").2.as_str()), (2, "t.csv names no market, and there is none in capitals in its name (SOL_1H.csv). Say which: --market SOL"));
        assert!(h.run("fill t.csv --market DOGE").2.contains("OKX has no perpetual market named DOGE."));
        for w in ["btc", "BTC/USDT", "BTC-USDT-SWAP"] { h.run(&format!("fill t.csv --market {w}")); assert_eq!(h.said.borrow().iter().rev().find(|s| s.starts_with("bring.set")).unwrap(), r#"bring.set {"id":"a1","okx":"BTC-USDT-SWAP"}"#, "{w}"); }

        // a name out of somebody else's file can not write over the lines above it
        h = Fake::new();
        h.view["markets"] = json!([{ "symbol": "SOL\u{1b}[2A\u{202e}/USDT", "trades": 30 }, { "symbol": "BTC/USDT", "trades": 10 }]);
        assert!(h.run("fill t.csv").2.contains("SOL"), "one of the two");
        assert_eq!(super::super::clean("SOL\u{1b}[2A\u{202e}/USDT\r\nnext"), "SOL [2A /USDT \nnext");

        h = Fake::new();
        (h.view["from"], h.view["source"]) = (json!("Truefill"), Value::Null);
        assert!(h.run("fill t.csv").1.contains("A report of Truefill is not compared with a venue's prices."));
        // so are times that stand on no bar
        (h.view["from"], h.view["step"]) = (Value::Null, Value::Null);
        assert!(h.run("fill t.csv").1.contains(MOMENTS));
        h = Fake::new();
        h.view["markets"] = json!([{ "symbol": "SOL/USDT", "trades": 30 }, { "symbol": "BTC/USDT", "trades": 10 }]);
        let (code, _, m, _) = h.run("fill t.csv");
        assert!(code == 2 && m == "t.csv holds 2 markets, one at a time: SOL/USDT, 30 trades; BTC/USDT, 10 trades. Say which: --market SOL/USDT", "{m}");
        h.run("fill t.csv --market BTC --yes");
        assert!(h.said.borrow().iter().any(|s| s == r#"bring.set {"id":"a1","market":1}"#) && !h.said.borrow().iter().any(|s| s.contains("\"okx\":\"")), "{:?}", h.said.borrow());
        h.view["zoned"] = json!(true);
        assert!(h.run("fill t.csv --market BTC --zone +7").2.contains("names its time zone"));
    }
}
