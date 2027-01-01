//! Candles from a file of the person's own (Data, "Import CSV"). They become a market of the venue `file`, shown
//! as "Imported": the chart, the indicators, tests and optimise runs read it like any other market. Nothing can
//! fetch it, so it has no update, no order book and no paper bot. A CSV carries no funding: a test on it holds a
//! position for free, and the answer of the import says so.

use std::sync::Arc;

use serde_json::{json, Value};
use truefill_data::{self as data, Bar};

use crate::ctx::{bad, str_of, Host, Res};

/// The venue id of every imported market, and the name the screens show for it.
pub const VENUE: &str = "file";
pub const NAME: &str = "Imported";
/// A larger file than this is not read (about two million one minute bars).
const MOST_BYTES: usize = 160_000_000;
const STEPS: [(&str, i64, &str); 6] = [("1m", 60_000, "1 minute"), ("5m", 300_000, "5 minutes"), ("15m", 900_000, "15 minutes"), ("1h", 3_600_000, "1 hour"), ("4h", 14_400_000, "4 hours"), ("1d", 86_400_000, "1 day")];

/// What a file held.
#[derive(Debug)]
pub struct Read {
    pub bars: Vec<Bar>,
    pub tf: &'static str,
    /// Lines that are bars, and lines that could not be read as one (the first with its number and why).
    pub rows: usize,
    pub skipped: usize,
    pub first_bad: Option<(usize, String)>,
    /// Lines whose time another line had too (the later one was kept), and how many of them had other prices.
    pub repeated: usize,
    pub changed: usize,
}

/// Days since 1970 of a date (Howard Hinnant's days-from-civil).
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// A time as a file writes it, in milliseconds UTC: a count of seconds, milliseconds, microseconds or nanoseconds
/// since 1970, or a date with the year first (`2026-03-01`, `2026.03.01 14:00`, `2026-03-01T14:00:00Z`,
/// `2026-03-01 14:00:00+02:00`). A time without a zone is read as UTC.
pub(super) fn when(s: &str) -> Option<i64> {
    let s = s.trim().trim_matches('"');
    if s.is_empty() { return None; }
    if s.bytes().all(|b| b.is_ascii_digit() || b == b'.') && !s.contains(['-', '/']) && s.matches('.').count() <= 1 && s.split('.').next().is_some_and(|i| i.len() >= 9) {
        let n: f64 = s.parse().ok()?;
        return Some(if n < 1e11 { n * 1000.0 } else if n < 1e14 { n } else if n < 1e17 { n / 1e3 } else { n / 1e6 } as i64);
    }
    let (date, clock) = match s.find(['T', ' ']) { Some(i) => (&s[..i], s[i + 1..].trim()), None => (s, "") };
    let mut p = date.split(['-', '.', '/']);
    let (y, m, d) = (p.next()?, p.next()?, p.next()?);
    if p.next().is_some() || y.len() != 4 { return None; }
    let (y, m, d): (i64, i64, i64) = (y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) { return None; }
    let mut t = days(y, m, d) * 86_400_000;
    if !clock.is_empty() {
        // a zone at the end: Z, +02:00, -0500
        let (clock, off) = if let Some(c) = clock.strip_suffix(['Z', 'z']) { (c, 0) } else {
            match clock.rfind(['+', '-']) {
                Some(i) if i > 0 => {
                    let z = clock[i + 1..].replace(':', "");
                    if z.len() != 4 && z.len() != 2 { return None; }
                    let (zh, zm): (i64, i64) = (z[..2].parse().ok()?, if z.len() == 4 { z[2..].parse().ok()? } else { 0 });
                    (&clock[..i], (zh * 60 + zm) * 60_000 * if clock.as_bytes()[i] == b'-' { -1 } else { 1 })
                }
                _ => (clock, 0),
            }
        };
        let mut c = clock.trim().split(':');
        let (hh, mm): (i64, i64) = (c.next()?.parse().ok()?, c.next().unwrap_or("0").parse().ok()?);
        let ss: f64 = c.next().unwrap_or("0").parse().ok()?;
        if !(0..24).contains(&hh) || !(0..60).contains(&mm) || !(0.0..61.0).contains(&ss) { return None; }
        t += hh * 3_600_000 + mm * 60_000 + (ss * 1000.0) as i64 - off;
    }
    Some(t)
}

