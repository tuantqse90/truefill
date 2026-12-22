//! What must never leave this computer in a bot someone publishes (board #704): the rules Chord's server keeps
//! (`packages/api/src/services/published/secrets.ts`), looked at here first, before the code goes. The server looks again
//! when the draft comes in. Change a rule there, change it here.
//!
//! `regex` has no look-around: where the server's rule looks at the letter before or after a match, the match here is
//! the longest run of its letters and that letter is checked by hand, which comes to the same.

use std::collections::HashSet;
use std::sync::OnceLock;

use regex::Regex;

/// The first thing found: its line in the code (1-based), or `None` when it is somewhere else in what is sent.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub line: Option<usize>,
    pub what: &'static str,
}

impl Found {
    /// The sentence the sheet shows, the server's own words.
    pub fn words(&self) -> String {
        format!("{} holds {}. Take it out first.", self.line.map_or("What you send".to_string(), |l| format!("Line {l}")), self.what)
    }
}

/// The 2048 words of a wallet phrase (BIP-39, English).
fn words() -> &'static HashSet<&'static str> {
    static W: OnceLock<HashSet<&'static str>> = OnceLock::new();
    W.get_or_init(|| include_str!("words.txt").lines().filter(|l| !l.is_empty()).collect())
}

fn word(c: char) -> bool { c.is_ascii_alphanumeric() || c == '_' }
fn before(t: &str, at: usize) -> Option<char> { t[..at].chars().next_back() }

type Edge = fn(&str, usize, usize) -> bool;
struct Rule {
    re: Regex,
    what: &'static str,
    /// Whether a match at `start..end` stands as the server's rule would take it.
    ok: Edge,
}

fn any(_: &str, _: usize, _: usize) -> bool { true }
/// 32 bytes in hex, alone: an EVM private key.
fn hex_key(t: &str, s: usize, e: usize) -> bool {
    let m = &t[s..e];
    let hex = m.strip_prefix("0x").unwrap_or(m);
    hex.len() == 64 && !before(t, s).is_some_and(|c| c.is_ascii_hexdigit() || c == 'x')
}
/// A Solana secret key in base58: 86 to 90 of its letters in a row.
fn b58_key(_: &str, s: usize, e: usize) -> bool { (86..=90).contains(&(e - s)) }
/// A Telegram bot's token.
fn bot_token(t: &str, s: usize, e: usize) -> bool {
    let (digits, tail) = t[s..e].split_once(':').unwrap_or(("", ""));
    (8..=10).contains(&digits.len()) && tail.len() == 35 && !before(t, s).is_some_and(|c| word(c) || c == ':')
}
fn alone(t: &str, s: usize, _: usize) -> bool { !before(t, s).is_some_and(|c| word(c) || c == '-') }
/// A home folder, unless it is one nobody is named by.
fn home(t: &str, s: usize, e: usize) -> bool {
    let m = &t[s..e];
    let name = m.rsplit(['/', '\\']).next().unwrap_or("");
    let first: String = name.chars().take_while(|c| word(*c)).collect();
    !["Shared", "runner", "user", "username", "you", "name", "me"].contains(&first.as_str())
}

