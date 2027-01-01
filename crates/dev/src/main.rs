//! The host over HTTP, for development: `POST /rpc {"cmd": "area.verb", "args": {…}}` answers what the app's
//! window would get. Also serves the built screens from `--web` so a browser can open them without Vite.
//! Listens on 127.0.0.1 only, answers no other site's pages (no CORS headers), and is never part of the app.
//!
//!   truefill-dev --root <folder> --python <python> [--pythonpath <dir>] [--port 4710] [--web app/dist]

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Value};
use tiny_http::{Header, Method, Response, Server};
use truefill_host::{dispatch, Config, Host};

fn arg(name: &str) -> Option<String> {
    let a: Vec<String> = std::env::args().collect();
    a.iter().position(|x| x == name).and_then(|i| a.get(i + 1).cloned())
}

fn kind(p: &Path) -> &'static str {
    match p.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8", "js" | "mjs" => "text/javascript; charset=utf-8", "css" => "text/css; charset=utf-8", "json" => "application/json",
        "svg" => "image/svg+xml", "png" => "image/png", "ico" => "image/x-icon", "woff2" => "font/woff2", "wasm" => "application/wasm", _ => "application/octet-stream",
    }
}

fn main() {
    let root = PathBuf::from(arg("--root").unwrap_or_else(|| "target/dev-root".into()));
    let python = PathBuf::from(arg("--python").unwrap_or_else(|| ".venv/bin/python".into()));
    let port: u16 = arg("--port").and_then(|p| p.parse().ok()).unwrap_or(4710);
    let web = arg("--web").map(PathBuf::from);
    let host = Host::open(Config { root: root.clone(), python, pythonpath: arg("--pythonpath").map(PathBuf::from) }).expect("the data folder can be made");
    // as the app does: paper bots that were running go on at once
    truefill_host::cmd::paper::resume(&host);
    truefill_host::cmd::update::watch(&host);
    truefill_host::cmd::market::watch(&host);
    let server = Arc::new(Server::http(("127.0.0.1", port)).expect("the port is free"));
    println!("truefill-dev on http://127.0.0.1:{port}  root {}", root.display());
    let mut threads = Vec::new();
    for _ in 0..8 {
        let (server, host, web) = (server.clone(), host.clone(), web.clone());
        threads.push(std::thread::spawn(move || {
            for mut rq in server.incoming_requests() {
                let url = rq.url().split('?').next().unwrap_or("/").to_string();
                if rq.method() == &Method::Post && url == "/rpc" {
                    let mut body = String::new();
                    let _ = rq.as_reader().take(64 << 20).read_to_string(&mut body);
                    // a page of another site can not send JSON here without a preflight, and no preflight is ever answered
                    let is_json = rq.headers().iter().any(|h| h.field.equiv("Content-Type") && h.value.as_str().starts_with("application/json"));
                    let out = if !is_json { json!({ "ok": false, "error": { "code": "bad_request", "message": "send application/json" } }) } else {
                        match serde_json::from_str::<Value>(&body) {
                            Ok(q) => dispatch(&host, q["cmd"].as_str().unwrap_or(""), q["args"].clone()),
                            Err(e) => json!({ "ok": false, "error": { "code": "bad_request", "message": e.to_string() } }),
                        }
                    };
                    let _ = rq.respond(Response::from_string(out.to_string()).with_header(Header::from_bytes("Content-Type", "application/json").unwrap()));
                    continue;
                }
                let file = web.as_ref().and_then(|w| {
                    let rel = url.trim_start_matches('/');
                    if rel.split('/').any(|s| s == "..") { return None; }
                    let p = if rel.is_empty() { w.join("index.html") } else { w.join(rel) };
                    if p.is_file() { Some(p) } else { Some(w.join("index.html")).filter(|p| p.is_file() && !rel.contains('.')) }
                });
                match file.and_then(|p| std::fs::read(&p).ok().map(|b| (b, kind(&p)))) {
                    Some((b, k)) => { let _ = rq.respond(Response::from_data(b).with_header(Header::from_bytes("Content-Type", k).unwrap()).with_header(Header::from_bytes("Cache-Control", "no-store").unwrap())); }
                    None => { let _ = rq.respond(Response::from_string("not found").with_status_code(404)); }
                }
            }
        }));
    }
    for t in threads { let _ = t.join(); }
}
