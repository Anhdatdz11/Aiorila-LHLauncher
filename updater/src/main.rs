use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;

use chrono::Utc;
use lh_tuf_core::ownership::{
    hashed_entry, is_version_dir_name, record_written_files, OwnedComponent,
};
use lh_tuf_core::{
    atomic_swap_with_rollback, embedded_public_key_bytes, embedded_public_key_hex,
    validate_manifest_rel_path, SwapFaultHook, TufError,
};

#[derive(Debug, Clone)]
pub struct UpdaterArgs {
    pub parent_pid: u32,
    pub staging: PathBuf,
    pub target: PathBuf,
    pub backup: PathBuf,
    pub relaunch: PathBuf,
    pub wait_timeout_secs: u64,
    pub no_relaunch: bool,
    pub log_path: Option<PathBuf>,
}

fn parse_args(args: &[String]) -> Result<UpdaterArgs, String> {
    let mut parent_pid: Option<u32> = None;
    let mut staging: Option<PathBuf> = None;
    let mut target: Option<PathBuf> = None;
    let mut backup: Option<PathBuf> = None;
    let mut relaunch: Option<PathBuf> = None;
    let mut wait_timeout_secs: u64 = 30;
    let mut no_relaunch = false;
    let mut log_path: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--parent-pid" => {
                i += 1;
                let v = args.get(i).ok_or("Missing value for --parent-pid")?;
                parent_pid = Some(
                    v.parse()
                        .map_err(|e| format!("Invalid --parent-pid: {e}"))?,
                );
            }
            "--staging" => {
                i += 1;
                staging = Some(PathBuf::from(
                    args.get(i).ok_or("Missing value for --staging")?,
                ));
            }
            "--target" => {
                i += 1;
                target = Some(PathBuf::from(
                    args.get(i).ok_or("Missing value for --target")?,
                ));
            }
            "--backup" => {
                i += 1;
                backup = Some(PathBuf::from(
                    args.get(i).ok_or("Missing value for --backup")?,
                ));
            }
            "--relaunch" => {
                i += 1;
                relaunch = Some(PathBuf::from(
                    args.get(i).ok_or("Missing value for --relaunch")?,
                ));
            }
            "--wait-timeout-secs" => {
                i += 1;
                let v = args.get(i).ok_or("Missing value for --wait-timeout-secs")?;
                wait_timeout_secs = v
                    .parse()
                    .map_err(|e| format!("Invalid --wait-timeout-secs: {e}"))?;
            }
            "--no-relaunch" => no_relaunch = true,
            "--log" => {
                i += 1;
                log_path = Some(PathBuf::from(args.get(i).ok_or("Missing value for --log")?));
            }
            other => return Err(format!("Unknown argument: {other}")),
        }
        i += 1;
    }

    Ok(UpdaterArgs {
        parent_pid: parent_pid.ok_or("Missing --parent-pid")?,
        staging: staging.ok_or("Missing --staging")?,
        target: target.ok_or("Missing --target")?,
        backup: backup.ok_or("Missing --backup")?,
        relaunch: relaunch.ok_or("Missing --relaunch")?,
        wait_timeout_secs,
        no_relaunch,
        log_path,
    })
}

fn append_log(log_file: &Path, line: &str) {
    if let Some(parent) = log_file.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(log_file) {
        let ts = Utc::now().to_rfc3339();
        let _ = writeln!(f, "[{ts}] {line}");
    }
}

