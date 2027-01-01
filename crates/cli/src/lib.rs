//! `truefill`, the command line of the Truefill program: a bot tested on a CSV of candles, and trades priced on a real
//! order book, without the window. Every figure comes from the host the app's window talks to (`truefill_host::dispatch`):
//! the CSV is read by Import CSV (`market.import`), the bot runs in the app's Python (`test.start`), and the trades are
//! priced by Bring trades (`bring.*`, see `fill.rs`), so the same file and the same settings give the app's figure.
//!
//! Each run works in a temporary folder of its own and deletes it at the end (a folder that a run stopped with Ctrl-C
//! left behind goes at the next start): the app's data folder is never opened (the app may be open meanwhile) and
//! nothing is kept. A test sends nothing and downloads nothing; a true fill asks OKX (and Binance, for candles) and reads the
//! public files of the days it names first, only with `--yes`. The bot is a program with the person's rights, here as in the
//! app, and what it prints goes to the messages.
//!
//! Exit codes: 0 a result; 1 no result (the bot made a mistake or no trade, it stopped when a part of the days ran alone, no
//! trade has a price, a day could not be read or was not (no `--yes`), the test broke off, the answer could not be written); 2 a
//! file or an option is wrong. No fault ends as 0.
//!
//! The same code answers inside the app: Truefill's own program is this command when it is called by the name `truefill` (a link
//! to it) or with one of the command's words (`asked`), so whoever has the app has the command, with the app's own Python.

use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Map, Value};
use truefill_host::{dispatch, Config, Host};

mod fill;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub const HELP: &str = "truefill, the command line of the Truefill program

  truefill test <bot.py> --data <candles.csv>     test a bot on a CSV of candles
  truefill test <bot.py> --data <candles.csv> --fill
                                                  then price its trades on OKX's order book
  truefill fill <trades>                          the same for the list of trades of a test you ran elsewhere

The candles: a CSV of time, open, high, low, close and volume, named in its first line or in that order, with
commas, semicolons or tabs, bars of 1, 5 or 15 minutes, 1 or 4 hours, or 1 day.
A time that carries no zone is read as UTC. A CSV has no funding: a position is held for free. The first 300 candles are
not traded: they warm the indicators up.

  --set name=value     change a parameter of the bot (once for each)
  --cash 10000         the deposit
  --fee 0.05%          the taker fee of a side (a CSV is tested at 0.028% unless you say another)
  --leverage 1         every order is this many times the size the bot asks for
  --name Class         the bot, when its file has several
  --python <path>      the Python that runs the bot, with the Truefill library in it
                       (else TRUEFILL_PYTHON, else the app's own, else python3)

The trades: a CSV with entry_time, entry_price, exit_time, exit_price and size (side, fee, reason and symbol if you have
them), or the file of backtesting.py, Freqtrade, vectorbt, TradingView or this program's own report. The size is in
coins. Without a side a trade is a long, or a short when its size is below zero.

  --market SOL         the coin of OKX's perpetual, or which market of a file that holds several (else what the file
                       says, or a coin in capitals in its name: SOL_1H.csv)
  --days 28            the newest 28 days (as in the app), 90, or all. After a bot's test the newest are its unseen days
  --yes                read the days. Without it the command says how many trades OKX has the book for and how much
                       it would download, and stops there
  --zone +7            the clock of the trades' times, when the file does not say it and its prices do not either
  --slippage yes       whether your test added slippage (yes or no), when the command asks
  --trades             a line for each trade of the days that were read

OKX sends the book, one file a day. Each file is read, then dropped. A trade the book can not speak for gets no figure,
and none is guessed. To know whose prices they are, OKX and Binance are asked for the candles around a list's trades, and
for a bot's test OKX first, Binance when they are not OKX's.

  --json               print one JSON object: the whole answer. The lines of text go to the messages (stderr)

Only the .py files directly beside the bot come with it: no folders and no data files. What the bot prints goes to the
messages (stderr), its last lines.

A test sends nothing and downloads nothing by itself. A run works in a folder of its own and deletes it at the end (one
stopped with Ctrl-C is deleted by the next run, on Windows after a day), and the app's folder is never opened. The bot is
another matter: it runs like any program on this computer, with your rights. It can open files and use the network, so
read a bot from somebody else first.

Exit codes: 0 a result. 1 no result: the bot made a mistake or no trade, it stopped when the unseen days ran alone, no
trade has a price, a day could not be read or was not (no --yes), the test broke off, or the answer could not be written.
2 a file or an option is wrong.
";

/// What a run says: its answer, and its messages.
pub struct Io<'a> {
    pub out: &'a mut dyn Write,
    pub err: &'a mut dyn Write,
    /// The messages go to a terminal: a job's progress is shown on one line.
    pub live: bool,
}

/// Why a run stopped, and its exit code.
struct Stop(i32, String);
type R<T> = Result<T, Stop>;
fn wrong(m: impl Into<String>) -> Stop { Stop(2, m.into()) }

/// The whole program: its arguments, the terminal it was started in, and the exit code.
pub fn program(argv: &[String]) -> i32 {
    let (mut out, mut err) = (std::io::stdout(), std::io::stderr());
    let live = err.is_terminal();
    run(argv, &mut Io { out: &mut out, err: &mut err, live })
}

/// The app's program was started as the command: under the name `truefill`, which is a link somebody made to it (Homebrew
/// does), or with one of the command's words first. `argv` begins with the program's own name. Anything else opens the window.
pub fn asked(argv: &[String]) -> bool {
    let name = argv.first().and_then(|p| Path::new(p).file_name()).and_then(|n| n.to_str()).unwrap_or("");
    name.eq_ignore_ascii_case("truefill") || matches!(argv.get(1).map(String::as_str), Some("test" | "fill" | "help" | "-h" | "--help" | "-V" | "--version"))
}

