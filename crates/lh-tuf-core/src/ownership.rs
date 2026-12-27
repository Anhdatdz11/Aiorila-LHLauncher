//! Records which files the launcher itself put on disk, so the uninstaller never has to guess.
//!
//! Every managed folder carries a [`OWNERSHIP_FILE`] listing its files. `%APPDATA%` additionally
//! keeps [`ROOTS_FILE`], a plain list of folders worth looking at. Neither grants trust by itself:
//! the uninstaller re-checks containment, links, size and content before it deletes anything.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::{compute_file_sha256, validate_manifest_rel_path, TufError};

pub const OWNERSHIP_FILE: &str = ".lh-ownership.json";
pub const ROOTS_FILE: &str = "install-ownership.json";
pub const GAME_STATE_FILE: &str = ".lh-installed.json";
pub const LAUNCHER_EXE: &str = "AiorilaLH.exe";
pub const UPDATER_EXE: &str = "Updater.exe";
pub const UNINSTALLER_EXE: &str = "Uninstaller.exe";
pub const LAUNCHER_DOCS: &[&str] = &["README-BetaTest.txt", "THIRD-PARTY-NOTICES.txt"];
const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnedComponent {
    Launcher,
    Backend,
    GameClient,
    GameCatalog,
    /// What the game client itself wrote to `LocalLow` while played through this launcher.
    GameData,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnershipOrigin {
    /// The launcher created every listed file.
    Installed,
    /// Installed by a launcher version that kept no list; matched against the signed manifest later.
    Adopted,
    /// The folder already held the player's own copy. Nothing in it belongs to the launcher.
    External,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnedFile {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    /// Last-write time observed when the content was known to match `sha256`. Absent when the
    /// content was not checked, in which case it must be hashed before it may be deleted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnershipRecord {
    pub schema_version: u32,
    pub component: OwnedComponent,
    pub origin: OwnershipOrigin,
    /// Folder the record was written for. A mismatch means the folder was moved or copied.
    pub root: String,
    pub version: String,
    pub updated_at_unix: u64,
    pub files: Vec<OwnedFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownRoot {
    pub component: OwnedComponent,
    pub root: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct KnownRootsFile {
    schema_version: u32,
    roots: Vec<KnownRoot>,
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub fn modified_stamp(meta: &fs::Metadata) -> Option<u64> {
    let since = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    u64::try_from(since.as_nanos() / 100).ok()
}

pub fn path_key(path: &str) -> String {
    path.trim_start_matches(r"\\?\")
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), TufError> {
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(value)?)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

impl OwnershipRecord {
    pub fn new(
        component: OwnedComponent,
        origin: OwnershipOrigin,
        root: &Path,
        version: &str,
    ) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            component,
            origin,
            root: root.to_string_lossy().to_string(),
            version: version.to_string(),
            updated_at_unix: unix_now(),
            files: Vec::new(),
        }
    }

    /// Reads the record of `root`, or `None` when it is missing, damaged, from a newer format, or
    /// describes another component.
    pub fn load(root: &Path, component: OwnedComponent) -> Option<Self> {
        let raw = fs::read_to_string(root.join(OWNERSHIP_FILE)).ok()?;
        let record: Self = serde_json::from_str(raw.trim_start_matches('\u{feff}')).ok()?;
        (record.schema_version == SCHEMA_VERSION && record.component == component).then_some(record)
    }

    pub fn save(&mut self, root: &Path) -> Result<(), TufError> {
        // Another component's record must not be lost if two roots were configured as one folder.
        if let Ok(raw) = fs::read_to_string(root.join(OWNERSHIP_FILE)) {
            if serde_json::from_str::<Self>(&raw).is_ok_and(|r| r.component != self.component) {
                return Err(TufError::SchemaInvalid(format!(
                    "{} already belongs to another component",
                    root.display()
                )));
            }
        }
        self.root = root.to_string_lossy().to_string();
        self.updated_at_unix = unix_now();
        fs::create_dir_all(root)?;
        write_json(&root.join(OWNERSHIP_FILE), self)
    }

    /// Adds files or replaces the entries with the same path. Other entries stay: they may
    /// name files of another version that are still on disk.
    pub fn merge(&mut self, files: impl IntoIterator<Item = OwnedFile>) {
        let mut by_path: BTreeMap<String, OwnedFile> = std::mem::take(&mut self.files)
            .into_iter()
            .map(|f| (path_key(&f.path), f))
            .collect();
        for f in files {
            by_path.insert(path_key(&f.path), f);
        }
        self.files = by_path.into_values().collect();
    }

    pub fn matches_root(&self, root: &Path) -> bool {
        path_key(&self.root) == path_key(&root.to_string_lossy())
    }
}

/// Entry for a file whose content was just verified or written by the caller.
pub fn verified_entry(root: &Path, rel: &str, size: u64, sha256: &str) -> OwnedFile {
    OwnedFile {
        path: rel.replace('\\', "/"),
        size,
        sha256: sha256.to_ascii_lowercase(),
        modified: fs::metadata(root.join(rel))
            .ok()
            .as_ref()
            .and_then(modified_stamp),
    }
}

/// Hashes `rel` under `root`. `None` when it is not a plain file inside `root`.
pub fn hashed_entry(root: &Path, rel: &str) -> Option<OwnedFile> {
    let clean = validate_manifest_rel_path(rel, root).ok()?;
    let path = root.join(&clean);
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let sha256 = compute_file_sha256(&path).ok()?;
    Some(verified_entry(
        root,
        &clean.to_string_lossy(),
        meta.len(),
        &sha256,
    ))
}

/// Records files that were just written into a launcher or backend folder.
pub fn record_written_files(
    root: &Path,
    component: OwnedComponent,
    version: &str,
    files: Vec<OwnedFile>,
) -> Result<(), TufError> {
    let mut record = OwnershipRecord::load(root, component).unwrap_or_else(|| {
        OwnershipRecord::new(component, OwnershipOrigin::Installed, root, version)
    });
    record.version = version.to_string();
    record.merge(files);
    record.save(root)
}

/// True for folder names like `0.9.1` that the launcher uses for versioned binaries.
pub fn is_version_dir_name(name: &str) -> bool {
    let parts: Vec<&str> = name.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// Fixed relative paths the launcher package may contain under `root`, limited to existing files.
/// The two text files have generic names, so they only count when they start with our own heading.
pub fn known_launcher_files(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    if !root.join(LAUNCHER_EXE).is_file() {
        return found;
    }
    found.push(LAUNCHER_EXE.to_string());
    for doc in LAUNCHER_DOCS {
        let ours = fs::read(root.join(doc)).is_ok_and(|bytes| {
            String::from_utf8_lossy(&bytes[..bytes.len().min(400)]).contains("Aiorila-LHLauncher")
        });
        if ours {
            found.push((*doc).to_string());
        }
    }
    if let Ok(entries) = fs::read_dir(root) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !is_version_dir_name(&name) || !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            for exe in [UPDATER_EXE, UNINSTALLER_EXE] {
                if entry.path().join(exe).is_file() {
                    found.push(format!("{name}/{exe}"));
                }
            }
        }
    }
    found
}

/// Brings the launcher folder's record up to date. Covers portable copies, and updates applied by
/// an older `Updater.exe` that did not write records.
pub fn refresh_launcher_record(root: &Path, version: &str) -> Result<(), TufError> {
    let mut record = OwnershipRecord::load(root, OwnedComponent::Launcher).unwrap_or_else(|| {
        OwnershipRecord::new(
            OwnedComponent::Launcher,
            OwnershipOrigin::Installed,
            root,
            version,
        )
    });
    let mut changed =
        record.version != version || !record.matches_root(root) || record.files.is_empty();
    let mut updates = Vec::new();
    for rel in known_launcher_files(root) {
        let current = record.files.iter().any(|f| {
            path_key(&f.path) == path_key(&rel)
                && fs::metadata(root.join(&rel)).is_ok_and(|m| {
                    m.len() == f.size && f.modified.is_some() && modified_stamp(&m) == f.modified
                })
        });
        if !current {
            updates.extend(hashed_entry(root, &rel));
        }
    }
    changed |= !updates.is_empty();
    if changed {
        record.version = version.to_string();
        record.merge(updates);
        record.save(root)?;
    }
    Ok(())
}

pub fn load_known_roots(app_data_dir: &Path) -> Vec<KnownRoot> {
    fs::read_to_string(app_data_dir.join(ROOTS_FILE))
        .ok()
        .and_then(|raw| serde_json::from_str::<KnownRootsFile>(&raw).ok())
        .map(|f| f.roots)
        .unwrap_or_default()
}

pub fn save_known_roots(app_data_dir: &Path, roots: Vec<KnownRoot>) -> Result<(), TufError> {
    let path = app_data_dir.join(ROOTS_FILE);
    if roots.is_empty() {
        return match fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        };
    }
    fs::create_dir_all(app_data_dir)?;
    write_json(
        &path,
        &KnownRootsFile {
            schema_version: SCHEMA_VERSION,
            roots,
        },
    )
}

/// Remembers folders so they can still be found after the launcher's settings change or are lost.
pub fn remember_roots(
    app_data_dir: &Path,
    added: impl IntoIterator<Item = (OwnedComponent, PathBuf)>,
) -> Result<(), TufError> {
    let mut roots = load_known_roots(app_data_dir);
    let mut seen: HashSet<_> = roots
        .iter()
        .map(|r| (r.component, path_key(&r.root)))
        .collect();
    let before = roots.len();
    for (component, root) in added {
        let root = root.to_string_lossy().to_string();
        if !root.trim().is_empty() && seen.insert((component, path_key(&root))) {
            roots.push(KnownRoot { component, root });
        }
    }
    if roots.len() != before {
        save_known_roots(app_data_dir, roots)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn write(root: &Path, rel: &str, body: &[u8]) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }

    #[test]
    fn launcher_record_lists_only_our_files_and_follows_updates() {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path();
        write(root, "AiorilaLH.exe", b"v1");
        write(root, "0.9.0/Updater.exe", b"upd");
        write(root, "README-BetaTest.txt", b"Aiorila-LHLauncher v0.9.0");
        write(
            root,
            "THIRD-PARTY-NOTICES.txt",
            b"some other program's notices",
        );
        write(root, "holiday.jpg", b"mine");
        write(root, "tools/Updater.exe", b"not ours");
        refresh_launcher_record(root, "0.9.0").unwrap();

        let paths =
            |r: &OwnershipRecord| r.files.iter().map(|f| f.path.clone()).collect::<Vec<_>>();
        let first = OwnershipRecord::load(root, OwnedComponent::Launcher).unwrap();
        assert_eq!(
            paths(&first),
            ["0.9.0/Updater.exe", "AiorilaLH.exe", "README-BetaTest.txt"]
        );

        write(root, "AiorilaLH.exe", b"v2 is longer");
        write(root, "0.9.1/Uninstaller.exe", b"un");
        refresh_launcher_record(root, "0.9.1").unwrap();
        let second = OwnershipRecord::load(root, OwnedComponent::Launcher).unwrap();
        assert_eq!(second.version, "0.9.1");
        assert_eq!(second.files.len(), 4);
        let exe = second
            .files
            .iter()
            .find(|f| f.path == "AiorilaLH.exe")
            .unwrap();
        assert_eq!(exe.size, 12);
        assert!(OwnershipRecord::load(root, OwnedComponent::Backend).is_none());
    }

    #[test]
    fn a_record_never_replaces_another_components_record() {
        let tmp = TempDir::new().unwrap();
        record_written_files(tmp.path(), OwnedComponent::Backend, "1", vec![]).unwrap();
        assert!(record_written_files(tmp.path(), OwnedComponent::GameClient, "1", vec![]).is_err());
        assert!(OwnershipRecord::load(tmp.path(), OwnedComponent::Backend).is_some());
    }

    #[test]
    fn known_roots_are_unique_and_the_file_disappears_when_empty() {
        let tmp = TempDir::new().unwrap();
        let add = |p: &str| {
            remember_roots(tmp.path(), [(OwnedComponent::Backend, PathBuf::from(p))]).unwrap()
        };
        add(r"D:\A\Backend");
        add(r"d:\a\backend\");
        add(r"D:\B\Backend");
        assert_eq!(load_known_roots(tmp.path()).len(), 2);
        save_known_roots(tmp.path(), vec![]).unwrap();
        assert!(!tmp.path().join(ROOTS_FILE).exists());
    }
}
