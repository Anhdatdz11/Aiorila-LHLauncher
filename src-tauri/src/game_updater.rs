use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use reqwest::header::CACHE_CONTROL;
use reqwest::StatusCode;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::time::sleep;
use uuid::Uuid;

use lh_tuf_core::{
    atomic_swap_with_rollback_tracked, compute_bytes_sha256, compute_file_sha256, is_version_newer,
    join_url, parse_game_build_manifest, rollback_actions_checked, validate_manifest_rel_path,
    validate_no_duplicate_version_segment, verify_ed25519_signature, GameBuildManifest,
    GameChannelManifest, InstalledStateRecord, ManifestComponent, ManifestFileEntry,
    PendingRollbackEntry, PendingRollbackRecord, SwapFaultHook, TufError, PENDING_ROLLBACK_FILE,
    PENDING_ROLLBACK_SCHEMA_VERSION,
};

use crate::download_engine::{
    download_delta_parallel, run_blocking, BandwidthLimiter, DownloadControl, DownloadOptions,
    ProgressFn, UpdatePhase, UpdateProgressPayload,
};
use crate::error::LauncherError;
use crate::ownership::{note_moved_game, GameOwnership};
use crate::settings::is_hard_blocklisted_path;
use crate::state::LauncherState;
use crate::system_guard::{ensure_no_conflicting_processes, ensure_sufficient_disk_space};
use lh_tuf_core::ownership::{path_key, OwnedComponent, OwnershipRecord};

