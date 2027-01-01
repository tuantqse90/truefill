//! What every command shares: the folders, the open markets, failures, small JSON helpers.

use std::any::{Any, TypeId};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};
use truefill_core::{dataset, Data};
use truefill_data::Store;

use crate::jobs::Jobs;
use crate::worker::Workers;

/// A command that could not be done. `code` is for the screen to branch on, `message` is for the person.
#[derive(Debug, Clone)]
pub struct Fail {
    pub code: &'static str,
    pub message: String,
    pub detail: Value,
}

/// What a sentence calls the computer Truefill runs on. The screens have the same in app/src/ui/os.ts.
pub const HERE: &str = if cfg!(target_os = "macos") { "this Mac" } else { "this computer" };

pub type Res = Result<Value, Fail>;

impl Fail {
    pub fn new(code: &'static str, message: impl Into<String>) -> Fail { Fail { code, message: message.into(), detail: Value::Null } }
    pub fn with(mut self, detail: Value) -> Fail { self.detail = detail; self }
    pub fn json(&self) -> Value { json!({ "code": self.code, "message": self.message, "detail": self.detail }) }
}
/// The screen asked for something that makes no sense (a missing or wrong argument).
pub fn bad(message: impl Into<String>) -> Fail { Fail::new("bad_request", message) }
pub fn missing(message: impl Into<String>) -> Fail { Fail::new("not_found", message) }
pub fn failed(message: impl Into<String>) -> Fail { Fail::new("failed", message) }

impl From<std::io::Error> for Fail {
    fn from(e: std::io::Error) -> Fail {
        // 28 and 112: no room left, on a Mac or Linux and on Windows
        Fail::new("io", if matches!(e.raw_os_error(), Some(28 | 112)) { truefill_data::DISK_FULL.to_string() } else { e.to_string() })
    }
}
impl From<serde_json::Error> for Fail { fn from(e: serde_json::Error) -> Fail { Fail::new("json", e.to_string()) } }
impl From<truefill_data::Error> for Fail {
    fn from(e: truefill_data::Error) -> Fail {
        use truefill_data::Error as E;
        let code = match &e { E::Banned { .. } => "banned", E::Limited { .. } => "limited", E::Offline(_) => "offline", E::Http { .. } => "venue", E::Shape(_) => "venue", E::Io(_) => "io", _ => "failed" };
        Fail::new(code, e.to_string())
    }
}

/// Where things are. `root` is the app's own folder; nothing outside it is written.
#[derive(Clone, Debug)]
pub struct Config {
    pub root: PathBuf,
    /// The Python that runs bots: the one inside the app bundle, or a development environment.
    pub python: PathBuf,
    /// Extra folders for Python to import from (development only).
    pub pythonpath: Option<PathBuf>,
}

/// One market on one timeframe, as the screens name it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, serde::Deserialize)]
pub struct Key {
    pub venue: String,
    pub symbol: String,
    pub tf: String,
}

impl Key {
    pub fn id(&self) -> String { format!("{}/{}/{}", self.venue, self.symbol, self.tf) }
    /// A name safe for a file.
    pub fn file(&self) -> String { self.id().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect() }
}

/// One writer of the bars files in `cache/` at a time: the file, its mark and a second name for it belong together.
#[derive(Default)]
struct Sets(Mutex<()>);

/// Bars written for one run ([`Host::pin`]): the file goes when this does.
pub struct Pinned(PathBuf);
impl Pinned { pub fn path(&self) -> String { self.0.display().to_string() } }
impl Drop for Pinned { fn drop(&mut self) { let _ = std::fs::remove_file(&self.0); } }

pub struct Host {
    pub cfg: Config,
    pub store: Store,
    pub jobs: Jobs,
    pub workers: Workers,
    /// Markets read from the store: the store's stamp when it was read, a sum of what was read, the data.
    open: Mutex<HashMap<String, (u64, u64, Arc<Data>)>>,
    events: Mutex<(u64, VecDeque<Value>)>,
    states: Mutex<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>,
    seq: AtomicU64,
    notes: Mutex<()>,
}

pub fn now_ms() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0) }

/// A sum of everything in a dataset: times, prices, volume and every extra series with its name.
fn sum_of(d: &Data) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |x: u64| h = (h ^ x).wrapping_mul(0x0000_0100_0000_01b3);
    for t in &d.t { mix(*t as u64); }
    for s in [&d.o, &d.h, &d.l, &d.c, &d.v] { for x in s.iter() { mix(x.to_bits()); } }
    for (key, s) in &d.x {
        for b in key.bytes() { mix(b as u64); }
        for x in s.iter() { mix(x.to_bits()); }
    }
    h
}

