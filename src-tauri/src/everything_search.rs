use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use chrono::Utc;
use sha2::{Digest, Sha256};
use tokio::process::Command;
use tokio::time::sleep;
use zip::ZipArchive;

use lh_tuf_core::ownership::{OwnedComponent, OwnershipOrigin, OwnershipRecord};

use crate::error::LauncherError;
use crate::orchestrator::{
    extract_native_stage_stamp, is_directory_writable, is_native_stage_client_path,
    ClientCandidate, GameImportValidation,
};
use crate::settings::is_hard_blocklisted_path;

pub const PORTABLE_INSTANCE_NAME: &str = "AiorilaLH";

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// A release of a search tool. The hash is the one its publisher lists, so any
/// other file is refused, whichever address it came from.
pub struct ToolArchive {
    pub urls: &'static [&'static str],
    pub sha256: &'static str,
}

pub struct SearchTool {
    pub binary: &'static str,
    pub archives: &'static [ToolArchive],
}

pub const ES_TOOL: SearchTool = SearchTool {
    binary: "es.exe",
    archives: &[ToolArchive {
        urls: &[
            "https://github.com/voidtools/ES/releases/download/1.1.0.30/ES-1.1.0.30.x64.zip",
            "https://www.voidtools.com/ES-1.1.0.30.x64.zip",
        ],
        sha256: "30147feadae528d4bbfb3bcb4597a4c7d9f52a0f9f708ea6577b6028bd8dd268",
    }],
};

pub const EVERYTHING_TOOL: SearchTool = SearchTool {
    binary: "Everything.exe",
    archives: &[
        ToolArchive {
            urls: &["https://www.voidtools.com/Everything-1.4.1.1026.x64.zip"],
            sha256: "8efd75d62eaf73d616ffc1de7ba1e88abe1742dce800aa6b4ddb81e11e5fed79",
        },
        ToolArchive {
            urls: &["https://www.voidtools.com/Everything-1.4.1.1024.x64.zip"],
            sha256: "4be0851752e195c9c7f707b1e0905cd01caf6208f4e2bfa2a66e43c0837be8f5",
        },
    ],
};

impl SearchTool {
    fn saved_archive(&self, tools_dir: &Path) -> PathBuf {
        tools_dir.join(self.binary).with_extension("zip")
    }
}

impl ToolArchive {
    fn matches(&self, bytes: &[u8]) -> bool {
        hex::encode(Sha256::digest(bytes)) == self.sha256
    }
}

pub const CUSTOM_EVERYTHING_INI: &str = "\
[Everything]
run_in_background=0
show_tray_icon=0
check_for_updates_on_startup=0
start_menu_shortcuts=0
desktop_shortcut=0
quick_launch_shortcut=0
context_menu_folder_extensions=0
url_protocol=0
efu_association=0
run_as_admin=0
auto_include_fixed_volumes=1
auto_include_removable_volumes=0
index_size=0
index_date_created=0
index_date_modified=0
index_date_accessed=0
index_attributes=0
fast_size_sort=0
fast_date_modified_sort=0
hide_empty_search_results=1
";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExistingEverythingInstance {
    pub instance_name: Option<String>,
}

pub fn is_game_dir_empty_or_missing(dir: &Path) -> bool {
    if !dir.exists() {
        return true;
    }
    // The uninstaller removed the game and left an empty list, because mods or other files remain.
    let uninstalled = OwnershipRecord::load(dir, OwnedComponent::GameClient)
        .is_some_and(|r| r.origin != OwnershipOrigin::External && r.files.is_empty());
    if uninstalled && !dir.join("launcher.exe").exists() {
        return true;
    }
    if dir.join(".lh-installed.json").is_file() {
        return false;
    }
    only_unfinished_download(dir, true)
}

