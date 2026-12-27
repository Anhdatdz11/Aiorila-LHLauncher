//! Leaves nothing of this program behind.
//!
//! Windows cannot delete a program that is running. When the launcher folder is being removed, a
//! copy of this program in the temp folder waits for the window to close and deletes the one file
//! that was left, with the same checks as everything else. The copy is then deleted by Windows'
//! own `cmd.exe`, whose command line contains nothing but the random name chosen here.
//! (`FILE_FLAG_DELETE_ON_CLOSE` would be simpler, but Windows ignores it for a running program.)

use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use lh_tuf_core::ownership::UNINSTALLER_EXE;
use uuid::Uuid;

use crate::engine::remove_default_parent;
use crate::inventory::{program_root_of, Env};
use crate::safefs::{
    delete_file, display_path, list, remove_empty_dir, remove_empty_root, Deleted, SafeRoot,
};
use crate::shell;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const SYNCHRONIZE: u32 = 0x0010_0000;
const COPY_PREFIX: &str = "AiorilaLH-Uninstall-";
const WEB_DATA_PREFIX: &str = "AiorilaLH-Uninstaller-";

#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
    fn WaitForSingleObject(handle: *mut std::ffi::c_void, ms: u32) -> u32;
    fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
}

/// Private folder for this window's web data, so the launcher's own data is never touched.
pub fn web_data_dir() -> PathBuf {
    std::env::temp_dir().join(format!("{WEB_DATA_PREFIX}{}", std::process::id()))
}

/// Deletes the folder from [`web_data_dir`]. Its browser processes need a moment to let go.
pub fn remove_web_data(env: &Env, dir: &Path) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let Ok(Some(root)) = SafeRoot::open(dir, &env.protected) else {
            return;
        };
        let found = list(&root, Path::new(""), 100_000, &|_| false);
        for f in &found.files {
            delete_file(&root, &f.rel, None);
        }
        for d in found.dirs.iter().rev() {
            remove_empty_dir(&root, d);
        }
        if remove_empty_root(&root, &env.protected) || Instant::now() > deadline {
            return;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Starts the temporary copy that deletes this program after it exits.
pub fn schedule_self_removal(lang: &str) -> std::io::Result<()> {
    let me = std::env::current_exe()?;
    let copy = std::env::temp_dir().join(format!("{COPY_PREFIX}{}.exe", Uuid::new_v4().simple()));
    fs::copy(&me, &copy)?;
    Command::new(&copy)
        .arg("--finish")
        .arg(std::process::id().to_string())
        .arg(&me)
        .args(["--lang", lang])
        .current_dir(std::env::temp_dir())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(drop)
        .inspect_err(|_| {
            let _ = fs::remove_file(&copy);
        })
}

/// Web data of an earlier run that was cut short, for example by a power failure.
pub fn is_old_web_data(name: &str) -> bool {
    name.strip_prefix(WEB_DATA_PREFIX)
        .and_then(|pid| pid.parse::<u32>().ok())
        .is_some_and(|pid| name == format!("{WEB_DATA_PREFIX}{pid}") && pid != std::process::id())
}

pub fn is_copy_name(name: &str) -> bool {
    name.strip_prefix(COPY_PREFIX)
        .and_then(|n| n.strip_suffix(".exe"))
        .is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Last act of the temporary copy: has Windows delete it once it has ended. Gives up after 30 s.
pub fn remove_this_copy(env: &Env) {
    let (Some(me), Some(system)) = (&env.self_exe, shell::system_dir()) else {
        return;
    };
    let name = me.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let Some(dir) = me.parent().filter(|_| is_copy_name(name)) else {
        return;
    };
    let script = format!(
        "for /l %i in (1,1,30) do if exist {name} (ping -n 2 127.0.0.1 >nul & del /f /q {name} 2>nul)"
    );
    let _ = Command::new(system.join("cmd.exe"))
        .raw_arg(format!("/d /c \"{script}\""))
        .current_dir(dir)
        // Programs lying in the temp folder must not be picked up instead of Windows' own.
        .env("PATH", &system)
        .env("NoDefaultCurrentDirectoryInExePath", "1")
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

/// Runs in the temporary copy. Returns the path that could not be deleted, if any.
pub fn finish(env: &Env, parent_pid: u32, target: &Path) -> Result<(), String> {
    // SAFETY: plain wait on a handle that is closed right after.
    unsafe {
        let parent = OpenProcess(SYNCHRONIZE, 0, parent_pid);
        if !parent.is_null() {
            WaitForSingleObject(parent, 60_000);
            CloseHandle(parent);
        }
    }
    let shown = display_path(target);
    // The path comes from the command line, so it gets the same checks as everything else.
    let is_uninstaller = target
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case(UNINSTALLER_EXE));
    let root_path = program_root_of(target)
        .filter(|_| is_uninstaller)
        .ok_or_else(|| shown.clone())?;
    let root = match SafeRoot::open(&root_path, &env.protected) {
        Ok(Some(root)) => root,
        Ok(None) => return Ok(()),
        Err(_) => return Err(shown),
    };
    let rel = target.strip_prefix(&root_path).map_err(|_| shown.clone())?;
    let deadline = Instant::now() + Duration::from_secs(20);
    while !matches!(
        delete_file(&root, rel, None),
        Deleted::Yes(_) | Deleted::Absent
    ) {
        if Instant::now() > deadline {
            return Err(shown);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    for dir in rel
        .ancestors()
        .skip(1)
        .filter(|d| !d.as_os_str().is_empty())
    {
        remove_empty_dir(&root, dir);
    }
    if remove_empty_root(&root, &env.protected) {
        remove_default_parent(env, root.path());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_random_names_ever_reach_the_command_line() {
        assert!(is_copy_name(
            "AiorilaLH-Uninstall-91efca3c24a447eba182af8bb01d104e.exe"
        ));
        for bad in [
            "AiorilaLH-Uninstall-.exe",
            "AiorilaLH-Uninstall-91efca3c24a447eba182af8bb01d104&.exe",
            "AiorilaLH-Uninstall-*.exe",
            "Uninstaller.exe",
            "",
        ] {
            assert!(!is_copy_name(bad), "{bad}");
        }
    }
}