/// What was asked on the command line.
#[derive(Default)]
struct Args {
    cmd: String,
    file: Option<String>,
    data: Option<String>,
    set: Map<String, Value>,
    /// Each `--set` as it was written.
    raw: Vec<(String, String)>,
    cash: Option<f64>,
    fee: Option<f64>,
    lev: Option<f64>,
    name: Option<String>,
    json: bool,
    python: Option<PathBuf>,
    /// `test --fill`: price the test's trades as well.
    fill: bool,
    want: fill::Want,
    /// The options given, to refuse one that belongs to the other command.
    given: Vec<String>,
}

/// The answer's way out, which remembers the first write that failed: a full disk behind `> result.json`, or a reader
/// that went away.
struct Sure<'a> { w: &'a mut dyn Write, bad: Option<std::io::Error> }
impl Sure<'_> {
    fn note<T>(&mut self, r: std::io::Result<T>) -> std::io::Result<T> {
        if let Err(e) = &r { if self.bad.is_none() && e.kind() != std::io::ErrorKind::Interrupted { self.bad = Some(std::io::Error::new(e.kind(), e.to_string())); } }
        r
    }
}
impl Write for Sure<'_> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> { let r = self.w.write(b); self.note(r) }
    fn flush(&mut self) -> std::io::Result<()> { let r = self.w.flush(); self.note(r) }
}

/// One command, and its exit code. An answer that did not get out whole is not a 0.
pub fn run(argv: &[String], io: &mut Io) -> i32 {
    let mut out = Sure { w: &mut *io.out, bad: None };
    let code = answer(argv, &mut Io { out: &mut out, err: &mut *io.err, live: io.live });
    let _ = out.flush();
    let Some(e) = out.bad else { return code };
    // who reads only the first lines (`| head`) closes the pipe on purpose: the exit code says it, no message
    if e.kind() != std::io::ErrorKind::BrokenPipe { let _ = writeln!(io.err, "The answer could not be written: {e}."); }
    if code == 0 { 1 } else { code }
}

fn answer(argv: &[String], io: &mut Io) -> i32 {
    let first = argv.first().map(String::as_str).unwrap_or("");
    if matches!(first, "" | "-h" | "--help" | "help") {
        let _ = io.out.write_all(HELP.as_bytes());
        return if first.is_empty() { 2 } else { 0 };
    }
    if matches!(first, "-V" | "--version") {
        let _ = writeln!(io.out, "truefill {VERSION}, the Truefill program's command: a bot tested on a CSV of candles, trades priced on a real order book. The Python library's own is python -m truefill.");
        return 0;
    }
    let json_out = argv.iter().any(|a| a == "--json");
    let mut doc = json!({});
    let code = match parse(argv).and_then(|a| if a.cmd == "fill" { fill::list(&a, io, &mut doc) } else { go(&a, io, &mut doc) }) {
        Ok(()) => 0,
        Err(Stop(code, m)) => {
            let _ = writeln!(io.err, "{}", clean(&m));
            if json_out { doc["error"] = json!({ "code": code, "message": m }); }
            code
        }
    };
    if json_out { let _ = writeln!(io.out, "{doc}"); }
    code
}

// ---- the command line

fn number(flag: &str, v: &str) -> R<f64> {
    v.trim().replace([',', '$'], "").parse::<f64>().ok().filter(|x| x.is_finite()).ok_or_else(|| wrong(format!("{flag} takes a number, not {v}.")))
}

/// `50%` is a half; anything else as written: a whole number, a number, true or false, or a word.
fn value(v: &str) -> Value {
    let v = v.trim();
    if let Some(p) = v.strip_suffix('%').and_then(|p| p.trim().parse::<f64>().ok()) { return json!(p / 100.0); }
    if let Ok(i) = v.parse::<i64>() { return json!(i); }
    if let Ok(x) = v.parse::<f64>() { return json!(x); }
    match v { "true" | "True" => json!(true), "false" | "False" => json!(false), _ => json!(v) }
}

