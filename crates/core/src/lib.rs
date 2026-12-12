//! Truefill's maths. No I/O, no clock, no threads: the same input always gives the same output.
//!
//! * [`series`]: rolling maths over `Vec<f64>`.
//! * [`ind`]: the registry of indicators and what they draw ([`plot`]).
//! * [`engine`]: the bar engine every test and every paper bot runs on, and its statistics.
//! * [`rules`]: indicators as votes, and bots made of rules.

pub mod book;
pub mod data;
pub mod dataset;
pub mod engine;
pub mod ind;
pub mod plot;
pub mod rules;
pub mod series;
pub mod tape;

pub use data::Data;
pub use ind::{registry, Ind, Params};
pub use plot::Plot;