pub const INSTALLED_STATE_FILE: &str = ".lh-installed.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompareMode {
    FastSizeAndExists,
    FullSha256,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameUpdateCheckResult {
    pub installed_version: Option<String>,
    pub latest_version: String,
    pub update_available: bool,
    pub delta_file_count: usize,
    pub delta_bytes: u64,
    pub total_manifest_files: usize,
    pub release_notes: Option<String>,
    pub manifest_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameUpdateOutcome {
    pub version: String,
    pub applied_files: usize,
    pub downloaded_bytes: u64,
    pub mode: CompareMode,
    pub message: String,
}

#[derive(Debug, Clone, Copy)]
pub struct FetchRetryPolicy {
    pub max_retries: u32,
    pub base_backoff_ms: u64,
}

impl Default for FetchRetryPolicy {
    fn default() -> Self {
        Self {
            max_retries: 3,
            base_backoff_ms: 250,
        }
    }
}

pub async fn fetch_verified_bytes_with_policy(
    client: &reqwest::Client,
    url: &str,
    pubkey: &[u8; 32],
    policy: FetchRetryPolicy,
) -> Result<Vec<u8>, LauncherError> {
    let sig_url = format!("{url}.sig");
    let mut last_err: Option<LauncherError> = None;

    for attempt in 0..=policy.max_retries {
        let data_resp = match client
            .get(url)
            .header(CACHE_CONTROL, "no-cache")
            .send()
            .await
        {
            Ok(resp) => resp,
            Err(e) => {
                last_err = Some(LauncherError::Network(format!(
                    "Failed to fetch {url}: {e}"
                )));
                if attempt < policy.max_retries {
                    let delay = policy.base_backoff_ms.saturating_mul(1_u64 << attempt);
                    sleep(Duration::from_millis(delay)).await;
                    continue;
                }
                break;
            }
        };

        let data_status = data_resp.status();
        if data_status == StatusCode::NOT_FOUND {
            return Err(LauncherError::HttpNotFound {
                url: url.to_string(),
            });
        }
        if data_status.is_client_error() {
            return Err(LauncherError::Network(format!(
                "HTTP {data_status} fetching {url}"
            )));
        }
        if !data_status.is_success() {
            last_err = Some(LauncherError::Network(format!(
                "HTTP {data_status} fetching {url}"
            )));
            if attempt < policy.max_retries {
                let delay = policy.base_backoff_ms.saturating_mul(1_u64 << attempt);
                sleep(Duration::from_millis(delay)).await;
                continue;
            }
            break;
        }

        let payload = match data_resp.bytes().await {
            Ok(b) => b.to_vec(),
            Err(e) => {
                last_err = Some(LauncherError::Network(format!("Failed to read {url}: {e}")));
                if attempt < policy.max_retries {
                    let delay = policy.base_backoff_ms.saturating_mul(1_u64 << attempt);
                    sleep(Duration::from_millis(delay)).await;
                    continue;
                }
                break;
            }
        };

        // Always fetch the detached .sig in the same attempt so mismatched pairs
        // during R2 object publication retry BOTH JSON and .sig together.
        let sig_resp = match client
            .get(&sig_url)
            .header(CACHE_CONTROL, "no-cache")
            .send()
            .await
        {
            Ok(resp) => resp,
            Err(e) => {
                last_err = Some(LauncherError::Network(format!(
                    "Failed to fetch {sig_url}: {e}"
                )));
                if attempt < policy.max_retries {
                    let delay = policy.base_backoff_ms.saturating_mul(1_u64 << attempt);
                    sleep(Duration::from_millis(delay)).await;
                    continue;
                }
                break;
            }
        };

        let sig_status = sig_resp.status();
        if !sig_status.is_success() {
            let message = format!("HTTP {sig_status} fetching signature {sig_url}");
            last_err = Some(if sig_status.is_server_error() {
                LauncherError::Network(message)
            } else {
                LauncherError::SignatureVerificationFailed(message)
            });
            if attempt < policy.max_retries {
                let delay = policy.base_backoff_ms.saturating_mul(1_u64 << attempt);
                sleep(Duration::from_millis(delay)).await;
                continue;
            }
            break;
        }

        let sig_text = match sig_resp.text().await {
            Ok(t) => t,
            Err(e) => {
                last_err = Some(LauncherError::Network(format!(
                    "Failed to read {sig_url}: {e}"
                )));
                if attempt < policy.max_retries {
                    let delay = policy.base_backoff_ms.saturating_mul(1_u64 << attempt);
                    sleep(Duration::from_millis(delay)).await;
                    continue;
                }
                break;
            }
        };

        // Mandatory Ed25519 verification BEFORE any JSON parsing or execution.
        match verify_ed25519_signature(&payload, &sig_text, pubkey) {
            Ok(()) => return Ok(payload),
            Err(e) => {
                last_err = Some(LauncherError::SignatureVerificationFailed(format!(
                    "{e} (url={url}, attempt {}/{})",
                    attempt + 1,
                    policy.max_retries + 1
                )));
                if attempt < policy.max_retries {
                    let delay = policy.base_backoff_ms.saturating_mul(1_u64 << attempt);
                    sleep(Duration::from_millis(delay)).await;
                    continue;
                }
                break;
            }
        }
    }

    Err(last_err.unwrap_or_else(|| LauncherError::Network(format!("Failed to fetch {url}"))))
}

pub async fn fetch_verified_bytes(
    client: &reqwest::Client,
    url: &str,
    pubkey: &[u8; 32],
) -> Result<Vec<u8>, LauncherError> {
    fetch_verified_bytes_with_policy(client, url, pubkey, FetchRetryPolicy::default()).await
}

pub async fn fetch_verified_json_with_policy<T: DeserializeOwned>(
    client: &reqwest::Client,
    url: &str,
    pubkey: &[u8; 32],
    policy: FetchRetryPolicy,
) -> Result<(T, String), LauncherError> {
    let bytes = fetch_verified_bytes_with_policy(client, url, pubkey, policy).await?;
    let sha = compute_bytes_sha256(&bytes);
    let parsed: T = serde_json::from_slice(&bytes)
        .map_err(|e| LauncherError::SchemaInvalid(format!("Failed parsing {url}: {e}")))?;
    Ok((parsed, sha))
}

pub async fn fetch_verified_json<T: DeserializeOwned>(
    client: &reqwest::Client,
    url: &str,
    pubkey: &[u8; 32],
) -> Result<(T, String), LauncherError> {
    fetch_verified_json_with_policy(client, url, pubkey, FetchRetryPolicy::default()).await
}

pub async fn fetch_verified_game_manifest_with_policy(
    client: &reqwest::Client,
    url: &str,
    pubkey: &[u8; 32],
    policy: FetchRetryPolicy,
) -> Result<(GameBuildManifest, String), LauncherError> {
    let bytes = fetch_verified_bytes_with_policy(client, url, pubkey, policy).await?;
    let sha = compute_bytes_sha256(&bytes);
    let manifest = parse_game_build_manifest(&bytes).map_err(|e| match e {
        TufError::SchemaInvalid(msg) => LauncherError::SchemaInvalid(msg),
        TufError::Serde(err) => LauncherError::SchemaInvalid(err.to_string()),
        other => LauncherError::Tuf(other),
    })?;
    validate_no_duplicate_version_segment(&manifest.base_url, &manifest.version)
        .map_err(|e| LauncherError::SchemaInvalid(e.to_string()))?;
    for fb in &manifest.fallback_base_urls {
        validate_no_duplicate_version_segment(fb, &manifest.version)
            .map_err(|e| LauncherError::SchemaInvalid(e.to_string()))?;
    }
    Ok((manifest, sha))
}

pub async fn fetch_verified_game_manifest(
    client: &reqwest::Client,
    url: &str,
    pubkey: &[u8; 32],
) -> Result<(GameBuildManifest, String), LauncherError> {
    fetch_verified_game_manifest_with_policy(client, url, pubkey, FetchRetryPolicy::default()).await
}

pub fn load_installed_state(game_dir: &Path) -> Option<InstalledStateRecord> {
    let p = game_dir.join(INSTALLED_STATE_FILE);
    let raw = fs::read_to_string(p).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn save_installed_state(
    game_dir: &Path,
    record: &InstalledStateRecord,
) -> Result<(), LauncherError> {
    fs::create_dir_all(game_dir)?;
    let p = game_dir.join(INSTALLED_STATE_FILE);
    let tmp = game_dir.join(format!("{INSTALLED_STATE_FILE}.tmp"));
    fs::write(&tmp, serde_json::to_string_pretty(record)?)?;
    fs::rename(&tmp, &p)?;
    Ok(())
}

pub fn resolve_component_root(
    entry: &ManifestFileEntry,
    game_dir: &Path,
    catalog_dir: &Path,
) -> PathBuf {
    match entry.component {
        ManifestComponent::Client => game_dir.to_path_buf(),
        ManifestComponent::Catalog => catalog_dir.to_path_buf(),
    }
}

pub fn plan_delta(
    manifest: &GameBuildManifest,
    game_dir: &Path,
    catalog_dir: &Path,
    mode: CompareMode,
    watch: Option<(&DownloadControl, &ProgressFn)>,
) -> Result<Vec<ManifestFileEntry>, LauncherError> {
    let total_files = manifest.files.len();
    let total_bytes: u64 = manifest.files.iter().map(|f| f.size).sum();
    let mut bytes_checked: u64 = 0;
    let mut delta = Vec::new();

    for (idx, entry) in manifest.files.iter().enumerate() {
        if let Some((control, _)) = watch {
            control.checkpoint()?;
        }
        let root = resolve_component_root(entry, game_dir, catalog_dir);
        let rel = validate_manifest_rel_path(&entry.path, &root)?;
        let local_path = root.join(&rel);

        let needs_download = if !local_path.is_file() {
            true
        } else {
            let local_size = fs::metadata(&local_path).map(|m| m.len()).unwrap_or(0);
            if local_size != entry.size {
                true
            } else {
                match mode {
                    CompareMode::FastSizeAndExists => false,
                    CompareMode::FullSha256 => {
                        let actual = match watch {
                            Some((control, _)) => control.hash_file(&local_path)?,
                            None => compute_file_sha256(&local_path)?,
                        };
                        !actual.eq_ignore_ascii_case(&entry.sha256)
                    }
                }
            }
        };

        if needs_download {
            delta.push(entry.clone());
        }

        bytes_checked = bytes_checked.saturating_add(entry.size);
        if let Some((_, cb)) = watch.filter(|(control, _)| !control.is_paused()) {
            let pct = if total_bytes > 0 {
                ((bytes_checked as f64 / total_bytes as f64) * 100.0).min(100.0) as f32
            } else {
                100.0
            };
            cb(UpdateProgressPayload {
                phase: UpdatePhase::Verifying,
                files_done: idx + 1,
                total_files,
                bytes_done: bytes_checked,
                total_bytes,
                percent: pct,
                speed_mbps: 0.0,
                eta_seconds: None,
                current_file: Some(entry.path.clone()),
                paused: false,
            });
        }
    }

    Ok(delta)
}

/// Chooses whether `plan_delta` may use `FastSizeAndExists` or must escalate to `FullSha256`.
/// Whenever the manifest changed, version changed, or prior state was not SHA-256 verified,
/// fast size comparison is unsafe because same-size modified files would be silently skipped (L11).
pub fn effective_compare_mode(
    requested: CompareMode,
    installed: Option<&InstalledStateRecord>,
    manifest_version: &str,
    manifest_sha: &str,
) -> CompareMode {
    if requested == CompareMode::FullSha256 {
        return CompareMode::FullSha256;
    }
    match installed {
        Some(st)
            if st.verified_sha256
                && st.version == manifest_version
                && st.manifest_sha256.eq_ignore_ascii_case(manifest_sha) =>
        {
            CompareMode::FastSizeAndExists
        }
        _ => CompareMode::FullSha256,
    }
}

pub async fn fetch_game_channel(
    client: &reqwest::Client,
    game_channel_url: &str,
    pubkey: &[u8; 32],
    policy: FetchRetryPolicy,
) -> Result<GameChannelManifest, LauncherError> {
    let (channel, _) =
        fetch_verified_json_with_policy(client, game_channel_url, pubkey, policy).await?;
    Ok(channel)
}

/// Downloads the signed file list of the version that `channel` names.
pub async fn fetch_game_release(
    client: &reqwest::Client,
    channel: &GameChannelManifest,
    pubkey: &[u8; 32],
) -> Result<(GameBuildManifest, String), LauncherError> {
    validate_no_duplicate_version_segment(&channel.manifest_url, &channel.version)
        .map_err(|e| LauncherError::SchemaInvalid(e.to_string()))?;
    for fb in &channel.fallback_base_urls {
        validate_no_duplicate_version_segment(fb, &channel.version)
            .map_err(|e| LauncherError::SchemaInvalid(e.to_string()))?;
    }
    lh_tuf_core::validate_freshness_policy(
        channel.schema_version,
        &channel.version,
        "",
        channel.release_sequence,
        channel.expires_at.as_deref(),
        channel.min_launcher_version.as_deref(),
        Some(env!("CARGO_PKG_VERSION")),
        None,
        None,
        None,
        Utc::now().timestamp(),
        false,
    )
    .map_err(|e| LauncherError::SchemaInvalid(e.to_string()))?;

    let mut manifest_urls = vec![channel.manifest_url.clone()];
    let manifest_file_name = channel
        .manifest_url
        .rsplit('/')
        .next()
        .unwrap_or("manifest.json");
    for fb in &channel.fallback_base_urls {
        let candidate = join_url(fb, manifest_file_name);
        if !manifest_urls.contains(&candidate) {
            manifest_urls.push(candidate);
        }
    }

    let mut fetched: Option<(GameBuildManifest, String)> = None;
    let mut last_err = LauncherError::Network("No manifest URL available".to_string());
    for url in &manifest_urls {
        match fetch_verified_game_manifest(client, url, pubkey).await {
            Ok(pair) => {
                fetched = Some(pair);
                break;
            }
            Err(err @ LauncherError::SignatureVerificationFailed(_)) => return Err(err),
            Err(err @ LauncherError::SchemaInvalid(_)) => return Err(err),
            Err(err) => last_err = err,
        }
    }
    let (manifest, manifest_sha) = fetched.ok_or(last_err)?;
    if manifest.version != channel.version {
        return Err(LauncherError::SchemaInvalid(format!(
            "The file list for game {} describes {} instead",
            channel.version, manifest.version
        )));
    }
    Ok((manifest, manifest_sha))
}

/// Files and bytes that moving to `manifest` would download. Goes by the recorded checksums, so it
/// is quick; files the launcher did not install itself are counted in full.
pub fn estimate_download(
    manifest: &GameBuildManifest,
    game_dir: &Path,
    catalog_dir: &Path,
) -> (usize, u64) {
    let recorded = |root: &Path, component| -> HashMap<String, String> {
        OwnershipRecord::load(root, component)
            .map(|r| r.files)
            .unwrap_or_default()
            .into_iter()
            .map(|f| (path_key(&f.path), f.sha256))
            .collect()
    };
    let client = recorded(game_dir, OwnedComponent::GameClient);
    let catalog = recorded(catalog_dir, OwnedComponent::GameCatalog);
    manifest
        .files
        .iter()
        .filter(|entry| {
            let known = match entry.component {
                ManifestComponent::Client => &client,
                ManifestComponent::Catalog => &catalog,
            };
            let path = resolve_component_root(entry, game_dir, catalog_dir).join(&entry.path);
            let same = known
                .get(&path_key(&entry.path))
                .is_some_and(|sha| sha.eq_ignore_ascii_case(&entry.sha256))
                && fs::metadata(path).is_ok_and(|m| m.len() == entry.size);
            !same
        })
        .fold((0, 0), |(n, bytes), e| (n + 1, bytes + e.size))
}

/// The state to show after an update stopped. Downloads go to a staging folder and a failed swap
/// is undone, so the game is broken only when undoing it failed too.
pub fn state_after_failed_update(before: LauncherState, err: &LauncherError) -> LauncherState {
    match (err, before) {
        (
            LauncherError::ProcessFailed(_)
            | LauncherError::Tuf(TufError::SwapFailed {
                rollback_ok: false, ..
            }),
            _,
        ) => LauncherState::Corrupted,
        (_, LauncherState::Ready | LauncherState::NotInstalled) => before,
        _ => LauncherState::UpdateAvailable,
    }
}

type GameCheck = (
    GameUpdateCheckResult,
    GameChannelManifest,
    GameBuildManifest,
    String,
);

/// Compares the installed game with the newest version of the channel.
pub async fn check_game_update_from_channel(
    client: &reqwest::Client,
    game_channel_url: &str,
    pubkey: &[u8; 32],
    game_dir: &Path,
    catalog_dir: &Path,
) -> Result<GameCheck, LauncherError> {
    let policy = FetchRetryPolicy::default();
    let channel = fetch_game_channel(client, game_channel_url, pubkey, policy).await?;
    check_game_release(client, channel, pubkey, game_dir, catalog_dir, None).await
}

/// Compares the installed game with the version that `channel` names. `watch` shows and controls
/// the full read of a game that was never verified, which takes minutes.
pub async fn check_game_release(
    client: &reqwest::Client,
    channel: GameChannelManifest,
    pubkey: &[u8; 32],
    game_dir: &Path,
    catalog_dir: &Path,
    watch: Option<(&DownloadControl, &ProgressFn)>,
) -> Result<GameCheck, LauncherError> {
    let (manifest, manifest_sha) = fetch_game_release(client, &channel, pubkey).await?;

    let installed_rec = load_installed_state(game_dir);
    let installed_version = installed_rec.as_ref().map(|r| r.version.clone());
    let check_mode = effective_compare_mode(
        CompareMode::FastSizeAndExists,
        installed_rec.as_ref(),
        &manifest.version,
        &manifest_sha,
    );
    let watch = watch.filter(|_| check_mode == CompareMode::FullSha256);
    let delta = run_blocking(|| plan_delta(&manifest, game_dir, catalog_dir, check_mode, watch))?;
    let delta_bytes: u64 = delta.iter().map(|e| e.size).sum();
    let version_newer = installed_version
        .as_deref()
        .is_none_or(|cur| is_version_newer(cur, &manifest.version));
    let manifest_changed = installed_rec.as_ref().is_none_or(|r| {
        !r.verified_sha256 || !r.manifest_sha256.eq_ignore_ascii_case(&manifest_sha)
    });
    let update_available = version_newer || manifest_changed || !delta.is_empty();

    let result = GameUpdateCheckResult {
        installed_version,
        latest_version: manifest.version.clone(),
        update_available,
        delta_file_count: delta.len(),
        delta_bytes,
        total_manifest_files: manifest.files.len(),
        release_notes: channel.release_notes.clone(),
        manifest_url: channel.manifest_url.clone(),
    };
    Ok((result, channel, manifest, manifest_sha))
}

#[allow(clippy::too_many_arguments)]
pub async fn apply_game_manifest_update(
    client: &reqwest::Client,
    manifest: &GameBuildManifest,
    manifest_sha: &str,
    extra_fallbacks: &[String],
    game_dir: &Path,
    catalog_dir: &Path,
    mode: CompareMode,
    managed_running: bool,
    options: DownloadOptions,
    limiter: &BandwidthLimiter,
    control: &DownloadControl,
    on_progress: Arc<dyn Fn(UpdateProgressPayload) + Send + Sync>,
    fault_hook: Option<SwapFaultHook<'_>>,
) -> Result<GameUpdateOutcome, LauncherError> {
    if is_hard_blocklisted_path(game_dir) {
        return Err(LauncherError::InvalidPath(
            "Target game directory is inside a protected/blocklisted path".to_string(),
        ));
    }

    let _transfer = lh_tuf_core::activity::Transfer::begin();
    ensure_no_conflicting_processes(managed_running)?;

    // L08: Finish any pending rollbacks from an interrupted prior attempt BEFORE touching files.
    recover_pending_rollbacks(game_dir)?;
    if normalize_dir_for_compare(catalog_dir) != normalize_dir_for_compare(game_dir) {
        recover_pending_rollbacks(catalog_dir)?;
    }

    validate_no_duplicate_version_segment(&manifest.base_url, &manifest.version)
        .map_err(|e| LauncherError::SchemaInvalid(e.to_string()))?;
    for fb in manifest
        .fallback_base_urls
        .iter()
        .chain(extra_fallbacks.iter())
    {
        validate_no_duplicate_version_segment(fb, &manifest.version)
            .map_err(|e| LauncherError::SchemaInvalid(e.to_string()))?;
    }

    on_progress(UpdateProgressPayload {
        phase: UpdatePhase::Checking,
        files_done: 0,
        total_files: manifest.files.len(),
        bytes_done: 0,
        total_bytes: manifest.files.iter().map(|e| e.size).sum(),
        percent: 0.0,
        speed_mbps: 0.0,
        eta_seconds: None,
        current_file: None,
        paused: false,
    });

    let installed_before = load_installed_state(game_dir);
    let effective_mode = effective_compare_mode(
        mode,
        installed_before.as_ref(),
        &manifest.version,
        manifest_sha,
    );
    let delta = run_blocking(|| {
        plan_delta(
            manifest,
            game_dir,
            catalog_dir,
            effective_mode,
            Some((control, &on_progress)),
        )
    })?;

    // Must be decided before any file is written.
    let client_owner =
        GameOwnership::begin(game_dir, game_dir, ManifestComponent::Client, manifest);
    let catalog_owner =
        GameOwnership::begin(catalog_dir, game_dir, ManifestComponent::Catalog, manifest);
    let all_hashed = effective_mode == CompareMode::FullSha256;

    let delta_bytes: u64 = delta.iter().map(|e| e.size).sum();
    if delta.is_empty() {
        for owner in [client_owner, catalog_owner].into_iter().flatten() {
            owner.finish(&manifest.version, &[], false, all_hashed);
        }
        save_installed_state(
            game_dir,
            &InstalledStateRecord {
                version: manifest.version.clone(),
                updated_at: Utc::now().to_rfc3339(),
                manifest_sha256: manifest_sha.to_string(),
                verified_sha256: all_hashed
                    || installed_before.as_ref().is_some_and(|st| {
                        st.verified_sha256 && st.manifest_sha256.eq_ignore_ascii_case(manifest_sha)
                    }),
            },
        )?;
        on_progress(UpdateProgressPayload {
            phase: UpdatePhase::Ready,
            files_done: 0,
            total_files: 0,
            bytes_done: 0,
            total_bytes: 0,
            percent: 100.0,
            speed_mbps: 0.0,
            eta_seconds: None,
            current_file: None,
            paused: false,
        });
        return Ok(GameUpdateOutcome {
            version: manifest.version.clone(),
            applied_files: 0,
            downloaded_bytes: 0,
            mode: effective_mode,
            message: format!("Already up to date ({})", manifest.version),
        });
    }

    ensure_sufficient_disk_space(game_dir, delta_bytes)?;

    let mut fallbacks = manifest.fallback_base_urls.clone();
    for fb in extra_fallbacks {
        if !fallbacks.contains(fb) {
            fallbacks.push(fb.clone());
        }
    }

    let client_entries: Vec<ManifestFileEntry> = delta
        .iter()
        .filter(|e| e.component == ManifestComponent::Client)
        .cloned()
        .collect();
    let catalog_entries: Vec<ManifestFileEntry> = delta
        .iter()
        .filter(|e| e.component == ManifestComponent::Catalog)
        .cloned()
        .collect();

    let tx_id = Uuid::new_v4().simple().to_string();
    let client_staging = game_dir.join(".lh-staging").join(&manifest.version);
    let client_backup = game_dir.join(".lh-backup").join(format!("{tx_id}-client"));
    let catalog_staging = catalog_dir.join(".lh-staging").join(&manifest.version);
    let catalog_backup = catalog_dir
        .join(".lh-backup")
        .join(format!("{tx_id}-catalog"));

    // Download delta files into staging directories ONLY (never overwrite live game files).
    let client_rels = if !client_entries.is_empty() {
        download_delta_parallel(
            client,
            &manifest.base_url,
            &fallbacks,
            &client_staging,
            &client_entries,
            options,
            limiter,
            control,
            on_progress.clone(),
        )
        .await?
    } else {
        Vec::new()
    };

    let catalog_rels = if !catalog_entries.is_empty() {
        download_delta_parallel(
            client,
            &manifest.base_url,
            &fallbacks,
            &catalog_staging,
            &catalog_entries,
            options,
            limiter,
            control,
            on_progress.clone(),
        )
        .await?
    } else {
        Vec::new()
    };

    // Final size & SHA-256 verification gate before committing any swap.
    if options.verify_sha256 {
        on_progress(UpdateProgressPayload {
            phase: UpdatePhase::Verifying,
            files_done: 0,
            total_files: delta.len(),
            bytes_done: 0,
            total_bytes: delta_bytes,
            percent: 0.0,
            speed_mbps: 0.0,
            eta_seconds: None,
            current_file: None,
            paused: false,
        });
    }
    let mut files_checked = 0;
    let mut bytes_checked = 0;
    for (staging_root, entries) in [
        (&client_staging, &client_entries),
        (&catalog_staging, &catalog_entries),
    ] {
        for entry in entries {
            run_blocking(|| control.checkpoint())?;
            let rel = validate_manifest_rel_path(&entry.path, staging_root)?;
            let staged_path = staging_root.join(&rel);
            let actual_size = fs::metadata(&staged_path).map(|m| m.len()).unwrap_or(0);
            if actual_size != entry.size {
                let _ = fs::remove_file(&staged_path);
                return Err(LauncherError::Network(format!(
                    "Staged size mismatch for '{}': expected {} bytes, got {}",
                    entry.path, entry.size, actual_size
                )));
            }
            if options.verify_sha256 {
                let actual = run_blocking(|| control.hash_file(&staged_path))?;
                if !actual.eq_ignore_ascii_case(&entry.sha256) {
                    let _ = fs::remove_file(&staged_path);
                    return Err(LauncherError::Tuf(lh_tuf_core::TufError::Sha256Mismatch {
                        path: entry.path.clone(),
                        expected: entry.sha256.clone(),
                        actual,
                    }));
                }
                files_checked += 1;
                bytes_checked += entry.size;
                if !control.is_paused() {
                    on_progress(UpdateProgressPayload {
                        phase: UpdatePhase::Verifying,
                        files_done: files_checked,
                        total_files: delta.len(),
                        bytes_done: bytes_checked,
                        total_bytes: delta_bytes,
                        percent: (bytes_checked as f64 / delta_bytes.max(1) as f64 * 100.0) as f32,
                        speed_mbps: 0.0,
                        eta_seconds: None,
                        current_file: Some(entry.path.clone()),
                        paused: false,
                    });
                }
            }
        }
    }

    // Last chance to pause or cancel: from here the game files are replaced in one go.
    run_blocking(|| control.checkpoint())?;
    on_progress(UpdateProgressPayload {
        phase: UpdatePhase::Applying,
        files_done: delta.len(),
        total_files: delta.len(),
        bytes_done: delta_bytes,
        total_bytes: delta_bytes,
        percent: 98.0,
        speed_mbps: 0.0,
        eta_seconds: None,
        current_file: None,
        paused: false,
    });

    let undo_ownership = || {
        for owner in [&client_owner, &catalog_owner].into_iter().flatten() {
            owner.undo();
        }
    };
    for (owner, incoming) in [
        (&client_owner, &client_entries),
        (&catalog_owner, &catalog_entries),
    ] {
        if let Some(owner) = owner {
            owner.plan(incoming);
        }
    }
    let client_actions = if !client_rels.is_empty() {
        match atomic_swap_with_rollback_tracked(
            &client_staging,
            game_dir,
            &client_backup,
            &client_rels,
            fault_hook,
        ) {
            Ok(actions) => actions,
            Err(err) => {
                undo_ownership();
                if let TufError::SwapFailed {
                    rollback_ok: false,
                    remaining_actions,
                    ..
                } = &err
                {
                    let record = PendingRollbackRecord {
                        schema_version: PENDING_ROLLBACK_SCHEMA_VERSION,
                        reason: format!("client swap rollback incomplete: {err}"),
                        entries: vec![PendingRollbackEntry {
                            target_root: game_dir.to_path_buf(),
                            backup_root: client_backup.clone(),
                            actions: remaining_actions.clone(),
                            rel_paths: Vec::new(),
                        }],
                    };
                    if let Err(marker_err) = persist_pending_rollback(&client_backup, &record) {
                        return Err(LauncherError::ProcessFailed(format!(
                            "Client swap rollback incomplete ({err}); failed to persist pending rollback marker in '{}': {marker_err}",
                            client_backup.display()
                        )));
                    }
                } else {
                    cleanup_backup_tx_dir(&client_backup);
                }
                return Err(err.into());
            }
        }
    } else {
        Vec::new()
    };
    let catalog_actions = if !catalog_rels.is_empty() {
        match atomic_swap_with_rollback_tracked(
            &catalog_staging,
            catalog_dir,
            &catalog_backup,
            &catalog_rels,
            fault_hook,
        ) {
            Ok(actions) => actions,
            Err(err) => {
                let mut marker_errors = Vec::new();
                // Cross-component rollback: restore ONLY the client actions actually performed.
                if !client_actions.is_empty() {
                    let client_rb =
                        rollback_actions_checked(game_dir, &client_backup, &client_actions);
                    if client_rb.is_clean() {
                        cleanup_backup_tx_dir(&client_backup);
                    } else {
                        let record = PendingRollbackRecord {
                            schema_version: PENDING_ROLLBACK_SCHEMA_VERSION,
                            reason: format!(
                                "cross-component client rollback incomplete after catalog failure: {err}"
                            ),
                            entries: vec![PendingRollbackEntry {
                                target_root: game_dir.to_path_buf(),
                                backup_root: client_backup.clone(),
                                actions: client_rb.remaining_actions,
                                rel_paths: Vec::new(),
                            }],
                        };
                        if let Err(marker_err) = persist_pending_rollback(&client_backup, &record) {
                            marker_errors.push(format!(
                                "client marker '{}' write failed: {marker_err}",
                                client_backup.display()
                            ));
                        }
                    }
                }
                if let TufError::SwapFailed {
                    rollback_ok: false,
                    remaining_actions,
                    ..
                } = &err
                {
                    let record = PendingRollbackRecord {
                        schema_version: PENDING_ROLLBACK_SCHEMA_VERSION,
                        reason: format!("catalog swap rollback incomplete: {err}"),
                        entries: vec![PendingRollbackEntry {
                            target_root: catalog_dir.to_path_buf(),
                            backup_root: catalog_backup.clone(),
                            actions: remaining_actions.clone(),
                            rel_paths: Vec::new(),
                        }],
                    };
                    if let Err(marker_err) = persist_pending_rollback(&catalog_backup, &record) {
                        marker_errors.push(format!(
                            "catalog marker '{}' write failed: {marker_err}",
                            catalog_backup.display()
                        ));
                    }
                } else {
                    cleanup_backup_tx_dir(&catalog_backup);
                }
                undo_ownership();
                if !marker_errors.is_empty() {
                    return Err(LauncherError::ProcessFailed(format!(
                        "Catalog swap rollback incomplete ({err}); {}",
                        marker_errors.join("; ")
                    )));
                }
                return Err(err.into());
            }
        }
    } else {
        Vec::new()
    };

    // L08: Roll back BOTH components and ownership if committing metadata fails post-swap.
    if let Err(err) = save_installed_state(
        game_dir,
        &InstalledStateRecord {
            version: manifest.version.clone(),
            updated_at: Utc::now().to_rfc3339(),
            manifest_sha256: manifest_sha.to_string(),
            verified_sha256: all_hashed && options.verify_sha256,
        },
    ) {
        let mut failure_details = Vec::new();
        let mut marker_errors = Vec::new();
        let mut incomplete = false;
        if !catalog_actions.is_empty() {
            let catalog_rb =
                rollback_actions_checked(catalog_dir, &catalog_backup, &catalog_actions);
            if catalog_rb.is_clean() {
                cleanup_backup_tx_dir(&catalog_backup);
            } else {
                incomplete = true;
                for f in &catalog_rb.failures {
                    failure_details.push(format!("catalog/{}: {}", f.rel_path, f.reason));
                }
                let record = PendingRollbackRecord {
                    schema_version: PENDING_ROLLBACK_SCHEMA_VERSION,
                    reason: format!("metadata commit failed ({err}); catalog rollback incomplete"),
                    entries: vec![PendingRollbackEntry {
                        target_root: catalog_dir.to_path_buf(),
                        backup_root: catalog_backup.clone(),
                        actions: catalog_rb.remaining_actions,
                        rel_paths: Vec::new(),
                    }],
                };
                if let Err(marker_err) = persist_pending_rollback(&catalog_backup, &record) {
                    marker_errors.push(format!(
                        "catalog marker '{}' write failed: {marker_err}",
                        catalog_backup.display()
                    ));
                }
            }
        }
        if !client_actions.is_empty() {
            let client_rb = rollback_actions_checked(game_dir, &client_backup, &client_actions);
            if client_rb.is_clean() {
                cleanup_backup_tx_dir(&client_backup);
            } else {
                incomplete = true;
                for f in &client_rb.failures {
                    failure_details.push(format!("client/{}: {}", f.rel_path, f.reason));
                }
                let record = PendingRollbackRecord {
                    schema_version: PENDING_ROLLBACK_SCHEMA_VERSION,
                    reason: format!("metadata commit failed ({err}); client rollback incomplete"),
                    entries: vec![PendingRollbackEntry {
                        target_root: game_dir.to_path_buf(),
                        backup_root: client_backup.clone(),
                        actions: client_rb.remaining_actions,
                        rel_paths: Vec::new(),
                    }],
                };
                if let Err(marker_err) = persist_pending_rollback(&client_backup, &record) {
                    marker_errors.push(format!(
                        "client marker '{}' write failed: {marker_err}",
                        client_backup.display()
                    ));
                }
            }
        }
        undo_ownership();
        if incomplete {
            let mut msg = format!(
                "Update metadata commit failed ({err}); rollback incomplete and backups preserved for recovery: {}",
                failure_details.join("; ")
            );
            if !marker_errors.is_empty() {
                msg.push_str(&format!("; {}", marker_errors.join("; ")));
            }
            return Err(LauncherError::ProcessFailed(msg));
        }
        return Err(err);
    }

    for (owner, written) in [
        (client_owner, &client_entries),
        (catalog_owner, &catalog_entries),
    ] {
        if let Some(owner) = owner {
            owner.finish(
                &manifest.version,
                written,
                options.verify_sha256,
                all_hashed,
            );
        }
    }

    // Clean ONLY this transaction's staging and backup dirs after 100% successful commit.
    let _ = fs::remove_dir_all(game_dir.join(".lh-staging"));
    cleanup_backup_tx_dir(&client_backup);
    if catalog_dir.join(".lh-staging").exists() {
        let _ = fs::remove_dir_all(catalog_dir.join(".lh-staging"));
    }
    cleanup_backup_tx_dir(&catalog_backup);

    on_progress(UpdateProgressPayload {
        phase: UpdatePhase::Ready,
        files_done: delta.len(),
        total_files: delta.len(),
        bytes_done: delta_bytes,
        total_bytes: delta_bytes,
        percent: 100.0,
        speed_mbps: 0.0,
        eta_seconds: None,
        current_file: None,
        paused: false,
    });

    Ok(GameUpdateOutcome {
        version: manifest.version.clone(),
        applied_files: delta.len(),
        downloaded_bytes: delta_bytes,
        mode: effective_mode,
        message: format!(
            "Updated to {} ({} file(s) applied)",
            manifest.version,
            delta.len()
        ),
    })
}

pub fn persist_pending_rollback(
    backup_dir: &Path,
    record: &PendingRollbackRecord,
) -> Result<(), LauncherError> {
    fs::create_dir_all(backup_dir)?;
    let path = backup_dir.join(PENDING_ROLLBACK_FILE);
    let tmp = backup_dir.join(format!("{PENDING_ROLLBACK_FILE}.tmp"));
    let json = serde_json::to_string_pretty(record)?;
    {
        let mut file = File::create(&tmp)?;
        file.write_all(json.as_bytes())?;
        file.sync_all()?;
    }
    if let Err(err) = fs::rename(&tmp, &path) {
        let _ = fs::remove_file(&tmp);
        return Err(err.into());
    }
    Ok(())
}

fn dir_has_non_marker_files(root: &Path, current: &Path) -> std::io::Result<bool> {
    if !current.is_dir() {
        return Ok(false);
    }
    for entry in fs::read_dir(current)? {
        let entry = entry?;
        let p = entry.path();
        if p.is_dir() {
            if dir_has_non_marker_files(root, &p)? {
                return Ok(true);
            }
        } else {
            let is_root_marker =
                current == root && entry.file_name().to_str() == Some(PENDING_ROLLBACK_FILE);
            if !is_root_marker {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

pub fn cleanup_backup_tx_dir(tx_dir: &Path) {
    if tx_dir.exists() {
        let _ = fs::remove_dir_all(tx_dir);
    }
    if let Some(parent) = tx_dir.parent() {
        if parent.file_name().and_then(|n| n.to_str()) == Some(".lh-backup")
            && parent.is_dir()
            && fs::read_dir(parent).is_ok_and(|mut it| it.next().is_none())
        {
            let _ = fs::remove_dir(parent);
        }
    }
}

/// Retries any unfinished rollback transactions stored under `<root_dir>/.lh-backup/*/pending-rollback.json`.
/// Fails closed if any backup directory lacks a marker or if any marker/file cannot be recovered cleanly.
/// Never deletes backup files that could not be restored cleanly.
pub fn recover_pending_rollbacks(root_dir: &Path) -> Result<usize, LauncherError> {
    let backup_parent = root_dir.join(".lh-backup");
    if !backup_parent.is_dir() {
        return Ok(0);
    }
    let mut recovered_count = 0_usize;
    let mut still_pending = Vec::new();
    for entry in fs::read_dir(&backup_parent)? {
        let entry = entry?;
        let tx_dir = entry.path();
        if !tx_dir.is_dir() {
            continue;
        }
        let marker = tx_dir.join(PENDING_ROLLBACK_FILE);
        if !marker.is_file() {
            match dir_has_non_marker_files(&tx_dir, &tx_dir) {
                Ok(false) => {
                    cleanup_backup_tx_dir(&tx_dir);
                    continue;
                }
                Ok(true) => {
                    still_pending.push(format!(
                        "{} (unmarked backup directory contains files; refusing to delete or continue)",
                        tx_dir.display()
                    ));
                    continue;
                }
                Err(err) => {
                    still_pending.push(format!(
                        "{} (failed to inspect backup directory: {err})",
                        tx_dir.display()
                    ));
                    continue;
                }
            }
        }
        let raw = fs::read_to_string(&marker)?;
        let record: PendingRollbackRecord = serde_json::from_str(&raw).map_err(|e| {
            LauncherError::SchemaInvalid(format!(
                "Corrupt pending rollback record '{}': {e}",
                marker.display()
            ))
        })?;
        let mut remaining_entries = Vec::new();
        let mut tx_errors = Vec::new();
        let mut tx_backup_roots = Vec::new();
        if record.entries.is_empty() {
            match dir_has_non_marker_files(&tx_dir, &tx_dir) {
                Ok(false) => {}
                Ok(true) => {
                    tx_errors.push(
                        "marker has no entries but backup directory still contains files"
                            .to_string(),
                    );
                }
                Err(err) => {
                    tx_errors.push(format!("failed to inspect backup directory: {err}"));
                }
            }
        }
        for item in record.entries {
            let actions = item.effective_actions();
            if actions.is_empty() {
                match dir_has_non_marker_files(&item.backup_root, &item.backup_root) {
                    Ok(false) => {
                        tx_backup_roots.push(item.backup_root);
                    }
                    Ok(true) => {
                        tx_errors.push(format!(
                            "empty rollback action list while '{}' still contains backup files",
                            item.backup_root.display()
                        ));
                        remaining_entries.push(item);
                    }
                    Err(err) => {
                        tx_errors.push(format!(
                            "failed to inspect backup root '{}': {err}",
                            item.backup_root.display()
                        ));
                        remaining_entries.push(item);
                    }
                }
                continue;
            }
            let report = rollback_actions_checked(&item.target_root, &item.backup_root, &actions);
            if report.is_clean() {
                tx_backup_roots.push(item.backup_root);
            } else {
                for f in &report.failures {
                    tx_errors.push(format!("{}: {}", f.rel_path, f.reason));
                }
                remaining_entries.push(PendingRollbackEntry {
                    target_root: item.target_root,
                    backup_root: item.backup_root,
                    actions: report.remaining_actions,
                    rel_paths: Vec::new(),
                });
            }
        }
        if remaining_entries.is_empty() && tx_errors.is_empty() {
            for br in tx_backup_roots {
                cleanup_backup_tx_dir(&br);
            }
            cleanup_backup_tx_dir(&tx_dir);
            recovered_count += 1;
        } else {
            if !remaining_entries.is_empty() {
                if let Err(marker_err) = persist_pending_rollback(
                    &tx_dir,
                    &PendingRollbackRecord {
                        schema_version: PENDING_ROLLBACK_SCHEMA_VERSION,
                        reason: record.reason,
                        entries: remaining_entries,
                    },
                ) {
                    tx_errors.push(format!(
                        "failed to update pending rollback marker: {marker_err}"
                    ));
                }
            }
            still_pending.push(format!("{} ({})", tx_dir.display(), tx_errors.join("; ")));
        }
    }
    if !still_pending.is_empty() {
        return Err(LauncherError::ProcessFailed(format!(
            "Unfinished update rollback still blocked; backups preserved: {}",
            still_pending.join(" | ")
        )));
    }
    if fs::read_dir(&backup_parent).is_ok_and(|mut it| it.next().is_none()) {
        let _ = fs::remove_dir(&backup_parent);
    }
    Ok(recovered_count)
}

fn dir_size_and_files(
    root: &Path,
    current: &Path,
    files: &mut Vec<PathBuf>,
) -> Result<u64, LauncherError> {
    let mut total: u64 = 0;
    for entry in fs::read_dir(current)? {
        let entry = entry?;
        let p = entry.path();
        let meta = fs::symlink_metadata(&p)?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            total = total.saturating_add(dir_size_and_files(root, &p, files)?);
        } else if meta.is_file() {
            total = total.saturating_add(meta.len());
            if let Ok(rel) = p.strip_prefix(root) {
                files.push(rel.to_path_buf());
            }
        }
    }
    Ok(total)
}

pub fn normalize_dir_for_compare(path: &Path) -> String {
    let mut s = path.to_string_lossy().replace('/', "\\");
    // Preserve drive roots such as "C:\" while trimming redundant trailing separators.
    while s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    if s.len() == 2 && s.ends_with(':') {
        s.push('\\');
    }
    #[cfg(windows)]
    {
        s.to_lowercase()
    }
    #[cfg(not(windows))]
    {
        s
    }
}

/// Computes the updated `catalog_dir` when `game_dir` changes or moves.
/// - Nested catalogs under `old_game_dir` are rebased cleanly under `new_game_dir`.
/// - Independent external catalogs that already exist outside `old_game_dir` are preserved.
/// - Empty or missing catalogs fall back to `<new_game_dir>/catalog` when it exists.
pub fn compute_rebased_catalog_dir(
    old_game_dir: &Path,
    new_game_dir: &Path,
    old_catalog_dir: &Path,
) -> PathBuf {
    let old_cat_raw = old_catalog_dir.to_string_lossy();
    if old_cat_raw.trim().is_empty() {
        let candidate = new_game_dir.join("catalog");
        return if candidate.is_dir() {
            candidate
        } else {
            old_catalog_dir.to_path_buf()
        };
    }

    let old_game_norm = normalize_dir_for_compare(old_game_dir);
    let old_cat_norm = normalize_dir_for_compare(old_catalog_dir);
    let old_game_prefix = if old_game_norm.ends_with('\\') {
        old_game_norm.clone()
    } else {
        format!("{old_game_norm}\\")
    };

    if old_cat_norm == old_game_norm {
        return new_game_dir.to_path_buf();
    }
    if old_cat_norm.starts_with(&old_game_prefix) {
        let old_cat_clean = old_catalog_dir.to_string_lossy().replace('/', "\\");
        let rel_start = old_game_prefix.len();
        if rel_start <= old_cat_clean.len() {
            let suffix = old_cat_clean[rel_start..].trim_matches('\\');
            if !suffix.is_empty() {
                return new_game_dir.join(suffix);
            }
        }
        return new_game_dir.join("catalog");
    }

    // Independent external catalog: preserve if it still exists.
    if old_catalog_dir.is_dir() {
        return old_catalog_dir.to_path_buf();
    }
    let candidate = new_game_dir.join("catalog");
    if candidate.is_dir() {
        candidate
    } else {
        old_catalog_dir.to_path_buf()
    }
}

fn dir_is_empty(path: &Path) -> Result<bool, std::io::Error> {
    let mut entries = fs::read_dir(path)?;
    Ok(entries.next().is_none())
}

pub fn move_install_directory(
    from_dir: &Path,
    to_dir: &Path,
    managed_running: bool,
    on_progress: Option<&dyn Fn(UpdateProgressPayload)>,
) -> Result<u64, LauncherError> {
    move_install_directory_with_commit(from_dir, to_dir, managed_running, on_progress, |_| Ok(()))
}

/// Safely moves `from_dir` to `to_dir` without overwriting any existing files.
/// Runs `on_commit(to_dir)` after placement; if `on_commit` fails, rolls back to `from_dir`
/// (same-volume rename) or removes the copied destination while keeping `from_dir` intact.
pub fn move_install_directory_with_commit<F>(
    from_dir: &Path,
    to_dir: &Path,
    managed_running: bool,
    on_progress: Option<&dyn Fn(UpdateProgressPayload)>,
    on_commit: F,
) -> Result<u64, LauncherError>
where
    F: FnOnce(&Path) -> Result<(), LauncherError>,
{
    ensure_no_conflicting_processes(managed_running)?;

    if !from_dir.is_dir() {
        return Err(LauncherError::InvalidPath(format!(
            "Source directory does not exist: {}",
            from_dir.display()
        )));
    }
    if is_hard_blocklisted_path(from_dir) || is_hard_blocklisted_path(to_dir) {
        return Err(LauncherError::InvalidPath(
            "Cannot move from or into a protected/blocklisted directory".to_string(),
        ));
    }

    let from_norm = normalize_dir_for_compare(from_dir);
    let to_norm = normalize_dir_for_compare(to_dir);
    if from_norm == to_norm {
        return Ok(0);
    }
    let from_prefix = if from_norm.ends_with('\\') {
        from_norm.clone()
    } else {
        format!("{from_norm}\\")
    };
    if to_norm.starts_with(&from_prefix) {
        return Err(LauncherError::InvalidPath(
            "Destination cannot be inside the source directory".to_string(),
        ));
    }

    // Refuse to overwrite or merge into any existing file or non-empty directory.
    let mut removed_empty_dest = false;
    if to_dir.exists() {
        if to_dir.is_file() {
            return Err(LauncherError::InvalidPath(format!(
                "Destination path is an existing file: {}",
                to_dir.display()
            )));
        }
        if to_dir.is_dir() && !dir_is_empty(to_dir)? {
            return Err(LauncherError::InvalidPath(format!(
                "Destination directory is not empty: {}. Choose a new or empty folder.",
                to_dir.display()
            )));
        }
        // Empty directory: remove briefly so atomic rename can claim the path cleanly.
        if to_dir.is_dir() {
            fs::remove_dir(to_dir)?;
            removed_empty_dest = true;
        }
    }

    let restore_empty_dest = |removed: bool| {
        if removed && !to_dir.exists() {
            let _ = fs::create_dir(to_dir);
        }
    };

    let mut files = Vec::new();
    let total_bytes = match dir_size_and_files(from_dir, from_dir, &mut files) {
        Ok(b) => b,
        Err(e) => {
            restore_empty_dest(removed_empty_dest);
            return Err(e);
        }
    };
    let total_files = files.len();
    if let Err(e) = ensure_sufficient_disk_space(to_dir, total_bytes) {
        restore_empty_dest(removed_empty_dest);
        return Err(e);
    }

    if let Some(parent) = to_dir.parent() {
        if let Err(e) = fs::create_dir_all(parent) {
            restore_empty_dest(removed_empty_dest);
            return Err(e.into());
        }
    }

    // Fast path: same-volume atomic rename.
    if fs::rename(from_dir, to_dir).is_ok() {
        if let Err(err) = on_commit(to_dir) {
            // Roll back atomic rename so the original path stays intact.
            let _ = fs::rename(to_dir, from_dir);
            restore_empty_dest(removed_empty_dest);
            return Err(err);
        }
        note_moved_game(to_dir);
        if let Some(cb) = on_progress {
            cb(UpdateProgressPayload {
                phase: UpdatePhase::Ready,
                files_done: total_files,
                total_files,
                bytes_done: total_bytes,
                total_bytes,
                percent: 100.0,
                speed_mbps: 0.0,
                eta_seconds: None,
                current_file: None,
                paused: false,
            });
        }
        return Ok(total_bytes);
    }

    // Cross-volume fallback: copy + SHA-256 verify into a sibling staging directory
    // on the destination volume, then atomically rename staging -> destination.
    let staging_name = format!(
        ".lh-move-staging-{}-{}",
        std::process::id(),
        Uuid::new_v4().simple()
    );
    let staging_dir = to_dir
        .parent()
        .map(|p| p.join(&staging_name))
        .unwrap_or_else(|| PathBuf::from(format!("{}.{}", to_dir.display(), staging_name)));
    if let Err(e) = fs::create_dir_all(&staging_dir) {
        restore_empty_dest(removed_empty_dest);
        return Err(e.into());
    }

    let mut copied_bytes: u64 = 0;
    let copy_result: Result<(), LauncherError> = (|| {
        for (idx, rel) in files.iter().enumerate() {
            let src = from_dir.join(rel);
            let dst = staging_dir.join(rel);
            if let Some(parent) = dst.parent() {
                fs::create_dir_all(parent)?;
            }
            let src_sha = compute_file_sha256(&src)?;
            let len = fs::copy(&src, &dst)?;
            let dst_sha = compute_file_sha256(&dst)?;
            if src_sha != dst_sha {
                return Err(LauncherError::Tuf(lh_tuf_core::TufError::Sha256Mismatch {
                    path: rel.to_string_lossy().to_string(),
                    expected: src_sha,
                    actual: dst_sha,
                }));
            }
            copied_bytes = copied_bytes.saturating_add(len);
            if let Some(cb) = on_progress {
                let pct = if total_bytes > 0 {
                    ((copied_bytes as f64 / total_bytes as f64) * 100.0).min(100.0) as f32
                } else {
                    100.0
                };
                cb(UpdateProgressPayload {
                    phase: UpdatePhase::Applying,
                    files_done: idx + 1,
                    total_files,
                    bytes_done: copied_bytes,
                    total_bytes,
                    percent: pct,
                    speed_mbps: 0.0,
                    eta_seconds: None,
                    current_file: Some(rel.to_string_lossy().to_string()),
                    paused: false,
                });
            }
        }
        Ok(())
    })();

    if let Err(err) = copy_result {
        let _ = fs::remove_dir_all(&staging_dir);
        restore_empty_dest(removed_empty_dest);
        return Err(err);
    }

    // Verify staged file count matches source snapshot before placement.
    let mut staged_files = Vec::new();
    if let Err(err) = dir_size_and_files(&staging_dir, &staging_dir, &mut staged_files) {
        let _ = fs::remove_dir_all(&staging_dir);
        restore_empty_dest(removed_empty_dest);
        return Err(err);
    }
    if staged_files.len() != files.len() {
        let _ = fs::remove_dir_all(&staging_dir);
        restore_empty_dest(removed_empty_dest);
        return Err(LauncherError::ProcessFailed(format!(
            "Staged move verification failed: expected {} file(s), found {}",
            files.len(),
            staged_files.len()
        )));
    }

    if let Err(err) = fs::rename(&staging_dir, to_dir) {
        let _ = fs::remove_dir_all(&staging_dir);
        restore_empty_dest(removed_empty_dest);
        return Err(err.into());
    }

    if let Err(err) = on_commit(to_dir) {
        let _ = fs::remove_dir_all(to_dir);
        restore_empty_dest(removed_empty_dest);
        return Err(err);
    }

    // Safe to remove source only after 100% copy, hash check, placement, and config commit succeeded.
    if let Err(err) = fs::remove_dir_all(from_dir) {
        note_moved_game(to_dir);
        return Err(LauncherError::ProcessFailed(format!(
            "Game moved and verified at {}, but failed to remove old directory {}: {err}",
            to_dir.display(),
            from_dir.display()
        )));
    }
    note_moved_game(to_dir);
    Ok(copied_bytes)
}

#[cfg(test)]
mod move_tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn move_install_directory_rejects_existing_non_empty_destination_without_overwrite() {
        let tmp = TempDir::new().expect("tempdir");
        let src = tmp.path().join("game");
        let dst = tmp.path().join("existing");
        fs::create_dir_all(src.join("catalog")).expect("mkdir src");
        fs::create_dir_all(&dst).expect("mkdir dst");
        fs::write(src.join("notes.txt"), b"source-fixture").expect("write src");
        fs::write(src.join("catalog").join("manifest.txt"), b"cat").expect("write cat");
        fs::write(dst.join("notes.txt"), b"dest-fixture").expect("write dst");

        let res = move_install_directory(&src, &dst, false, None);
        assert!(res.is_err(), "moving into non-empty destination must fail");
        assert_eq!(
            fs::read_to_string(dst.join("notes.txt")).expect("read dst"),
            "dest-fixture",
            "destination file must not be overwritten"
        );
        assert!(src.join("notes.txt").is_file(), "source must remain intact");
        assert!(
            src.join("catalog").join("manifest.txt").is_file(),
            "source catalog must remain intact"
        );
    }

    #[test]
    fn move_install_directory_rejects_descendant_even_with_trailing_slash() {
        let tmp = TempDir::new().expect("tempdir");
        let src = tmp.path().join("game");
        fs::create_dir_all(&src).expect("mkdir src");
        fs::write(src.join("a.txt"), b"1").expect("write");
        let src_with_slash = PathBuf::from(format!("{}\\", src.display()));
        let dst_inside = src.join("sub");

        let res = move_install_directory(&src_with_slash, &dst_inside, false, None);
        assert!(
            res.is_err(),
            "moving into descendant dir with trailing slash must fail"
        );
        assert!(src.join("a.txt").is_file());
    }

    #[test]
    fn compute_rebased_catalog_dir_handles_nested_external_and_missing_catalogs() {
        let tmp = TempDir::new().expect("tempdir");
        let old_game = tmp.path().join("old_game");
        let new_game = tmp.path().join("new_game");
        let ext_cat = tmp.path().join("external_catalog");
        fs::create_dir_all(old_game.join("catalog")).expect("mkdir");
        fs::create_dir_all(new_game.join("catalog")).expect("mkdir");
        fs::create_dir_all(&ext_cat).expect("mkdir ext");

        // Nested catalog rebases under new_game
        assert_eq!(
            compute_rebased_catalog_dir(&old_game, &new_game, &old_game.join("catalog")),
            new_game.join("catalog")
        );
        // Existing independent external catalog is preserved
        assert_eq!(
            compute_rebased_catalog_dir(&old_game, &new_game, &ext_cat),
            ext_cat
        );
        // Empty catalog falls back to new_game/catalog when present
        assert_eq!(
            compute_rebased_catalog_dir(&old_game, &new_game, Path::new("")),
            new_game.join("catalog")
        );
    }

    #[test]
    fn move_install_directory_with_commit_rolls_back_on_commit_error() {
        let tmp = TempDir::new().expect("tempdir");
        let src = tmp.path().join("game");
        let dst = tmp.path().join("moved");
        fs::create_dir_all(src.join("catalog")).expect("mkdir");
        fs::write(src.join("notes.txt"), b"original").expect("write");

        let err = move_install_directory_with_commit(&src, &dst, false, None, |_| {
            Err(LauncherError::Other(
                "simulated config write failure".into(),
            ))
        })
        .expect_err("commit failure must fail move");
        assert!(err.to_string().contains("config write failure"));
        assert!(
            src.join("notes.txt").is_file(),
            "source must be restored on commit failure"
        );
        assert!(!dst.exists(), "destination must not linger after rollback");
    }

    #[test]
    fn a_stopped_download_does_not_mark_the_game_as_broken() {
        use LauncherState::{Corrupted, NotInstalled, Ready, UpdateAvailable};
        let swap = |rollback_ok| {
            LauncherError::Tuf(TufError::SwapFailed {
                path: "a".into(),
                rollback_ok,
                remaining_actions: Vec::new(),
                rollback_failures: Vec::new(),
                source: std::io::Error::other("locked"),
            })
        };
        let offline = LauncherError::Network("timed out".into());
        let full = LauncherError::InsufficientDiskSpace {
            required_bytes: 2,
            available_bytes: 1,
        };
        for err in [
            &offline,
            &full,
            &LauncherError::DownloadCancelled,
            &swap(true),
        ] {
            for state in [Ready, NotInstalled, UpdateAvailable] {
                assert_eq!(state_after_failed_update(state, err), state, "{err}");
            }
            // The button then continues the download instead of searching the PC for a game.
            assert_eq!(state_after_failed_update(Corrupted, err), UpdateAvailable);
        }
        assert_eq!(state_after_failed_update(Ready, &swap(false)), Corrupted);
    }
}
