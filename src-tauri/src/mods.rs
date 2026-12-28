//! Mods replace asset bundles of the game, for example the one holding all of its text.
//!
//! The game folder is modded only while the game runs: `apply` moves the original bundles aside
//! before the game starts and `restore` puts them back afterwards. Updates, repairs and the
//! uninstaller therefore always see the original files. A journal in the game folder lets the
//! next start finish a `restore` that a crash interrupted.
//!
//! A bundle is named by the hash the game itself uses. After a game update that changes a bundle
//! its hash is gone, so an outdated mod is recognised and skipped instead of breaking the game.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use lh_tuf_core::compute_file_sha256;
use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use crate::error::LauncherError;

const MANIFEST_FILE: &str = "mod.json";
const ENABLED_FILE: &str = "enabled.json";
const SCHEMA_VERSION: u32 = 1;
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
const MAX_UNPACKED_BYTES: u64 = 8 * 1024 * 1024 * 1024;

/// Everything `apply` changes is recorded in this folder inside the game folder.
const WORK_DIR: &str = ".lh-mods";
const JOURNAL_FILE: &str = "active.json";
const BUNDLED_DIR: &str = "launcher_Data/StreamingAssets/yoo/DefaultPackage";
const CACHE_DIR: &str = "launcher_Data/yoo/DefaultPackage/CacheFiles";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModManifest {
    pub schema_version: u32,
    /// Folder name and identity. Installing a mod with the same id replaces it.
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    pub bundles: Vec<ModBundle>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModBundle {
    /// The game's own hash of the bundle this file replaces.
    pub replaces: String,
    /// File name inside the mod.
    pub file: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub size: u64,
    pub enabled: bool,
    /// False when the installed game does not have the files this mod replaces.
    pub compatible: bool,
    /// Names of enabled mods that replace the same files.
    pub conflicts: Vec<String>,
}

fn invalid(message: impl Into<String>) -> LauncherError {
    LauncherError::Other(message.into())
}

fn is_mod_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !id.starts_with('-')
}

