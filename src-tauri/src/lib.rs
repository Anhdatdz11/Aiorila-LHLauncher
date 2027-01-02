pub mod accounts;
pub mod backend_updater;
pub mod commands;
pub mod download_engine;
pub mod error;
pub mod everything_search;
pub mod feedback;
pub mod game_updater;
pub mod known_issues;
pub mod layout;
pub mod localplay;
pub mod mods;
pub mod orchestrator;
pub mod ownership;
pub mod ports;
pub mod self_updater;
pub mod settings;
pub mod sha_policy;
pub mod single_instance;
pub mod state;
pub mod system_guard;
pub mod updates;
pub mod window;

use std::fs;
use std::path::{Path, PathBuf};

use tauri::{Emitter, Manager, RunEvent, WindowEvent};

use crate::accounts::{JsonAccountRepository, ProfileBackendConfig};
use crate::everything_search::{is_game_dir_empty_or_missing, validate_preliminary_game_directory};
use crate::orchestrator::{read_sdk_log_tail, LauncherRuntime, TauriEventSink};
use crate::settings::ConfigStore;
use crate::state::{LauncherState, LauncherStateMachine, LogLevel};
use crate::window::WindowShell;

const LEGACY_APP_IDENTIFIER: &str = "com.overfield.launcher";

fn copy_dir_recursive_if_missing(src: &Path, dst: &Path) -> std::io::Result<()> {
    if !src.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if src_path.is_dir() {
            copy_dir_recursive_if_missing(&src_path, &dst_path)?;
        } else if src_path.is_file() && !dst_path.exists() {
            fs::copy(&src_path, &dst_path)?;
        }
    }
    Ok(())
}

