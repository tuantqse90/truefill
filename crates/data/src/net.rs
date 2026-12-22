//! The one way out to the network: a shared agent, a pace per venue, and the memory of a ban.
//!
//! Rules kept here for every venue:
//! * `User-Agent: truefill/0.1`, no cookies, no key, nothing about the machine or its user.
//! * One request at a time per venue, with a least gap between two starts, across every client in the process.
//! * A network error (or a 500 / 502 / 503 / 504) is tried again at most twice, after a pause. A 4xx never is.
//! * When a venue says "too many", every later call is refused here, without touching the network, until the time
//!   it named: a minute when it names none, unless the venue's limits are known to be counted over less
//!   ([`Limiter::holding`]; OKX counts over two seconds and names no time). For a venue that bans (Binance) that
//!   time is also written in the data folder, so a restart waits too.
//! * A "too many" with a short wait can be waited out and asked again ([`patient`]): the venue said when, and a
//!   long download should not die of two seconds.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::Error;

pub(crate) const USER_AGENT: &str = "truefill/0.1";
/// The longest answer read: far above the largest real one (Binance's exchange info, about 1.2 MB unpacked).
const BODY_LIMIT: u64 = 64 << 20;
/// Pauses before the second and the third try of a request the network dropped.
const RETRY_PAUSE_MS: [u64; 2] = [1_500, 4_000];
/// No ban is believed to last longer than this, whatever the venue's answer says.
const LONGEST_BAN_MS: i64 = 7 * 86_400_000;

pub(crate) fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// A lock that stays usable after a thread panicked while holding it.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        // rustls marks its `ring` provider as deprecated because it has no post-quantum key exchange. It is chosen
        // here on purpose: the other provider (aws-lc) is a large C build this crate does without. The venues
        // serve public market data over ordinary TLS 1.2 / 1.3, which `ring` covers.
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::Rustls)
            .root_certs(ureq::tls::RootCerts::WebPki)
            .unversioned_rustls_crypto_provider(Arc::new(provider))
            .build();
        ureq::Agent::config_builder()
            .user_agent(USER_AGENT)
            .https_only(true)
            .http_status_as_error(false)
            .max_redirects(2)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(40)))
            .tls_config(tls)
            .build()
            .new_agent()
    })
}

/// One request: a GET, or a POST of JSON when `body` is there.
pub(crate) struct Req<'a> {
    pub url: &'a str,
    pub body: Option<&'a str>,
    /// What the request is expected to cost in the venue's own weights (only venues with a weight budget use it).
    pub cost: f64,
    /// A longer gap to leave after this request than the venue's usual one (endpoints with a tighter limit).
    pub gap_ms: u64,
}

/// What came back, whatever the status.
pub(crate) struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
    /// `Retry-After` in seconds.
    pub retry_after: Option<i64>,
    /// Binance's `X-MBX-USED-WEIGHT-1M`.
    pub used_weight: Option<i64>,
}

/// The pace of one venue. A static, so every client of the venue in the process shares it.
pub(crate) struct Limiter {
    pub venue: &'static str,
    /// Least time between the starts of two requests.
    gap_ms: u64,
    /// A budget of weights `(capacity, refill per second)`: a request waits until the budget holds its cost.
    bucket: Option<(f64, f64)>,
    /// Above this weight used in the minute (as the venue reports it) the pace drops to one request in five
    /// seconds; near twice this, to none until the minute is over.
    soft_weight: Option<i64>,
    /// How long the calls stop after a "too many" that names no time.
    hold_ms: i64,
    state: Mutex<Pace>,
}

/// The stop after a "too many" that names no time, for a venue whose limits are not known to be shorter.
const HOLD_MS: i64 = 60_000;

struct Pace {
    next: Option<Instant>,
    tokens: f64,
    filled: Option<Instant>,
    hold_until_ms: i64,
}

