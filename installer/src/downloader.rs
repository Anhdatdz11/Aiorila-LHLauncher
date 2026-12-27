use std::fs::{self, File};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::header::CACHE_CONTROL;
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::time::sleep;
use uuid::Uuid;

use lh_tuf_core::drives::query_available_disk_space;
use lh_tuf_core::ownership::{
    record_written_files, remember_roots, verified_entry, OwnedComponent,
};
use lh_tuf_core::{
    atomic_swap_with_rollback, compute_file_sha256, is_valid_sha256_hex, join_url,
    validate_manifest_rel_path, validate_no_duplicate_version_segment, verify_ed25519_signature,
    LauncherChannelManifest, ManifestFileEntry,
};

pub const APP_IDENTIFIER: &str = "xyz.aiorila.lhlauncher";
pub const LAUNCHER_EXE_NAME: &str = "AiorilaLH.exe";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallStage {
    Checking,
    Downloading,
    Verifying,
    Installing,
    Complete,
    Cancelled,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallerProgressPayload {
    pub stage: InstallStage,
    pub percent: f32,
    pub bytes_done: u64,
    pub total_bytes: u64,
    pub speed_bps: f64,
    pub eta_seconds: Option<u64>,
    pub current_file: Option<String>,
    pub message: Option<String>,
}

pub fn validate_install_dir(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        return Err("Install directory cannot be empty.".to_string());
    }
    if trimmed.contains('\0') {
        return Err("Install directory contains invalid NUL byte.".to_string());
    }
    let path = PathBuf::from(trimmed);
    for comp in path.components() {
        if matches!(comp, Component::ParentDir) {
            return Err("Install directory cannot contain '..'.".to_string());
        }
    }
    Ok(path)
}