/// One-time read-only copy migration from legacy `%APPDATA%\com.overfield.launcher`
/// into `%APPDATA%\xyz.aiorila.lhlauncher` so existing profiles and settings are preserved.
fn migrate_legacy_app_data_if_needed(app_data_dir: &Path) {
    if app_data_dir.join("launcher-config.json").exists() {
        return;
    }
    let Some(parent) = app_data_dir.parent() else {
        return;
    };
    let legacy_dir = parent.join(LEGACY_APP_IDENTIFIER);
    if !legacy_dir.is_dir() || legacy_dir == app_data_dir {
        return;
    }
    let _ = copy_dir_recursive_if_missing(&legacy_dir, app_data_dir);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(WindowShell::default())
        .setup(|app| {
            let handle = app.handle().clone();
            if !single_instance::claim(&app.config().identifier, move || window::wake(&handle)) {
                std::process::exit(0);
            }
            let app_data_dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| PathBuf::from("."));
            fs::create_dir_all(&app_data_dir)?;
            migrate_legacy_app_data_if_needed(&app_data_dir);

            let config_store = ConfigStore::new(&app_data_dir);
            let config = config_store.load_or_init()?;
            let backend_cfg = ProfileBackendConfig::from_launcher_config(&config);
            let accounts = if backend_cfg.real_sqlite_enabled {
                JsonAccountRepository::open_with_backend(&app_data_dir, backend_cfg)?
            } else {
                JsonAccountRepository::open(&app_data_dir)?
            };

            let initial_state = if !config.dry_run_mode
                && config.first_run_completed
                && !validate_preliminary_game_directory(&config.game_dir).valid
            {
                if is_game_dir_empty_or_missing(Path::new(&config.game_dir)) {
                    LauncherState::NotInstalled
                } else {
                    LauncherState::Corrupted
                }
            } else if config.first_run_completed {
                LauncherRuntime::state_with_game(&config)
            } else {
                LauncherState::Ready
            };
            let mut state_machine = LauncherStateMachine::new(initial_state);
            state_machine.push_log(
                LogLevel::Info,
                "launcher",
                "Aiorila-LHLauncher initialized (Game-First Preservation Shell)",
            );

            let sdk_log_path = app_data_dir.join("logs").join("overfield_local_sdk.log");
            for line in read_sdk_log_tail(&sdk_log_path, 40) {
                state_machine.push_log(LogLevel::Info, "sdk", line);
            }

            // The launcher was closed while a modded game ran: put the original files back.
            if let Err(e) = mods::restore_if_idle(Path::new(&config.game_dir)) {
                state_machine.push_log(LogLevel::Warn, "mods", e.to_string());
            }

            ownership::refresh_at_startup(app_data_dir.clone(), config.clone());
            let light = config.low_memory_mode;
            let runtime = LauncherRuntime::new(state_machine, config_store, config, accounts);
            app.manage(runtime);
            // Created here rather than by the configuration: its browser options depend on a setting.
            window::open_main(app.handle(), light)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if matches!(
                event,
                WindowEvent::Resized(_) | WindowEvent::Moved(_) | WindowEvent::Focused(_)
            ) {
                window::on_window_changed(window.app_handle());
                return;
            }
            // Closing ends the server, so a running game would lose its connection: ask first.
            let WindowEvent::CloseRequested { api, .. } = event else {
                return;
            };
            let runtime = window.state::<LauncherRuntime>().inner().clone();
            if runtime.try_game_session_active() == Some(false) {
                return;
            }
            api.prevent_close();
            let window = window.clone();
            tauri::async_runtime::spawn(async move {
                if runtime.game_session_active().await {
                    let _ = window.unminimize();
                    let _ = window.show();
                    let _ = window.set_focus();
                    let _ = window.emit(state::EVENT_CLOSE_REQUESTED, ());
                } else {
                    let _ = window.destroy();
                }
            });
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_launcher_snapshot,
            commands::trigger_primary_action,
            commands::stop_game_session,
            commands::stop_game_and_quit,
            commands::verify_game_files,
            commands::smart_repair_game_client,
            commands::apply_repaired_game_dir,
            commands::get_install_layout_preview,
            commands::initialize_install_root,
            commands::check_game_path_health,
            commands::start_auto_path_discovery,
            commands::cancel_path_discovery,
            commands::submit_manual_game_path,
            commands::simulate_launcher_state,
            commands::list_profiles,
            commands::create_profile,
            commands::import_profile_save,
            commands::rename_profile,
            commands::delete_profile,
            commands::set_active_profile,
            commands::set_auto_login,
            commands::backup_profile_save,
            commands::list_save_backups,
            commands::restore_save_backup,
            commands::get_config,
            commands::reopen_window,
            commands::take_close_question,
            commands::update_config,
            commands::get_sha_policy_status,
            commands::check_game_update,
            commands::start_game_update,
            commands::pause_game_update,
            commands::resume_game_update,
            commands::cancel_game_update,
            commands::move_install_directory,
            commands::check_launcher_update,
            commands::apply_launcher_update,
            commands::check_backend_update,
            commands::update_backend_now,
            commands::check_updates,
            commands::get_backend_update_prompt,
            commands::skip_backend_version,
            commands::list_backend_versions,
            commands::plan_backend_switch,
            commands::switch_backend_version,
            commands::list_game_versions,
            commands::plan_game_switch,
            commands::switch_game_version,
            commands::read_image_data_url,
            commands::start_backend_manual,
            commands::stop_backend_manual,
            commands::get_backend_status,
            commands::list_backend_binaries,
            commands::inspect_backend_file,
            commands::select_backend_binary,
            commands::import_game_directory,
            commands::open_directory,
            commands::open_uninstaller,
            commands::log_ui_error,
            commands::get_logs,
            commands::clear_logs,
            commands::export_logs,
            commands::prepare_feedback_diagnostics,
            commands::submit_beta_feedback,
            commands::cancel_beta_feedback,
            commands::list_my_reports,
            commands::list_known_issues,
            commands::add_feedback_code,
            commands::list_mods,
            commands::install_mod,
            commands::set_mod_enabled,
            commands::remove_mod,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app_handle, event| {
            if let RunEvent::ExitRequested {
                code: None, api, ..
            } = &event
            {
                // The window was released to save memory; the launcher still watches the game.
                if app_handle
                    .state::<WindowShell>()
                    .keeps_running_without_window()
                {
                    api.prevent_exit();
                }
                return;
            }
            if let RunEvent::Exit = event {
                single_instance::ending();
                let runtime = app_handle.state::<LauncherRuntime>().inner().clone();
                runtime.cancel_path_discovery_sync();
                // Cancel active download & feedback upload promptly on exit, then attempt bounded graceful backend shutdown.
                tauri::async_runtime::block_on(async move {
                    if let Some(ctl) = runtime.active_download.lock().await.clone() {
                        ctl.cancel();
                    }
                    if let Some((flag, notify)) =
                        runtime.active_feedback_cancel.lock().await.clone()
                    {
                        flag.store(true, std::sync::atomic::Ordering::SeqCst);
                        notify.notify_waiters();
                    }
                    let sink = TauriEventSink::new(app_handle.clone());
                    let _ = tokio::time::timeout(
                        // Longer than the shutdown's own limits: giving up earlier kills the server.
                        std::time::Duration::from_secs(25),
                        runtime.stop_backend_before_exit(std::sync::Arc::new(sink)),
                    )
                    .await;
                });
            }
        });
}
