//! `account.*`: who uses this copy of the app.
//!
//! An account is a name and a random 256-bit secret made on this machine. Nothing about it leaves the machine.
//! The secret lives in the system keychain (macOS Keychain, Windows Credential Manager). Its owner sees it as the
//! **recovery key**: the 256 bits and a 44-bit check, written as 15 groups of 4 letters and digits. Typing that
//! key on a machine signs in there. The account's number (`id`) is a one-way mark of the secret, safe to show.
//!
//! Files in the app folder, neither of which holds the secret:
//! * `account.json`: who is signed in (`id`, `name`, `created`, `key_saved`).
//! * `account.known.json`: accounts that signed out here, so that signing in again brings the name back.
//!
//! `TRUEFILL_KEYCHAIN=file` keeps the secret in `account.secret` (mode 0600) in the app folder instead of the
//! keychain, and saves the key file there instead of Documents: the development bridge runs outside the app and
//! must not touch the real keychain. `TRUEFILL_KEYCHAIN_SERVICE` names another keychain service (a throwaway one,
//! for a check by hand).
//!
//! The secret and the recovery key are never logged, never put in an event, never part of an error message.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::ctx::{bad, failed, flag, now_ms, str_of, write_atomic, Fail, Host, Res};

/// The keychain service the secret is filed under; the account's number is the item's account.
const SERVICE: &str = "xyz.truefill.account";
/// Crockford's base 32: no I, L, O or U, so a key read aloud or copied by hand has no look-alikes.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// 60 characters of 5 bits: 256 bits of secret, 44 bits of check.
const CHARS: usize = 60;
const NAME_MAX: usize = 20;

/// One change to the account at a time.
#[derive(Default)]
struct Turn(Mutex<()>);

pub fn call(h: &Arc<Host>, verb: &str, a: &Value) -> Res {
    match verb {
        "get" => Ok(get(h)),
        "local" => Ok(local(h)),
        "create" => create(h, a),
        "key" => key(h, a),
        "kept" => kept(h),
        "save_key" => save_key(h),
        "signin" => signin(h, a),
        "signout" => signout(h),
        "rename" => rename(h, a),
        "delete" => delete(h, a),
        "open_folder" => open_folder(h, a),
        "export" => export(h),
        _ => super::unknown("account", verb),
    }
}

/// Who is signed in, for the window frame: `null` when nobody is.
pub fn summary(h: &Host) -> Value {
    me(h).map(|a| json!({ "id": a["id"], "name": a["name"], "created": a["created"] })).unwrap_or(Value::Null)
}

// ---- the files

fn me(h: &Host) -> Option<Value> {
    h.read::<Value>("account.json").filter(|a| a["id"].is_string() && a["name"].is_string())
}
fn known(h: &Host) -> Vec<Value> {
    h.read::<Vec<Value>>("account.known.json").unwrap_or_default()
}
/// Keep the list of accounts that signed out here; an empty list leaves no file behind.
fn remember(h: &Host, list: &[Value]) {
    if list.is_empty() { let _ = gone(h.path("account.known.json")); } else { let _ = h.write("account.known.json", &list); }
}
fn show(a: &Value) -> Value {
    json!({ "id": a["id"], "name": a["name"], "created": a["created"], "key_saved": a["key_saved"] })
}
fn signed_out() -> Fail { Fail::new("signed_out", "Nobody is signed in.") }
fn gone(p: PathBuf) -> Result<(), Fail> {
    match std::fs::remove_file(p) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()), _ => Ok(()) }
}

/// A name as the person typed it: spaces tidied, 1 to 20 characters.
fn name_of(a: &Value) -> Result<String, Fail> {
    let n = str_of(a, "name").map_err(|_| bad("Pick a name first."))?.split_whitespace().collect::<Vec<_>>().join(" ");
    if n.is_empty() { return Err(bad("Pick a name first.")); }
    if n.chars().count() > NAME_MAX { return Err(bad(format!("A name is {NAME_MAX} characters at most."))); }
    if n.chars().any(|c| c.is_control()) { return Err(bad("A name is letters, digits and spaces.")); }
    Ok(n)
}

// ---- the secret, its number and its written form