/// A column's name as the file writes it, bare: `<OPEN>`, `"Open"` and `open` are the same.
pub(super) fn bare(s: &str) -> String { s.trim().trim_matches(['"', '<', '>', '\u{feff}']).to_ascii_lowercase().replace([' ', '_'], "") }

/// Read a CSV of candles. Columns by their names when the first line names them (time or date, open, high, low,
/// close, volume, in any order; a `date` and a `time` column are one time), else in the usual order: time, open,
/// high, low, close, volume, with the time in one cell or in two. Commas, semicolons or tabs.
pub fn parse(text: &str) -> Result<Read, String> {
    let text = text.trim_start_matches('\u{feff}');
    let mut lines = text.lines().enumerate().map(|(i, l)| (i + 1, l.trim_end_matches('\r'))).filter(|(_, l)| !l.trim().is_empty());
    let Some((n0, head)) = lines.next() else { return Err("The file is empty.".into()) };
    let sep = [('\t', head.matches('\t').count()), (';', head.matches(';').count()), (',', head.matches(',').count())].into_iter().max_by_key(|x| x.1).filter(|x| x.1 > 0).map(|x| x.0)
        .ok_or("The first line has no commas, semicolons or tabs: this does not look like a CSV of candles.")?;
    let cells = |l: &str| -> Vec<String> { l.split(sep).map(|c| c.trim().trim_matches('"').to_string()).collect() };
    let first = cells(head);
    let named = !first[0].trim_start().starts_with(|c: char| c.is_ascii_digit());
    // where each figure is: (date, time of day when it has a cell of its own, open, high, low, close, volume)
    let (at, body_first): ((usize, Option<usize>, usize, usize, usize, usize, Option<usize>), Option<(usize, &str)>) = if named {
        let names: Vec<String> = first.iter().map(|c| bare(c)).collect();
        let find = |want: &[&str]| names.iter().position(|n| want.contains(&n.as_str()));
        let date = find(&["date", "datetime", "timestamp", "opentime", "time", "t", "ts"]).ok_or("No column is called time or date.")?;
        let clock = if names[date] == "date" { find(&["time"]) } else { None };
        let need = |want: &[&str], what: &str| find(want).ok_or(format!("No column is called {what}."));
        ((date, clock, need(&["open", "o"], "open")?, need(&["high", "h"], "high")?, need(&["low", "l"], "low")?, need(&["close", "c"], "close")?,
            find(&["volume", "vol", "v"]).or_else(|| find(&["tickvol", "tickvolume"]))), None)
    } else {
        let two = first.len() >= 6 && first[1].contains(':') && first[1].parse::<f64>().is_err();
        let k = if two { 2 } else { 1 };
        if first.len() < k + 4 { return Err("A line needs a time, then open, high, low and close.".into()); }
        ((0, two.then_some(1), k, k + 1, k + 2, k + 3, (first.len() > k + 4).then_some(k + 4)), Some((n0, head)))
    };
    let (mut bars, mut skipped, mut first_bad, mut rows) = (Vec::new(), 0usize, None, 0usize);
    for (n, line) in body_first.into_iter().chain(lines) {
        rows += 1;
        let c = cells(line);
        let get = |i: usize| c.get(i).map(|s| s.as_str()).unwrap_or("");
        let num = |i: usize| get(i).parse::<f64>().ok().filter(|x| x.is_finite());
        let read = (|| -> Result<Bar, &'static str> {
            let stamp = match at.1 { Some(k) => format!("{} {}", get(at.0), get(k)), None => get(at.0).to_string() };
            let t = when(&stamp).ok_or("its time could not be read (write 2026-03-01 14:00, or seconds since 1970)")?;
            let (o, h, l, cl) = (num(at.2).ok_or("open is not a number")?, num(at.3).ok_or("high is not a number")?, num(at.4).ok_or("low is not a number")?, num(at.5).ok_or("close is not a number")?);
            if !(o > 0.0 && h > 0.0 && l > 0.0 && cl > 0.0) { return Err("a price is zero or less"); }
            // a file rounds its figures: a high may sit one rounding below the close it was rounded with
            let slack = h.abs() * 1e-9;
            if h + slack < o.max(cl) { return Err("high is below the open or the close"); }
            if l - slack > o.min(cl) { return Err("low is above the open or the close"); }
            let v = match at.6 { Some(k) => num(k).filter(|v| *v >= 0.0).unwrap_or(0.0), None => 0.0 };
            Ok(Bar { t, o, h: h.max(o.max(cl)), l: l.min(o.min(cl)), c: cl, v })
        })();
        match read {
            Ok(b) => bars.push(b),
            Err(why) => { skipped += 1; if first_bad.is_none() { first_bad = Some((n, why.to_string())); } }
        }
    }
    let bad_line = |fb: &Option<(usize, String)>| fb.as_ref().map(|(n, why)| format!(" Line {n}: {why}.")).unwrap_or_default();
    if bars.len() < 2 { return Err(format!("Fewer than two lines could be read as candles.{}", bad_line(&first_bad))); }
    if skipped > bars.len() { return Err(format!("{skipped} of {rows} lines could not be read.{}", bad_line(&first_bad))); }
    bars.sort_by_key(|b| b.t);
    // two lines of one time: the later one counts, and how many there were is said. With other prices they are often two
    // markets in one file (#899)
    let (mut repeated, mut changed) = (0usize, 0usize);
    bars.dedup_by(|b, a| {
        if a.t != b.t { return false; }
        repeated += 1;
        if (a.o, a.h, a.l, a.c) != (b.o, b.h, b.l, b.c) { changed += 1; }
        *a = *b;
        true
    });
    // the timeframe: the gap most bars have to the one before
    let mut counts: Vec<(i64, usize)> = Vec::new();
    for w in bars.windows(2) { let d = w[1].t - w[0].t; match counts.iter_mut().find(|x| x.0 == d) { Some(x) => x.1 += 1, None => counts.push((d, 1)) } }
    let step = counts.iter().max_by_key(|x| x.1).map(|x| x.0).unwrap_or(0);
    let Some(&(tf, step, _)) = STEPS.iter().find(|s| s.1 == step) else {
        let all = STEPS.map(|s| s.2);
        return Err(format!("Most bars are {} apart. Truefill reads candles of {} or {}.", apart(step), all[..5].join(", "), all[5]));
    };
    // a bar that does not open on its timeframe's boundary is not a bar of it
    let before = bars.len();
    let odd = bars.iter().map(|b| b.t).find(|t| t.rem_euclid(step) != 0);
    bars.retain(|b| b.t.rem_euclid(step) == 0);
    if bars.len() < before {
        skipped += before - bars.len();
        if first_bad.is_none() { first_bad = Some((0, format!("{} bars do not open on a {} boundary (UTC)", before - bars.len(), STEPS.iter().find(|s| s.1 == step).map(|s| s.2).unwrap_or("")))); }
    }
    if bars.len() < 2 {
        let name = STEPS.iter().find(|s| s.1 == step).map(|s| s.2).unwrap_or("");
        let clock = |t: i64| { let m = t.div_euclid(60_000).rem_euclid(1_440); format!("{:02}:{:02}", m / 60, m % 60) };
        let t = odd.unwrap_or(0);
        return Err(format!("These bars open at {} UTC. A bar of {name} has to open at {}{} UTC{}.", clock(t), if tf == "1d" { "" } else { "a time like " }, clock(t.div_euclid(step) * step),
            if tf == "1d" { ": write the date alone, without a time" } else { "" }));
    }
    Ok(Read { repeated, changed, ..later(bars, tf, rows, skipped, first_bad, crate::ctx::now_ms())? })
}

