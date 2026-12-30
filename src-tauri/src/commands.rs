use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use serde::Serialize;
use tauri::{AppHandle, State};

use crate::accounts::{
    AccountProfile, AccountRepository, CreateProfileRequest, ImportSaveRequest, SaveBackupInfo,
};
use crate::backend_updater::{
    check_backend_update as check_backend_update_impl, load_backend_installed_state,
    BackendUpdateCheckResult, BackendUpdateOutcome,
};
use crate::download_engine::{run_blocking, DownloadControl, DownloadOptions};
use crate::error::LauncherError;
use crate::everything_search::validate_preliminary_game_directory;
use crate::feedback::{
    prepare_feedback_diagnostics as prepare_feedback_diagnostics_impl, submit_feedback_request,
    FeedbackDiagnosticPreview, FeedbackSubmitRequest, FeedbackSubmitResult, FeedbackVersions,
};
use crate::game_updater::{
    apply_game_manifest_update, fetch_game_release, load_installed_state,
    state_after_failed_update, CompareMode, GameUpdateCheckResult, GameUpdateOutcome,
};
use crate::known_issues::{my_reports, public_issues, MyReports, PublicIssues};
use crate::layout::{suggest_default_install_root, InstallLayout, InstallLayoutSummary};
use crate::mods::{ModInfo, ModLibrary};
use crate::orchestrator::{
    inspect_backend, open_folder_in_explorer, scan_backend_binaries, validate_game_directory,
    BackendBinaryInfo, BackendStatus, DirectoryKind, EventSink, GameImportValidation,
    InitializeInstallRootResult, LauncherRuntime, SmartRepairReport, TauriEventSink,
};
use crate::self_updater::{
    check_launcher_update as check_self_update_impl, stage_and_spawn_self_updater,
    LauncherUpdateInfo,
};
use crate::settings::{validate_config, LauncherConfig, LauncherConfigPatch, UiLanguage};
use crate::sha_policy::{policy_status, should_verify_sha256, ShaPolicyStatus};
use crate::state::{LaunchAuthContext, LauncherState, LogLevel, LogLinePayload, ProgressPayload};
use crate::updates::{
    BackendSwitchPlan, BackendUpdatePrompt, GameSwitchPlan, UpdateOverview, VersionList,
};
use lh_tuf_core::embedded_public_key_bytes;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionSummary {
    pub launcher_version: String,
    pub game_version: Option<String>,
    pub backend_version: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherSnapshot {
    pub state: LauncherState,
    pub progress: Option<ProgressPayload>,
    pub config: LauncherConfig,
    pub profiles: Vec<AccountProfile>,
    pub backend_status: BackendStatus,
    pub logs: Vec<LogLinePayload>,
    pub versions: VersionSummary,
}

fn sink_from_app(app: AppHandle) -> Arc<dyn EventSink> {
    Arc::new(TauriEventSink::new(app))
}

/// The recorded version belongs to one file. Another program picked by hand from the same folder
/// is shown by its own name instead of borrowing that version.
fn selected_backend_version(cfg: &LauncherConfig) -> Option<String> {
    let binary = Path::new(cfg.active_backend());
    let record = binary.parent().and_then(load_backend_installed_state);
    let name = binary.file_name()?.to_str()?;
    match record {
        Some(record) if record.filename.eq_ignore_ascii_case(name) => Some(record.version),
        _ if binary.is_file()
            && (cfg.custom_backend_path.is_some()
                || !name.eq_ignore_ascii_case("lh-server.exe")) =>
        {
            Some(binary.file_stem()?.to_str()?.to_string())
        }
        _ => None,
    }
}

#[tauri::command]
pub async fn get_launcher_snapshot(
    runtime: State<'_, LauncherRuntime>,
) -> Result<LauncherSnapshot, LauncherError> {
    let (state, progress, logs) = {
        let sm = runtime.state_machine.lock().await;
        (sm.current(), sm.last_progress().cloned(), sm.recent_logs())
    };
    let config = runtime.config.lock().await.clone();
    let profiles = runtime.accounts.lock().await.list_profiles()?;
    let backend_status = runtime.backend_status().await;
    let game_version = load_installed_state(Path::new(&config.game_dir)).map(|r| r.version);
    let backend_version = selected_backend_version(&config);
    let versions = VersionSummary {
        launcher_version: env!("CARGO_PKG_VERSION").to_string(),
        game_version,
        backend_version,
    };

    Ok(LauncherSnapshot {
        state,
        progress,
        config,
        profiles,
        backend_status,
        logs,
        versions,
    })
}

#[tauri::command]
pub async fn trigger_primary_action(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
) -> Result<Option<LaunchAuthContext>, LauncherError> {
    let current = runtime.state_machine.lock().await.current();
    let sink = sink_from_app(app);

    match current {
        LauncherState::Ready => {
            match runtime.run_play_lifecycle(sink.clone(), 180).await {
                Ok(ctx) => Ok(Some(ctx)),
                Err(err) => {
                    // Without this line a failed launch leaves no trace in exported/feedback logs.
                    runtime
                        .emit_log_line(
                            sink.as_ref(),
                            LogLevel::Error,
                            "launch",
                            format!("Game launch failed: {err}"),
                        )
                        .await;
                    Err(err)
                }
            }
        }
        LauncherState::NotInstalled | LauncherState::UpdateAvailable | LauncherState::Corrupted => {
            let rt = runtime.inner().clone();
            tokio::spawn(async move {
                let _ = rt.run_install_or_repair_simulation(sink, current).await;
            });
            Ok(None)
        }
        LauncherState::Downloading
        | LauncherState::Installing
        | LauncherState::StartingBackend
        | LauncherState::Playing => Ok(None),
    }
}

/// Ends the game and waits for the save before closing the launcher.
#[tauri::command]
pub async fn stop_game_and_quit(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
) -> Result<(), LauncherError> {
    runtime
        .stop_game_and_wait(
            sink_from_app(app.clone()),
            std::time::Duration::from_secs(45),
        )
        .await?;
    app.exit(0);
    Ok(())
}

/// Creates the window again so that a changed memory-saving mode takes full effect.
#[tauri::command]
pub fn reopen_window(app: AppHandle) {
    crate::window::reopen(&app);
}

/// True once after "quit" was chosen in the tray while no window existed.
#[tauri::command]
pub fn take_close_question(shell: State<'_, crate::window::WindowShell>) -> bool {
    shell.take_close_question()
}

#[tauri::command]
pub async fn stop_game_session(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
) -> Result<(), LauncherError> {
    runtime.stop_game_session(sink_from_app(app)).await
}

#[tauri::command]
pub async fn verify_game_files(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
) -> Result<GameImportValidation, LauncherError> {
    let cfg = runtime.config.lock().await.clone();
    let sink = sink_from_app(app);

    if cfg.dry_run_mode {
        runtime
            .emit_log_line(
                sink.as_ref(),
                LogLevel::Info,
                "verify",
                "[Dry-Run] Game file integrity verification passed (100% healthy).",
            )
            .await;
        return Ok(GameImportValidation {
            valid: true,
            path: cfg.game_dir,
            detected_executable: Some("launcher.exe (Dry-Run)".to_string()),
            missing_items: Vec::new(),
            message: "Integrity check passed (Dry-Run mode)".to_string(),
        });
    }

    let result = runtime.verify_live_environment(&cfg).await;
    // Pressing Play downloads a missing server, so only a broken game folder needs "Repair".
    let game_valid = validate_game_directory(&cfg.game_dir).valid;
    runtime
        .apply_verify_game_files_outcome(sink.as_ref(), game_valid, result.message.clone())
        .await;
    Ok(result)
}

#[tauri::command]
pub async fn get_install_layout_preview(
    runtime: State<'_, LauncherRuntime>,
    root_path: Option<String>,
) -> Result<InstallLayoutSummary, LauncherError> {
    let resolved_root = match root_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(r) => PathBuf::from(r),
        None => {
            let cfg = runtime.config.lock().await;
            cfg.install_root
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(suggest_default_install_root)
        }
    };
    Ok(InstallLayout::current(resolved_root).to_summary())
}

