use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use lh_tuf_core::{
    compute_file_sha256, is_valid_sha256_hex, is_version_newer, validate_manifest_rel_path,
    validate_no_duplicate_version_segment, LauncherChannelManifest,
};

use crate::download_engine::{
    build_candidate_urls, download_delta_parallel, BandwidthLimiter, DownloadControl,
    DownloadOptions, UpdateProgressPayload,
};
use crate::error::LauncherError;
use crate::game_updater::fetch_verified_json;

pub fn validate_launcher_channel_manifest(
    manifest: &LauncherChannelManifest,
) -> Result<(), LauncherError> {
    if manifest.version.trim().is_empty() {
        return Err(LauncherError::SchemaInvalid(
            "launcher-stable.json 'version' is empty".to_string(),
        ));
    }
    if manifest.base_url.trim().is_empty() {
        return Err(LauncherError::SchemaInvalid(
            "launcher-stable.json 'base_url' is empty".to_string(),
        ));
    }
    if manifest.files.is_empty() {
        return Err(LauncherError::SchemaInvalid(
            "launcher-stable.json 'files' list is empty".to_string(),
        ));
    }
    validate_no_duplicate_version_segment(&manifest.base_url, &manifest.version)
        .map_err(|e| LauncherError::SchemaInvalid(e.to_string()))?;
    for fb in &manifest.fallback_base_urls {
        validate_no_duplicate_version_segment(fb, &manifest.version)
            .map_err(|e| LauncherError::SchemaInvalid(e.to_string()))?;
    }
    for entry in &manifest.files {
        let _ = validate_manifest_rel_path(&entry.path, Path::new("."))?;
        if let Some(ref rp) = entry.remote_path {
            let _ = validate_manifest_rel_path(rp, Path::new("."))?;
        }
        if entry.size == 0 {
            return Err(LauncherError::SchemaInvalid(format!(
                "launcher-stable.json entry '{}' has zero size",
                entry.path
            )));
        }
        if !is_valid_sha256_hex(&entry.sha256) {
            return Err(LauncherError::SchemaInvalid(format!(
                "launcher-stable.json entry '{}' has invalid or placeholder SHA-256",
                entry.path
            )));
        }
        for url in build_candidate_urls(&manifest.base_url, &manifest.fallback_base_urls, entry) {
            validate_no_duplicate_version_segment(&url, &manifest.version)
                .map_err(|e| LauncherError::SchemaInvalid(e.to_string()))?;
        }
    }
    Ok(())
}

fn default_channel_published() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherUpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub release_notes: Option<String>,
    pub total_bytes: u64,
    pub channel_manifest: Option<LauncherChannelManifest>,
    #[serde(default = "default_channel_published")]
    pub channel_published: bool,
}

pub async fn check_launcher_update(
    client: &reqwest::Client,
    channel_url: &str,
    current_version: &str,
    pubkey: &[u8; 32],
) -> Result<LauncherUpdateInfo, LauncherError> {
    let manifest =
        match fetch_verified_json::<LauncherChannelManifest>(client, channel_url, pubkey).await {
            Ok((m, _)) => m,
            Err(LauncherError::HttpNotFound { .. }) => {
                return Ok(LauncherUpdateInfo {
                    current_version: current_version.to_string(),
                    latest_version: current_version.to_string(),
                    update_available: false,
                    release_notes: None,
                    total_bytes: 0,
                    channel_manifest: None,
                    channel_published: false,
                });
            }
            Err(err) => return Err(err),
        };
    validate_launcher_channel_manifest(&manifest)?;
    let update_available = is_version_newer(current_version, &manifest.version);
    let total_bytes: u64 = manifest.files.iter().map(|f| f.size).sum();

    Ok(LauncherUpdateInfo {
        current_version: current_version.to_string(),
        latest_version: manifest.version.clone(),
        update_available,
        release_notes: manifest.release_notes.clone(),
        total_bytes,
        channel_manifest: Some(manifest),
        channel_published: true,
    })
}

pub fn locate_updater_exe(current_exe: &Path) -> Option<PathBuf> {
    let dir = current_exe.parent()?;
    let version_dir = dir.join(env!("CARGO_PKG_VERSION"));
    for base in [version_dir, dir.to_path_buf()] {
        for name in ["Updater.exe", "updater.exe"] {
            let candidate = base.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
pub async fn stage_and_spawn_self_updater(
    client: &reqwest::Client,
    manifest: &LauncherChannelManifest,
    current_exe: &Path,
    app_data_dir: &Path,
    _verify_sha256_ignored: bool,
    limiter: &BandwidthLimiter,
    control: &DownloadControl,
    on_progress: Arc<dyn Fn(UpdateProgressPayload) + Send + Sync>,
) -> Result<PathBuf, LauncherError> {
    // Production self-updates NEVER allow disabling SHA-256 verification (even in DevMode).
    let _transfer = lh_tuf_core::activity::Transfer::begin();
    validate_launcher_channel_manifest(manifest)?;

    let updater_exe = locate_updater_exe(current_exe).ok_or_else(|| {
        LauncherError::ProcessFailed(format!(
            "Updater.exe not found next to {}",
            current_exe.display()
        ))
    })?;
    let target_dir = current_exe.parent().ok_or_else(|| {
        LauncherError::InvalidPath("Current executable has no parent directory".to_string())
    })?;

    let tx_id = Uuid::new_v4().simple().to_string();
    let update_root = app_data_dir.join(".lh-launcher-update");
    let staging_dir = update_root.join("staging").join(&manifest.version);
    let backup_dir = update_root.join("backup").join(&tx_id);
    fs::create_dir_all(&staging_dir)?;
    fs::create_dir_all(&backup_dir)?;

    let options = DownloadOptions {
        concurrency: 4,
        max_retries: 3,
        base_backoff_ms: 250,
        verify_sha256: true,
    };

    download_delta_parallel(
        client,
        &manifest.base_url,
        &manifest.fallback_base_urls,
        &staging_dir,
        &manifest.files,
        options,
        limiter,
        control,
        on_progress,
    )
    .await?;

    // Mandatory post-download size & SHA-256 gate before spawning Updater.exe.
    for entry in &manifest.files {
        let rel = validate_manifest_rel_path(&entry.path, &staging_dir)?;
        let staged_file = staging_dir.join(&rel);
        let actual_size = fs::metadata(&staged_file).map(|m| m.len()).unwrap_or(0);
        if actual_size != entry.size {
            let _ = fs::remove_file(&staged_file);
            return Err(LauncherError::Network(format!(
                "Staged self-update size mismatch for '{}': expected {} bytes, got {}",
                entry.path, entry.size, actual_size
            )));
        }
        let actual_sha = compute_file_sha256(&staged_file)?;
        if !actual_sha.eq_ignore_ascii_case(&entry.sha256) {
            let _ = fs::remove_file(&staged_file);
            return Err(LauncherError::Tuf(lh_tuf_core::TufError::Sha256Mismatch {
                path: entry.path.clone(),
                expected: entry.sha256.clone(),
                actual: actual_sha,
            }));
        }
    }

    let parent_pid = std::process::id();
    let mut cmd = Command::new(&updater_exe);
    cmd.arg("--parent-pid")
        .arg(parent_pid.to_string())
        .arg("--staging")
        .arg(&staging_dir)
        .arg("--target")
        .arg(target_dir)
        .arg("--backup")
        .arg(&backup_dir)
        .arg("--relaunch")
        .arg(current_exe);

    cmd.spawn()
        .map_err(|e| LauncherError::ProcessFailed(format!("Failed to launch Updater.exe: {e}")))?;

    Ok(updater_exe)
}