impl Limiter {
    pub(crate) const fn new(venue: &'static str, gap_ms: u64, bucket: Option<(f64, f64)>, soft_weight: Option<i64>) -> Limiter {
        let tokens = match bucket {
            Some((cap, _)) => cap,
            None => 0.0,
        };
        Limiter { venue, gap_ms, bucket, soft_weight, hold_ms: HOLD_MS, state: Mutex::new(Pace { next: None, tokens, filled: None, hold_until_ms: 0 }) }
    }

    /// The same pace for a venue that counts its limits over a short window and names no time when it says "too
    /// many": the calls stop for `hold_ms`, not for a minute.
    pub(crate) const fn holding(venue: &'static str, gap_ms: u64, hold_ms: i64) -> Limiter {
        Limiter { venue, gap_ms, bucket: None, soft_weight: None, hold_ms, state: Mutex::new(Pace { next: None, tokens: 0.0, filled: None, hold_until_ms: 0 }) }
    }

    /// The wait a "too many" of this venue asks for: the time it names, or this venue's own stop.
    pub(crate) fn wait_ms(&self, reply: &Reply) -> i64 {
        reply.retry_after.map(|s| s.clamp(1, 3_600) * 1000).unwrap_or(self.hold_ms)
    }

    /// Stops the calls of this venue for `ms` from now: for a "too many" the venue says in an answer's body.
    pub(crate) fn hold(&self, ms: i64) {
        let mut st = lock(&self.state);
        st.hold_until_ms = st.hold_until_ms.max(now_ms() + ms);
    }

    /// Sends one request when the pace allows it and hands the reply to `judge`, all under the venue's lock: no
    /// other request of this venue starts before `judge` has returned (so a ban it records is seen by the next).
    /// `check` runs first, also under the lock, and can refuse the call before anything is sent.
    pub(crate) fn call<T>(&self, req: &Req, check: impl FnOnce() -> Result<(), Error>, judge: impl FnOnce(Reply) -> Result<T, Error>) -> Result<T, Error> {
        let mut st = lock(&self.state);
        check()?;
        let now = now_ms();
        if now < st.hold_until_ms {
            return Err(Error::Limited { venue: self.venue.into(), wait_ms: st.hold_until_ms - now });
        }
        if let Some(next) = st.next {
            let wait = next.saturating_duration_since(Instant::now());
            if !wait.is_zero() {
                sleep(wait);
            }
        }
        if let Some((cap, rate)) = self.bucket {
            let fill = |st: &mut Pace| {
                let t = Instant::now();
                if let Some(at) = st.filled {
                    st.tokens = (st.tokens + t.duration_since(at).as_secs_f64() * rate).min(cap);
                }
                st.filled = Some(t);
            };
            fill(&mut st);
            let need = req.cost.min(cap);
            if st.tokens < need {
                sleep(Duration::from_secs_f64((need - st.tokens) / rate));
                fill(&mut st);
            }
            st.tokens -= req.cost;
        }
        let (started, out) = send(req);
        let mut gap = self.gap_ms.max(req.gap_ms);
        if let (Some(soft), Ok(reply)) = (self.soft_weight, &out) {
            match reply.used_weight {
                Some(w) if w > soft * 5 / 3 => gap = gap.max(61_000 - (now_ms().rem_euclid(60_000)) as u64),
                Some(w) if w > soft => gap = gap.max(5_000),
                _ => {}
            }
        }
        st.next = Some(started + Duration::from_millis(gap));
        let reply = out?;
        if reply.status == 429 {
            // Whatever the venue, "too many" stops the calls here for the time it names (its own stop when it names none).
            let wait = self.wait_ms(&reply);
            st.hold_until_ms = st.hold_until_ms.max(now_ms() + wait);
        }
        judge(reply)
    }

    /// Takes more out of the weight budget, once an answer shows what the request really cost.
    pub(crate) fn spend(&self, extra: f64) {
        if self.bucket.is_some() && extra > 0.0 {
            lock(&self.state).tokens -= extra;
        }
    }

