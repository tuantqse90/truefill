//! `update.*`: whether a newer Truefill is out, and what changed.
//!
//! The app asks GitHub (`truefill_data::release`) at most once in `EVERY_MS` while the setting `updates` is on (on
//! by default; Settings, About), says a newer version ONCE in the bell, and opens What's new once after the app
//! itself was updated. Nothing installs itself and nothing is sent: the person downloads the disk image in the
//! browser (`app.open` lets the release's own addresses through) and drags it over the old app.
//!
//! What's new reads the changelog this build was made with (`CHANGELOG.md`, compiled in); a newer version's lines
//! come from the repository's copy, read with the check. Its shape is the page getchord.xyz/truefill's too
//! (Chord's web `components/truefill/truefillModel.ts` `parseChangelog`): `## <version> · <date>`, a line, `- ` items.

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use truefill_data::release::{self, Release};

use crate::ctx::{now_ms, Host, Res};

/// The changelog this build was made with.
const CHANGES: &str = include_str!("../../../../CHANGELOG.md");
/// The app's version (the host's, kept equal to `tauri.conf.json`'s).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const FILE: &str = "update.json";
/// A check by itself at most this often; "Check now" asks at once.
const EVERY_MS: i64 = 20 * 3_600_000;
/// The first look waits for the window and the venues' lists, then one look an hour whether a check is due.
const FIRST_WAIT: Duration = Duration::from_secs(20);
const LOOK: Duration = Duration::from_secs(3_600);

/// One version in the changelog.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub version: String,
    pub date: String,
    pub summary: String,
    pub items: Vec<String>,
}

/// `update.json`: what the last check found and what the person was already told.
#[derive(Default, Serialize, Deserialize)]
struct Kept {
    #[serde(default)]
    checked: i64,
    #[serde(default)]
    latest: Option<Release>,
    /// The entries of the repository's changelog later than this build (read with the check that found them).
    #[serde(default)]
    news: Vec<Entry>,
    #[serde(default)]
    error: Option<String>,
    /// The version the bell already announced.
    #[serde(default)]
    told: Option<String>,
    /// The version whose What's new was opened, or that was installed fresh (nothing to tell).
    #[serde(default)]
    seen: Option<String>,
}

pub fn call(h: &Arc<Host>, verb: &str, _a: &Value) -> Res {
    match verb {
        "state" => Ok(state(h, true)),
        "check" => {
            check(h);
            Ok(state(h, false))
        }
        "seen" => {
            let mut k = kept(h);
            k.seen = Some(VERSION.into());
            h.write(FILE, &k)?;
            Ok(state(h, false))
        }
        _ => super::unknown("update", verb),
    }
}

fn kept(h: &Host) -> Kept { h.read::<Kept>(FILE).unwrap_or_default() }
fn on(h: &Host) -> bool { super::app::settings(h)["updates"].as_bool().unwrap_or(true) }

/// What the screens show. `start` = the window asks as it opens: a first install marks its version seen there.
fn state(h: &Host, start: bool) -> Value {
    let mut k = kept(h);
    if start && k.seen.is_none() && super::app::settings(h)["setup_done"] != true {
        k.seen = Some(VERSION.into());
        let _ = h.write(FILE, &k);
    }
    let newer = k.latest.as_ref().filter(|r| release::later(&r.version, VERSION));
    let news: Vec<&Entry> = if newer.is_some() { k.news.iter().filter(|e| release::later(&e.version, VERSION)).collect() } else { vec![] };
    json!({
        "version": VERSION,
        "chip": if cfg!(windows) { "Windows" } else if cfg!(target_os = "linux") { "Linux" } else if std::env::consts::ARCH == "x86_64" { "Intel" } else { "Apple silicon" },
        "on": on(h),
        "checked": if k.checked > 0 { json!(k.checked) } else { Value::Null },
        "error": k.error,
        "latest": k.latest.as_ref().map(|r| r.version.clone()),
        "newer": newer.map(|r| json!({ "version": r.version, "date": r.date, "page": r.page, "image": release::image_for(r, std::env::consts::OS, std::env::consts::ARCH) })),
        "news": news,
        "whats_new": k.seen.as_deref() != Some(VERSION),
        "changes": entries(CHANGES),
    })
}

/// Asks GitHub now. A failure is kept as a sentence; the last good answer stays.
pub fn check(h: &Host) {
    take(h, release::releases(), || release::changelog().ok());
}

