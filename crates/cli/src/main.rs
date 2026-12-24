//! `truefill`: see `lib.rs`.

use std::io::IsTerminal;

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let (mut out, mut err) = (std::io::stdout(), std::io::stderr());
    let live = err.is_terminal();
    let code = truefill_cli::run(&argv, &mut truefill_cli::Io { out: &mut out, err: &mut err, live });
    std::process::exit(code);
}
