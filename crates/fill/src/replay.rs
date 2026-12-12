//! A recording laid out for questions about a moment: the time of every event, the book at any point, holes.

use crate::FillError;
use std::borrow::Cow;
use std::cell::RefCell;
use truefill_core::tape::{Book, Event};

/// A copy of the book is kept every so many events (at least this many, and at most `MARKS` copies in all), so
/// the book at any moment is a short replay from the nearest copy.
const STEP: usize = 2048;
const MARKS: usize = 256;
/// Books at the places asked for last. Questions come in runs that move forward in time (an order's seed, its
/// decision and its fill, then the same for the next moment), so the next answer is a few events further on.
const CURSORS: usize = 4;

pub(crate) struct Tape<'a> {
    pub ev: Cow<'a, [Event]>,
    /// The time of each event as the replay takes it: a time that goes back is taken as no gap, like `tape::encode`.
    pub at: Vec<i64>,
    step: usize,
    /// `marks[k]` is the book before event `k * step`.
    marks: Vec<Book>,
    cursors: RefCell<Vec<(usize, Book)>>,
    /// The first whole book. Nothing before it can be priced.
    pub first: Option<usize>,
}

impl<'a> Tape<'a> {
    pub fn new(ev: &'a [Event]) -> Self { Tape::of(Cow::Borrowed(ev)) }

    /// A tape that keeps its own events: one stretch of a recording that is read a stretch at a time.
    pub fn owned(ev: Vec<Event>) -> Tape<'static> { Tape::of(Cow::Owned(ev)) }

    fn of(ev: Cow<'a, [Event]>) -> Self {
        let step = STEP.max(ev.len() / MARKS + 1);
        let mut at = Vec::with_capacity(ev.len());
        let mut marks = Vec::with_capacity(ev.len() / step + 1);
        let (mut book, mut last, mut first) = (Book::default(), i64::MIN, None);
        for (i, e) in ev.iter().enumerate() {
            if i % step == 0 { marks.push(book.clone()); }
            last = last.max(e.t());
            at.push(last);
            if first.is_none() && matches!(e, Event::Book { .. }) { first = Some(i); }
            book.apply(e);
        }
        Tape { ev, at, step, marks, cursors: RefCell::new(Vec::with_capacity(CURSORS)), first }
    }

    /// When the recording can first be priced, and its last event.
    pub fn from(&self) -> Option<i64> { self.first.map(|i| self.at[i]) }
    pub fn to(&self) -> Option<i64> { self.at.last().copied() }

    /// How many events are stamped at or before `t`.
    pub fn upto(&self, t: i64) -> usize { self.at.partition_point(|x| *x <= t) }

    /// The book after the first `n` events.
    pub fn book(&self, n: usize) -> Book {
        let n = n.min(self.ev.len());
        if self.marks.is_empty() { return Book::default(); }
        let mut cursors = self.cursors.borrow_mut();
        // Start from the nearest place at or before `n`: one asked for lately, or a kept copy.
        let k = (n / self.step).min(self.marks.len() - 1);
        let near = cursors.iter().enumerate().filter(|(_, c)| c.0 <= n).max_by_key(|(_, c)| c.0).map(|(i, c)| (i, c.0));
        let (mut from, mut book) = match near {
            Some((i, at)) if at >= k * self.step => cursors.swap_remove(i),
            _ => (k * self.step, self.marks[k].clone()),
        };
        for e in &self.ev[from..n] { book.apply(e); }
        from = n;
        if cursors.len() >= CURSORS { cursors.remove(0); }
        cursors.push((from, book.clone()));
        book
    }

    /// The events at or before `t`, when `t` is a moment the recording can speak for: inside its span and not in
    /// a hole (a stretch longer than `gap_ms` with no event).
    pub fn fresh(&self, t: i64, gap_ms: i64) -> Result<usize, FillError> {
        let (Some(first), Some(to)) = (self.first, self.to()) else { return Err(FillError::Outside); };
        if t < self.at[first] || t > to { return Err(FillError::Outside); }
        let n = self.upto(t);
        // Strictly inside a hole: after its last event before and ahead of its first event after.
        if n < self.at.len() && t > self.at[n - 1] && self.at[n] - self.at[n - 1] > gap_ms { return Err(FillError::Gap); }
        Ok(n)
    }
}

/// A book that can be priced on: both sides there and not crossed.
pub(crate) fn sound(book: &Book) -> Result<(), FillError> {
    if book.is_empty() { return Err(FillError::NoBook); }
    if book.crossed() { return Err(FillError::Crossed); }
    Ok(())
}
