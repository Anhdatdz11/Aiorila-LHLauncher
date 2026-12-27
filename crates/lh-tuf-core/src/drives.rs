use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const DEFAULT_INSTALL_SUBPATH: &str = r"Aiorila\OverField-LH";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DriveSpaceInfo {
    pub root: String,
    pub free_bytes: u64,
    pub total_bytes: u64,
    pub writable: bool,
}

fn is_c_drive(root: &str) -> bool {
    let normalized = root.trim().to_ascii_uppercase();
    normalized.starts_with("C:")
}

/// Selects the best default install directory (`<Drive>:\Aiorila\OverField-LH`) from candidate drives.
/// Picks the writable drive with the largest `free_bytes`.
/// Ties prefer non-`C:` drives first, then alphabetical order.
pub fn select_best_install_root_from_drives(
    drives: &[DriveSpaceInfo],
) -> (PathBuf, Option<DriveSpaceInfo>) {
    let best = drives
        .iter()
        .filter(|d| d.writable && !d.root.trim().is_empty())
        .max_by(|a, b| {
            a.free_bytes
                .cmp(&b.free_bytes)
                .then_with(|| is_c_drive(&b.root).cmp(&is_c_drive(&a.root)))
                .then_with(|| {
                    b.root
                        .to_ascii_uppercase()
                        .cmp(&a.root.to_ascii_uppercase())
                })
        });

    if let Some(drive) = best {
        let root_path = Path::new(&drive.root);
        let install_path = root_path.join(DEFAULT_INSTALL_SUBPATH);
        (install_path, Some(drive.clone()))
    } else {
        (PathBuf::from(r"C:\").join(DEFAULT_INSTALL_SUBPATH), None)
    }
}

#[cfg(target_os = "windows")]
fn is_drive_writable(drive_root: &Path) -> bool {
    let probe = drive_root.join(format!(".aiorilalh-write-probe-{}", std::process::id()));
    match std::fs::write(&probe, b"") {
        Ok(()) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

#[cfg(target_os = "windows")]
pub fn enumerate_fixed_drives_with_space() -> Vec<DriveSpaceInfo> {
    const DRIVE_FIXED: u32 = 3;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetDriveTypeW(lp_root_path_name: *const u16) -> u32;
        fn GetDiskFreeSpaceExW(
            lp_directory_name: *const u16,
            lp_free_bytes_available_to_caller: *mut u64,
            lp_total_number_of_bytes: *mut u64,
            lp_total_number_of_free_bytes: *mut u64,
        ) -> i32;
    }

    let mut result = Vec::new();
    for letter in b'C'..=b'Z' {
        let root_str = format!("{}:\\", letter as char);
        let wide: Vec<u16> = root_str.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: `wide` is a NUL-terminated UTF-16 string valid for the call duration.
        let drive_type = unsafe { GetDriveTypeW(wide.as_ptr()) };
        if drive_type != DRIVE_FIXED {
            continue;
        }
        let path = Path::new(&root_str);
        if !path.is_dir() {
            continue;
        }
        let mut free_avail: u64 = 0;
        let mut total_bytes: u64 = 0;
        let mut total_free: u64 = 0;
        // SAFETY: `wide` is NUL-terminated UTF-16 and output pointers are valid locals.
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut free_avail,
                &mut total_bytes,
                &mut total_free,
            )
        };
        if ok == 0 {
            continue;
        }
        let writable = is_drive_writable(path);
        result.push(DriveSpaceInfo {
            root: root_str,
            free_bytes: free_avail,
            total_bytes,
            writable,
        });
    }
    result
}

#[cfg(not(target_os = "windows"))]
pub fn enumerate_fixed_drives_with_space() -> Vec<DriveSpaceInfo> {
    Vec::new()
}

pub fn suggest_best_install_root() -> (PathBuf, Option<DriveSpaceInfo>) {
    let drives = enumerate_fixed_drives_with_space();
    select_best_install_root_from_drives(&drives)
}

#[cfg(target_os = "windows")]
pub fn query_available_disk_space(path: &Path) -> std::io::Result<u64> {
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
    // SAFETY: `wide` is NUL-terminated UTF-16 and output pointers are valid locals.
    let ok =
        unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free_avail, &mut total, &mut total_free) };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(free_avail)
}

