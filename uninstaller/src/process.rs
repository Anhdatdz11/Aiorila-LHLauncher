//! Finds and stops programs that run from the launcher's own folders.
//!
//! A process is recognised by the full path of its executable, never by its name alone, and the
//! path is checked again on the very handle that is used to stop it.

use std::ffi::c_void;
use std::fs::OpenOptions;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

use lh_tuf_core::activity;
use lh_tuf_core::ownership::path_key;
use serde::Serialize;

use crate::inventory::{mask, Component, Inventory};
use crate::safefs::display_path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Launcher,
    Updater,
    Backend,
    Tool,
    Game,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Running {
    pub pid: u32,
    pub kind: Kind,
    pub path: String,
}

const QUERY: u32 = 0x1000;
const TERMINATE: u32 = 0x1;
const SYNCHRONIZE: u32 = 0x0010_0000;
const WM_CLOSE: u32 = 0x10;

#[repr(C)]
struct ProcessEntry {
    size: u32,
    usage: u32,
    pid: u32,
    heap: usize,
    module: u32,
    threads: u32,
    parent: u32,
    priority: i32,
    flags: u32,
    exe: [u16; 260],
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> *mut c_void;
    fn Process32FirstW(snapshot: *mut c_void, entry: *mut ProcessEntry) -> i32;
    fn Process32NextW(snapshot: *mut c_void, entry: *mut ProcessEntry) -> i32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn QueryFullProcessImageNameW(
        process: *mut c_void,
        flags: u32,
        buf: *mut u16,
        len: *mut u32,
    ) -> i32;
    fn TerminateProcess(process: *mut c_void, code: u32) -> i32;
    fn WaitForSingleObject(handle: *mut c_void, ms: u32) -> u32;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn GetCurrentProcessId() -> u32;
}

#[link(name = "user32")]
extern "system" {
    fn EnumWindows(callback: extern "system" fn(*mut c_void, isize) -> i32, param: isize) -> i32;
    fn GetWindowThreadProcessId(window: *mut c_void, pid: *mut u32) -> u32;
    fn IsWindowVisible(window: *mut c_void) -> i32;
    fn PostMessageW(window: *mut c_void, message: u32, wparam: usize, lparam: isize) -> i32;
}

struct Process(*mut c_void);

impl Process {
    fn open(pid: u32, access: u32) -> Option<Self> {
        // SAFETY: opening by id has no preconditions; a null result is handled.
        let h = unsafe { OpenProcess(access, 0, pid) };
        (!h.is_null()).then_some(Self(h))
    }

    fn path(&self) -> Option<String> {
        let mut buf = vec![0_u16; 33_000];
        let mut len = buf.len() as u32;
        // SAFETY: `len` holds the capacity of `buf` and receives the written length.
        let ok = unsafe { QueryFullProcessImageNameW(self.0, 0, buf.as_mut_ptr(), &mut len) } != 0;
        ok.then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }

    fn exited_within(&self, wait: Duration) -> bool {
        // SAFETY: the handle was opened with SYNCHRONIZE.
        unsafe { WaitForSingleObject(self.0, wait.as_millis() as u32) == 0 }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: closes the handle opened in `open` exactly once.
        unsafe { CloseHandle(self.0) };
    }
}

fn all_pids() -> Vec<u32> {
    let mut pids = Vec::new();
    // SAFETY: standard snapshot iteration with a correctly sized, zeroed entry.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(0x2, 0);
        if snapshot.is_null() || snapshot as isize == -1 {
            return pids;
        }
        let mut entry: ProcessEntry = std::mem::zeroed();
        entry.size = size_of::<ProcessEntry>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry) != 0;
        while more {
            pids.push(entry.pid);
            more = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
    }
    pids
}

