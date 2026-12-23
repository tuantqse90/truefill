//! Bring trades (#844) ships off in 0.1.5: the window has no way to it, and the host refuses it if it is called anyway
//! (`cmd::bring_switch`, the line in app/src/screens/bring/index.ts). The packaged app's self-check says the same of
//! a release build. Turn the first assert around when the switch goes on.

use std::path::PathBuf;

use serde_json::json;
use truefill_host::{cmd, dispatch, Config, Host};

#[test]
fn bring_trades_is_off_and_the_host_refuses_it_with_a_sentence() {
    assert!(!cmd::bring_switch(), "0.1.5 ships Bring trades off (#844): its prices have not passed the independent check");
    assert!(!cmd::bring_on(), "a build that is not the crate's own test follows the switch");
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("bring-off-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let h = Host::open(Config { root: root.clone(), python: PathBuf::from("python3"), pythonpath: None }).expect("the data folder can be made");
    for verb in ["bring.list", "bring.read", "bring.plan", "bring.start", "bring.view"] {
        let v = dispatch(&h, verb, json!({ "id": "x", "name": "t.csv", "text": "entry_time,exit_time,entry_price,exit_price,size\n" }));
        assert_eq!((v["ok"].clone(), v["error"]["message"].clone()), (json!(false), json!(cmd::BRING_OFF)), "{verb}: {v}");
    }
    // nothing of it was written
    assert!(!root.join("brought").exists());
    drop(h);
    let _ = std::fs::remove_dir_all(root);
}