fn is_bundle_hash(hash: &str) -> bool {
    hash.len() == 32
        && hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Mod files sit next to `mod.json`; plain names leave no way to write elsewhere.
fn is_file_name(name: &str) -> bool {
    (1..=100).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        && name.ends_with(".bundle")
        && !name.starts_with('.')
}

fn parse_manifest(bytes: &[u8]) -> Result<ModManifest, LauncherError> {
    let manifest: ModManifest = serde_json::from_slice(bytes)
        .map_err(|e| invalid(format!("mod.json is not valid: {e}")))?;
    if manifest.schema_version != SCHEMA_VERSION {
        return Err(invalid("This mod needs a newer launcher"));
    }
    if !is_mod_id(&manifest.id) {
        return Err(invalid(
            "mod.json: id may only contain lowercase letters, digits and '-'",
        ));
    }
    if manifest.name.trim().is_empty() || manifest.bundles.is_empty() {
        return Err(invalid("mod.json needs a name and at least one bundle"));
    }
    let (mut hashes, mut files) = (HashSet::new(), HashSet::new());
    for bundle in &manifest.bundles {
        if !is_bundle_hash(&bundle.replaces) || !is_file_name(&bundle.file) {
            return Err(invalid(format!(
                "mod.json has an invalid entry: {}",
                bundle.file
            )));
        }
        if !hashes.insert(&bundle.replaces) || !files.insert(bundle.file.to_ascii_lowercase()) {
            return Err(invalid(format!(
                "mod.json lists {} more than once",
                bundle.file
            )));
        }
    }
    Ok(manifest)
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), LauncherError> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

/// The installed mods, kept in the launcher's data folder.
pub struct ModLibrary {
    root: PathBuf,
}

impl ModLibrary {
    pub fn new(app_data_dir: &Path) -> Self {
        Self {
            root: app_data_dir.join("mods"),
        }
    }

    fn enabled(&self) -> Vec<String> {
        fs::read(self.root.join(ENABLED_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn save_enabled(&self, ids: &[String]) -> Result<(), LauncherError> {
        fs::create_dir_all(&self.root)?;
        write_json(&self.root.join(ENABLED_FILE), &ids)
    }

    fn installed(&self) -> Vec<ModManifest> {
        let Ok(entries) = fs::read_dir(&self.root) else {
            return Vec::new();
        };
        let mut mods: Vec<_> = entries
            .flatten()
            .filter_map(|entry| {
                let manifest =
                    parse_manifest(&fs::read(entry.path().join(MANIFEST_FILE)).ok()?).ok()?;
                (entry.file_name().to_str() == Some(manifest.id.as_str())).then_some(manifest)
            })
            .collect();
        mods.sort_by_key(|m| m.name.to_lowercase());
        mods
    }

    pub fn list(&self, game_dir: &Path) -> Vec<ModInfo> {
        let enabled: HashSet<_> = self.enabled().into_iter().collect();
        let mods = self.installed();
        mods.iter()
            .map(|m| ModInfo {
                id: m.id.clone(),
                name: m.name.clone(),
                version: m.version.clone(),
                author: m.author.clone(),
                description: m.description.clone(),
                size: m
                    .bundles
                    .iter()
                    .filter_map(|b| fs::metadata(self.root.join(&m.id).join(&b.file)).ok())
                    .map(|meta| meta.len())
                    .sum(),
                enabled: enabled.contains(&m.id),
                compatible: is_compatible(game_dir, m),
                conflicts: mods
                    .iter()
                    .filter(|other| other.id != m.id && enabled.contains(&other.id))
                    .filter(|other| overlap(m, other))
                    .map(|other| other.name.clone())
                    .collect(),
            })
            .collect()
    }

    /// Installs or updates a mod from a ZIP. A new mod is switched on unless another one is in
    /// its way; an updated mod keeps its setting under the same condition.
    pub fn install(&self, zip_path: &Path) -> Result<ModManifest, LauncherError> {
        let mut zip = ZipArchive::new(File::open(zip_path)?)
            .map_err(|_| invalid("This file is not a mod ZIP"))?;
        // `mod.json` may sit in the one folder that zipping a folder creates.
        let manifest_name = zip
            .file_names()
            .filter(|n| n.rsplit('/').next() == Some(MANIFEST_FILE) && n.matches('/').count() <= 1)
            .min_by_key(|n| n.len())
            .map(str::to_string)
            .ok_or_else(|| invalid("This ZIP has no mod.json, so it is not a mod"))?;
        let folder = manifest_name[..manifest_name.len() - MANIFEST_FILE.len()].to_string();
        let mut bytes = Vec::new();
        zip.by_name(&manifest_name)
            .map_err(|e| invalid(e.to_string()))?
            .take(MAX_MANIFEST_BYTES)
            .read_to_end(&mut bytes)?;
        let manifest = parse_manifest(&bytes)?;

        fs::create_dir_all(&self.root)?;
        let staging = self.root.join(format!(".new-{}", manifest.id));
        let _ = fs::remove_dir_all(&staging);
        fs::create_dir(&staging)?;
        let unpacked = (|| {
            let mut left = MAX_UNPACKED_BYTES;
            for bundle in &manifest.bundles {
                let entry = zip
                    .by_name(&format!("{folder}{}", bundle.file))
                    .map_err(|_| invalid(format!("The mod is missing {}", bundle.file)))?;
                let target = staging.join(&bundle.file);
                let mut out = File::create(&target)?;
                let written = std::io::copy(&mut entry.take(left + 1), &mut out)?;
                out.flush()?;
                left = left
                    .checked_sub(written)
                    .ok_or_else(|| invalid("The mod is too large"))?;
                if !is_unity_bundle(&target)
                    || !compute_file_sha256(&target)?.eq_ignore_ascii_case(&bundle.sha256)
                {
                    return Err(invalid(format!("{} in the mod is damaged", bundle.file)));
                }
            }
            write_json(&staging.join(MANIFEST_FILE), &manifest)
        })();
        if let Err(e) = unpacked {
            let _ = fs::remove_dir_all(&staging);
            return Err(e);
        }

        let mut enabled = self.enabled();
        let target = self.root.join(&manifest.id);
        let old = self.root.join(format!(".old-{}", manifest.id));
        let _ = fs::remove_dir_all(&old);
        let is_new = !target.exists();
        if !is_new {
            fs::rename(&target, &old)?;
        }
        if let Err(e) = fs::rename(&staging, &target) {
            if !is_new {
                let _ = fs::rename(&old, &target);
            }
            let _ = fs::remove_dir_all(&staging);
            return Err(e.into());
        }
        let _ = fs::remove_dir_all(&old);

        let wanted = is_new || enabled.contains(&manifest.id);
        enabled.retain(|id| *id != manifest.id);
        if wanted && self.blocking(&manifest, &enabled).is_none() {
            enabled.push(manifest.id.clone());
        }
        self.save_enabled(&enabled)?;
        Ok(manifest)
    }

    fn blocking(&self, manifest: &ModManifest, enabled: &[String]) -> Option<String> {
        self.installed()
            .into_iter()
            .find(|m| m.id != manifest.id && enabled.contains(&m.id) && overlap(m, manifest))
            .map(|m| m.name)
    }

    fn find(&self, id: &str) -> Result<ModManifest, LauncherError> {
        self.installed()
            .into_iter()
            .find(|m| m.id == id)
            .ok_or_else(|| invalid("This mod is not installed"))
    }

    pub fn set_enabled(&self, id: &str, on: bool) -> Result<(), LauncherError> {
        let manifest = self.find(id)?;
        let mut enabled = self.enabled();
        enabled.retain(|e| e != id);
        if on {
            if let Some(other) = self.blocking(&manifest, &enabled) {
                return Err(invalid(format!(
                    "{} changes the same files as {other}. Turn that one off first.",
                    manifest.name
                )));
            }
            enabled.push(id.to_string());
        }
        self.save_enabled(&enabled)
    }

    pub fn remove(&self, id: &str) -> Result<(), LauncherError> {
        let manifest = self.find(id)?;
        let mut enabled = self.enabled();
        enabled.retain(|e| e != id);
        self.save_enabled(&enabled)?;
        fs::remove_dir_all(self.root.join(manifest.id))?;
        Ok(())
    }

    /// Puts the enabled mods into the game folder. Mods made for another game version are left
    /// out and returned by name. On an error the game folder is back to its original files.
    pub fn apply(&self, game_dir: &Path) -> Result<AppliedMods, LauncherError> {
        restore(game_dir)?;
        let enabled = self.enabled();
        let mut result = AppliedMods::default();
        let mut plan: Vec<(PathBuf, String)> = Vec::new();
        let mut used: Vec<ModManifest> = Vec::new();
        for m in self.installed() {
            if !enabled.contains(&m.id) {
                continue;
            }
            if !is_compatible(game_dir, &m) {
                let reason = "made for another game version";
                result.skipped.push(format!("{} ({reason})", m.name));
                continue;
            }
            // Launcher 1.3.0 joins mods for one file and may have left several on in this list.
            if let Some(other) = used.iter().find(|other| overlap(other, &m)) {
                let reason = format!("changes the same files as {}", other.name);
                result.skipped.push(format!("{} ({reason})", m.name));
                continue;
            }
            for bundle in &m.bundles {
                let source = self.root.join(&m.id).join(&bundle.file);
                plan.extend(
                    locations(game_dir, &bundle.replaces)
                        .into_iter()
                        .map(|rel| (source.clone(), rel)),
                );
            }
            result.applied.push(m.name.clone());
            used.push(m);
        }
        if plan.is_empty() {
            return Ok(result);
        }
        if let Err(e) = put_in_place(game_dir, &plan) {
            restore(game_dir)?;
            return Err(e);
        }
        Ok(result)
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct AppliedMods {
    pub applied: Vec<String>,
    /// Enabled, but not usable, each with the reason.
    pub skipped: Vec<String>,
}

fn overlap(a: &ModManifest, b: &ModManifest) -> bool {
    a.bundles
        .iter()
        .any(|x| b.bundles.iter().any(|y| x.replaces == y.replaces))
}

fn is_compatible(game_dir: &Path, manifest: &ModManifest) -> bool {
    manifest
        .bundles
        .iter()
        .all(|b| !locations(game_dir, &b.replaces).is_empty())
}

fn is_unity_bundle(path: &Path) -> bool {
    let mut head = [0u8; 8];
    File::open(path)
        .and_then(|mut f| f.read_exact(&mut head))
        .is_ok()
        && &head == b"UnityFS\0"
}

/// Where the game keeps a bundle: shipped with the client, downloaded later, or both.
fn locations(game_dir: &Path, hash: &str) -> Vec<String> {
    [
        format!("{BUNDLED_DIR}/{hash}.bundle"),
        format!("{CACHE_DIR}/{}/{hash}/__data", &hash[..2]),
    ]
    .into_iter()
    .filter(|rel| game_dir.join(rel).is_file())
    .collect()
}

/// The game checks a downloaded bundle against the CRC-32 and size in the `__info` next to it:
/// a length-prefixed hex string of the CRC bytes, lowest first, then the size as a 64-bit number.
fn cache_info(data: &Path) -> Result<Vec<u8>, LauncherError> {
    let mut crc = u32::MAX;
    let mut size = 0u64;
    let mut buf = vec![0u8; 256 * 1024];
    let mut file = File::open(data)?;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        for byte in &buf[..n] {
            crc = CRC_TABLE[((crc ^ u32::from(*byte)) & 0xff) as usize] ^ (crc >> 8);
        }
    }
    let text = format!("{:08x}", (!crc).swap_bytes());
    let mut out = (text.len() as u16).to_le_bytes().to_vec();
    out.extend(text.as_bytes());
    out.extend(size.to_le_bytes());
    Ok(out)
}

const CRC_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut value = i as u32;
        let mut bit = 0;
        while bit < 8 {
            value = if value & 1 == 1 {
                0xedb8_8320 ^ (value >> 1)
            } else {
                value >> 1
            };
            bit += 1;
        }
        table[i] = value;
        i += 1;
    }
    table
};

fn info_path(rel: &str) -> Option<String> {
    rel.strip_suffix("__data").map(|dir| format!("{dir}__info"))
}

fn put_in_place(game_dir: &Path, plan: &[(PathBuf, String)]) -> Result<(), LauncherError> {
    let work = game_dir.join(WORK_DIR);
    let originals = work.join("originals");
    fs::create_dir_all(&originals)?;
    let mut touched: Vec<String> = Vec::new();
    for (_, rel) in plan {
        touched.push(rel.clone());
        touched.extend(info_path(rel).filter(|info| game_dir.join(info).is_file()));
    }
    // Written first, so that a crash at any later point can be undone.
    write_json(&work.join(JOURNAL_FILE), &touched)?;

    for (source, rel) in plan {
        let staged = work.join("incoming");
        fs::copy(source, &staged)?;
        let info = match info_path(rel) {
            Some(info_rel) if game_dir.join(&info_rel).is_file() => {
                Some((info_rel, cache_info(&staged)?))
            }
            _ => None,
        };
        set_aside(game_dir, &originals, rel)?;
        fs::rename(&staged, game_dir.join(rel))?;
        if let Some((info_rel, bytes)) = info {
            set_aside(game_dir, &originals, &info_rel)?;
            fs::write(game_dir.join(info_rel), bytes)?;
        }
    }
    Ok(())
}

fn set_aside(game_dir: &Path, originals: &Path, rel: &str) -> Result<(), LauncherError> {
    let backup = originals.join(rel);
    // What is in the game now is then a mod, and moving it here would destroy the original.
    if backup.exists() {
        return Err(invalid(format!("{rel} is already replaced by a mod")));
    }
    if let Some(parent) = backup.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::rename(game_dir.join(rel), backup)?;
    Ok(())
}

/// Puts the original files back. Does nothing when no mod is in the game folder.
pub fn restore(game_dir: &Path) -> Result<(), LauncherError> {
    let work = game_dir.join(WORK_DIR);
    let journal = work.join(JOURNAL_FILE);
    let touched: Vec<String> = match fs::read(&journal) {
        Ok(bytes) => serde_json::from_slice(&bytes)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    for rel in &touched {
        // A journal that names anything else was not written by `apply`.
        lh_tuf_core::validate_manifest_rel_path(rel, game_dir)?;
        let backup = work.join("originals").join(rel);
        // Without a backup the file was not reached yet, or is already back.
        if backup.is_file() {
            fs::rename(&backup, game_dir.join(rel))?;
        }
    }
    fs::remove_file(&journal)?;
    let _ = fs::remove_dir_all(&work);
    Ok(())
}

/// Finishes an interrupted `restore`, unless the game is still running with its mods.
pub fn restore_if_idle(game_dir: &Path) -> Result<(), LauncherError> {
    if !game_dir.join(WORK_DIR).join(JOURNAL_FILE).is_file() {
        return Ok(());
    }
    crate::system_guard::ensure_no_conflicting_processes(false)?;
    restore(game_dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use zip::write::SimpleFileOptions;

    const SHIPPED: &str = "0123456789abcdef0123456789abcdef";
    const CACHED: &str = "fedcba9876543210fedcba9876543210";

    fn bundle(text: &str) -> Vec<u8> {
        [b"UnityFS\0", text.as_bytes()].concat()
    }

    struct Lab {
        _tmp: tempfile::TempDir,
        game: PathBuf,
        lib: ModLibrary,
    }

    impl Lab {
        fn new() -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let game = tmp.path().join("game");
            let lab = Self {
                lib: ModLibrary::new(&tmp.path().join("data")),
                game,
                _tmp: tmp,
            };
            lab.put(&lab.shipped(), &bundle("original"));
            lab.put(&lab.cached("__data"), &bundle("cached"));
            lab.put(&lab.cached("__info"), b"original info");
            lab
        }

        fn shipped(&self) -> PathBuf {
            self.game.join(format!("{BUNDLED_DIR}/{SHIPPED}.bundle"))
        }

        fn cached(&self, name: &str) -> PathBuf {
            self.game.join(format!("{CACHE_DIR}/fe/{CACHED}/{name}"))
        }

        fn put(&self, path: &Path, bytes: &[u8]) {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }

        fn zip(&self, id: &str, folder: &str, files: &[(&str, &[u8])]) -> PathBuf {
            let bundles: Vec<_> = files
                .iter()
                .enumerate()
                .map(|(i, (hash, data))| {
                    serde_json::json!({
                        "replaces": hash,
                        "file": format!("{i}.bundle"),
                        "sha256": hex::encode(Sha256::digest(data)),
                    })
                })
                .collect();
            let manifest = serde_json::json!({
                "schema_version": 1, "id": id, "name": id, "version": "1", "bundles": bundles,
            });
            let path = self._tmp.path().join(format!("{id}.zip"));
            let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
            let options = SimpleFileOptions::default();
            zip.start_file(format!("{folder}mod.json"), options)
                .unwrap();
            zip.write_all(manifest.to_string().as_bytes()).unwrap();
            for (i, (_, data)) in files.iter().enumerate() {
                zip.start_file(format!("{folder}{i}.bundle"), options)
                    .unwrap();
                zip.write_all(data).unwrap();
            }
            zip.finish().unwrap();
            path
        }

        fn assert_original(&self) {
            assert_eq!(fs::read(self.shipped()).unwrap(), bundle("original"));
            assert_eq!(fs::read(self.cached("__data")).unwrap(), bundle("cached"));
            assert_eq!(fs::read(self.cached("__info")).unwrap(), b"original info");
            assert!(!self.game.join(WORK_DIR).exists());
        }
    }

    #[test]
    fn mods_are_in_the_game_only_between_apply_and_restore() {
        let lab = Lab::new();
        let (a, b) = (bundle("xin chào"), bundle("123456789"));
        let zip = lab.zip("viet-hoa", "folder/", &[(SHIPPED, &a), (CACHED, &b)]);
        lab.lib.install(&zip).unwrap();
        lab.assert_original();

        let done = lab.lib.apply(&lab.game).unwrap();
        assert_eq!(done.applied, ["viet-hoa"]);
        assert_eq!(fs::read(lab.shipped()).unwrap(), a);
        assert_eq!(fs::read(lab.cached("__data")).unwrap(), b);
        let info = fs::read(lab.cached("__info")).unwrap();
        assert_eq!(info[..2], [8, 0]);
        assert_eq!(info[10..], (b.len() as u64).to_le_bytes());

        // Starting twice must not mistake modded files for the originals.
        lab.lib.apply(&lab.game).unwrap();
        restore(&lab.game).unwrap();
        lab.assert_original();
        restore(&lab.game).unwrap();
    }

    #[test]
    fn cache_info_matches_the_format_of_the_game() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("x");
        fs::write(&path, b"123456789").unwrap();
        // CRC-32 of "123456789" is the published check value cbf43926. The game
        // writes its bytes lowest first, as in all 99 cache entries of the final client.
        let expected = [b"\x08\x002639f4cb".as_slice(), &9u64.to_le_bytes()].concat();
        assert_eq!(cache_info(&path).unwrap(), expected);
    }

    #[test]
    fn a_crash_while_applying_is_undone() {
        let lab = Lab::new();
        let plan = [
            (lab.shipped(), format!("{BUNDLED_DIR}/{SHIPPED}.bundle")),
            (
                lab.game.join("missing"),
                format!("{CACHE_DIR}/fe/{CACHED}/__data"),
            ),
        ];
        assert!(put_in_place(&lab.game, &plan).is_err());
        assert!(lab.game.join(WORK_DIR).join(JOURNAL_FILE).is_file());
        restore(&lab.game).unwrap();
        lab.assert_original();

        // Stopped after the original was moved and before the mod file arrived.
        let work = lab.game.join(WORK_DIR);
        let rel = format!("{BUNDLED_DIR}/{SHIPPED}.bundle");
        fs::create_dir_all(&work).unwrap();
        write_json(&work.join(JOURNAL_FILE), &[&rel]).unwrap();
        set_aside(&lab.game, &work.join("originals"), &rel).unwrap();
        assert!(!lab.shipped().exists());
        restore(&lab.game).unwrap();
        lab.assert_original();
    }

    #[test]
    fn an_outdated_mod_is_skipped_and_the_game_still_starts() {
        let lab = Lab::new();
        let old = "00000000000000000000000000000000";
        let data = bundle("old");
        let zip = lab.zip("old-mod", "", &[(old, &data), (SHIPPED, &data)]);
        lab.lib.install(&zip).unwrap();
        assert!(!lab.lib.list(&lab.game)[0].compatible);
        let done = lab.lib.apply(&lab.game).unwrap();
        assert_eq!(done.skipped, ["old-mod (made for another game version)"]);
        lab.assert_original();
    }

    #[test]
    fn two_mods_for_the_same_file_cannot_both_be_on() {
        let lab = Lab::new();
        let data = bundle("x");
        lab.lib
            .install(&lab.zip("one", "", &[(SHIPPED, &data)]))
            .unwrap();
        lab.lib
            .install(&lab.zip("two", "", &[(SHIPPED, &data)]))
            .unwrap();
        let on = |lib: &ModLibrary| -> Vec<bool> {
            lib.list(&lab.game).iter().map(|m| m.enabled).collect()
        };
        assert_eq!(on(&lab.lib), [true, false]);
        assert_eq!(lab.lib.list(&lab.game)[1].conflicts, ["one"]);
        assert!(lab.lib.set_enabled("two", true).is_err());
        lab.lib.set_enabled("one", false).unwrap();
        lab.lib.set_enabled("two", true).unwrap();
        // Updating a mod that is off leaves it off.
        lab.lib
            .install(&lab.zip("one", "", &[(SHIPPED, &data)]))
            .unwrap();
        assert_eq!(on(&lab.lib), [false, true]);
        lab.lib.remove("two").unwrap();
        assert_eq!(on(&lab.lib), [false]);
        assert!(lab.lib.enabled().is_empty());
    }

    #[test]
    fn two_mods_for_one_file_never_cost_the_original() {
        let lab = Lab::new();
        let (one, two) = (bundle("one"), bundle("two"));
        for (id, data) in [("one", &one), ("two", &two)] {
            let zip = lab.zip(id, "", &[(CACHED, data)]);
            lab.lib.install(&zip).unwrap();
        }
        // As a later launcher that joins such mods may leave the list.
        lab.lib.save_enabled(&["one".into(), "two".into()]).unwrap();
        let done = lab.lib.apply(&lab.game).unwrap();
        assert_eq!(done.applied, ["one"]);
        assert_eq!(done.skipped, ["two (changes the same files as one)"]);
        assert_eq!(fs::read(lab.cached("__data")).unwrap(), one);
        restore(&lab.game).unwrap();
        lab.assert_original();

        let rel = format!("{CACHE_DIR}/fe/{CACHED}/__data");
        let sources = ["one", "two"].map(|name| {
            let path = lab._tmp.path().join(name);
            fs::write(&path, bundle(name)).unwrap();
            (path, rel.clone())
        });
        assert!(put_in_place(&lab.game, &sources).is_err());
        restore(&lab.game).unwrap();
        lab.assert_original();
    }

    #[test]
    fn unsafe_or_damaged_mods_are_refused() {
        let lab = Lab::new();
        let make = |id: &str, replaces: &str, file: &str| {
            serde_json::to_vec(&serde_json::json!({
                "schema_version": 1, "id": id, "name": "x", "version": "1",
                "bundles": [{"replaces": replaces, "file": file, "sha256": ""}],
            }))
            .unwrap()
        };
        assert!(parse_manifest(&make("ok", SHIPPED, "a.bundle")).is_ok());
        for (id, replaces, file) in [
            ("../up", SHIPPED, "a.bundle"),
            ("ok", "../../GameAssembly", "a.bundle"),
            ("ok", SHIPPED, "../a.bundle"),
            ("ok", SHIPPED, "c:a.bundle"),
            ("ok", SHIPPED, "evil.dll"),
        ] {
            assert!(parse_manifest(&make(id, replaces, file)).is_err());
        }
        assert!(lab
            .lib
            .install(&lab.zip("not-unity", "", &[(SHIPPED, b"MZ not a bundle")]))
            .is_err());
        assert!(lab.lib.list(&lab.game).is_empty());
        assert_eq!(fs::read_dir(&lab.lib.root).unwrap().count(), 0);
    }

    #[test]
    fn a_journal_cannot_reach_outside_the_game() {
        let lab = Lab::new();
        let work = lab.game.join(WORK_DIR);
        fs::create_dir_all(&work).unwrap();
        write_json(&work.join(JOURNAL_FILE), &["../outside"]).unwrap();
        assert!(restore(&lab.game).is_err());
    }
}
