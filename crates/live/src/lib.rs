//! The live order book and trades of one market, over the venue's public WebSocket, and recordings of them.
//!
//! A [`Feed`] is one connection on its own thread. It keeps the book as the venue last described it and the latest
//! trades, connects again when the line drops, and, while a recording is on, writes every event to a file that
//! true fill replays later ([`read`]). Nothing here needs an account or a key: these are the venues' public
//! market data streams, and nothing about the user is sent. A venue without a stream (Kuru, whose book is on the
//! chain) is followed by a [`Follow`] the caller hands in: the same book, trades, states and recordings.
//!
//! A [`Tap`] hands every event the feed takes in to a reader in another thread (paper market making), the same
//! events a recording would get, from the whole book on.

mod tapefile;

use std::collections::VecDeque;
use std::io;
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::{json, Value};
use truefill_core::tape::{Book, Event};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Connector, Message, WebSocket};

pub use tapefile::{info, read, Reader, Recorded, Writer};

/// What to listen to. Lighter names a market by number, Hyperliquid by coin (`SOL`), Binance by symbol (`SOLUSDT`),
/// OKX by instrument (`SOL-USDT-SWAP`), Kuru by its symbol (`MON`). OKX counts sizes in contracts: `contract` is the
/// coins in one. Kuru has no stream: start it with [`Feed::follow`].
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Sub {
    Lighter { market_id: u64 },
    Hyperliquid { coin: String },
    Binance { symbol: String },
    Okx { inst: String, contract: f64 },
    Kuru { symbol: String },
}

/// What follows a market that has no WebSocket (Kuru: its chain's logs, `truefill_data::Kuru::follow`): it hands
/// over the events of each read, an empty list when nothing happened, and runs until it fails or the flag is set.
pub type Follow = Box<dyn FnMut(&mut dyn FnMut(Vec<Event>), &AtomicBool) -> Result<(), String> + Send>;

/// How the line is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Not connected yet, or connecting again.
    Connecting,
    /// Messages are arriving.
    Live,
    /// Connected, but nothing has arrived for a while.
    Quiet,
    /// The venue can not be reached. The feed keeps trying.
    Offline,
    /// Stopped for good.
    Stopped,
}

/// A public trade: `side` 1 when the taker bought, -1 when the taker sold.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Tick {
    pub t: i64,
    pub price: f64,
    pub size: f64,
    pub side: i8,
}

/// The market as the feed has it now.
#[derive(Clone, Debug, Serialize)]
pub struct Snapshot {
    pub state: State,
    /// Why it is offline, when it is.
    pub why: Option<String>,
    /// The venue's time of the last event, and when (this Mac's clock) the last message arrived.
    pub t: i64,
    pub heard: i64,
    /// Best levels: bids from the highest price down, asks from the lowest up; (price, size in coins).
    pub bids: Vec<(f64, f64)>,
    pub asks: Vec<(f64, f64)>,
    pub mid: Option<f64>,
    /// The spread in price units.
    pub spread: Option<f64>,
    /// The latest trades, newest first.
    pub trades: Vec<Tick>,
    /// Events since the feed started.
    pub events: u64,
    /// The recording that is on, if one is.
    pub recording: Option<Recorded>,
}

struct Inner {
    book: Book,
    whole: bool,
    trades: VecDeque<Tick>,
    state: State,
    why: Option<String>,
    events: u64,
    writer: Option<Writer>,
    /// When a recording ended because it could not be written, and why. Gone once one is written again.
    lost: Option<(i64, String)>,
    taps: Vec<Weak<Tap>>,
}

impl Inner {
    /// A write that failed ends the recording: part of a block may be in the file, and nothing can follow that.
    fn wrote(&mut self, r: io::Result<()>) {
        if let Err(e) = r { self.writer = None; self.lost = Some((now(), unwritten(&e))); }
    }
}

/// Why a recording could not be written, as a sentence.
pub fn unwritten(e: &io::Error) -> String {
    if e.kind() == io::ErrorKind::StorageFull { "The disk is full.".into() } else { format!("The recording could not be written: {e}.") }
}

/// The most events a [`Tap`] holds for its reader; past this they are dropped and the reader is told.
const TAP_MOST: usize = 1_000_000;

/// Every event a feed takes in from the first whole book on, in order, for a reader that takes them now and then.
/// Drop it to stop. A reader too slow for the feed loses events: the tap starts again from the whole book and says
/// so ([`Tap::take`]).
#[derive(Default)]
pub struct Tap {
    q: Mutex<(Vec<Event>, bool)>,
}

impl Tap {
    /// The events since the last take, and whether some were lost before them (the first of them is then the
    /// whole book).
    pub fn take(&self) -> (Vec<Event>, bool) {
        let mut g = self.q.lock().unwrap_or_else(|e| e.into_inner());
        let lost = std::mem::take(&mut g.1);
        (std::mem::take(&mut g.0), lost)
    }

    fn give(&self, e: &Event, book: &Book) {
        let mut g = self.q.lock().unwrap_or_else(|e| e.into_inner());
        if g.0.len() >= TAP_MOST {
            g.0.clear();
            g.1 = true;
            g.0.push(Event::Book { t: book.t, bids: book.bids(usize::MAX), asks: book.asks(usize::MAX) });
            return;
        }
        g.0.push(e.clone());
    }
}

/// One market's live stream. Dropping every handle does not stop it: call [`Feed::stop`].
pub struct Feed {
    pub sub: Sub,
    inner: Mutex<Inner>,
    stop: AtomicBool,
    heard: AtomicI64,
    asked: AtomicI64,
}

fn now() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0) }

fn tls() -> Arc<rustls::ClientConfig> {
    static CFG: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    CFG.get_or_init(|| {
        let mut roots = rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        // the `ring` provider on purpose: the other one is a large C build (see the data crate)
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let cfg = rustls::ClientConfig::builder_with_provider(Arc::new(provider)).with_safe_default_protocol_versions().expect("the provider supports TLS 1.2 and 1.3")
            .with_root_certificates(roots).with_no_client_auth();
        Arc::new(cfg)
    }).clone()
}

type Sock = WebSocket<MaybeTlsStream<TcpStream>>;

/// Lighter closes a line it has heard nothing on for two minutes, and it sends no ping of its own (seen 31 Dec 2026: closed after 119.8 s;
/// up to 0.1.7 every recording lost a second every two minutes that way). A frame of this kind is not counted as a message.
const LIGHTER_PING_MS: i64 = 15_000;
/// A line on which nothing came for this long is given up. The answer to a ping counts, so a ping has to go out well before.
const QUIET_MS: i64 = 30_000;
const _: () = assert!(LIGHTER_PING_MS * 2 <= QUIET_MS);