/// Nothing here but the staging folders of a first download that was cut off. The catalog has its
/// own staging folder and may sit inside the game folder.
fn only_unfinished_download(dir: &Path, may_hold_catalog: bool) -> bool {
    fs::read_dir(dir).is_ok_and(|mut entries| {
        entries.all(|entry| {
            entry.is_ok_and(|e| {
                e.file_name() == ".lh-staging"
                    || may_hold_catalog
                        && e.file_name() == "catalog"
                        && only_unfinished_download(&e.path(), false)
            })
        })
    })
}

/// Detects an already-running system Everything instance so we reuse its index
/// instead of double-indexing all drives.
#[cfg(target_os = "windows")]
pub fn detect_running_everything() -> Option<ExistingEverythingInstance> {
    extern "system" {
        fn FindWindowW(
            lp_class_name: *const u16,
            lp_window_name: *const u16,
        ) -> *mut std::ffi::c_void;
    }

    let checks: &[(&str, Option<&str>)] = &[
        ("EVERYTHING_TASKBAR_NOTIFICATION", None),
        ("EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)", Some("1.5a")),
        ("EVERYTHING_IPC_WNDCLASS", None),
    ];

    for (class_name, inst_name) in checks {
        let wide: Vec<u16> = class_name
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `wide` is a valid NUL-terminated UTF-16 string and `lp_window_name` is null.
        let hwnd = unsafe { FindWindowW(wide.as_ptr(), std::ptr::null()) };
        if !hwnd.is_null() {
            return Some(ExistingEverythingInstance {
                instance_name: inst_name.map(str::to_string),
            });
        }
    }
    None
}

#[cfg(not(target_os = "windows"))]
pub fn detect_running_everything() -> Option<ExistingEverythingInstance> {
    None
}

/// Extracts ONLY the single target executable (case-insensitive filename match) from a ZIP archive,
/// discarding docs, `.lng` files, installers, and all other bloat.
pub fn extract_single_binary_from_zip(
    zip_bytes: &[u8],
    target_filename: &str,
    dest_path: &Path,
) -> Result<(), LauncherError> {
    let reader = Cursor::new(zip_bytes);
    let mut archive = ZipArchive::new(reader)
        .map_err(|e| LauncherError::ProcessFailed(format!("Invalid ZIP archive: {e}")))?;

    let mut matched_index: Option<usize> = None;
    for idx in 0..archive.len() {
        let file = archive
            .by_index(idx)
            .map_err(|e| LauncherError::ProcessFailed(format!("ZIP entry error: {e}")))?;
        if file.is_dir() {
            continue;
        }
        let name = Path::new(file.name())
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        if name.eq_ignore_ascii_case(target_filename) {
            matched_index = Some(idx);
            break;
        }
    }

    let Some(idx) = matched_index else {
        return Err(LauncherError::ProcessFailed(format!(
            "Target binary '{target_filename}' not found inside ZIP archive"
        )));
    };

    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_path = dest_path.with_extension("tmp");
    let mut entry = archive
        .by_index(idx)
        .map_err(|e| LauncherError::ProcessFailed(format!("Failed to open ZIP entry: {e}")))?;
    let mut out = File::create(&tmp_path)?;
    let mut buf = [0u8; 32 * 1024];
    loop {
        let read = entry.read(&mut buf)?;
        if read == 0 {
            break;
        }
        out.write_all(&buf[..read])?;
    }
    out.flush()?;
    drop(out);

    if dest_path.exists() {
        let _ = fs::remove_file(dest_path);
    }
    fs::rename(&tmp_path, dest_path)?;
    Ok(())
}

pub fn ensure_custom_everything_ini(tools_dir: &Path) -> Result<PathBuf, LauncherError> {
    fs::create_dir_all(tools_dir)?;
    let ini_path = tools_dir.join("Everything.ini");
    fs::write(&ini_path, CUSTOM_EVERYTHING_INI)?;
    Ok(ini_path)
}

