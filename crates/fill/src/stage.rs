//! What a recording holds, and its picture: the book's depth over time, the mid line, the trades.

use crate::replay::Tape;
use serde::Serialize;
use truefill_core::tape::{Book, Event};

/// A stretch of the recording with no event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Gap {
    pub from: i64,
    pub to: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Coverage {
    /// Time of the first and of the last event (0 when there is none).
    pub from: i64,
    pub to: i64,
    /// Events, and how many of them are whole books, level changes and public trades.
    pub events: usize,
    pub books: usize,
    pub levels: usize,
    pub trades: usize,
    /// Stretches with no event longer than the `gap_ms` asked for.
    pub gaps: Vec<Gap>,
    /// Time inside the span that is not in a hole.
    pub covered_ms: i64,
    /// Whether the first event is a whole book. Nothing before the first whole book can be priced.
    pub starts_with_book: bool,
    /// Time of the first whole book, when there is one.
    pub first_book: Option<i64>,
}

pub(crate) fn coverage(events: &[Event], gap_ms: i64) -> Coverage {
    let mut c = Coverage { from: 0, to: 0, events: events.len(), books: 0, levels: 0, trades: 0, gaps: Vec::new(), covered_ms: 0,
        starts_with_book: matches!(events.first(), Some(Event::Book { .. })), first_book: None };
    let mut last: Option<i64> = None;
    for e in events {
        // A time that goes back is taken as no gap.
        let t = last.map_or(e.t(), |l| l.max(e.t()));
        match e {
            Event::Book { .. } => { c.books += 1; if c.first_book.is_none() { c.first_book = Some(t); } }
            Event::Level { .. } => c.levels += 1,
            Event::Trade { .. } => c.trades += 1,
        }
        match last {
            None => c.from = t,
            Some(l) if t - l > gap_ms.max(0) => c.gaps.push(Gap { from: l, to: t }),
            _ => {}
        }
        last = Some(t);
    }
    c.to = last.unwrap_or(0);
    c.covered_ms = c.to - c.from - c.gaps.iter().map(|g| g.to - g.from).sum::<i64>();
    c
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct StageTrade {
    pub t: i64,
    pub price: f64,
    pub size: f64,
    /// The taker's side: 1 bought, -1 sold.
    pub side: i8,
}

/// The picture of a stretch of the recording.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Stage {
    pub t0: i64,
    pub t1: i64,
    /// Time steps and price steps of the grid.
    pub cols: usize,
    pub rows: usize,
    /// Column `c` is the book at `t0 + c * step_ms` (the last column is `t1`).
    pub step_ms: f64,
    /// Row `r` covers prices from `lo + r * tick` up to `lo + (r + 1) * tick`. Row 0 is the lowest.
    pub lo: f64,
    pub tick: f64,
    /// `rows * cols` cells, row by row: `depth[r * cols + c]` is the coins resting in that price step at that
    /// time. Asks are above zero, bids below zero. A step that holds both (the spread is narrower than a row)
    /// shows the larger side.
    pub depth: Vec<f32>,
    /// The largest cell, for scaling.
    pub max: f32,
    /// Best bid, best ask and mid price of each column. None where the recording can not say (before its first
    /// whole book, after its end, or a broken book).
    pub bid: Vec<Option<f64>>,
    pub ask: Vec<Option<f64>>,
    pub mid: Vec<Option<f64>>,
    /// Public trades between `t0` and `t1`.
    pub trades: Vec<StageTrade>,
}

/// The books at each column time, handed to `f` one after the other without rebuilding from the start.
fn each_column(tape: &Tape, t0: i64, step: f64, cols: usize, mut f: impl FnMut(usize, Option<&Book>)) {
    let (from, to) = (tape.from(), tape.to());
    let (mut book, mut n) = (Book::default(), 0usize);
    for c in 0..cols {
        let t = t0 + (c as f64 * step).round() as i64;
        let m = tape.upto(t);
        if m < n || m - n > 4096 { book = tape.book(m); } else { for e in &tape.ev[n..m] { book.apply(e); } }
        n = m;
        let inside = matches!((from, to), (Some(a), Some(b)) if t >= a && t <= b);
        f(c, if inside && !book.is_empty() && !book.crossed() { Some(&book) } else { None });
    }
}

pub(crate) fn stage(tape: &Tape, t0: i64, t1: i64, cols: usize, rows: usize) -> Stage {
    let t1 = t1.max(t0);
    // The grid is capped so a wrong argument can not ask for gigabytes.
    let (cols, rows) = (cols.min(4096), rows.min(2048));
    let step = if cols > 1 { (t1 - t0) as f64 / (cols - 1) as f64 } else { 0.0 };
    let mut s = Stage { t0, t1, cols, rows, step_ms: step, lo: 0.0, tick: 0.0, depth: vec![0.0; rows * cols], max: 0.0,
        bid: vec![None; cols], ask: vec![None; cols], mid: vec![None; cols], trades: Vec::new() };
    for (i, e) in tape.ev.iter().enumerate() {
        if let Event::Trade { price, size, side, .. } = e {
            let t = tape.at[i];
            if t >= t0 && t <= t1 { s.trades.push(StageTrade { t, price: *price, size: *size, side: *side }); }
        }
    }

    // First pass: the touch of every column, which gives the price range.
    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    each_column(tape, t0, step, cols, |c, book| {
        let Some((b, a)) = book.and_then(|x| Some((x.bid()?.0, x.ask()?.0))) else { return; };
        s.bid[c] = Some(b);
        s.ask[c] = Some(a);
        s.mid[c] = Some((a + b) / 2.0);
        low = low.min(b);
        high = high.max(a);
    });
    if rows == 0 || !(high >= low) { return s; }
    // Around the mid: the range the touch moved in, and as much again on each side (at least 5 bps).
    let pad = (high - low).max((high + low) / 2.0 * 0.0005);
    s.lo = low - pad;
    s.tick = (high + pad - s.lo) / rows as f64;
    if !(s.tick > 0.0) { return s; }

    // Second pass: the coins resting in every price step.
    let (lo, tick) = (s.lo, s.tick);
    let hi = lo + tick * rows as f64;
    let mut cells = vec![(0f64, 0f64); rows];
    let depth = &mut s.depth;
    let mut max = 0f32;
    each_column(tape, t0, step, cols, |c, book| {
        let Some(book) = book else { return; };
        for x in cells.iter_mut() { *x = (0.0, 0.0); }
        let row = |p: f64| (((p - lo) / tick) as usize).min(rows - 1);
        for (p, q) in book.bids(usize::MAX) { if p < lo { break; } if p < hi { cells[row(p)].0 += q; } }
        for (p, q) in book.asks(usize::MAX) { if p >= hi { break; } if p >= lo { cells[row(p)].1 += q; } }
        for (r, (bid, ask)) in cells.iter().enumerate() {
            let v = if ask >= bid { *ask as f32 } else { -(*bid as f32) };
            depth[r * cols + c] = v;
            max = max.max(v.abs());
        }
    });
    s.max = max;
    s
}
