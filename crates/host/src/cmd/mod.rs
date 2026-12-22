//! Commands by area. A command is `area.verb`; each area is one file with `pub fn call(host, verb, args) -> Res`.

use std::sync::Arc;

use serde_json::Value;

use crate::ctx::{missing, Host, Res};

pub mod account;
pub mod app;
pub mod bots;
pub mod combine;
pub mod fill;
pub mod helpers;
pub mod import;
pub mod ind;
pub mod live;
pub mod market;
pub mod paper;
pub mod publish;
pub mod quote;
pub mod secrets;
pub mod tell;
pub mod test;
pub mod update;

pub fn route(h: &Arc<Host>, cmd: &str, a: &Value) -> Res {
    let (area, verb) = cmd.split_once('.').unwrap_or((cmd, ""));
    match area {
        "app" | "job" | "settings" | "notify" => app::call(h, area, verb, a),
        "market" => market::call(h, verb, a),
        "ind" => ind::call(h, verb, a),
        "combine" => combine::call(h, verb, a),
        "bots" => bots::call(h, verb, a),
        "test" => test::call(h, verb, a),
        "paper" => paper::call(h, verb, a),
        "publish" => publish::call(h, verb, a),
        "fill" => fill::call(h, verb, a),
        "live" => live::call(h, verb, a),
        "quote" => quote::call(h, verb, a),
        "account" => account::call(h, verb, a),
        "update" => update::call(h, verb, a),
        _ => Err(missing(format!("there is no command {cmd}"))),
    }
}

/// First start: the sample market and the starter bots, so the app opens on something real with no network.
pub fn seed(h: &Arc<Host>) {
    market::seed(h);
    bots::seed(h);
    live::resume(h);
    tell::resume(h);
    quote::resume(h);
}

pub(crate) fn unknown(area: &str, verb: &str) -> Res { Err(missing(format!("there is no command {area}.{verb}"))) }