    /// The usual reading of a reply: the body of a success, `Limited` for 429, `Http` for the rest.
    pub(crate) fn body(&self, reply: Reply, url_path: &str) -> Result<Vec<u8>, Error> {
        match reply.status {
            200..=299 => Ok(reply.body),
            429 => Err(Error::Limited { venue: self.venue.into(), wait_ms: self.wait_ms(&reply) }),
            status => Err(Error::Http { status, url_path: url_path.to_string() }),
        }
    }
}

/// A "too many" is waited out and asked again this many times, when the wait is this short.
const PATIENT_TRIES: usize = 2;
const PATIENT_MS: i64 = 10_000;

/// Runs `call`; when the venue says "too many" and asks for a short wait, waits that long (`pause`, in ms) and
/// calls again, at most twice. A longer wait, or a third "too many", is the caller's to hear.
pub(crate) fn patient<T>(mut call: impl FnMut() -> Result<T, Error>, mut pause: impl FnMut(u64)) -> Result<T, Error> {
    let mut tries = 0;
    loop {
        match call() {
            Err(Error::Limited { wait_ms, .. }) if tries < PATIENT_TRIES && wait_ms <= PATIENT_MS => {
                tries += 1;
                // a little past the time named: the venue's window and this clock are not the same clock
                pause(wait_ms.max(0) as u64 + 250);
            }
            out => return out,
        }
    }
}

/// The pause of [`patient`] for real calls. With `TRUEFILL_NET_LOG` set it says so on the error stream (a
/// developer's switch: nothing a user sees).
pub(crate) fn wait_out(venue: &str) -> impl FnMut(u64) + '_ {
    move |ms| {
        if std::env::var_os("TRUEFILL_NET_LOG").is_some() {
            eprintln!("net: {venue} asked to slow down, waiting {ms} ms");
        }
        sleep(Duration::from_millis(ms));
    }
}

/// Sends a request, trying again at most twice when the network (or the venue's gateway) drops it. Returns when
/// the last try started, for the pace.
fn send(req: &Req) -> (Instant, Result<Reply, Error>) {
    let mut tries = 0;
    loop {
        let started = Instant::now();
        let again = |tries: &mut usize| {
            if *tries < RETRY_PAUSE_MS.len() {
                sleep(Duration::from_millis(RETRY_PAUSE_MS[*tries]));
                *tries += 1;
                true
            } else {
                false
            }
        };
        let sent = match req.body {
            None => agent().get(req.url).call(),
            Some(body) => agent().post(req.url).content_type("application/json").send(body),
        };
        let failure = match sent {
            Ok(mut res) => {
                let status = res.status().as_u16();
                let head = |name: &str| res.headers().get(name).and_then(|v| v.to_str().ok()).and_then(|s| s.trim().parse::<i64>().ok());
                let (retry_after, used_weight) = (head("retry-after"), head("x-mbx-used-weight-1m"));
                match res.body_mut().with_config().limit(BODY_LIMIT).read_to_vec() {
                    Ok(_) if matches!(status, 500 | 502 | 503 | 504) && again(&mut tries) => continue,
                    Ok(body) => return (started, Ok(Reply { status, body, retry_after, used_weight })),
                    Err(e) => e,
                }
            }
            Err(e) => e,
        };
        let dropped = matches!(failure, ureq::Error::Io(_) | ureq::Error::Timeout(_) | ureq::Error::HostNotFound | ureq::Error::ConnectionFailed | ureq::Error::Protocol(_));
        if dropped && again(&mut tries) {
            continue;
        }
        let why = match &failure {
            ureq::Error::Timeout(_) => "the venue did not answer in time".to_string(),
            ureq::Error::HostNotFound => "the venue's address was not found (is this computer online?)".to_string(),
            ureq::Error::ConnectionFailed => "the connection to the venue failed".to_string(),
            // "uncategorized error" is Rust's word for none: it tells a person nothing
            ureq::Error::Io(e) => match e.kind().to_string() { k if k.starts_with("uncategorized") || k.starts_with("other") => "the connection to the venue broke".to_string(), k => format!("the connection to the venue broke ({k})") },
            other => format!("the request could not be made ({other})"),
        };
        return (started, Err(Error::Offline(why)));
    }
}