fn sha(tag: &str, secret: &[u8; 32]) -> [u8; 32] {
    let mut s = Sha256::new();
    s.update(tag.as_bytes());
    s.update(secret);
    let d = s.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&d[..]);
    out
}

fn hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }
fn unhex(s: &str) -> Option<[u8; 32]> {
    let s = s.trim();
    if s.len() != 64 || !s.is_ascii() { return None; }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() { *o = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?; }
    Some(out)
}

/// The account's number: 16 hex digits that say nothing about the secret.
fn id_of(secret: &[u8; 32]) -> String { hex(&sha("truefill account id v1", secret)[..8]) }

/// The 44 bits that tell a mistyped key from a real one (the low half of the last byte is not used).
fn check(secret: &[u8; 32]) -> [u8; 6] {
    let d = sha("truefill recovery key v1", secret);
    let mut c = [0u8; 6];
    c.copy_from_slice(&d[..6]);
    c[5] &= 0xF0;
    c
}

/// The secret as the recovery key: `XXXX XXXX … XXXX`, 15 groups.
fn encode(secret: &[u8; 32]) -> String {
    let mut all = [0u8; 38];
    all[..32].copy_from_slice(secret);
    all[32..].copy_from_slice(&check(secret));
    let mut s = String::with_capacity(CHARS + CHARS / 4);
    for c in 0..CHARS {
        let mut v = 0usize;
        for k in 0..5 { let i = c * 5 + k; v = v << 1 | ((all[i / 8] >> (7 - i % 8)) & 1) as usize; }
        if c > 0 && c % 4 == 0 { s.push(' '); }
        s.push(ALPHABET[v] as char);
    }
    all.fill(0);
    s
}

fn wrong(message: impl Into<String>) -> Fail { Fail::new("wrong_key", message) }

/// A typed recovery key back to the secret. Spaces, dashes and case do not matter; O reads as 0, I and L as 1.
/// The message of a refusal never repeats what was typed.
fn decode(text: &str) -> Result<[u8; 32], Fail> {
    let mut vals: Vec<u8> = Vec::with_capacity(CHARS);
    for ch in text.chars() {
        if ch.is_whitespace() || ch == '-' { continue; }
        let u = match ch.to_ascii_uppercase() { 'O' => '0', 'I' | 'L' => '1', c => c };
        match ALPHABET.iter().position(|x| *x as char == u) {
            Some(v) => vals.push(v as u8),
            None => return Err(wrong("A recovery key holds only letters and digits. Check it for a slip of the finger.")),
        }
    }
    if vals.is_empty() { return Err(wrong("Type the recovery key first.")); }
    if vals.len() != CHARS { return Err(wrong(format!("A recovery key is 15 groups of 4. This one has {} characters, not {CHARS}.", vals.len()))); }
    let mut all = [0u8; 38];
    for (c, v) in vals.iter().enumerate() {
        for k in 0..5 { let i = c * 5 + k; all[i / 8] |= ((v >> (4 - k)) & 1) << (7 - i % 8); }
    }
    vals.fill(0);
    let mut secret = [0u8; 32];
    secret.copy_from_slice(&all[..32]);
    let ok = all[32..] == check(&secret);
    all.fill(0);
    if !ok { secret.fill(0); return Err(wrong("That key is not right: a letter or a digit is off. Check it against the one you saved.")); }
    Ok(secret)
}

// ---- where the secret is kept

enum Vault {
    /// The system keychain, under this service.
    System(String),
    /// A file in the app folder, for development.
    File(PathBuf),
}

fn in_folder() -> bool {
    std::env::var("TRUEFILL_KEYCHAIN").map(|v| v == "file").unwrap_or(false) || !cfg!(any(target_os = "macos", target_os = "windows"))
}

fn vault(h: &Host) -> Vault {
    if in_folder() { return Vault::File(h.path("account.secret")); }
    Vault::System(std::env::var("TRUEFILL_KEYCHAIN_SERVICE").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| SERVICE.to_string()))
}

