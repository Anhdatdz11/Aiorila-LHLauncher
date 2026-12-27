use std::path::Path;

use crate::error::LauncherError;

#[cfg(target_os = "windows")]
pub fn find_running_conflicting_processes() -> Vec<String> {
    use std::ffi::c_void;
    use std::mem::size_of;

    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const MAX_PATH: usize = 260;

    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; MAX_PATH],
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> *mut c_void;
        fn Process32FirstW(h_snapshot: *mut c_void, lppe: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(h_snapshot: *mut c_void, lppe: *mut ProcessEntry32W) -> i32;
        fn CloseHandle(h_object: *mut c_void) -> i32;
    }

    let mut conflicts = Vec::new();
    let invalid_handle = (-1_isize) as *mut c_void;

    // SAFETY: Standard Win32 Toolhelp32 snapshot iteration with valid initialized struct size.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot.is_null() || snapshot == invalid_handle {
            return conflicts;
        }
        let mut entry = ProcessEntry32W {
            dw_size: size_of::<ProcessEntry32W>() as u32,
            cnt_usage: 0,
            th32_process_id: 0,
            th32_default_heap_id: 0,
            th32_module_id: 0,
            cnt_threads: 0,
            th32_parent_process_id: 0,
            pc_pri_class_base: 0,
            dw_flags: 0,
            sz_exe_file: [0; MAX_PATH],
        };

        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                let len = entry
                    .sz_exe_file
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(MAX_PATH);
                let exe_name = String::from_utf16_lossy(&entry.sz_exe_file[..len]);
                let lower = exe_name.to_ascii_lowercase();
                if lower == "launcher.exe" || lower == "lh-server.exe" {
                    conflicts.push(format!("{exe_name} (PID {})", entry.th32_process_id));
                }
                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
    }

    conflicts
}

#[cfg(not(target_os = "windows"))]
pub fn find_running_conflicting_processes() -> Vec<String> {
    Vec::new()
}

pub fn ensure_no_conflicting_processes(managed_running: bool) -> Result<(), LauncherError> {
    if managed_running {
        return Err(LauncherError::ProcessConflict(
            "OverField session managed by Launcher is currently active. Please close the game first."
                .to_string(),
        ));
    }
    let conflicts = find_running_conflicting_processes();
    if !conflicts.is_empty() {
        return Err(LauncherError::ProcessConflict(format!(
            "Close running game/server process(es) first: {}",
            conflicts.join(", ")
        )));
    }
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn get_available_disk_space(path: &Path) -> Result<u64, LauncherError> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(
            lp_directory_name: *const u16,
            lp_free_bytes_available_to_caller: *mut u64,
            lp_total_number_of_bytes: *mut u64,
            lp_total_number_of_free_bytes: *mut u64,
        ) -> i32;
    }

    let mut probe = path.to_path_buf();
    while !probe.exists() {
        if let Some(parent) = probe.parent() {
            probe = parent.to_path_buf();
        } else {
            break;
        }
    }

    let wide: Vec<u16> = probe
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut free_avail: u64 = 0;
    let mut total: u64 = 0;
    let mut total_free: u64 = 0;

    // SAFETY: `wide` is NUL-terminated UTF-16 and output pointers are valid stack locals.
    let ok =
        unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free_avail, &mut total, &mut total_free) };
    if ok == 0 {
        return Err(LauncherError::Io(std::io::Error::last_os_error()));
    }
    Ok(free_avail)
}

#[cfg(not(target_os = "windows"))]
pub fn get_available_disk_space(_path: &Path) -> Result<u64, LauncherError> {
    Ok(u64::MAX)
}

/// Requires `required_bytes` plus a 20% headroom buffer (minimum 128 MB when non-zero)
/// for staging and rollback backups.
pub fn ensure_sufficient_disk_space(path: &Path, required_bytes: u64) -> Result<(), LauncherError> {
    if required_bytes == 0 {
        return Ok(());
    }
    let headroom = (required_bytes / 5).max(128 * 1024 * 1024);
    let total_needed = required_bytes.saturating_add(headroom);
    let available = get_available_disk_space(path)?;
    if available < total_needed {
        return Err(LauncherError::InsufficientDiskSpace {
            required_bytes: total_needed,
            available_bytes: available,
        });
    }
    Ok(())
}