#[tauri::command]
pub async fn initialize_install_root(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
    root_path: String,
) -> Result<InitializeInstallRootResult, LauncherError> {
    runtime
        .initialize_install_root(root_path, sink_from_app(app))
        .await
}

#[tauri::command]
pub async fn check_game_path_health(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
) -> Result<GameImportValidation, LauncherError> {
    let cfg = runtime.config.lock().await.clone();
    let sink = sink_from_app(app);
    if cfg.dry_run_mode {
        return Ok(GameImportValidation {
            valid: true,
            path: cfg.game_dir,
            detected_executable: Some("launcher.exe (Dry-Run)".to_string()),
            missing_items: Vec::new(),
            message: "Dry-run mode healthy".to_string(),
        });
    }
    let result = validate_preliminary_game_directory(&cfg.game_dir);
    let payload = {
        let mut sm = runtime.state_machine.lock().await;
        if !result.valid && sm.current() == LauncherState::Ready {
            Some(sm.force_state(LauncherState::Corrupted, Some(result.message.clone())))
        } else if result.valid && sm.current() == LauncherState::Corrupted {
            Some(sm.force_state(
                LauncherRuntime::state_with_game(&cfg),
                Some(result.message.clone()),
            ))
        } else {
            None
        }
    };
    if let Some(p) = payload {
        sink.emit_state(&p);
    }
    Ok(result)
}

#[tauri::command]
pub async fn start_auto_path_discovery(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
    allow_download: bool,
) -> Result<(), LauncherError> {
    runtime
        .start_auto_path_discovery(sink_from_app(app), allow_download)
        .await;
    Ok(())
}

#[tauri::command]
pub async fn cancel_path_discovery(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
) -> Result<(), LauncherError> {
    runtime.cancel_path_discovery(sink_from_app(app)).await;
    Ok(())
}

#[tauri::command]
pub async fn submit_manual_game_path(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
    path: String,
) -> Result<LauncherConfig, LauncherError> {
    runtime
        .submit_manual_game_path(path, sink_from_app(app))
        .await
}

#[tauri::command]
pub async fn smart_repair_game_client(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
) -> Result<SmartRepairReport, LauncherError> {
    runtime.run_smart_repair(sink_from_app(app)).await
}

#[tauri::command]
pub async fn apply_repaired_game_dir(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
    path: String,
) -> Result<LauncherConfig, LauncherError> {
    runtime
        .apply_repaired_game_dir(path, sink_from_app(app))
        .await
}

#[tauri::command]
pub async fn simulate_launcher_state(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
    target_state: LauncherState,
) -> Result<LauncherState, LauncherError> {
    let sink = sink_from_app(app);
    let payload = {
        let mut sm = runtime.state_machine.lock().await;
        sm.force_state(target_state, Some("Simulated via UI".to_string()))
    };
    sink.emit_state(&payload);

    if matches!(
        target_state,
        LauncherState::Downloading | LauncherState::Installing
    ) {
        runtime
            .set_and_emit_progress(
                sink.as_ref(),
                ProgressPayload {
                    state: target_state,
                    step_index: None,
                    total_steps: None,
                    step_label: if target_state == LauncherState::Downloading {
                        "Downloading OverField pack...".to_string()
                    } else {
                        "Installing resources...".to_string()
                    },
                    percent: 62.5,
                    speed_mbps: if target_state == LauncherState::Downloading {
                        Some(48.2)
                    } else {
                        None
                    },
                    eta_seconds: Some(18),
                },
            )
            .await;
    }

    runtime
        .emit_log_line(
            sink.as_ref(),
            LogLevel::Info,
            "simulator",
            format!("Launcher state switched to '{target_state}'"),
        )
        .await;
    Ok(target_state)
}

#[tauri::command]
pub async fn list_profiles(
    runtime: State<'_, LauncherRuntime>,
) -> Result<Vec<AccountProfile>, LauncherError> {
    runtime.accounts.lock().await.list_profiles()
}