/// Write a file only its owner can read, whole or not at all.
pub(crate) fn write_private(p: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = p.with_extension(format!("tmp{}", std::process::id()));
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    { use std::os::unix::fs::OpenOptionsExt; o.mode(0o600); }
    let mut f = o.open(&tmp)?;
    #[cfg(unix)]
    { use std::os::unix::fs::PermissionsExt; f.set_permissions(std::fs::Permissions::from_mode(0o600))?; }
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, p)
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod system {
    use super::Fail;
    use keyring::{Entry, Error};

    /// What the keychain said, in words that never hold the secret.
    fn refused(e: Error) -> Fail {
        let why = match e {
            Error::PlatformFailure(x) | Error::NoStorageAccess(x) => x.to_string(),
            Error::NoEntry => "the item is not there".to_string(),
            _ => "it did not take the item".to_string(),
        };
        Fail::new("keychain", format!("The keychain of this Mac refused: {why}."))
    }
    pub fn put(service: &str, id: &str, secret: &[u8; 32]) -> Result<(), Fail> {
        Entry::new(service, id).and_then(|e| e.set_secret(secret)).map_err(refused)
    }
    pub fn get(service: &str, id: &str) -> Result<Option<[u8; 32]>, Fail> {
        match Entry::new(service, id).and_then(|e| e.get_secret()) {
            Ok(mut v) => { let out = <[u8; 32]>::try_from(v.as_slice()).ok(); v.fill(0); Ok(out) }
            Err(Error::NoEntry) => Ok(None),
            Err(e) => Err(refused(e)),
        }
    }
    pub fn forget(service: &str, id: &str) -> Result<(), Fail> {
        match Entry::new(service, id).and_then(|e| e.delete_credential()) { Ok(()) | Err(Error::NoEntry) => Ok(()), Err(e) => Err(refused(e)) }
    }
}
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod system {
    use super::Fail;
    fn none() -> Fail { Fail::new("keychain", "This system has no keychain Truefill can use.") }
    pub fn put(_: &str, _: &str, _: &[u8; 32]) -> Result<(), Fail> { Err(none()) }
    pub fn get(_: &str, _: &str) -> Result<Option<[u8; 32]>, Fail> { Err(none()) }
    pub fn forget(_: &str, _: &str) -> Result<(), Fail> { Err(none()) }
}

impl Vault {
    fn put(&self, id: &str, secret: &[u8; 32]) -> Result<(), Fail> {
        match self {
            Vault::System(service) => system::put(service, id, secret),
            Vault::File(p) => { let mut text = hex(secret); let r = write_private(p, text.as_bytes()); text.clear(); Ok(r?) }
        }
    }
    /// The secret of this account, `None` when it is not kept here (any more).
    fn get(&self, id: &str) -> Result<Option<[u8; 32]>, Fail> {
        match self {
            Vault::System(service) => Ok(system::get(service, id)?.filter(|s| id_of(s) == id)),
            Vault::File(p) => Ok(std::fs::read_to_string(p).ok().and_then(|s| unhex(&s)).filter(|s| id_of(s) == id)),
        }
    }
    fn forget(&self, id: &str) -> Result<(), Fail> {
        match self {
            Vault::System(service) => system::forget(service, id),
            Vault::File(p) => gone(p.clone()),
        }
    }
}

// ---- the commands

/// Who is signed in, who was (the last account that signed out here), and where the secret is kept.
fn get(h: &Host) -> Value {
    let last = known(h).into_iter().next().map(|k| json!({ "name": k["name"] })).unwrap_or(Value::Null);
    json!({ "account": me(h).map(|a| show(&a)).unwrap_or(Value::Null), "last": last, "keychain": if in_folder() { "file" } else { "system" } })
}

fn create(h: &Arc<Host>, a: &Value) -> Res {
    let name = name_of(a)?;
    let turn = h.state::<Turn>();
    let _one = turn.0.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(now) = me(h) { return Err(Fail::new("signed_in", format!("You are signed in as {}. Sign out first.", now["name"].as_str().unwrap_or("someone")))); }
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret).map_err(|_| failed("This Mac could not make a random key, so no account was made."))?;
    let id = id_of(&secret);
    let v = vault(h);
    v.put(&id, &secret)?;
    let acc = json!({ "id": id, "name": name, "created": now_ms(), "key_saved": null });
    if let Err(e) = h.write("account.json", &acc) { let _ = v.forget(&id); secret.fill(0); return Err(e); }
    let key = encode(&secret);
    secret.fill(0);
    h.emit("account", json!({ "signed_in": true }));
    Ok(json!({ "account": show(&acc), "key": key }))
}

