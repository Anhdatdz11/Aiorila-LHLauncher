use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zip::ZipArchive;

use lh_tuf_core::{
    atomic_swap_with_rollback_tracked, compute_bytes_sha256, compute_file_sha256,
    is_valid_sha256_hex, rollback_actions_checked, validate_manifest_rel_path,
    validate_no_duplicate_version_segment, BackendChannelManifest, BackendInstalledStateRecord,
    BackendRuntimePackage, Changelog, InstalledRuntimeRecord, PackagedFileEntryRaw,
    PendingRollbackEntry, PendingRollbackRecord, RollbackAction, SwapFaultHook, TufError,
    PENDING_ROLLBACK_SCHEMA_VERSION,
};

use crate::download_engine::{
    download_file_with_resume_retry_fallback, BandwidthLimiter, DownloadControl, DownloadOptions,
    UpdatePhase, UpdateProgressPayload,
};
use crate::error::LauncherError;
use crate::game_updater::{
    cleanup_backup_tx_dir, fetch_verified_json_with_policy, persist_pending_rollback,
    recover_pending_rollbacks, FetchRetryPolicy,
};
use crate::localplay::{is_localplay_ready, is_workspace_localplay};
use crate::ownership::{record_backend, record_backend_archives};
use crate::settings::{is_hard_blocklisted_path, LauncherConfig};
use crate::system_guard::{ensure_no_conflicting_processes, ensure_sufficient_disk_space};

pub const BACKEND_INSTALLED_STATE_FILE: &str = ".lh-backend-installed.json";

/// Holds a complete copy of the version that was installed before the current one, so the player
/// can go back to it without a network connection.
pub const BACKEND_ARCHIVE_DIR: &str = ".lh-versions";

/// The first public backend was released before channels declared their save migration.
const FIRST_RELEASE: (&str, i64) = ("W5.0-BetaTest-1.0", 33);

/// Newest save migration known to `version`, or `None` when that cannot be told.
pub fn save_migration_of(version: &str, declared: Option<i64>) -> Option<i64> {
    declared.or_else(|| (version == FIRST_RELEASE.0).then_some(FIRST_RELEASE.1))
}

/// The only top-level folders a runtime package may write. Player saves, logs and the server
/// binary can therefore never be overwritten by it.
const RUNTIME_FOLDERS: &[&str] = &[
    "broker",
    "control_plane",
    "dispatch",
    "licenses",
    "runtime",
    "sdk_dll",
];

fn default_channel_published() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendUpdateCheckResult {
    pub installed_version: Option<String>,
    pub installed_sha256: Option<String>,
    pub latest_version: String,
    pub update_available: bool,
    pub binary_exists: bool,
    pub filename: String,
    pub size: u64,
    pub sha256: String,
    pub release_notes: Option<String>,
    #[serde(default)]
    pub changelog: Option<Changelog>,
    #[serde(default)]
    pub published_at: Option<String>,
    /// The installed version was withdrawn by the signed channel.
    #[serde(default)]
    pub installed_revoked: bool,
    #[serde(default = "default_channel_published")]
    pub channel_published: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendUpdateOutcome {
    pub version: String,
    pub binary_path: String,
    pub sha256: String,
    pub downloaded: bool,
    pub message: String,
}

/// Resolves a safe writable directory for downloaded `lh-server.exe` updates.
/// Frozen/blocklisted directories (e.g. `OverField-LocalPlay\artifacts\beta1-*`) are NEVER
/// overwritten in place; updates redirect into `<app_data_dir>/backend/`.
pub fn resolve_managed_backend_dir(cfg: &LauncherConfig, app_data_dir: &Path) -> PathBuf {
    let configured = PathBuf::from(cfg.backend_dir.trim());
    if cfg.backend_dir.trim().is_empty() || is_hard_blocklisted_path(&configured) {
        if let Some(root) = cfg
            .install_root
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Path::new(root).join("Backend")
        } else {
            app_data_dir.join("backend")
        }
    } else {
        configured
    }
}

