//! `truefill test` with the package's Python environment: the sample written as a CSV gives the figure the Python
//! command gives on the sample itself, and what is wrong is said with its exit code.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;
use truefill_cli::{run, Io};

fn pkg() -> PathBuf { PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..") }
fn python() -> PathBuf {
    let p = pkg().join(if cfg!(windows) { ".venv/Scripts/python.exe" } else { ".venv/bin/python" });
    assert!(p.exists(), "the test runs a bot: make the Python environment first (README.md, Build and run)");
    p
}
fn dir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The exit code, the answer and the messages of one run.
fn truefill(args: &[&str]) -> (i32, String, String) {
    let mut argv: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    argv.extend(["--python".to_string(), python().display().to_string()]);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(&argv, &mut Io { out: &mut out, err: &mut err, live: false });
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

/// The sample's candles as a CSV: every figure written whole, the time in milliseconds.
fn sample_csv(to: &Path) {
    let b = std::fs::read(pkg().join("crates/host/assets/sample_sol_lighter_1h.tfd")).unwrap();
    let (d, _) = truefill_core::dataset::from_bytes(&b).unwrap();
    let mut s = String::from("time,open,high,low,close,volume\n");
    for i in 0..d.n { s += &format!("{},{:?},{:?},{:?},{:?},{:?}\n", d.t[i], d.o[i], d.h[i], d.l[i], d.c[i], d.v[i]); }
    std::fs::write(to, s).unwrap();
}

#[test]
fn the_sample_as_a_csv_gives_the_figure_of_the_python_command_on_the_sample() {
    let d = dir("sample");
    let (bot, csv) = (d.join("ma_cross.py"), d.join("SOL_1H.csv"));
    std::fs::copy(pkg().join("bots/ma_cross.py"), &bot).unwrap();
    sample_csv(&csv);
    let (code, out, err) = truefill(&["test", bot.to_str().unwrap(), "--data", csv.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "{err}");
    let doc: Value = serde_json::from_str(out.trim()).unwrap_or_else(|e| panic!("one JSON object: {e}\n{out}"));
    let (net, n) = (doc["test"]["all"]["net"].as_f64().unwrap(), doc["test"]["all"]["n"].as_u64().unwrap());
    let (long, short) = (doc["test"]["sides"]["long"]["n"].as_u64().unwrap(), doc["test"]["sides"]["short"]["n"].as_u64().unwrap());
    assert_eq!(long + short, n);
    // the library's own command on the sample: a CSV has no funding, so with funding left out
    let py = Command::new(python()).current_dir(pkg()).args(["-I", "-m", "truefill", "test", "bots/ma_cross.py", "--data", "crates/host/assets/sample_sol_lighter_1h.tfd", "--no-funding", "--json"]).output().unwrap();
    assert!(py.status.success(), "{}", String::from_utf8_lossy(&py.stderr));
    let r: Value = serde_json::from_slice(&py.stdout).unwrap();
    assert_eq!(n, r["n"].as_u64().unwrap(), "trades");
    assert!((net - r["net"].as_f64().unwrap()).abs() < 1e-6, "{net} and the Python command's {}", r["net"]);
    assert_eq!((format!("{net:.2}"), n), ("5181.41".to_string(), 118), "the sample without funding");
    // the same run as text: the figure as the app writes it, and what a CSV leaves out
    let (code, out, _) = truefill(&["test", bot.to_str().unwrap(), "--data", csv.to_str().unwrap()]);
    assert_eq!(code, 0);
    assert!(out.contains(&format!("MaCross  +$5,181.41  118 trades ({long} long, {short} short)")) && out.contains("A CSV has no funding") && out.contains("at 0.028% a side\n") && out.contains(" on: the 300 candles before only warm the indicators up.")
        && out.contains("The figure holds the last 100 days, which the app keeps unseen while you tune. Each tested alone from $10,000: "), "{out}");
    // the JSON has that sentence word for word, and the Python command's JSON has its own under the same name
    let note = doc["unseen_note"].as_str().unwrap_or("");
    assert!(note.starts_with("The figure holds the last 100 days, ") && out.lines().any(|l| l == note), "{note}\n{out}");
    assert_eq!(r["unseen_note"], "The last 100 days are in this figure. The app keeps them unseen while you tune: leave them out with --to 7200.");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn what_is_wrong_is_said_with_exit_code_2() {
    let d = dir("wrong");
    let bot = d.join("ma_cross.py");
    std::fs::copy(pkg().join("bots/ma_cross.py"), &bot).unwrap();
    let csv = |name: &str, text: &str| { let p = d.join(name); std::fs::write(&p, text).unwrap(); p.display().to_string() };
    let (b, gone) = (bot.display().to_string(), d.join("gone.csv").display().to_string());
    let no_close = csv("no_close.csv", "time,open,high,low\n2026-03-01 00:00,1,2,1\n");
    let three = csv("three.csv", "time,open,high,low,close\n2026-03-01 00:00,1,2,1,2\n2026-03-01 01:00,1,2,1,2\n2026-03-01 02:00,1,2,1,2\n");
    let tfd = csv("SOL.tfd", "x");
    for (args, says) in [
        (vec!["test", "nobot.py", "--data", &three], "There is no file nobot.py."),
        (vec!["test", &b], "Which candles?"),
        (vec!["test", &b, "--data", &gone], "There is no file"),
        (vec!["test", &b, "--data", &no_close], "No column is called close."),
        (vec!["test", &b, "--data", &three], "holds 3 candles: the range holds no bars to trade"),
        (vec!["test", &b, "--data", &tfd], "python -m truefill test reads a .tfd"),
        // true fill: what does not belong together is refused before anything is asked of a venue
        (vec!["test", &b, "--data", &three, "--market", "SOL"], "--market goes with --fill"),
        (vec!["test", &b, "--data", &three, "--fill", "--zone", "+7"], "--zone belongs to a list of trades"),
        // a bot or a parameter that is not there, and a share written as a whole number: said before the test
        (vec!["test", &b, "--data", &three, "--name", "Other"], "has no bot called Other: it has MaCross."),
        (vec!["test", &b, "--data", &three, "--set", "nope=3"], "MaCross has no parameter called nope: it has fast, slow, stop, take."),
        (vec!["test", &b, "--data", &three, "--set", "stop=10"], "stop is a share, and 10 is 1000%. Write the sign: stop=10%"),
        (vec!["test", &b, "--data", &three, "--set", "stop=1"], "stop is a share, and 1 is 100%. Write the sign: stop=1%"),
    ] {
        let (code, _, err) = truefill(&args);
        assert!(code == 2 && err.contains(says), "{args:?}: {code} {err}");
    }
    // the same as one JSON object
    let (code, out, _) = truefill(&["test", &b, "--data", &no_close, "--json"]);
    let doc: Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!((code, doc["error"]["code"].as_i64()), (2, Some(2)));
    assert!(doc["error"]["message"].as_str().unwrap().ends_with("No column is called close."));
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_mistake_of_the_bot_is_exit_code_1_and_a_helper_file_beside_it_is_found() {
    let d = dir("bot");
    let csv = d.join("SOL_1H.csv");
    sample_csv(&csv);
    let starter = std::fs::read_to_string(pkg().join("bots/ma_cross.py")).unwrap();
    // a helper file of the bot's own, imported by name
    std::fs::write(d.join("my_helper.py"), "FAST = 15\n").unwrap();
    let good = d.join("with helper.py");
    std::fs::write(&good, format!("import my_helper\n{starter}")).unwrap();
    let (code, out, err) = truefill(&["test", good.to_str().unwrap(), "--data", csv.to_str().unwrap()]);
    assert!(code == 0 && out.contains("118 trades"), "{code} {err}");
    // a bot written for another timeframe runs on the candles all the same, and the command says so
    let four = d.join("four.py");
    std::fs::write(&four, starter.replace("timeframe = \"1h\"", "timeframe = \"4h\"")).unwrap();
    let (code, out, err) = truefill(&["test", four.to_str().unwrap(), "--data", csv.to_str().unwrap(), "--set", "stop=3%"]);
    assert!(code == 0 && out.contains("MaCross is written for SOL 4h and was tested on SOL_1H.csv, candles of 1 hour."), "{code} {out} {err}");
    let bad = d.join("broken.py");
    std::fs::write(&bad, starter.replace("slow = ema(self.slow)", "slow = emma(self.slow)")).unwrap();
    let (code, _, err) = truefill(&["test", bad.to_str().unwrap(), "--data", csv.to_str().unwrap()]);
    assert!(code == 1 && err.contains("NameError") && err.contains("emma"), "{code} {err}");
    let _ = std::fs::remove_dir_all(d);
}

/// #932: a test can end without a mistake and still be no result. The command says what the report says.
#[test]
fn a_test_without_a_trade_is_exit_code_1_and_orders_that_did_nothing_are_named() {
    let d = dir("note");
    let csv = d.join("SOL_1H.csv");
    sample_csv(&csv);
    let run = |name: &str, body: &str, more: &[&str]| {
        let bot = d.join(name);
        std::fs::write(&bot, format!("from truefill import Bot\n\nclass Tried(Bot):\n    def on_bar(self, bar):\n        {body}\n")).unwrap();
        let mut a = vec!["test".to_string(), bot.display().to_string(), "--data".into(), csv.display().to_string()];
        a.extend(more.iter().map(|s| s.to_string()));
        truefill(&a.iter().map(String::as_str).collect::<Vec<_>>())
    };
    let (code, out, err) = run("quiet.py", "if bar.close < 0: self.buy()", &[]);
    assert!(code == 1 && err.contains("Tried asked for no order in the ") && !out.contains('$'), "{code} {out} {err}");
    let (code, out, _) = run("quiet.py", "if bar.close < 0: self.buy()", &["--json"]);
    let doc: Value = serde_json::from_str(out.trim()).unwrap();
    assert!(code == 1 && doc["error"]["code"] == 1 && doc["test"]["all"]["n"] == 0 && doc.get("unseen_note").is_none(), "{code} {}", doc["error"]);
    // $1,000 of $10,000 on every bar: the first order is a trade, the others do nothing though the balance could pay them
    let (code, out, err) = run("grid.py", "self.buy(1000)", &[]);
    assert!(code == 0 && out.contains(" 1 trade (1 long, 0 short)") && out.contains("orders did nothing: the bot already held that side."), "{code} {out} {err}");
    let _ = std::fs::remove_dir_all(d);
}

/// The built command in the package's folder, with its Python named the way the README names it: a path from there.
fn built(args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_truefill"));
    c.current_dir(pkg()).args(args).env_remove("TRUEFILL_PYTHON");
    c
}
const BESIDE: &str = if cfg!(windows) { ".venv/Scripts/python.exe" } else { ".venv/bin/python" };

#[test]
fn the_line_of_the_readme_runs_with_a_path_from_the_persons_folder() {
    let d = dir("readme");
    let csv = d.join("SOL_1H.csv");
    sample_csv(&csv);
    let line = ["test", "bots/ma_cross.py", "--data", csv.to_str().unwrap()];
    for run in [built(&line).args(["--python", BESIDE]).output().unwrap(), built(&line).env("TRUEFILL_PYTHON", BESIDE).output().unwrap()] {
        let (out, err) = (String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
        assert!(run.status.code() == Some(0) && out.contains("MaCross  +$5,181.41  118 trades"), "{:?} {out} {err}", run.status);
    }
    // nobody reads the answer: it did not get out, so it is not a 0
    let mut child = built(&line).args(["--python", BESIDE, "--json"]).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
    drop(child.stdout.take());
    assert_eq!(child.wait().unwrap().code(), Some(1));
    let _ = std::fs::remove_dir_all(d);
}

/// #899, the second reader: what the bot prints is shown, a stretch that stops alone is no success, and what a test's
/// figure can not say is said beside it.
#[test]
fn what_the_bot_prints_and_where_it_stopped_is_said() {
    let d = dir("said");
    let csv = d.join("SOL_1H.csv");
    sample_csv(&csv);
    let run = |name: &str, body: &str, data: &Path, more: &[&str]| {
        let bot = d.join(name);
        std::fs::write(&bot, format!("from truefill import Bot\n\nclass Tried(Bot):\n    first = None\n    seen = 0\n    def on_bar(self, bar):\n{}\n", body.lines().map(|l| format!("        {l}")).collect::<Vec<_>>().join("\n"))).unwrap();
        let mut a = vec!["test", bot.to_str().unwrap(), "--data", data.to_str().unwrap()];
        a.extend(more);
        truefill(&a)
    };
    let trades = "if int(bar.close * 100) % 50 == 0: self.buy(SIZE)\nif int(bar.close * 100) % 50 == 25: self.close()";

    // the sentence of a test without a trade sends the person to a print(): it is there, its last lines
    let (code, out, err) = run("says.py", "print('I saw', bar.close)\nif bar.close < 0: self.buy()", &csv, &[]);
    assert!(code == 1 && err.contains("The bot printed, its last 20 lines:\n  I saw ") && err.matches("I saw").count() == 20 && err.contains("Tried asked for no order") && !out.contains("I saw"), "{code} {out} {err}");
    let (code, out, err) = run("stops.py", "print('before it')\nraise ValueError('here')", &csv, &["--json"]);
    let doc: Value = serde_json::from_str(out.trim()).unwrap();
    assert!(code == 1 && err.contains("The bot printed:\n  before it\nValueError: here") && doc["printed"] == "before it\n", "{code} {err} {doc}");

    // the whole goes through and the last days alone do not: the figure stands, and the exit code is not 0
    let late = format!("if Tried.first is None:\n    Tried.first = bar.time\n    if bar.time > 1788000000000: raise ValueError('alone I stop')\n{}", trades.replace("SIZE", ""));
    let (code, out, err) = run("late.py", &late, &csv, &["--json"]);
    let doc: Value = serde_json::from_str(out.trim()).unwrap();
    let t = &doc["test"];
    assert!(code == 1 && doc["error"]["code"] == 1 && t["all"]["n"].as_u64() > Some(0) && t["unseen"].is_null() && t["search"].is_object(), "{code} {err}");
    assert_eq!((&t["alone"][0]["stretch"], &t["alone"][0]["type"], &t["alone"][0]["file"], t["alone"].as_array().unwrap().len()), (&"unseen".into(), &"ValueError".into(), &"late.py".into(), 1));
    assert_eq!((&t["checks"][0]["key"], &t["checks"][0]["ok"], &t["checks"][0]["stopped"]), (&"unseen".into(), &Value::Null, &"ValueError: alone I stop".into()));
    let (code, out, err) = run("late.py", &late, &csv, &[]);
    assert!(code == 1 && out.contains("The figure holds the last 100 days, which the app keeps unseen while you tune. Tested alone from $10,000: ") && !out.contains("on those days")
        && err.contains("Tested alone on the last 100 days, the bot stopped, so there is no figure for them.\nValueError: alone I stop\n") && err.contains("late.py, line 9, in on_bar"), "{code} {out} {err}");

    // the report's warnings about sizes
    let (code, out, err) = run("tiny.py", &trades.replace("SIZE", "0.5"), &csv, &[]);
    assert!(code == 0 && out.contains(" of $1 or less: a plain number is dollars"), "{code} {out} {err}");
    let (code, out, err) = run("big.py", &trades.replace("SIZE", "'300%'"), &csv, &[]);
    assert!(code == 0 && out.contains(" larger than the balance, up to 3x: filled as asked. A venue would want leverage for that: ask for 100% or less and give --leverage 3."), "{code} {out} {err}");
    // with a leverage the count is against that much, and the size asked for is of the balance
    let (code, out, err) = run("bigger.py", &trades.replace("SIZE", "'150%'"), &csv, &["--leverage", "2"]);
    assert!(code == 0 && out.contains("up to 1.5x") && out.contains("give --leverage 3.") && out.contains("% a side   leverage 2x"), "{code} {out} {err}");

    // 330 candles: 30 to trade, too few to keep days unseen, so neither the lines nor the JSON speak of them
    let one = std::fs::read_to_string(&csv).unwrap();
    let short = d.join("SHORT.csv");
    std::fs::write(&short, one.lines().take(331).map(|l| format!("{l}\n")).collect::<String>()).unwrap();
    let (code, out, err) = run("short.py", "self.buy(1000)", &short, &[]);
    assert!(code == 0 && out.contains(" 1 trade (1 long, 0 short)") && !out.contains("unseen"), "{code} {out} {err}");
    let (code, out, err) = run("short.py", "self.buy(1000)", &short, &["--json"]);
    let doc: Value = serde_json::from_str(out.trim()).unwrap();
    assert!(code == 0 && doc["test"]["all"]["n"] == 1 && doc.get("unseen_note").is_none(), "{code} {} {err}", doc["unseen_note"]);

    // two markets in one file: every time twice, with other prices
    let two = d.join("TWO.csv");
    let other = one.lines().skip(1).map(|l| { let c: Vec<&str> = l.split(',').collect(); let x = |i: usize| c[i].parse::<f64>().unwrap() * 3.0; format!("{},{:?},{:?},{:?},{:?},{}\n", c[0], x(1), x(2), x(3), x(4), c[5]) }).collect::<String>();
    std::fs::write(&two, format!("{one}{other}")).unwrap();
    let (code, out, err) = run("two.py", &trades.replace("SIZE", ""), &two, &[]);
    assert!(code == 0 && out.contains("9,600 lines have the time of another line, 9,600 with other prices: the later line counts. A file holds one market: are there two in it?"), "{code} {out} {err}");
    let _ = std::fs::remove_dir_all(d);
}

/// True fill from the command line, for real: OKX's own candles as a CSV, a bot that trades on one day of them, and that day's
/// file. The bot's list is the same one the command `fill` reads, so both ways give one figure.
#[test]
#[ignore = "calls OKX (about 40 requests and a few MB of day files)"]
fn a_bots_trades_are_priced_on_okxs_day_files() {
    let d = dir("fill");
    let host = truefill_host::Host::open(truefill_host::Config { root: d.join("host"), python: python(), pythonpath: None }).unwrap();
    let ask = |cmd: &str, a: Value| { let v = truefill_host::dispatch(&host, cmd, a); assert_eq!(v["ok"], true, "{cmd}: {v}"); v["result"].clone() };
    let day = 86_400_000i64;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    // whole days, and OKX has had two days to publish the last of them
    let to = now - now % day - 2 * day;
    let key = serde_json::json!({ "venue": "okx", "symbol": "SUSHI-USDT-SWAP", "tf": "15m" });
    let job = ask("market.download", serde_json::json!({ "market": key, "from": to - 9 * day, "to": to }))["job"].clone();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(120);
    while ask("job.get", serde_json::json!({ "id": job }))["state"] == "running" { assert!(std::time::Instant::now() < end, "the candles took two minutes"); std::thread::sleep(std::time::Duration::from_millis(200)); }
    let b = ask("market.bars", serde_json::json!({ "market": key }));
    let col = |k: &str| b[k].as_array().unwrap().clone();
    let (t, o, h, l, c, v) = (col("t"), col("o"), col("h"), col("l"), col("c"), col("v"));
    let write = |name: &str, times: f64| {
        let mut s = String::from("time,open,high,low,close,volume\n");
        for i in 0..t.len() { let x = |s: &[Value]| s[i].as_f64().unwrap() * times; s += &format!("{},{:?},{:?},{:?},{:?},{}\n", t[i], x(&o), x(&h), x(&l), x(&c), v[i]); }
        let p = d.join(name);
        std::fs::write(&p, s).unwrap();
        p.display().to_string()
    };
    let (csv, other) = (write("SUSHI_15m.csv", 1.0), write("SUSHI_other.csv", 1.0013));
    // four trades of $200 within the last whole day: in at 02:00, 08:00, 14:00 and 20:00, out two hours later
    let bot = d.join("four.py");
    std::fs::write(&bot, format!("from truefill import Bot\n\nclass Four(Bot):\n    def on_bar(self, bar):\n        at = (int(bar.time) - {}) // 900000\n        if 0 <= at < 96 and at % 24 == 8: self.buy(200)\n        if 0 <= at < 96 and at % 24 == 16: self.close()\n", to - day)).unwrap();
    let (bot, py) = (bot.display().to_string(), ["test", "", "--fill", "--data"]);
    let on = |csv: &str, more: &[&str]| { let mut a = vec![py[0], &bot, py[2], py[3], csv]; a.extend(more); truefill(&a) };

    let (code, out, err) = on(&csv, &[]);
    assert!(code == 1 && out.contains("On SUSHI-USDT-SWAP. Every trade: 4 trades, 1 file, ") && err.starts_with("No day was read yet: add --yes."), "{code} {out} {err}");
    let (code, out, err) = on(&csv, &["--yes", "--json"]);
    let doc: Value = serde_json::from_str(out.trim()).unwrap();
    let r = &doc["fill"]["list"]["result"];
    assert!(code == 0 && r["priced"] == 4 && r["none"] == 0 && r["rows"].as_array().unwrap().len() == 4, "{code} {err} {r}");
    // it pays the spread both ways: worse than the candles by a little, not by a lot
    let (mine, real) = (r["mine"].as_f64().unwrap(), r["net"].as_f64().unwrap());
    assert!((mine - doc["test"]["all"]["net"].as_f64().unwrap()).abs() < 1e-6 && real < mine && mine - real < 8.0, "{real} of {mine}");
    // candles of nobody's: no figure
    let (code, out, err) = on(&other, &["--yes"]);
    assert!(code == 1 && !out.contains("What a real fill leaves") && err.contains("Too few candles match the prices of OKX or Binance perpetuals of SUSHI exactly."), "{code} {out} {err}");
    drop(host);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn version_and_help() {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(run(&["--version".into()], &mut Io { out: &mut out, err: &mut err, live: false }), 0);
    assert!(String::from_utf8_lossy(&out).starts_with(&format!("truefill {}, the Truefill program's command", truefill_cli::VERSION)));
    out.clear();
    assert_eq!(run(&["--help".into()], &mut Io { out: &mut out, err: &mut err, live: false }), 0);
    let help = String::from_utf8_lossy(&out);
    assert!(help.contains("A time that carries no zone is read as UTC") && help.contains("like any program on this computer, with your rights"));
    assert!(help.contains("truefill fill <trades>") && help.contains("Without it the command says how many trades OKX has the book for"));
    assert_eq!(run(&[], &mut Io { out: &mut out, err: &mut err, live: false }), 2);
}
