use serde::Serialize;

/// Developer-only UI visibility switch.
/// Even when compiled with `--features dev-bypass`, the SHA-256 bypass toggle remains hidden
/// unless the owner changes this constant to `false` OR sets Registry value:
/// `HKCU\Software\Aiorila\LHLauncher\DevShowShaToggle = 1` (DWORD).
pub const HIDE_DEV_SHA_SETTING: bool = true;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShaPolicyStatus {
    pub dev_bypass_compiled: bool,
    pub toggle_visible: bool,
    pub sha256_enforced: bool,
}

#[cfg(not(feature = "dev-bypass"))]
pub fn is_dev_bypass_compiled() -> bool {
    false
}

#[cfg(not(feature = "dev-bypass"))]
pub fn is_dev_sha_toggle_visible() -> bool {
    false
}

/// Release build policy: SHA-256 verification is ALWAYS unconditionally enforced.
/// No config file or Registry flag can bypass verification.
#[cfg(not(feature = "dev-bypass"))]
pub fn should_verify_sha256(_disable_requested: bool) -> bool {
    true
}

#[cfg(feature = "dev-bypass")]
pub fn is_dev_bypass_compiled() -> bool {
    true
}

#[cfg(all(feature = "dev-bypass", target_os = "windows"))]
fn read_registry_dev_show_sha_toggle() -> bool {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Ok(subkey) = hkcu.open_subkey(r"Software\Aiorila\LHLauncher") else {
        return false;
    };
    matches!(subkey.get_value::<u32, _>("DevShowShaToggle"), Ok(1))
}

#[cfg(all(feature = "dev-bypass", not(target_os = "windows")))]
fn read_registry_dev_show_sha_toggle() -> bool {
    false
}

#[cfg(feature = "dev-bypass")]
pub fn is_dev_sha_toggle_visible() -> bool {
    !HIDE_DEV_SHA_SETTING || read_registry_dev_show_sha_toggle()
}

#[cfg(feature = "dev-bypass")]
pub fn should_verify_sha256(disable_requested: bool) -> bool {
    !(is_dev_sha_toggle_visible() && disable_requested)
}

pub fn policy_status(disable_requested: bool) -> ShaPolicyStatus {
    ShaPolicyStatus {
        dev_bypass_compiled: is_dev_bypass_compiled(),
        toggle_visible: is_dev_sha_toggle_visible(),
        sha256_enforced: should_verify_sha256(disable_requested),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(not(feature = "dev-bypass"))]
    fn release_build_never_allows_sha256_bypass() {
        assert!(!is_dev_bypass_compiled());
        assert!(!is_dev_sha_toggle_visible());
        assert!(should_verify_sha256(false));
        assert!(should_verify_sha256(true));
        let st = policy_status(true);
        assert!(st.sha256_enforced);
        assert!(!st.toggle_visible);
    }
}