/// The recovery key again. The screen asks the person first and says so with `sure`.
fn key(h: &Host, a: &Value) -> Res {
    if !flag(a, "sure") { return Err(bad("The key opens the account: ask before showing it.")); }
    let acc = me(h).ok_or_else(signed_out)?;
    let mut secret = secret_of(h, &acc)?;
    let key = encode(&secret);
    secret.fill(0);
    Ok(json!({ "key": key }))
}

fn secret_of(h: &Host, acc: &Value) -> Result<[u8; 32], Fail> {
    vault(h).get(acc["id"].as_str().unwrap_or(""))?.ok_or_else(|| Fail::new("key_gone", "The key is not in the keychain of this Mac any more. Sign out, then sign in with your recovery key."))
}

/// The person says the key is kept somewhere safe.
fn kept(h: &Host) -> Res {
    let turn = h.state::<Turn>();
    let _one = turn.0.lock().unwrap_or_else(|e| e.into_inner());
    let mut acc = me(h).ok_or_else(signed_out)?;
    if acc["key_saved"].is_null() { acc["key_saved"] = json!(now_ms()); h.write("account.json", &acc)?; }
    Ok(json!({ "account": show(&acc) }))
}

/// The key as a text file in Documents (in the app folder when the secret is kept there too).
fn save_key(h: &Host) -> Res {
    let turn = h.state::<Turn>();
    let _one = turn.0.lock().unwrap_or_else(|e| e.into_inner());
    let mut acc = me(h).ok_or_else(signed_out)?;
    let name = acc["name"].as_str().unwrap_or("").to_string();
    let mut secret = secret_of(h, &acc)?;
    let mut key = encode(&secret);
    secret.fill(0);
    let (dir, folder) = match documents().filter(|_| !in_folder()) { Some(d) => (d, "Documents"), None => (h.path(""), "the data folder") };
    let safe: String = name.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c }).collect();
    let file = format!("Truefill recovery key, {}.txt", safe.trim_matches('.'));
    let rows: Vec<String> = key.split(' ').collect::<Vec<_>>().chunks(3).map(|r| r.join("  ")).collect();
    let mut text = format!("Truefill recovery key\n\nAccount  {name}\nMade     {}\n\n{}\n\nThis key opens the account on any Mac that runs Truefill.\nAnyone who has it can open the account. Nobody can send it to you again.\n",
        day(acc["created"].as_i64().unwrap_or(0)), rows.join("\n"));
    key.clear();
    let done = write_private(&dir.join(&file), text.as_bytes());
    text.clear();
    done.map_err(|e| Fail::new("io", format!("The file could not be written to {folder} ({e}). Copy the key instead.")))?;
    if acc["key_saved"].is_null() { acc["key_saved"] = json!(now_ms()); h.write("account.json", &acc)?; }
    Ok(json!({ "folder": folder, "file": file, "account": show(&acc) }))
}

/// Sign in by typing the recovery key. A key this Mac has seen brings its name back; a key from another Mac
/// needs a name (nothing is fetched from anywhere): without one the answer is `{need_name: true}` and nothing changes.
fn signin(h: &Arc<Host>, a: &Value) -> Res {
    let mut secret = decode(a["key"].as_str().unwrap_or(""))?;
    let id = id_of(&secret);
    let turn = h.state::<Turn>();
    let _one = turn.0.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(now) = me(h) {
        secret.fill(0);
        return Err(Fail::new("signed_in", format!("You are signed in as {}. Sign out first.", now["name"].as_str().unwrap_or("someone"))));
    }
    let mut list = known(h);
    let acc = match list.iter().position(|k| k["id"] == id.as_str()) {
        Some(i) => { let mut k = list.remove(i); if k["key_saved"].is_null() { k["key_saved"] = json!(now_ms()); } k }
        None if a["name"].is_null() => { secret.fill(0); return Ok(json!({ "need_name": true })); }
        None => json!({ "id": id, "name": name_of(a)?, "created": now_ms(), "key_saved": now_ms() }),
    };
    let v = vault(h);
    let put = v.put(&id, &secret);
    secret.fill(0);
    put?;
    if let Err(e) = h.write("account.json", &acc) { let _ = v.forget(&id); return Err(e); }
    remember(h, &list);
    h.emit("account", json!({ "signed_in": true }));
    Ok(json!({ "account": show(&acc) }))
}