impl Host {
    pub fn open(cfg: Config) -> std::io::Result<Arc<Host>> {
        for d in ["", "data", "bots", "indicators", "tests", "paper", "cache", "kept"] { std::fs::create_dir_all(cfg.root.join(d))?; }
        let h = Arc::new(Host {
            store: Store::open(cfg.root.join("data")), jobs: Jobs::default(), workers: Workers::new(&cfg), cfg,
            open: Mutex::new(HashMap::new()), events: Mutex::new((0, VecDeque::new())), states: Mutex::new(HashMap::new()), seq: AtomicU64::new(1), notes: Mutex::new(()),
        });
        h.sweep();
        crate::cmd::seed(&h);
        Ok(h)
    }

    /// The files of a run the app was closed in: nothing else in `cache/` begins with `run-`, and none runs for a day.
    fn sweep(&self) {
        for e in std::fs::read_dir(self.path("cache")).into_iter().flatten().filter_map(|e| e.ok()).filter(|e| e.file_name().to_string_lossy().starts_with("run-")) {
            let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|t| t.as_secs() > 86_400);
            if old { let _ = if e.path().is_dir() { std::fs::remove_dir_all(e.path()) } else { std::fs::remove_file(e.path()) }; }
        }
    }

    /// A folder or file under the app's own folder.
    pub fn path(&self, rel: &str) -> PathBuf { self.cfg.root.join(rel) }

    /// A short id, unique in this folder for good: time then a counter, in base 36.
    pub fn id(&self) -> String {
        let n = self.seq.fetch_add(1, Ordering::Relaxed);
        format!("{}{}", b36(now_ms() as u64), b36(n % 1296))
    }

    /// State one area keeps for the life of the app (paper bots, live feeds, …): one value per type.
    pub fn state<T: Default + Send + Sync + 'static>(&self) -> Arc<T> {
        let mut m = self.states.lock().unwrap();
        let a = m.entry(TypeId::of::<T>()).or_insert_with(|| Arc::new(T::default()) as Arc<dyn Any + Send + Sync>).clone();
        a.downcast::<T>().expect("state is stored by its own type")
    }

    // ---- markets
    /// The market named by `args.market` (`{venue, symbol, tf}`); the chart's market when none is named.
    pub fn key(&self, args: &Value) -> Result<Key, Fail> {
        let m = if args["market"].is_null() { crate::cmd::app::settings(self)["market"].clone() } else { args["market"].clone() };
        serde_json::from_value(m).map_err(|_| bad("market is {venue, symbol, tf}"))
    }
    /// The bars of a market with its funding and extra series, kept open until one of its files changes.
    pub fn data(&self, k: &Key) -> Result<Arc<Data>, Fail> { self.loaded(k).map(|x| x.1) }
    /// The data and a sum of everything in it.
    fn loaded(&self, k: &Key) -> Result<(u64, Arc<Data>), Fail> {
        // a longer timeframe built from a shorter one has no file of its own: its stamp is 0 and it is built again each time
        let stamp = self.store.stamp(&k.venue, &k.symbol, &k.tf);
        if let Some((s, sum, d)) = self.open.lock().unwrap().get(&k.id()) { if *s == stamp && stamp != 0 { return Ok((*sum, d.clone())); } }
        let d = Arc::new(self.store.data(&k.venue, &k.symbol, &k.tf).map_err(|e| match e {
            // the file is there (it has a stamp) and can not be read: a download is not what is missing
            truefill_data::Error::Io(why) if stamp != 0 => Fail::new("io", format!("The candles of {} {} could not be read: {why}.", k.symbol, k.tf)),
            truefill_data::Error::Io(_) => crate::cmd::market::not_here(k),
            e => e.into(),
        })?);
        if d.n == 0 { return Err(crate::cmd::market::not_here(k)); }
        let sum = sum_of(&d);
        self.open.lock().unwrap().insert(k.id(), (stamp, sum, d.clone()));
        Ok((sum, d))
    }
    pub fn market(&self, args: &Value) -> Result<(Key, Arc<Data>), Fail> {
        let k = self.key(args)?;
        let d = self.data(&k)?;
        Ok((k, d))
    }
    /// The market as a dataset file a bot's process can open. Written again when anything in it changed: a bar, a
    /// funding payment, a point of an extra series.
    pub fn dataset(&self, k: &Key) -> Result<PathBuf, Fail> {
        let sets = self.state::<Sets>();
        let _one = sets.0.lock().unwrap_or_else(|e| e.into_inner());
        let (sum, d) = self.loaded(k)?;
        self.set_file(k, sum, &d)
    }
    /// The bars `d` as a file of its own for one run, whatever happens to the market while it runs: a run asks for bars
    /// by number, and a page of older candles that arrives gives every bar another number. Gone with the answer.
    pub fn pin(&self, k: &Key, d: &Arc<Data>) -> Result<Pinned, Fail> {
        let p = self.path("cache").join(format!("run-{}.tfd", self.id()));
        let sets = self.state::<Sets>();
        let _one = sets.0.lock().unwrap_or_else(|e| e.into_inner());
        // the market's file holds these very bars: a second name for it costs nothing, and a newer file takes the first name only
        if let Some((sum, _)) = self.loaded(k).ok().filter(|(_, now)| Arc::ptr_eq(now, d)) {
            if std::fs::hard_link(self.set_file(k, sum, d)?, &p).is_ok() { return Ok(Pinned(p)); }
        }
        let p = Pinned(p);
        std::fs::write(&p.0, dataset::to_bytes(d, &crate::cmd::figures::meta(self, k, d)))?;
        Ok(p)
    }
    fn set_file(&self, k: &Key, sum: u64, d: &Data) -> Result<PathBuf, Fail> {
        let p = self.path("cache").join(format!("{}.tfd", k.file()));
        let meta = crate::cmd::figures::meta(self, k, d);
        let mark = format!("{}:{}:{}:{sum:x}:{meta}", d.n, d.t.first().copied().unwrap_or(0), d.t.last().copied().unwrap_or(0));
        let side = p.with_extension("mark");
        if p.exists() && std::fs::read_to_string(&side).ok().as_deref() == Some(mark.as_str()) { return Ok(p); }
        write_atomic(&p, &dataset::to_bytes(d, &meta))?;
        std::fs::write(&side, mark)?;
        Ok(p)
    }

    // ---- small files of the app's own
    /// A file that is there and can not be read (a disk fault, a hand that edited it) is put aside under a name of its
    /// own and the bell says so: the app goes on without it, and what was in it is still there to look at.
    pub fn read<T: DeserializeOwned>(&self, rel: &str) -> Option<T> {
        let p = self.path(rel);
        let bytes = std::fs::read(&p).ok()?;
        match serde_json::from_slice(&bytes) {
            Ok(v) => Some(v),
            // whole, but not what this version expects: another version's file stays where it is
            Err(_) if serde_json::from_slice::<serde::de::IgnoredAny>(&bytes).is_ok() => None,
            Err(_) => {
                let kept = p.with_extension(format!("damaged-{}", now_ms()));
                if std::fs::rename(&p, &kept).is_ok() && rel != NOTES {
                    let name = kept.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    self.emit("notify", json!({ "kind": "file", "tone": "dn", "icon": "warn", "title": format!("{} could not be read", what_is(rel)),
                        "text": format!("Truefill goes on without it. The file is kept as {name}"), "link": "settings" }));
                }
                None
            }
        }
    }
    pub fn write<T: Serialize>(&self, rel: &str, v: &T) -> Result<(), Fail> {
        let p = self.path(rel);
        if let Some(d) = p.parent() { std::fs::create_dir_all(d)?; }
        Ok(write_atomic(&p, &serde_json::to_vec(v)?)?)
    }

    // ---- things the window should hear about without asking (a job ended, a paper bot traded, a venue went quiet)
    /// Tell the screens something happened. An event of kind `notify` (`{title, text?, link?, icon?, tone?}`:
    /// `link` is a route such as `paper/abc`, `icon` an icon name or a market symbol, `tone` `up`, `dn` or `yel`) is
    /// also kept in the list the bell shows, across restarts.
    pub fn emit(&self, kind: &str, body: Value) {
        if kind == "notify" { self.remember(&body); }
        let mut e = self.events.lock().unwrap();
        e.0 += 1;
        let seq = e.0;
        e.1.push_back(json!({ "seq": seq, "t": now_ms(), "kind": kind, "body": body }));
        while e.1.len() > 500 { e.1.pop_front(); }
    }
    fn remember(&self, body: &Value) {
        let _g = self.notes.lock().unwrap();
        let mut list = self.read::<Vec<Value>>(NOTES).unwrap_or_default();
        let mut n = body.clone();
        if !n.is_object() { n = json!({ "title": body.as_str().unwrap_or("") }); }
        n["id"] = json!(self.id());
        n["t"] = json!(now_ms());
        n["read"] = json!(false);
        list.insert(0, n);
        list.truncate(200);
        let _ = self.write(NOTES, &list);
    }
    /// The bell's list, newest first; `read` marks one (`id`) or all of them as read.
    pub fn notes(&self, read: Option<&Value>) -> Value {
        let _g = self.notes.lock().unwrap();
        let mut list = self.read::<Vec<Value>>(NOTES).unwrap_or_default();
        if let Some(r) = read {
            for n in list.iter_mut() { if r.is_null() || r == &Value::Bool(true) || n["id"] == *r { n["read"] = json!(true); } }
            let _ = self.write(NOTES, &list);
        }
        let unread = list.iter().filter(|n| n["read"] == false).count();
        json!({ "list": list, "unread": unread })
    }
    pub fn events(&self, after: u64) -> Value {
        let e = self.events.lock().unwrap();
        json!({ "seq": e.0, "events": e.1.iter().filter(|x| x["seq"].as_u64().unwrap_or(0) > after).cloned().collect::<Vec<_>>() })
    }
}