pub fn validate_launcher_manifest(manifest: &LauncherChannelManifest) -> Result<(), String> {
    if manifest.version.trim().is_empty() {
        return Err("launcher-stable.json 'version' is empty.".to_string());
    }
    if manifest.base_url.trim().is_empty() {
        return Err("launcher-stable.json 'base_url' is empty.".to_string());
    }
    if manifest.files.is_empty() {
        return Err("launcher-stable.json 'files' list is empty.".to_string());
    }
    validate_no_duplicate_version_segment(&manifest.base_url, &manifest.version)
        .map_err(|e| e.to_string())?;
    for fb in &manifest.fallback_base_urls {
        validate_no_duplicate_version_segment(fb, &manifest.version).map_err(|e| e.to_string())?;
    }
    for entry in &manifest.files {
        validate_manifest_rel_path(&entry.path, Path::new(".")).map_err(|e| e.to_string())?;
        if let Some(ref rp) = entry.remote_path {
            validate_manifest_rel_path(rp, Path::new(".")).map_err(|e| e.to_string())?;
        }
        if entry.size == 0 {
            return Err(format!(
                "launcher-stable.json entry '{}' has zero size.",
                entry.path
            ));
        }
        if !is_valid_sha256_hex(&entry.sha256) {
            return Err(format!(
                "launcher-stable.json entry '{}' has invalid or placeholder SHA-256.",
                entry.path
            ));
        }
        for url in build_entry_urls(&manifest.base_url, &manifest.fallback_base_urls, entry) {
            validate_no_duplicate_version_segment(&url, &manifest.version)
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

pub fn build_entry_urls(
    base_url: &str,
    fallback_base_urls: &[String],
    entry: &ManifestFileEntry,
) -> Vec<String> {
    let mut urls = Vec::new();
    if let Some(ref direct) = entry.url {
        let trimmed = direct.trim();
        if !trimmed.is_empty() {
            urls.push(trimmed.to_string());
        }
    }
    let remote = entry
        .remote_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&entry.path);
    urls.push(join_url(base_url, remote));
    for fb in fallback_base_urls {
        let fb_trimmed = fb.trim();
        if !fb_trimmed.is_empty() {
            urls.push(join_url(fb_trimmed, remote));
        }
    }
    urls
}

/// Fetches a metadata JSON and its detached `.sig` together, retrying both on transient errors
/// or R2 publish race mismatches. Strictly verifies Ed25519 BEFORE returning bytes.
pub async fn fetch_verified_manifest_pair(
    client: &reqwest::Client,
    url: &str,
    pubkey: &[u8; 32],
    max_retries: u32,
    base_backoff_ms: u64,
) -> Result<LauncherChannelManifest, String> {
    let sig_url = format!("{url}.sig");
    let mut last_err = String::new();

    for attempt in 0..=max_retries {
        let data_resp = match client
            .get(url)
            .header(CACHE_CONTROL, "no-cache")
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                last_err = format!("Network error fetching {url}: {e}");
                if attempt < max_retries {
                    sleep(Duration::from_millis(
                        base_backoff_ms.saturating_mul(1_u64 << attempt),
                    ))
                    .await;
                    continue;
                }
                break;
            }
        };

        let status = data_resp.status();
        if status == StatusCode::NOT_FOUND {
            return Err(format!("HTTP 404 Not Found: {url}"));
        }
        if status.is_client_error() {
            return Err(format!("HTTP {status} fetching {url}"));
        }
        if !status.is_success() {
            last_err = format!("HTTP {status} fetching {url}");
            if attempt < max_retries {
                sleep(Duration::from_millis(
                    base_backoff_ms.saturating_mul(1_u64 << attempt),
                ))
                .await;
                continue;
            }
            break;
        }

        let payload = data_resp
            .bytes()
            .await
            .map_err(|e| format!("Failed reading {url}: {e}"))?
            .to_vec();

        let sig_resp = match client
            .get(&sig_url)
            .header(CACHE_CONTROL, "no-cache")
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                last_err = format!("Missing signature at {sig_url}: {e}");
                if attempt < max_retries {
                    sleep(Duration::from_millis(
                        base_backoff_ms.saturating_mul(1_u64 << attempt),
                    ))
                    .await;
                    continue;
                }
                break;
            }
        };

        if !sig_resp.status().is_success() {
            last_err = format!("HTTP {} fetching signature {sig_url}", sig_resp.status());
            if attempt < max_retries {
                sleep(Duration::from_millis(
                    base_backoff_ms.saturating_mul(1_u64 << attempt),
                ))
                .await;
                continue;
            }
            break;
        }

        let sig_text = sig_resp
            .text()
            .await
            .map_err(|e| format!("Failed reading signature {sig_url}: {e}"))?;

        match verify_ed25519_signature(&payload, &sig_text, pubkey) {
            Ok(()) => {
                let manifest: LauncherChannelManifest = serde_json::from_slice(&payload)
                    .map_err(|e| format!("Invalid launcher-stable.json schema: {e}"))?;
                validate_launcher_manifest(&manifest)?;
                return Ok(manifest);
            }
            Err(e) => {
                last_err = format!("Ed25519 verification failed for {url}: {e}");
                if attempt < max_retries {
                    sleep(Duration::from_millis(
                        base_backoff_ms.saturating_mul(1_u64 << attempt),
                    ))
                    .await;
                    continue;
                }
                break;
            }
        }
    }

    Err(last_err)
}

fn ensure_layout_dirs(install_dir: &Path, version: &str) -> Result<(), String> {
    for sub in [
        install_dir.to_path_buf(),
        install_dir.join(version),
        install_dir.join(version).join("tools").join("everything"),
        install_dir.join("Cache"),
        install_dir.join("Logs"),
        install_dir.join("Backend"),
        install_dir.join("Saves"),
        install_dir.join("games"),
        install_dir.join("games").join("OverField"),
    ] {
        fs::create_dir_all(&sub)
            .map_err(|e| format!("Failed creating directory '{}': {e}", sub.display()))?;
    }
    Ok(())
}