/// Sign out: the secret leaves this Mac, the name stays known for the next sign in. The files of the app stay.
fn signout(h: &Arc<Host>) -> Res {
    let turn = h.state::<Turn>();
    let _one = turn.0.lock().unwrap_or_else(|e| e.into_inner());
    let Some(acc) = me(h) else { return Ok(json!({ "ok": true })) };
    let id = acc["id"].as_str().unwrap_or("").to_string();
    vault(h).forget(&id)?;
    let mut list = known(h);
    list.retain(|k| k["id"] != id.as_str());
    list.insert(0, show(&acc));
    list.truncate(8);
    remember(h, &list);
    gone(h.path("account.json"))?;
    h.emit("account", json!({ "signed_in": false }));
    Ok(json!({ "ok": true }))
}

fn rename(h: &Arc<Host>, a: &Value) -> Res {
    let name = name_of(a)?;
    let turn = h.state::<Turn>();
    let _one = turn.0.lock().unwrap_or_else(|e| e.into_inner());
    let mut acc = me(h).ok_or_else(signed_out)?;
    acc["name"] = json!(name);
    h.write("account.json", &acc)?;
    h.emit("account", json!({ "signed_in": true }));
    Ok(json!({ "account": show(&acc) }))
}

/// Delete the account: its secret, its name, what this Mac remembers of it. Bots, tests and market data stay.
/// `name` is the account's name typed by the person, the confirmation the screen asks for.
fn delete(h: &Arc<Host>, a: &Value) -> Res {
    let turn = h.state::<Turn>();
    let _one = turn.0.lock().unwrap_or_else(|e| e.into_inner());
    let acc = me(h).ok_or_else(signed_out)?;
    let (id, name) = (acc["id"].as_str().unwrap_or("").to_string(), acc["name"].as_str().unwrap_or("").to_string());
    if a["name"].as_str().unwrap_or("").trim().to_lowercase() != name.trim().to_lowercase() { return Err(bad(format!("Type {name} to delete the account."))); }
    vault(h).forget(&id)?;
    let mut list = known(h);
    list.retain(|k| k["id"] != id.as_str());
    remember(h, &list);
    gone(h.path("account.json"))?;
    h.emit("account", json!({ "signed_in": false }));
    Ok(json!({ "ok": true }))
}

// ---- what is on this Mac (the Account and Settings screens show it; it is the same signed in or out)

/// Files and bytes under a folder. Links are not followed.
fn weigh(p: &Path, depth: usize) -> (u64, u64) {
    let (mut files, mut bytes) = (0, 0);
    let Ok(dir) = std::fs::read_dir(p) else { return (0, 0) };
    for e in dir.filter_map(|e| e.ok()) {
        let Ok(m) = e.metadata() else { continue };
        if m.is_dir() { if depth < 12 { let (f, b) = weigh(&e.path(), depth + 1); files += f; bytes += b; } }
        else if m.is_file() { files += 1; bytes += m.len(); }
    }
    (files, bytes)
}

/// Files in a folder (not below it) whose name passes `keep`, and their bytes.
fn count(p: &Path, keep: impl Fn(&str) -> bool) -> (u64, u64) {
    let Ok(dir) = std::fs::read_dir(p) else { return (0, 0) };
    dir.filter_map(|e| e.ok()).filter(|e| e.file_name().to_str().map(|n| !n.starts_with('.') && keep(n)).unwrap_or(false))
        .filter_map(|e| e.metadata().ok()).filter(|m| m.is_file()).fold((0, 0), |(n, b), m| (n + 1, b + m.len()))
}

