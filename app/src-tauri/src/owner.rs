//! One Truefill at a time on one data folder. Two would run every paper bot twice, and a bot stopped in one would go on in
//! the other. A copy that finds another one at work opens nothing: it says so in the window and starts once that one is gone.
//!   app.lock     held by the copy the folder belongs to; app.json says who. The system frees it when the process ends.
//!   open/<pid>   every copy holds its own. A Truefill without one is 0.1.1 or older: those know no lock (Mac only: they
//!                are found by their process).
//!   front        written by a second start of the very same program: the copy at work brings its window to the front.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{json, Value};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, PartialEq)]
pub struct Other { pub pid: u32, pub version: Option<String>, pub app: String }

fn open(p: &Path) -> Option<File> {
    std::fs::create_dir_all(p.parent()?).ok()?;
    OpenOptions::new().read(true).write(true).create(true).truncate(false).open(p).ok()
}

fn taken(f: &File) -> bool { matches!(f.try_lock(), Err(TryLockError::WouldBlock)) }

/// The folder this process asked for, its mark in `open/`, and app.lock once it has it. Held until the process ends.
static HELD: Mutex<Vec<(PathBuf, Option<File>, Option<File>)>> = Mutex::new(Vec::new());

/// Take the folder for this copy, or say who has it.
pub fn take(root: &Path) -> Result<(), Other> {
    let mut held = HELD.lock().unwrap();
    if !held.iter().any(|h| h.0 == root) {
        // marks nobody holds are of copies that are gone; one a minute old at least, so not one that is being made right now
        for e in std::fs::read_dir(root.join("open")).into_iter().flatten().flatten() {
            let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|d| d.as_secs() > 60);
            if old && open(&e.path()).is_some_and(|f| !taken(&f)) { let _ = std::fs::remove_file(e.path()); }
        }
        let mark = open(&root.join("open").join(std::process::id().to_string()));
        if let Some(f) = &mark { let _ = f.lock(); }
        held.push((root.to_path_buf(), mark, None));
    }
    let mine = held.iter_mut().find(|h| h.0 == root).expect("just put there");
    if mine.2.is_some() { return Ok(()); }
    // a folder that can hold no lock (some network drives) is used as before
    let Some(f) = open(&root.join("app.lock")) else { return Ok(()) };
    if taken(&f) {
        // beside the lock, not in it: Windows lets nobody read a locked file
        let v: Value = std::fs::read(root.join("app.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
        return Err(Other { pid: v["pid"].as_u64().unwrap_or(0) as u32, version: v["version"].as_str().map(String::from), app: v["app"].as_str().unwrap_or_default().into() });
    }
    let _ = std::fs::write(root.join("app.json"), json!({ "pid": std::process::id(), "version": VERSION, "app": program() }).to_string());
    mine.2 = Some(f);
    Ok(())
}

/// Where this program is. An AppImage unpacks into a new folder at every start, so of one the file itself counts (its runtime says
/// which): a second start would else find "another" Truefill at work and not bring its window back.
fn program() -> String {
    let image = if cfg!(target_os = "linux") { std::env::var("APPIMAGE").ok().filter(|p| !p.is_empty()) } else { None };
    image.unwrap_or_else(|| std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default())
}

/// The copy at work is this very program: ask it for its window. False = another copy, this one must wait.
pub fn hand_over(root: &Path, o: &Other) -> bool {
    !o.app.is_empty() && o.app == program() && std::fs::write(root.join("front"), "").is_ok()
}

/// Was this copy asked for its window since the last look?
pub fn asked_to_front(root: &Path) -> bool { std::fs::remove_file(root.join("front")).is_ok() }

/// Another Truefill at work on this folder, or None: the folder is this copy's.
pub fn look(root: &Path) -> Option<Other> {
    if let Err(o) = take(root) { return Some(o); }
    older(root)
}

#[cfg(not(target_os = "macos"))]
fn older(_root: &Path) -> Option<Other> { None }

#[cfg(target_os = "macos")]
fn older(root: &Path) -> Option<Other> {
    let ps = |args: &[&str]| std::process::Command::new("/bin/ps").args(args).output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
    let moved = std::env::var("TRUEFILL_ROOT").ok().filter(|v| !v.is_empty());
    // `ps -x`: this person's processes, not those of other accounts on the Mac
    for l in ps(&["-xww", "-o", "pid=,command="]).lines() {
        let Some((pid, cmd)) = l.trim_start().split_once(' ') else { continue };
        let Some(app) = app_of(cmd.trim()) else { continue };
        let Ok(n) = pid.parse::<u32>() else { continue };
        if n == std::process::id() { continue; }
        let env = ps(&["-Eww", "-p", pid, "-o", "command="]);
        let marked = OpenOptions::new().read(true).write(true).open(root.join("open").join(pid)).is_ok_and(|f| taken(&f));
        if env.trim().is_empty() || !same_folder(env.trim(), moved.as_deref()) || marked { continue; }
        return Some(Other { pid: n, version: version_of(app).filter(|v| v != VERSION), app: app.into() });
    }
    None
}

/// The program of a Truefill in a command line (its path may have spaces in it). A self-check has a folder of its own.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn app_of(cmd: &str) -> Option<&str> {
    const APP: &str = "/Contents/MacOS/truefill-app";
    let end = cmd.find(APP)? + APP.len();
    let rest = &cmd[end..];
    (cmd.starts_with('/') && (rest.is_empty() || rest.starts_with(' ')) && !rest.contains("--self-check")).then(|| &cmd[..end])
}