pub fn write_initial_launcher_config(
    app_data_dir: &Path,
    install_dir: &Path,
    language: &str,
) -> Result<(), String> {
    let config_path = app_data_dir.join("launcher-config.json");
    if config_path.exists() {
        return Ok(());
    }
    fs::create_dir_all(app_data_dir).map_err(|e| {
        format!(
            "Failed creating app data dir '{}': {e}",
            app_data_dir.display()
        )
    })?;

    let lang = if language.eq_ignore_ascii_case("en") {
        "en"
    } else {
        "vi"
    };
    let game_dir = install_dir.join("games").join("OverField");
    let backend_dir = install_dir.join("Backend");
    let backend_bin = backend_dir.join("lh-server.exe");
    let catalog_dir = game_dir.join("catalog");

    let cfg = serde_json::json!({
        "gameDir": game_dir.to_string_lossy(),
        "backendBinaryPath": backend_bin.to_string_lossy(),
        "backendDir": backend_dir.to_string_lossy(),
        "localplayDir": "",
        "catalogDir": catalog_dir.to_string_lossy(),
        "httpPort": 18881,
        "tcpPort": 11033,
        "brokerPort": 18889,
        "playBehavior": "minimize_window",
        "language": lang,
        "autoCheckBackendUpdates": true,
        "backgroundMode": "default_key_art",
        "customBackgroundPath": null,
        "advancedModeEnabled": false,
        "dryRunMode": false,
        "activeProfileId": null,
        "autoLogin": true,
        "installRoot": install_dir.to_string_lossy(),
        "firstRunCompleted": true,
        "launcherChannelUrl": lh_tuf_core::DEFAULT_LAUNCHER_CHANNEL_URL,
        "gameChannelUrl": lh_tuf_core::DEFAULT_GAME_CHANNEL_URL,
        "backendChannelUrl": lh_tuf_core::DEFAULT_BACKEND_CHANNEL_URL,
        "downloadSpeedLimitMbps": 0,
        "downloadConcurrency": 6
    });

    let tmp = config_path.with_extension("json.tmp");
    let bytes = serde_json::to_vec_pretty(&cfg).map_err(|e| e.to_string())?;
    fs::write(&tmp, bytes).map_err(|e| format!("Failed writing config temp file: {e}"))?;
    fs::rename(&tmp, &config_path)
        .map_err(|e| format!("Failed saving launcher-config.json: {e}"))?;
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn create_desktop_shortcut(install_dir: &Path) -> Result<(), String> {
    let exe_path = install_dir.join(LAUNCHER_EXE_NAME);
    if !exe_path.is_file() {
        return Ok(());
    }
    let install_dir = install_dir.to_path_buf();
    // COM wants a thread whose apartment nobody else has set up.
    std::thread::spawn(move || save_desktop_shortcut(&exe_path, &install_dir))
        .join()
        .map_err(|_| "Desktop shortcut failed".to_string())?
        .map_err(|e| format!("Desktop shortcut failed: {e}"))
}

#[cfg(target_os = "windows")]
fn save_desktop_shortcut(exe: &Path, work_dir: &Path) -> windows::core::Result<()> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Desktop, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

    // SAFETY: on success Windows returns a NUL-terminated string that is copied and then freed.
    let desktop = unsafe {
        let ptr = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None)?;
        let path = ptr.to_hstring();
        CoTaskMemFree(Some(ptr.as_ptr() as *const _));
        PathBuf::from(path.to_os_string())
    };
    save_shortcut(&desktop.join("Aiorila-LHLauncher.lnk"), exe, work_dir)
}

/// `WScript.Shell` stores paths in the ANSI code page and turns "Cài đặt" into "Cài d?t", so the
/// shortcut is written through the Unicode interface.
#[cfg(target_os = "windows")]
fn save_shortcut(link: &Path, exe: &Path, work_dir: &Path) -> windows::core::Result<()> {
    use windows::core::{Interface, HSTRING};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

    let exe = HSTRING::from(exe);
    // SAFETY: runs on its own thread; every interface is released before `CoUninitialize`.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let result = (|| {
            let shortcut: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            shortcut.SetPath(&exe)?;
            shortcut.SetWorkingDirectory(&HSTRING::from(work_dir))?;
            shortcut.SetIconLocation(&exe, 0)?;
            shortcut
                .cast::<IPersistFile>()?
                .Save(&HSTRING::from(link), true)
        })();
        CoUninitialize();
        result
    }
}

#[cfg(not(target_os = "windows"))]
pub fn create_desktop_shortcut(_install_dir: &Path) -> Result<(), String> {
    Ok(())
}

