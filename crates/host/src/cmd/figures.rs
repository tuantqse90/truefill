//! What eleven indicators read of other venues: which market of Binance and of Hyperliquid a market's coin is, the job that
//! brings their figures after the candles, and the one sentence that says why there are none. The tile, the sheet, the alert
//! and the bot all say that sentence. The asking itself is `truefill_data::figures`.
//!
//! The candles never wait for them: the job starts once a download has ended, takes one market at a time in the line of the
//! venue it asks, and a refusal is only remembered.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Map, Value};
use truefill_core::ind::{needs, registry, thirty_days, Ind, NOT_LIVE};
use truefill_core::Data;
use truefill_data::figures::{figures, Giver, Source, Twin, Venues};
use truefill_data::{Asked, NoFigures};

use crate::ctx::{now_ms, Host, Key};
use crate::jobs::Run;

/// A market that is brought up to date on its own (its chart is open, an alert watches it) is asked about this often at most.
const AGAIN_MS: i64 = 240_000;

/// Whether the nine indicators that read figures of Binance may ask for them. `false` = it is never asked, each of the nine says so in
/// a sentence, and the two that read Hyperliquid work on. Figures already on this computer stay.
const ASKS_BINANCE: bool = true;
/// What [`ASKS_BINANCE`] says, by data folder, so that a test has both.
struct Asks(AtomicBool);
impl Default for Asks { fn default() -> Asks { Asks(AtomicBool::new(ASKS_BINANCE)) } }
fn asks(h: &Host, venue: &str) -> bool { venue != "binance" || h.state::<Asks>().0.load(Ordering::Relaxed) }

#[derive(Default)]
struct Line(Mutex<Queue>);
#[derive(Default)]
struct Queue { waiting: VecDeque<Key>, at: Option<Key>, on: bool }

/// Whatever ends the job, the next market that asks starts another one.
struct Over { line: Arc<Line>, said: bool }
impl Drop for Over {
    fn drop(&mut self) { if !self.said { let mut q = lock(&self.line); (q.at, q.on) = (None, false); } }
}
fn lock(l: &Line) -> std::sync::MutexGuard<'_, Queue> { l.0.lock().unwrap_or_else(|e| e.into_inner()) }

/// These markets have new candles: bring their figures too. `asked`: the person downloaded them just now.
pub fn after(h: &Arc<Host>, keys: Vec<Key>, asked: bool) { from(h, keys, asked, Arc::new(Venues)) }

fn from(h: &Arc<Host>, keys: Vec<Key>, asked: bool, src: Arc<dyn Source + Send + Sync>) {
    let line = h.state::<Line>();
    {
        let mut q = lock(&line);
        for k in keys {
            if k.venue == super::import::VENUE || q.waiting.contains(&k) { continue; }
            // one that refused is asked again whenever there is a reason to
            let lately = h.store.asked(&k.venue, &k.symbol, &k.tf).is_some_and(|a| now_ms() - a.t < AGAIN_MS && !a.none.values().any(|w| matches!(w, NoFigures::Refused(_))));
            if asked || !lately { q.waiting.push_back(k); }
        }
        if q.on || q.waiting.is_empty() { return; }
        q.on = true;
    }
    h.jobs.start(h, "figures", Value::Null, move |h, run| {
        let mut over = Over { line, said: false };
        let mut n = 0;
        loop {
            let k = { let mut q = lock(&over.line); q.at = q.waiting.pop_front(); if q.at.is_none() { q.on = false; } q.at.clone() };
            let Some(k) = k else { over.said = true; break };
            if run.cancelled() { lock(&over.line).waiting.clear(); break; }
            one(h, run, &k, src.as_ref());
            n += 1;
            h.emit("data", json!({ "market": k, "state": "figures" }));
        }
        Ok(json!({ "markets": n }))
    });
}

