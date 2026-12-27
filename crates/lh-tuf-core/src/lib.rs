pub mod activity;
pub mod apps_entry;
pub mod drives;
pub mod ownership;

use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use rand_core::OsRng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

/// SHA-256 fingerprint of the RFC 8032 Ed25519 test-vector public key (seed = 32 zero bytes).
/// Checked by digest so the forbidden public key hex literal is never embedded in binaries.
pub const FORBIDDEN_TEST_VECTOR_PUBKEY_SHA256: &str =
    "21fe31dfa154a261626bf854046fd2271b7bed4b6abe45aa58877ef47f9721b9";

/// Official production Ed25519 public key (hex).
/// Matches offline keypair at `overfield-prod.pub` (SHA-256 fingerprint:
/// `9792132ce0c94cff4d7422b04bad8e9c6e0333f1ea89f79bd5ff463d5e3bc2ca`).
/// Can be overridden at compile time via `OVERFIELD_ED25519_PUBKEY_HEX`
/// (validated by `build.rs` and rejected if equal to the forbidden test vector).
pub const DEFAULT_EMBEDDED_PUBLIC_KEY_HEX: &str =
    "12d63edab83a54479d5a64a9b62a70a2a73c629a40f501f5e972a8e7297c3ec4";

pub const DEFAULT_LAUNCHER_CHANNEL_URL: &str =
    "https://launcher.aiorila.xyz/channels/launcher-stable.json";
pub const DEFAULT_GAME_CHANNEL_URL: &str = "https://launcher.aiorila.xyz/channels/game-stable.json";
pub const DEFAULT_BACKEND_CHANNEL_URL: &str =
    "https://launcher.aiorila.xyz/channels/backend-stable.json";
pub const KNOWN_ISSUES_URL: &str = "https://launcher.aiorila.xyz/channels/known-issues.json";

fn default_schema_version() -> u32 {
    1
}

#[derive(Debug, Error)]
pub enum TufError {
    #[error("Invalid Ed25519 public key: {0}")]
    InvalidPublicKey(String),

    #[error("Invalid Ed25519 signature encoding: {0}")]
    InvalidSignatureEncoding(String),

    #[error("Ed25519 signature verification failed: {0}")]
    SignatureInvalid(String),

    #[error("Unsafe manifest path '{path}': {reason}")]
    UnsafePath { path: String, reason: String },

    #[error("SHA-256 mismatch for '{path}': expected {expected}, got {actual}")]
    Sha256Mismatch {
        path: String,
        expected: String,
        actual: String,
    },

    #[error("Swap failed at '{path}': {source}; rollback_ok={rollback_ok}")]
    SwapFailed {
        path: String,
        rollback_ok: bool,
        remaining_actions: Vec<RollbackAction>,
        rollback_failures: Vec<RollbackFileFailure>,
        #[source]
        source: std::io::Error,
    },

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Serialization error: {0}")]
    Serde(#[from] serde_json::Error),

    #[error("Invalid manifest schema: {0}")]
    SchemaInvalid(String),
}

pub fn embedded_public_key_hex() -> &'static str {
    match option_env!("OVERFIELD_ED25519_PUBKEY_HEX") {
        Some(hex_str) if !hex_str.is_empty() => hex_str,
        _ => DEFAULT_EMBEDDED_PUBLIC_KEY_HEX,
    }
}

pub fn decode_public_key_hex(hex_str: &str) -> Result<[u8; 32], TufError> {
    let trimmed = hex_str.trim();
    let bytes = hex::decode(trimmed)
        .map_err(|e| TufError::InvalidPublicKey(format!("hex decode failed: {e}")))?;
    let arr: [u8; 32] = bytes
        .try_into()
        .map_err(|_| TufError::InvalidPublicKey("expected exactly 32 bytes".to_string()))?;
    if compute_bytes_sha256(&arr).eq_ignore_ascii_case(FORBIDDEN_TEST_VECTOR_PUBKEY_SHA256) {
        return Err(TufError::InvalidPublicKey(
            "RFC 8032 test-vector public key is forbidden as a trust anchor".to_string(),
        ));
    }
    VerifyingKey::from_bytes(&arr)
        .map_err(|e| TufError::InvalidPublicKey(format!("invalid curve point: {e}")))?;
    Ok(arr)
}

pub fn embedded_public_key_bytes() -> Result<[u8; 32], TufError> {
    decode_public_key_hex(embedded_public_key_hex())
}

pub fn generate_keypair() -> (SigningKey, VerifyingKey) {
    let signing = SigningKey::generate(&mut OsRng);
    let verifying = signing.verifying_key();
    (signing, verifying)
}

pub fn sign_bytes(signing_key: &SigningKey, payload: &[u8]) -> [u8; 64] {
    signing_key.sign(payload).to_bytes()
}

pub fn encode_sig_hex(sig: &[u8; 64]) -> String {
    hex::encode(sig)
}

pub fn encode_sig_base64(sig: &[u8; 64]) -> String {
    BASE64.encode(sig)
}

pub fn decode_signature(sig_text: &str) -> Result<[u8; 64], TufError> {
    let trimmed = sig_text.trim();
    if trimmed.is_empty() {
        return Err(TufError::InvalidSignatureEncoding(
            "signature file is empty".to_string(),
        ));
    }
    if trimmed.len() == 128 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        let bytes = hex::decode(trimmed)
            .map_err(|e| TufError::InvalidSignatureEncoding(format!("hex error: {e}")))?;
        return bytes
            .try_into()
            .map_err(|_| TufError::InvalidSignatureEncoding("expected 64-byte hex".to_string()));
    }
    let bytes = BASE64
        .decode(trimmed)
        .map_err(|e| TufError::InvalidSignatureEncoding(format!("base64 error: {e}")))?;
    bytes
        .try_into()
        .map_err(|_| TufError::InvalidSignatureEncoding("expected 64-byte base64".to_string()))
}

pub fn verify_ed25519_signature(
    payload: &[u8],
    sig_text: &str,
    pubkey_bytes: &[u8; 32],
) -> Result<(), TufError> {
    let verifying = VerifyingKey::from_bytes(pubkey_bytes)
        .map_err(|e| TufError::InvalidPublicKey(format!("{e}")))?;
    let sig_bytes = decode_signature(sig_text)?;
    let sig = Signature::from_bytes(&sig_bytes);
    verifying
        .verify(payload, &sig)
        .map_err(|e| TufError::SignatureInvalid(format!("{e}")))
}