pub fn launch_installed_exe(install_dir: &Path) -> Result<(), String> {
    let exe_path = install_dir.join(LAUNCHER_EXE_NAME);
    if !exe_path.is_file() {
        return Err(format!(
            "Launcher executable not found: {}",
            exe_path.display()
        ));
    }
    Command::new(&exe_path)
        .current_dir(install_dir)
        .spawn()
        .map_err(|e| format!("Failed launching '{}': {e}", exe_path.display()))?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn download_entry_verified(
    client: &reqwest::Client,
    urls: &[String],
    entry: &ManifestFileEntry,
    dest_file: &Path,
    bytes_done_before: u64,
    total_bytes: u64,
    cancel: &AtomicBool,
    on_progress: &Arc<dyn Fn(InstallerProgressPayload) + Send + Sync>,
    start_time: Instant,
) -> Result<(), String> {
    if let Some(parent) = dest_file.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating staging dir '{}': {e}", parent.display()))?;
    }

    let mut last_err = String::new();
    let max_retries = 3_u32;

    for url in urls {
        for attempt in 0..=max_retries {
            if cancel.load(Ordering::SeqCst) {
                return Err("Cancelled by user.".to_string());
            }

            let part_path = dest_file.with_extension("part");
            let mut resp = match client.get(url).send().await {
                Ok(r) => r,
                Err(e) => {
                    last_err = format!("Network error downloading {url}: {e}");
                    if attempt < max_retries {
                        sleep(Duration::from_millis(250_u64 << attempt)).await;
                        continue;
                    }
                    break;
                }
            };

            if !resp.status().is_success() {
                last_err = format!("HTTP {} downloading {url}", resp.status());
                if resp.status().is_client_error() && resp.status() != StatusCode::REQUEST_TIMEOUT {
                    break;
                }
                if attempt < max_retries {
                    sleep(Duration::from_millis(250_u64 << attempt)).await;
                    continue;
                }
                break;
            }

            let mut file = File::create(&part_path)
                .map_err(|e| format!("Failed creating temp file '{}': {e}", part_path.display()))?;
            let mut hasher = Sha256::new();
            let mut file_bytes: u64 = 0;
            let mut last_emit = Instant::now();
            let mut read_err: Option<String> = None;

            loop {
                if cancel.load(Ordering::SeqCst) {
                    drop(file);
                    let _ = fs::remove_file(&part_path);
                    return Err("Cancelled by user.".to_string());
                }
                match resp.chunk().await {
                    Ok(Some(chunk)) => {
                        if let Err(e) = file.write_all(&chunk) {
                            read_err = Some(format!("Disk write error: {e}"));
                            break;
                        }
                        hasher.update(&chunk);
                        file_bytes = file_bytes.saturating_add(chunk.len() as u64);

                        if last_emit.elapsed() >= Duration::from_millis(90) {
                            let agg = bytes_done_before.saturating_add(file_bytes);
                            let elapsed = start_time.elapsed().as_secs_f64().max(0.05);
                            let speed_bps = agg as f64 / elapsed;
                            let percent = if total_bytes > 0 {
                                ((agg as f64 / total_bytes as f64) * 100.0).min(100.0) as f32
                            } else {
                                0.0
                            };
                            let eta_seconds = if speed_bps > 1024.0 && total_bytes > agg {
                                Some(((total_bytes - agg) as f64 / speed_bps).ceil() as u64)
                            } else {
                                None
                            };
                            on_progress(InstallerProgressPayload {
                                stage: InstallStage::Downloading,
                                percent,
                                bytes_done: agg,
                                total_bytes,
                                speed_bps,
                                eta_seconds,
                                current_file: Some(entry.path.clone()),
                                message: None,
                            });
                            last_emit = Instant::now();
                        }
                    }
                    Ok(None) => break,
                    Err(e) => {
                        read_err = Some(format!("Stream interrupted for {url}: {e}"));
                        break;
                    }
                }
            }

            if let Some(err) = read_err {
                drop(file);
                let _ = fs::remove_file(&part_path);
                last_err = err;
                if attempt < max_retries {
                    sleep(Duration::from_millis(250_u64 << attempt)).await;
                    continue;
                }
                break;
            }

            file.flush().map_err(|e| format!("Flush error: {e}"))?;
            drop(file);

            let actual_sha = hex::encode(hasher.finalize());
            if file_bytes != entry.size {
                let _ = fs::remove_file(&part_path);
                last_err = format!(
                    "Size mismatch for '{}': expected {} bytes, got {}",
                    entry.path, entry.size, file_bytes
                );
                if attempt < max_retries {
                    sleep(Duration::from_millis(250_u64 << attempt)).await;
                    continue;
                }
                break;
            }
            if !actual_sha.eq_ignore_ascii_case(&entry.sha256) {
                let _ = fs::remove_file(&part_path);
                last_err = format!(
                    "SHA-256 mismatch for '{}': expected {}, got {}",
                    entry.path, entry.sha256, actual_sha
                );
                if attempt < max_retries {
                    sleep(Duration::from_millis(250_u64 << attempt)).await;
                    continue;
                }
                break;
            }

            fs::rename(&part_path, dest_file).map_err(|e| {
                format!(
                    "Failed finalizing staged file '{}': {e}",
                    dest_file.display()
                )
            })?;

            let agg = bytes_done_before.saturating_add(file_bytes);
            let elapsed = start_time.elapsed().as_secs_f64().max(0.05);
            let speed_bps = agg as f64 / elapsed;
            on_progress(InstallerProgressPayload {
                stage: InstallStage::Downloading,
                percent: if total_bytes > 0 {
                    ((agg as f64 / total_bytes as f64) * 100.0).min(100.0) as f32
                } else {
                    100.0
                },
                bytes_done: agg,
                total_bytes,
                speed_bps,
                eta_seconds: None,
                current_file: Some(entry.path.clone()),
                message: None,
            });
            return Ok(());
        }
    }

    Err(last_err)
}

