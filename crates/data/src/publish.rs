//! The calls the app makes to getchord.xyz when, and only when, the person publishes a bot (board #704, Chord's
//! `docs/seams.md` 28 (m)): send the draft the sheet showed them, collect the page's own key, post that bot's paper
//! trades from then on, take the page down. The same agent as every venue (net.rs): `User-Agent: truefill/0.1`, no
//! cookie, nothing about the computer. Never tried again here: the caller keeps what it could not send and sends it later.

use serde_json::Value;

use crate::net::agent;
use crate::Error;

/// Where a published bot lives. Its page is under `https://getchord.xyz/ask/`.
pub const BASE: &str = "https://api.getchord.xyz/v1/published";
/// The longest answer read: a draft's own answer is a few hundred bytes.
const LIMIT: u64 = 1 << 20;

/// One request to `BASE` + `path`: `GET`, `DELETE`, or a `POST` of `body`. The status and the answer (`Null` when it is
/// not JSON); a status of 400 or more is an answer too, for the caller to read (`{error, message, line?}`).
pub fn call(method: &str, path: &str, headers: &[(&str, &str)], body: Option<&Value>) -> Result<(u16, Value), Error> {
    let url = format!("{BASE}{path}");
    let sent = match method {
        "GET" | "DELETE" => {
            let mut r = if method == "GET" { agent().get(&url) } else { agent().delete(&url) };
            for (k, v) in headers { r = r.header(*k, *v); }
            r.call()
        }
        _ => {
            let mut r = agent().post(&url);
            for (k, v) in headers { r = r.header(*k, *v); }
            let text = body.map(Value::to_string).unwrap_or_else(|| "{}".into());
            r.content_type("application/json").send(text.as_str())
        }
    };
    let why = |e: ureq::Error| Error::Offline(match e {
        ureq::Error::Timeout(_) => "getchord.xyz did not answer in time".into(),
        ureq::Error::HostNotFound => "getchord.xyz was not found (is this computer online?)".into(),
        ureq::Error::ConnectionFailed => "the connection to getchord.xyz failed".into(),
        _ => "the connection to getchord.xyz broke".into(),
    });
    let mut res = sent.map_err(why)?;
    let status = res.status().as_u16();
    let bytes = res.body_mut().with_config().limit(LIMIT).read_to_vec().map_err(why)?;
    Ok((status, serde_json::from_slice(&bytes).unwrap_or(Value::Null)))
}
