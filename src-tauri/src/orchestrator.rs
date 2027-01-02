use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader as TokioBufReader};
use tokio::net::TcpStream;
use tokio::process::{Child, Command};
use tokio::sync::{watch, Mutex};
use tokio::time::sleep;
use uuid::Uuid;

use crate::accounts::{
    awaits_first_start, init_blank_account_slot_db, refuse_emptied, AccountProfile,
    AccountRepository, JsonAccountRepository, ProfileBackendConfig, SaveSwitchStatus,
};
use crate::backend_updater::{
    adopt_backend_install, install_backend_release, installed_backend_is_intact,
    load_backend_installed_state, resolve_managed_backend_dir, restore_archived_backend,
    BackendUpdateOutcome,
};
use crate::download_engine::{
    paced_progress, BandwidthLimiter, DownloadControl, DownloadOptions, ProgressFn,
    UpdateProgressPayload,
};
use crate::error::LauncherError;
use crate::everything_search::{
    detect_running_everything, download_tool, ensure_custom_everything_ini,
    launch_portable_everything, run_signature_queries, score_preliminary_candidates,
    stop_portable_everything, unpack_saved_tool, validate_preliminary_game_directory,
    wait_for_portable_everything_ready, SearchTool, ES_TOOL, EVERYTHING_TOOL,
    PORTABLE_INSTANCE_NAME,
};
use crate::layout::InstallLayout;
use crate::localplay::{
    is_localplay_ready, is_workspace_localplay, python_command, LocalPlayPaths,
};
use crate::ports::{hold_session_ports, SessionPorts};
use crate::self_updater::LauncherUpdateInfo;
use crate::settings::{
    is_hard_blocklisted_path, validate_all_ports, validate_config, validate_path_string,
    ConfigStore, LauncherConfig,
};
use crate::state::{
    DiscoveryProgressPayload, DiscoveryStage, FeedbackUploadProgressPayload, LaunchAuthContext,
    LauncherState, LauncherStateMachine, LogLevel, LogLinePayload, ProgressPayload,
    StateChangedPayload, EVENT_DISCOVERY_PROGRESS, EVENT_FEEDBACK_UPLOAD_PROGRESS,
    EVENT_LAUNCHER_UPDATE, EVENT_LOG_LINE, EVENT_PROGRESS, EVENT_STATE_CHANGED,
    EVENT_UPDATE_PROGRESS,
};
use lh_tuf_core::BackendChannelManifest;

const DISPATCH_PATCH: &str = "2026-11-25-19-54-31";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendStatus {
    pub running: bool,
    pub dry_run: bool,
    pub pid: Option<u32>,
    pub http_port: u16,
    pub tcp_port: u16,
    pub binary_path: String,
    pub last_launch_context: Option<LaunchAuthContext>,
    #[serde(default)]
    pub active_profile_id: Option<String>,
    #[serde(default)]
    pub auto_login: Option<bool>,
}

/// Immutable runtime identity bound to a running broker/lh-server backend session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackendSessionBinding {
    pub profile_id: String,
    pub save_path_norm: String,
    pub auto_login: bool,
    pub tcp_port: u16,
    pub http_port: u16,
    pub backend_binary_norm: String,
    pub catalog_dir_norm: String,
    pub dry_run: bool,
    pub started_manually: bool,
}

impl BackendSessionBinding {
    pub fn from_inputs(
        cfg: &LauncherConfig,
        profile: &AccountProfile,
        started_manually: bool,
    ) -> Self {
        Self {
            profile_id: profile.id.clone(),
            save_path_norm: crate::game_updater::normalize_dir_for_compare(Path::new(
                &profile.save_path,
            )),
            auto_login: cfg.auto_login,
            tcp_port: cfg.tcp_port,
            http_port: cfg.http_port,
            backend_binary_norm: crate::game_updater::normalize_dir_for_compare(Path::new(
                cfg.active_backend(),
            )),
            catalog_dir_norm: crate::game_updater::normalize_dir_for_compare(Path::new(
                &cfg.catalog_dir,
            )),
            dry_run: cfg.dry_run_mode,
            started_manually,
        }
    }