pub fn load_backend_installed_state(backend_dir: &Path) -> Option<BackendInstalledStateRecord> {
    let path = backend_dir.join(BACKEND_INSTALLED_STATE_FILE);
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn save_backend_installed_state(
    backend_dir: &Path,
    record: &BackendInstalledStateRecord,
) -> Result<(), LauncherError> {
    fs::create_dir_all(backend_dir)?;
    let path = backend_dir.join(BACKEND_INSTALLED_STATE_FILE);
    let tmp = backend_dir.join(format!("{BACKEND_INSTALLED_STATE_FILE}.tmp"));
    fs::write(&tmp, serde_json::to_string_pretty(record)?)?;
    fs::rename(&tmp, &path)?;
    Ok(())
}

pub fn validate_backend_manifest_urls(urls: &[String]) -> Result<(), LauncherError> {
    if urls.is_empty() {
        return Err(LauncherError::InvalidPath(
            "backend-stable.json contains no download URLs".to_string(),
        ));
    }
    for raw in urls {
        let trimmed = raw.trim();
        let lower = trimmed.to_ascii_lowercase();
        if trimmed.is_empty() {
            return Err(LauncherError::InvalidPath(
                "backend-stable.json contains an empty URL".to_string(),
            ));
        }
        if lower.contains("api.github.com") {
            return Err(LauncherError::InvalidPath(
                "Direct api.github.com URLs are disallowed; use signed GitHub Releases download URLs"
                    .to_string(),
            ));
        }
    }
    Ok(())
}

pub fn validate_backend_channel_manifest(
    manifest: &BackendChannelManifest,
) -> Result<(), LauncherError> {
    if manifest.schema_version != 1 {
        return Err(LauncherError::SchemaInvalid(format!(
            "Unsupported backend manifest schema_version: {}",
            manifest.schema_version
        )));
    }
    if manifest.version.trim().is_empty() {
        return Err(LauncherError::SchemaInvalid(
            "backend-stable.json 'version' is empty".to_string(),
        ));
    }
    if !is_safe_version_name(&manifest.version) {
        return Err(LauncherError::SchemaInvalid(
            "backend-stable.json 'version' contains unsupported characters".to_string(),
        ));
    }
    validate_artifact(
        &manifest.version,
        &manifest.filename,
        manifest.size,
        &manifest.sha256,
        &manifest.urls,
    )?;
    if let Some(runtime) = &manifest.runtime {
        validate_artifact(
            &manifest.version,
            &runtime.filename,
            runtime.size,
            &runtime.sha256,
            &runtime.urls,
        )?;
        if runtime.unpacked_size == 0 || runtime.filename.eq_ignore_ascii_case(&manifest.filename) {
            return Err(LauncherError::SchemaInvalid(
                "backend-stable.json 'runtime' is invalid".to_string(),
            ));
        }
    }
    Ok(())
}

/// Versions name a folder in the archive, so they must be a single plain path component.
fn is_safe_version_name(version: &str) -> bool {
    !version.is_empty()
        && version.len() <= 64
        && !version.starts_with('.')
        && !version.ends_with('.')
        && version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

fn validate_artifact(
    version: &str,
    filename: &str,
    size: u64,
    sha256: &str,
    urls: &[String],
) -> Result<(), LauncherError> {
    let _ = validate_manifest_rel_path(filename, Path::new("."))?;
    validate_backend_manifest_urls(urls)?;
    if size == 0 {
        return Err(LauncherError::SchemaInvalid(
            "backend-stable.json 'size' must be greater than 0".to_string(),
        ));
    }
    if !is_valid_sha256_hex(sha256) {
        return Err(LauncherError::SchemaInvalid(
            "backend-stable.json 'sha256' is invalid or placeholder".to_string(),
        ));
    }
    for url in urls {
        validate_no_duplicate_version_segment(url, version)
            .map_err(|e| LauncherError::SchemaInvalid(e.to_string()))?;
    }
    Ok(())
}

fn file_matches(path: &Path, size: u64, sha256: &str) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() == size)
        && compute_file_sha256(path).is_ok_and(|local| local.eq_ignore_ascii_case(sha256))
}

/// True when the runtime package is installed and every file is still intact.
fn runtime_is_intact(
    runtime: &BackendRuntimePackage,
    state: Option<&BackendInstalledStateRecord>,
    backend_dir: &Path,
) -> bool {
    state
        .and_then(|s| s.runtime.as_ref())
        .is_some_and(|installed| {
            installed.sha256.eq_ignore_ascii_case(&runtime.sha256)
                && runtime_files_match(installed, backend_dir)
        })
}

fn runtime_files_match(installed: &InstalledRuntimeRecord, backend_dir: &Path) -> bool {
    installed
        .files
        .iter()
        .all(|f| file_matches(&backend_dir.join(&f.path), f.size, &f.sha256))
}

/// False when a file of an installed backend package no longer matches what was verified at
/// install time. Such an install must be repaired, never started. Backends that were not
/// installed as a package have no record of their files and are left alone.
pub fn installed_backend_is_intact(binary_path: &Path) -> bool {
    let dir = binary_path.parent().unwrap_or(Path::new(""));
    let Some(state) = load_backend_installed_state(dir) else {
        return true;
    };
    let Some(runtime) = state.runtime.as_ref() else {
        return true;
    };
    compute_file_sha256(binary_path).is_ok_and(|sha| sha.eq_ignore_ascii_case(&state.sha256))
        && runtime_files_match(runtime, dir)
}

