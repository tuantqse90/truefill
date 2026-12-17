//! The window around the host. Everything the screens ask goes through one command, `rpc`, straight into
//! `truefill_host::dispatch`: the same function the development bridge serves.

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{json, Value};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{Manager, RunEvent, State};
use truefill_host::{dispatch, Config, Host};

#[tauri::command]
async fn rpc(host: State<'_, Arc<Host>>, cmd: String, args: Option<Value>) -> Result<Value, String> {
    let h = host.inner().clone();
    // a command may wait on a venue or on a bot: never on the thread that paints the window
    tauri::async_runtime::spawn_blocking(move || dispatch(&h, &cmd, args.unwrap_or(Value::Null))).await.map_err(|e| e.to_string())
}

/// The Python that runs bots. In the app it is inside the bundle; a developer can point at another with
/// `TRUEFILL_PYTHON`, and a debug build falls back to the package's own environment.
fn python(resources: Option<PathBuf>) -> PathBuf {
    if let Ok(p) = std::env::var("TRUEFILL_PYTHON") { return PathBuf::from(p); }
    let rel = if cfg!(windows) { "python/python.exe" } else { "python/bin/python3" };
    if let Some(p) = resources.map(|r| r.join(rel)).filter(|p| p.exists()) { return p; }
    let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(if cfg!(windows) { "../../.venv/Scripts/python.exe" } else { "../../.venv/bin/python" });
    if cfg!(debug_assertions) && dev.exists() { return dev; }
    PathBuf::from(if cfg!(windows) { "python" } else { "python3" })
}

fn show(app: &tauri::AppHandle, route: Option<&str>) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
        if let Some(r) = route { let _ = w.eval(&format!("location.hash = {}", json!(format!("#/{r}")))); }
    }
}

pub fn run() {
    let app = tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![rpc])
        .setup(|app| {
            // `--self-check`: prove a packaged app can run a bot with nothing from the machine, then quit. It works in
            // a folder of its own, so the user's data is never touched. `TRUEFILL_ROOT` moves the data folder.
            let check = std::env::args().any(|a| a == "--self-check");
            let root = match std::env::var("TRUEFILL_ROOT") {
                Ok(p) => PathBuf::from(p),
                Err(_) if check => std::env::temp_dir().join(format!("truefill-check-{}", std::process::id())),
                Err(_) => app.path().app_data_dir()?,
            };
            let python = python(app.path().resource_dir().ok());
            let host = Host::open(Config { root: root.clone(), python: python.clone(), pythonpath: None })?;
            app.manage(host.clone());
            if check {
                if let Some(w) = app.get_webview_window("main") { let _ = w.hide(); }
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    let a = dispatch(&host, "test.run", json!({ "file": "ma_cross.py" }));
                    let all = &a["result"]["all"];
                    let ok = all["net"].is_number();
                    println!("{}", json!({ "ok": ok, "python": python, "bot": "ma_cross.py", "net": all["net"], "trades": all["trades"].as_array().map(|t| t.len()), "error": a["error"] }));
                    host.workers.stop();
                    let _ = std::fs::remove_dir_all(&root);
                    handle.exit(if ok { 0 } else { 1 });
                });
                return Ok(());
            }
            // paper bots that were running when the app closed go on, without waiting for a paper screen to open
            truefill_host::cmd::paper::resume(&host);
            // a newer Truefill, looked for once a day while Settings allows it (said in the bell, nothing installs itself)
            truefill_host::cmd::update::watch(&host);

            // the menu bar item: the paper total at a glance, and the way back into the window
            let open = MenuItem::with_id(app, "open", "Open Truefill", true, None::<&str>)?;
            let paper = MenuItem::with_id(app, "paper", "Paper bots", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit Truefill", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &paper, &PredefinedMenuItem::separator(app)?, &quit])?;
            let mut tray = TrayIconBuilder::with_id("main").menu(&menu).show_menu_on_left_click(true).tooltip("Truefill")
                .on_menu_event(|app, e| match e.id().as_ref() { "open" => show(app, None), "paper" => show(app, Some("paper")), "quit" => app.exit(0), _ => {} });
            if let Some(icon) = app.default_window_icon() { tray = tray.icon(icon.clone()); }
            let tray = tray.build(app)?;

            // every few seconds: what the paper bots have made, as the menu bar title (nothing while none runs)
            let handle = app.handle().clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_secs(3));
                let a = dispatch(&host, "paper.summary", Value::Null);
                let title = a["result"]["title"].as_str().map(String::from);
                let t = tray.clone();
                let _ = handle.run_on_main_thread(move || { let _ = t.set_title(title.as_deref()); });
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("the app can start");
    app.run(|app, event| match event {
        // closing the window keeps paper bots running: the app lives in the menu bar until Quit
        RunEvent::WindowEvent { label, event: tauri::WindowEvent::CloseRequested { api, .. }, .. } if label == "main" => {
            let running = app.try_state::<Arc<Host>>().map(|h| dispatch(&h, "paper.summary", Value::Null)["result"]["running"].as_u64().unwrap_or(0) > 0).unwrap_or(false);
            if running { api.prevent_close(); if let Some(w) = app.get_webview_window("main") { let _ = w.hide(); } }
        }
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => show(app, None),
        RunEvent::Exit => { if let Some(h) = app.try_state::<Arc<Host>>() { h.workers.stop(); } }
        _ => {}
    });
}