    pub fn matches_desired(&self, desired: &Self) -> bool {
        self.profile_id == desired.profile_id
            && self.save_path_norm == desired.save_path_norm
            && self.auto_login == desired.auto_login
            && self.tcp_port == desired.tcp_port
            && self.http_port == desired.http_port
            && self.backend_binary_norm == desired.backend_binary_norm
            && self.catalog_dir_norm == desired.catalog_dir_norm
            && self.dry_run == desired.dry_run
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendBinaryInfo {
    pub name: String,
    pub path: String,
    pub sha256_short: String,
    pub sha256_full: String,
    pub size_bytes: u64,
    pub modified_at: String,
    pub is_selected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameImportValidation {
    pub valid: bool,
    pub path: String,
    pub detected_executable: Option<String>,
    pub missing_items: Vec<String>,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SmartRepairOutcome {
    AlreadyValid,
    AutoSelected,
    NeedsSelection,
    NotFound,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientCandidate {
    pub path: String,
    pub score: i64,
    pub from_hint: bool,
    pub is_native_stage_client: bool,
    pub modified_epoch_secs: u64,
    pub modified_at: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartRepairReport {
    pub outcome: SmartRepairOutcome,
    pub selected_path: Option<String>,
    pub candidates: Vec<ClientCandidate>,
    pub message: String,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DirectoryKind {
    Game,
    Backend,
    Saves,
    Logs,
}

pub trait EventSink: Send + Sync {
    fn emit_state(&self, payload: &StateChangedPayload);
    fn emit_progress(&self, payload: &ProgressPayload);
    fn emit_log(&self, payload: &LogLinePayload);
    fn emit_update_progress(&self, _payload: &UpdateProgressPayload) {}
    fn emit_launcher_update(&self, _payload: &LauncherUpdateInfo) {}
    fn emit_discovery_progress(&self, _payload: &DiscoveryProgressPayload) {}
    fn emit_feedback_progress(&self, _payload: &FeedbackUploadProgressPayload) {}
    /// L10: Applies the configured `PlayBehavior` when entering or leaving `Playing`.
    fn apply_play_behavior(
        &self,
        _behavior: crate::settings::PlayBehavior,
        _low_memory: bool,
        _entering_playing: bool,
    ) {
    }
}

#[derive(Clone)]
pub struct TauriEventSink {
    app: AppHandle,
}

impl TauriEventSink {
    pub fn new(app: AppHandle) -> Self {
        Self { app }
    }
}

impl EventSink for TauriEventSink {
    fn emit_state(&self, payload: &StateChangedPayload) {
        let _ = self.app.emit(EVENT_STATE_CHANGED, payload);
    }

    fn emit_progress(&self, payload: &ProgressPayload) {
        let _ = self.app.emit(EVENT_PROGRESS, payload);
    }

    fn emit_log(&self, payload: &LogLinePayload) {
        use tauri::Manager;
        // Kept in the state machine; the window reads them again when it becomes visible.
        if !self.app.state::<crate::window::WindowShell>().is_hidden() {
            let _ = self.app.emit(EVENT_LOG_LINE, payload);
        }
    }

    fn emit_update_progress(&self, payload: &UpdateProgressPayload) {
        let _ = self.app.emit(EVENT_UPDATE_PROGRESS, payload);
    }

    fn emit_launcher_update(&self, payload: &LauncherUpdateInfo) {
        let _ = self.app.emit(EVENT_LAUNCHER_UPDATE, payload);
    }

    fn emit_discovery_progress(&self, payload: &DiscoveryProgressPayload) {
        let _ = self.app.emit(EVENT_DISCOVERY_PROGRESS, payload);
    }

    fn emit_feedback_progress(&self, payload: &FeedbackUploadProgressPayload) {
        let _ = self.app.emit(EVENT_FEEDBACK_UPLOAD_PROGRESS, payload);
    }

    fn apply_play_behavior(
        &self,
        behavior: crate::settings::PlayBehavior,
        low_memory: bool,
        entering_playing: bool,
    ) {
        use crate::settings::PlayBehavior;
        use crate::window;
        use tauri::Manager;
        if low_memory && entering_playing {
            window::sleep(&self.app);
            return;
        }
        let released = self.app.get_webview_window(window::MAIN).is_none();
        match behavior {
            PlayBehavior::KeepOpen if !released => {}
            _ if !entering_playing => window::wake(&self.app),
            // Configurations saved as `minimize_to_tray` by older versions minimise as well.
            _ => {
                if let Some(window) = self.app.get_webview_window(window::MAIN) {
                    let _ = window.minimize();
                }
            }
        }
    }
}

/// Lifecycle phase for an active save DB lease. Mutations (rename/delete/restore)
/// stay blocked throughout `Starting`, `Running`, and `Stopping` until child exit finishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveLeasePhase {
    Starting,
    Running,
    Stopping,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveSaveLease {
    pub id: u64,
    pub profile_id: String,
    pub save_path_norm: String,
    pub phase: SaveLeasePhase,
}

#[derive(Default)]
pub struct ManagedChildren {
    pub backend_child: Option<Child>,
    pub dispatch_child: Option<Child>,
    pub game_child: Option<Child>,
    pub backend_dry_run_active: bool,
    pub game_stop_tx: Option<watch::Sender<bool>>,
    pub sdk_log_stop_tx: Option<watch::Sender<bool>>,
    pub broker_session_token: Option<String>,
    /// The ports the running server really uses. They differ from Settings when those were taken.
    pub ports: Option<SessionPorts>,
    pub active_run_dir: Option<PathBuf>,
    pub last_launch_context: Option<LaunchAuthContext>,
    pub active_backend_session: Option<BackendSessionBinding>,
    pub save_leases: Vec<ActiveSaveLease>,
    pub next_lease_id: u64,
}

impl Drop for ManagedChildren {
    fn drop(&mut self) {
        if let Some(tx) = self.sdk_log_stop_tx.take() {
            let _ = tx.send(true);
        }
        if let Some(mut game) = self.game_child.take() {
            let _ = game.start_kill();
        }
        if let Some(mut dispatch) = self.dispatch_child.take() {
            let _ = dispatch.start_kill();
        }
        if let Some(mut backend) = self.backend_child.take() {
            let _ = backend.start_kill();
        }
    }
}

#[derive(Clone, Default)]
pub struct DiscoverySession {
    pub cancel: Arc<AtomicBool>,
    pub portable_exe_path: Arc<std::sync::Mutex<Option<PathBuf>>>,
    pub portable_pid: Arc<std::sync::Mutex<Option<u32>>>,
}

impl DiscoverySession {
    pub fn cancel_and_cleanup(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        let exe_opt = self
            .portable_exe_path
            .lock()
            .ok()
            .and_then(|mut g| g.take());
        let pid_opt = self.portable_pid.lock().ok().and_then(|mut g| g.take());
        if exe_opt.is_some() || pid_opt.is_some() {
            stop_portable_everything(exe_opt.as_deref(), pid_opt);
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeInstallRootResult {
    pub config: LauncherConfig,
    pub path_valid: bool,
    pub layout: crate::layout::InstallLayoutSummary,
}

pub type FeedbackCancelHandle = (Arc<AtomicBool>, Arc<tokio::sync::Notify>);

#[derive(Clone)]
pub struct LauncherRuntime {
    pub state_machine: Arc<Mutex<LauncherStateMachine>>,
    pub config_store: Arc<ConfigStore>,
    pub config: Arc<Mutex<LauncherConfig>>,
    pub accounts: Arc<Mutex<JsonAccountRepository>>,
    pub children: Arc<Mutex<ManagedChildren>>,
    pub http_client: reqwest::Client,
    pub feedback_http_client: reqwest::Client,
    pub bandwidth_limiter: BandwidthLimiter,
    pub active_download: Arc<Mutex<Option<DownloadControl>>>,
    pub last_update_progress: Arc<Mutex<Option<UpdateProgressPayload>>>,
    pub cached_launcher_update: Arc<Mutex<Option<LauncherUpdateInfo>>>,
    pub update_cache: Arc<Mutex<crate::updates::UpdateCache>>,
    pub active_discovery: Arc<std::sync::Mutex<Option<DiscoverySession>>>,
    pub active_feedback_cancel: Arc<Mutex<Option<FeedbackCancelHandle>>>,
    /// Serializes save mutation commands (delete/restore/rename) against backend start/use.
    pub save_lifecycle_lock: Arc<Mutex<()>>,
    /// Exclusive flag held across the entire `move_install_directory` operation (L01).
    pub move_in_progress: Arc<AtomicBool>,
}

async fn http_loopback_request(
    port: u16,
    method: &str,
    path: &str,
    session_token: Option<&str>,
    io_timeout: Duration,
) -> Result<(u16, String), LauncherError> {
    let addr: SocketAddr = format!("127.0.0.1:{port}")
        .parse()
        .map_err(|e| LauncherError::InvalidPort(format!("{e}")))?;

    let fut = async {
        let mut stream = TcpStream::connect(addr).await.map_err(|e| {
            LauncherError::ProcessFailed(format!("Loopback connect 127.0.0.1:{port} failed: {e}"))
        })?;
        let mut req =
            format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n");
        if let Some(tok) = session_token {
            req.push_str(&format!("X-OverField-Session: {tok}\r\n"));
        }
        req.push_str("\r\n");
        stream
            .write_all(req.as_bytes())
            .await
            .map_err(LauncherError::Io)?;
        stream.flush().await.map_err(LauncherError::Io)?;

        let mut buf = Vec::new();
        stream
            .read_to_end(&mut buf)
            .await
            .map_err(LauncherError::Io)?;
        let raw = String::from_utf8_lossy(&buf);
        let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((raw.as_ref(), ""));
        let status_line = head.lines().next().unwrap_or("");
        let status: u16 = status_line
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        Ok::<_, LauncherError>((status, body.to_string()))
    };

    tokio::time::timeout(io_timeout, fut).await.map_err(|_| {
        LauncherError::ProcessFailed(format!("HTTP {method} 127.0.0.1:{port}{path} timed out"))
    })?
}

fn refresh_file_atomic_if_changed(src: &Path, dst: &Path) -> Result<bool, LauncherError> {
    if !src.is_file() {
        return Err(LauncherError::ProcessFailed(format!(
            "Source binary missing: {}",
            src.display()
        )));
    }
    let src_sha = compute_sha256(src)?;
    if dst.is_file() {
        if let Ok(dst_sha) = compute_sha256(dst) {
            if src_sha.eq_ignore_ascii_case(&dst_sha) {
                return Ok(false);
            }
        }
    }
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = dst.with_extension(format!("{}.tmp", Uuid::new_v4().simple()));
    fs::copy(src, &tmp)?;
    fs::rename(&tmp, dst)?;
    Ok(true)
}

impl LauncherRuntime {
    pub fn new(
        state_machine: LauncherStateMachine,
        config_store: ConfigStore,
        config: LauncherConfig,
        accounts: JsonAccountRepository,
    ) -> Self {
        let limiter = BandwidthLimiter::default();
        limiter.set_limit_mbps(config.download_speed_limit_mbps);
        let http_client = reqwest::Client::builder()
            .user_agent(concat!("Aiorila-LHLauncher/", env!("CARGO_PKG_VERSION")))
            .redirect(reqwest::redirect::Policy::limited(10))
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(30))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let feedback_http_client = crate::feedback::build_feedback_http_client();
        Self {
            state_machine: Arc::new(Mutex::new(state_machine)),
            config_store: Arc::new(config_store),
            config: Arc::new(Mutex::new(config)),
            accounts: Arc::new(Mutex::new(accounts)),
            children: Arc::new(Mutex::new(ManagedChildren::default())),
            http_client,
            feedback_http_client,
            bandwidth_limiter: limiter,
            active_download: Arc::new(Mutex::new(None)),
            last_update_progress: Arc::new(Mutex::new(None)),
            cached_launcher_update: Arc::new(Mutex::new(None)),
            update_cache: Arc::default(),
            active_discovery: Arc::new(std::sync::Mutex::new(None)),
            active_feedback_cancel: Arc::new(Mutex::new(None)),
            save_lifecycle_lock: Arc::new(Mutex::new(())),
            move_in_progress: Arc::new(AtomicBool::new(false)),
        }
    }

    pub async fn refresh_accounts_backend_from_config(
        &self,
        cfg: &LauncherConfig,
    ) -> Result<(), LauncherError> {
        let backend_cfg = ProfileBackendConfig::from_launcher_config(cfg);
        self.accounts
            .lock()
            .await
            .refresh_backend_paths(backend_cfg)
    }

    /// Recomputes `catalog_dir` when `game_dir` changes so nested catalogs stay synchronized
    /// while existing external catalogs are preserved.
    pub fn rebase_catalog_dir_for_game_change(
        cfg: &mut LauncherConfig,
        old_game_dir: &str,
        new_game_dir: &str,
    ) {
        let rebased = crate::game_updater::compute_rebased_catalog_dir(
            Path::new(old_game_dir),
            Path::new(new_game_dir),
            Path::new(&cfg.catalog_dir),
        );
        cfg.catalog_dir = rebased.to_string_lossy().to_string();
    }

    /// The state of a complete game folder. The server also reads the game data (catalog), which a
    /// folder copied from elsewhere lacks; `UpdateAvailable` lets the main button download it.
    pub fn state_with_game(cfg: &LauncherConfig) -> LauncherState {
        if cfg.dry_run_mode || catalog_manifest_path(cfg).is_file() {
            LauncherState::Ready
        } else {
            LauncherState::UpdateAvailable
        }
    }

    /// Applies the outcome of `verify_game_files` without holding `state_machine`
    /// across event emission or `emit_log_line` (prevents L03 self-deadlock).
    pub async fn apply_verify_game_files_outcome(
        &self,
        sink: &dyn EventSink,
        valid: bool,
        message: String,
    ) {
        if !valid {
            let payload = {
                let mut sm = self.state_machine.lock().await;
                sm.force_state(LauncherState::Corrupted, Some(message.clone()))
            };
            sink.emit_state(&payload);
            self.emit_log_line(sink, LogLevel::Error, "verify", message)
                .await;
        } else {
            let next = Self::state_with_game(&*self.config.lock().await);
            let payload = {
                let mut sm = self.state_machine.lock().await;
                let current = sm.current();
                if current == LauncherState::Corrupted
                    || current == LauncherState::Ready && next != LauncherState::Ready
                {
                    Some(sm.force_state(next, Some(message.clone())))
                } else {
                    None
                }
            };
            if let Some(p) = payload {
                sink.emit_state(&p);
            }
            self.emit_log_line(sink, LogLevel::Info, "verify", message)
                .await;
        }
    }

    pub async fn reserve_save_lease_starting(&self, profile: &AccountProfile) -> u64 {
        let mut children = self.children.lock().await;
        children.next_lease_id = children.next_lease_id.wrapping_add(1);
        let id = children.next_lease_id;
        children.save_leases.push(ActiveSaveLease {
            id,
            profile_id: profile.id.clone(),
            save_path_norm: crate::game_updater::normalize_dir_for_compare(Path::new(
                &profile.save_path,
            )),
            phase: SaveLeasePhase::Starting,
        });
        id
    }

    pub async fn promote_save_lease_running(&self, lease_id: u64) {
        let mut children = self.children.lock().await;
        if let Some(lease) = children.save_leases.iter_mut().find(|l| l.id == lease_id) {
            lease.phase = SaveLeasePhase::Running;
        }
    }

    pub async fn release_save_lease(&self, lease_id: u64) {
        let mut children = self.children.lock().await;
        children.save_leases.retain(|l| l.id != lease_id);
    }

    /// Rejects destructive save operations while a managed session, backend, or Starting/Stopping lease holds the save.
    pub async fn ensure_save_not_in_use(
        &self,
        profile_id: Option<&str>,
        save_path: Option<&Path>,
    ) -> Result<(), LauncherError> {
        let mut children = self.children.lock().await;
        if let Some(child) = children.backend_child.as_mut() {
            if !matches!(child.try_wait(), Ok(None)) {
                children.backend_child = None;
                children.active_backend_session = None;
            }
        }
        let target_norm = save_path.map(crate::game_updater::normalize_dir_for_compare);
        if let Some(lease) = children.save_leases.iter().find(|l| {
            let id_match = profile_id.is_some_and(|id| l.profile_id == id);
            let path_match = target_norm
                .as_deref()
                .is_some_and(|norm| norm == l.save_path_norm);
            id_match || path_match
        }) {
            return Err(LauncherError::Other(format!(
                "Save for profile '{}' is currently {:?} by a game/backend session. Wait until it stops first.",
                lease.profile_id, lease.phase
            )));
        }
        let session_active = children.backend_child.is_some()
            || children.dispatch_child.is_some()
            || children.game_child.is_some()
            || children.backend_dry_run_active;
        if !session_active {
            return Ok(());
        }
        if let Some(binding) = children.active_backend_session.as_ref() {
            let id_match = profile_id.is_some_and(|id| binding.profile_id == id);
            let path_match = target_norm
                .as_deref()
                .is_some_and(|norm| norm == binding.save_path_norm);
            if id_match || path_match {
                return Err(LauncherError::Other(format!(
                    "Save for profile '{}' is currently in use by a running session. Stop the game and backend first.",
                    binding.profile_id
                )));
            }
            return Ok(());
        }
        Err(LauncherError::Other(
            "A game or backend session is currently running. Stop it before modifying saves."
                .to_string(),
        ))
    }

    pub async fn patch_config(
        &self,
        patch: crate::settings::LauncherConfigPatch,
    ) -> Result<LauncherConfig, LauncherError> {
        let updated = {
            let mut guard = self.config.lock().await;
            let old_game_dir = guard.game_dir.clone();
            let old_catalog_dir = guard.catalog_dir.clone();
            let mut next = guard.clone();
            next.apply_patch(&patch);
            let catalog_explicitly_changed = patch
                .catalog_dir
                .as_deref()
                .is_some_and(|c| c != old_catalog_dir);
            if next.game_dir != old_game_dir && !catalog_explicitly_changed {
                let new_game = next.game_dir.clone();
                Self::rebase_catalog_dir_for_game_change(&mut next, &old_game_dir, &new_game);
            }
            validate_config(&next)?;
            self.config_store.save(&next)?;
            *guard = next.clone();
            next
        };
        self.bandwidth_limiter
            .set_limit_mbps(updated.download_speed_limit_mbps);
        let _ = self.refresh_accounts_backend_from_config(&updated).await;
        Ok(updated)
    }

    pub async fn move_install_directory_runtime(
        &self,
        destination_dir: String,
        sink: Arc<dyn EventSink>,
    ) -> Result<LauncherConfig, LauncherError> {
        struct MoveGuards {
            flag: Arc<AtomicBool>,
            download_slot: Arc<Mutex<Option<DownloadControl>>>,
        }
        impl Drop for MoveGuards {
            fn drop(&mut self) {
                self.flag.store(false, Ordering::SeqCst);
                if let Ok(mut slot) = self.download_slot.try_lock() {
                    *slot = None;
                }
            }
        }

        if self
            .move_in_progress
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err(LauncherError::Other(
                "A game directory move is already in progress.".to_string(),
            ));
        }
        {
            let mut active = self.active_download.lock().await;
            if active.is_some() {
                self.move_in_progress.store(false, Ordering::SeqCst);
                return Err(LauncherError::Other(
                    "Cannot move game directory while a download or update is running.".to_string(),
                ));
            }
            *active = Some(DownloadControl::default());
        }
        let _guards = MoveGuards {
            flag: self.move_in_progress.clone(),
            download_slot: self.active_download.clone(),
        };

        if self.is_managed_session_running().await {
            return Err(LauncherError::Other(
                "Cannot move game directory while the game or backend is running.".to_string(),
            ));
        }

        let cfg = self.config.lock().await.clone();
        let dest_trimmed = destination_dir.trim().to_string();
        let from = PathBuf::from(&cfg.game_dir);
        let to = PathBuf::from(&dest_trimmed);
        let mut preview_cfg = cfg.clone();
        preview_cfg.game_dir = dest_trimmed.clone();
        Self::rebase_catalog_dir_for_game_change(&mut preview_cfg, &cfg.game_dir, &dest_trimmed);
        validate_config(&preview_cfg)?;

        let cfg_store = self.config_store.clone();
        let config_mutex = self.config.clone();
        let old_game_dir = cfg.game_dir.clone();
        let expected_catalog = preview_cfg.catalog_dir.clone();
        let had_manifest = Path::new(&cfg.catalog_dir)
            .join("derived_manifest.sha256.json")
            .is_file();
        let on_progress = self.progress_fn(sink.clone());
        let bytes = tokio::task::spawn_blocking(move || {
            crate::game_updater::move_install_directory_with_commit(
                &from,
                &to,
                false,
                Some(&|p| on_progress(p)),
                |_placed_dir| {
                    if had_manifest
                        && !Path::new(&expected_catalog)
                            .join("derived_manifest.sha256.json")
                            .is_file()
                    {
                        return Err(LauncherError::InvalidPath(format!(
                            "Catalog manifest missing at destination after move: {expected_catalog}"
                        )));
                    }
                    // Lock and merge ONLY game_dir/catalog_dir so concurrent edits to other config
                    // fields are never overwritten (L01/L07).
                    let mut guard = config_mutex.blocking_lock();
                    let prev_game = guard.game_dir.clone();
                    let prev_catalog = guard.catalog_dir.clone();
                    guard.game_dir = dest_trimmed.clone();
                    Self::rebase_catalog_dir_for_game_change(
                        &mut guard,
                        &old_game_dir,
                        &dest_trimmed,
                    );
                    if let Err(err) = validate_config(&guard).and_then(|()| cfg_store.save(&guard))
                    {
                        guard.game_dir = prev_game;
                        guard.catalog_dir = prev_catalog;
                        return Err(err);
                    }
                    Ok(())
                },
            )
        })
        .await
        .map_err(|e| LauncherError::ProcessFailed(format!("Move task panicked: {e}")))??;

        let updated = self.config.lock().await.clone();
        let _ = self.refresh_accounts_backend_from_config(&updated).await;
        let app_data_dir = self.accounts.lock().await.app_data_dir().to_path_buf();
        crate::ownership::remember_install_roots(&app_data_dir, &updated);

        self.emit_log_line(
            sink.as_ref(),
            LogLevel::Info,
            "tuf",
            format!(
                "Moved game installation ({bytes} bytes) to {} (catalog: {})",
                updated.game_dir, updated.catalog_dir
            ),
        )
        .await;
        Ok(updated)
    }

    pub async fn is_managed_session_running(&self) -> bool {
        let ch = self.children.lock().await;
        ch.game_child.is_some()
            || ch.backend_child.is_some()
            || ch.dispatch_child.is_some()
            || ch.backend_dry_run_active
    }

    pub async fn emit_log_line(
        &self,
        sink: &dyn EventSink,
        level: LogLevel,
        source: &str,
        message: impl Into<String>,
    ) {
        let line = {
            let mut sm = self.state_machine.lock().await;
            sm.push_log(level, source, message)
        };
        sink.emit_log(&line);
    }

    pub async fn transition_and_emit(
        &self,
        sink: &dyn EventSink,
        to: LauncherState,
        reason: Option<String>,
    ) -> Result<StateChangedPayload, LauncherError> {
        let payload = {
            let mut sm = self.state_machine.lock().await;
            sm.transition(to, reason)?
        };
        sink.emit_state(&payload);
        Ok(payload)
    }

    pub async fn set_and_emit_progress(&self, sink: &dyn EventSink, progress: ProgressPayload) {
        {
            let mut sm = self.state_machine.lock().await;
            sm.set_progress(Some(progress.clone()));
        }
        sink.emit_progress(&progress);
    }

    pub async fn backend_status(&self) -> BackendStatus {
        let cfg = self.config.lock().await.clone();
        let mut children = self.children.lock().await;
        let real_pid = children.backend_child.as_ref().and_then(|c| c.id());
        let running = if let Some(child) = children.backend_child.as_mut() {
            match child.try_wait() {
                Ok(None) => true,
                _ => {
                    children.backend_child = None;
                    false
                }
            }
        } else {
            children.backend_dry_run_active
        };

        let (active_profile_id, active_auto_login) = match children.active_backend_session.as_ref()
        {
            Some(b) if running => (Some(b.profile_id.clone()), Some(b.auto_login)),
            _ => (None, None),
        };
        let ports = children
            .ports
            .filter(|_| running)
            .unwrap_or_else(|| SessionPorts::preferred(&cfg));
        BackendStatus {
            running,
            dry_run: cfg.dry_run_mode,
            pid: if running { real_pid } else { None },
            http_port: ports.http,
            tcp_port: ports.tcp,
            binary_path: cfg.active_backend().to_string(),
            last_launch_context: children.last_launch_context.clone(),
            active_profile_id,
            auto_login: active_auto_login,
        }
    }

    pub async fn start_backend_manual(
        &self,
        sink: Arc<dyn EventSink>,
    ) -> Result<BackendStatus, LauncherError> {
        if self.move_in_progress.load(Ordering::SeqCst) {
            return Err(LauncherError::Other(
                "Cannot start backend while moving the game directory.".to_string(),
            ));
        }
        let (mut cfg, profile, binding, lease_id) = {
            let _lifecycle = self.save_lifecycle_lock.lock().await;
            let cfg = self.config.lock().await.clone();
            let profile = self.resolve_active_profile(&cfg).await?;
            let binding = BackendSessionBinding::from_inputs(&cfg, &profile, true);
            {
                let mut children = self.children.lock().await;
                if let Some(child) = children.backend_child.as_mut() {
                    if !matches!(child.try_wait(), Ok(None)) {
                        children.backend_child = None;
                        children.active_backend_session = None;
                    }
                }
                if children.backend_dry_run_active || children.backend_child.is_some() {
                    return Err(LauncherError::BackendAlreadyRunning);
                }
                if cfg.dry_run_mode {
                    children.backend_dry_run_active = true;
                    children.active_backend_session = Some(binding.clone());
                }
            }
            let lease_id = self.reserve_save_lease_starting(&profile).await;
            (cfg, profile, binding, lease_id)
        };

        if cfg.dry_run_mode {
            self.promote_save_lease_running(lease_id).await;
            self.emit_log_line(
                sink.as_ref(),
                LogLevel::Info,
                "backend",
                format!(
                    "[Dry-Run] lh-server started manually (HTTP :{}, TCP :{}, profile='{}')",
                    cfg.http_port, cfg.tcp_port, profile.id
                ),
            )
            .await;
            return Ok(self.backend_status().await);
        }

        match self.spawn_real_backend(&cfg, &profile, sink.clone()).await {
            Ok(ports) => ports.apply_to(&mut cfg),
            Err(err) => {
                self.release_save_lease(lease_id).await;
                return Err(err);
            }
        }
        {
            let mut children = self.children.lock().await;
            children.active_backend_session = Some(binding);
        }
        if let Err(err) = self
            .wait_real_backend_ready(&cfg, Duration::from_secs(15))
            .await
        {
            let _ = self.shutdown_backend_internal(sink.as_ref(), false).await;
            self.release_save_lease(lease_id).await;
            return Err(err);
        }
        self.promote_save_lease_running(lease_id).await;
        Ok(self.backend_status().await)
    }

    pub async fn stop_backend_manual(
        &self,
        sink: Arc<dyn EventSink>,
    ) -> Result<BackendStatus, LauncherError> {
        self.shutdown_backend_internal(sink.as_ref(), true).await?;
        Ok(self.backend_status().await)
    }

    /// Stops the server before the Launcher ends. A stop that already runs, for example because
    /// the game was just closed, has taken the processes, so it is waited for as well.
    pub async fn stop_backend_before_exit(&self, sink: Arc<dyn EventSink>) {
        let _ = self.stop_backend_manual(sink).await;
        while self
            .children
            .lock()
            .await
            .save_leases
            .iter()
            .any(|lease| lease.phase == SaveLeasePhase::Stopping)
        {
            sleep(Duration::from_millis(50)).await;
        }
    }

    async fn resolve_active_profile(
        &self,
        cfg: &LauncherConfig,
    ) -> Result<AccountProfile, LauncherError> {
        let accounts = self.accounts.lock().await;
        let list = accounts.list_profiles()?;
        let selected_id = cfg
            .active_profile_id
            .clone()
            .or_else(|| list.first().map(|p| p.id.clone()))
            .ok_or_else(|| LauncherError::ProfileNotFound("none".to_string()))?;
        accounts.get_profile(&selected_id)
    }

    async fn shutdown_backend_internal(
        &self,
        sink: &dyn EventSink,
        require_running: bool,
    ) -> Result<(), LauncherError> {
        self.shutdown_backend_except_lease(sink, require_running, None)
            .await
    }

    async fn shutdown_backend_except_lease(
        &self,
        sink: &dyn EventSink,
        require_running: bool,
        keep_lease_id: Option<u64>,
    ) -> Result<(), LauncherError> {
        let (
            backend_opt,
            dispatch_opt,
            broker_port,
            token_opt,
            sdk_stop_opt,
            was_dry,
            stopping_lease_ids,
        ) = {
            let mut children = self.children.lock().await;
            let was_dry = children.backend_dry_run_active;
            children.backend_dry_run_active = false;
            let backend = children.backend_child.take();
            let dispatch = children.dispatch_child.take();
            let port = children.ports.take().map(|ports| ports.broker);
            let tok = children.broker_session_token.take();
            let sdk_stop = children.sdk_log_stop_tx.take();
            let prior_binding = children.active_backend_session.take();

            // L05: Keep save leases marked Stopping until child processes have ACTUALLY exited.
            let mut stopping_ids: Vec<u64> = Vec::new();
            for lease in children.save_leases.iter_mut() {
                // A lease that is already stopping belongs to the shutdown that runs now. Only
                // that one may release it, once the server has ended.
                if Some(lease.id) == keep_lease_id || lease.phase == SaveLeasePhase::Stopping {
                    continue;
                }
                lease.phase = SaveLeasePhase::Stopping;
                stopping_ids.push(lease.id);
            }
            if stopping_ids.is_empty() && (backend.is_some() || dispatch.is_some() || was_dry) {
                if let Some(binding) = prior_binding {
                    children.next_lease_id = children.next_lease_id.wrapping_add(1);
                    let id = children.next_lease_id;
                    children.save_leases.push(ActiveSaveLease {
                        id,
                        profile_id: binding.profile_id,
                        save_path_norm: binding.save_path_norm,
                        phase: SaveLeasePhase::Stopping,
                    });
                    stopping_ids.push(id);
                }
            }

            if require_running && !was_dry && backend.is_none() && dispatch.is_none() {
                children
                    .save_leases
                    .retain(|l| !stopping_ids.contains(&l.id));
                return Err(LauncherError::BackendNotRunning);
            }
            (
                backend,
                dispatch,
                port,
                tok,
                sdk_stop,
                was_dry,
                stopping_ids,
            )
        };

        if let Some(tx) = sdk_stop_opt {
            let _ = tx.send(true);
        }

        if backend_opt.is_some() || dispatch_opt.is_some() {
            self.emit_log_line(
                sink,
                LogLevel::Info,
                "orchestrator",
                "Stopping local backend stack gracefully...",
            )
            .await;
        }

        if let Some(mut dispatch) = dispatch_opt {
            let _ = dispatch.kill().await;
            let _ = dispatch.wait().await;
        }

        if let Some(mut backend) = backend_opt {
            let mut shutdown_ok = false;
            if let (Some(port), Some(tok)) = (broker_port, token_opt.as_deref()) {
                match http_loopback_request(
                    port,
                    "POST",
                    "/shutdown",
                    Some(tok),
                    Duration::from_secs(12),
                )
                .await
                {
                    Ok((200, body)) => {
                        self.emit_log_line(
                            sink,
                            LogLevel::Info,
                            "broker",
                            format!("Authenticated /shutdown succeeded (HTTP 200): {body}"),
                        )
                        .await;
                        shutdown_ok = true;
                    }
                    Ok((status, body)) => {
                        self.emit_log_line(
                            sink,
                            LogLevel::Warn,
                            "broker",
                            format!("Broker /shutdown returned HTTP {status}: {body}"),
                        )
                        .await;
                    }
                    Err(e) => {
                        self.emit_log_line(
                            sink,
                            LogLevel::Warn,
                            "broker",
                            format!("Broker /shutdown error ({e}); forcing process stop"),
                        )
                        .await;
                    }
                }
            }

            if shutdown_ok {
                let wait_res = tokio::time::timeout(Duration::from_secs(8), backend.wait()).await;
                if !matches!(wait_res, Ok(Ok(_))) {
                    let _ = backend.kill().await;
                    let _ = backend.wait().await;
                }
            } else {
                let _ = backend.kill().await;
                let _ = backend.wait().await;
            }
            self.emit_log_line(
                sink,
                LogLevel::Info,
                "backend",
                "lh-server & broker stopped cleanly (zero orphan processes).",
            )
            .await;
        } else if was_dry {
            self.emit_log_line(
                sink,
                LogLevel::Info,
                "backend",
                "[Dry-Run] lh-server stopped cleanly (zero orphan processes).",
            )
            .await;
        }

        if !stopping_lease_ids.is_empty() {
            let mut children = self.children.lock().await;
            children
                .save_leases
                .retain(|l| !stopping_lease_ids.contains(&l.id));
        }

        Ok(())
    }

    async fn spawn_real_backend(
        &self,
        cfg: &LauncherConfig,
        active_profile: &AccountProfile,
        sink: Arc<dyn EventSink>,
    ) -> Result<SessionPorts, LauncherError> {
        validate_config(cfg)?;
        let binary = Path::new(cfg.active_backend());
        if !binary.is_file() {
            return Err(LauncherError::ProcessFailed(format!(
                "lh-server binary not found at {}",
                binary.display()
            )));
        }

        let localplay_dir = PathBuf::from(&cfg.localplay_dir);
        let LocalPlayPaths {
            python_exe,
            broker_script,
            dispatch_script,
            profile_tool: tool_script,
            control_plane,
            dispatch_index,
            ..
        } = LocalPlayPaths::resolve(&localplay_dir);
        let catalog_dir = PathBuf::from(&cfg.catalog_dir);

        for (req_path, label) in [
            (&broker_script, "broker/lhcore_guest_backend.py"),
            (&dispatch_script, "broker/observe_dispatch.py"),
            (&tool_script, "broker/launcher_profile_tool.py"),
            (&catalog_dir, "catalog directory"),
            (&control_plane, "control_plane"),
            (&dispatch_index, "cn-resource-index.json"),
        ] {
            if !req_path.exists() {
                return Err(LauncherError::ProcessFailed(format!(
                    "Required LocalPlay asset missing ({label}): {}",
                    req_path.display()
                )));
            }
        }

        let held = hold_session_ports(SessionPorts::preferred(cfg))?;
        for line in &held.moved {
            self.emit_log_line(sink.as_ref(), LogLevel::Warn, "orchestrator", line.as_str())
                .await;
        }
        let ports = held.ports;

        let stamp = Utc::now().format("%Y%m%d-%H%M%S-%3f").to_string();
        let short_id = &Uuid::new_v4().simple().to_string()[..8];
        let run_dir = localplay_dir
            .join("runs")
            .join(format!("launcher-{stamp}-{short_id}"));
        fs::create_dir_all(&run_dir)?;

        // Prepare SQLite DB (protected AnhDat_Canonical ALWAYS stages a clean working copy;
        // mutable profiles run persistent after inspect + check-boot).
        let staged_db_path = if active_profile.is_protected
            || active_profile
                .save_path
                .to_lowercase()
                .contains("anhdat_canonical")
        {
            let dest = run_dir.join("lhcore").join("state_v3.sqlite3");
            let dest_str = dest.to_string_lossy().to_string();
            let src_path = if Path::new(&active_profile.save_path).is_file() {
                active_profile.save_path.clone()
            } else {
                localplay_dir
                    .join("save_profiles_v3")
                    .join("AnhDat_Canonical")
                    .join("state_v3.sqlite3")
                    .to_string_lossy()
                    .to_string()
            };
            self.run_python_tool(
                &python_exe,
                &tool_script,
                &[
                    "stage-canonical",
                    "--source-db",
                    &src_path,
                    "--dest-db",
                    &dest_str,
                ],
            )?;
            self.emit_log_line(
                sink.as_ref(),
                LogLevel::Info,
                "orchestrator",
                format!(
                    "Staged protected canonical copy into {} (source canonical DB untouched)",
                    dest.display()
                ),
            )
            .await;
            dest
        } else {
            let p = PathBuf::from(&active_profile.save_path);
            if !p.is_file() {
                return Err(LauncherError::ProcessFailed(format!(
                    "Profile SQLite save not found at {}",
                    p.display()
                )));
            }
            if fs::metadata(&p).map(|m| m.len()).unwrap_or(0) == 0 {
                if !awaits_first_start(active_profile) {
                    refuse_emptied(&p)?;
                }
                let player_id = active_profile
                    .player_label
                    .unwrap_or_else(|| u32::try_from(active_profile.uid).unwrap_or(2_000_001));
                let sdk_uid = active_profile
                    .sdk_uid
                    .clone()
                    .unwrap_or_else(|| format!("local-{}", active_profile.id));
                let account_type = active_profile.account_type.unwrap_or(30114);
                init_blank_account_slot_db(
                    binary,
                    &catalog_dir,
                    &python_exe,
                    &p,
                    player_id,
                    &sdk_uid,
                    &active_profile.display_name,
                    account_type,
                )?;
                self.emit_log_line(
                    sink.as_ref(),
                    LogLevel::Info,
                    "orchestrator",
                    format!(
                        "Initialized blank Day-0 account slot DB for '{}' via lh-server init-account-slot",
                        active_profile.display_name
                    ),
                )
                .await;
            }
            p
        };

        let inspect_json = self.run_python_tool(
            &python_exe,
            &tool_script,
            &["inspect", "--db", &staged_db_path.to_string_lossy()],
        )?;
        let player_label = inspect_json["player_label"]
            .as_u64()
            .ok_or_else(|| LauncherError::ProcessFailed("Missing player_label in DB".into()))?;
        let account_type = inspect_json["account_type"]
            .as_u64()
            .ok_or_else(|| LauncherError::ProcessFailed("Missing account_type in DB".into()))?;
        let sdk_uid = inspect_json["sdk_uid"]
            .as_str()
            .ok_or_else(|| LauncherError::ProcessFailed("Missing sdk_uid in DB".into()))?
            .to_string();
        let schema_version = inspect_json["schema_version"].as_u64().unwrap_or(3);

        if !active_profile.is_protected {
            if let (Ok(pl_u32), Ok(at_u32), Ok(sv_u32)) = (
                u32::try_from(player_label),
                u32::try_from(account_type),
                u32::try_from(schema_version),
            ) {
                let mut accounts = self.accounts.lock().await;
                let _ = accounts.sync_profile_identity(
                    &active_profile.id,
                    pl_u32,
                    at_u32,
                    sdk_uid.clone(),
                    sv_u32,
                );
            }
        }

        // Prepare dispatch index for staged/configured game client
        let dispatch_index_path = run_dir.join("cn-resource-index.json");
        self.run_python_tool(
            &python_exe,
            &tool_script,
            &[
                "prepare-dispatch-index",
                "--source-index",
                &dispatch_index.to_string_lossy(),
                "--dest-index",
                &dispatch_index_path.to_string_lossy(),
                "--client-dir",
                &cfg.game_dir,
            ],
        )?;

        let session_token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let log_file = run_dir.join("lh-server.log");
        let shutdown_receipt = run_dir.join("shutdown.json");

        let mut broker_cmd = Command::from(python_command(&python_exe));
        broker_cmd
            .arg(&broker_script)
            .arg("--lh-server")
            .arg(binary)
            .arg("--db")
            .arg(&staged_db_path)
            .arg("--catalog")
            .arg(&catalog_dir)
            .arg("--player-label")
            .arg(player_label.to_string())
            .arg("--tcp-port")
            .arg(ports.tcp.to_string())
            .arg("--broker-port")
            .arg(ports.broker.to_string())
            .arg("--log-file")
            .arg(&log_file)
            .arg("--shutdown-receipt")
            .arg(&shutdown_receipt)
            .arg("--expected-account-type")
            .arg(account_type.to_string())
            .arg(format!("--expected-sdk-uid={sdk_uid}"))
            .arg("--require-session-auth")
            .arg("--profile-id")
            .arg(&active_profile.id)
            .arg("--profile-name")
            .arg(&active_profile.display_name)
            .env("OVERFIELD_BROKER_SESSION", &session_token)
            .current_dir(&run_dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        if !cfg.auto_login {
            broker_cmd.arg("--manual-login");
        }

        drop(held.server);
        let mut broker_child = broker_cmd.spawn().map_err(|e| {
            LauncherError::ProcessFailed(format!("Failed to start broker/lh-server: {e}"))
        })?;

        let (ready_tx, mut ready_rx) = tokio::sync::oneshot::channel::<Result<String, String>>();
        if let Some(stdout) = broker_child.stdout.take() {
            let runtime = self.clone();
            let sink_clone = sink.clone();
            tokio::spawn(async move {
                let mut reader = TokioBufReader::new(stdout).lines();
                let mut ready_sender = Some(ready_tx);
                while let Ok(Some(line)) = reader.next_line().await {
                    if let Some(tx) = ready_sender.take() {
                        if line.contains("\"BACKEND_READY\"") {
                            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&line) {
                                if let Some(ctrl_addr) =
                                    val.get("control_addr").and_then(|v| v.as_str())
                                {
                                    let _ = tx.send(Ok(ctrl_addr.to_string()));
                                } else {
                                    let _ =
                                        tx.send(Err("BACKEND_READY missing control_addr".into()));
                                }
                            } else {
                                ready_sender = Some(tx);
                            }
                        } else {
                            ready_sender = Some(tx);
                        }
                    }
                    let (src, cleaned) = if let Some(rest) = line.strip_prefix("[lh-server] ") {
                        ("lh-server", rest.to_string())
                    } else {
                        ("broker", line)
                    };
                    runtime
                        .emit_log_line(sink_clone.as_ref(), LogLevel::Info, src, cleaned)
                        .await;
                }
                if let Some(tx) = ready_sender {
                    let _ = tx.send(Err("Broker stdout closed before BACKEND_READY".into()));
                }
            });
        }

        if let Some(stderr) = broker_child.stderr.take() {
            let runtime = self.clone();
            let sink_clone = sink.clone();
            tokio::spawn(async move {
                let mut reader = TokioBufReader::new(stderr).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    runtime
                        .emit_log_line(sink_clone.as_ref(), LogLevel::Warn, "broker", line)
                        .await;
                }
            });
        }

        {
            let mut children = self.children.lock().await;
            children.backend_child = Some(broker_child);
            children.ports = Some(ports);
            children.broker_session_token = Some(session_token);
            children.active_run_dir = Some(run_dir.clone());
        }

        // Longer than the broker's own 30 s limit, so a slow disk gets its full time and a
        // failed start reports the broker's reason.
        let control_addr = match tokio::time::timeout(Duration::from_secs(45), &mut ready_rx).await
        {
            Ok(Ok(Ok(addr))) => addr,
            Ok(Ok(Err(msg))) => {
                let _ = self.shutdown_backend_internal(sink.as_ref(), false).await;
                return Err(LauncherError::ProcessFailed(msg));
            }
            Ok(Err(_)) => {
                let _ = self.shutdown_backend_internal(sink.as_ref(), false).await;
                return Err(LauncherError::ProcessFailed(
                    "Broker exited before signaling BACKEND_READY".into(),
                ));
            }
            Err(_) => {
                let _ = self.shutdown_backend_internal(sink.as_ref(), false).await;
                return Err(LauncherError::ProcessFailed(
                    "Timed out waiting for broker BACKEND_READY".into(),
                ));
            }
        };

        let photo_cdn_url = format!("http://{control_addr}/photos");
        let dispatch_event_log = run_dir.join("dispatch-events.jsonl");

        let mut dispatch_cmd = Command::from(python_command(&python_exe));
        dispatch_cmd
            .arg(&dispatch_script)
            .arg("--control-plane")
            .arg(&control_plane)
            .arg("--index-file")
            .arg(&dispatch_index_path)
            .arg("--vault-root")
            .arg(&cfg.game_dir)
            .arg("--patch")
            .arg(DISPATCH_PATCH)
            .arg("--port")
            .arg(ports.http.to_string())
            .arg("--gateway-port")
            .arg(ports.tcp.to_string())
            .arg("--event-log")
            .arg(&dispatch_event_log)
            .arg("--photo-cdn-url")
            .arg(&photo_cdn_url)
            .arg("--bootstrap-proxy")
            .current_dir(&run_dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        drop(held.dispatch);
        let mut dispatch_child = dispatch_cmd.spawn().map_err(|e| {
            LauncherError::ProcessFailed(format!("Failed to start observe_dispatch: {e}"))
        })?;

        if let Some(stdout) = dispatch_child.stdout.take() {
            let runtime = self.clone();
            let sink_clone = sink.clone();
            tokio::spawn(async move {
                let mut reader = TokioBufReader::new(stdout).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    runtime
                        .emit_log_line(sink_clone.as_ref(), LogLevel::Info, "dispatch", line)
                        .await;
                }
            });
        }
        if let Some(stderr) = dispatch_child.stderr.take() {
            let runtime = self.clone();
            let sink_clone = sink.clone();
            tokio::spawn(async move {
                let mut reader = TokioBufReader::new(stderr).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    runtime
                        .emit_log_line(sink_clone.as_ref(), LogLevel::Warn, "dispatch", line)
                        .await;
                }
            });
        }

        {
            let mut children = self.children.lock().await;
            children.dispatch_child = Some(dispatch_child);
        }

        self.emit_log_line(
            sink.as_ref(),
            LogLevel::Info,
            "orchestrator",
            format!(
                "[2/5] Started lh-server + broker (:{}) + dispatch (:{}) | tcp :{} | run={}",
                ports.broker,
                ports.http,
                ports.tcp,
                run_dir.display()
            ),
        )
        .await;
        Ok(ports)
    }

    async fn wait_real_backend_ready(
        &self,
        cfg: &LauncherConfig,
        timeout: Duration,
    ) -> Result<(), LauncherError> {
        let deadline = tokio::time::Instant::now() + timeout;
        let tcp_addr: SocketAddr = format!("127.0.0.1:{}", cfg.tcp_port)
            .parse()
            .map_err(|e| LauncherError::InvalidPort(format!("{e}")))?;

        loop {
            {
                let mut children = self.children.lock().await;
                if let Some(ref mut b) = children.backend_child {
                    if let Ok(Some(status)) = b.try_wait() {
                        return Err(LauncherError::ProcessFailed(format!(
                            "Broker/lh-server exited prematurely ({status})"
                        )));
                    }
                }
                if let Some(ref mut d) = children.dispatch_child {
                    if let Ok(Some(status)) = d.try_wait() {
                        return Err(LauncherError::ProcessFailed(format!(
                            "Dispatch sidecar exited prematurely ({status})"
                        )));
                    }
                }
            }

            let tcp_ok = TcpStream::connect(tcp_addr).await.is_ok();
            let broker_ok = matches!(
                http_loopback_request(
                    cfg.broker_port,
                    "GET",
                    "/health",
                    None,
                    Duration::from_secs(2)
                )
                .await,
                Ok((200, _))
            );
            let dispatch_ok = matches!(
                http_loopback_request(
                    cfg.http_port,
                    "GET",
                    "/health",
                    None,
                    Duration::from_secs(2)
                )
                .await,
                Ok((200, _))
            );
            if tcp_ok && broker_ok && dispatch_ok {
                return Ok(());
            }

            if tokio::time::Instant::now() >= deadline {
                return Err(LauncherError::ProcessFailed(format!(
                    "Timed out waiting for readiness (tcp:{}={}, broker:{}={}, dispatch:{}={})",
                    cfg.tcp_port, tcp_ok, cfg.broker_port, broker_ok, cfg.http_port, dispatch_ok
                )));
            }
            sleep(Duration::from_millis(200)).await;
        }
    }

    fn run_python_tool(
        &self,
        python_exe: &Path,
        script: &Path,
        args: &[&str],
    ) -> Result<serde_json::Value, LauncherError> {
        let out = python_command(python_exe)
            .arg(script)
            .args(args)
            .output()
            .map_err(|e| {
                LauncherError::ProcessFailed(format!("Failed to invoke python helper: {e}"))
            })?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            let msg = serde_json::from_str::<serde_json::Value>(err.trim())
                .ok()
                .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_owned))
                .unwrap_or_else(|| err.trim().to_string());
            return Err(LauncherError::ProcessFailed(if msg.is_empty() {
                format!("Helper failed with {}", out.status)
            } else {
                msg
            }));
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        serde_json::from_str::<serde_json::Value>(stdout.trim()).map_err(|e| {
            LauncherError::ProcessFailed(format!("Invalid JSON output from helper: {e}"))
        })
    }

    pub async fn verify_live_environment(&self, cfg: &LauncherConfig) -> GameImportValidation {
        let mut base = validate_game_directory(&cfg.game_dir);
        let localplay_dir = Path::new(&cfg.localplay_dir);
        let sdk_src = localplay_dir.join("sdk_dll").join("PCGameSDK.dll");
        let sdk_dst = Path::new(&cfg.game_dir)
            .join("launcher_Data")
            .join("Plugins")
            .join("x86_64")
            .join("PCGameSDK.dll");
        let backend_bin = Path::new(cfg.active_backend());
        let catalog_manifest = catalog_manifest_path(cfg);

        if !backend_bin.is_file() {
            base.missing_items
                .push(format!("lh-server.exe ({})", backend_bin.display()));
        }
        if !sdk_src.is_file() && !sdk_dst.is_file() {
            base.missing_items.push("PCGameSDK.dll".to_string());
        }
        if !catalog_manifest.is_file() {
            base.missing_items
                .push("CN catalog derived_manifest.sha256.json".to_string());
        }
        if let Err(e) = validate_all_ports(cfg.http_port, cfg.tcp_port, cfg.broker_port) {
            base.missing_items.push(e.to_string());
        }

        if base.missing_items.is_empty() {
            base.valid = true;
            base.message = format!(
                "Verified client ({}), lh-server.exe, PCGameSDK.dll, and CN catalog.",
                base.detected_executable.as_deref().unwrap_or("client")
            );
        } else {
            base.valid = false;
            base.message = format!("Missing/invalid items: {}", base.missing_items.join(", "));
        }
        base
    }

    /// Sends download progress to the window at a pace it can draw, and remembers the last one.
    pub(crate) fn progress_fn(&self, sink: Arc<dyn EventSink>) -> ProgressFn {
        let last = self.last_update_progress.clone();
        paced_progress(Arc::new(move |p| {
            if let Ok(mut last) = last.try_lock() {
                *last = Some(p.clone());
            }
            sink.emit_update_progress(&p);
        }))
    }

    /// Reserves the single download slot. Pause, resume and cancel act on the returned control.
    pub(crate) async fn begin_download(&self) -> Result<DownloadControl, LauncherError> {
        let mut active = self.active_download.lock().await;
        if active.is_some() {
            return Err(LauncherError::Other(
                "Another download/update operation is already running".to_string(),
            ));
        }
        let control = DownloadControl::default();
        *active = Some(control.clone());
        Ok(control)
    }

    /// Downloads, verifies and installs a signed backend release, then switches the launcher to it.
    /// Saves are backed up first whenever the version changes. `pin` names a version the player
    /// picked and wants to stay on; only then may the release be older than the installed one.
    pub async fn install_backend(
        &self,
        manifest: &BackendChannelManifest,
        pin: Option<String>,
        sink: Arc<dyn EventSink>,
    ) -> Result<BackendUpdateOutcome, LauncherError> {
        self.ensure_not_moving()?;
        let control = self.begin_download().await?;
        let outcome = async {
            let managed_running = self.is_managed_session_running().await;
            crate::system_guard::ensure_no_conflicting_processes(managed_running)?;
            let cfg = self.config.lock().await.clone();
            self.backup_saves_before_switch(&cfg, &manifest.version, sink.as_ref())
                .await?;
            self.install_backend_inner(manifest, pin, &control, sink)
                .await
        }
        .await;
        *self.active_download.lock().await = None;
        outcome
    }

    fn ensure_not_moving(&self) -> Result<(), LauncherError> {
        if self.move_in_progress.load(Ordering::SeqCst) {
            return Err(LauncherError::Other(
                "Cannot install backend while moving the game directory.".to_string(),
            ));
        }
        Ok(())
    }

    async fn install_backend_inner(
        &self,
        manifest: &BackendChannelManifest,
        pin: Option<String>,
        control: &DownloadControl,
        sink: Arc<dyn EventSink>,
    ) -> Result<BackendUpdateOutcome, LauncherError> {
        let cfg = self.config.lock().await.clone();
        let managed_running = self.is_managed_session_running().await;
        let app_data_dir = self.accounts.lock().await.app_data_dir().to_path_buf();
        let target_dir = resolve_managed_backend_dir(&cfg, &app_data_dir);
        let installed_revoked = load_backend_installed_state(&target_dir)
            .is_some_and(|s| manifest.is_revoked(&s.version));
        self.bandwidth_limiter
            .set_limit_mbps(cfg.download_speed_limit_mbps);

        let outcome = install_backend_release(
            &self.http_client,
            manifest,
            &target_dir,
            managed_running,
            pin.is_some() || installed_revoked,
            DownloadOptions {
                concurrency: 1,
                max_retries: 3,
                base_backoff_ms: 300,
                verify_sha256: true,
            },
            &self.bandwidth_limiter,
            control,
            self.progress_fn(sink.clone()),
            None,
        )
        .await?;
        self.adopt_installed_backend(&target_dir, &outcome, pin, sink.as_ref())
            .await?;
        Ok(outcome)
    }

    /// A new backend may convert saves the first time it opens them, so every save is copied
    /// before the version changes. A working backend is not replaced without those copies; a
    /// missing or damaged one is, because the game cannot start otherwise.
    async fn backup_saves_before_switch(
        &self,
        cfg: &LauncherConfig,
        new_version: &str,
        sink: &dyn EventSink,
    ) -> Result<(), LauncherError> {
        let binary = Path::new(&cfg.backend_binary_path);
        let installed = binary
            .parent()
            .and_then(load_backend_installed_state)
            .map(|s| s.version);
        // Saves may have been played with a hand-picked server since then.
        if installed.as_deref() == Some(new_version) && cfg.custom_backend_path.is_none() {
            return Ok(());
        }
        let backups = self.accounts.lock().await.backup_all_saves();
        match backups {
            Ok(done) if done.is_empty() => Ok(()),
            Ok(done) => {
                self.emit_log_line(
                    sink,
                    LogLevel::Info,
                    "backup",
                    format!(
                        "Backed up {} save(s) before switching the backend to {new_version}",
                        done.len()
                    ),
                )
                .await;
                Ok(())
            }
            Err(err)
                if binary.is_file()
                    && is_localplay_ready(&cfg.localplay_dir)
                    && installed_backend_is_intact(binary) =>
            {
                Err(err)
            }
            Err(err) => {
                self.emit_log_line(
                    sink,
                    LogLevel::Warn,
                    "backup",
                    format!("Saves were not backed up before repairing the backend: {err}"),
                )
                .await;
                Ok(())
            }
        }
    }

    /// Points the launcher at a backend that was just put in place.
    async fn adopt_installed_backend(
        &self,
        target_dir: &Path,
        outcome: &BackendUpdateOutcome,
        pin: Option<String>,
        sink: &dyn EventSink,
    ) -> Result<(), LauncherError> {
        let app_data_dir = self.accounts.lock().await.app_data_dir().to_path_buf();
        let cfg = {
            let mut live = self.config.lock().await;
            let mut cfg = live.clone();
            adopt_backend_install(&mut cfg, target_dir, outcome);
            cfg.pinned_backend_version = pin;
            cfg.skipped_backend_version = None;
            cfg.custom_backend_path = None;
            self.config_store.save(&cfg)?;
            *live = cfg.clone();
            cfg
        };
        crate::ownership::remember_install_roots(&app_data_dir, &cfg);
        self.accounts
            .lock()
            .await
            .attach_backend(ProfileBackendConfig::from_launcher_config(&cfg))?;
        self.emit_log_line(sink, LogLevel::Info, "backend", &outcome.message)
            .await;
        Ok(())
    }

    async fn save_custom_backend(
        &self,
        custom: Option<String>,
    ) -> Result<LauncherConfig, LauncherError> {
        let cfg = {
            let mut live = self.config.lock().await;
            let mut cfg = live.clone();
            cfg.custom_backend_path = custom;
            validate_config(&cfg)?;
            self.config_store.save(&cfg)?;
            *live = cfg.clone();
            cfg
        };
        self.refresh_accounts_backend_from_config(&cfg).await?;
        Ok(cfg)
    }

    /// Plays with a server program the player picked, or with the installed one again (`None`).
    /// It may convert saves when it opens them, so every save is copied first.
    pub async fn select_backend_file(
        &self,
        path: Option<String>,
        sink: Arc<dyn EventSink>,
    ) -> Result<LauncherConfig, LauncherError> {
        self.ensure_not_moving()?;
        let _lifecycle = self.save_lifecycle_lock.lock().await;
        if !self.children.lock().await.save_leases.is_empty() {
            return Err(LauncherError::Other(
                "Close the game before changing the backend version.".to_string(),
            ));
        }
        let cfg = self.config.lock().await.clone();
        let custom = path.filter(|p| !p.eq_ignore_ascii_case(&cfg.backend_binary_path));
        if custom == cfg.custom_backend_path {
            return Ok(cfg);
        }
        if let Some(path) = custom.clone() {
            tokio::task::spawn_blocking(move || inspect_backend(Path::new(&path)))
                .await
                .map_err(|e| LauncherError::Other(e.to_string()))??;
        }
        // Held while saves are copied, so no update starts in between.
        let _control = self.begin_download().await?;
        let result = async {
            let saved = self.accounts.lock().await.backup_all_saves()?.len();
            let cfg = self.save_custom_backend(custom).await?;
            Ok::<_, LauncherError>((saved, cfg))
        }
        .await;
        *self.active_download.lock().await = None;
        let (saved, cfg) = result?;
        self.emit_log_line(
            sink.as_ref(),
            LogLevel::Info,
            "backend",
            format!(
                "Backend set to {} ({saved} save(s) backed up first)",
                cfg.active_backend()
            ),
        )
        .await;
        Ok(cfg)
    }

    /// Moves to the version the player picked, from this PC when possible. Saves are backed up,
    /// then converted if that version needs an older format. Nothing changes when a save cannot
    /// be opened by that version, unless the player accepted that (`accept_blocked`); a blocked
    /// save with a usable backup is then replaced by it.
    pub async fn switch_backend_version(
        &self,
        version: &str,
        accept_blocked: bool,
        sink: Arc<dyn EventSink>,
    ) -> Result<BackendUpdateOutcome, LauncherError> {
        self.ensure_not_moving()?;
        let _lifecycle = self.save_lifecycle_lock.lock().await;
        if !self.children.lock().await.save_leases.is_empty() {
            return Err(LauncherError::Other(
                "Close the game before changing the backend version.".to_string(),
            ));
        }
        let managed_running = self.is_managed_session_running().await;
        crate::system_guard::ensure_no_conflicting_processes(managed_running)?;

        let target = self.resolve_backend_target(version).await?;
        let plans = self
            .accounts
            .lock()
            .await
            .plan_save_switch(target.save_migration);
        let blocked: Vec<_> = plans
            .iter()
            .filter(|p| p.status == SaveSwitchStatus::Blocked)
            .collect();
        if !blocked.is_empty() && !accept_blocked {
            return Err(LauncherError::Other(format!(
                "Backend {version} cannot open {} save(s)",
                blocked.len()
            )));
        }

        let control = self.begin_download().await?;
        let result = async {
            let cfg = self.config.lock().await.clone();
            self.backup_saves_before_switch(&cfg, version, sink.as_ref())
                .await?;
            // Must run before the swap: only the newer helper knows how to undo its migrations. If
            // the swap fails, the newer backend simply upgrades these saves again.
            if let Some(migration) = target.save_migration {
                let accounts = self.accounts.lock().await;
                for plan in plans
                    .iter()
                    .filter(|p| p.status == SaveSwitchStatus::Downgrade)
                {
                    accounts.downgrade_save(&plan.profile_id, migration)?;
                }
            }
            let pin = (!target.is_latest).then(|| version.to_string());
            if target.on_disk {
                let app_data_dir = self.accounts.lock().await.app_data_dir().to_path_buf();
                let dir = resolve_managed_backend_dir(&cfg, &app_data_dir);
                match restore_archived_backend(&dir, version, managed_running) {
                    Ok(outcome) => {
                        self.adopt_installed_backend(&dir, &outcome, pin, sink.as_ref())
                            .await?;
                        return Ok(outcome);
                    }
                    Err(err) if target.manifest.is_none() => return Err(err),
                    Err(err) => {
                        self.emit_log_line(
                            sink.as_ref(),
                            LogLevel::Warn,
                            "backend",
                            format!("{err}; downloading it instead"),
                        )
                        .await;
                    }
                }
            }
            let manifest = target.manifest.as_ref().ok_or_else(|| {
                LauncherError::Other(format!("Backend {version} is not available"))
            })?;
            // `Some` even for the latest version: the player picked it, so coming from a newer
            // withdrawn release is fine too.
            let outcome = self
                .install_backend_inner(manifest, Some(version.to_string()), &control, sink.clone())
                .await?;
            if pin.is_none() {
                let mut cfg = self.config.lock().await;
                cfg.pinned_backend_version = None;
                self.config_store.save(&cfg)?;
            }
            Ok(outcome)
        }
        .await;
        *self.active_download.lock().await = None;
        let outcome = result?;

        for plan in blocked {
            let Some(backup) = &plan.backup else { continue };
            let restored = self
                .accounts
                .lock()
                .await
                .restore_backup(&plan.profile_id, &backup.id);
            let (level, message) = match restored {
                Ok(_) => (
                    LogLevel::Info,
                    format!(
                        "Restored backup '{}' for '{}'",
                        backup.id, plan.profile_name
                    ),
                ),
                Err(err) => (
                    LogLevel::Warn,
                    format!("Could not restore '{}': {err}", plan.profile_name),
                ),
            };
            self.emit_log_line(sink.as_ref(), level, "backup", message)
                .await;
        }
        Ok(outcome)
    }

    pub async fn run_play_lifecycle(
        &self,
        sink: Arc<dyn EventSink>,
        step_delay_ms: u64,
    ) -> Result<LaunchAuthContext, LauncherError> {
        if self.move_in_progress.load(Ordering::SeqCst) {
            return Err(LauncherError::Other(
                "Cannot launch game while moving the game directory.".to_string(),
            ));
        }
        // L05: Reserve a Starting lease under `save_lifecycle_lock` so rename/delete/restore
        // cannot race with Play startup.
        let (mut cfg, active_profile, play_lease_id) = {
            let _lifecycle = self.save_lifecycle_lock.lock().await;
            if self.move_in_progress.load(Ordering::SeqCst) {
                return Err(LauncherError::Other(
                    "Cannot launch game while moving the game directory.".to_string(),
                ));
            }
            let cfg = self.config.lock().await.clone();
            let active_profile = self.resolve_active_profile(&cfg).await?;
            let lease_id = self.reserve_save_lease_starting(&active_profile).await;
            (cfg, active_profile, lease_id)
        };
        struct StartingLeaseGuard {
            runtime: LauncherRuntime,
            lease_id: u64,
            armed: bool,
        }
        impl Drop for StartingLeaseGuard {
            fn drop(&mut self) {
                if self.armed {
                    if let Ok(mut children) = self.runtime.children.try_lock() {
                        children.save_leases.retain(|l| l.id != self.lease_id);
                    }
                }
            }
        }
        let mut lease_guard = StartingLeaseGuard {
            runtime: self.clone(),
            lease_id: play_lease_id,
            armed: true,
        };

        // Auto-fetch or update the local server from the signed backend channel before starting.
        // A developer workspace is managed by hand and is never replaced from here.
        let binary_path = Path::new(&cfg.backend_binary_path);
        let custom = cfg.custom_backend_path.clone();
        if let Some(path) = custom.as_ref().filter(|p| !Path::new(p).is_file()) {
            return Err(LauncherError::ProcessFailed(format!(
                "The chosen backend file is missing: {path}"
            )));
        }
        // A hand-picked server still needs the installed runtime files next to the real one.
        let mut backend_ready =
            (custom.is_some() || binary_path.is_file()) && is_localplay_ready(&cfg.localplay_dir);
        if !cfg.dry_run_mode
            && backend_ready
            && !is_workspace_localplay(&cfg.localplay_dir)
            && !installed_backend_is_intact(binary_path)
        {
            backend_ready = false;
            self.emit_log_line(
                sink.as_ref(),
                LogLevel::Warn,
                "backend",
                "Installed backend files are damaged and will be downloaded again.",
            )
            .await;
        }
        // A working backend starts as it is. Replacing it with a newer one is the player's choice,
        // made in the window shown before Play (see `updates::backend_update_prompt`).
        if !cfg.dry_run_mode && !backend_ready {
            let channel = match self.backend_channel(Duration::ZERO).await {
                Ok(channel) => channel,
                Err(LauncherError::HttpNotFound { .. }) => {
                    return Err(LauncherError::ProcessFailed(
                        "The game server (lh-server.exe) is not installed and has not been published for download yet (HTTP 404)."
                            .to_string(),
                    ));
                }
                Err(err) => return Err(err),
            };
            let pinned = cfg
                .pinned_backend_version
                .as_deref()
                .filter(|v| !channel.is_revoked(v))
                .and_then(|v| channel.release(v));
            let pin = pinned.as_ref().map(|m| m.version.clone());
            self.install_backend(&pinned.unwrap_or(channel), pin, sink.clone())
                .await?;
            if custom.is_some() {
                // Only the missing files were wanted, not another server program.
                self.save_custom_backend(custom).await?;
            }
            cfg = self.config.lock().await.clone();
        }

        let auth_ctx = LaunchAuthContext {
            profile_id: active_profile.id.clone(),
            display_name: active_profile.display_name.clone(),
            auto_login: cfg.auto_login,
        };

        self.transition_and_emit(
            sink.as_ref(),
            LauncherState::StartingBackend,
            Some("Launching game".to_string()),
        )
        .await?;

        // Step 1/5: verify_environment
        self.set_and_emit_progress(
            sink.as_ref(),
            ProgressPayload {
                state: LauncherState::StartingBackend,
                step_index: Some(1),
                total_steps: Some(5),
                step_label: "verify_environment".to_string(),
                percent: 20.0,
                speed_mbps: None,
                eta_seconds: None,
            },
        )
        .await;
        if let Err(err) = self
            .verify_environment_step(&cfg, &active_profile, sink.as_ref())
            .await
        {
            // "Repair" looks for the game, which does not help when a save or the server is missing.
            let next = if validate_game_directory(&cfg.game_dir).valid {
                Self::state_with_game(&cfg)
            } else {
                LauncherState::Corrupted
            };
            let _ = self
                .transition_and_emit(sink.as_ref(), next, Some(err.to_string()))
                .await;
            return Err(err);
        }
        if step_delay_ms > 0 {
            sleep(Duration::from_millis(step_delay_ms)).await;
        }

        // Step 2/5: start_backend
        self.set_and_emit_progress(
            sink.as_ref(),
            ProgressPayload {
                state: LauncherState::StartingBackend,
                step_index: Some(2),
                total_steps: Some(5),
                step_label: "start_backend".to_string(),
                percent: 45.0,
                speed_mbps: None,
                eta_seconds: None,
            },
        )
        .await;
        let desired_binding = BackendSessionBinding::from_inputs(&cfg, &active_profile, false);
        if cfg.dry_run_mode {
            let mismatch = {
                let children = self.children.lock().await;
                children.backend_dry_run_active
                    && children
                        .active_backend_session
                        .as_ref()
                        .is_some_and(|b| !b.matches_desired(&desired_binding))
            };
            if mismatch {
                self.emit_log_line(
                    sink.as_ref(),
                    LogLevel::Info,
                    "orchestrator",
                    format!(
                        "[2/5] [Dry-Run] Restarting backend session to match profile '{}' / auto_login={}",
                        active_profile.id, cfg.auto_login
                    ),
                )
                .await;
                let _ = self
                    .shutdown_backend_except_lease(sink.as_ref(), false, Some(play_lease_id))
                    .await;
            }
            {
                let mut children = self.children.lock().await;
                children.backend_dry_run_active = true;
                children.active_backend_session = Some(desired_binding);
            }
            self.emit_log_line(
                sink.as_ref(),
                LogLevel::Info,
                "orchestrator",
                format!(
                    "[2/5] [Dry-Run] Supervised lh-server started (HTTP :{}, TCP :{})",
                    cfg.http_port, cfg.tcp_port
                ),
            )
            .await;
        } else {
            let (is_alive, matches) = {
                let mut children = self.children.lock().await;
                let alive = if let Some(child) = children.backend_child.as_mut() {
                    match child.try_wait() {
                        Ok(None) => true,
                        _ => {
                            children.backend_child = None;
                            children.active_backend_session = None;
                            false
                        }
                    }
                } else {
                    false
                };
                let matches = children
                    .active_backend_session
                    .as_ref()
                    .is_some_and(|b| b.matches_desired(&desired_binding));
                (alive, matches)
            };
            if is_alive && !matches {
                self.emit_log_line(
                    sink.as_ref(),
                    LogLevel::Info,
                    "orchestrator",
                    format!(
                        "[2/5] Restarting running backend to bind profile '{}' (auto_login={})",
                        active_profile.id, cfg.auto_login
                    ),
                )
                .await;
                let _ = self
                    .shutdown_backend_except_lease(sink.as_ref(), false, Some(play_lease_id))
                    .await;
            }
            if !is_alive || !matches {
                if let Err(err) = self
                    .spawn_real_backend(&cfg, &active_profile, sink.clone())
                    .await
                {
                    let _ = self
                        .transition_and_emit(
                            sink.as_ref(),
                            LauncherState::Ready,
                            Some(err.to_string()),
                        )
                        .await;
                    return Err(err);
                }
                let mut children = self.children.lock().await;
                children.active_backend_session = Some(desired_binding);
            }
            // A server that was already running may have moved off the preferred ports.
            if let Some(ports) = self.children.lock().await.ports {
                ports.apply_to(&mut cfg);
            }
        }
        if step_delay_ms > 0 {
            sleep(Duration::from_millis(step_delay_ms)).await;
        }

        // Step 3/5: wait_backend_ready
        self.set_and_emit_progress(
            sink.as_ref(),
            ProgressPayload {
                state: LauncherState::StartingBackend,
                step_index: Some(3),
                total_steps: Some(5),
                step_label: "wait_backend_ready".to_string(),
                percent: 70.0,
                speed_mbps: None,
                eta_seconds: None,
            },
        )
        .await;
        if cfg.dry_run_mode {
            self.emit_log_line(
                sink.as_ref(),
                LogLevel::Info,
                "orchestrator",
                format!(
                    "[3/5] [Dry-Run] TCP/HTTP readiness probe passed on 127.0.0.1:{}",
                    cfg.tcp_port
                ),
            )
            .await;
        } else if let Err(err) = self
            .wait_real_backend_ready(&cfg, Duration::from_secs(15))
            .await
        {
            let _ = self.shutdown_backend_internal(sink.as_ref(), false).await;
            let _ = self
                .transition_and_emit(sink.as_ref(), LauncherState::Ready, Some(err.to_string()))
                .await;
            return Err(err);
        } else {
            self.emit_log_line(
                sink.as_ref(),
                LogLevel::Info,
                "orchestrator",
                format!(
                    "[3/5] Health probes passed (TCP :{}, Broker :{}, Dispatch :{})",
                    cfg.tcp_port, cfg.broker_port, cfg.http_port
                ),
            )
            .await;
        }
        if step_delay_ms > 0 {
            sleep(Duration::from_millis(step_delay_ms)).await;
        }

        // Step 4/5: spawn_game_client with LaunchAuthContext
        self.set_and_emit_progress(
            sink.as_ref(),
            ProgressPayload {
                state: LauncherState::StartingBackend,
                step_index: Some(4),
                total_steps: Some(5),
                step_label: "spawn_game_client".to_string(),
                percent: 90.0,
                speed_mbps: None,
                eta_seconds: None,
            },
        )
        .await;

        let (run_dir_opt, broker_token_opt) = {
            let mut children = self.children.lock().await;
            children.last_launch_context = Some(auth_ctx.clone());
            (
                children.active_run_dir.clone(),
                children.broker_session_token.clone(),
            )
        };

        let auth_mode_desc = if auth_ctx.auto_login {
            "auto_login=true (direct sign-in)"
        } else {
            "auto_login=false (manual in-game sign-in)"
        };
        self.emit_log_line(
            sink.as_ref(),
            LogLevel::Info,
            "orchestrator",
            format!(
                "[4/5] Launching game client with LaunchAuthContext {{ profile_id: '{}', display_name: '{}', {} }}",
                auth_ctx.profile_id, auth_ctx.display_name, auth_mode_desc,
            ),
        )
        .await;

        let (stop_tx, stop_rx) = watch::channel(false);
        if !cfg.dry_run_mode {
            let Some(game_exe) = Self::detect_game_executable(Path::new(&cfg.game_dir)) else {
                let err = LauncherError::ProcessFailed(format!(
                    "No game executable found inside {}",
                    cfg.game_dir
                ));
                let _ = self.shutdown_backend_internal(sink.as_ref(), false).await;
                let _ = self
                    .transition_and_emit(
                        sink.as_ref(),
                        LauncherState::Corrupted,
                        Some(err.to_string()),
                    )
                    .await;
                return Err(err);
            };
            let dispatch_url = format!("http://127.0.0.1:{}", cfg.http_port);
            let run_dir =
                run_dir_opt.unwrap_or_else(|| PathBuf::from(&cfg.localplay_dir).join("runs"));
            let sdk_log_path = run_dir.join("overfield_local_sdk.log");

            let mut cmd = Command::new(&game_exe);
            cmd.current_dir(&cfg.game_dir)
                .args(auth_ctx.to_cli_args())
                .env("OVERFIELD_BROKER_HOST", "127.0.0.1")
                .env("OVERFIELD_BROKER_PORT", cfg.broker_port.to_string())
                .env("OVERFIELD_DISPATCH_PROXY", &dispatch_url)
                .env("http_proxy", &dispatch_url)
                .env("https_proxy", &dispatch_url)
                .env("all_proxy", &dispatch_url)
                .env("no_proxy", "localhost,127.0.0.1")
                .env("OVERFIELD_SDK_LOG", &sdk_log_path)
                .env("OVERFIELD_NATIVE_RUN", &run_dir)
                .kill_on_drop(true);
            if let Some(ref tok) = broker_token_opt {
                cmd.env("OVERFIELD_BROKER_SESSION", tok);
            }
            for (k, v) in auth_ctx.to_env_vars() {
                cmd.env(k, v);
            }

            self.apply_mods(&cfg.game_dir, sink.as_ref()).await;
            let child = match cmd.spawn() {
                Ok(c) => c,
                Err(e) => {
                    self.restore_mods(sink.as_ref()).await;
                    let _ = self.shutdown_backend_internal(sink.as_ref(), false).await;
                    let _ = self
                        .transition_and_emit(
                            sink.as_ref(),
                            LauncherState::Ready,
                            Some(format!("Failed to launch game client: {e}")),
                        )
                        .await;
                    return Err(LauncherError::ProcessFailed(format!(
                        "Failed to launch game client: {e}"
                    )));
                }
            };

            let (sdk_stop_tx, sdk_stop_rx) = watch::channel(false);
            self.spawn_sdk_log_tailer(sdk_log_path, sdk_stop_rx, sink.clone());

            let mut children = self.children.lock().await;
            children.game_child = Some(child);
            children.game_stop_tx = Some(stop_tx);
            children.sdk_log_stop_tx = Some(sdk_stop_tx);
        } else {
            let mut children = self.children.lock().await;
            children.game_stop_tx = Some(stop_tx);
        }
        lease_guard.armed = false;
        self.promote_save_lease_running(play_lease_id).await;
        // Only record last_played AFTER the game client actually spawned.
        {
            let mut accounts = self.accounts.lock().await;
            let _ = accounts.mark_last_played(&auth_ctx.profile_id);
        }

        // Step 5/5: monitor_and_shutdown
        self.set_and_emit_progress(
            sink.as_ref(),
            ProgressPayload {
                state: LauncherState::Playing,
                step_index: Some(5),
                total_steps: Some(5),
                step_label: "monitor_and_shutdown".to_string(),
                percent: 100.0,
                speed_mbps: None,
                eta_seconds: None,
            },
        )
        .await;
        self.transition_and_emit(
            sink.as_ref(),
            LauncherState::Playing,
            Some(format!("Playing as {}", auth_ctx.display_name)),
        )
        .await?;
        sink.apply_play_behavior(cfg.play_behavior, cfg.low_memory_mode, true);

        self.emit_log_line(
            sink.as_ref(),
            LogLevel::Info,
            "orchestrator",
            "[5/5] Game session active; monitoring lifecycle for graceful shutdown.",
        )
        .await;

        let runtime_monitor = self.clone();
        let sink_monitor = sink.clone();
        let is_dry = cfg.dry_run_mode;
        tokio::spawn(async move {
            runtime_monitor
                .monitor_game_until_exit(sink_monitor, stop_rx, is_dry)
                .await;
        });

        Ok(auth_ctx)
    }

    fn spawn_sdk_log_tailer(
        &self,
        sdk_log_path: PathBuf,
        stop_rx: watch::Receiver<bool>,
        sink: Arc<dyn EventSink>,
    ) {
        let runtime = self.clone();
        tokio::spawn(async move {
            let mut offset: u64 = 0;
            loop {
                if let Ok(mut file) = File::open(&sdk_log_path) {
                    if let Ok(meta) = file.metadata() {
                        if meta.len() > offset && file.seek(SeekFrom::Start(offset)).is_ok() {
                            let mut chunk = String::new();
                            if file.read_to_string(&mut chunk).is_ok() {
                                offset += chunk.len() as u64;
                                for line in chunk.lines() {
                                    if !line.trim().is_empty() {
                                        runtime
                                            .emit_log_line(
                                                sink.as_ref(),
                                                LogLevel::Info,
                                                "sdk",
                                                line,
                                            )
                                            .await;
                                    }
                                }
                            }
                        }
                    }
                }
                if *stop_rx.borrow() {
                    break;
                }
                sleep(Duration::from_millis(350)).await;
            }
        });
    }

    /// Mods never stop the game from starting: a mod that cannot be used is only logged.
    async fn apply_mods(&self, game_dir: &str, sink: &dyn EventSink) {
        let app_data_dir = self.accounts.lock().await.app_data_dir().to_path_buf();
        let game_dir = PathBuf::from(game_dir);
        let done = tokio::task::spawn_blocking(move || {
            crate::mods::ModLibrary::new(&app_data_dir).apply(&game_dir)
        })
        .await
        .unwrap_or_else(|e| Err(LauncherError::Other(e.to_string())));
        match done {
            Ok(done) => {
                if !done.applied.is_empty() {
                    let line = format!("Mods in use: {}", done.applied.join(", "));
                    self.emit_log_line(sink, LogLevel::Info, "mods", line).await;
                }
                if !done.skipped.is_empty() {
                    let line = format!("Mods left out: {}", done.skipped.join(", "));
                    self.emit_log_line(sink, LogLevel::Warn, "mods", line).await;
                }
            }
            Err(e) => {
                let line = format!("Could not apply the mods: {e}");
                self.emit_log_line(sink, LogLevel::Error, "mods", line)
                    .await;
            }
        }
    }

    async fn restore_mods(&self, sink: &dyn EventSink) {
        let game_dir = self.config.lock().await.game_dir.clone();
        if let Err(e) = crate::mods::restore(Path::new(&game_dir)) {
            let line = format!("Original game files will be put back at the next start: {e}");
            self.emit_log_line(sink, LogLevel::Warn, "mods", line).await;
        }
    }

    async fn monitor_game_until_exit(
        &self,
        sink: Arc<dyn EventSink>,
        mut stop_rx: watch::Receiver<bool>,
        dry_run: bool,
    ) {
        let mut stop_requested = false;
        let mut exit_code: Option<i32> = None;
        let mut exit_error: Option<String> = None;
        if dry_run {
            while !*stop_rx.borrow() {
                if stop_rx.changed().await.is_err() {
                    break;
                }
            }
            stop_requested = true;
        } else {
            let mut ticker = tokio::time::interval(Duration::from_millis(250));
            loop {
                tokio::select! {
                    biased;
                    changed = stop_rx.changed() => {
                        if changed.is_err() || *stop_rx.borrow() {
                            stop_requested = true;
                            break;
                        }
                    }
                    _ = ticker.tick() => {
                        let (game_done, backend_crash, dispatch_crash) = {
                            let mut children = self.children.lock().await;
                            let game_done = if let Some(child) = children.game_child.as_mut() {
                                match child.try_wait() {
                                    Ok(None) => None,
                                    Ok(Some(status)) => Some(Ok(status.code())),
                                    Err(e) => Some(Err(e.to_string())),
                                }
                            } else {
                                Some(Ok(Some(0)))
                            };
                            let backend_crash = if let Some(child) = children.backend_child.as_mut() {
                                match child.try_wait() {
                                    Ok(None) => None,
                                    Ok(Some(status)) => Some(format!("backend exited unexpectedly ({status})")),
                                    Err(e) => Some(format!("backend status query failed: {e}")),
                                }
                            } else {
                                None
                            };
                            let dispatch_crash = if let Some(child) = children.dispatch_child.as_mut() {
                                match child.try_wait() {
                                    Ok(None) => None,
                                    Ok(Some(status)) => Some(format!("dispatch exited unexpectedly ({status})")),
                                    Err(e) => Some(format!("dispatch status query failed: {e}")),
                                }
                            } else {
                                None
                            };
                            (game_done, backend_crash, dispatch_crash)
                        };
                        if let Some(msg) = backend_crash {
                            self.emit_log_line(sink.as_ref(), LogLevel::Error, "backend", msg).await;
                        }
                        if let Some(msg) = dispatch_crash {
                            self.emit_log_line(sink.as_ref(), LogLevel::Error, "dispatch", msg).await;
                        }
                        if let Some(done) = game_done {
                            match done {
                                Ok(code) => exit_code = code,
                                Err(e) => exit_error = Some(e),
                            }
                            break;
                        }
                    }
                }
            }
            // Drop children mutex BEFORE awaiting kill/wait so status queries never block (L03/L09).
            let game_child = {
                let mut children = self.children.lock().await;
                children.game_child.take()
            };
            if let Some(mut child) = game_child {
                if stop_requested {
                    let _ = child.kill().await;
                }
                if let Ok(status) = child.wait().await {
                    if exit_code.is_none() {
                        exit_code = status.code();
                    }
                }
            }
        }

        if !dry_run {
            self.restore_mods(sink.as_ref()).await;
        }

        {
            let mut children = self.children.lock().await;
            children.game_stop_tx = None;
        }

        let (end_level, end_reason) =
            Self::classify_game_exit(stop_requested, exit_code, exit_error.as_deref());
        self.emit_log_line(sink.as_ref(), end_level, "orchestrator", &end_reason)
            .await;

        if let Err(err) = self.shutdown_backend_internal(sink.as_ref(), false).await {
            self.emit_log_line(
                sink.as_ref(),
                LogLevel::Error,
                "orchestrator",
                format!("Backend shutdown reported an error: {err}"),
            )
            .await;
        }
        let _ = self
            .transition_and_emit(sink.as_ref(), LauncherState::Ready, Some(end_reason))
            .await;
        let (behavior, low_memory) = {
            let cfg = self.config.lock().await;
            (cfg.play_behavior, cfg.low_memory_mode)
        };
        sink.apply_play_behavior(behavior, low_memory, false);
    }

    pub fn classify_game_exit(
        stop_requested: bool,
        exit_code: Option<i32>,
        exit_error: Option<&str>,
    ) -> (LogLevel, String) {
        if stop_requested {
            (
                LogLevel::Info,
                "Game session stopped by user request".to_string(),
            )
        } else if let Some(err) = exit_error {
            (LogLevel::Error, format!("Game session wait failed: {err}"))
        } else {
            match exit_code {
                Some(0) => (
                    LogLevel::Info,
                    "Game session ended cleanly (exit code 0)".to_string(),
                ),
                Some(code) => (
                    LogLevel::Error,
                    format!("Game process exited unexpectedly (exit code {code})"),
                ),
                None => (
                    LogLevel::Warn,
                    "Game process ended without an exit code".to_string(),
                ),
            }
        }
    }

    pub async fn stop_game_session(&self, sink: Arc<dyn EventSink>) -> Result<(), LauncherError> {
        let tx_opt = {
            let mut children = self.children.lock().await;
            children.game_stop_tx.take()
        };
        if let Some(tx) = tx_opt {
            let _ = tx.send(true);
            self.emit_log_line(
                sink.as_ref(),
                LogLevel::Info,
                "orchestrator",
                "Safe stop requested for active game session.",
            )
            .await;
        } else {
            let current = self.state_machine.lock().await.current();
            if current == LauncherState::Playing || current == LauncherState::StartingBackend {
                self.shutdown_backend_internal(sink.as_ref(), false).await?;
                self.transition_and_emit(
                    sink.as_ref(),
                    LauncherState::Ready,
                    Some("Session stopped".to_string()),
                )
                .await?;
            }
        }
        Ok(())
    }

    /// True from the moment Play starts the server until the game and the server have both ended.
    /// `None` when the state is being changed right now.
    pub fn try_game_session_active(&self) -> Option<bool> {
        let sm = self.state_machine.try_lock().ok()?;
        Some(Self::is_game_session(sm.current()))
    }

    pub async fn game_session_active(&self) -> bool {
        Self::is_game_session(self.state_machine.lock().await.current())
    }

    /// The game itself is running, not just being prepared.
    pub async fn game_playing(&self) -> bool {
        self.state_machine.lock().await.current() == LauncherState::Playing
    }

    fn is_game_session(state: LauncherState) -> bool {
        matches!(
            state,
            LauncherState::StartingBackend | LauncherState::Playing
        )
    }

    /// Stops the game and returns once the server has saved and ended. A game that is still
    /// starting is stopped as soon as it can be.
    pub async fn stop_game_and_wait(
        &self,
        sink: Arc<dyn EventSink>,
        limit: Duration,
    ) -> Result<(), LauncherError> {
        let finished = async {
            while self.game_session_active().await {
                let can_stop = self.children.lock().await.game_stop_tx.is_some();
                if can_stop {
                    self.stop_game_session(sink.clone()).await?;
                }
                sleep(Duration::from_millis(100)).await;
            }
            Ok(())
        };
        tokio::time::timeout(limit, finished).await.map_err(|_| {
            LauncherError::ProcessFailed("Closing the game took too long".to_string())
        })?
    }

    async fn verify_environment_step(
        &self,
        cfg: &LauncherConfig,
        active_profile: &AccountProfile,
        sink: &dyn EventSink,
    ) -> Result<(), LauncherError> {
        if cfg.dry_run_mode {
            self.emit_log_line(
                sink,
                LogLevel::Info,
                "orchestrator",
                "[1/5] [Dry-Run] verify_environment passed (game client & save container OK).",
            )
            .await;
            return Ok(());
        }

        let validation = self.verify_live_environment(cfg).await;
        if !validation.valid {
            return Err(LauncherError::ProcessFailed(validation.message));
        }

        // Keep staged PCGameSDK.dll in sync with LocalPlay sdk_dll build.
        let sdk_src = Path::new(&cfg.localplay_dir)
            .join("sdk_dll")
            .join("PCGameSDK.dll");
        if sdk_src.is_file() {
            let sdk_dst = Path::new(&cfg.game_dir)
                .join("launcher_Data")
                .join("Plugins")
                .join("x86_64")
                .join("PCGameSDK.dll");
            if refresh_file_atomic_if_changed(&sdk_src, &sdk_dst)? {
                crate::ownership::note_replaced_game_file(
                    Path::new(&cfg.game_dir),
                    "launcher_Data/Plugins/x86_64/PCGameSDK.dll",
                );
                self.emit_log_line(
                    sink,
                    LogLevel::Info,
                    "orchestrator",
                    format!("Refreshed staged PCGameSDK.dll at {}", sdk_dst.display()),
                )
                .await;
            }
        }

        // Validate selected profile DB exists and passes integrity/boot checks.
        let db_path = Path::new(&active_profile.save_path);
        if !db_path.is_file() {
            return Err(LauncherError::ProcessFailed(format!(
                "Save file missing for profile '{}': {}",
                active_profile.display_name,
                db_path.display()
            )));
        }

        self.emit_log_line(
            sink,
            LogLevel::Info,
            "orchestrator",
            format!(
                "[1/5] Verified client, lh-server.exe, PCGameSDK.dll & save '{}'.",
                active_profile.display_name
            ),
        )
        .await;
        Ok(())
    }

    pub async fn run_install_or_repair_simulation(
        &self,
        sink: Arc<dyn EventSink>,
        initial_state: LauncherState,
    ) -> Result<(), LauncherError> {
        match initial_state {
            LauncherState::NotInstalled | LauncherState::UpdateAvailable => {
                self.transition_and_emit(
                    sink.as_ref(),
                    LauncherState::Downloading,
                    Some("Downloading package".to_string()),
                )
                .await?;
                self.emit_log_line(
                    sink.as_ref(),
                    LogLevel::Info,
                    "updater",
                    "Downloading OverField preservation package...",
                )
                .await;

                for pct in [15.0_f32, 42.0, 74.0, 100.0] {
                    self.set_and_emit_progress(
                        sink.as_ref(),
                        ProgressPayload {
                            state: LauncherState::Downloading,
                            step_index: None,
                            total_steps: None,
                            step_label: "Downloading game archive".to_string(),
                            percent: pct,
                            speed_mbps: Some(46.8),
                            eta_seconds: Some(((100.0 - pct) / 15.0).ceil() as u32),
                        },
                    )
                    .await;
                    sleep(Duration::from_millis(220)).await;
                }

                self.transition_and_emit(
                    sink.as_ref(),
                    LauncherState::Installing,
                    Some("Extracting files".to_string()),
                )
                .await?;
                self.emit_log_line(
                    sink.as_ref(),
                    LogLevel::Info,
                    "updater",
                    "Verifying checksums and unpacking assets...",
                )
                .await;

                for pct in [30.0_f32, 70.0, 100.0] {
                    self.set_and_emit_progress(
                        sink.as_ref(),
                        ProgressPayload {
                            state: LauncherState::Installing,
                            step_index: None,
                            total_steps: None,
                            step_label: "Unpacking resources".to_string(),
                            percent: pct,
                            speed_mbps: None,
                            eta_seconds: Some(((100.0 - pct) / 25.0).ceil() as u32),
                        },
                    )
                    .await;
                    sleep(Duration::from_millis(200)).await;
                }

                self.transition_and_emit(
                    sink.as_ref(),
                    LauncherState::Ready,
                    Some("Installation complete".to_string()),
                )
                .await?;
            }
            LauncherState::Corrupted => {
                self.transition_and_emit(
                    sink.as_ref(),
                    LauncherState::Installing,
                    Some("Repairing files".to_string()),
                )
                .await?;
                self.emit_log_line(
                    sink.as_ref(),
                    LogLevel::Info,
                    "repair",
                    "Repairing corrupted manifest & asset chunks...",
                )
                .await;

                for pct in [25.0_f32, 65.0, 100.0] {
                    self.set_and_emit_progress(
                        sink.as_ref(),
                        ProgressPayload {
                            state: LauncherState::Installing,
                            step_index: None,
                            total_steps: None,
                            step_label: "Repairing integrity".to_string(),
                            percent: pct,
                            speed_mbps: None,
                            eta_seconds: Some(((100.0 - pct) / 25.0).ceil() as u32),
                        },
                    )
                    .await;
                    sleep(Duration::from_millis(200)).await;
                }

                self.transition_and_emit(
                    sink.as_ref(),
                    LauncherState::Ready,
                    Some("Repair completed".to_string()),
                )
                .await?;
            }
            _ => {}
        }
        Ok(())
    }

    pub async fn run_smart_repair(
        &self,
        sink: Arc<dyn EventSink>,
    ) -> Result<SmartRepairReport, LauncherError> {
        let cfg = self.config.lock().await.clone();

        self.transition_and_emit(
            sink.as_ref(),
            LauncherState::Installing,
            Some("Smart Repair scanning".to_string()),
        )
        .await?;
        self.set_and_emit_progress(
            sink.as_ref(),
            ProgressPayload {
                state: LauncherState::Installing,
                step_index: None,
                total_steps: None,
                step_label: "Scanning fixed drives for valid OverField Client...".to_string(),
                percent: 45.0,
                speed_mbps: None,
                eta_seconds: None,
            },
        )
        .await;
        self.emit_log_line(
            sink.as_ref(),
            LogLevel::Info,
            "repair",
            "Smart Repair: checking current game_dir, PlaytestW3 hints, and fixed drives...",
        )
        .await;

        let hint_script = Path::new(&cfg.localplay_dir).join("Start-PlaytestW3Sandbox.ps1");
        let hint_opt = hint_script.is_file().then_some(hint_script);
        let current_dir = cfg.game_dir.clone();

        let report = tokio::task::spawn_blocking(move || {
            let roots = enumerate_fixed_drives();
            resolve_smart_repair(&current_dir, &roots, hint_opt.as_deref(), 5)
        })
        .await
        .map_err(|e| LauncherError::ProcessFailed(format!("Smart repair task panicked: {e}")))?;

        match report.outcome {
            SmartRepairOutcome::AlreadyValid => {
                self.transition_and_emit(
                    sink.as_ref(),
                    Self::state_with_game(&cfg),
                    Some(report.message.clone()),
                )
                .await?;
                self.emit_log_line(sink.as_ref(), LogLevel::Info, "repair", &report.message)
                    .await;
            }
            SmartRepairOutcome::AutoSelected => {
                let mut next = Self::state_with_game(&cfg);
                if let Some(ref chosen) = report.selected_path {
                    let updated = {
                        let mut guard = self.config.lock().await;
                        let old_game = guard.game_dir.clone();
                        guard.game_dir = chosen.clone();
                        Self::rebase_catalog_dir_for_game_change(&mut guard, &old_game, chosen);
                        validate_config(&guard)?;
                        self.config_store.save(&guard)?;
                        guard.clone()
                    };
                    let _ = self.refresh_accounts_backend_from_config(&updated).await;
                    next = Self::state_with_game(&updated);
                }
                self.transition_and_emit(sink.as_ref(), next, Some(report.message.clone()))
                    .await?;
                self.emit_log_line(sink.as_ref(), LogLevel::Info, "repair", &report.message)
                    .await;
            }
            SmartRepairOutcome::NeedsSelection => {
                self.transition_and_emit(
                    sink.as_ref(),
                    LauncherState::Corrupted,
                    Some(report.message.clone()),
                )
                .await?;
                self.emit_log_line(
                    sink.as_ref(),
                    LogLevel::Warn,
                    "repair",
                    format!(
                        "Smart Repair found {} tied candidates requiring user choice.",
                        report.candidates.len()
                    ),
                )
                .await;
            }
            SmartRepairOutcome::NotFound => {
                self.transition_and_emit(
                    sink.as_ref(),
                    LauncherState::Corrupted,
                    Some(report.message.clone()),
                )
                .await?;
                self.emit_log_line(sink.as_ref(), LogLevel::Error, "repair", &report.message)
                    .await;
            }
        }

        Ok(report)
    }

    pub async fn apply_repaired_game_dir(
        &self,
        path: String,
        sink: Arc<dyn EventSink>,
    ) -> Result<LauncherConfig, LauncherError> {
        validate_path_string(&path)?;
        let validation = validate_game_directory(&path);
        if !validation.valid {
            return Err(LauncherError::InvalidPath(validation.message));
        }
        let updated = {
            let mut guard = self.config.lock().await;
            let old_game = guard.game_dir.clone();
            guard.game_dir = path.clone();
            Self::rebase_catalog_dir_for_game_change(&mut guard, &old_game, &path);
            validate_config(&guard)?;
            self.config_store.save(&guard)?;
            guard.clone()
        };
        let _ = self.refresh_accounts_backend_from_config(&updated).await;
        let payload = {
            let mut sm = self.state_machine.lock().await;
            sm.force_state(
                Self::state_with_game(&updated),
                Some(format!("Repaired game_dir: {path}")),
            )
        };
        sink.emit_state(&payload);
        self.emit_log_line(
            sink.as_ref(),
            LogLevel::Info,
            "repair",
            format!("Applied selected OverField Client directory: {path}"),
        )
        .await;
        Ok(updated)
    }

    pub async fn initialize_install_root(
        &self,
        root_path: String,
        sink: Arc<dyn EventSink>,
    ) -> Result<InitializeInstallRootResult, LauncherError> {
        let trimmed = root_path.trim().trim_matches('"').to_string();
        validate_path_string(&trimmed)?;
        if trimmed.is_empty() {
            return Err(LauncherError::InvalidPath(
                "Install root directory cannot be empty".to_string(),
            ));
        }

        let layout = InstallLayout::current(&trimmed);
        layout.ensure_directories()?;

        let (updated_cfg, path_valid) = {
            let mut cfg = self.config.lock().await;
            cfg.install_root = Some(trimmed.clone());
            cfg.first_run_completed = true;
            let current_valid =
                cfg.dry_run_mode || validate_preliminary_game_directory(&cfg.game_dir).valid;
            if !current_valid {
                cfg.game_dir = layout.default_game_dir().to_string_lossy().to_string();
            }
            if cfg.backend_dir.trim().is_empty() || !Path::new(&cfg.backend_dir).exists() {
                cfg.backend_dir = layout.backend_dir().to_string_lossy().to_string();
            }
            if cfg.backend_binary_path.trim().is_empty()
                || !Path::new(&cfg.backend_binary_path).exists()
            {
                cfg.backend_binary_path = layout
                    .backend_dir()
                    .join("lh-server.exe")
                    .to_string_lossy()
                    .to_string();
            }
            if cfg.catalog_dir.trim().is_empty() || !Path::new(&cfg.catalog_dir).exists() {
                cfg.catalog_dir = layout.default_catalog_dir().to_string_lossy().to_string();
            }
            validate_config(&cfg)?;
            self.config_store.save(&cfg)?;
            (cfg.clone(), current_valid)
        };

        self.emit_log_line(
            sink.as_ref(),
            LogLevel::Info,
            "layout",
            format!("Initialized clean install layout at {trimmed}"),
        )
        .await;

        if !path_valid {
            let is_empty = crate::everything_search::is_game_dir_empty_or_missing(Path::new(
                &updated_cfg.game_dir,
            ));
            let next_state = if is_empty {
                LauncherState::NotInstalled
            } else {
                LauncherState::Corrupted
            };
            let msg = if is_empty {
                "Game not installed yet — ready to download from CDN".to_string()
            } else {
                "Game directory not configured or missing".to_string()
            };
            let payload = {
                let mut sm = self.state_machine.lock().await;
                sm.force_state(next_state, Some(msg))
            };
            sink.emit_state(&payload);
        } else if Self::state_with_game(&updated_cfg) != LauncherState::Ready {
            let payload = self.state_machine.lock().await.force_state(
                LauncherState::UpdateAvailable,
                Some("Game data (catalog) is missing".to_string()),
            );
            sink.emit_state(&payload);
        }

        Ok(InitializeInstallRootResult {
            config: updated_cfg,
            path_valid,
            layout: layout.to_summary(),
        })
    }

    pub fn cancel_path_discovery_sync(&self) -> bool {
        let session_opt = self.active_discovery.lock().ok().and_then(|mut g| g.take());
        if let Some(session) = session_opt {
            session.cancel_and_cleanup();
            true
        } else {
            false
        }
    }

    pub async fn cancel_path_discovery(&self, sink: Arc<dyn EventSink>) {
        if self.cancel_path_discovery_sync() {
            sink.emit_discovery_progress(&DiscoveryProgressPayload {
                stage: DiscoveryStage::Cancelled,
                message: "Auto-discovery cancelled.".to_string(),
                percent: None,
                using_existing_everything: false,
                selected_path: None,
                candidates: Vec::new(),
            });
            self.emit_log_line(
                sink.as_ref(),
                LogLevel::Info,
                "discovery",
                "Path discovery cancelled and cleaned up.",
            )
            .await;
        }
    }

    pub async fn submit_manual_game_path(
        &self,
        raw_path: String,
        sink: Arc<dyn EventSink>,
    ) -> Result<LauncherConfig, LauncherError> {
        // Immediately stop any active background discovery & clean up portable Everything first.
        self.cancel_path_discovery_sync();

        let trimmed = raw_path.trim().trim_matches('"').to_string();
        validate_path_string(&trimmed)?;
        let validation = validate_preliminary_game_directory(&trimmed);
        if !validation.valid {
            return Err(LauncherError::InvalidPath(validation.message));
        }

        let updated = {
            let mut cfg = self.config.lock().await;
            let old_game = cfg.game_dir.clone();
            cfg.game_dir = trimmed.clone();
            Self::rebase_catalog_dir_for_game_change(&mut cfg, &old_game, &trimmed);
            validate_config(&cfg)?;
            self.config_store.save(&cfg)?;
            cfg.clone()
        };
        let _ = self.refresh_accounts_backend_from_config(&updated).await;

        let state_payload = {
            let mut sm = self.state_machine.lock().await;
            sm.force_state(
                Self::state_with_game(&updated),
                Some(format!("Client path verified: {trimmed}")),
            )
        };
        sink.emit_state(&state_payload);
        sink.emit_discovery_progress(&DiscoveryProgressPayload {
            stage: DiscoveryStage::Complete,
            message: format!("Verified client path: {trimmed}"),
            percent: Some(100.0),
            using_existing_everything: false,
            selected_path: Some(trimmed.clone()),
            candidates: Vec::new(),
        });
        self.emit_log_line(
            sink.as_ref(),
            LogLevel::Info,
            "discovery",
            format!("Manual client path applied: {trimmed}"),
        )
        .await;

        Ok(updated)
    }

    /// `allow_download` says the player agreed to download the search tools.
    pub async fn start_auto_path_discovery(&self, sink: Arc<dyn EventSink>, allow_download: bool) {
        // Cancel any prior discovery session cleanly before spawning a new one.
        self.cancel_path_discovery_sync();

        let session = DiscoverySession::default();
        if let Ok(mut guard) = self.active_discovery.lock() {
            *guard = Some(session.clone());
        }

        let runtime = self.clone();
        tokio::spawn(async move {
            runtime
                .run_auto_path_discovery_task(session, sink, allow_download)
                .await;
        });
    }

    async fn run_auto_path_discovery_task(
        &self,
        session: DiscoverySession,
        sink: Arc<dyn EventSink>,
        allow_download: bool,
    ) {
        let cancel = session.cancel.clone();
        let cfg = self.config.lock().await.clone();
        let app_data_dir = self.accounts.lock().await.app_data_dir().to_path_buf();
        let tools_dir = cfg
            .install_root
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|r| InstallLayout::current(r).everything_tools_dir())
            .unwrap_or_else(|| app_data_dir.join("tools").join("everything"));
        let hint_script = PathBuf::from(&cfg.localplay_dir).join("Start-PlaytestW3Sandbox.ps1");
        let hint_set: HashSet<String> = if hint_script.is_file() {
            parse_playtest_w3_hints(&hint_script)
                .into_iter()
                .map(|p| p.to_string_lossy().replace('/', "\\").to_lowercase())
                .collect()
        } else {
            HashSet::new()
        };

        sink.emit_discovery_progress(&DiscoveryProgressPayload {
            stage: DiscoveryStage::CheckingExistingEverything,
            message: "Checking for running Everything instance...".to_string(),
            percent: Some(12.0),
            using_existing_everything: false,
            selected_path: None,
            candidates: Vec::new(),
        });

        let mut found_paths: Vec<PathBuf> = Vec::new();
        let mut spawned_portable = false;

        let existing = detect_running_everything();
        let using_existing = existing.is_some();
        let needed: &[&SearchTool] = if using_existing {
            &[&ES_TOOL]
        } else {
            &[&ES_TOOL, &EVERYTHING_TOOL]
        };
        // Without its tools the search still scans the drives below.
        let mut tool_problem = None;
        for tool in needed {
            if unpack_saved_tool(tool, &tools_dir).is_some() {
                continue;
            }
            if !allow_download {
                tool_problem = Some(DiscoveryStage::NeedsTool);
                break;
            }
            sink.emit_discovery_progress(&DiscoveryProgressPayload {
                stage: DiscoveryStage::DownloadingEverything,
                message: format!("Downloading {}...", tool.binary),
                percent: Some(28.0),
                using_existing_everything: using_existing,
                selected_path: None,
                candidates: Vec::new(),
            });
            let ready = download_tool(&self.http_client, tool, &tools_dir, &cancel)
                .await
                .and_then(|()| {
                    unpack_saved_tool(tool, &tools_dir).ok_or_else(|| {
                        LauncherError::ProcessFailed(format!("Could not unpack {}", tool.binary))
                    })
                });
            if cancel.load(Ordering::SeqCst) {
                return;
            }
            if let Err(error) = ready {
                self.emit_log_line(
                    sink.as_ref(),
                    LogLevel::Warn,
                    "discovery",
                    format!("Search tool not available: {error}"),
                )
                .await;
                tool_problem = Some(DiscoveryStage::ToolFailed);
                break;
            }
        }

        let es = tools_dir.join(ES_TOOL.binary);
        if tool_problem.is_some() || cancel.load(Ordering::SeqCst) {
            // Nothing to query with.
        } else if let Some(existing) = existing {
            self.emit_log_line(
                sink.as_ref(),
                LogLevel::Info,
                "discovery",
                format!(
                    "Reusing system Everything instance ({:?}) — avoiding double indexing.",
                    existing.instance_name
                ),
            )
            .await;
            sink.emit_discovery_progress(&DiscoveryProgressPayload {
                stage: DiscoveryStage::Querying,
                message: "Querying OverField file signatures via system Everything...".to_string(),
                percent: Some(60.0),
                using_existing_everything: true,
                selected_path: None,
                candidates: Vec::new(),
            });
            found_paths =
                run_signature_queries(&es, existing.instance_name.as_deref(), &cancel).await;
        } else if let Ok(ini) = ensure_custom_everything_ini(&tools_dir) {
            let ev = tools_dir.join(EVERYTHING_TOOL.binary);
            if let Ok(pid) = launch_portable_everything(&ev, &ini) {
                spawned_portable = true;
                if let Ok(mut g) = session.portable_exe_path.lock() {
                    *g = Some(ev.clone());
                }
                if let Ok(mut g) = session.portable_pid.lock() {
                    *g = Some(pid);
                }
                sink.emit_discovery_progress(&DiscoveryProgressPayload {
                    stage: DiscoveryStage::Indexing,
                    message: "Indexing drives with Everything Portable...".to_string(),
                    percent: Some(50.0),
                    using_existing_everything: false,
                    selected_path: None,
                    candidates: Vec::new(),
                });
                let ready =
                    wait_for_portable_everything_ready(&es, &cancel, Duration::from_secs(12)).await;
                if ready && !cancel.load(Ordering::SeqCst) {
                    sink.emit_discovery_progress(&DiscoveryProgressPayload {
                        stage: DiscoveryStage::Querying,
                        message: "Searching for OverField signature files...".to_string(),
                        percent: Some(72.0),
                        using_existing_everything: false,
                        selected_path: None,
                        candidates: Vec::new(),
                    });
                    found_paths =
                        run_signature_queries(&es, Some(PORTABLE_INSTANCE_NAME), &cancel).await;
                }
            }
        }

        // Always stop portable Everything right after querying (never touch system Everything).
        if spawned_portable {
            let exe_opt = session
                .portable_exe_path
                .lock()
                .ok()
                .and_then(|mut g| g.take());
            let pid_opt = session.portable_pid.lock().ok().and_then(|mut g| g.take());
            stop_portable_everything(exe_opt.as_deref(), pid_opt);
        }

        if cancel.load(Ordering::SeqCst) {
            return;
        }

        // Offline/empty fallback: cancellable bounded drive scan.
        if found_paths.is_empty() {
            sink.emit_discovery_progress(&DiscoveryProgressPayload {
                stage: DiscoveryStage::ScanningFallback,
                message: "Scanning fixed drives for OverField client...".to_string(),
                percent: Some(78.0),
                using_existing_everything: using_existing,
                selected_path: None,
                candidates: Vec::new(),
            });
            let scan_roots = enumerate_fixed_drives();
            let cancel_for_scan = cancel.clone();
            let hint_opt = hint_script.is_file().then_some(hint_script.clone());
            let fallback_paths = tokio::task::spawn_blocking(move || {
                let mut ordered_roots: Vec<PathBuf> = Vec::new();
                if let Some(script) = hint_opt.as_deref() {
                    for h in parse_playtest_w3_hints(script) {
                        ordered_roots.push(h);
                    }
                }
                for root in &scan_roots {
                    let stage = root.join("OverField-Native-Stage");
                    if stage.is_dir() {
                        ordered_roots.push(stage);
                    }
                }
                ordered_roots.extend(scan_roots);
                let mut visited = HashSet::new();
                let mut discovered = Vec::new();
                for root in ordered_roots {
                    if cancel_for_scan.load(Ordering::SeqCst) {
                        break;
                    }
                    if root.is_dir() {
                        scan_client_dirs_bounded_cancellable(
                            &root,
                            0,
                            4,
                            &cancel_for_scan,
                            &mut visited,
                            &mut discovered,
                        );
                    }
                }
                discovered
            })
            .await
            .unwrap_or_default();
            found_paths = fallback_paths;
        }

        if cancel.load(Ordering::SeqCst) {
            return;
        }

        sink.emit_discovery_progress(&DiscoveryProgressPayload {
            stage: DiscoveryStage::Verifying,
            message: "Verifying discovered client candidates...".to_string(),
            percent: Some(90.0),
            using_existing_everything: using_existing,
            selected_path: None,
            candidates: Vec::new(),
        });

        let candidates = score_preliminary_candidates(found_paths, &hint_set);

        if cancel.load(Ordering::SeqCst) {
            return;
        }

        // Clear active session marker before publishing final result.
        if let Ok(mut guard) = self.active_discovery.lock() {
            if let Some(curr) = guard.as_ref() {
                if Arc::ptr_eq(&curr.cancel, &session.cancel) {
                    *guard = None;
                }
            }
        }

        if candidates.is_empty() {
            let state_payload = {
                let mut sm = self.state_machine.lock().await;
                sm.force_state(
                    LauncherState::Corrupted,
                    Some("No valid OverField client found".to_string()),
                )
            };
            sink.emit_state(&state_payload);
            sink.emit_discovery_progress(&DiscoveryProgressPayload {
                stage: tool_problem.unwrap_or(DiscoveryStage::NotFound),
                message:
                    "Could not find an OverField client automatically. Paste the folder path above."
                        .to_string(),
                percent: Some(0.0),
                using_existing_everything: using_existing,
                selected_path: None,
                candidates: Vec::new(),
            });
            return;
        }

        if candidates.len() == 1 || candidates[0].score > candidates[1].score {
            let winner = candidates[0].path.clone();
            let updated = {
                let mut cfg_guard = self.config.lock().await;
                let old_game = cfg_guard.game_dir.clone();
                cfg_guard.game_dir = winner.clone();
                Self::rebase_catalog_dir_for_game_change(&mut cfg_guard, &old_game, &winner);
                let _ = self.config_store.save(&cfg_guard);
                cfg_guard.clone()
            };
            let _ = self.refresh_accounts_backend_from_config(&updated).await;
            let state_payload = {
                let mut sm = self.state_machine.lock().await;
                sm.force_state(
                    Self::state_with_game(&updated),
                    Some(format!("Auto-discovered client: {winner}")),
                )
            };
            sink.emit_state(&state_payload);
            sink.emit_discovery_progress(&DiscoveryProgressPayload {
                stage: DiscoveryStage::Complete,
                message: format!("Found OverField client: {winner}"),
                percent: Some(100.0),
                using_existing_everything: using_existing,
                selected_path: Some(winner.clone()),
                candidates,
            });
            self.emit_log_line(
                sink.as_ref(),
                LogLevel::Info,
                "discovery",
                format!("Auto-discovery complete: {winner}"),
            )
            .await;
            return;
        }

        sink.emit_discovery_progress(&DiscoveryProgressPayload {
            stage: DiscoveryStage::NeedsSelection,
            message: "Multiple OverField clients found. Please pick one below.".to_string(),
            percent: Some(95.0),
            using_existing_everything: using_existing,
            selected_path: None,
            candidates,
        });
    }

    pub fn detect_game_executable(dir: &Path) -> Option<PathBuf> {
        for candidate in [
            "launcher.exe",
            "OverField.exe",
            "OverFieldClient.exe",
            "OverField Workbench.exe",
            "OpenField.exe",
        ] {
            let p = dir.join(candidate);
            if p.is_file() {
                return Some(p);
            }
        }
        None
    }
}

pub(crate) fn is_directory_writable(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let probe = dir.join(format!(".of_write_probe_{}.tmp", Uuid::new_v4().simple()));
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(file) => {
            drop(file);
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn catalog_manifest_path(cfg: &LauncherConfig) -> PathBuf {
    Path::new(&cfg.catalog_dir).join("derived_manifest.sha256.json")
}

pub fn validate_game_directory(raw_path: &str) -> GameImportValidation {
    let trimmed = raw_path.trim();
    let path = Path::new(trimmed);
    if trimmed.is_empty() || !path.is_dir() {
        return GameImportValidation {
            valid: false,
            path: raw_path.to_string(),
            detected_executable: None,
            missing_items: vec!["Directory does not exist".to_string()],
            message: "Selected game directory does not exist".to_string(),
        };
    }

    if is_hard_blocklisted_path(path) {
        return GameImportValidation {
            valid: false,
            path: raw_path.to_string(),
            detected_executable: None,
            missing_items: vec!["Blocked path (Hard Blocklist)".to_string()],
            message: "Path is inside a protected/blocklisted directory".to_string(),
        };
    }

    let mut missing = Vec::new();
    let launcher_exe = path.join("launcher.exe");
    if !launcher_exe.is_file() {
        missing.push("launcher.exe".to_string());
    }
    if !path.join("launcher_Data").is_dir() {
        missing.push("launcher_Data".to_string());
    }
    if !path.join("GameAssembly.dll").is_file() {
        missing.push("GameAssembly.dll".to_string());
    }
    let plugins_dir = path.join("launcher_Data").join("Plugins").join("x86_64");
    if !plugins_dir.is_dir() {
        missing.push(r"launcher_Data\Plugins\x86_64".to_string());
    } else if !is_directory_writable(&plugins_dir) {
        missing.push(r"launcher_Data\Plugins\x86_64 (not writable)".to_string());
    }

    let valid = missing.is_empty();
    let detected_executable = launcher_exe
        .is_file()
        .then(|| launcher_exe.to_string_lossy().to_string());
    let message = if valid {
        "Verified OverField client directory".to_string()
    } else {
        format!("Missing/invalid items: {}", missing.join(", "))
    };

    GameImportValidation {
        valid,
        path: raw_path.to_string(),
        detected_executable,
        missing_items: missing,
        message,
    }
}

fn is_valid_repair_client_dir(dir: &Path) -> bool {
    if is_hard_blocklisted_path(dir) {
        return false;
    }
    if !dir.join("launcher.exe").is_file()
        || !dir.join("launcher_Data").is_dir()
        || !dir.join("GameAssembly.dll").is_file()
    {
        return false;
    }
    let plugins_dir = dir.join("launcher_Data").join("Plugins").join("x86_64");
    is_directory_writable(&plugins_dir)
}

fn is_skipped_scan_dir(name: &str) -> bool {
    matches!(
        name.to_lowercase().as_str(),
        "windows"
            | "$recycle.bin"
            | "node_modules"
            | "target"
            | "system volume information"
            | "programdata"
            | ".git"
            | "perflogs"
            | "recovery"
            | "msocache"
    )
}

pub(crate) fn is_native_stage_client_path(path: &Path) -> bool {
    let norm = path.to_string_lossy().replace('/', "\\").to_lowercase();
    norm.contains("\\overfield-native-stage\\") && norm.ends_with("\\client")
}

pub(crate) fn extract_native_stage_stamp(path: &Path) -> Option<u64> {
    for comp in path.components() {
        let s = comp.as_os_str().to_string_lossy();
        if let Some(rest) = s.strip_prefix("native-") {
            let parts: Vec<&str> = rest.split('-').collect();
            if parts.len() >= 2
                && parts[0].len() == 8
                && parts[1].len() == 6
                && parts[0].chars().all(|c| c.is_ascii_digit())
                && parts[1].chars().all(|c| c.is_ascii_digit())
            {
                let combined = format!("{}{}", parts[0], parts[1]);
                if let Ok(val) = combined.parse::<u64>() {
                    return Some(val);
                }
            }
        }
    }
    None
}

fn extract_quoted_ps_assignment(line: &str, var_name: &str) -> Option<String> {
    let idx = line.find(var_name)?;
    let after = &line[idx + var_name.len()..];
    let eq_idx = after.find('=')?;
    let val_part = after[eq_idx + 1..].trim_start();
    let quote = val_part.chars().next()?;
    if quote != '\'' && quote != '"' {
        return None;
    }
    let inner = &val_part[1..];
    let end_quote = inner.find(quote)?;
    let raw = inner[..end_quote].trim();
    if raw.is_empty() {
        None
    } else {
        Some(raw.to_string())
    }
}

pub fn parse_playtest_w3_hints(script_path: &Path) -> Vec<PathBuf> {
    let Ok(content) = fs::read_to_string(script_path) else {
        return Vec::new();
    };
    let mut hints = Vec::new();
    for line in content.lines() {
        for var in ["$ReuseClientStage", "$ClientStageRoot"] {
            if let Some(raw) = extract_quoted_ps_assignment(line, var) {
                let p = PathBuf::from(raw);
                if !is_hard_blocklisted_path(&p) {
                    hints.push(p);
                }
            }
        }
    }
    hints
}

#[cfg(target_os = "windows")]
pub fn enumerate_fixed_drives() -> Vec<PathBuf> {
    const DRIVE_FIXED: u32 = 3;
    extern "system" {
        fn GetDriveTypeW(lp_root_path_name: *const u16) -> u32;
    }
    let mut drives = Vec::new();
    for letter in b'C'..=b'Z' {
        let root_str = format!("{}:\\", letter as char);
        let wide: Vec<u16> = root_str.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: `wide` is NUL-terminated UTF-16 valid for the duration of the call.
        let drive_type = unsafe { GetDriveTypeW(wide.as_ptr()) };
        if drive_type == DRIVE_FIXED {
            let p = PathBuf::from(root_str);
            if p.is_dir() {
                drives.push(p);
            }
        }
    }
    drives
}

#[cfg(not(target_os = "windows"))]
pub fn enumerate_fixed_drives() -> Vec<PathBuf> {
    Vec::new()
}

fn scan_client_dirs_bounded_cancellable(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    cancel: &AtomicBool,
    visited: &mut HashSet<String>,
    found: &mut Vec<PathBuf>,
) {
    if cancel.load(Ordering::SeqCst) {
        return;
    }
    if is_hard_blocklisted_path(dir) {
        return;
    }
    if let Some(name) = dir.file_name().and_then(|s| s.to_str()) {
        if depth > 0 && is_skipped_scan_dir(name) {
            return;
        }
    }

    let norm_key = dir.to_string_lossy().replace('/', "\\").to_lowercase();
    if !visited.insert(norm_key) {
        return;
    }

    if crate::everything_search::is_preliminary_overfield_client_dir(dir) {
        found.push(dir.to_path_buf());
        return;
    }

    if depth >= max_depth {
        return;
    }

    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if cancel.load(Ordering::SeqCst) {
            return;
        }
        let child = entry.path();
        if !child.is_dir() {
            continue;
        }
        if let Ok(meta) = fs::symlink_metadata(&child) {
            if meta.file_type().is_symlink() {
                continue;
            }
        }
        scan_client_dirs_bounded_cancellable(&child, depth + 1, max_depth, cancel, visited, found);
    }
}

fn scan_client_dirs_bounded(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    visited: &mut HashSet<String>,
    found: &mut Vec<PathBuf>,
) {
    if is_hard_blocklisted_path(dir) {
        return;
    }
    if let Some(name) = dir.file_name().and_then(|s| s.to_str()) {
        if depth > 0 && is_skipped_scan_dir(name) {
            return;
        }
    }

    let norm_key = dir.to_string_lossy().replace('/', "\\").to_lowercase();
    if !visited.insert(norm_key) {
        return;
    }

    if is_valid_repair_client_dir(dir) {
        found.push(dir.to_path_buf());
        return;
    }

    if depth >= max_depth {
        return;
    }

    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let child = entry.path();
        if !child.is_dir() {
            continue;
        }
        // Avoid following NTFS junctions/reparse points into loops.
        if let Ok(meta) = fs::symlink_metadata(&child) {
            if meta.file_type().is_symlink() {
                continue;
            }
        }
        scan_client_dirs_bounded(&child, depth + 1, max_depth, visited, found);
    }
}

pub fn discover_client_candidates(
    scan_roots: &[PathBuf],
    hint_script: Option<&Path>,
    max_depth: usize,
) -> Vec<ClientCandidate> {
    let mut hint_set: HashSet<String> = HashSet::new();
    let mut ordered_roots: Vec<PathBuf> = Vec::new();

    if let Some(script) = hint_script {
        for hint in parse_playtest_w3_hints(script) {
            let norm = hint.to_string_lossy().replace('/', "\\").to_lowercase();
            hint_set.insert(norm);
            if let Some(stage_parent) = hint.parent().and_then(|p| p.parent()) {
                if stage_parent
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case("OverField-Native-Stage"))
                    && stage_parent.is_dir()
                {
                    ordered_roots.push(stage_parent.to_path_buf());
                }
            }
            ordered_roots.push(hint);
        }
    }

    // Add OverField-Native-Stage roots across fixed drives ahead of full bounded scan.
    for root in scan_roots {
        let stage_dir = root.join("OverField-Native-Stage");
        if stage_dir.is_dir() {
            ordered_roots.push(stage_dir);
        }
    }
    ordered_roots.extend(scan_roots.iter().cloned());

    let mut visited = HashSet::new();
    let mut discovered_paths = Vec::new();
    for root in ordered_roots {
        if root.is_dir() {
            scan_client_dirs_bounded(&root, 0, max_depth, &mut visited, &mut discovered_paths);
        }
    }

    let mut unique_map: HashMap<String, PathBuf> = HashMap::new();
    for p in discovered_paths {
        let key = p.to_string_lossy().replace('/', "\\").to_lowercase();
        unique_map.entry(key).or_insert(p);
    }

    let mut stage_ranks: Vec<(String, u64, u64)> = Vec::new();
    for (key, path) in &unique_map {
        if is_native_stage_client_path(path) {
            let mtime = fs::metadata(path.join("launcher.exe"))
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs());
            let stamp = extract_native_stage_stamp(path).unwrap_or(0);
            stage_ranks.push((key.clone(), stamp, mtime));
        }
    }
    let best_stage_rank = stage_ranks
        .iter()
        .map(|(_, stamp, mtime)| (*stamp, *mtime))
        .max();

    let mut candidates: Vec<ClientCandidate> = unique_map
        .into_iter()
        .map(|(key, path)| {
            let is_native = is_native_stage_client_path(&path);
            let from_hint = hint_set.contains(&key);
            let mtime_sys = fs::metadata(path.join("launcher.exe"))
                .and_then(|m| m.modified())
                .unwrap_or_else(|_| std::time::SystemTime::now());
            let modified_epoch_secs = mtime_sys
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let modified_at = chrono::DateTime::<Utc>::from(mtime_sys).to_rfc3339();
            let stamp = extract_native_stage_stamp(&path).unwrap_or(0);

            let mut score: i64 = 100;
            let mut tags = Vec::new();
            if is_native {
                score += 10_000;
                tags.push("OverField-Native-Stage");
                if best_stage_rank == Some((stamp, modified_epoch_secs)) {
                    score += 500;
                    tags.push("Latest Stage");
                }
            }
            if from_hint {
                score += 200;
                tags.push("PlaytestW3 Hint");
            }
            if tags.is_empty() {
                tags.push("Valid Client");
            }

            ClientCandidate {
                path: path.to_string_lossy().to_string(),
                score,
                from_hint,
                is_native_stage_client: is_native,
                modified_epoch_secs,
                modified_at,
                reason: tags.join(" · "),
            }
        })
        .collect();

    candidates.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| b.modified_epoch_secs.cmp(&a.modified_epoch_secs))
            .then_with(|| a.path.cmp(&b.path))
    });
    candidates
}