fn rules() -> &'static [Rule] {
    static R: OnceLock<Vec<Rule>> = OnceLock::new();
    R.get_or_init(|| {
        let r = |re: &str, what: &'static str, ok: Edge| Rule { re: Regex::new(re).expect("a secret rule"), what, ok };
        vec![
            r(r"-----BEGIN [A-Z ]*PRIVATE KEY-----", "a key", any),
            r(r"(?:0x)?[0-9a-fA-F]+", "a key", hex_key),
            r(r"[1-9A-HJ-NP-Za-km-z]+", "a key", b58_key),
            r(r"\[\s*(?:[0-9]{1,3}\s*,\s*){63}[0-9]{1,3}\s*\]", "a key", any),
            r(r"[0-9]+:[A-Za-z0-9_-]+", "a bot token", bot_token),
            r(r"(?:sk-(?:ant-|proj-)?[A-Za-z0-9_-]{20,}|xox[abprs]-[A-Za-z0-9-]{10,}|gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{30,}|AKIA[0-9A-Z]{16}|AIza[0-9A-Za-z_-]{35}|glpat-[A-Za-z0-9_-]{20,}|eyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,})", "a key", alone),
            r(r#"(?i)https?://[^\s"'<>]*[?&](?:api[-_]?key|apikey|key|token|access[-_]?token|secret|auth|signature|sig)=[^\s&"'<>]{8,}"#, "an address with a key in it", any),
            r(r#"(?i)https?://[^\s"'<>]*(?:alchemy\.com/v2|infura\.io/v3|quiknode\.pro|quicknode\.pro|chainstack\.com|blastapi\.io|getblock\.io|nodereal\.io|ankr\.com/[a-z_]+|drpc\.org/[a-z]+|helius-rpc\.com)/[A-Za-z0-9_-]{16,}"#, "an address with a key in it", any),
            r(r#"https?://[^\s"'/:@]+:[^\s"'/@]+@[^\s"'/]+"#, "an address with a key in it", any),
            r(r#"(?i)\b(?:api[-_]?key|api[-_]?secret|secret[-_]?key|private[-_]?key|priv[-_]?key|password|passwd|mnemonic|seed[-_]?phrase|access[-_]?token|bot[-_]?token|auth[-_]?token)\b["']?\s*[:=]\s*[bru]?["'][^"'\s]{8,}["']"#, "a key", any),
            r(r"[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}", "an email", any),
            r(r"(?:/Users/|/home/|[A-Za-z]:\\{1,2}Users\\{1,2})[A-Za-z0-9._-]{2,}", "a path with your name", home),
        ]
    })
}

fn line_at(t: &str, at: usize) -> usize { t[..at].matches('\n').count() + 1 }

/// 12 words of the wallet list in a row, a few spaces or commas apart: a wallet phrase. Where its first word is.
fn phrase_at(t: &str) -> Option<usize> {
    static AZ: OnceLock<Regex> = OnceLock::new();
    let az = AZ.get_or_init(|| Regex::new("[a-z]+").expect("letters"));
    let (w, mut run, mut first, mut last) = (words(), 0usize, 0usize, None::<usize>);
    let gap_ok = |g: &str| (1..=6).contains(&g.chars().count()) && g.chars().all(|c| c.is_whitespace() || ",'\"[]()".contains(c));
    for m in az.find_iter(t) {
        let gap = last.map_or("", |l| &t[l..m.start()]);
        if w.contains(m.as_str()) && (run == 0 || gap_ok(gap)) {
            if run == 0 { first = m.start(); }
            run += 1;
            if run >= 12 { return Some(first); }
        } else if w.contains(m.as_str()) {
            run = 1;
            first = m.start();
        } else {
            run = 0;
        }
        last = Some(m.end());
    }
    None
}

fn look(t: &str, own: &[String]) -> Option<(usize, &'static str)> {
    let mut best: Option<(usize, &'static str)> = None;
    for r in rules() {
        if let Some(m) = r.re.find_iter(t).find(|m| (r.ok)(t, m.start(), m.end())) {
            if best.is_none_or(|(at, _)| m.start() < at) { best = Some((m.start(), r.what)); }
        }
    }
    let low = t.to_lowercase();
    for w in own {
        if let Some(at) = low.find(w.as_str()) {
            if best.is_none_or(|(b, _)| at < b) { best = Some((at, "your wallet")); }
        }
    }
    best
}

/// The first thing in `code` that must not be published; `also` = the rest of what is sent (no line); `wallets` = the
/// person's own addresses, which must not be in it either.
pub fn find(code: &str, also: &[&str], wallets: &[&str]) -> Option<Found> {
    let own: Vec<String> = wallets.iter().map(|w| w.trim().to_lowercase()).filter(|w| w.len() >= 32).collect();
    let hit = look(code, &own).map(|(at, what)| Found { line: Some(line_at(code, at)), what });
    if let Some(p) = phrase_at(code).map(|at| line_at(code, at)) {
        if hit.as_ref().is_none_or(|h| Some(p) < h.line) { return Some(Found { line: Some(p), what: "a wallet phrase" }); }
    }
    if hit.is_some() { return hit; }
    for t in also.iter().filter(|t| !t.is_empty()) {
        if let Some((_, what)) = look(t, &own) { return Some(Found { line: None, what }); }
        if phrase_at(t).is_some() { return Some(Found { line: None, what: "a wallet phrase" }); }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOT: &str = "from truefill import Bot, Param\n\nclass Cross(Bot):\n    fast = Param(15, 2, 50)\n    def on_bar(self):\n        pass\n";

    #[test]
    fn a_plain_bot_holds_nothing() {
        assert_eq!(find(BOT, &["Night cross", "Minh", "Trades the average cross."], &[]), None);
        // a pool id or a hash of 32 bytes is taken for a key: not worth the risk. 63 or 65 hex letters is neither
        assert_eq!(find(&format!("x = '{}'", "a".repeat(63)), &[], &[]), None);
        assert_eq!(find(&format!("x = '{}'", "a".repeat(65)), &[], &[]), None);
        assert_eq!(find("data = '/Users/Shared/x.csv'", &[], &[]), None);
    }

    #[test]
    fn each_kind_is_found_on_its_line() {
        let key = format!("{BOT}KEY = '0x{}'\n", "ab".repeat(32));
        assert_eq!(find(&key, &[], &[]), Some(Found { line: Some(7), what: "a key" }));
        assert_eq!(find(&key, &[], &[]).unwrap().words(), "Line 7 holds a key. Take it out first.");
        assert_eq!(find("a = 1\nme = 'minh@example.com'", &[], &[]).map(|f| (f.line, f.what)), Some((Some(2), "an email")));
        assert_eq!(find("p = '/Users/minh/bots/x.py'", &[], &[]).map(|f| f.what), Some("a path with your name"));
        assert_eq!(find(r"p = 'C:\\Users\\minh\\x.py'", &[], &[]).map(|f| f.what), Some("a path with your name"));
        assert_eq!(find(&format!("t = '123456789:{}'", "A".repeat(35)), &[], &[]).map(|f| f.what), Some("a bot token"));
        assert_eq!(find("api_key = 'abcdefgh12345'", &[], &[]).map(|f| f.what), Some("a key"));
        assert_eq!(find("u = 'https://eth-mainnet.g.alchemy.com/v2/abcdefghijklmnop1234'", &[], &[]).map(|f| f.what), Some("an address with a key in it"));
        assert_eq!(find(&format!("k = 'sk-ant-{}'", "x".repeat(24)), &[], &[]).map(|f| f.what), Some("a key"));
    }

    #[test]
    fn a_wallet_phrase_and_your_own_wallet() {
        let phrase = "# notes\n# abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about\n";
        assert_eq!(find(phrase, &[], &[]), Some(Found { line: Some(2), what: "a wallet phrase" }));
        // eleven words in a row are not a phrase
        assert_eq!(find("# abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about", &[], &[]), None);
        let mine = "0x4f2a00000000000000000000000000000000091c3";
        assert_eq!(find(&format!("w = '{}'", mine.to_uppercase().replace("0X", "0x")), &[], &[mine]).map(|f| f.what), Some("your wallet"));
    }

    #[test]
    fn what_is_sent_beside_the_code_has_no_line() {
        assert_eq!(find(BOT, &["Minh", "mail me at minh@example.com"], &[]), Some(Found { line: None, what: "an email" }));
        assert_eq!(find(BOT, &[], &[]).map(|f| f.words()), None);
        assert_eq!(Found { line: None, what: "a key" }.words(), "What you send holds a key. Take it out first.");
    }

    /// The same texts through the server's `findSecret` (secrets.ts, 20 Dec 2026) gave these: a rule changed on one side
    /// and not the other fails here.
    #[test]
    fn matches_the_servers_rules() {
        let cases: &[(&str, Option<(usize, &str)>)] = &[
            ("x = 1", None),
            ("K = '0xabababababababababababababababababababababababababababababababab'", Some((1, "a key"))),
            ("K = 'abababababababababababababababababababababababababababababababab'", Some((1, "a key"))),
            ("K = 'gabababababababababababababababababababababababababababababababab'", Some((1, "a key"))),
            ("K = 'xabababababababababababababababababababababababababababababababab'", None),
            ("K = 'aabababababababababababababababababababababababababababababababab'", None),
            ("pool = '0xab12'", None),
            ("S = '4NwwCq5bBjbfZ9qG4fGzhYhLhFZgN8kXk3nB7tPqYjVtXtEzE1J2u3Hn6ZfrQ1mN4zvR8yQwK7cM2dS5hT6pL8aB'", Some((1, "a key"))),
            ("arr = [1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31,32,33,34,35,36,37,38,39,40,41,42,43,44,45,46,47,48,49,50,51,52,53,54,55,56,57,58,59,60,61,62,63,64]", Some((1, "a key"))),
            ("t = '123456789:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA'", Some((1, "a bot token"))),
            ("t = 'x123456789:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA'", None),
            ("t = '123456789:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA'", None),
            ("k = 'sk-ant-abcdefghijklmnopqrstuvwx'", Some((1, "a key"))),
            ("k = 'xsk-ant-abcdefghijklmnopqrstuvwx'", None),
            ("k = 'AKIAABCDEFGHIJKLMNOP'", Some((1, "a key"))),
            ("u = 'https://x.io/q?api_key=abcdefgh1234'", Some((1, "an address with a key in it"))),
            ("u = 'https://eth-mainnet.g.alchemy.com/v2/abcdefghijklmnop1234'", Some((1, "an address with a key in it"))),
            ("u = 'https://user:pass@host.io/x'", Some((1, "an address with a key in it"))),
            ("password = 'hunter2hunter2'", Some((1, "a key"))),
            ("PRIVATE_KEY=\"abcdefghij\"", Some((1, "a key"))),
            ("mail = 'a.b@c.io'", Some((1, "an email"))),
            ("p = '/Users/minh/x'", Some((1, "a path with your name"))),
            ("p = '/Users/Shared/x'", None),
            ("p = '/Users/me/x'", None),
            ("p = '/Users/meow/x'", Some((1, "a path with your name"))),
            ("p = '/home/runner/work'", None),
            ("line1\n# abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about", Some((2, "a wallet phrase"))),
            ("# abandon, abandon, abandon, abandon, abandon, abandon, abandon, abandon, abandon, abandon, abandon, about", Some((1, "a wallet phrase"))),
            ("# abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about", None),
            ("a = 1\nb = 2\nmail = 'x@y.co'\nK = '0xabababababababababababababababababababababababababababababababab'", Some((3, "an email"))),
            ("-----BEGIN RSA PRIVATE KEY-----", Some((1, "a key"))),
        ];
        for (text, want) in cases {
            let got = find(text, &[], &[]).map(|f| (f.line.unwrap_or(0), f.what));
            assert_eq!(got, *want, "{text}");
        }
    }
}
