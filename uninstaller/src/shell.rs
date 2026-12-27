//! Windows known folders, the desktop shortcut, and the "Installed apps" entry.

use std::ffi::c_void;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

pub use lh_tuf_core::apps_entry::{APPS_ENTRY_NAME, APPS_KEY};
use lh_tuf_core::ownership::{modified_stamp, path_key};
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

use crate::gamedata;
use crate::inventory::Env;
use crate::safefs::{Protected, Stamp, ATTR_REPARSE};

const APP_ID: &str = "xyz.aiorila.lhlauncher";
const LEGACY_APP_ID: &str = "com.overfield.launcher";

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);

const ROAMING: Guid = Guid(
    0x3EB685DB,
    0x65F9,
    0x4CF6,
    [0xA0, 0x3A, 0xE3, 0xEF, 0x65, 0x72, 0x9F, 0x3D],
);
const LOCAL: Guid = Guid(
    0xF1B32785,
    0x6FBA,
    0x4FCF,
    [0x9D, 0x55, 0x7B, 0x8E, 0x7F, 0x15, 0x70, 0x91],
);
const LOCAL_LOW: Guid = Guid(
    0xA520A1A4,
    0x1780,
    0x4FF6,
    [0xBD, 0x18, 0x16, 0x73, 0x43, 0xC5, 0xAF, 0x16],
);
const PROFILE: Guid = Guid(
    0x5E6C858F,
    0x0E22,
    0x4760,
    [0x9A, 0xFE, 0xEA, 0x33, 0x17, 0xB6, 0x71, 0x73],
);
const DESKTOP: Guid = Guid(
    0xB4BFCC3A,
    0xDB2C,
    0x424C,
    [0xB0, 0x29, 0x7F, 0xE9, 0x9A, 0x87, 0xC6, 0x41],
);
const WINDOWS: Guid = Guid(
    0xF38BF404,
    0x1D43,
    0x42F2,
    [0x93, 0x05, 0x67, 0xDE, 0x0B, 0x28, 0xFC, 0x23],
);
/// Folders that must never be treated as ours, whatever the settings say.
const PERSONAL: &[Guid] = &[
    Guid(
        0xFDD39AD0,
        0x238F,
        0x46AF,
        [0xAD, 0xB4, 0x6C, 0x85, 0x48, 0x03, 0x69, 0xC7],
    ), // Documents
    Guid(
        0x374DE290,
        0x123F,
        0x4565,
        [0x91, 0x64, 0x39, 0xC4, 0x92, 0x5E, 0x46, 0x7B],
    ), // Downloads
    Guid(
        0x33E28130,
        0x4E1E,
        0x4676,
        [0x83, 0x5A, 0x98, 0x39, 0x5C, 0x3B, 0xC3, 0xBB],
    ), // Pictures
    Guid(
        0x4BD8D571,
        0x6D19,
        0x48D3,
        [0xBE, 0x97, 0x42, 0x22, 0x20, 0x08, 0x0E, 0x43],
    ), // Music
    Guid(
        0x18989B1D,
        0x99B5,
        0x455B,
        [0x84, 0x1C, 0xAB, 0x7C, 0x74, 0xE4, 0xDD, 0xFC],
    ), // Videos
    Guid(
        0x4C5C32FF,
        0xBB9D,
        0x43B0,
        [0xB5, 0xB4, 0x2D, 0x72, 0xE5, 0x4E, 0xAA, 0xA4],
    ), // Saved Games
    Guid(
        0x1777F761,
        0x68AD,
        0x4D8A,
        [0x87, 0xBD, 0x30, 0xB7, 0x59, 0xFA, 0x33, 0xDD],
    ), // Favorites
    Guid(
        0xA77F5D77,
        0x2E2B,
        0x44C3,
        [0xA6, 0xA2, 0xAB, 0xA6, 0x01, 0x05, 0x4A, 0x51],
    ), // Start menu programs
    Guid(
        0x5CD7AEE2,
        0x2219,
        0x4A67,
        [0xB8, 0x5D, 0x6C, 0x9C, 0xE1, 0x56, 0x60, 0xCB],
    ), // Programs (per user)
    Guid(
        0xDFDF76A2,
        0xC82A,
        0x4D63,
        [0x90, 0x6A, 0x56, 0x44, 0xAC, 0x45, 0x73, 0x85],
    ), // Public
    Guid(
        0x0762D272,
        0xC50A,
        0x4BB0,
        [0xA3, 0x82, 0x69, 0x7D, 0xCD, 0x72, 0x9B, 0x80],
    ), // Users
    Guid(
        0x62AB5D82,
        0xFDC1,
        0x4DC3,
        [0xA9, 0xDD, 0x07, 0x0D, 0x1D, 0x49, 0x5D, 0x97],
    ), // ProgramData
    Guid(
        0x905E63B6,
        0xC1BF,
        0x494E,
        [0xB2, 0x9C, 0x65, 0xB7, 0x32, 0xD3, 0xD2, 0x1A],
    ), // Program Files
    Guid(
        0x7C5A40EF,
        0xA0FB,
        0x4BFC,
        [0x87, 0x4A, 0xC0, 0xF2, 0xE0, 0xB9, 0xFA, 0x8E],
    ), // Program Files (x86)
    Guid(
        0xA52BBA46,
        0xE9E1,
        0x435F,
        [0xB3, 0xD9, 0x28, 0xDA, 0xA6, 0x48, 0xC0, 0xF6],
    ), // OneDrive
];