impl Sub {
    fn host(&self) -> &'static str {
        match self { Sub::Kuru { .. } => "rpc.monad.xyz", Sub::Lighter { .. } => "mainnet.zklighter.elliot.ai", Sub::Hyperliquid { .. } => "api.hyperliquid.xyz", Sub::Binance { .. } => "fstream.binance.com", Sub::Okx { .. } => "ws.okx.com" }
    }
    fn url(&self) -> String {
        match self {
            Sub::Lighter { .. } => "wss://mainnet.zklighter.elliot.ai/stream".into(),
            Sub::Hyperliquid { .. } => "wss://api.hyperliquid.xyz/ws".into(),
            // the 20 best levels as a whole book every 100 ms, and trades
            Sub::Binance { symbol } => { let s = symbol.to_lowercase(); format!("wss://fstream.binance.com/stream?streams={s}@depth20@100ms/{s}@trade") }
            Sub::Okx { .. } => "wss://ws.okx.com/ws/v5/public".into(),
            Sub::Kuru { .. } => "https://rpc.monad.xyz".into(),
        }
    }
    /// What to send once connected.
    fn hello(&self) -> Vec<String> {
        match self {
            Sub::Lighter { market_id } => vec![json!({ "type": "subscribe", "channel": format!("order_book/{market_id}") }).to_string(), json!({ "type": "subscribe", "channel": format!("trade/{market_id}") }).to_string()],
            // The plain book is 20 levels a side about every 18 s; the `fast` one is 5 levels about every 0.5 s
            // (measured Dec 2026). Both are taken: the deep one as the whole book, the fast one laid over its top
            // ([`over_top`]), so the touch is fresh and the depth is still there.
            Sub::Hyperliquid { coin } => vec![
                json!({ "method": "subscribe", "subscription": { "type": "l2Book", "coin": coin } }).to_string(),
                json!({ "method": "subscribe", "subscription": { "type": "l2Book", "coin": coin, "fast": true } }).to_string(),
                json!({ "method": "subscribe", "subscription": { "type": "trades", "coin": coin } }).to_string(),
            ],
            Sub::Binance { .. } | Sub::Kuru { .. } => Vec::new(),
            // the 400 best levels a side, whole once and then as changes every 100 ms, and trades
            Sub::Okx { inst, .. } => vec![json!({ "op": "subscribe", "args": [{ "channel": "books", "instId": inst }, { "channel": "trades", "instId": inst }] }).to_string()],
        }
    }
    /// One message as events. `Err` asks for a new connection (the venue said the book can not be trusted).
    fn events(&self, msg: &Value, seq: &mut Option<u64>) -> Result<Vec<Event>, &'static str> {
        match self {
            Sub::Lighter { market_id } => {
                // each book message carries the number of the one before it: a hole means a message was lost
                if let Some((begin, end)) = truefill_fill::venue::lighter_seq(msg) {
                    let kind = msg["type"].as_str().unwrap_or("");
                    if kind == "update/order_book" { if let Some(last) = *seq { if begin != last { return Err("a book message was missed"); } } }
                    *seq = Some(end);
                }
                Ok(truefill_fill::venue::lighter(msg, *market_id))
            }
            Sub::Hyperliquid { coin } => Ok(truefill_fill::venue::hyperliquid(msg, coin)),
            Sub::Binance { symbol } => Ok(binance(msg, symbol)),
            Sub::Okx { inst, contract } => okx(msg, inst, *contract, seq),
            Sub::Kuru { .. } => Ok(Vec::new()),
        }
    }
}

/// Hyperliquid's fast book shows this many levels a side.
const HL_FAST: usize = 5;

/// A short book (the best few levels a side) laid over the top of the book held: the changes that make the held
/// book agree with it over the prices it covers, and leave deeper levels as they were. A side shorter than
/// `HL_FAST` is that whole side (the venue would have shown more if there were more).
fn over_top(book: &Book, t: i64, bids: &[(f64, f64)], asks: &[(f64, f64)]) -> Vec<Event> {
    let mut out = Vec::new();
    let mut lay = |side: i8, new: &[(f64, f64)], old: Vec<(f64, f64)>| {
        // the far edge of what the short book covers: its last price, or everything when it shows the whole side
        let edge = if new.len() >= HL_FAST { new.last().map(|x| x.0) } else { None };
        let covered = |p: f64| match edge { None => true, Some(e) => if side > 0 { p >= e } else { p <= e } };
        for &(p, _) in old.iter().filter(|x| covered(x.0)) {
            if !new.iter().any(|n| n.0 == p) { out.push(Event::Level { t, side, price: p, size: 0.0 }); }
        }
        for &(p, s) in new {
            if !old.iter().any(|o| o.0 == p && o.1 == s) { out.push(Event::Level { t, side, price: p, size: s }); }
        }
    };
    // asks first, as the venues list them
    lay(-1, asks, book.asks(usize::MAX));
    lay(1, bids, book.bids(usize::MAX));
    out
}

/// How long a recording may say nothing while the venue goes on sending the same book.
const STILL_MS: i64 = 1_000;

/// The events of a short book over the one held. A book that changed nothing is news too: after a second of it the
/// best price is written once more, as it is. So a quiet market is no hole in a recording, and a cut line, which
/// sends no book at all, still is one.
fn short_book(book: &Book, t: i64, bids: &[(f64, f64)], asks: &[(f64, f64)]) -> Vec<Event> {
    let mut out = over_top(book, t, bids, asks);
    if out.is_empty() && t - book.t >= STILL_MS {
        let best = book.bid().map(|x| (1, x)).or_else(|| book.ask().map(|x| (-1, x)));
        out.extend(best.map(|(side, (price, size))| Event::Level { t, side, price, size }));
    }
    out
}

fn num(v: &Value) -> Option<f64> {
    match v { Value::String(s) => s.parse().ok(), Value::Number(n) => n.as_f64(), _ => None }.filter(|x: &f64| x.is_finite())
}