/// Both venues for one market. Each is asked in its own line, so a download on it is never one of two at a time.
fn one(h: &Arc<Host>, run: &Run, k: &Key, src: &dyn Source) {
    for venue in ["binance", "hyperliquid"] {
        // Hyperliquid's own market has no second venue to be laid beside
        if venue == "hyperliquid" && k.venue == venue { continue; }
        if !asks(h, venue) { continue; }
        let turn = super::market::turn(h, venue);
        if !turn.wait(|| run.cancelled(), |_| {}) { return; }
        let giver = Giver { venue, twin: twin(h, k, venue) };
        let mut say = |done: usize, total: usize| run.progress(json!({ "market": k, "venue": venue, "done": done, "total": total }));
        // the one error is a disk that takes nothing more: the next download says so
        if figures(&h.store, src, (&k.venue, &k.symbol, &k.tf), &[giver], &mut say, &run.cancel).is_err() || run.cancelled() { return; }
    }
}

/// The coin behind a market, and how many of it one of the market is: PEPE and 1000 for `1000PEPEUSDT` and `kPEPE`.
fn measure(k: &Key) -> (&str, f64) {
    let coin = super::tell::coin(&k.symbol);
    let many = match k.symbol.split(coin).next() { Some("1000000") => 1e6, Some("1000" | "k") => 1e3, _ => 1.0 };
    // Kuru trades wrapped coins and stock tokens; the price decides afterwards whether it is the same thing
    let coin = match (k.venue.as_str(), coin) {
        ("kuru", "WETH") => "ETH",
        ("kuru", "cbBTC") => "BTC",
        ("kuru", "XAUt0") => "XAUT",
        ("kuru", s) => s.strip_suffix('x').filter(|r| r.len() > 1 && r.bytes().all(|b| b.is_ascii_uppercase())).unwrap_or(s),
        (_, s) => s,
    };
    (coin, many)
}

fn twin(h: &Arc<Host>, k: &Key, venue: &str) -> Result<Twin, NoFigures> {
    if k.venue == venue { return Ok(Twin { symbol: k.symbol.clone(), scale: 1.0 }); }
    let known = super::brought::markets_of(h, venue).map_err(|f| NoFigures::Refused(f.message))?;
    named(k, venue, &known).ok_or(NoFigures::NoMarket)
}

/// The market of the coin among a venue's own, which sells small ones by the thousand under a longer name.
fn named(k: &Key, venue: &str, known: &[String]) -> Option<Twin> {
    let (coin, many) = measure(k);
    let names: Vec<(String, f64)> = if venue == "binance" {
        [("", 1.0), ("1000", 1e3), ("1000000", 1e6), ("1M", 1e6)].iter().map(|(lead, n)| (format!("{lead}{coin}USDT"), *n)).collect()
    } else {
        vec![(coin.to_string(), 1.0), (format!("k{coin}"), 1e3)]
    };
    names.into_iter().find(|(s, _)| known.contains(s)).map(|(symbol, each)| Twin { symbol, scale: many / each })
}

// ---- in words

fn known(d: &Data, x: &Ind) -> Option<usize> { d.x.get(needs(x.id)?)?.iter().position(|q| !q.is_nan()) }

/// Why the indicators of one market have no figure, looked up once for all of them.
pub struct Why<'a> { k: &'a Key, d: &'a Data, tf: String, coming: bool, asked: Option<Asked>, off: bool }