/// What a check found, kept, and said in the bell once per version. `changelog` is read only when a newer one is out.
fn take(h: &Host, got: Result<Vec<Release>, truefill_data::Error>, changelog: impl FnOnce() -> Option<String>) {
    let latest = got.as_ref().ok().and_then(|l| l.first().cloned());
    let newer = latest.as_ref().filter(|r| release::later(&r.version, VERSION)).cloned();
    // what changed since this build, as the repository's changelog says (the release is real whatever this says)
    let news = newer.as_ref().and_then(|_| changelog()).map(|t| entries(&t).into_iter().filter(|e| release::later(&e.version, VERSION)).collect::<Vec<_>>());
    let mut k = kept(h);
    k.checked = now_ms();
    match got {
        Ok(_) => {
            k.error = None;
            k.latest = latest;
            match (&newer, news) {
                (Some(_), Some(n)) => k.news = n,
                (Some(_), None) => {}
                (None, _) => k.news.clear(),
            }
            if let Some(r) = newer.filter(|r| k.told.as_deref() != Some(r.version.as_str())) {
                k.told = Some(r.version.clone());
                let text = k.news.iter().find(|e| e.version == r.version).map(|e| e.summary.replace('`', "").trim_end_matches('.').to_string()).filter(|s| !s.is_empty());
                h.emit("notify", json!({ "kind": "update", "title": format!("Truefill {} is out", r.version), "text": text.unwrap_or_else(|| "See what changed and download it".into()),
                    "link": "update", "icon": "down2", "tone": "yel" }));
            }
        }
        // the sentences are written for a venue: here it is GitHub that was asked
        Err(e) => k.error = Some(e.to_string().replacen("The venue", "GitHub", 1)),
    }
    let _ = h.write(FILE, &k);
}

/// The app and the development bridge start this once: a check when one is due, while the setting is on.
pub fn watch(h: &Arc<Host>) {
    let h = h.clone();
    let _ = std::thread::Builder::new().name("truefill-update".into()).spawn(move || {
        std::thread::sleep(FIRST_WAIT);
        loop {
            if on(&h) && now_ms() - kept(&h).checked >= EVERY_MS {
                check(&h);
            }
            std::thread::sleep(LOOK);
        }
    });
}

/// The versions of a changelog, in its order (newest first as written).
pub fn entries(md: &str) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    let mut in_item = false;
    for raw in md.lines() {
        let line = raw.trim_end();
        if let Some(head) = line.strip_prefix("## ") {
            let (version, date) = head.split_once(" · ").unwrap_or((head, ""));
            out.push(Entry { version: plain(version).trim_start_matches('v').to_string(), date: plain(date), ..Entry::default() });
            in_item = false;
            continue;
        }
        let Some(cur) = out.last_mut() else { continue };
        if line.starts_with("# ") {
            continue;
        }
        if line.trim().is_empty() {
            in_item = false;
            continue;
        }
        let text = line.trim_start();
        let lead = line.len() - text.len();
        if lead <= 3 && (text.starts_with("- ") || text.starts_with("* ")) {
            cur.items.push(plain(&text[2..]));
            in_item = true;
        } else if in_item && lead >= 2 {
            if let Some(last) = cur.items.last_mut() {
                last.push(' ');
                last.push_str(&plain(text));
            }
        } else if cur.summary.is_empty() {
            cur.summary = plain(text);
        } else {
            cur.summary.push(' ');
            cur.summary.push_str(&plain(text));
        }
    }
    out.retain(|e| !e.version.is_empty());
    out
}

/// Outside code: a link keeps its words and `**` / `*` go; code keeps its backticks (the screen draws it as code).
fn plain(s: &str) -> String {
    s.split('`')
        .enumerate()
        .map(|(i, part)| if i % 2 == 1 { part.to_string() } else { unlink(part).replace("**", "").replace('*', "") })
        .collect::<Vec<_>>()
        .join("`")
        .trim()
        .to_string()
}