/// Does a Truefill with this environment (`ps -E`: the command, then NAME=value ...) use the folder of this one?
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn same_folder(env: &str, moved: Option<&str>) -> bool {
    let theirs = env.split_once(" TRUEFILL_ROOT=").map(|x| x.1).filter(|t| !t.is_empty() && !t.starts_with(' '));
    match (moved, theirs) {
        (None, None) => true,
        (Some(m), Some(t)) => t.strip_prefix(m).is_some_and(|r| r.is_empty() || r.starts_with(' ')),
        _ => false,
    }
}

#[cfg(target_os = "macos")]
fn version_of(app: &str) -> Option<String> {
    let plist = format!("{}/Info.plist", app.strip_suffix("/MacOS/truefill-app")?);
    let o = std::process::Command::new("/usr/libexec/PlistBuddy").args(["-c", "Print :CFBundleShortVersionString", &plist]).output().ok().filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|v| !v.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_truefill_per_folder() {
        let root = std::env::temp_dir().join(format!("truefill-owner-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        // another copy has it: a lock of another open file counts like one of another process
        let theirs = open(&root.join("app.lock")).unwrap();
        theirs.lock().unwrap();
        std::fs::write(root.join("app.json"), json!({ "pid": 7, "version": "9.9.9", "app": "/A/Truefill.app/Contents/MacOS/truefill-app" }).to_string()).unwrap();
        let o = take(&root).unwrap_err();
        assert_eq!((o.pid, o.version.as_deref()), (7, Some("9.9.9")));
        assert!(!hand_over(&root, &o) && !asked_to_front(&root), "another program: it waits, the other one is left alone");
        assert!(hand_over(&root, &Other { app: program(), ..o }) && asked_to_front(&root) && !asked_to_front(&root), "the same program: its window is asked for, once");
        assert!(open(&root.join("open").join(std::process::id().to_string())).is_some_and(|f| taken(&f)), "this copy is marked while it waits");
        drop(theirs);
        assert!(take(&root).is_ok() && take(&root).is_ok());
        let me: Value = serde_json::from_slice(&std::fs::read(root.join("app.json")).unwrap()).unwrap();
        assert_eq!((me["pid"].as_u64(), me["version"].as_str()), (Some(std::process::id() as u64), Some(VERSION)));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_older_truefill_is_told_by_its_command_and_folder() {
        assert_eq!(app_of("/Volumes/My Disk/Truefill.app/Contents/MacOS/truefill-app"), Some("/Volumes/My Disk/Truefill.app/Contents/MacOS/truefill-app"));
        assert_eq!(app_of("/A/Truefill.app/Contents/MacOS/truefill-app --self-check"), None, "a self-check has a folder of its own");
        assert_eq!(app_of("grep /A/Truefill.app/Contents/MacOS/truefill-app"), None);
        assert_eq!(app_of("/A/Truefill.app/Contents/MacOS/truefill-app-two"), None);
        let env = "/A/truefill-app HOME=/Users/a TRUEFILL_ROOT=/tmp/one two PATH=/bin";
        assert!(same_folder(env, Some("/tmp/one two")) && !same_folder(env, Some("/tmp/one tw")) && !same_folder(env, None));
        assert!(same_folder("/A/truefill-app HOME=/Users/a", None) && !same_folder("/A/truefill-app HOME=/Users/a", Some("/tmp/x")));
    }
}