fn b36(mut n: u64) -> String {
    let mut s = Vec::new();
    loop { s.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(n % 36) as usize]); n /= 36; if n == 0 { break; } }
    s.reverse();
    String::from_utf8(s).unwrap()
}

/// Write to a temporary file beside the target, then rename: a crash never leaves half a file.
/// The temporary name is this call's own, so two writers of one file never share it (the later rename wins).
/// The bell's own list: nothing can ring for it while it is being read.
const NOTES: &str = "notifications.json";

/// A file of the app in a person's words.
fn what_is(rel: &str) -> String {
    match rel {
        "settings.json" => "Your settings".into(),
        "recording.json" => "The list of recordings".into(),
        "alerts.json" | "crossings.json" => "Your alerts".into(),
        "tests/index.json" => "The list of saved tests".into(),
        "bots/.meta.json" => "The notes on your bots".into(),
        "published.json" => "The list of your published bots".into(),
        r if r.starts_with("tests/") => "A saved test".into(),
        r if r.starts_with("paper/") => "A paper bot".into(),
        r if r.starts_with("quotes/") => "A market making run".into(),
        r if r.starts_with("optimise/") => "An optimise run".into(),
        r if r.starts_with("fills/") => "A true fill result".into(),
        r if r.starts_with("brought/") => "A list of trades you brought".into(),
        r => r.to_string(),
    }
}

