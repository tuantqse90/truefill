// No console window on Windows in a release build.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // `truefill test my_bot.py --data candles.csv`: this program is the command too, and then no window opens
    #[cfg(not(windows))]
    if let Some(code) = truefill_app::command() { std::process::exit(code); }
    truefill_app::run()
}