pub fn resolve_smart_repair(
    current_game_dir: &str,
    scan_roots: &[PathBuf],
    hint_script: Option<&Path>,
    max_depth: usize,
) -> SmartRepairReport {
    let trimmed = current_game_dir.trim();
    if !trimmed.is_empty() && is_valid_repair_client_dir(Path::new(trimmed)) {
        return SmartRepairReport {
            outcome: SmartRepairOutcome::AlreadyValid,
            selected_path: Some(trimmed.to_string()),
            candidates: Vec::new(),
            message: format!("Current client directory is valid: {trimmed}"),
        };
    }

    let candidates = discover_client_candidates(scan_roots, hint_script, max_depth);
    if candidates.is_empty() {
        return SmartRepairReport {
            outcome: SmartRepairOutcome::NotFound,
            selected_path: None,
            candidates,
            message: "No valid OverField client (launcher.exe + GameAssembly.dll + writable Plugins\\x86_64) found on fixed drives.".to_string(),
        };
    }

    if candidates.len() == 1 || candidates[0].score > candidates[1].score {
        let best = candidates[0].path.clone();
        return SmartRepairReport {
            outcome: SmartRepairOutcome::AutoSelected,
            selected_path: Some(best.clone()),
            candidates,
            message: format!("Smart Repair auto-selected client: {best}"),
        };
    }

    SmartRepairReport {
        outcome: SmartRepairOutcome::NeedsSelection,
        selected_path: None,
        candidates,
        message: "Multiple valid OverField clients found; please select one to apply.".to_string(),
    }
}

