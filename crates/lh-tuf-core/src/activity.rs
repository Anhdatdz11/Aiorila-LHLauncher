//! Lets the uninstaller see that the launcher is downloading or installing right now.
//!
//! Windows drops the named object together with the process, so a crash leaves no stale mark.

use std::ffi::c_void;

const NAME: &str = "Local\\AiorilaLHLauncher-Transfer";

#[link(name = "kernel32")]
extern "system" {
    fn CreateMutexW(security: *const c_void, owner: i32, name: *const u16) -> *mut c_void;
    fn OpenMutexW(access: u32, inherit: i32, name: *const u16) -> *mut c_void;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

fn wide(name: &str) -> Vec<u16> {
    name.encode_utf16().chain([0]).collect()
}

/// Held for as long as download or staging files are in use.
pub struct Transfer(usize);

impl Transfer {
    pub fn begin() -> Self {
        Self::named(NAME)
    }

    fn named(name: &str) -> Self {
        let name = wide(name);
        // SAFETY: the name is NUL-terminated. A null handle only means that the mark is missing.
        Self(unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) } as usize)
    }
}

impl Drop for Transfer {
    fn drop(&mut self) {
        if self.0 != 0 {
            // SAFETY: closes the handle from `named` exactly once.
            unsafe { CloseHandle(self.0 as *mut c_void) };
        }
    }
}

pub fn transfer_running() -> bool {
    is_open(NAME)
}

fn is_open(name: &str) -> bool {
    const SYNCHRONIZE: u32 = 0x0010_0000;
    let name = wide(name);
    // SAFETY: the name is NUL-terminated; a returned handle is closed right away.
    unsafe {
        let handle = OpenMutexW(SYNCHRONIZE, 0, name.as_ptr());
        !handle.is_null() && CloseHandle(handle) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_lasts_until_the_last_transfer_ends() {
        let name = format!("Local\\AiorilaLHLauncher-Test-{}", std::process::id());
        assert!(!is_open(&name));
        let first = Transfer::named(&name);
        let second = Transfer::named(&name);
        drop(first);
        assert!(is_open(&name));
        drop(second);
        assert!(!is_open(&name));
    }
}