/// Unpacks a tool downloaded earlier. The archive is checked every time, so a
/// program replaced since the download never runs.
pub fn unpack_saved_tool(tool: &SearchTool, tools_dir: &Path) -> Option<PathBuf> {
    let bytes = fs::read(tool.saved_archive(tools_dir)).ok()?;
    if !tool.archives.iter().any(|archive| archive.matches(&bytes)) {
        return None;
    }
    let dest = tools_dir.join(tool.binary);
    extract_single_binary_from_zip(&bytes, tool.binary, &dest).ok()?;
    Some(dest)
}

/// Downloads a tool and keeps its archive for `unpack_saved_tool`. Call it only
/// after the player agreed to the download.
pub async fn download_tool(
    client: &reqwest::Client,
    tool: &SearchTool,
    tools_dir: &Path,
    cancel: &AtomicBool,
) -> Result<(), LauncherError> {
    let mut last_err = String::new();
    for archive in tool.archives {
        for url in archive.urls {
            if cancel.load(Ordering::SeqCst) {
                return Err(LauncherError::ProcessFailed(
                    "Discovery cancelled".to_string(),
                ));
            }
            let body = async {
                client
                    .get(*url)
                    .send()
                    .await?
                    .error_for_status()?
                    .bytes()
                    .await
            };
            let bytes = match body.await {
                Ok(bytes) => bytes,
                Err(e) => {
                    last_err = format!("{url}: {e}");
                    continue;
                }
            };
            if !archive.matches(&bytes) {
                last_err = format!("{url}: SHA-256 does not match the published release");
                continue;
            }
            fs::create_dir_all(tools_dir)?;
            fs::write(tool.saved_archive(tools_dir), &bytes)?;
            return Ok(());
        }
    }
    Err(LauncherError::ProcessFailed(format!(
        "Failed to obtain {}: {last_err}",
        tool.binary
    )))
}

#[cfg(target_os = "windows")]
fn apply_no_window_tokio(cmd: &mut Command) {
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(target_os = "windows"))]
fn apply_no_window_tokio(_cmd: &mut Command) {}

#[cfg(target_os = "windows")]
fn apply_no_window_std(cmd: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(target_os = "windows"))]
fn apply_no_window_std(_cmd: &mut std::process::Command) {}

/// Spawns portable Everything in an isolated named instance (`AiorilaLH`) without tray icon or window.
pub fn launch_portable_everything(
    everything_exe: &Path,
    custom_ini: &Path,
) -> Result<u32, LauncherError> {
    let mut cmd = std::process::Command::new(everything_exe);
    cmd.arg("-instance")
        .arg(PORTABLE_INSTANCE_NAME)
        .arg("-startup")
        .arg("-minimized")
        .arg("-nodb")
        .arg("-config")
        .arg(custom_ini);
    apply_no_window_std(&mut cmd);
    let child = cmd.spawn().map_err(|e| {
        LauncherError::ProcessFailed(format!("Failed to launch Everything Portable: {e}"))
    })?;
    Ok(child.id())
}

