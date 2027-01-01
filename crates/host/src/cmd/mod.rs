//! Commands by area. A command is `area.verb`; each area is one file with `pub fn call(host, verb, args) -> Res`.

use std::sync::Arc;

use serde_json::Value;

use crate::ctx::{bad, missing, Host, Res};

pub mod app;
pub mod bots;
pub mod bring;
pub mod bring_price;
pub mod brought;
pub mod combine;
pub mod figures;
pub mod files;
pub mod fill;
pub mod helpers;
pub mod import;
pub mod ind;
pub mod live;
pub mod market;
pub mod paper;
pub mod publish;
pub mod quote;
pub mod report;
pub mod secrets;
pub mod split;
pub mod tell;
pub mod test;
pub mod update;

/// Bring trades (`bring.*`, cmd/brought.rs) is built, and off until its prices pass an independent check (#844, 22 Dec
/// 2026: orders that filled inside their bar near its open were priced at the open). The one switch is the line
/// `export const BRING: boolean = …;` of the screens (app/src/screens/bring/index.ts), which scripts/screens.ts reads
/// too: the host reads that same line when it is built, so the window and the host can not disagree.
const BRING_SCREENS: &str = include_str!("../../../../app/src/screens/bring/index.ts");
pub fn bring_switch() -> bool { BRING_SCREENS.contains("export const BRING: boolean = true;") }
/// The host answers `bring.*`: the switch is on, or this is the crate's own test of it (its tests stay while it is off).
pub fn bring_on() -> bool { bring_switch() || cfg!(test) }
pub const BRING_OFF: &str = "Bring trades is not in this version of Truefill.";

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
        "files" => files::call(h, verb, a),
        "report" => report::call(h, verb, a),
        "bring" if !bring_on() => Err(bad(BRING_OFF)),
        "bring" => brought::call(h, verb, a),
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
