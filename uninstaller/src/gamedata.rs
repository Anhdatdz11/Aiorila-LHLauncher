//! Data the game client writes by itself: `LocalLow\<company>\<product>` and the Unity settings key
//! of the same name.
//!
//! The official game uses exactly the same two places, so the name alone proves nothing. The local
//! server answers every client with the analytics id [`LOCAL_SERVER_ID`], and the client stores
//! values under that id. A key that holds them, and none of any other id, was only ever used
//! together with this launcher.

use std::io::{Error, ErrorKind, Result};
use std::path::PathBuf;

use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};
use winreg::RegKey;

pub const COMPANY: &str = "Inutan";
pub const PRODUCT: &str = "开放空间";
/// `ssAppId` sent by `overfield_control/dispatch_service.py` in the backend package.
const LOCAL_SERVER_ID: &str = "LOCAL_TEST_ONLY";

/// Files and folders the client creates in its `LocalLow` folder. Anything else there stays.
pub const FOLDERS: &[&str] = &[
    "ClientLog",
    "Save",
    "ImageCache",
    "TempImageCache",
    "Screenshot",
    "com.Tivadar.Best.HTTP.v3",
];
pub const FILES: &[&str] = &["player.log", "player-prev.log"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Absent,
    /// Only ever used with this launcher's local server.
    Ours,
    /// The official game has been used as well.
    Shared,
    /// No proof either way.
    Unknown,
}

pub fn system_key() -> String {
    format!("Software\\{COMPANY}\\{PRODUCT}")
}

pub fn system_folder(local_low: PathBuf) -> PathBuf {
    local_low.join(COMPANY).join(PRODUCT)
}

/// The analytics id a value name such as `<id>_#distinct_id_h987348702` was stored under.
fn analytics_id(name: &str) -> Option<&str> {
    [
        "_#distinct_id_h",
        "_#account_id_h",
        "_super_properties_h",
        "_is_install_h",
    ]
    .iter()
    .find_map(|marker| name.split_once(marker))
    .map(|(id, _)| id)
}

pub fn registry_origin(key: &str) -> Origin {
    let key = match RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(key, KEY_READ) {
        Ok(key) => key,
        Err(e) if e.kind() == ErrorKind::NotFound => return Origin::Absent,
        Err(_) => return Origin::Unknown,
    };
    let mut ours = false;
    let mut shared = false;
    for value in key.enum_values() {
        let Ok((name, _)) = value else {
            return Origin::Unknown;
        };
        match analytics_id(&name) {
            Some(LOCAL_SERVER_ID) => ours = true,
            Some(_) => shared = true,
            None => {}
        }
    }
    // Unity keeps plain values only. A subkey was put there by something else.
    match (ours, shared, key.enum_keys().next().is_some()) {
        (_, true, _) => Origin::Shared,
        (true, false, false) => Origin::Ours,
        _ => Origin::Unknown,
    }
}

/// Deletes the key after checking its origin once more, then the company key if nothing is left
/// in it. Never recursive: Windows refuses to delete a key that has subkeys.
pub fn delete_registry(key: &str) -> Result<()> {
    match registry_origin(key) {
        Origin::Ours => {}
        Origin::Absent => return Err(ErrorKind::NotFound.into()),
        Origin::Shared | Origin::Unknown => return Err(Error::from(ErrorKind::InvalidData)),
    }
    let user = RegKey::predef(HKEY_CURRENT_USER);
    user.delete_subkey(key)?;
    if let Some((parent, _)) = key
        .rsplit_once('\\')
        .filter(|(p, _)| p.ends_with(&format!("\\{COMPANY}")))
    {
        let empty = user
            .open_subkey(parent)
            .is_ok_and(|k| k.enum_keys().next().is_none() && k.enum_values().next().is_none());
        if empty {
            let _ = user.delete_subkey(parent);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analytics_ids_are_read_from_value_names() {
        assert_eq!(
            analytics_id("LOCAL_TEST_ONLY_#distinct_id_h987348702"),
            Some(LOCAL_SERVER_ID)
        );
        assert_eq!(
            analytics_id("3e9b196609224f889fbc769234200511_is_install_h1"),
            Some("3e9b196609224f889fbc769234200511")
        );
        assert_eq!(
            analytics_id("Screenmanager Resolution Width_h182942802"),
            None
        );
        assert_eq!(analytics_id("LOCAL_TEST_ONLY"), None);
    }
}