#[tauri::command]
pub async fn create_profile(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
    request: CreateProfileRequest,
) -> Result<AccountProfile, LauncherError> {
    let created = {
        let mut accounts = runtime.accounts.lock().await;
        run_blocking(|| accounts.create_profile(request))?
    };
    {
        let mut cfg = runtime.config.lock().await;
        cfg.active_profile_id = Some(created.id.clone());
        runtime.config_store.save(&cfg)?;
    }
    runtime
        .emit_log_line(
            sink_from_app(app).as_ref(),
            LogLevel::Info,
            "accounts",
            format!(
                "Created login identity '{}' (UID {})",
                created.display_name, created.uid
            ),
        )
        .await;
    Ok(created)
}

#[tauri::command]
pub async fn import_profile_save(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
    request: ImportSaveRequest,
) -> Result<AccountProfile, LauncherError> {
    let imported = {
        let mut accounts = runtime.accounts.lock().await;
        run_blocking(|| accounts.import_profile_save(request))?
    };
    {
        let mut cfg = runtime.config.lock().await;
        cfg.active_profile_id = Some(imported.id.clone());
        runtime.config_store.save(&cfg)?;
    }
    runtime
        .emit_log_line(
            sink_from_app(app).as_ref(),
            LogLevel::Info,
            "accounts",
            format!(
                "Imported SQLite save as '{}' (UID {})",
                imported.display_name, imported.uid
            ),
        )
        .await;
    Ok(imported)
}

#[tauri::command]
pub async fn rename_profile(
    runtime: State<'_, LauncherRuntime>,
    profile_id: String,
    new_display_name: String,
) -> Result<AccountProfile, LauncherError> {
    let _lifecycle = runtime.save_lifecycle_lock.lock().await;
    let profile = runtime.accounts.lock().await.get_profile(&profile_id)?;
    runtime
        .ensure_save_not_in_use(Some(&profile_id), Some(Path::new(&profile.save_path)))
        .await?;
    runtime
        .accounts
        .lock()
        .await
        .rename_profile(&profile_id, &new_display_name)
}

#[tauri::command]
pub async fn delete_profile(
    runtime: State<'_, LauncherRuntime>,
    profile_id: String,
) -> Result<(), LauncherError> {
    let _lifecycle = runtime.save_lifecycle_lock.lock().await;
    let profile = runtime.accounts.lock().await.get_profile(&profile_id)?;
    runtime
        .ensure_save_not_in_use(Some(&profile_id), Some(Path::new(&profile.save_path)))
        .await?;
    let profiles = {
        let mut accounts = runtime.accounts.lock().await;
        accounts.delete_profile(&profile_id)?;
        accounts.list_profiles()?
    };
    let mut cfg = runtime.config.lock().await;
    if cfg.active_profile_id.as_deref() == Some(profile_id.as_str()) {
        cfg.active_profile_id = profiles.first().map(|p| p.id.clone());
        runtime.config_store.save(&cfg)?;
    }
    Ok(())
}

#[tauri::command]
pub async fn set_active_profile(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
    profile_id: String,
) -> Result<LauncherConfig, LauncherError> {
    let profile = runtime.accounts.lock().await.get_profile(&profile_id)?;
    let updated = {
        let mut cfg = runtime.config.lock().await;
        cfg.active_profile_id = Some(profile.id.clone());
        runtime.config_store.save(&cfg)?;
        cfg.clone()
    };
    runtime
        .emit_log_line(
            sink_from_app(app).as_ref(),
            LogLevel::Info,
            "accounts",
            format!("Active profile switched to '{}'", profile.display_name),
        )
        .await;
    Ok(updated)
}

#[tauri::command]
pub async fn set_auto_login(
    runtime: State<'_, LauncherRuntime>,
    auto_login: bool,
) -> Result<LauncherConfig, LauncherError> {
    let mut cfg = runtime.config.lock().await;
    cfg.auto_login = auto_login;
    runtime.config_store.save(&cfg)?;
    Ok(cfg.clone())
}

#[tauri::command]
pub async fn backup_profile_save(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
    profile_id: String,
) -> Result<SaveBackupInfo, LauncherError> {
    let info = {
        let accounts = runtime.accounts.lock().await;
        run_blocking(|| accounts.backup_profile_save(&profile_id))?
    };
    runtime
        .emit_log_line(
            sink_from_app(app).as_ref(),
            LogLevel::Info,
            "backup",
            format!("Created snapshot '{}'", info.file_name),
        )
        .await;
    Ok(info)
}

#[tauri::command]
pub async fn list_save_backups(
    runtime: State<'_, LauncherRuntime>,
    profile_id: Option<String>,
) -> Result<Vec<SaveBackupInfo>, LauncherError> {
    runtime
        .accounts
        .lock()
        .await
        .list_backups(profile_id.as_deref())
}

#[tauri::command]
pub async fn restore_save_backup(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
    profile_id: String,
    backup_id: String,
) -> Result<AccountProfile, LauncherError> {
    let _lifecycle = runtime.save_lifecycle_lock.lock().await;
    let target = runtime.accounts.lock().await.get_profile(&profile_id)?;
    runtime
        .ensure_save_not_in_use(Some(&profile_id), Some(Path::new(&target.save_path)))
        .await?;
    let restored = {
        let mut accounts = runtime.accounts.lock().await;
        run_blocking(|| accounts.restore_backup(&profile_id, &backup_id))?
    };
    runtime
        .emit_log_line(
            sink_from_app(app).as_ref(),
            LogLevel::Info,
            "backup",
            format!(
                "Restored backup '{}' to profile '{}'",
                backup_id, restored.display_name
            ),
        )
        .await;
    Ok(restored)
}

#[tauri::command]
pub async fn get_config(
    runtime: State<'_, LauncherRuntime>,
) -> Result<LauncherConfig, LauncherError> {
    Ok(runtime.config.lock().await.clone())
}

#[tauri::command]
pub async fn update_config(
    runtime: State<'_, LauncherRuntime>,
    config: LauncherConfigPatch,
) -> Result<LauncherConfig, LauncherError> {
    runtime.patch_config(config).await
}