impl<'a> Why<'a> {
    pub fn of(h: &Host, k: &'a Key, d: &'a Data) -> Why<'a> {
        // a longer timeframe that has no file of its own is built from a shorter one, figures and all
        let tf = h.store.read_from(&k.venue, &k.symbol, &k.tf).unwrap_or(k.tf.as_str()).to_string();
        let here = Key { tf: tf.clone(), ..k.clone() };
        let coming = { let l = h.state::<Line>(); let q = lock(&l); q.at.as_ref() == Some(&here) || q.waiting.contains(&here) };
        Why { k, d, coming: coming || super::market::arriving(h, &here).is_some(), asked: h.store.asked(&k.venue, &k.symbol, &tf), tf, off: !asks(h, "binance") }
    }

    /// Why this one has none, in a sentence. `None`: it has some, or it reads none but the market's own.
    pub fn none(&self, x: &Ind) -> Option<String> {
        needs(x.id)?;
        if known(self.d, x).is_some() { return None; }
        let (k, name, coin) = (self.k, x.o.src, measure(self.k).0);
        let giver = if name == "Hyperliquid" { "hyperliquid" } else { "binance" };
        if k.venue == super::import::VENUE { return Some("A market from a file has none.".into()); }
        if giver == "hyperliquid" && k.venue == giver { return Some("This market is on Hyperliquid itself, so there is no gap to show.".into()); }
        if giver == "binance" && self.off { return Some(format!("{name}'s figures are not available in this version.")); }
        if self.tf == "1m" && thirty_days(x.id) { return Some(format!("{name} has it every 5 minutes, not every minute.")); }
        if self.coming { return Some("The figures are on their way.".into()); }
        let Some(asked) = &self.asked else { return Some("No figures yet. Bring this market up to date on Data.".into()) };
        Some(match asked.none.get(giver) {
            Some(NoFigures::NoMarket) => format!("{name} has no perpetual of {coin}."),
            Some(NoFigures::OtherCoin) => format!("{coin} trades at another price on {name}: it is another coin."),
            Some(NoFigures::Refused(why)) => format!("{name} did not give them. {why}"),
            None if thirty_days(x.id) => format!("{name} keeps the last 30 days of it, and these bars are older."),
            None => format!("{name} has none for these bars."),
        })
    }
}

/// What the sheet says beside the name: whose figures they are and how far back they go.
pub fn whose(d: &Data, x: &Ind) -> Option<String> {
    let (first, name) = (known(d, x)?, x.o.src);
    if thirty_days(x.id) { return Some(format!("{name} keeps the last 30 days")); }
    let c = super::test::civil(d.t[first]);
    Some(if first == 0 { format!("Data from {name}") } else { format!("Data from {name} since {} {} {}", c.2, super::market::MON[(c.1 - 1) as usize], c.0) })
}

/// Why "Tell me when" is not there for it.
pub fn no_alert(x: &Ind) -> Option<String> { needs(x.id).map(|_| format!("No alert for this one: it {NOT_LIVE}.")) }

