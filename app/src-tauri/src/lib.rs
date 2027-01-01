//! The window around the host. Everything the screens ask goes through one command, `rpc`, straight into
//! `truefill_host::dispatch`: the same function the development bridge serves.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{Manager, RunEvent, State};
use truefill_host::{dispatch, Config, Host};

mod owner;

/// The host, once the data folder is this copy's (`owner.rs`). Empty while another Truefill is at work on it.
#[derive(Default)]
struct Slot(Mutex<Option<Arc<Host>>>);

impl Slot {
    fn get(&self) -> Option<Arc<Host>> { self.0.lock().unwrap().clone() }
}

#[tauri::command]
async fn rpc(slot: State<'_, Slot>, cmd: String, args: Option<Value>) -> Result<Value, String> {
    let Some(h) = slot.get() else {
        return Ok(json!({ "ok": false, "error": { "code": "waits", "message": "Another Truefill is open on the same data." } }));
    };
    // a command may wait on a venue or on a bot: never on the thread that paints the window
    tauri::async_runtime::spawn_blocking(move || dispatch(&h, &cmd, args.unwrap_or(Value::Null))).await.map_err(|e| e.to_string())
}

/// Another Truefill at work on this data: its version, when it can be told. `null` once this copy has its host.
#[tauri::command]
async fn other_open(app: tauri::AppHandle) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        if app.state::<Slot>().get().is_some() { return Value::Null; }
        match folder(&app).ok().and_then(|r| owner::look(&r)) { Some(o) => json!({ "version": o.version }), None => Value::Null }
    })
    .await
    .map_err(|e| e.to_string())
}

/// The data folder: `TRUEFILL_ROOT`, or the app's own.
fn folder(app: &tauri::AppHandle) -> tauri::Result<PathBuf> {
    match std::env::var("TRUEFILL_ROOT") { Ok(p) => Ok(PathBuf::from(p)), Err(_) => app.path().app_data_dir() }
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

/// The command line (`truefill_cli`), when this program was started as it: its exit code. Nothing of the window is touched, so it
/// works in a terminal without a screen too.
#[cfg(not(windows))]
pub fn command() -> Option<i32> {
    let argv: Vec<String> = std::env::args_os().map(|a| a.to_string_lossy().into_owned()).collect();
    if !truefill_cli::asked(&argv) { return None; }
    // an AppImage starts its program in a folder of its own and says where the person was: their files are named from there
    if let (Some(_), Some(d)) = (std::env::var_os("APPIMAGE"), std::env::var_os("OWD")) { let _ = std::env::set_current_dir(d); }
    Some(truefill_cli::program(&argv[1..]))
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
        .manage(Slot::default())
        .invoke_handler(tauri::generate_handler![rpc, other_open])
        .setup(|app| {
            // `--self-check`: prove a packaged app can run a bot, and quote on an order book through the simulator,
            // with nothing from the machine and no network, then quit. It works in a temporary folder of its own and
            // deletes that one at the end, so never anywhere else: `TRUEFILL_ROOT` (the data folder, moved) is not read here.
            let check = std::env::args().any(|a| a == "--self-check");
            let root = if check { std::env::temp_dir().join(format!("truefill-check-{}", std::process::id())) } else { folder(app.handle())? };
            let python = python(app.path().resource_dir().ok());
            let config = Config { root: root.clone(), python: python.clone(), pythonpath: None };
            if check {
                let host = Host::open(config)?;
                *app.state::<Slot>().0.lock().unwrap() = Some(host.clone());
                if let Some(w) = app.get_webview_window("main") { let _ = w.hide(); }
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    // the starter bot's golden figure, then the order book path (truefill_host::check)
                    let mut a = truefill_host::check::self_check(&host, &root);
                    a["python"] = json!(python);
                    let ok = a["ok"] == true;
                    println!("{a}");
                    host.workers.stop();
                    let _ = std::fs::remove_dir_all(&root);
                    handle.exit(if ok { 0 } else { 1 });
                });
                return Ok(());
            }
            match owner::look(&root) {
                None => begin(app.handle(), config)?,
                // this very program is open already: its window comes to the front, and this one is not needed
                Some(o) if owner::hand_over(&root, &o) => std::process::exit(0),
                Some(_) => {
                    let handle = app.handle().clone();
                    std::thread::spawn(move || loop {
                        std::thread::sleep(Duration::from_secs(2));
                        if owner::look(&root).is_some() { continue; }
                        let h = handle.clone();
                        let _ = handle.run_on_main_thread(move || {
                            if begin(&h, config).is_ok() { if let Some(w) = h.get_webview_window("main") { let _ = w.eval("location.reload()"); } }
                        });
                        return;
                    });
                }
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("the app can start");
    app.run(|app, event| match event {
        // closing the window keeps paper bots running: the app lives in the menu bar until Quit
        RunEvent::WindowEvent { label, event: tauri::WindowEvent::CloseRequested { api, .. }, .. } if label == "main" => {
            let running = app.state::<Slot>().get().is_some_and(|h| dispatch(&h, "paper.summary", Value::Null)["result"]["running"].as_u64().unwrap_or(0) > 0);
            if running { api.prevent_close(); if let Some(w) = app.get_webview_window("main") { let _ = w.hide(); } }
        }
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => show(app, None),
        RunEvent::Exit => { if let Some(h) = app.try_state::<Slot>().and_then(|s| s.get()) { h.workers.stop(); } }
        _ => {}
    });
}

/// The data folder is this copy's: open the host, go on with the paper bots, and put Truefill in the menu bar.
fn begin(app: &tauri::AppHandle, config: Config) -> Result<(), Box<dyn std::error::Error>> {
    let root = config.root.clone();
    let host = Host::open(config)?;
    *app.state::<Slot>().0.lock().unwrap() = Some(host.clone());
    // paper bots that were running when the app closed go on, without waiting for a paper screen to open
    truefill_host::cmd::paper::resume(&host);
    // a newer Truefill, looked for once a day while Settings allows it (said in the bell, nothing installs itself)
    truefill_host::cmd::update::watch(&host);
    truefill_host::cmd::market::watch(&host);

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
    let handle = app.clone();
    std::thread::spawn(move || loop {
        // in between: a second start of this program asks for the window
        for _ in 0..6 {
            std::thread::sleep(Duration::from_millis(500));
            if owner::asked_to_front(&root) { let h = handle.clone(); let _ = handle.run_on_main_thread(move || show(&h, None)); }
        }
        let a = dispatch(&host, "paper.summary", Value::Null);
        let title = a["result"]["title"].as_str().map(String::from);
        let t = tray.clone();
        let _ = handle.run_on_main_thread(move || { let _ = t.set_title(title.as_deref()); });
    });
    Ok(())
}