fn parse(argv: &[String]) -> R<Args> {
    let mut a = Args { cmd: argv[0].clone(), ..Args::default() };
    if a.cmd != "test" && a.cmd != "fill" { return Err(wrong(format!("There is no command {}: truefill test or truefill fill (truefill --help).", a.cmd))); }
    let mut it = argv[1..].iter();
    while let Some(arg) = it.next() {
        let (flag, inline) = match arg.split_once('=') { Some((f, v)) if f.starts_with("--") => (f, Some(v.to_string())), _ => (arg.as_str(), None) };
        let mut val = |flag: &str| -> R<String> { inline.clone().or_else(|| it.next().cloned()).ok_or_else(|| wrong(format!("{flag} needs a value."))) };
        if flag.starts_with("--") { a.given.push(flag.to_string()); }
        match flag {
            "--data" => a.data = Some(val(flag)?),
            "--set" => {
                let kv = val(flag)?;
                let (k, v) = kv.split_once('=').filter(|(k, _)| !k.trim().is_empty()).ok_or_else(|| wrong(format!("--set takes name=value, not {kv}.")))?;
                // nan and inf have no place in a setting: they reached the bot as None, and the mistake looked like the bot's
                let x = value(v);
                if x.is_null() { return Err(wrong(format!("--set {} takes a number or a word, not {}.", k.trim(), v.trim()))); }
                a.set.insert(k.trim().to_string(), x);
                a.raw.push((k.trim().to_string(), v.trim().to_string()));
            }
            "--cash" => { let x = number(flag, &val(flag)?)?; if x <= 0.0 { return Err(wrong("The deposit is more than zero.")); } a.cash = Some(x); }
            "--fee" => {
                let v = val(flag)?;
                let x = match v.trim().strip_suffix('%') { Some(p) => number(flag, p)? / 100.0, None => number(flag, &v)? };
                if !(0.0..0.01).contains(&x) { return Err(wrong(format!("A fee is a share of each order, below 1%: 0.05% or 0.0005, not {v}."))); }
                a.fee = Some(x);
            }
            "--leverage" => a.lev = Some(number(flag, val(flag)?.trim_end_matches(['x', 'X']))?),
            "--name" => a.name = Some(val(flag)?),
            "--python" => a.python = Some(PathBuf::from(val(flag)?)),
            "--fill" if inline.is_some() => return Err(wrong("--fill takes no value: it prices the trades of this test. A list of trades is truefill fill trades.csv.")),
            // `--yes=no` would read the days all the same
            "--yes" | "--trades" | "--json" if inline.is_some() => return Err(wrong(format!("{flag} takes no value: give it or leave it out."))),
            "--fill" => a.fill = true,
            "--market" => a.want.market = Some(val(flag)?.trim().to_string()).filter(|m| !m.is_empty()),
            "--days" => a.want.days = fill::days(&val(flag)?)?,
            "--zone" => a.want.zone = Some(fill::zone(&val(flag)?)?),
            "--slippage" => a.want.slip = Some(match val(flag)?.trim() { "yes" => true, "no" => false, v => return Err(wrong(format!("--slippage is yes or no, not {v}."))) }),
            "--yes" => a.want.yes = true,
            "--trades" => a.want.trades = true,
            "--json" => a.json = true,
            f if f.starts_with('-') && f.len() > 1 => return Err(wrong(format!("There is no option {f} (truefill --help)."))),
            _ if a.file.is_none() => a.file = Some(arg.clone()),
            _ => return Err(wrong(format!("One file at a time: {} and {arg}.", a.file.as_deref().unwrap_or("")))),
        }
    }
    const FILL: [&str; 5] = ["--market", "--days", "--yes", "--trades", "--fill"];
    const LIST: [&str; 2] = ["--zone", "--slippage"];
    const TEST: [&str; 7] = ["--data", "--set", "--cash", "--fee", "--leverage", "--name", "--python"];
    let has = |list: &[&str]| a.given.iter().find(|g| list.contains(&g.as_str())).cloned();
    if a.cmd == "fill" {
        if let Some(f) = has(&TEST) { return Err(wrong(format!("{f} belongs to a test of a bot: truefill test my_bot.py --data candles.csv --fill."))); }
        if a.fill { return Err(wrong("--fill belongs to a test of a bot. A list of trades is truefill fill trades.csv.")); }
    } else {
        if let Some(f) = has(&LIST) { return Err(wrong(format!("{f} belongs to a list of trades: truefill fill trades.csv."))); }
        if !a.fill { if let Some(f) = has(&FILL) { return Err(wrong(format!("{f} goes with --fill, which prices the test's trades on OKX's order book."))); } }
    }
    Ok(a)
}

// ---- the host