/// A file of a venue's file server, as it arrives.
pub(crate) struct Stream {
    pub status: u16,
    /// The body's size, when the server says it.
    pub length: Option<u64>,
    pub body: Box<dyn std::io::Read + Send>,
}

/// The longest a file may take to arrive. A day of order book is read while it arrives, so this is also the
/// longest it may take to be read.
const FILE_TIME: Duration = Duration::from_secs(3 * 3600);

/// Opens a long file of a venue's FILE server (not its API) as a stream: nothing of it is kept in memory, so the
/// caller decides what several hundred megabytes become. It is outside every pace (a pace is for an API, and its
/// lock must not be held for minutes), not tried again here, and the status is the caller's to judge.
pub(crate) fn open(url: &str) -> Result<Stream, Error> {
    let sent = agent().get(url).config().timeout_global(None).timeout_recv_response(Some(Duration::from_secs(40))).timeout_recv_body(Some(FILE_TIME)).build().call();
    match sent {
        Ok(res) => {
            let status = res.status().as_u16();
            let length = res.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|s| s.trim().parse::<u64>().ok());
            Ok(Stream { status, length, body: Box::new(res.into_body().into_reader()) })
        }
        Err(ureq::Error::Timeout(_)) => Err(Error::Offline("the venue's file server did not answer in time".into())),
        Err(ureq::Error::HostNotFound) => Err(Error::Offline("the venue's file server was not found (is this computer online?)".into())),
        Err(ureq::Error::ConnectionFailed) => Err(Error::Offline("the connection to the venue's file server failed".into())),
        Err(ureq::Error::Io(e)) => Err(Error::Offline(format!("the connection to the venue's file server broke ({})", e.kind()))),
        Err(other) => Err(Error::Offline(format!("the file could not be asked for ({other})"))),
    }
}

/// JSON out of a body.
pub(crate) fn json_of(body: &[u8]) -> Result<Value, Error> {
    serde_json::from_slice(body).map_err(|_| Error::Shape("the answer is not JSON".into()))
}

/// A number written as a number or as text (`"57.39"`), finite.
pub(crate) fn num(v: &Value) -> Option<f64> {
    let x = match v {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => s.trim().parse::<f64>().ok()?,
        _ => return None,
    };
    x.is_finite().then_some(x)
}

/// A whole number written as a number or as text.
pub(crate) fn int(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().filter(|x| x.fract() == 0.0).map(|x| x as i64)),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

/// A figure of a market list: NaN when the venue left it out.
pub(crate) fn fig(v: &Value) -> f64 {
    num(v).unwrap_or(f64::NAN)
}

