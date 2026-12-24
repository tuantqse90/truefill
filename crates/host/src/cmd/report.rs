//! `report.*`: what an error report (app/src/ui/report.ts) needs from this Mac. Nothing is sent from here or from the window: the
//! person reads the text, changes it, and sends it from their own mail program or browser, or not at all (#922).
//!
//! * `report.facts`: versions and counts only. No path, no name of a file or a bot.
//! * `report.save`: the text as the person left it, as a file under `exports/`.

use std::sync::Arc;

use serde_json::{json, Value};

use crate::ctx::{bad, failed, now_ms, str_of, write_atomic, Host, Res};

/// A report is about 1 KB; one that a person wrote a lot into still fits.
const MOST: usize = 100_000;

pub fn call(h: &Arc<Host>, verb: &str, a: &Value) -> Res {
    match verb {
        "facts" => Ok(facts(h)),
        "save" => save(h, str_of(a, "text")?, a["stamp"].as_str()),
        _ => super::unknown("report", verb),
    }
}

/// One line a system tool prints, or nothing. Only digits and dots pass: it is a version or a size.
fn said(tool: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(tool).args(args).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output().ok()?;
    let s = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (!s.is_empty() && s.len() < 24 && s.chars().all(|c| c.is_ascii_digit() || c == '.')).then_some(s)
}

fn facts(h: &Arc<Host>) -> Value {
    let mac = cfg!(target_os = "macos");
    let gb = |b: u64| (b as f64 / 1_073_741_824.0).round();
    let paper = super::paper::call(h, "list", &json!({})).ok();
    json!({
        "version": env!("CARGO_PKG_VERSION"),
        "system": if mac { "macOS" } else if cfg!(target_os = "windows") { "Windows" } else { "Linux" },
        "system_version": if mac { said("/usr/bin/sw_vers", &["-productVersion"]) } else { None },
        "apple": cfg!(target_arch = "aarch64"),
        "memory_gb": if mac { said("/usr/sbin/sysctl", &["-n", "hw.memsize"]).and_then(|s| s.parse().ok()).map(gb) } else { None },
        "free_gb": super::live::disk_free(&h.cfg.root).map(gb),
        "bots": super::bots::files(h).len(),
        "paper": paper.map(|p| p["total"]["running"].clone()),
    })
}

/// `stamp` is the time on the person's own clock, as the report's text has it (`2026-12-22-2114`). The host knows UTC only,
/// and takes that when the window sends none, or anything but digits in those places.
fn save(h: &Host, text: &str, stamp: Option<&str>) -> Res {
    if text.trim().is_empty() { return Err(bad("The report is empty.")); }
    if text.len() > MOST { return Err(bad("The report is longer than 100 KB. Make it shorter first.")); }
    let own = stamp.filter(|s| s.len() == 15 && s.bytes().enumerate().all(|(i, c)| if [4, 7, 10].contains(&i) { c == b'-' } else { c.is_ascii_digit() }));
    let (y, m, d, hh, mm) = super::test::civil(now_ms());
    let name = format!("truefill-error-report-{}.txt", own.map_or_else(|| format!("{y:04}-{m:02}-{d:02}-{hh:02}{mm:02}"), String::from));
    let p = h.path("exports").join(&name);
    std::fs::create_dir_all(h.path("exports")).and_then(|_| write_atomic(&p, text.as_bytes())).map_err(|e| failed(format!("The report could not be saved: {e}.")))?;
    Ok(json!({ "path": p.display().to_string(), "name": name }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_facts_hold_no_name_and_no_path() {
        let root = std::env::temp_dir().join(format!("truefill-report-SecretFolder-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let h = Host::open(crate::Config { root: root.clone(), python: "python3".into(), pythonpath: None }).unwrap();
        std::fs::create_dir_all(h.path("bots")).unwrap();
        std::fs::write(h.path("bots").join("my_secret_edge.py"), "KEY = 'abc'\n").unwrap();
        let f = call(&h, "facts", &json!({})).unwrap();
        assert!(f["bots"].as_u64().unwrap() >= 1);
        let s = f.to_string();
        for word in ["SecretFolder", "my_secret_edge", "abc", "/Users", "/home", "bots/"] { assert!(!s.contains(word), "{word} in {s}"); }
        if cfg!(target_os = "macos") { assert!(f["system_version"].is_string() && f["memory_gb"].as_f64().unwrap() >= 1.0, "{f}"); }

        // the person's own text, as they left it
        let r = call(&h, "save", &json!({ "text": "one line\n" })).unwrap();
        assert_eq!(std::fs::read_to_string(r["path"].as_str().unwrap()).unwrap(), "one line\n");
        assert!(call(&h, "save", &json!({ "text": "  \n" })).is_err());
        // its name has the clock of the text; what is no time never becomes a part of a path
        let r = call(&h, "save", &json!({ "text": "x", "stamp": "2026-12-22-2114" })).unwrap();
        assert_eq!(r["name"], "truefill-error-report-2026-12-22-2114.txt");
        for bad in ["../../../secret", "2026/12/22/2114", "2026-12-22-21:4", ""] {
            let r = call(&h, "save", &json!({ "text": "x", "stamp": bad })).unwrap();
            assert!(!r["name"].as_str().unwrap().contains(['/', ':']) && r["path"].as_str().unwrap().contains("exports"), "{r}");
        }
        drop(h);
        let _ = std::fs::remove_dir_all(root);
    }
}