/// #712 line 37: a candle that opens after `now` has not happened. Left out and said: kept, it set the time the prices
/// reach to an hour that had not come, and a test left it out without a word.
fn later(mut bars: Vec<Bar>, tf: &'static str, rows: usize, mut skipped: usize, mut first_bad: Option<(usize, String)>, now: i64) -> Result<Read, String> {
    let before = bars.len();
    bars.retain(|b| b.t <= now);
    let n = before - bars.len();
    if n > 0 {
        skipped += n;
        first_bad = Some((0, format!("{n} {} after now", if n == 1 { "candle opens" } else { "candles open" })));
    }
    if bars.len() < 2 { return Err("Fewer than two candles open before now: the file's times are in the future.".into()); }
    Ok(Read { bars, tf, rows, skipped, first_bad, repeated: 0, changed: 0 })
}

fn apart(ms: i64) -> String {
    let m = ms / 60_000;
    if ms <= 0 { "no time".into() } else if ms < 60_000 { format!("{} seconds", ms / 1000) } else if m < 60 { format!("{m} minutes") } else if m < 1440 { format!("{} hours", m / 60) } else { format!("{} days", m / 1440) }
}

/// A market's name from a file's name: `BTCUSD_H1.csv` is `BTCUSD_H1`. Letters, digits, `.`, `-` and `_`.
fn symbol(name: &str) -> String {
    let stem = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let stem = stem.rsplit_once('.').map(|x| x.0).filter(|s| !s.is_empty()).unwrap_or(stem);
    let s: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c.to_ascii_uppercase() } else { '_' }).collect();
    let s = s.trim_matches(['_', '.', '-']).chars().take(24).collect::<String>();
    if s.is_empty() { "IMPORTED".into() } else { s }
}