#[cfg(target_os = "windows")]
fn wait_for_parent_exit(pid: u32, timeout: Duration) -> Result<(), String> {
    if pid == 0 {
        return Ok(());
    }
    const SYNCHRONIZE: u32 = 0x0010_0000;
    const WAIT_OBJECT_0: u32 = 0;
    const WAIT_TIMEOUT: u32 = 0x0000_0102;

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
        fn WaitForSingleObject(handle: *mut std::ffi::c_void, ms: u32) -> u32;
        fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
    }

    // SAFETY: Standard Win32 synchronization handle lifecycle.
    unsafe {
        let handle = OpenProcess(SYNCHRONIZE, 0, pid);
        if handle.is_null() {
            // Parent process already exited.
            return Ok(());
        }
        let ms = u32::try_from(timeout.as_millis()).unwrap_or(30_000);
        let res = WaitForSingleObject(handle, ms);
        CloseHandle(handle);
        match res {
            WAIT_OBJECT_0 => Ok(()),
            WAIT_TIMEOUT => Err(format!(
                "Timed out waiting for parent process PID {pid} to exit"
            )),
            other => Err(format!(
                "WaitForSingleObject returned unexpected code {other}"
            )),
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn wait_for_parent_exit(_pid: u32, _timeout: Duration) -> Result<(), String> {
    Ok(())
}

fn collect_relative_files(
    base: &Path,
    current: &Path,
    out: &mut Vec<PathBuf>,
) -> Result<(), TufError> {
    for entry in fs::read_dir(current)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_relative_files(base, &path, out)?;
        } else if path.is_file() {
            let rel = path.strip_prefix(base).map_err(|_| TufError::UnsafePath {
                path: path.to_string_lossy().to_string(),
                reason: "failed to strip staging prefix".to_string(),
            })?;
            let clean = validate_manifest_rel_path(&rel.to_string_lossy(), base)?;
            out.push(clean);
        }
    }
    Ok(())
}

pub fn run_update_transaction(
    staging: &Path,
    target: &Path,
    backup: &Path,
    fault_hook: Option<SwapFaultHook<'_>>,
) -> Result<usize, TufError> {
    if !staging.is_dir() {
        return Err(TufError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("staging directory does not exist: {}", staging.display()),
        )));
    }
    let mut rel_files = Vec::new();
    collect_relative_files(staging, staging, &mut rel_files)?;
    rel_files.sort();
    atomic_swap_with_rollback(staging, target, backup, &rel_files, fault_hook)?;
    Ok(rel_files.len())
}

/// Adds the files of this update to the launcher's ownership list, which the uninstaller reads.
fn record_update(staging: &Path, target: &Path, rel_files: &[PathBuf]) -> Result<(), TufError> {
    let version = staging
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| is_version_dir_name(n))
        .unwrap_or_default();
    let files = rel_files
        .iter()
        .filter_map(|rel| hashed_entry(target, &rel.to_string_lossy()))
        .collect();
    record_written_files(target, OwnedComponent::Launcher, version, files)
}

fn relaunch_binary(relaunch_exe: &Path) -> Result<(), String> {
    if !relaunch_exe.is_file() {
        return Err(format!(
            "Relaunch executable missing: {}",
            relaunch_exe.display()
        ));
    }
    let mut cmd = Command::new(relaunch_exe);
    if let Some(parent) = relaunch_exe.parent() {
        cmd.current_dir(parent);
    }
    cmd.spawn()
        .map_err(|e| format!("Failed to relaunch '{}': {e}", relaunch_exe.display()))?;
    Ok(())
}

fn execute(args: &UpdaterArgs) -> Result<(), String> {
    let log_file = args
        .log_path
        .clone()
        .unwrap_or_else(|| args.target.join("updater.log"));
    append_log(
        &log_file,
        &format!(
            "Updater started: parent_pid={} staging={} target={}",
            args.parent_pid,
            args.staging.display(),
            args.target.display()
        ),
    );

    if let Err(err) =
        wait_for_parent_exit(args.parent_pid, Duration::from_secs(args.wait_timeout_secs))
    {
        append_log(&log_file, &format!("ERROR waiting for parent exit: {err}"));
        return Err(err);
    }

    // Small settle delay on Windows so file locks on the parent exe clear completely.
    std::thread::sleep(Duration::from_millis(250));

    let mut staged = Vec::new();
    let _ = collect_relative_files(&args.staging, &args.staging, &mut staged);
    match run_update_transaction(&args.staging, &args.target, &args.backup, None) {
        Ok(count) => {
            append_log(
                &log_file,
                &format!("Applied {count} updated file(s) successfully."),
            );
            // The update is already in place, so a list that cannot be written is only logged.
            if let Err(err) = record_update(&args.staging, &args.target, &staged) {
                append_log(
                    &log_file,
                    &format!("WARNING: ownership list not updated: {err}"),
                );
            }
            let _ = fs::remove_dir_all(&args.staging);
            let _ = fs::remove_dir_all(&args.backup);
        }
        Err(err) => {
            append_log(
                &log_file,
                &format!("ERROR during swap (rolled back automatically): {err}"),
            );
            return Err(err.to_string());
        }
    }

    if !args.no_relaunch {
        if let Err(err) = relaunch_binary(&args.relaunch) {
            append_log(&log_file, &format!("ERROR relaunching app: {err}"));
            return Err(err);
        }
        append_log(
            &log_file,
            &format!("Relaunched '{}'.", args.relaunch.display()),
        );
    }
    Ok(())
}