/// Which part of the installation an executable belongs to, judged by its full path.
fn classify(inv: &Inventory, path: &str) -> Option<Kind> {
    let key = path_key(path);
    let inside = |root: &Path| {
        key.strip_prefix(&format!("{}\\", path_key(&root.to_string_lossy())))
            .map(str::to_string)
    };
    if inv.backend_roots.iter().any(|r| inside(r).is_some()) {
        return Some(Kind::Backend);
    }
    if inv.game_roots.iter().any(|r| inside(r).is_some()) {
        return Some(Kind::Game);
    }
    for rel in inv.launcher_roots.iter().filter_map(|r| inside(r)) {
        let name = rel.rsplit('\\').next().unwrap_or("");
        let depth = rel.matches('\\').count();
        match name {
            "aiorilalh.exe" if depth == 0 => return Some(Kind::Launcher),
            "updater.exe" if depth <= 1 => return Some(Kind::Updater),
            _ if rel.contains(r"\tools\everything\") => return Some(Kind::Tool),
            _ => {}
        }
    }
    None
}

pub fn find(inv: &Inventory) -> Vec<Running> {
    // SAFETY: no preconditions.
    let me = unsafe { GetCurrentProcessId() };
    let mut found: Vec<Running> = all_pids()
        .into_iter()
        .filter(|&pid| pid != 0 && pid != me)
        .filter_map(|pid| {
            let path = Process::open(pid, QUERY)?.path()?;
            let kind = classify(inv, &path)?;
            Some(Running {
                pid,
                kind,
                path: display_path(Path::new(&path)),
            })
        })
        .collect();
    found.sort_by_key(|r| (r.kind, r.pid));
    found
}

extern "system" fn collect_windows(window: *mut c_void, param: isize) -> i32 {
    // SAFETY: `param` is the pointer to the vector owned by `ask_to_close`, alive during the call.
    let (pid, list) = unsafe { &mut *(param as *mut (u32, Vec<usize>)) };
    let mut owner = 0;
    // SAFETY: the window handle comes from EnumWindows.
    unsafe {
        GetWindowThreadProcessId(window, &mut owner);
        if owner == *pid && IsWindowVisible(window) != 0 {
            list.push(window as usize);
        }
    }
    1
}

/// Same as the player pressing the window's close button.
fn ask_to_close(pid: u32) -> bool {
    let mut state: (u32, Vec<usize>) = (pid, Vec::new());
    // SAFETY: the callback only runs during this call and uses `state` as described above.
    unsafe {
        EnumWindows(collect_windows, (&raw mut state) as isize);
        for &window in &state.1 {
            PostMessageW(window as *mut c_void, WM_CLOSE, 0, 0);
        }
    }
    !state.1.is_empty()
}

/// Stops one process: first politely, then by force. Never forces an updater, because that could
/// leave a half-replaced launcher.
pub fn stop(target: &Running) -> bool {
    let Some(process) = Process::open(target.pid, QUERY | TERMINATE | SYNCHRONIZE) else {
        // Already gone, or started with higher rights than this program.
        return Process::open(target.pid, QUERY).is_none();
    };
    let still_the_same = || {
        process
            .path()
            .is_some_and(|p| path_key(&p) == path_key(&target.path))
    };
    if !still_the_same() {
        // The id now belongs to some other program.
        return true;
    }
    if target.kind == Kind::Updater {
        return process.exited_within(Duration::from_secs(30));
    }
    let polite = match target.kind {
        Kind::Launcher | Kind::Game if ask_to_close(target.pid) => Duration::from_secs(8),
        // The server and tools have no window. Closing the launcher ends them shortly after.
        _ => Duration::from_secs(2),
    };
    if process.exited_within(polite) {
        return true;
    }
    if !still_the_same() {
        return true;
    }
    // SAFETY: the handle has TERMINATE access and was just confirmed to be our own program.
    unsafe { TerminateProcess(process.0, 1) };
    process.exited_within(Duration::from_secs(5))
}

/// True while any program has the file open.
fn in_use(path: &Path) -> bool {
    let shared_out = || {
        OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(path)
            .is_err_and(|e| matches!(e.raw_os_error(), Some(32 | 33)))
    };
    // A virus scanner or the search index may hold a file for an instant.
    shared_out()
        && (0..3).all(|_| {
            std::thread::sleep(Duration::from_millis(80));
            shared_out()
        })
}

/// The programs that have to be closed before the selected components can go. Clearing a cache,
/// logs or other files nobody has open leaves the launcher running.
pub fn to_close(inv: &Inventory, selected: u16) -> Vec<Running> {
    use Component::{
        Backend, Cache, Catalog, Config, Game, GameData, GameRegistry, Launcher, Profiles, Saves,
        Temp,
    };
    let mut running = find(inv);
    if running.is_empty() || selected == 0 {
        return Vec::new();
    }
    // Programs themselves, and settings the launcher keeps in memory and would write back.
    if selected & mask(&[Launcher, Backend, Game, Catalog, Config, Profiles, Saves]) != 0 {
        return running;
    }
    let downloads = mask(&[Cache, Temp]);
    if selected & downloads != 0 && activity::transfer_running() {
        return running;
    }
    // The game writes its own data when it exits, so only the game matters for these two.
    let of_game = mask(&[GameData, GameRegistry]);
    let held = inv
        .items
        .iter()
        .filter(|i| i.owners & selected & !of_game != 0)
        .any(|i| in_use(&inv.roots[i.root].join(&i.rel)));
    if !held {
        running.retain(|r| r.kind == Kind::Game && selected & of_game != 0);
    }
    running
}

/// Stops what is in the way, launcher first since it closes the server and game itself.
pub fn stop_for(inv: &Inventory, selected: u16) -> Vec<Running> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let running = to_close(inv, selected);
        let Some(first) = running.first() else {
            return running;
        };
        if Instant::now() > deadline || !stop(first) {
            return to_close(inv, selected);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn processes_are_recognised_by_location_not_name() {
        let inv = Inventory {
            launcher_roots: vec![PathBuf::from(r"\\?\D:\LH")],
            backend_roots: vec![PathBuf::from(r"\\?\D:\LH\Backend")],
            game_roots: vec![PathBuf::from(r"\\?\E:\Game")],
            ..Inventory::default()
        };
        let kind = |p: &str| classify(&inv, p);
        assert_eq!(kind(r"D:\LH\AiorilaLH.exe"), Some(Kind::Launcher));
        assert_eq!(kind(r"D:\LH\0.9.1\Updater.exe"), Some(Kind::Updater));
        assert_eq!(
            kind(r"D:\LH\0.9.1\tools\everything\Everything.exe"),
            Some(Kind::Tool)
        );
        assert_eq!(
            kind(r"D:\LH\Backend\runtime\python.exe"),
            Some(Kind::Backend)
        );
        assert_eq!(kind(r"E:\Game\launcher.exe"), Some(Kind::Game));
        for other in [
            r"D:\Other\AiorilaLH.exe",
            r"D:\LH-copy\AiorilaLH.exe",
            r"C:\Python\python.exe",
            r"C:\Servers\lh-server.exe",
            r"D:\LH\mytool.exe",
            r"C:\Program Files\Everything\Everything.exe",
        ] {
            assert_eq!(kind(other), None, "{other}");
        }
    }
}