#[link(name = "shell32")]
extern "system" {
    fn SHGetKnownFolderPath(
        id: *const Guid,
        flags: u32,
        token: *const c_void,
        path: *mut *mut u16,
    ) -> i32;
}
#[link(name = "ole32")]
extern "system" {
    fn CoTaskMemFree(ptr: *const c_void);
}
#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(owner: *const c_void, text: *const u16, caption: *const u16, kind: u32) -> i32;
}

fn known_folder(id: &Guid) -> Option<PathBuf> {
    const KF_FLAG_DONT_VERIFY: u32 = 0x4000;
    let mut ptr: *mut u16 = std::ptr::null_mut();
    // SAFETY: on success Windows returns a NUL-terminated string that we copy and then free.
    unsafe {
        let ok = SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, std::ptr::null(), &mut ptr) == 0;
        let path = (ok && !ptr.is_null()).then(|| {
            let len = (0..).take_while(|&i| *ptr.add(i) != 0).count();
            PathBuf::from(String::from_utf16_lossy(std::slice::from_raw_parts(
                ptr, len,
            )))
        });
        CoTaskMemFree(ptr.cast());
        path.filter(|p| !p.as_os_str().is_empty())
    }
}

/// The real locations on this PC. `None` when Windows cannot name the profile folders, in which
/// case nothing may be removed.
pub fn system_env() -> Option<Env> {
    let roaming = known_folder(&ROAMING)?;
    let local = known_folder(&LOCAL)?;
    let windows = known_folder(&WINDOWS)?;
    let mut exact: Vec<PathBuf> = PERSONAL.iter().filter_map(known_folder).collect();
    exact.extend([roaming.clone(), local.clone(), std::env::temp_dir()]);
    exact.extend(
        [&PROFILE, &LOCAL_LOW, &DESKTOP]
            .into_iter()
            .filter_map(known_folder),
    );
    exact.extend(
        ["OneDrive", "USERPROFILE", "ProgramW6432"]
            .iter()
            .filter_map(std::env::var_os)
            .map(PathBuf::from),
    );
    let local_low = known_folder(&LOCAL_LOW)?;
    let env = Env {
        app_data: roaming.join(APP_ID),
        legacy_app_data: roaming.join(LEGACY_APP_ID),
        legacy_local_data: local.join(LEGACY_APP_ID),
        game_data: gamedata::system_folder(local_low),
        game_key: gamedata::system_key(),
        local_data: vec![local.join(APP_ID), local.join(format!("{APP_ID}.setup"))],
        temp: std::env::temp_dir(),
        desktop: known_folder(&DESKTOP),
        self_exe: std::env::current_exe().ok(),
        protected: Protected::new(exact, [windows]),
        apps_key: APPS_KEY.to_string(),
    };
    #[cfg(debug_assertions)]
    let env = redirect_game_data(env);
    Some(env)
}

/// Windows offers no way to relocate `LocalLow` or `HKCU` for a trial run, so debug builds can be
/// pointed at stand-ins. Release builds do not contain this.
#[cfg(debug_assertions)]
fn redirect_game_data(mut env: Env) -> Env {
    if let Some(low) = std::env::var_os("LH_TEST_LOCAL_LOW") {
        env.game_data = gamedata::system_folder(low.into());
    }
    if let Ok(key) = std::env::var("LH_TEST_GAME_KEY") {
        env.game_key = key;
    }
    env
}

/// `System32`, asked from Windows rather than read from an environment variable.
pub fn system_dir() -> Option<PathBuf> {
    known_folder(&WINDOWS).map(|w| w.join("System32"))
}

/// Size and date of `link` if it is a shortcut that names one of `exes`.
pub fn shortcut_to(link: &Path, exes: &[PathBuf]) -> Option<Stamp> {
    let meta = fs::symlink_metadata(link).ok()?;
    if !meta.is_file() || meta.file_attributes() & ATTR_REPARSE != 0 || meta.len() > 64 * 1024 {
        return None;
    }
    let bytes = fs::read(link).ok()?;
    if !bytes.starts_with(&[0x4C, 0, 0, 0]) {
        return None;
    }
    // The icon path inside the shortcut is stored as UTF-16, at either byte alignment.
    let names_exe = [0, 1].into_iter().any(|shift| {
        let units: Vec<u16> = bytes[shift..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        let text = String::from_utf16_lossy(&units).to_lowercase();
        exes.iter()
            .any(|e| text.contains(&path_key(&e.to_string_lossy())))
    });
    names_exe.then(|| Stamp {
        size: meta.len(),
        modified: modified_stamp(&meta),
    })
}

pub fn apps_entry_location(key: &str) -> Option<String> {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(key)
        .ok()?
        .get_value("InstallLocation")
        .ok()
}

pub fn delete_apps_entry(key: &str) -> std::io::Result<()> {
    RegKey::predef(HKEY_CURRENT_USER).delete_subkey(key)
}

fn wide(text: &str) -> Vec<u16> {
    std::ffi::OsStr::new(text)
        .encode_wide()
        .chain([0])
        .collect()
}

/// A plain Windows message box, for when the normal window is not available.
pub fn message(text: &str, ask: bool) -> bool {
    let (body, title) = (wide(text), wide("Aiorila-LHLauncher Uninstaller"));
    // MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2, or MB_OK | MB_ICONINFORMATION; always on top.
    let kind = if ask { 0x4 | 0x30 | 0x100 } else { 0x40 } | 0x40000;
    // SAFETY: both strings are NUL-terminated and outlive the call.
    unsafe { MessageBoxW(std::ptr::null(), body.as_ptr(), title.as_ptr(), kind) == 6 }
}