/// `market.import {name, text}`: the candles of a CSV become (or are added to) the imported market called after the
/// file. Answers with what was read: `{market, tf, bars, read, added, skipped, first_bad, repeated, changed, first, last,
/// gaps}`: `repeated` lines had the time of another line, `changed` of them with other prices.
pub fn import(h: &Arc<Host>, a: &Value) -> Res {
    let text = str_of(a, "text")?;
    if text.len() > MOST_BYTES { return Err(bad("That file is larger than 160 MB. Cut it into parts and import them one after the other under the same name.")); }
    let r = parse(text).map_err(bad)?;
    let sym = symbol(a["name"].as_str().unwrap_or(""));
    let before = h.store.info(VENUE, &sym, r.tf).map(|x| x.bars).unwrap_or(0);
    h.store.merge(VENUE, &sym, r.tf, &r.bars)?;
    let x = h.store.info(VENUE, &sym, r.tf).ok_or_else(|| bad("The candles could not be stored."))?;
    let key = json!({ "venue": VENUE, "symbol": sym, "tf": r.tf });
    h.emit("data", json!({ "market": key, "state": "done" }));
    Ok(json!({ "market": key, "tf": r.tf, "bars": x.bars, "read": r.bars.len(), "added": x.bars.saturating_sub(before), "skipped": r.skipped, "repeated": r.repeated, "changed": r.changed,
        "first_bad": r.first_bad.map(|(n, why)| json!({ "line": if n > 0 { Some(n) } else { None }, "why": why })),
        "first": x.first, "last": x.last, "gaps": x.gaps.len(), "missing": x.gaps.iter().map(|g| g.bars).sum::<usize>() }))
}