#[allow(clippy::too_many_arguments)]
pub async fn run_launcher_install(
    client: &reqwest::Client,
    channel_url: &str,
    pubkey: &[u8; 32],
    install_dir: &Path,
    app_data_dir: &Path,
    language: &str,
    create_shortcut: bool,
    cancel: Arc<AtomicBool>,
    on_progress: Arc<dyn Fn(InstallerProgressPayload) + Send + Sync>,
) -> Result<LauncherChannelManifest, String> {
    on_progress(InstallerProgressPayload {
        stage: InstallStage::Checking,
        percent: 0.0,
        bytes_done: 0,
        total_bytes: 0,
        speed_bps: 0.0,
        eta_seconds: None,
        current_file: None,
        message: None,
    });

    let manifest = fetch_verified_manifest_pair(client, channel_url, pubkey, 3, 250).await?;
    let total_bytes: u64 = manifest
        .files
        .iter()
        .try_fold(0_u64, |acc, f| acc.checked_add(f.size))
        .ok_or_else(|| "Total manifest size overflow.".to_string())?;

    // Check available disk space with 20% headroom (min 64 MB).
    let headroom = (total_bytes / 5).max(64 * 1024 * 1024);
    let required = total_bytes.saturating_add(headroom);
    if let Ok(available) = query_available_disk_space(install_dir) {
        if available < required {
            return Err(format!(
                "Insufficient disk space: need {:.1} MB, available {:.1} MB.",
                required as f64 / (1024.0 * 1024.0),
                available as f64 / (1024.0 * 1024.0)
            ));
        }
    }

    ensure_layout_dirs(install_dir, &manifest.version)?;

    let tx_id = Uuid::new_v4().simple().to_string();
    let staging_dir = install_dir
        .join("Cache")
        .join("installer-staging")
        .join(&manifest.version);
    let backup_dir = install_dir
        .join("Cache")
        .join("installer-backup")
        .join(&tx_id);
    fs::create_dir_all(&staging_dir).map_err(|e| {
        format!(
            "Failed creating staging dir '{}': {e}",
            staging_dir.display()
        )
    })?;

    let start_time = Instant::now();
    let mut bytes_done: u64 = 0;
    let mut rel_paths = Vec::with_capacity(manifest.files.len());

    for entry in &manifest.files {
        let rel =
            validate_manifest_rel_path(&entry.path, &staging_dir).map_err(|e| e.to_string())?;
        let urls = build_entry_urls(&manifest.base_url, &manifest.fallback_base_urls, entry);
        let staged_path = staging_dir.join(&rel);
        download_entry_verified(
            client,
            &urls,
            entry,
            &staged_path,
            bytes_done,
            total_bytes,
            &cancel,
            &on_progress,
            start_time,
        )
        .await?;
        bytes_done = bytes_done.saturating_add(entry.size);
        rel_paths.push(rel);
    }

    // Mandatory post-download size + SHA-256 verification before swapping.
    on_progress(InstallerProgressPayload {
        stage: InstallStage::Verifying,
        percent: 100.0,
        bytes_done: total_bytes,
        total_bytes,
        speed_bps: 0.0,
        eta_seconds: None,
        current_file: None,
        message: None,
    });
    for (entry, rel) in manifest.files.iter().zip(rel_paths.iter()) {
        let staged_file = staging_dir.join(rel);
        let size = fs::metadata(&staged_file)
            .map_err(|e| format!("Staged file missing '{}': {e}", staged_file.display()))?
            .len();
        if size != entry.size {
            return Err(format!("Staged size mismatch for '{}'.", entry.path));
        }
        let sha = compute_file_sha256(&staged_file).map_err(|e| e.to_string())?;
        if !sha.eq_ignore_ascii_case(&entry.sha256) {
            return Err(format!("Staged SHA-256 mismatch for '{}'.", entry.path));
        }
    }

    on_progress(InstallerProgressPayload {
        stage: InstallStage::Installing,
        percent: 100.0,
        bytes_done: total_bytes,
        total_bytes,
        speed_bps: 0.0,
        eta_seconds: None,
        current_file: None,
        message: None,
    });

    atomic_swap_with_rollback(&staging_dir, install_dir, &backup_dir, &rel_paths, None)
        .map_err(|e| format!("Atomic install failed (rolled back): {e}"))?;

    let _ = fs::remove_dir_all(&staging_dir);
    let _ = fs::remove_dir_all(&backup_dir);

    write_initial_launcher_config(app_data_dir, install_dir, language)?;

    // The uninstaller removes exactly what is listed here. A list that cannot be written must not
    // fail the installation: the launcher writes it again when it starts.
    let written = manifest
        .files
        .iter()
        .zip(&rel_paths)
        .map(|(f, rel)| verified_entry(install_dir, &rel.to_string_lossy(), f.size, &f.sha256))
        .collect();
    let _ = record_written_files(
        install_dir,
        OwnedComponent::Launcher,
        &manifest.version,
        written,
    );
    let _ = remember_roots(
        app_data_dir,
        [(OwnedComponent::Launcher, install_dir.to_path_buf())],
    );

    if create_shortcut {
        let _ = create_desktop_shortcut(install_dir);
    }

    on_progress(InstallerProgressPayload {
        stage: InstallStage::Complete,
        percent: 100.0,
        bytes_done: total_bytes,
        total_bytes,
        speed_bps: 0.0,
        eta_seconds: Some(0),
        current_file: None,
        message: None,
    });

    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lh_tuf_core::{
        compute_bytes_sha256, encode_sig_hex, generate_keypair, sign_bytes, ManifestComponent,
    };
    use tempfile::TempDir;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[cfg(target_os = "windows")]
    #[test]
    fn shortcut_keeps_characters_outside_the_ansi_code_page() {
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("Cài đặt 开放空间");
        std::fs::create_dir_all(&work).unwrap();
        let exe = work.join("AiorilaLH.exe");
        std::fs::write(&exe, "exe").unwrap();
        let link = dir.path().join("Thử.lnk");
        let (l, e) = (link.clone(), exe.clone());
        std::thread::spawn(move || super::save_shortcut(&l, &e, &work))
            .join()
            .unwrap()
            .unwrap();
        let bytes = std::fs::read(link).unwrap();
        let wanted: Vec<u8> = "Cài đặt 开放空间\\AiorilaLH.exe"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert!(bytes.windows(wanted.len()).any(|w| w == wanted));
    }

    async fn spawn_mock_http(
        routes: Vec<(String, u16, Vec<u8>)>,
    ) -> (String, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let base_url = format!("http://{addr}");
        let table = Arc::new(routes);

        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let table = Arc::clone(&table);
                tokio::spawn(async move {
                    let mut buf = vec![0_u8; 4096];
                    let n = stream.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");
                    let path = first_line.split_whitespace().nth(1).unwrap_or("/");
                    let (status, body) = table
                        .iter()
                        .find(|(p, _, _)| p == path)
                        .map(|(_, s, b)| (*s, b.clone()))
                        .unwrap_or((404, b"not found".to_vec()));
                    let header = format!(
                        "HTTP/1.1 {status} {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        if status == 200 { "OK" } else { "Not Found" },
                        body.len()
                    );
                    let _ = stream.write_all(header.as_bytes()).await;
                    let _ = stream.write_all(&body).await;
                });
            }
        });

        (base_url, handle)
    }

    #[tokio::test]
    async fn installs_verified_launcher_and_writes_initial_config() {
        let (sk, vk) = generate_keypair();
        let exe_bytes = b"MOCK_AIORILA_LH_EXE_PAYLOAD".to_vec();
        let upd_bytes = b"MOCK_UPDATER_EXE_PAYLOAD".to_vec();

        let (base_url, server) = spawn_mock_http(vec![]).await;
        server.abort();

        // Build manifest after binding actual port
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let origin = format!("http://{addr}");

        let manifest = LauncherChannelManifest {
            schema_version: 1,
            channel: "stable".into(),
            version: "0.9.0".into(),
            published_at: "2026-12-19T00:00:00Z".into(),
            release_notes: None,
            base_url: format!("{origin}/releases/0.9.0"),
            fallback_base_urls: vec![],
            files: vec![
                ManifestFileEntry {
                    path: "AiorilaLH.exe".into(),
                    size: exe_bytes.len() as u64,
                    sha256: compute_bytes_sha256(&exe_bytes),
                    component: ManifestComponent::Client,
                    url: None,
                    remote_path: Some("AiorilaLH.exe".into()),
                },
                ManifestFileEntry {
                    path: "0.9.0/Updater.exe".into(),
                    size: upd_bytes.len() as u64,
                    sha256: compute_bytes_sha256(&upd_bytes),
                    component: ManifestComponent::Client,
                    url: None,
                    remote_path: Some("Updater.exe".into()),
                },
            ],
            ..Default::default()
        };
        let manifest_bytes = serde_json::to_vec(&manifest).unwrap();
        let sig_hex = encode_sig_hex(&sign_bytes(&sk, &manifest_bytes));
        let _ = base_url;

        let routes = Arc::new(vec![
            (
                "/channels/launcher-stable.json".to_string(),
                200_u16,
                manifest_bytes,
            ),
            (
                "/channels/launcher-stable.json.sig".to_string(),
                200_u16,
                sig_hex.into_bytes(),
            ),
            (
                "/releases/0.9.0/AiorilaLH.exe".to_string(),
                200_u16,
                exe_bytes.clone(),
            ),
            (
                "/releases/0.9.0/Updater.exe".to_string(),
                200_u16,
                upd_bytes.clone(),
            ),
        ]);

        let srv = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let routes = Arc::clone(&routes);
                tokio::spawn(async move {
                    let mut buf = vec![0_u8; 4096];
                    let n = stream.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    let path = String::from_utf8_lossy(&buf[..n])
                        .lines()
                        .next()
                        .unwrap_or("")
                        .split_whitespace()
                        .nth(1)
                        .unwrap_or("/")
                        .to_string();
                    let (status, body) = routes
                        .iter()
                        .find(|(p, _, _)| p == &path)
                        .map(|(_, s, b)| (*s, b.clone()))
                        .unwrap_or((404, b"not found".to_vec()));
                    let hdr = format!(
                        "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes()).await;
                    let _ = stream.write_all(&body).await;
                });
            }
        });

        let tmp = TempDir::new().unwrap();
        let install_dir = tmp.path().join("OverField-LH");
        let app_data = tmp.path().join("AppData");
        let client = reqwest::Client::new();
        let cancel = Arc::new(AtomicBool::new(false));
        let sink: Arc<dyn Fn(InstallerProgressPayload) + Send + Sync> = Arc::new(|_| {});

        let res = run_launcher_install(
            &client,
            &format!("{origin}/channels/launcher-stable.json"),
            &vk.to_bytes(),
            &install_dir,
            &app_data,
            "vi",
            false,
            cancel,
            sink,
        )
        .await;
        srv.abort();

        assert!(res.is_ok(), "expected install ok, got {:?}", res.err());
        assert_eq!(
            fs::read(install_dir.join("AiorilaLH.exe")).unwrap(),
            exe_bytes
        );
        assert_eq!(
            fs::read(install_dir.join("0.9.0").join("Updater.exe")).unwrap(),
            upd_bytes
        );
        assert!(install_dir.join("games").join("OverField").is_dir());
        assert!(install_dir.join("Backend").is_dir());
        assert!(install_dir.join("Saves").is_dir());
        let cfg: serde_json::Value =
            serde_json::from_slice(&fs::read(app_data.join("launcher-config.json")).unwrap())
                .unwrap();
        assert_eq!(cfg["firstRunCompleted"], true);
        assert_eq!(
            cfg["installRoot"],
            install_dir.to_string_lossy().to_string()
        );
    }

    #[tokio::test]
    async fn rejects_invalid_ed25519_signature() {
        let (sk, _) = generate_keypair();
        let (_, other_vk) = generate_keypair();
        let payload = br#"{"schema_version":1,"channel":"stable","version":"0.9.0","published_at":"x","base_url":"https://x/0.9.0","files":[]}"#.to_vec();
        let sig_hex = encode_sig_hex(&sign_bytes(&sk, &payload));
        let (origin, srv) = spawn_mock_http(vec![
            ("/channels/launcher-stable.json".into(), 200, payload),
            (
                "/channels/launcher-stable.json.sig".into(),
                200,
                sig_hex.into_bytes(),
            ),
        ])
        .await;

        let client = reqwest::Client::new();
        let err = fetch_verified_manifest_pair(
            &client,
            &format!("{origin}/channels/launcher-stable.json"),
            &other_vk.to_bytes(),
            0,
            10,
        )
        .await
        .expect_err("must reject wrong key");
        srv.abort();
        assert!(err.contains("Ed25519"), "unexpected error: {err}");
    }

    #[test]
    fn rejects_path_traversal_and_duplicate_version_segment() {
        let traversal = LauncherChannelManifest {
            schema_version: 1,
            channel: "stable".into(),
            version: "0.9.0".into(),
            published_at: "2026-12-19T00:00:00Z".into(),
            release_notes: None,
            base_url: "https://launcher.aiorila.xyz/releases/0.9.0".into(),
            fallback_base_urls: vec![],
            files: vec![ManifestFileEntry {
                path: "../evil.dll".into(),
                size: 10,
                sha256: "a".repeat(64),
                component: ManifestComponent::Client,
                url: None,
                remote_path: Some("evil.dll".into()),
            }],
            ..Default::default()
        };
        assert!(validate_launcher_manifest(&traversal).is_err());

        let dup_ver = LauncherChannelManifest {
            schema_version: 1,
            channel: "stable".into(),
            version: "0.9.0".into(),
            published_at: "2026-12-19T00:00:00Z".into(),
            release_notes: None,
            base_url: "https://launcher.aiorila.xyz/releases/0.9.0".into(),
            fallback_base_urls: vec![],
            files: vec![ManifestFileEntry {
                path: "Updater.exe".into(),
                size: 10,
                sha256: "a".repeat(64),
                component: ManifestComponent::Client,
                url: None,
                remote_path: Some("0.9.0/Updater.exe".into()),
            }],
            ..Default::default()
        };
        assert!(validate_launcher_manifest(&dup_ver).is_err());
    }
}