/// How many markets are on this Mac: a market counts once, whatever timeframes are held of it.
pub fn markets(h: &Host) -> usize {
    h.store.held().into_iter().map(|x| (x.venue, x.symbol)).collect::<std::collections::HashSet<_>>().len()
}

fn local(h: &Host) -> Value {
    let (bots, bots_bytes) = count(&h.path("bots"), |n| n.ends_with(".py"));
    let (tests, _) = count(&h.path("tests"), |n| n.ends_with(".json") && n != "index.json");
    let (_, tests_bytes) = weigh(&h.path("tests"), 0);
    let (paper, _) = count(&h.path("paper"), |n| n.ends_with(".json"));
    let (_, data_bytes) = weigh(&h.path("data"), 0);
    let (_, all) = weigh(&h.path(""), 0);
    json!({
        "folder": h.cfg.root.display().to_string(),
        "bots": { "files": bots, "bytes": bots_bytes },
        "tests": { "count": tests, "bytes": tests_bytes },
        "paper": { "count": paper },
        "data": { "markets": markets(h), "bytes": data_bytes },
        "other_bytes": all.saturating_sub(bots_bytes + tests_bytes + data_bytes),
        "bytes": all,
    })
}

/// The folders an export takes whole, and what is left where it is: market data and the book's recordings (they
/// download again and are large), the cache, earlier exports, and everything of the account.
const EXPORTED: [&str; 7] = ["bots", "indicators", "tests", "optimise", "fills", "paper", "quotes"];

/// `account.export`: the person's own work in one zip under `exports/`: bots, own indicators, tests, optimise
/// results, true fill answers, paper bots, market making runs, the settings, both kinds of alert, and the paper journal as a CSV. `{path, name, files, bytes}`.
fn export(h: &Arc<Host>) -> Res {
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for dir in EXPORTED {
        let Ok(list) = std::fs::read_dir(h.path(dir)) else { continue };
        let mut names: Vec<String> = list.filter_map(|e| e.ok()).filter(|e| e.metadata().map(|m| m.is_file()).unwrap_or(false))
            .filter_map(|e| e.file_name().to_str().map(String::from)).filter(|n| !n.starts_with('.') && !n.ends_with(".tmp")).collect();
        names.sort();
        for n in names { if let Ok(b) = std::fs::read(h.path(dir).join(&n)) { files.push((format!("{dir}/{n}"), b)); } }
    }
    for f in ["settings.json", "alerts.json", "crossings.json"] { if let Ok(b) = std::fs::read(h.path(f)) { files.push((f.into(), b)); } }
    let kept = files.len();
    files.push(("journal.csv".into(), super::paper::journal_csv(h).into_bytes()));
    files.push(("README.txt".into(), format!("Truefill export, {} files.\n\nbots/        your bots (Python)\nindicators/  your own indicators (Python)\ntests/       saved tests\noptimise/    the last optimise run of each bot\nfills/       the last true fill check of each bot\npaper/       paper bots: their state and the code each one runs\nquotes/      market making: tests on recordings and the quote bots on paper\nsettings.json\nalerts.json  the Tell me at 80% alerts that are on\ncrossings.json  the Tell me when alerts: a price crossing a line or an indicator\njournal.csv  every entry and exit of the paper bots, oldest first\n\nMarket data and order book recordings are not here: they download again. Nothing of the account is here.\nTo bring it back, copy the folders into Truefill's data folder (Account, Every file, Open in Finder).\n", kept).into_bytes()));
    let now = now_ms();
    let (y, m, d, hh, mm) = super::test::civil(now);
    let zip = crate::zip::pack(&files, (y, m, d, hh, mm)).map_err(|e| failed(format!("The export could not be packed: {e}.")))?;
    std::fs::create_dir_all(h.path("exports")).map_err(|e| failed(format!("The export could not be saved: {e}.")))?;
    let name = format!("truefill-{y:04}-{m:02}-{d:02}-{hh:02}{mm:02}.zip");
    let p = h.path("exports").join(&name);
    write_atomic(&p, &zip).map_err(|e| failed(format!("The export could not be saved: {e}.")))?;
    Ok(json!({ "path": p.display().to_string(), "name": name, "files": files.len(), "bytes": zip.len() }))
}