/// The imported markets in the shape of a venue's list, so the chart's Market Watch can show them.
pub fn list(h: &Host) -> Value {
    let held = h.store.held();
    let mut seen: Vec<String> = Vec::new();
    let mut rows = Vec::new();
    for x in held.iter().filter(|x| x.venue == VENUE) {
        if seen.contains(&x.symbol) { continue; }
        seen.push(x.symbol.clone());
        let price = h.store.bars(VENUE, &x.symbol, &x.tf).ok().and_then(|b| b.last().map(|b| b.c));
        let p = price.unwrap_or(f64::NAN);
        // a file does not say how fine its prices are: as fine as a price of that size is usually written
        let decimals = if p >= 1000.0 { 1 } else if p >= 100.0 { 2 } else if p >= 1.0 { 3 } else if p >= 0.01 { 5 } else { 7 };
        let mut m = json!(data::Market { venue: VENUE.into(), symbol: x.symbol.clone(), name: x.symbol.clone(), price: p, change_24h: f64::NAN, volume_24h: f64::NAN,
            funding: f64::NAN, open_interest: f64::NAN, taker_fee: f64::NAN, price_decimals: decimals, size_decimals: 3, stock: None });
        m["held"] = json!(held.iter().filter(|y| y.venue == VENUE && y.symbol == x.symbol).map(|y| y.tf.clone()).collect::<Vec<_>>());
        rows.push(m);
    }
    json!({ "venue": VENUE, "t": crate::ctx::now_ms(), "fresh": true, "why": null, "problem": null, "banned_until": null, "markets": rows })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_read_the_ways_files_write_them() {
        let t = 1_772_373_600_000;   // 2026-03-01 14:00 UTC
        for s in ["1772373600", "1772373600000", "1772373600000000", "2026-03-01 14:00", "2026-03-01T14:00:00Z", "2026.03.01 14:00:00", "2026/03/01 14:00", "2026-03-01 16:00:00+02:00", "2026-03-01T09:00:00-0500", "\"2026-03-01 14:00:00.000\""] {
            assert_eq!(when(s), Some(t), "{s}");
        }
        assert_eq!(when("2026-03-01"), Some(t - 14 * 3_600_000));
        assert_eq!(when("1970-01-01"), Some(0));
        assert_eq!(when("2024-02-29 00:00"), Some(1_709_164_800_000));
        // the day first is two readings of one date: refused, not guessed
        for s in ["01/03/2026", "03-01-2026 14:00", "2026-13-01", "2026-03-01 25:00", "yesterday", "", "56.4"] { assert_eq!(when(s), None, "{s}"); }
    }

    #[test]
    fn a_csv_with_names_in_any_order() {
        let r = parse("Close,Volume,Time,Low,High,Open\n101,5,2026-03-01 00:00,99,102,100\n103,6,2026-03-01 01:00,100,104,101\n102,7,2026-03-01 02:00,101,103,103\n").unwrap();
        assert_eq!((r.tf, r.bars.len(), r.skipped), ("1h", 3, 0));
        assert_eq!(r.bars[1], Bar { t: 1_772_326_800_000, o: 101.0, h: 104.0, l: 100.0, c: 103.0, v: 6.0 });
    }

    #[test]
    fn the_export_of_mt5_and_a_file_without_a_first_line() {
        let mt5 = "<DATE>\t<TIME>\t<OPEN>\t<HIGH>\t<LOW>\t<CLOSE>\t<TICKVOL>\t<VOL>\t<SPREAD>\n2026.03.02\t00:00:00\t1.1000\t1.1010\t1.0990\t1.1005\t321\t0\t2\n2026.03.02\t00:05:00\t1.1005\t1.1020\t1.1000\t1.1015\t280\t0\t2\n2026.03.02\t00:10:00\t1.1015\t1.1016\t1.1001\t1.1002\t190\t0\t2\n";
        let r = parse(mt5).unwrap();
        assert_eq!((r.tf, r.bars.len()), ("5m", 3));
        assert_eq!((r.bars[0].t, r.bars[0].o, r.bars[2].c), (1_772_409_600_000, 1.1, 1.1002));
        // MT5's VOL is the real volume, zero on most symbols; it is what the column says
        assert_eq!(r.bars[0].v, 0.0);
        // MT4: no names, the date and the time in two cells, commas
        let r = parse("2026.03.02,00:00,1.1,1.101,1.099,1.1005,321\n2026.03.03,00:00,1.1005,1.102,1.1,1.1015,280\n2026.03.04,00:00,1.1015,1.1016,1.1001,1.1002,190\n").unwrap();
        assert_eq!((r.tf, r.bars.len(), r.bars[0].v), ("1d", 3, 321.0));
        // seconds since 1970 and semicolons, newest first, one bar twice: sorted, the later line wins
        let r = parse("1772330400;3;4;2;3.5;9\n1772326800;2;3;1;2.5;8\n1772323200;1;2;0.5;1.5;7\n1772326800;2;3;1;2.6;8\n").unwrap();
        assert_eq!((r.tf, r.bars.iter().map(|b| b.c).collect::<Vec<_>>()), ("1h", vec![1.5, 2.6, 3.5]));
        assert_eq!((r.repeated, r.changed), (1, 1));
    }

    #[test]
    fn lines_of_one_time_are_counted() {
        let one = "2026-03-01 00:00,1,2,1,2\n2026-03-01 01:00,1,2,1,2\n2026-03-01 02:00,1,2,1,2\n";
        // the same lines twice (two exports put together), then another market's prices at the same times
        for (more, want) in [("", (0, 0)), (one, (3, 0)), ("2026-03-01 00:00,7,8,7,8\n2026-03-01 01:00,1,2,1,2\n", (2, 1))] {
            let r = parse(&format!("time,open,high,low,close\n{one}{more}")).unwrap();
            assert_eq!((r.bars.len(), r.skipped, (r.repeated, r.changed)), (3, 0, want), "{more}");
        }
    }

    #[test]
    fn candles_after_now_are_left_out_and_said() {
        let csv = "time,open,high,low,close\n2026-03-01 00:00,1,2,1,2\n2026-03-01 01:00,1,2,1,2\n2026-03-01 02:00,1,2,1,2\n2026-03-01 03:00,1,2,1,2\n";
        let r = parse(csv).unwrap();
        let at_one = r.bars[1].t + 60_000; // 01:01 UTC: the 01:00 candle has opened, 02:00 and 03:00 have not
        let r = later(r.bars, r.tf, r.rows, r.skipped, r.first_bad, at_one).unwrap();
        assert_eq!((r.bars.len(), r.skipped, r.first_bad), (2, 2, Some((0, "2 candles open after now".to_string()))));
        let r = parse(csv).unwrap();
        assert!(later(r.bars.clone(), r.tf, r.rows, 0, None, r.bars[0].t).unwrap_err().contains("in the future"));
    }

    #[test]
    fn what_is_not_candles_is_refused_with_the_line() {
        assert_eq!(parse("").unwrap_err(), "The file is empty.");
        assert!(parse("hello world\nnothing here\n").unwrap_err().contains("does not look like a CSV"));
        assert_eq!(parse("time,open,high,low\n1,2,3,4\n").unwrap_err(), "No column is called close.");
        // one bad line among good ones is skipped and named
        let r = parse("time,open,high,low,close\n2026-03-01 00:00,100,102,99,101\n2026-03-01 01:00,101,100,99,103\n2026-03-01 02:00,103,104,101,102\n2026-03-01 03:00,102,105,101,104\n").unwrap();
        assert_eq!((r.bars.len(), r.skipped, r.first_bad), (3, 1, Some((3, "high is below the open or the close".to_string()))));
        // mostly unreadable: refused, with the first line that failed
        let e = parse("time,open,high,low,close\nx,1,2,0.5,1.5\ny,1,2,0.5,1.5\n2026-03-01 00:00,100,102,99,101\n").unwrap_err();
        assert!(e.starts_with("Fewer than two lines") && e.contains("Line 2: its time could not be read"), "{e}");
        // a timeframe the app does not have
        let e = parse("time,open,high,low,close\n2026-03-01 00:00,1,2,1,2\n2026-03-01 00:30,1,2,1,2\n2026-03-01 01:00,1,2,1,2\n").unwrap_err();
        assert!(e.starts_with("Most bars are 30 minutes apart."), "{e}");
        // bars that open off the hour are not hour bars
        let r = parse("time,open,high,low,close\n2026-03-01 00:00,1,2,1,2\n2026-03-01 01:00,1,2,1,2\n2026-03-01 02:00,1,2,1,2\n2026-03-01 02:30,1,2,1,2\n").unwrap();
        assert_eq!((r.bars.len(), r.skipped), (3, 1));
    }

    #[test]
    fn a_market_is_called_after_its_file() {
        assert_eq!(symbol("BTCUSD_H1.csv"), "BTCUSD_H1");
        assert_eq!(symbol("/Users/x/Downloads/eur usd (1).CSV"), "EUR_USD__1");
        assert_eq!(symbol("...csv"), "IMPORTED");
        assert_eq!(symbol(""), "IMPORTED");
    }
}