/// What a dataset says of itself to the bot that opens it: the market, and by call why a figure is not in it.
pub fn meta(h: &Host, k: &Key, d: &Data) -> Value {
    let why = Why::of(h, k, d);
    let none: Map<String, Value> = registry().list.iter().filter_map(|x| why.none(x).map(|w| (x.py.to_string(), json!(w)))).collect();
    json!({ "venue": k.venue, "symbol": k.symbol, "tf": k.tf, "none": none })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use truefill_core::dataset;
    use truefill_data::figures::{Page, What};
    use truefill_data::{self as data, Bar, Error, Market};

    const HOUR: i64 = 3_600_000;

    fn host(name: &str) -> Arc<Host> {
        let root = std::env::temp_dir().join(format!("tf-figures-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        Host::open(crate::ctx::Config { root, python: "python3".into(), pythonpath: None }).unwrap()
    }
    fn key(venue: &str, symbol: &str, tf: &str) -> Key { Key { venue: venue.into(), symbol: symbol.into(), tf: tf.into() } }
    fn price(t: i64) -> f64 { 50.0 + (t / HOUR % 23) as f64 / 10.0 }
    /// Three hundred bars of a market up to the one that is forming now.
    fn fill(h: &Host, k: &Key) {
        let step = data::step_ms(&k.tf).unwrap();
        let bars: Vec<Bar> = (now_ms() / step - 299..=now_ms() / step).map(|i| i * step).map(|t| Bar { t, o: price(t), h: price(t) + 0.1, l: price(t) - 0.1, c: price(t), v: 5.0 }).collect();
        h.store.merge(&k.venue, &k.symbol, &k.tf, &bars).unwrap();
    }
    /// The venue's list as it is kept on this Mac: read from here, so nothing is asked of anybody.
    fn lists(h: &Host, venue: &str, symbols: &[&str]) {
        let of = |s: &&str| Market { venue: venue.into(), symbol: s.to_string(), name: s.to_string(), price: 50.0, change_24h: 0.0, volume_24h: 1e6, funding: 0.0, open_interest: 1e6, taker_fee: 0.0005, price_decimals: 2, size_decimals: 2, stock: None };
        h.store.save_markets(venue, &symbols.iter().map(of).collect::<Vec<_>>());
    }

    /// Both venues, with a price of their own: `by` times the market's.
    struct Fake { by: f64, refuse: bool }
    impl Source for Fake {
        fn page(&self, what: What, _: &str, tf: &str, from: i64, to: i64) -> Result<Page, Error> {
            if self.refuse { return Err(Error::Http { status: 451, url_path: "/fapi/v1/klines".into() }); }
            let step = data::step_ms(tf).unwrap();
            let bars: Vec<i64> = ((from + step - 1) / step..=to / step).map(|i| i * step).collect();
            let all = |x: f64| -> Vec<(i64, f64)> { bars.iter().map(|t| (*t, x)).collect() };
            let closes: Vec<(i64, f64)> = bars.iter().map(|t| (*t, price(*t) * self.by)).collect();
            Ok(match what {
                What::Takers => Page { series: vec![("buy", all(3.0)), ("sell", all(2.0))], closes },
                What::Closes => Page { series: vec![("c2", closes.clone())], closes },
                What::Payments => Page { series: vec![("f2", all(0.001))], closes: vec![] },
                What::Premium => Page { series: vec![("pr", all(-0.05))], closes: vec![] },
                What::Interest => Page { series: vec![("oi", all(1e6))], closes: vec![] },
                What::Accounts => Page { series: vec![("ls", all(70.0))], closes: vec![] },
                What::Top => Page { series: vec![("top", all(60.0))], closes: vec![] },
            })
        }
    }
    /// Bring the figures of a market with a stand-in for the two venues, and wait for the job to end.
    fn bring(h: &Arc<Host>, k: &Key, by: f64, refuse: bool) {
        from(h, vec![k.clone()], true, Arc::new(Fake { by, refuse }));
        for _ in 0..2_000 { if !lock(&h.state::<Line>()).on { return; } std::thread::sleep(Duration::from_millis(5)); }
        panic!("the job did not end");
    }
    fn tile(h: &Arc<Host>, k: &Key, id: &str) -> Value { super::super::ind::call(h, "many", &json!({ "market": k, "list": [{ "id": id }] })).unwrap()[0].clone() }
    fn said(h: &Arc<Host>, k: &Key, id: &str) -> String { tile(h, k, id)["none"].as_str().unwrap_or_default().to_string() }
    fn done(h: &Arc<Host>) { let _ = std::fs::remove_dir_all(&h.cfg.root); }

    #[test]
    fn a_coin_is_found_under_the_name_each_venue_gives_it() {
        let known = |l: &[&str]| -> Vec<String> { l.iter().map(|s| s.to_string()).collect() };
        let (binance, second) = (known(&["SOLUSDT", "1000PEPEUSDT", "BTCUSDT", "ETHUSDT", "TSLAUSDT", "1MBABYDOGEUSDT"]), known(&["SOL", "kPEPE", "BTC", "ETH"]));
        let on = |venue: &str, symbol: &str, there: &str| named(&key(venue, symbol, "1h"), there, if there == "binance" { &binance } else { &second }).map(|t| (t.symbol, t.scale));
        assert_eq!(on("okx", "SOL-USDT-SWAP", "binance"), Some(("SOLUSDT".into(), 1.0)));
        assert_eq!(on("lighter", "SOL", "hyperliquid"), Some(("SOL".into(), 1.0)));
        // by the thousand on one side only: one of the market is `scale` of the other's
        assert_eq!(on("okx", "PEPE-USDT-SWAP", "binance"), Some(("1000PEPEUSDT".into(), 0.001)));
        assert_eq!(on("hyperliquid", "kPEPE", "binance"), Some(("1000PEPEUSDT".into(), 1.0)));
        assert_eq!(on("binance", "1000PEPEUSDT", "hyperliquid"), Some(("kPEPE".into(), 1.0)));
        assert_eq!(on("okx", "BABYDOGE-USDT-SWAP", "binance"), Some(("1MBABYDOGEUSDT".into(), 1e-6)));
        // wrapped coins and stock tokens of Kuru
        assert_eq!(on("kuru", "WETH", "binance"), Some(("ETHUSDT".into(), 1.0)));
        assert_eq!(on("kuru", "cbBTC", "hyperliquid"), Some(("BTC".into(), 1.0)));
        assert_eq!(on("kuru", "TSLAx", "binance"), Some(("TSLAUSDT".into(), 1.0)));
        assert_eq!((on("lighter", "WETH", "binance"), on("kuru", "MON", "binance")), (None, None));
    }

    #[test]
    fn every_reason_is_said_and_goes_when_the_figures_come() {
        let (h, k) = (host("words"), key("okx", "SOL-USDT-SWAP", "1h"));
        fill(&h, &k);
        assert_eq!(said(&h, &k, "oi"), "No figures yet. Bring this market up to date on Data.");
        assert!(tile(&h, &k, "rsi")["none"].is_null() && tile(&h, &k, "rsi")["whose"].is_null(), "one that reads candles says nothing of it");
        // the bot that opens the dataset is told the same, by the name of the call
        let meta = |h: &Arc<Host>| dataset::from_bytes(&std::fs::read(h.dataset(&k).unwrap()).unwrap()).unwrap().1;
        assert_eq!(meta(&h)["none"]["open_interest"], "No figures yet. Bring this market up to date on Data.");
        assert_eq!(meta(&h)["none"].as_object().unwrap().len(), 11);

        lists(&h, "binance", &["BTCUSDT"]);
        lists(&h, "hyperliquid", &["SOL"]);
        bring(&h, &k, 1.4, false);
        assert_eq!((said(&h, &k, "oi").as_str(), said(&h, &k, "vgap").as_str()), ("Binance has no perpetual of SOL.", "SOL trades at another price on Hyperliquid: it is another coin."));
        lists(&h, "binance", &["SOLUSDT"]);
        bring(&h, &k, 1.0, true);
        assert_eq!(said(&h, &k, "taker"), "Binance did not give them. The venue does not serve this region (it answered 451 to /fapi/v1/klines).");

        bring(&h, &k, 1.0, false);
        for id in ["oi", "oic", "oip", "ls", "top", "taker", "delta", "cvd", "prem", "fgap", "vgap"] { assert_eq!(said(&h, &k, id), "", "{id}"); }
        assert_eq!((tile(&h, &k, "ls")["whose"].as_str(), tile(&h, &k, "prem")["whose"].as_str(), tile(&h, &k, "vgap")["whose"].as_str()),
            (Some("Binance keeps the last 30 days"), Some("Data from Binance"), Some("Data from Hyperliquid")));
        assert_eq!(meta(&h)["none"], json!({}), "written again: a bot reads them now");
        assert!(h.data(&k).unwrap().x["oi"].iter().filter(|x| !x.is_nan()).count() >= 298);
        // four hours of it are built from the hours, with the same figures
        assert_eq!(said(&h, &key("okx", "SOL-USDT-SWAP", "4h"), "oi"), "");
        done(&h);
    }

    /// Without Binance the nine say so, the two that read Hyperliquid work on, and nobody asks Binance anything.
    #[test]
    fn without_binance_the_others_work_on() {
        struct Never;
        impl Source for Never {
            fn page(&self, what: What, a: &str, tf: &str, from: i64, to: i64) -> Result<Page, Error> {
                assert!(matches!(what, What::Closes | What::Payments), "{what:?} is asked of Binance");
                Fake { by: 1.0, refuse: false }.page(what, a, tf, from, to)
            }
        }
        let (h, k) = (host("off"), key("okx", "SOL-USDT-SWAP", "1h"));
        fill(&h, &k);
        // Binance's list is not even here: looking for it would go out
        lists(&h, "hyperliquid", &["SOL"]);
        h.state::<Asks>().0.store(false, Ordering::Relaxed);
        from(&h, vec![k.clone()], true, Arc::new(Never));
        for _ in 0..2_000 { if !lock(&h.state::<Line>()).on { break; } std::thread::sleep(Duration::from_millis(5)); }
        assert!(!lock(&h.state::<Line>()).on, "the job did not end");
        for id in ["oi", "oic", "oip", "ls", "top", "taker", "delta", "cvd", "prem"] { assert_eq!(said(&h, &k, id), "Binance's figures are not available in this version.", "{id}"); }
        for id in ["fgap", "vgap"] { assert_eq!(said(&h, &k, id), "", "{id}"); }
        done(&h);
    }

    #[test]
    fn what_no_venue_can_give_is_said_without_asking() {
        let h = host("never");
        let (own, minute) = (key("hyperliquid", "SOL", "1h"), key("okx", "SOL-USDT-SWAP", "1m"));
        fill(&h, &own);
        fill(&h, &minute);
        assert_eq!(said(&h, &own, "vgap"), "This market is on Hyperliquid itself, so there is no gap to show.");
        assert_eq!(said(&h, &minute, "ls"), "Binance has it every 5 minutes, not every minute.");
        assert_eq!(said(&h, &minute, "taker"), "No figures yet. Bring this market up to date on Data.");
        done(&h);
    }

    #[test]
    fn no_alert_waits_for_a_figure_that_comes_later() {
        let (h, k) = (host("alert"), key("okx", "SOL-USDT-SWAP", "1h"));
        fill(&h, &k);
        lists(&h, "binance", &["SOLUSDT"]);
        lists(&h, "hyperliquid", &["SOL"]);
        bring(&h, &k, 1.0, false);
        let sheet = super::super::ind::call(&h, "run", &json!({ "market": k, "id": "prem", "cross": {} })).unwrap();
        assert_eq!((sheet["cross"]["can_tell"].as_bool(), sheet["cross"]["no_alert"].as_str()), (Some(false), Some("No alert for this one: it reads figures that come when the market is updated, not with every bar.")));
        let e = super::super::ind::call(&h, "alert", &json!({ "market": k, "id": "prem", "on": true })).unwrap_err();
        assert!(e.message.starts_with("No alert for this one"), "{}", e.message);
        let sheet = super::super::ind::call(&h, "run", &json!({ "market": k, "id": "rsi", "cross": {} })).unwrap();
        assert_eq!((sheet["cross"]["can_tell"].as_bool(), sheet["cross"]["no_alert"].is_null()), (Some(true), true));
        done(&h);
    }

    /// Chart, alerts and Data all ask for the same market: one look every few minutes is enough, and nothing is asked twice.
    #[test]
    fn a_market_asked_a_moment_ago_is_left_alone() {
        let (h, k) = (host("again"), key("okx", "SOL-USDT-SWAP", "1h"));
        fill(&h, &k);
        lists(&h, "binance", &["SOLUSDT"]);
        lists(&h, "hyperliquid", &["SOL"]);
        bring(&h, &k, 1.0, false);
        let first = h.store.asked("okx", "SOL-USDT-SWAP", "1h").unwrap().t;
        let line = h.state::<Line>();
        from(&h, vec![k.clone()], false, Arc::new(Fake { by: 1.0, refuse: false }));
        assert!(!lock(&line).on && lock(&line).waiting.is_empty(), "no job was started");
        assert_eq!(h.store.asked("okx", "SOL-USDT-SWAP", "1h").unwrap().t, first);
        // a market from a file is never asked about
        from(&h, vec![key("file", "MINE", "1h")], true, Arc::new(Fake { by: 1.0, refuse: false }));
        assert!(!lock(&line).on);
        done(&h);
    }
}
