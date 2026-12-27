#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod downloader;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use downloader::{
    launch_installed_exe, run_launcher_install, validate_install_dir, InstallerProgressPayload,
    APP_IDENTIFIER,
};
use lh_tuf_core::drives::suggest_best_install_root;
use lh_tuf_core::{apps_entry, embedded_public_key_bytes, DEFAULT_LAUNCHER_CHANNEL_URL};

struct InstallerState {
    http_client: reqwest::Client,
    active_cancel: Mutex<Option<Arc<AtomicBool>>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct InitialSetupInfo {
    suggested_install_dir: String,
    suggested_drive_root: Option<String>,
    suggested_drive_free_bytes: Option<u64>,
    channel_url: String,
    launcher_version: String,
}

#[tauri::command]
fn get_initial_setup() -> InitialSetupInfo {
    let (path, drive) = suggest_best_install_root();
    InitialSetupInfo {
        suggested_install_dir: path.to_string_lossy().to_string(),
        suggested_drive_root: drive.as_ref().map(|d| d.root.clone()),
        suggested_drive_free_bytes: drive.as_ref().map(|d| d.free_bytes),
        channel_url: DEFAULT_LAUNCHER_CHANNEL_URL.to_string(),
        launcher_version: env!("CARGO_PKG_VERSION").to_string(),
    }
}

#[tauri::command]
async fn start_install(
    app: AppHandle,
    state: State<'_, InstallerState>,
    install_dir: String,
    create_desktop_shortcut: bool,
    language: String,
) -> Result<(), String> {
    let target_dir = validate_install_dir(&install_dir)?;
    let pubkey = embedded_public_key_bytes().map_err(|e| e.to_string())?;

    let app_data_dir = app
        .path()
        .data_dir()
        .map(|d| d.join(APP_IDENTIFIER))
        .unwrap_or_else(|_| target_dir.join("Cache"));

    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut guard) = state.active_cancel.lock() {
        if let Some(prev) = guard.replace(Arc::clone(&cancel)) {
            prev.store(true, Ordering::SeqCst);
        }
    }

    let app_clone = app.clone();
    let on_progress: Arc<dyn Fn(InstallerProgressPayload) + Send + Sync> = Arc::new(move |p| {
        let _ = app_clone.emit("installer://progress", p);
    });

    let res = run_launcher_install(
        &state.http_client,
        DEFAULT_LAUNCHER_CHANNEL_URL,
        &pubkey,
        &target_dir,
        &app_data_dir,
        &language,
        create_desktop_shortcut,
        Arc::clone(&cancel),
        on_progress,
    )
    .await;

    if let Ok(mut guard) = state.active_cancel.lock() {
        *guard = None;
    }

    if let Ok(ref manifest) = res {
        // Lists the launcher in Windows' "Installed apps", with its uninstaller behind the button.
        let _ = apps_entry::register(apps_entry::APPS_KEY, &target_dir, &manifest.version);
    }
    if let Err(ref msg) = res {
        let stage = if msg.to_lowercase().contains("cancel") {
            downloader::InstallStage::Cancelled
        } else {
            downloader::InstallStage::Error
        };
        let _ = app.emit(
            "installer://progress",
            InstallerProgressPayload {
                stage,
                percent: 0.0,
                bytes_done: 0,
                total_bytes: 0,
                speed_bps: 0.0,
                eta_seconds: None,
                current_file: None,
                message: Some(msg.clone()),
            },
        );
    }

    res.map(|_| ())
}

#[tauri::command]
fn cancel_install(state: State<'_, InstallerState>) {
    if let Ok(guard) = state.active_cancel.lock() {
        if let Some(cancel) = guard.as_ref() {
            cancel.store(true, Ordering::SeqCst);
        }
    }
}

#[tauri::command]
fn launch_installed_launcher(install_dir: String) -> Result<(), String> {
    let path = PathBuf::from(install_dir.trim());
    launch_installed_exe(&path)
}

fn main() {
    let http_client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        // Limits silence, not the whole download, so slow connections can still finish.
        .read_timeout(Duration::from_secs(30))
        .user_agent(concat!(
            "Aiorila-LHLauncher-Setup/",
            env!("CARGO_PKG_VERSION")
        ))
        .build()
        .expect("failed creating HTTP client");

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(InstallerState {
            http_client,
            active_cancel: Mutex::new(None),
        })
        .invoke_handler(tauri::generate_handler![
            get_initial_setup,
            start_install,
            cancel_install,
            launch_installed_launcher,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Aiorila-LHLauncher Setup");
}