fn main() -> ExitCode {
    let raw_args: Vec<String> = env::args().skip(1).collect();
    if raw_args.len() == 1 && raw_args[0] == "--print-pubkey" {
        if let Err(err) = embedded_public_key_bytes() {
            eprintln!("Invalid embedded Ed25519 trust anchor: {err}");
            return ExitCode::FAILURE;
        }
        println!("{}", embedded_public_key_hex());
        return ExitCode::SUCCESS;
    }
    if let Err(err) = embedded_public_key_bytes() {
        eprintln!("Invalid embedded Ed25519 trust anchor: {err}");
        return ExitCode::FAILURE;
    }
    let args = match parse_args(&raw_args) {
        Ok(a) => a,
        Err(err) => {
            eprintln!("Updater argument error: {err}");
            return ExitCode::FAILURE;
        }
    };
    match execute(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("Updater failed: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn updater_swaps_files_cleanly_on_success() {
        let tmp = TempDir::new().unwrap();
        let staging = tmp.path().join("staging");
        let target = tmp.path().join("target");
        let backup = tmp.path().join("backup");

        fs::create_dir_all(&staging).unwrap();
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("aiorila-lhlauncher.exe"), b"OLD_EXE").unwrap();
        fs::write(target.join("resources.pak"), b"OLD_PAK").unwrap();
        fs::write(staging.join("aiorila-lhlauncher.exe"), b"NEW_EXE").unwrap();
        fs::write(staging.join("resources.pak"), b"NEW_PAK").unwrap();

        let count = run_update_transaction(&staging, &target, &backup, None).expect("swap ok");
        assert_eq!(count, 2);
        assert_eq!(
            fs::read(target.join("aiorila-lhlauncher.exe")).unwrap(),
            b"NEW_EXE"
        );
        assert_eq!(fs::read(target.join("resources.pak")).unwrap(), b"NEW_PAK");
    }

    #[test]
    fn updated_files_are_added_to_the_ownership_list() {
        let tmp = TempDir::new().unwrap();
        let target = tmp.path().join("target");
        fs::create_dir_all(target.join("0.9.2")).unwrap();
        fs::write(target.join("AiorilaLH.exe"), b"new").unwrap();
        fs::write(target.join("0.9.2").join("Updater.exe"), b"upd").unwrap();
        let rels = [
            PathBuf::from("AiorilaLH.exe"),
            Path::new("0.9.2").join("Updater.exe"),
        ];
        record_update(&tmp.path().join("staging").join("0.9.2"), &target, &rels).unwrap();
        let record =
            lh_tuf_core::ownership::OwnershipRecord::load(&target, OwnedComponent::Launcher)
                .unwrap();
        assert_eq!(record.version, "0.9.2");
        let paths: Vec<_> = record.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["0.9.2/Updater.exe", "AiorilaLH.exe"]);
    }

    #[test]
    fn updater_rolls_back_all_files_on_mid_swap_io_error() {
        let tmp = TempDir::new().unwrap();
        let staging = tmp.path().join("staging");
        let target = tmp.path().join("target");
        let backup = tmp.path().join("backup");

        fs::create_dir_all(&staging).unwrap();
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("a.exe"), b"OLD_A").unwrap();
        fs::write(target.join("b.dll"), b"OLD_B").unwrap();
        fs::write(staging.join("a.exe"), b"NEW_A").unwrap();
        fs::write(staging.join("b.dll"), b"NEW_B").unwrap();

        let fault = |p: &Path| -> std::io::Result<()> {
            if p == Path::new("b.dll") {
                Err(std::io::Error::other("simulated locked DLL"))
            } else {
                Ok(())
            }
        };

        let err = run_update_transaction(&staging, &target, &backup, Some(&fault))
            .expect_err("must fail and roll back");
        assert!(matches!(
            err,
            TufError::SwapFailed {
                rollback_ok: true,
                ..
            }
        ));
        assert_eq!(fs::read(target.join("a.exe")).unwrap(), b"OLD_A");
        assert_eq!(fs::read(target.join("b.dll")).unwrap(), b"OLD_B");
    }
}
