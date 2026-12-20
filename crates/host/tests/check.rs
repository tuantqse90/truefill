//! The packaged app's self-check (`truefill_host::check`), run here with the package's Python environment: every
//! check holds, so the figures it pins are the ones `cargo test` sees before a release is built. A change that moves
//! one is a change to the order book path: find out why before pinning the new figure.

use std::path::PathBuf;

use truefill_host::{check, Config, Host};

#[test]
fn the_self_check_holds_on_this_build() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("self-check-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.venv");
    let python = if cfg!(windows) { dir.join("Scripts/python.exe") } else { dir.join("bin/python") };
    assert!(python.exists(), "the check runs bots: make the Python environment first (README.md, Build and run)");
    let h = Host::open(Config { root: root.clone(), python, pythonpath: None }).expect("the data folder can be made");
    let a = check::self_check(&h, &root);
    println!("{a:#}");
    assert_eq!(a["golden"], true, "MaCross on the sample: {a}");
    assert_eq!(a["book"]["rule"]["ok"], true, "the built-in rule on the written recording: {}", a["book"]["rule"]);
    assert_eq!(a["book"]["maker"]["ok"], true, "the maker bot on the written recording: {}", a["book"]["maker"]);
    assert!(check::RULE.0 > 20 && check::MAKER.0 > 20, "the pinned answers trade");
    assert_eq!(a["ok"], true);
    h.workers.stop();
    drop(h);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_written_recording_is_the_same_every_time() {
    let (a, b) = (check::book_stream(), check::book_stream());
    assert_eq!(a.len(), b.len());
    assert!(a.iter().zip(&b).all(|(x, y)| format!("{x:?}") == format!("{y:?}")));
    assert!(a.len() > 7_200, "a book event every 100 ms for twelve minutes, and trades");
}