#[cfg(not(target_os = "windows"))]
pub fn query_available_disk_space(_path: &Path) -> std::io::Result<u64> {
    Ok(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1024 * 1024 * 1024;

    #[test]
    fn picks_largest_non_c_drive() {
        let drives = vec![
            DriveSpaceInfo {
                root: r"C:\".into(),
                free_bytes: 80 * GB,
                total_bytes: 500 * GB,
                writable: true,
            },
            DriveSpaceInfo {
                root: r"D:\".into(),
                free_bytes: 250 * GB,
                total_bytes: 1000 * GB,
                writable: true,
            },
            DriveSpaceInfo {
                root: r"E:\".into(),
                free_bytes: 140 * GB,
                total_bytes: 500 * GB,
                writable: true,
            },
        ];
        let (path, picked) = select_best_install_root_from_drives(&drives);
        assert_eq!(path, PathBuf::from(r"D:\Aiorila\OverField-LH"));
        assert_eq!(picked.unwrap().root, r"D:\");
    }

    #[test]
    fn picks_c_drive_when_it_has_most_free_space() {
        let drives = vec![
            DriveSpaceInfo {
                root: r"C:\".into(),
                free_bytes: 400 * GB,
                total_bytes: 1000 * GB,
                writable: true,
            },
            DriveSpaceInfo {
                root: r"D:\".into(),
                free_bytes: 50 * GB,
                total_bytes: 250 * GB,
                writable: true,
            },
        ];
        let (path, picked) = select_best_install_root_from_drives(&drives);
        assert_eq!(path, PathBuf::from(r"C:\Aiorila\OverField-LH"));
        assert_eq!(picked.unwrap().root, r"C:\");
    }

    #[test]
    fn tie_prefers_non_c_then_alphabetical() {
        let drives = vec![
            DriveSpaceInfo {
                root: r"C:\".into(),
                free_bytes: 200 * GB,
                total_bytes: 500 * GB,
                writable: true,
            },
            DriveSpaceInfo {
                root: r"E:\".into(),
                free_bytes: 200 * GB,
                total_bytes: 500 * GB,
                writable: true,
            },
            DriveSpaceInfo {
                root: r"D:\".into(),
                free_bytes: 200 * GB,
                total_bytes: 500 * GB,
                writable: true,
            },
        ];
        let (path, picked) = select_best_install_root_from_drives(&drives);
        assert_eq!(path, PathBuf::from(r"D:\Aiorila\OverField-LH"));
        assert_eq!(picked.unwrap().root, r"D:\");
    }

    #[test]
    fn skips_non_writable_drive() {
        let drives = vec![
            DriveSpaceInfo {
                root: r"D:\".into(),
                free_bytes: 900 * GB,
                total_bytes: 1000 * GB,
                writable: false,
            },
            DriveSpaceInfo {
                root: r"C:\".into(),
                free_bytes: 60 * GB,
                total_bytes: 256 * GB,
                writable: true,
            },
        ];
        let (path, picked) = select_best_install_root_from_drives(&drives);
        assert_eq!(path, PathBuf::from(r"C:\Aiorila\OverField-LH"));
        assert_eq!(picked.unwrap().root, r"C:\");
    }

    #[test]
    fn empty_drive_list_falls_back_to_c_default() {
        let (path, picked) = select_best_install_root_from_drives(&[]);
        assert_eq!(path, PathBuf::from(r"C:\Aiorila\OverField-LH"));
        assert!(picked.is_none());
    }
}
