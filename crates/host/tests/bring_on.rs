//! Bring trades (#844) is on since 0.1.6: the host answers it because the screens' switch is on (`cmd::bring_switch`, the line
//! in app/src/screens/bring/index.ts). With the switch off it refuses every `bring.*` with `cmd::BRING_OFF`, as 0.1.5 did.
//! The packaged app's self-check says the same of a release build.

use std::path::PathBuf;

use serde_json::json;
use truefill_host::{cmd, dispatch, Config, Host};

#[test]
fn bring_trades_follows_its_switch() {
    assert!(cmd::bring_switch() && cmd::bring_on(), "0.1.6 ships Bring trades (#844)");
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("bring-on-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let h = Host::open(Config { root: root.clone(), python: PathBuf::from("python3"), pythonpath: None }).expect("the data folder can be made");
    let v = dispatch(&h, "bring.list", json!({}));
    assert_eq!(v["ok"], true, "{v}");
    let v = dispatch(&h, "bring.read", json!({ "name": "t.csv", "text": "entry_time,exit_time,entry_price,exit_price,size\n" }));
    assert_ne!(v["error"]["message"], json!(cmd::BRING_OFF), "{v}");
    drop(h);
    let _ = std::fs::remove_dir_all(root);
}