#[tauri::command]
pub async fn get_sha_policy_status(
    runtime: State<'_, LauncherRuntime>,
) -> Result<ShaPolicyStatus, LauncherError> {
    let cfg = runtime.config.lock().await.clone();
    Ok(policy_status(cfg.dev_disable_sha256_requested()))
}

#[tauri::command]
pub async fn check_game_update(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
) -> Result<GameUpdateCheckResult, LauncherError> {
    let cfg = runtime.config.lock().await.clone();
    let sink = sink_from_app(app);
    let control = runtime.begin_download().await?;
    let on_progress = runtime.progress_fn(sink.clone());
    let checked = runtime
        .check_game(None, Some((&control, &on_progress)))
        .await;
    *runtime.active_download.lock().await = None;
    let (res, _, manifest, ..) = checked?;
    if !res.update_available {
        crate::ownership::adopt_game(
            Path::new(&cfg.game_dir),
            Path::new(&cfg.catalog_dir),
            &manifest,
        );
        let app_data_dir = runtime.accounts.lock().await.app_data_dir().to_path_buf();
        crate::ownership::remember_install_roots(&app_data_dir, &cfg);
    }

    runtime
        .emit_log_line(
            sink.as_ref(),
            LogLevel::Info,
            "tuf",
            format!(
                "Checked game channel: latest={} delta={} file(s) ({} bytes)",
                res.latest_version, res.delta_file_count, res.delta_bytes
            ),
        )
        .await;
    if res.update_available {
        let mut sm = runtime.state_machine.lock().await;
        if sm.current() == LauncherState::Ready {
            let p = sm.force_state(
                LauncherState::UpdateAvailable,
                Some(format!("Update {} available", res.latest_version)),
            );
            sink.emit_state(&p);
        }
    }
    Ok(res)
}

#[tauri::command]
pub async fn start_game_update(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
    mode: String,
) -> Result<GameUpdateOutcome, LauncherError> {
    let compare_mode = match mode.as_str() {
        "verify_repair" => CompareMode::FullSha256,
        _ => CompareMode::FastSizeAndExists,
    };
    run_game_update(app, runtime.inner(), compare_mode, None).await
}

#[tauri::command]
pub async fn list_game_versions(
    runtime: State<'_, LauncherRuntime>,
) -> Result<VersionList, LauncherError> {
    runtime.list_game_versions().await
}

#[tauri::command]
pub async fn plan_game_switch(
    runtime: State<'_, LauncherRuntime>,
    version: String,
) -> Result<GameSwitchPlan, LauncherError> {
    runtime.plan_game_switch(&version).await
}

/// Installs the chosen game version and stays on it. The newest version is followed as before.
#[tauri::command]
pub async fn switch_game_version(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
    version: String,
) -> Result<GameUpdateOutcome, LauncherError> {
    run_game_update(
        app,
        runtime.inner(),
        CompareMode::FastSizeAndExists,
        Some(&version),
    )
    .await
}

async fn run_game_update(
    app: AppHandle,
    runtime: &LauncherRuntime,
    compare_mode: CompareMode,
    switch_to: Option<&str>,
) -> Result<GameUpdateOutcome, LauncherError> {
    if runtime
        .move_in_progress
        .load(std::sync::atomic::Ordering::SeqCst)
    {
        return Err(LauncherError::Other(
            "Cannot start game update while moving the game directory.".to_string(),
        ));
    }
    let cfg = runtime.config.lock().await.clone();
    let sink = sink_from_app(app);
    let managed_running = runtime.is_managed_session_running().await;
    // Refuse before hashing the whole game, not after.
    crate::system_guard::ensure_no_conflicting_processes(managed_running)?;
    crate::mods::restore(Path::new(&cfg.game_dir))?;

    let (channel, is_newest) = runtime.game_release(switch_to).await?;
    let (manifest, manifest_sha) = fetch_game_release(
        &runtime.http_client,
        &channel,
        &embedded_public_key_bytes()?,
    )
    .await?;
    let state_before = runtime.state_machine.lock().await.current();

    struct ActiveDownloadGuard {
        slot: Arc<tokio::sync::Mutex<Option<DownloadControl>>>,
    }
    impl Drop for ActiveDownloadGuard {
        fn drop(&mut self) {
            if let Ok(mut active) = self.slot.try_lock() {
                *active = None;
            }
        }
    }

    let control = runtime.begin_download().await?;
    let _active_guard = ActiveDownloadGuard {
        slot: runtime.active_download.clone(),
    };

    runtime
        .bandwidth_limiter
        .set_limit_mbps(cfg.download_speed_limit_mbps);
    let verify_sha256 = should_verify_sha256(cfg.dev_disable_sha256_requested());
    let options = DownloadOptions {
        concurrency: usize::from(cfg.download_concurrency.clamp(1, 16)),
        max_retries: 3,
        base_backoff_ms: 400,
        verify_sha256,
    };

    // Forced, because a repair starts from `Ready`: the game must not start while files change.
    let updating = runtime.state_machine.lock().await.force_state(
        LauncherState::Downloading,
        Some(format!("Updating to {}", manifest.version)),
    );
    sink.emit_state(&updating);
    let on_progress = runtime.progress_fn(sink.clone());

    let outcome = apply_game_manifest_update(
        &runtime.http_client,
        &manifest,
        &manifest_sha,
        &channel.fallback_base_urls,
        Path::new(&cfg.game_dir),
        Path::new(&cfg.catalog_dir),
        compare_mode,
        managed_running,
        options,
        &runtime.bandwidth_limiter,
        &control,
        on_progress,
        None,
    )
    .await;

    drop(_active_guard);
    {
        let mut active = runtime.active_download.lock().await;
        *active = None;
    }
    let app_data_dir = runtime.accounts.lock().await.app_data_dir().to_path_buf();
    crate::ownership::remember_install_roots(&app_data_dir, &cfg);

    match outcome {
        Ok(res) => {
            runtime
                .game_version_applied(&res.version, is_newest, switch_to.is_some())
                .await?;
            // Profiles need the game data that may only have arrived now.
            let _ = runtime.refresh_accounts_backend_from_config(&cfg).await;
            let mut sm = runtime.state_machine.lock().await;
            let p = sm.force_state(LauncherState::Ready, Some(res.message.clone()));
            sink.emit_state(&p);
            drop(sm);
            runtime
                .emit_log_line(sink.as_ref(), LogLevel::Info, "tuf", &res.message)
                .await;
            Ok(res)
        }
        Err(err) => {
            let mut sm = runtime.state_machine.lock().await;
            let next_state = state_after_failed_update(state_before, &err);
            let p = sm.force_state(next_state, Some(err.to_string()));
            sink.emit_state(&p);
            drop(sm);
            runtime
                .emit_log_line(sink.as_ref(), LogLevel::Error, "tuf", err.to_string())
                .await;
            Err(err)
        }
    }
}