/// A name every OverField server contains: the launcher calls it to create new saves.
const BACKEND_MARK: &[u8] = b"init-account-slot";
const MAX_BACKEND_BYTES: u64 = 512 * 1024 * 1024;

fn contains_mark(bytes: &[u8]) -> bool {
    bytes.windows(BACKEND_MARK.len()).any(|w| w == BACKEND_MARK)
}

/// Describes a server program picked by hand, and refuses files that cannot be one.
pub fn inspect_backend(path: &Path) -> Result<BackendBinaryInfo, LauncherError> {
    validate_path_string(&path.to_string_lossy())?;
    let is_exe = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
    let small = fs::metadata(path)?.len() <= MAX_BACKEND_BYTES;
    if path.is_absolute() && path.is_file() && is_exe && small {
        let bytes = fs::read(path)?;
        if bytes.starts_with(b"MZ") && contains_mark(&bytes) {
            return describe_backend(path, false);
        }
    }
    Err(LauncherError::Other(format!(
        "Not an OverField backend file: {}",
        path.display()
    )))
}

fn describe_backend(path: &Path, is_selected: bool) -> Result<BackendBinaryInfo, LauncherError> {
    let meta = fs::metadata(path)?;
    let sha256_full = compute_sha256(path)?;
    Ok(BackendBinaryInfo {
        name: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        path: path.to_string_lossy().into_owned(),
        sha256_short: sha256_full.chars().take(12).collect(),
        sha256_full,
        size_bytes: meta.len(),
        modified_at: meta
            .modified()
            .map_or_else(|_| Utc::now(), chrono::DateTime::<Utc>::from)
            .to_rfc3339(),
        is_selected,
    })
}