pub fn write_atomic(p: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static CALL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = CALL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = p.with_extension(format!("tmp{}-{n}", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, p).inspect_err(|_| { let _ = std::fs::remove_file(&tmp); })
}

/// Write a file only its owner can read, whole or not at all.
pub(crate) fn write_private(p: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = p.with_extension(format!("tmp{}", std::process::id()));
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    { use std::os::unix::fs::OpenOptionsExt; o.mode(0o600); }
    let mut f = o.open(&tmp)?;
    #[cfg(unix)]
    { use std::os::unix::fs::PermissionsExt; f.set_permissions(std::fs::Permissions::from_mode(0o600))?; }
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, p)
}

#[cfg(test)]
mod write_tests {
    /// Many writers of one file at once: every write succeeds and the file is one writer's whole text.
    #[test]
    fn many_writers_of_one_file() {
        let dir = std::env::temp_dir().join(format!("truefill-write-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("one.json");
        let hs: Vec<_> = (0..16).map(|k| { let p = p.clone(); std::thread::spawn(move || { for _ in 0..50 { super::write_atomic(&p, format!("{k}").repeat(4000).as_bytes()).unwrap(); } }) }).collect();
        for h in hs { h.join().unwrap(); }
        let s = std::fs::read_to_string(&p).unwrap();
        assert!(s.len() == 4000 || s.len() == 8000, "a whole text, got {} bytes", s.len());
        let first = &s[..if s.len() == 8000 { 2 } else { 1 }];
        assert_eq!(s, first.repeat(4000));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no temporary file is left");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

// ---- reading arguments
pub fn str_of<'a>(a: &'a Value, k: &str) -> Result<&'a str, Fail> { a[k].as_str().ok_or_else(|| bad(format!("{k} is missing"))) }
pub fn num_of(a: &Value, k: &str) -> Result<f64, Fail> { a[k].as_f64().ok_or_else(|| bad(format!("{k} is missing"))) }
pub fn num_or(a: &Value, k: &str, d: f64) -> f64 { a[k].as_f64().unwrap_or(d) }
pub fn int_or(a: &Value, k: &str, d: usize) -> usize { a[k].as_u64().map(|x| x as usize).unwrap_or(d) }
pub fn flag(a: &Value, k: &str) -> bool { a[k].as_bool().unwrap_or(false) }

/// A file name the person typed, made safe: letters, digits, `_`, `-`, one `.py` at the end. Never a path.
pub fn safe_name(name: &str, ext: &str) -> Result<String, Fail> {
    let stem = name.trim().trim_end_matches(ext);
    let ok = !stem.is_empty() && stem.len() <= 64 && stem.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') && !stem.starts_with('-');
    if !ok { return Err(bad("A name has only A to Z, digits, _ and -, at most 64 of them, and does not begin with -.")); }
    Ok(format!("{stem}{ext}"))
}
