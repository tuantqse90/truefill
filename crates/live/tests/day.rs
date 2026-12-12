//! True fill on a long recording that is on this machine: `TRUEFILL_TAPE=<file.tape>` names it (a day read from a
//! venue's files is the one worth trying). Skipped when the variable is not set.
//!
//! ```text
//! TRUEFILL_TAPE=... cargo test -p truefill-live --test day -- --nocapture
//! ```

use std::time::Instant;
use truefill_core::engine::Trade;
use truefill_core::tape::{Book, Event};
use truefill_fill::{check, check_paged, reach, Cfg};
use truefill_live::Reader;

fn trade(side: i8, t_in: i64, t_out: i64, inp: f64, out: f64, q: f64, why: &str) -> Trade {
    let gross = side as f64 * q * (out - inp);
    Trade { side, i: 0, j: 1, t_in, t_out, inp, out, q, why: why.into(), gross, fee: 0.0, fund: 0.0, net: gross, stop: None, take: None }
}

/// The memory this process holds now, in MB (as `ps` reports it).
fn held_mb() -> u64 {
    let out = std::process::Command::new("ps").args(["-o", "rss=", "-p", &std::process::id().to_string()]).output().ok();
    out.and_then(|o| String::from_utf8(o.stdout).ok()).and_then(|s| s.trim().parse::<u64>().ok()).unwrap_or(0) / 1024
}

#[test]
fn a_long_recording_is_checked_a_stretch_at_a_time() {
    let Ok(path) = std::env::var("TRUEFILL_TAPE") else { println!("skipped: TRUEFILL_TAPE names no recording"); return; };
    let mut file = Reader::open(std::path::Path::new(&path)).expect("the recording");
    let info = file.info().clone();
    println!("{} events from {} to {} ({:.1} h) in {} bytes", info.events, info.from, info.to, (info.to - info.from) as f64 / 3.6e6, info.bytes);
    let (from, to) = (info.from, info.to);
    let cfg = Cfg::new(100, 0.0005);
    // the page the app reads with; `TRUEFILL_PAGE` tries another (10 minutes held 560 MB on a day of SOL, 2 minutes 100)
    let page: i64 = std::env::var("TRUEFILL_PAGE").ok().and_then(|s| s.parse().ok()).unwrap_or(120_000);

    // the mid at a few moments of the recording, to place orders around
    let mid = |file: &mut Reader, t: i64| { let mut b = Book::default(); for e in file.read(t - 1_000, t).unwrap() { b.apply(&e); } b.mid().unwrap() };

    // 1. short trades of every kind: a stretch at a time gives what the whole reach gives at once
    let span = to - from;
    let (mut list, mut n) = (Vec::new(), 0);
    while n < 40 {
        let t = from + 60_000 + (span - 600_000) * n / 40 + n * 137;
        let m = mid(&mut file, t);
        let side = if n % 2 == 0 { 1i8 } else { -1 };
        let s = side as f64;
        let hold = [45_000, 150_000, 420_000][n as usize % 3];
        list.push(trade(side, t, t + hold, m, m * (1.0 - s * 0.0006), 20.0, "Stop"));
        list.push(trade(side, t, t + hold, m, m * (1.0 + s * 0.0006), 20.0, "Take"));
        list.push(trade(side, t, t + hold, m, m, 20.0, "Signal"));
        n += 1;
    }
    let started = Instant::now();
    let (mut rows, mut skips, mut longest) = (0, 0, 0usize);
    for t in &list {
        let (a, b) = reach(t, 60_000, &cfg);
        let ev = file.read(a, b).unwrap();
        longest = longest.max(ev.len());
        let whole = check(&ev, std::slice::from_ref(t), 60_000, &cfg);
        let paged = check_paged(&mut |a, b| file.read(a, b).unwrap(), std::slice::from_ref(t), 60_000, &cfg, 20_000);
        assert_eq!((&paged.rows, &paged.skips), (&whole.rows, &whole.skips), "the {} entered at {}", t.why, t.t_in);
        rows += whole.rows.len();
        skips += whole.skips.len();
    }
    println!("{} short trades: {rows} priced, {skips} refused, the same a stretch at a time as at once (the longest held {longest} events at once); {:.1} s; {} MB held", list.len(), started.elapsed().as_secs_f64(), held_mb());
    assert!(rows > list.len() / 2);

    // 2. orders that wait for the whole recording: a stop and a take no price of it reaches. Each is walked to the
    //    end, a page at a time, and is refused there.
    let m = mid(&mut file, from + 60_000);
    for (why, out) in [("Stop", m * 0.5), ("Take", m * 2.0)] {
        let t = trade(1, from + 60_000, to - 120_000, m, out, 20.0, why);
        let (started, mut most, mut pages) = (Instant::now(), 0usize, 0usize);
        let c = check_paged(&mut |a, b| { let ev = file.read(a, b).unwrap(); most = most.max(ev.len()); pages += 1; ev }, std::slice::from_ref(&t), 60_000, &cfg, page);
        println!("a {why} that is never reached: walked {:.1} h in {pages} stretches of at most {most} events, {:.1} s, {} MB held; refused: {:?}", (to - from) as f64 / 3.6e6, started.elapsed().as_secs_f64(), held_mb(), c.skips.first().map(|s| (s.at, s.why)));
        assert_eq!((c.rows.len(), c.skips.len()), (0, 1));
        // a stretch never holds more than its page and the minutes back to a whole book
        assert!((most as u64) < info.events / 4 || info.to - info.from < 4 * page, "{most} events at once");
    }

    // 3. the book is never crossed at the end of a moment, start to end
    let (started, mut book, mut crossed, mut moments, mut at) = (Instant::now(), Book::default(), 0u64, 0u64, from - 1);
    while at < to {
        let ev = file.read(at, at + page).unwrap();
        let mut i = ev.partition_point(|e| e.t() <= at);
        if at < from { i = 0; }
        while i < ev.len() {
            book.apply(&ev[i]);
            if i + 1 == ev.len() || ev[i + 1].t() > ev[i].t() { moments += 1; if !matches!(ev[i], Event::Trade { .. }) && book.crossed() { crossed += 1; } }
            i += 1;
        }
        at += page;
    }
    println!("{moments} moments, the book crossed at the end of {crossed}; {:.1} s; {} MB held", started.elapsed().as_secs_f64(), held_mb());
    assert_eq!(crossed, 0);
}