pub fn scan_backend_binaries(
    backend_dir: &str,
    selected_path: &str,
) -> Result<Vec<BackendBinaryInfo>, LauncherError> {
    let dir = Path::new(backend_dir);
    let mut binaries = Vec::new();

    if dir.is_dir() {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let lower = name.to_lowercase();
            if !lower.starts_with("lh-server") || !lower.ends_with(".exe") {
                continue;
            }
            let is_selected = path.to_string_lossy().eq_ignore_ascii_case(selected_path);
            binaries.push(describe_backend(&path, is_selected)?);
        }
    }

    // A file picked from another folder.
    let selected = Path::new(selected_path);
    if selected.is_file() && !binaries.iter().any(|b| b.is_selected) {
        binaries.insert(0, describe_backend(selected, true)?);
    }

    if binaries.is_empty() {
        binaries.push(BackendBinaryInfo {
            name: "lh-server.exe (configured)".to_string(),
            path: selected_path.to_string(),
            sha256_short: "not-found".to_string(),
            sha256_full: "not-found".to_string(),
            size_bytes: 0,
            modified_at: Utc::now().to_rfc3339(),
            is_selected: true,
        });
    }

    Ok(binaries)
}

pub fn compute_sha256(path: &Path) -> Result<String, LauncherError> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0_u8; 8192];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