pub fn compute_bytes_sha256(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

pub fn compute_file_sha256(path: &Path) -> Result<String, TufError> {
    compute_file_sha256_checked(path, || Ok(()))
}

/// Same as `compute_file_sha256`, but calls `check` before every block read and stops with its
/// error, so a large file never holds up a pause or a cancel.
pub fn compute_file_sha256_checked<E: From<TufError>>(
    path: &Path,
    mut check: impl FnMut() -> Result<(), E>,
) -> Result<String, E> {
    let mut file = File::open(path).map_err(TufError::from)?;
    let mut hasher = Sha256::new();
    let mut buf = [0_u8; 65536];
    loop {
        check()?;
        let n = file.read(&mut buf).map_err(TufError::from)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ManifestComponent {
    #[default]
    Client,
    Catalog,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestFileEntry {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    #[serde(default)]
    pub component: ManifestComponent,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub remote_path: Option<String>,
}

/// What changed in a release, one short line per change, in both interface languages.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changelog {
    #[serde(default)]
    pub vi: Vec<String>,
    #[serde(default)]
    pub en: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LauncherChannelManifest {
    pub schema_version: u32,
    pub channel: String,
    pub version: String,
    pub published_at: String,
    #[serde(default)]
    pub release_notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changelog: Option<Changelog>,
    pub base_url: String,
    #[serde(default)]
    pub fallback_base_urls: Vec<String>,
    pub files: Vec<ManifestFileEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameChannelManifest {
    pub schema_version: u32,
    pub channel: String,
    pub version: String,
    pub published_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_sequence: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    #[serde(default)]
    pub release_notes: Option<String>,
    pub manifest_url: String,
    #[serde(default)]
    pub fallback_base_urls: Vec<String>,
    #[serde(default)]
    pub min_launcher_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changelog: Option<Changelog>,
    /// Earlier versions the player can go back to, newest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<GameRelease>,
    /// Versions that must not be installed any more.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revoked_versions: Vec<String>,
}

impl GameChannelManifest {
    /// The manifest for one `version` offered by this channel: the current or an earlier one.
    /// A withdrawn version is not offered.
    pub fn release(&self, version: &str) -> Option<Self> {
        if self.is_revoked(version) {
            return None;
        }
        if version == self.version {
            return Some(self.clone());
        }
        let old = self.history.iter().find(|r| r.version == version)?;
        Some(Self {
            version: old.version.clone(),
            published_at: old.published_at.clone(),
            release_sequence: old.release_sequence,
            release_notes: None,
            manifest_url: old.manifest_url.clone(),
            fallback_base_urls: old.fallback_base_urls.clone(),
            min_launcher_version: old.min_launcher_version.clone(),
            changelog: old.changelog.clone(),
            history: Vec::new(),
            ..self.clone()
        })
    }

    pub fn is_revoked(&self, version: &str) -> bool {
        self.revoked_versions.iter().any(|v| v == version)
    }
}

/// An earlier game version listed in the signed channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameRelease {
    pub version: String,
    pub published_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_sequence: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_launcher_version: Option<String>,
    pub manifest_url: String,
    #[serde(default)]
    pub fallback_base_urls: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changelog: Option<Changelog>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameBuildManifest {
    pub schema_version: u32,
    pub version: String,
    pub published_at: String,
    pub base_url: String,
    #[serde(default)]
    pub fallback_base_urls: Vec<String>,
    pub files: Vec<ManifestFileEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledStateRecord {
    pub version: String,
    pub updated_at: String,
    pub manifest_sha256: String,
    /// True only when every file in `manifest_sha256` was verified against its SHA-256 hash.
    /// Older records without this field deserialize as `false` so same-size updates/repairs are caught.
    #[serde(default)]
    pub verified_sha256: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendChannelManifest {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub channel: Option<String>,
    pub version: String,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_sequence: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_launcher_version: Option<String>,
    #[serde(default)]
    pub release_notes: Option<String>,
    pub filename: String,
    pub size: u64,
    pub sha256: String,
    pub urls: Vec<String>,
    /// ZIP with everything `lh-server.exe` needs at run time (Python, broker, dispatch data).
    /// Older launchers ignore this field and only install the server binary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<BackendRuntimePackage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changelog: Option<Changelog>,
    /// Newest save migration this server knows. Decides whether a save can move to this version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save_migration: Option<i64>,
    /// Earlier releases the player may go back to, newest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<BackendRelease>,
    /// Releases that must not be installed any more.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revoked_versions: Vec<String>,
}

impl BackendChannelManifest {
    /// The manifest for one `version` offered by this channel: the current or an earlier one.
    pub fn release(&self, version: &str) -> Option<Self> {
        if version == self.version {
            return Some(self.clone());
        }
        let old = self.history.iter().find(|r| r.version == version)?;
        Some(Self {
            schema_version: self.schema_version,
            channel: self.channel.clone(),
            version: old.version.clone(),
            published_at: old.published_at.clone(),
            release_sequence: old.release_sequence,
            expires_at: self.expires_at.clone(),
            min_launcher_version: old.min_launcher_version.clone(),
            release_notes: None,
            filename: old.filename.clone(),
            size: old.size,
            sha256: old.sha256.clone(),
            urls: old.urls.clone(),
            runtime: old.runtime.clone(),
            changelog: old.changelog.clone(),
            save_migration: old.save_migration,
            history: Vec::new(),
            revoked_versions: self.revoked_versions.clone(),
        })
    }

    pub fn is_revoked(&self, version: &str) -> bool {
        self.revoked_versions.iter().any(|v| v == version)
    }
}

/// An earlier backend release listed in the signed channel.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendRelease {
    pub version: String,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_sequence: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_launcher_version: Option<String>,
    pub filename: String,
    pub size: u64,
    pub sha256: String,
    pub urls: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<BackendRuntimePackage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changelog: Option<Changelog>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save_migration: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendRuntimePackage {
    pub filename: String,
    pub size: u64,
    pub sha256: String,
    pub urls: Vec<String>,
    /// Exact total size of the extracted files.
    pub unpacked_size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledRuntimeRecord {
    pub sha256: String,
    pub files: Vec<PackagedFileEntryRaw>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendInstalledStateRecord {
    pub version: String,
    pub filename: String,
    pub sha256: String,
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_sequence: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<InstalledRuntimeRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save_migration: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changelog: Option<Changelog>,
}

/// Parses an RFC-3339 UTC timestamp (`YYYY-MM-DDTHH:MM:SSZ` or with fractional seconds)
/// into Unix epoch seconds without external date dependencies.
pub fn parse_rfc3339_utc_secs(raw: &str) -> Option<i64> {
    let s = raw.trim();
    let s = s.strip_suffix('Z').or_else(|| s.strip_suffix('z'))?;
    let (date, time) = s.split_once('T').or_else(|| s.split_once('t'))?;
    let mut d = date.split('-');
    let year: i64 = d.next()?.parse().ok()?;
    let month: u32 = d.next()?.parse().ok()?;
    let day: u32 = d.next()?.parse().ok()?;
    if d.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let time_no_frac = time.split('.').next()?;
    let mut t = time_no_frac.split(':');
    let hour: i64 = t.next()?.parse().ok()?;
    let min: i64 = t.next()?.parse().ok()?;
    let sec: i64 = t.next()?.parse().ok()?;
    if t.next().is_some()
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&min)
        || !(0..=60).contains(&sec)
    {
        return None;
    }
    // Howard Hinnant's civil-from-days inverse for UTC epoch seconds.
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + hour * 3_600 + min * 60 + sec)
}

/// Validates channel metadata freshness, launcher compatibility, and anti-downgrade monotonicity.
/// Same-version + same-SHA repairs are explicitly allowed so corrupt local files can be repaired.
#[allow(clippy::too_many_arguments)]
pub fn validate_freshness_policy(
    schema_version: u32,
    candidate_version: &str,
    candidate_sha256: &str,
    candidate_sequence: Option<u64>,
    expires_at: Option<&str>,
    min_launcher_version: Option<&str>,
    current_launcher_version: Option<&str>,
    installed_version: Option<&str>,
    installed_sha256: Option<&str>,
    installed_sequence: Option<u64>,
    now_epoch_secs: i64,
    allow_downgrade: bool,
) -> Result<(), TufError> {
    if schema_version != 1 {
        return Err(TufError::SchemaInvalid(format!(
            "Unsupported manifest schema_version: {schema_version}"
        )));
    }
    if let (Some(min_lv), Some(cur_lv)) = (min_launcher_version, current_launcher_version) {
        if !min_lv.trim().is_empty() && is_version_newer(cur_lv, min_lv) {
            return Err(TufError::SchemaInvalid(format!(
                "Update requires Launcher >= {min_lv} (current: {cur_lv})"
            )));
        }
    }
    if let Some(exp) = expires_at {
        let exp_secs = parse_rfc3339_utc_secs(exp).ok_or_else(|| {
            TufError::SchemaInvalid(format!("Invalid RFC-3339 expires_at timestamp: '{exp}'"))
        })?;
        if now_epoch_secs > exp_secs {
            return Err(TufError::SchemaInvalid(format!(
                "Signed channel metadata expired at {exp}"
            )));
        }
    }
    if !allow_downgrade {
        match (installed_sequence, candidate_sequence) {
            (Some(prev_seq), Some(cand_seq)) => {
                if cand_seq < prev_seq {
                    return Err(TufError::SchemaInvalid(format!(
                        "Rollback rejected: candidate release_sequence {cand_seq} is older than installed {prev_seq}"
                    )));
                }
                if cand_seq == prev_seq {
                    if let Some(prev_sha) = installed_sha256 {
                        if !prev_sha.eq_ignore_ascii_case(candidate_sha256) {
                            return Err(TufError::SchemaInvalid(format!(
                                "Equivocation rejected: release_sequence {cand_seq} changed content hash"
                            )));
                        }
                    }
                }
            }
            (Some(prev_seq), None) => {
                return Err(TufError::SchemaInvalid(format!(
                    "Rollback rejected: candidate omitted release_sequence after installed sequence {prev_seq}"
                )));
            }
            (None, Some(_)) | (None, None) => {}
        }
        if let Some(prev_ver) = installed_version {
            if is_version_newer(candidate_version, prev_ver) {
                return Err(TufError::SchemaInvalid(format!(
                    "Downgrade rejected: candidate version '{candidate_version}' is older than installed '{prev_ver}'"
                )));
            }
        }
    }
    Ok(())
}

/// Compares two version strings. Supports semver (`0.9.1` > `0.9.0`, `1.0.0` > `1.0.0-beta.1`)
/// and alphanumeric tags (`W5.0-BetaTest-1.1` > `W5.0-BetaTest-1.0`).
pub fn is_version_newer(current: &str, candidate: &str) -> bool {
    let cur = current.trim().trim_start_matches('v');
    let cand = candidate.trim().trim_start_matches('v');
    if cur == cand {
        return false;
    }

    let parse_tokens = |s: &str| -> Vec<Result<u64, String>> {
        s.split(['.', '-', '_', '+'])
            .filter(|t| !t.is_empty())
            .map(|t| t.parse::<u64>().map_err(|_| t.to_ascii_lowercase()))
            .collect()
    };

    let c_toks = parse_tokens(cur);
    let n_toks = parse_tokens(cand);
    let max_len = c_toks.len().max(n_toks.len());

    for i in 0..max_len {
        match (c_toks.get(i), n_toks.get(i)) {
            (Some(Ok(a)), Some(Ok(b))) if a != b => return b > a,
            (Some(Err(a)), Some(Err(b))) if a != b => return b > a,
            // Stable release without prerelease suffix (e.g. `1.0.0`) is newer than `1.0.0-beta.1`.
            (Some(Err(_)), None) => return true,
            (None, Some(Err(_))) => return false,
            (None, Some(Ok(b))) if *b > 0 => return true,
            (Some(Ok(a)), None) if *a > 0 => return false,
            (Some(a), Some(b)) if a != b => {
                let sa = match a {
                    Ok(v) => v.to_string(),
                    Err(s) => s.clone(),
                };
                let sb = match b {
                    Ok(v) => v.to_string(),
                    Err(s) => s.clone(),
                };
                return sb > sa;
            }
            _ => {}
        }
    }
    false
}

fn is_windows_reserved_device_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim()
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Strictly validates a manifest relative path and checks that no existing
/// path component under `install_root` is a symlink/reparse point escaping `install_root`.
pub fn validate_manifest_rel_path(
    rel_path: &str,
    install_root: &Path,
) -> Result<PathBuf, TufError> {
    let raw = rel_path.trim();
    if raw.is_empty() {
        return Err(TufError::UnsafePath {
            path: rel_path.to_string(),
            reason: "path is empty".to_string(),
        });
    }
    if raw.contains('\0') {
        return Err(TufError::UnsafePath {
            path: rel_path.to_string(),
            reason: "contains NUL byte".to_string(),
        });
    }
    if raw.starts_with('/') || raw.starts_with('\\') {
        return Err(TufError::UnsafePath {
            path: rel_path.to_string(),
            reason: "absolute or UNC path is forbidden".to_string(),
        });
    }
    if raw.contains(':') {
        return Err(TufError::UnsafePath {
            path: rel_path.to_string(),
            reason: "drive letter or stream specifier ':' is forbidden".to_string(),
        });
    }

    let mut clean = PathBuf::new();
    for segment in raw.split(['/', '\\']) {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            return Err(TufError::UnsafePath {
                path: rel_path.to_string(),
                reason: "parent directory traversal '..' is forbidden".to_string(),
            });
        }
        if is_windows_reserved_device_name(segment) {
            return Err(TufError::UnsafePath {
                path: rel_path.to_string(),
                reason: format!("Windows reserved device name '{segment}' is forbidden"),
            });
        }
        clean.push(segment);
    }

    if clean.as_os_str().is_empty() {
        return Err(TufError::UnsafePath {
            path: rel_path.to_string(),
            reason: "normalized path is empty".to_string(),
        });
    }

    for comp in clean.components() {
        if !matches!(comp, Component::Normal(_)) {
            return Err(TufError::UnsafePath {
                path: rel_path.to_string(),
                reason: "non-normal path component is forbidden".to_string(),
            });
        }
    }

    // Reject symlinks/reparse points along any existing segment under install_root.
    if install_root.exists() {
        let mut cursor = install_root.to_path_buf();
        for comp in clean.components() {
            cursor.push(comp.as_os_str());
            if let Ok(meta) = fs::symlink_metadata(&cursor) {
                if meta.file_type().is_symlink() {
                    return Err(TufError::UnsafePath {
                        path: rel_path.to_string(),
                        reason: format!("symlink detected at '{}'", cursor.display()),
                    });
                }
            } else {
                break;
            }
        }
    }

    Ok(clean)
}

pub type SwapFaultHook<'a> = &'a (dyn Fn(&Path) -> std::io::Result<()> + Sync);

fn sibling_temp_path(dst: &Path) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = dst
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_else(|| std::borrow::Cow::Borrowed("file"));
    let parent = dst
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    parent.join(format!(".{name}.lh-tmp-{}-{seq}", std::process::id()))
}

fn copy_synced_to_sibling_temp(src: &Path, dst: &Path) -> std::io::Result<PathBuf> {
    if let Some(parent) = dst.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let tmp = sibling_temp_path(dst);
    let copy_res = (|| -> std::io::Result<()> {
        let mut src_file = File::open(src)?;
        let mut dst_file = File::create(&tmp)?;
        std::io::copy(&mut src_file, &mut dst_file)?;
        dst_file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = copy_res {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(tmp)
}

fn move_file_or_copy(src: &Path, dst: &Path) -> std::io::Result<()> {
    if let Some(parent) = dst.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    if fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    // Cross-volume fallback: write to a sibling temp file, sync_all, rename atomically, then remove source.
    let tmp = copy_synced_to_sibling_temp(src, dst)?;
    if let Err(err) = fs::rename(&tmp, dst) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    fs::remove_file(src)?;
    Ok(())
}

/// Restores `bak` to `dst` only if both the staged copy and the final live file match
/// `expected_sha`. Preserves both `dst` and `bak` on any hash mismatch or I/O failure.
fn restore_backup_file_verified(bak: &Path, dst: &Path, expected_sha: &str) -> std::io::Result<()> {
    let tmp = copy_synced_to_sibling_temp(bak, dst)?;
    match compute_file_sha256(&tmp) {
        Ok(actual) if actual.eq_ignore_ascii_case(expected_sha) => {}
        Ok(actual) => {
            let _ = fs::remove_file(&tmp);
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("backup temp copy SHA-256 mismatch: expected {expected_sha}, got {actual}"),
            ));
        }
        Err(err) => {
            let _ = fs::remove_file(&tmp);
            return Err(std::io::Error::other(format!(
                "failed to verify backup temp copy: {err}"
            )));
        }
    }
    if let Err(err) = fs::rename(&tmp, dst) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    // Post-write verification gate: NEVER delete `bak` unless live `dst` matches `expected_sha`.
    match compute_file_sha256(dst) {
        Ok(actual) if actual.eq_ignore_ascii_case(expected_sha) => {}
        Ok(actual) => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "restored live file SHA-256 mismatch: expected {expected_sha}, got {actual}; backup preserved"
                ),
            ));
        }
        Err(err) => {
            return Err(std::io::Error::other(format!(
                "failed to verify restored live file: {err}; backup preserved"
            )));
        }
    }
    fs::remove_file(bak)?;
    Ok(())
}

fn norm_rel_string(rel: &Path) -> String {
    rel.to_string_lossy().replace('\\', "/")
}

/// Atomically swaps staged files into `target_root`, backing up overwritten files
/// into `backup_root`. If ANY error occurs mid-transaction, only actions actually
/// performed are rolled back and any unfinished actions are returned in `SwapFailed`.
pub fn atomic_swap_with_rollback(
    staging_root: &Path,
    target_root: &Path,
    backup_root: &Path,
    rel_paths: &[PathBuf],
    fault_hook: Option<SwapFaultHook<'_>>,
) -> Result<(), TufError> {
    atomic_swap_with_rollback_tracked(
        staging_root,
        target_root,
        backup_root,
        rel_paths,
        fault_hook,
    )
    .map(|_| ())
}

/// Same as `atomic_swap_with_rollback`, returning the exact per-file rollback actions
/// recorded for the committed transaction so callers can roll back cleanly on later failures.
pub fn atomic_swap_with_rollback_tracked(
    staging_root: &Path,
    target_root: &Path,
    backup_root: &Path,
    rel_paths: &[PathBuf],
    fault_hook: Option<SwapFaultHook<'_>>,
) -> Result<Vec<RollbackAction>, TufError> {
    fs::create_dir_all(target_root)?;
    fs::create_dir_all(backup_root)?;

    let mut validated = Vec::with_capacity(rel_paths.len());
    for rel in rel_paths {
        let raw = rel.to_string_lossy();
        let clean = validate_manifest_rel_path(&raw, target_root)?;
        validated.push(clean);
    }

    let mut applied_actions: Vec<RollbackAction> = Vec::new();
    let fail = |rel: &Path, applied: &[RollbackAction], source: std::io::Error| -> TufError {
        let rb = rollback_actions_checked(target_root, backup_root, applied);
        TufError::SwapFailed {
            path: norm_rel_string(rel),
            rollback_ok: rb.is_clean(),
            remaining_actions: rb.remaining_actions,
            rollback_failures: rb.failures,
            source,
        }
    };

    for rel in &validated {
        let src = staging_root.join(rel);
        let dst = target_root.join(rel);
        let bak = backup_root.join(rel);
        let norm = norm_rel_string(rel);

        if !src.is_file() {
            return Err(fail(
                rel,
                &applied_actions,
                std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    format!("staged file missing: {}", src.display()),
                ),
            ));
        }

        if dst.is_file() {
            // Capture identity before removing the live file. Never trust a backup to attest itself.
            let orig_sha = compute_file_sha256(&dst)
                .map_err(|err| fail(rel, &applied_actions, std::io::Error::other(err)))?;
            if let Err(err) = move_file_or_copy(&dst, &bak) {
                return Err(fail(rel, &applied_actions, err));
            }
            applied_actions.push(RollbackAction::RestoreBackup {
                rel_path: norm,
                original_sha256: Some(orig_sha),
            });

            // Optional fault hook for deterministic rollback testing.
            if let Some(hook) = fault_hook {
                if let Err(err) = hook(rel) {
                    return Err(fail(rel, &applied_actions, err));
                }
            }

            // Step 2: move staged file into target_root.
            if let Err(err) = move_file_or_copy(&src, &dst) {
                return Err(fail(rel, &applied_actions, err));
            }
        } else {
            // Brand-new file: record staged SHA-256 before placing so rollback never deletes
            // an unrelated file if interrupted or retried later.
            let staged_sha = match compute_file_sha256(&src) {
                Ok(sha) => sha,
                Err(err) => {
                    return Err(fail(rel, &applied_actions, std::io::Error::other(err)));
                }
            };

            if let Some(hook) = fault_hook {
                if let Err(err) = hook(rel) {
                    return Err(fail(rel, &applied_actions, err));
                }
            }

            if let Err(err) = move_file_or_copy(&src, &dst) {
                if dst.is_file()
                    && compute_file_sha256(&dst)
                        .is_ok_and(|actual| actual.eq_ignore_ascii_case(&staged_sha))
                {
                    applied_actions.push(RollbackAction::RemoveNewFile {
                        rel_path: norm,
                        staged_sha256: Some(staged_sha),
                    });
                }
                return Err(fail(rel, &applied_actions, err));
            }
            applied_actions.push(RollbackAction::RemoveNewFile {
                rel_path: norm,
                staged_sha256: Some(staged_sha),
            });
        }
    }

    Ok(applied_actions)
}

pub const PENDING_ROLLBACK_FILE: &str = "pending-rollback.json";
pub const PENDING_ROLLBACK_SCHEMA_VERSION: u32 = 2;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RollbackAction {
    RestoreBackup {
        rel_path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        original_sha256: Option<String>,
    },
    RemoveNewFile {
        rel_path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        staged_sha256: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RollbackFileFailure {
    pub rel_path: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RollbackReport {
    pub restored: Vec<PathBuf>,
    pub removed_new: Vec<PathBuf>,
    pub failures: Vec<RollbackFileFailure>,
    pub remaining_actions: Vec<RollbackAction>,
    pub remaining_rel_paths: Vec<PathBuf>,
}

impl RollbackReport {
    pub fn is_clean(&self) -> bool {
        self.failures.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingRollbackEntry {
    pub target_root: PathBuf,
    pub backup_root: PathBuf,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<RollbackAction>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rel_paths: Vec<String>,
}

impl PendingRollbackEntry {
    /// Returns explicit v2 actions when present; otherwise interprets legacy v1 `rel_paths`
    /// conservatively as `RestoreBackup` with unknown digest so recovery never deletes live files.
    pub fn effective_actions(&self) -> Vec<RollbackAction> {
        if !self.actions.is_empty() {
            self.actions.clone()
        } else {
            self.rel_paths
                .iter()
                .map(|p| RollbackAction::RestoreBackup {
                    rel_path: p.clone(),
                    original_sha256: None,
                })
                .collect()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingRollbackRecord {
    pub schema_version: u32,
    pub reason: String,
    pub entries: Vec<PendingRollbackEntry>,
}

/// Executes explicit per-file rollback actions strictly:
/// - `RestoreBackup`: restores backup if present; if backup is missing, accepts the file as
///   already restored ONLY when `original_sha256` is known and matches the live file.
///   NEVER deletes a live file when backup is missing or evidence is insufficient.
/// - `RemoveNewFile`: removes only if present and (when `staged_sha256` is recorded) matching
///   the staged digest.
pub fn rollback_actions_checked(
    target_root: &Path,
    backup_root: &Path,
    actions: &[RollbackAction],
) -> RollbackReport {
    let mut report = RollbackReport::default();
    for action in actions.iter().rev() {
        let rel_str = match action {
            RollbackAction::RestoreBackup { rel_path, .. }
            | RollbackAction::RemoveNewFile { rel_path, .. } => rel_path.as_str(),
        };
        let clean_rel = match validate_manifest_rel_path(rel_str, target_root) {
            Ok(p) => p,
            Err(err) => {
                report.failures.push(RollbackFileFailure {
                    rel_path: rel_str.to_string(),
                    reason: format!("invalid rollback path: {err}"),
                });
                report.remaining_actions.push(action.clone());
                report.remaining_rel_paths.push(PathBuf::from(rel_str));
                continue;
            }
        };
        let norm = norm_rel_string(&clean_rel);
        let bak = backup_root.join(&clean_rel);
        let dst = target_root.join(&clean_rel);

        match action {
            RollbackAction::RestoreBackup {
                original_sha256, ..
            } => {
                if bak.is_file() {
                    let Some(expected) = original_sha256.as_deref() else {
                        report.failures.push(RollbackFileFailure {
                            rel_path: norm,
                            reason: "Original SHA-256 unavailable; automatic restore blocked. Preserve the backup and verify the original installation manually.".into(),
                        });
                        report.remaining_actions.push(action.clone());
                        report.remaining_rel_paths.push(clean_rel);
                        continue;
                    };
                    let actual_bak_sha = match compute_file_sha256(&bak) {
                        Ok(sha) => sha,
                        Err(err) => {
                            report.failures.push(RollbackFileFailure {
                                rel_path: norm,
                                reason: format!(
                                    "failed to verify backup SHA-256 before restore: {err}; preserving live file and backup"
                                ),
                            });
                            report.remaining_actions.push(action.clone());
                            report.remaining_rel_paths.push(clean_rel);
                            continue;
                        }
                    };
                    if !actual_bak_sha.eq_ignore_ascii_case(expected) {
                        report.failures.push(RollbackFileFailure {
                            rel_path: norm,
                            reason: format!("backup SHA-256 mismatch (expected {expected}, got {actual_bak_sha}); preserving live file and backup"),
                        });
                        report.remaining_actions.push(action.clone());
                        report.remaining_rel_paths.push(clean_rel);
                        continue;
                    }
                    if let Err(err) = restore_backup_file_verified(&bak, &dst, expected) {
                        report.failures.push(RollbackFileFailure {
                            rel_path: norm.clone(),
                            reason: err.to_string(),
                        });
                        report.remaining_actions.push(action.clone());
                        report.remaining_rel_paths.push(clean_rel);
                    } else {
                        report.restored.push(clean_rel);
                    }
                } else if dst.is_file() {
                    if let Some(expected) = original_sha256.as_deref() {
                        if compute_file_sha256(&dst)
                            .is_ok_and(|actual| actual.eq_ignore_ascii_case(expected))
                        {
                            report.restored.push(clean_rel);
                            continue;
                        }
                    }
                    let reason = match original_sha256 {
                        Some(_) => {
                            "backup missing and live file hash does not match original; preserving live file"
                        }
                        None => {
                            "backup missing and original hash unavailable; preserving live file"
                        }
                    };
                    report.failures.push(RollbackFileFailure {
                        rel_path: norm,
                        reason: reason.to_string(),
                    });
                    report.remaining_actions.push(action.clone());
                    report.remaining_rel_paths.push(clean_rel);
                } else {
                    report.failures.push(RollbackFileFailure {
                        rel_path: norm,
                        reason: "both backup and live file are missing".to_string(),
                    });
                    report.remaining_actions.push(action.clone());
                    report.remaining_rel_paths.push(clean_rel);
                }
            }
            RollbackAction::RemoveNewFile { staged_sha256, .. } => {
                if !dst.exists() {
                    continue;
                }
                if !dst.is_file() {
                    report.failures.push(RollbackFileFailure {
                        rel_path: norm,
                        reason: "expected newly added file to remove, found non-file entry"
                            .to_string(),
                    });
                    report.remaining_actions.push(action.clone());
                    report.remaining_rel_paths.push(clean_rel);
                    continue;
                }
                let Some(expected) = staged_sha256.as_deref() else {
                    report.failures.push(RollbackFileFailure {
                        rel_path: norm,
                        reason: "staged_sha256 missing for RemoveNewFile; refusing to delete unverified live file".to_string(),
                    });
                    report.remaining_actions.push(action.clone());
                    report.remaining_rel_paths.push(clean_rel);
                    continue;
                };
                match compute_file_sha256(&dst) {
                    Ok(actual) if actual.eq_ignore_ascii_case(expected) => {}
                    Ok(actual) => {
                        report.failures.push(RollbackFileFailure {
                            rel_path: norm,
                            reason: format!(
                                "live file hash ({actual}) differs from staged new file ({expected}); preserving live file"
                            ),
                        });
                        report.remaining_actions.push(action.clone());
                        report.remaining_rel_paths.push(clean_rel);
                        continue;
                    }
                    Err(err) => {
                        report.failures.push(RollbackFileFailure {
                            rel_path: norm,
                            reason: format!("failed to verify live file before removal: {err}"),
                        });
                        report.remaining_actions.push(action.clone());
                        report.remaining_rel_paths.push(clean_rel);
                        continue;
                    }
                }
                if let Err(err) = fs::remove_file(&dst) {
                    report.failures.push(RollbackFileFailure {
                        rel_path: norm,
                        reason: err.to_string(),
                    });
                    report.remaining_actions.push(action.clone());
                    report.remaining_rel_paths.push(clean_rel);
                } else {
                    report.removed_new.push(clean_rel);
                }
            }
        }
    }
    report.remaining_actions.reverse();
    report.remaining_rel_paths.reverse();
    report
}

/// Conservative helper for legacy callers that only supply relative paths.
/// Treats every path as `RestoreBackup { original_sha256: None }` so missing backups
/// NEVER cause live files to be deleted.
pub fn rollback_applied_files_checked(
    target_root: &Path,
    backup_root: &Path,
    rel_paths: &[PathBuf],
) -> RollbackReport {
    let actions: Vec<RollbackAction> = rel_paths
        .iter()
        .map(|rel| RollbackAction::RestoreBackup {
            rel_path: norm_rel_string(rel),
            original_sha256: None,
        })
        .collect();
    rollback_actions_checked(target_root, backup_root, &actions)
}

pub fn join_url(base: &str, rel_path: &str) -> String {
    let b = base.trim_end_matches('/');
    let r = rel_path.trim_start_matches(['/', '\\']).replace('\\', "/");
    format!("{b}/{r}")
}

/// Validates that a string is a 64-character ASCII hex SHA-256 digest and not all zeros.
pub fn is_valid_sha256_hex(s: &str) -> bool {
    let trimmed = s.trim();
    trimmed.len() == 64
        && trimmed.bytes().all(|b| b.is_ascii_hexdigit())
        && trimmed.bytes().any(|b| b != b'0')
}

/// Rejects URLs that contain duplicated consecutive version segments like `/0.9.0/0.9.0/`.
pub fn validate_no_duplicate_version_segment(url: &str, version: &str) -> Result<(), TufError> {
    let ver = version.trim().trim_matches('/');
    if ver.is_empty() {
        return Ok(());
    }
    let path_only = url
        .split('?')
        .next()
        .unwrap_or(url)
        .split('#')
        .next()
        .unwrap_or(url);
    let segments: Vec<&str> = path_only
        .split(['/', '\\'])
        .filter(|seg| !seg.is_empty())
        .collect();
    for pair in segments.windows(2) {
        if pair[0].eq_ignore_ascii_case(ver) && pair[1].eq_ignore_ascii_case(ver) {
            return Err(TufError::SchemaInvalid(format!(
                "URL '{url}' contains duplicated version segment '/{ver}/{ver}/'"
            )));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackagedFileEntryRaw {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackagedGroupRaw {
    #[serde(default)]
    pub remote_prefix: Option<String>,
    #[serde(default)]
    pub total_files: Option<usize>,
    #[serde(default)]
    pub total_bytes: Option<u64>,
    pub files: Vec<PackagedFileEntryRaw>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackagedGameBuildManifestRaw {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub version: String,
    #[serde(default)]
    pub published_at: Option<String>,
    pub base_url: String,
    #[serde(default)]
    pub fallback_base_urls: Vec<String>,
    #[serde(default)]
    pub total_files: Option<usize>,
    #[serde(default)]
    pub total_bytes: Option<u64>,
    pub packages: std::collections::BTreeMap<String, PackagedGroupRaw>,
}

/// Parses a game build manifest from raw JSON bytes.
/// Supports BOTH:
/// 1. The real R2 packaged schema (`packages: { client: {...}, catalog: {...} }`)
/// 2. The legacy flat schema (`files: [...]`)
///
/// Validates relative paths (no traversal), SHA-256 hex format, and declared package/aggregate totals.
pub fn parse_game_build_manifest(bytes: &[u8]) -> Result<GameBuildManifest, TufError> {
    let val: serde_json::Value = serde_json::from_slice(bytes)?;
    let obj = val
        .as_object()
        .ok_or_else(|| TufError::SchemaInvalid("Manifest root must be a JSON object".into()))?;

    if obj.contains_key("packages") {
        let raw: PackagedGameBuildManifestRaw = serde_json::from_value(val)?;
        if raw.version.trim().is_empty() {
            return Err(TufError::SchemaInvalid(
                "Manifest 'version' is empty".into(),
            ));
        }
        if raw.base_url.trim().is_empty() {
            return Err(TufError::SchemaInvalid(
                "Manifest 'base_url' is empty".into(),
            ));
        }
        if raw.packages.is_empty() {
            return Err(TufError::SchemaInvalid(
                "Manifest 'packages' object is empty".into(),
            ));
        }

        let mut files = Vec::new();
        let mut agg_files: usize = 0;
        let mut agg_bytes: u64 = 0;

        for (pkg_name, group) in raw.packages {
            let component = match pkg_name.as_str() {
                "client" => ManifestComponent::Client,
                "catalog" => ManifestComponent::Catalog,
                other => {
                    return Err(TufError::SchemaInvalid(format!(
                        "Unsupported package component '{other}' (expected 'client' or 'catalog')"
                    )));
                }
            };

            let prefix_clean = match group.remote_prefix.as_deref().map(str::trim) {
                Some(p) if !p.is_empty() => {
                    let clean_pb = validate_manifest_rel_path(p, Path::new("."))?;
                    clean_pb.to_string_lossy().replace('\\', "/")
                }
                _ => String::new(),
            };

            let mut pkg_bytes: u64 = 0;
            let pkg_files = group.files.len();

            for entry in group.files {
                let clean_rel = validate_manifest_rel_path(&entry.path, Path::new("."))?;
                let norm_path = clean_rel.to_string_lossy().replace('\\', "/");
                if !is_valid_sha256_hex(&entry.sha256) {
                    return Err(TufError::SchemaInvalid(format!(
                        "Invalid SHA-256 hex for '{norm_path}' in package '{pkg_name}'"
                    )));
                }
                let remote_path = if prefix_clean.is_empty() {
                    None
                } else {
                    let combined = format!("{prefix_clean}/{norm_path}");
                    let _ = validate_manifest_rel_path(&combined, Path::new("."))?;
                    Some(combined)
                };
                pkg_bytes = pkg_bytes.checked_add(entry.size).ok_or_else(|| {
                    TufError::SchemaInvalid(format!(
                        "Integer overflow summing byte sizes in package '{pkg_name}'"
                    ))
                })?;
                files.push(ManifestFileEntry {
                    path: norm_path,
                    size: entry.size,
                    sha256: entry.sha256.to_ascii_lowercase(),
                    component,
                    url: None,
                    remote_path,
                });
            }

            if let Some(declared_files) = group.total_files {
                if declared_files != pkg_files {
                    return Err(TufError::SchemaInvalid(format!(
                        "Package '{pkg_name}' total_files mismatch: declared {declared_files}, actual {pkg_files}"
                    )));
                }
            }
            if let Some(declared_bytes) = group.total_bytes {
                if declared_bytes != pkg_bytes {
                    return Err(TufError::SchemaInvalid(format!(
                        "Package '{pkg_name}' total_bytes mismatch: declared {declared_bytes}, actual {pkg_bytes}"
                    )));
                }
            }

            agg_files = agg_files.checked_add(pkg_files).ok_or_else(|| {
                TufError::SchemaInvalid("Integer overflow summing aggregate file count".into())
            })?;
            agg_bytes = agg_bytes.checked_add(pkg_bytes).ok_or_else(|| {
                TufError::SchemaInvalid("Integer overflow summing aggregate byte size".into())
            })?;
        }

        if let Some(declared_total_files) = raw.total_files {
            if declared_total_files != agg_files {
                return Err(TufError::SchemaInvalid(format!(
                    "Manifest total_files mismatch: declared {declared_total_files}, actual {agg_files}"
                )));
            }
        }
        if let Some(declared_total_bytes) = raw.total_bytes {
            if declared_total_bytes != agg_bytes {
                return Err(TufError::SchemaInvalid(format!(
                    "Manifest total_bytes mismatch: declared {declared_total_bytes}, actual {agg_bytes}"
                )));
            }
        }

        Ok(GameBuildManifest {
            schema_version: raw.schema_version,
            version: raw.version,
            published_at: raw.published_at.unwrap_or_default(),
            base_url: raw.base_url,
            fallback_base_urls: raw.fallback_base_urls,
            files,
        })
    } else {
        let mut manifest: GameBuildManifest = serde_json::from_value(val)?;
        if manifest.version.trim().is_empty() {
            return Err(TufError::SchemaInvalid(
                "Manifest 'version' is empty".into(),
            ));
        }
        if manifest.base_url.trim().is_empty() {
            return Err(TufError::SchemaInvalid(
                "Manifest 'base_url' is empty".into(),
            ));
        }
        for entry in &mut manifest.files {
            let clean_rel = validate_manifest_rel_path(&entry.path, Path::new("."))?;
            entry.path = clean_rel.to_string_lossy().replace('\\', "/");
            if !is_valid_sha256_hex(&entry.sha256) {
                return Err(TufError::SchemaInvalid(format!(
                    "Invalid SHA-256 hex for '{}'",
                    entry.path
                )));
            }
            if let Some(ref rp) = entry.remote_path {
                let clean_rp = validate_manifest_rel_path(rp, Path::new("."))?;
                entry.remote_path = Some(clean_rp.to_string_lossy().replace('\\', "/"));
            }
        }
        Ok(manifest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn embedded_trust_anchor_is_valid_and_rejects_test_vector() {
        let embedded = embedded_public_key_bytes().expect("production trust anchor must be valid");
        assert_eq!(
            hex::encode(embedded),
            embedded_public_key_hex().to_ascii_lowercase()
        );
        assert!(
            !compute_bytes_sha256(&embedded)
                .eq_ignore_ascii_case(FORBIDDEN_TEST_VECTOR_PUBKEY_SHA256),
            "production trust anchor must not be the RFC 8032 test vector"
        );
        // Derive the RFC 8032 Test 1 vector pubkey dynamically from its published seed.
        let rfc8032_seed: [u8; 32] =
            hex::decode("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60")
                .unwrap()
                .try_into()
                .unwrap();
        let forbidden_sk = SigningKey::from_bytes(&rfc8032_seed);
        let forbidden_hex = hex::encode(forbidden_sk.verifying_key().to_bytes());
        assert!(matches!(
            decode_public_key_hex(&forbidden_hex),
            Err(TufError::InvalidPublicKey(_))
        ));
    }

    #[test]
    fn ed25519_verify_accepts_valid_hex_and_base64_and_rejects_tampering() {
        let (sk, vk) = generate_keypair();
        let pub_bytes = vk.to_bytes();
        let payload = br#"{"version":"W5.0-BetaTest-1.0","files":[]}"#;

        let sig = sign_bytes(&sk, payload);
        let sig_hex = encode_sig_hex(&sig);
        let sig_b64 = encode_sig_base64(&sig);

        assert!(verify_ed25519_signature(payload, &sig_hex, &pub_bytes).is_ok());
        assert!(verify_ed25519_signature(payload, &sig_b64, &pub_bytes).is_ok());

        // Flip 1 byte in manifest -> MUST fail
        let mut tampered = payload.to_vec();
        tampered[2] ^= 0x01;
        assert!(matches!(
            verify_ed25519_signature(&tampered, &sig_hex, &pub_bytes),
            Err(TufError::SignatureInvalid(_))
        ));

        // Wrong key -> MUST fail
        let (_, other_vk) = generate_keypair();
        assert!(matches!(
            verify_ed25519_signature(payload, &sig_hex, &other_vk.to_bytes()),
            Err(TufError::SignatureInvalid(_))
        ));
    }

    #[test]
    fn path_validator_blocks_traversal_absolute_unc_drive_and_reserved_names() {
        let root = TempDir::new().expect("tempdir");

        assert!(validate_manifest_rel_path("launcher.exe", root.path()).is_ok());
        assert!(validate_manifest_rel_path("launcher_Data/app.info", root.path()).is_ok());
        assert!(validate_manifest_rel_path(r"catalog\tables\items.bin", root.path()).is_ok());

        for bad in [
            "",
            "../evil.dll",
            "a/../../evil.dll",
            r"C:\Windows\System32\cmd.exe",
            "/etc/passwd",
            r"\Windows\System32\kernel32.dll",
            r"\\server\share\file.dll",
            "CON.txt",
            "sub/NUL",
            "bad\0name.dll",
        ] {
            assert!(
                validate_manifest_rel_path(bad, root.path()).is_err(),
                "Expected unsafe path rejection for '{bad}'"
            );
        }
    }

    #[test]
    fn atomic_swap_commits_cleanly_and_rolls_back_on_mid_swap_io_error() {
        let tmp = TempDir::new().expect("tempdir");
        let staging = tmp.path().join("staging");
        let target = tmp.path().join("target");
        let backup = tmp.path().join("backup");

        fs::create_dir_all(&staging).unwrap();
        fs::create_dir_all(&target).unwrap();

        fs::write(target.join("a.bin"), b"OLD_A").unwrap();
        fs::write(target.join("b.bin"), b"OLD_B").unwrap();
        fs::write(staging.join("a.bin"), b"NEW_A").unwrap();
        fs::write(staging.join("b.bin"), b"NEW_B").unwrap();

        let rels = vec![PathBuf::from("a.bin"), PathBuf::from("b.bin")];

        // Inject failure on b.bin -> a.bin MUST roll back to OLD_A!
        let fault = |p: &Path| -> std::io::Result<()> {
            if p == Path::new("b.bin") {
                Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "simulated mid-swap failure",
                ))
            } else {
                Ok(())
            }
        };

        let err = atomic_swap_with_rollback(&staging, &target, &backup, &rels, Some(&fault))
            .expect_err("mid-swap failure must return error");
        assert!(matches!(
            err,
            TufError::SwapFailed {
                rollback_ok: true,
                ..
            }
        ));
        assert_eq!(fs::read(target.join("a.bin")).unwrap(), b"OLD_A");
        assert_eq!(fs::read(target.join("b.bin")).unwrap(), b"OLD_B");

        // Re-create staged a.bin since rollback left staging without it? Wait: a.bin was moved
        // to target and then deleted during rollback, so restore staging a.bin for happy-path check.
        fs::write(staging.join("a.bin"), b"NEW_A").unwrap();
        let backup2 = tmp.path().join("backup2");
        atomic_swap_with_rollback(&staging, &target, &backup2, &rels, None)
            .expect("clean swap succeeds");
        assert_eq!(fs::read(target.join("a.bin")).unwrap(), b"NEW_A");
        assert_eq!(fs::read(target.join("b.bin")).unwrap(), b"NEW_B");
    }

    #[test]
    fn version_comparison_handles_semver_and_game_tags() {
        assert!(is_version_newer("0.9.0", "0.9.1"));
        assert!(is_version_newer("0.9.9", "1.0.0"));
        assert!(!is_version_newer("1.0.0", "1.0.0"));
        assert!(!is_version_newer("1.2.0", "1.1.9"));
        assert!(is_version_newer("W5.0-BetaTest-1.0", "W5.0-BetaTest-1.1"));
        assert!(!is_version_newer("W5.0-BetaTest-1.1", "W5.0-BetaTest-1.0"));
        // Backend releases after the beta are `W5.<update>.<patch>` and must keep the `W`.
        assert!(is_version_newer("W5.0-BetaTest-1.0", "W5.1.0"));
        assert!(!is_version_newer("W5.1.0", "W5.0-BetaTest-1.0"));
        assert!(is_version_newer("W5.1.0", "W5.1.1"));
        assert!(is_version_newer("W5.1.9", "W5.1.10"));
        assert!(is_version_newer("W5.1.9", "W5.2.0"));
        assert!(!is_version_newer("W5.0-BetaTest-1.0", "5.1.0"));
        assert!(!is_version_newer("W5.0-BetaTest-1.0", "W5.0.1"));
        assert!(is_version_newer("1.0.0-beta.1", "1.0.0"));
        assert!(!is_version_newer("1.0.0", "1.0.0-beta.1"));
    }

    #[test]
    fn freshness_policy_enforces_expiry_min_launcher_and_anti_downgrade_but_allows_repair() {
        let now = parse_rfc3339_utc_secs("2026-12-20T12:00:00Z").unwrap();
        // Expired metadata rejected
        assert!(validate_freshness_policy(
            1,
            "1.1.0",
            "aaa",
            Some(2),
            Some("2026-12-19T00:00:00Z"),
            None,
            Some("1.0.0"),
            Some("1.0.0"),
            Some("bbb"),
            Some(1),
            now,
            false
        )
        .is_err());
        // Lower launcher version rejected
        assert!(validate_freshness_policy(
            1,
            "1.1.0",
            "aaa",
            Some(2),
            None,
            Some("1.2.0"),
            Some("1.0.0"),
            Some("1.0.0"),
            Some("bbb"),
            Some(1),
            now,
            false
        )
        .is_err());
        // Lower sequence rejected
        assert!(validate_freshness_policy(
            1,
            "1.1.0",
            "aaa",
            Some(1),
            None,
            None,
            Some("1.0.0"),
            Some("1.0.0"),
            Some("bbb"),
            Some(2),
            now,
            false
        )
        .is_err());
        // Equivocation (same sequence, different SHA) rejected
        assert!(validate_freshness_policy(
            1,
            "1.0.0",
            "aaa",
            Some(2),
            None,
            None,
            Some("1.0.0"),
            Some("1.0.0"),
            Some("bbb"),
            Some(2),
            now,
            false
        )
        .is_err());
        // Strictly older version rejected
        assert!(validate_freshness_policy(
            1,
            "0.9.9",
            "aaa",
            None,
            None,
            None,
            Some("1.0.0"),
            Some("1.0.0"),
            Some("bbb"),
            None,
            now,
            false
        )
        .is_err());
        // Same-version same-SHA repair allowed
        assert!(validate_freshness_policy(
            1,
            "1.0.0",
            "bbb",
            Some(2),
            Some("2027-01-01T00:00:00Z"),
            Some("1.0.0"),
            Some("1.0.0"),
            Some("1.0.0"),
            Some("bbb"),
            Some(2),
            now,
            false
        )
        .is_ok());
    }

    #[test]
    fn packaged_manifest_parses_with_remote_prefixes_and_validates_totals() {
        let sha_a = "1111111111111111111111111111111111111111111111111111111111111111";
        let sha_b = "2222222222222222222222222222222222222222222222222222222222222222";
        let raw = format!(
            r#"{{
                "version": "W5.0-BetaTest-1.0",
                "base_url": "https://oflh-cdn.aiorila.xyz/W5.0-BetaTest-1.0",
                "total_files": 2,
                "total_bytes": 150,
                "packages": {{
                    "client": {{
                        "remote_prefix": "client",
                        "total_files": 1,
                        "total_bytes": 100,
                        "files": [{{"path": "GameAssembly.dll", "size": 100, "sha256": "{sha_a}"}}]
                    }},
                    "catalog": {{
                        "remote_prefix": "catalog",
                        "total_files": 1,
                        "total_bytes": 50,
                        "files": [{{"path": "data/Ability.json", "size": 50, "sha256": "{sha_b}"}}]
                    }}
                }}
            }}"#
        );
        let parsed = parse_game_build_manifest(raw.as_bytes()).expect("valid packaged manifest");
        assert_eq!(parsed.version, "W5.0-BetaTest-1.0");
        assert_eq!(parsed.files.len(), 2);

        let cat = parsed
            .files
            .iter()
            .find(|f| f.component == ManifestComponent::Catalog)
            .unwrap();
        assert_eq!(cat.path, "data/Ability.json");
        assert_eq!(
            cat.remote_path.as_deref(),
            Some("catalog/data/Ability.json")
        );

        let cli = parsed
            .files
            .iter()
            .find(|f| f.component == ManifestComponent::Client)
            .unwrap();
        assert_eq!(cli.path, "GameAssembly.dll");
        assert_eq!(cli.remote_path.as_deref(), Some("client/GameAssembly.dll"));
    }

    #[test]
    fn packaged_manifest_rejects_mismatched_totals_bad_sha_and_traversal() {
        let valid_sha = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let bad_total = format!(
            r#"{{
                "version": "1.0",
                "base_url": "https://cdn.example/1.0",
                "total_files": 99,
                "total_bytes": 10,
                "packages": {{
                    "client": {{
                        "remote_prefix": "client",
                        "total_files": 1,
                        "total_bytes": 10,
                        "files": [{{"path": "a.dll", "size": 10, "sha256": "{valid_sha}"}}]
                    }}
                }}
            }}"#
        );
        assert!(matches!(
            parse_game_build_manifest(bad_total.as_bytes()),
            Err(TufError::SchemaInvalid(_))
        ));

        let bad_sha = r#"{
            "version": "1.0",
            "base_url": "https://cdn.example/1.0",
            "packages": {
                "client": {
                    "remote_prefix": "client",
                    "files": [{"path": "a.dll", "size": 10, "sha256": "0000000000000000000000000000000000000000000000000000000000000000"}]
                }
            }
        }"#;
        assert!(matches!(
            parse_game_build_manifest(bad_sha.as_bytes()),
            Err(TufError::SchemaInvalid(_))
        ));

        let traversal = format!(
            r#"{{
                "version": "1.0",
                "base_url": "https://cdn.example/1.0",
                "packages": {{
                    "client": {{
                        "remote_prefix": "client",
                        "files": [{{"path": "../evil.dll", "size": 10, "sha256": "{valid_sha}"}}]
                    }}
                }}
            }}"#
        );
        assert!(matches!(
            parse_game_build_manifest(traversal.as_bytes()),
            Err(TufError::UnsafePath { .. })
        ));
    }

    #[test]
    fn duplicate_version_segment_is_rejected() {
        assert!(validate_no_duplicate_version_segment(
            "https://launcher.aiorila.xyz/releases/0.9.0/0.9.0/Updater.exe",
            "0.9.0"
        )
        .is_err());
        assert!(validate_no_duplicate_version_segment(
            "https://launcher.aiorila.xyz/releases/0.9.0/Updater.exe",
            "0.9.0"
        )
        .is_ok());
    }

    #[test]
    fn legacy_flat_manifest_still_parses() {
        let valid_sha = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let raw = format!(
            r#"{{
                "schema_version": 1,
                "version": "1.0.0",
                "published_at": "2026-12-19T00:00:00Z",
                "base_url": "https://cdn.example/1.0.0",
                "files": [{{"path": "bin/app.dll", "size": 42, "sha256": "{valid_sha}"}}]
            }}"#
        );
        let parsed = parse_game_build_manifest(raw.as_bytes()).expect("legacy flat manifest");
        assert_eq!(parsed.files.len(), 1);
        assert_eq!(parsed.files[0].remote_path, None);
    }

    #[test]
    fn u01_sequence_transitions_enforce_non_stripping_and_allow_legacy_upgrade() {
        let sha_a = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let sha_b = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        // Forward upgrade from legacy (None) -> sequenced (Some(10)) is allowed.
        assert!(validate_freshness_policy(
            1,
            "1.1.0",
            sha_b,
            Some(10),
            None,
            None,
            Some("1.0.0"),
            Some("1.0.0"),
            Some(sha_a),
            None,
            1_700_000_000,
            false,
        )
        .is_ok());
        // Stripping release_sequence after sequenced install (Some(10) -> None) is rejected.
        assert!(validate_freshness_policy(
            1,
            "1.2.0",
            sha_b,
            None,
            None,
            None,
            Some("1.0.0"),
            Some("1.1.0"),
            Some(sha_a),
            Some(10),
            1_700_000_000,
            false,
        )
        .is_err());
    }

    #[cfg(windows)]
    #[test]
    fn l08_rollback_applied_files_checked_preserves_backup_when_live_file_is_locked() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = TempDir::new().expect("tempdir");
        let live = dir.path().join("live");
        let bak = dir.path().join("bak");
        fs::create_dir_all(&live).unwrap();
        fs::create_dir_all(&bak).unwrap();
        let rel = PathBuf::from("demo.txt");
        fs::write(live.join(&rel), b"new").unwrap();
        fs::write(bak.join(&rel), b"old").unwrap();

        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(live.join(&rel))
            .expect("open exclusive lock");

        let action = RollbackAction::RestoreBackup {
            rel_path: "demo.txt".into(),
            original_sha256: Some(compute_bytes_sha256(b"old")),
        };
        let failed = rollback_actions_checked(&live, &bak, &[action]);
        assert!(
            !failed.is_clean(),
            "locked file must report rollback failure"
        );
        assert_eq!(failed.remaining_rel_paths, vec![rel.clone()]);
        assert_eq!(fs::read_to_string(bak.join(&rel)).unwrap(), "old");

        drop(lock);
        assert_eq!(fs::read_to_string(live.join(&rel)).unwrap(), "new");

        let recovered = rollback_actions_checked(&live, &bak, &failed.remaining_actions);
        assert!(recovered.is_clean(), "retry after unlock must succeed");
        assert_eq!(fs::read_to_string(live.join(&rel)).unwrap(), "old");
        assert!(!bak.join(&rel).exists());
    }

    #[test]
    fn l08_missing_backup_and_hash_mismatches_never_delete_live_files() {
        let dir = TempDir::new().expect("tempdir");
        let live = dir.path().join("live");
        let bak = dir.path().join("bak");
        fs::create_dir_all(&live).unwrap();
        fs::create_dir_all(&bak).unwrap();
        fs::write(live.join("untouched.txt"), b"old").unwrap();
        fs::write(live.join("restored.txt"), b"old").unwrap();
        fs::write(live.join("mismatch.txt"), b"unexpected").unwrap();
        fs::write(live.join("new_modified.txt"), b"user-edited").unwrap();

        // Legacy path-only helper: missing backup MUST fail and preserve live file.
        let legacy = rollback_applied_files_checked(&live, &bak, &[PathBuf::from("untouched.txt")]);
        assert!(!legacy.is_clean());
        assert_eq!(fs::read(live.join("untouched.txt")).unwrap(), b"old");

        // Explicit actions: matching original hash succeeds without deleting; mismatched hashes preserve.
        let actions = vec![
            RollbackAction::RestoreBackup {
                rel_path: "restored.txt".into(),
                original_sha256: Some(compute_bytes_sha256(b"old")),
            },
            RollbackAction::RestoreBackup {
                rel_path: "mismatch.txt".into(),
                original_sha256: Some(compute_bytes_sha256(b"old")),
            },
            RollbackAction::RemoveNewFile {
                rel_path: "new_modified.txt".into(),
                staged_sha256: Some(compute_bytes_sha256(b"staged-new")),
            },
        ];
        let report = rollback_actions_checked(&live, &bak, &actions);
        assert!(!report.is_clean());
        assert_eq!(report.restored, vec![PathBuf::from("restored.txt")]);
        assert_eq!(report.remaining_actions.len(), 2);
        assert_eq!(fs::read(live.join("restored.txt")).unwrap(), b"old");
        assert_eq!(fs::read(live.join("mismatch.txt")).unwrap(), b"unexpected");
        assert_eq!(
            fs::read(live.join("new_modified.txt")).unwrap(),
            b"user-edited"
        );
    }

    #[cfg(windows)]
    #[test]
    fn l08_tracked_swap_returns_only_unfinished_locked_actions() {
        use std::os::windows::fs::OpenOptionsExt;
        use std::sync::Mutex;

        let dir = TempDir::new().expect("tempdir");
        let stage = dir.path().join("stage");
        let live = dir.path().join("live");
        let bak = dir.path().join("bak");
        fs::create_dir_all(&stage).unwrap();
        fs::create_dir_all(&live).unwrap();
        fs::write(live.join("a.txt"), b"old-a").unwrap();
        fs::write(stage.join("a.txt"), b"new-a").unwrap();
        fs::write(stage.join("new.txt"), b"staged-new").unwrap();
        fs::write(live.join("b.txt"), b"old-b").unwrap();
        fs::write(stage.join("b.txt"), b"new-b").unwrap();
        fs::write(live.join("c.txt"), b"old-c").unwrap();
        fs::write(stage.join("c.txt"), b"new-c").unwrap();

        let locks = Mutex::new(Vec::new());
        let hook = |p: &Path| -> std::io::Result<()> {
            if p == Path::new("b.txt") {
                let mut guard = locks.lock().unwrap();
                guard.push(
                    fs::OpenOptions::new()
                        .read(true)
                        .share_mode(0)
                        .open(live.join("a.txt"))?,
                );
                guard.push(
                    fs::OpenOptions::new()
                        .read(true)
                        .share_mode(0)
                        .open(live.join("new.txt"))?,
                );
                return Err(std::io::Error::other("simulated fault on b.txt"));
            }
            Ok(())
        };
        let rels = vec![
            PathBuf::from("a.txt"),
            PathBuf::from("new.txt"),
            PathBuf::from("b.txt"),
            PathBuf::from("c.txt"),
        ];
        let err = atomic_swap_with_rollback_tracked(&stage, &live, &bak, &rels, Some(&hook))
            .expect_err("must fail with incomplete rollback");
        let remaining = match err {
            TufError::SwapFailed {
                rollback_ok: false,
                remaining_actions,
                ..
            } => remaining_actions,
            other => panic!("unexpected error: {other:?}"),
        };
        assert_eq!(
            remaining,
            vec![
                RollbackAction::RestoreBackup {
                    rel_path: "a.txt".into(),
                    original_sha256: Some(compute_bytes_sha256(b"old-a")),
                },
                RollbackAction::RemoveNewFile {
                    rel_path: "new.txt".into(),
                    staged_sha256: Some(compute_bytes_sha256(b"staged-new")),
                },
            ]
        );
        // b.txt was rolled back cleanly and c.txt was never touched.
        assert_eq!(fs::read(live.join("b.txt")).unwrap(), b"old-b");
        assert_eq!(fs::read(live.join("c.txt")).unwrap(), b"old-c");

        drop(locks);
        let recovered = rollback_actions_checked(&live, &bak, &remaining);
        assert!(recovered.is_clean());
        assert_eq!(fs::read(live.join("a.txt")).unwrap(), b"old-a");
        assert!(!live.join("new.txt").exists());
        assert_eq!(fs::read(live.join("b.txt")).unwrap(), b"old-b");
        assert_eq!(fs::read(live.join("c.txt")).unwrap(), b"old-c");
    }

    #[test]
    fn l08_corrupt_backup_and_unverified_remove_new_fail_closed() {
        let dir = TempDir::new().expect("tempdir");
        let live = dir.path().join("live");
        let bak = dir.path().join("bak");
        fs::create_dir_all(&live).unwrap();
        fs::create_dir_all(&bak).unwrap();
        fs::write(live.join("a.txt"), b"new").unwrap();
        fs::write(bak.join("a.txt"), b"bad").unwrap();
        fs::write(live.join("added.txt"), b"maybe-user-file").unwrap();

        let corrupt_action = vec![RollbackAction::RestoreBackup {
            rel_path: "a.txt".into(),
            original_sha256: Some(compute_bytes_sha256(b"old")),
        }];
        let failed = rollback_actions_checked(&live, &bak, &corrupt_action);
        assert!(!failed.is_clean());
        assert_eq!(failed.remaining_actions, corrupt_action);
        assert_eq!(fs::read(live.join("a.txt")).unwrap(), b"new");
        assert_eq!(fs::read(bak.join("a.txt")).unwrap(), b"bad");

        // Supplying a valid backup matching original_sha256 lets retry succeed and removes backup.
        fs::write(bak.join("a.txt"), b"old").unwrap();
        let recovered = rollback_actions_checked(&live, &bak, &failed.remaining_actions);
        assert!(recovered.is_clean());
        assert_eq!(fs::read(live.join("a.txt")).unwrap(), b"old");
        assert!(!bak.join("a.txt").exists());

        // RemoveNewFile without staged_sha256 MUST refuse to delete live file.
        let unverified_remove = vec![RollbackAction::RemoveNewFile {
            rel_path: "added.txt".into(),
            staged_sha256: None,
        }];
        let refused = rollback_actions_checked(&live, &bak, &unverified_remove);
        assert!(!refused.is_clean());
        assert_eq!(refused.remaining_actions, unverified_remove);
        assert_eq!(
            fs::read(live.join("added.txt")).unwrap(),
            b"maybe-user-file"
        );
    }
}