/// Extracts a verified runtime package into `dest` and returns the extracted files.
fn extract_runtime(
    archive_path: &Path,
    dest: &Path,
    unpacked_size: u64,
) -> Result<Vec<PackagedFileEntryRaw>, LauncherError> {
    let bad = |msg: String| LauncherError::SchemaInvalid(format!("Backend runtime package: {msg}"));
    let mut archive =
        ZipArchive::new(fs::File::open(archive_path)?).map_err(|e| bad(e.to_string()))?;
    let mut seen = HashSet::new();
    let mut files = Vec::new();
    let mut remaining = unpacked_size;

    for idx in 0..archive.len() {
        let entry = archive.by_index(idx).map_err(|e| bad(e.to_string()))?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        let rel = validate_manifest_rel_path(&name, dest)?;
        let folder = rel
            .components()
            .next()
            .map(|c| c.as_os_str().to_string_lossy().to_string())
            .unwrap_or_default();
        if rel.components().count() < 2 || !RUNTIME_FOLDERS.contains(&folder.as_str()) {
            return Err(bad(format!("unexpected file '{name}'")));
        }
        if !seen.insert(rel.to_string_lossy().to_lowercase()) {
            return Err(bad(format!("duplicate file '{name}'")));
        }

        let out_path = dest.join(&rel);
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = fs::File::create(&out_path)?;
        let written = std::io::copy(&mut entry.take(remaining + 1), &mut out)
            .map_err(|e| bad(format!("{name}: {e}")))?;
        drop(out);
        if written > remaining {
            return Err(bad("larger than declared".to_string()));
        }
        remaining -= written;
        files.push(PackagedFileEntryRaw {
            path: rel.to_string_lossy().replace('\\', "/"),
            size: written,
            sha256: compute_file_sha256(&out_path)?,
        });
    }
    if remaining != 0 {
        return Err(bad("smaller than declared".to_string()));
    }
    Ok(files)
}

/// Points the launcher at a freshly installed backend. A developer workspace keeps its own
/// LocalPlay folder.
pub fn adopt_backend_install(
    cfg: &mut LauncherConfig,
    target_dir: &Path,
    outcome: &BackendUpdateOutcome,
) {
    let dir = target_dir.to_string_lossy().to_string();
    cfg.backend_binary_path = outcome.binary_path.clone();
    if !is_workspace_localplay(&cfg.localplay_dir) && is_localplay_ready(&dir) {
        cfg.localplay_dir = dir.clone();
    }
    cfg.backend_dir = dir;
}

/// Computes a composite digest covering both `lh-server.exe` and optional `backend-runtime.zip`
/// so runtime-only equivocation at the same `release_sequence` is rejected (U01).
pub fn backend_content_digest(server_sha256: &str, runtime_sha256: Option<&str>) -> String {
    match runtime_sha256 {
        Some(rt) if !rt.trim().is_empty() => {
            let combined = format!(
                "{}:{}",
                server_sha256.trim().to_ascii_lowercase(),
                rt.trim().to_ascii_lowercase()
            );
            compute_bytes_sha256(combined.as_bytes())
        }
        _ => server_sha256.trim().to_ascii_lowercase(),
    }
}

/// Downloads and verifies the signed backend channel.
pub async fn fetch_backend_channel(
    client: &reqwest::Client,
    channel_url: &str,
    pubkey: &[u8; 32],
    policy: FetchRetryPolicy,
) -> Result<BackendChannelManifest, LauncherError> {
    let (manifest, _) = fetch_verified_json_with_policy::<BackendChannelManifest>(
        client,
        channel_url,
        pubkey,
        policy,
    )
    .await?;
    validate_backend_channel_manifest(&manifest)?;
    Ok(manifest)
}

pub async fn check_backend_update(
    client: &reqwest::Client,
    channel_url: &str,
    pubkey: &[u8; 32],
    current_binary_path: &Path,
    localplay_dir: &str,
) -> Result<(BackendUpdateCheckResult, BackendChannelManifest), LauncherError> {
    let manifest =
        fetch_backend_channel(client, channel_url, pubkey, FetchRetryPolicy::default()).await?;
    let result = evaluate_backend_update(&manifest, current_binary_path, localplay_dir)?;
    Ok((result, manifest))
}