pub fn read_sdk_log_tail(log_path: &Path, max_lines: usize) -> Vec<String> {
    let Ok(file) = File::open(log_path) else {
        return Vec::new();
    };
    let reader = BufReader::new(file);
    let lines: Vec<String> = reader.lines().map_while(Result::ok).collect();
    let start = lines.len().saturating_sub(max_lines);
    lines.into_iter().skip(start).collect()
}

pub fn open_folder_in_explorer(path: &Path) -> Result<(), LauncherError> {
    if !path.exists() {
        fs::create_dir_all(path)?;
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(path)
            .spawn()
            .map_err(|e| LauncherError::ProcessFailed(format!("Failed to open Explorer: {e}")))?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = path;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::{CreateProfileRequest, CreateSaveMode, ProfileBackendConfig, SaveStatus};
    use crate::state::LauncherStateMachine;
    use tempfile::TempDir;

    const CANONICAL_DB_PIN: &str =
        "401bdaedd6f2679983e65473ae88bc199408ffc72f3ae1cc94ce92551008a4cb";

    struct RecordingSink {
        states: Mutex<Vec<LauncherState>>,
    }

    impl RecordingSink {
        fn new() -> Self {
            Self {
                states: Mutex::new(Vec::new()),
            }
        }
    }

    impl EventSink for RecordingSink {
        fn emit_state(&self, payload: &StateChangedPayload) {
            if let Ok(mut guard) = self.states.try_lock() {
                guard.push(payload.state);
            }
        }
        fn emit_progress(&self, _payload: &ProgressPayload) {}
        fn emit_log(&self, _payload: &LogLinePayload) {}
    }

    fn alloc_free_port() -> u16 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
        listener.local_addr().unwrap().port()
    }

    #[tokio::test]
    async fn dry_run_play_lifecycle_forwards_launch_auth_context_and_stops_cleanly() {
        let dir = TempDir::new().expect("tempdir");
        let cfg_store = ConfigStore::new(dir.path());
        let mut cfg = cfg_store.load_or_init().expect("init config");
        cfg.dry_run_mode = true;
        cfg.active_profile_id = Some("aiorilaa".into());
        cfg.auto_login = false;
        cfg_store.save(&cfg).expect("save config");

        let repo = JsonAccountRepository::open_with_fixtures(dir.path()).expect("open accounts");
        let runtime = LauncherRuntime::new(
            LauncherStateMachine::new(LauncherState::Ready),
            cfg_store,
            cfg,
            repo,
        );
        let sink = Arc::new(RecordingSink::new());

        let auth_ctx = runtime
            .run_play_lifecycle(sink.clone(), 0)
            .await
            .expect("dry-run play lifecycle");
        assert_eq!(auth_ctx.profile_id, "aiorilaa");
        assert_eq!(auth_ctx.display_name, "Aiorilaa");
        assert!(!auth_ctx.auto_login);

        let status = runtime.backend_status().await;
        assert!(status.running);
        assert_eq!(status.last_launch_context, Some(auth_ctx));

        runtime
            .stop_game_session(sink.clone())
            .await
            .expect("stop game session");

        sleep(Duration::from_millis(60)).await;
        let final_state = runtime.state_machine.lock().await.current();
        assert_eq!(final_state, LauncherState::Ready);
        assert!(!runtime.backend_status().await.running);
    }

    #[tokio::test]
    async fn closing_the_launcher_waits_until_the_game_session_has_ended() {
        let dir = TempDir::new().expect("tempdir");
        let cfg_store = ConfigStore::new(dir.path());
        let mut cfg = cfg_store.load_or_init().expect("init config");
        cfg.dry_run_mode = true;
        cfg.active_profile_id = Some("aiorilaa".into());
        cfg_store.save(&cfg).expect("save config");
        let repo = JsonAccountRepository::open_with_fixtures(dir.path()).expect("open accounts");
        let runtime = LauncherRuntime::new(
            LauncherStateMachine::new(LauncherState::Ready),
            cfg_store,
            cfg,
            repo,
        );
        let sink = Arc::new(RecordingSink::new());
        let limit = Duration::from_secs(10);
        assert_eq!(runtime.try_game_session_active(), Some(false));
        runtime
            .stop_game_and_wait(sink.clone(), limit)
            .await
            .expect("nothing to stop");

        // Asked while the game is still starting.
        let (starter, start_sink) = (runtime.clone(), sink.clone());
        let start = tokio::spawn(async move { starter.run_play_lifecycle(start_sink, 40).await });
        while !runtime.game_session_active().await {
            sleep(Duration::from_millis(5)).await;
        }
        runtime
            .stop_game_and_wait(sink.clone(), limit)
            .await
            .expect("stop and wait");
        start.await.expect("join").expect("started");
        assert!(!runtime.game_session_active().await);
        assert!(!runtime.is_managed_session_running().await);

        // A session that never ends is reported instead of closing anyway.
        runtime
            .state_machine
            .lock()
            .await
            .force_state(LauncherState::Playing, None);
        let err = runtime
            .stop_game_and_wait(sink, Duration::from_millis(250))
            .await
            .expect_err("still running");
        assert!(err.to_string().contains("took too long"));
    }

    #[tokio::test]
    async fn w47_real_sqlite_accounts_and_live_backend_auto_vs_manual_lifecycle() {
        let defaults = LauncherConfig::default();
        if !Path::new(&defaults.backend_binary_path).is_file()
            || !Path::new(&defaults.catalog_dir).is_dir()
            || !Path::new(&defaults.game_dir).join("launcher.exe").is_file()
        {
            return;
        }

        let dir = TempDir::new().expect("tempdir");
        let temp_saves_root = dir.path().join("save_profiles_v3");
        fs::create_dir_all(&temp_saves_root).expect("create temp saves_root");

        let localplay_dir = PathBuf::from(&defaults.localplay_dir);
        let canonical_db = localplay_dir
            .join("save_profiles_v3")
            .join("AnhDat_Canonical")
            .join("state_v3.sqlite3");
        assert_eq!(
            compute_sha256(&canonical_db).expect("canonical sha"),
            CANONICAL_DB_PIN
        );

        let mut backend_cfg = ProfileBackendConfig::from_launcher_config(&defaults);
        backend_cfg.saves_root = temp_saves_root.clone();
        assert!(backend_cfg.real_sqlite_enabled);

        let mut repo = JsonAccountRepository::open_with_backend(dir.path(), backend_cfg)
            .expect("open real repo");
        assert!(
            repo.get_profile("anhdat-canonical")
                .expect("canonical exists")
                .is_protected
        );

        // 1. Create a Login Identity Slot (blank Day-0 account slot via lh-server init-account-slot)
        let fresh = repo
            .create_profile(CreateProfileRequest {
                display_name: "W47FreshExplorer".into(),
                avatar_id: "avatar-03".into(),
                save_mode: CreateSaveMode::NewSave,
            })
            .expect("create Login Identity Slot");
        assert_eq!(fresh.save_status, SaveStatus::Healthy);
        assert_eq!(fresh.schema_version, Some(3));
        assert!(fresh
            .sdk_uid
            .as_deref()
            .is_some_and(|s| s.starts_with("local-")));
        assert!(fs::metadata(&fresh.save_path).expect("db exists").len() > 0);

        // 2. Clone from AnhDat_Canonical without mutating canonical DB!
        let cloned = repo
            .create_profile(CreateProfileRequest {
                display_name: "W47CanonicalClone".into(),
                avatar_id: "avatar-04".into(),
                save_mode: CreateSaveMode::CloneSave {
                    source_profile_id: "anhdat-canonical".into(),
                },
            })
            .expect("clone canonical");
        assert_eq!(cloned.save_status, SaveStatus::Healthy);
        assert_eq!(
            compute_sha256(&canonical_db).expect("canonical unchanged"),
            CANONICAL_DB_PIN
        );

        // 3. Rename, Backup, Restore on mutable real SQLite profile
        let renamed = repo
            .rename_profile(&cloned.id, "W47RenamedClone")
            .expect("rename mutable SQLite profile");
        assert_eq!(renamed.display_name, "W47RenamedClone");
        let bak = repo
            .backup_profile_save(&cloned.id)
            .expect("backup mutable SQLite profile");
        let _ = repo
            .restore_backup(&cloned.id, &bak.id)
            .expect("restore mutable SQLite profile");

        // 4. Spin up real backend + broker + dispatch on the blank Login Identity Slot (`fresh`)
        //    with auto_login = true, then false (verifying zero `no such table: accounts` errors!)
        for auto_login in [true, false] {
            let mut cfg = defaults.clone();
            cfg.dry_run_mode = false;
            cfg.auto_login = auto_login;
            cfg.active_profile_id = Some(fresh.id.clone());
            cfg.tcp_port = alloc_free_port();
            cfg.http_port = alloc_free_port();
            cfg.broker_port = alloc_free_port();

            let cfg_store = ConfigStore::new(dir.path());
            cfg_store.save(&cfg).expect("save live cfg");
            let test_repo = JsonAccountRepository::open(dir.path()).expect("reopen profiles json");
            let runtime = LauncherRuntime::new(
                LauncherStateMachine::new(LauncherState::Ready),
                cfg_store,
                cfg.clone(),
                test_repo,
            );
            let sink = Arc::new(RecordingSink::new());

            let status = runtime
                .start_backend_manual(sink.clone())
                .await
                .expect("start real backend stack");
            assert!(status.running);
            assert!(status.pid.is_some());

            let (token, run_dir) = {
                let ch = runtime.children.lock().await;
                (
                    ch.broker_session_token.clone().expect("session token"),
                    ch.active_run_dir.clone().expect("run dir"),
                )
            };

            let (st_health, _) = http_loopback_request(
                cfg.broker_port,
                "GET",
                "/health",
                None,
                Duration::from_secs(3),
            )
            .await
            .expect("broker health");
            assert_eq!(st_health, 200);

            // Unauthenticated /login must be rejected
            let (st_unauth, _) = http_loopback_request(
                cfg.broker_port,
                "GET",
                "/login",
                None,
                Duration::from_secs(3),
            )
            .await
            .expect("unauth login");
            assert_eq!(st_unauth, 403);

            // Authenticated /login behaves according to auto_login
            let (st_login, body_login) = http_loopback_request(
                cfg.broker_port,
                "GET",
                "/login",
                Some(&token),
                Duration::from_secs(3),
            )
            .await
            .expect("auth login");
            if auto_login {
                assert_eq!(st_login, 200);
                assert!(body_login.contains(fresh.sdk_uid.as_deref().unwrap()));
            } else {
                assert_eq!(st_login, 409);
                assert!(body_login.contains("manual_login_required"));
                let (st_man, body_man) = http_loopback_request(
                    cfg.broker_port,
                    "GET",
                    "/login?manual=1",
                    Some(&token),
                    Duration::from_secs(3),
                )
                .await
                .expect("manual login confirmed");
                assert_eq!(st_man, 200);
                assert!(body_man.contains(fresh.sdk_uid.as_deref().unwrap()));
            }

            let stopped = runtime
                .stop_backend_manual(sink.clone())
                .await
                .expect("stop real backend stack");
            assert!(!stopped.running);
            assert!(stopped.pid.is_none());

            let recent = runtime.state_machine.lock().await.recent_logs();
            assert!(recent
                .iter()
                .any(|l| l.source == "lh-server" || l.source == "broker"));
            let _ = fs::remove_dir_all(&run_dir);
        }

        repo.delete_profile(&cloned.id)
            .expect("delete mutable profile");
        assert_eq!(
            compute_sha256(&canonical_db).expect("canonical post-test"),
            CANONICAL_DB_PIN
        );
    }

    /// Two Launchers on one PC that want the same ports, with the real server and a stand-in game.
    /// Needs `LH_TEST_BACKEND` (lh-server.exe), `LH_TEST_LOCALPLAY`, `LH_TEST_CATALOG` and
    /// `LH_TEST_GAME_EXE`, a program that writes the broker port, the dispatch address and the
    /// session it was given to `told.txt`, one per line, and stays open.
    #[tokio::test]
    #[ignore = "needs the real server; see the comment"]
    async fn a_second_session_moves_to_free_ports_and_the_game_follows() {
        let var = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
        let wanted = [alloc_free_port(), alloc_free_port(), alloc_free_port()];
        let open = |name: &'static str| {
            let dir = TempDir::new().expect("tempdir");
            let game = dir.path().join("Client");
            make_fake_client(&game);
            fs::copy(var("LH_TEST_GAME_EXE"), game.join("launcher.exe")).expect("stand-in game");
            let mut cfg = LauncherConfig {
                dry_run_mode: false,
                auto_login: true,
                backend_binary_path: var("LH_TEST_BACKEND"),
                localplay_dir: var("LH_TEST_LOCALPLAY"),
                catalog_dir: var("LH_TEST_CATALOG"),
                game_dir: game.to_string_lossy().to_string(),
                tcp_port: wanted[0],
                http_port: wanted[1],
                broker_port: wanted[2],
                ..LauncherConfig::default()
            };
            let mut saves = ProfileBackendConfig::from_launcher_config(&cfg);
            saves.saves_root = dir.path().join("Saves");
            fs::create_dir_all(&saves.saves_root).expect("saves");
            let mut repo =
                JsonAccountRepository::open_with_backend(dir.path(), saves).expect("accounts");
            let profile = repo
                .create_profile(CreateProfileRequest {
                    display_name: name.into(),
                    avatar_id: "avatar-03".into(),
                    save_mode: CreateSaveMode::NewSave,
                })
                .expect("new save");
            cfg.active_profile_id = Some(profile.id.clone());
            let store = ConfigStore::new(dir.path());
            store.save(&cfg).expect("save config");
            let runtime = LauncherRuntime::new(
                LauncherStateMachine::new(LauncherState::Ready),
                store,
                cfg,
                repo,
            );
            (dir, game, profile.sdk_uid.expect("uid"), runtime)
        };
        let ask = |port: u16, session: String, path: &'static str| async move {
            http_loopback_request(port, "GET", path, Some(&session), Duration::from_secs(3))
                .await
                .expect("answer")
        };
        let sink = Arc::new(RecordingSink::new());

        let (_dir_a, _, uid_a, first) = open("PortFirst");
        first
            .start_backend_manual(sink.clone())
            .await
            .expect("first server");
        let ports_a = first.children.lock().await.ports.expect("ports");
        assert_eq!([ports_a.tcp, ports_a.http, ports_a.broker], wanted);

        // Started by hand first: Play then has to use the server that already moved.
        let (_dir_b, game_b, uid_b, second) = open("PortSecond");
        assert_ne!(uid_a, uid_b);
        let status = second
            .start_backend_manual(sink.clone())
            .await
            .expect("second server");
        let ports_b = second.children.lock().await.ports.expect("ports");
        assert_eq!(
            (status.tcp_port, status.http_port),
            (ports_b.tcp, ports_b.http)
        );
        for port in [ports_b.tcp, ports_b.http, ports_b.broker] {
            assert!(!wanted.contains(&port), "{port} belongs to the first one");
        }
        let pid = status.pid;
        second
            .run_play_lifecycle(sink.clone(), 0)
            .await
            .expect("play on the second one");
        assert_eq!(
            second.backend_status().await.pid,
            pid,
            "no needless restart"
        );

        let told = game_b.join("told.txt");
        for _ in 0..50 {
            if told.is_file() {
                break;
            }
            sleep(Duration::from_millis(100)).await;
        }
        sleep(Duration::from_millis(100)).await;
        let told = fs::read_to_string(told).expect("the game started");
        let told: Vec<_> = told.lines().collect();
        assert_eq!(told[0], ports_b.broker.to_string());
        assert_eq!(told[1], format!("http://127.0.0.1:{}", ports_b.http));
        let (code, body) = ask(ports_b.broker, told[2].to_string(), "/login").await;
        assert_eq!(code, 200);
        assert!(body.contains(&uid_b) && !body.contains(&uid_a));
        // The dispatch sends the game to the server of this session.
        let (_, health) = ask(ports_b.http, String::new(), "/health").await;
        let health: serde_json::Value = serde_json::from_str(&health).expect("health");
        let form = format!(
            "version={}&accountType=30114&os=5&lastloginsdkuid=",
            health["program_version"].as_str().expect("version")
        );
        let mut stream = TcpStream::connect(("127.0.0.1", ports_b.http))
            .await
            .expect("dispatch");
        let request = format!(
            "POST /dispatch/region_info HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\
             Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{form}",
            form.len()
        );
        tokio::io::AsyncWriteExt::write_all(&mut stream, request.as_bytes())
            .await
            .expect("ask");
        let mut answer = String::new();
        tokio::io::AsyncReadExt::read_to_string(&mut stream, &mut answer)
            .await
            .expect("answer");
        let body = answer.split_once("\r\n\r\n").expect("body").1;
        let region: serde_json::Value = serde_json::from_str(body).expect("region_info");
        assert_eq!(region["gate_tcp_port"], ports_b.tcp);

        second
            .stop_game_session(sink.clone())
            .await
            .expect("stop the second game");
        second
            .stop_backend_manual(sink.clone())
            .await
            .expect("stop the second server");
        // The first one never noticed.
        let token = first.children.lock().await.broker_session_token.clone();
        let (code, body) = ask(ports_a.broker, token.expect("session"), "/login").await;
        assert_eq!(code, 200);
        assert!(body.contains(&uid_a));
        first
            .stop_backend_manual(sink.clone())
            .await
            .expect("stop the first server");

        // With the PC free again, the preferred ports come back.
        second
            .start_backend_manual(sink.clone())
            .await
            .expect("start again");
        let again = second.children.lock().await.ports.expect("ports");
        assert_eq!([again.tcp, again.http, again.broker], wanted);
        second.stop_backend_manual(sink).await.expect("stop");
    }

    fn make_fake_client(dir: &Path) {
        let plugins = dir.join("launcher_Data").join("Plugins").join("x86_64");
        fs::create_dir_all(&plugins).expect("create plugins dir");
        fs::write(dir.join("launcher.exe"), b"MZ_TEST").expect("write launcher.exe");
        fs::write(dir.join("GameAssembly.dll"), b"MZ_DLL").expect("write GameAssembly.dll");
    }

    #[test]
    fn smart_repair_ignores_hard_blocklist_and_prefers_latest_native_stage_client() {
        let root = TempDir::new().expect("tempdir");

        // Blocklisted directories that look like valid clients — MUST NEVER be selected
        for blocked_rel in [
            "PreservationVault\\Client",
            "ColdBackup\\Client",
            "validation-reports\\Client",
            "client-backup-delta\\Client",
            "RE_Dev\\Client",
            "Target_Bundles\\Client",
            "YooAsset_Index\\Client",
            "artifacts\\beta1-w4\\Client",
            "playtest_w2_sandbox\\Client",
        ] {
            let p = root.path().join(blocked_rel);
            make_fake_client(&p);
            assert!(
                !validate_game_directory(&p.to_string_lossy()).valid,
                "Blocklisted path must be rejected: {blocked_rel}"
            );
        }

        // Generic valid client + two Native-Stage clients (older vs newer)
        let generic = root.path().join("Games").join("OverField");
        make_fake_client(&generic);

        let older_stage = root
            .path()
            .join("OverField-Native-Stage")
            .join("native-20261210-234219-720")
            .join("Client");
        make_fake_client(&older_stage);

        let latest_stage = root
            .path()
            .join("OverField-Native-Stage")
            .join("native-20261218-120000-999")
            .join("Client");
        make_fake_client(&latest_stage);

        let hint_script = root.path().join("Start-PlaytestW3Sandbox.ps1");
        fs::write(
            &hint_script,
            format!("$ReuseClientStage = '{}'\n", older_stage.display()),
        )
        .expect("write hint script");

        let report = resolve_smart_repair(
            r"Z:\NonExistent\BrokenPath",
            &[root.path().to_path_buf()],
            Some(&hint_script),
            5,
        );

        assert_eq!(report.outcome, SmartRepairOutcome::AutoSelected);
        assert_eq!(
            report.selected_path.as_deref(),
            Some(latest_stage.to_string_lossy().as_ref()),
            "Latest OverField-Native-Stage\\...\\Client must outrank older stage and generic clients"
        );
        for cand in &report.candidates {
            assert!(
                !is_hard_blocklisted_path(Path::new(&cand.path)),
                "Blocklisted path leaked into candidates: {}",
                cand.path
            );
        }
    }

    #[test]
    fn smart_repair_returns_needs_selection_when_multiple_candidates_tie() {
        let root = TempDir::new().expect("tempdir");
        let client_a = root.path().join("ClientA");
        let client_b = root.path().join("ClientB");
        make_fake_client(&client_a);
        make_fake_client(&client_b);

        let report = resolve_smart_repair("", &[root.path().to_path_buf()], None, 4);

        assert_eq!(report.outcome, SmartRepairOutcome::NeedsSelection);
        assert_eq!(report.selected_path, None);
        assert_eq!(report.candidates.len(), 2);
    }

    #[test]
    fn cancellable_scan_stops_immediately_when_flagged() {
        let root = TempDir::new().expect("tempdir");
        let client = root.path().join("ClientA");
        make_fake_client(&client);

        let cancel = AtomicBool::new(true);
        let mut visited = HashSet::new();
        let mut found = Vec::new();
        scan_client_dirs_bounded_cancellable(root.path(), 0, 4, &cancel, &mut visited, &mut found);

        assert!(
            found.is_empty(),
            "Scan must abort immediately when cancelled"
        );
        assert!(
            visited.is_empty(),
            "No directories should be visited after cancel"
        );
    }

    #[tokio::test]
    async fn l03_verify_game_files_outcome_never_deadlocks_on_either_branch() {
        let tmp = TempDir::new().expect("tempdir");
        fs::write(tmp.path().join("derived_manifest.sha256.json"), b"{}").expect("write manifest");
        let runtime = LauncherRuntime::new(
            LauncherStateMachine::new(LauncherState::Ready),
            ConfigStore::new(tmp.path()),
            LauncherConfig {
                catalog_dir: tmp.path().to_string_lossy().to_string(),
                ..Default::default()
            },
            JsonAccountRepository::open(tmp.path()).expect("accounts"),
        );
        let sink = Arc::new(RecordingSink::new());

        for valid in [false, true] {
            tokio::time::timeout(
                Duration::from_millis(500),
                runtime.apply_verify_game_files_outcome(sink.as_ref(), valid, "fixture".into()),
            )
            .await
            .expect("verify_game_files outcome must not deadlock");
            let _state = tokio::time::timeout(Duration::from_millis(500), async {
                runtime.state_machine.lock().await.current()
            })
            .await
            .expect("state snapshot must remain responsive after verify");
        }
        assert_eq!(
            runtime.state_machine.lock().await.current(),
            LauncherState::Ready
        );
    }

    #[tokio::test]
    async fn a_game_without_its_data_offers_the_download_instead_of_play() {
        let tmp = TempDir::new().expect("tempdir");
        let game = tmp.path().join("game");
        fs::create_dir_all(game.join("launcher_Data/Plugins/x86_64")).expect("mkdir");
        fs::write(game.join("launcher.exe"), b"x").expect("exe");
        fs::write(game.join("GameAssembly.dll"), b"x").expect("dll");
        let runtime = LauncherRuntime::new(
            LauncherStateMachine::new(LauncherState::Corrupted),
            ConfigStore::new(tmp.path()),
            LauncherConfig::default(),
            JsonAccountRepository::open(tmp.path()).expect("accounts"),
        );
        let sink = Arc::new(RecordingSink::new());
        let game_dir = game.to_string_lossy().to_string();

        let cfg = runtime
            .submit_manual_game_path(game_dir.clone(), sink.clone())
            .await
            .expect("game folder accepted");
        assert_eq!(PathBuf::from(&cfg.catalog_dir), game.join("catalog"));
        assert_eq!(
            runtime.state_machine.lock().await.current(),
            LauncherState::UpdateAvailable
        );
        let report = runtime.verify_live_environment(&cfg).await;
        assert!(report.message.contains("CN catalog"), "{}", report.message);

        // Launching finds the data gone: the state must not stay at "starting".
        for from in [LauncherState::StartingBackend, LauncherState::Installing] {
            let mut sm = LauncherStateMachine::new(from);
            sm.transition(LauncherRuntime::state_with_game(&cfg), None)
                .expect("the download can be offered");
        }

        fs::create_dir_all(&cfg.catalog_dir).expect("mkdir catalog");
        fs::write(catalog_manifest_path(&cfg), b"{}").expect("manifest");
        runtime
            .submit_manual_game_path(game_dir, sink)
            .await
            .expect("game folder accepted");
        assert_eq!(
            runtime.state_machine.lock().await.current(),
            LauncherState::Ready
        );
    }

    #[tokio::test]
    async fn l04_backend_session_binding_detects_profile_and_auto_login_changes() {
        let tmp = TempDir::new().expect("tempdir");
        let mut repo = JsonAccountRepository::open(tmp.path()).expect("accounts");
        let p_a = repo
            .create_profile(CreateProfileRequest {
                display_name: "PlayerA".into(),
                avatar_id: "avatar-01".into(),
                save_mode: CreateSaveMode::NewSave,
            })
            .expect("create A");
        let p_b = repo
            .create_profile(CreateProfileRequest {
                display_name: "PlayerB".into(),
                avatar_id: "avatar-02".into(),
                save_mode: CreateSaveMode::NewSave,
            })
            .expect("create B");

        let mut cfg = LauncherConfig {
            dry_run_mode: true,
            active_profile_id: Some(p_a.id.clone()),
            auto_login: true,
            ..Default::default()
        };
        let runtime = LauncherRuntime::new(
            LauncherStateMachine::new(LauncherState::Ready),
            ConfigStore::new(tmp.path()),
            cfg.clone(),
            repo,
        );
        let sink = Arc::new(RecordingSink::new());

        let st = runtime
            .start_backend_manual(sink.clone())
            .await
            .expect("start A");
        assert!(st.running);
        assert_eq!(st.active_profile_id.as_deref(), Some(p_a.id.as_str()));
        assert_eq!(st.auto_login, Some(true));

        let b_a = BackendSessionBinding::from_inputs(&cfg, &p_a, true);
        let b_b = BackendSessionBinding::from_inputs(&cfg, &p_b, true);
        assert!(!b_a.matches_desired(&b_b));
        cfg.auto_login = false;
        let b_a_manual = BackendSessionBinding::from_inputs(&cfg, &p_a, true);
        assert!(!b_a.matches_desired(&b_a_manual));

        // L05: save in use check blocks active profile A while allowing idle profile B.
        assert!(runtime
            .ensure_save_not_in_use(Some(&p_a.id), Some(Path::new(&p_a.save_path)))
            .await
            .is_err());
        assert!(runtime
            .ensure_save_not_in_use(Some(&p_b.id), Some(Path::new(&p_b.save_path)))
            .await
            .is_ok());

        let st_stopped = runtime.stop_backend_manual(sink).await.expect("stop");
        assert!(!st_stopped.running);
        assert!(runtime
            .ensure_save_not_in_use(Some(&p_a.id), Some(Path::new(&p_a.save_path)))
            .await
            .is_ok());
    }

    #[tokio::test]
    async fn l05_save_leases_block_mutations_during_starting_running_and_stopping() {
        let tmp = TempDir::new().expect("tempdir");
        let mut repo = JsonAccountRepository::open(tmp.path()).expect("accounts");
        let p_a = repo
            .create_profile(CreateProfileRequest {
                display_name: "LeasePlayerA".into(),
                avatar_id: "avatar-01".into(),
                save_mode: CreateSaveMode::NewSave,
            })
            .expect("create A");
        let p_b = repo
            .create_profile(CreateProfileRequest {
                display_name: "LeasePlayerB".into(),
                avatar_id: "avatar-02".into(),
                save_mode: CreateSaveMode::NewSave,
            })
            .expect("create B");
        let cfg = LauncherConfig {
            dry_run_mode: true,
            active_profile_id: Some(p_a.id.clone()),
            ..Default::default()
        };
        let runtime = LauncherRuntime::new(
            LauncherStateMachine::new(LauncherState::Ready),
            ConfigStore::new(tmp.path()),
            cfg.clone(),
            repo,
        );
        let sink = Arc::new(RecordingSink::new());

        // 1. Starting lease blocks A immediately while B remains mutable.
        let lease = runtime.reserve_save_lease_starting(&p_a).await;
        assert!(runtime
            .ensure_save_not_in_use(Some(&p_a.id), Some(Path::new(&p_a.save_path)))
            .await
            .is_err());
        assert!(runtime
            .ensure_save_not_in_use(Some(&p_b.id), Some(Path::new(&p_b.save_path)))
            .await
            .is_ok());

        // 2. Running lease + real child staying alive during /shutdown wait keeps A blocked in Stopping phase.
        runtime.promote_save_lease_running(lease).await;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind fake broker");
        let port = listener.local_addr().expect("addr").port();
        let (seen_tx, seen_rx) = tokio::sync::oneshot::channel::<()>();
        let (release_tx, release_rx) = tokio::sync::oneshot::channel::<()>();
        let fake_broker = tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                let mut buf = [0_u8; 512];
                let _ = tokio::io::AsyncReadExt::read(&mut stream, &mut buf).await;
                let _ = seen_tx.send(());
                let _ = release_rx.await;
                let _ = tokio::io::AsyncWriteExt::write_all(
                    &mut stream,
                    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                )
                .await;
            }
        });
        let child = Command::new("python")
            .arg("-c")
            .arg("import time; time.sleep(10)")
            .spawn()
            .expect("spawn dummy child");
        {
            let mut children = runtime.children.lock().await;
            children.backend_child = Some(child);
            children.ports = Some(SessionPorts {
                broker: port,
                ..SessionPorts::preferred(&cfg)
            });
            children.broker_session_token = Some("tok".into());
            children.active_backend_session =
                Some(BackendSessionBinding::from_inputs(&cfg, &p_a, true));
        }
        let rt_stop = runtime.clone();
        let sink_stop = sink.clone();
        let stop_task = tokio::spawn(async move { rt_stop.stop_backend_manual(sink_stop).await });

        seen_rx.await.expect("broker received /shutdown");
        // While backend shutdown is in flight (handle already taken from ManagedChildren), A MUST stay blocked!
        let during_stop = runtime
            .ensure_save_not_in_use(Some(&p_a.id), Some(Path::new(&p_a.save_path)))
            .await;
        assert!(
            during_stop.is_err(),
            "save must remain blocked during Stopping phase"
        );
        assert!(
            during_stop.unwrap_err().to_string().contains("Stopping"),
            "expected Stopping lease message"
        );

        // The Launcher may not end before that shutdown is done.
        let rt_exit = runtime.clone();
        let sink_exit = sink.clone();
        let mut exit_task =
            tokio::spawn(async move { rt_exit.stop_backend_before_exit(sink_exit).await });
        assert!(
            tokio::time::timeout(Duration::from_millis(300), &mut exit_task)
                .await
                .is_err(),
            "exit must wait for a shutdown that already runs"
        );
        assert!(
            runtime
                .ensure_save_not_in_use(Some(&p_a.id), Some(Path::new(&p_a.save_path)))
                .await
                .is_err(),
            "a second stop must not release the save early"
        );

        // Release fake broker; shutdown forces child exit and releases Stopping lease.
        let _ = release_tx.send(());
        let _ = tokio::time::timeout(Duration::from_secs(12), stop_task)
            .await
            .expect("shutdown timeout")
            .expect("join")
            .expect("stop result");
        tokio::time::timeout(Duration::from_secs(2), exit_task)
            .await
            .expect("exit continues once the shutdown is done")
            .expect("join");
        let _ = fake_broker.await;

        assert!(runtime
            .ensure_save_not_in_use(Some(&p_a.id), Some(Path::new(&p_a.save_path)))
            .await
            .is_ok());
    }

    #[tokio::test]
    async fn l07_concurrent_patch_config_preserves_distinct_fields() {
        let tmp = TempDir::new().expect("tempdir");
        let repo = JsonAccountRepository::open(tmp.path()).expect("accounts");
        let runtime = LauncherRuntime::new(
            LauncherStateMachine::new(LauncherState::Ready),
            ConfigStore::new(tmp.path()),
            LauncherConfig::default(),
            repo,
        );
        let r1 = runtime.clone();
        let r2 = runtime.clone();
        let (a, b) = tokio::join!(
            r1.patch_config(crate::settings::LauncherConfigPatch {
                download_speed_limit_mbps: Some(25),
                ..Default::default()
            }),
            r2.patch_config(crate::settings::LauncherConfigPatch {
                auto_login: Some(false),
                ..Default::default()
            }),
        );
        a.expect("patch speed");
        b.expect("patch auto_login");
        let reloaded = ConfigStore::new(tmp.path())
            .load_or_init()
            .expect("reload config");
        assert_eq!(reloaded.download_speed_limit_mbps, 25);
        assert!(!reloaded.auto_login);
    }

    #[tokio::test]
    async fn l01_move_blocks_concurrent_play_and_update_and_preserves_concurrent_config_edit() {
        let tmp = TempDir::new().expect("tempdir");
        let game_src = tmp.path().join("GameA");
        let catalog_src = game_src.join("catalog");
        let game_dst = tmp.path().join("GameB");
        fs::create_dir_all(&catalog_src).expect("mkdir catalog");
        fs::write(game_src.join("launcher.exe"), b"game-bin").expect("write exe");
        fs::write(catalog_src.join("derived_manifest.sha256.json"), b"{}").expect("write manifest");

        let repo = JsonAccountRepository::open(tmp.path()).expect("accounts");
        let cfg = LauncherConfig {
            dry_run_mode: true,
            game_dir: game_src.to_string_lossy().to_string(),
            catalog_dir: catalog_src.to_string_lossy().to_string(),
            ..Default::default()
        };
        let runtime = LauncherRuntime::new(
            LauncherStateMachine::new(LauncherState::Ready),
            ConfigStore::new(tmp.path()),
            cfg,
            repo,
        );
        let sink = Arc::new(RecordingSink::new());

        // While move_in_progress is set, start_backend_manual and run_play_lifecycle must fail fast.
        runtime.move_in_progress.store(true, Ordering::SeqCst);
        assert!(runtime.start_backend_manual(sink.clone()).await.is_err());
        assert!(runtime.run_play_lifecycle(sink.clone(), 0).await.is_err());
        runtime.move_in_progress.store(false, Ordering::SeqCst);

        // Concurrent unrelated config edit is preserved when move commits game_dir/catalog_dir.
        let (move_res, patch_res) = tokio::join!(
            runtime.move_install_directory_runtime(
                game_dst.to_string_lossy().to_string(),
                sink.clone(),
            ),
            runtime.patch_config(crate::settings::LauncherConfigPatch {
                download_concurrency: Some(9),
                ..Default::default()
            }),
        );
        let moved_cfg = move_res.expect("move succeeds");
        patch_res.expect("concurrent patch succeeds");
        assert_eq!(PathBuf::from(&moved_cfg.game_dir), game_dst);
        assert_eq!(
            PathBuf::from(&moved_cfg.catalog_dir),
            game_dst.join("catalog")
        );
        assert_eq!(moved_cfg.download_concurrency, 9);
        assert!(game_dst.join("launcher.exe").is_file());
        assert!(!runtime.move_in_progress.load(Ordering::SeqCst));
        assert!(runtime.active_download.lock().await.is_none());
    }

    #[test]
    fn l09_classify_game_exit_distinguishes_clean_crash_stop_and_error() {
        let (lvl, msg) = LauncherRuntime::classify_game_exit(false, Some(0), None);
        assert_eq!(lvl, LogLevel::Info);
        assert!(msg.contains("exit code 0"));

        let (lvl, msg) = LauncherRuntime::classify_game_exit(false, Some(1073741819), None);
        assert_eq!(lvl, LogLevel::Error);
        assert!(msg.contains("1073741819"));

        let (lvl, msg) = LauncherRuntime::classify_game_exit(true, None, None);
        assert_eq!(lvl, LogLevel::Info);
        assert!(msg.contains("user request"));

        let (lvl, msg) = LauncherRuntime::classify_game_exit(false, None, Some("access denied"));
        assert_eq!(lvl, LogLevel::Error);
        assert!(msg.contains("access denied"));
    }

    #[test]
    fn l12_all_three_tauri_configs_enable_strict_csp() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf();
        for rel in [
            "src-tauri/tauri.conf.json",
            "installer/tauri.conf.json",
            "uninstaller/tauri.conf.json",
        ] {
            let raw = fs::read_to_string(root.join(rel)).expect("read tauri.conf.json");
            let val: serde_json::Value = serde_json::from_str(&raw).expect("parse json");
            let csp = val["app"]["security"]["csp"]
                .as_str()
                .expect("CSP must be a non-null string");
            assert!(csp.contains("default-src 'self'"), "{rel}: {csp}");
            assert!(csp.contains("script-src 'self'"), "{rel}: {csp}");
            assert!(csp.contains("object-src 'none'"), "{rel}: {csp}");
            assert!(!csp.contains("unsafe-eval"), "{rel}: {csp}");
        }
    }
}
