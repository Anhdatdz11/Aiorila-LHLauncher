#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod engine;
mod fallback;
mod gamedata;
mod inventory;
mod process;
mod safefs;
mod selfclean;
mod shell;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lh_tuf_core::ownership::LAUNCHER_EXE;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use crate::engine::{Refused, Report, Request};
use crate::inventory::{mask, Component, Env, Inventory, Kept, Location};
use crate::process::Running;

const VERSION: &str = env!("CARGO_PKG_VERSION");

struct AppState {
    env: Arc<Env>,
    /// The scan the user is looking at. Only files in it can be removed.
    inventory: Mutex<Option<Arc<Inventory>>>,
    last_report: Mutex<Option<String>>,
    busy: AtomicBool,
    cancel: Arc<AtomicBool>,
    remove_self: AtomicBool,
    lang: Mutex<Option<String>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Group {
    components: Vec<Component>,
    files: u64,
    bytes: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InventoryView {
    version: &'static str,
    language: Option<String>,
    launcher_dir: Option<String>,
    groups: Vec<Group>,
    locations: Vec<Location>,
    kept: Vec<Kept>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Outcome {
    report: Option<Report>,
    refused: Option<Refused>,
    log_path: Option<String>,
    /// The launcher was left open, so there is no point in offering to open it.
    launcher_open: bool,
}

fn view(inv: &Inventory, lang: Option<String>) -> InventoryView {
    InventoryView {
        version: VERSION,
        language: lang.or_else(|| inv.language.clone()),
        launcher_dir: inv.launcher_roots.first().map(|p| safefs::display_path(p)),
        groups: inv
            .groups()
            .into_iter()
            .map(|(bits, files, bytes)| Group {
                components: Component::of(bits),
                files,
                bytes,
            })
            .collect(),
        locations: inv.locations.clone(),
        kept: inv.kept.clone(),
    }
}

/// Calls `emit` at most every 60 ms, so thousands of small files do not flood the window.
fn throttled<T>(emit: impl Fn(T)) -> impl Fn(T) {
    let last = Mutex::new(None::<Instant>);
    move |value| {
        let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_none_or(|t| t.elapsed() >= Duration::from_millis(60)) {
            *last = Some(Instant::now());
            emit(value);
        }
    }
}

#[tauri::command]
async fn load_inventory(app: AppHandle) -> Result<InventoryView, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        if state.busy.load(Ordering::SeqCst) {
            return Err("busy".to_string());
        }
        let progress = throttled(|bytes: u64| {
            let _ = app.emit("uninstall://scan", bytes);
        });
        let inv = Arc::new(inventory::scan(&state.env, &progress));
        let lang = state.lang.lock().ok().and_then(|l| l.clone());
        let out = view(&inv, lang);
        if let Ok(mut slot) = state.inventory.lock() {
            *slot = Some(inv);
        }
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Saves the log next to the launcher's other logs, unless those were just removed.
pub fn write_log(env: &Env, report: &Report, selected: &[Component]) -> (String, Option<PathBuf>) {
    let now = chrono::Local::now();
    let text = engine::report_text(
        report,
        VERSION,
        &now.format("%Y-%m-%d %H:%M:%S %z").to_string(),
    );
    let dir = env.app_data.join("logs");
    if selected.contains(&Component::Logs)
        || !env.app_data.is_dir()
        || std::fs::create_dir_all(&dir).is_err()
    {
        return (text, None);
    }
    let path = dir.join(format!("uninstall-{}.log", now.format("%Y%m%d-%H%M%S")));
    let saved = std::fs::write(&path, &text).is_ok();
    (text, saved.then_some(path))
}

#[tauri::command]
async fn start_uninstall(app: AppHandle, request: Request) -> Result<Outcome, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let inv = state
            .inventory
            .lock()
            .ok()
            .and_then(|s| s.clone())
            .ok_or_else(|| "no preview".to_string())?;
        if state.busy.swap(true, Ordering::SeqCst) {
            return Err("busy".to_string());
        }
        state.cancel.store(false, Ordering::SeqCst);
        let progress = throttled(|p: engine::Progress| {
            let _ = app.emit("uninstall://progress", p);
        });
        let result = engine::prepare(&inv, &request)
            .and_then(|()| engine::execute(&state.env, &inv, &request, &state.cancel, &progress));
        let outcome = match result {
            Ok(report) => {
                if report.self_pending {
                    state.remove_self.store(true, Ordering::SeqCst);
                }
                let (text, path) = write_log(&state.env, &report, &request.components);
                if let Ok(mut slot) = state.last_report.lock() {
                    *slot = Some(text);
                }
                Outcome {
                    report: Some(report),
                    refused: None,
                    launcher_open: process::find(&inv)
                        .iter()
                        .any(|r| r.kind == process::Kind::Launcher),
                    log_path: path.map(|p| p.to_string_lossy().to_string()),
                }
            }
            Err(refused) => Outcome {
                report: None,
                refused: Some(refused),
                log_path: None,
                launcher_open: false,
            },
        };
        state.busy.store(false, Ordering::SeqCst);
        Ok(outcome)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn cancel_uninstall(state: State<'_, AppState>) {
    state.cancel.store(true, Ordering::SeqCst);
}

/// Our programs that have to be closed before `components` can be removed.
#[tauri::command]
async fn programs_to_close(app: AppHandle, components: Vec<Component>) -> Vec<Running> {
    tauri::async_runtime::spawn_blocking(move || {
        let inv = app
            .state::<AppState>()
            .inventory
            .lock()
            .ok()
            .and_then(|s| s.clone());
        inv.map(|i| process::to_close(&i, mask(&components)))
            .unwrap_or_default()
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
fn set_language(state: State<'_, AppState>, language: String) {
    if let Ok(mut slot) = state.lang.lock() {
        *slot = Some(if language == "en" { "en" } else { "vi" }.to_string());
    }
}

/// Writes the last report to a file the user picked in the save dialog.
#[tauri::command]
fn save_report(state: State<'_, AppState>, path: String) -> Result<(), String> {
    let text = state
        .last_report
        .lock()
        .ok()
        .and_then(|s| s.clone())
        .ok_or("no report")?;
    let path = PathBuf::from(path);
    let path = if path.extension().is_some() {
        path
    } else {
        path.with_extension("txt")
    };
    std::fs::write(path, text).map_err(|e| e.to_string())
}

#[tauri::command]
fn open_launcher(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let inv = state
        .inventory
        .lock()
        .ok()
        .and_then(|s| s.clone())
        .ok_or("no preview")?;
    let dir = inv
        .launcher_roots
        .first()
        .map(|p| safefs::display_path(p))
        .ok_or("no launcher")?;
    std::process::Command::new(Path::new(&dir).join(LAUNCHER_EXE))
        .current_dir(&dir)
        .spawn()
        .map_err(|e| e.to_string())?;
    app.exit(0);
    Ok(())
}

#[derive(Default)]
struct Args {
    lang: Option<String>,
    finish: Option<(u32, PathBuf)>,
    preview: Option<PathBuf>,
}

fn parse_args() -> Args {
    let mut out = Args::default();
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--lang") => {
                out.lang = args
                    .next()
                    .and_then(|v| v.into_string().ok())
                    .filter(|l| l == "vi" || l == "en");
            }
            Some("--finish") => {
                let pid = args
                    .next()
                    .and_then(|v| v.into_string().ok())
                    .and_then(|v| v.parse().ok());
                out.finish = pid.zip(args.next().map(PathBuf::from));
            }
            // Read-only: writes what would be shown to a JSON file and exits.
            Some("--preview") => out.preview = args.next().map(PathBuf::from),
            _ => {}
        }
    }
    out
}

/// Keeps a second copy from deleting alongside the first. The handle lives until the process ends.
fn is_first_instance() -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateMutexW(
            security: *const std::ffi::c_void,
            owner: i32,
            name: *const u16,
        ) -> *mut std::ffi::c_void;
    }
    let name: Vec<u16> = "Local\\AiorilaLH-Uninstaller\0".encode_utf16().collect();
    // SAFETY: the name is NUL-terminated; the returned handle is intentionally kept open.
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    let exists = std::io::Error::last_os_error().raw_os_error() == Some(183);
    !handle.is_null() && !exists
}

fn main() -> ExitCode {
    let args = parse_args();
    // Standing in our own folder would keep Windows from removing it.
    let _ = std::env::set_current_dir(std::env::temp_dir());
    let lang_or = |inv_lang: Option<String>| {
        args.lang
            .clone()
            .or(inv_lang)
            .unwrap_or_else(|| "vi".into())
    };

    let Some(env) = shell::system_env() else {
        shell::message(fallback::text(&lang_or(None)).no_profile, false);
        return ExitCode::FAILURE;
    };
    if let Some((pid, target)) = &args.finish {
        let result = match selfclean::finish(&env, *pid, target) {
            Ok(()) => ExitCode::SUCCESS,
            Err(path) => {
                let t = fallback::text(&lang_or(None));
                shell::message(&format!("{}\n\n{path}", t.self_left), false);
                ExitCode::FAILURE
            }
        };
        selfclean::remove_this_copy(&env);
        return result;
    }
    if let Some(path) = &args.preview {
        let inv = inventory::scan(&env, &|_| {});
        let json = serde_json::to_string_pretty(&view(&inv, args.lang.clone())).unwrap_or_default();
        return if std::fs::write(path, json).is_ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    if !is_first_instance() {
        shell::message(fallback::text(&lang_or(None)).already_open, false);
        return ExitCode::FAILURE;
    }
    // The launcher may have failed to open for the very same reason.
    if tauri::webview_version().is_err() {
        return fallback::run(&env, args.lang.as_deref());
    }

    let env = Arc::new(env);
    let web_data = selfclean::web_data_dir();
    let state = AppState {
        env: Arc::clone(&env),
        inventory: Mutex::new(None),
        last_report: Mutex::new(None),
        busy: AtomicBool::new(false),
        cancel: Arc::new(AtomicBool::new(false)),
        remove_self: AtomicBool::new(false),
        lang: Mutex::new(args.lang.clone()),
    };
    let window_data = web_data.clone();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            load_inventory,
            start_uninstall,
            cancel_uninstall,
            programs_to_close,
            set_language,
            save_report,
            open_launcher,
        ])
        .setup(move |app| {
            WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
                .title("Aiorila-LHLauncher Uninstaller")
                .inner_size(960.0, 720.0)
                .decorations(false)
                .resizable(false)
                .center()
                .shadow(true)
                .data_directory(window_data.clone())
                .build()?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<AppState>();
                if state.busy.load(Ordering::SeqCst) {
                    // Finish the current file, show the result, and let the user close then.
                    state.cancel.store(true, Ordering::SeqCst);
                    api.prevent_close();
                }
            }
        })
        .build(tauri::generate_context!());
    let app = match app {
        Ok(app) => app,
        Err(_) => {
            selfclean::remove_web_data(&env, &web_data);
            return fallback::run(&env, args.lang.as_deref());
        }
    };
    let after = Arc::new(Mutex::new((false, None::<String>)));
    let seen = Arc::clone(&after);
    app.run_return(move |handle, event| {
        if let tauri::RunEvent::Exit = event {
            let state = handle.state::<AppState>();
            let lang = state.lang.lock().ok().and_then(|l| l.clone());
            if let Ok(mut slot) = seen.lock() {
                *slot = (state.remove_self.load(Ordering::SeqCst), lang);
            }
        }
    });

    selfclean::remove_web_data(&env, &web_data);
    let (remove_self, lang) = after.lock().map(|s| s.clone()).unwrap_or_default();
    if remove_self {
        let lang = lang_or(lang);
        if let Err(e) = selfclean::schedule_self_removal(&lang) {
            let me = env.self_exe.clone().unwrap_or_default();
            let t = fallback::text(&lang);
            shell::message(&format!("{}\n\n{}\n{e}", t.self_left, me.display()), false);
        }
    }
    ExitCode::SUCCESS
}