/// Show the app's folder in Finder (Explorer on Windows); with `path`, a file of that folder, selected.
fn open_folder(h: &Host, a: &Value) -> Res {
    let tool = if cfg!(target_os = "macos") { "open" } else if cfg!(target_os = "windows") { "explorer" } else { "xdg-open" };
    let mut cmd = std::process::Command::new(tool);
    // only a file inside the data folder is shown
    match a["path"].as_str().map(PathBuf::from).filter(|p| p.starts_with(&h.cfg.root) && !p.components().any(|c| c == std::path::Component::ParentDir) && p.exists()) {
        Some(p) if cfg!(target_os = "macos") => { cmd.arg("-R").arg(p); }
        Some(p) if cfg!(target_os = "windows") => { cmd.arg(format!("/select,{}", p.display())); }
        Some(p) => { cmd.arg(p.parent().unwrap_or(&h.cfg.root)); }
        None => { cmd.arg(&h.cfg.root); }
    }
    let done = cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
    match done {
        // Explorer answers 1 even when the window opened.
        Ok(s) if s.success() || cfg!(target_os = "windows") => Ok(json!({ "ok": true, "folder": h.cfg.root.display().to_string() })),
        _ => Err(failed(format!("The folder could not be opened. It is at {}.", h.cfg.root.display()))),
    }
}

fn documents() -> Option<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    let d = PathBuf::from(home).join("Documents");
    d.is_dir().then_some(d)
}

/// `11 Dec 2026` (UTC) for a time in milliseconds.
fn day(ms: i64) -> String {
    let z = ms.div_euclid(86_400_000) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{d:02} {} {y}", ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][(m - 1) as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_takes_the_tell_me_when_alerts_too() {
        let root = std::env::temp_dir().join(format!("truefill-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let h = Host::open(crate::ctx::Config { root: root.clone(), python: "python3".into(), pythonpath: None }).unwrap();
        let before = export(&h).unwrap()["files"].as_u64().unwrap();
        std::fs::write(root.join("crossings.json"), b"[]").unwrap();
        let after = export(&h).unwrap();
        assert_eq!(after["files"].as_u64().unwrap(), before + 1);
        let zip = std::fs::read(after["path"].as_str().unwrap()).unwrap();
        assert!(zip.windows(14).any(|w| w == b"crossings.json"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_key_reads_back_and_a_slip_is_refused() {
        let mut secret = [0u8; 32];
        for (i, b) in secret.iter_mut().enumerate() { *b = (i as u8).wrapping_mul(37).wrapping_add(11); }
        let key = encode(&secret);
        assert_eq!(key.len(), 74);
        assert_eq!(key.split(' ').count(), 15);
        assert!(key.split(' ').all(|g| g.len() == 4 && g.bytes().all(|c| ALPHABET.contains(&c))));
        assert_eq!(decode(&key).unwrap(), secret);
        // case, spaces and dashes do not matter; O, I and L read as the digits they look like
        let loose = key.to_lowercase().replace(' ', "-").replace('0', "o").replace('1', "l");
        assert_eq!(decode(&loose).unwrap(), secret);
        // one character changed, anywhere: refused, and the message does not repeat the key
        for at in [0usize, 30, 59] {
            let mut chars: Vec<char> = key.chars().filter(|c| *c != ' ').collect();
            chars[at] = if chars[at] == 'A' { 'B' } else { 'A' };
            let e = decode(&chars.iter().collect::<String>()).unwrap_err();
            assert_eq!(e.code, "wrong_key");
            assert!(key.split(' ').all(|g| !e.message.contains(g)));
        }
        assert_eq!(decode("K7QF 2MXA").unwrap_err().code, "wrong_key");
        assert_eq!(decode("").unwrap_err().code, "wrong_key");
        // the number is the same for the same secret and tells nothing else
        assert_eq!(id_of(&secret), id_of(&decode(&key).unwrap()));
        assert_eq!(id_of(&secret).len(), 16);
    }

    #[test]
    fn days() {
        assert_eq!(day(0), "01 Jan 1970");
        assert_eq!(day(1_797_000_000_000), "11 Dec 2026");
        assert_eq!(day(1_709_164_800_000), "29 Feb 2024");
    }
}