/// `[words](address)` as its words.
fn unlink(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(open) = rest.find('[') {
        let Some(mid) = rest[open..].find("](").map(|m| open + m) else { break };
        let Some(close) = rest[mid..].find(')').map(|c| mid + c) else { break };
        out.push_str(&rest[..open]);
        out.push_str(&rest[open + 1..mid]);
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ctx::Config;
    use truefill_data::release::Image;

    fn host() -> (Arc<Host>, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!("truefill-update-{}-{}", std::process::id(), now_ms()));
        let h = Host::open(Config { root: root.clone(), python: "python3".into(), pythonpath: None }).unwrap();
        (h, root)
    }

    fn rel(v: &str) -> Release {
        let img = |end: &str| Image { name: format!("Truefill_{v}{end}"), url: format!("https://github.com/tuantqse90/truefill/releases/download/v{v}/Truefill_{v}{end}"), bytes: 46_000_000 };
        Release { version: v.into(), date: "2027-01-05".into(), page: format!("https://github.com/tuantqse90/truefill/releases/tag/v{v}"), images: vec![img("_aarch64.dmg"), img("_x64.dmg"), img("_x64-setup.exe"), img("_amd64.AppImage"), img("_aarch64.AppImage")] }
    }

    fn bell(h: &Host) -> Vec<Value> {
        h.notes(None)["list"].as_array().cloned().unwrap_or_default().into_iter().filter(|n| n["link"] == "update").collect()
    }

    #[test]
    fn a_newer_version_is_said_once_and_a_failure_keeps_the_last_answer() {
        let (h, root) = host();
        // nothing newer: nothing in the bell, and the changelog is not even read
        take(&h, Ok(vec![rel("0.0.9")]), || panic!("read without a newer version"));
        let s = state(&h, false);
        assert_eq!((s["latest"].as_str(), s["newer"].is_null(), bell(&h).len()), (Some("0.0.9"), true, 0));

        let next = "99.0.0";
        let md = format!("# Changelog\n\n## {next} · 5 Jan 2027\n\nA later one, with `code`.\n\n- One.\n\n## {VERSION} · 18 Dec 2026\n\nThis one.\n\n- Two.\n");
        take(&h, Ok(vec![rel(next), rel("0.0.9")]), || Some(md.clone()));
        let s = state(&h, false);
        assert_eq!(s["newer"]["version"], next);
        assert!(s["newer"]["image"]["url"].as_str().unwrap().ends_with(release::download_end(std::env::consts::OS, std::env::consts::ARCH)));
        assert_eq!(s["news"].as_array().unwrap().len(), 1, "only what is later than this build");
        let b = bell(&h);
        assert_eq!(b.len(), 1);
        assert_eq!(b[0]["title"], format!("Truefill {next} is out"));
        assert_eq!(b[0]["text"], "A later one, with code", "the bell adds the time after it");

        // the same version found again, and a check that fails: no second line, the answer stays
        take(&h, Ok(vec![rel(next)]), || Some(md.clone()));
        take(&h, Err(truefill_data::Error::Offline("no network".into())), || None);
        let s = state(&h, false);
        assert_eq!((s["newer"]["version"].as_str(), bell(&h).len()), (Some(next), 1));
        assert!(s["error"].as_str().is_some());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn whats_new_opens_once_after_an_update_never_on_a_first_install() {
        let (h, root) = host();
        // a first install (set-up not done): this version counts as seen
        assert_eq!(state(&h, true)["whats_new"], false);
        let (h2, root2) = host();
        // an app that was set up before this version (no update.json yet): What's new until it is opened
        assert_eq!(crate::dispatch(&h2, "settings.set", json!({ "setup_done": true }))["ok"], true);
        assert_eq!(state(&h2, true)["whats_new"], true);
        call(&h2, "seen", &json!({})).unwrap();
        assert_eq!(state(&h2, true)["whats_new"], false);
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(root2);
    }

    #[test]
    fn this_build_has_its_changelog_entry() {
        let e = entries(CHANGES);
        assert_eq!(e.first().map(|x| x.version.as_str()), Some(VERSION), "CHANGELOG.md starts with this version's entry: write it before a release");
        assert!(!e[0].summary.is_empty() && !e[0].items.is_empty() && !e[0].date.is_empty());
    }

    #[test]
    fn the_changelogs_shape() {
        let md = "# Changelog\n\nIntro, left out.\n\n## 0.1.1 · 18 Dec 2026\n\nThe update check, in `Settings`.\n\n- One,\n  carried on.\n- A [link](https://x.y) and **bold**.\n\n## v0.1.0 · 17 Dec 2026\n\nFirst.\n\n* Star item.\n";
        let e = entries(md);
        assert_eq!(e.len(), 2);
        assert_eq!((e[0].version.as_str(), e[0].date.as_str()), ("0.1.1", "18 Dec 2026"));
        assert_eq!(e[0].summary, "The update check, in `Settings`.");
        assert_eq!(e[0].items, ["One, carried on.", "A link and bold."]);
        assert_eq!((e[1].version.as_str(), e[1].items.len()), ("0.1.0", 1));
        assert_eq!(plain("in `a_b*c` and *x*"), "in `a_b*c` and x");
        assert!(entries("<html>rate limited</html>").is_empty());
    }
}