/// Text safe inside a query string (a Binance symbol can be Chinese).
pub(crate) fn query(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The busiest market first; a market with no volume figure goes last.
pub(crate) fn busiest_first(list: &mut [crate::Market]) {
    list.sort_by(|a, b| {
        let key = |m: &crate::Market| if m.volume_24h.is_nan() { f64::NEG_INFINITY } else { m.volume_24h };
        key(b).total_cmp(&key(a)).then_with(|| a.symbol.cmp(&b.symbol))
    });
}

// ---- the memory of a ban ---------------------------------------------------------------------------------------

static STATE_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

/// The data folder: where a ban is remembered across restarts. `Store::open` calls this.
pub(crate) fn set_state_dir(dir: &Path) {
    *lock(&STATE_DIR) = Some(dir.to_path_buf());
    // A ban learned before the folder was known is written now.
    let _ = BINANCE_BAN.until(now_ms());
}

pub(crate) fn state_dir() -> Option<PathBuf> {
    lock(&STATE_DIR).clone()
}

/// "Banned until": kept in memory, and in a small file of the data folder so that a restart also waits.
/// The file holds the venue, the time and the status, never the address the venue named.
pub(crate) struct Ban {
    venue: &'static str,
    file: &'static str,
    mem: Mutex<BanMem>,
}

struct BanMem {
    until_ms: i64,
    status: u16,
    /// The folder whose file was last read into memory.
    read: Option<PathBuf>,
}

pub(crate) static BINANCE_BAN: Ban = Ban::new("binance", "binance.banned");

impl Ban {
    pub(crate) const fn new(venue: &'static str, file: &'static str) -> Ban {
        Ban { venue, file, mem: Mutex::new(BanMem { until_ms: 0, status: 0, read: None }) }
    }

    /// The time the ban ends, when one is running.
    pub(crate) fn until(&self, now: i64) -> Option<i64> {
        self.until_in(now, state_dir().as_deref())
    }

    pub(crate) fn until_in(&self, now: i64, dir: Option<&Path>) -> Option<i64> {
        let mut m = lock(&self.mem);
        if let Some(dir) = dir {
            if m.read.as_deref() != Some(dir) {
                m.read = Some(dir.to_path_buf());
                let path = dir.join(self.file);
                let on_disk = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|v| v["until_ms"].as_i64()).unwrap_or(0);
                let on_disk = on_disk.min(now + LONGEST_BAN_MS);
                if on_disk > m.until_ms {
                    m.until_ms = on_disk;
                } else if m.until_ms > now {
                    self.write(dir, m.until_ms, m.status);
                }
                if on_disk > 0 && m.until_ms <= now {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
        (m.until_ms > now).then_some(m.until_ms)
    }

    /// Records a ban (it can only get longer) in memory and in the data folder.
    pub(crate) fn set_in(&self, until_ms: i64, status: u16, dir: Option<&Path>) {
        let mut m = lock(&self.mem);
        if until_ms > m.until_ms {
            m.until_ms = until_ms;
            m.status = status;
        }
        if let Some(dir) = dir {
            m.read = Some(dir.to_path_buf());
            self.write(dir, m.until_ms, m.status);
        }
    }

    fn write(&self, dir: &Path, until_ms: i64, status: u16) {
        let text = json!({ "venue": self.venue, "until_ms": until_ms, "status": status }).to_string();
        let tmp = dir.join(format!("{}.tmp", self.file));
        if std::fs::write(&tmp, text).is_ok() && std::fs::rename(&tmp, dir.join(self.file)).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }

    /// Reads a refusal (418, 429 or 403) into a ban and the error to return. The ban lasts what `Retry-After`
    /// says, or until the time the answer's text names when that is later.
    pub(crate) fn refuse(&self, reply: &Reply, now: i64, dir: Option<&Path>) -> Error {
        let by_header = reply.retry_after.filter(|s| *s > 0).map(|s| now.saturating_add(s.saturating_mul(1000)));
        let by_text = banned_until_in_text(&reply.body);
        let named = match (by_header, by_text) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        // No time named: an hour for a ban (418), ten minutes for the firewall (403), two minutes for "too many" (429).
        let fallback = now + match reply.status {
            418 => 3_600_000,
            403 => 600_000,
            _ => 120_000,
        };
        let until = named.unwrap_or(fallback).clamp(now + 1_000, now + LONGEST_BAN_MS);
        self.set_in(until, reply.status, dir);
        // A ban already running that ends later still stands: the error names the end that counts.
        let until_ms = lock(&self.mem).until_ms.max(until);
        Error::Banned { venue: self.venue.into(), until_ms }
    }
}

/// The time in "... banned until 1796990000000. Please use the websocket ...". Only the number is read: the text
/// around it names the caller's address, which is never kept.
fn banned_until_in_text(body: &[u8]) -> Option<i64> {
    let text = std::str::from_utf8(body).ok()?;
    let at = text.find("banned until ")? + "banned until ".len();
    let digits: String = text[at..].chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<i64>().ok().filter(|ms| *ms > 1_000_000_000_000)
}

/// When a venue's ban on this computer ends, if one is running (only Binance bans). The app can show it before
/// it calls anything. A ban from an earlier run is known once the data folder is open ([`crate::Store::open`]),
/// so open the store before the first call to a venue.
pub fn banned_until(venue: &str) -> Option<i64> {
    match venue {
        "binance" => BINANCE_BAN.until(now_ms()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("truefill-data-net-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn refusal(status: u16, retry_after: Option<i64>, body: &str) -> Reply {
        Reply { status, body: body.as_bytes().to_vec(), retry_after, used_weight: None }
    }

    #[test]
    fn numbers_from_text_or_numbers() {
        assert_eq!(num(&json!("57.39")), Some(57.39));
        assert_eq!(num(&json!(57.39)), Some(57.39));
        assert_eq!(num(&json!("x")), None);
        assert_eq!(num(&json!(null)), None);
        assert_eq!(int(&json!("1737098461127")), Some(1_737_098_461_127));
        assert_eq!(int(&json!(2)), Some(2));
        assert_eq!(int(&json!(2.5)), None);
        assert!(fig(&json!(null)).is_nan());
        assert_eq!(query("SOLUSDT"), "SOLUSDT");
        assert_eq!(query("币安USDT"), "%E5%B8%81%E5%AE%89USDT");
        assert_eq!(query("a/b c"), "a%2Fb%20c");
    }

    #[test]
    fn a_ban_is_remembered_in_the_folder() {
        let dir = temp("ban");
        let now = 1_796_988_000_000;
        let ban = Ban::new("binance", "binance.banned");
        assert_eq!(ban.until_in(now, Some(&dir)), None);

        // 418 with Retry-After: banned for that long, written to the folder.
        let e = ban.refuse(&refusal(418, Some(300), "{\"code\":-1003,\"msg\":\"Way too many requests; IP(203.0.113.7) banned until 1796988200000. Please use the websocket for live updates to avoid bans.\"}"), now, Some(&dir));
        assert_eq!(e, Error::Banned { venue: "binance".into(), until_ms: now + 300_000 });
        assert_eq!(ban.until_in(now + 1, Some(&dir)), Some(now + 300_000));
        let text = std::fs::read_to_string(dir.join("binance.banned")).unwrap();
        assert!(text.contains("\"until_ms\":1796988300000") && text.contains("\"status\":418"), "{text}");
        assert!(!text.contains("203.0.113.7"), "the address the venue named must not be kept: {text}");

        // A restart: a new memory reads the file and waits too.
        let after_restart = Ban::new("binance", "binance.banned");
        assert_eq!(after_restart.until_in(now + 10_000, Some(&dir)), Some(now + 300_000));
        // Once the time has passed the ban is over and the file goes.
        let later = Ban::new("binance", "binance.banned");
        assert_eq!(later.until_in(now + 300_001, Some(&dir)), None);
        assert!(!dir.join("binance.banned").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn how_long_a_refusal_lasts() {
        let now = 1_796_988_000_000;
        let until = |r: Reply| match Ban::new("binance", "x").refuse(&r, now, None) {
            Error::Banned { until_ms, .. } => until_ms - now,
            other => panic!("{other:?}"),
        };
        // The text names a later time than the header: the later one counts.
        assert_eq!(until(refusal(418, Some(60), "IP banned until 1796988900000. Please")), 900_000);
        assert_eq!(until(refusal(429, Some(7), "")), 7_000);
        assert_eq!(until(refusal(429, None, "")), 120_000);
        assert_eq!(until(refusal(418, None, "<html>")), 3_600_000);
        assert_eq!(until(refusal(403, None, "<html>")), 600_000);
        // Never longer than a week, whatever the answer says.
        assert_eq!(until(refusal(418, Some(90 * 86_400), "")), LONGEST_BAN_MS);
        // A ban learned with no folder is written when the folder is known.
        let dir = temp("late");
        let ban = Ban::new("binance", "binance.banned");
        ban.refuse(&refusal(418, Some(120), ""), now, None);
        assert_eq!(ban.until_in(now + 5, Some(&dir)), Some(now + 120_000));
        assert!(dir.join("binance.banned").exists());
        // A second, shorter refusal does not shorten the wait, and says so.
        assert_eq!(ban.refuse(&refusal(429, Some(1), ""), now + 10, Some(&dir)), Error::Banned { venue: "binance".into(), until_ms: now + 120_000 });
        assert_eq!(ban.until_in(now + 20, Some(&dir)), Some(now + 120_000));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_pace_refuses_while_the_venue_asked_to_wait() {
        static L: Limiter = Limiter::new("lighter", 0, None, None);
        lock(&L.state).hold_until_ms = now_ms() + 30_000;
        let req = Req { url: "https://example.invalid/", body: None, cost: 0.0, gap_ms: 0 };
        let out = L.call(&req, || Ok(()), |_| Ok(()));
        assert!(matches!(out, Err(Error::Limited { ref venue, wait_ms }) if venue == "lighter" && wait_ms > 29_000), "{out:?}");
        // `check` refuses before anything else.
        let out = L.call(&req, || Err(Error::Banned { venue: "binance".into(), until_ms: 1 }), |_| Ok(()));
        assert!(matches!(out, Err(Error::Banned { .. })));
        let r = Reply { status: 429, body: vec![], retry_after: Some(5), used_weight: None };
        assert_eq!(L.body(r, "/p"), Err(Error::Limited { venue: "lighter".into(), wait_ms: 5_000 }));
        let r = Reply { status: 404, body: vec![], retry_after: None, used_weight: None };
        assert_eq!(L.body(r, "/p"), Err(Error::Http { status: 404, url_path: "/p".into() }));
        // a "too many" that names no time: a minute, or the venue's own stop
        let none = || Reply { status: 429, body: vec![], retry_after: None, used_weight: None };
        assert_eq!(L.body(none(), "/p"), Err(Error::Limited { venue: "lighter".into(), wait_ms: 60_000 }));
        static SHORT: Limiter = Limiter::holding("okx", 0, 2_500);
        assert_eq!(SHORT.body(none(), "/p"), Err(Error::Limited { venue: "okx".into(), wait_ms: 2_500 }));
        // a "too many" in an answer's body stops the calls the same way
        SHORT.hold(2_500);
        let out = SHORT.call(&req, || Ok(()), |_| Ok(()));
        assert!(matches!(out, Err(Error::Limited { ref venue, wait_ms }) if venue == "okx" && wait_ms > 2_000 && wait_ms <= 2_500), "{out:?}");
    }

    #[test]
    fn a_short_slow_down_is_waited_out_and_asked_again() {
        let limited = |ms: i64| Error::Limited { venue: "okx".into(), wait_ms: ms };
        // twice "too many", then the answer: two waits, a little longer than asked
        let (mut answers, mut waits) = (vec![Ok(7), Err(limited(900)), Err(limited(2_500))], Vec::new());
        assert_eq!(patient(|| answers.pop().unwrap(), |ms| waits.push(ms)), Ok(7));
        assert_eq!(waits, vec![2_750, 1_150]);
        // a third "too many" is the caller's to hear, and nothing was asked a fourth time
        let (mut calls, mut waits) = (0, Vec::new());
        let out: Result<(), Error> = patient(|| { calls += 1; Err(limited(2_500)) }, |ms| waits.push(ms));
        assert_eq!((out, calls, waits.len()), (Err(limited(2_500)), 3, 2));
        // a long wait is not slept through: the caller hears it at once
        let (mut calls, mut waits) = (0, Vec::<u64>::new());
        let out: Result<(), Error> = patient(|| { calls += 1; Err(limited(60_000)) }, |ms| waits.push(ms));
        assert_eq!((out, calls, waits.len()), (Err(limited(60_000)), 1, 0));
        // any other failure is not tried again
        let mut calls = 0;
        let out: Result<(), Error> = patient(|| { calls += 1; Err(Error::Offline("x".into())) }, |_| panic!("no wait"));
        assert_eq!((out, calls), (Err(Error::Offline("x".into())), 1));
    }
}
