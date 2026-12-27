//! The "Installed apps" entry in Windows Settings. Only `AiorilaLH-Setup.exe` creates it: a
//! portable copy was never installed, so it must not look as if it was.

use std::path::{Path, PathBuf};

use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WRITE};
use winreg::RegKey;

use crate::ownership::{is_version_dir_name, path_key, LAUNCHER_EXE, UNINSTALLER_EXE};

pub const APPS_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
pub const APPS_ENTRY_NAME: &str = "AiorilaLHLauncher";

/// The newest `<version>\Uninstaller.exe`, or one beside the launcher.
pub fn find_uninstaller(root: &Path) -> Option<PathBuf> {
    let number = |name: &str| {
        name.split('.')
            .map(|p| p.parse().unwrap_or(0))
            .collect::<Vec<u64>>()
    };
    let newest = std::fs::read_dir(root)
        .ok()?
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| is_version_dir_name(n) && root.join(n).join(UNINSTALLER_EXE).is_file())
        .max_by_key(|n| number(n))
        .map(|n| root.join(n).join(UNINSTALLER_EXE));
    newest.or_else(|| Some(root.join(UNINSTALLER_EXE)).filter(|p| p.is_file()))
}

fn write_entry(
    key: &RegKey,
    root: &Path,
    version: &str,
    uninstaller: &Path,
) -> std::io::Result<()> {
    key.set_value("DisplayName", &"Aiorila-LHLauncher")?;
    key.set_value("DisplayVersion", &version)?;
    key.set_value("Publisher", &"Aiorila")?;
    key.set_value("InstallLocation", &root.to_string_lossy().to_string())?;
    key.set_value(
        "DisplayIcon",
        &format!("{},0", root.join(LAUNCHER_EXE).display()),
    )?;
    key.set_value("UninstallString", &format!("\"{}\"", uninstaller.display()))?;
    key.set_value("NoModify", &1u32)?;
    key.set_value("NoRepair", &1u32)
}

/// Adds the entry after an installation. Does nothing for a release without an uninstaller, since
/// the entry's button would then lead nowhere.
pub fn register(apps_key: &str, root: &Path, version: &str) -> std::io::Result<bool> {
    let Some(uninstaller) = find_uninstaller(root) else {
        return Ok(false);
    };
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey(format!("{apps_key}\\{APPS_ENTRY_NAME}"))?;
    write_entry(&key, root, version, &uninstaller)?;
    Ok(true)
}

/// Points an existing entry of this very folder at the current version. Never creates one.
pub fn refresh(apps_key: &str, root: &Path, version: &str) -> std::io::Result<bool> {
    let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(
        format!("{apps_key}\\{APPS_ENTRY_NAME}"),
        KEY_READ | KEY_WRITE,
    ) else {
        return Ok(false);
    };
    let location: String = key.get_value("InstallLocation").unwrap_or_default();
    let shown: String = key.get_value("DisplayVersion").unwrap_or_default();
    if path_key(&location) != path_key(&root.to_string_lossy()) || shown == version {
        return Ok(false);
    }
    let Some(uninstaller) = find_uninstaller(root) else {
        return Ok(false);
    };
    write_entry(&key, root, version, &uninstaller)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_is_only_made_by_an_install_that_has_an_uninstaller() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        let apps = format!("Software\\AiorilaLH-AppsTest-{}", std::process::id());
        struct Cleanup(String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&self.0);
            }
        }
        let _cleanup = Cleanup(apps.clone());
        let put = |v: &str| {
            std::fs::create_dir_all(root.join(v)).unwrap();
            std::fs::write(root.join(v).join(UNINSTALLER_EXE), "x").unwrap();
        };

        assert!(!register(&apps, root, "0.9.0").unwrap());
        put("0.9.9");
        assert!(
            !refresh(&apps, root, "0.9.9").unwrap(),
            "a portable copy stays unregistered"
        );
        assert!(register(&apps, root, "0.9.9").unwrap());
        put("0.9.10");
        assert!(!refresh(&apps, &root.join("other"), "0.9.10").unwrap());
        assert!(refresh(&apps, root, "0.9.10").unwrap());
        let key = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(format!("{apps}\\{APPS_ENTRY_NAME}"))
            .unwrap();
        let command: String = key.get_value("UninstallString").unwrap();
        let expected = root.join("0.9.10").join(UNINSTALLER_EXE);
        assert_eq!(command, format!("\"{}\"", expected.display()));
    }
}