/// Compares the installed backend with an already verified channel manifest.
pub fn evaluate_backend_update(
    manifest: &BackendChannelManifest,
    current_binary_path: &Path,
    localplay_dir: &str,
) -> Result<BackendUpdateCheckResult, LauncherError> {
    let binary_exists = current_binary_path.is_file();
    let installed_sha256 = if binary_exists {
        compute_file_sha256(current_binary_path).ok()
    } else {
        None
    };
    let backend_dir = current_binary_path.parent().unwrap_or(Path::new(""));
    let state = load_backend_installed_state(backend_dir);

    let cand_digest = backend_content_digest(
        &manifest.sha256,
        manifest.runtime.as_ref().map(|r| r.sha256.as_str()),
    );
    let inst_digest = state
        .as_ref()
        .map(|s| backend_content_digest(&s.sha256, s.runtime.as_ref().map(|r| r.sha256.as_str())));
    lh_tuf_core::validate_freshness_policy(
        manifest.schema_version,
        &manifest.version,
        &cand_digest,
        manifest.release_sequence,
        manifest.expires_at.as_deref(),
        manifest.min_launcher_version.as_deref(),
        Some(env!("CARGO_PKG_VERSION")),
        state.as_ref().map(|s| s.version.as_str()),
        inst_digest.as_deref(),
        state.as_ref().and_then(|s| s.release_sequence),
        Utc::now().timestamp(),
        // A withdrawn release may be replaced by an older one.
        state
            .as_ref()
            .is_some_and(|s| manifest.is_revoked(&s.version)),
    )
    .map_err(|e| LauncherError::SchemaInvalid(e.to_string()))?;

    let size_matches = fs::metadata(current_binary_path)
        .map(|m| m.len() == manifest.size)
        .unwrap_or(false);
    let sha_matches = installed_sha256
        .as_deref()
        .is_some_and(|local| local.eq_ignore_ascii_case(&manifest.sha256));
    let runtime_ready = manifest.runtime.as_ref().is_none_or(|runtime| {
        is_workspace_localplay(localplay_dir)
            || (is_localplay_ready(localplay_dir)
                && runtime_is_intact(runtime, state.as_ref(), backend_dir))
    });
    let update_available = !binary_exists || !size_matches || !sha_matches || !runtime_ready;

    Ok(BackendUpdateCheckResult {
        installed_revoked: state
            .as_ref()
            .is_some_and(|s| manifest.is_revoked(&s.version)),
        installed_version: state.map(|s| s.version),
        installed_sha256,
        latest_version: manifest.version.clone(),
        update_available,
        binary_exists,
        filename: manifest.filename.clone(),
        size: manifest.size + manifest.runtime.as_ref().map_or(0, |r| r.size),
        sha256: manifest.sha256.clone(),
        release_notes: manifest.release_notes.clone(),
        changelog: manifest.changelog.clone(),
        published_at: manifest.published_at.clone(),
        channel_published: true,
    })
}