/// Binance futures combined stream: `<symbol>@depth20@100ms` is the 20 best levels as a whole book, `<symbol>@trade`
/// is trades (`m` true = the buyer was the maker, so the taker sold). The `@aggTrade` stream of the futures
/// endpoint delivered nothing when this was written (Dec 2026), so `@trade` it is.
pub fn binance(msg: &Value, symbol: &str) -> Vec<Event> {
    let d = if msg["data"].is_object() { &msg["data"] } else { msg };
    if !d["s"].as_str().is_some_and(|s| s.eq_ignore_ascii_case(symbol)) { return Vec::new(); }
    let t = d["T"].as_i64().or_else(|| d["E"].as_i64()).unwrap_or(0);
    match d["e"].as_str() {
        Some("depthUpdate") => {
            let side = |k: &str| -> Vec<(f64, f64)> { d[k].as_array().into_iter().flatten().filter_map(|x| Some((num(x.get(0)?)?, num(x.get(1)?)?))).filter(|x| x.0 > 0.0 && x.1 > 0.0).collect() };
            let (mut bids, mut asks) = (side("b"), side("a"));
            bids.sort_by(|a, b| b.0.total_cmp(&a.0));
            asks.sort_by(|a, b| a.0.total_cmp(&b.0));
            vec![Event::Book { t, bids, asks }]
        }
        // `X` says what kind of trade it was: `MARKET` is an ordinary fill against the book, `RPI` one with an order the book
        // does not show; the rest (the insurance fund, forced closings) are no trades of the public's
        Some("trade") | Some("aggTrade") if d["X"].as_str().is_none_or(|x| x == "MARKET" || x == "RPI") => match (num(&d["p"]), num(&d["q"])) {
            (Some(price), Some(size)) if price > 0.0 && size > 0.0 => vec![Event::Trade { t, price, size, side: if d["m"].as_bool() == Some(true) { -1 } else { 1 }, hidden: d["X"] == "RPI" }],
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// OKX's public stream (measured Dec 2026). `books` is the 400 best levels a side: whole in the first message
/// (`action: snapshot`), then the levels that changed every 100 ms, a size of 0 meaning the level is gone. Each
/// message names the number of the one before it (`prevSeqId`), so a lost message shows: `Err` asks for a new
/// connection. `trades` is public trades, `side` the taker's. Sizes are in contracts and are multiplied by
/// `contract`, the coins in one.
pub fn okx(msg: &Value, inst: &str, contract: f64, seq: &mut Option<u64>) -> Result<Vec<Event>, &'static str> {
    if msg["arg"]["instId"].as_str() != Some(inst) { return Ok(Vec::new()); }
    // the answer to the subscription has no data
    let Some(rows) = msg["data"].as_array() else { return Ok(Vec::new()) };
    let time = |d: &Value| d["ts"].as_str().and_then(|s| s.parse::<i64>().ok()).or_else(|| d["ts"].as_i64()).unwrap_or(0);
    let mut out = Vec::new();
    match msg["arg"]["channel"].as_str() {
        Some("books") => for d in rows {
            let t = time(d);
            let side = |k: &str| -> Vec<(f64, f64)> { d[k].as_array().into_iter().flatten().filter_map(|x| Some((num(x.get(0)?)?, num(x.get(1)?)? * contract))).filter(|x| x.0 > 0.0 && x.1 >= 0.0).collect() };
            if msg["action"].as_str() == Some("snapshot") {
                let (mut bids, mut asks) = (side("bids"), side("asks"));
                bids.retain(|x| x.1 > 0.0);
                asks.retain(|x| x.1 > 0.0);
                bids.sort_by(|a, b| b.0.total_cmp(&a.0));
                asks.sort_by(|a, b| a.0.total_cmp(&b.0));
                out.push(Event::Book { t, bids, asks });
            } else {
                if let (Some(last), Some(prev)) = (*seq, d["prevSeqId"].as_i64()) { if prev < 0 || prev as u64 != last { return Err("a book message was missed"); } }
                // One message is one moment of the book. The levels that went away are applied first: when the price
                // moves, the new bid sits where an ask just was, and adding it before that ask is taken away would
                // show a crossed book that never existed.
                let (asks, bids) = (side("asks"), side("bids"));
                let level = |side: i8| move |(price, size): &(f64, f64)| Event::Level { t, side, price: *price, size: *size };
                out.extend(asks.iter().filter(|x| x.1 == 0.0).map(level(-1)));
                out.extend(bids.iter().filter(|x| x.1 == 0.0).map(level(1)));
                out.extend(asks.iter().filter(|x| x.1 > 0.0).map(level(-1)));
                out.extend(bids.iter().filter(|x| x.1 > 0.0).map(level(1)));
            }
            if let Some(id) = d["seqId"].as_i64().filter(|x| *x >= 0) { *seq = Some(id as u64); }
        },
        Some("trades") => for d in rows {
            if let (Some(price), Some(size), Some(side)) = (num(&d["px"]), num(&d["sz"]), d["side"].as_str()) {
                if price > 0.0 && size > 0.0 { out.push(Event::Trade { t: time(d), price, size: size * contract, side: if side == "sell" { -1 } else { 1 }, hidden: d["source"] == "1" }); }
            }
        },
        _ => {}
    }
    Ok(out)
}

impl Feed {
    fn new(sub: Sub) -> Arc<Feed> {
        Arc::new(Feed {
            sub, inner: Mutex::new(Inner { book: Book::default(), whole: false, trades: VecDeque::new(), state: State::Connecting, why: None, events: 0, writer: None, lost: None, taps: Vec::new() }),
            stop: AtomicBool::new(false), heard: AtomicI64::new(0), asked: AtomicI64::new(now()),
        })
    }

    /// Start listening. Returns at once; the connection is made on the feed's own thread.
    pub fn start(sub: Sub) -> Arc<Feed> {
        let f = Feed::new(sub);
        let me = f.clone();
        std::thread::Builder::new().name("truefill-feed".into()).spawn(move || me.run()).expect("a thread can start");
        f
    }

    /// Start following a market that has no stream, with `follow` on the feed's own thread. A follow that fails
    /// is started again, from a new book, as a dropped line is connected again.
    pub fn follow(sub: Sub, follow: Follow) -> Arc<Feed> {
        let f = Feed::new(sub);
        let me = f.clone();
        std::thread::Builder::new().name("truefill-feed".into()).spawn(move || me.run_following(follow)).expect("a thread can start");
        f
    }

    /// Stop for good (a recording that is on is closed).
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        let mut g = self.lock();
        g.writer = None;
        g.state = State::Stopped;
    }
    pub fn stopped(&self) -> bool { self.stop.load(Ordering::Relaxed) }

    /// How long since anyone last asked for a [`Feed::snapshot`], in ms: the owner stops a feed nobody watches.
    pub fn idle_ms(&self) -> i64 { now() - self.asked.load(Ordering::Relaxed) }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> { self.inner.lock().unwrap_or_else(|e| e.into_inner()) }

    /// The book's best `levels` a side and the latest `trades` trades. Counts as someone watching.
    pub fn snapshot(&self, levels: usize, trades: usize) -> Snapshot {
        self.asked.store(now(), Ordering::Relaxed);
        self.peek(levels, trades)
    }

    /// The same without counting as someone watching (a status line must not keep a feed alive).
    pub fn peek(&self, levels: usize, trades: usize) -> Snapshot {
        let heard = self.heard.load(Ordering::Relaxed);
        let g = self.lock();
        // a line that says nothing for 15 seconds is not live, whatever the socket thinks
        let state = if g.state == State::Live && now() - heard > 15_000 { State::Quiet } else { g.state };
        let ok = g.whole && !g.book.crossed();
        let (bid, ask) = (g.book.bid(), g.book.ask());
        Snapshot {
            state, why: g.why.clone(), t: g.book.t, heard,
            bids: if ok { g.book.bids(levels) } else { Vec::new() }, asks: if ok { g.book.asks(levels) } else { Vec::new() },
            mid: if ok { g.book.mid() } else { None }, spread: match (ok, bid, ask) { (true, Some(b), Some(a)) => Some(a.0 - b.0), _ => None },
            trades: g.trades.iter().rev().take(trades).copied().collect(), events: g.events, recording: g.writer.as_ref().map(|w| w.recorded()),
        }
    }

    /// Start writing every event to `path` (a new file, or more at the end of an old one). The file begins with
    /// the whole book as it is now, so it can be replayed on its own.
    pub fn record(&self, path: &Path) -> io::Result<()> {
        let mut w = Writer::open(path)?;
        let mut g = self.lock();
        if g.whole && !g.book.crossed() { w.push(Event::Book { t: g.book.t, bids: g.book.bids(usize::MAX), asks: g.book.asks(usize::MAX) })?; }
        // written now, not in two seconds: whoever turned it on hears at once that it can not be
        w.flush()?;
        g.writer = Some(w);
        g.lost = None;
        Ok(())
    }
    /// Stop writing. Gives what the recording holds. The file is closed in order: its last event is a block of its
    /// own, so the file says where it ends (a reader of the list of recordings goes by the blocks' first times, and a
    /// test of a stretch stops there).
    pub fn stop_recording(&self) -> Option<Recorded> {
        let w = self.lock().writer.take();
        w.map(|w| { let r = w.recorded(); w.finish().unwrap_or(r) })
    }
    /// When and why the last recording ended by itself, until one is written again.
    pub fn lost(&self) -> Option<(i64, String)> { self.lock().lost.clone() }
    pub fn recording(&self) -> Option<PathBuf> { self.lock().writer.as_ref().map(|w| w.path().to_path_buf()) }

    /// A new reader of every event from now on, starting with the whole book as it is now (when the venue has
    /// sent one). Counts as someone watching while it is held ([`Feed::tapped`]).
    pub fn tap(&self) -> Arc<Tap> {
        let tap = Arc::new(Tap::default());
        let mut g = self.lock();
        if g.whole && !g.book.crossed() {
            let book = Event::Book { t: g.book.t, bids: g.book.bids(usize::MAX), asks: g.book.asks(usize::MAX) };
            tap.give(&book, &g.book);
        }
        g.taps.push(Arc::downgrade(&tap));
        tap
    }
    /// Whether a [`Tap`] is held.
    pub fn tapped(&self) -> bool { self.lock().taps.iter().any(|t| t.strong_count() > 0) }

    fn set(&self, state: State, why: Option<String>) {
        let mut g = self.lock();
        if g.state != State::Stopped { g.state = state; g.why = why; }
    }

    fn connect(&self) -> Result<Sock, String> {
        use std::net::ToSocketAddrs;
        let addr = (self.sub.host(), 443).to_socket_addrs().map_err(|e| format!("the venue's name did not resolve: {e}"))?.next().ok_or("the venue's name did not resolve")?;
        let tcp = TcpStream::connect_timeout(&addr, Duration::from_secs(8)).map_err(|e| format!("could not connect: {e}"))?;
        let _ = tcp.set_nodelay(true);
        // a read that waits longer than this returns, so the thread can send its pings and see `stop`
        let _ = tcp.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = tcp.set_write_timeout(Some(Duration::from_secs(8)));
        let mut req = tungstenite::client::IntoClientRequest::into_client_request(self.sub.url()).map_err(|e| e.to_string())?;
        req.headers_mut().insert("User-Agent", "truefill/0.1".parse().expect("a plain header"));
        let (mut ws, _) = tungstenite::client_tls_with_config(req, tcp, None, Some(Connector::Rustls(tls()))).map_err(|e| format!("the venue refused the connection: {e}"))?;
        for m in self.sub.hello() { ws.send(Message::text(m)).map_err(|e| e.to_string())?; }
        Ok(ws)
    }

    fn run(self: Arc<Self>) {
        if matches!(self.sub, Sub::Kuru { .. }) {
            self.set(State::Offline, Some("Kuru has no stream: its book is followed on the chain.".into()));
            return;
        }
        let mut wait = 500u64;
        while !self.stopped() {
            match self.connect() {
                Ok(ws) => {
                    self.set(State::Connecting, None);
                    let why = self.listen(ws);
                    if self.stopped() { break; }
                    // the book is unknown until the venue sends it whole again
                    { let mut g = self.lock(); g.whole = false; }
                    let lived = now() - self.heard.load(Ordering::Relaxed) < 60_000;
                    self.set(State::Connecting, Some(why));
                    wait = if lived { 500 } else { (wait * 2).min(20_000) };
                }
                Err(e) => { self.set(State::Offline, Some(e)); wait = (wait * 2).min(20_000); }
            }
            let until = now() + wait as i64;
            while now() < until && !self.stopped() { std::thread::sleep(Duration::from_millis(100)); }
        }
        let mut g = self.lock();
        g.writer = None;
        g.state = State::Stopped;
    }

    fn run_following(self: Arc<Self>, mut follow: Follow) {
        let mut wait = 500u64;
        while !self.stopped() {
            self.set(State::Connecting, None);
            let mut book0 = i64::MAX;
            let r = follow(&mut |events: Vec<Event>| {
                self.heard.store(now(), Ordering::Relaxed);
                let mut g = self.lock();
                if g.state == State::Stopped { return; }
                if !events.is_empty() || g.whole { g.state = State::Live; g.why = None; }
                absorb(&mut g, events, false, &mut book0);
            }, &self.stop);
            if self.stopped() { break; }
            { let mut g = self.lock(); g.whole = false; }
            let lived = now() - self.heard.load(Ordering::Relaxed) < 60_000;
            let why = r.err().unwrap_or_else(|| "the venue went quiet".into());
            self.set(if lived { State::Connecting } else { State::Offline }, Some(why));
            wait = if lived { 500 } else { (wait * 2).min(20_000) };
            let until = now() + wait as i64;
            while now() < until && !self.stopped() { std::thread::sleep(Duration::from_millis(100)); }
        }
        let mut g = self.lock();
        g.writer = None;
        g.state = State::Stopped;
    }

    /// Read until the line drops. Returns why it did.
    fn listen(&self, mut ws: Sock) -> String {
        let (mut seq, mut pinged, mut last) = (None::<u64>, now(), now());
        let ping = if cfg!(test) { 300 } else { LIGHTER_PING_MS };
        // the venue's time of the first whole book of this connection
        let mut book0 = i64::MAX;
        // Hyperliquid: the last short (fast) book seen
        let mut top: Option<(i64, Vec<(f64, f64)>, Vec<(f64, f64)>)> = None;
        loop {
            if self.stopped() { let _ = ws.close(None); return "stopped".into(); }
            let t = now();
            // Hyperliquid drops a client that says nothing for a minute
            if matches!(self.sub, Sub::Hyperliquid { .. }) && t - pinged > 20_000 { pinged = t; if ws.send(Message::text(r#"{"method":"ping"}"#)).is_err() { return "the line dropped".into(); } }
            // OKX closes a line it has heard nothing on for 30 s; it answers the word with "pong", which is not JSON
            // and is skipped below
            if matches!(self.sub, Sub::Okx { .. }) && t - pinged > 15_000 { pinged = t; if ws.send(Message::text("ping")).is_err() { return "the line dropped".into(); } }
            if matches!(self.sub, Sub::Lighter { .. }) && t - pinged > ping { pinged = t; if ws.send(Message::Ping(Default::default())).is_err() { return "the line dropped".into(); } }
            if t - last > QUIET_MS { let _ = ws.close(None); return "the venue went quiet".into(); }
            let msg = match ws.read() {
                Ok(m) => m,
                Err(tungstenite::Error::Io(e)) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => { let mut g = self.lock(); if let Some(r) = g.writer.as_mut().map(|w| w.tick()) { g.wrote(r); } continue; }
                Err(e) => return format!("the line dropped: {e}"),
            };
            let text = match msg {
                Message::Text(s) => s,
                Message::Ping(_) | Message::Pong(_) => { last = now(); let _ = ws.flush(); continue; }
                Message::Close(_) => return "the venue closed the line".into(),
                _ => continue,
            };
            last = now();
            self.heard.store(last, Ordering::Relaxed);
            let Ok(v) = serde_json::from_str::<Value>(text.as_str()) else { continue };
            // Lighter asks every client to answer its pings
            if matches!(self.sub, Sub::Lighter { .. }) && v["type"] == "ping" { if ws.send(Message::text(r#"{"type":"pong"}"#)).is_err() { return "the line dropped".into(); } continue; }
            // On subscribing, Lighter replays the latest trades under their own message type. They are from before
            // this session, so they are shown and nothing else (see `old` below); read them as ordinary trades.
            let replay = matches!(self.sub, Sub::Lighter { .. }) && v["type"] == "subscribed/trade";
            let events = if replay {
                let mut as_update = v.clone();
                as_update["type"] = json!("update/trade");
                self.sub.events(&as_update, &mut None).unwrap_or_default()
            } else {
                match self.sub.events(&v, &mut seq) { Ok(e) => e, Err(why) => { let _ = ws.close(None); return why.into(); } }
            };
            if events.is_empty() { continue; }
            let mut g = self.lock();
            if g.state == State::Stopped { return "stopped".into(); }
            g.state = State::Live;
            g.why = None;
            // Hyperliquid's fast book is short: once the deep one is held, lay it over the top instead of replacing
            let events: Vec<Event> = if matches!(self.sub, Sub::Hyperliquid { .. }) {
                events.into_iter().flat_map(|e| match &e {
                    Event::Book { t, bids, asks } if bids.len() <= HL_FAST && asks.len() <= HL_FAST => {
                        top = Some((*t, bids.clone(), asks.clone()));
                        if g.whole { short_book(&g.book, *t, bids, asks) } else { Vec::new() }
                    }
                    // the deep book can be older than the short one already shown: keep the fresher top on it
                    Event::Book { t, .. } => match &top {
                        Some((tt, bids, asks)) if tt >= t => {
                            let mut deep = Book::default();
                            deep.apply(&e);
                            let over = over_top(&deep, *tt, bids, asks);
                            std::iter::once(e.clone()).chain(over).collect()
                        }
                        _ => vec![e],
                    },
                    _ => vec![e],
                }).collect()
            } else { events };
            if events.is_empty() { continue; }
            absorb(&mut g, events, replay, &mut book0);
        }
    }
}

/// Events taken in, as one message of the venue: into the book, the trades listed, the recording. `replay` = the
/// venue's latest trades from before this session; `book0` = the venue's time of this session's first whole book.
fn absorb(g: &mut Inner, events: Vec<Event>, replay: bool, book0: &mut i64) {
    let mut resort = false;
    for e in events {
        if let Event::Book { t, .. } = &e { if !g.whole { *book0 = *t; } g.whole = true; }
        if let Event::Trade { t, price, size, side, .. } = &e {
            // A trade from before the first whole book of this connection (venues replay their latest
            // trades to a new client) can not be priced against a book: it is listed for the eye, never
            // recorded, and not listed twice after a reconnect.
            let old = replay || !g.whole || *t < *book0 - 1000;
            if old && g.trades.back().is_some_and(|last| *t <= last.t) { continue; }
            g.trades.push_back(Tick { t: *t, price: *price, size: *size, side: *side });
            if old { resort = true; continue; }
        }
        // a change to a book never seen whole means nothing; a trade is still a trade
        if !g.whole && matches!(e, Event::Level { .. }) { continue; }
        g.book.apply(&e);
        g.events += 1;
        if g.whole && !g.taps.is_empty() {
            let book = &g.book;
            for t in g.taps.iter().filter_map(Weak::upgrade) { t.give(&e, book); }
        }
        // a recording starts with a whole book: until the venue has sent one, nothing is written
        if g.whole { if let Some(r) = g.writer.as_mut().map(|w| w.push(e)) { g.wrote(r); } }
    }
    if resort { g.trades.make_contiguous().sort_by_key(|x| x.t); }
    while g.trades.len() > 400 { g.trades.pop_front(); }
    g.taps.retain(|t| t.strong_count() > 0);
    // every few minutes the whole book goes in again, so a long recording can be read from its middle
    if g.whole && !g.book.crossed() && g.writer.as_ref().is_some_and(|w| w.wants_book()) {
        let whole = Event::Book { t: g.book.t, bids: g.book.bids(usize::MAX), asks: g.book.asks(usize::MAX) };
        if let Some(r) = g.writer.as_mut().map(|w| w.push(whole)) { g.wrote(r); }
    }
    if let Some(r) = g.writer.as_mut().map(|w| w.tick()) { g.wrote(r); }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The venue closes a line it hears nothing on. The pretend one here gives it a second.
    #[test]
    fn a_line_to_lighter_is_kept_up_by_a_ping() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = server.local_addr().unwrap();
        let venue = std::thread::spawn(move || {
            let (tcp, _) = server.accept().unwrap();
            let mut ws = tungstenite::accept(tcp).unwrap();
            ws.get_mut().set_read_timeout(Some(Duration::from_millis(1_000))).unwrap();
            ws.send(Message::text(r#"{"channel":"order_book:2","order_book":{"asks":[{"price":"2","size":"1"}],"bids":[{"price":"1","size":"1"}],"nonce":1,"begin_nonce":0},"timestamp":1000,"type":"subscribed/order_book"}"#)).unwrap();
            let (start, mut pings) = (std::time::Instant::now(), 0);
            // 3 seconds, then the test is through; a second without a word and the line is closed, as Lighter does after two minutes
            while start.elapsed().as_millis() < 3_000 {
                match ws.read() { Ok(Message::Ping(_)) => pings += 1, Ok(_) => {} Err(_) => break }
                let _ = ws.flush();
            }
            (start.elapsed().as_millis(), pings)
        });
        let f = Feed::new(Sub::Lighter { market_id: 2 });
        let tcp = TcpStream::connect(addr).unwrap();
        tcp.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        let (ws, _) = tungstenite::client(format!("ws://{addr}/"), MaybeTlsStream::Plain(tcp)).unwrap();
        f.listen(ws);
        let (up, pings) = venue.join().unwrap();
        assert!(up >= 3_000 && pings >= 5, "the line was up for {up} ms, with {pings} pings");
        assert_eq!(f.peek(1, 1).bids, vec![(1.0, 1.0)]);
    }

    #[test]
    fn a_recording_that_can_not_be_written_ends_and_says_so() {
        let p = std::env::temp_dir().join(format!("truefill-lost-{}.tape", std::process::id()));
        let f = Feed::new(Sub::Kuru { symbol: "MON".into() });
        let book = |t: i64| Event::Book { t, bids: vec![(1.0, 5.0)], asks: vec![(1.1, 4.0)] };
        let take = |e: Event| absorb(&mut f.lock(), vec![e], false, &mut 0);
        take(book(1_000));
        f.record(&p).unwrap();
        assert!(f.recording().is_some() && f.lost().is_none());
        // the disk refuses: the next block is not written
        f.lock().writer = Some(Writer::refused(&p));
        take(book(2_000));
        take(book(3_000));
        let (at, why) = f.lost().expect("a recording that ended by itself says when");
        assert!(f.recording().is_none() && now() - at < 5_000 && why.starts_with("The recording could not be written"), "{why}");
        // the same when the block waits for its two seconds
        f.lock().writer = Some(Writer::refused(&p));
        f.lock().lost = None;
        take(Event::Trade { t: 3_100, price: 1.0, size: 1.0, side: 1, hidden: false });
        std::thread::sleep(Duration::from_millis(2_100));
        take(Event::Trade { t: 3_200, price: 1.0, size: 1.0, side: 1, hidden: false });
        assert!(f.recording().is_none() && f.lost().is_some());
        // one that is written again has lost nothing
        f.record(&p).unwrap();
        assert!(f.recording().is_some() && f.lost().is_none());
        assert_eq!(unwritten(&io::Error::from(io::ErrorKind::StorageFull)), "The disk is full.");
        f.stop();
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn a_followed_market_is_a_feed_like_the_others() {
        let starts = Arc::new(AtomicI64::new(0));
        let n = starts.clone();
        let f = Feed::follow(Sub::Kuru { symbol: "MON".into() }, Box::new(move |hand, stop| {
            let first = n.fetch_add(1, Ordering::Relaxed) == 0;
            let t = if first { 1_000 } else { 5_000 };
            hand(vec![Event::Book { t, bids: vec![(1.0, 5.0)], asks: vec![(1.1, 4.0), (1.2, 2.0)] }]);
            // a read that found nothing keeps the market live
            hand(Vec::new());
            hand(vec![Event::Trade { t: t + 500, price: 1.1, size: 1.0, side: 1, hidden: false }, Event::Level { t: t + 500, side: -1, price: 1.1, size: 3.0 }]);
            if first { return Err("Monad's RPC is offline".into()); }
            while !stop.load(Ordering::Relaxed) { std::thread::sleep(Duration::from_millis(5)); }
            Ok(())
        }));
        let until = now() + 5_000;
        while (starts.load(Ordering::Relaxed) < 2 || f.peek(1, 1).t < 5_500) && now() < until { std::thread::sleep(Duration::from_millis(20)); }
        let s = f.snapshot(5, 5);
        assert_eq!(starts.load(Ordering::Relaxed), 2, "a follow that failed is started again");
        assert_eq!((s.state, s.why.as_deref()), (State::Live, None));
        assert_eq!((s.bids.clone(), s.asks.clone()), (vec![(1.0, 5.0)], vec![(1.1, 3.0), (1.2, 2.0)]));
        assert_eq!(s.trades.first().map(|x| (x.t, x.side)), Some((5_500, 1)));
        f.stop();
        assert_eq!(f.peek(1, 1).state, State::Stopped);
        // a Kuru market started as a stream says why it can not be
        let wrong = Feed::start(Sub::Kuru { symbol: "MON".into() });
        let until = now() + 2_000;
        while wrong.peek(1, 1).state != State::Offline && now() < until { std::thread::sleep(Duration::from_millis(10)); }
        assert!(wrong.peek(1, 1).why.is_some_and(|w| w.contains("chain")));
    }

    /// A tap gets the whole book, then every event taken in, in order; dropped, it stops counting as a reader.
    #[test]
    fn a_tap_gets_every_event_from_the_whole_book_on() {
        let go = Arc::new(AtomicI64::new(0));
        let g2 = go.clone();
        let f = Feed::follow(Sub::Kuru { symbol: "MON".into() }, Box::new(move |hand, stop| {
            hand(vec![Event::Level { t: 900, side: 1, price: 0.9, size: 1.0 }]);
            hand(vec![Event::Book { t: 1_000, bids: vec![(1.0, 5.0)], asks: vec![(1.1, 4.0)] }]);
            g2.store(1, Ordering::Relaxed);
            while g2.load(Ordering::Relaxed) < 2 { std::thread::sleep(Duration::from_millis(2)); }
            hand(vec![Event::Trade { t: 1_500, price: 1.1, size: 1.0, side: 1, hidden: false }, Event::Level { t: 1_600, side: -1, price: 1.1, size: 3.0 }]);
            g2.store(3, Ordering::Relaxed);
            while !stop.load(Ordering::Relaxed) { std::thread::sleep(Duration::from_millis(5)); }
            Ok(())
        }));
        let until = now() + 5_000;
        while go.load(Ordering::Relaxed) < 1 && now() < until { std::thread::sleep(Duration::from_millis(2)); }
        let tap = f.tap();
        assert!(f.tapped());
        let rec = std::env::temp_dir().join(format!("truefill-tap-{}-{}.tape", std::process::id(), now()));
        f.record(&rec).unwrap();
        go.store(2, Ordering::Relaxed);
        while go.load(Ordering::Relaxed) < 3 && now() < until { std::thread::sleep(Duration::from_millis(2)); }
        let (ev, lost) = tap.take();
        assert!(!lost);
        assert_eq!(ev, vec![
            Event::Book { t: 1_000, bids: vec![(1.0, 5.0)], asks: vec![(1.1, 4.0)] },
            Event::Trade { t: 1_500, price: 1.1, size: 1.0, side: 1, hidden: false },
            Event::Level { t: 1_600, side: -1, price: 1.1, size: 3.0 },
        ]);
        assert!(tap.take().0.is_empty());
        drop(tap);
        assert!(!f.tapped());
        // the recording made beside it holds the same events, and once stopped it says it ends at the last one (a
        // test of the stretch a quote bot quoted stops where the file says)
        assert_eq!(f.stop_recording().map(|r| r.to), Some(1_600));
        assert_eq!(tapefile::info(&rec).unwrap().to, 1_600);
        assert_eq!(tapefile::read(&rec, 0, 2_000).unwrap(), ev);
        let _ = std::fs::remove_file(&rec);
        f.stop();
    }

    #[test]
    fn binance_messages() {
        let book = json!({ "stream": "solusdt@depth20@100ms", "data": { "e": "depthUpdate", "E": 10, "T": 9, "s": "SOLUSDT", "b": [["57.10", "5"], ["57.20", "3"]], "a": [["57.40", "1"], ["57.30", "2"]] } });
        assert_eq!(binance(&book, "SOLUSDT"), vec![Event::Book { t: 9, bids: vec![(57.2, 3.0), (57.1, 5.0)], asks: vec![(57.3, 2.0), (57.4, 1.0)] }]);
        let sold = json!({ "data": { "e": "trade", "E": 20, "T": 19, "s": "SOLUSDT", "p": "57.25", "q": "4.5", "X": "MARKET", "m": true } });
        assert_eq!(binance(&sold, "solusdt"), vec![Event::Trade { t: 19, price: 57.25, size: 4.5, side: -1, hidden: false }]);
        assert!(binance(&sold, "ETHUSDT").is_empty());
        // a trade with a retail order the book does not show is a trade, and known as one; a forced closing is none
        let of = |kind: &str| { let mut m = sold.clone(); m["data"]["X"] = json!(kind); binance(&m, "SOLUSDT") };
        assert_eq!(of("RPI"), vec![Event::Trade { t: 19, price: 57.25, size: 4.5, side: -1, hidden: true }]);
        assert!(of("INSURANCE_FUND").is_empty() && of("ADL").is_empty());
    }

    #[test]
    fn okx_messages() {
        let inst = "BTC-USDT-SWAP";
        let mut seq = None;
        // the answer to the subscription says nothing
        assert_eq!(okx(&json!({ "event": "subscribe", "arg": { "channel": "books", "instId": inst }, "connId": "x" }), inst, 0.01, &mut seq), Ok(vec![]));
        // the whole book first: sizes are contracts of 0.01 BTC
        let whole = json!({ "arg": { "channel": "books", "instId": inst }, "action": "snapshot", "data": [{ "asks": [["46614.2", "200", "0", "5"], ["46614.5", "100", "0", "2"]],
            "bids": [["46614.1", "1000", "0", "9"], ["46613.9", "50", "0", "1"]], "ts": "1797006830709", "checksum": 0, "seqId": 100, "prevSeqId": -1 }] });
        assert_eq!(okx(&whole, inst, 0.01, &mut seq), Ok(vec![Event::Book { t: 1797006830709, bids: vec![(46614.1, 10.0), (46613.9, 0.5)], asks: vec![(46614.2, 2.0), (46614.5, 1.0)] }]));
        assert_eq!(seq, Some(100));
        // then what changed: a size of 0 takes the level away
        let change = |prev: i64, id: i64| json!({ "arg": { "channel": "books", "instId": inst }, "action": "update", "data": [{ "asks": [["46614.2", "0", "0", "0"]], "bids": [["46614.1", "400", "0", "3"]],
            "ts": "1797006830809", "checksum": 0, "seqId": id, "prevSeqId": prev }] });
        assert_eq!(okx(&change(100, 104), inst, 0.01, &mut seq), Ok(vec![Event::Level { t: 1797006830809, side: -1, price: 46614.2, size: 0.0 }, Event::Level { t: 1797006830809, side: 1, price: 46614.1, size: 4.0 }]));
        // the price moved up: the ask at 46614.5 went and a bid came in its place. The level that went is first.
        let moved = json!({ "arg": { "channel": "books", "instId": inst }, "action": "update", "data": [{ "asks": [["46614.9", "100", "0", "1"], ["46614.5", "0", "0", "0"]], "bids": [["46614.5", "200", "0", "1"]],
            "ts": "1797006830909", "seqId": 104, "prevSeqId": 104 }] });
        let ev = okx(&moved, inst, 0.01, &mut Some(104)).unwrap();
        assert_eq!(ev, vec![Event::Level { t: 1797006830909, side: -1, price: 46614.5, size: 0.0 }, Event::Level { t: 1797006830909, side: -1, price: 46614.9, size: 1.0 }, Event::Level { t: 1797006830909, side: 1, price: 46614.5, size: 2.0 }]);
        // nothing changed for a while: the venue repeats the last number, and the chain holds
        assert!(okx(&change(104, 104), inst, 0.01, &mut seq).is_ok());
        // a message that does not follow the last one asks for a new connection
        assert_eq!(okx(&change(107, 109), inst, 0.01, &mut seq), Err("a book message was missed"));
        // trades: the taker's side, the size in coins
        let trades = json!({ "arg": { "channel": "trades", "instId": inst }, "data": [{ "instId": inst, "tradeId": "1", "px": "46614.2", "sz": "27", "side": "buy", "ts": "1797006832098" },
            { "instId": inst, "tradeId": "2", "px": "46614.1", "sz": "3", "side": "sell", "ts": "1797006832099" }] });
        assert_eq!(okx(&trades, inst, 0.01, &mut seq), Ok(vec![Event::Trade { t: 1797006832098, price: 46614.2, size: 0.27, side: 1, hidden: false }, Event::Trade { t: 1797006832099, price: 46614.1, size: 0.03, side: -1, hidden: false }]));
        // `source` 1: the other side was an order the book does not show
        let mut both = trades.clone();
        (both["data"][0]["source"], both["data"][1]["source"]) = (json!("1"), json!("0"));
        let hidden: Vec<bool> = okx(&both, inst, 0.01, &mut seq).unwrap().iter().map(|e| matches!(e, Event::Trade { hidden: true, .. })).collect();
        assert_eq!(hidden, [true, false]);
        // another market's message is not this feed's
        assert_eq!(okx(&trades, "ETH-USDT-SWAP", 0.1, &mut seq), Ok(vec![]));
        // applied to a book, the three messages leave it as the venue has it
        let mut book = Book::default();
        let mut seq = None;
        for m in [&whole, &change(100, 104)] { for e in okx(m, inst, 0.01, &mut seq).unwrap() { book.apply(&e); } }
        assert_eq!((book.bids(9), book.asks(9)), (vec![(46614.1, 4.0), (46613.9, 0.5)], vec![(46614.5, 1.0)]));
    }

    #[test]
    fn a_short_book_is_laid_over_the_top() {
        let mut book = Book::default();
        let bids: Vec<(f64, f64)> = (0..20).map(|i| (100.0 - i as f64, 1.0)).collect();
        let asks: Vec<(f64, f64)> = (0..20).map(|i| (101.0 + i as f64, 1.0)).collect();
        book.apply(&Event::Book { t: 1, bids, asks });
        // the price moved up two: the five best bids are now 102..98, the five best asks 103..107
        let nb: Vec<(f64, f64)> = (0..5).map(|i| (102.0 - i as f64, 2.0)).collect();
        let na: Vec<(f64, f64)> = (0..5).map(|i| (103.0 + i as f64, 3.0)).collect();
        for e in over_top(&book, 2, &nb, &na) { book.apply(&e); }
        assert!(!book.crossed());
        assert_eq!(book.bids(6), vec![(102.0, 2.0), (101.0, 2.0), (100.0, 2.0), (99.0, 2.0), (98.0, 2.0), (97.0, 1.0)]);
        // the stale asks 101 and 102 are gone, the deep ones stay
        assert_eq!(book.asks(6), vec![(103.0, 3.0), (104.0, 3.0), (105.0, 3.0), (106.0, 3.0), (107.0, 3.0), (108.0, 1.0)]);
        assert_eq!(book.asks(usize::MAX).len(), 18);
        // a side shorter than the venue shows is the whole side
        for e in over_top(&book, 3, &[(90.0, 1.0)], &na) { book.apply(&e); }
        assert_eq!(book.bids(usize::MAX), vec![(90.0, 1.0)]);
    }

    /// A quiet market: the venue goes on sending the same short book, and the recording says so once a second. A cut
    /// line sends none, so the recording is silent and its reader takes that for a hole.
    #[test]
    fn a_quiet_market_is_no_hole_and_a_cut_line_is_one() {
        let (bids, asks): (Vec<_>, Vec<_>) = ((0..5).map(|i| (100.0 - i as f64, 1.0)).collect(), (0..5).map(|i| (101.0 + i as f64, 1.0)).collect());
        let mut book = Book::default();
        book.apply(&Event::Book { t: 0, bids: bids.clone(), asks: asks.clone() });
        let mut times = vec![0i64];
        // a book every half second for a minute, then nothing for six seconds, then the line is back
        for t in (500..=60_000).step_by(500).chain([66_000]) {
            for e in short_book(&book, t, &bids, &asks) {
                assert_eq!(e, Event::Level { t, side: 1, price: 100.0, size: 1.0 }, "it changes nothing");
                book.apply(&e);
                times.push(t);
            }
        }
        let gaps: Vec<i64> = times.windows(2).map(|w| w[1] - w[0]).collect();
        assert_eq!((times.len(), gaps.iter().filter(|g| **g > 5_000).count(), gaps.last()), (62, 1, Some(&6_000)), "{times:?}");
        assert!(gaps[..gaps.len() - 1].iter().all(|g| *g == 1_000));
        // a book that changed says what changed and nothing more
        let mut new = bids.clone();
        new[0].1 = 2.0;
        assert_eq!(short_book(&book, 70_000, &new, &asks), vec![Event::Level { t: 70_000, side: 1, price: 100.0, size: 2.0 }]);
    }

    #[test]
    fn subscriptions() {
        assert_eq!(Sub::Lighter { market_id: 2 }.hello().len(), 2);
        assert_eq!(Sub::Hyperliquid { coin: "SOL".into() }.hello().len(), 3);
        assert!(Sub::Binance { symbol: "SOLUSDT".into() }.url().ends_with("solusdt@depth20@100ms/solusdt@trade"));
        let okx = Sub::Okx { inst: "SOL-USDT-SWAP".into(), contract: 1.0 };
        assert_eq!((okx.host(), okx.url().as_str(), okx.hello().len()), ("ws.okx.com", "wss://ws.okx.com/ws/v5/public", 1));
        assert!(okx.hello()[0].contains(r#""channel":"books""#) && okx.hello()[0].contains(r#""channel":"trades""#) && okx.hello()[0].contains("SOL-USDT-SWAP"));
        // a hole in Lighter's numbering asks for a new connection
        let (sub, mut seq) = (Sub::Lighter { market_id: 2 }, None);
        let m = |begin: u64, end: u64| json!({ "type": "update/order_book", "channel": "order_book:2", "timestamp": 5, "order_book": { "asks": [], "bids": [{ "price": "1", "size": "1" }], "nonce": end, "begin_nonce": begin } });
        assert!(sub.events(&m(10, 11), &mut seq).is_ok());
        assert!(sub.events(&m(11, 14), &mut seq).is_ok());
        assert!(sub.events(&m(15, 16), &mut seq).is_err());
    }
}