#[cfg(target_os = "windows")]
fn terminate_pid_force(pid: u32) {
    const PROCESS_TERMINATE: u32 = 0x0001;
    extern "system" {
        fn OpenProcess(
            dw_desired_access: u32,
            b_inherit_handle: i32,
            dw_process_id: u32,
        ) -> *mut std::ffi::c_void;
        fn TerminateProcess(h_process: *mut std::ffi::c_void, u_exit_code: u32) -> i32;
        fn CloseHandle(h_object: *mut std::ffi::c_void) -> i32;
    }
    // SAFETY: Standard Win32 handle lifecycle for terminating our own spawned portable Everything PID.
    unsafe {
        let handle = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if !handle.is_null() {
            let _ = TerminateProcess(handle, 0);
            let _ = CloseHandle(handle);
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn terminate_pid_force(_pid: u32) {}

/// Cleanly exits ONLY our isolated portable `AiorilaLH` Everything instance.
/// Never touches a user's running system Everything instance.
pub fn stop_portable_everything(exe_path: Option<&Path>, pid: Option<u32>) {
    if let Some(exe) = exe_path {
        if exe.is_file() {
            let mut cmd = std::process::Command::new(exe);
            cmd.arg("-instance")
                .arg(PORTABLE_INSTANCE_NAME)
                .arg("-exit");
            apply_no_window_std(&mut cmd);
            if let Ok(mut c) = cmd.spawn() {
                let deadline = Instant::now() + Duration::from_millis(350);
                while Instant::now() < deadline {
                    if let Ok(Some(_)) = c.try_wait() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
            }
        }
    }
    if let Some(target_pid) = pid {
        terminate_pid_force(target_pid);
    }
}

/// Polls `es.exe -instance AiorilaLH -get-result-count` until the portable index is ready or cancelled.
pub async fn wait_for_portable_everything_ready(
    es_exe: &Path,
    cancel: &AtomicBool,
    max_wait: Duration,
) -> bool {
    let deadline = Instant::now() + max_wait;
    while Instant::now() < deadline {
        if cancel.load(Ordering::SeqCst) {
            return false;
        }
        let mut cmd = Command::new(es_exe);
        cmd.arg("-instance")
            .arg(PORTABLE_INSTANCE_NAME)
            .arg("-get-result-count");
        apply_no_window_tokio(&mut cmd);
        if let Ok(output) = cmd.output().await {
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
                if let Ok(count) = text.parse::<u64>() {
                    if count > 0 {
                        return true;
                    }
                }
            }
        }
        sleep(Duration::from_millis(150)).await;
    }
    false
}

/// Runs OverField signature queries via `es.exe` and returns unique candidate client directories.
pub async fn run_signature_queries(
    es_exe: &Path,
    instance_name: Option<&str>,
    cancel: &AtomicBool,
) -> Vec<PathBuf> {
    let queries: &[&[&str]] = &[
        &["-n", "25", "exact:OverField_config.ini"],
        &["-n", "30", "exact:pc_package_info.txt"],
        &["-n", "40", "exact:launcher.exe", "OverField"],
    ];

    let mut candidate_dirs: HashMap<String, PathBuf> = HashMap::new();
    for terms in queries {
        if cancel.load(Ordering::SeqCst) {
            return Vec::new();
        }
        let mut cmd = Command::new(es_exe);
        if let Some(inst) = instance_name {
            cmd.arg("-instance").arg(inst);
        }
        for term in *terms {
            cmd.arg(term);
        }
        apply_no_window_tokio(&mut cmd);
        let Ok(output) = cmd.output().await else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        for line in stdout.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let file_path = Path::new(trimmed);
            let Some(parent) = file_path.parent() else {
                continue;
            };
            if is_hard_blocklisted_path(parent) {
                continue;
            }
            if is_preliminary_overfield_client_dir(parent) {
                let key = parent.to_string_lossy().replace('/', "\\").to_lowercase();
                candidate_dirs
                    .entry(key)
                    .or_insert_with(|| parent.to_path_buf());
            }
        }
    }
    candidate_dirs.into_values().collect()
}

/// Flexible preliminary signature check for an OverField client folder.
/// Accepts original game builds as long as core naming signatures exist and the path is not blocklisted.
pub fn is_preliminary_overfield_client_dir(dir: &Path) -> bool {
    if !dir.is_dir() || is_hard_blocklisted_path(dir) {
        return false;
    }
    if !dir.join("launcher.exe").is_file() || !dir.join("launcher_Data").is_dir() {
        return false;
    }
    dir.join("GameAssembly.dll").is_file()
        || dir.join("OverField_config.ini").is_file()
        || dir.join("UnityPlayer.dll").is_file()
}

pub fn validate_preliminary_game_directory(raw_path: &str) -> GameImportValidation {
    let trimmed = raw_path.trim().trim_matches('"');
    let path = Path::new(trimmed);
    if trimmed.is_empty() || !path.is_dir() {
        return GameImportValidation {
            valid: false,
            path: trimmed.to_string(),
            detected_executable: None,
            missing_items: vec!["Directory does not exist".to_string()],
            message: "Selected game directory does not exist".to_string(),
        };
    }

    if is_hard_blocklisted_path(path) {
        return GameImportValidation {
            valid: false,
            path: trimmed.to_string(),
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
    let has_signature = path.join("GameAssembly.dll").is_file()
        || path.join("OverField_config.ini").is_file()
        || path.join("UnityPlayer.dll").is_file();
    if !has_signature {
        missing.push("GameAssembly.dll / OverField_config.ini / UnityPlayer.dll".to_string());
    }

    let valid = missing.is_empty();
    let detected_executable = launcher_exe
        .is_file()
        .then(|| launcher_exe.to_string_lossy().to_string());
    let message = if valid {
        "Verified OverField client signature".to_string()
    } else {
        format!("Missing required game files: {}", missing.join(", "))
    };

    GameImportValidation {
        valid,
        path: trimmed.to_string(),
        detected_executable,
        missing_items: missing,
        message,
    }
}

pub fn score_preliminary_candidates(
    paths: Vec<PathBuf>,
    hint_set: &HashSet<String>,
) -> Vec<ClientCandidate> {
    let mut unique_map: HashMap<String, PathBuf> = HashMap::new();
    for p in paths {
        if is_preliminary_overfield_client_dir(&p) {
            let key = p.to_string_lossy().replace('/', "\\").to_lowercase();
            unique_map.entry(key).or_insert(p);
        }
    }

    let mut stage_ranks: Vec<(u64, u64)> = Vec::new();
    for path in unique_map.values() {
        if is_native_stage_client_path(path) {
            let mtime = fs::metadata(path.join("launcher.exe"))
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs());
            let stamp = extract_native_stage_stamp(path).unwrap_or(0);
            stage_ranks.push((stamp, mtime));
        }
    }
    let best_stage_rank = stage_ranks.into_iter().max();

    let mut candidates: Vec<ClientCandidate> = unique_map
        .into_iter()
        .map(|(key, path)| {
            let is_native = is_native_stage_client_path(&path);
            let from_hint = hint_set.contains(&key);
            let has_config = path.join("OverField_config.ini").is_file();
            let has_pkg_info = path.join("pc_package_info.txt").is_file();
            let plugins_dir = path.join("launcher_Data").join("Plugins").join("x86_64");
            let writable_plugins = plugins_dir.is_dir() && is_directory_writable(&plugins_dir);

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
            if has_config {
                score += 2_000;
                tags.push("OverField_config.ini");
            }
            if writable_plugins {
                score += 500;
                tags.push("Writable Plugins");
            }
            if has_pkg_info {
                score += 300;
                tags.push("pc_package_info.txt");
            }
            if from_hint {
                score += 200;
                tags.push("PlaytestW3 Hint");
            }
            if tags.is_empty() {
                tags.push("Signature Match");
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

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    fn build_sample_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = ZipWriter::new(&mut cursor);
            let opts =
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            for (name, data) in entries {
                writer.start_file(*name, opts).expect("start file");
                writer.write_all(data).expect("write data");
            }
            writer.finish().expect("finish zip");
        }
        cursor.into_inner()
    }

    #[test]
    fn selective_zip_extraction_keeps_only_target_binary() {
        let temp = TempDir::new().expect("tempdir");
        let zip_bytes = build_sample_zip(&[
            ("nested/Everything.lng", b"bloat-lang"),
            ("nested/README.txt", b"bloat-readme"),
            ("nested/es.exe", b"MZ-es-binary"),
        ]);
        let dest = temp.path().join("es.exe");
        extract_single_binary_from_zip(&zip_bytes, "es.exe", &dest).expect("extract");

        assert!(dest.is_file());
        assert_eq!(fs::read(&dest).expect("read"), b"MZ-es-binary");
        assert!(!temp.path().join("Everything.lng").exists());
        assert!(!temp.path().join("README.txt").exists());
    }

    #[test]
    fn a_saved_tool_runs_only_while_its_archive_matches_the_published_hash() {
        let temp = TempDir::new().expect("tempdir");
        let zip_bytes = build_sample_zip(&[("es.exe", b"MZ-es-binary")]);
        let sha256: &'static str = hex::encode(Sha256::digest(&zip_bytes)).leak();
        let archives: &'static [ToolArchive] = vec![ToolArchive { urls: &[], sha256 }].leak();
        let tool = SearchTool {
            binary: "es.exe",
            archives,
        };
        let exe = temp.path().join("es.exe");

        // A program left by an older version was never checked, so it does not count.
        fs::write(&exe, b"unknown").expect("write");
        assert!(unpack_saved_tool(&tool, temp.path()).is_none());

        // A changed program is replaced by the one in the archive.
        fs::write(temp.path().join("es.zip"), &zip_bytes).expect("write");
        assert_eq!(unpack_saved_tool(&tool, temp.path()), Some(exe.clone()));
        assert_eq!(fs::read(&exe).expect("read"), b"MZ-es-binary");

        let other = build_sample_zip(&[("es.exe", b"MZ-other")]);
        fs::write(temp.path().join("es.zip"), other).expect("write");
        assert!(unpack_saved_tool(&tool, temp.path()).is_none());
    }

    #[test]
    fn custom_everything_ini_disables_background_tray_and_shortcuts() {
        let temp = TempDir::new().expect("tempdir");
        let ini_path = ensure_custom_everything_ini(temp.path()).expect("ini");
        let content = fs::read_to_string(ini_path).expect("read ini");
        assert!(content.contains("run_in_background=0"));
        assert!(content.contains("show_tray_icon=0"));
        assert!(content.contains("check_for_updates_on_startup=0"));
        assert!(content.contains("start_menu_shortcuts=0"));
        assert!(content.contains("desktop_shortcut=0"));
        assert!(content.contains("run_as_admin=0"));
    }

    #[test]
    fn preliminary_validation_accepts_core_signature_and_blocks_vault() {
        let temp = TempDir::new().expect("tempdir");
        let valid_client = temp.path().join("MyOverField");
        fs::create_dir_all(valid_client.join("launcher_Data")).expect("mkdir");
        fs::write(valid_client.join("launcher.exe"), b"exe").expect("exe");
        fs::write(valid_client.join("OverField_config.ini"), b"[cfg]").expect("cfg");
        assert!(is_preliminary_overfield_client_dir(&valid_client));
        assert!(validate_preliminary_game_directory(&valid_client.to_string_lossy()).valid);

        let vault_client = temp.path().join("PreservationVault").join("Client");
        fs::create_dir_all(vault_client.join("launcher_Data")).expect("mkdir");
        fs::write(vault_client.join("launcher.exe"), b"exe").expect("exe");
        fs::write(vault_client.join("GameAssembly.dll"), b"dll").expect("dll");
        assert!(!is_preliminary_overfield_client_dir(&vault_client));
        assert!(!validate_preliminary_game_directory(&vault_client.to_string_lossy()).valid);
    }

    #[test]
    fn a_first_download_that_was_cut_off_still_counts_as_not_installed() {
        let dir = tempfile::TempDir::new().unwrap();
        let game = dir.path();
        fs::create_dir_all(game.join(".lh-staging/W1/launcher_Data")).unwrap();
        fs::create_dir_all(game.join("catalog/.lh-staging/W1")).unwrap();
        assert!(is_game_dir_empty_or_missing(game));
        fs::write(game.join("catalog/data.bin"), "x").unwrap();
        assert!(!is_game_dir_empty_or_missing(game));
        fs::remove_file(game.join("catalog/data.bin")).unwrap();
        fs::write(game.join("GameAssembly.dll"), "x").unwrap();
        assert!(!is_game_dir_empty_or_missing(game));
    }
}