pub fn unreleased_backend_check_result(current_binary_path: &Path) -> BackendUpdateCheckResult {
    let binary_exists = current_binary_path.is_file();
    let installed_sha256 = if binary_exists {
        compute_file_sha256(current_binary_path).ok()
    } else {
        None
    };
    let installed_version = current_binary_path
        .parent()
        .and_then(load_backend_installed_state)
        .map(|s| s.version);
    BackendUpdateCheckResult {
        installed_version,
        installed_sha256,
        latest_version: String::new(),
        update_available: false,
        binary_exists,
        filename: "lh-server.exe".to_string(),
        size: 0,
        sha256: String::new(),
        release_notes: None,
        changelog: None,
        published_at: None,
        installed_revoked: false,
        channel_published: false,
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn apply_backend_update(
    client: &reqwest::Client,
    manifest: &BackendChannelManifest,
    target_backend_dir: &Path,
    managed_running: bool,
    options: DownloadOptions,
    limiter: &BandwidthLimiter,
    control: &DownloadControl,
    on_progress: Arc<dyn Fn(UpdateProgressPayload) + Send + Sync>,
    fault_hook: Option<SwapFaultHook<'_>>,
) -> Result<BackendUpdateOutcome, LauncherError> {
    install_backend_release(
        client,
        manifest,
        target_backend_dir,
        managed_running,
        false,
        options,
        limiter,
        control,
        on_progress,
        fault_hook,
    )
    .await
}

/// Installs `manifest`. `allow_downgrade` is only for a version the player picked themselves; the
/// channel can never use it to push an older release.
#[allow(clippy::too_many_arguments)]
pub async fn install_backend_release(
    client: &reqwest::Client,
    manifest: &BackendChannelManifest,
    target_backend_dir: &Path,
    managed_running: bool,
    allow_downgrade: bool,
    options: DownloadOptions,
    limiter: &BandwidthLimiter,
    control: &DownloadControl,
    on_progress: Arc<dyn Fn(UpdateProgressPayload) + Send + Sync>,
    fault_hook: Option<SwapFaultHook<'_>>,
) -> Result<BackendUpdateOutcome, LauncherError> {
    if is_hard_blocklisted_path(target_backend_dir) {
        return Err(LauncherError::InvalidPath(
            "Refusing to overwrite backend inside a protected/blocklisted directory".to_string(),
        ));
    }

    let _transfer = lh_tuf_core::activity::Transfer::begin();
    ensure_no_conflicting_processes(managed_running)?;
    validate_backend_channel_manifest(manifest)?;

    // L08: Complete any unfinished backend rollback BEFORE touching live files.
    recover_pending_rollbacks(target_backend_dir)?;

    // Backend updates ALWAYS enforce SHA-256 verification (never bypassed by DevMode).
    let mut options = options;
    options.verify_sha256 = true;

    let rel_file = validate_manifest_rel_path(&manifest.filename, target_backend_dir)?;
    fs::create_dir_all(target_backend_dir)?;

    let target_file = target_backend_dir.join(&rel_file);
    let previous = load_backend_installed_state(target_backend_dir);
    let cand_digest = backend_content_digest(
        &manifest.sha256,
        manifest.runtime.as_ref().map(|r| r.sha256.as_str()),
    );
    let inst_digest = previous
        .as_ref()
        .map(|s| backend_content_digest(&s.sha256, s.runtime.as_ref().map(|r| r.sha256.as_str())));
    lh_tuf_core::validate_freshness_policy(
        manifest.schema_version,
        &manifest.version,
        &cand_digest,
        manifest.release_sequence,
        manifest.expires_at.as_deref(),
        manifest.min_launcher_version.as_deref(),
        Some(env!("CARGO_PKG_VERSION")),
        previous.as_ref().map(|s| s.version.as_str()),
        inst_digest.as_deref(),
        previous.as_ref().and_then(|s| s.release_sequence),
        Utc::now().timestamp(),
        allow_downgrade,
    )
    .map_err(|e| LauncherError::SchemaInvalid(e.to_string()))?;
    let server_current = file_matches(&target_file, manifest.size, &manifest.sha256);
    let wanted_runtime = manifest
        .runtime
        .as_ref()
        .filter(|r| !runtime_is_intact(r, previous.as_ref(), target_backend_dir));
    let previous_sequence = previous.as_ref().and_then(|s| s.release_sequence);
    let record = |runtime| BackendInstalledStateRecord {
        version: manifest.version.clone(),
        filename: manifest.filename.clone(),
        sha256: manifest.sha256.clone(),
        updated_at: Utc::now().to_rfc3339(),
        // After a chosen downgrade the old release's own number counts, or the next check would
        // see one number with two contents and refuse every later update.
        release_sequence: if allow_downgrade {
            manifest.release_sequence
        } else {
            manifest.release_sequence.or(previous_sequence)
        },
        published_at: manifest.published_at.clone(),
        runtime,
        save_migration: save_migration_of(&manifest.version, manifest.save_migration),
        changelog: manifest.changelog.clone(),
    };
    let previous_runtime = previous.as_ref().and_then(|s| s.runtime.clone());

    if server_current && wanted_runtime.is_none() {
        let state = record(previous_runtime);
        save_backend_installed_state(target_backend_dir, &state)?;
        record_backend(target_backend_dir, &state, manifest.size, false, false);
        return Ok(BackendUpdateOutcome {
            version: manifest.version.clone(),
            binary_path: target_file.to_string_lossy().to_string(),
            sha256: manifest.sha256.clone(),
            downloaded: false,
            message: format!("Backend already up to date ({})", manifest.version),
        });
    }

    struct Artifact<'a> {
        name: &'a str,
        size: u64,
        sha256: &'a str,
        urls: &'a [String],
    }
    let mut artifacts = Vec::new();
    if let Some(r) = wanted_runtime {
        artifacts.push(Artifact {
            name: &r.filename,
            size: r.size,
            sha256: &r.sha256,
            urls: &r.urls,
        });
    }
    if !server_current {
        artifacts.push(Artifact {
            name: &manifest.filename,
            size: manifest.size,
            sha256: &manifest.sha256,
            urls: &manifest.urls,
        });
    }

    let total_bytes: u64 = artifacts.iter().map(|a| a.size).sum();
    let total_files = artifacts.len();
    ensure_sufficient_disk_space(
        target_backend_dir,
        total_bytes + wanted_runtime.map_or(0, |r| r.unpacked_size),
    )?;

    let tx_id = Uuid::new_v4().simple().to_string();
    let staging_root = target_backend_dir.join(".lh-staging");
    let staging_dir = staging_root.join("backend");
    let extract_dir = staging_root.join(format!("tx-{tx_id}"));
    let backup_dir = target_backend_dir.join(".lh-backup").join(&tx_id);
    fs::create_dir_all(&staging_dir)?;
    fs::create_dir_all(&extract_dir)?;

    let progress_bytes = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let started = std::time::Instant::now();
    let payload =
        move |phase, files_done, bytes_done, percent, current_file| UpdateProgressPayload {
            phase,
            files_done,
            total_files,
            bytes_done,
            total_bytes,
            percent,
            speed_mbps: 0.0,
            eta_seconds: None,
            current_file,
            paused: false,
        };

    let staged: Result<_, LauncherError> = async {
        for (files_done, artifact) in artifacts.iter().enumerate() {
            let staged_file = staging_dir.join(artifact.name);
            let name = artifact.name.to_string();
            let before = progress_bytes.load(std::sync::atomic::Ordering::Relaxed);
            on_progress(payload(
                UpdatePhase::Downloading,
                files_done,
                before,
                (before as f64 / total_bytes as f64 * 100.0).min(100.0) as f32,
                Some(name.clone()),
            ));

            let cb = on_progress.clone();
            let counter = progress_bytes.clone();
            download_file_with_resume_retry_fallback(
                client,
                artifact.urls,
                &staged_file,
                artifact.size,
                artifact.sha256,
                options,
                limiter,
                control,
                Arc::new(move |delta| {
                    let done =
                        counter.fetch_add(delta, std::sync::atomic::Ordering::Relaxed) + delta;
                    let speed_bps = done as f64 / started.elapsed().as_secs_f64().max(0.05);
                    cb(UpdateProgressPayload {
                        speed_mbps: (speed_bps / (1024.0 * 1024.0)) as f32,
                        eta_seconds: (speed_bps > 1.0 && total_bytes > done)
                            .then(|| ((total_bytes - done) as f64 / speed_bps).ceil() as u32),
                        ..payload(
                            UpdatePhase::Downloading,
                            files_done,
                            done,
                            (done as f64 / total_bytes as f64 * 100.0).min(100.0) as f32,
                            Some(name.clone()),
                        )
                    });
                }),
            )
            .await?;

            // Mandatory size & SHA-256 gate before anything is extracted or swapped into place.
            if !file_matches(&staged_file, artifact.size, artifact.sha256) {
                let actual = compute_file_sha256(&staged_file).unwrap_or_default();
                let _ = fs::remove_file(&staged_file);
                return Err(LauncherError::Tuf(TufError::Sha256Mismatch {
                    path: artifact.name.to_string(),
                    expected: artifact.sha256.to_string(),
                    actual,
                }));
            }
        }

        on_progress(payload(
            UpdatePhase::Applying,
            total_files,
            total_bytes,
            98.0,
            Some(manifest.filename.clone()),
        ));

        let mut swap: Vec<PathBuf> = Vec::new();
        let mut runtime_record = previous_runtime.clone();
        if let Some(r) = wanted_runtime {
            let files = extract_runtime(
                &staging_dir.join(&r.filename),
                &extract_dir,
                r.unpacked_size,
            )?;
            swap.extend(files.iter().map(|f| PathBuf::from(&f.path)));
            runtime_record = Some(InstalledRuntimeRecord {
                sha256: r.sha256.clone(),
                files,
            });
        }
        if !server_current {
            let staged_server = extract_dir.join(&rel_file);
            if let Some(parent) = staged_server.parent() {
                fs::create_dir_all(parent)?;
            }
            // Copy rather than move so `staging_dir` keeps the verified download for resume on fault.
            fs::copy(staging_dir.join(&manifest.filename), &staged_server)?;
            swap.push(rel_file.clone());
        }
        Ok((runtime_record, swap))
    }
    .await;

    // Partial downloads stay in `staging_dir` after a failure so the next attempt can resume.
    let (runtime_record, swap) = match staged {
        Ok(ok) => ok,
        Err(err) => {
            let _ = fs::remove_dir_all(&extract_dir);
            cleanup_backup_tx_dir(&backup_dir);
            return Err(err);
        }
    };
    if let Some(old) = previous.as_ref().filter(|s| s.version != manifest.version) {
        archive_installed_backend(target_backend_dir, old);
    }
    let state = record(runtime_record);
    let committed = commit_staged_backend(
        target_backend_dir,
        &extract_dir,
        &backup_dir,
        &swap,
        previous_runtime.as_ref(),
        &state,
        fault_hook,
    );
    let _ = fs::remove_dir_all(&extract_dir);
    committed?;
    record_backend(
        target_backend_dir,
        &state,
        manifest.size,
        !server_current,
        wanted_runtime.is_some(),
    );
    prune_backend_archives(target_backend_dir, &manifest.version);
    record_backend_archives(target_backend_dir);

    let _ = fs::remove_dir_all(&staging_root);
    cleanup_backup_tx_dir(&backup_dir);

    on_progress(payload(
        UpdatePhase::Ready,
        total_files,
        total_bytes,
        100.0,
        Some(manifest.filename.clone()),
    ));

    Ok(BackendUpdateOutcome {
        version: manifest.version.clone(),
        binary_path: target_file.to_string_lossy().to_string(),
        sha256: manifest.sha256.clone(),
        downloaded: true,
        message: format!(
            "Updated backend {} ({}) to {}",
            manifest.filename,
            manifest.version,
            target_file.display()
        ),
    })
}

/// Swaps the staged files in and records `state`. Any failure puts the previous version back; what
/// cannot be put back right away is kept and finished by the next start (L08).
fn commit_staged_backend(
    target_backend_dir: &Path,
    extract_dir: &Path,
    backup_dir: &Path,
    swap: &[PathBuf],
    previous_runtime: Option<&InstalledRuntimeRecord>,
    state: &BackendInstalledStateRecord,
    fault_hook: Option<SwapFaultHook<'_>>,
) -> Result<(), LauncherError> {
    let swapped = atomic_swap_with_rollback_tracked(
        extract_dir,
        target_backend_dir,
        backup_dir,
        swap,
        fault_hook,
    )
    .map_err(LauncherError::from);
    let swapped_actions = match swapped {
        Ok(actions) => actions,
        Err(err) => {
            if let LauncherError::Tuf(TufError::SwapFailed {
                rollback_ok: false,
                remaining_actions,
                ..
            }) = &err
            {
                let record = PendingRollbackRecord {
                    schema_version: PENDING_ROLLBACK_SCHEMA_VERSION,
                    reason: format!("backend swap rollback incomplete: {err}"),
                    entries: vec![PendingRollbackEntry {
                        target_root: target_backend_dir.to_path_buf(),
                        backup_root: backup_dir.to_path_buf(),
                        actions: remaining_actions.clone(),
                        rel_paths: Vec::new(),
                    }],
                };
                if let Err(marker_err) = persist_pending_rollback(backup_dir, &record) {
                    return Err(LauncherError::ProcessFailed(format!(
                        "Backend swap rollback incomplete ({err}); failed to persist pending rollback marker in '{}': {marker_err}",
                        backup_dir.display()
                    )));
                }
            } else {
                cleanup_backup_tx_dir(backup_dir);
            }
            return Err(err);
        }
    };

    // L08: Move stale previous-version files into backup/stale/ BEFORE metadata commit so they
    // can be restored cleanly if `save_backend_installed_state` fails.
    let stale_backup_dir = backup_dir.join("stale");
    let mut moved_stale_actions: Vec<RollbackAction> = Vec::new();
    if let (Some(old), Some(new)) = (previous_runtime, &state.runtime) {
        let keep: HashSet<_> = new.files.iter().map(|f| f.path.to_lowercase()).collect();
        for stale in old
            .files
            .iter()
            .filter(|f| !keep.contains(&f.path.to_lowercase()))
        {
            if let Ok(rel) = validate_manifest_rel_path(&stale.path, target_backend_dir) {
                let live_path = target_backend_dir.join(&rel);
                if live_path.is_file() {
                    let saved = stale_backup_dir.join(&rel);
                    if let Some(parent) = saved.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    let Ok(orig_sha) = compute_file_sha256(&live_path) else {
                        continue;
                    };
                    if fs::rename(&live_path, &saved).is_ok() {
                        moved_stale_actions.push(RollbackAction::RestoreBackup {
                            rel_path: rel.to_string_lossy().replace('\\', "/"),
                            original_sha256: Some(orig_sha),
                        });
                    }
                }
            }
        }
    }

    if let Err(err) = save_backend_installed_state(target_backend_dir, state) {
        let mut pending_entries = Vec::new();
        let mut failure_details = Vec::new();

        if !moved_stale_actions.is_empty() {
            let stale_rb = rollback_actions_checked(
                target_backend_dir,
                &stale_backup_dir,
                &moved_stale_actions,
            );
            if !stale_rb.is_clean() {
                for f in &stale_rb.failures {
                    failure_details.push(format!("stale/{}: {}", f.rel_path, f.reason));
                }
                pending_entries.push(PendingRollbackEntry {
                    target_root: target_backend_dir.to_path_buf(),
                    backup_root: stale_backup_dir.clone(),
                    actions: stale_rb.remaining_actions,
                    rel_paths: Vec::new(),
                });
            }
        }
        if !swapped_actions.is_empty() {
            let swap_rb =
                rollback_actions_checked(target_backend_dir, backup_dir, &swapped_actions);
            if !swap_rb.is_clean() {
                for f in &swap_rb.failures {
                    failure_details.push(format!("swap/{}: {}", f.rel_path, f.reason));
                }
                pending_entries.push(PendingRollbackEntry {
                    target_root: target_backend_dir.to_path_buf(),
                    backup_root: backup_dir.to_path_buf(),
                    actions: swap_rb.remaining_actions,
                    rel_paths: Vec::new(),
                });
            }
        }

        if pending_entries.is_empty() {
            cleanup_backup_tx_dir(backup_dir);
            return Err(err);
        }
        let record = PendingRollbackRecord {
            schema_version: PENDING_ROLLBACK_SCHEMA_VERSION,
            reason: format!("backend metadata commit failed ({err}); rollback incomplete"),
            entries: pending_entries,
        };
        if let Err(marker_err) = persist_pending_rollback(backup_dir, &record) {
            return Err(LauncherError::ProcessFailed(format!(
                "Backend metadata commit failed ({err}); rollback incomplete and failed to persist marker in '{}': {marker_err}; details: {}",
                backup_dir.display(),
                failure_details.join("; ")
            )));
        }
        return Err(LauncherError::ProcessFailed(format!(
            "Backend metadata commit failed ({err}); rollback incomplete and backups preserved for recovery: {}",
            failure_details.join("; ")
        )));
    }
    Ok(())
}

fn archive_root(backend_dir: &Path, version: &str) -> PathBuf {
    backend_dir.join(BACKEND_ARCHIVE_DIR).join(version)
}

/// Keeps a copy of the installed version before another one replaces it. Best effort: without it
/// the player can still go back by downloading that version.
fn archive_installed_backend(backend_dir: &Path, state: &BackendInstalledStateRecord) {
    let live = backend_dir.join(&state.filename);
    if !is_safe_version_name(&state.version) || !installed_backend_is_intact(&live) {
        return;
    }
    let root = archive_root(backend_dir, &state.version);
    let _ = fs::remove_dir_all(&root);
    let copy = || -> Result<(), LauncherError> {
        for rel in archived_files(state) {
            let rel = validate_manifest_rel_path(rel, backend_dir)?;
            let dest = root.join(&rel);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(backend_dir.join(&rel), dest)?;
        }
        // Written last: an archive without its record is incomplete and is never offered.
        save_backend_installed_state(&root, state)
    };
    if copy().is_err() {
        let _ = fs::remove_dir_all(&root);
    }
}

fn archived_files(state: &BackendInstalledStateRecord) -> impl Iterator<Item = &str> {
    std::iter::once(state.filename.as_str()).chain(
        state
            .runtime
            .iter()
            .flat_map(|r| r.files.iter().map(|f| f.path.as_str())),
    )
}

/// Complete versions kept on disk, newest archive first.
pub fn list_archived_backends(backend_dir: &Path) -> Vec<BackendInstalledStateRecord> {
    let Ok(entries) = fs::read_dir(backend_dir.join(BACKEND_ARCHIVE_DIR)) else {
        return Vec::new();
    };
    let mut found: Vec<_> = entries
        .flatten()
        .filter_map(|entry| {
            let state = load_backend_installed_state(&entry.path())?;
            (entry.file_name().to_str() == Some(state.version.as_str())).then(|| {
                let saved = fs::metadata(entry.path().join(BACKEND_INSTALLED_STATE_FILE))
                    .and_then(|m| m.modified())
                    .ok();
                (saved, state)
            })
        })
        .collect();
    found.sort_by_key(|entry| std::cmp::Reverse(entry.0));
    found.into_iter().map(|(_, state)| state).collect()
}

/// Two versions stay on disk: the installed one and the one before it.
fn prune_backend_archives(backend_dir: &Path, installed_version: &str) {
    let keep = list_archived_backends(backend_dir)
        .into_iter()
        .map(|s| s.version)
        .find(|v| v != installed_version);
    let Ok(entries) = fs::read_dir(backend_dir.join(BACKEND_ARCHIVE_DIR)) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_str() != keep.as_deref() {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// Puts an archived version back without downloading anything. Every file is checked against the
/// hashes recorded when that version was installed.
pub fn restore_archived_backend(
    target_backend_dir: &Path,
    version: &str,
    managed_running: bool,
) -> Result<BackendUpdateOutcome, LauncherError> {
    ensure_no_conflicting_processes(managed_running)?;
    recover_pending_rollbacks(target_backend_dir)?;
    let damaged = || {
        LauncherError::Other(format!(
            "The copy of backend {version} on this PC is missing or damaged"
        ))
    };
    if !is_safe_version_name(version) {
        return Err(damaged());
    }
    let root = archive_root(target_backend_dir, version);
    let mut state = load_backend_installed_state(&root)
        .filter(|s| s.version == version)
        .ok_or_else(damaged)?;
    if !installed_backend_is_intact(&root.join(&state.filename)) {
        return Err(damaged());
    }
    let previous = load_backend_installed_state(target_backend_dir);

    let tx_id = Uuid::new_v4().simple().to_string();
    let extract_dir = target_backend_dir
        .join(".lh-staging")
        .join(format!("tx-{tx_id}"));
    let backup_dir = target_backend_dir.join(".lh-backup").join(&tx_id);
    let staged = archived_files(&state)
        .map(|rel| -> Result<PathBuf, LauncherError> {
            let rel = validate_manifest_rel_path(rel, target_backend_dir)?;
            let dest = extract_dir.join(&rel);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(root.join(&rel), dest)?;
            Ok(rel)
        })
        .collect::<Result<Vec<_>, _>>();
    let swap = match staged {
        Ok(swap) => swap,
        Err(err) => {
            let _ = fs::remove_dir_all(&extract_dir);
            return Err(err);
        }
    };
    if let Some(old) = previous.as_ref().filter(|s| s.version != version) {
        archive_installed_backend(target_backend_dir, old);
    }
    state.updated_at = Utc::now().to_rfc3339();
    let committed = commit_staged_backend(
        target_backend_dir,
        &extract_dir,
        &backup_dir,
        &swap,
        previous.as_ref().and_then(|s| s.runtime.as_ref()),
        &state,
        None,
    );
    let _ = fs::remove_dir_all(&extract_dir);
    committed?;
    cleanup_backup_tx_dir(&backup_dir);

    let target_file = target_backend_dir.join(&state.filename);
    let size = fs::metadata(&target_file).map_or(0, |m| m.len());
    record_backend(target_backend_dir, &state, size, true, true);
    prune_backend_archives(target_backend_dir, version);
    record_backend_archives(target_backend_dir);
    Ok(BackendUpdateOutcome {
        version: version.to_string(),
        binary_path: target_file.to_string_lossy().to_string(),
        sha256: state.sha256,
        downloaded: false,
        message: format!("Switched to backend {version}"),
    })
}