/// The run's own folder, deleted at the end. The host is stopped first: its bot processes end with it.
struct Run { h: Arc<Host>, _folder: Folder }
struct Folder(PathBuf);
impl Drop for Folder { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
impl Drop for Run { fn drop(&mut self) { self.h.workers.stop(); } }

/// The Python that runs bots: the one asked for, else `TRUEFILL_PYTHON`, else the app's own (Truefill.app keeps it in
/// Contents/Resources beside Contents/MacOS, the Linux app in /usr/lib/Truefill; a folder may keep it beside bin/), else
/// python3 on the PATH. The program itself may have been started through a link (Homebrew's bin/truefill), and macOS gives the
/// link's path: what it leads to is looked beside, not the link.
fn python(a: &Args) -> PathBuf {
    if let Some(p) = &a.python { return from_here(p.clone()); }
    if let Some(p) = std::env::var_os("TRUEFILL_PYTHON") { return from_here(PathBuf::from(p)); }
    let rel = if cfg!(windows) { "python/python.exe" } else { "python/bin/python3" };
    let me = std::env::current_exe().ok().map(|e| std::fs::canonicalize(&e).unwrap_or(e));
    if let Some(dir) = me.as_deref().and_then(Path::parent) {
        for base in [dir.join("../Resources"), dir.join("../lib/Truefill"), dir.join(".."), dir.to_path_buf()] {
            if base.join(rel).is_file() { return base.join(rel); }
        }
    }
    PathBuf::from(if cfg!(windows) { "python" } else { "python3" })
}

/// A path as the person's folder has it (`.venv/bin/python`): the bot's process starts in the run's folder, where it would
/// lead nowhere. A bare name (`python3`) is looked for on the PATH. The link itself, not what it points to: a venv is known by it.
fn from_here(p: PathBuf) -> PathBuf {
    if p.components().count() < 2 { return p; }
    std::path::absolute(&p).unwrap_or(p)
}

/// `bot`: this run needs a Python that runs bots. A list of trades is priced without one.
fn open(a: &Args, bot: bool) -> R<Run> {
    let py = python(a);
    // with the bot worker's environment (worker.rs): without PYTHONSAFEPATH a truefill.py or json.py in the folder the
    // person stands in ran here, and nothing is written into the app's own Python (its signature)
    let has = !bot || Command::new(&py).args(["-c", "import truefill"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .env("PYTHONSAFEPATH", "1").env("PYTHONDONTWRITEBYTECODE", "1").env_remove("PYTHONHOME").env_remove("PYTHONSTARTUP").env_remove("PYTHONPATH")
        .status().is_ok_and(|s| s.success());
    if !has { return Err(wrong(format!("{} can not run a bot: it is not there, or the Truefill library is not in it. Give --python, a Python with the library.", py.display()))); }
    let root = own_folder(&from_here(std::env::temp_dir())).map_err(|e| wrong(format!("A folder for this run could not be made in {}: {e}.", std::env::temp_dir().display())))?;
    let folder = Folder(root.clone());
    sweep(&std::env::temp_dir(), &root);
    let h = Host::open(Config { root, python: py, pythonpath: None }).map_err(|e| wrong(format!("A folder for this run could not be made: {e}.")))?;
    Ok(Run { h, _folder: folder })
}

/// A folder nobody else has: the process, the time and a number of its own. The clock counts microseconds, and two runs of
/// one process began in the same one (seen in the tests): they shared a folder, and the first to end deleted it under the
/// other. So one that is there already is refused, not taken. The bot and its candles are copied into it, and on a Linux server
/// every user shares /tmp: only its owner may look inside.
fn own_folder(tmp: &Path) -> std::io::Result<PathBuf> {
    static RUNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_micros()).unwrap_or(0);
    let p = tmp.join(format!("truefill-run-{}-{stamp}-{}", std::process::id(), RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let mut b = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(&p)?;
    Ok(p)
}

/// The run folders of runs that are gone. Ctrl-C ends the process without its `Drop`, so its folder stays: each folder
/// names the process that made it, and one whose process is not there any more is deleted at the next start. Only a folder of
/// this user (`mine`, this run's own, says who that is), and never what a link leads to.
fn sweep(tmp: &Path, mine: &Path) {
    let me = std::process::id();
    for e in std::fs::read_dir(tmp).into_iter().flatten().flatten() {
        let name = e.file_name();
        let Some(pid) = name.to_str().and_then(|n| n.strip_prefix("truefill-run-")).and_then(|r| r.split('-').next()).and_then(|p| p.parse::<u32>().ok()) else { continue };
        if pid != me && e.metadata().is_ok_and(|m| m.is_dir() && same_owner(&m, mine)) && gone(pid, &e) { let _ = std::fs::remove_dir_all(e.path()); }
    }
}

#[cfg(unix)]
fn same_owner(m: &std::fs::Metadata, mine: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(mine).is_ok_and(|x| x.uid() == m.uid())
}

#[cfg(not(unix))]
fn same_owner(_: &std::fs::Metadata, _: &Path) -> bool { true }

/// `kill -0` only asks whether the process is there (and ours: a process of another user is not the run that made
/// this user's folder). Linux says it in /proc, and a small server or container has no `kill` program at all.
#[cfg(unix)]
fn gone(pid: u32, _: &std::fs::DirEntry) -> bool {
    if cfg!(target_os = "linux") && Path::new("/proc/self").exists() { return !Path::new(&format!("/proc/{pid}")).exists(); }
    Command::new("kill").args(["-0", &pid.to_string()]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| !s.success())
}

/// No cheap question for a process here: a folder untouched for a day.
#[cfg(not(unix))]
fn gone(_: u32, e: &std::fs::DirEntry) -> bool {
    e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d > Duration::from_secs(86_400))
}

/// The host as `fill.rs` and the tests see it: a command and its arguments, then its answer or its error's code and words.
type Ask<'a> = dyn Fn(&str, Value) -> Result<Value, (String, String)> + 'a;

/// What the host answers, or its error's code and words.
fn call(h: &Arc<Host>, cmd: &str, args: Value) -> Result<Value, (String, String)> {
    let v = dispatch(h, cmd, args);
    if v["ok"] == true { return Ok(v["result"].clone()); }
    Err((v["error"]["code"].as_str().unwrap_or("").to_string(), v["error"]["message"].as_str().unwrap_or("Truefill could not do that.").to_string()))
}

/// A job's answer once it ended; its progress meanwhile, on one line of a terminal.
fn wait(ask: &Ask, id: &str, io: &mut Io, show: &dyn Fn(&Value) -> Option<String>) -> Result<Value, (String, String)> {
    let mut shown = String::new();
    let out = loop {
        let j = ask("job.get", json!({ "id": id }))?;
        match j["state"].as_str() {
            Some("running") => {
                if let Some(s) = show(&j["progress"]).filter(|s| io.live && *s != shown) {
                    let _ = write!(io.err, "\r\x1b[K{s}");
                    let _ = io.err.flush();
                    shown = s;
                }
                std::thread::sleep(Duration::from_millis(150));
            }
            Some("done") => break Ok(j["result"].clone()),
            Some("cancelled") => break Err(("cancelled".into(), "Stopped.".into())),
            _ => break Err((j["error"]["code"].as_str().unwrap_or("").to_string(), j["error"]["message"].as_str().unwrap_or("It failed.").to_string())),
        }
    };
    if !shown.is_empty() { let _ = write!(io.err, "\r\x1b[K"); }
    out
}

// ---- what is printed

/// A line for a person: the answer itself, unless the answer is JSON, then on the messages.
fn say(io: &mut Io, json: bool, line: impl AsRef<str>) {
    let w: &mut dyn Write = if json { &mut *io.err } else { &mut *io.out };
    let _ = writeln!(w, "{}", clean(line.as_ref()));
}

/// A reason or a market's name comes out of a file somebody else may have written. In a terminal a control character can write over
/// the lines above, and a mark that turns the direction can show a word as another: neither is printed.
fn clean(s: &str) -> String {
    s.chars().map(|c| if (c.is_control() && c != '\n') || matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') { ' ' } else { c }).collect()
}

fn group(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() { if i > 0 && (s.len() - i) % 3 == 0 { out.push(','); } out.push(c); }
    out
}

pub fn usd(x: f64) -> String {
    let cents = (x.abs() * 100.0).round() as u64;
    format!("{}${}.{:02}", if x < 0.0 && cents > 0 { "-" } else { "+" }, group(cents / 100), cents % 100)
}

/// `2026-03-01 14:00` of a time in ms UTC (Howard Hinnant's civil-from-days).
pub fn when(ms: i64) -> String {
    let (days, rest) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + (m <= 2) as i64;
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", rest / 3_600_000, rest / 60_000 % 60)
}

fn bars_of(tf: &str) -> &str {
    match tf { "1m" => "1 minute", "5m" => "5 minutes", "15m" => "15 minutes", "1h" => "1 hour", "4h" => "4 hours", "1d" => "1 day", t => t }
}

fn n(v: &Value) -> u64 { v.as_u64().unwrap_or(0) }
fn f(v: &Value) -> f64 { v.as_f64().unwrap_or(0.0) }
fn plural(k: u64, one: &str, many: &str) -> String { format!("{} {}", group(k), if k == 1 { one } else { many }) }

/// Lines a reader left out, and the first of them with why.
fn left_out(skipped: u64, first_bad: &Value, what: &str) -> Option<String> {
    if skipped == 0 { return None; }
    let why = first_bad["why"].as_str().unwrap_or("");
    let at = match first_bad["line"].as_u64() { Some(k) => format!(" Line {k}: {why}."), None if !why.is_empty() => format!(" {}{}.", why[..1].to_uppercase(), &why[1..]), None => String::new() };
    Some(format!("{} not {what} and {} left out.{at}", plural(skipped, "line is", "lines are"), if skipped == 1 { "was" } else { "were" }))
}

/// How many of the lines a bot printed are shown.
const PRINTED: usize = 20;

/// What the bot printed, its last lines, on the messages: the answer stays clean for who reads it by program.
fn printed(io: &mut Io, v: &Value) {
    let lines: Vec<&str> = v.as_str().unwrap_or("").lines().collect();
    let last = &lines[lines.len().saturating_sub(PRINTED)..];
    if last.iter().all(|l| l.trim().is_empty()) { return; }
    let _ = writeln!(io.err, "{}", if last.len() < lines.len() { format!("The bot printed, its last {PRINTED} lines:") } else { "The bot printed:".into() });
    for l in last { let _ = writeln!(io.err, "  {l}"); }
}

// ---- truefill test

fn go(a: &Args, io: &mut Io, doc: &mut Value) -> R<()> {
    let file = a.file.as_deref().ok_or_else(|| wrong("Which bot? truefill test my_bot.py --data candles.csv"))?;
    if !Path::new(file).is_file() { return Err(wrong(format!("There is no file {file}."))); }
    let bot = Path::new(file);
    if bot.extension().and_then(|e| e.to_str()) != Some("py") { return Err(wrong(format!("{file} is not a Python file: a bot is a .py file."))); }
    let data = a.data.as_deref().ok_or_else(|| wrong("Which candles? Give --data, a CSV of candles."))?;
    if !Path::new(data).is_file() { return Err(wrong(format!("There is no file {data}."))); }
    if data.to_ascii_lowercase().ends_with(".tfd") { return Err(wrong(format!("{data} is a dataset the app wrote. This command reads a CSV of candles; python -m truefill test reads a .tfd."))); }
    let text = text_of(data, "a CSV of candles")?;
    let run = open(a, true)?;
    let h = &run.h;
    let ask = |cmd: &str, args: Value| call(h, cmd, args);
    let name = place_bot(h, bot)?;
    // the bots of the file and their parameters, as the app lists them: a bot or a parameter that is not there, or a
    // share written as a whole number, is a wrong option (2), said before the test. A file that does not load says so
    // in the test, as the bot's mistake (1).
    let about = call(h, "bots.describe", json!({ "file": name })).unwrap_or(Value::Null);
    let bots: Vec<Value> = about["bots"].as_array().cloned().unwrap_or_default();
    let chosen: Option<&Value> = match &a.name {
        Some(x) if !bots.is_empty() => Some(bots.iter().find(|b| b["name"] == x.as_str())
            .ok_or_else(|| wrong(format!("{file} has no bot called {x}: it has {}.", list(bots.iter().filter_map(|b| b["name"].as_str())))))?),
        _ => bots.first(),
    };
    if let Some(b) = chosen {
        let (who, ps) = (b["name"].as_str().unwrap_or("The bot"), b["params"].as_array().cloned().unwrap_or_default());
        for (k, raw) in &a.raw {
            let Some(p) = ps.iter().find(|p| p["name"] == k.as_str()) else {
                return Err(wrong(if ps.is_empty() { format!("{who} has no parameters: --set {k} has nothing to change.") }
                    else { format!("{who} has no parameter called {k}: it has {}.", list(ps.iter().filter_map(|p| p["name"].as_str()))) }));
            };
            // the app sends a share as a plain number (0.1 is 10%), so the sign is asked for here, from 1 on: 1 is what a
            // person writes for one percent, and who means 100% writes 100%
            if let Some(x) = value(raw).as_f64().filter(|x| p["percent"] == true && !raw.ends_with('%') && x.abs() >= 1.0) {
                return Err(wrong(format!("{k} is a share, and {raw} is {}%. Write the sign: {k}={raw}%", trim(x * 100.0))));
            }
        }
    }

    let r = call(h, "market.import", json!({ "name": file_name(data), "text": text })).map_err(|(_, m)| wrong(format!("{data}: {m}")))?;
    let bars = n(&r["bars"]);
    say(io, a.json, format!("{data}: {} of {}, {} to {} UTC", plural(bars, "candle", "candles"), bars_of(r["tf"].as_str().unwrap_or("")), when(r["first"].as_i64().unwrap_or(0)), when(r["last"].as_i64().unwrap_or(0))));
    if n(&r["missing"]) > 0 { say(io, a.json, format!("{} missing, in {}.", plural(n(&r["missing"]), "candle is", "candles are"), plural(n(&r["gaps"]), "gap", "gaps"))); }
    if let Some(l) = left_out(n(&r["skipped"]), &r["first_bad"], "candles") { say(io, a.json, l); }
    if n(&r["repeated"]) > 0 {
        let (k, other) = (n(&r["repeated"]), n(&r["changed"]));
        say(io, a.json, format!("{} the time of another line{}: the later line counts.{}", plural(k, "line has", "lines have"),
            if other > 0 { format!(", {} with other prices", group(other)) } else { String::new() }, if other > 0 { " A file holds one market: are there two in it?" } else { "" }));
    }
    doc["candles"] = r.clone();

    let mut args = json!({ "file": name, "market": r["market"], "save": true });
    if !a.set.is_empty() { args["params"] = Value::Object(a.set.clone()); }
    if let Some(x) = a.cash { args["cap"] = json!(x); }
    if let Some(x) = a.fee { args["fee"] = json!(x); }
    if let Some(x) = a.lev { args["lev"] = json!(x); }
    if let Some(x) = &a.name { args["name"] = json!(x); }
    let job = call(h, "test.start", args).map_err(|(_, m)| wrong(if m.contains("no bars to trade") { format!("{data} holds {}: {m}.", plural(bars, "candle", "candles")) } else { m }))?;
    let res = wait(&ask, job["job"].as_str().unwrap_or(""), io, &|p| {
        let (done, total) = (f(&p["done"]), f(&p["total"]));
        (total > 0.0).then(|| format!("testing  {:.0}%  {} trades", 100.0 * done / total, n(&p["trades"])))
    }).map_err(|(_, m)| Stop(1, m))?;
    if !res["error"].is_null() {
        printed(io, &res["printed"]);
        doc["printed"] = res["printed"].clone();
        return Err(Stop(1, mistake(&res["error"], file, &name)));
    }
    let t = call(h, "test.get", json!({ "id": res["id"] })).map_err(|(_, m)| Stop(1, m))?;
    let all = &t["all"];
    printed(io, &t["printed"]);
    // the sentence the report and the Python command show too: why there is no trade, or orders that did nothing (#932).
    // A test without a trade is no result, so a script that runs this sees it as well: exit code 1
    let note = all["note"].as_str().filter(|x| !x.is_empty());
    if n(&all["n"]) == 0 {
        doc["test"] = t.clone();
        return Err(Stop(1, note.unwrap_or("The bot made no trade.").to_string()));
    }
    let lev = t["lev"].as_f64().unwrap_or(1.0);
    let sides = format!(" ({} long, {} short)", group(n(&t["sides"]["long"]["n"])), group(n(&t["sides"]["short"]["n"])));
    say(io, a.json, format!("{}  {}  {}{sides}", t["bot"]["name"].as_str().unwrap_or(&name), usd(f(&all["net"])), plural(n(&all["n"]), "trade", "trades")));
    say(io, a.json, format!("won {:.0}%   worst drop {:.1}%   Sharpe {:.2}   fees {} at {}% a side{}", f(&all["win"]) * 100.0, f(&all["dd"]) * 100.0, f(&all["sharpe"]),
        usd(f(&t["money"]["fees"])).trim_start_matches('+'), trim(f(&t["fee"]) * 100.0), if lev == 1.0 { String::new() } else { format!("   leverage {}x", trim(lev)) }));
    if let Some(x) = note { say(io, a.json, x); }
    // the report's two warnings about sizes, in its words
    if let Some(k) = t["tiny"].as_u64().filter(|k| *k > 0) {
        say(io, a.json, format!("{} of $1 or less: a plain number is dollars, so buy(0.5) buys half a dollar. Half the balance is buy(\"50%\").", plural(k, "order", "orders")));
    }
    if t["larger"].is_object() {
        say(io, a.json, format!("{} larger than the balance, up to {}x: filled as asked. A venue would want leverage for that: ask for 100% or less and give --leverage {}.",
            plural(n(&t["larger"]["n"]), "order was", "orders were"), trim(f(&t["larger"]["most"])), trim(f(&t["larger"]["most"]) * lev)));
    }
    // the app keeps the last days unseen while a bot is tuned (100 unless Settings says otherwise, at most half the range):
    // the figure above holds them, so the stretch is named with what the bot made there (#899, an outside developer)
    if f(&t["span"]["unseen"]) > 0.0 {
        // each stretch runs alone from the starting balance, so the two do not add up to the figure: said, not left to guess.
        // A stretch without a result is not given one: it stopped (`alone`, below), or it holds a single bar
        let (u, s) = (&t["unseen"], &t["search"]);
        let cap = usd(f(&t["cap"]));
        let mut told = Vec::new();
        if s.is_object() { told.push(format!("{} in the {} before", usd(f(&s["net"])), days(f(&t["span"]["search"])))); }
        if u.is_object() { told.push(format!("{} in {} on those days", usd(f(&u["net"])), plural(n(&u["n"]), "trade", "trades"))); }
        let figures = if told.is_empty() { String::new() } else { format!(" {} alone from {}: {}.", if told.len() == 2 { "Each tested" } else { "Tested" }, cap.trim_start_matches('+').trim_end_matches(".00"), told.join(", ")) };
        let note = format!("The figure holds the last {}, which the app keeps unseen while you tune.{figures}", days(f(&t["span"]["unseen"])));
        say(io, a.json, &note);
        // who reads the JSON sees no line: the same words there, under the name the Python command gives them
        doc["unseen_note"] = json!(note);
    }
    say(io, a.json, "A CSV has no funding: positions were held for free.");
    // a bot written for another timeframe runs on these candles all the same: said, so the figure is not taken for that one
    let csv_tf = r["tf"].as_str().unwrap_or("");
    if let Some((b, tf)) = chosen.and_then(|b| b["timeframe"].as_str().filter(|x| !x.is_empty() && !x.eq_ignore_ascii_case(csv_tf)).map(|x| (b, x))) {
        let market = b["market"].as_str().filter(|m| !m.is_empty()).map(|m| format!("{m} ")).unwrap_or_default();
        say(io, a.json, format!("{} is written for {market}{tf} and was tested on {}, candles of {}.", b["name"].as_str().unwrap_or("The bot"), file_name(data), bars_of(csv_tf)));
    }
    // the app's test warms the indicators up on the first 300 candles, and on fewer when the file is short: the line above names
    // the whole file, and the profit is of what comes after them
    say(io, a.json, format!("Traded from {} on: the {} before only warm the indicators up.", when(t["t0"].as_i64().unwrap_or(0)), plural(n(&t["i0"]), "candle", "candles")));
    doc["test"] = t.clone();
    // the whole went through and a part of it did not: the figures stand above, and the run is not a success
    let stopped: Vec<String> = t["alone"].as_array().into_iter().flatten().map(|e| {
        let which = if e["stretch"] == "unseen" { format!("the last {}", days(f(&t["span"]["unseen"]))) } else { format!("the {} before the unseen days", days(f(&t["span"]["search"]))) };
        format!("Tested alone on {which}, the bot stopped, so there is no figure for them.\n{}", mistake(e, file, &name))
    }).collect();
    let priced = if a.fill { fill::test(&ask, a, &r["market"], &res["id"], io, doc) } else { Ok(()) };
    if stopped.is_empty() { return priced; }
    let more = match priced { Err(Stop(2, m)) => return Err(Stop(2, format!("{}\n{m}", stopped.join("\n")))), Err(Stop(_, m)) => format!("\n{m}"), Ok(()) => String::new() };
    Err(Stop(1, stopped.join("\n") + &more))
}

fn text_of(path: &str, what: &str) -> R<String> {
    let b = std::fs::read(path).map_err(|e| wrong(format!("{path} could not be read: {e}.")))?;
    String::from_utf8(b).map_err(|_| wrong(format!("{path} is not text: {what} is.")))
}

fn file_name(path: &str) -> String { Path::new(path).file_name().and_then(|n| n.to_str()).unwrap_or(path).to_string() }

/// A stretch of days as said: "100 days", "44.5 days", "1 day".
fn days(x: f64) -> String { let t = trim((x * 10.0).round() / 10.0); if t == "1" { "1 day".into() } else { format!("{t} days") } }

fn list<'a>(names: impl Iterator<Item = &'a str>) -> String { names.collect::<Vec<_>>().join(", ") }

fn trim(x: f64) -> String { let s = format!("{x:.4}"); s.trim_end_matches('0').trim_end_matches('.').to_string() }

/// The bot into the run's bots folder under a name the host takes, with the other Python files beside it: a bot may
/// import a helper file of its own.
fn place_bot(h: &Host, bot: &Path) -> R<String> {
    let dir = h.path("bots");
    std::fs::create_dir_all(&dir).map_err(|e| wrong(format!("The run's folder could not be written: {e}.")))?;
    let stem = bot.file_stem().and_then(|s| s.to_str()).unwrap_or("bot");
    let safe: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).take(64).collect();
    let safe = match safe.trim_start_matches('-') { "" => "bot".to_string(), s => s.to_string() };
    let beside = bot.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    for e in std::fs::read_dir(beside).into_iter().flatten().flatten().take(2_000) {
        let p = e.path();
        let small = e.metadata().is_ok_and(|m| m.is_file() && m.len() < 2_000_000);
        if small && p.extension().and_then(|x| x.to_str()) == Some("py") {
            if let Some(n) = p.file_name() { let _ = std::fs::copy(&p, dir.join(n)); }
        }
    }
    let name = format!("{safe}.py");
    std::fs::copy(bot, dir.join(&name)).map_err(|e| wrong(format!("{} could not be read: {e}.", bot.display())))?;
    Ok(name)
}

/// The bot's own mistake as the Python command prints it, with the file as the person named it.
fn mistake(e: &Value, file: &str, placed: &str) -> String {
    let mut s = format!("{}: {}", e["type"].as_str().unwrap_or("Error"), e["message"].as_str().unwrap_or(""));
    if let Some(line) = e["line"].as_u64() {
        let at = e["file"].as_str().map(|p| if file_name(p) == placed { file.to_string() } else { file_name(p) }).unwrap_or_else(|| file.to_string());
        s += &format!("\n  {at}, line {line}");
        if let Some(fun) = e["function"].as_str() { s += &format!(", in {fun}"); }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> { s.split_whitespace().map(String::from).collect() }

    #[test]
    fn figures_are_written_the_way_the_app_writes_them() {
        assert_eq!((usd(5066.727568), usd(-120.1), usd(-0.004), usd(1234567.891)), ("+$5,066.73".into(), "-$120.10".into(), "+$0.00".into(), "+$1,234,567.89".into()));
        assert_eq!((when(1_772_373_600_000), when(0)), ("2026-03-01 14:00".into(), "1970-01-01 00:00".into()));
        assert_eq!((trim(0.028), trim(0.05), trim(1.0)), ("0.028".into(), "0.05".into(), "1".into()));
    }

    #[cfg(unix)]
    #[test]
    fn the_folder_of_a_run_that_is_gone_is_deleted_and_no_other() {
        let tmp = std::env::temp_dir().join(format!("truefill-sweep-test-{}", std::process::id()));
        // 4194305 is past the highest process id Linux and macOS give
        let names = [format!("truefill-run-{}-1", std::process::id()), "truefill-run-4194305-1".into(), "truefill-run-x".into(), "other".into()];
        for d in &names { std::fs::create_dir_all(tmp.join(d)).unwrap(); }
        // a link with the name of a run's folder: neither it nor what it leads to is touched
        std::os::unix::fs::symlink(tmp.join("other"), tmp.join("truefill-run-4194306-1")).unwrap();
        // root owns `/`: a folder of another user is not this run's to delete
        let other_user = std::fs::metadata("/").ok().filter(|m| !same_owner(m, &tmp)).is_some();
        if other_user { sweep(&tmp, Path::new("/")); assert!(tmp.join(&names[1]).exists(), "another user's folder was deleted"); }
        sweep(&tmp, &tmp);
        let left: Vec<bool> = names.iter().map(|d| tmp.join(d).exists()).collect();
        let link = tmp.join("truefill-run-4194306-1").is_symlink();
        let _ = std::fs::remove_dir_all(&tmp);
        assert_eq!((left, link), (vec![true, false, true, true], true));
    }

    #[cfg(unix)]
    #[test]
    fn a_runs_folder_is_its_owners_alone() {
        use std::os::unix::fs::PermissionsExt;
        let p = own_folder(&std::env::temp_dir()).unwrap();
        let mode = std::fs::metadata(&p).unwrap().permissions().mode() & 0o777;
        let _ = std::fs::remove_dir(&p);
        assert_eq!(mode, 0o700);
    }

    #[test]
    fn the_app_knows_when_it_is_asked_as_the_command() {
        let is = |s: &str| asked(&args(s));
        for yes in ["/opt/homebrew/bin/truefill test bot.py", "truefill", "truefill tset bot.py", "/Applications/Truefill.app/Contents/MacOS/truefill-app test bot.py --data x.csv", "truefill-app fill trades.csv", "truefill-app --version", "truefill-app --help"] { assert!(is(yes), "{yes}"); }
        for no in ["/Applications/Truefill.app/Contents/MacOS/truefill-app", "truefill-app --self-check", "truefill-app -psn_0_12345", "/usr/bin/truefill-app /data/test"] { assert!(!is(no), "{no}"); }
    }

    /// A disk that is full from the byte `left` on.
    struct Full { left: usize, kind: std::io::ErrorKind }
    impl Write for Full {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            if self.left == 0 { return Err(self.kind.into()); }
            let k = b.len().min(self.left);
            self.left -= k;
            Ok(k)
        }
        fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
    }

    #[test]
    fn an_answer_that_could_not_be_written_is_not_a_0() {
        let go = |line: &str, left: usize, kind: std::io::ErrorKind| {
            let mut err = Vec::new();
            let code = run(&args(line), &mut Io { out: &mut Full { left, kind }, err: &mut err, live: false });
            (code, String::from_utf8(err).unwrap())
        };
        let full = std::io::ErrorKind::Other;
        assert_eq!(go("--help", usize::MAX, full), (0, String::new()));
        // nothing got out, and only a part of it
        for left in [0, 100] {
            let (code, err) = go("--help", left, full);
            assert!(code == 1 && err.starts_with("The answer could not be written: "), "{left}: {code} {err}");
        }
        assert_eq!(go("--version", 0, std::io::ErrorKind::BrokenPipe), (1, String::new()));
        // a wrong option stays a 2
        assert_eq!(go("test --nope --json", 0, full).0, 2);
    }

    #[test]
    fn two_runs_never_share_a_folder() {
        let tmp = std::env::temp_dir().join(format!("truefill-own-test-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        // eight runs at a time, 200 times: by the clock alone some of them met
        let all: Vec<PathBuf> = (0..8).map(|_| { let t = tmp.clone(); std::thread::spawn(move || (0..200).map(|_| own_folder(&t).unwrap()).collect::<Vec<_>>()) })
            .collect::<Vec<_>>().into_iter().flat_map(|j| j.join().unwrap()).collect();
        let there = std::fs::read_dir(&tmp).unwrap().count();
        let _ = std::fs::remove_dir_all(&tmp);
        assert_eq!((all.len(), there), (1600, 1600));
    }

    #[test]
    fn a_path_is_the_persons_and_a_bare_name_is_looked_for() {
        let here = std::env::current_dir().unwrap();
        assert_eq!(from_here(PathBuf::from(".venv/bin/python")), here.join(".venv/bin/python"));
        assert_eq!(from_here(PathBuf::from("python3")), PathBuf::from("python3"));
        assert_eq!(from_here(here.join("x")), here.join("x"));
    }

    #[test]
    fn the_command_line_is_read_or_refused_with_the_reason() {
        let a = parse(&args("test bot.py --data c.csv --set fast=20 --set size=50% --set on=true --fee 0.05% --cash=5000 --leverage 3x --name Fast --json")).ok().unwrap();
        assert_eq!((a.file.as_deref(), a.data.as_deref(), a.fee, a.cash, a.lev, a.name.as_deref(), a.json), (Some("bot.py"), Some("c.csv"), Some(0.0005), Some(5000.0), Some(3.0), Some("Fast"), true));
        assert_eq!(Value::Object(a.set), json!({ "fast": 20, "size": 0.5, "on": true }));
        assert_eq!(a.raw[1], ("size".to_string(), "50%".to_string()));
        let a = parse(&args("fill t.csv --market sol --days all --zone -3:30 --slippage no --yes --trades")).ok().unwrap();
        assert_eq!((a.want.market.as_deref(), a.want.days, a.want.zone, a.want.slip, a.want.yes, a.want.trades), (Some("sol"), 0, Some(-210), Some(false), true, true));
        for (line, says) in [("price t.csv", "There is no command price"), ("test bot.py --market SOL", "--market goes with --fill"), ("test bot.py --yes", "goes with --fill"), ("test bot.py --fee 2%", "below 1%"),
            ("test bot.py --fill --zone 7", "--zone belongs to a list of trades"), ("fill t.csv --cash 5", "--cash belongs to a test of a bot"), ("fill t.csv --fill", "truefill fill trades.csv"), ("fill t.csv --days 30", "28, 90 or all"),
            ("fill t.csv --slippage maybe", "yes or no"), ("fill t.csv --yes=no", "--yes takes no value"), ("fill t.csv --zone 20", "at most 14"),
            // 0.05 is what a person writes for 0.05%: as a share it is 5%, so it is refused and not taken for either
            ("test bot.py --fee 0.05", "0.05% or 0.0005, not 0.05."), ("test bot.py --fill t.csv", "One file at a time"), ("test bot.py --fill=t.csv", "truefill fill trades.csv"),
            ("test bot.py --cash", "--cash needs a value"), ("test bot.py --cash -5", "more than zero"), ("test a.py b.py", "One file at a time"), ("test a.py --fast", "There is no option --fast"),
            ("test a.py --set x", "name=value"), ("test a.py --set fast=nan", "--set fast takes a number or a word, not nan."), ("test a.py --set stop=inf", "not inf"),
            ("test a.py --set stop=-inf%", "not -inf%"), ("test a.py --set size=1e999", "not 1e999")] {
            let e = parse(&args(line)).err().map(|s| (s.0, s.1)).unwrap_or_default();
            assert!(e.0 == 2 && e.1.contains(says), "{line}: {}", e.1);
        }
    }
}