#[tauri::command]
pub async fn pause_game_update(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
) -> Result<(), LauncherError> {
    if let Some(ctl) = runtime.active_download.lock().await.as_ref() {
        let last = runtime.last_update_progress.lock().await.clone();
        if let Some(shown) = last.and_then(|p| p.as_paused()) {
            ctl.pause();
            sink_from_app(app).emit_update_progress(&shown);
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn resume_game_update(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
) -> Result<(), LauncherError> {
    if let Some(ctl) = runtime.active_download.lock().await.as_ref() {
        ctl.resume();
        if let Some(last) = runtime.last_update_progress.lock().await.clone() {
            sink_from_app(app).emit_update_progress(&last.as_resumed());
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn cancel_game_update(runtime: State<'_, LauncherRuntime>) -> Result<(), LauncherError> {
    if let Some(ctl) = runtime.active_download.lock().await.as_ref() {
        ctl.cancel();
    }
    Ok(())
}

#[tauri::command]
pub async fn move_install_directory(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
    destination_dir: String,
) -> Result<LauncherConfig, LauncherError> {
    runtime
        .move_install_directory_runtime(destination_dir, sink_from_app(app))
        .await
}

#[tauri::command]
pub async fn check_launcher_update(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
) -> Result<LauncherUpdateInfo, LauncherError> {
    let cfg = runtime.config.lock().await.clone();
    let pubkey = embedded_public_key_bytes()?;
    let info = check_self_update_impl(
        &runtime.http_client,
        &cfg.launcher_channel_url,
        env!("CARGO_PKG_VERSION"),
        &pubkey,
    )
    .await?;

    {
        let mut cached = runtime.cached_launcher_update.lock().await;
        *cached = Some(info.clone());
    }
    if info.update_available {
        sink_from_app(app).emit_launcher_update(&info);
    }
    Ok(info)
}

#[tauri::command]
pub async fn apply_launcher_update(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
) -> Result<(), LauncherError> {
    let _cfg = runtime.config.lock().await.clone();
    let manifest = {
        let cached = runtime.cached_launcher_update.lock().await;
        cached
            .as_ref()
            .and_then(|i| i.channel_manifest.clone())
            .ok_or_else(|| LauncherError::Other("No launcher update manifest cached".to_string()))?
    };

    if !lh_tuf_core::is_version_newer(env!("CARGO_PKG_VERSION"), &manifest.version) {
        return Err(LauncherError::SchemaInvalid(format!(
            "Cached launcher manifest '{}' is not newer than current version '{}'",
            manifest.version,
            env!("CARGO_PKG_VERSION")
        )));
    }
    // The launcher restarts itself, which would close a running game session or cut a download.
    if runtime.is_managed_session_running().await || runtime.active_download.lock().await.is_some()
    {
        return Err(LauncherError::Other(
            "Close the game and wait for downloads to finish before updating the launcher."
                .to_string(),
        ));
    }
    let current_exe = std::env::current_exe()?;
    let app_data_dir = runtime.accounts.lock().await.app_data_dir().to_path_buf();
    let control = DownloadControl::default();
    let sink = sink_from_app(app.clone());
    let on_progress = runtime.progress_fn(sink);

    stage_and_spawn_self_updater(
        &runtime.http_client,
        &manifest,
        &current_exe,
        &app_data_dir,
        true,
        &runtime.bandwidth_limiter,
        &control,
        on_progress,
    )
    .await?;

    // Exit cleanly so Updater.exe can replace the running executable.
    app.exit(0);
    Ok(())
}

#[tauri::command]
pub async fn check_backend_update(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
) -> Result<BackendUpdateCheckResult, LauncherError> {
    let cfg = runtime.config.lock().await.clone();
    let pubkey = embedded_public_key_bytes()?;
    let res = match check_backend_update_impl(
        &runtime.http_client,
        &cfg.backend_channel_url,
        &pubkey,
        Path::new(&cfg.backend_binary_path),
        &cfg.localplay_dir,
    )
    .await
    {
        Ok((r, _)) => r,
        Err(LauncherError::HttpNotFound { .. }) => {
            runtime
                .emit_log_line(
                    sink_from_app(app).as_ref(),
                    LogLevel::Info,
                    "backend",
                    "Backend update channel is not published yet (HTTP 404).",
                )
                .await;
            return Ok(crate::backend_updater::unreleased_backend_check_result(
                Path::new(&cfg.backend_binary_path),
            ));
        }
        Err(err) => return Err(err),
    };
    runtime
        .emit_log_line(
            sink_from_app(app).as_ref(),
            LogLevel::Info,
            "backend",
            format!(
                "Checked backend channel: latest={} update_available={}",
                res.latest_version, res.update_available
            ),
        )
        .await;
    Ok(res)
}

#[tauri::command]
pub async fn update_backend_now(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
) -> Result<BackendUpdateOutcome, LauncherError> {
    runtime.update_backend(sink_from_app(app)).await
}

#[tauri::command]
pub async fn check_updates(
    runtime: State<'_, LauncherRuntime>,
    force: bool,
) -> Result<UpdateOverview, LauncherError> {
    Ok(runtime.check_updates(force).await)
}

#[tauri::command]
pub async fn get_backend_update_prompt(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
) -> Result<BackendUpdatePrompt, LauncherError> {
    let prompt = runtime.backend_update_prompt().await;
    if let Some(message) = &prompt.signature_error {
        runtime
            .emit_log_line(
                sink_from_app(app).as_ref(),
                LogLevel::Warn,
                "backend",
                format!("Update rejected, the installed version is used instead: {message}"),
            )
            .await;
    }
    Ok(prompt)
}

#[tauri::command]
pub async fn skip_backend_version(
    runtime: State<'_, LauncherRuntime>,
    version: String,
) -> Result<(), LauncherError> {
    runtime.skip_backend_version(version).await
}

#[tauri::command]
pub async fn list_backend_versions(
    runtime: State<'_, LauncherRuntime>,
) -> Result<VersionList, LauncherError> {
    runtime.list_backend_versions().await
}

#[tauri::command]
pub async fn plan_backend_switch(
    runtime: State<'_, LauncherRuntime>,
    version: String,
) -> Result<BackendSwitchPlan, LauncherError> {
    runtime.plan_backend_switch(&version).await
}

#[tauri::command]
pub async fn switch_backend_version(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
    version: String,
    accept_blocked: bool,
) -> Result<BackendUpdateOutcome, LauncherError> {
    runtime
        .switch_backend_version(&version, accept_blocked, sink_from_app(app))
        .await
}

#[tauri::command]
pub async fn read_image_data_url(path: String) -> Result<String, LauncherError> {
    let p = Path::new(&path);
    if !p.is_file() {
        return Err(LauncherError::InvalidPath(format!(
            "Image file not found: {path}"
        )));
    }
    let bytes = fs::read(p)?;
    let mime = match p
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())
        .as_deref()
    {
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        _ => "image/png",
    };
    Ok(format!("data:{mime};base64,{}", BASE64.encode(bytes)))
}

#[tauri::command]
pub async fn start_backend_manual(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
) -> Result<BackendStatus, LauncherError> {
    runtime.start_backend_manual(sink_from_app(app)).await
}

#[tauri::command]
pub async fn stop_backend_manual(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
) -> Result<BackendStatus, LauncherError> {
    runtime.stop_backend_manual(sink_from_app(app)).await
}

#[tauri::command]
pub async fn get_backend_status(
    runtime: State<'_, LauncherRuntime>,
) -> Result<BackendStatus, LauncherError> {
    Ok(runtime.backend_status().await)
}

#[tauri::command]
pub async fn list_backend_binaries(
    runtime: State<'_, LauncherRuntime>,
) -> Result<Vec<BackendBinaryInfo>, LauncherError> {
    let cfg = runtime.config.lock().await.clone();
    scan_backend_binaries(&cfg.backend_dir, cfg.active_backend())
}

#[tauri::command]
pub async fn inspect_backend_file(path: String) -> Result<BackendBinaryInfo, LauncherError> {
    tokio::task::spawn_blocking(move || inspect_backend(Path::new(&path)))
        .await
        .map_err(|e| LauncherError::Other(e.to_string()))?
}

/// Plays with this server program from now on, or with the installed one when `binary_path` is empty.
#[tauri::command]
pub async fn select_backend_binary(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
    binary_path: Option<String>,
) -> Result<LauncherConfig, LauncherError> {
    runtime
        .select_backend_file(binary_path, sink_from_app(app))
        .await
}

#[tauri::command]
pub async fn import_game_directory(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
    path: String,
) -> Result<GameImportValidation, LauncherError> {
    let validation = validate_game_directory(&path);
    if validation.valid {
        let updated = {
            let mut cfg = runtime.config.lock().await;
            let old_game = cfg.game_dir.clone();
            cfg.game_dir = path.clone();
            LauncherRuntime::rebase_catalog_dir_for_game_change(&mut cfg, &old_game, &path);
            validate_config(&cfg)?;
            runtime.config_store.save(&cfg)?;
            cfg.clone()
        };
        let _ = runtime.refresh_accounts_backend_from_config(&updated).await;
        let payload = {
            let mut sm = runtime.state_machine.lock().await;
            matches!(
                sm.current(),
                LauncherState::Ready
                    | LauncherState::NotInstalled
                    | LauncherState::UpdateAvailable
                    | LauncherState::Corrupted
            )
            .then(|| {
                sm.force_state(
                    LauncherRuntime::state_with_game(&updated),
                    Some(validation.message.clone()),
                )
            })
        };
        if let Some(p) = payload {
            sink_from_app(app).emit_state(&p);
        }
    }
    Ok(validation)
}

#[tauri::command]
pub async fn open_directory(
    runtime: State<'_, LauncherRuntime>,
    kind: DirectoryKind,
) -> Result<String, LauncherError> {
    let cfg = runtime.config.lock().await.clone();
    let layout_root = cfg
        .install_root
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(InstallLayout::current);
    let backend_dir = match kind {
        DirectoryKind::Backend => {
            if let Some(parent) = Path::new(cfg.active_backend()).parent() {
                parent.to_path_buf()
            } else if let Some(layout) = &layout_root {
                layout.backend_dir()
            } else {
                PathBuf::from(&cfg.backend_dir)
            }
        }
        _ => PathBuf::from(&cfg.backend_dir),
    };
    let target: PathBuf = match kind {
        DirectoryKind::Game => PathBuf::from(&cfg.game_dir),
        DirectoryKind::Backend => backend_dir,
        DirectoryKind::Saves => {
            let acc_saves = runtime.accounts.lock().await.saves_dir().to_path_buf();
            if acc_saves.exists() {
                acc_saves
            } else if let Some(layout) = &layout_root {
                layout.saves_dir()
            } else {
                acc_saves
            }
        }
        DirectoryKind::Logs => {
            if let Some(layout) = &layout_root {
                layout.logs_dir()
            } else {
                runtime.accounts.lock().await.app_data_dir().join("logs")
            }
        }
    };
    open_folder_in_explorer(&target)?;
    Ok(target.to_string_lossy().to_string())
}

/// Opens the standalone `Uninstaller.exe`. It closes this launcher itself, but only after the user
/// has confirmed what to remove.
#[tauri::command]
pub async fn open_uninstaller(runtime: State<'_, LauncherRuntime>) -> Result<(), LauncherError> {
    let exe = std::env::current_exe()?;
    let uninstaller = exe
        .parent()
        .and_then(lh_tuf_core::apps_entry::find_uninstaller)
        .ok_or_else(|| {
            LauncherError::Other("Uninstaller.exe was not found next to the launcher".to_string())
        })?;
    let game_dir = runtime.config.lock().await.game_dir.clone();
    crate::mods::restore_if_idle(Path::new(&game_dir))?;
    let language = match runtime.config.lock().await.language {
        UiLanguage::En => "en",
        UiLanguage::Vi => "vi",
    };
    std::process::Command::new(&uninstaller)
        .args(["--lang", language])
        .spawn()
        .map_err(|e| LauncherError::ProcessFailed(format!("Uninstaller.exe: {e}")))?;
    Ok(())
}

/// The interface shows players a plain sentence; the exact error text is kept here.
#[tauri::command]
pub async fn log_ui_error(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
    command: String,
    message: String,
) -> Result<(), LauncherError> {
    let sink = sink_from_app(app);
    runtime
        .emit_log_line(
            sink.as_ref(),
            LogLevel::Error,
            "launcher",
            format!("{command}: {message}"),
        )
        .await;
    Ok(())
}

#[tauri::command]
pub async fn get_logs(
    runtime: State<'_, LauncherRuntime>,
) -> Result<Vec<LogLinePayload>, LauncherError> {
    Ok(runtime.state_machine.lock().await.recent_logs())
}

#[tauri::command]
pub async fn clear_logs(runtime: State<'_, LauncherRuntime>) -> Result<(), LauncherError> {
    runtime.state_machine.lock().await.clear_logs();
    Ok(())
}

#[tauri::command]
pub async fn export_logs(runtime: State<'_, LauncherRuntime>) -> Result<String, LauncherError> {
    let logs = runtime.state_machine.lock().await.recent_logs();
    let install_root = runtime.config.lock().await.install_root.clone();
    let logs_dir = match install_root
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(root) => InstallLayout::current(root).logs_dir(),
        None => runtime.accounts.lock().await.app_data_dir().join("logs"),
    };
    fs::create_dir_all(&logs_dir)?;
    let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S").to_string();
    let file_path = logs_dir.join(format!("launcher-logs-{stamp}.log"));
    let body = logs
        .into_iter()
        .map(|l| {
            format!(
                "[{}] [{:?}] [{}] {}",
                l.timestamp, l.level, l.source, l.message
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&file_path, body)?;
    Ok(file_path.to_string_lossy().to_string())
}

async fn build_feedback_versions(runtime: &LauncherRuntime) -> FeedbackVersions {
    let cfg = runtime.config.lock().await.clone();
    let game_version = load_installed_state(Path::new(&cfg.game_dir))
        .map(|r| r.version)
        .unwrap_or_else(|| "unknown".to_string());
    // A hand-picked server is not the recorded release.
    let backend_version = cfg
        .custom_backend_path
        .is_none()
        .then_some(Path::new(&cfg.backend_binary_path))
        .and_then(Path::parent)
        .and_then(load_backend_installed_state)
        .map(|r| r.version)
        .unwrap_or_else(|| "local".to_string());
    let release_channel = if cfg.game_channel_url.contains("beta") {
        "beta".to_string()
    } else if cfg.game_channel_url.contains("nightly") {
        "nightly".to_string()
    } else {
        "stable".to_string()
    };
    let ui_language = match cfg.language {
        crate::settings::UiLanguage::Vi => "vi",
        crate::settings::UiLanguage::En => "en",
    }
    .to_string();

    FeedbackVersions {
        launcher_version: env!("CARGO_PKG_VERSION").to_string(),
        game_version,
        backend_version,
        release_channel,
        ui_language,
    }
}

#[tauri::command]
pub async fn prepare_feedback_diagnostics(
    runtime: State<'_, LauncherRuntime>,
    include_launcher_log: bool,
    include_backend_log: bool,
    include_system_info: bool,
) -> Result<FeedbackDiagnosticPreview, LauncherError> {
    let versions = build_feedback_versions(runtime.inner()).await;
    let logs = runtime.state_machine.lock().await.recent_logs();
    let app_data_dir = runtime.accounts.lock().await.app_data_dir().to_path_buf();
    let dry_run = runtime.config.lock().await.dry_run_mode;

    Ok(prepare_feedback_diagnostics_impl(
        versions,
        &logs,
        &app_data_dir,
        dry_run,
        include_launcher_log,
        include_backend_log,
        include_system_info,
    ))
}

#[tauri::command]
pub async fn submit_beta_feedback(
    app: AppHandle,
    runtime: State<'_, LauncherRuntime>,
    request: FeedbackSubmitRequest,
) -> Result<FeedbackSubmitResult, LauncherError> {
    let cancel_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let cancel_notify = Arc::new(tokio::sync::Notify::new());
    {
        let mut active = runtime.active_feedback_cancel.lock().await;
        if active.is_some() {
            return Err(LauncherError::Other(
                "A feedback upload is already in progress.".to_string(),
            ));
        }
        *active = Some((cancel_flag.clone(), cancel_notify.clone()));
    }

    let endpoint_url = runtime.config.lock().await.resolve_feedback_api_url();
    let versions = build_feedback_versions(runtime.inner()).await;
    let logs = runtime.state_machine.lock().await.recent_logs();
    let app_data_dir = runtime.accounts.lock().await.app_data_dir().to_path_buf();
    let dry_run = runtime.config.lock().await.dry_run_mode;

    let diagnostics = prepare_feedback_diagnostics_impl(
        versions,
        &logs,
        &app_data_dir,
        dry_run,
        request.include_launcher_log,
        request.include_backend_log,
        request.include_system_info,
    );

    let sink = sink_from_app(app);
    let sink_cb = sink.clone();
    let result = submit_feedback_request(
        &runtime.feedback_http_client,
        &endpoint_url,
        &request,
        &diagnostics,
        cancel_flag,
        cancel_notify,
        Arc::new(move |payload| sink_cb.emit_feedback_progress(&payload)),
    )
    .await;

    {
        let mut active = runtime.active_feedback_cancel.lock().await;
        *active = None;
    }

    match &result {
        Ok(res) => {
            let saved = crate::known_issues::remember_report(
                &app_data_dir,
                &res.feedback_id,
                &request,
                &diagnostics.versions,
            );
            if let Err(err) = saved {
                runtime
                    .emit_log_line(
                        sink.as_ref(),
                        LogLevel::Warn,
                        "feedback",
                        format!("Could not remember this report on this PC: {err}"),
                    )
                    .await;
            }
            runtime
                .emit_log_line(
                    sink.as_ref(),
                    LogLevel::Info,
                    "feedback",
                    format!(
                        "Feedback {} saved (dispatch_status={})",
                        res.feedback_id, res.dispatch_status
                    ),
                )
                .await;
        }
        Err(err) => {
            runtime
                .emit_log_line(
                    sink.as_ref(),
                    LogLevel::Warn,
                    "feedback",
                    format!("Feedback submit did not complete: {err}"),
                )
                .await;
        }
    }

    result
}

#[tauri::command]
pub async fn list_my_reports(
    runtime: State<'_, LauncherRuntime>,
) -> Result<MyReports, LauncherError> {
    let versions = build_feedback_versions(runtime.inner()).await;
    let app_data_dir = runtime.accounts.lock().await.app_data_dir().to_path_buf();
    Ok(my_reports(
        &runtime.http_client,
        lh_tuf_core::KNOWN_ISSUES_URL,
        &embedded_public_key_bytes()?,
        &app_data_dir,
        &versions,
    )
    .await)
}

/// Every published issue in the author's words, with its state for the versions on this PC.
#[tauri::command]
pub async fn list_known_issues(
    runtime: State<'_, LauncherRuntime>,
) -> Result<PublicIssues, LauncherError> {
    let versions = build_feedback_versions(runtime.inner()).await;
    let app_data_dir = runtime.accounts.lock().await.app_data_dir().to_path_buf();
    Ok(public_issues(
        &runtime.http_client,
        lh_tuf_core::KNOWN_ISSUES_URL,
        &embedded_public_key_bytes()?,
        &app_data_dir,
        &versions,
    )
    .await)
}

#[tauri::command]
pub async fn add_feedback_code(
    runtime: State<'_, LauncherRuntime>,
    code: String,
) -> Result<MyReports, LauncherError> {
    let app_data_dir = runtime.accounts.lock().await.app_data_dir().to_path_buf();
    crate::known_issues::add_code(&app_data_dir, &code)?;
    list_my_reports(runtime).await
}

#[tauri::command]
pub async fn cancel_beta_feedback(
    runtime: State<'_, LauncherRuntime>,
) -> Result<(), LauncherError> {
    if let Some((flag, notify)) = runtime.active_feedback_cancel.lock().await.as_ref() {
        flag.store(true, std::sync::atomic::Ordering::SeqCst);
        notify.notify_waiters();
    }
    Ok(())
}

async fn mod_library(runtime: &LauncherRuntime) -> (ModLibrary, PathBuf) {
    let library = ModLibrary::new(runtime.accounts.lock().await.app_data_dir());
    let game_dir = PathBuf::from(&runtime.config.lock().await.game_dir);
    (library, game_dir)
}

#[tauri::command]
pub async fn list_mods(runtime: State<'_, LauncherRuntime>) -> Result<Vec<ModInfo>, LauncherError> {
    let (library, game_dir) = mod_library(runtime.inner()).await;
    Ok(library.list(&game_dir))
}

/// Changes to mods take effect the next time the game starts.
#[tauri::command]
pub async fn install_mod(
    runtime: State<'_, LauncherRuntime>,
    path: String,
) -> Result<Vec<ModInfo>, LauncherError> {
    let (library, game_dir) = mod_library(runtime.inner()).await;
    tokio::task::spawn_blocking(move || {
        library.install(Path::new(&path))?;
        Ok(library.list(&game_dir))
    })
    .await
    .map_err(|e| LauncherError::Other(e.to_string()))?
}

#[tauri::command]
pub async fn set_mod_enabled(
    runtime: State<'_, LauncherRuntime>,
    id: String,
    enabled: bool,
) -> Result<Vec<ModInfo>, LauncherError> {
    let (library, game_dir) = mod_library(runtime.inner()).await;
    library.set_enabled(&id, enabled)?;
    Ok(library.list(&game_dir))
}

#[tauri::command]
pub async fn remove_mod(
    runtime: State<'_, LauncherRuntime>,
    id: String,
) -> Result<Vec<ModInfo>, LauncherError> {
    let (library, game_dir) = mod_library(runtime.inner()).await;
    library.remove(&id)?;
    Ok(library.list(&game_dir))
}

#[cfg(test)]
mod selected_backend_tests {
    use super::*;

    #[test]
    fn a_backend_picked_by_hand_does_not_borrow_the_recorded_version() {
        let dir = tempfile::tempdir().unwrap();
        let recorded = dir.path().join("lh-server.exe");
        let own = dir.path().join("lh-server-W5.1.1.exe");
        std::fs::write(&recorded, b"a").unwrap();
        std::fs::write(&own, b"b").unwrap();
        let mut cfg = LauncherConfig {
            backend_binary_path: recorded.to_string_lossy().into_owned(),
            ..Default::default()
        };
        assert_eq!(selected_backend_version(&cfg), None);
        std::fs::write(
            dir.path().join(".lh-backend-installed.json"),
            r#"{"version":"W5.1.0","filename":"lh-server.exe","sha256":"","updated_at":""}"#,
        )
        .unwrap();
        assert_eq!(selected_backend_version(&cfg).as_deref(), Some("W5.1.0"));
        cfg.custom_backend_path = Some(own.to_string_lossy().into_owned());
        assert_eq!(
            selected_backend_version(&cfg).as_deref(),
            Some("lh-server-W5.1.1")
        );
    }
}
